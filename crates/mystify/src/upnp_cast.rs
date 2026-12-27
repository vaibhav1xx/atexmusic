//! DLNA / UPnP & Sonos integration for Mystify's Devices pane and playback loop.

use super::*;
use connect::{DeviceKind, DeviceView};
use mystify_core::cast::upnp::controller::TransportState;
use mystify_core::cast::upnp::session::UpnpSession;
use mystify_core::cast::upnp::soap::UpnpDevice;
use mystify_core::{local_files, AudioCache};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc as async_mpsc;

pub enum UpnpCmd {
    Play(Track, Option<PathBuf>),
    Pause,
    Resume,
    Seek(u64),
    SetVolume(u8),
    Stop,
}

#[derive(Clone, Debug)]
pub struct UpnpSnapshot {
    pub device_id: String,
    pub state: TransportState,
    pub volume: u8,
}

struct Search(Arc<AtomicBool>);
impl Drop for Search {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub struct ActiveUpnp {
    pub device: UpnpDevice,
    pub tx: async_mpsc::UnboundedSender<UpnpCmd>,
    pub connecting: bool,
    pub playing: bool,
    pub track_started: bool,
    pub auto_advanced: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub volume: f32,
    pub last_track_uri: String,
    pub last_poll_at: f64,
}

#[derive(Default)]
pub struct UpnpCast {
    pub devices: Vec<UpnpDevice>,
    search: Option<Search>,
    pub active: Option<ActiveUpnp>,
}

impl UpnpCast {
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub fn is_starting(&self, id: &str) -> bool {
        self.active
            .as_ref()
            .is_some_and(|a| a.connecting && a.device.id == id)
    }

    pub fn active_device_view(&self) -> Option<DeviceView> {
        let a = self.active.as_ref()?;
        Some(DeviceView {
            id: a.device.id.clone(),
            name: a.device.name.clone(),
            kind: DeviceKind::Speaker,
            model: a.device.model.clone(),
            volume_raw: (a.volume.clamp(0.0, 1.0) * 65535.0).round() as u32,
            is_active: true,
            can_play: true,
            can_be_controlled: true,
            can_transfer: true,
            ..Default::default()
        })
    }

    pub fn append_devices(&self, out: &mut Vec<DeviceView>) {
        let active_id = self.active.as_ref().map(|a| a.device.id.as_str());
        for d in &self.devices {
            if out.iter().any(|existing| existing.id == d.id) {
                continue;
            }
            let is_active = active_id == Some(d.id.as_str());
            let vol = if is_active {
                self.active.as_ref().map_or(1.0, |a| a.volume)
            } else {
                1.0
            };
            out.push(DeviceView {
                id: d.id.clone(),
                name: d.name.clone(),
                kind: DeviceKind::Speaker,
                model: d.model.clone(),
                volume_raw: (vol.clamp(0.0, 1.0) * 65535.0).round() as u32,
                is_active,
                can_play: true,
                can_be_controlled: true,
                can_transfer: true,
                ..Default::default()
            });
        }
    }
}

impl Desk {
    /// Starts UPnP/Sonos discovery while the Devices pane is open, and syncs
    /// local track changes to the active UPnP/Sonos speaker.
    pub fn sync_upnp(&mut self, ctx: &mut Context) {
        let open = self.v.pane == Pane::Connect && !cfg!(test);
        if !open {
            self.v.casting.upnp.search = None;
        } else if self.v.casting.upnp.search.is_none() {
            let stop = Arc::new(AtomicBool::new(false));
            self.jobs
                .find_upnp_devices(stop.clone(), self.v.casting.upnp.devices.clone());
            self.v.casting.upnp.search = Some(Search(stop));
        }

        // If a UPnP/Sonos session is active, keep local audio parked and mirror
        // track changes (e.g. clicking a song or hitting Next/Prev) to the speaker.
        let send_track = if let Some(active) = &self.v.casting.upnp.active {
            if !self.local.paused && self.local.is_playing() {
                self.player.send(PlayerCommand::SetPaused(true));
            }
            self.local
                .now_playing
                .as_ref()
                .filter(|t| t.uri != active.last_track_uri)
                .cloned()
        } else {
            None
        };

        if let Some(track) = send_track {
            let local_path = local_files::is_local_uri(&track.uri)
                .then(|| local_files::path_for_uri(&track.uri))
                .flatten();
            if let Some(active) = &mut self.v.casting.upnp.active {
                active.last_track_uri = track.uri.clone();
                active.position_ms = 0;
                active.duration_ms = track.duration_ms;
                active.playing = true;
                active.track_started = false;
                active.auto_advanced = false;
                let _ = active.tx.send(UpnpCmd::Play(track, local_path));
                ctx.request_repaint();
            }
        }
    }

    /// Handles clicking a UPnP/Sonos device (or returning to local playback from one).
    /// Returns `true` if handled.
    pub fn upnp_play_on(&mut self, ctx: &mut Context, id: &str) -> bool {
        // Returning to local computer while UPnP/Sonos is active.
        if self.v.casting.upnp.active.is_some()
            && (id == self.v.connect.local_id || id == self.extra.connect_id)
        {
            if let Some(active) = self.v.casting.upnp.active.take() {
                let pos = active.position_ms;
                let was_playing = active.playing;
                let _ = active.tx.send(UpnpCmd::Stop);
                if pos > 0 {
                    self.player.seek_ms(pos);
                }
                if was_playing {
                    self.player.send(PlayerCommand::SetPaused(false));
                }
            }
            ctx.request_repaint();
            return true;
        }

        let Some(device) = self
            .v
            .casting
            .upnp
            .devices
            .iter()
            .find(|d| d.id == id)
            .cloned()
        else {
            return false;
        };

        // Stop any existing UPnP session first.
        if let Some(prev) = self.v.casting.upnp.active.take() {
            let _ = prev.tx.send(UpnpCmd::Stop);
        }

        // Park local playback so audio doesn't double-play.
        self.player.send(PlayerCommand::SetPaused(true));

        let (tx, rx) = async_mpsc::unbounded_channel();
        let initial_track = self.audio.now_playing.clone().or_else(|| self.local.now_playing.clone());
        let initial_uri = initial_track.as_ref().map(|t| t.uri.clone()).unwrap_or_default();
        let initial_dur = initial_track.as_ref().map_or(0, |t| t.duration_ms);

        if let Some(track) = initial_track {
            let local_path = local_files::is_local_uri(&track.uri)
                .then(|| local_files::path_for_uri(&track.uri))
                .flatten();
            let _ = tx.send(UpnpCmd::Play(track, local_path));
        }

        let cache = self.jobs.cache.clone();
        self.jobs.start_upnp_session(device.clone(), cache, rx);

        self.v.casting.upnp.active = Some(ActiveUpnp {
            device,
            tx,
            connecting: true,
            playing: true,
            track_started: false,
            auto_advanced: false,
            position_ms: 0,
            duration_ms: initial_dur,
            volume: self.local.volume,
            last_track_uri: initial_uri,
            last_poll_at: ctx.time,
        });
        ctx.request_repaint();
        true
    }

    pub fn upnp_update(&mut self, ctx: &mut Context, snap: UpnpSnapshot) {
        let mut finished_track = false;
        {
            let Some(active) = &mut self.v.casting.upnp.active else {
                return;
            };
            if active.device.id != snap.device_id {
                return;
            }
            active.connecting = false;
            let was_playing = active.playing;
            let is_playing = snap.state.state == "PLAYING" || snap.state.state == "TRANSITIONING";
            if snap.state.state == "PLAYING" {
                active.track_started = true;
                active.auto_advanced = false;
            }
            if snap.state.state == "STOPPED"
                && was_playing
                && active.track_started
                && !active.auto_advanced
            {
                active.auto_advanced = true;
                finished_track = true;
            }
            active.playing = is_playing;
            active.position_ms = (snap.state.position_secs * 1000.0).round() as u64;
            if snap.state.duration_secs > 0.0 {
                active.duration_ms = (snap.state.duration_secs * 1000.0).round() as u64;
            }
            active.volume = (snap.volume as f32 / 100.0).clamp(0.0, 1.0);
            active.last_poll_at = ctx.time;
        }
        if finished_track {
            if self.local.repeat == RepeatMode::Track {
                if let Some(track) = self.local.now_playing.clone() {
                    let local_path = local_files::is_local_uri(&track.uri)
                        .then(|| local_files::path_for_uri(&track.uri))
                        .flatten();
                    if let Some(active) = &mut self.v.casting.upnp.active {
                        active.playing = true;
                        active.track_started = false;
                        active.auto_advanced = false;
                        active.position_ms = 0;
                        let _ = active.tx.send(UpnpCmd::Play(track, local_path));
                    }
                }
            } else if self.local.auto_advance {
                self.player.next();
            }
        }
        ctx.request_repaint();
    }

    pub fn upnp_error(&mut self, ctx: &mut Context, id: &str, message: String) {
        if self
            .v
            .casting
            .upnp
            .active
            .as_ref()
            .is_some_and(|a| a.device.id == id)
        {
            self.v.casting.upnp.active = None;
        }
        ctx.toast(Some(Icon::Warning), message);
        ctx.request_repaint();
    }

    pub fn upnp_stopped(&mut self, ctx: &mut Context, id: &str) {
        if self
            .v
            .casting
            .upnp
            .active
            .as_ref()
            .is_some_and(|a| a.device.id == id)
        {
            self.v.casting.upnp.active = None;
            ctx.request_repaint();
        }
    }

    /// Overlays live UPnP/Sonos playback state onto the UI `PlayerState`.
    pub fn apply_upnp_display(&self, base: &Arc<PlayerState>) -> Arc<PlayerState> {
        let Some(active) = &self.v.casting.upnp.active else {
            return base.clone();
        };
        let mut s = (**base).clone();
        s.paused = !active.playing;
        s.position_ms = active.position_ms;
        if active.duration_ms > 0 {
            s.duration_ms = active.duration_ms;
        }
        s.volume = active.volume;
        Arc::new(s)
    }

    pub fn upnp_toggle(&mut self) -> bool {
        let Some(active) = &mut self.v.casting.upnp.active else {
            return false;
        };
        if active.playing {
            active.playing = false;
            let _ = active.tx.send(UpnpCmd::Pause);
        } else {
            active.playing = true;
            let _ = active.tx.send(UpnpCmd::Resume);
        }
        true
    }

    pub fn upnp_pause(&mut self) -> bool {
        let Some(active) = &mut self.v.casting.upnp.active else {
            return false;
        };
        active.playing = false;
        let _ = active.tx.send(UpnpCmd::Pause);
        true
    }

    pub fn upnp_seek(&mut self, ms: u64) -> bool {
        let Some(active) = &mut self.v.casting.upnp.active else {
            return false;
        };
        active.position_ms = ms;
        let _ = active.tx.send(UpnpCmd::Seek(ms / 1000));
        true
    }

    pub fn upnp_set_volume(&mut self, volume: f32) -> bool {
        let Some(active) = &mut self.v.casting.upnp.active else {
            return false;
        };
        let v = volume.clamp(0.0, 1.0);
        active.volume = v;
        let _ = active.tx.send(UpnpCmd::SetVolume((v * 100.0).round() as u8));
        true
    }
}

pub async fn run_upnp_worker(
    jobs: Jobs,
    device: UpnpDevice,
    cache: AudioCache,
    mut rx: async_mpsc::UnboundedReceiver<UpnpCmd>,
) {
    let id = device.id.clone();
    let mut session = match UpnpSession::connect(&device).await {
        Ok(s) => s,
        Err(e) => {
            jobs.send(Event::UpnpError(id, format!("{}: {e}", device.name)));
            return;
        }
    };

    let mut volume = session.get_volume().await.unwrap_or(50);
    if let Ok(state) = session.poll().await {
        jobs.send(Event::UpnpUpdate(UpnpSnapshot {
            device_id: id.clone(),
            state,
            volume,
        }));
    }

    let mut ticker = tokio::time::interval(Duration::from_secs(1));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            maybe_cmd = rx.recv() => {
                let Some(cmd) = maybe_cmd else { break };
                match cmd {
                    UpnpCmd::Play(track, local_path) => {
                        match session.prepare_track(&jobs.api, &cache, &track, local_path.as_deref()).await {
                            Ok(meta) => {
                                if let Err(e) = session.play_prepared(&meta).await {
                                    jobs.send(Event::UpnpError(id.clone(), format!("{}: {e}", device.name)));
                                    break;
                                }
                            }
                            Err(e) => {
                                jobs.send(Event::UpnpError(id.clone(), format!("{}: {e}", device.name)));
                            }
                        }
                    }
                    UpnpCmd::Pause => { let _ = session.pause().await; }
                    UpnpCmd::Resume => { let _ = session.resume().await; }
                    UpnpCmd::Seek(secs) => { let _ = session.seek(secs).await; }
                    UpnpCmd::SetVolume(pct) => {
                        volume = pct;
                        let _ = session.set_volume(pct).await;
                    }
                    UpnpCmd::Stop => {
                        let _ = session.stop().await;
                        break;
                    }
                }
            }
            _ = ticker.tick() => {
                if let Ok(v) = session.get_volume().await {
                    volume = v;
                }
                if let Ok(state) = session.poll().await {
                    jobs.send(Event::UpnpUpdate(UpnpSnapshot {
                        device_id: id.clone(),
                        state,
                        volume,
                    }));
                }
            }
        }
    }
    jobs.send(Event::UpnpStopped(id));
}

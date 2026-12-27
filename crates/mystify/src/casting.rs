//! Google Cast and DLNA / UPnP / Sonos devices in the list of devices.
//!
//! The network is searched only while that list is open. A Google Cast device
//! gets Spotify first, then joins Spotify Connect. UPnP/DLNA and Sonos speakers
//! stream directly through `upnp_cast`.
use super::*;
use connect::{DeviceKind, DeviceView};
use mystify_core::cast::{Problem, Speaker};
use std::sync::atomic::{AtomicBool, Ordering};

/// Spotify lists a device this long after it was signed in there, at the latest.
const LISTED_WITHIN: f64 = 15.;
/// Asked again this often until then.
const ASK_EVERY: f64 = 2.;

#[derive(Default)]
pub struct Casting {
    pub speakers: Vec<Speaker>,
    pub upnp: upnp_cast::UpnpCast,
    search: Option<Search>,
    start: Option<Start>,
}

struct Search(Arc<AtomicBool>);

impl Drop for Search {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed)
    }
}

struct Start {
    speaker: Speaker,
    /// When Spotify was up there, and when the list was last asked for.
    up: Option<(f64, f64)>,
}

impl Casting {
    pub fn is_starting(&self, id: &str) -> bool {
        self.start.as_ref().is_some_and(|s| s.speaker.id == id) || self.upnp.is_starting(id)
    }
    pub fn cancel(&mut self) {
        self.start = None
    }
    /// `devices` of Spotify, Cast devices not yet running Spotify, and discovered UPnP/Sonos speakers.
    pub fn with_speakers(&self, devices: &[DeviceView]) -> Vec<DeviceView> {
        let ready = |id: &str| devices.iter().any(|d| d.id == id && !d.is_offline);
        let waiting: Vec<&Speaker> = self.speakers.iter().filter(|s| !ready(&s.id)).collect();
        let mut out: Vec<DeviceView> = devices
            .iter()
            .filter(|d| waiting.iter().all(|s| s.id != d.id))
            .cloned()
            .chain(waiting.iter().map(|s| DeviceView {
                id: s.id.clone(),
                name: s.name.clone(),
                kind: if s.video { DeviceKind::CastVideo } else { DeviceKind::CastAudio },
                model: s.model.clone(),
                can_play: true,
                can_transfer: true,
                ..Default::default()
            }))
            .collect();
        self.upnp.append_devices(&mut out);
        out
    }
}

impl Desk {
    /// Plays on the device with this id, which may be a UPnP/Sonos speaker or a Cast device.
    pub fn play_on(&mut self, ctx: &mut Context, id: &str) {
        if self.upnp_play_on(ctx, id) {
            return;
        }
        let listed = self.v.connect.cluster.as_ref().is_some_and(|c| c.device(id).is_some_and(|d| !d.is_offline));
        match self.v.casting.speakers.iter().find(|s| s.id == id).cloned() {
            Some(speaker) if !listed => {
                self.jobs.start_cast(speaker.clone());
                self.v.casting.start = Some(Start { speaker, up: None });
                ctx.request_repaint()
            }
            _ => self.connect_transfer(ctx, id),
        }
    }
    pub fn cast_started(&mut self, ctx: &mut Context, id: &str, result: Result<(), Problem>) {
        let Some(start) = self.v.casting.start.as_mut().filter(|s| s.speaker.id == id) else { return };
        match result {
            Ok(()) => {
                start.up = Some((ctx.time, ctx.time));
                self.connect.refresh()
            }
            Err(problem) => self.cast_failed(ctx, problem),
        }
    }
    fn cast_failed(&mut self, ctx: &mut Context, problem: Problem) {
        let Some(start) = self.v.casting.start.take() else { return };
        let message = match problem {
            Problem::Silent => "{name} doesn’t answer. Check that it is on and in the same network.",
            Problem::Fake => "{name} couldn’t prove that it is a genuine Google Cast device.",
            Problem::Refused => "Spotify didn’t start on {name}. Try again.",
        };
        ctx.toast(Some(Icon::Warning), tf(message, &[("name", &start.speaker.name)]))
    }
    /// Searches while the list is open, and moves playback once Spotify lists the device.
    pub fn sync_casting(&mut self, ctx: &mut Context) {
        self.sync_upnp(ctx);
        let open = self.v.pane == Pane::Connect && !self.extra.no_connect && self.v.connect.connected && !cfg!(test);
        if !open {
            self.v.casting.search = None
        } else if self.v.casting.search.is_none() {
            let stop = Arc::new(AtomicBool::new(false));
            self.jobs.find_speakers(stop.clone(), self.v.casting.speakers.clone());
            self.v.casting.search = Some(Search(stop))
        }
        let Some(start) = &mut self.v.casting.start else { return };
        let Some((up, asked)) = &mut start.up else { return };
        let id = &start.speaker.id;
        if self.v.connect.cluster.as_ref().is_some_and(|c| c.device(id).is_some_and(|d| d.can_transfer)) {
            let id = id.clone();
            self.connect_transfer(ctx, &id);
            // Also when nothing plays any more that could move.
            self.v.casting.cancel()
        } else if ctx.time - *up > LISTED_WITHIN {
            self.cast_failed(ctx, Problem::Refused)
        } else {
            if ctx.time - *asked > ASK_EVERY {
                *asked = ctx.time;
                self.connect.refresh()
            }
            ctx.request_repaint_after(Duration::from_millis(250))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speaker(name: &str) -> Speaker {
        Speaker::new(name, "Nest Audio", "199172", [192, 168, 1, 2].into(), 8009).unwrap()
    }

    #[test]
    fn a_cast_device_is_listed_once() {
        let kitchen = speaker("Kitchen");
        let casting = Casting { speakers: vec![kitchen.clone(), speaker("Attic")], ..Default::default() };
        let phone = DeviceView { id: "phone".into(), name: "Phone".into(), ..Default::default() };
        let mut signed_in = DeviceView { id: kitchen.id, name: "Kitchen".into(), volume_raw: 9, ..Default::default() };
        let volumes = |list: Vec<DeviceView>| list.into_iter().map(|d| (d.name, d.volume_raw, d.can_transfer)).collect::<Vec<_>>();
        // Spotify runs in the kitchen, so its own entry counts.
        assert_eq!(volumes(casting.with_speakers(&[phone.clone(), signed_in.clone()])), [("Phone".into(), 0, false), ("Kitchen".into(), 9, false), ("Attic".into(), 0, true)]);
        // It has ended there: it is started anew.
        signed_in.is_offline = true;
        assert_eq!(volumes(casting.with_speakers(&[signed_in])), [("Kitchen".into(), 0, true), ("Attic".into(), 0, true)]);
    }
}

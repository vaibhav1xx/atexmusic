//! High-level UPnP / DLNA / Sonos playback session.
//!
//! Owns the ephemeral LAN `MediaServer`, prepares Spotify or local tracks,
//! drives `UpnpController`, and exposes simple async playback commands for the UI.

use super::controller::{TransportState, UpnpController};
use super::soap::{http_client, probe_sonos_artwork, UpnpDevice};
use super::xml::TrackMeta;
use crate::cache::AudioCache;
use crate::cast::media_server::{MediaEntry, MediaServer};
use crate::catalog::Track;
use crate::spclient::SpClient;
use crate::ApiClient;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;

const MAX_REGISTERED_MEDIA: usize = 2;

/// Spotify format IDs 16 (FLAC 16-bit) and 22 (FLAC 24-bit) are raw FLAC streams;
/// lower IDs are Ogg Vorbis.
fn is_flac_format(format: u32) -> bool {
    matches!(format, 16 | 22)
}

fn mime_for_path(path: &Path) -> (&'static str, &'static str) {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("flac") => ("audio/flac", ".flac"),
        Some("mp3") => ("audio/mpeg", ".mp3"),
        Some("wav") => ("audio/wav", ".wav"),
        Some("m4a" | "mp4") => ("audio/mp4", ".m4a"),
        Some("aac") => ("audio/aac", ".aac"),
        Some("ogg" | "oga") => ("audio/ogg", ".ogg"),
        _ => ("application/octet-stream", ".bin"),
    }
}

/// Encodes interleaved f32 PCM samples into a standard 16-bit PCM WAV byte buffer.
/// Used for generic DLNA renderers that reject Ogg Vorbis or for diagnostics.
pub fn encode_wav_16bit(sample_rate: u32, channels: u16, samples: &[f32]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let byte_rate = sample_rate * channels as u32 * 2;
    let block_align = channels * 2;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let pcm = (clamped * 32767.0).round() as i16;
        out.extend_from_slice(&pcm.to_le_bytes());
    }
    out
}

pub struct UpnpSession {
    server: MediaServer,
    controller: UpnpController,
    /// Bounded `(track_uri, server_key)` ring so old tracks are unregistered promptly.
    registered: VecDeque<(String, String)>,
    current_uri: Option<String>,
}

impl UpnpSession {
    pub async fn connect(device: &UpnpDevice) -> Result<Self, String> {
        let controller = UpnpController::connect(device).await?;
        let server = MediaServer::start(0).map_err(|e| format!("media server start: {e}"))?;
        Ok(Self {
            server,
            controller,
            registered: VecDeque::with_capacity(MAX_REGISTERED_MEDIA + 1),
            current_uri: None,
        })
    }

    pub fn device(&self) -> &UpnpDevice {
        self.controller.device()
    }

    pub fn server_hits(&self) -> u64 {
        self.server.hits()
    }

    /// Prepares a Spotify or local track, registers it on the LAN HTTP server,
    /// and returns a ready `TrackMeta` (with Sonos-friendly artwork URL).
    pub async fn prepare_track(
        &mut self,
        api: &ApiClient,
        cache: &AudioCache,
        track: &Track,
        local_path: Option<&Path>,
    ) -> Result<TrackMeta, String> {
        let (entry, mime, ext, is_local) = if let Some(path) = local_path {
            let (mime, ext) = mime_for_path(path);
            let entry = MediaEntry::from_file(path, mime)
                .map_err(|e| format!("open local audio: {e}"))?;
            (entry, mime.to_string(), ext, true)
        } else {
            let mut cached_file = cache.entry_path(&track.uri);
            let mut fallback_bytes: Option<(u32, Vec<u8>)> = None;
            if cached_file.is_none() {
                let sp = SpClient::new(api.clone());
                let (fmt, growing) = sp
                    .stream_audio(&track.uri, Some(cache), |_, _| {})
                    .await
                    .map_err(|e| format!("download track: {e}"))?;
                cached_file = cache.entry_path(&track.uri);
                if cached_file.is_none() {
                    let bytes = growing.to_vec().unwrap_or_default();
                    fallback_bytes = Some((fmt, bytes));
                }
            }

            if let Some((format, path)) = cached_file {
                cache.touch(&track.uri);
                if is_flac_format(format) {
                    let entry = MediaEntry::from_file(&path, "audio/flac")
                        .map_err(|e| format!("open cached flac: {e}"))?;
                    (entry, "audio/flac".into(), ".flac", false)
                } else {
                    let entry = MediaEntry::from_spotify_ogg(&path)?;
                    (entry, "audio/ogg".into(), ".ogg", false)
                }
            } else {
                let (format, raw_bytes) = fallback_bytes.unwrap_or_default();
                if is_flac_format(format) {
                    (
                        MediaEntry::Bytes {
                            data: Arc::new(raw_bytes),
                            mime: "audio/flac".into(),
                        },
                        "audio/flac".into(),
                        ".flac",
                        false,
                    )
                } else {
                    let (start, end) = mystify_audio::ogg::ogg_stream_bounds(&raw_bytes)?;
                    let sliced = raw_bytes[start..end].to_vec();
                    (
                        MediaEntry::Bytes {
                            data: Arc::new(sliced),
                            mime: "audio/ogg".into(),
                        },
                        "audio/ogg".into(),
                        ".ogg",
                        false,
                    )
                }
            }
        };

        if let Some(pos) = self.registered.iter().position(|(u, _)| u == &track.uri) {
            if let Some((_, old_key)) = self.registered.remove(pos) {
                self.server.unregister(&old_key);
            }
        }
        let (key, media_url) = self
            .server
            .register(entry, ext, self.controller.local_ip());
        self.registered.push_back((track.uri.clone(), key));
        while self.registered.len() > MAX_REGISTERED_MEDIA {
            if let Some((_, evicted_key)) = self.registered.pop_front() {
                self.server.unregister(&evicted_key);
            }
        }

        // Prefer public HTTPS cover URL for Spotify tracks (Sonos apps load HTTPS reliably).
        // For local files on Sonos, probe Sonos's `/getaa?u=...` embedded art endpoint.
        let mut artwork_url = track.art.pick(640);
        if artwork_url.is_none() && is_local && self.controller.device().sonos {
            if let Some(av) = self.controller.device().services.get("AVTransport") {
                let client = http_client();
                artwork_url = probe_sonos_artwork(&client, &av.control_url, &media_url).await;
            }
        }

        let album = track
            .album
            .as_ref()
            .map(|a| a.name.clone())
            .unwrap_or_default();
        let duration_secs = (track.duration_ms >= 1000).then_some(track.duration_ms / 1000);

        Ok(TrackMeta {
            id: track.uri.clone(),
            title: track.title.clone(),
            artist: track.artist_names.clone(),
            album,
            artwork_url,
            media_url,
            mime,
            duration_secs,
        })
    }

    pub async fn play_prepared(&mut self, meta: &TrackMeta) -> Result<(), String> {
        self.controller.play_track(meta).await?;
        self.current_uri = Some(meta.id.clone());
        Ok(())
    }

    pub async fn queue_prepared(&mut self, meta: &TrackMeta) -> Result<(), String> {
        self.controller.queue_next(meta).await
    }

    pub async fn pause(&self) -> Result<(), String> {
        self.controller.pause().await
    }

    pub async fn resume(&self) -> Result<(), String> {
        self.controller.resume().await
    }

    pub async fn seek(&self, seconds: u64) -> Result<(), String> {
        self.controller.seek(seconds).await
    }

    pub async fn set_volume(&self, percent: u8) -> Result<(), String> {
        self.controller.set_volume(percent).await
    }

    pub async fn get_volume(&self) -> Result<u8, String> {
        self.controller.get_volume().await
    }

    pub async fn poll(&self) -> Result<TransportState, String> {
        self.controller.poll_state().await
    }

    pub async fn stop(&mut self) -> Result<(), String> {
        let res = self.controller.stop().await;
        self.server.clear();
        self.registered.clear();
        self.current_uri = None;
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cast::upnp::discovery;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    #[test]
    fn encodes_valid_wav_header() {
        let wav = encode_wav_16bit(44100, 2, &[0.0, 0.5, -0.5, 0.0]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 8);
    }

    /// Plays a soft 5-second test tone on your first discovered Sonos speaker with
    /// title, artist, album, and HTTPS cover art so you can inspect it in the Sonos app.
    #[tokio::test]
    #[ignore = "plays 5s test audio on a real LAN Sonos speaker"]
    async fn live_sonos_metadata_and_playback() {
        let found = std::thread::spawn(|| {
            let stop = AtomicBool::new(false);
            let mut found = Vec::new();
            std::thread::scope(|s| {
                s.spawn(|| {
                    std::thread::sleep(Duration::from_secs(4));
                    stop.store(true, Ordering::Relaxed);
                });
                discovery::search(&stop, Vec::new(), |list| found = list);
            });
            found
        })
        .join()
        .unwrap();

        let sonos = found
            .into_iter()
            .find(|d| d.sonos)
            .expect("no Sonos speaker found on LAN");
        println!("Connecting to Sonos: {} ({})", sonos.name, sonos.host);

        let mut session = UpnpSession::connect(&sonos).await.expect("connect");

        // 5-second soft 440 Hz stereo sine wave (low amplitude so it's gentle).
        let sr = 44100u32;
        let frames = sr as usize * 5;
        let mut pcm = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let t = i as f32 / sr as f32;
            let env = (t * 4.0).min(1.0) * ((5.0 - t) * 4.0).clamp(0.0, 1.0);
            let s = (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.12 * env;
            pcm.push(s);
            pcm.push(s);
        }
        let wav = encode_wav_16bit(sr, 2, &pcm);
        let (_key, url) = session.server.register(
            MediaEntry::Bytes { data: Arc::new(wav), mime: "audio/wav".into() },
            ".wav",
            session.controller.local_ip(),
        );
        println!("Serving test WAV at: {url}");

        let meta = TrackMeta {
            id: "mystify:test:tone".into(),
            title: "Mystify Sonos Test".into(),
            artist: "Mystify Desktop".into(),
            album: "Cast Verification".into(),
            artwork_url: Some("https://i.scdn.co/image/ab67616d0000b27349d694203245f241a1bcaa72".into()),
            media_url: url,
            mime: "audio/wav".into(),
            duration_secs: Some(5),
        };

        session.play_prepared(&meta).await.expect("play_prepared");
        tokio::time::sleep(Duration::from_secs(6)).await;
        let st = session.poll().await.expect("poll");
        println!("Transport after playback: {:?}, server hits: {}", st, session.server_hits());
        let _ = session.stop().await;
        assert!(session.server_hits() > 0, "Sonos did not fetch the audio (check Windows Firewall)");
    }
}

//! UPnP / DLNA and Sonos playback controller.
//!
//! For Sonos speakers, playback uses `x-rincon-queue:<uuid>#0` + `AddURIToQueue`
//! with unique DIDL item IDs so the Sonos app displays full track info and cover art.
//! For generic DLNA renderers, playback uses `SetAVTransportURI` + `SetNextAVTransportURI`.

use super::soap::{
    http_client, resolve_coordinator, soap_action, UpnpDevice, AV_TRANSPORT,
    GROUP_RENDERING_CONTROL, RENDERING_CONTROL,
};
use super::xml::{build_didl, format_timestamp, parse_timestamp, TrackMeta};
use crate::cast::media_server::route_address_for;
use std::net::Ipv4Addr;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransportState {
    pub state: String,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub current_uri: String,
}

pub struct UpnpController {
    client: reqwest::Client,
    device: UpnpDevice,
    local_ip: Ipv4Addr,
    sonos_queue_id: u64,
    queue_owned: bool,
}

impl UpnpController {
    /// Connects to `device` (resolving the Sonos group coordinator if grouped).
    pub async fn connect(device: &UpnpDevice) -> Result<Self, String> {
        let client = http_client();
        let resolved = resolve_coordinator(&client, device).await?;
        let local_ip = route_address_for(resolved.host, 1400)
            .ok_or_else(|| format!("could not determine LAN route to {}", resolved.host))?;
        Ok(Self {
            client,
            device: resolved,
            local_ip,
            sonos_queue_id: 0,
            queue_owned: false,
        })
    }

    pub fn device(&self) -> &UpnpDevice {
        &self.device
    }

    pub fn local_ip(&self) -> Ipv4Addr {
        self.local_ip
    }

    async fn av(&self, action: &str, args: &[(&str, &str)]) -> Result<super::soap::XmlNode, String> {
        let svc = self
            .device
            .services
            .get("AVTransport")
            .ok_or("receiver missing AVTransport service")?;
        let mut full = Vec::with_capacity(args.len() + 1);
        full.push(("InstanceID", "0"));
        full.extend_from_slice(args);
        let stype = if svc.service_type.is_empty() {
            AV_TRANSPORT
        } else {
            &svc.service_type
        };
        soap_action(&self.client, &svc.control_url, stype, action, &full).await
    }

    async fn rc(&self, action: &str, args: &[(&str, &str)]) -> Result<super::soap::XmlNode, String> {
        let (svc, is_group) = if self.device.sonos {
            if let Some(g) = self.device.services.get("GroupRenderingControl") {
                (g, true)
            } else {
                (
                    self.device
                        .services
                        .get("RenderingControl")
                        .ok_or("receiver missing RenderingControl service")?,
                    false,
                )
            }
        } else {
            (
                self.device
                    .services
                    .get("RenderingControl")
                    .ok_or("receiver missing RenderingControl service")?,
                false,
            )
        };

        let mapped_action = if is_group {
            if let Some(rest) = action.strip_prefix("Get") {
                format!("GetGroup{rest}")
            } else if let Some(rest) = action.strip_prefix("Set") {
                format!("SetGroup{rest}")
            } else {
                action.to_string()
            }
        } else {
            action.to_string()
        };

        let mut full = Vec::with_capacity(args.len() + 2);
        full.push(("InstanceID", "0"));
        if !is_group {
            full.push(("Channel", "Master"));
        }
        full.extend_from_slice(args);
        let stype = if !svc.service_type.is_empty() {
            svc.service_type.as_str()
        } else if is_group {
            GROUP_RENDERING_CONTROL
        } else {
            RENDERING_CONTROL
        };
        soap_action(&self.client, &svc.control_url, stype, &mapped_action, &full).await
    }

    /// Loads and starts playing `meta` immediately.
    pub async fn play_track(&mut self, meta: &TrackMeta) -> Result<(), String> {
        if self.device.sonos {
            let _ = self.av("RemoveAllTracksFromQueue", &[]).await;
            self.sonos_queue_id += 1;
            let didl = build_didl(meta, Some(self.sonos_queue_id));
            self.av(
                "AddURIToQueue",
                &[
                    ("EnqueuedURI", &meta.media_url),
                    ("EnqueuedURIMetaData", &didl),
                    ("DesiredFirstTrackNumberEnqueued", "1"),
                    ("EnqueueAsNext", "0"),
                ],
            )
            .await?;
            let queue_uri = format!("x-rincon-queue:{}#0", self.device.uuid);
            self.av(
                "SetAVTransportURI",
                &[("CurrentURI", &queue_uri), ("CurrentURIMetaData", "")],
            )
            .await?;
            let _ = self
                .av("Seek", &[("Unit", "TRACK_NR"), ("Target", "1")])
                .await;
            self.av("Play", &[("Speed", "1")]).await?;
            self.queue_owned = true;
        } else {
            let didl = build_didl(meta, None);
            self.av(
                "SetAVTransportURI",
                &[
                    ("CurrentURI", &meta.media_url),
                    ("CurrentURIMetaData", &didl),
                ],
            )
            .await?;
            self.av("Play", &[("Speed", "1")]).await?;
        }
        Ok(())
    }

    /// Queues the next track for gapless handoff.
    pub async fn queue_next(&mut self, meta: &TrackMeta) -> Result<(), String> {
        if self.device.sonos {
            self.sonos_queue_id += 1;
            let didl = build_didl(meta, Some(self.sonos_queue_id));
            self.av(
                "AddURIToQueue",
                &[
                    ("EnqueuedURI", &meta.media_url),
                    ("EnqueuedURIMetaData", &didl),
                    ("DesiredFirstTrackNumberEnqueued", "0"),
                    ("EnqueueAsNext", "0"),
                ],
            )
            .await?;
        } else {
            let didl = build_didl(meta, None);
            let _ = self
                .av(
                    "SetNextAVTransportURI",
                    &[("NextURI", &meta.media_url), ("NextURIMetaData", &didl)],
                )
                .await;
        }
        Ok(())
    }

    pub async fn pause(&self) -> Result<(), String> {
        self.av("Pause", &[]).await?;
        Ok(())
    }

    pub async fn resume(&self) -> Result<(), String> {
        self.av("Play", &[("Speed", "1")]).await?;
        Ok(())
    }

    pub async fn seek(&self, seconds: u64) -> Result<(), String> {
        let target = format_timestamp(seconds);
        self.av("Seek", &[("Unit", "REL_TIME"), ("Target", &target)]).await?;
        Ok(())
    }

    pub async fn stop(&mut self) -> Result<(), String> {
        self.av("Stop", &[]).await?;
        self.queue_owned = false;
        Ok(())
    }

    pub async fn set_volume(&self, percent: u8) -> Result<(), String> {
        let val = percent.min(100).to_string();
        self.rc("SetVolume", &[("DesiredVolume", &val)]).await?;
        Ok(())
    }

    pub async fn get_volume(&self) -> Result<u8, String> {
        let doc = self.rc("GetVolume", &[]).await?;
        let v = doc
            .first_text("CurrentVolume")
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(100);
        Ok(v.min(100))
    }

    pub async fn poll_state(&self) -> Result<TransportState, String> {
        let tinfo = self.av("GetTransportInfo", &[]).await?;
        let pinfo = self.av("GetPositionInfo", &[]).await?;
        Ok(TransportState {
            state: tinfo
                .first_text("CurrentTransportState")
                .unwrap_or("STOPPED")
                .to_string(),
            position_secs: pinfo
                .first_text("RelTime")
                .and_then(parse_timestamp)
                .unwrap_or(0.0),
            duration_secs: pinfo
                .first_text("TrackDuration")
                .and_then(parse_timestamp)
                .unwrap_or(0.0),
            current_uri: pinfo.first_text("TrackURI").unwrap_or("").to_string(),
        })
    }
}

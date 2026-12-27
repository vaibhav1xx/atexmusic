//! Google Cast devices in the list of devices.
use super::*;
use crate::connect::{ClusterView, ConnectState, DeviceKind, DeviceView};
use mystify_core::cast::Speaker;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MYSTIFY_FIXTURE and a GPU"]
async fn a_speaker_is_picked_and_playback_moves_there() {
    // Nothing listens on this port, so the device cannot be reached.
    let speaker = |name, model, capabilities, port| Speaker::new(name, model, capabilities, [127, 0, 0, 1].into(), port).unwrap();
    let kitchen = speaker("Kitchen speaker", "Nest Audio", "199172", 9);
    // This one takes its time.
    let slow = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let busy = speaker("Kitchen speaker", "Nest Audio", "199172", slow.local_addr().unwrap().port());
    let mut w = Walk::playing(NORMAL).await;
    let device = |id: &str, name: &str, kind| DeviceView { id: id.into(), name: name.into(), kind, can_play: true, can_transfer: true, can_be_controlled: true, ..Default::default() };
    let mut cluster = ClusterView { active_device_id: "pc".into(), devices: vec![device("pc", "EXPERTBOOK", DeviceKind::Computer), device("phone", "Xiaomi 17", DeviceKind::Phone)], ..Default::default() };
    cluster.devices[0].is_self = true;
    let state = |cluster: &ClusterView| ConnectState { local_id: "pc".into(), enabled: true, connected: true, cluster: Some(cluster.clone()), ..Default::default() };
    for skin in [Skin::Glass, Skin::Spotify] {
        w.app.0.set_skin(&mut w.host.ctx, skin);
        w.desk().extra.no_connect = false;
        w.desk().extra.connect_id = "pc".into();
        w.desk().v.connect = state(&cluster);
        w.desk().v.casting.speakers = vec![kitchen.clone(), speaker("Living room TV", "Chromecast", "4101", 9), speaker("Whole home", "Google Cast Group", "199204", 9)];
        w.desk().v.pane = Pane::Connect;
        w.wait().await;
        w.save(&format!("listed-{skin:?}"));
        w.click("Kitchen speaker");
        assert!(w.desk().v.casting.is_starting(&kitchen.id));
        w.wait().await;
        assert!(!w.desk().v.casting.is_starting(&kitchen.id));
        w.save(&format!("silent-{skin:?}"));

        w.desk().v.casting.speakers[0] = busy.clone();
        w.frames(1);
        w.click("Kitchen speaker");
        w.frames(1);
        let app = &mut w.app.0;
        app.cast_started(&mut w.host.ctx, &kitchen.id, Ok(()));
        w.frames(2);
        assert!(w.desk().v.connect_pending.is_none() && w.desk().v.casting.is_starting(&kitchen.id));
        w.save(&format!("starting-{skin:?}"));
        // Spotify lists it now.
        let mut listed = cluster.clone();
        listed.devices.push(device(&kitchen.id, "Kitchen speaker", DeviceKind::CastAudio));
        w.desk().v.connect = state(&listed);
        w.frames(2);
        assert_eq!(w.desk().v.connect_pending.as_ref().map(|p| p.0.as_str()), Some(kitchen.id.as_str()));
        listed.active_device_id = kitchen.id.clone();
        w.desk().v.connect = state(&listed);
        w.wait().await;
        assert!(w.desk().v.connect_pending.is_none());
        w.save(&format!("playing-{skin:?}"));
    }
}

//! PX4 events protocol: decodes MAVLink EVENT messages with PX4's generated
//! metadata and republishes them as `vehicle.text` — this is where PX4 says
//! *why* arming was refused. A small, self-contained example plugin.

mod decode;

use std::collections::HashMap;
use std::time::Instant;

use itads_sdk::prelude::*;

#[derive(Default)]
pub struct Px4EventsPlugin {
    /// PX4 repeats arming-check reports; show each distinct text once per 10 s.
    seen: HashMap<(u8, String), Instant>,
    decoded: u64,
}

impl Plugin for Px4EventsPlugin {
    fn manifest(&self) -> Manifest {
        Manifest::new("px4_events", "PX4 events")
            .describe("Turns PX4 MAVLink events into readable vehicle messages (arming checks, failsafes, calibration).")
            .method(MethodSpec::new("stats", "How many events were decoded").returns("{decoded, known_events}"))
            .publishes(&["vehicle.text"])
            .mavlink(MavFilter::ids(&[410])) // EVENT
    }

    fn on_mavlink(&mut self, ctx: &mut Ctx, f: &MavPacket) {
        let MavMessage::EVENT(d) = &f.msg else { return };
        if d.log_levels & 0x0f > 7 {
            return; // protocol/summary events (arming report bitfields), not for humans
        }
        let Some(text) = decode::decode(d.id, &d.arguments) else { return };
        let now = Instant::now();
        let key = (f.sysid, text.clone());
        if self.seen.get(&key).map(|t| now.duration_since(*t).as_secs() < 10).unwrap_or(false) {
            return;
        }
        self.seen.insert(key, now);
        self.decoded += 1;
        ctx.publish(
            "vehicle.text",
            json!({"sysid": f.sysid, "compid": f.compid, "severity": (d.log_levels & 0x0f) as u32, "text": text, "time": itads_sdk::now_unix(), "source": "px4_events"}),
        );
    }

    fn on_call(&mut self, ctx: &mut Ctx, method: &str, _p: &Params, reply: Reply) {
        match method {
            "stats" => ctx.ok(reply, json!({"decoded": self.decoded, "known_events": decode::known()})),
            _ => ctx.unknown(reply, method),
        }
    }
}

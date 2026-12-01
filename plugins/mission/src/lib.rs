#![allow(deprecated)]
//! Mission, geofence and rally lists over the MAVLink mission protocol.
//! ArduPilot's home item (seq 0) is hidden: callers always see real items.

mod proto;

use std::collections::HashMap;

use itads_sdk::prelude::*;
pub use proto::Item;
use proto::MissionState;

#[derive(Default)]
struct Pos {
    home: Option<(f64, f64, f64)>,
    here: Option<(f64, f64, f64)>,
}

#[derive(Default)]
pub struct MissionPlugin {
    states: HashMap<u8, MissionState>,
    pos: HashMap<u8, Pos>,
}

impl MissionPlugin {
    fn handle(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) -> Result<(), String> {
        let sysid = p.u8("sysid")?;
        let v = ctx.need_vehicle(sysid)?;
        let mt = p.f64_or("mission_type", 0.0) as u8;
        let st = self.states.entry(sysid).or_default();
        let mut vc = VehicleCtx::new(ctx, sysid, v.compid);
        match method {
            "download" => st.download(&mut vc, mt, reply),
            "upload" => {
                let items: Vec<Item> = serde_json::from_value(p.get("items").cloned().unwrap_or(json!([]))).map_err(|e| format!("bad items: {e}"))?;
                let pos = self.pos.get(&sysid);
                st.upload(&mut vc, mt, items, v.autopilot, pos.and_then(|p| p.home), pos.and_then(|p| p.here), reply)
            }
            "clear" => st.clear(&mut vc, mt, reply),
            "set_current" => {
                let seq = p.f64("seq")? as u16;
                // ArduPilot numbers include the home item.
                let seq = if v.autopilot == Autopilot::Ardupilot { seq + 1 } else { seq };
                #[allow(deprecated)]
                vc.send(MavMessage::MISSION_SET_CURRENT(MISSION_SET_CURRENT_DATA { seq, target_system: sysid, target_component: v.compid }));
                vc.reply(reply, json!({}));
            }
            _ => return Err(format!("unknown method mission.{method}")),
        }
        Ok(())
    }
}

impl Plugin for MissionPlugin {
    fn manifest(&self) -> Manifest {
        let mt = "0 mission, 1 geofence, 2 rally (default 0)";
        Manifest::new("mission", "Missions, fences, rally points")
            .describe("Reads and writes mission, geofence and rally lists. Items: {command, frame, p1..p4, x, y, z}; x/y in degrees for global frames, metres for local.")
            .method(MethodSpec::new("download", "Read a list from the vehicle").sysid().opt("mission_type", "integer", mt).returns("{items, home, mission_type}"))
            .method(MethodSpec::new("upload", "Write a list to the vehicle").sysid().opt("mission_type", "integer", mt).req("items", "array", "Mission items"))
            .method(MethodSpec::new("clear", "Erase a list on the vehicle").sysid().opt("mission_type", "integer", mt))
            .method(MethodSpec::new("set_current", "Jump to item seq (0-based, home excluded)").sysid().req("seq", "integer", "Item index"))
            .publishes(&["mission.progress", "mission.reached"])
            // MISSION_REQUEST, CURRENT, COUNT, ITEM_REACHED, ACK, REQUEST_INT, ITEM_INT, GLOBAL_POSITION_INT, HOME_POSITION
            .mavlink(MavFilter::ids(&[40, 42, 44, 46, 47, 51, 73, 33, 242]))
            .tick(100)
    }

    fn on_mavlink(&mut self, ctx: &mut Ctx, f: &MavPacket) {
        let Some(v) = ctx.vehicle(f.sysid) else { return };
        if f.compid != v.compid {
            return;
        }
        match &f.msg {
            MavMessage::HOME_POSITION(d) => {
                self.pos.entry(f.sysid).or_default().home = Some((d.latitude as f64 / 1e7, d.longitude as f64 / 1e7, d.altitude as f64 / 1000.0));
            }
            MavMessage::GLOBAL_POSITION_INT(d) if d.lat != 0 || d.lon != 0 => {
                self.pos.entry(f.sysid).or_default().here = Some((d.lat as f64 / 1e7, d.lon as f64 / 1e7, d.alt as f64 / 1000.0));
            }
            MavMessage::MISSION_ITEM_REACHED(d) => {
                let seq = if v.autopilot == Autopilot::Ardupilot { d.seq.saturating_sub(1) } else { d.seq };
                ctx.publish("mission.reached", json!({"sysid": f.sysid, "seq": seq}));
            }
            m => {
                if let Some(st) = self.states.get_mut(&f.sysid) {
                    st.on_msg(&mut VehicleCtx::new(ctx, f.sysid, v.compid), m, v.autopilot);
                }
            }
        }
    }

    fn on_tick(&mut self, ctx: &mut Ctx) {
        for (sysid, st) in self.states.iter_mut() {
            if let Some(v) = ctx.vehicle(*sysid) {
                st.tick(&mut VehicleCtx::new(ctx, *sysid, v.compid));
            }
        }
    }

    fn on_call(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) {
        if let Err(e) = self.handle(ctx, method, p, reply) {
            ctx.err(reply, e);
        }
    }
}

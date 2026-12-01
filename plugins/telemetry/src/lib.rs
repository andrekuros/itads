#![allow(deprecated)]
//! Telemetry: a live snapshot per vehicle (attitude, position, battery, GPS,
//! EKF, RC, servos…) published at 10 Hz on `telemetry.state`; the MAVLink
//! inspector; STATUSTEXT → `vehicle.text` plus message history; firmware
//! version; stream-rate requests for ArduPilot.

mod vehicle;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::{Duration, Instant};

use itads_sdk::prelude::*;
use serde_json::Map;
use vehicle::{MsgStat, Vehicle};

#[derive(Default)]
pub struct TelemetryPlugin {
    vehicles: BTreeMap<u8, Vehicle>,
    last_summary: String,
}

impl TelemetryPlugin {
    fn ensure(&mut self, v: &VehicleInfo) -> &mut Vehicle {
        self.vehicles.entry(v.sysid).or_insert_with(|| Vehicle {
            autopilot: v.autopilot,
            family: v.family,
            compid: v.compid,
            telem: Map::new(),
            dirty: true,
            msgs: BTreeMap::new(),
            texts: VecDeque::new(),
            firmware: None,
            statustext_buf: HashMap::new(),
            last_attitude: None,
            streams_requested: Instant::now() - Duration::from_secs(60),
        })
    }

    fn summaries(&self, ctx: &Ctx) -> Value {
        Value::Array(
            ctx.vehicles()
                .into_iter()
                .map(|v| {
                    let mut s = json!(v);
                    let t = self.vehicles.get(&v.sysid);
                    s["firmware"] = json!(t.and_then(|t| t.firmware.clone()));
                    s["modes"] = json!(modes::available_modes(v.autopilot, v.family));
                    s
                })
                .collect(),
        )
    }

    /// AUTOPILOT_VERSION, HOME_POSITION and (ArduPilot) data-stream rates.
    fn request_streams(ctx: &mut Ctx, v: &VehicleInfo) {
        for id in [148.0f32, 242.0] {
            ctx.send_mavlink(v.sysid, MavMessage::COMMAND_LONG(COMMAND_LONG_DATA {
                param1: id, param2: 0., param3: 0., param4: 0., param5: 0., param6: 0., param7: 0.,
                command: MavCmd::MAV_CMD_REQUEST_MESSAGE, target_system: v.sysid, target_component: v.compid, confirmation: 0,
            }));
        }
        if v.autopilot != Autopilot::Ardupilot {
            return;
        }
        // Mission Planner's rates for a fast link.
        let streams = [
            (MavDataStream::MAV_DATA_STREAM_RAW_SENSORS, 2),
            (MavDataStream::MAV_DATA_STREAM_EXTENDED_STATUS, 4),
            (MavDataStream::MAV_DATA_STREAM_RC_CHANNELS, 4),
            (MavDataStream::MAV_DATA_STREAM_POSITION, 8),
            (MavDataStream::MAV_DATA_STREAM_EXTRA1, 20),
            (MavDataStream::MAV_DATA_STREAM_EXTRA2, 8),
            (MavDataStream::MAV_DATA_STREAM_EXTRA3, 4),
        ];
        for (s, hz) in streams {
            ctx.send_mavlink(v.sysid, MavMessage::REQUEST_DATA_STREAM(REQUEST_DATA_STREAM_DATA {
                req_message_rate: hz, target_system: v.sysid, target_component: v.compid, req_stream_id: s, start_stop: 1,
            }));
        }
    }

    fn statustext(&mut self, ctx: &mut Ctx, sysid: u8, compid: u8, d: &STATUSTEXT_DATA) {
        let Some(v) = self.vehicles.get_mut(&sysid) else { return };
        let raw = String::from_utf8_lossy(&<[u8; 50]>::from(d.text.clone())).trim_end_matches('\0').to_string();
        // Multi-chunk texts share an id; the last chunk is shorter than 50 bytes.
        let text = if d.id != 0 {
            let s = v.statustext_buf.entry(d.id).or_default();
            s.push_str(&raw);
            if raw.len() >= 50 {
                return;
            }
            v.statustext_buf.remove(&d.id).unwrap_or_default()
        } else {
            raw
        };
        ctx.publish(
            "vehicle.text",
            json!({"sysid": sysid, "compid": compid, "severity": d.severity as u32, "text": text.trim_end(), "time": itads_sdk::now_unix(), "source": "statustext"}),
        );
    }

    fn inspector(v: &Vehicle) -> Value {
        let now = Instant::now();
        Value::Array(
            v.msgs
                .iter()
                .map(|(name, s)| {
                    let n = s.window.iter().filter(|t| now.duration_since(**t).as_secs_f32() <= 2.0).count();
                    json!({"name": name, "id": s.last.message_id(), "compid": s.compid, "count": s.count, "hz": n as f32 / 2.0, "fields": serde_json::to_value(&s.last).unwrap_or(Value::Null)})
                })
                .collect(),
        )
    }

    fn handle(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) -> Result<(), String> {
        if method == "vehicles" {
            let s = self.summaries(ctx);
            ctx.ok(reply, s);
            return Ok(());
        }
        let sysid = p.u8("sysid")?;
        let info = ctx.need_vehicle(sysid)?;
        match method {
            "get" => {
                let t = self.vehicles.get(&sysid).map(|v| Value::Object(v.telem.clone())).unwrap_or(json!({}));
                ctx.ok(reply, t);
            }
            "inspector" => {
                let r = self.vehicles.get(&sysid).map(Self::inspector).unwrap_or(json!([]));
                ctx.ok(reply, r);
            }
            "texts" => {
                let r: Vec<Value> = self.vehicles.get(&sysid).map(|v| v.texts.iter().cloned().collect()).unwrap_or_default();
                ctx.ok(reply, json!(r));
            }
            "request_streams" => {
                Self::request_streams(ctx, &info);
                if let Some(v) = self.vehicles.get_mut(&sysid) {
                    v.streams_requested = Instant::now();
                }
                ctx.ok(reply, json!({}));
            }
            _ => return Err(format!("unknown method telemetry.{method}")),
        }
        Ok(())
    }
}

impl Plugin for TelemetryPlugin {
    fn manifest(&self) -> Manifest {
        Manifest::new("telemetry", "Telemetry")
            .describe("Live vehicle state, MAVLink inspector and message log.")
            .method(MethodSpec::new("vehicles", "All vehicles with mode, armed, firmware and selectable modes"))
            .method(MethodSpec::new("get", "Latest telemetry snapshot").sysid())
            .method(MethodSpec::new("inspector", "Every message type seen: rate, count and decoded fields").sysid())
            .method(MethodSpec::new("texts", "Recent vehicle messages (STATUSTEXT, PX4 events, warnings)").sysid())
            .method(MethodSpec::new("request_streams", "Ask the vehicle for telemetry streams again").sysid())
            .publishes(&["telemetry.state", "telemetry.vehicles", "vehicle.text"])
            .subscribe(&["host.vehicle_added", "host.vehicle_reconnected", "host.vehicles", "vehicle.text"])
            .mavlink(MavFilter::All)
            .tick(100)
    }

    fn on_event(&mut self, ctx: &mut Ctx, topic: &str, data: &Value) {
        match topic {
            "host.vehicle_added" | "host.vehicle_reconnected" => {
                let Some(v) = data.get("sysid").and_then(|s| s.as_u64()).and_then(|s| ctx.vehicle(s as u8)) else { return };
                self.ensure(&v).streams_requested = Instant::now();
                Self::request_streams(ctx, &v);
            }
            "host.vehicles" => {}
            "vehicle.text" => {
                let Some(sysid) = data.get("sysid").and_then(|s| s.as_u64()) else { return };
                if let Some(v) = self.vehicles.get_mut(&(sysid as u8)) {
                    v.texts.push_back(data.clone());
                    if v.texts.len() > 300 {
                        v.texts.pop_front();
                    }
                }
            }
            _ => {}
        }
        if topic.starts_with("host.vehicle") {
            let s = self.summaries(ctx);
            let txt = s.to_string();
            if txt != self.last_summary {
                self.last_summary = txt;
                ctx.publish("telemetry.vehicles", s);
            }
        }
    }

    fn on_mavlink(&mut self, ctx: &mut Ctx, f: &MavPacket) {
        let Some(info) = ctx.vehicle(f.sysid) else { return };
        let v = self.ensure(&info);
        let now = Instant::now();
        let name = f.msg.message_name();
        let e = v.msgs.entry(name.to_string()).or_insert_with(|| MsgStat { count: 0, window: VecDeque::new(), last: f.msg.clone(), compid: f.compid });
        e.count += 1;
        e.last = f.msg.clone();
        e.compid = f.compid;
        e.window.push_back(now);
        while e.window.len() > 1 && now.duration_since(e.window[0]).as_secs_f32() > 2.0 {
            e.window.pop_front();
        }
        if let MavMessage::STATUSTEXT(d) = &f.msg {
            return self.statustext(ctx, f.sysid, f.compid, d);
        }
        if f.compid == v.compid {
            let had_fw = v.firmware.is_some();
            v.ingest(&f.msg);
            if !had_fw && v.firmware.is_some() {
                let s = self.summaries(ctx);
                self.last_summary = s.to_string();
                ctx.publish("telemetry.vehicles", s);
            }
        }
    }

    fn on_tick(&mut self, ctx: &mut Ctx) {
        for (sysid, v) in self.vehicles.iter_mut() {
            if v.dirty {
                v.dirty = false;
                ctx.publish("telemetry.state", json!({"sysid": sysid, "d": v.telem}));
            }
        }
        // ArduPilot forgets stream rates after a reboot: ask again when ATTITUDE stops.
        let stale: Vec<VehicleInfo> = ctx
            .vehicles()
            .into_iter()
            .filter(|i| i.online && i.autopilot == Autopilot::Ardupilot)
            .filter(|i| {
                self.vehicles.get(&i.sysid).map(|v| v.last_attitude.map(|t| t.elapsed() > Duration::from_secs(3)).unwrap_or(true) && v.streams_requested.elapsed() > Duration::from_secs(5)).unwrap_or(false)
            })
            .collect();
        for i in stale {
            Self::request_streams(ctx, &i);
            if let Some(v) = self.vehicles.get_mut(&i.sysid) {
                v.streams_requested = Instant::now();
            }
        }
    }

    fn on_call(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) {
        if let Err(e) = self.handle(ctx, method, p, reply) {
            ctx.err(reply, e);
        }
    }
}

//! Per-vehicle telemetry decoding into a JSON snapshot.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::Instant;

use itads_sdk::prelude::*;
use serde_json::Map;

pub(crate) struct MsgStat {
    pub count: u64,
    pub window: VecDeque<Instant>,
    pub last: MavMessage,
    pub compid: u8,
}

pub(crate) struct Vehicle {
    pub autopilot: Autopilot,
    pub family: Family,
    pub compid: u8,
    pub telem: Map<String, Value>,
    pub dirty: bool,
    pub msgs: BTreeMap<String, MsgStat>,
    pub texts: VecDeque<Value>,
    pub firmware: Option<String>,
    pub statustext_buf: HashMap<u16, String>,
    pub last_attitude: Option<Instant>,
    pub streams_requested: Instant,
}

impl Vehicle {
    pub(crate) fn set(&mut self, k: &str, v: Value) {
        // Trim float noise: telemetry goes to the UI ten times a second.
        let v = match v {
            Value::Number(n) if n.is_f64() => {
                let x = n.as_f64().unwrap();
                json!(if x.abs() >= 1000.0 { (x * 100.0).round() / 100.0 } else { (x * 1e4).round() / 1e4 })
            }
            Value::Array(a) => Value::Array(a.into_iter().map(|e| match e.as_f64() { Some(x) if e.is_f64() => json!((x * 1e4).round() / 1e4), _ => e }).collect()),
            o => o,
        };
        self.telem.insert(k.to_string(), v);
        self.dirty = true;
    }

    pub(crate) fn ingest(&mut self, msg: &MavMessage) {
        match msg {
            MavMessage::HEARTBEAT(hb) => {
                let armed = hb.base_mode.contains(MavModeFlag::MAV_MODE_FLAG_SAFETY_ARMED);
                self.set("armed", json!(armed));
                self.set("mode", json!(modes::mode_name(self.autopilot, self.family, hb.custom_mode)));
                self.set("system_status", json!(hb.system_status as u32));
            }
            MavMessage::SYS_STATUS(d) => {
                self.set("voltage", json!(d.voltage_battery as f32 / 1000.0));
                if d.current_battery >= 0 {
                    self.set("current", json!(d.current_battery as f32 / 100.0));
                }
                self.set("battery_pct", json!(d.battery_remaining));
                self.set("load", json!(d.load as f32 / 10.0));
                self.set("sensors_present", json!(d.onboard_control_sensors_present.bits()));
                self.set("sensors_enabled", json!(d.onboard_control_sensors_enabled.bits()));
                self.set("sensors_health", json!(d.onboard_control_sensors_health.bits()));
                self.set("drop_rate", json!(d.drop_rate_comm as f32 / 100.0));
            }
            MavMessage::GLOBAL_POSITION_INT(d) => {
                if d.lat != 0 || d.lon != 0 {
                    self.telem.insert("lat".into(), json!(d.lat as f64 / 1e7));
                    self.telem.insert("lon".into(), json!(d.lon as f64 / 1e7));
                }
                self.set("alt_msl", json!(d.alt as f32 / 1000.0));
                self.set("alt_rel", json!(d.relative_alt as f32 / 1000.0));
                self.set("vn", json!(d.vx as f32 / 100.0));
                self.set("ve", json!(d.vy as f32 / 100.0));
                self.set("vd", json!(d.vz as f32 / 100.0));
                if d.hdg != u16::MAX {
                    self.set("heading", json!(d.hdg as f32 / 100.0));
                }
                self.set("time_boot", json!(d.time_boot_ms as f64 / 1000.0));
            }
            MavMessage::GPS_RAW_INT(d) => {
                self.set("gps_fix", json!(d.fix_type as u32));
                self.set("gps_sats", json!(d.satellites_visible));
                if d.eph != u16::MAX {
                    self.set("gps_hdop", json!(d.eph as f32 / 100.0));
                }
            }
            MavMessage::VFR_HUD(d) => {
                self.set("airspeed", json!(d.airspeed));
                self.set("groundspeed", json!(d.groundspeed));
                self.set("climb", json!(d.climb));
                self.set("throttle", json!(d.throttle));
                if !self.telem.contains_key("heading") || self.autopilot != Autopilot::Ardupilot {
                    self.set("heading", json!(d.heading));
                }
            }
            MavMessage::LOCAL_POSITION_NED(d) => {
                self.set("x", json!(d.x));
                self.set("y", json!(d.y));
                self.set("z", json!(d.z));
                self.set("vx", json!(d.vx));
                self.set("vy", json!(d.vy));
                self.set("vz", json!(d.vz));
            }
            MavMessage::RC_CHANNELS(d) => {
                let ch = [
                    d.chan1_raw, d.chan2_raw, d.chan3_raw, d.chan4_raw, d.chan5_raw, d.chan6_raw,
                    d.chan7_raw, d.chan8_raw, d.chan9_raw, d.chan10_raw, d.chan11_raw, d.chan12_raw,
                    d.chan13_raw, d.chan14_raw, d.chan15_raw, d.chan16_raw, d.chan17_raw, d.chan18_raw,
                ];
                let n = (d.chancount as usize).clamp(8, 18);
                self.set("rc", json!(ch[..n]));
                self.set("rssi", json!(d.rssi));
            }
            MavMessage::SERVO_OUTPUT_RAW(d) if d.port == 0 => {
                let s = [
                    d.servo1_raw, d.servo2_raw, d.servo3_raw, d.servo4_raw, d.servo5_raw,
                    d.servo6_raw, d.servo7_raw, d.servo8_raw, d.servo9_raw, d.servo10_raw,
                    d.servo11_raw, d.servo12_raw, d.servo13_raw, d.servo14_raw, d.servo15_raw,
                    d.servo16_raw,
                ];
                self.set("servo", json!(s));
            }
            MavMessage::NAV_CONTROLLER_OUTPUT(d) => {
                self.set("nav_roll", json!(d.nav_roll));
                self.set("nav_pitch", json!(d.nav_pitch));
                self.set("nav_bearing", json!(d.nav_bearing));
                self.set("target_bearing", json!(d.target_bearing));
                self.set("wp_dist", json!(d.wp_dist));
                self.set("alt_error", json!(d.alt_error));
                self.set("xtrack_error", json!(d.xtrack_error));
            }
            MavMessage::MISSION_CURRENT(d) => {
                // ArduPilot counts the home item; the UI never sees it.
                let seq = if self.autopilot == Autopilot::Ardupilot { d.seq.saturating_sub(1) } else { d.seq };
                self.set("wp_seq", json!(seq));
                if d.total != u16::MAX && d.total != 0 {
                    let total = if self.autopilot == Autopilot::Ardupilot { d.total.saturating_sub(1) } else { d.total };
                    self.set("wp_total", json!(total));
                }
            }
            MavMessage::HOME_POSITION(d) => {
                let h = (d.latitude as f64 / 1e7, d.longitude as f64 / 1e7, d.altitude as f64 / 1000.0);
                self.set("home", json!({"lat": h.0, "lon": h.1, "alt": h.2}));
            }
            MavMessage::BATTERY_STATUS(d) if d.id == 0 => {
                if d.current_consumed >= 0 {
                    self.set("mah", json!(d.current_consumed));
                }
                let cells: Vec<f32> = d
                    .voltages
                    .iter()
                    .filter(|v| **v != u16::MAX && **v != 0)
                    .map(|v| *v as f32 / 1000.0)
                    .collect();
                if cells.len() > 1 {
                    self.set("cells", json!(cells));
                }
            }
            MavMessage::EKF_STATUS_REPORT(d) => {
                self.set("ekf_flags", json!(d.flags.bits()));
                self.set(
                    "ekf",
                    json!([d.velocity_variance, d.pos_horiz_variance, d.pos_vert_variance, d.compass_variance, d.terrain_alt_variance]),
                );
            }
            MavMessage::VIBRATION(d) => {
                self.set("vibe", json!([d.vibration_x, d.vibration_y, d.vibration_z]));
                self.set("clip", json!([d.clipping_0, d.clipping_1, d.clipping_2]));
            }
            MavMessage::DISTANCE_SENSOR(d) => {
                if d.orientation == MavSensorOrientation::MAV_SENSOR_ROTATION_PITCH_270 {
                    self.set("rangefinder", json!(d.current_distance as f32 / 100.0));
                }
            }
            MavMessage::RANGEFINDER(d) => self.set("rangefinder", json!(d.distance)),
            MavMessage::OPTICAL_FLOW(d) => self.set("flow_quality", json!(d.quality)),
            MavMessage::WIND(d) => {
                self.set("wind_dir", json!(d.direction));
                self.set("wind_speed", json!(d.speed));
            }
            MavMessage::EXTENDED_SYS_STATE(d) => {
                self.set("landed_state", json!(d.landed_state as u32));
            }
            MavMessage::AUTOPILOT_VERSION(d) => {
                let v = d.flight_sw_version;
                let kind = match v & 0xff { 0 => "-dev", 64 => "-alpha", 128 => "-beta", 192 => "-rc", _ => "" };
                let git: String = d.flight_custom_version.iter().take_while(|c| **c != 0).map(|c| *c as char).collect();
                self.firmware = Some(format!("{}.{}.{}{kind} {git}", (v >> 24) & 0xff, (v >> 16) & 0xff, (v >> 8) & 0xff).trim().to_string());
            }
            MavMessage::ATTITUDE(_) => {}
            _ => {}
        }
        if let MavMessage::ATTITUDE(d) = msg {
            self.last_attitude = Some(Instant::now());
            self.set("roll", json!(d.roll.to_degrees()));
            self.set("pitch", json!(d.pitch.to_degrees()));
            self.set("yaw", json!(d.yaw.to_degrees()));
            self.set("rollspeed", json!(d.rollspeed.to_degrees()));
            self.set("pitchspeed", json!(d.pitchspeed.to_degrees()));
            self.set("yawspeed", json!(d.yawspeed.to_degrees()));
        }
    }
}

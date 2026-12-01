#![allow(deprecated)]
//! Flight actions and the command service: arm, modes, takeoff, reposition,
//! local position targets, manual control, and `flight.command` — COMMAND_LONG
//! with acknowledgement tracking and retries, used by other plugins too.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use itads_sdk::prelude::*;

struct Pending {
    sysid: u8,
    command: MavCmd,
    msg: MavMessage,
    tries: u8,
    max_tries: u8,
    timeout: Duration,
    deadline: Instant,
    reply: Reply,
}

#[derive(Default, Clone, Copy)]
struct Pos {
    alt_msl: Option<f64>,
    alt_rel: Option<f64>,
    home_alt: Option<f64>,
}

#[derive(Default)]
pub struct FlightPlugin {
    pending: Vec<Pending>,
    pos: HashMap<u8, Pos>,
}

pub fn cmd_long(sysid: u8, compid: u8, command: MavCmd, p: [f32; 7]) -> MavMessage {
    MavMessage::COMMAND_LONG(COMMAND_LONG_DATA {
        param1: p[0], param2: p[1], param3: p[2], param4: p[3], param5: p[4], param6: p[5], param7: p[6],
        command, target_system: sysid, target_component: compid, confirmation: 0,
    })
}

impl FlightPlugin {
    fn command(&mut self, ctx: &mut Ctx, v: &VehicleInfo, command: MavCmd, p: [f32; 7], reply: Reply, max_tries: u8, timeout: Duration) {
        let msg = cmd_long(v.sysid, v.compid, command, p);
        ctx.send_mavlink(v.sysid, msg.clone());
        self.pending.push(Pending { sysid: v.sysid, command, msg, tries: 1, max_tries, timeout, deadline: Instant::now() + timeout, reply });
    }
    fn cmd(&mut self, ctx: &mut Ctx, v: &VehicleInfo, command: MavCmd, p: [f32; 7], reply: Reply) {
        self.command(ctx, v, command, p, reply, 3, Duration::from_millis(1500));
    }

    fn set_mode(&mut self, ctx: &mut Ctx, v: &VehicleInfo, mode: &str, reply: Reply) -> Result<(), String> {
        let (p1, p2, p3) = modes::set_mode_params(v.autopilot, v.family, mode).ok_or(format!("unknown mode {mode}"))?;
        self.cmd(ctx, v, MavCmd::MAV_CMD_DO_SET_MODE, [p1, p2, p3, 0., 0., 0., 0.], reply);
        Ok(())
    }

    fn handle(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) -> Result<(), String> {
        let sysid = p.u8("sysid")?;
        let v = ctx.need_vehicle(sysid)?;
        match method {
            "arm" => {
                let arm = p.bool_or("arm", true);
                let p2 = if p.bool_or("force", false) { 21196.0 } else { 0.0 };
                self.cmd(ctx, &v, MavCmd::MAV_CMD_COMPONENT_ARM_DISARM, [arm as u8 as f32, p2, 0., 0., 0., 0., 0.], reply);
            }
            "set_mode" => self.set_mode(ctx, &v, p.str("mode")?, reply)?,
            "action" => {
                let action = p.str("action")?;
                let (ap, fam) = (v.autopilot, v.family);
                let mode = match (action, ap, fam) {
                    ("land", Autopilot::Px4, _) => "LAND",
                    ("land", _, Family::Plane) => "QLAND",
                    ("land", _, _) => "LAND",
                    ("rtl", Autopilot::Px4, _) => "RETURN",
                    ("rtl", _, _) => "RTL",
                    ("hold", Autopilot::Px4, _) => "HOLD",
                    ("hold", _, Family::Rover) => "HOLD",
                    ("hold", _, Family::Sub) => "POSHOLD",
                    ("hold", _, _) => "LOITER",
                    ("mission_start", Autopilot::Px4, _) => "MISSION",
                    ("mission_start", _, _) => "AUTO",
                    ("guided", Autopilot::Px4, _) => "HOLD",
                    ("guided", _, _) => "GUIDED",
                    _ => return Err(format!("unknown action {action} (land, rtl, hold, mission_start, guided)")),
                };
                if action == "mission_start" && ap == Autopilot::Ardupilot {
                    self.set_mode(ctx, &v, mode, Reply::NONE)?;
                    self.cmd(ctx, &v, MavCmd::MAV_CMD_MISSION_START, [0.; 7], reply);
                } else {
                    self.set_mode(ctx, &v, mode, reply)?;
                }
            }
            "takeoff" => {
                let alt = p.f64_or("alt", 5.0) as f32;
                if v.autopilot == Autopilot::Px4 {
                    let base = self.pos.get(&sysid).and_then(|x| x.alt_msl).unwrap_or(0.0) as f32 - self.pos.get(&sysid).and_then(|x| x.alt_rel).unwrap_or(0.0) as f32;
                    self.cmd(ctx, &v, MavCmd::MAV_CMD_NAV_TAKEOFF, [-1., 0., 0., f32::NAN, f32::NAN, f32::NAN, base + alt], reply);
                } else {
                    self.cmd(ctx, &v, MavCmd::MAV_CMD_NAV_TAKEOFF, [0., 0., 0., f32::NAN, 0., 0., alt], reply);
                }
            }
            "goto" => {
                let (lat, lon) = (p.f64("lat")?, p.f64("lon")?);
                let alt = p.f64_or("alt", 10.0) as f32;
                // PX4 wants AMSL (MAV_FRAME_GLOBAL); ArduPilot takes relative altitude.
                let (frame, z) = if v.autopilot == Autopilot::Px4 {
                    let pos = self.pos.get(&sysid).copied().unwrap_or_default();
                    let home = pos.home_alt.or_else(|| Some(pos.alt_msl? - pos.alt_rel?)).unwrap_or(0.0) as f32;
                    (MavFrame::MAV_FRAME_GLOBAL, home + alt)
                } else {
                    (MavFrame::MAV_FRAME_GLOBAL_RELATIVE_ALT, alt)
                };
                let msg = MavMessage::COMMAND_INT(COMMAND_INT_DATA {
                    param1: -1.0, param2: 1.0, param3: 0.0, param4: f32::NAN, // p2 bit0: switch to guided/hold
                    x: (lat * 1e7) as i32, y: (lon * 1e7) as i32, z,
                    command: MavCmd::MAV_CMD_DO_REPOSITION, target_system: sysid, target_component: v.compid,
                    frame, current: 0, autocontinue: 0,
                });
                ctx.send_mavlink(sysid, msg.clone());
                let timeout = Duration::from_millis(1500);
                self.pending.push(Pending { sysid, command: MavCmd::MAV_CMD_DO_REPOSITION, msg, tries: 1, max_tries: 3, timeout, deadline: Instant::now() + timeout, reply });
            }
            "goto_local" => {
                let (x, y, z) = (p.f32("x")?, p.f32("y")?, p.f32("z")?);
                let yaw = p.opt_f64("yaw").map(|y| (y as f32).to_radians());
                let mut mask = PositionTargetTypemask::POSITION_TARGET_TYPEMASK_VX_IGNORE
                    | PositionTargetTypemask::POSITION_TARGET_TYPEMASK_VY_IGNORE
                    | PositionTargetTypemask::POSITION_TARGET_TYPEMASK_VZ_IGNORE
                    | PositionTargetTypemask::POSITION_TARGET_TYPEMASK_AX_IGNORE
                    | PositionTargetTypemask::POSITION_TARGET_TYPEMASK_AY_IGNORE
                    | PositionTargetTypemask::POSITION_TARGET_TYPEMASK_AZ_IGNORE
                    | PositionTargetTypemask::POSITION_TARGET_TYPEMASK_YAW_RATE_IGNORE;
                if yaw.is_none() {
                    mask |= PositionTargetTypemask::POSITION_TARGET_TYPEMASK_YAW_IGNORE;
                }
                ctx.send_mavlink(sysid, MavMessage::SET_POSITION_TARGET_LOCAL_NED(SET_POSITION_TARGET_LOCAL_NED_DATA {
                    time_boot_ms: 0, x, y, z, vx: 0., vy: 0., vz: 0., afx: 0., afy: 0., afz: 0.,
                    yaw: yaw.unwrap_or(0.), yaw_rate: 0., type_mask: mask,
                    target_system: sysid, target_component: v.compid, coordinate_frame: MavFrame::MAV_FRAME_LOCAL_NED,
                }));
                ctx.ok(reply, json!({}));
            }
            "command" => {
                let c = p.f64("command")? as u32;
                let cmd = MavCmd::from_u32(c).ok_or(format!("unknown command {c}"))?;
                let mut prm = [0f32; 7];
                if let Some(a) = p.get("params").and_then(|v| v.as_array()) {
                    for (i, x) in a.iter().take(7).enumerate() {
                        prm[i] = x.as_f64().map(|x| x as f32).unwrap_or(f32::NAN);
                    }
                }
                let retries = p.f64_or("retries", 3.0).max(1.0) as u8;
                let timeout = Duration::from_secs_f64(p.f64_or("timeout", 1.5));
                self.command(ctx, &v, cmd, prm, reply, retries, timeout);
            }
            "reboot" => {
                self.command(ctx, &v, MavCmd::MAV_CMD_PREFLIGHT_REBOOT_SHUTDOWN, [1., 0., 0., 0., 0., 0., 0.], reply, 1, Duration::from_secs(3));
            }
            "message_interval" => {
                let id = p.f64("msg_id")? as f32;
                let hz = p.f64_or("hz", 0.0);
                let us = if hz <= 0.0 { -1.0 } else { (1e6 / hz) as f32 };
                self.cmd(ctx, &v, MavCmd::MAV_CMD_SET_MESSAGE_INTERVAL, [id, us, 0., 0., 0., 0., 0.], reply);
            }
            "manual_control" => {
                let g = |k: &str, d: f64| p.f64_or(k, d).clamp(-1000.0, 1000.0) as i16;
                ctx.send_mavlink(sysid, MavMessage::MANUAL_CONTROL(MANUAL_CONTROL_DATA {
                    x: g("x", 0.0), y: g("y", 0.0), z: g("z", 500.0), r: g("r", 0.0),
                    buttons: p.f64_or("buttons", 0.0) as u16, target: sysid, ..Default::default()
                }));
                ctx.ok(reply, json!({}));
            }
            "rc_override" => {
                let ch: Vec<u16> = p.get("channels").and_then(|v| v.as_array()).map(|a| a.iter().map(|v| v.as_u64().unwrap_or(0) as u16).collect()).unwrap_or_default();
                let c = |i: usize| ch.get(i).copied().unwrap_or(0);
                ctx.send_mavlink(sysid, MavMessage::RC_CHANNELS_OVERRIDE(RC_CHANNELS_OVERRIDE_DATA {
                    chan1_raw: c(0), chan2_raw: c(1), chan3_raw: c(2), chan4_raw: c(3), chan5_raw: c(4), chan6_raw: c(5), chan7_raw: c(6), chan8_raw: c(7),
                    target_system: sysid, target_component: v.compid, ..Default::default()
                }));
                ctx.ok(reply, json!({}));
            }
            _ => return Err(format!("unknown method flight.{method}")),
        }
        Ok(())
    }
}

impl Plugin for FlightPlugin {
    fn manifest(&self) -> Manifest {
        Manifest::new("flight", "Flight actions & commands")
            .describe("Arming, modes, takeoff, reposition and the COMMAND_LONG service (acknowledged, retried) other plugins build on.")
            .method(MethodSpec::new("arm", "Arm or disarm").sysid().opt("arm", "boolean", "true to arm (default), false to disarm").opt("force", "boolean", "Skip pre-arm checks"))
            .method(MethodSpec::new("set_mode", "Change flight mode by name").sysid().req("mode", "string", "e.g. GUIDED, LOITER, POSITION, HOLD"))
            .method(MethodSpec::new("action", "Autopilot-independent action").sysid().req("action", "string", "land | rtl | hold | mission_start | guided"))
            .method(MethodSpec::new("takeoff", "Take off (vehicle must be armed; ArduPilot: GUIDED)").sysid().opt("alt", "number", "Metres above home (default 5)"))
            .method(MethodSpec::new("goto", "Fly to a point (switches to GUIDED / HOLD)").sysid().req("lat", "number", "deg").req("lon", "number", "deg").opt("alt", "number", "Metres above home"))
            .method(MethodSpec::new("goto_local", "Position target in local NED (GUIDED / OFFBOARD)").sysid().req("x", "number", "North m").req("y", "number", "East m").req("z", "number", "Down m (negative is up)").opt("yaw", "number", "deg"))
            .method(MethodSpec::new("command", "Send COMMAND_LONG and wait for COMMAND_ACK").sysid().req("command", "integer", "MAV_CMD id").opt("params", "array", "param1..7 (null = NaN)").opt("retries", "integer", "Attempts (default 3)").opt("timeout", "number", "Seconds per attempt (default 1.5)"))
            .method(MethodSpec::new("reboot", "Reboot the flight controller").sysid())
            .method(MethodSpec::new("message_interval", "Set a message's stream rate").sysid().req("msg_id", "integer", "MAVLink message id").opt("hz", "number", "Rate (0 = default)"))
            .method(MethodSpec::new("manual_control", "MANUAL_CONTROL (joystick), fire-and-forget").sysid().opt("x", "integer", "pitch -1000..1000").opt("y", "integer", "roll").opt("z", "integer", "throttle 0..1000").opt("r", "integer", "yaw").opt("buttons", "integer", "bitmask"))
            .method(MethodSpec::new("rc_override", "RC_CHANNELS_OVERRIDE").sysid().req("channels", "array", "PWM per channel (0 = release)"))
            .publishes(&["flight.cmd_progress"])
            .mavlink(MavFilter::ids(&[77, 33, 242])) // COMMAND_ACK, GLOBAL_POSITION_INT, HOME_POSITION
            .tick(100)
    }

    fn on_mavlink(&mut self, ctx: &mut Ctx, f: &MavPacket) {
        match &f.msg {
            MavMessage::GLOBAL_POSITION_INT(d) => {
                let p = self.pos.entry(f.sysid).or_default();
                p.alt_msl = Some(d.alt as f64 / 1000.0);
                p.alt_rel = Some(d.relative_alt as f64 / 1000.0);
            }
            MavMessage::HOME_POSITION(d) => self.pos.entry(f.sysid).or_default().home_alt = Some(d.altitude as f64 / 1000.0),
            MavMessage::COMMAND_ACK(a) => {
                let Some(i) = self.pending.iter().position(|c| c.sysid == f.sysid && c.command == a.command) else { return };
                if a.result == MavResult::MAV_RESULT_IN_PROGRESS {
                    let c = &mut self.pending[i];
                    c.deadline = Instant::now() + Duration::from_secs(30);
                    c.max_tries = c.tries;
                    let r = c.reply.0;
                    ctx.publish("flight.cmd_progress", json!({"sysid": f.sysid, "command": a.command as u32, "progress": a.progress, "call": r}));
                    return;
                }
                let c = self.pending.remove(i);
                if a.result == MavResult::MAV_RESULT_ACCEPTED {
                    ctx.ok(c.reply, json!({"result": a.result as u32}));
                } else {
                    let name = format!("{:?}", a.result).trim_start_matches("MAV_RESULT_").to_string();
                    ctx.err(c.reply, format!("{:?}: {}", c.command, name));
                }
            }
            _ => {}
        }
    }

    fn on_tick(&mut self, ctx: &mut Ctx) {
        let now = Instant::now();
        let mut i = 0;
        while i < self.pending.len() {
            if now >= self.pending[i].deadline {
                if self.pending[i].tries >= self.pending[i].max_tries {
                    let c = self.pending.remove(i);
                    ctx.err(c.reply, format!("{:?}: no response", c.command));
                    continue;
                }
                let c = &mut self.pending[i];
                c.tries += 1;
                c.deadline = now + c.timeout;
                let mut msg = c.msg.clone();
                if let MavMessage::COMMAND_LONG(d) = &mut msg {
                    d.confirmation = c.tries - 1;
                }
                let s = c.sysid;
                ctx.send_mavlink(s, msg);
            }
            i += 1;
        }
    }

    fn on_call(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) {
        if let Err(e) = self.handle(ctx, method, p, reply) {
            ctx.err(reply, e);
        }
    }
}

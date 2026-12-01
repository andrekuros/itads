//! Calibration and bench tests. Shows plugin-to-plugin calls: every command
//! goes through `flight.command` (acknowledged, retried), and the answer is
//! relayed to the original caller.

use std::collections::HashMap;

use itads_sdk::prelude::*;

#[derive(Default)]
pub struct SetupPlugin {
    /// call tag → reply to the original caller
    waiting: HashMap<u64, Reply>,
    next_tag: u64,
}

impl SetupPlugin {
    fn command(&mut self, ctx: &mut Ctx, sysid: u8, cmd: MavCmd, p: [f32; 7], retries: u8, timeout: f64, reply: Reply) {
        self.next_tag += 1;
        self.waiting.insert(self.next_tag, reply);
        let params: Vec<Value> = p.iter().map(|x| if x.is_nan() { Value::Null } else { json!(x) }).collect();
        ctx.call("flight.command", json!({"sysid": sysid, "command": cmd as u32, "params": params, "retries": retries, "timeout": timeout}), self.next_tag);
    }

    fn handle(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) -> Result<(), String> {
        let sysid = p.u8("sysid")?;
        ctx.need_vehicle(sysid)?;
        match method {
            "calibrate" => {
                let kind = p.str("kind")?;
                let mut c = [0f32; 7];
                match kind {
                    "gyro" => c[0] = 1.0,
                    "mag" => c[1] = 1.0,
                    "baro" => c[2] = 1.0,
                    "accel" => c[4] = 1.0,
                    "level" => c[4] = 2.0,
                    "accel_simple" => c[4] = 4.0,
                    "airspeed" => c[5] = 1.0,
                    _ => return Err(format!("unknown calibration {kind}")),
                }
                // Calibrations must not be repeated by retries.
                self.command(ctx, sysid, MavCmd::MAV_CMD_PREFLIGHT_CALIBRATION, c, 1, 20.0, reply);
            }
            "accel_pos" => self.command(ctx, sysid, MavCmd::MAV_CMD_ACCELCAL_VEHICLE_POS, [p.f32("pos")?, 0., 0., 0., 0., 0., 0.], 1, 3.0, reply),
            "mag_cal" => match p.str("action")? {
                "start" => self.command(ctx, sysid, MavCmd::MAV_CMD_DO_START_MAG_CAL, [0., 1., 1., 0., 0., 0., 0.], 3, 1.5, reply),
                "accept" => self.command(ctx, sysid, MavCmd::MAV_CMD_DO_ACCEPT_MAG_CAL, [0.; 7], 3, 1.5, reply),
                "cancel" => self.command(ctx, sysid, MavCmd::MAV_CMD_DO_CANCEL_MAG_CAL, [0.; 7], 3, 1.5, reply),
                "fixed_yaw" => self.command(ctx, sysid, MavCmd::MAV_CMD_FIXED_MAG_CAL_YAW, [p.f32("yaw").unwrap_or(0.), 0., 0., 0., 0., 0., 0.], 3, 1.5, reply),
                a => return Err(format!("unknown action {a} (start, accept, cancel, fixed_yaw)")),
            },
            "motor_test" => {
                let motor = p.f32("motor")?;
                let thr = p.f64_or("throttle", 5.0) as f32;
                let dur = p.f64_or("duration", 2.0) as f32;
                let count = p.f64_or("count", 0.0) as f32;
                // p2 = 0: throttle in percent
                self.command(ctx, sysid, MavCmd::MAV_CMD_DO_MOTOR_TEST, [motor, 0.0, thr, dur, count, 0.0, 0.0], 1, 3.0, reply);
            }
            _ => return Err(format!("unknown method setup.{method}")),
        }
        Ok(())
    }
}

impl Plugin for SetupPlugin {
    fn manifest(&self) -> Manifest {
        Manifest::new("setup", "Calibration & bench tests")
            .describe("Sensor calibrations (accelerometer, compass, gyro, baro, airspeed) and motor test.")
            .method(MethodSpec::new("calibrate", "Start a calibration").sysid().req("kind", "string", "gyro | accel | level | accel_simple | mag | baro | airspeed"))
            .method(MethodSpec::new("accel_pos", "Confirm the current 6-position accel step (ArduPilot)").sysid().req("pos", "integer", "Position number from setup.accelcal_pos"))
            .method(MethodSpec::new("mag_cal", "Onboard compass calibration (ArduPilot)").sysid().req("action", "string", "start | accept | cancel | fixed_yaw").opt("yaw", "number", "Heading for fixed_yaw (deg)"))
            .method(MethodSpec::new("motor_test", "Spin motors (props off!)").sysid().req("motor", "integer", "First motor (1 = A)").opt("throttle", "number", "Percent").opt("duration", "number", "Seconds").opt("count", "integer", "Motors in sequence"))
            .publishes(&["setup.accelcal_pos", "setup.mag_progress", "setup.mag_report"])
            .mavlink(MavFilter::ids(&[76, 191, 192])) // COMMAND_LONG (from vehicle), MAG_CAL_PROGRESS, MAG_CAL_REPORT
    }

    fn on_mavlink(&mut self, ctx: &mut Ctx, f: &MavPacket) {
        let s = f.sysid;
        match &f.msg {
            MavMessage::COMMAND_LONG(d) if d.command == MavCmd::MAV_CMD_ACCELCAL_VEHICLE_POS => {
                ctx.publish("setup.accelcal_pos", json!({"sysid": s, "pos": d.param1 as u32}))
            }
            MavMessage::MAG_CAL_PROGRESS(d) => ctx.publish(
                "setup.mag_progress",
                json!({"sysid": s, "compass": d.compass_id, "pct": d.completion_pct, "status": d.cal_status as u32, "attempt": d.attempt}),
            ),
            MavMessage::MAG_CAL_REPORT(d) => ctx.publish(
                "setup.mag_report",
                json!({"sysid": s, "compass": d.compass_id, "status": d.cal_status as u32, "fitness": d.fitness, "autosaved": d.autosaved, "ofs": [d.ofs_x, d.ofs_y, d.ofs_z]}),
            ),
            _ => {}
        }
    }

    fn on_call_result(&mut self, ctx: &mut Ctx, tag: u64, result: Result<Value, String>) {
        if let Some(r) = self.waiting.remove(&tag) {
            ctx.reply(r, result);
        }
    }

    fn on_call(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) {
        if let Err(e) = self.handle(ctx, method, p, reply) {
            ctx.err(reply, e);
        }
    }
}

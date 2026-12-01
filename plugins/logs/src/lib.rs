//! On-board logs (ArduPilot DataFlash .bin, PX4 .ulg): list, download with gap
//! recovery, erase. Files land in `<data-dir>/logs/` and are served at `/files/logs/`.

mod proto;

use std::collections::HashMap;

use itads_sdk::prelude::*;
use proto::LogState;

#[derive(Default)]
pub struct LogsPlugin {
    states: HashMap<u8, LogState>,
}

fn list_dir(ctx: &Ctx, sub: &str) -> Vec<Value> {
    let dir = ctx.host.data_dir.join(sub);
    let mut v: Vec<Value> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let md = e.metadata().ok()?;
                    let name = e.file_name().to_string_lossy().to_string();
                    md.is_file().then(|| json!({"name": name, "size": md.len(), "url": format!("/files/{sub}/{name}")}))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b["name"].as_str().cmp(&a["name"].as_str()));
    v
}

impl LogsPlugin {
    fn handle(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) -> Result<(), String> {
        if method == "files" {
            let r = json!({"logs": list_dir(ctx, "logs"), "tlogs": list_dir(ctx, "tlog")});
            ctx.ok(reply, r);
            return Ok(());
        }
        let sysid = p.u8("sysid")?;
        let v = ctx.need_vehicle(sysid)?;
        let dir = ctx.data_dir();
        let st = self.states.entry(sysid).or_default();
        let mut vc = VehicleCtx::new(ctx, sysid, v.compid);
        match method {
            "list" => st.list(&mut vc, reply),
            "download" => {
                let ext = if v.autopilot == Autopilot::Px4 { "ulg" } else { "bin" };
                st.download(&mut vc, p.f64("log")? as u16, dir, ext, reply)
            }
            "cancel" => {
                st.cancel(&mut vc);
                vc.reply(reply, json!({}));
            }
            "erase" => {
                vc.send(MavMessage::LOG_ERASE(LOG_ERASE_DATA { target_system: sysid, target_component: v.compid }));
                vc.reply(reply, json!({}));
            }
            _ => return Err(format!("unknown method logs.{method}")),
        }
        Ok(())
    }
}

impl Plugin for LogsPlugin {
    fn manifest(&self) -> Manifest {
        Manifest::new("logs", "On-board logs")
            .describe("Lists, downloads and erases logs stored on the flight controller.")
            .method(MethodSpec::new("list", "Logs on the vehicle").sysid().returns("[{id, size, time_utc}]"))
            .method(MethodSpec::new("download", "Download one log (progress on logs.progress)").sysid().req("log", "integer", "Log id").returns("{file, url, size, seconds}"))
            .method(MethodSpec::new("cancel", "Stop a running download").sysid())
            .method(MethodSpec::new("erase", "Erase all logs on the vehicle").sysid())
            .method(MethodSpec::new("files", "Logs and tlogs stored on the ground station").returns("{logs, tlogs}"))
            .publishes(&["logs.progress"])
            .mavlink(MavFilter::ids(&[118, 120])) // LOG_ENTRY, LOG_DATA
            .tick(100)
    }

    fn on_mavlink(&mut self, ctx: &mut Ctx, f: &MavPacket) {
        let Some(v) = ctx.vehicle(f.sysid) else { return };
        if let Some(st) = self.states.get_mut(&f.sysid) {
            st.on_msg(&mut VehicleCtx::new(ctx, f.sysid, v.compid), &f.msg);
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

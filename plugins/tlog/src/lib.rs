//! Telemetry log recorder: every MAVLink frame, both directions, in the
//! standard .tlog format (8-byte big-endian µs timestamp + raw frame), readable
//! by pymavlink, MAVExplorer, Mission Planner and QGC.

use std::fs::File;
use std::io::{BufWriter, Write};

use itads_sdk::prelude::*;

#[derive(Default)]
pub struct TlogPlugin {
    file: Option<BufWriter<File>>,
    name: Option<String>,
    /// Set when recording is enabled; the file is created on the first
    /// frame from a vehicle, so idle launches leave no empty logs.
    dir: Option<std::path::PathBuf>,
    frames: u64,
    bytes: u64,
}

/// `YYYYMMDD-HHMMSS` (UTC) without a date crate.
pub fn utc_stamp(secs: u64) -> String {
    let days = secs / 86400;
    let rem = secs % 86400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}{mo:02}{d:02}-{h:02}{m:02}{s:02}")
}

impl Plugin for TlogPlugin {
    fn manifest(&self) -> Manifest {
        Manifest::new("tlog", "Telemetry log recorder")
            .describe("Records all MAVLink traffic to <data-dir>/tlog/*.tlog (served at /files/tlog/).")
            .method(MethodSpec::new("status", "Current file and counters").returns("{file, url, frames, bytes}"))
            .mavlink(MavFilter::All)
            .mavlink_outgoing()
            .tick(1000)
    }

    fn start(&mut self, ctx: &mut Ctx) -> anyhow::Result<()> {
        if ctx.config.get("enabled").and_then(|v| v.as_bool()) == Some(false) {
            return Ok(());
        }
        self.dir = Some(ctx.data_dir());
        Ok(())
    }

    fn on_mavlink(&mut self, _ctx: &mut Ctx, f: &MavPacket) {
        if self.file.is_none() && !f.outgoing {
            if let Some(dir) = &self.dir {
                let name = format!("{}.tlog", utc_stamp(itads_sdk::now_unix() as u64));
                let path = dir.join(&name);
                match File::create(&path) {
                    Ok(file) => {
                        tracing::info!("telemetry log: {}", path.display());
                        self.file = Some(BufWriter::new(file));
                        self.name = Some(name);
                    }
                    Err(e) => {
                        tracing::warn!("telemetry log {}: {e}", path.display());
                        self.dir = None;
                    }
                }
            }
        }
        if let Some(w) = self.file.as_mut() {
            let us = (f.time * 1e6) as u64;
            let _ = w.write_all(&us.to_be_bytes());
            let _ = w.write_all(&f.raw);
            self.frames += 1;
            self.bytes += 8 + f.raw.len() as u64;
        }
    }

    fn on_tick(&mut self, _ctx: &mut Ctx) {
        if let Some(w) = self.file.as_mut() {
            let _ = w.flush();
        }
    }

    fn on_call(&mut self, ctx: &mut Ctx, method: &str, _p: &Params, reply: Reply) {
        match method {
            "status" => {
                let url = self.name.as_ref().map(|n| format!("/files/tlog/{n}"));
                ctx.ok(reply, json!({"file": self.name, "url": url, "frames": self.frames, "bytes": self.bytes}))
            }
            _ => ctx.unknown(reply, method),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn utc() {
        assert_eq!(super::utc_stamp(0), "19700101-000000");
        assert_eq!(super::utc_stamp(1_764_288_000), "20251128-000000");
    }
}

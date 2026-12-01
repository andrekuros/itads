//! On-board (DataFlash / ULog) log listing and download over MAVLink.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use itads_sdk::mavlink::dialects::ardupilotmega::*;
use serde_json::{json, Value};

use itads_sdk::{Reply as Waiter, VehicleCtx as Ctx};

const CHUNK: usize = 90;

struct Listing {
    waiter: Waiter,
    last_rx: Instant,
    expected: Option<u16>,
    tries: u8,
}

struct Download {
    id: u16,
    size: usize,
    data: Vec<u8>,
    have: Vec<bool>,
    received: usize,
    last_rx: Instant,
    last_progress: Instant,
    started: Instant,
    stalls: u32,
    progress_at_stall: usize,
    waiter: Waiter,
    path: PathBuf,
}

#[derive(Default)]
pub struct LogState {
    entries: BTreeMap<u16, (u32, u32)>, // id -> (size, time_utc)
    listing: Option<Listing>,
    dl: Option<Download>,
}

impl LogState {
    pub fn list(&mut self, ctx: &mut Ctx, waiter: Waiter) {
        self.entries.clear();
        self.listing = Some(Listing { waiter, last_rx: Instant::now(), expected: None, tries: 0 });
        ctx.send(MavMessage::LOG_REQUEST_LIST(LOG_REQUEST_LIST_DATA {
            start: 0,
            end: 0xffff,
            target_system: ctx.sysid,
            target_component: ctx.compid,
        }));
    }

    fn list_json(&self) -> Value {
        Value::Array(
            self.entries
                .iter()
                .map(|(id, (size, t))| json!({"id": id, "size": size, "time_utc": t}))
                .collect(),
        )
    }

    pub fn download(&mut self, ctx: &mut Ctx, id: u16, dir: PathBuf, ext: &str, waiter: Waiter) {
        if self.dl.is_some() {
            return ctx.reply_err(waiter, "a log download is already running");
        }
        let Some((size, t)) = self.entries.get(&id).copied() else {
            return ctx.reply_err(waiter, "unknown log id (list logs first)");
        };
        let _ = std::fs::create_dir_all(&dir);
        let stamp = if t > 0 { format!("_{t}") } else { String::new() };
        let path = dir.join(format!("sys{}_log{}{}.{ext}", ctx.sysid, id, stamp));
        let size = size as usize;
        let chunks = size.div_ceil(CHUNK);
        self.dl = Some(Download {
            id,
            size,
            data: vec![0; size],
            have: vec![false; chunks],
            received: 0,
            last_rx: Instant::now(),
            last_progress: Instant::now(),
            started: Instant::now(),
            stalls: 0,
            progress_at_stall: 0,
            waiter,
            path,
        });
        ctx.send(MavMessage::LOG_REQUEST_DATA(LOG_REQUEST_DATA_DATA {
            ofs: 0,
            count: 0xffff_ffff,
            id,
            target_system: ctx.sysid,
            target_component: ctx.compid,
        }));
    }

    pub fn cancel(&mut self, ctx: &mut Ctx) {
        if let Some(d) = self.dl.take() {
            ctx.reply_err(d.waiter, "cancelled");
        }
        ctx.send(MavMessage::LOG_REQUEST_END(LOG_REQUEST_END_DATA { target_system: ctx.sysid, target_component: ctx.compid }));
    }

    pub fn on_msg(&mut self, ctx: &mut Ctx, msg: &MavMessage) {
        match msg {
            MavMessage::LOG_ENTRY(e) => {
                if let Some(l) = self.listing.as_mut() {
                    l.last_rx = Instant::now();
                    l.expected = Some(e.num_logs);
                    if e.num_logs > 0 {
                        self.entries.insert(e.id, (e.size, e.time_utc));
                    }
                    if self.entries.len() >= e.num_logs as usize {
                        let l = self.listing.take().unwrap();
                        let v = self.list_json();
                        ctx.reply(l.waiter, v);
                    }
                }
            }
            MavMessage::LOG_DATA(d) => {
                let Some(dl) = self.dl.as_mut() else { return };
                if d.id != dl.id {
                    return;
                }
                dl.last_rx = Instant::now();
                let ofs = d.ofs as usize;
                let n = (d.count as usize).min(CHUNK);
                if ofs % CHUNK == 0 && ofs < dl.size && n > 0 {
                    let i = ofs / CHUNK;
                    if !dl.have[i] {
                        let end = (ofs + n).min(dl.size);
                        dl.data[ofs..end].copy_from_slice(&d.data[..end - ofs]);
                        dl.have[i] = true;
                        dl.received += end - ofs;
                    }
                }
                if dl.last_progress.elapsed() > Duration::from_millis(300) {
                    dl.last_progress = Instant::now();
                    let rate = dl.received as f64 / dl.started.elapsed().as_secs_f64().max(0.001);
                    ctx.publish("logs.progress", json!({"sysid": ctx.sysid, "id": dl.id, "received": dl.received, "size": dl.size, "rate": rate}));
                }
                if dl.have.iter().all(|h| *h) {
                    self.finish(ctx);
                }
            }
            _ => {}
        }
    }

    fn finish(&mut self, ctx: &mut Ctx) {
        let dl = self.dl.take().unwrap();
        ctx.send(MavMessage::LOG_REQUEST_END(LOG_REQUEST_END_DATA { target_system: ctx.sysid, target_component: ctx.compid }));
        match std::fs::write(&dl.path, &dl.data) {
            Ok(()) => {
                let secs = dl.started.elapsed().as_secs_f64();
                let name = dl.path.file_name().unwrap().to_string_lossy().to_string();
                tracing::info!("sys {}: log {} saved ({} bytes, {:.1}s)", ctx.sysid, dl.id, dl.size, secs);
                ctx.reply(dl.waiter, json!({"file": name, "url": format!("/files/logs/{name}"), "size": dl.size, "seconds": secs}));
            }
            Err(e) => ctx.reply_err(dl.waiter, &format!("write {}: {e}", dl.path.display())),
        }
    }

    pub fn tick(&mut self, ctx: &mut Ctx) {
        if let Some(l) = self.listing.as_mut() {
            if l.last_rx.elapsed() > Duration::from_millis(1500) {
                if l.expected.is_none() && l.tries < 2 {
                    l.tries += 1;
                    l.last_rx = Instant::now();
                    ctx.send(MavMessage::LOG_REQUEST_LIST(LOG_REQUEST_LIST_DATA {
                        start: 0,
                        end: 0xffff,
                        target_system: ctx.sysid,
                        target_component: ctx.compid,
                    }));
                } else {
                    let l = self.listing.take().unwrap();
                    let v = self.list_json();
                    ctx.reply(l.waiter, v);
                }
            }
        }
        if let Some(dl) = self.dl.as_mut() {
            if dl.last_rx.elapsed() > Duration::from_millis(300) {
                dl.last_rx = Instant::now();
                // Only give up after many quiet periods with no new data at all.
                if dl.received > dl.progress_at_stall {
                    dl.stalls = 0;
                    dl.progress_at_stall = dl.received;
                } else {
                    dl.stalls += 1;
                }
                if dl.stalls > 30 {
                    let d = self.dl.take().unwrap();
                    return ctx.reply_err(d.waiter, "log download stalled");
                }
                // Fast links (UDP) drop packets while the vehicle streams flat out:
                // ask again for the span between the first and last missing chunk.
                let first = dl.have.iter().position(|h| !*h);
                let last = dl.have.iter().rposition(|h| !*h);
                if let (Some(a), Some(b)) = (first, last) {
                    ctx.send(MavMessage::LOG_REQUEST_DATA(LOG_REQUEST_DATA_DATA {
                        ofs: (a * CHUNK) as u32,
                        count: ((b - a + 1) * CHUNK) as u32,
                        id: dl.id,
                        target_system: ctx.sysid,
                        target_component: ctx.compid,
                    }));
                }
            }
        }
    }
}

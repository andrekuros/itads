//! MAVLink parameter protocol: full download with gap filling, and
//! confirmed writes with retry. Handles PX4's byte-wise integer encoding.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use itads_sdk::mavlink::dialects::ardupilotmega::*;
use itads_sdk::prelude::FromPrimitive;
use serde_json::{json, Value};

use itads_sdk::{Reply as Waiter, VehicleCtx as Ctx};

#[derive(Clone, Debug)]
pub struct Param {
    pub value: f64,
    pub ptype: u8,
    pub index: u16,
}

struct PendingSet {
    value: f64,
    ptype: u8,
    tries: u8,
    deadline: Instant,
    waiters: Vec<Waiter>,
}

pub struct ParamStore {
    bytewise: bool,
    pub values: BTreeMap<String, Param>,
    total: u16,
    seen: Vec<bool>,
    fetching: bool,
    started: Instant,
    last_rx: Instant,
    last_progress: Instant,
    rounds: u32,
    list_requests: u32,
    fetch_waiters: Vec<Waiter>,
    pending: HashMap<String, PendingSet>,
    pub complete: bool,
}

fn is_int(t: u8) -> bool {
    (1..=8).contains(&t)
}

impl ParamStore {
    pub fn new(bytewise: bool) -> Self {
        ParamStore {
            bytewise,
            values: BTreeMap::new(),
            total: 0,
            seen: Vec::new(),
            fetching: false,
            started: Instant::now(),
            last_rx: Instant::now(),
            last_progress: Instant::now(),
            rounds: 0,
            list_requests: 0,
            fetch_waiters: Vec::new(),
            pending: HashMap::new(),
            complete: false,
        }
    }
    pub fn total(&self) -> u16 {
        self.total
    }
    pub fn received(&self) -> usize {
        self.seen.iter().filter(|s| **s).count()
    }

    fn decode(&self, raw: f32, t: u8) -> f64 {
        if !self.bytewise || !is_int(t) {
            // Shortest decimal that round-trips the f32 (0.3, not 0.30000001192…).
            return if is_int(t) { raw.round() as f64 } else { f32_to_f64(raw) };
        }
        let b = raw.to_bits();
        match t {
            1 => (b & 0xff) as f64,
            2 => (b as u8 as i8) as f64,
            3 => (b & 0xffff) as f64,
            4 => (b as u16 as i16) as f64,
            5 => b as f64,
            6 => (b as i32) as f64,
            _ => f32_to_f64(raw),
        }
    }

    fn encode(&self, v: f64, t: u8) -> f32 {
        if !self.bytewise || !is_int(t) {
            return v as f32;
        }
        let bits: u32 = match t {
            1 => (v as u8) as u32,
            2 => (v as i8) as u8 as u32,
            3 => (v as u16) as u32,
            4 => (v as i16) as u16 as u32,
            5 => v as u32,
            6 => (v as i32) as u32,
            _ => return v as f32,
        };
        f32::from_bits(bits)
    }

    pub fn as_json(&self) -> Value {
        let m: serde_json::Map<String, Value> = self
            .values
            .iter()
            .map(|(k, p)| (k.clone(), json!({"v": p.value, "t": p.ptype, "i": p.index})))
            .collect();
        Value::Object(m)
    }

    pub fn start_fetch(&mut self, ctx: &mut Ctx, waiter: Option<Waiter>) {
        if let Some(w) = waiter {
            self.fetch_waiters.push(w);
        }
        if self.fetching {
            return;
        }
        self.fetching = true;
        self.complete = false;
        self.values.clear();
        self.total = 0;
        self.seen.clear();
        self.rounds = 0;
        self.list_requests = 1;
        self.started = Instant::now();
        self.last_rx = Instant::now();
        ctx.send(MavMessage::PARAM_REQUEST_LIST(PARAM_REQUEST_LIST_DATA {
            target_system: ctx.sysid,
            target_component: ctx.compid,
        }));
    }

    pub fn set(&mut self, ctx: &mut Ctx, name: &str, value: f64, waiter: Waiter) {
        let ptype = match self.values.get(name) {
            Some(p) => p.ptype,
            None => {
                ctx.reply_err(waiter, &format!("unknown parameter {name}"));
                return;
            }
        };
        let e = self.pending.entry(name.to_string()).or_insert(PendingSet {
            value,
            ptype,
            tries: 0,
            deadline: Instant::now(),
            waiters: vec![],
        });
        e.value = value;
        e.tries = 1;
        e.deadline = Instant::now() + Duration::from_millis(1200);
        e.waiters.push(waiter);
        let raw = self.encode(value, ptype);
        send_set(ctx, name, raw, ptype);
    }

    pub fn on_value(&mut self, ctx: &mut Ctx, d: &PARAM_VALUE_DATA) {
        let name = d.param_id.to_str().unwrap_or("").trim_end_matches('\0').to_string();
        if name.is_empty() || name == "_HASH_CHECK" {
            return;
        }
        let t = d.param_type as u8;
        let value = self.decode(d.param_value, t);
        self.last_rx = Instant::now();
        if d.param_count > 0 && d.param_count != u16::MAX && d.param_count != self.total {
            self.total = d.param_count;
            self.seen.resize(self.total as usize, false);
        }
        if (d.param_index as usize) < self.seen.len() {
            self.seen[d.param_index as usize] = true;
        }
        let changed = self.values.get(&name).map(|p| p.value != value).unwrap_or(true);
        self.values.insert(name.clone(), Param { value, ptype: t, index: d.param_index });

        if let Some(p) = self.pending.get(&name) {
            let ok = (p.value - value).abs() <= 1e-6_f64.max(p.value.abs() * 1e-6)
                || (p.value as f32 == value as f32);
            let p = self.pending.remove(&name).unwrap();
            for w in p.waiters {
                if ok {
                    ctx.reply(w, json!({"name": name, "value": value}));
                } else {
                    ctx.reply_err(w, &format!("{name}: vehicle kept {value} (rejected or clamped)"));
                }
            }
        }
        if !self.fetching && changed {
            ctx.publish("params.changed", json!({"sysid": ctx.sysid, "name": name, "value": value, "type": t}));
        }
        if self.fetching && self.total > 0 && self.received() >= self.total as usize {
            self.finish(ctx);
        }
    }

    fn finish(&mut self, ctx: &mut Ctx) {
        self.fetching = false;
        self.complete = true;
        let n = self.values.len();
        let dt = self.started.elapsed().as_secs_f32();
        tracing::info!("sys {}: {} parameters in {:.1}s", ctx.sysid, n, dt);
        ctx.publish("params.done", json!({"sysid": ctx.sysid, "count": n, "missing": self.total as usize - self.received().min(self.total as usize)}));
        for w in std::mem::take(&mut self.fetch_waiters) {
            ctx.reply(w, json!({"count": n, "seconds": dt}));
        }
    }

    pub fn tick(&mut self, ctx: &mut Ctx) {
        let now = Instant::now();
        if self.fetching {
            if now.duration_since(self.last_progress) > Duration::from_millis(250) {
                self.last_progress = now;
                ctx.publish("params.progress", json!({"sysid": ctx.sysid, "received": self.received(), "total": self.total}));
            }
            let quiet = now.duration_since(self.last_rx);
            if self.total == 0 {
                if quiet > Duration::from_secs(3) {
                    if self.list_requests >= 4 {
                        self.fetching = false;
                        for w in std::mem::take(&mut self.fetch_waiters) {
                            ctx.reply_err(w, "no PARAM_VALUE received");
                        }
                    } else {
                        self.list_requests += 1;
                        self.last_rx = now;
                        ctx.send(MavMessage::PARAM_REQUEST_LIST(PARAM_REQUEST_LIST_DATA {
                            target_system: ctx.sysid,
                            target_component: ctx.compid,
                        }));
                    }
                }
            } else if quiet > Duration::from_millis(700) {
                self.rounds += 1;
                self.last_rx = now;
                let missing: Vec<usize> =
                    self.seen.iter().enumerate().filter(|(_, s)| !**s).map(|(i, _)| i).take(25).collect();
                if missing.is_empty() || self.rounds > 60 {
                    self.finish(ctx);
                } else {
                    for i in missing {
                        ctx.send(MavMessage::PARAM_REQUEST_READ(PARAM_REQUEST_READ_DATA {
                            param_index: i as i16,
                            target_system: ctx.sysid,
                            target_component: ctx.compid,
                            param_id: "".into(),
                        }));
                    }
                }
            }
        }
        let due: Vec<String> =
            self.pending.iter().filter(|(_, p)| now > p.deadline).map(|(k, _)| k.clone()).collect();
        for name in due {
            let p = self.pending.get_mut(&name).unwrap();
            if p.tries >= 3 {
                let p = self.pending.remove(&name).unwrap();
                for w in p.waiters {
                    ctx.reply_err(w, &format!("{name}: no confirmation from vehicle"));
                }
            } else {
                p.tries += 1;
                p.deadline = now + Duration::from_millis(1200);
                let (v, t) = (p.value, p.ptype);
                let raw = self.encode(v, t);
                send_set(ctx, &name, raw, t);
            }
        }
    }
}

pub fn f32_to_f64(x: f32) -> f64 {
    if x.is_finite() {
        x.to_string().parse().unwrap_or(x as f64)
    } else {
        0.0
    }
}

fn send_set(ctx: &mut Ctx, name: &str, raw: f32, ptype: u8) {
    ctx.send(MavMessage::PARAM_SET(PARAM_SET_DATA {
        param_value: raw,
        target_system: ctx.sysid,
        target_component: ctx.compid,
        param_id: name.into(),
        param_type: MavParamType::from_u8(ptype).unwrap_or(MavParamType::MAV_PARAM_TYPE_REAL32),
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bytewise_roundtrip() {
        let s = ParamStore::new(true);
        assert_eq!(s.decode(0.3f32, 9), 0.3);
        for (v, t) in [(-5.0, 6u8), (70000.0, 6), (200.0, 1), (-3.0, 2), (1.5, 9)] {
            assert_eq!(s.decode(s.encode(v, t), t), v);
        }
        let c = ParamStore::new(false);
        assert_eq!(c.decode(c.encode(42.0, 6), 6), 42.0);
    }
}

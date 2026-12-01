//! # ITA-DS plugin SDK
//!
//! Everything in ITA-DS (telemetry, parameters, missions, calibration,
//! logs, firmware…) is a [`Plugin`]. The host owns the MAVLink links and
//! routes three kinds of traffic between plugins, the UI and external
//! programs:
//!
//! * **calls** — `plugin.method` with JSON params, answered once ([`Reply`]);
//! * **events** — JSON published on dotted topics (`telemetry.state`), with
//!   `*` wildcards for subscribers;
//! * **MAVLink** — decoded frames from vehicles (filtered by message id), and
//!   messages sent to a vehicle by system id.
//!
//! A plugin is a plain struct. The host runs each one in its own task and
//! calls its handlers one at a time, so plugin state needs no locks.
//!
//! ```ignore
//! use itads_sdk::prelude::*;
//!
//! struct Hello { count: u64 }
//!
//! impl Plugin for Hello {
//!     fn manifest(&self) -> Manifest {
//!         Manifest::new("hello", "Hello world")
//!             .method(MethodSpec::new("count", "Heartbeats seen so far"))
//!             .mavlink(MavFilter::ids(&[0])) // HEARTBEAT
//!     }
//!     fn on_mavlink(&mut self, _ctx: &mut Ctx, _f: &MavPacket) { self.count += 1; }
//!     fn on_call(&mut self, ctx: &mut Ctx, method: &str, _p: &Params, reply: Reply) {
//!         match method {
//!             "count" => ctx.ok(reply, json!(self.count)),
//!             _ => ctx.unknown(reply, method),
//!         }
//!     }
//! }
//! ```

pub mod modes;
mod params;
mod plugin;
mod host;

pub use host::{CallFrom, Ctx, HostHandle, HostMsg, MavPacket, VehicleCtx, VehicleInfo, VehicleTable};
pub use params::Params;
pub use plugin::{Manifest, MavFilter, MethodSpec, ParamSpec, Plugin, Reply};

pub use mavlink;
pub use serde_json;
pub use axum;

/// Everything a plugin usually needs.
pub mod prelude {
    pub use crate::modes::{self, Autopilot, Family};
    pub use crate::{Ctx, HostHandle, Manifest, MavFilter, MavPacket, MethodSpec, Params, Plugin, Reply, VehicleCtx, VehicleInfo};
    pub use mavlink::dialects::ardupilotmega::*;
    pub use mavlink::Message as _;
    pub use num_traits::FromPrimitive;
    pub use serde_json::{json, Value};
}

/// Wall-clock seconds since the Unix epoch.
pub fn now_unix() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// True if `topic` matches `pattern` (`*` matches one segment, a trailing `**`
/// or bare `*` at the end matches the rest: `telemetry.*`, `*.text`, `*`).
pub fn topic_matches(pattern: &str, topic: &str) -> bool {
    if pattern == "*" || pattern == "**" || pattern == topic {
        return true;
    }
    let p: Vec<&str> = pattern.split('.').collect();
    let t: Vec<&str> = topic.split('.').collect();
    for (i, seg) in p.iter().enumerate() {
        if *seg == "**" || (*seg == "*" && i == p.len() - 1 && t.len() > i) {
            return true;
        }
        match t.get(i) {
            Some(ts) if *seg == "*" || seg == ts => {}
            _ => return false,
        }
    }
    p.len() == t.len()
}

#[cfg(test)]
mod tests {
    use super::topic_matches as m;
    #[test]
    fn topics() {
        assert!(m("telemetry.*", "telemetry.state"));
        assert!(m("*.text", "vehicle.text"));
        assert!(!m("*.text", "vehicle.state"));
        assert!(m("*", "a.b.c"));
        assert!(m("a.**", "a.b.c"));
        assert!(!m("params.done", "params.progress"));
        assert!(m("params.done", "params.done"));
    }
}

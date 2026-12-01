//! Parameters: full download with gap filling, confirmed writes, PX4 byte-wise
//! integers. Fetches automatically when a vehicle appears or comes back.

mod store;

use std::collections::HashMap;

use itads_sdk::prelude::*;
use store::ParamStore;

#[derive(Default)]
pub struct ParamsPlugin {
    stores: HashMap<u8, ParamStore>,
}

impl ParamsPlugin {
    fn handle(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) -> Result<(), String> {
        let sysid = p.u8("sysid")?;
        let v = ctx.need_vehicle(sysid)?;
        let store = self.stores.entry(sysid).or_insert_with(|| ParamStore::new(v.autopilot == Autopilot::Px4));
        let mut vc = VehicleCtx::new(ctx, sysid, v.compid);
        match method {
            "fetch" => store.start_fetch(&mut vc, Some(reply)),
            "get" => {
                let r = json!({"complete": store.complete, "total": store.total(), "params": store.as_json()});
                vc.reply(reply, r);
            }
            "set" => store.set(&mut vc, p.str("name")?, p.f64("value")?, reply),
            _ => return Err(format!("unknown method params.{method}")),
        }
        Ok(())
    }
}

impl Plugin for ParamsPlugin {
    fn manifest(&self) -> Manifest {
        Manifest::new("params", "Parameters")
            .describe("Downloads, caches and writes vehicle parameters (ArduPilot and PX4).")
            .method(MethodSpec::new("fetch", "Download all parameters again").sysid().returns("{count, seconds} when complete"))
            .method(MethodSpec::new("get", "Cached parameters").sysid().returns("{complete, total, params: {NAME: {v, t, i}}}"))
            .method(MethodSpec::new("set", "Write one parameter and wait for the vehicle to confirm").sysid().req("name", "string", "Parameter name").req("value", "number", "New value"))
            .publishes(&["params.progress", "params.done", "params.changed"])
            .subscribe(&["host.vehicle_added", "host.vehicle_reconnected"])
            .mavlink(MavFilter::ids(&[22])) // PARAM_VALUE
            .tick(50)
    }

    fn on_event(&mut self, ctx: &mut Ctx, _topic: &str, data: &Value) {
        let Some(sysid) = data.get("sysid").and_then(|v| v.as_u64()).map(|v| v as u8) else { return };
        let Some(v) = ctx.vehicle(sysid) else { return };
        let store = self.stores.entry(sysid).or_insert_with(|| ParamStore::new(v.autopilot == Autopilot::Px4));
        store.start_fetch(&mut VehicleCtx::new(ctx, sysid, v.compid), None);
    }

    fn on_mavlink(&mut self, ctx: &mut Ctx, f: &MavPacket) {
        let MavMessage::PARAM_VALUE(d) = &f.msg else { return };
        let Some(v) = ctx.vehicle(f.sysid) else { return };
        if f.compid != v.compid {
            return;
        }
        if let Some(s) = self.stores.get_mut(&f.sysid) {
            s.on_value(&mut VehicleCtx::new(ctx, f.sysid, v.compid), d);
        }
    }

    fn on_tick(&mut self, ctx: &mut Ctx) {
        for (sysid, s) in self.stores.iter_mut() {
            if let Some(v) = ctx.vehicle(*sysid) {
                s.tick(&mut VehicleCtx::new(ctx, *sysid, v.compid));
            }
        }
    }

    fn on_call(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) {
        if let Err(e) = self.handle(ctx, method, p, reply) {
            ctx.err(reply, e);
        }
    }
}

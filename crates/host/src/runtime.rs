//! Runs each builtin plugin as an actor: one task, one mailbox, handlers
//! called one at a time. A panic in a handler is caught and logged, and
//! the plugin keeps running (a buggy plugin must not take the station down).

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::Duration;

use itads_sdk::{Ctx, HostHandle, MavPacket, Params, Plugin, Reply};
use serde_json::Value;
use tokio::sync::mpsc;

pub enum PluginMsg {
    Call { method: String, params: Value, reply: Reply },
    Event { topic: Arc<str>, data: Arc<Value> },
    Mav(Arc<MavPacket>),
    CallResult { tag: u64, result: Result<Value, String> },
}

fn guarded(id: &str, what: &str, f: impl FnOnce()) -> bool {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(()) => true,
        Err(e) => {
            let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            tracing::error!("plugin {id}: panic in {what}: {msg}");
            false
        }
    }
}

pub fn spawn(mut plugin: Box<dyn Plugin>, host: HostHandle, config: Value) -> mpsc::UnboundedSender<PluginMsg> {
    let man = plugin.manifest();
    let id = man.id.clone();
    let (tx, mut rx) = mpsc::unbounded_channel::<PluginMsg>();
    tokio::spawn(async move {
        let mut ctx = Ctx::new(&id, host, config);
        let mut started = Ok(());
        guarded(&id, "start", || started = plugin.start(&mut ctx));
        if let Err(e) = started {
            tracing::error!("plugin {id} failed to start: {e:#}");
            return;
        }
        let period = Duration::from_millis(if man.tick_ms > 0 { man.tick_ms } else { 3_600_000 });
        let mut tick = tokio::time::interval(period);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                m = rx.recv() => {
                    let Some(m) = m else { break };
                    match m {
                        PluginMsg::Call { method, params, reply } => {
                            let ok = guarded(&id, &method, || plugin.on_call(&mut ctx, &method, &Params(&params), reply));
                            if !ok {
                                ctx.err(reply, format!("{id}.{method} crashed (see the ground-station log)"));
                            }
                        }
                        PluginMsg::Event { topic, data } => {
                            guarded(&id, &topic, || plugin.on_event(&mut ctx, &topic, &data));
                        }
                        PluginMsg::Mav(f) => {
                            guarded(&id, "on_mavlink", || plugin.on_mavlink(&mut ctx, &f));
                        }
                        PluginMsg::CallResult { tag, result } => {
                            guarded(&id, "on_call_result", || plugin.on_call_result(&mut ctx, tag, result));
                        }
                    }
                }
                _ = tick.tick(), if man.tick_ms > 0 => {
                    guarded(&id, "on_tick", || plugin.on_tick(&mut ctx));
                }
            }
        }
    });
    tx
}

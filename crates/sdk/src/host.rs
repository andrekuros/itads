use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use mavlink::dialects::ardupilotmega::MavMessage;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};

use crate::modes::{Autopilot, Family};
use crate::Reply;

/// A decoded MAVLink frame as delivered to plugins.
pub struct MavPacket {
    pub link: u32,
    pub sysid: u8,
    pub compid: u8,
    pub msg: MavMessage,
    /// Encoded bytes (MAVLink 2), for recorders and forwarders.
    pub raw: Vec<u8>,
    /// True for frames sent by the ground station (only with `mavlink_outgoing`).
    pub outgoing: bool,
    pub time: f64,
}

/// What the host knows about each vehicle (from its heartbeat).
#[derive(Clone, Debug, Serialize)]
pub struct VehicleInfo {
    pub sysid: u8,
    pub compid: u8,
    pub autopilot: Autopilot,
    pub family: Family,
    pub mavtype: u32,
    pub link: u32,
    pub armed: bool,
    pub base_mode: u8,
    pub custom_mode: u32,
    pub mode: String,
    pub system_status: u32,
    pub online: bool,
}

pub type VehicleTable = Arc<RwLock<BTreeMap<u8, VehicleInfo>>>;

/// Where the answer to a call goes.
pub enum CallFrom {
    /// Back to a plugin, as `on_call_result(tag, …)`.
    Plugin { id: String, tag: u64 },
    /// To an awaiting task (`HostHandle::call`).
    Task(oneshot::Sender<Result<Value, String>>),
}

/// Messages to the host router. Plugins use [`Ctx`]/[`HostHandle`] instead
/// of building these directly.
pub enum HostMsg {
    Publish { topic: String, data: Value },
    SendMav { sysid: Option<u8>, msg: MavMessage },
    Reply { reply: Reply, result: Result<Value, String> },
    Call { method: String, params: Value, from: CallFrom },
}

/// Cloneable handle to the host, usable from spawned tasks and HTTP routes.
#[derive(Clone)]
pub struct HostHandle {
    pub tx: mpsc::UnboundedSender<HostMsg>,
    pub vehicles: VehicleTable,
    pub data_dir: PathBuf,
}

impl HostHandle {
    pub fn publish(&self, topic: &str, data: Value) {
        let _ = self.tx.send(HostMsg::Publish { topic: topic.into(), data });
    }
    pub fn send_mavlink(&self, sysid: u8, msg: MavMessage) {
        let _ = self.tx.send(HostMsg::SendMav { sysid: Some(sysid), msg });
    }
    /// Calls any method (`plugin.method`) and waits for its answer.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .send(HostMsg::Call { method: method.into(), params, from: CallFrom::Task(tx) })
            .map_err(|_| "host stopped".to_string())?;
        rx.await.map_err(|_| "no answer".to_string())?
    }
    pub fn vehicle(&self, sysid: u8) -> Option<VehicleInfo> {
        self.vehicles.read().ok()?.get(&sysid).cloned()
    }
}

/// Passed to every plugin handler.
pub struct Ctx {
    pub plugin: String,
    pub host: HostHandle,
    pub config: Value,
}

impl Ctx {
    pub fn new(plugin: &str, host: HostHandle, config: Value) -> Self {
        Ctx { plugin: plugin.into(), host, config }
    }

    /// Publishes an event. By convention topics start with your plugin id
    /// (`params.done`); `vehicle.text` is shared by everyone.
    pub fn publish(&mut self, topic: &str, data: Value) {
        self.host.publish(topic, data);
    }
    /// Human-readable message about a vehicle (shown in the UI's message log).
    pub fn vehicle_text(&mut self, sysid: u8, severity: u32, text: &str) {
        self.publish(
            "vehicle.text",
            json!({"sysid": sysid, "compid": 0, "severity": severity, "text": text, "time": crate::now_unix(), "source": self.plugin}),
        );
    }
    /// Sends a MAVLink message to one vehicle (routed to its link).
    pub fn send_mavlink(&mut self, sysid: u8, msg: MavMessage) {
        self.host.send_mavlink(sysid, msg);
    }
    /// Sends a MAVLink message on every vehicle link.
    pub fn send_mavlink_all(&mut self, msg: MavMessage) {
        let _ = self.host.tx.send(HostMsg::SendMav { sysid: None, msg });
    }
    pub fn reply(&mut self, reply: Reply, result: Result<Value, String>) {
        if !reply.is_none() {
            let _ = self.host.tx.send(HostMsg::Reply { reply, result });
        }
    }
    pub fn ok(&mut self, reply: Reply, v: Value) {
        self.reply(reply, Ok(v));
    }
    pub fn err(&mut self, reply: Reply, e: impl Into<String>) {
        self.reply(reply, Err(e.into()));
    }
    pub fn unknown(&mut self, reply: Reply, method: &str) {
        let p = self.plugin.clone();
        self.err(reply, format!("unknown method {p}.{method}"));
    }
    /// Calls another plugin; the result arrives in `on_call_result(tag, …)`.
    pub fn call(&mut self, method: &str, params: Value, tag: u64) {
        let _ = self.host.tx.send(HostMsg::Call {
            method: method.into(),
            params,
            from: CallFrom::Plugin { id: self.plugin.clone(), tag },
        });
    }
    pub fn vehicle(&self, sysid: u8) -> Option<VehicleInfo> {
        self.host.vehicle(sysid)
    }
    /// Like [`Ctx::vehicle`], with an error message for the caller.
    pub fn need_vehicle(&self, sysid: u8) -> Result<VehicleInfo, String> {
        self.vehicle(sysid).ok_or_else(|| format!("no vehicle {sysid}"))
    }
    pub fn vehicles(&self) -> Vec<VehicleInfo> {
        self.host.vehicles.read().map(|v| v.values().cloned().collect()).unwrap_or_default()
    }
    /// This plugin's data folder (created on demand): `<data-dir>/<plugin>`.
    pub fn data_dir(&self) -> PathBuf {
        let d = self.host.data_dir.join(&self.plugin);
        let _ = std::fs::create_dir_all(&d);
        d
    }
}

impl HostHandle {
    /// Answers a call from a spawned task (after a long job).
    pub fn reply(&self, reply: Reply, result: Result<Value, String>) {
        if !reply.is_none() {
            let _ = self.tx.send(HostMsg::Reply { reply, result });
        }
    }
}

/// Helper for per-vehicle protocol code: knows the target system/component.
pub struct VehicleCtx<'a> {
    pub ctx: &'a mut Ctx,
    pub sysid: u8,
    pub compid: u8,
}

impl<'a> VehicleCtx<'a> {
    pub fn new(ctx: &'a mut Ctx, sysid: u8, compid: u8) -> Self {
        VehicleCtx { ctx, sysid, compid }
    }
    /// Sends to this vehicle.
    pub fn send(&mut self, msg: MavMessage) {
        self.ctx.send_mavlink(self.sysid, msg);
    }
    pub fn publish(&mut self, topic: &str, data: Value) {
        self.ctx.publish(topic, data);
    }
    pub fn reply(&mut self, r: Reply, v: Value) {
        self.ctx.ok(r, v);
    }
    pub fn reply_err(&mut self, r: Reply, e: &str) {
        self.ctx.err(r, e.to_string());
    }
}

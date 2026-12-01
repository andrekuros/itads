//! The router: one task that owns links, the vehicle table, plugin mailboxes,
//! API clients and pending calls, and moves calls, events and MAVLink
//! between them.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use itads_sdk::mavlink::dialects::ardupilotmega::*;
use itads_sdk::mavlink::{self, MavHeader, Message};
use itads_sdk::modes::{self, Autopilot};
use itads_sdk::{now_unix, topic_matches, CallFrom, HostHandle, HostMsg, Manifest, MavPacket, Reply, VehicleInfo};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};

use crate::link::{self, Incoming, LinkSpec, LinkStats, Outgoing};
use crate::runtime::PluginMsg;

pub type ClientId = u64;

/// Internal messages (API clients, plugin registration) besides the SDK's [`HostMsg`].
pub enum RouterMsg {
    ClientOpen { cid: ClientId, tx: mpsc::Sender<String>, subs: Vec<String> },
    ClientClose { cid: ClientId },
    /// A JSON message from a WebSocket client (see docs/API.md).
    ClientMsg { cid: ClientId, msg: Value },
    AddPlugin { manifest: Manifest, tx: mpsc::UnboundedSender<PluginMsg> },
}

enum Origin {
    Client { cid: ClientId, id: u64 },
    Plugin { id: String, tag: u64 },
    Task(oneshot::Sender<Result<Value, String>>),
}

struct Pending {
    origin: Origin,
    since: Instant,
}

struct LinkEntry {
    spec: LinkSpec,
    forward: bool,
    tx: mpsc::Sender<Outgoing>,
    stats: Arc<LinkStats>,
    handle: tokio::task::JoinHandle<()>,
    last_rx_bytes: u64,
    rx_rate: f64,
}

struct PluginEntry {
    manifest: Manifest,
    /// Builtin plugins have a mailbox; external ones live behind a client.
    tx: Option<mpsc::UnboundedSender<PluginMsg>>,
    client: Option<ClientId>,
}

struct Client {
    tx: mpsc::Sender<String>,
    subs: Vec<String>,
    plugin: Option<String>,
}

/// Router-private per-vehicle bookkeeping.
struct Route {
    peer: Option<SocketAddr>,
    last_heartbeat: Instant,
    last_clash_warning: Option<Instant>,
}

pub struct Router {
    host: HostHandle,
    gcs_sysid: u8,
    links: BTreeMap<u32, LinkEntry>,
    next_link: u32,
    link_tx: mpsc::Sender<Incoming>,
    routes: HashMap<u8, Route>,
    plugins: BTreeMap<String, PluginEntry>,
    clients: HashMap<ClientId, Client>,
    pending: HashMap<u64, Pending>,
    next_reply: u64,
    seq: u8,
    last_hb: Instant,
    last_slow: Instant,
    last_vehicles: String,
    started: Instant,
    ext_ui: HashMap<String, String>,
}

const COMP_GCS: u8 = 190;
const CALL_TIMEOUT: Duration = Duration::from_secs(900);

impl Router {
    pub fn new(host: HostHandle, gcs_sysid: u8, link_tx: mpsc::Sender<Incoming>) -> Self {
        Router {
            host,
            gcs_sysid,
            links: BTreeMap::new(),
            next_link: 1,
            link_tx,
            routes: HashMap::new(),
            plugins: BTreeMap::new(),
            clients: HashMap::new(),
            pending: HashMap::new(),
            next_reply: 1,
            seq: 0,
            last_hb: Instant::now(),
            last_slow: Instant::now(),
            last_vehicles: String::new(),
            started: Instant::now(),
            ext_ui: HashMap::new(),
        }
    }

    /// UI module URLs declared in external plugins' plugin.toml.
    pub fn set_external_ui(&mut self, m: HashMap<String, String>) {
        self.ext_ui = m;
    }

    pub fn add_link(&mut self, spec: LinkSpec, forward: bool) -> u32 {
        let id = self.next_link;
        self.next_link += 1;
        let stats = Arc::new(LinkStats::default());
        let (tx, handle) = link::spawn(id, spec.clone(), self.link_tx.clone(), stats.clone());
        tracing::info!("link {id}: {}{}", spec.label(), if forward { " (forward)" } else { "" });
        self.links.insert(id, LinkEntry { spec, forward, tx, stats, handle, last_rx_bytes: 0, rx_rate: 0.0 });
        self.publish("host.links", self.links_json());
        id
    }

    pub async fn run(
        mut self,
        mut sdk_rx: mpsc::UnboundedReceiver<HostMsg>,
        mut rx: mpsc::UnboundedReceiver<RouterMsg>,
        mut link_rx: mpsc::Receiver<Incoming>,
    ) {
        let mut tick = tokio::time::interval(Duration::from_millis(100));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                Some(m) = link_rx.recv() => self.on_link(m),
                Some(m) = sdk_rx.recv() => self.on_sdk(m),
                Some(m) = rx.recv() => self.on_router(m),
                _ = tick.tick() => self.on_tick(),
            }
        }
    }

    // ------------------------------------------------------------ events & calls

    fn publish(&mut self, topic: &str, data: Value) {
        let mut text: Option<String> = None;
        for c in self.clients.values() {
            if c.subs.iter().any(|p| topic_matches(p, topic)) {
                let s = text.get_or_insert_with(|| json!({"type": "event", "topic": topic, "data": data}).to_string());
                let _ = c.tx.try_send(s.clone());
            }
        }
        let mut shared: Option<(Arc<str>, Arc<Value>)> = None;
        for p in self.plugins.values() {
            if let Some(tx) = &p.tx {
                if p.manifest.subscribes.iter().any(|pat| topic_matches(pat, topic)) {
                    let (t, d) = shared.get_or_insert_with(|| (Arc::from(topic), Arc::new(data.clone()))).clone();
                    let _ = tx.send(PluginMsg::Event { topic: t, data: d });
                }
            }
        }
    }

    fn deliver(&mut self, origin: Origin, result: Result<Value, String>) {
        match origin {
            Origin::Client { cid, id } => {
                if id == 0 {
                    return;
                }
                if let Some(c) = self.clients.get(&cid) {
                    let msg = match result {
                        Ok(r) => json!({"type": "reply", "id": id, "ok": true, "result": r}),
                        Err(e) => json!({"type": "reply", "id": id, "ok": false, "error": e}),
                    };
                    let _ = c.tx.try_send(msg.to_string());
                }
            }
            Origin::Plugin { id, tag } => {
                if let Some(tx) = self.plugins.get(&id).and_then(|p| p.tx.as_ref()) {
                    let _ = tx.send(PluginMsg::CallResult { tag, result });
                }
            }
            Origin::Task(tx) => {
                let _ = tx.send(result);
            }
        }
    }

    fn call(&mut self, method: &str, params: Value, origin: Origin) {
        let Some((owner, name)) = method.split_once('.') else {
            return self.deliver(origin, Err(format!("method must be plugin.method, got '{method}'")));
        };
        if owner == "host" {
            let r = self.host_call(name, &params);
            return self.deliver(origin, r);
        }
        let Some(p) = self.plugins.get(owner) else {
            return self.deliver(origin, Err(format!("no plugin '{owner}' (see host.plugins)")));
        };
        let id = self.next_reply;
        self.next_reply += 1;
        let reply = Reply(id);
        if let Some(tx) = &p.tx {
            if tx.send(PluginMsg::Call { method: name.to_string(), params, reply }).is_err() {
                return self.deliver(origin, Err(format!("plugin '{owner}' is not running")));
            }
        } else if let Some(cid) = p.client {
            let msg = json!({"type": "call", "id": id, "method": name, "params": params}).to_string();
            match self.clients.get(&cid) {
                Some(c) if c.tx.try_send(msg).is_ok() => {}
                _ => return self.deliver(origin, Err(format!("plugin '{owner}' is not connected"))),
            }
        }
        // Fire-and-forget calls from clients (id 0) still go through; their reply is dropped.
        self.pending.insert(id, Pending { origin, since: Instant::now() });
    }

    fn on_sdk(&mut self, m: HostMsg) {
        match m {
            HostMsg::Publish { topic, data } => self.publish(&topic, data),
            HostMsg::SendMav { sysid, msg } => match sysid {
                Some(s) => self.send_to(s, &msg),
                None => self.send_all(&msg),
            },
            HostMsg::Reply { reply, result } => {
                if let Some(p) = self.pending.remove(&reply.0) {
                    self.deliver(p.origin, result);
                }
            }
            HostMsg::Call { method, params, from } => {
                let origin = match from {
                    CallFrom::Plugin { id, tag } => Origin::Plugin { id, tag },
                    CallFrom::Task(tx) => Origin::Task(tx),
                };
                self.call(&method, params, origin);
            }
        }
    }

    fn on_router(&mut self, m: RouterMsg) {
        match m {
            RouterMsg::ClientOpen { cid, tx, subs } => {
                let hello = json!({"type": "hello", "product": "ITA-DS", "version": env!("CARGO_PKG_VERSION"), "plugins": self.plugins_json()});
                let _ = tx.try_send(hello.to_string());
                self.clients.insert(cid, Client { tx, subs, plugin: None });
            }
            RouterMsg::ClientClose { cid } => {
                if let Some(c) = self.clients.remove(&cid) {
                    if let Some(id) = c.plugin {
                        tracing::info!("external plugin '{id}' disconnected");
                        self.plugins.remove(&id);
                        self.publish("host.plugins", self.plugins_json());
                    }
                }
            }
            RouterMsg::ClientMsg { cid, msg } => self.on_client(cid, msg),
            RouterMsg::AddPlugin { manifest, tx } => {
                tracing::info!("plugin {} ({}) started", manifest.id, manifest.name);
                self.plugins.insert(manifest.id.clone(), PluginEntry { manifest, tx: Some(tx), client: None });
            }
        }
    }

    fn on_client(&mut self, cid: ClientId, m: Value) {
        let ty = m.get("type").and_then(|v| v.as_str()).unwrap_or("call");
        let id = m.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
        match ty {
            "call" => {
                let method = m.get("method").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let params = m.get("params").cloned().unwrap_or(json!({}));
                self.call(&method, params, Origin::Client { cid, id });
            }
            "subscribe" | "unsubscribe" => {
                let topics: Vec<String> = m
                    .get("topics")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).collect())
                    .unwrap_or_default();
                if let Some(c) = self.clients.get_mut(&cid) {
                    if ty == "subscribe" {
                        for t in topics {
                            if !c.subs.contains(&t) {
                                c.subs.push(t);
                            }
                        }
                    } else {
                        c.subs.retain(|s| !topics.contains(s));
                    }
                }
                self.deliver(Origin::Client { cid, id }, Ok(json!({})));
            }
            "publish" => {
                let topic = m.get("topic").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if !topic.is_empty() {
                    self.publish(&topic, m.get("data").cloned().unwrap_or(Value::Null));
                }
            }
            "result" => {
                // Answer from an external plugin to a call we forwarded.
                let res = if m.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                    Ok(m.get("result").cloned().unwrap_or(Value::Null))
                } else {
                    Err(m.get("error").and_then(|v| v.as_str()).unwrap_or("error").to_string())
                };
                if let Some(p) = self.pending.remove(&id) {
                    self.deliver(p.origin, res);
                }
            }
            "register" => {
                let r = self.register_external(cid, m.get("plugin").cloned().unwrap_or(Value::Null));
                self.deliver(Origin::Client { cid, id }, r);
            }
            "send_mavlink" => {
                // External plugins may send any message as JSON (serde form of MavMessage).
                let sysid = m.get("sysid").and_then(|v| v.as_u64()).map(|v| v as u8);
                let r = match serde_json::from_value::<MavMessage>(m.get("message").cloned().unwrap_or(Value::Null)) {
                    Ok(msg) => {
                        match sysid {
                            Some(s) => self.send_to(s, &msg),
                            None => self.send_all(&msg),
                        }
                        Ok(json!({}))
                    }
                    Err(e) => Err(format!("bad MAVLink message: {e}")),
                };
                self.deliver(Origin::Client { cid, id }, r);
            }
            other => self.deliver(Origin::Client { cid, id }, Err(format!("unknown message type '{other}'"))),
        }
    }

    fn register_external(&mut self, cid: ClientId, p: Value) -> Result<Value, String> {
        let id = p.get("id").and_then(|v| v.as_str()).ok_or("plugin.id required")?.to_string();
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') || id == "host" {
            return Err(format!("invalid plugin id '{id}'"));
        }
        if let Some(existing) = self.plugins.get(&id) {
            if existing.client != Some(cid) {
                return Err(format!("plugin id '{id}' is already in use"));
            }
        }
        let mut man = Manifest::new(&id, p.get("name").and_then(|v| v.as_str()).unwrap_or(&id));
        man.kind = "external".into();
        man.description = p.get("description").and_then(|v| v.as_str()).unwrap_or("").into();
        man.version = p.get("version").and_then(|v| v.as_str()).unwrap_or("0.0.0").into();
        man.ui = p.get("ui").and_then(|v| v.as_str()).map(String::from).or_else(|| self.ext_ui.get(&id).cloned());
        if let Some(ms) = p.get("methods").and_then(|v| v.as_array()) {
            for m in ms {
                let mut spec = itads_sdk::MethodSpec::new(
                    m.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                    m.get("description").and_then(|v| v.as_str()).unwrap_or(""),
                );
                if let Some(ps) = m.get("params").and_then(|v| v.as_array()) {
                    for q in ps {
                        let n = q.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        let t = q.get("type").and_then(|v| v.as_str()).unwrap_or("string");
                        let d = q.get("description").and_then(|v| v.as_str()).unwrap_or("");
                        spec = if q.get("required").and_then(|v| v.as_bool()).unwrap_or(false) { spec.req(n, t, d) } else { spec.opt(n, t, d) };
                    }
                }
                man.methods.push(spec);
            }
        }
        man.publishes = p.get("publishes").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        tracing::info!("external plugin '{id}' registered ({} methods)", man.methods.len());
        self.plugins.insert(id.clone(), PluginEntry { manifest: man, tx: None, client: Some(cid) });
        if let Some(c) = self.clients.get_mut(&cid) {
            c.plugin = Some(id.clone());
        }
        self.publish("host.plugins", self.plugins_json());
        Ok(json!({"id": id}))
    }

    // ------------------------------------------------------------ host.* methods

    fn host_call(&mut self, name: &str, p: &Value) -> Result<Value, String> {
        match name {
            "info" => Ok(json!({"product": "ITA-DS", "name": "ITA Drone Suite", "version": env!("CARGO_PKG_VERSION"), "gcs_sysid": self.gcs_sysid, "uptime_s": self.started.elapsed().as_secs()})),
            "plugins" => Ok(self.plugins_json()),
            "methods" => Ok(self.methods_json()),
            "topics" => Ok(Value::Array(
                self.plugins.values().flat_map(|p| p.manifest.publishes.iter().map(move |t| json!({"topic": t, "plugin": p.manifest.id}))).collect(),
            )),
            "links" => Ok(self.links_json()),
            "vehicles" => Ok(json!(self.host.vehicles.read().map(|v| v.values().cloned().collect::<Vec<_>>()).unwrap_or_default())),
            "serial_ports" => Ok(json!(link::serial_ports())),
            "link_add" => {
                let spec = LinkSpec::parse(p.get("spec").and_then(|v| v.as_str()).ok_or("missing spec")?).map_err(|e| e.to_string())?;
                let id = self.add_link(spec, p.get("forward").and_then(|v| v.as_bool()).unwrap_or(false));
                Ok(json!({"link": id}))
            }
            "link_remove" => {
                let id = p.get("link").and_then(|v| v.as_u64()).ok_or("missing link")? as u32;
                let l = self.links.remove(&id).ok_or(format!("no link {id}"))?;
                l.handle.abort();
                self.publish("host.links", self.links_json());
                Ok(json!({"link": id, "spec": l.spec}))
            }
            _ => Err(format!("unknown method host.{name}")),
        }
    }

    pub fn plugins_json(&self) -> Value {
        Value::Array(self.plugins.values().map(|p| p.manifest.to_json()).collect())
    }

    pub fn methods_json(&self) -> Value {
        let mut out = vec![];
        for (name, desc, params) in HOST_METHODS {
            out.push(json!({"method": format!("host.{name}"), "plugin": "host", "description": desc, "params": params.iter().map(|(n, t, r, d)| json!({"name": n, "type": t, "required": r, "description": d})).collect::<Vec<_>>(), "returns": ""}));
        }
        for p in self.plugins.values() {
            for m in &p.manifest.methods {
                let mut v = serde_json::to_value(m).unwrap_or(json!({}));
                v["method"] = json!(format!("{}.{}", p.manifest.id, m.name));
                v["plugin"] = json!(p.manifest.id);
                out.push(v);
            }
        }
        Value::Array(out)
    }

    fn links_json(&self) -> Value {
        Value::Array(
            self.links
                .iter()
                .map(|(id, l)| {
                    json!({
                        "id": id, "label": l.spec.label(), "spec": l.spec, "forward": l.forward,
                        "connected": l.stats.connected.load(Ordering::Relaxed),
                        "rx_msgs": l.stats.rx_msgs.load(Ordering::Relaxed),
                        "rx_bytes": l.stats.rx_bytes.load(Ordering::Relaxed),
                        "tx_bytes": l.stats.tx_bytes.load(Ordering::Relaxed),
                        "rx_errors": l.stats.rx_errors.load(Ordering::Relaxed),
                        "rx_rate": l.rx_rate,
                    })
                })
                .collect(),
        )
    }

    // ------------------------------------------------------------ MAVLink

    fn encode(&mut self, header: Option<MavHeader>, msg: &MavMessage) -> Vec<u8> {
        let header = header.unwrap_or_else(|| {
            self.seq = self.seq.wrapping_add(1);
            MavHeader { system_id: self.gcs_sysid as u32, component_id: COMP_GCS, sequence: self.seq }
        });
        let mut buf = Vec::with_capacity(64);
        let _ = mavlink::write_v2_msg(&mut buf, header, msg);
        buf
    }

    fn outgoing_tap(&mut self, msg: &MavMessage, raw: &[u8]) {
        let id = msg.message_id();
        let mut frame: Option<Arc<MavPacket>> = None;
        for p in self.plugins.values() {
            if p.manifest.mavlink_outgoing && p.manifest.mavlink.wants(id) {
                if let Some(tx) = &p.tx {
                    let f = frame
                        .get_or_insert_with(|| {
                            Arc::new(MavPacket { link: 0, sysid: self.gcs_sysid, compid: COMP_GCS, msg: msg.clone(), raw: raw.to_vec(), outgoing: true, time: now_unix() })
                        })
                        .clone();
                    let _ = tx.send(PluginMsg::Mav(f));
                }
            }
        }
    }

    fn send_to(&mut self, sysid: u8, msg: &MavMessage) {
        let Some(link) = self.host.vehicle(sysid).map(|v| v.link) else { return };
        let peer = self.routes.get(&sysid).and_then(|r| r.peer);
        let bytes = self.encode(None, msg);
        self.outgoing_tap(msg, &bytes);
        if let Some(l) = self.links.get(&link) {
            let _ = l.tx.try_send(Outgoing { peer, bytes });
        }
    }

    fn send_all(&mut self, msg: &MavMessage) {
        let bytes = self.encode(None, msg);
        self.outgoing_tap(msg, &bytes);
        for l in self.links.values().filter(|l| !l.forward) {
            let _ = l.tx.try_send(Outgoing { peer: None, bytes: bytes.clone() });
        }
    }

    fn on_link(&mut self, m: Incoming) {
        let sysid = m.header.system_id as u8;
        let compid = m.header.component_id;
        let raw = self.encode(Some(m.header), &m.msg);

        let from_forward = self.links.get(&m.link).map(|l| l.forward).unwrap_or(false);
        if from_forward {
            for l in self.links.values().filter(|l| !l.forward) {
                let _ = l.tx.try_send(Outgoing { peer: None, bytes: raw.clone() });
            }
            return;
        }
        for l in self.links.values().filter(|l| l.forward) {
            let _ = l.tx.try_send(Outgoing { peer: None, bytes: raw.clone() });
        }
        if sysid == self.gcs_sysid {
            return;
        }

        let known = self.host.vehicle(sysid);
        if known.is_none() {
            let MavMessage::HEARTBEAT(hb) = &m.msg else { return };
            if hb.mavtype == MavType::MAV_TYPE_GCS
                || hb.autopilot == MavAutopilot::MAV_AUTOPILOT_INVALID
                || matches!(hb.mavtype, MavType::MAV_TYPE_GIMBAL | MavType::MAV_TYPE_CAMERA | MavType::MAV_TYPE_ADSB | MavType::MAV_TYPE_ONBOARD_CONTROLLER)
            {
                return;
            }
            let autopilot = match hb.autopilot {
                MavAutopilot::MAV_AUTOPILOT_ARDUPILOTMEGA => Autopilot::Ardupilot,
                MavAutopilot::MAV_AUTOPILOT_PX4 => Autopilot::Px4,
                _ => Autopilot::Other,
            };
            let mavtype = hb.mavtype as u32;
            let v = VehicleInfo {
                sysid,
                compid,
                autopilot,
                family: modes::family_from_mavtype(mavtype),
                mavtype,
                link: m.link,
                armed: false,
                base_mode: 0,
                custom_mode: u32::MAX,
                mode: String::new(),
                system_status: 0,
                online: true,
            };
            tracing::info!("vehicle {sysid} found: {:?} {:?} on link {}", v.autopilot, v.family, m.link);
            if let Ok(mut t) = self.host.vehicles.write() {
                t.insert(sysid, v.clone());
            }
            self.routes.insert(sysid, Route { peer: m.peer, last_heartbeat: Instant::now(), last_clash_warning: None });
            self.publish("host.vehicle_added", json!(v));
        }

        let v = self.host.vehicle(sysid).unwrap();
        let route = self.routes.get_mut(&sysid).unwrap();
        if compid == v.compid && (v.link != m.link || route.peer != m.peer) {
            if route.last_heartbeat.elapsed() > Duration::from_secs(3) {
                tracing::info!("vehicle {sysid} now on link {}", m.link);
                route.peer = m.peer;
                if let Ok(mut t) = self.host.vehicles.write() {
                    if let Some(x) = t.get_mut(&sysid) {
                        x.link = m.link;
                    }
                }
            } else {
                // Two live links claim this system id: commands would go to the wrong
                // vehicle, so ignore the second one and warn.
                if matches!(m.msg, MavMessage::HEARTBEAT(_)) && route.last_clash_warning.map(|t| t.elapsed() > Duration::from_secs(15)).unwrap_or(true) {
                    route.last_clash_warning = Some(Instant::now());
                    let txt = format!("Two vehicles use system id {sysid} (links {} and {}). Give each a unique MAV_SYSID / SYSID_THISMAV / MAV_SYS_ID.", v.link, m.link);
                    tracing::warn!("{txt}");
                    self.publish("vehicle.text", json!({"sysid": sysid, "compid": 0, "severity": 2, "text": txt, "time": now_unix(), "source": "host"}));
                }
                return;
            }
        }

        if let MavMessage::HEARTBEAT(hb) = &m.msg {
            if compid == v.compid {
                let route = self.routes.get_mut(&sysid).unwrap();
                let came_back = route.last_heartbeat.elapsed() > Duration::from_secs(5);
                route.last_heartbeat = Instant::now();
                let armed = hb.base_mode.contains(MavModeFlag::MAV_MODE_FLAG_SAFETY_ARMED);
                let mode = modes::mode_name(v.autopilot, v.family, hb.custom_mode);
                let changed = armed != v.armed || mode != v.mode;
                if let Ok(mut t) = self.host.vehicles.write() {
                    if let Some(x) = t.get_mut(&sysid) {
                        x.armed = armed;
                        x.base_mode = hb.base_mode.bits();
                        x.custom_mode = hb.custom_mode;
                        x.mode = mode;
                        x.system_status = hb.system_status as u32;
                        x.online = true;
                    }
                }
                if came_back {
                    tracing::info!("vehicle {sysid} back after a silence");
                    let v = self.host.vehicle(sysid);
                    self.publish("host.vehicle_reconnected", json!(v));
                }
                if changed {
                    self.publish_vehicles();
                }
            }
        }

        let id = m.msg.message_id();
        let mut frame: Option<Arc<MavPacket>> = None;
        for p in self.plugins.values() {
            if p.manifest.mavlink.wants(id) {
                if let Some(tx) = &p.tx {
                    let f = frame
                        .get_or_insert_with(|| Arc::new(MavPacket { link: m.link, sysid, compid, msg: m.msg.clone(), raw: raw.clone(), outgoing: false, time: now_unix() }))
                        .clone();
                    let _ = tx.send(PluginMsg::Mav(f));
                }
            }
        }
    }

    fn publish_vehicles(&mut self) {
        let list: Vec<VehicleInfo> = self.host.vehicles.read().map(|v| v.values().cloned().collect()).unwrap_or_default();
        let v = json!(list);
        let s = v.to_string();
        if s != self.last_vehicles {
            self.last_vehicles = s;
            self.publish("host.vehicles", v);
        }
    }

    fn on_tick(&mut self) {
        let now = Instant::now();
        if now.duration_since(self.last_hb) >= Duration::from_secs(1) {
            self.last_hb = now;
            let hb = MavMessage::HEARTBEAT(HEARTBEAT_DATA {
                custom_mode: 0,
                mavtype: MavType::MAV_TYPE_GCS,
                autopilot: MavAutopilot::MAV_AUTOPILOT_INVALID,
                base_mode: MavModeFlag::empty(),
                system_status: MavState::MAV_STATE_ACTIVE,
                mavlink_version: 3,
            });
            self.send_all(&hb);
        }
        if now.duration_since(self.last_slow) >= Duration::from_secs(1) {
            self.last_slow = now;
            for l in self.links.values_mut() {
                let b = l.stats.rx_bytes.load(Ordering::Relaxed);
                l.rx_rate = b.saturating_sub(l.last_rx_bytes) as f64;
                l.last_rx_bytes = b;
            }
            let links = self.links_json();
            self.publish("host.links", links);
            // Online flags.
            let stale: Vec<u8> = self.routes.iter().filter(|(_, r)| r.last_heartbeat.elapsed() > Duration::from_secs(3)).map(|(k, _)| *k).collect();
            if let Ok(mut t) = self.host.vehicles.write() {
                for (k, v) in t.iter_mut() {
                    v.online = !stale.contains(k);
                }
            }
            self.publish_vehicles();
            // Expire calls nobody answered.
            let old: Vec<u64> = self.pending.iter().filter(|(_, p)| p.since.elapsed() > CALL_TIMEOUT).map(|(k, _)| *k).collect();
            for k in old {
                if let Some(p) = self.pending.remove(&k) {
                    self.deliver(p.origin, Err("call timed out".into()));
                }
            }
        }
    }
}

/// host.* methods, for the API catalogue: (name, description, [(param, type, required, description)]).
pub const HOST_METHODS: &[(&str, &str, &[(&str, &str, bool, &str)])] = &[
    ("info", "Product, version and ground-station system id", &[]),
    ("plugins", "All plugins (builtin and external) with their manifests", &[]),
    ("methods", "Every callable method with its parameters", &[]),
    ("topics", "Topics published by plugins", &[]),
    ("vehicles", "Vehicles seen on any link (identity, mode, armed, online)", &[]),
    ("links", "MAVLink links and their statistics", &[]),
    ("serial_ports", "Serial ports present on this computer", &[]),
    ("link_add", "Open a link", &[("spec", "string", true, "udp:BIND | udpout:HOST:PORT | tcp:HOST:PORT | serial:PORT:BAUD"), ("forward", "boolean", false, "Mirror all traffic to this link")]),
    ("link_remove", "Close a link", &[("link", "integer", true, "Link id")]),
];

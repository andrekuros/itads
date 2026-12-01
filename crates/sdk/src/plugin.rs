use serde::Serialize;
use serde_json::{json, Value};

use crate::{Ctx, HostHandle, MavPacket, Params};

/// Handle for answering one call. Copy it into your state to answer later
/// (e.g. when a multi-message protocol finishes). `Reply::NONE` = nobody waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Reply(pub u64);
impl Reply {
    pub const NONE: Reply = Reply(0);
    pub fn is_none(&self) -> bool {
        self.0 == 0
    }
}

/// Which MAVLink messages a plugin receives in [`Plugin::on_mavlink`].
#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MavFilter {
    #[default]
    None,
    All,
    /// Only these message ids (cheap for high-rate traffic like LOG_DATA).
    Ids(Vec<u32>),
}
impl MavFilter {
    pub fn ids(ids: &[u32]) -> Self {
        MavFilter::Ids(ids.to_vec())
    }
    pub fn wants(&self, id: u32) -> bool {
        match self {
            MavFilter::None => false,
            MavFilter::All => true,
            MavFilter::Ids(v) => v.contains(&id),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ParamSpec {
    pub name: String,
    /// JSON type: integer, number, string, boolean, array, object
    #[serde(rename = "type")]
    pub ty: String,
    pub required: bool,
    pub description: String,
}

/// A callable method, published in the API catalogue (`/api/v1/methods`, OpenAPI).
#[derive(Clone, Debug, Serialize)]
pub struct MethodSpec {
    pub name: String,
    pub description: String,
    pub params: Vec<ParamSpec>,
    pub returns: String,
}

impl MethodSpec {
    pub fn new(name: &str, description: &str) -> Self {
        MethodSpec { name: name.into(), description: description.into(), params: vec![], returns: String::new() }
    }
    fn p(mut self, name: &str, ty: &str, required: bool, d: &str) -> Self {
        self.params.push(ParamSpec { name: name.into(), ty: ty.into(), required, description: d.into() });
        self
    }
    /// Required parameter.
    pub fn req(self, name: &str, ty: &str, description: &str) -> Self {
        self.p(name, ty, true, description)
    }
    /// Optional parameter.
    pub fn opt(self, name: &str, ty: &str, description: &str) -> Self {
        self.p(name, ty, false, description)
    }
    /// Shorthand for the `sysid` parameter most vehicle methods take.
    pub fn sysid(self) -> Self {
        self.req("sysid", "integer", "Vehicle MAVLink system id")
    }
    pub fn returns(mut self, d: &str) -> Self {
        self.returns = d.into();
        self
    }
}

/// What a plugin is and what it offers. Returned by [`Plugin::manifest`].
#[derive(Clone, Debug, Serialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub methods: Vec<MethodSpec>,
    /// Topics this plugin publishes (documentation for other developers).
    pub publishes: Vec<String>,
    /// Topic patterns delivered to [`Plugin::on_event`].
    pub subscribes: Vec<String>,
    pub mavlink: MavFilter,
    /// Also deliver frames the ground station sends (for loggers).
    pub mavlink_outgoing: bool,
    /// Call [`Plugin::on_tick`] every `tick_ms` milliseconds (0 = never).
    pub tick_ms: u64,
    /// URL of an ES module adding UI to the web app (external plugins).
    pub ui: Option<String>,
    /// "builtin" (Rust, in-process) or "external" (over the API).
    pub kind: String,
}

impl Manifest {
    pub fn new(id: &str, name: &str) -> Self {
        Manifest {
            id: id.into(),
            name: name.into(),
            description: String::new(),
            version: env!("CARGO_PKG_VERSION").into(),
            methods: vec![],
            publishes: vec![],
            subscribes: vec![],
            mavlink: MavFilter::None,
            mavlink_outgoing: false,
            tick_ms: 0,
            ui: None,
            kind: "builtin".into(),
        }
    }
    pub fn describe(mut self, d: &str) -> Self {
        self.description = d.into();
        self
    }
    pub fn version(mut self, v: &str) -> Self {
        self.version = v.into();
        self
    }
    pub fn method(mut self, m: MethodSpec) -> Self {
        self.methods.push(m);
        self
    }
    pub fn publishes(mut self, topics: &[&str]) -> Self {
        self.publishes.extend(topics.iter().map(|s| s.to_string()));
        self
    }
    pub fn subscribe(mut self, patterns: &[&str]) -> Self {
        self.subscribes.extend(patterns.iter().map(|s| s.to_string()));
        self
    }
    pub fn mavlink(mut self, f: MavFilter) -> Self {
        self.mavlink = f;
        self
    }
    pub fn mavlink_outgoing(mut self) -> Self {
        self.mavlink_outgoing = true;
        self
    }
    pub fn tick(mut self, ms: u64) -> Self {
        self.tick_ms = ms;
        self
    }
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(json!({}))
    }
}

/// A unit of functionality. All handlers have default no-op bodies except
/// [`Plugin::manifest`]; implement the ones you need.
pub trait Plugin: Send + 'static {
    fn manifest(&self) -> Manifest;

    /// Called once, before any other handler.
    fn start(&mut self, _ctx: &mut Ctx) -> anyhow::Result<()> {
        Ok(())
    }

    /// A call to `<id>.<method>`. Answer now or keep `reply` and answer later.
    fn on_call(&mut self, ctx: &mut Ctx, method: &str, _params: &Params, reply: Reply) {
        ctx.unknown(reply, method);
    }

    /// An event on a topic matching one of `manifest().subscribes`.
    fn on_event(&mut self, _ctx: &mut Ctx, _topic: &str, _data: &Value) {}

    /// A MAVLink frame accepted by `manifest().mavlink`.
    fn on_mavlink(&mut self, _ctx: &mut Ctx, _frame: &MavPacket) {}

    /// Periodic timer (`manifest().tick_ms`).
    fn on_tick(&mut self, _ctx: &mut Ctx) {}

    /// Result of a call made with [`Ctx::call`], identified by your `tag`.
    fn on_call_result(&mut self, _ctx: &mut Ctx, _tag: u64, _result: Result<Value, String>) {}

    /// Extra HTTP routes, merged into the web server (e.g. `/tiles/...`).
    fn routes(&mut self, _host: HostHandle) -> Option<axum::Router> {
        None
    }
}

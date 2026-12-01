//! # ITA-DS host
//!
//! Owns the MAVLink links and the vehicle table, runs plugins and serves the
//! API and web UI. An application assembles a host from plugins:
//!
//! ```ignore
//! Host::new(config).plugin(Telemetry::default()).plugin(Params::default()).run().await
//! ```

mod api;
mod external;
mod link;
mod router;
mod runtime;

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, RwLock};

use itads_sdk::{HostHandle, Plugin};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::mpsc;

pub use link::LinkSpec;

/// `itads.toml` (all fields optional; command-line flags override them).
#[derive(Deserialize, Default, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Web UI / API address. `0.0.0.0:8080` exposes it on the network (set a token).
    pub http: Option<String>,
    /// MAVLink system id of the ground station (default 255).
    pub sysid: Option<u8>,
    pub data_dir: Option<PathBuf>,
    /// `udp:0.0.0.0:14550`, `tcp:127.0.0.1:5760`, `serial:/dev/ttyACM0:115200` …
    #[serde(default)]
    pub links: Vec<String>,
    /// Links that mirror all traffic both ways (QGC, scripts, mocap bridges).
    #[serde(default)]
    pub forward: Vec<String>,
    /// Required from non-local API clients when set.
    pub token: Option<String>,
    /// Folders scanned for external plugins (`<dir>/<plugin>/plugin.toml`).
    #[serde(default)]
    pub plugin_dirs: Vec<PathBuf>,
    /// Builtin plugin ids not to start.
    #[serde(default)]
    pub disabled: Vec<String>,
    /// Open the web UI in the default browser at start-up (default true).
    pub open_browser: Option<bool>,
    /// Per-plugin settings: `[plugin.<id>]`, passed to that plugin as `ctx.config`.
    #[serde(default)]
    pub plugin: HashMap<String, toml::Value>,
}

impl Config {
    pub fn load(path: &std::path::Path) -> anyhow::Result<Config> {
        Ok(toml::from_str(&std::fs::read_to_string(path)?)?)
    }
}

pub struct Host {
    cfg: Config,
    plugins: Vec<Box<dyn Plugin>>,
}

impl Host {
    pub fn new(cfg: Config) -> Self {
        Host { cfg, plugins: vec![] }
    }

    /// Adds a builtin plugin.
    pub fn plugin(mut self, p: impl Plugin) -> Self {
        self.plugins.push(Box::new(p));
        self
    }

    pub async fn run(self) -> anyhow::Result<()> {
        let cfg = self.cfg;
        let data_dir = cfg.data_dir.clone().unwrap_or_else(|| {
            // HOME on Linux/macOS, USERPROFILE on Windows.
            std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join("itads-data")
        });
        std::fs::create_dir_all(&data_dir)?;
        let (sdk_tx, sdk_rx) = mpsc::unbounded_channel();
        let (router_tx, router_rx) = mpsc::unbounded_channel();
        let (link_tx, link_rx) = mpsc::channel(16384);
        let host = HostHandle { tx: sdk_tx, vehicles: Arc::new(RwLock::new(BTreeMap::new())), data_dir: data_dir.clone() };
        let mut router = router::Router::new(host.clone(), cfg.sysid.unwrap_or(255), link_tx);

        let links = if cfg.links.is_empty() { vec!["udp:0.0.0.0:14550".to_string()] } else { cfg.links.clone() };
        for l in &links {
            router.add_link(LinkSpec::parse(l)?, false);
        }
        for l in &cfg.forward {
            router.add_link(LinkSpec::parse(l)?, true);
        }

        let mut routes = vec![];
        for mut p in self.plugins {
            let man = p.manifest();
            if cfg.disabled.contains(&man.id) {
                tracing::info!("plugin {} disabled", man.id);
                continue;
            }
            if let Some(r) = p.routes(host.clone()) {
                routes.push(r);
            }
            let conf: Value = cfg.plugin.get(&man.id).and_then(|t| serde_json::to_value(t).ok()).unwrap_or(Value::Null);
            let tx = runtime::spawn(p, host.clone(), conf);
            let _ = router_tx.send(router::RouterMsg::AddPlugin { manifest: man, tx });
        }

        let mut dirs = cfg.plugin_dirs.clone();
        dirs.push(data_dir.join("plugins"));
        let found = external::discover(&dirs);

        let http = cfg.http.clone().unwrap_or_else(|| "127.0.0.1:8080".into());
        let listener = tokio::net::TcpListener::bind(&http).await?;
        let addr = listener.local_addr()?;
        let local = if addr.ip().is_unspecified() { SocketAddr::from(([127, 0, 0, 1], addr.port())) } else { addr };
        let api_url = format!("ws://{local}/api/v1/ws");

        let st = api::ApiState {
            router: router_tx.clone(),
            host: host.clone(),
            next_client: Arc::new(AtomicU64::new(1)),
            token: cfg.token.clone().filter(|t| !t.is_empty()),
            plugin_dirs: Arc::new(external::ui_dirs(&found)),
        };
        let app = api::router(st, routes);
        router.set_external_ui(found.iter().filter_map(|f| f.toml.ui.as_ref().map(|u| (f.toml.id.clone(), format!("/plugins/{}/{}", f.toml.id, u.trim_start_matches("./"))))).collect());
        tokio::spawn(router.run(sdk_rx, router_rx, link_rx));
        for f in &found {
            external::supervise(f, api_url.clone(), cfg.token.clone());
        }
        tracing::info!("ITA-DS on http://{addr}  (API docs: http://{local}/api/v1/docs)");
        let ui_url = format!("http://{local}/");
        eprintln!("\n  ITA-DS {} is running.\n  Open {ui_url} in your browser.  Data: {}\n  Close this window or press Ctrl+C to stop.\n", env!("CARGO_PKG_VERSION"), data_dir.display());
        if cfg.open_browser.unwrap_or(true) {
            if let Err(e) = open::that_detached(&ui_url) {
                tracing::debug!("could not open a browser: {e}");
            }
        }
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await?;
        Ok(())
    }
}


//! ITA-DS — ITA Drone Suite. Ground station for ArduPilot and PX4.
//!
//! The binary is only an assembly: the host plus the builtin plugins below.
//! Adding a Rust plugin = one line here (and a crate in plugins/).

use std::path::PathBuf;

use clap::Parser;
use itads_host::{Config, Host};

#[derive(Parser, Debug)]
#[command(name = "itads", version, about = "ITA-DS (ITA Drone Suite): ground station for ArduPilot and PX4")]
struct Args {
    /// MAVLink links: udp:BIND, udpout:HOST:PORT, tcp:HOST:PORT, serial:PORT:BAUD
    /// (default udp:0.0.0.0:14550).
    #[arg(value_name = "LINK")]
    links: Vec<String>,
    /// Configuration file (TOML). Default: ./itads.toml if present.
    #[arg(short, long)]
    config: Option<PathBuf>,
    /// Mirror all traffic to another GCS / script, e.g. udpout:127.0.0.1:14551.
    #[arg(long = "forward", value_name = "LINK")]
    forward: Vec<String>,
    /// Web UI / API address (0.0.0.0:8080 to allow tablets; set --token then).
    #[arg(long)]
    http: Option<String>,
    /// API token required from non-local clients.
    #[arg(long)]
    token: Option<String>,
    /// Ground-station MAVLink system id.
    #[arg(long)]
    sysid: Option<u8>,
    /// Data folder (logs, tlogs, map cache, external plugins).
    #[arg(long)]
    data_dir: Option<PathBuf>,
    /// Extra folder with external plugins (each in <dir>/<name>/plugin.toml).
    #[arg(long = "plugins", value_name = "DIR")]
    plugin_dirs: Vec<PathBuf>,
    /// Do not start this builtin plugin (repeatable), e.g. --disable tlog.
    #[arg(long = "disable", value_name = "ID")]
    disabled: Vec<String>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let a = Args::parse();
    let mut cfg = match &a.config {
        Some(p) => Config::load(p)?,
        None if std::path::Path::new("itads.toml").exists() => Config::load("itads.toml".as_ref())?,
        None => Config::default(),
    };
    if !a.links.is_empty() {
        cfg.links = a.links;
    }
    cfg.forward.extend(a.forward);
    cfg.plugin_dirs.extend(a.plugin_dirs);
    cfg.disabled.extend(a.disabled);
    cfg.http = a.http.or(cfg.http);
    cfg.token = a.token.or(cfg.token);
    cfg.sysid = a.sysid.or(cfg.sysid);
    cfg.data_dir = a.data_dir.or(cfg.data_dir);

    Host::new(cfg)
        .plugin(itads_plugin_telemetry::TelemetryPlugin::default())
        .plugin(itads_plugin_params::ParamsPlugin::default())
        .plugin(itads_plugin_mission::MissionPlugin::default())
        .plugin(itads_plugin_flight::FlightPlugin::default())
        .plugin(itads_plugin_setup::SetupPlugin::default())
        .plugin(itads_plugin_logs::LogsPlugin::default())
        .plugin(itads_plugin_tlog::TlogPlugin::default())
        .plugin(itads_plugin_flash::FlashPlugin::default())
        .plugin(itads_plugin_px4_events::Px4EventsPlugin::default())
        .plugin(itads_plugin_maptiles::MapTilesPlugin)
        .run()
        .await
}

//! ITA-DS assembly: the host plus the builtin plugins. Shared by the
//! command-line program (`src/main.rs`) and the desktop app (`desktop/`).
//! Adding a Rust plugin = one line in [`builtin`] (and a crate in plugins/).

pub use itads_host::{Config, Host};

/// A host with every builtin plugin registered.
pub fn builtin(cfg: Config) -> Host {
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
        .plugin(itads_plugin_sim::SimPlugin::default())
}

/// Default data folder: `~/itads-data` (`%USERPROFILE%\itads-data` on Windows).
pub fn default_data_dir() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| ".".into())
        .join("itads-data")
}

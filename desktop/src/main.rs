//! ITA-DS desktop app: starts the full ITA-DS host inside this process and
//! shows its web UI in a native window. Same plugins, API and data folder as
//! the command-line `itads`; closing the window stops everything.
//!
//! Settings: `<data dir>/itads.toml` (same format as itads.example.toml), e.g.
//! `http = "0.0.0.0:8080"` plus `token = "…"` to let tablets connect.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

fn free_local_port(preferred: u16) -> u16 {
    if TcpListener::bind(("127.0.0.1", preferred)).is_ok() {
        return preferred;
    }
    TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map(|a| a.port()).unwrap_or(preferred)
}

fn main() {
    let data_dir = itads::default_data_dir();
    let _ = std::fs::create_dir_all(&data_dir);

    // No console window: log to a file in the data folder.
    if let Ok(f) = std::fs::File::create(data_dir.join("itads-desktop.log")) {
        tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(f))
            .init();
    }

    let conf_path = data_dir.join("itads.toml");
    let mut cfg = if conf_path.exists() {
        itads::Config::load(&conf_path).unwrap_or_else(|e| {
            tracing::error!("{}: {e}", conf_path.display());
            itads::Config::default()
        })
    } else {
        itads::Config::default()
    };
    cfg.data_dir.get_or_insert(data_dir.clone());
    cfg.open_browser = Some(false);
    let http = cfg.http.clone().unwrap_or_else(|| format!("127.0.0.1:{}", free_local_port(8080)));
    let port = http.rsplit(':').next().and_then(|p| p.parse::<u16>().ok()).unwrap_or(8080);
    cfg.http = Some(http);
    let local = SocketAddr::from(([127, 0, 0, 1], port));

    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        if let Err(e) = rt.block_on(itads::builtin(cfg).run()) {
            tracing::error!("ITA-DS host stopped: {e:#}");
        }
    });

    // Wait until the host answers before showing the window.
    let t0 = Instant::now();
    while TcpStream::connect_timeout(&local, Duration::from_millis(200)).is_err() && t0.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let url = format!("http://{local}/");
    tracing::info!("desktop window → {url}");

    tauri::Builder::default()
        .setup(move |app| {
            tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::External(url.parse()?))
                .title("ITA-DS · ITA Drone Suite")
                .inner_size(1440.0, 900.0)
                .min_inner_size(1000.0, 640.0)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running ITA-DS desktop");
}

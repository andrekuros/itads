//! External plugins: folders with a `plugin.toml`, started and supervised by
//! the host. They connect back over the WebSocket API (any language).
//!
//! ```toml
//! id = "battery_guard"
//! name = "Battery guard"
//! command = ["python3", "main.py"]   # run in the plugin folder
//! ui = "ui/index.js"                 # optional, served at /plugins/<id>/ui/index.js
//! enabled = true
//! ```

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::io::{AsyncBufReadExt, BufReader};

#[derive(Deserialize, Clone, Debug)]
pub struct PluginToml {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default)]
    pub ui: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
}
fn yes() -> bool {
    true
}

pub struct Found {
    pub dir: PathBuf,
    pub toml: PluginToml,
}

pub fn discover(dirs: &[PathBuf]) -> Vec<Found> {
    let mut out = vec![];
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            let f = p.join("plugin.toml");
            if !f.exists() {
                continue;
            }
            match std::fs::read_to_string(&f).map_err(|e| e.to_string()).and_then(|s| toml::from_str::<PluginToml>(&s).map_err(|e| e.to_string())) {
                Ok(t) if t.enabled => out.push(Found { dir: p.clone(), toml: t }),
                Ok(t) => tracing::info!("plugin {} disabled in {}", t.id, f.display()),
                Err(e) => tracing::warn!("{}: {e}", f.display()),
            }
        }
    }
    out
}

pub fn ui_dirs(found: &[Found]) -> HashMap<String, PathBuf> {
    found.iter().map(|f| (f.toml.id.clone(), f.dir.clone())).collect()
}

/// Starts the plugin's command and restarts it (with back-off) when it exits.
pub fn supervise(f: &Found, api_url: String, token: Option<String>) {
    if f.toml.command.is_empty() {
        tracing::info!("plugin {}: no command (UI-only plugin)", f.toml.id);
        return;
    }
    let dir = f.dir.clone();
    let t = f.toml.clone();
    tokio::spawn(async move {
        let mut backoff = Duration::from_secs(1);
        loop {
            let started = Instant::now();
            match run_once(&dir, &t, &api_url, token.as_deref()).await {
                Ok(code) => tracing::warn!("plugin {} exited ({code})", t.id),
                Err(e) => tracing::error!("plugin {} could not start: {e}", t.id),
            }
            if started.elapsed() > Duration::from_secs(30) {
                backoff = Duration::from_secs(1);
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(30));
        }
    });
}

async fn run_once(dir: &Path, t: &PluginToml, url: &str, token: Option<&str>) -> anyhow::Result<String> {
    let mut cmd = tokio::process::Command::new(&t.command[0]);
    cmd.args(&t.command[1..])
        .current_dir(dir)
        .env("ITADS_URL", url)
        .env("ITADS_PLUGIN_ID", &t.id)
        .env("ITADS_PLUGIN_DIR", dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(tok) = token {
        cmd.env("ITADS_TOKEN", tok);
    }
    let mut child = cmd.spawn()?;
    tracing::info!("plugin {} ({}) started: {}", t.id, t.name, t.command.join(" "));
    for (stream, is_err) in [(child.stdout.take().map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>), false), (child.stderr.take().map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>), true)] {
        if let Some(s) = stream {
            let id = t.id.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(s).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    if is_err {
                        tracing::warn!("[{id}] {l}");
                    } else {
                        tracing::info!("[{id}] {l}");
                    }
                }
            });
        }
    }
    let status = child.wait().await?;
    Ok(status.to_string())
}

//! Caching map-tile proxy at `/tiles/<provider>/<z>/<x>/<y>.png`: tiles seen
//! once keep working offline in the field. Shows how a plugin adds HTTP routes.

use std::path::PathBuf;

use itads_sdk::axum::{body::Body, extract::{Path, State}, http::{header, StatusCode}, response::{IntoResponse, Response}, routing::get, Router};
use itads_sdk::prelude::*;

#[derive(Default)]
pub struct MapTilesPlugin;

#[derive(Clone)]
struct St {
    dir: PathBuf,
    http: reqwest::Client,
}

fn tile_url(provider: &str, z: u32, x: u32, y: u32) -> Option<String> {
    Some(match provider {
        "osm" => format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png"),
        "satellite" => format!("https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}"),
        "topo" => format!("https://tile.opentopomap.org/{z}/{x}/{y}.png"),
        _ => return None,
    })
}

fn image(bytes: Vec<u8>) -> Response {
    let ct = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) { "image/png" } else { "image/jpeg" };
    Response::builder().header(header::CONTENT_TYPE, ct).header(header::CACHE_CONTROL, "max-age=86400").body(Body::from(bytes)).unwrap()
}

async fn tile(State(st): State<St>, Path((provider, z, x, y)): Path<(String, u32, u32, String)>) -> Response {
    let Ok(y) = y.trim_end_matches(".png").trim_end_matches(".jpg").parse::<u32>() else { return StatusCode::BAD_REQUEST.into_response() };
    let Some(url) = tile_url(&provider, z, x, y) else { return StatusCode::NOT_FOUND.into_response() };
    let path = st.dir.join(&provider).join(z.to_string()).join(x.to_string()).join(y.to_string());
    if let Ok(b) = tokio::fs::read(&path).await {
        return image(b);
    }
    let fetched = async {
        let r = st.http.get(&url).send().await.ok()?;
        if !r.status().is_success() {
            return None;
        }
        r.bytes().await.ok().map(|b| b.to_vec())
    }
    .await;
    match fetched {
        Some(b) => {
            if let Some(p) = path.parent() {
                let _ = tokio::fs::create_dir_all(p).await;
            }
            let _ = tokio::fs::write(&path, &b).await;
            image(b)
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn dir_size(p: &std::path::Path) -> (u64, u64) {
    let mut n = (0, 0);
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let path = e.path();
            if path.is_dir() {
                let (a, b) = dir_size(&path);
                n.0 += a;
                n.1 += b;
            } else if let Ok(m) = e.metadata() {
                n.0 += 1;
                n.1 += m.len();
            }
        }
    }
    n
}

impl Plugin for MapTilesPlugin {
    fn manifest(&self) -> Manifest {
        Manifest::new("maptiles", "Map tile cache")
            .describe("Satellite, street and topographic tiles cached on disk for offline use (GET /tiles/<satellite|osm|topo>/z/x/y.png).")
            .method(MethodSpec::new("stats", "Cached tiles and size").returns("{tiles, bytes}"))
    }

    fn routes(&mut self, host: HostHandle) -> Option<Router> {
        let st = St {
            dir: host.data_dir.join("maptiles"),
            http: reqwest::Client::builder().user_agent(concat!("ITA-DS/", env!("CARGO_PKG_VERSION"))).timeout(std::time::Duration::from_secs(10)).build().ok()?,
        };
        Some(Router::new().route("/tiles/{provider}/{z}/{x}/{y}", get(tile)).with_state(st))
    }

    fn on_call(&mut self, ctx: &mut Ctx, method: &str, _p: &Params, reply: Reply) {
        match method {
            "stats" => {
                let (tiles, bytes) = dir_size(&ctx.host.data_dir.join("maptiles"));
                ctx.ok(reply, json!({"tiles": tiles, "bytes": bytes}))
            }
            _ => ctx.unknown(reply, method),
        }
    }
}

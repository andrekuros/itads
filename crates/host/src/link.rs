//! Transport layer: UDP (listen or client), TCP client and serial links.
//!
//! Every link turns bytes into parsed MAVLink messages for the core and takes
//! already-encoded frames back. UDP links remember each peer they hear from,
//! so several simulators sending to one port are told apart (swarms).

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use mavlink::dialects::ardupilotmega::MavMessage;
use mavlink::{AsyncMavlinkReader, MavHeader, MavlinkReader};
use serde::Serialize;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LinkSpec {
    /// Listen on a local UDP port (the usual SITL / telemetry-radio bridge setup).
    Udp { bind: String },
    /// Send to a fixed remote UDP address (e.g. a companion computer).
    Udpout { remote: String },
    /// Connect to a TCP server (SITL serial0 on 5760, ser2net, ESP8266 bridges).
    Tcp { addr: String },
    /// Serial port: USB to the flight controller or a telemetry radio.
    Serial { path: String, baud: u32 },
}

impl LinkSpec {
    /// Parses `udp:0.0.0.0:14550`, `udpout:10.0.0.2:14550`, `tcp:127.0.0.1:5760`,
    /// `serial:/dev/ttyACM0:115200` (also `COM3:57600`).
    pub fn parse(s: &str) -> Result<Self> {
        let (kind, rest) = s.split_once(':').ok_or_else(|| anyhow!("bad link spec {s}"))?;
        Ok(match kind {
            "udp" | "udpin" => LinkSpec::Udp { bind: rest.to_string() },
            "udpout" => LinkSpec::Udpout { remote: rest.to_string() },
            "tcp" => LinkSpec::Tcp { addr: rest.to_string() },
            "serial" => {
                let (path, baud) = match rest.rsplit_once(':') {
                    Some((p, b)) if b.parse::<u32>().is_ok() => (p.to_string(), b.parse()?),
                    _ => (rest.to_string(), 115200),
                };
                LinkSpec::Serial { path, baud }
            }
            _ => return Err(anyhow!("unknown link kind {kind}")),
        })
    }
    pub fn label(&self) -> String {
        match self {
            LinkSpec::Udp { bind } => format!("UDP listen {bind}"),
            LinkSpec::Udpout { remote } => format!("UDP → {remote}"),
            LinkSpec::Tcp { addr } => format!("TCP {addr}"),
            LinkSpec::Serial { path, baud } => format!("Serial {path} @ {baud}"),
        }
    }
}

#[derive(Default, Debug)]
pub struct LinkStats {
    pub rx_msgs: AtomicU64,
    pub rx_bytes: AtomicU64,
    pub tx_bytes: AtomicU64,
    pub rx_errors: AtomicU64,
    pub connected: AtomicBool,
}

pub struct Incoming {
    pub link: u32,
    pub peer: Option<SocketAddr>,
    pub header: MavHeader,
    pub msg: MavMessage,
}

/// A frame to send; `peer: None` means every peer of the link.
pub struct Outgoing {
    pub peer: Option<SocketAddr>,
    pub bytes: Vec<u8>,
}

pub fn spawn(
    id: u32,
    spec: LinkSpec,
    to_core: mpsc::Sender<Incoming>,
    stats: Arc<LinkStats>,
) -> (mpsc::Sender<Outgoing>, tokio::task::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel::<Outgoing>(1024);
    let h = tokio::spawn(async move {
        let r = match spec {
            LinkSpec::Udp { bind } => run_udp(id, &bind, None, to_core, rx, stats.clone()).await,
            LinkSpec::Udpout { remote } => {
                run_udp(id, "0.0.0.0:0", Some(remote), to_core, rx, stats.clone()).await
            }
            LinkSpec::Tcp { addr } => {
                run_stream(id, to_core, rx, stats.clone(), move || {
                    let addr = addr.clone();
                    async move {
                        let s = TcpStream::connect(&addr).await?;
                        s.set_nodelay(true)?;
                        Ok(s)
                    }
                })
                .await
            }
            LinkSpec::Serial { path, baud } => {
                run_stream(id, to_core, rx, stats.clone(), move || {
                    let path = path.clone();
                    async move {
                        use tokio_serial::SerialPortBuilderExt;
                        Ok(tokio_serial::new(&path, baud).open_native_async()?)
                    }
                })
                .await
            }
        };
        stats.connected.store(false, Ordering::Relaxed);
        if let Err(e) = r {
            tracing::warn!("link {id} stopped: {e:#}");
        }
    });
    (tx, h)
}

async fn run_udp(
    id: u32,
    bind: &str,
    remote: Option<String>,
    to_core: mpsc::Sender<Incoming>,
    mut rx: mpsc::Receiver<Outgoing>,
    stats: Arc<LinkStats>,
) -> Result<()> {
    let sock = UdpSocket::bind(bind).await?;
    // Large receive buffer: log downloads and high-rate streams arrive in bursts.
    let _ = socket2::SockRef::from(&sock).set_recv_buffer_size(8 << 20);
    let mut peers: Vec<SocketAddr> = Vec::new();
    if let Some(r) = remote {
        let addr = tokio::net::lookup_host(&r)
            .await?
            .next()
            .ok_or_else(|| anyhow!("cannot resolve {r}"))?;
        peers.push(addr);
        stats.connected.store(true, Ordering::Relaxed);
    }
    let mut buf = vec![0u8; 65536];
    loop {
        tokio::select! {
            r = sock.recv_from(&mut buf) => {
                let (n, from) = r?;
                stats.rx_bytes.fetch_add(n as u64, Ordering::Relaxed);
                if !peers.contains(&from) {
                    tracing::info!("link {id}: new UDP peer {from}");
                    peers.push(from);
                }
                stats.connected.store(true, Ordering::Relaxed);
                // A datagram carries whole frames; parse them all.
                let mut reader = MavlinkReader::new(&buf[..n]);
                loop {
                    match reader.read_any_message::<MavMessage>() {
                        Ok((header, msg)) => {
                            stats.rx_msgs.fetch_add(1, Ordering::Relaxed);
                            let _ = to_core.send(Incoming { link: id, peer: Some(from), header, msg }).await;
                        }
                        Err(mavlink::error::MessageReadError::Io(_)) => break,
                        Err(_) => { stats.rx_errors.fetch_add(1, Ordering::Relaxed); }
                    }
                }
            }
            out = rx.recv() => {
                let Some(out) = out else { return Ok(()) };
                match out.peer {
                    Some(p) => { let _ = sock.send_to(&out.bytes, p).await; }
                    None => for p in &peers { let _ = sock.send_to(&out.bytes, p).await; },
                }
                stats.tx_bytes.fetch_add(out.bytes.len() as u64, Ordering::Relaxed);
            }
        }
    }
}

/// Byte-stream links (TCP, serial) with automatic reconnect.
async fn run_stream<S, F, Fut>(
    id: u32,
    to_core: mpsc::Sender<Incoming>,
    mut rx: mpsc::Receiver<Outgoing>,
    stats: Arc<LinkStats>,
    connect: F,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = Result<S>>,
{
    loop {
        let stream = match connect().await {
            Ok(s) => s,
            Err(e) => {
                tracing::debug!("link {id}: connect failed: {e:#}");
                stats.connected.store(false, Ordering::Relaxed);
                // Drain outgoing while disconnected so senders never block.
                let deadline = tokio::time::sleep(Duration::from_secs(2));
                tokio::pin!(deadline);
                loop {
                    tokio::select! {
                        _ = &mut deadline => break,
                        m = rx.recv() => if m.is_none() { return Ok(()) },
                    }
                }
                continue;
            }
        };
        tracing::info!("link {id}: connected");
        stats.connected.store(true, Ordering::Relaxed);
        let (rd, mut wr) = tokio::io::split(stream);
        let mut reader = AsyncMavlinkReader::new(rd);
        loop {
            tokio::select! {
                r = reader.read_any_message::<MavMessage>() => match r {
                    Ok((header, msg)) => {
                        stats.rx_msgs.fetch_add(1, Ordering::Relaxed);
                        let _ = to_core.send(Incoming { link: id, peer: None, header, msg }).await;
                    }
                    Err(mavlink::error::MessageReadError::Io(e)) => {
                        tracing::info!("link {id}: closed: {e}");
                        break;
                    }
                    Err(_) => { stats.rx_errors.fetch_add(1, Ordering::Relaxed); }
                },
                out = rx.recv() => {
                    let Some(out) = out else { return Ok(()) };
                    if wr.write_all(&out.bytes).await.is_err() { break; }
                    stats.tx_bytes.fetch_add(out.bytes.len() as u64, Ordering::Relaxed);
                }
            }
        }
        stats.connected.store(false, Ordering::Relaxed);
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

pub fn serial_ports() -> Vec<String> {
    tokio_serial::available_ports()
        .map(|v| v.into_iter().map(|p| p.port_name).collect())
        .unwrap_or_default()
}

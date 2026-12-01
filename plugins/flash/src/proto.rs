//! Firmware flashing over USB/serial with the PX4 bootloader protocol, which
//! both ArduPilot (ChibiOS bootloader) and PX4 use. Reads .apj / .px4 files
//! (JSON with a zlib-compressed, base64-encoded image) and follows
//! PX4's Tools/px_uploader.py: sync, identify, erase, program, verify CRC, boot.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use serde_json::{json, Value};

const INSYNC: u8 = 0x12;
const EOC: u8 = 0x20;
const OK: u8 = 0x10;
const FAILED: u8 = 0x11;
const INVALID: u8 = 0x13;
const GET_SYNC: u8 = 0x21;
const GET_DEVICE: u8 = 0x22;
const CHIP_ERASE: u8 = 0x23;
const PROG_MULTI: u8 = 0x27;
const GET_CRC: u8 = 0x29;
const REBOOT: u8 = 0x30;
const INFO_BL_REV: u8 = 1;
const INFO_BOARD_ID: u8 = 2;
const INFO_BOARD_REV: u8 = 3;
const INFO_FLASH_SIZE: u8 = 4;
const PROG_MULTI_MAX: usize = 252;

pub struct Firmware {
    pub board_id: u32,
    pub image: Vec<u8>,
    pub summary: String,
    pub has_extf: bool,
}

pub fn parse_firmware(text: &str) -> Result<Firmware> {
    let v: Value = serde_json::from_str(text).context("not an .apj/.px4 firmware file (JSON expected)")?;
    let b64 = v["image"].as_str().ok_or_else(|| anyhow!("firmware file has no image"))?;
    let z = base64::engine::general_purpose::STANDARD.decode(b64.trim()).context("bad base64 image")?;
    let mut image = Vec::new();
    flate2::read::ZlibDecoder::new(&z[..]).read_to_end(&mut image).context("bad zlib image")?;
    if let Some(sz) = v["image_size"].as_u64() {
        if sz as usize != image.len() {
            bail!("image size mismatch: header {sz}, decoded {}", image.len());
        }
    }
    while image.len() % 4 != 0 {
        image.push(0xff);
    }
    Ok(Firmware {
        board_id: v["board_id"].as_u64().unwrap_or(0) as u32,
        image,
        summary: format!(
            "{} {}",
            v["summary"].as_str().or(v["description"].as_str()).unwrap_or(""),
            v["git_identity"].as_str().unwrap_or("")
        )
        .trim()
        .to_string(),
        has_extf: v["extf_image_size"].as_u64().unwrap_or(0) > 0,
    })
}

/// CRC as computed by the bootloader: CRC-32 table, initial 0, no final xor,
/// over the image padded with 0xFF up to the flash size.
fn crc32(data: &[u8], mut state: u32) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *e = c;
        }
        t
    });
    for b in data {
        state = t[((state ^ *b as u32) & 0xff) as usize] ^ (state >> 8);
    }
    state
}

pub fn expected_crc(image: &[u8], flash_size: usize) -> u32 {
    let mut s = crc32(image, 0);
    let mut n = image.len();
    while n < flash_size {
        s = crc32(&[0xff; 4], s);
        n += 4;
    }
    s
}

struct Bl {
    port: Box<dyn serialport::SerialPort>,
}

impl Bl {
    fn send(&mut self, b: &[u8]) -> Result<()> {
        self.port.write_all(b)?;
        self.port.flush()?;
        Ok(())
    }
    fn recv(&mut self, n: usize, timeout: Duration) -> Result<Vec<u8>> {
        let mut out = vec![0u8; n];
        let mut got = 0;
        let deadline = Instant::now() + timeout;
        while got < n {
            if Instant::now() > deadline {
                bail!("timeout waiting for the bootloader");
            }
            match self.port.read(&mut out[got..]) {
                Ok(0) => {}
                Ok(k) => got += k,
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(out)
    }
    fn sync_reply(&mut self, timeout: Duration) -> Result<()> {
        let r = self.recv(2, timeout)?;
        match (r[0], r[1]) {
            (INSYNC, OK) => Ok(()),
            (INSYNC, FAILED) => bail!("bootloader reports failure"),
            (INSYNC, INVALID) => bail!("bootloader: invalid operation"),
            (a, b) => bail!("lost sync with the bootloader ({a:#04x} {b:#04x})"),
        }
    }
    fn sync(&mut self) -> Result<()> {
        let _ = self.port.clear(serialport::ClearBuffer::Input);
        self.send(&[GET_SYNC, EOC])?;
        self.sync_reply(Duration::from_millis(500))
    }
    fn info(&mut self, p: u8) -> Result<u32> {
        self.send(&[GET_DEVICE, p, EOC])?;
        let v = self.recv(4, Duration::from_secs(1))?;
        self.sync_reply(Duration::from_secs(1))?;
        Ok(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
    }
}

/// Opens the port, retrying while the board re-enumerates, until it answers GET_SYNC.
fn connect(path: &str, baud: u32, wait: Duration) -> Result<Bl> {
    let deadline = Instant::now() + wait;
    let mut last = anyhow!("no bootloader on {path}");
    while Instant::now() < deadline {
        match serialport::new(path, baud).timeout(Duration::from_millis(100)).open() {
            Ok(port) => {
                let mut bl = Bl { port };
                for _ in 0..3 {
                    if bl.sync().is_ok() {
                        return Ok(bl);
                    }
                }
                last = anyhow!("{path} is open but no bootloader answers (is the autopilot running its firmware?)");
            }
            Err(e) => last = anyhow!("open {path}: {e}"),
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Err(last)
}

/// Flashes `fw` to the bootloader on `path`. `progress(stage, fraction)` is called along the way.
pub fn flash(path: &str, baud: u32, fw: &Firmware, wait: Duration, progress: &mut dyn FnMut(&str, f32)) -> Result<Value> {
    progress("Waiting for bootloader", 0.0);
    let mut bl = connect(path, baud, wait)?;
    let bl_rev = bl.info(INFO_BL_REV)?;
    let board_id = bl.info(INFO_BOARD_ID)?;
    let board_rev = bl.info(INFO_BOARD_REV)?;
    let flash_size = bl.info(INFO_FLASH_SIZE)? as usize;
    tracing::info!("bootloader rev {bl_rev}, board {board_id} rev {board_rev}, flash {flash_size}");
    if !(2..=5).contains(&bl_rev) {
        bail!("unsupported bootloader revision {bl_rev}");
    }
    if fw.board_id != 0 && fw.board_id != board_id {
        bail!("firmware is for board id {} but this board is {board_id}: pick the firmware built for this board", fw.board_id);
    }
    if fw.image.len() > flash_size {
        bail!("firmware ({} bytes) is larger than the flash ({flash_size} bytes)", fw.image.len());
    }
    progress("Erasing", 0.0);
    bl.send(&[CHIP_ERASE, EOC])?;
    bl.sync_reply(Duration::from_secs(30)).context("erase")?;
    let n = fw.image.len();
    for (i, chunk) in fw.image.chunks(PROG_MULTI_MAX).enumerate() {
        let mut pkt = Vec::with_capacity(chunk.len() + 3);
        pkt.push(PROG_MULTI);
        pkt.push(chunk.len() as u8);
        pkt.extend_from_slice(chunk);
        pkt.push(EOC);
        bl.send(&pkt)?;
        bl.sync_reply(Duration::from_secs(2)).with_context(|| format!("program at offset {}", i * PROG_MULTI_MAX))?;
        if i % 32 == 0 {
            progress("Programming", ((i * PROG_MULTI_MAX) as f32 / n as f32).min(1.0));
        }
    }
    progress("Verifying", 1.0);
    bl.send(&[GET_CRC, EOC])?;
    let c = bl.recv(4, Duration::from_secs(10))?;
    bl.sync_reply(Duration::from_secs(2))?;
    let got = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
    let want = expected_crc(&fw.image, flash_size);
    if got != want {
        bail!("verify failed: CRC {got:#010x}, expected {want:#010x}");
    }
    progress("Rebooting", 1.0);
    bl.send(&[REBOOT, EOC])?;
    let _ = bl.sync_reply(Duration::from_millis(500));
    Ok(json!({"bootloader_rev": bl_rev, "board_id": board_id, "board_rev": board_rev, "flash_size": flash_size, "bytes": n, "crc": format!("{got:#010x}")}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crc_matches_zlib_style_reference() {
        // px_uploader.py crc32(b"123456789", 0) == 0x2DFD2D88 (no init/final inversion)
        assert_eq!(crc32(b"123456789", 0), 0x2DFD_2D88);
    }
    #[test]
    fn parses_apj() {
        use std::io::Write as _;
        let img = vec![1u8, 2, 3, 4, 5, 6];
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(&img).unwrap();
        let b64 = base64::engine::general_purpose::STANDARD.encode(z.finish().unwrap());
        let fw = parse_firmware(&format!(r#"{{"board_id": 140, "image": "{b64}", "image_size": 6, "summary": "CubeOrange"}}"#)).unwrap();
        assert_eq!(fw.board_id, 140);
        assert_eq!(fw.image, vec![1, 2, 3, 4, 5, 6, 0xff, 0xff]);
    }
}

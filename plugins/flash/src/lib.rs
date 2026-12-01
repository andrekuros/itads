//! Firmware upload (ArduPilot .apj / PX4 .px4) with the PX4 bootloader protocol.
//! Shows a long-running job: the work runs in a task with a `HostHandle`,
//! calls host methods (to borrow the serial port), publishes progress and
//! answers the original call when done.

mod proto;

use std::time::Duration;

use itads_sdk::prelude::*;

#[derive(Default)]
pub struct FlashPlugin {
    busy: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

async fn job(host: HostHandle, reply: Reply, port: String, baud: u32, text: Option<String>, url: Option<String>) -> Result<Value, String> {
    let progress = |stage: &str, pct: f32| host.publish("flash.progress", json!({"stage": stage, "pct": pct.round()}));
    // Release the port if a link uses it, rebooting its vehicles into the bootloader.
    let links = host.call("host.links", json!({})).await.unwrap_or(json!([]));
    let vehicles = host.call("host.vehicles", json!({})).await.unwrap_or(json!([]));
    let mut relink = None;
    for l in links.as_array().cloned().unwrap_or_default() {
        if l["spec"]["kind"] == "serial" && l["spec"]["path"] == port.as_str() {
            for v in vehicles.as_array().cloned().unwrap_or_default().iter().filter(|v| v["link"] == l["id"]) {
                let (s, c) = (v["sysid"].as_u64().unwrap_or(0) as u8, v["compid"].as_u64().unwrap_or(1) as u8);
                // param1 = 3: reboot and stay in the bootloader
                host.send_mavlink(s, MavMessage::COMMAND_LONG(COMMAND_LONG_DATA {
                    param1: 3., param2: 0., param3: 0., param4: 0., param5: 0., param6: 0., param7: 0.,
                    command: MavCmd::MAV_CMD_PREFLIGHT_REBOOT_SHUTDOWN, target_system: s, target_component: c, confirmation: 0,
                }));
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            if host.call("host.link_remove", json!({"link": l["id"]})).await.is_ok() {
                relink = Some(format!("serial:{}:{}", port, l["spec"]["baud"].as_u64().unwrap_or(115200)));
            }
        }
    }
    let text = match (text, url) {
        (Some(t), _) => t,
        (None, Some(u)) => {
            progress(&format!("Downloading {u}"), 0.0);
            let r = reqwest::get(&u).await.map_err(|e| format!("download failed: {e}"))?;
            if !r.status().is_success() {
                return Err(format!("download failed: HTTP {}", r.status()));
            }
            r.text().await.map_err(|e| e.to_string())?
        }
        _ => return Err("give firmware (file contents) or url".into()),
    };
    let h2 = host.clone();
    let result = tokio::task::spawn_blocking(move || {
        let fw = proto::parse_firmware(&text).map_err(|e| format!("{e:#}"))?;
        h2.publish("flash.progress", json!({"stage": format!("Firmware: {} ({} bytes, board {})", fw.summary, fw.image.len(), fw.board_id), "pct": 0}));
        let mut last = (String::new(), -1.0f32);
        let mut cb = |stage: &str, frac: f32| {
            if stage != last.0 || frac - last.1 >= 0.02 {
                last = (stage.to_string(), frac);
                h2.publish("flash.progress", json!({"stage": stage, "pct": (frac * 100.0).round()}));
            }
        };
        let mut r = proto::flash(&port, baud, &fw, Duration::from_secs(20), &mut cb).map_err(|e| format!("{e:#}"));
        if let Ok(v) = r.as_mut() {
            v["summary"] = json!(fw.summary);
            if fw.has_extf {
                v["warning"] = json!("this firmware also has an external-flash image, which was not written");
            }
        }
        r
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    if let Some(spec) = relink {
        tokio::time::sleep(Duration::from_secs(3)).await; // let the new firmware boot
        let _ = host.call("host.link_add", json!({"spec": spec})).await;
    }
    let _ = reply;
    result
}

impl Plugin for FlashPlugin {
    fn manifest(&self) -> Manifest {
        Manifest::new("flash", "Firmware upload")
            .describe("Flashes ArduPilot .apj and PX4 .px4 firmware over USB/serial (bootloader protocol): board check, erase, program, CRC verify, reboot.")
            .method(
                MethodSpec::new("flash", "Write firmware to the board on a serial port")
                    .req("port", "string", "/dev/ttyACM0, COM3 …")
                    .opt("baud", "integer", "Default 115200 (ignored over USB)")
                    .opt("firmware", "string", "Contents of the .apj/.px4 file")
                    .opt("url", "string", "…or a URL to download it from")
                    .returns("{board_id, board_rev, bootloader_rev, flash_size, bytes, crc, summary}"),
            )
            .publishes(&["flash.progress"])
    }

    fn on_call(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) {
        if method != "flash" {
            return ctx.unknown(reply, method);
        }
        use std::sync::atomic::Ordering;
        let port = match p.str("port") {
            Ok(s) => s.to_string(),
            Err(e) => return ctx.err(reply, e),
        };
        if self.busy.swap(true, Ordering::SeqCst) {
            return ctx.err(reply, "a firmware upload is already running");
        }
        let (baud, text, url) = (p.f64_or("baud", 115200.0) as u32, p.opt_str("firmware").map(String::from), p.opt_str("url").map(String::from));
        let host = ctx.host.clone();
        let busy = self.busy.clone();
        tokio::spawn(async move {
            let r = job(host.clone(), reply, port, baud, text, url).await;
            busy.store(false, Ordering::SeqCst);
            host.reply(reply, r);
        });
    }
}

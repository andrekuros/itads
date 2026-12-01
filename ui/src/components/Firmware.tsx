// Firmware upload (ArduPilot .apj / PX4 .px4) through the core's bootloader flasher.
import { useEffect, useState } from "preact/hooks";
import { onEvent, rpc, serialPorts, toast } from "../api";

const VEHICLES = ["Copter", "Plane", "Rover", "Sub", "Blimp", "Tracker"];

export function Firmware() {
  const [port, setPort] = useState("");
  const [file, setFile] = useState<{ name: string; text: string } | null>(null);
  const [board, setBoard] = useState(localStorage.getItem("itads.fwboard") ?? "CubeOrange");
  const [veh, setVeh] = useState("Copter");
  const [channel, setChannel] = useState("stable");
  const [src, setSrc] = useState<"file" | "ardupilot">("file");
  const [prog, setProg] = useState<{ stage: string; pct: number } | null>(null);
  const [result, setResult] = useState<any>(null);
  useEffect(() => {
    rpc<string[]>("host.serial_ports").then((p) => {
      serialPorts.value = p;
      if (!port && p.length) setPort(p[0]);
    }).catch(() => {});
    return onEvent((e) => e.topic === "flash.progress" && setProg({ stage: e.stage, pct: e.pct }));
  }, []);
  const url = `https://firmware.ardupilot.org/${veh}/${channel}/${board}/ardu${veh.toLowerCase()}.apj`;
  const busy = prog != null && result == null;

  async function go() {
    if (!confirm(`Flash ${src === "file" ? file?.name : url} to ${port}?\n\nDo not unplug the board until it finishes.`)) return;
    setResult(null);
    setProg({ stage: "Starting", pct: 0 });
    localStorage.setItem("itads.fwboard", board);
    try {
      const r = await rpc("flash.flash", src === "file" ? { port, firmware: file!.text } : { port, url });
      setResult(r);
      toast(`Firmware written (${r.bytes} bytes, CRC ${r.crc}). The board is rebooting.`, "ok", 8000);
    } catch (e: any) {
      setResult({ error: e.message });
      toast(e.message, "err", 8000);
    }
  }

  return (
    <div class="panel col">
      <div class="row">
        <label>
          Port{" "}
          {serialPorts.value.length ? (
            <select value={port} onChange={(e) => setPort((e.target as HTMLSelectElement).value)}>
              {serialPorts.value.map((p) => (
                <option>{p}</option>
              ))}
            </select>
          ) : (
            <input placeholder="/dev/ttyACM0 or COM3" value={port} onInput={(e) => setPort((e.target as HTMLInputElement).value)} />
          )}
        </label>
        <button class="small" onClick={() => rpc<string[]>("host.serial_ports").then((p) => (serialPorts.value = p))}>↻</button>
      </div>
      <div class="row">
        <label class="row" style={{ gap: "4px" }}>
          <input type="radio" checked={src === "file"} onChange={() => setSrc("file")} /> File (.apj / .px4)
        </label>
        <label class="row" style={{ gap: "4px" }}>
          <input type="radio" checked={src === "ardupilot"} onChange={() => setSrc("ardupilot")} /> Download ArduPilot
        </label>
      </div>
      {src === "file" ? (
        <div class="row">
          <button onClick={() => (document.getElementById("fwfile") as HTMLInputElement).click()}>Choose firmware…</button>
          <input
            id="fwfile"
            type="file"
            accept=".apj,.px4"
            style={{ display: "none" }}
            onChange={async (e) => {
              const f = (e.target as HTMLInputElement).files?.[0];
              if (f) setFile({ name: f.name, text: await f.text() });
            }}
          />
          <span class="mono">{file?.name ?? "no file"}</span>
        </div>
      ) : (
        <div class="row">
          <select value={veh} onChange={(e) => setVeh((e.target as HTMLSelectElement).value)}>
            {VEHICLES.map((v) => (
              <option>{v}</option>
            ))}
          </select>
          <select value={channel} onChange={(e) => setChannel((e.target as HTMLSelectElement).value)}>
            {["stable", "beta", "latest"].map((c) => (
              <option>{c}</option>
            ))}
          </select>
          <label>
            Board <input value={board} onInput={(e) => setBoard((e.target as HTMLInputElement).value)} style={{ width: "160px" }} />
          </label>
          <span class="muted mono" style={{ fontSize: "11px" }}>{url}</span>
        </div>
      )}
      <div class="row">
        <button class="primary" disabled={busy || !port || (src === "file" && !file)} onClick={go}>
          Flash firmware
        </button>
        {prog && (
          <span class="grow">
            {prog.stage} {prog.pct ? `${prog.pct}%` : ""}
            <div class="progress" style={{ marginTop: "4px" }}>
              <div style={{ width: `${prog.pct}%` }} />
            </div>
          </span>
        )}
      </div>
      {result && !result.error && (
        <div class="ok">
          Done: {result.summary} · board {result.board_id} rev {result.board_rev} · bootloader v{result.bootloader_rev} · {result.bytes} bytes · CRC {result.crc}
          {result.warning ? <div class="warn">{result.warning}</div> : null}
        </div>
      )}
      {result?.error && <div class="err">{result.error}</div>}
      <p class="muted" style={{ margin: 0, fontSize: "12px" }}>
        Plug the autopilot in by USB. If it is already connected here, ITA-DS reboots it into the bootloader, flashes it and reconnects.
        Otherwise plug it in right after pressing Flash (the bootloader waits a few seconds). The board id inside the file must match the board.
        PX4 builds: download <span class="mono">.px4</span> files from the PX4 releases page.
      </p>
    </div>
  );
}

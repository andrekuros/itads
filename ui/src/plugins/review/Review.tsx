// Flight-log review: open a DataFlash .bin or PX4 .ulg (local file or one the
// core downloaded), browse message types and plot any fields over time.
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { rpc, toast } from "../../api";
import { parseLog, type ParsedLog } from "../../logparse";
import { fmtBytes } from "../../util";

const PALETTE = ["#38bdf8", "#f472b6", "#facc15", "#34d399", "#fb923c", "#a78bfa", "#f87171", "#2dd4bf"];

const AP_COPTER_MODES: Record<number, string> = {
  0: "STABILIZE", 1: "ACRO", 2: "ALT_HOLD", 3: "AUTO", 4: "GUIDED", 5: "LOITER", 6: "RTL", 7: "CIRCLE", 9: "LAND",
  11: "DRIFT", 13: "SPORT", 15: "AUTOTUNE", 16: "POSHOLD", 17: "BRAKE", 20: "GUIDED_NOGPS", 21: "SMART_RTL", 22: "FLOWHOLD",
};
const PX4_NAV: Record<number, string> = {
  0: "MANUAL", 1: "ALTITUDE", 2: "POSITION", 3: "MISSION", 4: "HOLD", 5: "RETURN", 10: "ACRO", 12: "DESCEND", 13: "TERMINATION",
  14: "OFFBOARD", 15: "STABILIZED", 17: "TAKEOFF", 18: "LAND", 19: "FOLLOW", 20: "PRECLAND", 21: "ORBIT", 22: "VTOL_TAKEOFF",
};

const PRESETS: Record<string, Record<string, string[]>> = {
  dataflash: {
    "Roll: desired vs actual": ["ATT.DesRoll", "ATT.Roll"],
    "Pitch: desired vs actual": ["ATT.DesPitch", "ATT.Pitch"],
    "Yaw: desired vs actual": ["ATT.DesYaw", "ATT.Yaw"],
    "Altitude (desired, EKF, baro)": ["CTUN.DAlt", "CTUN.Alt", "CTUN.BAlt"],
    "Throttle & hover": ["CTUN.ThO", "CTUN.ThH"],
    "Vibration": ["VIBE.VibeX", "VIBE.VibeY", "VIBE.VibeZ"],
    "Battery": ["BAT.Volt", "BAT.Curr"],
    "Motor outputs": ["RCOU.C1", "RCOU.C2", "RCOU.C3", "RCOU.C4"],
    "Roll rate PID": ["PIDR.Tar", "PIDR.Act", "PIDR.P", "PIDR.I", "PIDR.D"],
    "Optical flow": ["OF.flowX", "OF.flowY", "OF.bodyX", "OF.bodyY"],
  },
  ulog: {
    "Body rates": ["vehicle_angular_velocity.xyz[0]", "vehicle_angular_velocity.xyz[1]", "vehicle_angular_velocity.xyz[2]"],
    "Rate setpoint vs actual (roll)": ["vehicle_rates_setpoint.roll", "vehicle_angular_velocity.xyz[0]"],
    "Local position z / setpoint": ["vehicle_local_position.z", "vehicle_local_position_setpoint.z"],
    "Velocity NED": ["vehicle_local_position.vx", "vehicle_local_position.vy", "vehicle_local_position.vz"],
    "Battery": ["battery_status.voltage_v", "battery_status.current_a"],
    "Motor outputs": ["actuator_outputs.output[0]", "actuator_outputs.output[1]", "actuator_outputs.output[2]", "actuator_outputs.output[3]"],
    "Vibration (accel)": ["sensor_combined.accelerometer_m_s2[0]", "sensor_combined.accelerometer_m_s2[1]", "sensor_combined.accelerometer_m_s2[2]"],
  },
};

interface FileInfo {
  name: string;
  size: number;
  url: string;
}

export function Review() {
  const [log, setLog] = useState<ParsedLog | null>(null);
  const [name, setName] = useState("");
  const [series, setSeries] = useState<string[]>([]);
  const [q, setQ] = useState("");
  const [open, setOpen] = useState<string | null>(null);
  const [files, setFiles] = useState<FileInfo[]>([]);
  const [busy, setBusy] = useState("");

  useEffect(() => {
    rpc("logs.files").then((f) => setFiles(f.logs)).catch(() => {});
  }, []);

  async function load(buf: ArrayBuffer, n: string) {
    setBusy(`Parsing ${n}…`);
    await new Promise((r) => setTimeout(r, 20));
    try {
      const L = parseLog(buf, n);
      setLog(L);
      setName(n);
      const first = Object.entries(PRESETS[L.kind])[0][1].filter((s) => has(L, s));
      setSeries(first);
    } catch (e: any) {
      toast(`Cannot read ${n}: ${e.message}`, "err");
    }
    setBusy("");
  }

  if (!log)
    return (
      <div
        class="page"
        onDragOver={(e) => e.preventDefault()}
        onDrop={async (e) => {
          e.preventDefault();
          const f = e.dataTransfer?.files[0];
          if (f) load(await f.arrayBuffer(), f.name);
        }}
      >
        <div class="empty">
          <div style={{ fontSize: "16px", color: "var(--text)" }}>Review a flight log</div>
          <div>ArduPilot DataFlash (.bin) or PX4 ULog (.ulg). Drop a file here, pick one, or open one downloaded from the vehicle.</div>
          <label class="row">
            <button class="primary" onClick={() => (document.getElementById("logfile") as HTMLInputElement).click()}>Open file…</button>
            <input
              id="logfile"
              type="file"
              accept=".bin,.BIN,.ulg,.log"
              style={{ display: "none" }}
              onChange={async (e) => {
                const f = (e.target as HTMLInputElement).files?.[0];
                if (f) load(await f.arrayBuffer(), f.name);
              }}
            />
          </label>
          {busy && <div>{busy}</div>}
          {files.length > 0 && (
            <table style={{ maxWidth: "560px" }}>
              <tbody>
                {files.map((f) => (
                  <tr>
                    <td class="mono">{f.name}</td>
                    <td>{fmtBytes(f.size)}</td>
                    <td>
                      <button
                        class="small"
                        onClick={async () => {
                          setBusy(`Loading ${f.name}…`);
                          const r = await fetch(f.url);
                          load(await r.arrayBuffer(), f.name);
                        }}
                      >
                        Open
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </div>
    );

  const ql = q.toLowerCase();
  const names = Object.keys(log.msgs).sort();
  const toggle = (s: string) => setSeries(series.includes(s) ? series.filter((x) => x !== s) : [...series, s].slice(-8));

  return (
    <div class="page" style={{ gridTemplateColumns: "280px 1fr" }}>
      <div style={{ display: "flex", flexDirection: "column", minHeight: 0, borderRight: "1px solid var(--line)" }}>
        <div class="col" style={{ padding: "8px" }}>
          <div class="row">
            <b class="mono grow" style={{ overflow: "hidden", textOverflow: "ellipsis" }} title={name}>{name}</b>
            <button class="small" onClick={() => setLog(null)}>Close</button>
          </div>
          <span class="muted" style={{ fontSize: "12px" }}>
            {log.kind === "ulog" ? "PX4 ULog" : "DataFlash"} · {names.length} messages · {log.duration.toFixed(0)} s · {Object.keys(log.params).length} params
          </span>
          <select
            onChange={(e) => {
              const k = (e.target as HTMLSelectElement).value;
              if (k) setSeries(PRESETS[log.kind][k].filter((s) => has(log, s)));
            }}
          >
            <option value="">Presets…</option>
            {Object.keys(PRESETS[log.kind]).map((k) => (
              <option>{k}</option>
            ))}
          </select>
          <input placeholder="Filter messages / fields…" value={q} onInput={(e) => setQ((e.target as HTMLInputElement).value)} />
        </div>
        <div class="tablewrap" style={{ padding: "0 8px 8px" }}>
          {names
            .filter((n) => !ql || n.toLowerCase().includes(ql) || log.msgs[n].fields.some((f) => f.toLowerCase().includes(ql)))
            .map((n) => {
              const m = log.msgs[n];
              const isOpen = open === n || (ql.length > 1 && !n.toLowerCase().includes(ql));
              return (
                <div>
                  <div style={{ cursor: "pointer", padding: "2px 0" }} onClick={() => setOpen(open === n ? null : n)}>
                    <span class="muted">{isOpen ? "▾" : "▸"}</span> <span class="mono">{n}</span>{" "}
                    <span class="muted" style={{ fontSize: "11px" }}>({m.cols.t.length})</span>
                  </div>
                  {isOpen &&
                    m.fields
                      .filter((f) => f !== "TimeUS" && (!ql || n.toLowerCase().includes(ql) || f.toLowerCase().includes(ql)))
                      .map((f) => {
                        const key = `${n}.${f}`;
                        const k = series.indexOf(key);
                        return (
                          <label style={{ display: "flex", gap: "6px", paddingLeft: "16px", fontSize: "12px" }}>
                            <input type="checkbox" checked={k >= 0} onChange={() => toggle(key)} />
                            <span class="mono" style={{ color: k >= 0 ? PALETTE[k % PALETTE.length] : undefined }}>{f}</span>
                          </label>
                        );
                      })}
                </div>
              );
            })}
        </div>
      </div>
      <div class="content" style={{ display: "flex", flexDirection: "column", gap: "8px" }}>
        <Plot log={log} series={series} />
        <div class="legend">
          {series.map((s, k) => (
            <span>
              <i style={{ background: PALETTE[k % PALETTE.length] }} />
              {s}
              <button class="small" onClick={() => toggle(s)}>✕</button>
            </span>
          ))}
        </div>
        <div class="row" style={{ alignItems: "flex-start" }}>
          <div class="grow">
            <h4>Messages</h4>
            <div class="msgs" style={{ maxHeight: "180px" }}>
              {log.messages.map((m) => (
                <div>
                  {m.t.toFixed(1).padStart(7)} s  {m.text}
                </div>
              ))}
            </div>
          </div>
          <div style={{ width: "320px" }}>
            <h4>Flight modes</h4>
            <div class="msgs" style={{ maxHeight: "180px" }}>
              {log.modes.map((m) => (
                <div>
                  {m.t.toFixed(1).padStart(7)} s  {modeName(log, m.mode)}
                </div>
              ))}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

function has(L: ParsedLog, s: string) {
  const i = s.indexOf(".");
  return !!L.msgs[s.slice(0, i)]?.cols[s.slice(i + 1)];
}

function modeName(L: ParsedLog, m: number | string) {
  if (typeof m === "string") return m;
  return (L.kind === "ulog" ? PX4_NAV : AP_COPTER_MODES)[m] ?? `mode ${m}`;
}

function Plot({ log, series }: { log: ParsedLog; series: string[] }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [view, setView] = useState<[number, number]>([0, log.duration || 1]);
  const [cursor, setCursor] = useState<number | null>(null);
  const drag = useRef<{ x: number; v: [number, number] } | null>(null);
  useEffect(() => setView([0, log.duration || 1]), [log]);

  const data = useMemo(
    () =>
      series.map((s) => {
        const i = s.indexOf(".");
        const m = log.msgs[s.slice(0, i)];
        return { t: m?.cols.t ?? [], v: m?.cols[s.slice(i + 1)] ?? [] };
      }),
    [log, series],
  );

  useEffect(() => {
    const c = ref.current!;
    const W = c.clientWidth, H = c.clientHeight, dpr = devicePixelRatio || 1;
    c.width = W * dpr;
    c.height = H * dpr;
    const g = c.getContext("2d")!;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, W, H);
    const [a, b] = view;
    const L = 60, B = 22, T = 18;
    const X = (t: number) => L + ((t - a) / (b - a)) * (W - L - 8);
    // Mode bands
    log.modes.forEach((m, i) => {
      const t1 = log.modes[i + 1]?.t ?? log.duration;
      const x0 = Math.max(L, X(m.t)), x1 = Math.min(W - 8, X(t1));
      if (x1 <= x0) return;
      g.fillStyle = i % 2 ? "#111a24" : "#0e151d";
      g.fillRect(x0, T, x1 - x0, H - T - B);
      g.fillStyle = "#64748b";
      g.font = "10px system-ui";
      if (x1 - x0 > 40) g.fillText(modeName(log, m.mode), x0 + 3, T - 5);
    });
    let lo = Infinity, hi = -Infinity;
    for (const d of data)
      for (let i = 0; i < d.t.length; i++)
        if (d.t[i] >= a && d.t[i] <= b && isFinite(d.v[i])) (lo = Math.min(lo, d.v[i])), (hi = Math.max(hi, d.v[i]));
    if (!isFinite(lo)) return;
    if (hi - lo < 1e-9) (hi += 0.5), (lo -= 0.5);
    const pad = (hi - lo) * 0.06;
    (lo -= pad), (hi += pad);
    const Y = (v: number) => H - B - ((v - lo) / (hi - lo)) * (H - B - T);
    g.strokeStyle = "#1e293b";
    g.fillStyle = "#64748b";
    g.font = "10px system-ui";
    for (let i = 0; i <= 5; i++) {
      const v = lo + ((hi - lo) * i) / 5, y = Y(v);
      g.beginPath(); g.moveTo(L, y); g.lineTo(W - 8, y); g.stroke();
      g.fillText(v.toPrecision(4), 4, y + 3);
    }
    for (let i = 0; i <= 8; i++) {
      const t = a + ((b - a) * i) / 8;
      g.fillText(`${t.toFixed(b - a < 20 ? 1 : 0)} s`, X(t) - 10, H - 6);
    }
    data.forEach((d, k) => {
      g.strokeStyle = PALETTE[k % PALETTE.length];
      g.lineWidth = 1.3;
      g.beginPath();
      // Decimate to ~2 points per pixel (min/max) so 1M-sample logs stay smooth.
      const span = (b - a) / (W - L);
      let started = false, bucket = -Infinity, mn = 0, mx = 0, bt = 0;
      const flush = () => {
        if (bucket === -Infinity) return;
        const x = X(bt);
        started ? g.lineTo(x, Y(mn)) : g.moveTo(x, Y(mn));
        g.lineTo(x, Y(mx));
        started = true;
      };
      for (let i = 0; i < d.t.length; i++) {
        const t = d.t[i];
        if (t < a || t > b || !isFinite(d.v[i])) continue;
        const bk = Math.floor(t / span);
        if (bk !== bucket) {
          flush();
          bucket = bk; mn = mx = d.v[i]; bt = t;
        } else {
          mn = Math.min(mn, d.v[i]); mx = Math.max(mx, d.v[i]);
        }
      }
      flush();
      g.stroke();
    });
    if (cursor != null) {
      const x = X(cursor);
      g.strokeStyle = "#e2e8f0";
      g.setLineDash([3, 3]);
      g.beginPath(); g.moveTo(x, T); g.lineTo(x, H - B); g.stroke();
      g.setLineDash([]);
      g.font = "11px ui-monospace, monospace";
      data.forEach((d, k) => {
        const i = nearest(d.t, cursor);
        if (i < 0) return;
        g.fillStyle = PALETTE[k % PALETTE.length];
        g.fillText(`${series[k]} = ${(+d.v[i]).toPrecision(5)}`, Math.min(x + 6, W - 260), T + 14 + k * 14);
      });
      g.fillStyle = "#e2e8f0";
      g.fillText(`t = ${cursor.toFixed(2)} s`, Math.min(x + 6, W - 260), T + 14 + data.length * 14);
    }
  }, [data, view, cursor, log]);

  const tAt = (clientX: number) => {
    const r = ref.current!.getBoundingClientRect();
    return view[0] + ((clientX - r.left - 60) / (r.width - 68)) * (view[1] - view[0]);
  };
  return (
    <div>
      <canvas
        ref={ref}
        class="graph"
        style={{ height: "430px", cursor: "crosshair" }}
        onWheel={(e) => {
          e.preventDefault();
          const t = tAt(e.clientX), k = e.deltaY < 0 ? 0.8 : 1.25;
          const a = Math.max(0, t - (t - view[0]) * k), b = Math.min(log.duration, t + (view[1] - t) * k);
          if (b - a > 0.05) setView([a, b]);
        }}
        onMouseDown={(e) => (drag.current = { x: e.clientX, v: view })}
        onMouseMove={(e) => {
          setCursor(tAt(e.clientX));
          const d = drag.current;
          if (!d) return;
          const r = ref.current!.getBoundingClientRect();
          const dt = ((e.clientX - d.x) / (r.width - 68)) * (d.v[1] - d.v[0]);
          setView([d.v[0] - dt, d.v[1] - dt]);
        }}
        onMouseUp={() => (drag.current = null)}
        onMouseLeave={() => {
          drag.current = null;
          setCursor(null);
        }}
        onDblClick={() => setView([0, log.duration || 1])}
      />
      <div class="muted" style={{ fontSize: "11px", marginTop: "4px" }}>Wheel: zoom · drag: pan · double-click: full flight</div>
    </div>
  );
}

function nearest(t: number[], x: number): number {
  if (!t.length) return -1;
  let lo = 0, hi = t.length - 1;
  while (lo < hi) {
    const m = (lo + hi) >> 1;
    if (t[m] < x) lo = m + 1;
    else hi = m;
  }
  return lo;
}

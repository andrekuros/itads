// Simulator page: start simulated vehicles (real ArduCopter firmware + rust-sitl
// physics) and fly them like real ones. Talks only to the `sim` plugin's API.
import { useEffect, useState } from "preact/hooks";
import { act, onEvent, rpc, selected } from "../../api";

interface SimVehicle {
  instance: number;
  sysid: number;
  model: string;
  gps: boolean;
  speedup: number;
  home: string;
  link: number | null;
  mavlink: string;
  view_url: string | null;
  folder: string;
  uptime_s: number;
  running: boolean;
  exited: string | null;
}
interface Status {
  available: boolean;
  folder: string | null;
  problem: string | null;
  models: { id: string; name: string }[];
  vehicles: SimVehicle[];
}

const HOMES: { name: string; home: string }[] = [
  { name: "ITA, São José dos Campos", home: "-23.2096,-45.8758,600,0" },
  { name: "ArduPilot test field (Canberra)", home: "-35.363261,149.165230,584,353" },
];

export function Simulator() {
  const [st, setSt] = useState<Status | null>(null);
  const [model, setModel] = useState("quad");
  const [gps, setGps] = useState(true);
  const [speedup, setSpeedup] = useState(1);
  const [home, setHome] = useState(HOMES[0].home);
  const [busy, setBusy] = useState(false);
  const [view, setView] = useState<string | null>(null);
  const [log, setLog] = useState<{ instance: number; ardupilot: string; physics: string } | null>(null);

  const refresh = () => rpc<Status>("sim.status").then(setSt).catch(() => setSt(null));
  useEffect(() => {
    refresh();
    const t = setInterval(refresh, 5000);
    const off = onEvent((e) => {
      if (e.topic === "sim.vehicles") refresh();
    });
    return () => {
      clearInterval(t);
      off();
    };
  }, []);

  async function start() {
    setBusy(true);
    const v = await act("Start simulator", () => rpc<SimVehicle>("sim.start", { model, gps, speedup, home }), "Vehicle starting: it appears in a few seconds, ready to arm after GPS lock (about 30 s)");
    setBusy(false);
    if (v) {
      selected.value = v.sysid;
      if (v.view_url) setView(v.view_url);
      refresh();
    }
  }

  if (!st) return <div class="page"><div class="content muted">Loading…</div></div>;

  return (
    <div class="page split">
      <div class="content">
        <h3>Simulator</h3>
        <p class="muted">
          Simulated vehicles run the <b>real ArduCopter firmware</b> with rust-sitl's vehicle physics. Fly, plan, tune and test exactly as with a
          real drone: every page of ITA-DS works with them.
        </p>
        {!st.available ? (
          <div class="panel">
            <b>Simulator not installed.</b>
            <ol>
              <li>Download <code>rust-sitl-windows-x64.zip</code> (rust-sitl Downloads page).</li>
              <li>Unzip it into the <code>sim</code> folder of your ITA-DS data folder, so that it holds <code>sim\rust-sitl-windows\ardupilot\</code>.</li>
              <li>Come back to this page.</li>
            </ol>
            <details>
              <summary class="muted">Where ITA-DS looked</summary>
              <pre style={{ whiteSpace: "pre-wrap", fontSize: "12px" }}>{st.problem}</pre>
            </details>
            <button onClick={refresh}>Check again</button>
          </div>
        ) : (
          <div class="panel">
            <div class="row">
              <label>
                Vehicle{" "}
                <select value={model} onChange={(e) => setModel((e.target as HTMLSelectElement).value)}>
                  {st.models.map((m) => (
                    <option value={m.id}>{m.name}</option>
                  ))}
                </select>
              </label>
              {model === "indoor" && (
                <label title="Without GPS the vehicle uses optical flow and a rangefinder (fly LOITER above 1 m)">
                  <input type="checkbox" checked={gps} onChange={(e) => setGps((e.target as HTMLInputElement).checked)} /> GPS
                </label>
              )}
            </div>
            <div class="row" style={{ marginTop: "8px" }}>
              <label>
                Home{" "}
                <select value={HOMES.some((h) => h.home === home) ? home : ""} onChange={(e) => setHome((e.target as HTMLSelectElement).value || home)}>
                  {HOMES.map((h) => (
                    <option value={h.home}>{h.name}</option>
                  ))}
                  <option value="">Custom…</option>
                </select>
              </label>
              <input type="text" value={home} style={{ width: "230px" }} title="lat,lon,alt (m),heading (deg)" onInput={(e) => setHome((e.target as HTMLInputElement).value)} />
              <label>
                Speed{" "}
                <select value={speedup} onChange={(e) => setSpeedup(Number((e.target as HTMLSelectElement).value))}>
                  {[1, 2, 5, 10].map((s) => (
                    <option value={s}>{s}×</option>
                  ))}
                </select>
              </label>
              <span class="grow" />
              <button class="primary" disabled={busy} onClick={start}>
                Start vehicle
              </button>
            </div>
            <div class="muted" style={{ marginTop: "6px", fontSize: "12px" }}>
              From {st.folder}
            </div>
          </div>
        )}

        {st.vehicles.length > 0 && (
          <div class="panel">
            <div class="row" style={{ marginBottom: "6px" }}>
              <b>Simulated vehicles</b>
              <span class="grow" />
              <button class="danger" onClick={() => act("Stop all", () => rpc("sim.stop_all")).then(() => setView(null))}>
                Stop all
              </button>
            </div>
            <table>
              <thead>
                <tr>
                  <th>System id</th>
                  <th>Vehicle</th>
                  <th>State</th>
                  <th></th>
                </tr>
              </thead>
              <tbody>
                {st.vehicles.map((v) => (
                  <tr>
                    <td>{v.sysid}</td>
                    <td>
                      {v.model === "indoor" ? `Indoor 18650${v.gps ? "" : " (optical flow)"}` : "Quadcopter"} · {v.speedup}×
                    </td>
                    <td title={v.exited ?? ""}>{v.running ? `running ${fmtUptime(v.uptime_s)}` : <span class="err">stopped (see log)</span>}</td>
                    <td class="row">
                      <button onClick={() => (selected.value = v.sysid)}>Select</button>
                      {v.view_url && <button onClick={() => setView(v.view_url)}>3D view</button>}
                      <button onClick={() => rpc("sim.log", { instance: v.instance, lines: 30 }).then((r) => setLog({ instance: v.instance, ...r }))}>Log</button>
                      <button class="danger" onClick={() => act("Stop", () => rpc("sim.stop", { instance: v.instance })).then(() => setView(null))}>
                        Stop
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}

        {log && (
          <div class="panel">
            <div class="row">
              <b>Vehicle {log.instance + 1} output</b>
              <span class="grow" />
              <button onClick={() => setLog(null)}>Close</button>
            </div>
            <pre style={{ whiteSpace: "pre-wrap", fontSize: "11px", maxHeight: "260px", overflow: "auto" }}>{log.ardupilot || "(no output)"}</pre>
            <pre style={{ whiteSpace: "pre-wrap", fontSize: "11px", maxHeight: "120px", overflow: "auto" }}>{log.physics || "(no output)"}</pre>
          </div>
        )}
      </div>
      <div class="content" style={{ display: "flex", flexDirection: "column" }}>
        {view ? (
          <>
            <div class="row" style={{ marginBottom: "6px" }}>
              <b>3D view</b>
              <span class="muted">ground truth from the physics</span>
              <span class="grow" />
              <a href={view} target="_blank" rel="noreferrer">
                Open in a new window
              </a>
            </div>
            <iframe src={view} style={{ flex: 1, border: "1px solid var(--line)", borderRadius: "8px", minHeight: "400px", background: "#000" }} />
          </>
        ) : (
          <div class="muted">
            <h3>How to fly a simulated vehicle</h3>
            <ol>
              <li>Start a vehicle on the left. It appears in the vehicle list after a few seconds.</li>
              <li>Wait for GPS lock (messages on the Fly page, about 30 s).</li>
              <li>
                On <b>Fly</b>: mode GUIDED, <b>Arm</b>, <b>Takeoff</b>. Or plan a mission on <b>Plan</b> and fly it in AUTO.
              </li>
            </ol>
            <p>Start several vehicles for swarm and multi-vehicle work; each gets its own system id.</p>
          </div>
        )}
      </div>
    </div>
  );
}

function fmtUptime(s: number) {
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min`;
}

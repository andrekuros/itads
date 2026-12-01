import { useEffect, useRef, useState } from "preact/hooks";
import { act, connected, links, paramProgress, plugins, rpc, selected, serialPorts, telemetry, toasts, vehicles, voice } from "./api";
import { vehicleColor } from "./components/MapView";
import { pages, type PageDef } from "./sdk/registry";
import { loadExternalUi, sdk } from "./sdk";
import "./plugins";
import { fmtBytes } from "./util";

/** Renders a page: a Preact component, or a framework-free `mount(el)` from an external plugin. */
function PageHost({ p }: { p: PageDef }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!p.mount || !ref.current) return;
    const el = ref.current;
    el.innerHTML = "";
    let cleanup: void | (() => void);
    try {
      cleanup = p.mount(el, sdk);
    } catch (e: any) {
      el.textContent = `Plugin page failed: ${e.message}`;
    }
    return () => {
      if (typeof cleanup === "function") cleanup();
    };
  }, [p]);
  if (p.component) {
    const C = p.component;
    return <C />;
  }
  return <div ref={ref} class="page" style={{ overflow: "auto", display: "block" }} />;
}

export function App() {
  const [page, setPage] = useState<string>(location.hash.slice(1) || "fly");
  const [linksOpen, setLinksOpen] = useState(false);
  useEffect(() => {
    location.hash = page;
  }, [page]);
  useEffect(() => loadExternalUi(plugins.value), [plugins.value]);
  const list = pages.value;
  const cur = list.find((p) => p.id === page) ?? list[0];
  const vs = Object.values(vehicles.value);
  const anyUp = links.value.some((l) => l.connected);

  return (
    <div class="app">
      <div class="topbar">
        <div class="brand" title="ITA Drone Suite">
          <svg viewBox="0 0 32 32">
            <path d="M16 3 L19 13 L29 16 L19 19 L16 29 L13 19 L3 16 L13 13 Z" fill="#38bdf8" />
            <circle cx="16" cy="16" r="3" fill="#0d1117" />
          </svg>
          ITA-DS
        </div>
        <div class="tabs">
          {list.map((p) => (
            <button class={p.id === cur?.id ? "active" : ""} onClick={() => setPage(p.id)}>
              {p.title}
            </button>
          ))}
        </div>
        <span class="grow" />
        {vs.map((v) => {
          const t = telemetry.value[v.sysid] ?? {};
          const prog = paramProgress.value[v.sysid];
          return (
            <div class={`vchip ${selected.value === v.sysid ? "sel" : ""}`} onClick={() => (selected.value = v.sysid)} title={`${v.autopilot} ${v.family} ${v.firmware ?? ""}`}>
              <span class={`dot ${!v.online ? "off" : t.armed ? "armed" : "on"}`} />
              <span style={{ color: vehicleColor(v.sysid), fontWeight: 700 }}>{v.sysid}</span>
              <span>{v.mode || "…"}</span>
              <span class="muted">{t.voltage != null ? `${t.voltage.toFixed(1)}V` : ""}</span>
              {prog && prog.received < prog.total && <span class="muted">params {Math.round((prog.received / prog.total) * 100)}%</span>}
            </div>
          );
        })}
        <button title="Voice announcements" class={voice.value ? "active" : ""} onClick={() => {
          voice.value = !voice.value;
          localStorage.setItem("itads.voice", voice.value ? "on" : "off");
        }}>
          {voice.value ? "🔊" : "🔇"}
        </button>
        <button onClick={() => setLinksOpen(true)}>
          <span class={`dot ${!connected.value ? "off" : anyUp ? "on" : ""}`} /> Links
        </button>
      </div>
      <div class="main">
        {!connected.value && (
          <div class="overlay panel" style={{ top: "10px", left: "50%", transform: "translateX(-50%)", zIndex: 1500 }}>
            <span class="err">Connection to the ground-station core lost — reconnecting…</span>
          </div>
        )}
        {cur && <PageHost p={cur} />}
      </div>
      {linksOpen && <LinksDialog onClose={() => setLinksOpen(false)} />}
      <div class="toasts">
        {toasts.value.map((t) => (
          <div class={`toast ${t.kind}`}>{t.text}</div>
        ))}
      </div>
    </div>
  );
}

function LinksDialog({ onClose }: { onClose: () => void }) {
  const [kind, setKind] = useState("serial");
  const [addr, setAddr] = useState("");
  const [baud, setBaud] = useState(115200);
  const [forward, setForward] = useState(false);
  useEffect(() => {
    rpc<string[]>("host.serial_ports").then((p) => (serialPorts.value = p)).catch(() => {});
  }, []);
  const placeholder = { serial: "/dev/ttyACM0 or COM3", udp: "0.0.0.0:14551", udpout: "192.168.4.1:14550", tcp: "127.0.0.1:5760" }[kind];
  const spec = kind === "serial" ? `serial:${addr}:${baud}` : `${kind}:${addr}`;
  return (
    <div class="modal-bg" onClick={onClose}>
      <div class="modal" onClick={(e) => e.stopPropagation()}>
        <div class="row">
          <h3 class="grow">MAVLink links</h3>
          <button onClick={onClose}>Close</button>
        </div>
        <table>
          <thead>
            <tr>
              <th />
              <th>Link</th>
              <th>Rx msgs</th>
              <th>Rx rate</th>
              <th>Tx</th>
              <th>Errors</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {links.value.map((l) => (
              <tr>
                <td>
                  <span class={`dot ${l.connected ? "on" : "off"}`} />
                </td>
                <td>
                  {l.label} {l.forward && <span class="pill">forward</span>}
                </td>
                <td>{l.rx_msgs}</td>
                <td>{fmtBytes(l.rx_rate)}/s</td>
                <td>{fmtBytes(l.tx_bytes)}</td>
                <td>{l.rx_errors}</td>
                <td>
                  <button class="small" onClick={() => act("Remove", () => rpc("host.link_remove", { link: l.id }))}>Remove</button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        <h4>Add link</h4>
        <div class="row">
          <select value={kind} onChange={(e) => setKind((e.target as HTMLSelectElement).value)}>
            <option value="serial">Serial / USB</option>
            <option value="udp">UDP listen</option>
            <option value="udpout">UDP to host</option>
            <option value="tcp">TCP client</option>
          </select>
          {kind === "serial" && serialPorts.value.length > 0 ? (
            <select value={addr} onChange={(e) => setAddr((e.target as HTMLSelectElement).value)}>
              <option value="">port…</option>
              {serialPorts.value.map((p) => (
                <option>{p}</option>
              ))}
            </select>
          ) : (
            <input placeholder={placeholder} value={addr} onInput={(e) => setAddr((e.target as HTMLInputElement).value)} />
          )}
          {kind === "serial" && (
            <select value={baud} onChange={(e) => setBaud(+(e.target as HTMLSelectElement).value)}>
              {[57600, 115200, 230400, 460800, 921600, 1500000].map((b) => (
                <option value={b}>{b}</option>
              ))}
            </select>
          )}
          <label class="row" style={{ gap: "4px" }} title="Mirror all traffic to this link (another GCS, a script, a mocap bridge)">
            <input type="checkbox" checked={forward} onChange={(e) => setForward((e.target as HTMLInputElement).checked)} /> forward
          </label>
          <button class="primary" disabled={!addr} onClick={() => act("Add link", () => rpc("host.link_add", { spec, forward }), `Added ${spec}`)}>
            Connect
          </button>
        </div>
        <p class="muted" style={{ fontSize: "12px" }}>
          Vehicles appear automatically on any link once their heartbeat arrives. Several vehicles can share one UDP port (each simulator/radio is tracked separately).
        </p>
      </div>
    </div>
  );
}

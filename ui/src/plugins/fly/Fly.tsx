import L from "leaflet";
import { useEffect, useState } from "preact/hooks";
import { act, current, currentTelem, selected, texts, vrpc, toast, type Telem } from "../../api";
import { Hud } from "../../components/Hud";
import { MapView, useVehicleLayer, useMissionLayer, useFenceRallyLayer } from "../../components/MapView";
import { LocalView, type LocalTarget } from "../../components/LocalView";
import { plan, readPlan, OFFLINE } from "../../store";
import { distance, fmt, fmtDuration, SEVERITY, COMMANDS } from "../../util";
import { joystickOn, joystickInfo, setJoystick } from "../../joystick";
import { VideoPanel, videoOpen } from "../../components/Video";
import { flyTabs } from "../../sdk/registry";
import { sdk } from "../../sdk";
import { useRef } from "preact/hooks";

const QUICK: Record<string, string[]> = {
  "ardupilot:copter": ["STABILIZE", "ALT_HOLD", "LOITER", "GUIDED", "AUTO", "RTL", "LAND", "POSHOLD", "BRAKE"],
  "ardupilot:plane": ["MANUAL", "FBWA", "CRUISE", "LOITER", "GUIDED", "AUTO", "RTL", "QHOVER", "QLAND"],
  "ardupilot:rover": ["MANUAL", "HOLD", "LOITER", "GUIDED", "AUTO", "RTL", "SMART_RTL", "ACRO", "STEERING"],
  "ardupilot:sub": ["MANUAL", "STABILIZE", "ALT_HOLD", "POSHOLD", "GUIDED", "AUTO", "SURFACE", "ACRO", "CIRCLE"],
  px4: ["MANUAL", "STABILIZED", "ALTITUDE", "POSITION", "HOLD", "MISSION", "RETURN", "LAND", "OFFBOARD"],
};

export function Fly() {
  const [map, setMap] = useState<L.Map | null>(null);
  const [view, setView] = useState<"map" | "local">((localStorage.getItem("itads.flyview") as any) ?? "map");
  const [follow, setFollow] = useState(false);
  const [menu, setMenu] = useState<{ x: number; y: number; lat: number; lon: number } | null>(null);
  const [localTarget, setLocalTarget] = useState<LocalTarget | null>(null);
  const [tab, setTab] = useState<string>("actions");
  const [videoBig, setVideoBig] = useState(false);
  const t = currentTelem.value;
  const v = current.value;
  const sysid = selected.value;
  // Offline, show the draft from the Plan page.
  const p = plan(v ? sysid : OFFLINE);

  useVehicleLayer(map, { follow });
  useMissionLayer(
    map,
    { items: p.mission, current: t.wp_seq, color: "#fbbf24" },
    // Live home first; a mission's stored home can be a 0,0 placeholder.
    t.home ? [t.home.lat, t.home.lon] : p.home && (p.home.lat || p.home.lon) ? [p.home.lat, p.home.lon] : null,
  );
  useFenceRallyLayer(map, p.fence, p.rally);

  // Mission Planner behaviour: fetch the vehicle's mission once on connect.
  useEffect(() => {
    if (sysid != null && v?.online && !plan(sysid).loaded.mission) {
      // One transfer at a time per vehicle (the protocol is stateful).
      (async () => {
        for (const k of ["mission", "fence", "rally"] as const) await readPlan(sysid, k).catch(() => {});
      })();
    }
  }, [sysid, v?.online]);

  useEffect(() => localStorage.setItem("itads.flyview", view), [view]);

  return (
    <div class="page fly">
      <div class="side">
        {v ? (
          <>
            <Hud t={t} />
            <Tiles t={t} />
          </>
        ) : (
          <NoVehicle compact />
        )}
        <div class="row" style={{ gap: "2px" }}>
          {(v ? (["actions", "messages", "status"] as const) : []).map((k) => (
            <button class={`small ${tab === k ? "active" : ""}`} onClick={() => setTab(k)}>
              {k[0].toUpperCase() + k.slice(1)}
            </button>
          ))}
          {flyTabs.value.map((ft) => (
            <button class={`small ${tab === ft.id ? "active" : ""}`} onClick={() => setTab(ft.id)} title={`from plugin ${ft.plugin ?? ""}`}>
              {ft.title}
            </button>
          ))}
        </div>
        {v && tab === "actions" && <Actions t={t} />}
        {v && tab === "messages" && <Messages />}
        {v && tab === "status" && <Status t={t} />}
        {flyTabs.value.filter((ft) => ft.id === tab).map((ft) => (ft.component ? <ft.component /> : <MountTab mount={ft.mount!} key={ft.id} />))}
      </div>
      <div class="mapwrap" onClick={() => setMenu(null)}>
        {view === "map" ? (
          <MapView
            onReady={setMap}
            onContext={(e) => {
              if (!v) return;
              const r = (e.originalEvent.target as HTMLElement).closest(".mapwrap")!.getBoundingClientRect();
              setMenu({ x: e.originalEvent.clientX - r.left, y: e.originalEvent.clientY - r.top, lat: e.latlng.lat, lon: e.latlng.lng });
            }}
          />
        ) : (
          <LocalView
            target={localTarget}
            onTarget={async (tg) => {
              if (!v) return toast("Connect a vehicle to send targets");
              setLocalTarget(tg);
              const alt = Math.max(0.3, -(t.z ?? -1.0));
              await act("Local target", () => vrpc("flight.goto_local", { x: tg.x, y: tg.y, z: -alt }));
              toast(`Target N ${tg.x} m, E ${tg.y} m at ${alt.toFixed(1)} m (vehicle must be in GUIDED / OFFBOARD)`);
            }}
          />
        )}
        <div class="overlay row" style={{ top: "10px", left: view === "map" ? "54px" : "10px" }}>
          <button class={view === "map" ? "active" : ""} onClick={() => setView("map")}>Map</button>
          <button class={view === "local" ? "active" : ""} onClick={() => setView("local")}>Local NED</button>
          <button
            class={videoOpen.value ? "active" : ""}
            onClick={() => {
              videoOpen.value = !videoOpen.value;
              localStorage.setItem("itads.videoOpen", videoOpen.value ? "1" : "0");
            }}
          >
            📷 Video
          </button>
          {view === "map" && (
            <label class="row panel" style={{ padding: "4px 8px", gap: "4px" }}>
              <input type="checkbox" checked={follow} onChange={(e) => setFollow((e.target as HTMLInputElement).checked)} /> Follow
            </label>
          )}
        </div>
        {menu && <FlyHere menu={menu} onClose={() => setMenu(null)} t={t} />}
        {videoOpen.value && <VideoPanel big={videoBig} onToggleBig={() => setVideoBig(!videoBig)} />}
      </div>
    </div>
  );
}

export function NoVehicle({ compact = false }: { compact?: boolean }) {
  return (
    <div class={compact ? "panel muted" : "empty"} style={compact ? { padding: "12px", lineHeight: 1.5 } : undefined}>
      <svg width={compact ? 32 : 64} height={compact ? 32 : 64} viewBox="0 0 32 32">
        <path d="M2 14c6-6 10-6 14 2 4-8 8-8 14-2-6-2-10 0-14 6-4-6-8-8-14-6z" fill="#38bdf8" />
      </svg>
      <div style={{ fontSize: "16px", color: "var(--text)" }}>No vehicle connected</div>
      <div>
        Waiting for a MAVLink heartbeat. Use <b>Links</b> (top right) to add a serial port, UDP or TCP link.
        <br />
        SITL: <span class="mono">sim_vehicle.py</span> sends to UDP 14550 by default; or add <span class="mono">tcp:127.0.0.1:5760</span>.
      </div>
      <div>
        Meanwhile you can plan missions offline (<b>Plan</b>), review logs and tlogs (<b>Logs</b>, <b>Review</b>), flash firmware (<b>Setup</b>) and use plugins and the API.
      </div>
    </div>
  );
}

function FlyHere({ menu, onClose, t }: { menu: { x: number; y: number; lat: number; lon: number }; onClose: () => void; t: Telem }) {
  const [alt, setAlt] = useState(Math.max(5, Math.round(t.alt_rel ?? 10)));
  const d = t.lat != null ? distance(t.lat, t.lon, menu.lat, menu.lon) : NaN;
  return (
    <div class="ctxmenu" style={{ left: `${menu.x}px`, top: `${menu.y}px` }} onClick={(e) => e.stopPropagation()}>
      <div class="muted mono" style={{ fontSize: "11px" }}>
        {menu.lat.toFixed(7)}, {menu.lon.toFixed(7)} · {fmt(d, 0, "m")}
      </div>
      <label class="row">
        Alt (rel) <input type="number" value={alt} onInput={(e) => setAlt(+(e.target as HTMLInputElement).value)} /> m
      </label>
      <button
        class="primary"
        onClick={async () => {
          onClose();
          await act("Fly here", () => vrpc("flight.goto", { lat: menu.lat, lon: menu.lon, alt }), `Flying to point at ${alt} m`);
        }}
      >
        ✈ Fly here (guided)
      </button>
      <button
        onClick={() => {
          navigator.clipboard?.writeText(`${menu.lat.toFixed(7)}, ${menu.lon.toFixed(7)}`);
          onClose();
        }}
      >
        Copy coordinates
      </button>
    </div>
  );
}

function Tiles({ t }: { t: Telem }) {
  const homeDist = t.home && t.lat != null ? distance(t.lat, t.lon, t.home.lat, t.home.lon) : NaN;
  const items: [string, string][] = [
    ["Alt", fmt(t.alt_rel, 1)],
    ["Gnd spd", fmt(t.groundspeed, 1)],
    ["V spd", fmt(t.climb, 1)],
    ["Home", fmt(homeDist, 0)],
    ["Battery", t.voltage != null ? `${t.voltage.toFixed(1)}V` : "—"],
    ["Current", fmt(t.current, 1)],
    ["Used mAh", t.mah != null ? String(t.mah) : "—"],
    ["Throttle", t.throttle != null ? `${t.throttle}%` : "—"],
  ];
  return (
    <div class="tiles">
      {items.map(([k, v]) => (
        <div class="tile">
          <div class="v">{v}</div>
          <div class="k">{k}</div>
        </div>
      ))}
    </div>
  );
}

function Actions({ t }: { t: Telem }) {
  const v = current.value!;
  const [alt, setAlt] = useState(10);
  const [mode, setMode] = useState("");
  const [force, setForce] = useState(false);
  const [wp, setWp] = useState(1);
  const quick = v.autopilot === "px4" ? QUICK.px4 : QUICK[`ardupilot:${v.family}`] ?? QUICK["ardupilot:copter"];
  const items = plan(v.sysid).mission;

  async function takeoff() {
    await act("Takeoff", async () => {
      if (v.autopilot === "ardupilot" && v.family !== "plane") {
        if (t.mode !== "GUIDED") await vrpc("flight.set_mode", { mode: "GUIDED" });
        if (!t.armed) await vrpc("flight.arm", { arm: true, force });
        await vrpc("flight.takeoff", { alt });
      } else {
        // PX4 refuses to arm in manual modes (POSITION, ALTITUDE…) without RC/joystick;
        // HOLD works with or without RC, and NAV_TAKEOFF then switches to TAKEOFF.
        if (!t.armed && v.autopilot === "px4" && t.mode !== "HOLD") await vrpc("flight.set_mode", { mode: "HOLD" });
        if (!t.armed) await vrpc("flight.arm", { arm: true, force });
        await vrpc("flight.takeoff", { alt });
      }
    }, `Taking off to ${alt} m`);
  }

  return (
    <div class="col">
      <div class="actions">
        {t.armed ? (
          <button
            class="danger"
            onClick={() => {
              const air = (t.alt_rel ?? 0) > 1 && !confirm("Vehicle looks airborne. Disarm anyway? Motors will stop.");
              if (!air) act("Disarm", () => vrpc("flight.arm", { arm: false, force: (t.alt_rel ?? 0) > 1 }));
            }}
          >
            Disarm
          </button>
        ) : (
          <button class="good" onClick={() => act("Arm", () => vrpc("flight.arm", { arm: true, force }))}>Arm</button>
        )}
        <button onClick={() => act("RTL", () => vrpc("flight.action", { action: "rtl" }))}>Return</button>
        <button onClick={() => act("Land", () => vrpc("flight.action", { action: "land" }))}>Land</button>
        <button onClick={() => act("Hold", () => vrpc("flight.action", { action: "hold" }))}>Hold / Loiter</button>
        <button onClick={() => act("Mission", () => vrpc("flight.action", { action: "mission_start" }), "Mission started")}>Start mission</button>
        <button onClick={() => act("Guided", () => vrpc("flight.action", { action: "guided" }))}>Guided</button>
      </div>
      <div class="row">
        <button class="primary" onClick={takeoff}>Takeoff</button>
        <input type="number" value={alt} min={1} onInput={(e) => setAlt(+(e.target as HTMLInputElement).value)} /> m
        <label class="row" style={{ gap: "4px" }} title="Bypass pre-arm checks (MAV_CMD_COMPONENT_ARM_DISARM 21196)">
          <input type="checkbox" checked={force} onChange={(e) => setForce((e.target as HTMLInputElement).checked)} /> force arm
        </label>
      </div>
      <h4>Flight mode</h4>
      <div class="actions">
        {quick.map((m) => (
          <button class={`small ${t.mode === m ? "active" : ""}`} onClick={() => act(m, () => vrpc("flight.set_mode", { mode: m }))}>
            {m}
          </button>
        ))}
      </div>
      <div class="row">
        <select value={mode} onChange={(e) => setMode((e.target as HTMLSelectElement).value)} class="grow">
          <option value="">All modes…</option>
          {v.modes.map((m) => (
            <option>{m}</option>
          ))}
        </select>
        <button disabled={!mode} onClick={() => act(mode, () => vrpc("flight.set_mode", { mode }))}>Set mode</button>
      </div>
      <h4>Mission</h4>
      <div class="row">
        <span class="muted">Current {t.wp_seq != null ? t.wp_seq + 1 : "—"} / {items.length}</span>
        <select value={wp} onChange={(e) => setWp(+(e.target as HTMLSelectElement).value)} class="grow">
          {items.map((it, i) => (
            <option value={i + 1}>
              {i + 1}: {COMMANDS[it.command]?.name ?? it.command}
            </option>
          ))}
        </select>
        <button disabled={!items.length} onClick={() => act("Set WP", () => vrpc("mission.set_current", { seq: wp - 1 }), `Next waypoint: ${wp}`)}>
          Set WP
        </button>
      </div>
      <h4>Manual control</h4>
      <div class="row">
        <button class={joystickOn.value ? "active" : ""} onClick={() => setJoystick(!joystickOn.value)}>
          🎮 Joystick {joystickOn.value ? "ON" : "off"}
        </button>
        <span class="muted" style={{ fontSize: "11px" }}>{joystickOn.value ? joystickInfo.value : "Gamepad → MANUAL_CONTROL, mode 2"}</span>
      </div>
      <h4>Vehicle</h4>
      <div class="row">
        <button
          onClick={() => {
            if (t.armed) return toast("Disarm before rebooting", "err");
            if (confirm("Reboot the flight controller?")) act("Reboot", () => vrpc("flight.reboot"), "Rebooting…");
          }}
        >
          Reboot
        </button>
        <button onClick={() => act("Streams", () => vrpc("telemetry.request_streams"), "Telemetry streams requested")}>Request streams</button>
      </div>
      <div class="kv muted" style={{ fontSize: "12px" }}>
        <span>Firmware</span>
        <span>{v.firmware ?? "—"}</span>
        <span>Autopilot</span>
        <span>
          {v.autopilot} · {v.family} · sys {v.sysid}/{v.compid} · link {v.link}
        </span>
        <span>Flight time</span>
        <span>{t.time_boot != null ? `boot ${fmtDuration(t.time_boot)}` : "—"}</span>
      </div>
    </div>
  );
}

function Messages() {
  const sysid = selected.value;
  const list = texts.value.filter((m) => m.sysid === sysid).slice(-200);
  return (
    <div class="msgs" style={{ maxHeight: "none", flex: 1 }}>
      {list.length === 0 && <div class="muted">No messages yet.</div>}
      {list
        .slice()
        .reverse()
        .map((m) => (
          <div class={`sev${m.severity}`}>
            {new Date(m.time * 1000).toLocaleTimeString()} {SEVERITY[m.severity]?.padEnd(6)} {m.text}
          </div>
        ))}
    </div>
  );
}

function Status({ t }: { t: Telem }) {
  const keys = Object.keys(t).sort();
  return (
    <div class="statusgrid">
      {keys.map((k) => {
        const v = t[k];
        const s = typeof v === "number" ? (Number.isInteger(v) ? String(v) : v.toFixed(3)) : Array.isArray(v) ? v.map((x: any) => (typeof x === "number" ? +x.toFixed(2) : x)).join(" ") : typeof v === "object" ? JSON.stringify(v) : String(v);
        return (
          <div title={`${k}: ${s}`}>
            <span class="muted">{k}</span>
            <span class="mono" style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>{s}</span>
          </div>
        );
      })}
    </div>
  );
}

/** Hosts a framework-free tab from an external UI plugin. */
function MountTab({ mount }: { mount: (el: HTMLElement, sdk: any) => void | (() => void) }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const c = mount(ref.current!, sdk);
    return () => {
      if (typeof c === "function") c();
    };
  }, [mount]);
  return <div ref={ref} />;
}

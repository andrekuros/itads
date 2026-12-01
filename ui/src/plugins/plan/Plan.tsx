import L from "leaflet";
import { useEffect, useRef, useState } from "preact/hooks";
import { act, current, currentParams, currentTelem, onEvent, selected, toast } from "../../api";
import { MapView, useVehicleLayer, useMissionLayer, useFenceRallyLayer } from "../../components/MapView";
import { plan, readPlan, writePlan, setItems, updatePlan, type Kind, KIND_TYPE, OFFLINE, hasDraft, useDraftFor } from "../../store";
import {
  COMMANDS, FRAMES, distance, download, fmt, fmtDuration, fromWaypoints, hasPos, newItem, pickFile, toWaypoints, offset,
  type MissionItem,
} from "../../util";

export function Plan() {
  const v = current.value;
  // No vehicle: plan into an offline draft that is kept in the browser.
  const sysid = v ? v.sysid : OFFLINE;
  const [map, setMap] = useState<L.Map | null>(null);
  const [kind, setKind] = useState<Kind>("mission");
  const [sel, setSel] = useState<number | null>(null);
  const [addOnClick, setAddOnClick] = useState(true);
  const [defAlt, setDefAlt] = useState(+(localStorage.getItem("itads.defalt") ?? 20));
  const [drawing, setDrawing] = useState<null | { cmd: number; start: number }>(null);
  const [busy, setBusy] = useState("");
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const t = currentTelem.value;
  const p = plan(sysid);
  const items = p[kind];
  const home = t.home ?? (p.home && (p.home.lat || p.home.lon) ? p.home : null);

  // Latest state for the map click handler (registered once).
  const st = useRef({ kind, addOnClick, defAlt, drawing, sysid, items });
  st.current = { kind, addOnClick, defAlt, drawing, sysid, items };

  useVehicleLayer(map, { follow: false });
  useMissionLayer(
    map,
    {
      items: kind === "mission" ? p.mission : [],
      selectedIdx: kind === "mission" ? sel : null,
      current: t.wp_seq,
      editable: kind === "mission",
      onSelect: setSel,
      onMove: (i, lat, lon) => edit(i, { x: lat, y: lon }),
    },
    home ? [home.lat, home.lon] : null,
  );
  const fr = useMissionLayer(map, {
    items: kind === "mission" ? [] : items,
    selectedIdx: sel,
    editable: true,
    onSelect: setSel,
    onMove: (i, lat, lon) => edit(i, { x: lat, y: lon }),
    color: "transparent",
  });
  void fr;
  useFenceRallyLayer(map, p.fence, p.rally);

  useEffect(() => localStorage.setItem("itads.defalt", String(defAlt)), [defAlt]);
  useEffect(() => setSel(null), [kind, sysid]);
  useEffect(
    () =>
      onEvent((e) => {
        if (e.topic === "mission.progress" && e.sysid === selected.value) setProgress({ done: e.done, total: e.total });
      }),
    [],
  );

  useEffect(() => {
    if (!map) return;
    const onClick = (e: L.LeafletMouseEvent) => {
      const s = st.current;
      if (s.sysid == null || !s.addOnClick) return;
      const { lat, lng } = e.latlng;
      if (s.kind === "mission") {
        setItems(s.sysid, "mission", [...s.items, newItem(16, lat, lng, s.defAlt)]);
        setSel(s.items.length);
      } else if (s.kind === "rally") {
        setItems(s.sysid, "rally", [...s.items, { ...newItem(5100, lat, lng, s.defAlt) }]);
      } else if (s.kind === "fence" && s.drawing) {
        const d = s.drawing;
        const list = [...s.items, { ...newItem(d.cmd, lat, lng, 0), frame: 0 }];
        const n = list.length - d.start;
        for (let i = d.start; i < list.length; i++) list[i] = { ...list[i], p1: Math.max(n, 3) };
        setItems(s.sysid, "fence", list);
      } else if (s.kind === "fence") {
        toast("Choose a fence shape first (inclusion/exclusion polygon or circle)");
      }
    };
    map.on("click", onClick);
    return () => {
      map.off("click", onClick);
    };
  }, [map]);

  function edit(i: number, patch: Partial<MissionItem>) {
    const list = plan(sysid)[kind];
    setItems(sysid!, kind, list.map((it, k) => (k === i ? { ...it, ...patch } : it)));
  }
  function remove(i: number) {
    setItems(sysid!, kind, items.filter((_, k) => k !== i));
    setSel(null);
  }
  function move(i: number, d: number) {
    const j = i + d;
    if (j < 0 || j >= items.length) return;
    const list = items.slice();
    [list[i], list[j]] = [list[j], list[i]];
    setItems(sysid!, kind, list);
    setSel(j);
  }

  async function read() {
    setBusy("Reading…");
    setProgress(null);
    await act("Read", () => readPlan(sysid!, kind).then((n) => toast(`Read ${n} ${kind} items`, "ok")));
    setBusy("");
  }
  async function write() {
    setBusy("Writing…");
    setProgress(null);
    await act("Write", () => writePlan(sysid!, kind).then((n) => toast(`Wrote ${n} ${kind} items`, "ok")));
    setBusy("");
  }

  // Path length & time estimate.
  let dist = 0;
  let prev: [number, number] | null = home ? [home.lat, home.lon] : null;
  for (const it of p.mission) {
    if (!hasPos(it) || (it.x === 0 && it.y === 0)) continue;
    if (prev) dist += distance(prev[0], prev[1], it.x, it.y);
    prev = [it.x, it.y];
  }
  const prm = currentParams.value;
  const speed = prm.WP_SPD?.v ?? (prm.WPNAV_SPEED ? prm.WPNAV_SPEED.v / 100 : undefined) ?? prm.MPC_XY_CRUISE?.v ?? prm.AIRSPEED_CRUISE?.v ?? 5;

  return (
    <div class="page plan">
      <div class="mapwrap">
        <MapView onReady={setMap} />
        <div class="overlay panel row" style={{ bottom: "24px", left: "10px", padding: "6px 10px" }}>
          <span>
            {p.mission.length} items · {fmt(dist / 1000, 2, "km")} · ~{fmtDuration(dist / Math.max(0.5, speed))} at {fmt(speed, 1, "m/s")}
          </span>
        </div>
      </div>
      <div class="planside">
        <div class="toolbar">
          <div class="row">
            {(["mission", "fence", "rally"] as Kind[]).map((k) => (
              <button class={kind === k ? "active" : ""} onClick={() => setKind(k)}>
                {k[0].toUpperCase() + k.slice(1)} {p.dirty[k] ? "•" : ""}
              </button>
            ))}
            <span class="grow" />
            {busy && <span class="muted">{busy} {progress ? `${progress.done}/${progress.total}` : ""}</span>}
          </div>
          <div class="row">
            <button onClick={read} disabled={!!busy || !v} title={v ? "" : "Connect a vehicle to read its plan"}>⬇ Read</button>
            <button class="primary" onClick={write} disabled={!!busy || !v} title={v ? "" : "Connect a vehicle to write the plan"}>⬆ Write</button>
            <button
              onClick={() => {
                if (confirm(`Clear the ${kind} list here (Write to apply on the vehicle)?`)) setItems(sysid, kind, []);
              }}
            >
              Clear
            </button>
            <span class="grow" />
            {kind === "mission" && (
              <>
                <button
                  onClick={async () => {
                    const txt = await pickFile(".waypoints,.txt,.mission");
                    if (!txt) return;
                    const r = fromWaypoints(txt);
                    setItems(sysid, "mission", r.items);
                    if (r.home) updatePlan(sysid, () => ({ home: r.home }));
                    toast(`Loaded ${r.items.length} items`, "ok");
                  }}
                >
                  Load
                </button>
                <button onClick={() => download(v ? `mission_sys${sysid}.waypoints` : "mission.waypoints", toWaypoints(home, p.mission))}>Save</button>
              </>
            )}
          </div>
          {!v && (
            <div class="panel muted" style={{ padding: "6px 8px" }}>
              Offline planning: no vehicle connected. This draft is kept in this browser; Load/Save files work as usual. Connect a vehicle to Read or Write.
            </div>
          )}
          {v && hasDraft() && (
            <div class="panel row" style={{ padding: "6px 8px" }}>
              <span class="grow muted">You have an offline draft.</span>
              <button
                class="small"
                onClick={() => {
                  if (!p.mission.length || confirm("Replace this vehicle's plan here with the offline draft? (Write to send it)")) {
                    useDraftFor(sysid);
                    toast("Offline draft copied. Review it, then Write", "ok");
                  }
                }}
              >
                Use offline draft
              </button>
            </div>
          )}
          <div class="row">
            <label class="row" style={{ gap: "4px" }}>
              <input type="checkbox" checked={addOnClick} onChange={(e) => setAddOnClick((e.target as HTMLInputElement).checked)} /> Add on map click
            </label>
            <label class="row" style={{ gap: "4px" }}>
              Default alt <input type="number" value={defAlt} onInput={(e) => setDefAlt(+(e.target as HTMLInputElement).value)} /> m
            </label>
          </div>
          {kind === "mission" && (
            <div class="row">
              <button class="small" onClick={() => setItems(sysid, "mission", [newItem(22, 0, 0, defAlt), ...p.mission])}>+ Takeoff</button>
              <button class="small" onClick={() => setItems(sysid, "mission", [...p.mission, newItem(20)])}>+ RTL</button>
              <button
                class="small"
                onClick={() => setItems(sysid, "mission", [...p.mission, t.lat != null ? newItem(21, t.lat, t.lon, 0) : newItem(21)])}
              >
                + Land
              </button>
              <button class="small" onClick={() => setItems(sysid, "mission", [...p.mission, { ...newItem(178), p2: speed }])}>+ Speed</button>
              <SurveyButton home={home} defAlt={defAlt} onAdd={(list) => setItems(sysid, "mission", [...p.mission, ...list])} map={map} />
            </div>
          )}
          {kind === "fence" && (
            <div class="row">
              {drawing ? (
                <button class="good" onClick={() => setDrawing(null)}>
                  ✓ Finish polygon ({items.length - drawing.start} pts)
                </button>
              ) : (
                <>
                  <button class="small" onClick={() => setDrawing({ cmd: 5001, start: items.length })}>+ Inclusion polygon</button>
                  <button class="small" onClick={() => setDrawing({ cmd: 5002, start: items.length })}>+ Exclusion polygon</button>
                  <button
                    class="small"
                    onClick={() => {
                      const c = map?.getCenter();
                      if (c) setItems(sysid, "fence", [...items, { ...newItem(5003, c.lat, c.lng, 0), frame: 0, p1: 100 }]);
                    }}
                  >
                    + Inclusion circle
                  </button>
                </>
              )}
              <span class="muted" style={{ fontSize: "11px" }}>{drawing ? "Click the map to add vertices" : "Fence types 5001–5004 (ArduPilot ≥4.0, PX4)"}</span>
            </div>
          )}
        </div>
        <div class="tablewrap">
          <table>
            <thead>
              <tr>
                <th>#</th>
                <th>Command</th>
                <th>Alt</th>
                <th>Dist</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {items.map((it, i) => {
                let d = NaN;
                if (kind === "mission" && hasPos(it)) {
                  const pr = [...items.slice(0, i)].reverse().find((x) => hasPos(x) && (x.x || x.y));
                  const from = pr ? [pr.x, pr.y] : home ? [home.lat, home.lon] : null;
                  if (from && (it.x || it.y)) d = distance(from[0], from[1], it.x, it.y);
                }
                return (
                  <tr class={sel === i ? "sel" : ""} onClick={() => setSel(i)}>
                    <td>{i + 1}</td>
                    <td>{COMMANDS[it.command]?.name ?? `CMD ${it.command}`}{it.command === 5001 || it.command === 5002 ? ` (${it.p1})` : ""}</td>
                    <td>{hasPos(it) || COMMANDS[it.command]?.alt ? `${it.z} m` : ""}</td>
                    <td>{fmt(d, 0)}</td>
                    <td style={{ textAlign: "right" }}>
                      <button class="small" onClick={(e) => (e.stopPropagation(), move(i, -1))}>↑</button>{" "}
                      <button class="small" onClick={(e) => (e.stopPropagation(), move(i, 1))}>↓</button>{" "}
                      <button class="small" onClick={(e) => (e.stopPropagation(), remove(i))}>✕</button>
                    </td>
                  </tr>
                );
              })}
              {items.length === 0 && (
                <tr>
                  <td colSpan={5} class="muted" style={{ padding: "16px" }}>
                    Empty. {kind === "fence" ? "Pick a fence shape, then click the map." : "Click the map to add points, or Read from the vehicle."}
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
        {sel != null && items[sel] && <ItemEditor it={items[sel]} idx={sel} kind={kind} onChange={(patch) => edit(sel, patch)} />}
      </div>
    </div>
  );
}

function ItemEditor({ it, idx, kind, onChange }: { it: MissionItem; idx: number; kind: Kind; onChange: (p: Partial<MissionItem>) => void }) {
  const def = COMMANDS[it.command];
  const num = (k: keyof MissionItem, label: string, step = "any") => (
    <label class="col" style={{ gap: "2px" }}>
      <span class="muted" style={{ fontSize: "11px" }}>{label}</span>
      <input type="number" step={step} value={it[k] as number} style={k === "x" || k === "y" ? { width: "125px" } : undefined} onChange={(e) => onChange({ [k]: +(e.target as HTMLInputElement).value })} />
    </label>
  );
  return (
    <div class="toolbar" style={{ borderTop: "1px solid var(--line)" }}>
      <div class="row">
        <b>Item {idx + 1}</b>
        {kind === "mission" ? (
          <select value={it.command} onChange={(e) => onChange({ command: +(e.target as HTMLSelectElement).value })}>
            {Object.entries(COMMANDS).map(([c, d]) => (
              <option value={c}>{d.name}</option>
            ))}
            {!def && <option value={it.command}>CMD {it.command}</option>}
          </select>
        ) : (
          <span class="mono">CMD {it.command}</span>
        )}
        <select value={it.frame} onChange={(e) => onChange({ frame: +(e.target as HTMLSelectElement).value })}>
          {Object.entries(FRAMES).map(([f, n]) => (
            <option value={f}>{n}</option>
          ))}
          {!FRAMES[it.frame] && <option value={it.frame}>frame {it.frame}</option>}
        </select>
      </div>
      <div class="row" style={{ alignItems: "flex-end" }}>
        {(def?.p ?? ["p1", "p2", "p3", "p4"]).map((lab, i) =>
          lab || !def ? num((["p1", "p2", "p3", "p4"] as const)[i], lab || `p${i + 1}`) : null,
        )}
        {num("x", "Latitude")}
        {num("y", "Longitude")}
        {num("z", "Altitude m")}
      </div>
    </div>
  );
}

/** Simple lawnmower survey over the current map view (MP's "Survey (Grid)", minimal). */
function SurveyButton({ map, defAlt, onAdd }: { map: L.Map | null; defAlt: number; home: any; onAdd: (l: MissionItem[]) => void }) {
  const [open, setOpen] = useState(false);
  const [spacing, setSpacing] = useState(20);
  const [angle, setAngle] = useState(0);
  const [margin, setMargin] = useState(25);
  if (!open) return <button class="small" onClick={() => setOpen(true)}>+ Survey grid…</button>;
  function gen() {
    if (!map) return;
    const b = map.getBounds();
    const c = b.getCenter();
    const w = (distance(c.lat, b.getWest(), c.lat, b.getEast()) * (100 - margin * 2)) / 100;
    const h = (distance(b.getSouth(), c.lng, b.getNorth(), c.lng) * (100 - margin * 2)) / 100;
    const a = (angle * Math.PI) / 180;
    const list: MissionItem[] = [];
    const n = Math.max(1, Math.floor(w / spacing));
    for (let i = 0; i <= n; i++) {
      const across = -w / 2 + i * spacing;
      const ends = i % 2 ? [h / 2, -h / 2] : [-h / 2, h / 2];
      for (const along of ends) {
        const north = along * Math.cos(a) - across * Math.sin(a);
        const east = along * Math.sin(a) + across * Math.cos(a);
        const [lat, lon] = offset(c.lat, c.lng, north, east);
        list.push(newItem(16, lat, lon, defAlt));
      }
    }
    onAdd(list);
    toast(`Added ${list.length} survey waypoints covering the visible map area`, "ok");
    setOpen(false);
  }
  return (
    <div class="panel col" style={{ width: "100%" }}>
      <div class="row">
        <label>Line spacing <input type="number" value={spacing} onInput={(e) => setSpacing(+(e.target as HTMLInputElement).value)} /> m</label>
        <label>Angle <input type="number" value={angle} onInput={(e) => setAngle(+(e.target as HTMLInputElement).value)} />°</label>
        <label>Margin <input type="number" value={margin} onInput={(e) => setMargin(+(e.target as HTMLInputElement).value)} />%</label>
      </div>
      <div class="row">
        <button class="primary small" onClick={gen}>Generate over visible area</button>
        <button class="small" onClick={() => setOpen(false)}>Cancel</button>
      </div>
    </div>
  );
}

export { KIND_TYPE };

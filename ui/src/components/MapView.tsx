// Leaflet map with cached tiles (served by the core), vehicle and mission layers.
import L from "leaflet";
import "leaflet/dist/leaflet.css";
import { useEffect, useRef, useState } from "preact/hooks";
import { effect } from "@preact/signals";
import { telemetry, vehicles, selected, trails } from "../api";
import type { MissionItem } from "../util";
import { hasPos, COMMANDS } from "../util";

const PROVIDERS: Record<string, { name: string; max: number; attr: string }> = {
  satellite: { name: "Satellite", max: 19, attr: "Imagery © Esri" },
  osm: { name: "Streets", max: 19, attr: "© OpenStreetMap contributors" },
  topo: { name: "Topographic", max: 17, attr: "© OpenTopoMap (CC-BY-SA)" },
};

export function MapView({ onReady, onContext }: { onReady: (m: L.Map) => void; onContext?: (e: L.LeafletMouseEvent) => void }) {
  const div = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const map = L.map(div.current!, { zoomControl: true, attributionControl: true, maxZoom: 22 }).setView(
      JSON.parse(localStorage.getItem("itads.view") ?? "null")?.c ?? [-23.2105, -45.876],
      JSON.parse(localStorage.getItem("itads.view") ?? "null")?.z ?? 16,
    );
    const layers: Record<string, L.TileLayer> = {};
    for (const [k, p] of Object.entries(PROVIDERS)) {
      layers[p.name] = L.tileLayer(`/tiles/${k}/{z}/{x}/{y}.png`, { maxNativeZoom: p.max, maxZoom: 22, attribution: p.attr });
    }
    const chosen = localStorage.getItem("itads.basemap") ?? "Satellite";
    (layers[chosen] ?? layers.Satellite).addTo(map);
    L.control.layers(layers, {}, { position: "topright" }).addTo(map);
    L.control.scale({ imperial: false }).addTo(map);
    map.on("baselayerchange", (e: any) => localStorage.setItem("itads.basemap", e.name));
    map.on("moveend", () => {
      const c = map.getCenter();
      localStorage.setItem("itads.view", JSON.stringify({ c: [c.lat, c.lng], z: map.getZoom() }));
    });
    if (onContext) map.on("contextmenu", onContext);
    onReady(map);
    const ro = new ResizeObserver(() => map.invalidateSize());
    ro.observe(div.current!);
    return () => {
      ro.disconnect();
      map.remove();
    };
  }, []);
  return <div ref={div} class="map" />;
}

function arrowIcon(color: string, label: string) {
  return L.divIcon({
    className: "",
    iconSize: [36, 36],
    iconAnchor: [18, 18],
    html: `<div class="vrot" style="width:36px;height:36px;transition:transform .1s linear">
      <svg viewBox="0 0 36 36" width="36" height="36"><path d="M18 3 L29 31 L18 24 L7 31 Z" fill="${color}" stroke="#000" stroke-width="1.5"/></svg></div>
      <div style="position:absolute;left:30px;top:-4px;font:700 11px system-ui;color:#fff;text-shadow:0 0 3px #000">${label}</div>`,
  });
}

const COLORS = ["#facc15", "#f472b6", "#34d399", "#60a5fa", "#fb923c", "#a78bfa", "#f87171", "#2dd4bf"];
export const vehicleColor = (sysid: number) => COLORS[(sysid - 1) % COLORS.length];

/** Draws every vehicle (arrow, trail, home) and keeps them in sync with telemetry. */
export function useVehicleLayer(map: L.Map | null, opts: { follow: boolean }) {
  const followRef = useRef(opts.follow);
  followRef.current = opts.follow;
  useEffect(() => {
    if (!map) return;
    const group = L.layerGroup().addTo(map);
    const marks = new Map<number, { m: L.Marker; trail: L.Polyline; home: L.Marker }>();
    let centered = false;
    const dispose = effect(() => {
      const tel = telemetry.value;
      const vs = vehicles.value;
      const sel = selected.value;
      for (const [id, t] of Object.entries(tel)) {
        const sysid = Number(id);
        if (t.lat == null) continue;
        let e = marks.get(sysid);
        if (!e) {
          const m = L.marker([t.lat, t.lon], { icon: arrowIcon(vehicleColor(sysid), String(sysid)), zIndexOffset: 1000 }).addTo(group);
          m.on("click", () => (selected.value = sysid));
          const trail = L.polyline([], { color: vehicleColor(sysid), weight: 2, opacity: 0.7 }).addTo(group);
          const home = L.marker([0, 0], {
            icon: L.divIcon({ className: "homemarker", html: "H", iconSize: [18, 18] }),
          });
          e = { m, trail, home };
          marks.set(sysid, e);
        }
        e.m.setLatLng([t.lat, t.lon]);
        const el = e.m.getElement()?.querySelector(".vrot") as HTMLElement | null;
        if (el) el.style.transform = `rotate(${t.yaw ?? t.heading ?? 0}deg)`;
        e.m.setOpacity(vs[sysid]?.online === false ? 0.4 : 1);
        e.trail.setLatLngs(trails.get(sysid) ?? []);
        if (t.home) {
          e.home.setLatLng([t.home.lat, t.home.lon]);
          if (!group.hasLayer(e.home)) e.home.addTo(group);
        }
        if (sysid === sel && (followRef.current || !centered)) {
          if (!centered) map.setView([t.lat, t.lon], Math.max(map.getZoom(), 17));
          else map.panTo([t.lat, t.lon], { animate: false });
          centered = true;
        }
      }
    });
    return () => {
      dispose();
      group.remove();
    };
  }, [map]);
}

export interface MissionLayerOpts {
  items: MissionItem[];
  current?: number;
  selectedIdx?: number | null;
  editable?: boolean;
  onMove?: (i: number, lat: number, lon: number) => void;
  onSelect?: (i: number) => void;
  color?: string;
}

/** Mission overlay: numbered markers, path, loiter circles. Rebuilt when items change. */
export function useMissionLayer(map: L.Map | null, o: MissionLayerOpts, homePos?: [number, number] | null) {
  const [group] = useState(() => L.layerGroup());
  useEffect(() => {
    if (!map) return;
    group.addTo(map);
    return () => {
      group.remove();
    };
  }, [map]);
  useEffect(() => {
    if (!map) return;
    group.clearLayers();
    const path: L.LatLngExpression[] = homePos ? [homePos] : [];
    o.items.forEach((it, i) => {
      if (!hasPos(it) || (it.x === 0 && it.y === 0)) return;
      const ll: [number, number] = [it.x, it.y];
      if (it.command !== 201) path.push(ll);
      const cls = `wpmarker${i === o.current ? " cur" : ""}${i === o.selectedIdx ? " sel" : ""}`;
      const m = L.marker(ll, {
        draggable: !!o.editable,
        icon: L.divIcon({ className: cls, html: String(i + 1), iconSize: [22, 22] }),
        title: `${i + 1}: ${COMMANDS[it.command]?.name ?? it.command}  ${it.z} m`,
      }).addTo(group);
      m.on("click", () => o.onSelect?.(i));
      m.on("dragend", () => {
        const p = m.getLatLng();
        o.onMove?.(i, p.lat, p.lng);
      });
      if ([17, 18, 19, 31].includes(it.command)) {
        const r = Math.abs(it.p3 || it.p2 || 0) || 0;
        if (r > 0) L.circle(ll, { radius: r, color: o.color ?? "#38bdf8", weight: 1, fill: false }).addTo(group);
      }
    });
    L.polyline(path, { color: o.color ?? "#38bdf8", weight: 3, dashArray: o.editable ? undefined : "6 6" }).addTo(group);
  }, [map, o.items, o.current, o.selectedIdx, o.editable, homePos?.[0], homePos?.[1]]);
  return group;
}

/** Geofence (polygons/circles) and rally points. */
export function useFenceRallyLayer(map: L.Map | null, fence: MissionItem[], rally: MissionItem[]) {
  const [group] = useState(() => L.layerGroup());
  useEffect(() => {
    if (!map) return;
    group.addTo(map);
    return () => {
      group.remove();
    };
  }, [map]);
  useEffect(() => {
    group.clearLayers();
    // Polygon vertices come in runs: p1 = vertex count. 5001 inclusion, 5002 exclusion.
    let i = 0;
    while (i < fence.length) {
      const it = fence[i];
      if (it.command === 5001 || it.command === 5002) {
        const n = Math.max(3, Math.round(it.p1));
        const pts = fence.slice(i, i + n).map((p) => [p.x, p.y] as [number, number]);
        L.polygon(pts, { color: it.command === 5001 ? "#22c55e" : "#ef4444", weight: 2, fillOpacity: 0.06 }).addTo(group);
        i += n;
      } else if (it.command === 5003 || it.command === 5004) {
        L.circle([it.x, it.y], { radius: it.p1, color: it.command === 5003 ? "#22c55e" : "#ef4444", weight: 2, fillOpacity: 0.06 }).addTo(group);
        i++;
      } else i++;
    }
    rally.forEach((r, k) =>
      L.marker([r.x, r.y], { icon: L.divIcon({ className: "rallymarker", html: `R${k + 1}`, iconSize: [22, 18] }) }).addTo(group),
    );
  }, [fence, rally]);
}

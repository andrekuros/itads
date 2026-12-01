// Top-down local NED view for indoor / motion-capture / GPS-denied flight.
// North is up, metres from the EKF origin. Wheel zooms, drag pans,
// right-click sends a position target to the selected vehicle.
import { useEffect, useRef, useState } from "preact/hooks";
import { telemetry, selected, vehicles } from "../api";
import { vehicleColor } from "./MapView";

export interface LocalTarget {
  x: number;
  y: number;
}

export function LocalView({ onTarget, target }: { onTarget: (t: LocalTarget) => void; target: LocalTarget | null }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const view = useRef({ cx: 0, cy: 0, scale: 40 }); // px per metre, centre in metres (N,E)
  const trailsRef = useRef(new Map<number, [number, number][]>());
  const [, force] = useState(0);
  const drag = useRef<{ x: number; y: number; cx: number; cy: number } | null>(null);
  const centered = useRef(false);

  const tel = telemetry.value;
  const sel = selected.value;
  const vs = vehicles.value;

  for (const [id, t] of Object.entries(tel)) {
    if (t.x == null) continue;
    const tr = trailsRef.current.get(+id) ?? [];
    const last = tr[tr.length - 1];
    if (!last || Math.hypot(last[0] - t.x, last[1] - t.y) > 0.02) tr.push([t.x, t.y]);
    if (tr.length > 2000) tr.shift();
    trailsRef.current.set(+id, tr);
  }

  useEffect(() => {
    const c = ref.current!;
    const ro = new ResizeObserver(() => force((n) => n + 1));
    ro.observe(c);
    return () => ro.disconnect();
  }, []);

  // Centre on the selected vehicle the first time it has a local position.
  const st = sel != null ? tel[sel] : undefined;
  if (!centered.current && st?.x != null) {
    view.current.cx = st.x;
    view.current.cy = st.y;
    centered.current = true;
  }

  useEffect(() => {
    const c = ref.current!;
    const W = c.clientWidth,
      H = c.clientHeight;
    const dpr = window.devicePixelRatio || 1;
    if (c.width !== W * dpr || c.height !== H * dpr) {
      c.width = W * dpr;
      c.height = H * dpr;
    }
    const g = c.getContext("2d")!;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    const v = view.current;
    const toPx = (n: number, e: number): [number, number] => [W / 2 + (e - v.cy) * v.scale, H / 2 - (n - v.cx) * v.scale];

    g.fillStyle = "#0b1016";
    g.fillRect(0, 0, W, H);
    // Grid: 1 m minor, 5 m major (adapted to zoom)
    const step = v.scale > 25 ? 1 : v.scale > 6 ? 5 : 25;
    const nMin = v.cx - H / 2 / v.scale,
      nMax = v.cx + H / 2 / v.scale;
    const eMin = v.cy - W / 2 / v.scale,
      eMax = v.cy + W / 2 / v.scale;
    g.lineWidth = 1;
    g.font = "10px system-ui";
    g.fillStyle = "#5b6b7d";
    for (let n = Math.floor(nMin / step) * step; n <= nMax; n += step) {
      const [, y] = toPx(n, 0);
      g.strokeStyle = n === 0 ? "#3b82f6" : n % (step * 5) === 0 ? "#253240" : "#18212b";
      g.beginPath();
      g.moveTo(0, y);
      g.lineTo(W, y);
      g.stroke();
      if (n % (step * 5) === 0) g.fillText(`${n} N`, 4, y - 2);
    }
    for (let e = Math.floor(eMin / step) * step; e <= eMax; e += step) {
      const [x] = toPx(0, e);
      g.strokeStyle = e === 0 ? "#ef4444" : e % (step * 5) === 0 ? "#253240" : "#18212b";
      g.beginPath();
      g.moveTo(x, 0);
      g.lineTo(x, H);
      g.stroke();
      if (e % (step * 5) === 0) g.fillText(`${e} E`, x + 2, H - 4);
    }
    // Origin
    const [ox, oy] = toPx(0, 0);
    g.strokeStyle = "#e2e8f0";
    g.strokeRect(ox - 5, oy - 5, 10, 10);

    if (target) {
      const [tx, ty] = toPx(target.x, target.y);
      g.strokeStyle = "#e879f9";
      g.lineWidth = 2;
      g.beginPath();
      g.arc(tx, ty, 8, 0, Math.PI * 2);
      g.moveTo(tx - 12, ty);
      g.lineTo(tx + 12, ty);
      g.moveTo(tx, ty - 12);
      g.lineTo(tx, ty + 12);
      g.stroke();
    }

    for (const [id, t] of Object.entries(tel)) {
      if (t.x == null) continue;
      const col = vehicleColor(+id);
      const tr = trailsRef.current.get(+id) ?? [];
      g.strokeStyle = col + "aa";
      g.lineWidth = 1.5;
      g.beginPath();
      tr.forEach(([n, e], i) => {
        const [x, y] = toPx(n, e);
        i ? g.lineTo(x, y) : g.moveTo(x, y);
      });
      g.stroke();
      const [x, y] = toPx(t.x, t.y);
      g.save();
      g.translate(x, y);
      g.rotate(((t.yaw ?? 0) * Math.PI) / 180);
      g.fillStyle = col;
      g.globalAlpha = vs[+id]?.online === false ? 0.4 : 1;
      g.strokeStyle = +id === sel ? "#fff" : "#000";
      g.lineWidth = +id === sel ? 2 : 1;
      g.beginPath();
      g.moveTo(0, -14);
      g.lineTo(9, 10);
      g.lineTo(0, 5);
      g.lineTo(-9, 10);
      g.closePath();
      g.fill();
      g.stroke();
      g.restore();
      g.fillStyle = "#fff";
      g.font = "600 11px system-ui";
      g.fillText(`${id}  ${(-t.z).toFixed(2)} m`, x + 14, y - 8);
    }
    g.fillStyle = "#94a3b8";
    g.font = "11px system-ui";
    g.fillText(`Local NED (EKF origin) · ${step} m grid · wheel zoom · drag pan · right-click: position target`, 8, H - 22);
  });

  const toNE = (ev: MouseEvent): [number, number] => {
    const c = ref.current!;
    const r = c.getBoundingClientRect();
    const v = view.current;
    return [v.cx - (ev.clientY - r.top - r.height / 2) / v.scale, v.cy + (ev.clientX - r.left - r.width / 2) / v.scale];
  };

  return (
    <>
    <div class="overlay row" style={{ top: "10px", right: "10px" }}>
      <button
        onClick={() => {
          if (st?.x != null) {
            view.current.cx = st.x;
            view.current.cy = st.y;
          } else {
            view.current.cx = 0;
            view.current.cy = 0;
          }
          force((n) => n + 1);
        }}
      >
        ⌖ Centre on vehicle
      </button>
      <button onClick={() => { view.current.cx = 0; view.current.cy = 0; force((n) => n + 1); }}>Origin</button>
      <button onClick={() => { trailsRef.current.clear(); force((n) => n + 1); }}>Clear trails</button>
    </div>
    <canvas
      ref={ref}
      style={{ position: "absolute", inset: 0, width: "100%", height: "100%", cursor: "crosshair" }}
      onWheel={(e) => {
        e.preventDefault();
        view.current.scale = Math.min(400, Math.max(2, view.current.scale * (e.deltaY < 0 ? 1.15 : 1 / 1.15)));
        force((n) => n + 1);
      }}
      onMouseDown={(e) => {
        if (e.button === 0) drag.current = { x: e.clientX, y: e.clientY, cx: view.current.cx, cy: view.current.cy };
      }}
      onMouseMove={(e) => {
        const d = drag.current;
        if (!d) return;
        view.current.cy = d.cy - (e.clientX - d.x) / view.current.scale;
        view.current.cx = d.cx + (e.clientY - d.y) / view.current.scale;
        force((n) => n + 1);
      }}
      onMouseUp={() => (drag.current = null)}
      onMouseLeave={() => (drag.current = null)}
      onContextMenu={(e) => {
        e.preventDefault();
        const [n, ee] = toNE(e);
        onTarget({ x: Math.round(n * 10) / 10, y: Math.round(ee * 10) / 10 });
      }}
    />
    </>
  );
}

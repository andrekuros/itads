// Primary flight display: horizon, pitch ladder, roll arc, heading tape,
// speed/altitude tapes and status line. Plain canvas, redrawn on telemetry.
import { useEffect, useRef } from "preact/hooks";
import type { Telem } from "../api";
import { GPS_FIX } from "../util";

export function Hud({ t, width = 364, height = 270 }: { t: Telem; width?: number; height?: number }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const c = ref.current;
    if (!c) return;
    const dpr = window.devicePixelRatio || 1;
    if (c.width !== width * dpr) {
      c.width = width * dpr;
      c.height = height * dpr;
    }
    const g = c.getContext("2d")!;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    draw(g, width, height, t);
  }, [t, width, height]);
  return <canvas ref={ref} style={{ width: `${width}px`, height: `${height}px`, borderRadius: "8px", display: "block" }} />;
}

function draw(g: CanvasRenderingContext2D, W: number, H: number, t: Telem) {
  const roll = ((t.roll ?? 0) * Math.PI) / 180;
  const pitch = t.pitch ?? 0;
  const ppd = 4; // pixels per degree of pitch
  const cx = W / 2,
    cy = H / 2 + 6;

  // Sky / ground
  g.save();
  g.translate(cx, cy);
  g.rotate(-roll);
  const off = pitch * ppd;
  g.fillStyle = "#1d6fa5";
  g.fillRect(-W * 2, -H * 2 + off, W * 4, H * 2);
  g.fillStyle = "#6b4423";
  g.fillRect(-W * 2, off, W * 4, H * 2);
  g.strokeStyle = "#fff";
  g.lineWidth = 1.5;
  g.beginPath();
  g.moveTo(-W * 2, off);
  g.lineTo(W * 2, off);
  g.stroke();

  // Pitch ladder
  g.fillStyle = "#fff";
  g.font = "10px system-ui";
  g.textAlign = "center";
  g.textBaseline = "middle";
  for (let p = -90; p <= 90; p += 5) {
    if (p === 0) continue;
    const y = off - p * ppd;
    if (Math.abs(y) > H * 0.42) continue;
    const w = p % 10 === 0 ? 46 : 22;
    g.beginPath();
    g.moveTo(-w / 2, y);
    g.lineTo(w / 2, y);
    g.stroke();
    if (p % 10 === 0) {
      g.fillText(String(p), -w / 2 - 12, y);
      g.fillText(String(p), w / 2 + 12, y);
    }
  }
  g.restore();

  // Roll arc
  g.save();
  g.translate(cx, cy);
  g.strokeStyle = "#fff";
  g.lineWidth = 1.5;
  const R = 96;
  g.beginPath();
  g.arc(0, 0, R, (-150 * Math.PI) / 180, (-30 * Math.PI) / 180);
  g.stroke();
  for (const a of [-60, -45, -30, -20, -10, 0, 10, 20, 30, 45, 60]) {
    const r = ((a - 90) * Math.PI) / 180;
    const l = a % 30 === 0 ? 10 : 6;
    g.beginPath();
    g.moveTo(Math.cos(r) * R, Math.sin(r) * R);
    g.lineTo(Math.cos(r) * (R + l), Math.sin(r) * (R + l));
    g.stroke();
  }
  g.rotate(-roll);
  g.fillStyle = "#facc15";
  g.beginPath();
  g.moveTo(0, -R + 2);
  g.lineTo(-6, -R + 12);
  g.lineTo(6, -R + 12);
  g.closePath();
  g.fill();
  g.restore();

  // Aircraft symbol
  g.strokeStyle = "#facc15";
  g.lineWidth = 3;
  g.beginPath();
  g.moveTo(cx - 56, cy);
  g.lineTo(cx - 20, cy);
  g.lineTo(cx - 10, cy + 8);
  g.moveTo(cx + 56, cy);
  g.lineTo(cx + 20, cy);
  g.lineTo(cx + 10, cy + 8);
  g.stroke();
  g.fillStyle = "#facc15";
  g.fillRect(cx - 2, cy - 2, 4, 4);

  // Desired attitude cue (NAV_CONTROLLER_OUTPUT)
  if (t.nav_roll != null && t.armed) {
    g.save();
    g.translate(cx, cy);
    g.rotate((-t.nav_roll * Math.PI) / 180);
    g.strokeStyle = "#e879f9";
    g.lineWidth = 2;
    const y = (pitch - (t.nav_pitch ?? 0)) * ppd;
    g.beginPath();
    g.moveTo(-34, y);
    g.lineTo(34, y);
    g.stroke();
    g.restore();
  }

  // Heading tape
  const hdg = t.heading ?? t.yaw ?? 0;
  g.fillStyle = "#000a";
  g.fillRect(0, 0, W, 22);
  g.save();
  g.beginPath();
  g.rect(0, 0, W, 22);
  g.clip();
  g.fillStyle = "#fff";
  g.strokeStyle = "#fff";
  g.lineWidth = 1;
  g.font = "11px system-ui";
  g.textAlign = "center";
  const pxDeg = 3;
  for (let d = Math.floor(hdg - 70); d <= hdg + 70; d++) {
    if (d % 5) continue;
    const x = cx + (d - hdg) * pxDeg;
    const n = ((d % 360) + 360) % 360;
    g.beginPath();
    g.moveTo(x, 22);
    g.lineTo(x, n % 15 === 0 ? 14 : 18);
    g.stroke();
    if (n % 15 === 0) {
      const lab = { 0: "N", 90: "E", 180: "S", 270: "W" }[n as 0] ?? String(n);
      g.fillText(lab, x, 7);
    }
  }
  if (t.target_bearing != null && t.wp_dist) {
    let d = t.target_bearing - hdg;
    d = ((d + 540) % 360) - 180;
    const x = cx + d * pxDeg;
    g.fillStyle = "#e879f9";
    g.fillRect(x - 3, 15, 6, 7);
  }
  g.restore();
  g.fillStyle = "#facc15";
  g.beginPath();
  g.moveTo(cx, 22);
  g.lineTo(cx - 5, 28);
  g.lineTo(cx + 5, 28);
  g.fill();

  // Speed (left) and altitude (right) boxes
  const spd = t.groundspeed ?? 0;
  const alt = t.alt_rel ?? 0;
  box(g, 4, cy - 14, 62, 28, spd.toFixed(1), "GS m/s");
  box(g, W - 66, cy - 14, 62, 28, alt.toFixed(1), "ALT m");
  const vs = t.climb ?? -(t.vd ?? 0);
  g.fillStyle = "#fff";
  g.font = "11px system-ui";
  g.textAlign = "right";
  g.fillText(`${vs >= 0 ? "▲" : "▼"} ${Math.abs(vs).toFixed(1)} m/s`, W - 6, cy + 28);
  g.textAlign = "left";
  if (t.airspeed) g.fillText(`AS ${t.airspeed.toFixed(1)}`, 6, cy + 28);

  // Status line
  g.fillStyle = "#000a";
  g.fillRect(0, H - 22, W, 22);
  g.font = "600 12px system-ui";
  g.textBaseline = "middle";
  g.textAlign = "left";
  g.fillStyle = t.armed ? "#f87171" : "#4ade80";
  g.fillText(t.armed ? "ARMED" : "DISARMED", 6, H - 11);
  g.fillStyle = "#fff";
  g.textAlign = "center";
  g.fillText(t.mode ?? "—", cx, H - 11);
  g.textAlign = "right";
  const fix = t.gps_fix ?? 0;
  g.fillStyle = fix >= 3 ? "#4ade80" : "#fbbf24";
  g.fillText(`${GPS_FIX[fix] ?? fix} ${t.gps_sats ?? 0}`, W - 6, H - 11);
  g.textAlign = "left";
  g.fillStyle = "#fff";
  g.font = "11px system-ui";
  const bat = t.voltage != null ? `${t.voltage.toFixed(2)} V  ${t.current != null ? t.current.toFixed(1) + " A" : ""}  ${t.battery_pct >= 0 ? t.battery_pct + "%" : ""}` : "";
  g.fillText(bat, 6, 34);
  g.textAlign = "right";
  if (t.wp_dist) g.fillText(`WP ${t.wp_seq != null ? t.wp_seq + 1 : "-"}  ${t.wp_dist} m`, W - 6, 34);
}

function box(g: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, v: string, label: string) {
  g.fillStyle = "#000c";
  g.strokeStyle = "#fff";
  g.lineWidth = 1;
  g.fillRect(x, y, w, h);
  g.strokeRect(x, y, w, h);
  g.fillStyle = "#fff";
  g.font = "600 15px ui-monospace, monospace";
  g.textAlign = "center";
  g.textBaseline = "middle";
  g.fillText(v, x + w / 2, y + h / 2 + 1);
  g.font = "9px system-ui";
  g.fillStyle = "#cbd5e1";
  g.fillText(label, x + w / 2, y - 6);
}

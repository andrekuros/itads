import type { Family, Autopilot } from "./api";

export const R_EARTH = 6378137;

export function distance(lat1: number, lon1: number, lat2: number, lon2: number): number {
  const toR = Math.PI / 180;
  const dLat = (lat2 - lat1) * toR;
  const dLon = (lon2 - lon1) * toR;
  const a = Math.sin(dLat / 2) ** 2 + Math.cos(lat1 * toR) * Math.cos(lat2 * toR) * Math.sin(dLon / 2) ** 2;
  return 2 * R_EARTH * Math.asin(Math.min(1, Math.sqrt(a)));
}

export function bearing(lat1: number, lon1: number, lat2: number, lon2: number): number {
  const toR = Math.PI / 180;
  const y = Math.sin((lon2 - lon1) * toR) * Math.cos(lat2 * toR);
  const x =
    Math.cos(lat1 * toR) * Math.sin(lat2 * toR) - Math.sin(lat1 * toR) * Math.cos(lat2 * toR) * Math.cos((lon2 - lon1) * toR);
  return ((Math.atan2(y, x) * 180) / Math.PI + 360) % 360;
}

/** Point `north`/`east` metres away (flat-earth, fine for mission-sized areas). */
export function offset(lat: number, lon: number, north: number, east: number): [number, number] {
  const dLat = (north / R_EARTH) * (180 / Math.PI);
  const dLon = (east / (R_EARTH * Math.cos((lat * Math.PI) / 180))) * (180 / Math.PI);
  return [lat + dLat, lon + dLon];
}

export function fmt(v: unknown, digits = 1, unit = ""): string {
  if (typeof v !== "number" || !isFinite(v)) return "—";
  return v.toFixed(digits) + (unit ? ` ${unit}` : "");
}

export function fmtBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KiB`;
  return `${(n / 1024 / 1024).toFixed(1)} MiB`;
}

export function fmtDuration(s: number): string {
  if (!isFinite(s)) return "—";
  const m = Math.floor(s / 60);
  return `${m}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
}

export function download(name: string, text: string) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([text], { type: "text/plain" }));
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

export function pickFile(accept: string): Promise<string | null> {
  return new Promise((resolve) => {
    const i = document.createElement("input");
    i.type = "file";
    i.accept = accept;
    i.onchange = async () => resolve(i.files && i.files[0] ? await i.files[0].text() : null);
    i.click();
  });
}

// ------------------------------------------------------------ parameter metadata

export interface ParamMeta {
  n: string; // display name
  d: string; // description
  u?: string;
  min?: number;
  max?: number;
  inc?: number;
  v?: Record<string, string>;
  b?: Record<string, string>;
  r?: 1;
  adv?: 1;
  ro?: 1;
}

const metaCache = new Map<string, Promise<Record<string, ParamMeta>>>();

export function metaFile(ap: Autopilot, f: Family): string | null {
  if (ap === "px4") return "PX4";
  if (ap !== "ardupilot") return null;
  return { copter: "ArduCopter", plane: "ArduPlane", rover: "Rover", sub: "ArduSub", other: "ArduCopter" }[f];
}

export function loadMeta(ap: Autopilot, f: Family): Promise<Record<string, ParamMeta>> {
  const file = metaFile(ap, f);
  if (!file) return Promise.resolve({});
  if (!metaCache.has(file)) {
    metaCache.set(
      file,
      fetch(`/meta/${file}.json`)
        .then((r) => (r.ok ? r.json() : {}))
        .catch(() => ({})),
    );
  }
  return metaCache.get(file)!;
}

/** Parses Mission Planner / MAVProxy / QGC .param files: `NAME,VALUE`, `NAME VALUE` or `sys comp NAME VALUE type`. */
export function parseParamFile(text: string): Record<string, number> {
  const out: Record<string, number> = {};
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.split("#")[0].trim();
    if (!line) continue;
    const parts = line.split(/[\s,\t]+/);
    let name: string, val: string;
    if (parts.length >= 4 && /^\d+$/.test(parts[0]) && /^\d+$/.test(parts[1])) [name, val] = [parts[2], parts[3]];
    else [name, val] = [parts[0], parts[1]];
    const n = Number(val);
    if (name && isFinite(n)) out[name] = n;
  }
  return out;
}

export function writeParamFile(p: Record<string, { v: number }>): string {
  return (
    Object.keys(p)
      .sort()
      .map((k) => `${k},${+p[k].v.toPrecision(9)}`)
      .join("\n") + "\n"
  );
}

// ------------------------------------------------------------ mission commands

export interface MissionItem {
  command: number;
  frame: number;
  p1: number;
  p2: number;
  p3: number;
  p4: number;
  x: number;
  y: number;
  z: number;
  autocontinue?: number;
}

export interface CmdDef {
  name: string;
  /** labels for p1..p4 (empty = unused) */
  p: [string, string, string, string];
  pos: boolean; // has a location
  alt?: boolean;
}

export const COMMANDS: Record<number, CmdDef> = {
  16: { name: "WAYPOINT", p: ["Delay s", "Accept radius m", "Pass radius m", "Yaw deg"], pos: true },
  17: { name: "LOITER_UNLIM", p: ["", "", "Radius m", "Yaw deg"], pos: true },
  18: { name: "LOITER_TURNS", p: ["Turns", "", "Radius m", "Xtrack"], pos: true },
  19: { name: "LOITER_TIME", p: ["Time s", "", "Radius m", "Xtrack"], pos: true },
  20: { name: "RETURN_TO_LAUNCH", p: ["", "", "", ""], pos: false },
  21: { name: "LAND", p: ["Abort alt m", "Precision land", "", "Yaw deg"], pos: true },
  22: { name: "TAKEOFF", p: ["Pitch deg", "", "", "Yaw deg"], pos: false, alt: true },
  31: { name: "LOITER_TO_ALT", p: ["Heading req", "Radius m", "", "Xtrack"], pos: true },
  82: { name: "SPLINE_WAYPOINT", p: ["Delay s", "", "", ""], pos: true },
  84: { name: "VTOL_TAKEOFF", p: ["", "Transition hdg", "", "Yaw deg"], pos: false, alt: true },
  85: { name: "VTOL_LAND", p: ["Options", "", "Approach alt", "Yaw deg"], pos: true },
  93: { name: "DELAY", p: ["Delay s", "Hour", "Min", "Sec"], pos: false },
  112: { name: "CONDITION_DELAY", p: ["Delay s", "", "", ""], pos: false },
  114: { name: "CONDITION_DISTANCE", p: ["Distance m", "", "", ""], pos: false },
  115: { name: "CONDITION_YAW", p: ["Angle deg", "Rate deg/s", "Dir (-1/1)", "Relative"], pos: false },
  177: { name: "DO_JUMP", p: ["Item #", "Repeat", "", ""], pos: false },
  178: { name: "DO_CHANGE_SPEED", p: ["Type (0 air,1 gnd)", "Speed m/s", "Throttle %", ""], pos: false },
  181: { name: "DO_SET_RELAY", p: ["Relay #", "On/Off", "", ""], pos: false },
  183: { name: "DO_SET_SERVO", p: ["Servo #", "PWM", "", ""], pos: false },
  189: { name: "DO_LAND_START", p: ["", "", "", ""], pos: true },
  201: { name: "DO_SET_ROI", p: ["ROI mode", "", "", ""], pos: true },
  203: { name: "DO_DIGICAM_CONTROL", p: ["", "", "", ""], pos: false },
  205: { name: "DO_MOUNT_CONTROL", p: ["Pitch deg", "Roll deg", "Yaw deg", ""], pos: false },
  206: { name: "DO_SET_CAM_TRIGG_DIST", p: ["Distance m", "Shutter", "Trigger now", ""], pos: false },
  211: { name: "DO_GRIPPER", p: ["Gripper #", "Release(0)/Grab(1)", "", ""], pos: false },
  2000: { name: "IMAGE_START_CAPTURE", p: ["", "Interval s", "Count", ""], pos: false },
};

export const FRAMES: Record<number, string> = { 3: "Relative", 0: "Absolute (AMSL)", 10: "Terrain" };

export function hasPos(it: MissionItem): boolean {
  const c = COMMANDS[it.command];
  return c ? c.pos : it.x !== 0 || it.y !== 0;
}

/** QGC WPL 110 (also what Mission Planner saves as .waypoints). */
export function toWaypoints(home: { lat: number; lon: number; alt: number } | null, items: MissionItem[]): string {
  const lines = ["QGC WPL 110"];
  const h = home ?? { lat: 0, lon: 0, alt: 0 };
  lines.push([0, 1, 0, 16, 0, 0, 0, 0, h.lat.toFixed(8), h.lon.toFixed(8), h.alt.toFixed(2), 1].join("\t"));
  items.forEach((it, i) =>
    lines.push(
      [i + 1, 0, it.frame, it.command, it.p1, it.p2, it.p3, it.p4, it.x.toFixed(8), it.y.toFixed(8), it.z.toFixed(2), it.autocontinue ?? 1].join("\t"),
    ),
  );
  return lines.join("\n") + "\n";
}

export function fromWaypoints(text: string): { home: { lat: number; lon: number; alt: number } | null; items: MissionItem[] } {
  const rows = text.split(/\r?\n/).filter((l) => l.trim() && !l.startsWith("QGC"));
  const items: MissionItem[] = [];
  let home = null;
  for (const r of rows) {
    const c = r.trim().split(/\s+/).map(Number);
    if (c.length < 12) continue;
    const it: MissionItem = { command: c[3], frame: c[2], p1: c[4], p2: c[5], p3: c[6], p4: c[7], x: c[8], y: c[9], z: c[10], autocontinue: c[11] };
    if (c[0] === 0 && c[1] === 1) home = { lat: it.x, lon: it.y, alt: it.z };
    else items.push(it);
  }
  return { home, items };
}

export function newItem(command: number, lat = 0, lon = 0, alt = 20): MissionItem {
  return { command, frame: 3, p1: 0, p2: 0, p3: 0, p4: 0, x: lat, y: lon, z: alt, autocontinue: 1 };
}

export const SEVERITY = ["EMERG", "ALERT", "CRIT", "ERROR", "WARN", "NOTICE", "INFO", "DEBUG"];

export const GPS_FIX = ["No GPS", "No fix", "2D", "3D", "DGPS", "RTK float", "RTK fixed", "Static", "PPP"];

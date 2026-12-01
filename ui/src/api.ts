// ITA-DS client: WebSocket API (calls, events) plus the reactive store the UI plugins read.
import { signal, computed } from "@preact/signals";

export type Autopilot = "ardupilot" | "px4" | "other";
export type Family = "copter" | "plane" | "rover" | "sub" | "other";

export interface VehicleSummary {
  sysid: number;
  compid: number;
  link: number;
  autopilot: Autopilot;
  family: Family;
  mavtype: number;
  armed: boolean;
  mode: string;
  modes: string[];
  firmware: string | null;
  online: boolean;
  params_total: number;
  params_received: number;
}

export interface LinkInfo {
  id: number;
  label: string;
  forward: boolean;
  connected: boolean;
  rx_msgs: number;
  rx_bytes: number;
  tx_bytes: number;
  rx_errors: number;
  rx_rate: number;
}

export interface TextMsg {
  sysid: number;
  compid: number;
  severity: number;
  text: string;
  time: number;
}

/** Telemetry snapshot as sent by the core (see core/src/vehicle.rs). */
export type Telem = Record<string, any>;

export interface Param {
  v: number;
  t: number;
  i: number;
}

export const connected = signal(false);
export const vehicles = signal<Record<number, VehicleSummary>>({});
export const telemetry = signal<Record<number, Telem>>({});
export const links = signal<LinkInfo[]>([]);
export const serialPorts = signal<string[]>([]);
export const texts = signal<TextMsg[]>([]);
export const params = signal<Record<number, Record<string, Param>>>({});
export const paramProgress = signal<Record<number, { received: number; total: number }>>({});
export const selected = signal<number | null>(null);
export const trails = new Map<number, [number, number][]>();

export const current = computed(() => (selected.value != null ? vehicles.value[selected.value] : undefined));
export const currentTelem = computed<Telem>(() => (selected.value != null ? telemetry.value[selected.value] ?? {} : {}));
export const currentParams = computed<Record<string, Param>>(() =>
  selected.value != null ? params.value[selected.value] ?? {} : {},
);

/** Event as seen by listeners: `{topic, ...data}` (`data` for non-object payloads). */
type Listener = (ev: any) => void;
const listeners = new Set<Listener>();
export function onEvent(fn: Listener): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

let ws: WebSocket | null = null;
let nextId = 1;
const pending = new Map<number, { resolve: (v: any) => void; reject: (e: Error) => void }>();
export const plugins = signal<any[]>([]);

/** Calls any method `plugin.method` (see /api/v1/docs). */
export function rpc<T = any>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  return new Promise((resolve, reject) => {
    if (!ws || ws.readyState !== WebSocket.OPEN) return reject(new Error("not connected to ITA-DS"));
    const id = nextId++;
    pending.set(id, { resolve, reject });
    ws.send(JSON.stringify({ type: "call", id, method, params }));
  });
}

/** Fire-and-forget call (joystick, high-rate setpoints). */
export function send(method: string, params: Record<string, unknown> = {}) {
  if (ws && ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ type: "call", id: 0, method, params }));
}

/** Publishes an event that plugins and other clients can subscribe to. */
export function publish(topic: string, data: unknown) {
  if (ws && ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ type: "publish", topic, data }));
}

/** rpc() targeting the selected vehicle. */
export function vrpc<T = any>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  if (selected.value == null) return Promise.reject(new Error("no vehicle selected"));
  return rpc<T>(method, { sysid: selected.value, ...params });
}

async function loadParams(sysid: number) {
  try {
    const r = await rpc<{ params: Record<string, Param> }>("params.get", { sysid });
    params.value = { ...params.value, [sysid]: r.params };
  } catch {
    /* vehicle gone */
  }
}

const loadedTexts = new Set<number>();
function setVehicles(list: VehicleSummary[]) {
  const m: Record<number, VehicleSummary> = {};
  for (const v of list) {
    m[v.sysid] = { ...vehicles.value[v.sysid], ...v };
    if (!loadedTexts.has(v.sysid)) {
      loadedTexts.add(v.sysid);
      loadParams(v.sysid);
      rpc<TextMsg[]>("telemetry.texts", { sysid: v.sysid }).then((t) => (texts.value = [...t, ...texts.value].slice(-500))).catch(() => {});
    }
  }
  vehicles.value = m;
  if (selected.value == null || !m[selected.value]) {
    const first = list[0];
    selected.value = first ? first.sysid : null;
  }
}

function handleEvent(topic: string, d: any) {
  switch (topic) {
    case "telemetry.vehicles":
      setVehicles(d);
      break;
    case "host.vehicles": {
      // identity / mode / armed / online from the host; merge into summaries
      const m = { ...vehicles.value };
      for (const v of d as VehicleSummary[]) if (m[v.sysid]) m[v.sysid] = { ...m[v.sysid], ...v };
      vehicles.value = m;
      break;
    }
    case "telemetry.state": {
      const prev = telemetry.value[d.sysid];
      telemetry.value = { ...telemetry.value, [d.sysid]: d.d };
      if (d.d.lat != null && d.d.lon != null) {
        const tr = trails.get(d.sysid) ?? [];
        const last = tr[tr.length - 1];
        if (!last || Math.abs(last[0] - d.d.lat) > 2e-6 || Math.abs(last[1] - d.d.lon) > 2e-6) {
          tr.push([d.d.lat, d.d.lon]);
          if (tr.length > 3000) tr.splice(0, tr.length - 3000);
          trails.set(d.sysid, tr);
        }
      }
      if (prev) announceChanges(d.sysid, prev, d.d);
      break;
    }
    case "host.links":
      links.value = d;
      break;
    case "host.plugins":
      plugins.value = d;
      break;
    case "vehicle.text":
      texts.value = [...texts.value, d].slice(-500);
      if (d.severity <= 3) speak(d.text);
      break;
    case "params.progress":
      paramProgress.value = { ...paramProgress.value, [d.sysid]: { received: d.received, total: d.total } };
      break;
    case "params.done":
      paramProgress.value = { ...paramProgress.value, [d.sysid]: { received: d.count, total: d.count } };
      loadParams(d.sysid);
      break;
    case "params.changed": {
      const cur = params.value[d.sysid] ?? {};
      const old = cur[d.name];
      params.value = { ...params.value, [d.sysid]: { ...cur, [d.name]: { v: d.value, t: d.type, i: old ? old.i : -1 } } };
      break;
    }
  }
  const ev = d && typeof d === "object" && !Array.isArray(d) ? { topic, ...d } : { topic, data: d };
  for (const l of listeners) l(ev);
}

function handle(m: any) {
  switch (m.type) {
    case "reply": {
      const p = pending.get(m.id);
      if (p) {
        pending.delete(m.id);
        m.ok ? p.resolve(m.result) : p.reject(new Error(m.error));
      }
      return;
    }
    case "event":
      return handleEvent(m.topic, m.data);
    case "hello":
      plugins.value = m.plugins;
      ws!.send(JSON.stringify({ type: "subscribe", id: 0, topics: ["*"] }));
      rpc<VehicleSummary[]>("telemetry.vehicles").then(setVehicles).catch(() => {});
      rpc<LinkInfo[]>("host.links").then((l) => (links.value = l)).catch(() => {});
      rpc<string[]>("host.serial_ports").then((p) => (serialPorts.value = p)).catch(() => {});
      for (const l of helloListeners) l();
      return;
  }
}

const helloListeners = new Set<() => void>();
/** Runs `fn` every time the connection to ITA-DS is (re)established. */
export function onConnect(fn: () => void) {
  helloListeners.add(fn);
}

export function connect() {
  const proto = location.protocol === "https:" ? "wss" : "ws";
  const tok = new URLSearchParams(location.search).get("token") ?? localStorage.getItem("itads.token");
  ws = new WebSocket(`${proto}://${location.host}/api/v1/ws${tok ? `?token=${encodeURIComponent(tok)}` : ""}`);
  ws.onopen = () => (connected.value = true);
  ws.onmessage = (m) => handle(JSON.parse(m.data));
  ws.onclose = () => {
    connected.value = false;
    for (const p of pending.values()) p.reject(new Error("connection lost"));
    pending.clear();
    setTimeout(connect, 1500);
  };
}

// ------------------------------------------------------------ voice

export const voice = signal(localStorage.getItem("itads.voice") !== "off");
export function speak(text: string) {
  if (!voice.value || !("speechSynthesis" in window)) return;
  const u = new SpeechSynthesisUtterance(text);
  u.rate = 1.1;
  speechSynthesis.speak(u);
}

function announceChanges(sysid: number, a: Telem, b: Telem) {
  const multi = Object.keys(vehicles.value).length > 1;
  const who = multi ? `Vehicle ${sysid}, ` : "";
  if (a.mode !== b.mode && b.mode) speak(`${who}${String(b.mode).toLowerCase().replace(/_/g, " ")}`);
  if (a.armed !== b.armed) speak(`${who}${b.armed ? "armed" : "disarmed"}`);
}

// ------------------------------------------------------------ toasts

export interface Toast {
  id: number;
  kind: "ok" | "err" | "info";
  text: string;
}
export const toasts = signal<Toast[]>([]);
let toastId = 1;
export function toast(text: string, kind: Toast["kind"] = "info", ms = 4000) {
  const t = { id: toastId++, kind, text };
  toasts.value = [...toasts.value, t];
  setTimeout(() => (toasts.value = toasts.value.filter((x) => x.id !== t.id)), ms);
}

/** Runs an action, reporting failures (and optionally success) as toasts. */
export async function act<T>(label: string, fn: () => Promise<T>, okText?: string): Promise<T | undefined> {
  try {
    const r = await fn();
    if (okText) toast(okText, "ok");
    return r;
  } catch (e: any) {
    toast(`${label}: ${e.message ?? e}`, "err", 6000);
    return undefined;
  }
}

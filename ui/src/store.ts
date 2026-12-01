// Mission/fence/rally plans per vehicle, shared by the Fly and Plan pages.
import { signal } from "@preact/signals";
import { rpc } from "./api";
import type { MissionItem } from "./util";

export type Kind = "mission" | "fence" | "rally";
export const KIND_TYPE: Record<Kind, number> = { mission: 0, fence: 1, rally: 2 };

export interface Plan {
  mission: MissionItem[];
  fence: MissionItem[];
  rally: MissionItem[];
  home: { lat: number; lon: number; alt: number } | null;
  dirty: Record<Kind, boolean>;
  loaded: Record<Kind, boolean>;
}

const empty = (): Plan => ({
  mission: [],
  fence: [],
  rally: [],
  home: null,
  dirty: { mission: false, fence: false, rally: false },
  loaded: { mission: false, fence: false, rally: false },
});

/** Plans made with no vehicle connected live under this key. */
export const OFFLINE = 0;
const DRAFT_KEY = "itads.offlinePlan";

function loadDraft(): Record<number, Plan> {
  try {
    const d = JSON.parse(localStorage.getItem(DRAFT_KEY) ?? "null");
    return d ? { [OFFLINE]: { ...empty(), ...d } } : {};
  } catch {
    return {};
  }
}

export const plans = signal<Record<number, Plan>>(loadDraft());

plans.subscribe((all) => {
  try {
    const d = all[OFFLINE];
    if (d) localStorage.setItem(DRAFT_KEY, JSON.stringify({ mission: d.mission, fence: d.fence, rally: d.rally, home: d.home }));
  } catch {
    /* storage full or blocked: the draft just isn't kept */
  }
});

export function hasDraft(): boolean {
  const d = plans.value[OFFLINE];
  return !!d && d.mission.length + d.fence.length + d.rally.length > 0;
}

/** Copy the offline draft into a vehicle's plan (marked dirty, so Write sends it). */
export function useDraftFor(sysid: number) {
  const d = plan(OFFLINE);
  updatePlan(sysid, () => ({
    mission: d.mission.map((i) => ({ ...i })),
    fence: d.fence.map((i) => ({ ...i })),
    rally: d.rally.map((i) => ({ ...i })),
    home: d.home ?? plan(sysid).home,
    dirty: { mission: true, fence: true, rally: true },
  }));
}

export function plan(sysid: number | null): Plan {
  return (sysid != null && plans.value[sysid]) || empty();
}

export function updatePlan(sysid: number, f: (p: Plan) => Partial<Plan>) {
  const cur = plan(sysid);
  plans.value = { ...plans.value, [sysid]: { ...cur, ...f(cur) } };
}

export function setItems(sysid: number, kind: Kind, items: MissionItem[]) {
  updatePlan(sysid, (p) => ({ [kind]: items, dirty: { ...p.dirty, [kind]: true } }));
}

export const transfer = signal<{ sysid: number; kind: Kind; done: number; total: number } | null>(null);

export async function readPlan(sysid: number, kind: Kind) {
  const r = await rpc<{ items: MissionItem[]; home: any }>("mission.download", { sysid, mission_type: KIND_TYPE[kind] });
  updatePlan(sysid, (p) => ({
    [kind]: r.items.map((i) => ({ ...i })),
    home: kind === "mission" && r.home ? r.home : p.home,
    dirty: { ...p.dirty, [kind]: false },
    loaded: { ...p.loaded, [kind]: true },
  }));
  return r.items.length;
}

export async function writePlan(sysid: number, kind: Kind) {
  const items = plan(sysid)[kind];
  await rpc("mission.upload", { sysid, mission_type: KIND_TYPE[kind], items });
  updatePlan(sysid, (p) => ({ dirty: { ...p.dirty, [kind]: false }, loaded: { ...p.loaded, [kind]: true } }));
  return items.length;
}

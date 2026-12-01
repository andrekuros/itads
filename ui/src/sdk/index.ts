// The SDK handed to UI plugins. External plugins receive it as the argument
// of their module's default export:
//
//   export default function activate(itads) {
//     itads.registerPage({ id: "hello", title: "Hello", mount(el) { el.textContent = "hi"; } });
//   }
//
// and can use itads.call("params.get", {sysid: 1}), itads.on("telemetry.state", fn), …
import { effect } from "@preact/signals";
import * as api from "../api";
import { pages, flyTabs, registerFlyTab, registerPage } from "./registry";

export { pages, flyTabs, registerPage, registerFlyTab };

function on(topic: string, fn: (data: any) => void): () => void {
  return api.onEvent((e) => {
    if (topic === "*" || e.topic === topic || (topic.endsWith(".*") && e.topic.startsWith(topic.slice(0, -1)))) fn(e);
  });
}

/** Watch a reactive value; `fn` runs now and on every change. Returns a stop function. */
function watch<T>(get: () => T, fn: (v: T) => void): () => void {
  return effect(() => fn(get()));
}

export const sdk = {
  version: "0.3.0",
  call: api.rpc,
  callVehicle: api.vrpc,
  send: api.send,
  publish: api.publish,
  on,
  watch,
  toast: api.toast,
  speak: api.speak,
  registerPage,
  registerFlyTab,
  // reactive state (signals: read .value)
  state: {
    connected: api.connected,
    vehicles: api.vehicles,
    selected: api.selected,
    telemetry: api.telemetry,
    params: api.params,
    texts: api.texts,
    links: api.links,
    plugins: api.plugins,
  },
};
export type Sdk = typeof sdk;

(window as any).ITADS = sdk;

const loaded = new Set<string>();
/** Imports the UI module of every external plugin that declares one. */
export function loadExternalUi(list: any[]) {
  for (const p of list) {
    if (!p.ui || loaded.has(p.id)) continue;
    loaded.add(p.id);
    import(/* @vite-ignore */ p.ui)
      .then((m) => {
        const activate = m.default ?? m.activate;
        if (typeof activate === "function") activate(sdk, p);
      })
      .catch((e) => api.toast(`UI of plugin ${p.id} failed to load: ${e.message}`, "err", 8000));
  }
}

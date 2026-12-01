// Developer page: every plugin (builtin and external), its methods with a
// "try it" console, and a live event monitor. The quickest way to learn the API.
import { useEffect, useRef, useState } from "preact/hooks";
import { onEvent, plugins, rpc, selected } from "../../api";

interface Method {
  method: string;
  plugin: string;
  description: string;
  params: { name: string; type: string; required: boolean; description: string }[];
  returns: string;
}

export function Plugins() {
  const [methods, setMethods] = useState<Method[]>([]);
  const [sel, setSel] = useState<string>("host");
  const [m, setM] = useState<Method | null>(null);
  const [body, setBody] = useState("{}");
  const [out, setOut] = useState("");
  const [filter, setFilter] = useState("telemetry.state");
  const [events, setEvents] = useState<string[]>([]);
  const paused = useRef(false);

  useEffect(() => {
    rpc<Method[]>("host.methods").then(setMethods).catch(() => {});
  }, [plugins.value.length]);
  useEffect(() => setEvents([]), [filter]);
  useEffect(
    () =>
      onEvent((e) => {
        if (paused.current) return;
        const f = filter.trim();
        if (f && f !== "*" && !(e.topic === f || (f.endsWith("*") && e.topic.startsWith(f.slice(0, -1))))) return;
        const { topic, ...data } = e;
        setEvents((l) => [`${new Date().toLocaleTimeString()}  ${topic}  ${JSON.stringify(data).slice(0, 300)}`, ...l].slice(0, 200));
      }),
    [filter],
  );

  const list = [{ id: "host", name: "Host", kind: "core", description: "Links, vehicles, plugin catalogue", publishes: ["host.vehicles", "host.vehicle_added", "host.vehicle_reconnected", "host.links", "host.plugins"] }, ...plugins.value];
  const cur = list.find((p) => p.id === sel);
  const ms = methods.filter((x) => x.plugin === sel);

  function pick(x: Method) {
    setM(x);
    const o: Record<string, unknown> = {};
    for (const p of x.params) if (p.required || p.name === "sysid") o[p.name] = p.name === "sysid" ? selected.value ?? 1 : p.type === "string" ? "" : p.type === "boolean" ? true : p.type === "array" ? [] : 0;
    setBody(JSON.stringify(o, null, 2));
    setOut("");
  }

  return (
    <div class="page" style={{ gridTemplateColumns: "240px 1fr 1fr" }}>
      <div class="nav">
        <div class="muted" style={{ fontSize: "11px", padding: "4px 8px" }}>
          {plugins.value.length} plugins · <a href="/api/v1/docs" target="_blank">API docs</a> · <a href="/api/v1/openapi.json" target="_blank">OpenAPI</a>
        </div>
        {list.map((p) => (
          <button class={p.id === sel ? "active" : ""} onClick={() => (setSel(p.id), setM(null))}>
            {p.name} <span class="muted" style={{ fontSize: "11px" }}>{p.kind === "external" ? "· ext" : ""}</span>
          </button>
        ))}
      </div>
      <div class="content">
        <h3>
          {cur?.name} <span class="muted mono">{cur?.id}</span>
        </h3>
        <p class="muted">{cur?.description}</p>
        {cur?.publishes?.length ? (
          <p class="muted" style={{ fontSize: "12px" }}>
            Publishes: {cur.publishes.map((t: string) => <span class="mono" style={{ marginRight: "8px" }}>{t}</span>)}
          </p>
        ) : null}
        <table>
          <tbody>
            {ms.map((x) => (
              <tr class={m?.method === x.method ? "sel" : ""} style={{ cursor: "pointer" }} onClick={() => pick(x)}>
                <td class="mono">{x.method}</td>
                <td class="muted" style={{ fontSize: "12px" }}>{x.description}</td>
              </tr>
            ))}
          </tbody>
        </table>
        {m && (
          <div class="panel" style={{ marginTop: "12px" }}>
            <b class="mono">{m.method}</b>
            {m.params.map((p) => (
              <div style={{ fontSize: "12px" }}>
                <span class="mono">{p.name}</span>
                {p.required ? "" : "?"}: {p.type} <span class="muted">{p.description}</span>
              </div>
            ))}
            {m.returns && <div class="muted" style={{ fontSize: "12px" }}>returns {m.returns}</div>}
            <textarea class="mono" rows={6} style={{ width: "100%", marginTop: "6px" }} value={body} onInput={(e) => setBody((e.target as HTMLTextAreaElement).value)} />
            <div class="row">
              <button
                class="primary"
                onClick={async () => {
                  try {
                    const r = await rpc(m.method, JSON.parse(body || "{}"));
                    setOut(JSON.stringify(r, null, 2));
                  } catch (e: any) {
                    setOut(`error: ${e.message}`);
                  }
                }}
              >
                Call
              </button>
              <span class="muted mono" style={{ fontSize: "11px" }}>
                curl -X POST localhost:8080/api/v1/call/{m.method} -d '{body.replace(/\s+/g, " ")}'
              </span>
            </div>
            {out && <pre class="fields" style={{ maxHeight: "320px", marginTop: "6px" }}>{out}</pre>}
          </div>
        )}
      </div>
      <div class="content" style={{ borderLeft: "1px solid var(--line)" }}>
        <h3>Live events</h3>
        <div class="row" style={{ marginBottom: "6px" }}>
          <input value={filter} onInput={(e) => setFilter((e.target as HTMLInputElement).value)} placeholder="topic, prefix.* or *" />
          <button onClick={() => (paused.current = !paused.current)}>Pause / resume</button>
          <button onClick={() => setEvents([])}>Clear</button>
        </div>
        <div class="msgs" style={{ maxHeight: "none" }}>
          {events.map((l) => (
            <div>{l}</div>
          ))}
        </div>
      </div>
    </div>
  );
}

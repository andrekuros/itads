// A self-describing parameter editor: dropdown for enums, checkboxes for
// bitmasks, numeric input with range/units otherwise. Writes on change.
import { useEffect, useState } from "preact/hooks";
import { current, currentParams, vrpc, toast } from "../api";
import { loadMeta, type ParamMeta } from "../util";

let metaState: { key: string; meta: Record<string, ParamMeta> } = { key: "", meta: {} };

export function useMeta(): Record<string, ParamMeta> {
  const v = current.value;
  const key = v ? `${v.autopilot}:${v.family}` : "";
  const [meta, setMeta] = useState<Record<string, ParamMeta>>(metaState.key === key ? metaState.meta : {});
  useEffect(() => {
    if (!v) return;
    let live = true;
    loadMeta(v.autopilot, v.family).then((m) => {
      metaState = { key, meta: m };
      if (live) setMeta(m);
    });
    return () => {
      live = false;
    };
  }, [key]);
  return meta;
}

export async function writeParam(name: string, value: number, meta?: ParamMeta) {
  try {
    const r = await vrpc<{ value: number }>("params.set", { name, value });
    toast(`${name} = ${+r.value.toPrecision(7)}${meta?.r ? " (reboot required)" : ""}`, "ok", 2500);
    return true;
  } catch (e: any) {
    toast(e.message, "err", 6000);
    return false;
  }
}

export function ParamField({ name, meta, label, hideMissing = true }: { name: string; meta: Record<string, ParamMeta>; label?: string; hideMissing?: boolean }) {
  const p = currentParams.value[name];
  const m = meta[name];
  if (!p) return hideMissing ? null : <div class="pf muted"><span class="name">{name}</span><span>not on this vehicle</span></div>;
  return (
    <div class="pf">
      <div>
        <div>{label ?? m?.n ?? name}</div>
        <div class="name muted">{name}{m?.r ? " ⟳" : ""}</div>
      </div>
      <ParamInput name={name} value={p.v} meta={m} />
      {m?.d && <div class="desc">{m.d}</div>}
    </div>
  );
}

export function ParamInput({ name, value, meta, onEdit }: { name: string; value: number; meta?: ParamMeta; onEdit?: (v: number) => void }) {
  const [busy, setBusy] = useState(false);
  const commit = async (v: number) => {
    if (onEdit) return onEdit(v);
    if (v === value || !isFinite(v)) return;
    setBusy(true);
    await writeParam(name, v, meta);
    setBusy(false);
  };
  if (meta?.v) {
    const opts = Object.entries(meta.v).sort((a, b) => +a[0] - +b[0]);
    const known = opts.some(([k]) => +k === value);
    return (
      <select disabled={busy || !!meta.ro} value={String(value)} onChange={(e) => commit(+(e.target as HTMLSelectElement).value)}>
        {!known && <option value={String(value)}>{value}</option>}
        {opts.map(([k, l]) => (
          <option value={k}>
            {k}: {l}
          </option>
        ))}
      </select>
    );
  }
  if (meta?.b) {
    const bits = Object.entries(meta.b).sort((a, b) => +a[0] - +b[0]);
    return (
      <div class="bits">
        {bits.map(([bit, l]) => {
          const mask = 2 ** +bit;
          const on = Math.floor(value / mask) % 2 === 1;
          return (
            <label>
              <input type="checkbox" disabled={busy} checked={on} onChange={() => commit(on ? value - mask : value + mask)} />
              {l}
            </label>
          );
        })}
        <span class="muted mono">= {value}</span>
      </div>
    );
  }
  return <NumberInput value={value} meta={meta} busy={busy} onCommit={commit} />;
}

function NumberInput({ value, meta, busy, onCommit }: { value: number; meta?: ParamMeta; busy: boolean; onCommit: (v: number) => void }) {
  const [txt, setTxt] = useState(String(+value.toPrecision(7)));
  useEffect(() => setTxt(String(+value.toPrecision(7))), [value]);
  const n = Number(txt);
  const out = meta && ((meta.min != null && n < meta.min) || (meta.max != null && n > meta.max));
  return (
    <div class="row" style={{ gap: "6px" }}>
      <input
        type="text"
        class="mono"
        style={{ width: "110px", borderColor: out ? "var(--warn)" : undefined }}
        disabled={busy || !!meta?.ro}
        value={txt}
        onInput={(e) => setTxt((e.target as HTMLInputElement).value)}
        onKeyDown={(e) => e.key === "Enter" && onCommit(Number(txt))}
        onBlur={() => Number(txt) !== value && onCommit(Number(txt))}
      />
      <span class="muted">{meta?.u ?? ""}</span>
      {meta?.min != null && <span class="muted" style={{ fontSize: "11px" }}>[{meta.min} … {meta.max}]</span>}
      {out && <span class="warn" style={{ fontSize: "11px" }}>outside recommended range</span>}
    </div>
  );
}

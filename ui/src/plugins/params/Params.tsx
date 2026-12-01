import { useMemo, useState } from "preact/hooks";
import { act, current, currentParams, paramProgress, selected, toast, vrpc } from "../../api";
import { ParamInput, useMeta, writeParam } from "../../components/ParamField";
import { download, parseParamFile, pickFile, writeParamFile } from "../../util";
import { NoVehicle } from "../fly/Fly";

const LIMIT = 400;

export function Params() {
  const v = current.value;
  const meta = useMeta();
  const params = currentParams.value;
  const [q, setQ] = useState("");
  const [group, setGroup] = useState<string | null>(null);
  const [edits, setEdits] = useState<Record<string, number>>({});
  const [onlyEdits, setOnlyEdits] = useState(false);
  const [showAll, setShowAll] = useState(false);
  const [writing, setWriting] = useState<string>("");
  const prog = selected.value != null ? paramProgress.value[selected.value] : undefined;

  const names = useMemo(() => Object.keys(params).sort(), [params]);
  const groups = useMemo(() => {
    const g: Record<string, number> = {};
    for (const n of names) {
      const k = n.includes("_") ? n.slice(0, n.indexOf("_")) : n.replace(/\d+$/, "");
      g[k] = (g[k] ?? 0) + 1;
    }
    return Object.entries(g).sort((a, b) => a[0].localeCompare(b[0]));
  }, [names]);

  if (!v) return <NoVehicle />;

  const ql = q.trim().toLowerCase();
  const filtered = names.filter((n) => {
    if (onlyEdits && !(n in edits)) return false;
    if (group && !(n === group || n.startsWith(group + "_") || n.replace(/\d+$/, "") === group)) return false;
    if (!ql) return true;
    const m = meta[n];
    return n.toLowerCase().includes(ql) || (m && (m.n.toLowerCase().includes(ql) || m.d.toLowerCase().includes(ql)));
  });
  const shown = showAll ? filtered : filtered.slice(0, LIMIT);
  const nEdits = Object.keys(edits).length;

  async function writeAll() {
    const list = Object.entries(edits);
    let ok = 0;
    const left: Record<string, number> = {};
    for (const [i, [k, val]] of list.entries()) {
      setWriting(`${i + 1}/${list.length} ${k}`);
      if (await writeParam(k, val, meta[k])) ok++;
      else left[k] = val;
    }
    setWriting("");
    setEdits(left);
    toast(`Wrote ${ok}/${list.length} parameters${list.some(([k]) => meta[k]?.r) ? " — some need a reboot" : ""}`, ok === list.length ? "ok" : "err");
  }

  async function loadFile() {
    const txt = await pickFile(".param,.parm,.params,.txt");
    if (!txt) return;
    const f = parseParamFile(txt);
    const diff: Record<string, number> = {};
    let unknown = 0;
    for (const [k, val] of Object.entries(f)) {
      if (!params[k]) unknown++;
      else if (Math.abs(params[k].v - val) > 1e-7 * Math.max(1, Math.abs(val))) diff[k] = val;
    }
    setEdits(diff);
    setOnlyEdits(true);
    toast(`${Object.keys(diff).length} differ from the vehicle${unknown ? `, ${unknown} unknown skipped` : ""}. Review, then Write.`);
  }

  return (
    <div class="page params">
      <div class="nav">
        <button class={group == null ? "active" : ""} onClick={() => setGroup(null)}>
          All <span class="muted">({names.length})</span>
        </button>
        {groups.map(([g, n]) => (
          <button class={group === g ? "active" : ""} onClick={() => setGroup(g)}>
            {g} <span class="muted">({n})</span>
          </button>
        ))}
      </div>
      <div style={{ display: "flex", flexDirection: "column", minHeight: 0 }}>
        <div class="row" style={{ padding: "8px", borderBottom: "1px solid var(--line)" }}>
          <input placeholder="Search name or description…" value={q} onInput={(e) => setQ((e.target as HTMLInputElement).value)} style={{ width: "260px" }} />
          <label class="row" style={{ gap: "4px" }}>
            <input type="checkbox" checked={onlyEdits} onChange={(e) => setOnlyEdits((e.target as HTMLInputElement).checked)} /> pending only
          </label>
          <button class="primary" disabled={!nEdits || !!writing} onClick={writeAll}>
            Write {nEdits || ""} {nEdits === 1 ? "change" : "changes"}
          </button>
          <button disabled={!nEdits} onClick={() => setEdits({})}>Discard</button>
          <span class="grow" />
          {writing && <span class="muted">Writing {writing}</span>}
          {prog && prog.received < prog.total && (
            <span class="muted">
              Loading {prog.received}/{prog.total}
            </span>
          )}
          <button onClick={() => act("Refresh", () => vrpc("params.fetch"), "Parameters refreshed")}>Refresh</button>
          <button onClick={loadFile}>Load file…</button>
          <button onClick={() => download(`sys${v.sysid}_${new Date().toISOString().slice(0, 19).replace(/[:T]/g, "")}.param`, writeParamFile(params))}>
            Save file
          </button>
        </div>
        <div class="tablewrap">
          <table class="ptable">
            <thead>
              <tr>
                <th>Name</th>
                <th>Value</th>
                <th>Description</th>
              </tr>
            </thead>
            <tbody>
              {shown.map((n) => {
                const m = meta[n];
                const pending = n in edits;
                return (
                  <tr class={pending ? "dirty" : ""} key={n}>
                    <td class="name mono" style={{ whiteSpace: "nowrap" }}>
                      {n}
                      {m?.r ? <span class="muted" title="Reboot required"> ⟳</span> : null}
                    </td>
                    <td class="v">
                      <ParamInput
                        name={n}
                        value={pending ? edits[n] : params[n].v}
                        meta={m}
                        onEdit={(val) => {
                          if (val === params[n].v) {
                            const e = { ...edits };
                            delete e[n];
                            setEdits(e);
                          } else setEdits({ ...edits, [n]: val });
                        }}
                      />
                      {pending && <div class="muted mono" style={{ fontSize: "11px" }}>vehicle: {+params[n].v.toPrecision(7)}</div>}
                    </td>
                    <td class="desc">
                      {m ? (
                        <>
                          <b style={{ color: "var(--text)" }}>{m.n}</b> — {m.d}
                        </>
                      ) : (
                        <span class="muted"></span>
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          {filtered.length > shown.length && (
            <div class="row" style={{ padding: "10px" }}>
              <span class="muted">
                Showing {shown.length} of {filtered.length}.
              </span>
              <button onClick={() => setShowAll(true)}>Show all</button>
            </div>
          )}
          {!names.length && <div class="empty">Parameters not loaded yet.</div>}
        </div>
      </div>
    </div>
  );
}

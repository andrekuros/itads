import { useEffect, useState } from "preact/hooks";
import { act, current, onEvent, rpc, selected, toast, vrpc } from "../../api";
import { fmtBytes } from "../../util";

interface Entry {
  id: number;
  size: number;
  time_utc: number;
}
interface FileInfo {
  name: string;
  size: number;
  url: string;
}

export function Logs() {
  const v = current.value;
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [dl, setDl] = useState<{ id: number; received: number; size: number; rate: number } | null>(null);
  const [files, setFiles] = useState<{ tlogs: FileInfo[]; logs: FileInfo[]; current_tlog: string | null }>({ tlogs: [], logs: [], current_tlog: null });

  const refreshFiles = () =>
    Promise.all([rpc("logs.files"), rpc("tlog.status").catch(() => ({}))])
      .then(([f, t]) => setFiles({ ...f, current_tlog: t.file ?? null }))
      .catch(() => {});
  useEffect(() => {
    refreshFiles();
    return onEvent((e) => {
      if (e.topic === "logs.progress" && e.sysid === selected.value) setDl(e);
    });
  }, []);

  async function list() {
    setBusy(true);
    const r = await act("Log list", () => vrpc<Entry[]>("logs.list"));
    if (r) setEntries(r);
    setBusy(false);
  }
  async function get(id: number) {
    setDl({ id, received: 0, size: entries?.find((e) => e.id === id)?.size ?? 0, rate: 0 });
    const r = await act("Download", () => rpc<any>("logs.download", { sysid: selected.value, log: id }));
    setDl(null);
    if (r) {
      toast(`Saved ${r.file} (${fmtBytes(r.size)} in ${r.seconds.toFixed(1)} s)`, "ok");
      refreshFiles();
    }
  }

  return (
    <div class="page split">
      <div class="content">
        <h3>On-board logs {v ? `(vehicle ${v.sysid})` : ""}</h3>
        {!v ? (
          <div class="muted">No vehicle connected. On-board logs need a vehicle; the files already downloaded and recorded on this computer are listed alongside and can be opened in <b>Review</b>.</div>
        ) : (
          <>
            <div class="row" style={{ marginBottom: "8px" }}>
              <button class="primary" onClick={list} disabled={busy || !!dl}>List logs</button>
              {dl && <button onClick={() => act("Cancel", () => vrpc("logs.cancel"))}>Cancel download</button>}
              <span class="grow" />
              <button
                class="danger"
                disabled={!!dl}
                onClick={() => {
                  if (confirm("Erase ALL logs on the vehicle? This cannot be undone.")) act("Erase", () => vrpc("logs.erase"), "Erase requested").then(() => setEntries(null));
                }}
              >
                Erase all
              </button>
            </div>
            {dl && (
              <div class="panel">
                Log {dl.id}: {fmtBytes(dl.received)} / {fmtBytes(dl.size)} · {fmtBytes(dl.rate)}/s
                <div class="progress" style={{ marginTop: "6px" }}>
                  <div style={{ width: `${dl.size ? (dl.received / dl.size) * 100 : 0}%` }} />
                </div>
              </div>
            )}
            {entries && (
              <table>
                <thead>
                  <tr>
                    <th>#</th>
                    <th>Date (UTC)</th>
                    <th>Size</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {entries.length === 0 && (
                    <tr>
                      <td colSpan={4} class="muted">No logs on the vehicle.</td>
                    </tr>
                  )}
                  {entries
                    .slice()
                    .reverse()
                    .map((e) => (
                      <tr>
                        <td>{e.id}</td>
                        <td>{e.time_utc ? new Date(e.time_utc * 1000).toISOString().slice(0, 19).replace("T", " ") : "—"}</td>
                        <td>{fmtBytes(e.size)}</td>
                        <td>
                          <button class="small" disabled={!!dl} onClick={() => get(e.id)}>Download</button>
                        </td>
                      </tr>
                    ))}
                </tbody>
              </table>
            )}
            <p class="muted">
              Downloaded logs (.bin / .ulg) open in UAV Log Viewer, MAVExplorer, PlotJuggler or Flight Review — and in rust-sitl's <span class="mono">sysid.py</span>.
            </p>
          </>
        )}
      </div>
      <div class="content" style={{ borderLeft: "1px solid var(--line)" }}>
        <div class="row">
          <h3 class="grow">Files on this ground station</h3>
          <button class="small" onClick={refreshFiles}>Refresh</button>
        </div>
        <h4>Downloaded logs</h4>
        <FileList list={files.logs} />
        <h4>Telemetry logs (.tlog)</h4>
        <FileList list={files.tlogs} current={files.current_tlog} />
      </div>
    </div>
  );
}

function FileList({ list, current }: { list: FileInfo[]; current?: string | null }) {
  if (!list.length) return <div class="muted">None yet.</div>;
  return (
    <table>
      <tbody>
        {list.map((f) => (
          <tr>
            <td class="mono">
              <a href={f.url} download>{f.name}</a> {f.name === current && <span class="pill ok">recording</span>}
            </td>
            <td>{fmtBytes(f.size)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

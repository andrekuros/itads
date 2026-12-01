import { useEffect, useState } from "preact/hooks";
import { act, current, vrpc } from "../../api";
import { NoVehicle } from "../fly/Fly";

interface Row {
  name: string;
  id: number;
  compid: number;
  count: number;
  hz: number;
  fields: any;
}

export function Inspector() {
  const v = current.value;
  const [rows, setRows] = useState<Row[]>([]);
  const [sel, setSel] = useState<string | null>(null);
  const [filter, setFilter] = useState("");
  const [cmd, setCmd] = useState({ command: 512, params: "148,0,0,0,0,0,0" });
  const [rate, setRate] = useState({ msg: 30, hz: 10 });
  const [result, setResult] = useState("");

  useEffect(() => {
    if (!v) return;
    let live = true;
    const poll = async () => {
      try {
        const r = await vrpc<Row[]>("telemetry.inspector");
        if (live) setRows(r);
      } catch {
        /* ignore */
      }
    };
    poll();
    const id = setInterval(poll, 1000);
    return () => {
      live = false;
      clearInterval(id);
    };
  }, [v?.sysid]);

  if (!v) return <NoVehicle />;
  const shown = rows.filter((r) => r.name.toLowerCase().includes(filter.toLowerCase()));
  const s = rows.find((r) => r.name === sel);
  const body = s ? { ...s.fields } : null;
  if (body) delete body.type;

  return (
    <div class="page inspector">
      <div style={{ display: "flex", flexDirection: "column", minHeight: 0, borderRight: "1px solid var(--line)" }}>
        <div style={{ padding: "8px" }}>
          <input placeholder="Filter messages…" value={filter} onInput={(e) => setFilter((e.target as HTMLInputElement).value)} style={{ width: "100%" }} />
        </div>
        <div class="tablewrap">
          <table>
            <thead>
              <tr>
                <th>Message</th>
                <th>ID</th>
                <th>Comp</th>
                <th>Hz</th>
                <th>Count</th>
              </tr>
            </thead>
            <tbody>
              {shown.map((r) => (
                <tr class={sel === r.name ? "sel" : ""} onClick={() => setSel(r.name)} style={{ cursor: "pointer" }}>
                  <td class="mono">{r.name}</td>
                  <td>{r.id}</td>
                  <td>{r.compid}</td>
                  <td>{r.hz.toFixed(1)}</td>
                  <td>{r.count}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
      <div class="content">
        <h3>{s ? `${s.name} (#${s.id})` : "Select a message"}</h3>
        {body && <pre class="fields">{JSON.stringify(body, null, 2)}</pre>}
        <h4>Send COMMAND_LONG</h4>
        <div class="row">
          <label>
            Command <input type="number" value={cmd.command} onInput={(e) => setCmd({ ...cmd, command: +(e.target as HTMLInputElement).value })} />
          </label>
          <label>
            Params 1–7 <input class="mono" style={{ width: "240px" }} value={cmd.params} onInput={(e) => setCmd({ ...cmd, params: (e.target as HTMLInputElement).value })} />
          </label>
          <button
            onClick={async () => {
              const params = cmd.params.split(",").map((x) => (x.trim().toLowerCase() === "nan" ? null : Number(x)));
              const r = await act("Command", () => vrpc("flight.command", { command: cmd.command, params }));
              setResult(r ? `Accepted (${JSON.stringify(r)})` : "Failed — see notification");
            }}
          >
            Send
          </button>
          <span class="muted">{result}</span>
        </div>
        <p class="muted" style={{ fontSize: "12px" }}>Example: 512 with 148 requests AUTOPILOT_VERSION; 246 with 1 reboots.</p>
        <h4>Message rate</h4>
        <div class="row">
          <label>
            Message id <input type="number" value={rate.msg} onInput={(e) => setRate({ ...rate, msg: +(e.target as HTMLInputElement).value })} />
          </label>
          <label>
            Rate <input type="number" value={rate.hz} onInput={(e) => setRate({ ...rate, hz: +(e.target as HTMLInputElement).value })} /> Hz
          </label>
          <button onClick={() => act("Interval", () => vrpc("flight.message_interval", { msg_id: rate.msg, hz: rate.hz }), "Rate set")}>Set (MAV_CMD_SET_MESSAGE_INTERVAL)</button>
        </div>
      </div>
    </div>
  );
}

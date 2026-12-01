// UI part of the battery_guard example plugin. Plain JavaScript, no build step:
// ITA-DS imports this module and calls the default export with its SDK.
export default function activate(itads) {
  function render(el) {
    el.innerHTML = `
      <div class="content">
        <h3>Battery guard <span class="muted mono">example external plugin</span></h3>
        <div class="panel row">
          <label>Threshold <input id="bg-th" type="number" step="0.1" style="width:80px"> V</label>
          <label>Action <select id="bg-act"><option>warn</option><option>rtl</option><option>land</option></select></label>
          <button class="primary" id="bg-save">Save</button>
        </div>
        <table><thead><tr><th>Vehicle</th><th>Voltage</th><th>State</th></tr></thead><tbody id="bg-rows"></tbody></table>
        <p class="muted">Logic in <span class="mono">examples/plugins/battery_guard/main.py</span>; this page in <span class="mono">ui/index.js</span>.</p>
      </div>`;
    const th = el.querySelector("#bg-th"), act = el.querySelector("#bg-act"), rows = el.querySelector("#bg-rows");
    const refresh = async () => {
      const s = await itads.call("battery_guard.status");
      th.value = s.config.threshold; act.value = s.config.action;
    };
    el.querySelector("#bg-save").onclick = async () => {
      try {
        await itads.call("battery_guard.configure", { threshold: Number(th.value), action: act.value });
        itads.toast("Battery guard saved", "ok");
      } catch (e) { itads.toast(e.message, "err"); }
    };
    refresh().catch(() => {});
    // Live: re-render rows whenever telemetry changes (a signal from the SDK).
    const stop = itads.watch(() => itads.state.telemetry.value, (tel) => {
      const limit = Number(th.value || 0);
      rows.innerHTML = Object.entries(tel).map(([id, t]) => {
        const v = t.voltage ?? NaN, low = v < limit;
        return `<tr><td>${id}</td><td class="mono">${isNaN(v) ? "—" : v.toFixed(2) + " V"}</td><td class="${low ? "err" : "ok"}">${low ? "LOW" : "ok"}</td></tr>`;
      }).join("");
    });
    return stop;
  }
  itads.registerPage({ id: "battery_guard", title: "Battery", order: 85, mount: render, plugin: "battery_guard" });
  itads.registerFlyTab({
    id: "battery_guard",
    title: "Battery",
    plugin: "battery_guard",
    mount(el) {
      return itads.watch(() => [itads.state.selected.value, itads.state.telemetry.value], ([sel, tel]) => {
        const t = tel[sel] ?? {};
        el.innerHTML = `<div class="tiles"><div class="tile"><div class="v">${t.voltage?.toFixed(2) ?? "—"}</div><div class="k">volts</div></div>
          <div class="tile"><div class="v">${t.current?.toFixed(1) ?? "—"}</div><div class="k">amps</div></div>
          <div class="tile"><div class="v">${t.mah ?? "—"}</div><div class="k">mAh</div></div>
          <div class="tile"><div class="v">${t.battery_pct ?? "—"}</div><div class="k">%</div></div></div>`;
      });
    },
  });
}

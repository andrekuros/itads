# Writing ITA-DS plugins

There are three kinds of plugin, and you can combine them:

| Kind | Language | Good for | Starts with |
|---|---|---|---|
| **External** | any (Python SDK included) | research logic, lab integrations, quick tools, students | `python3 tools/new_plugin.py my_plugin` |
| **UI** | JavaScript (no build step) | a page in the web app or a tab on the Fly page | `--ui` on the command above |
| **Built-in** | Rust | protocol work, high-rate MAVLink, anything in the core path | `python3 tools/new_plugin.py my_plugin --lang rust` |

Any plugin can call any other plugin's methods, publish and subscribe to events, and send MAVLink. The **Plugins** page in the web app lists every method and lets you try it, with a live event monitor beside it. Use it while you develop.

## 1. An external plugin in Python (5 minutes)

```bash
python3 tools/new_plugin.py lab_marker --ui      # creates ~/itads-data/plugins/lab_marker/
itads tcp:127.0.0.1:5760                         # picks it up, starts it, restarts it if it crashes
curl -X POST localhost:8080/api/v1/call/lab_marker.echo -d '{"text": "hi"}'
```

The folder contains:

```
lab_marker/
  plugin.toml      id, name, command to run, optional ui module
  main.py          the plugin
  ui/index.js      optional UI
```

`main.py`:

```python
import itads

p = itads.Plugin("lab_marker", "Lab marker", description="Marks points of interest")
p.publishes = ["lab_marker.added"]
marks = []

@p.method("Mark the vehicle's current position", sysid="integer: vehicle", label="string: note")
async def mark(sysid: int, label: str = ""):
    t = await p.call("telemetry.get", sysid=sysid)          # call another plugin
    m = {"lat": t["lat"], "lon": t["lon"], "alt": t["alt_rel"], "label": label}
    marks.append(m)
    await p.publish("lab_marker.added", m)                   # tell everyone
    await p.text(sysid, f"Marked {label}")                   # shows in the UI message log
    return m

@p.on("mission.reached")                                     # react to events
async def reached(ev):
    await mark(ev["sysid"], f"waypoint {ev['seq'] + 1}")

p.run()
```

- **Methods** become `lab_marker.mark`. They're callable from the UI, REST, other plugins and scripts, and the API catalogue and OpenAPI pick them up automatically. Raising an exception returns an error to the caller.
- **Handlers** get events as dictionaries with a `topic` key.
- **Inside handlers** you can use `p.call()`, `p.publish()`, `p.text()` and `p.client.send_mavlink({...})`.
- **Testing:** run `python3 main.py` yourself while developing (it connects to `ITADS_URL`, by default `ws://127.0.0.1:8080/api/v1/ws`). Or put the folder in `~/itads-data/plugins/`, or pass `itads --plugins <parent folder>`.

Other languages work too: open the WebSocket, send a `register` message, and answer `call` messages with `result` (see [ARCHITECTURE.md](ARCHITECTURE.md#api)).

## 2. UI plugins

`ui/index.js` is an ES module. ITA-DS imports it and calls its default export with the UI SDK:

```js
export default function activate(itads) {
  itads.registerPage({
    id: "lab_marker", title: "Marks", order: 120,
    mount(el) {                                  // plain DOM; use any framework you like
      el.innerHTML = `<div class="content"><button class="primary" id="m">Mark</button><ul id="l"></ul></div>`;
      el.querySelector("#m").onclick = () => itads.callVehicle("lab_marker.mark", { label: "manual" });
      const off = itads.on("lab_marker.added", (e) => el.querySelector("#l").insertAdjacentHTML("beforeend", `<li>${e.label}</li>`));
      return off;                                // cleanup when the page closes
    },
  });
  itads.registerFlyTab({ id: "marks", title: "Marks", mount(el) { /* small panel on the Fly page */ } });
}
```

| SDK member | Use |
|---|---|
| `itads.call(method, params)` | Call any method; returns a Promise |
| `itads.callVehicle(method, params)` | Same, with the selected vehicle's `sysid` added |
| `itads.on(topic, fn)` | Listen to events; returns an unsubscribe function |
| `itads.watch(getter, fn)` | Run `fn` now and every time reactive state changes |
| `itads.state.{vehicles, selected, telemetry, params, texts, links, plugins, connected}` | Live state (signals: read `.value`) |
| `itads.toast(text, "ok" \| "err")`, `itads.speak(text)` | User feedback |

The app's CSS classes are available: `content`, `panel`, `row`, `tiles`/`tile`, `primary`, `muted`, `ok`, `err`.

The built-in pages (`ui/src/plugins/*`) register themselves the same way, as Preact components. Read them as examples.

## 3. Built-in plugins in Rust

```bash
python3 tools/new_plugin.py rtk_base --lang rust   # plugins/rtk_base, registered in app/
cargo build --release
```

```rust
use itads_sdk::prelude::*;

#[derive(Default)]
pub struct RtkBasePlugin { sats: u8 }

impl Plugin for RtkBasePlugin {
    fn manifest(&self) -> Manifest {
        Manifest::new("rtk_base", "RTK base")
            .describe("…")
            .method(MethodSpec::new("status", "Satellites in view").sysid())
            .publishes(&["rtk_base.status"])
            .subscribe(&["host.vehicle_added"])
            .mavlink(MavFilter::ids(&[24]))   // GPS_RAW_INT only
            .tick(1000)                        // on_tick every second
    }
    fn on_mavlink(&mut self, _ctx: &mut Ctx, f: &MavPacket) {
        if let MavMessage::GPS_RAW_INT(d) = &f.msg { self.sats = d.satellites_visible; }
    }
    fn on_call(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) {
        match method {
            "status" => ctx.ok(reply, json!({"sats": self.sats})),
            _ => ctx.unknown(reply, method),
        }
    }
}
```

Patterns you'll find in the built-in plugins:

| Need | How | See |
|---|---|---|
| Answer later (multi-message protocol) | Keep the `Reply` (it's `Copy`), call `ctx.ok/err` when done | `params`, `mission`, `logs` |
| Call another plugin | `ctx.call("flight.command", params, tag)` → `on_call_result(tag, result)` | `setup` |
| Long job (seconds or minutes) | `tokio::spawn` with `ctx.host.clone()`; `host.call(...).await`, `host.publish`, `host.reply` | `flash` |
| Per-vehicle protocol code | `VehicleCtx::new(ctx, sysid, compid)` with `send`, `publish`, `reply` | `params/src/store.rs` |
| HTTP endpoints | `fn routes(&mut self, host) -> Option<axum::Router>` | `maptiles` |
| Configuration | `[plugin.<id>]` in `itads.toml` → `ctx.config` | `tlog` (`enabled = false`) |
| Files | `ctx.data_dir()` = `<data-dir>/<plugin id>/`, served at `/files/<plugin id>/` | `logs`, `tlog` |

## Conventions

- **Ids** are lowercase with underscores (`battery_guard`). Topics start with your id (`battery_guard.status`). The one shared exception is `vehicle.text`, for messages to the operator.
- **Vehicle methods** take `sysid`, and you declare it with `MethodSpec::sysid()`.
- **Never block a handler.** Answer quickly, or keep the `Reply` and answer when the vehicle responds. Put slow work in a task.
- **Declare** your methods, parameters and published topics in the manifest. That's what the docs, the OpenAPI file and the Plugins page show to other developers.
- **Safety:** a plugin that commands vehicles (arming, modes, motors) should say so in its description, and should check the vehicle state first.

## Testing

- `tests/api_smoke.py`: catalogue, REST, SSE, OpenAPI, an inter-plugin call and an external plugin registered from a script.
- `tests/e2e_ardupilot.py` and `tests/e2e_px4.py`: full flights against SITL through the API.
- `cargo test`: unit tests in the SDK and the plugins.

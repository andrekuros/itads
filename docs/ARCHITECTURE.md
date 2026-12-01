# ITA-DS architecture

ITA-DS (ITA Drone Suite) is a small **host** surrounded by **plugins**. The host does only what everything else needs:

- MAVLink links;
- finding vehicles;
- routing calls, events and MAVLink;
- serving the API.

Every feature is a plugin, including the built-in ones. That covers telemetry, parameters, missions, flying, calibration, logs, tlog, firmware, PX4 events and maps.

```
                         ┌──────────────────────── itads (one process) ───────────────────────────┐
  serial / USB ──┐       │  HOST                                                                    │
  UDP 14550 ─────┼──────►│   links (udp, udpout, tcp, serial, forward) ─► vehicle table (by sysid)   │
  TCP 5760 ──────┘       │   router: calls · events (topics) · MAVLink (filtered per plugin)         │
                         │   API: WebSocket · REST · SSE · OpenAPI · docs · UI · /files · /plugins   │
                         │                                                                          │
                         │  BUILTIN PLUGINS (Rust, one actor each)                                   │
                         │   telemetry params mission flight setup logs tlog flash px4_events maptiles│
                         └───────────────▲───────────────────────────────▲────────────────────────────┘
                                         │ WebSocket / REST / SSE        │ WebSocket (register)
                       ┌─────────────────┴─────────┐        ┌────────────┴─────────────────────────┐
                       │ Web UI (shell + UI plugins)│        │ EXTERNAL PLUGINS (any language)       │
                       │  Fly Plan Setup … Plugins  │        │  plugins/<id>/plugin.toml + main.py   │
                       │  + pages from ext. plugins │        │  started & restarted by the host      │
                       └────────────────────────────┘        └───────────────────────────────────────┘
```

## The three kinds of traffic

| | What | Example |
|---|---|---|
| **Call** | `plugin.method` with JSON params, answered once (ok + result, or error) | `params.set {sysid, name, value}` |
| **Event** | JSON published on a dotted topic, delivered to every subscriber whose pattern matches (`*` = one segment or the rest) | `telemetry.state`, `vehicle.text`, `mission.*` |
| **MAVLink** | decoded frames from vehicles, delivered to plugins that asked for those message ids; messages sent to a vehicle by system id | `MavFilter::ids(&[22])` for PARAM_VALUE |

Calls and events work the same way for:
- built-in plugins;
- external plugins;
- the web UI;
- scripts and other tools.

A plugin can't tell who called it. That is what lets the parts be swapped, extended or driven from outside.

**Plugins connect to each other through calls and events, not through each other's code.**
- `setup` runs every calibration through `flight.command`, which handles acknowledgements and retries.
- `px4_events` publishes `vehicle.text`; `telemetry` keeps the message history.
- The external `battery_guard` listens to `telemetry.state` and calls `flight.action`.

### Well-known topics

| Topic | Payload | Published by |
|---|---|---|
| `host.vehicles` | `[VehicleInfo]` (sysid, autopilot, family, link, mode, armed, online) | host, on change |
| `host.vehicle_added` / `host.vehicle_reconnected` | `VehicleInfo` | host |
| `host.links`, `host.plugins` | lists | host, every second / on change |
| `telemetry.state` | `{sysid, d: {roll, pitch, yaw, lat, lon, alt_rel, voltage, mode, armed, …}}` | telemetry, 10 Hz |
| `telemetry.vehicles` | vehicle summaries plus firmware and the list of selectable modes | telemetry |
| `vehicle.text` | `{sysid, severity (0–7), text, time, source}` | anyone (shared) |
| `<plugin>.<event>` | anything; documented in the plugin's manifest under `publishes` | the plugin |

## How plugins run

- **Each built-in plugin is an actor.** It runs in its own task with one mailbox, and its handlers run one at a time:
  - `on_call`, `on_event`, `on_mavlink`, `on_tick`, `on_call_result`;
  - plugin state needs no locks;
  - a slow plugin can't stall the router.
- **A crash stays inside its plugin.** A panic in a handler is caught and logged, the call gets an error, and the plugin keeps running.
- **Long jobs run as tasks.** Firmware flashing, for example, spawns a task with a `HostHandle`. That task can await calls (`host.call("host.links")`), publish progress, and answer the original call (`host.reply`).
- **External plugins are processes.** The host starts them from `plugin.toml`, passes `ITADS_URL`/`ITADS_TOKEN`, logs their output and restarts them with back-off. Once connected they `register` a manifest. Calls to `<id>.<method>` are then forwarded to them, and their answers are routed back.
- **MAVLink is filtered.** A plugin declares the message ids it wants, so 50 kHz log-download traffic only reaches `logs` and the recorders.
- **The vehicle table is shared** (read-only for plugins): `ctx.vehicle(sysid)` gives the autopilot, family, component, link and mode.
- **Duplicate system ids are caught.** Two live links claiming one system id get a warning, and the second is ignored. This prevents commands going to the wrong vehicle.

## API

| Endpoint | Use |
|---|---|
| `GET /api/v1/ws` (WebSocket) | Everything: `call`, `subscribe`, `publish`, `register`, `result`, `send_mavlink` |
| `POST /api/v1/call/<method>` | One call, JSON body = params → `{ok, result}` / `{ok: false, error}` |
| `GET /api/v1/events?topics=a,b` | Server-Sent Events stream (works with `curl -N`) |
| `GET /api/v1/plugins`, `/methods`, `/vehicles` | Catalogue |
| `GET /api/v1/openapi.json`, `/api/v1/docs` | Generated from the plugins' manifests |
| `GET /files/...` | Data folder: `logs/`, `tlog/` |
| `GET /plugins/<id>/...` | Files of an external plugin (its UI) |
| `GET /tiles/<provider>/z/x/y.png` | Map tiles (added by the `maptiles` plugin) |

WebSocket messages are JSON objects with a `type`:

```jsonc
// client → host
{"type": "call", "id": 7, "method": "flight.arm", "params": {"sysid": 1}}   // id 0 = no reply wanted
{"type": "subscribe", "topics": ["telemetry.state", "mission.*"]}
{"type": "publish", "topic": "mylab.marker", "data": {...}}
{"type": "register", "id": 1, "plugin": {"id": "mylab", "name": "…", "methods": [{"name": "…", "params": [...]}]}}
{"type": "result", "id": 42, "ok": true, "result": {...}}                     // answer to a forwarded call
{"type": "send_mavlink", "id": 3, "sysid": 1, "message": {"type": "VISION_POSITION_ESTIMATE", ...}}
// host → client
{"type": "hello", "product": "ITA-DS", "version": "0.3.0", "plugins": [...]}
{"type": "reply", "id": 7, "ok": true, "result": {...}}
{"type": "event", "topic": "telemetry.state", "data": {...}}
{"type": "call", "id": 42, "method": "status", "params": {}}                  // to an external plugin
```

**Security.** By default the API listens on `127.0.0.1`. With `--http 0.0.0.0:8080` (for tablets), set `--token`: clients that are not on this computer must then send `Authorization: Bearer <token>` or `?token=`.

## Code layout

```
crates/sdk/        itads-sdk: Plugin trait, Manifest, Ctx, HostHandle, Params, MavFilter, modes
crates/host/       itads-host: router, links, plugin runtime, external plugins, API server
plugins/<id>/      one crate per builtin plugin (depends on the SDK only)
app/               the itads binary: host + the list of builtin plugins
ui/src/sdk/        UI plugin SDK (registry, client, signals), exposed to external UI as window.ITADS
ui/src/plugins/    builtin UI plugins (each registers a page)
sdk/python/itads/  Python SDK: Client (scripts, tests) and Plugin (external plugins)
examples/plugins/  battery_guard: Python logic + UI page + Fly tab
tools/             new_plugin.py, gen_api_docs.py, gen_param_meta.py
tests/             e2e_ardupilot.py, e2e_px4.py, api_smoke.py, fake_bootloader.py, mjpeg_test_server.py
```

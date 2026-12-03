# ITA-DS · ITA Drone Suite

A ground station and drone framework for **ArduPilot and PX4**, built around **plugins**. It covers most of what people use in Mission Planner (fly, plan, set up, tune, logs, firmware). On top of that it adds an API and plugin system so researchers and students can extend it without touching the core.

![Two vehicles flying a mission over the ITA campus](docs/img/fly-two-vehicles.png)

```
 vehicles ⇄ links ⇄ HOST (router · vehicle table · API) ⇄ plugins (Rust, built in)
                                    ⇅
              web UI (UI plugins) · external plugins (Python, any language) · REST / SSE / scripts
```

- **One binary.** `itads` contains the host, eleven built-in plugins and the web UI. It runs on Linux, Windows or macOS; on a laptop, a Raspberry Pi or a server; and the UI opens in any browser, including on a tablet.
- **Everything is a plugin**, with the same API whether it is built in, external, the UI or a script:
  - **calls** (`params.set`, `flight.arm`, …);
  - **events** (`telemetry.state`, `vehicle.text`, …);
  - **MAVLink** (filtered by message id).
- **The API documents itself.** WebSocket, REST, Server-Sent Events, `/api/v1/openapi.json` and a docs page are all generated from the plugins' manifests.
- **Easy to extend.**
  - `python3 tools/new_plugin.py my_plugin --ui` gives a working Python plugin with a UI page, which ITA-DS starts and restarts for you.
  - The **Plugins** page in the web app lists every method, lets you call it, and streams live events.

## Built-in plugins

| Plugin | What it does |
|---|---|
| `telemetry` | Live state at 10 Hz, the MAVLink inspector, vehicle messages, firmware version, stream rates |
| `params` | Parameter download (gap filling), confirmed writes, PX4 byte-wise integers |
| `mission` | Mission, geofence and rally lists (ArduPilot's home item hidden), set current waypoint |
| `flight` | Arm, modes, takeoff, reposition, local NED targets, joystick, RC override, and the `flight.command` service (acknowledged, retried) |
| `setup` | Accelerometer (6-position), compass, gyro, baro and airspeed calibration; motor test. All of it goes through `flight.command` |
| `logs` | On-board log list, download (re-requests lost packets) and erase |
| `tlog` | Records all MAVLink traffic (`.tlog`) |
| `flash` | Firmware upload, `.apj`/`.px4`, using the bootloader protocol (board check, CRC verify) |
| `px4_events` | Decodes PX4 events, so you see *why* arming was refused |
| `maptiles` | Offline-capable map tile cache (satellite, streets, topographic) |
| `sim` | **Fly without a drone:** starts simulated vehicles (real ArduCopter firmware + [rust-sitl](https://github.com/andrekuros/rust-sitl) physics) and connects them; included in the Windows downloads. See [docs/SIMULATOR.md](docs/SIMULATOR.md) |

The UI pages:
- **Fly:** HUD, map, local NED view, video, joystick, voice.
- **Plan:** waypoints, survey grid, fence, rally.
- **Setup:** firmware, calibrations, radio, modes, failsafes, battery, motors, indoor.
- **Parameters**, with ArduPilot and PX4 metadata.
- **Tuning.**
- **MAVLink** inspector.
- **Logs.**
- **Review:** graphs of `.bin` and `.ulg` logs.
- **Simulator:** start simulated vehicles, see their 3D view.
- **Plugins:** the developer console.

There's also an example external plugin, `examples/plugins/battery_guard`. It watches voltage, warns, and can command RTL or LAND; it adds a Battery page and a Fly tab.

## Download and run

Get the latest build from [Releases](https://github.com/andrekuros/itads/releases/latest). Nothing to install, no Rust or Node needed.

| You have | Download | Then |
|---|---|---|
| Windows 10/11 | `ITA-DS_x.y.z_x64-setup.exe` (installer) or `itads-desktop-x.y.z-windows-x64.zip` (portable app) | Run it. ITA-DS opens in its own window |
| macOS (Apple silicon / Intel) | `ITA-DS_x.y.z_aarch64.dmg` / `ITA-DS_x.y.z_x64.dmg` | Drag to Applications. First launch: right-click → Open |
| Linux | `.AppImage`, `.deb` or `.rpm` | Run it |
| Raspberry Pi / headless / field laptop | `itads-x.y.z-<platform>` archive | Unpack, run `start-itads.sh` (or `ITA-DS.bat` / `ITA-DS.command`); the UI opens in the browser, and tablets on the network can use it too |

The desktop app and the portable server are the same program: the window is just a built-in view of the local server, so the API, plugins and the browser UI at `http://127.0.0.1:8080` work the same way in both. Builds are not code-signed yet, so Windows SmartScreen and macOS Gatekeeper ask for confirmation the first time. See [docs/releases/RELEASE_NOTES.md](docs/releases/RELEASE_NOTES.md).

**Making a release (maintainers):** push a tag `vX.Y.Z`, or run *Actions → Release → Run workflow*. GitHub Actions builds every download above and attaches it to the release.

## Quick start (from source)

```bash
./build.sh                                   # UI (npm) + cargo build --release
target/release/itads                         # UDP 14550, UI at http://127.0.0.1:8080
target/release/itads serial:/dev/ttyACM0:115200
target/release/itads tcp:127.0.0.1:5760 --plugins examples/plugins      # SITL + example plugin
target/release/itads --http 0.0.0.0:8080 --token secret                   # tablets on the network
```

Settings can also go in `itads.toml`; see `itads.example.toml`. Data (logs, tlogs, map cache, your plugins) lives in `~/itads-data/`.

```bash
curl -X POST localhost:8080/api/v1/call/telemetry.vehicles
curl -X POST localhost:8080/api/v1/call/flight.arm -d '{"sysid": 1}'
curl -N "localhost:8080/api/v1/events?topics=telemetry.state,vehicle.text"
```

```python
import asyncio, sys; sys.path.insert(0, "sdk/python"); import itads

async def main():
    async with itads.connect() as gs:
        print(await gs.call("params.get", sysid=1))
        async for ev in gs.events("vehicle.text"):
            print(ev["text"])

asyncio.run(main())
```

## Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): host, plugins, calls, events, the MAVLink routing, the API protocol, security and the code layout.
- [docs/PLUGINS.md](docs/PLUGINS.md): how to write Python, UI and Rust plugins, with patterns and conventions.
- [docs/API.md](docs/API.md): every method and topic (generated by `tools/gen_api_docs.py`; also live at `/api/v1/docs`).

## Verified

Everything below was tested on this architecture (v0.3), against real autopilot firmware in simulation:

- **ArduPilot master SITL** (`tests/e2e_ardupilot.py`) runs parameters, mission/fence/rally round trips, GUIDED takeoff, reposition, an AUTO mission, LAND and a log download.
- **PX4 main SIH** (`tests/e2e_px4.py`) runs a mission, arm from HOLD, takeoff, reposition, AUTO, RETURN and landing, with PX4 events decoded.
- **The API** (`tests/api_smoke.py`) covers 12 plugins and 45 methods (OpenAPI paths match), REST success and error paths, SSE, the setup → flight call, and an external plugin registered from a script and called over REST.
- **The external plugin** `battery_guard` saw the voltage drop below its threshold in flight, warned, and commanded RTL through `flight.action`. The vehicle came home and landed.
- **Firmware flashing** was tested against an emulated bootloader (`tests/fake_bootloader.py`). It refused the wrong board; with the right one the image was byte-identical and the CRC verified.
- **The template generator** produced a Python plugin (with UI) that loaded and answered over REST, and a Rust plugin that compiled.

Not yet verified:
- flashing on a real board;
- WebRTC video against a live server.

Earlier ArduPilot and PX4 runs also confirmed two-vehicle operation, the duplicate-sysid guard and log download.

## Licence

To be decided by the project owner. ITA-DS uses the MIT/Apache `mavlink` crate and contains no Mission Planner code. The bundled parameter and event descriptions come from ArduPilot (GPLv3) and PX4 (BSD-3).

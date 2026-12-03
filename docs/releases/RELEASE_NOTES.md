## ITA-DS — ITA Drone Suite

Ground station and plugin framework for **ArduPilot** and **PX4**.

### New in 0.4: fly without a drone
The new **Simulator** tab starts simulated vehicles: the **real ArduCopter firmware** with [rust-sitl](https://github.com/andrekuros/rust-sitl) physics. ITA-DS connects to them automatically, so everything works without hardware: Fly, Plan, Setup, Parameters, Tuning and Logs.
- **Windows: nothing else to install.** The simulator is included in the Windows downloads, with no WSL and no compiler needed.
- Quadcopter or indoor 18650 quad (GPS or optical flow); several vehicles at once for swarm work; 1×–10× speed; a 3D view of the physics.
- The same simulator is available from scripts and plugins (`sim.start`, `sim.stop`); see `docs/SIMULATOR.md`.
- Tested on Windows by CI: two vehicles take off, hold altitude and land.

On macOS and Linux, point ITA-DS at a rust-sitl build (see `docs/SIMULATOR.md`).

### Which file do I download?

| You want | Download |
|---|---|
| **Desktop app** (window, Start menu / Dock icon) | Windows: `ITA-DS_*_x64-setup.exe` (or `.msi`) · macOS: `ITA-DS_*_aarch64.dmg` (Apple Silicon) or `_x64.dmg` (Intel) · Linux: `.AppImage` or `.deb` |
| **Portable / server** (no install, opens in your browser, works on a Raspberry Pi) | `itads-*-windows-x64.zip`, `itads-*-macos-arm64.tar.gz`, `itads-*-macos-x64.tar.gz`, `itads-*-linux-x64.tar.gz`, `itads-*-linux-arm64.tar.gz` (Raspberry Pi 4/5, 64-bit OS) |

Portable: unzip, double-click `ITA-DS.bat` (Windows) / `ITA-DS.command` (macOS) or run `./start-itads.sh` (Linux); `QUICKSTART.txt` explains the rest.

**First run:** Windows SmartScreen → "More info" → "Run anyway"; macOS → right-click → Open (the builds are not code-signed yet). Allow the firewall prompt if you use UDP telemetry or tablets.

### What's inside
Fly (HUD, map, local NED view, video, joystick) · Plan (waypoints, survey, fence, rally) · Setup (firmware, calibrations, radio, modes, failsafes, battery, motor test) · Parameters · Tuning · MAVLink inspector · Logs and log review (.bin/.ulg) · Simulator · Plugins (developer console) — plus the plugin API (WebSocket, REST, SSE, OpenAPI) and the Python SDK. See the README and `docs/`.

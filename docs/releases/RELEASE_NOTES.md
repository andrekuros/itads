## ITA-DS — ITA Drone Suite

Ground station and plugin framework for **ArduPilot** and **PX4**.

### Which file do I download?

| You want | Download |
|---|---|
| **Desktop app** (window, Start menu / Dock icon) | Windows: `ITA-DS_*_x64-setup.exe` or `.msi` · macOS: `ITA-DS_*_aarch64.dmg` (Apple Silicon) or `_x64.dmg` (Intel) · Linux: `.AppImage` or `.deb` |
| **Portable / server** (no install, opens in your browser, works on a Raspberry Pi) | `itads-*-windows-x64.zip`, `itads-*-macos-arm64.tar.gz`, `itads-*-macos-x64.tar.gz`, `itads-*-linux-x64.tar.gz`, `itads-*-linux-arm64.tar.gz` (Raspberry Pi 4/5, 64-bit OS) |

Portable: unzip, double-click `ITA-DS.bat` (Windows) / `ITA-DS.command` (macOS) or run `./start-itads.sh` (Linux); `QUICKSTART.txt` explains the rest.

**First run:** Windows SmartScreen → "More info" → "Run anyway"; macOS → right-click → Open (the builds are not code-signed yet). Allow the firewall prompt if you use UDP telemetry or tablets.

### What's inside
Fly (HUD, map, local NED view, video, joystick) · Plan (waypoints, survey, fence, rally) · Setup (firmware, calibrations, radio, modes, failsafes, battery, motor test) · Parameters · Tuning · MAVLink inspector · Logs and log review (.bin/.ulg) · Plugins (developer console) — plus the plugin API (WebSocket, REST, SSE, OpenAPI) and the Python SDK. See the README and `docs/`.

#!/usr/bin/env python3
"""Builds a ready-to-use ITA-DS download from a compiled binary.

  python3 tools/package.py --binary target/release/itads --platform linux-x64 [--version 0.3.0] [--out dist]

Produces dist/itads-<version>-<platform>.zip (Windows) or .tar.gz, containing:
  itads(.exe)            the ground station (web UI embedded)
  ITA-DS.bat | ITA-DS.command | start-itads.sh   double-click / one-command start
  QUICKSTART.txt         first steps
  itads.example.toml     configuration template
  examples/plugins/      battery_guard example plugin (Python)
  sdk/python/itads/      Python SDK for scripts and plugins
  tools/new_plugin.py    plugin template generator
  docs/                  architecture, plugins and API guides
  simulator/             (with --simulator) rust-sitl: real ArduCopter firmware +
                         Rust physics, started from the Simulator page
"""
import argparse
import os
import shutil
import stat
import sys
import tarfile
import tomllib
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

QUICKSTART = """ITA-DS {version} - ITA Drone Suite
Ground station for ArduPilot and PX4.  https://github.com/andrekuros/itads

START
  {start}
  Your browser opens at http://127.0.0.1:8080 (open it yourself if it does not).
  Keep the window open while you use ITA-DS; close it to stop.

CONNECT A VEHICLE
  - USB / telemetry radio: in the web app, click "Links" (top right),
    choose Serial, pick the port and baud (USB: 115200, SiK radio: 57600).
  - Simulator (SITL) or MAVProxy: nothing to do, ITA-DS listens on UDP 14550.
    ArduPilot SITL on TCP:  {exe} tcp:127.0.0.1:5760
  - From the command line:  {exe} serial:{port}:115200

USE IT FROM A TABLET OR ANOTHER PC (same network)
  {exe} --http 0.0.0.0:8080 --token CHOOSE-A-SECRET
  then open http://<this-computer-ip>:8080/?token=CHOOSE-A-SECRET

DATA
  Logs, telemetry logs (.tlog), map cache and your plugins: {data}
  Settings: copy itads.example.toml to itads.toml next to the program.

{sim}PLUGINS AND API (for developers)
  - Web app -> "Plugins" tab: every method, try-it console, live events.
  - API docs: http://127.0.0.1:8080/api/v1/docs
  - Example plugin (needs Python 3 and `pip install websockets`):
      {exe} --plugins examples/plugins
  - New plugin:  python3 tools/new_plugin.py my_plugin --ui
  - Guides in docs/ (ARCHITECTURE.md, PLUGINS.md, API.md).
{extra}
"""

EXTRA = {
    "windows": """
WINDOWS NOTES
  - If SmartScreen warns about an unknown publisher: "More info" -> "Run anyway".
  - Allow ITA-DS through the firewall when asked (needed for UDP telemetry and tablets).
  - Python plugins: install Python 3 from python.org; if "python3" is not found,
    edit plugin.toml and use "python" or "py" as the command.
""",
    "macos": """
MACOS NOTES
  - The first time, right-click ITA-DS.command -> Open -> Open (the program is not
    notarised yet). Or in Terminal:  xattr -dr com.apple.quarantine <this folder>
  - Serial ports look like /dev/cu.usbmodem*.
""",
    "linux": """
LINUX NOTES
  - Serial access: add yourself to the dialout group once:
      sudo usermod -aG dialout $USER     (log out and in again)
  - Run as a service (e.g. Raspberry Pi in the field case): see extras/itads.service.
  - On a headless computer use --no-browser.
""",
}

SIM_TEXT = """FLY WITHOUT A DRONE (simulator included)
  Web app -> "Simulator" tab -> Start vehicle. It runs the real ArduCopter
  firmware with rust-sitl physics; every page works with it. Wait for GPS
  (about 30 s), then on Fly: GUIDED, Arm, Takeoff. Start several for swarms.
  Allow the firewall prompt for ArduCopter.elf.exe (it talks to 127.0.0.1 only).
  The simulator lives in simulator\\ (GPLv3, ArduPilot + rust-sitl).

"""

SERVICE = """# systemd service for ITA-DS (e.g. on a Raspberry Pi).
# 1. Copy this folder to /opt/itads  2. Edit User= and the links below
# 3. sudo cp extras/itads.service /etc/systemd/system/ && sudo systemctl enable --now itads
[Unit]
Description=ITA-DS ground station
After=network-online.target

[Service]
User=pi
WorkingDirectory=/opt/itads
ExecStart=/opt/itads/itads --no-browser --http 0.0.0.0:8080 --token CHANGE-ME serial:/dev/ttyACM0:115200
Restart=on-failure

[Install]
WantedBy=multi-user.target
"""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True)
    ap.add_argument("--platform", required=True, help="windows-x64, macos-arm64, macos-x64, linux-x64, linux-arm64")
    ap.add_argument("--version", default=None)
    ap.add_argument("--out", default=os.path.join(ROOT, "dist"))
    ap.add_argument("--simulator", help="unpacked rust-sitl package to ship as simulator/ (Windows)")
    a = ap.parse_args()
    version = a.version or tomllib.load(open(os.path.join(ROOT, "Cargo.toml"), "rb"))["workspace"]["package"]["version"]
    version = version.lstrip("v")
    osname = a.platform.split("-")[0]
    exe = "itads.exe" if osname == "windows" else "itads"
    name = f"itads-{version}-{a.platform}"
    d = os.path.join(a.out, name)
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d)

    shutil.copy2(a.binary, os.path.join(d, exe))
    if osname != "windows":
        os.chmod(os.path.join(d, exe), 0o755)

    def write(rel, text, executable=False, crlf=False):
        p = os.path.join(d, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w", newline="\r\n" if crlf else "\n") as f:
            f.write(text)
        if executable:
            os.chmod(p, os.stat(p).st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)

    if osname == "windows":
        write("ITA-DS.bat", '@echo off\ntitle ITA-DS\ncd /d "%~dp0"\nitads.exe %*\necho.\necho ITA-DS stopped.\npause\n', crlf=True)
        start, port, data = "Double-click ITA-DS.bat", "COM3", r"C:\Users\<you>\itads-data"
    elif osname == "macos":
        write("ITA-DS.command", '#!/bin/bash\ncd "$(dirname "$0")"\n./itads "$@"\n', executable=True)
        start, port, data = "Double-click ITA-DS.command", "/dev/cu.usbmodem1101", "~/itads-data"
    else:
        write("start-itads.sh", '#!/bin/sh\ncd "$(dirname "$0")"\nexec ./itads "$@"\n', executable=True)
        write("extras/itads.service", SERVICE)
        start, port, data = "Run ./start-itads.sh (or ./itads)", "/dev/ttyACM0", "~/itads-data"
    sim = ""
    if a.simulator:
        src = a.simulator
        # accept the zip's top folder or its parent
        if not os.path.isdir(os.path.join(src, "ardupilot")) and len(os.listdir(src)) == 1:
            src = os.path.join(src, os.listdir(src)[0])
        assert os.path.isdir(os.path.join(src, "ardupilot")), f"{a.simulator} is not a rust-sitl package"
        shutil.copytree(src, os.path.join(d, "simulator"), ignore=shutil.ignore_patterns("*.bat", "README-Windows.txt"))
        sim = SIM_TEXT
    write("QUICKSTART.txt", QUICKSTART.format(version=version, start=start, exe=("itads.exe" if osname == "windows" else "./itads"), port=port, data=data, extra=EXTRA[osname], sim=sim), crlf=osname == "windows")

    for rel in ["README.md", "itads.example.toml", "docs/ARCHITECTURE.md", "docs/PLUGINS.md", "docs/API.md", "tools/new_plugin.py"]:
        os.makedirs(os.path.dirname(os.path.join(d, rel)) or d, exist_ok=True)
        shutil.copy2(os.path.join(ROOT, rel), os.path.join(d, rel))
    ign = shutil.ignore_patterns("__pycache__", "*.pyc")
    shutil.copytree(os.path.join(ROOT, "examples"), os.path.join(d, "examples"), ignore=ign)
    shutil.copytree(os.path.join(ROOT, "sdk"), os.path.join(d, "sdk"), ignore=ign)

    os.makedirs(a.out, exist_ok=True)
    if osname == "windows":
        archive = os.path.join(a.out, name + ".zip")
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
            for base, _, files in os.walk(d):
                for f in files:
                    full = os.path.join(base, f)
                    z.write(full, os.path.relpath(full, a.out))
    else:
        archive = os.path.join(a.out, name + ".tar.gz")
        with tarfile.open(archive, "w:gz") as t:
            t.add(d, arcname=name)  # keeps the executable bits
    print(f"{archive} ({os.path.getsize(archive) // 1024} KiB)")
    gh = os.environ.get("GITHUB_OUTPUT")
    if gh:
        with open(gh, "a") as f:
            f.write(f"archive={archive}\n")


if __name__ == "__main__":
    sys.exit(main())

"""Battery guard — example ITA-DS plugin (Python).

Watches every vehicle's battery voltage. Below the threshold for a few
seconds while armed, it warns in the message log and (optionally) commands
RTL or LAND through the flight plugin. Shows the whole plugin API:
methods, event handlers, calling other plugins, publishing, and a UI page.
"""
import os
import sys
import time

try:
    import itads
except ImportError:  # running from the repository: use the bundled SDK
    sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "..", "..", "sdk", "python"))
    import itads

p = itads.Plugin("battery_guard", "Battery guard", description="Warns and returns home on low battery voltage", version="1.0.0")
p.publishes = ["battery_guard.status"]

config = {"threshold": 10.5, "action": "warn", "hold_s": 3.0}  # action: warn | rtl | land
low_since: dict[int, float] = {}
triggered: set[int] = set()
last: dict[int, dict] = {}


@p.method("Current settings and the latest reading per vehicle")
async def status():
    return {"config": config, "vehicles": last, "triggered": sorted(triggered)}


@p.method("Change settings", threshold="number: volts", action="string: warn | rtl | land", hold_s="number: seconds below threshold before acting")
async def configure(threshold: float | None = None, action: str | None = None, hold_s: float | None = None):
    if action is not None and action not in ("warn", "rtl", "land"):
        raise ValueError("action must be warn, rtl or land")
    for k, v in (("threshold", threshold), ("action", action), ("hold_s", hold_s)):
        if v is not None:
            config[k] = v
    triggered.clear()
    await p.publish("battery_guard.status", await status())
    return config


@p.on("telemetry.state")
async def on_state(ev):
    sysid, d = ev["sysid"], ev["d"]
    volts = d.get("voltage")
    if volts is None:
        return
    now = time.time()
    low = volts < config["threshold"]
    last[sysid] = {"voltage": volts, "low": low, "armed": d.get("armed", False)}
    if not (low and d.get("armed")):
        low_since.pop(sysid, None)
        return
    low_since.setdefault(sysid, now)
    if now - low_since[sysid] < config["hold_s"] or sysid in triggered:
        return
    triggered.add(sysid)
    await p.text(sysid, f"Battery guard: {volts:.2f} V below {config['threshold']:.2f} V", severity=2)
    if config["action"] in ("rtl", "land"):
        try:
            await p.call("flight.action", sysid=sysid, action=config["action"])
            await p.text(sysid, f"Battery guard: {config['action'].upper()} commanded", severity=4)
        except itads.CallError as e:
            await p.text(sysid, f"Battery guard: could not command {config['action']}: {e}", severity=3)
    await p.publish("battery_guard.status", await status())


if __name__ == "__main__":
    p.run()

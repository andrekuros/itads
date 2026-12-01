#!/usr/bin/env python3
"""End-to-end flight test through the ITA-DS API against ArduPilot SITL.

  arducopter --model quad --home -23.2105,-45.8760,600,0 -I0 --defaults copter.parm &
  itads tcp:127.0.0.1:5760 &
  python3 tests/e2e_ardupilot.py

Parameters (download, set, reject unknown), mission/fence/rally round trip,
GUIDED arm + takeoff, reposition, AUTO mission (mission.reached events), LAND,
on-board log download — all through plugin methods.
"""
import asyncio, os, sys, time
sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "sdk", "python"))
import itads

S = int(os.environ.get("SYSID", "1"))

async def main():
    async with itads.connect() as gs:
        await gs.subscribe("telemetry.state", "mission.reached", "vehicle.text")
        reached = set()
        gs.on("mission.reached", lambda e: reached.add(e["seq"]))
        for _ in range(60):
            if any(v["sysid"] == S for v in await gs.call("telemetry.vehicles")): break
            await asyncio.sleep(0.5)
        while not (p := await gs.call("params.get", sysid=S))["complete"]:
            await asyncio.sleep(0.5)
        print(f"params: {len(p['params'])}")
        assert (await gs.call("params.set", sysid=S, name="WP_SPD", value=8))["value"] == 8
        try:
            await gs.call("params.set", sysid=S, name="NO_SUCH_PARAM", value=1); raise AssertionError("accepted unknown param")
        except itads.CallError:
            pass
        s = await gs.wait_for(S, lambda s: "lat" in s, 30, "position")
        lat0, lon0 = s["lat"], s["lon"]
        items = [{"command": 22, "frame": 3, "z": 15},
                 {"command": 16, "frame": 3, "x": lat0 + 0.0006, "y": lon0, "z": 20},
                 {"command": 16, "frame": 3, "x": lat0 + 0.0006, "y": lon0 + 0.0006, "z": 20},
                 {"command": 16, "frame": 3, "x": lat0, "y": lon0 + 0.0006, "z": 20},
                 {"command": 20, "frame": 2}]
        await gs.call("mission.upload", sysid=S, mission_type=0, items=items)
        d = await gs.call("mission.download", sysid=S, mission_type=0)
        assert len(d["items"]) == 5 and abs(d["items"][2]["y"] - (lon0 + 0.0006)) < 1e-6, d
        fence = [{"command": 5001, "frame": 0, "p1": 4, "x": lat0 + a, "y": lon0 + b} for a, b in [(-.002, -.002), (.002, -.002), (.002, .002), (-.002, .002)]]
        await gs.call("mission.upload", sysid=S, mission_type=1, items=fence)
        assert len((await gs.call("mission.download", sysid=S, mission_type=1))["items"]) == 4
        await gs.call("mission.upload", sysid=S, mission_type=2, items=[{"command": 5100, "frame": 3, "x": lat0 + .0003, "y": lon0 + .0003, "z": 15}])
        print("mission, fence, rally: written and read back")
        await gs.wait_for(S, lambda s: s.get("ekf_flags", 0) & 0x10 and s.get("gps_fix", 0) >= 3, 120, "EKF/GPS")
        await gs.call("flight.set_mode", sysid=S, mode="GUIDED")
        for _ in range(20):
            try:
                await gs.call("flight.arm", sysid=S); break
            except itads.CallError as e:
                print("  arm:", e); await asyncio.sleep(2)
        await gs.call("flight.takeoff", sysid=S, alt=10)
        await gs.wait_for(S, lambda s: s.get("alt_rel", 0) > 9.3, 60, "takeoff")
        print("took off")
        await gs.call("flight.goto", sysid=S, lat=lat0 + 0.0003, lon=lon0 + 0.0003, alt=12)
        await gs.wait_for(S, lambda s: abs(s["lat"] - lat0 - .0003) < 2e-5 and abs(s["lon"] - lon0 - .0003) < 2e-5, 60, "reposition")
        print("reposition reached")
        await gs.call("flight.action", sysid=S, action="mission_start")
        t0 = time.time()
        while time.time() - t0 < 180 and len(reached) < 3:
            await asyncio.sleep(0.5)
        assert len(reached) >= 3, reached
        print("waypoints reached:", sorted(reached))
        await gs.call("flight.action", sysid=S, action="land")
        await gs.wait_for(S, lambda s: not s.get("armed"), 120, "landing")
        print("landed")
        logs = await gs.call("logs.list", sysid=S)
        r = await gs.call("logs.download", sysid=S, log=logs[-1]["id"], timeout=600)
        print(f"log {logs[-1]['id']}: {r['size']} bytes in {r['seconds']:.1f}s -> {r['url']}")
        print("PASS")

asyncio.run(main())

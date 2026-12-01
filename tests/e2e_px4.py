#!/usr/bin/env python3
"""PX4 SITL end-to-end test (built-in SIH simulator, no Gazebo):

  make px4_sitl_default sihsim_quadx      # sends MAVLink to UDP 14550
  itads &                                 # default link udp:0.0.0.0:14550
  python3 tests/e2e_px4.py

Mission upload, arm from HOLD (PX4 refuses manual modes without RC), takeoff,
reposition (AMSL), AUTO mission, RETURN, landing and auto-disarm; PX4 events
decoded into vehicle.text.
"""
import asyncio, os, sys, time
sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "sdk", "python"))
import itads

S = int(os.environ.get("SYSID", "1"))

async def main():
    async with itads.connect() as gs:
        await gs.subscribe("telemetry.state", "mission.reached", "vehicle.text")
        reached, texts = set(), []
        gs.on("mission.reached", lambda e: reached.add(e["seq"]))
        gs.on("vehicle.text", lambda e: texts.append((e.get("source"), e["text"])))
        v = [x for x in await gs.call("telemetry.vehicles") if x["sysid"] == S][0]
        assert v["autopilot"] == "px4", v
        s = await gs.wait_for(S, lambda s: s.get("lat") is not None and s.get("gps_fix", 0) >= 3, 60, "GPS")
        lat0, lon0 = s["lat"], s["lon"]
        items = [{"command": 22, "frame": 3, "x": lat0, "y": lon0, "z": 15},
                 {"command": 16, "frame": 3, "x": lat0 + 0.0005, "y": lon0, "z": 20},
                 {"command": 16, "frame": 3, "x": lat0 + 0.0005, "y": lon0 + 0.0006, "z": 20},
                 {"command": 20, "frame": 2}]
        await gs.call("mission.upload", sysid=S, mission_type=0, items=items)
        assert len((await gs.call("mission.download", sysid=S))["items"]) == 4
        print("mission written and read back")
        await gs.call("flight.set_mode", sysid=S, mode="HOLD")
        for _ in range(15):
            try:
                await gs.call("flight.arm", sysid=S); break
            except itads.CallError as e:
                print("  arm:", e); await asyncio.sleep(2)
        await gs.call("flight.takeoff", sysid=S, alt=8)
        await gs.wait_for(S, lambda s: s.get("alt_rel", 0) > 7.3, 40, "takeoff")
        print("took off")
        await gs.call("flight.goto", sysid=S, lat=lat0 + 0.0003, lon=lon0 + 0.0002, alt=12)
        await gs.wait_for(S, lambda s: abs(s["lat"] - lat0 - 0.0003) < 2e-5 and abs(s["lon"] - lon0 - 0.0002) < 2e-5, 40, "reposition")
        print("reposition reached")
        await gs.call("flight.action", sysid=S, action="mission_start")
        t0 = time.time()
        while time.time() - t0 < 120 and gs.state[S].get("mode") not in ("RETURN", "LAND"):
            await asyncio.sleep(0.5)
        print("mission done, mode", gs.state[S].get("mode"), "reached", sorted(reached))
        await gs.wait_for(S, lambda s: not s.get("armed"), 150, "landing")
        print("landed and disarmed")
        ev = [t for src, t in texts if src == "px4_events"]
        print("PX4 events decoded:", len(ev), ev[:3])
        print("PASS")

asyncio.run(main())

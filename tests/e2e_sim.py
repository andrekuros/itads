#!/usr/bin/env python3
"""End to end with the built-in simulator (works on Windows, Linux, macOS).

ITA-DS starts two simulated vehicles through the `sim` plugin (real ArduCopter
firmware + rust-sitl physics), connects them, and flies both: GUIDED, arm,
take off to different heights, check the altitude, land, stop.

  itads --data-dir <dir-with-sim/rust-sitl-*>   (or ITADS_SIM_DIR=<package>)
  python3 tests/e2e_sim.py [--vehicles 2]
"""
import argparse, json, os, sys, time, urllib.request

BASE = os.environ.get("ITADS_HTTP", "http://127.0.0.1:8080")


def call(method, body=None, ok=True):
    req = urllib.request.Request(f"{BASE}/api/v1/call/{method}", data=json.dumps(body or {}).encode(),
                                 headers={"Content-Type": "application/json"})
    try:
        r = json.loads(urllib.request.urlopen(req, timeout=30).read())
    except urllib.error.HTTPError as e:
        r = json.loads(e.read())
    if ok and not r.get("ok"):
        raise RuntimeError(f"{method}: {r.get('error')}")
    return r.get("result")


def wait(what, fn, timeout):
    t0 = time.time()
    while time.time() - t0 < timeout:
        try:
            v = fn()
            if v:
                return v
        except Exception:
            pass
        time.sleep(1)
    raise TimeoutError(f"timed out waiting for {what}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--vehicles", type=int, default=2)
    a = ap.parse_args()

    st = wait("ITA-DS", lambda: call("sim.status"), 60)
    if not st["available"]:
        sys.exit(f"FAIL: simulator not available: {st['problem']}")
    print("simulator:", st["folder"])

    sims = [call("sim.start", {"model": "quad" if i % 2 == 0 else "indoor"}) for i in range(a.vehicles)]
    ids = [s["sysid"] for s in sims]
    print("started:", [(s["sysid"], s["model"], s["mavlink"]) for s in sims])
    try:
        def online():
            vs = {v["sysid"]: v for v in call("telemetry.vehicles")}
            return all(i in vs and vs[i].get("online") for i in ids)
        wait("vehicles online", online, 120)
        print("vehicles online:", ids)

        def gps_ready(i):
            texts = " ".join(t.get("text", "") for t in (call("telemetry.texts", {"sysid": i}) or []))
            return "is using GPS" in texts
        for i in ids:
            wait(f"GPS on vehicle {i}", lambda i=i: gps_ready(i), 180)
        print("EKF using GPS on all")

        def armed(i):
            call("flight.arm", {"sysid": i}, ok=False)
            time.sleep(1)
            return call("telemetry.get", {"sysid": i}).get("armed")

        targets = {i: 2.0 + 2 * n for n, i in enumerate(ids)}
        for i in ids:
            call("flight.set_mode", {"sysid": i, "mode": "GUIDED"})
            wait(f"arm {i}", lambda i=i: armed(i), 60)
            call("flight.takeoff", {"sysid": i, "alt": targets[i]})

        def at_alt(i):
            alt = call("telemetry.get", {"sysid": i}).get("alt_rel") or 0
            return abs(alt - targets[i]) < 0.3 and alt
        for i in ids:
            alt = wait(f"altitude on {i}", lambda i=i: at_alt(i), 90)
            print(f"vehicle {i}: {alt:.2f} m (target {targets[i]:.1f})")

        for i in ids:
            call("flight.set_mode", {"sysid": i, "mode": "LAND"})
        for i in ids:
            wait(f"landed {i}", lambda i=i: not call("telemetry.get", {"sysid": i}).get("armed"), 120)
        print("landed and disarmed")
    finally:
        call("sim.stop_all", ok=False)
    left = call("host.links")
    assert not any("576" in l["label"] or "577" in l["label"] for l in left), left
    print("PASS")


if __name__ == "__main__":
    main()

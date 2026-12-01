#!/usr/bin/env python3
"""API smoke test: plugin catalogue, REST call, SSE stream, OpenAPI, docs page,
inter-plugin call (setup -> flight.command), external plugin registration."""
import asyncio, json, os, sys, urllib.request
sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "sdk", "python"))
import itads

BASE = os.environ.get("ITADS_HTTP", "http://127.0.0.1:8080")

def get(path):
    return urllib.request.urlopen(BASE + path, timeout=10).read()

def post(method, body):
    req = urllib.request.Request(f"{BASE}/api/v1/call/{method}", data=json.dumps(body).encode(), headers={"Content-Type": "application/json"})
    try:
        return json.loads(urllib.request.urlopen(req, timeout=30).read())
    except urllib.error.HTTPError as e:
        return json.loads(e.read())

async def main():
    plugins = json.loads(get("/api/v1/plugins"))
    ids = sorted(p["id"] for p in plugins)
    print("plugins:", ids)
    methods = json.loads(get("/api/v1/methods"))
    print("methods:", len(methods))
    oa = json.loads(get("/api/v1/openapi.json"))
    print("openapi paths:", len(oa["paths"]))
    assert len(oa["paths"]) == len(methods)
    assert b"ITA-DS API" in get("/api/v1/docs")
    r = post("host.info", {}); print("REST host.info:", r["result"]["product"], r["result"]["version"])
    r = post("params.set", {"sysid": 1, "name": "NOPE", "value": 1}); print("REST error path:", r)
    assert not r["ok"]
    r = post("nosuch.thing", {}); assert not r["ok"]; print("unknown plugin:", r["error"])
    # inter-plugin: setup -> flight.command -> vehicle ack
    r = post("setup.calibrate", {"sysid": 1, "kind": "gyro"}); print("setup.calibrate (via flight.command):", r)
    # SSE: read a few events with plain HTTP
    resp = urllib.request.urlopen(BASE + "/api/v1/events?topics=telemetry.state", timeout=10)
    n = 0
    for line in resp:
        if line.startswith(b"data:"):
            ev = json.loads(line[5:]); n += 1
            if n == 3: break
    print("SSE events received:", n, "topic", ev["topic"])
    # External plugin registered from this script, called over REST
    p = itads.Plugin("smoke", "Smoke test plugin", description="registered by api_smoke.py")
    @p.method("Adds two numbers", a="number: first", b="number: second")
    async def add(a: float, b: float):
        return {"sum": a + b, "vehicles": len(await p.call("telemetry.vehicles"))}
    task = asyncio.create_task(p.serve())
    for _ in range(50):
        await asyncio.sleep(0.1)
        if any(x["id"] == "smoke" for x in json.loads(get("/api/v1/plugins"))): break
    r = await asyncio.to_thread(post, "smoke.add", {"a": 2, "b": 3.5}); print("external plugin via REST:", r)
    assert r["ok"] and r["result"]["sum"] == 5.5
    task.cancel()
    print("PASS")

asyncio.run(main())

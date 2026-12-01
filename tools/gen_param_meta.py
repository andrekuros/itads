#!/usr/bin/env python3
"""Build compact parameter metadata for the UI from an ArduPilot checkout.

usage: gen_param_meta.py <ardupilot> <out_dir> [ArduCopter ArduPlane Rover ArduSub]

Runs ArduPilot's own Tools/autotest/param_metadata/param_parse.py, then writes
<out_dir>/<Vehicle>.json as {NAME: {n, d, u, min, max, inc, v, b, r, adv}}.
"""
import json, os, subprocess, sys

ap, out = sys.argv[1], sys.argv[2]
vehicles = sys.argv[3:] or ["ArduCopter", "ArduPlane", "Rover", "ArduSub"]
pdir = os.path.join(ap, "Tools/autotest/param_metadata")
os.makedirs(out, exist_ok=True)
for v in vehicles:
    subprocess.run([sys.executable, "param_parse.py", "--vehicle", v, "--format", "json"],
                   cwd=pdir, check=True, stdout=subprocess.DEVNULL)
    d = json.load(open(os.path.join(pdir, "apm.pdef.json")))
    flat = {}
    for group, params in d.items():
        if not isinstance(params, dict):
            continue
        for name, m in params.items():
            if not isinstance(m, dict):
                continue
            e = {"n": m.get("DisplayName", ""), "d": m.get("Description", "")}
            if m.get("Units"): e["u"] = m["Units"]
            r = m.get("Range")
            if isinstance(r, dict):
                try: e["min"], e["max"] = float(r["low"]), float(r["high"])
                except (KeyError, ValueError): pass
            if m.get("Increment"):
                try: e["inc"] = float(m["Increment"])
                except ValueError: pass
            if isinstance(m.get("Values"), dict): e["v"] = m["Values"]
            if isinstance(m.get("Bitmask"), dict): e["b"] = m["Bitmask"]
            if m.get("RebootRequired") == "True": e["r"] = 1
            if m.get("User") == "Advanced": e["adv"] = 1
            if m.get("ReadOnly") == "True": e["ro"] = 1
            flat[name] = e
    path = os.path.join(out, f"{v}.json")
    json.dump(flat, open(path, "w"), separators=(",", ":"), sort_keys=True)
    print(f"{v}: {len(flat)} parameters -> {path} ({os.path.getsize(path)//1024} KiB)")

#!/usr/bin/env python3
"""Creates a new ITA-DS plugin skeleton.

  python3 tools/new_plugin.py my_plugin                 # Python, in ~/itads-data/plugins (auto-loaded)
  python3 tools/new_plugin.py my_plugin --ui            # ...with a UI page
  python3 tools/new_plugin.py my_plugin --dir ./ext     # somewhere else (itads --plugins ./ext)
  python3 tools/new_plugin.py my_plugin --lang rust     # builtin Rust crate in plugins/, registered in app/

Plugin ids: lowercase letters, digits and underscores. Methods become
`<id>.<method>`; topics should start with `<id>.`.
"""
import argparse
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

PY_MAIN = '''"""{name} — ITA-DS plugin."""
import os
import sys

try:
    import itads
except ImportError:  # SDK not installed: use the copy in the ITA-DS repository
    sys.path.insert(0, os.environ.get("ITADS_SDK", "{sdk}"))
    import itads

p = itads.Plugin("{id}", "{name}", description="TODO: what this plugin does")
p.publishes = ["{id}.status"]

count = 0


@p.method("Example method: echoes its argument", text="string: anything")
async def echo(text: str = "hello"):
    return {{"echo": text, "states_seen": count}}


@p.on("telemetry.state")
async def on_state(ev):
    global count
    count += 1  # ev["sysid"], ev["d"] has alt_rel, voltage, mode, armed, lat, lon …


if __name__ == "__main__":
    p.run()
'''

UI_JS = '''// UI of the {id} plugin: ITA-DS imports this module and calls the default export.
export default function activate(itads) {{
  itads.registerPage({{
    id: "{id}",
    title: "{name}",
    order: 200,
    mount(el) {{
      el.innerHTML = `<div class="content"><h3>{name}</h3><button class="primary" id="go">Call {id}.echo</button><pre class="fields" id="out"></pre></div>`;
      el.querySelector("#go").onclick = async () => {{
        el.querySelector("#out").textContent = JSON.stringify(await itads.call("{id}.echo", {{ text: "from the UI" }}), null, 2);
      }};
    }},
  }});
}}
'''

RS_LIB = '''//! {name} — builtin ITA-DS plugin.

use itads_sdk::prelude::*;

#[derive(Default)]
pub struct {cls} {{
    heartbeats: u64,
}}

impl Plugin for {cls} {{
    fn manifest(&self) -> Manifest {{
        Manifest::new("{id}", "{name}")
            .describe("TODO: what this plugin does")
            .method(MethodSpec::new("stats", "Heartbeats seen so far"))
            .publishes(&["{id}.status"])
            .mavlink(MavFilter::ids(&[0])) // HEARTBEAT
    }}

    fn on_mavlink(&mut self, _ctx: &mut Ctx, _f: &MavPacket) {{
        self.heartbeats += 1;
    }}

    fn on_call(&mut self, ctx: &mut Ctx, method: &str, _p: &Params, reply: Reply) {{
        match method {{
            "stats" => ctx.ok(reply, json!({{"heartbeats": self.heartbeats}})),
            _ => ctx.unknown(reply, method),
        }}
    }}
}}
'''


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("id")
    ap.add_argument("--name", default="")
    ap.add_argument("--lang", choices=["python", "rust"], default="python")
    ap.add_argument("--ui", action="store_true", help="add a UI page (Python plugins)")
    ap.add_argument("--dir", default=os.path.join(os.path.expanduser("~"), "itads-data", "plugins"))
    a = ap.parse_args()
    if not re.fullmatch(r"[a-z][a-z0-9_]*", a.id):
        sys.exit("plugin id: lowercase letters, digits, underscores; start with a letter")
    name = a.name or a.id.replace("_", " ").title()

    if a.lang == "python":
        d = os.path.join(a.dir, a.id)
        os.makedirs(d, exist_ok=False)
        toml = f'id = "{a.id}"\nname = "{name}"\ncommand = ["python3", "main.py"]\n'
        if a.ui:
            toml += 'ui = "ui/index.js"\n'
            os.makedirs(os.path.join(d, "ui"))
            open(os.path.join(d, "ui", "index.js"), "w").write(UI_JS.format(id=a.id, name=name))
        open(os.path.join(d, "plugin.toml"), "w").write(toml)
        open(os.path.join(d, "main.py"), "w").write(PY_MAIN.format(id=a.id, name=name, sdk=os.path.join(ROOT, "sdk", "python")))
        print(f"Created {d}\nRestart itads (or point --plugins at {a.dir}); then try:\n"
              f"  curl -X POST localhost:8080/api/v1/call/{a.id}.echo -d '{{\"text\": \"hi\"}}'")
    else:
        cls = "".join(w.capitalize() for w in a.id.split("_")) + "Plugin"
        d = os.path.join(ROOT, "plugins", a.id)
        os.makedirs(os.path.join(d, "src"), exist_ok=False)
        open(os.path.join(d, "Cargo.toml"), "w").write(
            f'[package]\nname = "itads-plugin-{a.id.replace("_", "-")}"\nversion.workspace = true\nedition.workspace = true\n\n'
            '[dependencies]\nitads-sdk.workspace = true\nserde_json.workspace = true\n')
        open(os.path.join(d, "src", "lib.rs"), "w").write(RS_LIB.format(id=a.id, name=name, cls=cls))
        crate = f"itads-plugin-{a.id.replace('_', '-')}"
        cargo = os.path.join(ROOT, "app", "Cargo.toml")
        s = open(cargo).read()
        if crate not in s:
            open(cargo, "w").write(s.rstrip() + f'\n{crate} = {{ path = "../plugins/{a.id}" }}\n')
        main_rs = os.path.join(ROOT, "app", "src", "lib.rs")
        s = open(main_rs).read()
        line = f"        .plugin(itads_plugin_{a.id}::{cls}::default())\n"
        if line not in s:
            s = s.replace("        .plugin(itads_plugin_maptiles::MapTilesPlugin)\n", "        .plugin(itads_plugin_maptiles::MapTilesPlugin)\n" + line, 1)
            open(main_rs, "w").write(s)
        print(f"Created {d} and registered it in app/. Build with: cargo build --release\n"
              f"Then: curl -X POST localhost:8080/api/v1/call/{a.id}.stats")


if __name__ == "__main__":
    main()

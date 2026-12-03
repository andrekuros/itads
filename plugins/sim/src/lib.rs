//! Simulator: starts simulated vehicles and connects them to ITA-DS, so you can
//! fly, plan, tune and teach without hardware.
//!
//! Each vehicle is the **real ArduCopter firmware** (ArduPilot SITL) flying
//! **rust-sitl's Rust physics** (`json_hover`), two programs talking over UDP.
//! ITA-DS finds them in a rust-sitl package folder (the Windows zip works as is):
//!
//! ```text
//! <dir>/ardupilot/ArduCopter.elf.exe   (or arducopter[.exe])
//! <dir>/bin/json_hover[.exe]
//! <dir>/params/copter.parm, quad_x.parm, indoor_18650.parm, indoor_flow.parm
//! ```
//!
//! Searched in order: `[plugin.sim] dir`, `$ITADS_SIM_DIR`, `simulator/` next to
//! the ITA-DS program, and every folder in `<data-dir>/sim/`.
//! Vehicle N uses SITL instance N: MAVLink on TCP 5760+10N (ITA-DS connects to
//! it), physics on UDP 9002+10N, the 3D view on HTTP 8100+N, system id N+1.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use itads_sdk::prelude::*;

/// Where the simulator programs and parameter files are.
#[derive(Debug, Clone)]
pub struct Layout {
    pub root: PathBuf,
    pub sitl: PathBuf,
    pub physics: PathBuf,
    pub params: PathBuf,
}

const SITL_NAMES: &[&str] = &[
    "ardupilot/ArduCopter.elf.exe",
    "ardupilot/arducopter.exe",
    "ardupilot/arducopter",
    "bin/arducopter",
];
const PHYSICS_NAMES: &[&str] = &["bin/json_hover.exe", "bin/json_hover"];

impl Layout {
    /// A rust-sitl package folder, if `root` is one.
    pub fn find(root: &Path) -> Option<Layout> {
        let sitl = SITL_NAMES
            .iter()
            .map(|p| root.join(p))
            .find(|p| p.is_file())?;
        let physics = PHYSICS_NAMES
            .iter()
            .map(|p| root.join(p))
            .find(|p| p.is_file())?;
        let params = root.join("params");
        if !params.join("copter.parm").is_file() {
            return None;
        }
        Some(Layout {
            root: root.to_path_buf(),
            sitl,
            physics,
            params,
        })
    }
}

/// Folders searched for a package, in order (see the module docs).
pub fn candidates(config_dir: Option<&str>, data_dir: &Path) -> Vec<PathBuf> {
    let mut v = vec![];
    if let Some(d) = config_dir {
        v.push(PathBuf::from(d));
    }
    if let Some(d) = std::env::var_os("ITADS_SIM_DIR") {
        v.push(PathBuf::from(d));
    }
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        v.push(exe_dir.join("simulator"));
        v.push(exe_dir.join("resources").join("simulator")); // desktop app bundle
        v.push(exe_dir.join("../Resources/simulator")); // macOS .app
    }
    v.push(data_dir.to_path_buf());
    if let Ok(rd) = std::fs::read_dir(data_dir) {
        let mut sub: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && !is_vehicle_dir(p))
            .collect();
        sub.sort();
        v.extend(sub);
    }
    v
}

fn is_vehicle_dir(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("vehicle"))
}

/// What a vehicle should be.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub instance: u8,
    /// "quad" (ArduPilot's 3 kg default quad) or "indoor" (2S 18650 quad).
    pub model: String,
    /// Indoor only: false = GPS off, optical flow + rangefinder.
    pub gps: bool,
    pub speedup: f64,
    /// lat,lon,alt_m,heading_deg
    pub home: String,
    pub view: bool,
    pub wipe: bool,
}

impl Spec {
    pub fn sysid(&self) -> u8 {
        self.instance + 1
    }
    pub fn mavlink_port(&self) -> u16 {
        5760 + 10 * self.instance as u16
    }
    pub fn physics_port(&self) -> u16 {
        9002 + 10 * self.instance as u16
    }
    pub fn view_port(&self) -> u16 {
        8100 + self.instance as u16
    }
    /// Parameter files, in load order (later ones override).
    pub fn param_files(&self) -> Vec<&'static str> {
        let mut v = vec!["copter.parm", "quad_x.parm"];
        if self.model == "indoor" {
            v.push("indoor_18650.parm");
            if !self.gps {
                v.push("indoor_flow.parm");
            }
        }
        v
    }
    /// Arguments for ArduPilot SITL (run in the vehicle folder, which holds copies of the parameter files).
    pub fn sitl_args(&self) -> Vec<String> {
        let mut a: Vec<String> = vec![
            "--model".into(),
            "JSON".into(),
            "-I".into(),
            self.instance.to_string(),
            "--sysid".into(),
            self.sysid().to_string(),
            "--home".into(),
            self.home.clone(),
            "--speedup".into(),
            fmt_num(self.speedup),
            "--defaults".into(),
            self.param_files().join(","),
        ];
        if self.wipe {
            a.push("-w".into());
        }
        a
    }
    /// Arguments for the rust-sitl physics.
    pub fn physics_args(&self) -> Vec<String> {
        vec![
            "--model".into(),
            if self.model == "indoor" {
                "indoor"
            } else {
                "sitl"
            }
            .into(),
            "--listen".into(),
            format!("127.0.0.1:{}", self.physics_port()),
            "--web".into(),
            if self.view {
                format!("127.0.0.1:{}", self.view_port())
            } else {
                "off".into()
            },
        ]
    }
}

fn fmt_num(x: f64) -> String {
    if x.fract() == 0.0 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}

/// Parses the `sim.start` parameters (all optional).
pub fn parse_spec(p: &Params, instance: u8) -> Result<Spec, String> {
    let model = p.opt_str("model").unwrap_or("quad").to_string();
    if model != "quad" && model != "indoor" {
        return Err(format!("unknown model '{model}' (quad, indoor)"));
    }
    let speedup = p.f64_or("speedup", 1.0);
    if !(0.1..=100.0).contains(&speedup) {
        return Err("speedup must be between 0.1 and 100".into());
    }
    let home = match p.get("home") {
        None | Some(Value::Null) => "-23.2096,-45.8758,600,0".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(h) => {
            let g = |k: &str| h.get(k).and_then(|v| v.as_f64());
            match (g("lat"), g("lon")) {
                (Some(lat), Some(lon)) => format!(
                    "{lat},{lon},{},{}",
                    g("alt").unwrap_or(0.0),
                    g("heading").unwrap_or(0.0)
                ),
                _ => return Err("home needs lat and lon".into()),
            }
        }
    };
    if home.split(',').count() != 4 || home.split(',').any(|x| x.trim().parse::<f64>().is_err()) {
        return Err("home must be \"lat,lon,alt,heading\"".into());
    }
    Ok(Spec {
        instance,
        model,
        gps: p.bool_or("gps", true),
        speedup,
        home,
        view: p.bool_or("view", true),
        wipe: p.bool_or("wipe", true),
    })
}

/// True if this instance's ports are free on this computer.
pub fn ports_free(s: &Spec) -> bool {
    use std::net::{TcpListener, UdpSocket};
    TcpListener::bind(("127.0.0.1", s.mavlink_port())).is_ok()
        && UdpSocket::bind(("127.0.0.1", s.physics_port())).is_ok()
        && (!s.view || TcpListener::bind(("127.0.0.1", s.view_port())).is_ok())
}

struct Vehicle {
    spec: Spec,
    sitl: Child,
    physics: Child,
    link: Option<u64>,
    dir: PathBuf,
    started: f64,
    exited: Option<String>,
}

impl Vehicle {
    fn json(&self) -> Value {
        json!({
            "instance": self.spec.instance,
            "sysid": self.spec.sysid(),
            "model": self.spec.model,
            "gps": self.spec.gps,
            "speedup": self.spec.speedup,
            "home": self.spec.home,
            "link": self.link,
            "mavlink": format!("tcp:127.0.0.1:{}", self.spec.mavlink_port()),
            "view_url": self.spec.view.then(|| format!("http://127.0.0.1:{}/", self.spec.view_port())),
            "folder": self.dir.display().to_string(),
            "uptime_s": (itads_sdk::now_unix() - self.started).round(),
            "running": self.exited.is_none(),
            "exited": self.exited,
        })
    }
    fn kill(&mut self) {
        let _ = self.sitl.kill();
        let _ = self.physics.kill();
        let _ = self.sitl.wait();
        let _ = self.physics.wait();
    }
}

impl Drop for Vehicle {
    fn drop(&mut self) {
        self.kill();
    }
}

#[derive(Default)]
pub struct SimPlugin {
    config_dir: Option<String>,
    data_dir: PathBuf,
    vehicles: BTreeMap<u8, Vehicle>,
    #[cfg(windows)]
    job: Option<isize>,
}

const TAG_LINK: u64 = 0x5100;

impl SimPlugin {
    fn layout(&self) -> Result<Layout, String> {
        let c = candidates(self.config_dir.as_deref(), &self.data_dir);
        c.iter().find_map(|d| Layout::find(d)).ok_or_else(|| {
            format!(
                "simulator not found. Unzip the rust-sitl Windows package into {} (or set [plugin.sim] dir). Looked in: {}",
                self.data_dir.display(),
                c.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("; ")
            )
        })
    }

    fn status(&self) -> Value {
        let layout = self.layout();
        json!({
            "available": layout.is_ok(),
            "folder": layout.as_ref().ok().map(|l| l.root.display().to_string()),
            "problem": layout.err(),
            "vehicles": self.vehicles.values().map(Vehicle::json).collect::<Vec<_>>(),
            "models": [
                {"id": "quad", "name": "Quadcopter (ArduPilot default, 3 kg, 4S)"},
                {"id": "indoor", "name": "Indoor 18650 quad (2S, ground effect; GPS or optical flow)"},
            ],
        })
    }

    fn publish(&self, ctx: &mut Ctx) {
        ctx.publish(
            "sim.vehicles",
            json!(
                self.vehicles
                    .values()
                    .map(Vehicle::json)
                    .collect::<Vec<_>>()
            ),
        );
    }

    fn start_vehicle(&mut self, ctx: &mut Ctx, p: &Params) -> Result<Value, String> {
        let layout = self.layout()?;
        let instance = match p.get("instance").and_then(|v| v.as_u64()) {
            Some(i) if i < 25 => i as u8,
            Some(_) => return Err("instance must be 0..24".into()),
            None => (0..25u8)
                .find(|i| {
                    !self.vehicles.contains_key(i)
                        && ports_free(&parse_spec(p, *i).unwrap_or_else(|_| dummy(*i)))
                })
                .ok_or("no free simulator instance")?,
        };
        if self.vehicles.contains_key(&instance) {
            return Err(format!("instance {instance} is already running"));
        }
        let spec = parse_spec(p, instance)?;
        if !ports_free(&spec) {
            return Err(format!(
                "ports for instance {instance} are in use (TCP {}, UDP {}): another simulator is running",
                spec.mavlink_port(),
                spec.physics_port()
            ));
        }
        let dir = self.data_dir.join(format!("vehicle{instance}"));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for f in spec.param_files() {
            std::fs::copy(layout.params.join(f), dir.join(f))
                .map_err(|e| format!("parameter file {f}: {e}"))?;
        }

        let physics = self.spawn(&layout.physics, &spec.physics_args(), &dir, "physics.log")?;
        let sitl = match self.spawn(&layout.sitl, &spec.sitl_args(), &dir, "ardupilot.log") {
            Ok(c) => c,
            Err(e) => {
                let mut physics = physics;
                let _ = physics.kill();
                return Err(e);
            }
        };
        tracing::info!(
            "sim: vehicle {instance} ({}) started in {}",
            spec.model,
            dir.display()
        );
        ctx.call(
            "host.link_add",
            json!({"spec": format!("tcp:127.0.0.1:{}", spec.mavlink_port())}),
            TAG_LINK + instance as u64,
        );
        let v = Vehicle {
            spec,
            sitl,
            physics,
            link: None,
            dir,
            started: itads_sdk::now_unix(),
            exited: None,
        };
        let out = v.json();
        self.vehicles.insert(instance, v);
        self.publish(ctx);
        Ok(out)
    }

    fn spawn(
        &mut self,
        exe: &Path,
        args: &[String],
        dir: &Path,
        log: &str,
    ) -> Result<Child, String> {
        let out = File::create(dir.join(log)).map_err(|e| e.to_string())?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(exe);
        cmd.args(args)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err);
        // ArduPilot's Cygwin build finds its DLLs next to the program
        if let Some(d) = exe.parent() {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let mut paths = vec![d.to_path_buf()];
            paths.extend(std::env::split_paths(&path));
            if let Ok(p) = std::env::join_paths(paths) {
                cmd.env("PATH", p);
            }
        }
        platform::prepare(&mut cmd);
        let child = cmd.spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
        #[cfg(windows)]
        platform::adopt(&mut self.job, &child);
        Ok(child)
    }

    fn stop_vehicle(&mut self, ctx: &mut Ctx, instance: u8) -> Result<Value, String> {
        let mut v = self
            .vehicles
            .remove(&instance)
            .ok_or(format!("no simulated vehicle {instance}"))?;
        if let Some(link) = v.link {
            ctx.call("host.link_remove", json!({"link": link}), 0);
        }
        v.kill();
        tracing::info!("sim: vehicle {instance} stopped");
        self.publish(ctx);
        Ok(json!({"instance": instance}))
    }
}

fn dummy(i: u8) -> Spec {
    Spec {
        instance: i,
        model: "quad".into(),
        gps: true,
        speedup: 1.0,
        home: String::new(),
        view: true,
        wipe: true,
    }
}

fn tail(path: &Path, lines: usize) -> String {
    let s = std::fs::read_to_string(path).unwrap_or_default();
    let v: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
    v[v.len().saturating_sub(lines)..].join("\n")
}

impl Plugin for SimPlugin {
    fn manifest(&self) -> Manifest {
        Manifest::new("sim", "Simulator")
            .describe(
                "Starts simulated vehicles (real ArduCopter firmware + rust-sitl physics) and connects them. \
                 Needs the rust-sitl package; see sim.status.",
            )
            .method(MethodSpec::new("status", "Whether the simulator was found, its folder, models and running vehicles").returns("{available, folder, problem, models, vehicles}"))
            .method(
                MethodSpec::new("start", "Start a simulated vehicle and connect it")
                    .opt("model", "string", "quad (default) | indoor")
                    .opt("gps", "boolean", "indoor only: false = optical flow + rangefinder, no GPS")
                    .opt("speedup", "number", "simulation speed, 1 = real time (default)")
                    .opt("home", "string or object", "\"lat,lon,alt,heading\" or {lat, lon, alt, heading}; default ITA, São José dos Campos")
                    .opt("instance", "integer", "0..24; default: the first free one (system id = instance + 1)")
                    .opt("view", "boolean", "serve the 3D view (default true)")
                    .opt("wipe", "boolean", "start from default parameters (default true)")
                    .returns("vehicle"),
            )
            .method(MethodSpec::new("stop", "Stop a simulated vehicle").req("instance", "integer", "instance number"))
            .method(MethodSpec::new("stop_all", "Stop every simulated vehicle"))
            .method(MethodSpec::new("log", "Last lines of a vehicle's ArduPilot and physics output").req("instance", "integer", "instance number").opt("lines", "integer", "default 40"))
            .publishes(&["sim.vehicles"])
            .tick(1000)
    }

    fn start(&mut self, ctx: &mut Ctx) -> anyhow::Result<()> {
        self.config_dir = ctx
            .config
            .get("dir")
            .and_then(|v| v.as_str())
            .map(String::from);
        self.data_dir = ctx.data_dir();
        match self.layout() {
            Ok(l) => tracing::info!("sim: simulator found in {}", l.root.display()),
            Err(_) => tracing::info!("sim: no simulator package found (see sim.status)"),
        }
        Ok(())
    }

    fn on_call(&mut self, ctx: &mut Ctx, method: &str, p: &Params, reply: Reply) {
        let r = match method {
            "status" => Ok(self.status()),
            "start" => self.start_vehicle(ctx, p),
            "stop" => p.u8("instance").and_then(|i| self.stop_vehicle(ctx, i)),
            "stop_all" => {
                let all: Vec<u8> = self.vehicles.keys().copied().collect();
                for i in &all {
                    let _ = self.stop_vehicle(ctx, *i);
                }
                Ok(json!({"stopped": all}))
            }
            "log" => p.u8("instance").and_then(|i| {
                let v = self.vehicles.get(&i).ok_or(format!("no simulated vehicle {i}"))?;
                let n = p.get("lines").and_then(|x| x.as_u64()).unwrap_or(40) as usize;
                Ok(json!({"ardupilot": tail(&v.dir.join("ardupilot.log"), n), "physics": tail(&v.dir.join("physics.log"), n)}))
            }),
            _ => return ctx.unknown(reply, method),
        };
        ctx.reply(reply, r);
    }

    fn on_call_result(&mut self, ctx: &mut Ctx, tag: u64, result: Result<Value, String>) {
        if (TAG_LINK..TAG_LINK + 25).contains(&tag) {
            let i = (tag - TAG_LINK) as u8;
            match result {
                Ok(r) => {
                    let link = r.get("link").and_then(|l| l.as_u64());
                    match self.vehicles.get_mut(&i) {
                        Some(v) => v.link = link,
                        // stopped before the link came up
                        None => {
                            if let Some(l) = link {
                                ctx.call("host.link_remove", json!({"link": l}), 0);
                            }
                        }
                    }
                    self.publish(ctx);
                }
                Err(e) => tracing::warn!("sim: link for vehicle {i}: {e}"),
            }
        }
    }

    fn on_tick(&mut self, ctx: &mut Ctx) {
        let mut changed = false;
        for v in self.vehicles.values_mut() {
            if v.exited.is_some() {
                continue;
            }
            for (name, child, log) in [
                ("ArduPilot", &mut v.sitl, "ardupilot.log"),
                ("physics", &mut v.physics, "physics.log"),
            ] {
                if let Ok(Some(status)) = child.try_wait() {
                    let why = format!("{name} exited ({status}): {}", tail(&v.dir.join(log), 3));
                    tracing::warn!("sim: vehicle {}: {why}", v.spec.instance);
                    ctx.vehicle_text(v.spec.sysid(), 3, &format!("Simulator: {name} exited"));
                    v.exited = Some(why);
                    changed = true;
                    break;
                }
            }
        }
        if changed {
            self.publish(ctx);
        }
    }
}

/// Child processes must not outlive ITA-DS, even if it is killed.
mod platform {
    use std::process::Command;

    #[cfg(target_os = "linux")]
    pub fn prepare(cmd: &mut Command) {
        use std::os::unix::process::CommandExt;
        // SAFETY: prctl is async-signal-safe; runs in the child before exec.
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
    }

    #[cfg(windows)]
    pub fn prepare(cmd: &mut Command) {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    pub fn prepare(_cmd: &mut Command) {}

    /// Puts the child in a job object that kills it when ITA-DS exits.
    #[cfg(windows)]
    pub fn adopt(job: &mut Option<isize>, child: &std::process::Child) {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::*;
        unsafe {
            if job.is_none() {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                *job = Some(h as isize);
            }
            if let Some(h) = job {
                AssignProcessToJobObject(*h as _, child.as_raw_handle() as _);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_ports() {
        let raw = json!({});
        let s = parse_spec(&Params(&raw), 2).unwrap();
        assert_eq!(
            (s.sysid(), s.mavlink_port(), s.physics_port(), s.view_port()),
            (3, 5780, 9022, 8102)
        );
        assert_eq!(s.param_files(), vec!["copter.parm", "quad_x.parm"]);
        let a = s.sitl_args().join(" ");
        assert_eq!(
            a,
            "--model JSON -I 2 --sysid 3 --home -23.2096,-45.8758,600,0 --speedup 1 --defaults copter.parm,quad_x.parm -w"
        );
        assert_eq!(
            s.physics_args().join(" "),
            "--model sitl --listen 127.0.0.1:9022 --web 127.0.0.1:8102"
        );
    }

    #[test]
    fn indoor_flow_and_home_object() {
        let raw = json!({"model": "indoor", "gps": false, "speedup": 2.5, "home": {"lat": -23.2, "lon": -45.9, "alt": 610}, "view": false});
        let s = parse_spec(&Params(&raw), 0).unwrap();
        assert_eq!(
            s.param_files(),
            vec![
                "copter.parm",
                "quad_x.parm",
                "indoor_18650.parm",
                "indoor_flow.parm"
            ]
        );
        assert_eq!(s.home, "-23.2,-45.9,610,0");
        assert!(s.sitl_args().join(" ").contains("--speedup 2.5"));
        assert_eq!(s.physics_args()[1], "indoor");
        assert_eq!(s.physics_args()[5], "off");
    }

    #[test]
    fn rejects_bad_input() {
        for bad in [
            json!({"model": "plane"}),
            json!({"speedup": 1000}),
            json!({"home": "1,2"}),
            json!({"home": {"lat": 1}}),
        ] {
            assert!(parse_spec(&Params(&bad), 0).is_err(), "{bad}");
        }
    }

    #[test]
    fn finds_package_layout() {
        let d = std::env::temp_dir().join(format!("itads-sim-test-{}", std::process::id()));
        let pkg = d.join("rust-sitl-windows");
        for f in [
            "ardupilot/ArduCopter.elf.exe",
            "bin/json_hover.exe",
            "params/copter.parm",
        ] {
            std::fs::create_dir_all(pkg.join(f).parent().unwrap()).unwrap();
            std::fs::write(pkg.join(f), "").unwrap();
        }
        std::fs::create_dir_all(d.join("vehicle0")).unwrap();
        assert!(Layout::find(&d).is_none());
        let found = candidates(None, &d)
            .iter()
            .find_map(|c| Layout::find(c))
            .unwrap();
        assert_eq!(found.root, pkg);
        assert!(found.sitl.ends_with("ArduCopter.elf.exe"));
        let _ = std::fs::remove_dir_all(&d);
    }
}

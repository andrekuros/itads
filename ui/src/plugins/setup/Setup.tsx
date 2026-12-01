import { useEffect, useRef, useState } from "preact/hooks";
import { act, current, currentParams, currentTelem, onEvent, texts, selected, vrpc, toast } from "../../api";
import { ParamField, useMeta, writeParam } from "../../components/ParamField";
import type { ParamMeta } from "../../util";
import { SEVERITY } from "../../util";
import { Firmware } from "../../components/Firmware";

type Section = { id: string; title: string; render: (meta: Record<string, ParamMeta>) => any };

const range = <T,>(n: number, f: (i: number) => T): T[] => Array.from({ length: n }, (_, i) => f(i + 1));

function Fields({ names, meta, empty }: { names: string[]; meta: Record<string, ParamMeta>; empty?: string }) {
  const p = currentParams.value;
  const present = names.filter((n) => p[n]);
  if (!present.length) return <div class="muted">{empty ?? "None of these parameters exist on this vehicle/firmware."}</div>;
  return (
    <div>
      {present.map((n) => (
        <ParamField name={n} meta={meta} />
      ))}
    </div>
  );
}

export function Setup() {
  const v = current.value;
  const meta = useMeta();
  const [sec, setSec] = useState(localStorage.getItem("itads.setup") ?? "frame");
  useEffect(() => localStorage.setItem("itads.setup", sec), [sec]);
  if (!v)
    return (
      <div class="content">
        <h3>Firmware</h3>
        <Firmware />
        <p class="muted">Connect a vehicle (Links) to configure it.</p>
      </div>
    );
  const px4 = v.autopilot === "px4";

  const sections: Section[] = [
    { id: "firmware", title: "Firmware", render: () => <Firmware /> },
    {
      id: "frame",
      title: "Frame",
      render: (m) => (
        <Fields
          meta={m}
          names={px4 ? ["SYS_AUTOSTART", "CA_AIRFRAME", "CA_ROTOR_COUNT", "SYS_AUTOCONFIG"] : ["FRAME_CLASS", "FRAME_TYPE", "Q_ENABLE", "Q_FRAME_CLASS", "Q_FRAME_TYPE", "AHRS_ORIENTATION"]}
        />
      ),
    },
    { id: "accel", title: "Accelerometer", render: () => <AccelCal /> },
    { id: "compass", title: "Compass", render: (m) => <CompassCal meta={m} /> },
    { id: "sensors", title: "Gyro · Baro · Airspeed", render: () => <SimpleCal /> },
    { id: "radio", title: "Radio", render: (m) => <RadioCal meta={m} /> },
    { id: "modes", title: "Flight modes", render: (m) => <FlightModes meta={m} /> },
    {
      id: "failsafe",
      title: "Failsafes & fence",
      render: (m) => (
        <Fields
          meta={m}
          names={
            px4
              ? ["NAV_RCL_ACT", "COM_RC_LOSS_T", "NAV_DLL_ACT", "COM_DL_LOSS_T", "COM_LOW_BAT_ACT", "BAT_LOW_THR", "BAT_CRIT_THR", "BAT_EMERGEN_THR", "GF_ACTION", "GF_MAX_HOR_DIST", "GF_MAX_VER_DIST", "COM_POSCTL_NAVL"]
              : ["FS_THR_ENABLE", "FS_THR_VALUE", "THR_FAILSAFE", "THR_FS_VALUE", "FS_SHORT_ACTN", "FS_LONG_ACTN", "FS_GCS_ENABLE", "FS_GCS_TIMEOUT", "FS_EKF_ACTION", "FS_EKF_THRESH", "FS_CRASH_CHECK", "FS_OPTIONS", "BATT_FS_LOW_ACT", "BATT_LOW_VOLT", "BATT_LOW_MAH", "BATT_FS_CRT_ACT", "BATT_CRT_VOLT", "BATT_CRT_MAH", "FENCE_ENABLE", "FENCE_TYPE", "FENCE_ACTION", "FENCE_ALT_MAX", "FENCE_RADIUS", "FENCE_MARGIN"]
          }
        />
      ),
    },
    { id: "battery", title: "Battery monitor", render: (m) => <Battery meta={m} /> },
    { id: "motors", title: "Motor test", render: () => <MotorTest /> },
    {
      id: "esc",
      title: "ESC & motors",
      render: (m) => (
        <div>
          {!px4 && (
            <div class="panel">
              <b>All-at-once ESC calibration (ArduCopter).</b> Set <span class="mono">ESC_CALIBRATION</span> to 3, power off, remove propellers, power on with
              the battery and follow the tones; the autopilot passes throttle through to the ESCs on that boot only. DShot ESCs need no calibration.
            </div>
          )}
          <Fields
            meta={m}
            names={px4 ? ["DSHOT_CONFIG", "PWM_MAIN_MIN1", "PWM_MAIN_MAX1", "MPC_THR_HOVER", "MOT_SPIN_DIR1"] : ["ESC_CALIBRATION", "MOT_PWM_TYPE", "MOT_PWM_MIN", "MOT_PWM_MAX", "MOT_SPIN_ARM", "MOT_SPIN_MIN", "MOT_SPIN_MAX", "MOT_THST_EXPO", "MOT_THST_HOVER", "MOT_BAT_VOLT_MAX", "MOT_BAT_VOLT_MIN", "SERVO_DSHOT_RATE", "SERVO_BLH_AUTO"]}
          />
        </div>
      ),
    },
    {
      id: "indoor",
      title: "Indoor / GPS-denied",
      render: (m) => <Indoor meta={m} />,
    },
    {
      id: "serial",
      title: "Serial ports",
      render: (m) => <Fields meta={m} names={px4 ? range(4, (i) => `MAV_${i - 1}_CONFIG`).concat(["SER_TEL1_BAUD", "SER_TEL2_BAUD", "GPS_1_CONFIG", "RC_PORT_CONFIG"]) : range(9, (i) => [`SERIAL${i - 1}_PROTOCOL`, `SERIAL${i - 1}_BAUD`, `SERIAL${i - 1}_OPTIONS`]).flat()} />,
    },
    {
      id: "arming",
      title: "Arming & safety",
      render: (m) => <Fields meta={m} names={px4 ? ["COM_ARM_WO_GPS", "COM_ARM_CHK_ESCS", "CBRK_SUPPLY_CHK", "COM_PREARM_MODE", "COM_DISARM_LAND", "COM_DISARM_PRFLT"] : ["ARMING_CHECK", "ARMING_SKIPCHK", "ARMING_REQUIRE", "ARMING_RUDDER", "ARMING_ACCTHRESH", "BRD_SAFETY_DEFLT", "BRD_SAFETYOPTION", "DISARM_DELAY", "LAND_SPEED", "PILOT_SPEED_UP", "PILOT_SPEED_DN", "RTL_ALT", "RTL_ALT_M", "RTL_LOIT_TIME", "WP_SPD", "WPNAV_SPEED"]} />,
    },
  ];
  const cur = sections.find((s) => s.id === sec) ?? sections[0];
  return (
    <div class="page setup">
      <div class="nav">
        {sections.map((s) => (
          <button class={s.id === cur.id ? "active" : ""} onClick={() => setSec(s.id)}>
            {s.title}
          </button>
        ))}
      </div>
      <div class="content">
        <h3>{cur.title}</h3>
        {cur.render(meta)}
      </div>
    </div>
  );
}

// ------------------------------------------------------------ calibration log

function CalLog({ since }: { since: number }) {
  const list = texts.value.filter((m) => m.sysid === selected.value && m.time >= since).slice(-14);
  if (!list.length) return null;
  return (
    <div class="msgs" style={{ marginTop: "8px" }}>
      {list.map((m) => (
        <div class={`sev${m.severity}`}>
          {SEVERITY[m.severity]} {m.text}
        </div>
      ))}
    </div>
  );
}

const ACCEL_POS: Record<number, string> = {
  1: "Place the vehicle LEVEL",
  2: "Place on its LEFT side",
  3: "Place on its RIGHT side",
  4: "Place NOSE DOWN",
  5: "Place NOSE UP",
  6: "Place on its BACK (upside down)",
  16777215: "Calibration successful",
  16777216: "Calibration FAILED",
};

function AccelCal() {
  const v = current.value!;
  const [pos, setPos] = useState<number | null>(null);
  const [since, setSince] = useState(Date.now() / 1000);
  useEffect(
    () =>
      onEvent((e) => {
        if (e.topic === "setup.accelcal_pos" && e.sysid === selected.value) setPos(e.pos);
      }),
    [],
  );
  const start = (kind: string) => {
    setSince(Date.now() / 1000 - 1);
    setPos(null);
    act(kind, () => vrpc("setup.calibrate", { kind }));
  };
  const done = pos === 16777215 || pos === 16777216;
  return (
    <div>
      <div class="panel">
        <div class="row">
          <button class="primary" onClick={() => start("accel")}>Calibrate accelerometers (6 positions)</button>
          {v.autopilot === "ardupilot" && <button onClick={() => start("level")}>Calibrate level</button>}
          {v.autopilot === "ardupilot" && <button onClick={() => start("accel_simple")}>Simple (large vehicles)</button>}
        </div>
        {pos != null && (
          <div class="row" style={{ marginTop: "12px", fontSize: "16px" }}>
            <b class={pos === 16777216 ? "err" : done ? "ok" : ""}>{ACCEL_POS[pos] ?? `Position ${pos}`}</b>
            {!done && (
              <button class="good" onClick={() => act("Accel", () => vrpc("setup.accel_pos", { pos }))}>
                Done — next
              </button>
            )}
          </div>
        )}
        <p class="muted">
          Hold each position still, then press <i>Done</i>. PX4 detects the orientation by itself; just follow the messages below. Reboot afterwards.
        </p>
        <CalLog since={since} />
      </div>
    </div>
  );
}

interface MagProg {
  pct: number;
  status: number;
  attempt: number;
}
const MAG_STATUS = ["not started", "waiting to start", "running step 1", "running step 2", "success", "failed", "bad orientation", "bad radius"];

function CompassCal({ meta }: { meta: Record<string, ParamMeta> }) {
  const v = current.value!;
  const t = currentTelem.value;
  const [prog, setProg] = useState<Record<number, MagProg>>({});
  const [reports, setReports] = useState<Record<number, any>>({});
  const [yaw, setYaw] = useState(0);
  const [since, setSince] = useState(Date.now() / 1000);
  useEffect(
    () =>
      onEvent((e) => {
        if (e.sysid !== selected.value) return;
        if (e.topic === "setup.mag_progress") setProg((p) => ({ ...p, [e.compass]: { pct: e.pct, status: e.status, attempt: e.attempt } }));
        if (e.topic === "setup.mag_report") setReports((r) => ({ ...r, [e.compass]: e }));
      }),
    [],
  );
  const px4 = v.autopilot === "px4";
  return (
    <div>
      <div class="panel">
        <div class="row">
          <button
            class="primary"
            onClick={() => {
              setProg({});
              setReports({});
              setSince(Date.now() / 1000 - 1);
              act("Compass", () => (px4 ? vrpc("setup.calibrate", { kind: "mag" }) : vrpc("setup.mag_cal", { action: "start" })));
            }}
          >
            Start onboard calibration
          </button>
          {!px4 && <button onClick={() => act("Accept", () => vrpc("setup.mag_cal", { action: "accept" }), "Calibration accepted")}>Accept</button>}
          {!px4 && <button onClick={() => act("Cancel", () => vrpc("setup.mag_cal", { action: "cancel" }))}>Cancel</button>}
        </div>
        <p class="muted">Rotate the vehicle around all axes until every bar is full. ArduPilot saves automatically when the fit is good; reboot afterwards.</p>
        {Object.entries(prog).map(([id, p]) => (
          <div class="row" style={{ marginBottom: "6px" }}>
            <span style={{ width: "90px" }}>Compass {+id + 1}</span>
            <div class="bar grow">
              <div style={{ left: 0, width: `${p.pct}%`, background: p.status === 4 ? "var(--ok)" : p.status >= 5 ? "var(--err)" : undefined }} />
            </div>
            <span style={{ width: "160px" }}>
              {p.pct}% · {MAG_STATUS[p.status] ?? p.status}
            </span>
          </div>
        ))}
        {Object.values(reports).map((r: any) => (
          <div class={r.status === 4 ? "ok" : "err"}>
            Compass {r.compass + 1}: {MAG_STATUS[r.status]} · fitness {r.fitness.toFixed(1)} · offsets {r.ofs.map((x: number) => x.toFixed(0)).join(", ")}
            {r.autosaved ? " · saved" : ""}
          </div>
        ))}
        <CalLog since={since} />
      </div>
      {!px4 && (
        <div class="panel">
          <b>Large vehicle / quick calibration</b> — point the vehicle to a known heading (GPS lock needed) and press:
          <div class="row" style={{ marginTop: "6px" }}>
            Heading <input type="number" value={yaw} onInput={(e) => setYaw(+(e.target as HTMLInputElement).value)} />°
            <button onClick={() => act("Fixed yaw", () => vrpc("setup.mag_cal", { action: "fixed_yaw", yaw }), "Compass calibrated from heading")}>Calibrate from heading</button>
            <span class="muted">current heading {t.heading != null ? Math.round(t.heading) : "—"}°</span>
          </div>
        </div>
      )}
      <h4>Compass settings</h4>
      <Fields
        meta={meta}
        names={
          px4
            ? ["CAL_MAG0_ID", "CAL_MAG0_ROT", "CAL_MAG1_ID", "CAL_MAG1_ROT", "SENS_MAG_MODE"]
            : ["COMPASS_ENABLE", "COMPASS_USE", "COMPASS_ORIENT", "COMPASS_EXTERNAL", "COMPASS_USE2", "COMPASS_ORIENT2", "COMPASS_EXTERN2", "COMPASS_USE3", "COMPASS_ORIENT3", "COMPASS_AUTODEC", "COMPASS_LEARN", "COMPASS_CAL_FIT", "COMPASS_AUTO_ROT"]
        }
      />
    </div>
  );
}

function SimpleCal() {
  const v = current.value!;
  const [since, setSince] = useState(Date.now() / 1000);
  const run = (kind: string, label: string) => {
    setSince(Date.now() / 1000 - 1);
    act(label, () => vrpc("setup.calibrate", { kind }), `${label} done`);
  };
  return (
    <div class="panel">
      <div class="row">
        <button onClick={() => run("gyro", "Gyro calibration")}>Calibrate gyros</button>
        <button onClick={() => run("baro", "Barometer calibration")}>Calibrate barometer (ground pressure)</button>
        {(v.family === "plane" || v.autopilot === "px4") && <button onClick={() => run("airspeed", "Airspeed calibration")}>Calibrate airspeed</button>}
      </div>
      <p class="muted">Keep the vehicle still and disarmed. Gyro and baro calibration also run automatically at boot.</p>
      <CalLog since={since} />
    </div>
  );
}

// ------------------------------------------------------------ radio

function RadioCal({ meta }: { meta: Record<string, ParamMeta> }) {
  const t = currentTelem.value;
  const p = currentParams.value;
  const v = current.value!;
  const rc: number[] = t.rc ?? [];
  const [cal, setCal] = useState<null | { min: number[]; max: number[] }>(null);
  const calRef = useRef(cal);
  calRef.current = cal;
  useEffect(() => {
    if (!cal) return;
    setCal({
      min: cal.min.map((m, i) => (rc[i] > 800 ? Math.min(m, rc[i]) : m)),
      max: cal.max.map((m, i) => (rc[i] > 800 ? Math.max(m, rc[i]) : m)),
    });
  }, [t.rc]);
  const n = Math.max(8, rc.length);
  const pct = (x: number) => `${Math.max(0, Math.min(100, ((x - 800) / 1400) * 100))}%`;
  const names = v.autopilot === "px4" ? ["RC_MAP_ROLL", "RC_MAP_PITCH", "RC_MAP_THROTTLE", "RC_MAP_YAW"] : ["RCMAP_ROLL", "RCMAP_PITCH", "RCMAP_THROTTLE", "RCMAP_YAW"];
  const fn = (ch: number) => ["Roll", "Pitch", "Throttle", "Yaw"].find((_, i) => p[names[i]]?.v === ch) ?? "";

  async function finish() {
    const c = calRef.current!;
    setCal(null);
    let written = 0;
    for (let i = 0; i < n; i++) {
      if (c.max[i] - c.min[i] < 300) continue; // channel not moved
      const ch = i + 1;
      const isThr = fn(ch) === "Throttle";
      const trim = isThr ? c.min[i] : rc[i];
      for (const [k, val] of [[`RC${ch}_MIN`, c.min[i]], [`RC${ch}_MAX`, c.max[i]], [`RC${ch}_TRIM`, trim]] as [string, number][]) {
        if (p[k] && (await writeParam(k, val))) written++;
      }
    }
    toast(written ? `Radio calibration saved (${written} parameters)` : "No channel moved enough; nothing saved", written ? "ok" : "err");
  }

  return (
    <div>
      <div class="panel">
        <div class="row" style={{ marginBottom: "10px" }}>
          {!cal ? (
            <button class="primary" onClick={() => setCal({ min: rc.map(() => 3000), max: rc.map(() => 0) })} disabled={!rc.length}>
              Calibrate radio
            </button>
          ) : (
            <>
              <button class="good" onClick={finish}>Done: sticks centred, throttle low — save</button>
              <button onClick={() => setCal(null)}>Cancel</button>
              <span class="warn">Move every stick and switch to its full range…</span>
            </>
          )}
          {!rc.length && <span class="muted">No RC_CHANNELS received yet.</span>}
        </div>
        <div class="rcgrid">
          {Array.from({ length: n }, (_, i) => {
            const ch = i + 1;
            const val = rc[i] ?? 0;
            const mn = cal ? cal.min[i] : p[`RC${ch}_MIN`]?.v;
            const mx = cal ? cal.max[i] : p[`RC${ch}_MAX`]?.v;
            const tr = p[`RC${ch}_TRIM`]?.v;
            return (
              <>
                <span>
                  CH{ch} <span class="muted" style={{ fontSize: "11px" }}>{fn(ch)}</span>
                </span>
                <div class="bar">
                  {mn != null && mx != null && mx > mn && <div style={{ left: pct(mn), width: `calc(${pct(mx)} - ${pct(mn)})`, background: "#164e63" }} />}
                  <div style={{ left: 0, width: pct(val), opacity: 0.85 }} />
                  {tr != null && <div class="mark" style={{ left: pct(tr) }} />}
                </div>
                <span class="mono" style={{ fontSize: "12px" }}>
                  {val || "—"} <span class="muted">[{mn ?? "?"}–{mx ?? "?"}]</span>
                </span>
              </>
            );
          })}
        </div>
      </div>
      <h4>Channel mapping</h4>
      <Fields meta={meta} names={names.concat(v.autopilot === "px4" ? ["RC_MAP_FLTMODE", "RC_MAP_KILL_SW", "RC_MAP_ARM_SW"] : range(16, (i) => `RC${i}_OPTION`).slice(4))} />
    </div>
  );
}

// ------------------------------------------------------------ flight modes

function FlightModes({ meta }: { meta: Record<string, ParamMeta> }) {
  const v = current.value!;
  const p = currentParams.value;
  const t = currentTelem.value;
  const px4 = v.autopilot === "px4";
  const chParam = px4 ? "RC_MAP_FLTMODE" : p.MODE_CH ? "MODE_CH" : "FLTMODE_CH";
  const prefix = px4 ? "COM_FLTMODE" : p.MODE1 ? "MODE" : "FLTMODE";
  const ch = p[chParam]?.v ?? (px4 ? 0 : 5);
  const pwm = ch > 0 ? t.rc?.[ch - 1] : undefined;
  const slot = pwm == null ? -1 : pwm <= 1230 ? 1 : pwm <= 1360 ? 2 : pwm <= 1490 ? 3 : pwm <= 1620 ? 4 : pwm <= 1749 ? 5 : 6;
  return (
    <div>
      <div class="panel row">
        <span>
          Mode channel {ch || "—"} · PWM <b class="mono">{pwm ?? "—"}</b> · active slot <b>{slot > 0 ? slot : "—"}</b> · current mode <b>{t.mode ?? "—"}</b>
        </span>
      </div>
      <ParamField name={chParam} meta={meta} />
      {[1, 2, 3, 4, 5, 6].map((i) => (
        <div style={{ background: slot === i ? "#0c2d44" : undefined, borderRadius: "6px", paddingLeft: "6px" }}>
          <ParamField name={`${prefix}${i}`} meta={meta} label={`Mode ${i}  (${["≤1230", "1231–1360", "1361–1490", "1491–1620", "1621–1749", "≥1750"][i - 1]} µs)`} />
        </div>
      ))}
      {!px4 && <Fields meta={meta} names={["SIMPLE", "SUPER_SIMPLE", "INITIAL_MODE"]} />}
    </div>
  );
}

// ------------------------------------------------------------ battery

function Battery({ meta }: { meta: Record<string, ParamMeta> }) {
  const t = currentTelem.value;
  const p = currentParams.value;
  const v = current.value!;
  const [measured, setMeasured] = useState("");
  const px4 = v.autopilot === "px4";
  const multName = px4 ? "BAT1_V_DIV" : "BATT_VOLT_MULT";
  return (
    <div>
      <div class="panel row">
        <span>
          Reported: <b class="mono">{t.voltage?.toFixed(2) ?? "—"} V</b> · <b class="mono">{t.current?.toFixed(2) ?? "—"} A</b> · {t.mah ?? "—"} mAh used
          {t.cells ? ` · cells ${t.cells.map((c: number) => c.toFixed(2)).join(" ")}` : ""}
        </span>
      </div>
      {p[multName] && (
        <div class="panel row">
          Voltage calibration: measured with a multimeter
          <input type="text" style={{ width: "80px" }} value={measured} onInput={(e) => setMeasured((e.target as HTMLInputElement).value)} /> V
          <button
            disabled={!(+measured > 0 && t.voltage > 0)}
            onClick={() => writeParam(multName, +(p[multName].v * (+measured / t.voltage)).toFixed(5), meta[multName])}
          >
            Update {multName}
          </button>
        </div>
      )}
      <Fields
        meta={meta}
        names={
          px4
            ? ["BAT1_SOURCE", "BAT1_N_CELLS", "BAT1_V_CHARGED", "BAT1_V_EMPTY", "BAT1_CAPACITY", "BAT1_V_DIV", "BAT1_A_PER_V", "BAT1_R_INTERNAL"]
            : ["BATT_MONITOR", "BATT_CAPACITY", "BATT_VOLT_PIN", "BATT_CURR_PIN", "BATT_VOLT_MULT", "BATT_AMP_PERVLT", "BATT_AMP_OFFSET", "BATT_ARM_VOLT", "BATT_ARM_MAH", "BATT_SERIAL_NUM", "BATT2_MONITOR"]
        }
      />
    </div>
  );
}

// ------------------------------------------------------------ motor test

function MotorTest() {
  const p = currentParams.value;
  const t = currentTelem.value;
  const [thr, setThr] = useState(8);
  const [dur, setDur] = useState(2);
  const fc = p.FRAME_CLASS?.v;
  const count = fc == null ? 4 : ({ 1: 4, 2: 6, 3: 8, 4: 8, 5: 6, 7: 3, 10: 2, 12: 12, 14: 10 } as Record<number, number>)[fc] ?? 4;
  if (t.armed) return <div class="panel warn">Disarm the vehicle to test motors.</div>;
  return (
    <div>
      <div class="panel" style={{ borderColor: "var(--err)" }}>
        <b class="err">REMOVE THE PROPELLERS.</b> Motors spin at the throttle below. Letters follow ArduPilot's test order (A = front right, then clockwise).
      </div>
      <div class="panel col">
        <label class="row">
          Throttle <input type="range" min={0} max={30} value={thr} onInput={(e) => setThr(+(e.target as HTMLInputElement).value)} /> <b>{thr}%</b>
        </label>
        <label class="row">
          Duration <input type="number" value={dur} min={0.5} step={0.5} onInput={(e) => setDur(+(e.target as HTMLInputElement).value)} /> s
        </label>
        <div class="row">
          {Array.from({ length: count }, (_, i) => (
            <button onClick={() => act("Motor test", () => vrpc("setup.motor_test", { motor: i + 1, throttle: thr, duration: dur }))}>
              Motor {String.fromCharCode(65 + i)}
            </button>
          ))}
        </div>
        <div class="row">
          <button class="primary" onClick={() => act("Motor test", () => vrpc("setup.motor_test", { motor: 1, throttle: thr, duration: dur, count }))}>
            Test all in sequence
          </button>
          <button onClick={() => act("Motor test", () => vrpc("setup.motor_test", { motor: 1, throttle: 0, duration: 0, count }))}>Stop</button>
        </div>
        {t.servo && (
          <div class="mono muted" style={{ fontSize: "12px" }}>
            Outputs: {t.servo.slice(0, Math.max(count, 8)).join("  ")}
          </div>
        )}
      </div>
    </div>
  );
}

// ------------------------------------------------------------ indoor

function Indoor({ meta }: { meta: Record<string, ParamMeta> }) {
  const t = currentTelem.value;
  const v = current.value!;
  const px4 = v.autopilot === "px4";
  return (
    <div>
      <div class="panel">
        <div class="kv">
          <span>Local position (NED)</span>
          <span class="mono">
            {t.x != null ? `${t.x.toFixed(2)}  ${t.y.toFixed(2)}  ${t.z.toFixed(2)} m` : "— (no LOCAL_POSITION_NED yet)"}
          </span>
          <span>Rangefinder</span>
          <span class="mono">{t.rangefinder != null ? `${t.rangefinder.toFixed(2)} m` : "—"}</span>
          <span>Optical flow quality</span>
          <span class="mono">{t.flow_quality ?? "—"}</span>
          <span>EKF variances (vel, pos-h, pos-v, mag, terrain)</span>
          <span class="mono">{t.ekf ? t.ekf.map((x: number) => x.toFixed(2)).join("  ") : "—"}</span>
        </div>
        <p class="muted" style={{ marginBottom: 0 }}>
          Use the <b>Local NED</b> view on the Fly page to fly and send position targets without GPS. For motion capture, stream{" "}
          <span class="mono">VISION_POSITION_ESTIMATE</span> (or <span class="mono">ODOMETRY</span>) through <span class="mono">--forward</span> and set the
          external-navigation sources below.
        </p>
      </div>
      <Fields
        meta={meta}
        names={
          px4
            ? ["EKF2_EV_CTRL", "EKF2_HGT_REF", "EKF2_EV_DELAY", "EKF2_OF_CTRL", "SENS_FLOW_ROT", "EKF2_RNG_CTRL", "EKF2_GPS_CTRL", "EKF2_MAG_TYPE"]
            : ["EK3_SRC1_POSXY", "EK3_SRC1_VELXY", "EK3_SRC1_POSZ", "EK3_SRC1_VELZ", "EK3_SRC1_YAW", "VISO_TYPE", "VISO_POS_X", "VISO_DELAY_MS", "FLOW_TYPE", "FLOW_FXSCALER", "FLOW_FYSCALER", "FLOW_ORIENT_YAW", "RNGFND1_TYPE", "RNGFND1_ORIENT", "RNGFND1_MIN", "RNGFND1_MAX", "RNGFND1_MIN_CM", "RNGFND1_MAX_CM", "SURFTRAK_MODE", "GPS1_TYPE", "GPS_TYPE", "ARMING_CHECK", "ARMING_SKIPCHK"]
        }
      />
    </div>
  );
}

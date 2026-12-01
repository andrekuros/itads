import { useEffect, useRef, useState } from "preact/hooks";
import { effect } from "@preact/signals";
import { current, selected, telemetry } from "../../api";
import { ParamField, useMeta } from "../../components/ParamField";
import { NoVehicle } from "../fly/Fly";

const PALETTE = ["#38bdf8", "#f472b6", "#facc15", "#34d399", "#fb923c", "#a78bfa"];
const PRESETS: Record<string, string[]> = {
  "Roll (actual vs desired)": ["roll", "nav_roll"],
  "Pitch (actual vs desired)": ["pitch", "nav_pitch"],
  "Rates": ["rollspeed", "pitchspeed", "yawspeed"],
  "Altitude & climb": ["alt_rel", "climb", "alt_error"],
  "Vibration": ["vibe.0", "vibe.1", "vibe.2"],
  "Battery": ["voltage", "current"],
  "Local position": ["x", "y", "z"],
};

const GROUPS: Record<string, Record<string, string[]>> = {
  "ardupilot:copter": {
    "Rate roll": ["ATC_RAT_RLL_P", "ATC_RAT_RLL_I", "ATC_RAT_RLL_D", "ATC_RAT_RLL_FF", "ATC_RAT_RLL_FLTD", "ATC_RAT_RLL_FLTT"],
    "Rate pitch": ["ATC_RAT_PIT_P", "ATC_RAT_PIT_I", "ATC_RAT_PIT_D", "ATC_RAT_PIT_FF", "ATC_RAT_PIT_FLTD", "ATC_RAT_PIT_FLTT"],
    "Rate yaw": ["ATC_RAT_YAW_P", "ATC_RAT_YAW_I", "ATC_RAT_YAW_D", "ATC_RAT_YAW_FF", "ATC_RAT_YAW_FLTE"],
    "Angle & feel": ["ATC_ANG_RLL_P", "ATC_ANG_PIT_P", "ATC_ANG_YAW_P", "ATC_INPUT_TC", "ATC_ACCEL_R_MAX", "ATC_ACCEL_P_MAX", "ATC_ACCEL_Y_MAX"],
    "Position / velocity": ["PSC_POSXY_P", "PSC_VELXY_P", "PSC_VELXY_I", "PSC_VELXY_D", "PSC_POSZ_P", "PSC_VELZ_P", "PSC_ACCZ_P", "PSC_ACCZ_I", "PSC_ACCZ_D", "MOT_THST_HOVER"],
    "Filters": ["INS_GYRO_FILTER", "INS_ACCEL_FILTER", "INS_HNTCH_ENABLE", "INS_HNTCH_MODE", "INS_HNTCH_FREQ", "INS_HNTCH_BW", "INS_HNTCH_REF"],
    "AutoTune": ["AUTOTUNE_AXES", "AUTOTUNE_AGGR", "AUTOTUNE_MIN_D"],
  },
  "ardupilot:plane": {
    "Roll": ["RLL_RATE_P", "RLL_RATE_I", "RLL_RATE_D", "RLL_RATE_FF", "RLL2SRV_TCONST"],
    "Pitch": ["PTCH_RATE_P", "PTCH_RATE_I", "PTCH_RATE_D", "PTCH_RATE_FF", "PTCH2SRV_TCONST"],
    "Yaw": ["YAW2SRV_DAMP", "YAW2SRV_INT", "YAW2SRV_RLL"],
    "TECS / navigation": ["TECS_CLMB_MAX", "TECS_SINK_MIN", "TECS_SINK_MAX", "TECS_TIME_CONST", "NAVL1_PERIOD", "NAVL1_DAMPING", "AIRSPEED_CRUISE"],
  },
  "ardupilot:rover": {
    "Steering": ["ATC_STR_RAT_P", "ATC_STR_RAT_I", "ATC_STR_RAT_D", "ATC_STR_RAT_FF", "ATC_STR_ANG_P"],
    "Speed": ["ATC_SPEED_P", "ATC_SPEED_I", "ATC_SPEED_D", "CRUISE_SPEED", "CRUISE_THROTTLE"],
  },
  px4: {
    "Rate roll": ["MC_ROLLRATE_P", "MC_ROLLRATE_I", "MC_ROLLRATE_D", "MC_ROLLRATE_K", "MC_ROLLRATE_FF"],
    "Rate pitch": ["MC_PITCHRATE_P", "MC_PITCHRATE_I", "MC_PITCHRATE_D", "MC_PITCHRATE_K", "MC_PITCHRATE_FF"],
    "Rate yaw": ["MC_YAWRATE_P", "MC_YAWRATE_I", "MC_YAWRATE_D", "MC_YAWRATE_K"],
    "Attitude": ["MC_ROLL_P", "MC_PITCH_P", "MC_YAW_P", "MC_YAW_WEIGHT"],
    "Position / velocity": ["MPC_XY_P", "MPC_XY_VEL_P_ACC", "MPC_XY_VEL_I_ACC", "MPC_XY_VEL_D_ACC", "MPC_Z_P", "MPC_Z_VEL_P_ACC", "MPC_Z_VEL_I_ACC", "MPC_THR_HOVER"],
    "Filters": ["IMU_GYRO_CUTOFF", "IMU_DGYRO_CUTOFF", "IMU_GYRO_NF0_FRQ", "IMU_GYRO_NF0_BW"],
  },
};

function pick(t: Record<string, any>, key: string): number | undefined {
  const [k, i] = key.split(".");
  const v = i != null ? t[k]?.[+i] : t[k];
  return typeof v === "number" ? v : undefined;
}

export function Tuning() {
  const v = current.value;
  const meta = useMeta();
  const [fields, setFields] = useState<string[]>(PRESETS["Roll (actual vs desired)"]);
  const [span, setSpan] = useState(20);
  const buf = useRef<{ t: number; v: (number | undefined)[] }[]>([]);
  const canvas = useRef<HTMLCanvasElement>(null);
  const fieldsRef = useRef(fields);
  fieldsRef.current = fields;
  const [paused, setPaused] = useState(false);
  const pausedRef = useRef(paused);
  pausedRef.current = paused;

  useEffect(() => {
    buf.current = [];
  }, [fields.join(), selected.value]);

  useEffect(() => {
    const dispose = effect(() => {
      const t = selected.value != null ? telemetry.value[selected.value] : undefined;
      if (!t || pausedRef.current) return;
      buf.current.push({ t: performance.now() / 1000, v: fieldsRef.current.map((f) => pick(t, f)) });
      if (buf.current.length > 6000) buf.current.splice(0, 1000);
    });
    let raf = 0;
    const draw = () => {
      raf = requestAnimationFrame(draw);
      const c = canvas.current;
      if (!c) return;
      const W = c.clientWidth,
        H = c.clientHeight,
        dpr = devicePixelRatio || 1;
      if (c.width !== W * dpr) {
        c.width = W * dpr;
        c.height = H * dpr;
      }
      const g = c.getContext("2d")!;
      g.setTransform(dpr, 0, 0, dpr, 0, 0);
      g.clearRect(0, 0, W, H);
      const now = buf.current.length ? buf.current[buf.current.length - 1].t : 0;
      const pts = buf.current.filter((p) => p.t >= now - spanRef.current);
      let lo = Infinity,
        hi = -Infinity;
      for (const p of pts) for (const x of p.v) if (x != null) (lo = Math.min(lo, x)), (hi = Math.max(hi, x));
      if (!isFinite(lo)) return;
      if (hi - lo < 1e-3) (hi += 0.5), (lo -= 0.5);
      const pad = (hi - lo) * 0.08;
      (lo -= pad), (hi += pad);
      const X = (t: number) => ((t - (now - spanRef.current)) / spanRef.current) * (W - 50) + 50;
      const Y = (v: number) => H - 14 - ((v - lo) / (hi - lo)) * (H - 24);
      g.strokeStyle = "#1e293b";
      g.fillStyle = "#64748b";
      g.font = "10px system-ui";
      for (let i = 0; i <= 4; i++) {
        const val = lo + ((hi - lo) * i) / 4;
        const y = Y(val);
        g.beginPath();
        g.moveTo(50, y);
        g.lineTo(W, y);
        g.stroke();
        g.fillText(val.toPrecision(4), 4, y + 3);
      }
      fieldsRef.current.forEach((_, k) => {
        g.strokeStyle = PALETTE[k % PALETTE.length];
        g.lineWidth = 1.5;
        g.beginPath();
        let started = false;
        for (const p of pts) {
          const val = p.v[k];
          if (val == null) continue;
          started ? g.lineTo(X(p.t), Y(val)) : g.moveTo(X(p.t), Y(val));
          started = true;
        }
        g.stroke();
      });
    };
    draw();
    return () => {
      dispose();
      cancelAnimationFrame(raf);
    };
  }, []);
  const spanRef = useRef(span);
  spanRef.current = span;

  if (!v) return <NoVehicle />;
  const t = telemetry.value[v.sysid] ?? {};
  const numericKeys = Object.keys(t)
    .flatMap((k) => (typeof t[k] === "number" ? [k] : Array.isArray(t[k]) && typeof t[k][0] === "number" ? t[k].map((_: any, i: number) => `${k}.${i}`) : []))
    .sort();
  const groups = GROUPS[v.autopilot === "px4" ? "px4" : `ardupilot:${v.family}`] ?? GROUPS["ardupilot:copter"];

  return (
    <div class="page split">
      <div class="content">
        <h3>Live graph</h3>
        <div class="row" style={{ marginBottom: "8px" }}>
          <select onChange={(e) => setFields(PRESETS[(e.target as HTMLSelectElement).value])}>
            {Object.keys(PRESETS).map((p) => (
              <option>{p}</option>
            ))}
          </select>
          <select
            value=""
            onChange={(e) => {
              const f = (e.target as HTMLSelectElement).value;
              if (f && !fields.includes(f)) setFields([...fields, f].slice(-6));
            }}
          >
            <option value="">+ add field…</option>
            {numericKeys.map((k) => (
              <option>{k}</option>
            ))}
          </select>
          <label>
            Span{" "}
            <select value={span} onChange={(e) => setSpan(+(e.target as HTMLSelectElement).value)}>
              {[10, 20, 60, 120].map((s) => (
                <option value={s}>{s} s</option>
              ))}
            </select>
          </label>
          <button onClick={() => setPaused(!paused)}>{paused ? "▶ Resume" : "⏸ Pause"}</button>
        </div>
        <canvas ref={canvas} class="graph" />
        <div class="legend" style={{ marginTop: "6px" }}>
          {fields.map((f, k) => (
            <span>
              <i style={{ background: PALETTE[k % PALETTE.length] }} />
              {f} <b class="mono">{pick(t, f)?.toFixed(3) ?? "—"}</b>
              <button class="small" onClick={() => setFields(fields.filter((x) => x !== f))}>✕</button>
            </span>
          ))}
        </div>
        <p class="muted">
          Telemetry at the rate the vehicle streams it (10–20 Hz). For tuning analysis use the on-board log (Logs page): it records the controllers at 400 Hz.
        </p>
      </div>
      <div class="content" style={{ borderLeft: "1px solid var(--line)" }}>
        <h3>Controller gains</h3>
        <p class="muted">Changes are written to the vehicle immediately. Change one gain at a time, in small steps.</p>
        {Object.entries(groups).map(([g, names]) => (
          <div class="panel">
            <h4 style={{ marginTop: 0 }}>{g}</h4>
            {names.map((n) => (
              <ParamField name={n} meta={meta} />
            ))}
          </div>
        ))}
      </div>
    </div>
  );
}

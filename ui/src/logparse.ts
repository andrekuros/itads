// Parsers for ArduPilot DataFlash (.bin) and PX4 ULog (.ulg) logs.
// Both produce the same columnar shape: series[msg][field] = number[],
// with a shared time column "t" in seconds.

export interface LogMsg {
  name: string;
  fields: string[];
  cols: Record<string, number[]>;
  text?: Record<string, string[]>; // string columns (e.g. MSG.Message)
}
export interface ParsedLog {
  kind: "dataflash" | "ulog";
  msgs: Record<string, LogMsg>;
  params: Record<string, number>;
  messages: { t: number; text: string }[];
  modes: { t: number; mode: number | string }[];
  duration: number;
}

const td = new TextDecoder("latin1");
const cstr = (b: Uint8Array) => {
  const z = b.indexOf(0);
  return td.decode(z >= 0 ? b.subarray(0, z) : b);
};

// ------------------------------------------------------------ DataFlash

const DF_SIZE: Record<string, number> = {
  a: 64, b: 1, B: 1, h: 2, H: 2, i: 4, I: 4, f: 4, d: 8, n: 4, N: 16, Z: 64, c: 2, C: 2, e: 4, E: 4, L: 4, M: 1, q: 8, Q: 8, g: 2,
};

interface DfFmt {
  name: string;
  len: number;
  format: string;
  cols: string[];
}

function f16(h: number): number {
  const s = h & 0x8000 ? -1 : 1, e = (h >> 10) & 0x1f, m = h & 0x3ff;
  if (e === 0) return s * 2 ** -14 * (m / 1024);
  if (e === 31) return m ? NaN : s * Infinity;
  return s * 2 ** (e - 15) * (1 + m / 1024);
}

export function parseDataflash(buf: ArrayBuffer): ParsedLog {
  const u8 = new Uint8Array(buf);
  const dv = new DataView(buf);
  const fmts = new Map<number, DfFmt>();
  fmts.set(128, { name: "FMT", len: 89, format: "BBnNZ", cols: ["Type", "Length", "Name", "Format", "Columns"] });
  const out: ParsedLog = { kind: "dataflash", msgs: {}, params: {}, messages: [], modes: [], duration: 0 };
  let t0 = -1, tl = 0;
  let p = 0;
  while (p + 3 <= u8.length) {
    if (u8[p] !== 0xa3 || u8[p + 1] !== 0x95) {
      p++;
      continue;
    }
    const type = u8[p + 2];
    const f = fmts.get(type);
    if (!f || p + f.len > u8.length) {
      p++;
      continue;
    }
    let o = p + 3;
    const vals: (number | string)[] = [];
    for (const c of f.format) {
      switch (c) {
        case "b": vals.push(dv.getInt8(o)); break;
        case "B": case "M": vals.push(u8[o]); break;
        case "h": vals.push(dv.getInt16(o, true)); break;
        case "H": vals.push(dv.getUint16(o, true)); break;
        case "i": vals.push(dv.getInt32(o, true)); break;
        case "I": vals.push(dv.getUint32(o, true)); break;
        case "f": vals.push(dv.getFloat32(o, true)); break;
        case "d": vals.push(dv.getFloat64(o, true)); break;
        case "c": vals.push(dv.getInt16(o, true) / 100); break;
        case "C": vals.push(dv.getUint16(o, true) / 100); break;
        case "e": vals.push(dv.getInt32(o, true) / 100); break;
        case "E": vals.push(dv.getUint32(o, true) / 100); break;
        case "L": vals.push(dv.getInt32(o, true) / 1e7); break;
        case "q": vals.push(Number(dv.getBigInt64(o, true))); break;
        case "Q": vals.push(Number(dv.getBigUint64(o, true))); break;
        case "g": vals.push(f16(dv.getUint16(o, true))); break;
        case "n": case "N": case "Z": vals.push(cstr(u8.subarray(o, o + DF_SIZE[c]))); break;
        case "a": vals.push(NaN); break;
        default: vals.push(NaN);
      }
      o += DF_SIZE[c] ?? 0;
    }
    p += f.len;
    if (type === 128) {
      const [t, len, name, format, cols] = vals as [number, number, string, string, string];
      fmts.set(t, { name, len, format, cols: cols.split(",") });
      continue;
    }
    if (f.name === "FMTU" || f.name === "UNIT" || f.name === "MULT") continue;
    let m = out.msgs[f.name];
    if (!m) {
      m = out.msgs[f.name] = { name: f.name, fields: [], cols: { t: [] } };
      f.cols.forEach((c, i) => {
        if (typeof vals[i] === "number") {
          m!.fields.push(c);
          m!.cols[c] = [];
        } else {
          (m!.text ??= {})[c] = [];
        }
      });
    }
    const ti = f.cols.indexOf("TimeUS");
    let t = ti >= 0 ? (vals[ti] as number) / 1e6 : tl;
    if (ti >= 0) {
      if (t0 < 0) t0 = t;
      t -= t0;
      tl = t;
    }
    m.cols.t.push(t);
    f.cols.forEach((c, i) => {
      if (m!.cols[c]) m!.cols[c].push(vals[i] as number);
      else m!.text?.[c]?.push(String(vals[i]));
    });
    if (f.name === "PARM") out.params[vals[f.cols.indexOf("Name")] as string] = vals[f.cols.indexOf("Value")] as number;
    if (f.name === "MSG") out.messages.push({ t, text: String(vals[f.cols.indexOf("Message")]) });
    if (f.name === "MODE") out.modes.push({ t, mode: vals[f.cols.indexOf("Mode")] as number });
  }
  out.duration = tl;
  return out;
}

// ------------------------------------------------------------ ULog

const UL_SIZE: Record<string, number> = {
  int8_t: 1, uint8_t: 1, bool: 1, char: 1, int16_t: 2, uint16_t: 2, int32_t: 4, uint32_t: 4, float: 4, int64_t: 8, uint64_t: 8, double: 8,
};

interface UlField {
  name: string;
  type: string;
  ofs: number;
}

export function parseUlog(buf: ArrayBuffer): ParsedLog {
  const u8 = new Uint8Array(buf);
  const dv = new DataView(buf);
  const magic = td.decode(u8.subarray(0, 7));
  if (!magic.startsWith("ULog")) throw new Error("not a ULog file");
  const formats = new Map<string, { field: string; type: string; arr: number }[]>();
  const subs = new Map<number, { name: string; flat: UlField[]; size: number }>();
  const out: ParsedLog = { kind: "ulog", msgs: {}, params: {}, messages: [], modes: [], duration: 0 };
  let t0 = -1, tl = 0;

  // Flattens a format into primitive fields with byte offsets.
  const layoutCache = new Map<string, { flat: UlField[]; size: number }>();
  function layout(fmt: string): { flat: UlField[]; size: number } {
    const c = layoutCache.get(fmt);
    if (c) return c;
    const flat: UlField[] = [];
    let ofs = 0;
    for (const f of formats.get(fmt) ?? []) {
      for (let k = 0; k < Math.max(1, f.arr); k++) {
        const nm = f.arr > 0 ? `${f.field}[${k}]` : f.field;
        if (UL_SIZE[f.type]) {
          if (!f.field.startsWith("_padding") && f.type !== "char") flat.push({ name: nm, type: f.type, ofs });
          ofs += UL_SIZE[f.type];
        } else {
          const sub = layout(f.type);
          for (const s of sub.flat) flat.push({ name: `${nm}.${s.name}`, type: s.type, ofs: ofs + s.ofs });
          ofs += sub.size;
        }
      }
    }
    const r = { flat, size: ofs };
    layoutCache.set(fmt, r);
    return r;
  }
  const readPrim = (type: string, o: number): number => {
    switch (type) {
      case "int8_t": return dv.getInt8(o);
      case "uint8_t": case "bool": return u8[o];
      case "int16_t": return dv.getInt16(o, true);
      case "uint16_t": return dv.getUint16(o, true);
      case "int32_t": return dv.getInt32(o, true);
      case "uint32_t": return dv.getUint32(o, true);
      case "float": return dv.getFloat32(o, true);
      case "double": return dv.getFloat64(o, true);
      case "int64_t": return Number(dv.getBigInt64(o, true));
      case "uint64_t": return Number(dv.getBigUint64(o, true));
    }
    return NaN;
  };

  let p = 16;
  while (p + 3 <= u8.length) {
    const size = dv.getUint16(p, true);
    const type = String.fromCharCode(u8[p + 2]);
    const b = p + 3;
    if (b + size > u8.length) break;
    if (type === "F") {
      const s = td.decode(u8.subarray(b, b + size));
      const [name, rest] = s.split(":");
      formats.set(
        name,
        rest
          .split(";")
          .filter(Boolean)
          .map((d) => {
            const [t, field] = d.split(" ");
            const m = t.match(/^(\w+)(?:\[(\d+)\])?$/)!;
            return { field, type: m[1], arr: m[2] ? +m[2] : 0 };
          }),
      );
    } else if (type === "A") {
      const multi = u8[b];
      const id = dv.getUint16(b + 1, true);
      const name = td.decode(u8.subarray(b + 3, b + size));
      const l = layout(name);
      subs.set(id, { name: multi ? `${name}_${multi}` : name, ...l });
    } else if (type === "D") {
      const id = dv.getUint16(b, true);
      const s = subs.get(id);
      if (s) {
        let m = out.msgs[s.name];
        if (!m) {
          m = out.msgs[s.name] = { name: s.name, fields: s.flat.filter((f) => f.name !== "timestamp").map((f) => f.name), cols: { t: [] } };
          for (const f of s.flat) if (f.name !== "timestamp") m.cols[f.name] = [];
        }
        let t = 0;
        for (const f of s.flat) {
          const v = readPrim(f.type, b + 2 + f.ofs);
          if (f.name === "timestamp") t = v / 1e6;
          else m.cols[f.name].push(v);
        }
        if (t0 < 0) t0 = t;
        t -= t0;
        tl = Math.max(tl, t);
        m.cols.t.push(t);
        if (s.name === "vehicle_status") {
          const nav = m.cols["nav_state"];
          const prev = out.modes[out.modes.length - 1];
          const cur = nav[nav.length - 1];
          if (!prev || prev.mode !== cur) out.modes.push({ t, mode: cur });
        }
      }
    } else if (type === "L") {
      const ts = Number(dv.getBigUint64(b + 1, true)) / 1e6;
      out.messages.push({ t: t0 < 0 ? 0 : ts - t0, text: td.decode(u8.subarray(b + 9, b + size)) });
    } else if (type === "P") {
      const klen = u8[b];
      const key = td.decode(u8.subarray(b + 1, b + 1 + klen));
      const [t, name] = key.split(" ");
      out.params[name] = t === "float" ? dv.getFloat32(b + 1 + klen, true) : dv.getInt32(b + 1 + klen, true);
    }
    p = b + size;
  }
  out.duration = tl;
  return out;
}

export function parseLog(buf: ArrayBuffer, name = ""): ParsedLog {
  const head = new Uint8Array(buf, 0, Math.min(8, buf.byteLength));
  if (name.endsWith(".ulg") || td.decode(head).startsWith("ULog")) return parseUlog(buf);
  return parseDataflash(buf);
}

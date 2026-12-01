//! PX4 events protocol (MAVLink `EVENT`): decodes event ids and packed
//! arguments into readable text using PX4's generated metadata
//! (`build/<target>/events/all_events.json`, bundled in assets/).
//! This is where PX4 explains *why* arming was refused.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value;

struct Def {
    message: String,
    args: Vec<String>, // type names
    ns: String,
}

struct Enum {
    base: String,
    bitfield: bool,
    entries: Vec<(u64, String)>,
}

struct Defs {
    events: HashMap<u32, Def>,
    enums: HashMap<String, Enum>, // "ns::name"
}

static DEFS: OnceLock<Defs> = OnceLock::new();

fn defs() -> &'static Defs {
    DEFS.get_or_init(|| {
        let v: Value = serde_json::from_str(include_str!("../assets/px4_events.json")).unwrap_or(Value::Null);
        let mut events = HashMap::new();
        let mut enums = HashMap::new();
        if let Some(comps) = v["components"].as_object() {
            for (cid, c) in comps {
                let cid: u32 = cid.parse().unwrap_or(0);
                let ns = c["namespace"].as_str().unwrap_or("").to_string();
                if let Some(es) = c["enums"].as_object() {
                    for (name, e) in es {
                        let mut entries: Vec<(u64, String)> = e["entries"]
                            .as_object()
                            .map(|m| {
                                m.iter()
                                    .map(|(k, x)| (k.parse().unwrap_or(0), x["description"].as_str().or(x["name"].as_str()).unwrap_or("").to_string()))
                                    .collect()
                            })
                            .unwrap_or_default();
                        entries.sort();
                        enums.insert(
                            format!("{ns}::{name}"),
                            Enum { base: e["type"].as_str().unwrap_or("uint8_t").to_string(), bitfield: e["is_bitfield"].as_bool().unwrap_or(false), entries },
                        );
                    }
                }
                if let Some(groups) = c["event_groups"].as_object() {
                    for g in groups.values() {
                        if let Some(evs) = g["events"].as_object() {
                            for (id, e) in evs {
                                let sub: u32 = id.parse().unwrap_or(0);
                                let args = e["arguments"]
                                    .as_array()
                                    .map(|a| a.iter().map(|x| x["type"].as_str().unwrap_or("uint8_t").to_string()).collect())
                                    .unwrap_or_default();
                                events.insert(
                                    (cid << 24) | sub,
                                    Def { message: e["message"].as_str().unwrap_or("").to_string(), args, ns: ns.clone() },
                                );
                            }
                        }
                    }
                }
            }
        }
        Defs { events, enums }
    })
}

#[derive(Clone, Copy)]
enum Arg {
    U(u64),
    I(i64),
    F(f64),
}

fn size_of(t: &str) -> usize {
    match t {
        "uint8_t" | "int8_t" | "bool" => 1,
        "uint16_t" | "int16_t" => 2,
        "uint32_t" | "int32_t" | "float" => 4,
        "uint64_t" | "int64_t" => 8,
        _ => 1,
    }
}

fn read(t: &str, b: &[u8]) -> Arg {
    let mut x = [0u8; 8];
    x[..b.len()].copy_from_slice(b);
    let u = u64::from_le_bytes(x);
    match t {
        "float" => Arg::F(f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64),
        "int8_t" => Arg::I(b[0] as i8 as i64),
        "int16_t" => Arg::I(i16::from_le_bytes([b[0], b[1]]) as i64),
        "int32_t" => Arg::I(i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i64),
        "int64_t" => Arg::I(u as i64),
        _ => Arg::U(u),
    }
}

pub fn known() -> usize {
    defs().events.len()
}

/// Decodes an EVENT. Returns None for ids not in the metadata.
pub fn decode(id: u32, args: &[u8]) -> Option<String> {
    let d = defs();
    let def = d.events.get(&id)?;
    // Unpack arguments; enums resolve to their underlying type.
    let mut vals: Vec<(Arg, Option<&Enum>)> = vec![];
    let mut ofs = 0;
    for t in &def.args {
        let key = if t.contains("::") { t.clone() } else { format!("{}::{}", def.ns, t) };
        let en = d.enums.get(&key);
        let base = en.map(|e| e.base.as_str()).unwrap_or(t.as_str());
        let n = size_of(base);
        if ofs + n > args.len() {
            break;
        }
        vals.push((read(base, &args[ofs..ofs + n]), en));
        ofs += n;
    }
    Some(format_message(&def.message, &vals))
}

fn fmt_arg(a: Arg, en: Option<&Enum>, spec: &str) -> String {
    if let (Some(e), Arg::U(u)) = (en, a) {
        if e.bitfield {
            let names: Vec<&str> = e.entries.iter().filter(|(b, _)| *b != 0 && u & b == *b).map(|(_, n)| n.as_str()).collect();
            return names.join(", ");
        }
        return e.entries.iter().find(|(v, _)| *v == u).map(|(_, n)| n.clone()).unwrap_or_else(|| u.to_string());
    }
    // spec examples: ".1", ".1m", "m", ".2m/s", "m_v", "C"
    let prec: Option<usize> = spec.strip_prefix('.').and_then(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok());
    let unit: String = spec.trim_start_matches('.').trim_start_matches(|c: char| c.is_ascii_digit()).replace("_v", "").to_string();
    let num = match (a, prec) {
        (Arg::F(f), Some(p)) => format!("{f:.p$}"),
        (Arg::F(f), None) => format!("{}", (f * 1000.0).round() / 1000.0),
        (Arg::U(u), _) => u.to_string(),
        (Arg::I(i), _) => i.to_string(),
    };
    if unit.is_empty() { num } else { format!("{num} {unit}") }
}

fn format_message(msg: &str, vals: &[(Arg, Option<&Enum>)]) -> String {
    let mut out = String::new();
    let mut chars = msg.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            let mut inner = String::new();
            for d in chars.by_ref() {
                if d == '}' {
                    break;
                }
                inner.push(d);
            }
            let digits: String = inner.chars().take_while(|c| c.is_ascii_digit()).collect();
            let spec = inner[digits.len()..].trim_start_matches(':');
            match digits.parse::<usize>().ok().and_then(|i| vals.get(i.wrapping_sub(1))) {
                Some((a, en)) => out.push_str(&fmt_arg(*a, *en, spec)),
                None => out.push_str(&format!("{{{inner}}}")),
            }
        } else {
            out.push(c);
        }
    }
    strip_tags(&out)
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calibration_progress() {
        // common component (0), event 1100: "Calibration progress: {2}%"
        let s = decode(1100, &[1, 42, 0, 0]).unwrap();
        assert_eq!(s, "Calibration progress: 42%");
    }
    #[test]
    fn loads_px4_events() {
        assert!(defs().events.len() > 300);
        assert!(defs().enums.contains_key("px4::navigation_mode_group_t"));
    }
}

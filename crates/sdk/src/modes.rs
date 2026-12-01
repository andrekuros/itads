//! Flight-mode tables for ArduPilot (per vehicle family) and PX4.
//!
//! ArduPilot puts the mode number straight in `custom_mode`. PX4 packs
//! `main_mode << 16 | sub_mode << 24`. Both are set with MAV_CMD_DO_SET_MODE.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Autopilot {
    Ardupilot,
    Px4,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    Copter,
    Plane,
    Rover,
    Sub,
    Other,
}

pub fn family_from_mavtype(t: u32) -> Family {
    match t {
        // QUADROTOR, COAXIAL, HELICOPTER, HEXAROTOR, OCTOROTOR, TRICOPTER, DODECAROTOR, DECAROTOR
        2 | 3 | 4 | 13 | 14 | 15 | 29 | 35 => Family::Copter,
        // FIXED_WING, VTOL types
        1 | 19 | 20 | 21 | 22 | 23 | 24 | 25 => Family::Plane,
        10 | 11 => Family::Rover, // GROUND_ROVER, SURFACE_BOAT
        12 => Family::Sub,
        _ => Family::Other,
    }
}

const COPTER: &[(u32, &str)] = &[
    (0, "STABILIZE"), (1, "ACRO"), (2, "ALT_HOLD"), (3, "AUTO"), (4, "GUIDED"),
    (5, "LOITER"), (6, "RTL"), (7, "CIRCLE"), (9, "LAND"), (11, "DRIFT"),
    (13, "SPORT"), (14, "FLIP"), (15, "AUTOTUNE"), (16, "POSHOLD"), (17, "BRAKE"),
    (18, "THROW"), (19, "AVOID_ADSB"), (20, "GUIDED_NOGPS"), (21, "SMART_RTL"),
    (22, "FLOWHOLD"), (23, "FOLLOW"), (24, "ZIGZAG"), (25, "SYSTEMID"),
    (26, "AUTOROTATE"), (27, "AUTO_RTL"), (28, "TURTLE"),
];
const PLANE: &[(u32, &str)] = &[
    (0, "MANUAL"), (1, "CIRCLE"), (2, "STABILIZE"), (3, "TRAINING"), (4, "ACRO"),
    (5, "FBWA"), (6, "FBWB"), (7, "CRUISE"), (8, "AUTOTUNE"), (10, "AUTO"),
    (11, "RTL"), (12, "LOITER"), (13, "TAKEOFF"), (14, "AVOID_ADSB"), (15, "GUIDED"),
    (17, "QSTABILIZE"), (18, "QHOVER"), (19, "QLOITER"), (20, "QLAND"), (21, "QRTL"),
    (22, "QAUTOTUNE"), (23, "QACRO"), (24, "THERMAL"), (25, "LOITER_ALT_QLAND"),
];
const ROVER: &[(u32, &str)] = &[
    (0, "MANUAL"), (1, "ACRO"), (3, "STEERING"), (4, "HOLD"), (5, "LOITER"),
    (6, "FOLLOW"), (7, "SIMPLE"), (8, "DOCK"), (9, "CIRCLE"), (10, "AUTO"),
    (11, "RTL"), (12, "SMART_RTL"), (15, "GUIDED"),
];
const SUB: &[(u32, &str)] = &[
    (0, "STABILIZE"), (1, "ACRO"), (2, "ALT_HOLD"), (3, "AUTO"), (4, "GUIDED"),
    (7, "CIRCLE"), (9, "SURFACE"), (16, "POSHOLD"), (19, "MANUAL"), (20, "MOTOR_DETECT"),
];

/// PX4 modes as (main, sub, name).
const PX4: &[(u32, u32, &str)] = &[
    (1, 0, "MANUAL"), (2, 0, "ALTITUDE"), (3, 0, "POSITION"), (5, 0, "ACRO"),
    (6, 0, "OFFBOARD"), (7, 0, "STABILIZED"),
    (4, 2, "TAKEOFF"), (4, 3, "HOLD"), (4, 4, "MISSION"), (4, 5, "RETURN"),
    (4, 6, "LAND"), (4, 8, "FOLLOW"), (4, 9, "PRECLAND"), (4, 1, "READY"),
];

fn ap_table(f: Family) -> &'static [(u32, &'static str)] {
    match f {
        Family::Plane => PLANE,
        Family::Rover => ROVER,
        Family::Sub => SUB,
        _ => COPTER,
    }
}

pub fn mode_name(ap: Autopilot, f: Family, custom_mode: u32) -> String {
    match ap {
        Autopilot::Px4 => {
            let main = (custom_mode >> 16) & 0xff;
            let sub = (custom_mode >> 24) & 0xff;
            PX4.iter()
                .find(|(m, s, _)| *m == main && (*s == sub || (main != 4 && *s == 0)))
                .map(|(_, _, n)| n.to_string())
                .unwrap_or_else(|| format!("PX4({main}/{sub})"))
        }
        _ => ap_table(f)
            .iter()
            .find(|(n, _)| *n == custom_mode)
            .map(|(_, s)| s.to_string())
            .unwrap_or_else(|| format!("MODE({custom_mode})")),
    }
}

/// Mode names selectable for this vehicle, in display order.
pub fn available_modes(ap: Autopilot, f: Family) -> Vec<String> {
    match ap {
        Autopilot::Px4 => PX4
            .iter()
            .filter(|(_, _, n)| *n != "READY")
            .map(|(_, _, n)| n.to_string())
            .collect(),
        _ => ap_table(f).iter().map(|(_, n)| n.to_string()).collect(),
    }
}

/// Parameters for MAV_CMD_DO_SET_MODE: (param1, param2, param3).
pub fn set_mode_params(ap: Autopilot, f: Family, name: &str) -> Option<(f32, f32, f32)> {
    let name = name.to_ascii_uppercase();
    match ap {
        Autopilot::Px4 => PX4
            .iter()
            .find(|(_, _, n)| *n == name)
            .map(|(m, s, _)| (1.0, *m as f32, *s as f32)),
        _ => ap_table(f)
            .iter()
            .find(|(_, n)| *n == name)
            .map(|(n, _)| (1.0, *n as f32, 0.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_px4() {
        let (_, m, s) = set_mode_params(Autopilot::Px4, Family::Copter, "mission").unwrap();
        let cm = ((s as u32) << 24) | ((m as u32) << 16);
        assert_eq!(mode_name(Autopilot::Px4, Family::Copter, cm), "MISSION");
        assert_eq!(mode_name(Autopilot::Px4, Family::Copter, 3 << 16), "POSITION");
    }
    #[test]
    fn roundtrip_copter() {
        let (_, n, _) = set_mode_params(Autopilot::Ardupilot, Family::Copter, "GUIDED").unwrap();
        assert_eq!(mode_name(Autopilot::Ardupilot, Family::Copter, n as u32), "GUIDED");
        assert_eq!(mode_name(Autopilot::Ardupilot, Family::Plane, 10), "AUTO");
    }
}

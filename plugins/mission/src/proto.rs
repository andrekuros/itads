//! MAVLink mission protocol (mission, geofence and rally point lists).
//!
//! ArduPilot stores the home position as item 0 of the mission list; we hide
//! that difference so the UI always works with "real" items only.

use std::time::{Duration, Instant};

use itads_sdk::mavlink::dialects::ardupilotmega::*;
use itads_sdk::prelude::FromPrimitive;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use itads_sdk::{Reply as Waiter, VehicleCtx as Ctx};
use itads_sdk::modes::Autopilot;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Item {
    pub command: u16,
    #[serde(default = "default_frame")]
    pub frame: u8,
    #[serde(default)]
    pub p1: f32,
    #[serde(default)]
    pub p2: f32,
    #[serde(default)]
    pub p3: f32,
    #[serde(default)]
    pub p4: f32,
    /// Latitude (deg) for global frames, metres for local frames.
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub z: f32,
    #[serde(default = "one")]
    pub autocontinue: u8,
}
fn default_frame() -> u8 {
    3
}
fn one() -> u8 {
    1
}

fn is_global(frame: u8) -> bool {
    matches!(frame, 0 | 3 | 5 | 6 | 10 | 11)
}

impl Item {
    fn to_mav(&self, seq: u16, sysid: u8, compid: u8, mtype: MavMissionType) -> MISSION_ITEM_INT_DATA {
        let scale = if is_global(self.frame) { 1e7 } else { 1e4 };
        MISSION_ITEM_INT_DATA {
            param1: self.p1,
            param2: self.p2,
            param3: self.p3,
            param4: self.p4,
            x: (self.x * scale).round() as i32,
            y: (self.y * scale).round() as i32,
            z: self.z,
            seq,
            command: MavCmd::from_u16(self.command).unwrap_or(MavCmd::MAV_CMD_NAV_WAYPOINT),
            target_system: sysid,
            target_component: compid,
            frame: MavFrame::from_u8(self.frame).unwrap_or(MavFrame::MAV_FRAME_GLOBAL_RELATIVE_ALT),
            current: 0,
            autocontinue: self.autocontinue,
            mission_type: mtype,
        }
    }
    fn from_mav(d: &MISSION_ITEM_INT_DATA) -> Self {
        let frame = d.frame as u8;
        let scale = if is_global(frame) { 1e7 } else { 1e4 };
        Item {
            command: d.command as u16,
            frame,
            p1: d.param1,
            p2: d.param2,
            p3: d.param3,
            p4: d.param4,
            x: d.x as f64 / scale,
            y: d.y as f64 / scale,
            z: d.z,
            autocontinue: d.autocontinue,
        }
    }
}

enum Dir {
    Download { count: Option<u16>, got: Vec<MISSION_ITEM_INT_DATA> },
    Upload { items: Vec<MISSION_ITEM_INT_DATA>, requested: bool },
    Clear,
}

struct Transfer {
    mtype: MavMissionType,
    dir: Dir,
    deadline: Instant,
    tries: u8,
    waiter: Waiter,
    started: Instant,
}

#[derive(Default)]
pub struct MissionState {
    t: Option<Transfer>,
}

const TIMEOUT: Duration = Duration::from_millis(1500);

fn mtype_of(n: u8) -> MavMissionType {
    MavMissionType::from_u8(n).unwrap_or(MavMissionType::MAV_MISSION_TYPE_MISSION)
}

impl MissionState {
    pub fn busy(&self) -> bool {
        self.t.is_some()
    }

    pub fn download(&mut self, ctx: &mut Ctx, mtype: u8, waiter: Waiter) {
        if self.busy() {
            return ctx.reply_err(waiter, "a mission transfer is already running");
        }
        let mtype = mtype_of(mtype);
        self.t = Some(Transfer {
            mtype,
            dir: Dir::Download { count: None, got: vec![] },
            deadline: Instant::now() + TIMEOUT,
            tries: 0,
            waiter,
            started: Instant::now(),
        });
        ctx.send(MavMessage::MISSION_REQUEST_LIST(MISSION_REQUEST_LIST_DATA {
            target_system: ctx.sysid,
            target_component: ctx.compid,
            mission_type: mtype,
        }));
    }

    pub fn upload(
        &mut self,
        ctx: &mut Ctx,
        mtype: u8,
        items: Vec<Item>,
        autopilot: Autopilot,
        home: Option<(f64, f64, f64)>,
        here: Option<(f64, f64, f64)>,
        waiter: Waiter,
    ) {
        if self.busy() {
            return ctx.reply_err(waiter, "a mission transfer is already running");
        }
        let mt = mtype_of(mtype);
        let mut list = items;
        if autopilot == Autopilot::Ardupilot && mt == MavMissionType::MAV_MISSION_TYPE_MISSION {
            // Item 0 is replaced by the real home on the vehicle; send the best
            // position we know so a stale or 0,0 placeholder never shows up later.
            let (lat, lon, alt) = home.or(here).unwrap_or((0.0, 0.0, 0.0));
            list.insert(0, Item { command: 16, frame: 0, p1: 0.0, p2: 0.0, p3: 0.0, p4: 0.0, x: lat, y: lon, z: alt as f32, autocontinue: 1 });
        }
        let items: Vec<_> = list
            .iter()
            .enumerate()
            .map(|(i, it)| it.to_mav(i as u16, ctx.sysid, ctx.compid, mt))
            .collect();
        let count = items.len() as u16;
        self.t = Some(Transfer {
            mtype: mt,
            dir: Dir::Upload { items, requested: false },
            deadline: Instant::now() + TIMEOUT,
            tries: 0,
            waiter,
            started: Instant::now(),
        });
        if count == 0 {
            // An empty upload is a clear.
            self.t.as_mut().unwrap().dir = Dir::Clear;
            ctx.send(MavMessage::MISSION_CLEAR_ALL(MISSION_CLEAR_ALL_DATA {
                target_system: ctx.sysid,
                target_component: ctx.compid,
                mission_type: mt,
            }));
            return;
        }
        ctx.send(MavMessage::MISSION_COUNT(MISSION_COUNT_DATA {
            count,
            target_system: ctx.sysid,
            target_component: ctx.compid,
            mission_type: mt,
            opaque_id: 0,
        }));
    }

    pub fn clear(&mut self, ctx: &mut Ctx, mtype: u8, waiter: Waiter) {
        if self.busy() {
            return ctx.reply_err(waiter, "a mission transfer is already running");
        }
        let mt = mtype_of(mtype);
        self.t = Some(Transfer { mtype: mt, dir: Dir::Clear, deadline: Instant::now() + TIMEOUT, tries: 0, waiter, started: Instant::now() });
        ctx.send(MavMessage::MISSION_CLEAR_ALL(MISSION_CLEAR_ALL_DATA {
            target_system: ctx.sysid,
            target_component: ctx.compid,
            mission_type: mt,
        }));
    }

    fn request(ctx: &mut Ctx, seq: u16, mt: MavMissionType) {
        ctx.send(MavMessage::MISSION_REQUEST_INT(MISSION_REQUEST_INT_DATA {
            seq,
            target_system: ctx.sysid,
            target_component: ctx.compid,
            mission_type: mt,
        }));
    }

    fn progress(ctx: &mut Ctx, t: &Transfer, done: usize, total: usize) {
        ctx.publish("mission.progress", json!({"sysid": ctx.sysid, "mission_type": t.mtype as u8, "done": done, "total": total}));
    }

    /// Feeds a mission-protocol message. `autopilot` decides home-item stripping.
    pub fn on_msg(&mut self, ctx: &mut Ctx, msg: &MavMessage, autopilot: Autopilot) {
        let Some(t) = self.t.as_mut() else { return };
        match (msg, &mut t.dir) {
            (MavMessage::MISSION_COUNT(d), Dir::Download { count, got }) if d.mission_type == t.mtype => {
                if count.is_none() {
                    *count = Some(d.count);
                    got.clear();
                }
                t.deadline = Instant::now() + TIMEOUT;
                t.tries = 0;
                if d.count == 0 {
                    ctx.send(ack(ctx.sysid, ctx.compid, t.mtype));
                    let t = self.t.take().unwrap();
                    ctx.reply(t.waiter, json!({"items": [], "home": null, "mission_type": t.mtype as u8}));
                } else {
                    Self::request(ctx, 0, t.mtype);
                }
            }
            (MavMessage::MISSION_ITEM_INT(d), Dir::Download { count: Some(n), got }) if d.mission_type == t.mtype => {
                let n = *n;
                if d.seq as usize == got.len() {
                    got.push(d.clone());
                    t.deadline = Instant::now() + TIMEOUT;
                    t.tries = 0;
                    let done = got.len();
                    if done % 5 == 0 {
                        let total = n as usize;
                        Self::progress(ctx, self.t.as_ref().unwrap(), done, total);
                    }
                    let t = self.t.as_mut().unwrap();
                    if done as u16 >= n {
                        ctx.send(ack(ctx.sysid, ctx.compid, t.mtype));
                        let t = self.t.take().unwrap();
                        let Dir::Download { got, .. } = t.dir else { unreachable!() };
                        let mut items: Vec<Item> = got.iter().map(Item::from_mav).collect();
                        let mut home = Value::Null;
                        if autopilot == Autopilot::Ardupilot && t.mtype == MavMissionType::MAV_MISSION_TYPE_MISSION && !items.is_empty() {
                            let h = items.remove(0);
                            home = json!({"lat": h.x, "lon": h.y, "alt": h.z});
                        }
                        tracing::info!("sys {}: downloaded {} items in {:.2}s", ctx.sysid, items.len(), t.started.elapsed().as_secs_f32());
                        ctx.reply(t.waiter, json!({"items": items, "home": home, "mission_type": t.mtype as u8}));
                    } else {
                        Self::request(ctx, done as u16, t.mtype);
                    }
                }
            }
            (MavMessage::MISSION_REQUEST_INT(MISSION_REQUEST_INT_DATA { seq, mission_type, .. }), Dir::Upload { items, requested })
            | (MavMessage::MISSION_REQUEST(MISSION_REQUEST_DATA { seq, mission_type, .. }), Dir::Upload { items, requested })
                if *mission_type == t.mtype =>
            {
                *requested = true;
                t.deadline = Instant::now() + Duration::from_secs(3);
                t.tries = 0;
                if let Some(it) = items.get(*seq as usize) {
                    let total = items.len();
                    ctx.send(MavMessage::MISSION_ITEM_INT(it.clone()));
                    if (*seq as usize + 1) % 5 == 0 || *seq as usize + 1 == total {
                        let s = *seq as usize + 1;
                        Self::progress(ctx, self.t.as_ref().unwrap(), s, total);
                    }
                }
            }
            (MavMessage::MISSION_ACK(d), Dir::Upload { .. } | Dir::Clear) if d.mission_type == t.mtype => {
                let t = self.t.take().unwrap();
                if d.mavtype == MavMissionResult::MAV_MISSION_ACCEPTED {
                    tracing::info!("sys {}: mission write accepted in {:.2}s", ctx.sysid, t.started.elapsed().as_secs_f32());
                    ctx.reply(t.waiter, json!({"accepted": true}));
                } else {
                    ctx.reply_err(t.waiter, &format!("vehicle rejected: {:?}", d.mavtype));
                }
            }
            (MavMessage::MISSION_ACK(d), Dir::Download { .. }) if d.mission_type == t.mtype => {
                let t = self.t.take().unwrap();
                ctx.reply_err(t.waiter, &format!("vehicle aborted download: {:?}", d.mavtype));
            }
            _ => {}
        }
    }

    pub fn tick(&mut self, ctx: &mut Ctx) {
        let Some(t) = self.t.as_mut() else { return };
        if Instant::now() < t.deadline {
            return;
        }
        t.tries += 1;
        t.deadline = Instant::now() + TIMEOUT;
        if t.tries > 5 {
            let t = self.t.take().unwrap();
            return ctx.reply_err(t.waiter, "mission transfer timed out");
        }
        let mt = t.mtype;
        match &t.dir {
            Dir::Download { count: None, .. } => ctx.send(MavMessage::MISSION_REQUEST_LIST(MISSION_REQUEST_LIST_DATA {
                target_system: ctx.sysid,
                target_component: ctx.compid,
                mission_type: mt,
            })),
            Dir::Download { got, .. } => Self::request(ctx, got.len() as u16, mt),
            Dir::Upload { items, .. } => ctx.send(MavMessage::MISSION_COUNT(MISSION_COUNT_DATA {
                count: items.len() as u16,
                target_system: ctx.sysid,
                target_component: ctx.compid,
                mission_type: mt,
                opaque_id: 0,
            })),
            Dir::Clear => ctx.send(MavMessage::MISSION_CLEAR_ALL(MISSION_CLEAR_ALL_DATA {
                target_system: ctx.sysid,
                target_component: ctx.compid,
                mission_type: mt,
            })),
        }
    }
}

fn ack(sysid: u8, compid: u8, mt: MavMissionType) -> MavMessage {
    MavMessage::MISSION_ACK(MISSION_ACK_DATA {
        target_system: sysid,
        target_component: compid,
        mavtype: MavMissionResult::MAV_MISSION_ACCEPTED,
        mission_type: mt,
        opaque_id: 0,
    })
}

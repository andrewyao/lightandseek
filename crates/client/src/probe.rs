//! The plain-JSON state behind `window.__lightseek.state()`, for automated
//! browser checks. Positions are `game` ground coordinates: `x` is world X
//! and `y` is world Z.

use serde::Serialize;

use crate::minimap::{self, Blip};
use crate::ui::{Camera, Screen};
use game::{Phase, PlayerId, ViewState};

#[derive(Debug, Serialize)]
pub struct Probe {
    pub screen: String,
    /// "follow", or "spectate" with `watching` set.
    pub camera: String,
    pub watching: Option<u32>,
    pub phase: String,
    pub winner: Option<String>,
    pub you: Option<u32>,
    pub role: Option<String>,
    pub status: Option<String>,
    pub host: Option<u32>,
    pub seeker: Option<u32>,
    /// The lobby's balance, -100 (hiders) to 100 (seekers).
    pub balance: i8,
    pub roster: Vec<Member>,
    pub avatars: Vec<Avatar>,
    pub world: Option<World>,
    pub hiders_left: usize,
    pub seconds_left: f32,
    pub blind: bool,
    /// Your meters, 0 to 1, while you are in play.
    pub food: Option<f32>,
    pub water: Option<f32>,
    /// How far through eating the food underfoot, 0 to 1.
    pub chew: Option<f32>,
    /// You stand in the danger zone or the arena's hazard, the seconds you
    /// have left there, and what would kill you.
    pub danger: bool,
    pub danger_left: Option<f32>,
    pub threat: Option<String>,
    /// The arena's hazard as it lies now, such as `Fog { center, radius }`.
    pub hazard: Option<String>,
    /// The safe zone's centre (x, z), half widths (x, z), and ceiling.
    pub zone: Option<[f32; 5]>,
    /// Ripe food as `[x, y]`, with the dish's name alongside.
    pub ripe_food: Vec<[f32; 2]>,
    pub ripe_dishes: Vec<&'static str>,
    /// Full flasks as `[x, y]`, and the potion at work on you.
    pub flasks: Vec<[f32; 2]>,
    pub potion: Option<String>,
    /// Stocked racks as `[x, y]`, with the weapon's kind alongside.
    pub racks: Vec<[f32; 2]>,
    pub rack_weapons: Vec<String>,
    /// The weapon you hold and its shots left.
    pub weapon: Option<String>,
    pub ammo: u8,
    /// The minimap's blips in its local metres (you at the origin, the
    /// camera looking toward -y, +x to the right), while it shows.
    pub minimap: Option<Vec<Blip>>,
    pub gpu: String,
}

#[derive(Debug, Serialize)]
pub struct Member {
    pub id: u32,
    pub name: String,
    pub control: String,
    pub seat: String,
    pub link: String,
}

#[derive(Debug, Serialize)]
pub struct Avatar {
    pub id: u32,
    pub me: bool,
    pub x: f32,
    pub y: f32,
    /// Feet height above the ground.
    pub up: f32,
    pub vy: f32,
    pub yaw: f32,
    pub role: String,
    pub status: String,
    /// The weapon in hand, as everyone sees it.
    pub armed: Option<String>,
    /// Its district, numbered from 0, while a pact holds.
    pub district: Option<u8>,
}

#[derive(Debug, Serialize)]
pub struct World {
    pub kind: String,
    pub solids: usize,
    pub props: usize,
    /// Each launch pad as `[x, y, height]`.
    pub pads: Vec<[f32; 3]>,
    /// Each spring as `[x, y, radius]`.
    pub springs: Vec<[f32; 3]>,
}

fn name(v: impl std::fmt::Debug) -> String {
    format!("{v:?}")
}

/// `yaw` is the camera's, which turns the minimap.
pub fn probe(view: Option<&ViewState<'_>>, camera: Camera, yaw: f32, gpu: &str) -> Probe {
    let (camera, watching) = match camera {
        Camera::Follow => ("follow", None),
        Camera::Spectate(PlayerId(id)) => ("spectate", Some(id)),
    };
    let mut p = Probe {
        screen: name(Screen::of(view)),
        camera: camera.into(),
        watching,
        phase: "Connecting".into(),
        winner: None,
        you: None,
        role: None,
        status: None,
        host: None,
        seeker: None,
        balance: 0,
        roster: Vec::new(),
        avatars: Vec::new(),
        world: None,
        hiders_left: 0,
        seconds_left: 0.0,
        blind: false,
        food: None,
        water: None,
        chew: None,
        danger: false,
        threat: None,
        hazard: None,
        danger_left: None,
        zone: None,
        ripe_food: Vec::new(),
        ripe_dishes: Vec::new(),
        flasks: Vec::new(),
        potion: None,
        racks: Vec::new(),
        rack_weapons: Vec::new(),
        weapon: None,
        ammo: 0,
        minimap: None,
        gpu: gpu.into(),
    };
    let Some(v) = view else { return p };
    p.phase = match v.phase {
        Phase::Lobby => "Lobby",
        Phase::Hiding { .. } => "Hiding",
        Phase::Seeking { .. } => "Seeking",
        Phase::Results { winner, .. } => {
            p.winner = Some(name(winner));
            "Results"
        }
    }
    .into();
    p.you = Some(v.you.0);
    p.role = v.me.map(|m| name(m.role));
    p.status = v.me.map(|m| name(m.status));
    p.host = v.host.map(|h| h.0);
    p.seeker = v.seeker.map(|s| s.0);
    p.balance = v.config.balance;
    p.roster = v
        .roster
        .iter()
        .map(|m| Member {
            id: m.id.0,
            name: m.name.clone(),
            control: name(m.control),
            seat: name(m.seat),
            link: name(m.link),
        })
        .collect();
    p.avatars =
        v.me.iter()
            .chain(&v.others)
            .map(|a| Avatar {
                id: a.id.0,
                me: a.id == v.you,
                x: a.body.pos.x,
                y: a.body.pos.y,
                up: a.body.y,
                vy: a.body.vy,
                yaw: a.body.yaw,
                role: name(a.role),
                status: name(a.status),
                armed: a.armed.map(name),
                district: a.district.map(|d| d.0),
            })
            .collect();
    p.world = v.world.map(|w| World {
        kind: name(w.kind),
        solids: w.solids.len(),
        props: w.props.len(),
        pads: w
            .pads
            .iter()
            .map(|d| [d.center.x, d.center.y, d.y])
            .collect(),
        springs: w
            .springs
            .iter()
            .map(|s| [s.center.x, s.center.y, s.radius])
            .collect(),
    });
    p.food = v.vitals.map(|v| v.food);
    p.water = v.vitals.map(|v| v.water);
    p.danger = v.threat.is_some();
    p.danger_left = v
        .vitals
        .zip(v.threat)
        .map(|(vitals, t)| vitals.danger_left(t.harm));
    p.threat = v.threat.map(|t| name(t.cause));
    p.hazard = v.hazard.map(name);
    p.zone = v
        .zone
        .map(|z| [z.center.x, z.center.y, z.half.x, z.half.y, z.ceiling]);
    p.chew = v.vitals.map(|v| v.chew);
    p.ripe_food = v.food.iter().map(|f| [f.at.x, f.at.z]).collect();
    p.ripe_dishes = v
        .food
        .iter()
        .map(|f| crate::ui::dish_name(f.dish))
        .collect();
    p.flasks = v.flasks.iter().map(|f| [f.at.x, f.at.z]).collect();
    p.racks = v.racks.iter().map(|r| [r.at.x, r.at.z]).collect();
    p.rack_weapons = v.racks.iter().map(|r| name(r.weapon)).collect();
    p.weapon = v.arms.map(|a| name(a.weapon));
    p.ammo = v.arms.map_or(0, |a| a.ammo);
    p.potion = v
        .vitals
        .and_then(|v| v.effect)
        .map(|e| format!("{:?}", e.potion));
    p.hiders_left = v.hiders_left;
    p.seconds_left = v.seconds_left;
    p.blind = v.blind();
    p.minimap = minimap::build(v, yaw).map(|m| m.blips);
    p
}

#[cfg(test)]
mod tests {
    use game::{Event, LobbyConfig, Replica, Room, SceneKind, Step};

    use super::*;

    /// Plays the wire between a real `Room` and one `Replica`.
    fn deliver(rep: &mut Option<Replica>, step: Step) {
        for (_, frame) in step.send {
            match rep {
                None => *rep = Some(Replica::new(frame.as_bytes()).unwrap()),
                Some(r) => {
                    let _: Option<Event> = r.receive(frame.as_bytes(), 0.0).unwrap();
                }
            }
        }
    }

    #[test]
    fn the_probe_reports_a_running_round_as_json() {
        let mut room = Room::new(5);
        let conn = game::ConnId(1);
        let mut rep = None;
        deliver(
            &mut rep,
            room.join(
                conn,
                Replica::hello("ann", None).as_bytes(),
                game::SeatKey::from_bytes([1; 16]),
            )
            .unwrap(),
        );
        let config = LobbyConfig {
            players: 2,
            scene: Some(SceneKind::City),
            balance: 25,
            ..LobbyConfig::default()
        };
        deliver(
            &mut rep,
            room.frame(conn, Replica::configure(config).as_bytes())
                .unwrap(),
        );
        deliver(
            &mut rep,
            room.frame(conn, Replica::start().as_bytes()).unwrap(),
        );
        deliver(&mut rep, room.tick());
        let rep = rep.unwrap();

        let view = rep.view(0.0);
        let json = serde_json::to_value(probe(Some(&view), Camera::Follow, 0.0, "ok")).unwrap();
        assert_eq!(json["screen"], "Game");
        assert_eq!(json["phase"], "Hiding");
        assert_eq!(json["you"], rep.you().0);
        assert_eq!(json["roster"][0]["name"], "ann");
        assert_eq!(json["world"]["kind"], "City");
        assert_eq!(json["world"]["solids"], room.world().unwrap().solids.len());
        let me = &json["avatars"][0];
        assert_eq!(me["me"], true);
        assert_eq!(json["role"], me["role"]);
        assert_eq!(json["status"], "Active");
        assert_eq!(json["balance"], 25);
        let world = room.world().unwrap();
        assert_eq!(
            json["ripe_food"].as_array().unwrap().len(),
            world.food.len()
        );
        assert_eq!(
            json["world"]["springs"].as_array().unwrap().len(),
            world.springs.len()
        );
        let whole = game::rules::zone(world, 0.0);
        assert_eq!(json["zone"][2], whole.half.x);
        assert_eq!(json["zone"][4], whole.ceiling);
        assert_eq!(json["danger"], false);
        assert!(json["food"].is_number(), "everyone in play has meters");
        assert_eq!(
            json["racks"].as_array().unwrap().len(),
            game::rules::MAX_RACKS
        );
        let mut kinds: Vec<&str> = json["rack_weapons"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|k| k.as_str())
            .collect();
        kinds.sort_unstable();
        kinds.dedup();
        assert_eq!(kinds, ["Bow", "Daggers", "MachineGun", "Pistol", "Rifle"]);
        assert_eq!(json["weapon"], serde_json::Value::Null);
        assert_eq!(me["armed"], serde_json::Value::Null);
        assert_eq!(
            json["minimap"].is_array(),
            json["blind"] == false,
            "everyone in play but a blind seeker has a minimap"
        );

        let none = serde_json::to_value(probe(None, Camera::Follow, 0.0, "")).unwrap();
        assert_eq!(none["screen"], "Connecting");
    }
}

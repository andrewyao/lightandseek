//! The HUD's minimap: who can hurt you nearby, and the walls and safe zone
//! around you, turned with the camera.
//!
//! Everything is in local metres: you stand at the origin, the camera looks
//! up the screen (-y), and strafe-right is +x. Values are rounded to 0.1 m so
//! the chrome only redraws when something visibly moves.

use std::fmt::Write;

use game::geom::{facing, right};
use game::rules::rivals;
use game::{Aabb2, AvatarView, Footprint, Mode, Phase, Role, SceneKind, Status, Vec2, ViewState};
use serde::Serialize;

/// How far the map reaches on `kind`, in metres: on a small map, close
/// enough that walls and threats read clearly; on a big one, far enough to
/// see danger coming.
pub fn range(kind: SceneKind) -> f32 {
    match kind {
        SceneKind::Park
        | SceneKind::City
        | SceneKind::Kitchen
        | SceneKind::Carnival
        | SceneKind::Forest
        | SceneKind::Arena => 18.0,
        SceneKind::River | SceneKind::Warfront => 35.0,
        SceneKind::Royale => 45.0,
    }
}

/// The disc's radius in SVG units, whatever the range.
const DISC: f32 = 35.0;
/// A threat this near pulses.
pub const CLOSE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Minimap {
    /// How far the map reaches, in metres.
    pub range: f32,
    pub blips: Vec<Blip>,
    pub walls: Vec<Wall>,
    /// The world's bounds, cut to a square just wider than the map.
    pub land: [[f32; 2]; 4],
    pub safe: Safe,
    /// Degrees clockwise from screen-up to world north, the +Z axis.
    pub north: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct Blip {
    pub x: f32,
    pub y: f32,
    pub kind: BlipKind,
    pub close: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
pub enum BlipKind {
    /// Someone who can catch or shoot you.
    Threat,
    /// Your own side, in a mode with sides: a frozen hider to thaw, a
    /// teammate in the war.
    Ally,
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub enum Wall {
    Rect([[f32; 2]; 4]),
    Disc { x: f32, y: f32, r: f32 },
}

/// Where the safe zone lies on the map.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub enum Safe {
    /// The whole map is safe.
    Everywhere,
    /// The zone's box, cut like `Minimap::land`. Its edge crosses the map.
    Within([[f32; 2]; 4]),
    /// The zone is beyond the map, this many degrees clockwise from
    /// screen-up.
    Beyond(f32),
}

fn round(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

/// Degrees clockwise from screen-up, in [0, 360).
fn bearing(p: [f32; 2]) -> f32 {
    p[0].atan2(-p[1]).to_degrees().rem_euclid(360.0).round() % 360.0
}

/// Out of the round: caught, or dead.
pub fn out(status: Status) -> bool {
    matches!(status, Status::Caught | Status::Died(_))
}

/// Whether `o` can hurt `me` now: a rival on its feet that hunts. A hider
/// is never a threat outside the combat modes, and a seeker may not learn
/// where the hiders are.
pub fn threatens(mode: Mode, me: &AvatarView, o: &AvatarView) -> bool {
    rivals(mode, (me.id, me.role), (o.id, o.role))
        && (mode.combat() || o.role == Role::Seeker)
        && matches!(o.status, Status::Active | Status::Turning { .. })
}

/// The minimap for your avatar seen along the camera's `yaw`. None while
/// spectating, once you are out, before a round, or while a seeker waits
/// blind.
pub fn build(view: &ViewState<'_>, yaw: f32) -> Option<Minimap> {
    let me = view.me.filter(|m| !out(m.status))?;
    let world = view.world?;
    if view.blind() || !matches!(view.phase, Phase::Hiding { .. } | Phase::Seeking { .. }) {
        return None;
    }
    let (ahead, side) = (facing(yaw), right(yaw));
    let local = |p: Vec2| {
        let d = p - me.body.pos;
        [round(d.dot(side)), round(-d.dot(ahead))]
    };
    let mode = view.config.mode;
    let reach = range(world.kind);

    let blips = view
        .others
        .iter()
        .filter_map(|o| {
            let dist = o.body.pos.distance(me.body.pos);
            if dist > reach {
                return None;
            }
            let kind = if threatens(mode, &me, o) {
                BlipKind::Threat
            } else if out(o.status)
                || mode.free_for_all()
                || rivals(mode, (me.id, me.role), (o.id, o.role))
            {
                return None;
            } else {
                BlipKind::Ally
            };
            let [x, y] = local(o.body.pos);
            Some(Blip {
                x,
                y,
                kind,
                close: kind == BlipKind::Threat && dist < CLOSE,
            })
        })
        .collect();

    let walls = world
        .solids
        .iter()
        .filter(|s| s.shape.distance(me.body.pos) <= reach)
        .map(|s| match s.shape {
            Footprint::Aabb(b) => Wall::Rect([
                local(b.min),
                local(Vec2::new(b.max.x, b.min.y)),
                local(b.max),
                local(Vec2::new(b.min.x, b.max.y)),
            ]),
            Footprint::Circle { center, radius } => {
                let [x, y] = local(center);
                Wall::Disc {
                    x,
                    y,
                    r: round(radius),
                }
            }
        })
        .collect();

    let edge = Vec2::new(reach + 1.0, reach + 1.0);
    let (near, far) = (me.body.pos - edge, me.body.pos + edge);
    let corners = |b: Aabb2| {
        let (lo, hi) = (b.min.clamp(near, far), b.max.clamp(near, far));
        [
            local(lo),
            local(Vec2::new(hi.x, lo.y)),
            local(hi),
            local(Vec2::new(lo.x, hi.y)),
        ]
    };
    let land = corners(world.bounds);
    let safe = match view.zone {
        Some(z)
            if !z.is_whole()
                && !z.covers(me.body.pos, reach)
                && !(z.covers(world.bounds.min, 0.0) && z.covers(world.bounds.max, 0.0)) =>
        {
            let b = Aabb2::centered(z.center, z.half);
            let shape = Footprint::Aabb(b);
            if shape.distance(me.body.pos) > reach {
                Safe::Beyond(bearing(local(shape.closest(me.body.pos))))
            } else {
                Safe::Within(corners(b))
            }
        }
        _ => Safe::Everywhere,
    };

    Some(Minimap {
        range: reach,
        blips,
        walls,
        land,
        safe,
        north: bearing([side.y, -ahead.y]),
    })
}

/// The map's SVG children for a `viewBox` of `VIEW_BOX`: local metres
/// scaled so the map's range meets the disc's rim, with marks a fixed size. Threat pulses are SMIL animations on the outer `<svg>`'s
/// clock, so replacing the children every move keeps them in step.
pub fn svg(map: &Minimap) -> String {
    let r = DISC;
    let k = DISC / map.range.max(1.0);
    let at = |v: f32| round(v * k);
    let mut s = String::new();
    let _ = write!(
        s,
        r#"<defs><clipPath id="minimap-clip"><circle r="{r}"/></clipPath></defs><circle r="{r}" fill="rgba(14,18,24,0.78)"/><g clip-path="url(#minimap-clip)">"#
    );
    let poly = |c: &[[f32; 2]; 4]| {
        let pts: Vec<String> = c
            .iter()
            .map(|&[x, y]| format!("{},{}", at(x), at(y)))
            .collect();
        pts.join(" ")
    };
    let path = |c: &[[f32; 2]; 4]| {
        let pts: Vec<String> = c
            .iter()
            .map(|&[x, y]| format!("{} {}", at(x), at(y)))
            .collect();
        format!("M{}Z", pts.join("L"))
    };
    let land = &map.land;
    let _ = write!(
        s,
        r#"<polygon points="{}" fill="rgba(255,255,255,0.07)"/>"#,
        poly(land)
    );
    let tint = r#"fill="rgba(226,72,59,0.3)" fill-rule="evenodd""#;
    match map.safe {
        Safe::Everywhere => {}
        Safe::Within(c) => {
            let _ = write!(
                s,
                r##"<path d="{}{}" {tint}/><polygon points="{}" fill="none" stroke="#ff5a4a" stroke-width="0.8" stroke-dasharray="2.4 1.6"/>"##,
                path(land),
                path(&c),
                poly(&c)
            );
        }
        Safe::Beyond(_) => {
            let _ = write!(s, r#"<path d="{}" {tint}/>"#, path(land));
        }
    }
    for w in &map.walls {
        match w {
            Wall::Rect(c) => {
                let _ = write!(
                    s,
                    r##"<polygon class="wall" points="{}" fill="#5b616b" fill-opacity="0.85"/>"##,
                    poly(c)
                );
            }
            &Wall::Disc { x, y, r } => {
                let (x, y, r) = (at(x), at(y), at(r));
                let _ = write!(
                    s,
                    r##"<circle class="wall" cx="{x}" cy="{y}" r="{r}" fill="#5b616b" fill-opacity="0.85"/>"##
                );
            }
        }
    }
    let _ = write!(
        s,
        r#"<circle r="{}" fill="none" stroke="rgba(255,255,255,0.12)" stroke-width="0.3"/>"#,
        at(CLOSE)
    );
    for b in map.blips.iter().filter(|b| b.kind == BlipKind::Ally) {
        let _ = write!(
            s,
            r##"<circle class="ally" cx="{}" cy="{}" r="1.4" fill="#cfe3ff" fill-opacity="0.8"/>"##,
            at(b.x),
            at(b.y)
        );
    }
    for b in map.blips.iter().filter(|b| b.kind == BlipKind::Threat) {
        let (x, y) = (at(b.x), at(b.y));
        if b.close {
            let _ = write!(
                s,
                r##"<circle class="threat close" cx="{x}" cy="{y}" r="2" fill="none" stroke="#ff3b2f" stroke-width="0.6"><animate attributeName="r" values="2;5;2" dur="0.9s" repeatCount="indefinite"/><animate attributeName="stroke-opacity" values="1;0;1" dur="0.9s" repeatCount="indefinite"/></circle>"##
            );
        }
        let _ = write!(
            s,
            r##"<circle class="threat" cx="{x}" cy="{y}" r="1.9" fill="#ff3b2f" stroke="#2a0805" stroke-width="0.4"/>"##
        );
    }
    s.push_str("</g>");
    if let Safe::Beyond(deg) = map.safe {
        let _ = write!(
            s,
            r##"<polygon class="toward" points="0,{} 2.6,{} -2.6,{}" fill="#ff5a4a" transform="rotate({deg})"/>"##,
            -r + 0.6,
            -r + 4.6,
            -r + 4.6
        );
    }
    let _ = write!(
        s,
        r##"<circle r="{}" fill="none" stroke="rgba(255,255,255,0.35)" stroke-width="0.5"/><polygon class="you" points="0,-3.2 2.3,2.6 0,1.3 -2.3,2.6" fill="#f3efe6"/>"##,
        r - 0.25
    );
    let n = map.north.to_radians();
    let (nx, ny) = (round(n.sin() * (r - 4.0)), round(-n.cos() * (r - 4.0)));
    let _ = write!(
        s,
        r##"<text class="north" x="{nx}" y="{ny}" font-size="5" font-weight="700" fill="#f3efe6" text-anchor="middle" dominant-baseline="central">N</text>"##
    );
    s
}

/// The `viewBox` `svg` draws for: the map's disc and a sliver of margin.
pub const VIEW_BOX: &str = "-36 -36 72 72";

#[cfg(test)]
mod tests {
    use game::{
        AvatarView, Body, Control, Costume, LobbyConfig, Mode, PlayerId, SceneKind, Solid, Tick,
        World, Zone,
    };

    use super::*;

    const YAW: f32 = 0.7;

    fn avatar(id: u32, role: Role, status: Status, pos: Vec2) -> AvatarView {
        AvatarView {
            id: PlayerId(id),
            body: Body {
                pos,
                yaw: 2.5,
                ..Body::default()
            },
            role,
            status,
            control: Control::Human,
            armed: None,
            costume: Costume::Person,
        }
    }

    fn view<'a>(
        world: &'a World,
        mode: Mode,
        me: AvatarView,
        others: Vec<AvatarView>,
    ) -> ViewState<'a> {
        ViewState {
            you: me.id,
            host: Some(me.id),
            config: LobbyConfig {
                mode,
                ..LobbyConfig::default()
            },
            roster: &[],
            phase: Phase::Seeking { until: Tick(100) },
            world: Some(world),
            seeker: None,
            me: Some(me),
            others,
            hiders_left: 1,
            seconds_left: 10.0,
            zone: None,
            food: Vec::new(),
            flasks: Vec::new(),
            racks: Vec::new(),
            arms: None,
            flights: Vec::new(),
            down_left: None,
            vitals: None,
            danger: false,
            tuning: game::rules::Tuning::default(),
        }
    }

    const ME: Vec2 = Vec2::new(5.0, -3.0);

    fn at(dir: Vec2, d: f32) -> Vec2 {
        ME + dir * d
    }

    fn hider() -> AvatarView {
        avatar(1, Role::Hider, Status::Active, ME)
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() <= 0.051
    }

    #[test]
    fn out_of_the_round_there_is_no_map() {
        let world = World::open(SceneKind::Park);
        let seeker = || {
            vec![avatar(
                2,
                Role::Seeker,
                Status::Active,
                at(facing(YAW), 5.0),
            )]
        };
        for status in [Status::Caught, Status::Died(game::Cause::Zone)] {
            let me = avatar(1, Role::Hider, status, ME);
            assert_eq!(
                build(&view(&world, Mode::Royale, me, seeker()), YAW),
                None,
                "{status:?}"
            );
        }
        let frozen = avatar(1, Role::Hider, Status::Frozen, ME);
        assert!(build(&view(&world, Mode::Freeze, frozen, seeker()), YAW).is_some());
    }

    #[test]
    fn ahead_is_up_the_screen_and_right_is_plus_x() {
        let world = World::open(SceneKind::Royale);
        let others = vec![
            avatar(2, Role::Seeker, Status::Active, at(facing(YAW), 10.0)),
            avatar(3, Role::Seeker, Status::Active, at(right(YAW), 20.0)),
        ];
        let map = build(&view(&world, Mode::Classic, hider(), others), YAW).unwrap();
        let [ahead, side] = [map.blips[0], map.blips[1]];
        assert!(near(ahead.x, 0.0) && near(ahead.y, -10.0), "{ahead:?}");
        assert!(near(side.x, 20.0) && near(side.y, 0.0), "{side:?}");
        assert!(ahead.close && !side.close, "only the near one pulses");
        assert_eq!(ahead.kind, BlipKind::Threat);
    }

    #[test]
    fn north_turns_with_the_camera() {
        let world = World::open(SceneKind::Park);
        let north = |yaw: f32| {
            build(&view(&world, Mode::Classic, hider(), vec![]), yaw)
                .unwrap()
                .north
        };
        assert_eq!(north(0.0), 0.0, "facing +Z, north is straight up");
        assert_eq!(
            north(std::f32::consts::FRAC_PI_2),
            90.0,
            "facing +X, north is on the right"
        );
    }

    #[test]
    fn a_seeker_never_sees_hiders() {
        let world = World::open(SceneKind::Park);
        let seeker = avatar(1, Role::Seeker, Status::Active, ME);
        for mode in [Mode::Classic, Mode::Freeze, Mode::Zombie] {
            let others = vec![
                avatar(2, Role::Hider, Status::Active, at(facing(YAW), 5.0)),
                avatar(3, Role::Hider, Status::Frozen, at(right(YAW), 5.0)),
            ];
            let map = build(&view(&world, mode, seeker, others), YAW).unwrap();
            assert_eq!(map.blips, [], "{mode:?}");
        }
    }

    #[test]
    fn far_downed_and_caught_threats_are_left_off() {
        let world = World::open(SceneKind::Park);
        let others = vec![
            avatar(
                2,
                Role::Seeker,
                Status::Active,
                at(facing(YAW), range(SceneKind::Park) + 1.0),
            ),
            avatar(
                3,
                Role::Seeker,
                Status::Down { until: Tick(9) },
                at(facing(YAW), 5.0),
            ),
            avatar(4, Role::Seeker, Status::Caught, at(facing(YAW), 5.0)),
            avatar(
                5,
                Role::Seeker,
                Status::Turning { until: Tick(9) },
                at(right(YAW), 5.0),
            ),
        ];
        let map = build(&view(&world, Mode::Zombie, hider(), others), YAW).unwrap();
        assert_eq!(map.blips.len(), 1, "{:?}", map.blips);
        assert!(near(map.blips[0].x, 5.0), "the turning zombie is a threat");
    }

    #[test]
    fn sides_decide_threats_and_allies() {
        let world = World::open(SceneKind::Park);
        let others = || {
            vec![
                avatar(2, Role::Hider, Status::Frozen, at(facing(YAW), 5.0)),
                avatar(3, Role::Seeker, Status::Active, at(right(YAW), 5.0)),
            ]
        };
        let kinds = |mode| {
            build(&view(&world, mode, hider(), others()), YAW)
                .unwrap()
                .blips
                .iter()
                .map(|b| b.kind)
                .collect::<Vec<_>>()
        };
        assert_eq!(kinds(Mode::Freeze), [BlipKind::Ally, BlipKind::Threat]);
        assert_eq!(kinds(Mode::Warfront), [BlipKind::Ally, BlipKind::Threat]);
        assert_eq!(
            kinds(Mode::Arena),
            [BlipKind::Threat],
            "frozen is not a threat, and nobody is an ally"
        );
    }

    #[test]
    fn walls_and_the_zone_edge_turn_into_local_metres() {
        let mut world = World::open(SceneKind::Park);
        let ahead = facing(YAW) * 8.0;
        world.solids = vec![
            Solid::ground(
                Footprint::Circle {
                    center: ME + ahead,
                    radius: 1.5,
                },
                2.0,
            ),
            Solid::ground(
                Footprint::Circle {
                    center: at(facing(YAW), range(SceneKind::Park) + 3.0),
                    radius: 1.0,
                },
                2.0,
            ),
        ];
        let mut v = view(&world, Mode::Royale, hider(), vec![]);
        let map = build(&v, YAW).unwrap();
        assert_eq!(map.walls.len(), 1, "the far pillar is off the map");
        let Wall::Disc { x, y, r } = map.walls[0] else {
            panic!("a disc");
        };
        assert!(near(x, 0.0) && near(y, -8.0) && r == 1.5);
        assert_eq!(map.safe, Safe::Everywhere);

        v.zone = Some(Zone::EVERYWHERE);
        assert_eq!(build(&v, YAW).unwrap().safe, Safe::Everywhere);

        for seed in 0..8 {
            let arena = World::generate(SceneKind::Arena, seed);
            let me = avatar(1, Role::Hider, Status::Active, arena.spawns[1]);
            let mut w = view(&arena, Mode::Arena, me, vec![]);
            w.zone = Some(game::rules::zone(&arena, 0.0));
            assert_eq!(
                build(&w, YAW).unwrap().safe,
                Safe::Everywhere,
                "a zone over the whole world leaves no danger, though the map shows past its edge"
            );
        }

        v.zone = Some(Zone {
            center: ME + Vec2::new(10.0, 0.0),
            half: Vec2::new(5.0, 100.0),
            ceiling: 10.0,
        });
        let Safe::Within(c) = build(&v, YAW).unwrap().safe else {
            panic!("the edge crosses the map");
        };
        assert!(
            c.iter().all(|p| p[0].abs() < 2.0 * range(SceneKind::Park)
                && p[1].abs() < 2.0 * range(SceneKind::Park)),
            "{c:?}"
        );

        v.zone = Some(Zone {
            center: ME + facing(YAW) * 100.0,
            half: Vec2::new(5.0, 5.0),
            ceiling: 10.0,
        });
        assert_eq!(
            build(&v, YAW).unwrap().safe,
            Safe::Beyond(0.0),
            "straight ahead"
        );
    }

    #[test]
    fn no_map_for_spectators_or_a_blind_seeker() {
        let world = World::open(SceneKind::Park);
        let mut v = view(&world, Mode::Classic, hider(), vec![]);
        v.me = None;
        assert_eq!(build(&v, YAW), None);
        let mut v = view(
            &world,
            Mode::Classic,
            avatar(1, Role::Seeker, Status::Active, ME),
            vec![],
        );
        v.phase = Phase::Hiding { until: Tick(9) };
        assert_eq!(build(&v, YAW), None);
    }

    #[test]
    fn each_map_reaches_its_own_range_and_fills_the_disc() {
        let threat = || {
            vec![avatar(
                2,
                Role::Seeker,
                Status::Active,
                at(facing(YAW), 25.0),
            )]
        };
        let small = World::open(SceneKind::Park);
        let big = World::open(SceneKind::Royale);
        let on_small = build(&view(&small, Mode::Classic, hider(), threat()), YAW).unwrap();
        let on_big = build(&view(&big, Mode::Classic, hider(), threat()), YAW).unwrap();
        assert!(range(SceneKind::Park) < 25.0 && 25.0 < range(SceneKind::Royale));
        assert_eq!(on_small.blips, [], "25 m is off the small map");
        assert_eq!(on_big.blips.len(), 1, "but on the big one");

        for kind in [SceneKind::Arena, SceneKind::Warfront, SceneKind::Royale] {
            let world = World::open(kind);
            let edge = range(kind) - 0.5;
            let others = vec![avatar(
                2,
                Role::Seeker,
                Status::Active,
                at(facing(YAW), edge),
            )];
            let map = build(&view(&world, Mode::Classic, hider(), others), YAW).unwrap();
            let y = -(edge / range(kind) * DISC * 10.0).round() / 10.0;
            assert!(
                svg(&map).contains(&format!(r#"cx="0" cy="{y}""#)),
                "{kind:?}: a threat at the map's reach sits by the rim at {y}"
            );
        }
    }

    #[test]
    fn the_svg_draws_each_part() {
        let map = Minimap {
            range: DISC,
            blips: vec![
                Blip {
                    x: 0.0,
                    y: -5.0,
                    kind: BlipKind::Threat,
                    close: true,
                },
                Blip {
                    x: 20.0,
                    y: 0.0,
                    kind: BlipKind::Threat,
                    close: false,
                },
                Blip {
                    x: -3.0,
                    y: 4.0,
                    kind: BlipKind::Ally,
                    close: false,
                },
            ],
            walls: vec![
                Wall::Rect([[1.0, 1.0], [3.0, 1.0], [3.0, 2.0], [1.0, 2.0]]),
                Wall::Disc {
                    x: -6.0,
                    y: -6.0,
                    r: 1.5,
                },
            ],
            land: [[-36.0, -36.0], [36.0, -36.0], [36.0, 36.0], [-36.0, 36.0]],
            safe: Safe::Within([[-10.0, -36.0], [36.0, -36.0], [36.0, 36.0], [-10.0, 36.0]]),
            north: 90.0,
        };
        let s = svg(&map);
        assert_eq!(s.matches(r#"class="threat""#).count(), 2);
        assert_eq!(
            s.matches(r#"class="threat close""#).count(),
            1,
            "only the close one pulses"
        );
        assert_eq!(s.matches(r#"class="ally""#).count(), 1);
        assert_eq!(s.matches(r#"class="wall""#).count(), 2);
        assert!(s.contains("stroke-dasharray"), "the zone edge is dashed");
        assert!(
            s.contains(r#"x="31" y="0""#),
            "N sits on the right rim: {s}"
        );
    }
}

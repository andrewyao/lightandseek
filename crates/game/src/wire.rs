//! The byte format. Everything here except `Frame` and `WireError` is private.
//!
//! `Room` and `Replica` take bytes and return `Frame`s, so neither shell
//! names a message and postcard stays changeable in this file.
//!
//! Layout: byte 0 is `VERSION`, the rest is postcard. Decode rejects another
//! version, trailing bytes, and non-finite floats (via `geom`'s leaf types).
//!
//! WIRE STABILITY: enum variants and struct fields are append-only.

use serde::{Deserialize, Serialize};

use crate::hazard::Hazard;
use crate::model::{
    AvatarState, Cause, Input, LobbyConfig, Member, Notice, Phase, PlayerId, Projectile, Refusal,
    Role, Tick,
};
use crate::rules::{Vitals, Zone};
use crate::seat::SeatKey;
use crate::weapon::Arms;
use crate::world::World;

/// The largest frame a client may send; the server closes a socket that
/// sends more. A hello with the longest name is far below it.
pub const MAX_CLIENT_FRAME: usize = 64 * 1024;

pub(crate) const VERSION: u8 = 22;

/// One WebSocket binary message. Opaque to shells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame(pub(crate) Vec<u8>);

impl Frame {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl AsRef<[u8]> for Frame {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireError {
    Version {
        got: u8,
    },
    Malformed,
    /// A well-formed message that is not valid at this point in the protocol.
    Unexpected,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum ClientMsg {
    /// The first frame from a page older than `Join`. The room ignores
    /// `resume`, the id the page last held, and seats it as a new player.
    Hello {
        name: String,
        resume: Option<PlayerId>,
    },
    Configure(LobbyConfig),
    Start,
    Input(Input),
    /// The host ends the round, or the results, and takes the room back to
    /// the lobby.
    ToLobby,
    /// The player leaves the room for good: no grace, and a host hands the
    /// room on at once.
    Leave,
    /// The player leaves the running round but stays in the room, and
    /// takes a seat again next round.
    SitOut,
    /// First frame on every socket. `seat` is the key of the seat this tab
    /// last held here.
    Join {
        name: String,
        seat: Option<SeatKey>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum ServerMsg {
    /// The first frame in reply to a `Hello`.
    Welcome {
        you: PlayerId,
        host: Option<PlayerId>,
        config: LobbyConfig,
        roster: Vec<Member>,
    },
    /// The host, config, or roster changed. Sent in any phase.
    Roster {
        host: Option<PlayerId>,
        config: LobbyConfig,
        roster: Vec<Member>,
    },
    /// Also sent to anyone who joins while the round runs.
    RoundStart {
        #[serde(with = "deflated")]
        world: World,
        seeker: PlayerId,
        roster: Vec<Member>,
    },
    /// Every tick during a round. Filtered per recipient: while hiding, the
    /// seeker gets no hiders. `ack` is the last `Input::tick` consumed for the
    /// recipient's avatar. `food` has bit `i` set while `World::food[i]` is
    /// ripe. `vitals` are the recipient's own, while it is in play.
    Snapshot {
        tick: Tick,
        phase: Phase,
        ack: Tick,
        avatars: Vec<AvatarState>,
        zone: Zone,
        food: u64,
        vitals: Option<Vitals>,
        /// Bit `i` is set while `world.flasks[i]` is full.
        flasks: u8,
        /// Bit `i` is set while `world.racks[i]` is stocked.
        racks: u8,
        /// What the recipient holds.
        arms: Option<Arms>,
        /// Shots in flight, and those that landed this tick, in firing
        /// order. A machine gunner keeps about six in the air.
        flights: Vec<Projectile>,
        /// The arena's hazard as it lies this tick, in `Mode::Hunger`.
        hazard: Option<Hazard>,
    },
    Caught {
        hider: PlayerId,
        by: PlayerId,
    },
    RoundEnd {
        winner: Role,
        /// In a free-for-all, the one player who won, if anyone did.
        champion: Option<PlayerId>,
    },
    Refused(Refusal),
    /// Sent to a socket whose player a newer socket resumed, just before it
    /// closes. Its
    /// client must not resume that player again.
    Replaced,
    Died {
        hider: PlayerId,
        cause: Cause,
    },
    /// In `Mode::Freeze`, `by` reached the frozen `hider` and freed it.
    Thawed {
        hider: PlayerId,
        by: PlayerId,
    },
    /// `by` fired a shot. Snapshots carry it in flight; whom it strikes
    /// gets a `Caught` (a seeker's shot) or `Downed` (a hider's).
    Shot {
        by: PlayerId,
    },
    /// A hider's shot from `by` put `player` down for `rules::DOWN_SECS`.
    /// In `Mode::Arena`, `by` knocked `player` out.
    Downed {
        player: PlayerId,
        by: PlayerId,
    },
    /// In a combat mode, `by` struck `player`, who can take `left` more.
    Wounded {
        player: PlayerId,
        by: PlayerId,
        left: u8,
    },
    /// The arena has begun a hazard, or ended the districts' pact.
    Notice(Notice),
    /// Sent instead of a welcome when the hello would start a room past
    /// `rooms::MAX_ROOMS`. The socket closes after it.
    Full,
    /// The first frame in reply to a `Join`: a welcome with the key of the
    /// recipient's own seat.
    Seated {
        key: SeatKey,
        you: PlayerId,
        host: Option<PlayerId>,
        config: LobbyConfig,
        roster: Vec<Member>,
    },
}

/// A world as deflated postcard. Sydney is more raw than the 256 KB a
/// Cloudflare room lets one socket fall behind (`lightrooms::worker`), and
/// compresses to well under it.
mod deflated {
    use serde::de::Error as _;
    use serde::ser::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::world::World;

    /// Above the largest world `World::within_limits` admits, so a hostile
    /// frame cannot inflate without bound.
    const MAX_INFLATED: usize = 1024 * 1024;

    pub(super) fn serialize<S: Serializer>(world: &World, s: S) -> Result<S::Ok, S::Error> {
        let raw = postcard::to_allocvec(world).map_err(S::Error::custom)?;
        s.serialize_bytes(&miniz_oxide::deflate::compress_to_vec(&raw, 6))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<World, D::Error> {
        let packed = <&[u8]>::deserialize(d)?;
        let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(packed, MAX_INFLATED)
            .map_err(|_| D::Error::custom("world does not inflate"))?;
        match postcard::take_from_bytes(&raw) {
            Ok((world, [])) => Ok(world),
            _ => Err(D::Error::custom("malformed world")),
        }
    }
}

pub(crate) fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    let mut out = vec![VERSION];
    out.extend(postcard::to_allocvec(msg).expect("in-memory encode cannot fail"));
    out
}

pub(crate) fn frame<T: Serialize>(msg: &T) -> Frame {
    Frame(encode(msg))
}

pub(crate) fn decode<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, WireError> {
    let (&version, body) = bytes.split_first().ok_or(WireError::Malformed)?;
    if version != VERSION {
        return Err(WireError::Version { got: version });
    }
    match postcard::take_from_bytes(body) {
        Ok((msg, [])) => Ok(msg),
        _ => Err(WireError::Malformed),
    }
}

/// A message from the room, with any world in it held to
/// `World::within_limits`, and any hazard to `Hazard::within_limits`: the
/// client loops over a world's sizes and draws a hazard's, so an oversized
/// one is as malformed as a truncated one.
pub(crate) fn decode_server(bytes: &[u8]) -> Result<ServerMsg, WireError> {
    let msg: ServerMsg = decode(bytes)?;
    match &msg {
        ServerMsg::RoundStart { world, .. } if !world.within_limits() => Err(WireError::Malformed),
        ServerMsg::Snapshot {
            hazard: Some(h), ..
        } if !h.within_limits() => Err(WireError::Malformed),
        _ => Ok(msg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{Vec2, Vec3};
    use crate::model::{Busy, SceneKind, Status};
    use crate::weapon::Weapon;
    use crate::world::{Material, Prop, Shape};

    fn round_start(world: World) -> ServerMsg {
        ServerMsg::RoundStart {
            world,
            seeker: PlayerId(3),
            roster: Vec::new(),
        }
    }

    fn input(mv: Vec2, yaw: f32) -> ClientMsg {
        ClientMsg::Input(Input {
            tick: Tick(9),
            mv,
            yaw,
            jump: true,
            shoot: true,
        })
    }

    #[test]
    fn a_generated_world_round_trips() {
        for kind in SceneKind::ALL {
            let world = World::generate(kind, 42);
            let bytes = encode(&round_start(world.clone()));
            let Ok(ServerMsg::RoundStart { world: back, .. }) = decode(&bytes) else {
                panic!("{kind:?} did not decode");
            };
            assert_eq!(back, world);
        }
    }

    #[test]
    fn every_round_start_is_well_under_what_a_room_lets_a_socket_fall_behind() {
        for kind in SceneKind::ALL {
            let n = encode(&round_start(World::generate(kind, 3))).len();
            println!("{kind:?}: {n} bytes");
            assert!(n < 200 * 1024, "{kind:?} is {n} bytes");
        }
    }

    #[test]
    fn a_world_that_inflates_past_its_limit_is_refused() {
        #[derive(Deserialize)]
        struct Packed(#[serde(with = "deflated")] World);
        let packed = |raw: &[u8]| {
            let small = miniz_oxide::deflate::compress_to_vec(raw, 6);
            postcard::to_allocvec(small.as_slice()).expect("encodes")
        };
        let world = World::generate(SceneKind::Park, 1);
        let raw = postcard::to_allocvec(&world).expect("encodes");
        let good = postcard::from_bytes::<Packed>(&packed(&raw));
        assert_eq!(good.map(|p| p.0), Ok(world));
        assert!(postcard::from_bytes::<Packed>(&packed(&vec![0; 8 << 20])).is_err());
    }

    #[test]
    fn a_world_with_more_bridges_than_a_client_would_draw_is_malformed() {
        let mut w = World::open(SceneKind::Sydney);
        let arch = Prop {
            shape: Shape::BridgeArch,
            center: Vec3::new(0.0, 5.0, 0.0),
            size: Vec3::new(5.0, 10.0, 50.0),
            color: [1, 2, 3],
            material: Material::Metal,
            yaw: 0.0,
        };
        w.props = vec![arch; crate::world::MAX_ARCHES];
        assert!(decode_server(&encode(&round_start(w.clone()))).is_ok());
        w.props.push(arch);
        assert!(decode_server(&encode(&round_start(w))).is_err());
    }

    #[test]
    fn a_room_message_with_an_oversized_world_is_malformed() {
        for kind in SceneKind::ALL {
            let world = World::generate(kind, 7);
            assert!(world.within_limits(), "{kind:?} generates within limits");
            assert!(decode_server(&encode(&round_start(world))).is_ok());
        }
        let prop = Prop {
            shape: Shape::Cylinder,
            center: Vec3::new(0.0, 0.0, 0.0),
            size: Vec3::new(1e30, 0.04, 1e30),
            color: [1, 2, 3],
            material: Material::Water,
            yaw: 0.0,
        };
        let mut huge = World::open(SceneKind::Park);
        huge.props.push(prop);
        let mut far = World::open(SceneKind::Park);
        far.props.push(Prop {
            center: Vec3::new(5e6, 0.0, 0.0),
            size: Vec3::new(1.0, 1.0, 1.0),
            ..prop
        });
        let mut wide = World::open(SceneKind::Park);
        wide.bounds.max = Vec2::new(1e9, 1e9);
        let mut many = World::open(SceneKind::Park);
        many.props = vec![
            Prop {
                size: Vec3::new(1.0, 1.0, 1.0),
                ..prop
            };
            crate::world::MAX_PROPS + 1
        ];
        let segment = |a: Vec2, b: Vec2, radius: f32| {
            let mut w = World::open(SceneKind::Park);
            w.solids.push(crate::world::Solid::ground(
                crate::geom::Footprint::Segment { a, b, radius },
                1.0,
            ));
            w
        };
        let near_segment = segment(Vec2::new(0.0, 0.0), Vec2::new(3.0, 0.0), 0.5);
        assert!(decode_server(&encode(&round_start(near_segment))).is_ok());
        let far_segment = segment(Vec2::new(0.0, 0.0), Vec2::new(5e6, 0.0), 0.5);
        let fat_segment = segment(Vec2::new(0.0, 0.0), Vec2::new(3.0, 0.0), 1e30);
        for (what, world) in [
            ("a huge prop", huge),
            ("a far prop", far),
            ("wide bounds", wide),
            ("too many props", many),
            ("a far segment", far_segment),
            ("a huge segment", fat_segment),
        ] {
            assert_eq!(
                decode_server(&encode(&round_start(world))).err(),
                Some(WireError::Malformed),
                "{what}"
            );
        }
    }

    #[test]
    fn decode_rejects_non_finite_floats_in_inputs_and_worlds() {
        let ok = encode(&input(Vec2::new(1.0, 0.0), 0.5));
        assert!(decode::<ClientMsg>(&ok).is_ok());
        for bad in [
            input(Vec2::new(f32::NAN, 0.0), 0.0),
            input(Vec2::new(0.0, f32::INFINITY), 0.0),
            input(Vec2::ZERO, f32::NAN),
            input(Vec2::ZERO, f32::NEG_INFINITY),
        ] {
            assert_eq!(
                decode::<ClientMsg>(&encode(&bad)).err(),
                Some(WireError::Malformed),
                "{bad:?}"
            );
        }

        let Ok(ClientMsg::Input(back)) = decode::<ClientMsg>(&ok) else {
            panic!("an input decodes");
        };
        assert!(back.jump && back.shoot, "the jump and the shot survive");

        let snapshot_with = |y: f32, vy: f32, water: f32| ServerMsg::Snapshot {
            tick: Tick(1),
            phase: crate::model::Phase::Lobby,
            ack: Tick(0),
            avatars: vec![AvatarState {
                id: PlayerId(1),
                body: crate::model::Body {
                    y,
                    vy,
                    ..Default::default()
                },
                role: Role::Hider,
                status: crate::model::Status::Active,
                armed: Some(Weapon::Pistol),
                district: Some(crate::model::District(3)),
                busy: Some(Busy::Eating { spot: 9 }),
            }],
            zone: Zone {
                center: Vec2::new(1.0, -2.0),
                half: Vec2::new(20.0, 12.0),
                ceiling: 5.0,
            },
            food: 0b101,
            vitals: Some(Vitals {
                food: 0.25,
                water,
                danger: 3,
                chew: 0.5,
                effect: Some(crate::rules::Effect {
                    potion: crate::world::Potion::Leap,
                    left: 7,
                }),
                wounds: 2,
            }),
            flasks: 0b10,
            racks: 0b10_0001,
            arms: Some(Arms {
                weapon: Weapon::MachineGun,
                ammo: 130,
            }),
            flights: vec![Projectile {
                id: 7,
                by: PlayerId(1),
                weapon: Weapon::Rifle,
                from: Vec3::new(1.0, 0.6, 2.0),
                at: Vec3::new(1.0, 0.6, 3.5),
                yaw: 0.0,
                landed: false,
            }],
            hazard: None,
        };
        let snapshot = |y: f32, vy: f32| snapshot_with(y, vy, 0.5);
        let Ok(ServerMsg::Snapshot {
            zone,
            food,
            vitals,
            racks,
            arms,
            avatars,
            flights,
            ..
        }) = decode::<ServerMsg>(&encode(&snapshot(0.0, 0.0)))
        else {
            panic!("a snapshot decodes");
        };
        assert_eq!((zone.ceiling, food), (5.0, 0b101));
        assert_eq!(racks, 0b10_0001);
        assert_eq!(
            arms.map(|a| (a.weapon, a.ammo)),
            Some((Weapon::MachineGun, 130))
        );
        assert_eq!(
            avatars[0].armed,
            Some(Weapon::Pistol),
            "everyone sees what is in hand"
        );
        assert_eq!(avatars[0].busy, Some(Busy::Eating { spot: 9 }));
        assert_eq!(flights.len(), 1);
        assert_eq!(
            (flights[0].id, flights[0].weapon, flights[0].at.z),
            (7, Weapon::Rifle, 3.5)
        );
        assert_eq!(vitals.map(|v| (v.food, v.danger)), Some((0.25, 3)));
        assert_eq!(
            decode::<ServerMsg>(&encode(&snapshot_with(0.0, 0.0, f32::NAN))).err(),
            Some(WireError::Malformed),
            "non-finite water"
        );
        assert!(decode::<ServerMsg>(&encode(&snapshot(2.0, -3.0))).is_ok());
        for (y, vy) in [(f32::NAN, 0.0), (0.0, f32::INFINITY)] {
            assert_eq!(
                decode::<ServerMsg>(&encode(&snapshot(y, vy))).err(),
                Some(WireError::Malformed),
                "y {y} vy {vy}"
            );
        }
        let mut wild = snapshot(0.0, 0.0);
        if let ServerMsg::Snapshot { flights, .. } = &mut wild {
            flights[0].yaw = f32::NAN;
        }
        assert_eq!(
            decode::<ServerMsg>(&encode(&wild)).err(),
            Some(WireError::Malformed),
            "non-finite shot yaw"
        );

        let mut world = World::generate(SceneKind::Park, 1);
        world.solids[2].base = f32::NAN;
        assert_eq!(
            decode::<ServerMsg>(&encode(&round_start(world))).err(),
            Some(WireError::Malformed)
        );
        let mut world = World::generate(SceneKind::Park, 1);
        world.solids[3].height = f32::NAN;
        assert_eq!(
            decode::<ServerMsg>(&encode(&round_start(world))).err(),
            Some(WireError::Malformed)
        );
        let mut world = World::generate(SceneKind::City, 1);
        world.props[0].center.y = f32::INFINITY;
        assert_eq!(
            decode::<ServerMsg>(&encode(&round_start(world))).err(),
            Some(WireError::Malformed)
        );
    }

    #[test]
    fn a_lobby_config_carries_each_bot_skill_and_rejects_an_unknown_one() {
        use crate::model::Difficulty;
        for bot_skill in Difficulty::ALL {
            let config = LobbyConfig {
                bot_skill,
                ..LobbyConfig::default()
            };
            assert_eq!(decode::<LobbyConfig>(&encode(&config)), Ok(config));
        }
        // The skill is the config's last byte.
        let mut bytes = encode(&LobbyConfig::default());
        let last = bytes.len() - 1;
        assert_eq!(bytes[last], Difficulty::Medium as u8);
        bytes[last] = Difficulty::ALL.len() as u8;
        assert_eq!(
            decode::<LobbyConfig>(&bytes).err(),
            Some(WireError::Malformed)
        );
    }

    #[test]
    fn decode_rejects_a_material_it_does_not_know() {
        let mut world = World::open(SceneKind::Park);
        world.props.push(Prop {
            shape: Shape::Box,
            center: Vec3::new(0.0, 0.5, 0.0),
            size: Vec3::new(1.0, 1.0, 1.0),
            color: [1, 2, 3],
            material: Material::Water,
            yaw: 0.0,
        });
        let mut bytes = encode(&world);
        assert_eq!(decode::<World>(&bytes), Ok(world));
        // The prop's material is followed by its 4-byte yaw, the empty spawn, pad,
        // spring, food, and flask lists, the 4-byte ceiling, and the empty
        // rack, water, and pedestal lists.
        let at = bytes.len() - 17;
        assert_eq!(bytes[at], Material::Water as u8);
        bytes[at] = 200;
        assert_eq!(decode::<World>(&bytes).err(), Some(WireError::Malformed));
    }

    #[test]
    fn a_shot_and_a_downing_round_trip() {
        let bytes = encode(&ServerMsg::Shot { by: PlayerId(2) });
        let Ok(ServerMsg::Shot { by }) = decode::<ServerMsg>(&bytes) else {
            panic!("a shot decodes");
        };
        assert_eq!(by, PlayerId(2));
        let bytes = encode(&ServerMsg::Downed {
            player: PlayerId(5),
            by: PlayerId(6),
        });
        let Ok(ServerMsg::Downed { player, by }) = decode::<ServerMsg>(&bytes) else {
            panic!("a downing decodes");
        };
        assert_eq!((player, by), (PlayerId(5), PlayerId(6)));
        let down = Status::Down { until: Tick(77) };
        let bytes = encode(&AvatarState {
            id: PlayerId(1),
            body: crate::model::Body::default(),
            role: Role::Seeker,
            status: down,
            armed: None,
            district: None,
            busy: None,
        });
        assert_eq!(decode::<AvatarState>(&bytes).map(|a| a.status), Ok(down));
    }

    fn with_hazard(hazard: Option<Hazard>) -> ServerMsg {
        ServerMsg::Snapshot {
            tick: Tick(1),
            phase: crate::model::Phase::Seeking { until: Tick(90) },
            ack: Tick(0),
            avatars: vec![AvatarState {
                id: PlayerId(1),
                body: crate::model::Body::default(),
                role: Role::Hider,
                status: Status::Died(Cause::Fire),
                armed: None,
                district: Some(crate::model::District(2)),
                busy: None,
            }],
            zone: Zone::EVERYWHERE,
            food: 0,
            vitals: None,
            flasks: 0,
            racks: 0,
            arms: None,
            flights: Vec::new(),
            hazard,
        }
    }

    #[test]
    fn a_district_every_hazard_and_every_notice_round_trip() {
        use crate::geom::Aabb2;
        use crate::model::{District, Edge};
        for hazard in [
            Hazard::Fire {
                band: Aabb2::centered(Vec2::new(0.0, -60.0), Vec2::new(80.0, 2.5)),
            },
            Hazard::Fog {
                center: Vec2::new(12.0, -30.0),
                radius: 21.5,
            },
            Hazard::Flood { rise: 9.6 },
        ] {
            let bytes = encode(&with_hazard(Some(hazard)));
            let Ok(ServerMsg::Snapshot {
                hazard: back,
                avatars,
                ..
            }) = decode_server(&bytes)
            else {
                panic!("{hazard:?} did not decode");
            };
            assert_eq!(back, Some(hazard));
            assert_eq!(avatars[0].district, Some(District(2)));
            assert_eq!(avatars[0].status, Status::Died(Cause::Fire));
        }
        let notices = Edge::ALL
            .map(|from| Notice::Fire { from })
            .into_iter()
            .chain([Notice::Fog, Notice::Flood, Notice::PactOver]);
        for notice in notices {
            let Ok(ServerMsg::Notice(back)) = decode_server(&encode(&ServerMsg::Notice(notice)))
            else {
                panic!("{notice:?} did not decode");
            };
            assert_eq!(back, notice);
        }
        for cause in [
            Cause::Hunger,
            Cause::Pedestal,
            Cause::Fire,
            Cause::Fog,
            Cause::Flood,
        ] {
            let msg = ServerMsg::Died {
                hider: PlayerId(4),
                cause,
            };
            let Ok(ServerMsg::Died { cause: back, .. }) = decode_server(&encode(&msg)) else {
                panic!("{cause:?} did not decode");
            };
            assert_eq!(back, cause);
        }
    }

    #[test]
    fn a_hazard_that_is_not_finite_or_beyond_reach_or_unknown_is_malformed() {
        let malformed = |msg: &ServerMsg| decode_server(&encode(msg)).err();
        for bad in [
            Hazard::Fog {
                center: Vec2::ZERO,
                radius: f32::NAN,
            },
            Hazard::Fog {
                center: Vec2::new(f32::INFINITY, 0.0),
                radius: 1.0,
            },
            Hazard::Fog {
                center: Vec2::ZERO,
                radius: 1e9,
            },
            Hazard::Fog {
                center: Vec2::ZERO,
                radius: -3.0,
            },
            Hazard::Flood { rise: f32::NAN },
            Hazard::Flood { rise: 1e9 },
            Hazard::Fire {
                band: crate::geom::Aabb2 {
                    min: Vec2::new(-1e9, 0.0),
                    max: Vec2::new(1e9, 5.0),
                },
            },
        ] {
            assert_eq!(
                malformed(&with_hazard(Some(bad))),
                Some(WireError::Malformed),
                "{bad:?}"
            );
        }
        assert!(decode_server(&encode(&with_hazard(None))).is_ok());

        let mut bytes = encode(&Hazard::Flood { rise: 1.0 });
        assert_eq!(bytes[1], 2, "the flood is the third hazard");
        bytes[1] = 3;
        assert_eq!(decode::<Hazard>(&bytes).err(), Some(WireError::Malformed));
        let mut bytes = encode(&Notice::PactOver);
        bytes[1] += 1;
        assert_eq!(decode::<Notice>(&bytes).err(), Some(WireError::Malformed));
        let mut bytes = encode(&Notice::Fire {
            from: crate::model::Edge::East,
        });
        bytes[2] += 1;
        assert_eq!(decode::<Notice>(&bytes).err(), Some(WireError::Malformed));
        let mut bytes = encode(&Cause::Flood);
        bytes[1] += 1;
        assert_eq!(decode::<Cause>(&bytes).err(), Some(WireError::Malformed));
        let mut bytes = encode(&crate::model::Mode::Hunger);
        bytes[1] += 1;
        assert_eq!(
            decode::<crate::model::Mode>(&bytes).err(),
            Some(WireError::Malformed)
        );
    }

    #[test]
    fn decode_rejects_an_unknown_weapon_and_a_flight_count_past_the_frame() {
        let mut bytes = encode(&Arms {
            weapon: Weapon::MachineGun,
            ammo: 9,
        });
        assert_eq!(bytes[1], Weapon::MachineGun as u8);
        bytes[1] = Weapon::ALL.len() as u8;
        assert_eq!(decode::<Arms>(&bytes).err(), Some(WireError::Malformed));

        let shot = Projectile {
            id: 1,
            by: PlayerId(1),
            weapon: Weapon::MachineGun,
            from: Vec3::new(0.0, 0.6, 0.0),
            at: Vec3::new(0.0, 0.6, 3.0),
            yaw: 0.0,
            landed: false,
        };
        let busy = vec![shot; 16 * 14];
        assert_eq!(decode::<Vec<Projectile>>(&encode(&busy)), Ok(busy));

        let mut huge = vec![VERSION];
        huge.extend([0xff, 0xff, 0xff, 0xff, 0x0f]);
        assert_eq!(
            decode::<Vec<Projectile>>(&huge).err(),
            Some(WireError::Malformed),
            "a count the bytes cannot hold"
        );
    }

    #[test]
    fn decode_rejects_trailing_bytes_wrong_version_and_empty() {
        let mut bytes = encode(&ClientMsg::Start);
        assert!(decode::<ClientMsg>(&bytes).is_ok());
        bytes.push(0);
        assert_eq!(
            decode::<ClientMsg>(&bytes).err(),
            Some(WireError::Malformed)
        );

        let mut bytes = encode(&ClientMsg::Start);
        bytes[0] = VERSION + 1;
        assert_eq!(
            decode::<ClientMsg>(&bytes).err(),
            Some(WireError::Version { got: VERSION + 1 })
        );
        assert_eq!(decode::<ClientMsg>(&[]).err(), Some(WireError::Malformed));
    }
}

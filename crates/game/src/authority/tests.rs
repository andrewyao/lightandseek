use std::collections::{BTreeMap, BTreeSet};

mod hunger;

use super::*;
use crate::geom::Footprint;
use crate::model::Projectile;
use crate::model::{Beast, Costume, Difficulty};
use crate::physics::{self, Stride};
use crate::rules::{
    DOWN_SECS, FLASK_REFILL_SECS, FOOD_REGROW_SECS, HUNGRY_PACE, RACK_REFILL_SECS, RESCUE_SECS,
    STARVING_PACE, TURN_SECS, max_bots, shot_hits,
};
use crate::weapon::Arms;
use crate::weapon::Weapon;
use crate::world::Potion;

/// A room plus the sockets the shell would hold. Decodes what the room
/// actually sent, so filtering is observed on the wire.
struct Net {
    room: Room,
    open: BTreeSet<ConnId>,
    inbox: BTreeMap<ConnId, Vec<ServerMsg>>,
    /// Every frame in send order, for determinism checks.
    log: Vec<(To, Vec<u8>)>,
    /// The key each player was told.
    keys: BTreeMap<PlayerId, SeatKey>,
}

/// A key no other connection of a test gets.
fn key(conn: u64) -> SeatKey {
    SeatKey::from_bytes((u128::from(conn) << 64 | 0x5ea7).to_le_bytes())
}

impl Net {
    fn new(seed: u64) -> Net {
        Net {
            room: Room::new(seed),
            open: BTreeSet::new(),
            inbox: BTreeMap::new(),
            log: Vec::new(),
            keys: BTreeMap::new(),
        }
    }

    fn apply(&mut self, step: Step) {
        for (to, frame) in step.send {
            let targets: Vec<ConnId> = match to {
                To::One(c) => vec![c],
                To::All => self.open.iter().copied().collect(),
            };
            for c in targets {
                let msg = wire::decode(frame.as_bytes()).expect("room frames decode");
                self.inbox.entry(c).or_default().push(msg);
            }
            self.log.push((to, frame.0));
        }
        for c in step.close {
            self.open.remove(&c);
        }
    }

    /// Joins as `resume` with that player's key, or as someone new.
    fn join(&mut self, conn: u64, resume: Option<PlayerId>) -> PlayerId {
        let seat = resume.map(|id| self.keys[&id]);
        self.join_with(conn, seat)
    }

    fn join_with(&mut self, conn: u64, seat: Option<SeatKey>) -> PlayerId {
        self.hello(
            conn,
            &ClientMsg::Join {
                name: format!("c{conn}"),
                seat,
            },
        )
    }

    fn hello(&mut self, conn: u64, hello: &ClientMsg) -> PlayerId {
        let fresh = key(conn);
        let conn = ConnId(conn);
        self.open.insert(conn);
        let step = self
            .room
            .join(conn, &wire::encode(hello), fresh)
            .expect("hello accepted");
        self.apply(step);
        let inbox = self.inbox.get(&conn).map(Vec::as_slice).unwrap_or_default();
        let you = inbox.iter().rev().find_map(|m| match m {
            ServerMsg::Seated { you, key, .. } => Some((*you, Some(*key))),
            ServerMsg::Welcome { you, .. } => Some((*you, None)),
            _ => None,
        });
        let (you, key) = you.expect("a welcome");
        if let Some(key) = key {
            self.keys.insert(you, key);
        }
        you
    }

    fn send(&mut self, conn: u64, msg: &ClientMsg) {
        let step = self
            .room
            .frame(ConnId(conn), &wire::encode(msg))
            .expect("frame accepted");
        self.apply(step);
    }

    fn leave(&mut self, conn: u64) {
        self.open.remove(&ConnId(conn));
        let step = self.room.leave(ConnId(conn));
        self.apply(step);
    }

    fn tick(&mut self) {
        let step = self.room.tick();
        self.apply(step);
    }

    fn ticks(&mut self, n: u32) {
        for _ in 0..n {
            self.tick();
        }
    }

    fn take(&mut self, conn: u64) -> Vec<ServerMsg> {
        self.inbox.remove(&ConnId(conn)).unwrap_or_default()
    }

    fn configure(&mut self, conn: u64, config: LobbyConfig) {
        self.send(conn, &ClientMsg::Configure(config));
    }

    fn seeker(&self) -> PlayerId {
        let a = self.room.avatars();
        a.iter()
            .find(|a| a.role == Role::Seeker)
            .expect("a seeker")
            .id
    }

    fn tick_until(&mut self, limit: u32, done: impl Fn(Phase) -> bool) {
        for _ in 0..limit {
            if done(self.room.phase()) {
                return;
            }
            self.tick();
        }
        panic!("phase never arrived, at {:?}", self.room.phase());
    }
}

/// A park round for `humans` humans with `bots` more seats for bots.
fn config(humans: u8, bots: u8) -> LobbyConfig {
    LobbyConfig {
        players: humans + bots,
        scene: Some(SceneKind::Park),
        seed: Some(7),
        hide_secs: 3,
        seek_secs: 30,
        mode: Mode::Classic,
        ..LobbyConfig::default()
    }
}

fn refusals(msgs: &[ServerMsg]) -> Vec<Refusal> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Refused(r) => Some(*r),
            _ => None,
        })
        .collect()
}

fn round_starts(msgs: &[ServerMsg]) -> usize {
    msgs.iter()
        .filter(|m| matches!(m, ServerMsg::RoundStart { .. }))
        .count()
}

fn round_ends(msgs: &[ServerMsg]) -> Vec<Role> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::RoundEnd { winner, .. } => Some(*winner),
            _ => None,
        })
        .collect()
}

fn last_roster(msgs: &[ServerMsg]) -> (Option<PlayerId>, Vec<Member>) {
    msgs.iter()
        .rev()
        .find_map(|m| match m {
            ServerMsg::Roster { host, roster, .. }
            | ServerMsg::Welcome { host, roster, .. }
            | ServerMsg::Seated { host, roster, .. } => Some((*host, roster.clone())),
            _ => None,
        })
        .expect("a roster")
}

fn last_snapshot(msgs: &[ServerMsg]) -> (Phase, Tick, Vec<AvatarState>) {
    msgs.iter()
        .rev()
        .find_map(|m| match m {
            ServerMsg::Snapshot {
                phase,
                ack,
                avatars,
                ..
            } => Some((*phase, *ack, avatars.clone())),
            _ => None,
        })
        .expect("a snapshot")
}

#[test]
fn only_the_host_may_configure_and_start() {
    let mut net = Net::new(1);
    let a = net.join(1, None);
    net.join(2, None);
    assert_eq!(net.room.host(), Some(a));

    net.configure(2, config(2, 1));
    net.send(2, &ClientMsg::Start);
    assert_eq!(refusals(&net.take(2)), [Refusal::NotHost, Refusal::NotHost]);
    assert_eq!(net.room.config(), LobbyConfig::default());
    assert_eq!(net.room.phase(), Phase::Lobby);

    net.configure(1, config(2, 1));
    assert_eq!(net.room.config(), config(2, 1));
    net.send(1, &ClientMsg::Start);
    assert!(refusals(&net.take(1)).is_empty());
    assert_eq!(
        round_starts(&net.take(2)),
        1,
        "the guest sees the round start"
    );
    assert!(matches!(net.room.phase(), Phase::Hiding { .. }));

    net.configure(1, config(2, 2));
    assert_eq!(refusals(&net.take(1)), [Refusal::NotInLobby]);
}

#[test]
fn a_round_under_two_players_or_over_the_scenes_seats_is_refused() {
    let mut net = Net::new(1);
    net.join(1, None);
    net.configure(1, config(1, 0));
    assert_eq!(refusals(&net.take(1)), [Refusal::BadConfig]);
    net.configure(1, config(1, max_bots(Some(SceneKind::Park)) + 1));
    assert_eq!(refusals(&net.take(1)), [Refusal::BadConfig]);
    net.configure(1, config(1, max_bots(Some(SceneKind::Park))));
    assert_eq!(refusals(&net.take(1)), []);
}

#[test]
fn start_seats_every_human_and_bots_fill_the_seats_left() {
    let mut net = Net::new(1);
    let a = net.join(1, None);
    let b = net.join(2, None);
    net.configure(1, config(1, 3));
    net.send(1, &ClientMsg::Start);
    net.tick();
    let avatars = net.room.avatars();
    assert_eq!(avatars.len(), 4);
    let humans = avatars.iter().filter(|s| s.id == a || s.id == b).count();
    assert_eq!(humans, 2, "both humans play");
    let seekers = avatars.iter().filter(|s| s.role == Role::Seeker).count();
    assert_eq!(seekers, 1, "the room picks the seeker");
}

#[test]
fn the_room_takes_a_balance_in_range_and_refuses_one_off_its_steps() {
    let mut net = Net::new(1);
    net.join(1, None);
    for bad in [7, 105, -128] {
        net.configure(
            1,
            LobbyConfig {
                balance: bad,
                ..config(1, 1)
            },
        );
        assert_eq!(refusals(&net.take(1)), [Refusal::BadConfig], "{bad}");
    }
    let tilted = LobbyConfig {
        balance: -35,
        ..config(1, 1)
    };
    net.configure(1, tilted);
    assert!(refusals(&net.take(1)).is_empty());
    net.send(1, &ClientMsg::Start);
    assert_eq!(
        round(&mut net).tuning,
        Tuning::new(-35),
        "the round runs it"
    );
}

/// Runs one human (standing still) against three bots until the first
/// round ends. Returns the net, holding every frame sent, and the winner.
fn headless_round(seed: u64, scene: SceneKind) -> (Net, Role) {
    let mut net = Net::new(99);
    net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            scene: Some(scene),
            seed: Some(seed),
            // Spawns are spread out, so the bot seeker needs time to search.
            seek_secs: 90,
            ..config(1, 3)
        },
    );
    net.send(1, &ClientMsg::Start);
    net.tick_until(20 * 100, |p| matches!(p, Phase::Results { .. }));
    let Phase::Results { winner, .. } = net.room.phase() else {
        unreachable!()
    };
    (net, winner)
}

#[test]
fn one_human_and_three_bots_finish_a_round_with_a_winner() {
    let mut seeker_wins = 0;
    for (seed, scene) in (0..).zip(SceneKind::ALL) {
        let (mut net, winner) = headless_round(seed, scene);
        let msgs = net.take(1);
        assert_eq!(round_ends(&msgs), [winner], "seed {seed}: one RoundEnd");
        let out = msgs
            .iter()
            .filter(|m| matches!(m, ServerMsg::Caught { .. } | ServerMsg::Died { .. }))
            .count();
        if winner == Role::Seeker {
            seeker_wins += 1;
            assert_eq!(out, 3, "seed {seed}: every hider was caught or died");
        }

        net.ticks(RESULTS_TICKS);
        assert!(
            matches!(net.room.phase(), Phase::Hiding { .. }),
            "seed {seed}: next round"
        );
        assert_eq!(round_starts(&net.take(1)), 1);
    }
    assert!(
        seeker_wins > 0,
        "bots catch people in at least one of the rounds"
    );
}

#[test]
fn the_same_seed_replays_the_same_frames() {
    let (a, _) = headless_round(3, SceneKind::City);
    let (b, _) = headless_round(3, SceneKind::City);
    assert!(a.log == b.log, "frame streams differ");
    let (c, _) = headless_round(4, SceneKind::City);
    assert!(a.log != c.log, "a different seed plays differently");
}

/// Two humans, so the seeker is always human. Long hide phase so only the
/// grace period can end the round.
fn two_humans() -> (Net, PlayerId, u64) {
    let mut net = Net::new(5);
    let a = net.join(1, None);
    net.join(2, None);
    net.configure(
        1,
        LobbyConfig {
            hide_secs: 60,
            ..config(2, 0)
        },
    );
    net.send(1, &ClientMsg::Start);
    let seeker = net.seeker();
    let conn = if seeker == a { 1 } else { 2 };
    (net, seeker, conn)
}

#[test]
fn a_disconnected_seeker_ends_the_round_after_the_grace_period() {
    let (mut net, _, conn) = two_humans();
    let other = 3 - conn;
    net.leave(conn);
    net.ticks(GRACE_TICKS - 1);
    assert!(
        matches!(net.room.phase(), Phase::Hiding { .. }),
        "still inside the grace period"
    );
    assert!(round_ends(&net.take(other)).is_empty());
    net.tick();
    assert!(matches!(
        net.room.phase(),
        Phase::Results {
            winner: Role::Hider,
            ..
        }
    ));
    assert_eq!(round_ends(&net.take(other)), [Role::Hider]);
}

#[test]
fn a_seeker_who_resumes_within_grace_keeps_the_round_going() {
    let (mut net, seeker, conn) = two_humans();
    net.leave(conn);
    net.ticks(GRACE_TICKS / 2);
    assert_eq!(net.join(10, Some(seeker)), seeker);
    let msgs = net.take(10);
    assert_eq!(round_starts(&msgs), 1, "a resumed client gets the world");
    net.ticks(GRACE_TICKS * 2);
    assert!(matches!(net.room.phase(), Phase::Hiding { .. }));
    assert_eq!(net.seeker(), seeker);

    net.send(
        10,
        &ClientMsg::Input(Input {
            tick: Tick(1),
            mv: Vec2::new(1.0, 0.0),
            yaw: 0.0,
            jump: false,
            shoot: false,
        }),
    );
    net.tick();
    assert_eq!(
        last_snapshot(&net.take(10)).1,
        Tick(1),
        "a restarted input counter is accepted"
    );
}

#[test]
fn resuming_over_an_open_socket_closes_it_and_its_late_leave_is_ignored() {
    let mut net = Net::new(1);
    let a = net.join(1, None);
    let step = net.room.join(
        ConnId(2),
        &wire::encode(&ClientMsg::Join {
            name: "again".into(),
            seat: Some(key(1)),
        }),
        key(2),
    );
    let step = step.unwrap();
    assert_eq!(step.close, [ConnId(1)]);
    net.open.insert(ConnId(2));
    net.apply(step);
    net.leave(1);
    let (host, roster) = last_roster(&net.take(2));
    assert_eq!(host, Some(a));
    assert_eq!(roster[0].link, Link::Online);
    assert_eq!(
        net.room
            .frame(ConnId(1), &wire::encode(&ClientMsg::Start))
            .err(),
        Some(WireError::Unexpected)
    );
    let hello = wire::encode(&ClientMsg::Join {
        name: String::new(),
        seat: None,
    });
    assert_eq!(
        net.room.frame(ConnId(2), &hello).err(),
        Some(WireError::Unexpected)
    );
}

#[test]
fn a_resumed_hello_renames_the_player() {
    let mut net = Net::new(1);
    let a = net.join(1, None);
    net.leave(1);
    let step = net.room.join(
        ConnId(2),
        &wire::encode(&ClientMsg::Join {
            name: "  Ada ".into(),
            seat: Some(key(1)),
        }),
        key(2),
    );
    net.open.insert(ConnId(2));
    net.apply(step.unwrap());
    let (_, roster) = last_roster(&net.take(2));
    assert_eq!((roster[0].id, roster[0].name.as_str()), (a, "Ada"));
}

/// The room as every tab sees it: ids start over in each new room.
#[test]
fn a_player_back_in_a_reopened_room_joins_as_someone_new() {
    let mut old = Net::new(1);
    let ann = old.join(1, None);
    let stale = old.keys[&ann];

    for playing in [false, true] {
        let mut net = Net::new(2);
        let ben = net.join(2, None);
        assert_eq!(ben, ann, "the new room counts from the same number");
        if playing {
            net.configure(2, config(1, 1));
            net.send(2, &ClientMsg::Start);
        }
        net.take(2);
        let back = net.join_with(3, Some(stale));
        assert_ne!(back, ben);
        assert_eq!(net.room.host(), Some(ben));
        let msgs = net.take(2);
        assert!(!msgs.iter().any(|m| matches!(m, ServerMsg::Replaced)));
        let (_, roster) = last_roster(&msgs);
        let names: Vec<_> = roster.iter().map(|m| (m.id, m.name.as_str())).collect();
        assert!(names.contains(&(ben, "c2")) && names.contains(&(back, "c3")));
        let seated = net.room.avatars().iter().any(|a| a.id == ben);
        assert_eq!(seated, playing, "Ben keeps his avatar");
    }
}

#[test]
fn a_dropped_host_gets_the_seat_back_with_its_key_and_only_with_it() {
    let mut net = Net::new(1);
    let ann = net.join(1, None);
    let ben = net.join(2, None);
    net.leave(1);
    let stranger = net.join_with(3, Some(key(99)));
    assert!(![ann, ben].contains(&stranger));
    assert_eq!(net.room.host(), Some(ann), "still held for Ann");
    assert_eq!(net.join(4, Some(ann)), ann);
    assert_eq!(net.keys[&ann], key(1), "the key stays the same");
    assert_eq!(net.room.host(), Some(ann));

    net.leave(4);
    net.ticks(GRACE_TICKS);
    assert_eq!(net.room.host(), Some(ben));
    assert!(
        ![ann, ben].contains(&net.join_with(5, Some(key(1)))),
        "too late"
    );
}

#[test]
fn an_older_page_joins_as_a_new_player_whatever_id_it_sends() {
    let mut net = Net::new(1);
    let ann = net.join(1, None);
    net.take(1);
    let hello = |resume| ClientMsg::Hello {
        name: "old".into(),
        resume,
    };
    let first = net.hello(2, &hello(Some(ann)));
    assert_ne!(first, ann);
    assert_eq!(net.room.host(), Some(ann));
    net.leave(2);
    assert!(![ann, first].contains(&net.hello(3, &hello(Some(first)))));
    assert!(
        net.take(1)
            .iter()
            .all(|m| !matches!(m, ServerMsg::Replaced))
    );
}

#[test]
fn a_seat_key_goes_only_to_its_own_seat() {
    let mut net = Net::new(1);
    let ann = net.join(1, None);
    net.join(2, None);
    net.configure(1, config(2, 1));
    net.send(1, &ClientMsg::Start);
    net.ticks(5);
    net.leave(2);
    net.join_with(3, Some(key(2)));
    let secret = postcard::to_allocvec(&key(1)).expect("encodes");
    let told: Vec<_> = net
        .log
        .iter()
        .filter(|(_, f)| f.windows(secret.len()).any(|w| w == secret))
        .map(|(to, _)| *to)
        .collect();
    assert_eq!(told, [To::One(ConnId(1))], "only Ann, {ann:?}, and once");
}

/// One human plus one bot, run into the seek phase with the human sending
/// `per_tick` identical inputs each tick. Returns the human's positions.
fn walk(per_tick: u32) -> Vec<Vec2> {
    let mut net = Net::new(3);
    let me = net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            hide_secs: 1,
            ..config(1, 1)
        },
    );
    net.send(1, &ClientMsg::Start);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    let world = net.room.world().unwrap();
    let start = net
        .room
        .avatars()
        .iter()
        .find(|a| a.id == me)
        .unwrap()
        .body
        .pos;
    let yaw = (0..16)
        .map(|i| i as f32 * std::f32::consts::TAU / 16.0)
        .find(|&yaw| world.ray_clear(start, start + crate::geom::facing(yaw) * 4.0, 0.01))
        .expect("an open heading");
    let mut next = 1;
    let mut out = Vec::new();
    for _ in 0..40 {
        for _ in 0..per_tick {
            let input = Input {
                tick: Tick(next),
                mv: Vec2::new(1.0, 0.0),
                yaw,
                jump: false,
                shoot: false,
            };
            net.send(1, &ClientMsg::Input(input));
            next += 1;
        }
        net.tick();
        let avatars = net.room.avatars();
        out.push(avatars.iter().find(|a| a.id == me).unwrap().body.pos);
    }
    out
}

#[test]
fn three_inputs_per_tick_move_no_farther_than_one() {
    let one = walk(1);
    let three = walk(3);
    assert_eq!(one, three, "same path tick for tick");
    assert!(one[0].distance(one[39]) > 2.0, "the avatar did move");
}

#[test]
fn one_jump_input_jumps_once_though_the_room_repeats_it() {
    let mut net = Net::new(3);
    let me = net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            hide_secs: 1,
            ..config(1, 1)
        },
    );
    net.send(1, &ClientMsg::Start);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    let input = Input {
        tick: Tick(1),
        jump: true,
        ..Input::default()
    };
    net.send(1, &ClientMsg::Input(input));
    let mut takeoffs = 0;
    let mut was_up = false;
    for _ in 0..80 {
        net.tick();
        let avatars = net.room.avatars();
        let up = avatars.iter().find(|a| a.id == me).unwrap().body.y > 0.0;
        takeoffs += usize::from(up && !was_up);
        was_up = up;
    }
    assert_eq!(takeoffs, 1);
    assert!(!was_up, "landed again");
}

#[test]
fn oversized_moves_are_clamped_to_unit_speed() {
    let mut net = Net::new(3);
    let me = net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            hide_secs: 1,
            ..config(1, 1)
        },
    );
    net.send(1, &ClientMsg::Start);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    let pos = |net: &Net| net.room.avatars().iter().find(|a| a.id == me).unwrap().body;
    let before = pos(&net);
    let input = Input {
        tick: Tick(1),
        mv: Vec2::new(30.0, 40.0),
        yaw: 1.0,
        jump: false,
        shoot: false,
    };
    net.send(1, &ClientMsg::Input(input));
    net.tick();
    let moved = pos(&net).pos.distance(before.pos);
    assert!(
        moved <= crate::rules::SEEKER_SPEED * crate::rules::DT + 1e-5,
        "{moved}"
    );
}

#[test]
fn while_hiding_the_seeker_is_sent_no_hider_positions() {
    let mut net = Net::new(2);
    let a = net.join(1, None);
    let b = net.join(2, None);
    let human_seeker = (0..20).find_map(|seed| {
        let config = LobbyConfig {
            hide_secs: 2,
            seed: Some(seed),
            ..config(2, 1)
        };
        let mut net = Net::new(2);
        net.join(1, None);
        net.join(2, None);
        net.configure(1, config);
        net.send(1, &ClientMsg::Start);
        [a, b].contains(&net.seeker()).then_some(config)
    });
    net.configure(1, human_seeker.expect("some seed picks a human seeker"));
    net.send(1, &ClientMsg::Start);
    net.tick();
    let seeker = net.seeker();
    let (sc, hc) = if seeker == a { (1, 2) } else { (2, 1) };

    let (phase, _, seen) = last_snapshot(&net.take(sc));
    assert!(matches!(phase, Phase::Hiding { .. }));
    assert_eq!(seen.iter().map(|s| s.id).collect::<Vec<_>>(), [seeker]);
    let (_, _, hider_sees) = last_snapshot(&net.take(hc));
    assert_eq!(hider_sees.len(), 3, "hiders see everyone");

    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    net.tick();
    let (_, _, seen) = last_snapshot(&net.take(sc));
    assert_eq!(seen.len(), 3, "the seeker sees everyone once seeking");
}

#[test]
fn the_host_passes_to_the_earliest_connected_human_when_gone() {
    let mut net = Net::new(1);
    let a = net.join(1, None);
    net.join(2, None);
    let c = net.join(3, None);
    net.leave(2);
    net.leave(1);
    net.ticks(GRACE_TICKS - 1);
    assert_eq!(net.room.host(), Some(a), "kept through the grace period");
    net.tick();
    assert_eq!(net.room.host(), Some(c), "the earliest still connected");
    let (host, roster) = last_roster(&net.take(3));
    assert_eq!(host, Some(c));
    assert_eq!(roster.iter().map(|m| m.id).collect::<Vec<_>>(), [c]);
    net.configure(3, config(1, 1));
    assert!(refusals(&net.take(3)).is_empty());
    assert_eq!(net.room.config(), config(1, 1));
}

#[test]
fn late_joiners_spectate_and_take_a_free_seat_next_round() {
    let mut net = Net::new(4);
    net.join(1, None);
    let b = net.join(2, None);
    net.configure(1, config(2, 1));
    net.send(1, &ClientMsg::Start);
    net.tick();

    let c = net.join(3, None);
    let msgs = net.take(3);
    assert_eq!(round_starts(&msgs), 1, "a late joiner gets the world");
    let (_, roster) = last_roster(&msgs);
    let seat = |roster: &[Member], id| roster.iter().find(|m| m.id == id).unwrap().seat;
    assert_eq!(seat(&roster, c), Seat::Spectating);
    net.tick();
    assert_eq!(
        last_snapshot(&net.take(3)).2.len(),
        3,
        "spectators see the round"
    );
    assert!(net.room.avatars().iter().all(|a| a.id != c));

    net.leave(2);
    net.tick_until(20 * 60, |p| matches!(p, Phase::Results { .. }));
    net.tick_until(RESULTS_TICKS + 1, |p| matches!(p, Phase::Hiding { .. }));
    let ids: Vec<PlayerId> = net.room.avatars().iter().map(|a| a.id).collect();
    assert!(ids.contains(&c), "the spectator took the free seat");
    assert!(!ids.contains(&b));
    let (_, roster) = last_roster(&net.take(3));
    assert_eq!(seat(&roster, c), Seat::Playing);
}

#[test]
fn a_full_lobby_seats_the_earliest_and_spectates_the_rest() {
    let mut net = Net::new(1);
    let a = net.join(1, None);
    let b = net.join(2, None);
    let c = net.join(3, None);
    net.configure(1, config(2, 0));
    let (_, roster) = last_roster(&net.take(3));
    let seats: Vec<(PlayerId, Seat)> = roster.iter().map(|m| (m.id, m.seat)).collect();
    assert_eq!(
        seats,
        [
            (a, Seat::Playing),
            (b, Seat::Playing),
            (c, Seat::Spectating)
        ]
    );
}

#[test]
fn idle_players_start_the_seek_spread_out_and_out_of_the_seekers_reach() {
    const HUMANS: u8 = 8;
    let n = u64::from(HUMANS);
    for kind in SceneKind::ALL {
        for seed in 0..40 {
            let mut net = Net::new(seed);
            for c in 1..=n {
                net.join(c, None);
            }
            let config = LobbyConfig {
                scene: Some(kind),
                seed: Some(seed),
                ..config(HUMANS, 0)
            };
            net.configure(1, config);
            net.send(1, &ClientMsg::Start);
            net.tick_until(20 * 10, |p| matches!(p, Phase::Seeking { .. }));
            net.tick();

            let avatars = net.room.avatars();
            assert_eq!(avatars.len(), HUMANS as usize);
            let seeker = net.seeker();
            let at = |id| avatars.iter().find(|a| a.id == id).unwrap().body.pos;
            for (i, a) in avatars.iter().enumerate() {
                for b in &avatars[i + 1..] {
                    let d = a.body.pos.distance(b.body.pos);
                    assert!(d >= 6.0, "{kind:?} seed {seed}: {:?}-{:?} {d}", a.id, b.id);
                }
                if a.id != seeker {
                    let d = a.body.pos.distance(at(seeker));
                    assert!(d >= 8.0, "{kind:?} seed {seed}: hider {:?} {d}", a.id);
                    assert!(d > crate::rules::CATCH_DIST);
                    assert_eq!(a.status, Status::Active);
                }
            }
            for c in 1..=n {
                let caught = net
                    .take(c)
                    .into_iter()
                    .any(|m| matches!(m, ServerMsg::Caught { .. }));
                assert!(
                    !caught,
                    "{kind:?} seed {seed}: a catch on the first seek tick"
                );
            }
        }
    }
}

#[test]
fn resuming_over_an_open_socket_tells_the_old_one_it_was_replaced() {
    let mut net = Net::new(1);
    let a = net.join(1, None);
    net.take(1);
    net.join(2, Some(a));
    assert!(
        net.take(1).iter().any(|m| matches!(m, ServerMsg::Replaced)),
        "the displaced socket learns why it closes, so it does not resume again"
    );
}

/// Two humans on a park, the hide phase over and a long seek begun.
/// Returns the net and the hider's id. Both humans stand still.
fn survival(seed: u64) -> (Net, PlayerId) {
    let (net, hider, _) = survival_conn(seed);
    (net, hider)
}

/// `survival`, and the hider's connection.
fn survival_conn(seed: u64) -> (Net, PlayerId, u64) {
    let mut net = Net::new(seed);
    let a = net.join(1, None);
    let b = net.join(2, None);
    net.configure(
        1,
        LobbyConfig {
            scene: Some(SceneKind::Park),
            seed: Some(seed),
            hide_secs: 1,
            seek_secs: 600,
            ..config(2, 0)
        },
    );
    net.send(1, &ClientMsg::Start);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    let (hider, conn) = if net.seeker() == a { (b, 2) } else { (a, 1) };
    (net, hider, conn)
}

fn round(net: &mut Net) -> &mut Round {
    match &mut net.room.stage {
        Stage::Round(r) => r,
        Stage::Lobby => panic!("a round is running"),
    }
}

fn hider_mut(net: &mut Net, id: PlayerId) -> &mut Avatar {
    round(net).avatars.get_mut(&id).expect("the hider plays")
}

fn status(net: &Net, id: PlayerId) -> Status {
    net.room
        .avatars()
        .iter()
        .find(|a| a.id == id)
        .expect("the hider plays")
        .status
}

/// A reachable cell with `pick` true, far from the seeker.
fn cell_where(net: &mut Net, pick: impl Fn(Vec2) -> bool) -> Vec2 {
    let r = round(net);
    let seeker = r.avatars[&r.seeker].state.body.pos;
    r.nav
        .reachable()
        .map(|i| r.nav.center(i))
        .find(|&p| pick(p) && p.distance(seeker) > 4.0)
        .expect("such a cell")
}

fn put(net: &mut Net, id: PlayerId, pos: Vec2) {
    hider_mut(net, id).state.body = Body {
        pos,
        ..Body::default()
    };
}

fn deaths(msgs: &[ServerMsg]) -> Vec<(PlayerId, Cause)> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Died { hider, cause } => Some((*hider, *cause)),
            _ => None,
        })
        .collect()
}

/// Puts the seek `left_secs` from its end, so the zone has shrunk.
fn late_in_the_seek(net: &mut Net, left_secs: u32) {
    let now = net.room.now();
    round(net).clock = Clock::Seeking {
        until: now.plus(secs(left_secs)),
    };
}

#[test]
fn a_hider_outside_the_zone_for_more_than_ten_seconds_dies() {
    let (mut net, hider) = survival(1);
    late_in_the_seek(&mut net, 60);
    let edge = cell_where(&mut net, |p| p.x > 19.0);
    put(&mut net, hider, edge);
    net.take(1);
    net.ticks(secs(DANGER_SECS));
    assert_eq!(status(&net, hider), Status::Active, "10 s is not more");
    net.tick();
    assert_eq!(status(&net, hider), Status::Died(Cause::Zone));
    assert_eq!(deaths(&net.take(1)), [(hider, Cause::Zone)]);
}

#[test]
fn stepping_back_into_the_zone_resets_the_danger_clock() {
    let (mut net, hider) = survival(1);
    late_in_the_seek(&mut net, 60);
    let edge = cell_where(&mut net, |p| p.x > 19.0);
    let safe = cell_where(&mut net, |p| p.x.abs() < 8.0 && p.y.abs() < 8.0);
    put(&mut net, hider, edge);
    net.ticks(secs(8));
    assert!(hider_mut(&mut net, hider).vitals.danger > 0, "counting");
    put(&mut net, hider, safe);
    net.tick();
    assert_eq!(hider_mut(&mut net, hider).vitals.danger, 0);
    put(&mut net, hider, edge);
    net.ticks(secs(8));
    assert_eq!(status(&net, hider), Status::Active);
}

#[test]
fn the_zone_is_whole_at_the_start_of_the_seek() {
    let (mut net, hider) = survival(1);
    let edge = cell_where(&mut net, |p| p.x > 19.0);
    put(&mut net, hider, edge);
    net.ticks(secs(DANGER_SECS + 1));
    assert_eq!(status(&net, hider), Status::Active);
}

#[test]
fn a_hider_with_no_water_dies_of_thirst_but_not_while_in_a_spring() {
    let (mut net, hider) = survival(2);
    let dry = cell_where(&mut net, |p| p.x.abs() < 15.0);
    put(&mut net, hider, dry);
    hider_mut(&mut net, hider).vitals.water = 0.01;
    net.take(1);
    net.ticks(secs(2));
    assert_eq!(status(&net, hider), Status::Died(Cause::Thirst));
    assert_eq!(deaths(&net.take(1)), [(hider, Cause::Thirst)]);

    let (mut net, hider) = survival(2);
    let spring = round(&mut net).world.springs[0].center;
    put(&mut net, hider, spring);
    hider_mut(&mut net, hider).vitals.water = 0.01;
    net.ticks(secs(5));
    assert_eq!(status(&net, hider), Status::Active);
    assert!(hider_mut(&mut net, hider).vitals.water > 0.95, "drank");
}

#[test]
fn water_runs_out_after_its_full_span() {
    let (mut net, hider) = survival(2);
    let spring = round(&mut net).world.springs[0].center;
    let dry = cell_where(&mut net, |p| {
        p.distance(spring) > 6.0 && p.x.abs() < 10.0 && p.y.abs() < 10.0
    });
    put(&mut net, hider, dry);
    hider_mut(&mut net, hider).vitals = Vitals::FULL;
    net.ticks(secs(WATER_SECS) - secs(1));
    assert_eq!(status(&net, hider), Status::Active);
    net.ticks(secs(2));
    assert_eq!(status(&net, hider), Status::Died(Cause::Thirst));
}

#[test]
fn standing_on_food_eats_it_in_its_time_and_an_empty_stomach_only_slows() {
    let (mut net, hider) = survival(3);
    let spot = round(&mut net).world.food[0];
    hider_mut(&mut net, hider).vitals.food = 0.2;
    put(&mut net, hider, Vec2::new(spot.at.x, spot.at.z));
    net.ticks(spot.dish.eat_ticks() - 1);
    assert_eq!(round(&mut net).food & 1, 1, "not yet");
    assert!(hider_mut(&mut net, hider).vitals.chew > 0.5);
    net.tick();
    assert_eq!(round(&mut net).food & 1, 0, "eaten with no key held");
    let v = hider_mut(&mut net, hider).vitals;
    let drained = spot.dish.eat_ticks() as f32 / secs(FOOD_SECS) as f32;
    let want = 0.2 + spot.dish.fill() - drained;
    assert!((v.food - want).abs() < 0.01, "food {} not {want}", v.food);
    assert_eq!(v.chew, 0.0);

    hider_mut(&mut net, hider).vitals.food = 0.0;
    let spring = round(&mut net).world.springs[0].center;
    put(&mut net, hider, spring);
    round(&mut net).food = 0;
    net.ticks(secs(30));
    assert_eq!(status(&net, hider), Status::Active, "hunger never kills");
}

#[test]
fn everyone_is_told_who_is_drinking_and_who_is_eating_what() {
    let (mut net, hider) = survival(3);
    let spring = round(&mut net).world.springs[0].center;
    let spot = round(&mut net).world.food[0];
    put(&mut net, hider, spring);
    hider_mut(&mut net, hider).vitals.water = 0.5;
    net.tick();
    assert_eq!(hider_mut(&mut net, hider).state.busy, Some(Busy::Drinking));
    net.ticks(secs(DRINK_SECS));
    assert_eq!(hider_mut(&mut net, hider).state.busy, None, "full");

    put(&mut net, hider, Vec2::new(spot.at.x, spot.at.z));
    hider_mut(&mut net, hider).vitals.food = 0.2;
    net.tick();
    let eating = Some(Busy::Eating { spot: 0 });
    assert_eq!(hider_mut(&mut net, hider).state.busy, eating);
    net.ticks(spot.dish.eat_ticks());
    assert_eq!(hider_mut(&mut net, hider).state.busy, None, "eaten");
}

#[test]
fn stepping_off_food_starts_it_over() {
    let (mut net, hider) = survival(4);
    let spot = round(&mut net).world.food[0];
    let meal = Vec2::new(spot.at.x, spot.at.z);
    let off = cell_where(&mut net, |p| p.distance(meal) > 4.0 && p.x.abs() < 15.0);
    hider_mut(&mut net, hider).vitals.food = 0.2;
    let half = spot.dish.eat_ticks() / 2 + 1;
    put(&mut net, hider, meal);
    net.ticks(half);
    put(&mut net, hider, off);
    net.tick();
    assert_eq!(hider_mut(&mut net, hider).vitals.chew, 0.0);
    put(&mut net, hider, meal);
    net.ticks(half);
    assert_eq!(round(&mut net).food & 1, 1, "two half meals are not a meal");
}

#[test]
fn a_full_stomach_leaves_the_food_for_someone_else() {
    let (mut net, hider) = survival(3);
    let spot = round(&mut net).world.food[0];
    put(&mut net, hider, Vec2::new(spot.at.x, spot.at.z));
    hider_mut(&mut net, hider).vitals.food = 1.0;
    net.ticks(spot.dish.eat_ticks() + 5);
    assert_eq!(round(&mut net).food & 1, 1, "left alone while full");
}

#[test]
fn eaten_food_regrows_in_time() {
    let (mut net, hider) = survival(3);
    let spring = round(&mut net).world.springs[0].center;
    put(&mut net, hider, spring);
    round(&mut net).food = 0;
    net.ticks(secs(FOOD_REGROW_SECS));
    let ripe = round(&mut net).food.count_ones();
    assert!(ripe > 0, "some food regrew");
    let spots = round(&mut net).world.food.len() as u32;
    assert!(ripe < spots, "but slowly: {ripe} of {spots}");
}

/// How far the hider walks in 20 ticks at `food`, straight along an open
/// heading.
fn walked(food: f32) -> f32 {
    let (mut net, hider) = survival(4);
    let start = cell_where(&mut net, |p| p.x.abs() < 10.0 && p.y.abs() < 10.0);
    put(&mut net, hider, start);
    hider_mut(&mut net, hider).vitals.food = food;
    round(&mut net).food = 0;
    let world = round(&mut net).world.clone();
    let yaw = (0..32)
        .map(|i| i as f32 * std::f32::consts::TAU / 32.0)
        .find(|&yaw| world.ray_clear(start, start + crate::geom::facing(yaw) * 5.0, 0.01))
        .expect("an open heading");
    let conn = if net.seeker() == PlayerId(1) { 2 } else { 1 };
    for t in 1..=20 {
        let input = Input {
            tick: Tick(t),
            mv: Vec2::new(1.0, 0.0),
            yaw,
            jump: false,
            shoot: false,
        };
        net.send(conn, &ClientMsg::Input(input));
        net.tick();
    }
    hider_mut(&mut net, hider).state.body.pos.distance(start)
}

#[test]
fn low_food_slows_a_hider_and_empty_food_slows_it_more() {
    let (full, low, empty) = (walked(1.0), walked(0.2), walked(0.0));
    assert!((low / full - HUNGRY_PACE).abs() < 0.02, "{low} / {full}");
    assert!(
        (empty / full - STARVING_PACE).abs() < 0.02,
        "{empty} / {full}"
    );
}

#[test]
fn hider_bots_drink_and_eat_and_outlive_their_water() {
    for seed in 0..3 {
        for scene in SceneKind::ALL {
            let mut net = Net::new(seed);
            net.join(1, None);
            net.configure(
                1,
                LobbyConfig {
                    scene: Some(scene),
                    seed: Some(seed),
                    seek_secs: 240,
                    ..config(1, 3)
                },
            );
            net.send(1, &ClientMsg::Start);
            net.tick_until(20 * 260, |p| matches!(p, Phase::Results { .. }));
            let bots: BTreeSet<PlayerId> = net.room.bots.iter().copied().collect();
            let died: Vec<_> = deaths(&net.take(1))
                .into_iter()
                .filter(|(id, _)| bots.contains(id))
                .collect();
            assert_eq!(died, [], "{scene:?} seed {seed}: bot hiders survive");
        }
    }
}

#[test]
fn only_the_host_takes_a_running_round_back_to_the_lobby() {
    let (mut net, _, _) = two_humans();
    net.take(2);
    net.send(2, &ClientMsg::ToLobby);
    assert_eq!(refusals(&net.take(2)), [Refusal::NotHost]);
    assert!(matches!(net.room.phase(), Phase::Hiding { .. }));

    net.send(1, &ClientMsg::ToLobby);
    assert_eq!(net.room.phase(), Phase::Lobby);
    net.tick();
    let (phase, _, avatars) = last_snapshot(&net.take(2));
    assert_eq!(phase, Phase::Lobby, "the guest is told");
    assert!(avatars.is_empty());

    net.configure(
        1,
        LobbyConfig {
            seek_secs: 45,
            ..net.room.config()
        },
    );
    assert_eq!(net.room.config().seek_secs, 45, "settings open again");
    net.send(1, &ClientMsg::ToLobby);
    assert!(refusals(&net.take(1)).is_empty(), "a no-op in the lobby");
    net.send(1, &ClientMsg::Start);
    assert!(matches!(net.room.phase(), Phase::Hiding { .. }));
}

#[test]
fn going_to_the_lobby_from_the_results_stops_the_next_round() {
    let (mut net, _, _) = two_humans();
    round(&mut net).clock = Clock::Results {
        until: net.room.now().plus(5),
        winner: Role::Hider,
        champion: None,
    };
    net.send(1, &ClientMsg::ToLobby);
    net.ticks(20);
    assert_eq!(net.room.phase(), Phase::Lobby);
    assert_eq!(round_starts(&net.take(2)), 1, "only the first round");
}

/// Puts the hider on the flask of `potion` and steps once to drink it.
/// Returns the flask's index.
fn drink(net: &mut Net, hider: PlayerId, potion: Potion) -> usize {
    let flasks = round(net).world.flasks.clone();
    let (i, f) = flasks
        .iter()
        .enumerate()
        .find(|(_, f)| f.potion == potion)
        .expect("one of each potion");
    put(net, hider, Vec2::new(f.at.x, f.at.z));
    net.tick();
    i
}

#[test]
fn walking_onto_a_flask_drinks_it_and_the_potion_wears_off() {
    let (mut net, hider) = survival(5);
    let i = drink(&mut net, hider, Potion::Swift);
    assert_eq!(round(&mut net).flasks & (1 << i), 0, "emptied");
    let effect = hider_mut(&mut net, hider).vitals.effect.expect("at work");
    assert_eq!(effect.potion, Potion::Swift);
    let spring = round(&mut net).world.springs[0].center;
    put(&mut net, hider, spring);
    net.ticks(secs(Potion::Swift.secs()) - 2);
    assert!(hider_mut(&mut net, hider).vitals.effect.is_some(), "still");
    net.ticks(2);
    assert_eq!(hider_mut(&mut net, hider).vitals.effect, None, "worn off");
    net.ticks(secs(FLASK_REFILL_SECS) * 4);
    assert_ne!(round(&mut net).flasks & (1 << i), 0, "filled again");
}

#[test]
fn a_veiled_hider_is_left_out_of_the_seekers_snapshots_only() {
    let mut net = Net::new(6);
    let a = net.join(1, None);
    let b = net.join(2, None);
    net.join(3, None);
    net.configure(
        1,
        LobbyConfig {
            hide_secs: 1,
            seek_secs: 600,
            ..config(3, 0)
        },
    );
    net.send(1, &ClientMsg::Start);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    let seeker = net.seeker();
    let conn_of = |id: PlayerId| {
        if id == a {
            1
        } else if id == b {
            2
        } else {
            3
        }
    };
    let hiders: Vec<PlayerId> = net
        .room
        .avatars()
        .iter()
        .filter(|x| x.role == Role::Hider)
        .map(|x| x.id)
        .collect();
    let (veiled, other) = (hiders[0], hiders[1]);
    drink(&mut net, veiled, Potion::Veil);
    for c in 1..=3 {
        net.take(c);
    }
    net.tick();
    let sees = |net: &mut Net, conn: u64, id: PlayerId| {
        let (_, _, avatars) = last_snapshot(&net.take(conn));
        avatars.iter().any(|x| x.id == id)
    };
    assert!(!sees(&mut net, conn_of(seeker), veiled), "the seeker can't");
    assert!(sees(&mut net, conn_of(other), veiled), "another hider can");
    assert!(sees(&mut net, conn_of(veiled), veiled), "and so can you");
    net.ticks(secs(Potion::Veil.secs()));
    assert!(
        sees(&mut net, conn_of(seeker), veiled),
        "until it wears off"
    );
}

/// The last snapshot's vitals.
fn vitals_in(msgs: &[ServerMsg]) -> Option<Vitals> {
    msgs.iter()
        .rev()
        .find_map(|m| match m {
            ServerMsg::Snapshot { vitals, .. } => Some(*vitals),
            _ => None,
        })
        .expect("a snapshot")
}

#[test]
fn a_seeker_eats_drinks_and_takes_potions_but_never_dies_of_thirst_or_the_zone() {
    let (mut net, hider, hider_conn) = survival_conn(3);
    let seeker = net.seeker();
    let conn = if hider_conn == 1 { 2 } else { 1 };
    let springs = round(&mut net).world.springs.clone();
    put(&mut net, hider, springs[0].center);
    let dry = cell_where(&mut net, |p| {
        p.x.abs() < 15.0 && springs.iter().all(|w| w.center.distance(p) > 4.0)
    });
    put(&mut net, seeker, dry);
    hider_mut(&mut net, seeker).vitals.water = 0.01;
    net.ticks(secs(3));
    assert_eq!(status(&net, seeker), Status::Active, "no death by thirst");
    assert_eq!(hider_mut(&mut net, seeker).vitals.water, 0.0, "but thirsty");

    late_in_the_seek(&mut net, 60);
    let edge = cell_where(&mut net, |p| p.x > 19.0);
    put(&mut net, seeker, edge);
    net.ticks(secs(DANGER_SECS + 2));
    assert_eq!(status(&net, seeker), Status::Active, "nor by the zone");
    assert_eq!(deaths(&net.take(conn)), []);

    let spring = springs.last().expect("a spring").center;
    put(&mut net, seeker, spring);
    net.ticks(secs(DRINK_SECS) + 5);
    assert!(hider_mut(&mut net, seeker).vitals.water > 0.95, "drank");

    let spot = round(&mut net).world.food[0];
    round(&mut net).food |= 1;
    put(&mut net, seeker, Vec2::new(spot.at.x, spot.at.z));
    hider_mut(&mut net, seeker).vitals.food = 0.2;
    net.ticks(spot.dish.eat_ticks());
    assert_eq!(round(&mut net).food & 1, 0, "eaten");
    let food = hider_mut(&mut net, seeker).vitals.food;
    assert!(food > 0.2 + spot.dish.fill() - 0.05, "fed: {food}");

    drink(&mut net, seeker, Potion::Swift);
    let effect = hider_mut(&mut net, seeker).vitals.effect;
    assert_eq!(effect.map(|e| e.potion), Some(Potion::Swift));
    let sent = vitals_in(&net.take(conn)).expect("a seeker gets its vitals");
    assert_eq!(sent.effect.map(|e| e.potion), Some(Potion::Swift));
}

#[test]
fn a_veiled_seeker_is_left_out_of_the_hiders_snapshots_and_senses() {
    let (mut net, seeker, [a, _]) = three(Mode::Classic);
    drink(&mut net, seeker, Potion::Veil);
    for c in 1..=3 {
        net.take(c);
    }
    net.tick();
    let sees = |net: &mut Net, who: PlayerId, id: PlayerId| {
        let (_, _, avatars) = last_snapshot(&net.take(u64::from(who.0)));
        avatars.iter().any(|x| x.id == id)
    };
    assert!(!sees(&mut net, a, seeker), "a hider can't");
    assert!(sees(&mut net, seeker, seeker), "the seeker sees itself");
    let r = round(&mut net);
    let veiled = &r.avatars[&seeker];
    let viewer = |role| AvatarState {
        id: PlayerId(999),
        role,
        ..veiled.state
    };
    assert!(
        !veiled.visible_to(&viewer(Role::Hider), Mode::Classic, &r.world),
        "nor can hider bots"
    );
    assert!(veiled.visible_to(&viewer(Role::Seeker), Mode::Classic, &r.world));
    net.ticks(secs(Potion::Veil.secs()));
    assert!(sees(&mut net, a, seeker), "until it wears off");
}

#[test]
fn a_hider_turned_zombie_keeps_its_vitals() {
    let (mut net, seeker, [a, b]) = three(Mode::Zombie);
    let spot = open_spot(&mut net);
    let far = far_from(&mut net, &[spot]);
    place(&mut net, b, far);
    place(&mut net, seeker, spot);
    place(&mut net, a, spot + Vec2::new(0.0, 1.0));
    hider_mut(&mut net, a).vitals.food = 0.3;
    net.tick();
    assert_eq!(role(&net, a), Role::Seeker);
    net.ticks(secs(TURN_SECS) + 1);
    assert_eq!(status(&net, a), Status::Active);
    let v = vitals_in(&net.take(u64::from(a.0))).expect("its vitals");
    assert!(
        v.food < 0.3 && v.food > 0.25,
        "kept and hungering: {}",
        v.food
    );
}

/// Three humans on a park in `mode`, the seek begun. Returns the net, the
/// seeker, and the two hiders. Everyone stands still unless moved.
fn three(mode: Mode) -> (Net, PlayerId, [PlayerId; 2]) {
    let mut net = Net::new(5);
    let ids = [net.join(1, None), net.join(2, None), net.join(3, None)];
    net.configure(
        1,
        LobbyConfig {
            hide_secs: 1,
            seek_secs: 600,
            mode,
            ..config(3, 0)
        },
    );
    net.send(1, &ClientMsg::Start);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    let seeker = net.seeker();
    let mut hiders = ids.into_iter().filter(|&id| id != seeker);
    let hiders = [
        hiders.next().expect("two hiders"),
        hiders.next().expect("two hiders"),
    ];
    (net, seeker, hiders)
}

/// An open spot where a seeker facing +Z (yaw 0) can catch a hider one
/// metre ahead.
fn open_spot(net: &mut Net) -> Vec2 {
    let r = round(net);
    let at = |pos: Vec2| Body {
        pos,
        ..Body::default()
    };
    r.nav
        .reachable()
        .map(|i| r.nav.center(i))
        .find(|&p| can_catch(at(p), at(p + Vec2::new(0.0, 1.0)), &r.world, r.tuning))
        .expect("an open spot")
}

/// A reachable spot more than 12 m from each of `from`.
fn far_from(net: &mut Net, from: &[Vec2]) -> Vec2 {
    let r = round(net);
    r.nav
        .reachable()
        .map(|i| r.nav.center(i))
        .find(|p| from.iter().all(|f| p.distance(*f) > 12.0))
        .expect("a far spot")
}

fn place(net: &mut Net, id: PlayerId, pos: Vec2) {
    hider_mut(net, id).state.body = Body {
        pos,
        ..Body::default()
    };
}

fn role(net: &Net, id: PlayerId) -> Role {
    net.room
        .avatars()
        .iter()
        .find(|a| a.id == id)
        .expect("plays")
        .role
}

fn thaws(msgs: &[ServerMsg]) -> Vec<(PlayerId, PlayerId)> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Thawed { hider, by } => Some((*hider, *by)),
            _ => None,
        })
        .collect()
}

#[test]
fn in_classic_a_caught_hider_is_out_for_the_round() {
    let (mut net, seeker, [a, b]) = three(Mode::Classic);
    let spot = open_spot(&mut net);
    let far = far_from(&mut net, &[spot]);
    place(&mut net, seeker, spot);
    place(&mut net, a, spot + Vec2::new(0.0, 1.0));
    place(&mut net, b, far);
    net.tick();
    assert_eq!(status(&net, a), Status::Caught);
    assert_eq!(role(&net, a), Role::Hider);
    place(&mut net, b, spot + Vec2::new(0.0, 1.5));
    net.ticks(2);
    assert!(round_ends(&net.take(1)).contains(&Role::Seeker));
}

#[test]
fn in_freeze_a_caught_hider_freezes_until_a_teammate_reaches_it() {
    let (mut net, seeker, [a, b]) = three(Mode::Freeze);
    let spot = open_spot(&mut net);
    let far = far_from(&mut net, &[spot]);
    place(&mut net, seeker, spot);
    place(&mut net, a, spot + Vec2::new(0.0, 1.0));
    place(&mut net, b, far);
    net.tick();
    assert_eq!(status(&net, a), Status::Frozen);
    assert!(
        matches!(net.room.phase(), Phase::Seeking { .. }),
        "b is free"
    );
    // Frozen hiders don't move, whatever they send.
    let before = net
        .room
        .avatars()
        .iter()
        .find(|s| s.id == a)
        .map(|s| s.body);
    let conn = u64::from(a.0);
    for tick in 1..=3 {
        let input = Input {
            tick: Tick(tick),
            mv: Vec2::new(1.0, 0.0),
            ..Input::default()
        };
        net.send(conn, &ClientMsg::Input(input));
        net.tick();
    }
    assert_eq!(
        net.room
            .avatars()
            .iter()
            .find(|s| s.id == a)
            .map(|s| s.body),
        before
    );

    place(&mut net, seeker, far);
    net.take(1);
    let frozen_at = round(&mut net).avatars[&a].state.body.pos;
    place(&mut net, b, frozen_at + Vec2::new(0.8, 0.0));
    net.ticks(secs(RESCUE_SECS) - 1);
    assert_eq!(status(&net, a), Status::Frozen, "a rescue takes time");
    net.tick();
    assert_eq!(status(&net, a), Status::Active);
    assert_eq!(thaws(&net.take(1)), [(a, b)]);
}

#[test]
fn in_freeze_a_rescuer_who_steps_away_starts_over() {
    let (mut net, seeker, [a, b]) = three(Mode::Freeze);
    let spot = open_spot(&mut net);
    let far = far_from(&mut net, &[spot]);
    place(&mut net, seeker, spot);
    place(&mut net, a, spot + Vec2::new(0.0, 1.0));
    place(&mut net, b, far);
    net.tick();
    assert_eq!(status(&net, a), Status::Frozen);
    place(&mut net, seeker, far);
    let frozen_at = round(&mut net).avatars[&a].state.body.pos;
    let beside = frozen_at + Vec2::new(0.8, 0.0);
    let away = frozen_at + Vec2::new(5.0, 0.0);

    place(&mut net, b, beside);
    net.ticks(secs(RESCUE_SECS) - 1);
    place(&mut net, b, away);
    net.tick();
    place(&mut net, b, beside);
    net.ticks(secs(RESCUE_SECS) - 1);
    assert_eq!(status(&net, a), Status::Frozen, "the step away reset it");
    net.tick();
    assert_eq!(status(&net, a), Status::Active);
}

#[test]
fn in_freeze_the_seeker_wins_once_every_hider_is_frozen() {
    let (mut net, seeker, [a, b]) = three(Mode::Freeze);
    let spot = open_spot(&mut net);
    place(&mut net, seeker, spot);
    // Both in reach at once: a hider frozen this tick thaws no one.
    place(&mut net, a, spot + Vec2::new(-0.2, 1.0));
    place(&mut net, b, spot + Vec2::new(0.2, 1.0));
    net.tick();
    assert_eq!(status(&net, a), Status::Frozen);
    assert_eq!(status(&net, b), Status::Frozen);
    assert!(round_ends(&net.take(1)).contains(&Role::Seeker));
}

#[test]
fn in_zombie_a_caught_hider_turns_then_seeks_and_the_seekers_win_together() {
    let (mut net, seeker, [a, b]) = three(Mode::Zombie);
    let spot = open_spot(&mut net);
    let far = far_from(&mut net, &[spot]);
    let elsewhere = far_from(&mut net, &[spot, far]);
    place(&mut net, seeker, spot);
    place(&mut net, a, spot + Vec2::new(0.0, 1.0));
    place(&mut net, b, far);
    net.tick();
    assert_eq!(role(&net, a), Role::Seeker);
    assert!(matches!(status(&net, a), Status::Turning { .. }));
    assert!(matches!(net.room.phase(), Phase::Seeking { .. }));

    // While turning it catches no one.
    place(&mut net, seeker, far);
    place(&mut net, a, spot);
    place(&mut net, b, spot + Vec2::new(0.0, 1.0));
    net.tick();
    assert_eq!(status(&net, b), Status::Active);
    place(&mut net, b, elsewhere);
    net.ticks(secs(TURN_SECS));
    assert_eq!(status(&net, a), Status::Active);

    net.take(1);
    place(&mut net, a, spot);
    place(&mut net, b, spot + Vec2::new(0.0, 1.0));
    net.tick();
    assert_eq!(role(&net, b), Role::Seeker);
    assert!(round_ends(&net.take(1)).contains(&Role::Seeker));
}

#[test]
fn bot_rounds_finish_in_every_mode_and_freeze_bots_thaw_each_other() {
    for mode in [Mode::Freeze, Mode::Zombie] {
        let mut thawed = 0;
        for seed in 0..3 {
            let mut net = Net::new(99);
            net.join(1, None);
            net.configure(
                1,
                LobbyConfig {
                    scene: Some(SceneKind::ALL[seed as usize % SceneKind::ALL.len()]),
                    seed: Some(seed),
                    seek_secs: 90,
                    mode,
                    ..config(1, 4)
                },
            );
            net.send(1, &ClientMsg::Start);
            net.tick_until(20 * 100, |p| matches!(p, Phase::Results { .. }));
            thawed += thaws(&net.take(1)).len();
        }
        if mode == Mode::Freeze {
            assert!(thawed > 0, "no bot ever thawed a teammate");
        }
    }
}

/// Each `Shot`'s archer, and each `Caught` as `(hider, by)`.
type Volley = (Vec<PlayerId>, Vec<(PlayerId, PlayerId)>);

fn shots(msgs: &[ServerMsg]) -> Volley {
    let shot = msgs
        .iter()
        .filter_map(|m| match m {
            ServerMsg::Shot { by } => Some(*by),
            _ => None,
        })
        .collect();
    let caught = msgs
        .iter()
        .filter_map(|m| match m {
            ServerMsg::Caught { hider, by } => Some((*hider, *by)),
            _ => None,
        })
        .collect();
    (shot, caught)
}

/// The last snapshot's stocked racks and what the recipient holds.
fn quiver(msgs: &[ServerMsg]) -> (u8, Option<Arms>) {
    msgs.iter()
        .rev()
        .find_map(|m| match m {
            ServerMsg::Snapshot { racks, arms, .. } => Some((*racks, *arms)),
            _ => None,
        })
        .expect("a snapshot")
}

/// The last snapshot's shots.
fn flights(msgs: &[ServerMsg]) -> Vec<Projectile> {
    msgs.iter()
        .rev()
        .find_map(|m| match m {
            ServerMsg::Snapshot { flights, .. } => Some(flights.clone()),
            _ => None,
        })
        .expect("a snapshot")
}

/// A bow's shots in hand.
fn bow() -> u8 {
    Weapon::Bow.spec().ammo
}

/// A bow's range at even balance.
fn bow_range() -> f32 {
    Weapon::Bow.spec().range(Tuning::default())
}

/// Ticks an arrow takes to fly its whole range at even balance, and one
/// more for it to leave the snapshots.
fn flight_ticks() -> u32 {
    (bow_range() / Weapon::Bow.spec().step()) as u32 + 2
}

/// Beyond a catch's reach, within an arrow's.
const ARROW_RANGE: f32 = 8.0;
/// Off the aim line, but inside the catch cone's angle.
const OFF_LINE: f32 = std::f32::consts::PI / 6.0;

/// An open spot from which a seeker facing +Z (yaw 0) shoots a hider
/// `ARROW_RANGE` ahead, and one turned `OFF_LINE` shoots a hider that far
/// along its own yaw.
fn lane(net: &mut Net) -> Vec2 {
    let r = round(net);
    let at = |pos: Vec2, yaw: f32| Body {
        pos,
        yaw,
        ..Body::default()
    };
    let clear = |p: Vec2, yaw: f32| {
        let to = p + crate::geom::facing(yaw) * ARROW_RANGE;
        r.nav.in_largest(to) && shot_hits(at(p, yaw), Weapon::Bow, at(to, 0.0), &r.world, r.tuning)
    };
    r.nav
        .reachable()
        .map(|i| r.nav.center(i))
        .find(|&p| clear(p, 0.0) && clear(p, OFF_LINE))
        .expect("an open lane")
}

/// Sends `who`'s `tick`th input, standing, facing `yaw`, and holding
/// Shoot or not, and steps once.
fn aim(net: &mut Net, who: PlayerId, tick: u32, yaw: f32, shoot: bool) {
    let input = Input {
        tick: Tick(tick),
        yaw,
        shoot,
        ..Input::default()
    };
    net.send(u64::from(who.0), &ClientMsg::Input(input));
    net.tick();
}

/// `three(mode)` with the seeker armed on a lane, hider `a` `ARROW_RANGE`
/// ahead of it, and hider `b` far away. Returns the lane's spot too.
fn archery(mode: Mode) -> (Net, PlayerId, [PlayerId; 2], Vec2) {
    let (mut net, seeker, [a, b]) = three(mode);
    let spot = posted(&mut net, seeker, a, b);
    (net, seeker, [a, b], spot)
}

/// Arms `archer` on a lane facing +Z with `mark` `ARROW_RANGE` ahead and
/// `rest` far away, and clears every inbox. Returns the lane's spot.
fn posted(net: &mut Net, archer: PlayerId, mark: PlayerId, rest: PlayerId) -> Vec2 {
    let spot = lane(net);
    let ahead = spot + Vec2::new(0.0, ARROW_RANGE);
    let far = far_from(net, &[spot, ahead]);
    place(net, archer, spot);
    place(net, mark, ahead);
    place(net, rest, far);
    hider_mut(net, archer).arms = Some(Arms::full(Weapon::Bow));
    for c in 1..=3 {
        net.take(c);
    }
    spot
}

fn downs(msgs: &[ServerMsg]) -> Vec<(PlayerId, PlayerId)> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Downed { player, by } => Some((*player, *by)),
            _ => None,
        })
        .collect()
}

fn body(net: &mut Net, id: PlayerId) -> Body {
    hider_mut(net, id).state.body
}

#[test]
fn a_hiders_arrow_downs_the_seeker_who_cannot_move_catch_or_shoot_until_it_wears_off() {
    let (mut net, seeker, [a, b]) = three(Mode::Classic);
    posted(&mut net, a, seeker, b);
    aim(&mut net, a, 1, 0.0, true);
    assert_eq!(status(&net, seeker), Status::Active, "in flight");
    let mut until = None;
    for _ in 0..flight_ticks() {
        net.tick();
        if until.is_none() && status(&net, seeker) != Status::Active {
            until = Some(net.room.now().plus(secs(DOWN_SECS)));
        }
    }
    let until = until.expect("downed on arrival");
    assert_eq!(status(&net, seeker), Status::Down { until });
    assert_eq!(arrows(&mut net, a), bow() - 1);
    let msgs = net.take(u64::from(b.0));
    assert_eq!(shots(&msgs), (vec![a], vec![]));
    assert_eq!(downs(&msgs), [(seeker, a)]);
    for c in 1..=3 {
        net.take(c);
    }

    let at = body(&mut net, seeker);
    place(&mut net, b, at.pos + Vec2::new(0.0, 1.0));
    hider_mut(&mut net, seeker).arms = Some(Arms::full(Weapon::Bow));
    for t in 1..=6 {
        let input = Input {
            tick: Tick(t),
            mv: Vec2::new(1.0, 0.0),
            shoot: t % 2 == 1,
            ..Input::default()
        };
        net.send(u64::from(seeker.0), &ClientMsg::Input(input));
        net.tick();
    }
    assert_eq!(body(&mut net, seeker).pos, at.pos, "can't move");
    assert_eq!(status(&net, b), Status::Active, "can't catch");
    assert_eq!(arrows(&mut net, seeker), bow(), "can't shoot");
    assert!(shots(&net.take(1)).0.is_empty());

    let still = Input {
        tick: Tick(7),
        ..Input::default()
    };
    net.send(u64::from(seeker.0), &ClientMsg::Input(still));
    while net.room.now().plus(1) < until {
        net.tick();
    }
    assert_eq!(status(&net, seeker), Status::Down { until }, "not yet");
    net.tick();
    assert_eq!(status(&net, seeker), Status::Active, "up on time");
    assert_eq!(status(&net, b), Status::Caught, "and catching again");
}

#[test]
fn a_hiders_arrow_downs_a_teammate_who_stays_in_the_round_until_caught() {
    let (mut net, seeker, [a, b]) = three(Mode::Classic);
    let spot = posted(&mut net, a, b, seeker);
    aim(&mut net, a, 1, 0.0, true);
    net.ticks(flight_ticks());
    assert!(matches!(status(&net, b), Status::Down { .. }));
    assert_eq!(status(&net, seeker), Status::Active);
    assert_eq!(downs(&net.take(1)), [(b, a)]);

    let rack = round(&mut net).world.racks[0].at;
    let food = hider_mut(&mut net, b).vitals.food;
    place(&mut net, b, Vec2::new(rack.x, rack.z));
    net.ticks(5);
    assert_eq!(arrows(&mut net, b), 0, "a downed hider takes no weapon");
    assert!(
        hider_mut(&mut net, b).vitals.food < food,
        "but still hungers"
    );

    let at_a = body(&mut net, a).pos;
    place(&mut net, seeker, at_a);
    net.tick();
    assert_eq!(status(&net, a), Status::Caught);
    assert!(
        matches!(net.room.phase(), Phase::Seeking { .. }),
        "a downed hider keeps the round going"
    );

    place(&mut net, b, spot + Vec2::new(0.0, ARROW_RANGE));
    place(&mut net, seeker, spot);
    hider_mut(&mut net, seeker).arms = Some(Arms::full(Weapon::Bow));
    net.take(1);
    aim(&mut net, seeker, 1, 0.0, true);
    net.ticks(flight_ticks());
    assert_eq!(
        status(&net, b),
        Status::Caught,
        "a seeker's arrow still catches"
    );
    assert!(round_ends(&net.take(1)).contains(&Role::Seeker));
}

#[test]
fn a_seeker_catches_a_downed_hider_by_hand() {
    let (mut net, seeker, [a, b]) = three(Mode::Freeze);
    posted(&mut net, a, b, seeker);
    aim(&mut net, a, 1, 0.0, true);
    let at_b = body(&mut net, b).pos;
    place(&mut net, seeker, at_b);
    net.tick();
    assert_eq!(status(&net, b), Status::Frozen);
}

fn arrows(net: &mut Net, id: PlayerId) -> u8 {
    hider_mut(net, id).arms.map_or(0, |a| a.ammo)
}

/// The ground under rack `i`, and its weapon.
fn rack(net: &mut Net, i: usize) -> (Vec2, Weapon) {
    let r = round(net).world.racks[i];
    (Vec2::new(r.at.x, r.at.z), r.weapon)
}

/// The index of the first rack holding `weapon`.
fn rack_of(net: &mut Net, weapon: Weapon) -> usize {
    round(net)
        .world
        .racks
        .iter()
        .position(|r| r.weapon == weapon)
        .expect("every world racks every weapon")
}

#[test]
fn a_player_takes_a_weapon_it_walks_onto_and_the_rack_restocks() {
    let (mut net, seeker, [a, _]) = three(Mode::Classic);
    let all = (1u8 << MAX_RACKS) - 1;
    assert_eq!(
        quiver(&net.take(1)).0,
        all,
        "every rack stocked at the start"
    );
    let i = rack_of(&mut net, Weapon::Bow);
    let (at, _) = rack(&mut net, i);
    place(&mut net, seeker, at);
    net.tick();
    let full = Some(Arms::full(Weapon::Bow));
    assert_eq!(hider_mut(&mut net, seeker).arms, full);
    let seen = quiver(&net.take(u64::from(seeker.0)));
    assert_eq!(
        seen,
        (all & !(1 << i), full),
        "the rack is bare, the hand full"
    );
    assert_eq!(quiver(&net.take(u64::from(a.0))), (all & !(1 << i), None));

    let racks: Vec<Vec2> = (0..MAX_RACKS).map(|j| rack(&mut net, j).0).collect();
    let far = far_from(&mut net, &racks);
    let mut away = racks.clone();
    away.push(far);
    let farther = far_from(&mut net, &away);
    place(&mut net, seeker, far);
    place(&mut net, a, farther);
    net.ticks(secs(RACK_REFILL_SECS) * 4);
    assert_eq!(round(&mut net).racks, all, "restocked");
}

#[test]
fn a_rack_upgrades_a_weaker_weapon_and_leaves_an_equal_or_stronger_one() {
    let (mut net, seeker, [a, b]) = three(Mode::Classic);
    let dagger = rack_of(&mut net, Weapon::Daggers);
    let pistol = rack_of(&mut net, Weapon::Pistol);
    let rifle = rack_of(&mut net, Weapon::Rifle);
    let racks: Vec<Vec2> = (0..MAX_RACKS).map(|j| rack(&mut net, j).0).collect();
    let far = far_from(&mut net, &racks);
    place(&mut net, seeker, far);
    let elsewhere = far_from(&mut net, &[far, racks[0]]);
    place(&mut net, b, elsewhere);
    let stocked = |net: &mut Net, i: usize| round(net).racks & (1 << i) != 0;
    let spent_pistol = Some(Arms {
        weapon: Weapon::Pistol,
        ammo: 1,
    });

    hider_mut(&mut net, a).arms = spent_pistol;
    place(&mut net, a, racks[dagger]);
    net.tick();
    assert_eq!(
        hider_mut(&mut net, a).arms,
        spent_pistol,
        "daggers rank lower"
    );
    assert!(stocked(&mut net, dagger), "and stay on their rack");

    place(&mut net, a, racks[pistol]);
    net.tick();
    assert_eq!(
        hider_mut(&mut net, a).arms,
        spent_pistol,
        "an equal is no upgrade"
    );
    assert!(stocked(&mut net, pistol));

    place(&mut net, a, racks[rifle]);
    net.tick();
    assert_eq!(
        hider_mut(&mut net, a).arms,
        Some(Arms::full(Weapon::Rifle)),
        "a rifle replaces the pistol, fully loaded"
    );
    assert!(!stocked(&mut net, rifle));

    hider_mut(&mut net, a).arms = None;
    place(&mut net, a, racks[dagger]);
    net.tick();
    assert_eq!(
        hider_mut(&mut net, a).arms,
        Some(Arms::full(Weapon::Daggers)),
        "empty hands take anything"
    );
}

#[test]
fn a_machine_gun_fires_every_other_tick_while_held_until_it_runs_dry() {
    let (mut net, seeker, [a, b], _) = archery(Mode::Classic);
    let far = round(&mut net).avatars[&b].state.body.pos;
    place(&mut net, a, far);
    hider_mut(&mut net, seeker).arms = Some(Arms {
        weapon: Weapon::MachineGun,
        ammo: 5,
    });
    let mut fired = Vec::new();
    for t in 1..=16 {
        aim(&mut net, seeker, t, 0.0, true);
        fired.push(shots(&net.take(1)).0.len());
    }
    assert_eq!(
        fired,
        [1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0],
        "a round every 2 ticks, five in all"
    );
    assert_eq!(hider_mut(&mut net, seeker).arms, None, "empty hands");
    assert!(
        flights(&net.take(u64::from(seeker.0)))
            .iter()
            .all(|f| f.weapon == Weapon::MachineGun)
    );

    hider_mut(&mut net, seeker).arms = Some(Arms::full(Weapon::MachineGun));
    aim(&mut net, seeker, 17, 0.0, false);
    net.take(1);
    for t in 18..=21 {
        aim(&mut net, seeker, t, 0.0, true);
    }
    aim(&mut net, seeker, 22, 0.0, false);
    aim(&mut net, seeker, 23, 0.0, false);
    assert_eq!(shots(&net.take(1)).0.len(), 2, "letting go stops it");
    assert_eq!(arrows(&mut net, seeker), Weapon::MachineGun.spec().ammo - 2);
}

#[test]
fn a_rifle_shot_strikes_a_hider_off_the_line_that_daggers_miss() {
    let off = |weapon: Weapon| {
        let (mut net, seeker, [a, _], spot) = archery(Mode::Classic);
        place(&mut net, a, spot + Vec2::new(1.2, ARROW_RANGE));
        hider_mut(&mut net, seeker).arms = Some(Arms::full(weapon));
        aim(&mut net, seeker, 1, 0.0, true);
        net.ticks(flight_ticks());
        status(&net, a)
    };
    assert_eq!(off(Weapon::Rifle), Status::Caught);
    assert_eq!(off(Weapon::Daggers), Status::Active);
}

#[test]
fn an_arrow_flies_out_and_catches_a_hider_beyond_hand_reach_on_arrival() {
    let (mut net, seeker, [a, _], _) = archery(Mode::Classic);
    aim(&mut net, seeker, 1, 0.0, true);
    assert_eq!(status(&net, a), Status::Active, "not on the shot's tick");
    assert_eq!(arrows(&mut net, seeker), bow() - 1);
    let msgs = net.take(u64::from(a.0));
    assert_eq!(shots(&msgs), (vec![seeker], vec![]));
    let loosed = flights(&msgs);
    assert_eq!(loosed.len(), 1);
    assert_eq!((loosed[0].by, loosed[0].landed), (seeker, false));
    let mut flown = 1;
    while status(&net, a) == Status::Active && flown < flight_ticks() {
        net.tick();
        flown += 1;
    }
    assert_eq!(status(&net, a), Status::Caught);
    // Its near edge, 7.5 m off, at 1.5 m a tick.
    assert_eq!(flown, 5, "a quarter second on the wing");
    let msgs = net.take(u64::from(a.0));
    assert_eq!(shots(&msgs), (vec![], vec![(a, seeker)]));
    let landed = flights(&msgs);
    assert!(landed[0].landed, "where it struck");
    net.tick();
    assert!(flights(&net.take(1)).is_empty(), "then gone");
    assert_eq!(
        quiver(&net.take(u64::from(seeker.0))).1.map(|a| a.ammo),
        Some(bow() - 1)
    );
}

#[test]
fn a_hider_who_steps_aside_before_the_arrow_arrives_is_missed() {
    let (mut net, seeker, [a, _], spot) = archery(Mode::Classic);
    aim(&mut net, seeker, 1, 0.0, true);
    net.ticks(2);
    place(
        &mut net,
        a,
        spot + Vec2::new(Weapon::Bow.spec().radius_at(ARROW_RANGE) + 0.6, ARROW_RANGE),
    );
    net.ticks(flight_ticks());
    assert_eq!(status(&net, a), Status::Active);
    assert!(flights(&net.take(1)).is_empty());
}

#[test]
fn the_first_target_along_the_way_is_struck_and_others_are_passed_through() {
    let (mut net, seeker, [a, b], spot) = archery(Mode::Classic);
    place(&mut net, b, spot + Vec2::new(0.0, ARROW_RANGE / 2.0));
    aim(&mut net, seeker, 1, 0.0, true);
    net.ticks(flight_ticks());
    assert_eq!(status(&net, b), Status::Caught, "the nearer");
    assert_eq!(status(&net, a), Status::Active, "the arrow stopped");

    // A hider's arrow flies through a downed teammate to the seeker.
    let (mut net, seeker, [a, b]) = three(Mode::Classic);
    let spot = posted(&mut net, a, seeker, b);
    place(&mut net, b, spot + Vec2::new(0.0, ARROW_RANGE / 2.0));
    hider_mut(&mut net, b).state.status = Status::Down {
        until: Tick(u32::MAX),
    };
    aim(&mut net, a, 1, 0.0, true);
    net.ticks(flight_ticks());
    assert!(matches!(status(&net, seeker), Status::Down { .. }));
    assert_eq!(downs(&net.take(1)), [(seeker, a)], "not b again");
}

#[test]
fn an_arrow_is_gone_once_its_range_is_spent() {
    let (mut net, seeker, [a, b], _) = archery(Mode::Classic);
    let far = round(&mut net).avatars[&b].state.body.pos;
    place(&mut net, a, far);
    aim(&mut net, seeker, 1, 0.0, true);
    let from = flights(&net.take(1))[0].from;
    let mut last = None;
    for _ in 0..flight_ticks() {
        net.tick();
        if let Some(f) = flights(&net.take(1)).first() {
            last = Some(*f);
        }
    }
    let last = last.expect("it flew");
    assert!(last.landed);
    let flown = Vec2::new(last.at.x - from.x, last.at.z - from.z).length();
    assert!(
        (flown - bow_range()).abs() < 1e-3,
        "the whole range: {flown}"
    );
    net.tick();
    assert!(flights(&net.take(1)).is_empty());
}

#[test]
fn arrows_fly_the_same_for_the_same_seed() {
    let run = || {
        let (mut net, seeker, [a, _], spot) = archery(Mode::Classic);
        place(&mut net, a, spot + Vec2::new(0.3, ARROW_RANGE));
        let mut seen = Vec::new();
        for t in 1..=flight_ticks() {
            aim(&mut net, seeker, t, 0.0, t % 2 == 1);
            seen.push((flights(&net.take(1)), status(&net, a)));
        }
        seen
    };
    let first = run();
    assert!(first.iter().any(|(f, _)| f.len() > 1), "arrows overlap");
    assert_eq!(first, run());
}

#[test]
fn everyone_sees_who_holds_a_bow_until_its_last_arrow_is_spent() {
    let (mut net, seeker, [a, b]) = three(Mode::Classic);
    let armed = |net: &mut Net, id: PlayerId| {
        let (_, _, avatars) = last_snapshot(&net.take(u64::from(b.0)));
        avatars.iter().find(|s| s.id == id).expect("seen").armed
    };
    net.tick();
    assert_eq!(armed(&mut net, seeker), None, "empty-handed");
    let i = rack_of(&mut net, Weapon::Bow);
    let (at, _) = rack(&mut net, i);
    place(&mut net, seeker, at);
    net.tick();
    assert_eq!(armed(&mut net, seeker), Some(Weapon::Bow), "took the bow");
    let racks: Vec<Vec2> = (0..MAX_RACKS).map(|j| rack(&mut net, j).0).collect();
    let far = far_from(&mut net, &racks);
    place(&mut net, seeker, far);
    for t in 1..=u32::from(bow()) {
        aim(&mut net, seeker, 2 * t - 1, 0.0, true);
        aim(&mut net, seeker, 2 * t, 0.0, false);
        let left = arrows(&mut net, seeker);
        let want = (left > 0).then_some(Weapon::Bow);
        assert_eq!(armed(&mut net, seeker), want, "{left} left");
    }
    net.tick();
    assert_eq!(armed(&mut net, a), None, "a never had one");
}

#[test]
fn without_a_bow_shoot_does_nothing() {
    let (mut net, seeker, [a, _], _) = archery(Mode::Classic);
    hider_mut(&mut net, seeker).arms = None;
    aim(&mut net, seeker, 1, 0.0, true);
    assert_eq!(status(&net, a), Status::Active);
    assert_eq!(shots(&net.take(1)), (vec![], vec![]));
}

#[test]
fn an_arrow_off_the_aim_line_misses_and_is_spent() {
    let (mut net, seeker, [a, _], spot) = archery(Mode::Classic);
    place(
        &mut net,
        a,
        spot + crate::geom::facing(OFF_LINE) * ARROW_RANGE,
    );
    aim(&mut net, seeker, 1, 0.0, true);
    net.ticks(flight_ticks());
    assert_eq!(status(&net, a), Status::Active);
    assert_eq!(arrows(&mut net, seeker), bow() - 1);
    assert_eq!(shots(&net.take(1)), (vec![seeker], vec![]));

    aim(&mut net, seeker, 2, OFF_LINE, false);
    aim(&mut net, seeker, 3, OFF_LINE, true);
    net.ticks(flight_ticks());
    assert_eq!(status(&net, a), Status::Caught, "turned onto it, it hits");
}

#[test]
fn an_arrow_does_not_pass_through_a_wall() {
    let (mut net, seeker, [a, _], spot) = archery(Mode::Classic);
    let wall = crate::geom::Aabb2::centered(
        spot + Vec2::new(0.0, ARROW_RANGE / 2.0),
        Vec2::new(1.0, 0.2),
    );
    let solid = crate::world::Solid::ground(crate::geom::Footprint::Aabb(wall), 3.0);
    round(&mut net).world.solids.push(solid);
    aim(&mut net, seeker, 1, 0.0, true);
    let mut landed = None;
    for _ in 0..flight_ticks() {
        net.tick();
        landed = landed.or(flights(&net.take(1)).into_iter().find(|f| f.landed));
    }
    assert_eq!(status(&net, a), Status::Active);
    let at = landed.expect("it landed").at;
    assert!(
        (at.z - (wall.min.y)).abs() < 1e-3,
        "in the wall's face: {at:?}"
    );
}

#[test]
fn holding_shoot_looses_one_arrow_however_long_it_is_held() {
    let (mut net, seeker, [a, b], _) = archery(Mode::Classic);
    let far = round(&mut net).avatars[&b].state.body.pos;
    place(&mut net, a, far);
    for t in 1..=10 {
        aim(&mut net, seeker, t, 0.0, true);
    }
    net.ticks(10);
    assert_eq!(
        arrows(&mut net, seeker),
        bow() - 1,
        "the room repeats it too"
    );
    aim(&mut net, seeker, 11, 0.0, false);
    aim(&mut net, seeker, 12, 0.0, true);
    assert_eq!(arrows(&mut net, seeker), bow() - 2, "a fresh press");
    assert_eq!(shots(&net.take(1)).0.len(), 2);
}

#[test]
fn an_arrow_freezes_in_freeze_and_turns_in_zombie() {
    let (mut net, seeker, [a, _], _) = archery(Mode::Freeze);
    aim(&mut net, seeker, 1, 0.0, true);
    net.ticks(flight_ticks());
    assert_eq!(status(&net, a), Status::Frozen);

    let (mut net, seeker, [a, _], _) = archery(Mode::Zombie);
    aim(&mut net, seeker, 1, 0.0, true);
    net.ticks(flight_ticks());
    assert_eq!(role(&net, a), Role::Seeker);
    assert!(matches!(status(&net, a), Status::Turning { .. }));
    assert_eq!(arrows(&mut net, a), 0, "a new zombie has no bow");
    assert_eq!(shots(&net.take(1)).1, [(a, seeker)]);
}

#[test]
fn a_player_struck_earlier_in_the_tick_looses_no_arrow() {
    let (mut net, seeker, [a, b]) = three(Mode::Classic);
    assert!(a < b, "a shoots first in id order");
    let spot = posted(&mut net, a, b, seeker);
    // Close enough that a's arrow arrives on the tick it is loosed.
    place(&mut net, b, spot + Vec2::new(0.0, 1.0));
    hider_mut(&mut net, b).arms = Some(Arms::full(Weapon::Bow));
    let input = |yaw: f32| Input {
        tick: Tick(1),
        yaw,
        shoot: true,
        ..Input::default()
    };
    net.send(u64::from(a.0), &ClientMsg::Input(input(0.0)));
    net.send(
        u64::from(b.0),
        &ClientMsg::Input(input(std::f32::consts::PI)),
    );
    net.tick();
    assert!(matches!(status(&net, b), Status::Down { .. }));
    assert_eq!(
        status(&net, a),
        Status::Active,
        "b was down before its turn"
    );
    assert_eq!(arrows(&mut net, b), bow(), "and kept its arrow");
}

/// A room of one idle human and `bots` bots playing `mode` to the end.
fn combat_round(mode: Mode, scene: SceneKind, seed: u64, bots: u8) -> (Net, Vec<ServerMsg>) {
    let mut net = Net::new(seed);
    net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            scene: Some(scene),
            seed: Some(seed),
            hide_secs: 15,
            seek_secs: 150,
            mode,
            ..config(1, bots)
        },
    );
    net.send(1, &ClientMsg::Start);
    let mut seen = Vec::new();
    for _ in 0..20 * 170 {
        if matches!(net.room.phase(), Phase::Results { .. }) {
            break;
        }
        net.tick();
        seen.extend(net.take(1));
    }
    assert!(
        matches!(net.room.phase(), Phase::Results { .. }),
        "{mode:?} on {scene:?} ends"
    );
    (net, seen)
}

fn hits(msgs: &[ServerMsg]) -> Vec<(PlayerId, PlayerId)> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Caught { hider, by } => Some((*hider, *by)),
            ServerMsg::Downed { player, by } => Some((*player, *by)),
            _ => None,
        })
        .collect()
}

#[test]
fn combat_bots_arm_themselves_and_fight_to_a_result_in_every_combat_mode() {
    for (mode, scene) in [
        (Mode::Arena, SceneKind::City),
        (Mode::Royale, SceneKind::Forest),
        (Mode::Warfront, SceneKind::Park),
        (Mode::Arena, SceneKind::Arena),
        (Mode::Royale, SceneKind::Royale),
        (Mode::Warfront, SceneKind::Warfront),
    ] {
        let (mut net, seen) = combat_round(mode, scene, 3, 7);
        let struck = hits(&seen);
        assert!(
            seen.iter().any(|m| matches!(m, ServerMsg::Shot { .. })),
            "{mode:?} on {scene:?}: bots fire"
        );
        assert!(
            !struck.is_empty(),
            "{mode:?} on {scene:?}: bots hit someone"
        );
        let roles: BTreeMap<PlayerId, Role> = round(&mut net)
            .avatars
            .values()
            .map(|a| (a.state.id, a.state.role))
            .collect();
        let end = seen
            .iter()
            .find_map(|m| match m {
                ServerMsg::RoundEnd { winner, champion } => Some((*winner, *champion)),
                _ => None,
            })
            .expect("a round end");
        match mode {
            Mode::Warfront => {
                assert!(
                    struck.iter().all(|(a, b)| roles[a] != roles[b]),
                    "no side strikes its own"
                );
                assert_eq!(end.1, None, "a side wins, not a player");
            }
            Mode::Arena => assert!(end.1.is_some(), "the top tagger wins the arena"),
            _ => {}
        }
    }
}

#[test]
fn a_combat_mode_with_no_scene_chosen_plays_its_own_and_a_chosen_scene_wins() {
    let kind = |scene: Option<SceneKind>, mode: Mode, seed: u64| {
        let mut net = Net::new(seed);
        net.join(1, None);
        net.configure(
            1,
            LobbyConfig {
                scene,
                mode,
                seed: Some(seed),
                ..config(1, 3)
            },
        );
        net.send(1, &ClientMsg::Start);
        net.tick();
        round(&mut net).world.kind
    };
    for seed in 0..4 {
        for (mode, home) in [
            (Mode::Arena, SceneKind::Arena),
            (Mode::Royale, SceneKind::Royale),
            (Mode::Warfront, SceneKind::Warfront),
        ] {
            assert_eq!(kind(None, mode, seed), home, "{mode:?} seed {seed}");
            let chosen = Some(SceneKind::Kitchen);
            assert_eq!(kind(chosen, mode, seed), SceneKind::Kitchen, "{mode:?}");
        }
    }
    let drawn: BTreeSet<String> = (0..12)
        .map(|seed| format!("{:?}", kind(None, Mode::Classic, seed)))
        .collect();
    assert!(drawn.len() > 3, "a classic round still draws at random");

    let mut net = Net::new(1);
    net.join(1, None);
    let crowd = |mode| LobbyConfig {
        scene: None,
        mode,
        ..config(1, rules::MAX_BIG_BOTS)
    };
    net.send(1, &ClientMsg::Configure(crowd(Mode::Classic)));
    assert!(
        !refusals(&net.take(1)).is_empty(),
        "a random scene seats fewer"
    );
    net.send(1, &ClientMsg::Configure(crowd(Mode::Royale)));
    assert_eq!(refusals(&net.take(1)), [], "the island seats a crowd");
}

#[test]
fn on_the_battlefield_each_side_of_a_war_starts_in_its_own_camp() {
    for seed in 0..6 {
        let mut net = Net::new(seed);
        net.join(1, None);
        net.configure(
            1,
            LobbyConfig {
                scene: Some(SceneKind::Warfront),
                mode: Mode::Warfront,
                seed: Some(seed),
                ..config(1, rules::MAX_BOTS)
            },
        );
        net.send(1, &ClientMsg::Start);
        net.tick();
        let avatars = net.room.avatars();
        assert_eq!(avatars.len(), 1 + rules::MAX_BOTS as usize);
        // The camps are the field's last 18 u at either end of its 120.
        for a in &avatars {
            let x = a.body.pos.x;
            match a.role {
                Role::Seeker => assert!(x < -42.0, "seed {seed}: seeker at {x} in the west camp"),
                Role::Hider => assert!(x > 42.0, "seed {seed}: hider at {x} in the east camp"),
            }
        }
    }
}

#[test]
fn a_war_splits_the_room_into_two_sides_at_opposite_ends() {
    let mut net = Net::new(5);
    net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            mode: Mode::Warfront,
            ..config(1, 7)
        },
    );
    net.send(1, &ClientMsg::Start);
    net.tick();
    let avatars = net.room.avatars();
    let side = |role: Role| -> Vec<f32> {
        avatars
            .iter()
            .filter(|a| a.role == role)
            .map(|a| a.body.pos.x)
            .collect()
    };
    let (seekers, hiders) = (side(Role::Seeker), side(Role::Hider));
    assert_eq!((seekers.len(), hiders.len()), (4, 4));
    let far_seeker = seekers.iter().copied().fold(f32::MIN, f32::max);
    let near_hider = hiders.iter().copied().fold(f32::MAX, f32::min);
    assert!(far_seeker < near_hider, "seekers start west of every hider");
    let seeker = avatars
        .iter()
        .find(|a| a.role == Role::Seeker)
        .expect("a seeker");
    let phase = net.room.phase();
    assert!(matches!(phase, Phase::Hiding { .. }));
    assert!(
        mobility(
            Mode::Warfront,
            phase,
            seeker.role,
            seeker.status,
            Costume::Person,
            None,
            Tuning::default()
        )
        .is_some(),
        "both sides scatter while hiding"
    );
}

#[test]
fn a_royale_zone_closes_off_centre_and_takes_anyone_left_outside() {
    let mut net = Net::new(8);
    let a = net.join(1, None);
    net.join(2, None);
    net.configure(
        1,
        LobbyConfig {
            mode: Mode::Royale,
            hide_secs: 1,
            seek_secs: 600,
            ..config(2, 0)
        },
    );
    net.send(1, &ClientMsg::Start);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    let closing = round(&mut net).closing;
    let middle = round(&mut net).world.bounds.center();
    assert!(closing.to.center.distance(middle) > 0.5, "off the middle");
    assert!(closing.to.half.x < closing.from.half.x * 0.3);
    late_in_the_seek(&mut net, 60);
    let to = closing.to;
    let outside = cell_where(&mut net, |p| !to.covers(p, 1.0));
    put(&mut net, a, outside);
    net.take(1);
    net.ticks(secs(DANGER_SECS) + 1);
    assert_eq!(
        status(&net, a),
        Status::Died(Cause::Zone),
        "no one is spared"
    );
}

#[test]
fn an_arena_knockout_comes_back_fresh_and_empty_handed_away_from_rivals() {
    let mut net = Net::new(9);
    let a = net.join(1, None);
    let b = net.join(2, None);
    net.configure(
        1,
        LobbyConfig {
            mode: Mode::Arena,
            hide_secs: 1,
            seek_secs: 600,
            ..config(2, 0)
        },
    );
    net.send(1, &ClientMsg::Start);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    let now = net.room.now();
    let rival = round(&mut net).avatars[&b].state.body.pos;
    {
        let me = hider_mut(&mut net, a);
        me.arms = Some(Arms::full(Weapon::Pistol));
        me.vitals.water = 0.2;
        me.capture(Mode::Arena, now);
    }
    assert!(matches!(status(&net, a), Status::Down { .. }));
    net.ticks(secs(RESPAWN_SECS) + 1);
    let r = round(&mut net);
    let me = &r.avatars[&a];
    assert_eq!(me.state.status, Status::Active);
    assert!(me.arms.is_none() && me.vitals.water > 0.9);
    assert!(r.world.spawns.contains(&me.state.body.pos));
    assert!(
        me.state.body.pos.distance(rival) > 8.0,
        "away from its rival"
    );
    assert!(
        matches!(net.room.phase(), Phase::Seeking { .. }),
        "the arena plays on"
    );
}

#[test]
fn in_the_forest_animals_take_no_weapon_and_hunters_only_rifles_and_bows() {
    let mut net = Net::new(5);
    net.join(1, None);
    net.join(2, None);
    net.join(3, None);
    net.configure(
        1,
        LobbyConfig {
            scene: Some(SceneKind::Forest),
            hide_secs: 1,
            seek_secs: 600,
            ..config(3, 0)
        },
    );
    net.send(1, &ClientMsg::Start);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    let seeker = net.seeker();
    let hider = round(&mut net)
        .avatars
        .keys()
        .copied()
        .find(|&id| id != seeker)
        .expect("a hider");
    assert!(matches!(
        costume(SceneKind::Forest, Mode::Classic, Role::Hider, hider),
        Costume::Beast(_)
    ));
    for weapon in [Weapon::Pistol, Weapon::Rifle] {
        let i = rack_of(&mut net, weapon);
        let (at, _) = rack(&mut net, i);
        place(&mut net, hider, at);
        place(&mut net, seeker, at);
        net.tick();
        assert_eq!(
            hider_mut(&mut net, hider).arms,
            None,
            "an animal has no hands"
        );
        let held = hider_mut(&mut net, seeker).arms.map(|a| a.weapon);
        let want = (weapon == Weapon::Rifle).then_some(Weapon::Rifle);
        assert_eq!(held, want, "a hunter and a {weapon:?}");
    }
}

#[test]
fn costumes_follow_the_scene_mode_and_side() {
    let id = PlayerId(6);
    let dress = |kind, mode, role| costume(kind, mode, role, id);
    assert_eq!(
        dress(SceneKind::Park, Mode::Classic, Role::Seeker),
        Costume::Person
    );
    assert_eq!(
        dress(SceneKind::Forest, Mode::Freeze, Role::Seeker),
        Costume::Hunter
    );
    assert_eq!(
        dress(SceneKind::Forest, Mode::Arena, Role::Hider),
        Costume::Person
    );
    let beasts: Vec<Costume> = (0..8)
        .map(|i| costume(SceneKind::Forest, Mode::Zombie, Role::Hider, PlayerId(i)))
        .collect();
    for b in Beast::ALL {
        assert!(beasts.contains(&Costume::Beast(b)), "{b:?} turns up");
    }
    assert!(wields(Costume::Warrior, Weapon::Daggers) && !wields(Costume::Warrior, Weapon::Rifle));
    assert!(!wields(Costume::Crocodile, Weapon::Daggers));
}

/// A room of one idle human and 32 bots on the river, started.
fn big_river(seed: u64) -> Net {
    let mut net = Net::new(seed);
    net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            scene: Some(SceneKind::River),
            seed: Some(seed),
            hide_secs: 10,
            seek_secs: 120,
            ..config(1, rules::MAX_BIG_BOTS)
        },
    );
    net.send(1, &ClientMsg::Start);
    net
}

#[test]
fn thirty_two_bots_play_a_river_round_against_several_crocodiles_and_warriors() {
    let mut refused = Net::new(1);
    refused.join(1, None);
    let small = LobbyConfig {
        scene: Some(SceneKind::Warfront),
        ..config(1, rules::MAX_BIG_BOTS)
    };
    refused.send(1, &ClientMsg::Configure(small));
    assert!(
        !refusals(&refused.take(1)).is_empty(),
        "a small world seats fewer"
    );

    let mut net = big_river(2);
    net.tick();
    let avatars = net.room.avatars();
    assert_eq!(avatars.len(), 33);
    let seekers: Vec<&AvatarState> = avatars.iter().filter(|a| a.role == Role::Seeker).collect();
    assert_eq!(seekers.len(), 33 / rules::PLAYERS_PER_SEEKER);
    let dress: Vec<Costume> = seekers
        .iter()
        .map(|a| costume(SceneKind::River, Mode::Classic, a.role, a.id))
        .collect();
    assert!(dress.contains(&Costume::Crocodile) && dress.contains(&Costume::Warrior));
    net.tick_until(20 * 140, |p| matches!(p, Phase::Results { .. }));
}

#[test]
fn a_walker_keeps_out_of_the_river_and_drinks_from_its_bank_while_a_crocodile_swims_fast() {
    let mut net = big_river(4);
    net.tick_until(20 * 12, |p| matches!(p, Phase::Seeking { .. }));
    let water = round(&mut net).world.water.clone();
    let Some(&Footprint::Circle { center, .. }) = water.get(water.len() / 2) else {
        panic!("a river");
    };
    let world = round(&mut net).world.clone();
    let ahead = Input {
        mv: Vec2::new(1.0, 0.0),
        ..Input::default()
    };
    let moved = |stride: Stride, at: Vec2| {
        let body = Body {
            pos: at,
            ..Body::default()
        };
        physics::step(body, &ahead, stride, &world).pos.distance(at)
    };
    let dress = |c| {
        mobility(
            Mode::Classic,
            Phase::Seeking { until: Tick(9_999) },
            Role::Seeker,
            Status::Active,
            c,
            None,
            Tuning::default(),
        )
        .expect("free")
    };
    let walker = dress(Costume::Warrior);
    let croc = dress(Costume::Crocodile);
    let dry = (-30..30)
        .map(|x| Vec2::new(x as f32, 30.0))
        .find(|&p| {
            !world.in_water(p, 0.0) && world.solids.iter().all(|s| s.shape.distance(p) > 2.0)
        })
        .expect("dry open ground");
    assert!(
        moved(croc, center) > moved(walker, dry),
        "a crocodile outswims a runner"
    );
    assert!(moved(croc, dry) < moved(walker, dry), "and lumbers on land");

    let bank = (0..400)
        .map(|k| center + Vec2::new(0.0, k as f32 * 0.1))
        .find(|&p| water.iter().all(|w| w.distance(p) > 0.5))
        .expect("a bank");
    let river_only = |net: &mut Net| {
        round(net).world.springs.clear();
        round(net).world.solids.clear();
    };
    river_only(&mut net);
    let mut body = Body {
        pos: bank,
        ..Body::default()
    };
    let world = round(&mut net).world.clone();
    let to_water = Input {
        yaw: crate::geom::yaw_toward(center - bank),
        jump: true,
        ..ahead
    };
    for _ in 0..200 {
        body = physics::step(body, &to_water, walker, &world);
        assert!(water.iter().all(|w| w.distance(body.pos) > 0.0), "{body:?}");
    }
    let (me, conn) = (PlayerId(1), 1);
    put(&mut net, me, bank);
    hider_mut(&mut net, me).vitals.water = 0.5;
    net.ticks(secs(2));
    let v = hider_mut(&mut net, me);
    assert!(v.vitals.water > 0.95, "drinks from the bank");
    // Passing by without a stop is no drink.
    put(&mut net, me, bank);
    hider_mut(&mut net, me).vitals.water = 0.5;
    let now = net.room.now().0;
    for t in 1..=6 {
        let input = Input {
            tick: Tick(now + t),
            yaw: if t % 2 == 0 {
                0.0
            } else {
                std::f32::consts::PI
            },
            ..ahead
        };
        net.send(conn, &ClientMsg::Input(input));
        // Whatever the bots about it have done.
        hider_mut(&mut net, me).state.status = Status::Active;
        net.tick();
        assert_eq!(hider_mut(&mut net, me).state.busy, None, "on the move");
    }
    let v = hider_mut(&mut net, me);
    assert!(v.vitals.water < 0.55, "{:?} {:?}", v.state, v.vitals);
}

#[test]
fn a_player_who_walks_up_to_a_park_pond_is_stopped_at_its_edge_and_drinks() {
    let (mut net, me, conn) = survival_conn(5);
    let world = round(&mut net).world.clone();
    let clear = |p: Vec2| world.solids.iter().all(|s| s.shape.distance(p) > 0.6);
    let (center, start) = world
        .water
        .iter()
        .find_map(|w| {
            let Footprint::Circle { center, radius } = *w else {
                return None;
            };
            let out = Vec2::new(1.0, 0.0);
            let line = (0..=20).all(|i| clear(center + out * (radius + i as f32 * 0.1)));
            line.then_some((center, center + out * (radius + 2.0)))
        })
        .expect("a pond open to the east");
    put(&mut net, me, start);
    hider_mut(&mut net, me).vitals.water = 0.3;
    let mut input = Input {
        mv: Vec2::new(1.0, 0.0),
        yaw: crate::geom::yaw_toward(center - start),
        ..Input::default()
    };
    let now = net.room.now().0;
    for t in 1..=20 {
        input.tick = Tick(now + t);
        input.mv.x = if t <= 15 { 1.0 } else { 0.0 };
        net.send(conn, &ClientMsg::Input(input));
        net.tick();
        let body = hider_mut(&mut net, me).state.body;
        assert!(!world.in_water(body.pos, body.y), "{body:?}");
    }
    let v = hider_mut(&mut net, me);
    assert!(v.state.body.pos.distance(start) > 1.0, "walked up to it");
    assert_eq!(v.state.busy, Some(Busy::Drinking));
    net.ticks(secs(3));
    assert!(hider_mut(&mut net, me).vitals.water > 0.9, "and filled up");
}

#[test]
fn a_crocodile_in_the_water_is_hidden_from_rivals_until_they_come_close() {
    let mut world = World::open(SceneKind::River);
    world.water.push(Footprint::Circle {
        center: Vec2::ZERO,
        radius: 5.0,
    });
    let state = |id: u32, role, pos| AvatarState {
        id: PlayerId(id),
        role,
        body: Body {
            pos,
            ..Body::default()
        },
        status: Status::Active,
        armed: None,
        district: None,
        busy: None,
    };
    // Even ids are crocodiles.
    let croc = state(2, Role::Seeker, Vec2::ZERO);
    let warrior = state(3, Role::Seeker, Vec2::ZERO);
    let far = state(5, Role::Hider, Vec2::new(10.0, 0.0));
    let near = state(7, Role::Hider, Vec2::new(3.0, 0.0));
    let seen = |viewer: &AvatarState, other: &AvatarState| {
        !rules::unseen(&world, Mode::Classic, viewer, other, false)
    };
    assert!(!seen(&far, &croc), "lurking");
    assert!(seen(&near, &croc), "too close to hide");
    assert!(seen(&far, &warrior), "a warrior cannot lurk");
    assert!(seen(&warrior, &croc), "nor hide from its own side");
    let ashore = state(2, Role::Seeker, Vec2::new(8.0, 0.0));
    assert!(seen(&far, &ashore), "out of the water it shows");
}

/// A classic round on `scene` of five bots, seekers playing at `seeker`
/// and hiders at `hider`. The host's seat goes to a bot too. How many
/// hiders were caught, and how many there were.
fn bot_round(seed: u64, scene: SceneKind, seeker: Difficulty, hider: Difficulty) -> (usize, usize) {
    let r = timed_bot_round(seed, scene, (seeker, hider), 4, 60);
    (r.caught, r.hiders)
}

/// How a bot round went: hiders caught, hiders in all, and the seconds the
/// seek lasted.
struct BotRound {
    caught: usize,
    hiders: usize,
    seek_secs: f32,
}

/// A classic round on `scene` of `bots` bots plus the host's seat, also a
/// bot, seeking for at most `seek_secs` after 15 s to hide.
fn timed_bot_round(
    seed: u64,
    scene: SceneKind,
    (seeker, hider): (Difficulty, Difficulty),
    bots: u8,
    seek_secs: u16,
) -> BotRound {
    let mut net = Net::new(99);
    net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            scene: Some(scene),
            seed: Some(seed),
            hide_secs: 15,
            seek_secs,
            ..config(1, bots)
        },
    );
    net.send(1, &ClientMsg::Start);
    let mut hiders = 0;
    for a in round(&mut net).avatars.values_mut() {
        let role = a.state.role;
        hiders += usize::from(role == Role::Hider);
        let level = if role == Role::Seeker { seeker } else { hider };
        a.driver = Driver::Bot(Box::new(Brain::new(role, Mode::Classic, level)));
    }
    net.tick_until(20 * 20, |p| matches!(p, Phase::Seeking { .. }));
    let mut ticks = 0u32;
    while !matches!(net.room.phase(), Phase::Results { .. }) {
        assert!(ticks <= 20 * u32::from(seek_secs) + 20, "the seek ends");
        net.tick();
        ticks += 1;
    }
    let caught = net
        .take(1)
        .iter()
        .filter(|m| matches!(m, ServerMsg::Caught { .. }))
        .count();
    BotRound {
        caught,
        hiders,
        seek_secs: ticks as f32 / 20.0,
    }
}

/// Prints, for each scene, the share of hiders Medium bot seekers catch
/// from Medium bot hiders and how long the seek lasts, over ten seeds: a
/// five-bot round of 60 s, the lobby's default of 180 s, and as full a
/// room as the scene seats.
/// Run with `cargo test --release -p game scene_benchmark -- --ignored --nocapture`.
#[test]
#[ignore = "slow: a table for tuning the scenes"]
fn scene_benchmark() {
    let level = (Difficulty::Medium, Difficulty::Medium);
    let setups: [(u8, u16); 3] = [(4, 60), (4, 180), (15, 180)];
    print!("{:<10}", "scene");
    for (bots, secs) in setups {
        print!("{:>22}", format!("<={} players {secs}s", bots + 1));
    }
    println!();
    for scene in SceneKind::ALL {
        print!("{:<10}", format!("{scene:?}"));
        for (bots, secs) in setups {
            let runs: Vec<BotRound> = (0..10)
                .map(|seed| {
                    timed_bot_round(seed, scene, level, bots.min(max_bots(Some(scene))), secs)
                })
                .collect();
            let caught: usize = runs.iter().map(|r| r.caught).sum();
            let hiders: usize = runs.iter().map(|r| r.hiders).sum();
            let mean = runs.iter().map(|r| r.seek_secs).sum::<f32>() / runs.len() as f32;
            let share = caught as f32 / hiders.max(1) as f32;
            print!("{:>22}", format!("{share:.2} caught {mean:>5.1}s"));
        }
        println!();
    }
}

/// The share of hiders caught over every scene and `seeds`.
fn catch_rate(seeds: std::ops::Range<u64>, seeker: Difficulty, hider: Difficulty) -> f32 {
    let (mut caught, mut all) = (0, 0);
    for seed in seeds {
        for scene in SceneKind::ALL {
            let (c, n) = bot_round(seed, scene, seeker, hider);
            caught += c;
            all += n;
        }
    }
    caught as f32 / all.max(1) as f32
}

/// Prints how often bot seekers catch bot hiders at each pair of levels.
/// Run with `cargo test --release -p game bot_benchmark -- --ignored --nocapture`.
#[test]
#[ignore = "slow: a table for tuning the bot levels"]
fn bot_benchmark() {
    print!("seeker \\ hider");
    for h in Difficulty::ALL {
        print!("{:>9?}", h);
    }
    println!();
    for k in Difficulty::ALL {
        print!("{:<14?}", k);
        for h in Difficulty::ALL {
            print!("{:>9.2}", catch_rate(0..10, k, h));
        }
        println!();
    }
}

#[test]
fn cleverer_bots_catch_more_and_hide_better() {
    use Difficulty::{Easy, Hard, Medium};
    let rate = |seeker, hider| catch_rate(0..2, seeker, hider);
    let (easy, medium, hard) = (rate(Easy, Medium), rate(Medium, Medium), rate(Hard, Medium));
    assert!(
        easy < medium && medium < hard,
        "seekers: {easy} {medium} {hard}"
    );
    let sly = rate(Medium, Hard);
    assert!(
        sly < medium,
        "hard hiders get caught at {sly}, medium at {medium}"
    );
}

#[test]
fn a_host_who_leaves_hands_the_room_on_at_once() {
    let mut net = Net::new(1);
    net.join(1, None);
    let b = net.join(2, None);
    let c = net.join(3, None);
    net.send(1, &ClientMsg::Leave);
    assert!(!net.open.contains(&ConnId(1)), "the room closes the leaver");
    assert_eq!(net.room.host(), Some(b), "no grace on a leave");
    let (host, roster) = last_roster(&net.take(3));
    assert_eq!(host, Some(b));
    assert_eq!(roster.iter().map(|m| m.id).collect::<Vec<_>>(), [b, c]);
    net.leave(1);
    assert_eq!(net.room.host(), Some(b), "the late socket close is a no-op");
}

#[test]
fn the_room_is_empty_once_its_last_player_leaves() {
    let mut net = Net::new(1);
    net.join(1, None);
    net.join(2, None);
    net.send(1, &ClientMsg::Leave);
    assert!(!net.room.is_empty());
    net.leave(2);
    assert!(!net.room.is_empty(), "a dropped socket keeps its grace");
    net.ticks(GRACE_TICKS);
    assert!(net.room.is_empty());
    assert_eq!(net.room.host(), None);
}

#[test]
fn the_summary_counts_players_and_names_the_host() {
    let mut net = Net::new(1);
    net.join(1, None);
    net.join(2, None);
    let s = net.room.summary();
    assert_eq!(s.players, 2);
    assert_eq!(s.host.as_deref(), Some("c1"));
    assert_eq!(s.stage, crate::rooms::Stage::Lobby);
    net.configure(1, config(2, 0));
    assert_eq!(net.room.summary().capacity, Some(net.room.config().players));
    net.send(1, &ClientMsg::Start);
    assert_eq!(net.room.summary().stage, crate::rooms::Stage::Playing);
}

#[test]
fn sitting_out_drops_your_avatar_and_ends_a_round_left_without_a_seeker() {
    let (mut net, seeker, conn) = two_humans();
    let other = 3 - conn;
    net.take(other);
    net.send(conn, &ClientMsg::SitOut);
    assert!(net.room.avatars().iter().all(|a| a.id != seeker));
    assert!(matches!(
        net.room.phase(),
        Phase::Results {
            winner: Role::Hider,
            ..
        }
    ));
    assert_eq!(round_ends(&net.take(other)), [Role::Hider]);
    let (_, roster) = last_roster(&net.take(conn));
    let me = roster
        .iter()
        .find(|m| m.id == seeker)
        .expect("still in the room");
    assert_eq!(me.seat, Seat::Spectating);
    assert_eq!(me.link, Link::Online);
}

#[test]
fn sitting_out_in_the_lobby_is_refused() {
    let mut net = Net::new(1);
    net.join(1, None);
    net.send(1, &ClientMsg::SitOut);
    assert_eq!(refusals(&net.take(1)), [Refusal::NotInRound]);
}

#[test]
fn a_round_drops_everyone_slowly_near_the_middle_and_a_hunger_games_does_not() {
    let mut net = Net::new(3);
    net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            hide_secs: 15,
            ..config(1, 7)
        },
    );
    net.send(1, &ClientMsg::Start);
    let half = round(&mut net).world.bounds.max;
    for a in net.room.avatars() {
        assert_eq!(a.body, physics::dropped(a.body.pos));
        assert!(a.body.pos.x.abs() <= half.x * 0.5 && a.body.pos.y.abs() <= half.y * 0.5);
    }
    net.ticks(secs(3));
    assert!(net.room.avatars().iter().all(|a| a.body.glide), "slowly");
    net.ticks(secs(2));
    for a in net.room.avatars() {
        assert!(!a.body.glide && a.body.y < 1.5, "down: {:?}", a.body);
    }

    let mut net = Net::new(3);
    net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            mode: Mode::Hunger,
            ..config(1, 3)
        },
    );
    net.send(1, &ClientMsg::Start);
    assert!(net.room.avatars().iter().all(|a| a.body.y == 0.0));
}

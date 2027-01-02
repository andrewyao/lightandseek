use std::collections::VecDeque;

use game::{
    Body, ConnId, Event, LobbyConfig, Phase, PlayerId, Replica, Role, Room, SceneKind, SeatKey,
    Step, To, Vec2,
};

const ME: ConnId = ConnId(1);
const TICK_MS: f64 = 50.0;

/// One client against one room over a link with `latency` ticks each way.
/// Each tick: deliver due uplink frames, tick the room, deliver due downlink
/// frames, then the client produces its input.
struct Link {
    room: Room,
    client: Option<Replica>,
    latency: u32,
    now: u32,
    up: VecDeque<(u32, Vec<u8>)>,
    down: VecDeque<(u32, Vec<u8>)>,
    events: Vec<Event>,
}

impl Link {
    fn new(seed: u64, latency: u32) -> Link {
        Link {
            room: Room::new(seed),
            client: None,
            latency,
            now: 0,
            up: VecDeque::new(),
            down: VecDeque::new(),
            events: Vec::new(),
        }
    }

    fn downlink(&mut self, step: Step) {
        for (to, frame) in step.send {
            assert!(matches!(to, To::All | To::One(ME)));
            self.down
                .push_back((self.now + self.latency, frame.as_bytes().to_vec()));
        }
    }

    fn send(&mut self, bytes: Vec<u8>) {
        self.up.push_back((self.now + self.latency, bytes));
    }

    fn connect(&mut self) {
        let step = self
            .room
            .join(
                ME,
                Replica::hello("me", None).as_bytes(),
                SeatKey::from_bytes([1; 16]),
            )
            .unwrap();
        self.downlink(step);
    }

    /// Advances one tick: uplink, room tick, downlink.
    fn tick(&mut self) {
        self.now += 1;
        while self.up.front().is_some_and(|(due, _)| *due <= self.now) {
            let (_, bytes) = self.up.pop_front().unwrap();
            let step = self.room.frame(ME, &bytes).unwrap();
            self.downlink(step);
        }
        let step = self.room.tick();
        self.downlink(step);
        let now_ms = f64::from(self.now) * TICK_MS;
        while self.down.front().is_some_and(|(due, _)| *due <= self.now) {
            let (_, bytes) = self.down.pop_front().unwrap();
            match &mut self.client {
                None => self.client = Some(Replica::new(&bytes).unwrap()),
                Some(c) => self.events.extend(c.receive(&bytes, now_ms).unwrap()),
            }
        }
    }

    fn client(&mut self) -> &mut Replica {
        self.client.as_mut().expect("welcomed")
    }

    fn me_on_server(&self, me: PlayerId) -> Body {
        let avatars = self.room.avatars();
        avatars.iter().find(|a| a.id == me).unwrap().body
    }

    fn predicted(&self) -> Body {
        let c = self.client.as_ref().unwrap();
        c.view(f64::from(self.now) * TICK_MS).me.unwrap().body
    }
}

/// A room where the one human is the seeker against one bot, already in
/// the seek phase as the client sees it, so nothing can freeze the human.
fn seeking(latency: u32) -> (Link, PlayerId) {
    seeking_at(latency, 0)
}

/// `seeking`, with the lobby's balance at `balance`.
fn seeking_at(latency: u32, balance: i8) -> (Link, PlayerId) {
    for seed in 0..50 {
        let mut link = Link::new(1, latency);
        link.connect();
        for _ in 0..=latency * 2 {
            link.tick();
        }
        let config = LobbyConfig {
            players: 2,
            scene: Some(SceneKind::Kitchen),
            seed: Some(seed),
            hide_secs: 1,
            seek_secs: 120,
            balance,
            ..LobbyConfig::default()
        };
        link.send(Replica::configure(config).as_bytes().to_vec());
        link.send(Replica::start().as_bytes().to_vec());
        // The hide, and the drop to the ground.
        for _ in 0..100 {
            link.tick();
        }
        let me = link.client().you();
        let now = f64::from(link.now) * TICK_MS;
        let view = link.client().view(now);
        assert!(
            matches!(view.phase, Phase::Seeking { .. }),
            "{:?}",
            view.phase
        );
        if view.seeker == Some(me) {
            assert!(link.events.contains(&Event::RoundStart));
            return (link, me);
        }
    }
    panic!("no seed made the human the seeker");
}

/// The input for client tick `k`: forward with a slowly sweeping yaw, so
/// the path turns and slides along furniture, jumping now and then.
fn steer(k: u32) -> (Vec2, f32, bool) {
    (Vec2::new(1.0, 0.3), k as f32 * 0.07, k % 25 < 2)
}

#[test]
fn prediction_matches_the_server_exactly_under_100_ms_latency() {
    for balance in [0, 100, -100] {
        predicts_exactly(balance);
    }
}

fn predicts_exactly(balance: i8) {
    let latency = 2;
    let (mut link, me) = seeking_at(latency, balance);
    let mut predicted_after: Vec<(u32, Body)> = Vec::new();
    let mut server_at: Vec<(u32, Body)> = Vec::new();
    for k in 0..120 {
        let (mv, yaw, jump) = steer(k);
        let frame = link
            .client()
            .input(mv, yaw, jump, false)
            .expect("an avatar to drive");
        link.send(frame.as_bytes().to_vec());
        predicted_after.push((link.now, link.predicted()));
        link.tick();
        server_at.push((link.now, link.me_on_server(me)));
    }
    let start = predicted_after[0].1.pos;
    let farthest = predicted_after
        .iter()
        .map(|(_, b)| b.pos.distance(start))
        .fold(0.0, f32::max);
    assert!(farthest > 4.0, "the avatar travelled {farthest}");
    assert!(
        predicted_after.iter().any(|(_, b)| b.y > 0.5),
        "the avatar jumped"
    );

    // Input sent at client tick t reaches the room `latency` ticks later and
    // is consumed by that tick.
    let mut compared = 0;
    for &(sent, predicted) in &predicted_after {
        let consumed = sent + latency;
        if let Some(&(_, server)) = server_at.iter().find(|(t, _)| *t == consumed) {
            assert_eq!(predicted, server, "balance {balance}: input sent at {sent}");
            compared += 1;
        }
    }
    assert_eq!(
        compared,
        121 - latency as usize,
        "every consumed input was checked"
    );

    for _ in 0..latency * 2 + 1 {
        let frame = link.client().input(Vec2::ZERO, 0.0, false, false).unwrap();
        link.send(frame.as_bytes().to_vec());
        link.tick();
    }
    assert_eq!(link.predicted(), link.me_on_server(me), "settled");
}

#[test]
fn prediction_reconverges_after_a_lost_input() {
    let latency = 2;
    let (mut link, me) = seeking(latency);
    for k in 0..60 {
        let (mv, yaw, jump) = steer(k);
        let frame = link.client().input(mv, yaw, jump, false).unwrap();
        if k != 20 {
            link.send(frame.as_bytes().to_vec());
        }
        link.tick();
    }
    for _ in 0..10 {
        let frame = link.client().input(Vec2::ZERO, 0.0, false, false).unwrap();
        link.send(frame.as_bytes().to_vec());
        link.tick();
    }
    let gap = link.predicted().pos.distance(link.me_on_server(me).pos);
    assert!(gap < 1e-4, "prediction is {gap} from the server after acks");
}

#[test]
fn others_render_interpolated_and_the_hud_counts_hiders() {
    let (mut link, _) = seeking(1);
    let mut seen = Vec::new();
    for _ in 0..20 {
        link.tick();
        let now = f64::from(link.now) * TICK_MS;
        let client = link.client.as_ref().unwrap();
        let view = client.view(now);
        assert_eq!(view.others.len(), 1, "the bot hider");
        assert_eq!(view.others[0].role, Role::Hider);
        assert_eq!(view.hiders_left, 1);
        assert!(view.seconds_left > 100.0 && view.seconds_left <= 120.0);
        assert!(view.world.is_some());
        assert!(!view.blind());
        seen.push(view.others[0].body.pos);
        let half = client.view(now + 25.0).others[0].body.pos;
        let next = client.view(now + 50.0).others[0].body.pos;
        let mid = view.others[0].body.pos.lerp(next, 0.5);
        assert!(half.distance(mid) < 1e-3, "half a tick later is halfway");
    }
}

#[test]
fn a_hider_sees_its_meters_the_food_and_the_danger_zone_closing_in() {
    for seed in 0..80 {
        let mut link = Link::new(1, 1);
        link.connect();
        for _ in 0..3 {
            link.tick();
        }
        let config = LobbyConfig {
            players: 2,
            scene: Some(SceneKind::Park),
            seed: Some(seed),
            hide_secs: 1,
            seek_secs: 20,
            ..LobbyConfig::default()
        };
        link.send(Replica::configure(config).as_bytes().to_vec());
        link.send(Replica::start().as_bytes().to_vec());
        for _ in 0..30 {
            link.tick();
        }
        let me = link.client().you();
        let at = |link: &Link| f64::from(link.now) * TICK_MS;
        let now = at(&link);
        let view = link.client().view(now);
        let spawn = view.me.map(|m| m.body.pos);
        if view.seeker == Some(me) {
            continue;
        }
        let outward = game::geom::yaw_toward(spawn.expect("a hider"));
        assert!(matches!(view.phase, Phase::Seeking { .. }));
        assert!(view.threat.is_none(), "the zone starts whole");
        let world = view.world.expect("a round");
        assert_eq!(view.food.len(), world.food.len(), "all food starts ripe");
        let vitals = view.vitals.expect("a hider has meters");
        assert!(vitals.water < 1.0 && vitals.water > 0.9, "{vitals:?}");
        let start = view.zone.expect("a zone").half;

        loop {
            let now = at(&link);
            if !matches!(link.client().view(now).phase, Phase::Seeking { .. }) {
                break;
            }
            let ahead = Vec2::new(1.0, 0.0);
            let frame = link.client().input(ahead, outward, false, false);
            if let Some(frame) = frame {
                link.send(frame.as_bytes().to_vec());
            }
            link.tick();
            let now = at(&link);
            let view = link.client().view(now);
            // The zone has closed by 60% of the seek, and the hider has not
            // yet been outside it for the 10 s that kills.
            if view.seconds_left < 8.0 && matches!(view.phase, Phase::Seeking { .. }) {
                if view.me.is_none_or(|m| m.status != game::Status::Active) {
                    break;
                }
                let zone = view.zone.expect("a zone");
                assert!(zone.half.x < start.x, "shrunk");
                let body = view.me.expect("checked above").body;
                assert_eq!(view.threat.is_some(), !zone.contains(body), "seed {seed}");
                if view.threat.is_none() {
                    // Something stood in its way out.
                    break;
                }
                assert!(view.vitals.unwrap().danger > 0, "the server counts it");
                return;
            }
        }
    }
    panic!("no seed put a live human hider on the edge once the zone closed");
}

use super::*;
use crate::hazard::{FIRE_DEPTH, FIRE_SPEED, FLOOD_RISING_SECS, Plan, Trial};
use crate::model::{District, Edge, Notice};

/// `humans` humans and `bots` bots in a hunger games on `scene`, started
/// and one tick into its `hide_secs` countdown.
fn games(humans: u8, bots: u8, scene: SceneKind, hide_secs: u8) -> Net {
    let mut net = Net::new(11);
    for c in 1..=u64::from(humans) {
        net.join(c, None);
    }
    net.configure(
        1,
        LobbyConfig {
            scene: Some(scene),
            mode: Mode::Hunger,
            hide_secs,
            seek_secs: 600,
            ..config(humans, bots)
        },
    );
    net.send(1, &ClientMsg::Start);
    net.tick();
    net
}

/// `games` on a park, its countdown over.
fn begun(humans: u8) -> Net {
    let mut net = games(humans, 0, SceneKind::Park, 1);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    for c in 1..=u64::from(humans) {
        net.take(c);
    }
    net
}

fn districts(net: &Net) -> BTreeMap<PlayerId, Option<District>> {
    net.room
        .avatars()
        .iter()
        .map(|a| (a.id, a.district))
        .collect()
}

fn notices(msgs: &[ServerMsg]) -> Vec<Notice> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Notice(n) => Some(*n),
            _ => None,
        })
        .collect()
}

fn champions(msgs: &[ServerMsg]) -> Vec<Option<PlayerId>> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::RoundEnd { champion, .. } => Some(*champion),
            _ => None,
        })
        .collect()
}

fn wounds(net: &mut Net, id: PlayerId) -> u8 {
    hider_mut(net, id).vitals.wounds
}

/// Walks `who` straight ahead along `yaw` for `ticks` ticks, numbering
/// its inputs from `from`.
fn walk_on(net: &mut Net, who: PlayerId, yaw: f32, from: u32, ticks: u32) {
    for t in from..from + ticks {
        let input = Input {
            tick: Tick(t),
            mv: Vec2::new(1.0, 0.0),
            yaw,
            ..Input::default()
        };
        net.send(u64::from(who.0), &ClientMsg::Input(input));
        net.tick();
    }
}

#[test]
fn the_countdown_stands_everyone_on_a_pedestal_and_stepping_off_one_is_fatal() {
    let mut net = games(3, 0, SceneKind::Cornucopia, 3);
    let (a, b, c) = (PlayerId(1), PlayerId(2), PlayerId(3));
    assert!(matches!(net.room.phase(), Phase::Hiding { .. }));
    let pedestals = round(&mut net).world.pedestals.clone();
    let stand: BTreeMap<PlayerId, Vec2> = net
        .room
        .avatars()
        .iter()
        .map(|s| (s.id, s.body.pos))
        .collect();
    for at in stand.values() {
        assert!(pedestals.contains(at), "{at:?} is a pedestal");
    }
    assert!(
        stand[&a].distance(stand[&b]) > 10.0 && stand[&b].distance(stand[&c]) > 10.0,
        "three share the ring out evenly"
    );

    let to_pile = crate::geom::yaw_toward(Vec2::ZERO - stand[&a]);
    for t in 1..=20 {
        let step = |input: Input| {
            ClientMsg::Input(Input {
                tick: Tick(t),
                ..input
            })
        };
        let walk = Input {
            mv: Vec2::new(1.0, 0.0),
            yaw: to_pile,
            ..Input::default()
        };
        net.send(1, &step(walk));
        let shuffle = Input {
            mv: Vec2::new(if t % 4 < 2 { 1.0 } else { -1.0 }, 0.0),
            jump: t == 3,
            ..Input::default()
        };
        net.send(2, &step(shuffle));
        net.tick();
    }
    net.send(
        2,
        &ClientMsg::Input(Input {
            tick: Tick(21),
            ..Input::default()
        }),
    );
    assert_eq!(status(&net, a), Status::Died(Cause::Pedestal));
    assert_eq!(deaths(&net.take(2)), [(a, Cause::Pedestal)]);
    assert_eq!(status(&net, b), Status::Active, "moving on it is allowed");
    assert_eq!(status(&net, c), Status::Active);
    let fell = body(&mut net, a).pos.distance(stand[&a]);
    assert!(fell < 1.5, "it died {fell} m off, at the pedestal's edge");

    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    walk_on(&mut net, b, 0.0, 22, 30);
    assert!(body(&mut net, b).pos.distance(stand[&b]) > 3.0);
    assert_eq!(status(&net, b), Status::Active, "the countdown is over");
}

#[test]
fn a_world_without_pedestals_holds_everyone_on_its_spawns() {
    let mut net = games(2, 0, SceneKind::Park, 3);
    let spawns = round(&mut net).world.spawns.clone();
    for s in net.room.avatars() {
        assert!(spawns.contains(&s.body.pos));
    }
    walk_on(&mut net, PlayerId(1), 0.0, 1, 20);
    assert_eq!(status(&net, PlayerId(1)), Status::Died(Cause::Pedestal));
    assert_eq!(champions(&net.take(1)), [Some(PlayerId(2))]);
}

#[test]
fn districts_pair_humans_and_bots_two_by_two_side_by_side_and_leave_the_odd_one_alone() {
    for (humans, bots) in [(1, 4), (2, 6), (3, 0), (1, 7)] {
        let mut net = games(humans, bots, SceneKind::Cornucopia, 3);
        let total = usize::from(humans + bots);
        let by_id = districts(&net);
        assert_eq!(by_id.len(), total);
        let mut sizes: BTreeMap<District, Vec<PlayerId>> = BTreeMap::new();
        for (id, d) in &by_id {
            if let Some(d) = d {
                sizes.entry(*d).or_default().push(*id);
            }
        }
        assert_eq!(sizes.len(), total / 2, "{total} players: a district a pair");
        assert!(sizes.values().all(|ids| ids.len() == 2));
        let lone = by_id.values().filter(|d| d.is_none()).count();
        assert_eq!(lone, total % 2, "{total} players: the odd one out");
        let ring = 2.0 * std::f32::consts::PI * 18.0;
        for ids in sizes.values() {
            let gap = body(&mut net, ids[0])
                .pos
                .distance(body(&mut net, ids[1]).pos);
            assert!(
                gap < ring / total as f32 + 0.5,
                "{total} players: allies {gap} m apart start side by side"
            );
        }
    }
    let net = games(2, 0, SceneKind::Park, 3);
    assert!(
        districts(&net).values().all(Option::is_none),
        "two players are rivals from the start"
    );
    let royale = {
        let mut net = Net::new(1);
        net.join(1, None);
        net.configure(
            1,
            LobbyConfig {
                mode: Mode::Royale,
                ..config(1, 3)
            },
        );
        net.send(1, &ClientMsg::Start);
        net.tick();
        districts(&net)
    };
    assert!(
        royale.values().all(Option::is_none),
        "only the hunger games"
    );
}

/// Fires `archer`'s rifle along +Z `shots` times, a tick down and a tick
/// up each, numbering its inputs from `from`.
fn fire(net: &mut Net, archer: PlayerId, from: u32, shots: u32) {
    for k in 0..shots {
        aim(net, archer, from + 2 * k, 0.0, true);
        aim(net, archer, from + 2 * k + 1, 0.0, false);
    }
    net.ticks(flight_ticks());
}

#[test]
fn an_ally_cannot_be_shot_until_only_one_district_is_left_and_then_the_last_standing_wins() {
    let mut net = begun(4);
    let by_id = districts(&net);
    let ids: Vec<PlayerId> = by_id.keys().copied().collect();
    let archer = ids[0];
    let ally = *ids[1..]
        .iter()
        .find(|id| by_id[id] == by_id[&archer])
        .expect("an ally");
    let rivals: Vec<PlayerId> = ids
        .iter()
        .copied()
        .filter(|id| by_id[id] != by_id[&archer])
        .collect();
    assert_eq!(rivals.len(), 2);

    let spot = lane(&mut net);
    let ahead = spot + Vec2::new(0.0, ARROW_RANGE);
    let far = far_from(&mut net, &[spot, ahead]);
    place(&mut net, archer, spot);
    place(&mut net, ally, ahead);
    place(&mut net, rivals[0], far);
    place(&mut net, rivals[1], far + Vec2::new(0.6, 0.0));
    hider_mut(&mut net, archer).arms = Some(Arms::full(Weapon::Rifle));

    fire(&mut net, archer, 1, 2);
    assert_eq!(wounds(&mut net, ally), 0, "the shots pass an ally by");
    assert!(notices(&net.take(1)).is_empty(), "the pact holds");

    place(&mut net, rivals[0], ahead);
    place(&mut net, ally, far);
    fire(&mut net, archer, 5, 1);
    assert_eq!(wounds(&mut net, rivals[0]), 1);
    place(&mut net, rivals[0], far);
    place(&mut net, ally, ahead);

    hider_mut(&mut net, rivals[0]).state.status = Status::Caught;
    net.tick();
    assert!(notices(&net.take(1)).is_empty());
    assert_eq!(districts(&net)[&ally], by_id[&ally]);

    hider_mut(&mut net, rivals[1]).state.status = Status::Died(Cause::Thirst);
    net.tick();
    assert_eq!(notices(&net.take(1)), [Notice::PactOver]);
    assert!(districts(&net).values().all(Option::is_none));
    assert!(
        matches!(net.room.phase(), Phase::Seeking { .. }),
        "it goes on"
    );
    net.ticks(5);
    assert!(notices(&net.take(1)).is_empty(), "told once");

    hider_mut(&mut net, archer).arms = Some(Arms::full(Weapon::Rifle));
    fire(&mut net, archer, 7, 1);
    assert_eq!(wounds(&mut net, ally), 1, "now the same shot strikes");
    fire(&mut net, archer, 9, u32::from(COMBAT_HITS) - 1);
    assert_eq!(status(&net, ally), Status::Caught);
    let msgs = net.take(1);
    assert_eq!(champions(&msgs), [Some(archer)], "the last one standing");
}

#[test]
fn an_arrow_in_the_air_when_the_pact_ends_strikes_a_former_ally() {
    let mut net = begun(4);
    let by_id = districts(&net);
    let ids: Vec<PlayerId> = by_id.keys().copied().collect();
    let archer = ids[0];
    let (allies, rivals): (Vec<PlayerId>, Vec<PlayerId>) =
        ids[1..].iter().partition(|id| by_id[id] == by_id[&archer]);
    let ally = allies[0];

    let spot = lane(&mut net);
    let ahead = spot + Vec2::new(0.0, ARROW_RANGE);
    let far = far_from(&mut net, &[spot, ahead]);
    place(&mut net, archer, spot);
    place(&mut net, ally, ahead);
    place(&mut net, rivals[0], far);
    place(&mut net, rivals[1], far + Vec2::new(0.6, 0.0));
    hider_mut(&mut net, archer).arms = Some(Arms::full(Weapon::Bow));

    aim(&mut net, archer, 1, 0.0, true);
    for r in &rivals {
        hider_mut(&mut net, *r).state.status = Status::Died(Cause::Thirst);
    }
    aim(&mut net, archer, 2, 0.0, false);
    assert_eq!(notices(&net.take(1)), [Notice::PactOver]);
    net.ticks(flight_ticks());
    assert_eq!(
        wounds(&mut net, ally),
        1,
        "the pact is over for shots in flight too"
    );
}

#[test]
fn a_lone_tribute_and_the_last_of_another_district_fight_on_without_a_pact_to_end() {
    let mut net = begun(3);
    let by_id = districts(&net);
    let lone = *by_id
        .iter()
        .find(|(_, d)| d.is_none())
        .expect("three leave one alone")
        .0;
    let pair: Vec<PlayerId> = by_id.keys().copied().filter(|id| *id != lone).collect();
    hider_mut(&mut net, pair[0]).state.status = Status::Caught;
    net.ticks(3);
    let msgs = net.take(1);
    assert!(notices(&msgs).is_empty(), "two districts never became one");
    assert!(champions(&msgs).is_empty());
    hider_mut(&mut net, pair[1]).state.status = Status::Caught;
    net.tick();
    assert_eq!(champions(&net.take(1)), [Some(lone)]);
}

#[test]
fn an_empty_stomach_kills_in_the_hunger_games_and_only_there() {
    let starve = |mode: Mode| {
        let mut net = Net::new(11);
        let (a, b) = (net.join(1, None), net.join(2, None));
        net.configure(
            1,
            LobbyConfig {
                mode,
                hide_secs: 1,
                seek_secs: 600,
                ..config(2, 0)
            },
        );
        net.send(1, &ClientMsg::Start);
        net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
        net.take(1);
        hider_mut(&mut net, a).vitals.food = 2.5 / secs(FOOD_SECS) as f32;
        net.ticks(2);
        assert_eq!(status(&net, a), Status::Active, "{mode:?}: not yet empty");
        net.ticks(2);
        (status(&net, a), net.take(1), b)
    };
    let (end, msgs, other) = starve(Mode::Hunger);
    assert_eq!(end, Status::Died(Cause::Hunger));
    assert_eq!(deaths(&msgs), [(PlayerId(1), Cause::Hunger)]);
    assert_eq!(champions(&msgs), [Some(other)]);
    let (end, msgs, _) = starve(Mode::Royale);
    assert_eq!(end, Status::Active, "a royale only slows the starving");
    assert!(deaths(&msgs).is_empty());
}

#[test]
fn a_full_meter_starves_after_its_whole_span_and_a_meal_puts_it_off() {
    let mut net = begun(2);
    let (a, b) = (PlayerId(1), PlayerId(2));
    let spring = round(&mut net).world.springs[0].center;
    let food = round(&mut net).world.food[0];
    let meal = Vec2::new(food.at.x, food.at.z);
    round(&mut net).trials.clear();
    for id in [a, b] {
        hider_mut(&mut net, id).vitals = Vitals::FULL;
    }
    place(&mut net, a, spring);
    place(&mut net, b, spring);
    let (left, rounding) = (100, 3);
    net.ticks(secs(FOOD_SECS) - left);
    place(&mut net, b, meal);
    for t in 1..=food.dish.eat_ticks() {
        let input = Input {
            tick: Tick(t),
            eat: true,
            ..Input::default()
        };
        net.send(2, &ClientMsg::Input(input));
        net.tick();
    }
    hider_mut(&mut net, b).vitals.water = 1.0;
    assert_eq!(
        status(&net, a),
        Status::Active,
        "a full meter lasts its span"
    );
    net.ticks(left + rounding);
    assert_eq!(status(&net, a), Status::Died(Cause::Hunger));
    assert_eq!(status(&net, b), Status::Active, "the one who ate lives on");
}

/// A three-human hunger games on a park whose one trial, `plan`, begins
/// on the next tick.
fn trial(plan: impl Fn(&mut Net) -> Plan) -> Net {
    let mut net = begun(3);
    let plan = plan(&mut net);
    let now = net.room.now();
    let r = round(&mut net);
    let at = r.elapsed(now).expect("the seek is on") + 1;
    r.trials = vec![Trial { at, plan }];
    net
}

fn hazards(msgs: &[ServerMsg]) -> Vec<Option<Hazard>> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Snapshot { hazard, .. } => Some(*hazard),
            _ => None,
        })
        .collect()
}

#[test]
fn no_trial_runs_before_its_time_or_outside_the_hunger_games() {
    let mut net = games(1, 3, SceneKind::Park, 1);
    let trials = round(&mut net).trials.clone();
    assert!(!trials.is_empty(), "a hunger games schedules its trials");
    assert!(trials[0].at >= secs(30));
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    net.take(1);
    net.ticks(secs(20));
    let msgs = net.take(1);
    assert!(hazards(&msgs).iter().all(Option::is_none));
    assert!(notices(&msgs).is_empty());

    let (mut net, _) = survival(1);
    assert!(
        round(&mut net).trials.is_empty(),
        "a classic round has none"
    );
    let (mut net, _) = combat_round(Mode::Royale, SceneKind::Park, 2, 3);
    assert!(round(&mut net).trials.is_empty(), "nor a royale");
}

#[test]
fn a_wall_of_fire_is_heralded_and_burns_whoever_it_passes_over_but_not_one_who_runs() {
    let mut net = trial(|_| Plan::Fire { from: Edge::West });
    let (stays, runs, far) = (PlayerId(1), PlayerId(2), PlayerId(3));
    let west = round(&mut net).world.bounds.min.x;
    let near_wall = |net: &mut Net, z: f32| {
        cell_where(net, |p| {
            p.x - west > 3.0 && p.x - west < 4.0 && (p.y - z).abs() < 3.0
        })
    };
    let (a, b) = (near_wall(&mut net, -8.0), near_wall(&mut net, 8.0));
    let east = cell_where(&mut net, |p| p.x > 15.0);
    place(&mut net, stays, a);
    place(&mut net, runs, b);
    place(&mut net, far, east);
    net.tick();
    let msgs = net.take(1);
    assert_eq!(notices(&msgs), [Notice::Fire { from: Edge::West }]);
    assert!(matches!(
        hazards(&msgs).last(),
        Some(Some(Hazard::Fire { .. }))
    ));

    net.ticks(10);
    walk_on(&mut net, runs, std::f32::consts::FRAC_PI_2, 1, 60);
    let passing = ((4.0 + FIRE_DEPTH) / FIRE_SPEED * 20.0) as u32;
    net.ticks(passing);
    assert_eq!(status(&net, stays), Status::Died(Cause::Fire));
    assert_eq!(status(&net, runs), Status::Active, "it outran the wall");
    assert!(body(&mut net, runs).pos.x > b.x + 8.0, "eastward");
    assert_eq!(status(&net, far), Status::Active);
    let msgs = net.take(1);
    assert_eq!(deaths(&msgs), [(stays, Cause::Fire)]);
    net.ticks(secs(10));
    assert_eq!(hazards(&net.take(1)).last(), Some(&None), "it burns out");
}

#[test]
fn a_fog_bank_is_heralded_and_poisons_whoever_stays_in_it() {
    let middle = |net: &mut Net| cell_where(net, |p| p.length() < 6.0);
    let mut net = trial(|net| Plan::Fog {
        center: middle(net),
    });
    let (stays, edge, far) = (PlayerId(1), PlayerId(2), PlayerId(3));
    let center = middle(&mut net);
    let outside = cell_where(&mut net, |p| p.distance(center) > 9.0);
    let rim = cell_where(&mut net, |p| {
        (4.0..5.0).contains(&p.distance(center)) && p.distance(outside) > 5.0
    });
    place(&mut net, stays, center);
    place(&mut net, edge, rim);
    place(&mut net, far, outside);
    net.tick();
    assert_eq!(notices(&net.take(1)), [Notice::Fog]);
    net.ticks(secs(3));
    assert_eq!(status(&net, stays), Status::Active, "three seconds in it");
    net.ticks(10);
    assert_eq!(status(&net, stays), Status::Died(Cause::Fog));
    assert_eq!(
        status(&net, edge),
        Status::Active,
        "the fog took two seconds to reach the rim"
    );
    net.ticks(secs(3));
    assert_eq!(status(&net, edge), Status::Died(Cause::Fog));
    assert_eq!(
        status(&net, far),
        Status::Active,
        "it never spread that far"
    );
}

#[test]
fn a_flood_is_heralded_and_drowns_whoever_stays_by_the_water_but_not_on_high_ground() {
    let mut net = trial(|_| Plan::Flood);
    let (stays, climbs, far) = (PlayerId(1), PlayerId(2), PlayerId(3));
    let springs: Vec<Vec2> = {
        let w = &round(&mut net).world;
        w.springs.iter().map(|s| s.center).collect()
    };
    let from_water = |p: Vec2| {
        springs
            .iter()
            .map(|s| s.distance(p))
            .fold(f32::INFINITY, f32::min)
    };
    let bank = cell_where(&mut net, |p| (1.5..2.2).contains(&from_water(p)));
    let dry = cell_where(&mut net, |p| from_water(p) > 6.0);
    place(&mut net, stays, bank);
    place(&mut net, far, dry);
    hider_mut(&mut net, climbs).state.body = Body {
        pos: springs[0],
        y: 0.8,
        ..Body::default()
    };
    round(&mut net)
        .world
        .solids
        .push(crate::world::Solid::ground(
            Footprint::Circle {
                center: springs[0],
                radius: 0.5,
            },
            0.8,
        ));
    net.tick();
    assert_eq!(notices(&net.take(1)), [Notice::Flood]);
    let drowns = secs(DANGER_SECS) / u32::from(Hazard::Flood { rise: 0.0 }.harm());
    net.ticks(drowns - 1);
    assert_eq!(
        status(&net, stays),
        Status::Active,
        "no flood drowns sooner"
    );
    net.ticks(secs(FLOOD_RISING_SECS) + 2);
    assert_eq!(status(&net, stays), Status::Died(Cause::Flood));
    assert_eq!(status(&net, climbs), Status::Active, "high and dry");
    assert_eq!(status(&net, far), Status::Active);
    net.ticks(secs(25));
    assert_eq!(hazards(&net.take(1)).last(), Some(&None), "it ebbs away");
}

#[test]
fn leaving_a_hazard_resets_its_harm_as_leaving_the_zone_does() {
    let middle = |net: &mut Net| cell_where(net, |p| p.length() < 6.0);
    let mut net = trial(|net| Plan::Fog {
        center: middle(net),
    });
    let a = PlayerId(1);
    let center = middle(&mut net);
    let outside = cell_where(&mut net, |p| p.distance(center) > 9.0);
    place(&mut net, a, center);
    net.ticks(secs(3));
    assert!(hider_mut(&mut net, a).vitals.danger > 150);
    place(&mut net, a, outside);
    net.tick();
    assert_eq!(hider_mut(&mut net, a).vitals.danger, 0);
    place(&mut net, a, center);
    net.ticks(secs(3));
    assert_eq!(status(&net, a), Status::Active, "the count began again");
}

/// What a whole round of bots did, from the idle human's frames.
struct Games {
    seen: Vec<ServerMsg>,
    first: BTreeMap<PlayerId, Option<District>>,
}

fn bot_games(seed: u64, bots: u8) -> Games {
    let mut net = Net::new(seed);
    net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            scene: None,
            seed: Some(seed),
            hide_secs: 5,
            seek_secs: 180,
            mode: Mode::Hunger,
            ..config(1, bots)
        },
    );
    net.send(1, &ClientMsg::Start);
    net.tick();
    assert_eq!(round(&mut net).world.kind, SceneKind::Cornucopia);
    let first = districts(&net);
    let mut seen = Vec::new();
    for _ in 0..20 * 200 {
        if matches!(net.room.phase(), Phase::Results { .. }) {
            break;
        }
        net.tick();
        seen.extend(net.take(1));
    }
    assert!(
        matches!(net.room.phase(), Phase::Results { .. }),
        "seed {seed}: the games end"
    );
    Games { seen, first }
}

#[test]
fn bots_play_a_whole_hunger_games_to_one_winner() {
    let mut causes = BTreeSet::new();
    let mut heralded = BTreeSet::new();
    let (mut shots, mut ate) = (0, 0);
    for seed in [1, 2, 3] {
        let Games { seen, first } = bot_games(seed, 9);
        let bots: Vec<PlayerId> = first.keys().copied().filter(|id| id.0 != 1).collect();
        let champion = champions(&seen);
        assert_eq!(champion.len(), 1, "seed {seed}: one round end");
        let winner = champion[0].expect("someone wins");
        assert!(first.contains_key(&winner), "seed {seed}: a player won");

        let died = deaths(&seen);
        for (id, cause) in &died {
            assert!(
                *cause != Cause::Pedestal,
                "seed {seed}: {id:?} left its pedestal early"
            );
            causes.insert(format!("{cause:?}"));
        }
        let mut pact = true;
        for m in &seen {
            match m {
                ServerMsg::Notice(Notice::PactOver) => pact = false,
                ServerMsg::Wounded { player, by, .. } | ServerMsg::Caught { hider: player, by } => {
                    let allies = first[player].is_some() && first[player] == first[by];
                    assert!(!(pact && allies), "seed {seed}: {by:?} struck its ally");
                }
                ServerMsg::Notice(n) => {
                    heralded.insert(format!("{n:?}"));
                }
                _ => {}
            }
        }
        shots += seen
            .iter()
            .filter(|m| matches!(m, ServerMsg::Shot { .. }))
            .count();
        let ripe: BTreeSet<u64> = seen
            .iter()
            .filter_map(|m| match m {
                ServerMsg::Snapshot { food, .. } => Some(*food),
                _ => None,
            })
            .collect();
        ate += ripe.len() - 1;
        let out = died.len() + hits(&seen).len();
        assert!(
            out >= bots.len(),
            "seed {seed}: one is left of {} after {out} fell",
            first.len()
        );
    }
    assert!(
        shots > 0,
        "bots that reach the pile fight with what they find"
    );
    assert!(ate > 6, "bots forage: the food changed hands {ate} times");
    assert!(!heralded.is_empty(), "the arena ran a trial: {heralded:?}");
}

#[test]
fn the_same_seed_plays_the_same_hunger_games() {
    let frames = |seed: u64| {
        let mut net = Net::new(seed);
        net.join(1, None);
        net.configure(
            1,
            LobbyConfig {
                scene: Some(SceneKind::Park),
                seed: Some(seed),
                hide_secs: 2,
                seek_secs: 60,
                mode: Mode::Hunger,
                ..config(1, 5)
            },
        );
        net.send(1, &ClientMsg::Start);
        net.ticks(secs(50));
        net.log
    };
    assert!(frames(4) == frames(4), "frame streams differ");
    assert!(frames(4) != frames(5), "a different seed plays differently");
}

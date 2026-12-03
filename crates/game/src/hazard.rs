//! Arena events: the timed hazards a hunger games round turns on its
//! players, alongside the closing zone.
//!
//! A round draws its `Trial`s from the seed when it starts. Each trial's
//! `Plan` is a pure function of the ticks since it began, giving the
//! `Hazard` as it lies that tick. The room, the bots, and the snapshot all
//! read that one value, and nothing stores a hazard's progress.

use serde::{Deserialize, Serialize};

use crate::geom::{Aabb2, Vec2, finite};
use crate::model::{Body, Cause, Edge, Notice};
use crate::rng::Rng;
use crate::rules::{DT, secs};
use crate::world::{MAX_REACH, World};

/// A wall of fire is this deep, front to back.
pub const FIRE_DEPTH: f32 = 5.0;
/// Its front advances this fast, slower than a fed player runs.
pub const FIRE_SPEED: f32 = 3.0;
/// It burns out this share of the way from its edge to the middle.
pub const FIRE_REACH: f32 = 0.7;
/// Feet this high are above the flames.
pub const FIRE_HEIGHT: f32 = 3.0;
/// A fog bank spreads to this share of the world's lesser half width.
pub const FOG_RADIUS: f32 = 0.35;
/// Its edge spreads this fast, half a fed player's run.
pub const FOG_SPREAD: f32 = 2.0;
/// Once spread it hangs this long, then lifts.
pub const FOG_HOLD_SECS: u32 = 15;
/// Feet this high are above the fog.
pub const FOG_HEIGHT: f32 = 4.0;
/// A flood carries every water this share of the world's lesser half
/// width past its banks.
pub const FLOOD_RISE: f32 = 0.12;
pub const FLOOD_RISING_SECS: u32 = 10;
pub const FLOOD_HOLD_SECS: u32 = 15;
pub const FLOOD_EBB_SECS: u32 = 5;
/// Feet higher than this stand clear of a flood.
pub const FLOOD_DEPTH: f32 = 0.5;
/// The first trial begins this long into the seek, give or take
/// `TRIAL_JITTER_SECS`, and each later one this long after the last began.
pub const FIRST_TRIAL_SECS: u32 = 30;
pub const TRIAL_GAP_SECS: u32 = 40;
pub const TRIAL_JITTER_SECS: u32 = 15;

/// A hazard as it lies this tick.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Hazard {
    /// Everything in `band` burns, unless it stands in water.
    Fire { band: Aabb2 },
    /// Poison within `radius` of `center`.
    Fog {
        center: Vec2,
        #[serde(deserialize_with = "finite")]
        radius: f32,
    },
    /// Every water and spring reaches `rise` past its banks, and drowns
    /// whoever stands in it.
    Flood {
        #[serde(deserialize_with = "finite")]
        rise: f32,
    },
}

impl Hazard {
    /// Whether it harms feet at `body`.
    pub fn covers(self, world: &World, body: Body) -> bool {
        let p = body.pos;
        match self {
            Hazard::Fire { band } => {
                band.contains(p) && body.y < FIRE_HEIGHT && !world.wet(p, body.y)
            }
            Hazard::Fog { center, radius } => center.distance(p) <= radius && body.y < FOG_HEIGHT,
            Hazard::Flood { rise } => {
                body.y <= FLOOD_DEPTH
                    && (world.water.iter().any(|w| w.distance(p) <= rise)
                        || world
                            .springs
                            .iter()
                            .any(|s| s.center.distance(p) <= s.radius + rise))
            }
        }
    }

    pub fn cause(self) -> Cause {
        match self {
            Hazard::Fire { .. } => Cause::Fire,
            Hazard::Fog { .. } => Cause::Fog,
            Hazard::Flood { .. } => Cause::Flood,
        }
    }

    /// What a tick inside it adds to a player's danger, where a tick
    /// outside the zone adds one: fire kills in 1.25 s, less than the wall
    /// takes to pass over someone standing still, fog in a little over
    /// 3 s, and a flood in 5 s.
    pub fn harm(self) -> u16 {
        match self {
            Hazard::Fire { .. } => 8,
            Hazard::Fog { .. } => 3,
            Hazard::Flood { .. } => 2,
        }
    }

    /// Whether every place and size lies within `MAX_REACH`, as a world's
    /// must. One from the network is checked before it is drawn.
    pub(crate) fn within_limits(self) -> bool {
        let near = |p: Vec2| p.x.abs() <= MAX_REACH && p.y.abs() <= MAX_REACH;
        let size = |v: f32| (0.0..=MAX_REACH).contains(&v);
        match self {
            Hazard::Fire { band } => near(band.min) && near(band.max),
            Hazard::Fog { center, radius } => near(center) && size(radius),
            Hazard::Flood { rise } => size(rise),
        }
    }
}

/// A hazard's whole course, fixed when the round is scheduled.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Plan {
    /// A wall of fire sweeps in from `from` toward the middle.
    Fire { from: Edge },
    /// A fog bank spreads from `center`, hangs, and lifts.
    Fog { center: Vec2 },
    /// The waters rise, hold, and ebb.
    Flood,
}

impl Plan {
    /// The hazard `t` ticks after it began. `None` once it is over.
    pub fn at(self, world: &World, t: u32) -> Option<Hazard> {
        let seconds = t as f32 * DT;
        let span = lesser_half(world);
        match self {
            Plan::Fire { from } => {
                let front = FIRE_SPEED * seconds;
                (front <= fire_run(world, from))
                    .then(|| strip(world, from, (front - FIRE_DEPTH).max(0.0), front))
                    .map(|band| Hazard::Fire { band })
            }
            Plan::Fog { center } => {
                let full = FOG_RADIUS * span;
                let radius = (FOG_SPREAD * seconds).min(full);
                (seconds <= full / FOG_SPREAD + FOG_HOLD_SECS as f32)
                    .then_some(Hazard::Fog { center, radius })
            }
            Plan::Flood => {
                let (up, hold, ebb) = (
                    FLOOD_RISING_SECS as f32,
                    FLOOD_HOLD_SECS as f32,
                    FLOOD_EBB_SECS as f32,
                );
                let share = if seconds < up {
                    seconds / up
                } else if seconds <= up + hold {
                    1.0
                } else {
                    1.0 - (seconds - up - hold) / ebb
                };
                (share > 0.0 || t == 0).then_some(Hazard::Flood {
                    rise: FLOOD_RISE * span * share.max(0.0),
                })
            }
        }
    }

    /// Everywhere the hazard has yet to cover from `t` ticks in, as one
    /// hazard of its kind: what a bot keeps out of. `None` once it is over.
    pub fn ahead(self, world: &World, t: u32) -> Option<Hazard> {
        Some(match (self, self.at(world, t)?) {
            (Plan::Fire { from }, Hazard::Fire { band }) => {
                let back = match from {
                    Edge::South => band.min.y - world.bounds.min.y,
                    Edge::North => world.bounds.max.y - band.max.y,
                    Edge::West => band.min.x - world.bounds.min.x,
                    Edge::East => world.bounds.max.x - band.max.x,
                };
                Hazard::Fire {
                    band: strip(world, from, back, fire_run(world, from)),
                }
            }
            (Plan::Fog { center }, _) => Hazard::Fog {
                center,
                radius: FOG_RADIUS * lesser_half(world),
            },
            (Plan::Flood, _) => Hazard::Flood {
                rise: FLOOD_RISE * lesser_half(world),
            },
            (_, now) => now,
        })
    }

    pub fn notice(self) -> Notice {
        match self {
            Plan::Fire { from } => Notice::Fire { from },
            Plan::Fog { .. } => Notice::Fog,
            Plan::Flood => Notice::Flood,
        }
    }
}

/// How far a fire from `from` runs before it burns out.
fn fire_run(world: &World, from: Edge) -> f32 {
    let size = world.bounds.max - world.bounds.min;
    FIRE_REACH
        * 0.5
        * match from {
            Edge::South | Edge::North => size.y,
            Edge::West | Edge::East => size.x,
        }
}

fn lesser_half(world: &World) -> f32 {
    let size = world.bounds.max - world.bounds.min;
    size.x.min(size.y) * 0.5
}

/// The strip of `world` from `near` to `far` in from its `from` edge,
/// right across it.
fn strip(world: &World, from: Edge, near: f32, far: f32) -> Aabb2 {
    let (lo, hi) = (world.bounds.min, world.bounds.max);
    match from {
        Edge::South => Aabb2 {
            min: Vec2::new(lo.x, lo.y + near),
            max: Vec2::new(hi.x, lo.y + far),
        },
        Edge::North => Aabb2 {
            min: Vec2::new(lo.x, hi.y - far),
            max: Vec2::new(hi.x, hi.y - near),
        },
        Edge::West => Aabb2 {
            min: Vec2::new(lo.x + near, lo.y),
            max: Vec2::new(lo.x + far, hi.y),
        },
        Edge::East => Aabb2 {
            min: Vec2::new(hi.x - far, lo.y),
            max: Vec2::new(hi.x - near, hi.y),
        },
    }
}

/// One arena event on a round's schedule: `plan` begins `at` ticks into
/// the seek.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Trial {
    pub at: u32,
    pub plan: Plan,
}

/// The trials of a seek `seek_ticks` long on `world`, in order: fire, fog,
/// and flood in a seeded order, round and round, far enough apart that one
/// is over before the next begins.
pub(crate) fn schedule(world: &World, seek_ticks: u32, rng: &mut Rng) -> Vec<Trial> {
    let mut kinds = [0, 1, 2];
    for i in (1..kinds.len()).rev() {
        kinds.swap(i, rng.below(i + 1));
    }
    let jitter = |rng: &mut Rng| secs(rng.below(TRIAL_JITTER_SECS as usize + 1) as u32);
    let (lo, hi) = (world.bounds.min, world.bounds.max);
    let mut trials = Vec::new();
    let mut at = secs(FIRST_TRIAL_SECS) + jitter(rng);
    while at < seek_ticks {
        let plan = match kinds[trials.len() % kinds.len()] {
            0 => Plan::Fire {
                from: Edge::ALL[rng.below(Edge::ALL.len())],
            },
            1 => Plan::Fog {
                center: Vec2::new(rng.range(lo.x, hi.x), rng.range(lo.y, hi.y)),
            },
            _ => Plan::Flood,
        };
        trials.push(Trial { at, plan });
        at += secs(TRIAL_GAP_SECS) + jitter(rng);
    }
    trials
}

/// The trial under way `elapsed` ticks into the seek, and the ticks since
/// it began.
pub(crate) fn under_way(trials: &[Trial], world: &World, elapsed: u32) -> Option<(Plan, u32)> {
    let trial = trials.iter().rev().find(|t| t.at <= elapsed)?;
    let since = elapsed - trial.at;
    trial.plan.at(world, since).map(|_| (trial.plan, since))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Footprint;
    use crate::model::SceneKind;
    use crate::world::Spring;

    fn at(x: f32, z: f32) -> Body {
        Body {
            pos: Vec2::new(x, z),
            ..Body::default()
        }
    }

    fn up(body: Body, y: f32) -> Body {
        Body { y, ..body }
    }

    /// The hazard at every tick of `plan` until it is over.
    fn course(plan: Plan, world: &World) -> Vec<Hazard> {
        (0..).map_while(|t| plan.at(world, t)).collect()
    }

    #[test]
    fn a_wall_of_fire_sweeps_in_from_its_edge_and_burns_out_short_of_the_middle() {
        let world = World::open(SceneKind::Park);
        for from in Edge::ALL {
            let plan = Plan::Fire { from };
            let course = course(plan, &world);
            let run = FIRE_REACH * 20.0;
            let ticks = (run / (FIRE_SPEED * DT)) as usize;
            assert!(course.len().abs_diff(ticks) <= 1, "{from:?}: burns out");
            let inward = |d: f32| match from {
                Edge::South => at(3.0, -20.0 + d),
                Edge::North => at(3.0, 20.0 - d),
                Edge::West => at(-20.0 + d, 3.0),
                Edge::East => at(20.0 - d, 3.0),
            };
            let burns = |t: usize, d: f32| course[t].covers(&world, inward(d));
            assert!(burns(1, 0.1), "{from:?}: starts at its edge");
            let t = (8.0 / (FIRE_SPEED * DT)) as usize;
            assert!(burns(t, 7.5), "{from:?}: the front has come 8 m in 8/3 s");
            assert!(!burns(t, 8.5), "{from:?}: not yet ahead of the front");
            assert!(!burns(t, 2.0), "{from:?}: burnt out behind the wall");
            assert!(
                course.iter().all(|h| !h.covers(&world, inward(run + 0.5))),
                "{from:?}: never reaches the middle"
            );
            assert!(
                course.iter().any(|h| h.covers(&world, inward(run - 0.5))),
                "{from:?}: but all the way to where it stops"
            );
            let ahead = plan.ahead(&world, t as u32).expect("still burning");
            assert!(
                ahead.covers(&world, inward(12.0)),
                "{from:?}: doomed ground"
            );
            assert!(
                !ahead.covers(&world, inward(2.0)),
                "{from:?}: behind is safe"
            );
            assert!(!ahead.covers(&world, inward(run + 0.5)));
        }
    }

    #[test]
    fn fire_spares_whoever_stands_in_water_or_above_the_flames() {
        let mut world = World::open(SceneKind::Park);
        world.water.push(Footprint::Circle {
            center: Vec2::new(5.0, 5.0),
            radius: 2.0,
        });
        world.springs.push(Spring {
            center: Vec2::new(-5.0, 5.0),
            radius: 1.0,
        });
        let fire = Hazard::Fire {
            band: Aabb2::centered(Vec2::ZERO, Vec2::new(20.0, 20.0)),
        };
        assert!(fire.covers(&world, at(0.0, 0.0)));
        assert!(!fire.covers(&world, at(5.0, 5.0)), "in the pond");
        assert!(!fire.covers(&world, at(-5.0, 5.0)), "in the spring");
        assert!(fire.covers(&world, up(at(0.0, 0.0), FIRE_HEIGHT - 0.1)));
        assert!(!fire.covers(&world, up(at(0.0, 0.0), FIRE_HEIGHT)));
    }

    #[test]
    fn a_fog_bank_spreads_slower_than_a_walk_hangs_and_lifts() {
        let world = World::open(SceneKind::Park);
        let center = Vec2::new(4.0, -3.0);
        let plan = Plan::Fog { center };
        let course = course(plan, &world);
        let full = FOG_RADIUS * 20.0;
        let radius = |h: &Hazard| match *h {
            Hazard::Fog { radius, .. } => radius,
            _ => panic!("fog stays fog"),
        };
        assert_eq!(radius(&course[0]), 0.0, "from nothing");
        for pair in course.windows(2) {
            let grew = radius(&pair[1]) - radius(&pair[0]);
            assert!((0.0..=FOG_SPREAD * DT + 1e-4).contains(&grew));
        }
        assert_eq!(radius(course.last().expect("a course")), full);
        let spread = (full / FOG_SPREAD / DT) as usize;
        let held = course.len() - spread;
        assert!(
            held.abs_diff(secs(FOG_HOLD_SECS) as usize) <= 2,
            "held {held}"
        );
        let thick = course[spread + 5];
        assert!(thick.covers(&world, at(4.0 + full - 0.2, -3.0)));
        assert!(!thick.covers(&world, at(4.0 + full + 0.2, -3.0)));
        assert!(
            !thick.covers(&world, up(at(4.0, -3.0), FOG_HEIGHT)),
            "above"
        );
        assert_eq!(
            plan.ahead(&world, 1),
            Some(Hazard::Fog {
                center,
                radius: full
            }),
            "a bot keeps out of where it will spread"
        );
        assert_eq!(plan.ahead(&world, course.len() as u32), None);
    }

    #[test]
    fn a_flood_swells_every_water_and_spring_then_ebbs_and_spares_high_ground() {
        let mut world = World::open(SceneKind::Park);
        world.water.push(Footprint::Circle {
            center: Vec2::new(10.0, 0.0),
            radius: 3.0,
        });
        world.springs.push(Spring {
            center: Vec2::new(-10.0, 0.0),
            radius: 1.0,
        });
        let course = course(Plan::Flood, &world);
        let rise = |h: &Hazard| match *h {
            Hazard::Flood { rise } => rise,
            _ => panic!("a flood stays a flood"),
        };
        let full = FLOOD_RISE * 20.0;
        let total = secs(FLOOD_RISING_SECS + FLOOD_HOLD_SECS + FLOOD_EBB_SECS) as usize;
        assert!(course.len().abs_diff(total) <= 1, "{} ticks", course.len());
        let peak = course[secs(FLOOD_RISING_SECS + 1) as usize];
        assert_eq!(rise(&peak), full);
        assert!(rise(&course[secs(FLOOD_RISING_SECS / 2) as usize]) < full);
        assert!(rise(&course[course.len() - 2]) < full * 0.2, "it ebbs");
        assert!(peak.covers(&world, at(10.0 - 3.0 - full + 0.1, 0.0)));
        assert!(!peak.covers(&world, at(10.0 - 3.0 - full - 0.1, 0.0)));
        assert!(peak.covers(&world, at(-10.0 + 1.0 + full - 0.1, 0.0)));
        assert!(!peak.covers(&world, at(0.0, 0.0)), "dry between them");
        let rock = up(at(10.0, 0.0), FLOOD_DEPTH + 0.1);
        assert!(!peak.covers(&world, rock), "high ground");
        assert!(course[1].covers(&world, at(10.0, 0.0)), "the pond drowns");
    }

    #[test]
    fn a_seek_schedules_each_trial_in_turn_spaced_so_none_overlap() {
        let world = World::open(SceneKind::Park);
        let big = World {
            bounds: Aabb2::centered(Vec2::ZERO, Vec2::new(80.0, 80.0)),
            ..World::open(SceneKind::Cornucopia)
        };
        let mut orders = std::collections::BTreeSet::new();
        for seed in 0..40 {
            let trials = schedule(&big, secs(180), &mut Rng::new(seed));
            assert_eq!(trials, schedule(&big, secs(180), &mut Rng::new(seed)));
            assert!((3..=4).contains(&trials.len()), "seed {seed}: {trials:?}");
            let first = trials[0].at;
            assert!((secs(FIRST_TRIAL_SECS)..=secs(FIRST_TRIAL_SECS + 15)).contains(&first));
            let kind = |p: Plan| match p {
                Plan::Fire { .. } => 0,
                Plan::Fog { .. } => 1,
                Plan::Flood => 2,
            };
            let mut seen: Vec<u8> = trials[..3].iter().map(|t| kind(t.plan)).collect();
            orders.insert(seen.clone());
            seen.sort();
            assert_eq!(seen, [0, 1, 2], "seed {seed}: one of each first");
            for pair in trials.windows(2) {
                for w in [&world, &big] {
                    let over = pair[0].at + course(pair[0].plan, w).len() as u32;
                    assert!(over < pair[1].at, "seed {seed}: over before the next");
                }
            }
            for t in &trials {
                if let Plan::Fog { center } = t.plan {
                    assert!(big.bounds.contains(center));
                }
                assert_eq!(under_way(&trials, &big, t.at), Some((t.plan, 0)));
                assert_eq!(under_way(&trials, &big, t.at + 40), Some((t.plan, 40)));
                assert_eq!(under_way(&trials, &big, t.at - 1).map(|u| u.0), None);
            }
            assert_eq!(under_way(&trials, &big, 0), None);
        }
        assert!(orders.len() > 3, "the seed orders them");
        assert!(schedule(&world, secs(20), &mut Rng::new(1)).is_empty());
    }

    #[test]
    fn a_hazard_beyond_the_worlds_reach_is_out_of_limits() {
        let ok = [
            Hazard::Fire {
                band: Aabb2::centered(Vec2::ZERO, Vec2::new(80.0, 2.5)),
            },
            Hazard::Fog {
                center: Vec2::new(40.0, -40.0),
                radius: 28.0,
            },
            Hazard::Flood { rise: 9.6 },
        ];
        assert!(ok.iter().all(|h| h.within_limits()));
        let bad = [
            Hazard::Fire {
                band: Aabb2::centered(Vec2::ZERO, Vec2::new(1e9, 2.5)),
            },
            Hazard::Fog {
                center: Vec2::new(1e9, 0.0),
                radius: 1.0,
            },
            Hazard::Fog {
                center: Vec2::ZERO,
                radius: 1e9,
            },
            Hazard::Fog {
                center: Vec2::ZERO,
                radius: -1.0,
            },
            Hazard::Flood { rise: 1e9 },
        ];
        assert!(bad.iter().all(|h| !h.within_limits()));
    }
}

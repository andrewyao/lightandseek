//! Bot brains. Each tick a brain looks at the room and returns an `Input`,
//! which goes through the same `physics::step` as a human's.

use std::collections::BTreeMap;

use crate::geom::{Footprint, Vec2, facing, right, yaw_toward};
use crate::hazard::Hazard;
use crate::model::Body;
use crate::model::{
    AvatarState, Costume, Difficulty, Input, Mode, Phase, PlayerId, Role, Status, Tick,
};
use crate::physics::{GRAVITY, JUMP_APEX, RADIUS, STEP_UP};
use crate::rng::Rng;
use crate::rules::{
    CATCH_HEIGHT, DRINK_REACH, DT, FOOD_REACH, HUNGRY_PACE, MAX_FOOD, MAX_RACKS, Side, TICK_HZ,
    Tuning, Vitals, WATER_SECS, Zone, can_catch, costume, hostile, in_sight, mobility, shot_hits,
    side,
};
use crate::weapon::Arms;
use crate::world::PAD_RADIUS;
use crate::world::nav::NavGrid;
use crate::world::{Solid, World};

/// How far a hider goes to thaw a frozen teammate.
const RESCUE_DIST: f32 = 30.0;
/// Exploration memory is a grid of squares this wide.
const REGION: f32 = 5.0;
const WAYPOINT_REACHED: f32 = 0.3;
/// Ticks of no progress before a bot gives up on its path.
const STUCK_TICKS: u32 = 10;
/// A seeker jumps for a hider this far above its feet, within reach.
const JUMP_FOR: f32 = 0.3;
/// A hider bot heads for water below this, and drinks until `QUENCHED`.
const THIRSTY: f32 = 0.35;
const QUENCHED: f32 = 0.95;
/// Below this a hider bot heads for water even with the seeker in sight:
/// thirst is certain death, the seeker is not.
const PARCHED: f32 = 0.15;
/// A hider bot heads for food below this.
const PECKISH: f32 = 0.4;
/// And below this where hunger kills: the pile may be a long walk off.
const WARY: f32 = 0.6;
/// Where hunger kills, a fighter this empty eats before it fights.
const FAMISHED: f32 = 0.2;
/// The share of fighters that rush the pile when a countdown ends. The
/// rest run for the wilds and come back for what restocks.
const RUSH: f32 = 0.6;
/// A fighter fleeing the pile runs at least this share of the way to the
/// world's edge.
const SCATTER: f32 = 0.45;

/// What bots told their side last tick and before: by the side and whom
/// they saw, where and when. Only Extreme bots tell or listen, and never
/// one with no side.
pub(crate) type Intel = BTreeMap<(Side, PlayerId), (Vec2, Tick)>;

/// How long the room keeps what a bot told.
pub(crate) const INTEL_TICKS: u32 = 8 * TICK_HZ;

/// What a brain may see of the room this tick.
pub(crate) struct Senses<'a> {
    pub me: AvatarState,
    pub now: Tick,
    pub phase: Phase,
    pub avatars: &'a [AvatarState],
    pub world: &'a World,
    pub nav: &'a NavGrid,
    /// The safe zone now.
    pub zone: Zone,
    /// The safe zone once it has closed.
    pub safe: Zone,
    /// Everywhere the arena's hazard has yet to cover.
    pub peril: Option<Hazard>,
    /// Bit `i` set while `world.racks[i]` is stocked.
    pub racks: u8,
    pub mode: Mode,
    /// The brain's own meters.
    pub vitals: Option<Vitals>,
    /// Bit `i` set while `world.food[i]` is ripe.
    pub food: u64,
    pub tuning: Tuning,
    /// What the brain holds.
    pub arms: Option<Arms>,
    /// What bots on every side have told.
    pub intel: &'a Intel,
}

impl Senses<'_> {
    /// The freshest sighting the brain's side told of a rival still in
    /// play, if newer than `memory` ticks.
    fn tip(&self, memory: u32) -> Option<(Vec2, Tick)> {
        let me = self.me;
        let mine = side(self.mode, me.allegiance())?;
        self.avatars
            .iter()
            .filter(|a| a.status.in_play() && hostile(self.mode, &me, a))
            .filter_map(|a| self.intel.get(&(mine, a.id)))
            .filter(|(_, at)| at.plus(memory) > self.now)
            .max_by_key(|(_, at)| *at)
            .copied()
    }
}

impl Senses<'_> {
    fn sees(&self, target: Body, dist: f32, half_angle: Option<f32>) -> bool {
        let to = target.pos - self.me.body.pos;
        let d = to.length();
        d < dist
            && half_angle.is_none_or(|h| facing(self.me.body.yaw).dot(to) >= d * h.cos())
            && in_sight(self.me.body, target, self.world)
    }

    /// Whether the arena's hazard will take whoever stands at `p`.
    fn perilous(&self, p: Vec2) -> bool {
        let there = Body {
            pos: p,
            ..Body::default()
        };
        self.peril.is_some_and(|h| h.covers(self.world, there))
    }
}

/// What a brain at one `Difficulty` may do.
#[derive(Copy, Clone, Debug)]
struct Skill {
    /// How far a bot sees a rival.
    view_dist: f32,
    /// Half a seeker's field of view, in radians.
    fov_half: f32,
    /// A hider bolts when it sees the seeker this close.
    flee_dist: f32,
    /// Ticks a seeker watches a hider it is not chasing before it gives chase.
    react: u32,
    /// The most a shot wobbles off its mark, in radians.
    aim_jitter: f32,
    /// Ticks a seeker keeps hunting a hider after losing sight of it.
    memory: u32,
    /// The share of a rival's run ahead that a bot leads it by.
    lead: f32,
    /// A searching seeker prefers stale regions, covered cells, and ground
    /// no other seeker is on.
    thorough: bool,
    /// How far, in radians, a searching seeker glances either side of
    /// where it walks.
    scan: f32,
    /// A hider flees out of sight rather than just away, picks cover few
    /// places can see, slips off from a seeker heading its way, and leaves
    /// a guarded teammate frozen.
    sly: bool,
    /// A fighter in range sidesteps rather than standing to shoot.
    strafe: bool,
    /// The bot tells its side whom it sees, and acts on what they tell.
    share: bool,
    /// Cells a hider weighs when choosing cover, and a searching seeker
    /// when choosing where to search next.
    hide_picks: u32,
    search_picks: u32,
}

impl Skill {
    fn of(level: Difficulty) -> Skill {
        let medium = Skill {
            view_dist: 15.0,
            fov_half: 35f32.to_radians(),
            flee_dist: 8.0,
            react: 0,
            aim_jitter: 0.0,
            memory: 0,
            lead: 0.0,
            thorough: false,
            scan: 0.0,
            sly: false,
            strafe: false,
            share: false,
            hide_picks: 40,
            search_picks: 12,
        };
        match level {
            Difficulty::Easy => Skill {
                view_dist: 11.0,
                fov_half: 25f32.to_radians(),
                flee_dist: 4.0,
                react: 12,
                aim_jitter: 0.15,
                hide_picks: 4,
                ..medium
            },
            Difficulty::Medium => medium,
            Difficulty::Hard => Skill {
                memory: 4 * TICK_HZ,
                lead: 0.7,
                thorough: true,
                scan: 0.6,
                sly: true,
                strafe: true,
                search_picks: 24,
                ..medium
            },
            Difficulty::Extreme => Skill {
                view_dist: 18.0,
                fov_half: 40f32.to_radians(),
                flee_dist: 10.0,
                memory: 8 * TICK_HZ,
                lead: 1.0,
                thorough: true,
                scan: 0.8,
                sly: true,
                strafe: true,
                share: true,
                hide_picks: 80,
                search_picks: 40,
                ..medium
            },
        }
    }
}

#[derive(Debug)]
pub(crate) struct Brain {
    level: Difficulty,
    skill: Skill,
    mind: Mind,
    path: Vec<Vec2>,
    last_pos: Vec2,
    stuck: u32,
    /// Shoot was held last tick. A single-shot weapon lets go for a tick
    /// before the next shot; an automatic one keeps holding.
    drew: bool,
    /// The hider a seeker has been watching, and for how many ticks.
    glimpse: Option<(PlayerId, u32)>,
    /// The last sighting of each rival the bot has had in its sights.
    seen: BTreeMap<PlayerId, Sighting>,
    /// Which way a strafing fighter steps: 1 to its right, -1 to its left.
    side: f32,
}

/// Where a bot last saw a rival, and its velocity then, per second.
#[derive(Copy, Clone, Debug)]
struct Sighting {
    pos: Vec2,
    vel: Vec2,
    at: Tick,
}

/// Faster than anyone runs, Swift and all: a jump this fast between
/// sightings was a respawn, not a run.
const MAX_RUN: f32 = 12.0;

/// Records seeing `a` at `now`. Velocity comes from a sighting a few ticks
/// before, smoothed, so one bump on a wall does not throw it.
fn spot(seen: &mut BTreeMap<PlayerId, Sighting>, a: &AvatarState, now: Tick) {
    let vel = match seen.get(&a.id) {
        Some(was) if was.at == now => return,
        Some(was) if (1..=4).contains(&was.at.until(now)) => {
            let secs = was.at.until(now) as f32 * DT;
            let run = (a.body.pos - was.pos) * (1.0 / secs);
            if run.length() > MAX_RUN {
                Vec2::ZERO
            } else {
                (was.vel + run) * 0.5
            }
        }
        _ => Vec2::ZERO,
    };
    seen.insert(
        a.id,
        Sighting {
            pos: a.body.pos,
            vel,
            at: now,
        },
    );
}

/// A seeker combing the ground around `near` for a hider it lost, until
/// `until`.
#[derive(Copy, Clone, Debug)]
struct Hunt {
    near: Vec2,
    until: Tick,
}

#[derive(Debug)]
enum Mind {
    /// Explores, remembering which regions it has stood in.
    Seeker {
        /// The tick it last stood in each region.
        visited: BTreeMap<usize, Tick>,
        chasing: Option<PlayerId>,
        boarding: Option<Board>,
        /// Off to eat between chases.
        snack: Option<usize>,
        hunt: Option<Hunt>,
    },
    Hider(Hide),
    /// In a combat mode: arms itself, then hunts its nearest rival.
    Fighter {
        visited: BTreeMap<usize, Tick>,
        errand: Option<Duty>,
        /// It has chosen to rush the pile or run from it.
        opened: bool,
    },
}

/// What a fighter is off to do when no rival is in its sights.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Duty {
    /// Back inside the safe zone.
    Shelter,
    /// Out of the arena's hazard.
    Escape,
    /// Away from the pile, to the wilds.
    Scatter,
    Drink,
    /// Eat at `world.food[i]`.
    Eat(usize),
    /// Take the weapon off `world.racks[i]`.
    Arm(usize),
}

/// A seeker on its way up to a hider out of jumping reach: walking to the
/// pad, then in the air steering for `target`, just inside the near edge of
/// what the hider stands on.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Board {
    pad: Vec2,
    target: Vec2,
    hider: Vec2,
}

/// How far inside the edge of the hider's surface a boarding seeker aims.
const LAND_INSET: f32 = 1.0;
/// The share of a throw's flat reach a boarding seeker counts on: it can't
/// cross a counter's face until it has risen past the top.
const LAND_REACH: f32 = 0.6;
/// How far past the edge of its surface a seeker steps to drop to a hider.
const STEP_OFF: f32 = RADIUS + 0.5;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Hide {
    /// No spot chosen yet.
    Choosing,
    /// Walking to cover or holding it.
    Covered,
    /// Running from a seeker it saw, until `until`.
    Fleeing { until: Tick },
    /// Off to fill a meter.
    Errand(Need),
    /// Off to thaw a frozen teammate.
    Rescue(PlayerId),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Need {
    Drink,
    /// The index of the food spot it is walking to.
    Eat(usize),
}

impl Brain {
    pub fn new(role: Role, mode: Mode, level: Difficulty) -> Brain {
        Brain {
            level,
            skill: Skill::of(level),
            mind: match role {
                _ if mode.combat() => Mind::Fighter {
                    visited: BTreeMap::new(),
                    errand: None,
                    opened: false,
                },
                Role::Seeker => Mind::Seeker {
                    visited: BTreeMap::new(),
                    chasing: None,
                    boarding: None,
                    snack: None,
                    hunt: None,
                },
                Role::Hider => Mind::Hider(Hide::Choosing),
            },
            path: Vec::new(),
            last_pos: Vec2::ZERO,
            stuck: 0,
            drew: false,
            glimpse: None,
            seen: BTreeMap::new(),
            side: 1.0,
        }
    }

    /// Tells `intel` whom this bot saw this tick, if it shares.
    pub fn tell(&self, s: &Senses, intel: &mut Intel) {
        if !self.skill.share {
            return;
        }
        let Some(mine) = side(s.mode, s.me.allegiance()) else {
            return;
        };
        for (&id, seen) in &self.seen {
            if seen.at == s.now {
                intel.insert((mine, id), (seen.pos, seen.at));
            }
        }
    }

    /// Starts over playing `role`, as cleverly as before.
    pub fn turn(&mut self, role: Role, mode: Mode) {
        *self = Brain::new(role, mode, self.level);
    }

    pub fn think(&mut self, s: &Senses, rng: &mut Rng) -> Input {
        // Straight down, onto ground known to be clear.
        if s.me.body.glide {
            return still(s.me.body.yaw);
        }
        let input = self.steer(s, rng);
        if self.skill.lead > 0.0 && s.arms.is_some() {
            for a in s.avatars.iter().filter(|a| hostile(s.mode, &s.me, a)) {
                if s.sees(a.body, self.skill.view_dist, None) {
                    spot(&mut self.seen, a, s.now);
                }
            }
        }
        let auto = s.arms.is_some_and(|a| a.weapon.spec().auto.is_some());
        let fleeing = matches!(self.mind, Mind::Fighter { .. }) && (doomed(s) || famished(s));
        let aim = if (self.drew && !auto) || fleeing {
            None
        } else {
            aim(s, input.yaw, &self.seen, self.skill.lead)
        };
        self.drew = aim.is_some();
        let strafing = self.skill.strafe && matches!(self.mind, Mind::Fighter { .. });
        let mut out = match aim {
            // Mid-chase a seeker is already turned on its mark. A hider
            // stops and turns to loose, and so does a fighter that does
            // not strafe.
            Some(yaw) if yaw != input.yaw && !strafing => Input {
                shoot: true,
                ..still(yaw)
            },
            Some(yaw) => Input {
                shoot: true,
                yaw,
                ..input
            },
            None => input,
        };
        let wobble = self.skill.aim_jitter;
        if out.shoot && wobble > 0.0 {
            out.yaw += rng.range(-wobble, wobble);
        }
        out
    }

    fn steer(&mut self, s: &Senses, rng: &mut Rng) -> Input {
        let me = s.me;
        let skill = self.skill;
        if me.status != Status::Active {
            return still(me.body.yaw);
        }
        if !self.path.is_empty() && me.body.pos.distance(self.last_pos) < 0.02 {
            self.stuck += 1;
        } else {
            self.stuck = 0;
        }
        if self.stuck > STUCK_TICKS {
            self.path.clear();
            self.stuck = 0;
        }
        self.last_pos = me.body.pos;
        match &mut self.mind {
            Mind::Seeker {
                visited,
                chasing,
                boarding,
                snack,
                hunt,
            } => {
                let Phase::Seeking { .. } = s.phase else {
                    return still(me.body.yaw);
                };
                if let Some(r) = region(s.world, me.body.pos) {
                    visited.insert(r, s.now);
                }
                if let Some(b) = *boarding {
                    if me.body.vy != 0.0 {
                        return toward(me.body.pos, b.target);
                    }
                    let landed_high = me.body.y > STEP_UP;
                    let gave_up = self.path.is_empty() && me.body.pos.distance(b.pad) > PAD_RADIUS;
                    if landed_high {
                        // The hider may be out of sight from up here; go to
                        // where it was.
                        *boarding = None;
                        *chasing = None;
                        self.path = vec![b.hider];
                    } else if gave_up {
                        *boarding = None;
                    } else {
                        return self.follow(me.body.pos, me.body.yaw);
                    }
                }
                let target = s
                    .avatars
                    .iter()
                    .filter(|a| a.role == Role::Hider && a.status.in_play())
                    .filter(|a| {
                        let fov = (*chasing != Some(a.id)).then_some(skill.fov_half);
                        s.sees(a.body, skill.view_dist, fov)
                    })
                    .min_by(|a, b| {
                        let (da, db) = (
                            a.body.pos.distance(me.body.pos),
                            b.body.pos.distance(me.body.pos),
                        );
                        da.total_cmp(&db)
                    });
                // A hider newly in view is chased only once it has been
                // watched for `react` ticks running.
                let target = match target {
                    Some(t) if *chasing != Some(t.id) && skill.react > 0 => {
                        let n = match self.glimpse {
                            Some((id, n)) if id == t.id => n + 1,
                            _ => 1,
                        };
                        self.glimpse = Some((t.id, n));
                        (n > skill.react).then_some(t)
                    }
                    t => {
                        self.glimpse = None;
                        t
                    }
                };
                if let Some(t) = target {
                    *snack = None;
                    *hunt = None;
                    spot(&mut self.seen, t, s.now);
                    let above = t.body.y - me.body.y;
                    if above > JUMP_APEX + JUMP_FOR {
                        if let Some((pad, target, path)) = board(s, t.body) {
                            *chasing = Some(t.id);
                            *boarding = Some(Board {
                                pad,
                                target,
                                hider: t.body.pos,
                            });
                            self.path = path;
                            return self.follow(me.body.pos, me.body.yaw);
                        }
                        // No pad throws far enough: walking at it only bumps
                        // its wall or bounces on pads, so keep searching.
                    } else {
                        *chasing = Some(t.id);
                        if -above >= CATCH_HEIGHT {
                            // Walking at a hider at the foot of a counter
                            // paces its lip forever; step off beside the
                            // hider instead, and once off, drop straight down.
                            self.path.clear();
                            return match standing_on(s.world, me.body) {
                                Some(top) => {
                                    toward(me.body.pos, top.shape.clear(t.body.pos, STEP_OFF))
                                }
                                None => still(yaw_toward(t.body.pos - me.body.pos)),
                            };
                        }
                        if let Some(round) = self.round_water(s, t.body.pos) {
                            return round;
                        }
                        self.path.clear();
                        if crosses_pad(s.world, me.body, t.body.pos)
                            && let Some(c) = s.nav.nearest_walkable(t.body.pos)
                            && let Some(mut path) = s.nav.path(me.body.pos, c)
                        {
                            // Straight at it would throw us over its head.
                            path.push(t.body.pos);
                            self.path = path;
                            return self.follow(me.body.pos, me.body.yaw);
                        }
                        let near = t.body.pos.distance(me.body.pos) < s.tuning.catch_dist;
                        let meet = intercept(s, t, self.seen.get(&t.id), skill.lead);
                        return Input {
                            jump: near && above > JUMP_FOR,
                            ..toward(me.body.pos, meet)
                        };
                    }
                }
                if let Some(id) = chasing.take() {
                    self.path.clear();
                    // Out of sight is not out of mind: head where it was
                    // going, then comb the cover around there.
                    if skill.memory > 0
                        && let Some(seen) = self.seen.get(&id)
                    {
                        let gone = seen.at.until(s.now) as f32 * DT;
                        let near = seen.pos + seen.vel * ((gone + 1.0).min(2.5) * skill.lead);
                        *hunt = Some(Hunt {
                            near,
                            until: seen.at.plus(skill.memory),
                        });
                        self.path = s
                            .nav
                            .nearest_walkable(near)
                            .and_then(|c| s.nav.path(me.body.pos, c))
                            .unwrap_or_default();
                    }
                }
                if hunt.is_some_and(|h| s.now >= h.until) {
                    *hunt = None;
                }
                if hunt.is_none()
                    && skill.share
                    && let Some((near, at)) = s.tip(skill.memory)
                {
                    // A teammate saw one: go and look.
                    *hunt = Some(Hunt {
                        near,
                        until: at.plus(skill.memory),
                    });
                    self.path = s
                        .nav
                        .nearest_walkable(near)
                        .and_then(|c| s.nav.path(me.body.pos, c))
                        .unwrap_or_default();
                }
                if let Some(h) = *hunt {
                    if self.path.is_empty() {
                        self.path = sweep(s, h.near, rng).unwrap_or_default();
                    }
                } else {
                    let hungry = hunger(s, *snack);
                    if hungry != *snack {
                        self.path = hungry
                            .and_then(|i| errand_path(s, Need::Eat(i)))
                            .unwrap_or_default();
                        *snack = hungry;
                    }
                    if self.path.is_empty() {
                        self.path = explore(s, visited, skill, rng).unwrap_or_default();
                    }
                }
            }
            Mind::Fighter {
                visited,
                errand,
                opened,
            } => {
                let pos = me.body.pos;
                let terms = s.mode.terms();
                if s.mode.held(s.phase) {
                    return still(me.body.yaw);
                }
                if let Some(r) = region(s.world, pos) {
                    visited.insert(r, s.now);
                }
                let water = s.vitals.map_or(1.0, |v| v.water);
                let outside = !s.zone.contains(me.body);
                let doomed = doomed(s);
                let parched = water < PARCHED || far_from_water(s, water) || famished(s) || doomed;
                if terms.pedestals && !*opened {
                    *opened = true;
                    if !rng.chance(RUSH) {
                        self.path = scatter(s, rng).unwrap_or_default();
                        *errand = Some(Duty::Scatter);
                    }
                }
                // An arena brawls with anyone in sight. With one life to
                // lose, a fighter takes on only rivals already in its range.
                let reach = |arms: Arms| match s.mode {
                    Mode::Arena => skill.view_dist,
                    _ => arms.weapon.spec().range(s.tuning).min(skill.view_dist),
                };
                if let Some(arms) = s.arms
                    && !outside
                    && !parched
                    && let Some(t) = s
                        .avatars
                        .iter()
                        .filter(|a| a.status == Status::Active && hostile(s.mode, &me, a))
                        .filter(|a| s.sees(a.body, reach(arms), None))
                        .min_by(|a, b| {
                            a.body
                                .pos
                                .distance(pos)
                                .total_cmp(&b.body.pos.distance(pos))
                        })
                {
                    *errand = None;
                    let range = arms.weapon.spec().range(s.tuning);
                    let face = yaw_toward(t.body.pos - pos);
                    if t.body.pos.distance(pos) > range * 0.7 {
                        if let Some(round) = self.round_water(s, t.body.pos) {
                            return round;
                        }
                        self.path.clear();
                        return toward(pos, t.body.pos);
                    }
                    self.path.clear();
                    if !skill.strafe {
                        return still(face);
                    }
                    // Sidestep, now and then the other way, and never
                    // into a wall.
                    if rng.chance(1.0 / TICK_HZ as f32) {
                        self.side = -self.side;
                    }
                    let step = pos + right(face) * self.side;
                    if !s.nav.cell(step).is_some_and(|c| s.nav.walkable(c)) {
                        self.side = -self.side;
                    }
                    return Input {
                        mv: Vec2::new(0.0, self.side),
                        ..still(face)
                    };
                }
                let drinking = *errand == Some(Duty::Drink) && water < QUENCHED;
                let scattering = *errand == Some(Duty::Scatter) && !self.path.is_empty();
                let eating = match *errand {
                    Some(Duty::Eat(i)) => Some(i),
                    _ => None,
                };
                let stocked = |i: usize| i < MAX_RACKS && s.racks & (1u8 << i) != 0;
                let wanted = if doomed {
                    Some(Duty::Escape)
                } else if outside {
                    Some(Duty::Shelter)
                } else if scattering {
                    Some(Duty::Scatter)
                } else if (drinking || thirsty(s, water)) && errand_goal(s, Need::Drink).is_some() {
                    Some(Duty::Drink)
                } else if let Some(i) = hunger(s, eating) {
                    Some(Duty::Eat(i))
                } else if s.arms.is_none() {
                    s.world
                        .racks
                        .iter()
                        .enumerate()
                        .filter(|(i, r)| stocked(*i) && !s.perilous(ground(r.at)))
                        .min_by(|a, b| {
                            let d = |r: &crate::world::Rack| ground(r.at).distance(pos);
                            d(a.1).total_cmp(&d(b.1))
                        })
                        .map(|(i, _)| Duty::Arm(i))
                } else {
                    None
                };
                let lost = self.path.is_empty()
                    && match wanted {
                        Some(Duty::Escape) => true,
                        Some(Duty::Drink) => !s.world.by_water(pos, me.body.y),
                        _ => false,
                    };
                if wanted != *errand || lost {
                    self.path = match wanted {
                        Some(Duty::Shelter) => s
                            .nav
                            .nearest_walkable(s.zone.center)
                            .and_then(|c| s.nav.path(pos, c)),
                        Some(Duty::Escape) => escape(s, rng),
                        Some(Duty::Drink) => errand_path(s, Need::Drink),
                        Some(Duty::Eat(i)) => errand_path(s, Need::Eat(i)),
                        Some(Duty::Arm(i)) => s.world.racks.get(i).and_then(|r| {
                            let at = ground(r.at);
                            let c = s.nav.nearest_walkable(at)?;
                            let mut path = s.nav.path(pos, c)?;
                            path.push(at);
                            Some(path)
                        }),
                        Some(Duty::Scatter) | None => None,
                    }
                    .unwrap_or_default();
                    *errand = wanted;
                }
                if self.path.is_empty() && errand.is_none() {
                    let tip = s.tip(skill.memory).filter(|_| skill.share);
                    self.path = match tip {
                        Some((near, _)) => s
                            .nav
                            .nearest_walkable(near)
                            .and_then(|c| s.nav.path(pos, c)),
                        None => explore(s, visited, Skill::of(Difficulty::Medium), rng),
                    }
                    .unwrap_or_default();
                }
            }
            Mind::Hider(hide) => {
                let nearest = |a: &&AvatarState, b: &&AvatarState| {
                    let (da, db) = (
                        a.body.pos.distance(me.body.pos),
                        b.body.pos.distance(me.body.pos),
                    );
                    da.total_cmp(&db)
                };
                let seekers = s.avatars.iter().filter(|a| a.role == Role::Seeker);
                let seeker = seekers.clone().min_by(nearest);
                let parched = s.vitals.is_some_and(|v| v.water < PARCHED);
                // A sly hider also slips off from a seeker it sees farther
                // out that is heading its way.
                let coming = |k: &AvatarState| {
                    let to_me = (me.body.pos - k.body.pos).normalize_or_zero();
                    skill.sly
                        && facing(k.body.yaw).dot(to_me) > 0.7
                        && s.sees(k.body, skill.view_dist, None)
                };
                let threat = seekers
                    .clone()
                    .filter(|_| matches!(s.phase, Phase::Seeking { .. }) && !parched)
                    .filter(|k| {
                        k.status == Status::Active
                            && (s.sees(k.body, skill.flee_dist, None) || coming(k))
                    })
                    .min_by(nearest);
                let guarded = |f: &AvatarState| {
                    skill.sly
                        && seekers.clone().any(|k| {
                            k.status == Status::Active
                                && k.body.pos.distance(f.body.pos) < skill.flee_dist
                                && s.sees(k.body, skill.view_dist, None)
                        })
                };
                let frozen = s
                    .avatars
                    .iter()
                    .filter(|a| a.status == Status::Frozen)
                    .filter(|a| a.body.pos.distance(me.body.pos) < RESCUE_DIST)
                    .filter(|a| !guarded(a))
                    .min_by(nearest);
                match (*hide, threat) {
                    (Hide::Fleeing { until }, _) if s.now < until && !self.path.is_empty() => {}
                    (_, Some(k)) => {
                        self.path = flee(s, k.body, skill.sly, rng).unwrap_or_default();
                        *hide = Hide::Fleeing {
                            until: s.now.plus(20),
                        };
                    }
                    (_, None) => match (*hide, need(s, *hide)) {
                        (Hide::Errand(was), Some(now))
                            if was == now
                                && (now != Need::Drink
                                    || !self.path.is_empty()
                                    || s.world.by_water(me.body.pos, me.body.y)) => {}
                        (_, Some(now)) => {
                            self.path = errand_path(s, now).unwrap_or_default();
                            *hide = Hide::Errand(now);
                        }
                        (Hide::Rescue(was), None) if frozen.is_some_and(|f| f.id == was) => {}
                        (_, None) if let Some(f) = frozen => {
                            self.path = rescue(s, f.body.pos).unwrap_or_default();
                            *hide = Hide::Rescue(f.id);
                        }
                        (Hide::Rescue(_), None) => *hide = Hide::Choosing,
                        (Hide::Choosing | Hide::Errand(_), None) => {
                            let from = seeker.map_or(me.body.pos, |k| k.body.pos);
                            self.path = cover(s, from, skill, rng).unwrap_or_default();
                            *hide = Hide::Covered;
                        }
                        (Hide::Fleeing { .. }, None) => *hide = Hide::Covered,
                        (Hide::Covered, None) => {
                            let safe = s.safe;
                            if self.path.is_empty() && !safe.contains(me.body) {
                                *hide = Hide::Choosing;
                            }
                        }
                    },
                }
            }
        }
        let eating = match self.mind {
            Mind::Hider(Hide::Errand(Need::Eat(i))) => Some(i),
            Mind::Seeker { snack, .. } => snack,
            Mind::Fighter {
                errand: Some(Duty::Eat(i)),
                ..
            } => Some(i),
            Mind::Hider(_) | Mind::Fighter { .. } => None,
        };
        if let Some(i) = eating
            && s.world
                .food
                .get(i)
                .is_some_and(|f| ground(f.at).distance(me.body.pos) < FOOD_REACH / 2.0)
        {
            return still(me.body.yaw);
        }
        let walk = self.follow(me.body.pos, me.body.yaw);
        match self.mind {
            Mind::Seeker {
                chasing: None,
                boarding: None,
                ..
            } if skill.scan > 0.0 => glance(walk, s.now, skill.scan),
            _ => walk,
        }
    }

    /// The next step on a path to `to` when water lies straight ahead of a
    /// bot that keeps out of it. The path under way serves while it still
    /// ends near `to`.
    fn round_water(&mut self, s: &Senses, to: Vec2) -> Option<Input> {
        let me = s.me;
        let swims = costume(s.world.kind, s.mode, me.role, me.id) == Costume::Crocodile;
        if swims || !crosses_water(s.world, me.body.pos, to) {
            return None;
        }
        if self.path.last().is_none_or(|end| end.distance(to) > STALE) {
            let goal = s.nav.nearest_walkable(to)?;
            self.path = s.nav.path(me.body.pos, goal)?;
        }
        (!self.path.is_empty()).then(|| self.follow(me.body.pos, me.body.yaw))
    }

    fn follow(&mut self, pos: Vec2, yaw: f32) -> Input {
        while self
            .path
            .first()
            .is_some_and(|w| w.distance(pos) < WAYPOINT_REACHED)
        {
            self.path.remove(0);
        }
        match self.path.first() {
            Some(&w) => toward(pos, w),
            None => still(yaw),
        }
    }
}

/// The yaw to fire along this tick, if a bot free to move with a weapon
/// has a mark. A seeker shoots along `yaw`, the way it is heading, at a
/// hider in play out of hand's reach, since catching by hand costs nothing.
/// A hider turns on an active seeker in reach, never a teammate. In a
/// combat mode, once the seek is on, anyone turns on any active rival.
/// Turning on a mark, it leads it by `lead` of the way the mark will run
/// while the shot flies, going by what it has `seen` of it this tick.
fn aim(s: &Senses, yaw: f32, seen: &BTreeMap<PlayerId, Sighting>, lead: f32) -> Option<f32> {
    let me = s.me;
    let arms = s.arms?;
    mobility(
        s.mode,
        s.phase,
        me.role,
        me.status,
        Costume::Person,
        None,
        s.tuning,
    )?;
    let hits =
        |yaw: f32, at: Body| shot_hits(Body { yaw, ..me.body }, arms.weapon, at, s.world, s.tuning);
    let flight = arms.weapon.spec().speed;
    let mark = |a: &AvatarState| -> (f32, Body) {
        let body = match seen.get(&a.id) {
            Some(v) if lead > 0.0 && v.at == s.now && flight > 0.0 => {
                let secs = a.body.pos.distance(me.body.pos) / flight;
                Body {
                    pos: a.body.pos + v.vel * (secs * lead),
                    ..a.body
                }
            }
            _ => a.body,
        };
        (yaw_toward(body.pos - me.body.pos), body)
    };
    if s.mode.combat() {
        if !matches!(s.phase, Phase::Seeking { .. }) {
            return None;
        }
        return s
            .avatars
            .iter()
            .filter(|a| a.status == Status::Active && hostile(s.mode, &me, a))
            .map(mark)
            .find(|(yaw, at)| hits(*yaw, *at))
            .map(|(yaw, _)| yaw);
    }
    match me.role {
        Role::Seeker => s
            .avatars
            .iter()
            .filter(|a| a.role == Role::Hider && a.status.in_play())
            .any(|a| {
                hits(yaw, a.body) && !can_catch(Body { yaw, ..me.body }, a.body, s.world, s.tuning)
            })
            .then_some(yaw),
        Role::Hider => s
            .avatars
            .iter()
            .filter(|a| a.role == Role::Seeker && a.status == Status::Active)
            .map(mark)
            .find(|(yaw, at)| hits(*yaw, *at))
            .map(|(yaw, _)| yaw),
    }
}

/// Whether the arena's hazard will take the brain where it stands.
fn doomed(s: &Senses) -> bool {
    s.peril.is_some_and(|h| h.covers(s.world, s.me.body))
}

/// Whether the brain is close to starving, where hunger kills.
fn famished(s: &Senses) -> bool {
    s.mode.terms().starves && s.vitals.is_some_and(|v| v.food < FAMISHED)
}

/// Ticks for one look left and right.
const SCAN_TICKS: u32 = 2 * TICK_HZ;

/// `walk` looking up to `scan` radians either side of the way it goes, the
/// look swinging with `now`, and still going the same way.
fn glance(walk: Input, now: Tick, scan: f32) -> Input {
    if walk.mv == Vec2::ZERO {
        return walk;
    }
    let phase = (now.0 % SCAN_TICKS) as f32 / SCAN_TICKS as f32;
    let yaw = walk.yaw + scan * (phase * std::f32::consts::TAU).sin();
    let way = facing(walk.yaw) * walk.mv.x + right(walk.yaw) * walk.mv.y;
    Input {
        yaw,
        mv: Vec2::new(way.dot(facing(yaw)), way.dot(right(yaw))),
        ..walk
    }
}

fn still(yaw: f32) -> Input {
    Input {
        tick: Tick(0),
        mv: Vec2::ZERO,
        yaw,
        jump: false,
        shoot: false,
    }
}

fn toward(from: Vec2, to: Vec2) -> Input {
    Input {
        tick: Tick(0),
        mv: Vec2::new(1.0, 0.0),
        yaw: yaw_toward(to - from),
        jump: false,
        shoot: false,
    }
}

/// A pad at our level whose throw lands on a surface at `target`'s height,
/// the landing nearest the hider, where to steer in the air, and a path
/// onto the pad.
///
/// Steering at the hider itself carries a seeker along a counter's face
/// rather than over it when the hider is far down the counter, and a pad
/// too far from any surface at that height lands it back on the floor.
/// Either way it boarded again forever. Aiming just inside the nearest edge
/// of a surface in reach lands it on top, and from there it walks.
fn board(s: &Senses, target: Body) -> Option<(Vec2, Vec2, Vec<Vec2>)> {
    let me = s.me.body;
    let pace = s.tuning.speed(s.me.role);
    let tops: Vec<&Solid> = s
        .world
        .solids
        .iter()
        .filter(|o| (o.height - target.y).abs() <= STEP_UP && roomy(o))
        .collect();
    let (pad, landing) = s
        .world
        .pads
        .iter()
        .filter(|d| (d.y - me.y).abs() <= STEP_UP)
        .filter_map(|d| {
            let reach = LAND_REACH * pace * airtime(d.boost, target.y + JUMP_FOR - d.y)?;
            let landing = tops
                .iter()
                .map(|o| {
                    let edge = o.shape.closest(d.center);
                    edge + (edge - d.center).normalize_or_zero() * LAND_INSET
                })
                .filter(|l| l.distance(d.center) <= reach)
                .min_by(|a, b| a.distance(target.pos).total_cmp(&b.distance(target.pos)))?;
            Some((d, landing))
        })
        .min_by(|a, b| {
            let cost = |(d, l): &(&crate::world::Pad, Vec2)| {
                l.distance(target.pos) + d.center.distance(me.pos)
            };
            cost(a).total_cmp(&cost(b))
        })?;
    let near = s.nav.nearest_walkable(pad.center)?;
    let mut path = s.nav.path(me.pos, near)?;
    path.push(pad.center);
    Some((pad.center, landing, path))
}

/// Whether an avatar fits on top of `o`, unlike a door seam or a handle.
fn roomy(o: &Solid) -> bool {
    let b = o.shape.bounds();
    (b.max.x - b.min.x).min(b.max.y - b.min.y) >= 2.0 * RADIUS
}

/// Seconds from leaving the ground at `vy` until falling back through
/// `rise` above it, or `None` if the throw never gets that high.
fn airtime(vy: f32, rise: f32) -> Option<f32> {
    let disc = vy * vy - 2.0 * GRAVITY * rise;
    (disc >= 0.0).then(|| (vy + disc.sqrt()) / GRAVITY)
}

/// Whether walking straight from `body` to `to` steps on a pad at its level.
fn crosses_pad(world: &World, body: Body, to: Vec2) -> bool {
    let d = to - body.pos;
    let len2 = d.dot(d);
    world
        .pads
        .iter()
        .filter(|p| (p.y - body.y).abs() <= STEP_UP)
        .any(|p| {
            let t = if len2 > 0.0 {
                ((p.center - body.pos).dot(d) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (body.pos + d * t).distance(p.center) < p.radius + RADIUS
        })
}

/// Whether the straight way from `from` to `to` goes over water.
fn crosses_water(world: &World, from: Vec2, to: Vec2) -> bool {
    world.pools().any(|w| {
        w.line_span(from, to - from)
            .is_some_and(|(enter, exit)| enter < 1.0 && exit > 0.0)
    })
}

/// The solid whose top `body` stands on, if not the ground.
fn standing_on(world: &World, body: Body) -> Option<&Solid> {
    world
        .solids_near(body.pos)
        .filter(|o| o.shape.distance(body.pos) < RADIUS && (o.height - body.y).abs() <= STEP_UP)
        .max_by(|a, b| a.height.total_cmp(&b.height))
}

/// Which `REGION`-wide square of `world` holds `p`, numbered row by row.
fn region(world: &World, p: Vec2) -> Option<usize> {
    let b = world.bounds;
    let cols = ((b.max.x - b.min.x) / REGION).ceil() as i32;
    let rows = ((b.max.y - b.min.y) / REGION).ceil() as i32;
    let x = ((p.x - b.min.x) / REGION).floor() as i32;
    let y = ((p.y - b.min.y) / REGION).floor() as i32;
    (x >= 0 && y >= 0 && x < cols && y < rows).then(|| (y * cols + x) as usize)
}

/// Where to run to meet `t`. With `lead` 0, straight at it. Otherwise on
/// a constant bearing: match `lead` of its sideways run and spend the rest
/// of our pace closing, so a hider crossing in front is cut off and one
/// running straight away is chased straight. Close in, straight at it,
/// since a catch needs it in front of us.
fn intercept(s: &Senses, t: &AvatarState, seen: Option<&Sighting>, lead: f32) -> Vec2 {
    let me = s.me.body.pos;
    let to = t.body.pos - me;
    let dist = to.length();
    let Some(seen) = seen else {
        return t.body.pos;
    };
    if lead <= 0.0 || dist < s.tuning.catch_dist * 1.5 {
        return t.body.pos;
    }
    let along = to * (1.0 / dist);
    let side = (seen.vel - along * seen.vel.dot(along)) * lead;
    let pace = s.tuning.speed(s.me.role);
    let left = pace * pace - side.dot(side);
    if left <= 0.0 {
        return t.body.pos;
    }
    let heading = side + along * left.sqrt();
    let aim = me + heading * (dist / pace);
    match s.nav.cell(me + heading.normalize_or_zero() * 1.0) {
        Some(c) if s.nav.walkable(c) => aim,
        _ => t.body.pos,
    }
}

/// How far around a lost hider's likely spot a seeker combs.
const SWEEP: f32 = 8.0;

/// A path to a covered cell near `near`, where a lost hider may have ducked.
fn sweep(s: &Senses, near: Vec2, rng: &mut Rng) -> Option<Vec<Vec2>> {
    let me = s.me.body.pos;
    let mut best: Option<(f32, usize)> = None;
    for _ in 0..12 {
        let p = near + Vec2::new(rng.range(-SWEEP, SWEEP), rng.range(-SWEEP, SWEEP));
        let Some(c) = s.nav.cell(p).filter(|&c| s.nav.walkable(c)) else {
            continue;
        };
        let at = s.nav.center(c);
        if at.distance(me) < 2.0 {
            continue;
        }
        let score = s.nav.cover(c, 2) as f32 - at.distance(near) * 0.3;
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, c));
        }
    }
    s.nav.path(me, best?.1)
}

/// Seconds away after which a region counts as unsearched.
const STALE_SECS: u32 = 30;

/// A path to a reachable cell, preferring regions not yet visited. A
/// thorough searcher prefers the regions it has been away from longest,
/// covered cells where hiders tuck in, and ground no other seeker is on.
fn explore(
    s: &Senses,
    visited: &BTreeMap<usize, Tick>,
    skill: Skill,
    rng: &mut Rng,
) -> Option<Vec<Vec2>> {
    let me = s.me;
    let thorough = skill.thorough;
    let mut best: Option<(f32, usize)> = None;
    for _ in 0..skill.search_picks {
        let c = s.nav.random_reachable(rng)?;
        let at = s.nav.center(c);
        let last = region(s.world, at).and_then(|r| visited.get(&r));
        let near = at.distance(me.body.pos) * 0.5;
        let score = if thorough {
            let away = last.map_or(STALE_SECS, |t| t.until(s.now) / TICK_HZ);
            let crowded = s.avatars.iter().any(|a| {
                a.id != me.id && a.role == me.role && a.body.pos.distance(at) < 2.0 * REGION
            });
            away.min(STALE_SECS) as f32 * 3.0 + s.nav.cover(c, 2) as f32 * 4.0
                - near
                - if crowded { 60.0 } else { 0.0 }
        } else {
            (if last.is_none() { 100.0 } else { 0.0 }) - near
        };
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, c));
        }
    }
    s.nav.path(me.body.pos, best?.1)
}

/// Whether it is time to head for water: soon enough to get there, on a
/// winding way and an empty stomach, before the meter runs out, and well
/// before where a flood can close every bank.
fn thirsty(s: &Senses, water: f32) -> bool {
    let low = if s.mode.terms().trials { WARY } else { THIRSTY };
    water < low || far_from_water(s, water)
}

/// Whether the nearest water is so far that it is time to go: any later,
/// on a winding way and an empty stomach, the meter could run out first.
fn far_from_water(s: &Senses, water: f32) -> bool {
    if water >= WALK_FOR_WATER {
        return false;
    }
    let pace = s.tuning.speed(s.me.role) * HUNGRY_PACE / WINDING;
    let left = (water - PARCHED) * WATER_SECS as f32;
    errand_goal(s, Need::Drink).is_some_and(|p| p.distance(s.me.body.pos) > left * pace)
}

/// What a hider should fetch now, if anything. An errand under way lasts
/// until its meter is full or its food is gone.
fn need(s: &Senses, hide: Hide) -> Option<Need> {
    let v = s.vitals?;
    let drinking = hide == Hide::Errand(Need::Drink);
    if !s.world.springs.is_empty() && (thirsty(s, v.water) || drinking && v.water < QUENCHED) {
        return Some(Need::Drink);
    }
    let eating = match hide {
        Hide::Errand(Need::Eat(i)) => Some(i),
        _ => None,
    };
    hunger(s, eating).map(Need::Eat)
}

/// The food spot to eat at now, if any: the one under way while it is
/// ripe and safe, else the nearest ripe one inside the zone once hungry.
/// Food the zone has closed past is left alone: the walk out and back
/// can outlast the danger. So is food the arena's hazard will take.
fn hunger(s: &Senses, eating: Option<usize>) -> Option<usize> {
    let v = s.vitals?;
    let edible = |i: usize| {
        ripe(s, i)
            && s.world.food.get(i).is_some_and(|f| {
                s.zone.covers(ground(f.at), FOOD_REACH) && !s.perilous(ground(f.at))
            })
    };
    if let Some(i) = eating
        && edible(i)
    {
        return Some(i);
    }
    let appetite = if s.mode.terms().starves {
        WARY
    } else {
        PECKISH
    };
    if v.food >= appetite {
        return None;
    }
    let me = s.me.body.pos;
    (0..s.world.food.len().min(MAX_FOOD))
        .filter(|&i| edible(i))
        .min_by(|&a, &b| {
            let d = |i: usize| ground(s.world.food[i].at).distance(me);
            d(a).total_cmp(&d(b))
        })
}

fn ripe(s: &Senses, i: usize) -> bool {
    i < MAX_FOOD && s.food & (1u64 << i) != 0
}

fn ground(p: crate::geom::Vec3) -> Vec2 {
    Vec2::new(p.x, p.z)
}

/// How far from water a bot stops to drink: clear of the bank, and in reach
/// even where `Brain::follow` stops short.
const BANK: f32 = DRINK_REACH - WAYPOINT_REACHED - 0.1;
/// Above this a bot need not think of water however far it is.
const WALK_FOR_WATER: f32 = 0.8;
/// A walk is this much longer than the straight way there.
const WINDING: f32 = 1.4;
/// Open water is drunk from only this far inside the zone, which closes
/// more slowly than a bot comes and goes.
const ZONE_ROOM: f32 = 12.0;
/// A path round water that ends farther than this from its goal is stale.
const STALE: f32 = 1.5;

/// Where `need` is met: the nearest water the arena's hazard will leave
/// alone, on the bank of a spring or of open water it can walk to well
/// inside the zone, or the food spot.
fn errand_goal(s: &Senses, need: Need) -> Option<Vec2> {
    let me = s.me.body.pos;
    match need {
        Need::Drink => {
            let nearer = |a: &Vec2, b: &Vec2| a.distance(me).total_cmp(&b.distance(me));
            let spring = s
                .world
                .springs
                .iter()
                .map(|w| {
                    let pool = Footprint::Circle {
                        center: w.center,
                        radius: w.radius,
                    };
                    bank(&pool, me)
                })
                .filter(|&c| !s.perilous(c))
                .min_by(nearer);
            let mut shores: Vec<Vec2> = s
                .world
                .water
                .iter()
                .map(|w| bank(w, me))
                .filter(|p| spring.is_none_or(|c| p.distance(me) < c.distance(me)))
                .filter(|&p| s.zone.covers(p, ZONE_ROOM) && !s.perilous(p))
                .collect();
            shores.sort_by(nearer);
            shores.into_iter().find(|&p| s.nav.in_largest(p)).or(spring)
        }
        Need::Eat(i) => Some(ground(s.world.food.get(i)?.at)),
    }
}

/// Where on the bank of `pool` to drink: the spot nearest `p`.
fn bank(pool: &Footprint, p: Vec2) -> Vec2 {
    pool.clear(p.lerp(pool.closest(p), 0.999), BANK)
}

/// A path to the nearest bank, or onto the food spot.
fn errand_path(s: &Senses, need: Need) -> Option<Vec<Vec2>> {
    let goal = errand_goal(s, need)?;
    let mut path = s.nav.path(s.me.body.pos, s.nav.nearest_walkable(goal)?)?;
    path.push(goal);
    Some(path)
}

/// A path to the nearest sampled cell inside the zone that the arena's
/// hazard will not reach.
fn escape(s: &Senses, rng: &mut Rng) -> Option<Vec<Vec2>> {
    let me = s.me.body.pos;
    let mut best: Option<(f32, usize)> = None;
    for _ in 0..60 {
        let c = s.nav.random_reachable(rng)?;
        let at = s.nav.center(c);
        if s.perilous(at) || !s.zone.covers(at, 0.0) {
            continue;
        }
        let far = at.distance(me);
        if best.is_none_or(|(b, _)| far < b) {
            best = Some((far, c));
        }
    }
    s.nav.path(me, best?.1)
}

/// A path out from the pile to the wilds: to the sampled cell farthest
/// out along the way this bot already stands from the middle.
fn scatter(s: &Senses, rng: &mut Rng) -> Option<Vec<Vec2>> {
    let me = s.me.body.pos;
    let middle = s.world.bounds.center();
    let half = (s.world.bounds.max - s.world.bounds.min) * 0.5;
    let out = (me - middle).normalize_or_zero();
    let mut best: Option<(f32, usize)> = None;
    for _ in 0..40 {
        let c = s.nav.random_reachable(rng)?;
        let at = s.nav.center(c);
        let along = (at - middle).dot(out);
        if along < SCATTER * half.x.min(half.y) || s.perilous(at) {
            continue;
        }
        if best.is_none_or(|(b, _)| along > b) {
            best = Some((along, c));
        }
    }
    s.nav.path(me, best?.1)
}

/// A path to a frozen teammate at `at`, ending on it.
fn rescue(s: &Senses, at: Vec2) -> Option<Vec<Vec2>> {
    let mut path = s.nav.path(s.me.body.pos, s.nav.nearest_walkable(at)?)?;
    path.push(at);
    Some(path)
}

/// A path to a cell inside the final zone, surrounded by solids and far
/// from `seeker`, preferring cells it can reach before hiding ends. A sly
/// hider also shuns cells open to view from many places.
fn cover(s: &Senses, seeker: Vec2, skill: Skill, rng: &mut Rng) -> Option<Vec<Vec2>> {
    let left = match s.phase {
        Phase::Hiding { until } => s.now.until(until),
        _ => 0,
    };
    let reach = (left as f32 * s.tuning.hider_speed * DT * 0.6).max(3.0);
    let safe = s.safe;
    let watch: Vec<Body> = if skill.sly {
        (0..8)
            .filter_map(|_| s.nav.random_reachable(rng))
            .map(|c| on_ground(s.nav.center(c)))
            .collect()
    } else {
        Vec::new()
    };
    let mut best: Option<(f32, usize)> = None;
    for _ in 0..skill.hide_picks {
        let c = s.nav.random_reachable(rng)?;
        let at = s.nav.center(c);
        if !safe.contains(on_ground(at)) {
            continue;
        }
        let far = at.distance(s.me.body.pos);
        let late = if far > reach { 100.0 + far } else { 0.0 };
        let seen_from = watch
            .iter()
            .filter(|w| in_sight(**w, on_ground(at), s.world))
            .count();
        let score =
            s.nav.cover(c, 2) as f32 + at.distance(seeker) * 0.3 - late - seen_from as f32 * 3.0;
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, c));
        }
    }
    s.nav.path(s.me.body.pos, best?.1)
}

/// A body standing on the ground at `pos`.
fn on_ground(pos: Vec2) -> Body {
    Body {
        pos,
        ..Body::default()
    }
}

/// A path to the sampled cell farthest from `seeker` that does not lie
/// past it. A `sly` hider would rather reach a cell out of the seeker's
/// sight, and soon.
fn flee(s: &Senses, seeker: Body, sly: bool, rng: &mut Rng) -> Option<Vec<Vec2>> {
    let me = s.me.body.pos;
    let away = (me - seeker.pos).normalize_or_zero();
    let mut best: Option<(f32, usize)> = None;
    for _ in 0..30 {
        let c = s.nav.random_reachable(rng)?;
        let at = s.nav.center(c);
        if (at - me).dot(away) < 0.0 || !s.zone.contains(on_ground(at)) {
            continue;
        }
        let score = if sly {
            let hidden = !in_sight(seeker, on_ground(at), s.world);
            at.distance(seeker.pos) * 0.5 - at.distance(me) * 0.5 + if hidden { 25.0 } else { 0.0 }
        } else {
            at.distance(seeker.pos)
        };
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, c));
        }
    }
    s.nav.path(me, best?.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::District;
    use crate::model::SceneKind;
    use crate::physics;
    use crate::rules::SEEKER_SPEED;
    use crate::weapon::Weapon;

    const NO_INTEL: &Intel = &BTreeMap::new();

    fn avatar(id: u32, role: Role, pos: Vec2) -> AvatarState {
        AvatarState {
            id: PlayerId(id),
            body: Body {
                pos,
                ..Body::default()
            },
            role,
            status: Status::Active,
            armed: None,
            district: None,
            busy: None,
        }
    }

    /// What a bot sees at tick `now` of a long seek on an open map.
    fn senses<'a>(
        me: AvatarState,
        avatars: &'a [AvatarState],
        world: &'a World,
        nav: &'a NavGrid,
        now: u32,
    ) -> Senses<'a> {
        Senses {
            me,
            now: Tick(now),
            phase: Phase::Seeking {
                until: Tick(10_000),
            },
            avatars,
            world,
            nav,
            zone: Zone::EVERYWHERE,
            safe: crate::rules::zone(world, 1.0),
            racks: 0,
            peril: None,
            mode: Mode::Classic,
            vitals: Some(Vitals::FULL),
            food: 0,
            tuning: Tuning::default(),
            arms: None,
            intel: NO_INTEL,
        }
    }

    /// The first tick, within 30, that a still seeker at `level` gives chase
    /// to a still hider `dist` straight ahead.
    fn notices(level: Difficulty, dist: f32) -> Option<u32> {
        let world = World::open(SceneKind::Park);
        let nav = NavGrid::new(&world);
        let hider = avatar(2, Role::Hider, Vec2::new(0.0, dist));
        let seeker = facing_toward(avatar(1, Role::Seeker, Vec2::ZERO), hider);
        let avatars = [seeker, hider];
        let mut brain = Brain::new(Role::Seeker, Mode::Classic, level);
        let mut rng = Rng::new(1);
        (0..30).find(|&t| {
            brain.think(&senses(seeker, &avatars, &world, &nav, t), &mut rng);
            matches!(
                brain.mind,
                Mind::Seeker {
                    chasing: Some(_),
                    ..
                }
            )
        })
    }

    #[test]
    fn an_easy_seeker_bot_sees_less_far_and_chases_late() {
        assert_eq!(notices(Difficulty::Medium, 13.0), Some(0));
        assert_eq!(notices(Difficulty::Easy, 13.0), None, "beyond its sight");
        assert_eq!(notices(Difficulty::Medium, 6.0), Some(0));
        assert_eq!(notices(Difficulty::Easy, 6.0), Some(12), "a beat late");
    }

    #[test]
    fn an_easy_bot_shoots_a_little_wide_and_a_medium_one_dead_on() {
        let world = World::open(SceneKind::Park);
        let nav = NavGrid::new(&world);
        let seeker = avatar(2, Role::Seeker, Vec2::new(3.0, 6.0));
        let hider = avatar(1, Role::Hider, Vec2::ZERO);
        let avatars = [hider, seeker];
        let true_yaw = yaw_toward(seeker.body.pos - hider.body.pos);
        let miss = |level| {
            let mut brain = Brain::new(Role::Hider, Mode::Classic, level);
            let s = Senses {
                arms: Some(Arms::full(Weapon::Bow)),
                ..senses(hider, &avatars, &world, &nav, 0)
            };
            let input = brain.think(&s, &mut Rng::new(3));
            assert!(input.shoot, "{level:?} shoots");
            (input.yaw - true_yaw).abs()
        };
        assert_eq!(miss(Difficulty::Medium), 0.0);
        let easy = miss(Difficulty::Easy);
        assert!(easy > 0.0 && easy <= 0.15, "off by {easy}");
    }

    /// Runs a bot seeker at `level` after a hider walking `route` at hider
    /// speed, then standing at its end. The tick of the catch, if any.
    fn pursue(
        level: Difficulty,
        world: &World,
        seeker_at: Vec2,
        route: &[Vec2],
        ticks: u32,
        seed: u64,
    ) -> Option<u32> {
        let nav = NavGrid::new(world);
        let mut rng = Rng::new(seed);
        let mut brain = Brain::new(Role::Seeker, Mode::Classic, level);
        let mut hider = avatar(2, Role::Hider, route[0]);
        let mut seeker = facing_toward(avatar(1, Role::Seeker, seeker_at), hider);
        let mut leg = 1;
        let step = crate::rules::HIDER_SPEED * DT;
        (0..ticks).find(|&t| {
            if let Some(&to) = route.get(leg) {
                let d = to - hider.body.pos;
                if d.length() <= step {
                    hider.body.pos = to;
                    leg += 1;
                } else {
                    hider.body.pos = hider.body.pos + d.normalize_or_zero() * step;
                }
            }
            let avatars = [seeker, hider];
            let input = brain
                .think(&senses(seeker, &avatars, world, &nav, t), &mut rng)
                .clamped();
            seeker.body = physics::step(
                seeker.body,
                &input,
                physics::Stride::walk(SEEKER_SPEED),
                world,
            );
            can_catch(seeker.body, hider.body, world, Tuning::default())
        })
    }

    #[test]
    fn a_hard_seeker_bot_follows_a_hider_who_ducks_behind_a_wall() {
        let mut world = World::open(SceneKind::Park);
        let block = crate::geom::Aabb2 {
            min: Vec2::new(-2.0, 10.0),
            max: Vec2::new(14.0, 13.0),
        };
        world.solids.push(crate::world::Solid::ground(
            crate::geom::Footprint::Aabb(block),
            3.0,
        ));
        // East past the block, north round its end, and back west behind it.
        let route = [
            Vec2::new(2.0, 8.0),
            Vec2::new(15.5, 8.0),
            Vec2::new(15.5, 15.0),
            Vec2::new(9.0, 15.0),
        ];
        let at = |level, seed| pursue(level, &world, Vec2::new(0.0, -5.0), &route, 200, seed);
        for seed in 1..=6 {
            assert!(at(Difficulty::Hard, seed).is_some(), "seed {seed}: lost it");
        }
        // A medium seeker forgets the hider the moment it is out of sight.
        let lost = (1..=6)
            .filter(|&seed| at(Difficulty::Medium, seed).is_none())
            .count();
        assert!(lost >= 3, "medium lost it on only {lost} seeds");
    }

    #[test]
    fn a_hard_seeker_bot_cuts_off_a_hider_running_across_its_path() {
        let world = World::open(SceneKind::Park);
        let route = [Vec2::new(-15.0, 10.0), Vec2::new(19.0, 10.0)];
        let at = |level| pursue(level, &world, Vec2::new(-6.0, 0.0), &route, 400, 1);
        let (Some(medium), Some(hard)) = (at(Difficulty::Medium), at(Difficulty::Hard)) else {
            panic!("a crossing hider got away");
        };
        assert!(hard < medium, "hard caught at {hard}, medium at {medium}");
    }

    #[test]
    fn a_hard_seeker_bot_glances_aside_and_spots_a_hider_off_its_path() {
        let world = World::open(SceneKind::Park);
        let nav = NavGrid::new(&world);
        // Ahead, but just outside a medium seeker's view of a walk due north,
        // and only further out as it walks.
        let hider = avatar(2, Role::Hider, Vec2::new(9.0, 11.0));
        let spots = |level| {
            let mut brain = Brain::new(Role::Seeker, Mode::Classic, level);
            brain.path = vec![Vec2::new(0.0, 15.0)];
            let mut seeker = avatar(1, Role::Seeker, Vec2::ZERO);
            let mut rng = Rng::new(1);
            let mut heading = Vec2::ZERO;
            for t in 0..30 {
                let avatars = [seeker, hider];
                let input = brain
                    .think(&senses(seeker, &avatars, &world, &nav, t), &mut rng)
                    .clamped();
                if matches!(
                    brain.mind,
                    Mind::Seeker {
                        chasing: Some(_),
                        ..
                    }
                ) {
                    return true;
                }
                let before = seeker.body.pos;
                seeker.body = physics::step(
                    seeker.body,
                    &input,
                    physics::Stride::walk(SEEKER_SPEED),
                    &world,
                );
                heading = heading + (seeker.body.pos - before);
            }
            // Searching or not, it kept to its path.
            assert!(
                heading.x.abs() < 0.05 * heading.y,
                "{level:?} went {heading:?}"
            );
            false
        };
        assert!(!spots(Difficulty::Medium), "medium looks only ahead");
        assert!(spots(Difficulty::Hard), "hard looks around");
    }

    #[test]
    fn a_thorough_seeker_bot_searches_covered_ground_first() {
        let mut world = World::open(SceneKind::Park);
        // A cluttered corner, and open grass everywhere else.
        for (x, y) in [(13.0, 13.0), (16.0, 12.0), (12.0, 16.5), (16.5, 16.5)] {
            let post = crate::geom::Aabb2::centered(Vec2::new(x, y), Vec2::new(0.8, 0.8));
            world.solids.push(crate::world::Solid::ground(
                crate::geom::Footprint::Aabb(post),
                2.0,
            ));
        }
        let nav = NavGrid::new(&world);
        let seeker = avatar(1, Role::Seeker, Vec2::new(-10.0, -10.0));
        let avatars = [seeker];
        let s = senses(seeker, &avatars, &world, &nav, 0);
        let covered = |thorough| {
            (0..20)
                .filter(|&seed| {
                    let level = if thorough {
                        Difficulty::Hard
                    } else {
                        Difficulty::Medium
                    };
                    let path = explore(&s, &BTreeMap::new(), Skill::of(level), &mut Rng::new(seed));
                    let end = path.and_then(|p| p.last().copied()).expect("a path");
                    nav.cell(end).is_some_and(|c| nav.cover(c, 2) > 0)
                })
                .count()
        };
        let (plain, thorough) = (covered(false), covered(true));
        assert!(thorough >= 15, "thorough ended in cover {thorough} of 20");
        assert!(plain <= 5, "plain ended in cover {plain} of 20");
    }

    #[test]
    fn a_sly_hider_bot_flees_out_of_the_seekers_sight() {
        let mut world = World::open(SceneKind::Park);
        for x in [-12.0, -4.0, 4.0, 12.0] {
            let post = crate::geom::Aabb2::centered(Vec2::new(x, 8.0), Vec2::new(1.5, 1.0));
            world.solids.push(crate::world::Solid::ground(
                crate::geom::Footprint::Aabb(post),
                3.0,
            ));
        }
        let nav = NavGrid::new(&world);
        let hider = avatar(1, Role::Hider, Vec2::ZERO);
        let seeker = facing_toward(avatar(2, Role::Seeker, Vec2::new(0.0, -6.0)), hider);
        let avatars = [hider, seeker];
        let s = senses(hider, &avatars, &world, &nav, 0);
        let hidden = |sly| {
            (0..20)
                .filter(|&seed| {
                    let path = flee(&s, seeker.body, sly, &mut Rng::new(seed));
                    let end = path.and_then(|p| p.last().copied()).expect("a path");
                    !in_sight(seeker.body, on_ground(end), &world)
                })
                .count()
        };
        let (plain, sly) = (hidden(false), hidden(true));
        assert!(sly >= 18, "sly hid {sly} of 20");
        assert!(plain <= 10, "plain hid {plain} of 20");
    }

    /// How a hider bot at `level`, holding cover at the origin, takes the
    /// room's other avatars.
    fn hider_takes(level: Difficulty, others: &[AvatarState]) -> Hide {
        let world = World::open(SceneKind::Park);
        let nav = NavGrid::new(&world);
        let hider = avatar(1, Role::Hider, Vec2::ZERO);
        let avatars: Vec<AvatarState> = std::iter::once(hider)
            .chain(others.iter().copied())
            .collect();
        let mut brain = Brain::new(Role::Hider, Mode::Freeze, level);
        brain.mind = Mind::Hider(Hide::Covered);
        let s = Senses {
            mode: Mode::Freeze,
            ..senses(hider, &avatars, &world, &nav, 0)
        };
        brain.think(&s, &mut Rng::new(1));
        let Mind::Hider(hide) = brain.mind else {
            unreachable!("a hider stays a hider")
        };
        hide
    }

    #[test]
    fn a_sly_hider_bot_slips_off_from_a_seeker_heading_its_way() {
        let hider = avatar(1, Role::Hider, Vec2::ZERO);
        let seeker = facing_toward(avatar(2, Role::Seeker, Vec2::new(0.0, -12.0)), hider);
        let fled = |level| matches!(hider_takes(level, &[seeker]), Hide::Fleeing { .. });
        assert!(
            !fled(Difficulty::Medium),
            "medium waits for it to come close"
        );
        assert!(fled(Difficulty::Hard), "hard slips off");
        let mut away = seeker;
        away.body.yaw += std::f32::consts::PI;
        assert!(
            !matches!(hider_takes(Difficulty::Hard, &[away]), Hide::Fleeing { .. }),
            "nor bolts from one walking away"
        );
    }

    #[test]
    fn a_sly_hider_bot_leaves_a_guarded_teammate_frozen() {
        let mut mate = avatar(3, Role::Hider, Vec2::new(0.0, 10.0));
        mate.status = Status::Frozen;
        // Beside the frozen hider, looking off to the side.
        let mut guard = avatar(2, Role::Seeker, Vec2::new(2.0, 10.0));
        guard.body.yaw = std::f32::consts::FRAC_PI_2;
        let rescues =
            |level, others: &[AvatarState]| matches!(hider_takes(level, others), Hide::Rescue(_));
        assert!(rescues(Difficulty::Medium, &[mate, guard]));
        assert!(!rescues(Difficulty::Hard, &[mate, guard]));
        assert!(rescues(Difficulty::Hard, &[mate]), "unguarded");
    }

    /// An arena fighter at `level` with a bow, shooting at a rival 10 m
    /// north running east at hider speed. Per tick, whether it shot, how far
    /// its shot led the rival, in radians, and where the fighter stood.
    fn duel(level: Difficulty) -> Vec<(bool, f32, Vec2)> {
        let world = World::open(SceneKind::Arena);
        let nav = NavGrid::new(&world);
        let mut brain = Brain::new(Role::Hider, Mode::Arena, level);
        let mut me = avatar(1, Role::Hider, Vec2::ZERO);
        let mut rival = avatar(2, Role::Hider, Vec2::new(-4.0, 10.0));
        let mut rng = Rng::new(5);
        (0..20)
            .map(|t| {
                let avatars = [me, rival];
                let s = Senses {
                    mode: Mode::Arena,
                    arms: Some(Arms::full(Weapon::Bow)),
                    ..senses(me, &avatars, &world, &nav, t)
                };
                let input = brain.think(&s, &mut rng).clamped();
                let led = input.yaw - yaw_toward(rival.body.pos - me.body.pos);
                me.body = physics::step(
                    me.body,
                    &input,
                    physics::Stride::walk(crate::rules::HIDER_SPEED),
                    &world,
                );
                rival.body.pos.x += crate::rules::HIDER_SPEED * DT;
                (input.shoot, led, me.body.pos)
            })
            .collect()
    }

    #[test]
    fn a_hard_fighter_bot_leads_a_running_rival_and_sidesteps() {
        let shots = |level| -> Vec<f32> {
            duel(level)
                .into_iter()
                .skip(2)
                .filter(|(shot, ..)| *shot)
                .map(|(_, led, _)| led)
                .collect()
        };
        let (medium, hard) = (shots(Difficulty::Medium), shots(Difficulty::Hard));
        assert!(!medium.is_empty() && !hard.is_empty(), "both shoot");
        assert!(
            medium.iter().all(|led| led.abs() < 1e-4),
            "medium aims at it: {medium:?}"
        );
        // 0.7 of the way the rival runs while an arrow flies 10 m.
        let ahead = 0.7 * crate::rules::HIDER_SPEED * 10.0 / Weapon::Bow.spec().speed;
        let want = ahead.atan2(10.0);
        assert!(
            hard.iter().skip(1).all(|led| (led - want).abs() < 0.015),
            "hard leads by {hard:?}, want about {want}"
        );
        let moved = |level| duel(level).last().map_or(0.0, |(.., at)| at.length());
        assert!(moved(Difficulty::Medium) < 1e-3, "medium stands to shoot");
        assert!(moved(Difficulty::Hard) > 0.5, "hard sidesteps");
    }

    #[test]
    fn an_extreme_seeker_bot_tells_its_side_whom_it_sees() {
        let world = World::open(SceneKind::Park);
        let nav = NavGrid::new(&world);
        let hider = avatar(2, Role::Hider, Vec2::new(0.0, 6.0));
        let seeker = facing_toward(avatar(1, Role::Seeker, Vec2::ZERO), hider);
        let avatars = [seeker, hider];
        let told = |level, mode| {
            let mut brain = Brain::new(Role::Seeker, mode, level);
            let s = Senses {
                mode,
                ..senses(seeker, &avatars, &world, &nav, 7)
            };
            brain.think(&s, &mut Rng::new(1));
            let mut intel = Intel::new();
            brain.tell(&s, &mut intel);
            intel
        };
        let heard = told(Difficulty::Extreme, Mode::Freeze);
        assert_eq!(
            heard.get(&(Side::Role(Role::Seeker), PlayerId(2))),
            Some(&(hider.body.pos, Tick(7)))
        );
        assert!(
            told(Difficulty::Hard, Mode::Freeze).is_empty(),
            "hard keeps it"
        );
    }

    #[test]
    fn an_extreme_seeker_bot_goes_where_a_teammate_saw_a_hider() {
        let world = World::open(SceneKind::Park);
        let nav = NavGrid::new(&world);
        // Far out of its own sight.
        let hider = avatar(2, Role::Hider, Vec2::new(15.0, 15.0));
        let seeker = avatar(1, Role::Seeker, Vec2::new(-15.0, -15.0));
        let avatars = [seeker, hider];
        let mut intel = Intel::new();
        intel.insert(
            (Side::Role(Role::Seeker), hider.id),
            (hider.body.pos, Tick(20)),
        );
        // A hider's own side's tip about it is no use to a seeker.
        intel.insert(
            (Side::Role(Role::Hider), PlayerId(9)),
            (Vec2::ZERO, Tick(20)),
        );
        let heads_for = |level, now| {
            let mut brain = Brain::new(Role::Seeker, Mode::Freeze, level);
            let s = Senses {
                mode: Mode::Freeze,
                intel: &intel,
                ..senses(seeker, &avatars, &world, &nav, now)
            };
            brain.think(&s, &mut Rng::new(1));
            brain.path.last().copied()
        };
        let near_tip = |end: Option<Vec2>| end.is_some_and(|e| e.distance(hider.body.pos) < 1.0);
        assert!(near_tip(heads_for(Difficulty::Extreme, 25)), "goes to look");
        assert!(
            !near_tip(heads_for(Difficulty::Hard, 25)),
            "hard never heard"
        );
        let stale = 20 + 8 * TICK_HZ;
        assert!(!near_tip(heads_for(Difficulty::Extreme, stale)), "old news");
    }

    #[test]
    fn an_extreme_fighter_bot_shares_sightings_with_its_district_and_no_one_else() {
        let world = World::open(SceneKind::Park);
        let nav = NavGrid::new(&world);
        let tribute = |id, district: Option<u8>, pos| AvatarState {
            district: district.map(District),
            busy: None,
            ..avatar(id, Role::Hider, pos)
        };
        let extreme = || Brain::new(Role::Hider, Mode::Hunger, Difficulty::Extreme);

        let near = tribute(3, Some(1), Vec2::new(0.0, 6.0));
        let told = |district| {
            let me = tribute(1, district, Vec2::ZERO);
            let avatars = [me, near];
            let mut brain = extreme();
            let s = Senses {
                mode: Mode::Hunger,
                arms: Some(Arms::full(Weapon::Bow)),
                ..senses(me, &avatars, &world, &nav, 7)
            };
            brain.think(&s, &mut Rng::new(1));
            let mut intel = Intel::new();
            brain.tell(&s, &mut intel);
            intel
        };
        assert_eq!(
            told(Some(0)).get(&(Side::District(District(0)), near.id)),
            Some(&(near.body.pos, Tick(7)))
        );
        assert!(told(None).is_empty(), "a lone tribute has no one to tell");

        let far = tribute(3, Some(1), Vec2::new(15.0, 15.0));
        let mut intel = Intel::new();
        intel.insert(
            (Side::District(District(0)), far.id),
            (far.body.pos, Tick(20)),
        );
        let heads_for = |district| {
            let me = tribute(1, district, Vec2::new(-15.0, -15.0));
            let avatars = [me, far];
            let mut brain = extreme();
            brain.mind = Mind::Fighter {
                visited: BTreeMap::new(),
                errand: None,
                opened: true,
            };
            let s = Senses {
                mode: Mode::Hunger,
                intel: &intel,
                ..senses(me, &avatars, &world, &nav, 25)
            };
            brain.think(&s, &mut Rng::new(1));
            brain.path.last().copied()
        };
        let near_tip = |end: Option<Vec2>| end.is_some_and(|e| e.distance(far.body.pos) < 1.0);
        assert!(near_tip(heads_for(Some(0))), "goes where its ally saw one");
        assert!(!near_tip(heads_for(Some(2))), "another district's news");
        assert!(!near_tip(heads_for(None)), "a lone tribute hears nothing");
    }

    /// A hunger games fighter past its choice at the pile.
    fn tribute_brain(level: Difficulty) -> Brain {
        let mut brain = Brain::new(Role::Hider, Mode::Hunger, level);
        brain.mind = Mind::Fighter {
            visited: BTreeMap::new(),
            errand: None,
            opened: true,
        };
        brain
    }

    #[test]
    fn a_fighter_bot_keeps_to_its_pedestal_until_the_hunger_games_begin() {
        let world = World::open(SceneKind::Park);
        let nav = NavGrid::new(&world);
        let me = avatar(1, Role::Hider, Vec2::ZERO);
        let avatars = [me];
        let mut brain = Brain::new(Role::Hider, Mode::Hunger, Difficulty::Medium);
        let mut rng = Rng::new(1);
        for t in 0..40 {
            let s = Senses {
                mode: Mode::Hunger,
                phase: Phase::Hiding { until: Tick(40) },
                ..senses(me, &avatars, &world, &nav, t)
            };
            let input = brain.think(&s, &mut rng);
            assert_eq!((input.mv, input.jump), (Vec2::ZERO, false), "tick {t}");
        }
        let s = Senses {
            mode: Mode::Hunger,
            ..senses(me, &avatars, &world, &nav, 40)
        };
        assert_ne!(brain.think(&s, &mut rng).mv, Vec2::ZERO, "then it is off");
    }

    #[test]
    fn a_fighter_bot_runs_from_ground_the_hazard_will_take() {
        let world = World::open(SceneKind::Park);
        let nav = NavGrid::new(&world);
        let fog = Hazard::Fog {
            center: Vec2::ZERO,
            radius: 6.0,
        };
        let me = avatar(1, Role::Hider, Vec2::new(1.0, 0.0));
        let rival = avatar(2, Role::Hider, Vec2::new(1.0, 5.0));
        let avatars = [me, rival];
        let acts = |peril| {
            let mut brain = tribute_brain(Difficulty::Medium);
            let s = Senses {
                mode: Mode::Hunger,
                peril,
                arms: Some(Arms::full(Weapon::Bow)),
                ..senses(me, &avatars, &world, &nav, 0)
            };
            let input = brain.think(&s, &mut Rng::new(1));
            (input.shoot, brain.path.last().copied())
        };
        let (shoots, end) = acts(Some(fog));
        assert!(!shoots, "it does not stop to fight");
        assert!(
            end.is_some_and(|e| e.length() > 6.0),
            "it heads out of the fog's reach: {end:?}"
        );
        assert_eq!(acts(None), (true, None), "with no hazard it fights");
    }

    #[test]
    fn a_fighter_bot_arms_itself_where_the_hazard_will_not_reach() {
        let mut world = World::open(SceneKind::Park);
        let rack = |x: f32, z: f32| crate::world::Rack {
            at: crate::geom::Vec3::new(x, 0.0, z),
            weapon: Weapon::Bow,
        };
        let (near, far) = (Vec2::new(-5.0, 0.0), Vec2::new(-10.0, 12.0));
        world.racks = vec![rack(near.x, near.y), rack(far.x, far.y)];
        let nav = NavGrid::new(&world);
        let me = avatar(1, Role::Hider, Vec2::new(-10.0, 0.0));
        let avatars = [me];
        let heads_for = |peril| {
            let mut brain = tribute_brain(Difficulty::Medium);
            let s = Senses {
                mode: Mode::Hunger,
                peril,
                racks: 0b11,
                ..senses(me, &avatars, &world, &nav, 0)
            };
            brain.think(&s, &mut Rng::new(1));
            brain.path.last().copied()
        };
        assert_eq!(heads_for(None), Some(near));
        let fog = Hazard::Fog {
            center: Vec2::ZERO,
            radius: 6.0,
        };
        assert_eq!(
            heads_for(Some(fog)),
            Some(far),
            "the near one is in the fog"
        );
    }

    #[test]
    fn a_famished_fighter_bot_eats_before_it_fights_where_hunger_kills() {
        let mut world = World::open(SceneKind::Park);
        let meal = Vec2::new(8.0, 0.0);
        world.food.push(crate::world::Food {
            at: crate::geom::Vec3::new(meal.x, 0.0, meal.y),
            dish: crate::world::Dish::Apple,
        });
        let nav = NavGrid::new(&world);
        let me = avatar(1, Role::Hider, Vec2::ZERO);
        let rival = avatar(2, Role::Hider, Vec2::new(0.0, 5.0));
        let avatars = [me, rival];
        let acts = |mode, food| {
            let mut brain = tribute_brain(Difficulty::Medium);
            let s = Senses {
                mode,
                vitals: Some(Vitals {
                    food,
                    ..Vitals::FULL
                }),
                food: 1,
                arms: Some(Arms::full(Weapon::Bow)),
                ..senses(me, &avatars, &world, &nav, 0)
            };
            let input = brain.think(&s, &mut Rng::new(1));
            (input.shoot, brain.path.last().copied())
        };
        assert_eq!(acts(Mode::Hunger, 0.1), (false, Some(meal)));
        assert_eq!(
            acts(Mode::Hunger, 0.5),
            (true, None),
            "peckish, it fights first"
        );
        assert_eq!(
            acts(Mode::Royale, 0.1),
            (true, None),
            "no one starves in a battle royale"
        );
    }

    #[test]
    fn a_rival_that_respawns_elsewhere_is_not_read_as_running_there() {
        let mut seen = BTreeMap::new();
        let mut rival = avatar(2, Role::Hider, Vec2::ZERO);
        spot(&mut seen, &rival, Tick(10));
        rival.body.pos = Vec2::new(0.2, 0.0);
        spot(&mut seen, &rival, Tick(11));
        assert!(seen[&rival.id].vel.x > 0.0, "a step is a run");
        rival.body.pos = Vec2::new(15.0, 9.0);
        spot(&mut seen, &rival, Tick(12));
        assert_eq!(
            seen[&rival.id].vel,
            Vec2::ZERO,
            "a jump across the map is not"
        );
    }

    #[test]
    fn a_bot_seeker_catches_a_stationary_hider_in_an_open_field() {
        let world = World::open(SceneKind::Park);
        let nav = NavGrid::new(&world);
        for (seed, hider_at) in [
            (1, Vec2::new(12.0, -9.0)),
            (2, Vec2::new(-15.0, 14.0)),
            (3, Vec2::new(0.0, -6.0)),
        ] {
            let mut rng = Rng::new(seed);
            let mut brain = Brain::new(Role::Seeker, Mode::Classic, Difficulty::Medium);
            let mut seeker = avatar(1, Role::Seeker, Vec2::ZERO);
            let hider = avatar(2, Role::Hider, hider_at);
            let phase = Phase::Seeking {
                until: Tick(10_000),
            };
            let caught_at = (0..1200).find(|&t| {
                let avatars = [seeker, hider];
                let senses = Senses {
                    me: seeker,
                    now: Tick(t),
                    phase,
                    avatars: &avatars,
                    world: &world,
                    nav: &nav,
                    zone: Zone::EVERYWHERE,
                    safe: crate::rules::zone(&world, 1.0),
                    peril: None,
                    racks: 0,
                    mode: Mode::Classic,
                    vitals: None,
                    food: 0,
                    tuning: Tuning::default(),
                    arms: None,
                    intel: NO_INTEL,
                };
                let input = brain.think(&senses, &mut rng).clamped();
                seeker.body = physics::step(
                    seeker.body,
                    &input,
                    physics::Stride::walk(SEEKER_SPEED),
                    &world,
                );
                can_catch(seeker.body, hider.body, &world, Tuning::default())
            });
            assert!(
                caught_at.is_some(),
                "seed {seed}: hider at {hider_at:?} never caught"
            );
        }
    }

    #[test]
    fn a_bot_seeker_rides_a_pad_up_to_a_hider_on_a_counter() {
        let mut world = World::open(SceneKind::Kitchen);
        let counter = crate::geom::Aabb2::centered(Vec2::new(0.0, 8.0), Vec2::new(2.0, 2.0));
        world.solids.push(crate::world::Solid::ground(
            crate::geom::Footprint::Aabb(counter),
            9.0,
        ));
        world.pads.push(crate::world::Pad {
            center: Vec2::new(0.0, 4.9),
            radius: PAD_RADIUS,
            y: 0.0,
            boost: physics::launch_speed(12.0),
        });
        let nav = NavGrid::new(&world);
        let mut rng = Rng::new(4);
        let mut brain = Brain::new(Role::Seeker, Mode::Classic, Difficulty::Medium);
        let mut seeker = avatar(1, Role::Seeker, Vec2::new(0.0, -6.0));
        let mut hider = avatar(2, Role::Hider, Vec2::new(0.0, 6.8));
        hider.body.y = 9.0;
        let phase = Phase::Seeking {
            until: Tick(10_000),
        };
        let caught_at = (0..600).find(|&t| {
            let avatars = [seeker, hider];
            let senses = Senses {
                me: seeker,
                now: Tick(t),
                phase,
                avatars: &avatars,
                world: &world,
                nav: &nav,
                zone: Zone::EVERYWHERE,
                safe: crate::rules::zone(&world, 1.0),
                peril: None,
                racks: 0,
                mode: Mode::Classic,
                vitals: None,
                food: 0,
                tuning: Tuning::default(),
                arms: None,
                intel: NO_INTEL,
            };
            let input = brain.think(&senses, &mut rng).clamped();
            seeker.body = physics::step(
                seeker.body,
                &input,
                physics::Stride::walk(SEEKER_SPEED),
                &world,
            );
            can_catch(seeker.body, hider.body, &world, Tuning::default())
        });
        assert!(
            caught_at.is_some(),
            "never caught; ended at {:?}",
            seeker.body
        );
    }

    fn facing_toward(mut a: AvatarState, b: AvatarState) -> AvatarState {
        a.body.yaw = yaw_toward(b.body.pos - a.body.pos);
        a
    }

    /// Runs a bot seeker after a still hider for up to `ticks`. Returns the
    /// tick of the catch, if any, and how many times the seeker left the
    /// ground going up fast enough to be a pad's throw.
    fn chase(
        world: &World,
        mut seeker: AvatarState,
        hider: AvatarState,
        ticks: u32,
    ) -> (Option<u32>, u32) {
        let nav = NavGrid::new(world);
        let mut rng = Rng::new(4);
        let mut brain = Brain::new(Role::Seeker, Mode::Classic, Difficulty::Medium);
        let phase = Phase::Seeking {
            until: Tick(10_000),
        };
        let mut throws = 0;
        let caught = (0..ticks).find(|&t| {
            let avatars = [seeker, hider];
            let senses = Senses {
                me: seeker,
                now: Tick(t),
                phase,
                avatars: &avatars,
                world,
                nav: &nav,
                zone: Zone::EVERYWHERE,
                safe: crate::rules::zone(world, 1.0),
                peril: None,
                racks: 0,
                mode: Mode::Classic,
                vitals: None,
                food: 0,
                tuning: Tuning::default(),
                arms: None,
                intel: NO_INTEL,
            };
            let input = brain.think(&senses, &mut rng).clamped();
            let before = seeker.body.vy;
            seeker.body = physics::step(
                seeker.body,
                &input,
                physics::Stride::walk(SEEKER_SPEED),
                world,
            );
            if before <= 0.0 && seeker.body.vy > physics::launch_speed(JUMP_APEX) + 1.0 {
                throws += 1;
            }
            can_catch(seeker.body, hider.body, world, Tuning::default())
        });
        (caught, throws)
    }

    #[test]
    fn a_bot_seeker_boards_a_long_counter_once_for_a_hider_at_its_far_end() {
        let mut world = World::open(SceneKind::Kitchen);
        let counter = crate::geom::Aabb2::centered(Vec2::new(0.0, 12.0), Vec2::new(15.0, 3.0));
        world.solids.push(crate::world::Solid::ground(
            crate::geom::Footprint::Aabb(counter),
            9.2,
        ));
        world.pads.push(crate::world::Pad {
            center: Vec2::new(-6.0, counter.min.y - 1.6),
            radius: PAD_RADIUS,
            y: 0.0,
            boost: physics::launch_speed(12.2),
        });
        // Near the edge, so the seeker sees it over the counter's lip.
        let mut hider = avatar(2, Role::Hider, Vec2::new(14.0, counter.min.y + 0.5));
        hider.body.y = 9.2;
        let seeker = facing_toward(avatar(1, Role::Seeker, Vec2::new(8.0, -2.0)), hider);
        let (caught, throws) = chase(&world, seeker, hider, 1200);
        assert!(caught.is_some(), "never caught after {throws} throws");
        assert!(throws <= 2, "{throws} throws");
    }

    #[test]
    fn a_bot_seeker_runs_around_a_pad_between_it_and_a_hider() {
        let mut world = World::open(SceneKind::Park);
        world.pads.push(crate::world::Pad {
            center: Vec2::new(0.0, 4.0),
            radius: PAD_RADIUS,
            y: 0.0,
            boost: physics::launch_speed(6.0),
        });
        let hider = avatar(2, Role::Hider, Vec2::new(0.0, 8.0));
        let seeker = facing_toward(avatar(1, Role::Seeker, Vec2::ZERO), hider);
        let (caught, throws) = chase(&world, seeker, hider, 200);
        assert!(caught.is_some(), "never caught");
        assert_eq!(throws, 0);
    }

    #[test]
    fn a_bot_seeker_on_a_counter_lip_climbs_down_to_a_hider_at_its_foot() {
        let mut world = World::open(SceneKind::Kitchen);
        let wide = world.bounds.max.x;
        let body = crate::geom::Aabb2::centered(Vec2::new(0.0, 12.0), Vec2::new(wide, 3.0));
        let kick = crate::geom::Aabb2 {
            min: body.min + Vec2::new(0.0, 0.9),
            max: body.max,
        };
        world.solids.push(crate::world::Solid::ground(
            crate::geom::Footprint::Aabb(kick),
            1.2,
        ));
        world.solids.push(crate::world::Solid {
            shape: crate::geom::Footprint::Aabb(body),
            base: 1.2,
            height: 9.2,
        });
        // On the lip right above the hider, as a pad's throw can leave it.
        let hider = avatar(2, Role::Hider, Vec2::new(-3.0, body.min.y - 0.1));
        let mut seeker = avatar(1, Role::Seeker, Vec2::new(-3.0, body.min.y - 0.08));
        seeker.body.y = 9.2;
        let seeker = facing_toward(seeker, hider);
        let (caught, _) = chase(&world, seeker, hider, 100);
        assert!(caught.is_some(), "never caught");
    }

    #[test]
    fn a_bot_seeker_waits_while_hiders_hide() {
        let world = World::open(SceneKind::Park);
        let nav = NavGrid::new(&world);
        let mut brain = Brain::new(Role::Seeker, Mode::Classic, Difficulty::Medium);
        let seeker = avatar(1, Role::Seeker, Vec2::ZERO);
        let avatars = [seeker, avatar(2, Role::Hider, Vec2::new(0.0, 1.0))];
        let senses = Senses {
            me: seeker,
            now: Tick(0),
            phase: Phase::Hiding { until: Tick(100) },
            avatars: &avatars,
            world: &world,
            nav: &nav,
            zone: Zone::EVERYWHERE,
            safe: crate::rules::zone(&world, 1.0),
            peril: None,
            racks: 0,
            mode: Mode::Classic,
            vitals: None,
            food: 0,
            tuning: Tuning::default(),
            arms: None,
            intel: NO_INTEL,
        };
        assert_eq!(brain.think(&senses, &mut Rng::new(1)).mv, Vec2::ZERO);
    }

    /// Whether `me`, holding `arms`, presses Shoot on each of three ticks
    /// in a row with `others` standing still.
    fn volley(me: AvatarState, others: &[AvatarState], arms: Option<Weapon>) -> [bool; 3] {
        let world = World::open(SceneKind::Park);
        let nav = NavGrid::new(&world);
        let mut brain = Brain::new(me.role, Mode::Classic, Difficulty::Medium);
        let mut rng = Rng::new(1);
        let avatars: Vec<AvatarState> = std::iter::once(me).chain(others.iter().copied()).collect();
        [0, 1, 2].map(|t| {
            let senses = Senses {
                me,
                now: Tick(t),
                phase: Phase::Seeking {
                    until: Tick(10_000),
                },
                avatars: &avatars,
                world: &world,
                nav: &nav,
                zone: Zone::EVERYWHERE,
                safe: crate::rules::zone(&world, 1.0),
                peril: None,
                racks: 0,
                mode: Mode::Classic,
                vitals: Some(Vitals::FULL),
                food: 0,
                tuning: Tuning::default(),
                arms: arms.map(Arms::full),
                intel: NO_INTEL,
            };
            brain.think(&senses, &mut rng).shoot
        })
    }

    #[test]
    fn a_seeker_bot_shoots_a_hider_out_of_hand_reach_and_lets_go_between_shots() {
        let seeker = avatar(1, Role::Seeker, Vec2::ZERO);
        let far = avatar(2, Role::Hider, Vec2::new(0.0, 8.0));
        let near = avatar(2, Role::Hider, Vec2::new(0.0, 1.0));
        let beyond = avatar(2, Role::Hider, Vec2::new(0.0, 14.0));
        let bow = Some(Weapon::Bow);
        assert_eq!(volley(seeker, &[far], bow), [true, false, true]);
        assert_eq!(volley(seeker, &[far], None), [false; 3], "unarmed");
        assert_eq!(volley(seeker, &[near], bow), [false; 3], "a hand is free");
        assert_eq!(
            volley(seeker, &[beyond], Some(Weapon::Daggers)),
            [false; 3],
            "out of daggers' range"
        );
        assert_eq!(
            volley(seeker, &[beyond], bow),
            [true, false, true],
            "in a bow's"
        );
        assert_eq!(
            volley(seeker, &[beyond], Some(Weapon::MachineGun)),
            [true; 3],
            "a machine gunner holds the trigger"
        );
    }

    #[test]
    fn a_hider_bot_shoots_the_seeker_but_never_a_teammate() {
        let hider = avatar(1, Role::Hider, Vec2::ZERO);
        let seeker = avatar(2, Role::Seeker, Vec2::new(0.0, 6.0));
        let mate = avatar(3, Role::Hider, Vec2::new(0.0, 6.0));
        let aimed_at = |other: AvatarState| {
            let me = facing_toward(hider, other);
            volley(me, &[other], Some(Weapon::Bow))[0]
        };
        assert!(aimed_at(seeker), "the seeker");
        assert!(!aimed_at(mate), "a teammate");
    }

    #[test]
    fn a_hungry_seeker_bot_walks_to_food_and_eats_between_chases() {
        let mut world = World::open(SceneKind::Park);
        world.food.push(crate::world::Food {
            at: crate::geom::Vec3::new(0.0, 0.0, 4.0),
            dish: crate::world::Dish::Apple,
        });
        let nav = NavGrid::new(&world);
        let mut brain = Brain::new(Role::Seeker, Mode::Classic, Difficulty::Medium);
        let mut rng = Rng::new(1);
        let mut me = avatar(1, Role::Seeker, Vec2::ZERO);
        let speed = crate::physics::Stride::walk(SEEKER_SPEED);
        let hungry = Vitals {
            food: 0.1,
            ..Vitals::FULL
        };
        let mut ate = false;
        for t in 0..100 {
            let avatars = [me];
            let senses = Senses {
                me,
                now: Tick(t),
                phase: Phase::Seeking {
                    until: Tick(10_000),
                },
                avatars: &avatars,
                world: &world,
                nav: &nav,
                zone: Zone::EVERYWHERE,
                safe: crate::rules::zone(&world, 1.0),
                peril: None,
                racks: 0,
                mode: Mode::Classic,
                vitals: Some(hungry),
                food: 1,
                tuning: Tuning::default(),
                arms: None,
                intel: NO_INTEL,
            };
            let input = brain.think(&senses, &mut rng);
            if input.mv == Vec2::ZERO {
                ate = true;
                break;
            }
            me.body = physics::step(me.body, &input, speed, &world);
        }
        assert!(ate, "never ate");
        assert!(me.body.pos.distance(Vec2::new(0.0, 4.0)) < FOOD_REACH);
    }

    #[test]
    fn a_hungry_hider_bot_leaves_food_the_zone_has_closed_past() {
        let mut world = World::open(SceneKind::Park);
        for x in [-15.0, 6.0] {
            world.food.push(crate::world::Food {
                at: crate::geom::Vec3::new(x, 0.0, 0.0),
                dish: crate::world::Dish::Apple,
            });
        }
        let nav = NavGrid::new(&world);
        let me = avatar(1, Role::Hider, Vec2::new(-10.0, 0.0));
        let zone = Zone {
            center: Vec2::ZERO,
            half: Vec2::new(10.0, 10.0),
            ceiling: 10.0,
        };
        let hungry = Vitals {
            food: 0.1,
            ..Vitals::FULL
        };
        let avatars = [me];
        let senses = Senses {
            me,
            now: Tick(0),
            phase: Phase::Seeking {
                until: Tick(10_000),
            },
            avatars: &avatars,
            world: &world,
            nav: &nav,
            zone,
            safe: zone,
            peril: None,
            racks: 0,
            mode: Mode::Classic,
            vitals: Some(hungry),
            food: 0b11,
            tuning: Tuning::default(),
            arms: None,
            intel: NO_INTEL,
        };
        assert_eq!(
            hunger(&senses, None),
            Some(1),
            "the nearer food lies outside"
        );
        assert_eq!(
            hunger(&senses, Some(0)),
            Some(1),
            "nor keeps eating out there"
        );
    }

    #[test]
    fn a_thirsty_bot_drinks_from_the_nearest_open_water_it_can_walk_to() {
        let lake = |x: f32| {
            crate::geom::Footprint::Aabb(crate::geom::Aabb2::centered(
                Vec2::new(x, 0.0),
                Vec2::new(3.0, 3.0),
            ))
        };
        let mut world = World::open(SceneKind::Sydney);
        world.springs.push(crate::world::Spring {
            center: Vec2::new(18.0, 0.0),
            radius: 1.0,
        });
        // One walled in just by the bot, one open farther off.
        world.water = vec![lake(-5.0), lake(8.0)];
        for (c, half) in [
            (Vec2::new(-9.0, 0.0), Vec2::new(0.5, 4.5)),
            (Vec2::new(-1.0, 0.0), Vec2::new(0.5, 4.5)),
            (Vec2::new(-5.0, -4.0), Vec2::new(4.5, 0.5)),
            (Vec2::new(-5.0, 4.0), Vec2::new(4.5, 0.5)),
        ] {
            world.solids.push(crate::world::Solid::ground(
                crate::geom::Footprint::Aabb(crate::geom::Aabb2::centered(c, half)),
                3.0,
            ));
        }
        let nav = NavGrid::new(&world);
        let me = avatar(1, Role::Hider, Vec2::new(0.5, 0.0));
        let avatars = [me];
        let senses = Senses {
            me,
            now: Tick(0),
            phase: Phase::Seeking {
                until: Tick(10_000),
            },
            avatars: &avatars,
            world: &world,
            nav: &nav,
            zone: Zone::EVERYWHERE,
            safe: Zone::EVERYWHERE,
            peril: None,
            racks: 0,
            mode: Mode::Classic,
            vitals: Some(Vitals {
                water: 0.1,
                ..Vitals::FULL
            }),
            food: 0,
            tuning: Tuning::default(),
            arms: None,
            intel: NO_INTEL,
        };
        let goal = errand_goal(&senses, Need::Drink).expect("water");
        assert!(goal.distance(Vec2::new(5.0 - BANK, 0.0)) < 0.1, "{goal:?}");
        // `Brain::follow` may stop this far short, still in reach.
        let short = goal - Vec2::new(WAYPOINT_REACHED, 0.0);
        assert!(world.by_water(short, 0.0) && !world.in_water(goal, 0.0));

        let small = Senses {
            zone: Zone {
                center: Vec2::new(20.0, 0.0),
                half: Vec2::new(15.0, 15.0),
                ceiling: 10.0,
            },
            ..senses
        };
        let goal = errand_goal(&small, Need::Drink).expect("water");
        let spring = Vec2::new(17.0 - BANK, 0.0);
        assert!(goal.distance(spring) < 0.1, "the lake is past the zone");
    }

    #[test]
    fn a_warrior_chases_a_hider_across_the_river_by_a_bridge() {
        let mut world = World::open(SceneKind::River);
        let strip = crate::geom::Aabb2::centered(Vec2::ZERO, Vec2::new(20.0, 2.0));
        world.water.push(Footprint::Aabb(strip));
        let deck = crate::geom::Aabb2::centered(Vec2::new(9.0, 0.0), Vec2::new(1.3, 3.2));
        world.solids.push(Solid::ground(Footprint::Aabb(deck), 0.2));
        let nav = NavGrid::new(&world);
        let hider = avatar(2, Role::Hider, Vec2::new(0.0, 5.0));
        let mut me = avatar(1, Role::Seeker, Vec2::new(0.0, -5.0));
        let mut brain = Brain::new(Role::Seeker, Mode::Classic, Difficulty::Extreme);
        let mut rng = Rng::new(3);
        for t in 0..400 {
            let avatars = [me, hider];
            let senses = Senses {
                me,
                now: Tick(t),
                phase: Phase::Seeking {
                    until: Tick(10_000),
                },
                avatars: &avatars,
                world: &world,
                nav: &nav,
                zone: Zone::EVERYWHERE,
                safe: Zone::EVERYWHERE,
                peril: None,
                racks: 0,
                mode: Mode::Classic,
                vitals: None,
                food: 0,
                tuning: Tuning::default(),
                arms: None,
                intel: NO_INTEL,
            };
            let input = brain.think(&senses, &mut rng);
            me.body = physics::step(me.body, &input, physics::Stride::walk(SEEKER_SPEED), &world);
            assert!(!world.in_water(me.body.pos, me.body.y), "dry at tick {t}");
            if me.body.pos.distance(hider.body.pos) < 1.0 {
                return;
            }
        }
        panic!("stuck at {:?}", me.body.pos);
    }
}

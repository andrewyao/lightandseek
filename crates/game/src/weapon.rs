//! What players pick up from racks and shoot: one table of numbers per kind.

use serde::{Deserialize, Serialize};

use crate::rules::{DT, Tuning};

/// Declaration order is rank, weakest first: a player standing on a rack
/// takes its weapon only over a weaker one in hand.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Weapon {
    Daggers,
    Bow,
    Pistol,
    Rifle,
    MachineGun,
}

/// How one kind of weapon shoots.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Spec {
    /// Range in multiples of `Tuning::catch_dist`, so the balance stretches
    /// it too.
    pub reach: f32,
    /// Metres per second a shot flies.
    pub speed: f32,
    /// A shot strikes a body this far across from its line at the muzzle.
    pub radius: f32,
    /// The cover cone's half-angle, radians: a shot that has flown `d`
    /// metres strikes within `radius + d * tan(half_angle)`.
    pub half_angle: f32,
    /// Shots a pickup gives.
    pub ammo: u8,
    /// `Some(ticks)`: fires again every `ticks` while Shoot stays held.
    /// `None`: one shot per press.
    pub auto: Option<u32>,
}

const fn deg(d: f32) -> f32 {
    d * std::f32::consts::PI / 180.0
}

impl Weapon {
    pub const ALL: [Weapon; 5] = [
        Weapon::Daggers,
        Weapon::Bow,
        Weapon::Pistol,
        Weapon::Rifle,
        Weapon::MachineGun,
    ];

    pub fn spec(self) -> Spec {
        match self {
            Weapon::Daggers => Spec {
                reach: 6.0,
                speed: 20.0,
                radius: 0.3,
                half_angle: deg(1.5),
                ammo: 4,
                auto: None,
            },
            Weapon::Bow => Spec {
                reach: 8.0,
                speed: 30.0,
                radius: 0.5,
                half_angle: deg(3.0),
                ammo: 6,
                auto: None,
            },
            Weapon::Pistol => Spec {
                reach: 12.0,
                speed: 60.0,
                radius: 0.5,
                half_angle: deg(5.0),
                ammo: 6,
                auto: None,
            },
            Weapon::Rifle => Spec {
                reach: 12.0,
                speed: 60.0,
                radius: 0.5,
                half_angle: deg(8.0),
                ammo: 4,
                auto: None,
            },
            Weapon::MachineGun => Spec {
                reach: 16.0,
                speed: 60.0,
                radius: 0.4,
                half_angle: deg(4.0),
                ammo: 200,
                auto: Some(2),
            },
        }
    }
}

impl Spec {
    /// Metres a shot flies before it is spent.
    pub fn range(self, tuning: Tuning) -> f32 {
        self.reach * tuning.catch_dist
    }

    /// Metres a shot flies in one tick.
    pub fn step(self) -> f32 {
        self.speed * DT
    }

    /// How far across from its line a shot that has flown `flown` metres
    /// strikes.
    pub fn radius_at(self, flown: f32) -> f32 {
        self.radius + flown.max(0.0) * self.half_angle.tan()
    }
}

/// A weapon in hand with shots left. Never empty: a player out of shots
/// holds nothing.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arms {
    pub weapon: Weapon,
    pub ammo: u8,
}

impl Arms {
    /// Fresh off a rack.
    pub fn full(weapon: Weapon) -> Arms {
        Arms {
            weapon,
            ammo: weapon.spec().ammo,
        }
    }

    /// One shot fewer, or nothing once the last is gone.
    pub fn spent(self) -> Option<Arms> {
        let ammo = self.ammo.checked_sub(1).filter(|&n| n > 0)?;
        Some(Arms { ammo, ..self })
    }

    /// Whether standing on a rack of `offered` swaps it in: anything beats
    /// empty hands, otherwise only a strictly higher rank.
    pub fn takes(held: Option<Arms>, offered: Weapon) -> bool {
        held.is_none_or(|a| offered > a.weapon)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_ranks_weakest_first_and_rifle_spreads_wider_than_pistol() {
        let mut sorted = Weapon::ALL;
        sorted.sort();
        assert_eq!(sorted, Weapon::ALL);
        let (p, r) = (Weapon::Pistol.spec(), Weapon::Rifle.spec());
        assert_eq!(p.reach, r.reach);
        assert!(r.half_angle > p.half_angle);
        let mg = Weapon::MachineGun.spec();
        assert_eq!(
            u32::from(mg.ammo) * mg.auto.expect("automatic"),
            20 * crate::rules::TICK_HZ,
            "twenty seconds of held fire"
        );
        for w in Weapon::ALL {
            assert!(w.spec().ammo > 0, "{w:?}");
        }
    }

    #[test]
    fn a_rack_upgrades_only_to_a_strictly_higher_rank() {
        for w in Weapon::ALL {
            assert!(Arms::takes(None, w), "empty hands take {w:?}");
        }
        let pistol = Some(Arms::full(Weapon::Pistol));
        assert!(Arms::takes(pistol, Weapon::Rifle));
        assert!(Arms::takes(pistol, Weapon::MachineGun));
        assert!(!Arms::takes(pistol, Weapon::Pistol), "equal");
        assert!(!Arms::takes(pistol, Weapon::Bow), "lower");
        assert!(!Arms::takes(pistol, Weapon::Daggers), "lower");
    }

    #[test]
    fn the_last_shot_empties_the_hand() {
        let two = Arms {
            weapon: Weapon::Bow,
            ammo: 2,
        };
        assert_eq!(
            two.spent(),
            Some(Arms {
                weapon: Weapon::Bow,
                ammo: 1
            })
        );
        assert_eq!(two.spent().and_then(Arms::spent), None);
    }
}

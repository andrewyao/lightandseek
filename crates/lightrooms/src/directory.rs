//! Modified for lightandseek to report each room's capacity.
//! The room list on Cloudflare: one Durable Object, named `directory`, that
//! every room object reports to. Rooms claim a slot before they start, report
//! their `Summary` when it changes and every `HEARTBEAT_MS`, and release the
//! slot when they stop. An entry not heard from for `STALE_MS` is dropped, so
//! a room object that vanished without releasing frees its slot. Nothing is
//! stored: after an eviction the list refills from the next heartbeats.

use std::collections::BTreeMap;

use crate::rooms::{Listed, Listing, MAX_ROOMS, Stage, Summary};

/// How often a running room reports even when nothing changed.
pub const HEARTBEAT_MS: f64 = 10_000.0;
/// How long the directory keeps a room it has not heard from.
pub const STALE_MS: f64 = 3.0 * HEARTBEAT_MS;

#[derive(Debug)]
struct Entry {
    summary: Option<Summary>,
    seen_ms: f64,
    /// Claim order, so the list shows the oldest room first.
    order: u64,
}

/// The directory's state, free of any Worker type so it tests on the host.
#[derive(Debug, Default)]
pub struct Registry {
    rooms: BTreeMap<String, Entry>,
    next: u64,
}

impl Registry {
    /// True if `name` may run: it already holds a slot, or one is free.
    pub fn claim(&mut self, name: &str, now_ms: f64) -> bool {
        self.prune(now_ms);
        if let Some(e) = self.rooms.get_mut(name) {
            e.seen_ms = now_ms;
            return true;
        }
        if self.rooms.len() >= MAX_ROOMS {
            return false;
        }
        self.insert(name, None, now_ms);
        true
    }

    /// Records a running room. A room the directory had dropped or never saw
    /// (after an eviction) is taken back even past the cap: it is running.
    /// An unknown room with no players is not: that is a stopping room's
    /// last report arriving after its release.
    pub fn report(&mut self, name: &str, summary: Summary, now_ms: f64) {
        self.prune(now_ms);
        match self.rooms.get_mut(name) {
            Some(e) => {
                e.summary = Some(summary);
                e.seen_ms = now_ms;
            }
            None if summary.players == 0 => {}
            None => self.insert(name, Some(summary), now_ms),
        }
    }

    pub fn release(&mut self, name: &str) {
        self.rooms.remove(name);
    }

    pub fn listing(&mut self, now_ms: f64) -> Listing {
        self.prune(now_ms);
        let mut live: Vec<(&String, &Entry)> = self.rooms.iter().collect();
        live.sort_by_key(|(_, e)| e.order);
        Listing::new(live.into_iter().map(|(name, e)| Listed {
            name: name.clone(),
            summary: e.summary.clone().unwrap_or(Summary {
                players: 0,
                capacity: None,
                host: None,
                stage: Stage::Lobby,
            }),
        }))
    }

    fn insert(&mut self, name: &str, summary: Option<Summary>, now_ms: f64) {
        self.next += 1;
        self.rooms.insert(
            name.to_owned(),
            Entry {
                summary,
                seen_ms: now_ms,
                order: self.next,
            },
        );
    }

    fn prune(&mut self, now_ms: f64) {
        self.rooms.retain(|_, e| now_ms - e.seen_ms < STALE_MS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(players: u8) -> Summary {
        Summary {
            players,
            capacity: Some(4),
            host: Some("h".into()),
            stage: Stage::Lobby,
        }
    }

    #[test]
    fn claims_stop_at_the_cap_but_a_claimed_name_may_claim_again() {
        let mut reg = Registry::default();
        for i in 0..MAX_ROOMS {
            assert!(reg.claim(&format!("r{i}"), 0.0));
        }
        assert!(!reg.claim("one-more", 0.0));
        assert!(reg.claim("r3", 0.0));
        assert!(reg.listing(0.0).full);
        reg.release("r3");
        assert!(reg.claim("one-more", 0.0));
    }

    #[test]
    fn the_list_shows_reported_rooms_oldest_first_and_hides_empty_ones() {
        let mut reg = Registry::default();
        reg.claim("b", 0.0);
        reg.claim("a", 1.0);
        reg.claim("quiet", 2.0);
        reg.report("a", summary(2), 3.0);
        reg.report("b", summary(1), 3.0);
        let names: Vec<_> = reg.listing(4.0).rooms.into_iter().map(|r| r.name).collect();
        assert_eq!(names, ["b", "a"]);
    }

    #[test]
    fn a_last_report_that_lands_after_the_release_takes_no_slot() {
        let mut reg = Registry::default();
        reg.claim("gone", 0.0);
        reg.release("gone");
        reg.report("gone", summary(0), 1.0);
        reg.report("evicted", summary(2), 1.0);
        let names: Vec<_> = reg.rooms.keys().cloned().collect();
        assert_eq!(names, ["evicted"]);
    }

    #[test]
    fn a_room_not_heard_from_frees_its_slot() {
        let mut reg = Registry::default();
        for i in 0..MAX_ROOMS {
            reg.claim(&format!("r{i}"), 0.0);
        }
        reg.report("r0", summary(1), STALE_MS - 1.0);
        assert!(reg.claim("late", STALE_MS));
        let names: Vec<_> = reg
            .listing(STALE_MS)
            .rooms
            .into_iter()
            .map(|r| r.name)
            .collect();
        assert_eq!(names, ["r0"]);
    }
}

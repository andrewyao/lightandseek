//! The home page's pure parts: which room the URL names, what a new room is
//! called, and which rooms it offers to join.

use game::rooms::{Listing, Stage, Summary};

pub use lightrooms::rooms::room_from_hash;

/// The name for a new room: the first `room-N` not running, or `None` while
/// the server runs its limit of rooms.
pub fn next_room(listing: &Listing) -> Option<String> {
    if listing.full {
        return None;
    }
    (1..=listing.rooms.len() + 1)
        .map(|n| format!("room-{n}"))
        .find(|name| !listing.rooms.iter().any(|r| &r.name == name))
}

/// "Room 3" for `room-3`, else the name as typed.
pub fn title(room: &str) -> String {
    match room
        .strip_prefix("room-")
        .and_then(|n| n.parse::<usize>().ok())
    {
        Some(n) => format!("Room {n}"),
        None => format!("Room #{room}"),
    }
}

/// What the home page offers: a new room, while the server has one to spare,
/// and the rooms a player can join now.
pub fn choices(listing: &Listing) -> (Option<String>, Vec<&str>) {
    let open = listing
        .rooms
        .iter()
        .filter(|r| joinable(&r.summary))
        .map(|r| r.name.as_str())
        .collect();
    (next_room(listing), open)
}

/// Whether a newcomer would play the next round. A link still opens a room
/// that is playing or full, to watch. A room of unknown capacity counts as
/// having a seat.
fn joinable(s: &Summary) -> bool {
    s.stage != Stage::Playing && s.capacity.is_none_or(|seats| s.players < seats)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(rooms: &str) -> Listing {
        serde_json::from_str(&format!(r#"{{"max":20,"full":false,"rooms":[{rooms}]}}"#)).unwrap()
    }

    #[test]
    fn a_new_room_takes_the_first_free_number_under_the_cap() {
        let mut l = listing(
            r#"{"name":"room-3","players":2,"capacity":4,"host":"Ann","stage":"Playing"},
               {"name":"room-1","players":1,"capacity":4,"host":null,"stage":"Lobby"}"#,
        );
        assert_eq!(next_room(&l).as_deref(), Some("room-2"));
        l.full = true;
        assert_eq!(next_room(&l), None);
        assert_eq!(title("room-2"), "Room 2");
        assert_eq!(title("den"), "Room #den");
    }

    #[test]
    fn with_no_room_to_join_home_offers_only_a_new_one() {
        assert_eq!(choices(&listing("")), (Some("room-1".into()), vec![]));
        let busy = listing(
            r#"{"name":"room-1","players":1,"capacity":4,"host":"Ann","stage":"Playing"},
               {"name":"room-2","players":2,"capacity":2,"host":"Bob","stage":"Lobby"},
               {"name":"room-3","players":3,"capacity":2,"host":"Cy","stage":"Results"}"#,
        );
        assert_eq!(choices(&busy), (Some("room-4".into()), vec![]));
    }

    #[test]
    fn home_offers_rooms_with_a_seat_in_the_next_round() {
        let mut l = listing(
            r#"{"name":"den","players":1,"capacity":2,"host":"Ann","stage":"Lobby"},
               {"name":"room-1","players":1,"capacity":4,"host":"Bob","stage":"Playing"},
               {"name":"room-2","players":3,"capacity":4,"host":"Cy","stage":"Results"}"#,
        );
        assert_eq!(choices(&l), (Some("room-3".into()), vec!["den", "room-2"]));
        l.full = true;
        assert_eq!(choices(&l), (None, vec!["den", "room-2"]));
    }

    #[test]
    fn a_server_that_sends_no_capacity_makes_no_room_look_full() {
        let l = listing(
            r#"{"name":"room-1","players":9,"host":"Ann","stage":"Lobby"},
               {"name":"room-2","players":1,"host":"Bob","stage":"Playing"}"#,
        );
        assert_eq!(choices(&l), (Some("room-3".into()), vec!["room-1"]));
    }
}

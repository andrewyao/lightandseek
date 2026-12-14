//! The home page's pure parts: which room the URL names, what a new room is
//! called, and what each room's tile says.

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

/// The tile's badge. A player joining mid-round watches until the next.
pub fn stage(s: &Summary) -> &'static str {
    match s.stage {
        Stage::Lobby => "Open",
        Stage::Playing => "Playing",
        Stage::Results => "Between rounds",
    }
}

pub fn occupancy(s: &Summary) -> String {
    match s.players {
        1 => "1 player".into(),
        n => format!("{n} players"),
    }
}

/// The line under the home page's heading.
pub fn availability(listing: &Listing) -> String {
    let open = listing
        .rooms
        .iter()
        .filter(|r| r.summary.stage == Stage::Lobby)
        .count();
    if listing.full {
        "Room limit reached. Join a game below.".into()
    } else if listing.rooms.is_empty() {
        "No rooms yet. Create the first one!".into()
    } else {
        format!("{open} open · {} total", listing.rooms.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_room_takes_the_first_free_number_under_the_cap() {
        let mut l: Listing = serde_json::from_str(
            r#"{"max":20,"full":false,"rooms":[
            {"name":"room-3","players":2,"host":"Ann","stage":"Playing"},
            {"name":"room-1","players":1,"host":null,"stage":"Lobby"}]}"#,
        )
        .unwrap();
        assert_eq!(next_room(&l).as_deref(), Some("room-2"));
        assert_eq!(title("room-2"), "Room 2");
        assert_eq!(title("den"), "Room #den");
        assert_eq!(stage(&l.rooms[0].summary), "Playing");
        assert_eq!(occupancy(&l.rooms[1].summary), "1 player");
        assert_eq!(availability(&l), "1 open · 2 total");
        l.full = true;
        assert_eq!(next_room(&l), None);
        assert_eq!(availability(&l), "Room limit reached. Join a game below.");
        assert_eq!(
            next_room(&Listing::new(Vec::new())).as_deref(),
            Some("room-1")
        );
        assert_eq!(
            availability(&Listing::new(Vec::new())),
            "No rooms yet. Create the first one!"
        );
    }
}

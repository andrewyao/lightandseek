//! The home page's pure parts: which room the URL names, and what the room
//! list says and allows.

use game::rooms::{Listed, Listing, Stage};

/// The longest room name the servers take: `^[a-z0-9-]{1,64}$`.
const MAX_ROOM: usize = 64;

/// Lowercases `raw` and drops whatever the servers' room pattern refuses.
pub fn clean_room(raw: &str) -> String {
    raw.trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c == ' ' { '-' } else { c })
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')
        .take(MAX_ROOM)
        .collect()
}

/// The room the URL hash names, or `None` for the home page.
pub fn room_from_hash(hash: &str) -> Option<String> {
    let room = clean_room(hash.trim_start_matches('#'));
    (!room.is_empty()).then_some(room)
}

/// A name for a room created with a blank name box, from a random number.
pub fn random_room(n: u32) -> String {
    format!("room-{:04}", n % 10_000)
}

/// Why Create would be refused for `name` right now.
pub fn create_blocked(listing: &Listing, name: &str) -> Option<String> {
    if listing.rooms.iter().any(|r| r.name == name) {
        Some(format!("#{name} already exists. Join it below."))
    } else if listing.full {
        Some(format!(
            "The server is running its limit of {} rooms. Join one below.",
            listing.max
        ))
    } else {
        None
    }
}

/// One room in the list, as the home page shows it.
pub fn room_line(r: &Listed) -> String {
    let s = &r.summary;
    let players = match s.players {
        1 => "1 player".to_owned(),
        n => format!("{n} players"),
    };
    let stage = match s.stage {
        Stage::Lobby => "in the lobby",
        Stage::Playing => "playing",
        Stage::Results => "between rounds",
    };
    match &s.host {
        Some(host) => format!("{players}, {stage}, host {host}"),
        None => format!("{players}, {stage}"),
    }
}

/// The room list's heading, with its count against the cap.
pub fn count_line(listing: &Listing) -> String {
    format!("Rooms ({}/{})", listing.rooms.len(), listing.max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use game::rooms::{MAX_ROOMS, Summary};

    fn listed(name: &str, players: u8, host: Option<&str>, stage: Stage) -> Listed {
        Listed {
            name: name.into(),
            summary: Summary {
                players,
                host: host.map(Into::into),
                stage,
            },
        }
    }

    #[test]
    fn an_empty_hash_is_the_home_page_and_a_name_is_cleaned() {
        assert_eq!(room_from_hash(""), None);
        assert_eq!(room_from_hash("#"), None);
        assert_eq!(room_from_hash("#!!"), None);
        assert_eq!(room_from_hash("#Room_1"), Some("room1".into()));
        assert_eq!(clean_room(" Big Room "), "big-room");
        assert_eq!(clean_room(&"x".repeat(80)).len(), 64);
    }

    #[test]
    fn create_is_blocked_by_a_taken_name_or_a_full_server() {
        let one = Listing::new(vec![listed("a", 1, None, Stage::Lobby)]);
        assert!(create_blocked(&one, "b").is_none());
        assert!(create_blocked(&one, "a").is_some_and(|w| w.contains("#a")));
        let full =
            Listing::new((0..MAX_ROOMS).map(|i| listed(&format!("r{i}"), 1, None, Stage::Lobby)));
        assert!(create_blocked(&full, "new").is_some_and(|w| w.contains("20 rooms")));
    }

    #[test]
    fn the_list_reads_the_listing_json_the_servers_send() {
        let json = r#"{"max":20,"full":false,"rooms":[
            {"name":"a","players":2,"host":"Ann","stage":"Playing"},
            {"name":"b","players":1,"host":null,"stage":"Lobby"}]}"#;
        let listing: Listing = serde_json::from_str(json).unwrap();
        let lines: Vec<String> = listing.rooms.iter().map(room_line).collect();
        assert_eq!(
            lines,
            ["2 players, playing, host Ann", "1 player, in the lobby"]
        );
        assert_eq!(count_line(&listing), "Rooms (2/20)");
    }
}

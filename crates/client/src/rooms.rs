//! The home page's pure parts: which room the URL names, and what the room
//! list says and allows.

use game::rooms::{Listed, Listing, Stage};

pub use lightrooms::rooms::{clean_room, random_room, room_from_hash};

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

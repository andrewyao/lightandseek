mod common;

use std::time::Duration;

use common::Client;
use futures_util::{SinkExt, StreamExt};
use game::rooms::{Listing, MAX_ROOMS, Stage, is_full};
use game::{LobbyConfig, Replica};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

/// `GET /rooms`, parsed.
async fn listing(addr: std::net::SocketAddr) -> Listing {
    let mut tcp = TcpStream::connect(addr).await.unwrap();
    let req = format!("GET /rooms HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    tcp.write_all(req.as_bytes()).await.unwrap();
    let mut raw = String::new();
    tcp.read_to_string(&mut raw).await.unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").expect("a response");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    serde_json::from_str(body).unwrap()
}

#[tokio::test]
async fn the_room_list_shows_each_room_with_its_players_and_host() {
    let server = common::start().await;
    let addr = server.addr();
    assert!(listing(addr).await.rooms.is_empty());
    let _a = Client::connect_to(addr, "alpha", "ann", None).await;
    let _b = Client::connect_to(addr, "alpha", "bob", None).await;
    let _c = Client::connect_to(addr, "beta", "cy", None).await;
    common::eventually(|| {
        let l = server.rooms().listing();
        l.rooms.first().is_some_and(|r| r.summary.players == 2)
    })
    .await;
    let l = listing(addr).await;
    assert_eq!(l.max, MAX_ROOMS);
    assert!(!l.full);
    let rows: Vec<_> = l
        .rooms
        .iter()
        .map(|r| {
            (
                r.name.as_str(),
                r.summary.players,
                r.summary.host.as_deref(),
            )
        })
        .collect();
    assert_eq!(rows, [("alpha", 2, Some("ann")), ("beta", 1, Some("cy"))]);
    assert!(l.rooms.iter().all(|r| r.summary.stage == Stage::Lobby));
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn past_the_cap_a_new_room_is_refused_but_a_running_one_takes_joins() {
    let server = common::start().await;
    let addr = server.addr();
    let mut held = Vec::new();
    for i in 0..MAX_ROOMS {
        held.push(Client::connect_to(addr, &format!("r{i}"), "p", None).await);
    }
    assert!(listing(addr).await.full);

    let (mut ws, _) = connect_async(format!("ws://{addr}/ws/one-more"))
        .await
        .unwrap();
    ws.send(Message::Binary(
        Replica::hello("late", None).as_bytes().to_vec().into(),
    ))
    .await
    .unwrap();
    let first = timeout(Duration::from_secs(2), ws.next()).await.unwrap();
    let Some(Ok(Message::Binary(b))) = first else {
        panic!("expected the full frame, got {first:?}");
    };
    assert!(is_full(&b));
    assert_eq!(server.rooms().live_count(), MAX_ROOMS);

    let joined = Client::connect_to(addr, "r0", "q", None).await;
    assert_eq!(joined.rep.view(0.0).roster.len(), 2);
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn the_last_player_to_leave_ends_the_room_at_once() {
    // A long linger, so only the leave can stop the room in time.
    let server = common::start_lingering(Duration::from_secs(60)).await;
    let addr = server.addr();
    let mut a = Client::connect_to(addr, "solo", "ann", None).await;
    let mut b = Client::connect_to(addr, "solo", "bob", None).await;
    a.send(&Replica::leave()).await;
    a.closed().await;
    common::eventually(|| {
        server
            .rooms()
            .listing()
            .rooms
            .first()
            .is_some_and(|r| r.summary.players == 1 && r.summary.host.as_deref() == Some("bob"))
    })
    .await;
    b.send(&Replica::leave()).await;
    b.closed().await;
    common::eventually(|| server.rooms().live_count() == 0).await;
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn the_room_list_carries_the_host_s_player_count_as_capacity() {
    let server = common::start().await;
    let addr = server.addr();
    let mut a = Client::connect_to(addr, "alpha", "ann", None).await;
    let players = LobbyConfig::default().players + 1;
    a.send(&Replica::configure(LobbyConfig {
        players,
        ..LobbyConfig::default()
    }))
    .await;
    common::eventually(|| {
        let l = server.rooms().listing();
        l.rooms
            .first()
            .is_some_and(|r| r.summary.capacity == Some(players))
    })
    .await;
    let l = listing(addr).await;
    assert_eq!(l.rooms[0].summary.capacity, Some(players));
    server.shutdown().await.unwrap();
}

/// The home page hides full and playing rooms, but a shared link to one
/// still lets its reader in.
#[tokio::test]
async fn a_link_opens_a_full_room_and_a_round_in_progress() {
    let server = common::start().await;
    let addr = server.addr();
    let mut ann = Client::connect_to(addr, "room-1", "ann", None).await;
    ann.send(&Replica::configure(LobbyConfig {
        players: 2,
        ..LobbyConfig::default()
    }))
    .await;
    common::eventually(|| {
        let l = server.rooms().listing();
        l.rooms
            .first()
            .is_some_and(|r| r.summary.capacity == Some(2))
    })
    .await;
    let _bob = Client::connect_to(addr, "room-1", "bob", None).await;
    let cy = Client::connect_to(addr, "room-1", "cy", None).await;
    assert_eq!(cy.view().roster.len(), 3);

    ann.send(&Replica::start()).await;
    common::eventually(|| {
        let l = server.rooms().listing();
        l.rooms
            .first()
            .is_some_and(|r| r.summary.stage == Stage::Playing)
    })
    .await;
    let mut dee = Client::connect_to(addr, "room-1", "dee", None).await;
    common::play(&mut [&mut dee], 5, |c| c[0].view().world.is_some()).await;
    assert!(dee.view().me.is_none(), "a late guest watches");
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_link_to_a_room_everyone_left_opens_it_again_with_you_as_host() {
    let server = common::start().await;
    let addr = server.addr();
    let mut ann = Client::connect_to(addr, "den", "ann", None).await;
    ann.send(&Replica::leave()).await;
    ann.closed().await;
    common::eventually(|| server.rooms().live_count() == 0).await;
    let bob = Client::connect_to(addr, "den", "bob", None).await;
    let view = bob.view();
    assert_eq!(view.host, Some(view.you));
    server.shutdown().await.unwrap();
}

/// Ann's connection is lost until her room closes. Ben opens the room again,
/// and then her tab comes back.
#[tokio::test]
async fn a_player_back_in_a_reopened_room_takes_nobody_s_seat() {
    let server = common::start_lingering(Duration::ZERO).await;
    let addr = server.addr();
    let ann = Client::connect_to(addr, "den", "ann", None).await;
    let (id, key) = (ann.rep.you(), ann.rep.key());
    drop(ann);
    common::eventually(|| server.rooms().live_count() == 0).await;

    let mut ben = Client::connect_to(addr, "den", "ben", None).await;
    assert_eq!(
        ben.rep.you(),
        id,
        "each new room counts from the same number"
    );
    assert_ne!(ben.rep.key(), key);
    let ann = Client::connect_to(addr, "den", "ann", Some(key)).await;
    assert_ne!(ann.rep.you(), id);
    assert_eq!(ann.view().host, Some(id));

    common::play(&mut [&mut ben], 5, |c| c[0].view().roster.len() == 2).await;
    let view = ben.view();
    assert_eq!((view.you, view.host), (id, Some(id)));
    let names: Vec<_> = view.roster.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["ben", "ann"]);
    server.shutdown().await.unwrap();
}

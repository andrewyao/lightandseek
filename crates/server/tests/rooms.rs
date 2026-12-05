mod common;

use std::time::Duration;

use common::Client;
use futures_util::{SinkExt, StreamExt};
use game::Replica;
use game::rooms::{Listing, MAX_ROOMS, Stage, is_full};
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

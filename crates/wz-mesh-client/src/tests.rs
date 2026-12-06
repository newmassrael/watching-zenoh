// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;

/// A port of the loopback no socket holds now.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("the host lends a port")
        .port()
}

/// A node a client can connect to: a peer of this process listening on the loopback at `port`.
fn open_node(port: u16) -> Session {
    let mut config = Config::default();
    for (key, value) in [
        ("mode", "\"peer\"".to_string()),
        ("listen/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ("scouting/multicast/enabled", "false".to_string()),
    ] {
        config.insert_json5(key, &value).expect("a node's key");
    }
    zenoh::open(config).wait().expect("the node opens")
}

#[test]
fn a_client_with_no_endpoint_is_refused_before_a_session_opens() {
    match WzClient::connect(&[]) {
        Err(why) => assert!(why.message.contains("no endpoint"), "{why}"),
        Ok(_) => panic!("a client opened with nothing to connect to"),
    }
}

#[test]
fn an_endpoint_nothing_listens_on_is_named_in_the_refusal() {
    // Port 1 is reserved and nothing of ours listens there.
    match WzClient::connect(&["tcp/127.0.0.1:1"]) {
        Err(why) => assert!(
            why.message.contains("tcp/127.0.0.1:1") && why.message.contains("no endpoint"),
            "{why}"
        ),
        Ok(_) => panic!("a client opened against a port nothing listens on"),
    }
}

/// A client's configuration is a client's, dials what it was given and scouts nothing. Turned red
/// by a configuration that leaves scouting on or names another mode.
#[test]
fn a_client_config_names_its_endpoints_and_does_not_scout() {
    let config = client_config(&["tcp/127.0.0.1:7447", "tcp/10.0.0.2:7447"]).expect("a config");
    let endpoints = config.get_json("connect/endpoints").expect("the endpoints");
    assert!(
        endpoints.contains("127.0.0.1:7447") && endpoints.contains("10.0.0.2:7447"),
        "{endpoints}"
    );
    assert_eq!(config.get_json("mode").expect("the mode"), "\"client\"");
    assert_eq!(
        config
            .get_json("scouting/multicast/enabled")
            .expect("the scouting"),
        "false"
    );
}

/// The room a blocking put waits for is the configuration's: upstream's default of 5 s
/// (`DEFAULT_CONFIG.json5` @ `wait_before_close: 5000000,`), and what a document states instead.
/// Turned red by a client that judges its puts by a room of its own.
#[test]
fn a_client_reads_the_room_its_puts_wait_for() {
    let config = client_config(&["tcp/127.0.0.1:7447"]).expect("a config");
    assert_eq!(room_of(&config).expect("the room"), Duration::from_secs(5));
    let mut stated = config;
    stated
        .insert_json5(WAIT_BEFORE_CLOSE, "1000")
        .expect("a room stated");
    assert_eq!(
        room_of(&stated).expect("the room"),
        Duration::from_millis(1)
    );
}

/// A put that waited its whole room is not reported as sent, and is retryable; one under it is
/// sent; a refusal on an ended session is terminal and any other retryable. Turned red by a
/// judge that trusts the `Ok` of a put that waited out its room.
#[test]
fn a_put_that_waited_its_whole_room_is_not_reported_as_sent() {
    let room = Duration::from_secs(5);
    assert_eq!(
        judge_put(Ok(()), Duration::from_millis(1), room, false),
        Ok(())
    );
    assert_eq!(
        judge_put(Ok(()), room - Duration::from_millis(1), room, false),
        Ok(())
    );
    let refused = judge_put(Ok(()), room, room, false).expect_err("a put that waited the room");
    assert!(refused.retryable, "{refused:?}");
    assert!(refused.message.contains("no room"), "{refused:?}");
    let ended = judge_put(Err("closed".to_string()), Duration::ZERO, room, true)
        .expect_err("a put on an ended session");
    assert!(!ended.retryable, "{ended:?}");
    assert_eq!(ended.message, SESSION_ENDED);
    let other = judge_put(Err("congested".to_string()), Duration::ZERO, room, false)
        .expect_err("a refused put");
    assert!(other.retryable, "{other:?}");
}

/// A client whose node closes is told once, after its own session is closed, so it does not dial
/// the node again behind the binding and a later put is refused as terminal; a second watch of the
/// end is refused, and one asked for after the end is too. The CONTROL is the put and the silence
/// while the node is up. Turned red by a client that tells the end without closing its session
/// (which then dials again), or that is never told.
#[test]
fn a_client_whose_node_goes_is_told_and_does_not_reach_it_again() {
    let port = free_port();
    let node = open_node(port);
    let mut client =
        WzClient::connect(&[&format!("tcp/127.0.0.1:{port}")]).expect("the client connects");
    let (told, notices) = std_mpsc::channel();
    client
        .on_session_end(move |words| {
            let _ = told.send(words);
        })
        .expect("the end is watched");
    assert!(
        client.on_session_end(|_| {}).is_err(),
        "a second watch of the end"
    );
    client
        .put("wz/mesh/end", b"before")
        .expect("CONTROL: a put while the node is up");
    assert!(
        notices.recv_timeout(Duration::from_millis(200)).is_err(),
        "CONTROL: an end told while the node is up"
    );

    node.close().wait().expect("the node closes");
    let words = notices
        .recv_timeout(Duration::from_secs(10))
        .expect("the end is told");
    assert_eq!(words, LINK_CLOSED);
    assert!(
        client.session.is_closed(),
        "the session was told ended and left open"
    );
    let refused = client
        .put("wz/mesh/end", b"after")
        .expect_err("a put on an ended session");
    assert!(!refused.retryable, "{refused:?}");
    assert!(
        client.on_session_end(|_| {}).is_err(),
        "a watch asked for after the end"
    );
}

/// A client that is dropped closes its session and is not told its own close. The CONTROL is the
/// node, which is still up. Turned red by a drop that tells the binding the session ended.
#[test]
fn a_dropped_client_is_not_told_its_own_close() {
    let port = free_port();
    let node = open_node(port);
    let mut client =
        WzClient::connect(&[&format!("tcp/127.0.0.1:{port}")]).expect("the client connects");
    let (told, notices) = std_mpsc::channel();
    client
        .on_session_end(move |words| {
            let _ = told.send(words);
        })
        .expect("the end is watched");
    drop(client);
    assert!(
        notices.recv_timeout(Duration::from_millis(500)).is_err(),
        "a dropped client was told its session ended"
    );
    assert!(!node.is_closed(), "CONTROL: the node is up");
}

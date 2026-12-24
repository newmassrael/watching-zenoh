// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The accept loop on a socket. What a connection does with a request is judged on a stream in the
//! simulated world (`src/tests.rs`). The runtime is of several threads because a session refuses to
//! close on any other.

use std::net::SocketAddr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use zenoh::Session;

/// A peer that scouts nothing, whose admin space is on.
async fn peer() -> Session {
    let mut config = zenoh::Config::default();
    for (key, value) in [
        ("mode", "\"peer\""),
        ("scouting/multicast/enabled", "false"),
        ("adminspace/enabled", "true"),
    ] {
        config.insert_json5(key, value).expect("a peer's key");
    }
    zenoh::open(config).await.expect("the peer opens")
}

/// What the bridge at `addr` answers `request` with, its connection read to its end.
async fn answer(addr: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.expect("connects");
    stream.write_all(request.as_bytes()).await.expect("asks");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.expect("reads");
    raw
}

/// A client that connects and asks nothing keeps no other waiting. Turned red by a loop that
/// serves a connection before it accepts the next, which ends in no answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_silent_client_keeps_no_other_waiting() {
    let session = peer().await;
    let heard = session
        .declare_subscriber("demo/data")
        .await
        .expect("hears");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let addr = listener.local_addr().expect("its address");
    let serving = tokio::spawn(wz_rest::serve_on(listener, session.clone()));

    let _silent = TcpStream::connect(addr).await.expect("connects");
    let raw = answer(
        addr,
        "PUT /demo/data HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhello",
    )
    .await;
    assert!(raw.starts_with("HTTP/1.1 200 "), "{raw}");
    let sample = heard.recv_async().await.expect("the sample");
    assert_eq!(sample.payload().to_bytes().as_ref(), b"hello");

    serving.abort();
    let stopped = serving.await.expect_err("the loop never returns by itself");
    assert!(stopped.is_cancelled(), "{stopped}");
    session.close().await.expect("closes");
}

/// The bridge is the plugin `rest` of its node from before its first answer until its loop is
/// dropped, with the address the listener was given for port 0, as `zenoh-plugin-rest` reports
/// itself through its `adminspace_getter`
/// (`plugins/zenoh-plugin-rest/src/lib.rs` @ `fn adminspace_getter<'a>(`). Turned red by a plugin
/// started after the first accept, by a `port` of the address asked for, or by one left started.
#[cfg(feature = "adminspace-plugins-handlers")]
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_bridge_reports_itself_on_its_nodes_adminspace_while_it_serves() {
    use std::collections::BTreeMap;

    use serde_json::json;
    use wz_rest::admin::PLUGIN_ID;

    let long_version = env!("WZ_PLUGIN_LONG_VERSION");
    let session = peer().await;
    let node = format!("@/{}/peer", session.zid());
    let record_key = format!("{node}/plugins/{PLUGIN_ID}");
    let status = format!("{node}/status/plugins/{PLUGIN_ID}");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let addr = listener.local_addr().expect("its address");
    let serving = tokio::spawn(wz_rest::serve_on(listener, session.clone()));

    let raw = answer(addr, &format!("GET /{node}/** HTTP/1.1\r\nHost: x\r\n\r\n")).await;
    let (head, body) = raw.split_once("\r\n\r\n").expect("a response's head");
    assert!(head.starts_with("HTTP/1.1 200 "), "{head}");
    let replies: Vec<serde_json::Value> = serde_json::from_str(body).expect("a JSON array");
    let values: BTreeMap<&str, &serde_json::Value> = replies
        .iter()
        .map(|reply| (reply["key"].as_str().expect("a key"), &reply["value"]))
        .collect();

    let record = values
        .get(record_key.as_str())
        .unwrap_or_else(|| panic!("the node lists the bridge ({values:?})"));
    for (member, value) in [
        ("name", PLUGIN_ID),
        ("id", PLUGIN_ID),
        ("version", env!("CARGO_PKG_VERSION")),
        ("long_version", long_version),
        ("path", "__static_lib__"),
        ("state", "Started"),
    ] {
        assert_eq!(record[member], value, "{member} of {record}");
    }
    for (leaf, value) in [
        ("__path__", json!("__static_lib__")),
        ("version", json!(long_version)),
        ("port", json!({ "http_port": addr.to_string() })),
    ] {
        assert_eq!(
            values.get(format!("{status}/{leaf}").as_str()),
            Some(&&value),
            "{leaf} in {values:?}"
        );
    }

    serving.abort();
    let stopped = serving.await.expect_err("the loop never returns by itself");
    assert!(stopped.is_cancelled(), "{stopped}");
    let replies = session.get(format!("{node}/**")).await.expect("asks");
    let mut left = Vec::new();
    while let Ok(reply) = replies.recv_async().await {
        let sample = reply.result().expect("a sample, not an error");
        left.push(sample.key_expr().as_str().to_owned());
    }
    assert!(!left.is_empty(), "CONTROL: the node still answers");
    assert!(
        left.iter()
            .all(|key| *key != record_key && !key.starts_with(&status)),
        "a bridge that stopped is not reported ({left:?})"
    );
    session.close().await.expect("closes");
}

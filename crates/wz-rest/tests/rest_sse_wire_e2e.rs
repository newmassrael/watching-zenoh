// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(feature = "rest-sse-subscribe")]

//! End-to-end WIRE proof of the SSE half: an HTTP client opens a
//! `GET … Accept: text/event-stream` against a `wz_rest::serve_on` bridge on
//! one session of wz's Rust API; a SEPARATE session over a real loopback TCP link
//! publishes; the
//! bridge's SSE subscriber receives the push over the wire and streams it to the
//! client as `event: PUT\ndata: {…}\n\n`.
//!
//! Routes the whole path across two DISTINCT sessions (not loopback), so a
//! streamed event PROVES the subscriber declaration propagated over the wire AND
//! the remote push routed back through the SSE subscriber — the streaming twin
//! of the request/response wire test.
//!
//! ## Non-flakiness ([[feedback-no-flaky-ever]])
//!
//! The publisher routes to the bridge's subscriber only once the bridge's
//! subscriber declaration (made when the SSE GET is accepted) has propagated
//! to the publishing session. The publish is RE-ISSUED on a poll
//! cadence until the client reads the event; over loopback that is the first or
//! second attempt, and the retry only absorbs propagation latency (the assertion
//! still requires the real streamed event within the budget).

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use zenoh::bytes::Encoding;
use zenoh::{Config, Session};

const SSE_KEY: &str = "demo/rest/sse";
const PAYLOAD: &[u8] = b"sse-hello";

/// A port of the loopback no socket holds now.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("the host lends a port")
        .port()
}

/// A peer of this process that scouts nothing, listening on `listen` or
/// dialling `connect`.
async fn open_peer(listen: Option<u16>, connect: Option<u16>) -> Session {
    let mut config = Config::default();
    let mut keys = vec![
        ("mode", "\"peer\"".to_string()),
        ("scouting/multicast/enabled", "false".to_string()),
    ];
    if let Some(port) = listen {
        keys.push(("listen/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")));
    }
    if let Some(port) = connect {
        keys.push(("connect/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")));
    }
    for (key, value) in keys {
        config.insert_json5(key, &value).expect("a peer's key");
    }
    zenoh::open(config).await.expect("the peer opens")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rest_sse_streams_a_remote_publish_as_an_event() {
    let http_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind http");
    let http_addr = http_listener.local_addr().expect("http addr");

    // ── The PUBLISHER session listens; the BRIDGE session dials it and declares
    //    the SSE subscriber on GET.
    let port = free_port();
    let publisher = open_peer(Some(port), None).await;
    let session_bridge = open_peer(None, Some(port)).await;
    let serve = tokio::spawn(wz_rest::serve_on(http_listener, session_bridge.clone()));

    let scenario = async move {
        // Open the SSE stream.
        let mut stream = TcpStream::connect(http_addr).await.expect("connect http");
        let get =
            format!("GET /{SSE_KEY} HTTP/1.1\r\nHost: x\r\nAccept: text/event-stream\r\n\r\n");
        stream.write_all(get.as_bytes()).await.expect("write GET");
        stream.flush().await.expect("flush GET");

        // Re-publish on a poll cadence until the client reads a PUT event
        // carrying the payload (absorbs DeclSubscriber propagation).
        let mut buf: Vec<u8> = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut found = false;
        let payload_str = std::str::from_utf8(PAYLOAD).unwrap();
        'outer: for _ in 0..200 {
            // R311y501 — publish WITH an encoding. The rendered `value` is
            // encoding-driven (zenoh's rule), so an unencoded publish is
            // `zenoh/bytes` and renders base64; `text/plain` is what makes the
            // bare-string assertion below the right expectation.
            let _ = publisher
                .put(SSE_KEY, PAYLOAD)
                .encoding(Encoding::TEXT_PLAIN)
                .await;
            for _ in 0..4 {
                match tokio::time::timeout(Duration::from_millis(50), stream.read(&mut tmp)).await {
                    Ok(Ok(0)) => break 'outer, // server closed
                    Ok(Ok(n)) => buf.extend_from_slice(&tmp[..n]),
                    Ok(Err(_)) => break 'outer, // socket error
                    Err(_) => {}                // no data yet
                }
                let text = String::from_utf8_lossy(&buf);
                if text.contains("event: PUT") && text.contains(payload_str) {
                    found = true;
                    break 'outer;
                }
            }
        }

        let text = String::from_utf8_lossy(&buf).into_owned();
        assert!(
            found,
            "the SSE stream delivered a PUT event with the payload: {text}"
        );
        assert!(
            text.starts_with("HTTP/1.1 200"),
            "the SSE response is 200 OK: {text}"
        );
        assert!(
            text.contains("text/event-stream"),
            "the SSE response is text/event-stream: {text}"
        );
        assert!(
            text.contains(SSE_KEY),
            "the SSE data carries the sample keyexpr: {text}"
        );
        // R311y501 — the published encoding travelled the wire and selected the
        // bare-string rendering branch.
        assert!(
            text.contains("\"encoding\":\"text/plain\""),
            "the SSE data carries the wire encoding: {text}"
        );
        assert!(
            text.contains(&format!("\"value\":\"{payload_str}\"")),
            "text/plain renders the value as a bare JSON string: {text}"
        );
    };

    tokio::time::timeout(Duration::from_secs(120), scenario)
        .await
        .expect("the scenario ended within its bound");

    serve.abort();
}

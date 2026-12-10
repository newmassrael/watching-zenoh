// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! End-to-end proof that the REST bridge reports itself on its node's admin space while it serves,
//! as `zenoh-plugin-rest` does through its `adminspace_getter`
//! (`plugins/zenoh-plugin-rest/src/lib.rs` @ `fn adminspace_getter<'a>(`).
//!
//! An HTTP client asks through the bridge for its own node's admin subtree: the GET goes in over
//! HTTP/1.1, becomes a query of the bridge's session, is answered by that session's admin space,
//! and comes back as the bridge's JSON reply array. The bridge is the started plugin `rest` of the
//! node while it accepts, so what comes back is the bridge as its node reports it.
//!
//! ## What each assertion can fail on
//!
//! - **The record exists at all.** A node with no such plugin answers nothing under
//!   `plugins/rest` and `status/plugins/rest/**`.
//! - **The `port` body carries the bound address.** The test binds port 0, so a body of the
//!   requested address would report `:0` here and pass every shape assertion. The address it must
//!   match is read back out of the listener.
//! - **It is reported only while the bridge serves.** Once the accept loop is cancelled, the same
//!   node is asked again, directly, and answers nothing of the bridge.
//!
//! The plugin is started when the accept loop starts, which the spawned task reaches a little
//! after the listener is bound, so the GET is asked again until the record is in its answer; the
//! assertions are on that answer.

#![cfg(feature = "adminspace-plugins-handlers")]

use std::collections::BTreeMap;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use wz_rest::admin::PLUGIN_ID;

/// The bridge's long version, which its build script handed this package's targets.
const LONG_VERSION: &str = env!("WZ_PLUGIN_LONG_VERSION");
/// The bridge's version, its crate's.
const REST_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Send one raw HTTP request to `addr` and read the whole response (the bridge
/// replies `Connection: close`, so read to EOF). Returns `(status, body)`.
async fn http(addr: std::net::SocketAddr, request: &[u8]) -> (u16, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).await.expect("connect http");
    stream.write_all(request).await.expect("write request");
    stream.flush().await.expect("flush request");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read response");

    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("response has a header terminator");
    let head = &raw[..split];
    let body = raw[split + 4..].to_vec();
    let status: u16 = std::str::from_utf8(head)
        .expect("ascii head")
        .lines()
        .next()
        .expect("status line")
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .expect("status code");
    (status, body)
}

fn get(path: &str) -> Vec<u8> {
    format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").into_bytes()
}

/// The bridge's JSON reply array, each sample's `value` by its `key`.
fn values_by_key(body: &[u8]) -> BTreeMap<String, serde_json::Value> {
    let replies: Vec<serde_json::Value> =
        serde_json::from_slice(body).expect("the bridge answers a JSON array");
    replies
        .into_iter()
        .map(|reply| {
            let key = reply["key"].as_str().expect("a reply has a key").to_owned();
            (key, reply["value"].clone())
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_bridge_reports_itself_on_its_nodes_adminspace_while_it_serves() {
    let session = {
        let mut config = zenoh::Config::default();
        for (key, value) in [
            ("mode", "\"peer\""),
            ("scouting/multicast/enabled", "false"),
            ("adminspace/enabled", "true"),
        ] {
            config.insert_json5(key, value).expect("a peer's key");
        }
        zenoh::open(config)
            .await
            .expect("the bridge's session opens")
    };
    let zid = session.zid().to_string();
    let node = format!("@/{zid}/peer");
    let record_key = format!("{node}/plugins/{PLUGIN_ID}");
    let status = format!("{node}/status/plugins/{PLUGIN_ID}");

    // Port 0: the record must report what the OS assigned, not what was asked
    // for. Bound here so this test knows the answer independently of the record.
    let http_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind http");
    let http_addr = http_listener.local_addr().expect("http addr");
    let serve = tokio::spawn(wz_rest::serve_on(http_listener, session.clone()));

    let mut values = BTreeMap::new();
    for _ in 0..100 {
        let (code, body) = http(http_addr, &get(&format!("/{node}/**"))).await;
        assert_eq!(code, 200, "admin GET answered");
        values = values_by_key(&body);
        if values.contains_key(&record_key) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // The record: the bridge's own versions, a plugin built into the program, started.
    let record = values
        .get(&record_key)
        .unwrap_or_else(|| panic!("the node lists the bridge ({values:?})"));
    assert_eq!(record["name"], PLUGIN_ID, "{record}");
    assert_eq!(record["id"], PLUGIN_ID, "{record}");
    assert_eq!(record["version"], REST_VERSION, "{record}");
    assert_eq!(record["long_version"], LONG_VERSION, "{record}");
    assert_eq!(record["path"], "__static_lib__", "{record}");
    assert_eq!(record["state"], "Started", "{record}");

    // The plugin's part of the space: its path, then the two leaves the bridge answers.
    assert_eq!(
        values.get(&format!("{status}/__path__")),
        Some(&serde_json::json!("__static_lib__")),
        "{values:?}"
    );
    assert_eq!(
        values.get(&format!("{status}/version")),
        Some(&serde_json::json!(LONG_VERSION)),
        "the version leaf carries the bridge's git version ({values:?})"
    );
    assert_eq!(
        values.get(&format!("{status}/port")),
        Some(&serde_json::json!({ "http_port": http_addr.to_string() })),
        "the port leaf carries the bound address {http_addr} ({values:?})"
    );

    // The bridge stops, and its node no longer reports it.
    serve.abort();
    let _ = serve.await;
    let replies = session
        .get(format!("{node}/**"))
        .await
        .expect("the node is asked");
    let mut left = Vec::new();
    while let Ok(reply) = replies.recv_async().await {
        if let Ok(sample) = reply.result() {
            left.push(sample.key_expr().as_str().to_owned());
        }
    }
    assert!(
        !left.is_empty(),
        "the node still answers its admin space ({left:?})"
    );
    assert!(
        left.iter()
            .all(|key| key != &record_key && !key.starts_with(&status)),
        "a bridge that stopped is not reported ({left:?})"
    );
    session.close().await.expect("the session closes");
}

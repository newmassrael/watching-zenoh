// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! End-to-end WIRE proof of the REST bridge: an HTTP client drives `PUT` / `GET`
//! / `DELETE` against a `wz_rest::serve_on` bridge running on one session of
//! wz's Rust API, and a SEPARATE session connected over a real loopback TCP link
//! answers — a subscriber receives the `PUT`/`DELETE` and a queryable answers
//! the `GET`.
//!
//! ## Why the WIRE path (not loopback)
//!
//! A single-session test would pass on the session's own local delivery even
//! if nothing left it. Routing every op across two DISTINCT sessions over TCP
//! means a `PUT` reaching the remote subscriber, and a `GET` returning the
//! remote queryable's reply, are what crossed the wire.
//!
//! ## Non-flakiness ([[feedback-no-flaky-ever]])
//!
//! A put/get routes to the peer only once that peer's subscriber / queryable
//! declaration has propagated to the bridge session. Rather than a fixed settle sleep, each op is RE-ISSUED on a
//! poll cadence until its effect is observed; over loopback that is the first or
//! second attempt, and the retry only absorbs propagation latency (the assertion
//! still requires the real remote effect within the budget).

use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use zenoh::bytes::Encoding;
use zenoh::sample::SampleKind;
use zenoh::time::{Timestamp, TimestampId, NTP64};
use zenoh::{Config, Session};

const DATA_KEY: &str = "demo/rest/data";
const QUERY_KEY: &str = "demo/rest/query";
const PUT_BODY: &[u8] = b"hello-from-rest";
const REPLY_PAYLOAD: &[u8] = b"rest-bridge-reply";
/// R311y501 — the NTP64 word + id the queryable stamps its reply with. Read
/// back out of the rendered JSON as zenoh's `<ntp64>/<zid-hex>` Display, so the
/// literal below is the wire-round-tripped expectation, not a re-derivation.
const REPLY_TS_TIME: u64 = 7669276098242084704;
const REPLY_TS_ZID: &[u8] = &[0x1a, 0x2b, 0x3c];
/// The id's Display — LITTLE-ENDIAN, so the bytes read back reversed. Spelled
/// out rather than computed so a change in the rendering fails here instead of
/// silently agreeing with itself.
const REPLY_TS_JSON: &str = "\"7669276098242084704/3c2b1a\"";

/// R311y501 — what an inbound query CARRIED, copied out of the queryable: the
/// forwarded request body and its encoding.
struct SeenQuery {
    payload: Option<Vec<u8>>,
    encoding: Option<String>,
}

/// A sample the answerer's subscriber received, copied out of the callback.
#[derive(Clone)]
struct Received {
    kind: SampleKind,
    payload: Vec<u8>,
}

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

/// Send one raw HTTP request to `addr` and read the whole response (the server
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
    let status_line = std::str::from_utf8(head)
        .expect("ascii head")
        .lines()
        .next()
        .expect("status line");
    let status: u16 = status_line
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .expect("status code");
    (status, body)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rest_bridge_put_get_delete_traverse_the_wire() {
    // ── The HTTP listener the bridge serves on (bound here so the test knows
    //    the port; handed to serve_on).
    let http_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind http");
    let http_addr = http_listener.local_addr().expect("http addr");

    // ── The two sessions: the answerer listens, the bridge's dials it.
    let port = free_port();
    let session_acc = open_peer(Some(port), None).await;
    let session_bridge = open_peer(None, Some(port)).await;

    // ── ANSWERER session: a subscriber on DATA_KEY (records Put/Delete) + a
    //    queryable on QUERY_KEY (replies REPLY_PAYLOAD). Handles held for the
    //    whole test (dropping would undeclare).
    let received: Arc<StdMutex<Vec<Received>>> = Arc::new(StdMutex::new(Vec::new()));
    let received_cb = Arc::clone(&received);
    let _subscriber = session_acc
        .declare_subscriber(DATA_KEY)
        .callback(move |sample| {
            received_cb.lock().unwrap().push(Received {
                kind: sample.kind(),
                payload: sample.payload().to_bytes().into_owned(),
            });
        })
        .await
        .expect("the answerer declares the subscriber");
    let seen_queries: Arc<StdMutex<Vec<SeenQuery>>> = Arc::new(StdMutex::new(Vec::new()));
    let seen_query_cb = Arc::clone(&seen_queries);
    let queryable = session_acc
        .declare_queryable(QUERY_KEY)
        .await
        .expect("the answerer declares the queryable");
    let answer = tokio::spawn(async move {
        let stamp = Timestamp::new(
            NTP64(REPLY_TS_TIME),
            TimestampId::try_from(REPLY_TS_ZID).expect("an id of three bytes"),
        );
        while let Ok(query) = queryable.recv_async().await {
            // R311y501 — record what the query CARRIED, so the body ->
            // query-value forwarding is asserted on the far side of a real
            // wire hop rather than at the builder.
            seen_query_cb.lock().unwrap().push(SeenQuery {
                payload: query.payload().map(|p| p.to_bytes().into_owned()),
                encoding: query.encoding().map(ToString::to_string),
            });
            // R311y501 — reply with the FULL stored-value metadata, so the GET
            // exercises the whole rendering path: the encoding selects the
            // `value` branch (`text/plain` -> a bare JSON string, where the
            // default `zenoh/bytes` would render base64), and the timestamp
            // must come back as zenoh's `<ntp64>/<zid-hex>`.
            query
                .reply(QUERY_KEY, REPLY_PAYLOAD)
                .encoding(Encoding::TEXT_PLAIN)
                .timestamp(stamp)
                .await
                .expect("the answerer replies");
        }
    });

    // ── BRIDGE session: serves HTTP-originated get/put/delete.
    let serve = tokio::spawn(wz_rest::serve_on(http_listener, session_bridge.clone()));

    let received_scn = Arc::clone(&received);
    let scenario = async move {
        // 1. PUT until the remote subscriber records the Put. Re-PUT absorbs
        //    the subscriber declaration's propagation.
        let put_req = format!(
            "PUT /{DATA_KEY} HTTP/1.1\r\nHost: x\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n",
            PUT_BODY.len()
        );
        let mut put_bytes = put_req.into_bytes();
        put_bytes.extend_from_slice(PUT_BODY);
        let mut put_ok = false;
        'put: for _ in 0..120 {
            let (status, _) = http(http_addr, &put_bytes).await;
            assert_eq!(status, 200, "PUT returns 200");
            for _ in 0..4 {
                if received_scn
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|r| r.kind == SampleKind::Put && r.payload == PUT_BODY)
                {
                    put_ok = true;
                    break 'put;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }
        assert!(
            put_ok,
            "the PUT payload reached the remote subscriber over the wire"
        );

        // 2. GET until the JSON body carries the remote queryable's reply: the
        //    query crossed the wire and its end came back.
        let get_req = format!("GET /{QUERY_KEY} HTTP/1.1\r\nHost: x\r\n\r\n");
        let reply_str = std::str::from_utf8(REPLY_PAYLOAD).unwrap();
        let mut got = None;
        for _ in 0..120 {
            let (status, body) = http(http_addr, get_req.as_bytes()).await;
            assert_eq!(status, 200, "GET returns 200");
            let text = String::from_utf8_lossy(&body).into_owned();
            if text.contains(reply_str) {
                got = Some(text);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let body = got.expect("the GET returned the remote queryable's reply as JSON");
        assert!(
            body.trim_start().starts_with('['),
            "GET body is a JSON array: {body}"
        );
        assert!(
            body.contains(QUERY_KEY),
            "the reply JSON carries the reply keyexpr: {body}"
        );
        // R311y501 — the encoding travelled the wire and selected the string
        // branch (a `zenoh/bytes` reply would have rendered base64 here).
        assert!(
            body.contains("\"encoding\":\"text/plain\""),
            "the reply JSON carries the wire encoding: {body}"
        );
        assert!(
            body.contains(&format!("\"value\":\"{reply_str}\"")),
            "text/plain renders the value as a bare JSON string: {body}"
        );
        // ...and so did the timestamp, rendered as zenoh's uhlc Display.
        assert!(
            body.contains(&format!("\"timestamp\":{REPLY_TS_JSON}")),
            "the reply JSON carries the wire timestamp as <ntp64>/<zid-hex>: {body}"
        );

        // 3. DELETE, then poll for the remote subscriber's Del.
        let del_req = format!("DELETE /{DATA_KEY} HTTP/1.1\r\nHost: x\r\n\r\n");
        let (status, _) = http(http_addr, del_req.as_bytes()).await;
        assert_eq!(status, 200, "DELETE returns 200");
        let mut del_ok = false;
        for _ in 0..80 {
            if received_scn
                .lock()
                .unwrap()
                .iter()
                .any(|r| r.kind == SampleKind::Delete)
            {
                del_ok = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(
            del_ok,
            "the DELETE reached the remote subscriber as a Del over the wire"
        );

        // 4. R311y501 — `Accept: text/html` renders the definition list.
        let html_req = format!("GET /{QUERY_KEY} HTTP/1.1\r\nHost: x\r\nAccept: text/html\r\n\r\n");
        let (status, html_body) = http(http_addr, html_req.as_bytes()).await;
        assert_eq!(status, 200, "the HTML GET returns 200");
        let html = String::from_utf8_lossy(&html_body).into_owned();
        assert_eq!(
            html,
            format!("<dl>\n<dt>{QUERY_KEY}</dt>\n<dd>{reply_str}</dd>\n\n</dl>\n"),
            "the HTML rendering is upstream's <dl>/<dt>/<dd> shape"
        );

        // 5. R311y501 — a GET BODY is forwarded to the queryable as the query
        //    VALUE, with its Content-Type as the encoding. Asserted on what the
        //    REMOTE queryable saw, so a value the builder kept and the wire lost
        //    cannot satisfy this.
        const QUERY_BODY: &str = "selector-body-payload";
        let body_req = format!(
            "GET /{QUERY_KEY} HTTP/1.1\r\nHost: x\r\nContent-Type: text/plain\r\n\
             Content-Length: {}\r\n\r\n{QUERY_BODY}",
            QUERY_BODY.len()
        );
        let mut carried = false;
        for _ in 0..80 {
            let (status, _) = http(http_addr, body_req.as_bytes()).await;
            assert_eq!(status, 200, "the body-carrying GET returns 200");
            if seen_queries.lock().unwrap().iter().any(|q| {
                q.payload.as_deref() == Some(QUERY_BODY.as_bytes())
                    && q.encoding.as_deref() == Some("text/plain")
            }) {
                carried = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let seen = seen_queries.lock().unwrap();
        assert!(
            carried,
            "the GET body reached the remote queryable as the query value with \
             its Content-Type encoding; saw {:?}",
            seen.iter()
                .map(|q| (
                    q.payload
                        .as_ref()
                        .map(|p| String::from_utf8_lossy(p).into_owned()),
                    q.encoding.clone()
                ))
                .collect::<Vec<_>>()
        );
        // Guard the discrimination: the EARLIER bodyless GETs must have carried
        // no value, or "the body arrived" would be indistinguishable from "the
        // bridge always sends one".
        assert!(
            seen.iter().any(|q| q.payload.is_none()),
            "a bodyless GET forwards NO query value"
        );
    };

    tokio::time::timeout(Duration::from_secs(120), scenario)
        .await
        .expect("the scenario ended within its bound");

    serve.abort();
    answer.abort();
}

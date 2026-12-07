// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! End-to-end proof that the REST bridge's record ADVERTISES IT on an
//! adminspace, the wz analogue of `zenoh-plugin-rest`'s `adminspace_getter`
//! (`plugins/zenoh-plugin-rest/src/lib.rs` @ `fn adminspace_getter<'a>(`).
//!
//! An HTTP client asks through the bridge for a node's admin subtree: the GET
//! goes in over HTTP/1.1, becomes a query of the bridge's session, is answered
//! by the node's admin queryable, and comes back as the bridge's JSON reply
//! array. The node folds the bridge's [`RestAdmin`] record into its plugin
//! registry, so what comes back is the bridge as that node reports it.
//!
//! The node is a session of the tokio engine, the one host whose admin space
//! folds a plugin record today; the bridge's session is one of wz's Rust API and
//! reaches it over a loopback link. When the Rust API's admin space folds plugin
//! records, the record moves onto the bridge's own session and this test with it
//! (docs/design/tokio-engine-exit.md, T9).
//!
//! ## What each assertion can fail on, and why that is the point
//!
//! - **The record exists at all.** Before the bridge had a record,
//!   `status/plugins/rest/**` had nothing to intersect and the GET returned an
//!   empty array, which is what a node with no such plugin returns.
//! - **It is `Started`, and only while serving.** The `status/plugins` legs are
//!   behind a `Started` gate (upstream's `started_plugins_iter`). The control
//!   below drives that boundary directly: the SAME live registry is read at a
//!   moment when the bridge is not accepting, and the sub-tree must vanish.
//! - **The `port` body carries the LIVE bound address.** The test binds port 0,
//!   so a record rendering the *requested* address would report `:0` here and
//!   pass every shape assertion. The literal it must match is read back out of
//!   the listener.
//!
//! ## Non-flakiness ([[feedback-no-flaky-ever]])
//!
//! The bridge's session reaches the admin queryable only once its declaration
//! has propagated over the link, so the GET is asked again until the record is
//! in its answer; the assertions are on that answer.

#![cfg(feature = "adminspace-plugins-handlers")]

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use wz_admin::adminspace::{AdminLiveInputs, AdminSpacePermissions};
use wz_runtime_tokio::observer::ApplicationLayerObserver;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session::TokioSession;
use wz_runtime_tokio::session_glue::drive_session_until_terminal;
use wz_runtime_tokio::session_open::{accept_and_open_session, DialedLink, DEFAULT_OPEN_TICK_MS};
use wz_runtime_tokio_test_support::fixture_session_init_params;
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::zid_hex::zid_to_zenoh_hex;

use wz_rest::admin::PLUGIN_ID;
use wz_rest::RestAdmin;

const ITER_CAP: usize = 64;
const VERSION: &str = "0.4.2";
/// The bridge's long version, which its build script handed this package's targets.
const LONG_VERSION: &str = env!("WZ_PLUGIN_LONG_VERSION");
/// The bridge's version, its crate's.
const REST_VERSION: &str = env!("CARGO_PKG_VERSION");
const NODE_ZID: &[u8] = &[0x02, 0x02, 0x02, 0x02];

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_bridge_reports_itself_on_the_adminspace() {
    // ── The node's link, which the bridge's session dials.
    let link = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind wz link");
    let link_addr = link.local_addr().expect("wz link addr");

    // Port 0: the record must report what the OS assigned, not what was asked
    // for. Bound here so this test knows the answer independently of the record.
    let http_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind http");
    let http_addr = http_listener.local_addr().expect("http addr");

    // The bridge's open waits on the thread it is called from for its handshake, as an open of
    // the API does, so the node answers it from a task of its own.
    let node_open = tokio::spawn(async move {
        let (stream, _peer) = link.accept().await.expect("accept");
        let mut params = fixture_session_init_params();
        params.zid = wz_runtime_tokio::session_glue::SessionZid::new(NODE_ZID)
            .expect("a test zid is 1 to 16 bytes");
        accept_and_open_session(
            DialedLink::Tcp(stream),
            params,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("node Established")
    });
    let session_bridge = {
        let mut config = zenoh::Config::default();
        for (key, value) in [
            ("mode", "\"peer\"".to_string()),
            ("scouting/multicast/enabled", "false".to_string()),
            ("connect/endpoints", format!("[\"tcp/{link_addr}\"]")),
        ] {
            config.insert_json5(key, &value).expect("a peer's key");
        }
        zenoh::open(config)
            .await
            .expect("the bridge's session opens")
    };
    let mut opened_node = node_open.await.expect("the node's open task ends");

    let timeouts = SessionTimeouts::spec_defaults();
    let zid_hex = zid_to_zenoh_hex(NODE_ZID);
    let whatami = opened_node.actions.params.whatami.to_str();

    let session_node = TokioSession::new(
        opened_node.actions.clone(),
        Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
            ApplicationLayerObserver::new(),
        )),
        Arc::new(opened_node.clock),
    );

    // ── THE FOLD. The static registry reports what this binary compiled in;
    //    `RestAdmin` reports what is actually accepting. The `Some` REPLACES the
    //    `Loaded` entry for the same id, which is what makes one GET describe one
    //    moment — the record and its sub-tree are minted together.
    let admin = RestAdmin::new();
    let admin_for_get = admin.clone();
    let _adminspace = session_node
        .declare_adminspace_with_live_inputs(VERSION, Vec::new(), move || {
            let mut plugins = wz_runtime_tokio::compiled_plugins();
            if let Some(live) = admin_for_get.plugin_record() {
                match plugins.iter_mut().find(|p| p.id == live.id) {
                    Some(slot) => *slot = live,
                    None => plugins.push(live),
                }
            }
            AdminLiveInputs {
                permissions: AdminSpacePermissions::default(),
                plugins,
                config_json: String::from("{}"),
                // No config document here, so no `metadata` was set.
                metadata_json: String::from("null"),
                stats: None,
            }
        })
        .expect("adminspace-core ON in this build");

    // The registry and the bridge spell the plugin's id alike: the registry's
    // marker is on in this build, and it names the bridge by the bridge's id.
    let compiled = wz_runtime_tokio::compiled_plugins();
    let loaded = compiled
        .iter()
        .find(|p| p.id == PLUGIN_ID)
        .unwrap_or_else(|| {
            panic!(
                "the bridge is marked compiled in, so the registry must name it: {:?}",
                compiled.iter().map(|p| &p.id).collect::<Vec<_>>()
            )
        });
    // The registry's `Loaded` entry and the bridge's `Started` record state the same versions,
    // the bridge's crate's, as upstream's static plugin states one pair in every state
    // (`plugins/zenoh-plugin-trait/src/manager/static_plugin.rs` @ `Some(P::PLUGIN_VERSION)`
    // and `Some(P::PLUGIN_LONG_VERSION)`): a fold never changes them.
    assert_eq!(loaded.version.as_deref(), Some(REST_VERSION));
    assert_eq!(loaded.long_version.as_deref(), Some(LONG_VERSION));

    let serve = tokio::spawn(wz_rest::serve_on_with_admin(
        http_listener,
        session_bridge.clone(),
        admin.clone(),
    ));

    let session_node_drive = session_node.clone();
    let drive_node = drive_session_until_terminal(
        &mut opened_node.inbound,
        &opened_node.actions,
        &mut opened_node.engine,
        None,
        &opened_node.clock,
        &timeouts,
        move |event| session_node_drive.dispatch_iteration_event(event),
    );

    let exercise = async {
        // ── THE ROUND TRIP: ONE GET over the node's whole admin subtree per
        //    attempt, so the registry leg and the status sub-tree below are
        //    answered from one call to the live source and describe one moment.
        //    Asked again until the record is in the answer, which is the admin
        //    queryable's declaration reaching the bridge's session.
        let registry_key = format!("@/{zid_hex}/{whatami}/plugins/{PLUGIN_ID}");
        let mut text = String::new();
        for _ in 0..100 {
            let (status, body) = http(http_addr, &get(&format!("/@/{zid_hex}/{whatami}/**"))).await;
            assert_eq!(status, 200, "admin GET answered");
            text = String::from_utf8(body).expect("utf8 reply array");
            if text.contains(&registry_key) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        // ⚠ EVERY assertion below pins a KEY AND ITS BODY TOGETHER, as the one
        // contiguous `"key":<K>,"value":<V>` pair the bridge's renderer emits.
        // Asserting them apart does not check what it says: the long version the
        // version leaf answers also occurs in the registry record, so a version
        // substring survives with the version leaf ABSENT.
        let root = format!("@/{zid_hex}/{whatami}/status/plugins/{PLUGIN_ID}");
        let pair = |key: &str, value: &str| format!("{{\"key\":\"{key}\",\"value\":{value}");

        // The plugin path leg: `text/plain`, the wz static-subsystem marker.
        assert!(
            text.contains(&pair(&format!("{root}/__path__"), "\"__static_lib__\"")),
            "the plugin path leg is served with the static marker ({text})"
        );
        // `version` -- the bridge's `GIT_VERSION`, its long version, as a bare JSON
        // string (`plugins/zenoh-plugin-rest/src/lib.rs` @ `GIT_VERSION.into(),`).
        assert!(
            text.contains(&pair(
                &format!("{root}/version"),
                &format!("\"{LONG_VERSION}\"")
            )),
            "the version leaf carries the bridge's git version ({text})"
        );
        // `port` -- upstream's config object, carrying the address the listener
        // is REALLY on. The request asked for port 0, so a record rendering the
        // REQUESTED address would put `:0` here.
        assert!(
            text.contains(&pair(
                &format!("{root}/port"),
                &format!("{{\"http_port\":\"{http_addr}\"}}")
            )),
            "the port leaf carries the live bound address {http_addr} ({text})"
        );

        // The registry leg (`plugins/<id>`) answered by the SAME call, pinned
        // whole: `state` is checked INSIDE the bridge's own record rather than
        // anywhere in the array, so another plugin's state can never satisfy
        // it. `Started` is also the gate the sub-tree above sits behind, so the
        // two halves cannot disagree about whether the bridge is running.
        assert!(
            text.contains(&pair(
                &format!("@/{zid_hex}/{whatami}/plugins/{PLUGIN_ID}"),
                &format!(
                    "{{\"name\":\"{PLUGIN_ID}\",\"id\":\"{PLUGIN_ID}\",\
                     \"version\":\"{REST_VERSION}\",\"long_version\":\"{LONG_VERSION}\",\
                     \"path\":\"__static_lib__\",\"state\":\"Started\""
                )
            )),
            "the registry record names the bridge and reports it Started ({text})"
        );

        // ── THE CONTROL, at the boundary the `Started` gate actually turns on.
        //    A record built from a host-held flag would survive a bridge that
        //    stopped accepting; one minted from the accept loop's guard cannot.
        //    This is the same live source the GET above read, asked at a moment
        //    when nothing is serving.
        let stale = RestAdmin::new();
        assert!(
            stale.plugin_record().is_none(),
            "a bridge that is not accepting mints no Started record"
        );
        assert!(
            stale.status_leaves().is_none(),
            "and no sub-tree either — the leaves and the state are minted together"
        );
    };

    tokio::select! {
        _ = drive_node => panic!("node session left Established"),
        _ = exercise => {}
        _ = tokio::time::sleep(Duration::from_secs(60)) => panic!("admin GET never completed"),
    }

    serve.abort();
}

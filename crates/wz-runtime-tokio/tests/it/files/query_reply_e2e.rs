// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "query-reply",
    feature = "transport-link-tcp",
    feature = "transport-unicast"
))]

//! The value and the attachment of a query that crossed a real link reach the queryable's handler
//! as ranges of the frame they arrived in. That a query is answered and its final follows the reply
//! is the cooperative engine's test (`crates/wz-capi-coop/src/tests/queryable.rs`).
//!
//! A queryable's callback and a query's `on_reply` / `on_final` are staged on the session's
//! deferred queue and run by `Session::dispatch_iteration_event` after the dispatch lock drops, so
//! the drive loop's event closure is that method of a clone of the same session.
//!
//! A query routes to a peer's queryable only once the peer's declaration has arrived, so the
//! scenario asks again on a cadence until a reply is seen.

use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use tokio::net::TcpListener;

use wz_runtime_tokio::observer::ApplicationLayerObserver;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session::{QueryOptions, QueryableOptions, TokioSession};
use wz_runtime_tokio::session_glue::drive_session_until_terminal;
use wz_runtime_tokio::session_open::{
    accept_and_open_session, connect_and_open_session, DialConfig, DialedLink, OpenedSession,
    DEFAULT_OPEN_TICK_MS,
};
use wz_runtime_tokio_test_support::fixture_session_init_params;
use wz_session_core::locator::parse_any_locator;
use wz_session_core::query_sink::{QueryRef, ReplyOut};
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::session_timeouts::SessionTimeouts;

const ITER_CAP: usize = 64;
const KEYEXPR: &str = "demo/query-reply";
const REPLY_PAYLOAD: &[u8] = b"reply-aligner-foundation";

/// Two sessions over a loopback TCP link, both open: the acceptor first, the
/// initiator second.
async fn open_pair() -> (OpenedSession, OpenedSession) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");

    // ── Open BOTH sessions concurrently to Established (the `tokio::join!`
    //    pattern; the engines are `!Send`, so they are driven on the current
    //    task, never spawned). The acceptor is the ANSWERER, the initiator the
    //    ASKER.
    let acc_open = async {
        let (stream, _peer) = listener.accept().await.expect("accept");
        let mut params = fixture_session_init_params();
        params.zid = [0x02; 4].into(); // distinct zid from the initiator
        accept_and_open_session(
            DialedLink::Tcp(stream),
            params,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("acceptor reaches Established")
    };
    let init_open = async {
        let locator = parse_any_locator(&format!("tcp/{addr}")).expect("parse loopback locator");
        let mut params = fixture_session_init_params();
        params.zid = [0x01; 4].into();
        let cfg = DialConfig::default();
        connect_and_open_session(
            locator,
            params,
            &cfg,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("initiator reaches Established")
    };
    tokio::join!(acc_open, init_open)
}

/// What the answering queryable's handler saw of the query it was handed.
#[cfg(all(feature = "query-value", feature = "query-attachment"))]
struct Handled {
    /// The value and the attachment as the borrowed accessors read them.
    payload: Option<Vec<u8>>,
    attachment: Option<Vec<u8>>,
    /// Whether the shareable accessors answered a range of lent storage, which
    /// is what a link's frame is once the session has read it.
    payload_lent: Option<bool>,
    attachment_lent: Option<bool>,
}

/// The value and the attachment of a query that crossed a real link reach the
/// queryable's handler, which runs from the session's deferred queue after the
/// dispatch borrow is gone, as RANGES OF THE FRAME they arrived in and not as
/// copies: the handler is told through the shareable accessors, and a shareable
/// answer is a range of lent storage only if nothing between the link's read and
/// the handler copied it out (the staged event used to copy both into vectors).
///
/// This is the end-to-end half of the claim; the dispatcher's half (the view a
/// queryable is handed inside the dispatch) is read by address in
/// `wz-session-core`, and an allocation count cannot span the deferred queue,
/// which is why this witness reads the shareable accessors instead.
#[cfg(all(feature = "query-value", feature = "query-attachment"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_query_value_and_attachment_reach_the_handler_as_ranges_of_the_frame() {
    const VALUE: &[u8] = &[0x5C; 4096];
    const ATTACHMENT: &[u8] = &[0xA7; 2048];

    let (mut opened_acc, mut opened_init) = open_pair().await;
    let timeouts = SessionTimeouts::spec_defaults();

    let handled: Arc<StdMutex<Vec<Handled>>> = Arc::new(StdMutex::new(Vec::new()));
    let observer_acc = Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
        ApplicationLayerObserver::new(),
    ));
    let session_acc = TokioSession::new(
        opened_acc.actions.clone(),
        observer_acc,
        Arc::new(opened_acc.clock),
    );
    let sink = handled.clone();
    let _queryable = session_acc
        .declare_queryable(
            KEYEXPR,
            QueryableOptions::default(),
            move |view: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                sink.lock().unwrap().push(Handled {
                    payload: view.payload.map(<[u8]>::to_vec),
                    attachment: view.attachment.map(<[u8]>::to_vec),
                    payload_lent: view.payload_shared.map(|s| s.is_shared()),
                    attachment_lent: view.attachment_shared.map(|s| s.is_shared()),
                });
                let _ = out.send(wz_session_core::query_sink::AnswerParts::put(REPLY_PAYLOAD));
            },
        )
        .expect("acceptor declares the answering queryable");
    let session_acc_drive = session_acc.clone();
    let drive_acc = drive_session_until_terminal(
        &mut opened_acc.inbound,
        &opened_acc.actions,
        &mut opened_acc.engine,
        None,
        &opened_acc.clock,
        &timeouts,
        move |event| session_acc_drive.dispatch_iteration_event(event),
    );

    let observer_init = Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
        ApplicationLayerObserver::new(),
    ));
    let session_init = TokioSession::new(
        opened_init.actions.clone(),
        observer_init,
        Arc::new(opened_init.clock),
    );
    let session_init_drive = session_init.clone();
    let drive_init = drive_session_until_terminal(
        &mut opened_init.inbound,
        &opened_init.actions,
        &mut opened_init.engine,
        None,
        &opened_init.clock,
        &timeouts,
        move |event| session_init_drive.dispatch_iteration_event(event),
    );

    let scenario = {
        let session = session_init.clone();
        let handled = handled.clone();
        async move {
            // Re-issue on a poll cadence until the handler has run (the
            // declaration has to reach the asker first).
            let mut handles = Vec::new();
            for _ in 0..120 {
                let options = QueryOptions::get()
                    .with_payload(VALUE.to_vec())
                    .with_attachment(ATTACHMENT.to_vec());
                if let Ok(handle) = session.query(KEYEXPR, options, |_: &ReplyRef<'_>| {}, |_| {}) {
                    handles.push(handle);
                }
                for _ in 0..4 {
                    if !handled.lock().unwrap().is_empty() {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            }
            panic!("the queryable's handler never ran within the ~12s budget");
        }
    };

    tokio::select! {
        _ = drive_acc => panic!("acceptor drive loop ended unexpectedly"),
        _ = drive_init => panic!("initiator drive loop ended unexpectedly"),
        _ = scenario => {}
    }

    let first = handled.lock().unwrap().remove(0);
    assert!(first.payload.as_deref() == Some(VALUE), "the value arrived");
    assert!(
        first.attachment.as_deref() == Some(ATTACHMENT),
        "the attachment arrived"
    );
    assert_eq!(
        first.payload_lent,
        Some(true),
        "the value reached the handler as a range of the frame, not a copy"
    );
    assert_eq!(
        first.attachment_lent,
        Some(true),
        "the attachment reached the handler as a range of the frame, not a copy"
    );
}

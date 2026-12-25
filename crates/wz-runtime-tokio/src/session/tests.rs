// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311jg — Session behavioural test suite, extracted verbatim from the
//! former monolithic session.rs into the `session::tests` child module
//! so the production decomposition keeps mod.rs to the Session core.

use super::*;
use crate::observer::ApplicationLayerObserver;
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
use crate::reply::InboundReplyBody;
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
use crate::reply_sink::ReplyKind;
use crate::runtime_impl::TokioTime;
use crate::test_fixtures::{recording_actions, recording_actions_with_params, RecordingLinkDriver};
use portable_atomic::{AtomicUsize, Ordering};
use wz_runtime_tokio_test_support::fixture_session_init_params;
// The answer a queryable's responder sends: read by the tests that register a queryable, each of
// which also needs one of the three features named beside it.
#[cfg(all(
    feature = "query-queryable",
    any(
        feature = "query-get",
        feature = "transport-unicast",
        feature = "codec-response-final"
    )
))]
use wz_session_core::query_sink::AnswerParts;

/// R283 test helper — enter the session-FSM `Established` state without
/// driving the full handshake, through the door the `record_established_at`
/// action wired to `Established.onentry` takes
/// ([`SessionLinkActions::enter_established`]).
fn mark_session_established(session: &TokioSession) {
    // R311nf — `actions()` is now infallible on `TokioSession` (= `Session<_,_,Unicast>`).
    session.actions().enter_established();
}

/// Convenience constructor that returns a (Session,
/// driver_handle) pair so tests can assert against both the
/// outbound wire branch (via the driver) and the loopback branch
/// (via the observer borrowed off the session). The driver +
/// `SessionInitParams` come from the crate-local `test_fixtures`
/// SSOT (`recording_actions()`); the former local `RecordingDriver`
/// + `fixture_params` duplicate was folded into it.
fn build_session() -> (TokioSession, Arc<RecordingLinkDriver>) {
    session_over(recording_actions())
}

/// [`build_session`] before establishment, for a test whose subject is what a session
/// mid-handshake answers.
fn build_handshaking_session() -> (TokioSession, Arc<RecordingLinkDriver>) {
    session_over(crate::test_fixtures::handshaking_actions_with_params(
        fixture_session_init_params(),
    ))
}

fn session_over(
    (actions, driver): (
        Arc<crate::session_glue::SessionLinkActions>,
        Arc<RecordingLinkDriver>,
    ),
) -> (TokioSession, Arc<RecordingLinkDriver>) {
    let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
    // R311cw — Session::new takes `Arc<T>` clock; R311nf — `TokioSession` alias.
    let clock = Arc::new(TokioTime::new());
    (TokioSession::new(actions, observer, clock), driver)
}

/// R311y836 — `QueryOptions::get()` for a test whose SUBJECT IS NOT
/// CONSOLIDATION, and which therefore needs replies delivered one by one, in
/// arrival order, as they land.
///
/// y836 made the unnamed mode resolve to `Latest` (`zenoh/src/api/session.rs:2250`),
/// and `Latest` is defined as holding samples back to emit one set at the end —
/// "Holds back samples to only send the set of samples that had the highest
/// timestamp for their key" (`commons/zenoh-protocol/src/zenoh/query.rs:37`). So
/// under the default a reply is no longer observable INLINE, and the flush order
/// is the cache's rather than the wire's. Four locality / aliasing tests and the
/// `_anyke` acceptance test asserted exactly those two things while proving
/// something else entirely; MEASURED, they read `left: 0 / right: 1` on
/// "loopback reply fires inline" and `left: [out, in] / right: [in, out]` on
/// arrival order. Neither is a property zenoh's DEFAULT get has, so the trigger
/// was wrong, not the claim — the claims survive verbatim under an explicit
/// `None`.
///
/// Assigned as the FIELD, not through the `query-consolidation`-gated setter,
/// for the reason `advanced_publisher::tests::adv_recovery_get_options` states:
/// the setter's gate would change WHICH LANES RUN THESE TESTS for a reason
/// orthogonal to what they prove. With the feature off the field is inert
/// (`effective_consolidation` hard-returns `None`).
///
/// R311y837 — the gate GAINED `query-queryable`, which is the cfg all five of
/// its callers already carry. `query-get` alone was too wide: the C1j
/// `zget-reply-only` subset composes `query-get` WITHOUT `query-queryable`, so
/// the helper had no caller there and the lane failed to BUILD under
/// `-D warnings` — hosted-only, because no local lane composes that subset.
/// A private test helper inherits its callers' cfg or it is dead somewhere.
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
fn get_opts_in_arrival_order() -> QueryOptions {
    // The field is written directly, as a struct literal wrote it before the type moved to
    // session-core (where `#[non_exhaustive]` forbids the literal here).
    let mut opts = QueryOptions::get();
    opts.consolidation = Some(wz_session_core::query_mode::ConsolidationMode::None);
    opts
}

#[test]
fn publish_options_default_is_put_any_reliable() {
    let opts = PublishOptions::default();
    assert_eq!(opts.kind, SampleKind::Put);
    assert_eq!(opts.allowed_destination, Locality::Any);
    assert_eq!(opts.reliability, Reliability::Reliable);
}

#[test]
fn publish_options_put_and_del_constructors() {
    let put = PublishOptions::put();
    assert_eq!(put.kind, SampleKind::Put);
    let del = PublishOptions::del();
    assert_eq!(del.kind, SampleKind::Del);
}

#[test]
fn publish_options_with_setters_chain() {
    let opts = PublishOptions::put()
        .with_locality(Locality::SessionLocal)
        .with_reliability(Reliability::BestEffort)
        .with_kind(SampleKind::Del);
    assert_eq!(opts.allowed_destination, Locality::SessionLocal);
    assert_eq!(opts.reliability, Reliability::BestEffort);
    assert_eq!(opts.kind, SampleKind::Del);
}

#[cfg(all(feature = "codec-push", feature = "pubsub-allow-loop"))]
#[test]
fn publish_locality_any_fires_wire_and_loopback() {
    let (session, driver) = build_session();
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |_sample| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

    let fired = session
        .publish("home/temp", b"22.5", PublishOptions::put())
        .unwrap();
    assert_eq!(fired, 1, "Locality::Any fires loopback subscriber");
    assert_eq!(counter.load(Ordering::SeqCst), 1);
    assert_eq!(
        driver.frame_count(),
        1,
        "Locality::Any also fires wire branch (one frame on the driver)"
    );
}

#[cfg(feature = "codec-push")]
#[test]
fn publish_locality_remote_fires_wire_only() {
    let (session, driver) = build_session();
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |_sample| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

    let opts = PublishOptions::put().with_locality(Locality::Remote);
    let fired = session.publish("home/temp", b"22.5", opts).unwrap();
    assert_eq!(
        fired, 0,
        "Locality::Remote suppresses loopback branch entirely"
    );
    assert_eq!(counter.load(Ordering::SeqCst), 0);
    assert_eq!(
        driver.frame_count(),
        1,
        "wire branch still fires under allows_remote()"
    );
}

#[cfg(feature = "pubsub-allow-loop")]
#[test]
fn publish_locality_session_local_fires_loopback_only() {
    let (session, driver) = build_session();
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |_sample| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

    let opts = PublishOptions::put().with_locality(Locality::SessionLocal);
    let fired = session.publish("home/temp", b"22.5", opts).unwrap();
    assert_eq!(fired, 1, "loopback branch fires the Any-default subscriber");
    assert_eq!(counter.load(Ordering::SeqCst), 1);
    assert_eq!(
        driver.frame_count(),
        0,
        "wire branch is suppressed under Locality::SessionLocal"
    );
}

// R311hy — pubsub-allow-loop NEG / isolation. The POS twins
// (publish_locality_session_local_fires_loopback_only +
// publish_aliased_locality_session_local_fires_loopback_only) are
// cfg-gated ON `pubsub-allow-loop`, so they run only in the all-on
// default build; with the feature OFF nothing otherwise proves the
// loopback branch actually elides. `pubsub-allow-loop` is OFF in every
// C1j consumer-plane subset (none compose it), so these guards run
// there. Contract (Session::publish / publish_aliased
// `#[cfg(not(pubsub-allow-loop))]` arm at session.rs ~1043 / ~1149): a
// SessionLocal publish must short-circuit to Ok(0) and NEVER invoke
// the registered subscriber callback — a regression that silently
// un-gated the loopback would fire it. Two guards because publish and
// publish_aliased are distinct cfg sites.
#[cfg(not(feature = "pubsub-allow-loop"))]
#[test]
fn publish_session_local_does_not_fire_loopback_when_allow_loop_off() {
    let (session, driver) = build_session();
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |_sample| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

    let opts = PublishOptions::put().with_locality(Locality::SessionLocal);
    let fired = session.publish("home/temp", b"22.5", opts).unwrap();
    assert_eq!(
        fired, 0,
        "pubsub-allow-loop OFF: SessionLocal publish must short-circuit to Ok(0)"
    );
    assert_eq!(
        counter.load(Ordering::SeqCst),
        0,
        "pubsub-allow-loop OFF: the loopback subscriber callback must not fire"
    );
    assert_eq!(
        driver.frame_count(),
        0,
        "SessionLocal suppresses the wire branch regardless of allow-loop"
    );
}

#[cfg(not(feature = "pubsub-allow-loop"))]
#[test]
fn publish_aliased_session_local_does_not_fire_loopback_when_allow_loop_off() {
    let (session, driver) = build_session();
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |_sample| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

    let opts = PublishOptions::put().with_locality(Locality::SessionLocal);
    let fired = session
        .publish_aliased(7, None, "home/temp", b"22.5", opts)
        .unwrap();
    assert_eq!(
        fired, 0,
        "pubsub-allow-loop OFF: aliased SessionLocal publish short-circuits to Ok(0)"
    );
    assert_eq!(
        counter.load(Ordering::SeqCst),
        0,
        "pubsub-allow-loop OFF: the aliased loopback callback must not fire"
    );
    assert_eq!(driver.frame_count(), 0);
}

#[cfg(feature = "pubsub-allow-loop")]
#[test]
fn publish_loopback_sample_carries_options_reliability_and_kind() {
    let (session, _driver) = build_session();
    let captured = Arc::new(Mutex::new(None::<Sample>));
    let captured_clone = captured.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |sample| {
            *captured_clone.lock().unwrap() = Some(Sample::from_record(sample));
        })
        .expect("no quota is stated on this table");

    let opts = PublishOptions::put()
        .with_locality(Locality::SessionLocal)
        .with_reliability(Reliability::BestEffort);
    let fired = session.publish("home/temp", b"22.5", opts).unwrap();
    assert_eq!(fired, 1);
    let observed = captured.lock().unwrap().clone().expect("callback fired");
    assert_eq!(observed.keyexpr, "home/temp");
    assert_eq!(observed.kind, SampleKind::Put);
    assert_eq!(observed.payload, b"22.5");
    assert_eq!(
        observed.reliability,
        Reliability::BestEffort,
        "PublishOptions.reliability propagates into Sample.reliability"
    );
}

#[cfg(feature = "pubsub-allow-loop")]
#[test]
fn publish_del_kind_routes_to_del_loopback_with_empty_payload() {
    let (session, _driver) = build_session();
    let captured = Arc::new(Mutex::new(None::<(SampleKind, Vec<u8>)>));
    let captured_clone = captured.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |sample| {
            *captured_clone.lock().unwrap() = Some((sample.kind, sample.payload.to_vec()));
        })
        .expect("no quota is stated on this table");

    let opts = PublishOptions::del().with_locality(Locality::SessionLocal);
    // Payload argument is ignored for Del kind — the Sample observed
    // by the subscriber carries an empty payload regardless.
    let fired = session.publish("home/temp", b"ignored", opts).unwrap();
    assert_eq!(fired, 1);
    let (kind, payload) = captured.lock().unwrap().clone().expect("fired");
    assert_eq!(kind, SampleKind::Del);
    assert!(payload.is_empty(), "Del Sample carries no payload");
}

#[cfg(feature = "codec-push")]
#[test]
fn publish_reliability_propagates_to_wire_frame_flag() {
    let (session, driver) = build_session();
    let opts = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_reliability(Reliability::BestEffort);
    session.publish("home/temp", b"x", opts).unwrap();
    assert_eq!(driver.frame_count(), 1);
    assert_eq!(
        driver.frame_reliability(0),
        Reliability::BestEffort,
        "PublishOptions.reliability sets the wire-frame reliability hint"
    );

    let opts = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_reliability(Reliability::Reliable);
    session.publish("home/temp", b"x", opts).unwrap();
    assert_eq!(driver.frame_count(), 2);
    assert_eq!(driver.frame_reliability(1), Reliability::Reliable);
}

#[test]
fn publish_with_no_subscribers_returns_zero_on_loopback() {
    let (session, _driver) = build_session();
    let opts = PublishOptions::put().with_locality(Locality::SessionLocal);
    let fired = session.publish("home/temp", b"x", opts).unwrap();
    assert_eq!(
        fired, 0,
        "empty registry yields zero fired subscribers without panic"
    );
}

#[test]
fn publish_locality_remote_only_returns_zero_even_with_matching_subscriber() {
    let (session, _driver) = build_session();
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |_sample| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

    let opts = PublishOptions::put().with_locality(Locality::Remote);
    let fired = session.publish("home/temp", b"x", opts).unwrap();
    assert_eq!(
        fired, 0,
        "Locality::Remote never enters the loopback branch, so fired count is always 0"
    );
    assert_eq!(counter.load(Ordering::SeqCst), 0);
}

#[cfg(feature = "pubsub-allow-loop")]
#[test]
fn publish_returns_multi_subscriber_fired_count() {
    let (session, _driver) = build_session();
    let hits_a = Arc::new(AtomicUsize::new(0));
    let hits_b = Arc::new(AtomicUsize::new(0));
    {
        let clone = hits_a.clone();
        session
            .observer()
            .lock()
            .unwrap()
            .subscribe("home/temp", move |_sample| {
                clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }
    {
        let clone = hits_b.clone();
        session
            .observer()
            .lock()
            .unwrap()
            .subscribe("home/*", move |_sample| {
                clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    let opts = PublishOptions::put().with_locality(Locality::SessionLocal);
    let fired = session.publish("home/temp", b"22.5", opts).unwrap();
    assert_eq!(fired, 2, "both matching subscribers fire on loopback");
    assert_eq!(hits_a.load(Ordering::SeqCst), 1);
    assert_eq!(hits_b.load(Ordering::SeqCst), 1);
}

#[cfg(feature = "pubsub-allow-loop")]
#[test]
fn publish_locality_session_local_skips_remote_subscribers() {
    // Mixed locality on the same keyexpr — Session::publish with
    // SessionLocal routes only to loopback (no wire), and only
    // SessionLocal + Any subscribers fire on that branch. The
    // Remote subscriber is silent because its allows_local() is
    // false.
    let (session, driver) = build_session();
    let any_hits = Arc::new(AtomicUsize::new(0));
    let local_hits = Arc::new(AtomicUsize::new(0));
    let remote_hits = Arc::new(AtomicUsize::new(0));
    {
        let clone = any_hits.clone();
        session
            .observer()
            .lock()
            .unwrap()
            .subscribe_with_locality("home/temp", Locality::Any, move |_sample| {
                clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }
    {
        let clone = local_hits.clone();
        session
            .observer()
            .lock()
            .unwrap()
            .subscribe_with_locality("home/temp", Locality::SessionLocal, move |_sample| {
                clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }
    {
        let clone = remote_hits.clone();
        session
            .observer()
            .lock()
            .unwrap()
            .subscribe_with_locality("home/temp", Locality::Remote, move |_sample| {
                clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    let opts = PublishOptions::put().with_locality(Locality::SessionLocal);
    let fired = session.publish("home/temp", b"22.5", opts).unwrap();
    assert_eq!(
        fired, 2,
        "Session::publish(SessionLocal) fires Any + SessionLocal, suppresses Remote"
    );
    assert_eq!(any_hits.load(Ordering::SeqCst), 1);
    assert_eq!(local_hits.load(Ordering::SeqCst), 1);
    assert_eq!(remote_hits.load(Ordering::SeqCst), 0);
    assert_eq!(
        driver.frame_count(),
        0,
        "Locality::SessionLocal suppresses the wire branch"
    );
}

// ── R229 publish_aliased (mapping-id keyexpr) ──

#[cfg(all(feature = "codec-push", feature = "pubsub-allow-loop"))]
#[test]
fn publish_aliased_locality_any_fires_wire_and_loopback() {
    let (session, driver) = build_session();
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |_sample| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

    // Caller has previously (in prod) called send_declare_keyexpr(7,
    // "home/temp"); the loopback_keyexpr argument restates that
    // resolved form so loopback fires on "home/temp" even though
    // the wire side carries only mapping_id = 7.
    let fired = session
        .publish_aliased(7, None, "home/temp", b"22.5", PublishOptions::put())
        .unwrap();
    assert_eq!(fired, 1, "loopback fires on resolved literal");
    assert_eq!(counter.load(Ordering::SeqCst), 1);
    assert_eq!(
        driver.frame_count(),
        1,
        "wire branch emits one aliased Push frame"
    );
}

#[cfg(feature = "codec-push")]
#[test]
fn publish_aliased_locality_remote_fires_wire_only() {
    let (session, driver) = build_session();
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |_sample| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

    let opts = PublishOptions::put().with_locality(Locality::Remote);
    let fired = session
        .publish_aliased(7, None, "home/temp", b"22.5", opts)
        .unwrap();
    assert_eq!(fired, 0);
    assert_eq!(counter.load(Ordering::SeqCst), 0);
    assert_eq!(driver.frame_count(), 1);
}

#[cfg(feature = "pubsub-allow-loop")]
#[test]
fn publish_aliased_locality_session_local_fires_loopback_only() {
    let (session, driver) = build_session();
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |_sample| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

    let opts = PublishOptions::put().with_locality(Locality::SessionLocal);
    let fired = session
        .publish_aliased(7, None, "home/temp", b"22.5", opts)
        .unwrap();
    assert_eq!(fired, 1);
    assert_eq!(counter.load(Ordering::SeqCst), 1);
    assert_eq!(
        driver.frame_count(),
        0,
        "SessionLocal suppresses the wire-aliased branch"
    );
}

#[cfg(all(feature = "codec-push", feature = "pubsub-allow-loop"))]
#[test]
fn publish_aliased_del_kind_routes_to_del_aliased_with_empty_payload() {
    let (session, driver) = build_session();
    let captured = Arc::new(Mutex::new(None::<(SampleKind, Vec<u8>, String)>));
    let captured_clone = captured.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |sample| {
            *captured_clone.lock().unwrap() = Some((
                sample.kind,
                sample.payload.to_vec(),
                sample.keyexpr.to_string(),
            ));
        })
        .expect("no quota is stated on this table");

    let opts = PublishOptions::del();
    let fired = session
        .publish_aliased(7, None, "home/temp", b"ignored", opts)
        .unwrap();
    assert_eq!(fired, 1);
    let (kind, payload, keyexpr) = captured.lock().unwrap().clone().expect("fired");
    assert_eq!(kind, SampleKind::Del);
    assert!(payload.is_empty(), "Del Sample carries no payload");
    assert_eq!(keyexpr, "home/temp", "loopback uses resolved literal");
    assert_eq!(driver.frame_count(), 1, "send_push_del_aliased fired once");
}

#[cfg(all(feature = "codec-push", feature = "pubsub-allow-loop"))]
#[test]
fn publish_aliased_reliability_propagates_to_wire_and_sample() {
    let (session, driver) = build_session();
    let captured = Arc::new(Mutex::new(None::<Reliability>));
    let captured_clone = captured.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |sample| {
            *captured_clone.lock().unwrap() = Some(sample.reliability);
        })
        .expect("no quota is stated on this table");

    let opts = PublishOptions::put().with_reliability(Reliability::BestEffort);
    let fired = session
        .publish_aliased(7, None, "home/temp", b"x", opts)
        .unwrap();
    assert_eq!(fired, 1);
    assert_eq!(
        *captured.lock().unwrap(),
        Some(Reliability::BestEffort),
        "Sample.reliability mirrors opts.reliability"
    );
    assert_eq!(driver.frame_count(), 1);
    assert_eq!(
        driver.frame_reliability(0),
        Reliability::BestEffort,
        "wire-frame reliability mirrors opts.reliability"
    );
}

#[cfg(all(feature = "codec-push", feature = "pubsub-allow-loop"))]
#[test]
fn publish_aliased_inline_suffix_passes_through_to_wire() {
    // The wire builder appends the inline suffix to the
    // mapping-id-prefixed Push; the loopback branch uses
    // `loopback_keyexpr` verbatim and does not auto-concatenate.
    // This test pins the contract: caller is responsible for the
    // loopback literal even when an inline suffix is present.
    let (session, driver) = build_session();
    let captured = Arc::new(Mutex::new(None::<String>));
    let captured_clone = captured.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp/kitchen", move |sample| {
            *captured_clone.lock().unwrap() = Some(sample.keyexpr.to_string());
        })
        .expect("no quota is stated on this table");

    let fired = session
        .publish_aliased(
            7,
            Some("/kitchen"),
            "home/temp/kitchen",
            b"x",
            PublishOptions::put(),
        )
        .unwrap();
    assert_eq!(fired, 1);
    assert_eq!(
        *captured.lock().unwrap(),
        Some(String::from("home/temp/kitchen")),
        "loopback keyexpr is the caller-resolved literal"
    );
    assert_eq!(driver.frame_count(), 1, "wire send fires once");
}

#[test]
fn publish_aliased_returns_zero_with_no_loopback_subscriber() {
    let (session, driver) = build_session();
    let opts = PublishOptions::put().with_locality(Locality::SessionLocal);
    let fired = session
        .publish_aliased(7, None, "home/temp", b"x", opts)
        .unwrap();
    assert_eq!(fired, 0, "empty registry yields zero fired callbacks");
    assert_eq!(
        driver.frame_count(),
        0,
        "SessionLocal locality still suppresses wire branch"
    );
}

#[cfg(feature = "pubsub-allow-loop")]
#[test]
fn publish_aliased_loopback_independent_of_wire_keyexpr_form() {
    // Pathological-but-instructive contract assertion: the
    // loopback_keyexpr argument is structurally independent of the
    // (mapping_id, inline_suffix) wire-side pair. Production
    // callers will pass the matching resolved form, but the
    // mechanism does not enforce equivalence — that responsibility
    // sits with the caller per the documented precondition.
    let (session, _driver) = build_session();
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("intentionally_decoupled", move |_sample| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

    let fired = session
        .publish_aliased(
            42,
            Some("/whatever"),
            "intentionally_decoupled",
            b"x",
            PublishOptions::put().with_locality(Locality::SessionLocal),
        )
        .unwrap();
    assert_eq!(
        fired, 1,
        "loopback fires on the caller-asserted literal regardless of the wire pair"
    );
    assert_eq!(counter.load(Ordering::SeqCst), 1);
}

#[cfg(feature = "pubsub-allow-loop")]
#[test]
fn publish_aliased_mixed_locality_isolation_matches_publish_literal() {
    // Symmetric to publish_locality_session_local_skips_remote_subscribers:
    // mixed Any + SessionLocal + Remote subscribers on the loopback
    // literal, publish_aliased with SessionLocal fires Any +
    // SessionLocal, suppresses Remote, no wire frame.
    let (session, driver) = build_session();
    let any_hits = Arc::new(AtomicUsize::new(0));
    let local_hits = Arc::new(AtomicUsize::new(0));
    let remote_hits = Arc::new(AtomicUsize::new(0));
    {
        let clone = any_hits.clone();
        session
            .observer()
            .lock()
            .unwrap()
            .subscribe_with_locality("home/temp", Locality::Any, move |_s| {
                clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }
    {
        let clone = local_hits.clone();
        session
            .observer()
            .lock()
            .unwrap()
            .subscribe_with_locality("home/temp", Locality::SessionLocal, move |_s| {
                clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }
    {
        let clone = remote_hits.clone();
        session
            .observer()
            .lock()
            .unwrap()
            .subscribe_with_locality("home/temp", Locality::Remote, move |_s| {
                clone.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    let opts = PublishOptions::put().with_locality(Locality::SessionLocal);
    let fired = session
        .publish_aliased(7, None, "home/temp", b"x", opts)
        .unwrap();
    assert_eq!(fired, 2);
    assert_eq!(any_hits.load(Ordering::SeqCst), 1);
    assert_eq!(local_hits.load(Ordering::SeqCst), 1);
    assert_eq!(remote_hits.load(Ordering::SeqCst), 0);
    assert_eq!(driver.frame_count(), 0);
}

// ── R231 own_zid forwarding ──

#[test]
fn set_own_zid_forwards_to_subscriber_registry() {
    // Session::set_own_zid is a thin forwarder onto
    // observer.subscribers.set_own_zid. This pins the wiring so a
    // future refactor that splits the observer mutex or renames
    // the subscriber field surfaces here as a compile / runtime
    // error rather than silently disabling the dedup.
    //
    // R236 — `Session::new` now auto-wires own_zid from
    // `actions.params.zid`, so a fresh `build_session()` already
    // carries the fixture zid. Clear it before exercising the
    // forwarder so this test targets `set_own_zid`'s explicit
    // path rather than measuring the constructor's auto-install.
    let (session, _driver) = build_session();
    session.clear_own_zid();
    assert!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .subscribers
            .own_zid()
            .is_none(),
        "post-clear session has no own_zid installed"
    );

    let zid = vec![0x01, 0x02, 0x03, 0x04];
    assert!(session.set_own_zid(zid.clone()));
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .subscribers
            .own_zid(),
        Some(&zid[..])
    );
}

#[test]
fn set_own_zid_rejects_invalid_length_without_mutating_registry() {
    // Length-0 and length-17 inputs must be rejected (return
    // false) AND must not mutate the registry's slot. Silent
    // accept of length 0 would store an empty own_zid that
    // could match an empty source_info.zid_prefix() — breaking
    // the cautious-default contract from the registry layer.
    let (session, _driver) = build_session();
    let initial = vec![0x42];
    assert!(session.set_own_zid(initial.clone()));

    assert!(!session.set_own_zid(vec![]));
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .subscribers
            .own_zid(),
        Some(&initial[..]),
        "rejected length-0 install must not mutate previously-installed zid"
    );

    assert!(!session.set_own_zid(vec![0u8; 17]));
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .subscribers
            .own_zid(),
        Some(&initial[..]),
        "rejected length-17 install must not mutate previously-installed zid"
    );
}

#[test]
fn clear_own_zid_forwards_to_subscriber_registry() {
    let (session, _driver) = build_session();
    assert!(session.set_own_zid(vec![0x09, 0x08, 0x07, 0x06]));
    assert!(session
        .observer()
        .lock()
        .unwrap()
        .face_ref()
        .subscribers
        .own_zid()
        .is_some());

    session.clear_own_zid();
    assert!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .subscribers
            .own_zid()
            .is_none(),
        "Session::clear_own_zid must forward the release down to the registry"
    );
}

/// R2862 — a Session made by the ORDINARY constructor resolves an inbound SHM
/// Put once SHM is negotiated, with no resolver installed by hand.
///
/// Until this round only tests called `set_shm_resolver`, so every in-tree wz
/// host negotiated SHM and then dropped each SHM payload a peer sent it. The
/// payload here is a real slot-backed one: its descriptor names a metadata
/// slot, and the delivered bytes come off `/dev/shm` through that slot.
#[cfg(all(
    feature = "session-extshm",
    feature = "codec-push",
    feature = "pubsub-put",
    target_os = "linux"
))]
#[test]
fn a_session_resolves_an_shm_put_without_a_hand_installed_resolver() {
    let (session, _driver) = build_session();
    session.actions().set_shm_offer(true);
    assert!(session.actions().is_shm(), "the fixture negotiated SHM");

    let got: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let got_cb = got.clone();
    let _sub = session.declare_subscriber("demo/shm", SubscribeOptions::default(), move |s| {
        got_cb.lock().unwrap().push(s.payload.to_vec());
    });

    let mut payload = wz_shm_host::shm_buffer::IssuedBuffer::alloc(7).expect("alloc");
    payload.write(b"off-shm");
    let push = wz_session_core::push_build::build_push_shm_literal(
        "demo/shm",
        &payload.descriptor(),
        &wz_session_core::metadata::PushMetadata::default(),
    )
    .expect("build the SHM Put");
    let outcome = vec![wz_session_core::network_message::NetworkMessage::Push(
        Box::new(push),
    )];
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    assert_eq!(
        *got.lock().unwrap(),
        vec![b"off-shm".to_vec()],
        "the SHM Put is delivered with the bytes its slot names"
    );
}

/// The frame bytes of `push`, as the encoder lays them out, so a test can look for them in
/// what a session sent.
#[cfg(all(
    feature = "session-extshm",
    feature = "codec-push",
    feature = "pubsub-put",
    target_os = "linux"
))]
fn encoded(push: &wz_session_core::wire::PushOwned) -> Vec<u8> {
    push.try_as_borrowed()
        .expect("owned Push re-borrows")
        .encode_to_vec()
}

/// A Put on a DECLARED keyexpr whose payload lives in shared memory goes out as the
/// descriptor under the declared id, and not as the bytes and not under the literal.
///
/// The three legs of an SHM publish are one send path (`send_shm_descriptor`), and the
/// key is the only thing the aliased one changes. The expected frame is built by the
/// aliased SHM builder from the descriptor the payload names, and looked for in what the
/// session sent: a send that fell back to the bytes, or that named the key literally,
/// carries neither those bytes nor that header.
#[cfg(all(
    feature = "session-extshm",
    feature = "codec-push",
    feature = "pubsub-put",
    target_os = "linux"
))]
#[test]
fn publish_shm_aliased_puts_the_descriptor_on_the_wire_under_the_declared_id() {
    let (session, driver) = build_session();
    session.actions().set_shm_offer(true);
    assert!(session.actions().is_shm(), "the fixture negotiated SHM");
    // The link holds the declaration, so the key is named by it.
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("declare");
    let declared = driver.frame_count();

    let mut payload = wz_shm_host::shm_buffer::IssuedBuffer::alloc(11).expect("alloc");
    payload.write(b"zero-copy!!");
    let opts = || PublishOptions::put().with_locality(Locality::Remote);
    let meta_opts = opts();
    let meta = meta_opts.push_metadata();

    session
        .publish_shm_aliased(7, Some("/kitchen"), "home/temp/kitchen", &payload, opts())
        .expect("publish");

    assert_eq!(driver.frame_count(), declared + 1, "one Push on the wire");
    let frame = driver.frame_bytes(declared);
    let carries = |push: &wz_session_core::wire::PushOwned| {
        let bytes = encoded(push);
        frame.windows(bytes.len()).any(|w| w == bytes)
    };
    let expected = wz_session_core::push_build::build_push_shm_aliased(
        7,
        Some("/kitchen"),
        &payload.descriptor(),
        &meta,
    )
    .expect("build");
    assert!(
        carries(&expected),
        "the frame carries the descriptor under id 7 and the suffix after the declared prefix"
    );
    let literal = wz_session_core::push_build::build_push_shm_literal(
        "home/temp/kitchen",
        &payload.descriptor(),
        &meta,
    )
    .expect("build");
    assert!(
        !carries(&literal),
        "and does not name the key literally, which is what the control would be"
    );
    let inline = wz_session_core::push_build::build_push_aliased_with_meta(
        7,
        Some("/kitchen"),
        b"zero-copy!!",
        &meta,
    )
    .expect("build");
    assert!(
        !carries(&inline),
        "and does not carry the bytes, which is what a copy would send"
    );
}

/// The control of the test above: an id the link was never told names the key by its whole text,
/// the descriptor still in place of the bytes, as zenoh names a put on a face by the best
/// declaration that face holds (`zenoh/src/net/routing/dispatcher/resource.rs` @
/// `.unwrap_or_else(|| [&self.expr, suffix].concat().into())`). Turned red by a descriptor
/// built from the caller's id without asking the link (`Session::publish_shm_aliased`).
#[cfg(all(
    feature = "session-extshm",
    feature = "codec-push",
    feature = "pubsub-put",
    target_os = "linux"
))]
#[test]
fn publish_shm_aliased_names_the_key_whole_where_the_link_lacks_the_declaration() {
    let (session, driver) = build_session();
    session.actions().set_shm_offer(true);
    assert!(session.actions().is_shm(), "the fixture negotiated SHM");

    let mut payload = wz_shm_host::shm_buffer::IssuedBuffer::alloc(11).expect("alloc");
    payload.write(b"zero-copy!!");
    let opts = || PublishOptions::put().with_locality(Locality::Remote);
    let meta_opts = opts();
    let meta = meta_opts.push_metadata();
    let before = driver.frame_count();

    session
        .publish_shm_aliased(7, Some("/kitchen"), "home/temp/kitchen", &payload, opts())
        .expect("publish");

    assert_eq!(driver.frame_count(), before + 1, "one Push on the wire");
    let frame = driver.frame_bytes(before);
    let carries = |push: &wz_session_core::wire::PushOwned| {
        let bytes = encoded(push);
        frame.windows(bytes.len()).any(|w| w == bytes)
    };
    let literal = wz_session_core::push_build::build_push_shm_literal(
        "home/temp/kitchen",
        &payload.descriptor(),
        &meta,
    )
    .expect("build");
    assert!(
        carries(&literal),
        "the frame carries the descriptor under the whole key"
    );
    let aliased = wz_session_core::push_build::build_push_shm_aliased(
        7,
        Some("/kitchen"),
        &payload.descriptor(),
        &meta,
    )
    .expect("build");
    assert!(
        !carries(&aliased),
        "and not under an id the link was never told"
    );
}

/// The declared id is resolved from the outbound table: an id no declaration registered
/// sends nothing, and the id a declaration registered sends the descriptor and loops the
/// bytes back to a same-session subscriber on the RESOLVED key.
#[cfg(all(
    feature = "session-extshm",
    feature = "codec-push",
    feature = "pubsub-put",
    feature = "pubsub-allow-loop",
    target_os = "linux"
))]
#[test]
fn publish_shm_aliased_auto_resolves_the_declared_id_for_the_wire_and_the_loopback() {
    let (session, driver) = build_session();
    session.actions().set_shm_offer(true);
    assert!(session.actions().is_shm(), "the fixture negotiated SHM");
    /// What a subscriber saw: the key it fired on and the bytes it was handed.
    type Fired = Vec<(String, Vec<u8>)>;
    let got: Arc<Mutex<Fired>> = Arc::default();
    let got_cb = got.clone();
    let _sub = session.declare_subscriber("home/temp/**", SubscribeOptions::default(), move |s| {
        got_cb
            .lock()
            .unwrap()
            .push((s.keyexpr.to_string(), s.payload.to_vec()));
    });
    let mut payload = wz_shm_host::shm_buffer::IssuedBuffer::alloc(4).expect("alloc");
    payload.write(b"loop");

    // The subscriber's own declaration is a frame, so the count is read from here.
    let baseline = driver.frame_count();
    let undeclared = session.publish_shm_aliased_auto(9, None, &payload, PublishOptions::put());
    assert!(
        matches!(undeclared, Err(PublishAliasError::UnknownMapping(9))),
        "an id nothing declared is refused: {undeclared:?}"
    );
    assert_eq!(
        driver.frame_count(),
        baseline,
        "and nothing was sent for it"
    );
    assert!(got.lock().unwrap().is_empty(), "nor looped back");

    session
        .actions()
        .send_declare_keyexpr(9, "home/temp")
        .expect("declare");
    let declared = driver.frame_count();
    let delivered = session
        .publish_shm_aliased_auto(9, Some("/kitchen"), &payload, PublishOptions::put())
        .expect("publish");
    assert_eq!(delivered, 1, "one same-session subscriber");
    assert_eq!(
        driver.frame_count(),
        declared + 1,
        "and one Push on the wire"
    );
    assert_eq!(
        *got.lock().unwrap(),
        vec![("home/temp/kitchen".to_string(), b"loop".to_vec())],
        "the loopback fires on the declared prefix plus the suffix, with the bytes"
    );
}

/// A subscriber of the PUBLISHING session is handed the chunk, the page it lies on and not
/// a copy of its bytes, whether or not the session negotiated shared memory: upstream hands
/// a local subscriber the buffer (MEASURED against the real library), and the local leg is
/// not the wire's. The owner is unique again once the subscriber lets go, and a key nobody
/// here listens to fires nothing.
#[cfg(all(
    feature = "session-extshm",
    feature = "codec-push",
    feature = "pubsub-put",
    feature = "pubsub-allow-loop",
    target_os = "linux"
))]
#[test]
fn publish_shm_hands_a_same_session_subscriber_the_chunk_and_only_when_it_listens() {
    let (session, driver) = build_session();
    assert!(
        !session.actions().is_shm(),
        "no SHM negotiated: the remote leg is inline"
    );
    /// What a subscriber saw: whether the payload was the chunk, and its bytes.
    type Seen = Vec<(bool, Vec<u8>)>;
    let seen: Arc<Mutex<Seen>> = Arc::default();
    let seen_cb = seen.clone();
    let _sub = session.declare_subscriber("home/temp", SubscribeOptions::default(), move |s| {
        let is_chunk = s
            .payload_shared
            .is_some_and(|bytes| bytes.is_shared_memory());
        seen_cb.lock().unwrap().push((is_chunk, s.payload.to_vec()));
    });
    let mut payload = wz_shm_host::shm_buffer::IssuedBuffer::alloc(5).expect("alloc");
    payload.write(b"local");

    let delivered = session
        .publish_shm("home/temp", &payload, PublishOptions::put())
        .expect("publish");
    assert_eq!(delivered, 1);
    assert_eq!(
        *seen.lock().unwrap(),
        vec![(true, b"local".to_vec())],
        "the subscriber was handed the chunk, with its bytes"
    );
    assert!(
        payload.is_unique(),
        "and gave its reference back when the sample was dropped"
    );
    assert_eq!(
        driver.frame_count(),
        2,
        "the declaration and the inline put"
    );

    // A key nobody here listens to fires nothing, and leaves the owner unique.
    let delivered = session
        .publish_shm("home/other", &payload, PublishOptions::put())
        .expect("publish");
    assert_eq!(delivered, 0);
    assert_eq!(seen.lock().unwrap().len(), 1, "the subscriber did not fire");
    assert!(payload.is_unique());
}

/// R3069 -- whether a subscriber of the publishing session holds the chunk ALONE depends on
/// whether the put gave the buffer up. The real library moves a put's buffer into the sample,
/// so a callback that runs inside the put finds the one reference and may write the buffer
/// again; a put that goes on holding its own, or a buffer another `Arc` still names, leaves a
/// second holder. The three rows are the three answers, in the order they are asked.
#[cfg(all(
    feature = "session-extshm",
    feature = "codec-push",
    feature = "pubsub-put",
    feature = "pubsub-allow-loop",
    target_os = "linux"
))]
#[test]
fn a_chunk_handed_to_the_local_leg_is_the_subscribers_sole_holder_only_when_nothing_else_holds_it()
{
    let (session, _driver) = build_session();
    let sole: Arc<Mutex<Vec<bool>>> = Arc::default();
    let sole_cb = sole.clone();
    let _sub = session.declare_subscriber("home/temp", SubscribeOptions::default(), move |s| {
        // Read INSIDE the callback: it runs inside the call, before the caller can drop
        // anything it still holds.
        let unique = s
            .payload_shared
            .and_then(|bytes| bytes.shm_chunk().map(|view| view.is_unique()))
            .unwrap_or(false);
        sole_cb.lock().unwrap().push(unique);
    });
    let make = || {
        let mut payload = wz_shm_host::shm_buffer::IssuedBuffer::alloc(5).expect("alloc");
        payload.write(b"local");
        payload
    };

    // The put gave the buffer up.
    let handed = session.deliver_shm_local_owned(
        "home/temp",
        std::sync::Arc::new(make()),
        PublishOptions::put(),
    );
    assert_eq!(handed, 1);
    // The put goes on holding its buffer.
    let kept = make();
    session
        .publish_shm("home/temp", &kept, PublishOptions::put())
        .expect("publish");
    // The put gave its `Arc` up, and another of the same chunk is alive.
    let other = std::sync::Arc::new(make());
    session.deliver_shm_local_owned("home/temp", other.clone(), PublishOptions::put());

    assert_eq!(
        *sole.lock().unwrap(),
        vec![true, false, false],
        "sole holder after a hand-over; not while the put keeps its reference; not while \
         another `Arc` of the chunk is alive"
    );
    drop(other);
}

/// The same answer for a put that gives up the engine-neutral handle a port publish carries: the
/// handle is let go before the callback runs, so the subscriber holds the chunk alone, unless a
/// second handle of it is still alive. Turned red by a local leg that keeps the handle past the
/// callbacks (`ShmHand::into_view` borrowing it) or that clones it in.
#[cfg(all(
    feature = "session-extshm",
    feature = "codec-push",
    feature = "pubsub-put",
    feature = "pubsub-allow-loop",
    target_os = "linux"
))]
#[test]
fn a_handle_handed_to_the_local_leg_is_let_go_before_the_subscriber_runs() {
    let (session, _driver) = build_session();
    let sole: Arc<Mutex<Vec<bool>>> = Arc::default();
    let sole_cb = sole.clone();
    let _sub = session.declare_subscriber("home/temp", SubscribeOptions::default(), move |s| {
        let unique = s
            .payload_shared
            .and_then(|bytes| bytes.shm_chunk().map(|view| view.is_unique()))
            .unwrap_or(false);
        sole_cb.lock().unwrap().push(unique);
    });
    let make = || {
        let mut payload = wz_shm_host::shm_buffer::IssuedBuffer::alloc(6).expect("alloc");
        payload.write(b"handle");
        wz_shm_host::shm_buffer::IssuedBuffer::into_send_handle(std::sync::Arc::new(payload))
    };

    let handed = session.deliver_shm_local_handle("home/temp", make(), PublishOptions::put());
    assert_eq!(handed, 1, "the subscriber was delivered to");
    let other = make();
    let also = session.deliver_shm_local_handle("home/temp", other.clone(), PublishOptions::put());
    assert_eq!(also, 1, "the subscriber was delivered to again");
    let nobody = session.deliver_shm_local_handle("home/other", make(), PublishOptions::put());
    assert_eq!(nobody, 0, "a key nobody here listens to fires nothing");

    assert_eq!(
        *sole.lock().unwrap(),
        vec![true, false],
        "sole holder after a hand-over; not while another handle of the chunk is alive"
    );
    drop(other);
}

/// R3061 -- the getter's twin of the test above: a queryable of THIS session that a chunk-valued
/// get reaches is handed the chunk, not a copy of its bytes, and a get nobody here answers
/// leaves the owner unique. The plain get beside it is the control that says the answer
/// "shared memory" comes from the value and not from the queryable.
#[cfg(all(
    feature = "session-extshm",
    feature = "query-get",
    feature = "query-queryable",
    feature = "query-value",
    target_os = "linux"
))]
#[test]
fn query_shm_hands_a_same_session_queryable_the_chunk_and_only_when_it_listens() {
    let (session, _driver) = build_session();
    /// What a queryable saw: whether the value was the chunk, and its bytes.
    type Seen = Vec<(bool, Vec<u8>)>;
    let seen: Arc<Mutex<Seen>> = Arc::default();
    let seen_cb = seen.clone();
    let _queryable = session
        .declare_queryable(
            "home/temp",
            QueryableOptions::default(),
            move |query, _out| {
                let is_chunk = query
                    .payload_shared
                    .is_some_and(|bytes| bytes.is_shared_memory());
                seen_cb
                    .lock()
                    .unwrap()
                    .push((is_chunk, query.payload.unwrap_or_default().to_vec()));
            },
        )
        .expect("query-queryable is ON in this test build");
    let mut payload = wz_shm_host::shm_buffer::IssuedBuffer::alloc(5).expect("alloc");
    payload.write(b"local");
    let payload = Arc::new(payload);
    let local = || QueryOptions::get().with_allowed_destination(Locality::SessionLocal);

    session
        .query_shm("home/temp", local(), &payload.send_handle(), |_| {}, |_| {})
        .expect("query");
    assert_eq!(
        *seen.lock().unwrap(),
        vec![(true, b"local".to_vec())],
        "the queryable was handed the chunk, with its bytes"
    );
    assert!(
        payload.is_unique(),
        "and gave its reference back when the query was dropped"
    );

    // The control: the same bytes as a plain value are bytes.
    let mut plain = local();
    plain.payload = Some(std::borrow::Cow::Owned(b"local".to_vec()));
    session
        .query("home/temp", plain, |_| {}, |_| {})
        .expect("query");
    assert_eq!(
        seen.lock().unwrap()[1],
        (false, b"local".to_vec()),
        "a plain value is not shared memory"
    );

    // A key nobody here answers fires nothing, and leaves the owner unique.
    session
        .query_shm(
            "home/other",
            local(),
            &payload.send_handle(),
            |_| {},
            |_| {},
        )
        .expect("query");
    assert_eq!(seen.lock().unwrap().len(), 2, "the queryable did not fire");
    assert!(payload.is_unique());
}

/// Without negotiated shared memory the aliased SHM publish is the ordinary aliased publish
/// of the bytes read back out of the segment: the API is always usable.
#[cfg(all(
    feature = "session-extshm",
    feature = "codec-push",
    feature = "pubsub-put",
    target_os = "linux"
))]
#[test]
fn publish_shm_aliased_without_negotiated_shm_sends_the_bytes_under_the_declared_id() {
    let (session, driver) = build_session();
    assert!(
        !session.actions().is_shm(),
        "the fixture negotiated nothing"
    );
    // The id is declared first, as `Session::publish_aliased` requires: a session names a key by
    // an id only once it has declared it, and sends the literal otherwise.
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let mut payload = wz_shm_host::shm_buffer::IssuedBuffer::alloc(5).expect("alloc");
    payload.write(b"bytes");
    let opts = PublishOptions::put().with_locality(Locality::Remote);
    let meta = opts.push_metadata();

    session
        .publish_shm_aliased(7, None, "home/temp", &payload, opts.clone())
        .expect("publish");

    // Frame 0 is the declaration.
    let frame = driver.frame_bytes(1);
    let expected = encoded(
        &wz_session_core::push_build::build_push_aliased_with_meta(7, None, b"bytes", &meta)
            .expect("build"),
    );
    assert!(
        frame.windows(expected.len()).any(|w| w == expected),
        "the inline aliased Put, which is what an unnegotiated session owes"
    );
}

/// R3040 -- THE STAMP: a session whose Open exchange named handoff counters
/// acknowledges the shared-memory slices it receives through them, and stops when
/// a new establishment begins.
///
/// This is the step the oracle legs cannot witness on a host without the
/// shared-memory source build, and the one that puts the handoff where the
/// received slices are counted: the Open exchange opens it in the session's
/// actions, and the unicast dispatch SSOT hands it to the registry on the next
/// iteration. The exchange here is the real one, forged from the public encoders
/// (the peer's InitSyn, then an OpenSyn echoing OUR challenge and naming a counter
/// block), and the Put is a real slot-backed payload sent the way production
/// sends one, so the acknowledgement is read at the end of the whole path and not
/// at one seam of it.
#[cfg(all(
    feature = "session-extshm",
    feature = "codec-push",
    feature = "pubsub-put",
    target_os = "linux"
))]
#[test]
fn a_session_acknowledges_the_shm_slices_it_receives_through_the_counters_its_peer_named() {
    use wz_session_core::extshm::{
        encode_shm_init_syn_body, encode_shm_open_syn_body, encode_shm_zbuf_ext, ShmAuthenticator,
        ShmHandoff, ShmHandoffCounters, SHM_PRIORITY_BANDS,
    };

    const PEER_SEGMENT: u32 = 77;
    const LOCAL_CHALLENGE: u64 = 0x5EED;
    const COUNTERS: [u16; SHM_PRIORITY_BANDS] = [10, 11, 12, 13, 14, 15, 16, 17];

    struct BandLog(Arc<Mutex<Vec<usize>>>);
    impl ShmHandoff for BandLog {
        fn on_rx(&self, band: usize) {
            self.0.lock().unwrap().push(band);
        }
    }

    /// An authenticator that can see the peer's segment and open its counters,
    /// recording every acknowledgement the handoff it hands out is asked for.
    struct Auth {
        bands: Arc<Mutex<Vec<usize>>>,
    }
    impl ShmAuthenticator for Auth {
        fn local_segment_id(&self) -> u32 {
            1
        }
        fn local_challenge(&self) -> u64 {
            LOCAL_CHALLENGE
        }
        fn open_peer_challenge(&self, segment_id: u32) -> Option<u64> {
            (segment_id == PEER_SEGMENT).then_some(0xA11CE)
        }
        fn open_peer_handoff(
            &self,
            peer_segment: u32,
            counters: &[u16; SHM_PRIORITY_BANDS],
        ) -> Result<Option<Box<dyn ShmHandoff>>, wz_session_core::extshm::ShmHandoffRefused>
        {
            assert_eq!(peer_segment, PEER_SEGMENT, "the peer's own segment");
            assert_eq!(*counters, COUNTERS, "the ids the peer named, in band order");
            Ok(Some(Box::new(BandLog(self.bands.clone()))))
        }
    }

    let (session, _driver) = build_session();
    let bands: Arc<Mutex<Vec<usize>>> = Arc::default();
    session.actions().install_shm_auth(Box::new(Auth {
        bands: bands.clone(),
    }));
    session.actions().set_shm_offer(true);

    // The Open exchange, from the ACCEPTOR's side: the initiator's InitSyn names
    // its segment, and its OpenSyn echoes our challenge and names its counters.
    let init_syn = encode_shm_zbuf_ext(&encode_shm_init_syn_body(PEER_SEGMENT)).expect("fits");
    session
        .actions()
        .shm_recv_init_syn(std::slice::from_ref(&init_syn));
    let open_syn = encode_shm_zbuf_ext(&encode_shm_open_syn_body(
        LOCAL_CHALLENGE,
        ShmHandoffCounters::PerPriority(COUNTERS),
    ))
    .expect("fits");
    session
        .actions()
        .shm_recv_open_syn(&[open_syn])
        .expect("the proof stands");
    assert!(session.actions().is_shm(), "the proof stood, so SHM stands");

    let got: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let got_cb = got.clone();
    let _sub = session.declare_subscriber("demo/shm", SubscribeOptions::default(), move |s| {
        got_cb.lock().unwrap().push(s.payload.to_vec());
    });

    // One shared-memory Put, sent as production sends it: a reference taken for the
    // receiver, and the descriptor built from that reference.
    let dispatch_one = |text: &[u8]| {
        let mut payload = wz_shm_host::shm_buffer::IssuedBuffer::alloc(text.len()).expect("alloc");
        payload.write(text);
        let wire = payload.wire_reference();
        let push = wz_session_core::push_build::build_push_shm_literal(
            "demo/shm",
            &wire.descriptor(),
            &wz_session_core::metadata::PushMetadata::default(),
        )
        .expect("build the SHM Put");
        wire.commit();
        let outcome = vec![wz_session_core::network_message::NetworkMessage::Push(
            Box::new(push),
        )];
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            session.dispatch_iteration_event(event)
        });
    };

    dispatch_one(b"first");
    assert_eq!(*got.lock().unwrap(), vec![b"first".to_vec()], "delivered");
    assert_eq!(
        *bands.lock().unwrap(),
        [5],
        "and acknowledged once, at the default priority's band"
    );

    // A NEW establishment: the old peer's handoff is withdrawn from the registry,
    // so a Put after it writes no counter of the peer this session has left.
    session
        .actions()
        .shm_recv_init_syn(std::slice::from_ref(&init_syn));
    dispatch_one(b"second");
    assert_eq!(got.lock().unwrap().len(), 2, "still delivered");
    assert_eq!(
        *bands.lock().unwrap(),
        [5],
        "but not acknowledged through the handoff of the peer that was left"
    );
}

/// R3065 -- NEGOTIATING SHARED MEMORY IS NOT ENOUGH TO BE SENT A DESCRIPTOR: the peer's reader must
/// have a client for the buffer's protocol. The session reads the list its peer's segment
/// advertises when it records that segment, and `shm_admits` is the one question every transmit
/// path asks. MEASURED against the real library: a chunk of a custom protocol put to a receiver
/// that lists only POSIX was never delivered on wz and was delivered as bytes by the real sender.
#[cfg(all(
    feature = "session-extshm",
    feature = "codec-init-body",
    target_os = "linux"
))]
#[test]
fn a_session_admits_a_protocol_only_when_the_peer_lists_it() {
    use wz_session_core::extshm::{
        encode_shm_init_syn_body, encode_shm_open_syn_body, encode_shm_zbuf_ext, ShmAuthenticator,
        ShmHandoffCounters, SHM_PRIORITY_BANDS,
    };

    const PEER_SEGMENT: u32 = 77;
    const LOCAL_CHALLENGE: u64 = 0x5EED;

    struct Auth {
        list: Option<Vec<u32>>,
    }
    impl ShmAuthenticator for Auth {
        fn local_segment_id(&self) -> u32 {
            1
        }
        fn local_challenge(&self) -> u64 {
            LOCAL_CHALLENGE
        }
        fn open_peer_challenge(&self, segment_id: u32) -> Option<u64> {
            (segment_id == PEER_SEGMENT).then_some(0xA11CE)
        }
        fn open_peer_protocols(&self, segment_id: u32) -> Option<Vec<u32>> {
            (segment_id == PEER_SEGMENT)
                .then(|| self.list.clone())
                .flatten()
        }
    }

    // A session that has run the acceptor's side of the establishment against a peer that
    // advertises `list`, so it negotiated shared memory.
    let established = |list: Option<Vec<u32>>| {
        let (session, _driver) = build_session();
        session.actions().install_shm_auth(Box::new(Auth { list }));
        session.actions().set_shm_offer(true);
        let init_syn = encode_shm_zbuf_ext(&encode_shm_init_syn_body(PEER_SEGMENT)).expect("fits");
        session
            .actions()
            .shm_recv_init_syn(std::slice::from_ref(&init_syn));
        let open_syn = encode_shm_zbuf_ext(&encode_shm_open_syn_body(
            LOCAL_CHALLENGE,
            ShmHandoffCounters::Disabled,
        ))
        .expect("fits");
        session
            .actions()
            .shm_recv_open_syn(&[open_syn])
            .expect("the proof stands");
        assert!(session.actions().is_shm(), "the proof stood, so SHM stands");
        let _ = SHM_PRIORITY_BANDS;
        session
    };

    let posix_only = established(Some(vec![0]));
    assert!(posix_only.actions().shm_admits(0), "POSIX is listed");
    assert!(
        !posix_only.actions().shm_admits(100500),
        "a protocol the peer's reader has no client for is not sent as a descriptor"
    );

    let with_custom = established(Some(vec![0, 100500]));
    assert!(with_custom.actions().shm_admits(100500));

    let unknown = established(None);
    assert!(
        unknown.actions().shm_admits(100500),
        "a list that cannot be read admits what it always admitted"
    );

    let withdrawn = established(Some(vec![0, 100500]));
    withdrawn.actions().set_shm_offer(false);
    assert!(
        !withdrawn.actions().shm_admits(0),
        "a session that did not negotiate shared memory admits no protocol at all"
    );
}

// ── R311y739 Session::new auto-wire of OUR keyexpr id space ──

/// Build an `IterationEvent`-shaped inbound Push whose keyexpr is an `M=0`
/// (`Mapping::Receiver`) alias — an id that names OUR space. This is the exact
/// wire shape a zenoh peer emits once we have declared a keyexpr, because
/// `get_best_key` prefers `ctx.remote_expr_id` and stamps it `Mapping::Receiver`
/// (`zenoh/src/net/routing/dispatcher/resource.rs:625`).
#[cfg(all(feature = "codec-push", feature = "declare-keyexpr"))]
fn inbound_push_aliased_in_our_space(
    mapping_id: wz_session_core::wire_id::ExprId,
    payload: &[u8],
) -> Vec<wz_session_core::network_message::NetworkMessage> {
    let push = wz_codecs::lent::Push {
        keyexpr: wz_codecs::lent::Wireexpr {
            body: wz_codecs::lent::WireexprVariant::WireexprNonlocal(
                wz_codecs::lent::WireexprNonlocal {
                    id: mapping_id,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                },
            ),
        },
        body: wz_codecs::lent::PushVariant::CodecZenohMsgPut(wz_codecs::lent::MsgPut {
            payload_len: Some(payload.len() as u64).into(),
            extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                extensions: None,
                payload: wz_codecs::Bytes::try_from(payload).unwrap(),
            },
            ..Default::default()
        }),
        ..wz_codecs::lent::Push::default()
    }
    .try_into_owned_in::<wz_session_core::wire::WireStorage>()
    .expect("fixture Push is representable");
    vec![wz_session_core::network_message::NetworkMessage::Push(
        Box::new(push),
    )]
}

/// A frame of Puts as an owned batch: `(id, suffix, payload)` each, a literal key for id 0 and
/// an alias of the sending peer's for any other.
#[cfg(all(feature = "codec-push", feature = "pubsub-put"))]
fn plain_puts_frame(
    puts: &[(wz_session_core::wire_id::ExprId, Option<&str>, &[u8])],
) -> Vec<wz_session_core::network_message::NetworkMessage> {
    puts.iter()
        .map(|(id, suffix, payload)| {
            let push = match (*id, *suffix) {
                (0, Some(key)) => wz_session_core::push_build::build_push_literal(key, payload),
                (id, suffix) => {
                    wz_session_core::push_build::build_push_aliased(id, suffix, payload)
                }
            }
            .expect("a Put within the bounds");
            wz_session_core::network_message::NetworkMessage::Push(Box::new(push))
        })
        .collect()
}

/// A frame of Puts through a whole session calls the subscriber's callback once per Put that
/// routes, in the order they lie in the frame, with its key, payload and reliability; a key
/// nobody declared is dropped.
#[cfg(all(feature = "codec-push", feature = "pubsub-put"))]
#[test]
fn a_frame_of_plain_puts_calls_the_callback_once_per_put_in_order() {
    let (session, _driver) = build_session();
    let seen = Arc::new(std::sync::Mutex::new(Vec::<(String, Vec<u8>, bool)>::new()));
    let seen_cb = seen.clone();
    let _sub = session
        .declare_subscriber("home/**", SubscribeOptions::default(), move |sample| {
            seen_cb.lock().unwrap().push((
                sample.keyexpr.to_string(),
                sample.payload.to_vec(),
                sample.reliability == wz_session_core::reliability::Reliability::Reliable,
            ));
        })
        .expect("declared");

    let outcome = plain_puts_frame(&[
        (0, Some("home/a"), b"1"),
        (0, Some("home/b"), b"22"),
        (9, None, b"nobody declared 9"),
        (0, Some("home/a"), b"333"),
    ]);
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            ("home/a".to_string(), b"1".to_vec(), true),
            ("home/b".to_string(), b"22".to_vec(), true),
            ("home/a".to_string(), b"333".to_vec(), true),
        ]
    );
}

/// A callback that undeclares its own subscriber in the middle of a frame is not called for
/// the Puts after it: the frame's calls are one staged job, and the job looks at the cell
/// between them.
#[cfg(all(feature = "codec-push", feature = "pubsub-put"))]
#[test]
fn a_callback_that_undeclares_itself_is_not_called_again_in_the_same_frame() {
    let (session, _driver) = build_session();
    let slot = Arc::new(std::sync::Mutex::new(None));
    let calls = Arc::new(AtomicUsize::new(0));
    let (slot_cb, calls_cb) = (slot.clone(), calls.clone());
    let sub = session
        .declare_subscriber("home/**", SubscribeOptions::default(), move |_| {
            calls_cb.fetch_add(1, Ordering::SeqCst);
            if let Some(sub) = slot_cb.lock().unwrap().take() {
                let sub: Subscriber<crate::runtime_impl::TokioRuntime> = sub;
                sub.undeclare();
            }
        })
        .expect("declared");
    *slot.lock().unwrap() = Some(sub);

    let outcome = plain_puts_frame(&[
        (0, Some("home/a"), b"1"),
        (0, Some("home/a"), b"2"),
        (0, Some("home/a"), b"3"),
    ]);
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "the first call undeclared the subscriber; the two after it must not reach it"
    );
}

/// A shared callback hears a frame of Puts from the dispatch that matched it, before the
/// dispatch returns: once a Put that routes, in the order they lie in the frame, with its key and
/// payload. Red on a dispatch whose span does not hand over what its rows owed it.
#[cfg(all(feature = "codec-push", feature = "pubsub-put"))]
#[test]
fn a_shared_callback_hears_a_frame_of_plain_puts_from_the_dispatch_that_matched_it() {
    let (session, _driver) = build_session();
    let seen = Arc::new(std::sync::Mutex::new(Vec::<(String, Vec<u8>)>::new()));
    let seen_cb = seen.clone();
    let _sub = session
        .declare_subscriber_shared("home/**", SubscribeOptions::default(), move |sample| {
            seen_cb
                .lock()
                .unwrap()
                .push((sample.keyexpr.to_string(), sample.payload.to_vec()));
        })
        .expect("declared");

    let first = plain_puts_frame(&[
        (0, Some("home/a"), b"1"),
        (0, Some("home/a"), b"2"),
        (9, None, b"nobody declared 9"),
        (0, Some("home/b"), b"3"),
    ]);
    crate::session_glue::deliver_frame_for_test(&first, |event| {
        session.dispatch_iteration_event(event)
    });
    let second = plain_puts_frame(&[(0, Some("home/b"), b"4")]);
    crate::session_glue::deliver_frame_for_test(&second, |event| {
        session.dispatch_iteration_event(event)
    });

    let want: Vec<(String, Vec<u8>)> = [
        ("home/a", "1"),
        ("home/a", "2"),
        ("home/b", "3"),
        ("home/b", "4"),
    ]
    .iter()
    .map(|(key, payload)| (key.to_string(), payload.as_bytes().to_vec()))
    .collect();
    assert_eq!(*seen.lock().unwrap(), want);
}

/// A shared callback that undeclares its own subscriber in the middle of a frame is not handed
/// the Puts after it: each owed Put reads the subscriber's latch before it is handed. Red on a
/// hand-over that does not read the retirement.
#[cfg(all(feature = "codec-push", feature = "pubsub-put"))]
#[test]
fn a_shared_callback_that_undeclares_itself_is_not_handed_the_rest_of_its_frame() {
    let (session, _driver) = build_session();
    let slot = Arc::new(std::sync::Mutex::new(None));
    let calls = Arc::new(AtomicUsize::new(0));
    let (slot_cb, calls_cb) = (slot.clone(), calls.clone());
    let sub = session
        .declare_subscriber_shared("home/**", SubscribeOptions::default(), move |_| {
            calls_cb.fetch_add(1, Ordering::SeqCst);
            if let Some(sub) = slot_cb.lock().unwrap().take() {
                let sub: Subscriber<crate::runtime_impl::TokioRuntime> = sub;
                sub.undeclare();
            }
        })
        .expect("declared");
    *slot.lock().unwrap() = Some(sub);

    let outcome = plain_puts_frame(&[
        (0, Some("home/a"), b"1"),
        (0, Some("home/a"), b"2"),
        (0, Some("home/a"), b"3"),
    ]);
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "the first call undeclared the subscriber; the two after it must not reach it"
    );
}

/// A shared callback is handed a loopback publish, which no dispatch's span owes it, from the
/// deferred queue the publish drains before it returns. Red on a sink that drops what no span
/// is open for.
#[cfg(all(
    feature = "codec-push",
    feature = "pubsub-put",
    feature = "pubsub-allow-loop"
))]
#[test]
fn a_shared_callback_hears_a_loopback_publish_before_the_publish_returns() {
    let (session, _driver) = build_session();
    let heard = Arc::new(AtomicUsize::new(0));
    let heard_cb = heard.clone();
    let _sub = session
        .declare_subscriber_shared("home/loop", SubscribeOptions::default(), move |sample| {
            assert_eq!(sample.payload, b"x");
            heard_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("declared");
    session
        .publish("home/loop", b"x", PublishOptions::put())
        .unwrap();
    assert_eq!(heard.load(Ordering::SeqCst), 1);
}

/// R311y739 — THE WIRING PROOF, and it is deliberately end-to-end rather than a
/// field read: `Session::new` installs the actions bundle as our id space, a
/// later `send_declare_keyexpr` writes into that same bundle, and an inbound
/// `M=0` alias for the declared id fires the subscriber.
///
/// Wired is not driven. An assertion that the slot is `Some(..)` would pass
/// against an install of the WRONG object, against a table that never fills,
/// and against a resolver that ignores the install. Firing the callback is the
/// claim that all three hold at once.
///
/// Before R311y739 this Push was dropped: the registry held only the peer's
/// space and an `M=0` alias resolved to `None`.
#[cfg(all(
    feature = "codec-push",
    feature = "declare-keyexpr",
    feature = "pubsub-put"
))]
#[test]
fn an_inbound_alias_in_our_own_space_fires_a_subscriber_after_session_new() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");

    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let _sub = session.declare_subscriber("home/temp", SubscribeOptions::default(), move |_| {
        fired_cb.fetch_add(1, Ordering::SeqCst);
    });

    let outcome = inbound_push_aliased_in_our_space(7, b"22.5");
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "an M=0 alias for an id THIS session declared must resolve to \
         `home/temp` and fire -- `Session::new` wires our id space, and \
         `send_declare_keyexpr` fills it",
    );
}

/// ANTI-VACUITY twin. Releasing the install restores the pre-R311y739 refusal,
/// so the test above is measuring the INSTALL rather than some unconditional
/// resolution. The declaration and the subscriber are identical; only the
/// install differs.
#[cfg(all(
    feature = "codec-push",
    feature = "declare-keyexpr",
    feature = "pubsub-put"
))]
#[test]
fn the_same_alias_fires_nobody_once_our_space_is_released() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    session.clear_own_mapping_space();

    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let _sub = session.declare_subscriber("home/temp", SubscribeOptions::default(), move |_| {
        fired_cb.fetch_add(1, Ordering::SeqCst);
    });

    let outcome = inbound_push_aliased_in_our_space(7, b"22.5");
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    assert_eq!(
        fired.load(Ordering::SeqCst),
        0,
        "with no own space the alias resolves nothing -- this is what every \
         such Push did before R311y739",
    );
}

/// R311y739 — the install tracks the table's RETRACTIONS, because it is the
/// table itself and not a copy of it. `send_undeclare_kexpr` prunes the entry
/// and the very next inbound alias for that id stops resolving.
///
/// This is the assertion a mirrored `HashMap` inside the registry would fail:
/// it would have been filled at declare time and never told about the prune.
#[cfg(all(
    feature = "codec-push",
    feature = "declare-keyexpr",
    feature = "declare-undeclare",
    feature = "pubsub-put"
))]
#[test]
fn an_undeclared_alias_stops_resolving_without_a_second_install() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");

    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let _sub = session.declare_subscriber("home/temp", SubscribeOptions::default(), move |_| {
        fired_cb.fetch_add(1, Ordering::SeqCst);
    });

    let outcome = inbound_push_aliased_in_our_space(7, b"22.5");
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });
    assert_eq!(fired.load(Ordering::SeqCst), 1, "resolves while declared");

    let _ = session.actions().send_undeclare_kexpr(7);
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });
    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "after the retraction the same alias must resolve nothing -- the \
         registry reads the live table, never a snapshot of it",
    );
}

// ── R236 Session::new auto-wire from SessionInitParams.zid ──

#[test]
fn session_new_auto_wires_set_own_zid_from_params() {
    // R236 — Session::new forwards `actions.params.zid` into the
    // subscriber registry's own_zid slot at construction time so
    // the application is shielded by the R231 self-echo dedup
    // guard without an explicit hook against the FSM
    // open-handshake completion event. Mirrors zenoh-pico's
    // `_z_session_init` which stamps `_local_zid` at session
    // creation (`vendor/zenoh-pico/src/session/utils.c` @ `zn->_local_zid = *zid;`).
    let (session, _driver) = build_session();
    // The `fixture_session_init_params()` SSOT seeds zid = [0x01; 4];
    // this test only pins that whatever zid the params carry is the
    // one auto-wired into the registry, not a specific byte pattern.
    let fixture_zid: Vec<u8> = vec![0x01; 4];
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .subscribers
            .own_zid(),
        Some(&fixture_zid[..]),
        "Session::new auto-wires own_zid from SessionInitParams.zid"
    );
}

/// A session's zid is one to sixteen bytes by its type, so the install at construction holds for
/// a zid at either end of the range and is never skipped: the session zid and the registry's
/// own zid are the same bytes.
#[test]
fn session_new_installs_a_zid_at_either_end_of_the_range() {
    for zid in [
        wz_session_core::session_zid::SessionZid::from([0xA1]),
        wz_session_core::session_zid::SessionZid::from([0xB2; 16]),
    ] {
        let mut params = fixture_session_init_params();
        params.zid = zid;
        let (actions, _driver) = recording_actions_with_params(params);
        let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
        let clock = Arc::new(TokioTime::new());
        let session = TokioSession::new(actions, observer, clock);
        assert_eq!(session.zid(), zid);
        assert_eq!(
            session
                .observer()
                .lock()
                .unwrap()
                .face_ref()
                .subscribers
                .own_zid(),
            Some(zid.as_slice()),
            "Session::new installs the session zid as the registry's own zid"
        );
    }
}

// ── R232 PublishOptions metadata propagation ──

/// Capture every sample fired through the loopback path so the
/// metadata-propagation tests can assert against the projected
/// Sample without racing the subscriber callback.
fn record_loopback_samples(session: &TokioSession, pattern: &str) -> Arc<Mutex<Vec<Sample>>> {
    let captured = Arc::new(Mutex::new(Vec::<Sample>::new()));
    let captured_clone = captured.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe(pattern, move |s| {
            captured_clone.lock().unwrap().push(Sample::from_record(s));
        })
        .expect("no quota is stated on this table");
    captured
}

#[cfg(all(
    feature = "pubsub-attachment",
    feature = "pubsub-timestamp",
    feature = "pubsub-encoding",
    feature = "pubsub-source-info",
    feature = "pubsub-qos"
))]
#[test]
fn publish_options_with_metadata_setters_chain() {
    use crate::sample::{EncodingHint, SourceInfo};
    // Builder ergonomics: every R232 with_* setter is chainable
    // and pins exactly the field it names, leaving the other
    // four metadata slots untouched.
    let opts = PublishOptions::put()
        .with_timestamp(TimestampHint::new(0x1122_3344_5566_7788, &[0xAA, 0xBB]).unwrap())
        .with_encoding(EncodingHint {
            packed_id: 13,
            schema: Some("application/json".into()),
        })
        .with_source_info(SourceInfo::new(&[0x01, 0x02, 0x03, 0x04], 7, 42))
        .with_attachment(b"meta")
        .with_qos(QosLevel::from_raw(0b0001_1010));
    let ts = opts.timestamp.as_ref().unwrap();
    assert_eq!(ts.time, 0x1122_3344_5566_7788);
    assert_eq!(ts.zid, vec![0xAA, 0xBB]);
    let enc = opts.encoding.as_ref().unwrap().view();
    assert_eq!(enc.packed_id, 13);
    assert_eq!(enc.schema, Some(&b"application/json"[..]));
    let si = opts.source_info.as_ref().unwrap();
    assert_eq!(si.zid_len, 4);
    assert_eq!(si.eid, 7);
    assert_eq!(si.sn, 42);
    assert_eq!(opts.attachment, Some(&b"meta"[..]));
    assert_eq!(opts.qos.unwrap().raw, 0b0001_1010);
}

// R311y308 — the loopback gate NEG. Each metadata field is written through the
// PUB FIELD, deliberately bypassing the gated `with_*` setter that does not
// exist in this subset (`#[non_exhaustive]` blocks struct-literal construction,
// NOT field assignment — that is the exact back door y308 closed). Before y308
// `build_loopback_sample` copied all five fields ungated, so each assertion
// below was `Some(..)` in a build that never composed the feature, falsifying
// the manifest's "Feature-off: nothing is set nor written". The wire leg always
// dropped them; this was loopback-only, process-local.
//
// Each arm is `not(feature)`-gated, so it only compiles in a subset that omits
// that feature — Layer C1bj drives those subsets. Without such a lane these
// tests never build and the gate would be unproven [[a skip is green]].
// R311y309 — the WIRE-METADATA gate NEG, the sibling of the loopback NEGs
// below. `push_metadata` is what the remote leg hands to the Push builder, and
// `PushMetadata::is_express` reads its `qos` UNGATED, feeding the
// transport-batching drain — so before y309 a pub-field `qos` write in a
// `pubsub-qos`-off build produced no wire QoS byte yet still changed the Frame
// count and SN sequence. Asserting on `push_metadata()` pins the gate at the
// producer, which is where the leak was.
#[cfg(all(feature = "codec-push", not(feature = "pubsub-qos")))]
#[test]
fn push_metadata_drops_qos_when_feature_off() {
    let mut opts = PublishOptions::put();
    // the express bit (1 << 4) — the sub-field with a transport-visible effect
    opts.qos = Some(crate::sample::QosLevel::from_raw(1 << 4));
    let meta = opts.push_metadata();
    assert!(
        meta.qos.is_none(),
        "pubsub-qos off: a pub-field-written qos must not reach PushMetadata"
    );
    assert!(
        !meta.is_express(),
        "pubsub-qos off: the express bit must not drive the transport-batching drain"
    );
}

#[cfg(all(feature = "pubsub-allow-loop", not(feature = "pubsub-timestamp")))]
#[test]
fn loopback_drops_timestamp_when_feature_off() {
    let mut opts = PublishOptions::put();
    opts.timestamp =
        Some(crate::sample::TimestampHint::new(0x1122_3344_5566_7788, &[0xAA]).unwrap());
    let s = super::publish_common::build_loopback_sample("k", b"v", &opts);
    assert!(
        s.timestamp.is_none(),
        "pubsub-timestamp off: a pub-field-written timestamp must not reach the loopback Sample"
    );
}

#[cfg(all(feature = "pubsub-allow-loop", not(feature = "pubsub-encoding")))]
#[test]
fn loopback_drops_encoding_when_feature_off() {
    let mut opts = PublishOptions::put();
    opts.encoding = Some(wz_session_core::publish_options::PublishEncoding::Owned(
        crate::sample::EncodingHint {
            packed_id: 13,
            schema: Some("application/json".into()),
        },
    ));
    let s = super::publish_common::build_loopback_sample("k", b"v", &opts);
    assert!(
        s.encoding.is_none(),
        "pubsub-encoding off: a pub-field-written encoding must not reach the loopback Sample"
    );
}

#[cfg(all(feature = "pubsub-allow-loop", not(feature = "pubsub-source-info")))]
#[test]
fn loopback_drops_source_info_when_feature_off() {
    let mut opts = PublishOptions::put();
    opts.source_info = Some(crate::sample::SourceInfo::new(
        &[0x01, 0x02, 0x03, 0x04],
        7,
        42,
    ));
    let s = super::publish_common::build_loopback_sample("k", b"v", &opts);
    assert!(
        s.source_info.is_none(),
        "pubsub-source-info off: a pub-field-written source_info must not reach the loopback Sample"
    );
}

#[cfg(all(feature = "pubsub-allow-loop", not(feature = "pubsub-attachment")))]
#[test]
fn loopback_drops_attachment_when_feature_off() {
    let mut opts = PublishOptions::put();
    opts.attachment = Some(b"meta");
    let s = super::publish_common::build_loopback_sample("k", b"v", &opts);
    assert!(
        s.attachment.is_none(),
        "pubsub-attachment off: a pub-field-written attachment must not reach the loopback Sample"
    );
}

#[cfg(all(feature = "pubsub-allow-loop", not(feature = "pubsub-qos")))]
#[test]
fn loopback_drops_qos_when_feature_off() {
    let mut opts = PublishOptions::put();
    opts.qos = Some(crate::sample::QosLevel::from_raw(0b0001_1010));
    let s = super::publish_common::build_loopback_sample("k", b"v", &opts);
    assert!(
        s.qos.is_none(),
        "pubsub-qos off: a pub-field-written qos must not reach the loopback Sample"
    );
}

#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-timestamp"))]
#[test]
fn publish_loopback_propagates_timestamp_to_sample() {
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");

    let opts = PublishOptions::put()
        .with_locality(Locality::SessionLocal)
        .with_timestamp(TimestampHint::new(0xDEAD_BEEF, &[1, 2, 3]).unwrap());
    let fired = session.publish("home/temp", b"22.5", opts).unwrap();
    assert_eq!(fired, 1);

    let s = captured.lock().unwrap();
    let ts = s[0].timestamp.as_ref().unwrap();
    assert_eq!(ts.time, 0xDEAD_BEEF);
    assert_eq!(ts.zid, vec![1, 2, 3]);
}

/// `entity-timestamp-opt-in`, the sending side: a publisher declared to stamp takes one time value
/// and supplies this node's identity itself.
#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-timestamp"))]
#[test]
fn a_stamping_publisher_stamps_the_given_time_with_its_own_nodes_identity() {
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");
    let publisher = session.declare_publisher(
        "home/temp",
        PublishOptions::put()
            .with_locality(Locality::SessionLocal)
            .with_stamp_timestamp(true),
    );
    publisher.put_at(0xABCD, b"22.5").unwrap();
    let samples = captured.lock().unwrap();
    let stamp = samples[0].timestamp.as_ref().expect("the put is stamped");
    assert_eq!(stamp.time, 0xABCD);
    assert_eq!(
        stamp.zid,
        session.zid().as_slice(),
        "the identity is the session's, which the caller had no way to name"
    );
}

#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-timestamp"))]
#[test]
fn a_stamping_publisher_stamps_a_delete_too() {
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");
    let publisher = session.declare_publisher(
        "home/temp",
        PublishOptions::put()
            .with_locality(Locality::SessionLocal)
            .with_stamp_timestamp(true),
    );
    publisher.delete_at(7).unwrap();
    let samples = captured.lock().unwrap();
    assert_eq!(samples[0].kind, SampleKind::Del);
    assert_eq!(samples[0].timestamp.as_ref().map(|t| t.time), Some(7));
}

/// The pair: a publisher declared not to stamp refuses the timestamped put and sends nothing,
/// where a plain `put` on it still works.
#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-timestamp"))]
#[test]
fn a_publisher_declared_not_to_stamp_refuses_a_timestamped_put_and_sends_nothing() {
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");
    let publisher = session.declare_publisher(
        "home/temp",
        PublishOptions::put()
            .with_locality(Locality::SessionLocal)
            .with_stamp_timestamp(false),
    );
    assert_eq!(publisher.put_at(1, b"x"), Err(StampedPutError::NotStamping));
    assert_eq!(publisher.delete_at(1), Err(StampedPutError::NotStamping));
    assert!(captured.lock().unwrap().is_empty(), "nothing was sent");
    publisher.put(b"plain").expect("a plain put is untouched");
    let samples = captured.lock().unwrap();
    assert_eq!(samples.len(), 1);
    assert!(samples[0].timestamp.is_none());
}

#[cfg(feature = "pubsub-timestamp")]
#[test]
fn a_publisher_that_says_nothing_leaves_stamping_to_its_session() {
    assert_eq!(PublishOptions::put().stamp_timestamp(), None);
    assert_eq!(
        PublishOptions::put()
            .with_stamp_timestamp(false)
            .stamp_timestamp(),
        Some(false)
    );
}

/// A publisher that says nothing is given the `entity-timestamp-opt-in` value of the session it
/// is declared on, not the build's: each value the domain allows is selected in the params the
/// session opens with, and the publisher stamps a given time exactly when that value is off.
#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-timestamp"))]
#[test]
fn a_publisher_that_says_nothing_stamps_as_its_sessions_snapshot_says() {
    use wz_session_core::policy::EntityTimestampOptIn;
    for (value, stamps) in [
        (EntityTimestampOptIn::On, false),
        (EntityTimestampOptIn::Off, true),
    ] {
        let mut params = fixture_session_init_params();
        if params.policy.select_entity_timestamp_opt_in(value).is_err() {
            continue;
        }
        let (actions, _driver) = recording_actions_with_params(params);
        let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
        let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
        let publisher = session.declare_publisher(
            "home/temp",
            PublishOptions::put().with_locality(Locality::SessionLocal),
        );
        let stamped = publisher.put_at(1, b"x");
        assert_eq!(
            stamped.is_ok(),
            stamps,
            "{value:?}: {stamped:?} from a publisher that stated nothing"
        );
        if !stamps {
            assert_eq!(stamped, Err(StampedPutError::NotStamping));
        }
    }
}

/// What a subscriber declared with `options` sees of the timestamp of one stamped sample, and of
/// the sample's payload: the pair shows that hiding the timestamp hides nothing else.
#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-timestamp"))]
fn timestamp_seen_by(options: SubscribeOptions) -> (Option<u64>, Vec<u8>) {
    timestamp_seen_on(fixture_session_init_params(), options)
}

/// [`timestamp_seen_by`] on a session opened with `params`, whose snapshot the declaration's
/// default is read from.
#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-timestamp"))]
fn timestamp_seen_on(
    params: wz_session_core::session_init_params::SessionInitParams,
    options: SubscribeOptions,
) -> (Option<u64>, Vec<u8>) {
    let (actions, _driver) = recording_actions_with_params(params);
    let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
    let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
    let seen = Arc::new(std::sync::Mutex::new((None, Vec::new())));
    let writer = seen.clone();
    let _subscriber = session.declare_subscriber("home/temp", options, move |s| {
        *writer.lock().unwrap() = (s.timestamp_hint().map(|t| t.time), s.payload.to_vec());
    });
    let opts = PublishOptions::put()
        .with_locality(Locality::SessionLocal)
        .with_timestamp(TimestampHint::new(0xDEAD_BEEF, &[1, 2, 3]).unwrap());
    session.publish("home/temp", b"22.5", opts).unwrap();
    let seen = seen.lock().unwrap();
    seen.clone()
}

/// `entity-timestamp-opt-in`: a subscriber declared to expose the timestamp sees it, and its
/// pair below does not, with the payload the same either way.
#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-timestamp"))]
#[test]
fn a_subscriber_declared_to_expose_the_timestamp_sees_it() {
    let (time, payload) = timestamp_seen_by(SubscribeOptions::new().with_expose_timestamp(true));
    assert_eq!(time, Some(0xDEAD_BEEF));
    assert_eq!(payload, b"22.5");
}

#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-timestamp"))]
#[test]
fn a_subscriber_declared_not_to_expose_the_timestamp_sees_none_and_the_rest_unchanged() {
    let (time, payload) = timestamp_seen_by(SubscribeOptions::new().with_expose_timestamp(false));
    assert_eq!(time, None, "the callback sees a sample with no timestamp");
    assert_eq!(payload, b"22.5", "and the payload is the sample's own");
}

/// A declaration that says nothing gets the build's default: upstream's, to see it, unless the
/// build makes taking part opt-in.
#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-timestamp"))]
#[test]
fn a_subscriber_that_says_nothing_gets_the_builds_default() {
    let (time, _payload) = timestamp_seen_by(SubscribeOptions::new());
    let build_exposes = wz_session_core::timestamp_visibility::exposed_by(
        &wz_session_core::policy::SessionPolicy::defaults(),
    );
    assert_eq!(time.is_some(), build_exposes);
    assert_eq!(SubscribeOptions::new().expose_timestamp(), None);
}

/// A unicast session holds the snapshot its creator put in its params, which is what its
/// declarations (the subscriber's defaults, the queryable's reply clock) read: each value of
/// `reply-auto-timestamp` the domain allows is selected and read back.
#[test]
fn a_unicast_session_holds_the_snapshot_of_its_params() {
    use wz_session_core::policy::ReplyAutoTimestamp;
    for value in [ReplyAutoTimestamp::On, ReplyAutoTimestamp::Off] {
        let mut params = fixture_session_init_params();
        if params.policy.select_reply_auto_timestamp(value).is_err() {
            continue;
        }
        let expected = params.policy;
        let (actions, _driver) = recording_actions_with_params(params);
        let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
        let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
        assert_eq!(*session.policy(), expected, "{value:?}");
    }
}

/// A multicast session holds the snapshot its creator makes it with, which is what its
/// declarations read: each value of `subscriber-overload` the domain allows is selected and
/// read back.
#[cfg(all(feature = "transport-multicast", feature = "codec-push"))]
#[test]
fn a_multicast_session_holds_the_snapshot_it_is_given() {
    use wz_session_core::policy::SubscriberOverload;
    for value in [
        SubscriberOverload::Block,
        SubscriberOverload::Reject,
        SubscriberOverload::KeepLatest,
    ] {
        let mut policy = wz_runtime_tokio_test_support::fixture_policy();
        if policy.select_subscriber_overload(value).is_err() {
            continue;
        }
        let (session, _tap) = tapped_qos_group_session_under(policy);
        assert_eq!(session.policy().subscriber_overload(), value);
        assert_eq!(SubscribeOptions::new().overload_by(session.policy()), value);
    }
}

/// A declaration that says nothing is given the `entity-timestamp-opt-in` value of the
/// session's snapshot, not the build's: each value the domain allows is selected in the params
/// the session opens with, and the callback sees the timestamp exactly when that value is off.
#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-timestamp"))]
#[test]
fn a_subscriber_that_says_nothing_gets_the_sessions_snapshot() {
    use wz_session_core::policy::EntityTimestampOptIn;
    for (value, exposed) in [
        (EntityTimestampOptIn::On, false),
        (EntityTimestampOptIn::Off, true),
    ] {
        let mut params = fixture_session_init_params();
        if params.policy.select_entity_timestamp_opt_in(value).is_err() {
            continue;
        }
        let (time, _payload) = timestamp_seen_on(params, SubscribeOptions::new());
        assert_eq!(time.is_some(), exposed, "{value:?}");
    }
}

#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-encoding"))]
#[test]
fn publish_loopback_propagates_encoding_to_put_sample() {
    use crate::sample::EncodingHint;
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");

    let opts = PublishOptions::put()
        .with_locality(Locality::SessionLocal)
        .with_encoding(EncodingHint {
            packed_id: 5,
            schema: Some("text/plain".into()),
        });
    session.publish("home/temp", b"22.5", opts).unwrap();

    let s = captured.lock().unwrap();
    let enc = s[0].encoding.as_ref().unwrap();
    assert_eq!(enc.packed_id, 5);
    assert_eq!(enc.schema.as_deref(), Some(&b"text/plain"[..]));
}

#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-encoding"))]
#[test]
fn publish_loopback_omits_encoding_for_del_kind_even_when_opts_supplied() {
    use crate::sample::EncodingHint;
    // Mirror zenoh-pico's wire constraint: _z_msg_del_t has no
    // encoding field. The wire-arrival dispatch projects Del with
    // encoding=None unconditionally; the loopback path must
    // match so caller code that mistakenly attaches encoding to
    // a Del publish sees the same projection on either origin.
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");

    let opts = PublishOptions::del()
        .with_locality(Locality::SessionLocal)
        .with_encoding(EncodingHint {
            packed_id: 5,
            schema: None,
        });
    session.publish("home/temp", b"", opts).unwrap();

    let s = captured.lock().unwrap();
    assert_eq!(s[0].kind, SampleKind::Del);
    assert!(
        s[0].encoding.is_none(),
        "Del kind must drop encoding on loopback to mirror wire-arrival projection"
    );
}

#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-source-info"))]
#[test]
fn publish_loopback_propagates_source_info_to_sample() {
    use crate::sample::SourceInfo;
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");

    let si = SourceInfo::new(&[0xDE, 0xAD, 0xBE, 0xEF], 7, 42);
    let opts = PublishOptions::put()
        .with_locality(Locality::SessionLocal)
        .with_source_info(si.clone());
    session.publish("home/temp", b"22.5", opts).unwrap();

    let s = captured.lock().unwrap();
    let got = s[0].source_info.as_ref().unwrap();
    assert_eq!(got.zid_len, 4);
    assert_eq!(got.zid_prefix(), &[0xDE, 0xAD, 0xBE, 0xEF][..]);
    assert_eq!(got.eid, 7);
    assert_eq!(got.sn, 42);
}

#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-attachment"))]
#[test]
fn publish_loopback_propagates_attachment_to_sample() {
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");

    let opts = PublishOptions::put()
        .with_locality(Locality::SessionLocal)
        .with_attachment(b"attach-payload");
    session.publish("home/temp", b"22.5", opts).unwrap();

    let s = captured.lock().unwrap();
    assert_eq!(s[0].attachment.as_deref(), Some(&b"attach-payload"[..]));
}

#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-qos"))]
#[test]
fn publish_loopback_propagates_qos_to_sample() {
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");

    let opts = PublishOptions::put()
        .with_locality(Locality::SessionLocal)
        .with_qos(QosLevel::from_raw(0b0001_1010));
    session.publish("home/temp", b"22.5", opts).unwrap();

    let s = captured.lock().unwrap();
    assert_eq!(s[0].qos.unwrap().raw, 0b0001_1010);
    assert!(
        s[0].qos.unwrap().is_express(),
        "raw bit 4 set must surface through is_express()"
    );
}

// ── R311y-item3 typed PublishOptions::with_priority (two-input unification) ──

/// R311y-item3 — `with_priority` sets the priority sub-field of the SINGLE
/// `qos` source: `priority_band()` reads it back as the transport conduit band
/// AND the same byte is what the app observes via `Sample.priority`, so the two
/// former inputs cannot diverge. Also pins the bit-preservation contract (only
/// the low-3-bit priority field is rewritten; congestion + express survive).
#[cfg(feature = "pubsub-qos")]
#[test]
fn publish_options_with_priority_is_single_source_band() {
    use wz_session_core::qos::{CongestionControl, Priority};

    // No QoS attached -> DEFAULT conduit band (byte-identical to a pre-QoS send).
    assert_eq!(PublishOptions::put().priority_band(), Priority::DEFAULT);

    // with_priority drives BOTH the derived conduit band AND the observable byte.
    let hi = PublishOptions::put().with_priority(Priority::InteractiveHigh);
    assert_eq!(hi.priority_band(), Priority::InteractiveHigh);
    assert_eq!(hi.qos.unwrap().priority(), Priority::InteractiveHigh);

    // with_priority PRESERVES congestion (bit 3) + express (bit 4) from a prior
    // with_qos; it rewrites only the low-3-bit priority sub-field.
    let merged = PublishOptions::put()
        .with_qos(QosLevel::from_parts(
            Priority::Data,
            CongestionControl::Block,
            true,
        ))
        .with_priority(Priority::RealTime);
    let q = merged.qos.unwrap();
    assert_eq!(q.priority(), Priority::RealTime, "priority overwritten");
    assert!(q.is_express(), "express bit (4) preserved");
    assert_eq!(
        q.raw & (1 << 3),
        1 << 3,
        "congestion nodrop bit (3) preserved"
    );
    assert_eq!(merged.priority_band(), Priority::RealTime);
}

/// R311y255 — the typed congestion / express knobs are the siblings
/// `with_priority` had been missing. Before y255 both bits rode the wire and were
/// foreign-proven (R311y242, a real zenoh-pico subscriber decodes them), but had
/// NO typed entry point: setting `Block` meant hand-assembling the whole byte via
/// `with_qos(QosLevel::from_parts(..))`, which forces the caller to restate the
/// priority and express they did not want to touch. This pins the fix: each knob
/// merges ONLY its own sub-field, the three compose in any order, and the
/// untouched sub-fields fall back to the wire-DEFAULT byte (0x05 = Data / Drop /
/// no-express) rather than a zeroed `Control` byte.
#[cfg(feature = "pubsub-qos")]
#[test]
fn publish_options_typed_qos_knobs_merge_independently() {
    use wz_session_core::qos::{CongestionControl, Priority};

    // A lone congestion knob: nodrop set, and the sub-fields the caller did NOT
    // touch come from the wire DEFAULT (Data priority, no express) — NOT from a
    // zeroed byte, which would silently demote the publish to Control priority.
    let blocked = PublishOptions::put().with_congestion_control(CongestionControl::Block);
    let q = blocked.qos.unwrap();
    assert_eq!(q.congestion(), CongestionControl::Block);
    assert_eq!(
        q.priority(),
        Priority::DEFAULT,
        "untouched priority = DEFAULT"
    );
    assert!(!q.is_express(), "untouched express = DEFAULT (clear)");
    assert_eq!(q.raw, QosLevel::DEFAULT.raw | (1 << 3));

    // A lone express knob, same contract.
    let express = PublishOptions::put().with_express(true);
    let q = express.qos.unwrap();
    assert!(q.is_express());
    assert_eq!(q.priority(), Priority::DEFAULT);
    assert_eq!(q.congestion(), CongestionControl::Drop);

    // All three chained: each lands in its own sub-field, none clobbers another,
    // and the result equals the one-shot from_parts packing.
    let all = PublishOptions::put()
        .with_priority(Priority::RealTime)
        .with_congestion_control(CongestionControl::Block)
        .with_express(true);
    let q = all.qos.unwrap();
    assert_eq!(
        q,
        QosLevel::from_parts(Priority::RealTime, CongestionControl::Block, true),
        "chained typed knobs == the one-shot packed byte"
    );
    // The conduit band still derives from the same single source.
    assert_eq!(all.priority_band(), Priority::RealTime);

    // Order independence: the knobs commute.
    let reordered = PublishOptions::put()
        .with_express(true)
        .with_congestion_control(CongestionControl::Block)
        .with_priority(Priority::RealTime);
    assert_eq!(reordered.qos.unwrap(), q);
}

/// R311y-item3 — the OBSERVABLE half of the unification: the same `qos` byte the
/// conduit band derives from (via `priority_band`) also surfaces on the loopback
/// `Sample.priority`. This `SessionLocal` publish exercises ONLY the loopback leg
/// (the conduit leg is proven by
/// `publish_with_priority_routes_multicast_conduit_band`); together they show one
/// `with_priority` feeds both legs from a single source.
#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-qos"))]
#[test]
fn publish_with_priority_propagates_band_to_loopback_sample() {
    use wz_session_core::qos::Priority;
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");

    let opts = PublishOptions::put()
        .with_locality(Locality::SessionLocal)
        .with_priority(Priority::InteractiveHigh);
    session.publish("home/temp", b"22.5", opts).unwrap();

    let s = captured.lock().unwrap();
    assert_eq!(
        s[0].qos.unwrap().priority(),
        Priority::InteractiveHigh,
        "with_priority surfaces as Sample.priority on the loopback leg",
    );
}

/// R311y-item3 — under `pubsub-qos` (R311y314: said `pubsub-priority`, the
/// pre-y307 name; the cfg below has always been the merged gate), `publish_qos`
/// FOLDS its explicit band
/// into the single `opts.qos` source (was band-agnostic on the loopback leg
/// pre-item3, the y232 stopgap), so the loopback Sample now OBSERVES the band.
/// This `SessionLocal` publish proves the observable half of the fold; the
/// conduit half follows because the fold delegates to `publish` (conduit proven
/// by `publish_with_priority_routes_multicast_conduit_band`). Closes the
/// two-source smell — `with_qos(low)` + `publish_qos(high)` can no longer desync.
#[cfg(all(feature = "pubsub-allow-loop", feature = "pubsub-qos"))]
#[test]
fn publish_qos_folds_band_into_observable_sample() {
    use wz_session_core::qos::Priority;
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");

    let opts = PublishOptions::put().with_locality(Locality::SessionLocal);
    session
        .publish_qos("home/temp", b"22.5", opts, Priority::InteractiveHigh)
        .unwrap();

    let s = captured.lock().unwrap();
    assert_eq!(
        s[0].qos.unwrap().priority(),
        Priority::InteractiveHigh,
        "publish_qos folds the explicit band into the observable Sample.priority",
    );
}

#[cfg(all(
    feature = "pubsub-allow-loop",
    feature = "pubsub-attachment",
    feature = "pubsub-timestamp",
    feature = "pubsub-encoding",
    feature = "pubsub-source-info",
    feature = "pubsub-qos"
))]
#[test]
fn publish_loopback_propagates_all_metadata_in_one_chain() {
    use crate::sample::{EncodingHint, SourceInfo};
    // Composition: every R232 metadata field set together must
    // surface together on the projected Sample, in the same
    // shape the wire-arrival dispatcher produces. Mirrors what a
    // production caller does on a metadata-rich publish.
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");

    let opts = PublishOptions::put()
        .with_locality(Locality::SessionLocal)
        .with_reliability(Reliability::BestEffort)
        .with_timestamp(TimestampHint::new(0x0102_0304, &[0x11]).unwrap())
        .with_encoding(EncodingHint {
            packed_id: 9,
            schema: None,
        })
        .with_source_info(SourceInfo::new(&[0xAA, 0xBB], 1, 2))
        .with_attachment(&[0xCC, 0xDD])
        .with_qos(QosLevel::from_raw(0x10));
    session.publish("home/temp", b"payload", opts).unwrap();

    let s = captured.lock().unwrap();
    let got = &s[0];
    assert_eq!(got.keyexpr, "home/temp");
    assert_eq!(got.kind, SampleKind::Put);
    assert_eq!(got.payload, b"payload");
    assert_eq!(got.reliability, Reliability::BestEffort);
    assert_eq!(got.timestamp.as_ref().unwrap().time, 0x0102_0304);
    assert_eq!(got.encoding.as_ref().unwrap().packed_id, 9);
    assert_eq!(got.source_info.as_ref().unwrap().eid, 1);
    assert_eq!(got.attachment.as_deref(), Some(&[0xCC, 0xDD][..]));
    assert_eq!(got.qos.unwrap().raw, 0x10);
}

// ── R311y818 — the PUBLISH-side auto-stamp (zenoh `Session::resolve_put`) ──
//
// zenoh resolves the effective timestamp ONCE, at the head of `resolve_put`,
// before either branch runs:
//
//     let timestamp = timestamp.or_else(|| self.runtime.new_timestamp());
//     // zenoh/src/api/session.rs:2129
//
// and `Runtime::new_timestamp` (`net/runtime/mod.rs:296-297`) is
// `self.state.hlc.as_ref().map(|hlc| hlc.new_timestamp())` — so the whole
// behaviour is ROLE-GATED through the node's `Option<Arc<HLC>>`. The one
// resolved value then feeds BOTH the wire `PushBody::Put`/`Del` and the
// session-local `DataInfo.timestamp` (`:2152`, `:2193`).

/// A STAMPING node: the deterministic fixture params with `whatami = Router`,
/// the one role zenoh's shipped `timestamping.enabled` map turns on
/// (`DEFAULT_CONFIG.json5:206`, mirrored by
/// [`TimestampingEnabled::default`](crate::node_clock::TimestampingEnabled::default)).
///
/// `build_session`'s fixture is a `Peer`, which is the NON-stamping half — it
/// is used verbatim as this group's paired negative, so the role gate is
/// witnessed rather than assumed. The zid is distinctive so a wire-byte
/// assertion can tell the stamp's identity apart from the payload.
#[cfg(all(
    feature = "time-hlc",
    feature = "pubsub-timestamp",
    feature = "pubsub-allow-loop"
))]
fn build_router_session() -> (TokioSession, Arc<RecordingLinkDriver>) {
    let mut params = fixture_session_init_params();
    params.whatami = wz_codecs::whatami::WhatAmI::Router;
    params.zid = [0xD1, 0xD2, 0xD3, 0xD4].into();
    let (actions, driver) = recording_actions_with_params(params);
    let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
    let clock = Arc::new(TokioTime::new());
    (TokioSession::new(actions, observer, clock), driver)
}

#[cfg(all(
    feature = "time-hlc",
    feature = "pubsub-timestamp",
    feature = "pubsub-allow-loop"
))]
#[test]
fn auto_stamp_fills_an_absent_timestamp_from_the_node_clock() {
    // The headline: a publish that names no timestamp leaves a STAMPING node
    // carrying one, minted off that node's own clock.
    let (session, _driver) = build_router_session();
    let captured = record_loopback_samples(&session, "home/temp");

    session
        .publish(
            "home/temp",
            b"22.5",
            PublishOptions::put().with_locality(Locality::SessionLocal),
        )
        .unwrap();

    let s = captured.lock().unwrap();
    let ts = s[0].timestamp.as_ref().expect(
        "a stamping node fills the absent timestamp itself — zenoh \
         `timestamp.or_else(|| self.runtime.new_timestamp())`, api/session.rs:2129",
    );
    assert_eq!(
        ts.zid,
        vec![0xD1, 0xD2, 0xD3, 0xD4],
        "the minted stamp carries THIS node's zid (the HLC's uhlc::ID IS the node zid)",
    );
}

#[cfg(all(
    feature = "time-hlc",
    feature = "pubsub-timestamp",
    feature = "pubsub-allow-loop"
))]
#[test]
fn auto_stamp_keeps_the_callers_timestamp() {
    // `or_else`, not `Some(..)`: a caller-supplied timestamp is authoritative.
    // Without this the advanced publisher's own stamp — which it sets on every
    // put so a recovery reply re-stamps the identical identity — would be
    // overwritten on the way out.
    let (session, _driver) = build_router_session();
    let captured = record_loopback_samples(&session, "home/temp");

    session
        .publish(
            "home/temp",
            b"22.5",
            PublishOptions::put()
                .with_locality(Locality::SessionLocal)
                .with_timestamp(TimestampHint::new(0x0102_0304, &[0x11]).unwrap()),
        )
        .unwrap();

    let s = captured.lock().unwrap();
    let ts = s[0].timestamp.as_ref().unwrap();
    assert_eq!(ts.time, 0x0102_0304, "the caller's time word survives");
    assert_eq!(ts.zid, vec![0x11], "and so does the caller's identity");
}

#[cfg(all(
    feature = "time-hlc",
    feature = "pubsub-timestamp",
    feature = "pubsub-allow-loop"
))]
#[test]
fn auto_stamp_is_absent_on_a_non_stamping_role() {
    // The ROLE GATE, and the reason this is a paired negative rather than a
    // remark: zenoh's shipped map is `{ router: true, peer: false, client:
    // false }`, so a peer that auto-stamped would diverge from upstream in the
    // direction an over-eager implementation produces. `build_session`'s
    // fixture is a `Peer`.
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");

    session
        .publish(
            "home/temp",
            b"22.5",
            PublishOptions::put().with_locality(Locality::SessionLocal),
        )
        .unwrap();

    let s = captured.lock().unwrap();
    assert!(
        s[0].timestamp.is_none(),
        "a peer-role node holds no clock, so an un-timestamped publish stays bare \
         (zenoh `Runtime::new_timestamp` returns None without an HLC)",
    );
}

#[cfg(all(
    feature = "time-hlc",
    feature = "pubsub-timestamp",
    feature = "pubsub-allow-loop"
))]
#[test]
fn auto_stamp_successive_publishes_strictly_increase() {
    // What makes this the HLC rather than a wall-clock read: two publishes
    // inside one physical instant still order, via the logical counter in the
    // low `uhlc::CSIZE` bits.
    let (session, _driver) = build_router_session();
    let captured = record_loopback_samples(&session, "home/temp");

    let opts = || PublishOptions::put().with_locality(Locality::SessionLocal);
    session.publish("home/temp", b"a", opts()).unwrap();
    session.publish("home/temp", b"b", opts()).unwrap();

    let s = captured.lock().unwrap();
    let first = s[0].timestamp.as_ref().unwrap().time;
    let second = s[1].timestamp.as_ref().unwrap().time;
    assert!(
        second > first,
        "two publishes in one instant must still order: {second} !> {first}",
    );
}

#[cfg(all(
    feature = "time-hlc",
    feature = "pubsub-timestamp",
    feature = "pubsub-allow-loop",
    feature = "codec-push"
))]
#[test]
fn auto_stamp_reaches_both_legs_as_one_value() {
    // ONE resolved value, both legs — zenoh binds `timestamp` once and hands
    // the same binding to `PushBody::Put` and to `DataInfo`. Stamping each leg
    // separately would mint two different times for one publish, which no
    // observer could reconcile.
    let (session, driver) = build_router_session();
    let captured = record_loopback_samples(&session, "home/temp");

    // `Locality::Any` — both legs fire off this single call.
    session
        .publish("home/temp", b"22.5", PublishOptions::put())
        .unwrap();

    let s = captured.lock().unwrap();
    let ts = s[0].timestamp.clone().expect("loopback leg is stamped");

    // Rebuild the Push the wire leg must have emitted, using the stamp the
    // LOOPBACK leg reported. If the two legs minted separately, these bytes
    // are not in the frame.
    let meta = wz_session_core::metadata::PushMetadata {
        timestamp: Some(&ts),
        ..Default::default()
    };
    let expected =
        wz_session_core::push_build::build_push_literal_with_meta("home/temp", b"22.5", &meta)
            .expect("fixture keyexpr and payload fit the bounded codec");
    let expected_bytes = expected
        .try_as_borrowed()
        .expect("owned Push re-borrows")
        .encode_to_vec();

    let frame = driver.frame_bytes(0);
    assert!(
        frame
            .windows(expected_bytes.len())
            .any(|w| w == expected_bytes),
        "the emitted frame must carry the SAME stamp the loopback leg reported",
    );
}

#[cfg(all(
    feature = "time-hlc",
    feature = "pubsub-timestamp",
    feature = "pubsub-allow-loop",
    feature = "pubsub-delete"
))]
#[test]
fn auto_stamp_covers_the_delete_arm() {
    // zenoh binds the timestamp BEFORE the `match kind`, so both `PushBody::Put`
    // and `PushBody::Del` receive it (`api/session.rs:2133` / `:2151`). A Del
    // carries no payload, so its timestamp is the only ordering information a
    // storage has to resolve it against a concurrent Put.
    let (session, _driver) = build_router_session();
    let captured = record_loopback_samples(&session, "home/temp");

    session
        .publish(
            "home/temp",
            &[],
            PublishOptions::del().with_locality(Locality::SessionLocal),
        )
        .unwrap();

    let s = captured.lock().unwrap();
    assert_eq!(s[0].kind, SampleKind::Del);
    assert!(
        s[0].timestamp.is_some(),
        "the Del arm is stamped by the same resolved value the Put arm gets",
    );
}

#[cfg(all(
    feature = "time-hlc",
    feature = "pubsub-timestamp",
    feature = "pubsub-allow-loop",
    feature = "codec-declare",
    feature = "codec-push",
    feature = "declare-keyexpr"
))]
#[test]
fn auto_stamp_covers_the_aliased_publish_body() {
    // wz splits zenoh's single `resolve_put` into a LITERAL body and an
    // ALIASED one (zenoh resolves the wire_expr inside the one function, so it
    // has no such split). A seam installed on only the literal body would leave
    // every `Publisher` declared through the keyexpr table publishing bare —
    // which is the shape a `PublisherAliased` handle takes.
    let (session, _driver) = build_router_session();
    let captured = record_loopback_samples(&session, "home/temp");

    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    session
        .publish_aliased_auto(7, None, b"22.5", PublishOptions::put())
        .expect("declared mapping resolves cleanly");

    let s = captured.lock().unwrap();
    let ts = s[0]
        .timestamp
        .as_ref()
        .expect("the aliased publish body resolves the timestamp too");
    assert_eq!(ts.zid, vec![0xD1, 0xD2, 0xD3, 0xD4]);
}

/// Every way a put and a get of a declared key leave the session names it whole on a link whose
/// peer was not told the declaration yet, from the loss of the last link until the replay ended,
/// and by the declaration on one that was. The key's two parts lie apart in a frame that names it
/// by the declaration, so its whole text is in none. Turned red by a way that names the key by what
/// the session declared and not by what the link's peer was told (`Session::named_on_link`).
#[cfg(all(
    feature = "session-reconnect",
    feature = "declare-keyexpr",
    feature = "codec-push",
    feature = "query-get"
))]
#[test]
fn a_put_and_a_get_go_whole_on_a_link_not_told_their_declaration() {
    let (session, driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("declared");
    let whole: &[u8] = b"home/temp/x";
    let put = || PublishOptions::put().with_locality(Locality::Remote);
    type Way<'s> = (&'static str, Box<dyn Fn() + 's>);
    let ways: [Way<'_>; 4] = [
        (
            "put",
            Box::new(|| {
                session
                    .publish_aliased_auto(7, Some("/x"), b"v", put())
                    .expect("sent");
            }),
        ),
        (
            "put that waits for no room",
            Box::new(|| {
                let sent = session
                    .publish_aliased_auto_probe(7, Some("/x"), b"v", put())
                    .expect("sent");
                assert!(matches!(sent, WireProbe::Queued), "CONTROL: {sent:?}");
            }),
        ),
        (
            "put under reserved room",
            Box::new(|| {
                let room = session
                    .reserve_wire_chain_aliased_auto(7, Some("/x"), b"v", &put())
                    .expect("asked");
                let WireRoom::Granted(room) = room else {
                    panic!("CONTROL: the link has room");
                };
                session
                    .publish_aliased_auto_reserved(7, Some("/x"), b"v", put(), room)
                    .expect("sent");
            }),
        ),
        (
            "get",
            Box::new(|| {
                session
                    .query_aliased_auto(
                        7,
                        Some("/x"),
                        QueryOptions::get().with_allowed_destination(Locality::Remote),
                        |_| {},
                        |_| {},
                    )
                    .expect("asked");
            }),
        ),
    ];
    let names = |goes_whole: bool, when: &str| {
        for (way, send) in &ways {
            let before = driver.frame_count();
            send();
            assert_eq!(driver.frame_count(), before + 1, "{way}, {when}: one frame");
            let frame = driver.frame_bytes(before);
            assert_eq!(
                frame.windows(whole.len()).any(|at| at == whole),
                goes_whole,
                "{way}, {when}: named whole"
            );
        }
    };
    names(false, "on the link told the declaration");
    session
        .actions()
        .reset_for_reopen(session.actions().kernel_peer());
    mark_session_established(&session);
    names(true, "before the replay");
    assert_eq!(session.actions().replay_declarations().expect("replay"), 1);
    names(false, "after it");
}

// ── R234 publish_aliased_auto (outbound mapping table) ──

#[cfg(all(
    feature = "codec-declare",
    feature = "codec-push",
    feature = "declare-keyexpr",
    feature = "pubsub-allow-loop"
))]
#[test]
fn publish_aliased_auto_resolves_loopback_from_outbound_table() {
    let (session, driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");

    // Declare 7 → "home/temp", then publish_aliased_auto without
    // restating the literal — the table lookup feeds loopback.
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let fired = session
        .publish_aliased_auto(7, None, b"22.5", PublishOptions::put())
        .expect("declared mapping resolves cleanly");
    assert_eq!(fired, 1, "loopback fires on resolved literal");

    let s = captured.lock().unwrap();
    assert_eq!(s[0].keyexpr, "home/temp");
    // Wire branch fired too: declare frame + push frame = 2.
    assert_eq!(
        driver.frame_count(),
        2,
        "declare frame then aliased push frame on the wire"
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "codec-push",
    feature = "declare-keyexpr",
    feature = "pubsub-allow-loop"
))]
#[test]
fn publish_aliased_auto_composes_inline_suffix_with_table_base() {
    // Composition rule: declared prefix + inline_suffix forms the
    // loopback literal. Mirrors the manual publish_aliased path
    // where the caller would have asserted the composition by
    // hand.
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/**");

    session
        .actions()
        .send_declare_keyexpr(7, "home")
        .expect("hardcoded canonical literal keyexpr");
    let fired = session
        .publish_aliased_auto(7, Some("/temp/kitchen"), b"22.5", PublishOptions::put())
        .expect("declared mapping resolves");
    assert_eq!(fired, 1);

    let s = captured.lock().unwrap();
    assert_eq!(s[0].keyexpr, "home/temp/kitchen");
}

#[test]
fn publish_aliased_auto_returns_unknown_mapping_when_never_declared() {
    // Mapping id 42 was never declared on this session. The
    // typed error path fires; neither wire nor loopback emit.
    let (session, driver) = build_session();
    let captured = record_loopback_samples(&session, "home/**");

    let err = session
        .publish_aliased_auto(42, None, b"x", PublishOptions::put())
        .expect_err("undeclared mapping must error out");
    assert_eq!(err, PublishAliasError::UnknownMapping(42));

    assert!(
        captured.lock().unwrap().is_empty(),
        "loopback must not fire on the error path"
    );
    assert_eq!(
        driver.frame_count(),
        0,
        "wire must not emit on the error path"
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "codec-push",
    feature = "declare-keyexpr",
    feature = "declare-undeclare",
    feature = "pubsub-allow-loop"
))]
#[test]
fn publish_aliased_auto_returns_unknown_mapping_after_undeclare() {
    // The error path fires whether the id was never declared OR
    // was declared and then retracted. Both share the same
    // "table lookup returned None" failure mode.
    let (session, _driver) = build_session();

    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    // First publish OK.
    session
        .publish_aliased_auto(7, None, b"a", PublishOptions::put())
        .expect("first publish succeeds after declare");

    // Retract the mapping.
    let _ = session.actions().send_undeclare_kexpr(7);

    // Second publish fails typed.
    let err = session
        .publish_aliased_auto(7, None, b"b", PublishOptions::put())
        .expect_err("retracted mapping must error out");
    assert_eq!(err, PublishAliasError::UnknownMapping(7));
}

/// A publish refused because the build has no Push codec keeps that reason through the aliased
/// surface's projection. Turned red by a projection that folds it into another refusal.
#[test]
fn a_publish_refused_for_want_of_the_push_codec_projects_as_itself() {
    let projected = PublishAliasError::from(PublishError::FeatureDisabled);
    assert_eq!(projected, PublishAliasError::FeatureDisabled);
    assert!(projected.to_string().contains("codec-push"), "{projected}");
}

/// A blocking publish that expired on a kept session keeps that reason through the aliased
/// surface's projection, apart from a link that is down. Turned red by a projection that folds it
/// into `TransportUnavailable`.
#[test]
fn a_publish_expired_on_a_kept_session_projects_as_itself() {
    let projected = PublishAliasError::from(PublishError::Expired);
    assert_eq!(projected, PublishAliasError::Expired);
    assert_ne!(projected, PublishAliasError::TransportUnavailable);
    assert!(projected.to_string().contains("deadline"), "{projected}");
}

#[test]
fn publish_aliased_auto_error_display_names_the_violating_id() {
    // Display impl must surface the id so a logged error line is
    // diagnosable without reflection.
    let err = PublishAliasError::UnknownMapping(123);
    let s = err.to_string();
    assert!(
        s.contains("123"),
        "error message must contain the mapping id"
    );
    assert!(
        s.contains("send_declare_keyexpr"),
        "error message hints at the remediation API"
    );
}

#[cfg(all(
    feature = "pubsub-allow-loop",
    feature = "pubsub-attachment",
    feature = "pubsub-timestamp"
))]
#[test]
fn publish_aliased_loopback_propagates_metadata_to_sample() {
    // Parity check: publish_aliased's loopback branch shares the
    // same build_loopback_sample helper as publish, so metadata
    // must flow identically. This pins the shared-helper contract
    // — a future refactor that splits the helper or re-implements
    // either path independently surfaces here.
    let (session, _driver) = build_session();
    let captured = record_loopback_samples(&session, "home/temp");

    let opts = PublishOptions::put()
        .with_locality(Locality::SessionLocal)
        .with_timestamp(TimestampHint::new(0xAABB_CCDD, &[0x42]).unwrap())
        .with_attachment(b"aliased-meta");
    let fired = session
        .publish_aliased(7, None, "home/temp", b"x", opts)
        .unwrap();
    assert_eq!(fired, 1);

    let s = captured.lock().unwrap();
    assert_eq!(s[0].timestamp.as_ref().unwrap().time, 0xAABB_CCDD);
    assert_eq!(s[0].attachment.as_deref(), Some(&b"aliased-meta"[..]));
}

// ── R239 QueryOptions + Session::query ──

#[test]
fn query_options_default_is_any_locality_unset_metadata() {
    let opts = QueryOptions::default();
    assert_eq!(opts.allowed_destination, Locality::Any);
    assert!(opts.target.is_none());
    assert!(opts.consolidation.is_none());
    assert!(opts.payload.is_none());
    assert!(opts.encoding.is_none());
    assert!(opts.attachment.is_none());
    assert_eq!(opts.timeout_ms, 0);
}

#[test]
fn query_options_get_constructor_matches_default() {
    let get = QueryOptions::get();
    let dflt = QueryOptions::default();
    assert_eq!(get.allowed_destination, dflt.allowed_destination);
    assert_eq!(get.target, dflt.target);
    assert_eq!(get.consolidation, dflt.consolidation);
}

#[cfg(all(
    feature = "query-attachment",
    feature = "query-consolidation",
    feature = "query-get",
    feature = "query-target",
    feature = "query-timeout"
))]
#[test]
fn query_options_with_setters_chain() {
    let opts = QueryOptions::get()
        .with_allowed_destination(Locality::SessionLocal)
        .with_target(QueryTarget::All)
        .with_consolidation(ConsolidationMode::Latest)
        .with_payload(b"q-payload".to_vec())
        .with_attachment(b"q-attach".to_vec())
        .with_timeout_ms(5_000);
    assert_eq!(opts.allowed_destination, Locality::SessionLocal);
    assert_eq!(opts.target, Some(QueryTarget::All));
    assert_eq!(opts.consolidation, Some(ConsolidationMode::Latest));
    assert_eq!(opts.payload.as_deref(), Some(&b"q-payload"[..]));
    assert_eq!(opts.attachment.as_deref(), Some(&b"q-attach"[..]));
    assert_eq!(opts.timeout_ms, 5_000);
}

#[cfg(feature = "query-get")]
#[test]
fn query_options_expected_finals_matches_locality() {
    // A unicast session reaches one peer.
    assert_eq!(
        QueryOptions::default()
            .with_allowed_destination(Locality::Any)
            .expected_finals(1),
        2,
        "Locality::Any expects loopback final + peer final"
    );
    assert_eq!(
        QueryOptions::default()
            .with_allowed_destination(Locality::Remote)
            .expected_finals(1),
        1,
        "Locality::Remote expects peer final only"
    );
    assert_eq!(
        QueryOptions::default()
            .with_allowed_destination(Locality::SessionLocal)
            .expected_finals(1),
        1,
        "Locality::SessionLocal expects loopback final only"
    );
    // A group reaches each of its members, and none when it has none.
    assert_eq!(
        QueryOptions::default()
            .with_allowed_destination(Locality::Any)
            .expected_finals(3),
        4,
        "a group of three members owes three peer finals and the loopback's"
    );
    assert_eq!(
        QueryOptions::default()
            .with_allowed_destination(Locality::Remote)
            .expected_finals(0),
        0,
        "a remote-only query to an empty group owes nothing"
    );
}

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn query_locality_session_local_fires_loopback_only_and_completes_inline() {
    let (session, driver) = build_session();
    let reply_count = Arc::new(AtomicUsize::new(0));
    let final_count = Arc::new(AtomicUsize::new(0));

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", |_query, responder| {
                let _ = responder.send(AnswerParts::put(b"22.5"));
            })
            .expect("no quota is stated on this table")
    });

    let r = reply_count.clone();
    let f = final_count.clone();
    let _handle = session.query(
        "home/temp",
        QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
        move |reply| {
            r.fetch_add(1, Ordering::SeqCst);
            assert_eq!(reply.keyexpr, "home/temp");
            assert_eq!(reply.kind, ReplyKind::Put);
            assert_eq!(reply.payload, b"22.5");
        },
        move |_rid| {
            f.fetch_add(1, Ordering::SeqCst);
        },
    );

    assert_eq!(
        reply_count.load(Ordering::SeqCst),
        1,
        "loopback reply fires inline"
    );
    assert_eq!(
        final_count.load(Ordering::SeqCst),
        1,
        "SessionLocal final completes inline"
    );
    assert_eq!(
        driver.frame_count(),
        0,
        "SessionLocal must NOT touch the wire"
    );
    assert!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .replies
            .is_empty(),
        "expected_finals=1 closes the pending entry on the loopback final"
    );
}

/// R311fq — a SessionLocal get with NO matching local queryable
/// still finalises inline with zero replies. This guards the
/// invariant the `query-get` / `query-queryable` decoupling relies
/// on: the synthetic loopback Final (`deliver_local_final`) lives
/// OUTSIDE the `#[cfg(feature = "query-queryable")]` queryable-fan
/// block, so a wire-only getter (query-queryable compiled out)
/// finalises a SessionLocal get rather than hanging on a Final that
/// never fires. Registering no queryable here reproduces the
/// zero-reply shape a query-queryable-OFF build always exhibits;
/// the OFF-build behavioural twin is the isolated `wz-e2e-zget`
/// binary (Layer E2, 0 query-queryable nodes) — a query-queryable-
/// OFF UNIT run is blocked until the test-support dev-dep stops
/// force-enabling default features (the C1j isolation carry).
#[cfg(feature = "query-get")]
#[test]
fn query_session_local_with_no_queryable_finalises_inline_with_zero_replies() {
    let (session, driver) = build_session();
    let reply_count = Arc::new(AtomicUsize::new(0));
    let final_count = Arc::new(AtomicUsize::new(0));

    let r = reply_count.clone();
    let f = final_count.clone();
    let _handle = session.query(
        "home/temp",
        QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
        move |_reply| {
            r.fetch_add(1, Ordering::SeqCst);
        },
        move |_rid| {
            f.fetch_add(1, Ordering::SeqCst);
        },
    );

    assert_eq!(
        reply_count.load(Ordering::SeqCst),
        0,
        "no registered queryable ⇒ zero loopback replies"
    );
    assert_eq!(
        final_count.load(Ordering::SeqCst),
        1,
        "synthetic loopback final still fires inline (deliver_local_final \
             is outside the query-queryable cfg gate)"
    );
    assert_eq!(
        driver.frame_count(),
        0,
        "SessionLocal must NOT touch the wire"
    );
    assert!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .replies
            .is_empty(),
        "expected_finals=1 closes the pending entry on the loopback final"
    );
}

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn query_locality_remote_fires_wire_only_and_keeps_pending_until_wire_final() {
    let (session, driver) = build_session();
    let reply_count = Arc::new(AtomicUsize::new(0));
    let final_count = Arc::new(AtomicUsize::new(0));

    // Local queryable that would fire on a loopback round must
    // stay dormant on Locality::Remote — verifies the loopback
    // branch is entirely skipped.
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", |_q, responder| {
                let _ = responder.send(AnswerParts::put(b"loopback-should-not-fire"));
            })
            .expect("no quota is stated on this table")
    });

    let r = reply_count.clone();
    let f = final_count.clone();
    let _handle = session.query(
        "home/temp",
        QueryOptions::get().with_allowed_destination(Locality::Remote),
        move |_reply| {
            r.fetch_add(1, Ordering::SeqCst);
        },
        move |_rid| {
            f.fetch_add(1, Ordering::SeqCst);
        },
    );

    assert_eq!(
        reply_count.load(Ordering::SeqCst),
        0,
        "Remote suppresses loopback"
    );
    assert_eq!(
        final_count.load(Ordering::SeqCst),
        0,
        "wire Final has not arrived yet"
    );
    assert_eq!(
        driver.frame_count(),
        1,
        "wire Request(Query) frame on the driver"
    );
    assert_eq!(
        session.observer().lock().unwrap().face_ref().replies.len(),
        1,
        "pending entry preserved waiting for the peer's Final"
    );
}

#[cfg(all(
    feature = "codec-response-final",
    feature = "query-get",
    feature = "query-queryable"
))]
#[test]
fn query_locality_any_fires_both_branches_and_waits_for_wire_final() {
    let (session, driver) = build_session();
    let reply_count = Arc::new(AtomicUsize::new(0));
    let final_count = Arc::new(AtomicUsize::new(0));

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", |_q, responder| {
                let _ = responder.send(AnswerParts::put(b"22.5"));
            })
            .expect("no quota is stated on this table")
    });

    let r = reply_count.clone();
    let f = final_count.clone();
    let _handle = session.query(
        "home/temp",
        get_opts_in_arrival_order(),
        // Any (default)
        move |_reply| {
            r.fetch_add(1, Ordering::SeqCst);
        },
        move |_rid| {
            f.fetch_add(1, Ordering::SeqCst);
        },
    );

    // Inline observations:
    assert_eq!(
        reply_count.load(Ordering::SeqCst),
        1,
        "loopback reply fires inline"
    );
    assert_eq!(
        final_count.load(Ordering::SeqCst),
        0,
        "Locality::Any on_final must wait for the wire Final too (expected_finals=2)"
    );
    assert_eq!(
        driver.frame_count(),
        1,
        "wire branch dispatched one Request(Query)"
    );
    assert_eq!(
        session.observer().lock().unwrap().face_ref().replies.len(),
        1,
        "pending entry preserved waiting for the remaining wire Final"
    );

    // Simulate the peer's ResponseFinal — the second of the two
    // expected finals — and observe on_final fire then.
    use wz_codecs::lent::ResponseFinal;
    let mut observer = session.observer().lock().unwrap();
    let response_final = ResponseFinal {
        request_id: 0,
        ..ResponseFinal::default()
    }
    .try_into_owned_in::<sce_forge_runtime::codec::Heap>()
    .unwrap();
    observer
        .face()
        .replies
        .dispatch_response_final(&response_final);
    drop(observer);
    // R311lg — the deferred reply sink STAGES the on_final fire; a raw
    // registry dispatch (bypassing the Session dispatch SSOT) must
    // pair with a drain, per the F-6 drain-discipline contract.
    session.drain_deferred_fires();

    assert_eq!(
        final_count.load(Ordering::SeqCst),
        1,
        "second Final closes the chain"
    );
    assert!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .replies
            .is_empty(),
        "pending entry dropped after the closing Final"
    );
}

#[cfg(feature = "query-get")]
#[test]
fn query_handle_carries_rid_zero_for_first_call_then_monotonic() {
    let (session, _driver) = build_session();
    let h0 = session
        .query(
            "k",
            QueryOptions::get().with_allowed_destination(Locality::Remote),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    let h1 = session
        .query(
            "k",
            QueryOptions::get().with_allowed_destination(Locality::Remote),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    assert_eq!(h0.rid(), 0);
    assert_eq!(
        h1.rid(),
        1,
        "alloc_next_request_id increments monotonically"
    );
}

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn query_loopback_propagates_del_body() {
    let (session, _driver) = build_session();
    let captured: Arc<Mutex<Option<InboundReply>>> = Arc::new(Mutex::new(None));
    let cap_cb = captured.clone();

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("clear/me", |_q, responder| {
                let _ = responder.send(AnswerParts::del());
            })
            .expect("no quota is stated on this table")
    });

    session
        .query(
            "clear/me",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                *cap_cb.lock().unwrap() = Some(InboundReply::from_record(reply));
            },
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    let got = captured
        .lock()
        .unwrap()
        .clone()
        .expect("on_reply must fire");
    assert_eq!(
        got.body,
        InboundReplyBody::Del {
            // R311y769 — the Del arm gained an attachment slot; this loopback
            // reply sets none, so `None` is the assertion and not a placeholder.
            attachment: None,
            source_info: None,
            timestamp: None,
        }
    );
    assert_eq!(got.keyexpr_literal, "clear/me");
}

#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "query-reply-err"
))]
#[test]
fn query_loopback_propagates_err_body_with_encoding_tuple() {
    let (session, _driver) = build_session();
    let captured: Arc<Mutex<Option<InboundReply>>> = Arc::new(Mutex::new(None));
    let cap_cb = captured.clone();

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("error/path", |_q, responder| {
                let _ = responder.send_err(wz_session_core::query_sink::ErrParts::new(
                    Some(4),
                    Some(&b"schema_v1"[..]),
                    b"oops",
                ));
            })
            .expect("no quota is stated on this table")
    });

    session
        .query(
            "error/path",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                *cap_cb.lock().unwrap() = Some(InboundReply::from_record(reply));
            },
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    let got = captured
        .lock()
        .unwrap()
        .clone()
        .expect("on_reply must fire");
    assert_eq!(got.keyexpr_literal, "error/path");
    match &got.body {
        InboundReplyBody::Err { encoding, payload } => {
            // Packed as the wire packs it, so that a loopback reply reads as a received one does:
            // the id 4 shifted over the bit that says a schema follows.
            assert_eq!(*encoding, Some((9, Some(b"schema_v1".to_vec()))));
            assert_eq!(payload, b"oops");
        }
        other => panic!("expected Err, got {other:?}"),
    }
}

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn query_with_no_matching_queryable_completes_loopback_with_zero_replies() {
    let (session, _driver) = build_session();
    let reply_count = Arc::new(AtomicUsize::new(0));
    let final_count = Arc::new(AtomicUsize::new(0));

    // Register a queryable on a different keyexpr; the query's
    // pattern won't match → zero replies, but the loopback's
    // synthetic Final still closes the SessionLocal pending entry.
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/humidity", |_q, responder| {
                let _ = responder.send(AnswerParts::put(b"99"));
            })
            .expect("no quota is stated on this table")
    });

    let r = reply_count.clone();
    let f = final_count.clone();
    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(reply_count.load(Ordering::SeqCst), 0);
    assert_eq!(
        final_count.load(Ordering::SeqCst),
        1,
        "loopback Final still fires even when no queryable matched"
    );
    assert!(session
        .observer()
        .lock()
        .unwrap()
        .face_ref()
        .replies
        .is_empty());
}

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn query_session_local_skips_remote_only_queryable() {
    // A Locality::Remote-only queryable must NOT fire on a
    // Locality::SessionLocal query (loopback path uses
    // allows_local() — Remote returns false). Mirrors the
    // publish-side suppression pattern at the queryable side.
    let (session, _driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register_with_locality("home/temp", Locality::Remote, move |_q, _responder| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table")
    });

    let reply_count = Arc::new(AtomicUsize::new(0));
    let final_count = Arc::new(AtomicUsize::new(0));
    let r = reply_count.clone();
    let f = final_count.clone();
    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(
        fired.load(Ordering::SeqCst),
        0,
        "Remote-only queryable must skip loopback"
    );
    assert_eq!(reply_count.load(Ordering::SeqCst), 0);
    assert_eq!(
        final_count.load(Ordering::SeqCst),
        1,
        "loopback Final still fires"
    );
}

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn query_session_local_with_session_local_queryable_fires() {
    // SessionLocal queryable on SessionLocal query: both
    // allows_local() — must fire. Verifies the loopback path is
    // not accidentally gated on allows_remote().
    let (session, _driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register_with_locality("home/temp", Locality::SessionLocal, move |_q, responder| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
                let _ = responder.send(AnswerParts::put(b"22.5"));
            })
            .expect("no quota is stated on this table")
    });

    let reply_count = Arc::new(AtomicUsize::new(0));
    let r = reply_count.clone();
    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(fired.load(Ordering::SeqCst), 1);
    assert_eq!(reply_count.load(Ordering::SeqCst), 1);
}

/// R3137 — a GET this session asks of itself hears every reply its handler
/// sends, whichever thread runs the handler's job.
///
/// The local plane has more than one drainer: the thread that asked, and the
/// host's drive task, which empties the same queue. A job the drive task took
/// was still running when the asking thread found the queue empty and delivered
/// the GET's Final, so the replies the job then produced had no pending entry
/// to land in. Measured through the zenoh-c ABI a handler of four replies was
/// heard in full by 59 asks and by none of the next 2941.
///
/// The second drainer here stands for the drive task: it only ever calls
/// `drain_deferred_fires`, as the drive arm does. Whichever of them runs a
/// given job, the Final must follow the job's replies, so the count per ask is
/// the handler's, every time.
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn a_local_get_hears_every_reply_while_another_thread_drains_the_plane() {
    use std::sync::atomic::AtomicBool;
    use wz_session_core::query_mode::ConsolidationMode;

    const REPLIES: usize = 4;
    const ASKS: usize = 2000;

    let (session, _driver) = build_session();
    let _queryable = session
        .declare_queryable(
            "home/race",
            QueryableOptions::default(),
            move |_query, out| {
                for _ in 0..REPLIES {
                    let _ = out.send(AnswerParts::put(b"r"));
                }
            },
        )
        .expect("query-queryable is ON in this test build");

    let stop = Arc::new(AtomicBool::new(false));
    let drainer = {
        let session = session.clone();
        let stop = stop.clone();
        std::thread::spawn(move || {
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                session.drain_deferred_fires();
            }
        })
    };

    let mut short: Vec<(usize, usize)> = Vec::new();
    for ask in 0..ASKS {
        let replies = Arc::new(AtomicUsize::new(0));
        let finals = Arc::new(AtomicUsize::new(0));
        let (r, f) = (replies.clone(), finals.clone());
        session
            .query(
                "home/race",
                {
                    let mut opts =
                        QueryOptions::get().with_allowed_destination(Locality::SessionLocal);
                    opts.consolidation = Some(ConsolidationMode::None);
                    opts
                },
                move |_| {
                    r.fetch_add(1, Ordering::SeqCst);
                },
                move |_| {
                    f.fetch_add(1, Ordering::SeqCst);
                },
            )
            .expect("query-get is ON in this test build");
        // The Final may be the other thread's to deliver; it is owed either way.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while finals.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert_eq!(
            finals.load(Ordering::SeqCst),
            1,
            "ask {ask}: the GET must end exactly once (replies heard: {}, fires still staged: {})",
            replies.load(Ordering::SeqCst),
            session.has_pending_fires()
        );
        if replies.load(Ordering::SeqCst) != REPLIES {
            short.push((ask, replies.load(Ordering::SeqCst)));
        }
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    drainer.join().expect("the second drainer does not panic");

    assert!(
        short.is_empty(),
        "{} of {ASKS} asks heard fewer than {REPLIES} replies; first (ask, replies): {:?}",
        short.len(),
        short.first()
    );
}

/// A callback of a GET may ask a GET of the very queryable that answered it, and wait for it,
/// whichever thread ran the handler's job.
///
/// When a second thread took the handler's job, the thread that asked had already finalised and
/// handed the GET's Final to the job's hold. The job released the hold from inside its own call
/// and drained what it staged right there, so the requester's final callback ran inside the call
/// of the queryable's cell; its GET of the same queryable found the cell mid-call, was parked
/// behind the call that waited for it, and never ended. The hold is now released by staging the
/// Final for the loop that runs the job, which takes it once the job has returned.
///
/// The second drainer stands for the drive task, as in the test above; the session is the
/// caller-drained one the Rust API opens, in which the asking thread runs the callbacks.
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn a_callback_may_ask_the_queryable_that_answered_it_while_another_thread_drains_the_plane() {
    use std::sync::atomic::AtomicBool;

    const ASKS: usize = 1500;

    let (session, _driver) = build_session();
    let session = session.with_local_delivery_drain(LocalDeliveryDrain::Caller);
    let _queryable = session
        .declare_queryable(
            "home/nest",
            QueryableOptions::default(),
            move |_query, out| {
                let _ = out.send(AnswerParts::put(b"r"));
            },
        )
        .expect("query-queryable is ON in this test build");

    let stop = Arc::new(AtomicBool::new(false));
    let drainer = {
        let session = session.clone();
        let stop = stop.clone();
        std::thread::spawn(move || {
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                session.drain_deferred_fires();
            }
        })
    };

    fn local() -> QueryOptions {
        QueryOptions::get().with_allowed_destination(Locality::SessionLocal)
    }
    let mut stuck: Vec<usize> = Vec::new();
    for ask in 0..ASKS {
        let (told, outcome) = std::sync::mpsc::channel::<bool>();
        let told = Mutex::new(told);
        let again = session.clone();
        session
            .query(
                "home/nest",
                local(),
                |_| {},
                move |_| {
                    // The final of the GET asks the same queryable once more and waits for the
                    // final of that one.
                    let inner = Arc::new(AtomicUsize::new(0));
                    let counted = inner.clone();
                    again
                        .query(
                            "home/nest",
                            local(),
                            |_| {},
                            move |_| {
                                counted.fetch_add(1, Ordering::SeqCst);
                            },
                        )
                        .expect("query-get is ON in this test build");
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                    while inner.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline
                    {
                        std::thread::yield_now();
                    }
                    let _ = told.lock().unwrap().send(inner.load(Ordering::SeqCst) == 1);
                },
            )
            .expect("query-get is ON in this test build");
        // The outer final may be the other thread's to deliver.
        if outcome.recv_timeout(std::time::Duration::from_secs(5)) != Ok(true) {
            stuck.push(ask);
            if stuck.len() >= 3 {
                break;
            }
        }
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    drainer.join().expect("the second drainer does not panic");

    assert!(
        stuck.is_empty(),
        "the GET a callback asked of the queryable that answered it did not end, at asks {stuck:?}"
    );
}

/// The guarantee of a caller-drained session is that a call returns once the callbacks it caused
/// have run, and the drive task drains the same queue: when it takes the batch first, the caller
/// finds the queue empty while the callback is still running, and a plain drain returns. The
/// settled drain waits for it, and a drain that a callback makes does not wait for itself.
#[cfg(all(feature = "codec-push", feature = "pubsub-allow-loop"))]
#[test]
fn a_drain_for_the_caller_waits_for_the_callback_another_drainer_is_running() {
    let (session, _driver) = build_session();
    // A session that stages and leaves the draining to others, so that the second thread is the
    // one that takes the fire.
    let session = session.with_local_delivery_drain(LocalDeliveryDrain::DriveTask);
    let (started_tx, started) = std::sync::mpsc::channel::<()>();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let (started_tx, released) = (Mutex::new(started_tx), Mutex::new(released));
    let _sub = session.declare_subscriber("home/settle", SubscribeOptions::default(), move |_| {
        let _ = started_tx.lock().unwrap().send(());
        let _ = released.lock().unwrap().recv();
    });
    session
        .publish("home/settle", b"x", PublishOptions::put())
        .unwrap();
    let other = {
        let session = session.clone();
        std::thread::spawn(move || session.drain_deferred_fires())
    };
    started
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("the other drainer runs the callback");

    let (done_tx, done) = std::sync::mpsc::channel();
    let waiter = {
        let session = session.clone();
        std::thread::spawn(move || {
            let _ = done_tx.send(session.drain_deferred_fires_settled());
        })
    };
    assert!(
        done.recv_timeout(std::time::Duration::from_millis(300))
            .is_err(),
        "the drain returned while the callback of the other drainer was running"
    );
    release.send(()).unwrap();
    assert_eq!(
        done.recv_timeout(std::time::Duration::from_secs(5)),
        Ok(0),
        "and it returns once that callback has"
    );
    assert_eq!(other.join().unwrap(), 1);
    waiter.join().unwrap();
}

/// A callback that makes a call which drains settled is part of the batch the call would wait for,
/// so the call does not wait: it returns, and the callback with it.
#[cfg(all(feature = "codec-push", feature = "pubsub-allow-loop"))]
#[test]
fn a_callback_that_drains_for_its_own_call_does_not_wait_for_itself() {
    let (session, _driver) = build_session();
    let (told_tx, told) = std::sync::mpsc::channel::<usize>();
    let told_tx = Mutex::new(told_tx);
    let inside = session.clone();
    let _sub = session.declare_subscriber("home/nested", SubscribeOptions::default(), move |_| {
        let _ = told_tx
            .lock()
            .unwrap()
            .send(inside.drain_deferred_fires_settled());
    });
    // On a thread of its own, so that a call that waits for itself fails here and does not hang.
    let publisher = {
        let session = session.clone();
        std::thread::spawn(move || {
            session
                .publish("home/nested", b"x", PublishOptions::put())
                .unwrap();
        })
    };
    assert_eq!(told.recv_timeout(std::time::Duration::from_secs(5)), Ok(0));
    publisher.join().unwrap();
}

/// The drain that follows every dispatch reads one word when nothing is staged, which is the
/// common case once a dispatch makes its subscribers' calls itself: it returns while another
/// thread holds the observer, which it took before only to find the queue empty. Red on a drain
/// that takes the observer before it knows something is staged.
#[test]
fn a_drain_with_nothing_staged_returns_while_the_observer_is_held() {
    let (session, _driver) = build_session();
    let held = session.observer().lock().unwrap();
    let (done_tx, done) = std::sync::mpsc::channel();
    let drainer = {
        let session = session.clone();
        std::thread::spawn(move || {
            let _ = done_tx.send(session.drain_deferred_fires());
        })
    };
    let heard = done.recv_timeout(std::time::Duration::from_secs(5));
    drop(held);
    drainer.join().unwrap();
    assert_eq!(heard, Ok(0), "the drain waited for the observer");
}

/// R2953 (open-debt item 836) — a query this session asked of ITSELF and a
/// handler kept is waited for, as upstream's is: the GET's final comes when
/// the held query is dropped, not when the handler returns, and a reply the
/// holder makes in between reaches the GET. Before R2953 the final went out
/// as the handler returned, and the late reply had no route.
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn a_held_local_query_keeps_its_get_open_until_it_is_dropped() {
    let (session, _driver) = build_session();
    let held: Arc<Mutex<Option<HeldQuery>>> = Arc::new(Mutex::new(None));
    let keep = held.clone();
    let holder = session.clone();
    let _queryable = session
        .declare_queryable(
            "home/held",
            QueryableOptions::default(),
            move |query, _out| {
                *keep.lock().unwrap() = Some(holder.hold_query(query));
            },
        )
        .expect("query-queryable is ON in this test build");

    let replies = Arc::new(AtomicUsize::new(0));
    let finals = Arc::new(AtomicUsize::new(0));
    let (r, f) = (replies.clone(), finals.clone());
    session
        .query(
            "home/held",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-get is ON in this test build");

    assert!(held.lock().unwrap().is_some(), "the handler kept the query");
    assert_eq!(finals.load(Ordering::SeqCst), 0, "the GET is still open");

    held.lock().unwrap().as_ref().expect("held").reply(|out| {
        let _ = out.send(AnswerParts::put(b"late"));
    });
    assert_eq!(
        finals.load(Ordering::SeqCst),
        0,
        "a reply does not close it"
    );

    drop(held.lock().unwrap().take());
    assert_eq!(
        finals.load(Ordering::SeqCst),
        1,
        "dropping the held query closes it"
    );
    // Read after the final: the default GET consolidates (`Latest`), which
    // hands replies over at the final, so this is where a routed reply shows.
    assert_eq!(
        replies.load(Ordering::SeqCst),
        1,
        "the late reply reached the GET"
    );
}

#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "query-target"
))]
#[test]
fn query_allcomplete_target_loopback_fires_only_complete_queryable() {
    // The R311y321 loopback residual, closed at the runtime boundary:
    // `Session::query` forwards the GET's `target` into `local_query`, so an
    // `AllComplete` self-get reaches only the COMPLETE SessionLocal queryable —
    // the responder-side operand (`register_sink(.., complete=true, ..)`, the
    // same call `declare_queryable` makes with `options.complete`) meeting the
    // requester-side operand (`with_target(AllComplete)`) on one host. The
    // `All` arm is the anti-vacuity twin: it proves the skip was conditional on
    // the target, not an unconditional drop of the incomplete queryable.
    let (session, _driver) = build_session();
    let complete_hits = Arc::new(AtomicUsize::new(0));
    let incomplete_hits = Arc::new(AtomicUsize::new(0));

    let c = complete_hits.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register_sink(
                "home/temp",
                Locality::SessionLocal,
                /*complete=*/ true,
                wz_session_core::query_sink::BoxedQuerySink::new(move |_q, responder| {
                    c.fetch_add(1, Ordering::SeqCst);
                    let _ = responder.send(AnswerParts::put(b"complete"));
                }),
            )
            .expect("register on the alloc backing never exceeds declared capacity")
    });
    let ic = incomplete_hits.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register_with_locality("home/temp", Locality::SessionLocal, move |_q, responder| {
                ic.fetch_add(1, Ordering::SeqCst);
                let _ = responder.send(AnswerParts::put(b"incomplete"));
            })
            .expect("no quota is stated on this table")
    });

    // AllComplete self-get: only the complete queryable fires.
    session
        .query(
            "home/temp",
            QueryOptions::get()
                .with_allowed_destination(Locality::SessionLocal)
                .with_target(QueryTarget::AllComplete),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    assert_eq!(
        complete_hits.load(Ordering::SeqCst),
        1,
        "AllComplete self-get fires the complete queryable"
    );
    assert_eq!(
        incomplete_hits.load(Ordering::SeqCst),
        0,
        "AllComplete self-get skips the incomplete queryable through Session::query"
    );

    // Anti-vacuity twin: All self-get fires BOTH.
    session
        .query(
            "home/temp",
            QueryOptions::get()
                .with_allowed_destination(Locality::SessionLocal)
                .with_target(QueryTarget::All),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    assert_eq!(complete_hits.load(Ordering::SeqCst), 2);
    assert_eq!(
        incomplete_hits.load(Ordering::SeqCst),
        1,
        "All self-get reaches both — the incomplete queryable is not unconditionally dropped"
    );
}

#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "adminspace-core",
    feature = "session-extshm"
))]
#[test]
fn declare_adminspace_reports_the_negotiated_shm_flag() {
    // R2415 (open-debt items 675/678) — the `shm` field the pin reports per
    // transport, read from the session's NEGOTIATED value rather than assumed.
    //
    // # This test exists because a control probe came back GREEN
    //
    // The wiring was `shm: actions.is_shm()`, and replacing it with a constant
    // `false` passed every test in the crate — session-core pins both renderings
    // of the FIELD, but nothing tied the runtime's value to the session's actual
    // negotiation. A field that always reports the same thing is indistinguishable
    // from one that reports nothing. So: flip the negotiated flag, then require the
    // admin reply to follow it. Under the constant, this test fails and the rest
    // still pass, which is what makes it the witness for the wiring specifically.
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    let (session, _driver) = build_session();
    let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
    let whatami = session.actions().params.whatami.to_str();
    let root = format!("@/{zid_hex}/{whatami}");

    // A known peer, so `sessions[]` has an entry to carry the flag at all. The
    // production path fills this from the INIT exchange; a unit test stamps the
    // field directly, the same bypass `mark_session_established` uses.
    session
        .actions()
        .fact_remote_peer_zid(|slot| *slot = Some([0xc3, 0xd4].into()));
    // The negotiated capability, set the way the establishment FSM sets it.
    session.actions().set_shm_offer(true);

    let _admin = session
        .declare_adminspace("0.9.9", Vec::new())
        .expect("adminspace-core ON in this build");

    let payload = Arc::new(Mutex::new(Option::<Vec<u8>>::None));
    let p = payload.clone();
    session
        .query(
            &root,
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                *p.lock().unwrap() = Some(reply.payload.to_vec());
            },
            |_| {},
        )
        .expect("query-get ON in this build");

    let got =
        String::from_utf8(payload.lock().unwrap().clone().expect("local_data replied")).unwrap();
    // A `sessions[]` entry exists only once a peer is known; when there is none the
    // array is empty and this test would assert nothing at all — so require the
    // entry first, and let its absence say so rather than pass silently.
    assert!(
        got.contains("\"sessions\":[{"),
        "no session entry to carry `shm`, so this test would prove nothing\n{got}"
    );
    assert!(
        got.contains("\"shm\":true"),
        "the admin reply must report the session's NEGOTIATED shm, not a constant\n{got}"
    );
}

/// R2860 — `declare_adminspace` declares upstream's SECOND admin declaration,
/// the `config/**` subscriber, and a permitted PUT lands in the config the
/// next GET answers from.
///
/// The pin's `AdminSpace::start` declares the root queryable AND
/// `[&root_key, "/config/**"]` (`zenoh/src/net/runtime/adminspace.rs` @
/// `wire_expr: [&root_key, "/config/**"].concat().into(),`), and its push
/// handler inserts the value into the runtime config its GET handler reads.
/// `metadata` is the probe because it is a PULL key the GET serves verbatim,
/// so the reply itself says whether the write arrived.
///
/// TWO sessions, one granted and one on the default permit, because a
/// subscriber that applied every write would satisfy the granted half alone:
/// the default session is upstream's `PermissionsConf` (`write: false`) and
/// must be left as it was.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "adminspace-write",
    feature = "zenoh-config",
    feature = "pubsub-allow-loop"
))]
#[test]
fn declare_adminspace_applies_a_permitted_config_write_to_what_it_serves() {
    use wz_admin::adminspace::AdminSpacePermissions;
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    // Write `metadata` over this session's own config-write keyexpr, then
    // return the root GET's reply.
    let write_then_get = |session: &TokioSession| -> String {
        let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
        let whatami = session.actions().params.whatami.to_str();
        let root = format!("@/{zid_hex}/{whatami}");
        let publisher = session.declare_publisher(
            format!("{root}/config/metadata"),
            PublishOptions::put().with_locality(Locality::SessionLocal),
        );
        assert_eq!(
            publisher.put(br#"{"name":"wz-r2860"}"#).unwrap(),
            1,
            "exactly one local subscriber — the adminspace's config writer — takes the PUT"
        );
        let payload = Arc::new(Mutex::new(Option::<Vec<u8>>::None));
        let p = payload.clone();
        session
            .query(
                &root,
                QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
                move |reply| {
                    *p.lock().unwrap() = Some(reply.payload.to_vec());
                },
                |_| {},
            )
            .expect("query-get ON in this build");
        let got = payload.lock().unwrap().clone().expect("local_data replied");
        String::from_utf8(got).unwrap()
    };

    let (granted, _d1) = build_session();
    let granted_admin = granted
        .declare_adminspace_with_permissions(
            "0.9.9",
            Vec::new(),
            AdminSpacePermissions {
                read: true,
                write: true,
            },
        )
        .expect("adminspace-core ON in this build");
    let got = write_then_get(&granted);
    assert!(
        got.contains(r#""metadata":{"name":"wz-r2860"}"#),
        "a permitted write lands in the config the GET serves\n{got}"
    );
    assert!(
        granted_admin
            .config()
            .lock()
            .unwrap()
            .admin_metadata_json()
            .contains("wz-r2860"),
        "and it is the handle's own config that holds it"
    );

    let (defaulted, _d2) = build_session();
    let _defaulted_admin = defaulted
        .declare_adminspace("0.9.9", Vec::new())
        .expect("adminspace-core ON in this build");
    let got = write_then_get(&defaulted);
    assert!(
        got.contains(r#""metadata":null"#),
        "upstream's default permit refuses the write, so nothing lands\n{got}"
    );
}

#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "adminspace-core"
))]
#[test]
fn declare_adminspace_answers_root_get_with_local_data_json() {
    // §5.23 adminspace-core e2e: declare_adminspace registers the
    // `@/<zid>/<whatami>/**` built-in queryable; a local GET on the root key
    // returns the `local_data` JSON as `application/json`. The wz mirror of a
    // zenoh admin GET against `local_data` (adminspace.rs:561).
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    let (session, _driver) = build_session();
    let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
    let whatami = session.actions().params.whatami.to_str();
    let root = format!("@/{zid_hex}/{whatami}");

    let _admin = session
        .declare_adminspace("0.9.9", vec!["tcp/127.0.0.1:7447".to_string()])
        .expect("adminspace-core ON in this build");

    let payload = Arc::new(Mutex::new(Option::<Vec<u8>>::None));
    let enc = Arc::new(Mutex::new(Option::<(u32, Option<String>)>::None));
    let p = payload.clone();
    let e = enc.clone();
    session
        .query(
            &root,
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                *p.lock().unwrap() = Some(reply.payload.to_vec());
                *e.lock().unwrap() = reply.encoding.map(|(id, s)| {
                    (
                        id,
                        s.map(|s| String::from_utf8_lossy(&s.as_cow()).into_owned()),
                    )
                });
            },
            |_| {},
        )
        .expect("query-get ON in this build");

    let got = payload.lock().unwrap().clone().expect("admin GET replied");
    // build_session has no connected peer -> sessions:[]; the embedder-supplied
    // version + locator are reflected verbatim. R311y237 — the `plugins` field is
    // `null` without `adminspace-plugins-handlers`, `{}` with it (the Session host's
    // `compiled_plugins` reports subsystems as `Loaded`, and surface A lists STARTED
    // plugins only, so the started object is empty here).
    #[cfg(not(feature = "adminspace-plugins-handlers"))]
    let plugins_tok = "null";
    #[cfg(feature = "adminspace-plugins-handlers")]
    let plugins_tok = "{}";
    let expected = format!(
        r#"{{"locators":["tcp/127.0.0.1:7447"],"metadata":null,"plugins":{plugins_tok},"sessions":[],"version":"0.9.9","zid":"{zid_hex}"}}"#
    );
    assert_eq!(String::from_utf8(got).unwrap(), expected);
    // application/json: zenoh encoding id 5 -> wz packed_id 10 (id << 1), no schema.
    assert_eq!(*enc.lock().unwrap(), Some((10, None)));
}

/// A session that announces the CLIENT role under a zid of its own, so a key
/// built from the peer fixture's role or zid cannot match by accident.
#[cfg(all(
    feature = "adminspace-core",
    any(feature = "query-get", feature = "declare-queryable")
))]
fn build_client_session() -> (TokioSession, Arc<RecordingLinkDriver>) {
    let mut params = fixture_session_init_params();
    params.whatami = wz_codecs::whatami::WhatAmI::Client;
    params.zid = [0xC1, 0x1E, 0x47, 0x0A].into();
    let (actions, driver) = recording_actions_with_params(params);
    let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
    let clock = Arc::new(TokioTime::new());
    (TokioSession::new(actions, observer, clock), driver)
}

/// A client session hosts its admin space under its OWN role, from the config
/// the host seeded, as upstream's `AdminSpace::start` roots its keys at the
/// runtime's `whatami` in every mode (`zenoh/src/net/runtime/adminspace.rs` @
/// `let whatami_str = runtime.state.whatami.to_str();`).
///
/// The metadata is the host's, which only `declare_adminspace_with_config`
/// carries: `declare_adminspace` would answer `null` there. The GET for the
/// peer role's root asks the same zid under another role and must meet nothing.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "adminspace-core"
))]
#[test]
fn declare_adminspace_with_config_answers_a_client_under_its_own_role() {
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    let (session, _driver) = build_client_session();
    let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
    let metadata = crate::json5::parse("{ name: 'client-a' }").expect("a JSON5 value");
    let config = crate::config::WzConfig::from_init_params(&session.actions().params)
        .with_metadata(&metadata)
        .expect("upstream reads this value");
    let _admin = session
        .declare_adminspace_with_config("0.9.9", Vec::new(), config)
        .expect("adminspace-core ON in this build");

    /// What a get was answered with: each reply's keyexpr and payload.
    type Answers = Arc<Mutex<Vec<(String, Vec<u8>)>>>;
    let get = |key: &str, into: &Answers| {
        let r = into.clone();
        session
            .query(
                key,
                QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
                move |reply| {
                    r.lock()
                        .unwrap()
                        .push((reply.keyexpr.to_string(), reply.payload.to_vec()));
                },
                |_| {},
            )
            .expect("query-get ON in this build");
    };

    let root = format!("@/{zid_hex}/client");
    let own = Arc::new(Mutex::new(Vec::new()));
    get(&root, &own);
    let got = own.lock().unwrap().clone();
    assert_eq!(got.len(), 1, "the client root answers once: {got:?}");
    assert_eq!(got[0].0, root, "under the client role's own root");
    #[cfg(not(feature = "adminspace-plugins-handlers"))]
    let plugins_tok = "null";
    #[cfg(feature = "adminspace-plugins-handlers")]
    let plugins_tok = "{}";
    assert_eq!(
        String::from_utf8(got[0].1.clone()).unwrap(),
        format!(
            r#"{{"locators":[],"metadata":{{"name":"client-a"}},"plugins":{plugins_tok},"sessions":[],"version":"0.9.9","zid":"{zid_hex}"}}"#
        )
    );

    let other = Arc::new(Mutex::new(Vec::new()));
    get(&format!("@/{zid_hex}/peer"), &other);
    let other_role = other.lock().unwrap().clone();
    assert!(
        other_role.is_empty(),
        "the peer role's root is not this client's key: {other_role:?}"
    );
}

/// The client's admin queryable is ROUTED: it goes out as a `Declare` naming
/// `@/<zid>/client/**`, so a router learns it and forwards another node's GET
/// here. A session-local declaration would answer the local GET above and
/// leave every remote querier with nothing, which is the gap this pins.
#[cfg(all(
    feature = "query-queryable",
    feature = "declare-queryable",
    feature = "adminspace-core"
))]
#[test]
fn declare_adminspace_with_config_announces_a_clients_queryable_on_the_wire() {
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    let (session, driver) = build_client_session();
    let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
    let config = crate::config::WzConfig::from_init_params(&session.actions().params);
    let _admin = session
        .declare_adminspace_with_config("0.9.9", Vec::new(), config)
        .expect("adminspace-core ON in this build");

    let key = format!("@/{zid_hex}/client/**");
    let announced = (0..driver.frame_count()).any(|i| {
        driver
            .frame_bytes(i)
            .windows(key.len())
            .any(|w| w == key.as_bytes())
    });
    assert!(
        announced,
        "no frame on the wire names {key}, so no router can route a GET to it"
    );
}

/// The admin queryable is declared NOT complete, as upstream declares it in every
/// mode (`zenoh/src/net/runtime/adminspace.rs` @ `ext_info: QueryableInfoType::DEFAULT,`):
/// an `AllComplete` GET of the root meets no queryable, and the `All` twin, the
/// anti-vacuity control, is answered.
#[cfg(all(
    feature = "query-get",
    feature = "query-target",
    feature = "adminspace-core"
))]
#[test]
fn the_admin_queryable_is_declared_incomplete() {
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    let (session, _driver) = build_session();
    let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
    let whatami = session.actions().params.whatami.to_str();
    let root = format!("@/{zid_hex}/{whatami}");
    let _admin = session
        .declare_adminspace("0.9.9", Vec::new())
        .expect("adminspace-core ON in this build");
    let replies = |target: QueryTarget| {
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        session
            .query(
                &root,
                QueryOptions::get()
                    .with_allowed_destination(Locality::SessionLocal)
                    .with_target(target),
                move |_| {
                    c.fetch_add(1, Ordering::SeqCst);
                },
                |_| {},
            )
            .expect("query-get ON in this build");
        count.load(Ordering::SeqCst)
    };
    assert_eq!(
        replies(QueryTarget::AllComplete),
        0,
        "no complete queryable"
    );
    assert_eq!(replies(QueryTarget::All), 1, "the root is answered");
}

/// A peer session answers the graph of its `north` region, as upstream's peer hat
/// does: the single-hop graph of the node and the nodes it links to, here the node
/// alone since the fixture has no peer named. A client session's hat holds no
/// graph, so it answers no `linkstate` leg.
#[cfg(all(feature = "query-get", feature = "adminspace-router-linkstate"))]
#[test]
fn a_peer_session_answers_its_north_region_and_a_client_session_none() {
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    /// What a get was answered with: each reply's keyexpr and payload.
    type Answers = Arc<Mutex<Vec<(String, Vec<u8>)>>>;
    let ask = |session: &TokioSession, key: &str, into: &Answers| {
        let r = into.clone();
        session
            .query(
                key,
                QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
                move |reply| {
                    r.lock()
                        .unwrap()
                        .push((reply.keyexpr.to_string(), reply.payload.to_vec()));
                },
                |_| {},
            )
            .expect("query-get ON in this build");
    };

    let (peer, _peer_driver) = build_session();
    assert_eq!(
        peer.actions().params.whatami,
        wz_codecs::whatami::WhatAmI::Peer
    );
    let zid = zid_to_zenoh_hex(&peer.actions().params.zid);
    let _peer_admin = peer
        .declare_adminspace("0.9.9", Vec::new())
        .expect("adminspace-core ON in this build");
    let got = Arc::new(Mutex::new(Vec::new()));
    ask(&peer, &format!("@/{zid}/peer/linkstate/**"), &got);
    let got = got.lock().unwrap().clone();
    assert_eq!(got.len(), 1, "the north region alone: {got:?}");
    assert_eq!(got[0].0, format!("@/{zid}/peer/linkstate/north"));
    assert_eq!(
        String::from_utf8(got[0].1.clone()).unwrap(),
        format!("graph {{\n    0 [ label = \"{zid}\" ]\n}}\n")
    );

    let (client, _client_driver) = build_client_session();
    let client_zid = zid_to_zenoh_hex(&client.actions().params.zid);
    let _client_admin = client
        .declare_adminspace("0.9.9", Vec::new())
        .expect("adminspace-core ON in this build");
    let none = Arc::new(Mutex::new(Vec::new()));
    ask(
        &client,
        &format!("@/{client_zid}/client/linkstate/**"),
        &none,
    );
    assert!(
        none.lock().unwrap().is_empty(),
        "a client holds no graph and answers no linkstate leg"
    );
}

/// The `sessions[]` row a host that holds this session as one of its transports
/// lists: none before a handshake has named the peer, as upstream lists only
/// transports that exist; then one filed under the peer's zid in zenoh's form,
/// with the role the peer announced once it arrives and no link weight, which
/// only a router graph holds. The Session host and the `zenoh` preset's
/// registry of faces both list their sessions through this one reading.
#[cfg(feature = "adminspace-core")]
#[test]
fn admin_session_of_peer_files_the_row_under_the_named_peer() {
    use wz_admin::adminspace::SessionAdminRow;
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    let (actions, _driver) = recording_actions();
    assert!(
        actions.admin_session_of_peer().is_none(),
        "no peer has been named, so there is no transport to list"
    );

    let peer = vec![0xA1, 0x00, 0x31];
    actions.fact_remote_peer_zid(|slot| {
        *slot = Some(
            wz_session_core::session_zid::SessionZid::new(&peer)
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    let row = actions
        .admin_session_of_peer()
        .expect("a named peer is a transport");
    assert_eq!(row.peer_zid_hex, zid_to_zenoh_hex(&peer));
    assert_eq!(
        row.whatami, None,
        "a role that has not arrived stays unnamed"
    );
    assert!(row.weight.is_none(), "a session holds no router graph");

    actions.fact_peer_whatami(|slot| *slot = Some(wz_codecs::whatami::WhatAmI::Router.to_wire()));
    let row = actions
        .admin_session_of_peer()
        .expect("a named peer is a transport");
    assert_eq!(row.whatami.as_deref(), Some("router"));
}

#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "adminspace-core"
))]
#[test]
fn declare_adminspace_leaves_sub_path_get_for_layered_handlers() {
    // A sub-path GET with NO matching handler gets no reply. `.../subscriber/foo`
    // (the introspection-handlers atom is not built) reaches the `/**` queryable
    // but intersects neither the root nor any built handler key, so the dispatch
    // emits nothing — left for the layered §5.23 handler atoms. (A `.../metrics`
    // GET, by contrast, DOES reply once adminspace-metrics is built — see
    // declare_adminspace_metrics_get_returns_openmetrics_text.)
    let (session, _driver) = build_session();
    let zid_hex = wz_session_core::zid_hex::zid_to_zenoh_hex(&session.actions().params.zid);
    let whatami = session.actions().params.whatami.to_str();

    let _admin = session
        .declare_adminspace("0.9.9", Vec::new())
        .expect("adminspace-core ON in this build");

    let replies = Arc::new(AtomicUsize::new(0));
    let finals = Arc::new(AtomicUsize::new(0));
    let r = replies.clone();
    let f = finals.clone();
    session
        .query(
            &format!("@/{zid_hex}/{whatami}/subscriber/foo"),
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-get ON in this build");

    assert_eq!(
        replies.load(Ordering::SeqCst),
        0,
        "core must not answer a sub-path admin GET with no handler"
    );
    assert_eq!(
        finals.load(Ordering::SeqCst),
        1,
        "loopback Final still fires"
    );
}

/// Deliver a peer's `Declare` body through the drive loop's dispatch SSOT,
/// rather than poking the registry.
///
/// The distinction carries the whole weight of the introspection witness below:
/// the pure-Session host's declaration cache is refreshed BY that dispatch, so a
/// test that stamped `remote_subscribers` directly would measure the registry and
/// nothing else — and would keep passing with the refresh never wired.
// The SAME conjunction the one test below carries, spelled out rather than
// widened to the planes this happens to touch: a helper reachable in builds that
// have no caller is dead code, and `-D dead-code` is right to say so.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "adminspace-core",
    feature = "adminspace-introspection-handlers",
    feature = "declare-subscriber",
    feature = "declare-queryable"
))]
fn deliver_peer_declare(
    session: &TokioSession,
    body: wz_codecs::declare::DeclareOwnedVariant<sce_forge_runtime::codec::Heap>,
) {
    let declare = wz_codecs::declare::DeclareOwned {
        header: wz_codecs::wire_const::N_MID_DECLARE,
        interest_id: Default::default(),
        extensions: Default::default(),
        body,
    };
    let outcome = vec![wz_session_core::network_message::NetworkMessage::Declare(
        Box::new(declare),
    )];
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });
}

#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "adminspace-core",
    feature = "adminspace-introspection-handlers",
    feature = "declare-subscriber",
    feature = "declare-queryable"
))]
#[test]
fn declare_adminspace_answers_the_subscriber_leg_from_the_peer_faces_table() {
    // R2690 — the pure-Session admin host's per-entity introspection. §5.23's
    // residual clause said this host "serves NO introspection at all": it handed
    // `answer_admin_query` a literal `&[]`, so the node answered "nothing is
    // declared" however much its peer had declared to it.
    //
    // wz's Session is upstream's CLIENT HAT — the one hat whose entire routing
    // state is one face's `remote_subs`:
    //   `zenoh/src/net/routing/hat/client/pubsub.rs` @ `fn sourced_subscribers`
    // loops `owned_faces` -> `remote_subs` and buckets by `face.whatami`. A
    // Session holds exactly ONE face, so that loop runs exactly once here, and the
    // bucketing rule survives the reduction intact.
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    let (session, _driver) = build_session();
    let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
    let whatami = session.actions().params.whatami.to_str();

    // The face's identity, stamped the way the `shm` witness stamps it (the
    // production path fills both from the INIT exchange). BOTH are needed and for
    // DIFFERENT reasons — the zid is what lands IN a bucket, the whatami is what
    // CHOOSES the bucket — so stamping one would leave half the rule unmeasured.
    session
        .actions()
        .fact_remote_peer_zid(|slot| *slot = Some([0x70, 0x73, 0x00, 0x03].into()));
    session.actions().fact_peer_whatami(|slot| *slot = Some(2)); // INIT wire 2 = Client

    let _admin = session
        .declare_adminspace("0.9.9", Vec::new())
        .expect("adminspace-core ON in this build");

    // BOTH planes, because they read DIFFERENT registries. The fold they share is
    // unit-tested next door; what only an e2e can catch is one plane wired to the
    // other's table, or to none — and a test that declared a subscriber alone
    // would report the queryable leg as working by never asking it.
    deliver_peer_declare(&session, make_decl_subscriber(7, "home/temp"));
    deliver_peer_declare(&session, make_decl_queryable(8, "home/lights"));

    let replies = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
    let r = replies.clone();
    session
        .query(
            &format!("@/{zid_hex}/{whatami}/**"),
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                r.lock()
                    .unwrap()
                    .push((reply.keyexpr.to_string(), reply.payload.to_vec()));
            },
            |_| {},
        )
        .expect("query-get ON in this build");

    let got = replies.lock().unwrap().clone();
    let keys: Vec<&String> = got.iter().map(|(k, _)| k).collect();
    // ALL THREE buckets pinned, not just the one this case fills. R2687 learned
    // that the hard way: an e2e that asserted only `clients` passed both before and
    // after the repair, because the defect was a SPURIOUS entry in `peers`.
    let expected_body = "{\"routers\":[],\"peers\":[],\"clients\":[\"3007370\"]}";
    for (kind, keyexpr) in [("subscriber", "home/temp"), ("queryable", "home/lights")] {
        let entity = format!("@/{zid_hex}/{whatami}/{kind}/{keyexpr}");
        let entry = got.iter().find(|(k, _)| k == &entity).unwrap_or_else(|| {
            panic!("the peer's declared {kind} must appear at {entity}: {keys:?}")
        });
        let body = String::from_utf8(entry.1.clone()).expect("the Sources body is UTF-8 JSON");
        assert_eq!(
            body, expected_body,
            "a CLIENT face's {kind} declaration belongs in the clients bucket and nowhere else"
        );
    }
}

/// R2694 — the pure-Session host's `token/**` leg, the THIRD it owes.
///
/// Upstream's CLIENT hat — the one this host reduces to — enumerates tokens like
/// every other hat (`zenoh/src/net/routing/hat/client/token.rs` @
/// `fn sourced_tokens`), which is what makes this leg owed where publisher and
/// querier are not: that same hat answers both of those with an empty map.
///
/// ⚠ WHAT THIS TEST EXISTS TO PIN is which table the fold reads. The carried
/// design for this leg said the Session records no tokens at all and specified a
/// new sink-fed table beside the admin cache, with a link-loss purge of its own.
/// That was read off `LivelinessRegistry`, which indeed holds nothing but a pair
/// of observer lists. The record is on the SUBSCRIBER registry
/// (`peer_token_table`), already alloc-gated, already purged on link loss, and
/// already written before the callback fan — so the leg is a fold and the second
/// table would have been a second truth.
///
/// The declaration planes are driven too, and not for symmetry: all three legs
/// come out of ONE `materialize` walk into ONE ordered map, so a token fold
/// wired to a declaration table would still answer `token/**` — with the
/// subscriber's keyexpr. Disjoint keyexprs are what separate those cases.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "adminspace-core",
    feature = "adminspace-introspection-handlers",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "liveliness-subscriber",
    feature = "liveliness-token"
))]
#[test]
fn declare_adminspace_answers_the_token_leg_from_the_peers_liveliness_tokens() {
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    let (session, _driver) = build_session();
    let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
    let whatami = session.actions().params.whatami.to_str();
    session
        .actions()
        .fact_remote_peer_zid(|slot| *slot = Some([0x70, 0x73, 0x00, 0x03].into()));
    session.actions().fact_peer_whatami(|slot| *slot = Some(2)); // INIT wire 2 = Client

    let _admin = session
        .declare_adminspace("0.9.9", Vec::new())
        .expect("adminspace-core ON in this build");

    // NO liveliness subscriber is installed anywhere in this test, and that is
    // deliberate: upstream records a peer's token whether or not anything locally
    // matches it, so a leg that only reported matched tokens would be a subset of
    // the upstream answer while looking complete.
    deliver_peer_declare(&session, make_decl_subscriber(7, "home/temp"));
    deliver_peer_declare(&session, make_decl_token(9, "live/devA"));

    let replies = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
    let r = replies.clone();
    session
        .query(
            &format!("@/{zid_hex}/{whatami}/**"),
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                r.lock()
                    .unwrap()
                    .push((reply.keyexpr.to_string(), reply.payload.to_vec()));
            },
            |_| {},
        )
        .expect("query-get ON in this build");

    let got = replies.lock().unwrap().clone();
    let keys: Vec<&String> = got.iter().map(|(k, _)| k).collect();
    let token_key = format!("@/{zid_hex}/{whatami}/token/live/devA");
    let entry = got
        .iter()
        .find(|(k, _)| k == &token_key)
        .unwrap_or_else(|| {
            panic!("the peer's declared token must appear at {token_key}: {keys:?}")
        });
    assert_eq!(
        String::from_utf8(entry.1.clone()).expect("the Sources body is UTF-8 JSON"),
        "{\"routers\":[],\"peers\":[],\"clients\":[\"3007370\"]}",
        "a CLIENT face's token declaration belongs in the clients bucket"
    );
    // The token leg did not swallow the subscriber's keyexpr, nor the reverse —
    // the transposition a shared walk makes possible.
    assert!(
        !keys
            .iter()
            .any(|k| k.ends_with("/token/home/temp") || k.ends_with("/subscriber/live/devA")),
        "each leg answers from its own table: {keys:?}"
    );
}

#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "adminspace-core"
))]
#[test]
fn declare_adminspace_config_get_returns_typed_config_json() {
    // R311y40 §5.23 config-read: a GET on @/<zid>/<whatami>/config returns the
    // typed WzConfig read-at-open mirror as application/json -- the "admin surface
    // READS config" leg. BEYOND-ZENOH (R311y42): zenoh's config/** is a write-only
    // subscriber (no read GET); wz ADDS this typed read. build_session's default
    // SessionInitParams drive the values, so `expected` is computed the same way
    // the handler serializes them: the assertion proves the GET -> handler ->
    // typed-config-JSON wiring + the application/json content-type.
    use wz_session_core::zid_hex::zid_to_zenoh_hex;
    let (session, _driver) = build_session();
    let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
    let whatami = session.actions().params.whatami.to_str();
    let config_key = format!("@/{zid_hex}/{whatami}/config");
    let expected =
        crate::config::WzConfig::from_init_params(&session.actions().params).to_admin_json();

    let _admin = session
        .declare_adminspace("0.9.9", Vec::new())
        .expect("adminspace-core ON in this build");

    let payload = Arc::new(Mutex::new(Option::<Vec<u8>>::None));
    let enc = Arc::new(Mutex::new(Option::<(u32, Option<String>)>::None));
    let p = payload.clone();
    let e = enc.clone();
    session
        .query(
            &config_key,
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                *p.lock().unwrap() = Some(reply.payload.to_vec());
                *e.lock().unwrap() = reply.encoding.map(|(id, s)| {
                    (
                        id,
                        s.map(|s| String::from_utf8_lossy(&s.as_cow()).into_owned()),
                    )
                });
            },
            |_| {},
        )
        .expect("query-get ON in this build");

    let got = payload.lock().unwrap().clone().expect("config GET replied");
    assert_eq!(String::from_utf8(got).unwrap(), expected);
    // application/json: zenoh encoding id 5 -> wz packed_id 10 (id << 1), no schema.
    assert_eq!(*enc.lock().unwrap(), Some((10, None)));
}

#[cfg(all(feature = "query-get", feature = "adminspace-metrics"))]
#[test]
fn declare_adminspace_metrics_get_returns_openmetrics_text() {
    // §5.23 adminspace-metrics: a GET on @/<zid>/<whatami>/metrics fires the
    // metrics dispatch branch and replies the OpenMetrics build-info body under
    // the pin's own METRICS_ENCODING (R2414 — this comment said `text/plain`,
    // which is what the leg sent while it was graded against zenoh 1.5.0).
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    let (session, _driver) = build_session();
    let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
    let whatami = session.actions().params.whatami.to_str();
    let metrics_ke = format!("@/{zid_hex}/{whatami}/metrics");

    // R2843 — a known peer, so the node's registry has its one transport to
    // report. The production path fills both from the INIT exchange; a unit test
    // stamps the fields directly, as the `sessions[]` tests above do.
    session
        .actions()
        .fact_remote_peer_zid(|slot| *slot = Some([0xc3, 0xd4].into()));
    session
        .actions()
        .fact_peer_whatami(|slot| *slot = Some(wz_codecs::whatami::WhatAmI::Router.to_wire()));

    let _admin = session
        .declare_adminspace("0.9.9", Vec::new())
        .expect("adminspace-core ON in this build");

    let payload = Arc::new(Mutex::new(Option::<Vec<u8>>::None));
    let enc = Arc::new(Mutex::new(Option::<(u32, Option<String>)>::None));
    let p = payload.clone();
    let e = enc.clone();
    session
        .query(
            &metrics_ke,
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                *p.lock().unwrap() = Some(reply.payload.to_vec());
                *e.lock().unwrap() = reply.encoding.map(|(id, s)| {
                    (
                        id,
                        s.map(|s| String::from_utf8_lossy(&s.as_cow()).into_owned()),
                    )
                });
            },
            |_| {},
        )
        .expect("query-get ON in this build");

    let encoding = enc.lock().unwrap().clone();
    let payload = payload.lock().unwrap().clone().expect("metrics replied");
    // A build that compresses the leg names the content encoding at the end of its encoding; the
    // document is read back with the one codec of it.
    #[cfg(feature = "metrics-gzip")]
    let payload = wz_admin::content_encoding::decoded(
        encoding
            .as_ref()
            .and_then(|(_, schema)| schema.as_deref())
            .unwrap_or_default(),
        &payload,
    )
    .expect("a reply whose encoding claims gzip carries a gzip stream")
    .into_owned();
    let got = String::from_utf8(payload).unwrap();
    // R2414 (items 675/677) — re-measured against the PIN (zenoh 1.10.0). This
    // used to assert a `zenoh_build` GAUGE with a version label alone, which was
    // the 1.5.0 shape; the pin declares an `info` family whose sample is
    // `zenoh_build_info` and carries local_id + local_whatami too.
    let build_info = format!(
        "# HELP zenoh_build Zenoh build version.\n\
         # TYPE zenoh_build info\n\
         zenoh_build_info{{local_id=\"{zid_hex}\",local_whatami=\"{whatami}\",version=\"0.9.9\"}} 1\n"
    );

    // R2371 — this leg serves the build-info block FIRST in every build.
    // R2843 — with `transport-stats` the whole body is the node's registry
    // document (`adminspace` @ `fn answer_admin_query`, whose own test pins it
    // byte for byte against the registry); without it, the build-info block
    // alone. Which of the two shapes this build produces is decided by the
    // feature, so the assertion is too.
    assert!(
        got.starts_with(&build_info),
        "the build-info block comes first\n{got}"
    );
    #[cfg(feature = "transport-stats")]
    {
        // The registry's own gauge, counting the session's ONE transport, and
        // that transport labelled with the peer the handshake named — the
        // pieces a per-session report never had.
        let head = format!("local_id=\"{zid_hex}\",local_whatami=\"{whatami}\"");
        assert!(
            got.contains(&format!("\nzenoh_transports_opened{{{head}}} 1\n")),
            "the node's registry counts its one transport\n{got}"
        );
        assert!(
            !got.contains("\n# TYPE tx_bytes counter\n"),
            "the flat per-session block is not served any more\n{got}"
        );
    }
    #[cfg(not(feature = "transport-stats"))]
    assert_eq!(
        got,
        build_info.clone() + "# EOF\n",
        "no counters, so the build-info block stands alone before the terminator"
    );
    // R2414 — the document ends at its terminator, in EVERY build. Asserted
    // outside the feature arms on purpose: the `transport-stats` arm above only
    // checks that counters are present, and counters emitted AFTER `# EOF` would
    // satisfy it while producing an invalid OpenMetrics document.
    assert!(
        got.ends_with("# EOF\n"),
        "the OpenMetrics document ends at `# EOF`\n{got}"
    );
    // R2414 — the pin's own METRICS_ENCODING: `application/openmetrics-text`
    // (predefined id 15 -> wz packed_id 31 with the schema bit set) carrying the
    // remainder as schema. This used to be text/plain (id 4 -> packed 8), which
    // is what a real zenoh node would NOT have sent. A build that compresses the leg
    // (`metrics-gzip`) appends the content encoding, as upstream does.
    #[cfg(not(feature = "metrics-gzip"))]
    let schema = String::from(" version=1.0.0; charset=utf-8");
    #[cfg(feature = "metrics-gzip")]
    let schema = format!(
        " version=1.0.0; charset=utf-8{}",
        wz_admin::content_encoding::GZIP_SUFFIX
    );
    assert_eq!(encoding, Some((31, Some(schema))));
}

#[cfg(all(feature = "query-get", feature = "adminspace-metrics"))]
#[test]
fn declare_adminspace_wildcard_get_fires_local_data_and_metrics() {
    // A @/<zid>/<whatami>/** wildcard GET intersects the root key, the `/config`
    // key (R311y40), the metrics key AND `zext/surface` (R2413) -> four replies, the
    // faithful zenoh multi-handler fan-out (adminspace.rs:499-503 fires every
    // handler whose key intersects).
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    let (session, _driver) = build_session();
    let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
    let whatami = session.actions().params.whatami.to_str();
    let wild = format!("@/{zid_hex}/{whatami}/**");
    let root = format!("@/{zid_hex}/{whatami}");
    let config = format!("@/{zid_hex}/{whatami}/config");
    let metrics = format!("@/{zid_hex}/{whatami}/metrics");
    let surface = format!(
        "@/{zid_hex}/{whatami}/{}",
        wz_session_core::wz_root::ADMIN_SURFACE_LEG
    );

    let _admin = session
        .declare_adminspace("0.9.9", Vec::new())
        .expect("adminspace-core ON in this build");

    let replies = Arc::new(Mutex::new(Vec::<String>::new()));
    let r = replies.clone();
    session
        .query(
            &wild,
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                r.lock().unwrap().push(reply.keyexpr.to_string());
            },
            |_| {},
        )
        .expect("query-get ON in this build");

    let keys = replies.lock().unwrap().clone();
    assert!(keys.contains(&root), "local_data reply present: {keys:?}");
    assert!(keys.contains(&config), "config reply present: {keys:?}");
    assert!(keys.contains(&metrics), "metrics reply present: {keys:?}");
    // R2413 (open-debt item 676) — and the surface document, which every
    // adminspace build answers. Asserted POSITIVELY rather than added to the
    // filter below: a consumer's first act is this wildcard GET, and the leg
    // that tells it what the other keys are is the one whose absence would be
    // least visible.
    assert!(
        keys.contains(&surface),
        "zext/surface reply present: {keys:?}"
    );

    // R311y630 — the FAN-OUT is stated as a shape rather than as the literal
    // `3` that stood here, because that literal was right for every feature
    // combination CI runs and WRONG for `--all-features`, which no lane runs:
    // `adminspace-plugins-handlers` registers one `@/<zid>/<whatami>/plugins/<id>`
    // key per STARTED plugin, and a build with the storage manager compiled in
    // starts one, so the wildcard intersects four keys there.
    //
    // Stronger than the literal rather than weaker: it still catches a handler
    // that stopped firing (the three assertions above), it still catches a
    // DUPLICATE reply, and it additionally catches a key nobody expected —
    // which the literal count could only report as an unexplained number.
    let plugin_prefix = format!("@/{zid_hex}/{whatami}/plugins/");
    // The fixture is a peer, whose hat holds the graph of its `north` region: a
    // build that answers the link-state legs answers that one too.
    let linkstate = format!("@/{zid_hex}/{whatami}/linkstate/north");
    #[cfg(feature = "adminspace-router-linkstate")]
    assert!(
        keys.contains(&linkstate),
        "a peer's linkstate/north reply present: {keys:?}"
    );
    let unexpected: Vec<&String> = keys
        .iter()
        .filter(|k| {
            ![&root, &config, &metrics, &surface, &linkstate].contains(k)
                && !k.starts_with(&plugin_prefix)
        })
        .collect();
    assert!(
        unexpected.is_empty(),
        "the wildcard fired a handler this test does not describe: {unexpected:?}"
    );
    let mut sorted = keys.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        keys.len(),
        "every intersecting handler replies exactly once: {keys:?}"
    );
}

/// R2413 (open-debt item 676) — the surface document arrives over the REAL query
/// path, as JSON, describing keys that are answerable on this same node.
///
/// The unit gate in `wz-session-core` proves the manifest agrees with the
/// answerer; it cannot prove the leg survives the session's queryable wiring, the
/// encoding hint's trip through the reply builder, or that the keys it names are
/// the keys this session actually serves. The consumer that filed item 676 said
/// explicitly that it had never received a live adminspace reply and that its
/// encoding claims came from reading this tree's tests — so the claim this
/// document makes is pinned against BYTES OFF THE QUERY PATH, not against the
/// emitter that produced them.
#[cfg(all(feature = "query-get", feature = "adminspace-core"))]
#[test]
fn declare_adminspace_surface_document_arrives_over_the_query_path() {
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    let (session, _driver) = build_session();
    let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
    let whatami = session.actions().params.whatami.to_str();
    let surface = format!(
        "@/{zid_hex}/{whatami}/{}",
        wz_session_core::wz_root::ADMIN_SURFACE_LEG
    );

    let _admin = session
        .declare_adminspace("0.9.9", Vec::new())
        .expect("adminspace-core ON in this build");

    let body = Arc::new(Mutex::new(Option::<Vec<u8>>::None));
    let enc = Arc::new(Mutex::new(Option::<(u32, Option<String>)>::None));
    let b = body.clone();
    let e = enc.clone();
    session
        .query(
            &surface,
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                *b.lock().unwrap() = Some(reply.payload.to_vec());
                *e.lock().unwrap() = reply.encoding.map(|(id, s)| {
                    (
                        id,
                        s.map(|s| String::from_utf8_lossy(&s.as_cow()).into_owned()),
                    )
                });
            },
            |_| {},
        )
        .expect("query-get ON in this build");

    let got = String::from_utf8(
        body.lock()
            .unwrap()
            .clone()
            .expect("the surface leg replied"),
    )
    .expect("the surface document is UTF-8");
    // application/json = zenoh encoding id 5 -> wz packed_id 10 (id << 1), no
    // schema. The consumer reads this to know the body is JSON before parsing it.
    assert_eq!(*enc.lock().unwrap(), Some((10, None)));

    let doc: serde_json::Value = serde_json::from_str(&got).expect("the surface document is JSON");
    // R2637 — 1 -> 2. `sessions[].weight` left `unspoken` and became a real
    // value, so a consumer that parsed revision 1 (and therefore knew that field
    // was permanently `null`) would misread this document. That is exactly the
    // condition the revision exists to signal.
    // §5.23 `adminspace-core` — 2 -> 3, for the same reason: `metadata` left
    // `unspoken` and is now the node config's value.
    assert_eq!(
        doc["revision"], 3,
        "the document declares its contract: {got}"
    );

    // The document must name its OWN key, and the root key, with the concrete zid
    // of THIS node — a manifest carrying a template would hand the consumer a key
    // it has to build, which is the step this document exists to remove.
    let legs = doc["legs"].as_array().expect("legs is an array");
    let named: Vec<&str> = legs.iter().map(|l| l["key"].as_str().unwrap()).collect();
    assert!(
        named.contains(&surface.as_str()),
        "the surface leg names itself: {named:?}"
    );
    assert!(
        named.contains(&format!("@/{zid_hex}/{whatami}").as_str()),
        "the surface leg names local_data: {named:?}"
    );
    // Every declared leg carries both other axes, and `unspoken` is present even
    // when empty — a consumer must not have to tell "no silences" from "this build
    // does not answer the question".
    for leg in legs {
        assert!(
            leg["encoding"].is_string() && leg["cardinality"].is_string(),
            "every leg row carries an encoding and a cardinality: {leg}"
        );
    }
    assert!(
        doc["unspoken"].is_array(),
        "`unspoken` is always present: {got}"
    );
}

#[cfg(all(feature = "query-get", feature = "adminspace-read"))]
#[test]
fn declare_adminspace_read_false_denies_get_with_final_only() {
    // §5.23 adminspace-read: with permissions.read=false the admin queryable
    // answers NOTHING — the querier receives only the terminating Final, the wz
    // mirror of zenoh's bare ResponseFinal on a read-permission deny
    // (adminspace.rs:457-467).
    use wz_admin::adminspace::AdminSpacePermissions;
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    let (session, _driver) = build_session();
    let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
    let whatami = session.actions().params.whatami.to_str();
    let root = format!("@/{zid_hex}/{whatami}");

    let _admin = session
        .declare_adminspace_with_permissions(
            "0.9.9",
            Vec::new(),
            AdminSpacePermissions {
                read: false,
                ..Default::default()
            },
        )
        .expect("adminspace-core ON in this build");

    let replies = Arc::new(AtomicUsize::new(0));
    let finals = Arc::new(AtomicUsize::new(0));
    let r = replies.clone();
    let f = finals.clone();
    session
        .query(
            &root,
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-get ON in this build");

    assert_eq!(
        replies.load(Ordering::SeqCst),
        0,
        "read=false denies the admin GET (no local_data, no metrics)"
    );
    assert_eq!(
        finals.load(Ordering::SeqCst),
        1,
        "the terminating Final still fires on a denied GET"
    );
}

#[cfg(all(feature = "query-get", feature = "adminspace-read"))]
#[test]
fn declare_adminspace_live_permit_source_flips_the_gate_at_runtime() {
    // §5.23 adminspace-read LIVE permit: the gate is re-read on EVERY GET, so a
    // permit change takes effect on the next request against the SAME queryable.
    //
    // This is the divergence the atom recorded: wz resolved the permit once at
    // declare time and captured it in the handler closure, where zenoh takes the
    // runtime-config lock inside its admin `send_request` and re-reads
    // `conf.adminspace.permissions().read` per request
    // (`net/runtime/adminspace.rs:456-457`) — which is why a runtime config change,
    // including one performed by upstream's own admin `config/**` PUT, flips
    // upstream's gate and could not flip wz's.
    //
    // BOTH directions are driven on one queryable. A grant->deny-only assertion
    // would pass against a handler that had simply been rebuilt with a new constant,
    // and would say nothing about deny->grant; the three phases pin that the SOURCE
    // is what decides, not the declare call.
    use wz_admin::adminspace::AdminSpacePermissions;
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    let (session, _driver) = build_session();
    let zid_hex = zid_to_zenoh_hex(&session.actions().params.zid);
    let whatami = session.actions().params.whatami.to_str();
    let root = format!("@/{zid_hex}/{whatami}");

    // The live permit cell — the test's stand-in for the shared `WzConfig` a
    // production host holds (`WzConfig::admin_permissions`).
    let permits = Arc::new(Mutex::new(AdminSpacePermissions::default()));
    let source = permits.clone();
    let _admin = session
        .declare_adminspace_with_permissions_source("0.9.9", Vec::new(), move || {
            *source.lock().unwrap()
        })
        .expect("adminspace-core ON in this build");

    // One GET, returning (replies, finals) — the same loopback probe three times.
    let get = || {
        let replies = Arc::new(AtomicUsize::new(0));
        let finals = Arc::new(AtomicUsize::new(0));
        let r = replies.clone();
        let f = finals.clone();
        session
            .query(
                &root,
                QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
                move |_| {
                    r.fetch_add(1, Ordering::SeqCst);
                },
                move |_| {
                    f.fetch_add(1, Ordering::SeqCst);
                },
            )
            .expect("query-get ON in this build");
        (
            replies.load(Ordering::SeqCst),
            finals.load(Ordering::SeqCst),
        )
    };

    // Phase 1 — the default permit (zenoh `PermissionsConf` read=true) serves.
    assert_eq!(get(), (1, 1), "default read=true serves the admin GET");

    // Phase 2 — revoke at runtime. No re-declare: the SAME queryable, same handler.
    permits.lock().unwrap().read = false;
    assert_eq!(
        get(),
        (0, 1),
        "a runtime revoke denies the very next GET (only the terminating Final)"
    );

    // Phase 3 — re-grant. The gate must open again; a latch that only ever closes
    // would satisfy phases 1-2 and fail here.
    permits.lock().unwrap().read = true;
    assert_eq!(get(), (1, 1), "a runtime re-grant serves again");
}

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn query_locality_remote_alone_skips_local_queryable() {
    // A local Locality::Any queryable does fire on its own
    // session's Remote-only query? NO — the loopback branch is
    // gated on opts.allowed_destination.allows_local(); Remote
    // sets that to false. Mirrors the publish-side
    // publish_locality_remote_fires_wire_only invariant for the
    // queryable side.
    let (session, driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", move |_q, responder| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
                let _ = responder.send(AnswerParts::put(b"22.5"));
            })
            .expect("no quota is stated on this table")
    });

    let reply_count = Arc::new(AtomicUsize::new(0));
    let r = reply_count.clone();
    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::Remote),
            move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(
        fired.load(Ordering::SeqCst),
        0,
        "Remote query does NOT trigger local queryable through the loopback branch"
    );
    assert_eq!(reply_count.load(Ordering::SeqCst), 0);
    assert_eq!(driver.frame_count(), 1, "wire branch sent");
}

#[test]
fn alloc_next_request_id_increments_and_starts_at_zero() {
    let (actions, _driver) = recording_actions();
    assert_eq!(actions.alloc_next_request_id(), 0);
    assert_eq!(actions.alloc_next_request_id(), 1);
    assert_eq!(actions.alloc_next_request_id(), 2);
}

// ── R240 wire-side QueryOptions propagation ──

#[cfg(all(
    feature = "query-attachment",
    feature = "query-consolidation",
    feature = "query-get",
    feature = "query-target",
    feature = "query-timeout"
))]
#[cfg(feature = "query-attachment")]
#[test]
fn query_options_query_metadata_extracts_wire_fields() {
    use crate::sample::EncodingHint;
    // R240 — QueryOptions::query_metadata must surface the
    // wire-propagatable subset (target / consolidation /
    // attachment / timeout_ms). R311y250 — payload / encoding now
    // thread too: they collapse into the single QueryMetadata::value
    // wire unit (encoding, payload) that build_request_query_with_meta
    // stamps onto RequestQueryBuilder::query_value (the Q_B / Q_E value
    // ext 0x03; codec landed R311y248). The population is ungated so
    // this (no-query-value gate) test still observes the collapse.
    let opts = QueryOptions::get()
        .with_target(QueryTarget::AllComplete)
        .with_consolidation(ConsolidationMode::Monotonic)
        .with_attachment(b"q-att".to_vec())
        .with_timeout_ms(5_000)
        .with_payload(b"q-value-payload".to_vec())
        .with_encoding(EncodingHint {
            packed_id: 1,
            schema: None,
        });
    let meta = opts.query_metadata();
    assert_eq!(meta.target, Some(QueryTarget::AllComplete));
    assert_eq!(meta.consolidation, Some(ConsolidationMode::Monotonic));
    assert_eq!(meta.attachment.as_deref(), Some(&b"q-att"[..]));
    assert_eq!(meta.timeout_ms, 5_000);
    assert_eq!(
        meta.value,
        Some((
            EncodingHint {
                packed_id: 1,
                schema: None,
            },
            b"q-value-payload".to_vec(),
        )),
        "payload + encoding collapse into the QueryMetadata::value unit",
    );
}

/// R311y551 — the other half of the request-QoS seam: `QueryOptions` ->
/// `query_metadata()` -> the Request bytes. `wz-capi-c`'s
/// `a_get_options_qos_trio_reaches_the_query_options_and_the_wire` and
/// `wz-capi-pico`'s twin both end at `QueryOptions.qos`, which is where this
/// picks up, so the two ABIs' option structs are joined to the wire without a
/// gap.
///
/// Three separate claims, because they fail independently:
/// (1) the three per-field setters MERGE rather than overwrite — a
/// `with_express` that reset the byte would silently discard the priority set
/// one line earlier, and a test that set only one field could never see it;
/// (2) the merged byte survives `query_metadata()`;
/// (3) it reaches the wire identically to a hand-built builder chain.
#[cfg(all(feature = "query-get", feature = "codec-request"))]
#[test]
fn query_options_qos_reaches_the_request_wire() {
    use wz_codecs_test_support::TestWire;
    use wz_session_core::qos::{CongestionControl, Priority};

    let opts = QueryOptions::get()
        .with_priority(Priority::InteractiveHigh)
        .with_congestion_control(CongestionControl::Block)
        .with_express(true);

    // (1) All three survive each other.
    let qos = opts.qos.expect("the setters populate the slot");
    assert_eq!(qos.priority(), Priority::InteractiveHigh, "priority merged");
    assert_eq!(
        qos.congestion(),
        CongestionControl::Block,
        "congestion merged"
    );
    assert!(qos.is_express(), "express merged");

    // (2) The byte survives the metadata derivation.
    let meta = opts.query_metadata();
    assert_eq!(meta.qos, Some(qos), "query_metadata carries the QoS byte");

    // (3) And it lands on the wire where a direct builder chain puts it.
    let wire = wz_session_core::request_build::build_request_query_with_meta(
        7,
        wz_session_core::wire_key::WireKey::literal("q/qos").expect("a literal key"),
        &meta,
        wz_session_core::policy::QueryForm::of(&wz_session_core::policy::SessionPolicy::defaults()),
    )
    .expect("request build")
    .wire();
    let expected = wz_session_core::request_build::build_request_query_with_meta(
        7,
        wz_session_core::wire_key::WireKey::literal("q/qos").expect("a literal key"),
        &wz_session_core::metadata::QueryMetadata {
            qos: Some(qos),
            ..meta.clone()
        },
        wz_session_core::policy::QueryForm::of(&wz_session_core::policy::SessionPolicy::defaults()),
    )
    .expect("reference build")
    .wire();
    assert_eq!(wire, expected);

    // The reference arm above shares `meta`, so it cannot discriminate on its
    // own — assert the QoS ext is actually PRESENT by diffing against the same
    // query with the slot cleared. Without this the equality would hold on a
    // build that dropped the QoS everywhere.
    let without = wz_session_core::request_build::build_request_query_with_meta(
        7,
        wz_session_core::wire_key::WireKey::literal("q/qos").expect("a literal key"),
        &wz_session_core::metadata::QueryMetadata {
            qos: None,
            ..meta.clone()
        },
        wz_session_core::policy::QueryForm::of(&wz_session_core::policy::SessionPolicy::defaults()),
    )
    .expect("no-qos build")
    .wire();
    assert_ne!(
        wire, without,
        "the QoS byte must CHANGE the Request bytes; equality here would mean \
         the slot never reached the encoder and claim (3) proved nothing",
    );
}

// The metadata of default options is build-dependent: the request QoS is stated in every build,
// as a query that states none is asked at its dialect's request default; with `query-timeout` ON
// the timeout resolves to `DEFAULT_QUERY_TIMEOUT_MS` (matching pico/zenoh, neither of which has
// an empty-timeout default) and is stated too. Two lanes, two tests, so the assertion matches the
// build it runs on.
#[cfg(all(feature = "query-get", not(feature = "query-timeout")))]
#[test]
fn query_options_default_query_metadata_states_the_request_qos_alone() {
    let opts = QueryOptions::default();
    let meta = opts.query_metadata();
    assert_eq!(meta.qos, Some(opts.effective_qos()), "the request QoS");
    assert!(
        wz_session_core::metadata::QueryMetadata { qos: None, ..meta }.is_empty(),
        "with query-timeout OFF, default options state nothing else"
    );
}

#[cfg(all(feature = "query-get", feature = "query-timeout"))]
#[test]
fn query_options_default_query_metadata_carries_default_timeout() {
    let meta = QueryOptions::default().query_metadata();
    assert_eq!(
        meta.timeout_ms, DEFAULT_QUERY_TIMEOUT_MS,
        "default options resolve the 0 sentinel to the platform default timeout"
    );
    assert!(
        !meta.is_empty(),
        "a default query now carries the timeout ext, so the metadata is non-empty"
    );
}

/// With `query-timeout` OFF a default query states the request QoS and nothing else: its Request
/// is the one built from metadata holding the defaults the query resolves, the request QoS among
/// them. The CONTROL is the request QoS itself, which is not the wire's default and so is carried.
/// Turned red by a default query that leaves the request QoS off, or one that states more.
#[cfg(all(feature = "query-get", not(feature = "query-timeout")))]
#[test]
fn query_wire_branch_default_states_the_request_qos_alone() {
    let (session, driver) = build_session();
    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::Remote),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    assert_ne!(
        QueryOptions::get().effective_qos(),
        wz_session_core::sample::QosLevel::DEFAULT,
        "CONTROL: the request QoS is one the wire carries"
    );
    let standalone_bytes = expected_query_request_bytes(
        0,
        Some("home/temp"),
        wz_session_core::metadata::QueryMetadata::default(),
    );
    let frame = driver.frame_bytes(0);
    assert!(
        frame
            .windows(standalone_bytes.len())
            .any(|w| w == standalone_bytes),
        "a default query's Request states the request QoS and nothing else"
    );
}

/// The frame a default query of the link's peer sends, from a session built as every test's is
/// (`build_session`): what a query whose knob the build does not carry must send, since the knob
/// must not reach the wire.
#[cfg(all(feature = "query-get", not(feature = "query-timeout")))]
fn default_query_frame() -> Vec<u8> {
    let (session, driver) = build_session();
    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::Remote),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    driver.frame_bytes(0)
}

// R311y326 — with query-timeout ON, a default query resolves the 0 sentinel to
// DEFAULT_QUERY_TIMEOUT_MS and carries the timeout ext, matching pico's z_get
// (which rewrites 0->default before encoding) and zenoh (which always emits
// ext_timeout). Two independent build_session() instances seed identically from
// fixture_session_init_params, so a default query and an explicit
// with_timeout_ms(DEFAULT) query produce byte-identical frames; both differ from
// the bare no-ext baseline.
#[cfg(all(feature = "query-get", feature = "query-timeout"))]
#[test]
fn query_wire_branch_default_carries_the_default_timeout_ext() {
    let (session, driver) = build_session();
    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::Remote),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    let default_frame = driver.frame_bytes(0);

    let (session2, driver2) = build_session();
    session2
        .query(
            "home/temp",
            QueryOptions::get()
                .with_allowed_destination(Locality::Remote)
                .with_timeout_ms(DEFAULT_QUERY_TIMEOUT_MS),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    let explicit_frame = driver2.frame_bytes(0);

    assert_eq!(
        default_frame, explicit_frame,
        "a default query must resolve to exactly the platform default timeout on the wire"
    );

    // And it must NOT be the bare no-ext frame — the ext is genuinely present.
    let (actions3, driver3) = recording_actions();
    let rid = actions3.alloc_next_request_id();
    actions3
        .send_request_query(rid, 0, Some("home/temp"))
        .unwrap();
    let bare = driver3.frame_bytes(0);
    assert_ne!(
        default_frame, bare,
        "a default query on a query-timeout build must carry the timeout ext, not the bare frame"
    );
}

// R311y326 — expected Request bytes for a Session::query wire assertion, with
// the default-timeout resolution mirrored. A query now resolves `timeout_ms == 0`
// to `DEFAULT_QUERY_TIMEOUT_MS` (matching pico/zenoh), so the single-knob
// convenience builders (which carry no timeout) no longer appear verbatim in the
// recorded frame — the trailing timeout ext lengthens the request and flips the
// preceding ext's continuation bit. Build the expected via
// `build_request_query_with_meta` carrying the knob under test AND the effective
// timeout, so it matches on query-timeout ON (ext present) and OFF (ext absent).
// The request QoS is back-filled in every build: a query that states none is asked
// at its dialect's request default, which blocks and so is carried on the wire.
#[cfg(all(test, feature = "query-get"))]
fn expected_query_request_bytes(
    mapping_id: wz_session_core::wire_id::ExprId,
    keyexpr: Option<&str>,
    meta: wz_session_core::metadata::QueryMetadata,
) -> Vec<u8> {
    expected_query_request_bytes_in(
        wz_session_core::policy::QueryForm::of(&fixture_session_init_params().policy),
        mapping_id,
        keyexpr,
        meta,
    )
}

/// [`expected_query_request_bytes`] written in `form`, the form of the session that asks.
#[cfg(all(test, feature = "query-get"))]
fn expected_query_request_bytes_in(
    form: wz_session_core::policy::QueryForm,
    mapping_id: wz_session_core::wire_id::ExprId,
    keyexpr: Option<&str>,
    mut meta: wz_session_core::metadata::QueryMetadata,
) -> Vec<u8> {
    #[cfg(feature = "query-timeout")]
    if meta.timeout_ms == 0 {
        meta.timeout_ms = DEFAULT_QUERY_TIMEOUT_MS;
    }
    if meta.qos.is_none() {
        meta.qos = Some(QueryOptions::get().effective_qos());
    }
    // R311y837 — the consolidation is the SECOND resolved default this helper
    // back-fills, and it is here for the reason the timeout is: `Session::query`
    // now TRANSMITS the mode it resolves (zenoh's `Auto -> Latest`,
    // `api/session.rs:2316`), so a bare builder carrying no mode stopped
    // producing the bytes the query path emits. Every caller's load-bearing
    // claim — "my knob reached the wire" — is unchanged; only the envelope it
    // sits in grew, exactly as it grew when the timeout ext landed.
    //
    // Resolved through the production SSOT and from the SAME `parameters` the
    // outbound Query carries, so the `_time` carve-out is honoured without this
    // helper restating a rule that lives in one place.
    #[cfg(feature = "query-consolidation")]
    if meta.consolidation.is_none() {
        let params = meta
            .parameters
            .as_deref()
            .and_then(|bytes| core::str::from_utf8(bytes).ok())
            .unwrap_or("");
        meta.consolidation =
            Some(wz_session_core::query_mode::ConsolidationMode::resolve_auto(None, params));
    }
    wz_session_core::request_build::build_request_query_with_meta(
        0,
        wz_session_core::wire_key::WireKey::from_parts(mapping_id, keyexpr).expect("a key"),
        &meta,
        form,
    )
    .unwrap()
    .try_as_borrowed()
    .expect("test: <=N exts by construction")
    .encode_to_vec()
}

#[cfg(all(
    feature = "codec-request",
    feature = "query-get",
    feature = "query-target"
))]
#[test]
fn query_wire_branch_with_target_threads_target_through_with_meta() {
    // QueryOptions::with_target lands on the outbound Request via the with-meta path, where the
    // session's `request-target` writes it: carried under `carry`, left out under `omit`.
    use wz_session_core::policy::{QueryForm, RequestTarget};
    for value in [RequestTarget::Omit, RequestTarget::Carry] {
        let mut params = fixture_session_init_params();
        if params.policy.select_request_target(value).is_err() {
            continue;
        }
        let form = QueryForm::of(&params.policy);
        let (actions, driver) = recording_actions_with_params(params);
        let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
        let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
        session
            .query(
                "home/temp",
                QueryOptions::get()
                    .with_allowed_destination(Locality::Remote)
                    .with_target(QueryTarget::AllComplete),
                |_| {},
                |_| {},
            )
            .expect("query-get feature is ON in this test build");
        let meta = wz_session_core::metadata::QueryMetadata {
            target: Some(QueryTarget::AllComplete),
            ..Default::default()
        };
        let written = expected_query_request_bytes_in(form, 0, Some("home/temp"), meta.clone());
        let other = QueryForm {
            target: match value {
                RequestTarget::Omit => RequestTarget::Carry,
                RequestTarget::Carry => RequestTarget::Omit,
            },
            ..form
        };
        let not_written = expected_query_request_bytes_in(other, 0, Some("home/temp"), meta);
        assert_eq!(form.carries_target(), value == RequestTarget::Carry);
        assert!(
            written.len() != not_written.len(),
            "{value:?}: the target is one extension"
        );
        let frame = driver.frame_bytes(0);
        assert!(
            frame.windows(written.len()).any(|w| w == written),
            "{value:?}: the frame holds the Request its session's form writes"
        );
        assert!(
            !frame.windows(not_written.len()).any(|w| w == not_written),
            "{value:?}: and not the one the other form writes"
        );
    }
}

#[cfg(all(feature = "query-get", feature = "query-attachment"))]
#[test]
fn query_wire_branch_with_attachment_threads_attachment_through_with_meta() {
    let (session, driver) = build_session();
    session
        .query(
            "home/temp",
            QueryOptions::get()
                .with_allowed_destination(Locality::Remote)
                .with_attachment(b"q-att".to_vec()),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    let standalone_bytes = expected_query_request_bytes(
        0,
        Some("home/temp"),
        wz_session_core::metadata::QueryMetadata {
            attachment: Some(b"q-att".to_vec()),
            ..Default::default()
        },
    );
    let frame = driver.frame_bytes(0);
    assert!(
        frame
            .windows(standalone_bytes.len())
            .any(|w| w == standalone_bytes),
        "wire frame must contain with-attachment Request bytes"
    );
}

#[cfg(all(
    feature = "codec-request",
    feature = "query-consolidation",
    feature = "query-get"
))]
#[test]
fn query_wire_branch_with_consolidation_threads_consolidation_through_with_meta() {
    let (session, driver) = build_session();
    session
        .query(
            "home/temp",
            QueryOptions::get()
                .with_allowed_destination(Locality::Remote)
                .with_consolidation(ConsolidationMode::Latest),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    let standalone_bytes = expected_query_request_bytes(
        0,
        Some("home/temp"),
        wz_session_core::metadata::QueryMetadata {
            consolidation: Some(ConsolidationMode::Latest),
            ..Default::default()
        },
    );
    let frame = driver.frame_bytes(0);
    assert!(
        frame
            .windows(standalone_bytes.len())
            .any(|w| w == standalone_bytes),
        "wire frame must contain with-consolidation Request bytes"
    );
}

/// R311y837 — the UNNAMED get now puts zenoh's resolved `Latest` ON THE WIRE,
/// where until this round it put nothing at all.
///
/// The expectation is built with the mode NAMED LITERALLY rather than through
/// the helper's back-fill, which is what keeps the assertion from being
/// circular: `expected_query_request_bytes` resolves an absent mode the same way
/// production does, so a version of this test that passed `Default::default()`
/// would agree with production no matter which mode either of them chose.
///
/// The value is anchored outside this crate. `Latest` is what a stock zenohd was
/// MEASURED writing for a get that names no mode
/// (`wz-integration-tests/tests/query_consolidation_wire_byte_divergence.rs`,
/// which relays that byte off a real router's wire); this test is the unit-level
/// sentry for the same fact, so a refactor reds here without needing a zenohd.
#[cfg(all(
    feature = "codec-request",
    feature = "query-consolidation",
    feature = "query-get"
))]
#[test]
fn query_wire_branch_default_transmits_the_resolved_latest_mode() {
    let (session, driver) = build_session();
    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::Remote),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    let standalone_bytes = expected_query_request_bytes(
        0,
        Some("home/temp"),
        wz_session_core::metadata::QueryMetadata {
            consolidation: Some(ConsolidationMode::Latest),
            ..Default::default()
        },
    );
    let frame = driver.frame_bytes(0);
    assert!(
        frame
            .windows(standalone_bytes.len())
            .any(|w| w == standalone_bytes),
        "a get naming no mode must transmit the RESOLVED Latest, as zenoh does \
         (`api/session.rs:2316`); wz elided this field until R311y837"
    );
}

/// R311y837 — the `_time` carve-out reaches THE WIRE, not just the local sink.
///
/// R311y836 gave the carve-out a unit and an e2e, both about what the getter
/// consolidates LOCALLY, because the mode was not transmitted at all. Now that
/// it is, "an unnamed get under a `_time` range resolves to None" is a claim
/// about a byte a peer reads, and this is the test that says so. Mode named
/// literally, for the anti-circularity reason its sibling above states.
#[cfg(all(
    feature = "codec-request",
    feature = "query-consolidation",
    feature = "query-get",
    feature = "query-selector-parameters"
))]
#[test]
fn query_wire_branch_time_range_transmits_none_rather_than_latest() {
    let (session, driver) = build_session();
    session
        .query(
            "home/temp",
            QueryOptions::get()
                .with_allowed_destination(Locality::Remote)
                .with_parameters(b"_time=[now(-1h)..now()]".to_vec()),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    let standalone_bytes = expected_query_request_bytes(
        0,
        Some("home/temp"),
        wz_session_core::metadata::QueryMetadata {
            consolidation: Some(ConsolidationMode::None),
            parameters: Some(b"_time=[now(-1h)..now()]".to_vec()),
            ..Default::default()
        },
    );
    let frame = driver.frame_bytes(0);
    assert!(
        frame
            .windows(standalone_bytes.len())
            .any(|w| w == standalone_bytes),
        "a get carrying a `_time` range must transmit None, not Latest — both \
         upstreams key the carve-out on the parameter's PRESENCE"
    );
}

/// R311hu — NEG / isolation coverage for the query send-side
/// metadata gate, the symmetric analog of the pubsub C1d
/// metadata-OFF lane. A subset that composes `query-get` WITHOUT
/// `query-target` (the C1j `zget-reply-only` subset) cfg's out the
/// POS `..._threads_target_through_with_meta` test above, so nothing
/// otherwise proves `QueryOptions::with_target` actually elides. This
/// guard pins the signature-stable no-op (R311o): with the feature
/// off, calling `with_target` must leave the outbound frame
/// byte-identical to a default query's frame (no Q_T flag /
/// target ext on the wire). A regression that silently un-gated the
/// setter — making the field always-on — would break this parity.
// `not(query-timeout)` keeps this guard in the subsets it was written for. Its
// frame is held to a default query's (`default_query_frame`), built the same
// way, so it holds whatever every query resolves (the request QoS among it).
#[cfg(all(
    feature = "query-get",
    not(feature = "query-target"),
    not(feature = "query-timeout")
))]
#[test]
fn query_with_target_is_silent_noop_when_query_target_feature_disabled() {
    let (session, driver) = build_session();
    session
        .query(
            "home/temp",
            QueryOptions::get()
                .with_allowed_destination(Locality::Remote)
                .with_target(QueryTarget::AllComplete),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    let session_frame = driver.frame_bytes(0);

    // Baseline: a default query's frame, which carries no knob.
    let baseline = default_query_frame();

    assert_eq!(
        session_frame, baseline,
        "with query-target OFF, with_target() must be a no-op: the wire \
             frame must equal a default query's (no Q_T on the wire)"
    );
}

/// R311y317 — the guard above pins the SETTER; this one pins the FIELD.
/// `QueryOptions.target` is a `pub` field, and `#[non_exhaustive]` blocks
/// only struct-literal construction, not assignment onto a
/// `QueryOptions::get()` value — so an external caller reaches the same slot
/// without ever calling the gated `with_target`. Every downstream hop is
/// ungated: `query_metadata()` copies the field, and session-core's
/// `build_request_query_with_meta` threads it through `request_target`
/// (session-core cannot gate it — `query-target` is not one of its features,
/// unlike query-value / -source-info / -attachment / -selector-parameters,
/// whose threading IS cfg-gated there).
///
/// So the runtime layer is the LAST hop that knows this feature exists, and
/// the wire is the consequence: this is the emit-path shape R311y315 closed
/// for `QueryResponder::send_err`, not the read-surface shape R311y316 ruled
/// benign for the query's record.
// `not(query-timeout)`: the subsets of the sibling silent-noop guard above, and
// the same baseline.
#[cfg(all(
    feature = "query-get",
    not(feature = "query-target"),
    not(feature = "query-timeout")
))]
#[test]
fn query_target_pub_field_cannot_bypass_the_query_target_gate() {
    let (session, driver) = build_session();
    let mut opts = QueryOptions::get().with_allowed_destination(Locality::Remote);
    // NOT with_target() — the gated setter is deliberately not called.
    opts.target = Some(QueryTarget::AllComplete);
    session
        .query("home/temp", opts, |_| {}, |_| {})
        .expect("query-get feature is ON in this test build");
    let session_frame = driver.frame_bytes(0);

    let baseline = default_query_frame();

    assert_eq!(
        session_frame, baseline,
        "with query-target OFF, assigning the pub `target` field must not \
             reach the wire: no build without the atom may emit Q_T"
    );
}

/// R311y334 — the LOOPBACK twin of the wire guard above. When R311y334 wired
/// `queryable.complete` into the loopback dispatch, the local leg had to read
/// the GATED `effective_target()`, NOT the raw `opts.target` pub field. With
/// `query-target` OFF a pub-field write of `Some(AllComplete)` (the same
/// R311y317 bypass the wire guard blocks) must NOT re-arm the completeness
/// filter on the local leg: a build that cannot EMIT a target must not SELECT on
/// one either. Both SessionLocal queryables — complete and incomplete — must
/// fire, exactly as with no target. This is the guard that would have caught the
/// review-found bug (loopback fed `opts.target`, skipping the incomplete
/// queryable in a query-target-OFF build).
///
/// R311y336 — HOSTED in Layer C1bk, the feature-gates job's query pub-field row
/// (`ci.yml` -> `run-ci.sh --layer C1bk`), beside the wire twin it mirrors. That
/// subset composes `query-queryable` DIRECTLY and omits `query-target`, and its
/// `--list` SET pin names this guard, so a rename or a cfg elision fails the
/// lane red rather than passing as zero tests. (The pre-y336 text here claimed
/// an `adminspace-core, query-get` "feature-gates row"; that was wrong twice
/// over — the lane it named was Layer C1an, which is local-only and appears in
/// no workflow, and y336 removed that stopgap when C1bk took the guard.)
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    not(feature = "query-target")
))]
#[test]
fn loopback_target_pub_field_cannot_bypass_the_query_target_gate() {
    let (session, _driver) = build_session();
    let complete_hits = Arc::new(AtomicUsize::new(0));
    let incomplete_hits = Arc::new(AtomicUsize::new(0));

    let c = complete_hits.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register_sink(
                "home/temp",
                Locality::SessionLocal,
                /*complete=*/ true,
                wz_session_core::query_sink::BoxedQuerySink::new(move |_q, responder| {
                    c.fetch_add(1, Ordering::SeqCst);
                    let _ = responder.send(AnswerParts::put(b"complete"));
                }),
            )
            .expect("register on the alloc backing never exceeds declared capacity")
    });
    let ic = incomplete_hits.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register_with_locality("home/temp", Locality::SessionLocal, move |_q, responder| {
                ic.fetch_add(1, Ordering::SeqCst);
                let _ = responder.send(AnswerParts::put(b"incomplete"));
            })
            .expect("no quota is stated on this table")
    });

    let mut opts = QueryOptions::get().with_allowed_destination(Locality::SessionLocal);
    // Pub-field bypass — with_target() is a no-op when query-target is OFF, so
    // the raw field is the only injection path, exactly the R311y317 attack.
    opts.target = Some(QueryTarget::AllComplete);
    session
        .query("home/temp", opts, |_| {}, |_| {})
        .expect("query-get feature is ON in this test build");

    // query-target OFF => effective_target() == None => the loopback applies NO
    // completeness filter => BOTH queryables fire, despite the pub-field target.
    assert_eq!(
        complete_hits.load(Ordering::SeqCst),
        1,
        "complete queryable fires on the loopback"
    );
    assert_eq!(
        incomplete_hits.load(Ordering::SeqCst),
        1,
        "incomplete queryable STILL fires: a query-target-OFF build must not \
             select on a pub-field target injected past the gate"
    );
}

/// R311hu — NEG / isolation counterpart for `query-consolidation`
/// (see the `query-target` guard above for the rationale). With the
/// feature off, `QueryOptions::with_consolidation` is a
/// signature-stable no-op: the Q_C flag and its consolidation byte
/// must be absent, so the outbound frame must equal a default
/// query's.
// `not(query-timeout)`: the subsets of the query-target silent-noop guard, and
// the same baseline.
#[cfg(all(
    feature = "query-get",
    not(feature = "query-consolidation"),
    not(feature = "query-timeout")
))]
#[test]
fn query_with_consolidation_is_silent_noop_when_query_consolidation_feature_disabled() {
    let (session, driver) = build_session();
    session
        .query(
            "home/temp",
            QueryOptions::get()
                .with_allowed_destination(Locality::Remote)
                .with_consolidation(ConsolidationMode::Latest),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    let session_frame = driver.frame_bytes(0);

    let baseline = default_query_frame();

    assert_eq!(
        session_frame, baseline,
        "with query-consolidation OFF, with_consolidation() must be a \
             no-op: the wire frame must equal a default query's \
             (no Q_C on the wire)"
    );
}

/// R311hv — NEG / isolation counterpart for `query-timeout` (see the
/// `query-target` guard above for the shared rationale). Unlike
/// target / consolidation, `query-timeout` drives TWO observables off
/// a single gate: the outbound Request-level timeout ext
/// (`send_request_query_with_meta`'s `meta.timeout_ms != 0` branch)
/// AND the local `ReplyRegistry` deadline (`Session::query` computes
/// `deadline_ms` from the same `opts.timeout_ms` the wire branch
/// reads). The single gate is the `with_timeout_ms` setter (R311o,
/// signature-stable): with the feature off it leaves `timeout_ms` at
/// the `0` "never-expire" sentinel, so the `!= 0` wire branch and the
/// `(opts.timeout_ms > 0).then(..)` deadline elide together. Pinning
/// the outbound frame to a default query's therefore
/// guards both effects at once — a regression that silently un-gated
/// the setter would push the field above zero, emitting the timeout
/// ext (this assertion fails) and arming a spurious deadline. No
/// separate sweep harness is needed: the sentinel the wire branch
/// reads is the same one the deadline reads, so one wire-parity
/// assertion is the complete guard.
#[cfg(all(feature = "query-get", not(feature = "query-timeout")))]
#[test]
fn query_with_timeout_ms_is_silent_noop_when_query_timeout_feature_disabled() {
    let (session, driver) = build_session();
    session
        .query(
            "home/temp",
            QueryOptions::get()
                .with_allowed_destination(Locality::Remote)
                .with_timeout_ms(1_000),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    let session_frame = driver.frame_bytes(0);

    // Baseline: a default query's frame, as the target / consolidation guards.
    let baseline = default_query_frame();

    assert_eq!(
        session_frame, baseline,
        "with query-timeout OFF, with_timeout_ms() must be a no-op: the \
             wire frame must equal a default query's (no timeout \
             ext on the wire) and no local deadline is armed"
    );
}

/// R311y317 — field-path twin of the guard above (see
/// `query_target_pub_field_cannot_bypass_the_query_target_gate` for why the
/// setter guard does not cover this): `QueryOptions.timeout_ms` is a `pub`
/// field, so a caller reaches the slot without the gated `with_timeout_ms`.
#[cfg(all(feature = "query-get", not(feature = "query-timeout")))]
#[test]
fn query_timeout_pub_field_cannot_bypass_the_query_timeout_gate() {
    let (session, driver) = build_session();
    let mut opts = QueryOptions::get().with_allowed_destination(Locality::Remote);
    // NOT with_timeout_ms() — the gated setter is deliberately not called.
    opts.timeout_ms = 1_000;
    session
        .query("home/temp", opts, |_| {}, |_| {})
        .expect("query-get feature is ON in this test build");
    let session_frame = driver.frame_bytes(0);

    let baseline = default_query_frame();

    assert_eq!(
        session_frame, baseline,
        "with query-timeout OFF, assigning the pub `timeout_ms` field must \
             not reach the wire: no build without the atom may emit the \
             timeout ext"
    );

    // The SECOND observable, and the reason this atom needs a gated accessor
    // rather than a gate at the wire threading: `Session::query` computes
    // `deadline_ms` straight off `opts.timeout_ms`, never touching
    // `query_metadata()`. A wire-only fix leaves this armed and the assertion
    // above still passes — so the wire check alone cannot guard this atom.
    assert_eq!(
        session.next_reply_deadline_ms(),
        None,
        "with query-timeout OFF, the pub-field write must not arm the local \
             ReplyRegistry deadline either"
    );
}

/// R311y317 — field-path twin for `query-consolidation` (see
/// `query_target_pub_field_cannot_bypass_the_query_target_gate`).
// `not(query-timeout)`: the subsets of the query-target silent-noop guard, and
// the same baseline.
#[cfg(all(
    feature = "query-get",
    not(feature = "query-consolidation"),
    not(feature = "query-timeout")
))]
#[test]
fn query_consolidation_pub_field_cannot_bypass_the_gate() {
    let (session, driver) = build_session();
    let mut opts = QueryOptions::get().with_allowed_destination(Locality::Remote);
    // NOT with_consolidation() — the gated setter is deliberately not called.
    opts.consolidation = Some(ConsolidationMode::Latest);
    session
        .query("home/temp", opts, |_| {}, |_| {})
        .expect("query-get feature is ON in this test build");
    let session_frame = driver.frame_bytes(0);

    let baseline = default_query_frame();

    assert_eq!(
        session_frame, baseline,
        "with query-consolidation OFF, assigning the pub `consolidation` \
             field must not reach the wire: no build without the atom may \
             emit Q_C"
    );
}

#[cfg(all(feature = "query-get", feature = "query-attachment"))]
#[test]
fn query_session_local_with_any_metadata_skips_wire_branch_entirely() {
    // R240 invariance: even with non-empty QueryMetadata, a
    // Locality::SessionLocal query MUST NOT touch the wire. The
    // meta extraction happens regardless but the actions surface
    // is never invoked.
    let (session, driver) = build_session();
    session
        .query(
            "home/temp",
            QueryOptions::get()
                .with_allowed_destination(Locality::SessionLocal)
                .with_target(QueryTarget::All)
                .with_attachment(b"q-att".to_vec())
                .with_timeout_ms(1_000),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    assert_eq!(
        driver.frame_count(),
        0,
        "SessionLocal must skip the wire branch regardless of metadata"
    );
}

// ── R241 query_aliased + query_aliased_auto ──

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn query_aliased_locality_session_local_fires_loopback_only() {
    let (session, driver) = build_session();
    let reply_count = Arc::new(AtomicUsize::new(0));
    let final_count = Arc::new(AtomicUsize::new(0));

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", |_q, responder| {
                let _ = responder.send(AnswerParts::put(b"22.5"));
            })
            .expect("no quota is stated on this table")
    });

    let r = reply_count.clone();
    let f = final_count.clone();
    session
        .query_aliased(
            7,
            None,
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |_reply| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            move |_rid| {
                f.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(reply_count.load(Ordering::SeqCst), 1);
    assert_eq!(final_count.load(Ordering::SeqCst), 1);
    assert_eq!(driver.frame_count(), 0, "SessionLocal skips wire");
}

#[cfg(all(feature = "query-get", feature = "declare-keyexpr"))]
#[test]
fn query_aliased_locality_remote_fires_wire_with_mapping_id() {
    let (session, driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("declared");
    let declared = driver.frame_count();
    session
        .query_aliased(
            7,
            None,
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::Remote),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    assert_eq!(driver.frame_count(), declared + 1, "wire frame emitted");

    // Verify the recorded frame carries the (mapping_id=7, suffix=None) aliased
    // pair. A default query resolves the platform timeout (on a query-timeout
    // build) and the request QoS, so the expected bytes carry both.
    let standalone_bytes =
        expected_query_request_bytes(7, None, wz_session_core::metadata::QueryMetadata::default());
    let frame = driver.frame_bytes(declared);
    assert!(
        frame
            .windows(standalone_bytes.len())
            .any(|w| w == standalone_bytes),
        "wire frame must encode the (mapping_id=7, suffix=None) aliased pair"
    );
}

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn query_aliased_locality_any_fires_both_branches() {
    let (session, driver) = build_session();
    let reply_count = Arc::new(AtomicUsize::new(0));
    let final_count = Arc::new(AtomicUsize::new(0));
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", |_q, responder| {
                let _ = responder.send(AnswerParts::put(b"22.5"));
            })
            .expect("no quota is stated on this table")
    });

    let r = reply_count.clone();
    let f = final_count.clone();
    session
        .query_aliased(
            7,
            None,
            "home/temp",
            get_opts_in_arrival_order(),
            // Any
            move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(reply_count.load(Ordering::SeqCst), 1, "loopback fires");
    assert_eq!(
        final_count.load(Ordering::SeqCst),
        0,
        "Any expects 2 finals; only loopback final has fired so far"
    );
    assert_eq!(driver.frame_count(), 1, "wire branch also fires");
}

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn query_aliased_inline_suffix_passes_through_to_wire_and_loopback() {
    let (session, driver) = build_session();
    let captured: Arc<Mutex<Option<InboundReply>>> = Arc::new(Mutex::new(None));
    let cap_cb = captured.clone();

    // Local queryable matches the COMPOSITE literal (the
    // loopback path uses loopback_keyexpr verbatim).
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp/kitchen", |_q, responder| {
                let _ = responder.send(AnswerParts::put(b"21.0"));
            })
            .expect("no quota is stated on this table")
    });

    session
        .query_aliased(
            7,
            Some("/kitchen"),
            "home/temp/kitchen",
            get_opts_in_arrival_order(),
            move |reply| {
                *cap_cb.lock().unwrap() = Some(InboundReply::from_record(reply));
            },
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    let got = captured
        .lock()
        .unwrap()
        .clone()
        .expect("loopback reply fired");
    assert_eq!(got.keyexpr_literal, "home/temp/kitchen");
    assert_eq!(driver.frame_count(), 1, "the wire branch sent one request");
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "query-get",
    feature = "query-queryable"
))]
#[test]
fn query_aliased_auto_resolves_loopback_from_outbound_mapping_table() {
    let (session, driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");

    let captured: Arc<Mutex<Option<InboundReply>>> = Arc::new(Mutex::new(None));
    let cap_cb = captured.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", |_q, responder| {
                let _ = responder.send(AnswerParts::put(b"22.5"));
            })
            .expect("no quota is stated on this table")
    });

    let handle = session
        .query_aliased_auto(
            7,
            None,
            get_opts_in_arrival_order(),
            move |reply| {
                *cap_cb.lock().unwrap() = Some(InboundReply::from_record(reply));
            },
            |_| {},
        )
        .expect("declared mapping resolves");

    assert_eq!(handle.rid(), 0, "first auto-resolved query gets rid=0");
    let got = captured
        .lock()
        .unwrap()
        .clone()
        .expect("loopback reply fired");
    assert_eq!(got.keyexpr_literal, "home/temp");
    // 2 wire frames: one DeclKexpr, one Request(Query).
    assert_eq!(driver.frame_count(), 2);
}

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn query_aliased_auto_unknown_mapping_returns_err_and_skips_both_branches() {
    let (session, driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", move |_q, _r| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table")
    });

    let err = session.query_aliased_auto(99, None, QueryOptions::get(), |_| {}, |_| {});
    assert_eq!(err, Err(QueryAliasError::UnknownMapping(99)));
    assert_eq!(fired.load(Ordering::SeqCst), 0, "loopback skipped on err");
    assert_eq!(driver.frame_count(), 0, "wire skipped on err");
    assert!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .replies
            .is_empty(),
        "no pending entry on err"
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "query-get",
    feature = "query-queryable"
))]
#[test]
fn query_aliased_auto_with_inline_suffix_concatenates_for_loopback() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");

    let captured: Arc<Mutex<Option<InboundReply>>> = Arc::new(Mutex::new(None));
    let cap_cb = captured.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp/kitchen", |_q, responder| {
                let _ = responder.send(AnswerParts::put(b"21.0"));
            })
            .expect("no quota is stated on this table")
    });

    session
        .query_aliased_auto(
            7,
            Some("/kitchen"),
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                *cap_cb.lock().unwrap() = Some(InboundReply::from_record(reply));
            },
            |_| {},
        )
        .expect("declared mapping resolves");

    let got = captured
        .lock()
        .unwrap()
        .clone()
        .expect("composite literal matched");
    assert_eq!(got.keyexpr_literal, "home/temp/kitchen");
}

#[cfg(all(
    feature = "query-get",
    feature = "query-attachment",
    feature = "declare-keyexpr"
))]
#[test]
fn query_aliased_with_meta_threads_attachment_through_wire() {
    let (session, driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("declared");
    let declared = driver.frame_count();
    session
        .query_aliased(
            7,
            None,
            "home/temp",
            QueryOptions::get()
                .with_allowed_destination(Locality::Remote)
                .with_attachment(b"q-att".to_vec()),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    let standalone_bytes = expected_query_request_bytes(
        7,
        None,
        wz_session_core::metadata::QueryMetadata {
            attachment: Some(b"q-att".to_vec()),
            ..Default::default()
        },
    );
    let frame = driver.frame_bytes(declared);
    assert!(
        frame
            .windows(standalone_bytes.len())
            .any(|w| w == standalone_bytes),
        "aliased + with-meta routing must thread attachment onto wire"
    );
}

#[test]
fn query_alias_error_display_message_hints_remediation() {
    let err = QueryAliasError::UnknownMapping(42);
    let msg = format!("{err}");
    assert!(
        msg.contains("42"),
        "error message includes the offending id"
    );
    assert!(
        msg.contains("send_declare_keyexpr"),
        "error message hints at the remediation API"
    );
}

// ── R242 Querier (z_querier_t mirror) ──

#[test]
fn declare_querier_returns_handle_with_keyexpr_and_options() {
    let (session, _driver) = build_session();
    let opts = QueryOptions::get()
        .with_target(QueryTarget::All)
        .with_consolidation(ConsolidationMode::Latest)
        .with_timeout_ms(5_000);
    let querier = session.declare_querier("home/temp", opts.clone());
    assert_eq!(querier.keyexpr(), "home/temp");
    assert_eq!(querier.options().target, opts.target);
    assert_eq!(querier.options().consolidation, opts.consolidation);
    assert_eq!(querier.options().timeout_ms, opts.timeout_ms);
}

/// R2577 — REPLACES `declare_querier_does_not_emit_wire_frame_at_declare_time`.
///
/// That pin's reason was "the Query side has no peer-side state to register",
/// and it is half right: a querier registers no QUERYABLE, but it does ask the
/// neighbour WHO ANSWERS, because `Querier::get_matching_status` counts remote
/// queryables and a face is only told about the ones it asked for. zenoh-pico
/// makes the same ask from `z_declare_querier` --
/// `vendor/zenoh-pico/src/api/api.c` @ `_z_write_filter_create(zs, &querier->_val._filter`
/// with `_Z_INTEREST_FLAG_QUERYABLES`.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn declare_querier_asks_the_peer_for_matching_queryable_declarations() {
    use wz_session_core::interest_build::{build_interest_queryables, build_interest_subscribers};

    let (session, driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    assert_eq!(
        driver.frame_count(),
        1,
        "declaring a querier must emit exactly one frame -- the Interest",
    );
    let id = session
        .matching_interest_id(crate::session::MatchingPlane::Queryables, querier.keyexpr())
        .expect("the declare took a reference, so an id stands");
    let wanted = build_interest_queryables(
        id,
        /*current=*/ true,
        /*future=*/ true,
        /*mapping_id=*/ 0,
        Some("home/temp"),
    )
    .unwrap()
    .try_as_borrowed()
    .expect("test: <=N exts by construction")
    .encode_to_vec();
    let frame = driver.frame_bytes(0);
    assert!(
        frame.windows(wanted.len()).any(|w| w == wanted),
        "the frame must carry a QUERYABLES Interest; frame was {frame:02x?}",
    );

    // ANTI-VACUITY, and the arm that matters most for a SHARED seam: the
    // subscribers form of the same id and keyexpr must NOT be what went out.
    // A plane mix-up is exactly the defect one table for two planes could
    // introduce, so it is pinned rather than trusted.
    let wrong_plane = build_interest_subscribers(
        id,
        /*current=*/ true,
        /*future=*/ true,
        /*mapping_id=*/ 0,
        Some("home/temp"),
    )
    .unwrap()
    .try_as_borrowed()
    .expect("test: <=N exts by construction")
    .encode_to_vec();
    assert!(
        !frame.windows(wrong_plane.len()).any(|w| w == wrong_plane),
        "a SUBSCRIBERS Interest would prove nothing about queryables",
    );
}

/// R2577 — the two planes take SEPARATE references on one keyexpr. Pinned
/// because the table is keyed by `(plane, keyexpr)`: keying it by keyexpr alone
/// would let a publisher's drop retract a querier's interest, and nothing else
/// in the suite would notice.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn the_two_matching_planes_do_not_share_a_reference_on_one_keyexpr() {
    let (session, _driver) = build_session();
    let pubr = session.declare_publisher("home/temp", PublishOptions::put());
    let querier = session.declare_querier("home/temp", QueryOptions::get());

    let sub_id = session
        .matching_interest_id(crate::session::MatchingPlane::Subscribers, "home/temp")
        .expect("the publisher holds one");
    let qry_id = session
        .matching_interest_id(crate::session::MatchingPlane::Queryables, "home/temp")
        .expect("the querier holds one");
    assert_ne!(
        sub_id, qry_id,
        "one id for both planes would make the peer's two interest streams \
         collide on a single entry",
    );

    drop(pubr);
    assert_eq!(
        session.matching_interest_id(crate::session::MatchingPlane::Subscribers, "home/temp"),
        None,
        "the publisher's reference is gone",
    );
    assert_eq!(
        session.matching_interest_id(crate::session::MatchingPlane::Queryables, "home/temp"),
        Some(qry_id),
        "and the querier's is untouched",
    );
    drop(querier);
}

/// R2962 — a hold asks the peer in the form it was GIVEN, and its drop is the
/// Final. Both directions are pinned against the builders' own bytes, and the
/// literal form of the same Interest is asserted ABSENT, because an emit that
/// ignored the form would still put a well-formed Interest on the wire.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn a_hold_asks_in_the_form_it_was_given_and_retracts_on_drop() {
    use wz_session_core::interest_build::{
        build_interest_final, build_interest_kinds_with_aggregate, InterestKinds,
    };
    let encode = |interest: wz_codecs::interest::InterestOwned<sce_forge_runtime::codec::Heap>| {
        interest
            .try_as_borrowed()
            .expect("test: <=N exts by construction")
            .encode_to_vec()
    };

    let (session, driver) = build_session();
    let form = InterestForm {
        mapping_id: 7,
        suffix: Some("/x".to_string()),
        aggregate: true,
    };
    let hold = session.hold_subscribers_interest("home/temp", &form);
    assert_eq!(
        driver.frame_count(),
        1,
        "the hold emits exactly the Interest"
    );
    let id = session
        .matching_interest_id(crate::session::MatchingPlane::Subscribers, "home/temp")
        .expect("the hold took a reference, so an id stands");

    let wanted = encode(
        build_interest_kinds_with_aggregate(
            id,
            InterestKinds::SUBSCRIBERS,
            true,
            true,
            /*aggregate=*/ true,
            7,
            Some("/x"),
        )
        .unwrap(),
    );
    let literal = encode(
        build_interest_kinds_with_aggregate(
            id,
            InterestKinds::SUBSCRIBERS,
            true,
            true,
            false,
            0,
            Some("home/temp"),
        )
        .unwrap(),
    );
    let frame = driver.frame_bytes(0);
    assert!(
        frame.windows(wanted.len()).any(|w| w == wanted),
        "the frame must carry the aliased, aggregate Interest; frame was {frame:02x?}",
    );
    assert!(
        !frame.windows(literal.len()).any(|w| w == literal),
        "the literal form must NOT be what went out",
    );

    drop(hold);
    assert_eq!(
        driver.frame_count(),
        2,
        "dropping the last holder sends the Final"
    );
    let fin = encode(build_interest_final(id));
    let frame = driver.frame_bytes(1);
    assert!(
        frame.windows(fin.len()).any(|w| w == fin),
        "the second frame must be the Final for id {id}; frame was {frame:02x?}",
    );
}

/// R2962 — a hold and a publisher on one key share ONE Interest: the second
/// reference emits nothing and the Final waits for the last of them. Pinned
/// because the two take their references through different paths and the table
/// that joins them is keyed by the literal.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn a_hold_and_a_publisher_on_one_key_share_one_interest() {
    let (session, driver) = build_session();
    let publisher = session.declare_publisher("home/temp", PublishOptions::put());
    assert_eq!(driver.frame_count(), 1, "the publisher asked");

    let form = InterestForm {
        mapping_id: 7,
        suffix: None,
        aggregate: true,
    };
    let hold = session.hold_subscribers_interest("home/temp", &form);
    assert_eq!(
        driver.frame_count(),
        1,
        "a second reference on a standing Interest emits nothing, whatever form it names",
    );

    drop(publisher);
    assert_eq!(driver.frame_count(), 1, "the hold still stands");
    drop(hold);
    assert_eq!(
        driver.frame_count(),
        2,
        "the last holder's drop sends the Final"
    );
}

/// R2962 — the registry polls ask NOBODY: a write filter is read on every put,
/// and a poll that emitted would put an Interest on the wire per put.
#[cfg(all(feature = "declare-subscriber", feature = "declare-queryable"))]
#[test]
fn the_remote_matching_polls_read_the_registry_and_emit_nothing() {
    let (session, driver) = build_session();
    assert!(!session.remote_subscribers_match("home/temp", Locality::Remote));
    assert!(!session.remote_queryables_match("home/temp", Locality::Remote, false));
    assert!(!session.remote_queryables_match("home/temp", Locality::Remote, true));
    assert_eq!(
        driver.frame_count(),
        0,
        "a poll is not a question to the peer"
    );
}

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn querier_get_fires_loopback_through_session_query_session_local() {
    let (session, driver) = build_session();
    let reply_count = Arc::new(AtomicUsize::new(0));
    let final_count = Arc::new(AtomicUsize::new(0));

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", |_q, responder| {
                let _ = responder.send(AnswerParts::put(b"22.5"));
            })
            .expect("no quota is stated on this table")
    });

    let querier = session.declare_querier(
        "home/temp",
        QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
    );
    // R2577 — counted from AFTER the declare: declaring a querier now asks the
    // neighbour which queryables answer this keyexpr. The subject here is that
    // a SessionLocal `get` puts nothing on the wire, so the count must start
    // where that `get` starts.
    let after_declare = driver.frame_count();
    let r = reply_count.clone();
    let f = final_count.clone();
    querier
        .get(
            move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(reply_count.load(Ordering::SeqCst), 1);
    assert_eq!(final_count.load(Ordering::SeqCst), 1);
    assert_eq!(
        driver.frame_count(),
        after_declare,
        "SessionLocal skips wire"
    );
}

#[cfg(feature = "query-get")]
#[test]
fn querier_get_called_twice_allocates_independent_rids() {
    let (session, _driver) = build_session();
    let querier = session.declare_querier(
        "home/temp",
        QueryOptions::get().with_allowed_destination(Locality::Remote),
    );
    let h0 = querier
        .get(|_| {}, |_| {})
        .expect("query-get feature is ON in this test build");
    let h1 = querier
        .get(|_| {}, |_| {})
        .expect("query-get feature is ON in this test build");
    assert_eq!(h0.rid(), 0);
    assert_eq!(
        h1.rid(),
        1,
        "successive querier.get() calls get monotonic rids"
    );
    assert_eq!(
        session.observer().lock().unwrap().face_ref().replies.len(),
        2,
        "both pending entries preserved (Locality::Remote awaits wire Final)"
    );
}

#[cfg(all(
    feature = "codec-request",
    feature = "query-get",
    feature = "query-target"
))]
#[test]
fn querier_get_threads_target_option_into_wire() {
    // Single-knob verification: declare with target=All, observe
    // the wire frame containing the with-target Request encoding.
    // (Multi-knob composite verify lives in R240's
    // send_request_query_with_meta tests — we don't duplicate it
    // here; the contract this test pins is "Querier::get really
    // does thread its declare-time options through to
    // Session::query and onward to the wire".)
    let (session, driver) = build_session();
    let querier = session.declare_querier(
        "home/temp",
        QueryOptions::get()
            .with_allowed_destination(Locality::Remote)
            .with_target(QueryTarget::All),
    );
    // R2577 — the declare emits its own Interest now, so the frame this test
    // reads is the one the `get` wrote, not frame 0.
    let after_declare = driver.frame_count();
    querier
        .get(|_| {}, |_| {})
        .expect("query-get feature is ON in this test build");

    let standalone_bytes = expected_query_request_bytes(
        0,
        Some("home/temp"),
        wz_session_core::metadata::QueryMetadata {
            target: Some(QueryTarget::All),
            ..Default::default()
        },
    );
    let frame = driver.frame_bytes(after_declare);
    assert!(
        frame
            .windows(standalone_bytes.len())
            .any(|w| w == standalone_bytes),
        "Querier::get must thread declare-time target option into the wire frame"
    );
}

#[cfg(feature = "query-get")]
#[test]
fn querier_clone_shares_session_and_options() {
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    let clone = querier.clone();
    assert_eq!(clone.keyexpr(), querier.keyexpr());
    assert_eq!(
        clone.options().allowed_destination,
        querier.options().allowed_destination
    );
    // Both clones can issue independent gets — verify by emitting
    // through both and checking the pending count.
    let q1 = querier
        .clone()
        .get(|_| {}, |_| {})
        .expect("query-get feature is ON in this test build");
    let q2 = clone
        .get(|_| {}, |_| {})
        .expect("query-get feature is ON in this test build");
    assert_eq!(q1.rid(), 0);
    assert_eq!(q2.rid(), 1, "clones share the same rid allocator");
}

// ── R288 Querier::get_matching_status ──

/// Local construction helper for inbound `DeclQueryable` /
/// `UndeclQueryable` records that exercise the
/// `remote_queryables` registry from session.rs tests. Returns a
/// ready `DeclareVariant` body from a single keyexpr literal —
/// distinct ergonomics from the `wz-session-core-test-support`
/// record builders (those return the unwrapped `DeclQueryable`
/// and take a separate `mapping_id`), so the 1-arg wrapper stays
/// inline here rather than threading the lower-level builders.
#[cfg(feature = "declare-queryable")]
fn make_decl_queryable(
    id: u64,
    keyexpr_literal: &str,
) -> wz_codecs::declare::DeclareOwnedVariant<sce_forge_runtime::codec::Heap> {
    use wz_codecs::lent::{DeclQueryable, Wireexpr, WireexprLocal, WireexprVariant};
    let suffix_len = Some(keyexpr_literal.len() as u64);
    let keyexpr = Wireexpr {
        body: WireexprVariant::WireexprLocal(WireexprLocal {
            id: 0,
            suffix_len: suffix_len.into(),
            suffix: Some(wz_codecs::Text::try_from(keyexpr_literal).unwrap()).into(),
        }),
    };
    // Build the borrowed variant then deep-copy into the owned
    // mirror that `dispatch_declare` now takes.
    wz_codecs::lent::DeclareVariant::CodecZenohDeclQueryable(DeclQueryable {
        id,
        keyexpr,
        ..DeclQueryable::default()
    })
    .try_into_owned_in::<sce_forge_runtime::codec::Heap>()
    .unwrap()
}

#[cfg(feature = "declare-queryable")]
fn make_undecl_queryable(
    id: u64,
) -> wz_codecs::declare::DeclareOwnedVariant<sce_forge_runtime::codec::Heap> {
    use wz_codecs::lent::UndeclQueryable;
    wz_codecs::lent::DeclareVariant::CodecZenohUndeclQueryable(UndeclQueryable {
        id,
        ..UndeclQueryable::default()
    })
    .try_into_owned_in::<sce_forge_runtime::codec::Heap>()
    .unwrap()
}

#[test]
fn querier_get_matching_status_false_on_fresh_session_with_no_peers() {
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: false },
        "no peer DeclQueryable dispatched yet — matching is false"
    );
}

#[cfg(feature = "declare-queryable")]
#[test]
fn querier_get_matching_status_true_after_peer_decl_with_matching_keyexpr() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    // Drive a DeclQueryable into the registry directly (no FSM
    // dispatch needed for this assertion — the registry's
    // dispatch_declare is the contract surface).
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(42, "home/temp"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: true },
        "peer DeclQueryable for the literal keyexpr — matching is true"
    );
}

#[cfg(feature = "declare-queryable")]
#[test]
fn querier_get_matching_status_true_when_peer_pattern_covers_querier_literal() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(43, "home/**"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: true },
        "peer pattern home/** covers the literal home/temp — matching is true"
    );
}

#[cfg(feature = "declare-queryable")]
#[test]
fn querier_get_matching_status_true_when_querier_pattern_covers_peer_literal() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/**", QueryOptions::get());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(44, "home/door"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: true },
        "querier pattern home/** covers peer literal home/door — matching is true"
    );
}

#[cfg(feature = "declare-queryable")]
#[test]
fn querier_get_matching_status_false_after_peer_undeclare() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(45, "home/temp"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: true }
    );
    // Peer retracts the queryable.
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_undecl_queryable(45),
                &HashMap::new(),
            )
        });
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: false },
        "post-UndeclQueryable — matching falls back to false"
    );
}

#[cfg(feature = "declare-queryable")]
#[test]
fn querier_get_matching_status_false_with_non_matching_peer_keyexpr() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(46, "other/foo"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: false },
        "peer keyexpr does not intersect querier keyexpr — matching is false"
    );
}

#[cfg(feature = "declare-queryable")]
#[test]
fn querier_get_matching_status_true_when_any_of_many_peer_decls_matches() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    let mut obs = session.observer().lock().unwrap();
    obs.with_parts(|app_half, mut face_half| {
        app_half.remote_queryables.dispatch_declare(
            face_half.remote.queryables_mut(),
            &make_decl_queryable(50, "other/foo"),
            &HashMap::new(),
        )
    });
    obs.with_parts(|app_half, mut face_half| {
        app_half.remote_queryables.dispatch_declare(
            face_half.remote.queryables_mut(),
            &make_decl_queryable(51, "home/temp"),
            &HashMap::new(),
        )
    });
    obs.with_parts(|app_half, mut face_half| {
        app_half.remote_queryables.dispatch_declare(
            face_half.remote.queryables_mut(),
            &make_decl_queryable(52, "a/b/c"),
            &HashMap::new(),
        )
    });
    assert_eq!(obs.face_ref().remote.queryables().declared_count(), 3);
    drop(obs);
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: true },
        "any one matching peer decl suffices — matching is true"
    );
}

#[cfg(feature = "declare-queryable")]
#[test]
fn querier_clone_shares_matching_status_view() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    let querier_clone = querier.clone();
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: false }
    );
    assert_eq!(
        querier_clone.get_matching_status(),
        MatchingStatus { matching: false }
    );
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(60, "home/temp"),
                &HashMap::new(),
            )
        });
    // Both clones observe the same registry membership change.
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: true }
    );
    assert_eq!(
        querier_clone.get_matching_status(),
        MatchingStatus { matching: true }
    );
}

// ── R243 QuerierAliased ──

#[test]
fn declare_querier_aliased_returns_handle_with_mapping_id_and_options() {
    let (session, _driver) = build_session();
    let opts = QueryOptions::get().with_target(QueryTarget::All);
    let qa = session.declare_querier_aliased(7, Some("/kitchen"), opts.clone());
    assert_eq!(qa.mapping_id(), 7);
    assert_eq!(qa.inline_suffix(), Some("/kitchen"));
    assert_eq!(qa.options().target, opts.target);
}

#[test]
fn declare_querier_aliased_does_not_emit_wire_frame() {
    let (session, driver) = build_session();
    let _qa = session.declare_querier_aliased(7, None, QueryOptions::get());
    assert_eq!(
        driver.frame_count(),
        0,
        "declare_querier_aliased is a no-op on the wire"
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "query-get",
    feature = "query-queryable"
))]
#[test]
fn querier_aliased_get_resolves_loopback_through_outbound_mapping_table() {
    let (session, driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");

    let captured: Arc<Mutex<Option<InboundReply>>> = Arc::new(Mutex::new(None));
    let cap_cb = captured.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", |_q, responder| {
                let _ = responder.send(AnswerParts::put(b"22.5"));
            })
            .expect("no quota is stated on this table")
    });

    let qa = session.declare_querier_aliased(
        7,
        None,
        QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
    );
    let handle = qa
        .get(
            move |reply| {
                *cap_cb.lock().unwrap() = Some(InboundReply::from_record(reply));
            },
            |_| {},
        )
        .expect("declared mapping resolves");

    assert_eq!(handle.rid(), 0);
    let got = captured.lock().unwrap().clone().expect("loopback fired");
    assert_eq!(got.keyexpr_literal, "home/temp");
    assert_eq!(
        driver.frame_count(),
        1,
        "DeclKexpr frame only (SessionLocal skips Query wire)"
    );
}

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn querier_aliased_get_unknown_mapping_returns_err_and_skips_both_branches() {
    let (session, driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", move |_q, _r| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table")
    });

    let qa = session.declare_querier_aliased(99, None, QueryOptions::get());
    let err = qa.get(|_| {}, |_| {});
    assert_eq!(err, Err(QueryAliasError::UnknownMapping(99)));
    assert_eq!(fired.load(Ordering::SeqCst), 0);
    assert_eq!(driver.frame_count(), 0);
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "query-get",
    feature = "query-queryable"
))]
#[test]
fn querier_aliased_get_threads_inline_suffix_into_composite_literal() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");

    let captured: Arc<Mutex<Option<InboundReply>>> = Arc::new(Mutex::new(None));
    let cap_cb = captured.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp/kitchen", |_q, responder| {
                let _ = responder.send(AnswerParts::put(b"21.0"));
            })
            .expect("no quota is stated on this table")
    });

    let qa = session.declare_querier_aliased(
        7,
        Some("/kitchen"),
        QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
    );
    qa.get(
        move |reply| {
            *cap_cb.lock().unwrap() = Some(InboundReply::from_record(reply));
        },
        |_| {},
    )
    .expect("declared mapping resolves");

    let got = captured
        .lock()
        .unwrap()
        .clone()
        .expect("composite literal matched");
    assert_eq!(got.keyexpr_literal, "home/temp/kitchen");
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "query-get"
))]
#[test]
fn querier_aliased_get_twice_allocates_independent_rids() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let qa = session.declare_querier_aliased(
        7,
        None,
        QueryOptions::get().with_allowed_destination(Locality::Remote),
    );
    let h0 = qa.get(|_| {}, |_| {}).unwrap();
    let h1 = qa.get(|_| {}, |_| {}).unwrap();
    assert_eq!(h0.rid(), 0);
    assert_eq!(h1.rid(), 1);
}

/// What a query asked with `options` shows of the timestamp of the replies of one stamped queryable,
/// and of the replies' payloads. `versions` are (payload, time) pairs the queryable answers, each
/// stamped, in order.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "pubsub-timestamp"
))]
fn reply_timestamps_seen_by(
    options: QueryOptions,
    versions: &'static [(&'static [u8], u64)],
) -> Vec<(Option<u64>, Vec<u8>)> {
    reply_timestamps_seen_on(fixture_session_init_params(), options, versions)
}

/// [`reply_timestamps_seen_by`] on a session opened with `params`, whose snapshot the query's
/// default is read from.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "pubsub-timestamp"
))]
fn reply_timestamps_seen_on(
    params: wz_session_core::session_init_params::SessionInitParams,
    options: QueryOptions,
    versions: &'static [(&'static [u8], u64)],
) -> Vec<(Option<u64>, Vec<u8>)> {
    let (actions, _driver) = recording_actions_with_params(params);
    let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
    let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", move |_q, responder| {
                for (payload, time) in versions {
                    let stamp = TimestampHint::new(*time, &[1, 2, 3]).unwrap();
                    responder
                        .send(AnswerParts::keyed_stamped(
                            "home/temp",
                            payload,
                            None,
                            (&stamp).into(),
                        ))
                        .unwrap();
                }
            })
            .expect("no quota is stated on this table")
    });
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let writer = seen.clone();
    session
        .query(
            "home/temp",
            options.with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                writer
                    .lock()
                    .unwrap()
                    .push((reply.timestamp.map(|t| t.time), reply.payload.to_vec()));
            },
            |_| {},
        )
        .expect("query-get is on");
    let seen = seen.lock().unwrap();
    seen.clone()
}

#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "pubsub-timestamp"
))]
#[test]
fn a_query_asked_to_expose_the_timestamp_shows_it_on_the_reply() {
    let seen = reply_timestamps_seen_by(
        get_opts_in_arrival_order().with_expose_timestamp(true),
        &[(b"v1", 10)],
    );
    assert_eq!(seen, [(Some(10), b"v1".to_vec())]);
}

#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "pubsub-timestamp"
))]
#[test]
fn a_query_asked_not_to_expose_the_timestamp_shows_none_and_the_payload_unchanged() {
    let seen = reply_timestamps_seen_by(
        get_opts_in_arrival_order().with_expose_timestamp(false),
        &[(b"v1", 10)],
    );
    assert_eq!(seen, [(None, b"v1".to_vec())]);
}

/// Hiding the timestamp is done after consolidation, not before it: a `Latest` query over two
/// versions still keeps the newer by the timestamp it does not show.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "pubsub-timestamp"
))]
#[test]
fn consolidation_still_orders_by_the_timestamp_the_callback_is_not_shown() {
    use wz_session_core::query_mode::ConsolidationMode;
    let mut options = QueryOptions::get().with_expose_timestamp(false);
    options.consolidation = Some(ConsolidationMode::Latest);
    let seen = reply_timestamps_seen_by(options, &[(b"new", 20), (b"old", 10)]);
    assert_eq!(
        seen,
        [(None, b"new".to_vec())],
        "the older version is dropped by its timestamp whatever the order it arrived in"
    );
}

/// What [`stamped_reply_outcome`] reports: the (time, identity) of each reply's stamp, what the
/// callback was told when it replied, and the session's own identity.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "pubsub-timestamp"
))]
type StampedReplyOutcome = (
    Vec<Option<(u64, Vec<u8>)>>,
    Option<Result<(), StampedReplyError>>,
    Vec<u8>,
);

/// What a local query sees of the replies of a queryable declared with `options` whose callback
/// replies once through the session's [`NodeStamp`] at `time`.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "pubsub-timestamp"
))]
fn stamped_reply_outcome(options: QueryableOptions, time: u64) -> StampedReplyOutcome {
    let (session, _driver) = build_session();
    let stamp = session.queryable_stamp(&options);
    let told = Arc::new(std::sync::Mutex::new(None));
    let told_in = told.clone();
    let _queryable = session.declare_queryable("home/temp", options, move |query, out| {
        *told_in.lock().unwrap() = Some(stamp.reply_at(query, out, time, b"v"));
    });
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let writer = seen.clone();
    session
        .query(
            "home/temp",
            get_opts_in_arrival_order()
                .with_expose_timestamp(true)
                .with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                writer
                    .lock()
                    .unwrap()
                    .push(reply.timestamp.map(|t| (t.time, t.zid.to_vec())));
            },
            |_| {},
        )
        .expect("query-get is on");
    let seen = seen.lock().unwrap().clone();
    let told = *told.lock().unwrap();
    (seen, told, session.zid().to_vec())
}

/// `entity-timestamp-opt-in`, the answering side: a queryable declared to stamp takes one time
/// value and the reply carries this node's identity, which the callback had no way to name.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "pubsub-timestamp"
))]
#[test]
fn a_stamping_queryable_stamps_the_given_time_with_its_own_nodes_identity() {
    let (seen, told, zid) =
        stamped_reply_outcome(QueryableOptions::new().with_stamp_timestamp(true), 0xBEEF);
    assert_eq!(told, Some(Ok(())));
    assert_eq!(seen, [Some((0xBEEF, zid))]);
}

/// The pair: a queryable declared not to stamp refuses the stamped reply and stages nothing.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "pubsub-timestamp"
))]
#[test]
fn a_queryable_declared_not_to_stamp_refuses_a_stamped_reply_and_stages_nothing() {
    let (seen, told, _zid) =
        stamped_reply_outcome(QueryableOptions::new().with_stamp_timestamp(false), 0xBEEF);
    assert_eq!(told, Some(Err(StampedReplyError::NotStamping)));
    assert!(seen.is_empty(), "no reply reached the querier");
}

/// What a local query sees of a plain reply, `out.reply(..)` with no time given, from a queryable
/// declared with `options` on a node that holds a clock: the identity of its stamp, if it has one.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "pubsub-timestamp",
    feature = "time-hlc"
))]
fn plain_reply_stamp_seen_by(options: QueryableOptions) -> (Option<Vec<u8>>, Vec<u8>) {
    let (session, _driver) = build_session();
    let zid = session.zid().to_vec();
    let hlc = crate::node_clock::NodeHlc::for_node_by(
        &zid,
        wz_codecs::whatami::WhatAmI::Router,
        crate::node_clock::TimestampingEnabled::default(),
        &wz_session_core::policy::SessionPolicy::defaults(),
        &wz_session_core::limits::RuntimeLimits::BUILD,
    );
    let session = session.with_node_clock(hlc);
    let _queryable = session.declare_queryable("home/temp", options, |_query, out| {
        let _ = out.send(AnswerParts::put(b"v"));
    });
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let writer = seen.clone();
    session
        .query(
            "home/temp",
            get_opts_in_arrival_order()
                .with_expose_timestamp(true)
                .with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                writer
                    .lock()
                    .unwrap()
                    .push(reply.timestamp.map(|t| t.zid.to_vec()));
            },
            |_| {},
        )
        .expect("query-get is on");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "the one reply reached the querier");
    (seen.into_iter().next().unwrap(), zid)
}

/// `reply-auto-timestamp`: a plain reply of a stamping queryable on a node with a clock carries the
/// node's stamp exactly when the build asks for it, and none when it does not, which is upstream's
/// behaviour. The expectation is the build's own policy, so the test holds in both builds.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "pubsub-timestamp",
    feature = "time-hlc"
))]
#[test]
fn a_plain_reply_is_stamped_by_the_node_exactly_when_the_build_asks() {
    let asked = wz_session_core::policy::SessionPolicy::from_build().reply_auto_timestamp();
    let (stamp, zid) =
        plain_reply_stamp_seen_by(QueryableOptions::new().with_stamp_timestamp(true));
    assert_eq!(stamp, asked.then_some(zid));
}

/// The pair: a queryable declared not to stamp is not stamped by the node whatever the build asks.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "pubsub-timestamp",
    feature = "time-hlc"
))]
#[test]
fn a_plain_reply_of_a_queryable_declared_not_to_stamp_is_never_stamped_by_the_node() {
    let (stamp, _zid) =
        plain_reply_stamp_seen_by(QueryableOptions::new().with_stamp_timestamp(false));
    assert_eq!(stamp, None);
}

#[cfg(feature = "pubsub-timestamp")]
#[test]
fn a_queryable_that_says_nothing_leaves_stamping_to_its_session() {
    assert_eq!(QueryableOptions::new().stamp_timestamp(), None);
    assert_eq!(
        QueryableOptions::new()
            .with_stamp_timestamp(true)
            .stamp_timestamp(),
        Some(true)
    );
}

/// A queryable that says nothing is given the `entity-timestamp-opt-in` value of the session it
/// is declared on, not the build's: the stamp the session makes for it stamps exactly when that
/// value is off, and a stated choice is the queryable's under either value.
#[cfg(all(feature = "query-queryable", feature = "pubsub-timestamp"))]
#[test]
fn a_queryable_that_says_nothing_stamps_as_its_sessions_snapshot_says() {
    use wz_session_core::policy::EntityTimestampOptIn;
    for (value, stamps) in [
        (EntityTimestampOptIn::On, false),
        (EntityTimestampOptIn::Off, true),
    ] {
        let mut params = fixture_session_init_params();
        if params.policy.select_entity_timestamp_opt_in(value).is_err() {
            continue;
        }
        let (actions, _driver) = recording_actions_with_params(params);
        let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
        let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
        assert_eq!(
            session.queryable_stamp(&QueryableOptions::new()).stamps(),
            stamps,
            "{value:?}"
        );
        for chosen in [true, false] {
            let options = QueryableOptions::new().with_stamp_timestamp(chosen);
            assert_eq!(session.queryable_stamp(&options).stamps(), chosen);
        }
    }
}

/// A query that says nothing leaves the timestamp to its session.
#[cfg(feature = "query-get")]
#[test]
fn a_query_that_says_nothing_leaves_the_timestamp_to_its_session() {
    assert_eq!(QueryOptions::get().expose_timestamp(), None);
    assert_eq!(
        QueryOptions::get()
            .with_expose_timestamp(false)
            .expose_timestamp(),
        Some(false)
    );
}

/// A query that says nothing is given the `entity-timestamp-opt-in` value of the session it is
/// made on, not the build's: its callback sees the reply's timestamp exactly when that value is
/// off.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "pubsub-timestamp"
))]
#[test]
fn a_query_that_says_nothing_shows_the_timestamp_as_its_sessions_snapshot_says() {
    use wz_session_core::policy::EntityTimestampOptIn;
    for (value, exposed) in [
        (EntityTimestampOptIn::On, false),
        (EntityTimestampOptIn::Off, true),
    ] {
        let mut params = fixture_session_init_params();
        if params.policy.select_entity_timestamp_opt_in(value).is_err() {
            continue;
        }
        let seen = reply_timestamps_seen_on(params, get_opts_in_arrival_order(), &[(b"v1", 10)]);
        let time = exposed.then_some(10);
        assert_eq!(seen, [(time, b"v1".to_vec())], "{value:?}");
    }
}

/// A query that awaits a wire Final: `Locality::Remote`, so nothing answers it locally.
#[cfg(feature = "query-get")]
fn awaiting_options() -> QueryOptions {
    QueryOptions::get().with_allowed_destination(Locality::Remote)
}

/// The peer's `ResponseFinal` for `rid`, delivered as the drive loop delivers it, and drained.
///
/// A final is a message of its own to the build (`codec-response-final`): a build that asks and
/// does not decode one never sees a query end by it, so what needs one is gated on both.
#[cfg(all(feature = "query-get", feature = "codec-response-final"))]
fn finish_query(session: &TokioSession, rid: wz_session_core::wire_id::RequestId) {
    use wz_codecs::lent::ResponseFinal;
    let response_final = ResponseFinal {
        request_id: rid,
        ..ResponseFinal::default()
    }
    .try_into_owned_in::<sce_forge_runtime::codec::Heap>()
    .unwrap();
    session
        .observer()
        .lock()
        .unwrap()
        .face()
        .replies
        .dispatch_response_final(&response_final);
    session.drain_deferred_fires();
}

/// `QUERIER_MAX_PENDING_QUERIES`: a querier at its bound refuses the next query, sends nothing and
/// registers nothing, and says which bound it reached.
#[cfg(feature = "query-get")]
#[test]
fn a_querier_at_its_pending_bound_refuses_the_next_query_and_registers_nothing() {
    let (session, driver) = build_session();
    let querier = session.declare_querier("home/temp", awaiting_options());
    querier.slots.set_limit(2);
    querier.get(|_| {}, |_| {}).expect("first place");
    querier.get(|_| {}, |_| {}).expect("second place");
    let on_the_wire = driver.frame_count();
    let refused = querier.get(|_| {}, |_| {});
    assert!(
        matches!(refused, Err(QueryAliasError::QuotaExceeded { limit: 2 })),
        "the third query is refused with the bound it reached"
    );
    assert_eq!(
        session.observer().lock().unwrap().face_ref().replies.len(),
        2,
        "a refusal registers no pending entry"
    );
    assert_eq!(driver.frame_count(), on_the_wire, "and sends no frame");
    assert_eq!(querier.slots.pending(), 2, "and takes no place");
}

/// A place comes back when the query's final arrives, and the next query is granted.
#[cfg(all(feature = "query-get", feature = "codec-response-final"))]
#[test]
fn a_query_ending_by_its_final_gives_its_place_back() {
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", awaiting_options());
    querier.slots.set_limit(1);
    let first = querier.get(|_| {}, |_| {}).expect("the only place");
    assert!(querier.get(|_| {}, |_| {}).is_err(), "the bound is reached");
    finish_query(&session, first.rid());
    assert_eq!(querier.slots.pending(), 0, "the final returned the place");
    querier
        .get(|_| {}, |_| {})
        .expect("the place is granted again");
}

/// A pending entry removed without a final (the caller cancelled it) gives its place back as well:
/// no callback runs, so it is the dropping of the entry's callbacks that returns it.
#[cfg(feature = "query-get")]
#[test]
fn a_query_unregistered_before_its_final_gives_its_place_back() {
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", awaiting_options());
    querier.slots.set_limit(1);
    let first = querier.get(|_| {}, |_| {}).expect("the only place");
    assert!(session
        .observer()
        .lock()
        .unwrap()
        .face()
        .replies
        .unregister(first.rid()));
    assert_eq!(querier.slots.pending(), 0, "the dropped entry returned it");
    querier
        .get(|_| {}, |_| {})
        .expect("the place is granted again");
}

/// The bound is per declared querier: one at its bound does not refuse another, and a clone is the
/// same declaration and shares the places.
#[cfg(feature = "query-get")]
#[test]
fn the_pending_bound_is_per_querier_and_a_clone_shares_it() {
    let (session, _driver) = build_session();
    let busy = session.declare_querier("home/temp", awaiting_options());
    let other = session.declare_querier("home/temp", awaiting_options());
    busy.slots.set_limit(1);
    other.slots.set_limit(1);
    busy.get(|_| {}, |_| {}).expect("busy's place");
    assert!(
        busy.clone().get(|_| {}, |_| {}).is_err(),
        "a clone is the same declaration: no place of its own"
    );
    other
        .get(|_| {}, |_| {})
        .expect("another querier's places are its own");
}

/// The default is upstream's: no bound, however many queries are pending.
#[cfg(feature = "query-get")]
#[test]
fn a_querier_with_the_default_bound_never_refuses() {
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", awaiting_options());
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .querier_max_pending_queries(),
        wz_session_core::limit_binding::Quota::UNBOUNDED,
        "the build under test states no bound"
    );
    for _ in 0..200 {
        querier.get(|_| {}, |_| {}).expect("no bound");
    }
}

/// A querier is held to the bound the session's creator stated to its observer, with nothing set
/// on the querier itself: stated as two, the third query is refused and sends nothing.
#[cfg(feature = "query-get")]
#[test]
fn a_querier_takes_the_bound_its_sessions_creator_stated() {
    use wz_session_core::limit_binding::{LimitSpec, Quota};
    use wz_session_core::limits::{QuerierMaxPendingQueries, SessionLimits};

    let mut limits = SessionLimits::defaults();
    let stated = limits.select_querier_max_pending_queries(Quota::at_most(2));
    if QuerierMaxPendingQueries::DOMAIN.is_singleton() {
        assert!(stated.is_err(), "a build of one value refuses two");
        return;
    }
    stated.expect("two is inside the domain");
    let (actions, driver) = recording_actions();
    let observer = Arc::new(crate::sync::PlainMutex::new(
        ApplicationLayerObserver::with_limits(&limits),
    ));
    let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
    let querier = session.declare_querier("home/temp", awaiting_options());
    querier.get(|_| {}, |_| {}).expect("first place");
    querier.get(|_| {}, |_| {}).expect("second place");
    let on_the_wire = driver.frame_count();
    assert!(
        matches!(
            querier.get(|_| {}, |_| {}),
            Err(QueryAliasError::QuotaExceeded { limit: 2 })
        ),
        "the third query is refused with the stated bound"
    );
    assert_eq!(driver.frame_count(), on_the_wire, "and sends no frame");
    assert_eq!(querier.slots.pending(), 2, "and takes no place");
}

/// The replies a handler job or a held query hands on apart from the observer are held to the
/// bounds the session's creator stated to its observer, read when the session is made: a session
/// over an observer held to a payload of two refuses a reply of three to the handler, and one
/// over an observer made with no snapshot holds the build's bounds.
#[cfg(all(feature = "transport-unicast", feature = "query-queryable"))]
#[test]
fn a_sessions_reply_bounds_are_the_ones_its_creator_stated() {
    use wz_session_core::limit_binding::{LimitSpec, Quota};
    use wz_session_core::limits::{MaxReplyPayloadBytes, SessionLimits};
    use wz_session_core::query_sink::ReplyError;
    use wz_session_core::reply_pass::ReplyPass;
    use wz_session_core::reply_stage::{ReplyBounds, ReplyParts};

    let (actions, _driver) = recording_actions();
    let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
    let plain = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
    assert_eq!(plain.reply_bounds, ReplyBounds::BUILD);

    let mut limits = SessionLimits::defaults();
    let stated = limits.select_max_reply_payload_bytes(Quota::at_most(2));
    if MaxReplyPayloadBytes::DOMAIN.is_singleton() {
        assert!(stated.is_err(), "a build of one value refuses two");
        return;
    }
    stated.expect("two is inside the domain");
    let (actions, _driver) = recording_actions();
    let observer = Arc::new(crate::sync::PlainMutex::new(
        ApplicationLayerObserver::with_limits(&limits),
    ));
    let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
    assert_eq!(session.reply_bounds, ReplyBounds::of(&limits));

    let mut handed = 0usize;
    // The pass borrows the count for as long as it stands, so it stands in this block alone.
    {
        let mut replies = ReplyPass::new(session.reply_bounds, |_parts: &ReplyParts<'_>| {
            handed += 1;
        });
        let mut responder = wz_session_core::query::QueryResponder::new(
            1,
            String::from("home/temp"),
            wz_session_core::reply_acceptance::ReplyKeyExpr::from_parameter_bytes(None),
            wz_session_core::sample::QosLevel::DEFAULT,
            &mut replies,
        );
        assert_eq!(
            responder.send(AnswerParts::put(b"abc")),
            Err(ReplyError::PayloadTooLarge)
        );
        assert_eq!(responder.send(AnswerParts::put(b"ab")), Ok(()));
    }
    assert_eq!(handed, 1, "the refused reply was not handed on");
}

/// A session whose creator stated `MAX_PENDING_REPLIES` as two, as the pico preset states it,
/// where the build lets a statement choose it, and the build's value otherwise.
#[cfg(all(
    feature = "query-queryable",
    any(feature = "codec-response-final", feature = "query-get")
))]
fn session_stating_two_pending_replies() -> (TokioSession, Arc<RecordingLinkDriver>) {
    use wz_session_core::limit_binding::{LimitSpec, Quota};
    use wz_session_core::limits::{MaxPendingReplies, SessionLimits};

    let mut limits = SessionLimits::defaults();
    if !MaxPendingReplies::DOMAIN.is_singleton() {
        limits
            .select_max_pending_replies(Quota::at_most(2))
            .expect("two is inside the domain");
    }
    let (actions, driver) = recording_actions();
    let observer = Arc::new(crate::sync::PlainMutex::new(
        ApplicationLayerObserver::with_limits(&limits),
    ));
    (
        TokioSession::new(actions, observer, Arc::new(TokioTime::new())),
        driver,
    )
}

/// How many replies the queryables of the tests below make for one query: more than the two rows
/// the session states, and more than the build's own count of them.
#[cfg(all(
    feature = "query-queryable",
    any(feature = "codec-response-final", feature = "query-get")
))]
const TEN_REPLIES: usize = 10;

/// The payload of the `index`-th of those replies: two digits, so no one is a part of another.
#[cfg(all(
    feature = "query-queryable",
    any(feature = "codec-response-final", feature = "query-get")
))]
fn nth_reply(index: usize) -> Vec<u8> {
    format!("reply-{index:02}").into_bytes()
}

/// A queryable answers one query with every reply it makes, whatever count of rows the session's
/// creator stated for the replies a dispatch holds back: with two stated, as the pico preset
/// states them, a handler that answers a wire query ten times is told each was taken, and all ten
/// leave on the link in the order it made them.
#[cfg(all(feature = "query-queryable", feature = "codec-response-final"))]
#[test]
fn a_queryable_of_a_session_stating_two_pending_replies_sends_all_ten_it_makes() {
    let (session, driver) = session_stating_two_pending_replies();
    let told = Arc::new(Mutex::new(Vec::new()));
    let told_in = told.clone();
    let _q = session
        .declare_queryable(
            "home/**",
            QueryableOptions::default(),
            move |_query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                let mut told = told_in.lock().unwrap();
                for index in 0..TEN_REPLIES {
                    told.push(out.send(AnswerParts::put(&nth_reply(index))));
                }
            },
        )
        .expect("query-queryable on in this lane");
    let base = driver.frame_count();

    let outcome = query_frame_outcome(make_request_query(21, "home/temp"));
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    assert_eq!(
        *told.lock().unwrap(),
        vec![Ok(()); TEN_REPLIES],
        "no reply was refused to the handler"
    );
    let sent: Vec<u8> = (base..driver.frame_count())
        .flat_map(|index| driver.frame_bytes(index))
        .collect();
    let mut after = 0;
    for index in 0..TEN_REPLIES {
        let reply = nth_reply(index);
        let at = sent[after..]
            .windows(reply.len())
            .position(|window| window == reply.as_slice())
            .unwrap_or_else(|| panic!("reply {index} left the session, after the one before it"));
        after += at + reply.len();
    }
}

/// The same for a query the session asked of itself: the ten replies of its own queryable reach
/// its get, and the get ends once, after them.
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn a_local_get_of_a_session_stating_two_pending_replies_hears_all_ten() {
    let (session, _driver) = session_stating_two_pending_replies();
    let told = Arc::new(Mutex::new(Vec::new()));
    let told_in = told.clone();
    let _q = session
        .declare_queryable(
            "home/many",
            QueryableOptions::default(),
            move |_query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                let mut told = told_in.lock().unwrap();
                for index in 0..TEN_REPLIES {
                    told.push(out.send(AnswerParts::put(&nth_reply(index))));
                }
            },
        )
        .expect("query-queryable is ON in this test build");
    let heard = Arc::new(Mutex::new(Vec::new()));
    let finals = Arc::new(AtomicUsize::new(0));
    let (h, f) = (heard.clone(), finals.clone());
    session
        .query(
            "home/many",
            get_opts_in_arrival_order().with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                h.lock().unwrap().push(reply.payload.to_vec());
            },
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-get is ON in this test build");

    assert_eq!(
        *told.lock().unwrap(),
        vec![Ok(()); TEN_REPLIES],
        "no reply was refused to the handler"
    );
    let expected: Vec<Vec<u8>> = (0..TEN_REPLIES).map(nth_reply).collect();
    assert_eq!(*heard.lock().unwrap(), expected, "every reply, in order");
    assert_eq!(finals.load(Ordering::SeqCst), 1, "and the get ended once");
}

/// A query kept past its handler is answered the same way: ten replies made through the held
/// query all reach the get, however few rows the session states.
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn a_held_query_of_a_session_stating_two_pending_replies_answers_all_ten() {
    let (session, _driver) = session_stating_two_pending_replies();
    let held: Arc<Mutex<Option<HeldQuery>>> = Arc::new(Mutex::new(None));
    let keep = held.clone();
    let holder = session.clone();
    let _queryable = session
        .declare_queryable(
            "home/held/many",
            QueryableOptions::default(),
            move |query, _out| {
                *keep.lock().unwrap() = Some(holder.hold_query(query));
            },
        )
        .expect("query-queryable is ON in this test build");
    let heard = Arc::new(AtomicUsize::new(0));
    let finals = Arc::new(AtomicUsize::new(0));
    let (h, f) = (heard.clone(), finals.clone());
    session
        .query(
            "home/held/many",
            get_opts_in_arrival_order().with_allowed_destination(Locality::SessionLocal),
            move |_| {
                h.fetch_add(1, Ordering::SeqCst);
            },
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-get is ON in this test build");

    let mut told = Vec::new();
    held.lock()
        .unwrap()
        .as_ref()
        .expect("the handler kept the query")
        .reply(|out| {
            for index in 0..TEN_REPLIES {
                told.push(out.send(AnswerParts::put(&nth_reply(index))));
            }
        });
    assert_eq!(told, vec![Ok(()); TEN_REPLIES], "no reply was refused");
    drop(held.lock().unwrap().take());
    assert_eq!(
        finals.load(Ordering::SeqCst),
        1,
        "dropping the held query closes it"
    );
    assert_eq!(
        heard.load(Ordering::SeqCst),
        TEN_REPLIES,
        "every held reply reached the get"
    );
}

/// The aliased querier holds the same bound.
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "query-get"
))]
#[test]
fn an_aliased_querier_at_its_pending_bound_refuses_the_next_query() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let qa = session.declare_querier_aliased(7, None, awaiting_options());
    qa.slots.set_limit(1);
    qa.get(|_| {}, |_| {}).expect("the only place");
    assert!(matches!(
        qa.get(|_| {}, |_| {}),
        Err(QueryAliasError::QuotaExceeded { limit: 1 })
    ));
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "query-get"
))]
#[test]
fn querier_aliased_clone_shares_session_and_options() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let qa = session.declare_querier_aliased(
        7,
        None,
        QueryOptions::get().with_allowed_destination(Locality::Remote),
    );
    let clone = qa.clone();
    assert_eq!(clone.mapping_id(), qa.mapping_id());
    assert_eq!(clone.inline_suffix(), qa.inline_suffix());
    let h0 = qa.get(|_| {}, |_| {}).unwrap();
    let h1 = clone.get(|_| {}, |_| {}).unwrap();
    assert_eq!(h0.rid(), 0);
    assert_eq!(h1.rid(), 1, "clones share the same rid allocator");
}

// ── R289 QuerierAliased::get_matching_status ──

#[test]
fn querier_aliased_get_matching_status_returns_err_on_unknown_mapping() {
    let (session, _driver) = build_session();
    // No send_declare_keyexpr for id=88 — mapping is unknown.
    let qa = session.declare_querier_aliased(88, None, QueryOptions::get());
    assert_eq!(
        qa.get_matching_status(),
        Err(QueryAliasError::UnknownMapping(88)),
        "unresolvable mapping surfaces as QueryAliasError::UnknownMapping"
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "declare-queryable"
))]
#[test]
fn querier_aliased_get_matching_status_false_after_declare_with_no_peer() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let qa = session.declare_querier_aliased(7, None, QueryOptions::get());
    assert_eq!(
        qa.get_matching_status(),
        Ok(MatchingStatus { matching: false }),
        "mapping resolved but no peer DeclQueryable — matching is false"
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "declare-queryable"
))]
#[test]
fn querier_aliased_get_matching_status_true_when_peer_decl_matches_base_literal() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let qa = session.declare_querier_aliased(7, None, QueryOptions::get());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(70, "home/temp"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        qa.get_matching_status(),
        Ok(MatchingStatus { matching: true }),
        "base mapping resolves to home/temp; peer DeclQueryable on home/temp matches"
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "declare-queryable"
))]
#[test]
fn querier_aliased_get_matching_status_threads_inline_suffix_into_consult() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    // QuerierAliased with inline_suffix produces effective
    // keyexpr "home/temp/kitchen"; peer DeclQueryable on
    // "home/**" should match via the peer-pattern asymmetric
    // arm.
    let qa = session.declare_querier_aliased(7, Some("/kitchen"), QueryOptions::get());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(71, "home/**"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        qa.get_matching_status(),
        Ok(MatchingStatus { matching: true }),
        "inline_suffix-composed effective keyexpr matches peer pattern home/**"
    );

    // Peer pattern home/door/** does NOT cover home/temp/kitchen
    // — verify the inline_suffix actually narrows the consult
    // (a literal-without-suffix consult against "home/door/**"
    // also fails to match home/temp, but the composed
    // home/temp/kitchen + home/door/** case is the more
    // diagnostic one).
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_undecl_queryable(71),
                &HashMap::new(),
            )
        });
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(72, "home/door/**"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        qa.get_matching_status(),
        Ok(MatchingStatus { matching: false }),
        "peer pattern home/door/** does not cover effective home/temp/kitchen"
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "declare-queryable",
    feature = "declare-undeclare"
))]
#[test]
fn querier_aliased_get_matching_status_false_after_undeclared_mapping_drop() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let qa = session.declare_querier_aliased(7, None, QueryOptions::get());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(73, "home/temp"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        qa.get_matching_status(),
        Ok(MatchingStatus { matching: true })
    );
    // Local-side retracts the keyexpr mapping — subsequent
    // get_matching_status surfaces UnknownMapping just like
    // QuerierAliased::get does.
    let _ = session.actions().send_undeclare_kexpr(7);
    assert_eq!(
        qa.get_matching_status(),
        Err(QueryAliasError::UnknownMapping(7)),
        "post-undeclare_kexpr — mapping unresolvable, surfaces UnknownMapping"
    );
}

// ── R244 Publisher + PublisherAliased ──

#[test]
fn declare_publisher_returns_handle_with_keyexpr_and_options() {
    let (session, _driver) = build_session();
    let opts = PublishOptions::put()
        .with_locality(Locality::SessionLocal)
        .with_reliability(Reliability::BestEffort);
    let pubr = session.declare_publisher("home/temp", opts.clone());
    assert_eq!(pubr.keyexpr(), "home/temp");
    assert_eq!(pubr.options().allowed_destination, opts.allowed_destination);
    assert_eq!(pubr.options().reliability, opts.reliability);
}

/// R2577 — declaring a publisher ASKS THE PEER for the subscriber declarations
/// its matching status is computed from. This REPLACES
/// `declare_publisher_does_not_emit_wire_frame`, which pinned the opposite and
/// carried no reason beyond restating the behaviour.
///
/// The pin was wrong against BOTH references, read at this tree's pin rather
/// than recalled:
/// `zenoh/src/api/session.rs` @ `pub(crate) fn declare_publisher_inner(`
/// sends an Interest with
/// `InterestOptions::KEYEXPRS + InterestOptions::SUBSCRIBERS`, and zenoh-pico
/// does the same inside `z_declare_publisher` at
/// `vendor/zenoh-pico/src/api/api.c` @ `_z_write_filter_create(zs, &pub->_val._filter`.
/// A neighbour only forwards `DeclSubscriber` for a resource the face has
/// asked about --
/// `zenoh/src/net/routing/hat/peer/pubsub.rs` @ `.remote_interests`
/// filters on `i.options.subscribers() && i.matches(res)` -- so without this a
/// bare `get_matching_status()` poll reads a registry nobody was asked to fill.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-subscriber",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn declare_publisher_asks_the_peer_for_matching_subscriber_declarations() {
    use wz_session_core::interest_build::{
        build_interest_liveliness_subscriber, build_interest_subscribers,
    };

    let (session, driver) = build_session();
    let pubr = session.declare_publisher("home/temp", PublishOptions::put());
    assert_eq!(
        driver.frame_count(),
        1,
        "declaring a publisher must emit exactly one frame -- the Interest",
    );

    // The id is read back from the SESSION's table, not written as a literal:
    // an emit that allocated one id and put another on the wire would satisfy
    // a hardcoded expectation.
    let id = session
        .matching_interest_id(crate::session::MatchingPlane::Subscribers, pubr.keyexpr())
        .expect("the declare took a reference, so an id stands");
    let wanted = build_interest_subscribers(
        id,
        /*current=*/ true,
        /*future=*/ true,
        /*mapping_id=*/ 0,
        Some("home/temp"),
    )
    .unwrap()
    .try_as_borrowed()
    .expect("test: <=N exts by construction")
    .encode_to_vec();
    let frame = driver.frame_bytes(0);
    assert!(
        frame.windows(wanted.len()).any(|w| w == wanted),
        "the frame must carry a SUBSCRIBERS Interest for the publisher's \
         keyexpr; frame was {frame:02x?}",
    );

    // ANTI-VACUITY: the KIND bit is the byte that matters, so the token form
    // of the same id, keyexpr and mode must NOT be what went out.
    let token_form = build_interest_liveliness_subscriber(
        id,
        /*history=*/ true,
        /*mapping_id=*/ 0,
        Some("home/temp"),
    )
    .unwrap()
    .try_as_borrowed()
    .expect("test: <=N exts by construction")
    .encode_to_vec();
    assert!(
        !frame.windows(token_form.len()).any(|w| w == token_form),
        "a token-plane Interest would prove nothing about subscribers",
    );
}

/// R2578 — the capability accessor must agree with the BEHAVIOUR it reports,
/// not merely with its own `cfg!`.
///
/// Asserting `session_matching_compiled() == cfg!(feature = "session-matching")`
/// inside this crate would be a tautology: same crate, same flag. What a
/// consumer needs is the pairing — when the accessor says `true` a matching
/// listener declares, and when it says `false` the declare is typed-rejected.
/// This means something in BOTH builds, and it is the reason the accessor is
/// worth having: `wz-ap-demo` cannot ask `cfg!` for a feature its own manifest
/// does not declare, so a poll-based fixture has no other way to tell "the
/// feature is off" from "the transition has not happened yet".
#[cfg(feature = "codec-declare")]
#[test]
fn the_session_matching_accessor_agrees_with_what_a_declare_does() {
    let (session, _driver) = build_session();
    let pubr = session.declare_publisher("home/temp", PublishOptions::put());
    let declared = pubr.declare_matching_listener(|_| {});
    if crate::session::session_matching_compiled() {
        assert!(
            declared.is_ok(),
            "the accessor says session-matching is compiled in, so a matching \
             listener must declare",
        );
    } else {
        assert!(
            matches!(declared, Err(MatchingListenerError::FeatureDisabled)),
            "the accessor says session-matching is absent, so the declare must \
             be typed-rejected rather than silently accepted",
        );
    }
}

/// A publisher whose destination is its own session alone asks the neighbour
/// nothing, at declare, clone or drop, as upstream declares no interest for
/// one; a publisher on the same key that may reach the network asks once.
/// CONTROL: acquire the interest whatever the destination and the first count
/// moves.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-subscriber",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn a_session_local_publisher_asks_no_neighbour_for_subscribers() {
    let (session, driver) = build_session();
    let before = driver.frame_count();

    let local = session.declare_publisher(
        "home/temp",
        PublishOptions::put().with_locality(Locality::SessionLocal),
    );
    let clone = local.clone();
    drop(clone);
    drop(local);
    assert_eq!(
        driver.frame_count(),
        before,
        "a session-local publisher emits no Interest and no Final"
    );
    assert_eq!(
        session.matching_interest_id(crate::session::MatchingPlane::Subscribers, "home/temp"),
        None,
        "and holds no reference on the session's table"
    );

    let remote = session.declare_publisher("home/temp", PublishOptions::put());
    assert_eq!(
        driver.frame_count(),
        before + 1,
        "a publisher that may reach the network asks once"
    );
    assert!(session
        .matching_interest_id(crate::session::MatchingPlane::Subscribers, "home/temp")
        .is_some());
    drop(remote);
}

/// R2577 — the refcount, from the side that makes a naive `Drop` wrong: a
/// CLONE is another live publisher, so it must NOT emit a second Interest, and
/// dropping it must NOT retract the one the original still needs.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-subscriber",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn a_publisher_clone_shares_one_interest_and_only_the_last_drop_retracts_it() {
    use wz_session_core::interest_build::build_interest_final;

    let (session, driver) = build_session();
    let pubr = session.declare_publisher("home/temp", PublishOptions::put());
    let id = session
        .matching_interest_id(crate::session::MatchingPlane::Subscribers, "home/temp")
        .expect("the declare took a reference");
    let after_declare = driver.frame_count();

    let clone = pubr.clone();
    assert_eq!(
        driver.frame_count(),
        after_declare,
        "a clone shares the interest; a second emit would double the peer's \
         interest table for one keyexpr",
    );
    assert_eq!(
        session.matching_interest_id(crate::session::MatchingPlane::Subscribers, "home/temp"),
        Some(id),
        "the clone must take a reference on the SAME id",
    );

    drop(clone);
    assert_eq!(
        driver.frame_count(),
        after_declare,
        "dropping a clone must not retract an interest the original still \
         needs -- the whole reason the count lives on the session",
    );
    assert_eq!(
        session.matching_interest_id(crate::session::MatchingPlane::Subscribers, "home/temp"),
        Some(id),
        "the original still holds the reference",
    );

    drop(pubr);
    assert_eq!(
        driver.frame_count(),
        after_declare + 1,
        "the LAST drop retracts, with exactly one frame",
    );
    assert_eq!(
        session.matching_interest_id(crate::session::MatchingPlane::Subscribers, "home/temp"),
        None,
        "and the table forgets it, so a later publisher re-declares",
    );
    let expected = build_interest_final(id)
        .try_as_borrowed()
        .expect("Final carries no exts")
        .encode_to_vec();
    let frame = driver.frame_bytes(after_declare);
    assert!(
        frame.windows(expected.len()).any(|w| w == expected),
        "the retract must name the id the declare allocated ({id}); frame was \
         {frame:02x?}",
    );
}

/// `aggregation/publishers`: publishers under one aggregate ask for subscribers
/// with ONE interest naming the aggregate, three on one key and one on another
/// alike, where without it each distinct key asks once; the last drop retracts
/// it. Upstream's session sends the one interest the same way
/// (`zenoh/src/api/session.rs` @ `.aggregated_publishers`) and retracts it when
/// no publisher shares its id
/// (`zenoh/src/api/session.rs` @ `p.destination != Locality::SessionLocal && p.remote_id == pub_state.remote_id`).
#[cfg(all(
    feature = "session-matching",
    feature = "declare-subscriber",
    feature = "declare-interest",
    feature = "codec-declare",
    feature = "keyexpr-includes"
))]
#[test]
fn publishers_under_one_aggregate_ask_with_one_interest() {
    use crate::declaration_aggregation::DeclarationAggregation;
    use wz_session_core::interest_build::{build_interest_final, build_interest_subscribers};

    // CONTROL: two keys, two interests; a second publisher on one of them, none.
    let (plain, plain_driver) = build_session();
    let p1 = plain.declare_publisher("home/temp", PublishOptions::put());
    let p2 = plain.declare_publisher("home/temp", PublishOptions::put());
    let p3 = plain.declare_publisher("home/hum", PublishOptions::put());
    assert_eq!(plain_driver.frame_count(), 2);
    std::mem::forget((p1, p2, p3));

    let (session, driver) = build_session();
    session.set_declaration_aggregation(
        DeclarationAggregation::new(Vec::new(), vec![String::from("home/**")]).unwrap(),
    );
    let publishers: Vec<_> = ["home/temp", "home/temp", "home/temp", "home/hum"]
        .into_iter()
        .map(|key| session.declare_publisher(key, PublishOptions::put()))
        .collect();
    assert_eq!(
        driver.frame_count(),
        1,
        "four publishers under one aggregate ask once"
    );
    assert_eq!(
        session.matching_interest_id(crate::session::MatchingPlane::Subscribers, "home/temp"),
        None,
        "no interest stands on the publisher's own key"
    );
    let id = session
        .matching_interest_id(crate::session::MatchingPlane::Subscribers, "home/**")
        .expect("the interest stands on the aggregate");
    let wanted = build_interest_subscribers(id, true, true, 0, Some("home/**"))
        .unwrap()
        .try_as_borrowed()
        .expect("test: <=N exts by construction")
        .encode_to_vec();
    assert!(
        driver
            .frame_bytes(0)
            .windows(wanted.len())
            .any(|w| w == wanted),
        "the interest names the aggregate"
    );
    let outside = session.declare_publisher("garden/soil", PublishOptions::put());
    assert_eq!(
        driver.frame_count(),
        2,
        "a key no aggregate includes asks itself"
    );

    let clone = publishers[3].clone();
    assert_eq!(
        driver.frame_count(),
        2,
        "a clone under the aggregate asks nothing"
    );
    drop(publishers);
    assert_eq!(
        driver.frame_count(),
        2,
        "a publisher under the aggregate still stands"
    );
    drop(clone);
    assert_eq!(
        driver.frame_count(),
        3,
        "the last one retracts the interest"
    );
    let wanted = build_interest_final(id)
        .try_as_borrowed()
        .expect("Final carries no exts")
        .encode_to_vec();
    assert!(driver
        .frame_bytes(2)
        .windows(wanted.len())
        .any(|w| w == wanted));
    std::mem::forget(outside);
}

#[cfg(feature = "pubsub-allow-loop")]
#[test]
fn publisher_put_fires_loopback_subscriber() {
    let (session, _driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |_sample| {
            fired_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

    let pubr = session.declare_publisher(
        "home/temp",
        PublishOptions::put().with_locality(Locality::SessionLocal),
    );
    let count = pubr.put(b"22.5").unwrap();
    assert_eq!(count, 1);
    assert_eq!(fired.load(Ordering::SeqCst), 1);
}

#[cfg(feature = "pubsub-allow-loop")]
#[test]
fn publisher_delete_routes_to_del_kind_and_drops_payload() {
    let (session, _driver) = build_session();
    let kind_seen: Arc<Mutex<Option<SampleKind>>> = Arc::new(Mutex::new(None));
    let kind_cb = kind_seen.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("clear/me", move |sample| {
            *kind_cb.lock().unwrap() = Some(sample.kind);
        })
        .expect("no quota is stated on this table");

    let pubr = session.declare_publisher(
        "clear/me",
        PublishOptions::put().with_locality(Locality::SessionLocal),
    );
    pubr.delete().unwrap();
    assert_eq!(*kind_seen.lock().unwrap(), Some(SampleKind::Del));
}

#[cfg(feature = "codec-push")]
#[test]
fn publisher_clone_shares_session_and_driver() {
    let (session, driver) = build_session();
    let pubr = session.declare_publisher(
        "home/temp",
        PublishOptions::put().with_locality(Locality::Remote),
    );
    let clone = pubr.clone();
    assert_eq!(clone.keyexpr(), pubr.keyexpr());
    // R2577 — counted from AFTER the declare, because declaring a publisher is
    // no longer silent on the wire (it asks the peer for the subscriber
    // declarations its matching status is computed from). This test's subject
    // is the shared driver, so it must not also be counting that Interest.
    let after_declare = driver.frame_count();
    pubr.put(b"a").unwrap();
    clone.put(b"b").unwrap();
    assert_eq!(
        driver.frame_count(),
        after_declare + 2,
        "both clones share the wire driver"
    );
}

#[test]
fn declare_publisher_aliased_returns_handle_with_mapping_id_and_options() {
    let (session, _driver) = build_session();
    let opts = PublishOptions::put().with_reliability(Reliability::BestEffort);
    let pa = session.declare_publisher_aliased(7, Some("/kitchen"), opts.clone());
    assert_eq!(pa.mapping_id(), 7);
    assert_eq!(pa.inline_suffix(), Some("/kitchen"));
    assert_eq!(pa.options().reliability, opts.reliability);
}

#[test]
fn declare_publisher_aliased_does_not_emit_wire_frame() {
    let (session, driver) = build_session();
    let _pa = session.declare_publisher_aliased(7, None, PublishOptions::put());
    assert_eq!(driver.frame_count(), 0);
}

#[cfg(all(
    feature = "codec-declare",
    feature = "codec-push",
    feature = "declare-keyexpr",
    feature = "pubsub-allow-loop"
))]
#[test]
fn publisher_aliased_put_resolves_loopback_through_outbound_table() {
    let (session, driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");

    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |_sample| {
            fired_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

    let pa = session.declare_publisher_aliased(
        7,
        None,
        PublishOptions::put().with_locality(Locality::SessionLocal),
    );
    let count = pa.put(b"22.5").expect("declared mapping resolves");
    assert_eq!(count, 1);
    assert_eq!(fired.load(Ordering::SeqCst), 1);
    assert_eq!(
        driver.frame_count(),
        1,
        "DeclKexpr only (SessionLocal skips Push wire)"
    );
}

#[test]
fn publisher_aliased_unknown_mapping_returns_err_and_skips_both_branches() {
    let (session, driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("home/temp", move |_| {
            fired_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

    let pa = session.declare_publisher_aliased(99, None, PublishOptions::put());
    let err = pa.put(b"x");
    assert_eq!(err, Err(PublishAliasError::UnknownMapping(99)));
    assert_eq!(fired.load(Ordering::SeqCst), 0);
    assert_eq!(driver.frame_count(), 0);
}

#[cfg(all(
    feature = "codec-declare",
    feature = "codec-push",
    feature = "declare-keyexpr",
    feature = "pubsub-allow-loop"
))]
#[test]
fn publisher_aliased_delete_routes_to_del_kind() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "clear/me")
        .expect("hardcoded canonical literal keyexpr");
    let kind_seen: Arc<Mutex<Option<SampleKind>>> = Arc::new(Mutex::new(None));
    let kind_cb = kind_seen.clone();
    session
        .observer()
        .lock()
        .unwrap()
        .subscribe("clear/me", move |sample| {
            *kind_cb.lock().unwrap() = Some(sample.kind);
        })
        .expect("no quota is stated on this table");

    let pa = session.declare_publisher_aliased(
        7,
        None,
        PublishOptions::put().with_locality(Locality::SessionLocal),
    );
    pa.delete().expect("declared mapping resolves");
    assert_eq!(*kind_seen.lock().unwrap(), Some(SampleKind::Del));
}

// ── R290 Publisher / PublisherAliased::get_matching_status ──

/// R290 — local DeclSubscriber / UndeclSubscriber constructors
/// for session.rs tests. Mirror of the R288 make_decl_queryable /
/// make_undecl_queryable helpers; returns a ready `DeclareVariant`
/// body from a single keyexpr literal, distinct ergonomics from
/// the `wz-session-core-test-support` record builders.
#[cfg(feature = "declare-subscriber")]
fn make_decl_subscriber(
    id: u64,
    keyexpr_literal: &str,
) -> wz_codecs::declare::DeclareOwnedVariant<sce_forge_runtime::codec::Heap> {
    use wz_codecs::lent::{DeclSubscriber, Wireexpr, WireexprLocal, WireexprVariant};
    let suffix_len = Some(keyexpr_literal.len() as u64);
    let keyexpr = Wireexpr {
        body: WireexprVariant::WireexprLocal(WireexprLocal {
            id: 0,
            suffix_len: suffix_len.into(),
            suffix: Some(wz_codecs::Text::try_from(keyexpr_literal).unwrap()).into(),
        }),
    };
    wz_codecs::lent::DeclareVariant::CodecZenohDeclSubscriber(DeclSubscriber {
        id,
        keyexpr,
        ..DeclSubscriber::default()
    })
    .try_into_owned_in::<sce_forge_runtime::codec::Heap>()
    .unwrap()
}

#[cfg(feature = "declare-subscriber")]
fn make_undecl_subscriber(
    id: u64,
) -> wz_codecs::declare::DeclareOwnedVariant<sce_forge_runtime::codec::Heap> {
    use wz_codecs::lent::UndeclSubscriber;
    wz_codecs::lent::DeclareVariant::CodecZenohUndeclSubscriber(UndeclSubscriber {
        id,
        ..UndeclSubscriber::default()
    })
    .try_into_owned_in::<sce_forge_runtime::codec::Heap>()
    .unwrap()
}

// ── A put is left unwritten to a peer only when the peer has SAID it wants nothing the key
// reaches. Each test below pins one of the conditions that make that sentence true, and the
// one that would turn a missing declaration into a lost put if it were dropped.

/// A session whose remote met it as a peer (role 1 on the wire), with nothing declared yet.
#[cfg(all(feature = "declare-subscriber", feature = "declare-final"))]
fn session_met_as_peer(remote_role: wz_codecs::whatami::WhatAmI) -> TokioSession {
    let (session, _driver) = build_session();
    session
        .actions()
        .fact_peer_whatami(|slot| *slot = Some(remote_role.to_wire()));
    session
}

/// The peer's `DeclareFinal` of the initial interest arrives.
#[cfg(all(feature = "declare-subscriber", feature = "declare-final"))]
fn peer_ends_initial_declarations(session: &TokioSession) {
    use crate::owned_declare::build_declare_final_reply;
    use hashbrown::HashMap;
    use wz_session_core::extbound::INITIAL_INTEREST_ID;
    use wz_session_core::network_message::NetworkMessage;
    let messages = [NetworkMessage::Declare(Box::new(
        build_declare_final_reply(
            wz_session_core::policy::DeclareQosExt::Stamped,
            INITIAL_INTEREST_ID,
        ),
    ))];
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_messages(
                face_half.remote.subscribers_mut(),
                &messages,
                &HashMap::new(),
            )
        });
}

#[cfg(all(feature = "declare-subscriber", feature = "declare-final"))]
fn peer_declares(session: &TokioSession, id: u64, key: &str) {
    use hashbrown::HashMap;
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_decl_subscriber(id, key),
                &HashMap::new(),
            )
        });
}

#[cfg(all(feature = "declare-subscriber", feature = "declare-final"))]
#[test]
fn a_peer_that_has_not_ended_its_declarations_is_written_to() {
    use wz_codecs::whatami::WhatAmI;
    let session = session_met_as_peer(WhatAmI::Peer);
    assert!(
        !session.peer_wants_no_put_on("home/temp"),
        "nothing declared and no final: a declaration may simply not have arrived"
    );
    peer_declares(&session, 1, "other/**");
    assert!(
        !session.peer_wants_no_put_on("home/temp"),
        "a subscriber on another key is still not the whole of what the peer will declare"
    );
}

#[cfg(all(feature = "declare-subscriber", feature = "declare-final"))]
#[test]
fn a_peer_that_ended_its_declarations_and_wants_nothing_here_is_not_written_to() {
    use wz_codecs::whatami::WhatAmI;
    let session = session_met_as_peer(WhatAmI::Peer);
    peer_declares(&session, 1, "other/**");
    peer_ends_initial_declarations(&session);
    assert!(session.peer_wants_no_put_on("home/temp"));
    assert!(
        !session.peer_wants_no_put_on("other/x"),
        "a put on a key the peer's subscriber covers is written"
    );
}

#[cfg(all(feature = "declare-subscriber", feature = "declare-final"))]
#[test]
fn an_overlapping_wildcard_subscriber_keeps_the_put() {
    use wz_codecs::whatami::WhatAmI;
    let session = session_met_as_peer(WhatAmI::Peer);
    peer_declares(&session, 1, "home/*/temp");
    peer_ends_initial_declarations(&session);
    assert!(!session.peer_wants_no_put_on("home/kitchen/temp"));
    assert!(session.peer_wants_no_put_on("home/kitchen/door"));
    // A put whose own key is a wildcard reaches every key it covers.
    assert!(!session.peer_wants_no_put_on("home/**"));
}

#[cfg(all(feature = "declare-subscriber", feature = "declare-final"))]
#[test]
fn a_subscription_declared_after_the_final_is_written_to_from_then_on() {
    use wz_codecs::whatami::WhatAmI;
    let session = session_met_as_peer(WhatAmI::Peer);
    peer_ends_initial_declarations(&session);
    assert!(session.peer_wants_no_put_on("home/temp"));
    peer_declares(&session, 7, "home/temp");
    assert!(
        !session.peer_wants_no_put_on("home/temp"),
        "a late subscriber starts to receive"
    );
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_undecl_subscriber(7),
                &hashbrown::HashMap::new(),
            )
        });
    assert!(
        session.peer_wants_no_put_on("home/temp"),
        "and stops when it undeclares"
    );
}

#[cfg(all(feature = "declare-subscriber", feature = "declare-final"))]
#[test]
fn a_router_or_client_remote_is_always_written_to() {
    use wz_codecs::whatami::WhatAmI;
    for remote in [WhatAmI::Router, WhatAmI::Client] {
        let session = session_met_as_peer(remote);
        peer_ends_initial_declarations(&session);
        assert!(
            !session.peer_wants_no_put_on("home/temp"),
            "{remote:?}: only what it was asked for has been declared, so an absent \
             subscriber says nothing"
        );
    }
}

#[cfg(all(feature = "declare-subscriber", feature = "declare-final"))]
#[test]
fn a_remote_whose_role_never_arrived_is_written_to() {
    let (session, _driver) = build_session();
    peer_ends_initial_declarations(&session);
    assert!(!session.peer_wants_no_put_on("home/temp"));
}

#[cfg(all(feature = "declare-subscriber", feature = "declare-final"))]
#[test]
fn a_lost_link_returns_the_peer_to_being_written_to_until_it_ends_again() {
    use wz_codecs::whatami::WhatAmI;
    let session = session_met_as_peer(WhatAmI::Peer);
    peer_ends_initial_declarations(&session);
    assert!(session.peer_wants_no_put_on("home/temp"));
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half
                .remote_subscribers
                .flush_declarations_on_link_loss(face_half.remote.subscribers_mut(), &|_| false)
        });
    assert!(
        !session.peer_wants_no_put_on("home/temp"),
        "the reconnected peer has not yet declared again"
    );
    peer_ends_initial_declarations(&session);
    assert!(session.peer_wants_no_put_on("home/temp"));
}

#[test]
fn publisher_get_matching_status_false_on_fresh_session_with_no_peers() {
    let (session, _driver) = build_session();
    let publisher = session.declare_publisher("home/temp", PublishOptions::put());
    assert_eq!(
        publisher.get_matching_status(),
        MatchingStatus { matching: false },
        "no peer DeclSubscriber dispatched yet — matching is false"
    );
}

#[cfg(feature = "declare-subscriber")]
#[test]
fn publisher_get_matching_status_true_after_peer_decl_with_matching_keyexpr() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    let publisher = session.declare_publisher("home/temp", PublishOptions::put());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_decl_subscriber(42, "home/temp"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        publisher.get_matching_status(),
        MatchingStatus { matching: true },
        "peer DeclSubscriber for the literal keyexpr — matching is true"
    );
}

#[cfg(feature = "declare-subscriber")]
#[test]
fn publisher_get_matching_status_true_when_peer_pattern_covers_publisher_literal() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    let publisher = session.declare_publisher("home/temp", PublishOptions::put());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_decl_subscriber(43, "home/**"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        publisher.get_matching_status(),
        MatchingStatus { matching: true },
        "peer pattern home/** covers the literal home/temp — matching is true"
    );
}

// ── R311y788 — the SESSION-LOCAL half of matching status. Until this
// round `get_matching_status` consulted the remote registry only, so a
// publisher whose only subscriber sat on its own session reported false
// while its own `put` delivered to that subscriber.

#[cfg(all(feature = "declare-subscriber", feature = "pubsub-allow-loop"))]
#[test]
fn publisher_get_matching_status_true_for_a_session_local_subscriber() {
    use crate::session::subscriber::SubscribeOptions;
    let (session, _driver) = build_session();
    let publisher = session.declare_publisher("home/temp", PublishOptions::put());
    assert_eq!(
        publisher.get_matching_status(),
        MatchingStatus { matching: false },
        "nothing declared anywhere yet"
    );
    let _sub = session.declare_subscriber("home/temp", SubscribeOptions::default(), move |_| {});
    assert_eq!(
        publisher.get_matching_status(),
        MatchingStatus { matching: true },
        "a subscriber on THIS session is a matching target — no peer involved"
    );
}

/// The session opened with `policy`, over the recording driver, as [`build_session`] opens one with
/// the fixture's.
#[cfg(any(
    feature = "declare-subscriber",
    all(feature = "query-get", feature = "query-queryable"),
    all(
        feature = "codec-declare",
        feature = "declare-queryable",
        feature = "declare-final",
        feature = "query-queryable",
        feature = "liveliness-token"
    )
))]
fn build_session_under(
    policy: wz_session_core::policy::SessionPolicy,
) -> (TokioSession, Arc<RecordingLinkDriver>) {
    let mut params = fixture_session_init_params();
    params.policy = policy;
    session_over(recording_actions_with_params(params))
}

/// A session reads its own `local-subscriber` policy: under zenoh's value (on) its put reaches its
/// own subscriber and its publisher counts that subscriber, and under zenoh-pico's (off) neither,
/// the put still sent to the peer. Red on `has_local_subscriber` or the publisher's poll not
/// reading the session's policy.
#[cfg(all(
    feature = "codec-push",
    feature = "declare-subscriber",
    feature = "pubsub-allow-loop"
))]
#[test]
fn a_session_delivers_to_its_own_subscriber_only_under_its_local_subscriber_policy() {
    use crate::session::subscriber::SubscribeOptions;
    use wz_session_core::policy::{Original, SessionPolicy};
    for (original, own) in [(Original::Zenoh, true), (Original::ZenohPico, false)] {
        let policy = SessionPolicy::of_original(original);
        if policy.local_subscriber() != own {
            // The build's domain leaves zenoh's value out, so zenoh's snapshot is the other one.
            continue;
        }
        let (session, driver) = build_session_under(policy);
        let heard = Arc::new(AtomicUsize::new(0));
        let counter = heard.clone();
        let _sub =
            session.declare_subscriber("home/temp", SubscribeOptions::default(), move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
            });
        let publisher = session.declare_publisher("home/temp", PublishOptions::put());
        assert_eq!(
            publisher.get_matching_status(),
            MatchingStatus { matching: own },
            "{original:?}: the publisher counts the session's own subscriber"
        );
        let sent = driver.frame_count();
        let fired = session
            .publish("home/temp", b"22.5", PublishOptions::put())
            .unwrap();
        assert_eq!(fired, usize::from(own), "{original:?}");
        assert_eq!(
            heard.load(Ordering::SeqCst),
            usize::from(own),
            "{original:?}"
        );
        assert_eq!(
            driver.frame_count(),
            sent + 1,
            "{original:?}: the put reaches the peer"
        );
    }
}

/// A session reads its own `local-queryable` policy: under zenoh's value (on) its get asks its own
/// queryable, and under zenoh-pico's (off) it does not, the get still sent to the peer. Red on
/// `query_via` not reading the session's policy.
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn a_session_asks_its_own_queryable_only_under_its_local_queryable_policy() {
    use wz_session_core::policy::{Original, SessionPolicy};
    for (original, own) in [(Original::Zenoh, true), (Original::ZenohPico, false)] {
        let policy = SessionPolicy::of_original(original);
        if policy.local_queryable() != own {
            // The build's domain leaves zenoh's value out, so zenoh's snapshot is the other one.
            continue;
        }
        let (session, driver) = build_session_under(policy);
        let asked = Arc::new(AtomicUsize::new(0));
        let asked_cb = asked.clone();
        session.observer().lock().unwrap().with_app(|app_half| {
            app_half
                .queryables
                .register("home/temp", move |_q, responder| {
                    asked_cb.fetch_add(1, Ordering::SeqCst);
                    let _ = responder.send(AnswerParts::put(b"22.5"));
                })
                .expect("no quota is stated on this table")
        });
        session
            .query("home/temp", QueryOptions::get(), |_| {}, |_| {})
            .expect("query-get feature is ON in this test build");
        assert_eq!(
            asked.load(Ordering::SeqCst),
            usize::from(own),
            "{original:?}"
        );
        assert_eq!(
            driver.frame_count(),
            1,
            "{original:?}: the get reaches the peer"
        );
    }
}

#[cfg(all(feature = "declare-subscriber", feature = "pubsub-allow-loop"))]
#[test]
fn publisher_get_matching_status_ignores_local_when_destination_is_remote() {
    // The DISCRIMINATOR for reading the publisher's locality: same local
    // subscriber, same keyexpr, and a publisher that has declared it will
    // never deliver locally. pico gates its local count on `allow_local`
    // (`vendor/zenoh-pico/src/net/filtering.c:66`).
    use crate::session::subscriber::SubscribeOptions;
    use wz_session_core::locality::Locality;
    let (session, _driver) = build_session();
    let publisher = session.declare_publisher(
        "home/temp",
        PublishOptions::put().with_locality(Locality::Remote),
    );
    let _sub = session.declare_subscriber("home/temp", SubscribeOptions::default(), move |_| {});
    assert_eq!(
        publisher.get_matching_status(),
        MatchingStatus { matching: false },
        "a Remote-destination publisher does not count its own session's subscriber"
    );
}

#[cfg(all(feature = "declare-subscriber", feature = "pubsub-allow-loop"))]
#[test]
fn publisher_get_matching_status_ignores_a_remote_only_local_subscriber() {
    // The other side of the same gate: the SUBSCRIBER refuses local
    // origins, so it is not a target for its own session's publisher even
    // though the keyexprs intersect.
    use crate::session::subscriber::SubscribeOptions;
    use wz_session_core::locality::Locality;
    let (session, _driver) = build_session();
    let publisher = session.declare_publisher("home/temp", PublishOptions::put());
    let _sub = session.declare_subscriber(
        "home/temp",
        SubscribeOptions::default().with_allowed_origin(Locality::Remote),
        move |_| {},
    );
    assert_eq!(
        publisher.get_matching_status(),
        MatchingStatus { matching: false },
        "a Remote-origin subscriber is not reached by a local publish, so it does not match"
    );
}

#[cfg(all(feature = "declare-subscriber", feature = "pubsub-allow-loop"))]
#[test]
fn publisher_get_matching_status_false_again_after_the_local_subscriber_drops() {
    use crate::session::subscriber::SubscribeOptions;
    let (session, _driver) = build_session();
    let publisher = session.declare_publisher("home/temp", PublishOptions::put());
    {
        let _sub =
            session.declare_subscriber("home/temp", SubscribeOptions::default(), move |_| {});
        assert_eq!(
            publisher.get_matching_status(),
            MatchingStatus { matching: true }
        );
    }
    assert_eq!(
        publisher.get_matching_status(),
        MatchingStatus { matching: false },
        "the subscriber's RAII drop unregisters it and the verdict follows"
    );
}

#[cfg(feature = "declare-subscriber")]
#[test]
fn publisher_get_matching_status_false_after_peer_undeclare() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    let publisher = session.declare_publisher("home/temp", PublishOptions::put());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_decl_subscriber(45, "home/temp"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        publisher.get_matching_status(),
        MatchingStatus { matching: true }
    );
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_undecl_subscriber(45),
                &HashMap::new(),
            )
        });
    assert_eq!(
        publisher.get_matching_status(),
        MatchingStatus { matching: false },
        "post-UndeclSubscriber — matching falls back to false"
    );
}

#[cfg(feature = "declare-subscriber")]
#[test]
fn publisher_get_matching_status_false_with_non_matching_peer_keyexpr() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    let publisher = session.declare_publisher("home/temp", PublishOptions::put());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_decl_subscriber(46, "other/foo"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        publisher.get_matching_status(),
        MatchingStatus { matching: false }
    );
}

// ── R311y797 — the SESSION-LOCAL half and the TARGET on the QUERIER
// plane. Until this round `Querier::get_matching_status` consulted the
// remote registry only and never read the target, so a querier whose only
// queryable sat on its own session reported false while its own `get` was
// answered by it, and an AllComplete querier was told `true` by responders
// that could not answer it alone.

#[cfg(feature = "query-queryable")]
#[test]
fn querier_get_matching_status_true_for_a_session_local_queryable() {
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: false },
        "nothing declared anywhere yet"
    );
    let _q = session
        .declare_queryable("home/temp", QueryableOptions::default(), |_q, _r| {})
        .expect("query-queryable is on in this lane");
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: true },
        "a queryable on THIS session answers this querier — no peer involved"
    );
}

#[cfg(feature = "query-queryable")]
#[test]
fn querier_get_matching_status_false_again_after_the_local_queryable_drops() {
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    {
        let _q = session
            .declare_queryable("home/temp", QueryableOptions::default(), |_q, _r| {})
            .expect("query-queryable is on in this lane");
        assert_eq!(
            querier.get_matching_status(),
            MatchingStatus { matching: true }
        );
    }
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: false },
        "the queryable's RAII drop unregisters it and the verdict follows"
    );
}

#[cfg(feature = "query-queryable")]
#[test]
fn querier_get_matching_status_ignores_local_when_destination_is_remote() {
    // The DISCRIMINATOR for reading the querier's own locality: same local
    // queryable, same keyexpr, and a querier that has declared it will
    // never be answered locally.
    use wz_session_core::locality::Locality;
    let (session, _driver) = build_session();
    let querier = session.declare_querier(
        "home/temp",
        QueryOptions::get().with_allowed_destination(Locality::Remote),
    );
    let _q = session
        .declare_queryable("home/temp", QueryableOptions::default(), |_q, _r| {})
        .expect("query-queryable is on in this lane");
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: false },
        "a Remote-destination querier does not count its own session's queryable"
    );
}

#[cfg(feature = "query-queryable")]
#[test]
fn querier_get_matching_status_ignores_a_remote_only_local_queryable() {
    // The other side of the same gate: the QUERYABLE refuses local
    // origins, so it is not reached by its own session's querier even
    // though the keyexprs are identical.
    use wz_session_core::locality::Locality;
    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    let _q = session
        .declare_queryable(
            "home/temp",
            QueryableOptions::default().with_allowed_origin(Locality::Remote),
            |_q, _r| {},
        )
        .expect("query-queryable is on in this lane");
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: false },
        "a Remote-origin queryable is not reached by a loopback query, so it does not match"
    );
}

/// A `Locality::SessionLocal` querier is not answered by a PEER, so a
/// peer's DeclQueryable must not flip its verdict. The `Locality::Any`
/// twin over the identical fixture is the discriminator.
#[cfg(feature = "declare-queryable")]
#[test]
fn querier_get_matching_status_ignores_a_peer_when_destination_is_session_local() {
    use hashbrown::HashMap;
    use wz_session_core::locality::Locality;
    let (session, _driver) = build_session();
    let local_only = session.declare_querier(
        "home/temp",
        QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
    );
    let anywhere = session.declare_querier("home/temp", QueryOptions::get());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(90, "home/temp"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        anywhere.get_matching_status(),
        MatchingStatus { matching: true },
        "the peer declaration DID land — the fixture is live"
    );
    assert_eq!(
        local_only.get_matching_status(),
        MatchingStatus { matching: false },
        "a SessionLocal querier never reaches a peer, so no peer \
         declaration can make it match"
    );
}

/// `AllComplete` restricts the LOCAL half to queryables that declared
/// themselves complete. Both arms register the same keyexpr and the same
/// target, differing only in `QueryableOptions::complete`, so a poll that
/// ignored the flag would report them identically.
#[cfg(all(feature = "query-queryable", feature = "query-target"))]
#[test]
fn querier_get_matching_status_under_all_complete_needs_a_complete_local_queryable() {
    use wz_session_core::query_mode::QueryTarget;
    let (session, _driver) = build_session();
    let querier = session.declare_querier(
        "home/temp",
        QueryOptions::get().with_target(QueryTarget::AllComplete),
    );
    let incomplete = session
        .declare_queryable(
            "home/temp",
            QueryableOptions::default().with_complete(false),
            |_q, _r| {},
        )
        .expect("query-queryable is on in this lane");
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: false },
        "an AllComplete querier is not answered by an INCOMPLETE queryable"
    );
    drop(incomplete);

    let _complete = session
        .declare_queryable(
            "home/temp",
            QueryableOptions::default().with_complete(true),
            |_q, _r| {},
        )
        .expect("query-queryable is on in this lane");
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: true },
        "the same declaration marked COMPLETE does answer it"
    );
}

/// `AllComplete` also switches the keyexpr test from intersection to
/// INCLUSION. `home/*/temp` intersects `home/**` without including it, so
/// only the target distinguishes the two queriers here — same registry,
/// same complete queryable.
#[cfg(all(
    feature = "query-queryable",
    feature = "query-target",
    feature = "keyexpr-includes"
))]
#[test]
fn querier_get_matching_status_under_all_complete_demands_inclusion() {
    use wz_session_core::query_mode::QueryTarget;
    let (session, _driver) = build_session();
    let _q = session
        .declare_queryable(
            "home/*/temp",
            QueryableOptions::default().with_complete(true),
            |_q, _r| {},
        )
        .expect("query-queryable is on in this lane");

    let best_matching = session.declare_querier("home/**", QueryOptions::get());
    let all_complete = session.declare_querier(
        "home/**",
        QueryOptions::get().with_target(QueryTarget::AllComplete),
    );
    assert_eq!(
        best_matching.get_matching_status(),
        MatchingStatus { matching: true },
        "the two patterns intersect at `home/a/temp`"
    );
    assert_eq!(
        all_complete.get_matching_status(),
        MatchingStatus { matching: false },
        "`home/*/temp` does not INCLUDE `home/**`, so it cannot answer \
         the whole question alone"
    );
}

#[test]
fn publisher_aliased_get_matching_status_returns_err_on_unknown_mapping() {
    let (session, _driver) = build_session();
    let pa = session.declare_publisher_aliased(88, None, PublishOptions::put());
    assert_eq!(
        pa.get_matching_status(),
        Err(PublishAliasError::UnknownMapping(88)),
        "unresolvable mapping surfaces as PublishAliasError::UnknownMapping"
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "declare-subscriber"
))]
#[test]
fn publisher_aliased_get_matching_status_threads_inline_suffix_into_consult() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let pa = session.declare_publisher_aliased(7, Some("/kitchen"), PublishOptions::put());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_decl_subscriber(71, "home/**"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        pa.get_matching_status(),
        Ok(MatchingStatus { matching: true }),
        "inline_suffix-composed effective keyexpr matches peer pattern home/**"
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-undeclare"
))]
#[test]
fn publisher_aliased_get_matching_status_false_after_undeclared_mapping_drop() {
    use hashbrown::HashMap;
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let pa = session.declare_publisher_aliased(7, None, PublishOptions::put());
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_decl_subscriber(73, "home/temp"),
                &HashMap::new(),
            )
        });
    assert_eq!(
        pa.get_matching_status(),
        Ok(MatchingStatus { matching: true })
    );
    let _ = session.actions().send_undeclare_kexpr(7);
    assert_eq!(
        pa.get_matching_status(),
        Err(PublishAliasError::UnknownMapping(7)),
        "post-undeclare_kexpr — mapping unresolvable, surfaces UnknownMapping"
    );
}

// ── R245 Subscriber + SubscribeOptions + declare_subscriber{_aliased} ──

#[test]
fn subscribe_options_default_is_any_locality() {
    let opts = SubscribeOptions::default();
    assert_eq!(opts.allowed_origin, Locality::Any);
}

#[test]
fn subscribe_options_with_allowed_origin_pins_locality() {
    let opts = SubscribeOptions::new().with_allowed_origin(Locality::SessionLocal);
    assert_eq!(opts.allowed_origin, Locality::SessionLocal);
}

#[test]
fn declare_subscriber_returns_handle_with_keyexpr_and_options() {
    let (session, _driver) = build_session();
    let sub = session
        .declare_subscriber(
            "home/temp",
            SubscribeOptions::new().with_allowed_origin(Locality::SessionLocal),
            |_sample| {},
        )
        .expect("session-local declare is infallible (no outbound keyexpr)");
    assert_eq!(sub.keyexpr(), "home/temp");
    assert_eq!(sub.options().allowed_origin, Locality::SessionLocal);
}

#[test]
fn declare_subscriber_session_local_does_not_emit_wire_frame() {
    // R311ou — pico parity (`_z_register_subscriber`, primitives.c:235): a
    // SessionLocal subscriber registers locally only; `allowed_origin` does not
    // allow remote, so NO `Declare(DeclSubscriber)` is announced. (This is the
    // surviving half of the old `declare_subscriber_does_not_emit_wire_frame` —
    // the wire-no-op is now the session-local case, not the default.)
    let (session, driver) = build_session();
    let _sub = session
        .declare_subscriber(
            "home/temp",
            SubscribeOptions::new().with_allowed_origin(Locality::SessionLocal),
            |_| {},
        )
        .expect("session-local declare emits nothing and cannot fail the outbound gate");
    assert_eq!(
        driver.frame_count(),
        0,
        "a SessionLocal subscriber is loopback-only and emits no wire frame"
    );
}

#[cfg(feature = "declare-subscriber")]
#[test]
fn declare_subscriber_remote_emits_one_reliable_decl_subscriber() {
    // R311ou — pico parity: a remote-locality subscriber (default `Any`)
    // announces itself to the router with exactly one reliable
    // `Declare(DeclSubscriber)` so the router routes matching Pushes back. This
    // falsifies the prior R311or "router-mode subscriber out of scope" finding;
    // verified end-to-end against zenohd (Layer Z interop). The DeclSubscriber
    // byte shape is pinned at the builder level
    // (`build_declare_subscriber_emits_zenoh_pico_compatible_wire_bytes`).
    let (session, driver) = build_session();
    let sub = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .expect("remote declare against the test link succeeds");
    assert_eq!(
        driver.frame_count(),
        1,
        "a remote-locality subscriber emits exactly one Declare(DeclSubscriber)"
    );
    assert_eq!(
        driver.frame_reliability(0),
        Reliability::Reliable,
        "Declare frames travel on the reliable channel (SN-window ordering)"
    );
    // R311ou — the wire subscriber id IS the local SubscriptionId (one entity
    // id, pico `_z_get_entity_id` parity). Forget the handle so its Drop
    // retraction does not add a second frame (the retract path is the dedicated
    // test below).
    let _ = sub.id();
    std::mem::forget(sub);
}

/// R311y342 NEG — the OFF twin of the routed-announce test above, and the
/// guard `announce_subscriber`'s own doc was owed. That doc claims: "On a
/// build without the `declare-subscriber` codec, `Ok(None)` — the local
/// subscriber stays valid for loopback / directly-connected delivery; only
/// the router announce is elided." Both halves of that sentence were
/// unguarded — the arm returns the SAME `Ok(None)` a legitimate
/// session-local subscriber gets, so a regression that turned the announce
/// into a silent no-op ON a `declare-subscriber` build would look identical
/// from the caller's side. R311hw/R311hx: a compile proof does not prove the
/// signature-stable surface BEHAVES when the feature is off.
///
/// Asserted after Drop as well: the retraction half is elided too, so the
/// whole handle lifecycle is wire-silent rather than just its construction.
#[cfg(not(feature = "declare-subscriber"))]
#[test]
fn declare_subscriber_stays_local_and_emits_nothing_when_feature_off() {
    let (session, driver) = build_session();
    let sub = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .expect("the local subscriber stays constructible with the atom off");
    assert_eq!(
        driver.frame_count(),
        0,
        "declare-subscriber off must elide the router announce — no Declare reaches the wire"
    );
    drop(sub);
    assert_eq!(
        driver.frame_count(),
        0,
        "the elided announce must not leave a retraction behind either"
    );
}

#[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
#[test]
fn routed_subscriber_drop_emits_undecl_subscriber() {
    // R311ou — RAII retraction: dropping a routed subscriber emits the matching
    // `Declare(UndeclSubscriber)` so the router stops routing (pico
    // `_z_undeclare_subscriber`, primitives.c:300-307).
    let (session, driver) = build_session();
    {
        let _sub = session
            .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
            .expect("remote declare against the test link succeeds");
        assert_eq!(
            driver.frame_count(),
            1,
            "declare emits DeclSubscriber before scope end"
        );
    }
    assert_eq!(
        driver.frame_count(),
        2,
        "Subscriber Drop emits the matching UndeclSubscriber (RAII retract)"
    );
}

/// A subscriber's row and what a link was told of it go apart: the announcement tells the link
/// the row's id and its drop retracts that id, leaving the row registered; the row's drop takes
/// the subscription out of the table and sends nothing. Red on an announcement whose drop
/// unregisters the row (`SubscriberAnnouncement`'s `Drop`), or on a row whose drop sends.
#[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
#[test]
fn a_subscriber_row_outlives_what_its_link_was_told_of_it() {
    let (session, driver) = build_session();
    let registered = |session: &TokioSession| {
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.subscribers.len())
    };
    let row = session
        .register_subscriber_row_shared("home/temp", SubscribeOptions::default(), |_| {})
        .expect("the table has room for one subscriber");
    assert_eq!(driver.frame_count(), 0, "a row alone tells no link");
    assert_eq!(registered(&session), 1);
    let told = session
        .announce_subscriber_row(&row, 0, None)
        .expect("the test link takes the declaration");
    let (declared, undeclared) = wire_subscriber_declarations(&driver);
    assert_eq!(declared.len(), 1, "one declaration for the row");
    assert!(undeclared.is_empty());
    drop(told);
    let (_, undeclared) = wire_subscriber_declarations(&driver);
    assert_eq!(undeclared, declared, "the retraction names the declared id");
    assert_eq!(registered(&session), 1, "the row outlives its retraction");
    let frames = driver.frame_count();
    drop(row);
    assert_eq!(registered(&session), 0, "the row's going unregisters it");
    assert_eq!(
        driver.frame_count(),
        frames,
        "the row's going tells no link"
    );
}

/// A token's row and what a link was told of it go apart, under the id the caller issued: the
/// announcement declares the row's id and its drop retracts that id, leaving the token held; the
/// row's drop takes the token out of the registry and sends nothing. Red on an announcement under
/// an id of the session's own counter (`announce_token_row`'s `row.id()`), on an announcement
/// whose drop unregisters the row, or on a row whose drop sends.
#[cfg(feature = "liveliness-token")]
#[test]
fn a_token_row_outlives_what_its_link_was_told_of_it() {
    use crate::session_glue::{build_declare_token, build_undeclare_token};
    let (session, driver) = build_session();
    let held = |session: &TokioSession| {
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.local_tokens.keyexpr_for(7).map(str::to_owned))
    };
    let row = session
        .register_token_row(7, "liveliness/row", LivelinessOptions::default())
        .expect("the registry has room for one token");
    assert_eq!(driver.frame_count(), 0, "a row alone tells no link");
    assert_eq!(held(&session).as_deref(), Some("liveliness/row"));
    let told = session
        .announce_token_row(&row, 0, None)
        .expect("the test link takes the declaration");
    assert_eq!(driver.frame_count(), 1, "one declaration for the row");
    let declared = build_declare_token(
        wz_session_core::policy::DeclareQosExt::Stamped,
        7,
        /*mapping_id=*/ 0,
        Some("liveliness/row"),
    )
    .unwrap()
    .try_as_borrowed()
    .expect("test: <=N exts by construction")
    .encode_to_vec();
    assert!(
        driver
            .frame_bytes(0)
            .windows(declared.len())
            .any(|w| w == declared),
        "the declaration carries the id the caller issued"
    );
    drop(told);
    assert_eq!(driver.frame_count(), 2, "the announcement's drop retracts");
    let retracted = build_undeclare_token(wz_session_core::policy::DeclareQosExt::Stamped, 7)
        .try_as_borrowed()
        .expect("test: <=N exts by construction")
        .encode_to_vec();
    assert!(
        driver
            .frame_bytes(1)
            .windows(retracted.len())
            .any(|w| w == retracted),
        "the retraction names the declared id"
    );
    assert_eq!(
        held(&session).as_deref(),
        Some("liveliness/row"),
        "the row outlives its retraction"
    );
    drop(row);
    assert_eq!(held(&session), None, "the row's going unregisters it");
    assert_eq!(driver.frame_count(), 2, "the row's going tells no link");
}

/// An announcement the link refuses sends nothing and leaves the row held: a mapping the link
/// does not know is refused before the declaration is built. Red on an announce that sends
/// before it resolves the mapping, or that takes the row with its refusal.
#[cfg(feature = "liveliness-token")]
#[test]
fn a_token_row_announced_under_an_unknown_mapping_is_refused_and_kept() {
    let (session, driver) = build_session();
    let row = session
        .register_token_row(9, "liveliness/kept", LivelinessOptions::default())
        .expect("the registry has room for one token");
    let refused = session.announce_token_row(&row, 99, None);
    assert!(
        matches!(refused, Err(LivelinessAliasError::UnknownMapping(99))),
        "the unknown mapping is the refusal"
    );
    assert_eq!(
        driver.frame_count(),
        0,
        "a refused announcement sends nothing"
    );
    let still_held = session
        .observer()
        .lock()
        .unwrap()
        .read_app(|app_half| app_half.local_tokens.len());
    assert_eq!(still_held, 1, "the row stays registered");
}

/// A build without the token feature holds no row and tells no link. Red on a
/// `register_token_row` whose feature-off arm answers anything but `FeatureDisabled`.
#[cfg(not(feature = "liveliness-token"))]
#[test]
fn a_token_row_is_refused_without_the_token_feature() {
    let (session, driver) = build_session();
    let before = driver.frame_count();
    let refused = session.register_token_row(7, "liveliness/row", LivelinessOptions::default());
    assert!(
        matches!(refused, Err(LivelinessAliasError::FeatureDisabled)),
        "liveliness-token off must refuse typed"
    );
    assert_eq!(driver.frame_count(), before, "and send nothing");
}

/// A liveliness subscriber's row is held under the id the caller issued, and a link is asked for
/// it under that same id, the session's own interest counter untouched: the announcement's drop
/// ends the interest and leaves the row registered; the row's drop unregisters it and sends
/// nothing. Red on an announcement asked under an id of the session's own
/// (`announce_liveliness_subscriber_row`'s `u64::from(row.id())`), on an announcement whose drop
/// unregisters, or on a row whose drop sends.
#[cfg(feature = "liveliness-subscriber")]
#[test]
fn a_liveliness_subscriber_row_outlives_what_its_link_was_asked_of_it() {
    let (session, driver) = build_session();
    session
        .actions()
        .next_outbound_interest_id
        .store(40, Ordering::Relaxed);
    let pattern_of = |session: &TokioSession| {
        session.observer().lock().unwrap().read_app(|app_half| {
            app_half
                .liveliness_subscribers
                .keyexpr(5)
                .map(str::to_owned)
        })
    };
    let row = session
        .register_liveliness_subscriber_row(
            5,
            "live/row/**",
            LivelinessSubscriberOptions::default(),
            |_| {},
        )
        .expect("the table has room for one subscriber");
    assert_eq!(driver.frame_count(), 0, "a row alone asks no link");
    assert_eq!(pattern_of(&session).as_deref(), Some("live/row/**"));
    let asked = session
        .announce_liveliness_subscriber_row(&row, 0, None)
        .expect("the test link takes the interest");
    assert_eq!(driver.frame_count(), 1, "one Interest for the row");
    assert_eq!(
        asked.interest_id(),
        5,
        "the link is asked under the row's id"
    );
    assert_eq!(
        session
            .actions()
            .next_outbound_interest_id
            .load(Ordering::Relaxed),
        40,
        "the session's own interest counter is not taken from"
    );
    drop(asked);
    assert_eq!(
        driver.frame_count(),
        2,
        "the announcement's drop ends the interest"
    );
    assert_eq!(
        pattern_of(&session).as_deref(),
        Some("live/row/**"),
        "the row outlives what its link was asked"
    );
    drop(row);
    assert_eq!(pattern_of(&session), None, "the row's going unregisters it");
    assert_eq!(driver.frame_count(), 2, "the row's going tells no link");
}

/// Two links of one node take their token, interest and entity ids from the node's one space,
/// and a session alone from its own counters. Red on an `alloc_next_*` that skips the node's
/// ids (session_actions.rs `if let Some(ids) = self.shared_node_ids()`), or on a
/// `share_node_ids` that leaves the slot empty.
#[test]
fn the_links_of_one_node_take_their_ids_from_one_space() {
    let (a, _a_driver) = build_session();
    let (b, _b_driver) = build_session();
    let (alone, _alone_driver) = build_session();
    let ids = Arc::new(wz_session_core::entity_ids::NodeIds::new());
    a.actions().share_node_ids(ids.clone());
    b.actions().share_node_ids(ids.clone());
    assert_eq!(a.actions().alloc_next_token_id(), Some(1));
    assert_eq!(b.actions().alloc_next_interest_id(), Some(2));
    assert_eq!(a.actions().alloc_next_entity_id(), Some(3));
    assert_eq!(b.actions().alloc_next_token_id(), Some(4));
    assert_eq!(ids.next(), Some(5), "every id came from the node's space");
    assert_eq!(
        a.actions().next_outbound_token_id.load(Ordering::Relaxed),
        1,
        "the link's own token counter is not taken from"
    );
    assert_eq!(
        alone.actions().alloc_next_interest_id(),
        Some(0),
        "a session alone numbers its interests from its own counter"
    );
    assert_eq!(alone.actions().alloc_next_token_id(), Some(1));
}

/// The faces of one node opened over one shared half stage on the half's one queue and drain it:
/// a job staged there is pending on both faces and the second face's drain runs it, once; a
/// session alone keeps its own queue. Red on an `over_shared_half` that leaves the session's own
/// queue in place (`inner.fires = half.fires().clone()`), where neither face sees the job.
#[test]
fn the_faces_over_one_half_drain_its_one_queue() {
    let half = crate::observer::shared_half();
    let limits = wz_session_core::limits::SessionLimits::defaults();
    let face = |half: &crate::observer::SharedHalf| {
        let (actions, driver) = recording_actions();
        let observer = Arc::new(crate::sync::PlainMutex::new(
            ApplicationLayerObserver::sharing(half.lock(), &limits),
        ));
        let session =
            TokioSession::new(actions, observer, Arc::new(TokioTime::new())).over_shared_half(half);
        (session, driver)
    };
    let (first, _first_driver) = face(&half);
    let (second, _second_driver) = face(&half);
    let (alone, _alone_driver) = build_session();
    let ran = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let job = Arc::clone(&ran);
    half.fires().stage(Box::new(move || {
        job.fetch_add(1, Ordering::SeqCst);
    }));
    assert!(first.has_pending_fires());
    assert!(second.has_pending_fires());
    assert!(
        !alone.has_pending_fires(),
        "a session alone has a queue of its own"
    );
    assert_eq!(second.drain_deferred_fires(), 1);
    assert_eq!(ran.load(Ordering::SeqCst), 1);
    assert!(!first.has_pending_fires(), "the one queue was drained");
}

/// The faces of a node over one shared half open no routing spans of their own and the node opens
/// the half's once: the half holds no more observers of what a peer declares after two faces are
/// opened over it, and one more after `SharedHalf::open_routing_spans`, while a session over its
/// own half opens its own. Red on a `Session::new` that opens a face's spans on the half it
/// shares, where each face adds one, and on a half whose `open_routing_spans` installs none.
#[cfg(all(feature = "tracing-spans", feature = "declare-subscriber"))]
#[test]
fn the_faces_over_one_half_open_its_routing_spans_once() {
    let half = crate::observer::shared_half();
    let limits = wz_session_core::limits::SessionLimits::defaults();
    let held = |half: &crate::observer::SharedHalf| {
        let mut observers = 0;
        half.lock()
            .hold(&mut |app| observers = app.remote_subscribers.on_decl_len());
        observers
    };
    let face = |half: &crate::observer::SharedHalf| {
        let (actions, driver) = recording_actions();
        let observer = Arc::new(crate::sync::PlainMutex::new(
            ApplicationLayerObserver::sharing(half.lock(), &limits),
        ));
        let session =
            TokioSession::new(actions, observer, Arc::new(TokioTime::new())).over_shared_half(half);
        (session, driver)
    };
    let before = held(&half);
    let (_first, _first_driver) = face(&half);
    let (_second, _second_driver) = face(&half);
    assert_eq!(
        held(&half),
        before,
        "a face over the half opens none of its own"
    );
    half.open_routing_spans(&[0x11, 0xaa, 0x91, 0x10]);
    assert_eq!(held(&half), before + 1, "the node opens the half's once");

    let (actions, _alone_driver) = recording_actions();
    let observer = Arc::new(crate::sync::PlainMutex::new(
        ApplicationLayerObserver::with_limits(&limits),
    ));
    let own = |observer: &crate::sync::PlainMutex<ApplicationLayerObserver>| {
        observer.with(|observer| observer.with_app(|app| app.remote_subscribers.on_decl_len()))
    };
    let alone_before = own(&observer);
    let _alone = TokioSession::new(actions, Arc::clone(&observer), Arc::new(TokioTime::new()));
    assert_eq!(
        own(&observer),
        alone_before + 1,
        "a session over its own half opens its own"
    );
}

/// A registration through one face of a node over a shared half runs, before it returns, the fire
/// its own registration staged and not the one another face's dispatch staged on the half's queue
/// before it, which that face's drain runs. Red on a `stage` that keeps no job for the open
/// registration (`DeferredFireQueue::stage`), or on a registration drain that takes the whole
/// queue (`Session::drain_registration_fires` over a shared half).
#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
#[test]
fn a_registration_over_a_shared_half_runs_its_own_fires_and_no_faces() {
    use wz_session_core::publish_options::PublishOptions;
    let half = crate::observer::shared_half();
    let limits = wz_session_core::limits::SessionLimits::defaults();
    let face = |half: &crate::observer::SharedHalf| {
        let (actions, driver) = recording_actions();
        let observer = Arc::new(crate::sync::PlainMutex::new(
            ApplicationLayerObserver::sharing(half.lock(), &limits),
        ));
        let session =
            TokioSession::new(actions, observer, Arc::new(TokioTime::new())).over_shared_half(half);
        (session, driver)
    };
    let (registrar, _registrar_driver) = face(&half);
    let (carrier, _carrier_driver) = face(&half);
    let _subscriber = carrier
        .register_subscriber_row_shared("demo/own/half", SubscribeOptions::default(), |_| {})
        .expect("the table has room for one subscriber");
    carrier.drain_deferred_fires();
    let told = Arc::new(std::sync::Mutex::new(Vec::new()));
    let staged_by_face = Arc::clone(&told);
    half.fires().stage(Box::new(move || {
        staged_by_face.lock().unwrap().push("the face's sample");
    }));
    let heard = Arc::clone(&told);
    let _row = registrar
        .declare_publisher("demo/own/half", PublishOptions::put())
        .register_matching_row(move |status| {
            heard.lock().unwrap().push(if status.matching {
                "matching"
            } else {
                "not matching"
            });
        })
        .expect("the half has room for the watch");
    assert_eq!(
        *told.lock().unwrap(),
        vec!["matching"],
        "the registration told its own listener and ran no face's fire"
    );
    assert!(
        carrier.has_pending_fires(),
        "the face's fire waits for a face's drain"
    );
    assert_eq!(carrier.drain_deferred_fires(), 1);
    assert_eq!(*told.lock().unwrap(), vec!["matching", "the face's sample"]);
}

/// A registration's staging dropped unfinished, as on a registration's early return, runs what the
/// thread staged while it was open, and a job staged after it closed is any face's again. Red on a
/// `RegistrationStaging` whose drop leaves its jobs on the queue, or one that does not put the
/// thread's staging back when it closes.
#[test]
fn a_registration_staging_dropped_unfinished_runs_its_own_fires() {
    let half = crate::observer::shared_half();
    let limits = wz_session_core::limits::SessionLimits::defaults();
    let (actions, _driver) = recording_actions();
    let observer = Arc::new(crate::sync::PlainMutex::new(
        ApplicationLayerObserver::sharing(half.lock(), &limits),
    ));
    let face =
        TokioSession::new(actions, observer, Arc::new(TokioTime::new())).over_shared_half(&half);
    let ran = Arc::new(AtomicUsize::new(0));
    let staging = face.registration_staging();
    let own = Arc::clone(&ran);
    half.fires().stage(Box::new(move || {
        own.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(
        ran.load(Ordering::SeqCst),
        0,
        "nothing runs while the registration stages"
    );
    drop(staging);
    assert_eq!(
        ran.load(Ordering::SeqCst),
        1,
        "the dropped staging ran its own fire"
    );
    assert!(!face.has_pending_fires());
    let later = Arc::clone(&ran);
    half.fires().stage(Box::new(move || {
        later.fetch_add(10, Ordering::SeqCst);
    }));
    let other = face.registration_staging();
    assert_eq!(
        face.drain_registration_fires(other),
        0,
        "a job staged before the staging opened is not its own"
    );
    assert_eq!(face.drain_deferred_fires(), 1);
    assert_eq!(ran.load(Ordering::SeqCst), 11);
}

/// A loopback publish through one face of a node over a shared half delivers to its own
/// subscriber before it returns and runs no fire another face staged on the half's queue, which
/// that face's drain runs. Red on a loopback drain that takes the whole queue
/// (`Session::drain_local_fires_if_inline` over a shared half), or on a publish that opens no
/// staging of its own (`Session::local_delivery_staging`): the face's fire would run inside it.
#[cfg(all(feature = "codec-push", feature = "pubsub-allow-loop"))]
#[test]
fn a_loopback_publish_over_a_shared_half_runs_its_own_fires_and_no_faces() {
    use wz_session_core::publish_options::PublishOptions;
    let half = crate::observer::shared_half();
    let limits = wz_session_core::limits::SessionLimits::defaults();
    let (actions, _driver) = recording_actions();
    let observer = Arc::new(crate::sync::PlainMutex::new(
        ApplicationLayerObserver::sharing(half.lock(), &limits),
    ));
    let face = TokioSession::new(actions, observer, Arc::new(TokioTime::new()))
        .with_local_delivery_drain(LocalDeliveryDrain::Caller)
        .over_shared_half(&half);
    let told = Arc::new(std::sync::Mutex::new(Vec::new()));
    let heard = Arc::clone(&told);
    let _subscriber = face
        .register_subscriber_row_shared("demo/own/loop", SubscribeOptions::default(), move |_| {
            heard.lock().unwrap().push("its own sample");
        })
        .expect("the table has room for one subscriber");
    face.drain_deferred_fires();
    let staged_by_face = Arc::clone(&told);
    half.fires().stage(Box::new(move || {
        staged_by_face.lock().unwrap().push("another face's sample");
    }));
    face.publish("demo/own/loop", b"x", PublishOptions::put())
        .expect("the loopback publish is sent");
    assert_eq!(
        *told.lock().unwrap(),
        vec!["its own sample"],
        "the publish delivered its own sample and ran no face's fire"
    );
    assert!(
        face.has_pending_fires(),
        "the other face's fire waits for a face's drain"
    );
    assert_eq!(face.drain_deferred_fires(), 1);
    assert_eq!(
        *told.lock().unwrap(),
        vec!["its own sample", "another face's sample"]
    );
}

/// A matching row one face of a node registers hears a subscriber another face registers in the
/// half they share, and its going: the registering face's row path re-judges the half's watches.
/// A row that counts as zenoh's session does also hears a subscriber that hears peers alone, which
/// the pico rule leaves out. Red on `register_subscriber_local` or `Subscriber::retire` without
/// its `reevaluate_matching` call, or on a local half that ignores `local_any_origin`
/// (`PublisherCriterion::matches_local`).
#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
#[test]
fn a_matching_row_hears_a_subscriber_another_face_registers_in_the_half() {
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    let half = crate::observer::shared_half();
    let limits = wz_session_core::limits::SessionLimits::defaults();
    let face = |half: &crate::observer::SharedHalf| {
        let (actions, driver) = recording_actions();
        let observer = Arc::new(crate::sync::PlainMutex::new(
            ApplicationLayerObserver::sharing(half.lock(), &limits),
        ));
        let session =
            TokioSession::new(actions, observer, Arc::new(TokioTime::new())).over_shared_half(half);
        (session, driver)
    };
    let (watcher, _watcher_driver) = face(&half);
    let (registrar, _registrar_driver) = face(&half);
    let told = Arc::new(std::sync::Mutex::new(Vec::new()));
    let row = |any_origin: bool, name: &'static str| {
        let told = Arc::clone(&told);
        watcher
            .declare_publisher("demo/m/half", PublishOptions::put())
            .register_matching_row_counting(any_origin, move |status| {
                told.lock().unwrap().push((name, status.matching));
            })
            .expect("the half has room for the watch")
    };
    let _pico = row(false, "pico");
    let _upstream = row(true, "upstream");
    assert!(told.lock().unwrap().is_empty(), "nothing matches yet");

    let heard = registrar
        .register_subscriber_row_shared("demo/m/half", SubscribeOptions::default(), |_| {})
        .expect("the table has room for one subscriber");
    registrar.drain_deferred_fires();
    assert_eq!(
        *told.lock().unwrap(),
        vec![("pico", true), ("upstream", true)],
        "another face's subscriber in the half flips both rows"
    );
    drop(heard);
    registrar.drain_deferred_fires();
    assert_eq!(
        told.lock().unwrap()[2..],
        [("pico", false), ("upstream", false)],
        "its going flips them back"
    );

    let _peers_alone = registrar
        .register_subscriber_row_shared(
            "demo/m/half",
            SubscribeOptions::default().with_allowed_origin(Locality::Remote),
            |_| {},
        )
        .expect("the table has room for one subscriber");
    registrar.drain_deferred_fires();
    assert_eq!(
        told.lock().unwrap()[4..],
        [("upstream", true)],
        "a subscriber that hears peers alone counts by zenoh's rule alone"
    );
}

/// A queryable row registered through one face of a node whose faces share a half answers a query
/// another face's link carried on that face's link, and its handler runs with that face as the one
/// the query arrived on. Red on a deferred query sink that keeps the registering session's route
/// (the reply would leave on the registrar's link), or a dispatch that opens no arrival span
/// (`Session::arriving`).
#[cfg(all(feature = "query-queryable", feature = "codec-response-final"))]
#[test]
fn a_shared_row_answers_a_query_on_the_link_it_came_over() {
    let half = crate::observer::shared_half();
    let limits = wz_session_core::limits::SessionLimits::defaults();
    let face = |half: &crate::observer::SharedHalf| {
        let (actions, driver) = recording_actions();
        let observer = Arc::new(crate::sync::PlainMutex::new(
            ApplicationLayerObserver::sharing(half.lock(), &limits),
        ));
        let session =
            TokioSession::new(actions, observer, Arc::new(TokioTime::new())).over_shared_half(half);
        (session, driver)
    };
    let (registrar, registrar_driver) = face(&half);
    let (carrier, carrier_driver) = face(&half);
    let arrived = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&arrived);
    let _row = registrar
        .register_queryable_row("home/**", QueryableOptions::default(), |_| {
            move |_query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                if TokioQueryHolder::arrived().is_some() {
                    seen.fetch_add(1, Ordering::SeqCst);
                }
                let _ = out.send(AnswerParts::put(b"22.5"));
            }
        })
        .expect("query-queryable on in this lane");
    let registrar_base = registrar_driver.frame_count();
    let carrier_base = carrier_driver.frame_count();
    let outcome = query_frame_outcome(make_request_query(11, "home/temp"));
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        carrier.dispatch_iteration_event(event)
    });
    assert_eq!(
        arrived.load(Ordering::SeqCst),
        1,
        "the handler ran with the carrier as the face the query arrived on"
    );
    assert_eq!(
        registrar_driver.frame_count(),
        registrar_base,
        "nothing left on the registrar's link"
    );
    assert_eq!(
        carrier_driver.frame_count() - carrier_base,
        2,
        "the Response and its ResponseFinal left on the carrier's link"
    );
    assert!(carrier_driver
        .frame_bytes(carrier_base)
        .windows(4)
        .any(|w| w == b"22.5"));
}

/// A liveliness subscriber row with history is replayed the keys alive in the half its session
/// reaches, one `Put` per key with `token_id` `0`, through the deferred queue; a row without
/// history is replayed nothing. The peer holds two tokens on one key, so a replay of the peer's
/// tokens would tell that key twice under their ids. Red on a `register_liveliness_subscriber_row`
/// that replays `face.tokens` in place of `app.token_presence.replay_to`, or that replays a row
/// registered without history.
#[cfg(all(
    feature = "liveliness-subscriber",
    feature = "liveliness-token",
    feature = "liveliness-history"
))]
#[test]
fn a_liveliness_subscriber_row_is_replayed_the_keys_alive_in_its_half() {
    use crate::declare::LivelinessSampleKind;
    use std::sync::Mutex;

    let (session, _driver) = build_session();
    for (id, key) in [(9, "live/held/a"), (10, "live/held/a"), (11, "live/held/b")] {
        let declare = wz_codecs::declare::DeclareOwned {
            header: wz_codecs::wire_const::N_MID_DECLARE,
            interest_id: Default::default(),
            extensions: Default::default(),
            body: make_decl_token(id, key),
        };
        let outcome = vec![wz_session_core::network_message::NetworkMessage::Declare(
            Box::new(declare),
        )];
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            session.dispatch_iteration_event(event)
        });
    }
    type SampleLog = Arc<Mutex<Vec<(LivelinessSampleKind, String, u64)>>>;
    let row_with = |id: u32, history: bool, log: &SampleLog| {
        let log = log.clone();
        session
            .register_liveliness_subscriber_row(
                id,
                "live/held/**",
                LivelinessSubscriberOptions::default().with_history(history),
                move |sample| {
                    log.lock().unwrap().push((
                        sample.kind,
                        sample.keyexpr.to_string(),
                        sample.token_id,
                    ));
                },
            )
            .expect("the table has room")
    };
    let told: SampleLog = Arc::new(Mutex::new(Vec::new()));
    let unasked: SampleLog = Arc::new(Mutex::new(Vec::new()));
    let _with_history = row_with(30, true, &told);
    let _without = row_with(31, false, &unasked);
    session.drain_deferred_fires();
    assert_eq!(
        *told.lock().unwrap(),
        vec![
            (LivelinessSampleKind::Put, "live/held/a".to_string(), 0),
            (LivelinessSampleKind::Put, "live/held/b".to_string(), 0)
        ],
        "one Put per key alive, under no face's token id"
    );
    assert!(
        unasked.lock().unwrap().is_empty(),
        "a row without history is replayed nothing"
    );
}

/// A session told the link of its face tells a liveliness subscriber row a peer's token only when
/// the row's links admit that face: the row limited to the face's slot and the row limited to no
/// slot are told the token's `Put`, the row limited to another slot nothing. Red on a
/// `register_liveliness_subscriber_row` that registers without `options.links()` (the other
/// slot's row told), or on a `Session::set_face_link` that does not reach the peer's token table
/// (the face's own row told nothing).
#[cfg(all(feature = "liveliness-subscriber", feature = "liveliness-token"))]
#[test]
fn a_session_told_its_face_link_tells_a_restricted_liveliness_row_only_through_it() {
    use crate::declare::LivelinessSampleKind;
    use std::sync::Mutex;
    use wz_session_core::link_restriction::{FaceLink, LinkRestriction, LinkSlot, RowLinks};

    let (session, _driver) = build_session();
    session.set_face_link(FaceLink::of(LinkSlot::new(2)));
    let only = |n: u8| RowLinks::of(LinkRestriction::only([n]).expect("one slot"));
    type Told = Arc<Mutex<Vec<LivelinessSampleKind>>>;
    let row = |id: u32, links: RowLinks, told: &Told| {
        let told = told.clone();
        session
            .register_liveliness_subscriber_row(
                id,
                "live/x/**",
                LivelinessSubscriberOptions::default().with_links(links),
                move |sample| told.lock().unwrap().push(sample.kind),
            )
            .expect("the table has room")
    };
    let (near, far, open): (Told, Told, Told) = Default::default();
    let _near = row(40, only(2), &near);
    let _far = row(41, only(1), &far);
    let _open = row(42, RowLinks::ANY, &open);
    let declare = wz_codecs::declare::DeclareOwned {
        header: wz_codecs::wire_const::N_MID_DECLARE,
        interest_id: Default::default(),
        extensions: Default::default(),
        body: make_decl_token(9, "live/x/a"),
    };
    let outcome = vec![wz_session_core::network_message::NetworkMessage::Declare(
        Box::new(declare),
    )];
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });
    session.drain_deferred_fires();
    assert_eq!(*near.lock().unwrap(), vec![LivelinessSampleKind::Put]);
    assert!(far.lock().unwrap().is_empty(), "another slot's row");
    assert_eq!(*open.lock().unwrap(), vec![LivelinessSampleKind::Put]);
}

/// A session told the link of its face delivers a peer's sample to a subscriber row only when the
/// row's links admit that face: of three rows on the key, the one limited to the face's slot and
/// the one limited to no slot are called, the one limited to another slot is not. Red on a
/// `register_subscriber_local` that registers without `options.links()` (the other slot's row
/// called).
#[cfg(all(feature = "codec-push", feature = "pubsub-put"))]
#[test]
fn a_session_told_its_face_link_delivers_a_restricted_subscriber_row_only_through_it() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wz_session_core::link_restriction::{FaceLink, LinkRestriction, LinkSlot, RowLinks};

    let (session, _driver) = build_session();
    session.set_face_link(FaceLink::of(LinkSlot::new(2)));
    let only = |n: u8| RowLinks::of(LinkRestriction::only([n]).expect("one slot"));
    let row = |links: RowLinks| {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        let row = session
            .register_subscriber_row_shared(
                "home/**",
                SubscribeOptions::default().with_links(links),
                move |_sample| {
                    seen.fetch_add(1, Ordering::SeqCst);
                },
            )
            .expect("the table has room");
        (row, calls)
    };
    let (_near_row, near) = row(only(2));
    let (_far_row, far) = row(only(1));
    let (_open_row, open) = row(RowLinks::ANY);
    let outcome = plain_puts_frame(&[(0, Some("home/a"), b"1")]);
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });
    session.drain_deferred_fires();
    assert_eq!(near.load(Ordering::SeqCst), 1, "the face's own slot");
    assert_eq!(far.load(Ordering::SeqCst), 0, "another slot's row");
    assert_eq!(open.load(Ordering::SeqCst), 1, "a row limited to no slot");
}

/// A link that refuses the `Interest` leaves the row registered and holds no announcement.
/// Red on an announce that takes the row with its refusal.
#[cfg(feature = "liveliness-subscriber")]
#[test]
fn a_liveliness_subscriber_row_survives_a_refused_interest() {
    let (session, driver) = build_session();
    let row = session
        .register_liveliness_subscriber_row(
            6,
            "live/kept",
            LivelinessSubscriberOptions::default(),
            |_| {},
        )
        .expect("the table has room for one subscriber");
    session.actions().link.tx.transport_available.close();
    assert!(
        session
            .announce_liveliness_subscriber_row(&row, 0, None)
            .is_err(),
        "a closed link refuses the interest"
    );
    assert_eq!(driver.frame_count(), 0, "nothing reached the link");
    let slots = session
        .observer()
        .lock()
        .unwrap()
        .read_app(|app_half| app_half.liveliness_subscribers.slot_count());
    assert_eq!(slots, 1, "the row stays registered");
}

/// A build without the liveliness subscriber feature holds no row. Red on a
/// `register_liveliness_subscriber_row` whose feature-off arm answers anything but
/// `FeatureDisabled`.
#[cfg(not(feature = "liveliness-subscriber"))]
#[test]
fn a_liveliness_subscriber_row_is_refused_without_the_feature() {
    let (session, driver) = build_session();
    let before = driver.frame_count();
    let refused = session.register_liveliness_subscriber_row(
        5,
        "live/row/**",
        LivelinessSubscriberOptions::default(),
        |_| {},
    );
    assert!(
        matches!(
            refused,
            Err(LivelinessSubscriberAliasError::FeatureDisabled)
        ),
        "liveliness-subscriber off must refuse typed"
    );
    assert_eq!(driver.frame_count(), before, "and send nothing");
}

/// `aggregation/subscribers`: the subscribers under one aggregate put ONE
/// `DeclSubscriber` on the wire, naming the aggregate, where they would put one
/// each; the declaration is retracted with the last of them; a subscriber no
/// aggregate includes and a session-local one are declared as before. Upstream's
/// session counts the same: one declaration per aggregate
/// (`zenoh/src/api/session.rs` @ `.aggregated_subscribers`), retracted when no
/// subscriber shares its id
/// (`zenoh/src/api/session.rs` @ `s.origin != Locality::SessionLocal && s.remote_id == sub_state.remote_id`).
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-subscriber",
    feature = "declare-undeclare",
    feature = "keyexpr-includes"
))]
#[test]
fn subscribers_under_one_aggregate_put_one_declaration_on_the_wire() {
    use crate::declaration_aggregation::DeclarationAggregation;
    use crate::owned_declare::{
        build_declare_subscriber, build_undeclare_subscriber, build_undeclare_subscriber_on_wire,
    };

    // CONTROL: without an aggregation, two subscribers on two keys are two
    // declarations.
    let (plain, plain_driver) = build_session();
    let a = plain
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .unwrap();
    let b = plain
        .declare_subscriber("home/hum", SubscribeOptions::default(), |_| {})
        .unwrap();
    assert_eq!(plain_driver.frame_count(), 2);
    std::mem::forget((a, b));

    let (session, driver) = build_session();
    session.set_declaration_aggregation(
        DeclarationAggregation::new(vec![String::from("home/**")], Vec::new()).unwrap(),
    );
    let first = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .unwrap();
    assert_eq!(
        driver.frame_count(),
        1,
        "the first subscriber declares the aggregate"
    );
    let wanted = build_declare_subscriber(
        wz_session_core::policy::DeclareQosExt::Stamped,
        first.id().as_u64(),
        0,
        Some("home/**"),
    )
    .unwrap()
    .try_as_borrowed()
    .expect("test: <=N exts by construction")
    .encode_to_vec();
    assert!(
        driver
            .frame_bytes(0)
            .windows(wanted.len())
            .any(|w| w == wanted),
        "the declaration names the aggregate under the first subscriber's id"
    );
    let second = session
        .declare_subscriber("home/hum", SubscribeOptions::default(), |_| {})
        .unwrap();
    let twin = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .unwrap();
    assert_eq!(
        driver.frame_count(),
        1,
        "two more subscribers under the aggregate, one on the same key, declare nothing"
    );
    let local = session
        .declare_subscriber(
            "home/local",
            SubscribeOptions::new().with_allowed_origin(Locality::SessionLocal),
            |_| {},
        )
        .unwrap();
    assert_eq!(
        driver.frame_count(),
        1,
        "a session-local subscriber declares nothing"
    );
    let outside = session
        .declare_subscriber("garden/soil", SubscribeOptions::default(), |_| {})
        .unwrap();
    assert_eq!(
        driver.frame_count(),
        2,
        "a key no aggregate includes is declared itself"
    );
    let wanted = build_declare_subscriber(
        wz_session_core::policy::DeclareQosExt::Stamped,
        outside.id().as_u64(),
        0,
        Some("garden/soil"),
    )
    .unwrap()
    .try_as_borrowed()
    .expect("test: <=N exts by construction")
    .encode_to_vec();
    assert!(driver
        .frame_bytes(1)
        .windows(wanted.len())
        .any(|w| w == wanted));

    let first_id = first.id().as_u64();
    drop(first);
    drop(twin);
    drop(local);
    assert_eq!(
        driver.frame_count(),
        2,
        "the declaration stands while a subscriber under it does, its maker gone or not"
    );
    drop(second);
    assert_eq!(
        driver.frame_count(),
        3,
        "the last subscriber under it retracts it"
    );
    // What the retraction names beside the id is the session's `retraction-naming`, whose
    // shapes `a_subscriber_retraction_names_its_key_only_when_the_declaring_abi_asks` holds byte
    // for byte; here it is read from the session, so the id is what is checked.
    let mut whole = wz_session_core::wireexpr_resolve::KeyexprBuf::new();
    let retraction = match session.actions().retraction_names(
        wz_session_core::declare_form::DeclaredKind::Subscriber,
        None,
        &mut whole,
    ) {
        Some((mapping_id, suffix)) => build_undeclare_subscriber_on_wire(
            wz_session_core::policy::DeclareQosExt::Stamped,
            first_id,
            mapping_id,
            suffix,
        )
        .expect("alloc carrier"),
        None => {
            build_undeclare_subscriber(wz_session_core::policy::DeclareQosExt::Stamped, first_id)
        }
    };
    let wanted = retraction
        .try_as_borrowed()
        .expect("test: <=N exts by construction")
        .encode_to_vec();
    assert!(
        driver
            .frame_bytes(2)
            .windows(wanted.len())
            .any(|w| w == wanted),
        "the retraction names the id the declaration was made under"
    );

    let again = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .unwrap();
    assert_eq!(
        driver.frame_count(),
        4,
        "a subscriber after the retraction declares the aggregate again"
    );
    std::mem::forget((again, outside));
}

/// R2290 (open-debt item 626) — build a session whose link driver reports, per
/// emitted frame, whether the observer mutex was free at that instant.
///
/// Gated as the union of the tests that use it, for the reason the fixture it
/// calls carries the same union: a `--no-default-features` subset that
/// compiles none of them must not see this as dead code under `-D warnings`.
#[cfg(any(
    all(feature = "declare-subscriber", feature = "declare-undeclare"),
    feature = "liveliness-token",
    all(feature = "query-queryable", feature = "codec-response-final")
))]
fn build_probing_session() -> (
    TokioSession,
    Arc<crate::test_fixtures::ObserverProbeLinkDriver>,
) {
    let (actions, driver) = crate::test_fixtures::probing_actions();
    let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
    let clock = Arc::new(TokioTime::new());
    (TokioSession::new(actions, observer, clock), driver)
}

/// R2290 (open-debt item 626) — the SUBSCRIBER plane's half of "a wire
/// retraction never leaves while the registry still holds what it retracts,
/// and never waits for room with the observer held".
///
/// The drive thread answers a peer's Interest under the observer mutex out of
/// `observer.subscribers`, so a retraction that left while the subscription was
/// still registered let an answer announce it afterwards (measured as a 1-2%
/// `wz-capi-pico::matching_multiface` failure delivering
/// `[true, false, true, false]`). The retraction is therefore emitted after the
/// subscription is retired. It is emitted with the observer FREE, because the
/// emit asks the link for room and may wait for it: a thread that waits for an
/// event while it holds the observer stops the drive thread that needs it, and
/// the lock-order checker refuses that wait (the stability suite found it on a
/// stream link that was full). The probe's room ask waits on a condition
/// variable, so under the checker's default mode the old order panics here too.
#[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
#[test]
fn a_routed_subscribers_wire_retract_leaves_after_its_retirement_with_the_observer_free() {
    let (session, driver) = build_probing_session();
    let sub = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .expect("remote declare against the test link succeeds");
    // Armed AFTER the declare so the population is the retract frame alone.
    driver.arm(session.observer().clone(), |obs| {
        !obs.read_app(|app_half| app_half.subscribers.is_empty())
    });
    drop(sub);

    assert_eq!(
        driver.emits(),
        vec![Some(false)],
        "exactly one frame (the UndeclSubscriber) must leave while armed, with \
         the observer mutex FREE (`None` is an emit inside the acquisition) and \
         the subscription already retired (`Some(true)` is the window a \
         concurrent interest drain re-announces into); an empty vec means no \
         retract was emitted at all"
    );
    assert_eq!(
        driver.room_asks(),
        vec![true],
        "the retract asks the link for room once, with the observer mutex free"
    );
}

/// R2290 (open-debt item 626) — the LIVELINESS-TOKEN plane's half of the same
/// property, and the reason it is here at all: the population was derived from
/// the ANSWER, not from the handle that was caught. The dispatch answers a
/// peer's Interest out of exactly two tables — `subscribers` and
/// `local_tokens` — so exactly two handles retire an entity an answer can
/// still announce, and both retire it before their retraction leaves.
#[cfg(feature = "liveliness-token")]
#[test]
fn a_liveliness_tokens_wire_retract_leaves_after_its_retirement_with_the_observer_free() {
    let (session, driver) = build_probing_session();
    let token = session
        .declare_token("group1/wz", LivelinessOptions::new())
        .expect("token declare against the test link succeeds");
    driver.arm(session.observer().clone(), |obs| {
        !obs.read_app(|app_half| app_half.local_tokens.is_empty())
    });
    drop(token);

    assert_eq!(
        driver.emits(),
        vec![Some(false)],
        "exactly one frame (the UndeclToken) must leave while armed, with the \
         observer mutex free and the token already retired — see the subscriber \
         twin"
    );
    assert_eq!(
        driver.room_asks(),
        vec![true],
        "the retract asks the link for room once, with the observer mutex free"
    );
}

/// The DRIVE LOOP's half of the same property: what a dispatch owes the peer is
/// decided under the observer and sent once the observer is let go.
///
/// A peer's standing subscriber interest makes the next subscription stage a
/// `DeclSubscriber` reply, which the next drive iteration resolves against the
/// registry and sends. The send asks the link for room and may wait for it; the
/// drive thread waiting there with the observer held stops every other thread
/// that needs the observer (a teardown, a publish's loopback leg) for as long
/// as the link stays full. The probe's room ask waits on a condition variable,
/// so under the lock-order checker's default mode a send made under the
/// observer panics here as well as failing the assertions.
#[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
#[test]
fn the_drive_loops_interest_reply_leaves_with_the_observer_free() {
    let (session, driver) = build_probing_session();
    deliver_future_subscriber_interest(&session, /*aggregate=*/ false);
    let _sub = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .expect("remote declare against the test link succeeds");
    // Armed AFTER the declare so the population is the reply the drive loop sends.
    driver.arm(session.observer().clone(), |obs| {
        !obs.read_app(|app_half| app_half.subscribers.is_empty())
    });
    drain_one_drive_iteration(&session);

    assert_eq!(
        driver.emits(),
        vec![Some(true)],
        "exactly one frame (the DeclSubscriber reply) must leave the drive \
         iteration, with the observer mutex FREE (`None` is a send inside the \
         acquisition) and the subscription it announces still registered"
    );
    assert_eq!(
        driver.room_asks(),
        vec![true],
        "the reply asks the link for room once, with the observer mutex free"
    );
}

#[cfg(feature = "declare-subscriber")]
#[test]
fn a_subscriber_on_a_text_that_is_no_key_expression_is_refused_before_anything_is_registered() {
    // Turned red by a door that announces the caller's text unjudged. The last three are texts a
    // canonizer rewrites: upstream's `keyexpr::new` refuses them, so this door does.
    let (session, driver) = build_session();
    for text in [
        "",
        "home//temp",
        "home/a?b",
        "home/$*/temp",
        "home/**/*",
        "home/**/**",
    ] {
        let result = session.declare_subscriber(text, SubscribeOptions::default(), |_| {});
        assert!(
            matches!(result, Err(SubscribeError::InvalidKeyexpr(_))),
            "{text}"
        );
    }
    assert_eq!(driver.frame_count(), 0, "nothing was announced");
    let registered = session
        .observer()
        .lock()
        .unwrap()
        .read_app(|app_half| app_half.subscribers.len());
    assert_eq!(registered, 0, "nothing was registered");
}

#[cfg(feature = "declare-subscriber")]
#[test]
fn a_subscriber_takes_a_key_a_pico_peers_canonizer_stops_on() {
    // `**/c/*` is in canon form, so it is declared as any key is. Turned red by a door that
    // refuses a key for what one peer's canonizer does with it.
    let (session, driver) = build_session();
    let declared = session.declare_subscriber("**/c/*", SubscribeOptions::default(), |_| {});
    assert!(declared.is_ok());
    assert_eq!(driver.frame_count(), 1, "the declaration left");
}

// ── R2291 (open-debt item 628) — the interest-reply stage/drain guard,
//    reached through the door the PRODUCT opens ──

/// The peer's interest id for the rollback-window tests below.
#[cfg(feature = "declare-subscriber")]
const ROLLBACK_WINDOW_INTEREST: u64 = 7;

/// Deliver a peer's standing subscriber `Interest` through the drive loop's
/// dispatch SSOT, rather than poking the registry.
///
/// FUTURE-only (`c` clear, `f` set) on purpose: a CURRENT interest answers
/// itself on arrival, and the population the tests below measure has to be
/// exactly what the declare stages afterwards. `"**"` is the interest keyexpr,
/// carried as a literal with `id = 0`, so it resolves with no peer mapping
/// installed.
///
/// `aggregate` is the whole population axis of these tests: it is the bit
/// the FUTURE answer (`SubscriberPeer::reconcile`) reads to choose between one
/// declaration under the interest's own keyexpr and one for each subscription,
/// the two ways an answer ANNOUNCES (a `Final` announces nothing).
#[cfg(feature = "declare-subscriber")]
fn deliver_future_subscriber_interest(session: &TokioSession, aggregate: bool) {
    let outcome = vec![wz_session_core::network_message::NetworkMessage::Interest(
        wz_session_core_test_support::interest_subscriber(
            ROLLBACK_WINDOW_INTEREST,
            "**",
            /*current=*/ false,
            /*future=*/ true,
            aggregate,
        ),
    )];
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });
}

/// One drive-loop iteration carrying no application message.
///
/// Not a test-only door: `dispatch_iteration_event` writes what the
/// subscription table owes the peer on EVERY iteration, which is precisely why
/// what a registration on the application thread owes is written later, by
/// the drive thread — the window the tests below are about.
#[cfg(feature = "declare-subscriber")]
fn drain_one_drive_iteration(session: &TokioSession) {
    let outcome = wz_session_core::driver_loop::DriverLoopOutcome::SideEffectOnly;
    session.dispatch_iteration_event(crate::session_glue::IterationEvent::Poll(&outcome));
}

/// R2292 (open-debt item 627) — every `DeclSubscriber.id` and
/// `UndeclSubscriber.id` this session has actually put on the wire, in emit
/// order, read back by DECODING the recorded frames.
///
/// Decoded rather than asked of the registry on purpose: these ids exist to be
/// the PEER's view of what this session declared, so the peer's own input is
/// what has to be measured. It is also what lets the tests below DERIVE the
/// aggregate's id instead of hardcoding one — a literal would pass just as
/// well if the two id counters were still separate and merely offset.
#[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
fn wire_subscriber_declarations(driver: &RecordingLinkDriver) -> (Vec<u64>, Vec<u64>) {
    let mut declared = Vec::new();
    let mut undeclared = Vec::new();
    for idx in 0..driver.frame_count() {
        let bytes = driver.frame_bytes(idx);
        let Ok(wz_session_core::inbound::InboundFrame::Frame { payload, .. }) =
            wz_session_core::inbound::parse_inbound(&bytes)
        else {
            continue;
        };
        let Ok(messages) = wz_session_core::network_message::parse_frame_payload(&payload) else {
            continue;
        };
        for message in messages {
            let wz_session_core::network_message::NetworkMessage::Declare(declare) = message else {
                continue;
            };
            match declare.body {
                wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclSubscriber(s) => {
                    declared.push(s.id)
                }
                wz_codecs::declare::DeclareOwnedVariant::CodecZenohUndeclSubscriber(u) => {
                    undeclared.push(u.id)
                }
                _ => {}
            }
        }
    }
    (declared, undeclared)
}

/// R2292 (open-debt item 627) — an aggregate declaration's own retraction,
/// through the product door and measured on the wire.
///
/// An aggregate `DeclSubscriber` stands for "some local subscription matches
/// your interest". When the last such subscription goes away that sentence
/// becomes false, and until this round wz never took it back: the peer's
/// `declared` map is keyed by id and only ever cleared wholesale on link loss,
/// so the entry survived as a GHOST remote subscriber for the life of the link
/// — a publisher's write filter stayed released against a subscriber that no
/// longer existed. zenoh emits exactly this transition
/// (`zenoh/src/net/routing/dispatcher/local_resources.rs`
/// @ `pub(crate) fn remove_simple_resource` and
/// `zenoh/src/net/routing/hat/broker/pubsub.rs`
/// @ `fn maybe_unpropagate_subscriber`, 1.10.0).
///
/// The aggregate's id is DERIVED, not written down: it is the declared id that
/// is not the subscription's. That derivation is also item 627's head sentence
/// under test — with the two id counters this round merged, both declarations
/// carried id 1 and the `find` below has nothing to return.
#[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
#[test]
fn dropping_the_last_subscription_retracts_the_aggregate_declaration_on_the_wire() {
    let (session, driver) = build_session();
    deliver_future_subscriber_interest(&session, /*aggregate=*/ true);

    let sub = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .expect("remote declare against the test link succeeds");
    let subscription_id = sub.id().as_u64();
    drain_one_drive_iteration(&session);

    let (declared, undeclared) = wire_subscriber_declarations(&driver);
    assert_eq!(
        declared.len(),
        2,
        "the subscription's own announce and the interest's aggregate reply \
         must BOTH have reached the wire, else this test has no declaration to \
         watch being retracted: {declared:?}"
    );
    assert!(
        undeclared.is_empty(),
        "nothing has been retracted yet: {undeclared:?}"
    );
    let aggregate_id = *declared.iter().find(|id| **id != subscription_id).expect(
        "the aggregate declaration must carry an id of its OWN — two \
                 counters both starting at 1 made a session announce the \
                 aggregate and the subscription under one id, and a peer keyed \
                 by id then sees ONE declaration where two were sent",
    );

    drop(sub);
    drain_one_drive_iteration(&session);

    let (_, undeclared) = wire_subscriber_declarations(&driver);
    assert_eq!(
        undeclared,
        vec![subscription_id, aggregate_id],
        "both declarations must be retracted, each exactly once and in that \
         order: the subscription by its own teardown, the aggregate because \
         the last subscription it stood for is gone"
    );
}

/// R2292 (open-debt item 627) — the DISCRIMINATOR, and the reason the rule is
/// a TRANSITION rather than "a subscription was dropped".
///
/// A second subscription still matches the peer's interest, so the aggregate
/// declaration is still TRUE and must stay standing. Retracting it here would
/// re-arm the peer's write filter against a subscriber this session still
/// holds — the same class of harm the ghost causes, in the other direction.
///
/// The sibling exists BEFORE the drop, so it is the re-check of the
/// retraction (`any_subscription_matches`, read where the retraction would be
/// written) that this pins.
#[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
#[test]
fn an_aggregate_declaration_stands_on_the_wire_while_a_sibling_still_matches() {
    let (session, driver) = build_session();
    deliver_future_subscriber_interest(&session, /*aggregate=*/ true);

    let first = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .expect("remote declare against the test link succeeds");
    let _second = session
        .declare_subscriber("home/humidity", SubscribeOptions::default(), |_| {})
        .expect("remote declare against the test link succeeds");
    let first_id = first.id().as_u64();
    drain_one_drive_iteration(&session);

    drop(first);
    drain_one_drive_iteration(&session);

    let (_, undeclared) = wire_subscriber_declarations(&driver);
    assert_eq!(
        undeclared,
        vec![first_id],
        "only the dropped subscription's own declaration may be retracted — \
         `home/humidity` still matches the interest, so the aggregate is still \
         true and retracting it would blind the peer to a subscriber this \
         session still holds"
    );
}

/// R2292 (open-debt item 627) — the window between a retraction's cause and its
/// writing.
///
/// The last matching subscription goes on the application thread, and the
/// drive thread writes what that owes the peer when it next looks. A
/// subscription declared BETWEEN those two makes the aggregate true again, and
/// a retraction written after that is a lie at the moment it is sent — the
/// identical argument R2290 made for the declare direction, in reverse. On the
/// wire it would land as `Undecl` then `Decl` for one id, and a pico
/// publisher's write filter re-arms on the `Undecl`: the puts it drops in that
/// gap are gone. The retraction is decided where it is written, against the
/// table as it is then, so the subscription declared in the window keeps it
/// unwritten.
#[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
#[test]
fn a_subscription_declared_inside_the_retraction_window_keeps_the_aggregate() {
    let (session, driver) = build_session();
    deliver_future_subscriber_interest(&session, /*aggregate=*/ true);

    let first = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .expect("remote declare against the test link succeeds");
    let first_id = first.id().as_u64();
    drain_one_drive_iteration(&session);

    // The window opens here: the retraction is STAGED, nothing has drained.
    drop(first);
    let _second = session
        .declare_subscriber("home/humidity", SubscribeOptions::default(), |_| {})
        .expect("remote declare against the test link succeeds");
    drain_one_drive_iteration(&session);

    let (_, undeclared) = wire_subscriber_declarations(&driver);
    assert_eq!(
        undeclared,
        vec![first_id],
        "the aggregate was true again before the staged retraction reached the \
         wire, so it must not be sent: emitting it here retracts a declaration \
         this session is standing behind, and the re-declare that follows does \
         not give back the puts the peer's re-armed filter drops in between"
    );
}

/// Declare a subscriber while the link is released, then stand the link
/// established again. The refusal comes from the announcement, after the local
/// registration, which is what makes it a rollback rather than a text the door
/// turns away.
#[cfg(feature = "declare-subscriber")]
fn declare_on_a_released_link(session: &TokioSession) {
    let actions = session.actions();
    actions.reset_for_reopen(actions.kernel_peer());
    let standing = || {
        let observer = session.observer();
        let held = observer.lock().unwrap();
        held.read_app(|app_half| app_half.subscribers.len())
    };
    let before = standing();
    let refused = session.declare_subscriber("home/rolled", SubscribeOptions::default(), |_| {});
    assert!(matches!(refused, Err(SubscribeError::TransportUnavailable)));
    assert_eq!(
        standing(),
        before,
        "the refused subscriber is registered no longer"
    );
    actions.enter_established();
}

/// R2291 (open-debt item 628) — THE DEFECT, through the product door, over the
/// whole population.
///
/// R2290 made `Subscriber::teardown` atomic with its wire retract, which closed
/// the UNDECLARE route into the stage/drain window. It left the DECLARE
/// ROLLBACK open: `declare_subscriber` registers the subscription LOCALLY first
/// — and that table insert stages a future-push reply against every standing
/// interest the new pattern matches — then unregisters it again when the link
/// refuses the announcement (the `announce_subscriber` `Err` arm in
/// this module), as one between its release and its re-establishment does. Nothing makes that pair atomic, so a staged reply can outlive
/// a subscription that was never announced at all.
///
/// R2290's four witnesses opened the window by calling
/// `subscribers.unregister` themselves. This one lets the product open it.
///
/// The population is the interest's `aggregate` BIT, driven over both of its
/// inhabitants rather than over a list somebody typed: that bit is what the
/// FUTURE answer reads to pick between its two ways of announcing, and they
/// answer from DIFFERENT facts — the aggregate one from whether any
/// subscription matches the interest's keyexpr, the concrete one from each
/// subscription — so covering one says nothing about the other. `covered` is asserted because a loop that ran zero
/// times would satisfy every assertion inside it.
///
/// Each half is kept honest by its own vehicle proof below.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_rolled_back_declare_leaves_no_reply_on_the_wire_for_either_interest_kind() {
    let mut covered = 0usize;
    for aggregate in [false, true] {
        let (session, driver) = build_session();
        deliver_future_subscriber_interest(&session, aggregate);

        declare_on_a_released_link(&session);
        let before_drain = driver.frame_count();

        drain_one_drive_iteration(&session);

        assert_eq!(
            driver.frame_count(),
            before_drain,
            "the rolled-back declare staged a reply against the peer's standing \
             interest and the drain emitted it — a DeclSubscriber announcing a \
             subscription this session never had and never will, which re-arms \
             the peer's write filter for the life of the link (aggregate = \
             {aggregate})"
        );
        covered += 1;
    }
    assert_eq!(
        covered, 2,
        "both inhabitants of the interest's aggregate bit must be driven — a \
         loop that ran fewer times proves nothing about the arm it skipped"
    );
}

/// R2291 (open-debt item 628) — the AGGREGATE half, with a match the peer was not told of.
///
/// Same peer interest, same rejected declare as the test above; one difference
/// — an unrelated subscription on `home/temp` is live across the whole window.
/// It was registered before the peer's FUTURE interest, so the peer is told
/// nothing of it, and the rejected declare is registered and withdrawn before
/// the next drive iteration looks: a subscription that came and went between
/// two looks is announced to no interest, whatever else matches the interest's
/// keyexpr, so no frame leaves.
///
/// The CONTROL is an accepted declare under the same interest: the next drive
/// iteration writes its aggregate declaration, one frame. Without it the first
/// assertion would pass on a FUTURE answer that never fires.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_rolled_back_declare_announces_nothing_to_an_aggregate_interest_a_live_subscription_matches() {
    let (session, driver) = build_session();
    let _live = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .expect("remote declare against the test link succeeds");
    deliver_future_subscriber_interest(&session, /*aggregate=*/ true);

    declare_on_a_released_link(&session);
    let before_drain = driver.frame_count();
    drain_one_drive_iteration(&session);
    assert_eq!(
        driver.frame_count(),
        before_drain,
        "the rolled-back declare was announced to the peer's aggregate interest: \
         a declaration for a subscription this session never had"
    );

    let _accepted = session
        .declare_subscriber("home/humidity", SubscribeOptions::default(), |_| {})
        .expect("remote declare against the test link succeeds");
    let before_control = driver.frame_count();
    drain_one_drive_iteration(&session);
    assert_eq!(
        driver.frame_count(),
        before_control + 1,
        "CONTROL: a subscription declared after the peer's aggregate FUTURE \
         interest is announced by one aggregate declaration"
    );
}

/// R2291 (open-debt item 628) — the CONCRETE half's VEHICLE PROOF.
///
/// The aggregate proof above cannot be mirrored arm-for-arm: a `Concrete` reply
/// resolves by SUBSCRIPTION ID, so once the rollback has removed that id no
/// live sibling can make it resolve, and there is no way to show the rejected
/// declare's own concrete item reaching the wire. What CAN be shown is that the
/// FUTURE answer fires at all for a concrete interest — the concrete half of
/// `SubscriberPeer::reconcile` — by declaring a keyexpr the gate ACCEPTS under
/// the same standing interest and watching the future push leave on the next
/// drive iteration.
///
/// Without this, a FUTURE answer that silently wrote nothing on the concrete
/// branch would leave the concrete half of the test above green for the wrong
/// reason.
///
/// The frame counted here is the FUTURE push, not the declare's own announce:
/// the baseline is taken after the declare has returned, and the drain is a
/// separate drive iteration.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_surviving_declare_emits_its_concrete_future_push() {
    let (session, driver) = build_session();
    deliver_future_subscriber_interest(&session, /*aggregate=*/ false);

    let _live = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .expect("remote declare against the test link succeeds");
    let before_drain = driver.frame_count();

    drain_one_drive_iteration(&session);

    assert_eq!(
        driver.frame_count(),
        before_drain + 1,
        "a subscription declared AFTER a peer's FUTURE concrete interest must \
         stage exactly one unsolicited DeclSubscriber and the drain must emit \
         it — no frame here means the concrete staging branch never fires, and \
         the concrete half of the rollback test above is vacuous"
    );
}

#[cfg(all(feature = "declare-subscriber", feature = "pubsub-allow-loop"))]
#[test]
fn declared_subscriber_fires_on_loopback_publish() {
    let (session, _driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let _sub = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), move |_sample| {
            fired_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("remote declare against the test link succeeds");

    session
        .publish(
            "home/temp",
            b"22.5",
            PublishOptions::put().with_locality(Locality::SessionLocal),
        )
        .unwrap();
    assert_eq!(fired.load(Ordering::SeqCst), 1);
}

#[cfg(all(feature = "codec-push", feature = "pubsub-allow-loop"))]
#[test]
fn subscriber_drop_auto_unregisters() {
    let (session, _driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    {
        let _sub = session
            .declare_subscriber("home/temp", SubscribeOptions::default(), move |_| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            })
            .expect("remote declare against the test link succeeds");
        // First publish fires.
        session
            .publish(
                "home/temp",
                b"21.0",
                PublishOptions::put().with_locality(Locality::SessionLocal),
            )
            .unwrap();
        assert_eq!(fired.load(Ordering::SeqCst), 1);
    } // Subscriber drops here -> auto-unregister
      // Second publish must NOT fire — the callback is gone.
    session
        .publish(
            "home/temp",
            b"22.0",
            PublishOptions::put().with_locality(Locality::SessionLocal),
        )
        .unwrap();
    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "Drop auto-unregistered the callback"
    );
}

#[test]
fn subscriber_undeclare_returns_true_and_skips_drop() {
    let (session, _driver) = build_session();
    let sub = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .expect("remote declare against the test link succeeds");
    let removed = sub.undeclare();
    assert!(removed, "first undeclare returns true");
    // Empty registry: subsequent publish fires no callback (no panic).
    session
        .publish(
            "home/temp",
            b"22.0",
            PublishOptions::put().with_locality(Locality::SessionLocal),
        )
        .unwrap();
}

#[test]
fn declare_subscriber_with_locality_remote_skips_loopback_publish() {
    let (session, _driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let _sub = session
        .declare_subscriber(
            "home/temp",
            SubscribeOptions::new().with_allowed_origin(Locality::Remote),
            move |_| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("remote declare against the test link succeeds");

    session
        .publish(
            "home/temp",
            b"22.5",
            PublishOptions::put().with_locality(Locality::SessionLocal),
        )
        .unwrap();
    assert_eq!(
        fired.load(Ordering::SeqCst),
        0,
        "Remote-only subscriber must NOT fire on loopback publish"
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "codec-push",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "pubsub-allow-loop"
))]
#[test]
fn declare_subscriber_aliased_resolves_literal_at_declare_time() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");

    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let sub = session
        .declare_subscriber_aliased(7, None, SubscribeOptions::default(), move |_| {
            fired_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("declared mapping resolves");
    assert_eq!(
        sub.keyexpr(),
        "home/temp",
        "resolved literal stored on handle"
    );

    session
        .publish(
            "home/temp",
            b"22.5",
            PublishOptions::put().with_locality(Locality::SessionLocal),
        )
        .unwrap();
    assert_eq!(fired.load(Ordering::SeqCst), 1);
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "declare-subscriber"
))]
#[test]
fn declare_subscriber_aliased_with_inline_suffix_composes_literal() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let sub = session
        .declare_subscriber_aliased(7, Some("/kitchen"), SubscribeOptions::default(), |_| {})
        .expect("declared mapping resolves");
    assert_eq!(sub.keyexpr(), "home/temp/kitchen");
}

/// R2959 — the aliased subscriber is ANNOUNCED on its alias. It used to be
/// announced on the resolved literal, which put the declared keyexpr's text
/// back on the wire; the absence of that text is the assertion, so the old
/// behaviour reds here rather than passing on a frame that merely exists.
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "declare-subscriber"
))]
#[test]
fn declare_subscriber_aliased_announces_the_alias_not_the_literal() {
    let (session, driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    mark_session_established(&session);
    let baseline = driver.frame_count();
    let _sub = session
        .declare_subscriber_aliased(7, Some("/kitchen"), SubscribeOptions::default(), |_| {})
        .expect("declared mapping resolves");
    assert_eq!(driver.frame_count(), baseline + 1, "one Declare frame");
    let frame = driver.frame_bytes(baseline);
    let carries = |needle: &[u8]| frame.windows(needle.len()).any(|w| w == needle);
    assert!(carries(b"/kitchen"), "the suffix rides the alias");
    assert!(
        !carries(b"home/temp"),
        "the declared prefix is named by its id, never spelled out again"
    );
}

/// R2959 — the queryable twin of the subscriber test above.
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "declare-queryable",
    feature = "query-queryable"
))]
#[test]
fn declare_queryable_aliased_announces_the_alias_not_the_literal() {
    let (session, driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    mark_session_established(&session);
    let baseline = driver.frame_count();
    let _qbl = session
        .declare_queryable_aliased(7, Some("/*/x"), QueryableOptions::default(), |_, _| {})
        .expect("declared mapping resolves");
    assert_eq!(driver.frame_count(), baseline + 1, "one Declare frame");
    let frame = driver.frame_bytes(baseline);
    let carries = |needle: &[u8]| frame.windows(needle.len()).any(|w| w == needle);
    assert!(carries(b"/*/x"), "the suffix rides the alias");
    assert!(
        !carries(b"home/temp"),
        "the declared prefix is named by its id, never spelled out again"
    );
}

/// What a session put on the wire as `Declare` messages from frame `from` on, as
/// `(interest id the declare answers, text naming its body)`, in emit order.
///
/// Decoded from the recorded frames, so the peer's own input is what is measured.
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-queryable",
    feature = "declare-final",
    feature = "query-queryable",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
fn wire_declares_since(driver: &RecordingLinkDriver, from: usize) -> Vec<(Option<u64>, String)> {
    use wz_codecs::declare::DeclareOwnedVariant as Body;
    let mut seen = Vec::new();
    for idx in from..driver.frame_count() {
        let bytes = driver.frame_bytes(idx);
        let Ok(wz_session_core::inbound::InboundFrame::Frame { payload, .. }) =
            wz_session_core::inbound::parse_inbound(&bytes)
        else {
            continue;
        };
        let Ok(messages) = wz_session_core::network_message::parse_frame_payload(&payload) else {
            continue;
        };
        for message in messages {
            let wz_session_core::network_message::NetworkMessage::Declare(declare) = message else {
                continue;
            };
            let body = match &declare.body {
                Body::CodecZenohDeclQueryable(q) => format!("queryable {}", q.id),
                Body::CodecZenohDeclFinal(_) => "final".to_string(),
                _ => "other".to_string(),
            };
            seen.push((declare.interest_id.into_option(), body));
        }
    }
    seen
}

/// A peer's QUERYABLE interest, arriving after the link is up, is answered on the
/// wire with the queryable stamped with the interest's id and then the final.
///
/// This is the answer zenoh-pico's querier waits for: its write filter opens only
/// on a `DeclQueryable` that carries the filter's interest id (or on an
/// unsolicited one the library happens to process first), and until it opens the
/// library drops the query locally and reports success. wz answered subscriber
/// and token interests and not this one, so a pico querier whose first query went
/// out before wz's unsolicited declaration was read was never answered at all.
/// The test is the timing-independent form of that failure: it fixes the order,
/// the interest after the declaration, and reads the reply back off the wire.
///
/// The interest is the one pico sends for a client querier: queryables, CURRENT
/// and FUTURE, AGGREGATE, keyed by a literal. An aggregate reply is announced
/// under the interest's own key, which pico associates by key equality.
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-queryable",
    feature = "declare-final",
    feature = "query-queryable",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
#[test]
fn a_peers_queryable_interest_is_answered_with_the_queryable_and_a_final_on_the_wire() {
    use wz_session_core::interest_build::{build_interest_kinds_with_aggregate, InterestKinds};

    let (session, driver) = build_session();
    mark_session_established(&session);
    let _queryable = session
        .declare_queryable("lat", QueryableOptions::default(), |_, _| {})
        .expect("a literal key declares");
    let baseline = driver.frame_count();

    let interest = build_interest_kinds_with_aggregate(
        /*interest_id=*/ 7,
        InterestKinds::QUERYABLES,
        /*current=*/ true,
        /*future=*/ true,
        /*aggregate=*/ true,
        /*keyexpr_mapping_id=*/ 0,
        Some("lat"),
    )
    .expect("a literal key builds");
    let outcome = vec![wz_session_core::network_message::NetworkMessage::Interest(
        interest,
    )];
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });
    let idle = wz_session_core::driver_loop::DriverLoopOutcome::SideEffectOnly;
    session.dispatch_iteration_event(crate::session_glue::IterationEvent::Poll(&idle));

    let answers = wire_declares_since(&driver, baseline);
    assert_eq!(
        answers.len(),
        2,
        "the answer is the queryable and then the final, and nothing else: {answers:?}"
    );
    assert_eq!(
        answers[0].0,
        Some(7),
        "the queryable must carry the interest's id, or the peer's filter never \
         opens on it: {answers:?}"
    );
    assert!(
        answers[0].1.starts_with("queryable "),
        "the first answer is the queryable declaration: {answers:?}"
    );
    assert_eq!(
        answers[1],
        (Some(7), "final".to_string()),
        "the interest ends with the final carrying its id: {answers:?}"
    );
}

/// A unicast session answers its peer's Interest only under its `interest-answer` policy: under
/// zenoh's value (on) the queryable the Interest reaches and its Final go on the wire, and under
/// zenoh-pico's (off) nothing does, as zenoh-pico's unicast session answers none. Red on
/// `dispatch_iteration_event_with` not dropping the Interest unread where the policy is off, or
/// dropping it where it is on.
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-queryable",
    feature = "declare-final",
    feature = "query-queryable",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
#[test]
fn a_unicast_session_answers_a_peers_interest_only_under_its_interest_answer_policy() {
    use wz_session_core::interest_build::{build_interest_kinds_with_aggregate, InterestKinds};
    use wz_session_core::policy::{Original, SessionPolicy};

    for (original, answers) in [(Original::Zenoh, true), (Original::ZenohPico, false)] {
        let policy = SessionPolicy::of_original(original);
        if policy.interest_answer() != answers {
            // The build's domain leaves zenoh's value out, so zenoh's snapshot is the other one.
            continue;
        }
        let (session, driver) = build_session_under(policy);
        mark_session_established(&session);
        let _queryable = session
            .declare_queryable("lat", QueryableOptions::default(), |_, _| {})
            .expect("a literal key declares");
        let baseline = driver.frame_count();
        let interest = build_interest_kinds_with_aggregate(
            /*interest_id=*/ 7,
            InterestKinds::QUERYABLES,
            /*current=*/ true,
            /*future=*/ false,
            /*aggregate=*/ false,
            /*keyexpr_mapping_id=*/ 0,
            Some("lat"),
        )
        .expect("a literal key builds");
        let outcome = vec![wz_session_core::network_message::NetworkMessage::Interest(
            interest,
        )];
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            session.dispatch_iteration_event(event)
        });
        let idle = wz_session_core::driver_loop::DriverLoopOutcome::SideEffectOnly;
        session.dispatch_iteration_event(crate::session_glue::IterationEvent::Poll(&idle));

        let answered = wire_declares_since(&driver, baseline);
        if answers {
            assert_eq!(
                answered.last(),
                Some(&(Some(7), "final".to_string())),
                "{original:?}: the Interest is answered and ends with its final: {answered:?}"
            );
        } else {
            assert!(
                answered.is_empty(),
                "{original:?}: a session that answers no Interest sends nothing: {answered:?}"
            );
        }
    }
}

/// A session keeps a row of its peer's subscriber Interest where it answers its peer or its
/// `interest-future` policy is on, zenoh's values, and keeps none under zenoh-pico's, as the
/// cooperative engine's sessions are told. Red on `Session::new` not telling the tables.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_session_keeps_its_peers_interests_only_under_its_policies() {
    use wz_session_core::policy::{Original, SessionPolicy};
    use wz_session_core::pubsub::LocalSubscribers;
    for (original, keeps) in [(Original::Zenoh, true), (Original::ZenohPico, false)] {
        let policy = SessionPolicy::of_original(original);
        if (policy.interest_future() || policy.interest_answer()) != keeps {
            // The build's domain leaves zenoh's values out, so zenoh's snapshot keeps none.
            continue;
        }
        let (session, _driver) = build_session_under(policy);
        let kept = session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app| LocalSubscribers::keeps_interests(app.subscribers));
        assert_eq!(kept, keeps, "{original:?}");
    }
}

/// [`build_session`] under the session's `retraction-naming` at `value`, or none where the
/// build's domain leaves `value` out, which the session's policy then refuses. The build decides
/// the policy: a build that allows only upstream's `none` judges that value alone, and the leg
/// that allows every value (`WZ_POLICY_RETRACTION_NAMING_ALLOWS_*`) judges `declared` too.
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "declare-undeclare",
    any(
        feature = "liveliness-token",
        feature = "declare-subscriber",
        all(feature = "declare-queryable", feature = "query-queryable")
    )
))]
fn build_session_naming_retractions(
    value: wz_session_core::policy::RetractionNaming,
) -> Option<(TokioSession, Arc<RecordingLinkDriver>)> {
    use wz_session_core::policy::RetractionNaming;
    use wz_session_core::policy_binding::PolicyValue;
    let mut params = fixture_session_init_params();
    let selected = params.policy.select_retraction_naming(value);
    if !<RetractionNaming as PolicyValue>::DOMAIN.contains(value) {
        assert!(selected.is_err(), "{value:?} is outside the build's domain");
        return None;
    }
    assert!(selected.is_ok(), "{value:?} is inside the build's domain");
    Some(session_over(recording_actions_with_params(params)))
}

/// R2959 — a token's retraction names its key only when asked, and then in the
/// form it was declared with, under `retraction-naming` = `declared`; under
/// upstream's `none` it goes by its id alone either way. Both arms are checked
/// byte for byte against the builders, so neither can pass by the other's frame.
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "liveliness-token",
    feature = "declare-undeclare"
))]
#[test]
fn a_token_retraction_names_its_key_only_when_the_declaring_abi_asks() {
    use crate::owned_declare::{build_undeclare_token, build_undeclare_token_on_wire};
    use wz_session_core::policy::RetractionNaming;
    for (value, names_the_key) in [
        (RetractionNaming::None, false),
        (RetractionNaming::None, true),
        (RetractionNaming::Declared, false),
        (RetractionNaming::Declared, true),
    ] {
        let Some((session, driver)) = build_session_naming_retractions(value) else {
            continue;
        };
        session
            .actions()
            .send_declare_keyexpr(7, "home/token")
            .expect("hardcoded canonical literal keyexpr");
        mark_session_established(&session);
        let token = session
            .declare_token_aliased(
                7,
                None,
                LivelinessOptions::new().with_retraction_naming_the_key(names_the_key),
            )
            .expect("declared mapping resolves");
        let id = token.id();
        let before = driver.frame_count();
        drop(token);
        assert_eq!(driver.frame_count(), before + 1, "one retraction frame");
        let frame = driver.frame_bytes(before);
        let declare = if names_the_key && value == RetractionNaming::Declared {
            build_undeclare_token_on_wire(
                wz_session_core::policy::DeclareQosExt::Stamped,
                id,
                7,
                "",
            )
            .expect("alloc carrier")
        } else {
            build_undeclare_token(wz_session_core::policy::DeclareQosExt::Stamped, id)
        };
        let expected = declare
            .try_as_borrowed()
            .expect("test: <=N exts by construction")
            .encode_to_vec();
        assert!(
            frame.windows(expected.len()).any(|w| w == expected),
            "{value:?}, names_the_key={names_the_key}: the retraction is not the expected shape"
        );
    }
}

/// R2968 — a subscriber's retraction names a key only when the declaring ABI
/// hands it one, and then that key, which need not be the one it announced on,
/// under `retraction-naming` = `declared`; under upstream's `none` it goes
/// beside an empty key either way. Both arms are checked byte for byte against
/// the builders, so neither can pass by the other's frame.
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-undeclare"
))]
#[test]
fn a_subscriber_retraction_names_its_key_only_when_the_declaring_abi_asks() {
    use crate::owned_declare::{build_undeclare_subscriber, build_undeclare_subscriber_on_wire};
    use wz_session_core::policy::RetractionNaming;
    let names = RetractionName {
        mapping_id: 8,
        suffix: "/**".to_owned(),
    };
    let empty = RetractionName {
        mapping_id: 0,
        suffix: String::new(),
    };
    for (value, named) in [
        (RetractionNaming::None, None),
        (RetractionNaming::None, Some(names.clone())),
        (RetractionNaming::Declared, None),
        (RetractionNaming::Declared, Some(names.clone())),
    ] {
        let Some((session, driver)) = build_session_naming_retractions(value) else {
            continue;
        };
        session
            .actions()
            .send_declare_keyexpr(7, "home/temp")
            .expect("hardcoded canonical literal keyexpr");
        mark_session_established(&session);
        // Announced on 7, retracted naming 8: pico's two keys for one
        // subscriber (`z_declare_subscriber` announces the caller's key and
        // retracts the subscription's own).
        let sub = session
            .declare_subscriber_aliased(
                7,
                None,
                SubscribeOptions::default().with_retraction_naming(named.clone()),
                |_| {},
            )
            .expect("declared mapping resolves");
        let id = sub.id().as_u64();
        let before = driver.frame_count();
        drop(sub);
        assert_eq!(driver.frame_count(), before + 1, "one retraction frame");
        let frame = driver.frame_bytes(before);
        let on_wire = match value {
            RetractionNaming::None => Some(&empty),
            _ => named.as_ref(),
        };
        let declare = match on_wire {
            Some(key) => build_undeclare_subscriber_on_wire(
                wz_session_core::policy::DeclareQosExt::Stamped,
                id,
                key.mapping_id,
                &key.suffix,
            )
            .expect("alloc carrier"),
            None => build_undeclare_subscriber(wz_session_core::policy::DeclareQosExt::Stamped, id),
        };
        let expected = declare
            .try_as_borrowed()
            .expect("test: <=N exts by construction")
            .encode_to_vec();
        assert!(
            frame.windows(expected.len()).any(|w| w == expected),
            "{value:?}, named={named:?}: the retraction is not the expected shape"
        );
    }
}

/// R2968 — the queryable twin of the subscriber test above, under each value
/// the build allows.
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "declare-queryable",
    feature = "query-queryable",
    feature = "declare-undeclare"
))]
#[test]
fn a_queryable_retraction_names_its_key_only_when_the_declaring_abi_asks() {
    use crate::owned_declare::{build_undeclare_queryable, build_undeclare_queryable_on_wire};
    use wz_session_core::policy::RetractionNaming;
    let names = RetractionName {
        mapping_id: 7,
        suffix: "/*/x".to_owned(),
    };
    let empty = RetractionName {
        mapping_id: 0,
        suffix: String::new(),
    };
    for (value, named) in [
        (RetractionNaming::None, None),
        (RetractionNaming::None, Some(names.clone())),
        (RetractionNaming::Declared, None),
        (RetractionNaming::Declared, Some(names.clone())),
    ] {
        let Some((session, driver)) = build_session_naming_retractions(value) else {
            continue;
        };
        session
            .actions()
            .send_declare_keyexpr(7, "home/temp")
            .expect("hardcoded canonical literal keyexpr");
        mark_session_established(&session);
        let qbl = session
            .declare_queryable_aliased(
                7,
                Some("/*/x"),
                QueryableOptions::default().with_retraction_naming(named.clone()),
                |_, _| {},
            )
            .expect("declared mapping resolves");
        let id = qbl.id().as_u64();
        let before = driver.frame_count();
        drop(qbl);
        assert_eq!(driver.frame_count(), before + 1, "one retraction frame");
        let frame = driver.frame_bytes(before);
        let on_wire = match value {
            RetractionNaming::None => Some(&empty),
            _ => named.as_ref(),
        };
        let declare = match on_wire {
            Some(key) => build_undeclare_queryable_on_wire(
                wz_session_core::policy::DeclareQosExt::Stamped,
                id,
                key.mapping_id,
                &key.suffix,
            )
            .expect("alloc carrier"),
            None => build_undeclare_queryable(wz_session_core::policy::DeclareQosExt::Stamped, id),
        };
        let expected = declare
            .try_as_borrowed()
            .expect("test: <=N exts by construction")
            .encode_to_vec();
        assert!(
            frame.windows(expected.len()).any(|w| w == expected),
            "{value:?}, named={named:?}: the retraction is not the expected shape"
        );
    }
}

#[test]
fn declare_subscriber_aliased_unknown_mapping_returns_err() {
    let (session, _driver) = build_session();
    let err = session.declare_subscriber_aliased(99, None, SubscribeOptions::default(), |_| {});
    assert!(
        matches!(err, Err(SubscribeAliasError::UnknownMapping(99))),
        "expected Err(UnknownMapping(99))"
    );
    // Registry stays empty.
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.subscribers.len()),
        0,
        "no subscriber registered on declare failure"
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "codec-push",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-undeclare",
    feature = "pubsub-allow-loop"
))]
#[test]
fn declare_subscriber_aliased_survives_mapping_retract_after_declare() {
    // Mapping resolved at declare time; later send_undeclare_kexpr
    // must not affect the already-registered subscriber (zenoh-pico
    // _z_register_subscription mirror: resolution happens once).
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let _sub = session
        .declare_subscriber_aliased(7, None, SubscribeOptions::default(), move |_| {
            fired_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("declared mapping resolves");

    // Retract the mapping.
    let _ = session.actions().send_undeclare_kexpr(7);

    // Publish on the literal — subscriber still fires (already
    // registered against the resolved literal).
    session
        .publish(
            "home/temp",
            b"22.5",
            PublishOptions::put().with_locality(Locality::SessionLocal),
        )
        .unwrap();
    assert_eq!(fired.load(Ordering::SeqCst), 1);
}

#[test]
fn subscribe_alias_error_display_message_hints_remediation() {
    let err = SubscribeAliasError::UnknownMapping(42);
    let msg = format!("{err}");
    assert!(msg.contains("42"));
    assert!(msg.contains("send_declare_keyexpr"));
}

// ── R311y331 query-get OFF-arm NEG trio ──
//
// `Session::query{,_aliased,_aliased_auto}` are the atom's whole initiator
// surface and all three carry a `not(query-get)` arm returning
// `QueryAliasError::FeatureDisabled`. Until now those three arms were the ONLY
// `not(feature = "query-get")` sites in the tree and ZERO tests carried that
// gate — the atom's OFF behaviour was compile-checked and never run, which is
// what held `query-get` at PARTIAL in R311y330.
//
// The standard is this repo's, not an imported one: `session_glue.rs:1445-1452`
// (R311hw / R311hx) rules that a footprint/compile proof "does NOT prove the
// consumer-side signature-stable emit path BEHAVES correctly when off", and each
// guard must pin BOTH the typed `Err` AND `frame_count()`. Seven sibling atoms
// (transport-batching / declare-keyexpr / declare-queryable / declare-subscriber
// / declare-token / declare-interest / codec-push) already run their OFF guards
// on the `queryable-only` subset — the very lane where query-get is off. These
// three close that asymmetry; they need no new lane, they ride that row.
//
// Frame count is asserted as a DELTA, not `== 0`: `build_session()`'s set-up is
// free to emit, and pinning an absolute would make the guard a hostage to it.

#[cfg(not(feature = "query-get"))]
#[test]
fn query_rejects_typed_and_emits_nothing_when_query_get_off() {
    let (session, driver) = build_session();
    let before = driver.frame_count();

    let r = session.query("home/temp", QueryOptions::get(), |_| {}, |_| {});

    assert!(
        matches!(r, Err(QueryAliasError::FeatureDisabled)),
        "query-get off must reject typed, not silently no-op",
    );
    assert_eq!(
        driver.frame_count(),
        before,
        "a rejected get must put NO Request(Query) on the wire",
    );
}

#[cfg(not(feature = "query-get"))]
#[test]
fn query_aliased_rejects_typed_and_emits_nothing_when_query_get_off() {
    let (session, driver) = build_session();
    let before = driver.frame_count();

    let r = session.query_aliased(7, None, "home/temp", QueryOptions::get(), |_| {}, |_| {});

    assert!(
        matches!(r, Err(QueryAliasError::FeatureDisabled)),
        "query-get off must reject the aliased get typed",
    );
    assert_eq!(
        driver.frame_count(),
        before,
        "a rejected aliased get must put NO Request(Query) on the wire",
    );
}

#[cfg(not(feature = "query-get"))]
#[test]
fn query_aliased_auto_rejects_typed_and_emits_nothing_when_query_get_off() {
    let (session, driver) = build_session();
    let before = driver.frame_count();

    let r = session.query_aliased_auto(7, None, QueryOptions::get(), |_| {}, |_| {});

    assert!(
        matches!(r, Err(QueryAliasError::FeatureDisabled)),
        "query-get off must reject the auto-aliased get typed",
    );
    assert_eq!(
        driver.frame_count(),
        before,
        "a rejected auto-aliased get must put NO Request(Query) on the wire",
    );
}

// ── R246 Queryable + QueryableOptions + declare_queryable{,_aliased} ──

/// R311y330 NEG — the `query-queryable` drop proof the atom never had.
///
/// Until now the atom's OFF arms (`mod.rs` `not(query-queryable)`: the two
/// `FeatureDisabled` rejects + the loopback-fan elision) were only ever
/// COMPILED — by C1h / C4b / C1g and by the hosted E2 `wz-e2e-zget` binary —
/// and the OFF *behaviour* rested on that e2e alone. `tests.rs` said so itself,
/// on `query_session_local_with_no_queryable_finalises_inline_with_zero_replies`
/// below: "a query-queryable-OFF UNIT run is blocked until the test-support
/// dev-dep stops force-enabling default features (the C1j isolation carry)".
///
/// That carry is STALE, measured not argued: the textbook fix already landed —
/// this file's fixtures come from the crate-LOCAL `crate::test_fixtures`
/// (`:15`), and the only sibling import (`fixture_session_init_params`, `:18`)
/// returns a shared `wz-session-core` type that is safe across the dev-dep
/// cycle. `cargo test -p wz-runtime-tokio --no-default-features --features
/// <C1j's zget-reply-only row>` compiles and runs 126 unit tests with
/// `query-queryable` OFF. Nothing was blocking the proof but the note claiming
/// it was blocked.
///
/// Pins BOTH halves of the contract, because the reject alone is the weaker
/// claim: the surface stays signature-stable and rejects typed, AND it emits
/// NO wire frame — an OFF build must not announce a queryable it cannot serve.
/// R311g1 NEG shape, same as `remote_subscriber_listener_rejects_typed_when_
/// feature_off`.
#[cfg(not(feature = "query-queryable"))]
#[test]
fn declare_queryable_rejects_typed_and_emits_nothing_when_feature_off() {
    let (session, driver) = build_session();
    let before = driver.frame_count();

    let r = session.declare_queryable("home/temp", QueryableOptions::default(), |_, _| {});

    assert!(
        matches!(r, Err(QueryableError::FeatureDisabled)),
        "query-queryable off must reject typed, not silently no-op",
    );
    assert_eq!(
        driver.frame_count(),
        before,
        "a rejected declare must announce NOTHING on the wire",
    );
}

/// R311y330 NEG — the aliased twin of
/// `declare_queryable_rejects_typed_and_emits_nothing_when_feature_off`.
/// Its own OFF arm is a separate `not(query-queryable)` site with a separate
/// error type, so it needs its own guard: a sibling covered by its neighbour's
/// proof is exactly the asymmetry this round's predecessor (R311y329) was spent
/// paying off.
#[cfg(not(feature = "query-queryable"))]
#[test]
fn declare_queryable_aliased_rejects_typed_and_emits_nothing_when_feature_off() {
    let (session, driver) = build_session();
    let before = driver.frame_count();

    let r = session.declare_queryable_aliased(7, None, QueryableOptions::default(), |_, _| {});

    assert!(
        matches!(r, Err(QueryableAliasError::FeatureDisabled)),
        "query-queryable off must reject the aliased declare typed",
    );
    assert_eq!(
        driver.frame_count(),
        before,
        "a rejected aliased declare must announce NOTHING on the wire",
    );
}

#[test]
fn queryable_options_default_is_any_locality() {
    let opts = QueryableOptions::default();
    assert_eq!(opts.allowed_origin, Locality::Any);
}

#[test]
fn queryable_options_with_allowed_origin_pins_locality() {
    let opts = QueryableOptions::new().with_allowed_origin(Locality::SessionLocal);
    assert_eq!(opts.allowed_origin, Locality::SessionLocal);
}

#[test]
fn queryable_options_with_complete_pins_completeness() {
    // R311up — the BestMatching producer signal. Default is incomplete; the
    // builder pins it and composes with the locality builder.
    assert!(
        !QueryableOptions::new().complete,
        "default queryable is incomplete"
    );
    let opts = QueryableOptions::new()
        .with_allowed_origin(Locality::Remote)
        .with_complete(true);
    assert!(opts.complete, "with_complete pins the flag");
    assert_eq!(
        opts.allowed_origin,
        Locality::Remote,
        "the two builders compose"
    );
}

#[cfg(feature = "query-queryable")]
#[test]
fn declare_queryable_returns_handle_with_keyexpr_and_options() {
    let (session, _driver) = build_session();
    let q = session
        .declare_queryable(
            "home/temp",
            QueryableOptions::new().with_allowed_origin(Locality::SessionLocal),
            |_query, _responder| {},
        )
        .expect("query-queryable feature is ON in this test build");
    assert_eq!(q.keyexpr(), "home/temp");
    assert_eq!(q.options().allowed_origin, Locality::SessionLocal);
}

/// R311y330 — was UNGATED and discarded the declare's `Result`, so on a
/// `query-queryable`-OFF build (C1j's `zget-reply-only` row) the reject at
/// `mod.rs`'s `not(query-queryable)` arm emitted nothing, `frame_count()` was
/// 0, and this passed VACUOUSLY while no queryable existed at all. Its own
/// sibling twelve lines up already carried the fix
/// (`declare_queryable_returns_handle_with_keyexpr_and_options`: gate +
/// `.expect("... is ON in this test build")`) — the same
/// rule-applied-to-X-not-Y asymmetry R311y329 was spent paying off. Gated and
/// `.expect`ed now, so the claim binds to a queryable that was really declared.
/// R311y342 NEG — the `declare-queryable`-OFF twin, and the guard
/// `announce_queryable`'s silent `Ok(None)` arm was owed. Note the cfg: it
/// needs `query-queryable` ON (the fn lives behind it) and
/// `declare-queryable` OFF — the C1j `queryable-only` row. Without this, the
/// announce could regress to a no-op ON a declare-queryable build and look
/// identical to a legitimate session-local queryable from the caller's side.
/// The sibling twelve lines down records a VACUOUS pass of exactly this
/// class, which is why the `.expect` and the post-Drop assert are both here.
#[cfg(all(feature = "query-queryable", not(feature = "declare-queryable")))]
#[test]
fn declare_queryable_stays_local_and_emits_nothing_when_declare_queryable_off() {
    let (session, driver) = build_session();
    let q = session
        .declare_queryable("home/temp", QueryableOptions::default(), |_, _| {})
        .expect("the local queryable stays constructible with the announce atom off");
    assert_eq!(
        driver.frame_count(),
        0,
        "declare-queryable off must elide the announce — no Declare reaches the wire"
    );
    drop(q);
    assert_eq!(
        driver.frame_count(),
        0,
        "the elided announce must not leave a retraction behind either"
    );
}

#[cfg(feature = "query-queryable")]
#[test]
fn declare_queryable_session_local_does_not_emit_wire_frame() {
    // R311ow — pico parity (`_z_register_queryable`, primitives.c:348): a
    // SessionLocal queryable registers locally only; `allowed_origin` does not
    // allow remote, so NO `Declare(DeclQueryable)` is announced. (This is the
    // surviving half of the old `declare_queryable_does_not_emit_wire_frame` —
    // the wire-no-op is now the session-local case, not the default.)
    let (session, driver) = build_session();
    let _q = session
        .declare_queryable(
            "home/temp",
            QueryableOptions::new().with_allowed_origin(Locality::SessionLocal),
            |_q, _r| {},
        )
        .expect("query-queryable feature is ON in this test build");
    assert_eq!(
        driver.frame_count(),
        0,
        "a SessionLocal queryable is loopback-only and emits no wire frame"
    );
}

#[cfg(all(feature = "query-queryable", feature = "declare-queryable"))]
#[test]
fn declare_queryable_remote_emits_one_reliable_decl_queryable() {
    // R311ow — pico parity: a remote-locality queryable (default `Any`)
    // announces itself to the router with exactly one reliable
    // `Declare(DeclQueryable)` so the router routes matching Query requests
    // here. The DeclQueryable byte shape is pinned at the builder level
    // (`build_declare_queryable_emits_zenoh_pico_compatible_wire_bytes`).
    let (session, driver) = build_session();
    let q = session
        .declare_queryable("home/temp", QueryableOptions::default(), |_q, _r| {})
        .expect("remote declare against the test link succeeds");
    assert_eq!(
        driver.frame_count(),
        1,
        "a remote-locality queryable emits exactly one Declare(DeclQueryable)"
    );
    assert_eq!(
        driver.frame_reliability(0),
        Reliability::Reliable,
        "Declare frames travel on the reliable channel (SN-window ordering)"
    );
    // R311ow — the wire queryable id IS the local QueryableId (one entity id,
    // pico `_z_get_entity_id` parity). Forget the handle so its Drop retraction
    // does not add a second frame (the retract path is the dedicated test below).
    let _ = q.id();
    std::mem::forget(q);
}

#[cfg(all(
    feature = "query-queryable",
    feature = "declare-queryable",
    feature = "declare-undeclare"
))]
#[test]
fn routed_queryable_drop_emits_undecl_queryable() {
    // R311ow — RAII retraction: dropping a routed queryable emits the matching
    // `Declare(UndeclQueryable)` so the router stops routing (pico
    // `_z_undeclare_queryable`, primitives.c:404-417).
    let (session, driver) = build_session();
    {
        let _q = session
            .declare_queryable("home/temp", QueryableOptions::default(), |_q, _r| {})
            .expect("remote declare against the test link succeeds");
        assert_eq!(
            driver.frame_count(),
            1,
            "declare emits DeclQueryable before scope end"
        );
    }
    assert_eq!(
        driver.frame_count(),
        2,
        "Queryable Drop emits the matching UndeclQueryable (RAII retract)"
    );
}

/// A queryable's row and what a link was told of it go apart, as a subscriber's do: the
/// announcement's drop sends the retraction and leaves the row registered; the row's drop takes
/// the queryable out of the table and sends nothing. Red on an announcement whose drop
/// unregisters the row (`QueryableAnnouncement`'s `Drop`), or on a row whose drop sends.
#[cfg(all(
    feature = "query-queryable",
    feature = "declare-queryable",
    feature = "declare-undeclare"
))]
#[test]
fn a_queryable_row_outlives_what_its_link_was_told_of_it() {
    let (session, driver) = build_session();
    let registered = |session: &TokioSession| {
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.queryables.len())
    };
    let row = session
        .register_queryable_row("home/temp", QueryableOptions::default(), |_| |_q, _r| {})
        .expect("the table has room for one queryable");
    assert_eq!(driver.frame_count(), 0, "a row alone tells no link");
    assert_eq!(registered(&session), 1);
    let told = session
        .announce_queryable_row(&row, 0, None)
        .expect("the test link takes the declaration");
    assert_eq!(driver.frame_count(), 1, "the link is told of the row");
    drop(told);
    assert_eq!(driver.frame_count(), 2, "the announcement's drop retracts");
    assert_eq!(registered(&session), 1, "the row outlives its retraction");
    drop(row);
    assert_eq!(registered(&session), 0, "the row's going unregisters it");
    assert_eq!(driver.frame_count(), 2, "the row's going tells no link");
}

#[cfg(all(feature = "query-queryable", feature = "declare-queryable"))]
#[test]
fn a_queryable_on_a_text_that_is_no_key_expression_is_refused_before_anything_is_registered() {
    // Turned red by a door that announces the caller's text unjudged. The key a pico peer's
    // canonizer stops on is a key expression and is declared: turned red by a door that refuses
    // one for that.
    let (session, driver) = build_session();
    let registered = || {
        let observer = session.observer();
        let held = observer.lock().unwrap();
        held.read_app(|app_half| app_half.queryables.len())
    };
    for text in [
        "",
        "home//temp",
        "home/a?b",
        "home/$*/temp",
        "home/**/*",
        "home/**/**",
    ] {
        let result = session.declare_queryable(text, QueryableOptions::default(), |_q, _r| {});
        assert!(
            matches!(result, Err(QueryableError::InvalidKeyexpr(_))),
            "{text}"
        );
    }
    assert_eq!(driver.frame_count(), 0, "nothing was announced");
    assert_eq!(registered(), 0, "nothing was registered");

    let declared = session.declare_queryable("**/c/*", QueryableOptions::default(), |_q, _r| {});
    assert!(declared.is_ok());
    assert_eq!(driver.frame_count(), 1, "the declaration left");
    assert_eq!(registered(), 1);
}

#[cfg(all(feature = "query-queryable", feature = "declare-queryable"))]
#[test]
fn a_queryable_the_link_refuses_to_announce_is_registered_no_longer() {
    // pico parity (`_z_register_queryable`, primitives.c:359): the local registration goes when
    // its announcement is refused. Turned red by a door that leaves it standing.
    let (session, _driver) = build_session();
    let actions = session.actions();
    actions.reset_for_reopen(actions.kernel_peer());
    let refused = session.declare_queryable("home/temp", QueryableOptions::default(), |_q, _r| {});
    assert!(matches!(refused, Err(QueryableError::TransportUnavailable)));
    let registered = session
        .observer()
        .lock()
        .unwrap()
        .read_app(|app_half| app_half.queryables.len());
    assert_eq!(registered, 0);
}

#[cfg(all(
    feature = "declare-queryable",
    feature = "query-get",
    feature = "query-queryable"
))]
#[test]
fn declared_queryable_fires_on_loopback_query() {
    let (session, _driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let _q = session.declare_queryable(
        "home/temp",
        QueryableOptions::default(),
        move |_query, responder| {
            fired_cb.fetch_add(1, Ordering::SeqCst);
            let _ = responder.send(AnswerParts::put(b"22.5"));
        },
    );

    let replies = Arc::new(AtomicUsize::new(0));
    let r = replies.clone();
    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |_reply| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(fired.load(Ordering::SeqCst), 1);
    assert_eq!(replies.load(Ordering::SeqCst), 1);
}

/// R311y252 — a SessionLocal query fans the loopback queryable with the SAME
/// Query-body surface a wire queryable observes: selector `parameters` (Q_P)
/// PLUS the value (ext 0x03) / source_info (ext 0x01) / attachment (ext 0x05)
/// ext chain. Before y252 `build_loopback_query` carried only `parameters`, so
/// a loopback queryable's `attachment()` / `source_info()` / `payload()` /
/// `encoding()` accessors all returned `None` even when the querier set them
/// (they surfaced correctly only on the wire path). `build_loopback_query` now
/// reuses the wire SSOT (`build_request_query_with_meta`) Query body, so both
/// origins carry the identical ext chain.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "query-value",
    feature = "query-source-info",
    feature = "query-attachment",
    feature = "query-selector-parameters"
))]
#[test]
fn loopback_query_surfaces_body_metadata_to_queryable() {
    use crate::sample::{EncodingHint, SourceInfo};
    type Captured = (
        Option<Vec<u8>>,             // parameters
        Option<Vec<u8>>,             // attachment
        Option<(Vec<u8>, u32, u32)>, // source_info (zid, eid, sn)
        Option<Vec<u8>>,             // value payload
        Option<u32>,                 // value encoding packed_id
    );
    let (session, _driver) = build_session();
    let captured: Arc<Mutex<Option<Captured>>> = Arc::new(Mutex::new(None));
    let cap = captured.clone();
    let _q = session
        .declare_queryable(
            "home/temp",
            QueryableOptions::default(),
            move |query: &QueryRef<'_>, responder: &mut dyn ReplyOut| {
                let si = query
                    .source_info
                    .map(|s| (s.zid_prefix().to_vec(), s.eid, s.sn));
                *cap.lock().unwrap() = Some((
                    query.parameters.map(<[u8]>::to_vec),
                    query.attachment.map(<[u8]>::to_vec),
                    si,
                    query.payload.map(<[u8]>::to_vec),
                    query.encoding.map(|(packed_id, _)| packed_id),
                ));
                let _ = responder.send(AnswerParts::put(b"ok"));
            },
        )
        .expect("query-queryable feature is ON in this test build");

    session
        .query(
            "home/temp",
            QueryOptions::get()
                .with_allowed_destination(Locality::SessionLocal)
                .with_parameters(b"_max=3".to_vec())
                .with_attachment(b"q-att".to_vec())
                .with_source_info(SourceInfo::new(&[0xDE, 0xAD, 0xBE, 0xEF], 7, 42))
                .with_payload(b"q-value".to_vec())
                .with_encoding(EncodingHint {
                    // zenoh encoding id 5 (application/json) -> wz packed_id 10
                    // (id << 1, no schema).
                    packed_id: 10,
                    schema: None,
                }),
            |_reply| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    let got = captured.lock().unwrap();
    let (params, att, si, payload, enc) = got.as_ref().expect("loopback queryable fired");
    assert_eq!(
        params.as_deref(),
        Some(&b"_max=3"[..]),
        "loopback surfaces selector parameters (already true pre-y252)"
    );
    assert_eq!(
        att.as_deref(),
        Some(&b"q-att"[..]),
        "R311y252 — loopback now surfaces the query attachment"
    );
    let (zid, eid, sn) = si
        .as_ref()
        .expect("R311y252 — loopback surfaces source_info");
    assert_eq!(zid.as_slice(), &[0xDE, 0xAD, 0xBE, 0xEF]);
    assert_eq!(*eid, 7);
    assert_eq!(*sn, 42);
    assert_eq!(
        payload.as_deref(),
        Some(&b"q-value"[..]),
        "R311y252 — loopback surfaces the value payload"
    );
    assert_eq!(
        *enc,
        Some(10),
        "R311y252 — loopback surfaces the value encoding"
    );
}

#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn queryable_drop_auto_unregisters() {
    let (session, _driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    {
        let _q = session.declare_queryable(
            "home/temp",
            QueryableOptions::default(),
            move |_q, responder| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
                let _ = responder.send(AnswerParts::put(b"22.5"));
            },
        );
        session
            .query(
                "home/temp",
                QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
                |_| {},
                |_| {},
            )
            .expect("query-get feature is ON in this test build");
        assert_eq!(fired.load(Ordering::SeqCst), 1, "first query fires");
    } // Drop unregisters

    // Second query: no queryable matches.
    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "Drop auto-unregistered the queryable"
    );
}

#[cfg(feature = "query-queryable")]
#[test]
fn queryable_undeclare_returns_true_and_skips_drop() {
    let (session, _driver) = build_session();
    let q = session
        .declare_queryable("home/temp", QueryableOptions::default(), |_q, _r| {})
        .expect("query-queryable feature is ON in this test build");
    assert!(q.undeclare(), "first undeclare returns true");
}

/// R311y330 — the gate gained `query-queryable` and the declare gained its
/// `.expect`. It was `query-get`-only and discarded the `Result`, so on a
/// `query-queryable`-OFF build no queryable was ever registered, `fired` was
/// trivially 0, and the locality predicate this test exists to pin went
/// UNEXERCISED while reporting green. The body already `.expect`ed the sibling
/// feature (`query-get`, on the `query` call below) — the asymmetry was inside
/// one function.
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn declare_queryable_with_locality_remote_skips_loopback_query() {
    let (session, _driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let _q = session
        .declare_queryable(
            "home/temp",
            QueryableOptions::new().with_allowed_origin(Locality::Remote),
            move |_q, _r| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-queryable feature is ON in this test build");

    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    assert_eq!(
        fired.load(Ordering::SeqCst),
        0,
        "Remote-only queryable must NOT fire on loopback query"
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "query-get",
    feature = "query-queryable"
))]
#[test]
fn declare_queryable_aliased_resolves_literal_at_declare_time() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let q = session
        .declare_queryable_aliased(
            7,
            None,
            QueryableOptions::default(),
            move |_q, responder| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
                let _ = responder.send(AnswerParts::put(b"22.5"));
            },
        )
        .expect("declared mapping resolves");
    assert_eq!(q.keyexpr(), "home/temp");

    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            |_| {},
            |_| {},
        )
        .expect("query-get feature is ON in this test build");
    assert_eq!(fired.load(Ordering::SeqCst), 1);
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "query-queryable"
))]
#[test]
fn declare_queryable_aliased_with_inline_suffix_composes_literal() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "home/temp")
        .expect("hardcoded canonical literal keyexpr");
    let q = session
        .declare_queryable_aliased(
            7,
            Some("/kitchen"),
            QueryableOptions::default(),
            |_q, _r| {},
        )
        .expect("declared mapping resolves");
    assert_eq!(q.keyexpr(), "home/temp/kitchen");
}

#[cfg(feature = "query-queryable")]
#[test]
fn declare_queryable_aliased_unknown_mapping_returns_err() {
    let (session, _driver) = build_session();
    let err = session.declare_queryable_aliased(99, None, QueryableOptions::default(), |_q, _r| {});
    assert!(matches!(err, Err(QueryableAliasError::UnknownMapping(99))));
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.queryables.len()),
        0,
        "no queryable registered on declare failure"
    );
}

#[test]
fn queryable_alias_error_display_message_hints_remediation() {
    let err = QueryableAliasError::UnknownMapping(42);
    let msg = format!("{err}");
    assert!(msg.contains("42"));
    assert!(msg.contains("send_declare_keyexpr"));
}

// ── R248 LivelinessToken + LivelinessOptions + declare_token{,_aliased} ──

#[test]
fn liveliness_options_default_is_constructible() {
    // Empty options today (mirror zenoh-pico
    // z_liveliness_token_options_t::__dummy placeholder). The
    // contract is that both ::default() and ::new() construct
    // without arguments and are interchangeable; future fields
    // arrive via with_* setters per the R245/R246 pattern.
    let a = LivelinessOptions::default();
    let b = LivelinessOptions::new();
    // Empty struct → fmt::Debug round-trip is the cheapest
    // equivalence proxy without deriving PartialEq.
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
}

#[cfg(feature = "liveliness-token")]
#[test]
fn declare_token_returns_handle_with_keyexpr_and_id_one() {
    let (session, _driver) = build_session();
    let token = session
        .declare_token("liveliness/devA", LivelinessOptions::default())
        .expect("hardcoded canonical literal keyexpr");
    assert_eq!(
        token.id(),
        1,
        "first allocation returns id=1 as zenoh-pico's and upstream's counters do: 0 is a router's"
    );
    assert_eq!(token.keyexpr(), "liveliness/devA");
    // Options accessor — empty struct just confirms the borrow shape.
    let _: &LivelinessOptions = token.options();
}

/// A token id is a `u32` on the wire, so the session hands out `u32::MAX` and
/// then refuses, with nothing emitted, rather than wrap onto a live token's id.
#[cfg(feature = "liveliness-token")]
#[test]
fn declare_token_is_refused_once_every_u32_token_id_is_spent() {
    let (session, driver) = build_session();
    session
        .actions()
        .next_outbound_token_id
        .store(u64::from(u32::MAX), Ordering::Relaxed);
    let last = session
        .declare_token("liveliness/last", LivelinessOptions::default())
        .expect("the last id is free");
    assert_eq!(last.id(), u64::from(u32::MAX));
    let frames = driver.frame_count();
    assert_eq!(
        session
            .declare_token("liveliness/past", LivelinessOptions::default())
            .err(),
        Some(LivelinessAliasError::IdsExhausted)
    );
    assert_eq!(driver.frame_count(), frames, "no DECLARE is emitted");
}

/// A token on a text that is no key expression, written whole or composed of an alias and a
/// suffix, is refused before it takes an id; the key a pico peer's canonizer stops on is declared.
/// Turned red by a door that announces the text unjudged, or judges it once the id is taken.
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "liveliness-token"
))]
#[test]
fn a_token_on_a_text_that_is_no_key_expression_is_refused_before_it_takes_an_id() {
    let (session, driver) = build_session();
    for text in [
        "",
        "home//temp",
        "home/a?b",
        "home/$*/temp",
        "home/**/*",
        "home/**/**",
    ] {
        assert!(
            matches!(
                session.declare_token(text, LivelinessOptions::default()),
                Err(LivelinessAliasError::InvalidKeyexpr(_))
            ),
            "{text}"
        );
    }
    session
        .actions()
        .send_declare_keyexpr(7, "home")
        .expect("the test link takes the declaration");
    let frames = driver.frame_count();
    assert!(matches!(
        session.declare_token_aliased(7, Some("//temp"), LivelinessOptions::default()),
        Err(LivelinessAliasError::InvalidKeyexpr(_))
    ));
    assert_eq!(driver.frame_count(), frames, "nothing was announced");
    let token = session
        .declare_token("**/c/*", LivelinessOptions::default())
        .expect("a key in canon form");
    let (untouched, _driver) = build_session();
    let first = untouched
        .declare_token("home/temp", LivelinessOptions::default())
        .expect("a key in canon form");
    assert_eq!(token.id(), first.id(), "no refused token took an id");
}

#[cfg(feature = "liveliness-token")]
#[test]
fn declare_token_emits_exactly_one_reliable_wire_frame() {
    let (session, driver) = build_session();
    let _token = session
        .declare_token("liveliness/devA", LivelinessOptions::default())
        .expect("hardcoded canonical literal keyexpr");
    assert_eq!(
        driver.frame_count(),
        1,
        "declare emits one outbound Declare(DeclToken)"
    );
    assert_eq!(
        driver.frame_reliability(0),
        Reliability::Reliable,
        "Declare frames travel on the reliable channel per send_declare_token contract",
    );
    // Hold the handle until end-of-scope; the drop is exercised in
    // a dedicated test below.
    std::mem::forget(_token);
}

#[cfg(feature = "liveliness-token")]
#[test]
fn declare_token_wire_frame_contains_decl_token_bytes() {
    use crate::session_glue::build_declare_token;
    let (session, driver) = build_session();
    let _token = session
        .declare_token("liveliness/devA", LivelinessOptions::default())
        .expect("hardcoded canonical literal keyexpr");

    // The session's first token id is 1 (0 is a router's).
    let expected = build_declare_token(
        wz_session_core::policy::DeclareQosExt::Stamped,
        1,
        /*mapping_id=*/ 0,
        Some("liveliness/devA"),
    )
    .unwrap()
    .try_as_borrowed()
    .expect("test: <=N exts by construction")
    .encode_to_vec();
    let frame = driver.frame_bytes(0);
    assert!(
        frame.windows(expected.len()).any(|w| w == expected),
        "Session::declare_token wire frame must contain the build_declare_token byte stream"
    );
    // Cancel drop emit — wire-shape test does not care about the
    // retraction path.
    std::mem::forget(_token);
}

#[cfg(feature = "liveliness-token")]
#[test]
fn declare_token_assigns_monotonic_ids_per_session() {
    let (session, _driver) = build_session();
    let t0 = session
        .declare_token("liveliness/x", LivelinessOptions::default())
        .expect("hardcoded canonical literal keyexpr");
    let t1 = session
        .declare_token("liveliness/y", LivelinessOptions::default())
        .expect("hardcoded canonical literal keyexpr");
    let t2 = session
        .declare_token("liveliness/z", LivelinessOptions::default())
        .expect("hardcoded canonical literal keyexpr");
    // From 1, as pico's and upstream's counters: 0 is a router's.
    assert_eq!((t0.id(), t1.id(), t2.id()), (1, 2, 3));
    // Avoid drop wire emits in this counter-only test.
    std::mem::forget(t0);
    std::mem::forget(t1);
    std::mem::forget(t2);
}

#[cfg(feature = "liveliness-token")]
#[test]
fn liveliness_token_drop_emits_undeclare_wire_frame() {
    let (session, driver) = build_session();
    {
        let _token = session
            .declare_token("liveliness/devA", LivelinessOptions::default())
            .expect("hardcoded canonical literal keyexpr");
        assert_eq!(driver.frame_count(), 1, "declare emit before scope end");
    }
    assert_eq!(
        driver.frame_count(),
        2,
        "Drop must emit Declare(UndeclToken) so peer liveliness subscribers see DELETE"
    );
    assert_eq!(driver.frame_reliability(1), Reliability::Reliable);
}

#[cfg(feature = "liveliness-token")]
#[test]
fn liveliness_token_drop_wire_frame_contains_undecl_token_bytes() {
    use crate::session_glue::build_undeclare_token;
    let (session, driver) = build_session();
    {
        let _token = session
            .declare_token("liveliness/devA", LivelinessOptions::default())
            .expect("hardcoded canonical literal keyexpr");
        // Token id 1 was just allocated; drop will retract it.
    }
    let expected = build_undeclare_token(wz_session_core::policy::DeclareQosExt::Stamped, 1)
        .try_as_borrowed()
        .expect("test: <=N exts by construction")
        .encode_to_vec();
    let frame = driver.frame_bytes(1);
    assert!(
        frame.windows(expected.len()).any(|w| w == expected),
        "Drop must emit a Declare(UndeclToken) carrying the allocated token_id"
    );
}

/// Round 2444 (open-debt item 675) — A RETRACTION THAT CANNOT REACH THE WIRE
/// IS REPORTED, NOT SWALLOWED.
///
/// # Why the happy path cannot grade this
///
/// `undeclare` now returns the send's verdict, and the two tests below assert
/// `Ok` — but a `teardown` that went back to `let _ = send(..); Ok(())` would
/// satisfy both of them. Only a send that actually FAILS separates "the verdict
/// is carried" from "the verdict is always Ok", so this is the test the change
/// is really made of.
///
/// # What it costs when it is swallowed, which is not local
///
/// A liveliness token is a presence assertion. If its `UndeclToken` never
/// reaches the wire, every peer holds this node as alive until the lease
/// expires, and nothing anywhere said so. Upstream returns the result from
/// `undeclare` and logs it on `Drop` for exactly this reason; both halves were
/// re-read at the pin this round.
// R2461 (open-debt item 695) — `codec-push` belongs in this guard, and the
// three sibling callers of `refusing_actions` already spell it that way
// (`:11439` as `all(transport-stats, codec-push)`, `:11510` and `:11553`
// bare). The fixture is `codec-push`-gated; with only `liveliness-token` here
// the call site outlives it, and Layer C1j's `liveliness-token-only` subset
// died at `E0425: cannot find function refusing_actions`.
#[cfg(all(feature = "liveliness-token", feature = "codec-push"))]
#[test]
fn a_retraction_that_cannot_reach_the_wire_is_reported_not_swallowed() {
    use wz_session_core::link::LinkDropCause;
    use wz_session_core::send_wire_error::SendWireError;

    let (actions, driver) = crate::test_fixtures::refusing_actions(LinkDropCause::WriterGone);
    let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
    let clock = Arc::new(TokioTime::new());
    let session = TokioSession::new(actions, observer, clock);

    // The DECLARE goes first and is what the driver refuses, closing the F2
    // send gate. Asserted rather than assumed: if the declare never reached the
    // driver, the gate would be closed for a different reason and this test
    // would pass without its subject ever running.
    let token = session
        .declare_token("liveliness/devA", LivelinessOptions::default())
        .expect("hardcoded canonical literal keyexpr");
    assert_eq!(
        driver.offered_count(),
        1,
        "the declare must have been OFFERED to the refusing driver, or the \
         gate below closed for a reason this test did not create"
    );

    assert_eq!(
        token.undeclare(),
        Err(SendWireError::TransportUnavailable),
        "the retraction could not go out, and the caller must be told rather \
         than left believing the token was retracted"
    );
}

#[cfg(feature = "liveliness-token")]
#[test]
fn liveliness_token_undeclare_consumes_handle_and_does_not_double_emit() {
    let (session, driver) = build_session();
    let token = session
        .declare_token("liveliness/devA", LivelinessOptions::default())
        .expect("hardcoded canonical literal keyexpr");
    assert_eq!(driver.frame_count(), 1);
    // Round 2444 (open-debt item 675) — `undeclare` returns the wire verdict
    // now, and this asserts it rather than discarding it. The frame count below
    // says a frame went out; only this says the SEND agreed.
    token
        .undeclare()
        .expect("the retraction reaches a driver that is up");
    assert_eq!(
        driver.frame_count(),
        2,
        "explicit undeclare emits the retraction"
    );
    // R311lo — after undeclare(self) the handle's disarm flag is
    // cleared, so the end-of-scope Drop runs the teardown but finds it
    // disarmed and emits nothing (the owned fields are freed rather
    // than mem::forget-leaked) — frame_count stays at 2.
    assert_eq!(
        driver.frame_count(),
        2,
        "consumed handle must not emit a duplicate UndeclToken via Drop",
    );
}

/// R311lo — `undeclare()` must FREE the handle (drop its owned fields)
/// rather than `mem::forget`-leak them. The handle holds a `Session`
/// clone, so every leaked handle permanently inflates the session's
/// `observer` Arc strong-count; an explicit undeclare on a long-running
/// app would accumulate one leaked Session clone (+ keyexpr String + the
/// deferred cell Arc) per call. The disarm-flag teardown lets the
/// natural Drop free those fields, so the count returns to baseline.
/// Pre-R311lo (`mem::forget(self)`) this assertion would fail: the count
/// would stay at base+1.
#[test]
fn subscriber_undeclare_frees_session_clone_no_leak() {
    let (session, _driver) = build_session();
    let base = Arc::strong_count(session.observer());
    let sub = session
        .declare_subscriber("home/temp", SubscribeOptions::default(), |_| {})
        .expect("remote declare against the test link succeeds");
    assert!(
        Arc::strong_count(session.observer()) > base,
        "the handle holds a Session clone (observer Arc count rises)",
    );
    sub.undeclare();
    assert_eq!(
        Arc::strong_count(session.observer()),
        base,
        "undeclare must free the handle's Session clone (no mem::forget leak)",
    );
}

/// R311lo — same no-leak guard on the [`Queryable`] undeclare path.
#[cfg(feature = "query-queryable")]
#[test]
fn queryable_undeclare_frees_session_clone_no_leak() {
    let (session, _driver) = build_session();
    let base = Arc::strong_count(session.observer());
    let q = session
        .declare_queryable("home/temp", QueryableOptions::default(), |_q, _r| {})
        .expect("query-queryable feature is ON in this test build");
    assert!(
        Arc::strong_count(session.observer()) > base,
        "the handle holds a Session clone (observer Arc count rises)",
    );
    q.undeclare();
    assert_eq!(
        Arc::strong_count(session.observer()),
        base,
        "undeclare must free the handle's Session clone (no mem::forget leak)",
    );
}

/// R311lo — same no-leak guard on the [`LivelinessToken`] undeclare
/// path (the wire-emitting handle family). The `does_not_double_emit`
/// test above guards the "exactly one UndeclToken" behaviour; this one
/// guards that the consumed handle's owned fields are freed.
#[cfg(feature = "liveliness-token")]
#[test]
fn a_liveliness_token_never_keeps_its_session_alive() {
    let (session, _driver) = build_session();
    // R2543 — this used to count `Arc::strong_count(session.observer())` as a
    // PROXY for "a Session clone exists", which worked only because the old
    // value struct's `clone` bumped each field's own Arc separately. Counting
    // the handle itself measures the subject instead of a side effect of how
    // the subject used to be stored.
    //
    // ⛔ R2544b INVERTED THE MIDDLE ASSERTION, and that is the whole point of
    // this round rather than an accommodation to it. This test was named
    // `liveliness_token_undeclare_frees_session_clone_no_leak` and REQUIRED
    // `strong_count() > base` after the declare — it demanded the very strong
    // clone that was `liveliness-token`'s last open residual. With the handle
    // weak there is no clone to demand, and "never holds one" is STRICTLY
    // STRONGER than R311lo's original claim that undeclare frees the one it
    // holds: the `mem::forget` leak that claim guarded is now unrepresentable
    // instead of guarded. Renamed to say what it now proves, because a name
    // promising the old assertion would hide that it changed.
    let base = session.strong_count();
    let token = session
        .declare_token("liveliness/devA", LivelinessOptions::default())
        .expect("hardcoded canonical literal keyexpr");
    assert_eq!(
        session.strong_count(),
        base,
        "a declared token must hold its session WEAKLY — upstream's shape. A \
         strong clone here means a token the application forgets to drop keeps \
         the whole session alive, so the presence assertion outlives the thing \
         whose presence it asserts",
    );
    token
        .undeclare()
        .expect("the retraction reaches a driver that is up");
    assert_eq!(
        session.strong_count(),
        base,
        "and undeclare leaves the count where it was, because there was never \
         a clone to give back",
    );
}

/// R2544b — the arm that only a WEAK handle can reach: the session dies FIRST.
///
/// Before this round it was unrepresentable — the token's strong clone kept the
/// session alive, so `undeclare` could never meet a dead one. It is therefore a
/// new state that needs a defined answer, and the answer is that the retraction
/// is MOOT rather than failed: the peer saw the session close, which already
/// ended the presence this token asserted.
#[cfg(feature = "liveliness-token")]
#[test]
fn a_token_outliving_its_session_reports_a_moot_retraction_not_a_failure() {
    let (session, _driver) = build_session();
    let token = session
        .declare_token("liveliness/devB", LivelinessOptions::default())
        .expect("hardcoded canonical literal keyexpr");

    // The session goes away while the token is still held. This is the drop
    // the old strong clone made impossible.
    drop(session);

    assert!(
        token.undeclare().is_ok(),
        "a retraction with no session left to send it is MOOT, not failed. \
         ⛔ Never `TransportUnavailable` here: that variant promises the caller \
         a retry once the session re-establishes, and a dropped session never \
         does — it would be a retry that can never succeed",
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "liveliness-token"
))]
#[test]
fn declare_token_aliased_resolves_literal_at_declare_time() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "liveliness/dev7")
        .expect("hardcoded canonical literal keyexpr");
    let token = session
        .declare_token_aliased(7, None, LivelinessOptions::default())
        .expect("declared mapping resolves");
    assert_eq!(
        token.keyexpr(),
        "liveliness/dev7",
        "aliased declare stores the resolved literal on the handle for introspection",
    );
    std::mem::forget(token);
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "liveliness-token"
))]
#[test]
fn declare_token_aliased_with_inline_suffix_composes_literal() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "liveliness/dev7")
        .expect("hardcoded canonical literal keyexpr");
    let token = session
        .declare_token_aliased(7, Some("/sensor"), LivelinessOptions::default())
        .expect("declared mapping resolves");
    assert_eq!(token.keyexpr(), "liveliness/dev7/sensor");
    std::mem::forget(token);
}

#[cfg(feature = "liveliness-token")]
#[test]
fn declare_token_aliased_unknown_mapping_returns_err_without_wire_emit() {
    let (session, driver) = build_session();
    let err = session.declare_token_aliased(99, None, LivelinessOptions::default());
    assert!(
        matches!(err, Err(LivelinessAliasError::UnknownMapping(99))),
        "expected Err(UnknownMapping(99))",
    );
    assert_eq!(
        driver.frame_count(),
        0,
        "no wire emit on unknown-mapping early-return path",
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "liveliness-token"
))]
#[test]
fn declare_token_aliased_wire_frame_uses_alias_form() {
    // Aliased declare emits the bandwidth-efficient alias-form
    // wire (Declare(DeclToken) with WireexprLocal { id=mapping_id,
    // suffix }), matching zenoh-pico's
    // _z_declared_keyexpr_alias_to_wire behaviour when the caller
    // hands a previously-declared keyexpr to
    // z_liveliness_declare_token.
    use crate::session_glue::build_declare_token;
    let (session, driver) = build_session();
    // Send the keyexpr declare so the mapping table holds (7 ->
    // "liveliness/dev7"); first wire frame is this Declare(DeclKexpr).
    session
        .actions()
        .send_declare_keyexpr(7, "liveliness/dev7")
        .expect("hardcoded canonical literal keyexpr");
    let baseline_frames = driver.frame_count();

    let _token = session
        .declare_token_aliased(7, Some("/sensor"), LivelinessOptions::default())
        .expect("declared mapping resolves");

    assert_eq!(
        driver.frame_count(),
        baseline_frames + 1,
        "aliased declare emits exactly one Declare(DeclToken) frame",
    );
    let expected = build_declare_token(
        wz_session_core::policy::DeclareQosExt::Stamped,
        /*token_id=*/ 1,
        /*mapping_id=*/ 7,
        Some("/sensor"),
    )
    .unwrap()
    .try_as_borrowed()
    .expect("test: <=N exts by construction")
    .encode_to_vec();
    let token_frame = driver.frame_bytes(baseline_frames);
    assert!(
        token_frame.windows(expected.len()).any(|w| w == expected),
        "wire frame must carry alias-form DeclToken bytes (mapping_id=7, suffix=/sensor)",
    );
    std::mem::forget(_token);
}

#[test]
fn liveliness_alias_error_display_message_hints_remediation() {
    let err = LivelinessAliasError::UnknownMapping(42);
    let msg = format!("{err}");
    assert!(msg.contains("42"));
    assert!(msg.contains("send_declare_keyexpr"));
}

// ── R282 declare_liveliness_subscriber_aliased — mirrors the
// R245 declare_subscriber_aliased and R248 declare_token_aliased
// test patterns: resolve-at-declare-time, alias-form wire emit,
// mapping-retract survival, and error-shape Display. ───────────

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "liveliness-subscriber"
))]
#[test]
fn declare_liveliness_subscriber_aliased_resolves_literal_at_declare_time() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "liveliness/dev7")
        .expect("hardcoded canonical literal keyexpr");
    mark_session_established(&session);
    let sub = session
        .declare_liveliness_subscriber_aliased(
            7,
            None,
            LivelinessSubscriberOptions::default(),
            |_| {},
        )
        .expect("declared mapping resolves");
    assert_eq!(
        sub.keyexpr(),
        "liveliness/dev7",
        "aliased declare stores the resolved literal on the handle for introspection",
    );
    // Slot is keyed by the freshly-allocated interest id and stores
    // the resolved literal for inbound DeclToken matching.
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half
                .liveliness_subscribers
                .keyexpr(sub.interest_id())
                .map(str::to_owned))
            .as_deref(),
        Some("liveliness/dev7"),
        "slot stores resolved literal for keyexpr-pattern matching",
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "liveliness-subscriber"
))]
#[test]
fn declare_liveliness_subscriber_aliased_with_inline_suffix_composes_literal() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "liveliness/dev7")
        .expect("hardcoded canonical literal keyexpr");
    mark_session_established(&session);
    let sub = session
        .declare_liveliness_subscriber_aliased(
            7,
            Some("/sensor"),
            LivelinessSubscriberOptions::default(),
            |_| {},
        )
        .expect("declared mapping resolves");
    assert_eq!(sub.keyexpr(), "liveliness/dev7/sensor");
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half
                .liveliness_subscribers
                .keyexpr(sub.interest_id())
                .map(str::to_owned))
            .as_deref(),
        Some("liveliness/dev7/sensor"),
    );
}

#[cfg(feature = "liveliness-subscriber")]
#[test]
fn declare_liveliness_subscriber_aliased_unknown_mapping_returns_err_without_wire_emit() {
    let (session, driver) = build_session();
    let err = session.declare_liveliness_subscriber_aliased(
        99,
        None,
        LivelinessSubscriberOptions::default(),
        |_| {},
    );
    assert!(
        matches!(err, Err(LivelinessSubscriberAliasError::UnknownMapping(99))),
        "expected Err(UnknownMapping(99))",
    );
    assert_eq!(
        driver.frame_count(),
        0,
        "no wire emit on unknown-mapping early-return path",
    );
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.liveliness_subscribers.slot_count()),
        0,
        "no slot registered on declare failure",
    );
}

/// R311ll (Finding B) — a wire-emit FAILURE on the literal
/// `declare_liveliness_subscriber` must roll the slot back, not leave a
/// keyexpr-matched orphan firing the callback for a subscription the
/// caller got no handle to retract. The slot is registered BEFORE the
/// emit (the inbound-DeclToken race guard), so a failed emit takes the
/// rollback path: kill the deferred cell + unregister. Sibling of the
/// unknown-mapping test above but on the register-THEN-fail path, not
/// the never-register early return. The RECONNECTING
/// transport-availability gate is the deterministic failure trigger (no
/// oversized-keyexpr fragility).
#[cfg(feature = "liveliness-subscriber")]
#[test]
fn declare_liveliness_subscriber_rolls_back_slot_on_wire_emit_failure() {
    let (session, driver) = build_session();
    // Flip the pub transport-availability flag off so the next wire emit
    // returns Err(TransportUnavailable) at the F2 gate, before any encode
    // or driver write.
    session.actions().link.tx.transport_available.close();
    let result = session.declare_liveliness_subscriber(
        "live/**",
        LivelinessSubscriberOptions::default(),
        |_| {},
    );
    assert!(result.is_err(), "wire-emit failure must surface as Err");
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.liveliness_subscribers.slot_count()),
        0,
        "a failed declare must leave NO orphan slot (Finding B rollback)",
    );
    assert_eq!(driver.frame_count(), 0, "gated emit leaves no wire bytes");
}

/// Spend every `u32` interest id of `session`, as a session that has asked
/// `u32::MAX` Interests has.
#[cfg(any(
    all(
        feature = "codec-declare",
        feature = "declare-keyexpr",
        feature = "liveliness-subscriber"
    ),
    feature = "liveliness-get",
    all(
        feature = "session-matching",
        feature = "declare-interest",
        feature = "codec-declare"
    )
))]
fn spend_interest_ids(session: &TokioSession) {
    session
        .actions()
        .next_outbound_interest_id
        .store(u64::from(u32::MAX) + 1, Ordering::Relaxed);
}

/// A session hands out the last Interest id of the `u32` space and then
/// refuses the liveliness subscriber, with no slot and nothing emitted,
/// rather than wrap onto an id a standing Interest may hold. CONTROL: the
/// last id is handed out.
#[cfg(feature = "liveliness-subscriber")]
#[test]
fn declare_liveliness_subscriber_is_refused_once_every_interest_id_is_spent() {
    let last_id = u32::MAX;
    let (session, driver) = build_session();
    session
        .actions()
        .next_outbound_interest_id
        .store(u64::from(last_id), Ordering::Relaxed);
    let last = session
        .declare_liveliness_subscriber("live/last", LivelinessSubscriberOptions::default(), |_| {})
        .expect("CONTROL: the last id is free");
    assert_eq!(last.interest_id(), u64::from(last_id));
    let frames = driver.frame_count();
    let refused = session.declare_liveliness_subscriber(
        "live/past",
        LivelinessSubscriberOptions::default(),
        |_| {},
    );
    assert!(
        matches!(refused, Err(LivelinessSubscriberAliasError::IdsExhausted)),
        "the declare past the last id is refused"
    );
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.liveliness_subscribers.slot_count()),
        1,
        "only the CONTROL's slot is held"
    );
    assert_eq!(driver.frame_count(), frames, "no Interest is emitted");
}

/// The aliased declare takes its interest id from the same space and refuses
/// the same way once it is spent, after resolving the mapping.
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "liveliness-subscriber"
))]
#[test]
fn declare_liveliness_subscriber_aliased_is_refused_once_every_interest_id_is_spent() {
    let (session, driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "liveliness/dev7")
        .expect("hardcoded canonical literal keyexpr");
    mark_session_established(&session);
    spend_interest_ids(&session);
    let frames = driver.frame_count();
    let refused = session.declare_liveliness_subscriber_aliased(
        7,
        None,
        LivelinessSubscriberOptions::default(),
        |_| {},
    );
    assert!(
        matches!(refused, Err(LivelinessSubscriberAliasError::IdsExhausted)),
        "the aliased declare is refused once the ids are spent"
    );
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.liveliness_subscribers.slot_count()),
        0,
        "no slot is registered"
    );
    assert_eq!(driver.frame_count(), frames, "no Interest is emitted");
}

/// A liveliness get takes an interest id too: once the space is spent it is
/// refused with no pending entry and nothing emitted.
#[cfg(feature = "liveliness-get")]
#[test]
fn liveliness_get_is_refused_once_every_interest_id_is_spent() {
    let (session, driver) = build_session();
    mark_session_established(&session);
    spend_interest_ids(&session);
    let frames = driver.frame_count();
    let refused =
        session.liveliness_get("live/**", LivelinessGetOptions::default(), |_| {}, |_| {});
    assert_eq!(refused, Err(LivelinessGetError::IdsExhausted));
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .liveliness_gets
            .len(),
        0,
        "no pending entry is left"
    );
    assert_eq!(driver.frame_count(), frames, "no Interest is emitted");
}

/// R2674 — the CHANNEL form delivers every reply AND ends with the snapshot.
///
/// Two claims, and the second is the one a callback form never has to make:
/// a receiver has no `on_final`, so end-of-stream is the only way it learns the
/// snapshot is over. That signal is not written anywhere in the adapter — it
/// falls out of the registry removing the pending entry, which drops the
/// callbacks and with them the only sender. A test is the only thing that says
/// those two facts are actually connected.
/// ⚠ A RUNTIME TEST, because the form spawns its own timeout reaper and says
/// so by refusing off-runtime (`LivelinessGetError::NoRuntime`). The sync
/// shape this started as was not a smaller version of the same test — it was a
/// test of a function that cannot exist.
#[cfg(feature = "liveliness-get")]
#[tokio::test]
async fn a_liveliness_get_channel_carries_replies_then_closes_at_final() {
    use tokio::sync::mpsc::error::TryRecvError;

    let (session, _driver) = build_session();
    mark_session_established(&session);

    let (interest_id, mut rx) = session
        .liveliness_get_with_channel("live/**", LivelinessGetOptions::default())
        .expect("an established session registers the get");

    // Nothing has been dispatched yet: pending, and NOT closed. Asserting
    // `Empty` rather than merely "no item" is what separates "still open" from
    // "already gone", which is the whole distinction this form rests on.
    assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));

    {
        let obs = session.observer();
        let mut obs = obs.lock().unwrap();
        assert_eq!(
            obs.face()
                .liveliness_gets
                .dispatch_reply_borrowed(interest_id, "live/token/a"),
            1,
            "the solicited reply must fan to exactly this pending get",
        );
        assert_eq!(
            obs.face()
                .liveliness_gets
                .dispatch_reply_borrowed(interest_id, "live/token/b"),
            1,
        );
    }

    // R311lg — the reply sink STAGES; the drive loop fires it after the
    // observer lock drops. The channel form inherits that, and it is the
    // correct inheritance: a send that ran under the lock would put the
    // receiver's wakeup inside the lock-free path. So a test must drive the
    // same drain the production loop does, not read the channel straight
    // after the dispatch.
    assert_eq!(
        rx.try_recv(),
        Err(TryRecvError::Empty),
        "staged, not yet fired -- the send happens on the drain, not under the lock",
    );
    session.drain_deferred_fires();

    let first = rx.try_recv().expect("the first reply reached the receiver");
    assert_eq!(first.keyexpr_literal, "live/token/a");
    let second = rx.try_recv().expect("and the second, in order");
    assert_eq!(second.keyexpr_literal, "live/token/b");
    // Still OPEN: the snapshot has not finalised, so a receiver must not read
    // "no more items right now" as "the snapshot is over".
    assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));

    {
        let obs = session.observer();
        let mut obs = obs.lock().unwrap();
        assert!(
            obs.face().liveliness_gets.dispatch_final(interest_id),
            "the terminating final fires and removes the entry",
        );
        assert_eq!(
            obs.face_ref().liveliness_gets.len(),
            0,
            "and leaves no pending entry"
        );
    }
    session.drain_deferred_fires();

    // THE CLAIM: the entry's removal is the end-of-stream signal. Disconnected,
    // not Empty -- a receiver blocked on `recv()` wakes with `None` instead of
    // waiting out a snapshot that already finished.
    assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
}

/// A session that reads reply keys as zenoh-pico does judges each token a liveliness get receives
/// against the key it asked under and drops one outside it; the CONTROL, a session that reads them
/// as zenoh does, hands both on, as zenoh's session hands a token on unjudged. Turned red by
/// `liveliness_get` keeping no key gate in zenoh-pico's dialect, or keeping one in zenoh's.
#[cfg(feature = "liveliness-get")]
#[tokio::test]
async fn a_pico_dialect_liveliness_get_drops_a_token_off_its_key() {
    use wz_session_core::reply_acceptance::ReplyKeyDialect;
    for (dialect, expected) in [
        (ReplyKeyDialect::Zenoh, vec!["live/token/a", "other/stray"]),
        (ReplyKeyDialect::Pico, vec!["live/token/a"]),
    ] {
        let (session, _driver) = build_session();
        let session = session.with_reply_keys(dialect);
        mark_session_established(&session);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let got = seen.clone();
        let interest_id = session
            .liveliness_get(
                "live/**",
                LivelinessGetOptions::default(),
                move |reply: &wz_session_core::reply_sink::ReplyRef<'_>| {
                    got.lock().unwrap().push(reply.keyexpr.to_owned());
                },
                |_| {},
            )
            .expect("an established session registers the get");
        {
            let obs = session.observer();
            let mut obs = obs.lock().unwrap();
            for token in ["live/token/a", "other/stray"] {
                obs.face()
                    .liveliness_gets
                    .dispatch_reply_borrowed(interest_id, token);
            }
        }
        session.drain_deferred_fires();
        assert_eq!(*seen.lock().unwrap(), expected, "{dialect:?}");
    }
}

/// R311ll (Finding B) — the `liveliness_get` rollback is unregister-only
/// (a get correlates by FRESH interest_id, so no reply can stage in the
/// register->send window). A failed wire emit must still drop the pending
/// entry, else it leaks — or a deadline'd entry fires a spurious sweep
/// `on_final` for a get the caller never received a success from.
#[cfg(feature = "liveliness-get")]
#[test]
fn liveliness_get_rolls_back_pending_on_wire_emit_failure() {
    let (session, driver) = build_session();
    // liveliness_get enforces the Established gate; satisfy it, THEN fail
    // the emit at the transport-availability gate.
    mark_session_established(&session);
    session.actions().link.tx.transport_available.close();
    let result = session.liveliness_get("live/**", LivelinessGetOptions::default(), |_| {}, |_| {});
    assert!(result.is_err(), "wire-emit failure must surface as Err");
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .liveliness_gets
            .len(),
        0,
        "a failed get must leave NO orphan pending entry (Finding B)",
    );
    assert_eq!(driver.frame_count(), 0, "gated emit leaves no wire bytes");
}

/// A liveliness get asked by a declaration of the session's names its key on the wire by that
/// declaration and the suffix after it, as zenoh-pico's does, and reads the tokens it hands on
/// against the literal it was given; the literal get names the key whole. Turned red by an
/// aliased get that sends the literal or drops the suffix, or by one whose zenoh-pico reading
/// gates the tokens on anything but the literal.
#[cfg(feature = "liveliness-get")]
#[tokio::test]
async fn an_aliased_liveliness_get_names_its_key_by_the_declaration() {
    use wz_session_core::interest_build::build_interest_liveliness_get;
    use wz_session_core::reply_acceptance::ReplyKeyDialect;
    let encode = |interest: wz_codecs::interest::InterestOwned<sce_forge_runtime::codec::Heap>| {
        interest
            .try_as_borrowed()
            .expect("test: <=N exts by construction")
            .encode_to_vec()
    };
    let carries =
        |frame: &[u8], id: u64, mapping_id: wz_session_core::wire_id::ExprId, suffix: &str| {
            let wanted = encode(
                build_interest_liveliness_get(id, mapping_id, Some(suffix))
                    .expect("the Interest builds"),
            );
            frame.windows(wanted.len()).any(|w| w == wanted)
        };

    let (session, driver) = build_session();
    let session = session.with_reply_keys(ReplyKeyDialect::Pico);
    mark_session_established(&session);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let got = seen.clone();
    let aliased = session
        .liveliness_get_aliased(
            7,
            Some("/sensor"),
            "live/dev7/sensor",
            LivelinessGetOptions::default(),
            move |reply: &wz_session_core::reply_sink::ReplyRef<'_>| {
                got.lock().unwrap().push(reply.keyexpr.to_owned());
            },
            |_| {},
        )
        .expect("an established session asks");
    let frame = driver.frame_bytes(driver.frame_count() - 1);
    assert!(
        carries(&frame, aliased, 7, "/sensor"),
        "the Interest names the declaration and the suffix; frame was {frame:02x?}"
    );
    assert!(
        !carries(&frame, aliased, 0, "live/dev7/sensor"),
        "the literal form is not what went out"
    );
    {
        let obs = session.observer();
        let mut obs = obs.lock().unwrap();
        for token in ["live/dev7/sensor", "live/dev7/other"] {
            obs.face()
                .liveliness_gets
                .dispatch_reply_borrowed(aliased, token);
        }
    }
    session.drain_deferred_fires();
    assert_eq!(
        *seen.lock().unwrap(),
        ["live/dev7/sensor"],
        "the tokens are read against the literal the declaration names"
    );

    let literal = session
        .liveliness_get(
            "live/dev7/sensor",
            LivelinessGetOptions::default(),
            |_| {},
            |_| {},
        )
        .expect("an established session asks");
    let frame = driver.frame_bytes(driver.frame_count() - 1);
    assert!(
        carries(&frame, literal, 0, "live/dev7/sensor"),
        "CONTROL: the literal get names its key whole; frame was {frame:02x?}"
    );
}

/// An aliased liveliness get on a session not yet established is refused as the literal one is:
/// nothing is registered and no Interest goes out.
#[cfg(feature = "liveliness-get")]
#[test]
fn an_aliased_liveliness_get_before_establishment_is_refused() {
    let (session, driver) = build_handshaking_session();
    let refused = session.liveliness_get_aliased(
        7,
        None,
        "live/dev7",
        LivelinessGetOptions::default(),
        |_| {},
        |_| {},
    );
    assert_eq!(refused, Err(LivelinessGetError::NotEstablished));
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .liveliness_gets
            .len(),
        0,
        "no pending entry is left"
    );
    assert_eq!(driver.frame_count(), 0, "no Interest is emitted");
}

/// A build without `liveliness-get` refuses the aliased get by the feature, as the literal one.
#[cfg(not(feature = "liveliness-get"))]
#[test]
fn an_aliased_liveliness_get_without_the_feature_is_refused() {
    let (session, driver) = build_session();
    let refused = session.liveliness_get_aliased(
        7,
        None,
        "live/dev7",
        LivelinessGetOptions::default(),
        |_| {},
        |_| {},
    );
    assert_eq!(refused, Err(LivelinessGetError::FeatureDisabled));
    assert_eq!(driver.frame_count(), 0, "no Interest is emitted");
}

/// R311ln (Finding B sibling) — a wire-emit FAILURE on `Session::query`
/// must roll the pending entry back, not leave it as a deadline-sweep
/// orphan firing `on_final` for a query the caller got an `Err` from.
/// R311ln reordered the wire emit BEFORE the loopback fan (zenoh-pico
/// `_z_query` parity), so a failed emit takes the unregister-only
/// rollback path with no loopback delivered — the rid is FRESH so no
/// solicited reply can correlate before the send and `unregister`
/// alone drops the sink + its deferred cell. The transport-availability
/// gate is the deterministic failure trigger (no oversized-keyexpr
/// fragility); `Locality::Any` (the default) routes the wire branch so
/// the emit is attempted.
#[cfg(feature = "query-get")]
#[test]
fn query_rolls_back_pending_on_wire_emit_failure() {
    let (session, driver) = build_session();
    session.actions().link.tx.transport_available.close();
    let result = session.query("home/temp", QueryOptions::get(), |_| {}, |_| {});
    assert!(result.is_err(), "wire-emit failure must surface as Err");
    assert_eq!(
        session.observer().lock().unwrap().face_ref().replies.len(),
        0,
        "a failed query must leave NO orphan pending entry (Finding B rollback)",
    );
    assert_eq!(driver.frame_count(), 0, "gated emit leaves no wire bytes");
}

/// R311ln (Finding B sibling) — same unregister-only rollback for the
/// aliased z_get surface. `mapping_id = 1` is the caller-asserted alias
/// form (non-zero); the wire branch routes by (mapping_id,
/// inline_suffix) so the gated emit fails before any loopback fan, and
/// the pending entry rolls back with no orphan.
#[cfg(feature = "query-get")]
#[test]
fn query_aliased_rolls_back_pending_on_wire_emit_failure() {
    let (session, driver) = build_session();
    session.actions().link.tx.transport_available.close();
    let result = session.query_aliased(1, None, "home/temp", QueryOptions::get(), |_| {}, |_| {});
    assert!(result.is_err(), "wire-emit failure must surface as Err");
    assert_eq!(
        session.observer().lock().unwrap().face_ref().replies.len(),
        0,
        "a failed aliased query must leave NO orphan pending entry (Finding B)",
    );
    assert_eq!(driver.frame_count(), 0, "gated emit leaves no wire bytes");
}

/// A query for the session alone whose loopback body the codec refuses (a source info that
/// names no zid) is refused whole before anything is sent: the caller gets the refusal, no
/// queryable of the session is called and no pending entry is left. CONTROL: the same query with
/// a source info that names a zid is answered by the queryable.
#[cfg(all(
    feature = "declare-queryable",
    feature = "query-get",
    feature = "query-queryable",
    feature = "query-source-info"
))]
#[test]
fn a_loopback_query_whose_body_the_codec_refuses_is_refused_whole() {
    use crate::sample::SourceInfo;

    let (session, driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let _q = session.declare_queryable(
        "home/temp",
        QueryableOptions::default(),
        move |_query, responder| {
            fired_cb.fetch_add(1, Ordering::SeqCst);
            let _ = responder.send(AnswerParts::put(b"22.5"));
        },
    );
    let frames = driver.frame_count();
    let refused = session.query(
        "home/temp",
        QueryOptions::get()
            .with_allowed_destination(Locality::SessionLocal)
            .with_source_info(SourceInfo::default()),
        |_| {},
        |_| {},
    );
    assert!(
        matches!(refused, Err(QueryAliasError::ExceedsCapacity)),
        "the codec's refusal is the caller's"
    );
    assert_eq!(fired.load(Ordering::SeqCst), 0, "no queryable was called");
    assert_eq!(
        session.observer().lock().unwrap().face_ref().replies.len(),
        0,
        "a refused query leaves no pending entry",
    );
    assert_eq!(driver.frame_count(), frames, "nothing was sent");

    let replies = Arc::new(AtomicUsize::new(0));
    let r = replies.clone();
    session
        .query(
            "home/temp",
            QueryOptions::get()
                .with_allowed_destination(Locality::SessionLocal)
                .with_source_info(SourceInfo::new(&[0x5a], 1, 2)),
            move |_reply| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            |_| {},
        )
        .expect("CONTROL: a source info that names a zid is carried");
    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "CONTROL: the queryable ran"
    );
    assert_eq!(replies.load(Ordering::SeqCst), 1, "CONTROL: its reply came");
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "liveliness-subscriber"
))]
#[test]
fn declare_liveliness_subscriber_aliased_wire_frame_uses_alias_form() {
    // Aliased declare emits the bandwidth-efficient alias-form
    // wire (Interest with WireexprLocal { id=mapping_id,
    // suffix }), matching zenoh-pico's
    // _z_n_interest_encode behaviour when the caller hands a
    // previously-declared keyexpr to z_liveliness_declare_subscriber.
    let (session, driver) = build_session();
    // Install the keyexpr mapping (7 -> "liveliness/dev7"); first
    // wire frame is this Declare(DeclKexpr).
    session
        .actions()
        .send_declare_keyexpr(7, "liveliness/dev7")
        .expect("hardcoded canonical literal keyexpr");
    mark_session_established(&session);
    let baseline_frames = driver.frame_count();

    let _sub = session
        .declare_liveliness_subscriber_aliased(
            7,
            Some("/sensor"),
            LivelinessSubscriberOptions::default(),
            |_| {},
        )
        .expect("declared mapping resolves");

    assert_eq!(
        driver.frame_count(),
        baseline_frames + 1,
        "aliased declare emits exactly one Interest frame",
    );
    let expected = wz_session_core::interest_build::build_interest_asked(
        /*interest_id=*/ 0,
        wz_session_core::session_actions::InterestAsk::tokens(/*current=*/ false, true),
        session.actions().interest_form(),
        /*mapping_id=*/ 7,
        Some("/sensor"),
    )
    .unwrap()
    .try_as_borrowed()
    .expect("test: <=N exts by construction")
    .encode_to_vec();
    let interest_frame = driver.frame_bytes(baseline_frames);
    assert!(
        interest_frame
            .windows(expected.len())
            .any(|w| w == expected),
        "wire frame must carry alias-form Interest bytes (mapping_id=7, suffix=/sensor)",
    );
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "liveliness-subscriber"
))]
#[test]
fn declare_liveliness_subscriber_aliased_survives_mapping_retract_after_declare() {
    // Mapping resolved at declare time; later send_undeclare_kexpr
    // must not affect the already-registered slot (R245 one-shot
    // resolution contract). The slot still holds the resolved
    // literal, matching is unaffected.
    let (session, _driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "liveliness/dev7")
        .expect("hardcoded canonical literal keyexpr");
    mark_session_established(&session);
    let sub = session
        .declare_liveliness_subscriber_aliased(
            7,
            None,
            LivelinessSubscriberOptions::default(),
            |_| {},
        )
        .expect("declared mapping resolves");
    let interest_id = sub.interest_id();

    // Retract the mapping.
    let _ = session.actions().send_undeclare_kexpr(7);

    // Slot still keyed against the resolved literal.
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half
                .liveliness_subscribers
                .keyexpr(interest_id)
                .map(str::to_owned))
            .as_deref(),
        Some("liveliness/dev7"),
        "slot survives mapping retract — resolution is one-shot at declare time",
    );
}

// ── R283 Established gate — pre-Established declines, ordering
// rule (UnknownMapping precedes NotEstablished), and predicate
// behavior. ────────────────────────────────────────────────────

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-keyexpr",
    feature = "liveliness-subscriber"
))]
#[test]
fn declare_liveliness_subscriber_aliased_pre_established_returns_err_without_wire_emit() {
    // Session-FSM has not yet entered Established. The Interest
    // would be emitted into a mid-handshake session; the peer's
    // remote-interests table is empty so the frame would be
    // silently discarded. R283 surfaces the bug at the API
    // boundary instead.
    let (session, driver) = build_session();
    session
        .actions()
        .send_declare_keyexpr(7, "liveliness/dev7")
        .expect("hardcoded canonical literal keyexpr");
    // The condition under test: a session mid-handshake, the re-handshake of a reopen, which
    // keeps the declared keyexpr and is no longer established.
    session
        .actions()
        .reset_for_reopen(session.actions().kernel_peer());
    let baseline_frames = driver.frame_count();
    let err = session.declare_liveliness_subscriber_aliased(
        7,
        None,
        LivelinessSubscriberOptions::default(),
        |_| {},
    );
    assert!(
        matches!(err, Err(LivelinessSubscriberAliasError::NotEstablished)),
        "expected Err(NotEstablished) when session is mid-handshake",
    );
    assert_eq!(
        driver.frame_count(),
        baseline_frames,
        "no wire emit on pre-Established early-return path",
    );
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.liveliness_subscribers.slot_count()),
        0,
        "no slot registered when the Established gate refuses the declare",
    );
}

#[cfg(feature = "liveliness-subscriber")]
#[test]
fn declare_liveliness_subscriber_aliased_unknown_mapping_takes_precedence_over_not_established() {
    // Pin the variant ordering: when the session is pre-Established
    // AND the mapping is unknown, the caller sees UnknownMapping
    // (the bug-class error) — not NotEstablished (the transient
    // state). Retrying post-Established with the same bad mapping
    // would still fail; surfacing UnknownMapping first short-
    // circuits the futile retry loop.
    let (session, driver) = build_handshaking_session();
    // No send_declare_keyexpr — mapping 99 is genuinely unknown.
    // No mark_session_established — Established is also false.
    let err = session.declare_liveliness_subscriber_aliased(
        99,
        None,
        LivelinessSubscriberOptions::default(),
        |_| {},
    );
    assert!(
        matches!(err, Err(LivelinessSubscriberAliasError::UnknownMapping(99))),
        "unknown mapping must precede the NotEstablished gate",
    );
    assert_eq!(driver.frame_count(), 0, "no wire emit");
}

#[test]
fn is_established_predicate_flips_after_record_established_at() {
    // The Session::is_established proxy reads the same field the
    // record_established_at Lua action sets at Established.onentry.
    // A freshly-built session is mid-handshake (established_at =
    // None); the test fixture flips the field to verify the
    // predicate tracks it.
    let (session, _driver) = build_handshaking_session();
    assert!(
        !session.is_established(),
        "freshly-built session is pre-Established (no record_established_at fired)",
    );
    assert!(
        !session.actions().is_established(),
        "Session::is_established proxy reads the same source",
    );
    mark_session_established(&session);
    assert!(
        session.is_established(),
        "post record_established_at, is_established() is true",
    );
    assert!(
        session.actions().is_established(),
        "actions-layer predicate flips in lockstep",
    );
}

#[test]
fn liveliness_subscriber_alias_error_display_message_hints_remediation() {
    // R282 UnknownMapping variant.
    let err = LivelinessSubscriberAliasError::UnknownMapping(42);
    let msg = format!("{err}");
    assert!(msg.contains("42"));
    assert!(msg.contains("send_declare_keyexpr"));

    // R283 NotEstablished variant.
    let err = LivelinessSubscriberAliasError::NotEstablished;
    let msg = format!("{err}");
    assert!(msg.contains("not yet Established"));
    assert!(msg.contains("is_established"));
}

#[cfg(feature = "liveliness-token")]
#[test]
fn liveliness_token_id_counter_independent_of_request_id() {
    // Token id space is a separate AtomicU64 from the request id
    // counter (R239) — declaring a token before any query must
    // still start the token counter at 1 regardless of how many
    // request ids were burned, and vice versa. This pins the
    // independent-counter invariant documented on
    // SessionLinkActions::next_outbound_token_id.
    let (session, _driver) = build_session();
    // Burn three request ids first.
    let r0 = session.actions().alloc_next_request_id();
    let r1 = session.actions().alloc_next_request_id();
    let r2 = session.actions().alloc_next_request_id();
    assert_eq!((r0, r1, r2), (0, 1, 2));
    // Token allocation still starts from its own first id, 1.
    let t = session
        .declare_token("liveliness/x", LivelinessOptions::default())
        .expect("hardcoded canonical literal keyexpr");
    assert_eq!(
        t.id(),
        1,
        "token id counter independent from request id counter"
    );
    std::mem::forget(t);
}

// ── matching listener rows apart from the links asked for them ──

/// Hand `body`, a peer's declaration, to the session's remote subscriber table as its dispatch
/// does, staging what the watches it moves fire; nothing is drained.
#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
fn stage_remote_subscriber(
    session: &TokioSession,
    body: &wz_codecs::declare::DeclareOwnedVariant<sce_forge_runtime::codec::Heap>,
) {
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                body,
                &hashbrown::HashMap::new(),
            )
        });
}

/// A matching row is registered with no link asked, an announcement asks one link and its drop
/// ends the interest, and the row outlives it: it still hears a peer's subscriber after the
/// announcement went, and nothing after its own drop. Red on an announcement whose drop takes
/// the watch out (the row would not hear the peer), or a row whose drop leaves the watch in.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-subscriber",
    feature = "declare-interest"
))]
#[test]
fn a_matching_row_outlives_what_its_link_was_asked_of_it() {
    use std::sync::{Arc, Mutex};

    let (session, driver) = build_session();
    let pubr = session.declare_publisher("match/row", PublishOptions::put());
    let before = driver.frame_count();
    let log: Arc<Mutex<Vec<bool>>> = Arc::default();
    let row = pubr
        .register_matching_row({
            let log = log.clone();
            move |status: MatchingStatus| log.lock().unwrap().push(status.matching)
        })
        .expect("session-matching is on in this build");
    assert_eq!(driver.frame_count(), before, "a row alone asks no link");
    let asked = session
        .announce_matching_row(&row)
        .expect("the test link takes the interest");
    assert_eq!(driver.frame_count(), before + 1, "one Interest for the row");
    drop(asked);
    assert_eq!(
        driver.frame_count(),
        before + 2,
        "the announcement's drop ends the interest"
    );
    stage_remote_subscriber(&session, &make_decl_subscriber(1, "match/row"));
    session.drain_deferred_fires();
    assert_eq!(
        *log.lock().unwrap(),
        vec![true],
        "the row outlives what its link was asked"
    );
    drop(row);
    stage_remote_subscriber(&session, &make_undecl_subscriber(1));
    session.drain_deferred_fires();
    assert_eq!(
        *log.lock().unwrap(),
        vec![true],
        "the row's drop takes its watch out"
    );
    assert_eq!(
        driver.frame_count(),
        before + 2,
        "the row's drop tells no link"
    );
}

/// What a callback holds, telling when it is let go of.
#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
struct Witness(std::sync::Arc<std::sync::atomic::AtomicBool>);

#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
impl Witness {
    /// Used from the callback, so the closure holds the whole witness.
    fn seen(&self) {}
}

#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
impl Drop for Witness {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A row retired from outside its callback, while a call of it runs on another thread, hands
/// back a release whose wait returns only once that call has returned and the callback has been
/// let go of. The call is held until the wait has begun, or until the retirer is past it, so the
/// test ends either way. Red on a release that does not wait (`MatchingRowRelease::wait`): the
/// retirer reads the callback still held.
#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
#[test]
fn a_matching_row_retired_from_outside_waits_for_the_call_another_thread_runs() {
    use std::sync::atomic::AtomicBool;
    use std::sync::{mpsc, Arc, OnceLock};

    let (session, _driver) = build_session();
    let pubr = session.declare_publisher("match/busy", PublishOptions::put());
    let let_go_of: Arc<AtomicBool> = Arc::default();
    let retired: Arc<AtomicBool> = Arc::default();
    let waits: Arc<OnceLock<Arc<super::matching_listener::LetGo>>> = Arc::default();
    let (entered_tx, entered_rx) = mpsc::channel();
    let callback = {
        let witness = Witness(let_go_of.clone());
        let retired = retired.clone();
        let waits = waits.clone();
        move |_status: MatchingStatus| {
            witness.seen();
            entered_tx.send(()).expect("the test waits for the call");
            let waits = waits.get().expect("set before the verdict is staged");
            while !waits.waited_on() && !retired.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
        }
    };
    let row = pubr
        .register_matching_row(callback)
        .expect("session-matching is on in this build");
    assert!(waits.set(row.let_go()).is_ok(), "set once");
    stage_remote_subscriber(&session, &make_decl_subscriber(1, "match/busy"));
    std::thread::scope(|scope| {
        let drainer = {
            let session = session.clone();
            scope.spawn(move || session.drain_deferred_fires())
        };
        entered_rx.recv().expect("the drainer runs the row's call");
        assert!(
            !let_go_of.load(Ordering::SeqCst),
            "a call runs: its callback is held"
        );
        let retirer = scope.spawn(|| {
            row.retire().wait();
            let after_wait = let_go_of.load(Ordering::SeqCst);
            retired.store(true, Ordering::SeqCst);
            after_wait
        });
        assert!(
            retirer.join().expect("the retirer"),
            "the wait returned only once the callback was let go of"
        );
        drainer.join().expect("the drainer");
    });
}

/// A row retired from inside its own call is not let go of while that call runs, and is let go
/// of as it returns, so the release a caller there is handed has nothing left to wait for. Red on
/// a retirement that drops the callback under the call (`DeferredListenerCell::kill` taking a
/// callback that is out) or one that waits for itself (the test hangs).
#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
#[test]
fn a_matching_row_retired_inside_its_own_call_is_let_go_of_as_the_call_returns() {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let pubr = session.declare_publisher("match/self", PublishOptions::put());
    let let_go_of: Arc<AtomicBool> = Arc::default();
    let held_in_call: Arc<AtomicBool> = Arc::default();
    let calls: Arc<Mutex<u32>> = Arc::default();
    let rows: Arc<Mutex<Option<MatchingListenerRow>>> = Arc::default();
    let releases: Arc<Mutex<Option<MatchingRowRelease>>> = Arc::default();
    let callback = {
        let witness = Witness(let_go_of.clone());
        let let_go_of = let_go_of.clone();
        let (held_in_call, calls, rows, releases) = (
            held_in_call.clone(),
            calls.clone(),
            rows.clone(),
            releases.clone(),
        );
        move |_status: MatchingStatus| {
            witness.seen();
            *calls.lock().unwrap() += 1;
            let row = rows.lock().unwrap().take().expect("the row is in its slot");
            *releases.lock().unwrap() = Some(row.retire());
            held_in_call.store(!let_go_of.load(Ordering::SeqCst), Ordering::SeqCst);
        }
    };
    let row = pubr
        .register_matching_row(callback)
        .expect("session-matching is on in this build");
    *rows.lock().unwrap() = Some(row);
    stage_remote_subscriber(&session, &make_decl_subscriber(1, "match/self"));
    session.drain_deferred_fires();
    assert!(
        held_in_call.load(Ordering::SeqCst),
        "the callback is held while its own call runs"
    );
    assert!(
        let_go_of.load(Ordering::SeqCst),
        "and let go of as the call returned"
    );
    releases
        .lock()
        .unwrap()
        .take()
        .expect("the call retired its row")
        .wait();
    stage_remote_subscriber(&session, &make_undecl_subscriber(1));
    session.drain_deferred_fires();
    assert_eq!(*calls.lock().unwrap(), 1, "a retired row is called no more");
}

/// A build without the subscriber registry or `session-matching` refuses a publisher's matching
/// row by name. Red on a refusal of another kind, or a row made with no watch to hold.
#[cfg(not(all(feature = "session-matching", feature = "declare-subscriber")))]
#[test]
fn a_matching_row_is_refused_without_the_feature() {
    let (session, _driver) = build_session();
    let pubr = session.declare_publisher("match/off", PublishOptions::put());
    assert_eq!(
        pubr.register_matching_row(|_| {}).err(),
        Some(MatchingListenerError::FeatureDisabled)
    );
}

// ── R311kh Publisher/Querier::declare_matching_listener ──

/// The publisher listener fires on transitions only: silent at
/// registration, `true` when a matching remote subscriber declares,
/// `false` when it undeclares, silent on a non-matching declare, and
/// silent after `undeclare()` — driven through the production
/// `dispatch_declare` path the drive loop runs. R311kz — each dispatch
/// is paired with `drain_deferred_fires()`, the production drive-loop
/// shape (the registry sink only stages; the drain runs the callback
/// outside the observer lock).
#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
#[test]
fn publisher_matching_listener_fires_on_transitions_only() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let pubr = session.declare_publisher("home/temp", PublishOptions::put());
    let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = pubr
        .declare_matching_listener(move |s| log_cb.lock().unwrap().push(s.matching))
        .expect("session-matching is on in this lane");
    assert!(
        log.lock().unwrap().is_empty(),
        "registration on a session with NO matching subscriber is silent \
         (pico fires the `true` arm only)"
    );

    use sce_forge_runtime::codec::Heap;
    use wz_codecs::declare::DeclareOwnedVariant;
    let dispatch = |body: &DeclareOwnedVariant<Heap>| {
        session
            .observer()
            .lock()
            .unwrap()
            .with_parts(|app_half, mut face_half| {
                app_half.remote_subscribers.dispatch_declare(
                    face_half.remote.subscribers_mut(),
                    body,
                    &HashMap::new(),
                )
            });
        // R311kz — observer lock dropped; run the staged fires.
        session.drain_deferred_fires();
    };

    dispatch(&make_decl_subscriber(1, "garage/door"));
    assert!(
        log.lock().unwrap().is_empty(),
        "non-matching remote subscriber is silent"
    );

    dispatch(&make_decl_subscriber(2, "home/temp"));
    assert_eq!(*log.lock().unwrap(), vec![true], "flip false -> true");
    assert_eq!(
        pubr.get_matching_status(),
        MatchingStatus { matching: true },
        "poll agrees with the callback verdict"
    );

    dispatch(&make_undecl_subscriber(2));
    assert_eq!(
        *log.lock().unwrap(),
        vec![true, false],
        "flip true -> false"
    );

    assert!(listener.undeclare(), "undeclare removes the watch");
    dispatch(&make_decl_subscriber(3, "home/temp"));
    assert_eq!(
        *log.lock().unwrap(),
        vec![true, false],
        "no fire after undeclare"
    );
}

/// Registering a listener when a matching remote subscriber is ALREADY
/// declared DELIVERS `true` before the call returns — pico's
/// `_z_write_filter_ctx_add_callback` fire-before-insert
/// (`vendor/zenoh-pico/src/net/filtering.c:341-357`).
///
/// This is the SESSION-tier half of the fix and it is a separate test on
/// purpose. `MatchingWatchList::register`'s own unit test proves the registry
/// FIRES; it cannot prove the application is TOLD, because the Session tier
/// installs a deferred sink that only STAGES onto `session.fires`. Between the
/// two lies exactly the seam that has bitten this tree before: a stage that
/// nothing drains reaches the application as silence, and reads as "the
/// feature does not work" while every registry test stays green. So the
/// assertion here is made WITHOUT any `dispatch` / `drain_deferred_fires` of
/// the test's own — if `declare_matching_listener` did not drain on return,
/// the log would be empty at this point.
///
/// The ordering — subscriber declared FIRST, listener registered SECOND — is
/// what makes it the already-matching case, and it is the ordinary one for a
/// publisher joining an established session.
#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
#[test]
fn publisher_matching_listener_delivers_true_at_registration_when_already_matching() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();

    // A matching remote subscriber declares BEFORE any listener exists.
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_decl_subscriber(7, "home/temp"),
                &HashMap::new(),
            )
        });
    session.drain_deferred_fires();

    let pubr = session.declare_publisher("home/temp", PublishOptions::put());
    assert_eq!(
        pubr.get_matching_status(),
        MatchingStatus { matching: true },
        "precondition: the publisher IS already matching"
    );

    let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = pubr
        .declare_matching_listener(move |s| log_cb.lock().unwrap().push(s.matching))
        .expect("session-matching is on in this lane");

    assert_eq!(
        *log.lock().unwrap(),
        vec![true],
        "an already-matching registration must have DELIVERED `true` by the \
         time it returned; an empty log here means the fire was staged and \
         never drained"
    );

    // And the watch is seeded, so the next flip is the real `false` — not a
    // duplicate `true`.
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_undecl_subscriber(7),
                &HashMap::new(),
            )
        });
    session.drain_deferred_fires();
    assert_eq!(*log.lock().unwrap(), vec![true, false]);
    assert!(listener.undeclare());
}

/// Q-side mirror of the registration-fire: an already-matching QUERIER is told
/// at registration too, so the pub/query halves cannot drift apart.
#[cfg(all(feature = "session-matching", feature = "declare-queryable"))]
#[test]
fn querier_matching_listener_delivers_true_at_registration_when_already_matching() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(9, "home/**"),
                &HashMap::new(),
            )
        });
    session.drain_deferred_fires();

    let querier = session.declare_querier("home/temp", QueryOptions::get());
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: true },
        "precondition: the querier IS already matching"
    );

    let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = querier
        .declare_matching_listener(move |s| log_cb.lock().unwrap().push(s.matching))
        .expect("session-matching is on in this lane");
    assert_eq!(
        *log.lock().unwrap(),
        vec![true],
        "already-matching querier registration must DELIVER `true`"
    );
    assert!(listener.undeclare());
}

/// Q-side mirror: the querier listener watches the remote QUERYABLE set.
#[cfg(all(feature = "session-matching", feature = "declare-queryable"))]
#[test]
fn querier_matching_listener_fires_on_remote_queryable_transitions() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = querier
        .declare_matching_listener(move |s| log_cb.lock().unwrap().push(s.matching))
        .expect("session-matching is on in this lane");

    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(7, "home/temp"),
                &HashMap::new(),
            )
        });
    session.drain_deferred_fires();
    assert_eq!(*log.lock().unwrap(), vec![true]);

    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_undecl_queryable(7),
                &HashMap::new(),
            )
        });
    session.drain_deferred_fires();
    assert_eq!(*log.lock().unwrap(), vec![true, false]);

    assert!(listener.undeclare());
}

// ── R311y797 — the WATCH must answer what the POLL answers ────────────
//
// These live at the session tier deliberately, and R311y788's own damage
// probe is the reason: a registry-only test cannot see the delivery seam
// (removing the deferred-fire drain left all four registry unit tests
// green and reddened only the session-tier one).

/// A LOCAL queryable declared after the listener flips the watch. Before
/// this round the querier's watch stood on the remote registry alone, so
/// declaring a queryable on the same session fired nothing at all.
#[cfg(all(feature = "session-matching", feature = "query-queryable"))]
#[test]
fn querier_matching_listener_fires_when_a_local_queryable_is_declared() {
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = querier
        .declare_matching_listener(move |s| log_cb.lock().unwrap().push(s.matching))
        .expect("session-matching is on in this lane");
    assert!(
        log.lock().unwrap().is_empty(),
        "registration on a session with NO queryable anywhere is silent"
    );

    let queryable = session
        .declare_queryable("home/temp", QueryableOptions::default(), |_q, _r| {})
        .expect("query-queryable is on in this lane");
    session.drain_deferred_fires();
    assert_eq!(
        *log.lock().unwrap(),
        vec![true],
        "a queryable on THIS session flips the watch, exactly as it flips \
         the poll"
    );

    drop(queryable);
    session.drain_deferred_fires();
    assert_eq!(
        *log.lock().unwrap(),
        vec![true, false],
        "and its undeclare flips it back"
    );
    assert!(listener.undeclare());
}

/// Registration SEEDS from both halves, so a listener created while a
/// local queryable already answers fires `true` immediately — the same
/// verdict the poll reports at that instant. A seed that read only the
/// remote registry would stay silent here and then disagree with the poll
/// for the life of the listener.
#[cfg(all(feature = "session-matching", feature = "query-queryable"))]
#[test]
fn querier_matching_listener_registration_seeds_from_the_local_half_too() {
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let _q = session
        .declare_queryable("home/temp", QueryableOptions::default(), |_q, _r| {})
        .expect("query-queryable is on in this lane");
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    assert_eq!(
        querier.get_matching_status(),
        MatchingStatus { matching: true },
        "precondition: the poll already says true"
    );

    let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = querier
        .declare_matching_listener(move |s| log_cb.lock().unwrap().push(s.matching))
        .expect("session-matching is on in this lane");
    assert_eq!(
        *log.lock().unwrap(),
        vec![true],
        "an already-matching registration must DELIVER `true`, and the \
         local queryable is the only thing making it match"
    );
    assert!(listener.undeclare());
}

/// The watch keeps applying the querier's TARGET, not just its keyexpr.
/// Registered by an `AllComplete` querier, it stays silent while only an
/// INCOMPLETE local queryable exists and fires when a complete one
/// arrives — the flip a keyexpr-only watch key would have delivered on
/// the first declaration.
#[cfg(all(
    feature = "session-matching",
    feature = "query-queryable",
    feature = "query-target"
))]
#[test]
fn querier_matching_listener_keeps_applying_the_all_complete_target() {
    use std::sync::{Arc, Mutex};
    use wz_session_core::query_mode::QueryTarget;

    let (session, _driver) = build_session();
    let querier = session.declare_querier(
        "home/temp",
        QueryOptions::get().with_target(QueryTarget::AllComplete),
    );
    let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = querier
        .declare_matching_listener(move |s| log_cb.lock().unwrap().push(s.matching))
        .expect("session-matching is on in this lane");

    let incomplete = session
        .declare_queryable(
            "home/temp",
            QueryableOptions::default().with_complete(false),
            |_q, _r| {},
        )
        .expect("query-queryable is on in this lane");
    session.drain_deferred_fires();
    assert!(
        log.lock().unwrap().is_empty(),
        "an incomplete queryable does not satisfy an AllComplete watch"
    );
    drop(incomplete);
    session.drain_deferred_fires();

    let _complete = session
        .declare_queryable(
            "home/temp",
            QueryableOptions::default().with_complete(true),
            |_q, _r| {},
        )
        .expect("query-queryable is on in this lane");
    session.drain_deferred_fires();
    assert_eq!(
        *log.lock().unwrap(),
        vec![true],
        "the complete queryable flips it exactly once"
    );
    assert!(listener.undeclare());
}

/// The SESSION-LOCAL half reaches the watch on the PRODUCTION INBOUND
/// path, not only at registration and on local declares. A peer's
/// UndeclQueryable arriving through the observer fan must not flip a
/// watch that a session-local queryable is holding `true`.
///
/// Driven through `Session::dispatch_iteration_event` deliberately: the
/// registry's own `dispatch_declare` passes a `false` local half by
/// contract, so a test that used it would prove nothing about the fan —
/// and the fan is the only thing that runs in production.
#[cfg(all(
    feature = "session-matching",
    feature = "query-queryable",
    feature = "declare-queryable"
))]
#[test]
fn an_inbound_peer_undeclare_does_not_flip_a_watch_a_local_queryable_holds() {
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let _local = session
        .declare_queryable("home/temp", QueryableOptions::default(), |_q, _r| {})
        .expect("query-queryable is on in this lane");
    let querier = session.declare_querier("home/temp", QueryOptions::get());
    let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = querier
        .declare_matching_listener(move |s| log_cb.lock().unwrap().push(s.matching))
        .expect("session-matching is on in this lane");
    assert_eq!(
        *log.lock().unwrap(),
        vec![true],
        "the local queryable already answers, so registration fires true"
    );

    let fan = |body: wz_codecs::declare::DeclareOwnedVariant<sce_forge_runtime::codec::Heap>| {
        let declare = wz_codecs::declare::DeclareOwned {
            header: wz_codecs::wire_const::N_MID_DECLARE,
            interest_id: Default::default(),
            extensions: Default::default(),
            body,
        };
        let outcome = vec![wz_session_core::network_message::NetworkMessage::Declare(
            Box::new(declare),
        )];
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            session.dispatch_iteration_event(event)
        });
    };

    fan(make_decl_queryable(50, "home/temp"));
    fan(make_undecl_queryable(50));
    assert_eq!(
        *log.lock().unwrap(),
        vec![true],
        "the peer came and went, but the LOCAL queryable still answers — \
         a fan that dropped the local half would have fired `false` here"
    );

    drop(_local);
    session.drain_deferred_fires();
    assert_eq!(
        *log.lock().unwrap(),
        vec![true, false],
        "only when the local half goes too does the verdict flip"
    );
    assert!(listener.undeclare());
}

/// R311y797 — the PUBLISHER-plane defect this round found while building
/// the querier twin: R311y788 gated the poll on the publisher's
/// `allowed_destination` but the WATCH stored only a keyexpr, so every
/// re-evaluation answered as if the locality were `Any`.
///
/// A `Locality::SessionLocal` publisher polls `false` on a purely remote
/// subscriber; its listener must agree. The disagreement is what this
/// pins, so the assertion is on BOTH surfaces at the same instant.
#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
#[test]
fn a_session_local_publishers_watch_agrees_with_its_poll_about_a_peer() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};
    use wz_session_core::locality::Locality;

    let (session, _driver) = build_session();
    let pubr = session.declare_publisher(
        "home/temp",
        PublishOptions::put().with_locality(Locality::SessionLocal),
    );
    let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = pubr
        .declare_matching_listener(move |s| log_cb.lock().unwrap().push(s.matching))
        .expect("session-matching is on in this lane");

    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_decl_subscriber(97, "home/temp"),
                &HashMap::new(),
            )
        });
    session.drain_deferred_fires();

    assert_eq!(
        pubr.get_matching_status(),
        MatchingStatus { matching: false },
        "a SessionLocal publisher never reaches a peer, so the poll is false"
    );
    assert!(
        log.lock().unwrap().is_empty(),
        "and the WATCH must say the same thing — before this round it \
         fired `true` here while the poll said false"
    );
    assert!(listener.undeclare());
}

/// The anti-vacuity twin of the test above: the identical fixture with a
/// `Locality::Any` publisher DOES fire, so the silence there is the
/// locality gate and not a broken dispatch.
#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
#[test]
fn an_any_locality_publishers_watch_still_fires_on_the_same_peer() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let pubr = session.declare_publisher("home/temp", PublishOptions::put());
    let log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = pubr
        .declare_matching_listener(move |s| log_cb.lock().unwrap().push(s.matching))
        .expect("session-matching is on in this lane");

    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_decl_subscriber(98, "home/temp"),
                &HashMap::new(),
            )
        });
    session.drain_deferred_fires();

    assert_eq!(
        pubr.get_matching_status(),
        MatchingStatus { matching: true }
    );
    assert_eq!(*log.lock().unwrap(), vec![true]);
    assert!(listener.undeclare());
}

// ── R311y771 the matching listener ASKS for what it watches ──

/// R311y771 THE DISCRIMINATOR at the session tier. A publisher's matching
/// listener now puts an `Interest` on the wire asking the peer for its
/// SUBSCRIBER declarations, because a zenoh router propagates a subscriber
/// declaration to a face only when that face's own `remote_interests` carries
/// `options.subscribers()` and matches the resource
/// (`hat/router/pubsub.rs:120-125`). Before this round wz emitted only TOKEN
/// interests, so `RemoteSubscriberRegistry` — and every matching listener
/// standing on it — stayed permanently empty against zenohd, silently.
///
/// Asserted on the BYTES THAT LEFT, not on a builder call: the expectation is
/// encoded independently and searched for inside the recorded transport
/// frame. And the TOKEN form of the same keyexpr is asserted ABSENT in the
/// same test — without that, an emit that kept the old `TO` byte would still
/// satisfy "one interest frame was sent".
#[cfg(all(
    feature = "session-matching",
    feature = "declare-subscriber",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn a_publisher_matching_listener_asks_the_peer_for_subscriber_declarations() {
    use wz_session_core::interest_build::{
        build_interest_liveliness_subscriber, build_interest_subscribers,
    };

    let (session, driver) = build_session();
    mark_session_established(&session);

    // R2577 — the DECLARE now emits an Interest of its own, so the baseline is
    // taken after it. The listener's emit is deliberately NOT folded into the
    // publisher's: the listener asks for a fresh `current=true` replay to seed
    // the watch it is installing, while the publisher's standing interest was
    // replayed before that watch existed. Two asks, two lifetimes -- and the
    // redundancy is named rather than assumed harmless: see the §5.4 residual.
    let pubr = session.declare_publisher("home/temp", PublishOptions::put());
    let baseline = driver.frame_count();
    let listener = pubr
        .declare_matching_listener(|_| {})
        .expect("session-matching + declare-interest are on in this lane");

    assert_eq!(
        driver.frame_count(),
        baseline + 1,
        "declaring the listener must emit exactly one frame -- the Interest",
    );
    let frame = driver.frame_bytes(baseline);

    // The id comes from the HANDLE, not a hardcoded 0: an emit that allocated
    // one id and reported another would still satisfy a literal expectation.
    let id = listener.interest_id();
    let wanted = build_interest_subscribers(
        id,
        /*current=*/ true,
        /*future=*/ true,
        /*mapping_id=*/ 0,
        Some("home/temp"),
    )
    .unwrap()
    .try_as_borrowed()
    .expect("test: <=N exts by construction")
    .encode_to_vec();
    assert!(
        frame.windows(wanted.len()).any(|w| w == wanted),
        "the emitted frame must carry a SUBSCRIBERS Interest for the \
         publisher's keyexpr; frame was {frame:02x?}",
    );

    // ANTI-VACUITY: the byte that matters is the KIND bit, so the token form
    // of the identical keyexpr and mode must NOT be what went out.
    let token_form = build_interest_liveliness_subscriber(
        id,
        /*history=*/ true,
        /*mapping_id=*/ 0,
        Some("home/temp"),
    )
    .unwrap()
    .try_as_borrowed()
    .expect("test: <=N exts by construction")
    .encode_to_vec();
    assert!(
        !frame.windows(token_form.len()).any(|w| w == token_form),
        "a TOKENS interest is what wz used to send and is not what a router \
         gates subscriber propagation on",
    );
    assert_eq!(
        driver.frame_reliability(baseline),
        Reliability::Reliable,
        "the Interest must precede the declarations it asks for, so it rides \
         the reliable channel like every other declaration-plane emit",
    );
}

/// The QUERYABLE-plane twin, and the anti-vacuity PAIR for the test above: a
/// third distinct kind bit, so an emit hardcoded to either of the other two
/// cannot satisfy both tests. Router gate: `hat/router/queries.rs:255-259`.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-queryable",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn a_querier_matching_listener_asks_the_peer_for_queryable_declarations() {
    use wz_session_core::interest_build::{build_interest_queryables, build_interest_subscribers};

    let (session, driver) = build_session();
    mark_session_established(&session);

    // R2577 — the DECLARE emits a QUERYABLES Interest of its own now, so the
    // baseline is taken after it; this test's subject is the LISTENER's ask.
    let querier = session.declare_querier("demo/**", QueryOptions::default());
    let baseline = driver.frame_count();
    let listener = querier
        .declare_matching_listener(|_| {})
        .expect("session-matching + declare-interest are on in this lane");

    assert_eq!(driver.frame_count(), baseline + 1);
    let frame = driver.frame_bytes(baseline);
    let id = listener.interest_id();

    let wanted = build_interest_queryables(id, true, true, 0, Some("demo/**"))
        .unwrap()
        .try_as_borrowed()
        .expect("test: <=N exts by construction")
        .encode_to_vec();
    assert!(
        frame.windows(wanted.len()).any(|w| w == wanted),
        "the emitted frame must carry a QUERYABLES Interest; frame was {frame:02x?}",
    );

    let subscriber_form = build_interest_subscribers(id, true, true, 0, Some("demo/**"))
        .unwrap()
        .try_as_borrowed()
        .expect("test: <=N exts by construction")
        .encode_to_vec();
    assert!(
        !frame
            .windows(subscriber_form.len())
            .any(|w| w == subscriber_form),
        "a querier must not ask for SUBSCRIBERS -- that would widen what the \
         router forwards to this face beyond what the watch reads",
    );
}

/// Undeclaring the listener RETRACTS the interest. Without this the peer keeps
/// streaming declarations into a registry no watch reads for the rest of the
/// session — the leak that is the whole reason the emit lives on the listener
/// (which has a lifecycle) rather than on `declare_publisher` (which has
/// none).
///
/// The Final is matched BY ID against the id the declare allocated, so a
/// retract that named some other interest would fail here rather than merely
/// producing "some second frame".
#[cfg(all(
    feature = "session-matching",
    feature = "declare-subscriber",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn undeclaring_a_matching_listener_retracts_the_interest_it_declared() {
    use wz_session_core::interest_build::build_interest_final;

    let (session, driver) = build_session();
    mark_session_established(&session);
    let pubr = session.declare_publisher("home/temp", PublishOptions::put());
    let listener = pubr
        .declare_matching_listener(|_| {})
        .expect("session-matching + declare-interest are on in this lane");
    let declared_id = listener.interest_id();
    let after_declare = driver.frame_count();

    assert!(listener.undeclare(), "undeclare removes the watch");

    assert_eq!(
        driver.frame_count(),
        after_declare + 1,
        "undeclare must emit exactly one frame -- the Interest(Final)",
    );
    let expected = build_interest_final(declared_id)
        .try_as_borrowed()
        .expect("Final carries no exts")
        .encode_to_vec();
    let frame = driver.frame_bytes(after_declare);
    assert!(
        frame.windows(expected.len()).any(|w| w == expected),
        "the retract must name the id the declare allocated ({declared_id}); \
         frame was {frame:02x?}",
    );
}

/// TWO listeners on one session take TWO interest ids, and each retracts its
/// OWN. Pinned because the handle carries an id it did not itself allocate:
/// if the wire id were taken from the registry's watch-list slot instead of
/// `alloc_next_interest_id`, both listeners would collide on the peer's
/// interest table and the first undeclare would retract the second's stream.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn two_matching_listeners_take_two_interest_ids_and_retract_their_own() {
    use wz_session_core::interest_build::build_interest_final;

    let (session, driver) = build_session();
    mark_session_established(&session);

    let pubr = session.declare_publisher("home/temp", PublishOptions::put());
    let first = pubr
        .declare_matching_listener(|_| {})
        .expect("declare-interest is on in this lane");
    let querier = session.declare_querier("demo/**", QueryOptions::default());
    let second = querier
        .declare_matching_listener(|_| {})
        .expect("declare-interest is on in this lane");

    let (a, b) = (first.interest_id(), second.interest_id());
    assert_ne!(
        a, b,
        "each listener must hold its own wire interest id -- a shared id \
         means one undeclare kills the other's stream",
    );

    let before = driver.frame_count();
    assert!(second.undeclare());
    let retract = driver.frame_bytes(before);
    let expected_b = build_interest_final(b)
        .try_as_borrowed()
        .expect("Final carries no exts")
        .encode_to_vec();
    let expected_a = build_interest_final(a)
        .try_as_borrowed()
        .expect("Final carries no exts")
        .encode_to_vec();
    assert!(
        retract.windows(expected_b.len()).any(|w| w == expected_b),
        "the second listener's undeclare must retract ITS id ({b})",
    );
    assert!(
        !retract.windows(expected_a.len()).any(|w| w == expected_a),
        "and must not retract the first listener's id ({a}), which is still \
         watching",
    );
}

/// A matching listener's Interest takes a `u32` interest id: once the space is
/// spent the publisher's listener is refused, its watch rolled back and no
/// Interest emitted. CONTROL: the same declare before the spend registers.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-subscriber",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn a_publisher_matching_listener_is_refused_once_every_interest_id_is_spent() {
    let (session, driver) = build_session();
    mark_session_established(&session);
    let pubr = session.declare_publisher("home/temp", PublishOptions::put());
    let control = pubr
        .declare_matching_listener(|_| {})
        .expect("CONTROL: ids remain");
    let watches = || {
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.remote_subscribers.matching_listener_len())
    };
    assert_eq!(watches(), 1);
    spend_interest_ids(&session);
    let frames = driver.frame_count();
    assert_eq!(
        pubr.declare_matching_listener(|_| {}).err(),
        Some(MatchingListenerError::IdsExhausted)
    );
    assert_eq!(watches(), 1, "the refused listener's watch is rolled back");
    assert_eq!(driver.frame_count(), frames, "no Interest is emitted");
    drop(control);
}

/// The matching listeners of a session's publishers and queriers are held to the one
/// `MAX_MATCHING_LISTENERS` its creator stated: with two held, a third is refused on either
/// plane before its watch is registered or its Interest emitted, and a listener let go makes room.
/// Turned red by the publisher or the querier registering without asking
/// `admits_matching_listener`, or by that answer counting one plane's watches alone.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-subscriber",
    feature = "declare-queryable"
))]
#[test]
fn a_matching_listener_past_the_sessions_bound_is_refused_on_either_plane() {
    use wz_session_core::limit_binding::{LimitSpec, Quota};
    use wz_session_core::limits::{MaxMatchingListeners, SessionLimits};

    let mut limits = SessionLimits::defaults();
    let stated = limits.select_max_matching_listeners(Quota::at_most(2));
    if MaxMatchingListeners::DOMAIN.is_singleton() {
        assert!(stated.is_err(), "a build of one value refuses two");
        return;
    }
    stated.expect("two is inside the domain");
    let (actions, driver) = recording_actions();
    let observer = Arc::new(crate::sync::PlainMutex::new(
        ApplicationLayerObserver::with_limits(&limits),
    ));
    let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
    mark_session_established(&session);
    let pubr = session.declare_publisher("demo/bound", PublishOptions::put());
    let querier = session.declare_querier("demo/bound", QueryOptions::default());
    let first = pubr
        .declare_matching_listener(|_| {})
        .expect("the first listener fits");
    let _second = querier
        .declare_matching_listener(|_| {})
        .expect("the second listener fits");
    let watches = || {
        session.observer().lock().unwrap().read_app(|app_half| {
            app_half.remote_subscribers.matching_listener_len()
                + app_half.remote_queryables.matching_listener_len()
        })
    };
    assert_eq!(watches(), 2);
    let frames = driver.frame_count();
    assert_eq!(
        pubr.declare_matching_listener(|_| {}).err(),
        Some(MatchingListenerError::TableFull)
    );
    assert_eq!(
        querier.declare_matching_listener(|_| {}).err(),
        Some(MatchingListenerError::TableFull)
    );
    assert_eq!(watches(), 2, "no refused watch is registered");
    assert_eq!(driver.frame_count(), frames, "no Interest is emitted");

    assert!(first.undeclare());
    pubr.declare_matching_listener(|_| {})
        .expect("a listener let go makes room");
}

/// A matching listener's watch holds its publisher's key in place: on a key longer than it holds
/// the listener is refused before anything is registered or emitted, while the poll of the same
/// publisher, which keeps no key, still answers.
#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
#[test]
fn a_publisher_matching_listener_past_the_watch_key_bound_is_refused() {
    let (session, driver) = build_session();
    mark_session_established(&session);
    let long = format!(
        "home/{}",
        "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES)
    );
    let pubr = session.declare_publisher(long, PublishOptions::put());
    let frames = driver.frame_count();
    assert_eq!(
        pubr.declare_matching_listener(|_| {}).err(),
        Some(MatchingListenerError::KeyexprTooLong)
    );
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.remote_subscribers.matching_listener_len()),
        0,
        "no watch is registered"
    );
    assert_eq!(driver.frame_count(), frames, "no Interest is emitted");
    assert!(
        !pubr.get_matching_status().matching,
        "the poll answers over the borrowed key"
    );
}

/// The querier's twin of the publisher's refusal above.
#[cfg(all(feature = "session-matching", feature = "declare-queryable"))]
#[test]
fn a_querier_matching_listener_past_the_watch_key_bound_is_refused() {
    let (session, driver) = build_session();
    mark_session_established(&session);
    let long = format!(
        "demo/{}",
        "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES)
    );
    let querier = session.declare_querier(long, QueryOptions::default());
    let frames = driver.frame_count();
    assert_eq!(
        querier.declare_matching_listener(|_| {}).err(),
        Some(MatchingListenerError::KeyexprTooLong)
    );
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.remote_queryables.matching_listener_len()),
        0,
        "no watch is registered"
    );
    assert_eq!(driver.frame_count(), frames, "no Interest is emitted");
    assert!(
        !querier.get_matching_status().matching,
        "the poll answers over the borrowed key"
    );
}

/// The querier's twin of the publisher's refusal above.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-queryable",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn a_querier_matching_listener_is_refused_once_every_interest_id_is_spent() {
    let (session, driver) = build_session();
    mark_session_established(&session);
    let querier = session.declare_querier("demo/**", QueryOptions::default());
    spend_interest_ids(&session);
    let frames = driver.frame_count();
    assert_eq!(
        querier.declare_matching_listener(|_| {}).err(),
        Some(MatchingListenerError::IdsExhausted)
    );
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.remote_queryables.matching_listener_len()),
        0,
        "the refused listener's watch is rolled back"
    );
    assert_eq!(driver.frame_count(), frames, "no Interest is emitted");
}

/// A publisher declared once the interest ids are spent asks the neighbour
/// nothing and holds no reference, so its drop retracts nothing either.
/// CONTROL: a publisher on another key, declared before the spend, holds one.
#[cfg(all(
    feature = "session-matching",
    feature = "declare-interest",
    feature = "codec-declare"
))]
#[test]
fn a_publisher_declared_once_the_interest_ids_are_spent_asks_nothing() {
    let (session, driver) = build_session();
    let control = session.declare_publisher("home/before", PublishOptions::put());
    assert!(
        session
            .matching_interest_id(crate::session::MatchingPlane::Subscribers, "home/before")
            .is_some(),
        "CONTROL: a publisher declared while ids remain holds an interest"
    );
    spend_interest_ids(&session);
    let frames = driver.frame_count();
    let pubr = session.declare_publisher("home/after", PublishOptions::put());
    assert_eq!(
        session.matching_interest_id(crate::session::MatchingPlane::Subscribers, "home/after"),
        None,
        "no interest is held for the publisher past the last id"
    );
    assert_eq!(driver.frame_count(), frames, "no Interest is emitted");
    drop(pubr);
    assert_eq!(driver.frame_count(), frames, "and its drop sends no Final");
    drop(control);
}

/// R311kz — the F-6 deferred-fire contract end-to-end: the callback
/// runs OUTSIDE the observer mutex, so it may re-enter observer-locking
/// session APIs. The callback here (1) polls `get_matching_status`
/// (an observer-locking consult — the R311kj self-deadlock reproducer),
/// (2) declares a SECOND matching listener from inside the first, and
/// (3) self-undeclares via its own handle. Pre-R311kz every one of
/// these deadlocked on the std observer mutex.
#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
#[test]
fn matching_listener_callback_may_reenter_session_apis() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let pubr = session.declare_publisher("home/temp", PublishOptions::put());

    // Self-handle slot: the callback needs its own MatchingListener to
    // self-undeclare (two-phase init, the handle exists only after
    // registration).
    type ListenerSlot = Arc<Mutex<Option<MatchingListener>>>;
    let slot: ListenerSlot = Arc::new(Mutex::new(None));
    let observed: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let inner_log: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));

    let slot_cb = slot.clone();
    let observed_cb = observed.clone();
    let inner_log_cb = inner_log.clone();
    let pubr_cb = pubr.clone();
    let listener = pubr
        .declare_matching_listener(move |s| {
            // (1) Observer-locking consult from inside the callback.
            let polled = pubr_cb.get_matching_status();
            observed_cb
                .lock()
                .unwrap()
                .push(polled.matching && s.matching);
            // (2) Register ANOTHER listener from inside the callback.
            let inner_log = inner_log_cb.clone();
            let inner = pubr_cb
                .declare_matching_listener(move |s2| {
                    inner_log.lock().unwrap().push(s2.matching);
                })
                .expect("re-entrant registration must succeed");
            // Dropping the handle leaves the watch installed (explicit
            // undeclare only — no Drop hook, the documented contract).
            drop(inner);
            // (3) Self-undeclare via the listener's own handle.
            if let Some(me) = slot_cb.lock().unwrap().take() {
                assert!(me.undeclare(), "self-undeclare succeeds");
            }
        })
        .expect("session-matching is on in this lane");
    *slot.lock().unwrap() = Some(listener);

    use sce_forge_runtime::codec::Heap;
    use wz_codecs::declare::DeclareOwnedVariant;
    let dispatch = |body: &DeclareOwnedVariant<Heap>| {
        session
            .observer()
            .lock()
            .unwrap()
            .with_parts(|app_half, mut face_half| {
                app_half.remote_subscribers.dispatch_declare(
                    face_half.remote.subscribers_mut(),
                    body,
                    &HashMap::new(),
                )
            });
        session.drain_deferred_fires();
    };

    // Flip false -> true: the outer callback fires once, polls the
    // (already-updated) status, registers the inner listener, and
    // self-undeclares — all without deadlocking.
    dispatch(&make_decl_subscriber(2, "home/temp"));
    assert_eq!(
        *observed.lock().unwrap(),
        vec![true],
        "callback ran once and the in-callback poll agreed with the verdict"
    );

    // Flip true -> false: the outer listener self-undeclared, so only
    // the inner listener observes the flip. The inner log therefore reads
    // `[true, false]`, not `[false]`: the inner listener was registered
    // from inside the outer callback, i.e. at a moment when the verdict was
    // ALREADY `true`, and pico fires an already-matching registration
    // immediately (`src/net/filtering.c:341-357`). Its `true` is the
    // registration fire; the `false` is this flip. Before that parity fix
    // this assertion read `[false]` — the seeded-but-silent shape.
    //
    // This also witnesses the fire being DELIVERED from a NESTED drain: the
    // inner registration stages while the outer callback is itself running
    // out of `drain_deferred_fires`, and the drain that
    // `declare_matching_listener` performs on return is what delivers it.
    dispatch(&make_undecl_subscriber(2));
    assert_eq!(
        *observed.lock().unwrap(),
        vec![true],
        "self-undeclared outer listener never fires again"
    );
    assert_eq!(
        *inner_log.lock().unwrap(),
        vec![true, false],
        "the listener registered from inside a callback is live"
    );
}

/// R311g1 NEG — with `session-matching` off the method keeps its
/// signature and rejects typed (build-time choice observed as a runtime
/// reject, never a missing symbol). Runs in the C1j subset lanes whose
/// base omits session-matching.
#[cfg(all(not(feature = "session-matching"), feature = "declare-subscriber"))]
#[test]
fn publisher_matching_listener_rejects_typed_when_feature_off() {
    let (session, _driver) = build_session();
    let pubr = session.declare_publisher("home/temp", PublishOptions::put());
    assert!(
        matches!(
            pubr.declare_matching_listener(|_| {}),
            Err(MatchingListenerError::FeatureDisabled)
        ),
        "session-matching off must reject typed"
    );
}
// ── R311lc Session::declare_remote_*_listener (deferred decl events) ──

/// R311lc — the subscriber-plane decl listener delivers BOTH event
/// directions as owned [`DeclEvent`]s through the deferred-fire queue
/// (dispatch + drain, the production drive-loop shape), and
/// `undeclare()` removes both staging sinks from the registry (the
/// R311lb id-keyed currency) so later activity is silent.
#[cfg(feature = "declare-subscriber")]
#[test]
fn remote_subscriber_listener_delivers_decl_and_undecl_events() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let baseline = {
        let obs = session.observer().lock().unwrap();
        (
            obs.read_app(|app_half| app_half.remote_subscribers.on_decl_len()),
            obs.read_app(|app_half| app_half.remote_subscribers.on_undecl_len()),
        )
    };
    let log: Arc<Mutex<Vec<DeclEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = session
        .declare_remote_subscriber_listener(move |e| log_cb.lock().unwrap().push(e))
        .expect("declare-subscriber is on in this lane");

    use sce_forge_runtime::codec::Heap;
    use wz_codecs::declare::DeclareOwnedVariant;
    let dispatch = |body: &DeclareOwnedVariant<Heap>| {
        session
            .observer()
            .lock()
            .unwrap()
            .with_parts(|app_half, mut face_half| {
                app_half.remote_subscribers.dispatch_declare(
                    face_half.remote.subscribers_mut(),
                    body,
                    &HashMap::new(),
                )
            });
        session.drain_deferred_fires();
    };

    dispatch(&make_decl_subscriber(5, "home/temp"));
    dispatch(&make_undecl_subscriber(5));
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            DeclEvent::Declared {
                id: 5,
                keyexpr: "home/temp".to_string(),
                peer: None,
                initial: false,
            },
            DeclEvent::Undeclared {
                id: 5,
                keyexpr: "home/temp".to_string(),
                peer: None,
            },
        ],
        "both directions arrive as owned events in wire order"
    );

    assert!(listener.undeclare(), "undeclare removes both observers");
    {
        let obs = session.observer().lock().unwrap();
        assert_eq!(
            (
                obs.read_app(|app_half| app_half.remote_subscribers.on_decl_len()),
                obs.read_app(|app_half| app_half.remote_subscribers.on_undecl_len()),
            ),
            baseline,
            "registry observer lists back to baseline (no leaked sinks)"
        );
    }
    dispatch(&make_decl_subscriber(6, "home/temp"));
    assert_eq!(log.lock().unwrap().len(), 2, "no fire after undeclare");
}

/// R311lc — queryable-plane mirror over `remote_queryables`.
#[cfg(feature = "declare-queryable")]
#[test]
fn remote_queryable_listener_delivers_decl_and_undecl_events() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let log: Arc<Mutex<Vec<DeclEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = session
        .declare_remote_queryable_listener(move |e| log_cb.lock().unwrap().push(e))
        .expect("declare-queryable is on in this lane");

    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_decl_queryable(7, "home/temp"),
                &HashMap::new(),
            )
        });
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_queryables.dispatch_declare(
                face_half.remote.queryables_mut(),
                &make_undecl_queryable(7),
                &HashMap::new(),
            )
        });
    // One drain runs both staged fires in stage order.
    session.drain_deferred_fires();
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            DeclEvent::Declared {
                id: 7,
                keyexpr: "home/temp".to_string(),
                peer: None,
                initial: false,
            },
            DeclEvent::Undeclared {
                id: 7,
                keyexpr: "home/temp".to_string(),
                peer: None,
            },
        ]
    );
    assert!(listener.undeclare());
}

/// A listener declared from what is held is told first each queryable the peer declared before
/// it, then what comes after, each once; the plain form is told only what comes after.
#[cfg(feature = "declare-queryable")]
#[test]
fn remote_queryable_listener_from_held_tells_what_the_peer_holds_first() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    use sce_forge_runtime::codec::Heap;
    use wz_codecs::declare::DeclareOwnedVariant;

    let (session, _driver) = build_session();
    let declare = |body: &DeclareOwnedVariant<Heap>| {
        session
            .observer()
            .lock()
            .unwrap()
            .with_parts(|app_half, mut face_half| {
                app_half.remote_queryables.dispatch_declare(
                    face_half.remote.queryables_mut(),
                    body,
                    &HashMap::new(),
                )
            });
    };
    declare(&make_decl_queryable(3, "home/held"));
    let held: Arc<Mutex<Vec<DeclEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let plain: Arc<Mutex<Vec<DeclEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let (held_cb, plain_cb) = (held.clone(), plain.clone());
    let from_held = session
        .declare_remote_queryable_listener_from_held(move |e| held_cb.lock().unwrap().push(e))
        .expect("declare-queryable is on in this lane");
    let live_only = session
        .declare_remote_queryable_listener(move |e| plain_cb.lock().unwrap().push(e))
        .expect("declare-queryable is on in this lane");
    declare(&make_decl_queryable(4, "home/live"));
    declare(&make_undecl_queryable(3));
    session.drain_deferred_fires();
    let declared = |id: u64, key: &str, initial: bool| DeclEvent::Declared {
        id,
        keyexpr: key.to_string(),
        peer: None,
        initial,
    };
    // The retraction names the key the held declaration was made on, which the wire omits.
    let retracted = DeclEvent::Undeclared {
        id: 3,
        keyexpr: "home/held".to_string(),
        peer: None,
    };
    assert_eq!(
        *held.lock().unwrap(),
        vec![
            declared(3, "home/held", true),
            declared(4, "home/live", false),
            retracted.clone(),
        ],
        "what was held, ahead of what came after"
    );
    assert_eq!(
        *plain.lock().unwrap(),
        vec![declared(4, "home/live", false), retracted],
        "the plain form is told only what came after"
    );
    assert!(from_held.undeclare());
    assert!(live_only.undeclare());
}

/// The subscriber twin of the test above.
#[cfg(feature = "declare-subscriber")]
#[test]
fn remote_subscriber_listener_from_held_tells_what_the_peer_holds_first() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.remote_subscribers.dispatch_declare(
                face_half.remote.subscribers_mut(),
                &make_decl_subscriber(8, "home/sub"),
                &HashMap::new(),
            )
        });
    let log: Arc<Mutex<Vec<DeclEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = session
        .declare_remote_subscriber_listener_from_held(move |e| log_cb.lock().unwrap().push(e))
        .expect("declare-subscriber is on in this lane");
    session.drain_deferred_fires();
    assert_eq!(
        *log.lock().unwrap(),
        vec![DeclEvent::Declared {
            id: 8,
            keyexpr: "home/sub".to_string(),
            peer: None,
            initial: true,
        }]
    );
    assert!(listener.undeclare());
}

/// R290-style local DeclToken / UndeclToken constructors for the
/// R311lc token-plane listener test (the wz-session-core-test-support
/// builders are not a dev-dep here per R311ds).
#[cfg(feature = "liveliness-token")]
fn make_decl_token(
    id: u64,
    keyexpr_literal: &str,
) -> wz_codecs::declare::DeclareOwnedVariant<sce_forge_runtime::codec::Heap> {
    use wz_codecs::lent::{DeclToken, Wireexpr, WireexprLocal, WireexprVariant};
    let suffix_len = Some(keyexpr_literal.len() as u64);
    let keyexpr = Wireexpr {
        body: WireexprVariant::WireexprLocal(WireexprLocal {
            id: 0,
            suffix_len: suffix_len.into(),
            suffix: Some(wz_codecs::Text::try_from(keyexpr_literal).unwrap()).into(),
        }),
    };
    wz_codecs::lent::DeclareVariant::CodecZenohDeclToken(DeclToken {
        id,
        keyexpr,
        ..DeclToken::default()
    })
    .try_into_owned_in::<sce_forge_runtime::codec::Heap>()
    .unwrap()
}

#[cfg(feature = "liveliness-token")]
fn make_undecl_token(
    id: u64,
) -> wz_codecs::declare::DeclareOwnedVariant<sce_forge_runtime::codec::Heap> {
    use wz_codecs::lent::UndeclToken;
    wz_codecs::lent::DeclareVariant::CodecZenohUndeclToken(UndeclToken {
        id,
        ..UndeclToken::default()
    })
    .try_into_owned_in::<sce_forge_runtime::codec::Heap>()
    .unwrap()
}

/// R311lc — liveliness-token-plane mirror over the `liveliness`
/// (peer-token) registry.
#[cfg(feature = "liveliness-token")]
#[test]
fn remote_token_listener_delivers_decl_and_undecl_events() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let log: Arc<Mutex<Vec<DeclEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let listener = session
        .declare_remote_token_listener(move |e| log_cb.lock().unwrap().push(e))
        .expect("liveliness-token is on in this lane");

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .liveliness
            .dispatch_declare(&make_decl_token(9, "liveliness/x"), &HashMap::new())
    });
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .liveliness
            .dispatch_declare(&make_undecl_token(9), &HashMap::new())
    });
    session.drain_deferred_fires();
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            DeclEvent::Declared {
                id: 9,
                keyexpr: "liveliness/x".to_string(),
                peer: None,
                initial: false,
            },
            // The session keeps no table of a peer's tokens, so the retraction names no key.
            DeclEvent::Undeclared {
                id: 9,
                keyexpr: String::new(),
                peer: None,
            },
        ]
    );
    assert!(listener.undeclare());
}

/// R311lc — the F-6 deferred-fire contract on the decl plane: the
/// callback runs OUTSIDE the observer mutex, so it may (1) consult an
/// observer-locking session API, (2) register ANOTHER decl listener,
/// and (3) self-undeclare via its own handle — each a deadlock under
/// the R311kj inline constraint the raw registry sinks carry.
#[cfg(feature = "declare-subscriber")]
#[test]
fn decl_listener_callback_may_reenter_session_apis() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();

    type ListenerSlot = Arc<Mutex<Option<DeclListener>>>;
    let slot: ListenerSlot = Arc::new(Mutex::new(None));
    let outer_log: Arc<Mutex<Vec<DeclEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let inner_log: Arc<Mutex<Vec<DeclEvent>>> = Arc::new(Mutex::new(Vec::new()));

    let slot_cb = slot.clone();
    let outer_log_cb = outer_log.clone();
    let inner_log_cb = inner_log.clone();
    let session_cb = session.clone();
    let listener = session
        .declare_remote_subscriber_listener(move |event| {
            // (1) Observer-locking consult from inside the callback.
            let declared = session_cb
                .observer()
                .lock()
                .unwrap()
                .face_ref()
                .remote
                .subscribers()
                .declared_count();
            assert_eq!(declared, 1, "in-callback registry consult sees the decl");
            outer_log_cb.lock().unwrap().push(event);
            // (2) Register ANOTHER listener from inside the callback.
            let inner_log = inner_log_cb.clone();
            let inner = session_cb
                .declare_remote_subscriber_listener(move |e2| {
                    inner_log.lock().unwrap().push(e2);
                })
                .expect("re-entrant registration must succeed");
            drop(inner); // dropped handle leaves the observers installed
                         // (3) Self-undeclare via the listener's own handle.
            if let Some(me) = slot_cb.lock().unwrap().take() {
                assert!(me.undeclare(), "self-undeclare succeeds");
            }
        })
        .expect("declare-subscriber is on in this lane");
    *slot.lock().unwrap() = Some(listener);

    use sce_forge_runtime::codec::Heap;
    use wz_codecs::declare::DeclareOwnedVariant;
    let dispatch = |body: &DeclareOwnedVariant<Heap>| {
        session
            .observer()
            .lock()
            .unwrap()
            .with_parts(|app_half, mut face_half| {
                app_half.remote_subscribers.dispatch_declare(
                    face_half.remote.subscribers_mut(),
                    body,
                    &HashMap::new(),
                )
            });
        session.drain_deferred_fires();
    };

    dispatch(&make_decl_subscriber(2, "home/temp"));
    assert_eq!(
        *outer_log.lock().unwrap(),
        vec![DeclEvent::Declared {
            id: 2,
            keyexpr: "home/temp".to_string(),
            peer: None,
            initial: false,
        }],
        "callback ran once without deadlocking"
    );

    // The outer listener self-undeclared; only the inner listener
    // (registered during the previous fire) observes the undeclare.
    dispatch(&make_undecl_subscriber(2));
    assert_eq!(
        outer_log.lock().unwrap().len(),
        1,
        "self-undeclared outer listener never fires again"
    );
    assert_eq!(
        *inner_log.lock().unwrap(),
        vec![DeclEvent::Undeclared {
            id: 2,
            keyexpr: "home/temp".to_string(),
            peer: None,
        }],
        "the listener registered from inside a callback is live"
    );
}

/// R311g1 NEG — with `declare-subscriber` off the subscriber-plane
/// surface keeps its signature and rejects typed.
#[cfg(not(feature = "declare-subscriber"))]
#[test]
fn remote_subscriber_listener_rejects_typed_when_feature_off() {
    let (session, _driver) = build_session();
    assert!(
        matches!(
            session.declare_remote_subscriber_listener(|_| {}),
            Err(DeclListenerError::FeatureDisabled)
        ),
        "declare-subscriber off must reject typed"
    );
}

/// R311y342 NEG — the queryable twin of the guard above. `decl_listener.rs`
/// holds two listeners whose OFF arms are character-for-character identical
/// (`let _ = callback; Err(DeclListenerError::FeatureDisabled)`), and only
/// the subscriber one was pinned. An unguarded typed-reject arm is exactly
/// the shape R311hw/R311hx names: a compile/footprint proof does NOT prove
/// the signature-stable surface BEHAVES when the feature is off.
#[cfg(not(feature = "declare-queryable"))]
#[test]
fn remote_queryable_listener_rejects_typed_when_feature_off() {
    let (session, _driver) = build_session();
    assert!(
        matches!(
            session.declare_remote_queryable_listener(|_| {}),
            Err(DeclListenerError::FeatureDisabled)
        ),
        "declare-queryable off must reject typed"
    );
}

// ── R311y232 direct multicast Session publish QoS band ──

/// R2937 — a multicast Session over a group that OFFERS QoS, whose pipeline
/// the test reads: what a publish pushes arrives as a group datagram, and its
/// frame says the band it rode. Without `transport-qos` compiled the offer
/// cannot be honoured, and every band is clamped to DEFAULT.
#[cfg(all(feature = "transport-multicast", feature = "codec-push"))]
fn tapped_qos_group_session() -> (
    TokioMulticastSession,
    crate::multicast_pipeline::MulticastTxTap,
) {
    tapped_qos_group_session_under(wz_session_core::policy::SessionPolicy::of_original(
        wz_session_core::policy::Original::Zenoh,
    ))
}

/// [`tapped_qos_group_session`] whose parameters carry `policy`, the snapshot the group's
/// creator resolved, which the session is made with.
#[cfg(all(feature = "transport-multicast", feature = "codec-push"))]
fn tapped_qos_group_session_under(
    policy: wz_session_core::policy::SessionPolicy,
) -> (
    TokioMulticastSession,
    crate::multicast_pipeline::MulticastTxTap,
) {
    let params = wz_session_core::multicast_params::MulticastParams {
        whatami: wz_session_core::WhatAmI::Peer,
        zid: [0xAA, 0xBB, 0xCC, 0xDD].into(),
        lease_ms: 5_000,
        join_interval_ms: 100,
        seq_num_res: 0x02,
        req_id_res: 0x02,
        batch_size: 2_048,
        is_qos: true,
        compression: false,
        tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
            &wz_session_core::policy::SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        ),
        link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
        max_sessions: None,
        policy,
        limits: wz_session_core::limits::SessionLimits::BUILD,
    };
    let (producer, tap) = crate::multicast_pipeline::MulticastTxTap::attach(&params);
    let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
    let clock = Arc::new(TokioTime::new());
    (
        Session::new_multicast(observer, clock, params.policy, producer),
        tap,
    )
}

/// Open-debt item 913 — a member's interest in this session's keyexprs is answered after the
/// JOIN it asks for: each keyexpr the session declared to the group that meets the interest's
/// key, stamped with the interest's id, and then a final, the interest asking for no other kind.
/// zenoh-pico's answer (`vendor/zenoh-pico/src/session/interest.c` @
/// `ret = _z_interest_send_decl_resource(zn, id, NULL, restr_key_opt);`). An interest whose key
/// names a declaration the member never made is answered with nothing.
///
/// # Control
///
/// Reading such a key as every key answers interest 8 with both keyexprs and a final, which
/// reds the assert.
#[cfg(all(
    feature = "transport-multicast",
    feature = "codec-push",
    feature = "declare-interest",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
#[test]
fn a_member_interest_in_keyexprs_is_answered_with_the_ones_declared_to_the_group() {
    use core::num::NonZeroU16;
    use wz_codecs::declare::DeclareOwnedVariant;
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};

    let (session, mut tap) = tapped_qos_group_session();
    for (id, keyexpr) in [(1, "demo/mc/q"), (2, "other/key")] {
        session
            .announce_keyexpr(NonZeroU16::new(id).expect("non-zero"), keyexpr)
            .expect("the declaration is pushed");
    }
    while tap.try_next().is_some() {}

    let interest = wz_session_core::interest_build::build_interest_exact(
        7,
        InterestKinds::KEYEXPRS,
        /*current=*/ true,
        /*future=*/ false,
        Some((0, Some("demo/**"))),
    )
    .expect("the interest builds");
    // A key named by a declaration the member never made reaches the session unresolved, and
    // zenoh-pico answers such an interest with nothing at all.
    let unresolved = wz_session_core::interest_build::build_interest_exact(
        8,
        InterestKinds::KEYEXPRS,
        /*current=*/ true,
        /*future=*/ false,
        Some((5, None)),
    )
    .expect("the interest builds");
    let outcome = vec![
        NetworkMessage::Interest(interest),
        NetworkMessage::Interest(unresolved),
    ];
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_multicast_iteration_event(event)
    });
    session.transport.tx.run_after_join();

    let mut answered = Vec::new();
    while let Some(datagram) = tap.try_next() {
        let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(&datagram) else {
            continue;
        };
        for message in parse_frame_payload(&payload).expect("the frame parses") {
            if let NetworkMessage::Declare(declare) = message {
                let what = match &declare.body {
                    DeclareOwnedVariant::CodecZenohDeclKexpr(kexpr) => {
                        format!("kexpr {}", kexpr.id)
                    }
                    DeclareOwnedVariant::CodecZenohDeclFinal(_) => "final".to_owned(),
                    _ => "other".to_owned(),
                };
                answered.push((declare.interest_id.into_option(), what));
            }
        }
    }
    assert_eq!(
        answered,
        vec![
            (Some(7), "kexpr 1".to_owned()),
            (Some(7), "final".to_owned())
        ],
        "the keyexpr meeting `demo/**`, then the final, both answering interest 7, and \
         nothing answering interest 8, whose key names no declaration"
    );
}

/// A group the host governs asks its egress policy of the answer to a member's Interest, as a
/// unicast session asks of its own (`session_egress_acl_governs_the_answer_to_an_interest`): a
/// subscription whose declaration the policy denies is not announced to the group because a
/// member asked for the subscribers the session holds. The answer leaves through the group's
/// reply backing and not through the session's send, which is where every other message the
/// group sends is judged, so the backing asks the same verdict.
///
/// ANTI-VACUITY: the ungoverned subscription is answered under the same policy, and the final
/// ends the Interest, so "nothing was answered" cannot pass.
#[cfg(all(
    feature = "transport-multicast",
    feature = "codec-push",
    feature = "declare-subscriber",
    feature = "access-acl-multicast"
))]
#[test]
fn a_governed_group_asks_its_egress_policy_of_an_interest_answer() {
    use crate::interceptor::{InterceptorConfig, InterceptorSink};
    use wz_access_control::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, Permission, SubjectSelector,
    };
    use wz_codecs::declare::DeclareOwnedVariant;
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};

    const INTEREST: u64 = 7;
    let mut policy = wz_session_core::policy::SessionPolicy::of_original(
        wz_session_core::policy::Original::Zenoh,
    );
    policy
        .select_govern_multicast(wz_session_core::policy::GovernMulticast::On)
        .expect("a build carrying access-acl-multicast admits it on");
    let (session, mut tap) = tapped_qos_group_session_under(policy);
    assert!(
        session.set_group_link_subject(wz_session_core::link::LinkSubject {
            kind: Some(wz_session_core::link::LinkKind::Udp),
            interfaces: wz_session_core::link::InterfaceNames::one(
                wz_session_core::link::InterfaceBounds::BUILD,
                "eth0",
            ),
            cert_common_name: None,
            cert_credential_zid: None,
        })
    );
    session.set_interceptors(
        InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                subject: SubjectSelector::Any,
                key_exprs: vec!["denied/**".to_owned()],
                messages: vec![AclMessage::DeclareSubscriber],
                flow: AclFlow::Egress,
                permission: Permission::Deny,
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
                usernames: Vec::new(),
                cert_common_names: Vec::new(),
            }],
        })),
    );
    let _denied = session.declare_subscriber("denied/x", SubscribeOptions::default(), |_| {});
    let _free = session.declare_subscriber("allowed/x", SubscribeOptions::default(), |_| {});
    while tap.try_next().is_some() {}

    let outcome = vec![NetworkMessage::Interest(
        wz_session_core_test_support::interest_subscriber(
            INTEREST, "**", /*current=*/ true, /*future=*/ false,
            /*aggregate=*/ false,
        ),
    )];
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_multicast_iteration_event(event)
    });
    session.transport.tx.run_after_join();

    let (mut answered, mut finals) = (0, 0);
    while let Some(datagram) = tap.try_next() {
        let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(&datagram) else {
            continue;
        };
        for message in parse_frame_payload(&payload).expect("the frame parses") {
            let NetworkMessage::Declare(declare) = message else {
                continue;
            };
            match (&declare.body, declare.interest_id.as_option().copied()) {
                (DeclareOwnedVariant::CodecZenohDeclSubscriber(_), Some(INTEREST)) => answered += 1,
                (DeclareOwnedVariant::CodecZenohDeclFinal(_), Some(INTEREST)) => finals += 1,
                _ => {}
            }
        }
    }
    assert_eq!(
        answered, 1,
        "the answer announced to the group the subscription the policy denies"
    );
    assert_eq!(finals, 1, "the interest is still ended");
}

/// R2937 — the band of the next frame a publish pushed onto the group.
#[cfg(all(feature = "transport-multicast", feature = "codec-push"))]
fn next_pushed_band(
    tap: &mut crate::multicast_pipeline::MulticastTxTap,
) -> wz_session_core::qos::Priority {
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    let datagram = tap.try_next().expect("the publish pushed a datagram");
    let Ok(InboundFrame::Frame { priority, .. }) = parse_inbound(&datagram) else {
        panic!("the pushed datagram is a Frame");
    };
    priority
}

/// R311y232 (transport-qos ACTIVATION) — the direct multicast-Session send seam
/// threads the app QoS band to the group: `publish_qos` stamps the caller's
/// chosen priority (closing the WHOLE-SESSION finding — the multicast arm
/// formerly hard-coded `Priority::DEFAULT`, so a direct prioritized publish
/// over a QoS group egressed at DEFAULT), while the base `publish` stays
/// DEFAULT (byte-identical to the pre-QoS single conduit). The group-level
/// `is_qos` CLAMP that turns a non-DEFAULT band into the per-priority conduit +
/// frame `ext_qos` is proven at the dispatch level by
/// `wz_session_core::multicast_tx::qos_emit_tests`
/// (`qos_group_emits_frame_ext_qos_and_mints_on_the_priority_conduit` /
/// `non_qos_group_clamps_to_default_no_ext_qos`) — those need
/// `transport-qos + codec-push`, so the run-ci C1bc lane RUNS them (the C1bb
/// transport-qos test lane omits `codec-push` and cfg's them out). THIS witness
/// pins the `Session` -> group hand-off the finding named, which those cannot see.
///
/// R2937 — read off the frame the publish pushed rather than off a queued
/// item: the session now pushes onto the group's pipeline itself, so the band
/// is observed where it lands. Both C1bc builds run this one case: with
/// `transport-qos` the frame carries the app's band; without it the group's
/// QoS offer cannot be honoured and the frame is clamped to DEFAULT, which is
/// what a non-QoS build must put on the wire.
#[cfg(all(feature = "transport-multicast", feature = "codec-push"))]
#[test]
fn multicast_publish_qos_stamps_band_base_publish_stays_default() {
    use wz_session_core::qos::Priority;

    let (session, mut tap) = tapped_qos_group_session();
    let stamped = if cfg!(feature = "transport-qos") {
        Priority::InteractiveHigh
    } else {
        Priority::DEFAULT
    };

    // `Remote` locality routes the codec-push wire leg only (no loopback subscriber
    // needed); the leg pushes one Push per publish.
    let remote = PublishOptions::put().with_locality(Locality::Remote);

    session
        .publish_qos(
            "home/temp",
            b"hot",
            remote.clone(),
            Priority::InteractiveHigh,
        )
        .expect("multicast publish_qos pushes");
    assert_eq!(
        next_pushed_band(&mut tap),
        stamped,
        "publish_qos must stamp the app band where QoS is built, not the pre-y232 \
         hard-coded DEFAULT, and clamp it where it is not"
    );

    session
        .publish("home/temp", b"cold", remote)
        .expect("multicast publish pushes");
    assert_eq!(
        next_pushed_band(&mut tap),
        Priority::DEFAULT,
        "the base publish stays DEFAULT-band (byte-identical to the pre-QoS send)"
    );
}

/// A group membership holding `members` members, as the drive loop writes it once their JOINs
/// are admitted. The join guard is returned because dropping it empties the membership.
#[cfg(all(
    feature = "transport-multicast",
    feature = "transport-unicast",
    feature = "codec-push",
    feature = "query-get"
))]
fn group_membership(
    members: u8,
) -> (
    crate::multicast_glue::McastGroupMembership,
    crate::multicast_glue::McastGroupMembershipJoin,
) {
    use wz_session_core::face_table::PeerFacts;
    use wz_session_core::session_zid::SessionZid;
    let membership = crate::multicast_glue::McastGroupMembership::new();
    let join = membership.open(
        "udp/10.0.0.1:7447".to_owned(),
        "udp/224.0.0.224:7447".to_owned(),
    );
    let list: Vec<PeerFacts> = (1..=members)
        .map(|i| PeerFacts {
            zid: SessionZid::from_array([i]),
            addr: std::net::SocketAddr::from(([10, 0, 0, i], 7447)),
            whatami: wz_session_core::WhatAmI::Peer,
        })
        .collect();
    membership.set_members(&list);
    (membership, join)
}

/// A query on a group goes to the group as one `Request` frame and waits for one
/// `ResponseFinal` per member it held when it was sent, as zenoh-pico's does
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `size_t remote_targets = allow_remote ? _z_transport_get_peers_count(&zn->_tp) : 0;`).
/// Open-debt item 913: a multicast session used to have no query at all.
#[cfg(all(
    feature = "transport-multicast",
    feature = "transport-unicast",
    feature = "codec-push",
    feature = "query-get",
    feature = "codec-response-final"
))]
#[test]
fn a_group_query_waits_for_one_final_from_each_member() {
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};

    let (session, mut tap) = tapped_qos_group_session();
    let (membership, _join) = group_membership(2);
    assert!(session.attach_group_membership(&membership));
    let finals = Arc::new(AtomicUsize::new(0));
    let counted = finals.clone();
    let handle = session
        .query(
            "demo/group/q",
            QueryOptions::default().with_allowed_destination(Locality::Remote),
            |_reply| {},
            move |_rid| {
                counted.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("the group query is sent");

    let datagram = tap.try_next().expect("the query pushed a datagram");
    let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(&datagram) else {
        panic!("the pushed datagram is a Frame");
    };
    let messages = parse_frame_payload(&payload).expect("the frame decodes");
    assert!(
        matches!(&messages[..], [NetworkMessage::Request(request)] if request.rid == handle.rid()),
        "the group received one Request carrying the query's rid: {messages:?}"
    );

    let final_from_a_member = || {
        let outcome = vec![NetworkMessage::ResponseFinal(
            wz_session_core::response_final_build::build_response_final(
                handle.rid(),
                wz_session_core::sample::QosLevel::DEFAULT,
            ),
        )];
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            session.dispatch_multicast_iteration_event(event)
        });
    };
    final_from_a_member();
    assert_eq!(
        finals.load(Ordering::SeqCst),
        0,
        "one member's final of two does not end the query"
    );
    final_from_a_member();
    assert_eq!(
        finals.load(Ordering::SeqCst),
        1,
        "the second member's final ends it"
    );
}

/// A query on a group that holds no member sends nothing and is over before `query` returns,
/// as zenoh-pico runs the query's dropper at once when it has no target
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_drop_handler_execute(dropper, arg);`).
#[cfg(all(
    feature = "transport-multicast",
    feature = "transport-unicast",
    feature = "codec-push",
    feature = "query-get"
))]
#[test]
fn a_group_query_that_reaches_no_member_ends_at_once_and_sends_nothing() {
    let (session, mut tap) = tapped_qos_group_session();
    let (membership, _join) = group_membership(0);
    assert!(session.attach_group_membership(&membership));
    let finals = Arc::new(AtomicUsize::new(0));
    let counted = finals.clone();
    session
        .query(
            "demo/group/q",
            QueryOptions::default().with_allowed_destination(Locality::Remote),
            |_reply| {},
            move |_rid| {
                counted.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("a query to an empty group is not an error");
    assert_eq!(
        finals.load(Ordering::SeqCst),
        1,
        "the final ran before query returned"
    );
    assert!(tap.try_next().is_none(), "nothing went to the group");
}

/// What a group session put on the group, in order: `R` for a Response, `F(rid)` for a
/// ResponseFinal, `?` for anything else, one entry per network message.
#[cfg(all(
    feature = "transport-multicast",
    feature = "transport-unicast",
    feature = "codec-push",
    feature = "query-queryable",
    feature = "codec-response-final"
))]
fn group_egress(tap: &mut crate::multicast_pipeline::MulticastTxTap) -> Vec<String> {
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
    let mut seen = Vec::new();
    while let Some(datagram) = tap.try_next() {
        let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(&datagram) else {
            continue;
        };
        for message in parse_frame_payload(&payload).expect("the frame decodes") {
            seen.push(match message {
                NetworkMessage::Response(_) => "R".to_owned(),
                NetworkMessage::ResponseFinal(f) => format!("F({})", f.request_id),
                _ => "?".to_owned(),
            });
        }
    }
    seen
}

/// A member that leaves the group takes the tokens it declared with it, and the group's link, once
/// lost, every member's: each is retracted from the group session's liveliness listeners once, and
/// the other member's stay until theirs. Turned red by a departure the dispatch does not walk the
/// observer's rows on (`dispatch_multicast_iteration_event`'s `left`).
#[cfg(all(
    feature = "transport-multicast",
    feature = "codec-push",
    feature = "codec-declare",
    feature = "declare-token",
    feature = "liveliness-subscriber"
))]
#[test]
fn a_member_that_leaves_a_group_session_takes_its_tokens() {
    use crate::declare::LivelinessSampleKind::{self, Delete, Put};
    use wz_session_core::driver_loop::IterationEvent;
    use wz_session_core::multicast_peer_lost::{MulticastPeerLost, MulticastPeerLostReason};
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core::session_zid::SessionZid;
    /// The token a member tagged `.0` declares under the one id 4, on `.1`.
    const TOKENS: [(u64, &str); 2] = [(1, "home/one"), (2, "home/two")];
    let (session, _tap) = tapped_qos_group_session();
    let heard: Arc<Mutex<Vec<(LivelinessSampleKind, String)>>> = Arc::default();
    let listeners: Vec<_> = (10..)
        .zip(TOKENS)
        .map(|(interest, (_, key))| {
            let heard = heard.clone();
            session
                .declare_group_liveliness_subscriber(
                    interest,
                    key,
                    LivelinessSubscriberOptions::default(),
                    move |sample| {
                        heard
                            .lock()
                            .unwrap()
                            .push((sample.kind, sample.keyexpr.to_owned()))
                    },
                )
                .expect("a listener")
        })
        .collect();
    for (sender, key) in TOKENS {
        let token = crate::owned_declare::build_declare_token(
            wz_session_core::policy::DeclareQosExt::Stamped,
            (sender << 32) | 4,
            0,
            Some(key),
        )
        .expect("a token");
        let frame = NetworkMessage::Declare(Box::new(token))
            .encode_to_vec()
            .expect("it encodes");
        wz_session_core::driver_loop::lend_batch(
            wz_session_core::ext_admit::ChainRules::BUILD,
            &frame,
            true,
            0,
            wz_session_core::qos::Priority::DEFAULT,
            &mut |event: IterationEvent<'_, '_>| session.dispatch_multicast_iteration_event(event),
        )
        .expect("the frame walks");
    }
    let lost = |sender| {
        IterationEvent::MulticastPeerLost(MulticastPeerLost {
            peer: SessionZid::from_array([0xaa]),
            reason: MulticastPeerLostReason::Closed,
            sender,
        })
    };
    let told = |heard: &Mutex<Vec<(LivelinessSampleKind, String)>>| {
        core::mem::take(&mut *heard.lock().unwrap())
    };
    assert_eq!(
        told(&heard),
        [(Put, "home/one".to_owned()), (Put, "home/two".to_owned())],
        "CONTROL: each member's token is heard"
    );
    session.dispatch_multicast_iteration_event(lost(0));
    assert!(told(&heard).is_empty(), "a member kept apart from none");
    session.dispatch_multicast_iteration_event(lost(1));
    assert_eq!(told(&heard), [(Delete, "home/one".to_owned())]);
    session.dispatch_multicast_iteration_event(lost(1));
    assert!(told(&heard).is_empty(), "retracted once");
    session.dispatch_multicast_iteration_event(IterationEvent::MulticastLinkLost);
    assert_eq!(told(&heard), [(Delete, "home/two".to_owned())]);
    drop(listeners);
}

/// A query a member sent over the group, as the drive loop hands it to the session.
#[cfg(all(
    feature = "transport-multicast",
    feature = "transport-unicast",
    feature = "codec-push",
    feature = "query-queryable",
    feature = "codec-response-final"
))]
fn query_from_a_member(
    session: &TokioMulticastSession,
    rid: wz_session_core::wire_id::RequestId,
    keyexpr: &str,
) {
    use wz_session_core::network_message::NetworkMessage;
    let request = wz_session_core::request_build::build_request_query(
        rid,
        wz_session_core::wire_key::WireKey::literal(keyexpr).expect("a literal key"),
    )
    .expect("the query builds");
    let outcome = vec![NetworkMessage::Request(Box::new(request))];
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_multicast_iteration_event(event)
    });
}

/// A queryable on a group answers a query that came over the group on the group: its reply,
/// then the query's `ResponseFinal`, in that order, as zenoh-pico's multicast queryable
/// replies through `_z_send_n_msg`. Open-debt item 913: a multicast session had no queryable
/// of its own, and its replies were the host's to flush.
#[cfg(all(
    feature = "transport-multicast",
    feature = "transport-unicast",
    feature = "codec-push",
    feature = "query-queryable",
    feature = "codec-response-final"
))]
#[test]
fn a_group_queryable_answers_on_the_group_and_its_final_follows_the_reply() {
    let (session, mut tap) = tapped_qos_group_session();
    let _queryable = session.declare_queryable(
        "demo/group/qbl",
        QueryableOptions::default(),
        |_query, out| {
            let _ = out.send(AnswerParts::put(b"answer"));
        },
    );
    query_from_a_member(&session, 7, "demo/group/qbl");
    assert_eq!(group_egress(&mut tap), ["R", "F(7)"]);
}

/// A handler that keeps a query that came over the group keeps its `ResponseFinal` too: the
/// final leaves when the held query is dropped, after a reply made through it, as a held
/// unicast query's does.
#[cfg(all(
    feature = "transport-multicast",
    feature = "transport-unicast",
    feature = "codec-push",
    feature = "query-queryable",
    feature = "codec-response-final"
))]
#[test]
fn a_held_group_query_keeps_its_final_until_it_is_dropped() {
    let (session, mut tap) = tapped_qos_group_session();
    let held = Arc::new(Mutex::new(None));
    let keep = held.clone();
    let holder = session.clone();
    let _queryable = session.declare_queryable(
        "demo/group/held",
        QueryableOptions::default(),
        move |query, _out| {
            *keep.lock().unwrap() = Some(holder.hold_query(query));
        },
    );
    query_from_a_member(&session, 9, "demo/group/held");
    assert!(
        group_egress(&mut tap).is_empty(),
        "nothing leaves while the query is held"
    );
    held.lock()
        .unwrap()
        .as_ref()
        .expect("the handler kept the query")
        .reply(|out| {
            let _ = out.send(AnswerParts::put(b"late"));
        });
    held.lock().unwrap().take();
    assert_eq!(group_egress(&mut tap), ["R", "F(9)"]);
}

/// R311y-item3 — the COMPOSED unification proof: the base `publish` (NOT
/// `publish_qos`) with `PublishOptions::with_priority` set drives the multicast
/// per-priority conduit band from the SINGLE `opts.qos` source. Pre-item3 the
/// base publish hard-coded `Priority::DEFAULT` regardless of `opts.qos`, so a
/// prioritized-but-observable publish egressed at DEFAULT while the app saw the
/// band — the exact split this closes. The multicast tx item exposes the band as
/// a struct field (unlike the unicast wire-byte-buried form), so this is the leg
/// where the `publish -> priority_band() -> tx band` chain is directly
/// observable. Needs `pubsub-qos` (with_priority) + `transport-multicast`
/// (the tx-item harness); the both-transports+`pubsub-priority` run-ci lane runs
/// it, reaching the gate through that alias. R311y314: this said the test
/// "needs pubsub-priority" while its own cfg below reads `pubsub-qos` -- the
/// alias is sufficient, never necessary.
///
/// R2937 — observed on the frame the publish pushed; without `transport-qos`
/// the group's offer is not honoured and the band is clamped to DEFAULT.
#[cfg(all(
    feature = "transport-multicast",
    feature = "codec-push",
    feature = "pubsub-qos"
))]
#[test]
fn publish_with_priority_routes_multicast_conduit_band() {
    use wz_session_core::qos::Priority;

    let (session, mut tap) = tapped_qos_group_session();
    let stamped = if cfg!(feature = "transport-qos") {
        Priority::InteractiveHigh
    } else {
        Priority::DEFAULT
    };

    // Base `publish` with with_priority set -> the band flows from
    // `opts.qos.priority()` to the frame the publish pushes (the item3 change).
    let hi = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_priority(Priority::InteractiveHigh);
    session
        .publish("home/temp", b"hot", hi)
        .expect("multicast publish pushes");
    assert_eq!(
        next_pushed_band(&mut tap),
        stamped,
        "base publish routes the conduit band from opts.with_priority (item3 unification)",
    );

    // No with_priority -> DEFAULT band, byte-identical to the pre-QoS send.
    let plain = PublishOptions::put().with_locality(Locality::Remote);
    session
        .publish("home/temp", b"cold", plain)
        .expect("multicast publish pushes");
    assert_eq!(
        next_pushed_band(&mut tap),
        Priority::DEFAULT,
        "no with_priority -> DEFAULT band (unchanged base-publish contract)",
    );
}

// ── R311ld Session::dispatch_iteration_event (dispatch SSOT) ──

/// R311ld — the dispatch SSOT pairs the observer fan with the
/// deferred-fire drain in ONE call: a peer's `Declare(DeclSubscriber)`
/// lent as the drive loop lends it reaches both the registry (membership)
/// and a deferred decl listener (callback ran, NO manual
/// `drain_deferred_fires` anywhere in this test).
#[cfg(feature = "declare-subscriber")]
#[test]
fn dispatch_iteration_event_fans_and_drains_in_one_call() {
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let log: Arc<Mutex<Vec<DeclEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let _listener = session
        .declare_remote_subscriber_listener(move |e| log_cb.lock().unwrap().push(e))
        .expect("declare-subscriber is on in this lane");

    let declare = wz_codecs::declare::DeclareOwned {
        header: wz_codecs::wire_const::N_MID_DECLARE,
        interest_id: Default::default(),
        extensions: Default::default(),
        body: make_decl_subscriber(4, "home/temp"),
    };
    let outcome = vec![wz_session_core::network_message::NetworkMessage::Declare(
        Box::new(declare),
    )];
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    assert_eq!(
        *log.lock().unwrap(),
        vec![DeclEvent::Declared {
            id: 4,
            keyexpr: "home/temp".to_string(),
            peer: None,
            initial: false,
        }],
        "one SSOT call fanned the declare AND drained the deferred fire"
    );
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .remote
            .subscribers()
            .declared_count(),
        1,
        "registry membership updated by the same call"
    );
}

/// R311ld — the `_with` form runs its hook INSIDE the same lock scope
/// (the observer handed to it is the locked one) and still drains
/// afterwards, covering fires staged by the dispatch.
#[cfg(feature = "declare-subscriber")]
#[test]
fn dispatch_iteration_event_with_runs_hook_under_lock_then_drains() {
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let log: Arc<Mutex<Vec<DeclEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let _listener = session
        .declare_remote_subscriber_listener(move |e| log_cb.lock().unwrap().push(e))
        .expect("declare-subscriber is on in this lane");

    let declare = wz_codecs::declare::DeclareOwned {
        header: wz_codecs::wire_const::N_MID_DECLARE,
        interest_id: Default::default(),
        extensions: Default::default(),
        body: make_decl_subscriber(8, "home/temp"),
    };
    let outcome = vec![wz_session_core::network_message::NetworkMessage::Declare(
        Box::new(declare),
    )];
    let mut hook_saw_membership = 0;
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event_with(event, |obs| {
            // The hook observes post-dispatch registry state under the
            // SAME lock; the deferred listener has NOT fired yet (the
            // drain runs only after this scope ends).
            hook_saw_membership = obs.face_ref().remote.subscribers().declared_count();
            assert!(
                log.lock().unwrap().is_empty(),
                "deferred fire still staged while the hook holds the lock"
            );
        })
    });
    assert_eq!(hook_saw_membership, 1, "hook ran after the registry fan");
    assert_eq!(
        log.lock().unwrap().len(),
        1,
        "deferred fire drained after the hook's lock scope ended"
    );
}

// ── R311lg deferred data-plane callbacks (liveliness samples + reply/final) ──

/// R311lg — the liveliness-sample plane rides the F-6 deferred-fire
/// queue (the R311lf lock-free callback invariant): the callback runs
/// OUTSIDE the observer mutex, so it may re-enter an observer-locking
/// session API — here `declare_subscriber` (registers under the
/// observer lock) and the returned handle's Drop (also locks). The
/// pre-R311lg inline sink self-deadlocked on exactly this shape
/// (R311kj constraint).
#[cfg(all(feature = "liveliness-subscriber", feature = "liveliness-token"))]
#[test]
fn liveliness_sample_callback_runs_deferred_and_may_reenter_session() {
    use crate::declare::LivelinessSampleKind;
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    type SampleLog = Arc<Mutex<Vec<(LivelinessSampleKind, String, u64)>>>;
    let log: SampleLog = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let session_cb = session.clone();
    let _sub = session
        .declare_liveliness_subscriber(
            "liveliness/**",
            LivelinessSubscriberOptions::default(),
            move |sample| {
                log_cb.lock().unwrap().push((
                    sample.kind,
                    sample.keyexpr.to_string(),
                    sample.token_id,
                ));
                // Re-enter an observer-locking session API from inside
                // the callback; the handle Drop at scope end locks the
                // observer a second time.
                // R311ou — SessionLocal re-entrancy probe (re-locks the observer
                // from inside the callback); not a routed subscriber, so no
                // spurious wire emit.
                let _re = session_cb
                    .declare_subscriber(
                        "reentry/ok",
                        SubscribeOptions::new().with_allowed_origin(Locality::SessionLocal),
                        |_s| {},
                    )
                    .expect("re-entrant session-local declare from inside the callback succeeds");
            },
        )
        .expect("liveliness-subscriber is on in this lane");

    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.liveliness_subscribers.dispatch_declare(
                face_half.remote.tokens_mut(),
                &make_decl_token(9, "liveliness/x"),
                &HashMap::new(),
            )
        });
    assert!(
        log.lock().unwrap().is_empty(),
        "the registry sink only STAGES — no fire under the dispatch"
    );
    session.drain_deferred_fires();
    assert_eq!(
        *log.lock().unwrap(),
        vec![(LivelinessSampleKind::Put, "liveliness/x".to_string(), 9)],
        "owned-copy deferred sample preserves kind/keyexpr/token_id"
    );
}

/// R2369 — `background()` keeps the subscriber DELIVERING after its handle is
/// gone, which is the whole of what zenoh's `background` promises.
///
/// The discriminator is delivery, not slot bookkeeping. A test that only
/// checked `slot_count() == 1` would pass against a `background` that forgot
/// the handle without disarming it, because the slot outlives the forget
/// either way; it is the SAMPLE arriving after the handle has dropped that
/// separates "still declared" from "leaked".
#[cfg(all(feature = "liveliness-subscriber", feature = "liveliness-token"))]
#[test]
fn a_background_liveliness_subscriber_keeps_delivering_after_its_handle_is_gone() {
    use crate::declare::LivelinessSampleKind;
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, driver) = build_session();
    let log: Arc<Mutex<Vec<(LivelinessSampleKind, String, u64)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();

    let sub = session
        .declare_liveliness_subscriber(
            "liveliness/**",
            LivelinessSubscriberOptions::default(),
            move |sample| {
                log_cb.lock().unwrap().push((
                    sample.kind,
                    sample.keyexpr.to_string(),
                    sample.token_id,
                ));
            },
        )
        .expect("liveliness-subscriber is on in this lane");
    let frames_at_declare = driver.frame_count();

    // The handle goes away HERE, and takes no retraction with it.
    sub.background();

    assert_eq!(
        driver.frame_count(),
        frames_at_declare,
        "background() must emit NO Interest(Final) -- a retracted subscriber \
         is exactly what it is not",
    );
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.liveliness_subscribers.slot_count()),
        1,
        "the local slot must survive the handle",
    );

    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.liveliness_subscribers.dispatch_declare(
                face_half.remote.tokens_mut(),
                &make_decl_token(11, "liveliness/bg"),
                &HashMap::new(),
            )
        });
    session.drain_deferred_fires();
    assert_eq!(
        *log.lock().unwrap(),
        vec![(LivelinessSampleKind::Put, "liveliness/bg".to_string(), 11)],
        "a backgrounded subscriber still delivers; without the disarm the cell \
         is killed and this log stays empty",
    );
}

/// R2369 — the CHANNEL form delivers an OWNED sample to a receiver.
///
/// Driven through the same registry dispatch + deferred drain the callback
/// sibling above uses, so this asserts real delivery rather than that a
/// channel was constructed. The owned keyexpr is the point: the borrowed
/// sample's `&str` is gone by the time a receiver reads it.
#[cfg(all(feature = "liveliness-subscriber", feature = "liveliness-token"))]
#[test]
fn a_channel_liveliness_subscriber_delivers_an_owned_sample_to_its_receiver() {
    use crate::declare::LivelinessSampleKind;
    use hashbrown::HashMap;

    let (session, _driver) = build_session();
    let (sub, mut rx) = session
        .declare_liveliness_subscriber_with_channel(
            "liveliness/**",
            LivelinessSubscriberOptions::default(),
        )
        .expect("liveliness-subscriber is on in this lane");

    assert!(
        rx.try_recv().is_err(),
        "nothing has been declared by a peer yet, so the channel is empty",
    );

    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.liveliness_subscribers.dispatch_declare(
                face_half.remote.tokens_mut(),
                &make_decl_token(21, "liveliness/chan"),
                &HashMap::new(),
            )
        });
    session.drain_deferred_fires();

    let got = rx
        .try_recv()
        .expect("the staged sample reaches the receiver");
    assert_eq!(got.kind, LivelinessSampleKind::Put);
    assert_eq!(got.keyexpr, "liveliness/chan");
    assert_eq!(got.token_id, 21);

    // The HANDLE owns the retraction, not the receiver.
    sub.undeclare();
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.liveliness_subscribers.slot_count()),
        0,
        "undeclaring the handle retracts the channel-form subscriber too",
    );
}

/// R311y790 — the SESSION-level witness for the declare-time history replay.
/// The registry-level tests pin that `register` fires the known tokens into
/// the slot's sink; this pins that the samples reach the APPLICATION
/// callback, which they only do by riding the same F-6 deferred-fire queue
/// every live sample rides (the replay is staged under the observer lock, so
/// a replay that staged and never drained would satisfy every registry
/// assertion and still deliver nothing).
///
/// Shape: subscriber A is declared future-only and sees a token arrive live.
/// Subscriber B is declared AFTERWARDS with history — and is given that same
/// token, which is exactly what waiting for the peer's CURRENT reply would
/// NOT give it behind a zenoh router: upstream suppresses re-declaring a
/// token it has already declared to that face
/// (`zenoh/src/net/routing/hat/broker/token.rs` @ `local_tokens.contains_key`,
/// in `maybe_propagate_token`).
///
/// ⚠ R2440 REPOINTED THIS AND CORRECTED ITS SUBJECT. It cited the ROUTER
/// hat's own token module by line number, which is where the per-face dedup
/// sat at 1.5.0; at the pin that file mentions `local_tokens` NOWHERE and the
/// cited line is a tracing arm. What the router hat dedups now is per-ROUTER-ZID on the
/// link-state plane (`router_tokens.contains(&ctx.tables.zid)` in its
/// `fn propagate_token`), which is a different suppression. The PER-FACE one
/// this test's reasoning rests on lives in the hats that serve faces —
/// `broker` for a router's south-bound client region, and `peer` / `client`
/// with the same `local_tokens.contains_key` guard — selected per region in
/// `zenoh/src/net/routing/gateway.rs` @ `(Bound::South, WhatAmI::Client)`.
/// So the sentence above still holds behind a router; the file that states it
/// is no longer the router hat's.
#[cfg(all(
    feature = "liveliness-subscriber",
    feature = "liveliness-token",
    feature = "liveliness-history"
))]
#[test]
fn a_later_history_subscriber_is_replayed_a_token_the_session_already_knows() {
    use crate::declare::LivelinessSampleKind;
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    type SampleLog = Arc<Mutex<Vec<(LivelinessSampleKind, String, u64)>>>;

    let first: SampleLog = Arc::new(Mutex::new(Vec::new()));
    let first_cb = first.clone();
    let _a = session
        .declare_liveliness_subscriber(
            "liveliness/**",
            LivelinessSubscriberOptions::default(),
            move |sample| {
                first_cb.lock().unwrap().push((
                    sample.kind,
                    sample.keyexpr.to_string(),
                    sample.token_id,
                ));
            },
        )
        .expect("liveliness-subscriber is on in this lane");

    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.liveliness_subscribers.dispatch_declare(
                face_half.remote.tokens_mut(),
                &make_decl_token(9, "liveliness/x"),
                &HashMap::new(),
            )
        });
    session.drain_deferred_fires();
    assert_eq!(
        first.lock().unwrap().len(),
        1,
        "A saw the token arrive live -- the session now KNOWS it"
    );

    let second: SampleLog = Arc::new(Mutex::new(Vec::new()));
    let second_cb = second.clone();
    let _b = session
        .declare_liveliness_subscriber(
            "liveliness/**",
            LivelinessSubscriberOptions::default().with_history(true),
            move |sample| {
                second_cb.lock().unwrap().push((
                    sample.kind,
                    sample.keyexpr.to_string(),
                    sample.token_id,
                ));
            },
        )
        .expect("liveliness-subscriber is on in this lane");
    session.drain_deferred_fires();

    assert_eq!(
        *second.lock().unwrap(),
        vec![(LivelinessSampleKind::Put, "liveliness/x".to_string(), 9)],
        "the history subscriber is replayed the token this session already \
         knew, and it arrives through the deferred-fire queue rather than \
         under the declare's own observer lock",
    );
    assert_eq!(
        first.lock().unwrap().len(),
        1,
        "the replay is owed to the DECLARING subscriber only -- A was told \
         about this token when it arrived live",
    );
}

/// R311lg — a sample staged before `undeclare` but drained after it is
/// suppressed (the kill-first ordering on the handle): the callback
/// never observes a post-undeclare sample.
#[cfg(all(feature = "liveliness-subscriber", feature = "liveliness-token"))]
#[test]
fn liveliness_sample_staged_before_undeclare_is_suppressed() {
    use hashbrown::HashMap;
    use std::sync::Arc;

    let (session, _driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let sub = session
        .declare_liveliness_subscriber(
            "liveliness/**",
            LivelinessSubscriberOptions::default(),
            move |_sample| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("liveliness-subscriber is on in this lane");

    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.liveliness_subscribers.dispatch_declare(
                face_half.remote.tokens_mut(),
                &make_decl_token(3, "liveliness/x"),
                &HashMap::new(),
            )
        });
    sub.undeclare();
    session.drain_deferred_fires();
    assert_eq!(
        fired.load(Ordering::SeqCst),
        0,
        "staged-but-undrained sample is suppressed by the killed cell"
    );
}

/// R311lg — cell backlog (lossless overlap): a re-entrant drain that
/// reaches the SAME cell mid-fire backlogs the call instead of
/// dropping it; the active drainer delivers it before restoring, so
/// both samples arrive exactly once in stage order.
#[cfg(all(feature = "liveliness-subscriber", feature = "liveliness-token"))]
#[test]
fn liveliness_sample_reentrant_same_cell_fire_is_backlogged_not_lost() {
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let log: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let session_cb = session.clone();
    let _sub =
        session
            .declare_liveliness_subscriber(
                "liveliness/**",
                LivelinessSubscriberOptions::default(),
                move |sample| {
                    log_cb.lock().unwrap().push(sample.token_id);
                    if sample.token_id == 1 {
                        // From INSIDE the callback: stage another sample
                        // for this same cell and drain re-entrantly. The
                        // inner drain finds the callback mid-fire and
                        // BACKLOGS the call (pre-R311lg cells dropped it).
                        session_cb.observer().lock().unwrap().with_parts(
                            |app_half, mut face_half| {
                                app_half.liveliness_subscribers.dispatch_declare(
                                    face_half.remote.tokens_mut(),
                                    &make_decl_token(2, "liveliness/y"),
                                    &HashMap::new(),
                                )
                            },
                        );
                        let _ = session_cb.drain_deferred_fires();
                        assert_eq!(
                            *log_cb.lock().unwrap(),
                            vec![1],
                            "the backlogged call must NOT run inside the inner drain"
                        );
                    }
                },
            )
            .expect("liveliness-subscriber is on in this lane");

    session
        .observer()
        .lock()
        .unwrap()
        .with_parts(|app_half, mut face_half| {
            app_half.liveliness_subscribers.dispatch_declare(
                face_half.remote.tokens_mut(),
                &make_decl_token(1, "liveliness/x"),
                &HashMap::new(),
            )
        });
    session.drain_deferred_fires();
    assert_eq!(
        *log.lock().unwrap(),
        vec![1, 2],
        "the overlapped fire is delivered by the active drainer (lossless, FIFO)"
    );
}

/// R311lg — the reply/final plane: `on_reply` / `on_final` run
/// deferred (outside the observer mutex), yet a SessionLocal query
/// still delivers synchronously before `query` returns (the tail
/// drain — zenoh-pico `_z_session_deliver_query_locally` fires on the
/// caller thread, outside the session mutex). The callback re-enters
/// the session by issuing a SECOND query from inside `on_reply` —
/// the pre-R311lg inline sink self-deadlocked there (`query` locks
/// the observer for registration + loopback fan).
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn query_reply_callbacks_run_deferred_lock_free_and_local_sync() {
    use std::sync::Arc;

    let (session, _driver) = build_session();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", |_q, responder| {
                let _ = responder.send(AnswerParts::put(b"22.5"));
            })
            .expect("no quota is stated on this table")
    });

    let outer_replies = Arc::new(AtomicUsize::new(0));
    let outer_finals = Arc::new(AtomicUsize::new(0));
    let inner_replies = Arc::new(AtomicUsize::new(0));
    let inner_finals = Arc::new(AtomicUsize::new(0));

    let or = outer_replies.clone();
    let of = outer_finals.clone();
    let ir = inner_replies.clone();
    let inf = inner_finals.clone();
    let session_cb = session.clone();
    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |_reply| {
                or.fetch_add(1, Ordering::SeqCst);
                let ir = ir.clone();
                let inf = inf.clone();
                let _ = session_cb
                    .query(
                        "home/temp",
                        QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
                        move |_r| {
                            ir.fetch_add(1, Ordering::SeqCst);
                        },
                        move |_rid| {
                            inf.fetch_add(1, Ordering::SeqCst);
                        },
                    )
                    .expect("re-entrant query from inside on_reply succeeds lock-free");
            },
            move |_rid| {
                of.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-get is on in this lane");

    assert_eq!(
        (
            outer_replies.load(Ordering::SeqCst),
            outer_finals.load(Ordering::SeqCst),
            inner_replies.load(Ordering::SeqCst),
            inner_finals.load(Ordering::SeqCst),
        ),
        (1, 1, 1, 1),
        "both queries (outer + re-entrant inner) fully delivered before the outer call returned"
    );
}

// ── R311lh deferred subscriber-sample plane ──

/// R311lh — the subscriber-sample plane rides the deferred-fire queue:
/// the callback runs OUTSIDE the observer mutex, so it may re-enter
/// observer-locking session APIs. The classic echo shape: a sample
/// callback that PUBLISHES (local loopback locks the observer) —
/// pre-R311lh this self-deadlocked. The nested publish's own loopback
/// fire on the same cell backlogs and is delivered before the outer
/// invoke restores (lossless re-entrant echo, bounded by the guard).
#[cfg(feature = "pubsub-allow-loop")]
#[test]
fn subscriber_sample_callback_runs_deferred_and_may_publish_back() {
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    type DeliveredLog = Arc<Mutex<Vec<(SampleKind, String, Vec<u8>)>>>;
    let log: DeliveredLog = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let session_cb = session.clone();
    let _sub = session
        .declare_subscriber(
            "home/**",
            SubscribeOptions::default(),
            move |sample: &SampleRef<'_>| {
                log_cb.lock().unwrap().push((
                    sample.kind,
                    sample.keyexpr.to_string(),
                    sample.payload.to_vec(),
                ));
                // Echo exactly once: re-enter publish (locks the observer
                // for the loopback fan) from inside the callback.
                if sample.keyexpr == "home/temp" {
                    let delivered = session_cb
                        .publish(
                            "home/echo",
                            b"echo",
                            PublishOptions::put().with_locality(Locality::SessionLocal),
                        )
                        .expect("re-entrant publish from inside the callback succeeds lock-free");
                    assert_eq!(delivered, 1, "echo matched this same subscriber");
                }
            },
        )
        .expect("remote declare against the test link succeeds");

    let delivered = session
        .publish(
            "home/temp",
            b"21.5",
            PublishOptions::put().with_locality(Locality::SessionLocal),
        )
        .expect("publish with loopback succeeds");
    assert_eq!(delivered, 1, "one matching subscriber");
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            (SampleKind::Put, "home/temp".to_string(), b"21.5".to_vec()),
            (SampleKind::Put, "home/echo".to_string(), b"echo".to_vec()),
        ],
        "original + echoed sample both delivered synchronously before publish returned"
    );
}

/// R311lh — a sample staged before `undeclare` but drained after it is
/// suppressed (kill-first ordering on the Subscriber handle).
#[test]
fn subscriber_sample_staged_before_undeclare_is_suppressed() {
    use std::sync::Arc;

    let (session, _driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let sub = session
        .declare_subscriber(
            "home/**",
            SubscribeOptions::default(),
            move |_sample: &SampleRef<'_>| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("remote declare against the test link succeeds");

    // Stage a fire through the raw registry (no drain yet).
    {
        let mut obs = session.observer().lock().unwrap();
        let sample = Sample::new_put("home/temp", b"x".to_vec());
        obs.with_app(|app_half| {
            wz_session_core::pubsub::LocalSubscribers::local_publish(
                &mut *app_half.subscribers,
                &mut (),
                &sample.record(),
            )
        });
    }
    assert!(sub.undeclare(), "undeclare removes the registration");
    session.drain_deferred_fires();
    assert_eq!(
        fired.load(Ordering::SeqCst),
        0,
        "staged-but-undrained sample is suppressed by the killed cell"
    );
}

// ── R311li deferred queryable plane ──

/// R290-style local Request(Query) constructor for the R311li
/// queryable-plane tests (mirror of `make_decl_token` — the
/// wz-session-core test builders are not a dev-dep here per R311ds).
#[cfg(all(feature = "query-queryable", feature = "codec-response-final"))]
pub(super) fn make_request_query(
    rid: wz_session_core::wire_id::RequestId,
    keyexpr_literal: &str,
) -> wz_session_core::wire::RequestOwned {
    use wz_codecs::lent::{
        Query, Request, RequestVariant, Wireexpr, WireexprLocal, WireexprVariant,
    };
    let keyexpr = Wireexpr {
        body: WireexprVariant::WireexprLocal(WireexprLocal {
            id: 0,
            suffix_len: Some(keyexpr_literal.len() as u64).into(),
            suffix: Some(wz_codecs::Text::try_from(keyexpr_literal).unwrap()).into(),
        }),
    };
    Request {
        header: 0x1c,
        rid,
        keyexpr,
        extensions: Default::default(),
        body: RequestVariant::CodecZenohQuery(Query::default()),
    }
    .try_into_owned_in::<wz_session_core::wire::WireStorage>()
    .unwrap()
}

#[cfg(all(feature = "query-queryable", feature = "codec-response-final"))]
pub(super) fn query_frame_outcome(
    request: wz_session_core::wire::RequestOwned,
) -> Vec<wz_session_core::network_message::NetworkMessage> {
    vec![wz_session_core::network_message::NetworkMessage::Request(
        Box::new(request),
    )]
}

/// R311li — the queryable plane rides the deferred-fire queue: the
/// handler runs OUTSIDE the observer mutex (it re-enters the session
/// here by declaring a subscriber and dropping its handle — both lock
/// the observer; pre-R311li this self-deadlocked), its replies are
/// emitted at the drain, and the ResponseFinal job staged by the
/// dispatch SSOT runs after them — Reply-before-Final on the wire.
#[cfg(all(feature = "query-queryable", feature = "codec-response-final"))]
#[test]
fn queryable_handler_runs_deferred_replies_then_final_on_wire() {
    use std::sync::Arc;

    let (session, driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let session_cb = session.clone();
    let _q = session
        .declare_queryable(
            "home/**",
            QueryableOptions::default(),
            move |query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
                assert_eq!(query.keyexpr, "home/temp");
                assert!(!query.is_local, "wire-shaped dispatch");
                // Re-enter an observer-locking session API from inside
                // the handler (deadlocked pre-R311li). R311ou — SessionLocal so
                // this re-entrancy probe locks the observer (the point) WITHOUT
                // emitting a wire `Declare(DeclSubscriber)` that would pollute
                // the Reply/Final frame assertions below; it is a probe, not a
                // routed subscriber.
                let _re = session_cb.declare_subscriber(
                    "reentry/ok",
                    SubscribeOptions::new().with_allowed_origin(Locality::SessionLocal),
                    |_| {},
                );
                let _ = out.send(AnswerParts::put(b"22.5"));
            },
        )
        .expect("query-queryable on in this lane");

    // R311ow — the routed declare above emitted its `Declare(DeclQueryable)`
    // (when `declare-queryable` is on); snapshot the frame count so the
    // assertions below measure ONLY the QUERY -> Reply -> Final flow. `base`
    // adapts to the feature config (0 when declare-queryable is off, 1 when it
    // emitted), so the delta + reply-frame index stay correct in every lane.
    // The declare-emit itself is covered by
    // `declare_queryable_remote_emits_one_reliable_decl_queryable`.
    let base = driver.frame_count();

    let outcome = query_frame_outcome(make_request_query(11, "home/temp"));
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    assert_eq!(fired.load(Ordering::SeqCst), 1, "handler ran at the drain");
    assert_eq!(
        driver.frame_count() - base,
        2,
        "one Response + one ResponseFinal left the session"
    );
    let reply_frame = driver.frame_bytes(base);
    assert!(
        reply_frame.windows(4).any(|w| w == b"22.5"),
        "first frame is the Reply (carries the payload bytes) — Reply precedes Final"
    );
}

/// A queryable that replies inside its callback, on a link whose every send asks for room: the
/// reply and the query's Final leave with the observer FREE, and each ask for room is made with
/// it free. The probe's ask waits on a condition variable, so under the lock-order checker a
/// reply sent from under the observer panics here, as on a full link it stops the drive thread
/// and every subscribe or publish that needs the observer until the link drains. Turned red by a
/// dispatch that writes a reply, or sends one it kept, before it lets the observer go.
#[cfg(all(feature = "query-queryable", feature = "codec-response-final"))]
#[test]
fn a_reply_made_in_a_queryables_callback_leaves_with_the_observer_free() {
    let (session, driver) = build_probing_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let _q = session
        .declare_queryable(
            "home/**",
            QueryableOptions::default(),
            move |_query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
                assert_eq!(out.send(AnswerParts::put(b"22.5")), Ok(()));
            },
        )
        .expect("query-queryable on in this lane");
    // Armed AFTER the declare so the population is what the query owes.
    driver.arm(session.observer().clone(), |obs| {
        !obs.read_app(|app_half| app_half.queryables.is_empty())
    });

    let outcome = query_frame_outcome(make_request_query(11, "home/temp"));
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    assert_eq!(fired.load(Ordering::SeqCst), 1, "the handler ran");
    assert_eq!(
        driver.emits(),
        vec![Some(true), Some(true)],
        "the Response and the ResponseFinal leave with the observer mutex FREE \
         (`None` is a send inside the acquisition) and the queryable registered"
    );
    let asks = driver.room_asks();
    assert!(!asks.is_empty(), "the sends asked the link for room");
    assert!(
        asks.iter().all(|&free| free),
        "every ask for room is made with the observer mutex free: {asks:?}"
    );
}

/// A queryable called under the observer, as one registered straight into the observer's own
/// table is, has its reply refused as one with no route: nothing leaves from under the lock, and
/// the query's Final still does, so the requester is not left waiting. Turned red by a dispatch
/// that lends a writer which keeps the reply, or hands none and drops the query's Final.
#[cfg(all(feature = "query-queryable", feature = "codec-response-final"))]
#[test]
fn a_reply_made_under_the_observer_is_refused_and_the_final_still_leaves() {
    use wz_session_core::query_sink::ReplyError;

    let (session, driver) = build_session();
    let answered = Arc::new(Mutex::new(Vec::new()));
    let told = answered.clone();
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("home/temp", move |_query, responder| {
                told.lock()
                    .unwrap()
                    .push(responder.send(AnswerParts::put(b"22.5")));
            })
            .expect("no quota is stated on this table")
    });
    let base = driver.frame_count();

    let outcome = query_frame_outcome(make_request_query(12, "home/temp"));
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    assert_eq!(
        *answered.lock().unwrap(),
        [Err(ReplyError::NoQuery)],
        "the reply made under the observer has no route"
    );
    assert_eq!(
        driver.frame_count() - base,
        1,
        "the ResponseFinal alone left the session"
    );
    assert!(
        !driver.frame_bytes(base).windows(4).any(|w| w == b"22.5"),
        "the frame that left carries no reply"
    );
}

/// R311y337 — the sibling of the R311li guard below, on the arm R311li did not
/// name. That one proves a MATCHED-but-silent handler still terminates its
/// stream; this one proves the case the registry used to drop outright: a
/// resolvable wire query that matches NO queryable at all. zenoh terminates it
/// through `Drop for QueryInner` (its `QueryInner` is built unconditionally,
/// session.rs:2440-2450 + queryable.rs:75-83); pico through its explicit
/// `if (qle_nb == 0) { ...; _z_session_send_reply_final(..); }`
/// (queryable.c:246-252). Before y337 wz stayed silent here and the requester
/// waited out its own timeout — and R311y334's completeness filter had just made
/// the arm easy to reach.
#[cfg(all(feature = "query-queryable", feature = "codec-response-final"))]
#[test]
fn unmatched_wire_query_still_sends_final() {
    let (session, driver) = build_session();
    let _q = session
        .declare_queryable(
            "home/**",
            QueryableOptions::default(),
            |_query: &QueryRef<'_>, _out: &mut dyn ReplyOut| {
                // never fires: the query below matches no registered pattern
            },
        )
        .expect("query-queryable on in this lane");

    // Snapshot past the routed declare's `Declare(DeclQueryable)`.
    let base = driver.frame_count();

    // `garden/temp` RESOLVES (literal, mapping id 0) but matches nothing.
    let outcome = query_frame_outcome(make_request_query(13, "garden/temp"));
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    assert_eq!(
        driver.frame_count() - base,
        1,
        "a resolvable wire query that matched NOBODY still gets its bare \
         ResponseFinal — otherwise the requester waits out its own timeout"
    );
}

/// R311li — a matched-but-silent handler still terminates the reply
/// stream: the Final trigger keys on the MATCH count, not the staged
/// reply delta (the prior delta detection starved the querier until
/// timeout — zenoh-pico emits the reply Final on query drop
/// regardless of reply count).
#[cfg(all(feature = "query-queryable", feature = "codec-response-final"))]
#[test]
fn queryable_matched_but_silent_handler_still_sends_final() {
    let (session, driver) = build_session();
    let _q = session
        .declare_queryable(
            "home/**",
            QueryableOptions::default(),
            |_query: &QueryRef<'_>, _out: &mut dyn ReplyOut| {
                // deliberately no reply
            },
        )
        .expect("query-queryable on in this lane");

    // R311ow — snapshot past the routed declare's `Declare(DeclQueryable)` so
    // the assertion measures only the bare ResponseFinal of the silent handler.
    let base = driver.frame_count();

    let outcome = query_frame_outcome(make_request_query(12, "home/temp"));
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    assert_eq!(
        driver.frame_count() - base,
        1,
        "bare ResponseFinal terminates the silent handler's reply stream"
    );
}

/// R311li — a SessionLocal query against a Session-tier (deferred)
/// queryable delivers every local reply, then the loopback Final, all
/// synchronously before `query` returns (the query-tail drain runs the
/// deferred handler; the loopback Final is delivered after that drain).
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn local_query_against_deferred_queryable_delivers_before_return() {
    use std::sync::{Arc, Mutex};

    let (session, _driver) = build_session();
    let _q = session
        .declare_queryable(
            "home/**",
            QueryableOptions::default(),
            |query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                assert!(query.is_local, "loopback-shaped dispatch");
                let _ = out.send(AnswerParts::put(b"21.0"));
            },
        )
        .expect("query-queryable on in this lane");

    let log: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
    let log_r = log.clone();
    let log_f = log.clone();
    session
        .query(
            "home/temp",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| {
                assert_eq!(reply.payload, b"21.0");
                log_r.lock().unwrap().push("reply");
            },
            move |_rid| {
                log_f.lock().unwrap().push("final");
            },
        )
        .expect("query-get on in this lane");

    assert_eq!(
        *log.lock().unwrap(),
        vec!["reply", "final"],
        "deferred local handler's reply precedes the loopback Final, both before query returned"
    );
}

/// A query dispatched before `undeclare` whose handler job runs after it is
/// suppressed (kill-first), while the query's Final, held in the session's
/// rows behind that job, is still sent once the job lets go of it: the
/// requester is never starved by a racing undeclare.
#[cfg(all(feature = "query-queryable", feature = "codec-response-final"))]
#[test]
fn queryable_staged_before_undeclare_suppressed_but_final_still_sent() {
    use std::sync::Arc;

    let (session, driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let q = session
        .declare_queryable(
            "home/**",
            QueryableOptions::default(),
            move |_query: &QueryRef<'_>, _out: &mut dyn ReplyOut| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-queryable on in this lane");

    // Dispatch as the session's drive loop does, the Finals kept in the session's rows,
    // and stop before its drain of the handler jobs.
    let outcome = query_frame_outcome(make_request_query(13, "home/temp"));
    {
        let mut obs = session.observer().lock().unwrap();
        let actions = session.actions().clone();
        let mut arriving = super::ArrivingQueries {
            holds: &session.final_holds,
            fires: &session.fires,
            send: move |rid, qos| {
                wz_session_core::response_sink::ResponseSink::send_response_final(
                    actions.as_ref(),
                    rid,
                    qos,
                )
            },
        };
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            obs.dispatch_event_with_finals(
                event,
                &mut arriving,
                &wz_session_core::declare_reply_sink::Unanswered,
                &mut wz_session_core::reply_pass::NoReplyUnderLock,
            );
        });
    }
    assert!(q.undeclare(), "undeclare removes the registration");
    // R311ow — snapshot past the routed declare's `Declare(DeclQueryable)` AND
    // the `undeclare`'s `Declare(UndeclQueryable)` retraction so the assertion
    // measures only the flush's owed ResponseFinal. `base` adapts to the feature
    // config; the retraction emit itself is covered by
    // `routed_queryable_drop_emits_undecl_queryable`.
    let base = driver.frame_count();
    session.drain_deferred_fires();
    assert_eq!(fired.load(Ordering::SeqCst), 0, "handler suppressed");
    assert_eq!(
        driver.frame_count() - base,
        1,
        "the ResponseFinal is still emitted — the requester is not starved"
    );
}

// R311y290 — `query`'s deferred-fire drain is gated on `allows_local`, mirroring
// `publish`. The gate matters for a caller whose inbound dispatch runs on a
// DIFFERENT thread from the one calling `query` (wz-capi-pico drives its peer
// faces on a drive thread while a C application thread calls `z_get`): an
// UNGATED drain takes the WHOLE per-session queue, so a Remote-only query would
// run another plane's staged subscriber callback on the querying thread,
// concurrently with the drive thread running its own — the same callback context
// on two threads at once. Everything `query` itself stages is loopback-only, so
// gating costs a Remote-only query nothing.
//
// All three features are preconditions, not decoration: `pubsub-allow-loop` is a
// COMPILE need (`build_loopback_sample` is gated on it), while `declare-subscriber`
// and `query-get` are RUNTIME needs — both methods are signature-stable and return
// `FeatureDisabled` when off, so without the gate this would compile and then fail
// at the `.expect` / `assert!(issued.is_ok())` in the Layer C1j subset lanes.
#[cfg(all(
    feature = "query-get",
    feature = "declare-subscriber",
    feature = "pubsub-allow-loop"
))]
#[test]
fn remote_only_query_does_not_drain_another_planes_staged_fire() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let (session, _driver) = build_session();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_cb = fired.clone();
    let _sub = session
        .declare_subscriber(
            "demo/**",
            SubscribeOptions::default(),
            move |_v: &wz_session_core::sink::SampleRef<'_>| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("declare_subscriber");

    // Stage a loopback fire WITHOUT draining it — exactly the window the drive
    // loop is in between its `dispatch_event` and its `drain_deferred_fires`.
    let sample =
        super::publish_common::build_loopback_sample("demo/a", b"payload", &PublishOptions::put());
    session.observer().lock().unwrap().with_app(|app_half| {
        wz_session_core::pubsub::LocalSubscribers::local_publish(
            &mut *app_half.subscribers,
            &mut (),
            &sample.record(),
        )
    });
    assert_eq!(
        fired.load(Ordering::SeqCst),
        0,
        "precondition: the fire is staged, not yet drained"
    );

    // A Remote-only query must NOT drain it.
    let opts = QueryOptions::get().with_allowed_destination(Locality::Remote);
    let issued = session.query(
        "q/**",
        opts,
        |_r: &wz_session_core::reply_sink::ReplyRef<'_>| {},
        |_rid: wz_session_core::wire_id::RequestId| {},
    );
    // Non-vacuity: the query must actually have reached the drain site. A query
    // that errored early would leave the fire staged for the wrong reason.
    assert!(
        issued.is_ok(),
        "precondition: the query must succeed so it reaches the drain site"
    );
    assert_eq!(
        fired.load(Ordering::SeqCst),
        0,
        "a Remote-only query drained another plane's staged fire — the R311y290 \
         gate is gone, and a foreign caller's callback can now run on two threads"
    );

    // The drive loop's drain still runs it.
    assert_eq!(session.drain_deferred_fires(), 1);
    assert_eq!(fired.load(Ordering::SeqCst), 1);
}

/// R311y321 — the APPLY half of `query-consolidation`, proven THROUGH
/// `Session::query`'s own wiring rather than at the `ConsolidatingSink` unit
/// seam. The unit tests in `wz-session-core::reply_sink` prove the decorator's
/// per-mode contract; this proves the runtime actually INSTALLS it with the
/// query's mode, which is a separate claim — before y321 the mode reached the
/// wire as the Q_C ext and the local delivery ignored it entirely.
///
/// THE BREAK THIS CLOSES IS ON THE PICO C API'S DEFAULT PATH:
/// `z_get_options_default` sets `Z_CONSOLIDATION_MODE_AUTO`
/// (`vendor/zenoh-pico/src/api/api.c:1725` -> `:462` -> `:446`), `wz-capi-pico`
/// resolves AUTO to LATEST exactly as pico's `primitives.c:567-573` does and
/// calls `with_consolidation(Latest)` — so every default `z_get()` through wz
/// used to deliver BOTH replies below where pico delivers one.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "query-consolidation",
    feature = "pubsub-timestamp"
))]
#[test]
fn query_with_latest_consolidation_delivers_one_reply_per_keyexpr() {
    use wz_session_core::query_mode::ConsolidationMode;
    use wz_session_core::sample::TimestampHint;

    let (session, _driver) = build_session();
    let seen: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = seen.clone();

    // One queryable answering the SAME keyexpr twice with two versions — the
    // History::All storage shape consolidation exists for.
    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("hist/key", |_q, responder| {
                responder
                    .send(AnswerParts::keyed_stamped(
                        "hist/key",
                        b"old",
                        None,
                        (&TimestampHint::new(10, &[0x01]).unwrap()).into(),
                    ))
                    .unwrap();
                responder
                    .send(AnswerParts::keyed_stamped(
                        "hist/key",
                        b"new",
                        None,
                        (&TimestampHint::new(20, &[0x01]).unwrap()).into(),
                    ))
                    .unwrap();
            })
            .expect("no quota is stated on this table")
    });

    session
        .query(
            "hist/key",
            QueryOptions::get()
                .with_allowed_destination(Locality::SessionLocal)
                .with_consolidation(ConsolidationMode::Latest),
            move |reply| seen_cb.lock().unwrap().push(reply.payload.to_vec()),
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    let got = seen.lock().unwrap();
    assert_eq!(
        *got,
        vec![b"new".to_vec()],
        "Latest must collapse the two versions to the newest by timestamp"
    );
}

/// The companion NEG at the same seam: the SAME two replies, with an EXPLICIT
/// `None`, must BOTH arrive. Without this, a decorator that consolidated
/// unconditionally would pass the test above and silently break every
/// non-consolidating z_get in the tree — the wrapper is installed on every
/// pending, so "does None still passthrough" is a real question, not a given.
///
/// R311y836 — this test was `query_without_consolidation_still_delivers_every_reply`
/// and reached the `None` mode by naming NO mode at all, asserting "the default
/// get must not consolidate". That was wz's default, never zenoh's: upstream
/// resolves the unnamed case to LATEST (`zenoh/src/api/session.rs:2250`), so the
/// old trigger was pinning a divergence. The LOAD-BEARING claim is unchanged and
/// still asserted — `ConsolidationMode::None` is a pass-through — only the
/// trigger moved, from "named nothing" to "named None", which is the one that
/// actually expresses it. The default now has its own test above.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "query-consolidation",
    feature = "pubsub-timestamp"
))]
#[test]
fn query_with_explicit_none_consolidation_still_delivers_every_reply() {
    use wz_session_core::query_mode::ConsolidationMode;
    use wz_session_core::sample::TimestampHint;

    let (session, _driver) = build_session();
    let seen: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = seen.clone();

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("hist/key", |_q, responder| {
                responder
                    .send(AnswerParts::keyed_stamped(
                        "hist/key",
                        b"old",
                        None,
                        (&TimestampHint::new(10, &[0x01]).unwrap()).into(),
                    ))
                    .unwrap();
                responder
                    .send(AnswerParts::keyed_stamped(
                        "hist/key",
                        b"new",
                        None,
                        (&TimestampHint::new(20, &[0x01]).unwrap()).into(),
                    ))
                    .unwrap();
            })
            .expect("no quota is stated on this table")
    });

    session
        .query(
            "hist/key",
            QueryOptions::get()
                .with_allowed_destination(Locality::SessionLocal)
                .with_consolidation(ConsolidationMode::None),
            move |reply| seen_cb.lock().unwrap().push(reply.payload.to_vec()),
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    let got = seen.lock().unwrap();
    assert_eq!(
        *got,
        vec![b"old".to_vec(), b"new".to_vec()],
        "an explicit None must not consolidate: both versions, in arrival order"
    );
}

/// R311y836 — the OFF arm of the resolution, and it needs its own witness
/// because it is the arm no `query-consolidation` build can express: with the
/// feature compiled out, `resolved_consolidation` reads `None` and the default
/// get keeps its pre-y836 pass-through. A resolution that leaked past the gate
/// — say by living in the `ConsolidatingSink` instead of behind the accessor —
/// would consolidate here and break the A3 `active <=> cfg-site` invariant
/// silently, since every ON-arm test would stay green.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    not(feature = "query-consolidation"),
    feature = "pubsub-timestamp"
))]
#[test]
fn a_default_get_does_not_consolidate_without_the_query_consolidation_feature() {
    use wz_session_core::sample::TimestampHint;

    let (session, _driver) = build_session();
    let seen: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = seen.clone();

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("hist/key", |_q, responder| {
                responder
                    .send(AnswerParts::keyed_stamped(
                        "hist/key",
                        b"old",
                        None,
                        (&TimestampHint::new(10, &[0x01]).unwrap()).into(),
                    ))
                    .unwrap();
                responder
                    .send(AnswerParts::keyed_stamped(
                        "hist/key",
                        b"new",
                        None,
                        (&TimestampHint::new(20, &[0x01]).unwrap()).into(),
                    ))
                    .unwrap();
            })
            .expect("no quota is stated on this table")
    });

    session
        .query(
            "hist/key",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| seen_cb.lock().unwrap().push(reply.payload.to_vec()),
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(
        *seen.lock().unwrap(),
        vec![b"old".to_vec(), b"new".to_vec()],
        "with query-consolidation OFF the default get must stay a pass-through: \
         the feature IS the capability, and it must not arrive through a default"
    );
}

/// R311y836 — the DEFAULT get's consolidation, which is a different claim from
/// the two tests above: they pin what an EXPLICIT mode does, this pins what the
/// absence of one means.
///
/// zenoh's option default is `QueryConsolidation::DEFAULT = AUTO`
/// (`zenoh/src/api/query.rs:43-46`) and `get()` RESOLVES it before it does
/// anything else — `ConsolidationMode::Auto => ConsolidationMode::Latest`
/// (`zenoh/src/api/session.rs:2250`). So a zenoh caller who names no mode gets
/// LATEST, and the two versions below collapse to one.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "query-consolidation",
    feature = "pubsub-timestamp"
))]
#[test]
fn a_default_get_consolidates_to_the_latest_reply_like_zenoh() {
    use wz_session_core::sample::TimestampHint;

    let (session, _driver) = build_session();
    let seen: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = seen.clone();
    let finals = Arc::new(AtomicUsize::new(0));
    let finals_cb = finals.clone();

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("hist/key", |_q, responder| {
                responder
                    .send(AnswerParts::keyed_stamped(
                        "hist/key",
                        b"old",
                        None,
                        (&TimestampHint::new(10, &[0x01]).unwrap()).into(),
                    ))
                    .unwrap();
                responder
                    .send(AnswerParts::keyed_stamped(
                        "hist/key",
                        b"new",
                        None,
                        (&TimestampHint::new(20, &[0x01]).unwrap()).into(),
                    ))
                    .unwrap();
            })
            .expect("no quota is stated on this table")
    });

    session
        .query(
            "hist/key",
            // NO consolidation named — this is the whole point of the test.
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| seen_cb.lock().unwrap().push(reply.payload.to_vec()),
            move |_| {
                finals_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(
        *seen.lock().unwrap(),
        vec![b"new".to_vec()],
        "a get that names no mode must resolve AUTO -> LATEST as zenoh's \
         session.rs:2250 does, delivering only the newest version per keyexpr"
    );
    // CONTROL, in the same test on purpose: an implementation that reached the
    // asserted set by delivering NOTHING would satisfy the assertion above. The
    // caller must still be terminated, and exactly once.
    assert_eq!(
        finals.load(Ordering::SeqCst),
        1,
        "consolidating the default get must not cost the caller its final"
    );
}

/// The carve-out that rides with the resolution, and it is upstream's, not an
/// invention: `ConsolidationMode::Auto if parameters.time_range().is_some() =>
/// ConsolidationMode::None` (`zenoh/src/api/session.rs:2249`), keyed on the
/// `_time` selector parameter (`TIME_RANGE_KEY`, `zenoh/src/api/selector.rs:145`).
///
/// A `_time` range asks for a WINDOW of history; collapsing it to one sample per
/// keyexpr would answer a different question. Without this arm the resolution
/// would silently truncate every time-ranged get, which is the same data-loss
/// shape the `@adv` history GETs are pinned against below.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "query-consolidation",
    feature = "query-selector-parameters",
    feature = "pubsub-timestamp"
))]
#[test]
fn a_default_get_with_a_time_range_selector_does_not_consolidate() {
    use wz_session_core::sample::TimestampHint;

    let (session, _driver) = build_session();
    let seen: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = seen.clone();

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("hist/key", |_q, responder| {
                responder
                    .send(AnswerParts::keyed_stamped(
                        "hist/key",
                        b"old",
                        None,
                        (&TimestampHint::new(10, &[0x01]).unwrap()).into(),
                    ))
                    .unwrap();
                responder
                    .send(AnswerParts::keyed_stamped(
                        "hist/key",
                        b"new",
                        None,
                        (&TimestampHint::new(20, &[0x01]).unwrap()).into(),
                    ))
                    .unwrap();
            })
            .expect("no quota is stated on this table")
    });

    session
        .query(
            "hist/key",
            QueryOptions::get()
                .with_allowed_destination(Locality::SessionLocal)
                .with_parameters(b"_time=[now(-10s)..]".to_vec()),
            move |reply| seen_cb.lock().unwrap().push(reply.payload.to_vec()),
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(
        *seen.lock().unwrap(),
        vec![b"old".to_vec(), b"new".to_vec()],
        "a `_time` range must hold the resolution at NONE (session.rs:2249): the \
         caller asked for a window of history, not the newest sample in it"
    );
}

/// R311y833 — zenoh states this as a GUARANTEE of `get()` itself: "Unless
/// explicitly requested via `accept_replies`, replies are guaranteed to have
/// key expressions that match the requested selector"
/// (`zenoh/src/api/session.rs:1181`), enforced at `session.rs:2845-2854`;
/// zenoh-pico enforces the same at `vendor/zenoh-pico/src/session/query.c:121`.
///
/// MEASURED BEFORE THE FIX, on this tree: the identical body ran with a
/// `panic!` reporting what arrived, and it printed BOTH payloads
/// (`[[105, 110], [111, 117, 116]]` = `[b"in", b"out"]`). wz's native getter
/// delivered a reply keyed `other/outside` for a query asked on `demo/**` —
/// a reply every real zenoh and zenoh-pico client drops.
///
/// The CONTROL rides in the same test on purpose: an implementation that
/// simply stopped delivering replies would satisfy the negative half alone.
/// `demo/inside` must still arrive, and the final must still fire, because a
/// caller whose replies are all refused must be TERMINATED, not hung.
///
/// The query is LITERAL here and the measured `demo/**` shape is pinned by the
/// wildcard-gated twin below. The gate judges by this build's own matching
/// rules, so a pattern fixture in an ungated test would silently be asserting
/// `keyexpr-wildcard-double` instead of the acceptance policy — Layer C1f
/// measured exactly that on the session-core side of this round.
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
#[test]
fn a_default_get_refuses_a_reply_keyed_outside_the_query() {
    let (session, _driver) = build_session();
    let seen: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = seen.clone();
    let finals = Arc::new(AtomicUsize::new(0));
    let finals_cb = finals.clone();

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("demo/inside", |_q, responder| {
                responder
                    .send(AnswerParts::keyed("demo/inside", b"in"))
                    .unwrap();
                assert_eq!(
                    responder.send(AnswerParts::keyed("other/outside", b"out")),
                    Err(wz_session_core::query_sink::ReplyError::KeyExprNotMatch),
                    "the queryable is told its outside reply was refused"
                );
            })
            .expect("no quota is stated on this table")
    });

    session
        .query(
            "demo/inside",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| seen_cb.lock().unwrap().push(reply.payload.to_vec()),
            move |_| {
                finals_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(
        *seen.lock().unwrap(),
        vec![b"in".to_vec()],
        "the intersecting reply must arrive and the outside one must not"
    );
    assert_eq!(
        finals.load(Ordering::SeqCst),
        1,
        "refusing every reply must still terminate the query"
    );
}

/// The MEASURED shape, kept verbatim: a `demo/**` get whose queryable answers
/// on both `demo/inside` and `other/outside`. Before y833 this delivered BOTH
/// (`[[105, 110], [111, 117, 116]]`); a wildcard query is the ordinary case
/// upstream's guarantee is written for, since a pattern get is exactly the one
/// that reaches queryables free to answer under any key they like.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "keyexpr-wildcard-double"
))]
#[test]
fn a_wildcard_get_refuses_a_reply_outside_the_pattern() {
    let (session, _driver) = build_session();
    let seen: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = seen.clone();

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("demo/**", |_q, responder| {
                responder
                    .send(AnswerParts::keyed("demo/inside", b"in"))
                    .unwrap();
                assert_eq!(
                    responder.send(AnswerParts::keyed("other/outside", b"out")),
                    Err(wz_session_core::query_sink::ReplyError::KeyExprNotMatch),
                    "the queryable is told its outside reply was refused"
                );
            })
            .expect("no quota is stated on this table")
    });

    session
        .query(
            "demo/**",
            QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
            move |reply| seen_cb.lock().unwrap().push(reply.payload.to_vec()),
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(*seen.lock().unwrap(), vec![b"in".to_vec()]);
}

/// The opt-out, and the proof the gate is a policy rather than a hard-wired
/// refusal. `accept_replies(Any)` is how zenoh spells "queryables may also
/// reply on key expressions that don't intersect with the query's"
/// (`zenoh/src/api/builders/query.rs:284-287`), and after it BOTH replies of
/// the test above must arrive — the pre-y833 behaviour, now reachable only by
/// asking for it.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "query-selector-parameters"
))]
#[test]
fn accept_replies_any_reinstates_a_reply_keyed_outside_the_query() {
    use wz_session_core::reply_acceptance::ReplyKeyExpr;

    let (session, _driver) = build_session();
    let seen: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = seen.clone();

    session.observer().lock().unwrap().with_app(|app_half| {
        app_half
            .queryables
            .register("demo/inside", |_q, responder| {
                responder
                    .send(AnswerParts::keyed("demo/inside", b"in"))
                    .unwrap();
                responder
                    .send(AnswerParts::keyed("other/outside", b"out"))
                    .expect("`_anyke` waives the responder gate too");
            })
            .expect("no quota is stated on this table")
    });

    session
        .query(
            "demo/inside",
            get_opts_in_arrival_order()
                .with_allowed_destination(Locality::SessionLocal)
                .with_accept_replies(ReplyKeyExpr::Any),
            move |reply| seen_cb.lock().unwrap().push(reply.payload.to_vec()),
            |_| {},
        )
        .expect("query-get feature is ON in this test build");

    assert_eq!(
        *seen.lock().unwrap(),
        vec![b"in".to_vec(), b"out".to_vec()],
        "an _anyke get must accept both, in arrival order"
    );
}

/// The TX half of the same knob, and the reason there is no separate
/// `accept_replies` field: the opt-out has to REACH THE RESPONDER, which learns
/// it only from the selector parameters. zenoh's builder makes the identical
/// single write (`Parameters::set_reply_key_expr_any`,
/// `zenoh/src/api/builders/query.rs:288-300`); pico reads it back with
/// `_z_parameters_has_anyke`. Without these bytes a remote queryable keeps
/// refusing at ITS end (`vendor/zenoh-pico/src/net/primitives.c:438`) and the
/// local opt-out would be a knob that changes nothing over the wire.
#[cfg(all(feature = "query-get", feature = "query-selector-parameters"))]
#[test]
fn accept_replies_any_writes_the_anyke_selector_parameter() {
    use wz_session_core::reply_acceptance::ReplyKeyExpr;

    let bare = QueryOptions::get().with_accept_replies(ReplyKeyExpr::Any);
    assert_eq!(bare.parameters.as_deref(), Some(b"_anyke".as_slice()));

    // Appended to an existing list with the upstream `;` separator, not
    // clobbering it.
    let joined = QueryOptions::get()
        .with_parameters(b"_max=5".to_vec())
        .with_accept_replies(ReplyKeyExpr::Any);
    assert_eq!(
        joined.parameters.as_deref(),
        Some(b"_max=5;_anyke".as_slice())
    );

    // Idempotent — pico's `implicit_anyke = _anyke_option &&
    // !_anyke_in_parameters` (`vendor/zenoh-pico/src/net/primitives.c:575-578`).
    let twice = QueryOptions::get()
        .with_accept_replies(ReplyKeyExpr::Any)
        .with_accept_replies(ReplyKeyExpr::Any);
    assert_eq!(twice.parameters.as_deref(), Some(b"_anyke".as_slice()));

    // The default writes nothing at all: a get that never asks carries no
    // parameter, which is what keeps its wire bytes byte-identical to pre-y833.
    let default = QueryOptions::get().with_accept_replies(ReplyKeyExpr::MatchingQuery);
    assert_eq!(default.parameters, None);

    // And a caller who wrote the flag by hand is the same caller as one who
    // asked for it — pico's `_anyke_in_parameters || _anyke_option`.
    let by_hand = QueryOptions::get().with_parameters(b"_anyke".to_vec());
    assert_eq!(
        by_hand.effective_accept_replies(),
        ReplyKeyExpr::Any,
        "the parameters ARE the state; there is no second flag to disagree with"
    );
}

/// The `@adv` planes already emit `_anyke` on every history / recovery GET
/// (R311y442), precisely because those replies are keyed on the CACHED
/// SAMPLE's own expression rather than on the `@adv` selector the GET was
/// asked under. This pins that the y833 gate reads that flag out of the
/// selector those helpers build, so the round cannot have silently broken
/// advanced-subscriber recovery.
#[cfg(feature = "query-get")]
#[test]
fn an_adv_recovery_selector_reads_as_accept_any() {
    use wz_session_core::reply_acceptance::ReplyKeyExpr;

    let selector = wz_session_core::selector_params::anyke_params(&["_sn=3..".to_string()]);
    let mut opts = QueryOptions::get();
    opts.parameters = Some(std::borrow::Cow::Owned(selector.into_bytes()));
    assert_eq!(opts.effective_accept_replies(), ReplyKeyExpr::Any);
}

// --- R311y554: LocalDeliveryDrain ------------------------------------------

#[test]
fn local_delivery_drain_defaults_to_caller_and_survives_clone() {
    let (session, _driver) = build_session();
    assert_eq!(
        session.local_delivery_drain(),
        LocalDeliveryDrain::Caller,
        "the default must be the pre-policy behaviour: the staging call drains"
    );
    let deferred = session.with_local_delivery_drain(LocalDeliveryDrain::DriveTask);
    assert_eq!(
        deferred.local_delivery_drain(),
        LocalDeliveryDrain::DriveTask
    );
    assert_eq!(
        deferred.clone().local_delivery_drain(),
        LocalDeliveryDrain::DriveTask,
        "a clone is the same host, so it must carry the same policy — a clone \
         that reverted to Caller would reopen the hole on any background task"
    );
}

/// R311y554 — THE mechanism, asserted as a difference rather than as a
/// property of one arm.
///
/// Both arms publish the same sample to the same registry. Under `Caller` the
/// subscriber callback has already run when `publish` returns; under
/// `DriveTask` it has NOT, the fire is queued, and the drain runs it. The
/// second half is what makes `allowed_destination` honourable on an FFI ABI
/// whose `unsafe impl Sync` rests on one thread invoking the callback.
#[cfg(feature = "pubsub-allow-loop")]
#[test]
fn drive_task_policy_stages_the_local_delivery_where_caller_runs_it_inline() {
    for (policy, expect_inline) in [
        (LocalDeliveryDrain::Caller, 1usize),
        (LocalDeliveryDrain::DriveTask, 0usize),
    ] {
        let (base, _driver) = build_session();
        let session = base.with_local_delivery_drain(policy);
        let counter = Arc::new(AtomicUsize::new(0));
        let c = counter.clone();
        // The DEFERRING registration path — `Session::declare_subscriber`, which
        // is what the C ABI declares through. The bare
        // `observer().subscribers.register` used elsewhere in this file installs
        // a DIRECT callback that no policy can defer, so a test written against
        // it would report `Caller` behaviour under both arms.
        let _sub = session
            .declare_subscriber("home/temp", SubscribeOptions::default(), move |_sample| {
                c.fetch_add(1, Ordering::SeqCst);
            })
            .expect("declare");

        let fired = session
            .publish(
                "home/temp",
                b"22.5",
                PublishOptions::put().with_locality(Locality::SessionLocal),
            )
            .expect("loopback publish");
        assert_eq!(
            fired, 1,
            "{policy:?}: the MATCH count is the registry's answer and is \
             independent of who drains — only the timing of the callback moves"
        );
        assert_eq!(
            counter.load(Ordering::SeqCst),
            expect_inline,
            "{policy:?}: callback-ran-before-publish-returned"
        );
        assert_eq!(
            session.has_pending_fires(),
            expect_inline == 0,
            "{policy:?}: a deferred delivery must be VISIBLE as pending, which \
             is what lets the host arm its drive loop to run it"
        );

        // Whoever drains next runs it — nothing was lost, only deferred.
        session.drain_deferred_fires();
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "{policy:?}: the fire is delivered exactly once either way"
        );
        assert!(!session.has_pending_fires());
    }
}

/// R311y554 — the hazard the publish-plane guard could not see, measured.
///
/// `Session::query` gates its drain on `allows_local`, and that drain takes the
/// WHOLE per-session queue, not the fires the query staged. So a default-
/// locality get — which is what `z_get` issues, since both zenoh-c's
/// `allowed_destination` default and `QueryOptions`' are `Any` — runs whatever
/// an inbound Push staged, on the caller's thread. `wz-capi-c`'s
/// `every_publish_this_crate_issues_is_remote_only` pinned the PUBLISH plane
/// against exactly this and the get walked through the same door.
///
/// Both arms share ONE `fires` queue (clone shares the Arc) and differ only in
/// the policy, so the assertion is about the policy and nothing else.
#[cfg(all(feature = "query-get", feature = "pubsub-allow-loop"))]
#[test]
fn a_default_locality_query_runs_fires_it_did_not_stage_unless_the_drain_is_deferred() {
    for (getter_policy, expect_ran) in [
        (LocalDeliveryDrain::Caller, 1usize),
        (LocalDeliveryDrain::DriveTask, 0usize),
    ] {
        let (base, _driver) = build_session();
        let counter = Arc::new(AtomicUsize::new(0));
        let c = counter.clone();
        let _sub = base
            .declare_subscriber("home/temp", SubscribeOptions::default(), move |_sample| {
                c.fetch_add(1, Ordering::SeqCst);
            })
            .expect("declare");

        // Stage a subscriber fire that has NOTHING to do with the query below.
        let stager = base
            .clone()
            .with_local_delivery_drain(LocalDeliveryDrain::DriveTask);
        stager
            .publish(
                "home/temp",
                b"22.5",
                PublishOptions::put().with_locality(Locality::SessionLocal),
            )
            .expect("loopback publish");
        assert_eq!(counter.load(Ordering::SeqCst), 0, "staged, not run");

        // A get on an unrelated keyexpr, at the DEFAULT locality.
        let getter = base.clone().with_local_delivery_drain(getter_policy);
        let _handle = getter.query("other/key", QueryOptions::get(), |_reply| {}, |_rid| {});

        assert_eq!(
            counter.load(Ordering::SeqCst),
            expect_ran,
            "{getter_policy:?}: whether an unrelated get ran the staged \
             subscriber callback on the calling thread"
        );
    }
}

/// R2371 — a write the LINK DRIVER refuses charges `n_dropped`, and charges
/// NOTHING to the sent counters.
///
/// This is the test the `transport-stats` atom's driver-hook residual was
/// blocked on. Before R2371 `send_blocking` returned `()`, so a refused write
/// was invisible above the driver: `tx_bytes` and `tx_t_msgs` counted it as
/// though it had reached the wire, and nothing anywhere could tell the two
/// apart. There was no way to write this assertion at all.
///
/// The NEGATIVE half is the load-bearing one. A seam that charged `n_dropped`
/// AND `bytes`/`t_msgs` would pass a `n_dropped == 1` check on its own while
/// making `bytes` a counter of "bytes offered" rather than upstream's "bytes
/// sent" — so the zeros below are what pin the meaning.
#[cfg(all(feature = "transport-stats", feature = "codec-push"))]
#[test]
fn a_driver_refusal_charges_n_dropped_and_no_sent_counter() {
    use wz_session_core::link::LinkDropCause;

    for cause in [
        LinkDropCause::Oversize,
        LinkDropCause::WriterGone,
        LinkDropCause::NoTxSlot,
        LinkDropCause::NoRoom,
    ] {
        let (actions, driver) = crate::test_fixtures::refusing_actions(cause);
        actions
            .send_push_literal("demo/refused", b"payload", true)
            .expect("the transport accepted the send; the DRIVER is what refuses");

        assert_eq!(
            driver.offered_count(),
            1,
            "{cause:?}: the bytes were offered to the driver, which then refused \
             them — a driver never called would zero these counters for the \
             wrong reason"
        );

        let s = actions.stats_report();
        assert_eq!(s.tx.n_dropped, 1, "{cause:?}: the refusal is charged");
        assert_eq!(
            s.tx.bytes, 0,
            "{cause:?}: `bytes` counts SENT bytes; a refused write reached no wire"
        );
        assert_eq!(
            s.tx.t_msgs, 0,
            "{cause:?}: and no transport message left either"
        );

        // The NETWORK plane still counts it: the session was asked to send one
        // Put, and it was — the refusal happened a layer below. `n_msgs` and
        // `n_dropped` answer two different questions, which is why upstream
        // keeps them in different label families.
        assert_eq!(
            s.tx.n_msgs_total(),
            1,
            "{cause:?}: the network message was dispatched; the WIRE write is \
             what was refused"
        );
    }
}

/// `stats/filters`: a session counts each payload it sends under every filter
/// its key expression meets, in the per-key family of the metrics document, and
/// under no other. CONTROL: the same sends with no filter carry no keyed series.
#[cfg(all(feature = "transport-stats", feature = "codec-push"))]
#[test]
fn a_session_counts_its_payloads_under_the_stats_filters_they_meet() {
    use wz_session_core::stats_registry::{MetricsQuery, StatsKeyFilters, StatsRegistry};
    let metrics_after = |filters: &[&str]| -> String {
        let (session, _driver) = build_session();
        session
            .actions()
            .set_stats_key_filters(
                StatsKeyFilters::new(filters.iter().map(|s| s.to_string()).collect()).unwrap(),
            )
            .expect("a build with transport-stats takes the list");
        for (key, value) in [("home/temp", &b"21.5"[..]), ("garden/soil", &b"dry"[..])] {
            session
                .publish(
                    key,
                    value,
                    PublishOptions::put().with_locality(Locality::Remote),
                )
                .expect("published");
        }
        let mut registry = StatsRegistry::new("a1b2", wz_session_core::WhatAmI::Client, "test");
        let transport =
            registry.open_unicast_transport("c3d4", wz_session_core::WhatAmI::Router, None);
        registry.set_transport_metrics(transport, session.actions().stats_metrics());
        let mut doc = String::new();
        registry.encode_metrics(&mut doc, MetricsQuery::default());
        doc
    };

    let keyed = metrics_after(&["home/**", "nowhere/*"]);
    let line = keyed
        .lines()
        .find(|l| {
            l.starts_with("zenoh_tx_network_message_payload_per_key_bytes_count{")
                && l.contains("key=\"home/**\"")
        })
        .unwrap_or_else(|| panic!("no per-key series for home/**:\n{keyed}"));
    assert!(line.ends_with(" 1"), "one payload met home/**: {line}");
    assert!(
        !keyed.contains("key=\"nowhere/*\""),
        "a filter no payload met has no series:\n{keyed}"
    );

    let bare = metrics_after(&[]);
    assert!(
        !bare.contains("key=\""),
        "CONTROL: a session with no filter counts under no key:\n{bare}"
    );
}

/// A build whose session core has no `transport-stats` counts nothing, so a session of it refuses
/// a stats filter that names a key rather than dropping it; one that counts takes it. Each takes
/// the empty list, which asks for nothing. Asked of the session core and not of this crate's own
/// feature, which another member of the build may turn on there alone.
#[test]
fn a_stats_filter_is_refused_by_a_build_that_counts_nothing() {
    use wz_session_core::stats_registry::{StatsKeyFilters, StatsKeyFiltersError, SESSIONS_COUNT};
    let (session, _driver) = build_session();
    assert_eq!(
        session
            .actions()
            .set_stats_key_filters(StatsKeyFilters::new(vec![String::from("a/**")]).unwrap()),
        if SESSIONS_COUNT {
            Ok(())
        } else {
            Err(StatsKeyFiltersError::NotInBuild)
        }
    );
    assert_eq!(
        session
            .actions()
            .set_stats_key_filters(StatsKeyFilters::default()),
        Ok(())
    );
}

/// R2423 (open-debt item 688) — the F2 send gate learns from a `WriterGone`
/// refusal, so the NEXT send rejects typed instead of vanishing.
///
/// ## What this pins, and why the gate could not see it before
///
/// [`LinkDropCause::WriterGone`] means the writer this driver feeds is gone, and
/// its own doc says every later write "drops the same way until the session
/// notices the link is down". Nothing implemented that noticing: the refusal was
/// read ONLY by the `transport-stats` counter, which is not even compiled into a
/// default build. So the F2 gate — whose stated purpose is that a data send
/// "reject typed rather than vanish into a dead writer channel" — was gated on
/// ESTABLISHMENT state alone, and a writer sealed under a live link (R2367's
/// `WriterHandle` drop) was invisible to it.
///
/// What that produced, measured against a genuine zenohd on 2026-09-07: wz's
/// REST bridge answered `200 OK` to an SSE subscribe whose
/// `Declare(DeclSubscriber)` had reached no wire, because `declare_subscriber`
/// was told the send succeeded. A `500` would have been correct and diagnosable;
/// a `200` that streams keepalives forever is neither.
///
/// ## Why the FIRST send still succeeds here
///
/// It is the one that discovers the dead writer, and it genuinely was dispatched
/// — the transport had no way to know before offering the bytes. `send_wire` is
/// `()`-returning by design (batching means the flush that fails may carry an
/// earlier message's bytes, so attributing a drop to one caller is not sound).
/// The gate closing is therefore the honest repair: the session stops CLAIMING
/// success from the next send onward.
#[cfg(feature = "codec-push")]
#[test]
fn a_writer_gone_refusal_closes_the_f2_send_gate() {
    use wz_session_core::link::LinkDropCause;
    use wz_session_core::send_wire_error::SendWireError;

    let (actions, driver) = crate::test_fixtures::refusing_actions(LinkDropCause::WriterGone);

    // The discovering send. It reaches the driver — asserted, so a gate closed
    // by a driver that was never called could not pass this for the wrong
    // reason ([[reference_lesson_prescriptions_y878_y884]]: a dead probe and a
    // negative result look alike).
    actions
        .send_push_literal("demo/writer-gone", b"first", true)
        .expect("the transport accepts the first send; the DRIVER is what refuses");
    assert_eq!(
        driver.offered_count(),
        1,
        "the bytes were offered to the driver, which refused them"
    );

    // The one the gate now answers.
    assert_eq!(
        actions.send_push_literal("demo/writer-gone", b"second", true),
        Err(SendWireError::TransportUnavailable),
        "a send after a WriterGone refusal must reject typed, not vanish"
    );
    assert_eq!(
        driver.offered_count(),
        1,
        "and it must reject BEFORE the driver — a second offered write would \
         mean the gate closed after the bytes were already handed over, which \
         is the vanishing this exists to stop"
    );
}

/// R2423 (open-debt item 688) — the NEGATIVE half, and the one that makes the
/// disposition a decision rather than a blanket.
///
/// [`LinkDropCause::Oversize`] is one frame too large for one write on a link
/// that is otherwise healthy: the next, smaller write succeeds. Closing the F2
/// gate on it would turn a single oversize frame into a dead session, so this
/// pins that the gate stays OPEN — which is also what stops the sibling test
/// above from passing under a seam that simply closes the gate on every refusal.
///
/// Fixed-memory step S4 — [`LinkDropCause::NoTxSlot`] is the second cause that
/// leaves the gate open, for the same reason: a link with no buffer to give for
/// this frame at this moment (the lend-only profile's refusal of a send whose
/// slot pool is dry) refills its pool as frames are written, so the next send
/// finds a slot, and closing the gate on it would turn a dry pool into a dead
/// session. [`LinkDropCause::NoRoom`] is the third: a datagram the link had no
/// room for now is lost, and the link takes the next once it has room. The
/// causes run through the one body.
#[cfg(feature = "codec-push")]
#[test]
fn an_oversize_refusal_leaves_the_f2_send_gate_open() {
    use wz_session_core::link::LinkDropCause;

    for cause in [
        LinkDropCause::Oversize,
        LinkDropCause::NoTxSlot,
        LinkDropCause::NoRoom,
    ] {
        let (actions, driver) = crate::test_fixtures::refusing_actions(cause);

        for attempt in ["first", "second"] {
            actions
                .send_push_literal("demo/oversize", attempt.as_bytes(), true)
                .unwrap_or_else(|e| {
                    panic!("{cause:?}: a refusal that is not terminal must not close the send gate: {e:?}")
                });
        }
        assert_eq!(
            driver.offered_count(),
            2,
            "{cause:?}: both writes reached the driver — the gate never closed"
        );
    }
}

// ── R2543 — the Session handle is one shared Arc, and it can be held WEAKLY ──
//
// These grade the SPLIT itself (`Session` -> `Arc<SessionInner>`), which is the
// foundation `liveliness-token`'s last residual needs: wz's token holds a strong
// clone where upstream holds a `WeakSession`, and a weak reference needs an Arc
// to be weak TO. Before this split there was none — a `Session` was a value
// struct whose `clone` bumped each field's own Arc separately, and no `Weak` can
// point at that.
//
// ⛔ They do NOT claim the token stops keeping its session alive. It still does:
// converting the four handles that hold a strong clone is the next step, and a
// test asserting otherwise would pass for the wrong reason today.

#[test]
fn a_session_clone_shares_one_inner_rather_than_forking_it() {
    let (session, _driver) = build_session();
    assert_eq!(
        session.strong_count(),
        1,
        "a fresh session is held once — by itself"
    );
    let twin = session.clone();
    assert_eq!(
        session.strong_count(),
        2,
        "cloning a handle must SHARE the inner, not copy it: this is the whole \
         difference between the old value struct and the Arc handle, and it is \
         what makes a weak reference expressible at all"
    );
    drop(twin);
    assert_eq!(
        session.strong_count(),
        1,
        "dropping a clone releases its share and nothing else"
    );
}

#[test]
fn a_weak_session_upgrades_while_a_strong_handle_lives_and_not_after() {
    let (session, _driver) = build_session();
    let weak = session.downgrade();
    assert_eq!(
        session.strong_count(),
        1,
        "downgrading must not take a strong share — a handle that kept the \
         session alive is exactly the defect this exists to remove"
    );
    let upgraded = weak.upgrade().expect("the owner is still alive");
    assert_eq!(
        session.strong_count(),
        2,
        "an upgrade hands back a real strong handle for as long as it is held"
    );
    drop(upgraded);

    // The ONLY strong handle goes away. This is the arm that matters: without
    // it, `upgrade()` returning `Some` proves nothing, because a weak reference
    // that can never fail is indistinguishable from a strong clone.
    drop(session);
    assert!(
        weak.upgrade().is_none(),
        "once the last strong handle is dropped the weak one must answer None \
         — that is the signal a handle needs in order to stop acting for a node \
         that has gone"
    );
}

// ── R2702 §5.16 — a SESSION enforces its own egress ──
//
// The `access-acl` atom's residual has said for many rounds that wz "gates the
// whole engine behind a routing build while zenoh applies it to a client
// transport too". These two tests are the behavioural half of that clause
// closing, and the lane that runs them enables NO routing feature at all.

/// A deny rule installed on a session governs the messages that session
/// ORIGINATES — the client-transport enforcement wz could not express.
///
/// ANTI-VACUITY is the second half, not a courtesy: a chain that denied
/// everything would pass the first assertion alone, and so would a `publish`
/// that had stopped emitting for an unrelated reason. The ungoverned keyexpr
/// going out on the SAME session, under the SAME installed policy, is what
/// separates "the policy was consulted" from "nothing was sent".
#[cfg(feature = "access-acl")]
#[test]
fn session_egress_acl_denies_a_governed_keyexpr() {
    use crate::interceptor::{InterceptorConfig, InterceptorSink};
    use wz_access_control::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, Permission, SubjectSelector,
    };

    let (session, driver) = build_session();
    // The enforcer admits a message it cannot attribute (open-debt item 655), so
    // a fixture without a conformant peer zid would pass both assertions while
    // reaching no rule at all. A real handshake is what normally sets this.
    session
        .actions()
        .fact_remote_peer_zid(|slot| *slot = Some([0x5a; 16].into()));

    session.set_interceptors(
        InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                subject: SubjectSelector::Any,
                key_exprs: vec!["admin/**".to_owned()],
                messages: vec![AclMessage::Put],
                flow: AclFlow::Egress,
                permission: Permission::Deny,
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
                usernames: Vec::new(),
                cert_common_names: Vec::new(),
            }],
        })),
    );

    let opts = PublishOptions::put().with_locality(Locality::Remote);
    session
        .publish("admin/secret", b"x", opts.clone())
        .expect("a denied publish is consumed, not errored -- upstream's Mux shape");
    assert_eq!(
        driver.frame_count(),
        0,
        "the governed keyexpr must not reach the wire"
    );

    session
        .publish("demo/data", b"x", opts)
        .expect("an ungoverned publish still succeeds");
    assert_eq!(
        driver.frame_count(),
        1,
        "a keyexpr no rule names still goes out -- the chain was consulted, not \
         a blanket stop"
    );
}

/// The answer to a peer's Interest is asked of the same egress policy as the declaration it
/// repeats: a subscription whose declaration the policy denied is not announced when the peer
/// asks for the subscribers the session holds. Upstream asks its egress interceptor of every
/// message the face sends, an Interest's answer included; wz drained that answer below the
/// session's egress check, so a denied subscription reached the peer the first time a
/// publisher there asked for its subscribers (the C ABI publisher asks at declaration).
///
/// ANTI-VACUITY: the ungoverned subscription is answered under the same policy, and the
/// chain's `DeclareFinal` ends the Interest, so "nothing was answered" cannot pass.
#[cfg(all(feature = "access-acl", feature = "declare-subscriber"))]
#[test]
fn session_egress_acl_governs_the_answer_to_an_interest() {
    use crate::interceptor::{InterceptorConfig, InterceptorSink};
    use wz_access_control::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, Permission, SubjectSelector,
    };
    use wz_codecs::declare::DeclareOwnedVariant as Body;

    const INTEREST: u64 = 9;
    let (session, driver) = build_session();
    session
        .actions()
        .fact_remote_peer_zid(|slot| *slot = Some([0x5a; 16].into()));
    session.set_interceptors(
        InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                subject: SubjectSelector::Any,
                key_exprs: vec!["denied/**".to_owned()],
                messages: vec![AclMessage::DeclareSubscriber],
                flow: AclFlow::Egress,
                permission: Permission::Deny,
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
                usernames: Vec::new(),
                cert_common_names: Vec::new(),
            }],
        })),
    );
    let _denied = session
        .declare_subscriber("denied/x", SubscribeOptions::default(), |_| {})
        .expect("a denied declaration is consumed, not errored");
    let _free = session
        .declare_subscriber("allowed/x", SubscribeOptions::default(), |_| {})
        .expect("an ungoverned declaration is sent");

    let outcome = vec![wz_session_core::network_message::NetworkMessage::Interest(
        wz_session_core_test_support::interest_subscriber(
            INTEREST, "**", /*current=*/ true, /*future=*/ false,
            /*aggregate=*/ false,
        ),
    )];
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });

    let (mut declared, mut answered, mut finals) = (0, 0, 0);
    for idx in 0..driver.frame_count() {
        let bytes = driver.frame_bytes(idx);
        let Ok(wz_session_core::inbound::InboundFrame::Frame { payload, .. }) =
            wz_session_core::inbound::parse_inbound(&bytes)
        else {
            continue;
        };
        let Ok(messages) = wz_session_core::network_message::parse_frame_payload(&payload) else {
            continue;
        };
        for message in messages {
            let wz_session_core::network_message::NetworkMessage::Declare(declare) = message else {
                continue;
            };
            match (&declare.body, declare.interest_id.as_option().copied()) {
                (Body::CodecZenohDeclSubscriber(_), None) => declared += 1,
                (Body::CodecZenohDeclSubscriber(_), Some(INTEREST)) => answered += 1,
                (Body::CodecZenohDeclFinal(_), Some(INTEREST)) => finals += 1,
                _ => {}
            }
        }
    }
    assert_eq!(
        declared, 1,
        "the session's own declarations: the ungoverned one alone"
    );
    assert_eq!(
        answered, 1,
        "the interest's answer announced the subscription the policy denies"
    );
    assert_eq!(finals, 1, "the interest is still ended");
}

/// A liveliness query that the session's own egress chain refuses is ended for its asker, as
/// upstream's multiplexer ends a blocked interest (`zenoh/src/net/primitives/mux.rs` @
/// `send declare final to avoid timeout on blocked interest`): nothing leaves, the get is no
/// longer pending, and its final has fired so the stream the asker reads is over.
#[cfg(all(feature = "access-acl", feature = "liveliness-get"))]
#[test]
fn session_egress_acl_ends_a_liveliness_query_it_refuses() {
    use crate::interceptor::{InterceptorConfig, InterceptorSink};
    use wz_access_control::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, Permission, SubjectSelector,
    };

    let (session, driver) = build_session();
    mark_session_established(&session);
    session
        .actions()
        .fact_remote_peer_zid(|slot| *slot = Some([0x5a; 16].into()));
    session.set_interceptors(
        InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                subject: SubjectSelector::Any,
                key_exprs: vec!["**".to_owned()],
                messages: vec![AclMessage::LivelinessQuery],
                flow: AclFlow::Egress,
                permission: Permission::Deny,
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
                usernames: Vec::new(),
                cert_common_names: Vec::new(),
            }],
        })),
    );
    let ended = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = ended.clone();
    session
        .liveliness_get(
            "live/**",
            LivelinessGetOptions::default(),
            |_| {},
            move |_| seen.store(true, std::sync::atomic::Ordering::SeqCst),
        )
        .expect("a refused get is consumed, not errored");
    session.drain_deferred_fires();
    assert_eq!(driver.frame_count(), 0, "the refused interest left nothing");
    assert_eq!(
        session
            .observer()
            .lock()
            .unwrap()
            .face_ref()
            .liveliness_gets
            .len(),
        0,
        "and the get is no longer pending"
    );
    assert!(
        ended.load(std::sync::atomic::Ordering::SeqCst),
        "its final fired, so the asker does not wait out its timeout"
    );
}

/// An UNCONFIGURED session is byte-identical to one built before the egress
/// chain existed: the empty chain is access control disabled, and the fast path
/// returns before a context or a keyexpr resolution is built.
///
/// This is the control in the direction that matters for a deployment which
/// installs no policy at all — if this reds, the seam is not inert when it
/// should be, which is a worse defect than a missed denial.
#[cfg(feature = "access-acl")]
#[test]
fn session_egress_acl_is_inert_with_no_policy_installed() {
    let (session, driver) = build_session();
    session
        .actions()
        .fact_remote_peer_zid(|slot| *slot = Some([0x5a; 16].into()));

    let opts = PublishOptions::put().with_locality(Locality::Remote);
    session
        .publish("admin/secret", b"x", opts)
        .expect("no policy installed");
    assert_eq!(
        driver.frame_count(),
        1,
        "an empty chain admits -- zenoh's AclConfig.enabled = false"
    );
}

/// R2702 — the INGRESS half: a deny rule refuses the governed message, each
/// message judged as the receive's one walk judges a record, before the observer
/// fans it out.
///
/// ANTI-VACUITY, again as a pair: the ungoverned message SURVIVES the same
/// answer under the same policy, so an ingress that refused everything fails here.
#[cfg(feature = "access-acl")]
#[test]
fn session_ingress_acl_drops_a_governed_message_from_the_batch() {
    use crate::interceptor::InterceptorSink;

    let (session, _driver) = build_session();
    session
        .actions()
        .fact_remote_peer_zid(|slot| *slot = Some([0x5a; 16].into()));
    session.set_interceptors(acl_ingress_deny_admin());

    let outcome = admitted_by_ingress(&session, two_message_inbound_batch());

    let surviving = batch_keyexprs(&outcome);
    assert_eq!(
        surviving,
        vec!["demo/data".to_owned()],
        "the governed message is dropped and the ungoverned one survives"
    );
}

/// R2702 — an EGRESS rule does NOT govern ingress, which is what says the two
/// chains are two SLOTS rather than one shared with a label.
///
/// This is the discriminator for the design decision, not a restatement of the
/// test above: `build_chain` binds each ACL enforcer to its flow, so a session
/// that pointed its ingress decorator at the egress chain would drop the same
/// message here. Under the identical rule with `flow: Egress`, both messages
/// must survive.
#[cfg(feature = "access-acl")]
#[test]
fn session_ingress_acl_does_not_apply_an_egress_rule() {
    use crate::interceptor::{InterceptorConfig, InterceptorSink};
    use wz_access_control::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, Permission, SubjectSelector,
    };

    let (session, _driver) = build_session();
    session
        .actions()
        .fact_remote_peer_zid(|slot| *slot = Some([0x5a; 16].into()));
    session.set_interceptors(
        InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                subject: SubjectSelector::Any,
                key_exprs: vec!["admin/**".to_owned()],
                messages: vec![AclMessage::Put],
                // The ONE difference from the test above.
                flow: AclFlow::Egress,
                permission: Permission::Deny,
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
                usernames: Vec::new(),
                cert_common_names: Vec::new(),
            }],
        })),
    );

    let outcome = admitted_by_ingress(&session, two_message_inbound_batch());

    assert_eq!(
        batch_keyexprs(&outcome),
        vec!["admin/secret".to_owned(), "demo/data".to_owned()],
        "an egress-flow rule governs no inbound message"
    );
}

/// The ingress answer for one record the receive lends: a Put the ingress rule denies is handed
/// nowhere, and one no rule governs is handed as it is. Red on an answer that skips the chain
/// (`Session::admit_ingress_facts`'s ACL), which hands the denied Put too.
#[cfg(feature = "access-acl")]
#[test]
fn session_ingress_answers_drop_for_a_record_its_policy_denies() {
    use crate::interceptor::{InterceptorSink, JudgedFacts};
    use wz_session_core::driver_loop::Admission;
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core::push_build::build_push_literal;

    let (session, _driver) = build_session();
    session
        .actions()
        .fact_remote_peer_zid(|slot| *slot = Some([0x5a; 16].into()));
    session.set_interceptors(acl_ingress_deny_admin());

    let put = |key| NetworkMessage::Push(Box::new(build_push_literal(key, b"x").expect("build")));
    let denied = put("admin/secret");
    let allowed = put("demo/data");
    assert_eq!(
        session.admit_ingress_facts(&JudgedFacts::of_message(&denied, true)),
        Admission::Drop
    );
    assert_eq!(
        session.admit_ingress_facts(&JudgedFacts::of_message(&allowed, true)),
        Admission::Deliver
    );
}

/// A rule of the ingress QoS overwrite is answered as the QoS the record is handed with, and not
/// written into any message. Red on an answer that leaves the overwrite out
/// (`Session::admit_ingress_facts`'s `DeliverWith`), which hands the record as it came.
#[cfg(all(feature = "access-acl", feature = "access-qos-overwrite"))]
#[test]
fn session_ingress_answers_the_qos_its_overwrite_gives_a_record() {
    use crate::interceptor::qos_overwrite::{
        PriorityUpdate, QosFilter, QosOverwriteMessage, QosOverwriteRule, QosOverwrites,
    };
    use crate::interceptor::{InterceptorConfig, InterceptorFlow, InterceptorSink, JudgedFacts};
    use wz_session_core::driver_loop::Admission;
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core::push_build::build_push_literal;
    use wz_session_core::qos::{CongestionControl, Priority};

    let (session, _driver) = build_session();
    session
        .actions()
        .fact_remote_peer_zid(|slot| *slot = Some([0x5a; 16].into()));
    session.set_interceptors(InterceptorConfig::default().with_qos_overwrite(vec![
        QosOverwriteRule {
            zids: Vec::new(),
            interfaces: Vec::new(),
            link_protocols: Vec::new(),
            messages: vec![QosOverwriteMessage::Put],
            key_exprs: vec!["demo/**".to_owned()],
            overwrite: QosOverwrites {
                priority: Some(PriorityUpdate::Set(Priority::RealTime)),
                congestion_control: Some(CongestionControl::Block),
                express: Some(true),
            },
            flows: vec![InterceptorFlow::Ingress],
            filter: QosFilter::default(),
            payload_size: None,
        },
    ]));

    let put = NetworkMessage::Push(Box::new(
        build_push_literal("demo/data", b"x").expect("build"),
    ));
    let Admission::DeliverWith(qos) =
        session.admit_ingress_facts(&JudgedFacts::of_message(&put, true))
    else {
        panic!("a Put the rule governs is handed with the rule's QoS");
    };
    assert_eq!(qos.priority(), Priority::RealTime);
    assert_eq!(qos.congestion(), CongestionControl::Block);
    assert!(qos.is_express());
}

/// An INGRESS-flow deny on `admin/**` Put — the fixture the two ingress tests
/// differ from by exactly one field.
#[cfg(feature = "access-acl")]
fn acl_ingress_deny_admin() -> crate::interceptor::InterceptorConfig {
    use wz_access_control::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, Permission, SubjectSelector,
    };
    crate::interceptor::InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
        default_permission: Permission::Allow,
        rules: vec![AclRule {
            subject: SubjectSelector::Any,
            key_exprs: vec!["admin/**".to_owned()],
            messages: vec![AclMessage::Put],
            flow: AclFlow::Ingress,
            permission: Permission::Deny,
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
            usernames: Vec::new(),
            cert_common_names: Vec::new(),
        }],
    }))
}

/// One inbound frame's records: a governed and an ungoverned Put, in
/// that order, with LITERAL keyexprs so the batch needs no alias table.
#[cfg(feature = "access-acl")]
fn two_message_inbound_batch() -> Vec<wz_session_core::network_message::NetworkMessage> {
    let put = |ke: &str| {
        wz_session_core::network_message::NetworkMessage::Push(Box::new(
            wz_session_core::push_build::build_push_literal(ke, b"x")
                .expect("fixture Push is representable"),
        ))
    };
    vec![put("admin/secret"), put("demo/data")]
}

/// `messages`, the records of a reliable frame, with only those the session's ingress answers to
/// hand (`Session::admit_ingress_facts`), each judged as the receive's walk judges a record.
#[cfg(feature = "access-acl")]
fn admitted_by_ingress(
    session: &TokioSession,
    mut messages: Vec<wz_session_core::network_message::NetworkMessage>,
) -> Vec<wz_session_core::network_message::NetworkMessage> {
    messages.retain(|message| {
        session.admit_ingress_facts(&crate::interceptor::JudgedFacts::of_message(message, true))
            != wz_session_core::driver_loop::Admission::Drop
    });
    messages
}

/// The keyexprs still in a batch, in order — read through the SAME resolver the
/// enforcer uses, so the assertion cannot disagree with the verdict about which
/// message it is looking at.
#[cfg(feature = "access-acl")]
fn batch_keyexprs(messages: &[wz_session_core::network_message::NetworkMessage]) -> Vec<String> {
    let empty = hashbrown::HashMap::new();
    messages
        .iter()
        .map(|m| {
            crate::interceptor::keyexpr::resolve_governed_keyexpr(
                &crate::interceptor::JudgedFacts::of_message(m, true),
                &empty,
            )
            .expect("fixture keyexprs are literal")
        })
        .collect()
}

// ── R2703 §5.26 — a buffered subscription WAITS instead of dropping ──

/// The claim: with a consumer slower than the producer and a queue smaller than
/// the burst, EVERY sample still arrives, in order.
///
/// ANTI-VACUITY IS STRUCTURAL HERE, not a courtesy. If the queue never fills,
/// backpressure and drop-newest are indistinguishable — so the capacity is 2
/// against a burst of 5, and the reader does not start until every sample has
/// been staged. Under the old `try_send` shape the 3rd, 4th and 5th are lost;
/// under the drain's `send().await` the loop waits for the reader.
///
/// The ORDER assertion is not decoration either: a drain that emptied the stage
/// concurrently rather than sequentially could deliver all five out of order,
/// which for an event stream is a different kind of wrong answer.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push"
))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_buffered_subscription_waits_rather_than_dropping_the_newest_sample() {
    const CAPACITY: usize = 2;
    const BURST: usize = 5;

    let (session, _driver) = build_session();
    let (_subscriber, mut rx, _drain_stage) = session
        .declare_subscriber_buffered(
            "demo/**",
            SubscribeOptions::default(),
            CAPACITY,
            |sample: &wz_session_core::sink::SampleRef<'_>| sample.payload.to_vec(),
        )
        .expect("buffered subscriber declares");

    // Stage the whole burst BEFORE anything reads, so the queue is provably
    // over capacity when the drain starts.
    for i in 0..BURST {
        let outcome = vec![wz_session_core::network_message::NetworkMessage::Push(
            Box::new(
                wz_session_core::push_build::build_push_literal("demo/data", &[i as u8])
                    .expect("fixture Push is representable"),
            ),
        )];
        crate::session_glue::deliver_frame_at_for_test(&outcome, true, i as u64, |event| {
            session.dispatch_iteration_event(event)
        });
    }

    // A reader that lags the drain: it cannot take the whole burst at once, so
    // the drain must wait for it at least twice.
    //
    // ⚠ EVERY `recv` IS BOUNDED, and that is the difference between a control
    // and a hang. The sender lives as long as the subscription, so a dropped
    // sample never closes the channel — it just never arrives, and an unbounded
    // `recv().await` would wait for it forever. Measured: the first draft of
    // this test hung its own control instead of reddening it. The bound turns
    // "a sample was lost" into a FAILING assertion, which is what a control has
    // to be.
    let reader = tokio::spawn(async move {
        let mut got: Vec<Vec<u8>> = Vec::new();
        while got.len() < BURST {
            match tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv()).await {
                Ok(Some(item)) => got.push(item),
                // Channel closed, or nothing arrived within the bound: report
                // what was received and let the assertion below name the gap.
                Ok(None) | Err(_) => break,
            }
            tokio::task::yield_now().await;
        }
        got
    });

    session.drain_buffered().await;
    let got = reader.await.expect("reader task panicked");

    assert_eq!(
        got,
        (0..BURST).map(|i| vec![i as u8]).collect::<Vec<_>>(),
        "every staged sample must arrive, in order -- a queue of {CAPACITY} \
         against a burst of {BURST} is over capacity by construction, so this \
         reds the moment delivery drops instead of waiting"
    );
}

/// A frame from the peer holding one `Declare(DeclFinal)` for `interest_id`.
#[cfg(all(
    feature = "session-reconnect",
    feature = "codec-declare",
    feature = "declare-interest"
))]
fn peer_final_for(interest_id: u64) -> Vec<wz_session_core::network_message::NetworkMessage> {
    let declare = wz_codecs::declare::DeclareOwned {
        header: wz_codecs::wire_const::N_MID_DECLARE,
        interest_id: Some(interest_id).into(),
        extensions: Default::default(),
        body: wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclFinal(
            wz_codecs::lent::DeclFinal::default()
                .try_into_owned_in::<sce_forge_runtime::codec::Heap>()
                .expect("DeclFinal::default owns no borrowed data"),
        ),
    };
    vec![wz_session_core::network_message::NetworkMessage::Declare(
        Box::new(declare),
    )]
}

/// The session reads the finals its peer sends through the inbound dispatch: an interest it sent
/// is waited for until the final of that id is dispatched.
#[cfg(all(
    feature = "session-reconnect",
    feature = "codec-declare",
    feature = "declare-interest"
))]
#[test]
fn the_inbound_dispatch_ends_the_wait_for_an_interests_final() {
    let (session, _driver) = build_session();
    session
        .actions()
        .send_interest_liveliness_get(14, 0, Some("home/get"))
        .expect("liveliness get interest");
    assert!(!session.declarations_synced(), "the answer is owed");

    crate::session_glue::deliver_frame_for_test(&peer_final_for(14), |event| {
        session.dispatch_iteration_event(event)
    });
    assert!(session.declarations_synced(), "the final was dispatched");
}

/// `declarations-synced-event`: the `DeclareFinal` of the initial interest ends the peer's first
/// burst of declarations, and each listener, of whichever plane, is told once, in the dispatch that
/// carries it. Another interest's final, and a peer repeating its own, tell nobody; a listener that
/// was undeclared is told nothing; a new establishment is told again.
#[cfg(all(
    feature = "declarations-synced-event",
    feature = "session-reconnect",
    feature = "codec-declare",
    feature = "declare-interest",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "liveliness-token"
))]
#[test]
fn each_listener_is_told_once_when_the_peers_initial_declarations_are_final() {
    use std::sync::{Arc, Mutex};
    let (session, _driver) = build_session();
    let log = || Arc::new(Mutex::new(Vec::<DeclEvent>::new()));
    let (subscribers, queryables, tokens) = (log(), log(), log());
    let (s, q, t) = (subscribers.clone(), queryables.clone(), tokens.clone());
    let subscriber_listener = session
        .declare_remote_subscriber_listener(move |e| s.lock().unwrap().push(e))
        .unwrap();
    let queryable_listener = session
        .declare_remote_queryable_listener(move |e| q.lock().unwrap().push(e))
        .unwrap();
    let token_listener = session
        .declare_remote_token_listener(move |e| t.lock().unwrap().push(e))
        .unwrap();
    let told = |log: &Arc<Mutex<Vec<DeclEvent>>>| log.lock().unwrap().clone();

    // The final of some other interest is some other plane's answer.
    assert!(!session.peer_declarations_final());
    crate::session_glue::deliver_frame_for_test(&peer_final_for(5), |event| {
        session.dispatch_iteration_event(event)
    });
    assert!(!session.peer_declarations_final());
    for plane in [&subscribers, &queryables, &tokens] {
        assert!(
            told(plane).is_empty(),
            "a final of another interest tells nobody"
        );
    }

    // The initial interest's final tells each listener once, whichever plane it listens on.
    let initial = peer_final_for(wz_session_core::extbound::INITIAL_INTEREST_ID);
    crate::session_glue::deliver_frame_for_test(&initial, |event| {
        session.dispatch_iteration_event(event)
    });
    assert!(session.peer_declarations_final());
    for plane in [&subscribers, &queryables, &tokens] {
        assert_eq!(told(plane), [DeclEvent::Synced { peer: None }]);
    }

    // A peer that says it again has said nothing new.
    crate::session_glue::deliver_frame_for_test(&initial, |event| {
        session.dispatch_iteration_event(event)
    });
    for plane in [&subscribers, &queryables, &tokens] {
        assert_eq!(
            told(plane),
            [DeclEvent::Synced { peer: None }],
            "told once, not twice"
        );
    }

    // A listener undeclared before the next establishment is not told of it; the others are.
    assert!(queryable_listener.undeclare());
    session
        .observer()
        .lock()
        .unwrap()
        .flush_declarations_on_link_loss();
    assert!(!session.peer_declarations_final(), "the link was lost");
    crate::session_glue::deliver_frame_for_test(&initial, |event| {
        session.dispatch_iteration_event(event)
    });
    let synced = || DeclEvent::Synced { peer: None };
    assert_eq!(told(&subscribers), [synced(), synced()]);
    assert_eq!(told(&tokens), [synced(), synced()]);
    assert_eq!(told(&queryables), [synced()], "undeclared, so told no more");

    // Undeclaring removes the observer, not only silences it.
    assert!(subscriber_listener.undeclare());
    assert!(token_listener.undeclare());
    assert!(
        session
            .observer()
            .lock()
            .unwrap()
            .read_app(|app_half| app_half.declarations_final.is_empty()),
        "no observer is left behind"
    );
}

/// A listener declared after the peer finished is not told: it was not given what came before, so
/// the event would claim a completeness it does not have. It reads the fact instead.
#[cfg(all(
    feature = "declarations-synced-event",
    feature = "session-reconnect",
    feature = "codec-declare",
    feature = "declare-interest",
    feature = "declare-subscriber"
))]
#[test]
fn a_listener_declared_after_the_peer_finished_reads_the_fact_and_is_not_told() {
    use std::sync::{Arc, Mutex};
    let (session, _driver) = build_session();
    crate::session_glue::deliver_frame_for_test(
        &peer_final_for(wz_session_core::extbound::INITIAL_INTEREST_ID),
        |event| session.dispatch_iteration_event(event),
    );
    let seen = Arc::new(Mutex::new(Vec::<DeclEvent>::new()));
    let writer = seen.clone();
    let _listener = session
        .declare_remote_subscriber_listener(move |e| writer.lock().unwrap().push(e))
        .unwrap();
    assert!(session.peer_declarations_final(), "the fact is readable");
    assert!(
        seen.lock().unwrap().is_empty(),
        "and nothing was staged for it"
    );
}

/// Drive one declaration, its undeclaration and the peer's final through a session whose peer the
/// handshake has named, and return what a subscriber listener was told.
#[cfg(all(
    feature = "session-reconnect",
    feature = "codec-declare",
    feature = "declare-interest",
    feature = "declare-subscriber"
))]
fn told_by_a_named_peer(peer: &[u8]) -> Vec<DeclEvent> {
    use sce_forge_runtime::codec::Heap;
    use std::sync::{Arc, Mutex};
    use wz_codecs::declare::DeclareOwnedVariant;
    let (session, _driver) = build_session();
    session.actions().fact_remote_peer_zid(|slot| {
        *slot = Some(
            wz_session_core::session_zid::SessionZid::new(peer)
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    let seen = Arc::new(Mutex::new(Vec::<DeclEvent>::new()));
    let writer = seen.clone();
    let listener = session
        .declare_remote_subscriber_listener(move |e| writer.lock().unwrap().push(e))
        .unwrap();
    let dispatch = |body: &DeclareOwnedVariant<Heap>| {
        session
            .observer()
            .lock()
            .unwrap()
            .with_parts(|app_half, mut face_half| {
                app_half.remote_subscribers.dispatch_declare(
                    face_half.remote.subscribers_mut(),
                    body,
                    &hashbrown::HashMap::new(),
                )
            });
        session.drain_deferred_fires();
    };
    dispatch(&make_decl_subscriber(5, "home/temp"));
    dispatch(&make_undecl_subscriber(5));
    crate::session_glue::deliver_frame_for_test(
        &peer_final_for(wz_session_core::extbound::INITIAL_INTEREST_ID),
        |event| session.dispatch_iteration_event(event),
    );
    assert!(listener.undeclare());
    let told = seen.lock().unwrap().clone();
    told
}

/// `remote-declaration-watch`: every event names the peer the session held when it arrived, the
/// final of the initial interest included, and a peer that is another one on the next
/// establishment is named as that one.
#[cfg(all(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event",
    feature = "session-reconnect",
    feature = "codec-declare",
    feature = "declare-interest",
    feature = "declare-subscriber"
))]
#[test]
fn a_declaration_event_names_the_peer_that_was_connected_when_it_arrived() {
    let first = [0x11; 16];
    let told = told_by_a_named_peer(&first);
    assert_eq!(told.len(), 3, "declared, undeclared and synced: {told:?}");
    for event in &told {
        assert_eq!(event.peer(), Some(&first[..]), "{event:?}");
    }

    let second = [0x22; 16];
    for event in told_by_a_named_peer(&second) {
        assert_eq!(event.peer(), Some(&second[..]), "{event:?}");
    }
}

/// Without the capability the identity is read by nobody: the events are the same events, with
/// nothing to say about the peer, even though the session knows it.
#[cfg(all(
    not(feature = "remote-declaration-watch"),
    feature = "session-reconnect",
    feature = "codec-declare",
    feature = "declare-interest",
    feature = "declare-subscriber"
))]
#[test]
fn a_declaration_event_names_no_peer_in_a_build_without_the_capability() {
    let told = told_by_a_named_peer(&[0x11; 16]);
    assert!(!told.is_empty(), "the listener was told something");
    for event in &told {
        assert_eq!(event.peer(), None, "{event:?}");
    }
}

/// Stable is synced and unchanged for one interval: a session with nothing owed is stable, and one
/// whose answer never comes is not, within the time given.
#[cfg(all(
    feature = "session-reconnect",
    feature = "codec-declare",
    feature = "declare-interest"
))]
#[tokio::test]
async fn waiting_for_stable_declarations_ends_when_nothing_is_owed_and_fails_when_it_is() {
    let (session, _driver) = build_session();
    assert!(
        session
            .wait_declarations_stable(std::time::Duration::from_secs(5))
            .await,
        "nothing owed"
    );

    session
        .actions()
        .send_interest_liveliness_get(14, 0, Some("home/get"))
        .expect("liveliness get interest");
    assert!(
        !session
            .wait_declarations_stable(std::time::Duration::from_millis(50))
            .await,
        "the answer is owed and does not come in 50 ms"
    );
}

/// A declaration made while the wait runs restarts it: the state the first check saw is not the one
/// the peer must hold now, so the wait takes at least a second interval.
#[cfg(all(
    feature = "session-reconnect",
    feature = "codec-declare",
    feature = "declare-subscriber"
))]
#[tokio::test]
async fn a_declaration_made_during_the_wait_restarts_it() {
    // An interval of its own, long beside the timer's tick, so the declaration lands inside the
    // wait's first interval whatever the build's default.
    const INTERVAL_MS: usize = 100;
    let mut params = fixture_session_init_params();
    if params
        .limits
        .select_declaration_sync_interval_ms(INTERVAL_MS)
        .is_err()
    {
        // A build of one value refuses another: there is no other snapshot to hand.
        return;
    }
    let (session, _driver) = session_over(recording_actions_with_params(params));
    let interval = std::time::Duration::from_millis(INTERVAL_MS as u64);
    let started = std::time::Instant::now();
    let declare_midway = async {
        tokio::time::sleep(interval / 2).await;
        session
            .actions()
            .send_declare_subscriber(
                10,
                wz_session_core::named_key::NamedKey::literal("home/sub").expect("a key"),
            )
            .expect("declare subscriber");
    };
    let (stable, ()) = tokio::join!(
        session.wait_declarations_stable(std::time::Duration::from_secs(5)),
        declare_midway
    );
    assert!(stable, "the declarations settle once nothing changes");
    assert!(
        started.elapsed() >= interval * 2,
        "a change between the check and its confirmation restarts the wait"
    );
}

/// `DECLARATION_SYNC_INTERVAL_MS` stated in the session's snapshot is the step of the wait for
/// stable declarations: a session that owes nothing is stable only once a whole stated interval
/// has passed with nothing changed.
#[tokio::test]
async fn declaration_sync_interval_ms_stated_is_the_step_of_the_wait_for_stable_declarations() {
    let mut params = fixture_session_init_params();
    if params
        .limits
        .select_declaration_sync_interval_ms(300)
        .is_err()
    {
        // A build of one value refuses another: there is no other snapshot to hand.
        return;
    }
    let (actions, _driver) = recording_actions_with_params(params);
    let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
    let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
    let started = std::time::Instant::now();
    assert!(
        session
            .wait_declarations_stable(std::time::Duration::from_secs(5))
            .await,
        "nothing owed"
    );
    assert!(
        started.elapsed() >= std::time::Duration::from_millis(300),
        "the wait stepped by the stated interval"
    );
}

/// One inbound Push on `demo/data`, as the drive loop would dispatch it.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push"
))]
fn offload_inbound(
    payload: &[u8],
    meta: Option<&wz_session_core::metadata::PushMetadata>,
) -> Vec<wz_session_core::network_message::NetworkMessage> {
    let push = match meta {
        Some(meta) => {
            wz_session_core::push_build::build_push_literal_with_meta("demo/data", payload, meta)
        }
        None => wz_session_core::push_build::build_push_literal("demo/data", payload),
    }
    .expect("fixture Push is representable");
    vec![wz_session_core::network_message::NetworkMessage::Push(
        Box::new(push),
    )]
}

/// A callback that waits for a gate before it records, so a test decides when the consumer is slow.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push"
))]
struct OffloadGate {
    /// Callbacks that may finish before the gate shuts again, and whether it is open for good.
    state: std::sync::Mutex<(usize, bool)>,
    changed: std::sync::Condvar,
}

#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push"
))]
impl OffloadGate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: std::sync::Mutex::new((0, false)),
            changed: std::sync::Condvar::new(),
        })
    }

    fn wait(&self) {
        let mut state = self.state.lock().unwrap();
        loop {
            if state.1 {
                return;
            }
            if state.0 > 0 {
                state.0 -= 1;
                return;
            }
            state = self.changed.wait(state).unwrap();
        }
    }

    /// Let exactly `n` more callbacks finish.
    fn allow(&self, n: usize) {
        self.state.lock().unwrap().0 += n;
        self.changed.notify_all();
    }

    fn release(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }

    /// Opens the gate when the test ends, however it ends. A test whose assertion fails before
    /// its own `release` would otherwise leave the consumer waiting on a runtime thread for ever,
    /// and the test would HANG where it has to FAIL.
    fn release_on_exit(self: &Arc<Self>) -> OffloadGateRelease {
        OffloadGateRelease(self.clone())
    }
}

#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push"
))]
struct OffloadGateRelease(Arc<OffloadGate>);

#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push"
))]
impl Drop for OffloadGateRelease {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// The claim: an offloaded callback runs on a task of its own and not on the loop that dispatched
/// the sample, and a callback that WAITS does not hold the loop up, which a callback run inline
/// would. The control is the plain subscriber, whose callback runs on the dispatching thread: it is
/// what makes the thread comparison mean something.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push"
))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_offloaded_callback_runs_off_the_loop_and_does_not_hold_it_up() {
    let (session, _driver) = build_session();
    let dispatching = std::thread::current().id();

    // The control: inline, the callback is on the dispatching thread.
    let inline_thread = Arc::new(Mutex::new(None));
    let seen = inline_thread.clone();
    let _inline = session
        .declare_subscriber("demo/inline", SubscribeOptions::default(), move |_| {
            *seen.lock().unwrap() = Some(std::thread::current().id());
        })
        .expect("inline subscriber declares");
    let inline_push = vec![wz_session_core::network_message::NetworkMessage::Push(
        Box::new(
            wz_session_core::push_build::build_push_literal("demo/inline", b"x")
                .expect("fixture Push is representable"),
        ),
    )];
    crate::session_glue::deliver_frame_for_test(&inline_push, |event| {
        session.dispatch_iteration_event(event)
    });
    assert_eq!(
        *inline_thread.lock().unwrap(),
        Some(dispatching),
        "control: an inline callback runs on the thread that dispatched"
    );

    // The subject: a callback that waits for a gate, on another thread, in order.
    let gate = OffloadGate::new();
    let _release = gate.release_on_exit();
    type Delivered = Vec<(std::thread::ThreadId, Vec<u8>)>;
    let log: Arc<Mutex<Delivered>> = Arc::new(Mutex::new(Vec::new()));
    let (gate_cb, log_cb) = (gate.clone(), log.clone());
    let offloaded = session
        .declare_subscriber_offloaded("demo/**", SubscribeOptions::default(), move |sample| {
            gate_cb.wait();
            log_cb
                .lock()
                .unwrap()
                .push((std::thread::current().id(), sample.payload.to_vec()));
        })
        .expect("offloaded subscriber declares");
    for i in 0..3u8 {
        let outcome = offload_inbound(&[i], None);
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            session.dispatch_iteration_event(event)
        });
    }
    // Three samples were dispatched and the callback is still waiting: the loop was not held up.
    assert!(log.lock().unwrap().is_empty());
    assert_eq!(offloaded.stats().lane.queued_events, 3, "all three wait");

    gate.release();
    for _ in 0..200 {
        if log.lock().unwrap().len() == 3 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let log = log.lock().unwrap();
    assert_eq!(
        log.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>(),
        vec![vec![0u8], vec![1], vec![2]],
        "delivered in the order dispatched"
    );
    assert!(
        log.iter().all(|(thread, _)| *thread != dispatching),
        "the callback did not run on the dispatching thread"
    );
}

/// The claim: a full lane refuses, counts the refusal by reason, and says whether the sample
/// had been sent reliably. The consumer is held by a gate, so the lane is provably full: its head
/// is taken but not complete, and holds its slot.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push"
))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_lane_refuses_counts_by_reason_and_by_how_the_sample_was_sent() {
    let events = wz_session_core::caps::DELIVERY_LANE_EVENTS;
    let (session, _driver) = build_session();
    let gate = OffloadGate::new();
    let _release = gate.release_on_exit();
    let delivered = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let (gate_cb, delivered_cb) = (gate.clone(), delivered.clone());
    let offloaded = session
        .declare_subscriber_offloaded(
            "demo/**",
            SubscribeOptions::default()
                .with_overload(wz_session_core::policy::SubscriberOverload::Reject),
            move |sample| {
                gate_cb.wait();
                delivered_cb.lock().unwrap().push(sample.payload.to_vec());
            },
        )
        .expect("offloaded subscriber declares");

    for i in 0..events {
        let outcome = offload_inbound(&[(i % 250) as u8], None);
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            session.dispatch_iteration_event(event)
        });
    }
    let full = offloaded.stats();
    assert_eq!(full.lane.queued_events, events);
    assert_eq!(full.lane.refused.total, 0);

    // Past the bound: three sent reliably, two sent best-effort.
    for reliable in [true, true, true, false, false] {
        let outcome = offload_inbound(b"late", None);
        crate::session_glue::deliver_frame_at_for_test(&outcome, reliable, 0, |event| {
            session.dispatch_iteration_event(event)
        });
    }
    let refused = offloaded.stats();
    assert_eq!(refused.lane.refused.events_full, 5);
    assert_eq!(refused.lane.refused.total, 5);
    assert_eq!(refused.dropped_reliable, 3, "lost although sent reliably");
    assert_eq!(refused.dropped_best_effort, 2, "lost as best-effort allows");
    assert_eq!(
        refused.lane.queued_events, events,
        "a refusal took no slot and nothing was taken from what waits"
    );

    // What was admitted is delivered, in order, and what was refused is not.
    gate.release();
    for _ in 0..300 {
        if delivered.lock().unwrap().len() == events {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let delivered = delivered.lock().unwrap();
    assert_eq!(delivered.len(), events);
    assert!(delivered
        .iter()
        .enumerate()
        .all(|(i, payload)| payload == &vec![(i % 250) as u8]));
    assert!(!delivered.iter().any(|payload| payload == b"late"));
}

/// The claim: under `keep-latest` a full lane never refuses and never holds the session, the
/// newest queued samples are taken out for the one that arrives, each is counted by how it was
/// sent, and the sample that arrived last is delivered. The consumer is held by a gate, so the lane
/// is provably full; the head is never touched, whether or not the consumer has begun on it.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push"
))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn under_keep_latest_a_full_lane_loses_the_newest_queued_and_delivers_the_last() {
    let events = wz_session_core::caps::DELIVERY_LANE_EVENTS;
    let (session, _driver) = build_session();
    let gate = OffloadGate::new();
    let _release = gate.release_on_exit();
    let delivered = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let (gate_cb, delivered_cb) = (gate.clone(), delivered.clone());
    let offloaded = session
        .declare_subscriber_offloaded(
            "demo/**",
            SubscribeOptions::default()
                .with_overload(wz_session_core::policy::SubscriberOverload::KeepLatest),
            move |sample| {
                gate_cb.wait();
                delivered_cb.lock().unwrap().push(sample.payload.to_vec());
            },
        )
        .expect("offloaded subscriber declares");

    for i in 0..events {
        let outcome = offload_inbound(&[(i % 250) as u8], None);
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            session.dispatch_iteration_event(event)
        });
    }
    assert_eq!(offloaded.stats().lane.queued_events, events);

    // Past the bound: one sent reliably, two best-effort. Each takes out the newest queued sample
    // and is admitted in its place, so the lane stays full and the last to arrive is the last queued.
    for (payload, reliable) in [(b"L1", true), (b"L2", false), (b"L3", false)] {
        let outcome = offload_inbound(payload, None);
        crate::session_glue::deliver_frame_at_for_test(&outcome, reliable, 0, |event| {
            session.dispatch_iteration_event(event)
        });
    }
    let stats = offloaded.stats();
    assert_eq!(stats.lane.refused.total, 0, "nothing is refused");
    assert_eq!(stats.held, 0, "nothing is held: the session is not slowed");
    assert_eq!(stats.lane.evicted, 3);
    assert_eq!(
        stats.dropped_reliable, 2,
        "the last of the first fill, and L1, both sent reliably"
    );
    assert_eq!(stats.dropped_best_effort, 1, "L2");
    assert_eq!(stats.lane.queued_events, events, "the lane is still full");

    gate.release();
    for _ in 0..300 {
        if delivered.lock().unwrap().len() == events {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let delivered = delivered.lock().unwrap();
    let mut expected: Vec<Vec<u8>> = (0..events - 1).map(|i| vec![(i % 250) as u8]).collect();
    expected.push(b"L3".to_vec());
    assert_eq!(
        *delivered, expected,
        "the older samples in order, then the last to arrive"
    );
}

/// The claim: the byte bound refuses a sample that does not fit, by its own reason, and takes
/// nothing for it. Under BOTH answers: a sample longer than the whole area would wait for room
/// that can never come, so `block` refuses it too instead of holding the session for ever.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push"
))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sample_larger_than_the_byte_area_is_refused_by_the_byte_bound_under_either_answer() {
    use wz_session_core::policy::SubscriberOverload;
    for overload in [
        SubscriberOverload::Block,
        SubscriberOverload::Reject,
        SubscriberOverload::KeepLatest,
    ] {
        let (session, _driver) = build_session();
        let offloaded = session
            .declare_subscriber_offloaded(
                "demo/**",
                SubscribeOptions::default().with_overload(overload),
                |_| {},
            )
            .expect("offloaded subscriber declares");
        let big = vec![7u8; wz_session_core::caps::DELIVERY_LANE_BYTES + 1];
        let outcome = offload_inbound(&big, None);
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            session.dispatch_iteration_event(event)
        });
        let stats = offloaded.stats();
        assert_eq!(stats.lane.refused.bytes_full, 1, "{overload:?}");
        assert_eq!(stats.dropped_reliable, 1, "{overload:?}");
        assert_eq!(stats.held, 0, "{overload:?}: it is not held, it never fits");
        assert_eq!(
            stats.lane.pending_bytes, 0,
            "{overload:?}: a refused sample charged nothing"
        );
    }
}

/// The claim: under `block` a full lane HOLDS the sample instead of refusing it, nothing is lost, and
/// the drain the loop awaits admits the held samples in the order they arrived once the consumer
/// has made room. The gate keeps the consumer slow, so the lane is provably full; the drain is
/// provably waiting (it does not finish while the gate is shut) and provably finishes after.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push"
))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn under_block_a_full_lane_holds_and_the_drain_admits_in_order_when_room_comes() {
    use wz_session_core::policy::SubscriberOverload;
    let events = wz_session_core::caps::DELIVERY_LANE_EVENTS;
    let extra = 5usize;
    let (session, _driver) = build_session();
    let gate = OffloadGate::new();
    let _release = gate.release_on_exit();
    let delivered = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let (gate_cb, delivered_cb) = (gate.clone(), delivered.clone());
    let offloaded = session
        .declare_subscriber_offloaded(
            "demo/**",
            SubscribeOptions::default().with_overload(SubscriberOverload::Block),
            move |sample| {
                gate_cb.wait();
                delivered_cb.lock().unwrap().push(sample.payload.to_vec());
            },
        )
        .expect("offloaded subscriber declares");

    for i in 0..events + extra {
        let outcome = offload_inbound(&[(i % 250) as u8], None);
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            session.dispatch_iteration_event(event)
        });
    }
    let held = offloaded.stats();
    assert_eq!(held.lane.queued_events, events, "the lane is full");
    assert_eq!(held.held, extra, "the rest waits outside it");
    assert_eq!(held.lane.refused.total, 0, "waiting is not refusing");
    assert_eq!(held.dropped_reliable + held.dropped_best_effort, 0);

    // The drain waits for room, and a drain that waits holds up only the loop that awaits it.
    assert!(
        tokio::time::timeout(
            std::time::Duration::from_millis(150),
            session.drain_buffered()
        )
        .await
        .is_err(),
        "the drain does not finish while the consumer is held"
    );
    assert_eq!(offloaded.stats().held, extra, "and it admitted nothing");

    // A sample that arrives while others are held waits behind them even if the lane has room for
    // it at that moment: it must not overtake. Exactly one callback is let finish, which frees one
    // slot, and then a late sample arrives while the lane has that room and the drain has not run.
    gate.allow(1);
    for _ in 0..300 {
        if offloaded.stats().lane.queued_events < events {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(
        offloaded.stats().lane.queued_events < events,
        "a slot was freed"
    );
    let late = [201u8];
    let outcome = offload_inbound(&late, None);
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });
    assert_eq!(
        offloaded.stats().held,
        extra + 1,
        "a late sample waits behind the held ones and does not take the slot that was freed"
    );

    gate.release();
    tokio::time::timeout(std::time::Duration::from_secs(10), session.drain_buffered())
        .await
        .expect("the drain finishes once the consumer makes room");
    let total = events + extra + 1;
    for _ in 0..300 {
        if delivered.lock().unwrap().len() == total {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let delivered = delivered.lock().unwrap();
    assert_eq!(delivered.len(), total, "nothing was lost");
    let mut expected: Vec<Vec<u8>> = (0..events + extra).map(|i| vec![(i % 250) as u8]).collect();
    expected.push(late.to_vec());
    assert_eq!(
        *delivered, expected,
        "in the order they arrived: the held ones behind the ones that were in the lane, and the \
         late sample behind the held ones although the lane had room for it first"
    );
    let end = offloaded.stats();
    assert_eq!(end.held, 0);
    assert_eq!(end.lane.refused.total, 0);
}

/// The default answer is the `subscriber-overload` value of the session's snapshot, whatever the
/// build's is, and a declaration can say its own.
#[cfg(feature = "transport-unicast")]
#[test]
fn a_subscription_takes_the_overload_answer_of_the_session_unless_it_says_its_own() {
    use wz_session_core::policy::SubscriberOverload;
    const ALL: [SubscriberOverload; 3] = [
        SubscriberOverload::Block,
        SubscriberOverload::Reject,
        SubscriberOverload::KeepLatest,
    ];
    assert_eq!(SubscribeOptions::default().overload(), None);
    for value in ALL {
        let mut policy = wz_runtime_tokio_test_support::fixture_policy();
        if policy.select_subscriber_overload(value).is_err() {
            continue;
        }
        assert_eq!(SubscribeOptions::default().overload_by(&policy), value);
        for own in ALL {
            let options = SubscribeOptions::default().with_overload(own);
            assert_eq!(options.overload(), Some(own));
            assert_eq!(options.overload_by(&policy), own);
        }
    }
}

/// The claim: what the callback sees is what an inline callback sees. The attachment, the
/// timestamp, the encoding (id and schema), the source and the QoS cross the lane with the bytes.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push",
    feature = "pubsub-attachment",
    feature = "pubsub-timestamp",
    feature = "pubsub-encoding",
    feature = "pubsub-source-info",
    feature = "pubsub-qos"
))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_offloaded_callback_sees_what_the_inline_one_sees() {
    use wz_session_core::sample::{EncodingHint, QosLevel, SourceInfo, TimestampHint};
    let stamp = TimestampHint::new(0x1234_5678_9abc_def0, &[1, 2, 3, 4]).unwrap();
    let encoded = EncodingHint {
        packed_id: 0x2d,
        schema: Some(b"text/plain".to_vec()),
    };
    let meta = wz_session_core::metadata::PushMetadata {
        timestamp: Some(&stamp),
        encoding: Some(encoded.view()),
        source_info: Some(SourceInfo::new(&[9, 8, 7], 11, 12)),
        attachment: Some(b"attached"),
        qos: Some(QosLevel::from_raw(0x05)),
        #[cfg(feature = "pubsub-ts-stack")]
        ts_stack: None,
    };
    type Seen = (
        String,
        Vec<u8>,
        Option<Vec<u8>>,
        Option<(u64, Vec<u8>)>,
        Option<(u32, Option<Vec<u8>>)>,
        Option<SourceInfo>,
        Option<QosLevel>,
    );
    let see = |sample: &wz_session_core::sink::SampleRef<'_>| -> Seen {
        (
            sample.keyexpr.to_string(),
            sample.payload.to_vec(),
            sample.attachment.map(<[u8]>::to_vec),
            sample.timestamp.map(|(t, z)| (t, z.to_vec())),
            sample
                .encoding
                .map(|(id, schema)| (id, schema.map(<[u8]>::to_vec))),
            sample
                .source_info
                .map(wz_session_core::sample::SourceRef::to_info),
            sample.qos,
        )
    };
    let (session, _driver) = build_session();
    let inline_seen: Arc<Mutex<Option<Seen>>> = Arc::new(Mutex::new(None));
    let offloaded_seen: Arc<Mutex<Option<Seen>>> = Arc::new(Mutex::new(None));
    let (inline_cb, offloaded_cb) = (inline_seen.clone(), offloaded_seen.clone());
    let _inline = session
        .declare_subscriber("demo/**", SubscribeOptions::default(), move |sample| {
            *inline_cb.lock().unwrap() = Some(see(sample));
        })
        .expect("inline declares");
    let _offloaded = session
        .declare_subscriber_offloaded("demo/**", SubscribeOptions::default(), move |sample| {
            *offloaded_cb.lock().unwrap() = Some(see(sample));
        })
        .expect("offloaded declares");
    let outcome = offload_inbound(b"payload", Some(&meta));
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });
    for _ in 0..200 {
        if offloaded_seen.lock().unwrap().is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let inline = inline_seen.lock().unwrap().clone().expect("inline saw it");
    let offloaded = offloaded_seen
        .lock()
        .unwrap()
        .clone()
        .expect("offloaded saw it");
    assert_eq!(offloaded, inline);
    assert_eq!(inline.2.as_deref(), Some(&b"attached"[..]), "not vacuous");
    assert_eq!(inline.4, Some((0x2d, Some(b"text/plain".to_vec()))));
}

/// Dropping the handle undeclares the subscription: nothing is delivered after it, and a sample
/// that waits when it is dropped is not delivered either.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push"
))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_an_offloaded_subscriber_stops_its_deliveries() {
    let (session, _driver) = build_session();
    let gate = OffloadGate::new();
    let _release = gate.release_on_exit();
    let count = Arc::new(AtomicUsize::new(0));
    let (gate_cb, count_cb) = (gate.clone(), count.clone());
    let offloaded = session
        .declare_subscriber_offloaded("demo/**", SubscribeOptions::default(), move |_| {
            gate_cb.wait();
            count_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("offloaded subscriber declares");
    for _ in 0..3 {
        let outcome = offload_inbound(b"x", None);
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            session.dispatch_iteration_event(event)
        });
    }
    drop(offloaded);
    gate.release();
    // The sample being run when the handle dropped finishes; the two that waited behind it, and
    // anything dispatched now, are not delivered.
    let outcome = offload_inbound(b"after", None);
    crate::session_glue::deliver_frame_for_test(&outcome, |event| {
        session.dispatch_iteration_event(event)
    });
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    assert!(
        count.load(Ordering::SeqCst) <= 1,
        "nothing waiting behind the running sample, and nothing after the drop, was delivered"
    );
}

/// A call made off a runtime has no task to run the consumer on, and says so rather than
/// declaring a subscription nothing will ever deliver on.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "pubsub-put",
    feature = "codec-push"
))]
#[test]
fn declaring_an_offloaded_subscriber_off_a_runtime_is_refused() {
    let (session, _driver) = build_session();
    let refused = session
        .declare_subscriber_offloaded("demo/**", SubscribeOptions::default(), |_| {})
        .err();
    assert_eq!(refused, Some(OffloadError::NoRuntime));
}

/// A session's node clock stamps by the `clock-quality-stamping` value of the snapshot in its
/// params, as the session is made and as a host rebuilds the clock from its own map: no reference
/// is reported for the clock, so it withholds the stamp of data exactly when the value is
/// `trusted-only`.
#[cfg(feature = "time-hlc")]
#[test]
fn a_sessions_clock_stamps_by_the_clock_quality_of_its_snapshot() {
    use crate::node_clock::{DataStamp, TimestampingEnabled};
    use wz_session_core::policy::ClockQualityStamping;
    let mut opened = 0;
    for value in [
        ClockQualityStamping::Always,
        ClockQualityStamping::TrustedOnly,
    ] {
        let mut params = fixture_session_init_params();
        if params.policy.select_clock_quality_stamping(value).is_err() {
            continue;
        }
        // A router holds a clock under the shipped map.
        params.whatami = wz_codecs::whatami::WhatAmI::Router;
        let (actions, _driver) = recording_actions_with_params(params);
        let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
        let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
        let trusted_only = value == ClockQualityStamping::TrustedOnly;
        assert!(session.node_hlc().is_stamping(), "{}", value.id());
        assert_eq!(
            session.node_hlc().data_stamp() == DataStamp::Withheld,
            trusted_only,
            "made: {}",
            value.id()
        );
        let session = session.with_timestamping(
            TimestampingEnabled::all(true),
            &wz_session_core::limits::RuntimeLimits::BUILD,
        );
        assert_eq!(
            session.node_hlc().data_stamp() == DataStamp::Withheld,
            trusted_only,
            "rebuilt: {}",
            value.id()
        );
        opened += 1;
    }
    assert!(opened >= 1, "the build's domain holds at least its default");
}

/// A session's clock rebuilt by a host runs with the `CLOCK_MAX_FORWARD_STEP_MS` of the runtime
/// limits the host hands it: the build's bound with nothing stated, and the stated one otherwise.
#[cfg(feature = "time-hlc")]
#[test]
fn a_sessions_clock_rebuilt_by_a_host_is_bounded_by_the_runtime_limits_it_is_handed() {
    use crate::node_clock::TimestampingEnabled;
    use wz_session_core::limits::RuntimeLimits;
    if std::env::var_os("UHLC_MAX_DELTA_MS").is_some() {
        // The variable is selected over the snapshot, which the node clock's own tests hold.
        return;
    }
    let bound = |limits: &RuntimeLimits| {
        let (session, _driver) = build_session();
        let session = session.with_timestamping(TimestampingEnabled::all(true), limits);
        session.node_hlc().max_delta_word()
    };
    let word = |ms: usize| {
        wz_session_core::ntp64::Ntp64::from_duration(core::time::Duration::from_millis(ms as u64))
            .as_word()
    };
    let build = wz_session_core::caps::CLOCK_MAX_FORWARD_STEP_MS;
    assert_eq!(bound(&RuntimeLimits::defaults()), Some(word(build)));
    let value = if build == 20 { 30 } else { 20 };
    let mut limits = RuntimeLimits::defaults();
    if limits.select_clock_max_forward_step_ms(value).is_err() {
        // A build that keeps the build's value alone refuses the statement itself.
        return;
    }
    assert_eq!(bound(&limits), Some(word(value)));
}

/// On a time base the program supplies, the wait for stable declarations runs on the program's
/// time: an answer that is owed and never comes holds a wait of 50 ms for as long as that time
/// stands still, however long the wall clock runs, and the wait gives up once the program's time
/// passes its bound and the program says so. On the wall clock the first half ends in 50 ms.
#[cfg(all(
    feature = "program-time",
    feature = "session-reconnect",
    feature = "codec-declare",
    feature = "declare-interest"
))]
#[tokio::test]
async fn a_stable_declarations_wait_on_program_time_ends_only_when_that_time_passes() {
    use std::sync::atomic::AtomicU64;
    use wz_node_time::time_base::{ProgramTime, TimeBaseHold};

    struct SetTime(Arc<AtomicU64>);
    impl ProgramTime for SetTime {
        fn now_ns(&self) -> u64 {
            self.0.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    let now = Arc::new(AtomicU64::new(0));
    let hold = TimeBaseHold::new(
        Box::leak(Box::new(wz_node_time::time_base::TimeBaseStorage::new())),
        Box::new(SetTime(now.clone())),
    )
    .expect("a storage of its own");
    // SAFETY: the test's runtime runs every task on its thread, and `hold` is dropped last, after
    // every copy of the clock was read.
    let clock = TokioTime::on_time_base(unsafe { hold.time() });
    // The actions on the same clock, so the owed answer's own stall bound stands still too.
    let actions = crate::session_glue::new_session_actions(
        crate::test_fixtures::recording_driver(),
        fixture_session_init_params(),
        clock,
    )
    .expect("the heap has room");
    // The interest is a data send, which a session lets through only once established.
    actions.enter_established();
    let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
    let session = TokioSession::new(actions, observer, Arc::new(clock));
    session
        .actions()
        .send_interest_liveliness_get(14, 0, Some("home/get"))
        .expect("liveliness get interest");

    let wait = session.wait_declarations_stable(std::time::Duration::from_millis(50));
    tokio::pin!(wait);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(1_500), &mut wait)
            .await
            .is_err(),
        "the wall clock ended a wait of the program's time"
    );
    now.fetch_add(60_000_000, std::sync::atomic::Ordering::SeqCst);
    hold.advanced();
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(5), &mut wait).await,
        Ok(false),
        "the owed answer does not come within the program's 50 ms"
    );
}

/// What a get's callbacks were handed by the sweep that ended it: each reply as its kind and
/// payload, and how many finals.
#[cfg(any(
    all(feature = "query-get", feature = "query-timeout"),
    feature = "liveliness-get"
))]
type DeadlineSeen = (
    Arc<std::sync::Mutex<Vec<(wz_session_core::reply_sink::ReplyKind, Vec<u8>)>>>,
    Arc<AtomicUsize>,
);

/// The replies a get told as `told` is handed for its deadline.
#[cfg(any(
    all(feature = "query-get", feature = "query-timeout"),
    feature = "liveliness-get"
))]
fn deadline_replies(
    told: wz_session_core::reply_sink::DeadlineTold,
) -> Vec<(wz_session_core::reply_sink::ReplyKind, Vec<u8>)> {
    match told {
        wz_session_core::reply_sink::DeadlineTold::Reply => {
            vec![(
                wz_session_core::reply_sink::ReplyKind::Err,
                b"Timeout".to_vec(),
            )]
        }
        wz_session_core::reply_sink::DeadlineTold::Silent => Vec::new(),
    }
}

/// A query tells its deadline as its options say: zenoh's timeout reply and then its final, or its
/// final alone, the way a zenoh-pico get ends at its deadline. Swept as of the deadline the session
/// reports, on its own clock's scale, and of the instant before it, so the verdict reads no wall
/// clock. Turned red by the query's deferred sink made without the options' `DeadlineTold`, or by
/// `BoxedReplySink::on_timeout` not reading it.
#[cfg(all(feature = "query-get", feature = "query-timeout"))]
#[test]
fn a_query_tells_its_deadline_as_its_options_say() {
    use wz_session_core::reply_sink::{DeadlineTold, ReplyRef};
    for told in [DeadlineTold::Reply, DeadlineTold::Silent] {
        let (session, _driver) = build_session();
        let (replies, finals): DeadlineSeen = (
            Arc::new(std::sync::Mutex::new(Vec::new())),
            Arc::new(AtomicUsize::new(0)),
        );
        let seen = Arc::clone(&replies);
        let ended = Arc::clone(&finals);
        session
            .query(
                "home/temp",
                QueryOptions::get()
                    .with_allowed_destination(Locality::Remote)
                    .with_timeout_ms(60_000)
                    .with_deadline_told(told),
                move |reply: &ReplyRef<'_>| {
                    let reply = (reply.kind, reply.payload.to_vec());
                    seen.lock().unwrap().push(reply);
                },
                move |_| {
                    ended.fetch_add(1, Ordering::SeqCst);
                },
            )
            .expect("query-get feature is ON in this test build");
        let due = session
            .next_reply_deadline_ms()
            .expect("the query waits on its deadline");
        assert_eq!(session.sweep_expired_queries_at(due - 1), 0, "{told:?}");
        assert!(replies.lock().unwrap().is_empty(), "{told:?}: none before");
        assert_eq!(
            finals.load(Ordering::SeqCst),
            0,
            "{told:?}: no final before"
        );
        assert_eq!(session.sweep_expired_queries_at(due), 1, "{told:?}");
        assert_eq!(*replies.lock().unwrap(), deadline_replies(told), "{told:?}");
        assert_eq!(finals.load(Ordering::SeqCst), 1, "{told:?}: one final");
    }
}

/// A get that asks for the latest reply of each key hands what it held when its deadline ends it
/// as the session's `held-replies-at-deadline` policy says: `deliver` hands the held reply ahead
/// of the timeout, `discard` lets it go unread. The reply held is the session's own queryable's,
/// and the deadline is the wire leg's, whose final never comes. Red on a query sink built over
/// the build's value. Which values the build's domain holds is the generated domain's, made of
/// the words the build states, so a value outside it must be refused, the snapshot keeping what it
/// held, and the session is judged on that; a value inside must be selected and held. The default
/// build holds `deliver` alone; the leg that allows `discard` runs both.
#[cfg(all(
    feature = "query-get",
    feature = "query-timeout",
    feature = "query-queryable",
    feature = "query-consolidation"
))]
#[test]
fn a_latest_query_hands_what_it_held_at_its_deadline_as_the_sessions_policy_says() {
    use wz_session_core::policy::HeldRepliesAtDeadline;
    use wz_session_core::policy_binding::PolicyValue;
    use wz_session_core::reply_sink::{DeadlineTold, ReplyRef};
    for value in [
        HeldRepliesAtDeadline::Deliver,
        HeldRepliesAtDeadline::Discard,
    ] {
        let in_domain = <HeldRepliesAtDeadline as PolicyValue>::DOMAIN.contains(value);
        let mut params = fixture_session_init_params();
        let before = params.policy.held_replies_at_deadline();
        let selected = params.policy.select_held_replies_at_deadline(value);
        let held = params.policy.held_replies_at_deadline();
        if in_domain {
            assert!(selected.is_ok(), "{value:?} is in the build's domain");
            assert_eq!(held, value, "the snapshot holds what was selected");
        } else {
            assert!(selected.is_err(), "{value:?} is outside the build's domain");
            assert_eq!(
                held, before,
                "a refused value leaves the snapshot as it was"
            );
        }
        let told = match held {
            HeldRepliesAtDeadline::Deliver => vec![
                (ReplyKind::Put, b"22.5".to_vec()),
                (ReplyKind::Err, b"Timeout".to_vec()),
            ],
            HeldRepliesAtDeadline::Discard => vec![(ReplyKind::Err, b"Timeout".to_vec())],
        };
        let (actions, _driver) = recording_actions_with_params(params);
        let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
        let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
        session.observer().lock().unwrap().with_app(|app_half| {
            app_half
                .queryables
                .register("home/temp", |_q, responder| {
                    let _ = responder.send(AnswerParts::put(b"22.5"));
                })
                .expect("no quota is stated on this table")
        });
        let (replies, finals): DeadlineSeen = (
            Arc::new(std::sync::Mutex::new(Vec::new())),
            Arc::new(AtomicUsize::new(0)),
        );
        let seen = Arc::clone(&replies);
        let ended = Arc::clone(&finals);
        session
            .query(
                "home/temp",
                QueryOptions::get()
                    .with_consolidation(ConsolidationMode::Latest)
                    .with_timeout_ms(60_000)
                    .with_deadline_told(DeadlineTold::Reply),
                move |reply: &ReplyRef<'_>| {
                    let reply = (reply.kind, reply.payload.to_vec());
                    seen.lock().unwrap().push(reply);
                },
                move |_| {
                    ended.fetch_add(1, Ordering::SeqCst);
                },
            )
            .expect("query-get feature is ON in this test build");
        session.drain_deferred_fires();
        assert!(replies.lock().unwrap().is_empty(), "{value:?}: held");
        let due = session
            .next_reply_deadline_ms()
            .expect("the query waits on its wire leg's deadline");
        assert_eq!(session.sweep_expired_queries_at(due), 1, "{value:?}");
        assert_eq!(*replies.lock().unwrap(), told, "{value:?}");
        assert_eq!(finals.load(Ordering::SeqCst), 1, "{value:?}: one final");
    }
}

/// A liveliness get tells its deadline as its options say, as a query does, swept as of its
/// deadline as the query is. Turned red by the snapshot's deferred sink made without the options'
/// `deadline_told`.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_liveliness_get_tells_its_deadline_as_its_options_say() {
    use wz_session_core::reply_sink::{DeadlineTold, ReplyRef};
    for told in [DeadlineTold::Reply, DeadlineTold::Silent] {
        let (session, _driver) = build_session();
        mark_session_established(&session);
        let (replies, finals): DeadlineSeen = (
            Arc::new(std::sync::Mutex::new(Vec::new())),
            Arc::new(AtomicUsize::new(0)),
        );
        let seen = Arc::clone(&replies);
        let ended = Arc::clone(&finals);
        session
            .liveliness_get(
                "live/**",
                LivelinessGetOptions::default()
                    .with_timeout_ms(60_000)
                    .with_deadline_told(told),
                move |reply: &ReplyRef<'_>| {
                    let reply = (reply.kind, reply.payload.to_vec());
                    seen.lock().unwrap().push(reply);
                },
                move |_| {
                    ended.fetch_add(1, Ordering::SeqCst);
                },
            )
            .expect("an established session registers the get");
        let due = session
            .next_liveliness_get_deadline_ms()
            .expect("the snapshot waits on its deadline");
        assert_eq!(
            session.sweep_expired_liveliness_gets_at(due - 1),
            0,
            "{told:?}"
        );
        assert!(replies.lock().unwrap().is_empty(), "{told:?}: none before");
        assert_eq!(
            finals.load(Ordering::SeqCst),
            0,
            "{told:?}: no final before"
        );
        assert_eq!(session.sweep_expired_liveliness_gets_at(due), 1, "{told:?}");
        assert_eq!(*replies.lock().unwrap(), deadline_replies(told), "{told:?}");
        assert_eq!(finals.load(Ordering::SeqCst), 1, "{told:?}: one final");
    }
}

/// A session held to one row of the queries it answers (`MAX_PENDING_FINALS`): a peer's query a
/// handler keeps takes the row; the next peer's query finds none and is refused as it arrives, its
/// handler never run and no Final sent, as zenoh-pico refuses a query it cannot build; the
/// session's own get is refused before any of its queryables runs, and its caller told; and once
/// the kept query is let go, its Final leaves and the next query is admitted. Turned red by a
/// query admitted past the row, a refused query whose handler runs or that is sent a Final, or a
/// row not given back by the release.
#[cfg(all(
    feature = "query-get",
    feature = "query-queryable",
    feature = "codec-response-final"
))]
#[test]
fn a_session_held_to_one_row_of_finals_refuses_queries_past_it() {
    use wz_session_core::limit_binding::{LimitSpec, Quota};
    use wz_session_core::limits::{MaxPendingFinals, SessionLimits};

    if MaxPendingFinals::DOMAIN.is_singleton() {
        return;
    }
    let mut limits = SessionLimits::defaults();
    limits
        .select_max_pending_finals(Quota::at_most(1))
        .expect("one is inside the domain");
    let (actions, driver) = recording_actions();
    let observer = Arc::new(crate::sync::PlainMutex::new(
        ApplicationLayerObserver::with_limits(&limits),
    ));
    let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
    let held: Arc<Mutex<Vec<HeldQuery>>> = Arc::new(Mutex::new(Vec::new()));
    let fired = Arc::new(AtomicUsize::new(0));
    let (keep, count) = (held.clone(), fired.clone());
    let holder = session.clone();
    let _queryable = session
        .declare_queryable(
            "home/full/**",
            QueryableOptions::default(),
            move |query, _out| {
                count.fetch_add(1, Ordering::SeqCst);
                keep.lock().unwrap().push(holder.hold_query(query));
            },
        )
        .expect("query-queryable is ON in this test build");
    let base = driver.frame_count();
    let ask = |rid| {
        let outcome = query_frame_outcome(make_request_query(rid, "home/full/a"));
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            session.dispatch_iteration_event(event)
        });
    };
    ask(21);
    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "the first query's handler ran"
    );
    assert_eq!(
        driver.frame_count(),
        base,
        "its Final waits for the kept query"
    );
    ask(22);
    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "a refused query's handler never runs"
    );
    assert_eq!(driver.frame_count(), base, "and no Final answers it");
    let own = session.query(
        "home/full/b",
        QueryOptions::get().with_allowed_destination(Locality::SessionLocal),
        |_| {},
        |_| {},
    );
    assert!(
        own.is_err(),
        "the session's own get is refused, its caller told"
    );
    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "before any of its queryables runs"
    );
    held.lock().unwrap().clear();
    assert_eq!(
        driver.frame_count(),
        base + 1,
        "the kept query's Final leaves"
    );
    ask(23);
    assert_eq!(
        fired.load(Ordering::SeqCst),
        2,
        "the given-back row admits the next"
    );
}

/// The session's own get its egress chain refuses on the wire ends that leg with its one Final,
/// as upstream's multiplexer sends a refused Request's face its `ResponseFinal`
/// (`zenoh/src/net/primitives/mux.rs` @ `fn send_request(&self, msg: &mut Request) -> bool {`),
/// while the session's own queryable, which no egress refuses, answers the local leg: no Request
/// leaves, the handler runs once, the get ends once after its reply, and no row of the session's
/// Finals is left held. Turned red by a refused leg that lets go of the local leg's row (the get
/// ending before its handler's reply, or a row left held), or by a get that never ends.
#[cfg(all(
    feature = "access-acl",
    feature = "query-get",
    feature = "query-queryable"
))]
#[test]
fn session_egress_acl_ends_the_refused_leg_of_its_own_get_alone() {
    use crate::interceptor::{InterceptorConfig, InterceptorSink};
    use wz_access_control::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, Permission, SubjectSelector,
    };

    let (session, driver) = build_session();
    mark_session_established(&session);
    session
        .actions()
        .fact_remote_peer_zid(|slot| *slot = Some([0x5a; 16].into()));
    let fired = Arc::new(AtomicUsize::new(0));
    let count = fired.clone();
    let _queryable = session
        .declare_queryable(
            "acl/q/**",
            QueryableOptions::default(),
            move |_query, out| {
                count.fetch_add(1, Ordering::SeqCst);
                let _ = out.send(AnswerParts::put(b"local"));
            },
        )
        .expect("query-queryable is ON in this test build");
    session.set_interceptors(
        InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                subject: SubjectSelector::Any,
                key_exprs: vec!["**".to_owned()],
                messages: vec![AclMessage::Query],
                flow: AclFlow::Egress,
                permission: Permission::Deny,
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
                usernames: Vec::new(),
                cert_common_names: Vec::new(),
            }],
        })),
    );
    let base = driver.frame_count();
    let replies = Arc::new(AtomicUsize::new(0));
    let finals = Arc::new(AtomicUsize::new(0));
    let (r, f) = (replies.clone(), finals.clone());
    session
        .query(
            "acl/q/a",
            QueryOptions::get(),
            move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("a refused leg is consumed, not errored");
    session.drain_deferred_fires();
    assert_eq!(
        driver.frame_count(),
        base,
        "the refused Request left nothing"
    );
    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "the session's own queryable answered"
    );
    assert_eq!(finals.load(Ordering::SeqCst), 1, "the get ended once");
    assert_eq!(replies.load(Ordering::SeqCst), 1, "after the local reply");
    assert!(
        session.final_holds.lock().unwrap().is_empty(),
        "no row of the session's Finals is left held"
    );
}

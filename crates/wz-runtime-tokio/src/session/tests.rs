// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session of this engine holds and the cooperative engine does not yet: who may stamp a
//! message with a time (`entity-timestamp-opt-in`), the node's own stamp on a plain reply
//! (`reply-auto-timestamp`), and the bound of a querier's pending queries
//! (`QUERIER_MAX_PENDING_QUERIES`). Each test leaves with the step that gives its rule there.

use super::*;
use crate::observer::ApplicationLayerObserver;
use crate::runtime_impl::TokioTime;
use crate::session_glue::SessionInitParams;
use crate::test_fixtures::{recording_actions_with_params, RecordingLinkDriver};
use wz_runtime_tokio_test_support::fixture_session_init_params;

/// A session that opens with `params`, and the link that records what it sends.
fn session_under(params: SessionInitParams) -> (TokioSession, Arc<RecordingLinkDriver>) {
    let (actions, driver) = recording_actions_with_params(params);
    let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
    let session = TokioSession::new(actions, observer, Arc::new(TokioTime::new()));
    (session, driver)
}

/// [`session_under`] the params every fixture opens with.
fn build_session() -> (TokioSession, Arc<RecordingLinkDriver>) {
    session_under(fixture_session_init_params())
}

/// `reply-auto-timestamp`: whether the node stamps a reply its queryable left bare.
#[cfg(feature = "pubsub-timestamp")]
mod stamping {
    use super::*;

    /// A get that is handed each reply as it lands, with its timestamp: nothing is consolidated.
    #[cfg(all(
        feature = "query-get",
        feature = "query-queryable",
        feature = "time-hlc"
    ))]
    fn plain_get() -> QueryOptions {
        let mut opts = QueryOptions::get();
        opts.consolidation = Some(wz_session_core::query_mode::ConsolidationMode::None);
        opts.with_expose_timestamp(true)
            .with_allowed_destination(Locality::SessionLocal)
    }

    /// What a local query sees of a plain reply, `out.reply(..)` with no time given, from a queryable
    /// declared with `options` on a node that holds a clock: the identity of its stamp, if it has one.
    #[cfg(all(
        feature = "query-get",
        feature = "query-queryable",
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
            let _ = out.send(wz_session_core::query_sink::AnswerParts::put(b"v"));
        });
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let writer = seen.clone();
        session
            .query(
                "home/temp",
                plain_get(),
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
        feature = "time-hlc"
    ))]
    #[test]
    fn a_plain_reply_of_a_queryable_declared_not_to_stamp_is_never_stamped_by_the_node() {
        let (stamp, _zid) =
            plain_reply_stamp_seen_by(QueryableOptions::new().with_stamp_timestamp(false));
        assert_eq!(stamp, None);
    }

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
}

/// `QUERIER_MAX_PENDING_QUERIES`.
#[cfg(feature = "query-get")]
mod pending_bound {
    use super::*;
    use crate::test_fixtures::recording_actions;

    /// A query that awaits a wire Final: `Locality::Remote`, so nothing answers it locally.
    fn awaiting_options() -> QueryOptions {
        QueryOptions::get().with_allowed_destination(Locality::Remote)
    }

    /// The peer's `ResponseFinal` for `rid`, delivered as the drive loop delivers it, and drained.
    ///
    /// A final is a message of its own to the build (`codec-response-final`): a build that asks and
    /// does not decode one never sees a query end by it, so what needs one is gated on both.
    #[cfg(feature = "codec-response-final")]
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
    #[cfg(feature = "codec-response-final")]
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

    /// A querier is held to the bound the session's creator stated to its observer, with nothing set
    /// on the querier itself: stated as two, the third query is refused and sends nothing.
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

    /// The aliased querier holds the same bound.
    #[cfg(all(feature = "codec-declare", feature = "declare-keyexpr"))]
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
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The subscriber and declaration tables, written once and run on every storage
//! policy: each body is generic over `P: SeqsGrow` and runs on `Static` and on `Heap`
//! in one build, so the two policies are compared by the same code and not by two
//! copies of it. What a policy promises is read from `P::ENFORCES_CAPACITY`, never
//! from a feature gate: the hard bound refuses the entry past `N` and counts it, the
//! growable one takes it. A table that holds its bound's quota is held to `N` on the
//! growable policy too where the build's quota is `N` (a fixed build states its
//! capacity as every table's quota), which the test reads from the quota itself.
//!
//! `bounded_heapless_backing.rs` measures the build's own profile (including the
//! zero-allocation property, which needs the whole build to be fixed); this file is
//! the cross-policy half, which is why it needs the allocator for `Heap`.
#![cfg(all(feature = "storage-profile", feature = "alloc"))]

use wz_session_core::bounded::{Heap, SeqsGrow, Static};
use wz_session_core::caps;
use wz_session_core::locality::Locality;
use wz_session_core::registry_error::RegisterError;

struct NoopSampleSink;
impl wz_session_core::sink::SampleSink for NoopSampleSink {
    fn deliver(&mut self, _sample: &wz_session_core::sink::SampleRef<'_>) {}
}

#[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
struct NoopDeclSink;
#[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
impl wz_session_core::decl_sink::DeclSink for NoopDeclSink {
    type Own = ();

    fn on_declared(&mut self, _decl: &dyn wz_session_core::decl_sink::DeclView) {}
}

#[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
struct NoopUndeclSink;
#[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
impl wz_session_core::decl_sink::UndeclSink for NoopUndeclSink {
    fn on_undeclared(&mut self, _id: u64) {}
}

/// The local subscriber table: the entry past `MAX_SUBSCRIPTIONS` is refused with the
/// table as it was where the capacity is hard, and taken where it is not.
fn subscriber_table_fills_to_n_and_refuses_at_n_plus_one<P: SeqsGrow>() {
    use wz_session_core::pubsub::SubscriberRegistry;
    let mut reg: SubscriberRegistry<NoopSampleSink, P> = SubscriberRegistry::default();
    for i in 0..caps::MAX_SUBSCRIPTIONS {
        let key = format!("s/{i}");
        assert!(
            reg.register_sink(&key, Locality::Any, NoopSampleSink)
                .is_ok(),
            "entry {i} is within the capacity"
        );
    }
    assert_eq!(reg.len(), caps::MAX_SUBSCRIPTIONS);

    let past = reg.register_sink("s/past", Locality::Any, NoopSampleSink);
    let held_to_n = P::ENFORCES_CAPACITY
        || !wz_session_core::limits::MaxSubscriptionsHeld::default()
            .admits(caps::MAX_SUBSCRIPTIONS + 1);
    if held_to_n {
        assert_eq!(past.err(), Some(RegisterError::TableFull));
        assert_eq!(reg.len(), caps::MAX_SUBSCRIPTIONS);
    } else {
        assert!(past.is_ok());
        assert_eq!(reg.len(), caps::MAX_SUBSCRIPTIONS + 1);
    }
}

/// A pattern past `MAX_KEYEXPR_BYTES` is refused, never truncated, on every policy: by the
/// row where the capacity is hard, and by the quota the table holds where it grows.
fn subscriber_pattern_past_the_bound<P: SeqsGrow>() {
    use wz_session_core::pubsub::SubscriberRegistry;
    let mut reg: SubscriberRegistry<NoopSampleSink, P> = SubscriberRegistry::default();
    let long = "k".repeat(caps::MAX_KEYEXPR_BYTES + 1);
    let outcome = reg.register_sink(&long, Locality::Any, NoopSampleSink);
    assert_eq!(outcome.err(), Some(RegisterError::KeyexprTooLong));
    assert_eq!(reg.len(), 0, "a refused pattern leaves the table empty");
}

/// An unregistered slot is taken again, and a refused registration leaves no gap in
/// the ids.
fn subscriber_unregister_frees_a_slot<P: SeqsGrow>() {
    use wz_session_core::pubsub::SubscriberRegistry;
    let mut reg: SubscriberRegistry<NoopSampleSink, P> = SubscriberRegistry::default();
    let mut first = None;
    for i in 0..caps::MAX_SUBSCRIPTIONS {
        let id = reg
            .register_sink(&format!("s/{i}"), Locality::Any, NoopSampleSink)
            .expect("within the capacity");
        first.get_or_insert(id);
    }
    let first = first.expect("the table holds at least one");
    assert!(reg.unregister(first));
    assert!(!reg.unregister(first), "a second unregister finds nothing");
    assert_eq!(reg.len(), caps::MAX_SUBSCRIPTIONS - 1);
    assert!(reg
        .register_sink("s/again", Locality::Any, NoopSampleSink)
        .is_ok());
    assert_eq!(reg.len(), caps::MAX_SUBSCRIPTIONS);
}

struct NoopReplySink;
impl wz_session_core::reply_sink::ReplySink for NoopReplySink {
    fn on_reply(&mut self, _reply: &wz_session_core::reply_sink::ReplyRef<'_>) {}
    fn on_final(&mut self, _rid: wz_session_core::wire_id::RequestId) {}
}

/// The requester's pending-query table: the entry past `MAX_PENDING_QUERIES` is
/// refused where the capacity is hard and taken where it is not, and an
/// unregistered slot is taken again.
fn pending_queries_fill_to_n_and_refuse_at_n_plus_one<P: SeqsGrow>() {
    use wz_session_core::reply::ReplyRegistry;
    use wz_session_core::reply_acceptance::ReplyAcceptance;
    let mut reg: ReplyRegistry<NoopReplySink, P> = ReplyRegistry::default();
    for rid in 0..caps::MAX_PENDING_QUERIES as u32 {
        assert!(reg
            .register_sink(
                rid,
                1,
                None,
                ReplyAcceptance::Matching("svc/a"),
                NoopReplySink
            )
            .is_ok());
    }
    assert_eq!(reg.len(), caps::MAX_PENDING_QUERIES);

    let past = reg.register_sink(
        caps::MAX_PENDING_QUERIES as u32,
        1,
        None,
        ReplyAcceptance::Any,
        NoopReplySink,
    );
    let held_to_n = P::ENFORCES_CAPACITY
        || !wz_session_core::limits::MaxPendingQueriesHeld::default()
            .admits(caps::MAX_PENDING_QUERIES + 1);
    if held_to_n {
        assert_eq!(past.err(), Some(RegisterError::TableFull));
        assert_eq!(reg.len(), caps::MAX_PENDING_QUERIES);
        assert!(reg.unregister(0));
        assert!(reg
            .register_sink(
                caps::MAX_PENDING_QUERIES as u32,
                1,
                None,
                ReplyAcceptance::Any,
                NoopReplySink
            )
            .is_ok());
    } else {
        assert!(past.is_ok());
        assert_eq!(reg.len(), caps::MAX_PENDING_QUERIES + 1);
    }
}

/// The keyexpr a pending query is gated on is refused, never truncated, past
/// `MAX_KEYEXPR_BYTES` on every policy: a truncated gate would withhold replies the
/// caller is owed.
fn pending_query_keyexpr_past_the_bound<P: SeqsGrow>() {
    use wz_session_core::reply::ReplyRegistry;
    use wz_session_core::reply_acceptance::ReplyAcceptance;
    let long = "k".repeat(caps::MAX_KEYEXPR_BYTES + 1);
    let mut reg: ReplyRegistry<NoopReplySink, P> = ReplyRegistry::default();
    let outcome = reg.register_sink(1, 1, None, ReplyAcceptance::Matching(&long), NoopReplySink);
    assert_eq!(outcome.err(), Some(RegisterError::KeyexprTooLong));
    assert_eq!(reg.len(), 0);
}

/// The liveliness get table: a duplicate interest id is a no-op, and the table is
/// full when the pending gets reach the capacity.
#[cfg(feature = "liveliness-get")]
fn liveliness_gets_fill_to_n_and_refuse_at_n_plus_one<P: SeqsGrow>() {
    use wz_session_core::declare::liveliness_get::LivelinessGetRegistry;
    let mut reg: LivelinessGetRegistry<NoopReplySink, P> = LivelinessGetRegistry::default();
    for id in 1..=caps::MAX_PENDING_QUERIES as u64 {
        assert_eq!(reg.register(id, None, NoopReplySink), Ok(true));
    }
    assert_eq!(reg.len(), caps::MAX_PENDING_QUERIES);
    assert_eq!(
        reg.register(1, None, NoopReplySink),
        Ok(false),
        "a duplicate interest id is a no-op"
    );

    let past = reg.register(caps::MAX_PENDING_QUERIES as u64 + 1, None, NoopReplySink);
    let held_to_n = P::ENFORCES_CAPACITY
        || !wz_session_core::limits::MaxPendingQueriesHeld::default()
            .admits(caps::MAX_PENDING_QUERIES + 1);
    if held_to_n {
        assert_eq!(past, Err(RegisterError::TableFull));
        assert_eq!(reg.len(), caps::MAX_PENDING_QUERIES);
    } else {
        assert_eq!(past, Ok(true));
        assert_eq!(reg.len(), caps::MAX_PENDING_QUERIES + 1);
    }
}

#[cfg(feature = "codec-declare")]
mod declarations {
    use super::*;
    use wz_session_core::bounded::InlineKeys;
    use wz_session_core::id_map::PeerAliases;
    use wz_session_core::wireexpr_resolve::MappingSpaces;

    // The fixtures serve the three declaration tables; a build that decodes declares
    // but carries none of them has no use for them.
    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-subscriber"
    ))]
    use wz_session_core::transport_profile::owned::DeclareOwned;
    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-subscriber"
    ))]
    use wz_session_core_test_support as fx;

    /// The owned `Declare` messages a peer would send: ids `1..=n`, each naming
    /// `peer/<id>`.
    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-subscriber"
    ))]
    fn declares(n: usize, make: impl Fn(u64, &str) -> DeclareOwned) -> Vec<DeclareOwned> {
        (1..=n as u64)
            .map(|id| make(id, &format!("peer/{id}")))
            .collect()
    }

    /// Whether a declaration table of policy `P` refuses the id past `INLINE_REMOTE_DECLS`:
    /// where its capacity is hard, or where the build's quota is that capacity, which a
    /// fixed build states for a table on the growable policy too.
    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-subscriber"
    ))]
    fn held_to_n<P: SeqsGrow>() -> bool {
        P::ENFORCES_CAPACITY
            || !wz_session_core::limits::MaxRemoteDeclsHeld::default()
                .admits(caps::INLINE_REMOTE_DECLS + 1)
    }

    #[cfg(feature = "declare-subscriber")]
    pub(crate) mod subscribers {
        use super::*;
        use wz_session_core::declare::remote::RemoteDeclPeer;
        use wz_session_core::declare::subscriber::RemoteSubscriberTable;

        fn sub(id: u64, ke: &str) -> DeclareOwned {
            fx::declare_envelope_decl_subscriber(fx::decl_subscriber(id, 0, Some(ke)))
        }

        /// The id past `INLINE_REMOTE_DECLS` is refused and counted where the capacity is
        /// hard or the build's quota is the capacity, taken where neither refuses; the ids
        /// that fit are all there either way.
        pub(crate) fn fills_to_n_and_refuses_at_n_plus_one<P: SeqsGrow<Keys = InlineKeys>>() {
            let mut table: RemoteSubscriberTable<NoopDeclSink, NoopUndeclSink, P> =
                RemoteSubscriberTable::default();
            let mut peer: RemoteDeclPeer<P> = RemoteDeclPeer::default();
            let aliases = PeerAliases::<P>::default();
            for m in &declares(caps::INLINE_REMOTE_DECLS + 1, sub) {
                table.dispatch_declare(
                    wz_session_core::table_view::TableViewMut::inline(&mut peer).into_subscribers(),
                    &m.body,
                    MappingSpaces::<P, P>::for_aliases(&aliases, None),
                );
            }
            if held_to_n::<P>() {
                assert_eq!(
                    (
                        wz_session_core::table_view::TableView::inline(&peer)
                            .subscribers()
                            .declared_count(),
                        wz_session_core::table_view::TableView::inline(&peer)
                            .subscribers()
                            .refusals()
                    ),
                    (caps::INLINE_REMOTE_DECLS, 1)
                );
                // Rows that miss a declaration reach every key, so a write on the refused one's
                // is sent rather than lost.
                for key in [
                    format!("peer/{}", caps::INLINE_REMOTE_DECLS + 1),
                    "elsewhere/k".into(),
                ] {
                    assert!(
                        wz_session_core::table_view::TableView::inline(&peer)
                            .subscribers()
                            .has_matching(&key),
                        "{key}"
                    );
                }
            } else {
                assert_eq!(
                    (
                        wz_session_core::table_view::TableView::inline(&peer)
                            .subscribers()
                            .declared_count(),
                        wz_session_core::table_view::TableView::inline(&peer)
                            .subscribers()
                            .refusals()
                    ),
                    (caps::INLINE_REMOTE_DECLS + 1, 0)
                );
                assert!(wz_session_core::table_view::TableView::inline(&peer)
                    .subscribers()
                    .has_matching(&format!("peer/{}", caps::INLINE_REMOTE_DECLS + 1)));
            }
            assert!(wz_session_core::table_view::TableView::inline(&peer)
                .subscribers()
                .has_matching("peer/1"));
        }

        /// A flood of one session's peer table is that session's own: the other
        /// peer's table, built from the same type, holds its single declaration.
        pub(crate) fn one_peer_flooding_leaves_the_other_untouched<
            P: SeqsGrow<Keys = InlineKeys>,
        >() {
            let mut table: RemoteSubscriberTable<NoopDeclSink, NoopUndeclSink, P> =
                RemoteSubscriberTable::default();
            let mut flooded: RemoteDeclPeer<P> = RemoteDeclPeer::default();
            let mut quiet: RemoteDeclPeer<P> = RemoteDeclPeer::default();
            let aliases = PeerAliases::<P>::default();
            for m in &declares(caps::INLINE_REMOTE_DECLS + 4, sub) {
                table.dispatch_declare(
                    wz_session_core::table_view::TableViewMut::inline(&mut flooded)
                        .into_subscribers(),
                    &m.body,
                    MappingSpaces::<P, P>::for_aliases(&aliases, None),
                );
            }
            let one = sub(3, "quiet/three");
            table.dispatch_declare(
                wz_session_core::table_view::TableViewMut::inline(&mut quiet).into_subscribers(),
                &one.body,
                MappingSpaces::<P, P>::for_aliases(&aliases, None),
            );
            assert_eq!(
                (
                    wz_session_core::table_view::TableView::inline(&quiet)
                        .subscribers()
                        .declared_count(),
                    wz_session_core::table_view::TableView::inline(&quiet)
                        .subscribers()
                        .refusals()
                ),
                (1, 0)
            );
            assert!(wz_session_core::table_view::TableView::inline(&quiet)
                .subscribers()
                .has_matching("quiet/three"));
            assert!(!wz_session_core::table_view::TableView::inline(&quiet)
                .subscribers()
                .has_matching("peer/1"));
        }
    }

    #[cfg(feature = "declare-queryable")]
    pub(crate) mod queryables {
        use super::*;
        use wz_session_core::declare::queryable::RemoteQueryableTable;
        use wz_session_core::declare::remote::RemoteDeclPeer;

        fn qbl(id: u64, ke: &str) -> DeclareOwned {
            fx::declare_envelope_decl_queryable(fx::decl_queryable(id, 0, Some(ke)))
        }

        pub(crate) fn fills_to_n_and_refuses_at_n_plus_one<P: SeqsGrow<Keys = InlineKeys>>() {
            let mut table: RemoteQueryableTable<NoopDeclSink, NoopUndeclSink, P> =
                RemoteQueryableTable::default();
            let mut peer: RemoteDeclPeer<P> = RemoteDeclPeer::default();
            let aliases = PeerAliases::<P>::default();
            for m in &declares(caps::INLINE_REMOTE_DECLS + 1, qbl) {
                table.dispatch_declare(
                    wz_session_core::table_view::TableViewMut::inline(&mut peer).into_queryables(),
                    &m.body,
                    MappingSpaces::<P, P>::for_aliases(&aliases, None),
                );
            }
            if held_to_n::<P>() {
                assert_eq!(
                    (
                        wz_session_core::table_view::TableView::inline(&peer)
                            .queryables()
                            .declared_count(),
                        wz_session_core::table_view::TableView::inline(&peer)
                            .queryables()
                            .refusals()
                    ),
                    (caps::INLINE_REMOTE_DECLS, 1)
                );
            } else {
                assert_eq!(
                    (
                        wz_session_core::table_view::TableView::inline(&peer)
                            .queryables()
                            .declared_count(),
                        wz_session_core::table_view::TableView::inline(&peer)
                            .queryables()
                            .refusals()
                    ),
                    (caps::INLINE_REMOTE_DECLS + 1, 0)
                );
            }
            assert!(wz_session_core::table_view::TableView::inline(&peer)
                .queryables()
                .has_matching("peer/1"));
        }

        pub(crate) fn one_peer_flooding_leaves_the_other_untouched<
            P: SeqsGrow<Keys = InlineKeys>,
        >() {
            let mut table: RemoteQueryableTable<NoopDeclSink, NoopUndeclSink, P> =
                RemoteQueryableTable::default();
            let mut flooded: RemoteDeclPeer<P> = RemoteDeclPeer::default();
            let mut quiet: RemoteDeclPeer<P> = RemoteDeclPeer::default();
            let aliases = PeerAliases::<P>::default();
            for m in &declares(caps::INLINE_REMOTE_DECLS + 4, qbl) {
                table.dispatch_declare(
                    wz_session_core::table_view::TableViewMut::inline(&mut flooded)
                        .into_queryables(),
                    &m.body,
                    MappingSpaces::<P, P>::for_aliases(&aliases, None),
                );
            }
            let one = qbl(3, "quiet/three");
            table.dispatch_declare(
                wz_session_core::table_view::TableViewMut::inline(&mut quiet).into_queryables(),
                &one.body,
                MappingSpaces::<P, P>::for_aliases(&aliases, None),
            );
            assert_eq!(
                (
                    wz_session_core::table_view::TableView::inline(&quiet)
                        .queryables()
                        .declared_count(),
                    wz_session_core::table_view::TableView::inline(&quiet)
                        .queryables()
                        .refusals()
                ),
                (1, 0)
            );
        }
    }

    #[cfg(feature = "liveliness-subscriber")]
    pub(crate) mod tokens {
        use super::*;
        use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleSink};
        use wz_session_core::declare::liveliness_subscriber::LivelinessSubscriberTable;
        use wz_session_core::declare::remote::RemoteDeclPeer;

        struct NoopTokenSink;
        impl LivelinessSampleSink for NoopTokenSink {
            fn on_sample(&mut self, _sample: LivelinessSample<'_>) {}
        }

        fn tok(id: u64, ke: &str) -> DeclareOwned {
            fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some(ke)))
        }

        pub(crate) fn fills_to_n_and_refuses_at_n_plus_one<P: SeqsGrow<Keys = InlineKeys>>() {
            let mut table: LivelinessSubscriberTable<NoopTokenSink, P> =
                LivelinessSubscriberTable::default();
            let mut peer: RemoteDeclPeer<P> = RemoteDeclPeer::default();
            let aliases = PeerAliases::<P>::default();
            for m in &declares(caps::INLINE_REMOTE_DECLS + 1, tok) {
                table.dispatch_declare(
                    wz_session_core::table_view::TableViewMut::inline(&mut peer).into_tokens(),
                    &m.body,
                    MappingSpaces::<P, P>::for_aliases(&aliases, None),
                );
            }
            if held_to_n::<P>() {
                assert_eq!(
                    (
                        wz_session_core::table_view::TableView::inline(&peer)
                            .tokens()
                            .count(),
                        wz_session_core::table_view::TableView::inline(&peer)
                            .tokens()
                            .refusals()
                    ),
                    (caps::INLINE_REMOTE_DECLS, 1)
                );
            } else {
                assert_eq!(
                    (
                        wz_session_core::table_view::TableView::inline(&peer)
                            .tokens()
                            .count(),
                        wz_session_core::table_view::TableView::inline(&peer)
                            .tokens()
                            .refusals()
                    ),
                    (caps::INLINE_REMOTE_DECLS + 1, 0)
                );
            }
        }

        pub(crate) fn one_peer_flooding_leaves_the_other_untouched<
            P: SeqsGrow<Keys = InlineKeys>,
        >() {
            let mut table: LivelinessSubscriberTable<NoopTokenSink, P> =
                LivelinessSubscriberTable::default();
            let mut flooded: RemoteDeclPeer<P> = RemoteDeclPeer::default();
            let mut quiet: RemoteDeclPeer<P> = RemoteDeclPeer::default();
            let aliases = PeerAliases::<P>::default();
            for m in &declares(caps::INLINE_REMOTE_DECLS + 4, tok) {
                table.dispatch_declare(
                    wz_session_core::table_view::TableViewMut::inline(&mut flooded).into_tokens(),
                    &m.body,
                    MappingSpaces::<P, P>::for_aliases(&aliases, None),
                );
            }
            let one = tok(3, "quiet/three");
            table.dispatch_declare(
                wz_session_core::table_view::TableViewMut::inline(&mut quiet).into_tokens(),
                &one.body,
                MappingSpaces::<P, P>::for_aliases(&aliases, None),
            );
            assert_eq!(
                (
                    wz_session_core::table_view::TableView::inline(&quiet)
                        .tokens()
                        .count(),
                    wz_session_core::table_view::TableView::inline(&quiet)
                        .tokens()
                        .refusals()
                ),
                (1, 0)
            );
        }
    }

    /// The peer's alias table read through `MappingSpaces`: a keyexpr declared with an
    /// id resolves to its literal on both policies, and an id the table does not hold
    /// does not resolve, so the policy is not visible to the reader.
    pub(crate) fn peer_aliases_resolve_the_same_on_both<P: SeqsGrow<Keys = InlineKeys>>() {
        let aliases = PeerAliases::<P>::default();
        let spaces = MappingSpaces::<P, P>::for_aliases(&aliases, None);
        assert!(spaces.peer().is_empty());
        assert_eq!(spaces.peer().get(&7), None);
    }
}

/// One generic body as two tests, one per policy; the policy is the only thing that
/// differs between them.
macro_rules! case {
    ($name:ident, $($body:tt)+) => {
        mod $name {
            use super::*;
            #[test]
            fn on_static() {
                $($body)+::<Static>();
            }
            #[test]
            fn on_heap() {
                $($body)+::<Heap>();
            }
        }
    };
}

case!(
    subscriber_table_fills_to_n_and_refuses_at_n_plus_one_case,
    subscriber_table_fills_to_n_and_refuses_at_n_plus_one
);
case!(
    subscriber_pattern_past_the_bound_case,
    subscriber_pattern_past_the_bound
);
case!(
    subscriber_unregister_frees_a_slot_case,
    subscriber_unregister_frees_a_slot
);
case!(
    pending_queries_fill_case,
    pending_queries_fill_to_n_and_refuse_at_n_plus_one
);
case!(
    pending_query_keyexpr_case,
    pending_query_keyexpr_past_the_bound
);
// The cases that need a feature sit in a private module of their own, with the
// `cfg` on the module and not on each `case!` call: the public-surface census counts
// a macro call under a `cfg` as an item that may expand to a public one, and these
// are test functions.
#[cfg(feature = "liveliness-get")]
mod liveliness_get_cases {
    use super::*;
    case!(
        liveliness_gets_fill_case,
        liveliness_gets_fill_to_n_and_refuse_at_n_plus_one
    );
}
#[cfg(feature = "codec-declare")]
mod declaration_cases {
    use super::*;
    case!(
        peer_aliases_resolve_the_same_on_both_case,
        declarations::peer_aliases_resolve_the_same_on_both
    );
}
#[cfg(all(feature = "codec-declare", feature = "declare-subscriber"))]
mod remote_subscriber_cases {
    use super::*;
    case!(
        remote_subscribers_fill_case,
        declarations::subscribers::fills_to_n_and_refuses_at_n_plus_one
    );
    case!(
        remote_subscribers_isolation_case,
        declarations::subscribers::one_peer_flooding_leaves_the_other_untouched
    );
}
#[cfg(all(feature = "codec-declare", feature = "declare-queryable"))]
mod remote_queryable_cases {
    use super::*;
    case!(
        remote_queryables_fill_case,
        declarations::queryables::fills_to_n_and_refuses_at_n_plus_one
    );
    case!(
        remote_queryables_isolation_case,
        declarations::queryables::one_peer_flooding_leaves_the_other_untouched
    );
}
#[cfg(all(feature = "codec-declare", feature = "liveliness-subscriber"))]
mod peer_token_cases {
    use super::*;
    case!(
        peer_tokens_fill_case,
        declarations::tokens::fills_to_n_and_refuses_at_n_plus_one
    );
    case!(
        peer_tokens_isolation_case,
        declarations::tokens::one_peer_flooding_leaves_the_other_untouched
    );
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311dz-pre / R311lq — the observer-drain sink trait FAMILY: the
//! abstractions the application-layer observer's drain phase emits its
//! staged buffers through.
//!
//! The observer stages three INDEPENDENT outbound effects during
//! `dispatch_event`, each into its own buffer, then drains each buffer
//! through the matching sink trait. R311lq segregates these into three
//! cohesive traits (one per concern) rather than one fat trait, so a
//! consumer that drains only ONE concern implements only that trait, not
//! the union — the textbook Interface-Segregation shape surfaced once a
//! second sink (the multicast reply loop, which drains only queryable
//! replies) joined the single unicast `SessionLinkActions` implementor:
//!
//! - [`ResponseSink`] — the queryable reply chain (`send_reply_parts` /
//!   `send_response_final`). Honest to its name: only `Response` /
//!   `ResponseFinal` network-message emits. A reply is handed over as the
//!   parts its stage lends; a sink that is handed an owned `Response` already
//!   built is an `OwnedResponseSink` as well, a trait of its own, so that a
//!   holder of a `ResponseSink` (the cooperative engine's answer route, a
//!   trait object) links no encoder of the owned record.
//! - [`DeclareReplySink`] — the declarer-side liveliness interest-response
//!   (`send_declare_token_reply` / `send_declare_final_reply`,
//!   R283 / R311hn). A `Declare(DeclToken|DeclFinal)` reply to a peer's
//!   liveliness Interest — a distinct message family from a query reply.
//! - [`LivelinessGetPrune`] — the terminated liveliness-get reconnect-cache
//!   prune (`prune_liveliness_get_interest`, F3). NOT a wire emit at all —
//!   a bundle-state effect — so it never belonged under a "Response" name.
//!
//! This inverts the observer's dependency on the concrete tokio
//! `SessionLinkActions<R, T>` (defined in `wz-runtime-tokio::session_glue`,
//! a 10k-LOC tokio-bound module not yet migrated) so the observer can
//! live in this runtime-agnostic crate without dragging in the tokio
//! actions layer. `SessionLinkActions` implements all three traits in
//! wz-runtime-tokio; a future MCU runtime's equivalent actions handle
//! implements the same family, so the observer drains identically on
//! either profile; a partial consumer (the multicast reply loop)
//! implements exactly the subset it drains.
//!
//! Each trait is always-nameable so a drain method's `<S: Trait>`
//! signature stays stable across feature subsets — a trait is simply empty
//! in a build with none of its gating features. This is the same idiom the
//! prior single `ResponseSink` used (the trait nameable, the methods
//! feature-gated); R311lq applies it per concern instead of to one
//! grab-bag union.

#[cfg(all(feature = "codec-response", feature = "alloc"))]
use crate::wire::ResponseOwned;

pub use crate::declare_reply_sink::{DeclareReplySink, ReplySent};

/// Outbound sink for the queryable reply chain. The application-layer
/// observer writes each reply where its queryable makes it (and the matching
/// terminal `ResponseFinal` rids) through this trait so it is decoupled from any
/// concrete runtime actions type (`SessionLinkActions` in the tokio profile).
/// Empty in a build with neither response codec.
pub trait ResponseSink {
    /// Encode + enqueue one reply, described by borrowed parts
    /// ([`crate::reply_stage::ReplyParts`]): the form a queryable makes it in,
    /// with no owned record built. A sink writes the `Response` from the parts
    /// ([`crate::lent_response::ResponseWriter`]), or, where something on its way
    /// out reads the owned record, builds that record itself. A reply the wire
    /// cannot carry is not sent, as the drain skips one whose bounded field
    /// overflows; a session's link counts it and answers its query with an Err
    /// in its place where the build writes one. What became of it is the caller's to tell its maker
    /// ([`ReplySent`]): one the wire cannot carry was consumed.
    #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
    fn send_reply_parts(&self, parts: &crate::reply_stage::ReplyParts<'_>) -> ReplySent;

    /// Encode + enqueue one outbound `ResponseFinal` frame terminating
    /// the reply chain for `request_id`. Mirrors
    /// `SessionLinkActions::send_response_final`.
    ///
    /// R2595 — `qos` is the QUERY's, and it is a parameter rather than a
    /// default for the reason the builder takes one: a terminator that read as
    /// DEFAULT would be droppable while the replies it closes are not.
    #[cfg(feature = "codec-response-final")]
    fn send_response_final(
        &self,
        request_id: crate::wire_id::RequestId,
        qos: crate::sample::QosLevel,
    ) -> ReplySent;

    /// Open a window in which the messages the next calls send leave together as one frame, and
    /// say whether this call opened it (to be handed back to [`Self::end_burst`]). The replies a
    /// drain sends and the `Final` that ends them are one burst: a query answered with one reply
    /// is two messages, and a datagram each costs a system call, a wake of the router and a
    /// frame header more than one frame does.
    ///
    /// A window that is already open (the application's own, or the link's writer's, which keeps
    /// one open for good) is not this call's to close, so the answer is `false` and
    /// [`Self::end_burst`] then leaves it alone. The provided form opens nothing, which is right
    /// for a sink that cannot coalesce and for a build without `transport-batching`.
    fn begin_burst(&self) -> bool {
        false
    }

    /// Close the window [`Self::begin_burst`] opened, if that call opened one, and send what it
    /// gathered: whether some of it found no room and waits in its frame, which a later send or the
    /// end of a later burst sends, in its order.
    fn end_burst(&self, opened: bool) -> bool {
        let _ = opened;
        false
    }
}

/// A sink handed a `Response` already built as the owned record: a reply a
/// handler made on the heap profile's own path, which a runtime sends as it
/// is. Apart from [`ResponseSink`], and implemented only by the sinks such a
/// sender holds, so that a holder of a `ResponseSink` alone links no encoder
/// of the owned record.
#[cfg(all(feature = "codec-response", feature = "alloc"))]
pub trait OwnedResponseSink {
    /// Encode + enqueue one outbound `Response(Reply|Err)` frame.
    fn send_response(&self, response: ResponseOwned);
}

/// Terminated liveliness-get reconnect-cache prune. NOT a wire emit — a
/// bundle-state effect — so it is its own trait rather than crammed under
/// a "Response" name. Empty in a build without `liveliness-get`.
pub trait LivelinessGetPrune {
    /// F3 — drop the session-reconnect declaration-cache entry for a
    /// liveliness get whose snapshot terminated (inbound `DeclFinal` or
    /// local timeout). A get is one-shot: the requester never emits an
    /// interest-FINAL for it (the peer's `DeclFinal` ends the protocol),
    /// so this is the only prune path its `Interest` cache
    /// entry has — without it every finished get replays a stale CURRENT
    /// Interest on each reconnect (zenoh-pico shares the leak; wz closes
    /// it). The observer's get-prune drain drains the registry's staged
    /// terminations through here. No-op when `session-reconnect`
    /// is off (no cache exists) — implementors keep the body
    /// feature-stable per R311g1.
    #[cfg(feature = "liveliness-get")]
    fn prune_liveliness_get_interest(&self, interest_id: u64);
}

// Smart-pointer / reference transparency: an `Arc`-shared or borrowed
// sink is still a sink. Production AP callers hold the actions handle as
// `Arc<SessionLinkActions>` (shared across the driver + per-query tasks),
// so these blanket impls let a `<S: …Sink>` drain accept the Arc (or a
// `&SessionLinkActions`) directly without unwrapping — the same
// ergonomics the prior concrete `&SessionLinkActions<R, T>` parameter got
// for free via deref coercion. Each trait forwards its own (possibly
// empty) method set, matching the trait's gated surface. One blanket pair
// (&S + Arc<S>) per trait keeps the segregation: a type implementing only
// `ResponseSink` gets the `ResponseSink` forwards without being forced to
// satisfy the other two.

impl<S: ResponseSink + ?Sized> ResponseSink for &S {
    #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
    fn send_reply_parts(&self, parts: &crate::reply_stage::ReplyParts<'_>) -> ReplySent {
        (**self).send_reply_parts(parts)
    }
    #[cfg(feature = "codec-response-final")]
    fn send_response_final(
        &self,
        request_id: crate::wire_id::RequestId,
        qos: crate::sample::QosLevel,
    ) -> ReplySent {
        (**self).send_response_final(request_id, qos)
    }
    fn begin_burst(&self) -> bool {
        (**self).begin_burst()
    }
    fn end_burst(&self, opened: bool) -> bool {
        (**self).end_burst(opened)
    }
}

impl<S: LivelinessGetPrune + ?Sized> LivelinessGetPrune for &S {
    #[cfg(feature = "liveliness-get")]
    fn prune_liveliness_get_interest(&self, interest_id: u64) {
        (**self).prune_liveliness_get_interest(interest_id)
    }
}

/// The sink of a face of either kind a session holds: a link's, which answers its one peer, or a
/// group's, which answers its members on the group's stage. Each call is made on the sink the face
/// holds, so a drain written over one sink type is one body for a session whose faces are of both
/// kinds, and the face's kind is read where an answer is written rather than above the drain.
#[derive(Clone, Copy)]
pub enum FaceSink<L, G> {
    /// The sink of a link.
    Link(L),
    /// The sink of a group.
    Group(G),
}

impl<L: ResponseSink, G: ResponseSink> ResponseSink for FaceSink<L, G> {
    #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
    fn send_reply_parts(&self, parts: &crate::reply_stage::ReplyParts<'_>) -> ReplySent {
        match self {
            Self::Link(sink) => sink.send_reply_parts(parts),
            Self::Group(sink) => sink.send_reply_parts(parts),
        }
    }
    #[cfg(feature = "codec-response-final")]
    fn send_response_final(
        &self,
        request_id: crate::wire_id::RequestId,
        qos: crate::sample::QosLevel,
    ) -> ReplySent {
        match self {
            Self::Link(sink) => sink.send_response_final(request_id, qos),
            Self::Group(sink) => sink.send_response_final(request_id, qos),
        }
    }
    fn begin_burst(&self) -> bool {
        match self {
            Self::Link(sink) => sink.begin_burst(),
            Self::Group(sink) => sink.begin_burst(),
        }
    }
    fn end_burst(&self, opened: bool) -> bool {
        match self {
            Self::Link(sink) => sink.end_burst(opened),
            Self::Group(sink) => sink.end_burst(opened),
        }
    }
}

impl<L: DeclareReplySink, G: DeclareReplySink> DeclareReplySink for FaceSink<L, G> {
    #[cfg(feature = "liveliness-token")]
    fn send_declare_token_reply(
        &self,
        token_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> ReplySent {
        match self {
            Self::Link(sink) => sink.send_declare_token_reply(token_id, keyexpr, interest_id),
            Self::Group(sink) => sink.send_declare_token_reply(token_id, keyexpr, interest_id),
        }
    }
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn send_declare_final_reply(&self, interest_id: u64) -> ReplySent {
        match self {
            Self::Link(sink) => sink.send_declare_final_reply(interest_id),
            Self::Group(sink) => sink.send_declare_final_reply(interest_id),
        }
    }
    #[cfg(feature = "declare-subscriber")]
    fn send_declare_subscriber_reply(
        &self,
        subscriber_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> ReplySent {
        match self {
            Self::Link(sink) => {
                sink.send_declare_subscriber_reply(subscriber_id, keyexpr, interest_id)
            }
            Self::Group(sink) => {
                sink.send_declare_subscriber_reply(subscriber_id, keyexpr, interest_id)
            }
        }
    }
    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    fn send_undeclare_subscriber_reply(&self, subscriber_id: u64) -> ReplySent {
        match self {
            Self::Link(sink) => sink.send_undeclare_subscriber_reply(subscriber_id),
            Self::Group(sink) => sink.send_undeclare_subscriber_reply(subscriber_id),
        }
    }
    #[cfg(all(feature = "alloc", feature = "declare-queryable"))]
    fn send_declare_queryable_reply(
        &self,
        queryable_id: u64,
        keyexpr: &str,
        complete: bool,
        interest_id: u64,
    ) -> ReplySent {
        match self {
            Self::Link(sink) => {
                sink.send_declare_queryable_reply(queryable_id, keyexpr, complete, interest_id)
            }
            Self::Group(sink) => {
                sink.send_declare_queryable_reply(queryable_id, keyexpr, complete, interest_id)
            }
        }
    }
    #[cfg(all(
        feature = "alloc",
        feature = "declare-queryable",
        feature = "declare-undeclare"
    ))]
    fn send_undeclare_queryable_reply(&self, queryable_id: u64) -> ReplySent {
        match self {
            Self::Link(sink) => sink.send_undeclare_queryable_reply(queryable_id),
            Self::Group(sink) => sink.send_undeclare_queryable_reply(queryable_id),
        }
    }
    #[cfg(feature = "keyexpr-declare-on-use")]
    fn send_reply_on_own_key(
        &self,
        kind: crate::declare_form::DeclaredKind,
        id: u64,
        key: crate::named_key::NamedKey<'_>,
        complete: bool,
        interest_id: u64,
    ) -> Option<ReplySent> {
        match self {
            Self::Link(sink) => sink.send_reply_on_own_key(kind, id, key, complete, interest_id),
            Self::Group(sink) => sink.send_reply_on_own_key(kind, id, key, complete, interest_id),
        }
    }
    fn begin_answer(&self) -> bool {
        match self {
            Self::Link(sink) => sink.begin_answer(),
            Self::Group(sink) => sink.begin_answer(),
        }
    }
    fn end_answer(&self, opened: bool) {
        match self {
            Self::Link(sink) => sink.end_answer(opened),
            Self::Group(sink) => sink.end_answer(opened),
        }
    }
}

impl<L: LivelinessGetPrune, G: LivelinessGetPrune> LivelinessGetPrune for FaceSink<L, G> {
    #[cfg(feature = "liveliness-get")]
    fn prune_liveliness_get_interest(&self, interest_id: u64) {
        match self {
            Self::Link(sink) => sink.prune_liveliness_get_interest(interest_id),
            Self::Group(sink) => sink.prune_liveliness_get_interest(interest_id),
        }
    }
}

// R311ja — gated on `target_has_atomic = "ptr"`: `alloc::sync::Arc` itself is
// unavailable on ARMv6-M (Cortex-M0/M0+), so naming it in an impl header would
// fail the no-alloc M0 session cross-compile. The AP profile (which has atomic
// `Arc` and is the only profile that hands an `Arc`-shared sink to a drain)
// keeps it; the single-task MCU profile reaches a shared sink through the
// unconditional `&S` impl or the bundle's own sink impls, never an `Arc`. An
// `Rc<S>` mirror is intentionally omitted until an MCU query / reply consumer
// actually drains through a refcounted sink (no caller today — the MCU drive
// loop does not run the reply drain).

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl<S: ResponseSink + ?Sized> ResponseSink for alloc::sync::Arc<S> {
    #[cfg(feature = "codec-response")]
    fn send_reply_parts(&self, parts: &crate::reply_stage::ReplyParts<'_>) -> ReplySent {
        (**self).send_reply_parts(parts)
    }
    #[cfg(feature = "codec-response-final")]
    fn send_response_final(
        &self,
        request_id: crate::wire_id::RequestId,
        qos: crate::sample::QosLevel,
    ) -> ReplySent {
        (**self).send_response_final(request_id, qos)
    }
    fn begin_burst(&self) -> bool {
        (**self).begin_burst()
    }
    fn end_burst(&self, opened: bool) -> bool {
        (**self).end_burst(opened)
    }
}

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl<S: LivelinessGetPrune + ?Sized> LivelinessGetPrune for alloc::sync::Arc<S> {
    #[cfg(feature = "liveliness-get")]
    fn prune_liveliness_get_interest(&self, interest_id: u64) {
        (**self).prune_liveliness_get_interest(interest_id)
    }
}

#[cfg(test)]
mod tests {
    use super::{FaceSink, ResponseSink};

    /// A sink that writes what it is handed and coalesces nothing, as the group's reply sink.
    struct Plain;

    impl ResponseSink for Plain {
        #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
        fn send_reply_parts(
            &self,
            _parts: &crate::reply_stage::ReplyParts<'_>,
        ) -> super::ReplySent {
            Ok(())
        }

        #[cfg(feature = "codec-response-final")]
        fn send_response_final(
            &self,
            _request_id: crate::wire_id::RequestId,
            _qos: crate::sample::QosLevel,
        ) -> super::ReplySent {
            Ok(())
        }
    }

    /// The provided burst opens nothing, through the sink and through a reference to it, so a sink
    /// that cannot coalesce closes nothing either. Turned red by a provided form, or a forward of
    /// the reference, that answers it opened a window.
    #[test]
    fn a_sink_that_cannot_coalesce_opens_no_burst() {
        let sink = Plain;
        assert!(!sink.begin_burst(), "the provided form opens nothing");
        let route: &dyn ResponseSink = &sink;
        let by_reference = &route;
        assert!(
            !by_reference.begin_burst(),
            "the reference forwards to the sink"
        );
        by_reference.end_burst(false);
    }

    /// A sink that opens a window for each burst, and counts the windows it closed.
    #[derive(Default)]
    struct Windowed {
        closed: core::cell::Cell<u32>,
    }

    impl ResponseSink for Windowed {
        #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
        fn send_reply_parts(
            &self,
            _parts: &crate::reply_stage::ReplyParts<'_>,
        ) -> super::ReplySent {
            Ok(())
        }

        #[cfg(feature = "codec-response-final")]
        fn send_response_final(
            &self,
            _request_id: crate::wire_id::RequestId,
            _qos: crate::sample::QosLevel,
        ) -> super::ReplySent {
            Ok(())
        }

        fn begin_burst(&self) -> bool {
            true
        }

        fn end_burst(&self, opened: bool) -> bool {
            if opened {
                self.closed.set(self.closed.get() + 1);
            }
            false
        }
    }

    /// A face's sink answers as the sink of the kind the face is and calls no other: a link that
    /// cannot coalesce opens no burst, a group whose sink does opens one and closes it there.
    /// Turned red by an arm that calls the other kind's sink, or answers for a kind it is not.
    #[test]
    fn a_faces_sink_is_the_sink_of_its_kind() {
        let windowed = Windowed::default();
        let link: FaceSink<&Plain, &Windowed> = FaceSink::Link(&Plain);
        assert!(!link.begin_burst(), "a link's sink opens nothing");
        link.end_burst(true);
        assert_eq!(windowed.closed.get(), 0, "a link's end reaches no group");
        let group: FaceSink<&Plain, &Windowed> = FaceSink::Group(&windowed);
        let opened = group.begin_burst();
        assert!(opened, "a group's sink opens its burst");
        group.end_burst(opened);
        assert_eq!(windowed.closed.get(), 1, "the group's own sink closes it");
    }
}

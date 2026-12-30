// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The writer an answer to a peer's Interest is written into where it is made: the declarations
//! that answer it and the `Final` that ends it. Apart from the reply sinks of
//! `crate::response_sink`, which re-exports it, because what it carries is ids and keys alone and
//! an answer is made in every build that answers an Interest, whatever its storage profile.

/// What the send of one message of an answer came to: `Ok` where its link took it, or where it was
/// consumed with nothing to send (a key past the bound, an answer a policy denied); the link's
/// refusal otherwise, `SendWireError::NoRoom` for a link with no room for it now, which its maker
/// sends again once the link has room.
pub type ReplySent = Result<(), crate::send_wire_error::SendWireError>;

/// The answers to a peer's Interests, written as they are made. Separate from
/// `ResponseSink` because a `Declare` answering a peer's Interest is a distinct
/// message family from a query `Response`: a consumer can send query replies
/// without ever answering an Interest (the multicast reply loop does exactly
/// that). Empty in a build that answers no Interest.
pub trait DeclareReplySink {
    /// R283 / R311hn (Track 2, Decision 2 no-heap emit) — encode + enqueue
    /// one outbound `Declare(DeclToken)` frame replying to a peer's
    /// liveliness Interest. The declarer-side liveliness-token registry
    /// writes its answer (one `interest_id`-tagged `DeclToken` per matching
    /// held token, then a terminating
    /// [`send_declare_final_reply`](Self::send_declare_final_reply))
    /// through this borrowed-argument seam: the registry passes the held
    /// token's id + resolved keyexpr literal + the peer's `interest_id`,
    /// and the sink owns the encode (an AP sink encodes through a
    /// `VecSink`; an MCU sink encodes through `SliceSink` over a stack
    /// buffer with zero heap). This keeps the registry decoupled from the
    /// wire format (mirror of the `QueryResponder` split) and removes the
    /// owned `DeclareOwned` from the no-heap control plane.
    ///
    /// Gated on `liveliness-token` (NOT `all(.., alloc)`): the borrowed
    /// arguments carry no heap, so the seam composes on the MCU no-alloc
    /// profile. `liveliness-token` transitively pulls `codec-declare`
    /// (the encode path).
    #[cfg(feature = "liveliness-token")]
    fn send_declare_token_reply(&self, token_id: u64, keyexpr: &str, interest_id: u64)
        -> ReplySent;

    /// R283 / R311hn — encode + enqueue the `Declare(DeclFinal)` that
    /// terminates the liveliness interest-response chain for
    /// `interest_id`. Emitted once after the matching
    /// `send_declare_token_reply` calls (and emitted
    /// even when no token matched, so the peer's pending CURRENT query
    /// always resolves). Carries only `interest_id` — no heap — so it
    /// composes on the MCU no-alloc profile.
    ///
    /// R311y530 — the gate WIDENED to the union of the two chains that
    /// terminate with it. `DeclFinal` is not a liveliness message: it is the
    /// terminator of ANY interest-response chain, and the session-local
    /// SUBSCRIBER chain
    /// (`send_declare_subscriber_reply`)
    /// needs the identical byte. Its writer was already ungated; only this
    /// seam's gate was narrower than the message.
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn send_declare_final_reply(&self, interest_id: u64) -> ReplySent;

    /// R311y530 — encode + enqueue one `Declare(DeclSubscriber)` answering a
    /// remote publisher's SUBSCRIBER `Interest` from this session's OWN
    /// (session-local) subscriptions, terminated by
    /// [`send_declare_final_reply`](Self::send_declare_final_reply).
    ///
    /// This is the seam a zenoh-pico DECLARED publisher's write filter depends
    /// on, and its absence is SILENT in exactly one direction. pico arms
    /// `_z_write_filter_create` (`net/filtering.c`) per `z_declare_publisher`
    /// and drops every put LOCALLY until it observes a matching
    /// `DeclSubscriber`; a plain `z_put` carries no filter, so a session that
    /// never answers the interest still passes every `z_put` test while
    /// silently discarding an entire class of publisher.
    ///
    /// `keyexpr` is the REPLY keyexpr, which is not always the subscription's
    /// own: for an AGGREGATE interest (pico client publishers always are) it is
    /// the INTEREST's keyexpr, because the peer associates an aggregate
    /// interest's replies by `_z_keyexpr_equals`
    /// (`session/interest.c:274-276`, and the same rule again in
    /// `_z_interest_replay_declare` at :603-605) — answering a WILDCARD
    /// subscription keyexpr decodes fine and matches NOTHING. The registry owns
    /// that choice; the sink just encodes what it is handed.
    #[cfg(feature = "declare-subscriber")]
    fn send_declare_subscriber_reply(
        &self,
        subscriber_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> ReplySent;

    /// R2292 (open-debt item 627) — encode + enqueue the `Declare(
    /// UndeclSubscriber)` that retracts an AGGREGATE interest-response
    /// declaration whose last matching local subscription has gone away.
    ///
    /// The counterpart of
    /// [`send_declare_subscriber_reply`](Self::send_declare_subscriber_reply),
    /// and the reason it is a SEPARATE seam rather than a flag on that one:
    /// the retraction carries no keyexpr and no `interest_id`. A peer routes
    /// an id-only undeclare by id alone, which is also why R2292 had to put
    /// the aggregate decl id and the subscription id in ONE space first —
    /// two counters both starting at 1 make this call ambiguous.
    ///
    /// Gated on `declare-undeclare` as well: without it this session has no
    /// `UndeclSubscriber` emit at all (a routed subscriber's own teardown is
    /// gated the same way), so the retraction has nothing to ride on.
    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    fn send_undeclare_subscriber_reply(&self, subscriber_id: u64) -> ReplySent;

    /// Encode + enqueue one `Declare(DeclQueryable)` answering a remote
    /// QUERIER's `Interest` from this session's OWN queryables, terminated by
    /// `send_declare_final_reply`: the
    /// queryable twin of
    /// `send_declare_subscriber_reply`.
    ///
    /// A zenoh-pico querier drops every query locally until a matching
    /// `DeclQueryable` stamped with its interest's id reaches its write
    /// filter, so a session that does not answer the interest serves it only
    /// when an earlier unsolicited declaration happened to be processed first.
    ///
    /// `keyexpr` is the REPLY key: the queryable's own, or for an AGGREGATE
    /// interest the INTEREST's (the registry owns that choice). `complete` is
    /// the queryable's `QueryableInfo.complete`, which an `AllComplete` querier's
    /// filter requires before it opens.
    ///
    /// A default body that sends nothing, so a sink that cannot answer is a sink
    /// that does not.
    #[cfg(all(feature = "alloc", feature = "declare-queryable"))]
    fn send_declare_queryable_reply(
        &self,
        queryable_id: u64,
        keyexpr: &str,
        complete: bool,
        interest_id: u64,
    ) -> ReplySent {
        let _ = (queryable_id, keyexpr, complete, interest_id);
        Ok(())
    }

    /// The queryables' twin of [`send_undeclare_subscriber_reply`](Self::send_undeclare_subscriber_reply):
    /// the end of a declaration made by [`send_declare_queryable_reply`](Self::send_declare_queryable_reply).
    /// A default body that sends nothing, as that one's.
    #[cfg(all(
        feature = "alloc",
        feature = "declare-queryable",
        feature = "declare-undeclare"
    ))]
    fn send_undeclare_queryable_reply(&self, queryable_id: u64) -> ReplySent {
        let _ = queryable_id;
        Ok(())
    }

    /// Write the declaration of the entity `id` of `kind` that answers the interest `interest_id`,
    /// its key `key` named by the declaration of the session's own it stands on, told first, on a
    /// link that is told one just before the first message naming it (`on-use`): zenoh names the
    /// entities of its answers so (`zenoh/src/net/routing/hat/broker/interests.rs` @
    /// `let wire_expr = Resource::decl_key(&sub, ctx.src_face);`). `None` with nothing written where the writer names
    /// the key whole, which its maker then writes as the kind's own reply.
    #[cfg(feature = "keyexpr-declare-on-use")]
    fn send_reply_on_own_key(
        &self,
        kind: crate::declare_form::DeclaredKind,
        id: u64,
        key: crate::named_key::NamedKey<'_>,
        complete: bool,
        interest_id: u64,
    ) -> Option<ReplySent> {
        let _ = (kind, id, key, complete, interest_id);
        None
    }

    /// Open a window in which the declarations of one Interest's answer and its `Final` leave
    /// together as one frame, and say whether this call opened it (to be handed back to
    /// [`Self::end_answer`]): an answer is several messages, and a datagram each costs a system
    /// call and a frame header more than one frame does. A window already open is not this call's
    /// to close, so the answer is `false`. The provided form opens nothing, which is right for a
    /// writer that cannot coalesce.
    fn begin_answer(&self) -> bool {
        false
    }

    /// Close the window [`Self::begin_answer`] opened, if that call opened one, and send what it
    /// gathered.
    fn end_answer(&self, opened: bool) {
        let _ = opened;
    }
}

// A borrowed or shared writer is still a writer.
impl<S: DeclareReplySink + ?Sized> DeclareReplySink for &S {
    #[cfg(feature = "liveliness-token")]
    fn send_declare_token_reply(
        &self,
        token_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> ReplySent {
        (**self).send_declare_token_reply(token_id, keyexpr, interest_id)
    }
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn send_declare_final_reply(&self, interest_id: u64) -> ReplySent {
        (**self).send_declare_final_reply(interest_id)
    }
    #[cfg(feature = "declare-subscriber")]
    fn send_declare_subscriber_reply(
        &self,
        subscriber_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> ReplySent {
        (**self).send_declare_subscriber_reply(subscriber_id, keyexpr, interest_id)
    }
    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    fn send_undeclare_subscriber_reply(&self, subscriber_id: u64) -> ReplySent {
        (**self).send_undeclare_subscriber_reply(subscriber_id)
    }
    #[cfg(all(feature = "alloc", feature = "declare-queryable"))]
    fn send_declare_queryable_reply(
        &self,
        queryable_id: u64,
        keyexpr: &str,
        complete: bool,
        interest_id: u64,
    ) -> ReplySent {
        (**self).send_declare_queryable_reply(queryable_id, keyexpr, complete, interest_id)
    }
    #[cfg(all(
        feature = "alloc",
        feature = "declare-queryable",
        feature = "declare-undeclare"
    ))]
    fn send_undeclare_queryable_reply(&self, queryable_id: u64) -> ReplySent {
        (**self).send_undeclare_queryable_reply(queryable_id)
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
        (**self).send_reply_on_own_key(kind, id, key, complete, interest_id)
    }
    fn begin_answer(&self) -> bool {
        (**self).begin_answer()
    }
    fn end_answer(&self, opened: bool) {
        (**self).end_answer(opened)
    }
}

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl<S: DeclareReplySink + ?Sized> DeclareReplySink for alloc::sync::Arc<S> {
    #[cfg(feature = "liveliness-token")]
    fn send_declare_token_reply(
        &self,
        token_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> ReplySent {
        (**self).send_declare_token_reply(token_id, keyexpr, interest_id)
    }
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn send_declare_final_reply(&self, interest_id: u64) -> ReplySent {
        (**self).send_declare_final_reply(interest_id)
    }
    #[cfg(feature = "declare-subscriber")]
    fn send_declare_subscriber_reply(
        &self,
        subscriber_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> ReplySent {
        (**self).send_declare_subscriber_reply(subscriber_id, keyexpr, interest_id)
    }
    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    fn send_undeclare_subscriber_reply(&self, subscriber_id: u64) -> ReplySent {
        (**self).send_undeclare_subscriber_reply(subscriber_id)
    }
    #[cfg(all(feature = "alloc", feature = "declare-queryable"))]
    fn send_declare_queryable_reply(
        &self,
        queryable_id: u64,
        keyexpr: &str,
        complete: bool,
        interest_id: u64,
    ) -> ReplySent {
        (**self).send_declare_queryable_reply(queryable_id, keyexpr, complete, interest_id)
    }
    #[cfg(all(
        feature = "alloc",
        feature = "declare-queryable",
        feature = "declare-undeclare"
    ))]
    fn send_undeclare_queryable_reply(&self, queryable_id: u64) -> ReplySent {
        (**self).send_undeclare_queryable_reply(queryable_id)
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
        (**self).send_reply_on_own_key(kind, id, key, complete, interest_id)
    }
    fn begin_answer(&self) -> bool {
        (**self).begin_answer()
    }
    fn end_answer(&self, opened: bool) {
        (**self).end_answer(opened)
    }
}

/// A writer that keeps what it was handed, one line for each answer in the order written:
/// `decl <id> <key> <interest>` (a subscriber), `token <id> <key> <interest>`,
/// `queryable <id> <key> <interest>`, `final <interest>` and `undecl <id>`. Read by the tests of
/// the makers of the answers.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct Recorder {
    lines: core::cell::RefCell<alloc::vec::Vec<alloc::string::String>>,
    /// The beginning of the lines it refuses, and with what ([`Self::refusing`]).
    #[cfg(any(
        feature = "liveliness-token",
        feature = "declare-subscriber",
        all(feature = "alloc", feature = "declare-queryable")
    ))]
    refused: Option<(alloc::string::String, crate::send_wire_error::SendWireError)>,
}

#[cfg(test)]
impl Recorder {
    /// A writer whose link refuses with `why` the answers whose lines begin with `lines`, which are
    /// not written, and takes every other.
    #[cfg(any(
        feature = "liveliness-token",
        feature = "declare-subscriber",
        all(feature = "alloc", feature = "declare-queryable")
    ))]
    pub fn refusing(lines: &str, why: crate::send_wire_error::SendWireError) -> Self {
        Self {
            lines: core::cell::RefCell::default(),
            refused: Some((alloc::string::String::from(lines), why)),
        }
    }

    /// The lines written since the last take, in order.
    pub fn take(&self) -> alloc::vec::Vec<alloc::string::String> {
        self.lines.take()
    }

    #[cfg(any(
        feature = "liveliness-token",
        feature = "declare-subscriber",
        all(feature = "alloc", feature = "declare-queryable")
    ))]
    fn push(&self, line: core::fmt::Arguments<'_>) -> ReplySent {
        let line = alloc::format!("{line}");
        match &self.refused {
            Some((refused, why)) if line.starts_with(refused.as_str()) => Err(*why),
            _ => {
                self.lines.borrow_mut().push(line);
                Ok(())
            }
        }
    }
}

#[cfg(test)]
impl DeclareReplySink for Recorder {
    #[cfg(feature = "liveliness-token")]
    fn send_declare_token_reply(
        &self,
        token_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> ReplySent {
        self.push(format_args!("token {token_id} {keyexpr} {interest_id}"))
    }
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn send_declare_final_reply(&self, interest_id: u64) -> ReplySent {
        self.push(format_args!("final {interest_id}"))
    }
    #[cfg(feature = "declare-subscriber")]
    fn send_declare_subscriber_reply(
        &self,
        subscriber_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> ReplySent {
        self.push(format_args!("decl {subscriber_id} {keyexpr} {interest_id}"))
    }
    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    fn send_undeclare_subscriber_reply(&self, subscriber_id: u64) -> ReplySent {
        self.push(format_args!("undecl {subscriber_id}"))
    }
    #[cfg(all(feature = "alloc", feature = "declare-queryable"))]
    fn send_declare_queryable_reply(
        &self,
        queryable_id: u64,
        keyexpr: &str,
        _complete: bool,
        interest_id: u64,
    ) -> ReplySent {
        self.push(format_args!(
            "queryable {queryable_id} {keyexpr} {interest_id}"
        ))
    }
    #[cfg(all(
        feature = "alloc",
        feature = "declare-queryable",
        feature = "declare-undeclare"
    ))]
    fn send_undeclare_queryable_reply(&self, queryable_id: u64) -> ReplySent {
        self.push(format_args!("unqueryable {queryable_id}"))
    }
}

/// The writer of a dispatch that answers nobody: what is written into it is dropped. A dispatch
/// with no link to answer on (one a test drives, or one whose host answers no Interest or no
/// query) is lent it: the declarations that answer an Interest, and the replies and `Final`s that
/// answer a query (`crate::response_sink::ResponseSink`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Unanswered;

#[cfg(feature = "storage-profile")]
impl crate::response_sink::ResponseSink for Unanswered {
    #[cfg(feature = "codec-response")]
    fn send_reply_parts(&self, parts: &crate::reply_stage::ReplyParts<'_>) -> ReplySent {
        let _ = parts;
        Ok(())
    }
    #[cfg(feature = "codec-response-final")]
    fn send_response_final(
        &self,
        request_id: crate::wire_id::RequestId,
        qos: crate::sample::QosLevel,
    ) -> ReplySent {
        let _ = (request_id, qos);
        Ok(())
    }
}

/// A query is answered into the recorder as well: `reply <rid>` for each reply and
/// `response-final <rid>` for the `Final` that ends them.
#[cfg(all(test, feature = "storage-profile"))]
impl crate::response_sink::ResponseSink for Recorder {
    #[cfg(feature = "codec-response")]
    fn send_reply_parts(&self, parts: &crate::reply_stage::ReplyParts<'_>) -> ReplySent {
        self.lines
            .borrow_mut()
            .push(alloc::format!("reply {}", parts.rid));
        Ok(())
    }
    #[cfg(feature = "codec-response-final")]
    fn send_response_final(
        &self,
        request_id: crate::wire_id::RequestId,
        _qos: crate::sample::QosLevel,
    ) -> ReplySent {
        self.lines
            .borrow_mut()
            .push(alloc::format!("response-final {request_id}"));
        Ok(())
    }
}

impl DeclareReplySink for Unanswered {
    #[cfg(feature = "liveliness-token")]
    fn send_declare_token_reply(
        &self,
        token_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> ReplySent {
        let _ = (token_id, keyexpr, interest_id);
        Ok(())
    }
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn send_declare_final_reply(&self, interest_id: u64) -> ReplySent {
        let _ = interest_id;
        Ok(())
    }
    #[cfg(feature = "declare-subscriber")]
    fn send_declare_subscriber_reply(
        &self,
        subscriber_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> ReplySent {
        let _ = (subscriber_id, keyexpr, interest_id);
        Ok(())
    }
    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    fn send_undeclare_subscriber_reply(&self, subscriber_id: u64) -> ReplySent {
        let _ = subscriber_id;
        Ok(())
    }
}

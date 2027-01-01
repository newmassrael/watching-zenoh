// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311md — the shared multicast observer-drain reply sink SSOT.
//!
//! The decision "given a [`ResponseSink`](crate::response_sink::ResponseSink) /
//! [`DeclareReplySink`](crate::response_sink::DeclareReplySink) call, which
//! owned message ([`OwnedSend`]) does it become" lives here ONCE, generic over the enqueue
//! backing `Q` — the TX-staging twin of the
//! [`multicast_rx`](crate::multicast_rx) (RX dispatch) and
//! [`multicast_tx`](crate::multicast_tx) (TX emit) SSOTs. Both multicast drive
//! loops write their observer's replies through the same
//! [`MulticastReplySink<Q>`]; the only per-profile difference is `Q` — the AP
//! loop backs it with a `tokio::sync::mpsc` sender, the MCU loop with an
//! `Rc<RefCell<VecDeque>>` (single-task).
//!
//! Before R311md this construction was duplicated byte-for-byte (except the
//! enqueue line) in the AP `MulticastReplySink` and the MCU
//! `MulticastReplyQueue`, and the duplication forced wz-session-lwip to dep
//! wz-codecs just to name `ResponseOwned` in its copy of `send_response`.
//! Folding the impls here removes both: the two profiles now contribute only a
//! [`MulticastReplyEnqueue`] backing.

#[cfg(feature = "codec-response")]
use alloc::boxed::Box;

#[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
use crate::lent_control::LentDeclaration;
#[cfg(feature = "codec-response")]
use crate::network_message::NetworkMessage;
use crate::owned_send::OwnedSend;

/// A reply a group's sink hands its backing, lent for the call: each kind as what its writer is
/// made from. A backing that sends each where it is written writes `Self::encoded`; one that
/// keeps its replies until its loop sends them queues `Self::written`. Neither builds an owned
/// record of it. The kinds
/// a build carries are this crate's features, read here and in no crate that backs the trait.
#[derive(Clone, Copy)]
pub enum MulticastReply<'a> {
    /// A queryable's reply, as the parts its stage lends, read where they lie.
    #[cfg(feature = "codec-response")]
    Parts(&'a crate::reply_stage::ReplyParts<'a>),
    /// A declaration that answers a member's interest, as the one writer of the declarations a link
    /// and a group send takes it, and the form the group's session writes its Declares in. One
    /// whose keyexpr is past the protocol's bound is answered by nothing: the chain's final still
    /// ends the interest.
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    Declaration(LentDeclaration<'a>, crate::policy::DeclareQosExt),
    /// The final of the replies to `request_id`, with its query's `qos`.
    #[cfg(feature = "codec-response-final")]
    ResponseFinal {
        /// The request it ends.
        request_id: crate::wire_id::RequestId,
        /// The query's QoS, which the final carries as the replies do.
        qos: crate::sample::QosLevel,
    },
    /// Never made: a build with no kind of reply that borrows still names the lifetime.
    #[cfg(not(any(
        feature = "codec-response",
        feature = "liveliness-token",
        feature = "declare-subscriber"
    )))]
    Unbuilt(core::convert::Infallible, core::marker::PhantomData<&'a ()>),
}

impl MulticastReply<'_> {
    /// The reply written once where it lies by the writer of its kind, as the send a backing that
    /// keeps its replies until its loop sends them queues (`OwnedSend::written`): no owned record
    /// of it is built. `None` for one the wire cannot carry (a reply its writer refuses, a keyexpr
    /// past the protocol's bound).
    // Inlined where the sink names the kind, as `Self::encoded` is. Every kind of reply is a
    // message the build sends, so a build that sends none has no reply to write.
    #[inline(always)]
    pub fn written(self) -> Option<OwnedSend> {
        #[cfg(wz_data_send)]
        {
            self.encoded(OwnedSend::written).and_then(Result::ok)
        }
        #[cfg(not(wz_data_send))]
        match self {
            Self::Unbuilt(never, _) => match never {},
        }
    }

    /// `f` handed the facts the egress rules of a governed group judge the reply by, read as a
    /// link's gate of replies reads its own: an answer to an interest off the arguments of its
    /// writer, its key the literal it names, as the reply carries it; a queryable's reply off the
    /// owned record its parts build, as a link whose replies are judged builds one
    /// (`SessionLinkActions::dispatch_reply_parts`); the final of a query's replies as the bare
    /// kind it is. `None`, with `f` not called, for a queryable's reply whose own bytes cannot be
    /// written, and for a declaration that answers no interest, which no rule is read for here.
    #[cfg(all(wz_egress_gate, feature = "codec-push"))]
    pub fn judged<R>(self, f: impl FnOnce(&crate::judged::JudgedFacts<'_>) -> R) -> Option<R> {
        #[cfg(any(
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "liveliness-token",
            feature = "declare-subscriber"
        ))]
        use crate::judged::JudgedFacts;
        match self {
            #[cfg(feature = "codec-response")]
            Self::Parts(parts) => {
                let response = crate::query::QueryReply::from_parts(parts)
                    .into_response()
                    .ok()?;
                Some(f(&JudgedFacts::of_response(&response, true)))
            }
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            Self::Declaration(declaration, _) => {
                let (arm, undeclare, keyexpr) = declaration.answered()?;
                Some(f(&JudgedFacts::of_sent(
                    crate::judged::JudgedKind::Declare { arm, undeclare },
                    keyexpr.map(|suffix| crate::judged::JudgedKey::Wire {
                        id: 0,
                        suffix: Some(suffix),
                        senders: true,
                    }),
                    true,
                )))
            }
            #[cfg(feature = "codec-response-final")]
            Self::ResponseFinal { .. } => Some(f(&JudgedFacts::of_sent(
                crate::judged::JudgedKind::ResponseFinal,
                None,
                true,
            ))),
            #[cfg(not(any(
                feature = "codec-response",
                feature = "liveliness-token",
                feature = "declare-subscriber"
            )))]
            Self::Unbuilt(never, _) => {
                let _ = f;
                match never {}
            }
        }
    }

    /// `f` handed the reply as a message lent for the call, written from where it lies by the
    /// writer of its kind and framed as a message of its kind is: `None`, with `f` not called, for
    /// parts that make no reply; a field past its bound is refused by the write `f` makes of it.
    // Inlined where the sink names the kind, so a build compiles the writer of each kind it hands
    // and no other.
    #[cfg(wz_data_send)]
    #[inline(always)]
    pub fn encoded<R>(
        self,
        f: impl FnOnce(&crate::transport_tx::OutboundMessage<'_>) -> R,
    ) -> Option<R> {
        match self {
            #[cfg(feature = "codec-response")]
            Self::Parts(parts) => crate::multicast_tx::multicast_tx_reply_parts(parts, f),
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            Self::Declaration(declaration, form) => Some(
                crate::multicast_tx::multicast_tx_declaration(form, &declaration, f),
            ),
            #[cfg(feature = "codec-response-final")]
            Self::ResponseFinal { request_id, qos } => Some(
                crate::multicast_tx::multicast_tx_response_final(request_id, qos, f),
            ),
            #[cfg(not(any(
                feature = "codec-response",
                feature = "liveliness-token",
                feature = "declare-subscriber"
            )))]
            Self::Unbuilt(never, _) => {
                let _ = f;
                match never {}
            }
        }
    }
}

#[cfg(all(feature = "group-key-form", wz_data_send))]
impl MulticastReply<'_> {
    /// Whether the reply declares a key expression, which a session that names its group's keys by a
    /// list tells it none of ([`crate::shared_key_ids::GroupList::name`]).
    pub fn declares_keyexpr(&self) -> bool {
        match self {
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            Self::Declaration(LentDeclaration::KeyexprReply { .. }, _) => true,
            _ => false,
        }
    }

    /// [`Self::encoded`] of the reply with its key named by the list `ids`, which the group's nodes
    /// share, where an entry of it names the key for less.
    #[inline(always)]
    pub fn encoded_by<R>(
        self,
        ids: &crate::shared_key_ids::KeyIds,
        f: impl FnOnce(&crate::transport_tx::OutboundMessage<'_>) -> R,
    ) -> Option<R> {
        match self {
            #[cfg(feature = "codec-response")]
            Self::Parts(parts) => crate::multicast_tx::multicast_tx_reply_named(parts, ids, f),
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            Self::Declaration(declaration, form) => match declaration.answer_by(ids) {
                Some((named, interest)) => {
                    Some(crate::multicast_tx::multicast_tx_declaration_behind(
                        None,
                        named.written_as(form).in_interest(interest),
                        f,
                    ))
                }
                None => self.encoded(f),
            },
            #[allow(unreachable_patterns)]
            _ => {
                let _ = ids;
                self.encoded(f)
            }
        }
    }
}

/// The backing one staged multicast reply is enqueued onto for the drive loop to
/// frame + multicast — the only per-profile difference between the AP loop (a
/// `tokio::sync::mpsc` sender) and the MCU loop (an `Rc<RefCell<VecDeque>>`).
/// Implementors enqueue fire-and-forget: the AP drops the item if the receiver
/// is gone (the loop ended, exactly as a dead link would), the MCU `push_back`
/// never fails. `enqueue` takes the already-constructed [`OwnedSend`], so
/// a backing names no codec type — that is the whole point (it keeps the MCU
/// backing crate free of a wz-codecs dependency).
pub trait MulticastReplyEnqueue {
    /// Enqueue one outbound reply, owned, for the loop to frame + multicast.
    fn enqueue(&self, send: OwnedSend);

    /// Enqueue `reply`, lent for the call: a backing that keeps its replies until its loop sends
    /// them queues the send its writer wrote (`MulticastReply::written`), one that sends each where
    /// it is written writes it from where it lies (`MulticastReply::encoded`). No default: a
    /// backing states which of
    /// the two it is once, for every kind of reply, so the kinds this crate's features build are
    /// never mirrored by the features of a crate that backs the trait, and an encoding backing
    /// never falls back on an owned record it has no means to carry. Whether a backing inlines
    /// it is the backing's: inlined, each of the sink's methods keeps the one kind it hands; out
    /// of line, one body encodes every kind for all of them.
    fn enqueue_reply(&self, reply: MulticastReply<'_>) -> Enqueued;

    /// Count one reply the backing could not write ([`Enqueued::Unwritable`]), once, whether the
    /// Err the sink sends in its place is written or not: where the backing tells its program
    /// what its replies came to, as it counts the ones it dropped for want of room.
    fn count_unwritable_reply(&self);
}

/// What a backing did with a reply lent to it ([`MulticastReplyEnqueue::enqueue_reply`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enqueued {
    /// Taken: queued, sent, or dropped for a cause of the group's (its room, the rules it sends
    /// by), which the backing counts where it counts that cause.
    Taken,
    /// Its own bytes could not be written, its writer or its codec refusing them: nothing of it
    /// was queued, and the same reply handed again is refused the same.
    Unwritable,
}

/// The shared observer reply sink: the SSOT for the reply ->
/// [`OwnedSend`] construction, generic over the enqueue backing `Q`. An
/// application's observer writes each queryable's replies into this as the queryable
/// makes them, and each query's `Final` after them (the `Response` + `ResponseFinal`
/// chain, via [`ResponseSink`](crate::response_sink::ResponseSink),
/// `ApplicationLayerObserver::dispatch_event_replying`), and the answers to a member's
/// Interests where they are read (the `Declare` replies, via
/// [`DeclareReplySink`](crate::response_sink::DeclareReplySink)); `Q`
/// decides only HOW each constructed item is queued for the loop.
///
/// Per the R311lq interface segregation it implements exactly those two
/// observer-drain concerns, NOT `LivelinessGetPrune` (the connectionless
/// multicast transport — JOIN + lease, never a re-dial — has no reconnect
/// declaration cache to prune). `Clone` when `Q: Clone`, so the `on_event`
/// closure can hold a sink clone while the loop owns the backing's other end.
pub struct MulticastReplySink<Q> {
    queue: Q,
    /// The form the group's session writes its Declares in: no byte in a build of one form.
    form: crate::declare_ext_qos::DeclareForm,
    /// The form the group's session writes an Err in (`reply-err-key`, `reply-err-qos`).
    err_form: crate::policy::ErrForm,
}

impl<Q: Clone> Clone for MulticastReplySink<Q> {
    fn clone(&self) -> Self {
        Self {
            queue: self.queue.clone(),
            form: self.form,
            err_form: self.err_form,
        }
    }
}

impl<Q> MulticastReplySink<Q> {
    /// Wrap an enqueue backing as the reply sink of a group session whose Declares are written in
    /// `form` (its `declare-qos-ext`) and whose Errs are written in `err_form` (its
    /// `reply-err-key`, `reply-err-qos` and `unwritable-reply`), both read off the snapshot the session's creator
    /// handed it.
    pub fn new(
        queue: Q,
        form: crate::policy::DeclareQosExt,
        err_form: crate::policy::ErrForm,
    ) -> Self {
        Self {
            queue,
            form: crate::declare_ext_qos::DeclareForm::of(form),
            err_form,
        }
    }

    /// The enqueue backing the sink wraps, as its holder made it.
    pub fn queue(&self) -> &Q {
        &self.queue
    }
}

impl<Q: MulticastReplyEnqueue> MulticastReplySink<Q> {
    /// Send the Err `parts` in the form the session writes one in, set on a copy: the group's place
    /// writes from whole parts.
    // Out of line: the copy lies under no reply that is none.
    #[cfg(all(feature = "codec-response", feature = "query-reply-err"))]
    #[inline(never)]
    fn enqueue_err(&self, parts: &crate::reply_stage::ReplyParts<'_>) -> Enqueued {
        let parts = parts.with_err_form(self.err_form);
        self.queue.enqueue_reply(MulticastReply::Parts(&parts))
    }

    /// Send the Err that stands in the place of the reply `parts`, which could not be written, where
    /// the session's `unwritable-reply` answers by one: one that cannot be written either has nothing
    /// in its place.
    #[cfg(all(feature = "codec-response", feature = "query-reply-err"))]
    #[cold]
    #[inline(never)]
    fn enqueue_err_in_place(&self, parts: &crate::reply_stage::ReplyParts<'_>) -> Option<Enqueued> {
        Some(self.enqueue_err(&parts.err_in_place(self.err_form)?))
    }

    /// Send `reply` through the backing as a staged reply is sent: the door of an engine that
    /// answers a member's Interest from its own tables rather than through an observer's staging.
    #[inline(always)]
    pub fn reply(&self, reply: MulticastReply<'_>) {
        self.queue.enqueue_reply(reply);
    }
}

// The queryable replies: the observer hands the sink each reply as its parts where its
// queryable makes it, and the terminal rid after them; the sink hands the backing the reply as
// its parts (`MulticastReply::Parts`) and the terminal rid as its two numbers
// (`MulticastReply::ResponseFinal`). Every method is gated by its own codec, so a build with
// neither reply codec has a sink with nothing to send: a host that answers a group's whole
// observer through one sink (`SlotObserver::dispatch`) names it in every build.
impl<Q: MulticastReplyEnqueue> crate::response_sink::ResponseSink for MulticastReplySink<Q> {
    // A staged reply goes to the backing as its parts, so that a backing that writes its replies
    // where they wait builds no owned record of it.
    // A reply whose own bytes the backing cannot write is counted once and answered as the session's
    // `unwritable-reply` says, as a link's session answers it
    // (`SessionLinkActions::send_reply_or_err`): by the Err in its place, or by nothing; an Err
    // that cannot be written either has nothing in its place.
    #[cfg(feature = "codec-response")]
    fn send_reply_parts(
        &self,
        parts: &crate::reply_stage::ReplyParts<'_>,
    ) -> crate::response_sink::ReplySent {
        // Written from where its maker holds it: an Err alone is written from a copy.
        #[cfg(feature = "query-reply-err")]
        if matches!(parts.kind, crate::reply_stage::PartsKind::Err { .. }) {
            if self.enqueue_err(parts) != Enqueued::Taken {
                self.queue.count_unwritable_reply();
            }
            return Ok(());
        }
        if self.queue.enqueue_reply(MulticastReply::Parts(parts)) != Enqueued::Taken {
            self.queue.count_unwritable_reply();
            #[cfg(feature = "query-reply-err")]
            let _ = self.enqueue_err_in_place(parts);
        }
        Ok(())
    }
    #[cfg(feature = "codec-response-final")]
    fn send_response_final(
        &self,
        request_id: crate::wire_id::RequestId,
        qos: crate::sample::QosLevel,
    ) -> crate::response_sink::ReplySent {
        self.queue
            .enqueue_reply(MulticastReply::ResponseFinal { request_id, qos });
        Ok(())
    }
}

// A reply a handler built as the owned record on the tokio engine's own path is queued as the
// owned item it is, never handed on as a reply to write: a backing that writes its replies where
// they wait writes them from their parts with the writers a link's replies use, and so links no
// writer of the owned record.
#[cfg(feature = "codec-response")]
impl<Q: MulticastReplyEnqueue> crate::response_sink::OwnedResponseSink for MulticastReplySink<Q> {
    fn send_response(&self, response: crate::wire::ResponseOwned) {
        self.queue
            .enqueue(OwnedSend::reliable(NetworkMessage::Response(Box::new(
                response,
            ))));
    }
}

// The declarer-side liveliness interest-response drain (R311lr): the observer
// hands the sink the borrowed (token_id, keyexpr, interest_id); the sink owns
// the encode by building the owned `Declare` via the shared `build_*_reply`
// SSOT (the same wire shape the unicast `SessionLinkActions: DeclareReplySink`
// derives) and enqueues it. A separate impl block from `ResponseSink` per the
// R311lq segregation — a declare reply is a distinct message family from a query
// `Response`.
// R311y530 — the impl block's gate widened with the trait's: `DeclareReplySink`
// now also carries the session-local SUBSCRIBER interest-response, so a build
// with `declare-subscriber` and no `liveliness-token` must still find this impl
// (the multicast reply loop is a `DeclareReplySink` consumer either way).
#[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
impl<Q: MulticastReplyEnqueue> crate::response_sink::DeclareReplySink for MulticastReplySink<Q> {
    // The backing writes the reply as it keeps its replies, owned or encoded where they wait.
    #[cfg(feature = "liveliness-token")]
    fn send_declare_token_reply(
        &self,
        token_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        self.queue.enqueue_reply(MulticastReply::Declaration(
            LentDeclaration::TokenReply {
                token_id,
                keyexpr,
                interest_id: Some(interest_id),
            },
            self.form.get(),
        ));
        Ok(())
    }
    // Each answer goes to the backing as the arguments of its writer, so that a backing that writes
    // its replies where they wait builds no owned record of it.
    fn send_declare_final_reply(&self, interest_id: u64) -> crate::response_sink::ReplySent {
        self.queue.enqueue_reply(MulticastReply::Declaration(
            LentDeclaration::FinalReply { interest_id },
            self.form.get(),
        ));
        Ok(())
    }
    #[cfg(feature = "declare-subscriber")]
    fn send_declare_subscriber_reply(
        &self,
        subscriber_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        self.queue.enqueue_reply(MulticastReply::Declaration(
            LentDeclaration::SubscriberReply {
                interest_id,
                subscriber_id,
                keyexpr,
            },
            self.form.get(),
        ));
        Ok(())
    }
    /// Open-debt item 913 — a member's interest in queryables is answered on the group with each
    /// matching queryable, as zenoh-pico answers one on a multicast transport
    /// (`vendor/zenoh-pico/src/session/interest.c` @
    /// `ret = _z_interest_send_decl_queryable(zn, id, NULL, restr_key_opt);`): a member's
    /// querier's write filter opens on it. Upstream's `z_test_peer_multicast.c` at
    /// `Z_FEATURE_MULTICAST_DECLARATIONS=1` found it missing: the session that opened last never
    /// queried, the others having declared their queryables before it was there to hear them.
    #[cfg(feature = "declare-queryable")]
    fn send_declare_queryable_reply(
        &self,
        queryable_id: u64,
        keyexpr: &str,
        complete: bool,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        self.queue.enqueue_reply(MulticastReply::Declaration(
            LentDeclaration::QueryableReply {
                interest_id,
                queryable_id,
                keyexpr,
                complete,
            },
            self.form.get(),
        ));
        Ok(())
    }
    // The id-only retraction the unicast sink sends, through this transport's own enqueue.
    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    fn send_undeclare_subscriber_reply(
        &self,
        subscriber_id: u64,
    ) -> crate::response_sink::ReplySent {
        self.queue.enqueue_reply(MulticastReply::Declaration(
            LentDeclaration::UndeclareSubscriber {
                id: subscriber_id,
                key: None,
            },
            self.form.get(),
        ));
        Ok(())
    }
}

// A group keeps no cache of the interests a session asks again after it reconnects: a group has
// no reconnect (a member that joins again is a new member), so a liveliness get that ended has
// nothing to prune here, which is the trait's own body where no cache exists. With it a host that
// answers its observer through one sink, the shape `SlotObserver::dispatch` takes, answers a
// group's through this one.
impl<Q> crate::response_sink::LivelinessGetPrune for MulticastReplySink<Q> {
    #[cfg(feature = "liveliness-get")]
    fn prune_liveliness_get_interest(&self, interest_id: u64) {
        let _ = interest_id;
    }
}

/// Whether `event` carries a member's interest that asks for declarations held now: an
/// `Interest` with the CURRENT bit, whose answer is the declarations held at this moment and a
/// final. zenoh-pico answers one on a multicast transport whatever its declarations switch, a
/// JOIN first (`vendor/zenoh-pico/src/session/interest.c` @
/// `// Push a join in case it's a new node`), which is what lets a member that has not admitted
/// this session yet admit it before the answer arrives: every engine that joins groups asks its
/// group for that JOIN on this.
#[cfg(feature = "storage-profile")]
pub fn asks_for_declarations(event: &crate::driver_loop::IterationEvent<'_, '_>) -> bool {
    use crate::driver_loop::IterationEvent;
    // An interest lent where its frame lies.
    matches!(event, IterationEvent::InPlace(record) if record.interest().is_some_and(|interest| interest.c()))
}

/// Open-debt item 913 — the keyexprs a group session declared to its group, and the members'
/// interests in them it still owes an answer: what every engine that joins groups answers a
/// member with. zenoh-pico answers a CURRENT interest that asks for keyexprs with a declaration
/// of each key it holds that meets the interest's, ahead of its other declarations and the final
/// (`vendor/zenoh-pico/src/session/interest.c` @
/// `ret = _z_interest_send_decl_resource(zn, id, NULL, restr_key_opt);`). An engine notes the
/// interests of each event its group delivers ([`Self::asked`]) and sends the answers after the
/// JOIN the interest asked for ([`Self::take_answers`]); the lock around it is the engine's. An engine
/// that answers from the session's own table of keyexprs as the ask is dispatched holds none of
/// this ([`KeyexprAsk`], [`MulticastReplySink::answer_keyexprs`]).
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-final",
    feature = "storage-profile",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
#[derive(Debug, Default)]
pub struct GroupKeyexprAnswers {
    /// One entry an id, ordered by it, so the answers go out in the order of the ids. A list and
    /// not a tree: a session declares a handful of keyexprs to its group, and a tree would carry
    /// insertion and rebalancing code of its own for this one map.
    declared: alloc::vec::Vec<(crate::wire_id::ExprId, alloc::string::String)>,
    owed: alloc::vec::Vec<OwedKeyexprs>,
}

/// One interest's ask for a group session's keyexprs, read where its record lies: what a group
/// answers with each keyexpr the session declared to it that meets the ask's key, then the final
/// where nothing else ends the interest ([`Self::answer`]).
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-final",
    feature = "storage-profile",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
#[derive(Debug, Clone, Copy)]
pub struct KeyexprAsk<'k> {
    interest_id: u64,
    /// The key the interest names, `None` for every key.
    restriction: Option<&'k str>,
    /// Whether this answer ends the interest: it asks for no other kind, so nothing else stages
    /// its final.
    ends: bool,
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-final",
    feature = "storage-profile",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
impl<'k> KeyexprAsk<'k> {
    /// The ask of the member's Interest `record` lends, where it asks for keyexprs now: `None`
    /// for a record that is no such Interest. A key the member named through its own alias is the
    /// literal it declared (`InPlaceRecord::literal_key`).
    pub fn of_record(record: &crate::driver_loop::InPlaceRecord<'k, '_>) -> Option<Self> {
        let interest = record.interest()?;
        #[cfg(feature = "multicast-declarations")]
        let literal = record.literal_key();
        #[cfg(not(feature = "multicast-declarations"))]
        let literal = None;
        Self::of(interest, literal)
    }

    /// The ask of `interest`, `literal` the key the member named through its own alias, where it
    /// did: `None` for an interest that asks for no keyexpr now. A key that is neither literal nor
    /// resolved names a declaration the member never made, and is no ask this answers.
    fn of(
        interest: &'k wz_codecs::interest::InterestView<'_>,
        literal: Option<&'k str>,
    ) -> Option<Self> {
        let body = crate::interest_build::interest_body(&interest.header_c_or_f)?;
        if !interest.c() || !body.ke() {
            return None;
        }
        let restriction = match body.keyexpr.as_option().map(|wire| &wire.body) {
            None => None,
            Some(_) if literal.is_some() => literal,
            Some(wz_codecs::wireexpr::WireexprViewVariant::WireexprLocal(local))
                if local.id == 0 =>
            {
                Some(local.suffix.as_option()?.into_inner().as_str())
            }
            Some(_) => return None,
        };
        Some(Self {
            interest_id: interest.interest_id,
            restriction,
            ends: !(body.su() || body.qu() || body.to()),
        })
    }

    /// Hand `each` the answers to this ask, as the arguments of their writers in the order they
    /// are sent: each of `declared`, the keyexprs the session declared to the group by their ids,
    /// that meets the ask's key, then the final when nothing else ends the interest. An id of
    /// `0`, which names no declaration, is passed over.
    pub fn answer<'d>(
        self,
        declared: impl IntoIterator<Item = (crate::wire_id::ExprId, &'d str)>,
        each: &mut impl FnMut(LentDeclaration<'_>),
    ) {
        for (mapping_id, keyexpr) in declared {
            if self.restriction.is_some_and(|restriction| {
                !crate::keyexpr_match::keyexpr_intersects_text(restriction, keyexpr)
            }) {
                continue;
            }
            let Some(mapping_id) = core::num::NonZero::new(mapping_id) else {
                continue;
            };
            each(LentDeclaration::KeyexprReply {
                interest_id: self.interest_id,
                mapping_id,
                keyexpr,
            });
        }
        if self.ends {
            each(LentDeclaration::FinalReply {
                interest_id: self.interest_id,
            });
        }
    }
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-final",
    feature = "storage-profile",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
impl<Q: MulticastReplyEnqueue> MulticastReplySink<Q> {
    /// Queue the answers to `ask` from `declared` ([`KeyexprAsk::answer`]) on the backing, each as
    /// the arguments of its writer: for an engine that answers a member's ask from the session's
    /// own table of keyexprs as the ask is dispatched, ahead of what the dispatch stages.
    pub fn answer_keyexprs<'d>(
        &self,
        ask: KeyexprAsk<'_>,
        declared: impl IntoIterator<Item = (crate::wire_id::ExprId, &'d str)>,
    ) {
        ask.answer(declared, &mut |reply| {
            self.queue
                .enqueue_reply(MulticastReply::Declaration(reply, self.form.get()));
        });
    }
}

/// One interest's claim on a group session's keyexprs, held until its answers go.
#[cfg(all(
    feature = "codec-declare",
    feature = "declare-final",
    feature = "storage-profile",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
#[derive(Debug)]
struct OwedKeyexprs {
    interest_id: u64,
    /// The key the interest names, `None` for every key. A key the member named by a declaration
    /// of its own arrives here as the literal it declared, the group's dispatch having resolved
    /// it per member as its records are lent (`InPlaceRecord::literal_key`).
    restriction: Option<alloc::string::String>,
    /// Whether this answer ends the interest.
    ends: bool,
}

#[cfg(all(
    feature = "codec-declare",
    feature = "declare-final",
    feature = "storage-profile",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
impl GroupKeyexprAnswers {
    /// The session declared `keyexpr` to the group as `mapping_id`.
    /// An id declared again names the keyexpr it is declared with now.
    pub fn declared(&mut self, mapping_id: crate::wire_id::ExprId, keyexpr: &str) {
        match self.place_of(mapping_id) {
            Ok(at) => {
                if let Some((_, held)) = self.declared.get_mut(at) {
                    *held = keyexpr.into();
                }
            }
            Err(at) => self.declared.insert(at, (mapping_id, keyexpr.into())),
        }
    }

    /// The session retracted declaration `mapping_id`.
    pub fn retracted(&mut self, mapping_id: crate::wire_id::ExprId) {
        if let Ok(at) = self.place_of(mapping_id) {
            self.declared.remove(at);
        }
    }

    /// Where `mapping_id` is held, or where it goes to keep the ids in order.
    fn place_of(&self, mapping_id: crate::wire_id::ExprId) -> Result<usize, usize> {
        self.declared
            .binary_search_by_key(&mapping_id, |(id, _)| *id)
    }

    /// Note each interest in `event` that asks for keyexprs now, lent where its frame lies;
    /// whether any answer is owed after it.
    pub fn asked(&mut self, event: &crate::driver_loop::IterationEvent<'_, '_>) -> bool {
        if let crate::driver_loop::IterationEvent::InPlace(record) = event {
            if let Some(ask) = KeyexprAsk::of_record(record) {
                self.owed.push(OwedKeyexprs {
                    interest_id: ask.interest_id,
                    restriction: ask.restriction.map(alloc::string::String::from),
                    ends: ask.ends,
                });
            }
        }
        !self.owed.is_empty()
    }

    /// Every owed answer handed to `each` as the arguments of its writer, in the order it is sent,
    /// and none owed after: each declared keyexpr that meets the interest's key, in the order of
    /// their ids, then the final when nothing else ends the interest
    /// ([`KeyexprAsk::answer`]). An engine whose reply backing does not wait puts each on the
    /// group at once (`MulticastReply::Declaration`).
    pub fn take_declarations(&mut self, mut each: impl FnMut(LentDeclaration<'_>)) {
        for ask in core::mem::take(&mut self.owed) {
            KeyexprAsk {
                interest_id: ask.interest_id,
                restriction: ask.restriction.as_deref(),
                ends: ask.ends,
            }
            .answer(
                self.declared.iter().map(|(id, key)| (*id, key.as_str())),
                &mut each,
            );
        }
    }

    /// [`Self::take_declarations`], each answer handed as the send its writer wrote in `form`
    /// (`OwnedSend::written`); one the wire cannot carry is skipped. An engine whose push may wait
    /// for room queues each with its own lock let go.
    pub fn take_answers(
        &mut self,
        form: crate::policy::DeclareQosExt,
        mut each: impl FnMut(OwnedSend),
    ) {
        self.take_declarations(|reply| {
            if let Ok(send) =
                crate::multicast_tx::multicast_tx_declaration(form, &reply, OwnedSend::written)
            {
                each(send);
            }
        });
    }
}

// The sink is a `DeclareReplySink` where a declare reply exists, which is what the test reads.
#[cfg(all(
    test,
    feature = "codec-frame",
    any(feature = "session-unicast", wz_group_frames),
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
mod tests {
    use super::*;
    use crate::response_sink::{DeclareReplySink, LivelinessGetPrune, ResponseSink};
    use alloc::vec::Vec;
    use core::cell::RefCell;

    /// What a backing that queues its sends queued, in order: each reply as the send its writer
    /// wrote, and each owned item as it is.
    struct Recorded(RefCell<Vec<OwnedSend>>);

    /// The bytes `send` is sent as by a session whose Declares are stamped.
    fn sent_bytes(send: &OwnedSend) -> Vec<u8> {
        crate::owned_send::with_send(send, crate::policy::DeclareQosExt::Stamped, |message| {
            let mut bytes = Vec::new();
            crate::tx_buf::over_vec(&mut bytes, |out| message.body.call(out))
                .expect("the message encodes");
            bytes
        })
        .expect("framed")
    }

    impl MulticastReplyEnqueue for &Recorded {
        fn enqueue(&self, item: OwnedSend) {
            self.0.borrow_mut().push(item);
        }

        fn enqueue_reply(&self, reply: MulticastReply<'_>) -> Enqueued {
            match reply.written() {
                Some(item) => {
                    self.0.borrow_mut().push(item);
                    Enqueued::Taken
                }
                None => Enqueued::Unwritable,
            }
        }

        fn count_unwritable_reply(&self) {}
    }

    /// Which door of the backing each reply came through: the owned item's, or the reply's.
    #[cfg(feature = "codec-response")]
    #[derive(Default)]
    struct Doors {
        owned: core::cell::Cell<usize>,
        replies: core::cell::Cell<usize>,
    }

    #[cfg(feature = "codec-response")]
    impl MulticastReplyEnqueue for &Doors {
        fn enqueue(&self, item: OwnedSend) {
            assert!(matches!(item.message(), Some(NetworkMessage::Response(_))));
            self.owned.set(self.owned.get() + 1);
        }

        fn enqueue_reply(&self, _reply: MulticastReply<'_>) -> Enqueued {
            self.replies.set(self.replies.get() + 1);
            Enqueued::Taken
        }

        fn count_unwritable_reply(&self) {}
    }

    /// A reply a handler built as its owned record reaches the backing as the owned item it is,
    /// never as a reply for the backing to write, so a backing that writes its replies where they
    /// wait is handed no owned record to write. Turned red by a sink that hands the owned record
    /// on through `enqueue_reply`.
    #[cfg(feature = "codec-response")]
    #[test]
    fn an_owned_response_is_queued_as_its_owned_item() {
        use crate::response_sink::OwnedResponseSink;
        let doors = Doors::default();
        let sink = MulticastReplySink::new(
            &doors,
            crate::policy::DeclareQosExt::Stamped,
            crate::policy::ErrForm::default(),
        );
        let response = crate::response_build::build_response_reply(
            42,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
            b"v",
        )
        .expect("a reply");
        sink.send_response(response);
        assert_eq!((doors.owned.get(), doors.replies.get()), (1, 0));
    }

    /// Compiles only for a sink a whole observer drain takes.
    fn drains_a_whole_observer<S: ResponseSink + DeclareReplySink + LivelinessGetPrune>(_: &S) {}

    /// A group's sink is one a whole observer drain takes, in a build with no reply codec as in
    /// one with them, and a liveliness get that ended prunes nothing from it.
    #[test]
    fn a_group_sink_takes_a_whole_drain_and_prunes_nothing() {
        let recorded = Recorded(RefCell::new(Vec::new()));
        let sink = MulticastReplySink::new(
            &recorded,
            crate::policy::DeclareQosExt::Stamped,
            crate::policy::ErrForm::default(),
        );
        drains_a_whole_observer(&sink);
        #[cfg(feature = "liveliness-get")]
        sink.prune_liveliness_get_interest(7);
        assert!(recorded.0.borrow().is_empty());
    }

    /// The key each reply's parts a backing was handed names.
    #[cfg(all(feature = "codec-response", feature = "query-reply-err"))]
    #[derive(Default)]
    struct Keys(RefCell<Vec<alloc::string::String>>);

    #[cfg(all(feature = "codec-response", feature = "query-reply-err"))]
    impl MulticastReplyEnqueue for &Keys {
        fn enqueue(&self, _item: OwnedSend) {
            panic!("a reply's parts reached the backing as an owned item");
        }

        fn enqueue_reply(&self, reply: MulticastReply<'_>) -> Enqueued {
            match reply {
                MulticastReply::Parts(parts) => self.0.borrow_mut().push(parts.keyexpr.into()),
                _ => panic!("only a query's replies are sent here"),
            }
            Enqueued::Taken
        }

        fn count_unwritable_reply(&self) {}
    }

    /// What a backing that cannot write the bytes of any reply of the key `demo/refused` was
    /// handed, in order, each as its key and whether it is an Err, and how many replies it was told
    /// it could not write; an Err of that key it writes unless it is told to refuse those too.
    #[cfg(all(feature = "codec-response", feature = "query-reply-err"))]
    #[derive(Default)]
    struct Refusing {
        handed: RefCell<Vec<(alloc::string::String, bool)>>,
        refuses_errs: core::cell::Cell<bool>,
        unwritable: core::cell::Cell<usize>,
    }

    #[cfg(all(feature = "codec-response", feature = "query-reply-err"))]
    impl MulticastReplyEnqueue for &Refusing {
        fn enqueue(&self, _item: OwnedSend) {
            panic!("a reply's parts reached the backing as an owned item");
        }

        fn enqueue_reply(&self, reply: MulticastReply<'_>) -> Enqueued {
            let MulticastReply::Parts(parts) = reply else {
                panic!("only a query's replies are sent here");
            };
            let is_err = matches!(parts.kind, crate::reply_stage::PartsKind::Err { .. });
            self.handed
                .borrow_mut()
                .push((parts.keyexpr.into(), is_err));
            if parts.keyexpr == "demo/refused" && (!is_err || self.refuses_errs.get()) {
                return Enqueued::Unwritable;
            }
            Enqueued::Taken
        }

        fn count_unwritable_reply(&self) {
            self.unwritable.set(self.unwritable.get() + 1);
        }
    }

    /// The group's sink counts a reply its backing cannot write once and answers it as its session's
    /// `unwritable-reply` says: under `answer-err` it hands the backing the Err in its place, of the
    /// same key, and an Err the backing cannot write either is followed by nothing; under `refuse`
    /// it hands nothing. A reply the backing takes is neither counted nor followed by an Err, and an
    /// Err has none in its place. Run under each value the build's domain holds.
    ///
    /// Turned red by a sink that drops such a reply with nothing in its place under `answer-err`,
    /// that hands an Err under `refuse`, that counts the reply and its Err twice, or that hands an
    /// Err in the place of an Err.
    #[cfg(all(feature = "codec-response", feature = "query-reply-err"))]
    #[test]
    fn a_reply_the_backing_cannot_write_is_counted_once_and_answered_as_the_policy_says() {
        use crate::policy::UnwritableReply;
        use crate::policy_binding::PolicyValue as _;
        use crate::reply_stage::{AnswerParts, ErrParts, PartsKind, ReplyParts};
        const ANSWER: &AnswerParts<'static> = &AnswerParts::put(b"v");
        let reply = |key: &'static str| {
            ReplyParts::new(
                7,
                key,
                None,
                crate::sample::QosLevel::DEFAULT,
                PartsKind::Reply {
                    answer: ANSWER,
                    stamp: None,
                },
            )
        };
        let handed = |refusing: &Refusing, key: &str, is_err: bool| {
            refusing
                .handed
                .borrow()
                .iter()
                .filter(|(at, err)| at == key && *err == is_err)
                .count()
        };
        for unwritable in UnwritableReply::ALL.iter().copied() {
            if !UnwritableReply::DOMAIN.contains(unwritable) {
                continue;
            }
            // How many Errs the policy hands in a reply's place.
            let errs = usize::from(unwritable == UnwritableReply::AnswerErr);
            let refusing = Refusing::default();
            let sink = MulticastReplySink::new(
                &refusing,
                crate::policy::DeclareQosExt::Stamped,
                crate::policy::ErrForm {
                    key: crate::policy::ReplyErrKey::QueryKey,
                    qos: crate::policy::ReplyErrQos::Query,
                    unwritable,
                },
            );
            let _ = sink.send_reply_parts(&reply("demo/taken"));
            assert_eq!(
                refusing.handed.borrow().len(),
                1,
                "CONTROL: one reply taken"
            );
            assert_eq!(refusing.unwritable.get(), 0, "CONTROL: and not counted");
            let _ = sink.send_reply_parts(&reply("demo/refused"));
            assert_eq!(handed(&refusing, "demo/refused", false), 1, "the reply");
            assert_eq!(
                handed(&refusing, "demo/refused", true),
                errs,
                "{unwritable:?}: what stands in its place"
            );
            assert_eq!(refusing.unwritable.get(), 1, "counted once");
            refusing.refuses_errs.set(true);
            let _ = sink.send_reply_parts(&reply("demo/refused"));
            assert_eq!(
                refusing.handed.borrow().len(),
                3 + 2 * errs,
                "the reply and its Err, nothing after"
            );
            assert_eq!(
                refusing.unwritable.get(),
                2,
                "the reply counted once, its Err not"
            );
            let _ = sink.send_reply_parts(&ReplyParts::new(
                7,
                "demo/refused",
                None,
                crate::sample::QosLevel::DEFAULT,
                PartsKind::Err {
                    error: &ErrParts {
                        encoding: None,
                        payload: b"refused",
                    },
                },
            ));
            assert_eq!(
                refusing.handed.borrow().len(),
                4 + 2 * errs,
                "an Err has no Err in its place"
            );
            assert_eq!(refusing.unwritable.get(), 3, "and is counted");
        }
    }

    /// The group's sink names on an Err the key the `reply-err-key` it was made with says: none
    /// under `empty`, the query's under `query-key`. Turned red by a sink that names the build's
    /// default rather than the value its creator handed it.
    #[cfg(all(feature = "codec-response", feature = "query-reply-err"))]
    #[test]
    fn the_group_sink_names_an_errs_key_as_its_creator_says() {
        use crate::policy::ErrForm;
        use crate::policy::{ReplyErrKey, ReplyErrQos};
        use crate::reply_stage::{ErrParts, PartsKind, ReplyParts};
        for (key, named) in [(ReplyErrKey::Empty, ""), (ReplyErrKey::QueryKey, "demo/q")] {
            let keys = Keys::default();
            let form = ErrForm {
                key,
                qos: ReplyErrQos::Query,
                ..ErrForm::default()
            };
            let sink = MulticastReplySink::new(&keys, crate::policy::DeclareQosExt::Stamped, form);
            let _ = sink.send_reply_parts(&ReplyParts::new(
                7,
                "demo/q",
                None,
                crate::sample::QosLevel::DEFAULT,
                PartsKind::Err {
                    error: &ErrParts {
                        encoding: None,
                        payload: b"refused",
                    },
                },
            ));
            assert_eq!(*keys.0.borrow(), [named], "under {}", key.id());
        }
    }

    /// What a backing that writes its replies where they wait was handed: each answer to an
    /// interest as the arguments of its writer, and each final of a query's replies by its two
    /// numbers. Nothing reaches it as an owned item.
    #[derive(Default)]
    struct Parts {
        declarations: RefCell<Vec<alloc::string::String>>,
        #[cfg(feature = "codec-response-final")]
        finals: RefCell<Vec<(crate::wire_id::RequestId, crate::sample::QosLevel)>>,
    }

    impl MulticastReplyEnqueue for &Parts {
        fn enqueue(&self, _item: OwnedSend) {
            panic!("an answer reached the backing as an owned item");
        }

        fn enqueue_reply(&self, reply: MulticastReply<'_>) -> Enqueued {
            match reply {
                MulticastReply::Declaration(reply, _) => self
                    .declarations
                    .borrow_mut()
                    .push(alloc::format!("{reply:?}")),
                #[cfg(feature = "codec-response-final")]
                MulticastReply::ResponseFinal { request_id, qos } => {
                    self.finals.borrow_mut().push((request_id, qos));
                }
                #[cfg(feature = "codec-response")]
                MulticastReply::Parts(_) => {
                    panic!("no query's reply is sent here");
                }
            }
            Enqueued::Taken
        }

        fn count_unwritable_reply(&self) {}
    }

    /// The group's sink hands each answer to an interest to its backing as the arguments of its
    /// writer, and the final of a query's replies by its two numbers, and builds no owned record of
    /// either. Turned red by a sink that builds the owned reply itself (`send_declare_*_reply`,
    /// `send_response_final`) rather than handing its backing the parts.
    #[test]
    fn the_group_sink_hands_each_answer_to_its_backing_as_its_parts() {
        let parts = Parts::default();
        let sink = MulticastReplySink::new(
            &parts,
            crate::policy::DeclareQosExt::Stamped,
            crate::policy::ErrForm::default(),
        );
        let _ = sink.send_declare_final_reply(42);
        #[cfg(feature = "declare-subscriber")]
        let _ = sink.send_declare_subscriber_reply(9, "demo/s", 42);
        #[cfg(feature = "declare-queryable")]
        let _ = sink.send_declare_queryable_reply(8, "demo/q", true, 42);
        #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
        let _ = sink.send_undeclare_subscriber_reply(9);
        let expected = Vec::from([
            alloc::format!("{:?}", LentDeclaration::FinalReply { interest_id: 42 }),
            #[cfg(feature = "declare-subscriber")]
            alloc::format!(
                "{:?}",
                LentDeclaration::SubscriberReply {
                    interest_id: 42,
                    subscriber_id: 9,
                    keyexpr: "demo/s",
                }
            ),
            #[cfg(feature = "declare-queryable")]
            alloc::format!(
                "{:?}",
                LentDeclaration::QueryableReply {
                    interest_id: 42,
                    queryable_id: 8,
                    keyexpr: "demo/q",
                    complete: true,
                }
            ),
            #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
            alloc::format!(
                "{:?}",
                LentDeclaration::UndeclareSubscriber { id: 9, key: None }
            ),
        ]);
        assert_eq!(*parts.declarations.borrow(), expected);
        #[cfg(feature = "codec-response-final")]
        {
            let qos = crate::sample::QosLevel::DEFAULT;
            let _ = sink.send_response_final(7, qos);
            assert_eq!(*parts.finals.borrow(), [(7, qos)]);
        }
    }

    /// A backing that queues what its replies were written to is handed, for each answer to an
    /// interest, a send of the bytes of a peer's reply of its kind, which reads back, and nothing
    /// for a keyexpr past the protocol's bound; the final of a query's replies is sent as the final.
    /// Turned red by a `MulticastReply::written` that writes another reply than a peer's of its
    /// kind, queues a refused reply, or writes another message for a final.
    #[test]
    fn an_answer_reaches_an_owned_backing_as_its_builders_reply() {
        use crate::network_message::NetworkMessage;
        let recorded = Recorded(RefCell::new(Vec::new()));
        let sink = MulticastReplySink::new(
            &recorded,
            crate::policy::DeclareQosExt::Stamped,
            crate::policy::ErrForm::default(),
        );
        let _ = sink.send_declare_final_reply(42);
        #[cfg(feature = "declare-subscriber")]
        {
            let _ = sink.send_declare_subscriber_reply(9, "demo/s", 42);
            let past = "k".repeat(usize::from(u16::MAX) + 1);
            let _ = sink.send_declare_subscriber_reply(10, &past, 42);
        }
        #[cfg(feature = "declare-queryable")]
        let _ = sink.send_declare_queryable_reply(8, "demo/q", false, 42);
        #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
        let _ = sink.send_undeclare_subscriber_reply(9);
        #[cfg(feature = "codec-response-final")]
        let _ = sink.send_response_final(7, crate::sample::QosLevel::DEFAULT);
        let declare = |declare: crate::transport_profile::owned::DeclareOwned| {
            NetworkMessage::Declare(alloc::boxed::Box::new(declare))
        };
        let expected = Vec::from([
            declare(fx::stamped(fx::answering(
                fx::declare(fx::decl_final()),
                42,
            ))),
            #[cfg(feature = "declare-subscriber")]
            declare(fx::stamped(fx::answering(
                fx::declare(fx::decl_subscriber(9, 0, Some("demo/s"))),
                42,
            ))),
            #[cfg(feature = "declare-queryable")]
            declare(fx::stamped(fx::answering(
                fx::declare(fx::decl_queryable_with_info(8, 0, Some("demo/q"), false, 0)),
                42,
            ))),
            #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
            declare(fx::stamped(fx::declare(fx::undecl_subscriber(9)))),
            #[cfg(feature = "codec-response-final")]
            NetworkMessage::ResponseFinal(crate::response_final_build::build_response_final(
                7,
                crate::sample::QosLevel::DEFAULT,
            )),
        ]);
        let recorded = recorded.0.into_inner();
        let sent: Vec<_> = recorded.iter().map(sent_bytes).collect();
        let built: Vec<_> = expected
            .into_iter()
            .map(|message| sent_bytes(&OwnedSend::reliable(message)))
            .collect();
        assert_eq!(sent, built);
        assert!(
            recorded
                .into_iter()
                .all(|send| send.into_message().is_some()),
            "written sends read back"
        );
    }

    /// Each kind of reply queued as the send its writer wrote (`MulticastReply::written`) is sent
    /// as the reply written where it lies is (`MulticastReply::encoded`), framed as
    /// `owned_send::with_send` frames it: framed alike and written to the same bytes, in either
    /// `declare-qos-ext` form, and answering what was asked. Turned red by a written send that
    /// keeps another framing or other bytes than its writer handed (`OwnedSend::written`).
    #[cfg(feature = "codec-push")]
    #[test]
    fn a_reply_written_where_it_lies_is_its_owned_items_message() {
        use crate::owned_send::with_send;
        use crate::policy::DeclareQosExt::{Implied, Stamped};
        use crate::transport_tx::{Outbound, OutboundMessage};
        fn read(message: &OutboundMessage<'_>) -> (Outbound, Vec<u8>) {
            let mut bytes: Vec<u8> = Vec::new();
            crate::tx_buf::over_vec(&mut bytes, |out| message.body.call(out))
                .expect("the message encodes");
            (message.outbound, bytes)
        }
        // Each reply with the form of the session that frames its send.
        let replies = [
            (
                MulticastReply::Declaration(
                    LentDeclaration::FinalReply { interest_id: 42 },
                    Stamped,
                ),
                Stamped,
            ),
            (
                MulticastReply::Declaration(
                    LentDeclaration::FinalReply { interest_id: 42 },
                    Implied,
                ),
                Implied,
            ),
            #[cfg(feature = "declare-subscriber")]
            (
                MulticastReply::Declaration(
                    LentDeclaration::SubscriberReply {
                        interest_id: 42,
                        subscriber_id: 9,
                        keyexpr: "demo/s",
                    },
                    Implied,
                ),
                Implied,
            ),
            #[cfg(feature = "liveliness-token")]
            (
                MulticastReply::Declaration(
                    LentDeclaration::TokenReply {
                        token_id: 9,
                        keyexpr: "demo/token",
                        interest_id: Some(42),
                    },
                    Stamped,
                ),
                Stamped,
            ),
            #[cfg(feature = "liveliness-token")]
            (
                MulticastReply::Declaration(
                    LentDeclaration::TokenReply {
                        token_id: 9,
                        keyexpr: "demo/token",
                        interest_id: Some(42),
                    },
                    Implied,
                ),
                Implied,
            ),
            #[cfg(feature = "codec-response-final")]
            (
                MulticastReply::ResponseFinal {
                    request_id: 7,
                    qos: crate::sample::QosLevel::DEFAULT,
                },
                Stamped,
            ),
        ];
        for (reply, form) in replies {
            let lent = reply.encoded(read).expect("the writer takes the reply");
            let written = reply.written().expect("the wire carries the reply");
            assert!(written.is_reply());
            assert_eq!(
                Some(lent),
                with_send(&written, form, |message| read(&message))
            );
        }
    }

    /// The facts a governed group judges a reply by, read off its parts, are the facts of the
    /// message the reply is sent as, read back whole: each kind of answer to an interest, a
    /// queryable's reply and the final of a query's replies. Turned red by an arm of
    /// `MulticastReply::judged` that names another kind, arm, key or reliability than the message
    /// it stands for carries.
    #[cfg(all(wz_egress_gate, feature = "codec-push"))]
    #[test]
    fn a_reply_is_judged_as_the_message_it_is_sent_as() {
        use crate::judged::JudgedFacts;
        use crate::network_message::NetworkMessage;
        use crate::policy::DeclareQosExt::Stamped;
        let mapping_id = core::num::NonZero::new(3).expect("a declared id");
        #[cfg(feature = "codec-response")]
        let answer = crate::reply_stage::AnswerParts::put(b"v");
        #[cfg(feature = "codec-response")]
        let parts = crate::reply_stage::ReplyParts::new(
            7,
            "demo/r",
            None,
            crate::sample::QosLevel::DEFAULT,
            crate::reply_stage::PartsKind::Reply {
                answer: &answer,
                stamp: None,
            },
        );
        let replies = [
            MulticastReply::Declaration(LentDeclaration::FinalReply { interest_id: 42 }, Stamped),
            MulticastReply::Declaration(
                LentDeclaration::KeyexprReply {
                    interest_id: 42,
                    mapping_id,
                    keyexpr: "demo/k",
                },
                Stamped,
            ),
            #[cfg(feature = "declare-subscriber")]
            MulticastReply::Declaration(
                LentDeclaration::SubscriberReply {
                    interest_id: 42,
                    subscriber_id: 9,
                    keyexpr: "demo/s",
                },
                Stamped,
            ),
            #[cfg(feature = "declare-queryable")]
            MulticastReply::Declaration(
                LentDeclaration::QueryableReply {
                    interest_id: 42,
                    queryable_id: 8,
                    keyexpr: "demo/q",
                    complete: true,
                },
                Stamped,
            ),
            #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
            MulticastReply::Declaration(
                LentDeclaration::UndeclareSubscriber { id: 9, key: None },
                Stamped,
            ),
            #[cfg(feature = "liveliness-token")]
            MulticastReply::Declaration(
                LentDeclaration::TokenReply {
                    token_id: 9,
                    keyexpr: "demo/token",
                    interest_id: Some(42),
                },
                Stamped,
            ),
            #[cfg(feature = "codec-response")]
            MulticastReply::Parts(&parts),
            #[cfg(feature = "codec-response-final")]
            MulticastReply::ResponseFinal {
                request_id: 7,
                qos: crate::sample::QosLevel::DEFAULT,
            },
        ];
        let mut judged = 0usize;
        for reply in replies {
            assert_eq!(
                reply.encoded(|message| OwnedSend::written(message).map(|_| ())),
                Some(Ok(())),
                "reply {judged} is written"
            );
            let written = reply
                .written()
                .unwrap_or_else(|| panic!("reply {judged} is written"));
            let sent: NetworkMessage = written
                .into_message()
                .unwrap_or_else(|| panic!("reply {judged} reads back"));
            let expected = JudgedFacts::of_message(&sent, true);
            assert_eq!(
                reply.judged(|facts| *facts == expected),
                Some(true),
                "{}",
                sent.name()
            );
            judged += 1;
        }
        assert_eq!(judged, replies.len());

        // A declaration that answers no interest is judged by none of these facts.
        let told = MulticastReply::Declaration(
            LentDeclaration::UndeclareKeyexpr { mapping_id: 3 },
            Stamped,
        );
        assert_eq!(told.judged(|_| ()), None);
    }

    /// A held token's answer to a member's interest reaches a backing that queues its sends as a
    /// send that reads back as a peer's token reply, and a keyexpr past the
    /// protocol's bound reaches it as nothing. Turned red by a `MulticastReply::written` that
    /// queues another reply for a token, or one that queues a refused reply.
    #[cfg(feature = "liveliness-token")]
    #[test]
    fn a_token_reply_reaches_an_owned_backing_as_the_owned_reply() {
        use crate::network_message::NetworkMessage;
        let recorded = Recorded(RefCell::new(Vec::new()));
        let sink = MulticastReplySink::new(
            &recorded,
            crate::policy::DeclareQosExt::Stamped,
            crate::policy::ErrForm::default(),
        );
        let _ = sink.send_declare_token_reply(9, "demo/token", 42);
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let _ = sink.send_declare_token_reply(10, &past, 42);
        let bytes = fx::stamped(fx::answering(
            fx::declare(fx::decl_token(9, 0, Some("demo/token"))),
            42,
        ))
        .try_as_borrowed()
        .expect("a fixture has a borrowed view")
        .encode_to_vec();
        let expected =
            wz_codecs::lent::Declare::decode(&mut sce_forge_runtime::codec::SceCursor::new(&bytes))
                .and_then(|reply| {
                    reply.try_into_owned_in::<crate::transport_profile::TransportStorage>()
                })
                .expect("an owned reply");
        let items = recorded.0.into_inner();
        assert_eq!(items.len(), 1, "the refused reply queues nothing");
        assert_eq!(
            items.iter().map(sent_bytes).collect::<Vec<_>>(),
            [sent_bytes(&OwnedSend::reliable(NetworkMessage::Declare(
                alloc::boxed::Box::new(expected)
            )))]
        );
        match items.into_iter().next().and_then(OwnedSend::into_message) {
            Some(NetworkMessage::Declare(declare)) => assert!(declare.interest_id.is_some()),
            _ => panic!("the answer is a declaration reply"),
        }
    }

    /// A member's current interest in keyexprs is answered with each declared keyexpr its key
    /// meets, then its final when it asks for nothing else; an interest in what is declared
    /// later only, and one naming its key by a declaration the dispatch could not resolve, are
    /// owed nothing, and an answer once taken is not owed again.
    #[cfg(all(
        feature = "codec-declare",
        feature = "declare-final",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_members_keyexpr_interest_is_answered_with_the_keys_it_meets_and_its_final() {
        use crate::driver_loop::DriverLoopOutcome;
        use crate::interest_build::{build_interest_exact, InterestKinds};
        use crate::network_message::NetworkMessage;
        let ask = |id: u64, current: bool, key: Option<(crate::wire_id::ExprId, Option<&str>)>| {
            NetworkMessage::Interest(
                build_interest_exact(id, InterestKinds::KEYEXPRS, current, !current, key)
                    .expect("an interest"),
            )
        };
        let frame = DriverLoopOutcome::FramePayload {
            reliable: true,
            sn: 0,
            messages: alloc::vec![
                ask(42, true, Some((0, Some("demo/a/x")))),
                ask(43, false, None),
                ask(44, true, Some((9, Some("x")))),
            ],
            has_ext: false,
            priority: crate::qos::Priority::DEFAULT,
        };
        let mut answers = GroupKeyexprAnswers::default();
        answers.declared(5, "demo/a/x");
        answers.declared(6, "other/y");
        answers.declared(7, "demo/b");
        answers.retracted(7);
        // Noted record by record where the build lends them, so what is owed is the answer after
        // the last event the frame raised.
        let mut owed = false;
        crate::driver_loop::deliver_frame(&frame, |event| owed = answers.asked(&event));
        assert!(owed);
        let mut replies = Vec::new();
        answers.take_answers(crate::policy::DeclareQosExt::Stamped, |send| {
            match send.into_message() {
                Some(NetworkMessage::Declare(declare)) => replies.push(*declare),
                _ => panic!("an answer is a declaration reply"),
            }
        });
        assert_eq!(
            replies,
            [
                fx::stamped(fx::answering(
                    fx::declare(fx::decl_kexpr(5, "demo/a/x")),
                    42
                )),
                fx::stamped(fx::answering(fx::declare(fx::decl_final()), 42)),
            ]
        );
        let mut again = 0usize;
        answers.take_answers(crate::policy::DeclareQosExt::Stamped, |_| again += 1);
        assert_eq!(again, 0, "an answer is taken once");
    }

    /// The keys are answered in the order of their ids, whatever order they were declared in; an
    /// id declared again is answered once, with the key it names now; a retraction of an id never
    /// declared changes nothing.
    #[cfg(all(
        feature = "codec-declare",
        feature = "declare-final",
        feature = "storage-profile"
    ))]
    #[test]
    fn keys_are_answered_in_id_order_and_a_redeclared_id_by_its_new_key() {
        use crate::driver_loop::DriverLoopOutcome;
        use crate::interest_build::{build_interest_exact, InterestKinds};
        use crate::network_message::NetworkMessage;
        let frame = DriverLoopOutcome::FramePayload {
            reliable: true,
            sn: 0,
            messages: alloc::vec![NetworkMessage::Interest(
                build_interest_exact(42, InterestKinds::KEYEXPRS, true, false, None)
                    .expect("an interest"),
            )],
            has_ext: false,
            priority: crate::qos::Priority::DEFAULT,
        };
        let mut answers = GroupKeyexprAnswers::default();
        answers.declared(9, "k/nine");
        answers.declared(3, "k/three");
        answers.declared(6, "k/six");
        answers.declared(3, "k/three/again");
        answers.retracted(6);
        answers.retracted(77);
        let mut owed = false;
        crate::driver_loop::deliver_frame(&frame, |event| owed = answers.asked(&event));
        assert!(owed);
        let mut replies = Vec::new();
        answers.take_answers(crate::policy::DeclareQosExt::Stamped, |send| {
            match send.into_message() {
                Some(NetworkMessage::Declare(declare)) => replies.push(*declare),
                _ => panic!("an answer is a declaration reply"),
            }
        });
        assert_eq!(
            replies,
            [
                fx::stamped(fx::answering(
                    fx::declare(fx::decl_kexpr(3, "k/three/again")),
                    42
                )),
                fx::stamped(fx::answering(fx::declare(fx::decl_kexpr(9, "k/nine")), 42)),
                fx::stamped(fx::answering(fx::declare(fx::decl_final()), 42)),
            ]
        );
    }

    /// The answers to a member's keyexpr interest are handed as the arguments of their writers, in
    /// the order the replies go, each the parts of the reply `take_answers` writes; an
    /// answer once handed is not owed again. Turned red by a walk that hands another id, key or
    /// interest than the owned answer (`take_declarations`), or the final before the keys.
    #[cfg(all(
        feature = "codec-declare",
        feature = "declare-final",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_keyexpr_interest_is_answered_with_the_parts_of_its_owned_replies() {
        use crate::driver_loop::DriverLoopOutcome;
        use crate::interest_build::{build_interest_exact, InterestKinds};
        use crate::network_message::NetworkMessage;
        let frame = DriverLoopOutcome::FramePayload {
            reliable: true,
            sn: 0,
            messages: alloc::vec![NetworkMessage::Interest(
                build_interest_exact(42, InterestKinds::KEYEXPRS, true, false, None)
                    .expect("an interest"),
            )],
            has_ext: false,
            priority: crate::qos::Priority::DEFAULT,
        };
        let mut answers = GroupKeyexprAnswers::default();
        answers.declared(9, "k/nine");
        answers.declared(3, "k/three");
        let mut owed = false;
        crate::driver_loop::deliver_frame(&frame, |event| owed = answers.asked(&event));
        assert!(owed);
        let mut handed = Vec::new();
        answers.take_declarations(|reply| {
            let written = crate::multicast_tx::multicast_tx_declaration(
                crate::policy::DeclareQosExt::Stamped,
                &reply,
                OwnedSend::written,
            );
            handed.push((
                alloc::format!("{reply:?}"),
                match written.ok().and_then(OwnedSend::into_message) {
                    Some(NetworkMessage::Declare(declare)) => Some(*declare),
                    _ => None,
                },
            ))
        });
        let key = |id: crate::wire_id::ExprId| core::num::NonZero::new(id).expect("a declared id");
        assert_eq!(
            handed,
            [
                (
                    alloc::format!(
                        "{:?}",
                        LentDeclaration::KeyexprReply {
                            interest_id: 42,
                            mapping_id: key(3),
                            keyexpr: "k/three",
                        }
                    ),
                    Some(fx::stamped(fx::answering(
                        fx::declare(fx::decl_kexpr(3, "k/three")),
                        42
                    ))),
                ),
                (
                    alloc::format!(
                        "{:?}",
                        LentDeclaration::KeyexprReply {
                            interest_id: 42,
                            mapping_id: key(9),
                            keyexpr: "k/nine",
                        }
                    ),
                    Some(fx::stamped(fx::answering(
                        fx::declare(fx::decl_kexpr(9, "k/nine")),
                        42
                    ))),
                ),
                (
                    alloc::format!("{:?}", LentDeclaration::FinalReply { interest_id: 42 }),
                    Some(fx::stamped(fx::answering(
                        fx::declare(fx::decl_final()),
                        42
                    ))),
                ),
            ]
        );
        let mut again = 0usize;
        answers.take_declarations(|_| again += 1);
        assert_eq!(again, 0, "an answer is handed once");
    }

    /// An ask read off its record and answered from a table the caller names is answered as one
    /// noted and taken later is, the ids handed in the caller's order; an interest in what is
    /// declared later only, and one naming its key by a declaration the dispatch could not
    /// resolve, are no ask; an id of `0` is passed over. Turned red by an answer read off another
    /// ask than the record's, or a sink that queues it elsewhere than as its reply.
    #[cfg(all(
        feature = "codec-declare",
        feature = "declare-final",
        feature = "storage-profile"
    ))]
    #[test]
    fn an_ask_answered_from_the_callers_table_is_answered_as_one_taken_later() {
        use crate::driver_loop::{DriverLoopOutcome, IterationEvent};
        use crate::interest_build::{build_interest_exact, InterestKinds};
        use crate::network_message::NetworkMessage;
        let ask = |id: u64, current: bool, key: Option<(crate::wire_id::ExprId, Option<&str>)>| {
            NetworkMessage::Interest(
                build_interest_exact(id, InterestKinds::KEYEXPRS, current, !current, key)
                    .expect("an interest"),
            )
        };
        let frame = DriverLoopOutcome::FramePayload {
            reliable: true,
            sn: 0,
            messages: alloc::vec![
                ask(42, true, Some((0, Some("demo/**")))),
                ask(43, false, None),
                ask(44, true, Some((9, Some("x")))),
                ask(45, true, None),
            ],
            has_ext: false,
            priority: crate::qos::Priority::DEFAULT,
        };
        let table = [(6, "other/y"), (0, "demo/none"), (5, "demo/a/x")];
        let recorded = Recorded(RefCell::new(Vec::new()));
        let sink = MulticastReplySink::new(
            &recorded,
            crate::policy::DeclareQosExt::Stamped,
            crate::policy::ErrForm::default(),
        );
        let mut asks = 0usize;
        crate::driver_loop::deliver_frame(&frame, |event| {
            if let IterationEvent::InPlace(record) = &event {
                if let Some(ask) = KeyexprAsk::of_record(record) {
                    asks += 1;
                    sink.answer_keyexprs(ask, table);
                }
            }
        });
        assert_eq!(
            asks, 2,
            "the interests asking for keyexprs now, with a key they name"
        );
        let sent: Vec<_> = recorded
            .0
            .into_inner()
            .into_iter()
            .map(|send| match send.into_message() {
                Some(NetworkMessage::Declare(declare)) => *declare,
                _ => panic!("an answer is a declaration reply"),
            })
            .collect();
        assert_eq!(
            sent,
            [
                fx::stamped(fx::answering(
                    fx::declare(fx::decl_kexpr(5, "demo/a/x")),
                    42
                )),
                fx::stamped(fx::answering(fx::declare(fx::decl_final()), 42)),
                fx::stamped(fx::answering(fx::declare(fx::decl_kexpr(6, "other/y")), 45)),
                fx::stamped(fx::answering(
                    fx::declare(fx::decl_kexpr(5, "demo/a/x")),
                    45
                )),
                fx::stamped(fx::answering(fx::declare(fx::decl_final()), 45)),
            ]
        );
        let mut answers = GroupKeyexprAnswers::default();
        answers.declared(5, "demo/a/x");
        answers.declared(6, "other/y");
        crate::driver_loop::deliver_frame(&frame, |event| {
            answers.asked(&event);
        });
        let mut later = Vec::new();
        answers.take_answers(crate::policy::DeclareQosExt::Stamped, |send| {
            match send.into_message() {
                Some(NetworkMessage::Declare(declare)) => later.push(*declare),
                _ => panic!("an answer is a declaration reply"),
            }
        });
        assert_eq!(
            later,
            [
                fx::stamped(fx::answering(
                    fx::declare(fx::decl_kexpr(5, "demo/a/x")),
                    42
                )),
                fx::stamped(fx::answering(fx::declare(fx::decl_final()), 42)),
                fx::stamped(fx::answering(
                    fx::declare(fx::decl_kexpr(5, "demo/a/x")),
                    45
                )),
                fx::stamped(fx::answering(fx::declare(fx::decl_kexpr(6, "other/y")), 45)),
                fx::stamped(fx::answering(fx::declare(fx::decl_final()), 45)),
            ],
            "the same answers, the held table's in the order of its ids"
        );
    }
}

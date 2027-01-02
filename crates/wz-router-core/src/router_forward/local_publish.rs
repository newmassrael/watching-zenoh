// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put or a query from the node's own session waits for room outside the tables.
//!
//! ## The problem
//!
//! A put that may not be dropped (congestion control `Block`) waits for room in the destination's
//! queue, up to `wait_before_close` (5 s), and closes the session as unresponsive when none comes.
//! The node routes the put with its tables held for reading, and the send was made inside the
//! route, so the wait was made inside the lock. Everything that changes the node needs the
//! tables for writing: a face that comes up, a topology list, the tick, the answer of a dial or an
//! accept. A writer waits for the readers that are in, so while a publisher waited for room the
//! node could neither take a link up nor answer a handshake, and with a publisher that puts
//! without pause the queue is full again as soon as it has room, so the wait followed the wait.
//! Measured on 960 recipes of upstream's routing test, with the publisher a peer: the node's own
//! write waits ended at 5.0 s each (85 of them in one run), peers that had both dialled each other
//! never linked, and 14 recipes lost every message. The same recipes with a publisher that
//! paused a millisecond between puts lost none.
//!
//! Upstream's routing core takes its tables, computes the route and lets them go before it sends
//! (`full_reentrant_route_data`: `drop(tables)` before the faces are written to), so that a sender
//! that waits stalls itself and nobody else. The credit stage ([`super::egress`]) does the same
//! for what a face feeds the router; a message that comes from no face could not be gated and
//! kept the waiting send. This is its other half.
//!
//! ## The rule
//!
//! The entry points of a local publish open a [`Scope`], and those of a local query one of their
//! own. Inside it a push and a request are sent with a probe, which asks once and does not wait.
//! What finds room leaves. What does not, and a message past the destination's batch, which leaves
//! as a chain of fragments that waits for room between them, is owed: the scope keeps it, whole,
//! and the entry point sends it with the waiting send once the tables are released, in the order
//! the route produced it. The publisher still waits for the
//! room, for the time its congestion control allows (`wait_before_close` for one that may not be
//! dropped, `wait_before_drop` for one that may) and with the same end; it waits without the
//! lock. A droppable push is owed as well: a chain of one waits between its fragments as a
//! blocking one does, and no send of the node waits inside the tables.
//!
//! What each send came to is the publisher's to know ([`PublishSends`]): it is the one that can send
//! again, and no one else says that a destination never got the push. A publisher whose faces' links
//! wait in no send of theirs makes the owed sends itself ([`OwnSends::make`]).
//!
//! A request goes out under a branch of its query, which waits for its answer. One no link took
//! will have none, so its branch is let go of as the send ends, its asker told, by the router or by
//! the one that made the send ([`super::FaceRouter::let_go_of_unsent`]).
//!
//! A push whose payload is in shared memory is mapped for its destination as it is routed
//! (`ShmRelay::map_for`) and sent as any other is from there on: what it names is
//! its own, so it is kept for as long as it waits, and given back where no link takes it.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::sync::Arc;

use wz_session_core::network_message::NetworkMessage;
use wz_session_core::publish_options::PublishError;
use wz_session_core::qos::Priority;
use wz_session_core::send_wire_error::SendWireError;
use wz_session_core::session_actions::Unsent;

use super::{Branch, Tables};
use crate::face_io::FaceIo;
use crate::router_engine::RouterEngine;
use crate::router_locks::RouterLocks;
use crate::tables_hold::TablesHold;

/// What a publish of the node's own session came to on the links of its faces, the sends that
/// waited for room included. Told of a publish that may not be dropped, and of one that may where
/// it is sent to each face apart ([`OwnSends::apart`]): it is sent as the fan-out's shared bytes
/// too elsewhere, which note nothing here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PublishSends {
    /// Whether a face's link took it.
    pub took: bool,
    /// What a link that did not take it answered: the first that says more than that no link was
    /// there.
    pub failed: Option<SendWireError>,
}

impl PublishSends {
    /// One more link answered `sent`.
    pub(super) fn note(&mut self, sent: Result<(), SendWireError>) {
        let Err(error) = sent else {
            self.took = true;
            return;
        };
        let says_more = |kept| PublishError::from(kept) != PublishError::TransportUnavailable;
        if !self.failed.is_some_and(says_more) {
            self.failed = Some(error);
        }
    }

    /// What the links of a look made after the route came to as well.
    pub(super) fn join(&mut self, later: Self) {
        if later.took {
            self.note(Ok(()));
        }
        if let Some(error) = later.failed {
            self.note(Err(error));
        }
    }
}

/// What the publisher still owes, in the order the route produced it.
pub(super) enum Owed<F: FaceIo> {
    Send(OwedMessage<F>),
    /// A gateway left out of the route, to be looked at once the sends before it were made.
    LeftOut(super::handing_over::PassedGateway),
}

/// A send the publisher still owes: the destination, and the message that found no room.
pub struct OwedMessage<F: FaceIo> {
    /// The face the message goes to.
    pub face: F,
    /// The id the router holds that face by.
    pub id: crate::face::FaceId,
    /// The push, or the request of a query.
    pub msg: NetworkMessage,
    /// Whether it goes on the reliable lane.
    pub reliable: bool,
    /// Whether it leaves its batch at once.
    pub express: bool,
    /// The lane it goes on.
    pub priority: Priority,
    /// The references of the shared memory it names, which its link's taking it commits.
    #[cfg(feature = "transport-shm")]
    pub shm: crate::shm_relay::MappedRefs,
}

/// Makes the sends a publisher owes, in their order and with no table held, each until it left or
/// its wait is spent. What the links made of them it tells there, or keeps. The branch of a request
/// no link took is the maker's to have let go of, by its face
/// ([`super::FaceRouter::let_go_of_unsent`]).
pub type MakesSends<'a, F> = dyn Fn(Vec<OwedMessage<F>>, &mut PublishSends) + 'a;

/// Where a route is about to send a put of the node's own session ([`OwnSends::goes`]).
#[cfg(feature = "own-put-faces")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnPutTo {
    /// The face it picked.
    Face(crate::face::FaceId),
    /// The node's groups.
    Groups,
}

/// Where a put or a query of the node's own session goes and how it is sent, beside its key and
/// options ([`super::FaceRouter::publish_own`], [`super::FaceRouter::get_own`]).
pub struct OwnSends<'a, F: FaceIo> {
    /// The one node it is addressed to; `None` for one routed by its key.
    pub to: Option<&'a [u8]>,
    /// Whether the put goes where the route would send it, for one that does not go everywhere; asked
    /// with the tables read. A query is asked of its faces whatever this says.
    #[cfg(feature = "own-put-faces")]
    pub goes: Option<&'a dyn Fn(OwnPutTo) -> bool>,
    /// Makes the sends that found no room; `None` where each face's own send waits for it.
    pub make: Option<&'a MakesSends<'a, F>>,
    /// Whether a put that may be dropped is offered to each face as one that may not be is
    /// ([`FaceIo::try_send_own`]), and not as the fan-out's shared bytes, which tell its
    /// publisher nothing of a face: for a publisher that is to know what became of each send.
    pub apart: bool,
    /// Whether a query is asked too of each node that did not say it told all it declares, a client
    /// among them, which never says it: for an asker that is to hear of what such a node holds and has
    /// not declared yet. Upstream's route leaves a client out that declared no queryable of the key.
    pub unsaid: bool,
}

impl<F: FaceIo> OwedMessage<F> {
    /// The branch of its query a request goes out under; `None` of a push.
    pub(super) fn branch(&self) -> Option<Branch> {
        Branch::of(self.id, &self.msg)
    }

    /// Make the send, waiting for room as long as the message's congestion control allows, and
    /// what the link answered; how long it waited is read on `clock`, the router's.
    pub(super) fn send(self, clock: &(dyn Fn() -> u64 + Send + Sync)) -> Result<(), SendWireError> {
        let began = clock();
        let sent = self.face.send_network_message_qos(
            self.msg,
            self.reliable,
            self.express,
            self.priority,
        );
        #[cfg(feature = "transport-shm")]
        if sent.is_ok() {
            self.shm.commit();
        }
        // The wait is what backpressure on a publisher costs it, which is worth a line when it was
        // long, and a refusal is worth one at any length.
        let took = super::between(began, clock());
        if took >= super::SLOW_TABLES_WAIT || sent.is_err() {
            wz_session_core::diag_debug!(
                "router: a send of the node's own session waited {took:?} for room on a \
                 destination's link and was {}",
                if sent.is_ok() { "sent" } else { "refused" }
            );
        }
        sent
    }
}

/// A call of the node's own session that a route owes: the program's callback, to be called once
/// the tables are let go.
pub(super) enum OwedDelivery<L: RouterLocks> {
    /// A subscriber: the handler, and the sample it is to be handed.
    Sample {
        handler: Arc<super::Hosted<super::HostedSubscriberHandler, L>>,
        sample: Box<wz_session_core::sample::Sample>,
    },
    /// A queryable: the query it is to be handed, and the branch of the query it answers.
    Query(Box<super::QueryJob<L>>),
}

thread_local! {
    /// The sends the publish running on this thread owes, or `None` outside a [`Scope`]: inside
    /// one, `None` until the first send is owed, then the router's `Vec<Owed<F>>` for the face
    /// type `F` of the router that owes it. A thread-local cannot be generic, so the list is held
    /// as `Any`, made on the first send owed so that a publish that owes none allocates nothing.
    static OWED: RefCell<Option<Option<Box<dyn Any>>>> = const { RefCell::new(None) };
    /// What the sends the route running on this thread made at once came to, or `None` outside a
    /// [`Scope`].
    static SENDS: Cell<Option<PublishSends>> = const { Cell::new(None) };
    /// Whether the route running on this thread offers each face its put apart
    /// ([`OwnSends::apart`]).
    static APART: Cell<bool> = const { Cell::new(false) };
    /// The deliveries to the node's own subscribers that the route running on this thread owes, or
    /// `None` outside a [`DeliveryScope`]: inside one, `None` until the first is owed, then the
    /// router's `Vec<OwedDelivery<L>>` for the lock family `L` of the router that owes them, held
    /// as `Any` for the reason [`OWED`] is.
    static DELIVERIES: RefCell<Option<Option<Box<dyn Any>>>> = const { RefCell::new(None) };
}

/// Owe the delivery of `sample` to `handler` instead of making it, and say whether it is owed:
/// `false` outside a [`DeliveryScope`], where the caller makes the delivery itself.
///
/// A handler of the node's own session is the program's callback, and a callback may use the
/// session: declare a subscriber, undeclare one, publish. Each of those needs the tables for
/// writing, which a delivery made inside the route, with the tables held for reading, would wait
/// for from inside the read it holds (the recursive read of the thread does not let a writer in,
/// and the writer does not let the read go). The delivery is made once the tables are released.
pub(super) fn owe_delivery<L: RouterLocks>(
    handler: &Arc<super::Hosted<super::HostedSubscriberHandler, L>>,
    sample: impl FnOnce() -> wz_session_core::sample::Sample,
) -> bool {
    if DELIVERIES.with(|owed| owed.borrow().is_none()) {
        return false;
    }
    push_delivery(OwedDelivery::Sample {
        handler: Arc::clone(handler),
        sample: Box::new(sample()),
    })
    .is_ok()
}

/// Owe `delivery` to the span open on this thread. Given back when no span is open, or when the
/// span was opened by a router over another lock family, whose list cannot hold it: the caller
/// then makes it itself, as outside a span.
fn push_delivery<L: RouterLocks>(delivery: OwedDelivery<L>) -> Result<(), OwedDelivery<L>> {
    DELIVERIES.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(list) = slot.as_mut() else {
            return Err(delivery);
        };
        match list
            .get_or_insert_with(|| Box::new(Vec::<OwedDelivery<L>>::new()))
            .downcast_mut::<Vec<OwedDelivery<L>>>()
        {
            Some(list) => {
                list.push(delivery);
                Ok(())
            }
            None => Err(delivery),
        }
    })
}

/// The span of one route, in which the calls of the node's own session (its subscribers' and
/// queryables' callbacks) are owed instead of made. Declare it BEFORE the guard of the tables the
/// route takes, so that it ends after the guard is released: the calls are made then, by
/// [`DeliveryScope::finish`] or, when the span ends any other way (a message the route skipped),
/// by the drop.
///
/// The route of a query takes the scope as an argument ([`DeliveryScope::owe_query`]), so a
/// query cannot be routed where no span is open: the queryables it finds are only ever called
/// once the tables are let go, as upstream's session calls them once its state is
/// (`zenoh/src/api/session.rs` @ `drop(state);`, before `cb.call(query.clone());`).
pub(super) struct DeliveryScope<'a, F: FaceIo, L: RouterEngine, C: TablesHold<Tables<F, L>>> {
    /// The forwarder the calls are made for, which takes the tables again to send what they answer.
    fwd: &'a super::FaceRouter<F, L, C>,
    /// Whether this scope opened the span: a route begun from inside a callback joins the outer
    /// one, which makes what is owed.
    outermost: bool,
}

impl<'a, F: FaceIo, L: RouterEngine, C: TablesHold<Tables<F, L>>> DeliveryScope<'a, F, L, C> {
    /// Open the span on this thread, or join the one that is open.
    pub(super) fn enter(fwd: &'a super::FaceRouter<F, L, C>) -> Self {
        DELIVERIES.with(|owed| {
            let mut owed = owed.borrow_mut();
            let outermost = owed.is_none();
            if outermost {
                *owed = Some(None);
            }
            Self { fwd, outermost }
        })
    }

    /// Owe the call of a hosted queryable to this span: it is made, with the query's branch,
    /// once the outermost scope of the span ends and the tables are let go.
    pub(super) fn owe_query(&self, job: Box<super::QueryJob<L>>) {
        // `enter` opened the span or found it open, and only the end of the outermost scope, which
        // outlives every scope that joined it, closes it: a job given back was owed to a span of a
        // router over another lock family, and is made now, as outside a span.
        if let Err(job) = push_delivery(OwedDelivery::Query(job)) {
            self.fwd.deliver_owed(vec![job]);
        }
    }

    /// Whether the span holds a call it owes. A frame's run of reads ends on one, so that the call
    /// is made before the next message of the frame is routed (`RouterForwarder::forward_frame`).
    pub(super) fn owes(&self) -> bool {
        DELIVERIES.with(|owed| owed.borrow().as_ref().is_some_and(Option::is_some))
    }

    /// Close the span and make the calls it owes. The span is closed first, so that a callback
    /// that publishes opens one of its own.
    pub(super) fn finish(mut self) {
        self.deliver();
    }

    fn deliver(&mut self) {
        if !std::mem::take(&mut self.outermost) {
            return;
        }
        let owed = DELIVERIES
            .with(|owed| owed.borrow_mut().take())
            .flatten()
            .and_then(|owed| owed.downcast::<Vec<OwedDelivery<L>>>().ok())
            .map_or_else(Vec::new, |owed| *owed);
        self.fwd.deliver_owed(owed);
    }
}

impl<F: FaceIo, L: RouterEngine, C: TablesHold<Tables<F, L>>> Drop for DeliveryScope<'_, F, L, C> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            // A route that unwinds leaves no span open, and calls no callback while it does.
            if self.outermost {
                DELIVERIES.with(|owed| *owed.borrow_mut() = None);
            }
            return;
        }
        self.deliver();
    }
}

/// The span of one local publish or query in which a send that would have to wait is owed instead.
pub(super) struct Scope {
    /// What the thread held as this scope opened the span, put back as the span ends. `None` for a
    /// scope that opened none: a publish made from inside another (a hosted subscriber that
    /// publishes in its callback) joins the outer one, which sends what is owed.
    outer: Option<Outer>,
}

/// The state of the thread a [`Scope`] replaces: nothing, or the span of the publish whose callback
/// runs.
struct Outer {
    owed: Option<Option<Box<dyn Any>>>,
    sends: Option<PublishSends>,
    apart: bool,
}

impl Scope {
    /// Open the span on this thread, of a put offered to each face `apart` or not, or join the one
    /// that is open.
    pub(super) fn enter(apart: bool) -> Self {
        if OWED.with(|owed| owed.borrow().is_some()) {
            return Self { outer: None };
        }
        Self::enter_alone(apart)
    }

    /// Open a span on this thread whatever span is open, which goes on once this one ends: of a
    /// query, whose asker may wait for the answers in the callback it asks from, so its sends are
    /// owed to no publish that ends after that callback.
    pub(super) fn enter_alone(apart: bool) -> Self {
        Self {
            outer: Some(Outer {
                owed: OWED.with(|owed| owed.replace(Some(None))),
                sends: SENDS.replace(Some(PublishSends::default())),
                apart: APART.replace(apart),
            }),
        }
    }

    /// Hand over what the span owes so far, to be sent with the tables released, and what the
    /// sends made in it came to, the span left open with neither. A scope that joined another owes
    /// nothing and made nothing: the outer one holds it.
    pub(super) fn take<F: FaceIo>(&self) -> (Vec<Owed<F>>, PublishSends) {
        if self.outer.is_none() {
            return (Vec::new(), PublishSends::default());
        }
        let owed = OWED
            .with(|owed| owed.replace(Some(None)))
            .flatten()
            .and_then(|owed| owed.downcast::<Vec<Owed<F>>>().ok())
            .map_or_else(Vec::new, |owed| *owed);
        let sends = SENDS.replace(Some(PublishSends::default()));
        (owed, sends.unwrap_or_default())
    }
}

impl Drop for Scope {
    /// The span ends with its scope, a publish that unwinds leaving the thread as it found it.
    fn drop(&mut self) {
        if let Some(outer) = self.outer.take() {
            OWED.with(|owed| *owed.borrow_mut() = outer.owed);
            SENDS.set(outer.sends);
            APART.set(outer.apart);
        }
    }
}

/// Whether the span open on this thread defers the send of `msg`: one is open, and `msg` is a
/// push or a request. Any other send is none that is deferred, and the caller makes it as it always
/// did.
pub(super) fn defers(msg: &NetworkMessage) -> bool {
    matches!(msg, NetworkMessage::Push(_) | NetworkMessage::Request(_))
        && OWED.with(|owed| owed.borrow().is_some())
}

/// Whether the span open on this thread is of a put offered to each face apart
/// ([`OwnSends::apart`]).
pub(super) fn sends_apart() -> bool {
    APART.get()
}

/// A link answered `sent` to a send made inside the span open on this thread, if one is.
pub(super) fn note(sent: Result<(), SendWireError>) {
    if let Some(mut sends) = SENDS.get() {
        sends.note(sent);
        SENDS.set(Some(sends));
    }
}

/// Send `msg`, a send the span defers ([`defers`]), to `actions`, the face `id`, without waiting,
/// owing it when it finds no room, with the references of the shared memory it names. What the link
/// answered where it was not sent and is not owed. A send made here, waiting, is timed on `clock`,
/// the router's.
#[allow(clippy::too_many_arguments)]
pub(super) fn send_or_owe<F: FaceIo>(
    id: crate::face::FaceId,
    actions: &F,
    msg: NetworkMessage,
    reliable: bool,
    express: bool,
    priority: Priority,
    #[cfg(feature = "transport-shm")] shm: crate::shm_relay::MappedRefs,
    clock: &(dyn Fn() -> u64 + Send + Sync),
) -> Result<(), SendWireError> {
    match actions.try_send_own(&msg, reliable, express, priority) {
        Ok(()) => {
            #[cfg(feature = "transport-shm")]
            shm.commit();
            note(Ok(()));
            Ok(())
        }
        // No room now, or a chain of fragments, which cannot be sent without waiting between
        // them: both are sent by the publisher once the tables are free.
        Err(Unsent::NoRoom | Unsent::Chain) => {
            let owed = Owed::Send(OwedMessage {
                face: actions.clone(),
                id,
                msg,
                reliable,
                express,
                priority,
                #[cfg(feature = "transport-shm")]
                shm,
            });
            // Given back where the span was opened by a router over faces of another type, whose
            // list cannot hold this send: it is made here, waiting, as before a span owed any.
            let Some(Owed::Send(send)) = push_owed(owed) else {
                return Ok(());
            };
            let sent = send.send(clock);
            note(sent);
            sent
        }
        Err(Unsent::Failed(error)) => {
            note(Err(error));
            Err(error)
        }
    }
}

/// Owe `owed` to the span open on this thread; given back where none is, or its list is of faces of
/// another type.
fn push_owed<F: FaceIo>(owed: Owed<F>) -> Option<Owed<F>> {
    OWED.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(list) = slot.as_mut() else {
            return Some(owed);
        };
        match list
            .get_or_insert_with(|| Box::new(Vec::<Owed<F>>::new()))
            .downcast_mut::<Vec<Owed<F>>>()
        {
            Some(list) => {
                list.push(owed);
                None
            }
            None => Some(owed),
        }
    })
}

/// Whether the span open on this thread owes a send.
pub(super) fn owes_sends() -> bool {
    OWED.with(|owed| matches!(&*owed.borrow(), Some(Some(_))))
}

/// Owe the look at `left` to the span open on this thread, which owes a send ([`owes_sends`]), or
/// hand it back where the span's list is of another router's faces: that one owes this router
/// nothing, and the look is the caller's.
pub(super) fn owe_left_out<F: FaceIo>(
    left: super::handing_over::PassedGateway,
) -> Option<super::handing_over::PassedGateway> {
    match push_owed::<F>(Owed::LeftOut(left)) {
        Some(Owed::LeftOut(left)) => Some(left),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use wz_session_core::metadata::PushMetadata;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::sample::QosLevel;

    use super::*;

    /// A Put whose congestion control is `congestion`.
    fn put_with(congestion: CongestionControl) -> NetworkMessage {
        let meta = PushMetadata {
            qos: Some(QosLevel::DEFAULT.with_congestion(congestion)),
            ..PushMetadata::default()
        };
        NetworkMessage::Push(Box::new(
            wz_session_core::push_build::build_push_literal_with_meta("demo/owed", b"owed", &meta)
                .expect("build push"),
        ))
    }

    fn request() -> NetworkMessage {
        let key = wz_session_core::wire_key::WireKey::literal("demo/owed").expect("a literal key");
        NetworkMessage::Request(Box::new(
            wz_session_core::request_build::build_request_query(1, key).expect("build request"),
        ))
    }

    /// A span defers every put, whatever its congestion control, and every request, and nothing
    /// else: any other message keeps the send it had, as every send does where no span is open.
    /// Turned red by a span that leaves a request, or a droppable put, to wait inside the tables,
    /// which a chain of one does.
    #[test]
    fn a_span_defers_every_put_and_request_and_no_other_send() {
        let blocking = put_with(CongestionControl::Block);
        let droppable = put_with(CongestionControl::Drop);
        assert!(!defers(&blocking), "no span is open on the thread");
        assert!(!defers(&droppable), "no span is open on the thread");
        assert!(!defers(&request()), "no span is open on the thread");

        let span = Scope::enter(true);
        assert!(sends_apart());
        assert!(defers(&blocking));
        assert!(
            defers(&droppable),
            "a put that may be dropped is owed too: its chain waits between its fragments"
        );
        assert!(defers(&request()));
        let declare = NetworkMessage::Declare(Box::new(
            wz_session_core::lent_control::LentDeclaration::FinalReply { interest_id: 1 }
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .read_back()
                .expect("an answer's end"),
        ));
        assert!(!defers(&declare), "neither a put nor a request");

        drop(span);
        assert!(!defers(&blocking), "the span ended with its scope");
        assert!(!sends_apart(), "and what it said of its put");
    }

    /// A query's span opened inside a publish's is its own: what its links answer is told of it and
    /// not of the publish, whose span goes on as it was once the query's ends. Turned red by a query
    /// that joins the publish, whose sends are made after the callback the query is asked in.
    #[test]
    fn a_span_of_its_own_leaves_the_one_it_was_opened_in_as_it_was() {
        type Face = super::super::test_session::TestFace;
        let publish = Scope::enter(true);
        note(Err(SendWireError::Expired));
        {
            let query = Scope::enter_alone(false);
            assert!(!sends_apart());
            assert!(!owes_sends());
            note(Ok(()));
            let (owed, sends) = query.take::<Face>();
            assert!(owed.is_empty());
            assert_eq!((sends.took, sends.failed), (true, None));
        }
        assert!(sends_apart());
        assert!(defers(&request()));
        let (_, sends) = publish.take::<Face>();
        let expired = Some(SendWireError::Expired);
        assert_eq!((sends.took, sends.failed), (false, expired));
        drop(publish);
        assert!(!defers(&request()), "no span is open on the thread");
    }
}

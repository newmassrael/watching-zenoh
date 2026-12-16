// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A group's send socket as the group's send place reaches it (`wz_session_core::send_place`):
//! the place writes the group's batch and offers it, and the driver hands the datagram to the
//! socket from where it was written, as zenoh-pico's multicast send writes its buffer to the
//! socket (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `static z_result_t _z_transport_tx_send_n_msg_inner(`). What a socket with no room makes of
//! a datagram is the place's: kept for the next write, or waited on, as the session's
//! `multicast-send-hold` policy says.
//!
//! The wait is the host's ([`GroupTxPace`]): its tasks run and the socket's writability is
//! waited on, so a socket that stays full is offered a datagram once a wait, and never twice in a
//! row. The transport's own wait (`GroupTransport::wait_for_room`) is not asked: a stack whose
//! socket can be full but which gives no wait of its own answers it at once, and an offer after
//! such an answer is an offer after none.
//!
//! How the driver reaches the socket is its port's ([`GroupPort`]): the sender of the transport
//! the group's holder placed beside the transmit state (`GroupSender`, the heap profile's, whose
//! senders write from any task), or the transport its holder lends it for the length of a call
//! ([`LentPort`], every profile's, whose one holder steps the group and sends from inside its
//! step). The bytes the batch is written into are the transmit state's ([`GroupBatch`]).

use core::cell::Cell;
use core::ptr::NonNull;

use wz_runtime_coop::group_transport::{GroupSend, GroupTransport};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_session_core::byte_cells::zeroed_bytes;
#[cfg(feature = "fragment-pacing")]
use wz_session_core::fragment_pacing::FragmentPacer;
use wz_session_core::qos::Priority;
use wz_session_core::send_place::{PlaceOffer, PlaceWire, Waited};

#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "codec-push"
))]
use super::GroupSender;
use super::GroupTxPace;

/// The bytes of one datagram of a batch of fixed size: the most a UDP datagram carries over a
/// 1500-byte Ethernet MTU (the IPv4 and UDP headers take 28). A group whose batch is held to it
/// sends a larger message as a fragment chain.
pub const FIXED_DATAGRAM_BYTES: usize = 1500 - 20 - 8;

/// The bytes a group's send place writes its batch into: on the heap, allocated once at the
/// group's join, where the build has one beside no session slot. A build with neither has no
/// task pool, which `wz-runtime-coop` refuses, so it needs no form here.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub(super) type GroupBatch = alloc::boxed::Box<[u8]>;
/// See the heap form of this alias: one datagram of fixed size in a place the image declares
/// (`super::TransmitPlace`), held by the transmit state while it lives.
#[cfg(feature = "session-slot")]
pub(super) type GroupBatch = super::lent_tx::PlacedBatch;

/// The batch of a group whose batch is `len` bytes, or `None` where the heap has no room for it.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub(super) fn try_batch(len: usize) -> Option<GroupBatch> {
    Some(zeroed_bytes(len)?.into_boxed_slice())
}

/// How a group's driver reaches the group's socket.
pub trait GroupPort {
    /// Offer `datagram` to the socket now: what the socket made of it, or `None` where nothing
    /// may be written now (the transport is gone, the session does not hold it open, a send on
    /// this thread has it in hand, or no holder lends it).
    fn send_now(&self, datagram: &[u8]) -> Option<GroupSend>;
}

/// The transport a holder lends for the length of a call ([`LentPort::lend`]), held as an erased
/// pointer and the two sends of its type.
#[derive(Clone, Copy)]
struct Lent {
    at: NonNull<()>,
    try_send: unsafe fn(NonNull<()>, &[u8]) -> GroupSend,
    send: unsafe fn(NonNull<()>, &[u8]),
}

/// The port of a driver whose one holder lends it the group's transport for the length of each
/// call that may send ([`Self::lend`]): a group's pump, which owns the transport, steps the group
/// and sends from inside its step. Outside a lend nothing is written. It holds no pointer that
/// outlives the call, so the driver it is part of keeps nothing of the transport's lifetime and
/// is placed wherever its transmit state is, on the heap or in a place of fixed size.
pub struct LentPort(Cell<Option<Lent>>);

impl LentPort {
    /// A port nothing is lent to.
    pub const fn new() -> Self {
        Self(Cell::new(None))
    }

    /// Run `f` with `transport` lent to the port: what `f` sends through the driver leaves on it.
    /// A lend made inside another lends for its own call, after which the outer one is back.
    pub fn lend<T: GroupTransport, U>(&self, transport: &mut T, f: impl FnOnce() -> U) -> U {
        /// Puts back what was lent before, however the call ends.
        struct Restore<'p>(&'p Cell<Option<Lent>>, Option<Lent>);

        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }

        let lent = Lent {
            at: NonNull::from(transport).cast::<()>(),
            try_send: try_send_lent::<T>,
            send: send_lent::<T>,
        };
        let _restore = Restore(&self.0, self.0.replace(Some(lent)));
        f()
    }

    /// Hand `datagram` to the lent transport's send, which waits as the stack's send does:
    /// whether a transport was lent.
    pub fn send_wait(&self, datagram: &[u8]) -> bool {
        let Some(lent) = self.0.get() else {
            return false;
        };
        // SAFETY: a transport is lent only inside `lend`, whose exclusive borrow of it lasts the
        // call, and nothing else reaches it while it is lent.
        unsafe { (lent.send)(lent.at, datagram) };
        true
    }
}

impl Default for LentPort {
    fn default() -> Self {
        Self::new()
    }
}

impl GroupPort for LentPort {
    fn send_now(&self, datagram: &[u8]) -> Option<GroupSend> {
        let lent = self.0.get()?;
        // SAFETY: as for `send_wait`.
        Some(unsafe { (lent.try_send)(lent.at, datagram) })
    }
}

/// The send of a lent transport of type `T` that answers what the socket made of the datagram.
///
/// # Safety
///
/// `at` is the transport a live `LentPort::lend` lent, of type `T`.
unsafe fn try_send_lent<T: GroupTransport>(at: NonNull<()>, datagram: &[u8]) -> GroupSend {
    // SAFETY: the caller's contract: `at` is an exclusive borrow of a `T` for the lend's length.
    unsafe { at.cast::<T>().as_mut() }.try_send_to_group(datagram)
}

/// The send of a lent transport of type `T` that waits as the stack's send does.
///
/// # Safety
///
/// As for `try_send_lent`.
unsafe fn send_lent<T: GroupTransport>(at: NonNull<()>, datagram: &[u8]) {
    // SAFETY: as for `try_send_lent`.
    unsafe { at.cast::<T>().as_mut() }.send_to_group(datagram);
}

/// A group's socket as its send place reaches it: the port it reaches the socket by (`L`) and
/// the host's wait for the socket's room (`P`).
///
/// A driver that paces the group's fragments (`datagram-fragment-pacing`) refuses a fragment
/// whose gap has not passed on the host's clock as a socket with no room refuses it: the send
/// place keeps it and offers it again (`multicast-send-hold`), or its sender waits out the gap
/// in the host's hold (`GroupTxPace::hold_for`). The place is the group's writer queue, one
/// batch long, so a sender waits only while it holds that fragment.
pub struct GroupLinkDriver<L, P> {
    port: L,
    pace: P,
    /// The pacer as the last datagram the socket took left it.
    #[cfg(feature = "fragment-pacing")]
    pacer: Cell<Option<FragmentPacer>>,
    /// When the fragment the driver last refused for its pacing may leave, until one leaves.
    #[cfg(feature = "fragment-pacing")]
    due_us: Cell<Option<u64>>,
}

/// The driver of a group whose face shares its transport, on the heap: what the group's transmit
/// state sends through (`super::GroupTxCore::driver_over`).
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "codec-push"
))]
pub type GroupDriver<T, P> = GroupLinkDriver<GroupSender<T>, P>;

impl<L, P> GroupLinkDriver<L, P> {
    /// The driver that reaches the socket by `port` and waits on its room with `pace`.
    pub const fn over(port: L, pace: P) -> Self {
        Self {
            port,
            pace,
            #[cfg(feature = "fragment-pacing")]
            pacer: Cell::new(None),
            #[cfg(feature = "fragment-pacing")]
            due_us: Cell::new(None),
        }
    }

    /// Pace the group's fragments with `pacer` from now on, as the session's
    /// `datagram-fragment-pacing` policy says.
    #[cfg(feature = "fragment-pacing")]
    pub fn pace_fragments(&self, pacer: FragmentPacer) {
        self.pacer.set(Some(pacer));
    }

    /// The port the driver reaches the socket by.
    pub fn port(&self) -> &L {
        &self.port
    }

    /// What the driver waits on the socket's room with, whose clock is the group's.
    pub fn pace(&self) -> &P {
        &self.pace
    }
}

// The port's send, and the host's wait for the socket's room, which runs the host's tasks first.
// A failed send loses the datagram and nothing else: a group's next datagram may well leave, so
// the place goes on and its holder counts the loss.
impl<L: GroupPort, P: GroupTxPace> PlaceWire for GroupLinkDriver<L, P> {
    fn offer(&self, datagram: &[u8], _priority: Priority, _reliable: bool) -> PlaceOffer {
        // The pacer is asked on a copy, kept only once the socket took the datagram: a fragment
        // refused, by the gap or by the socket, is asked again as the same fragment.
        #[cfg(feature = "fragment-pacing")]
        let paced = match self.pacer.get() {
            Some(mut pacer) => {
                let now_us = self.pace.now_us();
                let wait_us = pacer.wait_before(datagram, now_us);
                if wait_us != 0 {
                    self.due_us.set(Some(now_us.saturating_add(wait_us)));
                    return PlaceOffer::Full;
                }
                // The due is that of the last refusal alone: a socket's own refusal has none.
                self.due_us.set(None);
                Some((pacer, now_us))
            }
            None => None,
        };
        let offered = match self.port.send_now(datagram) {
            Some(GroupSend::Sent) => PlaceOffer::Sent,
            Some(GroupSend::Full) => PlaceOffer::Full,
            Some(GroupSend::Failed | GroupSend::Lost) => PlaceOffer::Failed,
            None => PlaceOffer::Closed,
        };
        #[cfg(feature = "fragment-pacing")]
        if let (PlaceOffer::Sent, Some((mut pacer, now_us))) = (offered, paced) {
            pacer.wrote(now_us);
            self.pacer.set(Some(pacer));
        }
        offered
    }

    fn wait_room(&self, wait_us: u64) -> Waited {
        // A fragment refused for its gap is waited out in the host's hold, not on the socket,
        // which has room and would answer at once; one whose gap has passed is offered again.
        #[cfg(feature = "fragment-pacing")]
        if let Some(due_us) = self.due_us.get() {
            let left_us = due_us.saturating_sub(self.pace.now_us());
            if left_us == 0 {
                return Waited {
                    room: true,
                    waited_us: 0,
                };
            }
            let (held, took_us) = self.pace.hold_for(left_us.min(wait_us));
            if !held {
                // A host that cannot hold has no wait for a gap, and a send that blocks would
                // spin on a socket that has room. Such a host paces nothing from here on: the
                // open refuses the policy over groups that cannot hold (`GroupJoiner::HOLDS`),
                // so only a holder the open did not judge comes here.
                self.pacer.set(None);
                self.due_us.set(None);
                return Waited {
                    room: true,
                    waited_us: 0,
                };
            }
            return Waited {
                room: took_us >= left_us,
                waited_us: took_us.min(wait_us),
            };
        }
        let started = self.pace.now_us();
        self.pace.pass();
        let room = self.pace.wait_writable(wait_us);
        Waited {
            room,
            waited_us: self.pace.now_us().saturating_sub(started).min(wait_us),
        }
    }

    fn ended(&self) -> bool {
        self.pace.ended()
    }

    #[cfg(feature = "fragment-pacing")]
    fn paced_due_us(&self) -> Option<u64> {
        self.due_us.get()
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;
    use core::cell::Cell;
    use core::net::SocketAddr;

    use wz_runtime_coop::group_transport::{GroupSend, GroupTransport};
    use wz_session_core::qos::Priority;
    use wz_session_core::send_place::{PlaceOffer, PlaceWire};

    use super::super::GroupTxPace;
    use super::{GroupLinkDriver, LentPort};

    /// What the socket took, in order, and what it answers the next offer.
    #[derive(Default)]
    struct Wire {
        seen: Vec<Vec<u8>>,
        answer: Option<GroupSend>,
    }

    impl GroupTransport for Wire {
        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {}

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            true
        }

        fn send_to_group(&mut self, datagram: &[u8]) {
            self.seen.push(datagram.to_vec());
        }

        fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
            let answer = self.answer.unwrap_or(GroupSend::Sent);
            if answer == GroupSend::Sent {
                self.seen.push(datagram.to_vec());
            }
            answer
        }

        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }
    }

    /// A host whose clock moves by `step` at each wait, which frees the socket's room when
    /// `frees`, and whose session ended when `ended`; its passes and waits counted. Where it
    /// `holds`, a hold takes what it is asked on its clock, each hold noted.
    #[derive(Default)]
    struct Host {
        now: Cell<u64>,
        step: u64,
        frees: bool,
        ended: bool,
        passes: Cell<u32>,
        waits: Cell<u32>,
        #[cfg(feature = "fragment-pacing")]
        holds: bool,
        #[cfg(feature = "fragment-pacing")]
        held: core::cell::RefCell<Vec<u64>>,
    }

    impl GroupTxPace for Host {
        fn pass(&self) {
            self.passes.set(self.passes.get() + 1);
        }

        fn now_us(&self) -> u64 {
            self.now.get()
        }

        fn wait_writable(&self, _wait_us: u64) -> bool {
            self.waits.set(self.waits.get() + 1);
            self.now.set(self.now.get() + self.step);
            self.frees
        }

        fn ended(&self) -> bool {
            self.ended
        }

        #[cfg(feature = "fragment-pacing")]
        fn hold_for(&self, wait_us: u64) -> (bool, u64) {
            if !self.holds {
                return (false, 0);
            }
            self.held.borrow_mut().push(wait_us);
            self.now.set(self.now.get() + wait_us);
            (true, wait_us)
        }
    }

    /// A datagram offered while the transport is lent leaves on it as it was written, answered as
    /// the socket answered it; one offered with nothing lent is the closed socket's, sending
    /// nothing, before the lend and after it. Turned red by a port that keeps the transport past
    /// its lend, or an answer of the socket read as another (`PlaceWire::offer`).
    #[test]
    fn a_lent_port_offers_only_while_its_transport_is_lent() {
        let driver = GroupLinkDriver::over(LentPort::new(), Host::default());
        let mut wire = Wire::default();
        assert_eq!(
            driver.offer(&[1], Priority::DEFAULT, true),
            PlaceOffer::Closed,
            "nothing lent yet"
        );
        let sent = driver
            .port()
            .lend(&mut wire, || driver.offer(&[2, 3], Priority::DEFAULT, true));
        assert_eq!(sent, PlaceOffer::Sent);
        for (answer, offered) in [
            (GroupSend::Full, PlaceOffer::Full),
            (GroupSend::Failed, PlaceOffer::Failed),
            (GroupSend::Lost, PlaceOffer::Failed),
        ] {
            wire.answer = Some(answer);
            let got = driver
                .port()
                .lend(&mut wire, || driver.offer(&[9], Priority::DEFAULT, true));
            assert_eq!(got, offered);
        }
        assert_eq!(
            driver.offer(&[4], Priority::DEFAULT, true),
            PlaceOffer::Closed,
            "the lend ended"
        );
        assert_eq!(wire.seen, [vec![2, 3]]);
    }

    /// A lend made inside another sends to its own transport for its call, and the outer one is
    /// lent again after it; the waiting send reaches the lent transport too and reports nothing
    /// lent outside a lend. Turned red by an inner lend that leaves the port empty, or one that
    /// sends to the outer transport.
    #[test]
    fn a_lend_inside_another_is_its_own_and_gives_the_outer_back() {
        let driver = GroupLinkDriver::over(LentPort::new(), Host::default());
        let (mut outer, mut inner) = (Wire::default(), Wire::default());
        driver.port().lend(&mut outer, || {
            assert!(driver.port().send_wait(&[1]));
            let sent = driver
                .port()
                .lend(&mut inner, || driver.offer(&[2], Priority::DEFAULT, true));
            assert_eq!(sent, PlaceOffer::Sent);
            assert_eq!(
                driver.offer(&[3], Priority::DEFAULT, true),
                PlaceOffer::Sent
            );
        });
        assert!(!driver.port().send_wait(&[4]), "nothing lent");
        assert_eq!(outer.seen, [vec![1], vec![3]]);
        assert_eq!(inner.seen, [vec![2]]);
    }

    /// A wait for room runs the host's tasks, then waits on the socket once, and answers whether
    /// room came and how long it took, never past the wait it was allowed; the session's end is
    /// the host's. Turned red by a wait that runs no task, waits twice, or reports a wait longer
    /// than allowed (`PlaceWire::wait_room`).
    #[test]
    fn a_wait_for_room_is_the_hosts_and_reports_what_it_took() {
        let host = Host {
            step: 30,
            frees: true,
            ..Host::default()
        };
        let driver = GroupLinkDriver::over(LentPort::new(), host);
        let waited = driver.wait_room(100);
        assert!(waited.room);
        assert_eq!(waited.waited_us, 30);
        let capped = driver.wait_room(10);
        assert_eq!(capped.waited_us, 10, "no more than it was allowed");
        let host = &driver.pace;
        assert_eq!((host.passes.get(), host.waits.get()), (2, 2));
        assert!(!driver.ended());

        let ended = GroupLinkDriver::over(
            LentPort::new(),
            Host {
                ended: true,
                ..Host::default()
            },
        );
        assert!(ended.ended());
        assert!(!ended.wait_room(5).room);
    }

    /// The driver of a group that paces its fragments, `burst` back to back then `gap_us`, over
    /// `host`, its clock at 10 000 us.
    #[cfg(feature = "fragment-pacing")]
    fn paced(host: Host, burst: u32, gap_us: u64) -> GroupLinkDriver<LentPort, Host> {
        let driver = GroupLinkDriver::over(LentPort::new(), host);
        driver.pace_fragments(wz_session_core::fragment_pacing::FragmentPacer::new(
            burst, gap_us,
        ));
        driver.pace().now.set(10_000);
        driver
    }

    /// The header of a transport Fragment, and of a Frame.
    #[cfg(feature = "fragment-pacing")]
    const FRAGMENT: u8 = 0x06;
    #[cfg(feature = "fragment-pacing")]
    const FRAME: u8 = 0x05;

    /// A paced driver offers a burst of fragments to the socket back to back and refuses the next
    /// as a full socket would, nothing sent, until the gap has passed on the host's clock since
    /// the last write, telling when; a datagram that is not a fragment is never refused. Turned
    /// red by a driver that sends a fragment whose wait is not spent (`PlaceWire::offer`'s test
    /// of the pacer), or one that keeps the pacer of a datagram the socket did not take.
    #[cfg(feature = "fragment-pacing")]
    #[test]
    fn a_paced_driver_refuses_a_fragment_past_its_burst_until_the_gap() {
        let driver = paced(Host::default(), 2, 1_000);
        let mut wire = Wire::default();
        let offer = |wire: &mut Wire, datagram: [u8; 2]| {
            driver
                .port()
                .lend(wire, || driver.offer(&datagram, Priority::DEFAULT, true))
        };
        assert_eq!(offer(&mut wire, [FRAGMENT, 1]), PlaceOffer::Sent);
        assert_eq!(offer(&mut wire, [FRAGMENT, 2]), PlaceOffer::Sent);
        assert_eq!(
            offer(&mut wire, [FRAME, 9]),
            PlaceOffer::Sent,
            "never refused"
        );
        assert_eq!(
            offer(&mut wire, [FRAGMENT, 3]),
            PlaceOffer::Sent,
            "a frame ended the run"
        );
        assert_eq!(offer(&mut wire, [FRAGMENT, 4]), PlaceOffer::Sent);
        assert_eq!(
            offer(&mut wire, [FRAGMENT, 5]),
            PlaceOffer::Full,
            "past the burst"
        );
        assert_eq!(driver.paced_due_us(), Some(11_000));
        driver.pace().now.set(10_999);
        assert_eq!(
            offer(&mut wire, [FRAGMENT, 5]),
            PlaceOffer::Full,
            "a microsecond early"
        );
        driver.pace().now.set(11_000);
        assert_eq!(
            offer(&mut wire, [FRAGMENT, 5]),
            PlaceOffer::Sent,
            "at its due"
        );
        assert_eq!(driver.paced_due_us(), None);
        let tags: Vec<u8> = wire.seen.iter().map(|datagram| datagram[1]).collect();
        assert_eq!(tags, [1, 2, 9, 3, 4, 5]);
    }

    /// A wait for room behind a fragment refused for its gap is the host's hold to the due, not a
    /// wait on the socket: answered with room once the hold took the rest of the gap, without
    /// room past the wait allowed; once the gap has passed it answers room at once. A host that
    /// cannot hold is answered room at once and paced no more, the fragment leaving at its next
    /// offer, so a send that blocks does not spin. Turned red by a wait on the socket's room for
    /// a gap (`PlaceWire::wait_room`), one that answers room before the due, or a host that
    /// cannot hold left refused.
    #[cfg(feature = "fragment-pacing")]
    #[test]
    fn a_paced_driver_waits_out_the_gap_in_the_hosts_hold() {
        let refused = |host: Host| {
            let driver = paced(host, 1, 1_000);
            let mut wire = Wire::default();
            for (tag, offered) in [(1, PlaceOffer::Sent), (2, PlaceOffer::Full)] {
                let got = driver.port().lend(&mut wire, || {
                    driver.offer(&[FRAGMENT, tag], Priority::DEFAULT, true)
                });
                assert_eq!(got, offered);
            }
            driver
        };
        let holding = || Host {
            holds: true,
            ..Host::default()
        };

        let driver = refused(holding());
        let short = driver.wait_room(400);
        assert_eq!(
            (short.room, short.waited_us),
            (false, 400),
            "past the wait allowed"
        );
        let rest = driver.wait_room(5_000);
        assert_eq!(
            (rest.room, rest.waited_us),
            (true, 600),
            "the rest of the gap"
        );
        assert_eq!(*driver.pace().held.borrow(), [400, 600]);
        assert_eq!(driver.pace().waits.get(), 0, "the socket was not waited on");
        let due = driver.wait_room(5_000);
        assert_eq!(
            (due.room, due.waited_us),
            (true, 0),
            "due: offered again at once"
        );

        let driver = refused(Host::default());
        let none = driver.wait_room(5_000);
        assert_eq!(
            (none.room, none.waited_us),
            (true, 0),
            "a host that cannot hold"
        );
        assert_eq!(driver.paced_due_us(), None);
        let mut wire = Wire::default();
        for tag in [2, 3] {
            let got = driver.port().lend(&mut wire, || {
                driver.offer(&[FRAGMENT, tag], Priority::DEFAULT, true)
            });
            assert_eq!(got, PlaceOffer::Sent, "paced no more");
        }
        assert_eq!(driver.pace().waits.get(), 0, "the socket was not waited on");
    }
}

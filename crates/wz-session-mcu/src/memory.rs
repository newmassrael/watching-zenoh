// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An in-memory UDP network, for testing the session shell without a stack.
//!
//! The shell is written once for every network stack, so it has to be tested
//! against something that is none of them. Before this module its tests ran on
//! lwIP, which made "the admin node works" and "the admin node works on lwIP" the
//! same claim and left no way to tell them apart. This network has no socket, no
//! thread and no clock: an end is a queue keyed by address and port, a send
//! pushes onto the queue of the end it names, and a receive pops from its own.
//!
//! It keeps the behaviour of a real UDP link that the shell depends on and
//! nothing else: a link's peer is fixed once known
//! (`wz_session_core::datagram_peer`), an acceptor's by the first `InitSyn` it
//! takes, and the session reads that peer's datagrams only; a datagram for an end nobody bound is
//! dropped without an error; a port is bound by one end at a time and is free
//! again when that end is dropped (the admin node binds its listen port anew when
//! an accepted session ends).
//!
//! It lends its session the outbound storage a frame is encoded into, as every link of the
//! cooperative runtime does (`wz_runtime_coop::link_storage`): a session built to send only from
//! memory its link lends (`wz-session-core`'s `tx-lend-only`, the C library's build) has no other
//! way to send, so an end that lent nothing could not carry a handshake for it.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::net::{IpAddr, SocketAddr};

use wz_runtime_coop::ip_link::{owned_link, OwnedLink};
use wz_runtime_coop::link_cells::{CellRc, OneTask};
use wz_runtime_coop::link_storage::TxRegion;
use wz_runtime_coop::session_drive::{
    AfterUnit, BodyPlace, HeldUnit, LinkProto, Locator, OpenedBody, OpenedLink,
    SessionDatagramLink, SessionLinks,
};
use wz_session_core::datagram_peer::{ForeignCounts, PeerBinding};
use wz_session_core::link::{
    BoxedLinkDriver, LinkDropCause, LinkEnds, LinkSendOutcome, TxLent, TxSlot, DEFAULT_LINK_MTU,
};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;
use wz_session_core::transport_refusal::LinkOpenError;

/// One datagram waiting at an end: who sent it and what it carries.
struct Waiting {
    from: SocketAddr,
    bytes: Vec<u8>,
}

/// The first port an initiator is given, the start of the ephemeral range.
const FIRST_EPHEMERAL_PORT: u16 = 49152;

/// The datagrams waiting at each bound end, by the address and port it is bound on.
type Queues = BTreeMap<SocketAddr, VecDeque<Waiting>>;

/// How many frames of the longest an end's ring holds at once: a batching session holds one open
/// while it encodes the next message that does not join it into another.
const TX_SLOTS: usize = 2;

/// A network of in-memory ends. Shared by `Rc`: every end holds the network it
/// was bound on.
pub struct MemoryNetwork {
    queues: RefCell<Queues>,
    next_ephemeral: Cell<u16>,
}

impl MemoryNetwork {
    /// A network with nothing bound.
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            queues: RefCell::new(BTreeMap::new()),
            next_ephemeral: Cell::new(FIRST_EPHEMERAL_PORT),
        })
    }

    /// Bind an end at `local`, sending to `peer` (`None` for an acceptor, which
    /// learns its peer from the first `InitSyn` it takes). Refused when something is
    /// already bound there.
    pub fn bind(
        self: &Rc<Self>,
        local: SocketAddr,
        peer: Option<SocketAddr>,
    ) -> Result<CellRc<MemoryEnd>, LinkOpenError> {
        let mut queues = self.queues.borrow_mut();
        if queues.contains_key(&local) {
            return Err(LinkOpenError::Exhausted);
        }
        self.claim(&mut queues, local, peer)
    }

    /// Bind an end on `addr` at a port nobody holds, taken from the ephemeral
    /// range, sending to `peer`. The port is found and claimed under one borrow of
    /// the network, so no value that could go stale between the two is ever
    /// handed out: what comes back is an end that already owns its port.
    pub fn bind_ephemeral(
        self: &Rc<Self>,
        addr: IpAddr,
        peer: Option<SocketAddr>,
    ) -> Result<CellRc<MemoryEnd>, LinkOpenError> {
        let mut queues = self.queues.borrow_mut();
        let port = self
            .next_unclaimed_port(&queues, addr)
            .ok_or(LinkOpenError::Exhausted)?;
        self.claim(&mut queues, SocketAddr::new(addr, port), peer)
    }

    /// Register `local`'s queue and build the end that owns it. The caller has
    /// checked, under the borrow it passes in, that nothing is bound there.
    /// [`LinkOpenError::Exhausted`] when the heap has no room for the end, `local` left unbound.
    fn claim(
        self: &Rc<Self>,
        queues: &mut Queues,
        local: SocketAddr,
        peer: Option<SocketAddr>,
    ) -> Result<CellRc<MemoryEnd>, LinkOpenError> {
        // The end's cell is had before its port is registered, so a refused one leaves the network
        // as it was, and the end is written where it stays.
        let cell = CellRc::<MemoryEnd>::claim(None).ok_or(LinkOpenError::Exhausted)?;
        queues.insert(local, VecDeque::new());
        let end = MemoryEnd {
            net: self.clone(),
            local,
            binding: match peer {
                Some(peer) => PeerBinding::dialled(peer),
                None => PeerBinding::accepting(),
            },
            tx: TxRegion::heap(TX_SLOTS, DEFAULT_LINK_MTU),
        };
        cell.made(|at| at.write(end))
            .ok_or(LinkOpenError::Exhausted)
    }

    /// The next port on `addr`, from the ephemeral range, that `queues` does not
    /// hold. Only [`Self::bind_ephemeral`] calls it, with the borrow it then
    /// claims under.
    fn next_unclaimed_port(&self, queues: &Queues, addr: IpAddr) -> Option<u16> {
        const EPHEMERAL_SPAN: u16 = u16::MAX - FIRST_EPHEMERAL_PORT;
        for _ in 0..=EPHEMERAL_SPAN {
            let port = self.next_ephemeral.get();
            // The range ends at the last port and starts again at its first.
            self.next_ephemeral
                .set(port.checked_add(1).unwrap_or(FIRST_EPHEMERAL_PORT));
            if !queues.contains_key(&SocketAddr::new(addr, port)) {
                return Some(port);
            }
        }
        None
    }

    /// Put `bytes` at the end bound on `to` as a datagram `from` sent it: what a peer writes that
    /// no session of this build does.
    #[cfg(all(
        test,
        feature = "dial",
        feature = "held-sessions",
        not(feature = "session-slot")
    ))]
    pub(crate) fn put_at(&self, from: SocketAddr, to: SocketAddr, bytes: &[u8]) {
        self.queues
            .borrow_mut()
            .get_mut(&to)
            .expect("an end is bound there")
            .push_back(Waiting {
                from,
                bytes: bytes.to_vec(),
            });
    }

    /// How many datagrams are waiting at `at`, for a test that asserts a send
    /// reached an end nobody has read yet.
    pub fn waiting_at(&self, at: SocketAddr) -> usize {
        self.queues.borrow().get(&at).map_or(0, VecDeque::len)
    }
}

/// One end of a link on a [`MemoryNetwork`]: the session's outbound sink and the
/// drive loop's inbound pump in one object, as Zephyr's socket driver is.
pub struct MemoryEnd {
    net: Rc<MemoryNetwork>,
    local: SocketAddr,
    binding: PeerBinding<SocketAddr>,
    /// The end's outbound ring, allocated with it: each frame is held to the whole frame the end
    /// advertises it carries (`link_mtu`), so no frame the session may build is refused for want
    /// of room once the frames before it have left.
    tx: TxRegion,
}

impl MemoryEnd {
    /// Where this end sends, once it has a peer.
    pub fn peer(&self) -> Option<SocketAddr> {
        self.binding.peer()
    }

    /// The datagrams this end has discarded for not being its peer's.
    pub fn foreign(&self) -> ForeignCounts {
        self.binding.foreign()
    }

    /// This end's own address and port.
    pub fn local(&self) -> SocketAddr {
        self.local
    }
}

impl Drop for MemoryEnd {
    fn drop(&mut self) {
        self.net.queues.borrow_mut().remove(&self.local);
    }
}

impl BoxedLinkDriver for MemoryEnd {
    fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        let Some(peer) = self.binding.peer() else {
            // No peer yet: an acceptor has nothing to answer.
            return LinkSendOutcome::Dropped(LinkDropCause::WriterGone);
        };
        // A datagram for an end nobody bound is dropped silently, as UDP does.
        if let Some(queue) = self.net.queues.borrow_mut().get_mut(&peer) {
            queue.push_back(Waiting {
                from: self.local,
                bytes: bytes.to_vec(),
            });
        }
        LinkSendOutcome::Sent
    }

    fn tx_lend(&self, want: usize, _priority: Priority) -> Option<TxLent> {
        // A datagram carries no framing of the link's own, so the frame starts at the record's
        // front.
        self.tx.lend(want, 0)
    }

    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        _priority: Priority,
    ) -> LinkSendOutcome {
        // A datagram leaves whole and at once, out of its turn, as a socket takes it.
        self.tx
            .send_now(slot, start, len, |frame| {
                self.send_blocking(frame, reliability)
            })
            .unwrap_or(LinkSendOutcome::Dropped(LinkDropCause::Oversize))
    }

    fn tx_slot_abort(&self, slot: TxSlot) {
        self.tx.abort(slot);
    }

    fn open_blocking(&self) {}

    fn close(&self, _: wz_session_core::link::CloseWait) {}

    // None until the peer is known; the addresses are lent as they are.
    fn link_ends(&self) -> Option<LinkEnds<'_>> {
        let peer = self.binding.peer()?;
        Some(LinkEnds::ip(LinkProto::Udp.kind(), self.local, peer))
    }
}

impl SessionDatagramLink for MemoryEnd {
    fn service(&self) {}

    // The datagram lies in the queue entry it arrived in, at the head until the session is done with
    // it: what the session sends meanwhile is pushed behind it.
    fn next_unit(&self) -> Option<HeldUnit> {
        let mut queues = self.net.queues.borrow_mut();
        let queue = queues.get_mut(&self.local)?;
        loop {
            let waiting = queue.front()?;
            // The peer's datagrams only; the InitSyn that binds an acceptor is
            // how it learns its peer, and anyone else's is let go.
            if self.binding.admit(waiting.from, &waiting.bytes).is_taken() {
                // SAFETY: the entry's bytes lie on the heap, moved and written by none, until
                // `unit_over` takes it or the end is dropped with its queue.
                return Some(unsafe { HeldUnit::at(&waiting.bytes, 0) });
            }
            queue.pop_front();
        }
    }

    fn unit_over(&self, _unit: HeldUnit, after: AfterUnit) -> bool {
        let kept = after == AfterUnit::Keep;
        if !kept {
            if let Some(queue) = self.net.queues.borrow_mut().get_mut(&self.local) {
                queue.pop_front();
            }
        }
        kept
    }
}

/// A host on a [`MemoryNetwork`]: the [`SessionLinks`] a node under test opens
/// its links through, bound at one address. Each end is opened as itself, its session's sink its
/// one owner and its pump a reference that counts nothing, so its session counts nothing on it
/// (`wz_runtime_coop::owned_session`).
pub struct MemoryLinks {
    net: Rc<MemoryNetwork>,
    host: IpAddr,
}

impl MemoryLinks {
    /// The links of the host at `host` on `net`.
    pub fn new(net: Rc<MemoryNetwork>, host: impl Into<IpAddr>) -> Self {
        Self {
            net,
            host: host.into(),
        }
    }

    /// The network this host is on.
    pub fn network(&self) -> &Rc<MemoryNetwork> {
        &self.net
    }

    /// The two handles on `end`, an end the network made just now: the sink, its one owner, and
    /// the pump, a reference. A shared end is refused as a link the network has no room for.
    fn opened(
        end: CellRc<MemoryEnd>,
    ) -> Result<OpenedLink<OwnedLink<MemoryEnd, OneTask>>, LinkOpenError> {
        owned_link(end).map_err(|_| LinkOpenError::Exhausted)
    }

    /// The end of a link dialled to `to`, on a port nobody holds. The network carries datagrams,
    /// as the UDP link it stands in for does: any other locator is refused.
    fn dial_end(&self, to: Locator) -> Result<CellRc<MemoryEnd>, LinkOpenError> {
        let Some(ip) = to.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        if ip.proto != LinkProto::Udp {
            return Err(LinkOpenError::Unsupported);
        }
        self.net.bind_ephemeral(self.host, Some(ip.at))
    }
}

impl SessionLinks for MemoryLinks {
    // The network keeps each end in the cell it made, so the holder keeps the end's owner.
    type Body = OpenedBody<Self::Pump>;

    type Pump = OwnedLink<MemoryEnd, OneTask>;

    type Dial = wz_runtime_coop::session_drive::Dialled<Self::Body>;

    // A memory link joins no group and listens on no port.
    type Group = wz_runtime_coop::group_transport::NoGroup;

    type Listener = wz_runtime_coop::session_drive::NoListener<Self::Body>;

    wz_runtime_coop::with_heap_link_seams! {
        // Its links name no handle a thread outside them could wait on.
        type Waits = wz_runtime_coop::session_drive::NoWaits;

        fn waits(&self) -> wz_runtime_coop::session_drive::NoWaits {
            wz_runtime_coop::session_drive::NoWaits
        }
    }

    #[cfg(feature = "alloc")]
    fn groups_apart(&self) -> wz_runtime_coop::group_transport::GroupsApart {
        wz_runtime_coop::group_transport::GroupsApart::ByNothing
    }

    fn open_acceptor_in(
        &self,
        port: u16,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        let end = self.net.bind(SocketAddr::new(self.host, port), None)?;
        OpenedBody::write_opened(place, Self::opened(end)?)
    }

    fn open_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        OpenedBody::write_opened(place, Self::opened(self.dial_end(to)?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::link::LinkEndsText;

    const HOST_A: [u8; 4] = [10, 0, 0, 1];
    const HOST_B: [u8; 4] = [10, 0, 0, 2];

    /// The next datagram `link` lends, copied out for the test to read.
    fn lent<L: SessionDatagramLink + ?Sized>(link: &L) -> Option<Vec<u8>> {
        let mut got = None;
        link.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
        got
    }

    /// An `InitSyn` header and a byte of body: what binds an accepting end.
    const SYN: &[u8] = &[0x01, 0x09];

    /// A datagram reaches the end it names, an acceptor answers the source of
    /// the InitSyn that bound it, and the link's two ends are that pair.
    #[test]
    fn a_datagram_reaches_its_end_and_an_acceptor_answers_who_spoke() {
        let net = MemoryNetwork::new();
        let accepting = MemoryLinks::new(net.clone(), HOST_A)
            .open_acceptor(7447)
            .expect("bind");
        let dialling = MemoryLinks::new(net.clone(), HOST_B)
            .open_initiator(Locator::udp(SocketAddr::from((HOST_A, 7447))))
            .expect("open");

        std::assert!(lent(accepting.pump()).is_none(), "CONTROL: quiet");
        std::assert!(
            accepting.sink().link_endpoints().is_none(),
            "an acceptor has no link until a peer speaks"
        );

        std::assert!(wz_session_core::datagram_peer::is_init_syn(SYN));
        std::assert!(matches!(
            dialling.sink().send_blocking(SYN, Reliability::Reliable),
            LinkSendOutcome::Sent
        ));
        std::assert_eq!(lent(accepting.pump()), Some(SYN.to_vec()));
        let link = accepting
            .sink()
            .link_endpoints()
            .expect("the InitSyn bound it");
        std::assert_eq!(link.src, "udp/10.0.0.1:7447");
        std::assert!(link.dst.starts_with("udp/10.0.0.2:"), "{}", link.dst);

        std::assert!(matches!(
            accepting
                .sink()
                .send_blocking(b"world", Reliability::Reliable),
            LinkSendOutcome::Sent
        ));
        std::assert_eq!(lent(dialling.pump()), Some(b"world".to_vec()));
    }

    /// An end the heap has no room for is refused as a network with no port left, and leaves the
    /// port unbound: the same bind with the heap's room takes it. Turned red by a claim that
    /// registers the port before it has the end's cell, or ends the process on the refusal.
    #[test]
    fn an_end_the_heap_has_no_room_for_is_exhausted_and_leaves_its_port_free() {
        let net = MemoryNetwork::new();
        let at = SocketAddr::from((HOST_A, 7450));
        let refused = crate::test_heap::refused(|| net.bind(at, None).err());
        std::assert!(matches!(refused, Some(LinkOpenError::Exhausted)));
        std::assert!(
            net.bind(at, None).is_ok(),
            "the refused bind left the port to the next"
        );

        let ephemeral =
            crate::test_heap::refused(|| net.bind_ephemeral(HOST_B.into(), Some(at)).err());
        std::assert!(matches!(ephemeral, Some(LinkOpenError::Exhausted)));
    }

    /// An end lends its ring for a frame to be encoded into: a lent frame reaches the peer as the
    /// bytes the session wrote, a frame is held to the MTU, room given back is lent again, and with
    /// the ring full the end lends none, which a lend-only session counts as a refusal.
    #[test]
    fn a_frame_written_into_a_lent_slot_reaches_the_peer_and_the_slots_are_bounded() {
        let net = MemoryNetwork::new();
        let accepting = MemoryLinks::new(net.clone(), HOST_A)
            .open_acceptor(7447)
            .expect("bind");
        let dialling = MemoryLinks::new(net.clone(), HOST_B)
            .open_initiator(Locator::udp(SocketAddr::from((HOST_A, 7447))))
            .expect("open");

        let given = dialling
            .sink()
            .tx_lend(SYN.len(), Priority::Data)
            .expect("an end lends a record");
        std::assert_eq!(
            given.grant.headroom,
            0,
            "a datagram has no framing of its own"
        );
        std::assert_eq!(given.len, SYN.len(), "a record is as long as asked");
        // SAFETY: the record was lent to this test alone and is `given.len` bytes long, `SYN`'s.
        unsafe { core::ptr::copy_nonoverlapping(SYN.as_ptr(), given.base, SYN.len()) };
        std::assert!(matches!(
            dialling.sink().tx_slot_send(
                given.grant.slot,
                0,
                SYN.len(),
                Reliability::Reliable,
                Priority::Data
            ),
            LinkSendOutcome::Sent
        ));
        std::assert_eq!(lent(accepting.pump()), Some(SYN.to_vec()));

        let first = dialling
            .sink()
            .tx_lend(DEFAULT_LINK_MTU + 1, Priority::Data);
        let second = dialling.sink().tx_lend(DEFAULT_LINK_MTU, Priority::Data);
        std::assert_eq!(
            first.as_ref().map(|lent| lent.len),
            Some(DEFAULT_LINK_MTU),
            "a frame is held to the MTU"
        );
        std::assert!(second.is_some(), "the ring holds two frames of the longest");
        std::assert!(
            dialling.sink().tx_lend(1, Priority::Data).is_none(),
            "with the ring full none is lent"
        );
        dialling
            .sink()
            .tx_slot_abort(first.expect("lent").grant.slot);
        std::assert!(
            dialling.sink().tx_lend(1, Priority::Data).is_some(),
            "room given back is lent again"
        );
        std::assert!(matches!(
            dialling.sink().tx_slot_send(
                second.expect("lent").grant.slot,
                DEFAULT_LINK_MTU,
                1,
                Reliability::Reliable,
                Priority::Data
            ),
            LinkSendOutcome::Dropped(LinkDropCause::Oversize)
        ));
    }

    /// The rule a real link keeps: once bound, the acceptor's session reads its
    /// peer only, and a datagram from another end neither reaches it nor moves
    /// where its replies go.
    #[test]
    fn a_bound_acceptor_lets_a_strangers_datagram_go_and_keeps_answering_its_peer() {
        let net = MemoryNetwork::new();
        let accepting = MemoryLinks::new(net.clone(), HOST_A)
            .open_acceptor(7447)
            .expect("bind");
        let to_acceptor = Locator::udp(SocketAddr::from((HOST_A, 7447)));
        let peer = MemoryLinks::new(net.clone(), HOST_B)
            .open_initiator(to_acceptor)
            .expect("open");
        let stranger = MemoryLinks::new(net.clone(), [10, 0, 0, 3])
            .open_initiator(to_acceptor)
            .expect("open");

        let send = |from: &OpenedLink<OwnedLink<MemoryEnd, OneTask>>, bytes: &[u8]| {
            std::assert!(matches!(
                from.sink().send_blocking(bytes, Reliability::Reliable),
                LinkSendOutcome::Sent
            ));
        };
        send(&stranger, b"early");
        send(&peer, SYN);
        std::assert_eq!(lent(accepting.pump()), Some(SYN.to_vec()));
        std::assert_eq!(accepting.sink().peer(), Some(peer.sink().local()));

        send(&stranger, b"stray");
        send(&stranger, SYN);
        std::assert!(lent(accepting.pump()).is_none());
        send(&accepting, b"reply");
        std::assert_eq!(lent(peer.pump()), Some(b"reply".to_vec()));
        std::assert!(lent(stranger.pump()).is_none());
        std::assert_eq!(
            accepting.sink().foreign(),
            ForeignCounts {
                strays: 2,
                refused: 1,
                cut: 0
            }
        );
    }

    /// A port is one end's until that end is dropped, a datagram for nobody is
    /// dropped without an error, and an initiator is given a port nobody holds.
    #[test]
    fn a_port_is_freed_when_its_end_is_dropped_and_a_lost_datagram_is_silent() {
        let net = MemoryNetwork::new();
        let links = MemoryLinks::new(net.clone(), HOST_A);
        let first = links.open_acceptor(7447).expect("bind");
        std::assert!(links.open_acceptor(7447).is_err(), "taken while it lives");
        drop(first);
        std::assert!(links.open_acceptor(7447).is_ok(), "free once it is dropped");

        let discard = SocketAddr::from((HOST_B, 9));
        let out = links.open_initiator(Locator::udp(discard)).expect("open");
        std::assert!(matches!(
            out.sink().send_blocking(b"x", Reliability::Reliable),
            LinkSendOutcome::Sent
        ));
        std::assert_eq!(net.waiting_at(discard), 0, "nobody bound there");

        let second = links.open_initiator(Locator::udp(discard)).expect("open");
        std::assert!(
            matches!(
                links.open_initiator(Locator::tcp(discard)),
                Err(LinkOpenError::Unsupported)
            ),
            "a network of datagrams has no stream to give"
        );
        std::assert_ne!(out.sink().local().port(), second.sink().local().port());
    }

    /// The network names an IPv6 end in zenoh's bracketed text and carries its datagrams as
    /// any other's.
    #[test]
    fn an_ipv6_host_dials_an_ipv6_acceptor_and_both_ends_are_named_in_brackets() {
        use core::net::Ipv6Addr;
        let net = MemoryNetwork::new();
        let accepting = MemoryLinks::new(net.clone(), Ipv6Addr::LOCALHOST)
            .open_acceptor(7447)
            .expect("bind");
        let dialling = MemoryLinks::new(net.clone(), Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 2))
            .open_initiator(Locator::udp(SocketAddr::from((Ipv6Addr::LOCALHOST, 7447))))
            .expect("open");
        std::assert!(matches!(
            dialling.sink().send_blocking(SYN, Reliability::Reliable),
            LinkSendOutcome::Sent
        ));
        std::assert_eq!(lent(accepting.pump()), Some(SYN.to_vec()));
        let link = accepting
            .sink()
            .link_endpoints()
            .expect("the InitSyn bound it");
        std::assert_eq!(link.src, "udp/[::1]:7447");
        std::assert!(link.dst.starts_with("udp/[fd00::2]:"), "{}", link.dst);
    }

    /// An initiator's port is one nobody holds, wherever the counter stands: it
    /// steps over a port an acceptor took inside the ephemeral range, and after
    /// the last port it comes back round to the start of the range.
    #[test]
    fn an_initiator_gets_a_free_port_stepping_over_taken_ones_and_wrapping() {
        let net = MemoryNetwork::new();
        let links = MemoryLinks::new(net.clone(), HOST_A);
        let peer = Locator::udp(SocketAddr::from((HOST_B, 9)));

        let _taken = links
            .open_acceptor(FIRST_EPHEMERAL_PORT)
            .expect("bind inside the range");
        let first = links.open_initiator(peer).expect("open");
        std::assert_eq!(
            first.sink().local().port(),
            FIRST_EPHEMERAL_PORT + 1,
            "steps over the taken port"
        );

        net.next_ephemeral.set(u16::MAX);
        let last = links.open_initiator(peer).expect("open");
        std::assert_eq!(last.sink().local().port(), u16::MAX);
        drop(first);
        let wrapped = links.open_initiator(peer).expect("open");
        std::assert_eq!(
            wrapped.sink().local().port(),
            FIRST_EPHEMERAL_PORT + 1,
            "back to the start of the range, past the port still taken there"
        );
    }

    /// An end is held by its session's sink alone: the pump reads the end the sink owns, and the
    /// port is free again once the sink goes, the pump holding nothing. CONTROL: a second bind of
    /// the port while the end stands is refused. A stream is refused. Turned red by links that
    /// count their pump, or an owner that leaves its port bound.
    #[test]
    fn an_owned_end_is_let_go_by_its_sink_and_frees_its_port() {
        let net = MemoryNetwork::new();
        let links = MemoryLinks::new(net, HOST_A);
        let held = links.open_acceptor(7449).expect("the first bind");
        std::assert!(
            matches!(links.open_acceptor(7449), Err(LinkOpenError::Exhausted)),
            "CONTROL: a second bind of the same port"
        );
        // SAFETY: the copy is read while `held`, which holds its sink, lives.
        let pumped = unsafe { held.pump().reference() };
        std::assert!(
            core::ptr::eq(
                wz_runtime_coop::link_cells::CellRef::as_ptr(&pumped),
                core::ptr::from_ref(&**held.sink())
            ),
            "the pump reads the end the sink owns"
        );
        // The pump, a reference, goes with the rest of the opened link here; the sink is kept.
        let sink = held.into_sink();
        std::assert!(
            matches!(links.open_acceptor(7449), Err(LinkOpenError::Exhausted)),
            "the pump's reference let nothing go"
        );
        drop(sink);
        std::assert!(
            links.open_acceptor(7449).is_ok(),
            "the port is free once the sink is dropped"
        );
        std::assert!(matches!(
            links.open_initiator(Locator::tcp(SocketAddr::from((HOST_B, 7447)))),
            Err(LinkOpenError::Unsupported)
        ));
    }
}

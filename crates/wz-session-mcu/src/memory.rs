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
use core::cell::{Cell, RefCell, UnsafeCell};
use core::net::{IpAddr, SocketAddr};

use wz_runtime_coop::ip_link::{owned_link, OwnedLink};
use wz_runtime_coop::link_cells::{CellRc, OneTask};
use wz_runtime_coop::link_storage::{TxLender, TxStore};
use wz_runtime_coop::session_drive::{
    LinkOpenError, LinkProto, Locator, OpenedLink, SessionDatagramLink, SessionLinks,
};
use wz_session_core::datagram_peer::{ForeignCounts, PeerBinding};
use wz_session_core::link::{
    BoxedLinkDriver, LinkDropCause, LinkEnds, LinkSendOutcome, RxFrame, TxSlot, TxSlotGrant,
    DEFAULT_LINK_MTU,
};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;

/// One datagram waiting at an end: who sent it and what it carries.
struct Waiting {
    from: SocketAddr,
    bytes: Vec<u8>,
}

/// The first port an initiator is given, the start of the ephemeral range.
const FIRST_EPHEMERAL_PORT: u16 = 49152;

/// The datagrams waiting at each bound end, by the address and port it is bound on.
type Queues = BTreeMap<SocketAddr, VecDeque<Waiting>>;

/// How many outbound slots an end lends: a batching session holds one open while it encodes the
/// next message that does not join it into another.
const TX_SLOTS: usize = 2;

/// The bytes of an end's outbound storage: its slots, each of the default link bound.
const TX_BYTES: usize = TX_SLOTS * DEFAULT_LINK_MTU;

/// An end's outbound storage: [`TX_SLOTS`] slots of the default link bound, allocated with the end.
/// Each slot is the whole frame the end advertises it carries (`link_mtu`), so no frame the session
/// may build is refused for want of room.
struct MemoryTx(Vec<UnsafeCell<u8>>);

impl MemoryTx {
    fn new() -> Self {
        Self((0..TX_BYTES).map(|_| UnsafeCell::new(0)).collect())
    }
}

impl TxStore for MemoryTx {
    fn slots(&self) -> usize {
        TX_SLOTS
    }

    fn slot_len(&self) -> usize {
        DEFAULT_LINK_MTU
    }

    fn slot_base(&self, slot: usize) -> *mut u8 {
        // `UnsafeCell<u8>` is a `u8`, and a pointer to a cell may be written through.
        self.0
            .as_ptr()
            .cast::<u8>()
            .cast_mut()
            .wrapping_add(slot.saturating_mul(DEFAULT_LINK_MTU))
    }
}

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
            tx: TxLender::new(MemoryTx::new()),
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
    tx: TxLender<MemoryTx>,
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

    fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
        // A datagram carries no framing of the link's own, so the frame starts at the slot's front.
        self.tx.acquire(0)
    }

    fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        self.tx.storage(slot)
    }

    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        _priority: Priority,
    ) -> LinkSendOutcome {
        match self.tx.take(slot, start, len) {
            Some(frame) => self.send_blocking(frame, reliability),
            None => LinkSendOutcome::Dropped(LinkDropCause::Oversize),
        }
    }

    fn tx_slot_abort(&self, slot: TxSlot) {
        self.tx.release(slot);
    }

    fn open_blocking(&self) {}

    fn close_blocking(&self) {}

    // None until the peer is known; the addresses are lent as they are.
    fn link_ends(&self) -> Option<LinkEnds<'_>> {
        let peer = self.binding.peer()?;
        Some(LinkEnds::ip(LinkProto::Udp.kind(), self.local, peer))
    }
}

impl SessionDatagramLink for MemoryEnd {
    fn service(&self) {}

    fn try_recv(&self) -> Option<RxFrame> {
        loop {
            let waiting = self
                .net
                .queues
                .borrow_mut()
                .get_mut(&self.local)?
                .pop_front()?;
            // The peer's datagrams only; the InitSyn that binds an acceptor is
            // how it learns its peer, and anyone else's is let go.
            let verdict = self.binding.admit(waiting.from, &waiting.bytes);
            if verdict.is_taken() {
                return Some(RxFrame::new(waiting.bytes));
            }
        }
    }
}

/// A host on a [`MemoryNetwork`]: the [`SessionLinks`] a node under test opens
/// its links through, bound at one address.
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

    fn opened(end: CellRc<MemoryEnd>) -> OpenedLink<CellRc<MemoryEnd>> {
        OpenedLink {
            sink: end.clone().into_sink(),
            pump: end,
        }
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

    /// The same host's links as a closed set whose links one owner holds: the form a session
    /// spawned with `wz_runtime_coop::owned_session::spawn_owned_session` opens over.
    pub fn owned(self) -> OwnedMemoryLinks {
        OwnedMemoryLinks(self)
    }
}

impl SessionLinks for MemoryLinks {
    type Pump = CellRc<MemoryEnd>;

    type Dial = wz_runtime_coop::session_drive::Dialled<Self::Pump>;

    // A memory link joins no group and listens on no port.
    type Group = wz_runtime_coop::group_transport::NoGroup;

    type Listener = wz_runtime_coop::session_drive::NoListener<Self::Pump>;

    wz_runtime_coop::with_heap_link_seams! {
        // Its links name no handle a thread outside them could wait on.
        type Waits = wz_runtime_coop::session_drive::NoWaits;

        fn waits(&self) -> wz_runtime_coop::session_drive::NoWaits {
            wz_runtime_coop::session_drive::NoWaits
        }
    }

    fn open_acceptor(&self, port: u16) -> Result<OpenedLink<Self::Pump>, LinkOpenError> {
        let end = self.net.bind(SocketAddr::new(self.host, port), None)?;
        Ok(Self::opened(end))
    }

    fn open_initiator(&self, to: Locator) -> Result<OpenedLink<Self::Pump>, LinkOpenError> {
        Ok(Self::opened(self.dial_end(to)?))
    }
}

/// The links of a [`MemoryLinks`] host as a closed set one owner holds
/// ([`MemoryLinks::owned`]): each end opened as itself, its session's sink its owner and its
/// pump a reference that counts nothing, so its session counts nothing on it.
pub struct OwnedMemoryLinks(MemoryLinks);

impl OwnedMemoryLinks {
    /// The links as their open set.
    pub fn links(&self) -> &MemoryLinks {
        &self.0
    }

    fn opened(
        end: CellRc<MemoryEnd>,
    ) -> Result<OpenedLink<OwnedLink<MemoryEnd, OneTask>>, LinkOpenError> {
        // An end the network made just now has no handle but this one, so it is its owner's
        // alone; a shared one is refused as a link the network has no room for.
        owned_link(end).map_err(|_| LinkOpenError::Exhausted)
    }
}

// The open set's seam, each end opened as the network's own type.
impl SessionLinks for OwnedMemoryLinks {
    type Pump = OwnedLink<MemoryEnd, OneTask>;

    type Dial = wz_runtime_coop::session_drive::Dialled<Self::Pump>;

    // A memory link joins no group and listens on no port.
    type Group = wz_runtime_coop::group_transport::NoGroup;

    type Listener = wz_runtime_coop::session_drive::NoListener<Self::Pump>;

    wz_runtime_coop::with_heap_link_seams! {
        // Its links name no handle a thread outside them could wait on.
        type Waits = wz_runtime_coop::session_drive::NoWaits;

        fn waits(&self) -> wz_runtime_coop::session_drive::NoWaits {
            wz_runtime_coop::session_drive::NoWaits
        }
    }

    fn open_acceptor(&self, port: u16) -> Result<OpenedLink<Self::Pump>, LinkOpenError> {
        Self::opened(self.0.net.bind(SocketAddr::new(self.0.host, port), None)?)
    }

    fn open_initiator(&self, to: Locator) -> Result<OpenedLink<Self::Pump>, LinkOpenError> {
        Self::opened(self.0.dial_end(to)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::link::LinkEndsText;

    const HOST_A: [u8; 4] = [10, 0, 0, 1];
    const HOST_B: [u8; 4] = [10, 0, 0, 2];

    fn frame_bytes(frame: Option<RxFrame>) -> Option<Vec<u8>> {
        frame.map(|f| f.bytes.to_vec())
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

        std::assert!(
            frame_bytes(accepting.pump.try_recv()).is_none(),
            "CONTROL: quiet"
        );
        std::assert!(
            accepting.sink.link_endpoints().is_none(),
            "an acceptor has no link until a peer speaks"
        );

        std::assert!(wz_session_core::datagram_peer::is_init_syn(SYN));
        std::assert!(matches!(
            dialling.sink.send_blocking(SYN, Reliability::Reliable),
            LinkSendOutcome::Sent
        ));
        std::assert_eq!(frame_bytes(accepting.pump.try_recv()), Some(SYN.to_vec()));
        let link = accepting
            .sink
            .link_endpoints()
            .expect("the InitSyn bound it");
        std::assert_eq!(link.src, "udp/10.0.0.1:7447");
        std::assert!(link.dst.starts_with("udp/10.0.0.2:"), "{}", link.dst);

        std::assert!(matches!(
            accepting
                .sink
                .send_blocking(b"world", Reliability::Reliable),
            LinkSendOutcome::Sent
        ));
        std::assert_eq!(
            frame_bytes(dialling.pump.try_recv()),
            Some(b"world".to_vec())
        );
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

    /// An end lends its slots for a frame to be encoded into: a lent frame reaches the peer as the
    /// bytes the session wrote, a slot given back is lent again, and with every slot out the end
    /// lends none, which a lend-only session counts as a refusal.
    #[test]
    fn a_frame_written_into_a_lent_slot_reaches_the_peer_and_the_slots_are_bounded() {
        let net = MemoryNetwork::new();
        let accepting = MemoryLinks::new(net.clone(), HOST_A)
            .open_acceptor(7447)
            .expect("bind");
        let dialling = MemoryLinks::new(net.clone(), HOST_B)
            .open_initiator(Locator::udp(SocketAddr::from((HOST_A, 7447))))
            .expect("open");

        let grant = dialling
            .sink
            .tx_slot_acquire(SYN.len(), Priority::Data)
            .expect("an end lends a slot");
        std::assert_eq!(grant.headroom, 0, "a datagram has no framing of its own");
        let (base, len) = dialling.sink.tx_slot_storage(grant.slot);
        std::assert_eq!(len, DEFAULT_LINK_MTU);
        // SAFETY: the slot was granted to this test alone and is `len` bytes long, past `SYN`.
        unsafe { core::ptr::copy_nonoverlapping(SYN.as_ptr(), base, SYN.len()) };
        std::assert!(matches!(
            dialling.sink.tx_slot_send(
                grant.slot,
                0,
                SYN.len(),
                Reliability::Reliable,
                Priority::Data
            ),
            LinkSendOutcome::Sent
        ));
        std::assert_eq!(frame_bytes(accepting.pump.try_recv()), Some(SYN.to_vec()));

        let first = dialling.sink.tx_slot_acquire(1, Priority::Data);
        let second = dialling.sink.tx_slot_acquire(1, Priority::Data);
        std::assert!(first.is_some() && second.is_some(), "two slots are lent");
        std::assert!(
            dialling.sink.tx_slot_acquire(1, Priority::Data).is_none(),
            "with every slot out none is lent"
        );
        dialling.sink.tx_slot_abort(first.expect("lent").slot);
        std::assert!(
            dialling.sink.tx_slot_acquire(1, Priority::Data).is_some(),
            "a slot given back is lent again"
        );
        std::assert!(matches!(
            dialling.sink.tx_slot_send(
                second.expect("lent").slot,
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

        let send = |from: &OpenedLink<CellRc<MemoryEnd>>, bytes: &[u8]| {
            std::assert!(matches!(
                from.sink.send_blocking(bytes, Reliability::Reliable),
                LinkSendOutcome::Sent
            ));
        };
        send(&stranger, b"early");
        send(&peer, SYN);
        std::assert_eq!(frame_bytes(accepting.pump.try_recv()), Some(SYN.to_vec()));
        std::assert_eq!(accepting.pump.peer(), Some(peer.pump.local()));

        send(&stranger, b"stray");
        send(&stranger, SYN);
        std::assert!(frame_bytes(accepting.pump.try_recv()).is_none());
        send(&accepting, b"reply");
        std::assert_eq!(frame_bytes(peer.pump.try_recv()), Some(b"reply".to_vec()));
        std::assert!(frame_bytes(stranger.pump.try_recv()).is_none());
        std::assert_eq!(
            accepting.pump.foreign(),
            ForeignCounts {
                strays: 2,
                refused: 1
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
            out.sink.send_blocking(b"x", Reliability::Reliable),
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
        std::assert_ne!(out.pump.local().port(), second.pump.local().port());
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
            dialling.sink.send_blocking(SYN, Reliability::Reliable),
            LinkSendOutcome::Sent
        ));
        std::assert_eq!(frame_bytes(accepting.pump.try_recv()), Some(SYN.to_vec()));
        let link = accepting
            .sink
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
            first.pump.local().port(),
            FIRST_EPHEMERAL_PORT + 1,
            "steps over the taken port"
        );

        net.next_ephemeral.set(u16::MAX);
        let last = links.open_initiator(peer).expect("open");
        std::assert_eq!(last.pump.local().port(), u16::MAX);
        drop(first);
        let wrapped = links.open_initiator(peer).expect("open");
        std::assert_eq!(
            wrapped.pump.local().port(),
            FIRST_EPHEMERAL_PORT + 1,
            "back to the start of the range, past the port still taken there"
        );
    }

    /// An end of the owned set is held by its session's sink alone: the pump reads the end the
    /// sink owns, and the port is free again once the sink goes, the pump holding nothing.
    /// CONTROL: a second bind of the port while the end stands is refused. A stream is refused
    /// as the open set refuses it. Turned red by an owned set that counts its pump, or an owner
    /// that leaves its port bound.
    #[test]
    fn an_owned_end_is_let_go_by_its_sink_and_frees_its_port() {
        let net = MemoryNetwork::new();
        let links = MemoryLinks::new(net, HOST_A).owned();
        let held = links.open_acceptor(7449).expect("the first bind");
        std::assert!(
            matches!(links.open_acceptor(7449), Err(LinkOpenError::Exhausted)),
            "CONTROL: a second bind of the same port"
        );
        std::assert!(
            core::ptr::eq(
                wz_runtime_coop::link_cells::CellRef::as_ptr(&held.pump.reference()),
                core::ptr::from_ref(&*held.sink)
            ),
            "the pump reads the end the sink owns"
        );
        // The pump, a reference, goes with the rest of the opened link here; the sink is kept.
        let OpenedLink { sink, .. } = held;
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

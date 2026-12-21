// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! [`GroupTransport`] — what a multicast group session needs of the network
//! stack under it.
//!
//! The group drive loop was written against lwIP and named lwIP's types for what
//! it needs of a stack, which is four things: pump the stack's input path, say
//! whether the carrier is up, multicast one datagram to the group, and take one
//! inbound datagram with its source address. This trait is those four. The loop
//! (`wz-session-mcu`'s `group_drive`) is generic over it, as the unicast loop is
//! generic over `session_drive::SessionDatagramLink`;
//! lwIP supplies one implementation (`wz-session-lwip`) and Zephyr's sockets
//! another, so a board is not asked to carry the lwIP crate to run a group
//! session over some other stack.
//!
//! It is the multicast twin of that trait and not an extension of it because the
//! two differ where it counts: a unicast link retargets its replies to whoever
//! spoke last and a group never does, and the group's receive carries the source
//! address the §3.2 peer table is keyed by.
//!
//! Two more are the session machine's: `open` and `close` are how the loop
//! performs its `open_multicast_link` and `release_multicast_link` duties, so a
//! transport is the session's link only between the two.

use core::net::{IpAddr, Ipv4Addr, SocketAddr};

// A buffer a session lends exists only where the crate carries sessions.
#[cfg(all(feature = "alloc", feature = "session-unicast"))]
use wz_session_core::byte_cells::ByteBuf;
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
use wz_session_core::{
    byte_cells::{CellFlag, LentByteCells},
    caps::LINK_TX_BATCHES,
};

/// The most bytes one datagram of a UDP group carries, the unicast links' (`UDP_LINK_MTU`), as
/// zenoh-pico's multicast link has its unicast one's
/// (`vendor/zenoh-pico/src/link/multicast/udp.c` @
/// `uint16_t _z_get_link_mtu_udp_multicast(void) {`): a frame within it fits one Ethernet frame, so
/// no datagram is cut into IP fragments of which the loss of one loses the whole.
pub const UDP_GROUP_DATAGRAM: u16 = 1_450;

#[cfg(feature = "session-unicast")]
const _: () = assert!(UDP_GROUP_DATAGRAM as usize == wz_session_core::link::UDP_LINK_MTU);

/// The interface a group is joined on and sent out of, in the form the group's family names one:
/// IPv4 by an address the interface holds (`IP_ADD_MEMBERSHIP`'s `imr_interface`,
/// `IP_MULTICAST_IF`), IPv6 by its index (`IPV6_JOIN_GROUP`'s `ipv6mr_interface`,
/// `IPV6_MULTICAST_IF`), as upstream zenoh joins an IPv6 group
/// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `.join_multicast_v6(&dst_ip6, 0)`) and
/// sends out of an interface it names by index (`.set_multicast_if_v6(idx)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupInterface {
    /// The interface the stack's routing picks for the group, of either family.
    Routing,
    /// The IPv4 interface that holds this address.
    V4(Ipv4Addr),
    /// The interface of this index, for an IPv6 group. Zero is the stack's choice, as
    /// [`Self::Routing`] is.
    Index(u32),
}

impl GroupInterface {
    /// Whether the interface can be named to a group of `group`'s family: an IPv4 address names
    /// an interface to an IPv4 group only, an index to an IPv6 group only, and the routing's
    /// choice to either.
    pub const fn names_for(self, group: &SocketAddr) -> bool {
        matches!(
            (self, group),
            (GroupInterface::Routing, _)
                | (GroupInterface::V4(_), SocketAddr::V4(_))
                | (GroupInterface::Index(_), SocketAddr::V6(_))
        )
    }
}

/// One group session's whole I/O seam: the socket joined to the group, the group
/// address the loop multicasts to, and whatever the stack needs pumped.
///
/// The loop owns it exclusively for the life of the session (single task, one
/// consumer), which is why the sending and receiving halves take `&mut self`.
pub trait GroupTransport {
    /// Take this transport as the session's group link: the session machine's
    /// `open_multicast_link` duty. `false` when it cannot carry the group (its
    /// socket was released); the session then ends as a lost link before
    /// anything is sent.
    ///
    /// The socket is bound and joined to the group by whoever built the
    /// transport, out of the image's own socket pool, so opening does not bind:
    /// it is what makes that socket the session's link from here on.
    fn open(&mut self) -> bool;

    /// Release the group link: the session machine's `release_multicast_link`
    /// duty. A transport that owns its socket gives it back; one that borrows
    /// it lets the borrow go. Either way it sends and receives nothing after,
    /// and a later `open` fails. One closed already, or never opened, closes
    /// the same way: what it holds of the stack's goes at the first close.
    fn close(&mut self);

    /// Advance the stack's input path and timers by one pass. A stack the loop
    /// must pump (lwIP `NO_SYS`, polled from this thread) does its work here;
    /// one whose input runs on its own thread or ISR does nothing.
    fn service(&self);

    /// Whether the interface the group is joined on has a carrier. Read once per
    /// iteration; `false` ends the session as a lost link. A stack that has no
    /// carrier to report answers `true`.
    fn carrier_up(&self) -> bool;

    /// Multicast one datagram to the group. Best-effort like the AP loop's JOIN
    /// and data emit: multicast UDP has no acknowledgement, a failed send is
    /// non-fatal (the next cadence retries), and the error is dropped.
    fn send_to_group(&mut self, datagram: &[u8]);

    /// Multicast one datagram to the group if the socket takes it now, and say whether it did:
    /// [`GroupSend::Full`] is a socket with no room for it, which nothing was sent to and which
    /// the caller may offer the same datagram again; [`GroupSend::Failed`] is a send the stack
    /// refused for any other reason, after which the datagram is lost, and [`GroupSend::Lost`] one
    /// after which the link is. The loop's data emit sends
    /// this way, so a datagram a full socket would have lost waits for room as the tokio group's
    /// writer waits for it.
    ///
    /// A stack that cannot tell a full socket from a sent datagram answers [`GroupSend::Sent`]
    /// after [`Self::send_to_group`], which is what the provided form does.
    fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
        self.send_to_group(datagram);
        GroupSend::Sent
    }

    /// Wait up to `timeout_us` microseconds for the socket to take another datagram: `true` once
    /// it will (or once it has failed, which the send that follows reports), `false` when it still
    /// would not when the time is up. A sender whose message found the group's queue full waits
    /// here, as a unicast link's sender waits on its stream. A stack that cannot tell answers
    /// `true` at once, which is what the provided form does.
    fn wait_for_room(&self, timeout_us: u64) -> bool {
        let _ = timeout_us;
        true
    }

    /// Hold the caller for `timeout_us` microseconds, measured by the stack: whether it held, and
    /// how long the hold took. What a sender that waits in place on a group that paces its
    /// fragments (`datagram-fragment-pacing`) waits out the gap with, as a datagram socket's hold
    /// (`udp_link::DatagramSocket::hold_for`): the time is the stack's to take, never the
    /// group's to read. The provided form holds nothing, `(false, 0)`, for a stack that cannot
    /// hold a sender (its joiner's `GroupJoiner::HOLDS` says so).
    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        let _ = timeout_us;
        (false, 0)
    }

    /// What a sender with nothing of the session held waits on, from outside the loop that owns
    /// the transport, for the room [`Self::wait_for_room`] waits for: the group's half of
    /// [`SessionDatagramLink::room_wait`](crate::session_drive::SessionDatagramLink::room_wait).
    /// `None` for a stack that gives none; the heap profile's, as that one is.
    #[cfg(all(
        feature = "session-unicast",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    fn room_wait(&self) -> Option<crate::session_drive::WaitOn> {
        None
    }

    /// What a host with nothing of the session held waits on, from outside the loop that owns the
    /// transport, for the group's next inbound datagram: the group's half of
    /// [`SessionDatagramLink::input_wait`](crate::session_drive::SessionDatagramLink::input_wait).
    /// A host that steps the group waits on it, and on the group's deadlines, instead of looking
    /// at the group on a tick. `None` for a stack that gives none; the heap profile's, as that one
    /// is.
    #[cfg(all(
        feature = "session-unicast",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    fn input_wait(&self) -> Option<crate::session_drive::WaitOn> {
        None
    }

    /// Wait in the receive itself, for at most `timeout_us` microseconds past `since_us`, the
    /// caller's last reading of the clock `now_us` reads, for a member's datagram, kept for the
    /// next [`Self::recv_with`] to lend: the group's half of `GroupReceive::await_input`, which a
    /// session's step waits in between two datagrams of one run. The provided form waits for
    /// nothing, for a transport whose receive returns at once.
    fn await_input(
        &mut self,
        timeout_us: u64,
        since_us: u64,
        now_us: &mut dyn FnMut() -> u64,
    ) -> bool {
        let _ = (timeout_us, since_us, now_us);
        false
    }

    /// Lend the next inbound datagram and its source address to `f` WHERE THE
    /// TRANSPORT HOLDS IT, and let it go once `f` returns, or, on a transport that
    /// lends until its next receive ([`Self::lends_until_next_receive`]), once it
    /// is next asked to receive; `false` when nothing is queued. The source is the §3.2 peer key: an opaque equality key, so the
    /// only requirement is that one peer's datagrams always carry the same one.
    /// `f` must not call back into the transport.
    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool;

    /// Whether the transport can keep the datagram it last lent ([`Self::keep`]) and lend the same
    /// bytes again: one that holds what it read until it reads the next datagram. A session whose
    /// host has no room for all of a datagram then stops part-way and goes on from there on a later
    /// step, as a unicast link that keeps its datagram lets it, and nothing is copied to wait. The
    /// provided form answers `false`, and the session reads every datagram whole.
    fn keeps_input(&self) -> bool {
        false
    }

    /// Keep the datagram the last [`Self::recv_with`] lent: the next `recv_with` lends the same
    /// bytes, from the same source, before any other datagram. Called after the lend returned.
    /// Does nothing on a transport that does not keep ([`Self::keeps_input`]).
    fn keep(&mut self) {}

    /// Whether the bytes [`Self::recv_with`] lent stay where they lie until the transport is next
    /// asked to receive: nothing it does meanwhile, its service included, writes them. A session
    /// that holds what it was lent past the call then reads it there and asks for no other
    /// datagram until it no longer does. The provided form answers `false`: the bytes are let go
    /// of as the lend returns, and a session copies what it holds of them.
    fn lends_until_next_receive(&self) -> bool {
        false
    }

    /// The most bytes one datagram of this transport carries: the group frames its batches to it
    /// where it carries less than the group's batch, while its JOIN still states that batch
    /// (`MulticastParams::batch_on`). [`UDP_GROUP_DATAGRAM`], the provided answer, for a group of
    /// UDP; a raw Ethernet frame names its own.
    fn frame_budget(&self) -> u16 {
        UDP_GROUP_DATAGRAM
    }

    /// The group's address and the port the transport's socket is bound on: what a node lists the
    /// group by among its locators, a group named on port 0 by the port the host gave it, as
    /// upstream's multicast link names its destination by its bound socket
    /// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `multicast_locator`). `None`, the
    /// provided answer, from a transport that reaches its group by no UDP address.
    fn group_addr(&self) -> Option<SocketAddr> {
        None
    }

    /// The address the group's datagrams leave from: what a node's stats registry labels the
    /// group's one link by beside the group ([`Self::group_addr`]), as upstream labels a multicast
    /// link by its source (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
    /// `fn get_src(&self) -> &Locator {`). `None`, the provided answer, from a transport that
    /// sends from no UDP address, whose group a registry then does not count.
    fn source_addr(&self) -> Option<SocketAddr> {
        None
    }

    /// Name to `each` the NICs that hold `address`, as the stack the group's sockets live in
    /// knows them, and answer whether the stack could say: asked once per join, for the subject
    /// the group is judged as where its `#iface=` names its NIC by an address
    /// (`group_subject`). A stack that answers `true` and names none says no NIC holds the
    /// address; `false`, the provided answer, leaves it undetermined, which a rule narrowed by
    /// `interfaces` reads as matching. A transport over another names that one's answer.
    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        let _ = (address, each);
        false
    }
}

/// The subject a group joined over `transport` is judged as by a traffic policy: a link of
/// `kind` on `iface`, its locator's `#iface=` (`LinkSubject::group`), an address there resolved
/// to the NICs the transport's stack names for it, each once, and undetermined where the stack
/// cannot say or names more than `bounds`, the runtime's, hold.
#[cfg(all(feature = "link-interfaces", feature = "session-unicast"))]
pub fn group_subject<T: GroupTransport + ?Sized>(
    transport: &T,
    kind: wz_session_core::link::LinkKind,
    iface: Option<&str>,
    bounds: wz_session_core::link::InterfaceBounds,
) -> wz_session_core::link::LinkSubject {
    wz_session_core::link::LinkSubject::group(kind, iface, bounds, |address| {
        wz_session_core::link::InterfaceNames::collect(bounds, |each| {
            transport.interfaces_of(address, each)
        })
    })
}

/// A group's transport whose half that receives is a value of a type the transport names, handed
/// apart from it by the stack's join ([`GroupHalves`]): what a stack's links hand a session
/// (`SessionLinks::Group`), which holds the half by value apart from the half its senders share.
/// An owned value, as its receive half is: a session holds the transport for as long as it stays
/// joined, and lends its transmit state past any borrow of the caller's.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
pub trait SplitGroup: GroupTransport + 'static {
    /// The half that receives.
    type Receive: GroupReceive + 'static;
}

/// A group's transport as the socket its datagrams leave by: what the stack's one datagram link is
/// opened over, so a group sends by the link a `udp/` peer is sent by, the group its peer.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
pub trait GroupSocket<U>: Sized {
    /// Open `over` on the socket and the group it sends to. `holds` is whether the link keeps a
    /// datagram the socket had no room for and offers it again (`multicast-send-hold`): the
    /// socket then refuses one at once, and otherwise holds its sender until it takes it, as
    /// zenoh-pico's group send blocks on its socket. [`LinkOpenError::Unsupported`] from a
    /// transport whose datagrams leave by no socket, or one that let its socket go.
    ///
    /// [`LinkOpenError::Unsupported`]: wz_session_core::transport_refusal::LinkOpenError::Unsupported
    fn open_link<O: OverGroup<U>>(
        self,
        holds: bool,
        over: O,
    ) -> Result<(), wz_session_core::transport_refusal::LinkOpenError>;
}

/// What opens a stack's datagram link over the socket a group's datagrams leave by
/// ([`GroupSocket::open_link`]).
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
pub trait OverGroup<U>: Sized {
    /// Over `socket`, of the type the stack's own datagram links are over.
    fn stack(
        self,
        socket: U,
        group: SocketAddr,
    ) -> Result<(), wz_session_core::transport_refusal::LinkOpenError>;

    /// Over `socket`, of a type of the transport's own. The place the stack's sockets are held in
    /// is stated wide enough for it by whoever composes the two
    /// ([`crate::erased_socket`]).
    fn other<S: crate::udp_link::DatagramSocket + Send + Sync + 'static>(
        self,
        socket: S,
        group: SocketAddr,
    ) -> Result<(), wz_session_core::transport_refusal::LinkOpenError>;
}

#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl<U> GroupSocket<U> for NoGroup {
    fn open_link<O: OverGroup<U>>(
        self,
        _holds: bool,
        _over: O,
    ) -> Result<(), wz_session_core::transport_refusal::LinkOpenError> {
        match self {}
    }
}

/// A group's transport as a stack joined it, its two halves apart from the join on: the transport
/// sends, and receives nothing, and the half reads what its own reads would have read. A reader
/// that holds the half apart from the transport's senders reads the group without reaching
/// anything a send reaches. Made apart by the stack, so no half is put into its transport to be
/// taken out again.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
pub struct GroupHalves<G: SplitGroup> {
    /// The half that sends, the stack's own type.
    pub transport: G,
    /// The half that receives, of the type the transport names.
    pub receive: G::Receive,
}

#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl<G: SplitGroup> GroupHalves<G> {
    /// The two halves held as those of another transport, each made by its own map: a group of
    /// either kind holds a group of one kind's halves as its own ([`EitherGroup`]).
    pub fn map<H: SplitGroup>(
        self,
        transport: impl FnOnce(G) -> H,
        receive: impl FnOnce(G::Receive) -> H::Receive,
    ) -> GroupHalves<H> {
        GroupHalves {
            transport: transport(self.transport),
            receive: receive(self.receive),
        }
    }
}

/// The half of a group's transport that receives: the socket joined to the group and the buffer
/// it reads into, apart from the half the group's senders share
/// ([`GroupHalves`]). Each read answers as the transport's own read of the same
/// name answers.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
pub trait GroupReceive {
    /// As [`GroupTransport::recv_with`].
    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool;

    /// As [`GroupTransport::keeps_input`].
    fn keeps_input(&self) -> bool {
        false
    }

    /// As [`GroupTransport::keep`].
    fn keep(&mut self) {}

    /// As [`GroupTransport::lends_until_next_receive`].
    fn lends_until_next_receive(&self) -> bool {
        false
    }

    /// As [`GroupTransport::input_wait`].
    fn input_wait(&self) -> Option<crate::session_drive::WaitOn> {
        None
    }

    /// Whether the half holds a datagram it took off its socket already, which the next
    /// [`Self::recv_with`] lends with no receive: a receive posted into its buffer that completed,
    /// on a stack whose receives complete into the buffer they are given (a socket on a completion
    /// port, docs/size/win-budget/win-io-structure.md section 4.1), is the datagram it keeps. Its reader
    /// steps it before any wait, which would not end for a datagram no longer queued. The provided
    /// answer is no, for a half that takes each datagram in the receive that lends it.
    fn holds_input(&self) -> bool {
        false
    }

    /// Whether a receive failed: what a host reports of an interface that went away, which ends
    /// the group's link as [`GroupTransport::carrier_up`] answering `false` does.
    fn failed(&self) -> bool {
        false
    }

    /// Whether [`Self::await_input`] waits: a half whose socket's receive itself waits, for at
    /// most a time it is given. The provided answer is no, and a reader of such a half waits on
    /// [`Self::input_wait`] instead.
    fn awaits_input(&self) -> bool {
        false
    }

    /// Wait in the receive itself, for at most `timeout_us` microseconds past `since_us`, the
    /// caller's last reading of the clock `now_us` reads, for a member's datagram, and keep it
    /// ([`Self::keep`]) for the next [`Self::recv_with`] to lend: `true` once one is kept, `false`
    /// when the time ran out or the receive failed. What the group's own sender sent is dropped
    /// inside the wait, which goes on for what is left of the time, as zenoh-pico's receive loops
    /// past its own datagrams; the clock is read only then. The provided form waits for nothing.
    fn await_input(
        &mut self,
        timeout_us: u64,
        since_us: u64,
        now_us: &mut dyn FnMut() -> u64,
    ) -> bool {
        let _ = (timeout_us, since_us, now_us);
        false
    }

    /// Name the half's input to a wait over several links again ([`Self::input_wait`]) after a
    /// read waited in the receive itself ([`Self::await_input`]): a stack whose receive that waits
    /// takes the socket out of what such a wait names it by (Winsock's event association, which a
    /// blocking receive cannot keep) puts it back, so a wait made over that name after it is woken
    /// by the input again. The provided form has nothing to put back.
    fn rest_input_wait(&mut self) {}

    /// Where the stack's join of the group stands. A join asked of a program that answers after
    /// the call that asked returned (a program's transport stepped on the caller's thread,
    /// `crate::app_link`) answers [`GroupOpen::UnderWay`] until the program says how it went,
    /// and [`GroupOpen::Refused`] once it failed: the node seats no session on the group before
    /// it joined. The provided answer is a join made as the transport was.
    fn opening(&self) -> GroupOpen {
        GroupOpen::Joined
    }

    /// As [`GroupTransport::carrier_up`]: whether the interface the group is joined on has a
    /// carrier, read off the half its reader holds, apart from the half the group's senders share.
    /// The provided answer is up while no receive failed ([`Self::failed`]).
    fn carrier_up(&self) -> bool {
        !self.failed()
    }

    /// As [`GroupTransport::service`]: one pass of the stack's input path, made by the reader that
    /// holds this half. The provided form does nothing, for a stack whose input runs on its own.
    fn service(&self) {}

    /// Receive nothing more: this half's part of [`GroupTransport::close`].
    fn close(&mut self);
}

/// A receive half a stack handed out boxed ([`GroupHalves`]) is the half it boxes,
/// so a holder generic over its receive half holds the boxed one as it is.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl<T: GroupReceive + ?Sized> GroupReceive for alloc::boxed::Box<T> {
    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        (**self).recv_with(f)
    }

    fn keeps_input(&self) -> bool {
        (**self).keeps_input()
    }

    fn keep(&mut self) {
        (**self).keep();
    }

    fn lends_until_next_receive(&self) -> bool {
        (**self).lends_until_next_receive()
    }

    fn input_wait(&self) -> Option<crate::session_drive::WaitOn> {
        (**self).input_wait()
    }

    fn holds_input(&self) -> bool {
        (**self).holds_input()
    }

    fn failed(&self) -> bool {
        (**self).failed()
    }

    fn carrier_up(&self) -> bool {
        (**self).carrier_up()
    }

    fn service(&self) {
        (**self).service();
    }

    fn awaits_input(&self) -> bool {
        (**self).awaits_input()
    }

    fn await_input(
        &mut self,
        timeout_us: u64,
        since_us: u64,
        now_us: &mut dyn FnMut() -> u64,
    ) -> bool {
        (**self).await_input(timeout_us, since_us, now_us)
    }

    fn rest_input_wait(&mut self) {
        (**self).rest_input_wait();
    }

    fn opening(&self) -> GroupOpen {
        (**self).opening()
    }

    fn close(&mut self) {
        (**self).close();
    }
}

/// Where a stack's join of a group stands ([`GroupReceive::opening`]).
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupOpen {
    /// The stack joined the group.
    Joined,
    /// The stack has not said yet whether it joined.
    UnderWay,
    /// The stack refused the join after the call that asked for it returned: it never joined.
    Refused,
}

/// What a group's socket did with a datagram it was offered ([`GroupTransport::try_send_to_group`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupSend {
    /// The socket took it.
    Sent,
    /// The socket has no room for it now; nothing was sent.
    Full,
    /// The send failed otherwise; the datagram is lost, and the next may well leave.
    Failed,
    /// The stack refused the send for good: the group's link is lost with the datagram, its
    /// carrier down from here on ([`GroupTransport::carrier_up`]).
    Lost,
}

/// What one receive of a group's socket did, made after a wait found the socket ready by a reader
/// that holds nothing of its session: a datagram the group's own sender sent costs that receive
/// alone, and a member's is kept for the group's step to lend, with no receive made past it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadyRead {
    /// A member's datagram is kept: the next receive lends it where it lies.
    Kept,
    /// The receive found a datagram the group's own sender sent, and dropped it, or found
    /// nothing queued: the group's step has nothing to read.
    Nothing,
    /// No receive was made, as the half was released, or the receive failed, which the half
    /// records for the group's step to end the group by.
    Unread,
}

/// Bytes a group's transport receives into, read and written whole: a buffer of its own
/// ([`GroupRx::Own`]) or one its session lent ([`GroupRx::Lent`]), which a transport a session
/// holds for as long as it likes holds with it.
#[cfg(all(feature = "alloc", feature = "session-unicast"))]
pub trait RxBytes: AsRef<[u8]> + AsMut<[u8]> + 'static {}

#[cfg(all(feature = "alloc", feature = "session-unicast"))]
impl<T: AsRef<[u8]> + AsMut<[u8]> + ?Sized + 'static> RxBytes for T {}

/// The buffer a source that lends its groups none lends (`HeapGroups`): a type with no value,
/// so a transport over it holds no lent buffer and its reads of one fall away as it is built.
#[cfg(all(feature = "alloc", feature = "session-unicast"))]
#[derive(Debug)]
pub enum NoneLent {}

#[cfg(all(feature = "alloc", feature = "session-unicast"))]
impl AsRef<[u8]> for NoneLent {
    fn as_ref(&self) -> &[u8] {
        match *self {}
    }
}

#[cfg(all(feature = "alloc", feature = "session-unicast"))]
impl AsMut<[u8]> for NoneLent {
    fn as_mut(&mut self) -> &mut [u8] {
        match *self {}
    }
}

/// The buffer a group transport receives into: one of its own, or one its session lent from the
/// memory it reserved when it opened (`SessionLinks::lend_groups`), which its table has again as
/// the transport that holds it is dropped: the drop of the buffer is its one way back. The
/// transport reads and writes it whole, whichever it is, and says what a datagram longer than it
/// comes to: a host's socket cuts it, as it cut one past a buffer of the transport's own.
///
/// `O` is the transport's own buffer, made by the transport's crate: this one takes no memory of
/// the heap, so a build that links no allocator here (`session-slot`) has the type too. `L` is
/// the buffer its session lends, the one its links' kind's source of groups lends
/// (`GroupSource::Lent`): a cell of a table of the flag the kind's links claim theirs by, or
/// [`NoneLent`] where the kind lends its groups none.
#[cfg(all(feature = "alloc", feature = "session-unicast"))]
pub enum GroupRx<O, L = ByteBuf> {
    /// The transport's own, made when the group was joined.
    Own(O),
    /// A buffer the session lent.
    Lent(L),
}

#[cfg(all(feature = "alloc", feature = "session-unicast"))]
impl<O: RxBytes, L: RxBytes> GroupRx<O, L> {
    /// The buffer `lent` names, when the session lent one, or one of the transport's own that
    /// `own` makes.
    pub fn lent_or_own(lent: Option<L>, own: impl FnOnce() -> O) -> Self {
        match lent {
            Some(buf) => Self::Lent(buf),
            None => Self::Own(own()),
        }
    }

    /// The buffer's bytes.
    pub fn as_slice(&self) -> &[u8] {
        match self {
            Self::Own(bytes) => bytes.as_ref(),
            Self::Lent(buf) => buf.as_ref(),
        }
    }

    /// The buffer's bytes, to receive into.
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        match self {
            Self::Own(bytes) => bytes.as_mut(),
            Self::Lent(buf) => buf.as_mut(),
        }
    }

    /// Whether the buffer is one the session lent.
    pub fn is_lent(&self) -> bool {
        matches!(self, Self::Lent(_))
    }
}

/// The receive buffer a session gives a group its links join ([`GroupJoiner::join`]).
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
pub enum GroupBuffer<L = ByteBuf> {
    /// A buffer of the table the session lent, which the table has again as the group's
    /// transport is dropped.
    Lent(L),
    /// One of the transport's own, this many bytes long: the length a buffer of the session's table
    /// would have (the session's group batch, or as many of them as the stack's receive takes at
    /// once), as a session that takes its links' memory on use gives it.
    Sized(usize),
    /// None: the transport's own, of the largest datagram it reads whole, as links no session
    /// gave group buffers hold it.
    Unsized,
}

#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl<O: RxBytes, L: RxBytes> GroupRx<O, L> {
    /// The buffer `given` names: the session's, or one of the transport's own that `own` makes
    /// of the bytes the session sized, or of `widest`, the largest datagram the transport reads
    /// whole, where it sized none. `None`, nothing held, when `own` has no memory for it.
    pub fn given(
        given: GroupBuffer<L>,
        widest: usize,
        own: impl FnOnce(usize) -> Option<O>,
    ) -> Option<Self> {
        // One call of `own` for both lengths: `own` is inlined where it is called.
        let bytes = match given {
            GroupBuffer::Lent(buf) => return Some(Self::Lent(buf)),
            GroupBuffer::Sized(bytes) => bytes,
            GroupBuffer::Unsized => widest,
        };
        own(bytes).map(Self::Own)
    }
}

#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl<L: RxBytes> GroupRx<alloc::vec::Vec<u8>, L> {
    /// [`Self::given`], a buffer of the transport's own taken from the heap, which may refuse it.
    pub fn of_heap(given: GroupBuffer<L>, widest: usize) -> Option<Self> {
        Self::given(given, widest, crate::link_storage::zeroed_bytes)
    }
}

/// Where the buffers of the groups a stack's links join come from, what each receives into and the
/// ring its link sends from, for links of the kind
/// that names it ([`CountKind::Groups`](crate::link_cells::CountKind::Groups)), which a session
/// hands the stack once (`SessionLinks::lend_groups`): tables the session lent, for a kind whose
/// sessions lend their links tables, or the lengths of the buffers each group takes of its own, for
/// [`OnHeap`](crate::link_cells::OnHeap)'s. What a stack holds before a session hands it one gives
/// each group the transport's own buffer, of the largest datagram it reads whole, and a ring of
/// the largest a group's link sends. A group's buffers are sized apart from the links', whose
/// batch is the session's and not the group's. `F` is the form of the links' flags.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
pub trait GroupSource<F: CellFlag>: Copy + Default {
    /// The buffer a group of this source is lent ([`GroupRx::Lent`]): a cell of the table it
    /// lent, claimed by the table's flag, or [`NoneLent`] for a source that lends none, so a
    /// build whose groups are lent no table holds no lent buffer in its transports.
    type Lent: RxBytes;

    /// The buffer of a group joined now: a claim of the table, where a table with none left
    /// refuses the join as [`LinkOpenError::Exhausted`](wz_session_core::transport_refusal::LinkOpenError)
    /// before the joiner is asked.
    fn buffer(
        &self,
    ) -> Result<GroupBuffer<Self::Lent>, wz_session_core::transport_refusal::LinkOpenError>;

    /// The most bytes of each frame of a group's link: what its ring is laid for, whichever memory
    /// the links' supply makes it of (`BufferSource::group_ring`).
    fn slot_len(&self) -> usize;

    /// The table the rings of the groups' links are claimed of, one for each group, where a
    /// session lent one.
    fn rings(&self) -> Option<&LentByteCells<F>> {
        None
    }

    /// Whether the source holds a table its groups' buffers are claimed of.
    fn lends(&self) -> bool;
}

/// The buffer the groups of links of the kind `N` are lent: their source's
/// ([`GroupSource::Lent`]), so a joiner joins in the one form the kind's sessions lend.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
pub type GroupLent<N> = <<N as crate::link_cells::CountKind>::Groups as GroupSource<
    <N as crate::link_cells::CountKind>::Flag,
>>::Lent;

/// The tables a session lent, while it lent them, the groups' receive buffers then their links'
/// rings: each group claims one of each, a group past them is refused as exhausted, and they go
/// back as the group is left.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl<F: CellFlag> GroupSource<F> for Option<(LentByteCells<F>, LentByteCells<F>)> {
    type Lent = ByteBuf<F>;

    fn buffer(
        &self,
    ) -> Result<GroupBuffer<ByteBuf<F>>, wz_session_core::transport_refusal::LinkOpenError> {
        match self {
            Some((read, _)) => read
                .claim()
                .map(GroupBuffer::Lent)
                .ok_or(wz_session_core::transport_refusal::LinkOpenError::Exhausted),
            None => Ok(GroupBuffer::Unsized),
        }
    }

    fn slot_len(&self) -> usize {
        match self {
            Some((_, rings)) => rings.size() / LINK_TX_BATCHES,
            None => usize::from(UDP_GROUP_DATAGRAM),
        }
    }

    fn rings(&self) -> Option<&LentByteCells<F>> {
        self.as_ref().map(|(_, rings)| rings)
    }

    fn lends(&self) -> bool {
        self.is_some()
    }
}

/// Each group buffers of its own taken from the heap as it is joined, as long as those of
/// the session's tables would be (`Self::sized`): the source of a kind whose sessions take their
/// links' memory on use, so a group holds what the session's table would have lent it and nothing
/// is laid out for it before it is joined. The groups a session joins at once are its config's,
/// which bounds them.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeapGroups {
    /// The bytes of the buffer a group receives into, the length a buffer of the session's table
    /// would have, and of each frame of the ring its link sends from.
    sized: Option<(usize, usize)>,
}

#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl HeapGroups {
    /// Every group a buffer of `bytes` to receive into, the length a buffer of the session's table
    /// would have, and a ring of frames of up to `slot` bytes to send from.
    pub const fn sized(bytes: usize, slot: usize) -> Self {
        Self {
            sized: Some((bytes, slot)),
        }
    }
}

#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl<F: CellFlag> GroupSource<F> for HeapGroups {
    type Lent = NoneLent;

    fn buffer(
        &self,
    ) -> Result<GroupBuffer<NoneLent>, wz_session_core::transport_refusal::LinkOpenError> {
        Ok(self
            .sized
            .map_or(GroupBuffer::Unsized, |(bytes, _)| GroupBuffer::Sized(bytes)))
    }

    fn slot_len(&self) -> usize {
        self.sized
            .map_or(usize::from(UDP_GROUP_DATAGRAM), |(_, slot)| slot)
    }

    fn lends(&self) -> bool {
        false
    }
}

/// A transport a stack handed out boxed (`SessionLinks::open_group` on the heap profile) is the
/// transport it boxes, so the group loop runs over it as over the stack's own type.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<T: GroupTransport + ?Sized> GroupTransport for alloc::boxed::Box<T> {
    fn open(&mut self) -> bool {
        (**self).open()
    }

    fn close(&mut self) {
        (**self).close()
    }

    fn service(&self) {
        (**self).service()
    }

    fn carrier_up(&self) -> bool {
        (**self).carrier_up()
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        (**self).send_to_group(datagram)
    }

    fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
        (**self).try_send_to_group(datagram)
    }

    fn wait_for_room(&self, timeout_us: u64) -> bool {
        (**self).wait_for_room(timeout_us)
    }

    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        (**self).hold_for(timeout_us)
    }

    #[cfg(feature = "session-unicast")]
    fn room_wait(&self) -> Option<crate::session_drive::WaitOn> {
        (**self).room_wait()
    }

    #[cfg(feature = "session-unicast")]
    fn input_wait(&self) -> Option<crate::session_drive::WaitOn> {
        (**self).input_wait()
    }

    fn await_input(
        &mut self,
        timeout_us: u64,
        since_us: u64,
        now_us: &mut dyn FnMut() -> u64,
    ) -> bool {
        (**self).await_input(timeout_us, since_us, now_us)
    }

    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        (**self).recv_with(f)
    }

    fn keeps_input(&self) -> bool {
        (**self).keeps_input()
    }

    fn keep(&mut self) {
        (**self).keep()
    }

    fn lends_until_next_receive(&self) -> bool {
        (**self).lends_until_next_receive()
    }

    fn frame_budget(&self) -> u16 {
        (**self).frame_budget()
    }

    fn group_addr(&self) -> Option<SocketAddr> {
        (**self).group_addr()
    }

    fn source_addr(&self) -> Option<SocketAddr> {
        (**self).source_addr()
    }

    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        (**self).interfaces_of(address, each)
    }
}

/// The transport of a stack that joins no group (`SessionLinks::Group`): no value of it can be
/// made, so a stack that names it hands no group, and every match of a group's transport over it
/// drops its arm.
#[derive(Debug)]
pub enum NoGroup {}

impl GroupTransport for NoGroup {
    fn open(&mut self) -> bool {
        match *self {}
    }

    fn close(&mut self) {
        match *self {}
    }

    fn service(&self) {
        match *self {}
    }

    fn carrier_up(&self) -> bool {
        match *self {}
    }

    fn send_to_group(&mut self, _datagram: &[u8]) {
        match *self {}
    }

    fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        match *self {}
    }
}

/// The transport of a group one of two joiners joined: the host's UDP groups and its `reth/`
/// groups beside them (`GroupJoiner` over two kinds), or the groups of one of two stacks chosen
/// at run time. One type for both, so a group's session holds either by value and each call is
/// the variant's own, with no table between.
#[derive(Debug)]
pub enum EitherGroup<A, B> {
    /// A group of the first kind.
    Left(A),
    /// A group of the second kind.
    Right(B),
}

/// Every call of the transport, answered by the variant it is.
macro_rules! on_group {
    ($self:ident, $group:ident => $body:expr) => {
        match $self {
            EitherGroup::Left($group) => $body,
            EitherGroup::Right($group) => $body,
        }
    };
}

impl<A: GroupTransport, B: GroupTransport> GroupTransport for EitherGroup<A, B> {
    fn open(&mut self) -> bool {
        on_group!(self, group => group.open())
    }

    fn close(&mut self) {
        on_group!(self, group => group.close())
    }

    fn service(&self) {
        on_group!(self, group => group.service())
    }

    fn carrier_up(&self) -> bool {
        on_group!(self, group => group.carrier_up())
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        on_group!(self, group => group.send_to_group(datagram))
    }

    fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
        on_group!(self, group => group.try_send_to_group(datagram))
    }

    fn wait_for_room(&self, timeout_us: u64) -> bool {
        on_group!(self, group => group.wait_for_room(timeout_us))
    }

    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        on_group!(self, group => group.hold_for(timeout_us))
    }

    #[cfg(all(
        feature = "session-unicast",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    fn room_wait(&self) -> Option<crate::session_drive::WaitOn> {
        on_group!(self, group => group.room_wait())
    }

    #[cfg(all(
        feature = "session-unicast",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    fn input_wait(&self) -> Option<crate::session_drive::WaitOn> {
        on_group!(self, group => group.input_wait())
    }

    fn await_input(
        &mut self,
        timeout_us: u64,
        since_us: u64,
        now_us: &mut dyn FnMut() -> u64,
    ) -> bool {
        on_group!(self, group => group.await_input(timeout_us, since_us, now_us))
    }

    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        on_group!(self, group => group.recv_with(f))
    }

    fn keeps_input(&self) -> bool {
        on_group!(self, group => group.keeps_input())
    }

    fn keep(&mut self) {
        on_group!(self, group => group.keep())
    }

    fn lends_until_next_receive(&self) -> bool {
        on_group!(self, group => group.lends_until_next_receive())
    }

    fn frame_budget(&self) -> u16 {
        on_group!(self, group => group.frame_budget())
    }

    fn group_addr(&self) -> Option<SocketAddr> {
        on_group!(self, group => group.group_addr())
    }

    fn source_addr(&self) -> Option<SocketAddr> {
        on_group!(self, group => group.source_addr())
    }

    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        on_group!(self, group => group.interfaces_of(address, each))
    }
}

/// A group of either kind holds a stack's halves as the halves of their own kind.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl<A: SplitGroup, B: SplitGroup> GroupHalves<EitherGroup<A, B>> {
    /// The halves of a group of the first kind.
    pub fn left(halves: GroupHalves<A>) -> Self {
        halves.map(EitherGroup::Left, EitherGroup::Left)
    }

    /// The halves of a group of the second kind.
    pub fn right(halves: GroupHalves<B>) -> Self {
        halves.map(EitherGroup::Right, EitherGroup::Right)
    }
}

/// A group of either kind sends by the socket of its own kind.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl<U, A: GroupSocket<U>, B: GroupSocket<U>> GroupSocket<U> for EitherGroup<A, B> {
    fn open_link<O: OverGroup<U>>(
        self,
        holds: bool,
        over: O,
    ) -> Result<(), wz_session_core::transport_refusal::LinkOpenError> {
        match self {
            Self::Left(group) => group.open_link(holds, over),
            Self::Right(group) => group.open_link(holds, over),
        }
    }
}

/// A group of either kind holds its half that receives as the half of its own kind.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl<A: SplitGroup, B: SplitGroup> SplitGroup for EitherGroup<A, B> {
    type Receive = EitherGroup<A::Receive, B::Receive>;
}

/// The half that receives of a group of either kind: each read the half of its own kind's.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl<A: GroupReceive, B: GroupReceive> GroupReceive for EitherGroup<A, B> {
    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        on_group!(self, half => half.recv_with(f))
    }

    fn keeps_input(&self) -> bool {
        on_group!(self, half => half.keeps_input())
    }

    fn keep(&mut self) {
        on_group!(self, half => half.keep())
    }

    fn lends_until_next_receive(&self) -> bool {
        on_group!(self, half => half.lends_until_next_receive())
    }

    fn input_wait(&self) -> Option<crate::session_drive::WaitOn> {
        on_group!(self, half => half.input_wait())
    }

    fn holds_input(&self) -> bool {
        on_group!(self, half => half.holds_input())
    }

    fn failed(&self) -> bool {
        on_group!(self, half => half.failed())
    }

    fn carrier_up(&self) -> bool {
        on_group!(self, half => half.carrier_up())
    }

    fn service(&self) {
        on_group!(self, half => half.service())
    }

    fn awaits_input(&self) -> bool {
        on_group!(self, half => half.awaits_input())
    }

    fn await_input(
        &mut self,
        timeout_us: u64,
        since_us: u64,
        now_us: &mut dyn FnMut() -> u64,
    ) -> bool {
        on_group!(self, half => half.await_input(timeout_us, since_us, now_us))
    }

    fn rest_input_wait(&mut self) {
        on_group!(self, half => half.rest_input_wait())
    }

    fn opening(&self) -> GroupOpen {
        on_group!(self, half => half.opening())
    }

    fn close(&mut self) {
        on_group!(self, half => half.close())
    }
}

/// The half that receives of a transport whose two halves are one: no value of it can be made,
/// so no stack joins such a transport ([`GroupHalves`] of it are never made).
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
#[derive(Debug)]
pub enum NoReceive {}

#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl GroupReceive for NoReceive {
    fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        match *self {}
    }

    fn close(&mut self) {
        match *self {}
    }
}

/// A stack that joins no group hands out no half of one.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl SplitGroup for NoGroup {
    type Receive = NoReceive;
}

/// What a session states of one group beside its endpoint: the choices of the group's sockets that
/// the endpoint's keys do not carry. `Default` states none, and the joiner takes the session's.
#[cfg(feature = "session-unicast")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GroupOptions {
    /// The `multicast-loopback` value the group's sockets take in place of the session's.
    pub loopback: Option<wz_session_core::policy::MulticastLoopback>,
}

/// What joins the multicast groups a stack's links are asked for
/// ([`SessionLinks::open_group`](crate::session_drive::SessionLinks::open_group)) when the stack
/// itself is a host's sockets: the joining is the host's (its interface table, its membership
/// and egress options), so the links that dial and listen on the host are given it as a value,
/// as they are given the dial of their streams. A joiner that joins no group, or not the one
/// named, is [`LinkOpenError::Unsupported`](wz_session_core::transport_refusal::LinkOpenError::Unsupported).
/// `L` is the buffer the session lends a group ([`GroupSource::Lent`]): a joiner joins for links
/// of one kind at a time.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
pub trait GroupJoiner<L: RxBytes = ByteBuf> {
    /// The transport of a group this joiner joins: one type for every group it joins, so the
    /// session that holds one holds it by value and calls it with no table between.
    type Transport: SplitGroup + 'static;

    /// The group `group` names, joined: the halves of the transport a group session runs over,
    /// made apart ([`GroupHalves`]). `rx` is the
    /// buffer the transport receives into, as its session gave it ([`GroupSource::buffer`]): the
    /// session's, or the length of one of the transport's own ([`GroupRx::given`]). A buffer of
    /// its own the heap refuses is [`LinkOpenError::Exhausted`](wz_session_core::transport_refusal::LinkOpenError).
    ///
    /// `options` is what the session states of this group beside its endpoint; a joiner that
    /// cannot carry out a choice it states refuses the group as
    /// [`LinkOpenError::Unsupported`](wz_session_core::transport_refusal::LinkOpenError::Unsupported)
    /// rather than join it without that choice.
    fn join(
        &self,
        group: &wz_session_core::group_locator::GroupLocator,
        options: GroupOptions,
        rx: GroupBuffer<L>,
    ) -> Result<GroupHalves<Self::Transport>, wz_session_core::transport_refusal::LinkOpenError>;

    /// Whether the groups this joiner joins keep each datagram by the address it was sent to, so
    /// groups that share a port, or one group joined on two interfaces, may be joined side by side
    /// and each read its own datagrams alone. The provided form does not, and a session over it is
    /// refused such groups.
    fn tells_groups_apart(&self) -> bool {
        false
    }

    /// Whether every group this joiner joins holds a sender for a hold the transport is asked
    /// (`GroupTransport::hold_for`). A session whose group's sends wait on its socket refuses the
    /// `datagram-fragment-pacing` policy over a joiner that answers `false`, the provided answer:
    /// its sender could not wait out a gap.
    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = false;
}

/// The joiner of links that join no group: every group endpoint is
/// [`LinkOpenError::Unsupported`](wz_session_core::transport_refusal::LinkOpenError::Unsupported), what the
/// seam answers by default.
#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
#[derive(Debug, Clone, Copy, Default)]
pub struct NoGroups;

#[cfg(all(
    feature = "session-unicast",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl<L: RxBytes> GroupJoiner<L> for NoGroups {
    type Transport = NoGroup;

    // A joiner that joins no group holds no sender back.
    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = true;

    fn join(
        &self,
        group: &wz_session_core::group_locator::GroupLocator,
        options: GroupOptions,
        rx: GroupBuffer<L>,
    ) -> Result<GroupHalves<NoGroup>, wz_session_core::transport_refusal::LinkOpenError> {
        let _ = (group, options, rx);
        Err(wz_session_core::transport_refusal::LinkOpenError::Unsupported)
    }
}

/// The port each UDP group a session's links joined is on, kept at its first join and keyed by
/// the group's endpoint as written, so two endpoints that state the same group and keys alike are
/// one group: what a join of a group again binds (a group named on port 0 keeps the port its
/// first join was given), and what refuses a group on a port another group of the session is on
/// over links that do not keep each datagram by the address it was sent to
/// (`GroupJoiner::tells_groups_apart`). Upstream's multicast link binds each group's socket on
/// the family's unspecified address and the group's port, and refuses no group on another's port
/// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
/// `// Bind the socket: let's bind to the unspecified address so we can join and read`); the
/// refusal is this crate's, kept where the joiner already holds each group's port.
///
/// A table of `N` places, one for each group the session joins at most, each the endpoint's text
/// and its port: its holder names the bound, and a first join past it is refused before the group
/// is joined.
///
/// Each place is a cell of its own (`Cell::as_slice_of_cells`): a lookup copies a place out, and
/// a keep writes one free place whole, so no borrow is held and none can be refused.
///
/// It holds the session core's group endpoints and answers in its refusals, for a joiner over the
/// session's links: it is built where those links are (`session-unicast`, which brings the
/// session core), not wherever the allocator is.
#[cfg(all(feature = "alloc", feature = "session-unicast"))]
#[derive(Debug)]
pub struct JoinedPorts<const N: usize>(core::cell::Cell<[JoinedPort; N]>);

/// A group a session's links joined: the text of its endpoint, the one copy of its keys
/// ([`UdpGroup::endpoint`](wz_session_core::group_locator::UdpGroup::endpoint)), and the port it
/// was joined on, which differs from the one the endpoint names only for port 0. A place of no
/// text is free: an endpoint is never empty.
#[cfg(all(feature = "alloc", feature = "session-unicast"))]
#[derive(Debug, Clone, Copy)]
struct JoinedPort {
    endpoint: [u8; wz_session_core::caps::MAX_GROUP_ENDPOINT_LEN],
    len: u16,
    port: u16,
}

#[cfg(all(feature = "alloc", feature = "session-unicast"))]
const _: () = assert!(wz_session_core::caps::MAX_GROUP_ENDPOINT_LEN <= u16::MAX as usize);

#[cfg(all(feature = "alloc", feature = "session-unicast"))]
impl JoinedPort {
    const FREE: Self = Self {
        endpoint: [0; wz_session_core::caps::MAX_GROUP_ENDPOINT_LEN],
        len: 0,
        port: 0,
    };

    /// The endpoint's text, empty for a free place.
    fn endpoint(&self) -> &[u8] {
        self.endpoint
            .get(..usize::from(self.len))
            .unwrap_or_default()
    }
}

#[cfg(all(feature = "alloc", feature = "session-unicast"))]
impl<const N: usize> Default for JoinedPorts<N> {
    fn default() -> Self {
        Self(core::cell::Cell::new([JoinedPort::FREE; N]))
    }
}

#[cfg(all(feature = "alloc", feature = "session-unicast"))]
impl<const N: usize> JoinedPorts<N> {
    /// The port `group` was joined on, where a join of it was kept; `None` for its first join.
    /// [`LinkOpenError::GroupPortShared`](wz_session_core::transport_refusal::LinkOpenError::GroupPortShared)
    /// for a first join on the non-zero port another kept group is on, unless the links tell
    /// groups `apart`: port 0 asks the host for a port of its own, which no group is on.
    /// [`LinkOpenError::Exhausted`](wz_session_core::transport_refusal::LinkOpenError::Exhausted)
    /// for a first join once every place holds a group.
    pub fn port_of(
        &self,
        group: &wz_session_core::group_locator::UdpGroup,
        apart: bool,
    ) -> Result<Option<u16>, wz_session_core::transport_refusal::LinkOpenError> {
        let endpoint = group.endpoint().as_bytes();
        let named = group.group().port();
        let mut free = false;
        let mut shared = false;
        let mut kept = None;
        self.each(&mut |joined| {
            if joined.len == 0 {
                free = true;
            } else if joined.endpoint() == endpoint {
                kept = Some(joined.port);
            } else {
                shared |= joined.port == named;
            }
            kept.is_some()
        });
        if kept.is_some() {
            return Ok(kept);
        }
        if shared && named != 0 && !apart {
            return Err(wz_session_core::transport_refusal::LinkOpenError::GroupPortShared);
        }
        if !free {
            return Err(wz_session_core::transport_refusal::LinkOpenError::Exhausted);
        }
        Ok(None)
    }

    /// Whether a group of `group`'s address and non-zero port is kept on another interface than
    /// the one `group` names: one group joined on two interfaces, which a receive that keeps each
    /// datagram by its destination alone cannot tell apart. Port 0 asks for a port of its own.
    pub fn joined_on_another_interface(
        &self,
        group: &wz_session_core::group_locator::UdpGroup,
    ) -> bool {
        if group.group().port() == 0 {
            return false;
        }
        self.each(&mut |joined| {
            core::str::from_utf8(joined.endpoint())
                .ok()
                .and_then(|text| {
                    wz_session_core::group_locator::parse_group_locator(
                        text,
                        wz_session_core::group_locator::PairRule::OF_THE_BUILD,
                    )
                    .ok()
                })
                .is_some_and(|kept| {
                    kept.udp().is_some_and(|kept| {
                        kept.group() == group.group() && kept.iface() != group.iface()
                    })
                })
        })
    }

    /// Keep `port` as the one `group` was joined on, at its first join ([`Self::port_of`], which
    /// found a free place for it).
    pub fn keep(&self, group: &wz_session_core::group_locator::UdpGroup, port: u16) {
        keep_in(&self.0, group, port);
    }

    /// Whether `found` answers true of a place, asked of each in turn until it does.
    // The one place of a session that joins one group is read in the body that asks; a longer
    // table is walked by one body, which the count would otherwise unroll with the question in it.
    #[inline(always)]
    fn each(&self, found: &mut dyn FnMut(&JoinedPort) -> bool) -> bool {
        if N == 1 {
            each_in(&self.0, found)
        } else {
            each_of_many(&self.0, found)
        }
    }
}

/// [`JoinedPorts::each`] over `places`.
#[cfg(all(feature = "alloc", feature = "session-unicast"))]
#[inline(always)]
fn each_in(
    places: &core::cell::Cell<[JoinedPort]>,
    found: &mut dyn FnMut(&JoinedPort) -> bool,
) -> bool {
    places
        .as_slice_of_cells()
        .iter()
        .any(|place| found(&place.get()))
}

/// [`each_in`] out of line.
#[cfg(all(feature = "alloc", feature = "session-unicast"))]
#[inline(never)]
fn each_of_many(
    places: &core::cell::Cell<[JoinedPort]>,
    found: &mut dyn FnMut(&JoinedPort) -> bool,
) -> bool {
    each_in(places, found)
}

/// [`JoinedPorts::keep`] over `places`.
#[cfg(all(feature = "alloc", feature = "session-unicast"))]
#[inline(never)]
fn keep_in(
    places: &core::cell::Cell<[JoinedPort]>,
    group: &wz_session_core::group_locator::UdpGroup,
    port: u16,
) {
    let endpoint = group.endpoint().as_bytes();
    // A group's endpoint is held in a text of the same bound, so it fits a place.
    let Ok(len) = u16::try_from(endpoint.len()) else {
        return;
    };
    let Some(place) = places
        .as_slice_of_cells()
        .iter()
        .find(|place| place.get().len == 0)
    else {
        return;
    };
    let mut kept = JoinedPort::FREE;
    if let Some(text) = kept.endpoint.get_mut(..endpoint.len()) {
        text.copy_from_slice(endpoint);
        kept.len = len;
        kept.port = port;
        place.set(kept);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::Ipv6Addr;

    /// A group kept on another interface is found by its address and its port alone: the same
    /// interface, another group, another port and port 0 are not. Turned red by a lookup that
    /// compares endpoints, or reads the interface of a free place.
    #[cfg(all(feature = "alloc", feature = "session-unicast"))]
    #[test]
    fn a_group_kept_on_another_interface_is_found_by_its_address_and_port() {
        use wz_session_core::group_locator::{parse_group_locator, PairRule, UdpGroup};

        let udp = |endpoint: &str| -> UdpGroup {
            parse_group_locator(endpoint, PairRule::OF_THE_BUILD)
                .expect("a group endpoint")
                .udp()
                .expect("a UDP group")
                .clone()
        };
        let ports = JoinedPorts::<4>::default();
        let elsewhere = udp("udp/239.1.1.1:7447#iface=eth1");
        assert!(!ports.joined_on_another_interface(&elsewhere), "none kept");
        ports.keep(&udp("udp/239.1.1.1:7447#iface=eth0"), 7447);
        assert!(ports.joined_on_another_interface(&elsewhere));
        for (other, why) in [
            ("udp/239.1.1.1:7447#iface=eth0", "the same interface"),
            ("udp/239.1.1.2:7447#iface=eth1", "another group"),
            ("udp/239.1.1.1:7448#iface=eth1", "another port"),
        ] {
            assert!(!ports.joined_on_another_interface(&udp(other)), "{why}");
        }
        ports.keep(&udp("udp/239.1.1.4:0#iface=eth0"), 40000);
        assert!(
            !ports.joined_on_another_interface(&udp("udp/239.1.1.4:0#iface=eth1")),
            "port 0 asks for a port of its own"
        );
    }

    /// A group on the port of another group the session joined is refused where the links tell
    /// no groups apart and let be where they do; the same endpoint again finds the port it kept,
    /// and the same group on another interface is another group on its port; port 0 and a port
    /// of its own are on no other group's port, and the port a port-0 group was given is that
    /// group's. Turned red by a refusal that counts port 0, compares the address, refuses a join
    /// of the same endpoint again, keys a group by less than its endpoint, or ignores `apart`.
    #[cfg(all(feature = "alloc", feature = "session-unicast"))]
    #[test]
    fn a_group_on_a_port_another_joined_group_is_on_is_refused_unless_told_apart() {
        use wz_session_core::group_locator::{parse_group_locator, PairRule, UdpGroup};
        use wz_session_core::transport_refusal::LinkOpenError;

        let udp = |endpoint: &str| -> UdpGroup {
            parse_group_locator(endpoint, PairRule::OF_THE_BUILD)
                .expect("a group endpoint")
                .udp()
                .expect("a UDP group")
                .clone()
        };
        let (first, beside, own, any) = (
            udp("udp/239.1.1.1:7447#iface=lo"),
            udp("udp/239.1.1.2:7447#iface=lo"),
            udp("udp/239.1.1.3:7448#iface=lo"),
            udp("udp/239.1.1.4:0#iface=lo"),
        );
        let ports = JoinedPorts::<4>::default();
        assert_eq!(ports.port_of(&first, false), Ok(None), "the first join");
        ports.keep(&first, 7447);
        assert_eq!(ports.port_of(&first, false), Ok(Some(7447)), "joined again");
        assert_eq!(
            ports.port_of(&udp("udp/239.1.1.1:7447#iface=eth0"), false),
            Err(LinkOpenError::GroupPortShared),
            "the same group on another interface"
        );
        assert_eq!(
            ports.port_of(&beside, false),
            Err(LinkOpenError::GroupPortShared)
        );
        assert_eq!(ports.port_of(&beside, true), Ok(None), "told apart");
        assert_eq!(ports.port_of(&own, false), Ok(None), "a port of its own");
        assert_eq!(ports.port_of(&any, false), Ok(None), "port 0");
        ports.keep(&any, 40_000);
        assert_eq!(
            ports.port_of(&any, false),
            Ok(Some(40_000)),
            "the port given"
        );
        assert_eq!(
            ports.port_of(&udp("udp/239.1.1.5:40000#iface=lo"), false),
            Err(LinkOpenError::GroupPortShared),
            "the port a port-0 group was given"
        );
    }

    /// A table of one place keeps one group: a join of it again finds its port, and the first
    /// join of another, on a port of its own, is refused as exhausted, as is any join once the
    /// table is full. Turned red by a table that grows past its bound, or by a full table that
    /// refuses the group it holds.
    #[cfg(all(feature = "alloc", feature = "session-unicast"))]
    #[test]
    fn a_full_table_of_joined_ports_refuses_a_first_join_and_keeps_its_group() {
        use wz_session_core::group_locator::{parse_group_locator, PairRule, UdpGroup};
        use wz_session_core::transport_refusal::LinkOpenError;

        let udp = |endpoint: &str| -> UdpGroup {
            parse_group_locator(endpoint, PairRule::OF_THE_BUILD)
                .expect("a group endpoint")
                .udp()
                .expect("a UDP group")
                .clone()
        };
        let (held, other) = (
            udp("udp/239.1.1.1:7447#iface=lo"),
            udp("udp/239.1.1.2:7448#iface=lo"),
        );
        let ports = JoinedPorts::<1>::default();
        assert_eq!(ports.port_of(&held, false), Ok(None), "a free place");
        ports.keep(&held, 7447);
        assert_eq!(ports.port_of(&held, false), Ok(Some(7447)), "joined again");
        assert_eq!(ports.port_of(&other, true), Err(LinkOpenError::Exhausted));
        ports.keep(&other, 7448);
        assert_eq!(
            ports.port_of(&held, false),
            Ok(Some(7447)),
            "kept as it was"
        );
        assert_eq!(
            ports.port_of(&other, true),
            Err(LinkOpenError::Exhausted),
            "a keep past the bound keeps nothing"
        );
    }

    /// Every answer of `port_of` (a port found, none, a port shared, a full table) and a look at
    /// the table leave each kept port in place, and a keep writes the one free place it finds.
    /// Turned red by a lookup or a look that moves a place out and does not put it back, or a keep
    /// that writes over a place it did not find free.
    #[cfg(all(feature = "alloc", feature = "session-unicast"))]
    #[test]
    fn every_answer_of_the_joined_ports_leaves_them_kept() {
        use wz_session_core::group_locator::{parse_group_locator, PairRule, UdpGroup};
        use wz_session_core::transport_refusal::LinkOpenError;

        let udp = |endpoint: &str| -> UdpGroup {
            parse_group_locator(endpoint, PairRule::OF_THE_BUILD)
                .expect("a group endpoint")
                .udp()
                .expect("a UDP group")
                .clone()
        };
        let (first, beside, own) = (
            udp("udp/239.1.1.1:7447#iface=lo"),
            udp("udp/239.1.1.2:7447#iface=lo"),
            udp("udp/239.1.1.3:7448#iface=lo"),
        );
        let ports = JoinedPorts::<2>::default();
        ports.keep(&first, 7447);
        let found = || ports.port_of(&first, false);
        assert_eq!(found(), Ok(Some(7447)), "found");
        assert_eq!(found(), Ok(Some(7447)), "found again");
        assert_eq!(ports.port_of(&own, false), Ok(None), "none");
        assert_eq!(found(), Ok(Some(7447)), "kept after none");
        assert_eq!(
            ports.port_of(&beside, false),
            Err(LinkOpenError::GroupPortShared)
        );
        assert_eq!(found(), Ok(Some(7447)), "kept after a refusal");
        let shown = alloc::format!("{ports:?}");
        assert!(shown.contains("7447"), "the look shows the port: {shown}");
        assert_eq!(found(), Ok(Some(7447)), "kept after a look");
        ports.keep(&own, 7448);
        assert_eq!(found(), Ok(Some(7447)), "a keep writes the free place");
        assert_eq!(ports.port_of(&own, false), Ok(Some(7448)));
        assert_eq!(
            ports.port_of(&beside, true),
            Err(LinkOpenError::Exhausted),
            "CONTROL: the table is full"
        );
        assert_eq!(found(), Ok(Some(7447)), "kept after a full table's refusal");
    }

    /// A buffer of the transport's own is as long as asked; a lent one is the session's cell, read
    /// and written as the transport's own is, and its table has it again once the buffer is
    /// dropped, and not before.
    #[cfg(all(feature = "alloc", feature = "session-unicast"))]
    #[test]
    fn a_lent_group_buffer_goes_back_to_its_table_as_it_is_dropped() {
        use wz_session_core::byte_cells::{ByteCells, ByteSource};

        type Rx = GroupRx<[u8; 6]>;
        static CELLS: ByteCells<4, 1> = ByteCells::new();
        let mut own = Rx::lent_or_own(None, || [0u8; 6]);
        assert!(!own.is_lent());
        assert_eq!(own.as_mut_slice().len(), 6, "its own, as long as asked");

        let mut lent = Rx::lent_or_own(CELLS.claim(), || [0u8; 6]);
        assert!(lent.is_lent());
        lent.as_mut_slice().copy_from_slice(b"abcd");
        assert_eq!(lent.as_slice(), b"abcd", "the lent cell, as long as it is");
        assert_eq!(CELLS.in_use(), 1, "held while the buffer is");
        drop(lent);
        assert_eq!(CELLS.in_use(), 0, "the table has its cell again");
    }

    /// A group's buffer is what its session gave it: the lent one; one of the transport's own of
    /// the length the session sized; or, where it sized none, of the widest datagram. An own
    /// buffer the maker has no memory for gives no buffer. Turned red by a sized buffer made at
    /// the widest length, which each group would hold where its session takes memory on use.
    #[cfg(all(
        feature = "session-unicast",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_group_buffer_is_the_one_its_session_gave() {
        use wz_session_core::byte_cells::{ByteCells, ByteSource};

        type Rx = GroupRx<alloc::vec::Vec<u8>>;
        static CELLS: ByteCells<4, 1> = ByteCells::new();
        let own = |len: usize| Some(alloc::vec![0u8; len]);
        let sized = Rx::given(GroupBuffer::Sized(48), 1_500, own).expect("made");
        assert_eq!(sized.as_slice().len(), 48, "the session's batch");
        assert!(!sized.is_lent());
        let widest = Rx::given(GroupBuffer::Unsized, 1_500, own).expect("made");
        assert_eq!(widest.as_slice().len(), 1_500, "the widest datagram");
        let lent = Rx::given(
            GroupBuffer::Lent(CELLS.claim().expect("the cell")),
            1_500,
            own,
        )
        .expect("the lent cell");
        assert!(lent.is_lent());
        assert_eq!(lent.as_slice().len(), 4, "the lent cell, as long as it is");
        assert!(
            Rx::given(GroupBuffer::Sized(48), 1_500, |_| None).is_none(),
            "no memory, no buffer"
        );
        drop(lent);
        assert_eq!(CELLS.in_use(), 0);
    }

    /// `groups` as the source of links whose flags are one task's.
    #[cfg(all(
        feature = "session-unicast",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    fn one_task(groups: HeapGroups) -> impl GroupSource<core::cell::Cell<bool>, Lent = NoneLent> {
        groups
    }

    /// A source of the heap hands each group the length it was sized to, and none given, or a
    /// session that lent no table, the widest. Turned red by a heap source that hands no length,
    /// which leaves each group the widest datagram's buffer.
    #[cfg(all(
        feature = "session-unicast",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_heap_source_hands_each_group_its_sized_length() {
        assert!(matches!(
            one_task(HeapGroups::sized(48, 32)).buffer(),
            Ok(GroupBuffer::Sized(48))
        ));
        assert!(!one_task(HeapGroups::sized(48, 32)).lends());
        assert!(matches!(
            one_task(HeapGroups::default()).buffer(),
            Ok(GroupBuffer::Unsized)
        ));
        assert!(matches!(
            None::<(LentByteCells, LentByteCells)>.buffer(),
            Ok(GroupBuffer::Unsized)
        ));
    }

    /// The ring of a group's link holds the frames its source states, apart from what the group
    /// receives into: of the heap at the length given, a claim of the session's own table of them
    /// where it lent one, and the widest datagram's where a session gave none, which links that
    /// stand in lent tables alone are refused. CONTROL: the table past its one ring lends none, and
    /// has it again as the link's goes. Turned red by a ring cut to the receive buffer's length, or
    /// claimed of the receive buffers' table.
    #[cfg(all(
        feature = "session-unicast",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_groups_ring_is_as_long_as_its_source_states() {
        use crate::link_storage::{BufferSource, HeapBuffers, LentBuffers};
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};
        use wz_session_core::transport_refusal::LinkOpenError;

        let links = HeapBuffers::<core::cell::Cell<bool>>::sized(16, 1);
        let widest = usize::from(UDP_GROUP_DATAGRAM);
        let sized = links
            .group_ring(&one_task(HeapGroups::sized(48, 32)))
            .expect("the heap's");
        assert_eq!((sized.slots(), sized.slot_len()), (LINK_TX_BATCHES, 32));
        let unsized_ring = links
            .group_ring(&one_task(HeapGroups::default()))
            .expect("the heap's");
        assert_eq!(unsized_ring.slot_len(), widest);
        let none_lent = None::<(LentByteCells, LentByteCells)>;
        let links = LentBuffers::<core::cell::Cell<bool>>::default();
        let refused = links.group_ring(&none_lent);
        assert_eq!(refused.err(), Some(LinkOpenError::Exhausted));

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);
        let (read, ring) = (64, 32 * LINK_TX_BATCHES);
        let bytes = [read, ring]
            .map(|each| Arena::byte_cells_bytes(each, 1).expect("within the address space"))
            .iter()
            .sum::<usize>();
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every buffer claimed from it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let read = arena.lend_byte_cells(read, 1).expect("the receive buffers");
        let rings: LentByteCells = arena.lend_byte_cells(ring, 1).expect("the rings");
        let lent = Some((read, rings));
        let held = links.group_ring(&lent).expect("the table's one ring");
        assert_eq!((held.slots(), held.slot_len()), (LINK_TX_BATCHES, 32));
        assert_eq!((read.in_use(), rings.in_use()), (0, 1));
        assert_eq!(
            links.group_ring(&lent).err(),
            Some(LinkOpenError::Exhausted)
        );
        drop(held);
        assert_eq!(rings.in_use(), 0, "the table has its ring again");
    }

    /// Where the links' records are their pipeline's a group's link has them in its pipeline too,
    /// as long as the group's frames, whatever length the session's links are sized to. Turned red
    /// by a group given a ring of one batch there, behind whose held fragment a chain's drop marker
    /// finds no room.
    #[cfg(all(
        feature = "session-unicast",
        feature = "link-pipeline",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_piped_links_group_frames_in_its_pipeline() {
        use crate::link_storage::{BufferSource, PipelineBuffers};
        use wz_session_core::link::records::TxLane;
        use wz_session_core::qos::Priority;

        let links = PipelineBuffers::<core::cell::Cell<bool>>::sized(16);
        let ring = links
            .group_ring(&one_task(HeapGroups::sized(48, 32)))
            .expect("the heap's");
        assert_eq!(ring.slot_len(), 32);
        let lane = TxLane::of(Priority::DEFAULT);
        let first = ring.lend_for(32, 0, lane).expect("a frame of the group's");
        assert_eq!(first.len, 32);
        assert!(ring.lend_for(1, 0, lane).is_some(), "and one behind it");
    }

    /// A kind whose sessions take their links' memory on use lends its groups no buffer, so a
    /// transport of its groups holds its own alone, with no arm for a lent one; a kind that lends
    /// its links tables lends its groups a cell of one. Turned red by a heap source that names a
    /// lent buffer (by not compiling), or by a buffer none lends that a transport has room for.
    #[cfg(all(
        feature = "session-unicast",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_heap_kinds_groups_are_lent_no_buffer() {
        use crate::link_cells::{OnHeap, OnLent, OneTask};
        use core::marker::PhantomData;

        fn same<T>(_: PhantomData<T>, _: PhantomData<T>) {}
        same(
            PhantomData::<GroupLent<OnHeap<OneTask>>>,
            PhantomData::<NoneLent>,
        );
        same(
            PhantomData::<GroupLent<OnLent<OneTask>>>,
            PhantomData::<ByteBuf>,
        );

        let mut own = GroupRx::<[u8; 6], NoneLent>::lent_or_own(None, || [0u8; 6]);
        assert!(!own.is_lent());
        assert_eq!(own.as_mut_slice().len(), 6, "its own, as long as asked");
        assert_eq!(
            core::mem::size_of::<GroupRx<[u8; 6], NoneLent>>(),
            6,
            "no room for a buffer none lends"
        );
        assert!(!None::<(LentByteCells, LentByteCells)>.lends());
    }

    /// An interface is named to a group in the group's own family, and the routing's choice to
    /// either: an address to an IPv6 group, or an index to an IPv4 one, names nothing.
    #[test]
    fn an_interface_is_named_to_a_group_of_its_own_family() {
        let v4 = SocketAddr::from(([224, 0, 0, 224], 7446));
        let v6 = SocketAddr::from((Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1), 7446));
        let address = GroupInterface::V4(Ipv4Addr::new(10, 0, 0, 2));
        let index = GroupInterface::Index(2);
        assert!(GroupInterface::Routing.names_for(&v4));
        assert!(GroupInterface::Routing.names_for(&v6));
        assert!(address.names_for(&v4));
        assert!(!address.names_for(&v6));
        assert!(index.names_for(&v6));
        assert!(!index.names_for(&v4));
    }

    /// A transport that states only what it must, and counts the datagrams it was sent.
    #[derive(Default)]
    struct Socket {
        sent: usize,
    }

    impl GroupTransport for Socket {
        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {}

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            true
        }

        fn send_to_group(&mut self, _datagram: &[u8]) {
            self.sent += 1;
        }

        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }
    }

    /// A transport that reaches its group at the address it holds, and does nothing else.
    struct Addressed(SocketAddr);

    impl GroupTransport for Addressed {
        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {}

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            true
        }

        fn send_to_group(&mut self, _datagram: &[u8]) {}

        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }

        fn group_addr(&self) -> Option<SocketAddr> {
            Some(self.0)
        }
    }

    /// The group's address as a holder generic over its transport reads it.
    fn addr_of(transport: &impl GroupTransport) -> Option<SocketAddr> {
        transport.group_addr()
    }

    /// A group's address is its transport's own answer through each holder that wraps it, either
    /// kind and the box, and none from a transport that states none. Turned red by a holder that
    /// leaves the call to the provided answer (`EitherGroup`, `Box`).
    #[test]
    fn a_groups_address_is_its_transports_through_each_holder() {
        let at = SocketAddr::from(([224, 0, 0, 1], 40_000));
        assert_eq!(
            addr_of(&Socket::default()),
            None,
            "a transport that states none"
        );
        assert_eq!(addr_of(&Addressed(at)), Some(at));
        assert_eq!(
            addr_of(&EitherGroup::<Addressed, Socket>::Left(Addressed(at))),
            Some(at)
        );
        assert_eq!(
            addr_of(&EitherGroup::<Socket, Addressed>::Right(Addressed(at))),
            Some(at)
        );
        assert_eq!(
            addr_of(&EitherGroup::<Addressed, Socket>::Right(Socket::default())),
            None
        );
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        {
            let boxed: alloc::boxed::Box<dyn GroupTransport> =
                alloc::boxed::Box::new(Addressed(at));
            assert_eq!(addr_of(&boxed), Some(at), "boxed");
        }
    }

    /// A transport whose stack names `eth0`, `eth1` and `eth0` again for 192.0.2.7 and says no
    /// NIC holds any other address.
    #[cfg(all(feature = "link-interfaces", feature = "session-unicast"))]
    struct Nics;

    #[cfg(all(feature = "link-interfaces", feature = "session-unicast"))]
    impl GroupTransport for Nics {
        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {}

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            true
        }

        fn send_to_group(&mut self, _datagram: &[u8]) {}

        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }

        fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
            if address == IpAddr::from([192, 0, 2, 7]) {
                each("eth0");
                each("eth1");
                each("eth0");
            }
            true
        }
    }

    /// The NICs a subject names, as a rule reads them, in a row of places with the names first: a
    /// build with no allocator reads them too.
    #[cfg(all(feature = "link-interfaces", feature = "session-unicast"))]
    fn nics(subject: &wz_session_core::link::LinkSubject) -> Option<[Option<&str>; 3]> {
        subject.interfaces.as_ref().map(|subject| {
            let mut names = subject.iter();
            let held = [names.next(), names.next(), names.next()];
            assert_eq!(names.next(), None, "more NICs than a test here names");
            held
        })
    }

    /// The bounds of a runtime that states nothing.
    #[cfg(all(feature = "link-interfaces", feature = "session-unicast"))]
    const BUILD: wz_session_core::link::InterfaceBounds =
        wz_session_core::link::InterfaceBounds::BUILD;

    /// A group joined on a NIC named by its name is a UDP link on that NIC as written, whatever
    /// the stack names for addresses. Turned red by a name read as an address, or a kind left
    /// unstated.
    #[cfg(all(feature = "link-interfaces", feature = "session-unicast"))]
    #[test]
    fn a_group_joined_on_a_named_nic_is_judged_on_that_nic() {
        use wz_session_core::link::LinkKind;
        let subject = group_subject(&Nics, LinkKind::Udp, Some("lo"), BUILD);
        assert_eq!(subject.kind, Some(LinkKind::Udp));
        assert_eq!(nics(&subject), Some([Some("lo"), None, None]));
    }

    /// A group joined on a NIC named by an address is on the NICs the transport's stack names for
    /// it, each once, through each holder that wraps the transport; an address no NIC holds is on
    /// none, which is a definite answer, and NICs past the runtime's bounds are not told. Turned
    /// red by a holder that leaves the call to the provided answer (`EitherGroup`, `Box`), by a
    /// NIC kept once per entry of the stack's list, or by `group_subject` holding the NICs to the
    /// build's bounds in place of those it is lent.
    #[cfg(all(feature = "link-interfaces", feature = "session-unicast"))]
    #[test]
    fn a_group_joined_on_an_address_is_judged_on_the_nics_that_hold_it() {
        use wz_session_core::link::LinkKind;
        let held = Some([Some("eth0"), Some("eth1"), None]);
        let at = Some("192.0.2.7");
        assert_eq!(nics(&group_subject(&Nics, LinkKind::Udp, at, BUILD)), held);
        assert_eq!(
            nics(&group_subject(
                &EitherGroup::<Nics, Socket>::Left(Nics),
                LinkKind::Udp,
                at,
                BUILD
            )),
            held
        );
        assert_eq!(
            nics(&group_subject(
                &EitherGroup::<Socket, Nics>::Right(Nics),
                LinkKind::Udp,
                at,
                BUILD
            )),
            held
        );
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        {
            let boxed: alloc::boxed::Box<dyn GroupTransport> = alloc::boxed::Box::new(Nics);
            assert_eq!(
                nics(&group_subject(&boxed, LinkKind::Udp, at, BUILD)),
                held,
                "boxed"
            );
        }
        assert_eq!(
            nics(&group_subject(
                &Nics,
                LinkKind::Udp,
                Some("192.0.2.8"),
                BUILD
            )),
            Some([None; 3]),
            "an address no NIC holds"
        );
        let one = wz_session_core::link::InterfaceBounds { count: 1, ..BUILD };
        assert_eq!(
            nics(&group_subject(&Nics, LinkKind::Udp, at, one)),
            None,
            "two NICs past a runtime that lends one"
        );
    }

    /// A group joined with no `#iface=` is on the NIC the kernel's route picks, which nothing here
    /// reads: undetermined, not none. Turned red by an empty set in its place, which a rule
    /// narrowed by `interfaces` would read as no NIC.
    #[cfg(all(feature = "link-interfaces", feature = "session-unicast"))]
    #[test]
    fn a_group_joined_without_an_iface_is_on_an_undetermined_nic() {
        use wz_session_core::link::LinkKind;
        let subject = group_subject(&Nics, LinkKind::Udp, None, BUILD);
        assert_eq!(subject.kind, Some(LinkKind::Udp));
        assert_eq!(nics(&subject), None);
    }

    /// A transport whose stack cannot say which NICs hold an address leaves a group joined on that
    /// address undetermined, as the CONTROL, a stack that answers, does not. Turned red by an
    /// unanswered ask read as an answer of none.
    #[cfg(all(feature = "link-interfaces", feature = "session-unicast"))]
    #[test]
    fn a_transport_that_cannot_answer_leaves_an_address_undetermined() {
        use wz_session_core::link::LinkKind;
        let at = Some("192.0.2.7");
        assert_eq!(
            nics(&group_subject(&Socket::default(), LinkKind::Udp, at, BUILD)),
            None
        );
        assert!(
            nics(&group_subject(&Nics, LinkKind::Udp, at, BUILD)).is_some(),
            "the CONTROL"
        );
    }

    /// A receive half handed out boxed answers every read as the half it boxes, those the trait
    /// provides among them: a holder generic over its half holds the box as the half. Turned red by
    /// a read the box leaves to the provided answer (`Box`'s `GroupReceive`), `holds_input` and the
    /// naming of its input to a wait again (`rest_input_wait`) among them.
    #[cfg(all(
        feature = "alloc",
        feature = "session-unicast",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_boxed_receive_half_answers_as_the_half_it_boxes() {
        #[derive(Default)]
        struct Half {
            kept: bool,
            closed: bool,
            rested: usize,
        }

        impl GroupReceive for Half {
            fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
                f(b"member", SocketAddr::from(([192, 0, 2, 7], 7447)));
                true
            }

            fn keeps_input(&self) -> bool {
                true
            }

            fn keep(&mut self) {
                self.kept = true;
            }

            fn lends_until_next_receive(&self) -> bool {
                true
            }

            fn input_wait(&self) -> Option<crate::session_drive::WaitOn> {
                Some(crate::session_drive::WaitOn::Socket(7))
            }

            fn holds_input(&self) -> bool {
                self.kept
            }

            fn failed(&self) -> bool {
                self.closed
            }

            fn awaits_input(&self) -> bool {
                true
            }

            fn await_input(
                &mut self,
                _timeout_us: u64,
                _since_us: u64,
                _now_us: &mut dyn FnMut() -> u64,
            ) -> bool {
                self.kept
            }

            fn rest_input_wait(&mut self) {
                self.rested += 1;
            }

            fn close(&mut self) {
                self.closed = true;
            }
        }

        // What the box answers through the half is read off the half it boxed.
        let mut rested: alloc::boxed::Box<Half> = alloc::boxed::Box::default();
        GroupReceive::rest_input_wait(&mut rested);
        assert_eq!(
            rested.rested, 1,
            "the input named again by the half it boxes"
        );

        let mut boxed: alloc::boxed::Box<dyn GroupReceive> =
            alloc::boxed::Box::new(Half::default());
        let mut read = None;
        assert!(GroupReceive::recv_with(&mut boxed, &mut |bytes, _| read = Some(bytes.len())));
        assert_eq!(read, Some(6));
        assert!(GroupReceive::keeps_input(&boxed));
        assert!(GroupReceive::lends_until_next_receive(&boxed));
        assert_eq!(
            GroupReceive::input_wait(&boxed),
            Some(crate::session_drive::WaitOn::Socket(7))
        );
        assert!(GroupReceive::awaits_input(&boxed));
        assert!(
            !GroupReceive::await_input(&mut boxed, 1, 0, &mut || 0),
            "CONTROL: nothing kept yet"
        );
        assert!(
            !GroupReceive::holds_input(&boxed),
            "CONTROL: nothing taken yet"
        );
        GroupReceive::keep(&mut boxed);
        assert!(
            GroupReceive::holds_input(&boxed),
            "a datagram the half took is input it holds"
        );
        assert!(GroupReceive::await_input(&mut boxed, 1, 0, &mut || 0));
        assert!(!GroupReceive::failed(&boxed));
        GroupReceive::close(&mut boxed);
        assert!(GroupReceive::failed(&boxed), "the close reached the half");
    }

    /// A group of either kind holds a stack's halves as the halves of their own kind, and the half
    /// reads what the stack's half reads. Turned red by a map that holds a half as the other
    /// kind's, or a transport as another kind than its half.
    #[cfg(all(
        feature = "session-unicast",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_groups_halves_are_held_as_their_own_kind() {
        struct Half;

        impl GroupReceive for Half {
            fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
                f(b"member", SocketAddr::from(([192, 0, 2, 7], 7447)));
                true
            }

            fn close(&mut self) {}
        }

        struct Sends;

        impl GroupTransport for Sends {
            fn open(&mut self) -> bool {
                true
            }

            fn close(&mut self) {}

            fn service(&self) {}

            fn carrier_up(&self) -> bool {
                true
            }

            fn send_to_group(&mut self, _datagram: &[u8]) {}

            fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
                false
            }
        }

        impl SplitGroup for Sends {
            type Receive = Half;
        }

        let joined = GroupHalves {
            transport: Sends,
            receive: Half,
        };
        let either: GroupHalves<EitherGroup<Sends, NoGroup>> =
            joined.map(EitherGroup::Left, EitherGroup::Left);
        assert!(matches!(either.transport, EitherGroup::Left(Sends)));
        let mut half = either.receive;
        assert!(matches!(half, EitherGroup::Left(Half)));
        let mut member = false;
        assert!(half.recv_with(&mut |bytes, _| member = bytes == b"member"));
        assert!(member, "the half reads what the stack's half reads");
        assert!(!half.failed() && !half.keeps_input() && half.input_wait().is_none());
        assert!(
            !half.awaits_input() && !half.await_input(1_000, 0, &mut || 0),
            "the provided half waits for nothing"
        );
    }

    /// A stack that cannot tell a full socket from a sent datagram sends the datagram and answers
    /// that it was sent, and has room whenever it is asked.
    #[test]
    fn a_stack_that_cannot_tell_sends_and_answers_sent() {
        let mut socket = Socket::default();
        assert_eq!(socket.try_send_to_group(b"d"), GroupSend::Sent);
        assert_eq!(socket.sent, 1, "the datagram went to the plain send");
        assert!(socket.wait_for_room(1_000));
    }

    /// A stack the session holds boxed answers through the box as it answers itself: a socket
    /// with no room is full through it, and has none to wait for.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_boxed_stack_answers_as_the_stack_does() {
        struct Full;

        impl GroupTransport for Full {
            fn open(&mut self) -> bool {
                true
            }

            fn close(&mut self) {}

            fn service(&self) {}

            fn carrier_up(&self) -> bool {
                true
            }

            fn send_to_group(&mut self, _datagram: &[u8]) {}

            fn try_send_to_group(&mut self, _datagram: &[u8]) -> GroupSend {
                GroupSend::Full
            }

            fn wait_for_room(&self, _timeout_us: u64) -> bool {
                false
            }

            fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
                false
            }
        }

        let mut boxed: alloc::boxed::Box<dyn GroupTransport> = alloc::boxed::Box::new(Full);
        assert_eq!(boxed.try_send_to_group(b"d"), GroupSend::Full);
        assert!(!boxed.wait_for_room(1_000));
        let mut plain: alloc::boxed::Box<dyn GroupTransport> =
            alloc::boxed::Box::new(Socket::default());
        assert_eq!(
            plain.try_send_to_group(b"d"),
            GroupSend::Sent,
            "CONTROL: a stack that cannot tell"
        );
    }

    /// A transport that says nothing of its buffer lends a datagram for the call only; one that
    /// receives into a buffer its session lent says so through the box a session holds it in, and
    /// the box's drop is the buffer's way back to its table. Turned red by a box that does not pass
    /// the answer on, which would leave the session copying, or one that keeps the buffer past its
    /// drop.
    #[cfg(all(
        feature = "alloc",
        feature = "session-unicast",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_lent_buffer_is_told_through_the_box_and_goes_back_with_it() {
        use wz_session_core::byte_cells::{ByteCells, ByteSource};

        static CELLS: ByteCells<8, 1> = ByteCells::new();

        struct Lent {
            _rx: Option<ByteBuf>,
        }

        impl GroupTransport for Lent {
            fn open(&mut self) -> bool {
                true
            }

            fn close(&mut self) {}

            fn service(&self) {}

            fn carrier_up(&self) -> bool {
                true
            }

            fn send_to_group(&mut self, _datagram: &[u8]) {}

            fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
                false
            }

            fn lends_until_next_receive(&self) -> bool {
                true
            }
        }

        let own = Socket::default();
        assert!(!own.lends_until_next_receive(), "lent for the call only");
        let boxed: alloc::boxed::Box<dyn GroupTransport> =
            alloc::boxed::Box::new(Lent { _rx: CELLS.claim() });
        assert!(boxed.lends_until_next_receive());
        assert_eq!(CELLS.in_use(), 1, "the transport holds the buffer");
        drop(boxed);
        assert_eq!(CELLS.in_use(), 0, "its table has it again");
    }
    /// A transport that answers each call as the side it was made for: `Left` is up, takes a
    /// datagram whole and lends one, `Right` is down, full, and frames to 64 bytes.
    struct Sided {
        left: bool,
        sent: usize,
    }

    impl GroupTransport for Sided {
        fn open(&mut self) -> bool {
            self.left
        }

        fn close(&mut self) {}

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            self.left
        }

        fn send_to_group(&mut self, _datagram: &[u8]) {
            self.sent += 1;
        }

        fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
            if self.left {
                self.send_to_group(datagram);
                GroupSend::Sent
            } else {
                GroupSend::Full
            }
        }

        fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            if self.left {
                f(b"left", SocketAddr::from(([192, 0, 2, 1], 7447)));
            }
            self.left
        }

        fn frame_budget(&self) -> u16 {
            if self.left {
                UDP_GROUP_DATAGRAM
            } else {
                64
            }
        }
    }

    /// A group of either kind answers each call as the transport it holds: the side that is up
    /// opens, sends and lends, the side that is down refuses all three and frames to its budget.
    /// Turned red by an arm of `on_group` that answers for the other side, or by a call the enum
    /// leaves to the trait's provided answer (a full socket read as `Sent`, a budget read as
    /// UDP's).
    #[test]
    fn a_group_of_either_kind_answers_as_the_transport_it_holds() {
        let mut left: EitherGroup<Sided, Sided> = EitherGroup::Left(Sided {
            left: true,
            sent: 0,
        });
        let mut right: EitherGroup<Sided, Sided> = EitherGroup::Right(Sided {
            left: false,
            sent: 0,
        });
        assert!(left.open() && left.carrier_up());
        assert!(!right.open() && !right.carrier_up());
        assert_eq!(left.try_send_to_group(b"d"), GroupSend::Sent);
        assert_eq!(right.try_send_to_group(b"d"), GroupSend::Full);
        let mut lent = false;
        assert!(left.recv_with(&mut |bytes, _| lent = bytes == b"left"));
        assert!(lent, "the left side lent its datagram");
        assert!(!right.recv_with(&mut |_, _| panic!("the side that is down lends nothing")));
        assert_eq!(left.frame_budget(), UDP_GROUP_DATAGRAM);
        assert_eq!(right.frame_budget(), 64);
        match (left, right) {
            (EitherGroup::Left(l), EitherGroup::Right(r)) => {
                assert_eq!(l.sent, 1, "the left side took its datagram");
                assert_eq!(r.sent, 0, "the right side was full");
            }
            _ => panic!("each group keeps the side it was made for"),
        }
    }

    /// Links that join no group refuse every group as unsupported, whatever the session gave
    /// them to receive into, and never make a transport. Turned red by a joiner of no groups
    /// that answers anything but unsupported.
    #[cfg(all(
        feature = "session-unicast",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn links_that_join_no_group_refuse_each_as_unsupported() {
        let group = wz_session_core::group_locator::parse_group_locator(
            "udp/239.1.2.3:7447#iface=lo",
            wz_session_core::group_locator::PairRule::OF_THE_BUILD,
        )
        .expect("a group endpoint");
        for rx in [GroupBuffer::<ByteBuf>::Unsized, GroupBuffer::Sized(48)] {
            assert!(matches!(
                NoGroups.join(&group, GroupOptions::default(), rx),
                Err(wz_session_core::transport_refusal::LinkOpenError::Unsupported)
            ));
        }
    }
}

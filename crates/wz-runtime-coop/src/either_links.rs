// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two network stacks as one: the links of a session that opens over whichever of two stacks its
//! open chose, as one stack type, so the engine over them is built once.
//!
//! A library that opens a session either over the host's sockets or over a transport the program
//! supplies would otherwise build an engine for each stack's type, every function of the engine
//! twice, and reach the one a session opened through a table of the engine's functions.
//! [`EitherLinks`] is one stack whose value is one of the two: every link, dial, listener and wait
//! it makes is the chosen stack's, carried in an enum of the same two sides, so a session never
//! mixes the two and a call on it is one match, resolved when the build is made.

use wz_session_core::group_locator::GroupLocator;
use wz_session_core::link::{BoxedLinkDriver, LostCause, RxFrame};

use crate::group_transport::EitherGroup;
use crate::link_cells::{CellRef, CountKind};
use crate::session_drive::{
    Dialled, DynLink, DynSink, LinkListener, LinkOpenError, LinkWait, LinkWaits, Locator,
    OpenedLink, PendingDial, SessionDatagramLink, SessionLinks, SessionWake, SharedPump, WaitOn,
};

/// One of two network stacks, the one a session opens over: every link it opens is that stack's.
pub enum EitherLinks<A, B> {
    /// The first stack.
    Left(A),
    /// The second stack.
    Right(B),
}

/// A link of [`EitherLinks`]: the pump of the stack that opened it.
pub enum EitherPump<P, Q> {
    /// A link the first stack opened.
    Left(P),
    /// A link the second stack opened.
    Right(Q),
}

/// A dial of [`EitherLinks`] under way: the dial of the stack that began it, or `M`, a dial whose
/// link was made by the time it was begun.
pub enum EitherDial<D, E, M> {
    /// A dial the first stack began.
    Left(D),
    /// A dial the second stack began.
    Right(E),
    /// A dial answered already: its link is sent through as either stack's is, behind the table,
    /// so it is held as made and not handed back to the stack that made it, whose own sinks may
    /// be of a type of their own.
    Made(M),
}

/// The waits of [`EitherLinks`]: the chosen stack's, which every handle its links name is one of.
#[derive(Clone)]
pub enum EitherWaits<V, W> {
    /// The first stack's waits.
    Left(V),
    /// The second stack's waits.
    Right(W),
}

/// A listener of [`EitherLinks`]: the chosen stack's, each link it yields marked as that stack's.
pub enum EitherListener<A, B> {
    /// A port the first stack listens on.
    Left(A),
    /// A port the second stack listens on.
    Right(B),
}

/// `opened`, a link of the first stack, sent through behind the table as either stack's is.
fn left_link<P: SharedPump<N>, Q: SharedPump<N>, N: CountKind>(
    opened: OpenedLink<P, N>,
) -> OpenedLink<EitherPump<P, Q>, N> {
    // SAFETY: the two halves are put back together at once, the pump reading what the sink owns.
    unsafe {
        let (sink, pump) = opened.into_parts();
        OpenedLink::new(
            <P::Sink as DynSink>::owner_into_dyn_sink(sink),
            EitherPump::Left(pump),
        )
    }
}

/// `opened`, a link of the second stack, sent through behind the table as either stack's is.
fn right_link<P: SharedPump<N>, Q: SharedPump<N>, N: CountKind>(
    opened: OpenedLink<Q, N>,
) -> OpenedLink<EitherPump<P, Q>, N> {
    // SAFETY: the two halves are put back together at once, the pump reading what the sink owns.
    unsafe {
        let (sink, pump) = opened.into_parts();
        OpenedLink::new(
            <Q::Sink as DynSink>::owner_into_dyn_sink(sink),
            EitherPump::Right(pump),
        )
    }
}

/// `$body` on whichever side `$value` of the enum `$either` holds, bound to `$side`.
macro_rules! on_side {
    ($either:ident, $value:expr, $side:ident => $body:expr) => {
        match $value {
            $either::Left($side) => $body,
            $either::Right($side) => $body,
        }
    };
}

impl<P: SessionDatagramLink, Q: SessionDatagramLink> SessionDatagramLink for EitherPump<P, Q> {
    fn service(&self) {
        on_side!(EitherPump, self, link => link.service())
    }

    fn service_within(&self, max_wait_ms: u64) {
        on_side!(EitherPump, self, link => link.service_within(max_wait_ms))
    }

    fn uses_wake_budget(&self) -> bool {
        on_side!(EitherPump, self, link => link.uses_wake_budget())
    }

    fn try_recv(&self) -> Option<RxFrame> {
        on_side!(EitherPump, self, link => link.try_recv())
    }

    fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        on_side!(EitherPump, self, link => link.recv_with(f))
    }

    fn lost(&self) -> Option<LostCause> {
        on_side!(EitherPump, self, link => link.lost())
    }

    fn take_rx_dropped(&self) -> usize {
        on_side!(EitherPump, self, link => link.take_rx_dropped())
    }

    fn holds_input(&self) -> bool {
        on_side!(EitherPump, self, link => link.holds_input())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn waits_for_buffer(&self) -> bool {
        on_side!(EitherPump, self, link => link.waits_for_buffer())
    }

    fn owes_write(&self) -> bool {
        on_side!(EitherPump, self, link => link.owes_write())
    }

    fn owes_write_if_free(&self) -> Option<bool> {
        on_side!(EitherPump, self, link => link.owes_write_if_free())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn write_owed_now(&self) {
        on_side!(EitherPump, self, link => link.write_owed_now())
    }

    fn keeps_input(&self) -> bool {
        on_side!(EitherPump, self, link => link.keeps_input())
    }

    fn keep(&self) {
        on_side!(EitherPump, self, link => link.keep())
    }

    fn lends_until_next_receive(&self) -> bool {
        on_side!(EitherPump, self, link => link.lends_until_next_receive())
    }

    fn input_wait(&self) -> Option<WaitOn> {
        on_side!(EitherPump, self, link => link.input_wait())
    }

    fn room_wait(&self) -> Option<WaitOn> {
        on_side!(EitherPump, self, link => link.room_wait())
    }
}

/// A link of either stack is shared as its own stack shares it, and read and sent through behind
/// the tables of its traits: the two stacks' links are of two types.
impl<P: SharedPump<N>, Q: SharedPump<N>, N: CountKind> SharedPump<N> for EitherPump<P, Q> {
    type Link = dyn SessionDatagramLink;
    type Sink = dyn BoxedLinkDriver;

    fn share(self) -> CellRef<dyn SessionDatagramLink, N> {
        match self {
            EitherPump::Left(pump) => <P::Link as DynLink>::ref_into_dyn(pump.share()),
            EitherPump::Right(pump) => <Q::Link as DynLink>::ref_into_dyn(pump.share()),
        }
    }
}

impl<P, Q, N, D, E> PendingDial<EitherPump<P, Q>, N>
    for EitherDial<D, E, Dialled<EitherPump<P, Q>, N>>
where
    P: SharedPump<N>,
    Q: SharedPump<N>,
    N: CountKind,
    D: PendingDial<P, N>,
    E: PendingDial<Q, N>,
{
    fn poll(&mut self) -> Option<Result<OpenedLink<EitherPump<P, Q>, N>, LinkOpenError>> {
        match self {
            Self::Left(dial) => dial.poll().map(|made| made.map(left_link)),
            Self::Right(dial) => dial.poll().map(|made| made.map(right_link)),
            Self::Made(dial) => dial.poll(),
        }
    }
}

/// A link made at once is a dial answered already.
impl<D, E, P: SharedPump<N>, N: CountKind> From<OpenedLink<P, N>>
    for EitherDial<D, E, Dialled<P, N>>
{
    fn from(opened: OpenedLink<P, N>) -> Self {
        Self::Made(Dialled::new(opened))
    }
}

impl<V: LinkWaits, W: LinkWaits> LinkWaits for EitherWaits<V, W> {
    fn wait(&self, on: &[LinkWait], timeout_ms: u32) {
        on_side!(EitherWaits, self, waits => waits.wait(on, timeout_ms))
    }

    fn wait_ready(&self, on: &mut [LinkWait], timeout_ms: u32) -> usize {
        on_side!(EitherWaits, self, waits => waits.wait_ready(on, timeout_ms))
    }

    // The chosen stack's: every link of the session is that stack's, so a side that registers
    // nothing leaves its links to the pass's gathered wait, as its own waits always do.
    fn attach(&self, on: WaitOn) {
        on_side!(EitherWaits, self, waits => waits.attach(on))
    }

    fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
        on_side!(EitherWaits, self, waits => waits.wait_room(on, timeout_us))
    }

    type Wake = EitherWake<V::Wake, W::Wake>;

    fn wake(&self) -> Option<Self::Wake> {
        match self {
            EitherWaits::Left(waits) => waits.wake().map(EitherWake::Left),
            EitherWaits::Right(waits) => waits.wake().map(EitherWake::Right),
        }
    }
}

/// The wake of [`EitherWaits`]: the chosen stack's.
pub enum EitherWake<V, W> {
    /// The first stack's wake.
    Left(V),
    /// The second stack's wake.
    Right(W),
}

impl<V: SessionWake, W: SessionWake> SessionWake for EitherWake<V, W> {
    fn on(&self) -> WaitOn {
        on_side!(EitherWake, self, wake => wake.on())
    }

    fn wake(&self) {
        on_side!(EitherWake, self, wake => wake.wake())
    }

    unsafe fn waker(&self) -> core::task::Waker {
        // SAFETY: the caller's contract, which is the chosen stack's wake's.
        on_side!(EitherWake, self, wake => unsafe { wake.waker() })
    }
}

impl<P, Q, N, A, B> LinkListener<EitherPump<P, Q>, N> for EitherListener<A, B>
where
    P: SharedPump<N>,
    Q: SharedPump<N>,
    N: CountKind,
    A: LinkListener<P, N>,
    B: LinkListener<Q, N>,
{
    fn local(&self) -> Locator {
        on_side!(EitherListener, self, listener => listener.local())
    }

    fn accept(&self) -> Result<Option<OpenedLink<EitherPump<P, Q>, N>>, LinkOpenError> {
        match self {
            Self::Left(listener) => listener.accept().map(|taken| taken.map(left_link)),
            Self::Right(listener) => listener.accept().map(|taken| taken.map(right_link)),
        }
    }

    fn input_wait(&self) -> Option<WaitOn> {
        on_side!(EitherListener, self, listener => listener.input_wait())
    }

    fn asked_when_ready(&self) -> bool {
        on_side!(EitherListener, self, listener => listener.asked_when_ready())
    }
}

/// Either side serves the sessions whose handles are counted as `N` counts them, when both do.
impl<N, A, B> SessionLinks<N> for EitherLinks<A, B>
where
    N: CountKind,
    A: SessionLinks<N>,
    B: SessionLinks<N>,
{
    type Pump = EitherPump<A::Pump, B::Pump>;

    type Dial = EitherDial<A::Dial, B::Dial, Dialled<Self::Pump, N>>;

    // A group the chosen stack joined, as that stack's own transport.
    type Group = EitherGroup<A::Group, B::Group>;

    // A port the chosen stack listens on, as that stack's own listener.
    type Listener = EitherListener<A::Listener, B::Listener>;

    // A constant of the type and not of the value: a reader of IPv6 text is linked when either
    // stack may open to an IPv6 end, and the chosen stack refuses a family it does not carry.
    const IPV6: bool = A::IPV6 || B::IPV6;

    // A name is resolved by the chosen stack, so either may answer it; the chosen one that has no
    // resolver answers none. A dial's plan reads the chosen stack's answer (`resolves`).
    const RESOLVES: bool = A::RESOLVES || B::RESOLVES;

    fn resolves(&self) -> bool {
        on_side!(EitherLinks, self, links => links.resolves())
    }

    // A cell of either stack's holds a link of the one chosen; the chosen value answers its own
    // (`link_cell_bytes`), so a session's cells are laid out for it alone.
    const LINK_CELL_BYTES: usize =
        crate::link_cells::larger_cell(A::LINK_CELL_BYTES, B::LINK_CELL_BYTES);

    fn resolve(
        &self,
        name: &crate::locator_text::NamedHost<'_>,
        found: &mut [core::net::SocketAddr],
    ) -> usize {
        on_side!(EitherLinks, self, links => links.resolve(name, found))
    }

    type Waits = EitherWaits<A::Waits, B::Waits>;

    fn waits(&self) -> Self::Waits {
        match self {
            Self::Left(links) => EitherWaits::Left(links.waits()),
            Self::Right(links) => EitherWaits::Right(links.waits()),
        }
    }

    fn open_acceptor(&self, port: u16) -> Result<OpenedLink<Self::Pump, N>, LinkOpenError> {
        match self {
            Self::Left(links) => links.open_acceptor(port).map(left_link),
            Self::Right(links) => links.open_acceptor(port).map(right_link),
        }
    }

    fn open_initiator(&self, to: Locator) -> Result<OpenedLink<Self::Pump, N>, LinkOpenError> {
        match self {
            Self::Left(links) => links.open_initiator(to).map(left_link),
            Self::Right(links) => links.open_initiator(to).map(right_link),
        }
    }

    fn lend_buffers(&mut self, tables: N::Buffers) {
        on_side!(EitherLinks, self, links => links.lend_buffers(tables))
    }

    fn link_cell_bytes(&self) -> usize {
        on_side!(EitherLinks, self, links => links.link_cell_bytes())
    }

    fn lend_cells(&mut self, cells: N::Cells) {
        on_side!(EitherLinks, self, links => links.lend_cells(cells))
    }

    #[cfg(feature = "udp-listen")]
    fn lend_ports(&mut self, ports: N::Ports) -> Result<(), usize> {
        on_side!(EitherLinks, self, links => links.lend_ports(ports))
    }

    fn lend_groups(&mut self, groups: N::Groups) {
        on_side!(EitherLinks, self, links => links.lend_groups(groups))
    }

    fn begin_initiator(&self, to: Locator) -> Result<Self::Dial, LinkOpenError> {
        match self {
            Self::Left(links) => links.begin_initiator(to).map(EitherDial::Left),
            Self::Right(links) => links.begin_initiator(to).map(EitherDial::Right),
        }
    }

    fn open_listener(&self, at: Locator) -> Result<Self::Listener, LinkOpenError> {
        match self {
            Self::Left(links) => links.open_listener(at).map(EitherListener::Left),
            Self::Right(links) => links.open_listener(at).map(EitherListener::Right),
        }
    }

    fn open_group(
        &self,
        endpoint: &str,
        group: &GroupLocator,
    ) -> Result<Self::Group, LinkOpenError> {
        match self {
            Self::Left(links) => links.open_group(endpoint, group).map(EitherGroup::Left),
            Self::Right(links) => links.open_group(endpoint, group).map(EitherGroup::Right),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};

    use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
    use wz_session_core::reliability::Reliability;

    use crate::ip_stack::OwnedHeapLink;
    use crate::link_cells::{CellOwner, CellRc, CellRef};
    use crate::session_drive::Dialled;

    const AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7)), 7447);
    const LEFT: u8 = 1;
    const RIGHT: u8 = 2;

    /// A link that reads and sends through, has nothing to read, and holds input exactly when the
    /// first stack opened it, so a test reads which stack's link it was handed through any handle
    /// on it; what it dropped is its tag.
    struct Held(u8);
    impl SessionDatagramLink for Held {
        fn service(&self) {}
        fn try_recv(&self) -> Option<RxFrame> {
            None
        }
        fn holds_input(&self) -> bool {
            self.0 == LEFT
        }
        fn take_rx_dropped(&self) -> usize {
            usize::from(self.0)
        }
    }
    impl BoxedLinkDriver for Held {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close_blocking(&self) {}
    }

    /// A link tagged `tag` as a stack opens it: held by its sink, its one owner, read behind the
    /// table of the session's link.
    fn made(tag: u8) -> OpenedLink<OwnedHeapLink> {
        let whole = CellRc::try_boxed(Held(tag)).expect("the heap has room");
        let Ok(opened) = crate::ip_link::owned_behind_tables(whole) else {
            panic!("a link made just now has one handle");
        };
        opened
    }

    /// Waits that count the handles of the links registered with them.
    #[derive(Default)]
    struct Registers(core::sync::atomic::AtomicUsize);
    impl LinkWaits for Registers {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, _on: &[LinkWait], _timeout_ms: u32) {}
        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }
        fn attach(&self, on: WaitOn) {
            if let WaitOn::Socket(handle) = on {
                self.0
                    .fetch_add(handle, core::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    /// Either stack's waits register a link's wait with the chosen stack's waits, on either side.
    /// Turned red by an either that leaves `attach` to the provided form, which registers nothing.
    #[test]
    fn either_stacks_waits_register_a_link_with_the_chosen_side() {
        use core::sync::atomic::Ordering;

        let left: EitherWaits<Registers, Room<true>> = EitherWaits::Left(Registers::default());
        left.attach(WaitOn::Socket(3));
        let EitherWaits::Left(side) = &left else {
            panic!("made on the left");
        };
        assert_eq!(side.0.load(Ordering::Relaxed), 3, "the left side's");
        let right: EitherWaits<Room<true>, Registers> = EitherWaits::Right(Registers::default());
        right.attach(WaitOn::Socket(5));
        let EitherWaits::Right(side) = &right else {
            panic!("made on the right");
        };
        assert_eq!(side.0.load(Ordering::Relaxed), 5, "the right side's");
    }

    /// Waits that find room exactly when `ROOM`.
    #[derive(Clone, Copy)]
    struct Room<const ROOM: bool>;
    impl<const ROOM: bool> LinkWaits for Room<ROOM> {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, _on: &[LinkWait], _timeout_ms: u32) {}
        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            ROOM
        }
    }

    /// The first stack: it dials `udp/` alone, takes no port and listens on nothing.
    struct First;
    impl SessionLinks for First {
        type Pump = OwnedHeapLink;
        type Dial = Dialled<OwnedHeapLink>;
        type Group = crate::group_transport::NoGroup;
        type Listener = crate::session_drive::NoListener<OwnedHeapLink>;
        const IPV6: bool = false;
        type Waits = Room<true>;
        fn waits(&self) -> Room<true> {
            Room
        }
        fn open_acceptor(&self, _port: u16) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::AddressInUse)
        }
        fn open_initiator(&self, to: Locator) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            let Some(ip) = to.as_ip() else {
                return Err(LinkOpenError::Unsupported);
            };
            match ip.proto {
                crate::session_drive::LinkProto::Udp => Ok(made(LEFT)),
                _ => Err(LinkOpenError::Unsupported),
            }
        }
        const LINK_CELL_BYTES: usize = 64;
    }

    /// The second stack: it refuses every dial, takes any port, resolves names and listens with
    /// [`OneLink`].
    struct Second<const V6: bool>;
    impl<const V6: bool> SessionLinks for Second<V6> {
        type Pump = OwnedHeapLink;
        type Dial = Dialled<OwnedHeapLink>;
        type Group = crate::group_transport::NoGroup;
        type Listener = OneLink;
        const IPV6: bool = V6;
        const RESOLVES: bool = true;
        type Waits = Room<false>;
        fn waits(&self) -> Room<false> {
            Room
        }
        fn open_acceptor(&self, _port: u16) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Ok(made(RIGHT))
        }
        fn open_initiator(&self, _to: Locator) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Refused)
        }
        const LINK_CELL_BYTES: usize = 128;
        fn open_listener(&self, at: Locator) -> Result<OneLink, LinkOpenError> {
            Ok(OneLink(at, Cell::new(true)))
        }
    }

    /// A listener bound where it was asked, with one connection waiting.
    struct OneLink(Locator, Cell<bool>);
    impl LinkListener<OwnedHeapLink> for OneLink {
        fn local(&self) -> Locator {
            self.0
        }
        fn accept(&self) -> Result<Option<OpenedLink<OwnedHeapLink>>, LinkOpenError> {
            Ok(self.1.replace(false).then(|| made(RIGHT)))
        }
    }

    type Both = EitherLinks<First, Second<true>>;

    fn left() -> Both {
        EitherLinks::Left(First)
    }

    fn right() -> Both {
        EitherLinks::Right(Second)
    }

    /// What a link dropped is asked of the side that holds it, and of the link a shared handle
    /// names. Turned red by a pump or a handle that answers it itself (the trait's provided form)
    /// instead of passing the question on.
    #[test]
    fn a_pump_answers_what_the_link_of_its_side_dropped() {
        // SAFETY: each pump is read while its owner, kept to the test's end, lives.
        let (_left_owner, left_pump) = unsafe { made(LEFT).into_parts() };
        // SAFETY: as above.
        let (_right_owner, right_pump) = unsafe { made(RIGHT).into_parts() };
        let left: EitherPump<OwnedHeapLink, OwnedHeapLink> = EitherPump::Left(left_pump);
        let right: EitherPump<OwnedHeapLink, OwnedHeapLink> = EitherPump::Right(right_pump);
        assert_eq!(left.take_rx_dropped(), usize::from(LEFT));
        assert_eq!(right.take_rx_dropped(), usize::from(RIGHT));
        let shared = crate::session_drive::SharedPump::<crate::link_cells::OneTask>::share(left);
        assert_eq!(shared.take_rx_dropped(), usize::from(LEFT));
    }

    /// Either of two stacks whose links one owner holds hands the sink of a link it dials on as
    /// the driver's trait, held by that owner: the type a session of the heap profile sends
    /// through. Turned red, by not compiling, by an either whose sink names a type of its own or
    /// is held by anything but its one owner.
    #[test]
    fn a_dial_over_an_open_set_hands_on_the_drivers_trait() {
        fn sink_of<L>(links: &L) -> Result<CellOwner<dyn BoxedLinkDriver>, LinkOpenError>
        where
            L: SessionLinks<Pump: crate::session_drive::SharedPump<Sink = dyn BoxedLinkDriver>>,
        {
            links
                .open_initiator(Locator::udp(AT))
                .map(|opened| opened.into_sink())
        }
        assert!(sink_of(&left()).is_ok(), "the first stack dials udp/");
        assert_eq!(
            sink_of(&right()).err(),
            Some(LinkOpenError::Refused),
            "the second stack refuses every dial"
        );
    }

    #[test]
    fn a_dial_is_made_and_refused_by_the_chosen_stack_alone() {
        let made = left()
            .open_initiator(Locator::udp(AT))
            .expect("the first stack dials udp/");
        assert!(matches!(made.pump(), EitherPump::Left(_)));
        assert!(made.pump().holds_input(), "the first stack's link answers");
        // The first stack would have dialled it: the refusal is the second's, with no fallback.
        assert!(matches!(
            right().open_initiator(Locator::udp(AT)),
            Err(LinkOpenError::Refused)
        ));
        assert!(matches!(
            left().open_initiator(Locator::tcp(AT)),
            Err(LinkOpenError::Unsupported)
        ));
    }

    #[test]
    fn a_port_is_taken_by_the_chosen_stack_alone() {
        assert!(matches!(
            left().open_acceptor(7447),
            Err(LinkOpenError::AddressInUse)
        ));
        let taken = right()
            .open_acceptor(7447)
            .expect("the second stack takes any port");
        assert!(matches!(taken.pump(), EitherPump::Right(_)));
        assert!(!taken.pump().holds_input(), "the second stack's link");
    }

    #[test]
    fn a_begun_dial_answers_on_the_side_that_began_it() {
        let mut dial = left()
            .begin_initiator(Locator::udp(AT))
            .expect("the first stack dials udp/");
        assert!(matches!(dial, EitherDial::Left(_)));
        let made = dial
            .poll()
            .expect("a dial made at once answers")
            .expect("and answers its link");
        assert!(matches!(made.pump(), EitherPump::Left(_)));
        assert!(dial.poll().is_none(), "a dial answers once");
        assert!(matches!(
            right().begin_initiator(Locator::udp(AT)),
            Err(LinkOpenError::Refused)
        ));
    }

    /// A link made at once is a dial answered already, which answers its link once, whichever
    /// stack made it. Turned red by a dial that hands the link to a side's own dial, or answers it
    /// twice.
    #[test]
    fn a_link_made_at_once_is_a_dial_answered_already() {
        // SAFETY: the two halves are put back together at once.
        let opened = unsafe {
            let (sink, pump) = made(RIGHT).into_parts();
            OpenedLink::new(
                sink,
                EitherPump::<OwnedHeapLink, OwnedHeapLink>::Right(pump),
            )
        };
        let mut dial: <Both as SessionLinks>::Dial = EitherDial::from(opened);
        assert!(matches!(dial, EitherDial::Made(_)));
        let made = dial
            .poll()
            .expect("the dial answers")
            .expect("with its link");
        assert!(matches!(made.pump(), EitherPump::Right(_)));
        assert!(!made.pump().holds_input(), "the second stack's link");
        assert!(dial.poll().is_none(), "a dial answers once");
    }

    /// A pump is shared as its own stack shares it: a reference on the very link its sink owns,
    /// behind no second pointer, on either side.
    #[test]
    fn a_pump_is_shared_as_its_own_stack_shares_it() {
        let made = left()
            .open_initiator(Locator::udp(AT))
            .expect("the first stack dials udp/");
        // SAFETY: the pump is shared, and its reference read, while `sink` lives, to the test's end.
        let (sink, pump) = unsafe { made.into_parts() };
        let EitherPump::Left(inner) = &pump else {
            panic!("the first stack's link");
        };
        // SAFETY: as above.
        let before = CellRef::as_ptr(&unsafe { inner.reference() });
        let shared = crate::session_drive::SharedPump::share(pump);
        // The first stack hands its reference on: the same link, behind no second pointer.
        assert!(core::ptr::addr_eq(CellRef::as_ptr(&shared), before));
        assert!(shared.holds_input());
        let taken = right()
            .open_acceptor(7447)
            .expect("the second stack takes any port");
        // SAFETY: the pump is shared and read while `taken_sink` lives, to the test's end.
        let (taken_sink, taken_pump) = unsafe { taken.into_parts() };
        let other = crate::session_drive::SharedPump::share(taken_pump);
        assert!(
            !other.holds_input(),
            "the second stack's link, shared by its own form"
        );
        drop((other, taken_sink, shared, sink));
    }

    #[test]
    fn waits_and_cells_are_the_chosen_stacks() {
        assert!(left().waits().wait_room(WaitOn::Socket(3), 0));
        assert!(!right().waits().wait_room(WaitOn::Socket(3), 0));
        assert!(left().waits().wake().is_none());
        assert_eq!(
            [left().link_cell_bytes(), right().link_cell_bytes()],
            [64, 128]
        );
    }

    /// The type's cells are the larger of its two stacks', so a cell laid out by the type alone
    /// holds a link of either; each value still answers its chosen stack's. Turned red by a
    /// constant read off one stack only.
    #[test]
    fn the_types_cells_hold_a_link_of_either_stack() {
        assert_eq!(
            [
                <EitherLinks<First, Second<true>> as SessionLinks>::LINK_CELL_BYTES,
                <EitherLinks<Second<true>, First> as SessionLinks>::LINK_CELL_BYTES,
            ],
            [128, 128]
        );
    }

    /// A dial of an address is planned by the network of the stack the value chose, not by the
    /// type's: a stack with no resolver beside one that has one dials the address its endpoint
    /// writes, where a plan read for a resolver would hand the address to a resolver that stack
    /// has not. CONTROL, held when the test compiles: the type's constant answers for the stack
    /// that resolves. Turned red by a dial planned by the type's constant (`crate::dial::begin`)
    /// in a build without `dial-address-reader`, or by an either that answers `resolves` off one
    /// side.
    #[cfg(target_has_atomic = "ptr")]
    #[test]
    fn a_dial_is_planned_by_the_chosen_stacks_network() {
        type Resolving = EitherLinks<Second<true>, First>;
        const _: () = assert!(
            <Resolving as SessionLinks>::RESOLVES,
            "CONTROL: one stack resolves"
        );
        assert!(Resolving::Left(Second).resolves());
        let chosen = Resolving::Right(First);
        assert!(!chosen.resolves(), "the chosen stack has no resolver");
        let begun =
            crate::dial::begin::<crate::link_cells::OneTask, _>("udp/10.0.0.7:7447", &chosen);
        assert!(
            matches!(
                begun,
                Ok(crate::dial::Begun {
                    pending: EitherDial::Right(_),
                    ..
                })
            ),
            "the address is dialled on the chosen stack"
        );
    }

    #[test]
    fn ipv6_is_opened_when_either_stack_opens_it() {
        assert_eq!(
            [
                <EitherLinks<First, Second<true>> as SessionLinks>::IPV6,
                <EitherLinks<First, Second<false>> as SessionLinks>::IPV6,
            ],
            [true, false]
        );
    }

    #[test]
    fn a_listener_yields_the_links_of_its_own_stack() {
        let at = Locator::tcp(AT);
        let listener = right().open_listener(at).expect("the second stack listens");
        assert_eq!(listener.local(), at);
        assert!(listener.input_wait().is_none());
        let taken = listener
            .accept()
            .expect("the listener is whole")
            .expect("one connection waits");
        assert!(matches!(taken.pump(), EitherPump::Right(_)));
        assert!(!taken.pump().holds_input(), "the second stack's link");
        assert!(matches!(listener.accept(), Ok(None)));
        assert!(matches!(
            left().open_listener(at),
            Err(LinkOpenError::Unsupported)
        ));
        let group = "udp/239.1.2.3:7447#iface=lo";
        let read = wz_session_core::group_locator::parse_group_locator(group).expect("a group");
        assert!(matches!(
            left().open_group(group, &read),
            Err(LinkOpenError::Unsupported)
        ));
    }

    /// Either of two stacks whose links one owner holds hands each link on owned: the link's owner
    /// as the sink, behind the driver's table, and a pump that reads the link of the side that
    /// opened it. Turned red by a side's link handed on as the other side's, or an owner that is
    /// not the sink.
    #[test]
    fn either_of_two_owned_stacks_hands_each_link_on_owned() {
        // The owner is read as the driver it owns: a coercion to the trait object would ask the
        // owner to be one.
        fn owner(sink: &CellOwner<dyn BoxedLinkDriver>) -> &dyn BoxedLinkDriver {
            &**sink
        }
        let dialled = left()
            .open_initiator(Locator::udp(AT))
            .expect("the first stack dials udp/");
        let taken = right()
            .open_acceptor(7447)
            .expect("the second stack takes any port");
        for (opened, tag) in [(dialled, LEFT), (taken, RIGHT)] {
            assert!(matches!(
                owner(opened.sink()).send_blocking(&[], Reliability::Reliable),
                LinkSendOutcome::Sent
            ));
            assert_eq!(
                opened.pump().holds_input(),
                tag == LEFT,
                "the side that opened it"
            );
        }
    }
}

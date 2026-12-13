// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two network stacks as one: the links of a session that opens over whichever of two stacks its
//! open chose, as one stack type, so the engine over them is built once.
//!
//! A library that opens a session either over the host's sockets or over a transport the program
//! supplies would otherwise build an engine for each stack's type, every function of the engine
//! twice, and reach the one a session opened through a table of the engine's functions.
//! [`EitherLinks`] is one stack whose value is one of the two: every link, dial, listener and wait
//! it makes is the chosen stack's, carried in an enum of the same two sides, and a call on it is
//! one match, resolved when the build is made.
//!
//! With `link-settings` the value may be both at once (`EitherLinks::Both`): a session whose
//! endpoints state the system's sockets for some links and the program's transport for others
//! holds the two stacks side by side, as zenoh's transport manager holds a manager of each kind of
//! link, and opens each link over the one its endpoint states. Each link is still one stack's,
//! carried in the same enum, placed in the session's cells and given the session's buffers as a
//! link of either stack alone is, and one wait parks for the links of both (`BothWaits`).

#[cfg(feature = "link-settings")]
use core::task::Waker;

use wz_session_core::group_locator::GroupLocator;
use wz_session_core::link::{BoxedLinkDriver, LostCause};
#[cfg(feature = "link-settings")]
use wz_session_core::link_settings::LinkCarrier;

use crate::group_transport::EitherGroup;
use crate::link_cells::{CellRef, CountKind};
use crate::session_drive::{
    CloseTurn, Dialled, DynLink, DynSink, LinkListener, LinkWait, LinkWaits, Locator, OnUnit,
    OpenedLink, PendingDial, PortOpen, SessionDatagramLink, SessionLinks, SessionWake, SharedPump,
    WaitOn,
};
#[cfg(feature = "link-settings")]
use crate::session_drive::{StackWake, LOOK_US};
use crate::stream_link::DialPeer;
use wz_session_core::transport_refusal::LinkOpenError;

/// One of two network stacks, the one a session opens over: every link it opens is that stack's;
/// or, with `link-settings`, both, each link opened over the one its endpoint states.
pub enum EitherLinks<A, B> {
    /// The first stack.
    Left(A),
    /// The second stack.
    Right(B),
    /// Both stacks, the first the system's sockets and the second the program's transport
    /// (`link-settings`): a link opens over the one its endpoint states
    /// (`SessionLinks::begin_dial_on`, `SessionLinks::open_listener_on`,
    /// `SessionLinks::open_group_on`), and one stated for neither over the config's, the
    /// program's transport, which the session is handed.
    #[cfg(feature = "link-settings")]
    Both(BothStacks<A, B>),
}

/// The two stacks of [`EitherLinks::Both`], and the wake one wait over the links of both parks on
/// (`BothWaits`).
#[cfg(feature = "link-settings")]
pub struct BothStacks<A, B> {
    system: A,
    program: B,
    wake: Option<SharedWake>,
}

#[cfg(feature = "link-settings")]
impl<A, B> EitherLinks<A, B> {
    /// Both stacks at once ([`Self::Both`]): `system`, the system's sockets, and `program`, the
    /// program's transport, for sessions whose handles are counted as `N` counts them. The wake
    /// a wait over both parks on is made here, once for the session (`BothWaits::new`).
    pub fn both<N>(system: A, program: B) -> Self
    where
        N: CountKind,
        A: SessionLinks<N>,
        B: SessionLinks<N>,
    {
        let wake = BothWaits::new(system.waits(), program.waits()).wake;
        Self::Both(BothStacks {
            system,
            program,
            wake,
        })
    }
}

#[cfg(feature = "link-settings")]
impl<A, B> BothStacks<A, B> {
    /// Whether a link stated to ride `carrier` rides the program's transport: the config's carrier
    /// is the program's, since a session over both is handed one.
    fn rides_program(carrier: LinkCarrier) -> bool {
        carrier.rides_program(true)
    }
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

/// The waits of [`EitherLinks`]: the chosen stack's, which every handle its links name is one of,
/// or both stacks' (`BothWaits`).
#[derive(Clone)]
pub enum EitherWaits<V, W> {
    /// The first stack's waits.
    Left(V),
    /// The second stack's waits.
    Right(W),
    /// The waits of both, for links that hold both (`link-settings`).
    #[cfg(feature = "link-settings")]
    Both(BothWaits<V, W>),
}

/// A wake a stack made, under a count of its own: the program's links keep a waker of it for as
/// long as the program holds them (`LinkWaits::wake_beside`), past the session that waits on it,
/// so it is let go of, and the handles it owns closed, with the last waker of it, as `Arc`'s waker
/// keeps what it wakes. A stack's own waker of it may count nothing (`SessionWake::waker`), which
/// no holder past the wake may keep.
#[cfg(feature = "link-settings")]
struct Counted<V>(V);

#[cfg(feature = "link-settings")]
impl<V: SessionWake + 'static> alloc::task::Wake for Counted<V> {
    fn wake(self: alloc::sync::Arc<Self>) {
        self.0.wake();
    }

    fn wake_by_ref(self: &alloc::sync::Arc<Self>) {
        self.0.wake();
    }
}

/// `wake` under a count of its own ([`Counted`]), as a wake whose waker owns what it wakes.
#[cfg(feature = "link-settings")]
fn counted<V: SessionWake + 'static>(wake: V) -> StackWake {
    StackWake {
        on: wake.on(),
        waker: Waker::from(alloc::sync::Arc::new(Counted(wake))),
    }
}

/// A wake a stack made, counted and kept to be handed out again ([`StackWake`]), and whether the
/// program's links wake it as well (`LinkWaits::wake_beside`).
#[cfg(feature = "link-settings")]
#[derive(Clone)]
struct SharedWake {
    on: WaitOn,
    waker: Waker,
    chained: bool,
}

/// The waits of [`EitherLinks::Both`]: the system's, `V`, and the program's transport's, `W`,
/// whose links are the entries that name a link of the program's ([`WaitOn::AppLink`]). One wait
/// over the links of both parks on the system's, with the system's wake beside them, which every
/// wake of the program's links wakes as well: the program's input and room end it as the system's
/// do, and the program's own waits are asked before it parks, without waiting.
#[cfg(feature = "link-settings")]
#[derive(Clone)]
pub struct BothWaits<V, W> {
    system: V,
    program: W,
    wake: Option<SharedWake>,
}

/// How many entries a wait over the links of both, made with no room of its own to sort them in
/// (`LinkWaits::wait`), copies onto its stack: one over more is a look, bounded at a millisecond as
/// a wait on an entry a stack cannot name is.
#[cfg(feature = "link-settings")]
const BOTH_WAIT_SET: usize = 8;

/// Whether `wait` names a link of the program's transport.
#[cfg(feature = "link-settings")]
fn is_program(wait: &LinkWait) -> bool {
    matches!(wait.on, WaitOn::AppLink(_))
}

/// Move the entries of `on` that name a link of the program's to its front: how many they are.
#[cfg(feature = "link-settings")]
fn program_first(on: &mut [LinkWait]) -> usize {
    let mut front = 0usize;
    for at in 0..on.len() {
        if on.get(at).is_some_and(is_program) {
            // `front` never passes `at`; a window of one entry is that entry left where it stands.
            if let Some([first, .., last]) = on.get_mut(front..=at) {
                core::mem::swap(first, last);
            }
            front = front.saturating_add(1);
        }
    }
    front
}

#[cfg(feature = "link-settings")]
impl<V: LinkWaits, W: LinkWaits> BothWaits<V, W> {
    /// The waits of `system` and `program` together: the system's wake, made here, which every
    /// wake of the program's links wakes from now on when the program's waits can
    /// (`LinkWaits::wake_beside`). Where they cannot, or the system makes no wake, a wait over
    /// the links of both is a look bounded at a millisecond.
    pub fn new(system: V, program: W) -> Self {
        let wake = system.wake().map(|wake| {
            let wake = counted(wake);
            let chained = program.wake_beside(&wake.waker);
            SharedWake {
                on: wake.on,
                waker: wake.waker,
                chained,
            }
        });
        Self {
            system,
            program,
            wake,
        }
    }

    /// Park on the system's entries of `on`, those past `split`, and the wake the program's links
    /// wake, for at most `timeout_us`. A set that does not name the wake lends it the place of the
    /// last of the program's entries while it parks, which takes it back after.
    fn park(&self, on: &mut [LinkWait], split: usize, timeout_us: u64) {
        let Some(wake) = self.wake.as_ref().filter(|wake| wake.chained) else {
            if let Some(system) = on.get(split..) {
                self.system.wait(system, timeout_us.min(LOOK_US));
            }
            return;
        };
        let named = LinkWait::input(wake.on);
        if on
            .get(split..)
            .is_some_and(|system| system.contains(&named))
        {
            if let Some(system) = on.get(split..) {
                self.system.wait(system, timeout_us);
            }
            return;
        }
        let Some(at) = split.checked_sub(1) else {
            return;
        };
        let Some(lent) = on.get_mut(at).map(|slot| core::mem::replace(slot, named)) else {
            return;
        };
        if let Some(parked) = on.get(at..) {
            self.system.wait(parked, timeout_us);
        }
        if let Some(slot) = on.get_mut(at) {
            *slot = lent;
        }
    }

    /// [`LinkWaits::wait_ready`] over `on`, whose first `split` entries are the program's and
    /// the rest the system's: the program's are asked first, and the wait parks only when none has
    /// what it waits for. Found ready: every entry of the program's, as the program's own waits
    /// answer them, and the system's a look after the wait finds ready, moved to follow them.
    fn wait_sorted(&self, on: &mut [LinkWait], split: usize, timeout_us: u64) -> usize {
        let ready = self.program.any_ready(on.get(..split).unwrap_or_default());
        if !ready {
            self.park(on, split, timeout_us);
        }
        let found = on
            .get_mut(split..)
            .map_or(0, |system| self.system.wait_ready(system, 0));
        split.saturating_add(found)
    }
}

#[cfg(feature = "link-settings")]
impl<V: LinkWaits, W: LinkWaits> LinkWaits for BothWaits<V, W> {
    fn wait(&self, on: &[LinkWait], timeout_us: u64) {
        let program = on.iter().filter(|wait| is_program(wait)).count();
        if program == 0 {
            self.system.wait(on, timeout_us);
        } else if program == on.len() {
            self.program.wait(on, timeout_us);
        } else {
            let mut set = [LinkWait::input(WaitOn::Wake(0)); BOTH_WAIT_SET];
            match set.get_mut(..on.len()) {
                Some(copy) => {
                    copy.copy_from_slice(on);
                    let split = program_first(copy);
                    let _ = self.wait_sorted(copy, split, timeout_us);
                }
                None => self.system.wait(on, timeout_us.min(LOOK_US)),
            }
        }
    }

    fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        let split = program_first(on);
        if split == 0 {
            self.system.wait_ready(on, timeout_us)
        } else if split == on.len() {
            self.program.wait_ready(on, timeout_us)
        } else {
            self.wait_sorted(on, split, timeout_us)
        }
    }

    // Each link with the waits of the stack it is a link of, as its room is waited on.
    fn attach(&self, on: WaitOn) {
        if matches!(on, WaitOn::AppLink(_)) {
            self.program.attach(on);
        } else {
            self.system.attach(on);
        }
    }

    // Either stack may hold any of the session's handles, so each keeps for all of them.
    fn hold_links(&self, links: usize) -> Result<(), crate::session_drive::LinksRefused> {
        self.system.hold_links(links)?;
        self.program.hold_links(links)
    }

    fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
        if matches!(on, WaitOn::AppLink(_)) {
            self.program.wait_room(on, timeout_us)
        } else {
            self.system.wait_room(on, timeout_us)
        }
    }

    type Wake = StackWake;

    // The one wake made for both stacks, which the program's links wake as well: the session's
    // wake, so a wait that names it parks on nothing more. Counted, as the one the program's links
    // keep is, so it outlives the session while they hold it.
    fn wake(&self) -> Option<StackWake> {
        match &self.wake {
            Some(wake) => Some(StackWake {
                on: wake.on,
                waker: wake.waker.clone(),
            }),
            None => self.system.wake().map(counted),
        }
    }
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

    fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        on_side!(EitherPump, self, link => link.recv_with(f))
    }

    fn lend(&self, f: OnUnit<'_>) -> bool {
        on_side!(EitherPump, self, link => link.lend(f))
    }

    fn lost(&self) -> Option<LostCause> {
        on_side!(EitherPump, self, link => link.lost())
    }

    fn holds_input(&self) -> bool {
        on_side!(EitherPump, self, link => link.holds_input())
    }

    fn holds_whole_unit(&self) -> bool {
        on_side!(EitherPump, self, link => link.holds_whole_unit())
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

    fn write_owed_now(&self) {
        on_side!(EitherPump, self, link => link.write_owed_now())
    }

    fn close_turn(&self, now_us: u64) -> CloseTurn {
        on_side!(EitherPump, self, link => link.close_turn(now_us))
    }

    fn keeps_input(&self) -> bool {
        on_side!(EitherPump, self, link => link.keeps_input())
    }

    fn keep(&self) {
        on_side!(EitherPump, self, link => link.keep())
    }

    fn read_on(&self) {
        on_side!(EitherPump, self, link => link.read_on())
    }

    #[cfg(feature = "transport-lowlatency")]
    fn lean_framing(&self) {
        on_side!(EitherPump, self, link => link.lean_framing())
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

    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    fn step_due_ms(&self) -> Option<u64> {
        on_side!(EitherPump, self, link => link.step_due_ms())
    }

    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    fn expiry_left_ms(&self) -> Option<u64> {
        on_side!(EitherPump, self, link => link.expiry_left_ms())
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

    fn answered_between_steps(&self) -> bool {
        match self {
            Self::Left(dial) => dial.answered_between_steps(),
            Self::Right(dial) => dial.answered_between_steps(),
            Self::Made(dial) => dial.answered_between_steps(),
        }
    }

    fn answer_wait(&self) -> Option<WaitOn> {
        match self {
            Self::Left(dial) => dial.answer_wait(),
            Self::Right(dial) => dial.answer_wait(),
            Self::Made(dial) => dial.answer_wait(),
        }
    }

    // Where either stack's dials may name one.
    const NAMES_ANSWER: bool =
        <D as PendingDial<P, N>>::NAMES_ANSWER || <E as PendingDial<Q, N>>::NAMES_ANSWER;
}

/// A link made at once is a dial answered already.
impl<D, E, P: SharedPump<N>, N: CountKind> From<OpenedLink<P, N>>
    for EitherDial<D, E, Dialled<P, N>>
{
    fn from(opened: OpenedLink<P, N>) -> Self {
        Self::Made(Dialled::new(opened))
    }
}

/// `$body` on whichever waits `$value` of [`EitherWaits`] holds, bound to `$waits`.
macro_rules! on_waits {
    ($value:expr, $waits:ident => $body:expr) => {
        match $value {
            EitherWaits::Left($waits) => $body,
            EitherWaits::Right($waits) => $body,
            #[cfg(feature = "link-settings")]
            EitherWaits::Both($waits) => $body,
        }
    };
}

impl<V: LinkWaits, W: LinkWaits> LinkWaits for EitherWaits<V, W> {
    fn wait(&self, on: &[LinkWait], timeout_us: u64) {
        on_waits!(self, waits => waits.wait(on, timeout_us))
    }

    fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        on_waits!(self, waits => waits.wait_ready(on, timeout_us))
    }

    // The chosen stack's, or for both the stack the link is of: a side that registers nothing
    // leaves its links to the pass's gathered wait, as its own waits always do.
    fn attach(&self, on: WaitOn) {
        on_waits!(self, waits => waits.attach(on))
    }

    fn hold_links(&self, links: usize) -> Result<(), crate::session_drive::LinksRefused> {
        on_waits!(self, waits => waits.hold_links(links))
    }

    fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
        on_waits!(self, waits => waits.wait_room(on, timeout_us))
    }

    fn wake_beside(&self, waker: &core::task::Waker) -> bool {
        on_waits!(self, waits => waits.wake_beside(waker))
    }

    fn any_ready(&self, on: &[LinkWait]) -> bool {
        on_waits!(self, waits => waits.any_ready(on))
    }

    // The chosen stack's set; where both stacks' links lie side by side no set holds both, and
    // the session's reader waits on them as it gathers its waits.
    fn ready_set(&self) -> Option<alloc::boxed::Box<dyn crate::session_drive::ReadySet>> {
        match self {
            EitherWaits::Left(waits) => waits.ready_set(),
            EitherWaits::Right(waits) => waits.ready_set(),
            #[cfg(feature = "link-settings")]
            EitherWaits::Both(_) => None,
        }
    }

    fn makes_ready_sets(&self) -> bool {
        match self {
            EitherWaits::Left(waits) => waits.makes_ready_sets(),
            EitherWaits::Right(waits) => waits.makes_ready_sets(),
            #[cfg(feature = "link-settings")]
            EitherWaits::Both(_) => false,
        }
    }

    type Wake = EitherWake<V::Wake, W::Wake>;

    fn wake(&self) -> Option<Self::Wake> {
        match self {
            EitherWaits::Left(waits) => waits.wake().map(EitherWake::Left),
            EitherWaits::Right(waits) => waits.wake().map(EitherWake::Right),
            #[cfg(feature = "link-settings")]
            EitherWaits::Both(waits) => waits.wake().map(EitherWake::Both),
        }
    }
}

/// The wake of [`EitherWaits`]: the chosen stack's, or the one wake of both.
pub enum EitherWake<V, W> {
    /// The first stack's wake.
    Left(V),
    /// The second stack's wake.
    Right(W),
    /// The system's wake both stacks' links wake (`BothWaits`), held by a count of its own.
    #[cfg(feature = "link-settings")]
    Both(StackWake),
}

/// `$body` on whichever wake `$value` of [`EitherWake`] holds, bound to `$wake`.
macro_rules! on_wake {
    ($value:expr, $wake:ident => $body:expr) => {
        match $value {
            EitherWake::Left($wake) => $body,
            EitherWake::Right($wake) => $body,
            #[cfg(feature = "link-settings")]
            EitherWake::Both($wake) => $body,
        }
    };
}

impl<V: SessionWake, W: SessionWake> SessionWake for EitherWake<V, W> {
    fn on(&self) -> WaitOn {
        on_wake!(self, wake => wake.on())
    }

    fn wake(&self) {
        on_wake!(self, wake => wake.wake())
    }

    unsafe fn waker(&self) -> core::task::Waker {
        // SAFETY: the caller's contract, which is the held wake's.
        on_wake!(self, wake => unsafe { wake.waker() })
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

    fn accept_may_start_work(&self) -> bool {
        on_side!(EitherListener, self, listener => listener.accept_may_start_work())
    }

    #[cfg(feature = "secure-stream")]
    fn waits_for_room(&self) -> bool {
        on_side!(EitherListener, self, listener => listener.waits_for_room())
    }

    fn wake_on_progress(&self, waker: &core::task::Waker) {
        on_side!(EitherListener, self, listener => listener.wake_on_progress(waker));
    }

    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    fn step_due_ms(&self) -> Option<u64> {
        on_side!(EitherListener, self, listener => listener.step_due_ms())
    }

    fn opening(&self) -> PortOpen {
        on_side!(EitherListener, self, listener => listener.opening())
    }
}

/// A begun dial of one stack of [`EitherLinks::Both`], as the side of the enum `side` makes.
#[cfg(all(feature = "link-settings", target_has_atomic = "ptr"))]
fn sided<D, E>(begun: crate::dial::Begun<D>, side: impl FnOnce(D) -> E) -> crate::dial::Begun<E> {
    crate::dial::Begun {
        pending: side(begun.pending),
        #[cfg(feature = "dial-in-flight")]
        walk: begun.walk,
    }
}

/// Either side serves the sessions whose handles are counted as `N` counts them, when both do.
/// Both at once open a link that states no stack over the config's, the program's transport, and
/// one that takes whoever sends first (`open_acceptor`) over the system's sockets, the stack that
/// has such a port.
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

    // A plan is laid out before a stack is chosen, so either stack that opens a stream does.
    const STREAMS: bool = A::STREAMS || B::STREAMS;

    // A name is resolved by the chosen stack, so either may answer it; the chosen one that has no
    // resolver answers none. A dial's plan reads the chosen stack's answer (`resolves`).
    const RESOLVES: bool = A::RESOLVES || B::RESOLVES;

    fn resolves(&self) -> bool {
        match self {
            Self::Left(links) => links.resolves(),
            Self::Right(links) => links.resolves(),
            // A dial that states its stack is planned by that stack's own (`begin_dial_on`).
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.program.resolves(),
        }
    }

    // A cell of either stack's holds a link of the one chosen; the chosen value answers its own
    // (`link_cell_bytes`), so a session's cells are laid out for it alone.
    const LINK_CELL_BYTES: usize =
        crate::link_cells::larger_cell(A::LINK_CELL_BYTES, B::LINK_CELL_BYTES);

    #[cfg(feature = "app-link")]
    const PROGRAM_QUEUES: bool = A::PROGRAM_QUEUES || B::PROGRAM_QUEUES;

    fn resolve(
        &self,
        name: &crate::locator_text::NamedHost<'_>,
        found: &mut [core::net::SocketAddr],
    ) -> usize {
        match self {
            Self::Left(links) => links.resolve(name, found),
            Self::Right(links) => links.resolve(name, found),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.program.resolve(name, found),
        }
    }

    type Waits = EitherWaits<A::Waits, B::Waits>;

    fn waits(&self) -> Self::Waits {
        match self {
            Self::Left(links) => EitherWaits::Left(links.waits()),
            Self::Right(links) => EitherWaits::Right(links.waits()),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => EitherWaits::Both(BothWaits {
                system: both.system.waits(),
                program: both.program.waits(),
                wake: both.wake.clone(),
            }),
        }
    }

    fn open_acceptor(&self, port: u16) -> Result<OpenedLink<Self::Pump, N>, LinkOpenError> {
        match self {
            Self::Left(links) => links.open_acceptor(port).map(left_link),
            Self::Right(links) => links.open_acceptor(port).map(right_link),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.system.open_acceptor(port).map(left_link),
        }
    }

    fn open_initiator(&self, to: Locator) -> Result<OpenedLink<Self::Pump, N>, LinkOpenError> {
        match self {
            Self::Left(links) => links.open_initiator(to).map(left_link),
            Self::Right(links) => links.open_initiator(to).map(right_link),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.program.open_initiator(to).map(right_link),
        }
    }

    // Each stack is told the session's whole count: a link or a port may be either's.
    fn count_rows(&mut self, links: usize, ports: usize) {
        match self {
            Self::Left(stack) => stack.count_rows(links, ports),
            Self::Right(stack) => stack.count_rows(links, ports),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => {
                both.system.count_rows(links, ports);
                both.program.count_rows(links, ports);
            }
        }
    }

    // The chosen stack's table of queues; of two, the one that keeps such a table.
    #[cfg(feature = "app-link")]
    fn program_queues(&self) -> bool {
        match self {
            Self::Left(links) => links.program_queues(),
            Self::Right(links) => links.program_queues(),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.system.program_queues() || both.program.program_queues(),
        }
    }

    // One session lends one table of rows: the stack that keeps it is lent it.
    #[cfg(feature = "app-link")]
    fn lend_program_queues(&mut self, queues: crate::session_drive::LentRows) {
        match self {
            Self::Left(links) => links.lend_program_queues(queues),
            Self::Right(links) => links.lend_program_queues(queues),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => {
                if both.system.program_queues() {
                    both.system.lend_program_queues(queues);
                } else {
                    both.program.lend_program_queues(queues);
                }
            }
        }
    }

    // Both stacks take their links' buffers from the one session's tables.
    fn lend_buffers(&mut self, tables: N::Buffers) {
        match self {
            Self::Left(links) => links.lend_buffers(tables),
            Self::Right(links) => links.lend_buffers(tables),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => {
                both.system.lend_buffers(tables);
                both.program.lend_buffers(tables);
            }
        }
    }

    // Both stacks place their links in the one session's cells, each large enough for either's.
    fn link_cell_bytes(&self) -> usize {
        match self {
            Self::Left(links) => links.link_cell_bytes(),
            Self::Right(links) => links.link_cell_bytes(),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => crate::link_cells::larger_cell(
                both.system.link_cell_bytes(),
                both.program.link_cell_bytes(),
            ),
        }
    }

    fn lend_cells(&mut self, cells: N::Cells) {
        match self {
            Self::Left(links) => links.lend_cells(cells),
            Self::Right(links) => links.lend_cells(cells),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => {
                both.system.lend_cells(cells);
                both.program.lend_cells(cells);
            }
        }
    }

    #[cfg(feature = "dial-in-flight")]
    fn dial_in_flight(&mut self, in_flight: bool) {
        match self {
            Self::Left(links) => links.dial_in_flight(in_flight),
            Self::Right(links) => links.dial_in_flight(in_flight),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => {
                both.system.dial_in_flight(in_flight);
                both.program.dial_in_flight(in_flight);
            }
        }
    }

    #[cfg(feature = "handshake-sieve")]
    fn read_handshakes_through(&mut self, through: bool) {
        match self {
            Self::Left(links) => links.read_handshakes_through(through),
            Self::Right(links) => links.read_handshakes_through(through),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => {
                both.system.read_handshakes_through(through);
                both.program.read_handshakes_through(through);
            }
        }
    }

    #[cfg(feature = "link-interfaces")]
    fn hold_interfaces_to(&mut self, bounds: wz_session_core::link::InterfaceBounds) {
        match self {
            Self::Left(links) => links.hold_interfaces_to(bounds),
            Self::Right(links) => links.hold_interfaces_to(bounds),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => {
                both.system.hold_interfaces_to(bounds);
                both.program.hold_interfaces_to(bounds);
            }
        }
    }

    #[cfg(feature = "dial-address-reader")]
    fn read_dial_addresses(&mut self, reads: bool) {
        match self {
            Self::Left(links) => links.read_dial_addresses(reads),
            Self::Right(links) => links.read_dial_addresses(reads),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => {
                both.system.read_dial_addresses(reads);
                both.program.read_dial_addresses(reads);
            }
        }
    }

    // As `resolves`: the chosen stack's answer.
    #[cfg(feature = "dial-address-reader")]
    fn reads_dial_addresses(&self) -> bool {
        match self {
            Self::Left(links) => links.reads_dial_addresses(),
            Self::Right(links) => links.reads_dial_addresses(),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.program.reads_dial_addresses(),
        }
    }

    // The udp ports that take whoever sends first are the system's.
    #[cfg(feature = "udp-listen")]
    fn lend_ports(&mut self, ports: N::Ports) -> Result<(), usize> {
        match self {
            Self::Left(links) => links.lend_ports(ports),
            Self::Right(links) => links.lend_ports(ports),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.system.lend_ports(ports),
        }
    }

    fn lend_groups(&mut self, groups: N::Groups) {
        match self {
            Self::Left(links) => links.lend_groups(groups),
            Self::Right(links) => links.lend_groups(groups),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => {
                both.system.lend_groups(groups);
                both.program.lend_groups(groups);
            }
        }
    }

    #[cfg(feature = "quic")]
    fn wake_on_progress(&mut self, waker: &core::task::Waker) {
        match self {
            Self::Left(links) => links.wake_on_progress(waker),
            Self::Right(links) => links.wake_on_progress(waker),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => {
                both.system.wake_on_progress(waker);
                both.program.wake_on_progress(waker);
            }
        }
    }

    fn begin_initiator(&self, to: Locator) -> Result<Self::Dial, LinkOpenError> {
        self.begin_initiator_for(to, DialPeer::NONE)
    }

    // The chosen stack's dial is handed the endpoint it reaches.
    fn begin_initiator_for(
        &self,
        to: Locator,
        peer: DialPeer<'_>,
    ) -> Result<Self::Dial, LinkOpenError> {
        match self {
            Self::Left(links) => links.begin_initiator_for(to, peer).map(EitherDial::Left),
            Self::Right(links) => links.begin_initiator_for(to, peer).map(EitherDial::Right),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both
                .program
                .begin_initiator_for(to, peer)
                .map(EitherDial::Right),
        }
    }

    // The next address of a host is dialled on the stack that dialled the one refused.
    fn begin_initiator_as(
        &self,
        earlier: &Self::Dial,
        to: Locator,
        peer: DialPeer<'_>,
    ) -> Result<Self::Dial, LinkOpenError> {
        match (self, earlier) {
            (Self::Left(links), EitherDial::Left(earlier)) => links
                .begin_initiator_as(earlier, to, peer)
                .map(EitherDial::Left),
            (Self::Right(links), EitherDial::Right(earlier)) => links
                .begin_initiator_as(earlier, to, peer)
                .map(EitherDial::Right),
            #[cfg(feature = "link-settings")]
            (Self::Both(both), EitherDial::Left(earlier)) => both
                .system
                .begin_initiator_as(earlier, to, peer)
                .map(EitherDial::Left),
            #[cfg(feature = "link-settings")]
            (Self::Both(both), EitherDial::Right(earlier)) => both
                .program
                .begin_initiator_as(earlier, to, peer)
                .map(EitherDial::Right),
            _ => self.begin_initiator_for(to, peer),
        }
    }

    fn open_listener(&self, at: Locator) -> Result<Self::Listener, LinkOpenError> {
        match self {
            Self::Left(links) => links.open_listener(at).map(EitherListener::Left),
            Self::Right(links) => links.open_listener(at).map(EitherListener::Right),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.program.open_listener(at).map(EitherListener::Right),
        }
    }

    fn open_listener_for(
        &self,
        at: Locator,
        endpoint: &str,
    ) -> Result<Self::Listener, LinkOpenError> {
        match self {
            Self::Left(links) => links
                .open_listener_for(at, endpoint)
                .map(EitherListener::Left),
            Self::Right(links) => links
                .open_listener_for(at, endpoint)
                .map(EitherListener::Right),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both
                .program
                .open_listener_for(at, endpoint)
                .map(EitherListener::Right),
        }
    }

    fn open_group(
        &self,
        endpoint: &str,
        group: &GroupLocator,
        options: crate::group_transport::GroupOptions,
    ) -> Result<crate::group_transport::GroupHalves<Self::Group>, LinkOpenError> {
        match self {
            Self::Left(links) => links
                .open_group(endpoint, group, options)
                .map(crate::group_transport::GroupHalves::left),
            Self::Right(links) => links
                .open_group(endpoint, group, options)
                .map(crate::group_transport::GroupHalves::right),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both
                .program
                .open_group(endpoint, group, options)
                .map(crate::group_transport::GroupHalves::right),
        }
    }

    #[cfg(all(feature = "link-settings", target_has_atomic = "ptr"))]
    fn begin_dial_on(
        &self,
        peer: DialPeer<'_>,
        carrier: LinkCarrier,
    ) -> Result<crate::dial::Begun<Self::Dial>, wz_session_core::transport_refusal::Refusal>
    where
        Self: Sized,
    {
        match self {
            Self::Both(both) if BothStacks::<A, B>::rides_program(carrier) => {
                crate::dial::begin::<N, B>(peer, &both.program)
                    .map(|begun| sided(begun, EitherDial::Right))
            }
            Self::Both(both) => crate::dial::begin::<N, A>(peer, &both.system)
                .map(|begun| sided(begun, EitherDial::Left)),
            _ => crate::dial::begin::<N, Self>(peer, self),
        }
    }

    #[cfg(feature = "link-settings")]
    fn open_listener_on(
        &self,
        at: Locator,
        endpoint: &str,
        carrier: LinkCarrier,
    ) -> Result<Self::Listener, LinkOpenError> {
        match self {
            Self::Both(both) if BothStacks::<A, B>::rides_program(carrier) => both
                .program
                .open_listener_for(at, endpoint)
                .map(EitherListener::Right),
            Self::Both(both) => both
                .system
                .open_listener_for(at, endpoint)
                .map(EitherListener::Left),
            _ => self.open_listener_for(at, endpoint),
        }
    }

    #[cfg(feature = "link-settings")]
    fn open_group_on(
        &self,
        endpoint: &str,
        group: &GroupLocator,
        options: crate::group_transport::GroupOptions,
        carrier: LinkCarrier,
    ) -> Result<crate::group_transport::GroupHalves<Self::Group>, LinkOpenError> {
        match self {
            Self::Both(both) if BothStacks::<A, B>::rides_program(carrier) => both
                .program
                .open_group(endpoint, group, options)
                .map(crate::group_transport::GroupHalves::right),
            Self::Both(both) => both
                .system
                .open_group(endpoint, group, options)
                .map(crate::group_transport::GroupHalves::left),
            _ => self.open_group(endpoint, group, options),
        }
    }

    fn tells_groups_apart(&self) -> bool {
        match self {
            Self::Left(links) => links.tells_groups_apart(),
            Self::Right(links) => links.tells_groups_apart(),
            // Either stack may carry a group, so both must tell groups apart.
            #[cfg(feature = "link-settings")]
            Self::Both(both) => {
                both.system.tells_groups_apart() && both.program.tells_groups_apart()
            }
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

    /// A link that sends through, lends its tag as the one datagram it reads, and holds input
    /// exactly when the first stack opened it, so a test reads which stack's link it was handed
    /// through any handle on it.
    struct Held(u8);
    impl SessionDatagramLink for Held {
        fn service(&self) {}
        fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
            f(&[self.0]);
            true
        }
        fn holds_input(&self) -> bool {
            self.0 == LEFT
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

        fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}
        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }
        fn attach(&self, on: WaitOn) {
            let handle = match on {
                WaitOn::Socket(handle) => handle,
                WaitOn::AppLink(handle) => usize::try_from(handle).unwrap_or(usize::MAX),
                WaitOn::Wake(_) | WaitOn::Event(_) => 0,
            };
            self.0
                .fetch_add(handle, core::sync::atomic::Ordering::Relaxed);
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

    /// Waits that count the handles kept for them, refusing past `most`.
    struct Keeps {
        kept: core::sync::atomic::AtomicUsize,
        most: usize,
    }
    impl Keeps {
        fn up_to(most: usize) -> Self {
            Self {
                kept: core::sync::atomic::AtomicUsize::new(0),
                most,
            }
        }
    }
    impl LinkWaits for Keeps {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}
        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }
        fn hold_links(&self, links: usize) -> Result<(), crate::session_drive::LinksRefused> {
            if links > self.most {
                return Err(crate::session_drive::LinksRefused::NoMemory { bytes: links });
            }
            self.kept
                .fetch_add(links, core::sync::atomic::Ordering::Relaxed);
            Ok(())
        }
    }

    /// Either stack's waits keep the session's handles on the chosen side, and both stacks' on
    /// each side, a refusal of either side the answer. Turned red by an either that leaves
    /// `hold_links` to the provided form, which keeps nothing, or a `BothWaits` that asks one side.
    #[test]
    fn either_stacks_waits_keep_the_sessions_handles_on_the_chosen_side() {
        use crate::session_drive::LinksRefused;
        use core::sync::atomic::Ordering;

        let left: EitherWaits<Keeps, Room<true>> = EitherWaits::Left(Keeps::up_to(8));
        assert_eq!(left.hold_links(4), Ok(()));
        let EitherWaits::Left(side) = &left else {
            panic!("made on the left");
        };
        assert_eq!(side.kept.load(Ordering::Relaxed), 4, "the left side's");
        let right: EitherWaits<Room<true>, Keeps> = EitherWaits::Right(Keeps::up_to(2));
        assert_eq!(
            right.hold_links(3),
            Err(LinksRefused::NoMemory { bytes: 3 }),
            "the right side's refusal"
        );
        #[cfg(feature = "link-settings")]
        {
            let both: EitherWaits<Keeps, Keeps> =
                EitherWaits::Both(BothWaits::new(Keeps::up_to(8), Keeps::up_to(8)));
            assert_eq!(both.hold_links(5), Ok(()));
            let EitherWaits::Both(waits) = &both else {
                panic!("made of both");
            };
            assert_eq!(waits.system.kept.load(Ordering::Relaxed), 5, "the system's");
            assert_eq!(
                waits.program.kept.load(Ordering::Relaxed),
                5,
                "the program's"
            );
            let refused: EitherWaits<Keeps, Keeps> =
                EitherWaits::Both(BothWaits::new(Keeps::up_to(8), Keeps::up_to(1)));
            assert!(
                refused.hold_links(5).is_err(),
                "either side's refusal is the answer"
            );
        }
    }

    /// Both stacks' waits register each link's wait with the waits of the stack it is a link of:
    /// a program link's with the program's, a socket with the system's. Turned red by a
    /// `BothWaits::attach` that registers with one stack alone, or by an either that leaves
    /// `attach` of both to the provided form.
    #[cfg(feature = "link-settings")]
    #[test]
    fn both_stacks_waits_register_each_link_with_its_own_stack() {
        use core::sync::atomic::Ordering;

        let both: EitherWaits<Registers, Registers> =
            EitherWaits::Both(BothWaits::new(Registers::default(), Registers::default()));
        both.attach(WaitOn::Socket(3));
        both.attach(WaitOn::AppLink(5));
        let EitherWaits::Both(waits) = &both else {
            panic!("made of both");
        };
        assert_eq!(
            waits.system.0.load(Ordering::Relaxed),
            3,
            "the socket the system's"
        );
        assert_eq!(
            waits.program.0.load(Ordering::Relaxed),
            5,
            "the program's link the program's"
        );
    }

    /// Waits that tell they make ready sets without making one, as a host's that registers a
    /// socket once tells it.
    #[derive(Clone, Copy, Default)]
    struct MakesSets;
    impl LinkWaits for MakesSets {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}
        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }
        fn makes_ready_sets(&self) -> bool {
            true
        }
    }

    /// Either stack tells whether it makes ready sets as its chosen side tells it, and both stacks
    /// side by side make none, since a set waits on the links of one stack. CONTROL: a stack that
    /// makes no set tells none. Turned red by an either that leaves the question to the provided
    /// form, which asks `ready_set` and finds none here, or by both stacks telling a set.
    #[test]
    fn either_stack_makes_ready_sets_as_its_side_and_both_make_none() {
        let none: EitherWaits<Room<true>, Room<true>> = EitherWaits::Left(Room);
        assert!(!none.makes_ready_sets(), "CONTROL: a stack of no set");
        let left: EitherWaits<MakesSets, Room<true>> = EitherWaits::Left(MakesSets);
        assert!(left.makes_ready_sets(), "the left side's");
        let right: EitherWaits<Room<true>, MakesSets> = EitherWaits::Right(MakesSets);
        assert!(right.makes_ready_sets(), "the right side's");
        #[cfg(feature = "link-settings")]
        {
            let both: EitherWaits<MakesSets, MakesSets> =
                EitherWaits::Both(BothWaits::new(MakesSets, MakesSets));
            assert!(!both.makes_ready_sets(), "both stacks make none");
        }
    }

    /// Waits that find room exactly when `ROOM`.
    #[derive(Clone, Copy)]
    struct Room<const ROOM: bool>;
    impl<const ROOM: bool> LinkWaits for Room<ROOM> {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}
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

    /// The receive is asked of the link of the side that holds it, and of the link a shared
    /// handle names, and lends that link's datagram. Turned red by a pump or a handle that reads
    /// the other side's link, or answers the receive itself instead of passing it on.
    #[test]
    fn a_pump_lends_what_the_link_of_its_side_reads() {
        // SAFETY: each pump is read while its owner, kept to the test's end, lives.
        let (_left_owner, left_pump) = unsafe { made(LEFT).into_parts() };
        // SAFETY: as above.
        let (_right_owner, right_pump) = unsafe { made(RIGHT).into_parts() };
        let left: EitherPump<OwnedHeapLink, OwnedHeapLink> = EitherPump::Left(left_pump);
        let right: EitherPump<OwnedHeapLink, OwnedHeapLink> = EitherPump::Right(right_pump);
        fn lent(link: &dyn SessionDatagramLink) -> Option<u8> {
            let mut tag = None;
            assert!(link.recv_with(&mut |bytes| {
                if let [only] = bytes {
                    tag = Some(*only);
                }
            }));
            let mut thin = None;
            assert!(link.lend(OnUnit::new(
                &mut |bytes: &[u8]| thin = bytes.first().copied()
            )));
            assert_eq!(thin, tag, "both entries of the link lend the one datagram");
            tag
        }
        assert_eq!(lent(&left), Some(LEFT));
        assert_eq!(lent(&right), Some(RIGHT));
        let shared = crate::session_drive::SharedPump::<crate::link_cells::OneTask>::share(left);
        assert_eq!(lent(&shared), Some(LEFT));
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
        let begun = crate::dial::begin::<crate::link_cells::OneTask, _>(
            DialPeer::of("udp/10.0.0.7:7447"),
            &chosen,
        );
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

    /// A plan laid out before a stack is chosen holds streams where either stack opens one, and
    /// datagram links alone where neither does. Turned red by `STREAMS` read off one side.
    #[test]
    fn streams_are_opened_when_either_stack_opens_one() {
        struct Datagrams;
        impl SessionLinks for Datagrams {
            type Pump = OwnedHeapLink;
            type Dial = Dialled<OwnedHeapLink>;
            type Group = crate::group_transport::NoGroup;
            type Listener = crate::session_drive::NoListener<OwnedHeapLink>;
            const STREAMS: bool = false;
            type Waits = Room<true>;
            fn waits(&self) -> Room<true> {
                Room
            }
            fn open_acceptor(
                &self,
                _port: u16,
            ) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
                Err(LinkOpenError::Unsupported)
            }
            fn open_initiator(
                &self,
                _to: Locator,
            ) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
                Err(LinkOpenError::Unsupported)
            }
            const LINK_CELL_BYTES: usize = 64;
        }
        assert_eq!(
            [
                <EitherLinks<Datagrams, Datagrams> as SessionLinks>::STREAMS,
                <EitherLinks<Datagrams, First> as SessionLinks>::STREAMS,
                <EitherLinks<First, Datagrams> as SessionLinks>::STREAMS,
            ],
            [false, true, true]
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
            left().open_group(
                group,
                &read,
                crate::group_transport::GroupOptions::default()
            ),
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

    /// A session over both stacks: the routes of each link by what its endpoint states, and the
    /// one wait over the links of both.
    #[cfg(feature = "link-settings")]
    mod both_stacks {
        extern crate std;

        use super::*;
        use alloc::sync::Arc;
        use alloc::vec;
        use alloc::vec::Vec;
        use std::sync::Mutex;

        use crate::link_cells::OneTask;

        const WAKE: WaitOn = WaitOn::Wake(9);
        const SOCKET: WaitOn = WaitOn::Socket(3);
        const PROGRAM: WaitOn = WaitOn::AppLink(5);

        /// Every wait asked of a stack's waits, with its time.
        type Told = Vec<(Vec<LinkWait>, u64)>;

        /// How many times a wake of [`Kept`]'s was woken.
        #[derive(Default)]
        struct Woken(core::sync::atomic::AtomicUsize);

        impl std::task::Wake for Woken {
            fn wake(self: Arc<Self>) {
                self.wake_by_ref();
            }

            fn wake_by_ref(self: &Arc<Self>) {
                self.0.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
            }
        }

        /// Waits that keep every wait asked of them and wait for nothing: whether they make a
        /// wake, take one beside their links, and find their links ready or with room. Each wake
        /// they make counts its wakes in `woken`, and its waker holds `woken`.
        #[derive(Clone, Default)]
        struct Kept {
            told: Arc<Mutex<Told>>,
            beside: Arc<Mutex<Option<Waker>>>,
            woken: Arc<Woken>,
            makes_wake: bool,
            chains: bool,
            ready: bool,
        }

        impl Kept {
            fn told(&self) -> Told {
                self.told.lock().unwrap().clone()
            }
        }

        impl LinkWaits for Kept {
            type Wake = StackWake;

            fn wait(&self, on: &[LinkWait], timeout_us: u64) {
                self.told.lock().unwrap().push((on.to_vec(), timeout_us));
            }
            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                self.ready
            }
            fn wake(&self) -> Option<StackWake> {
                self.makes_wake.then(|| StackWake {
                    on: WAKE,
                    waker: Waker::from(Arc::clone(&self.woken)),
                })
            }
            fn wake_beside(&self, waker: &Waker) -> bool {
                if self.chains {
                    *self.beside.lock().unwrap() = Some(waker.clone());
                }
                self.chains
            }
            fn any_ready(&self, _on: &[LinkWait]) -> bool {
                self.ready
            }
        }

        fn system() -> Kept {
            Kept {
                makes_wake: true,
                ..Kept::default()
            }
        }

        fn program() -> Kept {
            Kept {
                chains: true,
                ..Kept::default()
            }
        }

        /// A wait over both parks on the system's entries with the system's wake, which the
        /// program's links wake, lent the place of a program's entry and given it back; the
        /// system's are then looked at, and the program's answered found. Turned red by a park
        /// that leaves the wake out, waits on the program's waits, or leaves the lent place.
        #[test]
        fn a_wait_over_both_parks_on_the_systems_wake_in_a_lent_place() {
            let (system, program) = (system(), program());
            let waits = BothWaits::new(system.clone(), program.clone());
            let beside = program.beside.lock().unwrap().clone();
            beside
                .expect("the program's links keep a waker beside theirs")
                .wake();
            assert_eq!(
                system.woken.0.load(core::sync::atomic::Ordering::SeqCst),
                1,
                "the program's links wake the system's wake"
            );
            let mut on = [LinkWait::input(SOCKET), LinkWait::input(PROGRAM)];
            assert_eq!(waits.wait_ready(&mut on, 500_000), 2);
            assert_eq!(
                on,
                [LinkWait::input(PROGRAM), LinkWait::input(SOCKET)],
                "the program's first, its place given back"
            );
            assert_eq!(
                system.told(),
                vec![
                    (
                        vec![LinkWait::input(WAKE), LinkWait::input(SOCKET)],
                        500_000
                    ),
                    (vec![LinkWait::input(SOCKET)], 0),
                ]
            );
            assert!(
                program.told().is_empty(),
                "the program's are asked, not waited on"
            );
            assert_eq!(waits.wake().map(|wake| wake.on), Some(WAKE));
        }

        /// The system's wake the program's links keep a waker of stands while they keep it, past
        /// the waits and the session's wake, and goes with the last of them. Turned red by waits
        /// that hold the system's wake themselves and hand the program a waker of it that counts
        /// nothing (`SessionWake::waker`): the wake would go with the waits.
        #[test]
        fn the_wake_the_programs_links_keep_goes_with_the_last_holder() {
            let (system, program) = (system(), program());
            let waits = BothWaits::new(system.clone(), program.clone());
            let wake = waits.wake().expect("the system makes a wake");
            drop(waits);
            drop(wake);
            assert_eq!(
                Arc::strong_count(&system.woken),
                2,
                "the test's waits and the wake the program's links keep"
            );
            let beside = program
                .beside
                .lock()
                .unwrap()
                .take()
                .expect("the program's links keep a waker beside theirs");
            beside.wake_by_ref();
            assert_eq!(
                system.woken.0.load(core::sync::atomic::Ordering::SeqCst),
                1,
                "it still wakes the system's wake"
            );
            drop(beside);
            assert_eq!(
                Arc::strong_count(&system.woken),
                1,
                "the last holder let the wake go"
            );
        }

        /// A link of the program's with what it waits for ends the wait before it parks; the
        /// system's are looked at. Turned red by a wait that parks first.
        #[test]
        fn a_ready_link_of_the_programs_is_found_without_a_park() {
            let system = system();
            let program = Kept {
                ready: true,
                ..program()
            };
            let waits = BothWaits::new(system.clone(), program);
            let mut on = [LinkWait::input(SOCKET), LinkWait::input(PROGRAM)];
            assert_eq!(waits.wait_ready(&mut on, 500_000), 2);
            assert_eq!(system.told(), vec![(vec![LinkWait::input(SOCKET)], 0)]);
        }

        /// A set that names the wake already parks on it where it stands, with no place lent.
        #[test]
        fn a_set_that_names_the_wake_parks_on_it_as_it_is() {
            let system = system();
            let waits = BothWaits::new(system.clone(), program());
            let mut on = [
                LinkWait::input(PROGRAM),
                LinkWait::input(SOCKET),
                LinkWait::input(WAKE),
            ];
            assert_eq!(waits.wait_ready(&mut on, 500_000), 3);
            let system_set = vec![LinkWait::input(SOCKET), LinkWait::input(WAKE)];
            assert_eq!(
                system.told(),
                vec![(system_set.clone(), 500_000), (system_set, 0)]
            );
        }

        /// Program's links that cannot wake the system's wake, or a system that makes none: the
        /// wait is a look of a millisecond. Turned red by a park that sleeps its time while the
        /// program's links could not end it.
        #[test]
        fn a_wait_no_program_link_can_end_is_a_look() {
            for (system, program) in [(system(), Kept::default()), (Kept::default(), program())] {
                let waits = BothWaits::new(system.clone(), program);
                let mut on = [LinkWait::input(PROGRAM), LinkWait::input(SOCKET)];
                assert_eq!(waits.wait_ready(&mut on, 500_000), 2);
                assert_eq!(
                    system.told(),
                    vec![
                        (vec![LinkWait::input(SOCKET)], LOOK_US),
                        (vec![LinkWait::input(SOCKET)], 0),
                    ]
                );
            }
        }

        /// A wait over one stack's entries alone is that stack's; a set past what a wait copies
        /// onto its stack is a look; room is asked of the stack that names the link. Turned red by
        /// a wait or a room routed to the other stack.
        #[test]
        fn each_entry_is_asked_of_its_own_stack() {
            let (system, program) = (system(), program());
            let waits = BothWaits::new(
                system.clone(),
                Kept {
                    ready: true,
                    ..program.clone()
                },
            );
            waits.wait(&[LinkWait::input(SOCKET)], 300_000);
            assert_eq!(
                system.told(),
                vec![(vec![LinkWait::input(SOCKET)], 300_000)]
            );
            let mut many = vec![LinkWait::input(SOCKET); BOTH_WAIT_SET];
            many.push(LinkWait::input(PROGRAM));
            waits.wait(&many, 300_000);
            assert_eq!(system.told().last(), Some(&(many, LOOK_US)));
            assert!(waits.wait_room(PROGRAM, 0), "the program's link has room");
            assert!(!waits.wait_room(SOCKET, 0), "the system's has none");
            waits.wait(&[LinkWait::input(PROGRAM)], 300_000);
            assert_eq!(
                program.told(),
                vec![(vec![LinkWait::input(PROGRAM)], 300_000)]
            );
        }

        fn both() -> Both {
            EitherLinks::both::<OneTask>(First, Second)
        }

        /// Each link opens over the stack its endpoint states, and one stated for neither over
        /// the program's, which the session was handed; a port that takes whoever sends first is
        /// the system's; cells hold a link of either. Turned red by a route read off the type
        /// alone, or by a statement routed to the other stack.
        #[test]
        fn both_stacks_open_each_link_over_the_one_it_states() {
            let links = both();
            let at = Locator::tcp(AT);
            assert!(matches!(
                links.open_listener_on(at, "", LinkCarrier::Program),
                Ok(EitherListener::Right(_))
            ));
            assert!(matches!(
                links.open_listener_on(at, "", LinkCarrier::Config),
                Ok(EitherListener::Right(_))
            ));
            assert!(matches!(
                links.open_listener_on(at, "", LinkCarrier::System),
                Err(LinkOpenError::Unsupported)
            ));
            assert!(matches!(
                links.open_acceptor(7447),
                Err(LinkOpenError::AddressInUse)
            ));
            assert!(matches!(
                links.open_initiator(Locator::udp(AT)),
                Err(LinkOpenError::Refused)
            ));
            assert_eq!(links.link_cell_bytes(), 128);
            let waits = links.waits();
            assert!(matches!(waits, EitherWaits::Both(_)));
            assert!(waits.wait_room(SOCKET, 0), "the system's room");
            assert!(!waits.wait_room(PROGRAM, 0), "the program's room");
        }

        /// A dial opens over the stack its endpoint states, and the next address of a host over
        /// the stack that dialled the one refused. CONTROL: an address with no dial before it
        /// rides the program's, which refuses it. Turned red by a dial routed by the type, or a
        /// next address dialled on the other stack.
        #[cfg(target_has_atomic = "ptr")]
        #[test]
        fn a_dial_opens_over_the_stack_its_endpoint_states() {
            let links = both();
            let endpoint = "udp/10.0.0.7:7447";
            let Ok(begun) = links.begin_dial_on(DialPeer::of(endpoint), LinkCarrier::System) else {
                panic!("the system's stack dials udp/");
            };
            assert!(matches!(begun.pending, EitherDial::Left(_)));
            assert!(
                links
                    .begin_dial_on(DialPeer::of(endpoint), LinkCarrier::Program)
                    .is_err(),
                "the program's transport refuses every dial"
            );
            assert!(matches!(
                links.begin_initiator_as(&begun.pending, Locator::udp(AT), DialPeer::of(endpoint)),
                Ok(EitherDial::Left(_))
            ));
            assert!(matches!(
                links.begin_initiator(Locator::udp(AT)),
                Err(LinkOpenError::Refused)
            ));
        }
    }
}

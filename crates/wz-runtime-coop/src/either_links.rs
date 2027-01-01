// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two network stacks as one: the links of a session that opens over whichever of two stacks its
//! open chose, as one stack type, so the engine over them is built once.
//!
//! A library that opens a session either over the host's sockets or over a transport the program
//! supplies would otherwise build an engine for each stack's type, every function of the engine
//! twice, and reach the one a session opened through a table of the engine's functions.
//! [`EitherLinks`] is one stack whose value is one of the two: every dial, listener and wait it
//! makes is the chosen stack's, carried in an enum of the same two sides, and a call on it is one
//! match, resolved when the build is made. The links the two make are one type, which the engine
//! reads and sends through as it does a stack's alone, with no match and no table: the two stacks
//! hold their sockets in one place (`crate::erased_socket`), so their drivers are one body.
//!
//! With `link-settings` the value may be both at once (`EitherLinks::Both`): a session whose
//! endpoints state the system's sockets for some links and the program's transport for others
//! holds the two stacks side by side, as zenoh's transport manager holds a manager of each kind of
//! link, and opens each link over the one its endpoint states. Each link is placed in the session's
//! cells and given the session's buffers as a link of either stack alone is, and one wait parks for
//! the links of both (`JoinedWaits`), the one body of every session's waits.

use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};

use wz_session_core::group_locator::GroupLocator;
use wz_session_core::link::HeapRefused;
#[cfg(feature = "link-settings")]
use wz_session_core::link_settings::LinkCarrier;

use crate::group_transport::EitherGroup;
use crate::kept::{HeldWake, Shared};
use crate::link_cells::CountKind;
#[cfg(all(feature = "link-settings", any(unix, windows)))]
use crate::session_drive::BellSleepers;
#[cfg(feature = "link-settings")]
use crate::session_drive::LOOK_US;
use crate::session_drive::{
    begin_in_place, BodyPlace, KeepDial, LinkBody, LinkListener, LinkWait, LinkWaits, LinksShape,
    Locator, PendingDial, PortOpen, SessionLinks, SessionWake, StackWake, WaitOn, WakeRefused,
};
use crate::stream_link::{DialPeer, Taken};
use wz_session_core::transport_refusal::LinkOpenError;

/// One of two network stacks, the one a session opens over: every link it opens is that stack's;
/// or, with `link-settings`, both, each link opened over the one its endpoint states.
// Laid out as the tag and the side after it ([`Tagged`]), so a side is written where the links are
// kept ([`EitherLinks::make_in`]) and never moved there with its tag.
#[repr(u8)]
pub enum EitherLinks<A, B> {
    /// The first stack.
    Left(A),
    /// The second stack.
    Right(B),
    /// Both stacks, the first the system's sockets and the second the program's transport
    /// (`link-settings`): a link opens over the one its endpoint states
    /// (`crate::dial::DialOver`, `SessionLinks::listen_on_in`,
    /// `SessionLinks::open_group_on`), and one stated for neither over the config's, the
    /// program's transport, which the session is handed.
    #[cfg(feature = "link-settings")]
    Both(BothStacks<A, B>),
}

/// Which stack of [`EitherLinks`] a session's links are to be, read before they are made
/// ([`EitherLinks::shape_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EitherSide {
    /// [`EitherLinks::Left`].
    Left,
    /// [`EitherLinks::Right`].
    Right,
    /// [`EitherLinks::Both`].
    #[cfg(feature = "link-settings")]
    Both,
}

impl<A, B> EitherLinks<A, B> {
    /// The stack a dial stated `over` one is begun on: the first, or the second.
    #[inline(always)]
    fn dialled_over(&self, over: crate::dial::DialOver) -> Result<&A, &B> {
        #[cfg(not(feature = "link-settings"))]
        let _ = over;
        match self {
            Self::Left(links) => Ok(links),
            Self::Right(links) => Err(links),
            #[cfg(feature = "link-settings")]
            Self::Both(both) if BothStacks::<A, B>::rides_program(over.carrier) => {
                Err(&both.program)
            }
            #[cfg(feature = "link-settings")]
            Self::Both(both) => Ok(&both.system),
        }
    }

    /// The shape of links of `side`, read before they are made: the chosen stack's type's, or of
    /// both side by side, as the links once made answer it.
    pub const fn shape_of<N: CountKind>(side: EitherSide) -> LinksShape
    where
        A: SessionLinks<N>,
        B: SessionLinks<N>,
    {
        match side {
            EitherSide::Left => LinksShape::of_type::<A, N>(),
            EitherSide::Right => LinksShape::of_type::<B, N>(),
            #[cfg(feature = "link-settings")]
            EitherSide::Both => LinksShape::of_type::<A, N>().beside(LinksShape::of_type::<B, N>()),
        }
    }

    /// The shape these links answer: the chosen stack's own, or both side by side.
    fn shape<N: CountKind>(&self) -> LinksShape
    where
        A: SessionLinks<N>,
        B: SessionLinks<N>,
    {
        match self {
            Self::Left(links) => LinksShape::of::<_, N>(links),
            Self::Right(links) => LinksShape::of::<_, N>(links),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => {
                LinksShape::of::<_, N>(&both.system).beside(LinksShape::of::<_, N>(&both.program))
            }
        }
    }
}

/// A side of [`EitherLinks`] as its `repr(u8)` lays it out: the variant's tag, its place in the
/// enum's list, then the variant's value.
#[repr(C)]
struct Tagged<T> {
    tag: u8,
    side: T,
}

/// What makes each stack of [`EitherLinks`] a session's links are to be, each handed the place it
/// writes its stack whole at ([`EitherLinks::make_in`]).
pub enum EitherMaking<F, G> {
    /// [`EitherLinks::Left`].
    Left(F),
    /// [`EitherLinks::Right`].
    Right(G),
    /// [`EitherLinks::Both`].
    #[cfg(feature = "link-settings")]
    Both(F, G),
}

impl<A, B> EitherLinks<A, B> {
    /// The links of `making` made at `place`, each stack written where it stays: neither is a value
    /// of the caller's frame on its way there.
    ///
    /// # Safety
    /// Each maker writes a whole stack at the place it is handed, valid for its writes and aligned
    /// for it.
    #[inline(always)]
    pub unsafe fn make_in(
        place: &mut MaybeUninit<Self>,
        making: EitherMaking<impl FnOnce(NonNull<A>), impl FnOnce(NonNull<B>)>,
    ) {
        let at = place.as_mut_ptr();
        // SAFETY: `at` is the links' place, and a side's tag and value lie in it as [`Tagged`] lays
        // them out (the enum's `repr(u8)`); each is written once, the value whole by the caller's
        // contract.
        unsafe {
            match making {
                EitherMaking::Left(system) => {
                    let at = at.cast::<Tagged<A>>();
                    system(NonNull::new_unchecked(addr_of_mut!((*at).side)));
                    addr_of_mut!((*at).tag).write(0);
                }
                EitherMaking::Right(program) => {
                    let at = at.cast::<Tagged<B>>();
                    program(NonNull::new_unchecked(addr_of_mut!((*at).side)));
                    addr_of_mut!((*at).tag).write(1);
                }
                #[cfg(feature = "link-settings")]
                EitherMaking::Both(system, program) => {
                    let at = at.cast::<Tagged<BothStacks<A, B>>>();
                    system(NonNull::new_unchecked(addr_of_mut!((*at).side.system)));
                    program(NonNull::new_unchecked(addr_of_mut!((*at).side.program)));
                    addr_of_mut!((*at).tag).write(2);
                }
            }
        }
    }
}

/// The two stacks of [`EitherLinks::Both`].
#[cfg(feature = "link-settings")]
pub struct BothStacks<A, B> {
    system: A,
    program: B,
}

#[cfg(feature = "link-settings")]
impl<A, B> EitherLinks<A, B> {
    /// Both stacks at once ([`Self::Both`]): `system`, the system's sockets, and `program`, the
    /// program's transport. One wait over the links of both is made with the session's waits
    /// (`JoinedWaits`).
    pub fn both(system: A, program: B) -> Self {
        Self::Both(BothStacks { system, program })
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

/// A dial of [`EitherLinks`] under way: the dial of the stack that began it, or of the first for a
/// link made by the time its dial was begun.
pub enum EitherDial<D, E> {
    /// A dial the first stack began.
    Left(D),
    /// A dial the second stack began.
    Right(E),
}

/// A wake a stack made whose waker counts nothing (`SessionWake::waker`), held by a count of its
/// own: the session holds it as a waker of it ([`StackWake`]), so it is let go of, and the handle it
/// owns closed, with the last holder of it.
struct Counted<K>(K);

impl<K: SessionWake> HeldWake for Counted<K> {
    fn wake_held(&self) {
        self.0.wake();
    }
}

/// The system's wake as the program's links wake it beside theirs (`LinkWaits::wake_beside`), and the
/// bell of the sends that wait for room beside the session's reader, which one such wake makes ready
/// too while any of them sleeps: a wait takes the wake it names from the others, so the reader sleeps on
/// the first and the sends on the second. The links keep it for as long as the program holds them, past
/// the session, and what it owns is closed with its last holder.
#[cfg(feature = "link-settings")]
struct Beside<K> {
    wake: K,
    #[cfg(any(unix, windows))]
    sends: wz_host_sync::in_place::Mutex<SendsAsleep, wz_host_sync::RawLock>,
}

/// The sends that sleep for the room of a link of the program's beside the system's ([`Beside`]), and
/// their bell, once the session asked for it (`LinkWaits::bell`).
#[cfg(all(feature = "link-settings", any(unix, windows)))]
struct SendsAsleep {
    bell: Option<core::task::Waker>,
    asleep: BellSleepers,
}

#[cfg(all(feature = "link-settings", any(unix, windows)))]
impl SendsAsleep {
    /// Make the bell ready where `rings`.
    fn ring(&self, rings: bool) {
        if let Some(bell) = self.bell.as_ref().filter(|_| rings) {
            bell.wake_by_ref();
        }
    }
}

#[cfg(feature = "link-settings")]
impl<K: SessionWake> Beside<K> {
    fn of(wake: K) -> Self {
        Self {
            wake,
            #[cfg(any(unix, windows))]
            sends: wz_host_sync::in_place::Mutex::const_new(
                wz_host_sync::RawLock::new(),
                SendsAsleep {
                    bell: None,
                    asleep: BellSleepers::none(),
                },
            ),
        }
    }

    /// Ring `bell` from now on. An image parks no send.
    fn hang(&self, bell: &StackWake) {
        #[cfg(any(unix, windows))]
        {
            self.sends.lock().bell = Some(bell.waker.clone());
        }
        #[cfg(not(any(unix, windows)))]
        let _ = bell;
    }

    /// The bell a wait on `on` names, which makes it a send's: the one wake of it that is not the
    /// reader's.
    #[cfg(any(unix, windows))]
    fn bell_of(&self, on: &[LinkWait]) -> Option<WaitOn> {
        let own = self.wake.on();
        let mut wakes = on.iter().map(|wait| wait.on);
        wakes.find(|on| matches!(on, WaitOn::Wake(_)) && *on != own)
    }

    /// Count a send that waits for a link of the program's asleep: what [`Self::send_wakes`] is told.
    #[cfg(any(unix, windows))]
    fn send_sleeps(&self) -> u32 {
        self.sends.lock().asleep.sleeps()
    }

    /// Whether a send the bell was rung for is still to wake (`LinkWaits::bell_owed`).
    #[cfg(any(unix, windows))]
    fn owes_a_ring(&self) -> bool {
        self.sends.lock().asleep.owes_a_ring()
    }

    /// The wait of a send that named the bell ended, asleep for a link of the program's since `rings`
    /// where it waited for one: the bell, which it may have taken, is rung again for those left.
    #[cfg(any(unix, windows))]
    fn send_wakes(&self, rings: Option<u32>) {
        let mut sends = self.sends.lock();
        let again = match rings {
            Some(rings) => sends.asleep.wakes(rings),
            None => sends.asleep.owes_a_ring(),
        };
        sends.ring(again);
    }
}

#[cfg(feature = "link-settings")]
impl<K: SessionWake> HeldWake for Beside<K> {
    fn wake_held(&self) {
        self.wake.wake();
        #[cfg(any(unix, windows))]
        {
            let mut sends = self.sends.lock();
            let rings = sends.asleep.ring();
            sends.ring(rings);
        }
    }
}

/// Whether a place of the layout `place` holds a value of the layout `value`: as long, and
/// aligned as strictly.
#[cfg(feature = "app-link")]
const fn holds(place: core::alloc::Layout, value: core::alloc::Layout) -> bool {
    place.size() >= value.size() && place.align() >= value.align()
}

/// The session's wake of a stack's `wake`: a wake whose waker owns what it wakes is held as it
/// is; one whose waker counts nothing is held under a count of its own, which the heap may refuse.
fn every_wake<K: SessionWake + 'static>(wake: K) -> Result<StackWake, WakeRefused> {
    wake.into_owning().or_else(|wake| {
        let on = wake.on();
        let held = Shared::try_boxed(Counted(wake)).map_err(|_| HeapRefused)?;
        Ok(StackWake {
            on,
            waker: Shared::into_waker(held),
        })
    })
}

/// The waits of [`EitherLinks`], one body for whichever stacks the session holds: the system's,
/// `V`, the program's transport's, `W`, or, with `link-settings`, both, the program's links
/// then the entries that name a link of the program's ([`WaitOn::AppLink`]). A session over one
/// stack alone waits on that stack's waits as they are, and its wake is that stack's: one over the
/// program's transport makes no waits, handle or wake of the system's, and parks where the
/// program's own calls end the park. One over both parks on the system's waits with the system's
/// wake beside them, which every wake of the program's links wakes as well: the program's input
/// and room end the park as the system's do, and the program's waits are asked before it parks,
/// without waiting. A send that waits beside the session's reader parks there too, on the bell it names
/// ([`Beside`]). Once the session's reader waits on a readiness set
/// (docs/design/receive-one-reader.md, D1.5), the system's side here is that set.
#[derive(Clone)]
pub struct JoinedWaits<V: LinkWaits, W>(Sides<V, W>);

/// The stacks whose waits a session holds ([`JoinedWaits`]).
enum Sides<V: LinkWaits, W> {
    /// The system's sockets alone.
    System(V),
    /// The program's transport alone.
    Program(W),
    /// The system's sockets and, beside them, the program's transport.
    #[cfg(feature = "link-settings")]
    Both(V, ProgramSide<V::Wake, W>),
}

impl<V: LinkWaits + Clone, W: Clone> Clone for Sides<V, W> {
    fn clone(&self) -> Self {
        match self {
            Self::System(system) => Self::System(system.clone()),
            Self::Program(program) => Self::Program(program.clone()),
            #[cfg(feature = "link-settings")]
            Self::Both(system, program) => Self::Both(system.clone(), program.clone()),
        }
    }
}

/// The program's side of waits over both stacks: its waits, and the system's wake the program's links
/// wake beside theirs ([`Beside`]); none where the system makes no wake or the program's links cannot
/// wake one beside theirs, every park then a look; the refusal of one the system was to make, which
/// the session's ask of its wake answers.
#[cfg(feature = "link-settings")]
struct ProgramSide<K, W> {
    waits: W,
    beside: Result<Option<Shared<Beside<K>>>, WakeRefused>,
}

#[cfg(feature = "link-settings")]
impl<K, W> ProgramSide<K, W> {
    /// The wake the program's links wake, where one was made.
    fn beside(&self) -> Option<&Shared<Beside<K>>> {
        self.beside.as_ref().ok()?.as_ref()
    }
}

#[cfg(feature = "link-settings")]
impl<K, W: LinkWaits> ProgramSide<K, W> {
    /// A wait over the system's waits ended: the wake the program's links wake writes again.
    fn waited(&self) {
        if self.beside().is_some() {
            self.waits.beside_waited();
        }
    }
}

#[cfg(feature = "link-settings")]
impl<K, W: Clone> Clone for ProgramSide<K, W> {
    fn clone(&self) -> Self {
        Self {
            waits: self.waits.clone(),
            beside: self.beside.clone(),
        }
    }
}

/// How many entries a wait that names a link of the program's, made with no room of its own to
/// sort them in (`LinkWaits::wait`), copies onto its stack: one over more is a look, bounded at a
/// millisecond as a wait on an entry a stack cannot name is.
#[cfg(feature = "link-settings")]
const JOINED_WAIT_SET: usize = 8;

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

impl<V: LinkWaits, W: LinkWaits> JoinedWaits<V, W> {
    /// The waits of a session over the system's sockets alone.
    pub(crate) fn system(system: V) -> Self {
        Self(Sides::System(system))
    }

    /// The waits of a session over the program's transport alone.
    pub(crate) fn program(program: W) -> Self {
        Self(Sides::Program(program))
    }

    /// The waits of `system` and `program` together: the system's wake, made here, which every
    /// wake of the program's links wakes from now on where the program's waits can, once until a
    /// wait over both ends (`LinkWaits::wake_beside`). Made once for the session, as its waits are
    /// taken (`SessionLinks::waits`).
    #[cfg(feature = "link-settings")]
    pub(crate) fn joined(system: V, program: W) -> Self {
        let beside = Self::made_beside(&system, &program);
        Self(Sides::Both(
            system,
            ProgramSide {
                waits: program,
                beside,
            },
        ))
    }

    /// The wake [`Self::joined`] has the links of `program` wake, or the refusal of it.
    #[cfg(feature = "link-settings")]
    fn made_beside(
        system: &V,
        program: &W,
    ) -> Result<Option<Shared<Beside<V::Wake>>>, WakeRefused> {
        let Some(wake) = system.wake()? else {
            return Ok(None);
        };
        let beside = Shared::try_boxed(Beside::of(wake)).map_err(|_| HeapRefused)?;
        let woken = program.wake_beside(&Shared::into_waker(beside.clone()));
        Ok(woken.then_some(beside))
    }

    /// The session's wake over both stacks: the program's, which writes the system's as the links' do,
    /// else the system's own.
    #[cfg(feature = "link-settings")]
    fn wake_over(beside: &Shared<Beside<V::Wake>>, program: &W) -> Result<StackWake, WakeRefused> {
        Ok(StackWake {
            on: beside.wake.on(),
            waker: match program.wake()? {
                Some(own) => every_wake(own)?.waker,
                None => Shared::into_waker(beside.clone()),
            },
        })
    }

    /// Wait on the system's entries of `on`, those past `split`, for at most `timeout_us`, and lower
    /// the mark of its wake, which that wait drained where it found it written: how many it found
    /// ready, moved to their front. None, and no wait, where there are none.
    #[cfg(feature = "link-settings")]
    fn wait_system(
        system: &V,
        program: &ProgramSide<V::Wake, W>,
        on: &mut [LinkWait],
        split: usize,
        timeout_us: u64,
    ) -> usize {
        let Some(entries) = on.get_mut(split..).filter(|entries| !entries.is_empty()) else {
            return 0;
        };
        let found = system.wait_ready(entries, timeout_us);
        program.waited();
        found
    }

    /// Park on the system's waits until one of `on`, whose first `split` entries name links of the
    /// program's that keep the wake beside theirs, has what it waits for, or `timeout_us` passed:
    /// how many of the system's entries were found ready, moved to their front.
    #[cfg(feature = "link-settings")]
    fn park(
        system: &V,
        program: &ProgramSide<V::Wake, W>,
        on: &mut [LinkWait],
        split: usize,
        timeout_us: u64,
    ) -> usize {
        let Some(beside) = program.beside() else {
            // Nothing the program's links bring ends the park: a look, over the system's entries,
            // or, where there are none, over the program's, which the system's waits cannot name
            // and so bound at a look.
            let look_us = timeout_us.min(LOOK_US);
            if split == on.len() {
                system.wait(on, look_us);
            }
            return Self::wait_system(system, program, on, split, look_us);
        };
        let named = LinkWait::input(beside.wake.on());
        if on
            .get(split..)
            .is_some_and(|entries| entries.contains(&named))
        {
            return Self::wait_system(system, program, on, split, timeout_us);
        }
        // The wake is lent the place of the last of the program's entries for the wait, and gives
        // it back ahead of what the wait found.
        let at = split.saturating_sub(1);
        let Some(lent) = on.get_mut(at).map(|slot| core::mem::replace(slot, named)) else {
            return 0;
        };
        let found = Self::wait_system(system, program, on, at, timeout_us);
        let Some(parked) = on.get_mut(at..) else {
            return 0;
        };
        // A wait moves the entries it is handed and drops none, so the wake's is there: among the
        // found or past them. Moved to the end of the found and then to the front, it leaves the
        // system's that were found behind the place it gives back.
        let Some(place) = parked.iter().position(|wait| *wait == named) else {
            return found;
        };
        let found = if place < found {
            found.saturating_sub(1)
        } else {
            found
        };
        parked.swap(place, found);
        parked.swap(0, found);
        if let Some(slot) = parked.first_mut() {
            *slot = lent;
        }
        found
    }

    /// [`LinkWaits::wait_ready`] over `on`, whose first `split` entries, one at least, name links
    /// of the program's and the rest the system's handles: the program's are looked at first, and
    /// the wait parks only when none has what it waits for, in one wait of the system's, after
    /// which they are looked at again. Found ready: the entries of each stack that its own waits
    /// found, the program's first.
    ///
    /// The mark of the system's wake is lowered as the system's wait ends and before that second
    /// look, so a wake left out between the two marked what the look finds.
    #[cfg(feature = "link-settings")]
    fn wait_sorted(
        system: &V,
        program: &ProgramSide<V::Wake, W>,
        on: &mut [LinkWait],
        split: usize,
        timeout_us: u64,
    ) -> usize {
        let look = |on: &mut [LinkWait]| {
            on.get_mut(..split)
                .map_or(0, |links| program.waits.wait_ready(links, 0))
        };
        let mut ready = look(on);
        let found = if ready != 0 || timeout_us == 0 {
            Self::wait_system(system, program, on, split, 0)
        } else {
            // Asked with the transport's waker kept, so what comes for them from here on wakes
            // the system's wake.
            let asked = on.get(..split).unwrap_or_default();
            let found = if program.waits.any_ready(asked) {
                Self::wait_system(system, program, on, split, 0)
            } else {
                Self::park(system, program, on, split, timeout_us)
            };
            ready = look(on);
            found
        };
        found_first(on, ready, split, found)
    }

    /// [`LinkWaits::wait_ready`] over `on`, which names no bell of a send's.
    #[inline(never)]
    fn wait_of_the_reader(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        match &self.0 {
            Sides::System(system) => system.wait_ready(on, timeout_us),
            Sides::Program(program) => program.wait_ready(on, timeout_us),
            #[cfg(feature = "link-settings")]
            Sides::Both(system, program) => match program_first(on) {
                0 => Self::wait_system(system, program, on, 0, timeout_us),
                split => Self::wait_sorted(system, program, on, split, timeout_us),
            },
        }
    }

    /// [`LinkWaits::wait_ready`] over `on`, which names `bell`, the bell of the sends that wait beside
    /// the session's reader: as [`Self::wait_sorted`], parked on the bell, so nothing the reader sleeps
    /// on is taken. The bell is among none of the found: who rang it for more than a link of the
    /// program's says so itself.
    ///
    /// Counted asleep before the mark of the wake beside the program's links is lowered, and that before
    /// they are looked at: a wake made after the look finds the mark down and the send asleep, and rings;
    /// one left out before it is for what the look finds.
    // Out of line, as the reader's is: a sleep holds the frame of its own kind alone.
    #[cfg(all(feature = "link-settings", any(unix, windows)))]
    #[inline(never)]
    fn wait_of_a_send(
        system: &V,
        (program, beside): (&W, &Beside<V::Wake>),
        bell: WaitOn,
        on: &mut [LinkWait],
        timeout_us: u64,
    ) -> usize {
        let split = program_first(on);
        let look = |on: &mut [LinkWait]| {
            let links = on.get_mut(..split).filter(|links| !links.is_empty());
            links.map_or(0, |links| program.wait_ready(links, 0))
        };
        let rings = (split != 0).then(|| {
            let rings = beside.send_sleeps();
            program.beside_waited();
            rings
        });
        let mut ready = look(on);
        // Asked with the transport's waker kept, as a reader's are.
        let came =
            ready != 0 || (split != 0 && program.any_ready(on.get(..split).unwrap_or_default()));
        let entries = on.get_mut(split..).unwrap_or_default();
        let mut found = system.wait_ready(entries, if came { 0 } else { timeout_us });
        beside.send_wakes(rings);
        let rung = entries.iter().position(|wait| wait.on == bell);
        if let Some(at) = rung.filter(|at| *at < found) {
            found = found.saturating_sub(1);
            entries.swap(at, found);
        }
        if ready == 0 {
            ready = look(on);
        }
        found_first(on, ready, split, found)
    }
}

/// Move the `found` entries of `on` from `split` on behind the `ready` at its front: how many they
/// are together.
#[cfg(feature = "link-settings")]
fn found_first(on: &mut [LinkWait], ready: usize, split: usize, found: usize) -> usize {
    for at in 0..found {
        on.swap(ready.saturating_add(at), split.saturating_add(at));
    }
    ready.saturating_add(found)
}

impl<V: LinkWaits, W: LinkWaits> LinkWaits for JoinedWaits<V, W> {
    // One stack alone waits on its waits as they are. Both lower the system's wake's mark as each
    // wait of the system's ends (`LinkWaits::beside_waited`).
    fn wait(&self, on: &[LinkWait], timeout_us: u64) {
        match &self.0 {
            Sides::System(system) => system.wait(on, timeout_us),
            Sides::Program(program) => program.wait(on, timeout_us),
            #[cfg(feature = "link-settings")]
            Sides::Both(system, program) => {
                let mut set = [LinkWait::input(WaitOn::Wake(0)); JOINED_WAIT_SET];
                if let Some(copy) = set.get_mut(..on.len()) {
                    copy.copy_from_slice(on);
                    let _ = self.wait_ready(copy, timeout_us);
                    return;
                }
                // More of the program's entries than the copy holds: a look.
                let bound_us = if on.iter().any(is_program) {
                    timeout_us.min(LOOK_US)
                } else {
                    timeout_us
                };
                system.wait(on, bound_us);
                program.waited();
            }
        }
    }

    #[inline(always)]
    fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        #[cfg(all(feature = "link-settings", any(unix, windows)))]
        if let Sides::Both(system, program) = &self.0 {
            if let Some((beside, bell)) = program
                .beside()
                .and_then(|beside| Some((beside, beside.bell_of(on)?)))
            {
                let waited_by = (&program.waits, &**beside);
                return Self::wait_of_a_send(system, waited_by, bell, on, timeout_us);
            }
        }
        self.wait_of_the_reader(on, timeout_us)
    }

    // Each link with the waits of the stack it is a link of, as its room is waited on.
    fn attach(&self, on: WaitOn) {
        match (&self.0, on) {
            (Sides::System(system), _) => system.attach(on),
            (Sides::Program(program), _) => program.attach(on),
            #[cfg(feature = "link-settings")]
            (Sides::Both(_, program), WaitOn::AppLink(_)) => program.waits.attach(on),
            #[cfg(feature = "link-settings")]
            (Sides::Both(system, _), _) => system.attach(on),
        }
    }

    // Either stack may hold any of the session's handles, so each the session holds keeps for all
    // of them.
    fn hold_links(&self, links: usize) -> Result<(), crate::session_drive::LinksRefused> {
        match &self.0 {
            Sides::System(system) => system.hold_links(links),
            Sides::Program(program) => program.hold_links(links),
            #[cfg(feature = "link-settings")]
            Sides::Both(system, program) => {
                system.hold_links(links)?;
                program.waits.hold_links(links)
            }
        }
    }

    fn close_began(&self) {
        match &self.0 {
            Sides::System(system) => system.close_began(),
            Sides::Program(program) => program.close_began(),
            #[cfg(feature = "link-settings")]
            Sides::Both(system, program) => {
                system.close_began();
                program.waits.close_began();
            }
        }
    }

    fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
        match (&self.0, on) {
            (Sides::System(system), _) => system.wait_room(on, timeout_us),
            (Sides::Program(program), _) => program.wait_room(on, timeout_us),
            #[cfg(feature = "link-settings")]
            (Sides::Both(_, program), WaitOn::AppLink(_)) => {
                program.waits.wait_room(on, timeout_us)
            }
            #[cfg(feature = "link-settings")]
            (Sides::Both(system, _), _) => system.wait_room(on, timeout_us),
        }
    }

    fn waits_for_room(&self, on: WaitOn) -> bool {
        match (&self.0, on) {
            (Sides::System(system), _) => system.waits_for_room(on),
            (Sides::Program(program), _) => program.waits_for_room(on),
            #[cfg(feature = "link-settings")]
            (Sides::Both(_, program), WaitOn::AppLink(_)) => program.waits.waits_for_room(on),
            #[cfg(feature = "link-settings")]
            (Sides::Both(system, _), _) => system.waits_for_room(on),
        }
    }

    // Over both stacks a wait that names a link of the program's parks on the wake its links wake: the
    // bell, or the session's own (`Self::park`), which only a wait apart from its reader may take.
    fn parks_for_room(&self, on: WaitOn, apart: bool) -> bool {
        match (&self.0, on) {
            (Sides::System(system), _) => system.parks_for_room(on, apart),
            (Sides::Program(program), _) => program.parks_for_room(on, apart),
            #[cfg(feature = "link-settings")]
            (Sides::Both(_, program), WaitOn::AppLink(_)) => {
                apart && program.beside().is_some() && program.waits.parks_for_room(on, apart)
            }
            #[cfg(feature = "link-settings")]
            (Sides::Both(system, _), _) => system.parks_for_room(on, apart),
        }
    }

    // Each stack's own answer; over both, the program's of its links, as the system's cannot tell.
    fn any_ready(&self, on: &[LinkWait]) -> bool {
        match &self.0 {
            Sides::System(system) => system.any_ready(on),
            Sides::Program(program) => program.any_ready(on),
            #[cfg(feature = "link-settings")]
            Sides::Both(_, program) => !on.iter().all(is_program) || program.waits.any_ready(on),
        }
    }

    const TELLS: bool = V::TELLS || W::TELLS;

    // Each link by the stack it is a link of, as its room is waited on.
    fn mark_of(&self, on: WaitOn) -> Option<u32> {
        match (&self.0, on) {
            (Sides::System(system), _) => system.mark_of(on),
            (Sides::Program(program), _) => program.mark_of(on),
            #[cfg(feature = "link-settings")]
            (Sides::Both(_, program), WaitOn::AppLink(_)) => program.waits.mark_of(on),
            #[cfg(feature = "link-settings")]
            (Sides::Both(system, _), _) => system.mark_of(on),
        }
    }

    // Over both stacks the two words are read as one: a bit both use is a shared one.
    fn marks(&self) -> u32 {
        match &self.0 {
            Sides::System(system) => system.marks(),
            Sides::Program(program) => program.marks(),
            #[cfg(feature = "link-settings")]
            Sides::Both(system, program) => system.marks() | program.waits.marks(),
        }
    }

    #[cfg(feature = "app-link")]
    fn calls_program_for(&self, calls_at: wz_session_core::app_link_table::CallsAt) -> bool {
        match &self.0 {
            Sides::System(system) => system.calls_program_for(calls_at),
            Sides::Program(program) => program.calls_program_for(calls_at),
            #[cfg(feature = "link-settings")]
            Sides::Both(system, program) => {
                system.calls_program_for(calls_at) || program.waits.calls_program_for(calls_at)
            }
        }
    }

    // Over both stacks the program's alone counts calls: the system's is a host's.
    #[cfg(feature = "app-link")]
    fn between_calls(
        &self,
        write: &mut dyn FnMut(&wz_session_core::app_link_table::CallsStill<'_>),
    ) {
        match &self.0 {
            Sides::System(system) => system.between_calls(write),
            Sides::Program(program) => program.between_calls(write),
            #[cfg(feature = "link-settings")]
            Sides::Both(_, program) => program.waits.between_calls(write),
        }
    }

    // As the calls: the program's alone loses one.
    fn take_sends_not_made(&self) -> u32 {
        match &self.0 {
            Sides::System(system) => system.take_sends_not_made(),
            Sides::Program(program) => program.take_sends_not_made(),
            #[cfg(feature = "link-settings")]
            Sides::Both(_, program) => program.waits.take_sends_not_made(),
        }
    }

    type Wake = StackWake;

    // One stack's own wake, counted; over both, the one wake the program's links wake as well, so
    // a wait that names it parks on nothing more, else one the system makes.
    fn wake(&self) -> Result<Option<StackWake>, WakeRefused> {
        match &self.0 {
            Sides::System(system) => system.wake()?.map(every_wake).transpose(),
            Sides::Program(program) => program.wake()?.map(every_wake).transpose(),
            #[cfg(feature = "link-settings")]
            Sides::Both(system, program) => match &program.beside {
                Ok(None) => system.wake()?.map(every_wake).transpose(),
                Ok(Some(beside)) => Self::wake_over(beside, &program.waits).map(Some),
                Err(refused) => Err(*refused),
            },
        }
    }

    // The one stack's, and over both the system's, which the program's links ring as well from here on.
    fn bell(&self) -> Result<Option<StackWake>, WakeRefused> {
        let bell = match &self.0 {
            Sides::System(system) => system.bell()?.map(every_wake),
            Sides::Program(program) => program.bell()?.map(every_wake),
            #[cfg(feature = "link-settings")]
            Sides::Both(system, program) => {
                let bell = system.bell()?.map(every_wake).transpose()?;
                if let Some((beside, bell)) = program.beside().zip(bell.as_ref()) {
                    beside.hang(bell);
                }
                return Ok(bell);
            }
        };
        bell.transpose()
    }

    #[cfg(all(feature = "link-settings", any(unix, windows)))]
    fn bell_owed(&self) -> Option<bool> {
        let Sides::Both(_, program) = &self.0 else {
            return None;
        };
        program.beside().map(|beside| beside.owes_a_ring())
    }

    // The wake is the system's over both stacks (`Self::wake`), and its mark is lowered as each wait
    // of the system's ends.
    fn wait_wake(&self, wake: WaitOn, within_us: u64) -> bool {
        match &self.0 {
            Sides::System(system) => system.wait_wake(wake, within_us),
            Sides::Program(program) => program.wait_wake(wake, within_us),
            #[cfg(feature = "link-settings")]
            Sides::Both(system, program) => {
                let ended = system.wait_wake(wake, within_us);
                program.waited();
                ended
            }
        }
    }

    // One stack's own set; where the program's links lie beside the system's no set holds both,
    // and the session's reader waits on them as it gathers its waits.
    fn ready_set(&self) -> Result<Option<crate::session_drive::AnySet>, HeapRefused> {
        match &self.0 {
            Sides::System(system) => system.ready_set(),
            Sides::Program(program) => program.ready_set(),
            #[cfg(feature = "link-settings")]
            Sides::Both(..) => Ok(None),
        }
    }

    fn makes_ready_sets(&self) -> bool {
        match &self.0 {
            Sides::System(system) => system.makes_ready_sets(),
            Sides::Program(program) => program.makes_ready_sets(),
            #[cfg(feature = "link-settings")]
            Sides::Both(..) => false,
        }
    }
}

/// A listener of [`EitherLinks`]: the chosen stack's.
pub enum EitherListener<A, B> {
    /// A port the first stack listens on.
    Left(A),
    /// A port the second stack listens on.
    Right(B),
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

impl<P, N, D, E> PendingDial<P, N> for EitherDial<D, E>
where
    P: LinkBody<N>,
    N: CountKind,
    D: PendingDial<P, N>,
    E: PendingDial<P, N>,
{
    fn poll_in(&mut self, place: &mut dyn BodyPlace<P>) -> Option<Result<(), LinkOpenError>> {
        on_side!(EitherDial, self, dial => dial.poll_in(place))
    }

    fn link_cells(&self) -> N::Cells {
        on_side!(EitherDial, self, dial => dial.link_cells())
    }

    fn answer_wait(&self) -> Option<LinkWait> {
        on_side!(EitherDial, self, dial => dial.answer_wait())
    }

    // Where either stack's dials may name one.
    const NAMES_ANSWER: bool =
        <D as PendingDial<P, N>>::NAMES_ANSWER || <E as PendingDial<P, N>>::NAMES_ANSWER;
}

impl<P, N, A, B> LinkListener<P, N> for EitherListener<A, B>
where
    P: LinkBody<N>,
    N: CountKind,
    A: LinkListener<P, N>,
    B: LinkListener<P, N>,
{
    fn local(&self) -> Locator {
        on_side!(EitherListener, self, listener => listener.local())
    }

    // Each stack's in a frame of its own, for the stack: a link one takes off its port is not made
    // over the room the other makes its links in.
    fn accept_in(&self, place: &mut dyn BodyPlace<P>) -> Taken {
        #[inline(never)]
        fn off<P: LinkBody<N>, N: CountKind>(
            listener: &impl LinkListener<P, N>,
            place: &mut dyn BodyPlace<P>,
        ) -> Taken {
            listener.accept_in(place)
        }
        on_side!(EitherListener, self, listener => off(listener, place))
    }

    fn link_cells(&self) -> N::Cells {
        on_side!(EitherListener, self, listener => listener.link_cells())
    }

    fn input_wait(&self) -> Option<WaitOn> {
        on_side!(EitherListener, self, listener => listener.input_wait())
    }

    fn links_wait(&self) -> Option<WaitOn> {
        on_side!(EitherListener, self, listener => listener.links_wait())
    }

    #[cfg(feature = "udp-listen")]
    fn hold(&self, held: bool) {
        on_side!(EitherListener, self, listener => listener.hold(held));
    }

    #[cfg(feature = "udp-listen")]
    fn link_beside(&self, opening: &core::task::Waker) -> Option<core::task::Waker> {
        on_side!(EitherListener, self, listener => listener.link_beside(opening))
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

    #[cfg(all(
        any(feature = "quic", all(feature = "dtls", feature = "udp-listen")),
        not(feature = "session-slot")
    ))]
    fn step_due_ms(&self) -> Option<u64> {
        on_side!(EitherListener, self, listener => listener.step_due_ms())
    }

    fn opening(&self) -> PortOpen {
        on_side!(EitherListener, self, listener => listener.opening())
    }
}

/// The source of the first stack, which the second draws from too: both run on one platform.
impl<A, B> crate::session_runtime::LinksEntropy for EitherLinks<A, B>
where
    A: crate::session_runtime::LinksEntropy,
    B: crate::session_runtime::LinksEntropy<Source = A::Source>,
{
    type Source = A::Source;
}

/// Begin a link at `to`, an address of `peer`, over the stack `on` names, the first of two or the
/// second, its dial handed to `keep` as the side it is on.
// Always inlined: a build begins every address of a session's dials in one body
// (`crate::dial::walk_on`), which this is a part of.
#[inline(always)]
fn begin_on_side<N, A, B>(
    on: Result<&A, &B>,
    to: Locator,
    peer: DialPeer<'_>,
    keep: impl KeepDial<EitherDial<A::Dial, B::Dial>>,
    place: &mut dyn BodyPlace<A::Body>,
) -> Result<(), LinkOpenError>
where
    N: CountKind,
    A: SessionLinks<N>,
    B: SessionLinks<N, Body = A::Body>,
{
    match on {
        Ok(links) => {
            links.begin_initiator_for(to, peer, |dial| keep.keep(EitherDial::Left(dial)), place)
        }
        Err(links) => {
            links.begin_initiator_for(to, peer, |dial| keep.keep(EitherDial::Right(dial)), place)
        }
    }
}

/// Listen on `at` for `endpoint` over the stack `on` names, the first of two or the second, its
/// listener handed to `keep` as the side it is on: the one body of every port two stacks open, as
/// [`begin_on_side`] is of every dial.
#[cfg(feature = "alloc")]
fn listen_on_side<N, A, B>(
    on: Result<&A, &B>,
    at: Locator,
    endpoint: &str,
    row: Option<usize>,
    keep: impl FnOnce(EitherListener<A::Listener, B::Listener>) -> Result<(), LinkOpenError>,
) -> Result<(), LinkOpenError>
where
    N: CountKind,
    A: SessionLinks<N>,
    B: SessionLinks<N, Body = A::Body>,
{
    match on {
        Ok(links) => links.listen_in(at, endpoint, row, |port| keep(EitherListener::Left(port))),
        Err(links) => links.listen_in(at, endpoint, row, |port| keep(EitherListener::Right(port))),
    }
}

/// Either side serves the sessions whose handles are counted as `N` counts them, when both do and
/// hand their sessions links of one type. The first is the system's sockets.
/// Both at once open a link that states no stack over the config's, the program's transport, and
/// one that takes whoever sends first (`open_acceptor`) over the system's sockets, the stack that
/// has such a port.
impl<N, A, B> SessionLinks<N> for EitherLinks<A, B>
where
    N: CountKind,
    A: SessionLinks<N>,
    B: SessionLinks<N, Pump = A::Pump, Body = A::Body>,
{
    type Body = A::Body;

    type Pump = A::Pump;

    type Dial = EitherDial<A::Dial, B::Dial>;

    // A group the chosen stack joined, as that stack's own transport.
    type Group = EitherGroup<A::Group, B::Group>;

    // A port the chosen stack listens on, as that stack's own listener.
    type Listener = EitherListener<A::Listener, B::Listener>;

    // A constant of the type and not of the value: a reader of IPv6 text is linked when either
    // stack may open to an IPv6 end, and the chosen stack refuses a family it does not carry.
    const IPV6: bool = A::IPV6 || B::IPV6;

    // Either stack may be the one chosen, so both must hold.
    #[cfg(feature = "fragment-pacing")]
    const DATAGRAMS_HOLD: bool = A::DATAGRAMS_HOLD && B::DATAGRAMS_HOLD;

    #[cfg(feature = "fragment-pacing")]
    const GROUPS_HOLD: bool = A::GROUPS_HOLD && B::GROUPS_HOLD;

    // A plan is laid out before a stack is chosen, so either stack that opens a stream does.
    const STREAMS: bool = A::STREAMS || B::STREAMS;

    // A name is resolved by the chosen stack, so either may answer it; the chosen one that has no
    // resolver answers none. A dial's plan reads the chosen stack's answer (`resolves`).
    const RESOLVES: bool = A::RESOLVES || B::RESOLVES;

    fn resolves(&self) -> bool {
        match self {
            Self::Left(links) => links.resolves(),
            Self::Right(links) => links.resolves(),
            // A dial that states its stack is planned by that stack's own (`dial_plan`).
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.program.resolves(),
        }
    }

    // A cell of either stack's holds a link of the one chosen; the chosen value answers its own
    // (`link_cell_bytes`), so a session's cells are laid out for it alone.
    const LINK_CELL_BYTES: usize =
        crate::link_cells::larger_cell(A::LINK_CELL_BYTES, B::LINK_CELL_BYTES);

    const LINKS_TAKE_CELLS: bool = A::LINKS_TAKE_CELLS || B::LINKS_TAKE_CELLS;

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

    type Waits = JoinedWaits<A::Waits, B::Waits>;

    fn waits(&self) -> Self::Waits {
        match self {
            Self::Left(links) => JoinedWaits::system(links.waits()),
            Self::Right(links) => JoinedWaits::program(links.waits()),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => JoinedWaits::joined(both.system.waits(), both.program.waits()),
        }
    }

    fn open_acceptor_in(
        &self,
        port: u16,
        place: &mut dyn BodyPlace<A::Body>,
    ) -> Result<(), LinkOpenError> {
        match self {
            Self::Left(links) => links.open_acceptor_in(port, place),
            Self::Right(links) => links.open_acceptor_in(port, place),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.system.open_acceptor_in(port, place),
        }
    }

    fn open_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<A::Body>,
    ) -> Result<(), LinkOpenError> {
        match self {
            Self::Left(links) => links.open_initiator_in(to, place),
            Self::Right(links) => links.open_initiator_in(to, place),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.program.open_initiator_in(to, place),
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
        self.shape::<N>().program_queues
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

    // The system's wake where its place holds the program's, else the program's: the one wake of
    // the program's transport in the stacks this engine composes, the system's making none.
    #[cfg(feature = "app-link")]
    const WAKE_LAYOUT: core::alloc::Layout = if holds(A::WAKE_LAYOUT, B::WAKE_LAYOUT) {
        A::WAKE_LAYOUT
    } else {
        B::WAKE_LAYOUT
    };

    #[cfg(feature = "app-link")]
    fn wake_bytes(&self) -> usize {
        self.shape::<N>().wake_bytes
    }

    // The chosen stack's wake in the place where the place holds it, else of the heap; over both,
    // the stack whose layout the place has takes it, and the other its own of the heap, where it
    // makes one.
    #[cfg(feature = "app-link")]
    unsafe fn lend_wake(&mut self, place: crate::session_drive::WakePlace) -> Result<(), usize> {
        let laid = <Self as SessionLinks<N>>::WAKE_LAYOUT;
        // SAFETY: the caller's, for the stack the place goes to, whose wake it holds.
        unsafe {
            match self {
                Self::Left(links) if holds(laid, A::WAKE_LAYOUT) => links.lend_wake(place),
                Self::Left(links) => links.lend_heap_wake(),
                Self::Right(links) if holds(laid, B::WAKE_LAYOUT) => links.lend_wake(place),
                Self::Right(links) => links.lend_heap_wake(),
                #[cfg(feature = "link-settings")]
                Self::Both(both) => {
                    if holds(A::WAKE_LAYOUT, B::WAKE_LAYOUT) {
                        both.system.lend_wake(place)?;
                        both.program.lend_heap_wake()
                    } else {
                        both.program.lend_wake(place)?;
                        both.system.lend_heap_wake()
                    }
                }
            }
        }
    }

    #[cfg(feature = "app-link")]
    unsafe fn lend_word(
        &mut self,
        word: core::ptr::NonNull<wz_session_core::app_link_table::LinkCallsWord>,
    ) {
        // SAFETY: the caller's, for each stack: every link either opened is dropped with these.
        unsafe {
            match self {
                Self::Left(links) => links.lend_word(word),
                Self::Right(links) => links.lend_word(word),
                #[cfg(feature = "link-settings")]
                Self::Both(both) => {
                    both.system.lend_word(word);
                    both.program.lend_word(word);
                }
            }
        }
    }

    #[cfg(feature = "app-link")]
    fn lend_heap_wake(&mut self) -> Result<(), usize> {
        match self {
            Self::Left(links) => links.lend_heap_wake(),
            Self::Right(links) => links.lend_heap_wake(),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => {
                both.system.lend_heap_wake()?;
                both.program.lend_heap_wake()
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
        self.shape::<N>().cell_bytes
    }

    fn links_take_cells(&self) -> bool {
        self.shape::<N>().take_cells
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

    // Both stacks of one value were lent the same cells.
    fn link_cells(&self) -> N::Cells {
        match self {
            Self::Left(links) => links.link_cells(),
            Self::Right(links) => links.link_cells(),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.program.link_cells(),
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
    fn lend_ports(&mut self, ports: crate::udp_link::LentPorts<N::Flag>) -> Result<(), usize> {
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

    fn begin_initiator_in(
        &self,
        to: Locator,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<A::Body>,
    ) -> Result<(), LinkOpenError> {
        self.begin_initiator_for(to, DialPeer::NONE, keep, place)
    }

    // The chosen stack's dial is handed the endpoint it reaches.
    fn begin_initiator_for(
        &self,
        to: Locator,
        peer: DialPeer<'_>,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<A::Body>,
    ) -> Result<(), LinkOpenError> {
        let on = self.dialled_over(crate::dial::DialOver::default());
        begin_on_side(on, to, peer, keep, place)
    }

    // The next address of a host is dialled on the stack that dialled the one refused.
    #[inline(always)]
    fn begin_initiator_as(
        &self,
        dial: &mut Option<Self::Dial>,
        to: Locator,
        peer: DialPeer<'_>,
        over: crate::dial::DialOver,
        place: &mut dyn BodyPlace<A::Body>,
    ) -> Result<(), LinkOpenError> {
        let on = self.dialled_over(over);
        #[cfg(feature = "link-settings")]
        let on = match (self, &*dial) {
            (Self::Both(both), Some(EitherDial::Left(_))) => Ok(&both.system),
            (Self::Both(both), Some(EitherDial::Right(_))) => Err(&both.program),
            _ => on,
        };
        begin_in_place(dial, |room| begin_on_side(on, to, peer, room, place))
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
        row: Option<usize>,
    ) -> Result<Self::Listener, LinkOpenError> {
        crate::session_drive::listener_of(|keep| self.listen_in(at, endpoint, row, keep))
    }

    fn listen_in(
        &self,
        at: Locator,
        endpoint: &str,
        row: Option<usize>,
        keep: impl FnOnce(Self::Listener) -> Result<(), LinkOpenError>,
    ) -> Result<(), LinkOpenError> {
        let on = match self {
            Self::Left(links) => Ok(links),
            Self::Right(links) => Err(links),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => Err(&both.program),
        };
        listen_on_side(on, at, endpoint, row, keep)
    }

    fn open_group(
        &self,
        endpoint: &str,
        group: &GroupLocator,
        options: crate::group_transport::GroupOptions,
        joined: &crate::group_transport::JoinedGroup<'_>,
    ) -> Result<crate::group_transport::GroupHalves<Self::Group>, LinkOpenError> {
        match self {
            Self::Left(links) => links
                .open_group(endpoint, group, options, joined)
                .map(crate::group_transport::GroupHalves::left),
            Self::Right(links) => links
                .open_group(endpoint, group, options, joined)
                .map(crate::group_transport::GroupHalves::right),
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both
                .program
                .open_group(endpoint, group, options, joined)
                .map(crate::group_transport::GroupHalves::right),
        }
    }

    // The sender is of the stack that joined its group.
    fn group_link_in(
        &self,
        sender: Self::Group,
        holds: bool,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        match (self, sender) {
            (Self::Left(links), EitherGroup::Left(sender)) => {
                links.group_link_in(sender, holds, place)
            }
            (Self::Right(links), EitherGroup::Right(sender)) => {
                links.group_link_in(sender, holds, place)
            }
            #[cfg(feature = "link-settings")]
            (Self::Both(both), EitherGroup::Left(sender)) => {
                both.system.group_link_in(sender, holds, place)
            }
            #[cfg(feature = "link-settings")]
            (Self::Both(both), EitherGroup::Right(sender)) => {
                both.program.group_link_in(sender, holds, place)
            }
            (Self::Left(_) | Self::Right(_), _) => Err(LinkOpenError::Unsupported),
        }
    }

    // Each stack plans the dials it begins: by whether its network resolves, and reads by what it
    // was told.
    #[inline(always)]
    fn dial_plan<'a>(
        &self,
        peer: DialPeer<'a>,
        over: crate::dial::DialOver,
    ) -> crate::dial::LinkPlan<'a> {
        match self.dialled_over(over) {
            Ok(links) => crate::dial::plan_over::<N, A>(peer, links),
            Err(links) => crate::dial::plan_over::<N, B>(peer, links),
        }
    }

    #[cfg(all(feature = "link-settings", feature = "listen-host-names"))]
    fn resolves_on(&self, carrier: LinkCarrier) -> bool {
        match self {
            Self::Both(both) if !BothStacks::<A, B>::rides_program(carrier) => {
                both.system.resolves()
            }
            _ => self.resolves(),
        }
    }

    #[cfg(feature = "link-settings")]
    fn resolve_on(
        &self,
        carrier: LinkCarrier,
        name: &crate::locator_text::NamedHost<'_>,
        found: &mut [core::net::SocketAddr],
    ) -> usize {
        match self {
            Self::Both(both) if !BothStacks::<A, B>::rides_program(carrier) => {
                both.system.resolve(name, found)
            }
            _ => self.resolve(name, found),
        }
    }

    #[cfg(feature = "link-settings")]
    fn listen_on_in(
        &self,
        at: Locator,
        endpoint: &str,
        row: Option<usize>,
        carrier: LinkCarrier,
        keep: impl FnOnce(Self::Listener) -> Result<(), LinkOpenError>,
    ) -> Result<(), LinkOpenError> {
        let on = match self {
            Self::Left(links) => Ok(links),
            Self::Right(links) => Err(links),
            Self::Both(both) if BothStacks::<A, B>::rides_program(carrier) => Err(&both.program),
            Self::Both(both) => Ok(&both.system),
        };
        listen_on_side(on, at, endpoint, row, keep)
    }

    #[cfg(feature = "link-settings")]
    fn open_group_on(
        &self,
        endpoint: &str,
        group: &GroupLocator,
        options: crate::group_transport::GroupOptions,
        carrier: LinkCarrier,
        joined: &crate::group_transport::JoinedGroup<'_>,
    ) -> Result<crate::group_transport::GroupHalves<Self::Group>, LinkOpenError> {
        match self {
            Self::Both(both) if BothStacks::<A, B>::rides_program(carrier) => both
                .program
                .open_group(endpoint, group, options, joined)
                .map(crate::group_transport::GroupHalves::right),
            Self::Both(both) => both
                .system
                .open_group(endpoint, group, options, joined)
                .map(crate::group_transport::GroupHalves::left),
            _ => self.open_group(endpoint, group, options, joined),
        }
    }

    // The stack that joins the group names its interface.
    fn choose_group_interface(
        &self,
        group: &mut wz_session_core::group_locator::UdpGroup,
        #[cfg(feature = "link-settings")] carrier: LinkCarrier,
    ) -> bool {
        match self {
            Self::Left(links) => links.choose_group_interface(
                group,
                #[cfg(feature = "link-settings")]
                carrier,
            ),
            Self::Right(links) => links.choose_group_interface(
                group,
                #[cfg(feature = "link-settings")]
                carrier,
            ),
            #[cfg(feature = "link-settings")]
            Self::Both(both) if BothStacks::<A, B>::rides_program(carrier) => {
                both.program.choose_group_interface(group, carrier)
            }
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.system.choose_group_interface(group, carrier),
        }
    }

    fn groups_apart(&self) -> crate::group_transport::GroupsApart {
        match self {
            Self::Left(links) => links.groups_apart(),
            Self::Right(links) => links.groups_apart(),
            // Either stack may carry a group, so what both give is what the session's groups have.
            #[cfg(feature = "link-settings")]
            Self::Both(both) => both.system.groups_apart().min(both.program.groups_apart()),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use core::cell::Cell;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};

    use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
    use wz_session_core::reliability::Reliability;

    use crate::ip_stack::OwnedHeapLink;
    use crate::link_cells::{CellOwner, CellRc};
    use crate::session_drive::{
        AfterUnit, Dialled, HeapBody, HeldDial, HeldUnit, OpenedLink, SessionDatagramLink,
    };

    const AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7)), 7447);
    const LEFT: u8 = 1;
    const RIGHT: u8 = 2;

    /// A link that sends through, lends its tag as the one datagram it reads, and holds input
    /// exactly when the first stack opened it, so a test reads which stack's link it was handed
    /// through any handle on it.
    struct Held([u8; 1]);
    impl SessionDatagramLink for Held {
        fn service(&self) {}
        fn next_unit(&self) -> Option<HeldUnit> {
            // SAFETY: the tag is the link's, never written.
            Some(unsafe { HeldUnit::at(&self.0, 0) })
        }
        fn unit_over(&self, _unit: HeldUnit, _after: AfterUnit) -> bool {
            self.holds_input()
        }
        fn holds_input(&self) -> bool {
            self.0 == [LEFT]
        }
    }
    impl BoxedLinkDriver for Held {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    /// A link tagged `tag` as a stack opens it: held by its sink, its one owner, read behind the
    /// table of the session's link.
    fn made(tag: u8) -> OpenedLink<OwnedHeapLink> {
        let whole = CellRc::try_boxed(Held([tag])).expect("the heap has room");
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

    /// The system's waits of joined waits that hold them, which a test reads.
    fn system_waits<V: LinkWaits, W>(waits: &JoinedWaits<V, W>) -> &V {
        match &waits.0 {
            Sides::System(system) => system,
            #[cfg(feature = "link-settings")]
            Sides::Both(system, _) => system,
            Sides::Program(_) => panic!("no waits of the system's"),
        }
    }

    /// The program's waits of joined waits that hold them, which a test reads.
    fn program_waits<V: LinkWaits, W>(waits: &JoinedWaits<V, W>) -> &W {
        match &waits.0 {
            Sides::Program(program) => program,
            #[cfg(feature = "link-settings")]
            Sides::Both(_, program) => &program.waits,
            Sides::System(_) => panic!("no waits of the program's"),
        }
    }

    /// A place holds a wake no longer and no more strictly aligned than its own layout: a stack
    /// whose wake the session's place does not hold takes its own of the heap. Turned red by a
    /// place lent to a wake longer, or more strictly aligned, than the place.
    #[cfg(feature = "app-link")]
    #[test]
    fn a_wake_takes_the_place_only_where_the_place_holds_it() {
        use core::alloc::Layout;
        let place = Layout::new::<[u64; 3]>();
        assert!(holds(place, Layout::new::<[u8; 24]>()));
        assert!(holds(place, Layout::new::<()>()));
        assert!(holds(place, place), "a wake of the place's own layout");
        assert!(!holds(place, Layout::new::<[u8; 25]>()), "a longer wake");
        assert!(
            !holds(Layout::new::<[u8; 24]>(), Layout::new::<u64>()),
            "a wake more strictly aligned"
        );
    }

    /// The waits of a session over either stack alone register a link's wait with that stack's
    /// waits: a socket with the system's, a link of the program's with the program's. Turned red
    /// by joined waits that leave `attach` to the provided form, which registers nothing, or that
    /// route a link to the other stack.
    #[test]
    fn either_stacks_waits_register_a_link_with_the_chosen_side() {
        use core::sync::atomic::Ordering;

        let left: JoinedWaits<Registers, Room<true>> = JoinedWaits::system(Registers::default());
        left.attach(WaitOn::Socket(3));
        assert_eq!(
            system_waits(&left).0.load(Ordering::Relaxed),
            3,
            "the system's"
        );
        let right: JoinedWaits<Room<true>, Registers> = JoinedWaits::program(Registers::default());
        right.attach(WaitOn::AppLink(5));
        assert_eq!(
            program_waits(&right).0.load(Ordering::Relaxed),
            5,
            "the program's"
        );
    }

    /// Waits the heap keeps no bell for.
    struct NoBell;
    impl LinkWaits for NoBell {
        type Wake = StackWake;

        fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}
        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }
        fn bell(&self) -> Result<Option<StackWake>, WakeRefused> {
            Err(HeapRefused.into())
        }
    }

    /// The bell of a session's sends is that of the stack it runs over, and over both the system's,
    /// whose links alone a waiting send names. Turned red by a bell left to the provided form, which
    /// is none, or taken of the program's beside the system's.
    #[test]
    fn a_sends_bell_is_asked_of_the_stack_whose_links_it_waits_on() {
        type Pair = JoinedWaits<Registers, NoBell>;
        type Swapped = JoinedWaits<NoBell, Registers>;
        let none = |bell: Result<Option<StackWake>, WakeRefused>| matches!(bell, Ok(None));
        assert!(none(Pair::system(Registers::default()).bell()));
        assert!(none(Swapped::program(Registers::default()).bell()));
        assert!(Pair::program(NoBell).bell().is_err());
        assert!(Swapped::system(NoBell).bell().is_err());
        #[cfg(feature = "link-settings")]
        {
            assert!(none(Pair::joined(Registers::default(), NoBell).bell()));
            assert!(Swapped::joined(NoBell, Registers::default())
                .bell()
                .is_err());
        }
    }

    /// A stack whose host makes no wake has the session's ask refused by the host's code, whichever of
    /// the two it is and over both: the system's alone is asked there, as its wake is the one waited
    /// on. Turned red by a refusal taken for a stack that has no wake.
    #[cfg(unix)]
    #[test]
    fn a_wake_the_host_made_none_of_is_refused_by_its_code() {
        const REFUSED: WakeRefused = WakeRefused::NoWait { code: 24 };
        struct NoDescriptor;
        impl LinkWaits for NoDescriptor {
            type Wake = StackWake;

            fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}
            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                true
            }
            fn wake(&self) -> Result<Option<StackWake>, WakeRefused> {
                Err(REFUSED)
            }
            fn bell(&self) -> Result<Option<StackWake>, WakeRefused> {
                Err(REFUSED)
            }
        }
        type Pair = JoinedWaits<NoDescriptor, NoBell>;
        type Swapped = JoinedWaits<NoBell, NoDescriptor>;
        let pair = |waits: Pair| [waits.wake().err(), waits.bell().err()];
        let swapped = |waits: Swapped| [waits.wake().err(), waits.bell().err()];
        assert_eq!(pair(Pair::system(NoDescriptor)), [Some(REFUSED); 2]);
        assert_eq!(swapped(Swapped::program(NoDescriptor)), [Some(REFUSED); 2]);
        #[cfg(feature = "link-settings")]
        assert_eq!(pair(Pair::joined(NoDescriptor, NoBell)), [Some(REFUSED); 2]);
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

    /// The session's handles are kept by each stack that carries its links: the system's alone,
    /// the program's alone, and both stacks' each, a refusal of either the answer. Turned red by
    /// joined waits that leave `hold_links` to the provided form, which keeps nothing, that keep
    /// on the other stack, or that ask one side of two.
    #[test]
    fn either_stacks_waits_keep_the_sessions_handles_on_the_chosen_side() {
        use crate::session_drive::LinksRefused;
        use core::sync::atomic::Ordering;

        let left: JoinedWaits<Keeps, Room<true>> = JoinedWaits::system(Keeps::up_to(8));
        assert_eq!(left.hold_links(4), Ok(()));
        assert_eq!(
            system_waits(&left).kept.load(Ordering::Relaxed),
            4,
            "the system's"
        );
        let right: JoinedWaits<Room<true>, Keeps> = JoinedWaits::program(Keeps::up_to(8));
        assert_eq!(right.hold_links(3), Ok(()));
        assert_eq!(
            program_waits(&right).kept.load(Ordering::Relaxed),
            3,
            "the program's"
        );
        let refused: JoinedWaits<Room<true>, Keeps> = JoinedWaits::program(Keeps::up_to(2));
        assert_eq!(
            refused.hold_links(3),
            Err(LinksRefused::NoMemory { bytes: 3 }),
            "the program's refusal"
        );
        #[cfg(feature = "link-settings")]
        {
            let both: JoinedWaits<Keeps, Keeps> =
                JoinedWaits::joined(Keeps::up_to(8), Keeps::up_to(8));
            assert_eq!(both.hold_links(5), Ok(()));
            assert_eq!(
                system_waits(&both).kept.load(Ordering::Relaxed),
                5,
                "the system's"
            );
            assert_eq!(
                program_waits(&both).kept.load(Ordering::Relaxed),
                5,
                "the program's"
            );
            let refused: JoinedWaits<Keeps, Keeps> =
                JoinedWaits::joined(Keeps::up_to(1), Keeps::up_to(8));
            assert!(
                refused.hold_links(5).is_err(),
                "the system's refusal is the answer"
            );
        }
    }

    /// Both stacks' waits register each link's wait with the waits of the stack it is a link of:
    /// a program link's with the program's, a socket with the system's. Turned red by joined
    /// waits whose `attach` registers with one stack alone.
    #[cfg(feature = "link-settings")]
    #[test]
    fn both_stacks_waits_register_each_link_with_its_own_stack() {
        use core::sync::atomic::Ordering;

        let both: JoinedWaits<Registers, Registers> =
            JoinedWaits::joined(Registers::default(), Registers::default());
        both.attach(WaitOn::Socket(3));
        both.attach(WaitOn::AppLink(5));
        assert_eq!(
            system_waits(&both).0.load(Ordering::Relaxed),
            3,
            "the socket the system's"
        );
        assert_eq!(
            program_waits(&both).0.load(Ordering::Relaxed),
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

    /// Either stack alone makes ready sets as its own waits tell it, and waits over both make
    /// none, since a set waits on the system's handles alone. CONTROL: a stack that makes no set
    /// tells none. Turned red by joined waits that leave the question to the provided form, which
    /// asks `ready_set` and finds none here, or that tell a set where the program's links lie
    /// beside the system's.
    #[test]
    fn either_stack_makes_ready_sets_as_its_side_and_both_make_none() {
        let none: JoinedWaits<Room<true>, Room<true>> = JoinedWaits::system(Room);
        assert!(!none.makes_ready_sets(), "CONTROL: a stack of no set");
        let left: JoinedWaits<MakesSets, Room<true>> = JoinedWaits::system(MakesSets);
        assert!(left.makes_ready_sets(), "the system's");
        let right: JoinedWaits<Room<true>, MakesSets> = JoinedWaits::program(MakesSets);
        assert!(right.makes_ready_sets(), "the program's");
        #[cfg(feature = "link-settings")]
        {
            let joined: JoinedWaits<MakesSets, MakesSets> =
                JoinedWaits::joined(MakesSets, MakesSets);
            assert!(
                !joined.makes_ready_sets(),
                "none beside the program's links"
            );
            assert!(matches!(joined.ready_set(), Ok(None)), "and none made");
        }
    }

    /// Waits that mark every entry by the bit of [`Tells::MARK`].
    struct Tells;
    impl Tells {
        const MARK: u32 = 4;
    }
    impl LinkWaits for Tells {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}
        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }
        const TELLS: bool = true;
        fn mark_of(&self, _on: WaitOn) -> Option<u32> {
            Some(Self::MARK)
        }
    }

    /// Waits whose every entry has nothing yet.
    struct NoneYet;
    impl LinkWaits for NoneYet {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}
        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            false
        }
        fn any_ready(&self, _on: &[LinkWait]) -> bool {
            false
        }
    }

    /// Whether an entry has what it waits for is its own stack's answer, and over both stacks one the
    /// program's waits give of its links alone: the system's are not told apart. The CONTROL is a
    /// stack that cannot tell. Turned red by joined waits that leave the question to the provided
    /// form, which answers that every entry may.
    #[test]
    fn an_entry_that_has_nothing_yet_is_told_by_its_own_stack() {
        type Mute = Room<true>;
        let link = [LinkWait::room(WaitOn::AppLink(5))];
        let socket = [LinkWait::room(WaitOn::Socket(5))];
        let mute: JoinedWaits<Mute, Mute> = JoinedWaits::program(Room);
        assert!(mute.any_ready(&link), "CONTROL");
        let program: JoinedWaits<Mute, NoneYet> = JoinedWaits::program(NoneYet);
        assert!(!program.any_ready(&link), "the program's");
        let system: JoinedWaits<NoneYet, Mute> = JoinedWaits::system(NoneYet);
        assert!(!system.any_ready(&socket), "the system's");
        #[cfg(feature = "link-settings")]
        {
            let joined: JoinedWaits<Mute, NoneYet> = JoinedWaits::joined(Room, NoneYet);
            assert!(!joined.any_ready(&link), "a program's link beside sockets");
            assert!(joined.any_ready(&socket), "a socket beside its links");
            let mixed = [link[0], socket[0]];
            assert!(joined.any_ready(&mixed), "one that cannot be told");
        }
    }

    /// Whether a send's sleep lasts until a link's room comes is the answer of the stack the link is of,
    /// and over both stacks no for one of the program's whose wait would take the session's wake from its
    /// reader, or that no wake of its links ends. Turned red by joined waits that leave the question to
    /// the provided form.
    #[test]
    fn a_sends_sleep_lasts_until_the_room_of_its_own_stacks_link() {
        struct Looks;
        impl LinkWaits for Looks {
            type Wake = StackWake;

            fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}
            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                false
            }
            fn parks_for_room(&self, _on: WaitOn, _apart: bool) -> bool {
                false
            }
        }
        type Parks = Room<true>;
        let (link, socket) = (WaitOn::AppLink(5), WaitOn::Socket(5));
        let program: JoinedWaits<Looks, Parks> = JoinedWaits::program(Room);
        assert!(
            program.parks_for_room(link, false),
            "CONTROL: the provided form"
        );
        let looks: JoinedWaits<Parks, Looks> = JoinedWaits::program(Looks);
        assert!(!looks.parks_for_room(link, true), "the program's");
        let system: JoinedWaits<Looks, Parks> = JoinedWaits::system(Looks);
        assert!(!system.parks_for_room(socket, true), "the system's");
        #[cfg(feature = "link-settings")]
        {
            let joined: JoinedWaits<Parks, Parks> = JoinedWaits::joined(Room, Room);
            assert!(
                joined.parks_for_room(socket, false),
                "a socket beside its links"
            );
            assert!(!joined.parks_for_room(link, true), "no wake of its links");
        }
    }

    /// The close of a session tells every stack it waits over that it began. Turned red by joined waits
    /// that leave the word to the provided form, which tells none.
    #[test]
    fn a_close_that_begins_is_told_to_each_stack_of_the_waits() {
        #[derive(Clone, Default)]
        struct Told(alloc::sync::Arc<core::sync::atomic::AtomicU32>);
        impl LinkWaits for Told {
            type Wake = StackWake;

            fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}
            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                true
            }
            fn close_began(&self) {
                self.0.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            }
        }
        let (system, program) = (Told::default(), Told::default());
        let read = |told: &Told| told.0.load(core::sync::atomic::Ordering::Relaxed);
        let told = || (read(&system), read(&program));
        JoinedWaits::<Told, Told>::system(system.clone()).close_began();
        assert_eq!(told(), (1, 0));
        JoinedWaits::<Told, Told>::program(program.clone()).close_began();
        assert_eq!(told(), (1, 1));
        #[cfg(feature = "link-settings")]
        {
            JoinedWaits::<Told, Told>::joined(system.clone(), program.clone()).close_began();
            assert_eq!(told(), (2, 2));
        }
    }

    /// An entry is marked by its own stack's bit, and a session over two stacks may ask where either of
    /// them marks one. The CONTROL is a session over stacks that mark nothing. Turned red by an entry
    /// asked of the other stack, which names a bit for a socket it does not hold.
    #[test]
    fn an_entry_is_marked_by_the_stack_of_the_entry() {
        type Mute = Room<true>;
        let (link, socket) = (WaitOn::AppLink(5), WaitOn::Socket(5));
        let mute: JoinedWaits<Mute, Mute> = JoinedWaits::program(Room);
        assert_eq!(mute.mark_of(link), None, "CONTROL");
        const {
            assert!(!<JoinedWaits<Mute, Mute> as LinkWaits>::TELLS);
            assert!(<JoinedWaits<Mute, Tells> as LinkWaits>::TELLS);
            assert!(<JoinedWaits<Tells, Mute> as LinkWaits>::TELLS);
        }
        let system: JoinedWaits<Mute, Tells> = JoinedWaits::system(Room);
        assert_eq!(system.mark_of(socket), None, "the system's");
        let program: JoinedWaits<Mute, Tells> = JoinedWaits::program(Tells);
        assert_eq!(program.mark_of(link), Some(Tells::MARK), "the program's");
        #[cfg(feature = "link-settings")]
        {
            let joined: JoinedWaits<Mute, Tells> = JoinedWaits::joined(Room, Tells);
            assert_eq!(joined.mark_of(link), Some(Tells::MARK), "a program's link");
            assert_eq!(joined.mark_of(socket), None, "a socket");
        }
    }

    /// Waits that find room exactly when `ROOM`.
    #[derive(Clone, Copy, Default)]
    struct Room<const ROOM: bool>;
    impl<const ROOM: bool> LinkWaits for Room<ROOM> {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}
        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            ROOM
        }
    }

    /// The first stack: it dials `udp/` alone, takes no port and listens on nothing. A dial it
    /// begins is left under way, and answers its link at the first ask ([`FirstDial`]).
    struct First;
    impl SessionLinks for First {
        type Body = HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = FirstDial;
        type Group = crate::group_transport::NoGroup;
        type Listener = crate::session_drive::NoListener<HeapBody>;
        const IPV6: bool = false;
        type Waits = Room<true>;
        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }
        fn choose_group_interface(
            &self,
            group: &mut wz_session_core::group_locator::UdpGroup,
            #[cfg(feature = "link-settings")] _: wz_session_core::link_settings::LinkCarrier,
        ) -> bool {
            group.name_iface("first0")
        }

        fn waits(&self) -> Room<true> {
            Room
        }
        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::AddressInUse)
        }
        fn open_initiator_in(
            &self,
            to: Locator,
            place: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            First::dials(to)?;
            HeapBody::write(place, Held([LEFT]))
        }
        fn begin_initiator_in(
            &self,
            to: Locator,
            keep: impl KeepDial<FirstDial>,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            First::dials(to)?;
            keep.keep(FirstDial(true));
            Ok(())
        }
        const LINK_CELL_BYTES: usize = 64;
        // Its links are written on the heap, beside no cell of a session's table.
        const LINKS_TAKE_CELLS: bool = false;
    }

    impl First {
        /// Whether the first stack dials `to`: a `udp/` end alone.
        fn dials(to: Locator) -> Result<(), LinkOpenError> {
            match to.as_ip().map(|ip| ip.proto) {
                Some(crate::session_drive::LinkProto::Udp) => Ok(()),
                _ => Err(LinkOpenError::Unsupported),
            }
        }
    }

    /// A dial of the first stack: under way until it is asked, then its link, once.
    struct FirstDial(bool);
    impl PendingDial<HeapBody> for FirstDial {
        fn poll_in(
            &mut self,
            place: &mut dyn BodyPlace<HeapBody>,
        ) -> Option<Result<(), LinkOpenError>> {
            if !core::mem::replace(&mut self.0, false) {
                return None;
            }
            Some(HeapBody::write(place, Held([LEFT])))
        }
    }

    /// The second stack: it refuses every dial, takes any port, resolves names and listens with
    /// [`OneLink`].
    struct Second<const V6: bool>;
    std::thread_local! {
        /// How many names [`Second`]'s resolver was asked on this thread, which is one test's.
        static ASKED: Cell<usize> = const { Cell::new(0) };
    }

    impl<const V6: bool> SessionLinks for Second<V6> {
        type Body = HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Dialled<HeapBody>;
        type Group = crate::group_transport::NoGroup;
        type Listener = OneLink;
        const IPV6: bool = V6;
        const RESOLVES: bool = true;
        #[cfg(feature = "app-link")]
        const WAKE_LAYOUT: core::alloc::Layout = core::alloc::Layout::new::<[u64; 9]>();
        fn resolve(
            &self,
            _: &crate::locator_text::NamedHost<'_>,
            found: &mut [SocketAddr],
        ) -> usize {
            ASKED.set(ASKED.get() + 1);
            found[0] = AT;
            1
        }
        type Waits = Room<false>;
        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }
        fn choose_group_interface(
            &self,
            group: &mut wz_session_core::group_locator::UdpGroup,
            #[cfg(feature = "link-settings")] _: wz_session_core::link_settings::LinkCarrier,
        ) -> bool {
            group.name_iface("second0")
        }

        fn waits(&self) -> Room<false> {
            Room
        }
        fn open_acceptor_in(
            &self,
            _port: u16,
            place: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            HeapBody::write(place, Held([RIGHT]))
        }
        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Refused)
        }
        const LINK_CELL_BYTES: usize = 128;
        fn open_listener(&self, at: Locator) -> Result<OneLink, LinkOpenError> {
            Ok(OneLink(at, Cell::new(true)))
        }
    }

    /// A listener bound where it was asked, with one connection waiting.
    struct OneLink(Locator, Cell<bool>);
    impl LinkListener<HeapBody> for OneLink {
        fn local(&self) -> Locator {
            self.0
        }
        fn accept_in(&self, place: &mut dyn BodyPlace<HeapBody>) -> Taken {
            if !self.1.replace(false) {
                return Taken::Nothing;
            }
            Taken::written(HeapBody::write(place, Held([RIGHT])))
        }
        fn links_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(7))
        }
    }

    type Both = EitherLinks<First, Second<true>>;

    fn left() -> Both {
        EitherLinks::Left(First)
    }

    fn right() -> Both {
        EitherLinks::Right(Second)
    }

    /// Links made where they are kept are the ones of the side they were made for, each stack whole
    /// in its place and reached by a match as a value of the enum is, whatever the two stacks'
    /// lengths and alignments. Turned red by a tag that names another side, or by a stack written
    /// where the enum does not read it.
    #[test]
    fn links_made_in_their_place_are_the_side_they_were_made_for() {
        type Uneven = EitherLinks<[u64; 3], [u8; 5]>;
        const SYSTEM: [u64; 3] = [1, u64::MAX, 3];
        const PROGRAM: [u8; 5] = [9, 8, 7, 6, 5];
        // SAFETY: each is handed the place of its stack, valid for the write.
        let system = |at: NonNull<[u64; 3]>| unsafe { at.as_ptr().write(SYSTEM) };
        // SAFETY: as above.
        let program = |at: NonNull<[u8; 5]>| unsafe { at.as_ptr().write(PROGRAM) };
        let made = |making| {
            let mut place = MaybeUninit::<Uneven>::uninit();
            // SAFETY: each maker writes its stack whole, so the links are whole after.
            unsafe {
                Uneven::make_in(&mut place, making);
                place.assume_init()
            }
        };
        assert!(matches!(
            made(EitherMaking::Left(system)),
            EitherLinks::Left(SYSTEM)
        ));
        assert!(matches!(
            made(EitherMaking::Right(program)),
            EitherLinks::Right(PROGRAM)
        ));
        #[cfg(feature = "link-settings")]
        assert!(matches!(
            made(EitherMaking::Both(system, program)),
            EitherLinks::Both(BothStacks {
                system: SYSTEM,
                program: PROGRAM
            })
        ));
    }

    /// Either of two stacks hands on the very link its own opened, the type the stack's session
    /// would read: the receive of one the first dialled lends the first's datagram, and of one the
    /// second took the second's. Turned red by an either whose link reads the other stack's, or
    /// whose pump is a type of its own and does not compile here.
    #[test]
    fn either_stack_hands_on_the_link_it_opened() {
        fn lent(opened: &OpenedLink<OwnedHeapLink>) -> Option<u8> {
            let mut tag = None;
            assert!(opened.pump().recv_with(&mut |bytes| {
                if let [only] = bytes {
                    tag = Some(*only);
                }
            }));
            tag
        }
        let dialled = left()
            .open_initiator(Locator::udp(AT))
            .expect("the first stack dials udp/");
        let taken = right()
            .open_acceptor(7447)
            .expect("the second stack takes any port");
        assert_eq!([lent(&dialled), lent(&taken)], [Some(LEFT), Some(RIGHT)]);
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
        assert!(!taken.pump().holds_input(), "the second stack's link");
    }

    #[test]
    fn a_begun_dial_answers_on_the_side_that_began_it() {
        let mut dial = left()
            .begin_initiator(Locator::udp(AT))
            .expect("the first stack dials udp/");
        assert!(matches!(dial.pending(), Some(EitherDial::Left(_))));
        let made = dial
            .poll()
            .expect("a dial asked answers")
            .expect("and answers its link");
        assert!(made.pump().holds_input(), "the first stack's link");
        assert!(dial.poll().is_none(), "a dial answers once");
        assert!(matches!(
            right().begin_initiator(Locator::udp(AT)),
            Err(LinkOpenError::Refused)
        ));
    }

    /// A link made at once is a dial answered already, which answers its link once, whichever
    /// stack made it. Turned red by a dial that answers another link, or answers it twice.
    #[test]
    fn a_link_made_at_once_is_a_dial_answered_already() {
        let mut dial =
            HeldDial::<<Both as SessionLinks>::Dial, HeapBody>::of(None, Some(made(RIGHT)));
        assert!(dial.pending().is_none(), "no dial is under way");
        let made = dial
            .poll()
            .expect("the dial answers")
            .expect("with its link");
        assert!(!made.pump().holds_input(), "the second stack's link");
        assert!(dial.poll().is_none(), "a dial answers once");
    }

    /// A session over the first stack alone waits with the first's waits, and one over the second
    /// alone with the second's, holding none of the first's. Turned red by a room asked of the
    /// other stack, or by waits over the second alone made beside waits of the first's.
    #[test]
    fn waits_and_cells_are_the_chosen_stacks() {
        assert!(left().waits().wait_room(WaitOn::Socket(3), 0));
        assert!(
            matches!(left().waits().0, Sides::System(_)),
            "the first's alone"
        );
        let second = right().waits();
        assert!(
            !second.wait_room(WaitOn::AppLink(3), 0),
            "the second's room"
        );
        assert!(
            matches!(second.0, Sides::Program(_)),
            "the second's alone, with no waits of the first's"
        );
        assert!(matches!(left().waits().wake(), Ok(None)));
        assert_eq!(
            [left().link_cell_bytes(), right().link_cell_bytes()],
            [64, 128]
        );
    }

    /// Each value answers whether its chosen stack's links take a cell of the session's table, and
    /// the type that they do where either stack's do, so a table laid out by the type alone holds
    /// a cell for each link of either. Turned red by a value or a constant read off one stack only.
    #[test]
    fn whether_links_take_cells_is_the_chosen_stacks() {
        assert_eq!(
            [left().links_take_cells(), right().links_take_cells()],
            [false, true]
        );
        const {
            assert!(<EitherLinks<First, Second<true>> as SessionLinks>::LINKS_TAKE_CELLS);
            assert!(<EitherLinks<Second<true>, First> as SessionLinks>::LINKS_TAKE_CELLS);
        }
    }

    /// The shape read of a side before its links are made is the shape the links of that side
    /// answer once made, so a plan laid out before the links are made holds them: the wake of the
    /// chosen stack among it, and none for a stack that makes none beside one that does. Turned
    /// red by a side read off the other stack, or a value that answers another stack's shape.
    #[test]
    fn a_sides_shape_is_the_shape_its_links_answer() {
        #[cfg(feature = "app-link")]
        assert_eq!(
            [
                Both::shape_of::<crate::link_cells::OneTask>(EitherSide::Left).wake_bytes,
                Both::shape_of::<crate::link_cells::OneTask>(EitherSide::Right).wake_bytes,
                <Both as SessionLinks>::WAKE_LAYOUT.size()
            ],
            [0, 72, 72]
        );
        assert_eq!(
            Both::shape_of::<crate::link_cells::OneTask>(EitherSide::Left),
            LinksShape::of::<_, crate::link_cells::OneTask>(&left())
        );
        assert_eq!(
            Both::shape_of::<crate::link_cells::OneTask>(EitherSide::Right),
            LinksShape::of::<_, crate::link_cells::OneTask>(&right())
        );
        assert_eq!(
            [
                Both::shape_of::<crate::link_cells::OneTask>(EitherSide::Left).cell_bytes,
                Both::shape_of::<crate::link_cells::OneTask>(EitherSide::Right).cell_bytes
            ],
            [64, 128]
        );
        assert_eq!(
            [
                Both::shape_of::<crate::link_cells::OneTask>(EitherSide::Left).take_cells,
                Both::shape_of::<crate::link_cells::OneTask>(EitherSide::Right).take_cells
            ],
            [false, true]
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
        let mut begun = crate::dial::Begun::default();
        let answer = crate::dial::begin::<crate::link_cells::OneTask, _>(
            DialPeer::of("udp/10.0.0.7:7447"),
            &chosen,
            &mut begun,
            crate::dial::DialOver::default(),
            &mut core::mem::MaybeUninit::uninit(),
        );
        assert_eq!(answer, Ok(()));
        assert!(
            matches!(begun.pending, Some(EitherDial::Right(_))),
            "the address is dialled on the chosen stack"
        );
    }

    /// A plan laid out before a stack is chosen holds streams where either stack opens one, and
    /// datagram links alone where neither does. Turned red by `STREAMS` read off one side.
    #[test]
    fn streams_are_opened_when_either_stack_opens_one() {
        struct Datagrams;
        impl SessionLinks for Datagrams {
            type Body = HeapBody;
            type Pump = OwnedHeapLink;
            type Dial = Dialled<HeapBody>;
            type Group = crate::group_transport::NoGroup;
            type Listener = crate::session_drive::NoListener<HeapBody>;
            const STREAMS: bool = false;
            type Waits = Room<true>;
            fn groups_apart(&self) -> crate::group_transport::GroupsApart {
                crate::group_transport::GroupsApart::ByNothing
            }

            fn waits(&self) -> Room<true> {
                Room
            }
            fn open_acceptor_in(
                &self,
                _port: u16,
                _: &mut dyn BodyPlace<HeapBody>,
            ) -> Result<(), LinkOpenError> {
                Err(LinkOpenError::Unsupported)
            }
            fn open_initiator_in(
                &self,
                _to: Locator,
                _: &mut dyn BodyPlace<HeapBody>,
            ) -> Result<(), LinkOpenError> {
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

    /// The interface a group's endpoint leaves open is named by the stack that joins the group: the
    /// chosen one, and of both the one the group is stated to ride. Turned red by an either that
    /// names it by the other stack, or by none.
    #[test]
    fn an_interface_left_open_is_named_by_the_stack_that_joins_the_group() {
        let named = |links: &Both, #[cfg(feature = "link-settings")] on: LinkCarrier| {
            let mut group = wz_session_core::group_locator::parse_group_locator(
                "udp/239.1.2.3:7447#iface=auto",
                wz_session_core::group_locator::PairRule::OF_THE_BUILD,
            )
            .expect("a group");
            let group = group.udp_mut().expect("a UDP group");
            assert!(links.choose_group_interface(
                group,
                #[cfg(feature = "link-settings")]
                on,
            ));
            alloc::string::String::from(group.iface().expect("a name"))
        };
        #[cfg(not(feature = "link-settings"))]
        assert_eq!([named(&left()), named(&right())], ["first0", "second0"]);
        #[cfg(feature = "link-settings")]
        {
            let both: Both = EitherLinks::both(First, Second);
            for (links, on, name) in [
                (left(), LinkCarrier::Config, "first0"),
                (right(), LinkCarrier::Config, "second0"),
                (both, LinkCarrier::System, "first0"),
                (
                    EitherLinks::both(First, Second),
                    LinkCarrier::Program,
                    "second0",
                ),
                (
                    EitherLinks::both(First, Second),
                    LinkCarrier::Config,
                    "second0",
                ),
            ] {
                assert_eq!(named(&links, on), name, "{on:?}");
            }
        }
    }

    #[test]
    fn a_listener_yields_the_links_of_its_own_stack() {
        let at = Locator::tcp(AT);
        let listener = right().open_listener(at).expect("the second stack listens");
        assert_eq!(listener.local(), at);
        assert!(listener.input_wait().is_none());
        assert_eq!(
            listener.links_wait(),
            Some(WaitOn::Socket(7)),
            "the socket its links read is its own side's word"
        );
        let taken = listener
            .accepted()
            .expect("the listener is whole")
            .expect("one connection waits");
        assert!(!taken.pump().holds_input(), "the second stack's link");
        assert!(matches!(listener.accepted(), Ok(None)));
        assert!(matches!(
            left().open_listener(at),
            Err(LinkOpenError::Unsupported)
        ));
        let group = "udp/239.1.2.3:7447#iface=lo";
        let read = wz_session_core::group_locator::parse_group_locator(
            group,
            wz_session_core::group_locator::PairRule::OF_THE_BUILD,
        )
        .expect("a group");
        assert!(matches!(
            left().open_group(
                group,
                &read,
                crate::group_transport::GroupOptions::default(),
                &crate::group_transport::JoinedGroup::read(None, &core::cell::Cell::new(None), []),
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

    /// The waits of a session over one stack alone: that stack's, as they are.
    mod one_stack {
        extern crate std;

        use super::*;
        use alloc::sync::Arc;
        use alloc::vec;
        use alloc::vec::Vec;
        use core::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        use core::task::Waker;
        use std::sync::Mutex;

        use crate::session_drive::StackWake;

        const WAKE: WaitOn = WaitOn::Wake(9);

        /// Every wait asked of a stack's waits, with its time.
        type Told = Vec<(Vec<LinkWait>, u64)>;

        /// How many times the wake of [`Asked`]'s was woken.
        #[derive(Default)]
        struct Woken(AtomicUsize);

        impl std::task::Wake for Woken {
            fn wake(self: Arc<Self>) {
                self.wake_by_ref();
            }

            fn wake_by_ref(self: &Arc<Self>) {
                self.0.fetch_add(1, SeqCst);
            }
        }

        /// Waits that keep every wait asked of them, wait for nothing, find every entry ready, and
        /// make the wake [`WAKE`], whose wakes they count.
        #[derive(Clone, Default)]
        struct Asked {
            told: Arc<Mutex<Told>>,
            woken: Arc<Woken>,
        }

        impl Asked {
            fn told(&self) -> Told {
                self.told.lock().unwrap().clone()
            }
        }

        impl LinkWaits for Asked {
            type Wake = StackWake;

            fn wait(&self, on: &[LinkWait], timeout_us: u64) {
                self.told.lock().unwrap().push((on.to_vec(), timeout_us));
            }
            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                true
            }
            fn wake(&self) -> Result<Option<StackWake>, WakeRefused> {
                Ok(Some(StackWake {
                    on: WAKE,
                    waker: Waker::from(Arc::clone(&self.woken)),
                }))
            }
        }

        /// A session over the system's sockets alone waits with the system's waits on the set as
        /// it is handed, for the whole time, and its wake is the system's. Turned red by waits of
        /// no program's transport that copy, sort or lend a place of the set, or that bound it.
        #[test]
        fn a_session_over_the_systems_sockets_alone_waits_on_them_as_they_are() {
            let system = Asked::default();
            let waits: JoinedWaits<Asked, Asked> = JoinedWaits::system(system.clone());
            let mut on = [LinkWait::input(WaitOn::Socket(3)), LinkWait::input(WAKE)];
            assert_eq!(waits.wait_ready(&mut on, 7_000), 2);
            waits.wait(&on, 9_000);
            let set = vec![LinkWait::input(WaitOn::Socket(3)), LinkWait::input(WAKE)];
            assert_eq!(system.told(), vec![(set.clone(), 7_000), (set, 9_000)]);
            let wake = waits.wake().ok().flatten().expect("the system's wake");
            assert_eq!(wake.on(), WAKE);
            wake.wake();
            assert_eq!(system.woken.0.load(SeqCst), 1, "the system's written");
        }

        /// A session over the program's transport alone parks on the program's own waits, on the
        /// set as it is handed and for the whole time, and its wake is the program's, which stands
        /// past the waits: no waits, handle or wake of the system's are made for it, so a park the
        /// program's calls end is never one of the system's they cannot reach. Turned red by
        /// waits over the program's alone that park on waits of the system's, that bound the park
        /// at a look, or that hand the session a wake the program's links do not wake.
        #[test]
        fn a_session_over_the_programs_transport_alone_parks_on_its_own_waits() {
            let program = Asked::default();
            let waits: JoinedWaits<Asked, Asked> = JoinedWaits::program(program.clone());
            assert!(
                matches!(waits.0, Sides::Program(_)),
                "no waits of the system's"
            );
            let link = LinkWait::input(WaitOn::AppLink(5));
            let mut on = [link, LinkWait::input(WAKE)];
            assert_eq!(waits.wait_ready(&mut on, 400_000), 2);
            waits.wait(&on, 400_000);
            let set = vec![link, LinkWait::input(WAKE)];
            assert_eq!(program.told(), vec![(set.clone(), 400_000), (set, 400_000)]);
            let wake = waits.wake().ok().flatten().expect("the program's wake");
            drop(waits);
            assert_eq!(wake.on(), WAKE);
            wake.wake();
            assert_eq!(program.woken.0.load(SeqCst), 1, "the program's written");
        }

        /// A wake whose waker owns what it wakes is held as its stack made it, with no count of the
        /// session's beside it: the waker a session over the program's transport alone holds is the
        /// program's own. Turned red by such a wake held under a count of its own
        /// (`every_wake`'s `Counted`), whose waker is another.
        #[test]
        fn an_owning_wake_is_held_as_its_stack_made_it() {
            let program = Asked::default();
            let made = program.wake().ok().flatten().expect("the program's wake");
            let waits: JoinedWaits<Asked, Asked> = JoinedWaits::program(program);
            let held = waits.wake().ok().flatten().expect("the program's wake");
            assert!(held.waker.will_wake(&made.waker), "the program's own waker");
        }
    }

    /// The one wait of a session over both stacks, and the routes of each link of it by what its
    /// endpoint states.
    #[cfg(feature = "link-settings")]
    mod both_stacks {
        extern crate std;

        use super::*;
        use alloc::sync::Arc;
        use alloc::vec;
        use alloc::vec::Vec;
        use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
        use core::task::Waker;
        use std::sync::Mutex;

        use crate::session_drive::StackWake;

        const WAKE: WaitOn = WaitOn::Wake(9);
        const BELL: WaitOn = WaitOn::Wake(10);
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
        /// they make counts its wakes in `woken`, and its waker holds `woken`; each end of a
        /// wait beside their links is counted in `waited`.
        #[derive(Clone, Default)]
        struct Kept {
            told: Arc<Mutex<Told>>,
            beside: Arc<Mutex<Option<Waker>>>,
            woken: Arc<Woken>,
            waited: Arc<AtomicUsize>,
            /// How many times the bell it makes was rung.
            rung: Arc<Woken>,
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
            fn wake(&self) -> Result<Option<StackWake>, WakeRefused> {
                Ok(self.makes_wake.then(|| StackWake {
                    on: WAKE,
                    waker: Waker::from(Arc::clone(&self.woken)),
                }))
            }
            fn bell(&self) -> Result<Option<StackWake>, WakeRefused> {
                Ok(self.makes_wake.then(|| StackWake {
                    on: BELL,
                    waker: Waker::from(Arc::clone(&self.rung)),
                }))
            }
            fn wake_beside(&self, waker: &Waker) -> bool {
                if self.chains {
                    *self.beside.lock().unwrap() = Some(waker.clone());
                }
                self.chains
            }
            fn beside_waited(&self) {
                self.waited.fetch_add(1, SeqCst);
            }
            // A look at the program's links is asked, not waited on, so it is not told.
            fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
                if timeout_us == 0 && on.iter().all(is_program) {
                    return if self.ready { on.len() } else { 0 };
                }
                self.wait(on, timeout_us);
                on.len()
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
        /// program's links wake, lent the place of a program's entry and given it back, in one
        /// wait of the system's; the program's, which brought nothing, is not among the found.
        /// Turned red by a park that leaves the wake out, waits on the program's waits, or leaves
        /// the lent place.
        #[test]
        fn a_wait_over_both_parks_on_the_systems_wake_in_a_lent_place() {
            let (system, program) = (system(), program());
            let waits = JoinedWaits::joined(system.clone(), program.clone());
            let beside = program.beside.lock().unwrap().clone();
            beside
                .expect("the program's links keep a waker beside theirs")
                .wake();
            assert_eq!(
                system.woken.0.load(SeqCst),
                1,
                "the program's links wake the system's wake"
            );
            let mut on = [LinkWait::input(SOCKET), LinkWait::input(PROGRAM)];
            assert_eq!(waits.wait_ready(&mut on, 500_000), 1);
            assert_eq!(
                on,
                [LinkWait::input(SOCKET), LinkWait::input(PROGRAM)],
                "the system's found, the lent place given back"
            );
            assert_eq!(
                system.told(),
                vec![(
                    vec![LinkWait::input(WAKE), LinkWait::input(SOCKET)],
                    500_000
                )],
                "one wait"
            );
            assert!(
                program.told().is_empty(),
                "the program's are asked, not waited on"
            );
            assert_eq!(
                waits.wake().ok().flatten().map(|wake| wake.on()),
                Some(WAKE)
            );
        }

        /// The system's wake the program's links keep a waker of stands while they keep it, past
        /// the waits and the session's wake, and goes with the last of them. Turned red by waits
        /// that hold the system's wake themselves and hand the program a waker of it that counts
        /// nothing (`SessionWake::waker`): the wake would go with the waits.
        #[test]
        fn the_wake_the_programs_links_keep_goes_with_the_last_holder() {
            let (system, program) = (system(), program());
            let waits = JoinedWaits::joined(system.clone(), program.clone());
            let wake = waits
                .wake()
                .ok()
                .flatten()
                .expect("the system makes a wake");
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
                system.woken.0.load(SeqCst),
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

        /// The program's links keep a waker of the system's wake beside theirs, and the session's wake is
        /// the program's, which writes the system's through them; every wait over both, whichever
        /// path it takes, ends with the program's mark lowered (`LinkWaits::beside_waited`), so
        /// their next wake writes the system's again. A session over the system's sockets alone
        /// writes at every wake. Turned red by a wait that leaves the mark up, after which no wake
        /// of the program's writes, or by a session's wake that writes the system's past the
        /// program's mark.
        #[test]
        fn the_joined_wake_is_the_programs_and_each_wait_lowers_its_mark() {
            let system = system();
            let program = Kept {
                makes_wake: true,
                ..program()
            };
            let waits = JoinedWaits::joined(system.clone(), program.clone());
            let beside = program
                .beside
                .lock()
                .unwrap()
                .clone()
                .expect("the program's links keep a waker beside theirs");
            beside.wake_by_ref();
            assert_eq!(system.woken.0.load(SeqCst), 1, "the system's own wake");
            let wake = waits.wake().ok().flatten().expect("the session's wake");
            assert_eq!(wake.on(), WAKE, "named by the system's wake");
            wake.wake();
            assert_eq!(
                program.woken.0.load(SeqCst),
                1,
                "written through the program's"
            );
            assert_eq!(system.woken.0.load(SeqCst), 1, "not past it");
            let lowered = || program.waited.load(SeqCst);
            assert_eq!(waits.wait_ready(&mut [LinkWait::input(PROGRAM)], 1_000), 0);
            assert_eq!(lowered(), 1, "after a wait over both");
            assert_eq!(waits.wait_ready(&mut [LinkWait::input(SOCKET)], 1_000), 1);
            assert_eq!(lowered(), 2, "after a wait over the system's alone");
            waits.wait(&[LinkWait::input(SOCKET)], 1_000);
            assert_eq!(lowered(), 3, "after a wait that tells nothing found");
            waits.wait(&[LinkWait::input(PROGRAM)], 1_000);
            assert_eq!(
                lowered(),
                4,
                "after a wait over both that tells nothing found"
            );

            let alone = JoinedWaits::<Kept, Kept>::system(system.clone());
            let own = alone
                .wake()
                .ok()
                .flatten()
                .expect("the system makes a wake");
            own.wake();
            own.wake();
            assert_eq!(
                system.woken.0.load(SeqCst),
                3,
                "every wake of a session over the system's alone"
            );
        }

        /// A send's wait over both, which names the bell, parks on it and on the system's entries, with no
        /// place lent to the session's wake, and answers what it found of them and not the bell. A wake of
        /// the program's links rings the bell while such a send sleeps and at no other time, and the
        /// system's wake at each. Turned red by a send's wait that parks on the session's wake
        /// (`JoinedWaits::park`), by a bell among the found, and by a bell rung for no one.
        #[test]
        fn a_sends_wait_over_both_parks_on_its_bell_and_takes_no_wake_of_the_readers() {
            /// The system's waits above, each of which a wake of the program's links comes beside.
            struct Woken(Kept, Kept);
            impl LinkWaits for Woken {
                type Wake = StackWake;

                fn wait(&self, on: &[LinkWait], timeout_us: u64) {
                    self.0.wait(on, timeout_us);
                    let beside = self.1.beside.lock().unwrap().clone();
                    beside.expect("kept beside the links").wake();
                }
                fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                    false
                }
                fn wake(&self) -> Result<Option<StackWake>, WakeRefused> {
                    self.0.wake()
                }
                fn bell(&self) -> Result<Option<StackWake>, WakeRefused> {
                    self.0.bell()
                }
            }
            let (system, program) = (system(), program());
            let waits =
                JoinedWaits::joined(Woken(system.clone(), program.clone()), program.clone());
            let bell = waits.bell().ok().flatten().expect("the system's bell");
            assert_eq!(bell.on, BELL);
            let counts = || [&system.woken, &system.rung].map(|woken| woken.0.load(SeqCst));
            let room = LinkWait::room(PROGRAM);
            let (socket, rung) = (LinkWait::room(SOCKET), LinkWait::input(BELL));
            let mut on = [socket, room, rung];
            assert_eq!(waits.wait_ready(&mut on, 500_000), 1);
            assert_eq!(on[0], socket, "the system's found");
            assert!(on.contains(&room) && on.contains(&rung), "kept: {on:?}");
            assert_eq!(system.told(), vec![(vec![socket, rung], 500_000)]);
            assert_eq!(program.waited.load(SeqCst), 1, "the mark was lowered");
            assert_eq!(counts(), [1, 1], "asleep for the program's link");
            assert_eq!(waits.wait_ready(&mut [socket, rung], 500_000), 1);
            assert_eq!(counts(), [2, 1], "asleep for the system's alone");
            assert_eq!(waits.wait_ready(&mut [room], 500_000), 0);
            assert_eq!(counts(), [3, 1], "the reader alone");
        }

        /// The bell a wake of the program's links rang is the sends' it was rung for until each of them
        /// woke; the session alone rings one stack's. Turned red by a bell owed to none while one of them
        /// still sleeps (`JoinedWaits::bell_owed`), and by one owed after the last.
        #[test]
        fn a_bell_the_programs_links_rang_is_owed_until_each_send_woke() {
            let (system, program) = (system(), program());
            let alone: JoinedWaits<Kept, Kept> = JoinedWaits::system(system.clone());
            assert_eq!(alone.bell_owed(), None);
            let waits = JoinedWaits::joined(system, program.clone());
            let Sides::Both(_, side) = &waits.0 else {
                panic!("joined over both");
            };
            let beside = side.beside().expect("a wake beside the links");
            let asleep = [(); 2].map(|()| beside.send_sleeps());
            assert_eq!(waits.bell_owed(), Some(false), "rung for none");
            let woken = program.beside.lock().unwrap().clone();
            woken.expect("kept beside the links").wake();
            assert_eq!(waits.bell_owed(), Some(true));
            beside.send_wakes(Some(asleep[0]));
            assert_eq!(waits.bell_owed(), Some(true), "the other's");
            beside.send_wakes(Some(asleep[1]));
            assert_eq!(waits.bell_owed(), Some(false));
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
            let waits = JoinedWaits::joined(system.clone(), program);
            let mut on = [LinkWait::input(SOCKET), LinkWait::input(PROGRAM)];
            assert_eq!(waits.wait_ready(&mut on, 500_000), 2);
            assert_eq!(system.told(), vec![(vec![LinkWait::input(SOCKET)], 0)]);
        }

        /// A set that names the wake already parks on it where it stands, with no place lent, in
        /// one wait of the system's. Turned red by a second wait to find what the first found.
        #[test]
        fn a_set_that_names_the_wake_parks_on_it_as_it_is() {
            let system = system();
            let waits = JoinedWaits::joined(system.clone(), program());
            let mut on = [
                LinkWait::input(PROGRAM),
                LinkWait::input(SOCKET),
                LinkWait::input(WAKE),
            ];
            assert_eq!(waits.wait_ready(&mut on, 500_000), 2);
            let system_set = vec![LinkWait::input(SOCKET), LinkWait::input(WAKE)];
            assert_eq!(system.told(), vec![(system_set, 500_000)]);
        }

        /// Program's links that cannot wake the system's wake, or a system that makes none: the
        /// wait is a look of a millisecond, over the system's entries, or over the program's where
        /// there are none, which the system's waits cannot name. Turned red by a park that sleeps
        /// its time while the program's links could not end it, or by a wait over the program's
        /// alone that returns at once and spins.
        #[test]
        fn a_wait_no_program_link_can_end_is_a_look() {
            for (system, program) in [(system(), Kept::default()), (Kept::default(), program())] {
                let waits = JoinedWaits::joined(system.clone(), program);
                let mut on = [LinkWait::input(PROGRAM), LinkWait::input(SOCKET)];
                assert_eq!(waits.wait_ready(&mut on, 500_000), 1);
                let mut alone = [LinkWait::input(PROGRAM)];
                assert_eq!(waits.wait_ready(&mut alone, 500_000), 0);
                assert_eq!(
                    system.told(),
                    vec![
                        (vec![LinkWait::input(SOCKET)], LOOK_US),
                        (vec![LinkWait::input(PROGRAM)], LOOK_US),
                    ]
                );
            }
        }

        /// A wait over the system's entries alone is the system's; a set past what a wait copies
        /// onto its stack is a look; room is asked of the stack that names the link; a wait over
        /// the program's entries alone asks the program's and waits on none of its. Turned red by a
        /// wait or a room routed to the other stack.
        #[test]
        fn each_entry_is_asked_of_its_own_stack() {
            let (system, program) = (system(), program());
            let waits = JoinedWaits::joined(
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
            let mut many = vec![LinkWait::input(SOCKET); JOINED_WAIT_SET];
            many.push(LinkWait::input(PROGRAM));
            waits.wait(&many, 300_000);
            assert_eq!(system.told().last(), Some(&(many, LOOK_US)));
            assert!(waits.wait_room(PROGRAM, 0), "the program's link has room");
            assert!(!waits.wait_room(SOCKET, 0), "the system's has none");
            let asked = system.told().len();
            waits.wait(&[LinkWait::input(PROGRAM)], 300_000);
            assert_eq!(system.told().len(), asked, "the program's link was ready");
            assert!(program.told().is_empty(), "and asked, not waited on");
        }

        /// System waits that find ready the entries naming what they hold, moved to the front as a
        /// wait answers them, and make the wake [`WAKE`].
        struct Finds(&'static [WaitOn]);

        impl LinkWaits for Finds {
            type Wake = StackWake;

            fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}
            fn wait_ready(&self, on: &mut [LinkWait], _timeout_us: u64) -> usize {
                let mut front = 0;
                for at in 0..on.len() {
                    if self.0.contains(&on[at].on) {
                        on.swap(front, at);
                        front += 1;
                    }
                }
                front
            }
            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                true
            }
            fn wake(&self) -> Result<Option<StackWake>, WakeRefused> {
                Ok(Some(StackWake {
                    on: WAKE,
                    waker: Waker::noop().clone(),
                }))
            }
        }

        /// The lent place goes back whether the wait found the wake or not, whatever the wait
        /// moved: the entries of the system's that the wait found are found, the wake and the
        /// program's entry are not, and no entry is lost. Turned red by a place left with the
        /// wake's entry, or given back among the found.
        #[test]
        fn a_lent_place_goes_back_beside_what_the_wait_found() {
            const OTHER: WaitOn = WaitOn::Socket(4);
            let cases: [(&'static [WaitOn], &[WaitOn]); 5] = [
                (&[], &[]),
                (&[WAKE], &[]),
                (&[SOCKET], &[SOCKET]),
                (&[SOCKET, WAKE], &[SOCKET]),
                (&[OTHER], &[OTHER]),
            ];
            for (finds, found) in cases {
                let waits = JoinedWaits::joined(Finds(finds), program());
                let mut on = [
                    LinkWait::input(SOCKET),
                    LinkWait::input(OTHER),
                    LinkWait::input(PROGRAM),
                ];
                let count = waits.wait_ready(&mut on, 1_000);
                assert_eq!(count, found.len(), "found {found:?} of {finds:?}");
                for wait in found {
                    assert!(
                        on[..count].contains(&LinkWait::input(*wait)),
                        "{wait:?} among the found of {finds:?}: {on:?}"
                    );
                }
                for wait in [SOCKET, OTHER, PROGRAM] {
                    assert!(on.contains(&LinkWait::input(wait)), "{wait:?} kept: {on:?}");
                }
            }
        }

        /// Of two links of the program's and two sockets, the one of each that came is found, the
        /// program's first, by a look and by a wait alike, and the other two are left behind.
        /// Turned red by every entry of the program's answered found where one came, which steps
        /// faces that have nothing to read, or by a socket found left behind one that was not.
        #[test]
        fn only_the_links_that_came_are_found_over_both() {
            const QUIET: WaitOn = WaitOn::AppLink(6);
            const OTHER: WaitOn = WaitOn::Socket(4);
            for timeout_us in [0, 500_000] {
                let waits = JoinedWaits::joined(Finds(&[SOCKET]), Finds(&[PROGRAM]));
                let mut on = [QUIET, OTHER, PROGRAM, SOCKET].map(LinkWait::input);
                assert_eq!(waits.wait_ready(&mut on, timeout_us), 2);
                assert_eq!(on[..2], [PROGRAM, SOCKET].map(LinkWait::input));
                assert!(on[2..].contains(&LinkWait::input(QUIET)));
                assert!(on[2..].contains(&LinkWait::input(OTHER)));
            }
        }

        /// A race between a wait over a link of the program's and the program's call that brings
        /// it input, played at every point the wait reaches: the call's mark (its input set, and
        /// the waker the table kept for the link taken, under the table's lock) and its wake (that
        /// waker woken, with no lock), the wake never before the mark.
        struct Race {
            mark_at: usize,
            wake_at: usize,
            reached: AtomicUsize,
            marked: AtomicBool,
            kept: AtomicBool,
            taken: AtomicBool,
            woken: AtomicBool,
            beside: Mutex<Option<Waker>>,
            parked: Mutex<Option<bool>>,
        }

        /// The points a wait reaches: before it, the program's looked at, asked, the program's
        /// waker kept, the system's wait, the program's looked at again; past them, after the wait.
        const AFTER_THE_WAIT: usize = 6;

        impl Race {
            fn new(mark_at: usize, wake_at: usize) -> Arc<Self> {
                Arc::new(Self {
                    mark_at,
                    wake_at,
                    reached: AtomicUsize::new(0),
                    marked: AtomicBool::new(false),
                    kept: AtomicBool::new(false),
                    taken: AtomicBool::new(false),
                    woken: AtomicBool::new(false),
                    beside: Mutex::new(None),
                    parked: Mutex::new(None),
                })
            }

            /// The wait reached its next point: what the call makes there is made first.
            fn reach(&self) {
                let point = self.reached.fetch_add(1, SeqCst);
                self.call(point);
            }

            fn call(&self, point: usize) {
                if point == self.mark_at {
                    self.marked.store(true, SeqCst);
                    self.taken.store(self.kept.swap(false, SeqCst), SeqCst);
                }
                if point == self.wake_at && self.taken.load(SeqCst) {
                    if let Some(waker) = self.beside.lock().unwrap().as_ref() {
                        waker.wake_by_ref();
                    }
                }
            }

            /// The call's steps the wait did not reach, made after it.
            fn finish(&self) {
                for point in self.reached.load(SeqCst)..=AFTER_THE_WAIT {
                    self.call(point);
                }
            }
        }

        // The system's wake: the race's flag.
        impl std::task::Wake for Race {
            fn wake(self: Arc<Self>) {
                self.wake_by_ref();
            }

            fn wake_by_ref(self: &Arc<Self>) {
                self.woken.store(true, SeqCst);
            }
        }

        /// The system's waits of the race: no socket ever ready, and the wake found by a wait that
        /// names it, which takes it. A wait that finds nothing parks, and the race reads whether
        /// the park named the wake.
        struct RaceSystem(Arc<Race>);

        impl LinkWaits for RaceSystem {
            type Wake = StackWake;

            fn wait(&self, on: &[LinkWait], timeout_us: u64) {
                let _ = self.wait_ready(&mut on.to_vec(), timeout_us);
            }
            fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
                self.0.reach();
                let named = on.iter().position(|wait| *wait == LinkWait::input(WAKE));
                match named {
                    Some(at) if self.0.woken.swap(false, SeqCst) => {
                        on.swap(0, at);
                        1
                    }
                    // A look of no time after the program's link was found is no park.
                    _ if timeout_us == 0 => 0,
                    _ => {
                        *self.0.parked.lock().unwrap() = Some(named.is_some());
                        0
                    }
                }
            }
            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                true
            }
            fn wake(&self) -> Result<Option<StackWake>, WakeRefused> {
                Ok(Some(StackWake {
                    on: WAKE,
                    waker: Waker::from(Arc::clone(&self.0)),
                }))
            }
        }

        /// The program's waits of the race: a link asked finds the mark, or keeps the transport's
        /// waker in the table, under the table's lock; its wakes wake the waker beside them.
        struct RaceProgram(Arc<Race>);

        impl LinkWaits for RaceProgram {
            type Wake = StackWake;

            fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {
                panic!("the program's links are asked, never waited on");
            }
            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                true
            }
            fn wake_beside(&self, waker: &Waker) -> bool {
                *self.0.beside.lock().unwrap() = Some(waker.clone());
                true
            }
            fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
                assert_eq!(timeout_us, 0, "a look");
                self.0.reach();
                if self.0.marked.load(SeqCst) {
                    on.len()
                } else {
                    0
                }
            }
            fn any_ready(&self, _on: &[LinkWait]) -> bool {
                self.0.reach();
                if self.0.marked.load(SeqCst) {
                    return true;
                }
                self.0.kept.store(true, SeqCst);
                self.0.reach();
                false
            }
        }

        /// Whatever the order of the wait and the program's call that brings a link input, the
        /// input is not lost: the wait finds the link, or parks on the wake, which the call wakes,
        /// and the next finds it. Played for every point of the call's mark and of its wake,
        /// over a set of the program's link alone, beside a socket, and beside the session's wake.
        /// Turned red by a park before the program's links are asked (a mark between them wakes
        /// no waiter), by waits that leave the system's wake out of the waker beside the
        /// program's links, or by a park that does not name the wake.
        #[test]
        fn a_mark_that_comes_before_the_wait_is_never_lost() {
            let sets: [&[WaitOn]; 3] = [&[PROGRAM], &[SOCKET, PROGRAM], &[PROGRAM, SOCKET, WAKE]];
            let mut played = 0;
            for set in sets {
                for mark_at in 0..=AFTER_THE_WAIT {
                    for wake_at in mark_at..=AFTER_THE_WAIT {
                        let race = Race::new(mark_at, wake_at);
                        let waits = JoinedWaits::joined(
                            RaceSystem(Arc::clone(&race)),
                            RaceProgram(Arc::clone(&race)),
                        );
                        let mut on: Vec<LinkWait> =
                            set.iter().copied().map(LinkWait::input).collect();
                        race.reach();
                        let found = waits.wait_ready(&mut on, 1_000_000);
                        race.finish();
                        let order = (set, mark_at, wake_at);
                        let link = LinkWait::input(PROGRAM);
                        let looked = on[..found].contains(&link);
                        for wait in set {
                            assert!(on.contains(&LinkWait::input(*wait)), "kept: {order:?}");
                        }
                        if let Some(named) = *race.parked.lock().unwrap() {
                            assert!(named, "the park names the wake: {order:?}");
                            assert!(race.woken.load(SeqCst), "the call woke the park: {order:?}");
                        } else {
                            assert!(looked, "no park, so the link was found: {order:?}");
                        }
                        *race.parked.lock().unwrap() = None;
                        let found = waits.wait_ready(&mut on, 1_000_000);
                        assert!(on[..found].contains(&link), "found by the next: {order:?}");
                        assert_eq!(*race.parked.lock().unwrap(), None, "at once: {order:?}");
                        played += 1;
                    }
                }
            }
            assert_eq!(played, 84, "every order of three sets");
        }

        /// Calls of the program's, each bringing a link input and waking the waker beside its
        /// links, made at the points two waits in a row reach: each wait's look at the program's
        /// link, its ask and its keep of the transport's waker, the system's wait before and after
        /// it takes the wake, the second look, and the read of the link after each wait. A park lasts until a write of the
        /// wake, and takes the calls not yet made, one by one, while it lasts.
        struct Rounds {
            calls: [usize; 2],
            made: AtomicUsize,
            reached: AtomicUsize,
            input: AtomicUsize,
            written: AtomicBool,
            writes: AtomicUsize,
            beside: Mutex<Option<Waker>>,
            beside_written: AtomicBool,
            lost: AtomicBool,
        }

        /// The points two waits and their reads reach, the last of them after both.
        const LAST_ROUND_POINT: usize = 13;

        impl Rounds {
            fn new(calls: [usize; 2]) -> Arc<Self> {
                Arc::new(Self {
                    calls,
                    made: AtomicUsize::new(0),
                    reached: AtomicUsize::new(0),
                    input: AtomicUsize::new(0),
                    written: AtomicBool::new(false),
                    writes: AtomicUsize::new(0),
                    beside: Mutex::new(None),
                    beside_written: AtomicBool::new(false),
                    lost: AtomicBool::new(false),
                })
            }

            /// The waits reached their next point: the calls due by it are made first.
            fn reach(&self) {
                let point = self.reached.fetch_add(1, SeqCst);
                while self
                    .calls
                    .get(self.made.load(SeqCst))
                    .is_some_and(|due| *due <= point)
                {
                    self.call();
                }
            }

            /// The next call: its input, then a wake of the waker beside the links, unless it was
            /// written since the wait over it last ended, as the program's links write it.
            fn call(&self) {
                self.made.fetch_add(1, SeqCst);
                self.input.fetch_add(1, SeqCst);
                if let Some(waker) = self.beside.lock().unwrap().as_ref() {
                    if !self.beside_written.swap(true, SeqCst) {
                        waker.wake_by_ref();
                    }
                }
            }

            /// The next call not yet made, made while a park lasts: whether there was one.
            fn pull(&self) -> bool {
                let left = self.made.load(SeqCst) < self.calls.len();
                if left {
                    self.call();
                }
                left
            }
        }

        // The system's wake: written, and how many times.
        impl std::task::Wake for Rounds {
            fn wake(self: Arc<Self>) {
                self.wake_by_ref();
            }

            fn wake_by_ref(self: &Arc<Self>) {
                self.writes.fetch_add(1, SeqCst);
                self.written.store(true, SeqCst);
            }
        }

        /// The system's waits of the rounds: no socket, and the wake found written by a wait that
        /// names it, which drains it. A park lasts until the wake is written, or ends at its bound
        /// with no call left, which loses the input left unread then.
        struct RoundsSystem(Arc<Rounds>);

        impl LinkWaits for RoundsSystem {
            type Wake = StackWake;

            fn wait(&self, on: &[LinkWait], timeout_us: u64) {
                let _ = self.wait_ready(&mut on.to_vec(), timeout_us);
            }
            fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
                self.0.reach();
                let named = on.iter().position(|wait| *wait == LinkWait::input(WAKE));
                loop {
                    if let Some(at) = named {
                        if self.0.written.swap(false, SeqCst) {
                            on.swap(0, at);
                            self.0.reach();
                            return 1;
                        }
                    }
                    if timeout_us == 0 {
                        return 0;
                    }
                    if !self.0.pull() {
                        if self.0.input.load(SeqCst) > 0 {
                            self.0.lost.store(true, SeqCst);
                        }
                        return 0;
                    }
                }
            }
            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                true
            }
            fn wake(&self) -> Result<Option<StackWake>, WakeRefused> {
                Ok(Some(StackWake {
                    on: WAKE,
                    waker: Waker::from(Arc::clone(&self.0)),
                }))
            }
        }

        /// The program's waits of the rounds: a link asked finds its input, if any; the end of a
        /// wait beside its links lowers the mark of the waker beside them.
        struct RoundsProgram(Arc<Rounds>);

        impl LinkWaits for RoundsProgram {
            type Wake = StackWake;

            fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {
                panic!("the program's links are asked, never waited on");
            }
            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                true
            }
            fn wake_beside(&self, waker: &Waker) -> bool {
                *self.0.beside.lock().unwrap() = Some(waker.clone());
                true
            }
            fn beside_waited(&self) {
                self.0.beside_written.swap(false, SeqCst);
            }
            fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
                assert_eq!(timeout_us, 0, "a look");
                self.0.reach();
                if self.0.input.load(SeqCst) > 0 {
                    on.len()
                } else {
                    0
                }
            }
            fn any_ready(&self, _on: &[LinkWait]) -> bool {
                self.0.reach();
                if self.0.input.load(SeqCst) > 0 {
                    return true;
                }
                self.0.reach();
                false
            }
        }

        /// The joined wake is written once until a wait ends, and its mark is lowered after the
        /// wait drained it and before the link is looked at again: a call whose write was left
        /// out, between the drain and the lowering, is found by the read or the ask that follows,
        /// and no park outlasts unread input, for every pair of points of two calls over two
        /// waits. Turned red by a mark lowered after the next ask (a call between the ask and the
        /// lowering is left out, and the park after it is woken by nothing), or by a wake that
        /// writes at every call (no call is ever left out).
        #[test]
        fn a_wake_left_out_before_the_mark_is_lowered_is_never_lost() {
            let mut played = 0;
            let mut left_out = 0;
            for first in 0..=LAST_ROUND_POINT {
                for second in first..=LAST_ROUND_POINT {
                    let rounds = Rounds::new([first, second]);
                    let waits = JoinedWaits::joined(
                        RoundsSystem(Arc::clone(&rounds)),
                        RoundsProgram(Arc::clone(&rounds)),
                    );
                    for _ in 0..2 {
                        let _ = waits.wait_ready(&mut [LinkWait::input(PROGRAM)], 1_000_000);
                        rounds.reach();
                        rounds.input.store(0, SeqCst);
                    }
                    while rounds.pull() {}
                    assert!(
                        !rounds.lost.load(SeqCst),
                        "a park outlasted unread input: calls at {first} and {second}"
                    );
                    if rounds.writes.load(SeqCst) < 2 {
                        left_out += 1;
                    }
                    played += 1;
                }
            }
            assert_eq!(played, 105, "every pair of points");
            assert!(left_out > 0, "a call is left out while the wake is unread");
        }

        fn both() -> Both {
            EitherLinks::both(First, Second)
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
                crate::session_drive::listener_of(|keep| links.listen_on_in(
                    at,
                    "",
                    None,
                    LinkCarrier::Program,
                    keep
                )),
                Ok(EitherListener::Right(_))
            ));
            assert!(matches!(
                crate::session_drive::listener_of(|keep| links.listen_on_in(
                    at,
                    "",
                    None,
                    LinkCarrier::Config,
                    keep
                )),
                Ok(EitherListener::Right(_))
            ));
            assert!(matches!(
                crate::session_drive::listener_of(|keep| links.listen_on_in(
                    at,
                    "",
                    None,
                    LinkCarrier::System,
                    keep
                )),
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
            assert_eq!(
                Both::shape_of::<crate::link_cells::OneTask>(crate::either_links::EitherSide::Both),
                crate::session_drive::LinksShape::of::<_, crate::link_cells::OneTask>(&links),
                "the side's shape is the shape of the links made of both"
            );
            let waits = links.waits();
            assert!(matches!(waits.0, Sides::Both(..)), "both carry links");
            assert!(waits.wait_room(SOCKET, 0), "the system's room");
            assert!(!waits.wait_room(PROGRAM, 0), "the program's room");
        }

        /// A dial of `peer` over `links` stated to ride `carrier`, begun in `begun` and not asked.
        #[cfg(target_has_atomic = "ptr")]
        fn begin_over<L: SessionLinks>(
            links: &L,
            peer: DialPeer<'_>,
            carrier: LinkCarrier,
            begun: &mut crate::dial::Begun<L::Dial>,
            place: &mut dyn BodyPlace<L::Body>,
        ) -> Result<(), wz_session_core::transport_refusal::Refusal> {
            let over = crate::dial::DialOver { carrier };
            crate::dial::begin::<crate::link_cells::OneTask, L>(peer, links, begun, over, place)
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
            let mut place = core::mem::MaybeUninit::uninit();
            let mut on = |carrier| {
                let mut begun = crate::dial::Begun::default();
                begin_over(
                    &links,
                    DialPeer::of(endpoint),
                    carrier,
                    &mut begun,
                    &mut place,
                )
                .map(|()| begun.pending)
            };
            let Ok(mut dial) = on(LinkCarrier::System) else {
                panic!("the system's stack begins its dial");
            };
            assert!(matches!(dial, Some(EitherDial::Left(_))), "under way");
            assert!(
                on(LinkCarrier::Program).is_err(),
                "the program's transport refuses every dial"
            );
            let next = Locator::udp(AT);
            // The program's transport stated, which the dial refused before it does not ride.
            let over = crate::dial::DialOver {
                carrier: LinkCarrier::Program,
            };
            let peer = DialPeer::of(endpoint);
            let begun = links.begin_initiator_as(&mut dial, next, peer, over, &mut place);
            assert_eq!(begun, Ok(()), "the next address is begun on the same stack");
            assert!(matches!(dial, Some(EitherDial::Left(_))), "under way");
            assert!(matches!(
                links.begin_initiator(Locator::udp(AT)),
                Err(LinkOpenError::Refused)
            ));
        }

        /// A host name is read and resolved by the stack its endpoint states: the system's, which
        /// has no resolver, refuses the text and asks none, and the program's asks its own once
        /// and is refused at the address it answered. Turned red by a dial planned or resolved by
        /// the other stack.
        #[cfg(target_has_atomic = "ptr")]
        #[test]
        fn a_host_name_is_resolved_by_the_stack_its_endpoint_states() {
            use wz_session_core::transport_refusal::Refusal;
            let links = both();
            let peer = DialPeer::of("udp/router.example:7447");
            let mut place = core::mem::MaybeUninit::uninit();
            let mut begun = crate::dial::Begun::default();
            assert!(matches!(
                begin_over(&links, peer, LinkCarrier::System, &mut begun, &mut place),
                Err(Refusal::Locator(_))
            ));
            assert_eq!(
                ASKED.get(),
                0,
                "no resolver is asked for the system's stack"
            );
            assert!(matches!(
                begin_over(&links, peer, LinkCarrier::Program, &mut begun, &mut place),
                Err(Refusal::Link(LinkOpenError::Refused))
            ));
            assert_eq!(ASKED.get(), 1, "the program's resolver is asked once");
        }

        /// A listener's host is read and resolved for the stack its endpoint states, as a dial's is.
        /// Turned red by a listener of the system's stack read as the program's would be.
        #[cfg(feature = "listen-host-names")]
        #[test]
        fn a_listeners_host_is_resolved_by_the_stack_its_endpoint_states() {
            use crate::locator_text::{read_listen_target, DialTarget};
            let links = both();
            let text = "tcp/router.example:0";
            assert!(!links.resolves_on(LinkCarrier::System));
            assert!(links.resolves_on(LinkCarrier::Program));
            let Ok(DialTarget::Named(name)) = read_listen_target(text, true) else {
                panic!("a host to listen on: {text}");
            };
            let mut found = [AT; 2];
            assert_eq!(
                links.resolve_on(LinkCarrier::System, &name, &mut found),
                0,
                "the system's stack has no resolver"
            );
            assert_eq!(ASKED.get(), 0);
            assert_eq!(links.resolve_on(LinkCarrier::Program, &name, &mut found), 1);
            assert_eq!(ASKED.get(), 1);
        }
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The closed sessions of a program of one thread whose links' peers are still to be read to their
//! ends, and who reads them.
//!
//! A close reads each peer of its links to its end before it lets the link's stream go, for a
//! stream let go of with input unread resets the connection and takes from the peer what it had not
//! read yet ([`StreamSocket::CLOSE_WITH_UNREAD_RESETS`]). A peer whose session the same thread runs
//! ends its stream only once the program steps that session, which a close that waits keeps it
//! from. So where another session of the program is open the close waits for no peer: its session
//! stands here, its links as the close left them, and each read of another session gives each
//! session here one turn, which reads what came and waits for nothing. The last session of the
//! program to close waits for all that stand here as for its own links, since no session is left
//! for a peer of theirs to be, and an open that finds no memory waits for them before it is refused,
//! since they hold theirs.
//!
//! A session stands here where it lies, in the row its engine has for it since the open, so standing
//! takes no memory and cannot be refused. It takes no count of the engine: its last holder retires
//! the engine's children as ever, so what the program kept past its session finds it gone, and leaves
//! the engine standing ([`wz_own::RetiresFirst::stands_on`]) for the turn that ends its last link,
//! which drops it. A session in memory the program uses again as it drops the session
//! ([`ArenaMemory::goes_back_at_the_drop`]) cannot outlast that holder, which waits for its peers as
//! its close would have with no other session open.
//!
//! [`StreamSocket::CLOSE_WITH_UNREAD_RESETS`]:
//!     wz_runtime_coop::stream_link::StreamSocket::CLOSE_WITH_UNREAD_RESETS
//! [`ArenaMemory::goes_back_at_the_drop`]: crate::arena::ArenaMemory::goes_back_at_the_drop

use core::cell::UnsafeCell;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_platform::sync::Lock;
use wz_runtime_coop::kept::Shared;
use wz_runtime_coop::session_drive::{CloseClock, READ_OUT_TICK_US};

use super::{ClockSource, CoopLinks, EngineCallbacks, Session};

/// What a session standing here is asked, by a reader that does not know its engine's type.
enum Ask {
    /// One turn of each of its links, the waits made for them so far given: whether one still
    /// reads its peer.
    Turn { waited_us: u64, waits: bool },
    /// Its last link ended after its last holder let go: the engine goes.
    End,
}

/// How a session standing here answers an [`Ask`] (`answer` of its engine's type).
type Answer = unsafe fn(NonNull<()>, Ask) -> bool;

/// A session's row among those that stand, kept in its engine.
pub(super) struct ReadingOut {
    engine: NonNull<()>,
    answer: Answer,
    row: UnsafeCell<Row>,
}

/// The words of a [`ReadingOut`], read and written under the sessions' lock.
#[derive(Clone, Copy)]
struct Row {
    next: Option<NonNull<ReadingOut>>,
    /// Whether the session is counted among the open ones (`List::open`).
    open: bool,
    /// Whether the session stands, from its close to the turn that found its last link ended.
    stands: bool,
    /// Whether its last holder let go while it stood, so the turn that ends it drops the engine.
    let_go: bool,
    /// The reading of its clock its links' dues count from.
    from_us: u64,
}

// SAFETY: the engine and the way it answers are written once, before the engine is shared; the row
// is read and written with the sessions' lock held alone (`Sessions`).
unsafe impl Sync for ReadingOut {}
// SAFETY: as `Sync`; the engine it names is sent between threads as its session is.
unsafe impl Send for ReadingOut {}

/// The sessions of the program: how many are open, and those that stand, the first to close first.
struct Sessions {
    /// How many stand, for a read that finds none.
    standing: AtomicUsize,
    list: Lock<List>,
}

struct List {
    open: usize,
    first: Option<NonNull<ReadingOut>>,
}

// SAFETY: the list names rows of engines that stand while they are listed, each reached under the
// lock the list is kept behind.
unsafe impl Send for List {}

impl Sessions {
    const fn new() -> Self {
        Self {
            standing: AtomicUsize::new(0),
            list: Lock::new(List {
                open: 0,
                first: None,
            }),
        }
    }
}

/// The program's sessions. A library of one thread is called from one thread at a time, so these
/// are the process's; a host with `std` may run a program on each thread, as its tests do, and keeps
/// each thread's apart.
#[cfg(not(feature = "std"))]
static SESSIONS: Sessions = Sessions::new();

#[cfg(feature = "std")]
std::thread_local! {
    static SESSIONS: Sessions = const { Sessions::new() };
}

fn sessions<R>(f: impl FnOnce(&Sessions) -> R) -> R {
    #[cfg(not(feature = "std"))]
    {
        f(&SESSIONS)
    }
    #[cfg(feature = "std")]
    {
        SESSIONS.with(f)
    }
}

/// Whether a session stands: one load, which every read asks.
#[inline]
pub(super) fn any() -> bool {
    sessions(|all| all.standing.load(Ordering::Relaxed) > 0)
}

/// Give each session that stands one turn, with no wait, or with `waited_us` the time a reader that
/// waits for them waited so far, a tick waited for the peers of each: whether one still stands.
#[cold]
#[inline(never)]
pub(super) fn turn_each(waited_us: Option<u64>) -> bool {
    let mut left = sessions(|all| all.standing.load(Ordering::Relaxed));
    while left > 0 {
        left = left.saturating_sub(1);
        let Some(first) = sessions(|all| {
            all.list.with(|list| {
                let first = list.first?;
                // SAFETY: a listed row lies in an engine that stands, its words read under the lock.
                list.first = unsafe { (*first.as_ref().row.get()).next.take() };
                Some(first)
            })
        }) else {
            break;
        };
        // SAFETY: the row's engine stands until the turn below finds its last link ended.
        let (engine, answer) = unsafe { (first.as_ref().engine, first.as_ref().answer) };
        let ask = Ask::Turn {
            waited_us: waited_us.unwrap_or(0),
            waits: waited_us.is_some(),
        };
        // SAFETY: `answer` is the one of this engine's type (`ReadingOut::init_at`), which stands.
        let reads = unsafe { answer(engine, ask) };
        let ends = sessions(|all| {
            all.list.with(|list| {
                if reads {
                    list.put_last(first);
                    return false;
                }
                all.standing.fetch_sub(1, Ordering::Relaxed);
                // SAFETY: as above.
                let row = unsafe { &mut *first.as_ref().row.get() };
                row.stands = false;
                row.let_go
            })
        });
        if ends {
            // SAFETY: the engine's last holder let go while it stood, its children retired, and
            // nothing names its row any more: it ends once, here.
            unsafe { answer(engine, Ask::End) };
        }
    }
    any()
}

/// Wait until no session stands, each for no longer than its close gave its peers: whether one did.
#[cold]
#[inline(never)]
pub(crate) fn wait_for_all() -> bool {
    if !any() {
        return false;
    }
    let mut clock = CloseClock::default();
    while turn_each(Some(clock.now_us())) {
        clock.waited(READ_OUT_TICK_US);
    }
    true
}

impl List {
    /// Put the row `at` behind the others.
    fn put_last(&mut self, at: NonNull<ReadingOut>) {
        let mut place = &mut self.first;
        while let Some(row) = *place {
            // SAFETY: a listed row lies in an engine that stands, its words reached under the lock,
            // which the list is lent under.
            place = unsafe { &mut (*row.as_ref().row.get()).next };
        }
        *place = Some(at);
    }
}

impl ReadingOut {
    /// Write the row of the engine at `engine`, which does not stand, at `at`.
    ///
    /// # Safety
    /// `at` is the row's place in the engine at `engine`, valid for writes, and `engine` is where the
    /// `Shared` the open places lays the engine.
    pub(super) unsafe fn init_at<L, C, Abi>(at: NonNull<Self>, engine: NonNull<Session<L, C, Abi>>)
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    {
        // SAFETY: the caller's.
        unsafe {
            at.as_ptr().write(Self {
                engine: engine.cast(),
                answer: answer::<L, C, Abi>,
                row: UnsafeCell::new(Row {
                    next: None,
                    open: false,
                    stands: false,
                    let_go: false,
                    from_us: 0,
                }),
            });
        }
    }

    /// Count the session among the open ones, or, from its close on, no more.
    pub(super) fn set_open(&self, open: bool) {
        sessions(|all| {
            all.list.with(|list| {
                // SAFETY: the row is read and written under the lock alone.
                let counted = unsafe { &mut (*self.row.get()).open };
                if core::mem::replace(counted, open) != open {
                    list.open = if open {
                        list.open.saturating_add(1)
                    } else {
                        list.open.saturating_sub(1)
                    };
                }
            });
        });
    }

    /// Whether another session of the program is open.
    pub(super) fn another_is_open(&self) -> bool {
        // SAFETY: the row is read and written under the lock alone.
        let counted = |list: &mut List| list.open > usize::from(unsafe { (*self.row.get()).open });
        sessions(|all| all.list.with(counted))
    }

    /// The session stands from here on, its links' dues counted from `from_us`; one that stands
    /// already does so from when it did.
    pub(super) fn stand(&self, from_us: u64) {
        sessions(|all| {
            all.list.with(|list| {
                // SAFETY: the row is read and written under the lock alone.
                let row = unsafe { &mut *self.row.get() };
                if row.stands {
                    return;
                }
                row.stands = true;
                row.from_us = from_us;
                list.put_last(NonNull::from(self));
                all.standing.fetch_add(1, Ordering::Relaxed);
            });
        });
    }

    /// Wait until the session stands no more, for no longer than its close gave its peers.
    pub(super) fn wait(&self) {
        let mut clock = CloseClock::default();
        while self.stands() {
            turn_each(Some(clock.now_us()));
            clock.waited(READ_OUT_TICK_US);
        }
    }

    /// Whether the session stands.
    fn stands(&self) -> bool {
        // SAFETY: the row is read and written under the lock alone.
        sessions(|all| all.list.with(|_| unsafe { (*self.row.get()).stands }))
    }

    /// The session's last holder let go: whether it stands, and so its engine does until the turn
    /// that ends it.
    pub(super) fn let_go(&self) -> bool {
        sessions(|all| {
            all.list.with(|_| {
                // SAFETY: the row is read and written under the lock alone.
                let row = unsafe { &mut *self.row.get() };
                row.let_go = true;
                row.stands
            })
        })
    }

    /// The reading of the session's clock its links' dues count from.
    fn since_us(&self) -> u64 {
        // SAFETY: the row is read and written under the lock alone.
        sessions(|all| all.list.with(|_| unsafe { (*self.row.get()).from_us }))
    }
}

/// The answer of a session whose engine is a `Session<L, C, Abi>`.
///
/// # Safety
/// `engine` is where the `Shared` the open placed lays such an engine, which stands; for
/// [`Ask::End`], its last holder let go, its children are retired, and it ends once.
unsafe fn answer<L, C, Abi>(engine: NonNull<()>, ask: Ask) -> bool
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    let engine = engine.cast::<Session<L, C, Abi>>();
    match ask {
        Ask::Turn { waited_us, waits } => {
            // SAFETY: the caller's.
            let session = unsafe { engine.as_ref() };
            // The clock's reading, or the waits where it stood still for them, as a time base the
            // program moves does (`CloseClock`).
            let since_us = session.us_since(session.reading_out.since_us());
            session.read_out_round(since_us.max(waited_us), waits).1
        }
        Ask::End => {
            // SAFETY: the caller's.
            unsafe { Shared::end_stood(engine) };
            false
        }
    }
}

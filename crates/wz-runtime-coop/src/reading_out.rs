// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The closed sessions of a program of one thread whose links' peers are still to be read to their
//! ends, and who reads them.
//!
//! A close reads each peer of its links to its end before it lets the link's stream go, for a
//! stream let go of with input unread resets the connection and takes from the peer what it had not
//! read yet (`stream_link::StreamSocket::CLOSE_WITH_UNREAD_RESETS`). A peer whose session the same
//! thread runs ends its stream only once the program steps that session, which a close that waits
//! keeps it from. So where another session of the program is open the close waits for no peer: its
//! session stands here ([`ReadingOut::stand`]), its links as the close left them, and each read of
//! another session gives each session here one turn ([`turn_each`]), which reads what came and waits
//! for nothing. The last session of the program to close waits for all that stand here as for its own
//! links ([`wait_for_all`]), since no session is left for a peer of theirs to be, and an open that
//! finds no memory waits for them before it is refused, since they hold theirs.
//!
//! Such a peer makes no room for a link either: a link the close found full to an open session of
//! the thread ([`ReadingOut::is_open_beside`]) is not waited for, and its session stands with what
//! the link still owes, which its turns write as the peer's steps make room.
//!
//! A session stands here where it lies, in the row it holds for it since the open, so standing takes
//! no memory and cannot be refused. It takes no count of the session: its last holder retires the
//! session's children as ever, so what the program kept past its session finds it gone, and leaves
//! the session standing ([`RetiresFirst::stands_on`]) for the turn that ends its last link, which
//! drops it. A session in memory the program uses again as it drops the session cannot outlast that
//! holder, which waits for its peers ([`ReadingOut::wait`]) as its close would have with no other
//! session open.
//!
//! The rows are read and written inside the runtime's critical section ([`crate::cs`]). A build that
//! has none, its cells reached by one context at a time, is a library entered by one thread at a
//! time, whose sessions are the process's; a host with `std` may run a program on each thread, as its
//! tests do, and keeps each thread's apart. The open sessions alone are the process's there too, each
//! with the thread that opened it ([`with_open`]): a program may close a session on a thread other
//! than the one that opened it, which may have ended.

use core::cell::Cell;
use core::ptr::NonNull;

use wz_own::RetiresFirst;

use crate::cs::{self, CriticalSection, Mutex};
use crate::kept::Shared;
use crate::session_drive::{CloseClock, READ_OUT_TICK_US};

/// A session that may stand here once it closed, held by a [`Shared`] whose last holder retires its
/// children first.
pub trait ReadsOut: RetiresFirst + 'static {
    /// One turn of each of its links, at the time its row reads ([`ReadingOut::now_us`]): whether one
    /// still reads its peer. With `waits` the turn waits a tick for a peer's input, and without it
    /// for nothing. It ends no session and opens none.
    fn read_out(&self, waits: bool) -> bool;

    /// Whether `node` is the session's own zid, which its open wrote and nothing changes. Asked of
    /// an open session on whatever thread, so it reads that alone.
    fn is_node(&self, node: &[u8]) -> bool;
}

/// What a session standing here is asked, by a reader that does not know its type.
enum Ask<'a> {
    /// [`ReadsOut::read_out`].
    Turn { waits: bool },
    /// [`ReadsOut::is_node`].
    Node(&'a [u8]),
    /// Its last link ended after its last holder let go: the session goes.
    End,
}

/// How a session standing here answers an [`Ask`] ([`answer`] of its type).
type Answer = unsafe fn(NonNull<()>, Ask<'_>) -> bool;

/// A session's row among those that stand, kept in the session.
pub struct ReadingOut {
    session: NonNull<()>,
    answer: Answer,
    row: Mutex<Cell<Row>>,
}

/// The words of a [`ReadingOut`].
#[derive(Clone, Copy)]
struct Row {
    /// The one behind it among the open ones, and then among those that stand.
    next: Option<NonNull<ReadingOut>>,
    /// Whether the session is among the open ones ([`with_open`]), where nothing but that reads or
    /// writes its row.
    open: bool,
    /// Whether the session stands, from its close to the turn that found its last link ended.
    stands: bool,
    /// Whether its last holder let go while it stood, so the turn that ends it drops the session.
    let_go: bool,
    /// The thread that opened the session, which [`any_open`] tells its own sessions by.
    opened_on: Thread,
    /// The clock its links' dues are read on, from when it stood.
    clock: CloseClock,
}

// SAFETY: the row it names lies in a session that stands while it is listed, and is reached inside
// the critical section alone.
unsafe impl Send for Row {}
// SAFETY: the session and the way it answers are written once, before the session is shared.
unsafe impl Sync for ReadingOut {}
// SAFETY: as `Sync`; the session it names is sent between threads as its holders are.
unsafe impl Send for ReadingOut {}

/// The sessions of the program that stand: how many, and those, the first to close first.
#[derive(Clone, Copy)]
struct List {
    standing: usize,
    first: Option<NonNull<ReadingOut>>,
}

// SAFETY: as `Row`'s.
unsafe impl Send for List {}

type Sessions = Mutex<Cell<List>>;

const fn none_yet() -> Sessions {
    Mutex::new(Cell::new(List {
        standing: 0,
        first: None,
    }))
}

#[cfg(not(any(feature = "std", test)))]
static SESSIONS: Sessions = none_yet();

#[cfg(any(feature = "std", test))]
extern crate std;

#[cfg(any(feature = "std", test))]
std::thread_local! {
    static SESSIONS: Sessions = const { none_yet() };
}

/// Run `f` on the program's sessions inside a critical section.
fn with<R>(f: impl FnOnce(CriticalSection<'_>, &Cell<List>) -> R) -> R {
    #[cfg(not(any(feature = "std", test)))]
    {
        cs::with(|cs| f(cs, SESSIONS.borrow(cs)))
    }
    #[cfg(any(feature = "std", test))]
    {
        SESSIONS.with(|sessions| cs::with(|cs| f(cs, sessions.borrow(cs))))
    }
}

/// The last session opened of those open, which names the rest.
#[derive(Clone, Copy)]
struct Open(Option<NonNull<ReadingOut>>);

// SAFETY: as `Row`'s, its sessions open.
unsafe impl Send for Open {}

static OPEN: Mutex<Cell<Open>> = Mutex::new(Cell::new(Open(None)));

/// Run `f` on the program's open sessions. Where a host runs a program on each thread they are under
/// a lock of its own, since the critical section of such a build may be none.
fn with_open<R>(f: impl FnOnce(CriticalSection<'_>, &Cell<Open>) -> R) -> R {
    #[cfg(any(feature = "std", test))]
    let _held = {
        static HELD: wz_host_sync::RawLock = wz_host_sync::RawLock::new();

        struct Held;

        impl Drop for Held {
            fn drop(&mut self) {
                // SAFETY: this thread took it below, where this was made.
                unsafe { HELD.unlock() };
            }
        }

        HELD.lock();
        Held
    };
    cs::with(|cs| f(cs, OPEN.borrow(cs)))
}

/// A thread of the program, told apart from every other that runs by where its own list lies; no
/// word of it where a program enters the library by one thread at a time.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Thread(#[cfg(any(feature = "std", test))] usize);

/// The calling thread.
fn here() -> Thread {
    Thread(
        #[cfg(any(feature = "std", test))]
        SESSIONS.with(|sessions| core::ptr::from_ref(sessions).addr()),
    )
}

/// Whether `which` holds of a session the calling thread opened and none closed.
fn any_open(which: impl Fn(&ReadingOut) -> bool) -> bool {
    let here = here();
    with_open(|cs, open| {
        let mut next = open.get().0;
        while let Some(at) = next {
            // SAFETY: an open session closes, which takes its row off the chain, before it goes.
            let row = unsafe { at.as_ref() };
            let words = row.row.borrow(cs).get();
            if words.opened_on == here && which(row) {
                return true;
            }
            next = words.next;
        }
        false
    })
}

/// Whether a session stands, which every read asks.
#[inline]
pub fn any() -> bool {
    with(|_, list| list.get().first.is_some())
}

/// Give each session that stands one turn, with no wait, or, where `waits`, a tick waited for the
/// peers of each: whether one still stands.
#[cold]
#[inline(never)]
pub fn turn_each(waits: bool) -> bool {
    let left = with(|_, list| list.get().standing);
    for _ in 0..left {
        let Some(first) = with(|cs, list| {
            let mut all = list.get();
            let first = all.first?;
            // SAFETY: a listed row lies in a session that stands.
            let row = unsafe { first.as_ref() }.row.borrow(cs);
            let mut words = row.get();
            all.first = words.next.take();
            row.set(words);
            list.set(all);
            Some(first)
        }) else {
            break;
        };
        // SAFETY: the row's session stands until the turn below finds its last link ended.
        let (session, answer) = unsafe { (first.as_ref().session, first.as_ref().answer) };
        // SAFETY: `answer` is the one of this session's type (`ReadingOut::init_at`), which stands.
        let reads = unsafe { answer(session, Ask::Turn { waits }) };
        let ends = with(|cs, list| {
            // SAFETY: as above.
            let row = unsafe { first.as_ref() }.row.borrow(cs);
            let mut words = row.get();
            if reads {
                if waits {
                    words.clock.waited(READ_OUT_TICK_US);
                    row.set(words);
                }
                put_last(cs, list, first);
                return false;
            }
            let mut all = list.get();
            all.standing = all.standing.saturating_sub(1);
            list.set(all);
            words.stands = false;
            row.set(words);
            words.let_go
        });
        if ends {
            // SAFETY: the session's last holder let go while it stood, its children retired, and
            // nothing names its row any more: it ends once, here.
            unsafe { answer(session, Ask::End) };
        }
    }
    any()
}

/// Wait until no session stands, each for no longer than its close gave its peers: whether one did.
#[cold]
#[inline(never)]
pub fn wait_for_all() -> bool {
    if !any() {
        return false;
    }
    wait_while(any);
    true
}

/// Give the sessions that stand turns that wait, while `more`.
fn wait_while(more: impl Fn() -> bool) {
    while more() {
        turn_each(true);
    }
}

/// Put the row `at`, which is not listed, behind the others.
fn put_last(cs: CriticalSection<'_>, list: &Cell<List>, at: NonNull<ReadingOut>) {
    let mut all = list.get();
    let Some(mut last) = all.first else {
        all.first = Some(at);
        list.set(all);
        return;
    };
    loop {
        // SAFETY: a listed row lies in a session that stands.
        let row = unsafe { last.as_ref() }.row.borrow(cs);
        let mut words = row.get();
        match words.next {
            Some(next) => last = next,
            None => {
                words.next = Some(at);
                row.set(words);
                return;
            }
        }
    }
}

impl ReadingOut {
    /// Write the row of the session at `session`, which does not stand, at `at`.
    ///
    /// # Safety
    /// `at` is the row's place in the session at `session`, valid for writes, and `session` is where
    /// the [`Shared`] the open places lays the session (`SharedClaim::value` of a claim that retires
    /// children first), which is dropped by that count alone.
    pub unsafe fn init_at<T: ReadsOut>(at: NonNull<Self>, session: NonNull<T>) {
        // SAFETY: the caller's.
        unsafe {
            at.as_ptr().write(Self {
                session: session.cast(),
                answer: answer::<T>,
                row: Mutex::new(Cell::new(Row {
                    next: None,
                    open: false,
                    stands: false,
                    let_go: false,
                    opened_on: here(),
                    clock: CloseClock::begun_at(0),
                })),
            });
        }
    }

    /// The row's words, as `change` leaves them.
    fn change<R>(&self, change: impl FnOnce(&mut Row) -> R) -> R {
        cs::with(|cs| {
            let row = self.row.borrow(cs);
            let mut words = row.get();
            let answer = change(&mut words);
            row.set(words);
            answer
        })
    }

    /// The session is among the open ones from here on, as one of the calling thread, or, from its
    /// close on, no more, whichever thread closes it.
    pub fn set_open(&self, open: bool) {
        let here = here();
        with_open(|cs, all| {
            let own = self.row.borrow(cs);
            let mut words = own.get();
            if words.open == open {
                return;
            }
            words.open = open;
            if open {
                words.opened_on = here;
                words.next = all.replace(Open(Some(NonNull::from(self)))).0;
                own.set(words);
                return;
            }
            let after = words.next.take();
            own.set(words);
            let at = NonNull::from(self);
            let Some(mut before) = all.get().0 else {
                return;
            };
            if before == at {
                all.set(Open(after));
                return;
            }
            loop {
                // SAFETY: as in `any_open`.
                let row = unsafe { before.as_ref() }.row.borrow(cs);
                let mut words = row.get();
                match words.next {
                    Some(next) if next == at => {
                        words.next = after;
                        row.set(words);
                        return;
                    }
                    Some(next) => before = next,
                    None => return,
                }
            }
        });
    }

    /// Whether another session of the program is open.
    pub fn another_is_open(&self) -> bool {
        any_open(|open| !core::ptr::eq(open, self))
    }

    /// Whether `node` is another session of the program that is open: one that reads what it is sent
    /// only as the program steps it.
    pub fn is_open_beside(&self, node: &[u8]) -> bool {
        any_open(|open| {
            // SAFETY: `answer` is the one of the session's type (`Self::init_at`), which is open.
            !core::ptr::eq(open, self) && unsafe { (open.answer)(open.session, Ask::Node(node)) }
        })
    }

    /// The session stands from here on, its links' dues counted from `clock_us`, its clock's reading;
    /// one that stands already does so from when it did.
    pub fn stand(&self, clock_us: u64) {
        let stood = self.change(|row| {
            if !row.stands {
                row.clock = CloseClock::begun_at(clock_us);
            }
            core::mem::replace(&mut row.stands, true)
        });
        if stood {
            return;
        }
        with(|cs, list| {
            let mut all = list.get();
            all.standing = all.standing.saturating_add(1);
            list.set(all);
            put_last(cs, list, NonNull::from(self));
        });
    }

    /// Wait until the session stands no more, for no longer than its close gave its peers.
    pub fn wait(&self) {
        wait_while(|| self.change(|row| row.stands));
    }

    /// The session's last holder let go: whether it stands, and so goes on doing so until the turn
    /// that ends it. What [`RetiresFirst::stands_on`] of the session answers.
    pub fn let_go(&self) -> bool {
        self.change(|row| {
            row.let_go = true;
            row.stands
        })
    }

    /// How long the session stands ([`CloseClock::at`]) as its clock reads `clock_us`.
    pub fn now_us(&self, clock_us: u64) -> u64 {
        self.change(|row| row.clock.at(clock_us))
    }
}

/// The answer of a session of the type `T`.
///
/// # Safety
/// `session` is where the [`Shared`] its open placed lays such a session, which stands, or, for
/// [`Ask::Node`], is open; for [`Ask::End`], its last holder let go, its children are retired, and it
/// ends once.
unsafe fn answer<T: ReadsOut>(session: NonNull<()>, ask: Ask<'_>) -> bool {
    let session = session.cast::<T>();
    match ask {
        // SAFETY: the caller's.
        Ask::Turn { waits } => unsafe { session.as_ref() }.read_out(waits),
        // SAFETY: the caller's.
        Ask::Node(node) => unsafe { session.as_ref() }.is_node(node),
        Ask::End => {
            // SAFETY: the caller's.
            unsafe { Shared::end_stood(session) };
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::boxed::Box;
    use alloc::rc::Rc;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::cell::RefCell;
    use core::mem::MaybeUninit;
    use core::ptr::addr_of_mut;

    use super::*;
    use crate::kept::{Kept, KeptHold, SharedClaim, SharedPlace};

    /// What happened, in order: each turn of a session with the time it read and whether it waits,
    /// and its end.
    #[derive(Debug, PartialEq)]
    enum Did {
        Turn(u8, u64, bool),
        Ended(u8),
    }

    /// A session of the tests: its number, how many turns its peer still takes, its clock, how far a
    /// wait of its turn moves that, and what it did.
    struct Closing {
        nth: u8,
        turns: Cell<u32>,
        clock_us: Cell<u64>,
        wait_us: Cell<u64>,
        did: Rc<RefCell<Vec<Did>>>,
        reading_out: ReadingOut,
    }

    impl RetiresFirst for Closing {
        fn retire_children(&self) {}

        fn stands_on(&self) -> bool {
            self.reading_out.let_go()
        }
    }

    impl ReadsOut for Closing {
        fn read_out(&self, waits: bool) -> bool {
            let now_us = self.reading_out.now_us(self.clock_us.get());
            self.did
                .borrow_mut()
                .push(Did::Turn(self.nth, now_us, waits));
            if waits {
                self.clock_us.set(self.clock_us.get() + self.wait_us.get());
            }
            self.turns.set(self.turns.get().saturating_sub(1));
            self.turns.get() > 0
        }

        fn is_node(&self, node: &[u8]) -> bool {
            node == [self.nth]
        }
    }

    impl Drop for Closing {
        fn drop(&mut self) {
            self.did.borrow_mut().push(Did::Ended(self.nth));
        }
    }

    unsafe fn kept_on(_kept: NonNull<Kept>) {}

    /// The memory a session of a test lies in, given back as this drops, and its own hold of it.
    struct Room {
        place: NonNull<SharedPlace<Closing>>,
        kept: NonNull<Kept>,
        hold: Option<KeptHold>,
    }

    impl Room {
        fn new() -> Self {
            let kept = NonNull::from(Box::leak(Box::new(Kept::new(kept_on))));
            Self {
                place: NonNull::from(Box::leak(Box::new(
                    MaybeUninit::<SharedPlace<Closing>>::zeroed(),
                )))
                .cast(),
                kept,
                // SAFETY: the count of one holder made just above, handed over once; its last runs
                // on the test's thread.
                hold: Some(unsafe { KeptHold::of(kept) }),
            }
        }

        /// The session `nth`, open, whose peer takes `turns` turns to end.
        fn open(&self, nth: u8, turns: u32, did: &Rc<RefCell<Vec<Did>>>) -> Shared<Closing> {
            let hold = self.hold.as_ref().expect("the room is held");
            // SAFETY: the place is a `SharedPlace` of the value's type, used by nothing else, and
            // its memory stands until the room drops, after every holder.
            let claim =
                unsafe { SharedClaim::<Closing>::in_place_retiring_first(self.place, hold) };
            let at = claim.value().as_ptr();
            // SAFETY: the claim's place, each field written once before it is read, the row last
            // with the place it lies in.
            let session = unsafe {
                addr_of_mut!((*at).nth).write(nth);
                addr_of_mut!((*at).turns).write(Cell::new(turns));
                addr_of_mut!((*at).clock_us).write(Cell::new(0));
                addr_of_mut!((*at).wait_us).write(Cell::new(0));
                addr_of_mut!((*at).did).write(Rc::clone(did));
                ReadingOut::init_at(
                    NonNull::new_unchecked(addr_of_mut!((*at).reading_out)),
                    claim.value(),
                );
                claim.written()
            };
            session.reading_out.set_open(true);
            session
        }

        /// How many holds the room's memory has beside the room's own.
        fn held(&self) -> usize {
            // SAFETY: the count stands until the room drops.
            unsafe { self.kept.as_ref() }.holders() - 1
        }
    }

    impl Drop for Room {
        fn drop(&mut self) {
            assert_eq!(self.held(), 0, "a session outlasts its room");
            drop(self.hold.take());
            // SAFETY: both boxes were leaked by `new`, nothing holds either any more, and each is
            // taken back once, here.
            unsafe {
                drop(Box::from_raw(
                    self.place
                        .as_ptr()
                        .cast::<MaybeUninit<SharedPlace<Closing>>>(),
                ));
                drop(Box::from_raw(self.kept.as_ptr()));
            }
        }
    }

    /// A close of `session`, which stands where another is open: whether it did.
    fn closed(session: &Shared<Closing>) -> bool {
        session.reading_out.set_open(false);
        let beside = session.reading_out.another_is_open();
        if beside {
            session.reading_out.stand(0);
        }
        beside
    }

    /// Sessions that stand are given one turn each a round, the first to close first, without a
    /// wait; one whose holder let go is dropped by the turn that ends it, one still held is not, and
    /// none is turned again after. Turned red by a round that gives a session two turns or passes
    /// one over, by a turn that ends a session with no holder and leaves it in its memory, and by one
    /// that drops a session still held.
    #[test]
    fn those_that_stand_are_turned_in_order_and_end_with_their_last_link() {
        let rooms = [Room::new(), Room::new(), Room::new()];
        let did = Rc::new(RefCell::new(Vec::new()));
        let open = rooms[0].open(0, 0, &did);
        let (one, two) = (rooms[1].open(1, 1, &did), rooms[2].open(2, 2, &did));
        assert!(!any(), "CONTROL: none stands");
        assert!(closed(&two) && closed(&one), "another session is open");
        drop(two);
        assert_eq!(rooms[2].held(), 1, "it stands past its last holder");
        assert!(turn_each(false), "one still reads its peer");
        assert!(!turn_each(false), "none does");
        assert_eq!(
            did.take(),
            vec![
                Did::Turn(2, 0, false),
                Did::Turn(1, 0, false),
                Did::Turn(2, 0, false),
                Did::Ended(2),
            ]
        );
        assert_eq!((rooms[1].held(), rooms[2].held()), (1, 0));
        assert!(!turn_each(false));
        drop(one);
        assert_eq!(did.take(), vec![Did::Ended(1)], "ended by its last holder");
        assert!(!closed(&open), "no other is open");
        assert!(!wait_for_all(), "none stood");
    }

    /// The wait for all that stand gives them turns that wait, their waits counted where their clock
    /// stands still, until none is left; a session counted open twice, or closed twice, counts once.
    /// Turned red by a wait whose turns are counted no time, which a due would never come of, and by a
    /// count of the open sessions that a second close takes down again.
    #[test]
    fn the_last_to_close_waits_for_those_that_stand() {
        let rooms = [Room::new(), Room::new()];
        let did = Rc::new(RefCell::new(Vec::new()));
        let last = rooms[0].open(0, 0, &did);
        let first = rooms[1].open(1, 3, &did);
        first.reading_out.set_open(true);
        assert!(closed(&first) && closed(&first), "the last is open yet");
        drop(first);
        assert!(!closed(&last), "no other is open");
        assert!(wait_for_all(), "one stood");
        assert_eq!(
            did.take(),
            vec![
                Did::Turn(1, 0, true),
                Did::Turn(1, READ_OUT_TICK_US, true),
                Did::Turn(1, 2 * READ_OUT_TICK_US, true),
                Did::Ended(1),
            ]
        );
    }

    /// Each session that stands is read on its own clock: a wait what its peer sends ends early takes
    /// what that clock says it took, and beside it one whose clock stands still counts its waits.
    /// Turned red by a wait counted whole whatever the clock says, or by one count for both.
    #[test]
    fn a_wait_the_peer_ended_takes_what_its_sessions_clock_says() {
        let rooms = [Room::new(), Room::new(), Room::new()];
        let did = Rc::new(RefCell::new(Vec::new()));
        let last = rooms[0].open(0, 0, &did);
        let (moves, still) = (rooms[1].open(1, 3, &did), rooms[2].open(2, 3, &did));
        moves.wait_us.set(100);
        assert!(closed(&moves) && closed(&still), "the last is open yet");
        assert!(!closed(&last), "no other is open");
        assert!(wait_for_all(), "both stood");
        assert_eq!(
            did.take(),
            vec![
                Did::Turn(1, 0, true),
                Did::Turn(2, 0, true),
                Did::Turn(1, 100, true),
                Did::Turn(2, READ_OUT_TICK_US, true),
                Did::Turn(1, 200, true),
                Did::Turn(2, 2 * READ_OUT_TICK_US, true),
            ]
        );
    }

    /// A session is found beside another by its node while it is open: not by the session itself, nor
    /// once closed, whichever of three closes and in whatever order. Turned red by a close that takes
    /// off the chain more or less than its own row, and by a look that finds the asker.
    #[test]
    fn an_open_session_is_found_by_its_node_until_it_closes() {
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let rooms = [Room::new(), Room::new(), Room::new()];
            let did = Rc::new(RefCell::new(Vec::new()));
            let held = [0u8, 1, 2].map(|nth| rooms[usize::from(nth)].open(nth, 0, &did));
            let mut open = vec![0u8, 1, 2];
            for closes in order {
                for asker in 0..3u8 {
                    let row = &held[usize::from(asker)].reading_out;
                    for node in 0..4u8 {
                        assert_eq!(
                            row.is_open_beside(&[node]),
                            node != asker && open.contains(&node),
                            "{order:?}: {asker} asks for {node} of {open:?}"
                        );
                    }
                    assert_eq!(row.another_is_open(), open.iter().any(|nth| *nth != asker));
                }
                held[usize::from(closes)].reading_out.set_open(false);
                open.retain(|nth| *nth != closes);
            }
            assert!(held.iter().all(|one| !one.reading_out.another_is_open()));
        }
    }

    /// A session waited for before its last holder lets go stands no more, so that holder ends it.
    /// Turned red by a wait that leaves the row standing.
    #[test]
    fn a_session_waited_for_ends_with_its_last_holder() {
        let rooms = [Room::new(), Room::new()];
        let did = Rc::new(RefCell::new(Vec::new()));
        let open = rooms[0].open(0, 0, &did);
        let first = rooms[1].open(1, 2, &did);
        first.reading_out.set_open(false);
        first.reading_out.stand(7);
        first.reading_out.stand(9);
        assert_eq!(first.reading_out.now_us(9), 2, "from when it first stood");
        first.reading_out.wait();
        assert!(!any());
        drop(first);
        assert_eq!(rooms[1].held(), 0, "its memory is given back");
        assert_eq!(did.take().last(), Some(&Did::Ended(1)));
        assert!(!closed(&open));
    }

    /// The sessions of two threads, run by the model checker.
    #[cfg(feature = "model")]
    mod searches {
        use wz_host_sync::model::{check, scope};

        use super::*;

        /// A value handed to the thread of a run, or back.
        struct Moved<T>(T);
        // SAFETY: the thread that is handed the room and hands the session back ends before the
        // other goes on, so neither is ever used by two at once.
        unsafe impl<T> Send for Moved<T> {}

        /// A session is another's peer beside it on the thread that opened both alone, and a thread
        /// that closes one another thread opened, which ended since, leaves its own as they were.
        /// Turned red by open sessions kept in the list of the thread that opened them, which is
        /// gone, and by a look that takes one of another thread for one of its own.
        #[test]
        fn a_session_opened_on_another_thread_is_none_beside_and_closes_here() {
            check(|| {
                let rooms = [Room::new(), Room::new()];
                let did = Rc::new(RefCell::new(Vec::new()));
                let own = rooms[0].open(0, 0, &did);
                let there = Moved((&rooms[1], Rc::clone(&did)));
                let other = scope(|threads| {
                    threads
                        .spawn(move || {
                            let there = there;
                            let (room, did) = &there.0;
                            Moved(room.open(1, 0, did))
                        })
                        .join()
                });
                assert!(!own.reading_out.is_open_beside(&[1]));
                assert!(!own.reading_out.another_is_open());
                assert!(
                    other.0.reading_out.is_open_beside(&[0]),
                    "CONTROL: one of this thread"
                );
                other.0.reading_out.set_open(false);
                drop(other);
                assert_eq!(rooms[1].held(), 0, "its memory is given back");
                let beside = rooms[1].open(2, 0, &did);
                assert!(own.reading_out.is_open_beside(&[2]));
                beside.reading_out.set_open(false);
                own.reading_out.set_open(false);
            });
        }
    }
}

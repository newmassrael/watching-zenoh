// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces a read team's threads watch themselves (`read-team`): a thread of the team that
//! stepped a quiet face while another read sat in the reader's seat keeps the face lent to it and
//! waits on that face's input alone, then steps it again, as upstream's receive task of one link
//! waits on that link alone on a runtime of two threads
//! (`commons/zenoh-runtime/src/lib.rs` @ `#[param(worker_threads = 2)]`). The read in the seat
//! waits on the ports, the session's own entry and the faces nobody watches, so a message to a
//! watched face costs one wait, the watcher's, and wakes no other thread.
//!
//! Each thread of the team has a wake of its own, made by the session's stack as the session's
//! wake is (`LinkWaits::wake`): the session's wake is the seat's, which one wait finding it ready
//! makes quiet again, so two threads polling it could each take what the other was to find. A
//! watcher's wake is rung by what ends its watch: the stop of the read task, the session's close,
//! a due of the face armed from another thread, a read that stands up from the seat with faces to
//! step while a thread watches (a recall), so a thread always holds the seat, and a program's
//! read, which reads every face itself.

use core::sync::atomic::{fence, AtomicBool, AtomicUsize, Ordering};

use alloc::vec::Vec;
use wz_runtime_coop::session_drive::{LinkWait, SessionWake, WaitOn};

use super::READ_TEAM;

/// The watch of one thread of the read team: its wake, whether it watches a face now, and whether
/// a read that stood up asked it to give the face back and take the seat.
pub(crate) struct Watch<W> {
    wake: Option<W>,
    watching: AtomicBool,
    recalled: AtomicBool,
}

impl<W: SessionWake> Watch<W> {
    /// What a wait names the thread's wake by; `None` where the stack made none, and the thread
    /// watches nothing.
    pub(crate) fn on(&self) -> Option<WaitOn> {
        self.wake.as_ref().map(SessionWake::on)
    }

    /// The thread begins to watch a face. Ordered before the thread's look at the seat that
    /// follows, as a stand-up's clear of the seat is before its look at the watches
    /// (`Watches::recall`): of the two, at least one sees the other.
    pub(crate) fn begin(&self) {
        self.recalled.store(false, Ordering::Relaxed);
        self.watching.store(true, Ordering::Relaxed);
        fence(Ordering::SeqCst);
    }

    /// The thread watches no face any more.
    pub(crate) fn end(&self) {
        self.watching.store(false, Ordering::Relaxed);
    }

    /// Whether a read that stood up asked the thread to give its face back, told once.
    pub(crate) fn recalled(&self) -> bool {
        self.recalled.load(Ordering::Relaxed) && self.recalled.swap(false, Ordering::Acquire)
    }

    fn ring(&self) {
        if let Some(wake) = &self.wake {
            wake.wake();
        }
    }
}

/// The watches of the read team's threads, one each, by the thread's place in the team.
pub(crate) struct Watches<W> {
    members: [Watch<W>; READ_TEAM],
    /// The program's reads under way, in the seat or waiting for it: a face is watched only while
    /// there is none, since a program's read returns once its pass is done and reads every face
    /// itself, as zenoh-pico's read does, and one that waits for the seat leads only once the read
    /// in it stands up, which a give-back wakes and a watch would not.
    programs: AtomicUsize,
}

impl<W: SessionWake> Watches<W> {
    /// The watches, each thread's wake made by `make`; a thread whose wake the stack refused
    /// watches nothing and gives its faces back as a read without a team does.
    pub(crate) fn new(mut make: impl FnMut() -> Option<W>) -> Self {
        Self {
            members: core::array::from_fn(|_| Watch {
                wake: make(),
                watching: AtomicBool::new(false),
                recalled: AtomicBool::new(false),
            }),
            programs: AtomicUsize::new(0),
        }
    }

    /// A program's read begins, before it waits for the seat: every watch is recalled, and none
    /// begins until the read ends (the returned guard drops). Counted before the recall's fence,
    /// as a watch's begin is before its look (`Self::programs_read`): of the two, at least one
    /// sees the other.
    pub(crate) fn program_reads(&self) -> ProgramRead<'_, W> {
        self.programs.fetch_add(1, Ordering::Relaxed);
        self.recall();
        ProgramRead(self)
    }

    /// Whether a program's read is under way, read behind the fence of a watch's begin
    /// (`Watch::begin`).
    pub(crate) fn programs_read(&self) -> bool {
        self.programs.load(Ordering::Relaxed) != 0
    }

    /// The watch of the team's thread `member`.
    pub(crate) fn member(&self, member: usize) -> Option<&Watch<W>> {
        self.members.get(member)
    }

    /// Ring every thread's wake: what ends a watch whatever face it is of (the stop, the close, a
    /// face's due armed from another thread) is read by each watcher once its wait ends. Called
    /// after what it tells is written, and behind a fence, as a watch's begin is before its look
    /// at what ends it: of the two, at least one sees the other.
    pub(crate) fn wake_all(&self) {
        fence(Ordering::SeqCst);
        for watch in &self.members {
            if watch.watching.load(Ordering::Relaxed) {
                watch.ring();
            }
        }
    }

    /// A read stood up from the seat to step the faces it claimed: each thread that watches a face
    /// gives it back and takes the seat, so the ports and the faces nobody steps are waited on
    /// while the read steps. Read after the stand-up's clear of the seat, behind a fence, so a
    /// thread that began to watch then either is seen here or sees the seat free itself.
    pub(crate) fn recall(&self) {
        fence(Ordering::SeqCst);
        for watch in &self.members {
            if watch.watching.load(Ordering::Relaxed) {
                watch.recalled.store(true, Ordering::Release);
                watch.ring();
            }
        }
    }
}

/// A program's read under way (`Watches::program_reads`), counted until it drops.
pub(crate) struct ProgramRead<'a, W>(&'a Watches<W>);

impl<W> Drop for ProgramRead<'_, W> {
    fn drop(&mut self) {
        self.0.programs.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What a thread of the read team keeps for its watches: its place in the team, and the buffer
/// its wait on a face is gathered in, reserved as the thread begins, of the face's entry and the
/// thread's wake.
pub(crate) struct Watcher {
    pub(crate) member: usize,
    pub(crate) room: Option<Vec<LinkWait>>,
}

impl Watcher {
    /// The entries a watch waits on.
    const ENTRIES: usize = 2;

    /// The watcher of the team's thread `member`, its buffer reserved; one the heap refused
    /// watches nothing.
    pub(crate) fn new(member: usize) -> Self {
        let mut room = Vec::new();
        let room = room.try_reserve_exact(Self::ENTRIES).ok().map(|()| room);
        Self { member, room }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    extern crate std;

    use core::sync::atomic::{AtomicUsize, Ordering};
    use core::task::Waker;
    use std::sync::Arc;

    use wz_runtime_coop::session_drive::{SessionWake, WaitOn};

    use super::{Watcher, Watches};

    /// A wake that counts its rings.
    struct Counted(Arc<AtomicUsize>);

    impl SessionWake for Counted {
        fn on(&self) -> WaitOn {
            WaitOn::Wake(7)
        }

        fn wake(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        unsafe fn waker(&self) -> Waker {
            unreachable!("a watch rings its wake and hands out no waker")
        }
    }

    /// A recall rings and marks only the threads that watch, and tells each once; a wake of all
    /// rings the watchers alone too. CONTROL: a thread that never began is neither rung nor
    /// recalled. Turned red by a recall that rings a thread that watches nothing, or a recall told
    /// twice.
    #[test]
    fn a_recall_reaches_the_watching_threads_once() {
        let rings = Arc::new(AtomicUsize::new(0));
        let made = rings.clone();
        let watches = Watches::new(|| Some(Counted(made.clone())));
        let (first, second) = (watches.member(0).unwrap(), watches.member(1).unwrap());
        assert_eq!(first.on(), Some(WaitOn::Wake(7)));
        watches.recall();
        assert_eq!(rings.load(Ordering::SeqCst), 0, "CONTROL: nobody watches");
        assert!(!first.recalled() && !second.recalled());
        first.begin();
        watches.recall();
        assert_eq!(rings.load(Ordering::SeqCst), 1, "the watcher alone is rung");
        assert!(first.recalled(), "and asked to give its face back");
        assert!(!first.recalled(), "once");
        assert!(!second.recalled(), "the other thread watches nothing");
        watches.wake_all();
        assert_eq!(
            rings.load(Ordering::SeqCst),
            2,
            "a wake of all reaches the watcher"
        );
        first.end();
        watches.wake_all();
        assert_eq!(
            rings.load(Ordering::SeqCst),
            2,
            "and nobody once it stopped"
        );
        assert!(watches.member(super::READ_TEAM).is_none());
    }

    /// A program's read recalls the thread that watches and is counted until it ends, so no watch
    /// begins meanwhile. CONTROL: no program's read before it. Turned red by a program's read that
    /// recalls nothing (`Watches::program_reads`), or one still counted once it ended.
    #[test]
    fn a_programs_read_recalls_every_watch_until_it_ends() {
        let rings = Arc::new(AtomicUsize::new(0));
        let made = rings.clone();
        let watches = Watches::new(|| Some(Counted(made.clone())));
        let first = watches.member(0).unwrap();
        assert!(!watches.programs_read(), "CONTROL: no program's read");
        first.begin();
        let read = watches.program_reads();
        assert!(watches.programs_read(), "the read is counted");
        assert!(
            first.recalled(),
            "the watcher is asked to give its face back"
        );
        assert_eq!(rings.load(Ordering::SeqCst), 1, "and woken");
        let second = watches.program_reads();
        drop(read);
        assert!(watches.programs_read(), "one read still under way");
        drop(second);
        assert!(!watches.programs_read(), "none once both ended");
    }

    /// A watcher's buffer holds the face's entry and the thread's wake with no growth.
    #[test]
    fn a_watchers_buffer_holds_its_two_entries() {
        let watcher = Watcher::new(1);
        assert_eq!(watcher.member, 1);
        let room = watcher.room.expect("the host gives the buffer");
        assert!(room.capacity() >= Watcher::ENTRIES && room.is_empty());
    }
}

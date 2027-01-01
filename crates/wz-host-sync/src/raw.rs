// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The raw locks a typed lock is made over ([`crate::in_place::Mutex`]): one trait, in the shape of
//! `lock_api`'s `RawMutex`, and its body for a build of one thread ([`Flag`]), which needs no
//! host and is the one part of this crate a build with no host (an image's) compiles. The host's
//! body, the word its waiters sleep on, is `RawLock`, a host's alone; an image's kernel mutex is
//! `wz_platform`'s `KernelLock`, which is made only where it stays.

use core::ptr::NonNull;
use core::sync::atomic::{AtomicU8, Ordering};

/// A lock with no value of its own, which keeps one holder at a time: what [`crate::in_place::Mutex`]
/// takes and lets go around its value.
///
/// # Safety
/// Between a take ([`Self::lock`], or a [`Self::try_lock`] that answered true) and the release that
/// follows it, no other take succeeds; a release orders the holder's writes before the reads of the
/// next holder.
pub unsafe trait RawMutex: Sized {
    /// Make a lock no thread holds at `place`, where it stays.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. A lock that is not a [`ConstRawMutex`] may point at itself: it is not
    /// moved from `place` until it is dropped there.
    unsafe fn init_at(place: NonNull<Self>);

    /// Whether a take can wait for a hold another thread has: true for a lock of threads, false for
    /// one whose every take comes from one thread at a time, which a caller that orders its waits
    /// (a lock taken under another) has no wait of to order.
    const WAITS: bool = true;

    /// Wait until the lock is the calling thread's. A typed lock's take is this, in line at each of
    /// its sites, so a body longer than a call is kept out of line (`#[inline(never)]`), as the
    /// flag's, the host's and a kernel's are.
    fn lock(&self);

    /// Take the lock if no thread holds it, without waiting: whether it was taken.
    fn try_lock(&self) -> bool;

    /// Take the lock within `wait_ns` of waiting, in its line beside the threads that wait for it:
    /// whether it was taken. A lock whose every take comes from one thread at a time tries once, as
    /// it finds nobody to wait for; one that keeps no line of its own tries again until then.
    fn try_lock_for(&self, wait_ns: u64) -> bool {
        let _ = wait_ns;
        self.try_lock()
    }

    /// Whether a thread may be waiting for the hold the calling thread has, which a holder with
    /// more to do under the lock reads to let that thread in first. A lock of threads that does not
    /// count its waiters says one may be, so such a holder keeps nothing a thread might wait for.
    fn is_awaited(&self) -> bool {
        Self::WAITS
    }

    /// Let the lock go: in line at each drop of a typed lock's guard, as [`Self::lock`] is at each
    /// take.
    ///
    /// # Safety
    /// The calling thread holds the lock.
    unsafe fn unlock(&self);

    /// Let the lock go for a wait on a condition paired with it: whether it was. A lock whose word
    /// keeps a note left to the hold ([`NotedRawMutex`]) is kept, its note in its word, and the wait
    /// ends at once: a holder asleep would make the note only once it was told.
    ///
    /// # Safety
    /// The calling thread holds the lock.
    unsafe fn unlock_to_wait(&self) -> bool {
        // SAFETY: the caller's.
        unsafe { self.unlock() };
        true
    }
}

/// The bits a note left to a lock's holder may set ([`NotedRawMutex`]): four, the rest of a note's
/// byte not kept.
pub const NOTE_BITS: u8 = 0b1111;

/// A raw lock whose word also keeps what a thread that found it held leaves its holder to do: the
/// bits of a note, which the holder takes out in the exchange that would have freed the lock, so a
/// note is never left in the window between a holder's last look and its release, and the lock
/// keeps no word beside its own for one. A thread that finds the lock free takes it instead and
/// does what it would have left. A release that finds no note is the one exchange of
/// [`RawMutex::unlock`].
///
/// # Safety
/// Each note left while the lock is held ([`Self::leave`] answering false) is handed to one
/// holder of the lock once, by [`Self::unlock_noted`], by [`Self::take_notes`] or by the take of a
/// lock handed over ([`Self::lock_noted`]), the leaver's writes before the leave ordered before that
/// holder's reads after it; a lock no thread holds keeps no note, so a take of a free lock and a
/// [`RawMutex::try_lock`] are handed none.
pub unsafe trait NotedRawMutex: RawMutex {
    /// Whether a note is ever left to a holder: false for a lock no note is left inside a hold of,
    /// whose every leave finds it free.
    const KEEPS: bool = true;

    /// [`RawMutex::lock`], answering the notes left to the hold this take was handed, which the
    /// holder makes before it lets go; none for a take of a free lock.
    fn lock_noted(&self) -> u8;

    /// [`RawMutex::try_lock_for`], answering the notes left to the hold this take was handed as
    /// [`Self::lock_noted`] does: `None` once the time ran out. A lock that keeps no line tries
    /// once, and a lock it finds free keeps no note.
    fn try_lock_noted_for(&self, wait_ns: u64) -> Option<u8> {
        let _ = wait_ns;
        self.try_lock().then_some(0)
    }

    /// Leave the note `notes` (its [`NOTE_BITS`]) to the lock's holder: false when one holds it,
    /// which is handed the note before it lets go; true when none did, and the lock was taken by
    /// this call instead, the note kept by nobody and the caller's to make.
    fn leave(&self, notes: u8) -> bool;

    /// Leave the note `notes` as [`Self::leave`] does where a holder has the lock, which is handed
    /// it before it lets go: whether one had it. A lock found free is not taken, not for an instant:
    /// a try made beside this call finds it free, and what its last holder wrote is the caller's to
    /// read.
    fn leave_held(&self, notes: u8) -> bool;

    /// Let the lock go where no note was left to it: zero once it is let go, else the notes left,
    /// taken out of the word with the lock still held, for the holder to make before it lets go
    /// again.
    ///
    /// # Safety
    /// The calling thread holds the lock.
    unsafe fn unlock_noted(&self) -> u8;

    /// The notes left to the hold so far, taken out of the word, the lock still held: what a holder
    /// that drops what they were left about clears.
    ///
    /// # Safety
    /// The calling thread holds the lock.
    unsafe fn take_notes(&self) -> u8;

    /// The notes left to the lock now, as any thread reads them: none while no thread holds it.
    fn noted(&self) -> u8;
}

/// A raw lock made in a `const` context, which may move while no thread holds it: a word of its
/// owner's, which a value made by value (a `static`, a field of a value that moves) can be.
///
/// # Safety
/// [`Self::INIT`] is a lock no thread holds, as one [`RawMutex::init_at`] makes, and a lock no
/// thread holds stays one when its bytes are moved.
pub unsafe trait ConstRawMutex: RawMutex {
    /// A lock no thread holds, made in a `const` context.
    const INIT: Self;
}

/// The lock of a build of one thread: a flag read and written with loads and stores, as zenoh-pico's
/// lock is nothing in a build without its threads
/// (`vendor/zenoh-pico/include/zenoh-pico/session/utils.h` @
/// `static inline void _z_session_mutex_unlock(_z_session_t *zn) { _ZP_UNUSED(zn); }`).
///
/// Every call of such a build comes from one thread at a time, so the flag keeps no other thread
/// out and calls nothing of a host. It says whether the lock is held, which a try reads. A take
/// while it is held waits as a held lock does, which on the one thread is for good, as the take of
/// a host's lock on the thread that holds it is. A debug build fails that take at once, and takes
/// the flag with an exchange, so a second thread that enters beside the first against the build's
/// contract fails there too.
///
/// A note left while the flag is held ([`NotedRawMutex`]) is kept in the flag's own byte, above the
/// bit that says it is held, and handed to the holder as it lets go.
pub struct Flag {
    /// [`FLAG_HELD`] while held, and the notes left to the hold above it.
    word: AtomicU8,
}

/// [`Flag`]'s byte, its low bit: the flag is held. A clear flag's byte is zero: it keeps no note.
const FLAG_HELD: u8 = 1;

impl Flag {
    /// A flag no thread holds.
    pub const fn new() -> Self {
        Self {
            word: AtomicU8::new(0),
        }
    }

    /// Hold the flag: one body, a call at each take, as a take of the host's lock is; one that
    /// finds it held is out of line beyond it.
    #[inline(never)]
    pub fn lock(&self) {
        if !self.try_lock() {
            self.lock_held();
        }
    }

    /// A take on the one thread that holds the flag: it waits for good, and a debug build fails.
    #[cold]
    #[inline(never)]
    fn lock_held(&self) {
        debug_assert!(
            self.word.load(Ordering::Relaxed) == 0,
            "a lock of a build of one thread is taken while it is held"
        );
        while !self.try_lock() {
            core::hint::spin_loop();
        }
    }

    /// Hold the flag if it is clear: whether it was taken.
    #[inline]
    pub fn try_lock(&self) -> bool {
        if self.word.load(Ordering::Acquire) != 0 {
            return false;
        }
        // A target with no exchange (`thumbv6m`) is checked by the load above alone.
        #[cfg(all(debug_assertions, target_has_atomic = "8"))]
        {
            let raced = self.word.swap(FLAG_HELD, Ordering::Acquire);
            debug_assert!(
                raced == 0,
                "a lock of a build of one thread is taken on two threads at once"
            );
        }
        #[cfg(not(all(debug_assertions, target_has_atomic = "8")))]
        self.word.store(FLAG_HELD, Ordering::Relaxed);
        // The model lets another thread run while the flag is held, so one that enters beside its
        // holder against the build's contract meets it.
        #[cfg(all(any(unix, windows), feature = "model", feature = "one-thread"))]
        crate::model::switch_point();
        true
    }

    /// Clear the flag.
    ///
    /// # Safety
    /// The calling thread holds the flag, and no note is left to it ([`NotedRawMutex::unlock_noted`]
    /// lets go of one that may have been).
    #[inline]
    pub unsafe fn unlock(&self) {
        debug_assert!(
            self.word.load(Ordering::Relaxed) & !FLAG_HELD == 0,
            "a flag with a note left is let go of past its holder"
        );
        self.word.store(0, Ordering::Release);
    }
}

// SAFETY: a note is written into the byte of a held flag alone, and the holder's let go or take of
// its notes clears it, on the one thread of the build, whose program order orders the leaver's
// writes before the holder's reads; a clear flag's byte is zero, so a take of one is handed none.
unsafe impl NotedRawMutex for Flag {
    #[inline]
    fn lock_noted(&self) -> u8 {
        self.lock();
        0
    }

    #[inline]
    fn leave(&self, notes: u8) -> bool {
        let word = self.word.load(Ordering::Relaxed);
        if word == 0 {
            return self.try_lock();
        }
        self.word
            .store(word | ((notes & NOTE_BITS) << 1), Ordering::Relaxed);
        false
    }

    #[inline]
    fn leave_held(&self, notes: u8) -> bool {
        self.word.load(Ordering::Relaxed) != 0 && !self.leave(notes)
    }

    #[inline]
    unsafe fn unlock_noted(&self) -> u8 {
        let word = self.word.load(Ordering::Relaxed);
        if word == FLAG_HELD {
            self.word.store(0, Ordering::Release);
            return 0;
        }
        self.word.store(FLAG_HELD, Ordering::Relaxed);
        word >> 1
    }

    #[inline]
    unsafe fn take_notes(&self) -> u8 {
        let word = self.word.load(Ordering::Relaxed);
        self.word.store(FLAG_HELD, Ordering::Relaxed);
        word >> 1
    }

    #[inline]
    fn noted(&self) -> u8 {
        self.word.load(Ordering::Relaxed) >> 1
    }
}

// SAFETY: `new` is a clear flag, and a flag is its one word wherever it lies.
unsafe impl ConstRawMutex for Flag {
    const INIT: Self = Self::new();
}

impl Default for Flag {
    fn default() -> Self {
        Self::new()
    }
}

// SAFETY: a take finds the flag clear and sets it, and only its holder clears it (the release's
// contract), with a release store a take's acquire load reads; a build of one thread makes no two
// takes at once, and a debug build fails two that do.
unsafe impl RawMutex for Flag {
    #[inline]
    unsafe fn init_at(place: NonNull<Self>) {
        // SAFETY: `place` is valid for writes of a `Self` (the trait's contract).
        unsafe { place.as_ptr().write(Self::new()) }
    }

    // A take that finds the flag held is the one thread taking it again, never a wait on another.
    const WAITS: bool = false;

    #[inline]
    fn lock(&self) {
        Flag::lock(self);
    }

    #[inline]
    fn try_lock(&self) -> bool {
        Flag::try_lock(self)
    }

    #[inline]
    unsafe fn unlock(&self) {
        // SAFETY: the caller holds the flag (the trait's contract).
        unsafe { Flag::unlock(self) }
    }
}

#[cfg(test)]
mod tests {
    use super::{ConstRawMutex, Flag, NotedRawMutex, RawMutex, NOTE_BITS};
    use crate::in_place::Mutex;

    /// A note left to a held flag is kept in its byte and handed to the holder's let go, which then
    /// holds the flag still, and the next let go frees it; a take of the notes clears them under the
    /// hold; a note left to a clear flag takes it instead, and is kept by nobody. Turned red by a
    /// leave that loses a note or notes a clear flag (`Flag::leave`), one to a holder alone that takes
    /// a clear flag (`Flag::leave_held`), a let go that frees a flag with
    /// a note left (`Flag::unlock_noted`), or a take of the notes that leaves them.
    #[test]
    fn a_note_left_to_a_held_flag_is_handed_to_its_let_go() {
        let flag = Flag::new();
        assert!(!flag.leave_held(0b001), "a clear flag has no holder");
        assert!(flag.leave(0b001), "and is taken by the leave, not by that");
        assert_eq!(flag.noted(), 0, "and keeps no note");
        assert!(!flag.leave(0b010), "a held one keeps the note");
        assert!(
            flag.leave_held(0b100 | 1 << NOTE_BITS.count_ones()),
            "past the note's bits nothing is kept"
        );
        assert_eq!(flag.noted(), 0b110, "both notes kept");
        // SAFETY: this thread holds it, here and below.
        assert_eq!(
            unsafe { flag.unlock_noted() },
            0b110,
            "handed to the let go"
        );
        assert!(!flag.try_lock(), "which holds the flag still");
        assert_eq!(unsafe { flag.unlock_noted() }, 0, "a let go with none left");
        assert_eq!(flag.lock_noted(), 0, "frees it, and a take is handed none");
        assert!(!flag.leave(0b001));
        assert_eq!(unsafe { flag.take_notes() }, 0b001, "taken under the hold");
        assert_eq!(unsafe { flag.unlock_noted() }, 0, "and gone");
        assert!(flag.try_lock(), "the flag let go of");
        // SAFETY: this thread holds it.
        unsafe { flag.unlock() };
    }

    /// A flag taken is held: a try meanwhile is refused, a release clears it, and a try then takes
    /// it. Turned red by a take that does not set the flag or a release that does not clear it.
    #[test]
    fn a_flag_is_taken_held_and_let_go() {
        let flag = Flag::new();
        flag.lock();
        assert!(!flag.try_lock(), "a held flag refuses a try");
        // SAFETY: this thread holds it.
        unsafe { flag.unlock() };
        assert!(flag.try_lock(), "a clear flag is taken by a try");
        // SAFETY: this thread holds it.
        unsafe { flag.unlock() };
    }

    /// A typed lock over the flag, made in place, is clear and holds the value written at the place
    /// it handed back, inside its own; a take holds the value until its guard drops, and a take
    /// after reads what the first wrote. Turned red by a place handed back outside the lock, a make
    /// that leaves the flag set, or a guard whose drop leaves it set.
    #[test]
    fn a_lock_over_the_flag_made_in_place_holds_its_value_until_the_guard_drops() {
        let mut place = core::mem::MaybeUninit::<Mutex<[u8; 32], Flag>>::uninit();
        let start = place.as_ptr() as usize;
        let lock_bytes = start..start + core::mem::size_of::<Mutex<[u8; 32], Flag>>();
        // SAFETY: the place is valid for writes of the lock, which stays there; the value is
        // written at the place handed back before the lock is taken.
        let handed = unsafe {
            let value = Mutex::init_lock_at(
                core::ptr::NonNull::from(&mut place).cast::<Mutex<[u8; 32], Flag>>(),
            );
            value.as_ptr().write([3; 32]);
            value.as_ptr() as usize
        };
        assert!(
            lock_bytes.contains(&handed),
            "the value is written inside the lock's place"
        );
        // SAFETY: made above.
        let lock = unsafe { place.assume_init_ref() };
        let mut held = lock.lock();
        assert_eq!(held[31], 3, "made clear, with the value written");
        held[0] = 7;
        assert!(lock.try_lock().is_none(), "held, a try takes nothing");
        drop(held);
        assert_eq!(
            lock.try_lock().map(|value| value[0]),
            Some(7),
            "let go, a try takes what the hold wrote"
        );
    }

    /// A flag made in its place is clear, as the flag made in a `const` context is. Turned red by a
    /// make in place that leaves the flag set.
    #[test]
    fn a_flag_made_in_place_is_clear_as_the_const_one_is() {
        let mut place = core::mem::MaybeUninit::<Flag>::uninit();
        // SAFETY: the place is this frame's, written whole by the make before it is read.
        let made = unsafe {
            <Flag as RawMutex>::init_at(core::ptr::NonNull::from(&mut place).cast());
            place.assume_init_ref()
        };
        assert!(made.try_lock(), "made clear in place");
        let by_value = <Flag as ConstRawMutex>::INIT;
        assert!(by_value.try_lock(), "made clear in a const context");
    }

    /// The flag says it never waits for another thread, and the trait's default, a lock of threads,
    /// says it can. Turned red, at build, by a flag that reads as a lock a caller must order its
    /// waits on.
    #[test]
    fn the_flag_never_waits_for_another_thread() {
        struct Threads;
        // SAFETY: never taken; it stands for a lock that keeps the trait's default.
        unsafe impl RawMutex for Threads {
            unsafe fn init_at(_place: core::ptr::NonNull<Self>) {}
            fn lock(&self) {}
            fn try_lock(&self) -> bool {
                true
            }
            unsafe fn unlock(&self) {}
        }
        const _: () = assert!(!<Flag as RawMutex>::WAITS && <Threads as RawMutex>::WAITS);
    }

    /// A take of a held flag fails a debug build at once, where a release build would wait on
    /// itself, and leaves the hold as it was. Turned red by a take that does not look at the flag
    /// first, or one that clears it as it fails.
    #[cfg(debug_assertions)]
    #[test]
    fn a_take_while_held_fails_a_debug_build_and_leaves_the_hold() {
        let lock = Mutex::const_new(Flag::new(), 0_u8);
        let held = lock.lock();
        let taken = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| {
            drop(lock.lock());
        }));
        let said = taken.expect_err("the take of a held flag failed");
        assert!(
            said.downcast_ref::<&str>()
                .is_some_and(|said| said.contains("taken while it is held")),
            "and said why"
        );
        assert!(lock.try_lock().is_none(), "the first hold still stands");
        drop(held);
        assert!(lock.try_lock().is_some(), "and lets go as before");
    }
}

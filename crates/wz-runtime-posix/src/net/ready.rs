// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The readiness sets of this host's sockets (`LinkWaits::ready_set`): the links one thread of a
//! session's read team owns, each registered with the kernel once, and a wake of the set's own,
//! waited on by one call that answers every link found ready. Linux and Android hold them in an
//! `epoll` instance, macOS in a `kqueue`. Both keep a descriptor's readiness level, as `poll` reads
//! it, so a link whose input stays unread is answered again by the next wait, and both take a
//! registration made from another thread into a wait under way.

wz_runtime_coop::with_heap_link_seams! {
    use core::ffi::c_int;
    use core::sync::atomic::{AtomicBool, Ordering};

    use wz_runtime_coop::session_drive::{ReadySet, SessionWake, WaitOn};

    use super::{drain, FdWake};

    /// A set's own wake, written once until a wait of the set takes it: what the wake is for is
    /// looked at after that wait, so a second write before then tells nothing new.
    struct SetWake {
        wake: FdWake,
        written: AtomicBool,
    }

    impl SetWake {
        /// None where the host made none, whatever it said: a thread with no set gathers its links'
        /// waits beside the session's wake, which the open was given.
        fn open() -> Option<Self> {
            let wake = FdWake::open().ok()?;
            Some(Self {
                wake,
                written: AtomicBool::new(false),
            })
        }

        /// The descriptor the set registers the wake by.
        fn read(&self) -> c_int {
            self.wake.read
        }

        fn wake(&self) {
            // A swap, not a compare: one left out still publishes what its caller marked before it
            // to the swap that lowers the mark in `taken`.
            if !self.written.swap(true, Ordering::AcqRel) {
                SessionWake::wake(&self.wake);
            }
        }

        /// A wait of the set found the wake: drained, then its mark lowered, before the wait
        /// answers and its owner looks at what the wake is for, so a wake left out between the two
        /// marked what that look finds; lowered after the look, it would be lost.
        fn taken(&self) {
            drain(self.wake.read);
            self.written.swap(false, Ordering::AcqRel);
        }
    }

    /// The key a set's own wake is registered under: a link's key is a row of a session's table,
    /// far below it.
    const WAKE_KEY: usize = usize::MAX;

    /// The most events one wait takes from the kernel; a set holding more ready links answers the
    /// rest at the next wait, which finds them ready at once.
    const EVENTS: usize = 32;

    /// How many looks of `awake` are made back to back: what a wait that is worth a spin finds
    /// comes inside these, and past them another thread of the process may want the processor.
    const EAGER_LOOKS: u32 = 8;

    /// Make `look` until it answers or `budget_ns` has passed, sleeping between no two of them
    /// (`ReadySet::wait_awake`).
    fn awake(budget_ns: u64, mut look: impl FnMut() -> Option<usize>) -> Option<usize> {
        let began = wz_host_sync::monotonic_ns();
        let mut looks = 0u32;
        loop {
            if let Some(found) = look() {
                return Some(found);
            }
            if wz_host_sync::monotonic_ns().saturating_sub(began) >= budget_ns {
                return None;
            }
            looks = looks.saturating_add(1);
            if looks > EAGER_LOOKS {
                wz_host_sync::yield_now();
            } else {
                core::hint::spin_loop();
            }
        }
    }

    /// The descriptor a set registers for `on`: a socket of this host's; `None` for a handle of
    /// another stack's, which no set of this one can hold.
    fn descriptor(on: WaitOn) -> Option<c_int> {
        match on {
            WaitOn::Socket(handle) => c_int::try_from(handle).ok(),
            WaitOn::AppLink(_) | WaitOn::Wake(_) | WaitOn::Event(_) => None,
        }
    }

    /// The set of this host's kernel.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub(crate) type KernelSet = EpollSet;
    /// The set of this host's kernel.
    #[cfg(target_os = "macos")]
    pub(crate) type KernelSet = KqueueSet;

    /// An `epoll` instance and the set's wake, registered in it under [`WAKE_KEY`].
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub(crate) struct EpollSet {
        epoll: c_int,
        wake: SetWake,
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    impl EpollSet {
        /// A set holding its wake alone; `None` where the kernel made no instance or no wake.
        pub(crate) fn made() -> Option<Self> {
            let wake = SetWake::open()?;
            // SAFETY: a flag argument; the call makes a descriptor or fails.
            let epoll = unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) };
            if epoll < 0 {
                return None;
            }
            let set = Self { epoll, wake };
            set.control(libc::EPOLL_CTL_ADD, set.wake.read(), WAKE_KEY, false)
                .then_some(set)
        }

        /// One `epoll_ctl` of `fd`: whether the kernel took it.
        fn control(&self, op: c_int, fd: c_int, key: usize, room: bool) -> bool {
            let mut event = libc::epoll_event {
                events: interest(room),
                u64: key as u64,
            };
            // SAFETY: this set's instance and a live event the call reads; a descriptor that is
            // not open is refused, not touched.
            unsafe { libc::epoll_ctl(self.epoll, op, fd, &mut event) == 0 }
        }

        /// One `epoll_wait` of up to `timeout_ms`: the keys of the links found ready, as
        /// `ReadySet::wait` answers them, or `None` where the bound passed with neither a link
        /// nor the wake.
        fn take(&self, keys: &mut [usize], timeout_ms: u32) -> Option<usize> {
            let mut events = [libc::epoll_event { events: 0, u64: 0 }; EVENTS];
            // Room for every key asked and the wake beside them.
            let asked = keys.len().saturating_add(1).min(EVENTS);
            let timeout = c_int::try_from(timeout_ms).unwrap_or(c_int::MAX);
            // SAFETY: this set's instance and a live array of at least `asked` events, which the
            // call writes; the timeout bounds the wait. A failed or interrupted wait answers
            // nothing.
            let got = unsafe {
                libc::epoll_wait(self.epoll, events.as_mut_ptr(), asked as c_int, timeout)
            };
            let got = usize::try_from(got).ok().filter(|got| *got > 0)?;
            let mut found = 0;
            for event in events.iter().take(got) {
                let key = event.u64 as usize;
                if key == WAKE_KEY {
                    self.wake.taken();
                    continue;
                }
                if let Some(slot) = keys.get_mut(found) {
                    *slot = key;
                    found += 1;
                }
            }
            Some(found)
        }
    }

    /// What a link is waited on for: its input, and its room where it owes its stack a write. An
    /// error or a hang-up is answered whatever is asked, as `poll` answers it.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn interest(room: bool) -> u32 {
        let input = libc::EPOLLIN as u32;
        if room {
            input | libc::EPOLLOUT as u32
        } else {
            input
        }
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    impl ReadySet for EpollSet {
        fn hold(&self, on: WaitOn, key: usize, room: bool) -> bool {
            let Some(fd) = descriptor(on) else {
                return false;
            };
            self.control(libc::EPOLL_CTL_ADD, fd, key, room)
                || (super::errno() == libc::EEXIST && self.control(libc::EPOLL_CTL_MOD, fd, key, room))
        }

        fn let_go(&self, on: WaitOn) {
            if let Some(fd) = descriptor(on) {
                // A descriptor closed already left the instance with its close.
                let _ = self.control(libc::EPOLL_CTL_DEL, fd, 0, false);
            }
        }

        fn wake(&self) {
            self.wake.wake();
        }

        fn wait(&self, keys: &mut [usize], timeout_ms: u32) -> usize {
            self.take(keys, timeout_ms).unwrap_or(0)
        }

        fn wait_awake(&self, keys: &mut [usize], budget_ns: u64) -> Option<usize> {
            awake(budget_ns, || self.take(keys, 0))
        }

        fn handle(&self) -> Option<usize> {
            usize::try_from(self.epoll).ok()
        }
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    impl Drop for EpollSet {
        fn drop(&mut self) {
            // SAFETY: this set's own instance, closed once; the wake closes its own.
            unsafe { libc::close(self.epoll) };
        }
    }

    /// A `kqueue` and the set's wake, registered in it under [`WAKE_KEY`].
    #[cfg(target_os = "macos")]
    pub(crate) struct KqueueSet {
        queue: c_int,
        wake: SetWake,
    }

    #[cfg(target_os = "macos")]
    impl KqueueSet {
        /// A set holding its wake alone; `None` where the kernel made no queue or no wake.
        pub(crate) fn made() -> Option<Self> {
            let wake = SetWake::open()?;
            // SAFETY: no argument; the call makes a descriptor or fails.
            let queue = unsafe { libc::kqueue() };
            if queue < 0 {
                return None;
            }
            let set = Self { queue, wake };
            (super::set_close_on_exec(queue).is_ok()
                && set.change(set.wake.read(), libc::EVFILT_READ, libc::EV_ADD, WAKE_KEY))
            .then_some(set)
        }

        /// One change of the queue's registration of `fd` for `filter`: whether the kernel took it.
        fn change(&self, fd: c_int, filter: i16, flags: u16, key: usize) -> bool {
            let Ok(ident) = usize::try_from(fd) else {
                return false;
            };
            let change = libc::kevent {
                ident,
                filter,
                flags,
                fflags: 0,
                data: 0,
                udata: core::ptr::null_mut::<core::ffi::c_void>().wrapping_byte_add(key),
            };
            // SAFETY: this set's queue and one live change the call reads; no event is asked
            // back, so no timeout is read.
            unsafe {
                libc::kevent(
                    self.queue,
                    &change,
                    1,
                    core::ptr::null_mut(),
                    0,
                    core::ptr::null(),
                ) == 0
            }
        }

        /// One `kevent` wait of up to `timeout_ms`: the keys of the links found ready, as
        /// `ReadySet::wait` answers them, or `None` where the bound passed with neither a link
        /// nor the wake.
        fn take(&self, keys: &mut [usize], timeout_ms: u32) -> Option<usize> {
            // SAFETY: a plain C struct, for which all zero bits are a value.
            let mut events: [libc::kevent; EVENTS] = unsafe { core::mem::zeroed() };
            let asked = keys.len().saturating_add(1).min(EVENTS);
            let timeout = libc::timespec {
                tv_sec: libc::time_t::from(timeout_ms / 1_000),
                tv_nsec: libc::c_long::from(timeout_ms % 1_000) * 1_000_000,
            };
            // SAFETY: this set's queue, no change, and a live array of at least `asked` events the
            // call writes; the timeout bounds the wait. A failed or interrupted wait answers
            // nothing.
            let got = unsafe {
                libc::kevent(
                    self.queue,
                    core::ptr::null(),
                    0,
                    events.as_mut_ptr(),
                    asked as c_int,
                    &timeout,
                )
            };
            let got = usize::try_from(got).ok().filter(|got| *got > 0)?;
            let mut found = 0;
            for event in events.iter().take(got) {
                let key = event.udata as usize;
                if key == WAKE_KEY {
                    self.wake.taken();
                    continue;
                }
                // A link registered for its input and its room is answered once.
                if keys.get(..found).is_some_and(|seen| seen.contains(&key)) {
                    continue;
                }
                if let Some(slot) = keys.get_mut(found) {
                    *slot = key;
                    found += 1;
                }
            }
            Some(found)
        }
    }

    #[cfg(target_os = "macos")]
    impl ReadySet for KqueueSet {
        fn hold(&self, on: WaitOn, key: usize, room: bool) -> bool {
            let Some(fd) = descriptor(on) else {
                return false;
            };
            // An addition of a registration held already changes it in place.
            if !self.change(fd, libc::EVFILT_READ, libc::EV_ADD, key) {
                return false;
            }
            if room {
                self.change(fd, libc::EVFILT_WRITE, libc::EV_ADD, key)
            } else {
                // Not registered for room: nothing to take out.
                let _ = self.change(fd, libc::EVFILT_WRITE, libc::EV_DELETE, key);
                true
            }
        }

        fn let_go(&self, on: WaitOn) {
            if let Some(fd) = descriptor(on) {
                // A descriptor closed already left the queue with its close.
                let _ = self.change(fd, libc::EVFILT_READ, libc::EV_DELETE, 0);
                let _ = self.change(fd, libc::EVFILT_WRITE, libc::EV_DELETE, 0);
            }
        }

        fn wake(&self) {
            self.wake.wake();
        }

        fn wait(&self, keys: &mut [usize], timeout_ms: u32) -> usize {
            self.take(keys, timeout_ms).unwrap_or(0)
        }

        fn wait_awake(&self, keys: &mut [usize], budget_ns: u64) -> Option<usize> {
            awake(budget_ns, || self.take(keys, 0))
        }

        fn handle(&self) -> Option<usize> {
            usize::try_from(self.queue).ok()
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for KqueueSet {
        fn drop(&mut self) {
            // SAFETY: this set's own queue, closed once; the wake closes its own.
            unsafe { libc::close(self.queue) };
        }
    }

    #[cfg(all(test, any(target_os = "linux", target_os = "android")))]
    mod tests {
        use wz_runtime_coop::session_drive::ReadySet;

        use super::KernelSet;

        /// What the set's wake holds, read and written back as it was: how many writes it took.
        fn writes(set: &KernelSet) -> u64 {
            let fd = set.wake.read();
            let mut count = [0u8; 8];
            // SAFETY: a live buffer of an eventfd's word, on the set's non-blocking eventfd.
            let read = unsafe { libc::read(fd, count.as_mut_ptr().cast(), count.len()) };
            if read != 8 {
                return 0;
            }
            // SAFETY: as above, the word read written back, so the wake holds what it held.
            let written = unsafe { libc::write(fd, count.as_ptr().cast(), count.len()) };
            assert_eq!(written, 8, "the word goes back");
            u64::from_ne_bytes(count)
        }

        /// The set's wake is written once until a wait takes it, and once more after: a wait that
        /// took it lowers its mark. Turned red by a wake that writes while one is unread, or by a
        /// wait that takes the wake and leaves its mark up, after which no wake ends a wait.
        #[test]
        fn the_sets_wake_is_written_once_until_a_wait_takes_it() {
            let set = KernelSet::made().expect("the host makes a set");
            let mut keys = [0usize; 4];
            set.wake();
            set.wake();
            set.wake();
            assert_eq!(writes(&set), 1, "once until a wait takes it");
            assert_eq!(set.wait(&mut keys, 60_000), 0, "the wake ends the wait");
            assert_eq!(writes(&set), 0, "the wait took it");
            set.wake();
            set.wake();
            assert_eq!(writes(&set), 1, "once more after the wait took it");
            assert_eq!(
                set.wait(&mut keys, 60_000),
                0,
                "the wake after a wait ends the next"
            );
            assert_eq!(writes(&set), 0, "the wake and not the wait's time");
        }
    }
}

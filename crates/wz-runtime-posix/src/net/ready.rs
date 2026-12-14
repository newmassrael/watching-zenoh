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
        fn open() -> Option<Self> {
            FdWake::open().map(|wake| Self {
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

    #[cfg(test)]
    mod tests {
        extern crate std;

        use core::ffi::c_int;
        use std::time::{Duration, Instant};

        use wz_runtime_coop::session_drive::{ReadySet, WaitOn};

        use super::KernelSet;

        /// Two connected stream sockets of this host, each closed by the drop.
        struct Pair([c_int; 2]);

        impl Pair {
            fn made() -> Self {
                let mut ends = [0 as c_int; 2];
                // SAFETY: a live array of two descriptors, which the call writes.
                let made = unsafe {
                    libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, ends.as_mut_ptr())
                };
                assert_eq!(made, 0, "the host makes a socket pair");
                Self(ends)
            }

            fn on(&self) -> WaitOn {
                WaitOn::Socket(usize::try_from(self.0[0]).expect("a descriptor"))
            }

            /// Write a byte to the far end, which the near end then holds as input.
            fn send(&self) {
                // SAFETY: a live byte on an open descriptor.
                let sent = unsafe { libc::write(self.0[1], [7u8].as_ptr().cast(), 1) };
                assert_eq!(sent, 1);
            }

            /// Read what the near end holds.
            fn take(&self) {
                let mut buf = [0u8; 8];
                // SAFETY: a live buffer of its length on an open descriptor that holds input.
                let read = unsafe { libc::read(self.0[0], buf.as_mut_ptr().cast(), buf.len()) };
                assert_eq!(read, 1);
            }
        }

        impl Drop for Pair {
            fn drop(&mut self) {
                for fd in self.0 {
                    // SAFETY: the pair's own descriptors, each closed once.
                    unsafe { libc::close(fd) };
                }
            }
        }

        /// A link held is answered by its key once it holds input, and again while its input stays
        /// unread; once read, or let go of, it is not. CONTROL: a quiet link is not answered and the
        /// wait runs to its bound. Turned red by a set that answers a link it does not hold, loses
        /// the key a link was held under, or reads readiness as an edge.
        #[test]
        fn a_held_link_is_answered_by_its_key_while_it_holds_input() {
            let set = KernelSet::made().expect("the host makes a set");
            let pair = Pair::made();
            assert!(set.hold(pair.on(), 5, false));
            let mut keys = [0usize; 4];
            assert_eq!(set.wait(&mut keys, 20), 0, "CONTROL: a quiet link");
            pair.send();
            assert_eq!(set.wait(&mut keys, 1_000), 1);
            assert_eq!(keys[0], 5, "answered by the key it was held under");
            assert_eq!(set.wait(&mut keys, 1_000), 1, "level: still unread");
            pair.take();
            assert_eq!(set.wait(&mut keys, 20), 0, "read: quiet again");
            pair.send();
            set.let_go(pair.on());
            assert_eq!(set.wait(&mut keys, 20), 0, "let go of: never answered");
        }

        /// A link held again keeps one registration under its new key, and is answered for its room
        /// where that is asked: a connected socket with room is ready for it at once. CONTROL: held
        /// for its input alone, a quiet link is not answered. Turned red by a hold that refuses a link
        /// held already, or one that drops the room asked.
        #[test]
        fn a_link_held_again_is_waited_on_for_what_the_last_hold_asked() {
            let set = KernelSet::made().expect("the host makes a set");
            let pair = Pair::made();
            let mut keys = [0usize; 4];
            assert!(set.hold(pair.on(), 1, false));
            assert_eq!(set.wait(&mut keys, 20), 0, "CONTROL: input alone, none");
            assert!(set.hold(pair.on(), 2, true), "held again, for its room");
            assert_eq!(set.wait(&mut keys, 1_000), 1, "a socket with room");
            assert_eq!(keys[0], 2, "under the key of the last hold");
            assert!(set.hold(pair.on(), 2, false));
            assert_eq!(set.wait(&mut keys, 20), 0, "room no longer asked");
        }

        /// A wake ends a long wait at once, from another thread, and answers no key; a wake made before
        /// the wait ends the wait that comes. CONTROL: a link that is not a socket is refused. Turned red
        /// by a wake that is not registered in the set, or one the wait leaves set.
        #[test]
        fn a_wake_ends_the_wait_and_answers_no_key() {
            let set = std::sync::Arc::new(KernelSet::made().expect("the host makes a set"));
            assert!(
                !set.hold(WaitOn::AppLink(3), 1, false),
                "CONTROL: another stack's handle is refused"
            );
            let mut keys = [0usize; 4];
            set.wake();
            let began = Instant::now();
            assert_eq!(set.wait(&mut keys, 60_000), 0, "woken before: no key");
            assert!(began.elapsed() < Duration::from_secs(5));
            assert_eq!(set.wait(&mut keys, 20), 0, "the wake was taken");
            let waker = set.clone();
            let woke = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                waker.wake();
            });
            let began = Instant::now();
            assert_eq!(set.wait(&mut keys, 60_000), 0);
            assert!(
                began.elapsed() < Duration::from_secs(5),
                "the wake ended the wait from another thread"
            );
            woke.join().expect("the waker ends");
        }

        /// What the set's wake holds, read and written back as it was: how many writes it took.
        #[cfg(any(target_os = "linux", target_os = "android"))]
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
        #[cfg(any(target_os = "linux", target_os = "android"))]
        #[test]
        fn the_sets_wake_is_written_once_until_a_wait_takes_it() {
            let set = KernelSet::made().expect("the host makes a set");
            let mut keys = [0usize; 4];
            set.wake();
            set.wake();
            set.wake();
            assert_eq!(writes(&set), 1, "once until a wait takes it");
            let began = Instant::now();
            assert_eq!(set.wait(&mut keys, 60_000), 0, "the wake ends the wait");
            assert!(began.elapsed() < Duration::from_secs(5));
            assert_eq!(writes(&set), 0, "the wait took it");
            set.wake();
            set.wake();
            assert_eq!(writes(&set), 1, "once more after the wait took it");
            let began = Instant::now();
            assert_eq!(set.wait(&mut keys, 60_000), 0);
            assert!(
                began.elapsed() < Duration::from_secs(5),
                "the wake after a wait ends the next"
            );
        }

        /// A wait that never sleeps answers a held link by its key and a wake by no key, each at
        /// once, and nothing once its budget passed; the wait that sleeps takes the link it left.
        /// CONTROL: a quiet set is looked at for the whole budget. Turned red by a look that
        /// answers a wake as nothing found, which the owner would sleep past, or by one that ends
        /// before its budget.
        #[test]
        fn a_wait_kept_awake_answers_what_comes_inside_its_budget() {
            let set = KernelSet::made().expect("the host makes a set");
            let pair = Pair::made();
            let mut keys = [0usize; 4];
            assert!(set.hold(pair.on(), 6, false));
            let began = Instant::now();
            assert_eq!(set.wait_awake(&mut keys, 2_000_000), None, "CONTROL: quiet");
            assert!(began.elapsed() >= Duration::from_millis(2));
            set.wake();
            assert_eq!(set.wait_awake(&mut keys, 2_000_000), Some(0), "the wake");
            pair.send();
            assert_eq!(set.wait_awake(&mut keys, u64::MAX), Some(1), "the link");
            assert_eq!(keys[0], 6, "under its key");
            assert_eq!(set.wait(&mut keys, 1_000), 1, "level: still unread");
        }

        /// Whether `poll` finds the descriptor `handle` readable within `ms`.
        fn readable(handle: usize, ms: c_int) -> bool {
            let mut polled = libc::pollfd {
                fd: c_int::try_from(handle).expect("a descriptor"),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one live entry naming a descriptor the set holds open.
            let got = unsafe { libc::poll(&mut polled, 1, ms) };
            got == 1 && polled.revents & libc::POLLIN != 0
        }

        /// The set's handle is what a driver of an executor waits on in its owner's place: readable
        /// once a held link holds input, readable for a wake, and quiet once the wait bounded at
        /// nothing took what it found. CONTROL: quiet with nothing held ready. Turned red by a set
        /// that names no handle, or one whose readiness a held link's input does not reach.
        #[test]
        fn the_sets_handle_is_ready_while_a_held_link_or_its_wake_is() {
            let set = KernelSet::made().expect("the host makes a set");
            let handle = set.handle().expect("a kernel set names its descriptor");
            let pair = Pair::made();
            assert!(set.hold(pair.on(), 3, false));
            assert!(!readable(handle, 20), "CONTROL: nothing ready");
            pair.send();
            assert!(readable(handle, 1_000), "a held link's input");
            let mut keys = [0usize; 4];
            assert_eq!(set.wait(&mut keys, 0), 1, "the wait takes the link");
            pair.take();
            assert!(!readable(handle, 20), "quiet once the input is read");
            set.wake();
            assert!(readable(handle, 1_000), "the wake");
            assert_eq!(set.wait(&mut keys, 0), 0, "the wake answers no key");
            assert!(!readable(handle, 20), "quiet once the wake was taken");
        }
    }
}

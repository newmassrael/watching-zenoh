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

    use wz_runtime_coop::session_drive::{ReadySet, SessionWake, WaitOn};

    use super::{drain, FdWake};

    /// The key a set's own wake is registered under: a link's key is a row of a session's table,
    /// far below it.
    const WAKE_KEY: usize = usize::MAX;

    /// The most events one wait takes from the kernel; a set holding more ready links answers the
    /// rest at the next wait, which finds them ready at once.
    const EVENTS: usize = 32;

    /// The descriptor a set registers for `on`: a socket of this host's, or a session's wake of
    /// this host's, which a driver of the program's waits on beside the session's links; `None`
    /// for a handle of another stack's, which no set of this one can hold.
    fn descriptor(on: WaitOn) -> Option<c_int> {
        match on {
            WaitOn::Socket(handle) | WaitOn::Wake(handle) => c_int::try_from(handle).ok(),
            WaitOn::AppLink(_) | WaitOn::Event(_) => None,
        }
    }

    /// The set of this host's kernel.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub type KernelSet = EpollSet;
    /// The set of this host's kernel.
    #[cfg(target_os = "macos")]
    pub type KernelSet = KqueueSet;

    /// An `epoll` instance and the set's wake, registered in it under [`WAKE_KEY`].
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub struct EpollSet {
        epoll: c_int,
        wake: FdWake,
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    impl EpollSet {
        /// A set holding its wake alone; `None` where the kernel made no instance or no wake.
        pub fn made() -> Option<Self> {
            let wake = FdWake::open()?;
            // SAFETY: a flag argument; the call makes a descriptor or fails.
            let epoll = unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) };
            if epoll < 0 {
                return None;
            }
            let set = Self { epoll, wake };
            set.control(libc::EPOLL_CTL_ADD, set.wake.read, WAKE_KEY, false)
                .then_some(set)
        }

        /// The instance's own descriptor, readable while a link held is ready or the set's wake
        /// is: what a reactor of the program's registers to wait on the whole set.
        pub fn descriptor(&self) -> c_int {
            self.epoll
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
            SessionWake::wake(&self.wake);
        }

        fn wait(&self, keys: &mut [usize], timeout_ms: u32) -> usize {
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
            let got = usize::try_from(got).unwrap_or(0);
            let mut found = 0;
            for event in events.iter().take(got) {
                let key = event.u64 as usize;
                if key == WAKE_KEY {
                    drain(self.wake.read);
                    continue;
                }
                if let Some(slot) = keys.get_mut(found) {
                    *slot = key;
                    found += 1;
                }
            }
            found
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
    pub struct KqueueSet {
        queue: c_int,
        wake: FdWake,
    }

    #[cfg(target_os = "macos")]
    impl KqueueSet {
        /// A set holding its wake alone; `None` where the kernel made no queue or no wake.
        pub fn made() -> Option<Self> {
            let wake = FdWake::open()?;
            // SAFETY: no argument; the call makes a descriptor or fails.
            let queue = unsafe { libc::kqueue() };
            if queue < 0 {
                return None;
            }
            let set = Self { queue, wake };
            (super::set_close_on_exec(queue).is_ok()
                && set.change(set.wake.read, libc::EVFILT_READ, libc::EV_ADD, WAKE_KEY))
            .then_some(set)
        }

        /// The queue's own descriptor, readable while a link held is ready or the set's wake is:
        /// what a reactor of the program's registers to wait on the whole set.
        pub fn descriptor(&self) -> c_int {
            self.queue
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
            SessionWake::wake(&self.wake);
        }

        fn wait(&self, keys: &mut [usize], timeout_ms: u32) -> usize {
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
            let got = usize::try_from(got).unwrap_or(0);
            let mut found = 0;
            for event in events.iter().take(got) {
                let key = event.udata as usize;
                if key == WAKE_KEY {
                    drain(self.wake.read);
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
            found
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

        /// A session's wake is held beside the links, answered by its key once woken, and the set's
        /// own descriptor reads ready while it is: what a reactor of the program's waits on. CONTROL:
        /// a set with nothing ready reads not ready. Turned red by a set that refuses a wake, or a
        /// descriptor that is not the set's.
        #[test]
        fn a_sessions_wake_is_held_and_the_set_reads_ready_by_its_descriptor() {
            use wz_runtime_coop::session_drive::SessionWake;
            let set = KernelSet::made().expect("the host makes a set");
            let wake = super::FdWake::open().expect("the host makes a wake");
            assert!(set.hold(wake.on(), 9, false), "a session's wake is held");
            let mut look = libc::pollfd {
                fd: set.descriptor(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one live entry, for the length of the call.
            let quiet = unsafe { libc::poll(&mut look, 1, 0) };
            assert_eq!(quiet, 0, "CONTROL: nothing ready");
            wake.wake();
            // SAFETY: as above.
            let woken = unsafe { libc::poll(&mut look, 1, 1_000) };
            assert_eq!(woken, 1, "the set's descriptor reads ready");
            let mut keys = [0usize; 4];
            assert_eq!(set.wait(&mut keys, 1_000), 1);
            assert_eq!(keys[0], 9, "answered by the key it was held under");
        }
    }
}

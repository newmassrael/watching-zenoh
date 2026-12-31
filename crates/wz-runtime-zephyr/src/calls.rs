// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The socket calls whose answers a stream's waits, reads and writes and a datagram's sends are made
//! of: Zephyr's, and in a test build those of a stack in memory, so what a call asks of the stack,
//! and what is made of its answer, is told with no socket. A host's own calls of the same names are no stand-in for them:
//! they are another stack's, whose address families number otherwise and whose room is its own.

#[cfg(test)]
pub(crate) use in_memory::{
    close, errno, getsockopt, hold_us, poll, recv, send, sendto, setsockopt,
};
#[cfg(not(test))]
pub(crate) use zephyr_sys::socket::{close, getsockopt, poll, recv, send, sendto, setsockopt};

/// The calling thread's `errno`, asked right after the call that failed, in the numbers of
/// `zephyr_sys::errno`.
#[cfg(not(test))]
pub(crate) fn errno() -> core::ffi::c_int {
    extern "C" {
        /// `errno` is a macro Rust cannot read, so the board answers it from C.
        fn wz_net_errno() -> core::ffi::c_int;
    }
    // SAFETY: reads the calling thread's own `errno`.
    unsafe { wz_net_errno() }
}

/// Hold the calling thread for `us` microseconds and answer how many the hold took, which the
/// kernel rounds up to its tick.
#[cfg(not(test))]
pub(crate) fn hold_us(us: u32) -> u32 {
    extern "C" {
        /// The kernel's sleep, timed by its own clock: both are `static inline` in Zephyr's
        /// headers, so the board answers it from C.
        fn wz_net_hold_us(us: u32) -> u32;
    }
    // SAFETY: plain FFI with a value argument; blocks this thread alone.
    unsafe { wz_net_hold_us(us) }
}

/// A stack of the test's own: sockets whose bytes and room it sets, and the polls made on them.
#[cfg(test)]
pub(crate) mod in_memory {
    use core::ffi::{c_int, c_short, c_void};
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::vec::Vec;

    use zephyr_sys::errno::{EAGAIN, ENOBUFS};
    use zephyr_sys::socket::{
        PollFd, SockLen, Sockaddr, MSG_DONTWAIT, POLLIN, POLLOUT, SOL_SOCKET, SO_ERROR,
        SO_KEEPALIVE,
    };

    /// A poll the stack was asked: each descriptor with the events asked of it, and the time given
    /// it in milliseconds.
    pub(crate) type Polled = (Vec<(c_int, c_short)>, c_int);

    #[derive(Default)]
    struct Stream {
        /// Whether bytes wait to be read.
        queued: bool,
        /// How many bytes the stack takes before it is full.
        room: usize,
        keeps_alive: bool,
        /// What the connect ended with: `SO_ERROR`.
        error: c_int,
        /// What every read and write of it fails with, once its connection broke; `0` for none.
        broken: c_int,
    }

    #[derive(Default)]
    struct Stack {
        streams: BTreeMap<c_int, Stream>,
        opened: c_int,
        polled: Option<Polled>,
        /// The holds asked for, in microseconds.
        held: Vec<u32>,
        /// What a `poll` fails with; `0` for one that answers.
        unpolled: c_int,
        errno: c_int,
    }

    std::thread_local! {
        static STACK: RefCell<Stack> = RefCell::default();
    }

    fn on<T>(fd: c_int, act: impl FnOnce(&mut Stream) -> T) -> T {
        STACK.with_borrow_mut(|stack| {
            act(stack
                .streams
                .get_mut(&fd)
                .unwrap_or_else(|| panic!("{fd} is no open descriptor of the stack")))
        })
    }

    /// Open a stream that has `room` bytes of room, with bytes to read where `queued`.
    pub(crate) fn stream(room: usize, queued: bool) -> c_int {
        STACK.with_borrow_mut(|stack| {
            stack.opened += 1;
            let opened = Stream {
                queued,
                room,
                ..Stream::default()
            };
            stack.streams.insert(stack.opened, opened);
            stack.opened
        })
    }

    /// The peer read: `fd` has `room` bytes of room.
    pub(crate) fn make_room(fd: c_int, room: usize) {
        on(fd, |stream| stream.room = room);
    }

    /// The connect begun on `fd` ended with `error`.
    pub(crate) fn end_connect(fd: c_int, error: c_int) {
        on(fd, |stream| stream.error = error);
    }

    /// The connection of `fd` broke: its reads and writes fail with `error`.
    pub(crate) fn break_stream(fd: c_int, error: c_int) {
        on(fd, |stream| stream.broken = error);
    }

    /// Every `poll` fails with `error` from here; `0` has them answer again.
    pub(crate) fn fail_polls(error: c_int) {
        STACK.with_borrow_mut(|stack| stack.unpolled = error);
    }

    /// The `errno` of the last call that failed.
    pub(crate) fn errno() -> c_int {
        STACK.with_borrow(|stack| stack.errno)
    }

    /// A call that failed with `error`.
    fn failed(error: c_int) -> isize {
        STACK.with_borrow_mut(|stack| stack.errno = error);
        -1
    }

    /// Whether `fd` was set to be kept alive.
    pub(crate) fn keeps_alive(fd: c_int) -> bool {
        on(fd, |stream| stream.keeps_alive)
    }

    /// The kernel's tick, at which every hold ends.
    const TICK_US: u32 = 10_000;

    /// Every hold ends at the tick after the time asked.
    pub(crate) fn hold_us(us: u32) -> u32 {
        STACK.with_borrow_mut(|stack| stack.held.push(us));
        us.next_multiple_of(TICK_US)
    }

    /// The holds asked for since the last look, taken.
    pub(crate) fn holds() -> Vec<u32> {
        STACK.with_borrow_mut(|stack| core::mem::take(&mut stack.held))
    }

    /// The last poll the stack was asked, taken.
    pub(crate) fn last_poll() -> Option<Polled> {
        STACK.with_borrow_mut(|stack| stack.polled.take())
    }

    /// The events each descriptor has, answered at once whatever the time: nothing here comes later.
    pub(crate) unsafe fn poll(fds: *mut PollFd, nfds: c_int, timeout_ms: c_int) -> c_int {
        let refused = STACK.with_borrow(|stack| stack.unpolled);
        if refused != 0 {
            failed(refused);
            return -1;
        }
        let count = usize::try_from(nfds).expect("a count of entries");
        // SAFETY: the caller passes `nfds` live entries, as it does Zephyr's call.
        let fds = unsafe { core::slice::from_raw_parts_mut(fds, count) };
        let asked = fds.iter().map(|entry| (entry.fd, entry.events)).collect();
        STACK.with_borrow_mut(|stack| stack.polled = Some((asked, timeout_ms)));
        let mut answered = 0;
        for entry in fds {
            let has = on(entry.fd, |stream| {
                let broken = stream.broken != 0;
                (if stream.queued || broken { POLLIN } else { 0 })
                    | (if stream.room > 0 || broken {
                        POLLOUT
                    } else {
                        0
                    })
            });
            entry.revents = entry.events & has;
            answered += c_int::from(entry.revents != 0);
        }
        answered
    }

    /// What the stack has room for of the `len` bytes, or the failure a full one answers.
    pub(crate) unsafe fn send(fd: c_int, _: *const c_void, len: usize, flags: c_int) -> isize {
        assert_eq!(flags, MSG_DONTWAIT, "a send that waits holds up its thread");
        let taken = on(fd, |stream| {
            if stream.broken != 0 {
                return Err(stream.broken);
            }
            if stream.room == 0 {
                return Err(EAGAIN);
            }
            let taken = len.min(stream.room);
            stream.room -= taken;
            Ok(taken)
        });
        match taken {
            Ok(taken) => isize::try_from(taken).expect("no more than a buffer holds"),
            Err(error) => failed(error),
        }
    }

    /// The whole datagram, or the failure of a stack that has no buffer for all of it.
    pub(crate) unsafe fn sendto(
        fd: c_int,
        _: *const c_void,
        len: usize,
        flags: c_int,
        _: *const Sockaddr,
        _: SockLen,
    ) -> isize {
        assert_eq!(flags, MSG_DONTWAIT, "a send that waits holds up its thread");
        let refused = on(fd, |socket| {
            if socket.broken != 0 {
                return socket.broken;
            }
            match socket.room.checked_sub(len) {
                Some(left) => {
                    socket.room = left;
                    0
                }
                None => ENOBUFS,
            }
        });
        match refused {
            0 => isize::try_from(len).expect("no more than a buffer holds"),
            error => failed(error),
        }
    }

    /// The end of the stream, there being no bytes in memory, or the failure of a broken one.
    pub(crate) unsafe fn recv(fd: c_int, _: *mut c_void, _: usize, _: c_int) -> isize {
        match on(fd, |stream| stream.broken) {
            0 => 0,
            error => failed(error),
        }
    }

    pub(crate) unsafe fn setsockopt(
        fd: c_int,
        level: c_int,
        name: c_int,
        value: *const c_void,
        _: SockLen,
    ) -> c_int {
        if (level, name) == (SOL_SOCKET, SO_KEEPALIVE) {
            // SAFETY: the option's value is a live `c_int`, as Zephyr's call takes it.
            let on_or_off = unsafe { value.cast::<c_int>().read() };
            on(fd, |stream| stream.keeps_alive = on_or_off != 0);
        }
        0
    }

    pub(crate) unsafe fn getsockopt(
        fd: c_int,
        level: c_int,
        name: c_int,
        value: *mut c_void,
        _: *mut SockLen,
    ) -> c_int {
        if (level, name) != (SOL_SOCKET, SO_ERROR) {
            return -1;
        }
        // SAFETY: the option's value is a live, writable `c_int`, as Zephyr's call takes it.
        unsafe { value.cast::<c_int>().write(on(fd, |stream| stream.error)) };
        0
    }

    pub(crate) unsafe fn close(fd: c_int) -> c_int {
        let closed = STACK.with_borrow_mut(|stack| stack.streams.remove(&fd));
        assert!(closed.is_some(), "{fd} is closed twice, or was never open");
        0
    }
}

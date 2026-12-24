// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The socket calls whose answers the waits and the writes of this crate read: Zephyr's, and in a
//! test build those of a stack in memory, so what a wait asks of the stack, and what is made of its
//! answer, is told with no socket. A host's own calls of the same names are no stand-in for them:
//! they are another stack's, whose address families number otherwise and whose room is its own.

#[cfg(test)]
pub(crate) use in_memory::{close, getsockopt, poll, send, setsockopt};
#[cfg(not(test))]
pub(crate) use zephyr_sys::socket::{close, getsockopt, poll, send, setsockopt};

/// A stack of the test's own: streams whose bytes and room it sets, and the polls made on them.
#[cfg(test)]
pub(crate) mod in_memory {
    use core::ffi::{c_int, c_short, c_void};
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::vec::Vec;

    use zephyr_sys::socket::{
        PollFd, SockLen, MSG_DONTWAIT, POLLIN, POLLOUT, SOL_SOCKET, SO_ERROR, SO_KEEPALIVE,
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
    }

    #[derive(Default)]
    struct Stack {
        streams: BTreeMap<c_int, Stream>,
        opened: c_int,
        polled: Option<Polled>,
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

    /// Whether `fd` was set to be kept alive.
    pub(crate) fn keeps_alive(fd: c_int) -> bool {
        on(fd, |stream| stream.keeps_alive)
    }

    /// The last poll the stack was asked, taken.
    pub(crate) fn last_poll() -> Option<Polled> {
        STACK.with_borrow_mut(|stack| stack.polled.take())
    }

    /// The events each descriptor has, answered at once whatever the time: nothing here comes later.
    pub(crate) unsafe fn poll(fds: *mut PollFd, nfds: c_int, timeout_ms: c_int) -> c_int {
        let count = usize::try_from(nfds).expect("a count of entries");
        // SAFETY: the caller passes `nfds` live entries, as it does Zephyr's call.
        let fds = unsafe { core::slice::from_raw_parts_mut(fds, count) };
        let asked = fds.iter().map(|entry| (entry.fd, entry.events)).collect();
        STACK.with_borrow_mut(|stack| stack.polled = Some((asked, timeout_ms)));
        let mut answered = 0;
        for entry in fds {
            let has = on(entry.fd, |stream| {
                (if stream.queued { POLLIN } else { 0 })
                    | (if stream.room > 0 { POLLOUT } else { 0 })
            });
            entry.revents = entry.events & has;
            answered += c_int::from(entry.revents != 0);
        }
        answered
    }

    /// What the stack has room for of the `len` bytes, or the failure a full one answers.
    pub(crate) unsafe fn send(fd: c_int, _: *const c_void, len: usize, flags: c_int) -> isize {
        assert_eq!(flags, MSG_DONTWAIT, "a send that waits holds up its thread");
        on(fd, |stream| {
            if stream.room == 0 {
                return -1;
            }
            let taken = len.min(stream.room);
            stream.room -= taken;
            isize::try_from(taken).expect("no more than a buffer holds")
        })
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

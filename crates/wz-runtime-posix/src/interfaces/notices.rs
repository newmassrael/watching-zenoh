// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The kernel's notices of its interfaces and their addresses, beside a group's joined socket: what
//! tells a member that sends nothing that the interface it joined by went, or came back as another.
//! A notice says that something changed and no more; what became of the group's own interface is
//! asked of the host after it (`super::standing`). Taken at the join, with nothing from the heap.

use core::ffi::c_int;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, Ordering};

use wz_runtime_coop::session_drive::WaitOn;

use super::asked::Socket;

/// The multicast groups of the routing socket whose notices are taken: the interfaces, and the
/// addresses of each family.
const CHANGES: libc::c_int =
    libc::RTMGRP_LINK | libc::RTMGRP_IPV4_IFADDR | libc::RTMGRP_IPV6_IFADDR;

/// The kernel's notices, and one descriptor that is ready when a notice came or the group's joined
/// socket holds input, by which a wait over several links names both.
pub(crate) struct Notices {
    route: Socket,
    both: Socket,
}

impl Notices {
    /// The notices of this host beside the group's joined socket `joined`; `None` where the host
    /// gives none, which the log says once in the process: such a group asks for its interface at its
    /// beacons and its refused sends alone.
    pub(crate) fn beside(joined: WaitOn) -> Option<Self> {
        static REFUSED: AtomicBool = AtomicBool::new(false);
        let notices = Self::taken().filter(|notices| notices.holds(joined));
        if notices.is_none() && !REFUSED.swap(true, Ordering::Relaxed) {
            wz_session_core::diag_warn!(
                "the host gives no notice of its interfaces: a group whose interface is made again \
                 is joined again at its next beacon"
            );
        }
        notices
    }

    /// The routing socket in the groups of [`CHANGES`], and the descriptor of both.
    fn taken() -> Option<Self> {
        let route = Socket::open(
            libc::AF_NETLINK,
            libc::SOCK_RAW | libc::SOCK_NONBLOCK,
            libc::NETLINK_ROUTE,
        )?;
        // SAFETY: an all-zero `sockaddr_nl` names no socket but the one the kernel numbers.
        let mut own: libc::sockaddr_nl = unsafe { core::mem::zeroed() };
        own.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        own.nl_groups = CHANGES as u32;
        // SAFETY: `own` is whole and live for the call, its size given.
        let bound = unsafe {
            libc::bind(
                route.0,
                core::ptr::from_ref(&own).cast(),
                size_of::<libc::sockaddr_nl>() as libc::socklen_t,
            )
        };
        if bound != 0 {
            return None;
        }
        // SAFETY: a flag argument; the call makes a descriptor or fails.
        let both = Socket::of(unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) })?;
        let notices = Self { route, both };
        notices.registers(notices.route.0).then_some(notices)
    }

    /// Hold the group's joined socket `joined` beside the notices: the one of the join, and each put
    /// in its place, as the kernel lets go of a registration with the socket it was of.
    pub(crate) fn holds(&self, joined: WaitOn) -> bool {
        match joined {
            WaitOn::Socket(joined) => c_int::try_from(joined).is_ok_and(|fd| self.registers(fd)),
            WaitOn::AppLink(_) | WaitOn::Wake(_) | WaitOn::Event(_) => false,
        }
    }

    fn registers(&self, fd: c_int) -> bool {
        let mut event = libc::epoll_event {
            events: libc::EPOLLIN as u32,
            u64: fd as u64,
        };
        // SAFETY: the instance this holds and a live event the call reads; a descriptor that is not
        // open is refused, not touched.
        unsafe { libc::epoll_ctl(self.both.0, libc::EPOLL_CTL_ADD, fd, &mut event) == 0 }
    }

    /// What a wait names both by.
    pub(crate) fn wait_on(&self) -> Option<WaitOn> {
        crate::net::wait_on(self.both.0)
    }

    /// Wait for at most `timeout_ms` for input of the joined socket or a notice, which is taken:
    /// whether a notice came, and whether input did. Neither where the time ran out or a signal cut
    /// the wait short.
    pub(crate) fn wait(&self, timeout_ms: c_int) -> (bool, bool) {
        let mut events = [libc::epoll_event { events: 0, u64: 0 }; 2];
        // SAFETY: the instance this holds and a live array of the two events asked for; the timeout
        // bounds the wait.
        let got = unsafe { libc::epoll_wait(self.both.0, events.as_mut_ptr(), 2, timeout_ms) };
        let route = self.route.0 as u64;
        let (mut noticed, mut input) = (false, false);
        for event in events.iter().take(usize::try_from(got).unwrap_or(0)) {
            // Read by value: the kernel's event is packed on some machines.
            let of = event.u64;
            if of == route {
                noticed = self.came();
            } else {
                input = true;
            }
        }
        (noticed, input)
    }

    /// Take every notice that came: whether one did, or was lost for want of room.
    pub(crate) fn came(&self) -> bool {
        let mut came = false;
        loop {
            let mut head = 0u8;
            // SAFETY: one byte is writable; the rest of each notice is let go of unread.
            let read = unsafe {
                libc::recv(
                    self.route.0,
                    core::ptr::from_mut(&mut head).cast(),
                    1,
                    libc::MSG_DONTWAIT,
                )
            };
            if read > 0 {
                came = true;
                continue;
            }
            match crate::net::errno() {
                _ if read == 0 => return came,
                libc::ENOBUFS => came = true,
                libc::EINTR => {}
                _ => return came,
            }
        }
    }
}

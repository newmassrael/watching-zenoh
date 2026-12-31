// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a wait for a group's input names: the group's joined sockets and, where the host gives them,
//! the kernel's notices of its interfaces and their addresses, which tell a member that sends nothing
//! that the interface it joined by went, or came back as another. A notice says that something
//! changed and no more; what became of the group's own interface is asked of the host after it
//! (`super::standing`). Taken at the join, with nothing from the heap.

use core::ffi::c_int;
use core::mem::size_of;

use wz_runtime_coop::session_drive::WaitOn;

use super::asked::Socket;

/// The multicast groups of the routing socket whose notices are taken: the interfaces, and the
/// addresses of each family.
#[cfg(target_os = "linux")]
const CHANGES: libc::c_int =
    libc::RTMGRP_LINK | libc::RTMGRP_IPV4_IFADDR | libc::RTMGRP_IPV6_IFADDR;

/// The kernel's notices, where it gives them, and one descriptor that is ready when a notice came or
/// one of the group's joined sockets holds input, by which a wait over several links names them all.
pub(crate) struct Notices {
    route: Option<Socket>,
    set: Socket,
}

impl Notices {
    /// Whether the wait for them is one beside the joined socket's own ([`Self::wait`]).
    pub(crate) const WAITED_FOR: bool = true;

    /// The notices of this host beside the group's joined socket `joined`, for a link that `stands` on
    /// an interface; `None` where the host gives none, which the log says once in the process: such a
    /// group asks for its interface at its beacons and its refused sends alone. A link whose joined
    /// socket is not `alone` has the set without them, which the others are put in ([`Self::holds`]);
    /// `None` then where the host has no descriptor for it.
    pub(crate) fn beside(joined: WaitOn, stands: bool, alone: bool) -> Option<Self> {
        let route = if stands { Self::route() } else { None };
        let notices = if alone && route.is_none() {
            None
        } else {
            Self::of(route).filter(|notices| notices.holds(joined))
        };
        #[cfg(target_os = "linux")]
        if stands
            && notices
                .as_ref()
                .is_none_or(|notices| notices.route.is_none())
        {
            super::no_notices_given();
        }
        notices
    }

    /// Android's notices are the system's own, not a program's to take.
    #[cfg(target_os = "android")]
    fn route() -> Option<Socket> {
        None
    }

    /// The routing socket in the groups of [`CHANGES`].
    #[cfg(target_os = "linux")]
    fn route() -> Option<Socket> {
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
        (bound == 0).then_some(route)
    }

    /// The set of the notices `route` gives, where there are any.
    fn of(route: Option<Socket>) -> Option<Self> {
        // SAFETY: a flag argument; the call makes a descriptor or fails.
        let set = Socket::of(unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) })?;
        let notices = Self { route, set };
        let holds = (notices.route.as_ref()).is_none_or(|route| notices.registers(route.0));
        holds.then_some(notices)
    }

    /// Hold a joined socket of the group, `joined`, in the set: each of the join, and each put in the
    /// place of one, as the kernel lets go of a registration with the socket it was of.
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
        unsafe { libc::epoll_ctl(self.set.0, libc::EPOLL_CTL_ADD, fd, &mut event) == 0 }
    }

    /// What a wait names the set by.
    pub(crate) fn wait_on(&self) -> Option<WaitOn> {
        crate::net::wait_on(self.set.0)
    }

    /// Wait for at most `timeout_ms` for input of a joined socket or a notice, which is taken:
    /// whether a notice came, and whether input did. Neither where the time ran out or a signal cut
    /// the wait short.
    pub(crate) fn wait(&mut self, timeout_ms: c_int) -> (bool, bool) {
        let mut events = [libc::epoll_event { events: 0, u64: 0 }; 2];
        // SAFETY: the instance this holds and a live array of the two events asked for; the timeout
        // bounds the wait.
        let got = unsafe { libc::epoll_wait(self.set.0, events.as_mut_ptr(), 2, timeout_ms) };
        let route = self.route.as_ref().map(|route| route.0 as u64);
        let (mut noticed, mut input) = (false, false);
        for event in events.iter().take(usize::try_from(got).unwrap_or(0)) {
            // Read by value: the kernel's event is packed on some machines.
            let of = event.u64;
            if Some(of) == route {
                noticed = self.came();
            } else {
                input = true;
            }
        }
        (noticed, input)
    }

    /// Take every notice that came: whether one did, or was lost for want of room.
    pub(crate) fn came(&mut self) -> bool {
        let Some(route) = &self.route else {
            return false;
        };
        let mut came = false;
        loop {
            let mut head = 0u8;
            // SAFETY: one byte is writable; the rest of each notice is let go of unread.
            let read = unsafe {
                libc::recv(
                    route.0,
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

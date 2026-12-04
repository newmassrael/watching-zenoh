// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The calls a host's UDP socket makes in a scouting window's wait: its entry of the set the
//! window polls, and the one poll over that set. Apart from `net`, whose unicast socket they are
//! made on, so that a build's bytes for its scouting are read as its scouting's.

use core::ffi::c_int;

use super::PosixUdpSocket;

impl PosixUdpSocket {
    /// This socket as an entry of a set waited on for a datagram ([`Self::wait_readable_among`]).
    pub(crate) fn readable_entry(&self) -> libc::pollfd {
        libc::pollfd {
            fd: self.fd,
            events: libc::POLLIN,
            revents: 0,
        }
    }

    /// Wait up to `timeout_ms` milliseconds for any socket of `set` to have a datagram: one `poll`
    /// over the set, which with none passes the time. The set is the caller's, made once with the
    /// sockets it watches; `poll` writes only what it found in each entry.
    pub(crate) fn wait_readable_among(set: &mut [libc::pollfd], timeout_ms: c_int) {
        // SAFETY: `set` is live for the call and its length is the count passed; every descriptor
        // is one of a socket the caller holds for the call, and the timeout bounds the wait. A
        // failed or interrupted wait returns early, and the read that follows reports the error.
        unsafe { libc::poll(set.as_mut_ptr(), set.len() as libc::nfds_t, timeout_ms) };
    }

    /// Leave `entry` out of every wait of its set: `poll` passes over an entry of a negative
    /// descriptor and reports nothing for it.
    pub(crate) fn ignore_entry(entry: &mut libc::pollfd) {
        entry.fd = -1;
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether an overlapped Winsock call leaves a packet on its completion port: the one place that
//! says so, for a receive, a send and an accept, so a socket's count of packets owed follows it.
//!
//! Microsoft's text of `WSARecv`, `WSARecvFrom` and `WSASend` alike: the code
//! `WSA_IO_PENDING` "indicates that the overlapped operation has been successfully initiated and
//! that completion will be indicated at a later time. Any other error code indicates that the
//! overlapped operation was not successfully initiated and no completion indication will occur."
//! `WSAEMSGSIZE` answered by the call is one of those others. Its text of `AcceptEx` says the first
//! half alone. A call that succeeds is indicated
//! all the same, unless the socket has `FILE_SKIP_COMPLETION_PORT_ON_SUCCESS`
//! (`SetFileCompletionNotificationModes`): no entry is queued where "a request returns success
//! immediately without returning ERROR_PENDING".
//!
//! No Win32 in sight, so a Linux build checks the rule.

/// `WSA_IO_PENDING`: the operation was started and will complete later.
pub(crate) const IO_PENDING: i32 = 997;

/// Whether the call that returned `rc`, zero for success, with the Winsock code `error` where it
/// failed, leaves a packet on the port of a socket that `skips` the packet of a completion in
/// place.
pub(crate) const fn leaves_packet(rc: i32, error: i32, skips: bool) -> bool {
    if rc == 0 {
        !skips
    } else {
        error == IO_PENDING
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WSAEMSGSIZE: i32 = 10_040;
    const WSAECONNRESET: i32 = 10_054;
    const FAILED: i32 = -1;

    /// The table of `docs/design/windows-receive-owner.md`, section 5, whole: turned red by any row
    /// answered the other way, a receive cut short in the call among them.
    #[test]
    fn a_call_leaves_a_packet_where_the_system_says_one_comes() {
        for (rc, error, skips, leaves) in [
            (0, 0, true, false),
            (0, 0, false, true),
            (FAILED, IO_PENDING, true, true),
            (FAILED, IO_PENDING, false, true),
            (FAILED, WSAEMSGSIZE, true, false),
            (FAILED, WSAEMSGSIZE, false, false),
            (FAILED, WSAECONNRESET, true, false),
            (FAILED, WSAECONNRESET, false, false),
        ] {
            assert_eq!(
                leaves_packet(rc, error, skips),
                leaves,
                "returned {rc}, code {error}, skips {skips}"
            );
        }
    }

    /// The code of a call before it, which the thread keeps, says nothing of one that succeeded.
    #[test]
    fn a_call_that_succeeded_is_not_read_by_an_older_code() {
        assert!(!leaves_packet(0, IO_PENDING, true));
        assert!(leaves_packet(0, WSAEMSGSIZE, false));
    }
}

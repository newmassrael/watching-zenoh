// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Windows' notices that an address of the host came, went or changed, beside a group's joined
//! socket, as Linux's are (`notices.rs`). They are told through the socket's own place on its
//! session's completion port (`AddressNotices`): a wait on the socket ends at one, and the read it
//! leads to finds no datagram and asks for it here. An interface that goes takes its addresses
//! with it, and one that comes back holds one once the system gives it, which is what a group's
//! link is told of.

use core::ffi::c_int;

use wz_runtime_coop::session_drive::WaitOn;

use crate::windows::AddressNotices;

/// The system's notices, told to the group's joined socket.
pub(crate) enum Notices {
    /// Not asked for yet: the socket has no place on a port before its session placed the link.
    Unasked { joined: usize },
    /// Asked for, and told.
    Told(AddressNotices),
    /// The system gives none, which the log said.
    Refused,
}

impl Notices {
    /// Whether the wait for them is one beside the joined socket's own, which ends at them here.
    pub(crate) const WAITED_FOR: bool = false;

    /// The notices told to the group's joined socket `joined`.
    pub(crate) fn beside(joined: WaitOn) -> Option<Self> {
        match joined {
            WaitOn::Socket(joined) => Some(Self::Unasked { joined }),
            WaitOn::AppLink(_) | WaitOn::Wake(_) | WaitOn::Event(_) => None,
        }
    }

    /// See Linux's: a link here is never laid on other sockets.
    pub(crate) fn holds(&self, _joined: WaitOn) -> bool {
        true
    }

    /// Nothing beside the joined socket itself.
    pub(crate) fn wait_on(&self) -> Option<WaitOn> {
        None
    }

    /// See Linux's: no wait of this host is made apart from its session's.
    pub(crate) fn wait(&mut self, _timeout_ms: c_int) -> (bool, bool) {
        (self.came(), true)
    }

    /// Whether a notice came since this was last asked. The first time the joined socket has a
    /// place on a port they are asked for, and the answer is yes, since what changed between the
    /// join and then was told to nobody.
    pub(crate) fn came(&mut self) -> bool {
        match self {
            Self::Told(notices) => notices.came(),
            Self::Refused => false,
            Self::Unasked { joined } => {
                let Some(asked) = AddressNotices::of(*joined) else {
                    return false;
                };
                *self = match asked {
                    Ok(notices) => Self::Told(notices),
                    Err(_) => {
                        super::no_notices_given();
                        Self::Refused
                    }
                };
                true
            }
        }
    }
}

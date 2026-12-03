// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The value that names links of a session, which three door families share: the doors that state
//! a set (`switch-doors`, `crate::link_sets`), the door that reads where a token stands
//! (`token-state`, `crate::token_state`) and the doors that answer a write filter link by link
//! (`matching-links`, `crate::link_reads`). A build of any of them has it.

/// A set of the session's links, one bit per slot: bit `n` names slot `n`. The dialled link is
/// slot 0, the port in row `n` of the listen list slot `n + 1`, the group in row `k` of the list
/// of groups slot `32 + k`. A value that names no slot is no set, and every door that takes one
/// refuses it. The 64 slots are fixed: a set of more links is a new type.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_link_set_t {
    /// The slots of the set, bit `n` for slot `n`.
    pub slots: u64,
}

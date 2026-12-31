// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The value that names links of a session, which three door families share: the doors that state
//! a set (`switch-doors`, `crate::link_sets`), the door that reads where a token stands
//! (`token-state`, `crate::token_state`) and the doors that answer a write filter link by link
//! (`matching-links`, `crate::link_reads`). A build of any of them has it.

/// A set of the session's links, one bit per slot: bit `n` names slot `n`, numbered by the row
/// each link came from (`wz_session_core::link_restriction`, `ZEXT_LINK_SLOT_*` in
/// `zext/links.h`). A value that names no slot is no set, and every door that takes one refuses
/// it. The 64 slots are fixed: a set of more links is a new type.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_link_set_t {
    /// The slots of the set, bit `n` for slot `n`.
    pub slots: u64,
}

/// How a declaration's set of links is read, bits of `ZEXT_LINK_RULE_*` (`entity-link-rules`): zero
/// for the reading with no rule. A build has it where a declaration states one.
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
pub type zext_link_rule_t = u8;

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! [`SendAs`], how one publication rides the wire. It holds a priority and two flags and
//! nothing that allocates, so every build compiles it, where the options of a publish need
//! `alloc`. What reads a message's QoS byte needs a storage profile, as `crate::sample` does.

use crate::qos::Priority;

/// How a publication is sent (`session_actions::SessionLinkActions::send_plain_put_qos` and its
/// twins): on the reliable or the best-effort channel of `priority`'s conduit, and flushed at once
/// when `express`, past the batching window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendAs {
    /// The reliable channel, or the best-effort one.
    pub reliable: bool,
    /// Sent at once, past the batching window.
    pub express: bool,
    /// The conduit's priority.
    pub priority: Priority,
}

impl SendAs {
    /// On `priority`'s conduit, for a sender that states its express flag in the message's own `qos`
    /// alone.
    #[cfg(feature = "storage-profile")]
    pub const fn by_qos(qos: crate::sample::QosLevel, reliable: bool, priority: Priority) -> Self {
        Self {
            reliable,
            express: qos.is_express(),
            priority,
        }
    }
}

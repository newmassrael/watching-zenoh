// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the walk of a frame read where it lies asks of each record before it is lent: the
//! session's namespace (`routing-namespace`), which strips a record's key in place or drops it,
//! and a group member's declarations (`multicast-declarations`), which the member's tables absorb
//! as they were sent, before any namespace reads them.

use wz_codecs::wireexpr::WireexprView;

/// What the walk of a frame read where it lies asks of each record before it is lent: whether
/// the session keeps it, its key expression changed in place to what the session reads it as. The
/// record's key names a range of the same frame either way, and nothing is copied. Every method
/// keeps the record as it is unless an implementation says otherwise, which is the walk of a
/// session with no namespace.
pub trait LentIngress {
    /// Whether every record is kept as it was sent, so a walk may hand one without asking it of
    /// that one. `false` unless an implementation says otherwise, as one that changes a record
    /// keeps the default.
    fn keeps_all(&self) -> bool {
        false
    }

    /// A Push's key expression: `false` drops the Push.
    fn push(&mut self, _key: &mut WireexprView<'_>) -> bool {
        true
    }

    /// A Request's or a Response's key expression: `false` drops the record.
    fn keyed(&mut self, _key: &mut WireexprView<'_>) -> bool {
        true
    }

    /// A Declare: `false` drops it.
    #[cfg(feature = "codec-declare")]
    fn declare(&mut self, _declare: &mut wz_codecs::declare::DeclareView<'_>) -> bool {
        true
    }

    /// An Interest: `false` drops it.
    fn interest(&mut self, _interest: &mut wz_codecs::interest::InterestView<'_>) -> bool {
        true
    }
}

/// The walk of a session with no namespace: every record kept as it is.
impl LentIngress for () {
    fn keeps_all(&self) -> bool {
        true
    }
}

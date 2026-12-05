// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! zenoh's `{connect,listen}.timeout_ms`, as the configuration's reader holds it. The phase
//! itself, and what a host does when it spends this budget, is the runtime's
//! (`wz_runtime_tokio::startup_phase`); the budget is the document's, so it is read here.

use std::time::Duration;

/// zenoh's `{connect,listen}.timeout_ms` — the budget the WHOLE phase gets,
/// with upstream's three-way reading of one integer.
///
/// A newtype over the `i64` upstream stores rather than a three-variant enum,
/// and the field is PRIVATE, which is the whole of the design here. The three
/// readings are `< 0` (no bound), `== 0` (do not retry at all) and `> 0` (this
/// many milliseconds), so a `Bounded(0)` variant would be a fourth state that
/// means one of the other two depending on who asks — exactly the degenerate
/// value `RetryPolicy` types its periods `u64` to make unrepresentable.
/// [`Self::from_ms`] is the only way in, and it maps a zero onto
/// [`Self::NO_RETRY`] by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhaseBudget(i64);

impl PhaseBudget {
    /// Upstream's `-1` — the phase is never cut off. The router and peer
    /// default for `connect`.
    pub const UNBOUNDED: Self = Self(-1);

    /// Upstream's `0` — ONE attempt per endpoint, never re-tried. The client
    /// default for `connect`, and every mode's default for `listen`.
    ///
    /// Not "a budget of zero milliseconds": upstream does not arm the
    /// `tokio::time::timeout` wrap at all for this value
    /// (`orchestrator.rs:319`, `:503`), so a phase configured this way is not
    /// one that instantly elapses — it is one that never retries.
    pub const NO_RETRY: Self = Self(0);

    /// Read the key's value. Every negative collapses onto [`Self::UNBOUNDED`],
    /// which is upstream's own reading (`ms_to_duration` answers
    /// `Duration::MAX` for any `ms < 0`, not for `-1` alone).
    pub fn from_ms(ms: i64) -> Self {
        if ms < 0 {
            Self::UNBOUNDED
        } else {
            Self(ms)
        }
    }

    /// The value as the file would spell it, so a round-trip through this type
    /// is lossless for every input a document can carry.
    pub fn as_ms(self) -> i64 {
        self.0
    }

    /// Does this budget permit a SECOND attempt at all?
    ///
    /// Upstream asks it as `get_global_{connect,listener}_timeout().is_zero()`,
    /// one half of the disjunction that selects the no-retry arm
    /// (`orchestrator.rs:355`, `:525`). The other half is the SCHEDULE's, which
    /// is why [`PhasePolicy::arm`] takes one.
    pub fn permits_retry(self) -> bool {
        self.0 != 0
    }

    /// The wall-clock the phase may run for, or `None` when it runs untimed.
    ///
    /// `None` for BOTH [`Self::UNBOUNDED`] and [`Self::NO_RETRY`], and that is
    /// not a collapse of the two: neither arms upstream's timeout wrap. They
    /// differ in [`Self::permits_retry`], which is the question that separates
    /// them.
    pub fn deadline(self) -> Option<Duration> {
        (self.0 > 0).then(|| Duration::from_millis(self.0 as u64))
    }
}

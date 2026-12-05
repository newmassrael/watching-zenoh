// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A periodic job as this crate's engines hold it: run and stopped through its hold
//! ([`HeldTick`]), and, for a job a subscriber's column owns
//! ([`wz_capi_port::Tick::owner`]), the column held until the job's last holder lets it go, which
//! is after its last run: a run a stop did not wait for finds the column's place standing.

use std::sync::Arc;

use wz_capi_port::Tick;
use wz_session_core::held_tick::HeldTick;

/// A periodic job, shared by the task that runs it and the table its stop finds it in.
pub struct HeldJob {
    tick: Arc<HeldTick<Tick>>,
    /// The column that owns the job, let go of after the job's hold.
    _column: Option<Arc<dyn Send + Sync>>,
}

impl HeldJob {
    /// `tick`, held to be run and stopped, and the column it is owned by held with it.
    pub fn of(tick: Tick) -> Arc<Self> {
        #[cfg(feature = "advanced")]
        let column = tick.owner().and_then(crate::column::held_by);
        #[cfg(not(feature = "advanced"))]
        let column = None;
        Arc::new(Self {
            tick: HeldTick::in_arc(tick),
            _column: column,
        })
    }

    /// Run the job once ([`HeldTick::run`]).
    pub fn run(&self) -> bool {
        self.tick.run()
    }

    /// Stop the job ([`HeldTick::stop`]).
    pub fn stop(&self, delivers_here: bool) {
        self.tick.stop(delivers_here);
    }
}

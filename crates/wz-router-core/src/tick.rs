// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The time the router's tables are told: a reading of the engine's monotonic clock, handed in
//! by the caller, so the tables read no clock of their own.

/// A reading of the monotonic clock of the engine that holds the tables. The tables only compare
/// readings, a deadline against the time a sweep is made at, so the unit is the engine's: it
/// stamps every deadline and every sweep with the same clock in the same unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tick(pub u64);

/// The monotonic clock of the engine that runs a router, as the router reads it: microseconds
/// since an origin the engine fixes. Every time the router reads (a pending deadline, a held
/// message's age, an interceptor's rate, how long a slow path took) is a reading of this one
/// clock, so an engine that steps the router on a clock of its own, or a test that scripts one,
/// moves all of them together.
pub type RouterClock = alloc::sync::Arc<dyn Fn() -> u64 + Send + Sync>;

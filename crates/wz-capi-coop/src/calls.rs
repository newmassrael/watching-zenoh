// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the engine's planes are made of, as the engine's build names it (`CoopCalls`): the one
//! type the session core's queryables' plane ([`wz_session_core::query_plane`]) is of.

use wz_session_core::round::{PlaneCalls, RoundCalls};

use wz_capi_port::EngineCallbacks;

/// The storage and the locks of the engine's planes.
pub(crate) struct CoopCalls<Abi>(
    core::convert::Infallible,
    core::marker::PhantomData<fn() -> Abi>,
);

impl<Abi: EngineCallbacks> RoundCalls for CoopCalls<Abi> {
    type TablePolicy = crate::StatePolicy;
}

impl<Abi: EngineCallbacks> PlaneCalls for CoopCalls<Abi> {
    type Queues = crate::engine::CoopLocks;
}

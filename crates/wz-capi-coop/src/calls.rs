// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The calls the engine's rows are made through, as the engine's build names them (`CoopCalls`):
//! the one type the session core's queryables' plane ([`wz_session_core::query_plane`]) is of.

use wz_session_core::round::{PlaneCalls, RoundCalls};

#[cfg(feature = "queryable")]
use crate::engine::{CallEnd, QueryableCall};
use wz_capi_port::EngineCallbacks;
#[cfg(feature = "queryable")]
use wz_session_core::callbacks::QueryableCallback;
#[cfg(feature = "queryable")]
use wz_session_core::round::RoundCall;

/// The calls the engine's queryable rows are made through: a build that keeps no queryable has the
/// call [`Infallible`](core::convert::Infallible).
pub(crate) struct CoopCalls<Abi>(
    core::convert::Infallible,
    core::marker::PhantomData<fn() -> Abi>,
);

impl<Abi: EngineCallbacks> RoundCalls for CoopCalls<Abi> {
    #[cfg(feature = "queryable")]
    type Queryable = QueryableCall<Abi::Queryable>;
    #[cfg(not(feature = "queryable"))]
    type Queryable = core::convert::Infallible;
    type TablePolicy = crate::StatePolicy;
}

impl<Abi: EngineCallbacks> PlaneCalls for CoopCalls<Abi> {
    #[cfg(feature = "local-queryable")]
    type LocalAnswers = wz_session_core::session_tables::Present;
    #[cfg(not(feature = "local-queryable"))]
    type LocalAnswers = wz_session_core::session_tables::Absent;
    type Queues = crate::engine::CoopLocks;
    type Keeps = wz_session_core::query_plane::Kept<crate::StatePolicy>;
}

#[cfg(feature = "queryable")]
impl<Q: QueryableCallback> RoundCall for QueryableCall<Q> {
    fn end(self) -> bool {
        matches!(
            QueryableCall::end(self),
            CallEnd::LetGo(_) | CallEnd::Joined
        )
    }
}

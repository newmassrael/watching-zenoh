// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The calls the engine's rows are made through and the kinds of record a round of them keeps, as
//! the engine's build names them (`CoopCalls`): the one type the session core's round
//! ([`crate::round`]) and its queryables' plane are each of. A build that keeps no round still
//! names them where the queryables' plane is held.

use wz_session_core::plane_lock::LockFamily;
use wz_session_core::round::{PlaneCalls, RoundCall, RoundCalls, SampleCall};
use wz_session_core::sink::SampleRef;

#[cfg(feature = "query")]
use crate::engine::GetCall;
#[cfg(feature = "liveliness")]
use crate::engine::LivelinessCall;
#[cfg(feature = "queryable")]
use crate::engine::QueryableCall;
use crate::engine::{CallEnd, SubscriberCall};
use crate::form::CoopForm;
#[cfg(feature = "liveliness")]
use wz_capi_port::PortLiveliness;
#[cfg(feature = "query")]
use wz_capi_port::PortReply;
use wz_capi_port::{EngineCallbacks, PortSample};
#[cfg(feature = "queryable")]
use wz_session_core::callbacks::QueryableCallback;
#[cfg(feature = "liveliness")]
use wz_session_core::declare::liveliness_sample::LivelinessSample;

/// The calls the engine's round owes and the kinds of record it keeps: each kind of row the
/// engine's build keeps none of has the call [`Infallible`](core::convert::Infallible) and a
/// record kind of no size.
pub(crate) struct CoopCalls<Abi>(
    core::convert::Infallible,
    core::marker::PhantomData<fn() -> Abi>,
);

impl<Abi: EngineCallbacks> RoundCalls for CoopCalls<Abi> {
    type Subscriber = SubscriberCall<Abi::Sample>;
    #[cfg(feature = "liveliness")]
    type Liveliness = LivelinessCall<Abi::Liveliness>;
    #[cfg(not(feature = "liveliness"))]
    type Liveliness = core::convert::Infallible;
    #[cfg(feature = "queryable")]
    type Queryable = QueryableCall<Abi::Queryable>;
    #[cfg(not(feature = "queryable"))]
    type Queryable = core::convert::Infallible;
    type Watch = core::convert::Infallible;
    #[cfg(feature = "query")]
    type Get = GetCall<Abi::Reply>;
    #[cfg(not(feature = "query"))]
    type Get = core::convert::Infallible;
    #[cfg(feature = "liveliness")]
    type Tokens = wz_session_core::session_tables::Present;
    #[cfg(not(feature = "liveliness"))]
    type Tokens = wz_session_core::session_tables::Absent;
    #[cfg(feature = "query")]
    type Replies = wz_session_core::session_tables::Present;
    #[cfg(not(feature = "query"))]
    type Replies = wz_session_core::session_tables::Absent;
    #[cfg(feature = "queryable")]
    type Queries = wz_session_core::session_tables::Present;
    #[cfg(not(feature = "queryable"))]
    type Queries = wz_session_core::session_tables::Absent;
    type Watches = wz_session_core::session_tables::Absent;
    #[cfg(feature = "advanced")]
    type Columns = wz_session_core::session_tables::Present;
    #[cfg(not(feature = "advanced"))]
    type Columns = wz_session_core::session_tables::Absent;
    #[cfg(feature = "local-subscriber")]
    type Capture = wz_session_core::session_tables::Present;
    #[cfg(not(feature = "local-subscriber"))]
    type Capture = wz_session_core::session_tables::Absent;
    #[cfg(feature = "group")]
    type Group = wz_session_core::session_tables::Present;
    #[cfg(not(feature = "group"))]
    type Group = wz_session_core::session_tables::Absent;
    type Locks = CoopSyncLocks;
    type Tally = ();
    type Form = CoopForm;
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

/// The port's lock, as the lock the round keeps what answers its queries under.
pub(crate) enum CoopSyncLocks {}

impl LockFamily for CoopSyncLocks {
    type Lock<T> = wz_platform::sync::Lock<T>;

    unsafe fn init_at<T>(
        place: core::ptr::NonNull<Self::Lock<T>>,
        make: impl FnOnce(&mut core::mem::MaybeUninit<T>) -> &mut T,
    ) {
        // SAFETY: the caller's contract is the lock's.
        unsafe { wz_platform::sync::Lock::init_at(place, make) }
    }

    fn with<T, R>(lock: &Self::Lock<T>, f: impl FnOnce(&mut T) -> R) -> R {
        lock.with(f)
    }
}

/// Whether the round marks the call it ended for its walk of the rows whose last call ended: the
/// walk takes a row no undeclaration joined, which the latch's drained mark reads, and wakes the
/// undeclaration that joined one, whose row is that undeclaration's to let go of.
fn walked(end: CallEnd) -> bool {
    matches!(end, CallEnd::LetGo(_) | CallEnd::Joined)
}

impl<S: PortSample> RoundCall for SubscriberCall<S> {
    fn end(self) -> bool {
        walked(SubscriberCall::end(self))
    }
}

impl<S: PortSample> SampleCall for SubscriberCall<S> {
    fn hand(&self, sample: &SampleRef<'_>) {
        SubscriberCall::hand(self, sample);
    }
}

#[cfg(feature = "query")]
impl<R: PortReply> RoundCall for GetCall<R> {
    fn end(self) -> bool {
        walked(GetCall::end(self))
    }
}

#[cfg(feature = "query")]
impl<R: PortReply> wz_session_core::round::ReplyCall for GetCall<R> {
    fn hand(&self, reply: &wz_session_core::reply_sink::ReplyRef<'_>) {
        GetCall::hand(self, reply);
    }
}

#[cfg(feature = "liveliness")]
impl<V: PortLiveliness> RoundCall for LivelinessCall<V> {
    fn end(self) -> bool {
        walked(LivelinessCall::end(self))
    }
}

#[cfg(feature = "liveliness")]
impl<V: PortLiveliness> wz_session_core::round::TokenCall for LivelinessCall<V> {
    fn same_row(&self, other: &Self) -> bool {
        LivelinessCall::same_row(self, other)
    }

    fn hand(&self, sample: LivelinessSample<'_>) {
        LivelinessCall::hand(self, sample);
    }
}

#[cfg(feature = "queryable")]
impl<Q: QueryableCallback> RoundCall for QueryableCall<Q> {
    fn end(self) -> bool {
        walked(QueryableCall::end(self))
    }
}

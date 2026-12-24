// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Leave to write on a face's link through a handle that is lent without the face's place.
//!
//! What a link's session keeps of its sends (its conduits, its sequence numbers) has no lock of
//! its own: every writer holds the face's send place, or, where no thread waits for such a place,
//! the session. A send reaches the link's actions through a lend of that place, so it cannot write
//! without it. The read keeps a handle on the same actions apart from the place, for what it reads
//! and counts, and that handle writes as well as any: it is made a sink of messages by
//! [`LinkWriter`] alone, which only a look at the place makes.

use core::marker::PhantomData;

#[cfg(not(wz_place_waits))]
use super::{CoopLinks, LiveCore};
#[cfg(wz_place_waits)]
use wz_runtime_coop::faces::{SiteSend, WireParts};
#[cfg(wz_place_waits)]
use wz_runtime_coop::sync::{Lend, LockKind};
#[cfg(not(wz_place_waits))]
use wz_runtime_coop::ClockSource;

/// That no other writer reaches the face's link for `'h`: what the read's own handle on the link's
/// actions is lent as a sink for (`RecordActions::sink`). Made here alone.
pub(super) struct LinkWriter<'h>(PhantomData<&'h ()>);

impl<'h> LinkWriter<'h> {
    /// The leave a try of the face's send place gives, for as long as what it came to is kept:
    /// none where another send holds the place. A place that holds no link has no other writer.
    #[cfg(wz_place_waits)]
    #[inline(always)]
    pub(super) fn of<K: LockKind, P: WireParts>(
        place: &'h Lend<SiteSend<'_, K, P>>,
    ) -> Option<Self> {
        match place {
            Lend::Lent(_) | Lend::Empty => Some(Self(PhantomData)),
            Lend::Held => None,
        }
    }

    /// The leave the session's own hold gives, where every writer of a face's link has it: the
    /// one-lock form, and a build with no other thread. The hold is lent on to what writes, so the
    /// leave does not borrow it.
    #[cfg(not(wz_place_waits))]
    #[inline(always)]
    pub(super) fn of_session<
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: wz_capi_port::EngineCallbacks,
    >(
        _held: &LiveCore<'_, L, C, Abi>,
    ) -> Self {
        Self(PhantomData)
    }
}

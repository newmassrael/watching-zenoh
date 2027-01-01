// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one value of this ABI's a session keeps for its life, in its place among this ABI's places
//! in the session (`crate::session_places`): what the doors of an entity reach through the engine
//! the entity holds, having no reach of the session's handle: the times the session gives, which
//! its advanced publishers and a publisher that timestamps its writes take them from, and the lock
//! its publishers' settings are read and changed under where a publisher keeps a record of them
//! (`crate::publisher_record`), and what its publishers' caches lost, counted where a build tells it
//! (`crate::session_counts`).

use core::ptr::NonNull;

use crate::last_timestamp::SessionTime;
use crate::session::EngineHold;
use crate::session_places::PicoPlaces;

/// What a session keeps for this ABI's entities; see the module doc.
pub(crate) struct SessionValue {
    /// Every time the session gives, whoever asks.
    time: SessionTime,
    /// Held while a publisher's word and its record are read or changed together.
    #[cfg(wz_publisher_record)]
    settings: wz_platform::sync::Lock<()>,
    /// What the caches of the session's advanced publishers lost, in the session's memory or a
    /// program's, those undeclared since among them.
    #[cfg(all(feature = "session-counts", feature = "advanced"))]
    history: wz_session_core::cache_arena::HistoryCounts,
    /// The behaviours the session is opened without (`crate::behaviours`), for the doors that
    /// reach it from an entity.
    #[cfg(all(
        feature = "open-named",
        any(
            feature = "transfer-sender",
            feature = "segment-sender",
            feature = "publication-fallback"
        )
    ))]
    unnamed: core::sync::atomic::AtomicU32,
}

impl SessionValue {
    /// A session's value with no time given yet: what its places make in its place as the session's
    /// open lends them (`crate::session_places`).
    pub(crate) const fn new() -> Self {
        Self {
            time: SessionTime::new(),
            #[cfg(wz_publisher_record)]
            settings: wz_platform::sync::Lock::new(()),
            #[cfg(all(feature = "session-counts", feature = "advanced"))]
            history: wz_session_core::cache_arena::HistoryCounts::new(),
            #[cfg(all(
                feature = "open-named",
                any(
                    feature = "transfer-sender",
                    feature = "segment-sender",
                    feature = "publication-fallback"
                )
            ))]
            unnamed: core::sync::atomic::AtomicU32::new(0),
        }
    }

    /// The value `engine`'s session keeps, borrowed while it is held. Inside a call the session's
    /// links make into the program, whose frames may hold the session's lock, a failed send's code,
    /// as every door that cannot wait answers there.
    pub(crate) fn of(engine: &EngineHold) -> Result<&Self, crate::result::ZResult> {
        let at = EngineHold::as_ref(engine)
            .with_places((), PicoPlaces::value)
            .ok_or(crate::result::Z_ERR_TRANSPORT_TX_FAILED)?;
        // SAFETY: the value the session's places keep stands while they do, so while the engine
        // `engine` holds does.
        Ok(unsafe { at.as_ref() })
    }

    /// The value the session whose write filter's row `held` lends keeps ([`Self::of`]), read
    /// under that hold, borrowed while the row is lent.
    #[cfg(wz_publisher_record)]
    pub(crate) fn in_held<'a>(held: &crate::session::HeldFilter<'a>) -> &'a Self {
        let at = held.places().value_at();
        // SAFETY: as in [`Self::of`]: the places stand while the engine whose hold lends them does.
        unsafe { at.as_ref() }
    }

    /// The lock the session's publishers' records are read and changed under, taken with no other
    /// lock inside it.
    #[cfg(wz_publisher_record)]
    pub(crate) fn settings(&self) -> &wz_platform::sync::Lock<()> {
        &self.settings
    }

    /// What the caches of the session's advanced publishers lost since it opened.
    #[cfg(all(feature = "session-counts", feature = "advanced"))]
    pub(crate) fn history(&self) -> &wz_session_core::cache_arena::HistoryCounts {
        &self.history
    }

    /// Open the session without `behaviours`, a bit each: said once, before it is handed out.
    #[cfg(all(
        feature = "open-named",
        any(
            feature = "transfer-sender",
            feature = "segment-sender",
            feature = "publication-fallback"
        )
    ))]
    pub(crate) fn withhold(&self, behaviours: u32) {
        self.unnamed
            .store(behaviours, core::sync::atomic::Ordering::Relaxed);
    }

    /// Whether the session is opened without `behaviour`.
    #[cfg(all(
        feature = "open-named",
        any(
            feature = "transfer-sender",
            feature = "segment-sender",
            feature = "publication-fallback"
        )
    ))]
    pub(crate) fn withholds(&self, behaviour: usize) -> bool {
        self.unnamed.load(core::sync::atomic::Ordering::Relaxed) & (1 << behaviour) != 0
    }

    /// The times the session gives.
    pub(crate) fn time(&self) -> &SessionTime {
        &self.time
    }
}

/// The times a session gives, as its handle reaches them: where the session's value keeps them,
/// read with no lock of the engine's. Copied into each entity that stamps from them apart from the
/// handle, which reads them only while it holds the engine.
#[derive(Clone, Copy)]
pub(crate) struct TimeHold(NonNull<SessionTime>);

impl TimeHold {
    /// The times `value` keeps. What is made lies in the handle of the value's session, or in an
    /// entity of it, each of which reads it only while it holds the engine that keeps the value.
    ///
    /// # Safety
    /// `value` is the place of a session's value, whose memory stands while what holds the answer
    /// does; the value is made there, with its session's tables, before the times are read.
    pub(crate) unsafe fn of(value: NonNull<SessionValue>) -> Self {
        // SAFETY: the caller's: the field lies in the place, which is not null.
        Self(unsafe { NonNull::new_unchecked(core::ptr::addr_of_mut!((*value.as_ptr()).time)) })
    }
}

impl core::ops::Deref for TimeHold {
    type Target = SessionTime;

    fn deref(&self) -> &SessionTime {
        // SAFETY: the value stands while the engine does, which the handle or the entity this lies
        // in holds while it reads it (`Self::of`).
        unsafe { self.0.as_ref() }
    }
}

// SAFETY: it hands out a shared borrow of the times alone, whose lock makes them shareable across
// threads (the assertion below).
unsafe impl Send for TimeHold {}
// SAFETY: as `Send`.
unsafe impl Sync for TimeHold {}

/// The times are reached from any thread, as `TimeHold` promises.
const _: () = {
    const fn shared<T: Send + Sync>() {}
    shared::<SessionTime>();
};

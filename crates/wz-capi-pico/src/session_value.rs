// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one value of this ABI's a session keeps for its life, in its place among this ABI's places
//! in the session (`crate::session_places`): what the doors of an entity reach through the engine
//! the entity holds, having no reach of the session's handle: the times the session gives, which
//! its advanced publishers and a publisher that timestamps its writes take them from, and the lock
//! its publishers' settings are read and changed under where a publisher keeps a record of them
//! (`crate::publisher_record`).

use core::ptr::{addr_of_mut, NonNull};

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
}

impl SessionValue {
    /// The session's value, kept in its place in `engine`'s session for the session's life, no
    /// time given yet. `None` when the session keeps no place for it, or keeps one already. The
    /// value is made with no lock held, and kept once whole.
    pub(crate) fn keep_in(engine: &EngineHold) -> Option<&Self> {
        let session = EngineHold::as_ref(engine);
        let place = session.with_places((), PicoPlaces::claim_value)?;
        // SAFETY: the place is the session's, valid and aligned for one value, holding none, never
        // moved while the session's places stand, which drop the value once it is kept; each field
        // is made once, before the value is read.
        unsafe {
            addr_of_mut!((*place.as_ptr()).time).write(SessionTime::new());
            #[cfg(wz_publisher_record)]
            addr_of_mut!((*place.as_ptr()).settings).write(wz_platform::sync::Lock::new(()));
        }
        session.with_places(place, PicoPlaces::keep_value);
        // SAFETY: made just above; it stands while the session's places do, so while the engine
        // `engine` holds does.
        Some(unsafe { place.as_ref() })
    }

    /// The value `engine`'s session keeps ([`Self::keep_in`]), borrowed while it is held.
    #[cfg(feature = "publisher-settings")]
    pub(crate) fn of(engine: &EngineHold) -> Option<&Self> {
        let at = EngineHold::as_ref(engine).with_places((), PicoPlaces::value)?;
        // SAFETY: the value the session's places keep (`keep_in`) stands while they do, so while
        // the engine `engine` holds does.
        Some(unsafe { at.as_ref() })
    }

    /// The value the session whose write filter's row `held` lends keeps ([`Self::of`]), read
    /// under that hold, borrowed while the row is lent.
    #[cfg(wz_publisher_record)]
    pub(crate) fn in_held<'a>(held: &crate::session::HeldFilter<'a>) -> Option<&'a Self> {
        let at = held.places().value_at()?;
        // SAFETY: as in [`Self::of`]: the places stand while the engine whose hold lends them does.
        Some(unsafe { at.as_ref() })
    }

    /// The lock the session's publishers' records are read and changed under, taken with no other
    /// lock inside it.
    #[cfg(wz_publisher_record)]
    pub(crate) fn settings(&self) -> &wz_platform::sync::Lock<()> {
        &self.settings
    }

    /// The times the session gives.
    #[cfg(feature = "publisher-settings")]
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
    pub(crate) fn of(value: &SessionValue) -> Self {
        Self(NonNull::from(&value.time))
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

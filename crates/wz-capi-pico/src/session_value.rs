// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one value of this ABI's a session keeps for its life, in its place among this ABI's places
//! in the session (`crate::session_places`): what the doors of an entity reach through the engine the entity holds, having no reach of the
//! session's handle. With the connectivity plane it holds the session's hub, which its watch of
//! the faces and each listener reach; with `publisher-settings` the times the session gives,
//! which a publisher that timestamps its writes takes them from, and the lock its publishers'
//! settings are read and changed under where a publisher keeps a record of them
//! (`crate::publisher_record`).

use core::ptr::{addr_of_mut, NonNull};

use wz_session_core::limits::SessionLimits;

#[cfg(feature = "connectivity")]
use crate::connectivity::Connectivity;
#[cfg(feature = "publisher-settings")]
use crate::last_timestamp::SessionTime;
use crate::session::EngineHold;
use crate::session_places::PicoPlaces;

/// What a session keeps for this ABI's entities; see the module doc.
pub(crate) struct SessionValue {
    /// The listeners of the session's transports and links.
    #[cfg(feature = "connectivity")]
    hub: Connectivity,
    /// Every time the session gives, whoever asks.
    #[cfg(feature = "publisher-settings")]
    time: SessionTime,
    /// Held while a publisher's word and its record are read or changed together.
    #[cfg(feature = "publisher-settings")]
    settings: wz_platform::sync::Lock<()>,
}

impl SessionValue {
    /// The session's value, kept in its place in `engine`'s session for the session's life: its hub
    /// with no listener, holding as many of each plane as `limits`, the session's, state, and
    /// `time`, the times it gives. `None` when the session keeps no place for it, or keeps one
    /// already. The value is made with no lock held, and kept once whole.
    pub(crate) fn keep_in<'e>(
        engine: &'e EngineHold,
        limits: &SessionLimits,
        #[cfg(feature = "publisher-settings")] time: SessionTime,
    ) -> Option<&'e Self> {
        // The limits are the hub's.
        #[cfg(not(feature = "connectivity"))]
        let _ = limits;
        let session = EngineHold::as_ref(engine);
        let place = session.with_places((), PicoPlaces::claim_value)?;
        // SAFETY: the place is the session's, valid and aligned for one value, holding none, never
        // moved while the session's places stand, which drop the value once it is kept; each field
        // is made once, before the value is read.
        unsafe {
            #[cfg(feature = "connectivity")]
            Connectivity::make_at(
                NonNull::new_unchecked(addr_of_mut!((*place.as_ptr()).hub)),
                engine,
                limits,
            );
            #[cfg(feature = "publisher-settings")]
            {
                addr_of_mut!((*place.as_ptr()).time).write(time);
                addr_of_mut!((*place.as_ptr()).settings).write(wz_platform::sync::Lock::new(()));
            }
        }
        session.with_places(place, PicoPlaces::keep_value);
        // SAFETY: made just above; it stands while the session's places do, so while the engine
        // `engine` holds does.
        Some(unsafe { place.as_ref() })
    }

    /// The value `engine`'s session keeps ([`Self::keep_in`]), borrowed while it is held.
    pub(crate) fn of(engine: &EngineHold) -> Option<&Self> {
        let at = EngineHold::as_ref(engine).with_places((), PicoPlaces::value)?;
        // SAFETY: the value the session's places keep (`keep_in`) stands while they do, so while
        // the engine `engine` holds does.
        Some(unsafe { at.as_ref() })
    }

    /// The value the session whose write filter's row `held` lends keeps ([`Self::of`]), read
    /// under that hold, borrowed while the row is lent.
    #[cfg(feature = "publisher-settings")]
    pub(crate) fn in_held<'a>(held: &crate::session::HeldFilter<'a>) -> Option<&'a Self> {
        let at = held.places().value_at()?;
        // SAFETY: as in [`Self::of`]: the places stand while the engine whose hold lends them does.
        Some(unsafe { at.as_ref() })
    }

    /// The session's connectivity hub.
    #[cfg(feature = "connectivity")]
    pub(crate) fn hub(&self) -> &Connectivity {
        &self.hub
    }

    /// The lock the session's publishers' records are read and changed under, taken with no other
    /// lock inside it.
    #[cfg(feature = "publisher-settings")]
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
/// read with no lock of the engine's.
#[cfg(feature = "publisher-settings")]
pub(crate) struct TimeHold(NonNull<SessionTime>);

#[cfg(feature = "publisher-settings")]
impl TimeHold {
    /// The times `value` keeps. What is made lies in the handle of the value's session, which
    /// holds the engine that keeps the value for as long as the handle is read.
    pub(crate) fn of(value: &SessionValue) -> Self {
        Self(NonNull::from(&value.time))
    }
}

#[cfg(feature = "publisher-settings")]
impl core::ops::Deref for TimeHold {
    type Target = SessionTime;

    fn deref(&self) -> &SessionTime {
        // SAFETY: the value stands while the engine does, which the handle this lies in holds
        // (`Self::of`).
        unsafe { self.0.as_ref() }
    }
}

// SAFETY: it hands out a shared borrow of the times alone, whose lock makes them shareable across
// threads (the assertion below).
#[cfg(feature = "publisher-settings")]
unsafe impl Send for TimeHold {}
// SAFETY: as `Send`.
#[cfg(feature = "publisher-settings")]
unsafe impl Sync for TimeHold {}

/// The times are reached from any thread, as `TimeHold` promises.
#[cfg(feature = "publisher-settings")]
const _: () = {
    const fn shared<T: Send + Sync>() {}
    shared::<SessionTime>();
};

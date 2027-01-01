// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an open is for: the session `z_open` opens, or, in a build with a door that asks what one takes
//! (`crate::open_measure`), the measure of one. A measure is the open itself, run over the program's
//! config as far as the memory of its session, so what it records are the bytes an open asks and not a
//! second reckoning of them: the memory it asks records what it is asked and gives none, and the
//! open ends there, refused before anything is bound, joined or dialled. What an open takes of the
//! process before that, a measure leaves: the steps that ask [`OpenPurpose`].
//!
//! Without such a door every open opens its session: [`OpenOf`] is the config it was moved and
//! [`OpenPurpose`] is of no bytes, so no step of the open asks anything.

use crate::config::ConfigState;
use crate::object_slot::Placed;
use crate::process_pool::{Held, OpenRefusal};
use crate::result::ZResult;
use wz_capi_coop::arena::{AnyMemory, ArenaRefused};
use wz_capi_coop::OpenError;
use wz_session_core::process_limits::{held_rows, taken_rows, ProcessRows};

/// The config an open reads, and what it reads it for.
pub(crate) enum OpenOf {
    /// The config `z_open` was moved, whose place goes back once the open has read it.
    Session(Placed<ConfigState>),
    /// The program's config, lent for the call to the measure of an open and left as it was.
    // One address, as the other is: an open is handed down in registers, whatever it is for.
    #[cfg(wz_open_measured)]
    Measure(&'static crate::open_measure::MeasuredConfig),
}

impl OpenOf {
    /// What the open is for.
    pub(crate) fn purpose(&self) -> OpenPurpose {
        match self {
            Self::Session(_) => OpenPurpose::SESSION,
            #[cfg(wz_open_measured)]
            Self::Measure(of) => OpenPurpose {
                measure: Some(&of.measure),
            },
        }
    }
}

impl core::ops::Deref for OpenOf {
    type Target = ConfigState;

    fn deref(&self) -> &ConfigState {
        match self {
            Self::Session(placed) => placed,
            // SAFETY: the measure's caller lends the config, live and unchanged, for the call the
            // open is made in (`crate::open_measure`), which this does not outlive.
            #[cfg(wz_open_measured)]
            Self::Measure(of) => unsafe { of.config.as_ref() },
        }
    }
}

/// What an open is for, as its steps ask it.
#[derive(Clone, Copy)]
pub(crate) struct OpenPurpose {
    /// What the measure of an open records of it; none for an open that opens its session.
    #[cfg(wz_open_measured)]
    measure: Option<&'static crate::open_measure::OpenMeasure>,
}

impl OpenPurpose {
    /// An open that opens its session.
    pub(crate) const SESSION: Self = Self {
        #[cfg(wz_open_measured)]
        measure: None,
    };

    /// Whether the open opens its session: always, but for a measure's.
    #[inline(always)]
    pub(crate) fn opens(self) -> bool {
        #[cfg(wz_open_measured)]
        let opens = self.measure.is_none();
        #[cfg(not(wz_open_measured))]
        let opens = true;
        opens
    }

    /// The held values the open's config states, judged against the process pools; a measure passes
    /// over them, recorded for a plan, which lists each one past them
    /// (`crate::process_pool::each_held_past`).
    pub(crate) fn admit_held(self, held: &Held) -> Result<(), OpenRefusal> {
        #[cfg(wz_open_measured)]
        if let Some(measure) = self.measure {
            #[cfg(feature = "config-plan")]
            measure.held(*held);
            #[cfg(not(feature = "config-plan"))]
            let _ = (measure, held);
            return Ok(());
        }
        crate::process_pool::admit_open(held)
    }

    /// The process's runtime limits, taken by an open that opens, so that none is stated after it;
    /// read by a measure, which leaves them to be stated.
    pub(crate) fn process_rows(self) -> ProcessRows {
        if self.opens() {
            taken_rows()
        } else {
            held_rows()
        }
    }

    /// The memory the open asks for its session: `memory`, or the measure.
    pub(crate) fn memory(self, memory: AnyMemory) -> AnyMemory {
        #[cfg(wz_open_measured)]
        if let Some(measure) = self.measure {
            return AnyMemory::of(measure);
        }
        memory
    }

    /// The code the open answers when the engine refused it, which a plan records the refusal of. The
    /// memory a measure's open asks is the measure, whose refusal is no word of the system's: it is
    /// answered and told to no log.
    pub(crate) fn refused(self, refused: &OpenError) -> ZResult {
        #[cfg(feature = "config-plan")]
        if let Some(measure) = self.measure {
            measure.refused(refused);
        }
        if !self.opens() && matches!(refused, OpenError::Arena(ArenaRefused::NoMemory { .. })) {
            return crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
        }
        crate::session::coop_open_refusal(refused)
    }
}

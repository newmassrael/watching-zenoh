// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an open is for: the session `z_open` opens, or, with `config-plan`, the plan of one
//! (`zext_config_get_plan`, `crate::config_plan`). A plan is the open itself, run over the program's
//! config as far as the memory of its session, so a plan states the bytes an open asks and not a
//! second reckoning of them: the memory it asks records what it is asked and gives none, and the
//! open ends there, refused before anything is bound, joined or dialled. What an open takes of the
//! process before that, a plan leaves: the steps that ask [`OpenPurpose`].
//!
//! Without `config-plan` every open opens its session: [`OpenOf`] is the config it was moved and
//! [`OpenPurpose`] is of no bytes, so no step of the open asks anything.

use crate::config::ConfigState;
use crate::object_slot::Placed;
use crate::process_pool::{Held, OpenRefusal};
use crate::result::ZResult;
use wz_capi_coop::arena::ArenaMemory;
use wz_capi_coop::OpenError;
use wz_session_core::process_limits::{held_rows, taken_rows, ProcessRows};

/// The config an open reads, and what it reads it for.
pub(crate) enum OpenOf {
    /// The config `z_open` was moved, whose place goes back once the open has read it.
    Session(Placed<ConfigState>),
    /// The program's config, lent for the call to the plan of an open and left as it was.
    #[cfg(feature = "config-plan")]
    Plan {
        config: core::ptr::NonNull<ConfigState>,
        measure: &'static crate::config_plan::OpenMeasure,
    },
}

impl OpenOf {
    /// What the open is for.
    pub(crate) fn purpose(&self) -> OpenPurpose {
        match self {
            Self::Session(_) => OpenPurpose::SESSION,
            #[cfg(feature = "config-plan")]
            Self::Plan { measure, .. } => OpenPurpose {
                measure: Some(*measure),
            },
        }
    }
}

impl core::ops::Deref for OpenOf {
    type Target = ConfigState;

    fn deref(&self) -> &ConfigState {
        match self {
            Self::Session(placed) => placed,
            // SAFETY: the plan's caller lends the config, live and unchanged, for the call the open
            // is made in (`crate::config_plan`), which this does not outlive.
            #[cfg(feature = "config-plan")]
            Self::Plan { config, .. } => unsafe { config.as_ref() },
        }
    }
}

/// What an open is for, as its steps ask it.
#[derive(Clone, Copy)]
pub(crate) struct OpenPurpose {
    /// What the plan of an open records of it; none for an open that opens its session.
    #[cfg(feature = "config-plan")]
    measure: Option<&'static crate::config_plan::OpenMeasure>,
}

impl OpenPurpose {
    /// An open that opens its session.
    pub(crate) const SESSION: Self = Self {
        #[cfg(feature = "config-plan")]
        measure: None,
    };

    /// Whether the open opens its session: always, but for a plan's.
    #[inline(always)]
    pub(crate) fn opens(self) -> bool {
        #[cfg(feature = "config-plan")]
        let opens = self.measure.is_none();
        #[cfg(not(feature = "config-plan"))]
        let opens = true;
        opens
    }

    /// The held values the open's config states, judged against the process pools; a plan records
    /// them, and lists each one past them (`crate::process_pool::each_held_past`).
    pub(crate) fn admit_held(self, held: &Held) -> Result<(), OpenRefusal> {
        #[cfg(feature = "config-plan")]
        if let Some(measure) = self.measure {
            measure.held(*held);
            return Ok(());
        }
        crate::process_pool::admit_open(held)
    }

    /// The process's runtime limits, taken by an open that opens, so that none is stated after it;
    /// read by a plan, which leaves them to be stated.
    pub(crate) fn process_rows(self) -> ProcessRows {
        if self.opens() {
            taken_rows()
        } else {
            held_rows()
        }
    }

    /// The memory the open asks for its session: `memory`, or a plan's measure.
    pub(crate) fn memory(self, memory: &'static dyn ArenaMemory) -> &'static dyn ArenaMemory {
        #[cfg(feature = "config-plan")]
        if let Some(measure) = self.measure {
            return measure;
        }
        memory
    }

    /// The code the open answers when the engine refused it, which a plan records the refusal of.
    pub(crate) fn refused(self, refused: &OpenError) -> ZResult {
        #[cfg(feature = "config-plan")]
        if let Some(measure) = self.measure {
            measure.refused(refused);
        }
        crate::session::coop_open_refusal(refused)
    }
}

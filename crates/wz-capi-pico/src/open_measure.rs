// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an open of a config takes of memory, asked of the open itself: `z_open`'s path run over the
//! program's config as far as the memory of its session (`crate::open_purpose`), which the measure
//! records and does not give. So the bytes a door answers are what an open asks, and no reckoning of
//! the door's: a plan's (`crate::config_plan`) and a region's size (`crate::session_region`).

use core::alloc::Layout;
use core::cell::Cell;
use core::ptr::NonNull;

use wz_capi_coop::arena::ArenaMemory;
#[cfg(feature = "config-plan")]
use wz_capi_coop::arena::ArenaRefused;
#[cfg(feature = "config-plan")]
use wz_capi_coop::OpenError;
#[cfg(feature = "config-plan")]
use wz_session_core::limit_binding::UnlentRows;

use crate::abi::{handle_at, z_loaned_config_t};
use crate::config::ConfigState;
use crate::open_purpose::OpenOf;
#[cfg(feature = "config-plan")]
use crate::process_pool::Held;
use crate::result::{ZResult, Z_ERR_GENERIC, Z_ERR_NULL, Z_OK};

/// A limit that refuses an open: its id, what was stated and the most that is held.
#[cfg(feature = "config-plan")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LimitPast {
    pub(crate) limit: &'static str,
    pub(crate) stated: usize,
    pub(crate) bound: usize,
}

/// What an open records for a door that asks what it takes: the memory it asks for its session, which
/// gives none, and, for a plan, the limit that refused it one and the held values its config states.
pub(crate) struct OpenMeasure {
    asked: Cell<Option<Layout>>,
    #[cfg(feature = "config-plan")]
    past: Cell<Option<LimitPast>>,
    #[cfg(feature = "config-plan")]
    held: Cell<Option<Held>>,
}

/// The config a door asks the measure of an open of, and the measure.
pub(crate) struct MeasuredConfig {
    /// The program's, lent for the call.
    pub(crate) config: NonNull<ConfigState>,
    pub(crate) measure: OpenMeasure,
}

// SAFETY: a measure is a door's own, reached by the open the door runs and returned from before it
// is read, on the door's thread alone; it gives out no memory, so nothing the open made keeps it.
unsafe impl Sync for OpenMeasure {}

impl OpenMeasure {
    pub(crate) const fn new() -> Self {
        Self {
            asked: Cell::new(None),
            #[cfg(feature = "config-plan")]
            past: Cell::new(None),
            #[cfg(feature = "config-plan")]
            held: Cell::new(None),
        }
    }

    /// The held values the open's config states.
    #[cfg(feature = "config-plan")]
    pub(crate) fn held(&self, held: Held) {
        self.held.set(Some(held));
    }

    /// The held values the open's config stated.
    #[cfg(feature = "config-plan")]
    pub(crate) fn stated(&self) -> Option<Held> {
        self.held.get()
    }

    /// The engine refused the open.
    #[cfg(feature = "config-plan")]
    pub(crate) fn refused(&self, refused: &OpenError) {
        if let OpenError::Arena(ArenaRefused::Limit { limit, why }) = refused {
            let (stated, bound) = match *why {
                UnlentRows::OverCeiling { value, ceiling } => (value, ceiling),
                UnlentRows::NoCeiling => (0, 0),
            };
            self.past.set(Some(LimitPast {
                limit: limit.name(),
                stated,
                bound,
            }));
        }
    }

    /// The limit that refused the open its session's block.
    #[cfg(feature = "config-plan")]
    pub(crate) fn past(&self) -> Option<LimitPast> {
        self.past.get()
    }

    /// The block the open this measured asks for its session, where it answered `code`: that code
    /// where the open ended before it asked one.
    pub(crate) fn block(&self, code: ZResult) -> Result<Layout, ZResult> {
        self.asked.get().ok_or(match code {
            // The measure gives no memory, so an open over it opens nothing.
            Z_OK => Z_ERR_GENERIC,
            code => code,
        })
    }
}

impl ArenaMemory for OpenMeasure {
    fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
        self.asked.set(Some(layout));
        None
    }

    unsafe fn release(&self, _base: NonNull<u8>, _layout: Layout) {}
}

/// What an open of `config` asks, and the code it answered: `config` is read as `z_open` reads it
/// and left as it was, and nothing is opened, bound, joined or dialled. `Z_ERR_NULL` for none. What
/// the open told the library's log is the caller's to hand on (`crate::ffi::HandsOn`).
///
/// # Safety
/// `config` is null or a live loaned config nothing changes during the call.
pub(crate) unsafe fn measured(
    config: *const z_loaned_config_t,
) -> Result<(OpenMeasure, ZResult), ZResult> {
    // SAFETY: the caller's.
    let config = unsafe { handle_at::<z_loaned_config_t, ConfigState>(config) };
    let config = config
        .and_then(|config| NonNull::new(config.cast_mut()))
        .ok_or(Z_ERR_NULL)?;
    let of = MeasuredConfig {
        config,
        measure: OpenMeasure::new(),
    };
    // SAFETY: the open this is handed to ends before this returns, holding nothing of it: the
    // measure gives no memory for anything to give back.
    let lent: &'static MeasuredConfig = unsafe { NonNull::from(&of).as_ref() };
    // SAFETY: the caller's, for the config the open is lent.
    let code = unsafe { crate::session::measure_open(OpenOf::Measure(lent)) };
    Ok((of.measure, code))
}

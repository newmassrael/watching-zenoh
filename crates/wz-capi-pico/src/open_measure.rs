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
use wz_capi_coop::arena::{ArenaLimit, ArenaRefused};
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

/// What an open records for a door that asks what it takes: the memory it asks for its session, which
/// gives none, and, for a plan, the limit that refused it one and the held values its config states.
pub(crate) struct OpenMeasure {
    asked: Cell<Option<Layout>>,
    #[cfg(feature = "config-plan")]
    past: Cell<Option<(ArenaLimit, UnlentRows)>>,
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
            self.past.set(Some((*limit, *why)));
        }
    }

    /// The limit that refused the open its session's block, and why, as the engine said them.
    #[cfg(feature = "config-plan")]
    pub(crate) fn past(&self) -> Option<(ArenaLimit, UnlentRows)> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A measure answers the block it was asked and gives none for it, and, asked none, the code the
    /// open ended with, which is never that it opened. Turned red by a measure that gives memory, or
    /// one that answers `Z_OK` where no block was asked.
    #[test]
    fn a_measure_keeps_the_block_it_is_asked_and_gives_none() {
        let measure = OpenMeasure::new();
        assert_eq!(measure.block(Z_ERR_NULL), Err(Z_ERR_NULL));
        assert_eq!(measure.block(Z_OK), Err(Z_ERR_GENERIC));
        let asked = Layout::new::<[u64; 9]>();
        assert_eq!(measure.reserve(asked), None);
        assert_eq!(measure.block(Z_ERR_GENERIC), Ok(asked));
    }

    fn loaned(handle: *mut core::ffi::c_void) -> z_loaned_config_t {
        z_loaned_config_t {
            handle,
            _pad: [core::ptr::null_mut(); 3],
        }
    }

    /// No config is no measure. Turned red by one read through a null pointer.
    #[test]
    fn no_config_is_not_measured() {
        let unset = loaned(core::ptr::null_mut());
        for config in [core::ptr::null(), core::ptr::from_ref(&unset)] {
            // SAFETY: null, or a live local.
            assert_eq!(unsafe { measured(config) }.err(), Some(Z_ERR_NULL));
        }
    }

    /// The open of a config its reading refuses asks no block, and its code is the measure's. The
    /// config is read where it lies and may be read again. Turned red by a measure that takes the
    /// config, or keeps nothing of why the open ended.
    #[test]
    fn a_config_the_open_refuses_asks_no_block() {
        let mut state = ConfigState::default();
        assert_eq!(state.insert(crate::Z_CONFIG_MODE_KEY, "neither"), Z_OK);
        let config = loaned(core::ptr::from_mut(&mut state).cast());
        let mut codes = [Z_OK; 2];
        for code in &mut codes {
            // SAFETY: a live local nothing changes during the call.
            let (measure, answered) = unsafe { measured(&config) }.expect("a config is measured");
            assert_eq!(measure.block(answered), Err(answered));
            *code = answered;
        }
        assert_ne!(codes, [Z_OK; 2], "the open refuses the mode");
        assert_eq!(codes[0], codes[1]);
    }
}

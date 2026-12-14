// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a get states of its query beside its key and parameters: the queryables it targets and how
//! its replies are consolidated, the values pico's options hold, and the constructors of each.
//!
//! Every build has them. zenoh-pico defines the constructors outside its `Z_FEATURE_QUERY` and
//! `Z_FEATURE_QUERYABLE` (`vendor/zenoh-pico/src/api/api.c` @
//! `z_query_target_t z_query_target_default(void) { return Z_QUERY_TARGET_DEFAULT; }`), so a
//! program that names one links against a library that asks and answers no query.

use crate::reply_keyexpr::z_reply_keyexpr_t;

// --- pico enum-typed option fields -----------------------------------------

/// pico `z_query_target_t` (`api/constants.h:262-266`): which queryables a get
/// should reach. A plain C enum, as wide as the target's C ABI makes it (`crate::c_enum`).
pub type z_query_target_t = crate::c_enum::PicoEnum;
/// pico `Z_QUERY_TARGET_BEST_MATCHING` = 0 (`constants.h:262`), also
/// `Z_QUERY_TARGET_DEFAULT`.
pub const Z_QUERY_TARGET_BEST_MATCHING: z_query_target_t = 0;
/// pico `Z_QUERY_TARGET_ALL` = 1 (`constants.h:263`).
pub const Z_QUERY_TARGET_ALL: z_query_target_t = 1;
/// pico `Z_QUERY_TARGET_ALL_COMPLETE` = 2 (`constants.h:264`).
pub const Z_QUERY_TARGET_ALL_COMPLETE: z_query_target_t = 2;

/// pico `z_consolidation_mode_t` (`api/constants.h:184-189`), the one pico enum with a
/// negative value, as wide as the target's C ABI makes it (`crate::c_enum`).
pub type z_consolidation_mode_t = crate::c_enum::PicoSignedEnum;
/// pico `Z_CONSOLIDATION_MODE_AUTO` = **-1** (`constants.h:184`), also
/// `Z_CONSOLIDATION_MODE_DEFAULT`. Negative, hence the signed type.
pub const Z_CONSOLIDATION_MODE_AUTO: z_consolidation_mode_t = -1;
/// pico `Z_CONSOLIDATION_MODE_NONE` = 0 (`constants.h:185`).
pub const Z_CONSOLIDATION_MODE_NONE: z_consolidation_mode_t = 0;
/// pico `Z_CONSOLIDATION_MODE_MONOTONIC` = 1 (`constants.h:186`).
pub const Z_CONSOLIDATION_MODE_MONOTONIC: z_consolidation_mode_t = 1;
/// pico `Z_CONSOLIDATION_MODE_LATEST` = 2 (`constants.h:187`).
pub const Z_CONSOLIDATION_MODE_LATEST: z_consolidation_mode_t = 2;

/// pico `z_query_consolidation_t` (`api/types.h:215-217`) — a one-field struct
/// wrapping the mode, not a bare enum.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct z_query_consolidation_t {
    pub mode: z_consolidation_mode_t,
}

// --- query-option constructors ---------------------------------------------
//
// pico's seven option constructors (`~/zenoh-pico/src/api/api.c:442-462`,
// declared `include/zenoh-pico/api/primitives.h:1021-1080`). All are UNGATED —
// they sit outside every `#if` in both files — so a default build has all seven
// and a drop-in must too.

/// pico `z_query_target_default` (`api.c:442`) — `Z_QUERY_TARGET_DEFAULT`.
#[no_mangle]
pub extern "C" fn z_query_target_default() -> z_query_target_t {
    Z_QUERY_TARGET_BEST_MATCHING
}

/// pico `z_reply_keyexpr_default` (`api.c:444`) — `Z_REPLY_KEYEXPR_DEFAULT`,
/// which is `Z_REPLY_KEYEXPR_MATCHING_QUERY` (`api/constants.h:291`), NOT ANY.
#[no_mangle]
pub extern "C" fn z_reply_keyexpr_default() -> z_reply_keyexpr_t {
    crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY
}

/// pico `z_query_consolidation_auto` (`api.c:446-448`).
#[no_mangle]
pub extern "C" fn z_query_consolidation_auto() -> z_query_consolidation_t {
    z_query_consolidation_t {
        mode: Z_CONSOLIDATION_MODE_AUTO,
    }
}

/// pico `z_query_consolidation_latest` (`api.c:450-462` family).
#[no_mangle]
pub extern "C" fn z_query_consolidation_latest() -> z_query_consolidation_t {
    z_query_consolidation_t {
        mode: Z_CONSOLIDATION_MODE_LATEST,
    }
}

/// pico `z_query_consolidation_monotonic`.
#[no_mangle]
pub extern "C" fn z_query_consolidation_monotonic() -> z_query_consolidation_t {
    z_query_consolidation_t {
        mode: Z_CONSOLIDATION_MODE_MONOTONIC,
    }
}

/// pico `z_query_consolidation_none`.
#[no_mangle]
pub extern "C" fn z_query_consolidation_none() -> z_query_consolidation_t {
    z_query_consolidation_t {
        mode: Z_CONSOLIDATION_MODE_NONE,
    }
}

/// pico `z_query_consolidation_default` (`api.c:462`) — an alias of
/// [`z_query_consolidation_auto`], not of `_none`.
#[no_mangle]
pub extern "C" fn z_query_consolidation_default() -> z_query_consolidation_t {
    z_query_consolidation_auto()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each constructor answers zenoh-pico's value, in a build that asks and answers no query as in
    /// one that does: the best-matching target, the replies on the query's key, and each mode, auto
    /// the default. Turned red by a constructor such a build leaves out, or a value other than
    /// zenoh-pico's.
    #[test]
    fn the_constructors_answer_zenoh_picos_values_in_every_build() {
        assert_eq!(z_query_target_default(), Z_QUERY_TARGET_BEST_MATCHING);
        assert_eq!(
            z_reply_keyexpr_default(),
            crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY
        );
        assert_eq!(
            z_query_consolidation_default().mode,
            Z_CONSOLIDATION_MODE_AUTO
        );
        assert_eq!(z_query_consolidation_auto().mode, Z_CONSOLIDATION_MODE_AUTO);
        assert_eq!(
            z_query_consolidation_latest().mode,
            Z_CONSOLIDATION_MODE_LATEST
        );
        assert_eq!(
            z_query_consolidation_monotonic().mode,
            Z_CONSOLIDATION_MODE_MONOTONIC
        );
        assert_eq!(z_query_consolidation_none().mode, Z_CONSOLIDATION_MODE_NONE);
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! pico's enum-typed QoS option fields: `z_congestion_control_t`, `z_priority_t` and
//! `z_reliability_t`, each read into the core's typed value by one conversion that refuses a value
//! the enum does not name.
//!
//! Core types of the publication path (a put, a delete, a publisher carry them), so they live
//! here and not in the query module, which a build without the query plane leaves out.
//!
//! pico's types are plain C enums, each as wide in the option structs as the target's C ABI
//! makes it (`crate::c_enum`). A C program can store any integer in such a field; a door reads
//! the field once, through the conversion here, before it sends or declares anything, and answers
//! `Z_EINVAL` for a value outside the enum. zenoh-pico judges none of them: it sends every
//! congestion control but `Z_CONGESTION_CONTROL_BLOCK` as DROP
//! (`vendor/zenoh-pico/src/net/primitives.c` @
//! `_z_qos_t qos = _z_n_qos_make(is_express, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK, priority);`),
//! so the refusal differs from it only for a value no program written to pico's enums states.

use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::reliability::Reliability;

use crate::result::{ZResult, Z_EINVAL};

pub type z_congestion_control_t = crate::c_enum::PicoEnum;
pub type z_priority_t = crate::c_enum::PicoEnum;

/// pico `Z_CONGESTION_CONTROL_BLOCK` (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
/// `Z_CONGESTION_CONTROL_BLOCK = 1,`), the value pico's `z_query_reply_options_default` writes
/// (`vendor/zenoh-pico/src/api/api.c` @
/// `options->congestion_control = Z_CONGESTION_CONTROL_BLOCK;`). NOT 0: that is
/// `Z_CONGESTION_CONTROL_DROP`, a different documented default.
pub(crate) const Z_CONGESTION_CONTROL_BLOCK: z_congestion_control_t = 1;

/// pico `Z_PRIORITY_DEFAULT` = `Z_PRIORITY_DATA` = 5
/// (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @ `Z_PRIORITY_DEFAULT = Z_PRIORITY_DATA`).
pub(crate) const Z_PRIORITY_DEFAULT: z_priority_t = 5;

/// pico `Z_CONGESTION_CONTROL_DROP` (`api/constants.h:215`) = 0. Named because
/// this file's sibling ABI (`wz-capi-c`) INVERTS both values, and R311y545 paid
/// for reading one crate's constant while writing the other's — the two enums
/// look identical and are not.
pub(crate) const Z_CONGESTION_CONTROL_DROP: z_congestion_control_t = 0;

/// pico's `z_congestion_control_t` as wz's typed [`CongestionControl`], for every plane alike: a
/// put's, a publisher's, a get's, a querier's and an advanced publisher's cache's. pico has no
/// `BLOCK_FIRST`, so its two values are the whole domain; any other is `Z_EINVAL`.
pub(crate) const fn congestion_of(c: z_congestion_control_t) -> Result<CongestionControl, ZResult> {
    match c {
        Z_CONGESTION_CONTROL_DROP => Ok(CongestionControl::Drop),
        Z_CONGESTION_CONTROL_BLOCK => Ok(CongestionControl::Block),
        _ => Err(Z_EINVAL),
    }
}

/// wz's typed [`CongestionControl`] as pico's `z_congestion_control_t`: DROP for `Drop`, and
/// BLOCK for the two that wait, pico having no BLOCK_FIRST. The inverse of [`congestion_of`] over
/// pico's two values; const, so a default an options row is written from reads it.
#[cfg(feature = "query")]
pub(crate) const fn congestion_to_pico(c: CongestionControl) -> z_congestion_control_t {
    match c {
        CongestionControl::Drop => Z_CONGESTION_CONTROL_DROP,
        CongestionControl::Block | CongestionControl::BlockFirst => Z_CONGESTION_CONTROL_BLOCK,
    }
}

/// pico's `z_priority_t` as wz's typed [`Priority`]: `Z_PRIORITY_REAL_TIME` (1) to
/// `Z_PRIORITY_BACKGROUND` (7). Wire priority 0 is zenoh's own control traffic, which pico's enum
/// keeps to itself (`_Z_PRIORITY_CONTROL`) and no C option states, so it is `Z_EINVAL` with every
/// value past 7.
pub(crate) const fn priority_of(p: z_priority_t) -> Result<Priority, ZResult> {
    match p {
        // The range holds the value, so the narrowing keeps it on every width of the enum.
        1..=7 => Ok(Priority::from_wire(p as u8)),
        _ => Err(Z_EINVAL),
    }
}

/// pico's `z_reliability_t` as wz's [`Reliability`]. INVERTED against wz's own enum: pico spells
/// `RELIABLE = 0` / `BEST_EFFORT = 1` while wz is `BestEffort = 0` / `Reliable = 1`; any other
/// value is `Z_EINVAL`.
pub(crate) const fn reliability_of(
    r: crate::pubsub::z_reliability_t,
) -> Result<Reliability, ZResult> {
    match r {
        crate::pubsub::Z_RELIABILITY_RELIABLE => Ok(Reliability::Reliable),
        crate::pubsub::Z_RELIABILITY_BEST_EFFORT => Ok(Reliability::BestEffort),
        _ => Err(Z_EINVAL),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values no field of these enums names, on every width a target gives the enums.
    const OUTSIDE: [crate::c_enum::PicoEnum; 3] = [8, 0x7f, crate::c_enum::PicoEnum::MAX];

    /// pico's two congestion controls are read as their own, and every other value is refused.
    /// Turned red by an unnamed value read as BLOCK or as DROP, as the reading before took it.
    #[test]
    fn a_congestion_control_outside_picos_enum_is_refused() {
        assert_eq!(
            congestion_of(Z_CONGESTION_CONTROL_BLOCK),
            Ok(CongestionControl::Block)
        );
        assert_eq!(
            congestion_of(Z_CONGESTION_CONTROL_DROP),
            Ok(CongestionControl::Drop)
        );
        for unnamed in [2, 3, 7].into_iter().chain(OUTSIDE) {
            assert_eq!(congestion_of(unnamed), Err(Z_EINVAL), "{unnamed}");
        }
    }

    /// pico's seven priorities are read as the wire's, and the control priority and every value
    /// past 7 are refused. Turned red by a value clamped to the default, or 0 taken as control.
    #[test]
    fn a_priority_outside_picos_enum_is_refused() {
        for named in 1..=7u8 {
            assert_eq!(
                priority_of(z_priority_t::from(named)),
                Ok(Priority::from_wire(named))
            );
        }
        assert_eq!(priority_of(Z_PRIORITY_DEFAULT), Ok(Priority::Data));
        for unnamed in [0].into_iter().chain(OUTSIDE) {
            assert_eq!(priority_of(unnamed), Err(Z_EINVAL), "{unnamed}");
        }
    }

    /// pico's two reliabilities are read inverted, as wz numbers them, and every other value is
    /// refused. Turned red by an unnamed value read as reliable.
    #[test]
    fn a_reliability_outside_picos_enum_is_refused() {
        assert_eq!(
            reliability_of(crate::pubsub::Z_RELIABILITY_RELIABLE),
            Ok(Reliability::Reliable)
        );
        assert_eq!(
            reliability_of(crate::pubsub::Z_RELIABILITY_BEST_EFFORT),
            Ok(Reliability::BestEffort)
        );
        for unnamed in [2, 7].into_iter().chain(OUTSIDE) {
            assert_eq!(reliability_of(unnamed), Err(Z_EINVAL), "{unnamed}");
        }
    }
}

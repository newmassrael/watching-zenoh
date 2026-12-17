// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! pico's enum-typed QoS option fields: `z_congestion_control_t` and `z_priority_t`.
//!
//! Core types of the publication path (a put, a delete, a publisher carry both), so they live
//! here and not in the query module, which a build without the query plane leaves out.
//!
//! pico's two types are plain C enums, each as wide in the option structs as the target's C ABI
//! makes it (`crate::c_enum`).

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
/// put's, a publisher's, a get's, a querier's and an advanced publisher's cache's.
///
/// pico has no `BLOCK_FIRST`, so the mapping is total over its enum. zenoh-pico blocks on
/// `Z_CONGESTION_CONTROL_BLOCK` alone and drops on any other value, an unrecognised one included,
/// whatever the plane's default (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_qos_t qos = _z_n_qos_make(is_express, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK, priority);`;
/// a get's, `vendor/zenoh-pico/src/api/api.c` @
/// `_z_n_qos_t qos = _z_n_qos_make(opt.is_express, opt.congestion_control == Z_CONGESTION_CONTROL_BLOCK, opt.priority);`).
///
/// [`CongestionControl`]: wz_session_core::qos::CongestionControl
pub(crate) fn congestion_from_pico(
    c: z_congestion_control_t,
) -> wz_session_core::qos::CongestionControl {
    use wz_session_core::qos::CongestionControl;
    match c {
        Z_CONGESTION_CONTROL_BLOCK => CongestionControl::Block,
        _ => CongestionControl::Drop,
    }
}

/// Judges `stated`, the congestion control the options of a door state (`None` where they state
/// none), for a session under `policy`: `Z_EINVAL` for a value zenoh-pico's enum does not name where
/// the session's `congestion-control-check` is on, so the door refuses the call before it sends or
/// declares anything. With it off every value is taken, as zenoh-pico takes it
/// ([`congestion_from_pico`]).
#[cfg(feature = "congestion-control-check")]
pub(crate) fn congestion_admitted(
    stated: Option<z_congestion_control_t>,
    policy: &wz_session_core::policy::SessionPolicy,
) -> Result<(), crate::result::ZResult> {
    let named = matches!(
        stated,
        None | Some(Z_CONGESTION_CONTROL_BLOCK | Z_CONGESTION_CONTROL_DROP)
    );
    if named || !policy.congestion_control_check() {
        return Ok(());
    }
    Err(crate::result::Z_EINVAL)
}

/// wz's typed [`CongestionControl`] as pico's `z_congestion_control_t`: DROP for `Drop`, and
/// BLOCK for the two that wait, pico having no BLOCK_FIRST. The inverse of
/// [`congestion_from_pico`] over pico's two values; const, so a default an options row is
/// written from reads it.
///
/// [`CongestionControl`]: wz_session_core::qos::CongestionControl
#[cfg(feature = "query")]
pub(crate) const fn congestion_to_pico(
    c: wz_session_core::qos::CongestionControl,
) -> z_congestion_control_t {
    use wz_session_core::qos::CongestionControl;
    match c {
        CongestionControl::Drop => Z_CONGESTION_CONTROL_DROP,
        CongestionControl::Block | CongestionControl::BlockFirst => Z_CONGESTION_CONTROL_BLOCK,
    }
}

/// pico's `z_priority_t` as wz's typed [`Priority`].
///
/// R311y551. pico's enum spans 1..=7 (`Z_PRIORITY_REAL_TIME` .. `BACKGROUND`);
/// wire priority 0 (`Control`) is zenoh's own control traffic and has no pico
/// spelling, so it is accepted on the wire and never produced from a C option.
/// Anything outside 0..=7 cannot fit the 3-bit field and clamps to the default.
///
/// [`Priority`]: wz_session_core::qos::Priority
pub(crate) fn priority_from_pico(p: z_priority_t) -> wz_session_core::qos::Priority {
    use wz_session_core::qos::Priority;
    // Widened first: a pico enum is one byte on a bare Arm core and a word elsewhere, and the
    // widening is a conversion on every target.
    match u8::try_from(i64::from(p)) {
        Ok(byte) if byte <= 7 => Priority::from_wire(byte),
        _ => Priority::DEFAULT,
    }
}

#[cfg(test)]
mod tests {
    use super::{congestion_from_pico, Z_CONGESTION_CONTROL_BLOCK, Z_CONGESTION_CONTROL_DROP};
    use wz_session_core::qos::CongestionControl;

    /// A congestion control zenoh-pico's enum does not name drops, as zenoh-pico's own does, on
    /// every plane. The CONTROL is pico's two values, each read as its own. Turned red by an
    /// unrecognised value read as BLOCK.
    #[test]
    fn an_unrecognised_congestion_control_drops() {
        assert_eq!(
            congestion_from_pico(Z_CONGESTION_CONTROL_BLOCK),
            CongestionControl::Block,
            "CONTROL: BLOCK"
        );
        assert_eq!(
            congestion_from_pico(Z_CONGESTION_CONTROL_DROP),
            CongestionControl::Drop,
            "CONTROL: DROP"
        );
        for unknown in [2, 7, super::z_congestion_control_t::MAX] {
            assert_eq!(
                congestion_from_pico(unknown),
                CongestionControl::Drop,
                "the value {unknown}"
            );
        }
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which upstream's advanced publisher and subscriber a host keeps: zenoh's (the Rust and zenoh-c
//! hosts) or zenoh-pico's (the zenoh-pico C ABI). The two agree on the wire's grammar and differ
//! in a few rules; each rule reads this, so the one body keeps both and a door hands the one its
//! preset is.

use wz_session_core::text_out::TextOut;
use wz_session_core::zid_hex::{write_wide_hex, write_zenoh_hex};

/// The upstream whose rules an advanced entity follows where zenoh and zenoh-pico differ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdvancedContract {
    /// zenoh's (`zenoh-ext`).
    #[default]
    Zenoh,
    /// zenoh-pico's (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
    /// `z_result_t ze_declare_advanced_publisher(` and
    /// `vendor/zenoh-pico/src/api/advanced_subscriber.c` @
    /// `z_result_t ze_declare_advanced_subscriber(`).
    ZenohPico,
}

impl AdvancedContract {
    /// Write `zid` as this upstream writes a zid in an `@adv` key: zenoh's `Display`, which
    /// drops the leading zeros, or zenoh-pico's 32 digits
    /// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
    /// `_Z_CLEAN_RETURN_IF_ERR(z_id_to_string(&zid, &zid_str), z_keyexpr_drop(z_keyexpr_move(suffix)));`).
    /// The two name one id with different keys, so a key is matched only by its own upstream's.
    pub fn write_zid(self, zid: &[u8], out: &mut dyn TextOut) {
        match self {
            Self::Zenoh => write_zenoh_hex(zid, out),
            Self::ZenohPico => write_wide_hex(zid, out),
        }
    }
}

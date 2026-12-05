// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The limits of a session core built for a zenoh preset (`limits-zenoh`): a limit whose upstream
//! key states it takes zenoh's value as its default. Read here against the number a build states,
//! as `caps.rs` binds each limit to the generated module and reads no stated number itself.

use wz_session_core::caps::PICO_UNICAST_BATCH_BYTES;

/// A core built for a zenoh preset advertises zenoh's own unicast batch, 65535 bytes
/// (`transport/link/tx/batch_size`), and one built for none the declared 2048. A build that
/// states the number is not this test's subject. Turned red by a default that does not read the
/// feature.
#[test]
fn a_core_built_for_a_zenoh_preset_takes_zenohs_unicast_batch() {
    if option_env!("WZ_LIMIT_PICO_UNICAST_BATCH_BYTES").is_some() {
        return;
    }
    let default = if cfg!(feature = "limits-zenoh") {
        65_535
    } else {
        2048
    };
    assert_eq!(PICO_UNICAST_BATCH_BYTES, default);
}

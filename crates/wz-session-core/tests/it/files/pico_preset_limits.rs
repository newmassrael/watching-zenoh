// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The limits of a session core that serves the pico ABI alone: each one zenoh-pico bounds by a
//! constant or a structure of its build is that bound where the build states none, as the Kconfig's
//! defaults make it. Read here against the number a build states, as `caps.rs` binds each limit to
//! the generated module and reads no stated number itself.

use wz_session_core::caps;

/// zenoh-pico's own bound of each limit it bounds itself, beside the declared default every other
/// core holds. A limit the build states is not this test's subject. Turned red by a default that
/// does not read whom the core serves, and by one that reads it in a core two ABIs share.
#[test]
fn a_core_that_serves_the_pico_abi_alone_holds_zenoh_picos_own_bounds() {
    let pico_alone = cfg!(all(
        feature = "original-zenoh-pico",
        not(feature = "original-zenoh-c"),
        not(feature = "original-zenoh")
    ));
    let rows = [
        (option_env!("WZ_LIMIT_MAX_FACES"), caps::MAX_FACES, 10, 1000),
        (option_env!("WZ_LIMIT_MAX_TASKS"), caps::MAX_TASKS, 11, 16),
        (
            option_env!("WZ_LIMIT_MAX_ACCEPT_PENDING"),
            caps::MAX_ACCEPT_PENDING,
            1,
            100,
        ),
        (
            option_env!("WZ_LIMIT_RX_POOL_BUFFERS"),
            caps::RX_POOL_BUFFERS,
            2,
            4,
        ),
        (
            option_env!("WZ_LIMIT_UDP_PORT_SLOTS"),
            caps::UDP_PORT_SLOTS,
            10,
            64,
        ),
    ];
    for (stated, built, pico, own) in rows {
        if stated.is_none() {
            assert_eq!(built, if pico_alone { pico } else { own });
        }
    }
}

/// A program's link holds one batch of the widest with its length at the least, whatever the build
/// states of the batches. Turned red by a default that stays at the preset's number under a wider
/// batch, which does not compile.
#[test]
fn a_programs_link_holds_one_whole_batch_of_the_builds_widest() {
    let widest = caps::PICO_UNICAST_BATCH_BYTES.max(caps::PICO_MULTICAST_BATCH_BYTES);
    assert!(caps::APP_LINK_QUEUE_BYTES >= widest + 2);
}

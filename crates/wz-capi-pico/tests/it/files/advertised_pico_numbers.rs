// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A session of this ABI advertises the numbers of zenoh-pico's value build switches, and not
//! zenoh's: its InitSyn carries pico's `BATCH_UNICAST_SIZE`
//! (`vendor/zenoh-pico/src/protocol/definitions/transport.c` @
//! `msg._body._init._batch_size = Z_BATCH_UNICAST_SIZE;`), 2048, zenoh-pico's CMake default, where
//! zenoh's is 65535. The build's value is the bound a session may state up to, so a build that
//! states more still opens its sessions at 2048, and one that states less at its own.
//!
//! What is compared is the bytes a session of the simulated world hands its program's transport as
//! it dials (`crate::wire::dialled`) and not a value the session reports about itself.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use wz_session_core::caps::PICO_UNICAST_BATCH_BYTES;

use crate::wire::{batch_size, dialled, resolutions, session_width_code};

/// A build that states no number states pico's own default
/// (`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(BATCH_UNICAST_SIZE 2048`). Only a default
/// build runs it: one that states another number is the subject of the test below, not a failure of
/// this one.
#[test]
fn a_build_that_states_no_number_states_picos_default() {
    let _program = crate::programs::admit();
    if option_env!("WZ_LIMIT_PICO_UNICAST_BATCH_BYTES").is_some() {
        return;
    }
    assert_eq!(PICO_UNICAST_BATCH_BYTES, 2048);
}

/// The batch is pico's under the build's bound, the sequence-number width the build's
/// `sn-resolution` policy, and the request-id width beside it pico's fixed 32 bits whatever the
/// policy states. Turned red by an open that advertises the bound itself, or zenoh's default.
#[test]
fn the_init_syn_advertises_the_numbers_the_build_states() {
    let _program = crate::programs::admit();
    let init = dialled(|_| {}).init;
    assert_eq!(
        usize::from(batch_size(&init)),
        wz_session_core::limit_binding::opening_value(2048, PICO_UNICAST_BATCH_BYTES),
        "the InitSyn advertises pico's BATCH_UNICAST_SIZE under the build's bound"
    );
    assert_eq!(
        resolutions(&init) & 0x03,
        session_width_code(),
        "the InitSyn advertises the sequence-number width the build states"
    );
    assert_eq!(
        resolutions(&init) >> 2 & 0x03,
        0x02,
        "the request-id width is pico's fixed 32 bits"
    );
}

/// The profile of the batches zenoh-pico's `make` gives a host program
/// (`configs/session-profiles/zenoh-pico-make.toml`), which a host all-doors library declares.
#[cfg(feature = "config-policy")]
const MAKE_PROFILE: &core::ffi::CStr = c"zenoh-pico-make";

/// The batch a session advertises is chosen at its open, and a profile the build declares chooses
/// it: a session opened under the make profile advertises 65535, past the 2048 a session that names
/// no profile opens at, up to the bound the build holds. A build that declares no such profile
/// refuses its name where it is stated, before any open. Turned red by an open that reads the batch
/// from the build's opening and not from the profile's layer, or by a door that takes a name the
/// build does not declare.
#[test]
#[cfg(feature = "config-policy")]
fn a_session_opened_under_the_make_profile_advertises_its_batch() {
    use wz_capi_pico::config_policy::zext_config_set_profile;
    use wz_capi_pico::{
        z_config_default, z_config_drop, z_config_loan_mut, z_config_move, z_owned_config_t, Z_OK,
    };

    let _program = crate::programs::admit();
    let name = MAKE_PROFILE.to_str().expect("a profile's name");
    if wz_session_core::policy_document::Profile::find(name).is_none() {
        // SAFETY: a config made and let go of here, and a C string.
        unsafe {
            let mut config: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_ne!(
                zext_config_set_profile(z_config_loan_mut(&mut config), MAKE_PROFILE.as_ptr()),
                Z_OK,
                "a build that declares no {name} refuses its name"
            );
            z_config_drop(z_config_move(&mut config));
        }
        return;
    }
    let init = dialled(|config| {
        // SAFETY: a live config and a C string.
        let named =
            unsafe { zext_config_set_profile(z_config_loan_mut(config), MAKE_PROFILE.as_ptr()) };
        assert_eq!(named, Z_OK);
    })
    .init;
    let batch = batch_size(&init);
    assert_eq!(
        batch, 65535,
        "a session opened under {name} advertises the batch its row states"
    );
    assert!(usize::from(batch) <= PICO_UNICAST_BATCH_BYTES);
}

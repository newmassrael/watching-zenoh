// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The tick rate the build hands Rust is the one the kernel's config states, whatever it is.
//!
//! The probe is written for the compilers that build the kernel, GCC and Clang.
#![cfg(not(windows))]

#[path = "../tick_rate.rs"]
mod tick_rate;

use std::path::Path;

/// The rate of the config in `config`, a directory of this package, as `build.rs` reads it.
fn rate_of(config: &str) -> Result<u32, String> {
    let package = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(config.replace('/', "-"));
    std::fs::create_dir_all(&out).expect("the test's directory is made");
    let host = env!("FREERTOS_SYS_HOST");
    let compiler = cc::Build::new()
        .host(host)
        .target(host)
        .opt_level(0)
        .debug(false)
        .cargo_metadata(false)
        .out_dir(&out)
        .get_compiler();
    tick_rate::read(
        &compiler,
        &package.join("tick_rate_probe.c"),
        &package.join(config),
        &out,
    )
}

/// Each config's own rate is read: the reference one, one of 100 Hz, and one worked out to
/// 1024 Hz. Turned red by a rate written down beside the config.
#[test]
fn the_rate_is_the_one_the_config_states() {
    assert_eq!(rate_of("port/cross-test"), Ok(1_000));
    assert_eq!(rate_of("tests/config-100hz"), Ok(100));
    assert_eq!(rate_of("tests/config-1024hz"), Ok(1_024));
}

/// A config of no rate is refused with its number, and one that is not there is refused. Turned
/// red by a rate of 0 handed on, by which the clock would divide.
#[test]
fn a_config_of_no_rate_is_refused() {
    let none = rate_of("tests/config-0hz").expect_err("0 Hz is no rate");
    assert!(none.contains("is 0: a tick rate is 1 to"), "{none}");
    let absent = rate_of("tests").expect_err("no config is there");
    assert!(absent.contains("did not compile"), "{absent}");
}

/// A build with no config has no rate to hand on, and says so rather than handing on a number.
/// Turned red by a stub that stands a rate in for the missing one.
#[test]
fn a_build_with_no_config_has_no_rate() {
    if option_env!("WZ_FREERTOS_CONFIG").is_none() {
        assert_eq!(freertos_sys::TICK_RATE_HZ, None);
    }
}

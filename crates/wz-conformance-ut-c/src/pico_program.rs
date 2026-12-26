// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The upper tester program of the C API (`c/upper_tester.c`) read by the host C compiler as the
//! program of a build it tests is: against zenoh-pico's own headers, under the config.h
//! `wz_config.py --pico-config-h` renders for that build of wz's pico library, and this crate's
//! header, with every warning an error. Linking it against the library under test and this
//! crate's archive is the deployer's. A missing interpreter or compiler fails the test.

use std::path::Path;
use std::process::Command;

/// The program compiled to an object under the config.h of `config_h`, the arguments of
/// `wz_config.py` after `--pico-config-h`; why it does not, as the compiler said it.
fn compiled(config_h: &[&str], scratch: &Path) -> Result<(), String> {
    let rendered = Command::new("python3")
        .arg(wz_codegen_build::data("scripts/lib/wz_config.py"))
        .arg("--pico-config-h")
        .args(config_h)
        .output()
        .unwrap_or_else(|e| panic!("python3 could not be started: {e}"));
    assert!(
        rendered.status.success(),
        "wz_config.py --pico-config-h {config_h:?} refused:\n{}",
        String::from_utf8_lossy(&rendered.stderr)
    );
    let overlay = scratch.join("overlay");
    std::fs::create_dir_all(overlay.join("zenoh-pico")).expect("the overlay directory");
    std::fs::write(overlay.join("zenoh-pico/config.h"), &rendered.stdout)
        .expect("the build's config.h");
    let platform = if cfg!(target_os = "macos") {
        "-DZENOH_MACOS"
    } else {
        "-DZENOH_LINUX"
    };
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let done = Command::new(&cc)
        .args(["-std=gnu11", "-Wall", "-Werror", "-c", platform, "-I"])
        .arg(&overlay)
        .arg("-I")
        .arg(wz_codegen_build::data_dir("vendor/zenoh-pico/include"))
        .arg("-I")
        .arg(wz_codegen_build::data_dir(
            "crates/wz-conformance-ut-c/include",
        ))
        .arg(wz_codegen_build::data(
            "crates/wz-conformance-ut-c/c/upper_tester.c",
        ))
        .arg("-o")
        .arg(scratch.join("upper_tester.o"))
        .output()
        .unwrap_or_else(|e| panic!("the host C compiler `{cc}` could not be started: {e}"));
    if done.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&done.stderr).into_owned())
    }
}

/// The program of wz's pico library of its default features, the pico-equal build, every
/// primitive's function compiled in.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test starts python3 and a C compiler, which the interpreter does not"
)]
fn the_pico_program_compiles_for_the_default_build() {
    let scratch = wz_codegen_build::ScratchDir::new("wz-ut-pico-default");
    if let Err(said) = compiled(&[""], scratch.path()) {
        panic!("c/upper_tester.c does not compile for the default build:\n{said}");
    }
}

/// The program of the cooperative engine's library with none of its features asked, where the
/// switches of most primitives are off: the functions of a primitive the build has not are left
/// out with what only they use.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test starts python3 and a C compiler, which the interpreter does not"
)]
fn the_pico_program_compiles_for_a_build_of_no_feature_asked() {
    let scratch = wz_codegen_build::ScratchDir::new("wz-ut-pico-bare");
    if let Err(said) = compiled(&["--engine", "coop", ""], scratch.path()) {
        panic!("c/upper_tester.c does not compile for a build of no feature asked:\n{said}");
    }
}

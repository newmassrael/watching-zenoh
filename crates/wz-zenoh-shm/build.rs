//
// Copyright (c) 2025 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-shm 1.10.2, file
// build.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2).

fn main() {
    // What this reads: a script that says nothing is run again, with every crate above it built
    // again, whenever any file of the package is newer. Another target has a build of its own.
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_OS");
    // `shm_external_lockfile` is the only cfg alias this crate actually
    // queries (see src/posix_shm/cleanup.rs, src/shm/unix.rs) -- it marks
    // platforms that don't support advisory file locking on tmpfs: the BSD
    // family (including all Apple targets, which are BSD-derived) plus
    // Redox. Computed directly instead of pulling in the `cfg_aliases`
    // crate for a single derived flag.
    let target_os = std::env::var("CARGO_CFG_TARGET_OS")
        .expect("CARGO_CFG_TARGET_OS must be set by Cargo when running build scripts");
    let shm_external_lockfile = matches!(
        target_os.as_str(),
        "freebsd"
            | "dragonfly"
            | "netbsd"
            | "openbsd"
            | "ios"
            | "macos"
            | "watchos"
            | "tvos"
            | "visionos"
            | "redox"
    );

    println!("cargo:rustc-check-cfg=cfg(shm_external_lockfile)");
    if shm_external_lockfile {
        println!("cargo:rustc-cfg=shm_external_lockfile");
    }
}

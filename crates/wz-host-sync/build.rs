// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Declares `cfg(wz_commit_faults)`, which a test build sets (`--cfg wz_commit_faults`) for a POSIX
//! host whose pages no one committed fault as Windows' do (`src/unix.rs`), so the workspace's denied
//! warnings take it as known.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(wz_commit_faults)");
}

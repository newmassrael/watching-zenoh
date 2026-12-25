// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The example programs of the pinned zenoh a session of this library meets, which
//! `scripts/build-zenohd.sh` builds beside zenohd.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::session::{HOUR_MS, PATIENT};

/// The example `name`, handed `args`, whose standard output goes nowhere unless the caller says
/// so. It scouts nothing, and is held to the bounds of the sessions it meets.
/// `dir_env` names the variable that says where the examples are, where a run states one.
pub(crate) fn example(dir_env: &str, name: &str, args: &[&str]) -> Command {
    let dir = std::env::var_os(dir_env).map_or_else(
        || {
            wz_codegen_build::ensure_fixture(wz_codegen_build::ZENOHD_FIXTURE);
            wz_codegen_build::artifact("target/zenohd")
        },
        PathBuf::from,
    );
    let path = dir.join(name);
    assert!(
        path.is_file(),
        "{name} is missing at {}: {dir_env} names it, or the zenohd fixture \
         (scripts/lib/fixtures.toml) was made without it",
        path.display()
    );
    let mut command = Command::new(path);
    command.arg("--no-multicast-scouting").args(args);
    for key in PATIENT {
        command.arg("--cfg").arg(format!("{key}:{HOUR_MS}"));
    }
    command
        .env("RUST_LOG", "error")
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    command
}

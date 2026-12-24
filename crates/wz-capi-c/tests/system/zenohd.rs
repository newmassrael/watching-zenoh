// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A stock zenohd beside a session of this library: what it is started with, and what it wrote, read
//! once it has ended. The router is held to the version this tree pins (`wz_codegen_build`).

use std::process::{Command, Stdio};

use tempfile::NamedTempFile;
use wz_codegen_build::zenohd_binary;
#[cfg(all(unix, feature = "transport_unixsock-stream"))]
use wz_host_test_support::dial_back::{spawn_up, UpChild};

#[cfg(all(unix, feature = "transport_unixsock-stream"))]
use crate::session::{HOUR_MS, PATIENT};

/// A zenohd to start, and the file both its streams go to.
pub(crate) struct Written(NamedTempFile);

/// A zenohd handed `args`, which writes what it does at debug, and where it writes it. It binds no
/// REST port, which two at once would dispute.
pub(crate) fn zenohd<I: AsRef<std::ffi::OsStr>>(
    args: impl IntoIterator<Item = I>,
) -> (Command, Written) {
    let written = NamedTempFile::new().expect("a file for what zenohd writes");
    // One open file for both streams, so neither writes over the other.
    let out = written.reopen().expect("the file opens to write");
    let err = out.try_clone().expect("the open file is shared");
    let mut command = Command::new(zenohd_binary());
    command
        .args(args)
        .args(["--rest-http-port", "none"])
        .env("RUST_LOG", "z=debug")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    (command, Written(written))
}

/// A zenohd router that listens at `locator`, its listener open, for a test that reads nothing of
/// what it writes. It finds no other node, and is held to the bounds of the sessions it meets.
#[cfg(all(unix, feature = "transport_unixsock-stream"))]
pub(crate) fn router_at(locator: &str) -> UpChild {
    let mut args = ["-l", locator, "--no-multicast-scouting"]
        .map(str::to_owned)
        .to_vec();
    for key in PATIENT {
        args.extend(["--cfg".to_owned(), format!("{key}:{HOUR_MS}")]);
    }
    spawn_up("the zenohd router", &mut zenohd(args).0)
}

impl Written {
    /// All of it, once `zenohd` is over: dropped, which ends a process that still ran.
    // Which files of this executable read it depends on the build's doors.
    #[allow(dead_code)]
    pub(crate) fn once_over<P>(&self, zenohd: P) -> String {
        drop(zenohd);
        std::fs::read_to_string(self.0.path()).expect("what zenohd wrote is text")
    }
}

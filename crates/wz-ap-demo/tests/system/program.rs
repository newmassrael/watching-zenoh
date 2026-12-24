// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the tests of this executable share: the demo run to its end, an address it cannot have, and
//! a directory for the documents it reads.
//!
//! A run is read once it has ended by itself. One that would stay up is given an address another
//! listener holds, or a dial that is refused, so it ends whether or not the code under test does
//! what it should, and no test needs a time by which it must have.

use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

/// A run of the demo that ended.
pub(crate) struct Ran {
    /// Its exit status; none where a signal ended it.
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    /// Everything it logged and refused.
    pub(crate) stderr: String,
}

/// Run the demo with `args` to its end. Its log is at `info` whatever the shell that runs the
/// tests states.
pub(crate) fn run<A: AsRef<std::ffi::OsStr>>(args: &[A]) -> Ran {
    let out = Command::new(env!("CARGO_BIN_EXE_wz-ap-demo"))
        .args(args)
        .env("RUST_LOG", "info")
        .output()
        .expect("the demo binary runs");
    Ran {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// A loopback address a listener of this process holds: a program that would listen there is
/// refused by the host for as long as this is held.
#[must_use = "the address is taken only while this is held"]
pub(crate) struct Taken(TcpListener);

impl Taken {
    pub(crate) fn new() -> Taken {
        Taken(TcpListener::bind("127.0.0.1:0").expect("a loopback port to hold"))
    }

    fn at(&self) -> SocketAddr {
        self.0.local_addr().expect("the held address is readable")
    }

    pub(crate) fn locator(&self) -> String {
        format!("tcp/{}", self.at())
    }

    /// The host's own words for a listen here, as the demo's error carries them.
    #[cfg(feature = "routing-peer")]
    pub(crate) fn refusal(&self) -> String {
        TcpListener::bind(self.at())
            .expect_err("the address is held")
            .to_string()
    }
}

/// A directory of one test's own, removed with it.
pub(crate) struct Dir(PathBuf);

impl Dir {
    pub(crate) fn new() -> Dir {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nth = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("wz-ap-demo-system-{}-{nth}", std::process::id()));
        std::fs::create_dir_all(&path).expect("a directory of this test's own");
        Dir(path)
    }

    /// Where the file `name` of the directory is, or would be.
    pub(crate) fn path(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }

    /// The path of the file `name`, written with `text`.
    pub(crate) fn write(&self, name: &str, text: &str) -> String {
        let path = self.path(name);
        std::fs::write(&path, text).expect("the document is written");
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

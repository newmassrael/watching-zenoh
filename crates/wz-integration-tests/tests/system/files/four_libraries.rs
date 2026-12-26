// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One program written in both C interfaces and compiled against each original and against wz in
//! that original's place, for the tests that hold two originals which answer apart and wz to each.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    assert_zenoh_c_arm_pairing, compile_zenoh_c_example, read_captured, wz_capi_c_cdylib,
    wz_capi_pico_cdylib, zenoh_c_oracle, zenoh_c_shared_library, zenoh_pico_library_dir,
    ChildGuard,
};

use super::pico_node_lists_twice_and_diff::compiled;

/// The program on each library.
pub(super) struct Programs {
    pub zenoh_pico: PathBuf,
    pub wz_pico: PathBuf,
    pub zenoh_c: PathBuf,
    pub wz_zenoh_c: PathBuf,
}

/// `pico` compiled against zenoh-pico and wz's pico library, and `zenoh_c` against zenoh-c and
/// wz's zenoh-c library, in `dir`.
pub(super) fn on_each(dir: &Path, pico: &str, zenoh_c: &str) -> Programs {
    let (include, _libdir, _examples) = zenoh_c_oracle();
    assert_zenoh_c_arm_pairing(&include);
    let on_zenoh_c = |library: PathBuf, name: &str| {
        let libdir = library.parent().expect("the library has a directory");
        let dir = dir.join(name);
        std::fs::create_dir_all(&dir).expect("the build directory of one library");
        std::fs::write(dir.join("probe.c"), zenoh_c).expect("write the program's source");
        compile_zenoh_c_example("probe", &dir, &include, &dir, libdir, name)
            .unwrap_or_else(|diag| panic!("the program does not link against {name}\n{diag}"))
    };
    let wz_pico = wz_capi_pico_cdylib();
    let wz_pico = wz_pico.parent().expect("the library has a directory");
    Programs {
        zenoh_pico: compiled(dir, &zenoh_pico_library_dir(), "zenohpico", pico),
        wz_pico: compiled(dir, wz_pico, "wz_capi_pico", pico),
        zenoh_c: on_zenoh_c(zenoh_c_shared_library(), "zenohc"),
        wz_zenoh_c: on_zenoh_c(wz_capi_c_cdylib(), "wz_capi_c"),
    }
}

/// A running program: its standard input is held open until [`Running::let_go`], and what it prints
/// is captured.
pub(super) struct Running {
    name: String,
    guard: ChildGuard,
    capture: std::fs::File,
}

impl Running {
    pub(super) fn of(program: &Path, args: &[String]) -> Self {
        let name = program.display().to_string();
        let capture = tempfile::tempfile().expect("the program's capture");
        let handle = || capture.try_clone().expect("a handle of the capture");
        let child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(handle())
            .stderr(handle())
            .spawn()
            .unwrap_or_else(|why| panic!("{name} did not run: {why}"));
        let guard = ChildGuard::wrap(name.clone(), child);
        Self {
            name,
            guard,
            capture,
        }
    }

    pub(super) fn child(&mut self) -> &mut Child {
        self.guard.child_mut()
    }

    pub(super) fn has_ended(&mut self) -> bool {
        let ended = self.child().try_wait();
        ended.expect("the program is this test's child").is_some()
    }

    /// What the program has printed.
    pub(super) fn printed(&mut self) -> String {
        read_captured(&mut self.capture)
    }

    /// Fail the run with `what` and what the program printed.
    #[track_caller]
    pub(super) fn fail(&mut self, what: &str) -> ! {
        let said = self.printed();
        panic!("{}: {what}, and it printed:\n{said}", self.name)
    }

    /// End the program's standard input, which it reads to end.
    pub(super) fn let_go(&mut self) {
        drop(self.child().stdin.take());
    }

    /// What the program printed in all, once it ended.
    pub(super) fn its_end(mut self) -> String {
        until(format!("{}'s end", self.name), || self.has_ended());
        self.printed()
    }
}

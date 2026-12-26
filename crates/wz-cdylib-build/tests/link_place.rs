// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The place `wz-stable-link` stands its links in, seen from outside the program: a link cut short
//! (its process killed while the linker runs) leaves its links where it stood them, so they must lie
//! in no directory of the build, which a walk of the build's tree would follow back into the tree.
//! A host's directory links are symbolic links on Unix and junctions on Windows; the place is the
//! same rule on both, so the Unix link stands for both here.

#![cfg(unix)]

use wz_test_panics as _;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

/// A directory of the test's own under the host's temporary files, taken away when dropped; it
/// holds the build's tree (`ws`, `ws/target` in it), the temporary files the program is given
/// (`tmp`) and the linker it runs (`bin/rust-lld`).
struct Scene {
    root: PathBuf,
}

impl Scene {
    fn new(name: &str) -> Scene {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|time| time.as_nanos())
            .unwrap_or_default();
        let root = std::env::temp_dir().join(format!(
            "wz-stable-link-{name}-{}-{stamp}",
            std::process::id()
        ));
        for dir in ["ws/target", "tmp", "bin"] {
            fs::create_dir_all(root.join(dir)).expect("the scene's directories");
        }
        Scene { root }
    }

    fn workspace(&self) -> PathBuf {
        self.root.join("ws")
    }

    /// The linker the program runs: `body` as a shell script, run where the link stands.
    fn linker(&self, body: &str) {
        let path = self.root.join("bin/rust-lld");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("the linker's script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("an executable");
    }

    /// The program run as rustc runs it for a DLL of the build's target directory, its packaging
    /// rule naming the work tree and the target directory, the scene's linker first on its path and
    /// the scene's `tmp` its directory of temporary files; `extra` after rustc's own arguments.
    fn link(&self, extra: &[String]) -> ExitStatus {
        let ws = self.workspace();
        let target = ws.join("target");
        let rule = self.root.join("ship.args");
        fs::write(
            &rule,
            format!(
                "--remap-path-prefix={}=_workspace\n--remap-path-prefix={}=_target\n",
                ws.display(),
                target.display()
            ),
        )
        .expect("the packaging rule");
        let path = format!(
            "{}:{}",
            self.root.join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        Command::new(env!("CARGO_BIN_EXE_wz-stable-link"))
            .args(["-flavor", "link"])
            .arg(format!("/OUT:{}", target.join("wz.dll").display()))
            .args(extra)
            .env("WZ_LINK_ROOTS", &rule)
            .env("PATH", path)
            .env("TMPDIR", self.root.join("tmp"))
            .status()
            .expect("the program runs")
    }

    /// The places of the program's own left in the scene's temporary files.
    fn places_left(&self) -> Vec<PathBuf> {
        fs::read_dir(self.root.join("tmp"))
            .expect("the scene's temporary files")
            .map(|entry| entry.expect("an entry").path())
            .collect()
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        // Links are removed as links: nothing they lead to is taken.
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Every symbolic link under `dir`, found without following one.
fn links_under(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut walk = vec![dir.to_path_buf()];
    while let Some(dir) = walk.pop() {
        for entry in fs::read_dir(&dir).expect("a directory of the tree") {
            let path = entry.expect("an entry").path();
            let kind = fs::symlink_metadata(&path)
                .expect("an entry's kind")
                .file_type();
            if kind.is_symlink() {
                found.push(path);
            } else if kind.is_dir() {
                walk.push(path);
            }
        }
    }
    found
}

/// A link whose process is killed while the linker runs leaves no link in the build's tree: what
/// it stood lies in the host's temporary files, where the linker ran. Turned red by a place in a
/// directory of the build (beside rustc's output, in the target directory), whose link to the
/// work tree a walk of the tree follows back into it, round and round.
#[test]
fn a_link_cut_short_leaves_no_link_in_the_builds_tree() {
    let scene = Scene::new("cut");
    // The linker runs where the link stands, and its process ends the program's as a cancelled
    // build does, before the program clears the place.
    scene.linker("test -f link.rsp || exit 3\nkill -9 \"$PPID\"\nsleep 5");
    let status = scene.link(&[]);
    assert_eq!(status.code(), None, "the program was killed: {status:?}");
    assert_eq!(links_under(&scene.workspace()), Vec::<PathBuf>::new());
    let left = scene.places_left();
    assert_eq!(left.len(), 1, "the cut link's place: {left:?}");
    assert_eq!(links_under(&left[0]).len(), 2, "the two roots stood there");
}

/// A whole link clears its place: none is left in the temporary files or the build's tree, and
/// the program answers the linker's success. The CONTROL of the test above: the linker ran in the
/// place, which held the response file.
#[test]
fn a_whole_link_leaves_no_place_behind() {
    let scene = Scene::new("whole");
    scene.linker("test -f link.rsp || exit 3");
    let status = scene.link(&[]);
    assert!(status.success(), "the link: {status:?}");
    assert_eq!(links_under(&scene.workspace()), Vec::<PathBuf>::new());
    assert_eq!(scene.places_left(), Vec::<PathBuf>::new());
}

/// A directory the linker searches for libraries (`/LIBPATH`) that lies in no directory of the
/// packaging rule, as the toolchain's do (the Visual Studio installation and the Windows SDK rustc
/// names for an MSVC target), stands under a token of its own: the link reads it there and names
/// it by the token alone. Turned red by such a directory refused as a path under no root, or
/// written into the response file as the host spells it.
#[test]
fn a_library_directory_outside_the_rule_stands_under_a_token_of_its_own() {
    let scene = Scene::new("libpath");
    let tools = scene.root.join("toolchain/lib/x64");
    fs::create_dir_all(&tools).expect("the toolchain's directory");
    fs::write(tools.join("marker.lib"), b"").expect("a library of the toolchain");
    scene.linker(
        "grep -qx '/LIBPATH:_libpath' link.rsp || exit 4\n\
         test -f _libpath/marker.lib || exit 5\n\
         if grep -q toolchain link.rsp; then exit 6; fi",
    );
    let status = scene.link(&[format!("/LIBPATH:{}", tools.display())]);
    assert!(status.success(), "the link: {status:?}");
    assert_eq!(scene.places_left(), Vec::<PathBuf>::new());
}

/// An input in no directory of the packaging rule is still refused, by name, and the linker
/// never runs: only a directory the linker searches stands under a token of its own. The CONTROL
/// of the test above.
#[test]
fn an_input_outside_the_rule_is_refused_still() {
    let scene = Scene::new("input");
    let stray = scene.root.join("stray.lib");
    fs::write(&stray, b"").expect("a stray library");
    scene.linker("exit 7");
    let status = scene.link(&[stray.display().to_string()]);
    assert_eq!(
        status.code(),
        Some(1),
        "refused before the linker ran: {status:?}"
    );
}

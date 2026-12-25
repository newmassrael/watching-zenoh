// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The files a test hands a session by their paths.
#![allow(dead_code)]

use std::ffi::CString;
use std::path::{Path, PathBuf};

/// A directory of one test's own, removed when it goes out of scope.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    /// The directory of the test that names it `name`, which no other test of this process does.
    pub(crate) fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("wz-capi-pico-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the scratch directory");
        Self(dir)
    }

    /// The path of a file named `name` here that holds `contents`, as a config value.
    pub(crate) fn file(&self, name: &str, contents: &str) -> CString {
        let path = self.0.join(name);
        std::fs::write(&path, contents).expect("write the file");
        value(&path)
    }

    /// The path of a file named `name` here that is not there.
    pub(crate) fn absent(&self, name: &str) -> CString {
        value(&self.0.join(name))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn value(path: &Path) -> CString {
    CString::new(path.to_str().expect("a UTF-8 scratch path")).expect("a path holds no NUL")
}

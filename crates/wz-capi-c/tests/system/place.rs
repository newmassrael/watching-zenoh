// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where a node of a test listens when no other test of the host may reach it: a socket in a
//! directory of its own, whose name nothing but the test hands on.

use std::path::PathBuf;

use tempfile::TempDir;

/// Where a node listens: a socket in a directory of its own.
pub(crate) struct Place {
    dir: TempDir,
}

impl Place {
    pub(crate) fn new() -> Self {
        let dir = tempfile::tempdir().expect("a directory for a socket");
        Self { dir }
    }

    pub(crate) fn socket(&self) -> PathBuf {
        self.dir.path().join("listener")
    }

    pub(crate) fn locator(&self) -> String {
        format!("unixsock-stream/{}", self.socket().display())
    }
}

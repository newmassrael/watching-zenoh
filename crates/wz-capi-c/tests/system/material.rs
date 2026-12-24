// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The certificates, keys and roots a `tls/` or `quic/` link reads, as files a config names.

use std::io::Write as _;
use std::path::Path;

use tempfile::NamedTempFile;

/// A file holding `text`, gone with what this returns.
fn file_of(text: &str) -> NamedTempFile {
    let mut file = NamedTempFile::new().expect("a temp file");
    file.write_all(text.as_bytes()).expect("write");
    file
}

/// `path` as the JSON5 string a config value is.
fn quoted(path: &Path) -> String {
    format!("{:?}", path.to_str().expect("a UTF-8 path"))
}

/// What a listener presents: a certificate of its own, and its key.
pub(crate) struct Identity {
    cert: NamedTempFile,
    key: NamedTempFile,
}

impl Identity {
    /// The identity of `pems`, a certificate and its key.
    pub(crate) fn of((cert, key): (String, String)) -> Self {
        Self {
            cert: file_of(&cert),
            key: file_of(&key),
        }
    }

    /// The entries of a peer that presents it.
    pub(crate) fn presented(&self) -> [(&'static str, String); 2] {
        [
            (
                "transport/link/tls/listen_certificate",
                quoted(self.cert.path()),
            ),
            (
                "transport/link/tls/listen_private_key",
                quoted(self.key.path()),
            ),
        ]
    }

    /// The entry of a client that trusts it alone.
    pub(crate) fn trusted(&self) -> [(&'static str, String); 1] {
        rooted_in(self.cert.path())
    }
}

/// The entry of a client whose roots are the file at `path`.
pub(crate) fn rooted_in(path: &Path) -> [(&'static str, String); 1] {
    [("transport/link/tls/root_ca_certificate", quoted(path))]
}

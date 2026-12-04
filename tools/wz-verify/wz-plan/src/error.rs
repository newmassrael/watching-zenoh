// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The errors the Python modules raise, each kept apart: a caller that catches one of them and
//! lets another through (`lane_digest.main`, `gate_ledger.LaneDigest`) does the same here.

use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// `git_tree.GitError`
    Git(String),
    /// `lane_digest.DigestError`
    Digest(String),
    /// `lane_graph.GraphError`
    Graph(String),
    /// `gate_ledger.LedgerError`
    Ledger(String),
    /// Any other exception the Python lets through as a traceback (exit 1): its type and text.
    Uncaught(String),
}

impl Error {
    pub fn message(&self) -> &str {
        match self {
            Error::Git(m)
            | Error::Digest(m)
            | Error::Graph(m)
            | Error::Ledger(m)
            | Error::Uncaught(m) => m,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for Error {}

/// What the reader of a tree refuses is what `git_tree` raises: a git command that failed.
impl From<wz_corpus::Error> for Error {
    fn from(e: wz_corpus::Error) -> Self {
        Error::Git(e.to_string())
    }
}

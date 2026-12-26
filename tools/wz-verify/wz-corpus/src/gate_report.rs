// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a gate prints, and its exit code.

use crate::argparse::Exit;

/// What a gate prints, and its exit code.
#[derive(Debug, Default)]
pub struct Report {
    pub stdout: String,
    pub stderr: String,
    /// The exit code, as the script's `sys.exit` gives it: 0 passes, 1 fails, 2 is a usage
    /// error, and a gate may give others.
    pub code: u8,
}

impl Report {
    pub fn out(&mut self, line: impl AsRef<str>) {
        self.stdout.push_str(line.as_ref());
        self.stdout.push('\n');
    }

    pub fn err(&mut self, line: impl AsRef<str>) {
        self.stderr.push_str(line.as_ref());
        self.stderr.push('\n');
    }

    /// A gate that could not judge: `message` on stderr, exit 1.
    pub fn refused(message: impl AsRef<str>) -> Report {
        let mut report = Report {
            code: 1,
            ..Report::default()
        };
        report.err(message);
        report
    }

    /// Prints it; its exit code.
    pub fn emit(&self) -> u8 {
        use std::io::Write as _;
        // A closed pipe on either stream ends the printing, not the verdict.
        let _ = std::io::stdout().lock().write_all(self.stdout.as_bytes());
        let _ = std::io::stderr().lock().write_all(self.stderr.as_bytes());
        self.code
    }
}

impl From<Exit> for Report {
    fn from(exit: Exit) -> Report {
        Report {
            stdout: exit.stdout,
            stderr: exit.stderr,
            code: exit.code,
        }
    }
}

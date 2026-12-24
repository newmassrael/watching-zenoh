// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The example programs of the pinned zenoh a session of this library meets, which
//! `scripts/build-zenohd.sh` builds beside zenohd, and what one writes as it writes it.

use std::io::{BufRead as _, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use wz_host_test_support::stall::until;

use crate::session::{HOUR_MS, PATIENT};

/// The example `name`, handed `args`, whose standard output is the caller's to read
/// ([`Said::by`]). It scouts nothing, and is held to the bounds of the sessions it meets.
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
        .stdout(Stdio::piped());
    command
}

/// What a program writes, line by line.
pub(crate) struct Said {
    lines: Receiver<String>,
    so_far: Vec<String>,
}

impl Said {
    /// What `child`, started from an [`example`], writes from here on.
    pub(crate) fn by(child: &mut Child) -> Self {
        let out = child.stdout.take().expect("the output is the test's");
        let (tell, lines) = channel();
        // The thread ends with the output, which ends with the program.
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines() {
                let line = line.expect("what the program wrote is text");
                if tell.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            lines,
            so_far: Vec::new(),
        }
    }

    /// Returns once the program wrote a line that holds `words`. One that ended without it fails the
    /// test with what it wrote.
    #[track_caller]
    pub(crate) fn until_said(&mut self, words: &str) {
        until(format_args!("the line {words:?}"), || loop {
            match self.lines.try_recv() {
                Ok(line) => {
                    let said = line.contains(words);
                    self.so_far.push(line);
                    if said {
                        return true;
                    }
                }
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => {
                    panic!("ended without {words:?}:\n{}", self.so_far.join("\n"))
                }
            }
        });
    }

    /// The lines the program wrote after the last one waited for, once it has ended.
    // A test of a program it ends itself reads no last lines.
    #[allow(dead_code)]
    #[track_caller]
    pub(crate) fn to_its_end(&mut self) -> Vec<String> {
        let mut last = Vec::new();
        until("the program's end", || loop {
            match self.lines.try_recv() {
                Ok(line) => last.push(line),
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => return true,
            }
        });
        last
    }
}

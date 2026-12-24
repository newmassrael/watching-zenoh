// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-home-path --term <home> --range <base>..<tip>`: [`wz_home_path::judge`] over the commits a
//! push publishes, in the repository git finds from here. Exit 0 no commit adds a line naming the
//! home, 1 one does or the range could not be read, 2 usage.

use std::io::Write;
use std::process::{Command, ExitCode, Stdio};

use wz_home_path::{judge, Raised};

const USAGE: &str = "usage: wz-home-path --term <home> --range <base>..<tip> | sources";

/// The digest of the sources this was built from, which `scripts/wz-verify.sh` gives its build and
/// asks of a binary before it keeps or runs it.
const SOURCES: Option<&str> = option_env!("WZ_VERIFY_SOURCES");

fn git(args: &[&str]) -> Result<Vec<u8>, Raised> {
    let done = Command::new("git")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Raised {
            kind: "OSError",
            message: format!("git cannot be started: {e}"),
        })?;
    if !done.status.success() {
        return Err(Raised::runtime(format!(
            "git {} failed ({}): {}",
            args.join(" "),
            done.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&done.stderr).trim()
        )));
    }
    Ok(done.stdout)
}

/// The home directory and the range of `args`, or None where they are not the two.
fn read(args: &[String]) -> Option<(&str, &str)> {
    let (mut term, mut range) = (None, None);
    for pair in args.chunks(2) {
        match pair {
            [flag, value] if flag == "--term" => term = Some(value.as_str()),
            [flag, value] if flag == "--range" => range = Some(value.as_str()),
            _ => return None,
        }
    }
    Some((
        term.filter(|t| !t.is_empty())?,
        range.filter(|r| !r.is_empty())?,
    ))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["sources"] {
        println!("{}", SOURCES.unwrap_or("unknown"));
        return ExitCode::SUCCESS;
    }
    let Some((term, range)) = read(&args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match judge(&git, term, range) {
        Ok(verdict) => {
            // A closed pipe on either stream ends the printing, not the verdict.
            let _ = std::io::stdout()
                .lock()
                .write_all(verdict.stdout.as_bytes());
            let _ = std::io::stderr()
                .lock()
                .write_all(verdict.stderr.as_bytes());
            ExitCode::from(verdict.code)
        }
        Err(raised) => {
            eprintln!("home-path-range FAIL: {}: {}", raised.kind, raised.message);
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::read;

    fn words(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn home_path_args_are_the_term_and_the_range() {
        let both = words(&["--range", "a..b", "--term", "/home/x"]);
        assert_eq!(read(&both), Some(("/home/x", "a..b")));
        for refused in [
            &[][..],
            &["--term", "/home/x"],
            &["--term", "", "--range", "a..b"],
            &["--term", "/home/x", "--range"],
            &["--term", "/home/x", "--range", "a..b", "--repo", "r"],
        ] {
            assert_eq!(read(&words(refused)), None, "{refused:?}");
        }
    }
}

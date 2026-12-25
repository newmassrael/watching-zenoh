// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a long test over a whole tree finds, written where the test harness does not hold it, and
//! a run of such a test given a limit.
//!
//! libtest holds what `print!`, `eprint!` and a panic's message say until the whole run ends,
//! and prints none of it when the run is stopped first: one test that never ends would take every
//! other test's finding with it. A finding is written straight to the process's standard error
//! ([`finding`]) before the test fails, and a run that may not end is given a limit ([`within`]),
//! past which it is a finding too.

use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::own_time::{pace, OwnTime};

/// `line` and a newline in one write to the process's standard error, past libtest's capture.
pub fn note(line: &str) {
    std::io::stderr()
        .lock()
        .write_all(format!("{line}\n").as_bytes())
        .expect("a hold's line written to the standard error");
}

/// What `tool`'s hold finds of `subject`: one write of `<tool> hold FAIL <subject>: <text>`, a
/// text of several lines included ([`note`]).
pub fn finding(tool: &str, subject: &str, text: &str) {
    note(&format!("{tool} hold FAIL {subject}: {text}"));
}

/// [`finding`], then the test fails with it.
pub fn failed(tool: &str, subject: &str, text: &str) -> ! {
    finding(tool, subject, text);
    panic!("{subject}: {text}")
}

/// How often a run said it got further ([`got_further`]).
static FURTHER: AtomicU64 = AtomicU64::new(0);

/// Say that a run given a limit ([`within`]) got further: a run of many parts says so after each.
/// How long all of them take is the machine's (how many it runs at once), and no limit of theirs
/// tells a run that works from one that is stuck; that one of them ends does.
pub fn got_further() {
    FURTHER.fetch_add(1, Ordering::Relaxed);
}

/// `run` on a thread of its own, given `limit` of this process's own time ([`OwnTime`]) in which
/// it says no more that it got further ([`got_further`]): what it returned and the time that
/// passed, or that time when it is still going. A run past its limit is left running, since nothing can
/// stop it from outside; the process ends it when the test run ends. A panic of `run` is the
/// caller's.
pub fn within<T: Send + 'static>(
    limit: Duration,
    run: impl FnOnce() -> T + Send + 'static,
) -> Result<(T, Duration), Duration> {
    let started = Instant::now();
    let (sent, got) = mpsc::channel();
    let runs = crate::trace::carried();
    let worker = std::thread::spawn(move || {
        // Nobody receives it once the caller has stopped waiting, and then it is moot.
        let _ = sent.send(runs.over(run));
    });
    let clock = || {
        (
            FURTHER.load(Ordering::Relaxed),
            OwnTime::of(std::process::id(), None),
        )
    };
    let (mut further, mut own) = clock();
    loop {
        match got.recv_timeout(pace(limit)) {
            Ok(done) => return Ok((done, started.elapsed())),
            Err(RecvTimeoutError::Timeout) if FURTHER.load(Ordering::Relaxed) != further => {
                (further, own) = clock();
            }
            Err(RecvTimeoutError::Timeout) if own.spent() > limit => return Err(started.elapsed()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => match worker.join() {
                Err(panicked) => std::panic::resume_unwind(panicked),
                Ok(()) => unreachable!("a run that ended sent what it returned"),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{finding, within};
    use std::io::BufRead as _;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    /// The variable that tells [`a_finding_written_and_the_run_held_open`] its parent started it.
    const HELD_OPEN: &str = "WZ_CORPUS_HOLD_FINDING_CHILD";

    /// The run of the test binary that writes a finding and then waits for its standard input to
    /// close, under libtest's capture: [`a_finding_reaches_stderr_while_its_run_goes_on`].
    #[test]
    #[ignore = "run by a_finding_reaches_stderr_while_its_run_goes_on, as a child"]
    fn a_finding_written_and_the_run_held_open() {
        use std::io::Read as _;
        // Run any other way (an `--include-ignored` run of every test), it has nothing to wait on.
        if std::env::var_os(HELD_OPEN).is_none() {
            return;
        }
        finding("wz-corpus", "probe", "a finding\nof two lines");
        let mut rest = Vec::new();
        std::io::stdin()
            .read_to_end(&mut rest)
            .expect("the parent's pipe");
    }

    #[test]
    fn a_finding_reaches_stderr_while_its_run_goes_on() {
        let exe = std::env::current_exe().expect("the test binary");
        let mut child = Command::new(exe)
            .args([
                "--ignored",
                "--exact",
                "hold::tests::a_finding_written_and_the_run_held_open",
            ])
            .env(HELD_OPEN, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the test binary as a child");
        let stderr = child.stderr.take().expect("the child's stderr");
        let (lines, got) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr).lines() {
                let Ok(line) = line else { break };
                if lines.send(line).is_err() {
                    break;
                }
            }
        });
        let first = got.recv_timeout(Duration::from_secs(60));
        let running = child.try_wait().expect("the child's state").is_none();
        let second = got.recv_timeout(Duration::from_secs(60));
        drop(child.stdin.take());
        let ended = child.wait().expect("the child's end");
        // Red when the finding is held by libtest's capture: the child writes it and waits, and
        // its run is still going on when the line must already be on its stderr.
        assert_eq!(
            (first.as_deref(), second.as_deref(), running),
            (
                Ok("wz-corpus hold FAIL probe: a finding"),
                Ok("of two lines"),
                true
            )
        );
        assert!(ended.success(), "{ended}");
    }

    #[test]
    fn a_run_within_its_limit_returns_and_one_past_it_is_given_up() {
        let quick = within(Duration::from_secs(60), || 7);
        // Red when a run that ends in time is not handed back, or one past its limit holds the
        // caller until it ends.
        assert!(matches!(quick, Ok((7, took)) if took < Duration::from_secs(60)));
        // It ends when the test does: the sender is dropped then, and not before.
        let (ends, held) = std::sync::mpsc::channel::<()>();
        let slow = within(Duration::from_millis(200), move || {
            let _ = held.recv();
        });
        assert!(
            matches!(slow, Err(took) if took >= Duration::from_millis(200)),
            "{slow:?}"
        );
        drop(ends);
        // Red when a run of many parts, none of which takes the limit, is given up for what all of
        // them take.
        let parts = within(Duration::from_millis(500), || {
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(30));
                super::got_further();
            }
        });
        assert!(
            matches!(parts, Ok(((), took)) if took >= Duration::from_millis(1500)),
            "{parts:?}"
        );
        // Red when a run's panic is read as a run past its limit or as one that returned.
        let panicked = std::panic::catch_unwind(|| {
            within(Duration::from_secs(60), || -> u8 {
                panic!("the run's own")
            })
        });
        let message = panicked
            .expect_err("the run's panic is the caller's")
            .downcast::<&str>()
            .map(|text| *text)
            .unwrap_or_default();
        assert_eq!(message, "the run's own");
    }
}

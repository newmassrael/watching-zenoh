// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Each cell of the table of `src/task.rs`, by a task the kernel has in that state: one that lives,
//! one that hides itself, one that ended and that nobody waited for, a process whose first thread
//! ended, and one its parent let go of. One that gave its memory up and has not ended is no state a
//! test can hold a task in; the kernel tells of its files what it tells of one that ended, and
//! `a_task_without_a_program_is_ending` holds that it is known.

use std::fs::File;
use std::io::{self, Read, Write};
use std::net::UdpSocket;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::process::{Child, Command, Stdio};

use judged::Task;
use wz_host_test_support::stall::until;

#[path = "../../../src/task.rs"]
mod judged;

/// `c/probe.c` on a subject that answers what it is sent.
struct Probe(Child);

impl Probe {
    fn on(subject: &str) -> Probe {
        let child = Command::new(concat!(env!("OUT_DIR"), "/probe"))
            .arg(subject)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the probe runs");
        let mut probe = Probe(child);
        probe.answer();
        probe
    }

    fn process(&self) -> i32 {
        self.0.id() as i32
    }

    /// Has it run, and answer.
    fn answer(&mut self) {
        let octet = &mut [7u8];
        let stdin = self.0.stdin.as_mut().expect("a pipe");
        stdin.write_all(octet).expect("the probe reads");
        let stdout = self.0.stdout.as_mut().expect("a pipe");
        stdout.read_exact(octet).expect("the probe answers");
    }

    /// Ends it, and leaves how it ended to be asked for.
    fn end(&mut self) {
        self.0.kill().expect("a signal to a child");
        // SAFETY: what is told of the child is written to this function's own place, for which zero
        // is a value.
        let answer = unsafe {
            let mut how: libc::siginfo_t = std::mem::zeroed();
            let options = libc::WEXITED | libc::WNOWAIT;
            libc::waitid(libc::P_PID, self.0.id(), &mut how, options)
        };
        assert_eq!(answer, 0, "{}", io::Error::last_os_error());
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        // One that was let go of already is none to end.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The task of a process whose number no other can be given while the file is open.
fn held(process: i32) -> (File, Task) {
    let directory = File::open(format!("/proc/{process}")).expect("the process is there");
    let task = Task::at(format!("/proc/self/fd/{}", directory.as_raw_fd()));
    (directory, task)
}

/// This thread.
fn own() -> Task {
    // SAFETY: no argument.
    Task::thread(std::process::id() as i32, unsafe { libc::gettid() })
}

/// What the read says of a file that a task that lives keeps from this process.
fn refused<T: std::fmt::Debug>(read: io::Result<Option<T>>) -> String {
    read.expect_err("the task lives and hides itself")
        .to_string()
}

/// Turned red by a file of a task that lives read as one of a task that is ending.
#[test]
fn a_task_that_lives_shows_every_file() {
    let own = own();
    let stat = own.stat().expect("read").expect("it lives");
    assert!(!stat.is_ending() && !stat.has_ended());
    assert!(stat.began > 0 && stat.threads > 0);
    assert!(own.runs().expect("read").expect("it lives") > 0);
    assert_eq!(own.waits().expect("read"), Some(true), "in the read itself");
    let program = std::env::current_exe().expect("its path");
    let name = program
        .file_name()
        .and_then(|name| name.to_str())
        .expect("text");
    assert_eq!(own.program().expect("read").as_ref(), Some(&program));
    assert_eq!(own.loads(name).expect("read"), Some(true));
    assert_eq!(
        own.loads("a library of no program").expect("read"),
        Some(false)
    );

    let threads = Task::process(std::process::id() as i32).threads();
    // SAFETY: no argument.
    let tid = unsafe { libc::gettid() };
    assert!(threads.expect("read").expect("it lives").contains(&tid));
}

/// Turned red by a descriptor's inode read wrong, or one that is no socket's among them.
#[test]
fn a_task_that_lives_shows_its_sockets() {
    let inode_of = |fd: OwnedFd| File::from(fd).metadata().expect("its inode").ino();
    let held = UdpSocket::bind("127.0.0.1:0").expect("a socket");
    let socket = inode_of(held.try_clone().expect("another of it").into());
    let mut ends = [0; 2];
    // SAFETY: two descriptors are written to this function's own place.
    assert_eq!(
        unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) },
        0
    );
    // SAFETY: each is a descriptor of this function alone.
    let ends = ends.map(|end| unsafe { OwnedFd::from_raw_fd(end) });
    let pipe = inode_of(ends[0].try_clone().expect("another of it"));
    let sockets = own().sockets().expect("read").expect("it lives");
    assert!(sockets.contains(&socket));
    assert!(!sockets.contains(&pipe));
}

#[test]
fn a_task_that_lives_shows_its_children() {
    let probe = Probe::on("answers");
    let children = own().children().expect("read").expect("it lives");
    assert!(children.contains(&probe.process()));
    let of_the_probe = Task::thread(probe.process(), probe.process()).children();
    assert_eq!(of_the_probe.expect("read"), Some(Vec::new()));
}

/// Turned red by a refusal of a task that lives read as one of a task that is ending, or one that
/// does not say which file was refused.
#[test]
fn a_task_that_hides_itself_is_an_error() {
    let probe = Probe::on("hides");
    let task = Task::thread(probe.process(), probe.process());
    let stat = task.stat().expect("read").expect("it lives");
    assert!(!stat.is_ending() && !stat.has_ended());
    assert!(task.runs().expect("read").is_some());
    assert_eq!(task.children().expect("read"), Some(Vec::new()));
    let threads = Task::process(probe.process()).threads();
    assert_eq!(threads.expect("read"), Some(vec![probe.process()]));

    for (file, why) in [
        ("syscall", refused(task.waits())),
        ("fd", refused(task.sockets())),
        ("maps", refused(task.loads("libc"))),
        ("exe", refused(task.program())),
    ] {
        let said = format!("/{file}, of a process that lives: ");
        assert!(why.contains(&said), "{file}: {why}");
        assert!(why.contains("Permission denied"), "{file}: {why}");
    }
}

/// Turned red by a refusal, or an empty file, of a task that has ended read as an error.
#[test]
fn a_task_that_ended_is_ending() {
    let mut probe = Probe::on("answers");
    probe.end();
    let task = Task::thread(probe.process(), probe.process());
    let stat = task.stat().expect("read").expect("nobody waited for it");
    assert!(stat.has_ended() && stat.is_ending());
    assert_eq!(stat.threads, 1);
    assert!(task.runs().expect("read").is_some());
    assert_eq!(task.children().expect("read"), Some(Vec::new()));
    let threads = Task::process(probe.process()).threads();
    assert_eq!(threads.expect("read"), Some(vec![probe.process()]));

    assert_eq!(task.waits().expect("ending"), None);
    assert_eq!(task.sockets().expect("ending"), None);
    assert_eq!(task.loads("libc").expect("ending"), None);
    assert_eq!(task.program().expect("ending"), None);
}

/// Turned red by a process taken for one that has ended by its first thread, or a thread of it that
/// lives by the first one's end.
#[test]
fn a_process_lives_by_any_of_its_threads() {
    let probe = Probe::on("first-thread-ends");
    let process = probe.process();
    let first = Task::thread(process, process);
    until("the first thread's end", || {
        let stat = first.stat().expect("read").expect("the process lives");
        stat.has_ended()
    });
    assert_eq!(first.waits().expect("ending"), None);
    assert_eq!(first.sockets().expect("ending"), None);
    assert_eq!(first.loads("libc").expect("ending"), None);
    assert_eq!(first.program().expect("ending"), None);

    let threads = Task::process(process).threads().expect("read");
    let threads = threads.expect("the process lives");
    assert_eq!(threads.len(), 2);
    assert!(threads.contains(&process));
    let other = threads.into_iter().find(|&tid| tid != process);
    let other = Task::thread(process, other.expect("another"));
    let stat = other.stat().expect("read").expect("it lives");
    assert!(!stat.is_ending());
    assert_eq!(stat.threads, 2);
    assert!(other.waits().expect("read").is_some());
    assert!(other.sockets().expect("read").is_some());
    assert_eq!(other.loads("libc").expect("read"), Some(true));
    assert!(other.program().expect("read").is_some());
}

/// Turned red by a task its parent let go of read as an error. Its number is no other's meanwhile:
/// it is asked for by its directory, opened before.
#[test]
fn a_task_let_go_of_is_ending() {
    let mut probe = Probe::on("answers");
    let (_directory, task) = held(probe.process());
    assert!(task.stat().expect("read").is_some());
    probe.end();
    assert!(task
        .stat()
        .expect("read")
        .is_some_and(|stat| stat.has_ended()));
    probe.0.wait().expect("its status");
    assert_eq!(task.stat().expect("let go of"), None);
    assert_eq!(task.runs().expect("let go of"), None);
    assert_eq!(task.children().expect("let go of"), None);
    assert_eq!(task.threads().expect("let go of"), None);
    assert_eq!(task.waits().expect("let go of"), None);
    assert_eq!(task.sockets().expect("let go of"), None);
    assert_eq!(task.loads("libc").expect("let go of"), None);
    assert_eq!(task.program().expect("let go of"), None);
}

/// Turned red by a refusal judged by what the task was before it.
#[test]
fn a_task_that_ends_during_a_read_is_ending() {
    let mut probe = Probe::on("answers");
    let task = Task::process(probe.process());
    let mut reads = 0;
    let read = task.read("fd", |_| -> io::Result<Option<()>> {
        reads += 1;
        // The first read fails while the task lives, and the task ends before it is asked about.
        if reads == 2 {
            probe.end();
        }
        Err(io::Error::from_raw_os_error(libc::EACCES))
    });
    assert_eq!(read.expect("ending"), None);
    assert_eq!(reads, 2);
}

/// Turned red by a refusal of a task that ran since taken for one that lasts: it may have been taking
/// another program then.
#[test]
fn a_task_that_ran_during_a_read_is_read_again() {
    let mut probe = Probe::on("answers");
    let task = Task::process(probe.process());
    let mut reads = 0;
    let read = task.read("fd", |_| {
        reads += 1;
        if reads == 3 {
            return Ok(Some("shown"));
        }
        probe.answer();
        Err(io::Error::from_raw_os_error(libc::EACCES))
    });
    assert_eq!(read.expect("read"), Some("shown"));
    assert_eq!(reads, 3);
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The driver over a stand-in session: a socket pair whose near end the session hands as its one
//! entry, read by each step as a pass reads its link, with the time each step hands.

use std::os::fd::RawFd;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_runtime_coop::session_drive::{HandedWait, HandsWaits, LinkWait, WaitOn};

use super::{drive, DriveEnded};

/// Two connected stream sockets: the near end the session reads, the far end the test writes.
fn pair() -> [RawFd; 2] {
    let mut ends = [0 as RawFd; 2];
    // SAFETY: a live array of two descriptors, which the call writes.
    let made = unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, ends.as_mut_ptr()) };
    assert_eq!(made, 0, "the host makes a socket pair");
    ends
}

/// Write one byte to `fd`.
fn send(fd: RawFd) {
    // SAFETY: a live byte on an open descriptor.
    let sent = unsafe { libc::write(fd, [7u8].as_ptr().cast(), 1) };
    assert_eq!(sent, 1);
}

/// A session that hands its driver the near end of a pair and a time, and reads the near end at
/// each step.
struct StandIn {
    near: RawFd,
    /// The far end the test writes; made again when the step swaps the near end's socket.
    far: Mutex<RawFd>,
    /// The time each step hands.
    ms: u32,
    /// The step at which the near end's number is given a new socket, `0` for none.
    swap_at: usize,
    steps: AtomicUsize,
    read: AtomicUsize,
    ended: AtomicBool,
}

impl StandIn {
    fn new(ms: u32, swap_at: usize) -> Arc<Self> {
        let [near, far] = pair();
        Arc::new(Self {
            near,
            far: Mutex::new(far),
            ms,
            swap_at,
            steps: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            ended: AtomicBool::new(false),
        })
    }

    fn far(&self) -> RawFd {
        *self.far.lock().expect("the far end")
    }

    /// The near end's number given the near end of a new pair, as a link's socket closed and made
    /// again within a step comes back under the number it had.
    fn swap(&self) {
        let [near, far] = pair();
        // SAFETY: open descriptors; `dup2` closes the old socket under `self.near` first.
        assert_eq!(unsafe { libc::dup2(near, self.near) }, self.near);
        // SAFETY: the new pair's near end, now held under `self.near` as well, closed once.
        unsafe { libc::close(near) };
        let mut held = self.far.lock().expect("the far end");
        // SAFETY: the old far end, closed once.
        unsafe { libc::close(*held) };
        *held = far;
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        // SAFETY: the stand-in's own descriptors, each closed once.
        unsafe {
            libc::close(self.near);
            libc::close(*self.far.get_mut().expect("the far end"));
        }
    }
}

impl HandsWaits for StandIn {
    fn step_handing(&self, hand: &mut HandedWait) -> bool {
        hand.clear();
        let step = self.steps.fetch_add(1, Ordering::SeqCst) + 1;
        if self.ended.load(Ordering::SeqCst) {
            return false;
        }
        let mut buf = [0u8; 16];
        // SAFETY: a live buffer of its length, on an open descriptor, never waiting.
        let got = unsafe {
            libc::recv(
                self.near,
                buf.as_mut_ptr().cast(),
                buf.len(),
                libc::MSG_DONTWAIT,
            )
        };
        // The swap is made before the read is told, so a test that waits for the read writes to
        // the far end the swap made.
        if step == self.swap_at {
            self.swap();
        }
        if let Ok(got) = usize::try_from(got) {
            self.read.fetch_add(got, Ordering::SeqCst);
        }
        let near = usize::try_from(self.near).expect("a descriptor");
        hand.on.push(LinkWait::input(WaitOn::Socket(near)));
        hand.ms = self.ms;
        true
    }
}

/// A runtime of one thread, its reactor and its timers on.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
}

/// Wait up to five seconds for `done`, on the test's thread.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < Duration::from_secs(5), "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Run `session`'s driver on a thread of its own and return it with its end.
fn driven(session: Arc<StandIn>) -> std::thread::JoinHandle<DriveEnded> {
    std::thread::spawn(move || runtime().block_on(drive(session)))
}

/// The driver steps the session once a handed entry has input, and not while it has none. The
/// CONTROL is the quiet half second before the write, in which no step is made past the first.
/// Turned red by a driver that waits on no entry (the write is never read), or that steps again
/// with nothing ready and no time come.
#[test]
fn the_driver_steps_the_session_when_a_handed_entry_has_input() {
    let session = StandIn::new(60_000, 0);
    let driver = driven(session.clone());
    until("the first step", || {
        session.steps.load(Ordering::SeqCst) >= 1
    });
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        session.steps.load(Ordering::SeqCst),
        1,
        "CONTROL: a quiet entry and a far time make no step"
    );
    send(session.far());
    until("the input to be read by a step", || {
        session.read.load(Ordering::SeqCst) == 1
    });
    session.ended.store(true, Ordering::SeqCst);
    send(session.far());
    let ended = driver.join().expect("the driver's thread");
    assert!(matches!(ended, DriveEnded::Session), "{ended:?}");
}

/// The driver steps the session again at the time it handed, with no input. The CONTROL is the
/// count after a quarter second, well short of what a driver that steps with no wait would make.
/// Turned red by a driver that never wakes for the time, or that does not wait for it.
#[test]
fn the_driver_steps_the_session_again_at_the_handed_time() {
    let session = StandIn::new(20, 0);
    let driver = driven(session.clone());
    until("five steps by the handed time", || {
        session.steps.load(Ordering::SeqCst) >= 5
    });
    std::thread::sleep(Duration::from_millis(250));
    let steps = session.steps.load(Ordering::SeqCst);
    assert!(
        steps < 100,
        "CONTROL: the time is waited for: {steps} steps"
    );
    session.ended.store(true, Ordering::SeqCst);
    let ended = driver.join().expect("the driver's thread");
    assert!(matches!(ended, DriveEnded::Session), "{ended:?}");
}

/// A step that hands no time is made again at once, and a step that answers the driver ends
/// returns the drive. Turned red by a driver that waits for an entry when no time was handed.
#[test]
fn a_step_that_hands_no_time_is_made_again_at_once() {
    let session = StandIn::new(0, 0);
    let driver = driven(session.clone());
    until("fifty steps with no wait", || {
        session.steps.load(Ordering::SeqCst) >= 50
    });
    session.ended.store(true, Ordering::SeqCst);
    let ended = driver.join().expect("the driver's thread");
    assert!(matches!(ended, DriveEnded::Session), "{ended:?}");
}

/// A descriptor closed and made again within a step under the number it had is waited on: input
/// on the new socket has the session stepped. The CONTROL is the input read on the first socket
/// before the swap. Turned red by a driver that holds an entry once by its number and never again.
#[test]
fn a_socket_made_again_under_its_number_within_a_step_is_waited_on() {
    let session = StandIn::new(60_000, 2);
    let driver = driven(session.clone());
    until("the first step", || {
        session.steps.load(Ordering::SeqCst) >= 1
    });
    send(session.far());
    until("CONTROL: the first socket's input", || {
        session.read.load(Ordering::SeqCst) == 1
    });
    assert!(
        session.steps.load(Ordering::SeqCst) >= 2,
        "the swap was made"
    );
    send(session.far());
    until("the new socket's input", || {
        session.read.load(Ordering::SeqCst) == 2
    });
    session.ended.store(true, Ordering::SeqCst);
    send(session.far());
    let ended = driver.join().expect("the driver's thread");
    assert!(matches!(ended, DriveEnded::Session), "{ended:?}");
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cooperative engine's form C driver over tokio (docs/design/tokio-engine-exit.md 2.5 and
//! 2.6): [`drive`] steps a session on a task of the program's tokio runtime, in place of the
//! engine's read task, and waits between two steps in tokio's reactor.
//!
//! Each step is one read of the session that waits for nothing and hands the wait it would have
//! made ([`HandsWaits`]): the entries (a link's descriptor, the session's wake) and the most time
//! the session may go unstepped. The driver holds the entries in one readiness set of the host's
//! kernel (`wz_runtime_posix::net::KernelSet`), which keeps each descriptor's readiness level, and
//! waits on that set's one descriptor through tokio (`AsyncFd`). Before each wait it looks at the
//! set for no time, so input an edge-triggered reactor would not report again (it came before its
//! entry was held, or a step left it unread) has the session stepped at once.
//!
//! The driver wakes nothing: an API call that must end its wait wakes the session's wake, which is
//! one of the entries.

#![cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]

use std::future::{poll_fn, Future};
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use tokio::io::unix::AsyncFd;
use tokio::io::Interest;
use wz_runtime_coop::session_drive::{HandedWait, HandsWaits, LinkWait, ReadySet, WaitOn};
use wz_runtime_posix::net::KernelSet;

/// Why [`drive`] returned.
#[derive(Debug)]
pub enum DriveEnded {
    /// The session's step answered that its driver ends: the session closed, or a stop disarmed
    /// the driver.
    Session,
    /// The host made no readiness set, or tokio's reactor refused or lost it.
    Reactor(io::Error),
}

/// Step `session` until its step answers that the driver ends, waiting between two steps for the
/// first of a handed entry's readiness and the handed time. A step that hands no time is made
/// again at once, after the task yields; an entry the host's set cannot hold (a link of the
/// program's own transport) bounds the wait at a millisecond, as the engine's own wait bounds it.
/// The runtime is the caller's, with its I/O and time drivers enabled.
pub async fn drive<S: HandsWaits>(session: S) -> DriveEnded {
    let mut holds = match Holds::made() {
        Ok(holds) => holds,
        Err(refused) => return DriveEnded::Reactor(refused),
    };
    let mut hand = HandedWait::new();
    loop {
        if !session.step_handing(&mut hand) {
            return DriveEnded::Session;
        }
        let all_held = holds.hold(&hand.on);
        if hand.ms == 0 || holds.any_ready() {
            tokio::task::yield_now().await;
            continue;
        }
        let ms = if all_held { hand.ms } else { hand.ms.min(1) };
        if let Err(lost) = holds.ready_or(ms).await {
            return DriveEnded::Reactor(lost);
        }
    }
}

/// The host's set, named to tokio by its one descriptor.
struct HeldSet(KernelSet);

impl AsRawFd for HeldSet {
    fn as_raw_fd(&self) -> RawFd {
        self.0.descriptor()
    }
}

/// The entries the driver holds in the host's set, as the last step handed them.
struct Holds {
    set: AsyncFd<HeldSet>,
    held: Vec<WaitOn>,
}

impl Holds {
    /// An empty set, registered with the runtime's reactor.
    fn made() -> io::Result<Self> {
        let set = KernelSet::made().ok_or_else(io::Error::last_os_error)?;
        // SAFETY: the set owns its descriptor, open until the set is dropped with the `AsyncFd`,
        // and names that one descriptor at every call (`HeldSet::as_raw_fd`).
        let set = unsafe { AsyncFd::register_with_interest(HeldSet(set), Interest::READABLE) }
            .map_err(|refused| refused.into_parts().1)?;
        Ok(Self {
            set,
            held: Vec::new(),
        })
    }

    /// Hold every entry of `on` and let go of each held before that `on` no longer names: whether
    /// the set holds them all. An entry held before is held again: a descriptor closed and made
    /// again between two steps under the same number left the set with its close.
    fn hold(&mut self, on: &[LinkWait]) -> bool {
        let set = &self.set.get_ref().0;
        for was in &self.held {
            if !on.iter().any(|wait| wait.on == *was) {
                set.let_go(*was);
            }
        }
        self.held.clear();
        let mut all = true;
        for wait in on {
            if set.hold(wait.on, 0, wait.room) {
                self.held.push(wait.on);
            } else {
                all = false;
            }
        }
        all
    }

    /// Whether an entry held is ready now, looked at for no time.
    fn any_ready(&self) -> bool {
        let mut keys = [0usize; 1];
        self.set.get_ref().0.wait(&mut keys, 0) > 0
    }

    /// Wait for the set to read ready or for `ms` milliseconds to pass, `u32::MAX` for no time;
    /// the readiness tokio cached is cleared, so the look after the next step is what tells it
    /// again.
    async fn ready_or(&self, ms: u32) -> io::Result<()> {
        let mut ready = pin!(self.set.readable());
        if ms == u32::MAX {
            ready.await?.clear_ready();
            return Ok(());
        }
        let mut sleep = pin!(tokio::time::sleep(Duration::from_millis(ms.into())));
        poll_fn(|cx| {
            if let Poll::Ready(woken) = ready.as_mut().poll(cx) {
                return Poll::Ready(woken.map(|mut guard| guard.clear_ready()));
            }
            sleep.as_mut().poll(cx).map(Ok)
        })
        .await
    }
}

#[cfg(test)]
mod tests;

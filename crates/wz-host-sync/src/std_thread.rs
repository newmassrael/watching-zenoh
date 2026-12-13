// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A thread of `std`'s, for a library with `std` whose thread is not one of the host's own
//! ([`crate::spawn_fn`]): named, as many as the host gives, and a panic of its body kept for its
//! join, as `std::thread::Builder` starts it. In a build with the model checker (`model`) a
//! thread started from a thread of a model's run is a thread of that run, so the model schedules it
//! and its join as every other thread of the run; from any other thread it is `std`'s alone.

use std::io;
use std::string::String;
use std::thread::{Builder, JoinHandle};

/// A thread [`spawn`] started, until it is joined. Dropped unjoined it is detached, as
/// `std`'s is.
pub struct StdThread {
    handle: JoinHandle<()>,
    /// Its place in the model's run it was started in; `None` for a thread of no run.
    #[cfg(feature = "model")]
    place: Option<usize>,
}

/// Run `body` on a thread of `std`'s named `name`: the thread, or the host's refusal of one.
pub fn spawn(name: String, body: impl FnOnce() + Send + 'static) -> io::Result<StdThread> {
    #[cfg(feature = "model")]
    let body = match crate::model::spawn_named(&name, body) {
        Ok(started) => {
            return started.map(|(handle, place)| StdThread {
                handle,
                place: Some(place),
            })
        }
        Err(body) => body,
    };
    let handle = Builder::new().name(name).spawn(body)?;
    Ok(StdThread {
        handle,
        #[cfg(feature = "model")]
        place: None,
    })
}

impl StdThread {
    /// Wait until the thread has ended: `Err` with what its body panicked with, if it did.
    pub fn join(self) -> std::thread::Result<()> {
        #[cfg(feature = "model")]
        if let Some(place) = self.place {
            crate::model::join_place(place);
        }
        self.handle.join()
    }

    /// Whether the thread's body has returned, without waiting for it.
    pub fn is_finished(&self) -> bool {
        #[cfg(feature = "model")]
        if let Some(place) = self.place {
            return crate::model::place_ended(place);
        }
        self.handle.is_finished()
    }
}

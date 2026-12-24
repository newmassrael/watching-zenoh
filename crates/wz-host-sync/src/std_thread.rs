// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A thread of `std`'s, for a library with `std` whose thread is not one of the host's own
//! ([`crate::spawn_fn`]): of a role ([`ThreadRole`]), as many as the host gives, and a panic of its
//! body kept for its join, as `std::thread::Builder` starts it. In a build with the model checker (`model`) a
//! thread started from a thread of a model's run is a thread of that run, so the model schedules it
//! and its join as every other thread of the run; from any other thread it is `std`'s alone.
//!
//! [`spawn`] names its thread where `thread-names` is on, as [`crate::spawn_as`] does. An engine
//! that names the threads it starts whatever is named, as zenoh's does, takes the name of each from
//! its role here: the builder of a thread ([`ThreadRole::builder`]), or the name a runtime's worker
//! asks for as it starts ([`ThreadRole::next_name`]). No other place names a thread of a library, so
//! one check reads every name a debugger shows of them (`scripts/lib/abi_register.py`).

use std::io;
use std::string::String;
use std::thread::{Builder, JoinHandle};

use crate::ThreadRole;

/// A thread [`spawn`] started, until it is joined. Dropped unjoined it is detached, as
/// `std`'s is.
pub struct StdThread {
    handle: JoinHandle<()>,
    /// Its place in the model's run it was started in; `None` for a thread of no run.
    #[cfg(feature = "model")]
    place: Option<usize>,
}

impl ThreadRole {
    /// The name of the role's next thread: the role and its number, as [`crate::spawn_as`] names
    /// one.
    pub fn next_name(&self) -> String {
        let name = self.name_of(self.next_number());
        name.iter()
            .take_while(|&&byte| byte != 0)
            .map(|&byte| char::from(byte))
            .collect()
    }

    /// The builder of the role's next thread, which has its name ([`Self::next_name`]).
    pub fn builder(&self) -> Builder {
        Builder::new().name(self.next_name())
    }

    /// Run `body` on the role's next thread, which has its name with or without `thread-names`, as
    /// [`Self::builder`]'s has: the thread, or the host's refusal of one. Started from a thread of a
    /// model's run it is one of the run's, which a thread of the builder's is not.
    pub fn spawn(&self, body: impl FnOnce() + Send + 'static) -> io::Result<StdThread> {
        start(self, true, body)
    }
}

/// Run `body` on a thread of `std`'s of `role`, named by it where `thread-names` is on: the thread,
/// or the host's refusal of one.
pub fn spawn(
    role: &'static ThreadRole,
    body: impl FnOnce() + Send + 'static,
) -> io::Result<StdThread> {
    start(role, cfg!(feature = "thread-names"), body)
}

/// [`spawn`], the thread named by its role in every build, as [`ThreadRole::builder`]'s is.
pub fn spawn_named(
    role: &'static ThreadRole,
    body: impl FnOnce() + Send + 'static,
) -> io::Result<StdThread> {
    start(role, true, body)
}

/// Run `body` on a thread of `role`, which has its name where `named`.
fn start(
    role: &ThreadRole,
    named: bool,
    body: impl FnOnce() + Send + 'static,
) -> io::Result<StdThread> {
    #[cfg(feature = "model")]
    let body = match crate::model::spawn_named(&role.next_name(), body) {
        Ok(started) => {
            return started.map(|(handle, place)| StdThread {
                handle,
                place: Some(place),
            })
        }
        Err(body) => body,
    };
    // Bound before the thread starts, so none of its timed waits takes or makes one; given back
    // as it ends, or here, with the body, where the system starts none.
    #[cfg(windows)]
    let body = {
        let lent =
            crate::host::Lent::bound().map_err(|code| io::Error::from_raw_os_error(code as i32))?;
        move || lent.run(body)
    };
    let builder = if named {
        role.builder()
    } else {
        Builder::new()
    };
    let handle = builder.spawn(body)?;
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

    /// Whether the calling thread is this one, which cannot wait for its own end.
    pub fn is_current(&self) -> bool {
        self.handle.thread().id() == std::thread::current().id()
    }

    /// Whether the thread's body has returned, without waiting for it.
    pub fn is_finished(&self) -> bool {
        #[cfg(feature = "model")]
        if let Some(place) = self.place {
            return crate::model::place_ended(place);
        }
        self.handle.is_finished()
    }

    /// Whether the calling thread is this one, which cannot wait for itself to end.
    pub fn is_current(&self) -> bool {
        self.handle.thread().id() == std::thread::current().id()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// The name `spawn`'s thread reads for itself.
    fn seen_on(role: &'static ThreadRole) -> Option<String> {
        let (tx, rx) = channel();
        let thread = spawn(role, move || {
            let _ = tx.send(std::thread::current().name().map(String::from));
        });
        let seen = rx.recv().expect("the thread answers");
        thread
            .expect("a host gives a thread")
            .join()
            .expect("joins");
        seen
    }

    /// A role names its threads by itself and a count, however each is started. Turned red by a
    /// builder or a name that keeps no count, shares none with the other, or holds the NULs the
    /// name is kept with.
    #[test]
    fn a_role_names_the_threads_of_std_it_is_asked_for_in_order() {
        static ROLE: ThreadRole = ThreadRole::new("zext-std");
        assert_eq!(ROLE.next_name(), "zext-std-00");
        let thread = ROLE
            .builder()
            .spawn(|| std::thread::current().name().map(String::from))
            .expect("a host gives a thread");
        assert_eq!(
            thread.join().expect("joins").as_deref(),
            Some("zext-std-01")
        );
        assert_eq!(ROLE.next_name(), "zext-std-02");
    }

    /// `spawn` names its thread in a build with `thread-names` alone. Turned red by a name given
    /// without it, or none given with it.
    #[test]
    fn a_thread_of_std_is_named_only_where_thread_names_is_on() {
        static ROLE: ThreadRole = ThreadRole::new("zext-spawned");
        let named = cfg!(feature = "thread-names").then(|| String::from("zext-spawned-00"));
        assert_eq!(seen_on(&ROLE), named);
    }

    /// `spawn_named` names its thread in every build, and a thread reads itself as the current one
    /// where its starter does not. Turned red by a name given under `thread-names` alone, or by an
    /// answer that is the same on every thread.
    #[test]
    fn a_thread_named_in_every_build_knows_itself_from_its_starter() {
        static ROLE: ThreadRole = ThreadRole::new("zext-always");
        let (lend, lent) = channel::<StdThread>();
        let (tell, told) = channel();
        let thread = spawn_named(&ROLE, move || {
            let itself = lent.recv().expect("its starter lends it itself");
            let name = std::thread::current().name().map(String::from);
            let _ = tell.send((name, itself.is_current()));
        })
        .expect("a host gives a thread");
        assert!(!thread.is_current(), "its starter is another thread");
        lend.send(thread).expect("the thread waits for it");
        assert_eq!(
            told.recv().expect("the thread answers"),
            (Some(String::from("zext-always-00")), true)
        );
    }

    /// A thread a role starts itself is named in every build, and is told from the thread that
    /// started it. Turned red by a name left to `thread-names`, or by a thread that takes another
    /// for itself.
    #[test]
    fn a_thread_its_role_starts_is_named_in_every_build_and_knows_itself() {
        static ROLE: ThreadRole = ThreadRole::new("zext-own");
        let (tx, rx) = channel();
        let (hand, handed) = channel::<StdThread>();
        let (tell, told) = channel();
        let thread = ROLE
            .spawn(move || {
                let _ = tx.send(std::thread::current().name().map(String::from));
                let own = handed.recv().expect("its own handle is handed to it");
                let _ = tell.send(own.is_current());
            })
            .expect("a host gives a thread");
        assert_eq!(
            rx.recv().expect("the thread answers").as_deref(),
            Some("zext-own-00")
        );
        assert!(!thread.is_current());
        hand.send(thread).expect("the thread waits for its handle");
        assert!(told.recv().expect("the thread answers"));
    }
}

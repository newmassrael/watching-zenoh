// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sends the router offloads, kept for a test to run: a chain of fragments is the one kind of
//! message it sends off its own threads.

/// A send the router offloaded and a test keeps.
type Offload = Box<dyn FnOnce() + Send>;

thread_local! {
    static KEPT_OFFLOADS: core::cell::RefCell<Option<Vec<Offload>>> =
        const { core::cell::RefCell::new(None) };
}

/// While it lives, the sends this thread offloads are kept for the test to run, in place of a
/// thread that runs each: what the router did before a send went, and after, is then decided by
/// the test and not by the scheduler.
pub(crate) struct KeptOffloads(());

impl KeptOffloads {
    pub(crate) fn begin() -> Self {
        KEPT_OFFLOADS.set(Some(Vec::new()));
        Self(())
    }

    /// `send` kept, or handed back where nothing keeps it.
    pub(crate) fn keep<F: FnOnce() + Send + 'static>(send: F) -> Option<F> {
        KEPT_OFFLOADS.with_borrow_mut(|kept| match kept {
            Some(kept) => {
                kept.push(Box::new(send));
                None
            }
            None => Some(send),
        })
    }

    /// Run what was kept, in the order it was offloaded: how many sends that was.
    pub(crate) fn run(&self) -> usize {
        let sends = KEPT_OFFLOADS
            .with_borrow_mut(|kept| kept.as_mut().map(std::mem::take).unwrap_or_default());
        let ran = sends.len();
        sends.into_iter().for_each(|send| send());
        ran
    }
}

impl Drop for KeptOffloads {
    fn drop(&mut self) {
        drop(KEPT_OFFLOADS.take());
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a declaration of the program's stands by on its session's engine, and the two ways its
//! holder lets go of it: retracted, by the holder's drop, or left to the session
//! ([`Declared::background`]). Every door that hands no handle back ends in [`leave`], so what is
//! declared in the background keeps nothing of its session that the session's end does not give
//! back.

use std::mem::ManuallyDrop;

use wz_capi_port::{EntityRow, SessionApi};

use crate::abi::Handle;
use crate::session::{Engine, EngineHold};

/// What names a declaration on its engine.
pub(crate) trait Row: Copy {
    /// Take the declaration back from `engine`.
    fn retract(self, engine: &Engine);
}

impl Row for EntityRow {
    fn retract(self, engine: &Engine) {
        // The engine waits for the callback to be let go of, as zenoh-c's undeclare does.
        let _ = SessionApi::undeclare_entity(engine, self);
    }
}

/// A watch of the session's transports and links, by the number its engine gave it.
#[cfg(any(
    feature = "transfer-endpoint",
    not(feature = "zenoh-c-no-unstable-api")
))]
#[derive(Clone, Copy)]
pub(crate) struct FaceWatch(pub(crate) u64);

#[cfg(any(
    feature = "transfer-endpoint",
    not(feature = "zenoh-c-no-unstable-api")
))]
impl Row for FaceWatch {
    fn retract(self, engine: &Engine) {
        SessionApi::unwatch_faces(engine, self.0);
    }
}

/// A declaration and the engine it stands on, held counted so that it can be retracted after the
/// session handle has been let go of. Dropping it retracts the declaration.
pub(crate) struct Declared<R: Row> {
    pub(crate) engine: EngineHold,
    pub(crate) row: R,
}

impl<R: Row> Declared<R> {
    /// Leave the declaration to its session, which ends it as it closes. The count of the engine is
    /// given back: one kept with no handle to give it back would keep the engine, the memory of its
    /// session and what the program lent the session for good.
    pub(crate) fn background(self) {
        let left = ManuallyDrop::new(self);
        // SAFETY: the holder is not dropped, so its count is moved out of it once; the row beside
        // it is plain data.
        drop(unsafe { std::ptr::read(&left.engine) });
    }
}

impl<R: Row> Drop for Declared<R> {
    fn drop(&mut self) {
        self.row.retract(&self.engine);
    }
}

/// The state behind an owned handle of something that may be left to its session.
pub(crate) trait Background {
    /// Let go of the state and leave what it declared to its session.
    fn background(self);
}

impl<R: Row> Background for Declared<R> {
    fn background(self) {
        Declared::background(self);
    }
}

/// Leave to its session what the owned value of `handle` holds, a leaked `Box<S>`; a gravestone's
/// null handle leaves nothing, so a door hands over what its owned twin wrote whatever that answered.
///
/// # Safety
/// `handle` is null or a live `Box<S>` no owned value is left to hold.
pub(crate) unsafe fn leave<S: Background>(handle: Handle) {
    if !handle.is_null() {
        // SAFETY: the caller's contract.
        let state = *unsafe { Box::from_raw(handle.cast::<S>()) };
        state.background();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    use super::*;

    /// A state that counts how it was let go of: left to its session, and its drop.
    struct Counted<'c> {
        left: &'c AtomicUsize,
        dropped: &'c AtomicUsize,
    }

    impl Background for Counted<'_> {
        fn background(self) {
            self.left.fetch_add(1, SeqCst);
        }
    }

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.dropped.fetch_add(1, SeqCst);
        }
    }

    /// What an owned value holds is left to its session once and its memory given back, and a
    /// gravestone leaves nothing. Turned red by a null handle read, or by a state left where it lies.
    #[test]
    fn an_owned_values_state_is_left_once_and_a_gravestone_leaves_nothing() {
        let (left, dropped) = (AtomicUsize::new(0), AtomicUsize::new(0));
        // SAFETY: a null handle.
        unsafe { leave::<Counted<'_>>(std::ptr::null_mut()) };
        assert_eq!((left.load(SeqCst), dropped.load(SeqCst)), (0, 0));
        let state = Box::new(Counted {
            left: &left,
            dropped: &dropped,
        });
        // SAFETY: a live box nothing else holds.
        unsafe { leave::<Counted<'_>>(Box::into_raw(state).cast()) };
        assert_eq!((left.load(SeqCst), dropped.load(SeqCst)), (1, 1));
    }

    /// A declaration retracts itself as its holder is dropped and does not where it is left to its
    /// session, and either gives its count of the engine back, so the engine goes with its session.
    /// Turned red by a count kept, or given back twice.
    #[cfg(all(
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step",
        feature = "peer"
    ))]
    #[test]
    fn a_declaration_left_to_its_session_retracts_nothing_and_keeps_no_engine() {
        use crate::session::{session_handle, z_session_loan};
        use crate::sim_world::World;

        /// A row that counts its retractions.
        #[derive(Clone, Copy)]
        struct Told<'t>(&'t AtomicUsize);

        impl Row for Told<'_> {
            fn retract(self, _: &Engine) {
                self.0.fetch_add(1, SeqCst);
            }
        }

        let world = World::new();
        let session = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
            ],
            "a peer nobody dials opens",
        );
        // SAFETY: a live session of the test's.
        let engine = unsafe { session_handle(z_session_loan(&*session)) }
            .expect("an open session")
            .engine();
        let reach = EngineHold::weak(&engine);
        let retracted = AtomicUsize::new(0);
        let declared = || Declared {
            engine: engine.clone(),
            row: Told(&retracted),
        };
        drop(declared());
        assert_eq!(retracted.load(SeqCst), 1, "CONTROL: a holder dropped");
        declared().background();
        assert_eq!(retracted.load(SeqCst), 1, "left to its session");
        drop(engine);
        world.end([session]);
        assert!(reach.hold().is_none(), "the engine is kept");
    }
}

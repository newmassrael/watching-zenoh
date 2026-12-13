// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session over the host's links, driven as a program of its build drives it, so one test of a
//! link runs in either form: by its read task, or in the form of one thread, which has none, on a
//! thread of its own that opens it, reads it and runs what the test asks of it
//! ([`super::one_thread::OwnThread`]).

#[cfg(not(feature = "threads"))]
pub(super) use super::one_thread::OwnThread as Driven;
#[cfg(feature = "threads")]
pub(super) use stepped::Driven;

#[cfg(feature = "threads")]
mod stepped {
    use std::ops::Deref;

    use wz_capi_port::SessionDrive;

    use crate::EngineHold;

    /// A session whose read task is running, closed when it is let go of.
    pub(in crate::tests) struct Driven<E: SessionDrive>(EngineHold<E>);

    impl<E: SessionDrive> Driven<E> {
        /// The session `open` opens, its read task started.
        pub(in crate::tests) fn open(open: impl FnOnce() -> EngineHold<E>) -> Self {
            let engine = open();
            SessionDrive::start_read_task(&*engine).expect("the read task starts");
            Self(engine)
        }

        /// `call` made on the session beside its read task.
        pub(in crate::tests) fn call<R>(&self, call: impl FnOnce(&E) -> R) -> R {
            call(&self.0)
        }
    }

    impl<E: SessionDrive> Deref for Driven<E> {
        type Target = E;

        fn deref(&self) -> &E {
            &self.0
        }
    }

    impl<E: SessionDrive> Drop for Driven<E> {
        fn drop(&mut self) {
            SessionDrive::close(&*self.0);
        }
    }
}

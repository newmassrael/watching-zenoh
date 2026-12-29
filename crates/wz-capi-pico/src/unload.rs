// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the library gives back as a program unloads it on Windows (`FreeLibrary`), so a program
//! may load and unload it as often as it likes.
//!
//! What the library keeps past its sessions it keeps for the next one: the pools of the program's
//! objects, the owners of the links and their ports, the rows of its tables, the timers its waits
//! sleep on. The system takes all of it back as the process ends, and as a library is unloaded it
//! takes back none, so the library does, here.
//!
//! The call comes under the loader's lock, where a wait for another thread is a wait for good.
//! Nothing here waits, and nothing here calls the program: a thread the library started holds the
//! library loaded until it ends (`wz_host_sync::image`), so none runs now, and memory a program
//! provides functions for is left to it. For the same reason a program that unloads the library
//! with a session open is not unloaded from under the session's threads: the library stays loaded
//! while one runs. In a build of one thread nothing runs, and what the open session's sockets may
//! still be written to stays.

/// What the library keeps past its sessions, by the calls that give it back.
///
/// Each call is made as the library's image is unloaded, by [`give_back`] alone.
trait KeptPastSessions {
    /// Whether a session is open, whose sockets the system may still write to.
    fn any_session(&self) -> bool;
    /// The pools of the program's objects, and what the engine keeps: its owners with the set each
    /// waits on, and the memory of the TLS library.
    ///
    /// # Safety
    /// The image is being unloaded and no session is open.
    unsafe fn let_go_of_objects(&mut self);
    /// The ports the owners waited on: whether the system owes no page the sessions kept a write.
    ///
    /// # Safety
    /// As [`Self::let_go_of_objects`], which was called before.
    unsafe fn let_go_of_ports(&mut self) -> bool;
    /// The timers the waits slept on, and the thread-local places.
    ///
    /// # Safety
    /// The image is being unloaded, and no kept page went before.
    unsafe fn let_go_of_timed_waits(&mut self);
    /// The pages of the tables' rows, of the ports' slots and of the waits.
    ///
    /// # Safety
    /// As [`Self::let_go_of_objects`]; every other call was made, and [`Self::let_go_of_ports`]
    /// answered that no write is owed.
    unsafe fn let_go_of_pages(&mut self);
}

/// Give back everything `kept` past the sessions, a part before what it names or lies on, or the
/// timed waits alone where a session is still open.
///
/// # Safety
/// The library's image is being unloaded: nothing of what `kept` keeps is read after.
unsafe fn give_back(kept: &mut impl KeptPastSessions) {
    let open = kept.any_session();
    let settled = !open && {
        // SAFETY: the caller's contract, and no session is open. The sets go before the ports they
        // wait on.
        unsafe {
            kept.let_go_of_objects();
            kept.let_go_of_ports()
        }
    };
    // SAFETY: the caller's contract; the timers and their place are no session's.
    unsafe { kept.let_go_of_timed_waits() };
    if settled {
        // SAFETY: the caller's contract, no session is open, everything on the pages was let go of
        // above, and the system owes them no write.
        unsafe { kept.let_go_of_pages() };
    }
}

/// The process's own.
#[cfg(windows)]
struct Process;

#[cfg(windows)]
impl KeptPastSessions for Process {
    fn any_session(&self) -> bool {
        wz_runtime_posix::windows::any_session()
    }

    unsafe fn let_go_of_objects(&mut self) {
        // SAFETY: the caller's contract.
        unsafe {
            crate::process_pool::let_go_at_unload();
            wz_capi_coop::let_go_at_unload();
        }
    }

    unsafe fn let_go_of_ports(&mut self) -> bool {
        // SAFETY: the caller's contract.
        unsafe { wz_runtime_posix::windows::let_go_of_ports() }
    }

    unsafe fn let_go_of_timed_waits(&mut self) {
        // SAFETY: the caller's contract. The threads' records of why a call failed lie in places of
        // the same kind, and are no session's either.
        unsafe {
            wz_host_sync::image::let_go_of_timed_waits();
            #[cfg(feature = "call-cause")]
            crate::call_cause::let_go_at_unload();
        }
    }

    unsafe fn let_go_of_pages(&mut self) {
        // SAFETY: the caller's contract.
        unsafe { wz_host_sync::image::let_go_of_kept_pages() }
    }
}

/// Give back what the library keeps for the process ([`crate::c_library_runtime!`]).
///
/// # Safety
/// The library's image is being unloaded while its process goes on: nothing of the library runs but
/// this call, and nothing of it is called after.
#[cfg(windows)]
pub unsafe fn let_go_at_unload() {
    // SAFETY: the caller's contract.
    unsafe { give_back(&mut Process) }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::vec::Vec;

    use super::{give_back, KeptPastSessions};

    /// What a library keeps, as a list of the calls that gave it back.
    struct Told {
        session: bool,
        write_owed: bool,
        gone: Vec<&'static str>,
    }

    impl KeptPastSessions for Told {
        fn any_session(&self) -> bool {
            self.session
        }
        unsafe fn let_go_of_objects(&mut self) {
            self.gone.push("objects");
        }
        unsafe fn let_go_of_ports(&mut self) -> bool {
            self.gone.push("ports");
            !self.write_owed
        }
        unsafe fn let_go_of_timed_waits(&mut self) {
            self.gone.push("timed waits");
        }
        unsafe fn let_go_of_pages(&mut self) {
            self.gone.push("pages");
        }
    }

    fn given_back(session: bool, write_owed: bool) -> Vec<&'static str> {
        let mut told = Told {
            session,
            write_owed,
            gone: Vec::new(),
        };
        // SAFETY: the double keeps nothing.
        unsafe { give_back(&mut told) };
        told.gone
    }

    /// A library with no session open gives back everything it keeps, the pages last, as the ports'
    /// slots and the timers lie on them. Turned red by a part left out, or the pages let go of
    /// before what lies on them.
    #[test]
    fn a_library_with_no_session_gives_back_everything_and_the_pages_last() {
        assert_eq!(
            given_back(false, false),
            ["objects", "ports", "timed waits", "pages"]
        );
    }

    /// The pages stay while the system owes one of them a write, which it would make to whatever
    /// lies there next. Turned red by pages let go of whatever the ports answer.
    #[test]
    fn the_pages_stay_while_the_system_owes_them_a_write() {
        assert_eq!(given_back(false, true), ["objects", "ports", "timed waits"]);
    }

    /// With a session open, its memory stays, which its sockets are written to, and the timed waits
    /// alone go. Turned red by anything of the session's let go of.
    #[test]
    fn an_open_session_keeps_everything_but_the_timed_waits() {
        assert_eq!(given_back(true, false), ["timed waits"]);
        assert_eq!(given_back(true, true), ["timed waits"]);
    }
}

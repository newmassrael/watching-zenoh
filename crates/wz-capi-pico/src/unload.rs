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

/// Give back what the library keeps for the process ([`crate::c_library_runtime!`]).
///
/// # Safety
/// The library's image is being unloaded while its process goes on: nothing of the library runs but
/// this call, and nothing of it is called after.
pub unsafe fn let_go_at_unload() {
    use wz_host_sync::image;
    use wz_runtime_posix::windows;

    if !windows::any_session() {
        // SAFETY: the caller's contract, and no session is open. The owners' sets go before the
        // ports they wait on, and every page the sessions kept goes last, once the system owes
        // none of them a write.
        unsafe {
            crate::process_pool::let_go_at_unload();
            wz_capi_coop::let_go_at_unload();
            let settled = windows::let_go_of_ports();
            image::let_go_of_timed_waits();
            if settled {
                image::let_go_of_kept_pages();
            }
        }
        return;
    }
    // SAFETY: the caller's contract; the waits' timers and their thread-local place are no
    // session's.
    unsafe { image::let_go_of_timed_waits() };
}

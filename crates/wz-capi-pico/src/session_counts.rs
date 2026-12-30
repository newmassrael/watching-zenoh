// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session counted since it opened, read with no callback (`zext_session_get_counts`):
//! what its links lost and what it received and let go of, each cause apart, over every link it held
//! and every join of a group, those up and those let go of; and, in a build that keeps them
//! (`transport-stats`), the bytes and network messages its links sent and received, under upstream's
//! names. No link's life resets a count, and one the build does not keep reads
//! `ZEXT_COUNT_UNREAD`, never 0. Upstream keeps the same transport counters for a
//! transport's life and a program reads them through the admin space
//! (`commons/zenoh-stats/src/stats.rs` @ `fn init_stats`); zenoh-pico keeps none. The capability
//! `session-counts`; the counts are the engine's (`wz_capi_port::SessionApi::session_counts`),
//! written into a struct the program sized (`crate::sized`).

use crate::result::{ZResult, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_OK};
use crate::session::{engine_ref, session_handle, z_loaned_session_t};
use crate::sized::{Out, SizedOut};
pub use wz_capi_port::SessionCounts;

/// What a session counted since it opened (`zext_session_get_counts`), each count saturating.
/// Sized by the program: a later build appends its fields at the end, and the door writes no
/// further than `struct_size`. 128 bytes on every target.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct zext_session_counts_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// What the engine counted, written where the program reads it: the header's fields after
    /// `struct_size`, in the header's order.
    pub counts: SessionCounts,
}

impl zext_session_counts_t {
    /// `counts` in a struct of this build's size.
    fn of(counts: SessionCounts) -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            counts,
        }
    }
}

// The layout `zext.h` declares, the same on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_session_counts_t, counts.tx_bytes) == 8);
    assert!(offset_of!(zext_session_counts_t, counts.rx_bytes) == 16);
    assert!(offset_of!(zext_session_counts_t, counts.tx_n_msgs) == 24);
    assert!(offset_of!(zext_session_counts_t, counts.rx_n_msgs) == 32);
    assert!(offset_of!(zext_session_counts_t, counts.links_lost) == 40);
    assert!(offset_of!(zext_session_counts_t, counts.declared_links_lost) == 48);
    assert!(offset_of!(zext_session_counts_t, counts.messages_lost) == 56);
    assert!(offset_of!(zext_session_counts_t, counts.frames_lost) == 64);
    assert!(offset_of!(zext_session_counts_t, counts.messages_dropped) == 72);
    assert!(offset_of!(zext_session_counts_t, counts.dispatch_dropped) == 80);
    assert!(offset_of!(zext_session_counts_t, counts.unread_key_dropped) == 88);
    assert!(offset_of!(zext_session_counts_t, counts.frames_missed) == 96);
    assert!(offset_of!(zext_session_counts_t, counts.frames_refused) == 104);
    assert!(offset_of!(zext_session_counts_t, counts.history_dropped) == 112);
    assert!(offset_of!(zext_session_counts_t, counts.history_not_kept) == 120);
    assert!(size_of::<zext_session_counts_t>() == 128);
};

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_session_counts_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// Write what `session` counted since it opened into `out`, as it stands now, with no callback:
/// nothing is sent and nothing waits.
///
/// `Z_OK`, `out` written no further than its `struct_size`; `Z_ERR_NULL` for a NULL `session`
/// or `out`; `Z_EINVAL` for a `struct_size` short of the struct; `Z_ERR_SESSION_CLOSED` for a
/// closed session. `out` is written only with `Z_OK`.
///
/// # Safety
/// `session` is a loaned session of this library, or null; `out` is null or a struct of
/// `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_session_get_counts(
    session: *const z_loaned_session_t,
    out: *mut zext_session_counts_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        // The engine of this build keeps the counts, so it answers none only for a session
        // closed, before this call or during it.
        match wz_capi_port::SessionApi::session_counts(engine_ref(handle)) {
            Some(counts) if !handle.drive.is_closed() => {
                out.put(&zext_session_counts_t::of(counts));
                Z_OK
            }
            _ => crate::session::shut_or(engine_ref(handle), Z_ERR_SESSION_CLOSED),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_EINVAL;
    use crate::sized::a_short_struct_is_refused_untouched;

    /// Counts whose every field differs, so a field written from another reads wrong.
    fn distinct() -> SessionCounts {
        SessionCounts {
            tx_bytes: 1,
            rx_bytes: 2,
            tx_n_msgs: 3,
            rx_n_msgs: 4,
            links_lost: 5,
            declared_links_lost: 6,
            messages_lost: 7,
            frames_lost: 8,
            messages_dropped: 9,
            dispatch_dropped: 10,
            unread_key_dropped: 11,
            frames_missed: 12,
            frames_refused: 13,
            history_dropped: 14,
            history_not_kept: 15,
        }
    }

    /// The engine's counts reach the program as they are, the struct's size and reserved bytes
    /// with them. Their places are the layout's above. Turned red by a count changed on its way.
    #[test]
    fn the_engines_counts_reach_the_program_as_they_are() {
        let written = zext_session_counts_t::of(distinct());
        assert_eq!(written.counts, distinct());
        assert_eq!(
            written.struct_size,
            core::mem::size_of::<zext_session_counts_t>()
        );
        assert!(written.reserved_size.iter().all(|byte| *byte == 0));
    }

    /// A struct short of its base is refused before the session is looked at, untouched; a NULL
    /// struct or session is refused as NULL, nothing written. Turned red by a door that reads the
    /// session before the struct, or writes before it reads the size.
    #[test]
    fn the_door_refuses_a_short_struct_and_a_null_argument_untouched() {
        a_short_struct_is_refused_untouched(
            // SAFETY: a null session and the helper's struct.
            |out| unsafe { zext_session_get_counts(core::ptr::null(), out) },
            Z_EINVAL,
        );
        let mut out = zext_session_counts_t::of(distinct());
        // SAFETY: each pointer is null or to a live local.
        unsafe {
            assert_eq!(
                zext_session_get_counts(core::ptr::null(), core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_session_get_counts(core::ptr::null(), &mut out),
                Z_ERR_NULL
            );
        }
        assert_eq!(
            out,
            zext_session_counts_t::of(distinct()),
            "nothing written"
        );
    }
}

/// The door over two sessions of the simulated world (`crate::sim_world`), one listening and one
/// dialling it.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "time-base"
))]
mod world_tests {
    use super::*;

    use crate::link_facts::{zext_session_get_links, zext_session_links_t};
    use crate::sim_world::{Node, World};
    use crate::z_session_loan;

    fn counts_of(node: &Node) -> (ZResult, SessionCounts) {
        let mut out = zext_session_counts_t::of(SessionCounts::NONE_KEPT);
        // SAFETY: a session of the world's and a local struct.
        let code = unsafe { zext_session_get_counts(z_session_loan(node.place()), &mut out) };
        (code, out.counts)
    }

    fn accepted(node: &Node) -> usize {
        let mut links = zext_session_links_t::default();
        // SAFETY: a session of the world's and a local struct.
        let code = unsafe { zext_session_get_links(z_session_loan(node.place()), &mut links) };
        assert_eq!(code, Z_OK);
        links.counts.accepted
    }

    /// What a build with no transport counters does not keep of `counts`, each read as such.
    fn transport_counts(counts: &SessionCounts) -> [u64; 4] {
        [
            counts.tx_bytes,
            counts.rx_bytes,
            counts.tx_n_msgs,
            counts.rx_n_msgs,
        ]
    }

    /// Once the dialler's link came up, both sessions read what it carried counted, or that the
    /// build keeps no such count, and nothing lost either way; once the dialler closed, the listener
    /// still reads what the link counted while it stood, beside the link it lost, and the closed
    /// session's door answers it closed. Turned red by counts of the links up alone, which fall to no
    /// byte sent or received once the link went, or by a count not kept read as none.
    #[test]
    fn the_counts_keep_what_a_link_carried_after_it_went() {
        let world = World::new();
        let listener = world.listening();
        let mut dialler = world.dialling();
        world.turns_until("both sides to count what the link carried", || {
            [&listener, &dialler].iter().all(|node| {
                let (code, counts) = counts_of(node);
                code == Z_OK && counts.rx_bytes > 0 && counts.tx_bytes > 0
            }) && accepted(&listener) == 1
        });
        let (_, up) = counts_of(&listener);
        assert_eq!(
            (up.links_lost, up.messages_lost, up.frames_lost),
            (0, 0, 0),
            "CONTROL: the link stands and the world's links write every frame"
        );
        assert_eq!(
            (
                up.messages_dropped,
                up.dispatch_dropped,
                up.unread_key_dropped
            ),
            (0, 0, 0),
            "nor was anything received let go of"
        );
        // The four are kept together or not at all, whichever crate of the build asks for them.
        assert_eq!(
            transport_counts(&up).map(|count| count == SessionCounts::UNREAD),
            [up.tx_bytes == SessionCounts::UNREAD; 4],
            "{up:?}"
        );

        assert_eq!(world.close(&mut dialler), Z_OK);
        assert_eq!(
            counts_of(&dialler).0,
            Z_ERR_SESSION_CLOSED,
            "a closed session's counts are refused"
        );
        world.turns_until("the listener to lose the link", || accepted(&listener) == 0);
        let (code, gone) = counts_of(&listener);
        assert_eq!(code, Z_OK);
        assert_eq!(gone.links_lost, 1, "{gone:?}");
        assert_eq!(
            gone.declared_links_lost,
            if cfg!(feature = "link-loss-detail") {
                1
            } else {
                SessionCounts::UNREAD
            },
            "{gone:?}"
        );
        assert_eq!(
            (
                gone.messages_dropped,
                gone.dispatch_dropped,
                gone.unread_key_dropped
            ),
            (0, 0, 0),
            "{gone:?}"
        );
        assert!(
            gone.tx_n_msgs >= up.tx_n_msgs
                && gone.rx_n_msgs >= up.rx_n_msgs
                && gone.tx_bytes >= up.tx_bytes
                && gone.rx_bytes >= up.rx_bytes,
            "what the lost link carried stays counted: {up:?} then {gone:?}"
        );
        world.end([dialler, listener]);
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session counted since it opened, read with no callback (`zext_session_get_counts`):
//! the bytes and network messages its links sent and received and the messages they dropped, under
//! upstream's names, and what its links lost, over every link it held and every join of a group,
//! those up and those let go of. No link's life resets a count. Upstream keeps the same transport
//! counters for a transport's life and a program reads them through the admin space
//! (`commons/zenoh-stats/src/stats.rs` @ `fn init_stats`); zenoh-pico keeps none. The capability
//! `session-counts`, off by default; the counts are the engine's
//! (`wz_capi_port::SessionApi::session_counts`), written into a struct the program sized
//! (`crate::sized`).

use crate::result::{ZResult, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_OK};
use crate::session::{engine_ref, session_handle, z_loaned_session_t};
use crate::sized::{Out, SizedOut};
use wz_capi_port::SessionCounts;

/// What a session counted since it opened (`zext_session_get_counts`), each count saturating.
/// Sized by the program: a later build appends its fields at the end, and the door writes no
/// further than `struct_size`. 80 bytes on every target.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct zext_session_counts_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The bytes written on the links, as they went on the wire.
    pub tx_bytes: u64,
    /// The bytes read off the links, as they came off the wire.
    pub rx_bytes: u64,
    /// The network messages sent.
    pub tx_n_msgs: u64,
    /// The network messages received.
    pub rx_n_msgs: u64,
    /// The messages the transport did not put on the wire: those dropped for want of room, and
    /// the writes a link refused.
    pub tx_n_dropped: u64,
    /// The messages received and dropped.
    pub rx_n_dropped: u64,
    /// The network messages the session accepted for a link and did not put on the wire, for any
    /// cause on its own side, over every life of every link and every join of a group: the sum of
    /// each life's `messages_lost_this_life`.
    pub messages_lost: u64,
    /// The frames the session handed a link that the link did not write, over every link.
    pub frames_lost: u64,
    /// The unicast links that came up and went, as `zext_session_links_t::links_lost` counts them.
    pub links_lost: u64,
}

impl zext_session_counts_t {
    /// What `counts` say, in a struct of this build's size.
    fn of(counts: SessionCounts) -> Self {
        let SessionCounts {
            tx_bytes,
            rx_bytes,
            tx_n_msgs,
            rx_n_msgs,
            tx_n_dropped,
            rx_n_dropped,
            messages_lost,
            frames_lost,
            links_lost,
        } = counts;
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            tx_bytes,
            rx_bytes,
            tx_n_msgs,
            rx_n_msgs,
            tx_n_dropped,
            rx_n_dropped,
            messages_lost,
            frames_lost,
            links_lost,
        }
    }
}

// The layout `zext.h` declares, the same on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_session_counts_t, tx_bytes) == 8);
    assert!(offset_of!(zext_session_counts_t, rx_bytes) == 16);
    assert!(offset_of!(zext_session_counts_t, tx_n_msgs) == 24);
    assert!(offset_of!(zext_session_counts_t, rx_n_msgs) == 32);
    assert!(offset_of!(zext_session_counts_t, tx_n_dropped) == 40);
    assert!(offset_of!(zext_session_counts_t, rx_n_dropped) == 48);
    assert!(offset_of!(zext_session_counts_t, messages_lost) == 56);
    assert!(offset_of!(zext_session_counts_t, frames_lost) == 64);
    assert!(offset_of!(zext_session_counts_t, links_lost) == 72);
    assert!(size_of::<zext_session_counts_t>() == 80);
};

// SAFETY: `#[repr(C)]`, `struct_size` first. The base is the whole struct: no program was sized
// before any of its fields.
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
            tx_n_dropped: 5,
            rx_n_dropped: 6,
            messages_lost: 7,
            frames_lost: 8,
            links_lost: 9,
        }
    }

    /// Each count is written to its own field, the struct's size and reserved bytes with them.
    /// Turned red by a field written from another count.
    #[test]
    fn each_count_is_written_to_its_own_field() {
        let written = zext_session_counts_t::of(distinct());
        assert_eq!(
            [
                written.tx_bytes,
                written.rx_bytes,
                written.tx_n_msgs,
                written.rx_n_msgs,
                written.tx_n_dropped,
                written.rx_n_dropped,
                written.messages_lost,
                written.frames_lost,
                written.links_lost,
            ],
            [1, 2, 3, 4, 5, 6, 7, 8, 9]
        );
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

    fn counts_of(node: &Node) -> (ZResult, zext_session_counts_t) {
        let mut out = zext_session_counts_t::of(SessionCounts::default());
        // SAFETY: a session of the world's and a local struct.
        let code = unsafe { zext_session_get_counts(z_session_loan(node.place()), &mut out) };
        (code, out)
    }

    fn accepted(node: &Node) -> usize {
        let mut links = zext_session_links_t::default();
        // SAFETY: a session of the world's and a local struct.
        let code = unsafe { zext_session_get_links(z_session_loan(node.place()), &mut links) };
        assert_eq!(code, Z_OK);
        links.accepted
    }

    /// Once the dialler's link came up, both sessions read what it carried counted; once the
    /// dialler closed, the listener still reads what the link counted while it stood, beside the
    /// link it lost, and the closed session's door answers it closed. Turned red by counts of the
    /// links up alone, which fall to no byte sent or received once the link went.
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

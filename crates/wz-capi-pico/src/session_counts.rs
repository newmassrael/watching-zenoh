// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session counted since it opened, read with no callback (`zext_session_get_counts`):
//! what its links lost and what it received and let go of, each cause apart, over every link it held
//! and every join of a group, those up and those let go of; what its publishers' caches could not
//! keep; and, in a build that keeps them
//! (`transport-stats`), the bytes and network messages its links sent and received, under upstream's
//! names. No link's life resets a count, and one the build does not keep reads
//! `ZEXT_COUNT_UNREAD`, never 0. Upstream keeps the same transport counters for a
//! transport's life and a program reads them through the admin space
//! (`commons/zenoh-stats/src/stats.rs` @ `fn init_stats`); zenoh-pico keeps none. The capability
//! `session-counts`; the counts are the engine's (`wz_capi_port::SessionApi::session_counts`),
//! written into a struct the program sized (`crate::sized`).

use crate::result::{ZResult, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_OK};
use crate::session::{engine_ref, session_handle, z_loaned_session_t};
use crate::sized::Out;
pub use wz_capi_port::SessionCounts;

/// What a session counted since it opened (`zext_session_get_counts`), each count saturating.
/// Sized by the program: a later build appends its fields at the end, and the door writes no
/// further than `struct_size`. 136 bytes on every target, the first 128 of them its base.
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
    assert!(offset_of!(zext_session_counts_t, counts.bytes_unacknowledged) == 128);
    assert!(size_of::<zext_session_counts_t>() == 136);
};

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_session_counts_t);

/// Write what `session` counted since it opened into `out`, as it stands now, with no callback:
/// nothing is sent and nothing waits.
///
/// `Z_OK`, `out` written no further than its `struct_size`; `Z_ERR_NULL` for a NULL `session`
/// or `out`; `Z_EINVAL` for a `struct_size` short of the base; `Z_ERR_SESSION_CLOSED` for a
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
        #[cfg(feature = "open-named")]
        if crate::behaviours::withheld(session, crate::behaviours::RECORDS) {
            return crate::result::ZEXT_ERR_BEHAVIOUR_UNNAMED;
        }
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
            bytes_unacknowledged: 16,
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
        assert_eq!(
            (up.history_dropped, up.history_not_kept),
            (0, 0),
            "no cache lost a sample, in a build without them too"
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

/// What the caches of a session's advanced publishers lose, read by the door: the caches of a session
/// of the simulated world with no link, so the puts reach nothing and what is counted is the caches'
/// alone.
#[cfg(all(
    test,
    feature = "advanced",
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "time-base",
    feature = "link-tcp"
))]
mod history_tests {
    use core::ffi::CStr;

    use wz_session_core::caps::{
        ADVANCED_CACHE_BYTES, ADVANCED_SUBSCRIBER_PENDING_BYTES, MAX_ADVANCED_SUBSCRIBERS,
    };

    use super::*;
    use crate::abi::z_owned_bytes_t;
    use crate::advanced::{
        ze_advanced_publisher_loan, ze_advanced_publisher_move,
        ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
        ze_advanced_publisher_put, ze_declare_advanced_publisher, ze_owned_advanced_publisher_t,
        ze_undeclare_advanced_publisher,
    };
    use crate::sim_world::{Node, World};
    use crate::{
        z_bytes_move, z_session_loan, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        z_view_keyexpr_t,
    };

    /// All that the caches of a session may borrow and have of their own.
    const MOST_BYTES: usize =
        ADVANCED_CACHE_BYTES + MAX_ADVANCED_SUBSCRIBERS * ADVANCED_SUBSCRIBER_PENDING_BYTES;
    /// A sample's bytes, so that few of them fill the caches' memory.
    const BYTES: usize = if ADVANCED_SUBSCRIBER_PENDING_BYTES / 4 < 16 {
        16
    } else {
        ADVANCED_SUBSCRIBER_PENDING_BYTES / 4
    };

    /// What the caches of `node`'s session let go of below their depth, and never kept.
    fn lost(node: &Node) -> (u64, u64) {
        let mut out = zext_session_counts_t::of(SessionCounts::NONE_KEPT);
        // SAFETY: a session of the world's and a local struct.
        let code = unsafe { zext_session_get_counts(z_session_loan(node.place()), &mut out) };
        assert_eq!(code, Z_OK);
        (out.counts.history_dropped, out.counts.history_not_kept)
    }

    fn cached(depth: usize) -> ze_advanced_publisher_options_t {
        // SAFETY: the options are plain data, filled by their default before they are read.
        let mut options: ze_advanced_publisher_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        unsafe { ze_advanced_publisher_options_default(&mut options) };
        options.cache.is_enabled = true;
        options.cache.max_samples = depth;
        options
    }

    fn view(key: &CStr) -> z_view_keyexpr_t {
        // SAFETY: a view is plain data, and the text is a live C string.
        let mut view: z_view_keyexpr_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        assert_eq!(
            unsafe { z_view_keyexpr_from_str(&mut view, key.as_ptr()) },
            Z_OK
        );
        view
    }

    /// An advanced publisher of `node`'s session on `key` whose cache has `depth` samples.
    fn publisher(node: &Node, key: &CStr, depth: usize) -> ze_owned_advanced_publisher_t {
        let (key, options) = (view(key), cached(depth));
        let mut publisher = ze_owned_advanced_publisher_t::null_value();
        // SAFETY: every pointer is live for the call.
        let code = unsafe {
            ze_declare_advanced_publisher(
                z_session_loan(node.place()),
                &mut publisher,
                z_view_keyexpr_loan(&key),
                &options,
            )
        };
        assert_eq!(code, Z_OK);
        publisher
    }

    /// Put `bytes`, lent, so a put as long as the caches' memory asks no copy of the process.
    fn put(publisher: &ze_owned_advanced_publisher_t, bytes: &[u8]) -> ZResult {
        let mut payload = z_owned_bytes_t::null_value();
        // SAFETY: the payload is writable and moved once, the bytes stand past the put, and null
        // options are pico's defaults.
        unsafe {
            let lent =
                crate::platform::z_bytes_from_static_buf(&mut payload, bytes.as_ptr(), bytes.len());
            assert_eq!(lent, Z_OK);
            ze_advanced_publisher_put(
                ze_advanced_publisher_loan(publisher),
                z_bytes_move(&mut payload),
                core::ptr::null_mut(),
            )
        }
    }

    fn kept(publisher: &ze_owned_advanced_publisher_t) -> usize {
        // SAFETY: the publisher is live.
        unsafe { crate::advanced_block::cached_samples(publisher.handle.cast()) }
    }

    fn undeclare(mut publisher: ze_owned_advanced_publisher_t) {
        // SAFETY: the publisher is live and given up by this call.
        let code =
            unsafe { ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)) };
        assert_eq!(code, Z_OK);
    }

    /// Nothing is counted while every cache keeps its depth; a cache whose memory is full counts each
    /// sample it let go of below its depth, exactly the puts it no longer has, and a sample longer than
    /// the memory is counted as never kept, once. The counts stay when the publishers go. Turned red
    /// by a sample let go of at the depth counted, one let go of for room that is not, a sample never
    /// kept counted as let go of or twice, or counts that go with their publisher.
    #[test]
    fn what_the_caches_lost_is_counted_exactly() {
        let world = World::new();
        let node = world.listening();
        assert_eq!(lost(&node), (0, 0), "no publisher");
        let shallow = publisher(&node, c"demo/lost/shallow", 2);
        for _ in 0..7 {
            assert_eq!(put(&shallow, b"short"), Z_OK);
        }
        assert_eq!(kept(&shallow), 2);
        assert_eq!(lost(&node), (0, 0), "its depth let five go");

        let puts = 2 * MOST_BYTES / BYTES + 2;
        let deep = publisher(&node, c"demo/lost/deep", puts);
        let sample = vec![7; BYTES];
        for _ in 0..puts {
            assert_eq!(put(&deep, &sample), Z_OK);
        }
        assert_eq!(kept(&shallow), 2, "CONTROL: within its share");
        let gone = puts - kept(&deep);
        assert!(gone > 0, "CONTROL: more than the memory has room for");
        assert_eq!(lost(&node), (gone as u64, 0));

        let long = vec![9; MOST_BYTES + 1];
        assert_eq!(put(&deep, &long), Z_OK, "the put goes on");
        let gone = puts - kept(&deep);
        assert_eq!(lost(&node), (gone as u64, 1));

        undeclare(deep);
        undeclare(shallow);
        assert_eq!(lost(&node), (gone as u64, 1), "past their publishers");
        world.end([node]);
    }

    /// A cache in bytes the program lent counts as one in the session's memory, and its counts stay
    /// when the bytes are given back; a put its cache refuses was not sent, so is counted by neither.
    /// Turned red by a lent memory that counts for no session, or a refusal counted.
    #[cfg(feature = "advanced-lent-storage")]
    #[test]
    fn a_cache_in_lent_bytes_counts_for_its_session() {
        use crate::history_storage::{
            zext_advanced_publisher_options_t, zext_declare_advanced_publisher,
            zext_history_storage_t, ZEXT_HISTORY_EVICT_OLDEST, ZEXT_HISTORY_REFUSE_NEW,
            ZEXT_HISTORY_STORAGE_ALIGN,
        };

        /// Bytes at the alignment the door asks of lent ones: an array of words is at 4 where a
        /// pointer is.
        #[repr(C, align(8))]
        struct Words([u64; 256]);
        const _: () = assert!(align_of::<Words>() == ZEXT_HISTORY_STORAGE_ALIGN);

        const DEPTH: usize = 64;
        let world = World::new();
        let node = world.listening();
        let lent = |Words(words): &mut Words, overflow| {
            let (key, options) = (view(c"demo/lost/lent"), cached(DEPTH));
            let ext = zext_advanced_publisher_options_t {
                storage: zext_history_storage_t {
                    bytes: words.as_mut_ptr().cast(),
                    len: core::mem::size_of_val(words),
                    release: None,
                    release_context: core::ptr::null_mut(),
                    overflow,
                    reserved: [0; core::mem::size_of::<usize>() - 1],
                },
                ..zext_advanced_publisher_options_t::DEFAULT
            };
            let mut publisher = ze_owned_advanced_publisher_t::null_value();
            // SAFETY: every pointer is live for the call, and the words outlive the publisher.
            let code = unsafe {
                zext_declare_advanced_publisher(
                    z_session_loan(node.place()),
                    &mut publisher,
                    z_view_keyexpr_loan(&key),
                    &options,
                    &ext,
                )
            };
            assert_eq!(code, Z_OK);
            publisher
        };
        let mut words = Words([0; 256]);
        let evicting = lent(&mut words, ZEXT_HISTORY_EVICT_OLDEST);
        for _ in 0..DEPTH {
            assert_eq!(put(&evicting, b"a sample of the lent cache"), Z_OK);
        }
        let gone = DEPTH - kept(&evicting);
        assert!(gone > 0, "CONTROL: more than the bytes have room for");
        assert_eq!(lost(&node), (gone as u64, 0));
        assert_eq!(put(&evicting, &[9; 4096]), Z_OK, "the put goes on");
        assert_eq!(lost(&node), (gone as u64, 1));
        undeclare(evicting);
        assert_eq!(lost(&node), (gone as u64, 1), "past the bytes lent");

        let refusing = lent(&mut words, ZEXT_HISTORY_REFUSE_NEW);
        let refused = (0..DEPTH)
            .filter(|_| put(&refusing, b"a sample of the lent cache") != Z_OK)
            .count();
        assert_eq!(refused, DEPTH - kept(&refusing), "CONTROL");
        assert!(refused > 0, "CONTROL: the bytes are full");
        assert_eq!(lost(&node), (gone as u64, 1), "none was sent");
        undeclare(refusing);
        world.end([node]);
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! When the storage a program's time base, entropy source and transport lie in is the program's
//! again (STORAGE OF THE PROGRAM'S in `zext.h`): once its own handle went and the last holder's call
//! returned, for each thing that may hold one, whether the table has a drop or not.
//!
//! So does the storage a program lends a session's arena, a history or an object of the end-to-end
//! functions, from an address no alignment is asked of.
//!
//! Each object lies in pages of its own, closed as soon as the storage is the program's: a read or a
//! write of the library's past that ends the test process. With a drop the pages are closed inside
//! it, and the test counts it; without one the program closes them once the calls the header names
//! have returned, which is all such a program has to go by.

#![cfg(all(
    feature = "app-transport",
    feature = "time-base",
    feature = "entropy-source",
    feature = "peer",
    feature = "link-tcp"
))]

// Each build compiles its own subset of these tests, so what one imports another does not.
#[allow(unused_imports)]
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

#[allow(unused_imports)]
use wz_capi_pico::app_transport::{zext_link_t, zext_transport_loan};
#[allow(unused_imports)]
use wz_capi_pico::time_base::{
    zext_config_set_time_base, zext_loaned_time_base_t, zext_owned_time_base_t,
    zext_time_base_drop, zext_time_base_loan, zext_time_base_move, zext_time_base_new_in,
    zext_time_base_storage_size, zext_time_base_t,
};
#[allow(unused_imports)]
use wz_capi_pico::{
    z_close, z_config_clone, z_config_drop, z_config_loan, z_config_loan_mut, z_config_move,
    z_owned_config_t, z_owned_session_t, z_session_loan_mut, ZResult, Z_OK,
};
use wz_host_test_support::program_storage::ProgramStorage;

use crate::storage::*;

/// A config holds what it was given until it goes, and so does its clone. Turned red by a config or
/// a clone that takes no hold of its own, or one that keeps it past its drop.
#[test]
fn a_config_and_its_clone_hold_what_they_were_given() {
    let _program = crate::programs::admit();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let config = supplied.config(LISTEN);
        // SAFETY: a live config and a slot of this frame.
        let clone = unsafe {
            let mut clone: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_clone(&mut clone, z_config_loan(&config)), Z_OK);
            clone
        };
        supplied.let_go();
        supplied.are_held([true; 3], "by the config and its clone");
        drop_config(config);
        supplied.are_held([true; 3], "by the clone");
        drop_config(clone);
        supplied.are_free();
    }
}

/// An open that is refused leaves nothing held: its config went with it. Turned red by a failed open
/// that keeps the session it had begun.
#[test]
fn a_refused_open_leaves_nothing_held() {
    let _program = crate::programs::admit();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let config = supplied.config(REFUSED);
        supplied.let_go();
        supplied.are_held([true; 3], "by the config");
        assert!(opened(config).is_err(), "the listener is refused");
        supplied.are_free();
    }
}

/// A session holds the three until its drop returned: `z_close` ends no hold of the time base, and
/// the drop, called outside every callback, leaves none. Turned red by a thread of the session's
/// that reads the time or a link's close made after the drop returned.
#[test]
fn a_session_holds_them_until_its_drop() {
    let _program = crate::programs::admit();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let mut session = supplied.session();
        supplied.let_go();
        supplied.are_held([true; 3], "by the session");
        // SAFETY: a live session.
        let closed = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(closed, Z_OK);
        let [time, ..] = &supplied.lent;
        assert_eq!(time.backs(), 0, "a closed session holds on");
        drop_session(session);
        supplied.are_free();
    }
}

/// A close that is refused leaves the session holding all three, and the drop after it leaves none,
/// whatever the program keeps of the session's: its publisher, its subscriber, its queryable and the
/// query the close was refused for, each let go of after the storages went back. Turned red by a
/// refused close that lets go, or an entity's handle that holds what its session ran on.
#[cfg(all(
    feature = "open-declared",
    feature = "query",
    feature = "queryable",
    feature = "local-queryable",
    feature = "config-policy"
))]
#[test]
fn a_refused_close_and_what_outlives_the_session_keep_no_storage() {
    let _program = crate::programs::admit();
    use wz_capi_pico::config_policy::zext_config_set_policy;
    use wz_capi_pico::open_declared::{
        zext_close, zext_close_options_default, zext_close_options_t, ZEXT_CLOSE_PENDING_REFUSE,
    };
    use wz_capi_pico::result::ZEXT_ERR_CLOSE_PENDING;
    use wz_capi_pico::{
        z_closure_query, z_closure_query_move, z_closure_reply, z_closure_reply_move,
        z_closure_sample, z_closure_sample_move, z_declare_publisher, z_declare_queryable,
        z_declare_subscriber, z_get, z_internal_query_check, z_loaned_query_t, z_loaned_reply_t,
        z_loaned_sample_t, z_owned_publisher_t, z_owned_query_t, z_owned_queryable_t,
        z_owned_subscriber_t, z_publisher_drop, z_publisher_move, z_query_clone, z_query_drop,
        z_query_move, z_queryable_drop, z_queryable_move, z_session_loan, z_subscriber_drop,
        z_subscriber_move, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    };
    unsafe extern "C" fn on_sample(_: *const z_loaned_sample_t, _: *mut c_void) {}
    unsafe extern "C" fn on_reply(_: *mut z_loaned_reply_t, _: *mut c_void) {}
    unsafe extern "C" fn keep(query: *const z_loaned_query_t, kept: *mut c_void) {
        // SAFETY: the query of the call, and the test's slot, which outlives the queryable.
        assert_eq!(unsafe { z_query_clone(kept.cast(), query) }, Z_OK);
    }
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let mut config = supplied.config(LISTEN);
        // SAFETY: every pointer is to a live value of this frame, of the kind its door names, and
        // each closure is moved once.
        unsafe {
            assert_eq!(
                zext_config_set_policy(
                    z_config_loan_mut(&mut config),
                    c"local-queryable".as_ptr(),
                    c"on".as_ptr()
                ),
                Z_OK
            );
            let mut session = opened(config).expect("the session opens");
            let loan = z_session_loan(&session);
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"demo/storage/kept".as_ptr()),
                Z_OK
            );
            let key = z_view_keyexpr_loan(&key);
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(loan, &mut publisher, key, core::ptr::null()),
                Z_OK
            );
            let mut hears = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut hears, Some(on_sample), None, core::ptr::null_mut()),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    loan,
                    &mut subscriber,
                    key,
                    z_closure_sample_move(&mut hears),
                    core::ptr::null()
                ),
                Z_OK
            );
            let mut kept: z_owned_query_t = core::mem::zeroed();
            let mut answers = core::mem::zeroed();
            assert_eq!(
                z_closure_query(
                    &mut answers,
                    Some(keep),
                    None,
                    core::ptr::from_mut(&mut kept).cast()
                ),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    loan,
                    &mut queryable,
                    key,
                    z_closure_query_move(&mut answers),
                    core::ptr::null()
                ),
                Z_OK
            );
            let mut replies = core::mem::zeroed();
            assert_eq!(
                z_closure_reply(&mut replies, Some(on_reply), None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_get(
                    loan,
                    key,
                    core::ptr::null(),
                    z_closure_reply_move(&mut replies),
                    core::ptr::null_mut()
                ),
                Z_OK
            );
            assert!(z_internal_query_check(&kept), "CONTROL: a query is kept");

            supplied.let_go();
            let mut ext: zext_close_options_t = core::mem::zeroed();
            ext.struct_size = size_of::<zext_close_options_t>();
            zext_close_options_default(&mut ext);
            ext.pending = ZEXT_CLOSE_PENDING_REFUSE;
            assert_eq!(
                zext_close(z_session_loan_mut(&mut session), core::ptr::null(), &ext),
                ZEXT_ERR_CLOSE_PENDING
            );
            supplied.are_held([true; 3], "by the session whose close was refused");
            drop_session(session);
            supplied.are_free();

            z_query_drop(z_query_move(&mut kept));
            z_queryable_drop(z_queryable_move(&mut queryable));
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            z_publisher_drop(z_publisher_move(&mut publisher));
        }
    }
}

/// A place lent of a transport holds it past its session and the program's own handle, until the
/// commit that hands back none. Turned red by a loan that holds no transport, or a commit that
/// keeps it.
#[cfg(feature = "app-transport-lend")]
#[test]
fn a_lent_place_holds_its_transport_until_the_last_commit() {
    use wz_capi_pico::app_transport::zext_transport_accepted;
    use wz_capi_pico::receive_place::{
        zext_receive_place_t, zext_transport_receive_commit, zext_transport_receive_lend,
    };
    let _program = crate::programs::admit();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let session = supplied.session();
        let [.., links] = &supplied.lent;
        let context = links.context() as usize;
        let listener = LISTENERS
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(of, _)| *of == context)
            .expect("the session listens over the transport")
            .1;
        // SAFETY: a live transport, and a place and a link of this frame.
        unsafe {
            let transport = zext_transport_loan(&supplied.transport);
            let mut link: zext_link_t = 0;
            assert_eq!(
                zext_transport_accepted(
                    transport,
                    listener,
                    c"tcp/192.0.2.2:41000".as_ptr(),
                    &mut link
                ),
                Z_OK
            );
            let mut place: zext_receive_place_t = core::mem::zeroed();
            place.struct_size = size_of::<zext_receive_place_t>();
            assert_eq!(
                zext_transport_receive_lend(transport, link, &mut place),
                Z_OK
            );
            supplied.let_go();
            drop_session(session);
            supplied.are_held([false, false, true], "by the place");
            assert_eq!(zext_transport_receive_commit(&mut place, 0), Z_OK);
            assert!(place.data.is_null(), "no place is handed back");
        }
        supplied.are_free();
    }
}

/// A session's region starts at any address with anything in it, takes the session in exactly what the
/// library says its config takes and refuses a byte less, and is the program's once the session's drop returned, though
/// `z_close` did before. Turned red by a region that asks an alignment or to be zero, a length that hangs
/// on the address, or an arena reached after its session's drop.
#[cfg(feature = "object-pool-region")]
#[test]
fn a_sessions_region_starts_anywhere_and_is_free_after_its_drop() {
    let _program = crate::programs::admit();
    use wz_capi_pico::result::Z_EINVAL;
    use wz_capi_pico::session_region::{
        zext_config_get_session_region_size, zext_config_set_session_region,
        zext_session_region_get_state, zext_session_region_state_t,
    };
    /// The bytes of the region: what the session's config takes.
    static BYTES: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn bytes(out: *mut usize) -> ZResult {
        // SAFETY: the storage's own count.
        unsafe { out.write(BYTES.load(Ordering::SeqCst)) };
        Z_OK
    }
    fn state(region: &ProgramStorage) -> zext_session_region_state_t {
        let mut state = zext_session_region_state_t {
            struct_size: size_of::<zext_session_region_state_t>(),
            ..Default::default()
        };
        // SAFETY: a region a config was handed.
        let read = unsafe { zext_session_region_get_state(region.at(), &mut state) };
        assert_eq!(read, Z_OK);
        state
    }
    /// The session `supplied` opens over the first `len` bytes of `region`.
    fn over(
        supplied: &Supplied,
        region: &ProgramStorage,
        len: usize,
    ) -> Result<z_owned_session_t, ZResult> {
        let mut config = supplied.config(LISTEN);
        // SAFETY: a config of this frame and `len` bytes of the test's.
        let named = unsafe {
            zext_config_set_session_region(z_config_loan_mut(&mut config), region.at(), len)
        };
        assert_eq!(named, Z_OK);
        opened(config)
    }
    let supplied = Supplied::new(true);
    let mut config = supplied.config(LISTEN);
    let mut asked = 0;
    // SAFETY: a live config, dropped once, and a live local.
    unsafe {
        let sized = zext_config_get_session_region_size(z_config_loan(&config), &mut asked);
        assert_eq!(sized, Z_OK);
        z_config_drop(z_config_move(&mut config));
    }
    BYTES.store(asked, Ordering::SeqCst);
    for from in [1, 8] {
        let region = ProgramStorage::closed_from(bytes, from);
        // SAFETY: the region is the test's until an open takes it.
        unsafe { region.at().cast::<u8>().write_bytes(0xA5, asked) };
        let refused = over(&supplied, &region, asked - 1).err();
        assert_eq!(refused, Some(Z_EINVAL), "from {from}");
        assert_eq!(state(&region).held_bytes, 0, "from {from}");
        let mut session = over(&supplied, &region, asked).expect("what its config takes holds it");
        assert_eq!(state(&region).held_bytes, asked, "from {from}");
        // SAFETY: a live session.
        let closed = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(closed, Z_OK);
        assert_eq!(
            state(&region).held_bytes,
            asked,
            "a closed session holds on"
        );
        drop_session(session);
        assert_eq!(state(&region).held_bytes, 0, "from {from}");
        // SAFETY: nothing lies in the region.
        unsafe { region.take_back() };
    }
}

/// Bytes lent a history start at any address, hold a sample in what the size call answers there,
/// and are the program's from the call of its release on: during the publisher's or the subscriber's
/// undeclare, and before the refusal of a byte fewer returned. Turned red by a history that asks an
/// alignment, or that reaches the bytes it gave back.
#[cfg(feature = "advanced-lent-storage")]
#[test]
fn a_historys_bytes_start_anywhere_and_are_free_from_their_release() {
    let _program = crate::programs::admit();
    use crate::short_storage::lies_in_what_it_was_told;
    use wz_capi_pico::advanced::{
        ze_advanced_publisher_loan, ze_advanced_publisher_move,
        ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
        ze_advanced_publisher_put, ze_advanced_subscriber_move,
        ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
        ze_owned_advanced_publisher_t, ze_owned_advanced_subscriber_t,
        ze_undeclare_advanced_publisher, ze_undeclare_advanced_subscriber,
    };
    use wz_capi_pico::history_storage::{
        zext_advanced_publisher_options_t, zext_advanced_subscriber_options_t,
        zext_advanced_subscriber_storage_size, zext_declare_advanced_publisher,
        zext_declare_advanced_subscriber, zext_history_storage_size, zext_history_storage_t,
        ZEXT_HISTORY_EVICT_OLDEST,
    };
    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
        z_loaned_sample_t, z_owned_bytes_t, z_session_loan, z_view_keyexpr_from_str,
        z_view_keyexpr_loan, z_view_keyexpr_t,
    };
    unsafe extern "C" fn published(out: *mut usize) -> ZResult {
        // SAFETY: the storage's own count.
        unsafe { zext_history_storage_size(1, 0, out) }
    }
    unsafe extern "C" fn held_back(out: *mut usize) -> ZResult {
        // SAFETY: as above.
        unsafe { zext_advanced_subscriber_storage_size(1, 0, out) }
    }
    unsafe extern "C" fn released(_: *mut c_void, context: *mut c_void) {
        // SAFETY: the test's count, which outlives the history.
        unsafe { (*context.cast_const().cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst) };
    }
    unsafe extern "C" fn hears(_: *const z_loaned_sample_t, _: *mut c_void) {}
    let supplied = Supplied::new(true);
    let session = supplied.session();
    let releases = AtomicUsize::new(0);
    let lent = |bytes, len| zext_history_storage_t {
        bytes,
        len,
        release: Some(released),
        release_context: core::ptr::from_ref(&releases).cast_mut().cast(),
        overflow: ZEXT_HISTORY_EVICT_OLDEST,
        reserved: [0; core::mem::size_of::<usize>() - 1],
    };
    // SAFETY: a live session, values of this frame, and lent bytes that stand until their release.
    unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        let named = z_view_keyexpr_from_str(&mut key, c"demo/storage/history".as_ptr());
        assert_eq!(named, Z_OK);
        lies_in_what_it_was_told(published, |bytes, len| {
            releases.store(0, Ordering::SeqCst);
            let mut options: ze_advanced_publisher_options_t = core::mem::zeroed();
            ze_advanced_publisher_options_default(&mut options);
            options.cache.is_enabled = true;
            let ext = zext_advanced_publisher_options_t {
                storage: lent(bytes, len),
                ..zext_advanced_publisher_options_t::DEFAULT
            };
            let mut publisher: ze_owned_advanced_publisher_t = core::mem::zeroed();
            let declared = zext_declare_advanced_publisher(
                z_session_loan(&session),
                &mut publisher,
                z_view_keyexpr_loan(&key),
                &options,
                &ext,
            );
            if declared == Z_OK {
                let mut payload: z_owned_bytes_t = core::mem::zeroed();
                assert_eq!(z_bytes_copy_from_str(&mut payload, c"".as_ptr()), Z_OK);
                let put = ze_advanced_publisher_put(
                    ze_advanced_publisher_loan(&publisher),
                    z_bytes_move(&mut payload),
                    core::ptr::null_mut(),
                );
                assert_eq!(put, Z_OK);
                assert_eq!(releases.load(Ordering::SeqCst), 0, "held while declared");
                let undeclared =
                    ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher));
                assert_eq!(undeclared, Z_OK);
            }
            assert_eq!(releases.load(Ordering::SeqCst), 1, "answered {declared}");
            declared
        });
        lies_in_what_it_was_told(held_back, |bytes, len| {
            releases.store(0, Ordering::SeqCst);
            let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
            ze_advanced_subscriber_options_default(&mut options);
            let ext = zext_advanced_subscriber_options_t {
                storage: lent(bytes, len),
                ..zext_advanced_subscriber_options_t::DEFAULT
            };
            let mut closure = core::mem::zeroed();
            let none = core::ptr::null_mut();
            assert_eq!(
                z_closure_sample(&mut closure, Some(hears), None, none),
                Z_OK
            );
            let mut subscriber: ze_owned_advanced_subscriber_t = core::mem::zeroed();
            let declared = zext_declare_advanced_subscriber(
                z_session_loan(&session),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                z_closure_sample_move(&mut closure),
                &mut options,
                &ext,
            );
            if declared == Z_OK {
                assert_eq!(releases.load(Ordering::SeqCst), 0, "held while declared");
                let undeclared =
                    ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
                assert_eq!(undeclared, Z_OK);
            }
            assert_eq!(releases.load(Ordering::SeqCst), 1, "answered {declared}");
            declared
        });
    }
    drop_session(session);
}

/// A replay cache starts at any address, keeps its frames there, and gives the program's bytes back at
/// its drop. Turned red by a cache that reads its storage after its drop or writes past it, or one
/// that takes a byte fewer than it said.
#[cfg(feature = "replay-cache")]
#[test]
fn a_replay_caches_bytes_start_anywhere_and_are_free_after_its_drop() {
    let _program = crate::programs::admit();
    use crate::short_storage::lies_in_what_it_was_told;
    use wz_capi_pico::replay_publisher::{
        zext_owned_replay_publisher_t, zext_replay_publisher_drop, zext_replay_publisher_loan,
        zext_replay_publisher_move, zext_replay_publisher_new_in, zext_replay_publisher_record,
        zext_replay_publisher_storage_size, zext_replay_shape_t,
    };
    use wz_capi_pico::{
        z_declare_publisher, z_owned_publisher_t, z_publisher_loan, z_publisher_move,
        z_session_loan, z_undeclare_publisher, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        z_view_keyexpr_t,
    };
    const SHAPE: zext_replay_shape_t = zext_replay_shape_t {
        struct_size: core::mem::size_of::<zext_replay_shape_t>(),
        frame_max: 5,
        depth: 2,
        instances: 1,
    };
    unsafe extern "C" fn cached(out: *mut usize) -> ZResult {
        // SAFETY: the storage's own count.
        unsafe { zext_replay_publisher_storage_size(&SHAPE, out) }
    }
    let supplied = Supplied::new(true);
    let session = supplied.session();
    // SAFETY: a live session, values of this frame, and a cache dropped before each call answers.
    unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        let named = z_view_keyexpr_from_str(&mut key, c"demo/storage/cache".as_ptr());
        assert_eq!(named, Z_OK);
        let mut publisher: z_owned_publisher_t = core::mem::zeroed();
        let on = z_session_loan(&session);
        let key = z_view_keyexpr_loan(&key);
        let declared = z_declare_publisher(on, &mut publisher, key, core::ptr::null());
        assert_eq!(declared, Z_OK);
        lies_in_what_it_was_told(cached, |bytes, len| {
            let mut cache: zext_owned_replay_publisher_t = core::mem::zeroed();
            let made = zext_replay_publisher_new_in(
                &mut cache,
                bytes,
                len,
                on,
                z_publisher_loan(&publisher),
                &SHAPE,
                core::ptr::null_mut(),
            );
            if made != Z_OK {
                return made;
            }
            for at in 0..3 {
                let loan = zext_replay_publisher_loan(&cache);
                let recorded = zext_replay_publisher_record(loan, 0, at, b"frame".as_ptr(), 5);
                assert_eq!(recorded, Z_OK);
            }
            zext_replay_publisher_drop(zext_replay_publisher_move(&mut cache));
            made
        });
        assert_eq!(
            z_undeclare_publisher(z_publisher_move(&mut publisher)),
            Z_OK
        );
    }
    drop_session(session);
}

/// The storage of a supervisor of two streams and cells of eight bytes.
#[cfg(feature = "e2e-supervision")]
unsafe extern "C" fn two_streams(out: *mut usize) -> ZResult {
    // SAFETY: the storage's own count.
    unsafe { wz_capi_pico::stream_supervision::zext_stream_supervisor_storage_size(2, 8, out) }
}

/// A supervisor's table starts at any address, holds each of its streams and what the last of them
/// carried, and is the program's again from the supervisor's drop. Turned red by rows laid at the
/// address given, a cell past the storage, or a supervisor that reads its table after its drop.
#[cfg(feature = "e2e-supervision")]
#[test]
fn a_supervisors_table_starts_anywhere_and_is_free_after_its_drop() {
    use crate::short_storage::lies_in_what_it_was_told;
    use wz_capi_pico::stream_supervision::{
        zext_owned_stream_supervisor_t, zext_stream_supervisor_add, zext_stream_supervisor_drop,
        zext_stream_supervisor_loan, zext_stream_supervisor_loan_mut, zext_stream_supervisor_move,
        zext_stream_supervisor_new_in, zext_stream_supervisor_poll,
        zext_stream_supervisor_received,
    };
    let _program = crate::programs::admit();
    // SAFETY: the supervisor is dropped before each call answers.
    unsafe {
        lies_in_what_it_was_told(two_streams, |bytes, len| {
            let mut supervisor: zext_owned_stream_supervisor_t = core::mem::zeroed();
            let library = core::ptr::null();
            let made = zext_stream_supervisor_new_in(&mut supervisor, bytes, len, 2, 8, 0, library);
            if made != Z_OK {
                return made;
            }
            for sender in 0..2 {
                let mut stream = u32::MAX;
                let setup = zext_stream_supervisor_loan_mut(&mut supervisor);
                let added = zext_stream_supervisor_add(setup, 1_000, 2, sender, true, &mut stream);
                assert_eq!((added, stream), (Z_OK, sender));
                let payload = [0xC3u8; 8];
                assert_eq!(
                    zext_stream_supervisor_received(setup, stream, payload.as_ptr(), 8),
                    Z_OK
                );
            }
            let mut lost = usize::MAX;
            assert_eq!(
                zext_stream_supervisor_poll(zext_stream_supervisor_loan(&supervisor), &mut lost),
                Z_OK
            );
            assert_eq!(lost, 0);
            zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut supervisor));
            made
        });
    }
}

/// A stream supervisor holds the time base it judges by until its drop. Turned red by a supervisor
/// that borrows it, or keeps it.
#[cfg(feature = "e2e-supervision")]
#[test]
fn a_stream_supervisor_holds_its_time_base_until_its_drop() {
    use wz_capi_pico::stream_supervision::{
        zext_owned_stream_supervisor_t, zext_stream_supervisor_drop, zext_stream_supervisor_loan,
        zext_stream_supervisor_move, zext_stream_supervisor_new_in, zext_stream_supervisor_poll,
    };
    let _program = crate::programs::admit();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let table = ProgramStorage::of(two_streams);
        // SAFETY: a storage of this frame, which outlives the supervisor.
        unsafe {
            let mut supervisor: zext_owned_stream_supervisor_t = core::mem::zeroed();
            assert_eq!(
                zext_stream_supervisor_new_in(
                    &mut supervisor,
                    table.at(),
                    table.bytes(),
                    2,
                    8,
                    0,
                    supplied.time().cast(),
                ),
                Z_OK
            );
            supplied.let_go();
            supplied.are_held([true, false, false], "by the supervisor");
            let mut lost = 0;
            assert_eq!(
                zext_stream_supervisor_poll(zext_stream_supervisor_loan(&supervisor), &mut lost),
                Z_OK
            );
            zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut supervisor));
        }
        supplied.are_free();
    }
}

/// A transfer receiver holds the time base it judges silence by until its drop. Turned red by a
/// receiver that borrows it, or keeps it.
#[cfg(all(feature = "transfer-sender", feature = "transfer-receiver"))]
#[test]
fn a_transfer_receiver_holds_its_time_base_until_its_drop() {
    use wz_capi_pico::transfer_receiver::{
        zext_transfer_receiver_drop, zext_transfer_receiver_loan, zext_transfer_receiver_move,
        zext_transfer_receiver_poll,
    };
    let _program = crate::programs::admit();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let mut storage = Vec::new();
        // SAFETY: a storage of this frame, which outlives the receiver.
        unsafe {
            let mut receiver =
                super::transfer_doors::receiver_on(&mut storage, supplied.time().cast());
            supplied.let_go();
            supplied.are_held([true, false, false], "by the receiver");
            let mut ended = 0;
            assert_eq!(
                zext_transfer_receiver_poll(zext_transfer_receiver_loan(&receiver), &mut ended),
                Z_OK
            );
            zext_transfer_receiver_drop(zext_transfer_receiver_move(&mut receiver));
        }
        supplied.are_free();
    }
}

/// A transfer endpoint bound with a time base holds it until its drop, whatever its session runs on.
/// Turned red by a binding that borrows it, or one kept past its endpoint.
#[cfg(all(
    feature = "transfer-endpoint",
    feature = "publication-fallback",
    feature = "face-send-places",
    feature = "link-peer",
    feature = "connectivity"
))]
#[test]
fn a_bound_transfer_endpoint_holds_its_time_base_until_its_drop() {
    let _program = crate::programs::admit();
    use wz_capi_pico::transfer_endpoint::{
        zext_owned_transfer_endpoint_t, zext_transfer_endpoint_bind, zext_transfer_endpoint_drive,
        zext_transfer_endpoint_drop, zext_transfer_endpoint_loan, zext_transfer_endpoint_move,
        zext_transfer_endpoint_new_in, zext_transfer_endpoint_options_t,
        zext_transfer_endpoint_shape_t,
    };
    use wz_capi_pico::z_session_loan;
    /// A protocol of pieces alone, put to the one key of its channel.
    const PROTOCOL: &CStr = cr#"{"name":"streamed","transfer":{
        "layouts":{"part":{"record":[{"name":"id","bytes":1},
            {"name":"bytes","bytes":4},{"name":"from","bytes":4}]}},
        "channels":{"parts":{"layout":"part","classes":{
            "piece":{"roles":{"id":"id","total":"bytes","offset":"from"}}}}}}}"#;
    const PLACE_BYTES: usize = 256;
    /// The header's `zext_transfer_binding_options_t`, which the crate names in its C ABI alone.
    #[repr(C)]
    struct Binding {
        struct_size: usize,
        time_base: *const zext_loaned_time_base_t,
        wake: *const c_void,
        wake_drop: *const c_void,
        wake_context: *mut c_void,
    }
    // The session's own objects, which outlive it.
    let mut under = Supplied::new(true);
    let session = under.session();
    under.let_go();
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let mut storage = [0u8; PLACE_BYTES];
        // SAFETY: a storage of this frame, which outlives the endpoint, and a live session.
        unsafe {
            let shape = zext_transfer_endpoint_shape_t {
                messages: 1,
                receivers: 1,
                places: 1,
                place_bytes: PLACE_BYTES,
                ..zext_transfer_endpoint_shape_t::default()
            };
            let options = zext_transfer_endpoint_options_t {
                me: 7,
                piece_bytes: 64,
                continues: 1,
                ..zext_transfer_endpoint_options_t::default()
            };
            let mut endpoint: zext_owned_transfer_endpoint_t = core::mem::zeroed();
            assert_eq!(
                zext_transfer_endpoint_new_in(
                    &mut endpoint,
                    storage.as_mut_ptr(),
                    storage.len(),
                    &shape,
                    PROTOCOL.as_ptr(),
                    &options,
                    core::ptr::null_mut(),
                ),
                Z_OK
            );
            let binding = Binding {
                struct_size: size_of::<Binding>(),
                time_base: supplied.time(),
                wake: core::ptr::null(),
                wake_drop: core::ptr::null(),
                wake_context: core::ptr::null_mut(),
            };
            let keys = [c"demo/storage/stream".as_ptr()];
            assert_eq!(
                zext_transfer_endpoint_bind(
                    zext_transfer_endpoint_loan(&endpoint),
                    z_session_loan(&session),
                    keys.as_ptr(),
                    keys.len(),
                    core::ptr::from_ref(&binding).cast(),
                    core::ptr::null_mut(),
                ),
                Z_OK
            );
            supplied.let_go();
            supplied.are_held([true, false, false], "by the binding");
            assert_eq!(
                zext_transfer_endpoint_drive(
                    zext_transfer_endpoint_loan(&endpoint),
                    core::ptr::null_mut()
                ),
                Z_OK
            );
            zext_transfer_endpoint_drop(zext_transfer_endpoint_move(&mut endpoint));
        }
        supplied.are_free();
    }
    drop_session(session);
    under.are_free();
}

/// Replay subscribers of two publishers, on a session that holds back what comes before the first
/// answer.
#[cfg(all(
    feature = "replay-cache",
    feature = "e2e-receiver",
    feature = "config-policy"
))]
mod replaying {
    use super::*;
    use crate::short_storage::lies_in_what_it_was_told;
    use wz_capi_pico::closures::{
        zext_closure_replay_sample, zext_closure_replay_sample_move,
        zext_owned_closure_replay_sample_t, zext_replay_sample_t as SampleEvent,
    };
    use wz_capi_pico::config_policy::zext_config_set_policy;
    use wz_capi_pico::e2e_receiver::{
        zext_e2e_receiver_move, zext_e2e_receiver_new, zext_e2e_receiver_options_default,
        zext_e2e_receiver_options_t, zext_owned_e2e_receiver_t,
    };
    use wz_capi_pico::replay_subscriber::{
        zext_owned_replay_subscriber_t, zext_replay_subscriber_drop, zext_replay_subscriber_loan,
        zext_replay_subscriber_move, zext_replay_subscriber_new_in,
        zext_replay_subscriber_options_default, zext_replay_subscriber_options_t,
        zext_replay_subscriber_poll, zext_replay_subscriber_storage_size,
    };
    use wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE;
    use wz_capi_pico::{
        z_session_loan, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    };
    use wz_host_test_support::program_storage::ProgramStorage;

    const PROFILE: &CStr = cr#"{
      "name": "replay-storage",
      "fields": [{"name": "crc", "bytes": 4}, {"name": "counter", "bytes": 2},
                 {"name": "length", "bytes": 2}],
      "crc": {"field": "crc", "width": 32, "poly": "0x1EDC6F41", "init": "0xFFFFFFFF",
              "refin": true, "refout": true, "xorout": "0xFFFFFFFF",
              "cover": ["counter", "length", "@payload"]},
      "length": {"field": "length", "counts": "frame"},
      "counter": {"field": "counter", "max_gap": 3, "timeout_ms": 60000}
    }"#;

    unsafe extern "C" fn on_sample(_: *const SampleEvent, _: *mut c_void) {}

    /// The options of every subscriber here, by the library's own clock.
    fn options() -> zext_replay_subscriber_options_t {
        // SAFETY: a struct of this frame, all zero but its size.
        unsafe {
            let mut options: zext_replay_subscriber_options_t = core::mem::zeroed();
            options.struct_size = size_of::<zext_replay_subscriber_options_t>();
            zext_replay_subscriber_options_default(&mut options);
            options.slot_count = 2;
            options.held_count = 2;
            options.held_cell = 16;
            options.depth = 4;
            options.progress_ms = 100;
            options.round_ms = 1000;
            options
        }
    }

    unsafe extern "C" fn subscribed(out: *mut usize) -> ZResult {
        // SAFETY: the storage's own count.
        unsafe { zext_replay_subscriber_storage_size(&options(), out) }
    }

    /// The session, on `under`'s objects.
    fn session(under: &mut Supplied) -> z_owned_session_t {
        let mut config = under.config(LISTEN);
        for (policy, value) in [
            (c"targeted-query", c"on"),
            (c"replay-reply-shape", c"frame-per-sample"),
            (c"replay-live-before-answer", c"hold-back"),
        ] {
            // SAFETY: a config of this frame.
            let stated = unsafe {
                zext_config_set_policy(
                    z_config_loan_mut(&mut config),
                    policy.as_ptr(),
                    value.as_ptr(),
                )
            };
            // A build that carries one value of a policy names no other.
            assert!(
                stated == Z_OK || stated == Z_ERR_CONFIG_INVALID_VALUE,
                "{policy:?}: {stated}"
            );
        }
        opened(config).expect("the session opens")
    }

    /// The subscriber made in the `len` bytes at `bytes`, which hold it until it is dropped, or the
    /// code of its refusal.
    unsafe fn made(
        session: &z_owned_session_t,
        (bytes, len): (*mut c_void, usize),
        options: &zext_replay_subscriber_options_t,
    ) -> Result<zext_owned_replay_subscriber_t, ZResult> {
        // SAFETY: every pointer is to a live value of this frame, and the storage is the caller's.
        unsafe {
            let mut judging: zext_e2e_receiver_options_t = core::mem::zeroed();
            judging.struct_size = size_of::<zext_e2e_receiver_options_t>();
            zext_e2e_receiver_options_default(&mut judging);
            judging.streams = 1;
            let mut judge: zext_owned_e2e_receiver_t = core::mem::zeroed();
            let none = core::ptr::null_mut();
            assert_eq!(
                zext_e2e_receiver_new(
                    &mut judge,
                    PROFILE.as_ptr(),
                    core::ptr::null(),
                    &judging,
                    none,
                ),
                Z_OK
            );
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"demo/storage/replay".as_ptr()),
                Z_OK
            );
            let mut hears: zext_owned_closure_replay_sample_t = core::mem::zeroed();
            let none = core::ptr::null_mut();
            assert_eq!(
                zext_closure_replay_sample(&mut hears, Some(on_sample), None, none),
                Z_OK
            );
            let mut subscriber: zext_owned_replay_subscriber_t = core::mem::zeroed();
            let answer = zext_replay_subscriber_new_in(
                &mut subscriber,
                bytes,
                len,
                z_session_loan(session),
                z_view_keyexpr_loan(&key),
                c"/ask".as_ptr(),
                zext_e2e_receiver_move(&mut judge),
                zext_closure_replay_sample_move(&mut hears),
                options,
            );
            if answer == Z_OK {
                Ok(subscriber)
            } else {
                Err(answer)
            }
        }
    }

    fn read_and_drop(mut subscriber: zext_owned_replay_subscriber_t) {
        // SAFETY: a live subscriber, dropped once.
        unsafe {
            assert_eq!(
                zext_replay_subscriber_poll(zext_replay_subscriber_loan(&subscriber)),
                Z_OK
            );
            zext_replay_subscriber_drop(zext_replay_subscriber_move(&mut subscriber));
        }
    }

    /// A replay subscriber starts at any address, keeps its publishers and what it holds back there,
    /// and gives the program's bytes back at its drop. Turned red by a subscriber that reads its
    /// storage after its drop or writes past it, or one that takes a byte fewer than it said.
    #[test]
    fn a_replay_subscribers_bytes_start_anywhere_and_are_free_after_its_drop() {
        let _program = crate::programs::admit();
        let mut under = Supplied::new(true);
        let session = session(&mut under);
        under.let_go();
        let lay = |bytes, len| {
            // SAFETY: the subscriber is dropped before this answers.
            match unsafe { made(&session, (bytes, len), &options()) } {
                Ok(subscriber) => {
                    read_and_drop(subscriber);
                    Z_OK
                }
                Err(code) => code,
            }
        };
        // SAFETY: nothing lies in the storage once `lay` answered.
        unsafe { lies_in_what_it_was_told(subscribed, lay) };
        drop_session(session);
        under.are_free();
    }

    /// A replay subscriber holds the time base its rounds run on until its drop, whatever its session
    /// runs on. Turned red by a subscriber that borrows it, or keeps it.
    #[test]
    fn a_replay_subscriber_holds_its_time_base_until_its_drop() {
        let _program = crate::programs::admit();
        // The session's own objects, which outlive it.
        let mut under = Supplied::new(true);
        let session = session(&mut under);
        under.let_go();
        for told in TOLD {
            let mut supplied = Supplied::new(told);
            let storage = ProgramStorage::of(subscribed);
            let mut options = options();
            options.time_base = supplied.time().cast();
            // SAFETY: the storage outlives the subscriber.
            let subscriber =
                unsafe { made(&session, (storage.at(), storage.bytes()), &options) }.expect("made");
            supplied.let_go();
            supplied.are_held([true, false, false], "by the subscriber");
            read_and_drop(subscriber);
            supplied.are_free();
        }
        drop_session(session);
        under.are_free();
    }
}

/// A program of one thread that drops a session while another is open, the peer of its link: the
/// dropped session sent that peer a put it has not read, so it stands, holding what it ran on, and
/// lets go by the drop of the last session at the latest. Turned red by a session that stands past
/// the program's last one; the CONTROL by one that lets go at its drop.
#[cfg(all(
    feature = "single-thread",
    feature = "session-step",
    feature = "config-drive"
))]
#[test]
fn a_session_dropped_beside_another_lets_go_by_the_last_sessions_drop() {
    let _program = crate::programs::admit_sessions(2);
    use wz_capi_pico::drive_mode::{zext_config_set_drive, ZEXT_DRIVE_APPLICATION};
    use wz_capi_pico::session_step::{zext_session_step, zext_session_step_report_t};
    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_move, z_owned_bytes_t, z_put, z_session_loan,
        z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, Z_CONFIG_CONNECT_KEY,
    };
    use wz_capi_pico::{z_config_default, zp_config_insert};
    /// The most steps of both sessions until their link is up, each of which waits for input.
    const STEPS: usize = 256;
    const STEP_MS: u32 = 10;
    /// Whether a link of `session` is up after a step of it.
    unsafe fn up_after_a_step(session: &z_owned_session_t) -> bool {
        let mut report = zext_session_step_report_t::default();
        // SAFETY: a live session, on its drive thread, and a report of this frame.
        let stepped = unsafe { zext_session_step(z_session_loan(session), STEP_MS, &mut report) };
        assert_eq!(stepped, Z_OK);
        report.faces_up > 0
    }
    for told in TOLD {
        let (port, locator) = on_the_loopback();
        let mut supplied = Supplied::new(told);
        let mut config = supplied.config_on_the_host(&locator);
        // SAFETY: configs of this frame and live sessions.
        unsafe {
            assert_eq!(
                zext_config_set_drive(z_config_loan_mut(&mut config), ZEXT_DRIVE_APPLICATION),
                Z_OK
            );
            let first = opened(config).expect("the listener opens");
            supplied.let_go();
            let mut dials: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut dials), Z_OK);
            let loaned = z_config_loan_mut(&mut dials);
            for (key, value) in [
                (MULTICAST_SCOUTING_KEY, c"false"),
                (Z_CONFIG_CONNECT_KEY, locator.as_c_str()),
            ] {
                assert_eq!(zp_config_insert(loaned, key, value.as_ptr()), Z_OK);
            }
            // Its open begins the dial and leaves the rest to the steps, as this thread steps its
            // peer too.
            assert_eq!(zext_config_set_drive(loaned, ZEXT_DRIVE_APPLICATION), Z_OK);
            let second = opened(dials).expect("the dialler opens");
            let up = (0..STEPS).any(|_| {
                let listener = up_after_a_step(&first);
                up_after_a_step(&second) && listener
            });
            assert!(up, "the link came up in {STEPS} steps");
            // What has the close wait for its peer: one sent nothing of the program's is not.
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"demo/storage/stands".as_ptr()),
                Z_OK
            );
            let mut payload: z_owned_bytes_t = core::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"put".as_ptr()), Z_OK);
            assert_eq!(
                z_put(
                    z_session_loan(&first),
                    z_view_keyexpr_loan(&key),
                    z_bytes_move(&mut payload),
                    core::ptr::null()
                ),
                Z_OK
            );
            drop_session(first);
            supplied.are_held([true, true, false], "CONTROL: by the session that stands");
            drop_session(second);
        }
        supplied.are_free();
        drop(port);
    }
}

/// A table's drop may give the storage to another object at once: the time base made there is a live
/// one, read through its own table, and told of in its turn. Turned red by a drop called before the
/// library is done with the storage, which would write over the object just made.
#[test]
fn a_drop_may_give_its_storage_to_another_object() {
    let _program = crate::programs::admit();
    struct Again {
        storage: ProgramStorage,
        next: Mutex<Option<zext_owned_time_base_t>>,
        drops: AtomicUsize,
    }
    unsafe extern "C" fn reads(_: *mut c_void) -> u64 {
        7
    }
    unsafe extern "C" fn again(context: *mut c_void) {
        // SAFETY: the test's own, which outlives both objects.
        let this = unsafe { &*context.cast_const().cast::<Again>() };
        if this.drops.fetch_add(1, Ordering::SeqCst) == 0 {
            *this.next.lock().unwrap() = Some(laid(this));
        }
    }
    fn laid(this: &Again) -> zext_owned_time_base_t {
        let calls = zext_time_base_t {
            struct_size: size_of::<zext_time_base_t>(),
            context: core::ptr::from_ref(this).cast_mut().cast(),
            now_ns: Some(reads),
            drop: Some(again),
        };
        // SAFETY: a zeroed handle is the gravestone; the storage holds no object now.
        unsafe {
            let mut made: zext_owned_time_base_t = core::mem::zeroed();
            assert_eq!(
                zext_time_base_new_in(&mut made, this.storage.at(), this.storage.bytes(), &calls),
                Z_OK
            );
            made
        }
    }
    let this = Again {
        storage: ProgramStorage::of(zext_time_base_storage_size),
        next: Mutex::new(None),
        drops: AtomicUsize::new(0),
    };
    let mut first = laid(&this);
    // SAFETY: handles of this frame, each dropped once, and a config of this frame.
    unsafe {
        zext_time_base_drop(zext_time_base_move(&mut first));
        assert_eq!(this.drops.load(Ordering::SeqCst), 1);
        let mut second = this.next.lock().unwrap().take().expect("laid in the drop");
        let mut config = listening(LISTEN);
        assert_eq!(
            zext_config_set_time_base(z_config_loan_mut(&mut config), zext_time_base_loan(&second)),
            Z_OK
        );
        zext_time_base_drop(zext_time_base_move(&mut second));
        assert_eq!(this.drops.load(Ordering::SeqCst), 1, "the config holds it");
        drop_config(config);
        assert_eq!(this.drops.load(Ordering::SeqCst), 2);
    }
}

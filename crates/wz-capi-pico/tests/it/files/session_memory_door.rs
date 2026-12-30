// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The worst-case memory of a session through its C doors (`zext_session_get_memory`,
//! `zext_session_get_memory_row`): a session that listens and one that dials it.
//!
//! What is held: the total is the sum of the rows, each its count times its entry; the session's
//! rows are the engine's, the state first, each table counted as the session's limits count it; a
//! session that dials holds the buffers of one link, and a listener those of as many as its engine
//! admits; a row past the last and the null arguments are refused by name. With the document door,
//! a session opened with a document that lowers the batch size reports its link's buffers at the
//! lowered size, and not at the build's. That the rows add up to what an open took of the host is
//! held where the host is asked (`tests/system/files/region_pages.rs`) and by the engine's own tests.
//!
//! The sessions are of the simulated world (`crate::world`), the dialler reaching the listener
//! over streams of the program's transport (`crate::streams`): the report is the subject, and no
//! socket of the host is opened.

#![cfg(all(
    feature = "session-memory",
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::CStr;
use std::sync::Arc;

use wz_capi_pico::result::Z_EINVAL;
use wz_capi_pico::session_memory::{
    zext_session_get_memory, zext_session_get_memory_row, zext_session_memory_row_t,
    zext_session_memory_t,
};
use wz_capi_pico::{
    z_config_default, z_loaned_session_t, z_owned_config_t, z_session_loan, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_ERR_NULL, Z_OK,
};
use wz_session_core::caps;
use wz_session_core::key_arena::KeySpace;
use wz_session_core::limits::SessionLimits;

use crate::streams::Streams;
use crate::world::{Node, World};

/// A session of `world` with the streams' locator under `key`: the listener, or the session
/// that dials it.
unsafe fn open_role(world: &World, streams: &Arc<Streams>, key: u8) -> Node {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    streams.carry(&mut cfg);
    streams
        .open_with(world, &mut cfg, &[(key, Streams::LOCATOR)])
        .expect("the session opens")
}

/// One row as the door reports it, its strings read back.
#[derive(Debug)]
struct Row {
    part: String,
    basis: String,
    door: zext_session_memory_row_t,
}

unsafe fn report(session: *const z_loaned_session_t) -> (zext_session_memory_t, Vec<Row>) {
    let mut summary = zext_session_memory_t::default();
    assert_eq!(zext_session_get_memory(session, &mut summary), Z_OK);
    let rows = (0..summary.rows)
        .map(|index| {
            let mut door: zext_session_memory_row_t = std::mem::zeroed();
            door.struct_size = std::mem::size_of::<zext_session_memory_row_t>();
            assert_eq!(zext_session_get_memory_row(session, index, &mut door), Z_OK);
            Row {
                part: CStr::from_ptr(door.part).to_str().unwrap().to_owned(),
                basis: CStr::from_ptr(door.basis).to_str().unwrap().to_owned(),
                door,
            }
        })
        .collect();
    (summary, rows)
}

/// Holds that all `summary` counts is committed but, where the build commits a session's block in
/// parts, the bytes of its keys no key has reached, those of its advanced caches no sample has, the
/// places of its advanced entities none was declared in, the rows its peers share, and its links'
/// unsent replies and receive buffers, less the pages each shares with what lies beside it. What each face is kept of the peers' rows is committed:
/// how many they are is the engine's own to hold (`late_rows`), and here they are the lesser part.
fn all_but_the_far_keys_and_the_shared_rows_is_committed(
    summary: &zext_session_memory_t,
    rows: &[Row],
) {
    const PAGE: usize = 4096;
    let in_parts = cfg!(any(feature = "commit-rows", windows, wz_commit_faults));
    let near = KeySpace::near_bytes(caps::KEY_ARENA_BYTES);
    let far = if in_parts {
        caps::KEY_ARENA_BYTES - near
    } else {
        0
    };
    let pools: usize = if in_parts {
        rows.iter()
            .filter(|row| {
                [
                    "peer alias pool",
                    "peer declaration pools",
                    "peer interest pool",
                ]
                .contains(&row.part.as_str())
            })
            .map(|row| row.door.total_bytes)
            .sum()
    } else {
        0
    };
    let advanced: usize = if in_parts {
        rows.iter()
            .filter(|row| row.basis.contains("ADVANCED"))
            .map(|row| row.door.total_bytes)
            .sum()
    } else {
        0
    };
    let of_links = |part: &str| -> usize {
        rows.iter()
            .filter(|row| in_parts && row.part == part)
            .map(|row| row.door.total_bytes)
            .sum()
    };
    let replies = of_links("unsent replies");
    let received = of_links("link receive buffers") + of_links("link receive heads");
    let waiting = summary.total_bytes - summary.committed_bytes;
    assert!(
        waiting <= far + advanced + pools + replies + received
            && waiting + 8 * PAGE >= far + advanced + pools / 2 + replies,
        "{waiting} bytes wait of {far} of the keys, {advanced} of the caches and the advanced \
         entities, {pools} of the peers' rows, {replies} of the links' unsent replies and \
         {received} of their receive buffers: {summary:?}"
    );
}

fn row<'a>(rows: &'a [Row], part: &str) -> &'a Row {
    rows.iter()
        .find(|row| row.part == part)
        .unwrap_or_else(|| panic!("the report has no {part:?}"))
}

/// Opens a listener and a session that dials it, runs `check` on both, and lets them go.
fn with_two_sessions(check: impl FnOnce(*const z_loaned_session_t, *const z_loaned_session_t)) {
    let world = World::new();
    let streams = Streams::new();
    unsafe {
        let listener = open_role(&world, &streams, Z_CONFIG_LISTEN_KEY);
        let dialer = open_role(&world, &streams, Z_CONFIG_CONNECT_KEY);
        check(z_session_loan(&*listener), z_session_loan(&*dialer));
        world.close(dialer);
        world.close(listener);
    }
}

/// Each row is also printed, so a run with `--nocapture` under a build's limits is the table of
/// what that build's open reserves, row by row, which the heap cells of the parity matrix are read
/// against.
#[test]
fn the_total_is_the_sum_of_the_rows() {
    let _program = crate::programs::admit();
    with_two_sessions(|listener, dialer| {
        for (role, session) in [("listener", listener), ("dialer", dialer)] {
            let (summary, rows) = unsafe { report(session) };
            let mut sum = 0usize;
            for row in &rows {
                let door = &row.door;
                eprintln!(
                    "session memory {role}: {} ({}): {} x {} = {}",
                    row.part, row.basis, door.count, door.entry_bytes, door.total_bytes
                );
                assert!(door.bounded, "{row:?}");
                assert_eq!(door.total_bytes, door.count * door.entry_bytes, "{row:?}");
                sum += door.total_bytes;
            }
            eprintln!(
                "session memory {role}: total {}, committed {}",
                summary.total_bytes, summary.committed_bytes
            );
            assert_eq!(summary.total_bytes, sum);
            // The build guarantees every row of a table.
            all_but_the_far_keys_and_the_shared_rows_is_committed(&summary, &rows);
            assert!(summary.bounded);
            assert_eq!(summary.enforced, rows.iter().all(|row| row.door.enforced));
        }
    });
}

/// The session's rows are its engine's: its state, once and sized by no limit, then each table the
/// engine keeps, as many rows of it as the limits the session opened under admit, and the place of
/// its handle among the ABI's. Turned red by a report that prices a table the engine does not
/// open, or that reads a count off anything but the session's own.
#[test]
fn the_rows_are_the_engines_for_the_limits_the_session_opened_under() {
    let _program = crate::programs::admit();
    with_two_sessions(|_listener, dialer| {
        let (_, rows) = unsafe { report(dialer) };
        let state = &rows[0];
        assert_eq!(
            (state.part.as_str(), state.basis.as_str(), state.door.count),
            ("session state", "", 1)
        );
        // A config that states no limit opens at the build's values, as every session of the ABI
        // does.
        assert_eq!(
            row(&rows, "declared key expressions").door.count,
            caps::MAX_DECLARED_KEYEXPRS
        );
        if cfg!(feature = "query") {
            let gets = row(&rows, "pending queries");
            assert_eq!(gets.door.count, caps::MAX_PENDING_QUERIES);
            assert!(gets.door.enforced, "a get past them is refused");
        }
        assert_eq!(row(&rows, "session keys").door.count, caps::KEY_ARENA_BYTES);
        assert!(
            rows.iter()
                .any(|row| row.part == "ABI places" && row.basis.is_empty() && row.door.count == 1),
            "the session's own place is among the ABI's"
        );
    });
}

#[test]
fn a_dialling_session_holds_one_link_and_a_listener_its_engines_bound() {
    let _program = crate::programs::admit();
    with_two_sessions(|listener, dialer| {
        let (_, dialled) = unsafe { report(dialer) };
        // A config that states no limit opens at the build's values.
        let limits = SessionLimits::BUILD;
        let batch = limits.pico_unicast_batch_bytes();
        let transmit = row(&dialled, "link transmit slots");
        assert_eq!(
            (transmit.door.count, transmit.door.entry_bytes),
            (1, wz_capi_coop::arena::LINK_TX_SLOTS * batch)
        );
        let message = limits
            .pico_frag_max_bytes()
            .most()
            .expect("the build bounds a rejoined message");
        // Its links are streams (`tcp/`), whose slots hold the whole batch.
        let chains = wz_capi_coop::arena::link_buffers(
            1,
            u16::try_from(batch).expect("a batch is a u16"),
            true,
            &limits,
        )
        .expect("the build's batch and pools")
        .chains;
        let reassembly = row(&dialled, "reassembly buffers");
        assert_eq!(
            (reassembly.door.count, reassembly.door.entry_bytes),
            (chains, message)
        );
        // The cooperative engine's table is every chain its links claim at once, a pair for each
        // link, so the row's basis is what counts the links.
        assert!(
            chains >= 2,
            "{chains} chains: a pair for the dial role's link"
        );
        assert!(
            reassembly
                .basis
                .starts_with("MAX_FACES + MAX_ACCEPT_PENDING"),
            "{}",
            reassembly.basis
        );
        let buffer = row(&dialled, "link receive buffers");
        assert_eq!(
            (buffer.door.count, buffer.door.entry_bytes),
            (1, wz_capi_coop::arena::LINK_RX_BATCHES * batch)
        );

        let (_, listened) = unsafe { report(listener) };
        let reassembly = row(&listened, "reassembly buffers");
        // The listener dials nothing: its links are its faces and the links in their handshake,
        // and the one table they claim of is the session's, which holds every link's pair.
        let faces = wz_capi_coop::arena::admitted_faces(&limits).expect("the build's faces");
        let handshakes =
            wz_capi_coop::arena::admitted_handshakes(&limits).expect("the build's handshakes");
        let shared = wz_capi_coop::arena::link_buffers(
            faces + handshakes,
            u16::try_from(batch).expect("a batch is a u16"),
            true,
            &limits,
        )
        .expect("the build's batch and pools")
        .chains;
        assert!(
            chains * faces <= shared,
            "one table, {shared} chains, a pair for each of the {faces} faces and more"
        );
        assert_eq!(
            (reassembly.door.bounded, reassembly.door.count),
            (true, shared),
            "a listener's links claim of the session's one table"
        );
        // The listener's links read and encode into buffers of the advertised batch; where
        // they share a receive pool, the pool's and not one for each of its faces.
        let (receive, transmit) = (
            row(&listened, "link receive buffers"),
            row(&listened, "link transmit slots"),
        );
        assert_eq!(
            (receive.door.entry_bytes, transmit.door.entry_bytes),
            (
                wz_capi_coop::arena::LINK_RX_BATCHES * batch,
                wz_capi_coop::arena::LINK_TX_SLOTS * batch
            )
        );
        if wz_capi_coop::arena::LINKS_SHARE_POOLS {
            assert!(receive.door.count <= limits.rx_pool_buffers());
            assert!(
                receive.door.total_bytes
                    <= limits.rx_pool_buffers() * wz_capi_coop::arena::LINK_RX_BATCHES * batch,
                "the links' receive buffers are the pool's bytes"
            );
        }
    });
}

#[test]
fn a_row_past_the_last_and_null_arguments_are_refused() {
    let _program = crate::programs::admit();
    with_two_sessions(|_listener, dialer| unsafe {
        let mut summary = zext_session_memory_t::default();
        assert_eq!(zext_session_get_memory(dialer, &mut summary), Z_OK);
        let mut out: zext_session_memory_row_t = std::mem::zeroed();
        out.struct_size = std::mem::size_of::<zext_session_memory_row_t>();
        out.entry_bytes = 7;
        assert_eq!(
            zext_session_get_memory_row(dialer, summary.rows, &mut out),
            Z_EINVAL
        );
        assert_eq!(out.entry_bytes, 7, "a refused row leaves out as it was");
        assert_eq!(
            zext_session_get_memory(dialer, std::ptr::null_mut()),
            Z_ERR_NULL
        );
        assert_eq!(
            zext_session_get_memory(std::ptr::null(), &mut summary),
            Z_ERR_NULL
        );
        assert_eq!(
            zext_session_get_memory_row(dialer, 0, std::ptr::null_mut()),
            Z_ERR_NULL
        );
        assert_eq!(
            zext_session_get_memory_row(std::ptr::null(), 0, &mut out),
            Z_ERR_NULL
        );
    });
}

/// A batch size no deployment states: under the build's, so the lowered report is told apart.
#[cfg(feature = "config-document")]
const LOWERED_BATCH_BYTES: usize = 1031;

/// A session opened with a document that lowers `PICO_UNICAST_BATCH_BYTES` reports its link's
/// buffers at the lowered size, as the snapshot its open resolved holds it; its tables are the
/// build's still. A build whose domain keeps the
/// batch size to its own value refuses the document at the door, by name.
#[cfg(feature = "config-document")]
#[test]
fn a_document_that_lowers_the_batch_size_is_the_batch_the_report_counts() {
    let _program = crate::programs::admit();
    use std::ffi::CString;
    use wz_capi_pico::config_policy::zext_config_apply_document;
    use wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE;
    use wz_capi_pico::{z_config_drop, z_config_loan_mut, z_config_move, zp_config_insert};

    // The document states its limit over the build's values the session would open at without it.
    let mut lowered = SessionLimits::BUILD;
    let selectable = lowered
        .select_pico_unicast_batch_bytes(LOWERED_BATCH_BYTES)
        .is_ok();
    let world = World::new();
    let streams = Streams::new();
    unsafe {
        let listener = open_role(&world, &streams, Z_CONFIG_LISTEN_KEY);
        let document = CString::new(format!(
            "{{ zext: {{ limits: {{ PICO_UNICAST_BATCH_BYTES: {LOWERED_BATCH_BYTES} }} }} }}"
        ))
        .unwrap();
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_CONNECT_KEY,
                Streams::LOCATOR.as_ptr()
            ),
            Z_OK
        );
        let stated = zext_config_apply_document(z_config_loan_mut(&mut cfg), document.as_ptr());
        if !selectable {
            assert_eq!(stated, Z_ERR_CONFIG_INVALID_VALUE);
            z_config_drop(z_config_move(&mut cfg));
            world.close(listener);
            return;
        }
        assert_eq!(stated, Z_OK);
        streams.carry(&mut cfg);
        let dialer = world.open(&mut cfg).expect("the dialler opens");
        let (_, at_build) = report(z_session_loan(&*listener));
        let (_, rows) = report(z_session_loan(&*dialer));

        // Each buffer holds as many batches as the build's ring or receive buffer is built for.
        for (part, batches) in [
            ("link transmit slots", wz_capi_coop::arena::LINK_TX_SLOTS),
            ("link receive buffers", wz_capi_coop::arena::LINK_RX_BATCHES),
        ] {
            // Where the open places its buffers it lays each at the arena's alignment.
            let entry = row(&rows, part).door.entry_bytes;
            let bytes = batches * LOWERED_BATCH_BYTES;
            let laid = bytes.next_multiple_of(wz_session_core::bounded::ARENA_ALIGN);
            assert!([bytes, laid].contains(&entry), "{part}: {entry}");
            // The listener, opened with no document, still counts them at the build's size.
            assert_eq!(
                row(&at_build, part).door.entry_bytes,
                batches * SessionLimits::BUILD.pico_unicast_batch_bytes(),
                "{part}"
            );
        }
        let gets = |rows: &[Row]| {
            rows.iter()
                .find(|row| row.part == "pending queries")
                .map(|row| (row.door.count, row.door.entry_bytes))
        };
        assert_eq!(gets(&rows), gets(&at_build), "the document states no table");

        world.close(dialer);
        world.close(listener);
    }
}

/// The declaration of an advanced subscriber commits the few pages it writes, however long the bytes
/// it holds samples back in are, and one in a place a subscriber gave back commits none. Turned red by
/// a declaration that commits the bytes it may hold samples back in.
#[cfg(all(
    feature = "advanced",
    any(feature = "commit-rows", windows, wz_commit_faults)
))]
#[test]
fn an_advanced_subscribers_declaration_commits_the_few_pages_it_writes() {
    use wz_capi_pico::advanced::{
        ze_advanced_subscriber_move, ze_advanced_subscriber_options_default,
        ze_declare_advanced_subscriber, ze_owned_advanced_subscriber_t,
        ze_undeclare_advanced_subscriber,
    };
    use wz_capi_pico::{
        z_closure_sample, z_closure_sample_move, z_loaned_sample_t, z_view_keyexpr_from_str,
        z_view_keyexpr_loan,
    };
    let _program = crate::programs::admit();
    /// More than one declaration writes, and far less than the bytes it holds samples back in.
    const MOST: usize = 64 * 1024;
    const { assert!(caps::ADVANCED_SUBSCRIBER_PENDING_BYTES >= 4 * MOST) };
    unsafe extern "C" fn unheard(_: *const z_loaned_sample_t, _: *mut std::ffi::c_void) {}
    with_two_sessions(|_, session| {
        // SAFETY: the session is open for the closure's length, and each handle is this frame's.
        let committed = || unsafe { report(session) }.0.committed_bytes;
        // SAFETY: as above.
        let declare = || unsafe {
            let mut key = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"probe/held".as_ptr()),
                Z_OK
            );
            let mut options = std::mem::zeroed();
            ze_advanced_subscriber_options_default(&mut options);
            options.recovery.is_enabled = true;
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, Some(unheard), None, std::ptr::null_mut()),
                Z_OK
            );
            let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
            assert_eq!(
                ze_declare_advanced_subscriber(
                    session,
                    &mut subscriber,
                    z_view_keyexpr_loan(&key),
                    z_closure_sample_move(&mut closure),
                    &mut options,
                ),
                Z_OK
            );
            subscriber
        };
        let mut held = vec![committed()];
        let mut subscribers: Vec<_> = (0..3)
            .map(|_| {
                let subscriber = declare();
                held.push(committed());
                subscriber
            })
            .collect();
        eprintln!("session memory: {held:?} bytes committed, before and after each declaration");
        assert!(
            held.windows(2).all(|of| of[1] - of[0] <= MOST),
            "{held:?}: a declaration commits at most {MOST}"
        );
        let mut last = subscribers.pop().expect("three were declared");
        // SAFETY: the subscriber is this frame's, given up by this call.
        let gone =
            unsafe { ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut last)) };
        assert_eq!(gone, Z_OK);
        subscribers.push(declare());
        assert_eq!(committed(), held[3], "the pages of the place given back");
        for mut subscriber in subscribers {
            // SAFETY: as above.
            let gone = unsafe {
                ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber))
            };
            assert_eq!(gone, Z_OK);
        }
    });
}

/// A session opened with a document that guarantees one row of each table reports what it reserved
/// and, apart, the less it committed; the listener opened with no document commits every row.
/// Turned red by a limit the open does not read, or by a report that states the reserved bytes as committed.
#[cfg(all(feature = "config-document", feature = "commit-rows"))]
#[test]
fn a_document_that_guarantees_one_row_leaves_the_rest_to_commit() {
    let _program = crate::programs::admit();
    use std::ffi::CString;
    use wz_capi_pico::config_policy::zext_config_apply_document;
    use wz_capi_pico::{z_config_loan_mut, zp_config_insert};

    let world = World::new();
    let streams = Streams::new();
    unsafe {
        let listener = open_role(&world, &streams, Z_CONFIG_LISTEN_KEY);
        let document = CString::new("{ zext: { limits: { OPEN_COMMITTED_ROWS: 1 } } }").unwrap();
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_CONNECT_KEY,
                Streams::LOCATOR.as_ptr()
            ),
            Z_OK
        );
        assert_eq!(
            zext_config_apply_document(z_config_loan_mut(&mut cfg), document.as_ptr()),
            Z_OK
        );
        streams.carry(&mut cfg);
        let dialer = world.open(&mut cfg).expect("the dialler opens");
        let (whole, rows) = report(z_session_loan(&*listener));
        let (kept, _) = report(z_session_loan(&*dialer));
        all_but_the_far_keys_and_the_shared_rows_is_committed(&whole, &rows);
        let waiting = |memory: &zext_session_memory_t| memory.total_bytes - memory.committed_bytes;
        assert!(
            kept.committed_bytes > 0 && waiting(&kept) > waiting(&whole),
            "{kept:?}"
        );
        world.close(dialer);
        world.close(listener);
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The process's table of engines with the build's `ENGINE_ROWS` rows held, under the build's
//! storage policy: on the fixed policy one more open is refused before it reserves anything, and
//! with a row let go of an open goes on past the rows; on the heap policy the count bounds nothing,
//! and opens go on past it, each on a row of the heap. Then the table held to one session: each
//! open refused gives its row back, on either policy. The table is the process's, so it is filled
//! and held in a binary of its own, by this one test. A build that keeps no table (`engine-rows`
//! off, which the default build has on) has none of this: `no_engine_rows.rs` reads it.
#![cfg(feature = "engine-rows")]

use wz_test_panics as _;

use std::alloc::Layout;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicUsize, Ordering};

use wz_capi_coop::arena::{
    admitted_faces, admitted_handshakes, AnyMemory, ArenaMemory, HeldPlaces, OpenStorage, PlanFrom,
    PlanShape,
};
use wz_capi_coop::open_source::{Counted, OpenInput, RowText};
use wz_capi_coop::{CoopConfig, EngineHold, OpenAsks, OpenError, OpenKeyIds, RowClaim, Session};
use wz_runtime_posix::host;
use wz_session_core::caps;
use wz_session_core::limits::SessionLimits;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::session_init_params::{KeepAliveConf, LinkRxConf, TxQueueConf};
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::WhatAmI;

const LOOPBACK: [u8; 4] = [127, 0, 0, 1];

/// A loopback port nothing answers a session on.
const NOTHING_ANSWERS: &str = "tcp/127.0.0.1:9";

/// The host's links, counted as the engine's sessions count the parts of a link, read as the one
/// type the engine composes of them and waited for by their owner, as the engine opens over them.
type HostLinks = <<host::Links<wz_capi_coop::LinkCount> as wz_capi_coop::ComposedLinks>::Closed as wz_capi_coop::ComposedLinks>::Drawing<host::Entropy>;
type Engine = Session<HostLinks, host::Clock>;

/// The arenas the allocator gave and was not given back.
static OUT: AtomicUsize = AtomicUsize::new(0);

/// The allocator, counting the arenas it gives.
struct Counting;

impl ArenaMemory for Counting {
    fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
        // SAFETY: the layout is not of zero bytes, which the trait's contract rules out.
        let base = NonNull::new(unsafe { std::alloc::alloc(layout) })?;
        OUT.fetch_add(1, Ordering::SeqCst);
        Some(base)
    }

    unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
        OUT.fetch_sub(1, Ordering::SeqCst);
        // SAFETY: the caller's: the allocator gave `base` for `layout`, given back once.
        unsafe { std::alloc::dealloc(base.as_ptr(), layout) }
    }
}

/// A client's config that dials [`NOTHING_ANSWERS`], given a tenth of a second to.
fn config() -> (CoopConfig, OpenAsks) {
    let limits = SessionLimits::defaults();
    (
        CoopConfig {
            persistence: wz_capi_coop::OpenPersistence::default(),
            whatami: WhatAmI::Client,
            batch_size: 1024,
            lease_ms: 10_000,
            keep_alive: KeepAliveConf::PICO,
            sn_resolution: wz_session_core::policy::SnResolution::default(),
            link_rx: LinkRxConf::default(),
            tx_queue: TxQueueConf::pico_of_snapshot(&SessionPolicy::defaults(), &limits),
            timeouts: SessionTimeouts::spec_defaults(),
            open_timeout_ms: 100,
            redial_ms: None,
            reconnect: wz_capi_coop::Reconnect::AT_ONCE,
            dial_from: wz_capi_coop::DialFrom::Listed,
            idle_wait_ms: 10,
            listen: Counted::default(),
            accept_pending: admitted_handshakes(&limits).expect("the build admits its own value"),
            listen_shares: Default::default(),
            max_faces: admitted_faces(&limits).expect("the build admits its own value"),
            groups: 0,
            initial_final: wz_capi_coop::InitialFinal::NO_LINK,
            reply_keys: Default::default(),
            wire_dialect: Default::default(),
            liveliness_to_self: None,
            interest_timeout: None,
            gossip: None,
            node: None,
            node_at_south: None,
            transport_mode: None,
            lease_beside_read: None,
            region: None,
            traffic_policy: None,
            shared_memory: None,
            peer_slots: None,
            stats: None,
        },
        OpenAsks {
            endpoints: Counted::of([NOTHING_ANSWERS]),
            dial_set: wz_capi_coop::DialSet::FirstAnswering,
            zid: Some(SessionZid::from_array([0xe1; 4])),
            owned_address: None,
            clock_moves: None,
            node_clock: None,
            process_rows: wz_session_core::process_limits::ProcessRows::BUILD,
            namespace: None,
            compression: None,
            usrpwd: None,
            pubkey: None,
            handshake_offer: None,
            max_links: None,
            scout_answer: None,
            sample_judge: None,
        },
    )
}

/// An open of [`config`] by the region its config lays out, its arena from [`Counting`].
fn open() -> Result<EngineHold<Engine>, OpenError> {
    open_in(AnyMemory::of(&Counting))
}

/// Memory with no arena to give: an open over it is refused once it has claimed its row, before
/// its engine is made.
struct NoMemory;

impl ArenaMemory for NoMemory {
    fn reserve(&self, _layout: Layout) -> Option<NonNull<u8>> {
        None
    }

    unsafe fn release(&self, _base: NonNull<u8>, _layout: Layout) {}
}

/// An open of [`config`] by the region its config lays out, its arena from `memory`.
fn open_in(memory: AnyMemory) -> Result<EngineHold<Engine>, OpenError> {
    let (config, asks) = config();
    let regions = Engine::open_regions(
        SessionLimits::defaults(),
        [Ok(PlanShape::of(&config, &asks, &[]))],
        HeldPlaces::NONE,
    );
    assert_eq!(regions.refused(), None, "the build lays the config out");
    Engine::assemble(
        host::Links::new(LOOPBACK, host::TcpDial::DEFAULT)
            .counted_by::<wz_capi_coop::LinkCount>()
            .waited_by_owner()
            .closed()
            .drawing(),
        host::Clock,
        host::Entropy,
        OpenInput::of(
            config,
            asks,
            &mut core::mem::MaybeUninit::uninit(),
            &SessionLimits::defaults(),
            &[RowText::of(NOTHING_ANSWERS)],
            &[],
        ),
        SessionPolicy::defaults(),
        OpenKeyIds::none(),
        OpenStorage {
            memory,
            plan: PlanFrom::Regions {
                regions: Box::leak(Box::new(regions)),
                at: 0,
            },
        },
    )
    .and_then(Engine::open_assembled)
}

/// The opens past the build's `ENGINE_ROWS` rows, held all at once. On the fixed policy the
/// table holds that many and no more: an open is refused with `NoEngineRow` and reserves no
/// arena, and with one row let go of the same open goes on past the rows. On the heap policy a row
/// past the count is one more of the heap, and eleven opens past it go on, as zenoh-pico opens a
/// session wherever its heap has room. Either way an open that goes on reaches the refusal of the
/// endpoint it dials, which nothing answers, gives its arena back and lets its row go again, for
/// the next claim. Turned red by an open that takes no row, takes one past a fixed table, is
/// refused past the count on the heap policy, reserves its arena before it is refused, or keeps
/// the row of an open that failed.
fn an_open_past_the_builds_rows_is_refused_only_where_the_storage_policy_is_fixed() {
    let mut held: Vec<RowClaim> = std::iter::from_fn(RowClaim::take)
        .take(caps::ENGINE_ROWS + 1)
        .collect();
    let opens = if wz_session_core::bounded::ENFORCES_CAPACITY {
        assert_eq!(held.len(), caps::ENGINE_ROWS, "every row is held once");
        assert_eq!(open().err(), Some(OpenError::NoEngineRow));
        assert_eq!(
            OUT.load(Ordering::SeqCst),
            0,
            "the refused open reserved no arena"
        );
        drop(held.pop().expect("a row at least"));
        1
    } else {
        assert_eq!(
            held.len(),
            caps::ENGINE_ROWS + 1,
            "the heap gives a row past the build's count"
        );
        11
    };
    for _ in 0..opens {
        let past = open().err();
        assert!(
            past.is_some() && past != Some(OpenError::NoEngineRow),
            "the open goes past the rows: {past:?}"
        );
        assert_eq!(
            OUT.load(Ordering::SeqCst),
            0,
            "the failed open gave its arena back"
        );
    }
    let again = RowClaim::take().expect("the failed open let its row go");
    drop(again);
    drop(held);
}

/// With the table held to one session, the row the count leaves is taken by each open in turn: an
/// open refused before its engine is made (no arena to give) lets go of its claim, and an open
/// refused once its engine is made (the endpoint nothing answers) vacates the row with its engine's
/// drop, so none is refused for want of a row and the count is let go of after with no row held.
/// On the heap policy a table held to no count takes a row of the heap for an open whose row was
/// kept, so only a count shows the row kept. Turned red by a claim let go of unfilled that leaves
/// its row claimed (`let_go_unfilled` in the drop of `RowClaim`), or an engine whose drop leaves
/// it in its row (`self.reach.clear()` in the drop of `Session`).
fn a_refused_open_gives_its_row_back_on_either_policy() {
    assert_eq!(RowClaim::hold_to(1), Ok(()), "no row is held or claimed");
    assert!(
        matches!(
            open_in(AnyMemory::of(&NoMemory)).err(),
            Some(OpenError::Arena(_))
        ),
        "the open is refused before its engine is made"
    );
    for _ in 0..2 {
        let refused = open().err();
        assert!(
            refused.is_some() && refused != Some(OpenError::NoEngineRow),
            "the one row is taken again: {refused:?}"
        );
        assert_eq!(
            OUT.load(Ordering::SeqCst),
            0,
            "the failed open gave its arena back"
        );
    }
    assert!(
        RowClaim::let_go_of_count(),
        "no open left its row held or claimed"
    );
}

/// The two readings of the process's table, in turn: the first lets every row go before the
/// second holds the table to a count, which a row held anywhere refuses.
#[test]
fn the_process_table_bounds_the_opens_by_policy_and_takes_back_a_refused_opens_row() {
    an_open_past_the_builds_rows_is_refused_only_where_the_storage_policy_is_fixed();
    a_refused_open_gives_its_row_back_on_either_policy();
}

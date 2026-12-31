// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A build that keeps no table of engines (`engine-rows` off) claims no row at an open: more
//! engines than the build's `ENGINE_ROWS` are made and held at once, on either storage policy, and
//! each one's drop gives its arena back. On the fixed policy (`session-fixed-storage`) a build that
//! keeps the table refuses the engine past its rows (`engine_rows.rs`). The engines are the open's
//! first frame (`Session::assemble`), so nothing is dialled.
#![cfg(not(feature = "engine-rows"))]

use wz_test_panics as _;

use std::alloc::Layout;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicUsize, Ordering};

use wz_capi_coop::arena::{
    admitted_faces, admitted_handshakes, AnyMemory, ArenaMemory, HeldPlaces, OpenRegions,
    OpenStorage, PlanFrom, PlanShape,
};
use wz_capi_coop::open_source::{Counted, OpenInput, RowText};
use wz_capi_coop::{CoopConfig, EngineHold, OpenAsks, OpenKeyIds, Session};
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

/// A client's config that would dial [`NOTHING_ANSWERS`].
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
            zid: Some(SessionZid::from_array([0xe2; 4])),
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

/// The engine of [`config`] made by the one region of `regions`, its arena from [`Counting`], held and not dialled.
fn assembled(regions: &'static OpenRegions) -> EngineHold<Engine> {
    let (config, asks) = config();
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
            memory: AnyMemory::of(&Counting),
            plan: PlanFrom::Regions { regions, at: 0 },
        },
    )
    .expect("an open that claims no row is refused for none")
}

/// One more engine than the build's `ENGINE_ROWS` made and held at once, each holding its arena,
/// and every arena given back once they are dropped. Turned red, on the fixed storage policy, by
/// an open that claims a row of a table this build does not keep, and on either policy by an
/// engine that keeps its arena past its drop.
#[test]
fn engines_past_the_builds_rows_are_held_at_once_where_no_table_keeps_them() {
    let (config, asks) = config();
    let regions = Engine::open_regions(
        SessionLimits::defaults(),
        [Ok(PlanShape::of(&config, &asks, &[]))],
        HeldPlaces::NONE,
    );
    assert_eq!(regions.refused(), None, "the build lays the config out");
    let regions: &'static OpenRegions = Box::leak(Box::new(regions));
    let held: Vec<EngineHold<Engine>> = (0..=caps::ENGINE_ROWS)
        .map(|_| assembled(regions))
        .collect();
    assert_eq!(
        OUT.load(Ordering::SeqCst),
        caps::ENGINE_ROWS + 1,
        "each engine holds its own arena"
    );
    drop(held);
    assert_eq!(
        OUT.load(Ordering::SeqCst),
        0,
        "each engine's drop gave its arena back"
    );
}

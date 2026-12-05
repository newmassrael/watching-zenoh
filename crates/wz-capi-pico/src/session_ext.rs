// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a pico C session carries that the ABI-neutral core has no place for.
//!
//! The C handle (`PicoSessionHandle`) holds the engine's session beside ONE
//! value of this ABI's own, built at the open, so everything this ABI keeps per
//! session lives in this one struct (`docs/capi-pico-on-coop-engine.md`,
//! decision D7):
//!
//! - the session's ROLE, which is decided by the C config (`Z_CONFIG_MODE_KEY`,
//!   and a `listen` config forces peer) and which nothing downstream of the open
//!   can recover — a face records the PEER's role, not ours;
//! - the session's CLOCK, for the same reason: it is built once at the open;
//! - the LAST TIME the session gave, a program (`z_timestamp_new`) or its
//!   advanced publisher, which pico keeps in the session (`_last_timestamp`) so
//!   that the session's stamps strictly increase whichever clock they were read
//!   from;
//! - with `connectivity`, the session's CONNECTIVITY listeners, which pico keeps in
//!   the session itself (`vendor/zenoh-pico/src/api/connectivity.c` @
//!   `_z_connectivity_transport_listener_intmap_insert(&session->_connectivity_transport_event_listeners, id,`)
//!   and which therefore live exactly as long as it does;
//! - with `admin-space`, the session's ADMIN SPACE, which pico also keeps in the
//!   session (`_admin_space_queryable_id`) and clears with it.

#[cfg(feature = "admin-space")]
use crate::prelude::String;
#[cfg(any(feature = "advanced", feature = "clock-source"))]
use wz_node_time::node_clock::NodeHlcRef;
#[cfg(all(
    feature = "engine-tokio",
    any(feature = "advanced", feature = "clock-source")
))]
use wz_node_time::node_clock::{NodeHlc, TimestampingEnabled};
#[cfg(feature = "connectivity")]
use wz_session_core::face::{FaceEventKind, FaceRowSink, NumberedRow};
use wz_session_core::limits::SessionLimits;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::session_init_params::OutboundKeyGate;
use wz_session_core::WhatAmI;

#[cfg(feature = "connectivity")]
use crate::connectivity::Connectivity;
#[cfg(feature = "connectivity")]
use crate::session::EngineHold;

/// This session's pico-side state; see the module doc.
pub(crate) struct PicoSessionExt {
    /// The session's own role — pico's `zn->_mode`.
    pub(crate) mode: WhatAmI,
    /// How the session's clock is reached, which the advanced plane's publisher stamps with, and
    /// which `z_timestamp_new` stamps with once a clock source is registered: a clock that stamps
    /// nothing where [`holds_node_clock`] says the session holds none.
    #[cfg(any(feature = "advanced", feature = "clock-source"))]
    pub(crate) clock: NodeClockHold,
    /// Every time this session gives, through `z_timestamp_new` and through its advanced
    /// publisher: the last one given, which the session's clock learns.
    pub(crate) time: crate::last_timestamp::SessionTime,
    /// The engine whose faces this session's connectivity hub watches, which keeps the hub for its
    /// life (`Connectivity::keep_in`), and the id it watches under, so the watch can be dropped
    /// with the session; the engine's refusal when it would not watch, which the open answers by
    /// refusing the session.
    #[cfg(feature = "connectivity")]
    watch: (EngineHold, Result<u64, wz_capi_port::Refusal>),
    /// Whether the admin space runs, and what it reports as the transport's link.
    #[cfg(feature = "admin-space")]
    pub(crate) admin_space: crate::admin_space::AdminSpaceSlot,
    /// The policies the session runs under, as its open resolved them: what a door that takes a
    /// statement a policy governs admits it by (a get's destination, a write's or a publisher's
    /// stated destination, a set of links, a retry), and what the door that reports the session's
    /// facts states of them. Kept in the builds whose doors read it, and no other.
    #[cfg(any(
        feature = "get-to-peer",
        feature = "publish-retry",
        feature = "publication-options",
        all(
            feature = "query",
            any(
                feature = "switch-doors",
                feature = "e2e-sender",
                feature = "e2e-receiver",
                feature = "e2e-supervision",
                feature = "instance-key",
                feature = "message-catalog",
                feature = "replay-cache"
            )
        )
    ))]
    pub(crate) policy: SessionPolicy,
    /// The session limits the session runs under, as its open resolved them: what the door that
    /// reports the session's facts reads the bound of a querier from, in a build that has it
    /// (`ext_interface`'s capabilities and `query`).
    #[cfg(all(
        feature = "query",
        any(
            feature = "e2e-sender",
            feature = "e2e-receiver",
            feature = "e2e-supervision",
            feature = "instance-key",
            feature = "message-catalog",
            feature = "replay-cache"
        )
    ))]
    pub(crate) limits: SessionLimits,
    /// The rows of the config the session was opened from that give an entity declared with no
    /// set of links its set (`crate::link_table`).
    #[cfg(feature = "entity-link-table")]
    pub(crate) entity_links: crate::link_table::LinkTable,
    /// Whether the session's advanced subscribers sweep the sources that went away, as its
    /// `advanced-source-retention` policy says ([`crate::advanced::sweeps_sources`]).
    #[cfg(feature = "advanced")]
    pub(crate) sweeps_sources: bool,
    /// Whether the session's advanced caches read a query's `_time` range with zenoh's whole
    /// grammar, as its `advanced-time-grammar` policy says
    /// ([`crate::advanced_block::reads_time_grammar`]).
    #[cfg(feature = "advanced")]
    pub(crate) time_grammar: bool,
    /// What the session holds a key a door declares, asks or sends to, as its
    /// `outbound-key-canon` policy says ([`OutboundKeyGate::of_policy`]); the open states the
    /// same gate in the session's parameters, so a door and the session's per face judge a key
    /// alike. A build without the gate holds none.
    #[cfg(feature = "outbound-key-canon")]
    key_gate: OutboundKeyGate,
}

/// Whether a session under `policy` holds a node clock. A registrable clock (`clock-source`) is
/// read through one whatever the policy; otherwise the advanced publisher stamps from one only
/// where `advanced-node-clock` is on, as upstream zenoh's node does. Off, as zenoh-pico's
/// publisher, a sample takes the system clock's time ordered by the session's last time given,
/// and `trusted-only` has no clock to withhold. A build without the capability holds only off.
#[cfg(any(feature = "advanced", feature = "clock-source"))]
pub(crate) fn holds_node_clock(policy: &SessionPolicy) -> bool {
    cfg!(feature = "clock-source")
        || (cfg!(feature = "advanced-node-clock") && policy.advanced_node_clock())
}

impl PicoSessionExt {
    /// A session of role `mode` and identity `zid`, under `policy` and `limits`, the snapshots its
    /// open resolved; with the connectivity plane, over the faces of `engine`, the engine that runs
    /// it.
    ///
    /// The session holds a node clock where [`holds_node_clock`] says so, and it
    /// STAMPS whatever the role, which is pico's: a pico session's timestamps come
    /// from its own zid unconditionally
    /// (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_timestamp_new(`
    /// reads no configuration), where zenoh's node clock exists only for a
    /// router by default. A session that holds none stamps from the system clock,
    /// ordered by its last time given, as zenoh-pico's publisher does.
    ///
    /// The connectivity hub is registered with the engine's faces HERE, once, and
    /// not per listener: pico dispatches a peer's arrival or departure to every
    /// listener itself, in an order of its own (see `Connectivity`), and a
    /// registration per listener would leave that order to the engine.
    ///
    /// Its clock may have been refused (`UHLC_MAX_DELTA_MS` states a bound the clock does not
    /// honour): the open asks `clock_refused` and refuses such a session, which would stamp
    /// nothing in place of the clock pico always gives one. Dropping it lets go of the watch.
    ///
    /// `None`, with the advanced plane, when the heap has no room for the last time given the
    /// session shares with it, or, with the connectivity plane, when the engine keeps no place for
    /// its hub ([`Connectivity::keep_in`]), which the open answers as pico answers a session it
    /// cannot allocate; nothing is watched then.
    pub(crate) fn new(
        mode: WhatAmI,
        zid: &[u8],
        policy: SessionPolicy,
        limits: SessionLimits,
        #[cfg(feature = "connectivity")] engine: &EngineHold,
    ) -> Option<Self> {
        // Shared with the advanced plane's publishers, the last time given is a block of the heap;
        // a build without the plane holds it here, in the session's own state.
        #[cfg(feature = "advanced")]
        let time = crate::last_timestamp::SessionTime::try_new()?;
        #[cfg(not(feature = "advanced"))]
        let time = crate::last_timestamp::SessionTime::new();
        // The snapshot is read by the clock and by a door a policy governs: a build with neither
        // reads none of it.
        #[cfg(not(any(
            feature = "advanced",
            all(feature = "engine-tokio", feature = "clock-source"),
            feature = "outbound-key-canon",
            feature = "get-to-peer",
            feature = "publish-retry",
            feature = "publication-options",
            all(
                feature = "query",
                any(
                    feature = "switch-doors",
                    feature = "e2e-sender",
                    feature = "e2e-receiver",
                    feature = "e2e-supervision",
                    feature = "instance-key",
                    feature = "message-catalog",
                    feature = "replay-cache"
                )
            )
        )))]
        let _ = policy;
        // The limits are read by the door that reports the session's facts alone.
        #[cfg(not(all(
            feature = "query",
            any(
                feature = "e2e-sender",
                feature = "e2e-receiver",
                feature = "e2e-supervision",
                feature = "instance-key",
                feature = "message-catalog",
                feature = "replay-cache"
            )
        )))]
        let _ = limits;
        #[cfg(feature = "connectivity")]
        let watch_id = wz_capi_port::SessionApi::watch_face_rows(
            crate::session::EngineHold::as_ref(engine),
            hub_watch(Connectivity::keep_in(engine, &limits)?),
        );
        // Without the advanced plane or a registrable clock nothing stamps, so there is no clock to
        // build; the cooperative engine's open built the session's in its place.
        #[cfg(not(all(
            feature = "engine-tokio",
            any(feature = "advanced", feature = "clock-source")
        )))]
        let _ = zid;
        // A pico session holds a session's limits alone: its clock runs under the build's runtime
        // limits.
        #[cfg(all(
            feature = "engine-tokio",
            any(feature = "advanced", feature = "clock-source")
        ))]
        let clock = NodeClockHold::over(if holds_node_clock(&policy) {
            NodeHlc::for_node_by(
                zid,
                mode,
                TimestampingEnabled::all(true),
                &policy,
                &wz_session_core::limits::RuntimeLimits::BUILD,
            )
        } else {
            NodeHlc::disabled()
        });
        #[cfg(all(
            not(feature = "engine-tokio"),
            any(feature = "advanced", feature = "clock-source")
        ))]
        let clock = NodeClockHold {};
        #[cfg(feature = "advanced")]
        let sweeps_sources = crate::advanced::sweeps_sources(&policy);
        #[cfg(feature = "advanced")]
        let time_grammar = crate::advanced_block::reads_time_grammar(&policy);
        Some(Self {
            mode,
            #[cfg(any(feature = "advanced", feature = "clock-source"))]
            clock,
            time,
            #[cfg(feature = "connectivity")]
            watch: (crate::session::EngineHold::clone(engine), watch_id),
            #[cfg(feature = "admin-space")]
            admin_space: crate::admin_space::AdminSpaceSlot::new(None),
            #[cfg(any(
                feature = "get-to-peer",
                feature = "publish-retry",
                feature = "publication-options",
                all(
                    feature = "query",
                    any(
                        feature = "switch-doors",
                        feature = "e2e-sender",
                        feature = "e2e-receiver",
                        feature = "e2e-supervision",
                        feature = "instance-key",
                        feature = "message-catalog",
                        feature = "replay-cache"
                    )
                )
            ))]
            policy,
            #[cfg(all(
                feature = "query",
                any(
                    feature = "e2e-sender",
                    feature = "e2e-receiver",
                    feature = "e2e-supervision",
                    feature = "instance-key",
                    feature = "message-catalog",
                    feature = "replay-cache"
                )
            ))]
            limits,
            #[cfg(feature = "entity-link-table")]
            entity_links: crate::link_table::LinkTable::EMPTY,
            #[cfg(feature = "advanced")]
            sweeps_sources,
            #[cfg(feature = "advanced")]
            time_grammar,
            #[cfg(feature = "outbound-key-canon")]
            key_gate: OutboundKeyGate::of_policy(&policy),
        })
    }

    /// The gate the session holds a key a door declares, asks or sends to: its policy's where the
    /// build has the gate, and [`OutboundKeyGate::AsHeld`], every key as it is held, where it has
    /// not.
    pub(crate) fn key_gate(&self) -> OutboundKeyGate {
        #[cfg(feature = "outbound-key-canon")]
        {
            self.key_gate
        }
        #[cfg(not(feature = "outbound-key-canon"))]
        {
            OutboundKeyGate::AsHeld
        }
    }

    /// The same session, whose entities declared with no set of links take the set of the first
    /// row of `table` that includes their key.
    #[cfg(feature = "entity-link-table")]
    pub(crate) fn with_entity_links(mut self, table: crate::link_table::LinkTable) -> Self {
        self.entity_links = table;
        self
    }

    /// Why the engine would not tell the connectivity plane its faces: `None` when it watches
    /// them. The open refuses a session for which this is `Some`, whose plane would list no
    /// transport and tell no listener anything.
    #[cfg(feature = "connectivity")]
    pub(crate) fn face_watch_refused(&self) -> Option<wz_capi_port::Refusal> {
        self.watch.1.err()
    }

    /// Why the session's clock was refused (`NodeHlc::clock_refused`): the bound
    /// `UHLC_MAX_DELTA_MS` states is one the clock does not honour. `None` for a clock that was
    /// built. The open refuses a session for which this is `Some`; the cooperative engine's open
    /// asks the engine that built its clock (`CoopEngine::node_clock`).
    #[cfg(all(
        feature = "engine-tokio",
        any(feature = "advanced", feature = "clock-source")
    ))]
    pub(crate) fn clock_refused(&self) -> Option<&wz_node_time::node_clock::MaxDeltaRefused> {
        self.clock.hlc.clock_refused()
    }

    /// The session was closed: let go of its connectivity listeners, which runs their closures'
    /// `drop(context)` now and not when the session handle is dropped. A closed session
    /// delivers nothing, and pico clears its listener maps in `z_close`.
    pub(crate) fn close_listeners(&self) {
        #[cfg(feature = "connectivity")]
        if let Some(hub) = Connectivity::of(&self.watch.0) {
            hub.shutdown();
        }
    }

    /// The same session, whose admin space reports `transport_endpoint` (the
    /// locator the session was opened on) as its transport's link.
    #[cfg(feature = "admin-space")]
    pub(crate) fn with_transport_endpoint(mut self, transport_endpoint: Option<String>) -> Self {
        self.admin_space = crate::admin_space::AdminSpaceSlot::new(transport_endpoint);
        self
    }
}

/// What a holder of the session keeps to reach the session's node clock. The cooperative engine
/// keeps the clock in its place (`CoopConfig::node_clock`), so this holds nothing there and each
/// use borrows the clock through the engine the holder reaches already, counting no holder of it;
/// the tokio engine keeps no clock of the session's, so this holds the session's counted one.
#[cfg(any(feature = "advanced", feature = "clock-source"))]
#[derive(Clone)]
pub(crate) struct NodeClockHold {
    #[cfg(feature = "engine-tokio")]
    hlc: NodeHlc,
}

#[cfg(any(feature = "advanced", feature = "clock-source"))]
impl NodeClockHold {
    /// The hold of `hlc`, the session's counted clock on the tokio engine.
    #[cfg(feature = "engine-tokio")]
    pub(crate) fn over(hlc: NodeHlc) -> Self {
        Self { hlc }
    }

    /// The session's node clock, lent for one use: `engine` is the session's engine.
    pub(crate) fn view<'a>(&'a self, engine: &'a crate::session::Engine) -> NodeHlcRef<'a> {
        #[cfg(feature = "engine-tokio")]
        {
            let _ = engine;
            self.hlc.view()
        }
        #[cfg(not(feature = "engine-tokio"))]
        {
            engine.node_clock().view()
        }
    }
}

/// The place the session's arena lays out for the one value of this ABI's its engine keeps for its
/// life: its connectivity hub ([`Connectivity::keep_in`]), which the session's handle, each
/// listener's handle and the engine's watch of its faces reach through the engine.
#[cfg(all(feature = "connectivity", not(feature = "engine-tokio")))]
pub(crate) const fn held_hub(
    held: wz_capi_coop::arena::HeldPlaces,
) -> wz_capi_coop::arena::HeldPlaces {
    held.with_abi_value(core::alloc::Layout::new::<Connectivity>())
}

/// The watch of the session's faces its connectivity hub is told through: the hub, borrowed with
/// nothing counted, since the engine that keeps it lets no copy of its sinks outlive it
/// (`wz_capi_port::SessionApi::keep_abi_value`).
#[cfg(feature = "connectivity")]
fn hub_watch(hub: &Connectivity) -> FaceRowSink {
    // SAFETY: the hub is reached from any thread through its own locks, and stands while the
    // engine that watches through this sink does; the sink counts nothing, so its retain and its
    // release do nothing.
    unsafe {
        FaceRowSink::counted(
            core::ptr::NonNull::from(hub).cast::<core::ffi::c_void>(),
            tell_hub,
            hold_nothing,
            release_nothing,
        )
    }
}

/// Tell the hub at `raw` a row of a face.
///
/// # Safety
/// `raw` is a hub its engine keeps, and the engine stands for the call.
#[cfg(feature = "connectivity")]
unsafe fn tell_hub(raw: *const core::ffi::c_void, kind: FaceEventKind, row: &NumberedRow) {
    // SAFETY: the caller's.
    unsafe { &*raw.cast::<Connectivity>() }.on_face_row(kind, row);
}

/// A copy of the hub's watch, which counts nothing.
#[cfg(feature = "connectivity")]
unsafe fn hold_nothing(_raw: *const core::ffi::c_void) {}

/// A copy of the hub's watch let go of, which counted nothing.
#[cfg(feature = "connectivity")]
unsafe fn release_nothing(_raw: *mut core::ffi::c_void) {}

#[cfg(feature = "connectivity")]
impl Drop for PicoSessionExt {
    /// Stop watching, then let go of every listener: their C contexts are
    /// released no later than the session is, which is when pico clears the
    /// session's listener maps.
    fn drop(&mut self) {
        let (engine, id) = &self.watch;
        if let Ok(id) = id {
            wz_capi_port::SessionApi::unwatch_faces(
                crate::session::EngineHold::as_ref(engine),
                *id,
            );
        }
        self.close_listeners();
    }
}

#[cfg(all(
    test,
    feature = "engine-tokio",
    any(feature = "advanced", feature = "clock-source")
))]
mod tests {
    use super::*;
    #[cfg(feature = "connectivity")]
    use std::sync::Arc;
    #[cfg(feature = "connectivity")]
    use wz_capi_core::faces::SharedSession;
    #[cfg(feature = "connectivity")]
    use wz_capi_core::runtime::runtime_impl::TokioTime;
    use wz_node_time::node_clock::DataStamp;
    use wz_session_core::policy::ClockQualityStamping;

    const ZID: [u8; 16] = [0x2d; 16];

    /// An engine that will not watch its faces, its session closed before the watch is asked,
    /// leaves the state with that refusal, which the open answers by refusing the session. The
    /// CONTROL is the state of an open session, which watches.
    #[cfg(feature = "connectivity")]
    #[test]
    fn a_face_watch_the_engine_refuses_is_kept_for_the_open_to_answer() {
        let policy = SessionPolicy::defaults();
        assert_eq!(ext_under(policy).face_watch_refused(), None, "CONTROL");
        let shared = Arc::new(
            SharedSession::new(TokioTime::new(), ZID.into(), policy).expect("test host entropy"),
        );
        shared
            .closed_latch()
            .store(true, core::sync::atomic::Ordering::SeqCst);
        let ext = PicoSessionExt::new(
            WhatAmI::Peer,
            &ZID,
            policy,
            SessionLimits::defaults(),
            &shared.as_engine(),
        )
        .expect("the test's heap");
        assert_eq!(
            ext.face_watch_refused(),
            Some(wz_capi_port::Refusal::Closed)
        );
    }

    /// The session's pico state under `policy`, as its open makes it.
    fn ext_under(policy: SessionPolicy) -> PicoSessionExt {
        #[cfg(feature = "connectivity")]
        {
            let shared = Arc::new(
                SharedSession::new(TokioTime::new(), ZID.into(), policy)
                    .expect("test host entropy"),
            );
            PicoSessionExt::new(
                WhatAmI::Peer,
                &ZID,
                policy,
                SessionLimits::defaults(),
                &shared.as_engine(),
            )
            .expect("the test's heap")
        }
        #[cfg(not(feature = "connectivity"))]
        {
            PicoSessionExt::new(WhatAmI::Peer, &ZID, policy, SessionLimits::defaults())
                .expect("the test's heap")
        }
    }

    /// The session holds the keys its doors judge to the gate of the `outbound-key-canon` value
    /// of the snapshot its open resolved: the canon gate where it is on, none where it is off, and
    /// none in a build without the gate, whose domain holds off alone. Turned red by a gate read
    /// from the build alone.
    #[test]
    fn the_session_holds_its_keys_to_the_gate_its_snapshot_states() {
        use wz_session_core::policy::OutboundKeyCanon;
        for value in [OutboundKeyCanon::Off, OutboundKeyCanon::On] {
            let mut policy = SessionPolicy::defaults();
            if policy.select_outbound_key_canon(value).is_err() {
                assert_eq!(
                    (value, cfg!(feature = "outbound-key-canon")),
                    (OutboundKeyCanon::On, false),
                    "only a build without the capability refuses, and only on"
                );
                continue;
            }
            let gate = ext_under(policy).key_gate();
            assert_eq!(
                gate,
                if value == OutboundKeyCanon::On {
                    OutboundKeyGate::Canon
                } else {
                    OutboundKeyGate::AsHeld
                }
            );
            assert_eq!(gate.judges(), value == OutboundKeyCanon::On);
        }
    }

    /// The session keeps the sweep of its advanced subscribers' sources by the
    /// `advanced-source-retention` value of the snapshot its open resolved. Turned red by a state
    /// that sweeps whatever the snapshot says.
    #[cfg(feature = "advanced")]
    #[test]
    fn the_session_sweeps_its_subscribers_sources_by_its_snapshot() {
        use wz_session_core::policy::AdvancedSourceRetention;
        for value in [AdvancedSourceRetention::Off, AdvancedSourceRetention::On] {
            let mut policy = SessionPolicy::defaults();
            if policy.select_advanced_source_retention(value).is_err() {
                assert_eq!(
                    (value, cfg!(feature = "advanced-source-retention")),
                    (AdvancedSourceRetention::On, false),
                    "only a build without the capability refuses, and only on"
                );
                continue;
            }
            assert_eq!(
                ext_under(policy).sweeps_sources,
                value == AdvancedSourceRetention::On
            );
        }
    }

    /// The session holds a node clock by the `advanced-node-clock` value of the snapshot its open
    /// resolved (or by a registrable clock), and that clock stamps by the snapshot's
    /// `clock-quality-stamping` value: no reference is reported for it, so it withholds the stamp
    /// of data exactly when the value is `trusted-only`. A session that holds none withholds
    /// nothing. Turned red by a clock held whatever `advanced-node-clock` says
    /// (`holds_node_clock`).
    #[test]
    fn the_sessions_clock_stamps_by_the_snapshot_it_is_handed() {
        use wz_session_core::policy::AdvancedNodeClock;
        let mut built = 0;
        for clock in [AdvancedNodeClock::Off, AdvancedNodeClock::On] {
            for value in [
                ClockQualityStamping::Always,
                ClockQualityStamping::TrustedOnly,
            ] {
                let mut policy = SessionPolicy::defaults();
                if policy.select_clock_quality_stamping(value).is_err()
                    || policy.select_advanced_node_clock(clock).is_err()
                {
                    continue;
                }
                let held = clock == AdvancedNodeClock::On || cfg!(feature = "clock-source");
                assert_eq!(holds_node_clock(&policy), held, "{}", clock.id());
                let ext = ext_under(policy);
                assert_eq!(ext.clock.hlc.is_stamping(), held, "{}", clock.id());
                assert_eq!(
                    ext.clock.hlc.data_stamp() == DataStamp::Withheld,
                    held && value == ClockQualityStamping::TrustedOnly,
                    "{} {}",
                    clock.id(),
                    value.id()
                );
                built += 1;
            }
        }
        assert!(built >= 1, "the build's domain holds at least its default");
    }
}

/// Whether a session holds a node clock, read from its policy.
#[cfg(all(test, any(feature = "advanced", feature = "clock-source")))]
mod node_clock_policy_tests {
    use super::holds_node_clock;
    use wz_session_core::policy::{AdvancedNodeClock, SessionPolicy};

    /// Off, a session holds a node clock only for a registrable clock, as zenoh-pico's publisher
    /// stamps from the system clock; on, it holds one, as upstream zenoh's node; a build without
    /// the capability refuses on. Turned red by a clock held by the build alone.
    #[test]
    fn a_session_holds_a_node_clock_only_under_its_policy() {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_advanced_node_clock(AdvancedNodeClock::Off)
            .expect("every build admits advanced-node-clock off");
        assert_eq!(
            holds_node_clock(&policy),
            cfg!(feature = "clock-source"),
            "off: a registrable clock alone brings one"
        );
        #[cfg(feature = "advanced-node-clock")]
        {
            policy
                .select_advanced_node_clock(AdvancedNodeClock::On)
                .expect("a build carrying advanced-node-clock admits it on");
            assert!(holds_node_clock(&policy));
        }
        #[cfg(not(feature = "advanced-node-clock"))]
        assert!(
            policy
                .select_advanced_node_clock(AdvancedNodeClock::On)
                .is_err(),
            "a build without the capability refuses it on"
        );
    }
}

/// A session's own state in a build whose every part of it lies in the handle's place.
#[cfg(all(
    test,
    not(any(
        feature = "advanced",
        feature = "clock-source",
        feature = "connectivity",
        feature = "admin-space"
    ))
))]
mod heapless_tests {
    use super::PicoSessionExt;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::WhatAmI;

    /// A build without the advanced plane makes the session's state with the heap full, so its
    /// open has no refusal of memory here, and the state's time gives from the session's own last
    /// time given. Turned red by the last time given taken from the heap again
    /// (`SessionTime::try_new` in `PicoSessionExt::new` whatever the build), which the refusal
    /// answers with `None`.
    #[test]
    fn a_sessions_state_without_the_advanced_plane_is_made_with_the_heap_full() {
        let ext = crate::test_heap::refused(|| {
            PicoSessionExt::new(
                WhatAmI::Client,
                &[0x2d; 16],
                SessionPolicy::defaults(),
                SessionLimits::defaults(),
            )
        })
        .expect("no part of the state is of the heap");
        assert!(ext.mode == WhatAmI::Client);
        assert_eq!(ext.time.give(7), Some(7));
        assert_eq!(ext.time.give(7), Some(8));
    }
}

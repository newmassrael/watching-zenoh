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
use core::ptr::{addr_of_mut, NonNull};
#[cfg(feature = "advanced")]
use wz_node_time::node_clock::NodeHlcRef;
#[cfg(feature = "connectivity")]
use wz_session_core::face::{FaceEventKind, FaceRowSink, NumberedRow};

use wz_session_core::limits::SessionLimits;
use wz_session_core::policy::{EntityKeyDeclaration, SessionPolicy};
use wz_session_core::policy_binding::{Bound, PolicyValue};

/// A session's `entity-key-declaration` as its doors carry it: no byte, and the build's one value
/// at each reading, where the build's domain of the policy is one value, so a door's rule folds to
/// that value's.
pub(crate) type EntityKeys =
    Bound<EntityKeyDeclaration, { <EntityKeyDeclaration as PolicyValue>::HELD }>;
use wz_session_core::session_init_params::OutboundKeyGate;
use wz_session_core::WhatAmI;

#[cfg(feature = "connectivity")]
use crate::connectivity::Connectivity;
#[cfg(any(feature = "connectivity", feature = "publisher-settings"))]
use crate::session::EngineHold;

/// This session's pico-side state; see the module doc.
pub(crate) struct PicoSessionExt {
    /// The session's own role — pico's `zn->_mode`.
    pub(crate) mode: WhatAmI,
    /// How the session's clock is reached, which the advanced plane's publisher stamps with: a
    /// clock that stamps nothing where [`holds_node_clock`] says the session holds none.
    #[cfg(feature = "advanced")]
    pub(crate) clock: NodeClockHold,
    /// Every time this session gives, through `z_timestamp_new` and through its advanced
    /// publisher: the last one given, which the session's clock learns.
    #[cfg(not(feature = "publisher-settings"))]
    pub(crate) time: crate::last_timestamp::SessionTime,
    /// As in every build, kept in the value the session's engine holds, where a publisher that
    /// timestamps its writes reaches it.
    #[cfg(feature = "publisher-settings")]
    pub(crate) time: crate::session_value::TimeHold,
    /// The engine whose faces this session's connectivity hub watches, which keeps the hub for its
    /// life (`crate::session_value::SessionValue`), and the id it watches under, so the watch can be dropped
    /// with the session.
    #[cfg(feature = "connectivity")]
    watch: (EngineHold, u64),
    /// Whether the admin space runs, and what it reports as the transport's link.
    #[cfg(feature = "admin-space")]
    pub(crate) admin_space: crate::admin_space::AdminSpaceSlot,
    /// The policies the session runs under, as its open resolved them: what a door that takes a
    /// statement a policy governs admits it by (a get's destination, a write's or a publisher's
    /// stated destination, a set of links, a retry, a congestion control), and what the door that
    /// reports the session's facts states of them. Kept in the builds whose doors read it, and no
    /// other.
    #[cfg(any(
        feature = "get-to-peer",
        feature = "publish-retry",
        feature = "publication-options",
        feature = "congestion-control-check",
        all(
            feature = "query",
            any(
                feature = "switch-doors",
                feature = "e2e-sender",
                feature = "e2e-receiver",
                feature = "e2e-supervision",
                feature = "instance-key",
                feature = "message-catalog",
                feature = "replay-cache",
                feature = "transfer-endpoint"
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
            feature = "replay-cache",
            feature = "transfer-endpoint"
        )
    ))]
    pub(crate) limits: SessionLimits,
    /// The rows of the config the session was opened from that give an entity declared with no
    /// set of links its set (`crate::link_table`).
    #[cfg(feature = "entity-link-table")]
    pub(crate) entity_links: crate::link_table::LinkTable,
    /// What the session runs of its config's `zext/e2e`, whose supervisor
    /// `zext_session_get_stream_supervisor` hands out; the engine holds it too, as its judge.
    #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
    pub(crate) e2e: Option<alloc::sync::Arc<crate::config_e2e::SessionE2e>>,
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
    /// The session's `entity-key-declaration`, which every door that declares an entity reads
    /// (`crate::door::EntityFacts::key_rule`): held in no byte where the build's domain of the
    /// policy is one value.
    entity_keys: EntityKeys,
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

/// What making a session's state was refused for ([`PicoSessionExt::make_in`]), nothing of it
/// written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExtRefused {
    /// The heap had no room for the last time given, or the session keeps no place for its value:
    /// pico's out of memory. A build with neither the advanced plane nor a value the engine keeps
    /// makes the state with nothing that may be refused.
    #[cfg(any(
        feature = "advanced",
        feature = "connectivity",
        feature = "publisher-settings"
    ))]
    NoRoom,
    /// The engine would not tell the connectivity plane its faces.
    #[cfg(feature = "connectivity")]
    FaceWatch(wz_capi_port::Refusal),
}

impl ExtRefused {
    /// The code pico answers an open whose session's state was refused with.
    pub(crate) fn code(self) -> crate::result::ZResult {
        match self {
            #[cfg(any(
                feature = "advanced",
                feature = "connectivity",
                feature = "publisher-settings"
            ))]
            Self::NoRoom => crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
            #[cfg(feature = "connectivity")]
            Self::FaceWatch(refused) => {
                crate::refusal::refusal_code(refused, crate::refusal::Door::Session)
            }
        }
    }
}

/// What the open hands a session's state to be made of ([`PicoSessionExt::make_in`]): its role
/// and identity, the snapshots its open resolved, and what the config states of it apart.
pub(crate) struct ExtParts<'a> {
    /// The session's own role.
    pub(crate) mode: WhatAmI,
    /// The session's id.
    pub(crate) zid: &'a [u8],
    /// The policies the session runs under.
    pub(crate) policy: SessionPolicy,
    /// The session limits the session runs under, copied into the state only where a door reads
    /// them.
    pub(crate) limits: &'a SessionLimits,
    /// The rows that give an entity declared with no set of links its set.
    #[cfg(feature = "entity-link-table")]
    pub(crate) entity_links: crate::link_table::LinkTable,
    /// What the session runs of its config's `zext/e2e`.
    #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
    pub(crate) e2e: Option<alloc::sync::Arc<crate::config_e2e::SessionE2e>>,
    /// The locator the session was opened on, which its admin space reports as its transport's
    /// link.
    #[cfg(feature = "admin-space")]
    pub(crate) transport_endpoint: Option<String>,
}

impl PicoSessionExt {
    /// Make the state of the session `parts` names where it lies, at `at`: over the faces of
    /// `engine`, the engine that runs it, with the connectivity plane. Each part is written once
    /// into its field, so the state, its limits among it, is never a value on the open's stack.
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
    /// Refused, with nothing written at `at`, as [`ExtRefused`] says: the heap with no room for
    /// the last time given the session shares with the advanced plane, or a session that keeps no
    /// place for its value (`crate::session_value::SessionValue::keep_in`), which the open answers
    /// as pico answers a session it cannot allocate; or an engine that would not tell the
    /// connectivity plane its faces, whose plane would list no transport and tell no listener
    /// anything.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it.
    pub(crate) unsafe fn make_in(
        at: NonNull<Self>,
        parts: ExtParts<'_>,
        #[cfg(any(feature = "connectivity", feature = "publisher-settings"))] engine: &EngineHold,
    ) -> Result<(), ExtRefused> {
        let ExtParts {
            mode,
            zid,
            policy,
            limits,
            #[cfg(feature = "entity-link-table")]
            entity_links,
            #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
            e2e,
            #[cfg(feature = "admin-space")]
            transport_endpoint,
        } = parts;
        // Shared with the advanced plane's publishers, the last time given is a block of the heap;
        // a build without the plane holds it in the session's own state, or in the value the
        // session's engine keeps where a publisher stamps its writes with it.
        #[cfg(feature = "advanced")]
        let time = crate::last_timestamp::SessionTime::try_new().ok_or(ExtRefused::NoRoom)?;
        #[cfg(not(feature = "advanced"))]
        let time = crate::last_timestamp::SessionTime::new();
        // The limits are read by the door that reports the session's facts alone.
        #[cfg(not(all(
            feature = "query",
            any(
                feature = "e2e-sender",
                feature = "e2e-receiver",
                feature = "e2e-supervision",
                feature = "instance-key",
                feature = "message-catalog",
                feature = "replay-cache",
                feature = "transfer-endpoint"
            )
        )))]
        let _ = limits;
        #[cfg(any(feature = "connectivity", feature = "publisher-settings"))]
        let value = crate::session_value::SessionValue::keep_in(
            engine,
            limits,
            #[cfg(feature = "publisher-settings")]
            time,
        )
        .ok_or(ExtRefused::NoRoom)?;
        #[cfg(feature = "publisher-settings")]
        let time = crate::session_value::TimeHold::of(value);
        // A refused watch watches nothing, and the hub it would have fed was made with no listener
        // (`SessionValue::keep_in`), so there is none to let go of: it goes with the session.
        #[cfg(feature = "connectivity")]
        let watch_id = wz_capi_port::SessionApi::watch_face_rows(
            crate::session::EngineHold::as_ref(engine),
            hub_watch(value.hub()),
        )
        .map_err(ExtRefused::FaceWatch)?;
        // Without the advanced plane or a registrable clock nothing stamps, so there is no clock to
        // build; the cooperative engine's open built the session's in its place.
        let _ = zid;
        #[cfg(feature = "advanced")]
        let sweeps_sources = crate::advanced::sweeps_sources(&policy);
        #[cfg(feature = "advanced")]
        let time_grammar = crate::advanced_block::reads_time_grammar(&policy);
        #[cfg(feature = "outbound-key-canon")]
        let key_gate = OutboundKeyGate::of_policy(&policy);
        // A snapshot's value is inside the build's domain, so the build default is never taken.
        let entity_keys = Bound::select(policy.entity_key_declaration()).unwrap_or_default();
        // Every field named, so a field added to the state and not written here does not compile.
        let _every_field = |ext: &Self| {
            let Self {
                mode: _,
                #[cfg(feature = "advanced")]
                    clock: _,
                time: _,
                #[cfg(feature = "connectivity")]
                    watch: _,
                #[cfg(feature = "admin-space")]
                    admin_space: _,
                #[cfg(any(
                    feature = "get-to-peer",
                    feature = "publish-retry",
                    feature = "publication-options",
                    feature = "congestion-control-check",
                    all(
                        feature = "query",
                        any(
                            feature = "switch-doors",
                            feature = "e2e-sender",
                            feature = "e2e-receiver",
                            feature = "e2e-supervision",
                            feature = "instance-key",
                            feature = "message-catalog",
                            feature = "replay-cache",
                            feature = "transfer-endpoint"
                        )
                    )
                ))]
                    policy: _,
                #[cfg(all(
                    feature = "query",
                    any(
                        feature = "e2e-sender",
                        feature = "e2e-receiver",
                        feature = "e2e-supervision",
                        feature = "instance-key",
                        feature = "message-catalog",
                        feature = "replay-cache",
                        feature = "transfer-endpoint"
                    )
                ))]
                    limits: _,
                #[cfg(feature = "entity-link-table")]
                    entity_links: _,
                #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
                    e2e: _,
                #[cfg(feature = "advanced")]
                    sweeps_sources: _,
                #[cfg(feature = "advanced")]
                    time_grammar: _,
                #[cfg(feature = "outbound-key-canon")]
                    key_gate: _,
                entity_keys: _,
            } = ext;
        };
        let at = at.as_ptr();
        // SAFETY: the caller's: each field is written once through a pointer to it, after every
        // refusal, so a refused state leaves nothing written.
        unsafe {
            addr_of_mut!((*at).mode).write(mode);
            #[cfg(feature = "advanced")]
            addr_of_mut!((*at).clock).write(NodeClockHold {});
            addr_of_mut!((*at).time).write(time);
            #[cfg(feature = "connectivity")]
            addr_of_mut!((*at).watch).write((crate::session::EngineHold::clone(engine), watch_id));
            #[cfg(feature = "admin-space")]
            addr_of_mut!((*at).admin_space)
                .write(crate::admin_space::AdminSpaceSlot::new(transport_endpoint));
            #[cfg(any(
                feature = "get-to-peer",
                feature = "publish-retry",
                feature = "publication-options",
                feature = "congestion-control-check",
                all(
                    feature = "query",
                    any(
                        feature = "switch-doors",
                        feature = "e2e-sender",
                        feature = "e2e-receiver",
                        feature = "e2e-supervision",
                        feature = "instance-key",
                        feature = "message-catalog",
                        feature = "replay-cache",
                        feature = "transfer-endpoint"
                    )
                )
            ))]
            addr_of_mut!((*at).policy).write(policy);
            #[cfg(all(
                feature = "query",
                any(
                    feature = "e2e-sender",
                    feature = "e2e-receiver",
                    feature = "e2e-supervision",
                    feature = "instance-key",
                    feature = "message-catalog",
                    feature = "replay-cache",
                    feature = "transfer-endpoint"
                )
            ))]
            addr_of_mut!((*at).limits).write(*limits);
            #[cfg(feature = "entity-link-table")]
            addr_of_mut!((*at).entity_links).write(entity_links);
            #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
            addr_of_mut!((*at).e2e).write(e2e);
            #[cfg(feature = "advanced")]
            addr_of_mut!((*at).sweeps_sources).write(sweeps_sources);
            #[cfg(feature = "advanced")]
            addr_of_mut!((*at).time_grammar).write(time_grammar);
            #[cfg(feature = "outbound-key-canon")]
            addr_of_mut!((*at).key_gate).write(key_gate);
            addr_of_mut!((*at).entity_keys).write(entity_keys);
        }
        Ok(())
    }

    /// The session's `entity-key-declaration`, as its open resolved it: what its doors declare an
    /// entity's key by.
    pub(crate) const fn entity_keys(&self) -> EntityKeys {
        self.entity_keys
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

    /// The session was closed: let go of its connectivity listeners, which runs their closures'
    /// `drop(context)` now and not when the session handle is dropped. A closed session
    /// delivers nothing, and pico clears its listener maps in `z_close`.
    pub(crate) fn close_listeners(&self) {
        #[cfg(feature = "connectivity")]
        if let Some(hub) = Connectivity::of(&self.watch.0) {
            hub.shutdown();
        }
    }
}

/// What a holder of the session keeps to reach the session's node clock. The cooperative engine
/// keeps the clock in its place (`CoopConfig::node_clock`), so this holds nothing there and each
/// use borrows the clock through the engine the holder reaches already, counting no holder of it;
/// the tokio engine keeps no clock of the session's, so this holds the session's counted one.
#[cfg(feature = "advanced")]
#[derive(Clone)]
pub(crate) struct NodeClockHold {}

#[cfg(feature = "advanced")]
impl NodeClockHold {
    /// The session's node clock, lent for one use: `engine` is the session's engine.
    pub(crate) fn view<'a>(&'a self, engine: &'a crate::session::Engine) -> NodeHlcRef<'a> {
        {
            engine.node_clock().view()
        }
    }
}

/// The watch of the session's faces its connectivity hub is told through: the hub, borrowed with
/// nothing counted, since the engine drops the watchers of its faces, every copy of their sinks
/// with them, before this ABI's places (`wz_capi_port::AbiPlaces`), which drop the hub.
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
        wz_capi_port::SessionApi::unwatch_faces(crate::session::EngineHold::as_ref(engine), *id);
        self.close_listeners();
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
        feature = "publisher-settings",
        feature = "admin-space"
    ))
))]
mod heapless_tests {
    use super::{ExtParts, PicoSessionExt};
    use core::mem::MaybeUninit;
    use core::ptr::NonNull;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::WhatAmI;

    /// A build without the advanced plane makes the session's state with the heap full, so its
    /// open has no refusal of memory here, and the state's time gives from the session's own last
    /// time given. Turned red by the last time given taken from the heap again
    /// (`SessionTime::try_new` in `PicoSessionExt::make_in` whatever the build), which the
    /// refusal answers with `ExtRefused::NoRoom`.
    #[test]
    fn a_sessions_state_without_the_advanced_plane_is_made_with_the_heap_full() {
        let mut place = MaybeUninit::<PicoSessionExt>::uninit();
        let limits = SessionLimits::defaults();
        let made = crate::test_heap::refused(|| {
            // SAFETY: the place is a `PicoSessionExt`'s, aligned for it.
            unsafe {
                PicoSessionExt::make_in(
                    NonNull::from(&mut place).cast(),
                    ExtParts {
                        mode: WhatAmI::Client,
                        zid: &[0x2d; 16],
                        policy: SessionPolicy::defaults(),
                        limits: &limits,
                        #[cfg(feature = "entity-link-table")]
                        entity_links: crate::link_table::LinkTable::EMPTY,
                        #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
                        e2e: None,
                    },
                )
            }
        });
        assert_eq!(made, Ok(()), "no part of the state is of the heap");
        // SAFETY: the state was made in the place.
        let ext = unsafe { place.assume_init() };
        assert!(ext.mode == WhatAmI::Client);
        assert_eq!(ext.time.give(7), Some(7));
        assert_eq!(ext.time.give(7), Some(8));
    }
}

/// A session's state whose last time given the heap has no room for.
#[cfg(all(
    test,
    feature = "advanced",
    not(any(feature = "connectivity", feature = "publisher-settings"))
))]
mod refused_tests {
    use super::{ExtParts, ExtRefused, PicoSessionExt};
    use core::mem::MaybeUninit;
    use core::ptr::NonNull;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::WhatAmI;

    /// The advanced plane's last time given is a block of the heap: a heap with no room for it
    /// refuses the state as pico's out of memory, before any of it is written. Turned red by a
    /// state made with no last time given, or a refusal read as another.
    #[test]
    fn a_sessions_state_the_heap_has_no_room_for_is_refused_before_it_is_written() {
        let mut place = MaybeUninit::<PicoSessionExt>::uninit();
        let limits = SessionLimits::defaults();
        let made = crate::test_heap::refused(|| {
            // SAFETY: the place is a `PicoSessionExt`'s, aligned for it.
            unsafe {
                PicoSessionExt::make_in(
                    NonNull::from(&mut place).cast(),
                    ExtParts {
                        mode: WhatAmI::Peer,
                        zid: &[0x2d; 16],
                        policy: SessionPolicy::defaults(),
                        limits: &limits,
                        #[cfg(feature = "entity-link-table")]
                        entity_links: crate::link_table::LinkTable::EMPTY,
                        #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
                        e2e: None,
                        #[cfg(feature = "admin-space")]
                        transport_endpoint: None,
                    },
                )
            }
        });
        assert_eq!(made, Err(ExtRefused::NoRoom));
        assert_eq!(
            ExtRefused::NoRoom.code(),
            crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
            "no room is pico's out of memory"
        );
    }
}

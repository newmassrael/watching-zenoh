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
//! - with `admin-space`, the session's ADMIN SPACE, which pico also keeps in the
//!   session (`_admin_space_queryable_id`) and clears with it.

use core::ptr::{addr_of_mut, NonNull};
#[cfg(feature = "advanced")]
use wz_node_time::node_clock::NodeHlcRef;

#[cfg(wz_limits_told)]
use wz_session_core::limit_binding::Quota;
#[cfg(wz_limits_told)]
use wz_session_core::limits::SessionLimits;
use wz_session_core::policy::{EntityKeyDeclaration, SessionPolicy};
use wz_session_core::policy_binding::{Bound, PolicyValue};

/// A session's `entity-key-declaration` as its doors carry it: no byte, and the build's one value
/// at each reading, where the build's domain of the policy is one value, so a door's rule folds to
/// that value's.
pub(crate) type EntityKeys =
    Bound<EntityKeyDeclaration, { <EntityKeyDeclaration as PolicyValue>::HELD }>;
use wz_session_core::WhatAmI;

/// This session's pico-side state; see the module doc.
pub(crate) struct PicoSessionExt {
    /// The session's own role — pico's `zn->_mode`.
    pub(crate) mode: WhatAmI,
    /// How the session's clock is reached, which the advanced plane's publisher stamps with: a
    /// clock that stamps nothing where [`holds_node_clock`] says the session holds none.
    #[cfg(feature = "advanced")]
    pub(crate) clock: NodeClockHold,
    /// Whether a put or a delete on a key of the session's that states no time carries the
    /// session's, as its config states (`crate::session::SessionFlags`); a publisher keeps it in
    /// its own word.
    pub(crate) stamps: bool,
    /// The behaviours the session is opened without, a bit each (`crate::behaviours`).
    #[cfg(feature = "open-named")]
    pub(crate) unnamed: u32,
    /// Every time this session gives, through `z_timestamp_new`: the last one given, which the
    /// session's clock learns. Kept in the value the session's engine holds, where its advanced
    /// publishers and a publisher that timestamps its writes reach it.
    pub(crate) time: crate::session_value::TimeHold,
    /// Whether the admin space runs, and what it reports as the transport's link.
    #[cfg(feature = "admin-space")]
    pub(crate) admin_space: crate::admin_space::AdminSpaceSlot,
    /// The policies the session runs under, as its open resolved them: what a door that takes a
    /// statement a policy governs admits it by (a get's destination, a write's or a publisher's
    /// stated destination, a set of links, a retry), and what the door that
    /// reports the session's facts states of them. Kept in the builds whose doors read it, and no
    /// other.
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
                feature = "replay-cache",
                feature = "transfer-endpoint"
            )
        )
    ))]
    pub(crate) policy: SessionPolicy,
    /// What the door that reports the session's facts tells of the limits its open resolved, in a
    /// build that has it (`ext_interface`'s capabilities and `query`).
    #[cfg(wz_limits_told)]
    pub(crate) limits: LimitsTold,
    /// The sets of links of the config the session was opened from, which the entities of its
    /// closed key set name by number (`crate::link_table`); the key set itself is the engine's
    /// (`wz_capi_coop::Session::named_link_set`).
    #[cfg(feature = "entity-link-table")]
    pub(crate) link_sets: crate::link_table::LinkSets,
    /// What the session runs of its config's `zext/e2e`, whose supervisor
    /// `zext_session_get_stream_supervisor` hands out; the engine holds it too, as its judge.
    #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
    pub(crate) e2e: Option<wz_session_core::kept::Shared<crate::config_e2e::SessionE2e>>,
    /// Whether the session's advanced subscribers sweep the sources that went away, as its
    /// `advanced-source-retention` policy says ([`crate::advanced::sweeps_sources`]).
    #[cfg(feature = "advanced")]
    pub(crate) sweeps_sources: bool,
    /// Whether the session's advanced caches read a query's `_time` range with zenoh's whole
    /// grammar, as its `advanced-time-grammar` policy says
    /// ([`crate::advanced_block::reads_time_grammar`]).
    #[cfg(feature = "advanced")]
    pub(crate) time_grammar: bool,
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

/// What the door of a session's facts tells of the limits its open resolved: the numbers themselves,
/// as the limits stay where the session's engine keeps them.
#[cfg(wz_limits_told)]
#[derive(Clone, Copy)]
pub(crate) struct LimitsTold {
    /// The gets one querier of the session may have under way.
    pub(crate) querier_max_pending_queries: Quota,
    /// The samples a replay may ask of one key.
    pub(crate) replay_depth_max: Quota,
}

#[cfg(wz_limits_told)]
impl LimitsTold {
    pub(crate) fn of(limits: &SessionLimits) -> Self {
        Self {
            querier_max_pending_queries: limits.querier_max_pending_queries(),
            replay_depth_max: limits.replay_depth_max(),
        }
    }
}

/// What the open hands a session's state to be made of ([`PicoSessionExt::make_in`]): its role
/// and identity, the snapshots its open resolved, and what the config states of it apart.
pub(crate) struct ExtParts<'a> {
    /// The session's own role.
    pub(crate) mode: WhatAmI,
    /// Whether a write that states no time carries the session's.
    pub(crate) stamps: bool,
    /// The policies the session runs under, read where the open holds them and copied into the
    /// state only where a door reads them.
    pub(crate) policy: &'a SessionPolicy,
    /// What the door of the session's facts tells of its limits.
    #[cfg(wz_limits_told)]
    pub(crate) limits: LimitsTold,
    /// The sets of links the entities of the closed key set name.
    #[cfg(feature = "entity-link-table")]
    pub(crate) link_sets: crate::link_table::LinkSets,
    /// What the session runs of its config's `zext/e2e`.
    #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
    pub(crate) e2e: Option<wz_session_core::kept::Shared<crate::config_e2e::SessionE2e>>,
    /// Which of the session's endpoints its one transport was opened on, which its admin space
    /// reports as the transport's link.
    #[cfg(feature = "admin-space")]
    pub(crate) transport: crate::admin_space::TransportEnd,
    /// The behaviours the session is opened without (`crate::behaviours`).
    #[cfg(feature = "open-named")]
    pub(crate) unnamed: u32,
    /// The place of the session's value, which is made there with the session's tables.
    pub(crate) value: NonNull<crate::session_value::SessionValue>,
}

impl PicoSessionExt {
    /// Make the state of the session `parts` names where it lies, at `at`. Each part is
    /// written once into its field, so the state is never a value on the open's stack.
    ///
    /// The session holds a node clock where [`holds_node_clock`] says so, and it
    /// STAMPS whatever the role, which is pico's: a pico session's timestamps come
    /// from its own zid unconditionally
    /// (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_timestamp_new(`
    /// reads no configuration), where zenoh's node clock exists only for a
    /// router by default. A session that holds none stamps from the system clock,
    /// ordered by its last time given, as zenoh-pico's publisher does.
    ///
    /// Nothing of it is refused: what of the session is of memory was reserved with the session.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it.
    pub(crate) unsafe fn make_in(at: NonNull<Self>, parts: ExtParts<'_>) {
        let ExtParts {
            mode,
            stamps,
            policy,
            #[cfg(wz_limits_told)]
            limits,
            #[cfg(feature = "entity-link-table")]
            link_sets,
            #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
            e2e,
            #[cfg(feature = "admin-space")]
            transport,
            #[cfg(feature = "open-named")]
            unnamed,
            value,
        } = parts;
        // SAFETY: the caller's: the place is the session's own, which stands while the engine the
        // handle holds does, and no door reads the handle before the session's tables are made.
        let time = unsafe { crate::session_value::TimeHold::of(value) };
        #[cfg(feature = "advanced")]
        let sweeps_sources = crate::advanced::sweeps_sources(policy);
        #[cfg(feature = "advanced")]
        let time_grammar = crate::advanced_block::reads_time_grammar(policy);
        // A snapshot's value is inside the build's domain, so the build default is never taken.
        let entity_keys = Bound::select(policy.entity_key_declaration()).unwrap_or_default();
        // Every field named, so a field added to the state and not written here does not compile.
        let _every_field = |ext: &Self| {
            let Self {
                mode: _,
                stamps: _,
                #[cfg(feature = "advanced")]
                    clock: _,
                time: _,
                #[cfg(feature = "admin-space")]
                    admin_space: _,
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
                            feature = "replay-cache",
                            feature = "transfer-endpoint"
                        )
                    )
                ))]
                    policy: _,
                #[cfg(wz_limits_told)]
                    limits: _,
                #[cfg(feature = "entity-link-table")]
                    link_sets: _,
                #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
                    e2e: _,
                #[cfg(feature = "advanced")]
                    sweeps_sources: _,
                #[cfg(feature = "advanced")]
                    time_grammar: _,
                entity_keys: _,
                #[cfg(feature = "open-named")]
                    unnamed: _,
            } = ext;
        };
        let at = at.as_ptr();
        // SAFETY: the caller's: each field is written once through a pointer to it.
        unsafe {
            addr_of_mut!((*at).mode).write(mode);
            addr_of_mut!((*at).stamps).write(stamps);
            #[cfg(feature = "open-named")]
            addr_of_mut!((*at).unnamed).write(unnamed);
            #[cfg(feature = "advanced")]
            addr_of_mut!((*at).clock).write(NodeClockHold {});
            addr_of_mut!((*at).time).write(time);
            #[cfg(feature = "admin-space")]
            addr_of_mut!((*at).admin_space)
                .write(crate::admin_space::AdminSpaceSlot::new(transport));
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
                        feature = "replay-cache",
                        feature = "transfer-endpoint"
                    )
                )
            ))]
            addr_of_mut!((*at).policy).write(*policy);
            #[cfg(wz_limits_told)]
            addr_of_mut!((*at).limits).write(limits);
            #[cfg(feature = "entity-link-table")]
            addr_of_mut!((*at).link_sets).write(link_sets);
            #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
            addr_of_mut!((*at).e2e).write(e2e);
            #[cfg(feature = "advanced")]
            addr_of_mut!((*at).sweeps_sources).write(sweeps_sources);
            #[cfg(feature = "advanced")]
            addr_of_mut!((*at).time_grammar).write(time_grammar);
            addr_of_mut!((*at).entity_keys).write(entity_keys);
        }
    }

    /// The session's `entity-key-declaration`, as its open resolved it: what its doors declare an
    /// entity's key by.
    pub(crate) const fn entity_keys(&self) -> EntityKeys {
        self.entity_keys
    }
}

/// What a holder of the session keeps to reach the session's node clock. The cooperative engine
/// keeps the clock in its place (`OpenAsks::node_clock`), so this holds nothing there and each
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
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::WhatAmI;

    /// The session's state is made with the heap full, so its open has no refusal of memory here,
    /// and the state's time gives from the session's own last time given. Turned red by the last
    /// time given taken from the heap in `PicoSessionExt::make_in`, which the refusal leaves the
    /// state without.
    #[test]
    fn a_sessions_state_without_the_advanced_plane_is_made_with_the_heap_full() {
        let mut place = MaybeUninit::<PicoSessionExt>::uninit();
        let value = crate::session_value::SessionValue::new();
        crate::test_heap::refused(|| {
            // SAFETY: the place is a `PicoSessionExt`'s, aligned for it.
            unsafe {
                PicoSessionExt::make_in(
                    NonNull::from(&mut place).cast(),
                    ExtParts {
                        mode: WhatAmI::Client,
                        stamps: false,
                        policy: &SessionPolicy::defaults(),
                        #[cfg(wz_limits_told)]
                        limits: super::LimitsTold::of(
                            &wz_session_core::limits::SessionLimits::defaults(),
                        ),
                        #[cfg(feature = "entity-link-table")]
                        link_sets: crate::link_table::LinkSets::default(),
                        #[cfg(all(feature = "config-e2e", feature = "e2e-supervision"))]
                        e2e: None,
                        #[cfg(feature = "open-named")]
                        unnamed: 0,
                        value: NonNull::from(&value),
                    },
                )
            }
        });
        // SAFETY: the state was made in the place.
        let ext = unsafe { place.assume_init() };
        assert!(ext.mode == WhatAmI::Client);
        assert_eq!(ext.time.give(7), Some(7));
        assert_eq!(ext.time.give(7), Some(8));
    }
}

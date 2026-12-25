use super::*;

/// The clock is shared by every face's task once the router drives one task per face
/// (`docs/router-task-per-face.md`, phase 1), so it must be `Send + Sync`. The proof is the
/// compile: this function is only instantiated for types that are.
#[test]
fn the_node_clock_can_be_shared_between_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<NodeHlc>();
}

/// The placed clock and its lend are `Send + Sync` too: the cooperative engine places the clock in
/// a session every thread of the session reaches, and lends it to each for one use.
#[test]
fn the_placed_clock_and_its_lend_can_be_shared_between_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<PlacedNodeHlc>();
    shared::<NodeHlcRef<'static>>();
}

/// The counted clock made of a placed one is the same clock under the same policies: over a source
/// that stands still, which only one clock goes on from, its stamps go on from the placed one's,
/// over the same identity, and `trusted-only` still withholds the stamp of data. Turned red by a
/// `From` that builds a second clock, or one that leaves a policy behind.
#[cfg(feature = "time-hlc")]
#[test]
fn a_counted_clock_made_of_a_placed_one_goes_on_from_its_stamps() {
    let zid = vec![0x5e, 0x11];
    let placed = || {
        PlacedNodeHlc::for_node_over_source_by(
            &zid,
            WhatAmI::Router,
            TimestampingEnabled::default(),
            FrozenEpoch,
            &SessionPolicy::defaults(),
            &RuntimeLimits::BUILD,
        )
    };
    let first = placed();
    let last = first.view().stamp().expect("a router-role node stamps");
    assert_eq!(last.zid, zid);
    let counted = NodeHlc::from(first);
    let next = counted.stamp().expect("and so does the counted one");
    assert_eq!(next.zid, zid, "over the same identity");
    assert!(
        next.time > last.time,
        "one clock: {} after {}",
        next.time,
        last.time
    );

    let withheld = NodeHlc::from(placed().with_trusted_only_stamping(true));
    assert_eq!(withheld.data_stamp(), DataStamp::Withheld);
    assert!(
        placed().view().is_stamping(),
        "CONTROL: the same node placed"
    );
}

/// The clock built over a bound resolved first reads the source it is handed and holds that bound,
/// and a node that does not stamp has none over it either. Turned red by a clock over the host's
/// time, or over another bound than the one resolved.
#[cfg(feature = "time-hlc")]
#[test]
fn a_clock_over_a_bound_resolved_first_reads_the_source_it_is_handed() {
    let zid = [0x0b, 0x2f];
    let limits = &RuntimeLimits::BUILD;
    let node = |whatami| {
        let enabled = TimestampingEnabled::default();
        let bound = PlacedNodeHlc::bound_configured_by(
            &zid,
            whatami,
            enabled,
            NodeClockLimits::BUILD,
            None,
        )
        .expect("the build's own bound");
        PlacedNodeHlc::for_node_over_source_bounded(
            &zid,
            whatami,
            enabled,
            FrozenEpoch,
            &SessionPolicy::defaults(),
            bound,
        )
    };
    let bounded = node(WhatAmI::Router);
    let one_step = PlacedNodeHlc::for_node_over_source_by(
        &zid,
        WhatAmI::Router,
        TimestampingEnabled::default(),
        FrozenEpoch,
        &SessionPolicy::defaults(),
        limits,
    );
    let first = |clock: &PlacedNodeHlc| clock.view().stamp().expect("a router stamps").time;
    assert_eq!(first(&bounded), first(&one_step), "the source's instant");
    assert_eq!(
        bounded.view().max_delta_word(),
        Some(bound_of(NodeClockLimits::BUILD).as_word())
    );
    assert!(!node(WhatAmI::Client).view().is_stamping());
}

/// What the clock reads of a snapshot is the snapshot's `CLOCK_MAX_FORWARD_STEP_MS`: the build's
/// for the build's snapshot, and a value the snapshot selected where the domain allows one. Turned
/// red by a `NodeClockLimits::of` that reads the build's value in place of the snapshot's.
#[test]
fn the_clock_reads_the_bound_of_the_snapshot_it_is_taken_from() {
    assert_eq!(
        NodeClockLimits::BUILD.max_forward_step_ms(),
        RuntimeLimits::BUILD.clock_max_forward_step_ms()
    );
    assert_eq!(
        NodeClockLimits::BUILD,
        NodeClockLimits::of(&RuntimeLimits::BUILD)
    );
    let build_ms = RuntimeLimits::BUILD.clock_max_forward_step_ms();
    let mut stated = RuntimeLimits::BUILD;
    if stated
        .select_clock_max_forward_step_ms(build_ms + 1)
        .is_ok()
    {
        assert_eq!(
            NodeClockLimits::of(&stated).max_forward_step_ms(),
            build_ms + 1
        );
        assert_ne!(NodeClockLimits::of(&stated), NodeClockLimits::BUILD);
    }
}

/// A node over the process's registry, the clock a session opens, holds its source and its standing
/// in the clock itself and takes nothing of the heap. Turned red by a source or a standing put
/// behind a pointer of the node's own (`NodeEpoch::own`, `StandingHome::Own`).
#[cfg(feature = "clock-source")]
#[test]
fn a_node_over_the_registry_builds_its_clock_without_the_heap() {
    let before = crate::test_heap::allocations();
    let node = PlacedNodeHlc::for_node_configured_by(
        &[0x0d],
        WhatAmI::Router,
        TimestampingEnabled::default(),
        &SessionPolicy::defaults(),
        NodeClockLimits::BUILD,
        Some(RuntimeLimits::BUILD.clock_max_forward_step_ms()),
    );
    assert_eq!(
        crate::test_heap::allocations(),
        before,
        "the clock took memory"
    );
    assert!(
        node.view().max_delta_word().is_some(),
        "the clock was built"
    );
}

/// A bound the node's configuration states is held to the build's domain of its runtime limit:
/// the build's own value and any value the domain allows are the clock's bound, and one it does not
/// allow builds no clock and says why. Turned red by a stated bound the clock ignores, or one it
/// takes past the build's domain.
#[cfg(feature = "time-hlc")]
#[test]
fn a_configured_bound_is_held_to_the_builds_domain() {
    use wz_session_core::limit_binding::LimitSpec;
    use wz_session_core::limits::ClockMaxForwardStepMs;
    let node = |max_delta_ms| {
        PlacedNodeHlc::for_node_configured_by(
            &[0x0c],
            WhatAmI::Router,
            TimestampingEnabled::default(),
            &SessionPolicy::defaults(),
            NodeClockLimits::BUILD,
            Some(max_delta_ms),
        )
    };
    let build_ms = RuntimeLimits::BUILD.clock_max_forward_step_ms();
    let own = node(build_ms);
    assert!(own.clock_refused().is_none(), "the build's own bound");
    assert_eq!(
        own.view().max_delta_word(),
        Some(bound_of(NodeClockLimits::BUILD).as_word())
    );

    // The next value is the clock's bound where the domain allows it.
    let mut allowed = RuntimeLimits::BUILD;
    if allowed
        .select_clock_max_forward_step_ms(build_ms + 1)
        .is_ok()
    {
        let stated = node(build_ms + 1);
        assert!(stated.clock_refused().is_none());
        assert_eq!(
            stated.view().max_delta_word(),
            Some(bound_of(NodeClockLimits::of(&allowed)).as_word())
        );
    }

    // A build of the default alone refuses the next value, and a build that allows a choice
    // refuses a value past the domain's ceiling where a `usize` can state one: a 32-bit
    // target's widest `usize` is the ceiling itself, so there it states nothing outside.
    let (_, most) = ClockMaxForwardStepMs::DOMAIN
        .integers()
        .expect("the bound is a range of whole milliseconds");
    let refused = [build_ms.checked_add(1), most.checked_add(1)]
        .into_iter()
        .flatten()
        .find_map(|ms| {
            let mut probe = RuntimeLimits::BUILD;
            probe
                .select_clock_max_forward_step_ms(ms)
                .err()
                .map(|why| (ms, why))
        });
    match refused {
        Some((refused_ms, outside)) => {
            let stated = node(refused_ms);
            assert_eq!(
                stated.clock_refused(),
                Some(&MaxDeltaRefused::Configured(outside))
            );
            assert!(!stated.view().is_stamping(), "no clock was built");
        }
        None => {
            assert!(
                !ClockMaxForwardStepMs::DOMAIN.is_singleton(),
                "a build of the default alone refuses the next value"
            );
            assert_eq!(
                most,
                usize::MAX,
                "only a ceiling no `usize` passes leaves nothing to refuse"
            );
            let mut widest = RuntimeLimits::BUILD;
            widest
                .select_clock_max_forward_step_ms(most)
                .expect("the ceiling is inside the domain");
            let stated = node(most);
            assert!(stated.clock_refused().is_none(), "the ceiling's bound");
            assert_eq!(
                stated.view().max_delta_word(),
                Some(bound_of(NodeClockLimits::of(&widest)).as_word())
            );
        }
    }
}

/// A bound the node does not honour is refused before the clock is built where the node builds a
/// clock over it, as the node built in one step records it, and not where it builds none: a role
/// that does not stamp, or an identity no stamp carries. The bound resolved first builds the clock
/// the one step builds. Turned red by a refusal of a node that builds no clock, by a bound that
/// lets the refusal through, and by a clock built over another bound than the one resolved.
#[cfg(feature = "time-hlc")]
#[test]
fn a_bound_is_refused_before_the_clock_only_where_a_clock_is_built() {
    use wz_session_core::limit_binding::LimitSpec;
    use wz_session_core::limits::ClockMaxForwardStepMs;
    let zid = [0x0b];
    let bound = |zid: &[u8], whatami, ms| {
        PlacedNodeHlc::bound_configured_by(
            zid,
            whatami,
            TimestampingEnabled::default(),
            NodeClockLimits::BUILD,
            Some(ms),
        )
    };
    // CONTROL: the build's own bound builds the clock over it.
    let build_ms = RuntimeLimits::BUILD.clock_max_forward_step_ms();
    let own = bound(&zid, WhatAmI::Router, build_ms).expect("the build's own bound");
    let bounded = PlacedNodeHlc::for_node_bounded(
        &zid,
        WhatAmI::Router,
        TimestampingEnabled::default(),
        &SessionPolicy::defaults(),
        own,
    );
    assert!(bounded.clock_refused().is_none());
    assert_eq!(
        bounded.view().max_delta_word(),
        Some(bound_of(NodeClockLimits::BUILD).as_word())
    );

    let (_, most) = ClockMaxForwardStepMs::DOMAIN
        .integers()
        .expect("the bound is a range of whole milliseconds");
    let refused_ms = [build_ms.checked_add(1), most.checked_add(1)]
        .into_iter()
        .flatten()
        .find(|&ms| {
            let mut probe = RuntimeLimits::BUILD;
            probe.select_clock_max_forward_step_ms(ms).is_err()
        });
    // A build whose domain no `usize` passes the ceiling of states no bound it refuses.
    let Some(refused_ms) = refused_ms else {
        return;
    };
    let refused = bound(&zid, WhatAmI::Router, refused_ms).err();
    assert!(
        matches!(refused, Some(MaxDeltaRefused::Configured(_))),
        "a router stamps, so its clock is built over the bound"
    );
    let one_step = PlacedNodeHlc::for_node_configured_by(
        &zid,
        WhatAmI::Router,
        TimestampingEnabled::default(),
        &SessionPolicy::defaults(),
        NodeClockLimits::BUILD,
        Some(refused_ms),
    );
    assert_eq!(
        refused.as_ref(),
        one_step.clock_refused(),
        "as the one step"
    );
    assert_eq!(
        bound(&zid, WhatAmI::Peer, refused_ms).is_ok(),
        !cfg!(feature = "pubsub-ts-stack"),
        "a peer stamps nothing, and builds a clock only to record interceptions"
    );
    assert!(
        bound(&[0x0b; 17], WhatAmI::Router, refused_ms).is_ok(),
        "an identity no stamp carries builds no clock"
    );
}

#[test]
fn zenoh_default_map_stamps_only_on_a_router() {
    // DEFAULT_CONFIG.json5:206 verbatim. A peer or client node must NOT
    // stamp: doing so would make wz add timestamps where zenoh does not,
    // which a foreign subscriber can see.
    let enabled = TimestampingEnabled::default();
    assert!(enabled.get(WhatAmI::Router));
    assert!(!enabled.get(WhatAmI::Peer));
    assert!(!enabled.get(WhatAmI::Client));
}

/// Every map, every role: the role reads its own entry and no other, and replacing one role's
/// entry moves only what that role reads.
///
/// # Control
///
/// Reading the peer's entry for a client (the document's third `if` returning `peer`) reds the
/// maps whose two entries differ.
#[test]
fn each_role_reads_its_own_entry_of_every_map() {
    for bits in 0u8..8 {
        let map = TimestampingEnabled {
            router: bits & 1 != 0,
            peer: bits & 2 != 0,
            client: bits & 4 != 0,
        };
        assert_eq!(map.get(WhatAmI::Router), map.router, "{map:?}");
        assert_eq!(map.get(WhatAmI::Peer), map.peer, "{map:?}");
        assert_eq!(map.get(WhatAmI::Client), map.client, "{map:?}");
        for role in [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client] {
            for on in [false, true] {
                let replaced = map.with_role(role, on);
                assert_eq!(replaced.get(role), on, "{map:?} {role:?} {on}");
                for other in [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client] {
                    if other != role {
                        assert_eq!(replaced.get(other), map.get(other), "{map:?} {role:?}");
                    }
                }
            }
        }
    }
}

/// A number that names no role stamps nothing, whatever the map says.
#[test]
fn a_number_that_names_no_role_stamps_nothing() {
    for role in [0u8, 3, 5, 8, 0xff] {
        assert!(
            !generated::timestamping_enabled_for(role, true, true, true),
            "{role}"
        );
    }
}

#[test]
fn the_single_boolean_spelling_applies_to_every_role() {
    // zenoh accepts `enabled: true` as well as the per-role table.
    for role in [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client] {
        assert!(TimestampingEnabled::all(true).get(role));
        assert!(!TimestampingEnabled::all(false).get(role));
    }
}

#[test]
fn a_role_gated_off_node_holds_no_clock() {
    // True in BOTH feature configs (a build without `time-hlc` never
    // stamps), so this test is not gated.
    let off = NodeHlc::for_node_by(
        &[0x01],
        WhatAmI::Peer,
        TimestampingEnabled::default(),
        &SessionPolicy::defaults(),
        &RuntimeLimits::BUILD,
    );
    assert!(!off.is_stamping());
    assert!(off.stamp().is_none());
    assert!(!NodeHlc::disabled().is_stamping());
}

#[cfg(feature = "time-hlc")]
#[test]
fn a_stamping_node_mints_strictly_increasing_stamps_carrying_its_zid() {
    let zid = vec![0xDE, 0xAD, 0xBE, 0xEF];
    let node = NodeHlc::for_node_by(
        &zid,
        WhatAmI::Router,
        TimestampingEnabled::default(),
        &SessionPolicy::defaults(),
        &RuntimeLimits::BUILD,
    );
    assert!(node.is_stamping());
    let mut prev = 0u64;
    for _ in 0..1000 {
        let stamp = node.stamp().expect("a router-role node stamps");
        assert_eq!(stamp.zid, zid, "the stamp carries the NODE identity");
        assert!(
            stamp.time > prev,
            "HLC stamps must strictly increase: {} !> {prev}",
            stamp.time
        );
        prev = stamp.time;
    }
}

#[test]
fn a_node_that_does_not_stamp_gives_a_reply_no_stamp() {
    use wz_session_core::reply_stage::ReplyClock;
    let off = NodeHlc::for_node_by(
        &[0x01],
        WhatAmI::Peer,
        TimestampingEnabled::default(),
        &SessionPolicy::defaults(),
        &RuntimeLimits::BUILD,
    );
    assert!(off.next_stamp().is_none());
    assert!(NodeHlc::disabled().next_stamp().is_none());
}

#[cfg(feature = "time-hlc")]
#[test]
fn a_stamping_node_stamps_a_reply_with_its_own_identity_and_a_later_time_each_time() {
    use wz_session_core::reply_stage::ReplyClock;
    let zid = [0xDE, 0xAD, 0xBE, 0xEF];
    let node = NodeHlc::for_node_by(
        &zid,
        WhatAmI::Router,
        TimestampingEnabled::default(),
        &SessionPolicy::defaults(),
        &RuntimeLimits::BUILD,
    );
    let first = node.next_stamp().expect("a router-role node stamps");
    let second = node.next_stamp().expect("and again");
    assert_eq!(first.zid.as_slice(), &zid);
    assert!(
        second.time > first.time,
        "one clock, so a later reply is a later time"
    );
    assert_eq!(
        first.parts().zid,
        &zid,
        "the borrowed parts a staged reply carries are the stamp's"
    );
}

/// Every stamp of a node's clock carries the node's identity, and no timestamp carries one past
/// sixteen bytes (`TimestampZid`), as no zenoh id is longer: upstream's id is a `uhlc::ID`
/// (`commons/zenoh-protocol/src/core/mod.rs` @ `pub struct ZenohIdProto(uhlc::ID);`), sixteen
/// bytes at most. So such a node holds no clock at all, rather than one that says it stamps and
/// gives no stamp: nothing it stamps, lends or absorbs goes through a clock.
#[cfg(feature = "time-hlc")]
#[test]
fn a_node_whose_identity_is_longer_than_a_timestamp_carries_holds_no_clock() {
    use wz_session_core::reply_stage::ReplyClock;
    let node = NodeHlc::for_node_by(
        &[7; 17],
        WhatAmI::Router,
        TimestampingEnabled::default(),
        &SessionPolicy::defaults(),
        &RuntimeLimits::BUILD,
    );
    assert!(
        !node.is_stamping(),
        "no clock is built for an identity no stamp can carry"
    );
    assert_eq!(node.data_stamp(), DataStamp::NoClock, "no data is stamped");
    assert!(node.next_stamp().is_none(), "no reply is stamped");
    assert_eq!(node.stamp_zid(), None, "no identity is lent");
    assert_eq!(node.absorb_word(1), None, "no remote time is taken in");
    assert!(
        node.clock_refused().is_none(),
        "the bound is not why there is no clock"
    );
    #[cfg(feature = "pubsub-ts-stack")]
    assert!(
        node.interception_timestamp().is_none(),
        "no interception is recorded with it either"
    );
}

/// A physical clock that never moves, so the only remaining source of
/// increase is the HLC's logical counter. See `build_clock` for why the
/// discriminating tests below cannot use the real one.
#[cfg(feature = "time-hlc")]
struct FrozenEpoch;

#[cfg(feature = "time-hlc")]
impl wz_session_core::epoch::EpochSource for FrozenEpoch {
    fn try_since_epoch(
        &self,
    ) -> Result<wz_session_core::epoch::SinceEpoch, wz_session_core::epoch::EpochUnavailable> {
        Ok(wz_session_core::epoch::SinceEpoch {
            secs: 1_700_000_000,
            nanos: 0,
        })
    }
}

/// A source that cannot say what time it is: a clock never set.
#[cfg(feature = "time-hlc")]
struct UnsetEpoch;

#[cfg(feature = "time-hlc")]
impl wz_session_core::epoch::EpochSource for UnsetEpoch {
    fn try_since_epoch(
        &self,
    ) -> Result<wz_session_core::epoch::SinceEpoch, wz_session_core::epoch::EpochUnavailable> {
        Err(wz_session_core::epoch::EpochUnavailable)
    }
}

/// A standing of a node's own, as a node over the system clock keeps.
#[cfg(feature = "time-hlc")]
fn own_standing() -> StandingHome {
    StandingHome::Own(Box::default())
}

/// The bound a node runs with when the environment states none: the build's.
#[cfg(feature = "time-hlc")]
fn build_bound() -> wz_session_core::ntp64::Ntp64 {
    max_delta_from(Err(std::env::VarError::NotPresent), NodeClockLimits::BUILD)
        .expect("the build's own bound is honoured")
}

/// The identity of a clock a test builds by hand.
#[cfg(feature = "time-hlc")]
fn clock_id(zid: &[u8]) -> wz_session_core::sample::TimestampZid {
    wz_session_core::sample::TimestampZid::new(zid).expect("an id of at most sixteen bytes")
}

/// A stamping node whose physical clock is frozen.
#[cfg(feature = "time-hlc")]
fn frozen_node(zid: &[u8]) -> NodeHlc {
    let clock = alloc::sync::Arc::new(build_clock(
        clock_id(zid),
        NodeEpoch::own(FrozenEpoch),
        own_standing(),
        build_bound(),
    ));
    NodeHlc {
        #[cfg(feature = "pubsub-ts-stack")]
        interception_clock: Some(clock.clone()),
        clock: Some(clock),
        #[cfg(feature = "codec-push")]
        drop_future_timestamp: false,
        trusted_only: false,
        clock_refused: None,
    }
}

/// A stamping node whose clock is frozen and whose `clock-quality-stamping` policy is the one
/// named, so a test says which value it is about whatever the build states.
#[cfg(feature = "time-hlc")]
fn frozen_node_with_policy(zid: &[u8], trusted_only: bool) -> NodeHlc {
    frozen_node(zid).with_trusted_only_stamping(trusted_only)
}

#[cfg(feature = "time-hlc")]
#[test]
fn the_policy_always_stamps_with_a_clock_no_reference_was_reported_for() {
    let node = frozen_node_with_policy(&[0x01], false);
    assert!(node.stamp().is_some(), "`always` ignores the standing");
    assert_eq!(node.unstamped(), 0);
}

/// The policy is the stamper's and not the clock's: a node whose untrusted clock stamps none of the
/// data it passes on still gives a time to a caller that reads the clock, as upstream's clock
/// always does, and that time is the same clock's, so the next stamp the policy lets through is
/// above it.
#[cfg(feature = "time-hlc")]
#[test]
fn trusted_only_holds_back_the_stamps_of_data_and_not_the_clock() {
    let node = frozen_node_with_policy(&[0x01], true);
    assert!(
        node.stamp().is_none(),
        "no reference yet: the node stamps no data"
    );
    let read = node.clock_stamp().expect("a reading of the clock").time;
    let word = node.next_word().expect("the clock lent as uhlc's");
    assert!(
        word > read,
        "one clock: the lent read follows the plain read"
    );
    assert!(node.report_sync_acquired());
    let stamped = node.stamp().expect("a reference is followed").time;
    assert!(stamped > word, "the stamp of data is the same clock's next");
}

/// The reason comes with the absence: the policy's refusal is `Withheld`, a node without a clock
/// is `NoClock`, and once the clock is trusted the stamp is the clock's, as `stamp` gives it.
#[cfg(feature = "time-hlc")]
#[test]
fn the_data_stamp_names_why_there_is_none() {
    let node = frozen_node_with_policy(&[0x01], true);
    assert_eq!(node.data_stamp(), DataStamp::Withheld);
    assert!(node.report_sync_acquired());
    assert!(matches!(node.data_stamp(), DataStamp::Stamped(_)));
    assert_eq!(NodeHlc::disabled().data_stamp(), DataStamp::NoClock);
    assert!(matches!(
        frozen_node_with_policy(&[0x01], false).data_stamp(),
        DataStamp::Stamped(_)
    ));
}

/// A node stamps by the `clock-quality-stamping` policy of the snapshot its creator handed it,
/// whatever the build states: each value the build's domain holds gives a node whose untrusted
/// clock withholds the stamp of data exactly when that value is `trusted-only`.
#[cfg(feature = "time-hlc")]
#[test]
fn a_node_stamps_by_the_snapshot_it_is_handed() {
    use wz_session_core::policy::ClockQualityStamping;
    let mut built = 0;
    for value in [
        ClockQualityStamping::Always,
        ClockQualityStamping::TrustedOnly,
    ] {
        let mut policy = SessionPolicy::defaults();
        if policy.select_clock_quality_stamping(value).is_err() {
            // The build's domain leaves this value out: no creator can hand it.
            continue;
        }
        let node = NodeHlc::for_node_over_source_by(
            &[0x01],
            WhatAmI::Router,
            TimestampingEnabled::default(),
            FrozenEpoch,
            &policy,
            &RuntimeLimits::BUILD,
        );
        assert_eq!(
            node.data_stamp() == DataStamp::Withheld,
            value == ClockQualityStamping::TrustedOnly,
            "{}",
            value.id()
        );
        built += 1;
    }
    assert!(built >= 1, "the build's domain holds at least its default");
}

/// A time given to the clock is one of its stamps: past the ones before it, and the clock's own
/// next is past it, with the last of them read back. Turned red by a word given apart from the
/// clock's stamps.
#[cfg(feature = "time-hlc")]
#[test]
fn a_word_given_to_the_clock_is_one_of_its_stamps() {
    let node = frozen_node(&[0x01]);
    let clock = node.view();
    assert_eq!(clock.last_word(), None, "no stamp was given yet");
    let stamp = clock.clock_stamp().expect("the node holds a clock").time;
    assert_eq!(clock.last_word(), Some(stamp));
    assert_eq!(clock.give_word(stamp + 7), Some(stamp + 7));
    assert_eq!(clock.give_word(stamp), Some(stamp + 8), "behind the last");
    let next = clock.clock_stamp().expect("and gives another").time;
    assert_eq!(next, stamp + 9);

    let none = NodeHlc::disabled();
    assert_eq!(none.view().give_word(1), None);
    assert_eq!(none.view().last_word(), None);
}

#[cfg(feature = "time-hlc")]
#[test]
fn a_node_that_holds_no_clock_gives_no_reading_either() {
    let node = NodeHlc::disabled();
    assert!(node.clock_stamp().is_none());
    assert!(node.stamp().is_none());
    assert!(node.next_word().is_none());
}

#[cfg(feature = "time-hlc")]
#[test]
fn the_policy_trusted_only_stamps_nothing_until_a_reference_is_reported_and_after_it_is_lost() {
    let node = frozen_node_with_policy(&[0x01], true);
    assert!(node.stamp().is_none(), "no reference yet");

    assert!(node.report_sync_acquired());
    assert!(node.stamp().is_some(), "a reference is followed");

    assert!(node.report_sync_lost());
    #[cfg(not(feature = "clock-source"))]
    assert!(
        node.stamp().is_none(),
        "without a registered clock a loss is untrusted"
    );
    #[cfg(feature = "clock-source")]
    {
        assert!(node.stamp().is_some(), "held over, within the host's bound");
        assert!(node.report_holdover_expired());
        assert!(node.stamp().is_none(), "free running is not trusted");
    }

    assert!(node.report_sync_acquired());
    assert!(node.stamp().is_some(), "a reference back is followed again");
}

#[cfg(feature = "clock-source")]
#[test]
fn a_node_reads_a_source_registered_after_it_was_built_and_none_it_stamps_nothing() {
    use crate::clock_registry::{ClockRegistry, ClockSlot};
    // The two clocks the test registers in turn, as one type a registry holds in place.
    enum Registered {
        Ahead(AheadEpoch),
        Unset(UnsetEpoch),
    }
    impl wz_session_core::epoch::EpochSource for Registered {
        fn try_since_epoch(
            &self,
        ) -> Result<wz_session_core::epoch::SinceEpoch, wz_session_core::epoch::EpochUnavailable>
        {
            match self {
                Self::Ahead(clock) => clock.try_since_epoch(),
                Self::Unset(clock) => clock.try_since_epoch(),
            }
        }
    }
    let places = Vec::from_iter((0..2).map(|_| ClockSlot::new())).leak();
    let registry: &'static ClockRegistry<'static, Registered> =
        Box::leak(Box::new(ClockRegistry::over(places)));
    let node = NodeHlc::for_node_with_registry_by(
        &[0x05],
        WhatAmI::Router,
        TimestampingEnabled::default(),
        registry,
        &SessionPolicy::defaults(),
        &RuntimeLimits::BUILD,
    );
    assert!(
        node.stamp().is_some(),
        "nothing registered: the system clock"
    );

    // The application's own clock, registered after the node exists: its date is the node's. It
    // is set ahead of the system clock because a hybrid logical clock never goes back: a source
    // that read earlier than the stamp already made would be stamped over, not followed.
    struct AheadEpoch;
    impl wz_session_core::epoch::EpochSource for AheadEpoch {
        fn try_since_epoch(
            &self,
        ) -> Result<wz_session_core::epoch::SinceEpoch, wz_session_core::epoch::EpochUnavailable>
        {
            Ok(wz_session_core::epoch::SinceEpoch {
                secs: 4_000_000_000,
                nanos: 0,
            })
        }
    }
    let id = registry
        .register(Registered::Ahead(AheadEpoch))
        .expect("room for one source");
    let stamp = node.stamp().expect("the registered source answers");
    assert_eq!(
        stamp.time >> 32,
        4_000_000_000,
        "the stamp carries the registered clock's seconds, not the system's"
    );

    // A registered clock that does not know the date leaves the node without one.
    registry.unregister(id);
    registry
        .register(Registered::Unset(UnsetEpoch))
        .expect("room");
    assert!(
        node.stamp().is_none(),
        "the system clock is not the fallback of a clock the application chose"
    );
}

#[cfg(feature = "clock-source")]
#[test]
fn nodes_over_one_registry_share_its_standing_and_the_host_reports_through_either() {
    use crate::clock_registry::{ClockRegistry, ClockSlot};
    let places = Vec::from_iter([ClockSlot::new()]).leak();
    let registry: &'static ClockRegistry<'static, UnsetEpoch> =
        Box::leak(Box::new(ClockRegistry::over(places)));
    let build = |zid: u8| {
        NodeHlc::for_node_with_registry_by(
            &[zid],
            WhatAmI::Router,
            TimestampingEnabled::default(),
            registry,
            &SessionPolicy::defaults(),
            &RuntimeLimits::BUILD,
        )
        .with_trusted_only_stamping(true)
    };
    let (one, two) = (build(1), build(2));
    assert!(
        one.stamp().is_none() && two.stamp().is_none(),
        "nothing reported yet"
    );

    // The host reports to the registry, which it holds, and not to either node.
    assert!(registry.standing().report_sync_acquired());
    assert!(one.stamp().is_some() && two.stamp().is_some());

    // A report through a node is the same report.
    assert!(one.report_sync_lost());
    assert_eq!(registry.standing().changes(), 2);
}

#[cfg(feature = "time-hlc")]
#[test]
fn clones_share_one_standing() {
    let node = frozen_node_with_policy(&[0x01], true);
    let other = node.clone();
    node.report_sync_acquired();
    assert!(
        other.stamp().is_some(),
        "a report through one handle is seen by the other"
    );
}

#[test]
fn a_node_with_no_clock_has_no_standing_to_report() {
    let node = NodeHlc::disabled();
    assert!(!node.report_sync_acquired());
    assert!(!node.report_sync_lost());
    assert_eq!(node.unstamped(), 0);
}

#[cfg(feature = "time-hlc")]
#[test]
fn a_node_whose_source_cannot_say_the_time_stamps_nothing() {
    let clock = alloc::sync::Arc::new(build_clock(
        clock_id(&[0x01]),
        NodeEpoch::own(UnsetEpoch),
        own_standing(),
        build_bound(),
    ));
    let node = NodeHlc {
        #[cfg(feature = "pubsub-ts-stack")]
        interception_clock: Some(clock.clone()),
        clock: Some(clock),
        #[cfg(feature = "codec-push")]
        drop_future_timestamp: false,
        trusted_only: false,
        clock_refused: None,
    };
    #[cfg(feature = "pubsub-ts-stack")]
    assert!(
        node.interception_timestamp().is_none(),
        "nor does it record an interception with a date it does not have"
    );
    assert!(
        node.is_stamping(),
        "the node has a clock; the clock has no date"
    );
    assert!(node.stamp().is_none());
}

/// Absent, the bound is the build's; stated, it is the number stated when the build allows it for
/// `CLOCK_MAX_FORWARD_STEP_MS`, and otherwise refused by that limit's own reason.
#[cfg(feature = "time-hlc")]
#[test]
fn the_bound_is_the_builds_unless_the_variable_states_one_the_build_allows() {
    use wz_session_core::limit_binding::{LimitSpec, LimitValue};
    use wz_session_core::limits::ClockMaxForwardStepMs;
    use wz_session_core::ntp64::Ntp64;
    let ms = |n: u64| Ntp64::from_duration(core::time::Duration::from_millis(n));
    let stated = |text: &str| max_delta_from(Ok(String::from(text)), NodeClockLimits::BUILD);
    let build = wz_session_core::caps::CLOCK_MAX_FORWARD_STEP_MS as u64;
    assert_eq!(
        max_delta_from(Err(std::env::VarError::NotPresent), NodeClockLimits::BUILD),
        Ok(ms(build))
    );
    assert_eq!(
        stated(&build.to_string()),
        Ok(ms(build)),
        "the build's own value is allowed by every build"
    );
    let allows = |n: usize| ClockMaxForwardStepMs::DOMAIN.contains(LimitValue::Integer(n));
    for n in [0usize, 20, 3000, u32::MAX as usize] {
        match stated(&n.to_string()) {
            Ok(bound) => {
                assert!(allows(n), "{n} is taken although the build refuses it");
                assert_eq!(bound, ms(n as u64));
            }
            Err(MaxDeltaRefused::OutsideDomain(outside)) => {
                assert!(!allows(n), "{n} is refused although the build allows it");
                assert_eq!(outside.limit, "CLOCK_MAX_FORWARD_STEP_MS");
            }
            Err(other) => panic!("{n} is refused as {other:?}"),
        }
    }
    assert!(
        matches!(
            stated("4294967296"),
            Err(MaxDeltaRefused::OutsideDomain(_) | MaxDeltaRefused::TooLarge { .. })
        ),
        "past the limit's domain on every build"
    );
}

/// A stated value that is not a whole number of milliseconds is refused by name, never replaced
/// by the build's: the values `uhlc`'s `s.parse()` into a `u64` panics on, including one with
/// spaces around it, and one that is not Unicode.
#[cfg(feature = "time-hlc")]
#[test]
fn a_bound_that_is_not_a_whole_number_of_milliseconds_is_refused_and_not_defaulted() {
    for text in ["soon", "-5", " 3000 ", "", "1.5", "18446744073709551616"] {
        assert_eq!(
            max_delta_from(Ok(String::from(text)), NodeClockLimits::BUILD),
            Err(MaxDeltaRefused::NotMilliseconds {
                stated: String::from(text)
            }),
            "`{text}`"
        );
    }
    let not_unicode = max_delta_from(
        Err(std::env::VarError::NotUnicode(std::ffi::OsString::from(
            "x",
        ))),
        NodeClockLimits::BUILD,
    );
    assert_eq!(not_unicode, Err(MaxDeltaRefused::NotUnicode));
    let refusal = max_delta_from(Ok(String::from("soon")), NodeClockLimits::BUILD).unwrap_err();
    assert!(
        refusal.to_string().contains("UHLC_MAX_DELTA_MS") && refusal.to_string().contains("soon"),
        "the refusal names the variable and the value: {refusal}"
    );
}

/// What the host's environment states is read as `std::env::var` reads it: no value is nothing
/// stated, UTF-8 is its text and other bytes are not Unicode, so a build without `std` opens with
/// and refuses the bounds a build with it does. Turned red by a `stated_of` that drops the value,
/// or that reads bytes that are not UTF-8 as text.
#[cfg(all(feature = "time-hlc", feature = "std"))]
#[test]
fn the_host_s_environment_is_read_as_std_reads_it() {
    let limits = NodeClockLimits::BUILD;
    assert_eq!(
        max_delta_of(stated_of(None), limits),
        max_delta_from(Err(std::env::VarError::NotPresent), limits)
    );
    assert_eq!(
        max_delta_of(stated_of(Some(b"soon")), limits),
        Err(MaxDeltaRefused::NotMilliseconds {
            stated: String::from("soon")
        })
    );
    assert_eq!(
        max_delta_of(stated_of(Some(&[0xff, 0xfe])), limits),
        Err(MaxDeltaRefused::NotUnicode)
    );
    let build = wz_session_core::caps::CLOCK_MAX_FORWARD_STEP_MS.to_string();
    let read = max_delta_of(stated_of(Some(build.as_bytes())), limits);
    assert!(read.is_ok(), "the build's own bound is honoured");
    assert_eq!(read, max_delta_from(Ok(build), limits));
}

/// Nothing stated is the bound of the runtime limits the node's creator handed it, the one a node
/// opens with when the variable is unset.
#[cfg(feature = "time-hlc")]
#[test]
fn nothing_stated_is_the_bound_of_the_runtime_limits() {
    use wz_session_core::ntp64::Ntp64;
    let build = wz_session_core::caps::CLOCK_MAX_FORWARD_STEP_MS as u64;
    assert_eq!(
        max_delta_of(Stated::Absent, NodeClockLimits::BUILD),
        Ok(Ntp64::from_duration(core::time::Duration::from_millis(
            build
        )))
    );
    assert_eq!(
        max_delta_of(Stated::Absent, NodeClockLimits::BUILD),
        max_delta_from(Err(std::env::VarError::NotPresent), NodeClockLimits::BUILD)
    );
}

/// A node whose stated bound is refused is built without the clock it was to have, and says why;
/// a node that builds no clock is not refused for a bound it would not use.
#[cfg(feature = "time-hlc")]
#[test]
fn a_node_whose_stated_bound_is_refused_holds_no_clock_and_says_why() {
    let refused = max_delta_from(Ok(String::from("soon")), NodeClockLimits::BUILD).unwrap_err();
    let stamping = SessionPolicy::defaults().clock_quality_stamping();
    let node = |whatami: WhatAmI, bound| {
        NodeHlc::over_source_bounded(
            &[0x01],
            whatami,
            TimestampingEnabled::default(),
            FrozenEpoch,
            own_standing(),
            stamping,
            bound,
        )
    };

    let router = node(WhatAmI::Router, Err(refused.clone()));
    assert_eq!(router.clock_refused(), Some(&refused));
    assert!(!router.is_stamping());
    assert_eq!(router.data_stamp(), DataStamp::NoClock);
    assert_eq!(router.max_delta_word(), None);
    #[cfg(feature = "pubsub-ts-stack")]
    assert!(router.interception_timestamp().is_none());

    let peer = node(WhatAmI::Peer, Err(refused.clone()));
    assert!(!peer.is_stamping());
    assert_eq!(
        peer.clock_refused().is_some(),
        cfg!(feature = "pubsub-ts-stack"),
        "a peer builds a clock only to record interceptions"
    );

    let honoured = node(WhatAmI::Router, Ok(build_bound()));
    assert_eq!(honoured.clock_refused(), None);
    assert!(honoured.is_stamping());
    assert_eq!(honoured.max_delta_word(), Some(build_bound().as_word()));
}

/// `CLOCK_MAX_FORWARD_STEP_MS` with nothing stated: a node whose creator hands it the build's
/// runtime limits runs its clock with the build's bound.
#[cfg(feature = "time-hlc")]
#[test]
fn clock_max_forward_step_ms_with_nothing_stated_holds_the_builds_bound() {
    let build = wz_session_core::ntp64::Ntp64::from_duration(core::time::Duration::from_millis(
        wz_session_core::caps::CLOCK_MAX_FORWARD_STEP_MS as u64,
    ));
    let limits = RuntimeLimits::defaults();
    assert_eq!(
        max_delta_from(
            Err(std::env::VarError::NotPresent),
            NodeClockLimits::of(&limits)
        ),
        Ok(build)
    );
    let node = NodeHlc::for_node_over_source_by(
        &[0x01],
        WhatAmI::Router,
        TimestampingEnabled::default(),
        FrozenEpoch,
        &SessionPolicy::defaults(),
        &limits,
    );
    // The creator's door reads the environment too, so the node holds what the two resolve to.
    let resolved = max_delta_from(
        std::env::var(MAX_DELTA_VARIABLE),
        NodeClockLimits::of(&limits),
    );
    assert_eq!(
        node.max_delta_word(),
        resolved.ok().map(|bound| bound.as_word())
    );
}

/// `CLOCK_MAX_FORWARD_STEP_MS` stated in the runtime limits the creator hands: the clock runs with
/// the stated bound, and `UHLC_MAX_DELTA_MS`, where the environment states it, is selected over
/// it. A build that keeps the build's value alone refuses the statement itself.
#[cfg(feature = "time-hlc")]
#[test]
fn clock_max_forward_step_ms_stated_is_the_bound_the_clock_runs_with() {
    use wz_session_core::limit_binding::LimitSpec;
    use wz_session_core::limits::ClockMaxForwardStepMs;
    use wz_session_core::ntp64::Ntp64;
    let ms = |n: usize| Ntp64::from_duration(core::time::Duration::from_millis(n as u64));
    let build = wz_session_core::caps::CLOCK_MAX_FORWARD_STEP_MS;
    let value = if build == 20 { 30 } else { 20 };
    let mut limits = RuntimeLimits::defaults();
    let selected = limits.select_clock_max_forward_step_ms(value);
    if ClockMaxForwardStepMs::DOMAIN.is_singleton() {
        assert!(selected.is_err(), "a build of one value refuses another");
        return;
    }
    selected.expect("the value is inside the domain");
    let stated = max_delta_from(
        Err(std::env::VarError::NotPresent),
        NodeClockLimits::of(&limits),
    );
    assert_eq!(stated, Ok(ms(value)));
    let node = NodeHlc::over_source_bounded(
        &[0x01],
        WhatAmI::Router,
        TimestampingEnabled::default(),
        FrozenEpoch,
        own_standing(),
        SessionPolicy::defaults().clock_quality_stamping(),
        stated,
    );
    assert_eq!(node.max_delta_word(), Some(ms(value).as_word()));
    let through_creator = NodeHlc::for_node_over_source_by(
        &[0x01],
        WhatAmI::Router,
        TimestampingEnabled::default(),
        FrozenEpoch,
        &SessionPolicy::defaults(),
        &limits,
    );
    let resolved = max_delta_from(
        std::env::var(MAX_DELTA_VARIABLE),
        NodeClockLimits::of(&limits),
    );
    assert_eq!(
        through_creator.max_delta_word(),
        resolved.ok().map(|bound| bound.as_word())
    );
    assert_eq!(
        max_delta_from(Ok(build.to_string()), NodeClockLimits::of(&limits)),
        Ok(ms(build)),
        "the variable moves the bound over what the creator stated"
    );
}

/// A node of a build without the clock reads no bound, so it never refuses one.
#[test]
fn a_node_built_by_its_creator_reports_no_refusal_when_the_variable_is_unset_or_unread() {
    let node = NodeHlc::for_node_by(
        &[0x01],
        WhatAmI::Router,
        TimestampingEnabled::default(),
        &SessionPolicy::defaults(),
        &RuntimeLimits::BUILD,
    );
    if std::env::var_os(MAX_DELTA_VARIABLE).is_none() || cfg!(not(feature = "time-hlc")) {
        assert_eq!(node.clock_refused(), None);
    }
}

#[cfg(feature = "time-hlc")]
#[test]
fn clones_share_one_clock_rather_than_forking_it() {
    // THE DEFECT THIS MODULE EXISTS TO REMOVE, as a RED-reproducing test.
    // Before R311y450 each consumer built its own HLC from the same node
    // zid, so two clocks derived the SAME `uhlc::ID` while keeping separate
    // `last_time`; two stamps minted "simultaneously" through different
    // consumers could then collide on `(time, zid)`.
    //
    // The physical clock MUST be frozen for this to discriminate. Measured:
    // with the real wall clock this same assertion PASSES against two
    // independently built clocks — the physical advance between reads hides
    // the fork — so a wall-clock version of this test would have gone green
    // on the broken code. Frozen, a forked pair repeats time words (each
    // counts up from the same frozen instant on its own `last_time`) and the
    // strict-increase assertion fails; one shared clock cannot repeat.
    let node = frozen_node(&[0x07]);
    let other = node.clone();
    let mut prev = 0u64;
    for _ in 0..500 {
        for stamp in [
            node.stamp().expect("stamping"),
            other.stamp().expect("stamping"),
        ] {
            assert!(
                stamp.time > prev,
                "interleaved stamps from two handles must share one counter: {} !> {prev}",
                stamp.time
            );
            prev = stamp.time;
        }
    }
}

#[cfg(feature = "time-hlc")]
#[test]
fn the_logical_counter_advances_under_a_frozen_physical_clock() {
    // Isolate the counter: with the physical clock frozen the only way
    // successive timestamps can increase is the low-CSIZE-bit counter (the
    // `else { last_time += 1 }` branch inside uhlc). The real-clock
    // monotonicity test above cannot prove this — its clock may always
    // advance on its own.
    let node = frozen_node(&[0x01]);
    let mut prev = node.stamp().expect("stamping").time;
    for _ in 0..16 {
        let next = node.stamp().expect("stamping").time;
        assert!(
            next > prev,
            "frozen clock: counter must advance: {next} !> {prev}"
        );
        prev = next;
    }
}

// ── The forward-path stamp (`treat_timestamp`), the zenoh macro mirror.
//
// These need `codec-push` (the Push codec) and `pubsub-timestamp` (the
// send-side gate `set_push_timestamp` routes through — with it off a forward
// stamp is a deliberate no-op, so asserting a timestamp appeared would be
// asserting against the gate).
#[cfg(all(feature = "codec-push", feature = "pubsub-timestamp"))]
mod forward_stamp {
    use super::*;
    use wz_session_core::push_build::build_push_literal;
    // The stamping-path fixtures and their builders exist only where a clock
    // can exist — without `time-hlc` the only reachable branch is the
    // non-stamping one below, and an unconditional import would be dead
    // (this crate denies warnings).
    #[cfg(feature = "time-hlc")]
    use wz_session_core::push_build::{
        build_push_del_literal, build_push_literal_with_meta, read_publication_timestamp,
        read_push_timestamp, set_publication_timestamp,
    };

    /// The Push a destination is sent, read back owned: re-keyed only, as it came but the stamp.
    #[cfg(feature = "time-hlc")]
    fn egress(stamp: &ForwardStamp<'_, '_>) -> Option<wz_session_core::wire::PushOwned> {
        stamp
            .for_relay("demo/hlc", wz_session_core::encoded_push::Rewrite::LITERAL)
            .map(|relay| relay.to_push().expect("read back"))
    }

    /// A Put whose inline timestamp slot is empty — what a client that does
    /// not set one puts on the wire.
    fn bare_put() -> wz_session_core::wire::PushOwned {
        build_push_literal("demo/hlc", b"v").expect("build put")
    }

    /// A Put carrying `time` paired with `zid`.
    #[cfg(feature = "time-hlc")]
    fn stamped_put(time: u64, zid: &[u8]) -> wz_session_core::wire::PushOwned {
        let stamp = wz_session_core::sample::TimestampHint::new(time, zid).unwrap();
        let meta = wz_session_core::metadata::PushMetadata {
            timestamp: Some(&stamp),
            ..Default::default()
        };
        build_push_literal_with_meta("demo/hlc", b"v", &meta).expect("build stamped put")
    }

    #[test]
    fn a_non_stamping_node_leaves_the_push_byte_identical() {
        // The default path off a router, and the ONLY path on a build without
        // `time-hlc`: the forward wire is unchanged by this seam existing.
        let node = NodeHlc::for_node_by(
            &[0x01],
            WhatAmI::Peer,
            TimestampingEnabled::default(),
            &SessionPolicy::defaults(),
            &RuntimeLimits::BUILD,
        );
        let before = bare_put();
        let mut after = before.clone();
        node.treat_timestamp(&mut after);
        assert_eq!(before, after, "a non-stamping node must not touch the Push");
    }

    #[cfg(feature = "time-hlc")]
    #[test]
    fn a_trusted_only_node_relays_a_bare_put_unstamped_until_its_clock_is_followed() {
        let node = frozen_node_with_policy(&[0xA1], true);
        let before = bare_put();

        let mut untrusted = before.clone();
        assert_eq!(
            node.treat_timestamp(&mut untrusted),
            TimestampVerdict::Relay
        );
        assert_eq!(
            before, untrusted,
            "an untrusted clock leaves the Put as it came"
        );
        assert_eq!(node.unstamped(), 1, "and the Put is counted");

        node.report_sync_acquired();
        let mut trusted = before.clone();
        node.treat_timestamp(&mut trusted);
        assert!(
            read_push_timestamp(&trusted).is_some(),
            "a followed clock stamps"
        );
        assert_eq!(node.unstamped(), 1, "a stamped Put is not counted");
    }

    #[cfg(feature = "time-hlc")]
    #[test]
    fn an_untrusted_clock_does_not_judge_a_future_timestamp_nor_drop_it() {
        // Dropping needs a judgement, and a clock that is not to be trusted has none to give.
        let node = frozen_node_with_policy(&[0xA1], true).with_drop_future_timestamp(true);
        let far = stamped_put(u64::MAX - 1, &[0xB2]);
        let mut push = far.clone();
        assert_eq!(node.treat_timestamp(&mut push), TimestampVerdict::Relay);
        assert_eq!(far, push);
    }

    /// A message handed on as it lies takes `treat_timestamp`'s rule over its parts: a bare Put is
    /// stamped with this node's id, a delete is handed as it came, and a Put past the drift bound is
    /// dropped under the drop knob. The CONTROL is a role that does not stamp, which hands the bare
    /// Put as it came. Turned red by a `treat_received` that stamps where the role does not, or
    /// stamps a delete.
    #[cfg(feature = "time-hlc")]
    #[test]
    fn a_received_message_takes_the_rule_of_a_relayed_one() {
        let node_zid = [0xA3];
        let node = |whatami| {
            NodeHlc::for_node_by(
                &node_zid,
                whatami,
                TimestampingEnabled::default(),
                &SessionPolicy::defaults(),
                &RuntimeLimits::BUILD,
            )
        };
        let router = node(WhatAmI::Router);
        let stamp = router
            .view()
            .treat_received(true, None)
            .expect("a bare Put is handed on")
            .expect("and stamped");
        assert_eq!(stamp.zid_prefix(), &node_zid[..], "with this node's id");
        assert!(
            matches!(router.view().treat_received(false, None), Some(None)),
            "a delete is handed as it came"
        );
        assert!(
            matches!(
                node(WhatAmI::Peer).view().treat_received(true, None),
                Some(None)
            ),
            "CONTROL: a role that does not stamp"
        );
        let future = crate::timestamp_source::wall_clock_ntp64() + (10u64 << 32);
        let far = wz_session_core::sample::TimestampHint::new(future, &[0x0B]).expect("a short id");
        assert!(
            node(WhatAmI::Router)
                .with_drop_future_timestamp(true)
                .view()
                .treat_received(true, Some(far))
                .is_none(),
            "a Put past the drift bound is dropped under the knob"
        );
    }

    #[cfg(feature = "time-hlc")]
    #[test]
    fn an_untimestamped_put_gets_one_and_the_header_bit_agrees() {
        // zenoh `pubsub.rs:203-205` — "Timestamp not present; add one". THE
        // foreign-observable branch: a pico subscriber prints
        // `with timestamp:` only when the field is present.
        let node_zid = [0xA1, 0xB2];
        let node = NodeHlc::for_node_by(
            &node_zid,
            WhatAmI::Router,
            TimestampingEnabled::default(),
            &SessionPolicy::defaults(),
            &RuntimeLimits::BUILD,
        );
        let mut push = bare_put();
        assert!(
            read_push_timestamp(&push).is_none(),
            "the fixture must start bare or this proves nothing"
        );
        node.treat_timestamp(&mut push);
        let ts = read_push_timestamp(&push).expect("a router stamps an un-timestamped Put");
        assert_eq!(ts.zid, node_zid, "the stamp carries the ROUTER's zid");
        assert!(
            ts.time >= (1u64 << 32),
            "a real post-epoch NTP64, not a bare counter: {}",
            ts.time
        );
        // The field and its header flag must move together — a set field with
        // `_Z_FLAG_Z_P_T` clear shifts the peer's decode of the rest of the
        // body. Checked on the wire header, not via the accessor that reads
        // the field, so this cannot pass on a field-only edit.
        let wz_codecs::push::PushOwnedVariant::CodecZenohMsgPut(put) = &push.body else {
            panic!("fixture is a Put");
        };
        assert_eq!(put.header & 0x20, 0x20, "_Z_FLAG_Z_P_T must be set");
    }

    #[cfg(feature = "time-hlc")]
    #[test]
    fn a_del_is_neither_stamped_nor_allowed_to_advance_the_clock() {
        // zenoh guards the whole macro on `if let PushBody::Put(data)`
        // (`pubsub.rs:181`). TWO properties here, and the second is the one
        // that makes the `push_is_put` guard load-bearing:
        //
        // 1. the Del passes through unchanged — which `set_push_timestamp`'s
        //    own variant match would deliver even with the guard deleted, so
        //    this assertion ALONE does not test the guard; and
        // 2. treating a Del must not MINT a timestamp, because a mint advances
        //    the node's logical counter for a message that can never carry the
        //    result.
        //
        // Only a frozen physical clock can see (2): under it each mint adds
        // exactly 1, so the delta across the treat is the witness. Measured
        // both ways — with the guard the delta is 1, with the guard deleted it
        // is 2 and this reds.
        let node = frozen_node(&[0x01]);
        assert!(node.is_stamping(), "the fixture only bites on a live clock");
        let before = build_push_del_literal("demo/hlc").expect("build del");
        let mut after = before.clone();
        let t0 = node.stamp().expect("stamping").time;
        node.treat_timestamp(&mut after);
        let t1 = node.stamp().expect("stamping").time;
        assert_eq!(before, after, "a Del must not be stamped");
        assert_eq!(
            t1 - t0,
            1,
            "treating a Del must not mint a timestamp (frozen clock: 1 per mint)"
        );
    }

    /// The publication of the node's OWN session is stamped on a delete as on a put: the session
    /// that publishes gives a time from its clock whatever the kind, where a router relaying a
    /// delete does not ([`a_del_is_neither_stamped_nor_allowed_to_advance_the_clock`]).
    #[cfg(feature = "time-hlc")]
    #[test]
    fn a_delete_of_the_nodes_own_session_is_stamped_and_the_header_bit_agrees() {
        let node = frozen_node(&[0x01]);
        let before = build_push_del_literal("demo/hlc").expect("build del");
        assert!(
            read_publication_timestamp(&before).is_none(),
            "the fixture must start bare or this proves nothing"
        );
        let mut after = before.clone();
        assert_eq!(
            node.treat_own_timestamp(&mut after),
            TimestampVerdict::Relay
        );
        let ts = read_publication_timestamp(&after).expect("the session stamps its delete");
        assert_eq!(ts.zid, vec![0x01], "the stamp carries the node's zid");
        let wz_codecs::push::PushOwnedVariant::CodecZenohMsgDel(del) = &after.body else {
            panic!("fixture is a Del");
        };
        assert_eq!(
            del.header & 0x20,
            0x20,
            "the T flag moves with the field, read off the wire header"
        );
        // And the relay of a delete is as it was: not stamped.
        let mut relayed = before.clone();
        node.treat_timestamp(&mut relayed);
        assert_eq!(before, relayed);
    }

    /// A delete that already carries its time keeps it: the session stamps what has none.
    #[cfg(feature = "time-hlc")]
    #[test]
    fn a_delete_that_carries_a_time_keeps_it_when_the_session_publishes_it() {
        let node = NodeHlc::for_node_by(
            &[0x01],
            WhatAmI::Router,
            TimestampingEnabled::default(),
            &SessionPolicy::defaults(),
            &RuntimeLimits::BUILD,
        );
        let mut push = build_push_del_literal("demo/hlc").expect("build del");
        let given = wz_session_core::sample::TimestampHint::new(1u64 << 40, &[0xB2]).unwrap();
        set_publication_timestamp(&mut push, &given).expect("sets");
        let before = push.clone();
        node.treat_own_timestamp(&mut push);
        assert_eq!(
            before, push,
            "a time within the drift bound is absorbed, not replaced"
        );
    }

    #[cfg(feature = "time-hlc")]
    #[test]
    fn an_inbound_timestamp_within_the_drift_bound_is_absorbed_not_replaced() {
        // zenoh `pubsub.rs:184-185` — `update_with_timestamp` Ok arm does
        // NOTHING to the message. The relayed Put must keep the PUBLISHER's
        // timestamp; rewriting it would destroy the ordering the publisher
        // established. Absorption is still observable locally: the node's
        // next own stamp must sort after the timestamp it just absorbed.
        let node = NodeHlc::for_node_by(
            &[0x01],
            WhatAmI::Router,
            TimestampingEnabled::default(),
            &SessionPolicy::defaults(),
            &RuntimeLimits::BUILD,
        );
        let publisher_zid = [0x0B, 0x0C];
        let inbound_time = crate::timestamp_source::wall_clock_ntp64();
        let mut push = stamped_put(inbound_time, &publisher_zid);
        node.treat_timestamp(&mut push);
        let ts = read_push_timestamp(&push).expect("still stamped");
        assert_eq!(
            (ts.time, ts.zid.as_slice()),
            (inbound_time, publisher_zid.as_slice()),
            "an absorbed timestamp must survive the relay untouched"
        );
        assert!(
            node.stamp().expect("stamping").time > inbound_time,
            "the absorbed timestamp must have advanced this node's clock"
        );
    }

    #[cfg(feature = "time-hlc")]
    #[test]
    fn an_inbound_timestamp_beyond_the_drift_bound_is_replaced() {
        // The error arm: uhlc rejects a timestamp further ahead than its
        // 500ms drift bound, and zenoh's shipped `drop_future_timestamp:
        // false` (`DEFAULT_CONFIG.json5:207-209`) RETIMESTAMPS rather than
        // dropping. 10s ahead is two orders of magnitude past the bound, so
        // this does not sit near a threshold.
        let node_zid = [0x01];
        let node = NodeHlc::for_node_by(
            &node_zid,
            WhatAmI::Router,
            TimestampingEnabled::default(),
            &SessionPolicy::defaults(),
            &RuntimeLimits::BUILD,
        );
        let ten_seconds = 10u64 << 32;
        let future_time = crate::timestamp_source::wall_clock_ntp64() + ten_seconds;
        let mut push = stamped_put(future_time, &[0x0B, 0x0C]);
        node.treat_timestamp(&mut push);
        let ts = read_push_timestamp(&push).expect("still stamped");
        assert_ne!(
            ts.time, future_time,
            "a future timestamp past the drift bound must be replaced"
        );
        assert_eq!(ts.zid, node_zid, "the replacement carries THIS node's zid");
        assert!(
            ts.time < future_time,
            "the replacement is this node's own now, behind the rejected future"
        );
    }

    /// R2626 — `drop_future_timestamp: true` DROPS the same message the
    /// default arm re-stamps.
    ///
    /// THE TWO ARMS ARE ONE TEST ON PURPOSE. The knob's whole meaning is
    /// which of two things happens to an IDENTICAL input, so asserting the
    /// drop alone would not separate "the knob works" from "this input is
    /// rejected either way" — the default arm here is the control, and it is
    /// the same `future_time` through the same node.
    #[cfg(feature = "time-hlc")]
    #[test]
    fn the_drop_knob_drops_the_future_timestamp_the_default_arm_replaces() {
        let node_zid = [0x01];
        let ten_seconds = 10u64 << 32;
        let future_time = crate::timestamp_source::wall_clock_ntp64() + ten_seconds;

        // CONTROL: shipped default — relay, with the timestamp replaced.
        let keeps = NodeHlc::for_node_by(
            &node_zid,
            WhatAmI::Router,
            TimestampingEnabled::default(),
            &SessionPolicy::defaults(),
            &RuntimeLimits::BUILD,
        );
        let mut relayed = stamped_put(future_time, &[0x0B, 0x0C]);
        assert_eq!(
            keeps.treat_timestamp(&mut relayed),
            TimestampVerdict::Relay,
            "the shipped default must RELAY a future-stamped Put"
        );
        assert_ne!(
            read_push_timestamp(&relayed).expect("still stamped").time,
            future_time,
            "and re-stamp it, which is the arm the drop knob replaces"
        );

        // The knob ON: the same input through the same role, dropped.
        let drops = NodeHlc::for_node_by(
            &node_zid,
            WhatAmI::Router,
            TimestampingEnabled::default(),
            &SessionPolicy::defaults(),
            &RuntimeLimits::BUILD,
        )
        .with_drop_future_timestamp(true);
        let mut dropped = stamped_put(future_time, &[0x0B, 0x0C]);
        assert_eq!(
            drops.treat_timestamp(&mut dropped),
            TimestampVerdict::Drop,
            "`drop_future_timestamp: true` must report Drop for a timestamp \
             uhlc rejects"
        );
    }

    /// R2626 — the knob does NOT reach the arms that never fail.
    ///
    /// zenoh's drop lives on the `update_with_timestamp` Err branch ONLY, so
    /// a bare Put is still stamped and an in-bound timestamp is still
    /// absorbed even with the knob on. Without this, `drop_future_timestamp`
    /// could be implemented as "drop anything timestamped" and both
    /// assertions above would still pass.
    #[cfg(feature = "time-hlc")]
    #[test]
    fn the_drop_knob_leaves_the_mint_and_absorb_arms_alone() {
        let node = NodeHlc::for_node_by(
            &[0x01],
            WhatAmI::Router,
            TimestampingEnabled::default(),
            &SessionPolicy::defaults(),
            &RuntimeLimits::BUILD,
        )
        .with_drop_future_timestamp(true);

        let mut bare = bare_put();
        assert_eq!(
            node.treat_timestamp(&mut bare),
            TimestampVerdict::Relay,
            "a Put with NO timestamp cannot reach the Err arm, so the knob \
             must not touch it"
        );
        assert!(
            read_push_timestamp(&bare).is_some(),
            "and it must still be minted"
        );

        let inbound_time = crate::timestamp_source::wall_clock_ntp64();
        let mut inside = stamped_put(inbound_time, &[0x0B, 0x0C]);
        assert_eq!(
            node.treat_timestamp(&mut inside),
            TimestampVerdict::Relay,
            "a timestamp INSIDE the drift bound is absorbed, not rejected, so \
             the knob must not drop it"
        );
        assert_eq!(
            read_push_timestamp(&inside).expect("still stamped").time,
            inbound_time,
            "and it must survive the relay untouched"
        );
    }

    /// A Put no route asks the stamp for leaves the clock where it was, because upstream treats
    /// the timestamp only once the route has a destination; the first route that asks absorbs
    /// it. Both arms take the same Put through the same node, so the unasked arm cannot pass on
    /// a timestamp the clock refuses either way.
    #[cfg(feature = "time-hlc")]
    #[test]
    fn a_stamp_no_route_asks_for_leaves_the_clock_alone_and_the_first_ask_absorbs() {
        let node = frozen_node(&[0x01]);
        let t0 = node.stamp().expect("stamping").time;
        // A quarter of a second ahead of the frozen physical clock: inside the drift bound, so
        // absorbing it is the only thing that can carry the clock past it.
        let ahead = t0 + (1u64 << 30);
        let put = stamped_put(ahead, &[0xB2]);
        {
            let unasked = ForwardStamp::relayed(&node, RoutedPush::Held(&put));
            assert!(!unasked.is_taken(), "making the stamp takes nothing");
            assert_eq!(
                unasked.routed_timestamp(),
                read_push_timestamp(&put),
                "and names the Put as it arrived"
            );
        }
        let t1 = node.stamp().expect("stamping").time;
        assert!(
            t1 < ahead,
            "a Put routed nowhere must not move the clock to its timestamp"
        );
        assert_eq!(t1 - t0, 1, "nor mint for it (frozen clock: one per mint)");

        let asked = ForwardStamp::relayed(&node, RoutedPush::Held(&put));
        let routed = egress(&asked).expect("a Put inside the bound is relayed");
        assert_eq!(
            read_push_timestamp(&routed).expect("still stamped").time,
            ahead,
            "a timestamp inside the bound is absorbed, not replaced"
        );
        assert!(
            node.stamp().expect("stamping").time > ahead,
            "the first route that asks absorbs the timestamp into the clock"
        );
    }

    /// Every route after the first is given the Put the first one stamped, and the clock mints
    /// once for all of them: one Put carries one timestamp to every destination.
    #[cfg(feature = "time-hlc")]
    #[test]
    fn every_route_after_the_first_is_given_the_put_the_first_stamped() {
        let node = frozen_node(&[0x01]);
        let put = bare_put();
        let stamp = ForwardStamp::relayed(&node, RoutedPush::Held(&put));
        assert!(
            stamp.routed_timestamp().is_none(),
            "nothing is stamped before a route asks"
        );
        let t0 = node.stamp().expect("stamping").time;
        let first = egress(&stamp).expect("relayed");
        let second = egress(&stamp).expect("relayed");
        let t1 = node.stamp().expect("stamping").time;
        assert_eq!(first, second, "the second route is given the same Put");
        assert_eq!(
            read_push_timestamp(&first)
                .expect("a bare Put is minted a stamp")
                .time,
            t0 + 1,
            "minted by the first ask"
        );
        assert_eq!(
            t1 - t0,
            2,
            "the clock minted once for both asks (frozen clock: one per mint)"
        );
        assert_eq!(
            stamp.routed_timestamp(),
            read_push_timestamp(&first),
            "the routing log names the Put as it was stamped"
        );
    }

    /// The drop verdict is given to every route that asks, so a dropped Put reaches no
    /// destination, as upstream's `return` out of the route reaches none.
    #[cfg(feature = "time-hlc")]
    #[test]
    fn a_dropped_put_is_refused_to_every_route_that_asks() {
        let node = frozen_node(&[0x01]).with_drop_future_timestamp(true);
        let t0 = node.stamp().expect("stamping").time;
        let far = stamped_put(t0 + (10u64 << 32), &[0xB2]);
        let stamp = ForwardStamp::relayed(&node, RoutedPush::Held(&far));
        assert!(
            egress(&stamp).is_none(),
            "ten seconds past the drift bound with the knob on is dropped"
        );
        assert!(
            egress(&stamp).is_none(),
            "and refused to the next route as well"
        );
        assert!(stamp.is_taken());
        assert_eq!(
            stamp.routed_timestamp(),
            read_push_timestamp(&far),
            "a dropped Put is named as it arrived"
        );
    }

    /// A Put the receive lent is stamped as the same Put held whole: it is named by the timestamp
    /// it arrived with until a route asks, and the first ask makes it whole and gives it the one
    /// stamp, the same on every later ask.
    #[cfg(feature = "time-hlc")]
    #[test]
    fn a_lent_put_is_stamped_as_the_same_put_held_whole() {
        let put = bare_put();
        let wire = put.encode_to_vec();
        let view = wz_codecs::push::PushView::decode(&mut wz_codecs::SceCursor::new(&wire))
            .expect("the Put decodes where it lies");
        let (lent_node, held_node) = (frozen_node(&[0x01]), frozen_node(&[0x01]));
        let tail = wz_session_core::routed_push::tail_of(&wire, &view).expect("a head");
        let lent = ForwardStamp::relayed(&lent_node, RoutedPush::Lent(&view, tail));
        let held = ForwardStamp::relayed(&held_node, RoutedPush::Held(&put));
        assert!(
            lent.routed_timestamp().is_none(),
            "a bare Put arrives with no timestamp"
        );
        let sent = egress(&lent).expect("a bare Put is relayed");
        assert_eq!(
            Some(&sent),
            egress(&held).as_ref(),
            "stamped as the Put held whole"
        );
        assert!(read_push_timestamp(&sent).is_some(), "and minted a stamp");
        assert_eq!(
            egress(&lent),
            Some(sent.clone()),
            "the same on the next ask"
        );
        assert_eq!(lent.routed_timestamp(), read_push_timestamp(&sent));
    }

    /// A Put the receive lent is sent to a leaf as the bytes of the Put its held twin is stamped
    /// into, and the stamp is taken once for the message and the bytes alike. Turned red by bytes
    /// made without the stamp, or by a second stamp minted for the bytes.
    #[cfg(feature = "time-hlc")]
    #[test]
    fn a_lent_put_is_sent_to_a_leaf_with_the_stamp_its_held_twin_carries() {
        use wz_session_core::encoded_push::{RelayPush, Rewrite};
        let put =
            wz_session_core::push_build::build_push_aliased(5, None, b"v").expect("an aliased put");
        let wire = put.encode_to_vec();
        let view = wz_codecs::push::PushView::decode(&mut wz_codecs::SceCursor::new(&wire))
            .expect("the Put decodes where it lies");
        let tail = wz_session_core::routed_push::tail_of(&wire, &view).expect("a head");
        let (lent_node, held_node) = (frozen_node(&[0x01]), frozen_node(&[0x01]));
        let lent = ForwardStamp::relayed(&lent_node, RoutedPush::Lent(&view, tail));
        let held = ForwardStamp::relayed(&held_node, RoutedPush::Held(&put));
        let leaf = lent
            .for_relay("demo/hlc", Rewrite::LEAF)
            .expect("a bare Put is relayed");
        let stamped = egress(&held).expect("a bare Put is relayed");
        assert!(
            read_push_timestamp(&stamped).is_some(),
            "the held twin is minted a stamp"
        );
        assert_eq!(
            leaf.encode(),
            RelayPush::leaf(&stamped, "demo/hlc")
                .expect("a literal key")
                .encode(),
            "the bytes of the stamped twin"
        );
        let t = lent_node.stamp().expect("stamping").time;
        assert!(lent.for_relay("demo/hlc", Rewrite::LEAF).is_some());
        assert!(egress(&lent).is_some());
        assert_eq!(
            lent_node.stamp().expect("stamping").time,
            t + 1,
            "no ask after the first mints (frozen clock: one per mint)"
        );
        assert_eq!(
            egress(&lent),
            egress(&held),
            "the message carries the same stamp"
        );
    }

    /// A Put the node drops is sent to no leaf either. Turned red by bytes made for a dropped Put.
    #[cfg(feature = "time-hlc")]
    #[test]
    fn a_dropped_put_is_sent_to_no_leaf() {
        let node = frozen_node(&[0x01]).with_drop_future_timestamp(true);
        let t0 = node.stamp().expect("stamping").time;
        let far = stamped_put(t0 + (10u64 << 32), &[0xB2]);
        let stamp = ForwardStamp::relayed(&node, RoutedPush::Held(&far));
        assert!(stamp
            .for_relay("demo/hlc", wz_session_core::encoded_push::Rewrite::LEAF)
            .is_none());
        assert!(egress(&stamp).is_none());
    }
}

/// A Push whose stamp is settled is routed as it is: nothing is stamped on its way out.
#[cfg(feature = "codec-push")]
#[test]
fn a_settled_push_is_routed_as_it_is() {
    let put = wz_session_core::push_build::build_push_literal("demo/hlc", b"v").expect("build put");
    let stamp = ForwardStamp::settled(&put);
    assert!(stamp.is_taken(), "a settled stamp has nothing left to take");
    let relayed = stamp
        .for_relay("demo/hlc", wz_session_core::encoded_push::Rewrite::LITERAL)
        .expect("a settled Push is relayed");
    assert_eq!(relayed.as_received(), Some(&put), "as it is, lent on");
    assert_eq!(
        stamp.routed_timestamp(),
        wz_session_core::push_build::read_push_timestamp(&put)
    );
}

/// The identity is bytes the node's creator hands over, so one of any length reaches the clock:
/// one past sixteen bytes builds no clock and does not panic, and one a timestamp carries, the full
/// sixteen bytes or none, is stamped as it was given.
#[cfg(feature = "time-hlc")]
#[test]
fn an_oversized_zid_holds_no_clock_while_an_empty_or_a_full_one_stamps() {
    fn node(zid: &[u8]) -> NodeHlc {
        NodeHlc::for_node_by(
            zid,
            WhatAmI::Router,
            TimestampingEnabled::all(true),
            &SessionPolicy::defaults(),
            &RuntimeLimits::BUILD,
        )
    }
    let long = node(&[0xAB; 32]);
    assert!(!long.is_stamping());
    assert!(long.stamp().is_none());
    let full = node(&[0xAB; 16]);
    let stamp = full
        .stamp()
        .expect("sixteen bytes is an id a timestamp carries");
    assert_eq!(stamp.zid.as_slice(), &[0xAB; 16]);
    let empty = node(&[]);
    let stamp = empty.stamp().expect("an empty id is carried as well");
    assert!(stamp.zid.is_empty());
}

/// The time word and the identity of a timestamp as an interception holds it.
#[cfg(feature = "pubsub-ts-stack")]
fn read_interception(bytes: &[u8]) -> (u64, Vec<u8>) {
    let (time, used) = wz_codecs::vle::decode_zint(bytes).expect("a time word");
    let rest = &bytes[used..];
    let (len, used) = wz_codecs::vle::decode_zint(rest).expect("a length");
    (time, rest[used..used + len as usize].to_vec())
}

#[cfg(feature = "pubsub-ts-stack")]
#[test]
fn an_interception_is_stamped_with_the_zid_of_the_node_and_strictly_increases() {
    let node = NodeHlc::for_node_by(
        &[0x0A, 0x0B],
        WhatAmI::Router,
        TimestampingEnabled::default(),
        &SessionPolicy::defaults(),
        &RuntimeLimits::BUILD,
    );
    let mut prev = 0;
    for _ in 0..100 {
        let (time, id) = read_interception(&node.interception_timestamp().expect("a stamp"));
        assert_eq!(id, [0x0A, 0x0B]);
        assert!(time > prev);
        prev = time;
    }
}

/// Upstream falls back to a lazy HLC seeded with the zid when the node has none, so a peer that
/// stamps no data still records its interceptions.
#[cfg(feature = "pubsub-ts-stack")]
#[test]
fn a_node_whose_role_stamps_no_data_still_stamps_its_interceptions() {
    let peer = NodeHlc::for_node_by(
        &[0x01],
        WhatAmI::Peer,
        TimestampingEnabled::default(),
        &SessionPolicy::defaults(),
        &RuntimeLimits::BUILD,
    );
    assert!(peer.stamp().is_none(), "no data is stamped on a peer");
    let (_, id) = read_interception(&peer.interception_timestamp().expect("a stamp"));
    assert_eq!(id, [0x01]);
}

#[cfg(feature = "pubsub-ts-stack")]
#[test]
fn the_policy_trusted_only_does_not_refuse_an_interception() {
    let node = frozen_node_with_policy(&[0x01], true);
    assert!(
        node.stamp().is_none(),
        "no reference yet: no data is stamped"
    );
    assert!(
        node.interception_timestamp().is_some(),
        "the policy is about data passed on as the node's own"
    );
}

#[cfg(feature = "pubsub-ts-stack")]
#[test]
fn a_node_built_with_no_identity_records_no_interception() {
    assert!(NodeHlc::disabled().interception_timestamp().is_none());
}

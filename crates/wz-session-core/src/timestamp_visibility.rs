// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Who sees a sample's timestamp: the part of the `entity-timestamp-opt-in` policy that every
//! engine shares.
//!
//! # The decision
//!
//! A timestamp rides on a sample whether or not the entity that receives it cares. Upstream hands
//! it to every subscriber and every querier. An image that cares about the work a callback does
//! may want the opposite: the entity sees a timestamp only if it was declared to. That is a
//! decision of the declaration, so each entity states it, or takes what the snapshot of its
//! session says ([`crate::timestamp_visibility::exposed_by`]) when it states nothing, and the
//! rule is applied at one place per engine: the point where a sample or a reply is handed to the
//! entity's callback.
//!
//! # What hiding means
//!
//! A sample's or a reply's record is handed on with its timestamp cleared and every other field as
//! it is ([`crate::sink::SampleRef::without_timestamp`],
//! `crate::reply_sink::ReplyRef::without_timestamp`): the record is a few borrows, so nothing is
//! allocated, and the payload and every other field are the sample's own.
//!
//! # A time given to a publisher
//!
//! The other half of the policy is on the sending side: a caller gives a publisher one time
//! value and the publisher supplies its node's identity, so a caller cannot sign a sample as
//! another node. [`crate::timestamp_visibility::ntp64_from_unix_ms`] is the conversion for a caller whose clock counts
//! milliseconds.

/// What an entity that states no choice about timestamps gets, by the `entity-timestamp-opt-in`
/// policy of `policy`, the snapshot of the session it is declared on: `true` (it takes part)
/// when the policy is off, which is upstream's behaviour, and `false` when taking part is opt-in.
pub const fn exposed_by(policy: &crate::policy::SessionPolicy) -> bool {
    !policy.entity_timestamp_opt_in()
}

/// Whether an entity of the build may be handed a record with its timestamp hidden: the build's
/// domain of `entity-timestamp-opt-in` holds `on`. A build fixed at `off` shows every entity every
/// timestamp, so an engine whose rows ask this reads no row's choice and links no code that hides
/// one; it refuses by name an entity that asks to see none.
pub const HIDES: bool =
    <crate::policy::EntityTimestampOptIn as crate::policy_binding::PolicyValue>::DOMAIN
        .contains_index(crate::policy::EntityTimestampOptIn::On as usize);

/// Whether a reply that states no timestamp is stamped by the node's clock on a session whose
/// snapshot is `policy`, by a queryable that states no choice of its own: the
/// `reply-auto-timestamp` policy, for an entity that takes part in timestamps ([`exposed_by`]).
pub const fn stamps_replies(policy: &crate::policy::SessionPolicy) -> bool {
    policy.reply_auto_timestamp() && exposed_by(policy)
}

/// Whether a session of the build may stamp a reply its queryable left bare: the build's domain
/// of `reply-auto-timestamp` holds `on`. An engine that keeps [`stamps_replies`] asks this first,
/// so a build fixed at `off` keeps no byte of it and links no code that stamps a reply.
pub const STAMPS_REPLIES: bool =
    <crate::policy::ReplyAutoTimestamp as crate::policy_binding::PolicyValue>::DOMAIN
        .contains_index(crate::policy::ReplyAutoTimestamp::On as usize);

/// What an entity's declaration says about seeing the timestamps it is handed: the choice it
/// made, or that it takes the `entity-timestamp-opt-in` value of the session it is declared on.
///
/// The second is the `Default`, so an options struct that derives `Default` states nothing of its
/// own and reads nothing from the build; the session resolves it from its own snapshot when the
/// entity is declared ([`Self::resolve`]), since the policy is bound per entity at its
/// declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExposeTimestamp {
    /// The declaration states nothing: the entity takes its session's value ([`exposed_by`]).
    #[default]
    OfSession,
    /// The declaration states it: `true` sees the timestamp, `false` sees none.
    Chosen(bool),
}

impl ExposeTimestamp {
    /// What the declaration states, or `None` when it leaves it to the session.
    pub const fn chosen(self) -> Option<bool> {
        match self {
            Self::OfSession => None,
            Self::Chosen(expose) => Some(expose),
        }
    }

    /// Whether the entity sees the timestamp, declared on a session whose snapshot is `policy`.
    pub const fn resolve(self, policy: &crate::policy::SessionPolicy) -> bool {
        match self {
            Self::OfSession => exposed_by(policy),
            Self::Chosen(expose) => expose,
        }
    }
}

/// What a publishing or answering entity's declaration says about stamping the messages it is
/// given a time for, as [`ExposeTimestamp`] says about seeing one: the choice it made, or that it
/// takes its session's value, which is the `Default` and which the session resolves when the
/// entity is declared ([`Self::resolve`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StampTimestamp {
    /// The declaration states nothing: the entity takes its session's value ([`exposed_by`]).
    #[default]
    OfSession,
    /// The declaration states it: `true` stamps, `false` refuses a stamped message.
    Chosen(bool),
}

impl StampTimestamp {
    /// What the declaration states, or `None` when it leaves it to the session.
    pub const fn chosen(self) -> Option<bool> {
        match self {
            Self::OfSession => None,
            Self::Chosen(stamp) => Some(stamp),
        }
    }

    /// Whether the entity stamps, declared on a session whose snapshot is `policy`.
    pub const fn resolve(self, policy: &crate::policy::SessionPolicy) -> bool {
        match self {
            Self::OfSession => exposed_by(policy),
            Self::Chosen(stamp) => stamp,
        }
    }
}

/// The NTP64 time word of a time given in milliseconds since the Unix epoch: seconds in the
/// high half, and the milliseconds' share of a second as a fraction of 2^32 in the low half,
/// which is what `crate::sample::TimestampHint::time` and the wire carry. A time that does
/// not fit in 32 bits of seconds wraps, as an NTP64 does.
pub const fn ntp64_from_unix_ms(unix_ms: u64) -> u64 {
    let secs = unix_ms / 1000;
    let frac_ms = unix_ms % 1000;
    // frac_ms < 1000, so frac_ms << 32 fits in 42 bits.
    ((secs & 0xFFFF_FFFF) << 32) | ((frac_ms << 32) / 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_in_milliseconds_becomes_its_ntp64_word() {
        assert_eq!(ntp64_from_unix_ms(0), 0);
        assert_eq!(ntp64_from_unix_ms(1000), 1 << 32);
        // 500 ms is half a second: half of 2^32.
        assert_eq!(ntp64_from_unix_ms(500), 1 << 31);
        assert_eq!(ntp64_from_unix_ms(2_500), (2 << 32) | (1 << 31));
        // 1 ms is the floor of 2^32 / 1000.
        assert_eq!(ntp64_from_unix_ms(1), (1u64 << 32) / 1000);
    }

    #[test]
    fn the_build_defaults_expose_as_their_policy_says() {
        let defaults = crate::policy::SessionPolicy::defaults();
        assert_eq!(exposed_by(&defaults), !defaults.entity_timestamp_opt_in());
    }

    /// An option that states nothing is the default and reads nothing until a session resolves
    /// it; one that states a choice keeps it whatever the session says.
    #[test]
    fn an_option_that_states_nothing_takes_the_session_value_and_a_choice_stays() {
        let defaults = crate::policy::SessionPolicy::defaults();
        assert_eq!(ExposeTimestamp::default(), ExposeTimestamp::OfSession);
        assert_eq!(StampTimestamp::default(), StampTimestamp::OfSession);
        assert_eq!(ExposeTimestamp::OfSession.chosen(), None);
        assert_eq!(StampTimestamp::OfSession.chosen(), None);
        assert_eq!(
            ExposeTimestamp::OfSession.resolve(&defaults),
            exposed_by(&defaults)
        );
        assert_eq!(
            StampTimestamp::OfSession.resolve(&defaults),
            exposed_by(&defaults)
        );
        for choice in [true, false] {
            assert_eq!(ExposeTimestamp::Chosen(choice).chosen(), Some(choice));
            assert_eq!(StampTimestamp::Chosen(choice).chosen(), Some(choice));
            assert_eq!(ExposeTimestamp::Chosen(choice).resolve(&defaults), choice);
            assert_eq!(StampTimestamp::Chosen(choice).resolve(&defaults), choice);
        }
    }

    /// A bare reply is stamped where the policy asks it and an entity that says nothing takes part
    /// in timestamps, and in no other case; the build's domain says whether it can be at all.
    #[test]
    fn a_bare_reply_is_stamped_where_both_policies_say_so() {
        use crate::policy::{EntityTimestampOptIn, ReplyAutoTimestamp, SessionPolicy};
        for (auto, opt_in, stamps) in [
            (ReplyAutoTimestamp::On, EntityTimestampOptIn::Off, true),
            (ReplyAutoTimestamp::On, EntityTimestampOptIn::On, false),
            (ReplyAutoTimestamp::Off, EntityTimestampOptIn::Off, false),
            (ReplyAutoTimestamp::Off, EntityTimestampOptIn::On, false),
        ] {
            let mut policy = SessionPolicy::defaults();
            let admitted = policy.select_reply_auto_timestamp(auto).is_ok();
            if auto == ReplyAutoTimestamp::On {
                assert_eq!(admitted, STAMPS_REPLIES);
            }
            if admitted && policy.select_entity_timestamp_opt_in(opt_in).is_ok() {
                assert_eq!(stamps_replies(&policy), stamps, "{auto:?} {opt_in:?}");
            }
        }
    }

    /// The snapshot an entity is declared under decides, not the build: opt-in hides the
    /// timestamp from an entity that states nothing, and off shows it. A stated choice is the
    /// entity's under either.
    #[test]
    fn an_entity_is_exposed_by_the_snapshot_it_is_declared_under() {
        use crate::policy::{EntityTimestampOptIn, SessionPolicy};
        use crate::policy_binding::PolicyValue;
        if EntityTimestampOptIn::DOMAIN.is_singleton() {
            return;
        }
        let mut opt_in = SessionPolicy::defaults();
        opt_in
            .select_entity_timestamp_opt_in(EntityTimestampOptIn::On)
            .expect("the domain holds both values");
        let mut upstream = opt_in;
        upstream
            .select_entity_timestamp_opt_in(EntityTimestampOptIn::Off)
            .expect("the domain holds both values");
        assert!(!exposed_by(&opt_in));
        assert!(exposed_by(&upstream));
        assert!(!ExposeTimestamp::OfSession.resolve(&opt_in));
        assert!(ExposeTimestamp::OfSession.resolve(&upstream));
        assert!(!StampTimestamp::OfSession.resolve(&opt_in));
        assert!(StampTimestamp::OfSession.resolve(&upstream));
        assert!(ExposeTimestamp::Chosen(true).resolve(&opt_in));
        assert!(!StampTimestamp::Chosen(false).resolve(&upstream));
    }

    /// A build hides a timestamp exactly where a session of it can be told to: the policy's `on` is
    /// selected where [`HIDES`], and refused as outside the domain elsewhere.
    #[test]
    fn a_build_hides_a_timestamp_where_its_domain_holds_the_opt_in() {
        use crate::policy::{EntityTimestampOptIn, SessionPolicy};
        let selected =
            SessionPolicy::defaults().select_entity_timestamp_opt_in(EntityTimestampOptIn::On);
        assert_eq!(selected.is_ok(), HIDES);
    }

    /// A sample's record with its timestamp hidden carries none, and the key, the payload and the
    /// kind as the sample does. Turned red by `SampleRef::without_timestamp` keeping the
    /// timestamp.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_hidden_sample_shows_no_timestamp_and_everything_else_as_the_sample_does() {
        use crate::sample::{Sample, TimestampHint};
        let sample = Sample::new_put("home/a", b"payload".as_slice())
            .with_timestamp(TimestampHint::new(7, &[1u8, 2]).unwrap());
        let record = sample.record();
        assert_eq!(record.timestamp.map(|(time, _)| time), Some(7), "CONTROL");
        let hidden = record.without_timestamp();
        assert!(hidden.timestamp.is_none() && hidden.timestamp_hint().is_none());
        assert_eq!(hidden.keyexpr, "home/a");
        assert_eq!(hidden.payload, b"payload");
        assert_eq!(hidden.kind, record.kind);
        assert!(!hidden.plain, "a stamped sample is not a plain put");
    }

    /// The stack a message carries is not a timestamp of the sample, so hiding the timestamp
    /// leaves it, and the fact that the message was routed, as the sample has them.
    #[cfg(feature = "pubsub-ts-stack")]
    #[test]
    fn a_hidden_sample_shows_the_timestamp_stack_and_the_routing_of_the_sample() {
        use crate::{
            sample::Sample,
            ts_stack::{point, TsStack},
        };
        let mut stack = TsStack::new(point::SEND);
        stack.record(point::SEND, alloc::vec![1, 2], false);
        let sample = Sample::new_put("home/a", b"payload".as_slice())
            .with_ts_stack(stack.clone())
            .with_routed(true);
        let hidden = sample.record().without_timestamp();
        assert_eq!(hidden.ts_stack, Some(&stack));
        assert!(hidden.routed);
    }

    /// Hiding the timestamp of a reply hides that and nothing else: the key, the value, the node
    /// that answered, the quality of service and the stack of the Response are the record's own.
    /// Turned red by `ReplyRef::without_timestamp` clearing a field beside the timestamp.
    #[cfg(feature = "pubsub-ts-stack")]
    #[test]
    fn a_reply_without_its_timestamp_keeps_what_is_not_the_timestamp() {
        use crate::{
            reply::{InboundReply, InboundReplyBody, ReplyStamp},
            sample::TimestampHint,
            ts_stack::{point, TsStack},
        };
        let mut stack = TsStack::new(point::SEND);
        stack.record(point::SEND, alloc::vec![1, 2], false);
        let reply = InboundReply {
            rid: 1,
            keyexpr_literal: "a/b".into(),
            body: InboundReplyBody::Put {
                payload: crate::link::RxBytes::from(alloc::vec![b'v']),
                attachment: None,
                encoding: None,
                source_info: None,
                timestamp: TimestampHint::new(7, &[1u8, 2]),
            },
            responder: Some((alloc::vec![0xAB], 4)),
            qos: Some(crate::sample::QosLevel::from_raw(0b0001_1010)),
            stamp: ReplyStamp {
                ts_stack: Some(stack.clone()),
                routed: true,
            },
        };
        let record = reply.record();
        assert_eq!(record.timestamp.map(|stamp| stamp.time), Some(7), "CONTROL");
        let hidden = record.without_timestamp();
        assert!(
            hidden.timestamp.is_none(),
            "the timestamp is what is hidden"
        );
        assert_eq!(
            (hidden.rid, hidden.keyexpr, hidden.payload),
            (1, "a/b", crate::byte_run::ReplyRun::from(b"v"))
        );
        assert_eq!(hidden.responder, Some((&[0xAB][..], 4)));
        assert_eq!(
            hidden.qos,
            Some(crate::sample::QosLevel::from_raw(0b0001_1010))
        );
        assert_eq!(hidden.ts_stack, Some(&stack));
        assert!(hidden.routed);
    }
}

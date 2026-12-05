// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The downsampling rule (`downsampling`): at most one message per interval across the keys a
//! rule governs, as the document states it. What the rule selects and the interval its frequency
//! becomes are here; the interceptor that keeps each rule's last-admitted instant is the
//! router core's (`interceptor::downsampling`).

use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use wz_session_core::link::{InterceptorLink, LinkSubject};

use super::InterceptorFlow;

/// Which message KIND a downsampling rule throttles — the wz mirror of the
/// `messages` selector, the config enum upstream's downsampling filter reads.
///
/// R2394 RE-MEASURED THIS AGAINST THE PIN, and the re-measurement moved it. The
/// enum carried three variants — one body-blind `Push` beside `Query` and
/// `Reply` — under a doc comment asserting the coarseness was upstream's: that
/// the downsampling filter dispatched one kind per NETWORK body while the
/// sibling low-pass matched the inner body, so "the asymmetry is upstream's, and
/// porting each faithfully reproduces it". At the pinned version that sentence
/// is false. The pin's filter destructures the push body and reads Put and Del
/// through separate selector bits, exactly as the low-pass does, and BOTH
/// interceptors now select over the same four-variant config enum. There is no
/// push-arm asymmetry left to port. A three-variant mirror cannot express
/// "rate-limit the deletes and leave the puts alone", which the pin can — so the
/// atom that graded this COMPLETE was recording a divergence as a port.
///
/// The variants are therefore the pin's four; [`Delete`](Self::Delete) is the
/// one this round added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownsamplingMessage {
    /// A data Put — a `Push` carrying a put body, the arm reading the pin
    /// filter's `put` bit.
    Put,
    /// A data Del — a `Push` carrying a del body, the arm reading the pin
    /// filter's `delete` bit. Before R2394 wz could not name this kind apart
    /// from a Put.
    Delete,
    /// A `Request` — the pin's request arm, which is body-BLIND: it reads the
    /// `query` bit whatever body the request carries, so a Put or Del routed as
    /// a Request is a Query here. That arm really IS coarser than the
    /// low-pass's, which splits a `Request(Put)` out as a Put, and wz mirrors
    /// each as written. This is the asymmetry that survived the re-measurement;
    /// the push one did not.
    Query,
    /// A `Response` (a query reply) — the pin's response arm, likewise
    /// body-blind.
    Reply,
}

impl DownsamplingMessage {
    /// Every kind — what a "rate-limit this keyexpr" deploy knob means, and what
    /// zenoh's required non-empty `messages` list would have to spell out to
    /// govern the whole message surface.
    pub const ALL: [DownsamplingMessage; 4] = [
        DownsamplingMessage::Put,
        DownsamplingMessage::Delete,
        DownsamplingMessage::Query,
        DownsamplingMessage::Reply,
    ];

    /// R2651 — upstream's wire spelling for this kind, `DataMessage`'s four in
    /// `#[serde(rename_all = "snake_case")]` — NOT `AclMessage`'s nine, which
    /// govern the access-control key instead.
    ///
    /// Exhaustive on purpose: a new kind stops this COMPILING, so the vocabulary
    /// cannot grow without someone deciding what the document calls it.
    pub fn as_str(&self) -> &'static str {
        match self {
            DownsamplingMessage::Put => "put",
            DownsamplingMessage::Delete => "delete",
            DownsamplingMessage::Query => "query",
            DownsamplingMessage::Reply => "reply",
        }
    }

    /// The kind upstream spells `text`, or `None` — derived by searching
    /// [`Self::ALL`] through [`Self::as_str`], so there is ONE table and the
    /// inverse cannot disagree with it.
    pub fn from_upstream_str(text: &str) -> Option<DownsamplingMessage> {
        DownsamplingMessage::ALL
            .iter()
            .copied()
            .find(|m| m.as_str() == text)
    }
}

/// Nanoseconds per second — zenoh's `NANOS_PER_SEC` (`downsampling.rs:280`),
/// the constant of the Hz→interval mapping.
const NANOS_PER_SEC: f64 = 1_000_000_000.0;

/// A downsampling rule — a message of a governed [`kind`](Self::messages), on a
/// governed [`flow`](Self::flows), whose keyexpr one of
/// [`key_exprs`](Self::key_exprs) INTERSECTS (zenoh `intersecting_keys`) is
/// admitted at most once per [`min_interval`](Self::min_interval), across ALL the
/// concrete keyexprs the rule governs (one shared timer). zenoh's
/// `DownsamplingRuleConf` plus the item-level selectors its `DownsamplingItemConf`
/// carries — wz puts them per RULE, which is a superset: an item's shared set is
/// expressed by repeating it on each of its rules.
#[derive(Debug, Clone)]
pub struct DownsamplingRule {
    /// The rule keyexprs (literals or `*`/`**` patterns); a message keyexpr they
    /// INTERSECT is governed by this rule's rate limit.
    pub key_exprs: Vec<String>,
    /// The minimum interval between two admitted messages governed by this rule;
    /// one arriving sooner is dropped. [`Duration::MAX`] is the DROP-ALL rule
    /// (zenoh's `freq == 0.0`), which drops even the first message — build it
    /// with [`interval_from_freq`].
    pub min_interval: Duration,
    /// Which message kinds this rule throttles. zenoh's `messages` is a REQUIRED
    /// non-empty list, so there is no "all kinds" default to inherit — a rule
    /// governing everything spells out [`DownsamplingMessage::ALL`].
    pub messages: Vec<DownsamplingMessage>,
    /// Which flows this rule applies to. zenoh's `flows` is optional and defaults
    /// to BOTH (`downsampling.rs:76-79`); wz makes the resolved set explicit on
    /// the rule so the per-flow interceptor can filter on it.
    pub flows: Vec<InterceptorFlow>,
    /// R311y453 — the LINK-PROTOCOL subject axis: the rule governs only a face
    /// whose transport speaks one of these. EMPTY does not narrow, which is
    /// zenoh's `link_protocols: None`. FAIL-CLOSED on an indeterminate subject.
    pub link_protocols: Vec<InterceptorLink>,
    /// R311y453 — the NIC-NAME subject axis: the rule governs only a face whose
    /// link sits on one of these interfaces. EMPTY does not narrow (zenoh's
    /// `interfaces: None`). FAIL-CLOSED on an indeterminate subject; a link
    /// RESOLVED to no NIC is a definite non-match.
    pub interfaces: Vec<String>,
}

impl DownsamplingRule {
    /// R311y453 — whether this rule's LINK subject axes admit `subject`. Both
    /// must pass; an axis left EMPTY does not narrow. Delegates to the same two
    /// [`LinkSubject`] matchers the ACL rule and the sibling interceptor use, so
    /// the three §5.16 filters cannot drift on the policy.
    pub fn governs_link(&self, subject: Option<&LinkSubject>) -> bool {
        LinkSubject::opt_matches_protocols(subject, &self.link_protocols)
            && LinkSubject::opt_matches_interfaces(subject, &self.interfaces)
    }
}

/// The minimum interval for a maximum frequency in Hertz — zenoh's
/// `Duration::from_nanos((1. / rule.freq * NANOS_PER_SEC) as u64)`
/// (`downsampling.rs:294-298`), including its two edges:
///
/// - `freq == 0.0` maps to [`Duration::MAX`], the DROP-ALL rule. zenoh reaches
///   the same behaviour a different way — it leaves `threshold` at
///   `Duration::MAX` and, crucially, SKIPS the `latest_message_timestamp -=
///   threshold` shift that makes the first message due — so even the first
///   message fails `now - latest >= MAX`. wz encodes that state in the interval
///   itself rather than in a seeded instant, which keeps
///   `admit_at` a pure function of the clock
///   it is handed (zenoh's form would need an `Instant::now()` at construction)
///   and avoids the `Instant - Duration::MAX` underflow that shift would be.
/// - a NEGATIVE or non-finite frequency saturates the `as u64` cast to `0`, i.e.
///   no throttling — the same value zenoh's identical cast produces. Mirrored
///   rather than rejected: the config surface is upstream's, not wz's to tighten.
pub fn interval_from_freq(freq: f64) -> Duration {
    if freq == 0.0 {
        return Duration::MAX;
    }
    Duration::from_nanos((1. / freq * NANOS_PER_SEC) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R311y452 — the Hz→interval mapping is zenoh's, including the `freq == 0.0`
    /// DROP-ALL edge and the saturating cast on a negative frequency.
    #[test]
    fn the_frequency_maps_to_zenohs_interval() {
        assert_eq!(interval_from_freq(2.0), Duration::from_millis(500));
        assert_eq!(interval_from_freq(1.0), Duration::from_secs(1));
        assert_eq!(interval_from_freq(1000.0), Duration::from_millis(1));
        assert_eq!(
            interval_from_freq(0.0),
            Duration::MAX,
            "zero frequency is the drop-all rule, not an unthrottled one"
        );
        assert_eq!(
            interval_from_freq(-1.0),
            Duration::ZERO,
            "a negative frequency saturates zenoh's `as u64` cast to 0"
        );
    }
}

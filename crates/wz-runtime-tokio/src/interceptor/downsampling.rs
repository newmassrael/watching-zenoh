// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The §5.16 downsampling (rate-limit) interceptor — the QoS sibling of the ACL
//! enforcer on the composable [`InterceptorChain`](super::InterceptorChain), the
//! wz mirror of zenoh `net/routing/interceptor/downsampling.rs`. It proves the
//! chain is genuinely composable: a SECOND, different kind of interceptor runs
//! beside the ACL enforcer, neither aware of the other.
//!
//! A message of a governed [`kind`](DownsamplingRule::messages), on a governed
//! [`flow`](DownsamplingRule::flows), whose keyexpr a rule governs is admitted at
//! most once per the rule's minimum interval — a later one arriving sooner is
//! dropped (the wz analogue of zenoh's `intercept` comparing `Instant::now() -
//! latest_message_timestamp >= threshold`, `downsampling.rs:242`). The timer is
//! PER RULE, shared by every concrete keyexpr the rule governs (zenoh keys its
//! state by rule id — `HashMap<usize, Timestate>` — not per concrete keyexpr), so
//! the state is bounded by `rules.len()`, not by the set of seen keyexprs. A rule
//! matches a message keyexpr by INTERSECTION (zenoh `intersecting_keys`), NOT the
//! rule⊇msg inclusion the ACL and the low-pass use — the two predicates agree on
//! a concrete (wildcard-free) Put keyexpr but diverge on a wildcard one, so the
//! faithful predicate is the one zenoh applies. The control plane (declarations,
//! `ResponseFinal`, OAM) is never throttled.
//!
//! # What a rule governs (R311y452)
//!
//! A rule carries the axes zenoh's `DownsamplingItemConf` +
//! `DownsamplingRuleConf` carry and wz can resolve: `key_exprs`, the interval,
//! the [`messages`](DownsamplingRule::messages) set and the
//! [`flows`](DownsamplingRule::flows) set. Before R311y452 wz had only the first
//! two, which made three divergences from zenoh 1.5.0 that a foreign peer could
//! drive:
//!
//! 1. **Only a Push was throttled, always.** zenoh selects the throttled kinds
//!    per configuration item through a required non-empty `messages` list. wz
//!    hardcoded the Push arm, so it both MISSED the query plane and could not be
//!    narrowed OFF the data plane. (R2394 re-measured the SHAPE of that list
//!    against the pin and widened it again — see
//!    [`DownsamplingMessage`], whose Put / Delete split this section predates.)
//! 2. **Both flows were always installed.** zenoh installs a separate ingress /
//!    egress downsampler and only for the flows the item lists, defaulting to
//!    both (`downsampling.rs:76-79`, `:133-152`); a flow no rule governs gets no
//!    interceptor at all.
//! 3. **A drop-everything rule was unrepresentable.** zenoh's unit is a FREQUENCY
//!    in Hertz, and `freq == 0.0` is the special case that leaves the threshold
//!    at `Duration::MAX` WITHOUT the shift-back that makes the first message due
//!    (`:291-298`) — so a zero-frequency rule drops even the first message. wz's
//!    interval always admitted the first. [`interval_from_freq`] closes both
//!    halves: the Hz→interval mapping and the drop-all sentinel.
//!
//! # The SUBJECT axes (R311y453) — built, and stricter than upstream
//!
//! `interfaces` / `link_protocols` (zenoh `:90-116`) were this atom's last
//! recorded residual and are now real: a rule narrows to the NIC names and the
//! link protocol of the face a message arrived on
//! ([`link_protocols`](DownsamplingRule::link_protocols) /
//! [`interfaces`](DownsamplingRule::interfaces)), resolved once at link open by
//! [`crate::link_interfaces`]. Three things are deliberately BETTER than upstream,
//! and each is a divergence rather than a port:
//!
//! 1. zenoh caches the host's interface table in a process-lifetime
//!    `lazy_static` (`zenoh-util/src/net/mod.rs:31-33`), so a NIC that appears
//!    later is invisible for the life of the process; wz resolves live.
//! 2. zenoh maps a FAILED interface lookup to the same `vec![]` it uses for "this
//!    link has no NIC" (`zenoh-link-commons/src/unicast.rs:112-118`); wz keeps the
//!    two apart, and only the second is a definite non-match.
//! 3. zenoh's two axes disagree with each other — `interfaces` needs EVERY link of
//!    the transport to match and SKIPS the check when `get_links()` errs
//!    (restrictive), while `link_protocols` needs ANY and installs NOTHING when
//!    `get_auth_ids()` errs (permissive). wz applies ONE policy to both: ANY, and
//!    fail-CLOSED on an indeterminate subject, which is the conservative direction
//!    for all three §5.16 interceptors because all three are restrictive when they
//!    apply.
//!
//! # Deliberate omissions, with their reasons
//!
//! - **Rule `id` uniqueness validation** (zenoh `:48-54`). As in the low-pass, the
//!   `id` has NO other consumer — a grep of `.id` across zenoh's `downsampling.rs`
//!   shows the single read at `:50`, inside the uniqueness check itself. Porting
//!   it would add a field whose only function is to validate its own uniqueness.
//! - **`compute_keyexpr_cache`** (zenoh `:222-230`) — a per-face memoization of
//!   the matched rule id, not a semantic. wz has no per-face keyexpr cache seam to
//!   hang it on; the rule lookup is a linear scan of the rule list.
//! - **The one-shot INFO log flag** (zenoh `:218-219`, `:246-248`). wz witnesses
//!   drops with the `RouterForwarder::interceptor_dropped` counter, which is
//!   what the cross-impl leg reads; a rate-limited log line is not a semantic.
//!
//! # Established by read, NOT a residual
//!
//! zenoh installs no downsampler on a multicast transport at all
//! (`new_transport_multicast` / `new_peer_multicast` both return `None`,
//! `:156-165`). wz consults the chain only from the per-FACE unicast admission
//! points (`router_forward.rs` @ `fn admit_inbound` and @ `fn admit_outbound`); the
//! multicast ingress path (`route_mcast_ingress`) never reaches `admit`. The two
//! agree, so this is not a gap.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use wz_session_core::judged::{DataArm, JudgedFacts, JudgedKind};
use wz_session_core::keyexpr_match::keyexpr_intersects;

use wz_session_core::link::{InterceptorLink, LinkSubject};

use super::{Interceptor, InterceptorContext, InterceptorFlow};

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

/// A rule plus its single last-admitted instant — the wz analogue of zenoh's
/// per-rule `Timestate` entry (`HashMap<usize, Timestate>` keyed by rule id).
/// Interior mutability because [`Interceptor::intercept`] takes `&self`.
///
/// R2701 — a `Mutex`, where this was a `Cell`, and upstream's own field is the
/// same (`zenoh/src/net/routing/interceptor/downsampling.rs` @ `pub latest_message_timestamp: Mutex<std::time::Instant>,`).
/// The `Cell` was the locally cheapest thing that satisfies `&self`, and its
/// justification below argued correctly that nothing SHARES this state — but
/// `Cell` is not `Sync` whatever it is shared with, so the choice narrowed the
/// whole `Interceptor` seam to holders that are themselves task-local.
/// The lesson is the direction of the inference: a field's interior-mutability
/// choice is an assertion about who may hold the TYPE, not only about who writes
/// the field.
struct RuleState {
    rule: DownsamplingRule,
    last_admitted: Mutex<Option<Instant>>,
}

/// The downsampling interceptor for ONE flow — holds the rules that apply to that
/// flow, each with ONE last-admitted instant (per-rule state, bounded by
/// `rules.len()`; nothing grows with the set of seen keyexprs). zenoh builds a
/// separate ingress / egress `DownsamplingInterceptor`, each with its OWN
/// `ke_state` (`downsampling.rs:133-152`), which is why the flow is resolved once
/// at construction and the timers do not straddle the two directions.
///
/// R311y452 — that per-flow independence carries NO test, deliberately. It is
/// structurally guaranteed and therefore untestable here:
/// [`InterceptorConfig::build_chain`](super::InterceptorConfig::build_chain) is
/// called once per flow (`router_forward.rs` @ `fn set_interceptors`) and each call
/// constructs fresh timers, so there is no shared state for a leak to travel
/// through. That was CHECKED, not assumed — a candidate test was written and
/// then removed after no damage to either this module or `build_chain` could
/// red it. zenoh needs its per-rule timestate behind a lock because its factory
/// hands the rule set to two interceptors; wz's config-to-chain shape does not.
///
/// ⚠ R2701 — that last sentence is about SHARING and stays true, but it was
/// being read as settling the interior-mutability CHOICE, which it never did.
/// The timer is a `Mutex` now, for the orthogonal reason recorded on
/// `RuleState`: a `Cell` is not `Sync`, so it decided what may hold the whole
/// interceptor chain. Nothing about the per-flow-independence argument changed.
pub struct DownsamplingInterceptor {
    rules: Vec<RuleState>,
}

impl DownsamplingInterceptor {
    /// The interceptor enforcing the subset of `rules` that applies to `flow`, or
    /// `None` when none does — the wz analogue of zenoh's
    /// `self.flows.<flow>.then(|| ...)` (`downsampling.rs:133-152`), which
    /// installs no interceptor on a flow no rule governs.
    pub fn for_flow(rules: &[DownsamplingRule], flow: InterceptorFlow) -> Option<Self> {
        let rules: Vec<RuleState> = rules
            .iter()
            .filter(|r| r.flows.contains(&flow))
            .map(|rule| RuleState {
                rule: rule.clone(),
                last_admitted: Mutex::new(None),
            })
            .collect();
        (!rules.is_empty()).then_some(Self { rules })
    }

    /// Whether to admit a `message` of the given kind on `keyexpr` at time `now` —
    /// the testable rate core (`intercept` calls it with `Instant::now()`).
    /// Admits (and records the instant) when no rule governs the (kind, keyexpr)
    /// pair, or the governing rule's interval has elapsed since the last message
    /// IT admitted; otherwise drops. The FIRST rule whose keyexpr INTERSECTS the
    /// message decides (zenoh takes `intersecting_keys(ke).next()`,
    /// `downsampling.rs:224` — the first match, NOT the low-pass's minimum across
    /// matches).
    fn admit_at(
        &self,
        now: Instant,
        kinds: &[DownsamplingMessage],
        keyexpr: &str,
        link: Option<&LinkSubject>,
    ) -> bool {
        let Some(state) = self
            .rules
            .iter()
            .filter(|s| s.rule.messages.iter().any(|m| kinds.contains(m)))
            // R311y453 — the LINK subject axes narrow which rules govern this face.
            .filter(|s| s.rule.governs_link(link))
            .find(|s| {
                s.rule
                    .key_exprs
                    .iter()
                    .any(|ke| keyexpr_intersects(ke, keyexpr))
            })
        else {
            return true; // ungoverned (kind, keyexpr) — never rate-limited
        };
        // R2701 — the guard is held ACROSS the decision and the record, so a
        // rule cannot admit twice inside one interval when two threads publish
        // together. That race is new with the R2701 `Sync` bound (the `Cell`
        // this replaces could not be reached from two threads at all), so the
        // lock is not a transliteration of the old read-then-write: it is what
        // makes the sequence atomic now that it can be contended.
        //
        // Poison is absorbed rather than unwrapped, as
        // `dynamic_volume.rs`'s registry lock does: a panic elsewhere must not
        // turn a rate limiter into a data-plane panic, and the worst a
        // recovered instant can be is one interval stale.
        let mut last = state
            .last_admitted
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match *last {
            // The DROP-ALL rule (zenoh `freq == 0.0`): zenoh withholds the
            // shift-back that makes the first message due, so the first is
            // dropped too. Every LATER message is covered by the arm below, in
            // which no real elapsed time can reach `Duration::MAX`.
            None if state.rule.min_interval == Duration::MAX => false,
            Some(prev) if now.saturating_duration_since(prev) < state.rule.min_interval => false,
            _ => {
                *last = Some(now);
                true
            }
        }
    }
}

/// The kinds `msg` can be selected by — EMPTY for a kind the pin never
/// throttles. The wz mirror of the pin's `is_msg_filtered`, whose
/// `ResponseFinal` / `Interest` / `Declare` / `OAM` arms are hard `false`.
///
/// R2394 turned this from "the one kind" into "the kinds", for the arm wz's
/// codec has and the pin's `PushBody` does not. Every other arm resolves to
/// exactly one kind, and the slice is `'static`, so the widening costs nothing
/// on the paths that were already exact.
///
/// - **A push resolves on its BODY** — put or del, the pin's two selector bits.
///   That is the half R2394 re-measured and changed.
/// - **A request does not.** The pin's request arm is body-blind, so a Put or
///   Del routed as a Request is a [`Query`](DownsamplingMessage::Query) here.
///   The sibling low-pass splits those out because the upstream IT mirrors
///   matches on the inner body; this one does not. That asymmetry is real and
///   stays ported.
/// - **A push body the pin cannot name is governed by EITHER data kind.** wz's
///   generated push codec has a third arm the pin's two-variant `PushBody` has
///   no counterpart for: any tag but put/del decodes into `Default`, so a peer
///   can put one on the wire. Upstream would not reach a selector bit at all
///   for it. Answering "no kind" would make it UNGOVERNED — a rate limit a
///   remote peer evades by mislabelling its body — so the indeterminate body is
///   governed whenever the rule names Put or Del. That is this module's stated
///   fail-CLOSED direction for an indeterminate subject, applied to an
///   indeterminate KIND, and it is stricter than upstream rather than a port.
fn message_kinds(facts: &JudgedFacts<'_>) -> &'static [DownsamplingMessage] {
    use DownsamplingMessage as M;
    const DATA_EITHER: &[DownsamplingMessage] = &[M::Put, M::Delete];
    match facts.kind() {
        JudgedKind::Push(DataArm::Put) => &[M::Put],
        JudgedKind::Push(DataArm::Delete) => &[M::Delete],
        // The tag the pin cannot represent — fail-closed, see above.
        JudgedKind::Push(DataArm::Other) => DATA_EITHER,
        JudgedKind::Request(_) => &[M::Query],
        JudgedKind::Response(_) => &[M::Reply],
        _ => &[],
    }
}

impl Interceptor for DownsamplingInterceptor {
    fn kind(&self) -> super::InterceptorKind {
        super::InterceptorKind::Downsampling
    }

    fn intercept(&self, ctx: &dyn InterceptorContext, facts: &JudgedFacts<'_>) -> bool {
        // A kind zenoh does not throttle is admitted (its `false` arms).
        let kinds = message_kinds(facts);
        if kinds.is_empty() {
            return true;
        }
        let Some(keyexpr) = ctx.full_keyexpr(facts) else {
            return true;
        };
        let now = Instant::now();
        let mut admit = true;
        ctx.with_link_subject(&mut |link: Option<&LinkSubject>| {
            admit = self.admit_at(now, kinds, &keyexpr, link);
        });
        admit
    }
}

#[cfg(test)]
impl DownsamplingInterceptor {
    /// [`admit_at`](Self::admit_at) for a message that resolves to exactly ONE
    /// kind, which every arm but the indeterminate push body does. It keeps the
    /// rate-core tests reading as "a Put arrived" rather than as a slice
    /// literal; the multi-kind path has its own test, which calls `admit_at`
    /// directly precisely so this shim cannot hide it.
    fn admit_one(
        &self,
        now: Instant,
        kind: DownsamplingMessage,
        keyexpr: &str,
        link: Option<&LinkSubject>,
    ) -> bool {
        self.admit_at(now, &[kind], keyexpr, link)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_codecs::push::PushOwnedVariant;
    use wz_session_core::network_message::NetworkMessage;
    // R2794 — a SUBJECT is built from the link's kind, while a RULE below still
    // names an `InterceptorLink`. Imported here, not above: production code in
    // this module never builds a subject, so a top-level import would be unused.
    use wz_session_core::link::LinkKind;

    /// A rule governing every kind on both flows — what the deploy knob builds.
    fn rule(key_exprs: &[&str], min_interval: Duration) -> DownsamplingRule {
        DownsamplingRule {
            key_exprs: key_exprs.iter().map(|k| (*k).to_owned()).collect(),
            min_interval,
            messages: DownsamplingMessage::ALL.to_vec(),
            flows: InterceptorFlow::ALL.to_vec(),
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
        }
    }

    fn ingress(rules: Vec<DownsamplingRule>) -> DownsamplingInterceptor {
        DownsamplingInterceptor::for_flow(&rules, InterceptorFlow::Ingress)
            .expect("both-flow rules apply to ingress")
    }

    #[test]
    fn rate_limits_a_governed_keyexpr_by_the_minimum_interval() {
        let ds = ingress(vec![rule(&["demo/**"], Duration::from_millis(100))]);
        let t0 = Instant::now();
        let push = |at: Duration, ke| ds.admit_one(t0 + at, DownsamplingMessage::Put, ke, None);
        assert!(push(Duration::ZERO, "demo/data"), "first is admitted");
        assert!(
            !push(Duration::from_millis(40), "demo/data"),
            "within the interval -> dropped"
        );
        assert!(
            !push(Duration::from_millis(99), "demo/data"),
            "still within the interval -> dropped"
        );
        assert!(
            push(Duration::from_millis(100), "demo/data"),
            "the interval elapsed -> admitted again"
        );
        // An ungoverned keyexpr is never rate-limited.
        assert!(push(Duration::ZERO, "other/x"));
        assert!(push(Duration::ZERO, "other/x"));
    }

    #[test]
    fn concrete_keyexprs_under_one_rule_share_the_rule_timer() {
        // demo/a and demo/b both match `demo/**`; they SHARE the rule's single
        // timer (zenoh keys state by rule id, not per concrete keyexpr), so a
        // demo/b right after a demo/a is rate-limited by the same rule.
        let ds = ingress(vec![rule(&["demo/**"], Duration::from_millis(100))]);
        let t0 = Instant::now();
        assert!(
            ds.admit_one(t0, DownsamplingMessage::Put, "demo/a", None),
            "first under the rule is admitted"
        );
        assert!(
            !ds.admit_one(
                t0 + Duration::from_millis(10),
                DownsamplingMessage::Put,
                "demo/b",
                None
            ),
            "demo/b shares the rule timer with demo/a -> dropped"
        );
    }

    /// R311y452 — a rule's `messages` set scopes it to the kinds it lists; a kind
    /// outside the set is never throttled on the same keyexpr (zenoh selects the
    /// body arm against the item's `DownsamplingFilters`,
    /// `downsampling.rs:205-215`). The pre-y452 code throttled Push and ONLY
    /// Push, unconditionally — so this reds both if the selector is ignored and
    /// if the query plane is left unreachable.
    #[test]
    fn a_rule_governs_only_the_kinds_it_lists() {
        let query_only = ingress(vec![DownsamplingRule {
            key_exprs: vec!["demo/**".to_owned()],
            min_interval: Duration::from_millis(100),
            messages: vec![DownsamplingMessage::Query],
            flows: InterceptorFlow::ALL.to_vec(),
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
        }]);
        let t0 = Instant::now();
        // The query plane IS governed — a second query inside the interval drops.
        assert!(query_only.admit_one(t0, DownsamplingMessage::Query, "demo/q", None));
        assert!(
            !query_only.admit_one(
                t0 + Duration::from_millis(10),
                DownsamplingMessage::Query,
                "demo/q",
                None
            ),
            "Query is in the rule's messages set -> rate-limited"
        );
        // ... and the kinds it does NOT list are unlimited on that same keyexpr,
        // however fast they arrive.
        for ungoverned in [
            DownsamplingMessage::Put,
            DownsamplingMessage::Delete,
            DownsamplingMessage::Reply,
        ] {
            assert!(query_only.admit_one(t0, ungoverned, "demo/q", None));
            assert!(
                query_only.admit_one(t0, ungoverned, "demo/q", None),
                "{ungoverned:?} is not in the rule's messages set -> never throttled"
            );
        }
    }

    /// R2394 — the DISCRIMINATOR for the pin re-measurement: Put and Del are
    /// SEPARATE selectors, so a rule naming one leaves the other alone on the
    /// very same keyexpr. Before this round the two shared a single body-blind
    /// `Push` kind and this was unrepresentable; collapsing them back reds this
    /// test and nothing else in the module reaches the distinction.
    #[test]
    fn a_rule_on_puts_leaves_deletes_alone_on_the_same_keyexpr() {
        let puts_only = ingress(vec![DownsamplingRule {
            key_exprs: vec!["demo/**".to_owned()],
            min_interval: Duration::from_millis(100),
            messages: vec![DownsamplingMessage::Put],
            flows: InterceptorFlow::ALL.to_vec(),
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
        }]);
        let t0 = Instant::now();
        // The Put plane is throttled by the rule's interval.
        assert!(puts_only.admit_one(t0, DownsamplingMessage::Put, "demo/x", None));
        assert!(
            !puts_only.admit_one(
                t0 + Duration::from_millis(10),
                DownsamplingMessage::Put,
                "demo/x",
                None
            ),
            "Put is the listed kind -> rate-limited"
        );
        // The Del plane on the SAME keyexpr is not the listed kind, so it is
        // never throttled — however fast, and however recently a Put was.
        for _ in 0..3 {
            assert!(
                puts_only.admit_one(t0, DownsamplingMessage::Delete, "demo/x", None),
                "Delete is a kind of its own -> outside a Put-only rule"
            );
        }
        // ... and the mirror image, so neither direction can be the accident of
        // a selector that simply never matches.
        let dels_only = ingress(vec![DownsamplingRule {
            key_exprs: vec!["demo/**".to_owned()],
            min_interval: Duration::from_millis(100),
            messages: vec![DownsamplingMessage::Delete],
            flows: InterceptorFlow::ALL.to_vec(),
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
        }]);
        assert!(dels_only.admit_one(t0, DownsamplingMessage::Delete, "demo/x", None));
        assert!(
            !dels_only.admit_one(
                t0 + Duration::from_millis(10),
                DownsamplingMessage::Delete,
                "demo/x",
                None
            ),
            "Delete is the listed kind -> rate-limited"
        );
        for _ in 0..3 {
            assert!(dels_only.admit_one(t0, DownsamplingMessage::Put, "demo/x", None));
        }
    }

    /// A push carrying a body tag the pin's two-variant `PushBody` cannot name.
    /// wz's generated codec decodes any tag but put/del into its `Default` arm,
    /// so this is a shape a remote peer puts on the wire, not a synthetic one.
    fn unknown_tag_push() -> NetworkMessage {
        use wz_session_core::push_build::build_push_literal;
        let mut push = build_push_literal("demo/x", b"1234").expect("build put");
        let PushOwnedVariant::CodecZenohMsgPut(body) = push.body else {
            panic!("build_push_literal is expected to produce the put arm");
        };
        let tag = wz_codecs::push::PushUnknownTag::new(7).expect("7 is no arm's tag of Push");
        push.body = PushOwnedVariant::Default { tag, body };
        NetworkMessage::Push(Box::new(push))
    }

    /// R2394 — a push body the pin cannot name is governed by EITHER data kind,
    /// not by neither. Answering "no kind" would hand a peer a rate limit it
    /// evades by mislabelling the body.
    ///
    /// This test is written through [`unknown_tag_push`] rather than by handing
    /// `admit_at` a two-kind slice, and that is the whole point: the FIRST draft
    /// did the latter, and the control probe that made the classifier's
    /// indeterminate arm return "no kind" came back GREEN — the test asserted a
    /// property of `admit_at` while nothing bound the arm that is supposed to
    /// reach it. Driving a real unknown-tag message reds on that damage.
    #[test]
    fn an_indeterminate_push_body_is_governed_by_either_data_kind() {
        // The classification itself: the arm resolves to both data kinds.
        assert_eq!(
            message_kinds(&JudgedFacts::of_message(&unknown_tag_push(), true)),
            &[DownsamplingMessage::Put, DownsamplingMessage::Delete],
            "an unnameable push body is indeterminate DATA, not ungoverned"
        );

        // ... and that is what a rule naming only ONE data kind acts on.
        let t0 = Instant::now();
        for listed in [DownsamplingMessage::Put, DownsamplingMessage::Delete] {
            let ds = ingress(vec![DownsamplingRule {
                key_exprs: vec!["demo/**".to_owned()],
                min_interval: Duration::from_millis(100),
                messages: vec![listed],
                flows: InterceptorFlow::ALL.to_vec(),
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
            }]);
            let kinds = message_kinds(&JudgedFacts::of_message(&unknown_tag_push(), true));
            assert!(ds.admit_at(t0, kinds, "demo/x", None));
            assert!(
                !ds.admit_at(t0 + Duration::from_millis(10), kinds, "demo/x", None),
                "a rule naming {listed:?} alone still governs an indeterminate data body"
            );
        }

        // It is the DATA kinds that reach it, not every kind: a rule naming only
        // the query plane does not throttle a push whose body tag is unknown.
        let query_only = ingress(vec![DownsamplingRule {
            key_exprs: vec!["demo/**".to_owned()],
            min_interval: Duration::from_millis(100),
            messages: vec![DownsamplingMessage::Query],
            flows: InterceptorFlow::ALL.to_vec(),
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
        }]);
        let kinds = message_kinds(&JudgedFacts::of_message(&unknown_tag_push(), true));
        assert!(query_only.admit_at(t0, kinds, "demo/x", None));
        assert!(
            query_only.admit_at(t0, kinds, "demo/x", None),
            "fail-closed reaches the data kinds, not every kind"
        );
    }

    /// R311y452 — a rule's `flows` set scopes it to one direction, and a flow no
    /// rule governs installs NO interceptor at all (zenoh's
    /// `self.flows.<flow>.then(...)`, `downsampling.rs:133-152`). The pre-y452
    /// code installed the downsampler on both flows unconditionally.
    #[test]
    fn a_flow_no_rule_governs_installs_no_interceptor() {
        let ingress_only = vec![DownsamplingRule {
            key_exprs: vec!["demo/**".to_owned()],
            min_interval: Duration::from_millis(100),
            messages: DownsamplingMessage::ALL.to_vec(),
            flows: vec![InterceptorFlow::Ingress],
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
        }];
        let on_ingress = DownsamplingInterceptor::for_flow(&ingress_only, InterceptorFlow::Ingress)
            .expect("the ingress-scoped rule applies to ingress");
        let t0 = Instant::now();
        assert!(on_ingress.admit_one(t0, DownsamplingMessage::Put, "demo/x", None));
        assert!(
            !on_ingress.admit_one(
                t0 + Duration::from_millis(10),
                DownsamplingMessage::Put,
                "demo/x",
                None
            ),
            "the ingress rule throttles an ingress Push"
        );
        assert!(
            DownsamplingInterceptor::for_flow(&ingress_only, InterceptorFlow::Egress).is_none(),
            "no rule governs egress -> no egress interceptor is installed"
        );
    }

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

    /// R311y452 — a `freq == 0.0` rule drops EVERY message, the first included.
    /// This is the half that is easy to get wrong: an interval-based port admits
    /// the first message because it has no previous one to compare against, while
    /// zenoh withholds the shift-back that would make it due (`:291-298`).
    #[test]
    fn a_zero_frequency_rule_drops_even_the_first_message() {
        let ds = ingress(vec![rule(&["demo/**"], interval_from_freq(0.0))]);
        let t0 = Instant::now();
        assert!(
            !ds.admit_one(t0, DownsamplingMessage::Put, "demo/x", None),
            "the FIRST message under a zero-frequency rule is already dropped"
        );
        assert!(
            !ds.admit_one(
                t0 + Duration::from_secs(3600),
                DownsamplingMessage::Put,
                "demo/x",
                None
            ),
            "and no elapsed time ever makes one due"
        );
        // The rule still scopes to its keyexprs — drop-all is not deny-all.
        assert!(ds.admit_one(t0, DownsamplingMessage::Put, "other/x", None));
    }

    /// R311y453 — a subject for a link that resolved cleanly to one NIC.
    fn on(kind: LinkKind, nic: &str) -> LinkSubject {
        LinkSubject {
            kind: Some(kind),
            interfaces: Some(vec![nic.to_owned()]),
            cert_common_name: None,
            cert_credential_zid: None,
        }
    }

    /// R311y453 — the `link_protocols` SUBJECT axis: a rule narrowed to a protocol
    /// governs only a face speaking it, and an EMPTY list does not narrow.
    #[test]
    fn a_rule_governs_only_the_link_protocols_it_lists() {
        let tcp_only = ingress(vec![DownsamplingRule {
            link_protocols: vec![InterceptorLink::Tcp],
            ..rule(&["demo/**"], Duration::from_millis(100))
        }]);
        let t0 = Instant::now();
        let tcp = on(LinkKind::Tcp, "lo");
        let vsock = on(LinkKind::Vsock, "lo");

        assert!(tcp_only.admit_one(t0, DownsamplingMessage::Put, "demo/x", Some(&tcp)));
        assert!(
            !tcp_only.admit_one(
                t0 + Duration::from_millis(10),
                DownsamplingMessage::Put,
                "demo/x",
                Some(&tcp)
            ),
            "a TCP face IS governed -> rate-limited"
        );
        // A face on another protocol is not governed at all, however fast it sends.
        for _ in 0..3 {
            assert!(
                tcp_only.admit_one(t0, DownsamplingMessage::Put, "demo/x", Some(&vsock)),
                "a vsock face is outside the rule's link_protocols -> never throttled"
            );
        }

        // A subject that RESOLVED its NICs but could not say which PROTOCOL it
        // speaks is INDETERMINATE on this axis, and fail-closed means the rule
        // still governs it. Without this case the `None => true` arm of
        // `matches_protocols` is unreachable from any test — which is exactly how
        // it was found: a damage flipping that arm to `false` redded nothing.
        let unknown_proto = ingress(vec![DownsamplingRule {
            link_protocols: vec![InterceptorLink::Tcp],
            ..rule(&["demo/**"], Duration::from_millis(100))
        }]);
        let nic_only = LinkSubject {
            kind: None,
            interfaces: Some(vec!["eth0".to_owned()]),
            cert_common_name: None,
            cert_credential_zid: None,
        };
        assert!(unknown_proto.admit_one(t0, DownsamplingMessage::Put, "demo/x", Some(&nic_only)));
        assert!(
            !unknown_proto.admit_one(
                t0 + Duration::from_millis(10),
                DownsamplingMessage::Put,
                "demo/x",
                Some(&nic_only)
            ),
            "an indeterminate PROTOCOL is governed, not exempt (fail-closed)"
        );
    }

    /// R311y453 — the `interfaces` SUBJECT axis, with the THREE-STATE distinction
    /// zenoh cannot express: a link RESOLVED to no NIC is a definite non-match,
    /// while a link whose NICs could NOT be determined matches (fail-closed).
    ///
    /// Each case gets a FRESH interceptor. That is not tidiness: the rate timer
    /// is per RULE and wz runs ONE chain for every face, so a rule's timer is
    /// shared across faces — reusing one instance would let the previous case's
    /// admit stamp the timer and make the next case's first message look dropped
    /// for the wrong reason. (That sharing is itself a divergence from zenoh,
    /// whose per-transport FACTORY gives each transport its own `ke_state`
    /// (`downsampling.rs:133-152`); wz aggregates across faces. Recorded as a
    /// finding, not fixed here — it predates the subject axis, which only made it
    /// visible.)
    #[test]
    fn a_rule_narrowed_to_an_interface_is_fail_closed_on_an_unknown_subject() {
        let eth0_rule = || {
            ingress(vec![DownsamplingRule {
                interfaces: vec!["eth0".to_owned()],
                ..rule(&["demo/**"], Duration::from_millis(100))
            }])
        };
        let t0 = Instant::now();

        // On the named NIC: governed.
        {
            let ds = eth0_rule();
            let eth0 = on(LinkKind::Tcp, "eth0");
            assert!(ds.admit_one(t0, DownsamplingMessage::Put, "demo/x", Some(&eth0)));
            assert!(
                !ds.admit_one(
                    t0 + Duration::from_millis(10),
                    DownsamplingMessage::Put,
                    "demo/x",
                    Some(&eth0)
                ),
                "a face on eth0 is governed -> rate-limited"
            );
        }

        // RESOLVED to a different NIC, and RESOLVED to NO NIC (a unixsock / pipe /
        // serial / vsock link): both are DEFINITE non-matches, never throttled.
        // The second is the case zenoh conflates with a failed lookup, because it
        // maps both to `vec![]`.
        for (label, subject) in [
            ("a different NIC", on(LinkKind::Tcp, "lo")),
            (
                "no NIC at all",
                LinkSubject {
                    kind: Some(LinkKind::UnixsockStream),
                    interfaces: Some(Vec::new()),
                    cert_common_name: None,
                    cert_credential_zid: None,
                },
            ),
        ] {
            let ds = eth0_rule();
            for i in 0..3 {
                assert!(
                    ds.admit_one(
                        t0 + Duration::from_millis(i),
                        DownsamplingMessage::Put,
                        "demo/x",
                        Some(&subject)
                    ),
                    "{label} is outside an eth0-narrowed rule -> never throttled"
                );
            }
        }

        // INDETERMINATE: the resolver could not say. FAIL-CLOSED — the rule
        // applies, because every §5.16 interceptor is restrictive when it does.
        // An absent subject and an explicit UNKNOWN must behave identically.
        for (label, subject) in [
            ("an absent subject", None),
            ("an explicit UNKNOWN", Some(&LinkSubject::UNKNOWN)),
        ] {
            let ds = eth0_rule();
            assert!(ds.admit_one(t0, DownsamplingMessage::Put, "demo/x", subject));
            assert!(
                !ds.admit_one(
                    t0 + Duration::from_millis(10),
                    DownsamplingMessage::Put,
                    "demo/x",
                    subject
                ),
                "{label} is governed, not exempt"
            );
        }
    }

    /// The kind classification is bound to real built messages, so a codec arm
    /// rename reds here. R2394 re-measured what the arms ARE at the pin: a push
    /// resolves on its BODY (put and del are separate kinds, the half this round
    /// changed), a `Request` is a Query whatever it carries, and `Declare` /
    /// `ResponseFinal` / OAM stay the hard `false` arms.
    #[test]
    fn message_kind_classifies_the_bodies_zenoh_throttles() {
        use wz_session_core::push_build::{build_push_del_literal, build_push_literal};
        use wz_session_core::request_build::build_request_query;
        use wz_session_core::response_build::build_response_reply;

        let push = NetworkMessage::Push(Box::new(
            build_push_literal("demo/x", b"1234").expect("build put"),
        ));
        assert_eq!(
            message_kinds(&JudgedFacts::of_message(&push, true)),
            &[DownsamplingMessage::Put]
        );

        // The kind that did not exist before this round. A real Del off the
        // push builder, so collapsing the two body arms back into one reds here
        // as well as at the selector test.
        let del = NetworkMessage::Push(Box::new(
            build_push_del_literal("demo/x").expect("build del"),
        ));
        assert_eq!(
            message_kinds(&JudgedFacts::of_message(&del, true)),
            &[DownsamplingMessage::Delete]
        );

        let query = NetworkMessage::Request(Box::new(
            build_request_query(
                1,
                wz_session_core::wire_key::WireKey::literal("demo/q").expect("a literal key"),
            )
            .expect("build query"),
        ));
        assert_eq!(
            message_kinds(&JudgedFacts::of_message(&query, true)),
            &[DownsamplingMessage::Query]
        );

        let reply = NetworkMessage::Response(Box::new(
            build_response_reply(
                1,
                wz_session_core::wire_key::WireKey::literal("demo/q").expect("a literal key"),
                b"abc",
            )
            .expect("build reply"),
        ));
        assert_eq!(
            message_kinds(&JudgedFacts::of_message(&reply, true)),
            &[DownsamplingMessage::Reply]
        );

        let declare = NetworkMessage::Declare(Box::new(
            wz_session_core::declare_build::build_declare_queryable(0, 0, Some("demo/q"))
                .expect("build decl queryable"),
        ));
        assert!(
            message_kinds(&JudgedFacts::of_message(&declare, true)).is_empty(),
            "the control plane is never throttled"
        );
    }

    /// R2701 — ONE rule timer, read and written from TWO threads, and the
    /// interval holds across the boundary.
    ///
    /// This is the behavioural half of the `Send + Sync` bound the
    /// [`Interceptor`](super::Interceptor) seam gained: an interceptor shared
    /// between threads is now a shape the type system permits, so the timer has
    /// to be correct in it. The previous `Cell` could not even be ASKED this
    /// question — `&DownsamplingInterceptor` was not `Send`, so this test does
    /// not compile against it, which is the control.
    ///
    /// DETERMINISTIC on purpose, not a race: the spawned thread is JOINED before
    /// the second verdict is taken, so the assertion is about the timer being
    /// SHARED, never about which thread won. A racing variant would witness the
    /// same property less clearly and would be the kind of test that passes for
    /// scheduling reasons.
    #[test]
    fn one_rule_timer_is_shared_across_threads() {
        use std::sync::Arc;

        let ds = Arc::new(ingress(vec![rule(&["demo/**"], Duration::from_secs(60))]));
        let t0 = Instant::now();

        // Thread A takes the rule's first admission and records the instant.
        let worker = {
            let ds = Arc::clone(&ds);
            std::thread::spawn(move || ds.admit_one(t0, DownsamplingMessage::Put, "demo/a", None))
        };
        assert!(
            worker.join().expect("the admitting thread panicked"),
            "the first message under the rule is admitted"
        );

        // Thread B (this one) is inside the same interval, against the SAME
        // timer. A per-thread timer would admit here; the shared one drops.
        assert!(
            !ds.admit_one(
                t0 + Duration::from_millis(10),
                DownsamplingMessage::Put,
                "demo/b",
                None
            ),
            "the interval recorded on the other thread still governs this one"
        );
    }
}

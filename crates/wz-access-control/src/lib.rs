// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The §5.16 access-control ACL policy kernel — the PURE decision engine, the
//! wz mirror of zenoh `net/routing/interceptor/authorization.rs`
//! (`PolicyEnforcer::policy_decision_point`) plus the `zenoh-config`
//! `AclConfig` shape it is built from.
//!
//! # What this is (and is not)
//!
//! This crate is ONLY the policy decision function:
//! `(subject zid, flow, action, keyexpr) -> Permission`. It holds no message
//! types, no transport state, no async — a published key is a `&str`, a subject
//! is a [`Zid`]. That separation is deliberate and mirrors zenoh's own split:
//! `authorization.rs` (this crate) is the pure engine; `access_control.rs`
//! (the wz interceptor enforcer ADAPTER, in wz-runtime-tokio) is what matches
//! on `NetworkMessage` bodies and calls this engine; `interceptor/mod.rs` (the
//! wz interceptor SEAM, also in wz-runtime-tokio) is the composable chain that
//! runs the adapter at the face message boundary. The seam + adapter reference
//! the codec message types, so they CANNOT live here — exactly why zenoh keeps
//! `authorization.rs` free of `NetworkMessage`.
//!
//! # SSOT reuse, not invention
//!
//! - The subject is the routing [`Zid`] (wz-routing-graph), the same identity
//!   the routing layer keys on — not a parallel id type. zenoh's full subject
//!   (`SubjectProperty<{interface,cert_cn,username,link,zid}>`) is carried here
//!   as [`SubjectSelector`] (`Any` | `Zid`) plus the rule's inline narrowing
//!   axes: link protocol and interface (R311y453), username (R2631) and
//!   cert-common-name (R2698). ALL FIVE of upstream's axes are expressible now.
//!   The certificate one arrives differently from the rest — off the TLS / QUIC
//!   handshake rather than `Z_EXT_AUTH` — which is why it rides on the
//!   [`LinkSubject`] the two link axes already travel on rather than taking a
//!   parameter of its own.
//! - Keyexpr rule matching uses
//!   [`keyexpr_includes`]:
//!   a rule keyexpr must INCLUDE the message keyexpr (`rule ⊇ msg`), the
//!   directional predicate zenoh's `policy_decision_point` applies via
//!   `deny.nodes_including(key_expr)` / `allow.nodes_including(key_expr)`. This
//!   is NOT the symmetric intersection the pub/sub route filter uses — the two
//!   diverge (rule `home/*` does not include `home/**`, yet they intersect), so
//!   reusing the route filter's matcher here would be a silent ACL defect.
//!
//! # Decision semantics (faithful to zenoh `policy_decision_point`)
//!
//! For a request `(subject, flow, action, keyexpr)`:
//!
//! 1. No rules at all → the configured [`AclConfig::default_permission`].
//! 2. A DENY rule that applies (same flow, subject matches, action listed, some
//!    rule keyexpr includes the message keyexpr) → [`Permission::Deny`]
//!    (deny wins, checked first).
//! 3. Otherwise, if the default is [`Permission::Allow`] → `Allow`.
//! 4. Otherwise (default `Deny`), an applicable ALLOW rule → `Allow`, else
//!    `Deny`.
//!
//! The `subject` of step 2/4 is OPTIONAL: `None` is a face whose peer identity
//! the enforcer could not resolve, and it takes the same four steps as any other
//! request rather than a fifth of its own. Only [`SubjectSelector::Any`] matches
//! it, which keeps a wildcard deny effective and a zid-targeted allow inert — see
//! [`AclPolicy::decision`] for why that pair is the fail-closed one, and
//! open-debt item 655 for the escape it repairs.
//!
//! # Container note (perf, not semantics)
//!
//! zenoh folds rule keyexprs into a `KeBoxTree` for sublinear `nodes_including`
//! lookup; this engine keeps an `O(rules)` linear scan — the same correct
//! linear posture wz's interest matcher takes (`linkstate_interest`), with the
//! tree a tracked perf follow-up. The decision PRECEDENCE (deny-first, then
//! default, then allow) is the faithful part and is independent of the
//! container.

#[cfg(test)]
use wz_test_panics as _;

use wz_routing_graph::Zid;
use wz_session_core::credential_identity::{held_common_name, CommonName};
use wz_session_core::keyexpr_match::keyexpr_includes;
use wz_session_core::link::{InterceptorLink, LinkKind, LinkSubject};

/// Allow or deny — zenoh-config `Permission`. The verdict of every rule and the
/// workspace default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Permission {
    /// The request is permitted.
    Allow,
    /// The request is blocked.
    Deny,
}

impl Permission {
    /// The lowercase wire/admin string (zenoh-config `Permission` rendering) — the
    /// SSOT for the admin config-GET view (`acl_default` / `acl_rules.permission`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Permission::Allow => "allow",
            Permission::Deny => "deny",
        }
    }

    /// R2652 — the verdict upstream spells `text`, or `None`. One table, as
    /// everywhere else in this vocabulary family.
    pub fn from_upstream_str(text: &str) -> Option<Permission> {
        [Permission::Allow, Permission::Deny]
            .into_iter()
            .find(|p| p.as_str() == text)
    }
}

/// The flow a rule (and a request) applies to — zenoh `InterceptorFlow`.
/// Ingress is a message arriving INTO this node across a face; egress is a
/// message this node SENDS out a face. The first atom enforces
/// [`Ingress`](AclFlow::Ingress); egress is wired with the egress seam.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AclFlow {
    /// A message received from a face.
    Ingress,
    /// A message sent to a face.
    Egress,
}

impl AclFlow {
    /// The lowercase wire/admin string for the config-GET `acl_rules.flow` view.
    pub fn as_str(&self) -> &'static str {
        match self {
            AclFlow::Ingress => "ingress",
            AclFlow::Egress => "egress",
        }
    }

    /// R2652 — both directions, which is also what upstream's absent `flows`
    /// resolves to.
    pub const ALL: [AclFlow; 2] = [AclFlow::Ingress, AclFlow::Egress];

    /// The flow upstream spells `text`, or `None` — derived by searching
    /// [`Self::ALL`] through [`Self::as_str`], so there is ONE table and the
    /// inverse cannot disagree with it.
    pub fn from_upstream_str(text: &str) -> Option<AclFlow> {
        AclFlow::ALL.iter().copied().find(|f| f.as_str() == text)
    }
}

/// The action a rule restricts — zenoh `AclMessage`, and as of R311y458 the
/// SAME NINE actions in the same order (`zenoh-config/src/lib.rs:354-364`):
/// the data plane ([`Put`](AclMessage::Put) / [`Delete`](AclMessage::Delete)),
/// the query plane ([`Query`](AclMessage::Query) / [`Reply`](AclMessage::Reply)
/// / [`DeclareQueryable`](AclMessage::DeclareQueryable)), the subscription
/// control plane ([`DeclareSubscriber`](AclMessage::DeclareSubscriber)), and the
/// three liveliness actions. An action governs BOTH the declare and the
/// undeclare of its kind, exactly as zenoh reuses one action for the pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AclMessage {
    /// A data Push with a `Put` payload.
    Put,
    /// A data Push with a `Del` payload (a tombstone / key removal).
    Delete,
    /// A subscription interest declaration crossing the mesh — denying it stops
    /// a peer from registering interest in the keyexpr (zenoh
    /// `AclMessage::DeclareSubscriber`).
    DeclareSubscriber,
    /// A routed query (a `Request` carrying a `Query`) — denying it stops a peer
    /// from querying the keyexpr across the mesh (zenoh `AclMessage::Query`).
    Query,
    /// A queryable interest declaration crossing the mesh — denying it stops a
    /// peer from registering a queryable for the keyexpr, the query-plane twin of
    /// [`DeclareSubscriber`](AclMessage::DeclareSubscriber) (zenoh
    /// `AclMessage::DeclareQueryable`).
    DeclareQueryable,
    /// A query reply (a `Response`, Reply or Err) — denying it stops a peer from
    /// answering a query on the keyexpr (zenoh `AclMessage::Reply`).
    Reply,
    /// A liveliness token declaration — denying it stops a peer from asserting
    /// liveliness on the keyexpr (zenoh `AclMessage::LivelinessToken`). Governs
    /// the `UndeclareToken` too.
    LivelinessToken,
    /// A liveliness SUBSCRIPTION — a token-carrying `Interest` whose mode
    /// includes FUTURE, i.e. a peer registering for the token stream (zenoh
    /// `AclMessage::DeclareLivelinessSubscriber`).
    DeclareLivelinessSubscriber,
    /// A one-shot liveliness GET — a token-carrying `Interest` whose mode is
    /// CURRENT only, i.e. a snapshot of the alive matching tokens (zenoh
    /// `AclMessage::LivelinessQuery`). Separate from
    /// [`DeclareLivelinessSubscriber`](AclMessage::DeclareLivelinessSubscriber)
    /// because zenoh splits the Interest arms on mode, not on the token flag.
    LivelinessQuery,
}

impl AclMessage {
    /// The lowercase wire/admin string (mirrors zenoh `AclMessage` names) for the
    /// config-GET `acl_rules.messages` view.
    pub fn as_str(&self) -> &'static str {
        match self {
            AclMessage::Put => "put",
            AclMessage::Delete => "delete",
            AclMessage::DeclareSubscriber => "declare_subscriber",
            AclMessage::Query => "query",
            AclMessage::DeclareQueryable => "declare_queryable",
            AclMessage::Reply => "reply",
            AclMessage::LivelinessToken => "liveliness_token",
            AclMessage::DeclareLivelinessSubscriber => "declare_liveliness_subscriber",
            AclMessage::LivelinessQuery => "liveliness_query",
        }
    }

    /// R2652 — every kind, so the INVERSE of [`Self::as_str`] can be derived
    /// rather than written a second time.
    ///
    /// Its completeness is held by `every_acl_message_is_listed_in_all`, whose
    /// exhaustive `match` stops compiling when a kind is added — the only thing
    /// that makes a hand-written list like this trustworthy.
    pub const ALL: [AclMessage; 9] = [
        AclMessage::Put,
        AclMessage::Delete,
        AclMessage::DeclareSubscriber,
        AclMessage::Query,
        AclMessage::DeclareQueryable,
        AclMessage::Reply,
        AclMessage::LivelinessToken,
        AclMessage::DeclareLivelinessSubscriber,
        AclMessage::LivelinessQuery,
    ];

    /// The kind upstream spells `text`, or `None`.
    pub fn from_upstream_str(text: &str) -> Option<AclMessage> {
        AclMessage::ALL.iter().copied().find(|m| m.as_str() == text)
    }
}

/// Which subject a rule applies to — the zid part of zenoh's `SubjectProperty`.
/// [`Any`](SubjectSelector::Any) is zenoh's `Wildcard` (the rule applies to every
/// peer); [`Zid`](SubjectSelector::Zid) is `Exactly(zid)` (only that peer). The
/// link-protocol and interface subjects are NOT here: they narrow a rule rather
/// than name a peer, so R311y453 put them on
/// [`AclRule`](AclRule#structfield.link_protocols) instead, and R2631 put the
/// username on [`AclRule`](AclRule#structfield.usernames) beside them. What remains
/// absent from zenoh's `SubjectProperty` set is the cert-common-name, which comes
/// from a TLS / QUIC link's certificate rather than from `Z_EXT_AUTH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SubjectSelector {
    /// Matches every peer (zenoh `SubjectProperty::Wildcard`).
    Any,
    /// Matches only the peer with this routing identity (zenoh
    /// `SubjectProperty::Exactly`).
    Zid(Zid),
}

impl SubjectSelector {
    /// Whether this selector matches the request's subject zid, where `None` is
    /// an UNATTRIBUTABLE face — one whose peer identity the enforcer could not
    /// resolve (open-debt item 655, R2347).
    ///
    /// The two arms answer an absent subject differently, and that split is the
    /// whole point:
    ///
    /// - [`Any`](SubjectSelector::Any) does not READ the subject, so nothing
    ///   about an absent one stops it matching. A rule saying "every peer"
    ///   governs a peer whose name is unknown exactly as it governs one whose
    ///   name is known.
    /// - [`Zid`](SubjectSelector::Zid) NAMES a peer, and an absent identity is
    ///   not that peer. This is a definite negative, the posture
    ///   [`matches_protocols`](wz_session_core::link::LinkSubject::matches_protocols)
    ///   already takes for a resolved-but-empty set.
    ///
    /// Fed through [`AclPolicy::decision`]'s deny-first / default / allow-narrow
    /// order, the pair is fail-CLOSED in both directions: a wildcard DENY still
    /// reaches the unattributable face, and a zid-targeted ALLOW does not rescue
    /// it from a default-deny policy. Answering `true` for both arms would leak
    /// the second; answering `false` for both would lose the first, which is the
    /// escape item 655 named.
    #[inline]
    fn matches(&self, subject: Option<&Zid>) -> bool {
        match self {
            SubjectSelector::Any => true,
            SubjectSelector::Zid(z) => subject == Some(z),
        }
    }
}

/// One access-control rule — zenoh `AclConfigRule` expanded to a single
/// subject. A rule APPLIES to a request when the flows match, the subject
/// selector matches, the action is in [`messages`](AclRule::messages), and at
/// least one of [`key_exprs`](AclRule::key_exprs) INCLUDES the message keyexpr.
#[derive(Debug, Clone)]
pub struct AclRule {
    /// Which peer this rule governs.
    pub subject: SubjectSelector,
    /// The rule keyexprs (literals or `*`/`**` patterns). A rule matches when
    /// any one of these INCLUDES the message keyexpr (`rule ⊇ msg`).
    pub key_exprs: Vec<String>,
    /// The actions this rule restricts.
    pub messages: Vec<AclMessage>,
    /// The flow this rule applies to.
    pub flow: AclFlow,
    /// R311y453 — the LINK-PROTOCOL subject axis: the rule governs only a face
    /// whose transport speaks one of these. EMPTY means the rule does not narrow
    /// by protocol, which is zenoh's `link_protocols: None`
    /// (`zenoh-config/src/lib.rs:134`).
    ///
    /// On a link whose protocol is not known a deny governs and an allow does
    /// not — see [`AclRule::governs_link`].
    pub link_protocols: Vec<InterceptorLink>,
    /// R311y453 — the NIC-NAME subject axis: the rule governs only a face whose
    /// link sits on one of these interfaces. EMPTY means the rule does not narrow
    /// by interface (zenoh's `interfaces: None`).
    ///
    /// On a link whose NICs are not known a deny governs and an allow does not —
    /// see [`AclRule::governs_link`]. A link RESOLVED to no NIC (a unix socket, a
    /// pipe) is a definite non-match for both.
    pub interfaces: Vec<String>,
    /// R2631 — the USERNAME subject axis: the rule governs only a face whose peer
    /// authenticated as one of these. EMPTY means the rule does not narrow by
    /// user, which is zenoh's `usernames: None` expanding to `Wildcard`:
    ///
    /// `zenoh/src/net/routing/interceptor/authorization.rs` @ `let usernames = config_subject`
    ///
    /// Unlike the two link axes above for a deny rule: a face
    /// with NO username does not match a rule that names one. That is upstream's
    /// `(SubjectProperty::Exactly(_), None) => false`, and it is a definite answer
    /// rather than an indeterminate one — a session either authenticated a name or
    /// it did not, and there is no "the resolver failed" state to be cautious
    /// about. See [`AclRule::governs_username`].
    pub usernames: Vec<AclUsername>,
    /// R2698 — the CERT-COMMON-NAME subject axis, upstream's fifth and the last
    /// one wz had nowhere to put: the rule governs only a face whose peer
    /// presented a leaf certificate carrying one of these common names. EMPTY
    /// means the rule does not narrow by certificate, zenoh's
    /// `cert_common_names: None` expanding to `Wildcard`:
    ///
    /// `zenoh/src/net/routing/interceptor/authorization.rs` @ `let cert_common_names = config_subject`
    ///
    /// It follows [`usernames`](AclRule#structfield.usernames) rather than the
    /// two link axes above, and for the same reason: a peer either presented a
    /// named certificate or it did not, so a face with NO common name is a
    /// definite non-match for a rule that names one
    /// (`(SubjectProperty::Exactly(_), None) => false`). There is no "the
    /// resolver failed" state to be cautious about — the value is read from the
    /// handshake the link already completed. See
    /// [`AclRule::governs_cert_common_name`].
    ///
    /// ⚠ IT ARRIVES ON THE LINK, not the session, which is why nothing in this
    /// struct's signature says where it comes from: the enforcer reads it off
    /// the [`LinkSubject`] it already holds.
    pub cert_common_names: Vec<AclCertCommonName>,
    /// The verdict when the rule applies.
    pub permission: Permission,
}

/// R2631 — a username an ACL rule can name: non-blank text.
///
/// A type rather than a `String` so a blank name is UNREPRESENTABLE on a rule
/// instead of silently matching nobody. Upstream refuses it when the policy is
/// built, using `trim().is_empty()`:
///
/// `zenoh/src/net/routing/interceptor/authorization.rs` @ `"Found empty username value in subject '{}'",`
///
/// wz's policy constructor is infallible, so the refusal
/// moves to the one place a username enters a rule. The stored value is NOT trimmed,
/// exactly as upstream compares the configured string as written.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AclUsername(String);

/// A username that is empty or whitespace-only, which upstream refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlankUsername;

impl AclUsername {
    /// A rule username, refused when blank.
    pub fn new(name: impl Into<String>) -> Result<Self, BlankUsername> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(BlankUsername);
        }
        Ok(Self(name))
    }

    /// The name as configured.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// R2698 — a certificate common name an ACL rule can name: non-blank text.
///
/// [`AclUsername`]'s twin, and deliberately a SEPARATE type rather than a reuse:
/// the two axes are checked against different values from different layers, and
/// a shared newtype would let a rule's usernames be compared against a
/// certificate name by a single wrong field access. Upstream keeps them
/// distinct for the same reason (`CertCommonName` beside `Username`).
///
/// Upstream refuses a blank one when the policy is built, by the same
/// `trim().is_empty()` test it applies to usernames:
///
/// `zenoh/src/net/routing/interceptor/authorization.rs` @ `"Found empty cert_common_name value in subject '{}'",`
///
/// wz's policy constructor is infallible, so the refusal moves to the one place
/// a common name enters a rule. The stored value is NOT trimmed, exactly as
/// upstream compares the configured string as written.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AclCertCommonName(String);

/// A certificate common name that is empty or whitespace-only, which upstream
/// refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlankCertCommonName;

impl AclCertCommonName {
    /// A rule certificate common name, refused when blank.
    pub fn new(name: impl Into<String>) -> Result<Self, BlankCertCommonName> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(BlankCertCommonName);
        }
        Ok(Self(name))
    }

    /// The name as configured.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AclRule {
    /// R311y453 — whether this rule's LINK subject axes admit `subject`, i.e.
    /// whether the rule governs the face the message arrived on at all.
    ///
    /// Both axes must pass, and an axis left EMPTY does not narrow.
    ///
    /// A link whose NICs or protocol are not known (its resolver failed, its set
    /// is past the build's bounds, a program's own transport) is answered by what
    /// the rule would do to it: an ALLOW governs only a link that shows a value it
    /// lists, since it would otherwise admit a link nobody identified, and a DENY
    /// governs the unknown one. Upstream's `(Exactly(_), None) => false` is the
    /// same answer for an allow and leaves the deny out; wz keeps the deny.
    pub fn governs_link(&self, subject: Option<&LinkSubject>) -> bool {
        let when_unknown = self.permission == Permission::Deny;
        LinkSubject::protocol_listed(subject, &self.link_protocols).unwrap_or(when_unknown)
            && LinkSubject::interface_listed(subject, &self.interfaces).unwrap_or(when_unknown)
    }

    /// R2631 — whether this rule's USERNAME axis admits the face's authenticated
    /// `username`: upstream's `SubjectProperty::matches` for that one axis.
    ///
    /// - no usernames listed — `Wildcard`, governs every face, named or not;
    /// - a name listed, the face has one — governs only on equality;
    /// - a name listed, the face has none — does NOT govern
    ///   (`(SubjectProperty::Exactly(_), None) => false`).
    ///
    /// `None` covers every face that authenticated no name: an unauthenticated
    /// session, a pubkey-only one, a session whose identity was not UTF-8, and
    /// every INITIATOR-side face, since upstream records `UsrPwdId(None)` when
    /// dialing and only the accepting side learns who connected.
    pub fn governs_username(&self, username: Option<&str>) -> bool {
        if self.usernames.is_empty() {
            return true;
        }
        match username {
            Some(name) => self.usernames.iter().any(|u| u.as_str() == name),
            None => false,
        }
    }

    /// R2698 — whether this rule's CERT-COMMON-NAME axis admits the face's peer
    /// certificate name: upstream's `SubjectProperty::matches` for that one
    /// axis, and [`governs_username`](Self::governs_username)'s twin arm for
    /// arm.
    ///
    /// - no common names listed — `Wildcard`, governs every face, certificate
    ///   or not;
    /// - a name listed, the peer presented one — governs only on equality;
    /// - a name listed, the peer presented none — does NOT govern.
    ///
    /// `None` covers every face with no certificate name to report, which
    /// [`LinkSubject::cert_common_name`] enumerates: a link with no certificate
    /// at all, a peer that sent no chain, and a certificate whose subject has no
    /// common name.
    pub fn governs_cert_common_name(&self, cert_common_name: Option<&str>) -> bool {
        if self.cert_common_names.is_empty() {
            return true;
        }
        match cert_common_name {
            Some(name) => self.cert_common_names.iter().any(|c| c.as_str() == name),
            None => false,
        }
    }
}

/// The access-control configuration — the wz mirror of `zenoh-config`'s
/// `AclConfig`, the SINGLE construction shape every policy source funnels
/// through (the programmatic demo builder today; a `deploy.yaml` loader later
/// — both produce this struct, so there is one construction path, exactly as
/// zenoh has one `PolicyEnforcer::init(&AclConfig)`).
#[derive(Debug, Clone)]
pub struct AclConfig {
    /// The verdict when no rule applies (zenoh `default_permission`).
    pub default_permission: Permission,
    /// The ordered rule set.
    pub rules: Vec<AclRule>,
}

// WHICH KEYS THIS ANSWERS. Upstream configures the same engine under
// `access_control/default_permission`, `access_control/rules`,
// `access_control/subjects`, `access_control/policies` and
// `access_control/enabled`.
//
// ⚠ R2652 — ALL FIVE ARE HONOURED NOW, and the three sentences that used to
// stand here have to be replaced rather than amended, because two of them were
// wrong about upstream and the third described a gap that no longer exists.
// They moved to `HONOURED_CONFIG_KEYS`; `WzConfig::acl_inputs` retains the
// document and `zenoh_config::acl_config_from_inputs` compiles it into an
// `AclConfig`.
//
//  * "wz's config reader honours none of them, so all five are carried in
//    `UNHONOURED_READER_GAP`" — true until the reader was built, and the note
//    was the witness that said what was missing. It has been paid.
//  * "`enabled` has no switch to build, because a peer with no policy installed
//    already enforces nothing" — FALSE, and measured false against a real
//    zenohd. The sentence answers the wrong question: the switch is not for a
//    node with no rules, it is for a node WITH rules that are turned off, which
//    is the only reason the key exists. Upstream's `init` compiles rules only
//    inside `if self.acl_enabled`, and its default is `false`, so a document
//    carrying rules and not the key enforces NOTHING on a stock zenohd.
//  * "a `subjects` entry reaches THREE of upstream's five axes" — R2631 made it
//    four by putting `usernames` on `AclRule`, and only `cert_common_names` has
//    nowhere to go. A subject naming it is handled by permission, not dropped:
//    an `allow` rule is not installed and a `deny` rule is installed with the
//    axis dropped, so neither can end up looser than the document asked for.
//    See `acl_config_from_inputs`.
//
// R2151 (open-debt item 540) added this comment when the five moved lists:
// until then the classification lived only in the reader's own doc, which made
// it a claim with no witness at the capability. That is still why it is here.

impl AclConfig {
    /// A default-deny configuration with no rules — every request denied. The
    /// strictest base a deploy adds allow-rules onto.
    pub fn deny_all() -> Self {
        Self {
            default_permission: Permission::Deny,
            rules: Vec::new(),
        }
    }

    /// A default-allow configuration with no rules — every request allowed. The
    /// base a deploy adds deny-rules onto (the common "open mesh with a few
    /// forbidden keyexprs" shape).
    pub fn allow_all() -> Self {
        Self {
            default_permission: Permission::Allow,
            rules: Vec::new(),
        }
    }
}

/// The compiled policy — the wz mirror of zenoh's `PolicyEnforcer`. Holds the
/// immutable rule set; the per-face resolved subject and the message-kind
/// dispatch live in the interceptor enforcer adapter (wz-runtime-tokio), which
/// shares this policy as an `Arc` across faces exactly as zenoh shares one
/// `Arc<PolicyEnforcer>` across its per-transport enforcers.
#[derive(Debug, Clone)]
pub struct AclPolicy {
    config: AclConfig,
    /// R2631 — whether any rule narrows by username, computed once here. See
    /// [`Self::reads_username`].
    reads_username: bool,
}

impl AclPolicy {
    /// Compile a policy from its configuration.
    pub fn new(config: AclConfig) -> Self {
        let reads_username = config.rules.iter().any(|r| !r.usernames.is_empty());
        Self {
            config,
            reads_username,
        }
    }

    /// R2631 — whether a face's username can change any verdict of this policy.
    ///
    /// `false` means no rule names a user, so [`Self::decision`] gives the same
    /// answer for every username including `None`. An enforcer uses it to skip
    /// reading the session identity at all — a lock and an allocation per message
    /// — for every policy that does not ask for it, which is every policy that
    /// existed before the axis did. It is an optimisation that cannot change a
    /// verdict: when it is `false`, [`AclRule::governs_username`] is `true` for
    /// every rule regardless of its argument.
    pub fn reads_username(&self) -> bool {
        self.reads_username
    }

    /// The configured default verdict — exposed so a caller can distinguish a
    /// configured-but-default-allow policy from "no policy".
    pub fn default_permission(&self) -> Permission {
        self.config.default_permission
    }

    /// R311y54 — the ordered rule set, for the admin config-GET FULL per-rule dump
    /// (`acl_rules`): each rule's subject / flow / messages / permission / key_exprs.
    /// The detail complement to [`Self::deny_key_exprs`] (the denied-keyexpr
    /// summary); allow rules + the subject/flow/message detail appear only here.
    pub fn rules(&self) -> &[AclRule] {
        &self.config.rules
    }

    /// R311y49 — the keyexprs appearing in at least one DENY rule, sorted and
    /// deduplicated: the admin-introspection summary of "what this policy forbids".
    /// It is the GET-observable surface of a runtime ACL reconfigure — a config
    /// write that adds or changes a deny rule changes THIS list, so the admin
    /// config GET observes the change (the read-path counterpart to the data-plane
    /// drop). A SUMMARY, not the full per-rule dump: the subject / message-kind /
    /// flow of each rule are elided (a detailed rule view is a deferred richer
    /// admin layer); two different rules denying the same keyexpr collapse to one
    /// entry. Allow rules never appear here.
    pub fn deny_key_exprs(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .config
            .rules
            .iter()
            .filter(|r| r.permission == Permission::Deny)
            .flat_map(|r| r.key_exprs.iter().cloned())
            .collect();
        keys.sort();
        keys.dedup();
        keys
    }

    /// The verdict for a request — the wz port of zenoh
    /// `PolicyEnforcer::policy_decision_point` (deny-first, then default, then
    /// allow). `keyexpr` is the message's key expression; each rule keyexpr is
    /// tested for INCLUSION of it via the [`keyexpr_includes`] SSOT.
    ///
    /// `subject` is OPTIONAL, and the `None` spelling is load-bearing rather
    /// than a convenience (open-debt item 655, R2347). It means the enforcer
    /// could not resolve the peer identity of the face — in wz, the peer's zid
    /// arrived non-conformant and `peer_zid_routing` rejected it. Until R2347 the
    /// enforcer answered that case ITSELF, by returning early and admitting, so a
    /// peer that presented an all-zero zid was exempt from every rule including
    /// the wildcard ones; taking the `Option` here moves the question to the one
    /// place that owns policy, and makes it unskippable at a call site.
    ///
    /// Upstream has no such state to answer, and that is measured rather than
    /// assumed. Its zid is validated at CODEC DECODE
    /// (`commons/zenoh-codec/src/core/zenohid.rs`
    /// @ `ZenohIdProto::try_from(&id[..size])`), which goes through
    /// `uhlc::ID`'s `NonZeroU128` and so refuses the all-zero slice: a transport
    /// that presents no valid identity never opens, and the branch this
    /// function now answers is one upstream cannot reach at all. Where upstream
    /// comes CLOSEST — an `authn_ids` matching no subject entry — it leaves the
    /// verdict at the configured default rather than admitting
    /// (`zenoh/src/net/routing/interceptor/access_control.rs`
    /// @ `let mut decision = policy_enforcer.default_permission`). Routing an
    /// absent subject through the rule set, where only [`SubjectSelector::Any`]
    /// can match it, lands on that same default whenever no wildcard rule
    /// applies. So this is not a divergence: it is what upstream would do if
    /// upstream could reach the branch.
    ///
    /// R2631 — `username` is the face's authenticated name
    /// ([`AclRule::governs_username`] says how each rule reads it). It is a
    /// parameter of THIS function rather than a second entry point on purpose: a
    /// username-blind `decision` left callable beside it would make every
    /// username-scoped DENY skippable at a call site, which is the shape open-debt
    /// item 655 closed for the zid.
    pub fn decision(
        &self,
        subject: Option<&Zid>,
        flow: AclFlow,
        action: AclMessage,
        keyexpr: &str,
        link: Option<&LinkSubject>,
        username: Option<&str>,
    ) -> Permission {
        let decided = self.decide(subject, flow, action, keyexpr, link, username);
        decided.permission
    }

    /// [`Self::decision`] together with what decided it: the rule at a position
    /// of [`Self::rules`], or the configured default.
    ///
    /// This is the body [`Self::decision`] runs, not a second reading of the
    /// rules, so an enforcer and a caller asking why can never disagree about a
    /// verdict. The rule named is the FIRST applicable one of the kind that
    /// decided: deny rules are checked before anything else, and allow rules
    /// only narrow a default-deny policy. Under a default-allow policy an
    /// applicable allow rule changes nothing, so such a verdict is
    /// [`DecidedBy::Default`] even when an allow rule also applies.
    pub fn decide(
        &self,
        subject: Option<&Zid>,
        flow: AclFlow,
        action: AclMessage,
        keyexpr: &str,
        link: Option<&LinkSubject>,
        username: Option<&str>,
    ) -> AclDecision {
        let by_default = AclDecision {
            permission: self.config.default_permission,
            decided_by: DecidedBy::Default,
        };
        if self.config.rules.is_empty() {
            return by_default;
        }
        // Each rule keyexpr is tested for `rule ⊇ msg` (the directional ACL
        // predicate).
        let applies = |rule: &AclRule| -> bool {
            rule.flow == flow
                && rule.subject.matches(subject)
                // R311y453 — the LINK subject axes, checked beside the zid
                // subject: zenoh decides these in the interceptor FACTORY (it
                // simply does not install the interceptor on a non-matching
                // transport); wz has one chain for every face, so the same
                // narrowing happens per rule, here.
                && rule.governs_link(link)
                // R2631 — the USERNAME axis. Upstream resolves it in the factory
                // with the other four; wz reads it per rule here for the reason
                // the link axes above give.
                && rule.governs_username(username)
                // R2698 — the CERT-COMMON-NAME axis, read off the SAME
                // `LinkSubject` the two link axes above are judged from. It
                // needs no parameter of its own for that reason, and the reason
                // is not economy: the value is a property of the link the
                // message arrived on, so a second channel for it could disagree
                // with `governs_link`'s about which face is being judged.
                && rule.governs_cert_common_name(
                    link.and_then(|subject| subject.cert_common_name.as_deref()),
                )
                && rule.messages.contains(&action)
                && rule
                    .key_exprs
                    .iter()
                    .any(|ke| keyexpr_includes(ke, keyexpr))
        };
        // Deny wins, checked first (zenoh `deny.nodes_including(..).any(..)`).
        for (index, rule) in self.config.rules.iter().enumerate() {
            if rule.permission == Permission::Deny && applies(rule) {
                return AclDecision {
                    permission: Permission::Deny,
                    decided_by: DecidedBy::Rule(index),
                };
            }
        }
        // No deny matched: a default-allow policy permits without consulting the
        // allow rules (they only narrow a default-deny).
        if self.config.default_permission == Permission::Allow {
            return by_default;
        }
        // Default-deny: permit only on an explicit allow match.
        for (index, rule) in self.config.rules.iter().enumerate() {
            if rule.permission == Permission::Allow && applies(rule) {
                return AclDecision {
                    permission: Permission::Allow,
                    decided_by: DecidedBy::Rule(index),
                };
            }
        }
        by_default
    }

    /// The verdict for a request whose subject is only PARTLY known, over every
    /// value of the unknown attributes that a rule of this policy can tell
    /// apart.
    ///
    /// Each completion of `subject` is decided by [`Self::decide`], so this is
    /// the router's own verdict asked several times, never an estimate of it.
    /// An unknown attribute is tried with each value the rules that could
    /// apply (same flow, the action listed, a rule keyexpr including
    /// `keyexpr`) name for it, and with one value none of them names:
    ///
    /// - zid: every zid such a rule names, and one zid none names. An unknown
    ///   zid is a face that HAS one, so the unattributable face
    ///   (`Known(None)`) is not among the values tried.
    /// - link protocol: every protocol such a rule names, and one it does not
    ///   (when [`InterceptorLink::ALL`] has one left).
    /// - interfaces: each named interface on its own, and a link on no NIC.
    ///   A link on several NICs is governed by the union of what its NICs
    ///   are, so it decides nothing the single ones do not.
    /// - username and certificate common name: every name such a rule
    ///   names, and none, which every rule naming one reads as a non-match,
    ///   the same reading it gives a name it does not list.
    ///
    /// `key` says which decisions count as the same answer: a caller that
    /// names rules by where they came from passes a key that maps two rules of
    /// one origin to one value. [`AclJudgement::needs`] lists every unknown
    /// attribute for which two completions differing in that attribute alone
    /// get a different permission or a different key; it is empty exactly when
    /// the answer is the same for every completion. A completion count above
    /// [`JUDGE_COMBINATION_LIMIT`] is not enumerated, and the judgement says
    /// so rather than guessing.
    pub fn judge<K: Clone + PartialEq>(
        &self,
        subject: &PartialSubject,
        flow: AclFlow,
        action: AclMessage,
        keyexpr: &str,
        key: impl Fn(AclDecision) -> K,
    ) -> AclJudgement<K> {
        let mut relevant: Vec<&AclRule> = Vec::new();
        for rule in &self.config.rules {
            let includes = rule
                .key_exprs
                .iter()
                .any(|ke| keyexpr_includes(ke, keyexpr));
            if rule.flow == flow && rule.messages.contains(&action) && includes {
                relevant.push(rule);
            }
        }

        let zids: Vec<Option<Zid>> = match &subject.zid {
            Attribute::Known(zid) => vec![*zid],
            Attribute::Unknown => {
                let mut named: Vec<Zid> = Vec::new();
                for rule in &relevant {
                    let SubjectSelector::Zid(zid) = rule.subject else {
                        continue;
                    };
                    if !named.contains(&zid) {
                        named.push(zid);
                    }
                }
                let other = unnamed_zid(&named);
                named.push(other);
                named.into_iter().map(Some).collect()
            }
        };
        let protocols: Vec<InterceptorLink> = match &subject.link_protocol {
            Attribute::Known(protocol) => vec![*protocol],
            Attribute::Unknown => {
                let mut named: Vec<InterceptorLink> = Vec::new();
                for rule in &relevant {
                    for protocol in &rule.link_protocols {
                        if !named.contains(protocol) {
                            named.push(*protocol);
                        }
                    }
                }
                let other = InterceptorLink::ALL.iter().find(|p| !named.contains(p));
                if let Some(other) = other {
                    named.push(*other);
                }
                named
            }
        };
        let interfaces: Vec<Vec<String>> = match &subject.interfaces {
            Attribute::Known(names) => vec![names.clone()],
            Attribute::Unknown => {
                let mut named: Vec<Vec<String>> = Vec::new();
                for rule in &relevant {
                    for name in &rule.interfaces {
                        let single = vec![name.clone()];
                        if !named.contains(&single) {
                            named.push(single);
                        }
                    }
                }
                named.push(Vec::new());
                named
            }
        };
        let usernames: Vec<Option<String>> = match &subject.username {
            Attribute::Known(name) => vec![name.clone()],
            Attribute::Unknown => {
                let mut named: Vec<Option<String>> = Vec::new();
                for rule in &relevant {
                    for name in &rule.usernames {
                        push_new_name(&mut named, name.as_str());
                    }
                }
                named.push(None);
                named
            }
        };
        // A common name longer than a link keeps names no link: one whose peer presents it is
        // refused at its handshake, so no request comes over it. A rule naming one governs no
        // link and adds no completion; a subject stating one is not judged.
        let (common_names, carried): (Vec<Option<CommonName>>, bool) =
            match &subject.cert_common_name {
                Attribute::Known(None) => (vec![None], true),
                Attribute::Known(Some(name)) => match held_common_name(name) {
                    Ok(name) => (vec![Some(name)], true),
                    Err(_) => (vec![None], false),
                },
                Attribute::Unknown => {
                    let mut named: Vec<Option<CommonName>> = Vec::new();
                    for rule in &relevant {
                        for name in &rule.cert_common_names {
                            let Ok(name) = held_common_name(name.as_str()) else {
                                continue;
                            };
                            let name = Some(name);
                            if !named.contains(&name) {
                                named.push(name);
                            }
                        }
                    }
                    named.push(None);
                    (named, true)
                }
            };

        let axes = [
            (SubjectAttribute::Zid, zids.len()),
            (SubjectAttribute::LinkProtocol, protocols.len()),
            (SubjectAttribute::Interfaces, interfaces.len()),
            (SubjectAttribute::Username, usernames.len()),
            (SubjectAttribute::CertCommonName, common_names.len()),
        ];
        let mut total = Some(1usize);
        for (_, n) in &axes {
            total = total.and_then(|t| t.checked_mul(*n));
        }
        let Some(total) = total.filter(|t| carried && *t <= JUDGE_COMBINATION_LIMIT) else {
            let mut needs = Vec::new();
            for (attribute, n) in &axes {
                if *n > 1 {
                    needs.push(*attribute);
                }
            }
            return AclJudgement {
                permission: None,
                decided_by: Vec::new(),
                needs,
                exhaustive: false,
            };
        };

        // Mixed radix over the five axes, the zid digit varying fastest. Every
        // axis has at least one value, so `total` is at least one.
        let mut strides = [0usize; 5];
        let mut stride = 1usize;
        for (slot, (_, n)) in strides.iter_mut().zip(axes.iter()) {
            *slot = stride;
            stride *= *n;
        }
        let digit = |index: usize, axis: usize| (index / strides[axis]) % axes[axis].1;

        let mut decisions: Vec<(Permission, K)> = Vec::with_capacity(total);
        for index in 0..total {
            let link = LinkSubject {
                kind: link_kind_of(protocols[digit(index, 1)]),
                // A set no link could tell, past the build's bounds, is judged as a link
                // would report it: not determined.
                interfaces: wz_session_core::link::InterfaceNames::listed(
                    wz_session_core::link::InterfaceBounds::BUILD,
                    interfaces[digit(index, 2)].iter().map(String::as_str),
                ),
                cert_common_name: common_names[digit(index, 4)].clone(),
                cert_credential_zid: None,
            };
            let zid = zids[digit(index, 0)].as_ref();
            let username = usernames[digit(index, 3)].as_deref();
            let decision = self.decide(zid, flow, action, keyexpr, Some(&link), username);
            decisions.push((decision.permission, key(decision)));
        }

        let mut needs = Vec::new();
        for (axis, (attribute, n)) in axes.iter().enumerate() {
            let mut varies = false;
            for index in (0..total).filter(|i| digit(*i, axis) == 0) {
                for k in 1..*n {
                    varies |= decisions[index] != decisions[index + k * strides[axis]];
                }
            }
            if varies {
                needs.push(*attribute);
            }
        }
        let first = decisions[0].0;
        let settled = decisions.iter().all(|(p, _)| *p == first);
        let mut decided_by: Vec<K> = Vec::new();
        for (_, k) in &decisions {
            if !decided_by.contains(k) {
                decided_by.push(k.clone());
            }
        }
        AclJudgement {
            permission: settled.then_some(first),
            decided_by,
            needs,
            exhaustive: true,
        }
    }
}

/// What decided a verdict of [`AclPolicy::decide`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecidedBy {
    /// The configured default permission: no rule applied, or the default is
    /// allow and no deny rule applied.
    Default,
    /// The rule at this position of [`AclPolicy::rules`].
    Rule(usize),
}

/// A verdict and what decided it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AclDecision {
    /// The verdict [`AclPolicy::decision`] returns for the same request.
    pub permission: Permission,
    /// The rule or the default that produced it.
    pub decided_by: DecidedBy,
}

/// One attribute of a request's subject, as a caller that may not know it
/// states it to [`AclPolicy::judge`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attribute<T> {
    /// Not known: every value a rule can tell apart is tried.
    Unknown,
    /// Known to be this.
    Known(T),
}

/// A request's subject with each attribute known or not, the input of
/// [`AclPolicy::judge`]. These are the five axes a rule can narrow by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartialSubject {
    /// The peer's zid. `Known(None)` is a face the router could not attribute
    /// to any peer (see [`AclPolicy::decision`]).
    pub zid: Attribute<Option<Zid>>,
    /// The protocol a rule sees the link as.
    pub link_protocol: Attribute<InterceptorLink>,
    /// The names of the NICs the link sits on. `Known(vec![])` is a link on no
    /// NIC (a unix socket, a pipe, a serial line).
    pub interfaces: Attribute<Vec<String>>,
    /// The name the peer authenticated with. `Known(None)` is a face that
    /// authenticated no name.
    pub username: Attribute<Option<String>>,
    /// The common name of the peer's leaf certificate. `Known(None)` is a face
    /// with no certificate name to report.
    pub cert_common_name: Attribute<Option<String>>,
}

impl PartialSubject {
    /// A subject nothing is known about.
    pub const UNKNOWN: Self = Self {
        zid: Attribute::Unknown,
        link_protocol: Attribute::Unknown,
        interfaces: Attribute::Unknown,
        username: Attribute::Unknown,
        cert_common_name: Attribute::Unknown,
    };
}

/// A subject attribute a judgement can depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SubjectAttribute {
    /// [`PartialSubject::zid`].
    Zid,
    /// [`PartialSubject::link_protocol`].
    LinkProtocol,
    /// [`PartialSubject::interfaces`].
    Interfaces,
    /// [`PartialSubject::username`].
    Username,
    /// [`PartialSubject::cert_common_name`].
    CertCommonName,
}

impl SubjectAttribute {
    /// The attribute's name, the field name of [`PartialSubject`].
    pub fn as_str(&self) -> &'static str {
        match self {
            SubjectAttribute::Zid => "zid",
            SubjectAttribute::LinkProtocol => "link_protocol",
            SubjectAttribute::Interfaces => "interfaces",
            SubjectAttribute::Username => "username",
            SubjectAttribute::CertCommonName => "cert_common_name",
        }
    }
}

/// The most completions [`AclPolicy::judge`] decides for one request. Past it
/// the judgement is returned with [`AclJudgement::exhaustive`] false. The
/// count is the product, over the unknown attributes, of the values the
/// applicable rules name for each, so a policy reaches it only with hundreds
/// of named values on several unknown attributes at once.
pub const JUDGE_COMBINATION_LIMIT: usize = 1 << 16;

/// The answer of [`AclPolicy::judge`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AclJudgement<K> {
    /// The verdict, when every completion of the subject gets the same one;
    /// `None` when it depends on an unknown attribute, or when the completions
    /// were not enumerated.
    pub permission: Option<Permission>,
    /// The distinct keys of the decisions, in the order first met. One entry
    /// when the decision is the same for every completion.
    pub decided_by: Vec<K>,
    /// The unknown attributes the answer depends on, in the order of
    /// [`PartialSubject`]'s fields. Empty when the answer is determined.
    pub needs: Vec<SubjectAttribute>,
    /// False when the completions outnumbered [`JUDGE_COMBINATION_LIMIT`], or
    /// when the subject states a certificate common name longer than a link
    /// keeps (`wz_session_core::caps::LINK_COMMON_NAME_BYTES`), whose link is
    /// refused at its handshake: then `permission` is `None`, `decided_by` is
    /// empty and `needs` lists every unknown attribute with more than one value
    /// to try.
    pub exhaustive: bool,
}

/// A zid none of `named` is. `named` is finite, so one of the first
/// `named.len() + 1` candidates is free.
fn unnamed_zid(named: &[Zid]) -> Zid {
    let mut n: u64 = 1;
    loop {
        let candidate = Zid::from_slice(&n.to_le_bytes());
        if !named.contains(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Add `name` to `named` unless it is there already.
fn push_new_name(named: &mut Vec<Option<String>>, name: &str) {
    let name = Some(String::from(name));
    if !named.contains(&name) {
        named.push(name);
    }
}

/// A link kind a rule sees as `protocol`. Rules read only the protocol, so
/// any kind that maps to it decides the same.
fn link_kind_of(protocol: InterceptorLink) -> Option<LinkKind> {
    LinkKind::ALL
        .iter()
        .copied()
        .find(|kind| kind.interceptor_protocol() == protocol)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zid(b: &[u8]) -> Zid {
        Zid::from_slice(b)
    }

    fn deny_rule(subject: SubjectSelector, ke: &str) -> AclRule {
        AclRule {
            subject,
            key_exprs: vec![ke.to_owned()],
            messages: vec![AclMessage::Put],
            flow: AclFlow::Ingress,
            permission: Permission::Deny,
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
            usernames: Vec::new(),
            cert_common_names: Vec::new(),
        }
    }

    fn allow_rule(subject: SubjectSelector, ke: &str) -> AclRule {
        AclRule {
            permission: Permission::Allow,
            ..deny_rule(subject, ke)
        }
    }

    #[test]
    fn deny_key_exprs_collects_sorted_deduped_deny_keys_only() {
        // R311y49 — the admin-introspection summary: only DENY rules' keyexprs,
        // sorted + deduped; allow rules and the rule's subject/message/flow elided.
        let policy = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![
                deny_rule(SubjectSelector::Any, "mesh/data"),
                allow_rule(SubjectSelector::Any, "metrics/**"), // allow: excluded
                deny_rule(SubjectSelector::Any, "admin/**"),
                deny_rule(SubjectSelector::Any, "mesh/data"), // dup: collapsed
            ],
        });
        assert_eq!(
            policy.deny_key_exprs(),
            vec!["admin/**".to_owned(), "mesh/data".to_owned()]
        );
        // No rules at all -> empty (a default-allow open policy forbids nothing).
        assert!(AclPolicy::new(AclConfig::allow_all())
            .deny_key_exprs()
            .is_empty());
    }

    #[test]
    fn enum_as_str_maps_match_zenoh_names() {
        // R311y54 — the wire/admin-string SSOT used by the config-GET acl_rules dump.
        assert_eq!(Permission::Allow.as_str(), "allow");
        assert_eq!(Permission::Deny.as_str(), "deny");
        assert_eq!(AclFlow::Ingress.as_str(), "ingress");
        assert_eq!(AclFlow::Egress.as_str(), "egress");
        assert_eq!(AclMessage::Put.as_str(), "put");
        assert_eq!(AclMessage::Delete.as_str(), "delete");
        assert_eq!(AclMessage::DeclareSubscriber.as_str(), "declare_subscriber");
        assert_eq!(AclMessage::Query.as_str(), "query");
        assert_eq!(AclMessage::DeclareQueryable.as_str(), "declare_queryable");
        assert_eq!(AclMessage::Reply.as_str(), "reply");
    }

    #[test]
    fn rules_accessor_returns_the_ordered_rule_set() {
        // R311y54 — the full per-rule dump source (the detail complement to
        // deny_key_exprs): preserves order, includes allow rules + every field.
        let policy = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![
                deny_rule(SubjectSelector::Any, "mesh/data"),
                allow_rule(SubjectSelector::Zid(zid(&[1, 2])), "metrics/**"),
            ],
        });
        let rules = policy.rules();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].permission, Permission::Deny);
        assert_eq!(rules[1].permission, Permission::Allow);
        assert_eq!(rules[1].subject, SubjectSelector::Zid(zid(&[1, 2])));
        assert!(AclPolicy::new(AclConfig::allow_all()).rules().is_empty());
    }

    #[test]
    fn no_rules_returns_the_default_permission() {
        let z = zid(&[1]);
        assert_eq!(
            AclPolicy::new(AclConfig::allow_all()).decision(
                Some(&z),
                AclFlow::Ingress,
                AclMessage::Put,
                "x/y",
                None,
                None
            ),
            Permission::Allow
        );
        assert_eq!(
            AclPolicy::new(AclConfig::deny_all()).decision(
                Some(&z),
                AclFlow::Ingress,
                AclMessage::Put,
                "x/y",
                None,
                None
            ),
            Permission::Deny
        );
    }

    /// OPEN-DEBT 655 (R2347) — an UNATTRIBUTABLE subject takes the rule set, not
    /// an exemption.
    ///
    /// The three directions are asserted together because each one alone is
    /// satisfiable by a wrong answer: "always deny" passes the first, "always
    /// allow" passes the third, and either passes the second by accident. Only
    /// all three at once pin `Any` matching while `Zid` does not.
    #[test]
    fn an_unattributable_subject_is_governed_by_the_rules_that_do_not_name_a_peer() {
        // 1. A WILDCARD deny reaches it. This is the escape item 655 named: the
        //    enforcer used to return early and admit before the rule was read.
        let wildcard_deny = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![deny_rule(SubjectSelector::Any, "admin/**")],
        });
        assert_eq!(
            wildcard_deny.decision(
                None,
                AclFlow::Ingress,
                AclMessage::Put,
                "admin/cfg",
                None,
                None
            ),
            Permission::Deny,
            "a rule that does not name a peer governs a peer with no name"
        );
        // 2. A ZID-TARGETED allow does NOT rescue it from a default-deny policy —
        //    the other direction of fail-closed, and the one a blanket "absent
        //    matches everything" (the LINK axes' rule) would have leaked.
        let named_allow = AclPolicy::new(AclConfig {
            default_permission: Permission::Deny,
            rules: vec![allow_rule(SubjectSelector::Zid(zid(&[7])), "admin/**")],
        });
        assert_eq!(
            named_allow.decision(
                None,
                AclFlow::Ingress,
                AclMessage::Put,
                "admin/cfg",
                None,
                None
            ),
            Permission::Deny,
            "a rule naming one peer does not reach a peer with no name"
        );
        assert_eq!(
            named_allow.decision(
                Some(&zid(&[7])),
                AclFlow::Ingress,
                AclMessage::Put,
                "admin/cfg",
                None,
                None
            ),
            Permission::Allow,
            "control: the SAME rule still admits the peer it names, so the \
             previous assertion is about the absent subject and not about the rule"
        );
        // 3. Not a blanket deny: with nothing applicable, an unattributable
        //    request lands on the configured default, exactly where upstream's
        //    no-matched-subject path lands.
        assert_eq!(
            wildcard_deny.decision(
                None,
                AclFlow::Ingress,
                AclMessage::Put,
                "demo/data",
                None,
                None
            ),
            Permission::Allow,
            "outside every rule, the default permission carries it"
        );
        assert_eq!(
            AclPolicy::new(AclConfig::deny_all()).decision(
                None,
                AclFlow::Ingress,
                AclMessage::Put,
                "demo/data",
                None,
                None
            ),
            Permission::Deny,
            "and a deny default denies it — the default is read, not overridden"
        );
    }

    #[test]
    fn deny_rule_blocks_a_matching_keyexpr_on_an_allow_default() {
        let z = zid(&[1]);
        let policy = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![deny_rule(SubjectSelector::Any, "admin/**")],
        });
        // Denied: the deny rule's `admin/**` includes `admin/cfg`.
        assert_eq!(
            policy.decision(
                Some(&z),
                AclFlow::Ingress,
                AclMessage::Put,
                "admin/cfg",
                None,
                None
            ),
            Permission::Deny
        );
        // Allowed: outside the deny keyexpr, the allow default carries it.
        assert_eq!(
            policy.decision(
                Some(&z),
                AclFlow::Ingress,
                AclMessage::Put,
                "demo/data",
                None,
                None
            ),
            Permission::Allow
        );
    }

    #[test]
    fn allow_rule_admits_a_matching_keyexpr_on_a_deny_default() {
        let z = zid(&[1]);
        let policy = AclPolicy::new(AclConfig {
            default_permission: Permission::Deny,
            rules: vec![allow_rule(SubjectSelector::Any, "metrics/**")],
        });
        assert_eq!(
            policy.decision(
                Some(&z),
                AclFlow::Ingress,
                AclMessage::Put,
                "metrics/cpu",
                None,
                None
            ),
            Permission::Allow
        );
        // Default-deny carries everything the allow rule does not cover.
        assert_eq!(
            policy.decision(
                Some(&z),
                AclFlow::Ingress,
                AclMessage::Put,
                "admin/cfg",
                None,
                None
            ),
            Permission::Deny
        );
    }

    #[test]
    fn deny_wins_over_an_overlapping_allow() {
        let z = zid(&[1]);
        let policy = AclPolicy::new(AclConfig {
            default_permission: Permission::Deny,
            rules: vec![
                allow_rule(SubjectSelector::Any, "secret/**"),
                deny_rule(SubjectSelector::Any, "secret/key"),
            ],
        });
        // Both rules apply to `secret/key`; deny wins.
        assert_eq!(
            policy.decision(
                Some(&z),
                AclFlow::Ingress,
                AclMessage::Put,
                "secret/key",
                None,
                None
            ),
            Permission::Deny
        );
        // Only the allow applies here.
        assert_eq!(
            policy.decision(
                Some(&z),
                AclFlow::Ingress,
                AclMessage::Put,
                "secret/pub",
                None,
                None
            ),
            Permission::Allow
        );
    }

    #[test]
    fn a_zid_subject_rule_only_governs_that_peer() {
        let denied = zid(&[0xAA]);
        let other = zid(&[0xBB]);
        let policy = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![deny_rule(SubjectSelector::Zid(denied), "admin/**")],
        });
        // The named peer is denied admin/**.
        assert_eq!(
            policy.decision(
                Some(&denied),
                AclFlow::Ingress,
                AclMessage::Put,
                "admin/cfg",
                None,
                None
            ),
            Permission::Deny
        );
        // Another peer is not governed by that rule -> allow default.
        assert_eq!(
            policy.decision(
                Some(&other),
                AclFlow::Ingress,
                AclMessage::Put,
                "admin/cfg",
                None,
                None
            ),
            Permission::Allow
        );
    }

    #[test]
    fn a_rule_does_not_apply_across_flows() {
        let z = zid(&[1]);
        let policy = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![deny_rule(SubjectSelector::Any, "admin/**")],
        });
        // The deny rule is Ingress-flow; an Egress request is not governed by it.
        assert_eq!(
            policy.decision(
                Some(&z),
                AclFlow::Egress,
                AclMessage::Put,
                "admin/cfg",
                None,
                None
            ),
            Permission::Allow
        );
    }

    #[test]
    fn a_rule_only_governs_its_listed_actions() {
        let z = zid(&[1]);
        // A rule listing Delete + DeclareSubscriber (but NOT Put) governs those
        // two actions and leaves Put to the allow default — the engine is
        // action-generic, so the new actions flow through the same decision.
        let policy = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                subject: SubjectSelector::Any,
                key_exprs: vec!["admin/**".to_owned()],
                messages: vec![AclMessage::Delete, AclMessage::DeclareSubscriber],
                flow: AclFlow::Ingress,
                permission: Permission::Deny,
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
                usernames: Vec::new(),
                cert_common_names: Vec::new(),
            }],
        });
        assert_eq!(
            policy.decision(
                Some(&z),
                AclFlow::Ingress,
                AclMessage::Delete,
                "admin/cfg",
                None,
                None
            ),
            Permission::Deny
        );
        assert_eq!(
            policy.decision(
                Some(&z),
                AclFlow::Ingress,
                AclMessage::DeclareSubscriber,
                "admin/cfg",
                None,
                None
            ),
            Permission::Deny
        );
        // Put is not in the rule's action set -> allow default carries it.
        assert_eq!(
            policy.decision(
                Some(&z),
                AclFlow::Ingress,
                AclMessage::Put,
                "admin/cfg",
                None,
                None
            ),
            Permission::Allow
        );
    }

    // ── R2698: the CERT-COMMON-NAME subject axis ─────────────────────────

    fn cn(name: &str) -> AclCertCommonName {
        AclCertCommonName::new(name).expect("a non-blank test common name")
    }

    /// A link subject carrying `cert_common_name` and nothing else narrowed, so
    /// a decision made through it is decided by that axis alone.
    fn link_named(cert_common_name: Option<&str>) -> LinkSubject {
        LinkSubject {
            kind: None,
            interfaces: None,
            cert_common_name: cert_common_name
                .map(|name| held_common_name(name).expect("a test name within the bound")),
            cert_credential_zid: None,
        }
    }

    fn put_over_link(policy: &AclPolicy, link: &LinkSubject) -> Permission {
        policy.decision(
            None,
            AclFlow::Ingress,
            AclMessage::Put,
            "admin/cfg",
            Some(link),
            None,
        )
    }

    /// R2698 — a rule naming a certificate governs that peer, not another one,
    /// and not a face that presented no certificate name at all.
    ///
    /// The three faces are asserted together for the reason the username twin
    /// below gives: each alone is satisfiable by a wrong matcher, and only the
    /// unnamed face separates upstream's `(Exactly(_), None) => false` from a
    /// fail-closed reading that would deny it. The default-deny half is the
    /// mirror — an allow naming one certificate must not rescue the others.
    #[test]
    fn a_cert_common_name_rule_governs_only_that_peer_and_never_an_unnamed_one() {
        let deny_named = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                cert_common_names: vec![cn("leaf.example")],
                ..deny_rule(SubjectSelector::Any, "admin/**")
            }],
        });
        assert_eq!(
            put_over_link(&deny_named, &link_named(Some("leaf.example"))),
            Permission::Deny,
        );
        assert_eq!(
            put_over_link(&deny_named, &link_named(Some("other.example"))),
            Permission::Allow,
        );
        assert_eq!(
            put_over_link(&deny_named, &link_named(None)),
            Permission::Allow,
            "a face with no certificate name is not the named peer",
        );

        let allow_named = AclPolicy::new(AclConfig {
            default_permission: Permission::Deny,
            rules: vec![AclRule {
                cert_common_names: vec![cn("leaf.example")],
                ..allow_rule(SubjectSelector::Any, "admin/**")
            }],
        });
        assert_eq!(
            put_over_link(&allow_named, &link_named(Some("leaf.example"))),
            Permission::Allow,
        );
        assert_eq!(
            put_over_link(&allow_named, &link_named(Some("other.example"))),
            Permission::Deny,
        );
        assert_eq!(
            put_over_link(&allow_named, &link_named(None)),
            Permission::Deny,
        );
    }

    /// One kind of narrowing of a rule, and the faces each test of it is put to:
    /// the link and the username a put arrives with.
    struct Narrowing {
        what: &'static str,
        narrow: fn(&mut AclRule),
        listed: (Option<LinkSubject>, Option<&'static str>),
        other: (Option<LinkSubject>, Option<&'static str>),
        /// The faces that do not carry the value the rule names one of.
        unknown: Vec<(Option<LinkSubject>, Option<&'static str>)>,
        /// Whether a deny rule so narrowed governs those faces.
        deny_governs_unknown: bool,
    }

    /// Every kind a rule narrows a link or a user by. A face without a NIC list
    /// or a protocol is one nobody could judge; a face without a name is one that
    /// authenticated none, which is an answer.
    fn narrowings() -> Vec<Narrowing> {
        let over = |kind: Option<LinkKind>, nics: Option<&[&str]>| {
            Some(LinkSubject {
                kind,
                interfaces: nics.map(|nics| {
                    wz_session_core::link::InterfaceNames::listed(
                        wz_session_core::link::InterfaceBounds::BUILD,
                        nics.iter().copied(),
                    )
                    .expect("test NICs within the bounds")
                }),
                cert_common_name: None,
                cert_credential_zid: None,
            })
        };
        vec![
            Narrowing {
                what: "interface",
                narrow: |rule| rule.interfaces = vec!["eth0".to_owned()],
                listed: (over(Some(LinkKind::Tcp), Some(&["eth0"])), None),
                other: (over(Some(LinkKind::Tcp), Some(&["eth1"])), None),
                unknown: vec![(over(Some(LinkKind::Tcp), None), None), (None, None)],
                deny_governs_unknown: true,
            },
            Narrowing {
                what: "protocol",
                narrow: |rule| rule.link_protocols = vec![InterceptorLink::Tcp],
                listed: (over(Some(LinkKind::Tcp), None), None),
                other: (over(Some(LinkKind::Udp), None), None),
                unknown: vec![(over(None, Some(&["eth0"])), None), (None, None)],
                deny_governs_unknown: true,
            },
            Narrowing {
                what: "protocol and interface",
                narrow: |rule| {
                    rule.link_protocols = vec![InterceptorLink::Tcp];
                    rule.interfaces = vec!["eth0".to_owned()];
                },
                listed: (over(Some(LinkKind::Tcp), Some(&["eth0"])), None),
                other: (over(Some(LinkKind::Udp), None), None),
                unknown: vec![
                    (over(Some(LinkKind::Tcp), None), None),
                    (over(None, Some(&["eth0"])), None),
                ],
                deny_governs_unknown: true,
            },
            Narrowing {
                what: "username",
                narrow: |rule| rule.usernames = vec![user("alice")],
                listed: (None, Some("alice")),
                other: (None, Some("bob")),
                unknown: vec![(None, None)],
                deny_governs_unknown: false,
            },
            Narrowing {
                what: "certificate",
                narrow: |rule| rule.cert_common_names = vec![cn("leaf.example")],
                listed: (Some(link_named(Some("leaf.example"))), None),
                other: (Some(link_named(Some("other.example"))), None),
                unknown: vec![(Some(link_named(None)), None), (None, None)],
                deny_governs_unknown: false,
            },
        ]
    }

    /// A rule narrowed to a value a face is not known to have never ADMITS the
    /// face: an allow governs only a face that shows the value. A deny narrowed to
    /// a NIC or a protocol governs the face it cannot judge.
    ///
    /// Each rule stands over the opposite default, so the verdict is the rule's
    /// own permission exactly where it governs.
    #[test]
    fn a_narrowed_allow_admits_no_face_it_cannot_judge() {
        for narrowing in narrowings() {
            for permission in [Permission::Allow, Permission::Deny] {
                let default_permission = match permission {
                    Permission::Allow => Permission::Deny,
                    Permission::Deny => Permission::Allow,
                };
                let mut rule = AclRule {
                    permission,
                    ..deny_rule(SubjectSelector::Any, "admin/**")
                };
                (narrowing.narrow)(&mut rule);
                let policy = AclPolicy::new(AclConfig {
                    default_permission,
                    rules: vec![rule],
                });
                let verdict = |face: &(Option<LinkSubject>, Option<&'static str>)| {
                    policy.decision(
                        None,
                        AclFlow::Ingress,
                        AclMessage::Put,
                        "admin/cfg",
                        face.0.as_ref(),
                        face.1,
                    )
                };
                let case = format!("{permission:?} narrowed by {}", narrowing.what);
                assert_eq!(verdict(&narrowing.listed), permission, "{case}: the value");
                assert_eq!(
                    verdict(&narrowing.other),
                    default_permission,
                    "{case}: another value"
                );
                let governs = permission == Permission::Deny && narrowing.deny_governs_unknown;
                for face in &narrowing.unknown {
                    assert_eq!(
                        verdict(face),
                        if governs {
                            permission
                        } else {
                            default_permission
                        },
                        "{case}: no value, {face:?}"
                    );
                }
            }
        }
    }

    /// R2698 — an EMPTY list is upstream's wildcard: the rule governs every
    /// face, certificate or not. Without this arm the axis could be implemented
    /// as "always require a name" and the test above would still pass.
    #[test]
    fn a_rule_naming_no_certificate_governs_every_face() {
        let deny_all = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![deny_rule(SubjectSelector::Any, "admin/**")],
        });
        assert_eq!(
            put_over_link(&deny_all, &link_named(Some("leaf.example"))),
            Permission::Deny,
        );
        assert_eq!(
            put_over_link(&deny_all, &link_named(None)),
            Permission::Deny
        );
    }

    /// R2698 — blank is refused where it enters a rule, and a padded name is
    /// kept VERBATIM, because upstream compares the configured string as
    /// written. The pair matters together: trimming on the way in would make
    /// `" leaf "` match `leaf`, which the document did not ask for.
    #[test]
    fn a_blank_cert_common_name_is_refused_and_a_padded_one_is_kept_verbatim() {
        assert!(AclCertCommonName::new("").is_err());
        assert!(AclCertCommonName::new("   ").is_err());
        assert_eq!(cn(" leaf.example ").as_str(), " leaf.example ");
    }

    // ── R2631: the USERNAME subject axis ─────────────────────────────────

    fn user(name: &str) -> AclUsername {
        AclUsername::new(name).expect("a non-blank test username")
    }

    fn put(policy: &AclPolicy, subject: Option<&Zid>, username: Option<&str>) -> Permission {
        policy.decision(
            subject,
            AclFlow::Ingress,
            AclMessage::Put,
            "admin/cfg",
            None,
            username,
        )
    }

    /// A rule naming a user governs that user, not another one, and not a face
    /// that authenticated no name at all.
    ///
    /// The three faces are asserted together because each alone is satisfiable
    /// by a wrong matcher: "deny everyone" passes alice, "ignore the axis" passes
    /// alice too, and only the unnamed face separates upstream's
    /// `(Exactly(_), None) => false` from a fail-closed reading that would deny
    /// it. The default-deny half is the mirror: an allow naming alice must not
    /// rescue bob or the unnamed face.
    #[test]
    fn a_username_rule_governs_only_the_named_user_and_never_an_unnamed_face() {
        let z = zid(&[7]);
        let deny_alice = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                usernames: vec![user("alice")],
                ..deny_rule(SubjectSelector::Any, "admin/**")
            }],
        });
        assert_eq!(put(&deny_alice, Some(&z), Some("alice")), Permission::Deny);
        assert_eq!(put(&deny_alice, Some(&z), Some("bob")), Permission::Allow);
        assert_eq!(put(&deny_alice, Some(&z), None), Permission::Allow);

        let allow_alice = AclPolicy::new(AclConfig {
            default_permission: Permission::Deny,
            rules: vec![AclRule {
                usernames: vec![user("alice")],
                ..allow_rule(SubjectSelector::Any, "admin/**")
            }],
        });
        assert_eq!(
            put(&allow_alice, Some(&z), Some("alice")),
            Permission::Allow
        );
        assert_eq!(put(&allow_alice, Some(&z), Some("bob")), Permission::Deny);
        assert_eq!(put(&allow_alice, Some(&z), None), Permission::Deny);
    }

    /// An EMPTY username list does not narrow: upstream's `usernames: None`
    /// becomes `Wildcard`, which matches a named face and an unnamed one alike.
    /// Without this, adding the axis would have silently narrowed every rule
    /// written before it existed.
    #[test]
    fn a_rule_that_names_no_user_governs_every_face() {
        let z = zid(&[7]);
        let policy = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![deny_rule(SubjectSelector::Any, "admin/**")],
        });
        assert_eq!(put(&policy, Some(&z), Some("alice")), Permission::Deny);
        assert_eq!(put(&policy, Some(&z), None), Permission::Deny);
    }

    /// The axes combine by AND, as upstream's `Subject::matches` does: a rule
    /// naming both a zid and a user governs only the face that is both.
    #[test]
    fn a_username_narrows_together_with_the_zid_rather_than_instead_of_it() {
        let (z1, z2) = (zid(&[1]), zid(&[2]));
        let policy = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                usernames: vec![user("alice")],
                ..deny_rule(SubjectSelector::Zid(z1), "admin/**")
            }],
        });
        assert_eq!(put(&policy, Some(&z1), Some("alice")), Permission::Deny);
        assert_eq!(put(&policy, Some(&z2), Some("alice")), Permission::Allow);
        assert_eq!(put(&policy, Some(&z1), Some("bob")), Permission::Allow);
    }

    /// A blank username cannot be put on a rule, as upstream refuses it at
    /// policy build; a padded one is kept exactly as written, since upstream
    /// rejects on `trim().is_empty()` but compares the configured string itself.
    #[test]
    fn a_blank_username_is_refused_and_a_padded_one_is_kept_verbatim() {
        assert_eq!(AclUsername::new(""), Err(BlankUsername));
        assert_eq!(AclUsername::new("  \t "), Err(BlankUsername));
        assert_eq!(user(" alice ").as_str(), " alice ");
        let z = zid(&[7]);
        let policy = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                usernames: vec![user(" alice ")],
                ..deny_rule(SubjectSelector::Any, "admin/**")
            }],
        });
        assert_eq!(put(&policy, Some(&z), Some("alice")), Permission::Allow);
        assert_eq!(put(&policy, Some(&z), Some(" alice ")), Permission::Deny);
    }

    /// `reads_username` is `true` exactly when some rule names a user — the
    /// condition under which an enforcer may skip reading the identity is the
    /// condition under which the answer cannot depend on it.
    #[test]
    fn reads_username_is_set_exactly_when_a_rule_names_a_user() {
        let plain = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![deny_rule(SubjectSelector::Any, "admin/**")],
        });
        assert!(!plain.reads_username());
        assert!(!AclPolicy::new(AclConfig::deny_all()).reads_username());
        let named = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![
                deny_rule(SubjectSelector::Any, "a/**"),
                AclRule {
                    usernames: vec![user("alice")],
                    ..deny_rule(SubjectSelector::Any, "b/**")
                },
            ],
        });
        assert!(named.reads_username());
    }

    // ── What decided a verdict, and a verdict over a partly known subject ──

    fn ask(policy: &AclPolicy, keyexpr: &str) -> AclDecision {
        let z = zid(&[1]);
        policy.decide(
            Some(&z),
            AclFlow::Ingress,
            AclMessage::Put,
            keyexpr,
            None,
            None,
        )
    }

    fn ask_decision(policy: &AclPolicy, keyexpr: &str) -> Permission {
        let z = zid(&[1]);
        policy.decision(
            Some(&z),
            AclFlow::Ingress,
            AclMessage::Put,
            keyexpr,
            None,
            None,
        )
    }

    /// `decide` names the first applicable rule of the kind that decided, or the
    /// default, and its permission is always `decision`'s.
    #[test]
    fn decide_names_the_rule_or_the_default_that_decided() {
        let open = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![
                allow_rule(SubjectSelector::Any, "admin/**"),
                deny_rule(SubjectSelector::Any, "admin/**"),
                deny_rule(SubjectSelector::Any, "admin/cfg"),
            ],
        });
        assert_eq!(
            ask(&open, "admin/cfg"),
            AclDecision {
                permission: Permission::Deny,
                decided_by: DecidedBy::Rule(1),
            },
            "the first applicable deny, not a later one and not the allow"
        );
        assert_eq!(
            ask(&open, "demo/data"),
            AclDecision {
                permission: Permission::Allow,
                decided_by: DecidedBy::Default,
            }
        );

        let closed = AclPolicy::new(AclConfig {
            default_permission: Permission::Deny,
            rules: vec![
                deny_rule(SubjectSelector::Any, "secret/**"),
                allow_rule(SubjectSelector::Any, "metrics/**"),
            ],
        });
        assert_eq!(
            ask(&closed, "metrics/cpu"),
            AclDecision {
                permission: Permission::Allow,
                decided_by: DecidedBy::Rule(1),
            }
        );
        assert_eq!(
            ask(&closed, "demo/data"),
            AclDecision {
                permission: Permission::Deny,
                decided_by: DecidedBy::Default,
            }
        );
        assert_eq!(
            ask(&AclPolicy::new(AclConfig::deny_all()), "x"),
            AclDecision {
                permission: Permission::Deny,
                decided_by: DecidedBy::Default,
            }
        );

        for policy in [&open, &closed] {
            for key in ["admin/cfg", "demo/data", "metrics/cpu", "secret/a"] {
                assert_eq!(
                    ask_decision(policy, key),
                    ask(policy, key).permission,
                    "decision and decide disagree on {key}"
                );
            }
        }
    }

    /// The judgement of a put on `keyexpr` by a subject described by `subject`,
    /// with the decisions keyed by what decided them.
    fn judge_put(
        policy: &AclPolicy,
        subject: &PartialSubject,
        keyexpr: &str,
    ) -> AclJudgement<DecidedBy> {
        policy.judge(subject, AclFlow::Ingress, AclMessage::Put, keyexpr, by_rule)
    }

    /// Decisions keyed by the rule position or the default that made them.
    fn by_rule(decision: AclDecision) -> DecidedBy {
        decision.decided_by
    }

    /// A rule that applies whatever the subject decides the answer outright,
    /// and the answer needs nothing.
    #[test]
    fn judge_reports_an_allow_and_a_deny_that_need_nothing() {
        let closed = AclPolicy::new(AclConfig {
            default_permission: Permission::Deny,
            rules: vec![allow_rule(SubjectSelector::Any, "metrics/**")],
        });
        let allowed = judge_put(&closed, &PartialSubject::UNKNOWN, "metrics/cpu");
        assert_eq!(allowed.permission, Some(Permission::Allow));
        assert_eq!(allowed.decided_by, vec![DecidedBy::Rule(0)]);
        assert!(allowed.needs.is_empty());
        assert!(allowed.exhaustive);

        let open = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![deny_rule(SubjectSelector::Any, "admin/**")],
        });
        let denied = judge_put(&open, &PartialSubject::UNKNOWN, "admin/cfg");
        assert_eq!(denied.permission, Some(Permission::Deny));
        assert_eq!(denied.decided_by, vec![DecidedBy::Rule(0)]);
        assert!(denied.needs.is_empty());
    }

    /// No rule applies: the default decides, and says so.
    #[test]
    fn judge_reports_the_default_when_no_rule_applies() {
        let closed = AclPolicy::new(AclConfig {
            default_permission: Permission::Deny,
            rules: vec![allow_rule(SubjectSelector::Any, "metrics/**")],
        });
        let judged = judge_put(&closed, &PartialSubject::UNKNOWN, "admin/cfg");
        assert_eq!(judged.permission, Some(Permission::Deny));
        assert_eq!(judged.decided_by, vec![DecidedBy::Default]);
        assert!(judged.needs.is_empty());
    }

    /// A rule narrowed by an attribute the caller does not know splits the
    /// answer, and the judgement names that attribute; knowing it settles it.
    #[test]
    fn judge_names_the_unknown_attribute_the_answer_depends_on() {
        let deny_alice = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                usernames: vec![user("alice")],
                ..deny_rule(SubjectSelector::Any, "admin/**")
            }],
        });
        let unknown = judge_put(&deny_alice, &PartialSubject::UNKNOWN, "admin/cfg");
        assert_eq!(unknown.permission, None);
        assert_eq!(unknown.needs, vec![SubjectAttribute::Username]);
        assert_eq!(
            unknown.decided_by,
            vec![DecidedBy::Rule(0), DecidedBy::Default]
        );
        assert!(unknown.exhaustive);

        let alice = PartialSubject {
            username: Attribute::Known(Some(String::from("alice"))),
            ..PartialSubject::UNKNOWN
        };
        let known = judge_put(&deny_alice, &alice, "admin/cfg");
        assert_eq!(known.permission, Some(Permission::Deny));
        assert!(known.needs.is_empty());

        let nobody = PartialSubject {
            username: Attribute::Known(None),
            ..PartialSubject::UNKNOWN
        };
        let unnamed = judge_put(&deny_alice, &nobody, "admin/cfg");
        assert_eq!(unnamed.permission, Some(Permission::Allow));
        assert_eq!(unnamed.decided_by, vec![DecidedBy::Default]);

        // The same rule does not apply to another key, so it splits nothing
        // there: only the rules that could apply are read.
        let elsewhere = judge_put(&deny_alice, &PartialSubject::UNKNOWN, "demo/data");
        assert_eq!(elsewhere.permission, Some(Permission::Allow));
        assert!(elsewhere.needs.is_empty());
    }

    /// Each of the five axes is tried, and only the one a rule narrows by is
    /// named.
    #[test]
    fn judge_tries_every_axis_a_rule_can_narrow_by() {
        fn narrowed(rule: AclRule) -> AclPolicy {
            AclPolicy::new(AclConfig {
                default_permission: Permission::Allow,
                rules: vec![rule],
            })
        }
        fn on(subject: PartialSubject, policy: &AclPolicy) -> Option<Permission> {
            judge_put(policy, &subject, "admin/cfg").permission
        }
        let base = || deny_rule(SubjectSelector::Any, "admin/**");
        let cases = [
            (
                narrowed(deny_rule(SubjectSelector::Zid(zid(&[0xAA])), "admin/**")),
                SubjectAttribute::Zid,
            ),
            (
                narrowed(AclRule {
                    link_protocols: vec![InterceptorLink::Tcp],
                    ..base()
                }),
                SubjectAttribute::LinkProtocol,
            ),
            (
                narrowed(AclRule {
                    interfaces: vec![String::from("eth0")],
                    ..base()
                }),
                SubjectAttribute::Interfaces,
            ),
            (
                narrowed(AclRule {
                    cert_common_names: vec![cn("leaf.example")],
                    ..base()
                }),
                SubjectAttribute::CertCommonName,
            ),
        ];
        for (policy, attribute) in &cases {
            let judged = judge_put(policy, &PartialSubject::UNKNOWN, "admin/cfg");
            assert_eq!(judged.permission, None, "{attribute:?}");
            assert_eq!(judged.needs, vec![*attribute]);
        }

        // Known values settle each one.
        assert_eq!(
            on(
                PartialSubject {
                    zid: Attribute::Known(Some(zid(&[0xAA]))),
                    ..PartialSubject::UNKNOWN
                },
                &cases[0].0
            ),
            Some(Permission::Deny)
        );
        assert_eq!(
            on(
                PartialSubject {
                    link_protocol: Attribute::Known(InterceptorLink::Udp),
                    ..PartialSubject::UNKNOWN
                },
                &cases[1].0
            ),
            Some(Permission::Allow)
        );
        assert_eq!(
            on(
                PartialSubject {
                    interfaces: Attribute::Known(vec![String::from("lo"), String::from("eth0")]),
                    ..PartialSubject::UNKNOWN
                },
                &cases[2].0
            ),
            Some(Permission::Deny),
            "a link on several NICs is governed when any of them is listed"
        );
        assert_eq!(
            on(
                PartialSubject {
                    interfaces: Attribute::Known(Vec::new()),
                    ..PartialSubject::UNKNOWN
                },
                &cases[2].0
            ),
            Some(Permission::Allow),
            "a link on no NIC is not governed by a rule naming one"
        );
        assert_eq!(
            on(
                PartialSubject {
                    cert_common_name: Attribute::Known(None),
                    ..PartialSubject::UNKNOWN
                },
                &cases[3].0
            ),
            Some(Permission::Allow)
        );
    }

    /// A common name longer than a link keeps names no link: a rule naming one
    /// adds no completion, so a rule narrowed to it alone decides nothing, and
    /// a subject stating one is not judged. CONTROL: the same rule naming a name
    /// at the bound splits the answer by the name. Turned red by a judgement
    /// that holds a name past the bound (`held_common_name` not applied) or
    /// enumerates a link no session keeps.
    #[test]
    fn judge_tries_no_common_name_a_link_cannot_carry() {
        let bound = wz_session_core::caps::LINK_COMMON_NAME_BYTES;
        let named = |name: &str| {
            AclPolicy::new(AclConfig {
                default_permission: Permission::Allow,
                rules: vec![AclRule {
                    cert_common_names: vec![cn(name)],
                    ..deny_rule(SubjectSelector::Any, "admin/**")
                }],
            })
        };
        let at_bound = "n".repeat(bound);
        let control = judge_put(&named(&at_bound), &PartialSubject::UNKNOWN, "admin/cfg");
        assert_eq!(control.needs, vec![SubjectAttribute::CertCommonName]);

        let past = "n".repeat(bound + 1);
        let long = named(&past);
        let unknown = judge_put(&long, &PartialSubject::UNKNOWN, "admin/cfg");
        assert_eq!(unknown.permission, Some(Permission::Allow));
        assert!(unknown.needs.is_empty() && unknown.exhaustive);

        let stated = PartialSubject {
            cert_common_name: Attribute::Known(Some(past)),
            ..PartialSubject::UNKNOWN
        };
        let refused = judge_put(&long, &stated, "admin/cfg");
        assert_eq!(refused.permission, None);
        assert!(refused.decided_by.is_empty() && !refused.exhaustive);
    }

    /// `needs` is read through the caller's key: three rules of one origin
    /// deciding for three zids is one answer to a caller that names origins,
    /// and three answers to one that names positions.
    #[test]
    fn judge_reads_the_answer_through_the_callers_key() {
        let policy = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![
                deny_rule(SubjectSelector::Zid(zid(&[0xAA])), "admin/**"),
                deny_rule(SubjectSelector::Zid(zid(&[0xBB])), "admin/**"),
                deny_rule(SubjectSelector::Any, "admin/**"),
            ],
        });
        let by_position = judge_put(&policy, &PartialSubject::UNKNOWN, "admin/cfg");
        assert_eq!(by_position.permission, Some(Permission::Deny));
        assert_eq!(by_position.needs, vec![SubjectAttribute::Zid]);
        assert_eq!(by_position.decided_by.len(), 3);

        fn any_rule(decision: AclDecision) -> bool {
            matches!(decision.decided_by, DecidedBy::Rule(_))
        }
        let by_origin = policy.judge(
            &PartialSubject::UNKNOWN,
            AclFlow::Ingress,
            AclMessage::Put,
            "admin/cfg",
            any_rule,
        );
        assert_eq!(by_origin.permission, Some(Permission::Deny));
        assert!(by_origin.needs.is_empty());
        assert_eq!(by_origin.decided_by, vec![true]);
    }

    /// Past the limit nothing is enumerated, and the judgement says which
    /// attributes it would have needed instead of answering.
    #[test]
    fn judge_declines_past_the_combination_limit() {
        let mut rules: Vec<AclRule> = Vec::new();
        for n in 1u16..=300 {
            let selector = SubjectSelector::Zid(zid(&n.to_le_bytes()));
            rules.push(deny_rule(selector, "admin/**"));
        }
        let usernames: Vec<AclUsername> = (1..=300).map(|n| user(&format!("user{n}"))).collect();
        rules.push(AclRule {
            usernames,
            ..deny_rule(SubjectSelector::Any, "admin/**")
        });
        let policy = AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules,
        });
        let judged = judge_put(&policy, &PartialSubject::UNKNOWN, "admin/cfg");
        assert!(!judged.exhaustive);
        assert_eq!(judged.permission, None);
        assert!(judged.decided_by.is_empty());
        assert_eq!(
            judged.needs,
            vec![SubjectAttribute::Zid, SubjectAttribute::Username]
        );
    }

    #[test]
    fn subject_attribute_names_are_the_partial_subject_fields() {
        assert_eq!(SubjectAttribute::Zid.as_str(), "zid");
        assert_eq!(SubjectAttribute::LinkProtocol.as_str(), "link_protocol");
        assert_eq!(SubjectAttribute::Interfaces.as_str(), "interfaces");
        assert_eq!(SubjectAttribute::Username.as_str(), "username");
        assert_eq!(
            SubjectAttribute::CertCommonName.as_str(),
            "cert_common_name"
        );
    }
}

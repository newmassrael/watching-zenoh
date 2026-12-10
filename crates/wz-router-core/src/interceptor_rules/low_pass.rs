// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The low-pass rule (`low_pass_filter`): a per-key cap on the size of a message, its payload
//! plus its attachment, as the document states it. What the rule selects (kinds, flows, keys and
//! the link it arrives on) is here; the interceptor that sizes a message against it is the
//! router core's (`interceptor::low_pass`).

use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::link::{InterceptorLink, LinkSubject};

use super::InterceptorFlow;

/// Which message KIND a low-pass rule sizes — the wz mirror of zenoh
/// `LowPassFilterMessage` (`zenoh-config/src/lib.rs:157-164`), the per-rule
/// `messages` selector. zenoh keeps one keyexpr tree per (subject, flow, kind),
/// so a rule listing only `Put` leaves a Del / Query / Reply on the same keyexpr
/// unlimited; wz mirrors that by matching the kind against the rule's set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LowPassMessage {
    /// A data Put — a `Push` (or a Request) carrying a `MsgPut` body.
    Put,
    /// A data Del — a `Push` (or a Request) carrying a `MsgDel` body.
    Delete,
    /// A query — a `Request` carrying a `Query` body.
    Query,
    /// A query reply — a `Response` carrying a `Reply` (Put or Del) or an `Err`
    /// body. zenoh maps all three onto the one `Reply` kind (`low_pass.rs:285`,
    /// `:302`, `:341`).
    Reply,
}

impl LowPassMessage {
    /// Every kind — what a "cap this keyexpr" deploy knob means, and what
    /// zenoh's required non-empty `messages` list would have to spell out to
    /// govern the whole message surface.
    pub const ALL: [LowPassMessage; 4] = [
        LowPassMessage::Put,
        LowPassMessage::Delete,
        LowPassMessage::Query,
        LowPassMessage::Reply,
    ];

    /// R2650 — upstream's wire spelling for this kind.
    ///
    /// These are `DataMessage`'s four, `#[serde(rename_all = "snake_case")]`
    /// (`commons/zenoh-config/src/lib.rs` @ `pub enum DataMessage`) — NOT
    /// `AclMessage`'s nine, which govern the access-control key instead.
    ///
    /// The match is exhaustive, which is the point: a new kind stops this
    /// COMPILING, so the vocabulary cannot grow without someone deciding what
    /// the document calls it.
    pub fn as_str(&self) -> &'static str {
        match self {
            LowPassMessage::Put => "put",
            LowPassMessage::Delete => "delete",
            LowPassMessage::Query => "query",
            LowPassMessage::Reply => "reply",
        }
    }

    /// The kind upstream spells `text`, or `None`.
    ///
    /// Derived by searching [`Self::ALL`] through [`Self::as_str`] rather than
    /// written as a reverse `match`, so there is ONE table and the inverse
    /// cannot disagree with it.
    pub fn from_upstream_str(text: &str) -> Option<LowPassMessage> {
        LowPassMessage::ALL
            .iter()
            .copied()
            .find(|m| m.as_str() == text)
    }
}

/// A low-pass rule — a message of a governed [`kind`](LowPassRule::messages),
/// on a governed [`flow`](LowPassRule::flows), whose keyexpr one of
/// [`key_exprs`](Self::key_exprs) INCLUDES (`rule ⊇ msg`, the same directional
/// matcher the ACL uses and zenoh's `nodes_including`), is dropped when its
/// payload PLUS attachment exceeds [`max_payload_size`](Self::max_payload_size)
/// bytes. zenoh's `LowPassFilterConf` (`zenoh-config/src/lib.rs:147-155`).
#[derive(Debug, Clone)]
pub struct LowPassRule {
    /// The rule keyexprs (literals or `*`/`**` patterns); a message keyexpr they
    /// INCLUDE is governed by this rule's size limit.
    pub key_exprs: Vec<String>,
    /// The maximum admitted message size in bytes (payload + attachment); a
    /// larger one is dropped. zenoh's `size_limit`.
    pub max_payload_size: usize,
    /// Which message kinds this rule sizes. zenoh's `messages` is a REQUIRED
    /// non-empty list, so there is no "all kinds" default to inherit — a rule
    /// governing everything spells out [`LowPassMessage::ALL`].
    pub messages: Vec<LowPassMessage>,
    /// Which flows this rule applies to. zenoh's `flows` is optional and
    /// defaults to BOTH (`low_pass.rs:83-85`); wz makes the resolved set
    /// explicit on the rule so the per-flow interceptor can filter on it.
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

impl LowPassRule {
    /// R311y453 — whether this rule's LINK subject axes admit `subject`. Both
    /// must pass; an axis left EMPTY does not narrow. Delegates to the same two
    /// [`LinkSubject`] matchers the ACL rule and the sibling interceptor use, so
    /// the three §5.16 filters cannot drift on the policy.
    pub fn governs_link(&self, subject: Option<&LinkSubject>) -> bool {
        LinkSubject::opt_matches_protocols(subject, &self.link_protocols)
            && LinkSubject::opt_matches_interfaces(subject, &self.interfaces)
    }
}

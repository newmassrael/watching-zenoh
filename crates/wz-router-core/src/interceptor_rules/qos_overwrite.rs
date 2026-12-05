// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The QoS overwrite rule (`qos/network`): which messages a rule selects (by kind, by the face
//! they are on, by key, by the QoS they carry and by the size of their payload) and the priority,
//! congestion control and express flag it sets on them, as the document states it. The
//! interceptor that reads a message against the rules, in the order they are written, is the
//! router core's (`interceptor::qos_overwrite`).
//!
//! # Where this deliberately differs
//!
//! **A priority increment is applied in both directions.** Upstream accepts `priority: <n>` with
//! `-7 <= n <= 7` and documents nothing about it; its code branches on `if 1 >= 0` where it
//! plainly means the sign of `n`, so a positive increment adds (saturating at `Background`) and a
//! negative one adds zero and changes nothing. Here a negative increment subtracts, clamped at
//! `Control`, which is the reading the range and the code's own else-branch give. A document that
//! states a negative increment therefore does something here and nothing on a stock node; the
//! alternative would be to port a branch that cannot be reached.

use alloc::string::String;
use alloc::vec::Vec;

use wz_routing_graph::Zid;
use wz_session_core::link::InterceptorLink;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::sample::QosLevel;

use super::InterceptorFlow;

/// Which message KIND a rule governs — zenoh `QosOverwriteMessage`
/// (`commons/zenoh-config/src/qos.rs` @ `pub enum QosOverwriteMessage`). Three, and not `DataMessage`'s four: a reply is not
/// a kind a rule can select.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QosOverwriteMessage {
    /// A Push carrying a Put.
    Put,
    /// A Push carrying a Delete.
    Delete,
    /// A Request.
    Query,
}

impl QosOverwriteMessage {
    /// Every kind a rule can govern.
    pub const ALL: [QosOverwriteMessage; 3] = [
        QosOverwriteMessage::Put,
        QosOverwriteMessage::Delete,
        QosOverwriteMessage::Query,
    ];

    /// Upstream's wire spelling (`#[serde(rename_all = "snake_case")]`).
    ///
    /// Exhaustive on purpose: a fourth kind stops this compiling instead of quietly acquiring no
    /// spelling.
    pub fn as_str(&self) -> &'static str {
        match self {
            QosOverwriteMessage::Put => "put",
            QosOverwriteMessage::Delete => "delete",
            QosOverwriteMessage::Query => "query",
        }
    }

    /// The kind upstream spells `text`, searched through [`Self::ALL`] and [`Self::as_str`] so
    /// there is one table and the inverse cannot disagree with it.
    pub fn from_upstream_str(text: &str) -> Option<QosOverwriteMessage> {
        QosOverwriteMessage::ALL
            .iter()
            .copied()
            .find(|m| m.as_str() == text)
    }
}

/// How a rule sets the priority — zenoh `PriorityUpdateConf`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriorityUpdate {
    /// Replace the priority with this one.
    Set(Priority),
    /// Move the priority by this many bands: positive toward `Background`, negative toward
    /// `Control`, clamped at both ends. See the module note on the direction.
    Shift(i8),
}

/// What a rule sets on the messages it selects — zenoh `QosOverwrites`. A field left `None`
/// leaves that part of the message's QoS as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QosOverwrites {
    /// The new priority, or the shift to apply to the one the message has.
    pub priority: Option<PriorityUpdate>,
    /// The new congestion control.
    pub congestion_control: Option<CongestionControl>,
    /// The new express flag.
    pub express: Option<bool>,
}

impl QosOverwrites {
    /// `qos` with this rule's settings applied.
    pub fn apply(&self, qos: QosLevel) -> QosLevel {
        let mut out = qos;
        if let Some(update) = self.priority {
            let priority = match update {
                PriorityUpdate::Set(priority) => priority,
                PriorityUpdate::Shift(by) => {
                    let band = i16::from(qos.priority().wire_byte()) + i16::from(by);
                    Priority::from_wire(band.clamp(0, 7) as u8)
                }
            };
            out = out.with_priority(priority);
        }
        if let Some(congestion) = self.congestion_control {
            out = out.with_congestion(congestion);
        }
        if let Some(express) = self.express {
            out = out.with_express(express);
        }
        out
    }
}

/// The QoS a message must already carry for a rule to select it — zenoh `QosFilter`. Every
/// field that is set must match; none set matches every message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QosFilter {
    /// The priority the message carries.
    pub priority: Option<Priority>,
    /// The congestion control the message carries.
    pub congestion_control: Option<CongestionControl>,
    /// The express flag the message carries.
    pub express: Option<bool>,
    /// The reliability of the frame the message rides: `true` for reliable.
    pub reliable: Option<bool>,
}

impl QosFilter {
    /// Whether a message carrying `qos` on a frame of the given reliability passes.
    pub fn matches(&self, qos: QosLevel, reliable: bool) -> bool {
        self.priority.is_none_or(|p| qos.priority() == p)
            && self
                .congestion_control
                .is_none_or(|c| qos.congestion() == c)
            && self.express.is_none_or(|e| qos.is_express() == e)
            && self.reliable.is_none_or(|r| reliable == r)
    }
}

/// An inclusive range of payload sizes whose bounds may each be left out — zenoh `ConfRange`
/// (`"a..b"`, `"a.."`, `"..b"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PayloadRange {
    /// The smallest size selected, or none.
    pub start: Option<u64>,
    /// The largest size selected, or none.
    pub end: Option<u64>,
}

impl PayloadRange {
    /// Whether a payload of `size` bytes is inside the range.
    pub fn contains(&self, size: u64) -> bool {
        self.start.is_none_or(|s| size >= s) && self.end.is_none_or(|e| size <= e)
    }
}

/// One `qos/network` item, as the interceptor holds it — zenoh `QosOverwriteItemConf` after the
/// document's spelling has become types.
#[derive(Debug, Clone)]
pub struct QosOverwriteRule {
    /// The peers the rule governs, by zid. EMPTY does not narrow (upstream's `None`; an empty
    /// list is refused by the reader).
    pub zids: Vec<Zid>,
    /// The NIC names the rule governs. EMPTY does not narrow.
    pub interfaces: Vec<String>,
    /// The link protocols the rule governs. EMPTY does not narrow.
    pub link_protocols: Vec<InterceptorLink>,
    /// The kinds of message the rule governs.
    pub messages: Vec<QosOverwriteMessage>,
    /// The keys the rule governs. EMPTY governs every key (upstream's `None`).
    pub key_exprs: Vec<String>,
    /// What the rule sets.
    pub overwrite: QosOverwrites,
    /// The flows the rule applies on. The document leaves it out to mean both, and the compile
    /// (`crate::policy_statement`, under `zenoh-config`) writes both here, so this is always
    /// explicit.
    pub flows: Vec<InterceptorFlow>,
    /// The QoS a message must carry to be selected.
    pub filter: QosFilter,
    /// The payload sizes selected, or all.
    pub payload_size: Option<PayloadRange>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_the_rule_leaves_out_keeps_what_the_message_had() {
        let only_priority = QosOverwrites {
            priority: Some(PriorityUpdate::Set(Priority::InteractiveHigh)),
            ..QosOverwrites::default()
        };
        let before = QosLevel::from_parts(Priority::DataLow, CongestionControl::Drop, false);
        let after = only_priority.apply(before);
        assert_eq!(after.priority(), Priority::InteractiveHigh);
        assert_eq!(after.congestion(), CongestionControl::Drop);
        assert!(!after.is_express());
    }

    #[test]
    fn a_priority_shift_moves_in_both_directions_and_clamps() {
        let at = |priority| QosLevel::from_parts(priority, CongestionControl::Drop, false);
        let shift = |by| QosOverwrites {
            priority: Some(PriorityUpdate::Shift(by)),
            ..QosOverwrites::default()
        };
        assert_eq!(
            shift(1).apply(at(Priority::Data)).priority(),
            Priority::DataLow
        );
        assert_eq!(
            shift(-2).apply(at(Priority::Data)).priority(),
            Priority::InteractiveLow
        );
        assert_eq!(
            shift(7).apply(at(Priority::DataLow)).priority(),
            Priority::Background
        );
        assert_eq!(
            shift(-7).apply(at(Priority::RealTime)).priority(),
            Priority::Control
        );
    }
}

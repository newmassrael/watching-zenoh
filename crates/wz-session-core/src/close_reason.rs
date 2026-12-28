// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311ed — session close-reason discriminator lifted from
//! `wz-runtime-tokio::session_glue`.
//!
//! Pure no_std + no_alloc value type (a byte-valued enum), so it sits on
//! the runtime-agnostic side alongside [`crate::reliability`] /
//! [`crate::qos`]: an MCU profile that drives the session FSM closes with
//! the same typed reason as the tokio AP profile. The wire encode
//! (`reason as u8` into the Close codec body) stays in `session_glue.rs`
//! next to the rest of the Close codec path; `session_glue.rs` keeps a
//! `pub use` re-export so the `crate::session_glue::CloseReason`
//! callsites (`SessionLinkActions::send_close_with_reason`, the Close
//! codec tests, and `wz-ap-demo::teardown`) resolve unchanged. A DP3
//! leaf out of session_glue.

/// Discrete close-reason discriminator, encoded as a single byte in the
/// Close codec body.
///
/// The discriminants ARE the wire values, and they are upstream's:
/// `commons/zenoh-protocol/src/transport/close.rs` @ `pub const UNRESPONSIVE`
/// declares `GENERIC` 0 through `CONNECTION_TO_SELF` 7, and zenoh-pico's
/// `_Z_CLOSE_*` agree on the six it defines (0 through 5; it has no
/// UNRESPONSIVE or CONNECTION_TO_SELF, and calls 3 `MAX_TRANSPORTS`). The enum
/// used to number only the four reasons the session FSM sets
/// (`set_close_reason_generic / invalid / expired / unresponsive`) 0 to 3, so
/// wz's `Invalid`, `Expired` and `Unresponsive` went out as the bytes upstream
/// names `UNSUPPORTED`, `INVALID` and `MAX_SESSIONS`: a stock zenohd logs the
/// reason it names, and wz to wz was symmetric, which is why no wz test saw
/// it. `scripts/lib/close_reason_gate.py` holds this table to the pinned
/// upstream source and to the vendored pico header.
///
/// The FSM action names are unchanged; only the numbers behind them moved. The
/// variants the FSM never sets are here because the table is the wire's, not
/// the FSM's: `MaxLinks` is what the multilink reject sends
/// (`crate::extmultilink::CLOSE_REASON_MAX_LINKS`), and the others are the
/// remainder of upstream's set, so a reader that names a received reason has
/// one table to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CloseReason {
    /// Default close (set via `session.close` transition).
    #[default]
    Generic = 0,
    /// The peer asked for something this node does not support.
    Unsupported = 1,
    /// Framing error / invalid parameters close.
    Invalid = 2,
    /// The acceptor already holds `max_sessions` sessions.
    MaxSessions = 3,
    /// The session already holds `max_links` links.
    MaxLinks = 4,
    /// Lease expired close.
    Expired = 5,
    /// TX congestion / peer unresponsive close.
    Unresponsive = 6,
    /// The dialled node is this node.
    ConnectionToSelf = 7,
}

impl CloseReason {
    /// Every reason, at its wire value.
    #[cfg(test)]
    const ALL: [CloseReason; 8] = [
        CloseReason::Generic,
        CloseReason::Unsupported,
        CloseReason::Invalid,
        CloseReason::MaxSessions,
        CloseReason::MaxLinks,
        CloseReason::Expired,
        CloseReason::Unresponsive,
        CloseReason::ConnectionToSelf,
    ];

    /// `reason` as one word that names none as well: `0` for none, the wire value and one for a
    /// reason. What a link keeps its staged reason in, so its holders write and read it with a
    /// store and a load and no lock (`crate::session_actions::LinkState::close_reason`).
    #[inline]
    pub const fn word_of(reason: Option<CloseReason>) -> u64 {
        match reason {
            None => 0,
            Some(CloseReason::Generic) => 1,
            Some(CloseReason::Unsupported) => 2,
            Some(CloseReason::Invalid) => 3,
            Some(CloseReason::MaxSessions) => 4,
            Some(CloseReason::MaxLinks) => 5,
            Some(CloseReason::Expired) => 6,
            Some(CloseReason::Unresponsive) => 7,
            Some(CloseReason::ConnectionToSelf) => 8,
        }
    }

    /// The reason a handshake was closed with, in the word a log names a refusal by
    /// (`crate::transport_refusal::Refusal::cause`).
    pub const fn as_str(self) -> &'static str {
        match self {
            CloseReason::Generic => "closed_generic",
            CloseReason::Unsupported => "closed_unsupported",
            CloseReason::Invalid => "closed_invalid",
            CloseReason::MaxSessions => "closed_max_sessions",
            CloseReason::MaxLinks => "closed_max_links",
            CloseReason::Expired => "closed_expired",
            CloseReason::Unresponsive => "closed_unresponsive",
            CloseReason::ConnectionToSelf => "closed_connection_to_self",
        }
    }

    /// The reason `word` names ([`Self::word_of`]): none for `0` and for a word no reason is.
    // A match, as `word_of` is: each reason's word is its wire value and one, so the reading is
    // the word less one, which needs no table of the reasons to read it through.
    #[inline]
    pub const fn of_word(word: u64) -> Option<CloseReason> {
        Some(match word {
            1 => CloseReason::Generic,
            2 => CloseReason::Unsupported,
            3 => CloseReason::Invalid,
            4 => CloseReason::MaxSessions,
            5 => CloseReason::MaxLinks,
            6 => CloseReason::Expired,
            7 => CloseReason::Unresponsive,
            8 => CloseReason::ConnectionToSelf,
            _ => return None,
        })
    }
}

/// The length of a Close with no extension: its header and its reason. The least a batch holds to
/// take one.
pub const CLOSE_BYTES: usize = 2;

/// Whether this build can tell a peer with a Close carrying [`CloseReason::Expired`] that it lets
/// go of a link it could still write to (`lease-expiry-close`, zenoh-pico's behaviour), or ends
/// every such link with nothing on the wire, as zenoh does. Which sessions owe that Close is their
/// `loss-close` policy's (`SessionInitParams::loss_tells_peer`). The session machine
/// reads the feature itself; this is the answer for a caller outside the crate, whose own
/// features do not say how this one was built.
pub const LEASE_EXPIRY_CLOSES: bool = cfg!(feature = "lease-expiry-close");

/// Whether every Close a session of this build writes names its link alone (`close-scope-link`,
/// zenoh's behaviour), or the Close of an established session's only link names the session, as
/// zenoh-pico's does. For a caller outside the crate, as [`LEASE_EXPIRY_CLOSES`] is.
pub const CLOSES_NAME_THE_LINK: bool = cfg!(feature = "close-scope-link");

#[cfg(test)]
mod tests {
    use super::CloseReason;

    /// The literal wire values, written out once so a renumbering is a
    /// visible edit here and not only in the enum. The comparison with the
    /// upstream source itself is `scripts/lib/close_reason_gate.py`; this
    /// pins the same eight numbers where `cargo test` can see them.
    #[test]
    fn the_discriminants_are_the_upstream_wire_values() {
        for (reason, wire) in [
            (CloseReason::Generic, 0u8),
            (CloseReason::Unsupported, 1),
            (CloseReason::Invalid, 2),
            (CloseReason::MaxSessions, 3),
            (CloseReason::MaxLinks, 4),
            (CloseReason::Expired, 5),
            (CloseReason::Unresponsive, 6),
            (CloseReason::ConnectionToSelf, 7),
        ] {
            assert_eq!(reason as u8, wire, "{reason:?}");
        }
        assert_eq!(CloseReason::default(), CloseReason::Generic);
    }

    /// Every reason and none come back from the word they are kept in, each word apart; a word no
    /// reason is names none. Turned red by a word of a reason that reads back as another, or by
    /// none and `Generic` sharing a word.
    #[test]
    fn a_reason_kept_in_a_word_reads_back_as_itself() {
        let mut words = std::collections::BTreeSet::new();
        assert_eq!(CloseReason::of_word(CloseReason::word_of(None)), None);
        assert!(words.insert(CloseReason::word_of(None)));
        for reason in CloseReason::ALL {
            let word = CloseReason::word_of(Some(reason));
            assert_eq!(CloseReason::of_word(word), Some(reason), "{reason:?}");
            assert!(words.insert(word), "{reason:?} shares a word");
        }
        assert_eq!(CloseReason::of_word(9), None, "past the last reason");
        assert_eq!(CloseReason::of_word(u64::MAX), None);
    }
}

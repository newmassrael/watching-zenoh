// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where zenoh and zenoh-pico 1.10.2 write the same act apart on the wire, and which of the two a
//! session writes: the dialect of the API it is opened through, which that API's open states and
//! no configuration moves, as it states [`crate::reply_acceptance::ReplyKeyDialect`]. Each
//! difference is read from here, so a preset's wire is chosen in one place.

use crate::query_mode::ConsolidationMode;

/// Each consolidation mode a Query names, with the byte zenoh writes for it and the byte zenoh-pico
/// writes for it: the one table of both numberings. zenoh numbers `Auto` 0 and the three modes 1
/// to 3 (`commons/zenoh-codec/src/zenoh/query.rs` @ `ConsolidationMode::Latest => 3,`);
/// zenoh-pico writes its API enum as it is (`vendor/zenoh-pico/src/protocol/codec/message.c` @
/// `_Z_RETURN_IF_ERR(_z_uint8_encode(wbf, msg->_consolidation));`), `NONE` 0 to `LATEST` 2
/// (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @ `Z_CONSOLIDATION_MODE_LATEST = 2,`).
/// Neither writes the field for a mode left to the default: zenoh's `Auto` and pico's `AUTO`,
/// which pico's get resolves before it writes (`ConsolidationMode::resolve_auto_on`).
const CONSOLIDATION_BYTES: [(ConsolidationMode, u8, u8); 3] = [
    (ConsolidationMode::None, 1, 0),
    (ConsolidationMode::Monotonic, 2, 1),
    (ConsolidationMode::Latest, 3, 2),
];

/// The wire a session writes where the two originals write the same act apart.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum WireDialect {
    /// zenoh's: the Rust API's and the zenoh-c ABI's.
    #[default]
    Zenoh = 0,
    /// zenoh-pico's: the pico ABI's.
    Pico,
}

impl WireDialect {
    /// The byte a Query's consolidation field carries for `mode`, in this dialect's column of the
    /// table of both numberings (`CONSOLIDATION_BYTES`).
    pub const fn consolidation_byte(self, mode: ConsolidationMode) -> u8 {
        let mut rest: &[(ConsolidationMode, u8, u8)] = &CONSOLIDATION_BYTES;
        while let [(named, zenoh, pico), tail @ ..] = rest {
            if *named as u8 == mode as u8 {
                return match self {
                    Self::Zenoh => *zenoh,
                    Self::Pico => *pico,
                };
            }
            rest = tail;
        }
        // Every mode has its row: the table names each of them.
        0
    }

    /// The mode a consolidation field of `byte` names in this dialect, read off the same table
    /// as [`Self::consolidation_byte`]. `None` for a byte the dialect names no mode by: zenoh's
    /// `Auto` (0) and every value past the table, which zenoh's decoder reads as `Auto`
    /// (`commons/zenoh-codec/src/zenoh/query.rs` @ `_ => ConsolidationMode::Auto,`), and in
    /// zenoh-pico's a value past `LATEST`, which its decoder keeps as a mode no consolidation
    /// branch names (`vendor/zenoh-pico/src/session/query.c` @
    /// `if ((pen_qry->_consolidation == Z_CONSOLIDATION_MODE_LATEST) ||`). The argument is the whole
    /// z64 the field carries.
    pub const fn consolidation_of(self, byte: u64) -> Option<ConsolidationMode> {
        let mut rest: &[(ConsolidationMode, u8, u8)] = &CONSOLIDATION_BYTES;
        while let [(named, zenoh, pico), tail @ ..] = rest {
            let written = match self {
                Self::Zenoh => *zenoh,
                Self::Pico => *pico,
            };
            if written as u64 == byte {
                return Some(*named);
            }
            rest = tail;
        }
        None
    }

    /// Whether the Final that ends a query's replies carries the query's QoS. zenoh's queryable
    /// writes the query's QoS into it (`zenoh/src/api/queryable.rs` @
    /// `ext_qos: self.qos.into(),`); zenoh-pico's writes its header and request id alone
    /// (`vendor/zenoh-pico/src/protocol/codec/network.c` @
    /// `z_result_t _z_response_final_encode(_z_wbuf_t *wbf, const _z_n_msg_response_final_t *msg) {`).
    pub const fn finals_carry_qos(self) -> bool {
        matches!(self, Self::Zenoh)
    }

    /// The QoS the Final of a query of `qos` is written with: the query's where the Final carries
    /// it ([`Self::finals_carry_qos`]), else the default, which the wire leaves out.
    #[cfg(feature = "storage-profile")]
    pub const fn final_qos(self, qos: crate::sample::QosLevel) -> crate::sample::QosLevel {
        if self.finals_carry_qos() {
            qos
        } else {
            crate::sample::QosLevel::DEFAULT
        }
    }

    /// The congestion control a query is asked with when its asker states none: `Block` in both,
    /// so on a link with no room the query, and the Final that ends it, which is sent at the
    /// query's QoS, wait and are not dropped. zenoh's get and querier start from
    /// `QoSType::REQUEST` (`zenoh/src/api/session.rs` @
    /// `let qos: QoS = request::ext::QoSType::REQUEST.into();`), whose congestion is
    /// `DEFAULT_REQUEST` (`commons/zenoh-protocol/src/core/mod.rs` @
    /// `pub const DEFAULT_REQUEST: Self = Self::Block;`). zenoh-pico's `z_get_options_default` and
    /// `z_querier_options_default` write its request default (`vendor/zenoh-pico/src/api/api.c` @
    /// `options->congestion_control = z_internal_congestion_control_default_request();`), which
    /// is BLOCK (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
    /// `static inline z_congestion_control_t z_internal_congestion_control_default_request(void) {`).
    /// A put's default is `Drop` in both, the wire's default QoS, which is why a default query
    /// carries the QoS extension where a default put does not.
    pub const fn request_congestion(self) -> crate::qos::CongestionControl {
        match self {
            Self::Zenoh | Self::Pico => crate::qos::CongestionControl::Block,
        }
    }

    /// The QoS a query is asked at when its asker states none: data priority, not express, and
    /// [`Self::request_congestion`]. zenoh's is `QoSType::REQUEST`
    /// (`commons/zenoh-protocol/src/network/mod.rs` @
    /// `Self::new(Priority::DEFAULT, CongestionControl::DEFAULT_REQUEST, false);`); zenoh-pico's
    /// `z_get_options_default` writes `Z_PRIORITY_DEFAULT` and no express beside it
    /// (`vendor/zenoh-pico/src/api/api.c` @ `options->priority = Z_PRIORITY_DEFAULT;`).
    #[cfg(feature = "storage-profile")]
    pub const fn request_qos(self) -> crate::sample::QosLevel {
        crate::sample::QosLevel::from_parts(
            crate::qos::Priority::DEFAULT,
            self.request_congestion(),
            false,
        )
    }

    /// Whether a Query's Request carries the target its asker states. zenoh's get writes it
    /// (`zenoh/src/api/session.rs` @ `ext_target: target,`). zenoh-pico's get keeps its target
    /// with the pending query and writes the default into every Request whatever its options
    /// state (`vendor/zenoh-pico/src/protocol/definitions/network.c` @
    /// `msg->_body._request._ext_target = Z_QUERY_TARGET_BEST_MATCHING;`), which its encoder
    /// leaves out (`vendor/zenoh-pico/src/protocol/definitions/network.c` @
    /// `.ext_target = msg->_ext_target != Z_QUERY_TARGET_BEST_MATCHING,`), so none of its
    /// Requests carries a target.
    pub const fn requests_carry_target(self) -> bool {
        matches!(self, Self::Zenoh)
    }

    /// Whether a session asks the peer of a link that comes up for what its liveliness
    /// subscribers hear, beside telling it its declarations; `client` says whether the session is
    /// a client. zenoh's node asks a new face again for every Interest it holds
    /// (`zenoh/src/net/routing/hat/peer/mod.rs` @
    /// `self.repropagate_interests(ctx.reborrow(), &other_hats);`). zenoh-pico sends a subscriber's
    /// Interest to the peers it has when the subscriber is declared, tells a peer that comes up
    /// later its declarations alone (`vendor/zenoh-pico/src/session/interest.c` @
    /// `z_result_t _z_interest_push_declarations_to_peer(_z_session_t *zn, void *peer) {`), and
    /// sends its Interests again only as a client's session reopens its one link
    /// (`vendor/zenoh-pico/src/net/session.c` @
    /// `_z_fut_fn_result_t _z_client_reopen_task_fn(void *ztc_arg, _z_executor_t *executor) {`).
    pub const fn asks_each_new_link(self, client: bool) -> bool {
        match self {
            Self::Zenoh => true,
            Self::Pico => client,
        }
    }

    /// Whether a session's close tells the peer of each of its links that it ends, with a Close.
    /// zenoh's tells each link (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `let msg: TransportMessage = Close {`). zenoh-pico's close writes nothing on its transport
    /// (`vendor/zenoh-pico/src/session/utils.c` @ `z_result_t _z_session_close(_z_session_t *zn) {`),
    /// its one unicast Close being a lease's expiry (`vendor/zenoh-pico/src/transport/unicast/lease.c`
    /// @ `_z_unicast_transport_close(ztu, _Z_CLOSE_EXPIRED);`), and its peer reads the end of the
    /// link alone, as the session is let go of (`vendor/zenoh-pico/src/transport/common/transport.c`
    /// @ `_z_link_free(&ztc->_link);`).
    pub const fn tells_peers_of_a_close(self) -> bool {
        matches!(self, Self::Zenoh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "storage-profile")]
    use crate::sample::QosLevel;

    /// Each dialect writes each mode in its own column and reads its own bytes back to the mode,
    /// and names no mode by a byte its column does not hold. The CONTROL is zenoh's column, which
    /// is the enum's own byte. Turned red by a column moved, a pico byte read in zenoh's
    /// numbering, or a byte outside a column read as a mode.
    #[test]
    fn each_dialect_reads_back_the_consolidation_byte_it_writes() {
        for (mode, zenoh, pico) in [
            (ConsolidationMode::None, 1u8, 0u8),
            (ConsolidationMode::Monotonic, 2, 1),
            (ConsolidationMode::Latest, 3, 2),
        ] {
            assert_eq!(
                mode.wire_byte(),
                zenoh,
                "CONTROL: the enum's byte is zenoh's"
            );
            assert_eq!(WireDialect::Zenoh.consolidation_byte(mode), zenoh);
            assert_eq!(WireDialect::Pico.consolidation_byte(mode), pico);
            assert_eq!(
                WireDialect::Zenoh.consolidation_of(u64::from(zenoh)),
                Some(mode)
            );
            assert_eq!(
                WireDialect::Pico.consolidation_of(u64::from(pico)),
                Some(mode)
            );
        }
        assert_eq!(WireDialect::Zenoh.consolidation_of(0), None, "zenoh's Auto");
        assert_eq!(
            WireDialect::Zenoh.consolidation_of(4),
            None,
            "past zenoh's Latest"
        );
        assert_eq!(
            WireDialect::Pico.consolidation_of(3),
            None,
            "past pico's LATEST"
        );
        assert_eq!(
            WireDialect::Pico.consolidation_of(0x80),
            None,
            "a z64 of two bytes"
        );
    }

    /// zenoh's Final carries its query's QoS and zenoh-pico's the default, which the wire leaves
    /// out. The CONTROL is a query of a QoS that is not the default. Turned red by a pico Final
    /// that keeps its query's QoS, or a zenoh one that drops it.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn only_zenohs_final_carries_its_querys_qos() {
        let block = QosLevel::from_parts(
            crate::qos::Priority::Data,
            crate::qos::CongestionControl::Block,
            false,
        );
        assert_ne!(
            block,
            QosLevel::DEFAULT,
            "CONTROL: a QoS of the query's own"
        );
        assert_eq!(WireDialect::Zenoh.final_qos(block), block);
        assert_eq!(WireDialect::Pico.final_qos(block), QosLevel::DEFAULT);
        assert_eq!(WireDialect::default(), WireDialect::Zenoh);
    }

    /// A query asked with no QoS stated blocks in both dialects, at data priority and not express,
    /// so its Request carries the QoS extension. The CONTROL is the wire's default QoS, a put's,
    /// which drops. Turned red by a dialect whose request default drops, or one whose default is
    /// the wire's and so leaves the extension off.
    #[test]
    fn a_query_asked_with_no_qos_stated_blocks_in_both_dialects() {
        for dialect in [WireDialect::Zenoh, WireDialect::Pico] {
            assert_eq!(
                dialect.request_congestion(),
                crate::qos::CongestionControl::Block,
                "{dialect:?}"
            );
        }
        #[cfg(feature = "storage-profile")]
        {
            assert_eq!(
                QosLevel::DEFAULT.congestion(),
                crate::qos::CongestionControl::Drop,
                "CONTROL: the wire's default drops"
            );
            for dialect in [WireDialect::Zenoh, WireDialect::Pico] {
                let qos = dialect.request_qos();
                assert_eq!(
                    qos.congestion(),
                    dialect.request_congestion(),
                    "{dialect:?}"
                );
                assert_eq!(qos.priority(), crate::qos::Priority::Data, "{dialect:?}");
                assert!(!qos.is_express(), "{dialect:?}");
                assert_ne!(
                    qos,
                    QosLevel::DEFAULT,
                    "{dialect:?}: the Request carries it"
                );
            }
        }
    }

    /// A close tells the peers of the session's links in zenoh's dialect alone. The CONTROL is
    /// zenoh's. Turned red by the two answers swapped, or one dialect's answer given for both.
    #[test]
    fn only_zenohs_close_tells_the_peers_of_its_links() {
        assert!(
            WireDialect::Zenoh.tells_peers_of_a_close(),
            "CONTROL: zenoh's tells"
        );
        assert!(!WireDialect::Pico.tells_peers_of_a_close());
    }

    /// A Request carries its target in zenoh's dialect alone. The CONTROL is zenoh's. Turned red
    /// by a pico Request that carries one, or a zenoh one that does not.
    #[test]
    fn only_zenohs_request_carries_its_target() {
        assert!(
            WireDialect::Zenoh.requests_carry_target(),
            "CONTROL: zenoh's carries"
        );
        assert!(!WireDialect::Pico.requests_carry_target());
    }

    /// zenoh asks every new link again for what its liveliness subscribers hear, and zenoh-pico
    /// only as a client, whose reopen sends its Interests again. Turned red by a pico peer that
    /// asks a new link, or a pico client or a zenoh node that does not.
    #[test]
    fn only_a_pico_peer_asks_a_new_link_nothing() {
        assert!(WireDialect::Zenoh.asks_each_new_link(false));
        assert!(WireDialect::Zenoh.asks_each_new_link(true));
        assert!(!WireDialect::Pico.asks_each_new_link(false));
        assert!(WireDialect::Pico.asks_each_new_link(true));
    }
}

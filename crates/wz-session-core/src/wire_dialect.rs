// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where zenoh and zenoh-pico 1.10.2 write the same act apart on the wire, and which of the two a
//! session writes: the dialect of the API it is opened through, which that API's open states and
//! no configuration moves, as it states [`crate::reply_acceptance::ReplyKeyDialect`]. Each
//! difference is read from here, so a preset's wire is chosen in one place.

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

    /// Whether the time an open of an endpoint is given counts from its dial, the handshake having
    /// what the dial left of it. zenoh bounds the link and its handshake by the one timeout
    /// (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `tokio::time::timeout(self.config.unicast.open_timeout, async {`); zenoh-pico counts its
    /// timeout from the link, which its handshake begins on
    /// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
    /// `z_clock_advance_ms(&recv_deadline, Z_TRANSPORT_CONNECT_TIMEOUT);`).
    pub const fn open_counts_from_the_dial(self) -> bool {
        matches!(self, Self::Zenoh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "storage-profile")]
    use crate::sample::QosLevel;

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

    /// zenoh's open counts its time from the dial and zenoh-pico's from the link. Turned red by
    /// the two answers swapped, or one dialect's answer given for both.
    #[test]
    fn only_zenohs_open_counts_its_time_from_the_dial() {
        assert!(WireDialect::Zenoh.open_counts_from_the_dial());
        assert!(!WireDialect::Pico.open_counts_from_the_dial());
    }
}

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
}

#[cfg(all(test, feature = "storage-profile"))]
mod tests {
    use super::*;
    use crate::sample::QosLevel;

    /// zenoh's Final carries its query's QoS and zenoh-pico's the default, which the wire leaves
    /// out. The CONTROL is a query of a QoS that is not the default. Turned red by a pico Final
    /// that keeps its query's QoS, or a zenoh one that drops it.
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
}

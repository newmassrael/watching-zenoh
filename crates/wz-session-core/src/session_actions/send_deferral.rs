// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session queues of a send its owner's deferral defers ([`crate::send_deferral`]): the
//! message's encoded body and what the dispatch is told about it.

#[cfg(wz_data_send)]
use alloc::vec::Vec;

/// One send that was deferred: the message's body as the dispatch encodes it, and what the
/// dispatch is told about it, as a block-first job carries them ([`super::BlockFirstJob`]).
#[cfg(wz_data_send)]
pub(super) struct DeferredSend {
    pub(super) conduit: super::Conduit,
    pub(super) qos: crate::sample::QosLevel,
    pub(super) count: crate::transport_tx::TxCount,
    pub(super) body: Vec<u8>,
}

#[cfg(wz_data_send)]
impl DeferredSend {
    /// The message its dispatch is handed, `body` what writes the encoded body anew.
    pub(super) fn message<'b>(
        &self,
        body: crate::tx_buf::WireWriter<'b>,
    ) -> crate::transport_tx::OutboundMessage<'b> {
        crate::transport_tx::OutboundMessage {
            outbound: crate::transport_tx::Outbound {
                conduit: self.conduit,
                qos: self.qos,
                size: self.body.len(),
            },
            count: self.count,
            told: crate::transport_tx::LossAnswer::Untold,
            #[cfg(feature = "routing-namespace")]
            under_namespace: false,
            body,
        }
    }
}

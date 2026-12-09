// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a link's handshake offers beyond the session's configuration, and what it settled with
//! its peer, each as one value.
//!
//! [`HandshakeOffer`] is the writing half: the levels an InitSyn announces in place of the
//! session's own, which a test that measures a negotiation against a foreign peer needs to move on
//! wz's side of the wire. Upstream moves the same request-id resolution through its transport
//! manager's builder (`io/zenoh-transport/src/manager.rs` @
//! `pub fn resolution(mut self, resolution: Resolution) -> Self {`), which no configuration key
//! reaches; its patch level has no such door. The default offer states nothing, and a link
//! handed it sends the bytes it sends without one.
//!
//! [`NegotiatedAxes`] is the reading half: the axes the handshake settled, copied off the link's
//! actions once, when the handshake completed, so a reader of a session it did not establish holds
//! a value and no lend of the link.

use crate::extpatch::{CURRENT_PATCH, NO_PATCH};
use crate::policy::SnResolution;

/// The highest request-id resolution an InitSyn body can carry: the field is two bits of the
/// packed `sn_res` byte (`crate::peer_init_caps`).
const REQ_ID_RES_MAX: u8 = 0x03;

/// What a link's InitSyn announces in place of what the session states for it: each `None` keeps
/// the session's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandshakeOffer {
    patch: Option<u8>,
    req_id_res: Option<u8>,
}

/// Why a [`HandshakeOffer`] refused a level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandshakeOfferRefused {
    /// A patch level above [`CURRENT_PATCH`]: an announcement of behaviour this build does not
    /// have, which a peer would take at its word.
    PatchAboveCurrent(u8),
    /// A request-id resolution the InitSyn body's two bits cannot carry.
    ReqIdResOutOfRange(u8),
}

impl core::fmt::Display for HandshakeOfferRefused {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::PatchAboveCurrent(level) => write!(
                f,
                "patch level {level} is above the {CURRENT_PATCH} this build implements"
            ),
            Self::ReqIdResOutOfRange(code) => write!(
                f,
                "request-id resolution {code} is not a two-bit code (0..={REQ_ID_RES_MAX})"
            ),
        }
    }
}

impl HandshakeOffer {
    /// The offer that states nothing.
    pub const fn new() -> Self {
        Self {
            patch: None,
            req_id_res: None,
        }
    }

    /// This offer, announcing the protocol patch level `level` on the InitSyn of a link the
    /// session dials. Lowering it is what moves the level a peer answers with, which takes the
    /// lower of the two (`crate::extpatch::negotiate_patch`); a level above
    /// [`CURRENT_PATCH`] is refused.
    pub const fn with_patch(self, level: u8) -> Result<Self, HandshakeOfferRefused> {
        if level > CURRENT_PATCH {
            return Err(HandshakeOfferRefused::PatchAboveCurrent(level));
        }
        Ok(Self {
            patch: Some(level),
            ..self
        })
    }

    /// This offer, announcing the request-id resolution `code` (a `Bits` wire code) in the
    /// InitSyn body of every link of the session, and capping the InitAck of a link it takes at
    /// it. A code above two bits is refused.
    pub const fn with_req_id_res(self, code: u8) -> Result<Self, HandshakeOfferRefused> {
        if code > REQ_ID_RES_MAX {
            return Err(HandshakeOfferRefused::ReqIdResOutOfRange(code));
        }
        Ok(Self {
            req_id_res: Some(code),
            ..self
        })
    }

    /// The patch level a dialled link's InitSyn announces, `None` for the session's own.
    pub const fn patch(&self) -> Option<u8> {
        self.patch
    }

    /// The request-id resolution the links' Init bodies carry, `None` for the session's own.
    pub const fn req_id_res(&self) -> Option<u8> {
        self.req_id_res
    }
}

/// The size parameters a handshake settled: the lower of each side's announcement, as the
/// InitAck carries them (`SessionLinkActions::init_ack_params`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitSizes {
    /// The frame sequence-number resolution.
    pub seq_num_res: SnResolution,
    /// The request-id resolution, as its two-bit wire code.
    pub req_id_res: u8,
    /// The batch size.
    pub batch_size: u16,
}

/// The axes a link's handshake settled with its peer. Each reader is named as the link's own
/// reader of the same axis (`SessionLinkActions`), so a value read here and one read off a live
/// link answer the same question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NegotiatedAxes {
    sizes: InitSizes,
    sn_mask: crate::sn::Sn,
    batch_mtu: usize,
    patch: Option<u8>,
    qos: bool,
}

impl NegotiatedAxes {
    /// The axes `sizes`, the ring `sn_mask` the session mints on, the budget `batch_mtu` its
    /// reliable frames are cut to, the patch level `patch` (`None` when no Init was admitted) and
    /// whether QoS was negotiated (`qos`).
    pub const fn new(
        sizes: InitSizes,
        sn_mask: crate::sn::Sn,
        batch_mtu: usize,
        patch: Option<u8>,
        qos: bool,
    ) -> Self {
        Self {
            sizes,
            sn_mask,
            batch_mtu,
            patch,
            qos,
        }
    }

    /// The axes `actions` hold, read once its handshake completed.
    #[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
    pub fn of<R: crate::link::SessionRuntime, T: wz_runtime_core::TimeSource>(
        actions: &crate::session_actions::SessionLinkActions<R, T>,
    ) -> Self {
        let params = actions.init_ack_params();
        Self {
            sizes: InitSizes {
                seq_num_res: params.seq_num_res,
                req_id_res: params.req_id_res,
                batch_size: params.batch_size,
            },
            sn_mask: actions.negotiated_sn_mask(),
            batch_mtu: actions.negotiated_batch_mtu(),
            patch: actions
                .patch_was_negotiated()
                .then(|| actions.negotiated_patch()),
            qos: actions.negotiated_qos(),
        }
    }

    /// The size parameters the handshake settled.
    pub const fn init_ack_params(&self) -> InitSizes {
        self.sizes
    }

    /// The ring the session's frame sequence numbers are minted and judged on.
    pub const fn negotiated_sn_mask(&self) -> crate::sn::Sn {
        self.sn_mask
    }

    /// The budget the session's reliable frames are cut to: the smaller of the two batches the
    /// handshake stated, and of the link's own bound.
    pub const fn negotiated_batch_mtu(&self) -> usize {
        self.batch_mtu
    }

    /// The negotiated patch level, [`NO_PATCH`] when no Init was admitted.
    pub const fn negotiated_patch(&self) -> u8 {
        match self.patch {
            Some(level) => level,
            None => NO_PATCH,
        }
    }

    /// Whether a patch level was negotiated at all, which [`Self::negotiated_patch`] cannot tell
    /// from a peer that announced none.
    pub const fn patch_was_negotiated(&self) -> bool {
        self.patch.is_some()
    }

    /// Whether both sides offered QoS.
    pub const fn is_qos(&self) -> bool {
        self.qos
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default offer states nothing, so a link handed it keeps the session's own levels.
    /// Turned red by a default that carries wz's own levels as stated ones.
    #[test]
    fn the_default_offer_states_nothing() {
        let offer = HandshakeOffer::default();
        assert_eq!(offer, HandshakeOffer::new());
        assert_eq!(offer.patch(), None);
        assert_eq!(offer.req_id_res(), None);
    }

    /// A level at or below the current one is kept, one above it refused, and a refusal leaves
    /// nothing stated. Turned red by a bound read as `>=`, which refuses the current level.
    #[test]
    fn an_offer_keeps_a_patch_level_up_to_the_current_one() {
        let lowered = HandshakeOffer::new()
            .with_patch(NO_PATCH)
            .expect("no patch");
        assert_eq!(lowered.patch(), Some(NO_PATCH));
        let current = HandshakeOffer::new()
            .with_patch(CURRENT_PATCH)
            .expect("the current level");
        assert_eq!(current.patch(), Some(CURRENT_PATCH));
        assert_eq!(
            HandshakeOffer::new().with_patch(CURRENT_PATCH + 1),
            Err(HandshakeOfferRefused::PatchAboveCurrent(CURRENT_PATCH + 1))
        );
        assert_eq!(current.req_id_res(), None, "the other level is untouched");
    }

    /// Every two-bit code is kept and the next refused. Turned red by a bound of the codes the
    /// session itself uses, which refuses the 64-bit code a test announces above a peer's.
    #[test]
    fn an_offer_keeps_every_two_bit_request_id_resolution() {
        for code in 0..=REQ_ID_RES_MAX {
            let offer = HandshakeOffer::new()
                .with_req_id_res(code)
                .expect("a two-bit code");
            assert_eq!(offer.req_id_res(), Some(code));
            assert_eq!(offer.patch(), None, "the other level is untouched");
        }
        assert_eq!(
            HandshakeOffer::new().with_req_id_res(REQ_ID_RES_MAX + 1),
            Err(HandshakeOfferRefused::ReqIdResOutOfRange(
                REQ_ID_RES_MAX + 1
            ))
        );
    }

    /// A value made of no admitted Init reads its patch level as none and says it negotiated
    /// none; one made of an admitted level reads it. Turned red by a reader that folds the two.
    #[test]
    fn the_axes_tell_a_negotiated_patch_from_none() {
        let sizes = InitSizes {
            seq_num_res: SnResolution::Bits16,
            req_id_res: 1,
            batch_size: 512,
        };
        let mask = crate::sn::mask_from_res(1);
        let none = NegotiatedAxes::new(sizes, mask, 512, None, false);
        assert_eq!(none.negotiated_patch(), NO_PATCH);
        assert!(!none.patch_was_negotiated());
        let zero = NegotiatedAxes::new(sizes, mask, 480, Some(NO_PATCH), true);
        assert_eq!(zero.negotiated_patch(), NO_PATCH);
        assert!(zero.patch_was_negotiated());
        assert!(zero.is_qos());
        assert_eq!(zero.init_ack_params(), sizes);
        assert_eq!(zero.negotiated_sn_mask(), mask);
        assert_eq!(zero.negotiated_batch_mtu(), 480);
        assert_eq!(none.negotiated_batch_mtu(), 512);
    }
}

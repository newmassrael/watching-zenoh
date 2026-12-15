// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y435 — the handshake-negotiated capability SET as one value, with the
//! qos/lowlatency exclusivity made unrepresentable.
//!
//! ## Why this type exists
//!
//! zenoh models the negotiable transport surface as independent booleans spread
//! over two structs — `TransportConfigUnicast::{is_qos, shm, is_lowlatency}` and
//! `TransportLinkUnicastConfig::batch.is_compression`, all four landing
//! independently when an open completes
//! (`io/zenoh-transport/src/unicast/establishment/open.rs` @
//! `is_qos: state.transport.ext_qos.is_qos(),`, and its `shm`, `is_lowlatency` and
//! `is_compression` beside it). Three of the four genuinely compose. The fourth pair
//! does not: the manager bails when both are set
//! (`io/zenoh-transport/src/unicast/manager.rs` @
//! `bail!("'qos' and 'lowlatency' options are incompatible");`), and upstream has a
//! dedicated test for that failure (`io/zenoh-transport/tests/unicast_transport.rs` @
//! `fn transport_unicast_qos_and_lowlatency_failure() {`).
//!
//! So upstream the constraint is real but only enforced at RUNTIME, at manager
//! build, as a string error. zenoh-pico is narrower still: it negotiates no
//! `ext_qos` on unicast at all, so the pair cannot arise there for lack of one
//! half rather than by design.
//!
//! wz enforces the same constraint one layer earlier and one degree harder: the
//! exclusive pair is ONE field with three states, so the both-on configuration
//! cannot be constructed — there is no value of [`TransportMode`] that means
//! "qos and lowlatency". A misconfiguration zenoh discovers by running, wz
//! rejects by not compiling. That is the wz superset direction (a stricter
//! encoding of the SAME upstream rule), not a behavioural divergence: for every
//! configuration zenoh accepts, [`SessionOffer`] has exactly one representation.
//!
//! ## Why the orthogonal capabilities stay booleans
//!
//! `compression` and `shm` are NOT part of the exclusive choice, because
//! upstream composes them freely and its own test matrix proves it — the lean
//! transport maps SHM on both directions
//! (`unicast/lowlatency/tx.rs:31-36`, `unicast/lowlatency/rx.rs:37-45`) and
//! zenoh's SHM suite runs the lowlatency arm explicitly
//! (`io/zenoh-transport/tests/unicast_shm.rs:170`). Folding them into the enum
//! would forbid compositions zenoh supports, which is the opposite failure from
//! the one this module fixes. R311y435's audit read all four pairs against the
//! upstream composed data path; only qos x lowlatency diverged.
//!
//! ## What this replaces
//!
//! The granular `SessionLinkActions::set_qos_offer` /
//! `set_lowlatency_offer` setters remain (signature stability), and they keep
//! their refuse-the-second-offer guards for callers that stage one capability at
//! a time. But those guards are ORDER-DEPENDENT — first-staged wins — where
//! zenoh's check is symmetric and total. Routing every deploy-facing open
//! through [`SessionOffer`] means no production path can observe that order
//! dependence, because no production path can express the both-on input.

/// The EXCLUSIVE transport-mode choice for one session.
///
/// Exactly one of the three states holds at a time, which is what makes the
/// zenoh `manager.rs:264` conflict unrepresentable rather than merely rejected.
/// [`Universal`](Self::Universal) is the default and is byte-identical on the
/// wire to a session that never heard of either capability: it offers neither
/// establishment ext.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TransportMode {
    /// Neither ext offered — zenoh's default unicast transport, one conduit,
    /// Frame(sn)-wrapped data. The only mode every wz build can provide.
    #[default]
    Universal,
    /// Offer `ext_qos` (unit ext 0x1) — per-(priority, reliability) SN conduits
    /// and a Frame `ext_qos` on non-DEFAULT traffic. zenoh
    /// `TransportConfigUnicast::is_qos` (`open.rs:681`). Needs `transport-qos`.
    Qos,
    /// Offer `Z_EXT_LOWLATENCY` (unit ext 0x5) — the lean data path with no
    /// Frame envelope, no SN, no fragmentation and no batching. zenoh
    /// `TransportConfigUnicast::is_lowlatency` (`open.rs:689`). Needs
    /// `transport-lowlatency`.
    LowLatency,
}

impl TransportMode {
    /// The cargo feature this mode needs, or `None` for
    /// [`Universal`](Self::Universal) which every build provides.
    #[must_use]
    pub const fn required_feature(self) -> Option<&'static str> {
        match self {
            Self::Universal => None,
            Self::Qos => Some("transport-qos"),
            Self::LowLatency => Some("transport-lowlatency"),
        }
    }
}

/// A requested capability whose cargo feature this build does not carry.
///
/// Returned rather than silently dropped, and it covers the ORTHOGONAL
/// capabilities as well as the mode. Dropping either kind would be the same
/// defect: a caller that asked for the lean path, or for compression, and got a
/// session without it has shipped a wire form it did not configure and will find
/// out by packet capture. zenoh has no equivalent error because its capabilities
/// are always compiled in — this is the honest half of wz's compile-time feature
/// elision, which is what buys the slim MCU builds zenoh cannot produce.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnsupportedCapability {
    /// What was asked for, e.g. `"TransportMode::Qos"` or `"compression"`.
    pub capability: &'static str,
    /// The cargo feature that would provide it, e.g. `"transport-qos"`.
    pub feature: &'static str,
}

impl core::fmt::Display for UnsupportedCapability {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{} needs the `{}` cargo feature, which this build does not carry",
            self.capability, self.feature
        )
    }
}

/// The complete set of capabilities one session OFFERS at the handshake.
///
/// Scope is deliberately the handshake-negotiated surface only. Namespace, auth
/// dispatch and multilink are excluded because they are not negotiated the same
/// way: namespace is a unilateral local decorator on the post-Established data
/// plane, auth is a dispatch install, multilink carries its own 0x4 ext chain.
/// Mixing them in would make this type a grab bag rather than the SSOT for
/// "which capability exts does the InitSyn carry".
///
/// Construct with [`Self::universal`] and the `with_*` builders; every
/// combination that type-checks is one zenoh also accepts.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SessionOffer {
    /// The exclusive mode. See [`TransportMode`].
    pub mode: TransportMode,
    /// Offer `Z_EXT_COMPRESSION` (unit ext 0x6). Composes with every mode: on
    /// [`TransportMode::LowLatency`] the ext is still negotiated but the lz4
    /// wrap is suppressed, because upstream's lean tx never touches `WBatch`
    /// (`unicast/lowlatency/link.rs:33-73`) — R311y434.
    pub compression: bool,
    /// Offer the SHM establishment ext (0x2). Composes with every mode:
    /// upstream maps SHM on the lean path in both directions
    /// (`unicast/lowlatency/tx.rs:33`, `rx.rs:40`).
    pub shm: bool,
    /// R3065 -- the shared-memory protocols this session's READER can resolve, which its auth
    /// segment lists for a peer's sender to read. Meaningful only with [`Self::shm`]. The default
    /// is POSIX alone, which is what every session listed before the list was the reader's.
    #[cfg(feature = "session-extshm")]
    pub shm_protocols: crate::extshm::ShmProtocolList,
    /// session-extqos (R311y506) — the link's QoS METADATA (priority band +
    /// reliability class), zenoh's endpoint `prio=` / `rel=` metadata read into
    /// `State::QoS { .. }` at `StateOpen::new` / `StateAccept::new`.
    ///
    /// `None` (the default) keeps the presence-only UNIT `QoS` ext on the wire;
    /// `Some` switches the emit to the z64 `QoSLink` form and arms the
    /// directional containment. It is a REFINEMENT of
    /// [`TransportMode::Qos`], not an alternative to it: the ext is emitted only
    /// on a session that also offers QoS, exactly as zenoh reaches the metadata
    /// only inside the `is_qos` arm of `State::new`.
    #[cfg(feature = "session-extqos")]
    pub qos_link: Option<crate::extqos::QosLinkState>,
    /// The region this node names itself (`region_name`), which every session it opens or accepts
    /// announces in the `RegionName` extension of its Init (upstream's `RegionNameFsm` takes the
    /// transport manager's name for each handshake). `None` announces no region, and the peer
    /// assigns one. The open puts it in the parameters the session is made with
    /// (`SessionInitParams::region`),
    /// since a session's region does not change once it is made.
    pub region: Option<OfferedRegion>,
}

/// A [`RegionName`](crate::extregion::RegionName) held inline, so that the offer, which every
/// layer of the open passes by value, stays `Copy`. The name is at most
/// [`MAX_REGION_NAME_LEN`](crate::extregion::MAX_REGION_NAME_LEN) bytes, which is what makes the
/// array exact.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OfferedRegion {
    len: u8,
    bytes: [u8; crate::extregion::MAX_REGION_NAME_LEN],
}

impl OfferedRegion {
    /// The offer of `name`.
    #[must_use]
    pub fn of(name: &crate::extregion::RegionName) -> Self {
        let text = name.as_str().as_bytes();
        let mut bytes = [0u8; crate::extregion::MAX_REGION_NAME_LEN];
        for (into, byte) in bytes.iter_mut().zip(text) {
            *into = *byte;
        }
        // `RegionName` holds at most `MAX_REGION_NAME_LEN` (32) bytes, so the length fits a byte.
        Self {
            len: text.len() as u8,
            bytes,
        }
    }

    /// The name offered. `None` only for a value that was not made by [`Self::of`].
    #[must_use]
    pub fn name(&self) -> Option<crate::extregion::RegionName> {
        let text = core::str::from_utf8(self.bytes.get(..usize::from(self.len))?).ok()?;
        crate::extregion::RegionName::new(text).ok()
    }
}

impl SessionOffer {
    /// The zero offer: universal transport, no capability ext. Byte-identical
    /// on the wire to a pre-capability wz session.
    #[must_use]
    pub const fn universal() -> Self {
        Self {
            mode: TransportMode::Universal,
            compression: false,
            shm: false,
            #[cfg(feature = "session-extshm")]
            shm_protocols: crate::extshm::ShmProtocolList::POSIX_ONLY,
            #[cfg(feature = "session-extqos")]
            qos_link: None,
            region: None,
        }
    }

    /// Announce `name` as the region of every session this offer is applied to.
    #[must_use]
    pub fn with_region(mut self, name: &crate::extregion::RegionName) -> Self {
        self.region = Some(OfferedRegion::of(name));
        self
    }

    /// Select the exclusive transport mode. Replacing rather than accumulating
    /// is the point: this is the call that cannot express the zenoh
    /// `manager.rs:264` conflict.
    #[must_use]
    pub const fn with_mode(mut self, mode: TransportMode) -> Self {
        self.mode = mode;
        self
    }

    /// R2774 — the STAGING form of `with_mode`, for the granular
    /// `set_qos_offer` / `set_lowlatency_offer` setters: it refuses to
    /// displace the other exclusive mode, where `with_mode` replaces it.
    ///
    /// The two serve different callers. `with_mode` is one selection, so the
    /// last word is the caller's intent. The setters stage one capability at
    /// a time and their contract since R311y216 is first-staged wins, which
    /// they used to enforce by reading the NEGOTIATED slot — a value that
    /// stops meaning "what was offered" as soon as a link has negotiated.
    ///
    /// Returns whether the request was applied. Withdrawing a mode that is
    /// not the one selected changes nothing and is not a refusal.
    #[cfg(any(feature = "transport-qos", feature = "transport-lowlatency"))]
    pub(crate) fn stage_mode(&mut self, mode: TransportMode, offered: bool) -> bool {
        if offered {
            if self.mode != TransportMode::Universal && self.mode != mode {
                return false;
            }
            self.mode = mode;
        } else if self.mode == mode {
            self.mode = TransportMode::Universal;
        }
        true
    }

    /// Offer the lz4 batch compression ext.
    #[must_use]
    pub const fn with_compression(mut self, compression: bool) -> Self {
        self.compression = compression;
        self
    }

    /// Offer the SHM establishment ext.
    #[must_use]
    pub const fn with_shm(mut self, shm: bool) -> Self {
        self.shm = shm;
        self
    }

    /// R3065 -- list `protocols` as the ones this session's reader can resolve, in place of the
    /// default POSIX alone. See [`Self::shm_protocols`].
    #[cfg(feature = "session-extshm")]
    #[must_use]
    pub const fn with_shm_protocols(mut self, protocols: crate::extshm::ShmProtocolList) -> Self {
        self.shm_protocols = protocols;
        self
    }

    /// session-extqos — declare this link's QoS priority band / reliability
    /// class, switching the QoS ext from the presence-only UNIT form to the z64
    /// `QoSLink`. Pair it with [`TransportMode::Qos`]: the metadata refines a
    /// QoS transport rather than creating one.
    #[cfg(feature = "session-extqos")]
    #[must_use]
    pub const fn with_qos_link(mut self, qos_link: crate::extqos::QosLinkState) -> Self {
        self.qos_link = Some(qos_link);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_offer_is_the_zero_offer() {
        assert_eq!(SessionOffer::default(), SessionOffer::universal());
        assert_eq!(TransportMode::default(), TransportMode::Universal);
    }

    /// R3065 -- a protocol list keeps each id once, in the order given, and refuses what the
    /// segment has no slot for. Two lists are equal when they name the same ids: the slots past
    /// the length are not part of the value.
    #[cfg(feature = "session-extshm")]
    #[test]
    fn a_protocol_list_keeps_each_id_once_in_order_and_refuses_what_does_not_fit() {
        use crate::extshm::{ShmProtocolList, TooManyShmProtocols, SHM_PROTOCOL_SLOTS};

        let list = ShmProtocolList::new(&[100500, 0, 100500, 7]).expect("fits");
        assert_eq!(
            list.as_slice(),
            [100500, 0, 7],
            "a repeated id is kept once"
        );
        assert_eq!(
            ShmProtocolList::new(&[0]).unwrap(),
            ShmProtocolList::POSIX_ONLY
        );
        assert_ne!(
            ShmProtocolList::new(&[0, 1]).unwrap(),
            ShmProtocolList::new(&[1, 0]).unwrap(),
            "the order is part of the value"
        );

        let full: alloc::vec::Vec<u32> = (0..SHM_PROTOCOL_SLOTS as u32).collect();
        assert_eq!(
            ShmProtocolList::new(&full)
                .expect("exactly the slots")
                .as_slice()
                .len(),
            SHM_PROTOCOL_SLOTS
        );
        let over: alloc::vec::Vec<u32> = (0..=SHM_PROTOCOL_SLOTS as u32).collect();
        assert_eq!(
            ShmProtocolList::new(&over),
            Err(TooManyShmProtocols {
                asked: SHM_PROTOCOL_SLOTS + 1
            })
        );
    }

    /// R3065 -- an offer lists POSIX alone until it is given its reader's list, so a session that
    /// never asked advertises what every session advertised before the list was the reader's.
    #[cfg(feature = "session-extshm")]
    #[test]
    fn an_offer_lists_posix_alone_until_given_its_readers_list() {
        use crate::extshm::ShmProtocolList;

        assert_eq!(SessionOffer::universal().shm_protocols.as_slice(), [0]);
        let mine = ShmProtocolList::new(&[0, 100500]).unwrap();
        let offer = SessionOffer::universal()
            .with_shm(true)
            .with_shm_protocols(mine);
        assert_eq!(offer.shm_protocols.as_slice(), [0, 100500]);
        assert_ne!(offer, SessionOffer::universal().with_shm(true));
    }

    /// The whole point of the type: selecting a mode REPLACES, so no builder
    /// chain reaches a state carrying both Qos and LowLatency. This is the
    /// compile-time analogue of zenoh's runtime `manager.rs:264` bail.
    #[test]
    fn selecting_a_mode_replaces_rather_than_accumulates() {
        let offer = SessionOffer::universal()
            .with_mode(TransportMode::Qos)
            .with_mode(TransportMode::LowLatency);
        assert_eq!(offer.mode, TransportMode::LowLatency);

        let offer = SessionOffer::universal()
            .with_mode(TransportMode::LowLatency)
            .with_mode(TransportMode::Qos);
        assert_eq!(offer.mode, TransportMode::Qos);
    }

    /// Staging refuses what selecting replaces: the exclusive mode staged
    /// first holds, and withdrawing it is what frees the slot.
    #[cfg(any(feature = "transport-qos", feature = "transport-lowlatency"))]
    #[test]
    fn staging_a_mode_refuses_to_displace_the_other() {
        let mut offer = SessionOffer::universal();
        assert!(offer.stage_mode(TransportMode::Qos, true));
        assert_eq!(offer.mode, TransportMode::Qos);
        assert!(
            !offer.stage_mode(TransportMode::LowLatency, true),
            "the other exclusive mode must not displace a staged one"
        );
        assert_eq!(
            offer.mode,
            TransportMode::Qos,
            "the refusal changed nothing"
        );
        assert!(
            offer.stage_mode(TransportMode::LowLatency, false),
            "withdrawing a mode that is not selected is not a refusal"
        );
        assert_eq!(offer.mode, TransportMode::Qos);
        assert!(offer.stage_mode(TransportMode::Qos, false));
        assert_eq!(offer.mode, TransportMode::Universal);
        assert!(
            offer.stage_mode(TransportMode::LowLatency, true),
            "withdrawn, the slot is free again"
        );
        assert_eq!(offer.mode, TransportMode::LowLatency);
    }

    /// The orthogonal capabilities compose with EVERY mode — the audit result
    /// this type must not accidentally forbid.
    #[test]
    fn the_orthogonal_capabilities_compose_with_every_mode() {
        for mode in [
            TransportMode::Universal,
            TransportMode::Qos,
            TransportMode::LowLatency,
        ] {
            let offer = SessionOffer::universal()
                .with_mode(mode)
                .with_compression(true)
                .with_shm(true);
            assert_eq!(offer.mode, mode);
            assert!(offer.compression && offer.shm);
        }
    }

    #[test]
    fn every_non_universal_mode_names_a_cargo_feature() {
        assert_eq!(TransportMode::Universal.required_feature(), None);
        assert_eq!(TransportMode::Qos.required_feature(), Some("transport-qos"));
        assert_eq!(
            TransportMode::LowLatency.required_feature(),
            Some("transport-lowlatency")
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn the_unsupported_capability_error_names_the_missing_feature() {
        use alloc::string::ToString;

        let msg = UnsupportedCapability {
            capability: "TransportMode::Qos",
            feature: "transport-qos",
        }
        .to_string();
        assert!(msg.contains("transport-qos"), "{msg}");
        assert!(msg.contains("TransportMode::Qos"), "{msg}");
    }
}

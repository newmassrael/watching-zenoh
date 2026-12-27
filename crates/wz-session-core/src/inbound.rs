// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Inbound transport-frame decode SSOT.
//!
//! [`parse_inbound`] decodes one raw transport datagram into a typed
//! [`InboundFrame`]; `inbound_to_fsm_event` projects a parsed frame to the
//! matching `session_fsm_unicast` external event. Every message, its
//! extension chain included, is read by its message's document.
//!
//! Hoisted from `wz-runtime-tokio::session_glue` so both runtime profiles
//! (tokio AP + lwIP MCU) decode through one SSOT — the MCU `#![no_std]`
//! profile cannot depend on the tokio crate. A session's receive decodes
//! no `InboundFrame`, with an allocator or without: it reads a unit that is
//! not a `Frame` where it lies (`read_control`), and `InboundFrame` is
//! the owned decode a reader of a whole datagram takes.
//!
//! Per-import cfg gating mirrors the original session_glue placement: every
//! symbol that is consumed only inside the codec-gated decode arms folds
//! under the same `cfg(any(codec-*))` union predicate, so an arbitrary
//! feature subset (incl. `--no-default-features --features alloc`) stays
//! unused-import clean under `deny(warnings)`.

// `Vec`, the cursor, the wire constants, and the ext-entry types used to fold
// under a `cfg(any(codec-*))` union: every consumer was a gated decode arm, so
// an arbitrary feature subset had to stay unused-import clean under
// `deny(warnings)`. The union is gone because `parse_inbound`'s transport-OAM
// arm is UNCONDITIONAL — it needs no generated body codec, so every build of
// this (already `alloc`-gated) module reads a z16, an ext chain and a body
// with these four.
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

use crate::parse_error::InboundParseError;

#[cfg(any(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close",
    feature = "codec-keep-alive"
))]
use crate::ext_chain::collect_handshake_ext_chain;
pub use crate::ext_chain::ExtChainOwned;
#[cfg(feature = "alloc")]
use crate::link::RxBytes;
// `CodecError` is named only by the `Frame` arm, which is `codec-frame`'s.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
use sce_forge_runtime::codec::CodecError;
// Named by the owned `Oam`/`Frame` decode (`alloc`), by the handshake arms, and by the
// frame-head readers of the in-place receive path; a slot profile with none of them has no
// cursor to name.
#[cfg(any(
    feature = "alloc",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close",
    feature = "codec-keep-alive",
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        any(feature = "session-unicast", wz_group_frames)
    )
))]
use sce_forge_runtime::codec::SceCursor;
// Named by the heap variants.
#[cfg(feature = "alloc")]
use crate::transport_profile::ExtEntryOwned;
// The MID and flag constants: named by the heap `Oam` arm (`alloc`), by each
// handshake arm of `ext_admission`, by `is_init_syn` and by the frame-head readers of the
// in-place receive path.
#[cfg(any(
    feature = "alloc",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close",
    feature = "codec-keep-alive",
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        any(feature = "session-unicast", wz_group_frames)
    )
))]
use wz_codecs::wire_const;
// Every decode into an owned message reads for an observer: its chain is kept whole, and judged
// where a participant asks it ([`InboundFrame::ext_admission`]).
#[cfg(any(
    feature = "alloc",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close",
    feature = "codec-keep-alive"
))]
use wz_codecs::Observer;

#[cfg(feature = "codec-init-body")]
use wz_codecs::init_body::InitBodyOwned;
#[cfg(all(feature = "alloc", feature = "codec-join"))]
use wz_codecs::join::JoinOwned;
#[cfg(feature = "codec-open-body")]
use wz_codecs::open_body::OpenBodyOwned;
#[cfg(feature = "codec-close")]
use wz_codecs::transport_close::TransportCloseView;
#[cfg(feature = "codec-init-body")]
use wz_codecs::transport_init::TransportInitView;
#[cfg(feature = "codec-keep-alive")]
use wz_codecs::transport_keep_alive::TransportKeepAliveView;
#[cfg(feature = "codec-open-body")]
use wz_codecs::transport_open::TransportOpenView;

/// The storage profile a handshake body is decoded into, chosen with the rest of
/// the transport profile ([`crate::transport_profile::HandshakeStorage`]).
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
pub use crate::transport_profile::HandshakeStorage;

/// A decoded inbound transport-message frame.
///
/// R68a baseline. The variant set covers the three transport bodies
/// the Initiator side cares about during handshake + close:
/// `Init` / `Open` / `Close`. The `has_ext` field on each variant
/// records whether the parent header's Z flag was set so the caller
/// can dispatch ext-chain decoding (R68c) without re-parsing the
/// header byte; the chain itself is read by the message's document.
/// `Unknown { mid }` covers MIDs outside the {INIT, OPEN, CLOSE}
/// triad — the caller may forward them to a higher-layer dispatch
/// (e.g. KeepAlive / Frame / Fragment) or drop them.
///
/// R311y578 — DERIVES `Debug`. The prior note here said it could not,
/// because "the wz-codecs structs (`InitBody`/`OpenBody`) are sce-codegen
/// output and only derive `Default`". That stopped being true: the codegen
/// emits `#[derive(Debug, Clone, PartialEq)]` on every `*Owned` mirror
/// (`out/wz-codecs/init_body.rs:250`, `open_body.rs:179`,
/// `ext_entry.rs:238`), so the derive costs nothing and was blocked only by
/// a stale reason.
///
/// It is not cosmetic. A consumer OUTSIDE this workspace measured the gap
/// as a hard compile error (`E0277`) on `panic!("{other:?}")` — anything
/// that hands a decode to a log, a test failure message, or a view had to
/// write a conversion layer first, for a type whose every field was already
/// printable. `Clone` / `PartialEq` are deliberately NOT derived: the
/// variants carry owned `Vec` payloads, and a decode is a one-shot value
/// that consumers move rather than copy.
///
/// `serde` remains ABSENT and is not closable here: it would have to land
/// on the codegen'd `*Owned` mirrors, whose derive set is SCE's
/// (`rust_derive_policy::RustDeriveCategory::CodecStruct`) and whose tree
/// is read-only from this workspace.
// Under `session-slot` a handshake message's extension chain is an inline array
// (`ExtChainOwned`), so the variants that carry one are much larger than the
// ones that do not. Boxing them would put the allocation back that the array is
// there to remove, so the size spread is the profile's deliberate trade.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum InboundFrame {
    /// `_Z_MID_T_INIT` (0x01). `is_ack` mirrors the
    /// `_Z_FLAG_T_INIT_A` discriminator; `has_ext` mirrors the
    /// transport-header Z flag and corresponds to
    /// `!extensions.is_empty()` when R68c decode succeeds.
    #[cfg(feature = "codec-init-body")]
    Init {
        is_ack: bool,
        has_ext: bool,
        body: InitBodyOwned<HandshakeStorage>,
        extensions: ExtChainOwned,
    },
    /// `_Z_MID_T_OPEN` (0x02). `is_ack` mirrors `_Z_FLAG_T_OPEN_A`.
    /// `body.lease` is ALWAYS milliseconds — the `_Z_FLAG_T_OPEN_T`
    /// seconds form is projected back during parse (R311ku,
    /// [`crate::lease::lease_from_wire`]); the pre-ku shape exposed the
    /// raw wire value plus a `lease_in_seconds` flag that no consumer
    /// ever read.
    #[cfg(feature = "codec-open-body")]
    Open {
        is_ack: bool,
        has_ext: bool,
        body: OpenBodyOwned<HandshakeStorage>,
        extensions: ExtChainOwned,
    },
    /// `_Z_MID_T_CLOSE` (0x03). `reason` is the single body byte.
    ///
    /// R311y839 — `session` mirrors `_Z_FLAG_T_CLOSE_S`, the SCOPE the peer asked
    /// for: `true` = tear the whole session down, `false` = drop only the link the
    /// frame arrived on. It sits here for the same reason `is_ack` sits on
    /// [`Self::Open`] and `reliable` on `Self::Frame` — the parent flag is a
    /// field of the message, and this arm was the one that dropped its flag on the
    /// floor. Without it a link-only Close and a session Close decoded to the same
    /// value, so no consumer could act on the difference zenoh's receiver branches
    /// on (`delete()` vs `del_link(link)`,
    /// `io/zenoh-transport/src/unicast/universal/rx.rs:60-73`) — and `false` is
    /// the value EVERY unicast Close zenoh 1.5.0 constructs carries
    /// (`unicast/link.rs:103-113`, `universal/transport.rs:383-403`,
    /// `lowlatency/transport.rs:91-108`).
    #[cfg(feature = "codec-close")]
    Close {
        reason: u8,
        session: bool,
        has_ext: bool,
        extensions: ExtChainOwned,
    },
    /// `_Z_MID_T_KEEP_ALIVE` (0x04). Empty-body liveness ping; the
    /// only payload is the optional ext chain (Z flag-gated). The
    /// FSM uses receipt to reset the lease timer per
    /// session-fsm §2.5 keepalive_interval semantics.
    #[cfg(feature = "codec-keep-alive")]
    KeepAlive {
        has_ext: bool,
        extensions: ExtChainOwned,
    },
    /// `_Z_MID_T_FRAME` (0x05). Established-session payload carrier:
    /// `reliable` mirrors `_Z_FLAG_T_FRAME_R`; `sn` is the VLE
    /// sequence number; `payload` is the tail bytes (the inner
    /// NetworkMessage batch — higher-layer codec dispatch is the
    /// caller's responsibility). Z-flagged frames have their ext
    /// chain decoded into `extensions` between `sn` and `payload`
    /// to mirror zenoh-pico's `_z_msg_ext_skip_non_mandatories`
    /// path (transport.c::_z_frame_decode L388).
    ///
    /// R311g — variant gated on `codec-frame`. When the feature is
    /// off the `T_MID_FRAME` arm in `parse_inbound` falls through to
    /// `InboundFrame::Unknown { mid: 0x05 }`, which the FSM dispatch
    /// in `inbound_to_fsm_event` maps to `FramingError` (graceful
    /// session teardown rather than silent data loss).
    #[cfg(all(feature = "alloc", feature = "codec-frame"))]
    Frame {
        reliable: bool,
        sn: u64,
        /// The batch of network messages the frame carries. A range of the
        /// unit it was decoded from when that unit was handed to
        /// [`parse_inbound_consuming_in`] lent, a copy of it otherwise. Reads
        /// are through `Deref` to `[u8]`, so a caller that only reads it need
        /// not care which.
        payload: RxBytes,
        has_ext: bool,
        extensions: Vec<ExtEntryOwned>,
        /// R311y215 — the QoS priority projected from the `ext_qos` transport
        /// extension (id `0x1`, z64), [`Priority::DEFAULT`](crate::qos::Priority)
        /// when the frame carries none (a pre-QoS / DEFAULT-priority frame). wz
        /// decodes this feature-agnostically; whether a non-DEFAULT priority is
        /// HONORED (per-priority RX conduit) or dropped (an un-negotiated QoS
        /// frame — SN-safety F5) is decided at the [`crate::drive`] admit seam
        /// against the session's negotiated `is_qos`.
        priority: crate::qos::Priority,
    },
    /// `_Z_MID_T_FRAGMENT` (0x06). One fragment of a fragmented
    /// established-session message. Body mirrors `T_MID_FRAME` (VLE `sn`,
    /// optional Z-gated ext chain, tail `payload`); the per-fragment
    /// `reliable` (`FLAG_T_FRAGMENT_R`) and `more` (`FLAG_T_FRAGMENT_M`)
    /// discriminators live in the transport header byte. Not a
    /// session-state trigger (`inbound_to_fsm_event` returns `None`, like
    /// `Frame`): the drive loop feeds it to the `ReassemblyDispatcher`,
    /// which reassembles the chain and re-enters the `T_MID_FRAME` decode
    /// path on completion. R311im — gated on `reassembly`; when the
    /// feature is off the `0x06` arm falls through to `Unknown { mid: 0x06 }`,
    /// mapped to `FramingError` (graceful teardown rather than silent loss).
    #[cfg(all(feature = "alloc", feature = "reassembly"))]
    Fragment {
        reliable: bool,
        sn: u64,
        more: bool,
        payload: Vec<u8>,
        has_ext: bool,
        extensions: Vec<ExtEntryOwned>,
        /// R311y215 — the QoS priority projected from the fragment's `ext_qos`
        /// (id `0x1`, z64), present on EVERY fragment of a QoS chain so the
        /// reassembly dispatcher can key the chain by (peer, reliable, priority).
        /// [`Priority::DEFAULT`](crate::qos::Priority) for a pre-QoS chain.
        priority: crate::qos::Priority,
        /// R311y578 — the chain-boundary markers projected from the Fragment's
        /// own ext space (`0x2 First` / `0x3 Drop`,
        /// [`crate::extfragment::project_markers`]). Decoded feature-agnostically,
        /// like `priority`: wz reads whatever the peer sent, and whether the
        /// markers are ENFORCED is the reassembly Router's call against the
        /// negotiated patch level ([`crate::extpatch`]). Both `false` for a
        /// patch-0 peer, which emits neither.
        markers: crate::extfragment::FragmentMarkers,
    },
    /// `_Z_MID_T_JOIN` (0x07). The MULTICAST peer announcement: version,
    /// whatami + zid, the optional S-gated capability pair (`sn_res` /
    /// `batch_size`), the lease, and the per-channel initial sequence numbers.
    ///
    /// R311y605 — decoded here because the PASSIVE observer reads a capture
    /// through this function, and a JOIN arrived as `Unknown { mid: 0x07 }`:
    /// on zenoh's multicast session group the announcement traffic IS the
    /// JOINs, so an analyzer over a multicast capture saw its most
    /// informative message as unnamed bytes.
    ///
    /// It is NOT admissible on a unicast session, and that is the drive
    /// seam's call rather than this one's: [`inbound_to_fsm_event`] maps it to
    /// `FramingError`, byte-for-byte the pre-R311y605 behaviour when it fell
    /// through to `Unknown`. The same separation `Frame`'s `priority` and
    /// `Fragment`'s `markers` already use — wz decodes whatever the peer
    /// sent, and whether it is HONORED is decided one layer up.
    ///
    /// `body.lease` is ALWAYS milliseconds: the `_Z_FLAG_T_JOIN_T` seconds
    /// form is projected back during decode (R311kr,
    /// [`crate::join_decode::decode_join`]), the same boundary rule
    /// `Open`'s lease follows.
    #[cfg(all(feature = "alloc", feature = "codec-join"))]
    Join {
        has_ext: bool,
        body: JoinOwned,
        extensions: Vec<ExtEntryOwned>,
    },
    /// `id::OAM` (0x00) — operations and maintenance, the one transport MID
    /// whose body shape is chosen by the HEADER: bits 5..6 are the encoding
    /// (`iext::ENC_*`), and the ext chain is written BEFORE the body rather
    /// than after it (`zenoh-codec/src/transport/oam.rs`).
    ///
    /// UNGATED, alone among the arms, because it needs no generated body
    /// codec: `id` is a `z16`, the chain is the shared decoder, and the body
    /// is either absent, one VLE, or a length-prefixed run of bytes this
    /// decoder does not interpret. There is no `codec-oam` feature to select
    /// because there is nothing behind it to select.
    ///
    /// Decoded here for R311y605's reason, one MID over: the PASSIVE observer
    /// reads a capture through this function, and an OAM arrived as
    /// `Unknown { mid: 0x00 }` — which consumes ZERO bytes, so the batch walk
    /// stopped there and reported everything behind it as unaccounted for. A
    /// message that cannot be measured cannot be stepped over.
    ///
    /// `body` is the ZBuf run verbatim and is empty for the Unit and Z64
    /// encodings; `value` carries the Z64 and is `0` otherwise. `encoding` is
    /// kept rather than projected away because it is what says WHICH of the
    /// two is meaningful — and because upstream reserves 0b11, which never
    /// reaches this variant (the arm refuses it, as zenoh's decoder does).
    ///
    /// Heap profile only (the body and the chain are owned): a build with no
    /// allocator reads a transport OAM as [`InboundFrame::Unknown`], and both
    /// project to the same framing error.
    #[cfg(feature = "alloc")]
    Oam {
        id: u16,
        encoding: u8,
        value: u64,
        body: Vec<u8>,
        has_ext: bool,
        extensions: Vec<ExtEntryOwned>,
    },
    /// A JOIN or a transport OAM (`mid` says which) as a participant's receive reads it: read
    /// to its end by its document's view, with the refusals the observer's decode answers, and
    /// acted on in nothing it says, so nothing of it is copied out of the unit
    /// ([`parse_inbound_consuming_into`]). The observer's read keeps the message whole
    /// (`Self::Join`, [`Self::Oam`]).
    #[cfg(feature = "alloc")]
    Refused { mid: u8 },
    /// A network body on a negotiated lowlatency link, without a Frame or SN.
    /// Only the passive observer constructs this envelope; the universal
    /// participant decoder does not accept it. The carried network decoder
    /// judges the complete body separately, as it does a Frame's payload.
    #[cfg(all(feature = "alloc", feature = "codec-frame"))]
    Network { payload: Vec<u8> },
    /// MID outside the handshake/close/keepalive set.
    Unknown { mid: u8 },
}

/// Declares [`FrameKind`] and [`FrameKind::of_code`] from one list, so that every kind's
/// number reads back as that kind.
macro_rules! frame_kinds {
    ($($(#[$doc:meta])* $kind:ident = $code:literal,)*) => {
        /// The kinds of transport message, each the number a fixed-layout record carries for it
        /// ([`InboundFrame::kind_code`]). Every build has them all, whatever messages it decodes,
        /// so a reader that must say something of each (the census of discarded messages) matches
        /// them with no `cfg` and no arm for the rest, and does not compile beside a new one.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[repr(u8)]
        pub enum FrameKind {
            $($(#[$doc])* $kind = $code,)*
        }

        impl FrameKind {
            /// The kind numbered `code`; none for `0`, a message that did not decode, and for
            /// a number no kind has.
            pub const fn of_code(code: u8) -> Option<Self> {
                match code {
                    $($code => Some(Self::$kind),)*
                    _ => None,
                }
            }
        }
    };
}

// 10 and 11 are the scouting namespace's Scout and Hello (`ScoutingFrame::kind_code`): the two
// share one published kind space, so the next kind here is 12.
frame_kinds! {
    /// `InboundFrame::Init`.
    Init = 1,
    /// `InboundFrame::Open`.
    Open = 2,
    /// `InboundFrame::Close`.
    Close = 3,
    /// `InboundFrame::KeepAlive`.
    KeepAlive = 4,
    /// `InboundFrame::Frame`.
    Frame = 5,
    /// `InboundFrame::Fragment`.
    Fragment = 6,
    /// `InboundFrame::Join`.
    Join = 7,
    /// `InboundFrame::Oam`.
    Oam = 8,
    /// `InboundFrame::Network`.
    Network = 9,
    /// A MID this build does not know, which is the absence of a kind and not the next one.
    Unknown = 255,
}

impl InboundFrame {
    /// R311y630 (§14.1) — what a conforming PARTICIPANT must do with this
    /// frame's extension chain: `ExtAdmission::UnknownMandatory` means the
    /// peer marked an extension mandatory that this message's space does not
    /// define, and the whole message must be refused.
    ///
    /// A METHOD rather than a rejection inside [`parse_inbound`], because the
    /// two consumers of a decode have opposite obligations. An analyzer must
    /// still SEE the extension — "this frame carries a mandatory extension
    /// nobody implements" is the most useful sentence it can produce about
    /// such a frame — while a participant must refuse. The same separation
    /// `Frame`'s `priority`, `Fragment`'s `markers` and a JOIN on a unicast
    /// session already use: wz decodes whatever the peer sent, and whether the
    /// message is ADMISSIBLE is decided one layer up.
    ///
    /// `Unknown { mid }` answers `ExtAdmission::Unjudged`: this build cannot
    /// name the message, so it has no extension space to judge the chain
    /// against, and a reach limit reported as admission is exactly how an
    /// observer's blind spot becomes a participant's accepted message.
    ///
    /// Judged by `rules`: the reading session's
    /// ([`crate::session_init_params::LinkRxConf::chain_rules`]), or the build's for a reader
    /// with no session ([`ChainRules::BUILD`](crate::ext_admit::ChainRules::BUILD)).
    pub fn ext_admission(
        &self,
        // Read by the arm of every frame this build decodes; a build that decodes none has no
        // chain to judge.
        #[cfg_attr(
            not(any(
                feature = "alloc",
                feature = "codec-init-body",
                feature = "codec-open-body",
                feature = "codec-close",
                feature = "codec-keep-alive"
            )),
            allow(unused_variables)
        )]
        rules: crate::ext_admit::ChainRules,
    ) -> crate::ext_admit::ExtAdmission {
        use crate::ext_admit::ExtAdmission;
        // Each arm names its own MID constant rather than deriving one from a
        // stored header byte: the variants do not carry the header, and the
        // MID is what SELECTED the variant, so the constant is the fact.
        match self {
            #[cfg(feature = "codec-init-body")]
            InboundFrame::Init { extensions, .. } => {
                judge_transport_chain(rules, wire_const::T_MID_INIT, extensions)
            }
            #[cfg(feature = "codec-open-body")]
            InboundFrame::Open { extensions, .. } => {
                judge_transport_chain(rules, wire_const::T_MID_OPEN, extensions)
            }
            #[cfg(feature = "codec-close")]
            InboundFrame::Close { extensions, .. } => {
                judge_transport_chain(rules, wire_const::T_MID_CLOSE, extensions)
            }
            #[cfg(feature = "codec-keep-alive")]
            InboundFrame::KeepAlive { extensions, .. } => {
                judge_transport_chain(rules, wire_const::T_MID_KEEP_ALIVE, extensions)
            }
            #[cfg(all(feature = "alloc", feature = "codec-frame"))]
            InboundFrame::Frame { extensions, .. } => {
                judge_transport_chain(rules, wire_const::T_MID_FRAME, extensions)
            }
            #[cfg(all(feature = "alloc", feature = "reassembly"))]
            InboundFrame::Fragment { extensions, .. } => {
                judge_transport_chain(rules, wire_const::T_MID_FRAGMENT, extensions)
            }
            #[cfg(all(feature = "alloc", feature = "codec-join"))]
            InboundFrame::Join { extensions, .. } => {
                judge_transport_chain(rules, wire_const::T_MID_JOIN, extensions)
            }
            // Its own `judge_ext_chain` call rather than `judge_transport_chain`:
            // that helper folds under the `codec-*` union above and
            // this arm carries no gate, so it would vanish in a build that
            // still has this variant.
            #[cfg(feature = "alloc")]
            InboundFrame::Oam { extensions, .. } => crate::ext_admit::judge_ext_chain(
                rules,
                crate::ext_admit::ExtCarrier::Transport(wire_const::T_MID_OAM),
                extensions.iter().map(|e| e.header),
            ),
            #[cfg(all(feature = "alloc", feature = "codec-frame"))]
            InboundFrame::Network { .. } => ExtAdmission::Unjudged,
            // Its chain is not kept, so there is none here to judge.
            #[cfg(feature = "alloc")]
            InboundFrame::Refused { .. } => ExtAdmission::Unjudged,
            InboundFrame::Unknown { .. } => ExtAdmission::Unjudged,
        }
    }

    /// R311y668 (§1.2a) — what this message IS, in one word: the variant's own
    /// identifier.
    ///
    /// # Why the name belongs to the type and not to the listing that prints it
    ///
    /// R311y667 gave the analyzer's `--messages` listing a name per message by
    /// reading the leading token of the derived `Debug` rendering, and the
    /// reason it gave for not matching was sound *in that crate*: these variants
    /// are individually `#[cfg]`-gated on seven `codec-*` features the analyzer
    /// does not own, so an exhaustive match there would MIRROR those gates, and
    /// a mirror drifts. A `_ =>` arm is worse — it is the arm that reports a new
    /// message kind as whatever the default happens to be.
    ///
    /// What that left behind is a name resting on a `Debug` shape nothing pins.
    /// Here there is no mirror to drift: the arms sit beside the variants under
    /// the same `#[cfg]`s, and exhaustiveness is the COMPILER's, so a variant
    /// added upstream fails this match rather than silently taking a fallback.
    /// That is the separation [`Self::ext_admission`] already uses, and it is
    /// why this is a method on the type rather than a function in the reader.
    ///
    /// `&'static str`, because the caller is a listing that prints a direction
    /// and an offset on the same line and a name is one field of it.
    pub fn kind_name(&self) -> &'static str {
        match self {
            #[cfg(feature = "codec-init-body")]
            InboundFrame::Init { .. } => "Init",
            #[cfg(feature = "codec-open-body")]
            InboundFrame::Open { .. } => "Open",
            #[cfg(feature = "codec-close")]
            InboundFrame::Close { .. } => "Close",
            #[cfg(feature = "codec-keep-alive")]
            InboundFrame::KeepAlive { .. } => "KeepAlive",
            #[cfg(all(feature = "alloc", feature = "codec-frame"))]
            InboundFrame::Frame { .. } => "Frame",
            #[cfg(all(feature = "alloc", feature = "reassembly"))]
            InboundFrame::Fragment { .. } => "Fragment",
            #[cfg(all(feature = "alloc", feature = "codec-join"))]
            InboundFrame::Join { .. } => "Join",
            #[cfg(feature = "alloc")]
            InboundFrame::Oam { .. } => "Oam",
            // NOT "Unknown message" and not the MID in hex: this is the
            // variant's name like every other arm, and the MID a reader needs is
            // on the variant for whoever wants it. A name that folded the byte
            // in would make two frames with different MIDs two different kinds.
            #[cfg(all(feature = "alloc", feature = "codec-frame"))]
            InboundFrame::Network { .. } => "Network",
            #[cfg(feature = "alloc")]
            InboundFrame::Refused { .. } => "Refused",
            InboundFrame::Unknown { .. } => "Unknown",
        }
    }

    /// R2102 (open-debt item 524) — the SAME fact as [`Self::kind_name`], as a
    /// number a fixed-layout record can carry.
    ///
    /// # Why a second projection rather than the name
    ///
    /// A live tap draining decoded messages over a C ABI takes BINARY records —
    /// that is the whole reason such a door exists rather than one more JSON
    /// document — and a `&'static str` is not a field of a fixed-layout struct.
    /// A consumer that had to receive the name would be receiving a pointer
    /// into this library's rodata, which is exactly the shape that ABI's memory
    /// rule refuses.
    ///
    /// # Why it sits HERE, beside the name
    ///
    /// For the reason [`Self::kind_name`]'s own doc gives: the arms are under
    /// the same `#[cfg]`s as the variants, so exhaustiveness is the COMPILER's
    /// and a variant added upstream fails this match. Written in the ABI crate
    /// instead, it would mirror seven feature gates that crate does not own —
    /// and a mirror drifts. The two projections are adjacent so that the round
    /// which adds a message kind is shown both at once.
    ///
    /// # The numbers are an ABI, and they only ever grow
    ///
    /// A consumer compiled against `WZ_DISSECT_KIND_FRAME == 5` keeps reading
    /// that value, so an arm's number is fixed once published. `0` is reserved
    /// for a message this reader could NOT decode — which is not a variant of
    /// this enum at all, and is assigned by the caller holding the `Result` —
    /// and `255` is `Unknown`, a message whose MID this build does not know.
    /// Those two are deliberately at the ends: a value that arrives in between
    /// and that a consumer has no case for is a kind this library gained, which
    /// is the only growth this scheme permits.
    pub fn kind_code(&self) -> u8 {
        self.kind() as u8
    }

    /// What kind of message this is.
    pub fn kind(&self) -> FrameKind {
        match self {
            #[cfg(feature = "codec-init-body")]
            InboundFrame::Init { .. } => FrameKind::Init,
            #[cfg(feature = "codec-open-body")]
            InboundFrame::Open { .. } => FrameKind::Open,
            #[cfg(feature = "codec-close")]
            InboundFrame::Close { .. } => FrameKind::Close,
            #[cfg(feature = "codec-keep-alive")]
            InboundFrame::KeepAlive { .. } => FrameKind::KeepAlive,
            #[cfg(all(feature = "alloc", feature = "codec-frame"))]
            InboundFrame::Frame { .. } => FrameKind::Frame,
            #[cfg(all(feature = "alloc", feature = "reassembly"))]
            InboundFrame::Fragment { .. } => FrameKind::Fragment,
            #[cfg(all(feature = "alloc", feature = "codec-join"))]
            InboundFrame::Join { .. } => FrameKind::Join,
            #[cfg(feature = "alloc")]
            InboundFrame::Oam { .. } => FrameKind::Oam,
            #[cfg(all(feature = "alloc", feature = "codec-frame"))]
            InboundFrame::Network { .. } => FrameKind::Network,
            // The kind of the message it is: a participant's read keeps less of it, and it is
            // the same JOIN or OAM.
            #[cfg(feature = "alloc")]
            InboundFrame::Refused { mid } => {
                if *mid == wire_const::T_MID_JOIN {
                    FrameKind::Join
                } else {
                    FrameKind::Oam
                }
            }
            InboundFrame::Unknown { .. } => FrameKind::Unknown,
        }
    }

    /// The protocol version this message announces, for the two transport
    /// messages that carry one (Init and Join); `None` for every other kind.
    ///
    /// Beside [`Self::kind_name`] for the reason that method gives: the arms sit
    /// under the variants' own `#[cfg]`s.
    pub fn announced_version(&self) -> Option<u8> {
        match self {
            #[cfg(feature = "codec-init-body")]
            InboundFrame::Init { body, .. } => Some(body.version),
            #[cfg(all(feature = "alloc", feature = "codec-join"))]
            InboundFrame::Join { body, .. } => Some(body.version),
            _ => None,
        }
    }

    /// Why the zid this message names is no zid, for the messages that name
    /// one (Init and Join), and `None` for a zid and for every other kind. A
    /// participant refuses such a message where it reads it
    /// ([`InboundParseError::InvalidZid`]); an observer reads it and reports
    /// this on its row ([`parse_inbound_observed`]).
    pub fn names_no_zid(&self) -> Option<crate::session_zid::ZidError> {
        match self {
            #[cfg(feature = "codec-init-body")]
            InboundFrame::Init { body, .. } => {
                crate::session_zid::SessionZid::new(body.zid.as_slice()).err()
            }
            #[cfg(all(feature = "alloc", feature = "codec-join"))]
            InboundFrame::Join { body, .. } => {
                crate::session_zid::SessionZid::new(body.zid.as_slice()).err()
            }
            _ => None,
        }
    }
}

/// What the session's judgement of one received transport message reads of it: the facts of
/// an Init, an Open, a Close or a KeepAlive, and for any other message only what kind it is.
///
/// Borrowed from wherever the message was read, so the one judgement (the projection to the
/// session machine's event, the record of a handshake's facts, the checks a handshake message
/// passes before the engine takes it) serves a message decoded into an [`InboundFrame`] and one
/// read where it lies in the receive buffer alike, and neither read is judged by a copy of the
/// other's rules.
#[derive(Debug, Clone, Copy)]
pub enum ControlFacts<'f> {
    /// An Init (`T_MID_INIT`).
    #[cfg(feature = "codec-init-body")]
    Init(InitFacts<'f>),
    /// An Open (`T_MID_OPEN`).
    #[cfg(feature = "codec-open-body")]
    Open(OpenFacts<'f>),
    /// A Close (`T_MID_CLOSE`): its reason byte, and whether it closes the whole session
    /// (`_Z_FLAG_T_CLOSE_S`) or only the link it arrived on.
    #[cfg(feature = "codec-close")]
    Close {
        /// The reason byte.
        reason: u8,
        /// The scope bit.
        session: bool,
    },
    /// A KeepAlive (`T_MID_KEEP_ALIVE`).
    #[cfg(feature = "codec-keep-alive")]
    KeepAlive,
    /// A Frame or a Fragment: data, which the session machine takes no event from.
    #[cfg(all(
        feature = "alloc",
        any(feature = "codec-frame", feature = "reassembly")
    ))]
    Data,
    /// A message a unicast participant has no use for, read to its end: a JOIN, a transport OAM,
    /// the observer's network envelope. An established session reads on past it, and it is no
    /// step of the establishment.
    Unhandled,
    /// A message this read does not take: an id this build has no reader for. It ends the link in
    /// every state, and it is no sign of the peer's life, since it was not read.
    ///
    /// It carries the borrow of the facts' lifetime because a build with no handshake reader has
    /// no other variant that does, and a parameter nothing names is refused.
    Unread(core::marker::PhantomData<&'f ()>),
}

/// The facts of an Init the judgement reads ([`ControlFacts::Init`]).
#[cfg(feature = "codec-init-body")]
#[derive(Debug, Clone, Copy)]
pub struct InitFacts<'f> {
    /// `_Z_FLAG_T_INIT_A`: an InitAck, where clear an InitSyn.
    pub is_ack: bool,
    /// The protocol version.
    pub version: u8,
    /// The peer's role, in its 2-bit wire form.
    pub whatami: u8,
    /// The peer's zid, made where the message was read: the read refuses a zid that is none, so
    /// what it judged is what the session records and checks, and nothing judges it again. `None`
    /// only for a decoded message built by hand that names no zid.
    pub zid: Option<crate::session_zid::SessionZid>,
    /// The sizing pair the S flag announces.
    pub s: Option<wz_codecs::init_body::InitBodyS>,
    /// The cookie an InitAck carries.
    pub cookie: Option<&'f [u8]>,
}

/// The facts of an Open the judgement reads ([`ControlFacts::Open`]).
#[cfg(feature = "codec-open-body")]
#[derive(Debug, Clone, Copy)]
pub struct OpenFacts<'f> {
    /// `_Z_FLAG_T_OPEN_A`: an OpenAck, where clear an OpenSyn.
    pub is_ack: bool,
    /// The lease, in milliseconds whatever unit the wire wrote it in.
    pub lease: u64,
    /// The sender's initial sequence number.
    pub initial_sn: u64,
    /// The cookie an OpenSyn echoes.
    pub cookie: Option<&'f [u8]>,
}

/// How the judgement of a received handshake message reads its extension chain, whichever read
/// the message: the chain a decoded message owns ([`HeldChain`]), or the chain of a message read
/// where it lies in the receive buffer (`ReadChain`). The chain is handed to the judgement beside
/// the message's [`ControlFacts`], which are of one type whichever read gave them: only the
/// readers of the chain are compiled for the read that hands it, so a receive that reads in place
/// carries no reader of an owned chain, and the copying decode no reader of one read in place.
pub trait ExtChainRead<'f>: Copy + core::fmt::Debug {
    /// One entry as a reader sees it, whose plain ZBuf bytes stay where they lie for as long as
    /// `'f`, so a reader that hands back an extension's body is handed the entries themselves.
    type Entry: crate::ext_view::ExtEntryBytes<'f>;
    /// The walk of the chain.
    type Entries: Iterator<Item = Self::Entry>;

    /// The entries, in the chain's order: what every reader of the chain is handed, the readers
    /// of the extensions a build negotiates as much as the ones every build reads.
    fn entries(self) -> Self::Entries;

    /// An Init's patch level and region identity, as one walk of its chain answers them
    /// ([`crate::extregion::peer_patch_and_region_in`]): a held chain is walked for them, and a
    /// chain read where it lies gives what the walk of its read found. A build without
    /// `handshake-regions` reads no region: the entry is an extension it does not know, and the
    /// region answers as none, whatever the entry holds.
    #[cfg(feature = "codec-init-body")]
    fn patch_and_region(
        self,
    ) -> (
        crate::extpatch::PatchLevel,
        Result<Option<crate::extregion::RegionName>, crate::extregion::RegionNameError>,
    );

    /// The remote bound an Open's chain announces ([`crate::extbound::peer_remote_bound_in`]),
    /// answered as `Self::patch_and_region` is, and as none by a build without
    /// `handshake-regions`.
    #[cfg(feature = "codec-open-body")]
    fn remote_bound(self) -> Result<Option<crate::extbound::Bound>, crate::extbound::InvalidBound>;

    /// The digest of the key table an Init's chain announces (`crate::extkeytable`), `None` for
    /// one that announces none, answered as `Self::patch_and_region` is.
    #[cfg(all(feature = "codec-init-body", feature = "static-key-ids"))]
    fn key_table_digest(self) -> Option<u64>;
}

/// The extension chain a decoded message owns ([`InboundFrame`]), as its judgement reads it.
#[derive(Clone, Copy)]
pub struct HeldChain<'f>(pub &'f [crate::transport_profile::ExtEntryOwned]);

impl<'f> ExtChainRead<'f> for HeldChain<'f> {
    type Entry = &'f crate::transport_profile::ExtEntryOwned;
    type Entries = core::slice::Iter<'f, crate::transport_profile::ExtEntryOwned>;

    fn entries(self) -> Self::Entries {
        self.0.iter()
    }

    #[cfg(all(feature = "codec-init-body", feature = "handshake-regions"))]
    fn patch_and_region(
        self,
    ) -> (
        crate::extpatch::PatchLevel,
        Result<Option<crate::extregion::RegionName>, crate::extregion::RegionNameError>,
    ) {
        crate::extregion::peer_patch_and_region_in(self.entries())
    }

    #[cfg(all(feature = "codec-init-body", not(feature = "handshake-regions")))]
    fn patch_and_region(
        self,
    ) -> (
        crate::extpatch::PatchLevel,
        Result<Option<crate::extregion::RegionName>, crate::extregion::RegionNameError>,
    ) {
        (crate::extpatch::peer_patch_in(self.entries()), Ok(None))
    }

    #[cfg(all(feature = "codec-open-body", feature = "handshake-regions"))]
    fn remote_bound(self) -> Result<Option<crate::extbound::Bound>, crate::extbound::InvalidBound> {
        crate::extbound::peer_remote_bound_in(self.entries())
    }

    #[cfg(all(feature = "codec-open-body", not(feature = "handshake-regions")))]
    fn remote_bound(self) -> Result<Option<crate::extbound::Bound>, crate::extbound::InvalidBound> {
        Ok(None)
    }

    #[cfg(all(feature = "codec-init-body", feature = "static-key-ids"))]
    fn key_table_digest(self) -> Option<u64> {
        crate::extkeytable::peer_digest_in(self.entries())
    }
}

/// Each entry as a reader sees it, whichever way the chain was read, so the facts of a decoded
/// message and of one read in place print alike.
impl core::fmt::Debug for HeldChain<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        entries_fmt(f, self.entries())
    }
}

/// A chain's entries printed as [`EntryFacts`].
fn entries_fmt<E: crate::ext_view::ExtEntryView>(
    f: &mut core::fmt::Formatter<'_>,
    entries: impl Iterator<Item = E>,
) -> core::fmt::Result {
    f.debug_list().entries(entries.map(EntryFacts)).finish()
}

/// What a chain's `Debug` prints of one entry: its header, its z64 value and its plain ZBuf
/// bytes.
struct EntryFacts<E>(E);

impl<E: crate::ext_view::ExtEntryView> core::fmt::Debug for EntryFacts<E> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("Ext")
            .field(&self.0.header())
            .field(&self.0.zint())
            .field(&self.0.plain_zbuf())
            .finish()
    }
}

#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
impl<'f> ExtChainRead<'f> for ReadChain<'f> {
    type Entry = wz_codecs::ext_entry::ExtEntryView<'f>;
    type Entries = ReadEntries<'f>;

    fn entries(self) -> Self::Entries {
        ReadEntries(self.list.map(|list| list.iter()))
    }

    #[cfg(all(feature = "codec-init-body", feature = "handshake-regions"))]
    fn patch_and_region(
        self,
    ) -> (
        crate::extpatch::PatchLevel,
        Result<Option<crate::extregion::RegionName>, crate::extregion::RegionNameError>,
    ) {
        (
            self.answers.patch.unwrap_or(crate::extpatch::NO_PATCH),
            self.answers
                .region
                .map(crate::extregion::region_of_value)
                .transpose(),
        )
    }

    #[cfg(all(feature = "codec-init-body", not(feature = "handshake-regions")))]
    fn patch_and_region(
        self,
    ) -> (
        crate::extpatch::PatchLevel,
        Result<Option<crate::extregion::RegionName>, crate::extregion::RegionNameError>,
    ) {
        (
            self.answers.patch.unwrap_or(crate::extpatch::NO_PATCH),
            Ok(None),
        )
    }

    #[cfg(all(feature = "codec-open-body", feature = "handshake-regions"))]
    fn remote_bound(self) -> Result<Option<crate::extbound::Bound>, crate::extbound::InvalidBound> {
        self.answers.bound.transpose()
    }

    #[cfg(all(feature = "codec-open-body", not(feature = "handshake-regions")))]
    fn remote_bound(self) -> Result<Option<crate::extbound::Bound>, crate::extbound::InvalidBound> {
        Ok(None)
    }

    // Walked where the chain lies: one walk more of an Init, in a build made with a key table.
    #[cfg(all(feature = "codec-init-body", feature = "static-key-ids"))]
    fn key_table_digest(self) -> Option<u64> {
        crate::extkeytable::peer_digest_in(self.entries())
    }
}

#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
impl core::fmt::Debug for ReadChain<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        entries_fmt(f, self.entries())
    }
}

/// The walk of a [`ReadChain`] as a judgement reads it ([`ExtChainRead::entries`]).
#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
pub struct ReadEntries<'f>(ReadChainIter<'f>);

#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
impl<'f> Iterator for ReadEntries<'f> {
    type Item = wz_codecs::ext_entry::ExtEntryView<'f>;

    // The slot profile keeps only the entries of an extension it reads, the last of each identity
    // (`collect_handshake_ext_chain`), and a chain read where it lies is shown as it keeps it, so
    // the two reads of one message agree: an entry is shown where no later entry of its identity
    // supersedes it, which is the order the keeper holds them in.
    // Only an Init's and an Open's chain is handed to a judgement (`ReadList`), so the filter is
    // the slot profile's where either is compiled; a build without both walks no entry.
    #[cfg(all(
        feature = "session-slot",
        any(feature = "codec-init-body", feature = "codec-open-body")
    ))]
    fn next(&mut self) -> Option<Self::Item> {
        use crate::ext_view::ExtEntryView as _;
        let walk = self.0.as_mut()?;
        loop {
            let entry = walk.next()?;
            let identity = entry.eid();
            if crate::ext_chain::reads_received_ext(entry.header)
                && !walk.clone().any(|later| later.eid() == identity)
            {
                return Some(entry);
            }
        }
    }

    #[cfg(not(all(
        feature = "session-slot",
        any(feature = "codec-init-body", feature = "codec-open-body")
    )))]
    fn next(&mut self) -> Option<Self::Item> {
        self.0.as_mut()?.next()
    }
}

/// The extension chain of a handshake message read where it lies (`ControlRead`): the view its
/// document read it as, walked again by a reader that takes every entry, and what the one walk of
/// the read found for the readers every build links (`ChainAnswers`), which no reader walks it
/// again for.
#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
#[derive(Clone, Copy)]
pub struct ReadChain<'a> {
    list: ReadList<'a>,
    // Kept where a reader of it is linked: an Init's patch and region, an Open's bound.
    #[cfg(any(
        feature = "codec-init-body",
        all(feature = "codec-open-body", feature = "handshake-regions")
    ))]
    answers: ChainAnswers<'a>,
}

#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
impl<'a> ReadChain<'a> {
    /// The chain of a message that hands none to the judgement.
    const EMPTY: Self = Self {
        list: None,
        #[cfg(any(
            feature = "codec-init-body",
            all(feature = "codec-open-body", feature = "handshake-regions")
        ))]
        answers: ChainAnswers::NONE,
    };

    /// Keep beside an Init's or an Open's chain what the one walk of its read found for its readers
    /// (`answers`), of which a build that links none of those readers keeps nothing.
    #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
    fn answered(&mut self, answers: ChainAnswers<'a>) {
        #[cfg(any(
            feature = "codec-init-body",
            all(feature = "codec-open-body", feature = "handshake-regions")
        ))]
        {
            self.answers = answers;
        }
        #[cfg(not(any(
            feature = "codec-init-body",
            all(feature = "codec-open-body", feature = "handshake-regions")
        )))]
        let _ = answers;
    }
}

/// What the one read of a handshake chain where it lies answers for the readers every build links
/// (`ext_admit::ChainAdmission`), found while the read judges the chain: of each
/// extension the last entry, as the readers of a held chain take the last and as upstream's
/// decoder does, whose arm for an extension assigns each entry it meets
/// (`commons/zenoh-codec/src/transport/init.rs` @ `ext_patch = p;`).
// Built only by the read of a handshake chain (`ext_admit::ChainAdmission`), so it is compiled
// where that read is.
#[cfg(all(
    feature = "codec-frame",
    feature = "session-unicast",
    any(
        feature = "codec-init-body",
        feature = "codec-open-body",
        feature = "codec-close",
        feature = "codec-keep-alive"
    )
))]
#[derive(Clone, Copy)]
pub(crate) struct ChainAnswers<'a> {
    /// An Init's patch level, `None` where no entry announces one.
    #[cfg(feature = "codec-init-body")]
    patch: Option<crate::extpatch::PatchLevel>,
    /// The bytes of an Init's region name, where they lie in the unit; judged as a name by the
    /// reader that asks.
    #[cfg(all(feature = "codec-init-body", feature = "handshake-regions"))]
    region: Option<&'a [u8]>,
    /// An Open's remote bound, or its refusal.
    #[cfg(all(feature = "codec-open-body", feature = "handshake-regions"))]
    bound: Option<Result<crate::extbound::Bound, crate::extbound::InvalidBound>>,
    _unit: core::marker::PhantomData<&'a ()>,
}

#[cfg(all(
    feature = "codec-frame",
    feature = "session-unicast",
    any(
        feature = "codec-init-body",
        feature = "codec-open-body",
        feature = "codec-close",
        feature = "codec-keep-alive"
    )
))]
impl<'a> ChainAnswers<'a> {
    /// The answers of a chain with no entry.
    pub(crate) const NONE: Self = Self {
        #[cfg(feature = "codec-init-body")]
        patch: None,
        #[cfg(all(feature = "codec-init-body", feature = "handshake-regions"))]
        region: None,
        #[cfg(all(feature = "codec-open-body", feature = "handshake-regions"))]
        bound: None,
        _unit: core::marker::PhantomData,
    };

    /// Take what `entry`, the next entry the read showed, as the read decoded it, answers of the
    /// patch level and the remote bound, in place of what an entry before it of the same extension
    /// answered. Each is a z64 of one identity, so an entry of another is passed by its header.
    pub(crate) fn note_shown(&mut self, entry: &wz_codecs::ext_entry::ExtEntryView<'_>) {
        #[cfg(any(
            feature = "codec-init-body",
            all(feature = "codec-open-body", feature = "handshake-regions")
        ))]
        {
            if !Self::answers(crate::ext_header::ext_eid(entry.header)) {
                return;
            }
            #[cfg(feature = "codec-init-body")]
            if let Some(patch) = crate::extpatch::patch_of_entry(entry) {
                self.patch = Some(patch);
            }
            #[cfg(all(feature = "codec-open-body", feature = "handshake-regions"))]
            if let Some(bound) = crate::extbound::bound_of_entry(entry) {
                self.bound = Some(bound);
            }
        }
        #[cfg(not(any(
            feature = "codec-init-body",
            all(feature = "codec-open-body", feature = "handshake-regions")
        )))]
        let _ = entry;
    }

    /// Whether an entry of the identity `eid` answers the patch level or the remote bound.
    #[cfg(any(
        feature = "codec-init-body",
        all(feature = "codec-open-body", feature = "handshake-regions")
    ))]
    const fn answers(eid: u8) -> bool {
        // Each identity is a bool of its own build, false where the build has no such entry, so
        // the function has one shape in every feature combination (a guard per identity left
        // `if .. { return true } false` where one of them was compiled out).
        #[cfg(feature = "codec-init-body")]
        let patch = eid
            == crate::ext_header::ext_eid(
                crate::extpatch::PATCH_EXT_ID | crate::ext_header::EXT_ENC_Z64,
            );
        #[cfg(not(feature = "codec-init-body"))]
        let patch = false;
        #[cfg(all(feature = "codec-open-body", feature = "handshake-regions"))]
        let bound = eid == crate::ext_header::ext_eid(crate::extbound::REMOTE_BOUND_EXT_HEADER);
        #[cfg(not(all(feature = "codec-open-body", feature = "handshake-regions")))]
        let bound = false;
        patch || bound
    }

    /// Take the region name `entry` carries, an entry of the chain's view, which the region's
    /// bytes outlive the read in.
    #[cfg(all(feature = "codec-init-body", feature = "handshake-regions"))]
    pub(crate) fn note_region(&mut self, entry: &wz_codecs::ext_entry::ExtEntryView<'a>) {
        if crate::extregion::is_region_entry(entry) {
            if let Some(region) = crate::ext_view::ExtEntryBytes::plain_zbuf_in(entry) {
                self.region = Some(region);
            }
        }
    }
}

/// The view of a [`ReadChain`]'s entries: an Init's or an Open's chain, whose entries one walk
/// reads, or none for a message that hands no chain to the judgement.
#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
type ReadList<'a> =
    Option<sce_forge_runtime::codec::ListView<'a, wz_codecs::ext_entry::ExtEntryWalk, 0>>;

/// The walk of a [`ReadChain`]'s entries, or none for no chain.
#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
type ReadChainIter<'a> =
    Option<sce_forge_runtime::codec::ListIter<'a, wz_codecs::ext_entry::ExtEntryWalk, 0>>;

impl InboundFrame {
    /// The extension chain the session's judgement reads beside [`Self::control_facts`]: an
    /// Init's or an Open's, and an empty one for any other message, whose chain the judgement
    /// reads only for its admission ([`Self::ext_admission`]).
    pub fn control_chain(&self) -> HeldChain<'_> {
        match self {
            #[cfg(feature = "codec-init-body")]
            InboundFrame::Init { extensions, .. } => HeldChain(extensions),
            #[cfg(feature = "codec-open-body")]
            InboundFrame::Open { extensions, .. } => HeldChain(extensions),
            _ => HeldChain(&[]),
        }
    }

    /// What the session's judgement reads of this message ([`ControlFacts`]).
    pub fn control_facts(&self) -> ControlFacts<'_> {
        match self {
            #[cfg(feature = "codec-init-body")]
            InboundFrame::Init { is_ack, body, .. } => ControlFacts::Init(InitFacts {
                is_ack: *is_ack,
                version: body.version,
                whatami: body.whatami(),
                zid: crate::session_zid::SessionZid::new(body.zid.as_slice()).ok(),
                s: body.s,
                cookie: body.cookie.as_option().map(|cookie| cookie.as_slice()),
            }),
            #[cfg(feature = "codec-open-body")]
            InboundFrame::Open { is_ack, body, .. } => ControlFacts::Open(OpenFacts {
                is_ack: *is_ack,
                lease: body.lease,
                initial_sn: body.initial_sn,
                cookie: body.cookie.as_option().map(|cookie| cookie.as_slice()),
            }),
            #[cfg(feature = "codec-close")]
            InboundFrame::Close {
                reason, session, ..
            } => ControlFacts::Close {
                reason: *reason,
                session: *session,
            },
            #[cfg(feature = "codec-keep-alive")]
            InboundFrame::KeepAlive { .. } => ControlFacts::KeepAlive,
            #[cfg(all(feature = "alloc", feature = "codec-frame"))]
            InboundFrame::Frame { .. } => ControlFacts::Data,
            #[cfg(all(feature = "alloc", feature = "reassembly"))]
            InboundFrame::Fragment { .. } => ControlFacts::Data,
            #[cfg(all(feature = "alloc", feature = "codec-join"))]
            InboundFrame::Join { .. } => ControlFacts::Unhandled,
            #[cfg(feature = "alloc")]
            InboundFrame::Oam { .. } => ControlFacts::Unhandled,
            #[cfg(feature = "alloc")]
            InboundFrame::Refused { .. } => ControlFacts::Unhandled,
            #[cfg(all(feature = "alloc", feature = "codec-frame"))]
            InboundFrame::Network { .. } => ControlFacts::Unhandled,
            InboundFrame::Unknown { .. } => ControlFacts::Unread(core::marker::PhantomData),
        }
    }
}

/// The admission rule ([`crate::ext_admit::judge_ext_chain`]) over the chain of a transport
/// message of id `mid`, as each reader of a received message keeps it.
// The union of the readers that call it, the decoded message's arms: the Frame, Fragment and Join
// variants exist only with `alloc`, so a slot profile with their codecs on carries no caller for it.
// The in-place reader of a control message judges its chain in the walk that reads it.
#[cfg(any(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close",
    feature = "codec-keep-alive",
    all(feature = "alloc", feature = "codec-frame"),
    all(feature = "alloc", feature = "reassembly"),
    all(feature = "alloc", feature = "codec-join")
))]
fn judge_transport_chain<C: crate::ext_chain::ChainHeaders + ?Sized>(
    rules: crate::ext_admit::ChainRules,
    mid: u8,
    chain: &C,
) -> crate::ext_admit::ExtAdmission {
    crate::ext_admit::judge_ext_chain(
        rules,
        crate::ext_admit::ExtCarrier::Transport(mid),
        chain.chain_headers(),
    )
}

/// R311y215 — project the QoS priority carried by a decoded Frame/Fragment ext
/// chain: the z64 `ext_qos` extension (id `0x1`, `crate::extqos::QOS_EXT_ID`)
/// packs the priority in the low 3 bits (zenoh transport `QoSType`,
/// `transport/mod.rs:268-286`). Returns [`Priority::DEFAULT`](crate::qos::Priority)
/// when no such ext is present — a pre-QoS frame, byte-identical to today. The
/// scan is feature-agnostic (wz reads whatever the peer sent); honoring vs
/// dropping a non-DEFAULT priority is the [`crate::drive`] admit seam's call.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
fn ext_qos_priority(extensions: &[ExtEntryOwned]) -> crate::qos::Priority {
    crate::ext_view::last_by_eid(extensions, crate::ext_header::network_eid::TRANSPORT_QOS)
        .and_then(qos_priority_of_entry)
        .unwrap_or(crate::qos::Priority::DEFAULT)
}

/// One entry's part in [`ext_qos_priority`]: the priority when the entry is the
/// transport QoS extension with its z64 body, `None` otherwise (and the scan
/// goes on). The QoS of a Frame/Fragment is `zextz64!(0x1, true)`, header
/// `0x31` (0x2 First / 0x3 Drop are Fragment-only unit exts), told by its
/// identity as upstream tells it; the z64 body carries the priority.
///
/// Over [`ExtEntryView`](crate::ext_view::ExtEntryView) so the owned chain and
/// one read where its message lies ([`InPlaceExtChain`]) answer by the same
/// rule.
// The union of its callers: the owned walk (`alloc`) and the in-place receive path.
#[cfg(all(
    feature = "codec-frame",
    any(
        feature = "alloc",
        all(
            feature = "storage-profile",
            any(feature = "session-unicast", wz_group_frames)
        )
    )
))]
fn qos_priority_of_entry<E: crate::ext_view::ExtEntryView>(
    ext: &E,
) -> Option<crate::qos::Priority> {
    if ext.eid() != crate::ext_header::network_eid::TRANSPORT_QOS {
        return None;
    }
    ext.zint()
        .map(|value| crate::qos::Priority::from_wire((value & 0x07) as u8))
}

/// What the receive path that does not copy a unit (`drive::dispatch_datagram`) keeps of a
/// `Frame`'s or a `Fragment`'s own extension chain, read where the message lies: the entries
/// the header's document keeps as its read decodes the chain (`transport_frame_header.scxml`,
/// `transport_fragment_header.scxml`, the last of each identity), projected by the rule the owned
/// chain is projected by ([`ext_qos_priority`],
/// [`crate::extfragment::FragmentMarkers::from_headers`]): the priority the QoS extension
/// carries, and the two chain-boundary markers of a Fragment. Fixed storage, so reading it
/// allocates nothing.
///
/// No verdict is kept: the head's read is judged as it reads the chain, and a chain a participant
/// must refuse ends the read with its refusal ([`frame_head_in_place`]).
///
/// One difference from the owned decode, by construction: an entry is read and
/// never owned, so an entry whose body the fixed bounded backing could not own
/// is not a refusal here. No such body is acted on: the QoS value is a z64 and
/// the markers are unit extensions.
#[cfg(all(
    feature = "codec-frame",
    feature = "storage-profile",
    any(feature = "session-unicast", wz_group_frames)
))]
#[derive(Debug, Clone, Copy)]
pub(crate) struct InPlaceExtChain {
    #[cfg(feature = "reassembly")]
    markers: crate::extfragment::FragmentMarkers,
    priority: crate::qos::Priority,
}

#[cfg(all(
    feature = "codec-frame",
    feature = "storage-profile",
    any(feature = "session-unicast", wz_group_frames)
))]
impl InPlaceExtChain {
    /// What a Frame's head kept of its chain.
    #[inline(always)]
    fn of_frame(view: &wz_codecs::transport_frame_header::TransportFrameHeaderView<'_>) -> Self {
        Self {
            #[cfg(feature = "reassembly")]
            markers: crate::extfragment::FragmentMarkers::NONE,
            priority: kept_qos_priority(view.qos.as_option()),
        }
    }

    /// What a Fragment's head kept of its chain.
    #[cfg(feature = "reassembly")]
    #[inline(always)]
    fn of_fragment(
        view: &wz_codecs::transport_fragment_header::TransportFragmentHeaderView<'_>,
    ) -> Self {
        Self {
            markers: crate::extfragment::FragmentMarkers {
                first: view.first.is_some(),
                dropped: view.drop.is_some(),
            },
            priority: kept_qos_priority(view.qos.as_option()),
        }
    }

    /// The priority the chain's QoS extension carries,
    /// [`Priority::DEFAULT`](crate::qos::Priority) when it has none.
    pub(crate) fn priority(&self) -> crate::qos::Priority {
        self.priority
    }

    /// The chain-boundary markers the chain carries.
    #[cfg(feature = "reassembly")]
    pub(crate) fn markers(&self) -> crate::extfragment::FragmentMarkers {
        self.markers
    }
}

/// The priority of the QoS entry a head's view kept, [`Priority::DEFAULT`](crate::qos::Priority)
/// where it kept none: [`ext_qos_priority`]'s rule over the entry the document picked.
#[cfg(all(
    feature = "codec-frame",
    feature = "storage-profile",
    any(feature = "session-unicast", wz_group_frames)
))]
fn kept_qos_priority(qos: Option<&wz_codecs::ext_entry::ExtEntryView<'_>>) -> crate::qos::Priority {
    qos.and_then(qos_priority_of_entry)
        .unwrap_or(crate::qos::Priority::DEFAULT)
}

/// Parse a single transport-message frame from `bytes`.
///
/// The first byte carries `(flags<<5) | mid` — the low 5 bits are
/// the message ID, the high 3 bits are the per-MID flag set + the
/// shared Z flag (`0x80`) for the ext chain. R68a baseline decodes
/// the body via the wz codec set and reports the Z flag via
/// `has_ext`; the ext-chain bytes themselves are left in the
/// trailing portion of `bytes` for R68c to consume.
///
/// R311g1 — `has_ext` / `cursor` are conditionally bound via
/// `#[cfg(any(feature = "codec-init-body", ..))]` matching the union
/// of feature predicates of the dispatch arms below. A build with
/// every codec feature off elides both bindings entirely, leaving
/// only the Unknown fall-through arm.
pub fn parse_inbound(bytes: &[u8]) -> Result<InboundFrame, InboundParseError> {
    parse_inbound_consuming(bytes).map(|(frame, _)| frame)
}

/// R311y631 (§1.2b) — the same decode, told how many bytes it ATE.
///
/// # Why the length has to come out
///
/// One framing unit is not one transport message. Both reference
/// implementations decode a *batch*: zenoh reads `while !batch.is_empty()`
/// on the multicast datagram path
/// (`zenoh-transport-1.5.0/src/multicast/rx.rs:287`) and on the unicast
/// stream path (`.../unicast/universal/rx.rs:220`), and pico keeps the
/// residue of a datagram in its own buffer and decodes the NEXT message out
/// of it without reading a new datagram at all
/// (`vendor/zenoh-pico/src/transport/multicast/rx.c:68-77`, advancing the read
/// position by exactly what one message consumed at `:99`). A reader that
/// decodes the front of a framing unit and stops is therefore not reading a
/// stricter dialect — it is dropping messages both peers would have processed.
///
/// The consumed length is the only thing a caller needs to walk to the next
/// message, and it is knowable only here: it is where the cursor stopped, and
/// the cursor is this function's local.
///
/// # What `0` means
///
/// `Ok((InboundFrame::Unknown { .. }, 0))` is NOT "an empty message". It is
/// *this decoder cannot say where that message ends* — an unrecognised MID has
/// no length this build knows how to skip — so a caller walking a batch must
/// stop and report the rest as unaccounted rather than guess a boundary.
/// `InboundFrame::Frame` and `Fragment` legitimately return `bytes.len()`. A
/// `Fragment`'s payload is the rest of its unit (upstream reads it as
/// `reader.read_zslice(reader.remaining())`). A `Frame`'s records end where a
/// message that is not a network one begins, which only a walk of the records
/// finds (`commons/zenoh-codec/src/transport/frame.rs` @ `reader.rewind(mark);`):
/// the payload handed out here is the tail of the unit, and the reader of the
/// batch cuts it where the walk ended and reads on from there.
///
/// A handshake chain the fixed profile keeps a bounded part of is judged as it is read, by the
/// build's rules ([`ChainRules::BUILD`](crate::ext_admit::ChainRules::BUILD)): this is the read
/// of a reader with no session. A session reads by its own (`parse_inbound_consuming_under`).
pub fn parse_inbound_consuming(bytes: &[u8]) -> Result<(InboundFrame, usize), InboundParseError> {
    parse_inbound_consuming_under(crate::ext_admit::ChainRules::BUILD, bytes)
}

/// [`parse_inbound_consuming`] of a session, which judges what it judges as it reads by
/// `rules`, its link's ([`crate::session_init_params::LinkRxConf::chain_rules`]).
pub(crate) fn parse_inbound_consuming_under(
    rules: crate::ext_admit::ChainRules,
    bytes: &[u8],
) -> Result<(InboundFrame, usize), InboundParseError> {
    // Returned where it lies: the frame is not moved into a second `Ok`.
    #[cfg(feature = "alloc")]
    let parsed = parse_unit(rules, bytes, None);
    #[cfg(not(feature = "alloc"))]
    let parsed = parse_unit(rules, bytes);
    if let Ok((frame, _)) = &parsed {
        refuse_unnamed_node(frame)?;
    }
    parsed
}

/// [`parse_inbound_consuming`] for a reader that observes a link and takes part
/// in nothing: a message that names a zid no node has is read and handed back,
/// so that a capture of a peer that sends one still reads past it, and the
/// reader reports [`InboundFrame::names_no_zid`] on its row. Every participant's
/// read refuses the same message ([`InboundParseError::InvalidZid`]).
pub fn parse_inbound_observed(bytes: &[u8]) -> Result<(InboundFrame, usize), InboundParseError> {
    // An observer judges by no session's rules.
    #[cfg(feature = "alloc")]
    {
        parse_unit(crate::ext_admit::ChainRules::BUILD, bytes, None)
    }
    #[cfg(not(feature = "alloc"))]
    {
        parse_unit(crate::ext_admit::ChainRules::BUILD, bytes)
    }
}

/// A participant's refusal of a message that names no node: an Init or a JOIN whose zid no node
/// has, then one whose role is none of the three ([`refuse_undefined_role`]). zenoh's
/// decoder reads the bytes of an id and refuses the message when they are not a
/// non-zero id of at most sixteen bytes
/// (`commons/zenoh-codec/src/core/zenohid.rs` @
/// `ZenohIdProto::try_from(&id[..size]).map_err(|_| DidntRead)`), so every zid a
/// session records of a peer is a [`crate::session_zid::SessionZid`].
fn refuse_unnamed_node(frame: &InboundFrame) -> Result<(), InboundParseError> {
    if let Some(refused) = frame.names_no_zid() {
        return Err(InboundParseError::InvalidZid(refused));
    }
    match frame {
        #[cfg(feature = "codec-init-body")]
        InboundFrame::Init { body, .. } => refuse_undefined_role(body.whatami()),
        #[cfg(all(feature = "alloc", feature = "codec-join"))]
        InboundFrame::Join { body, .. } => refuse_undefined_role(body.whatami()),
        _ => Ok(()),
    }
}

/// [`parse_inbound_consuming`] over a unit that can be SHARED: a
/// `InboundFrame::Frame`'s payload is a range of `unit` rather than a copy of
/// it, so on a lent unit (see [`RxBytes::lend`]) the payload and the messages
/// later decoded out of it are all references to the one storage the link read
/// into.
///
/// The decode runs over `unit`'s own bytes, which is what makes a range of them
/// recognisable as part of `unit`; handing in a copy of the frame would decode
/// correctly and share nothing. On an owned unit the payload is a copy, which is
/// exactly what [`parse_inbound_consuming`] does, so a caller that has not made
/// its unit lent loses nothing by calling this.
#[cfg(feature = "alloc")]
pub fn parse_inbound_consuming_in(
    unit: &RxBytes,
) -> Result<(InboundFrame, usize), InboundParseError> {
    let parsed = parse_unit(
        crate::ext_admit::ChainRules::BUILD,
        unit.as_slice(),
        Some(unit),
    );
    if let Ok((frame, _)) = &parsed {
        refuse_unnamed_node(frame)?;
    }
    parsed
}

/// [`parse_inbound_consuming`] that writes the message into `out` and returns where it ended:
/// the session's receive, which keeps the message in one slot of its own frame and lends it to
/// each step that reads it (see `parse_unit_into`). What is judged as it is read is judged by
/// `rules`, the session's (`parse_inbound_consuming_under`).
pub fn parse_inbound_consuming_into(
    rules: crate::ext_admit::ChainRules,
    bytes: &[u8],
    out: &mut InboundFrame,
) -> Result<usize, InboundParseError> {
    #[cfg(feature = "alloc")]
    let used = parse_unit_into(rules, bytes, None, out)?;
    #[cfg(not(feature = "alloc"))]
    let used = parse_unit_into(rules, bytes, out)?;
    refuse_unnamed_node(out)?;
    Ok(used)
}

/// The owned entries of a Frame's or a Fragment's own extension chain, read where the head's SN
/// ends ([`decode_frame_head`], [`decode_fragment_head`]) to the entry whose `Z` flag is clear
/// when `present` (the header's `Z` flag) and empty otherwise, the cursor left past it. Every
/// entry is kept, so the chain is not judged here: the decoded message is, by
/// [`InboundFrame::ext_admission`]. The whole chain is checked as the document checks it before
/// an entry is kept, so a chain the document refuses is refused with its error even where keeping
/// an earlier entry would refuse it too.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
fn read_owned_chain(
    cursor: &mut SceCursor<'_>,
    present: bool,
) -> Result<Vec<ExtEntryOwned>, InboundParseError> {
    use sce_forge_runtime::codec::{Bounded, ListView};
    use wz_codecs::ext_entry::{ExtEntryView, ExtEntryWalk};
    if !present {
        return Ok(Vec::new());
    }
    let rest = cursor.peek_slice(cursor.remaining())?;
    let mut count: u32 = 0;
    loop {
        let entry = ExtEntryView::decode(cursor)?;
        // An entry is a byte at least, so no unit holds `u32::MAX` of them.
        count = count.saturating_add(1);
        if !entry.z() {
            break;
        }
    }
    let list: ListView<'_, ExtEntryWalk, 0> = ListView::new(rest, count, []);
    let chain: Bounded<_, { usize::MAX }, 1> =
        Bounded::new(list).ok_or(CodecError::TooManyElements)?;
    crate::ext_chain::collect_ext_chain(crate::ext_view::walked(Some(&chain)))
}

/// What a `Frame` says about itself before its payload: the fields of
/// [`InboundFrame::Frame`] that are not the payload, with its own extension
/// chain as `C`: the owned entries the decoded `Frame` reports, or the
/// [`InPlaceExtChain`] a frame read where it lies keeps.
// Built by [`decode_frame_head`] and [`frame_head_in_place`], so gated as they are.
#[cfg(all(
    feature = "codec-frame",
    any(
        feature = "alloc",
        all(
            feature = "storage-profile",
            any(feature = "session-unicast", wz_group_frames)
        )
    )
))]
#[derive(Debug)]
pub(crate) struct FrameHead<C> {
    pub(crate) reliable: bool,
    pub(crate) sn: u64,
    /// Read only into an owned outcome, which the heap profile alone delivers.
    #[cfg(feature = "alloc")]
    pub(crate) has_ext: bool,
    pub(crate) chain: C,
}

// The in-place receive path's helpers live where its one caller does: the
// unicast drive (`drive`, gated on `alloc` and `session-unicast`).
#[cfg(all(
    feature = "codec-frame",
    feature = "storage-profile",
    any(feature = "session-unicast", wz_group_frames)
))]
impl FrameHead<InPlaceExtChain> {
    /// The priority the frame's QoS extension carries.
    pub(crate) fn priority(&self) -> crate::qos::Priority {
        self.chain.priority()
    }
}

/// Decode the `Frame` at the front of `unit` up to its payload, and the offset
/// in `unit` at which the payload starts: the header, the SN and the extension
/// chain the Z flag announces, read by the header's document
/// (`sources/codecs/transport_frame_header.scxml`), every entry of the chain owned. The
/// payload is the rest of the unit; where its network messages end is the
/// reader of the batch's to find (L5). The decode of [`parse_inbound_consuming_in`]'s `Frame`
/// arm (the payload taken as a range or a copy); a head read where it lies is
/// [`frame_head_in_place`]'s.
#[cfg(all(feature = "codec-frame", feature = "alloc"))]
fn decode_frame_head(
    unit: &[u8],
) -> Result<(FrameHead<Vec<ExtEntryOwned>>, usize), InboundParseError> {
    // The fields in the document's order and with its errors
    // (`TransportFrameHeaderView::decode_into`); the chain is read by its own form, so an
    // entry is decoded once and not again to keep it.
    let mut cursor = SceCursor::new(unit);
    let header = cursor.peek_u8()?;
    cursor.advance(1)?;
    let sn = cursor.read_vle_u64()?;
    let chain = read_owned_chain(&mut cursor, (header & wire_const::FLAG_T_Z) != 0)?;
    let head = FrameHead {
        reliable: (header & wire_const::FLAG_T_FRAME_R) != 0,
        sn,
        has_ext: (header & wire_const::FLAG_T_Z) != 0,
        chain,
    };
    Ok((head, unit.len().saturating_sub(cursor.remaining())))
}

/// The `Frame` at the front of `unit`, decoded up to its payload, and the
/// offset in `unit` at which the payload starts. `None` when the unit does
/// not begin with a `Frame`.
///
/// For a receive path that reads the payload where the unit lies, record by
/// record, instead of taking it as an [`RxBytes`]: nothing is copied and
/// nothing is shared. A `Frame` consumes the rest of its unit, so the payload
/// is `unit[offset..]`.
#[cfg(all(
    feature = "codec-frame",
    feature = "storage-profile",
    any(feature = "session-unicast", wz_group_frames)
))]
pub(crate) fn parse_frame_in_place(
    rules: crate::ext_admit::ChainRules,
    unit: &[u8],
) -> Option<Result<(FrameHead<InPlaceExtChain>, usize), InboundParseError>> {
    let header = *unit.first()?;
    if header & 0x1F != wire_const::T_MID_FRAME {
        return None;
    }
    Some(frame_head_in_place(rules, unit))
}

/// [`parse_frame_in_place`] of a unit whose header its reader has read already and found to name
/// a `Frame`: the session's receive reads a unit's message id once and hands it on by it. The
/// head is read by its document's view under `rules`, the chain judged as the read decodes it:
/// a chain a participant must refuse ends the read with the refusal
/// ([`crate::ext_admit::ExtAdmission::refusal`]), as zenoh's decode of a Frame refuses it, and
/// what the head keeps of an admitted chain is what the view kept ([`InPlaceExtChain`]).
#[cfg(all(
    feature = "codec-frame",
    feature = "storage-profile",
    any(feature = "session-unicast", wz_group_frames)
))]
pub(crate) fn frame_head_in_place(
    rules: crate::ext_admit::ChainRules,
    unit: &[u8],
) -> Result<(FrameHead<InPlaceExtChain>, usize), InboundParseError> {
    use wz_codecs::transport_frame_header::TransportFrameHeaderView;
    let mut cursor = SceCursor::new(unit);
    let mut view = TransportFrameHeaderView::default();
    let mut hook = crate::ext_admit::transport_read_hook(rules, wire_const::T_MID_FRAME);
    let read = hook.read(&mut cursor, |reader, hook| {
        TransportFrameHeaderView::read_into_with(reader, &mut view, hook)
    });
    hook.admitted(read)?;
    let head = FrameHead {
        reliable: view.r(),
        sn: view.sn,
        #[cfg(feature = "alloc")]
        has_ext: view.z(),
        chain: InPlaceExtChain::of_frame(&view),
    };
    Ok((head, unit.len().saturating_sub(cursor.remaining())))
}

/// The head of the `Frame` at the front of `unit` that carries no chain, and where its payload
/// starts: the head [`frame_head_in_place`] answers of it. `None` for any other unit and for one
/// whose head does not decode, which that read says the error of.
#[cfg(all(
    feature = "codec-frame",
    feature = "storage-profile",
    feature = "session-unicast",
    wz_group_walk
))]
#[inline(always)]
pub(crate) fn bare_frame_head(unit: &[u8]) -> Option<(FrameHead<InPlaceExtChain>, usize)> {
    let mut cursor = SceCursor::new(unit);
    let header = cursor.peek_u8().ok()?;
    if header & (0x1F | wire_const::FLAG_T_Z) != wire_const::T_MID_FRAME {
        return None;
    }
    cursor.advance(1).ok()?;
    let sn = cursor.read_vle_u64().ok()?;
    let head = FrameHead {
        reliable: (header & wire_const::FLAG_T_FRAME_R) != 0,
        sn,
        #[cfg(feature = "alloc")]
        has_ext: false,
        chain: InPlaceExtChain {
            #[cfg(feature = "reassembly")]
            markers: crate::extfragment::FragmentMarkers::NONE,
            priority: crate::qos::Priority::DEFAULT,
        },
    };
    Some((head, unit.len().saturating_sub(cursor.remaining())))
}

/// What a `Fragment` says about itself before its payload, with its own
/// extension chain as `C`: the owned entries [`InboundFrame::Fragment`]
/// reports, or the [`InPlaceExtChain`] a fragment read where it lies keeps.
// Built only by `decode_fragment_head` and `fragment_head_in_place`, so it exists exactly
// where they do: a build that reassembles but neither owns a heap nor runs a session has
// no receive path that reads a fragment.
#[cfg(all(
    feature = "reassembly",
    any(feature = "alloc", feature = "session-unicast", wz_group_frames)
))]
#[derive(Debug)]
pub(crate) struct FragmentHead<C> {
    pub(crate) reliable: bool,
    pub(crate) sn: u64,
    pub(crate) more: bool,
    /// Read into an owned outcome (the heap profile's) and by the unicast receive path.
    #[cfg_attr(
        not(any(feature = "alloc", feature = "session-unicast")),
        allow(dead_code)
    )]
    pub(crate) has_ext: bool,
    pub(crate) chain: C,
}

/// Decode the `Fragment` at the front of `unit` up to its payload, and the
/// offset in `unit` at which the payload starts: the header (R, M, Z), the SN
/// and the extension chain, read by the header's document
/// (`sources/codecs/transport_fragment_header.scxml`), every entry of the chain owned.
/// The payload runs to the end of the unit. The decode of [`parse_inbound_consuming`]'s
/// `Fragment` arm (payload copied), as [`decode_frame_head`] is for a `Frame`; a head read where
/// it lies is [`fragment_head_in_place`]'s.
#[cfg(all(feature = "reassembly", feature = "alloc"))]
fn decode_fragment_head(
    unit: &[u8],
) -> Result<(FragmentHead<Vec<ExtEntryOwned>>, usize), InboundParseError> {
    // As [`decode_frame_head`] reads a Frame's, by the fragment header's document
    // (`TransportFragmentHeaderView::decode_into`).
    let mut cursor = SceCursor::new(unit);
    let header = cursor.peek_u8()?;
    cursor.advance(1)?;
    let sn = cursor.read_vle_u64()?;
    let chain = read_owned_chain(&mut cursor, (header & wire_const::FLAG_T_Z) != 0)?;
    let head = FragmentHead {
        reliable: (header & wire_const::FLAG_T_FRAGMENT_R) != 0,
        sn,
        more: (header & wire_const::FLAG_T_FRAGMENT_M) != 0,
        has_ext: (header & wire_const::FLAG_T_Z) != 0,
        chain,
    };
    Ok((head, unit.len().saturating_sub(cursor.remaining())))
}

/// The piece the `Fragment` at the front of `unit` carries, where it lies: the
/// tail [`parse_inbound_observed`] copies into the `Fragment` it answers.
/// `None` when no `Fragment` stands there.
#[cfg(all(
    feature = "reassembly",
    feature = "alloc",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close",
    feature = "codec-frame"
))]
pub(crate) fn fragment_piece(unit: &[u8]) -> Option<&[u8]> {
    if unit.first()? & 0x1F != wire_const::T_MID_FRAGMENT {
        return None;
    }
    let (_, payload_at) = decode_fragment_head(unit).ok()?;
    unit.get(payload_at..)
}

#[cfg(all(
    feature = "reassembly",
    any(feature = "session-unicast", wz_group_frames)
))]
impl FragmentHead<InPlaceExtChain> {
    /// The priority the fragment's QoS extension carries: the third part of
    /// its chain key.
    pub(crate) fn priority(&self) -> crate::qos::Priority {
        self.chain.priority()
    }

    /// The chain-boundary markers the fragment carries.
    pub(crate) fn markers(&self) -> crate::extfragment::FragmentMarkers {
        self.chain.markers()
    }
}

/// The `Fragment` at the front of `unit`, decoded up to its payload with its
/// extension chain read in place, and the offset in `unit` at which the payload
/// starts. `None` when the unit does not begin with a `Fragment`.
///
/// For the receive path that stages a fragment's payload into its reassembly
/// slot from where the unit lies ([`parse_frame_in_place`]'s twin): nothing is
/// copied and nothing is allocated to read the head. A `Fragment` consumes the
/// rest of its unit, so the payload is `unit[offset..]`.
#[cfg(all(
    feature = "reassembly",
    any(feature = "session-unicast", wz_group_frames)
))]
pub(crate) fn parse_fragment_in_place(
    rules: crate::ext_admit::ChainRules,
    unit: &[u8],
) -> Option<Result<(FragmentHead<InPlaceExtChain>, usize), InboundParseError>> {
    let header = *unit.first()?;
    if header & 0x1F != wire_const::T_MID_FRAGMENT {
        return None;
    }
    Some(fragment_head_in_place(rules, unit))
}

/// [`parse_fragment_in_place`] of a unit whose header its reader has read already and found to
/// name a `Fragment`: the session's receive reads a unit's message id once and hands it on by it.
/// Read and judged as [`frame_head_in_place`] reads a Frame's head: a chain a participant must
/// refuse ends the read with the refusal, as zenoh's decode of a fragment refuses it.
#[cfg(all(
    feature = "reassembly",
    any(feature = "session-unicast", wz_group_frames)
))]
// Out of line: the unicast and the group reads each inlined the head's parse.
#[inline(never)]
pub(crate) fn fragment_head_in_place(
    rules: crate::ext_admit::ChainRules,
    unit: &[u8],
) -> Result<(FragmentHead<InPlaceExtChain>, usize), InboundParseError> {
    use wz_codecs::transport_fragment_header::TransportFragmentHeaderView;
    let mut cursor = SceCursor::new(unit);
    let mut view = TransportFragmentHeaderView::default();
    let mut hook = crate::ext_admit::transport_read_hook(rules, wire_const::T_MID_FRAGMENT);
    let read = hook.judged(&mut cursor, |cursor, hook| {
        TransportFragmentHeaderView::decode_with(cursor, &mut view, hook)
    });
    hook.admitted(read)?;
    let head = FragmentHead {
        reliable: view.r(),
        sn: view.sn,
        more: view.m(),
        has_ext: view.z(),
        chain: InPlaceExtChain::of_fragment(&view),
    };
    Ok((head, unit.len().saturating_sub(cursor.remaining())))
}

/// The conduit and channel a `Frame` or a `Fragment` at the front of a unit was numbered on, and
/// its sequence number: what a transmitter that holds a frame it wrote reads back off it
/// ([`frame_lane`]).
#[cfg(all(
    feature = "codec-frame",
    feature = "storage-profile",
    feature = "session-unicast"
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameLane {
    /// The priority its QoS extension carries, [`Priority::DEFAULT`](crate::qos::Priority) when
    /// it carries none.
    pub priority: crate::qos::Priority,
    /// Whether it rides the reliable channel.
    pub reliable: bool,
    /// Its sequence number as written.
    pub sn: u64,
}

/// The lane of the `Frame` or `Fragment` at the front of `unit`, read by the head decodes the
/// receive path reads a unit with, so the layout a writer writes is read here and nowhere else.
/// `None` for a unit that begins with neither, or whose head does not decode; a fragment is read
/// only where the build reassembles (`reassembly`), the one build that writes one.
#[cfg(all(
    feature = "codec-frame",
    feature = "storage-profile",
    feature = "session-unicast"
))]
pub fn frame_lane(unit: &[u8]) -> Option<FrameLane> {
    // The lane is read off the head; the verdict on its chain is not asked.
    let rules = crate::ext_admit::ChainRules::BUILD;
    if let Some(head) = parse_frame_in_place(rules, unit) {
        let (head, _) = head.ok()?;
        return Some(FrameLane {
            priority: head.priority(),
            reliable: head.reliable,
            sn: head.sn,
        });
    }
    #[cfg(feature = "reassembly")]
    if let Some(head) = parse_fragment_in_place(rules, unit) {
        let (head, _) = head.ok()?;
        return Some(FrameLane {
            priority: head.priority(),
            reliable: head.reliable,
            sn: head.sn,
        });
    }
    None
}

#[cfg(all(
    test,
    feature = "codec-frame",
    feature = "storage-profile",
    feature = "session-unicast"
))]
mod frame_lane_tests {
    use super::{frame_lane, FrameLane};
    use crate::qos::Priority;

    /// A reliable Frame's lane is its header's channel and its VLE sequence number, on the
    /// default priority when it carries no QoS extension. Turned red by a read of the wrong flag
    /// or of the SN's bytes as anything but the VLE.
    #[test]
    fn a_frame_is_read_as_its_head_says() {
        assert_eq!(
            frame_lane(&[0x25, 0x07, 0xAA, 0xBB]),
            Some(FrameLane {
                priority: Priority::DEFAULT,
                reliable: true,
                sn: 7,
            })
        );
        assert_eq!(
            frame_lane(&[0x05, 0x80, 0x01, 0xAA]),
            Some(FrameLane {
                priority: Priority::DEFAULT,
                reliable: false,
                sn: 0x80,
            }),
            "a best-effort frame whose SN takes two bytes"
        );
    }

    /// A unit that is not a Frame or a Fragment, and one cut inside its SN, have no lane. Turned
    /// red by a lane read off a JOIN or off a head that does not decode.
    #[test]
    fn a_unit_that_is_no_frame_has_no_lane() {
        assert_eq!(frame_lane(&[0x07, 0x00]), None, "a JOIN's header");
        assert_eq!(frame_lane(&[0x25, 0x80]), None, "an SN cut short");
        assert_eq!(frame_lane(&[]), None);
    }

    /// A frame's QoS extension names its priority. Turned red by a lane that ignores the chain.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn a_frame_names_its_priority_by_its_qos_extension() {
        let lane = frame_lane(&[0x80 | 0x25, 0x03, 0x31, 0x02, 0xAA]);
        assert_eq!(
            lane,
            Some(FrameLane {
                priority: Priority::from_wire(2),
                reliable: true,
                sn: 3,
            })
        );
    }

    /// A Fragment's lane is read as a Frame's. Turned red by a fragment read as no frame.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_fragment_is_read_as_its_head_says() {
        assert_eq!(
            frame_lane(&[0x06 | 0x40 | 0x20, 0x09, 0xAA]),
            Some(FrameLane {
                priority: Priority::DEFAULT,
                reliable: true,
                sn: 9,
            })
        );
    }
}

/// The one decode behind [`parse_inbound_consuming`] and
/// [`parse_inbound_consuming_in`]. `origin`, when there is one, is the
/// [`RxBytes`] that `bytes` was taken from, and is only consulted by the arm
/// whose payload is a tail of the unit (`Frame`).
///
/// Out of line, for the stack: a handshake body is read into a few temporaries (the borrowed
/// body, its owned form, the extension chain and the `Result` it comes back in, each hundreds of
/// bytes on the fixed profile) before the frame is built. Inlined into the dispatch of a unit
/// those slots stay live while the session machine runs on the frame the parse returned, so
/// they add to the deepest point of the stack; as a function of its own they are gone when it
/// returns, and only the 720 bytes of its result stay.
///
/// The message is written into `out`, where the caller keeps it, and what is returned is where
/// it ended: a message of 720 bytes handed back by value is a copy of it in every frame it passes
/// through (the arm that builds it, this function, the one that decodes the unit, the one that
/// judges it), and the handshake's parse is the deepest path of the fixed-memory client's stack.
/// `out` is left as it was when the unit does not decode and as far decoded as it got when a
/// chain is not kept (a handshake chain past the bound, or a heap chain that does not decode).
#[inline(never)]
fn parse_unit_into(
    // Read by the parse of every message this build decodes; a build that decodes none has no
    // chain to judge.
    #[cfg_attr(
        not(any(
            feature = "alloc",
            feature = "codec-init-body",
            feature = "codec-open-body",
            feature = "codec-close",
            feature = "codec-keep-alive"
        )),
        allow(unused_variables)
    )]
    rules: crate::ext_admit::ChainRules,
    bytes: &[u8],
    #[cfg(feature = "alloc")] origin: Option<&RxBytes>,
    out: &mut InboundFrame,
) -> Result<usize, InboundParseError> {
    #[cfg(feature = "alloc")]
    debug_assert!(
        origin.is_none_or(|o| core::ptr::eq(o.as_slice(), bytes)),
        "the origin of a decode is the very bytes being decoded"
    );
    let header = *bytes.first().ok_or(InboundParseError::Empty)?;
    let mid = header & 0x1F;
    // Every message below is read whole, header included, by its document or
    // by the document of its header, in a function of its own.
    //
    // The dispatch itself stays here: a document's variant on the masked id
    // reaches an arm for every tag, while upstream refuses an id it does not
    // know (`commons/zenoh-codec/src/transport/mod.rs` @
    // `impl<W> WCodec<&TransportMessage, &mut W> for Zenoh080`). Masked dispatch
    // with that refusal is what SCE ADR 0100 proposes; it is not in the pinned
    // language, so the batch of transport messages waits on it.
    match mid {
        #[cfg(feature = "codec-init-body")]
        wire_const::T_MID_INIT => parse_init(rules, bytes, out),
        #[cfg(feature = "codec-open-body")]
        wire_const::T_MID_OPEN => parse_open(rules, bytes, out),
        #[cfg(feature = "codec-close")]
        wire_const::T_MID_CLOSE => parse_close(rules, bytes, out),
        #[cfg(all(feature = "alloc", feature = "codec-frame"))]
        wire_const::T_MID_FRAME => {
            let (head, payload_at) = decode_frame_head(bytes)?;
            // The payload is the tail of the unit. With an origin it is a range
            // of it (a second reference to the storage when the unit is lent);
            // without one it is a copy, as it was before there was a choice.
            let payload = match origin {
                Some(unit) => unit
                    .subslice(payload_at..bytes.len())
                    .ok_or(InboundParseError::Codec(CodecError::NeedMoreBytes))?,
                None => RxBytes::from(
                    bytes
                        .get(payload_at..)
                        .ok_or(InboundParseError::Codec(CodecError::NeedMoreBytes))?
                        .to_vec(),
                ),
            };
            let FrameHead {
                reliable,
                sn,
                has_ext,
                chain: extensions,
            } = head;
            let priority = ext_qos_priority(&extensions);
            *out = InboundFrame::Frame {
                reliable,
                sn,
                payload,
                has_ext,
                extensions,
                priority,
            };
            Ok(bytes.len())
        }
        #[cfg(all(feature = "alloc", feature = "reassembly"))]
        wire_const::T_MID_FRAGMENT => {
            // The head mirrors a Frame's: the SN and the Z-gated chain after the
            // header, whose R (reliable) and M (more) bits are the flags; the
            // payload is the tail of the unit.
            let (
                FragmentHead {
                    reliable,
                    sn,
                    more,
                    has_ext,
                    chain: extensions,
                },
                payload_at,
            ) = decode_fragment_head(bytes)?;
            // The head was read from the unit, so its end is within it.
            let payload = bytes
                .get(payload_at..)
                .ok_or(InboundParseError::Codec(CodecError::NeedMoreBytes))?
                .to_vec();
            let priority = ext_qos_priority(&extensions);
            // R311y578 — project the chain-boundary markers BEFORE the ext
            // chain moves into the variant. Both are unit exts in the
            // Fragment's own id space (0x2 First / 0x3 Drop); the projector
            // matches on extension identity, so the z64 `ext_qos` at 0x1
            // above is never mistaken for one.
            let markers = crate::extfragment::project_markers(&extensions);
            *out = InboundFrame::Fragment {
                reliable,
                sn,
                more,
                payload,
                has_ext,
                extensions,
                priority,
                markers,
            };
            Ok(bytes.len())
        }
        #[cfg(feature = "codec-keep-alive")]
        wire_const::T_MID_KEEP_ALIVE => decode_keep_alive(rules, bytes, out),
        // R311y605 — the MULTICAST peer announcement, and the transport OAM: a participant
        // acts on nothing either says, so its receive reads each to its end where it lies and
        // keeps nothing of it. The observer's read decodes them whole (`parse_unit`).
        #[cfg(all(feature = "alloc", feature = "codec-join"))]
        wire_const::T_MID_JOIN => {
            let mut cursor = SceCursor::new(bytes);
            let mut hook = crate::ext_admit::transport_read_hook(rules, mid);
            refuse_undefined_role(
                pass_join(&mut cursor, &mut hook).map_err(|error| hook.named(error))?,
            )?;
            *out = InboundFrame::Refused { mid };
            Ok(bytes.len().saturating_sub(cursor.remaining()))
        }
        #[cfg(feature = "alloc")]
        wire_const::T_MID_OAM => {
            let mut cursor = SceCursor::new(bytes);
            let mut hook = crate::ext_admit::transport_read_hook(rules, mid);
            pass_oam(&mut cursor, &mut hook).map_err(|error| hook.named(error))?;
            *out = InboundFrame::Refused { mid };
            Ok(bytes.len().saturating_sub(cursor.remaining()))
        }
        // Zero: see the `# What `0` means` section on this function.
        other => {
            *out = InboundFrame::Unknown { mid: other };
            Ok(0)
        }
    }
}

/// [`parse_unit_into`] for a caller that wants the message as a value: the public decoders
/// ([`parse_inbound_consuming`] and its shared-unit twin), whose callers are tests and the
/// profiles with a heap, and whose own frame holds the message.
#[inline(never)]
fn parse_unit(
    rules: crate::ext_admit::ChainRules,
    bytes: &[u8],
    #[cfg(feature = "alloc")] origin: Option<&RxBytes>,
) -> Result<(InboundFrame, usize), InboundParseError> {
    // A JOIN and a transport OAM are decoded whole here, for the reader that shows them; the
    // session's receive reads them where they lie (`parse_unit_into`).
    #[cfg(feature = "alloc")]
    {
        let mid = bytes.first().map(|header| header & 0x1F);
        #[cfg(feature = "codec-join")]
        if mid == Some(wire_const::T_MID_JOIN) {
            return decode_join_message(bytes);
        }
        if mid == Some(wire_const::T_MID_OAM) {
            return decode_oam(bytes);
        }
    }
    let mut frame = InboundFrame::Unknown { mid: 0 };
    #[cfg(feature = "alloc")]
    let used = parse_unit_into(rules, bytes, origin, &mut frame)?;
    #[cfg(not(feature = "alloc"))]
    let used = parse_unit_into(rules, bytes, &mut frame)?;
    Ok((frame, used))
}

/// The `Init` arm of [`parse_unit`], a function of its own for the reason `parse_unit` is one:
/// its temporaries (the message's view, the owned body, the extension chain) are gone when it
/// returns, and what `parse_unit` keeps under it is the one arm that ran.
///
/// The whole message, header included, is read by its document
/// (`sources/codecs/transport_init.scxml`) as a view: the body under the header's A and S
/// flags, and the chain the Z flag announces, which the view checks and holds as the bytes it
/// occupies. The body is then owned and the chain kept in the form the message holds.
#[cfg(feature = "codec-init-body")]
#[inline(never)]
fn parse_init(
    rules: crate::ext_admit::ChainRules,
    bytes: &[u8],
    out: &mut InboundFrame,
) -> Result<usize, InboundParseError> {
    let mut cursor = SceCursor::new(bytes).observing();
    let view = cursor.read_frame(|reader| TransportInitView::read_with(reader, &mut Observer))?;
    let header = view.header;
    let body = view.body.try_into_owned_in::<HandshakeStorage>()?;
    // The M (mandatory) bit is judged at the participant seam like every
    // other transport message's ([`InboundFrame::ext_admission`]), by the
    // extension's identity: the decode reads the chain, so a capture
    // sees an extension nobody here implements. R2437 refused it HERE
    // instead, by the 4-bit id against a list of ids, which let a known
    // id with the mandatory bit set (`0x58`, the region name as a
    // mandatory ZBuf) through and refused an unknown one at the decode.
    //
    // The frame is built in `out` and its chain is read where it lies: a chain read as a value
    // and moved in is 520 bytes beside the frame's 712, and a frame built in a local of this
    // function and handed back was a second one (the caller's slot for it being the first).
    *out = InboundFrame::Init {
        is_ack: (header & wire_const::FLAG_T_INIT_A) != 0,
        has_ext: (header & wire_const::FLAG_T_Z) != 0,
        body,
        extensions: ExtChainOwned::new(),
    };
    if let InboundFrame::Init { extensions, .. } = out {
        collect_handshake_ext_chain(
            rules,
            wire_const::T_MID_INIT,
            crate::ext_view::walked(view.extensions.as_option()),
            extensions,
        )?;
    }
    Ok(bytes.len().saturating_sub(cursor.remaining()))
}

/// The `Open` arm of [`parse_unit`], out of line and read by its document
/// (`sources/codecs/transport_open.scxml`) as [`parse_init`] is.
#[cfg(feature = "codec-open-body")]
#[inline(never)]
fn parse_open(
    rules: crate::ext_admit::ChainRules,
    bytes: &[u8],
    out: &mut InboundFrame,
) -> Result<usize, InboundParseError> {
    let mut cursor = SceCursor::new(bytes).observing();
    let view = cursor.read_frame(|reader| TransportOpenView::read_with(reader, &mut Observer))?;
    let header = view.header;
    let mut body = view.body.try_into_owned_in::<HandshakeStorage>()?;
    // R311ku — the `_Z_FLAG_T_OPEN_T` seconds form is projected
    // back to milliseconds AT the wire boundary
    // ([`crate::lease::lease_from_wire`], pico decode parity
    // codec/transport.c:314), so no consumer ever sees the wire
    // unit — the same boundary rule as `multicast_join::decode_join`.
    body.lease =
        crate::lease::lease_from_wire((header & wire_const::FLAG_T_OPEN_T) != 0, body.lease);
    *out = InboundFrame::Open {
        is_ack: (header & wire_const::FLAG_T_OPEN_A) != 0,
        has_ext: (header & wire_const::FLAG_T_Z) != 0,
        body,
        extensions: ExtChainOwned::new(),
    };
    if let InboundFrame::Open { extensions, .. } = out {
        collect_handshake_ext_chain(
            rules,
            wire_const::T_MID_OPEN,
            crate::ext_view::walked(view.extensions.as_option()),
            extensions,
        )?;
    }
    Ok(bytes.len().saturating_sub(cursor.remaining()))
}

/// The `Close` arm of [`parse_unit`], out of line and read by its document
/// (`sources/codecs/transport_close.scxml`) as [`parse_init`] is.
#[cfg(feature = "codec-close")]
#[inline(never)]
fn parse_close(
    rules: crate::ext_admit::ChainRules,
    bytes: &[u8],
    out: &mut InboundFrame,
) -> Result<usize, InboundParseError> {
    let mut cursor = SceCursor::new(bytes).observing();
    let view = cursor.read_frame(|reader| TransportCloseView::read_with(reader, &mut Observer))?;
    *out = InboundFrame::Close {
        reason: view.body.reason,
        // R311y839 — the scope bit, read off the header exactly as the Open
        // arm reads `FLAG_T_OPEN_A` and the Frame arm reads `FLAG_T_FRAME_R`.
        session: (view.header & wire_const::FLAG_T_CLOSE_S) != 0,
        has_ext: (view.header & wire_const::FLAG_T_Z) != 0,
        extensions: ExtChainOwned::new(),
    };
    if let InboundFrame::Close { extensions, .. } = out {
        collect_handshake_ext_chain(
            rules,
            wire_const::T_MID_CLOSE,
            crate::ext_view::walked(view.extensions.as_option()),
            extensions,
        )?;
    }
    Ok(bytes.len().saturating_sub(cursor.remaining()))
}

/// R69b — map a parsed inbound transport frame to the matching
/// session-FSM external event variant.
///
/// Drives the receive half of the unicast session lifecycle:
/// `inbound bytes ─→ parse_inbound ─→ inbound_to_fsm_event ─→
/// Engine::process_event` so the FSM consumes peer frames without
/// the caller hand-writing the discriminator match.
///
/// `Unknown { mid }` maps to `FramingError` because an unhandled
/// MID at this dispatch layer is a wire-spec violation — the peer
/// sent a transport-message ID the codec set does not implement,
/// and the FSM's framing-error transition is the correct response
/// (Close(generic) on the link). A JOIN and a transport OAM map to it too, as no step of the
/// establishment takes one; an established session's receive reads on past either instead.
///
/// `KeepAlive` returns `None` because it is NOT a state-transition
/// trigger in `session_fsm_unicast.scxml` — keepalive receipt only
/// resets the lease timer (a side effect orthogonal to the state
/// graph). Callers wire that side-effect on the `None` branch
/// rather than calling `Engine::process_event` with a spurious
/// event.
///
/// `Frame` returns `None` for the same reason at the FSM layer
/// (Frame receipt is the carrier for application-layer pub/sub
/// messages, not a session-state trigger). Callers on the `None`
/// branch route `Frame.payload` through `parse_frame_payload` to
/// surface the in-batch `NetworkMessage` records.
///
/// The chain is judged by the build's rules: this is the projection of a reader with no session.
#[cfg(feature = "session-unicast")]
pub fn inbound_to_fsm_event(
    frame: &InboundFrame,
) -> Option<crate::session_fsm_unicast::SessionFsmUnicastEvent> {
    // R311y630 (§14.1) — THE MANDATORY-EXTENSION RULE, ahead of every
    // per-variant projection because it applies to all of them and because the
    // variants that answer `None` below (Frame / Fragment / KeepAlive) would
    // otherwise reach the drive loop's data path with a message no conforming
    // participant may act on. `FramingError` is the same response an
    // unimplemented MID gets, for the same reason: the peer sent something this
    // side has provably not understood, and Close(generic) on the link is the
    // wire-correct answer. Measured against the real `libzenohpico.so` — the
    // driving oracle's first run disagreed with pico on eighteen generated
    // strings and every one of them was this.
    if frame
        .ext_admission(crate::ext_admit::ChainRules::BUILD)
        .is_refusal()
    {
        return Some(crate::session_fsm_unicast::SessionFsmUnicastEvent::FramingError);
    }
    control_event(&frame.control_facts())
}

/// [`inbound_to_fsm_event`] over the facts of a message whose extension chain is admitted: the
/// one projection both reads are judged by. A message read where it lies whose chain is not
/// admitted is refused by its read ([`read_control`]) and has no facts.
#[cfg(feature = "session-unicast")]
pub(crate) fn control_event(
    facts: &ControlFacts<'_>,
) -> Option<crate::session_fsm_unicast::SessionFsmUnicastEvent> {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    match facts {
        #[cfg(all(feature = "codec-init-body", feature = "session-unicast-accept"))]
        ControlFacts::Init(InitFacts { is_ack: false, .. }) => Some(E::InitSynReceived),
        // A build without the accepting role has no event for a peer's InitSyn or OpenSyn (the
        // session machine states that gate): they are not triggers of its machine, and the drive
        // loop drops them silently, as it drops any frame it will not admit.
        #[cfg(all(feature = "codec-init-body", not(feature = "session-unicast-accept")))]
        ControlFacts::Init(InitFacts { is_ack: false, .. }) => None,
        #[cfg(feature = "codec-init-body")]
        ControlFacts::Init(InitFacts { is_ack: true, .. }) => Some(E::InitAckReceived),
        #[cfg(all(feature = "codec-open-body", feature = "session-unicast-accept"))]
        ControlFacts::Open(OpenFacts { is_ack: false, .. }) => Some(E::OpenSynReceived),
        #[cfg(all(feature = "codec-open-body", not(feature = "session-unicast-accept")))]
        ControlFacts::Open(OpenFacts { is_ack: false, .. }) => None,
        #[cfg(feature = "codec-open-body")]
        ControlFacts::Open(OpenFacts { is_ack: true, .. }) => Some(E::OpenAckReceived),
        #[cfg(feature = "codec-close")]
        ControlFacts::Close { .. } => Some(E::PeerClose),
        // KeepAlive is not a state-transition trigger: its receipt resets the lease, a side
        // effect orthogonal to the state graph. Frame and Fragment carry data, which the
        // drive loop routes past the machine.
        #[cfg(feature = "codec-keep-alive")]
        ControlFacts::KeepAlive => None,
        #[cfg(all(
            feature = "alloc",
            any(feature = "codec-frame", feature = "reassembly")
        ))]
        ControlFacts::Data => None,
        // Neither is a step of the establishment. An established session reads on past the first
        // instead, which its receive decides by the machine's state (`crate::link_step`)
        // and this projection, told none, cannot.
        ControlFacts::Unhandled | ControlFacts::Unread(_) => Some(E::FramingError),
    }
}

/// One transport message that carries no data, read where it lies in the receive buffer: the
/// session's in-place receive hands every unit that is not a `Frame` or a `Fragment` it read
/// itself to [`read_control`]. It is the message's facts as the judgement reads them, made once
/// where the message is read: a handshake body's cookie is a range of the unit and its zid the
/// value the read judged, the extension chain is the document's view of it, and the admission of
/// that chain is judged with the read. No second form of the message is kept to be projected into
/// the facts afterwards.
///
/// Its life is the unit's: it is judged and dropped before the receive goes on to the next
/// message of the unit.
#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
pub(crate) struct ControlRead<'a> {
    facts: ControlFacts<'a>,
    chain: ReadChain<'a>,
}

#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
impl<'a> ControlRead<'a> {
    /// No message read yet, which is what [`read_control`] leaves of one it does not read.
    pub(crate) const UNREAD: Self = Self {
        facts: ControlFacts::Unread(core::marker::PhantomData),
        chain: ReadChain::EMPTY,
    };

    /// The message's facts ([`ControlFacts`]), borrowing the unit it was read from. Lent where
    /// the read left them: every judgement of them reads them by reference.
    pub(crate) fn facts(&self) -> &ControlFacts<'a> {
        &self.facts
    }

    /// The extension chain the judgement reads beside [`Self::facts`], as
    /// [`InboundFrame::control_chain`] gives the decoded message's: an Init's or an Open's, and
    /// an empty one for any other message.
    pub(crate) fn chain(&self) -> ReadChain<'a> {
        self.chain
    }
}

/// Read the transport message at the front of `bytes`, which carries no data, where it lies, into
/// `read` ([`ControlRead::UNREAD`] as it is handed), and answer where it ended: the reading
/// [`parse_inbound_consuming_into`] gives the same bytes, refusals and extents included, with
/// no handshake body copied out of the unit. `0` is an extent this reader cannot know (a
/// `Frame` or a `Fragment`, which it is not handed to read, or a message this build does not
/// read), as it is for the decoder. The chain is judged by `rules`, the session's.
///
/// Out of line, so the views it reads the message with and the hook it judges the chain by are
/// gone before the facts are judged (`drive::read_control_in_place`): inlined there, they were
/// slots under the judgement and under the engine's answer it leads to.
#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
#[inline(never)]
pub(crate) fn read_control<'a>(
    rules: crate::ext_admit::ChainRules,
    bytes: &'a [u8],
    read: &mut ControlRead<'a>,
) -> Result<usize, InboundParseError> {
    let header = *bytes.first().ok_or(InboundParseError::Empty)?;
    // The one hook the read of whichever message the header names shows its chain to.
    let mut hook = crate::ext_admit::transport_read_hook(rules, header & 0x1F);
    read_control_by(&mut hook, header, bytes, read).map_err(|error| hook.named(error))
}

/// [`read_control`] for a test, which holds the read message itself.
#[cfg(all(
    test,
    feature = "codec-frame",
    feature = "session-unicast",
    any(
        feature = "alloc",
        all(feature = "codec-join", feature = "codec-keep-alive")
    )
))]
pub(crate) fn control_read_of(
    rules: crate::ext_admit::ChainRules,
    bytes: &[u8],
) -> Result<(ControlRead<'_>, usize), InboundParseError> {
    let mut read = ControlRead::UNREAD;
    let used = read_control(rules, bytes, &mut read)?;
    Ok((read, used))
}

/// [`read_control`] of the message `header` begins, its chain shown to `hook`, which names the
/// entry a chain refuses. The message is read by the transport message's dispatch
/// (`sources/codecs/transport_message.scxml`), each arm's view handed to [`ControlVisit`].
#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
fn read_control_by<'a>(
    hook: &mut crate::ext_admit::ChainAdmission<'a>,
    header: u8,
    bytes: &'a [u8],
    read: &mut ControlRead<'a>,
) -> Result<usize, InboundParseError> {
    // A Frame and a Fragment are the unit walk's to read, and an id of no transport message ends
    // the link unread; the dispatch's default arm would read the last as an OAM.
    if !reads_as_control(header & 0x1F) {
        return Ok(0);
    }
    let mut cursor = SceCursor::new(bytes);
    let mut visit = ControlVisit {
        read,
        #[cfg(feature = "codec-init-body")]
        unnamed: None,
        #[cfg(any(feature = "codec-init-body", feature = "codec-join"))]
        role: wz_codecs::whatami::WhatAmI::Router.to_wire(),
    };
    hook.judged(&mut cursor, |cursor, hook| {
        wz_codecs::transport_message::TransportMessageView::dispatch_with(cursor, hook, &mut visit)
    })??;
    if matches!(visit.read.facts, ControlFacts::Unread(_)) {
        return Ok(0);
    }
    // What the hook holds of the chain the message showed it is asked here alone: the refusal of
    // keeping an entry, and what the readers of an Init's or an Open's chain take of it.
    #[cfg(all(feature = "codec-init-body", feature = "handshake-regions"))]
    let answers = hook.finish_over(crate::ext_view::walked_from(
        visit.read.chain.list.as_ref().map(|list| list.iter()),
    ))?;
    #[cfg(all(
        any(
            feature = "codec-init-body",
            feature = "codec-open-body",
            feature = "codec-close",
            feature = "codec-keep-alive"
        ),
        not(all(feature = "codec-init-body", feature = "handshake-regions"))
    ))]
    let answers = hook.finish()?;
    #[cfg(feature = "codec-init-body")]
    if let Some(refused) = visit.unnamed {
        return Err(InboundParseError::InvalidZid(refused));
    }
    #[cfg(any(feature = "codec-init-body", feature = "codec-join"))]
    refuse_undefined_role(visit.role)?;
    #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
    visit.read.chain.answered(answers);
    // A build that reads neither hands the judgement no chain.
    #[cfg(all(
        any(feature = "codec-close", feature = "codec-keep-alive"),
        not(any(feature = "codec-init-body", feature = "codec-open-body"))
    ))]
    let _ = answers;
    Ok(bytes.len().saturating_sub(cursor.remaining()))
}

/// Whether [`read_control`] reads a message of the transport id `id`: every transport message this
/// build reads but the two the unit's walk reads (a Frame and a Fragment), and no id that names
/// none. Asked of this crate's features, as the codec crate may hold an arm by another consumer's.
#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
const fn reads_as_control(id: u8) -> bool {
    id == wire_const::T_MID_OAM
        || (cfg!(feature = "codec-init-body") && id == wire_const::T_MID_INIT)
        || (cfg!(feature = "codec-open-body") && id == wire_const::T_MID_OPEN)
        || (cfg!(feature = "codec-close") && id == wire_const::T_MID_CLOSE)
        || (cfg!(feature = "codec-keep-alive") && id == wire_const::T_MID_KEEP_ALIVE)
        || (cfg!(feature = "codec-join") && id == wire_const::T_MID_JOIN)
}

// A session of a build that did not read a KeepAlive would end its link at the first its peer sent.
#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
const _: () = assert!(
    reads_as_control(wire_const::T_MID_KEEP_ALIVE),
    "`session-unicast` brings `codec-keep-alive`"
);

/// What an arm of the transport message's dispatch answers [`read_control`]: the refusal a reader
/// adds to its codec's (a cookie past the bound, a reserved encoding). What the arm read is written
/// where the read's caller holds it and not returned: the dispatch, the judging of the chain and
/// the read hand their answer on by value, each a copy of it under the walk of the chain.
#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
type Visited = Result<(), InboundParseError>;

/// The visitor [`read_control`] hands the transport message's dispatch. Each arm's method is
/// written under the codec crate's feature of that arm (`wz_codecs::when_codec_*`), which is on
/// wherever this crate's is and may be on where it is off; such a method is not reached
/// (`reads_as_control`) and writes none.
#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
struct ControlVisit<'a, 'r> {
    /// Where the facts the judgement reads go, and the chain beside them, an Init's or an Open's:
    /// left unread for a message of an arm this build does not read.
    read: &'r mut ControlRead<'a>,
    /// Why an Init's zid is no zid, refused once its chain's own refusal has been asked.
    #[cfg(feature = "codec-init-body")]
    unnamed: Option<crate::session_zid::ZidError>,
    /// The role bits of an Init or a JOIN, judged behind the zid: bits that name a role for a
    /// message that states none.
    #[cfg(any(feature = "codec-init-body", feature = "codec-join"))]
    role: u8,
}

#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
impl<'a, 'h>
    wz_codecs::transport_message::TransportMessageVisitor<'a, crate::ext_admit::ReadHook<'h, 'a>>
    for ControlVisit<'a, '_>
{
    type Out = Visited;

    // A transport OAM: its encoding and its chain are judged as the decoder judges them, and
    // nothing of it is kept.
    fn visit_codec_zenoh_transport_oam(
        &mut self,
        view: wz_codecs::transport_oam::TransportOamView<'a>,
        _: &mut crate::ext_admit::ReadHook<'h, 'a>,
    ) -> Visited {
        refuse_reserved_oam(&view)?;
        self.read.facts = ControlFacts::Unhandled;
        Ok(())
    }

    wz_codecs::when_codec_init_body! {
        fn visit_codec_zenoh_transport_init(
            &mut self,
            view: wz_codecs::transport_init::TransportInitView<'a>,
            _: &mut crate::ext_admit::ReadHook<'h, 'a>,
        ) -> Visited {
            #[cfg(feature = "codec-init-body")]
            {
                self.init(view)
            }
            #[cfg(not(feature = "codec-init-body"))]
            {
                let _ = view;
                Ok(())
            }
        }
    }

    wz_codecs::when_codec_open_body! {
        fn visit_codec_zenoh_transport_open(
            &mut self,
            view: wz_codecs::transport_open::TransportOpenView<'a>,
            _: &mut crate::ext_admit::ReadHook<'h, 'a>,
        ) -> Visited {
            #[cfg(feature = "codec-open-body")]
            {
                self.open(view)
            }
            #[cfg(not(feature = "codec-open-body"))]
            {
                let _ = view;
                Ok(())
            }
        }
    }

    // A Close's and a KeepAlive's chains are judged for their admission and handed to no reader.
    wz_codecs::when_codec_close! {
        fn visit_codec_zenoh_transport_close(
            &mut self,
            view: wz_codecs::transport_close::TransportCloseView<'a>,
            _: &mut crate::ext_admit::ReadHook<'h, 'a>,
        ) -> Visited {
            #[cfg(feature = "codec-close")]
            {
                self.read.facts = ControlFacts::Close {
                    reason: view.body.reason,
                    session: (view.header & wire_const::FLAG_T_CLOSE_S) != 0,
                };
                Ok(())
            }
            #[cfg(not(feature = "codec-close"))]
            {
                let _ = view;
                Ok(())
            }
        }
    }

    // Out of line: the images' recorded sizes are of a read with this boundary.
    wz_codecs::when_codec_keep_alive! {
        #[inline(never)]
        fn visit_codec_zenoh_transport_keep_alive(
            &mut self,
            view: wz_codecs::transport_keep_alive::TransportKeepAliveView<'a>,
            _: &mut crate::ext_admit::ReadHook<'h, 'a>,
        ) -> Visited {
            let _ = view;
            #[cfg(feature = "codec-keep-alive")]
            {
                self.read.facts = ControlFacts::KeepAlive;
                Ok(())
            }
            #[cfg(not(feature = "codec-keep-alive"))]
            {
                Ok(())
            }
        }
    }

    // A Frame and a Fragment are not handed to this reader (`reads_as_control`).
    fn visit_codec_zenoh_transport_frame_header(
        &mut self,
        _: wz_codecs::transport_frame_header::TransportFrameHeaderView<'a>,
        _: &mut crate::ext_admit::ReadHook<'h, 'a>,
    ) -> Visited {
        Ok(())
    }

    wz_codecs::when_codec_fragment! {
        fn visit_codec_zenoh_transport_fragment_header(
            &mut self,
            _: wz_codecs::transport_fragment_header::TransportFragmentHeaderView<'a>,
            _: &mut crate::ext_admit::ReadHook<'h, 'a>,
        ) -> Visited {
            Ok(())
        }
    }

    // A JOIN is acted on in nothing it says, but it is read to its end with the decoder's refusals,
    // in the decoder's order (the message, its chain, its zid, its role), so the walk of the unit
    // steps over it as the decoder's reading does. Nothing of it is kept: the zid is judged where
    // it lies, the role where an Init's is and the chain by its admission alone.
    wz_codecs::when_codec_join! {
        fn visit_codec_zenoh_transport_join(
            &mut self,
            view: wz_codecs::transport_join::TransportJoinView<'a>,
            _: &mut crate::ext_admit::ReadHook<'h, 'a>,
        ) -> Visited {
            #[cfg(feature = "codec-join")]
            {
                self.role = join_role(&view)?;
                self.read.facts = ControlFacts::Unhandled;
                Ok(())
            }
            #[cfg(not(feature = "codec-join"))]
            {
                let _ = view;
                Ok(())
            }
        }
    }

    // Not reached: `reads_as_control` answers every id no arm names before the dispatch.
    fn other(
        &mut self,
        _: wz_codecs::transport_message::TransportMessageUnknownTag,
        _: wz_codecs::transport_oam::TransportOamView<'a>,
        _: &mut crate::ext_admit::ReadHook<'h, 'a>,
    ) -> Visited {
        Ok(())
    }

    // Not reached: `reads_as_control` answers an id of an arm this build does not read first.
    fn unbuilt(&mut self, _: u8) -> Result<Visited, sce_forge_runtime::codec::CodecError> {
        Ok(Ok(()))
    }
}

#[cfg(all(feature = "codec-frame", feature = "session-unicast"))]
impl<'a> ControlVisit<'a, '_> {
    /// An Init's facts, read off its view, and its zid and role kept for the refusals asked once
    /// its chain's own refusal has been.
    #[cfg(feature = "codec-init-body")]
    fn init(&mut self, view: TransportInitView<'a>) -> Visited {
        // The fixed profile refuses a body its storage cannot hold, the cookie past its
        // capacity; the view holds any, so the decoder's storing is asked for its verdict.
        #[cfg(feature = "session-slot")]
        view.body.clone().try_into_owned_in::<HandshakeStorage>()?;
        // A cookie past the build's bound is refused as the slot profile's storing refuses it,
        // and not read only to be left out of the Open that echoes it.
        #[cfg(all(feature = "session-fixed-storage", not(feature = "session-slot")))]
        refuse_unkept_cookie(
            view.body
                .cookie
                .as_option()
                .map(|cookie| cookie.inner().as_slice()),
        )?;
        self.role = view.body.whatami();
        let zid = match crate::session_zid::SessionZid::new(view.body.zid.inner()) {
            Ok(zid) => Some(zid),
            Err(refused) => {
                self.unnamed = Some(refused);
                None
            }
        };
        self.read.facts = ControlFacts::Init(InitFacts {
            is_ack: (view.header & wire_const::FLAG_T_INIT_A) != 0,
            version: view.body.version,
            whatami: view.body.whatami(),
            zid,
            s: view.body.s,
            cookie: view
                .body
                .cookie
                .as_option()
                .map(|cookie| cookie.inner().as_slice()),
        });
        self.read.chain.list = view.extensions.as_option().map(|list| *list.inner());
        Ok(())
    }

    /// An Open's facts, read off its view.
    #[cfg(feature = "codec-open-body")]
    fn open(&mut self, view: TransportOpenView<'a>) -> Visited {
        #[cfg(feature = "session-slot")]
        view.body.clone().try_into_owned_in::<HandshakeStorage>()?;
        // A cookie past the build's bound is refused as the slot profile's storing refuses it, and
        // not read only to be left out of the Open that echoes it.
        #[cfg(all(feature = "session-fixed-storage", not(feature = "session-slot")))]
        refuse_unkept_cookie(
            view.body
                .cookie
                .as_option()
                .map(|cookie| cookie.inner().as_slice()),
        )?;
        self.read.facts = ControlFacts::Open(OpenFacts {
            is_ack: (view.header & wire_const::FLAG_T_OPEN_A) != 0,
            // R311ku — the seconds form is projected back to milliseconds at the wire boundary,
            // as the decoded Open's lease is.
            lease: crate::lease::lease_from_wire(
                (view.header & wire_const::FLAG_T_OPEN_T) != 0,
                view.body.lease,
            ),
            initial_sn: view.body.initial_sn,
            cookie: view
                .body
                .cookie
                .as_option()
                .map(|cookie| cookie.inner().as_slice()),
        });
        self.read.chain.list = view.extensions.as_option().map(|list| *list.inner());
        Ok(())
    }
}

/// A participant's refusal of an Init, a JOIN or a Hello whose role, in its 2-bit wire form, is
/// none of the three, as zenoh's decoder refuses it (`commons/zenoh-codec/src/transport/init.rs` @
/// `_ => return Err(DidntRead),`, `commons/zenoh-codec/src/transport/join.rs` @
/// `_ => return Err(DidntRead),`, `commons/zenoh-codec/src/scouting/hello.rs` @
/// `_ => return Err(DidntRead),`). The one judge of those bits for every participant's read of a
/// message; the group's reader judges them with the announcement's other terms
/// (`crate::multicast_join::judge_join`), and a scouting window's keeps the role it reads
/// (`crate::scouting_host`), each by the same [`wz_codecs::whatami::WhatAmI::from_wire`].
#[cfg(any(
    feature = "codec-init-body",
    all(feature = "alloc", feature = "codec-hello"),
    all(
        feature = "codec-join",
        any(
            feature = "alloc",
            all(feature = "codec-frame", feature = "session-unicast")
        )
    )
))]
pub(crate) fn refuse_undefined_role(whatami: u8) -> Result<(), InboundParseError> {
    match wz_codecs::whatami::WhatAmI::from_wire(whatami) {
        Some(_) => Ok(()),
        None => Err(InboundParseError::UndefinedRole),
    }
}

/// Read the JOIN at `cursor` to its end with the refusals its decode answers, in the decode's
/// order (the message and its chain, then its zid), and answer its role bits, which the caller
/// refuses behind them ([`refuse_undefined_role`]): a participant acts on nothing a JOIN says here,
/// so nothing else of it is kept and its zid is judged where it lies. The chain's refusals are its
/// read's: an entry the view read is lent whole (`an_entry_the_view_reads_is_lent_whole`), and
/// the owned decode stores it on the heap, which refuses no body, so a second walk of it refuses
/// nothing.
#[cfg(all(feature = "codec-join", feature = "alloc"))]
fn pass_join<'a>(
    cursor: &mut SceCursor<'a>,
    hook: &mut crate::ext_admit::ChainAdmission<'a>,
) -> Result<u8, InboundParseError> {
    join_role(&crate::join_decode::join_at(cursor, Some(hook))?)
}

/// A JOIN's role bits, once the zid it names is judged one: the refusals a participant adds to the
/// read of a JOIN, whichever read it ([`pass_join`], [`read_control`]).
#[cfg(all(
    feature = "codec-join",
    any(
        feature = "alloc",
        all(feature = "codec-frame", feature = "session-unicast")
    )
))]
fn join_role(
    view: &wz_codecs::transport_join::TransportJoinView<'_>,
) -> Result<u8, InboundParseError> {
    if let Err(refused) = crate::session_zid::SessionZid::new(view.body.zid.inner().as_slice()) {
        return Err(InboundParseError::InvalidZid(refused));
    }
    Ok(view.body.whatami())
}

/// Read the transport OAM at `cursor` to its end with the refusals its decode answers (its chain
/// as read, the reserved encoding), keeping nothing: neither its body nor a ZBuf extension of its
/// chain is copied. The chain's refusals are its read's, as `pass_join`'s are.
#[cfg(feature = "alloc")]
fn pass_oam<'a>(
    cursor: &mut SceCursor<'a>,
    hook: &mut crate::ext_admit::ChainAdmission<'a>,
) -> Result<(), InboundParseError> {
    use wz_codecs::transport_oam::TransportOamView;
    // The view built as its read returns it, with no default of it made first.
    refuse_reserved_oam(&hook.judged(cursor, |cursor, hook| {
        cursor.read_frame(|reader| TransportOamView::read_with(reader, hook))
    })?)
}

/// The refusal of a transport OAM whose encoding is the reserved one, which a participant adds to
/// the read of an OAM, whichever read it ([`pass_oam`], [`read_control`]).
#[cfg(any(
    feature = "alloc",
    all(feature = "codec-frame", feature = "session-unicast")
))]
fn refuse_reserved_oam(
    view: &wz_codecs::transport_oam::TransportOamView<'_>,
) -> Result<(), InboundParseError> {
    if matches!(
        view.body,
        wz_codecs::transport_oam::TransportOamViewVariant::Default { .. }
    ) {
        return Err(InboundParseError::ReservedEncoding);
    }
    Ok(())
}

/// The refusal of a handshake cookie longer than the session keeps, by the rule its storing keeps
/// by (`session_init_params::keeps_cookie`): what the slot profile's storing of the body answers
/// (`CapacityExceeded`), for a build that keeps the cookie in storage of the build's size without
/// storing the body.
#[cfg(all(
    feature = "codec-frame",
    feature = "session-unicast",
    feature = "session-fixed-storage",
    not(feature = "session-slot"),
    any(feature = "codec-init-body", feature = "codec-open-body")
))]
fn refuse_unkept_cookie(cookie: Option<&[u8]>) -> Result<(), InboundParseError> {
    match cookie {
        Some(cookie) if !crate::session_init_params::keeps_cookie(cookie.len()) => {
            Err(InboundParseError::Codec(CodecError::CapacityExceeded))
        }
        _ => Ok(()),
    }
}

/// The refusals [`collect_handshake_ext_chain`] answers for the chain of the handshake message
/// `mid` that `walked` yields, with nothing kept where keeping copies: a build whose chain is a
/// vector keeps every entry on the heap, which refuses no body, and lending an entry the view read
/// refuses nothing, so its chain has no refusal past its read's; the slot profile, whose chain is
/// storage of the message's own and bounded, keeps it as the decode does, since its bound is a
/// refusal of its own.
#[cfg(all(
    feature = "session-multicast",
    feature = "codec-join",
    feature = "codec-frame",
    feature = "codec-close",
    feature = "storage-profile",
    not(feature = "session-unicast")
))]
fn judge_stepped_chain<'a>(
    mid: u8,
    walked: impl Iterator<Item = wz_codecs::ext_entry::ExtEntryView<'a>>,
) -> Result<(), InboundParseError> {
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    {
        let _ = (mid, walked);
        Ok(())
    }
    #[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
    {
        // Only the chain's refusals are asked (its storage bound): the verdict a chain kept
        // here would carry is not read, so it is kept by no session's rules.
        let mut extensions = ExtChainOwned::new();
        collect_handshake_ext_chain(
            crate::ext_admit::ChainRules::BUILD,
            mid,
            walked,
            &mut extensions,
        )
    }
}

/// Where the Close, the KeepAlive or the transport OAM at the front of `bytes` ends, read by its
/// document's view with the refusals a participant answers for it, and none of it decoded into an
/// owned message: the walk of a group datagram asks only how far to
/// step past a message it has already dispatched, and ends at one the session refuses. `None` for every other message, whose extent the caller
/// reads itself. A build with the session's reader of a control message (`read_control`) steps
/// past these by that reader, the one its links read them with, and so compiles no second read of
/// them for its groups.
#[cfg(all(
    feature = "session-multicast",
    feature = "codec-join",
    feature = "codec-frame",
    feature = "codec-close",
    feature = "storage-profile",
    not(feature = "session-unicast")
))]
pub(crate) fn control_extent(bytes: &[u8]) -> Option<Result<usize, InboundParseError>> {
    let mid = bytes.first().map(|header| header & 0x1F)?;
    let read = match mid {
        wire_const::T_MID_CLOSE => extent_of(bytes, |cursor| {
            let mut hook = crate::ext_admit::transport_read_hook(
                crate::ext_admit::ChainRules::BUILD,
                wire_const::T_MID_CLOSE,
            );
            let view = hook
                .judged(cursor, |cursor, hook| {
                    cursor.read_frame(|reader| TransportCloseView::read_with(reader, hook))
                })
                .map_err(|error| hook.named(InboundParseError::Codec(error)))?;
            judge_stepped_chain(
                wire_const::T_MID_CLOSE,
                crate::ext_view::walked(view.extensions.as_option()),
            )
        }),
        #[cfg(feature = "codec-keep-alive")]
        wire_const::T_MID_KEEP_ALIVE => extent_of(bytes, |cursor| {
            let mut hook = crate::ext_admit::transport_read_hook(
                crate::ext_admit::ChainRules::BUILD,
                wire_const::T_MID_KEEP_ALIVE,
            );
            let view = hook
                .judged(cursor, |cursor, hook| {
                    cursor.read_frame(|reader| TransportKeepAliveView::read_with(reader, hook))
                })
                .map_err(|error| hook.named(InboundParseError::Codec(error)))?;
            judge_stepped_chain(
                wire_const::T_MID_KEEP_ALIVE,
                crate::ext_view::walked(view.extensions.as_option()),
            )
        }),
        // The owned decode of an OAM is the heap profile's (`parse_unit_into`): a build without
        // one reads the id as no message, and so does the caller's fallback.
        #[cfg(feature = "alloc")]
        wire_const::T_MID_OAM => extent_of(bytes, |cursor| {
            // Only its extent is asked, so the hook's verdict on its chain is not.
            pass_oam(
                cursor,
                &mut crate::ext_admit::transport_read_hook(
                    crate::ext_admit::ChainRules::BUILD,
                    wire_const::T_MID_OAM,
                ),
            )
        }),
        _ => return None,
    };
    Some(read)
}

/// How many bytes of `bytes` `read` went through, once it read its message without a refusal.
#[cfg(all(
    feature = "session-multicast",
    feature = "codec-join",
    feature = "codec-frame",
    feature = "codec-close",
    feature = "storage-profile",
    not(feature = "session-unicast")
))]
fn extent_of<'a>(
    bytes: &'a [u8],
    read: impl FnOnce(&mut SceCursor<'a>) -> Result<(), InboundParseError>,
) -> Result<usize, InboundParseError> {
    let mut cursor = SceCursor::new(bytes);
    read(&mut cursor)?;
    Ok(bytes.len().saturating_sub(cursor.remaining()))
}

/// The KEEP_ALIVE message (`T_MID_KEEP_ALIVE`, 0x04): its body is empty, so the
/// only thing to read past the header is the Z-gated ext chain behind it. The
/// whole message is read by its document (`sources/codecs/transport_keep_alive.scxml`)
/// as [`parse_init`] reads an Init.
///
/// # Why this one is a function, and `#[inline(never)]`
///
/// A bodyless message that is entirely inlined leaves no symbol of its own, so
/// neither half of `measure-codec-footprint.sh` (a byte delta between two
/// binaries, a by-name witness) can see the codec in a build that reads it
/// only through `parse_unit_into`: one with no allocator, whose receive
/// decodes each message into its slot, or the observer's read. Behind this
/// boundary it is one symbol that exists with `codec-keep-alive` and not
/// without it. A build with a unicast session always has the codec and links the
/// KeepAlive method of [`read_control`]'s visitor instead.
#[cfg(feature = "codec-keep-alive")]
#[inline(never)]
fn decode_keep_alive(
    rules: crate::ext_admit::ChainRules,
    bytes: &[u8],
    out: &mut InboundFrame,
) -> Result<usize, InboundParseError> {
    let mut cursor = SceCursor::new(bytes).observing();
    let view =
        cursor.read_frame(|reader| TransportKeepAliveView::read_with(reader, &mut Observer))?;
    // The frame first, in `out`, its chain kept where it will stay (see `parse_init`).
    *out = InboundFrame::KeepAlive {
        has_ext: (view.header & wire_const::FLAG_T_Z) != 0,
        extensions: ExtChainOwned::new(),
    };
    if let InboundFrame::KeepAlive { extensions, .. } = out {
        collect_handshake_ext_chain(
            rules,
            wire_const::T_MID_KEEP_ALIVE,
            crate::ext_view::walked(view.extensions.as_option()),
            extensions,
        )?;
    }
    Ok(bytes.len().saturating_sub(cursor.remaining()))
}

/// The JOIN (`T_MID_JOIN`, 0x07), read whole by its document
/// (`sources/codecs/transport_join.scxml`) off its own cursor, by the crate's one read of a JOIN
/// (`crate::join_decode::join_at`) with its chain shown to the hook `rules` make, as a
/// participant's read shows it: the body and the chain kept here are the ones every other reader
/// of the JOIN reads. The generated `Join` codec has
/// no ext awareness, so the chain starts wherever the base body stopped. The lease is projected
/// to milliseconds as every Join reader here projects it (`crate::join_decode` is the SSOT the
/// multicast participant shares, which keeps the S bit's two optional fields and the T bit's
/// lease UNIT projected in one place). The in-place reader of a control message
/// (`read_control`) gives the same refusals without the owned body or chain, since a
/// participant acts on nothing a JOIN says on a link; a test holds the two readers to each other
/// on every wire and every prefix of it.
#[cfg(all(feature = "alloc", feature = "codec-join"))]
fn decode_join_message(bytes: &[u8]) -> Result<(InboundFrame, usize), InboundParseError> {
    let mut cursor = SceCursor::new(bytes).observing();
    let view = cursor.read_frame(|reader| {
        wz_codecs::transport_join::TransportJoinView::read_with(reader, &mut Observer)
    })?;
    let join_has_ext = (view.header & wire_const::FLAG_T_Z) != 0;
    let mut body = view.body.try_into_owned()?;
    body.lease =
        crate::lease::lease_from_wire((view.header & wire_const::FLAG_T_JOIN_T) != 0, body.lease);
    let extensions =
        crate::ext_chain::collect_ext_chain(crate::ext_view::walked(view.extensions.as_option()))?;
    Ok((
        InboundFrame::Join {
            has_ext: join_has_ext,
            body,
            extensions,
        },
        bytes.len().saturating_sub(cursor.remaining()),
    ))
}

/// The transport OAM (`T_MID_OAM`, 0x00), read whole by its document
/// (`sources/codecs/transport_oam.scxml`) off its own cursor.
///
/// # Why it is a function and not a match arm
///
/// The shape reason: it reads the wire in an order no other transport MID uses
/// — `id:z16`, then the ext chain, then a body whose ENCODING came from header
/// bits 5..6 — and it binds its own cursor because the shared one is bound
/// only under the `codec-*` union, which this arm does not join. That is the
/// same separation the JOIN arm, which reads its message on a cursor of its
/// own through the message's document, already has.
///
/// # Why `#[inline(never)]`, which is the MEASURED half
///
/// Layer F judges each `codec-*` feature by the byte delta between two 2.7MB
/// binaries, so an arm that grows `parse_inbound_consuming` moves the CALLER's
/// inline boundary and surfaces as a NEIGHBOURING codec's elision changing.
/// Measured, not feared: with this body inline, `minus codec-keep-alive` read
/// -192 B against its 64 B floor and failed the gate; behind this boundary it
/// reads +240 B, which is what that codec elided before this arm existed. The
/// alternative was re-pinning that floor into the noise band, and the same
/// script says a re-pin there must arrive with a by-name elision witness —
/// which `codec-keep-alive` cannot supply, because a name-set diff of the two
/// binaries shows ZERO symbols present in the baseline and absent without it.
/// Keeping the boundary is therefore the honest fix and lowering the floor
/// would have been the silencing.
#[cfg(feature = "alloc")]
#[inline(never)]
fn decode_oam(bytes: &[u8]) -> Result<(InboundFrame, usize), InboundParseError> {
    use wz_codecs::transport_oam::{TransportOamView, TransportOamViewVariant};

    let mut cursor = SceCursor::new(bytes).observing();
    let view = cursor.read_frame(|reader| TransportOamView::read_with(reader, &mut Observer))?;
    let (value, body) = match &view.body {
        TransportOamViewVariant::CodecZenohExtUnit(_) => (0, Vec::new()),
        TransportOamViewVariant::CodecZenohExtZint(z64) => (z64.value, Vec::new()),
        TransportOamViewVariant::CodecZenohExtZbuf(zbuf) => (0, zbuf.value.into_inner().to_vec()),
        // 0b11 is RESERVED and zenoh's own decoder returns `DidntRead` for it
        // (`transport/oam.rs`), where the document reads it through its default
        // arm. Refused here for the same reason a corrupt body is: a sender that
        // wrote it wrote a message no conforming peer retrieves, and reporting a
        // length for it would step the batch walk onto invented bytes.
        TransportOamViewVariant::Default { .. } => return Err(InboundParseError::ReservedEncoding),
    };
    let extensions =
        crate::ext_chain::collect_ext_chain(crate::ext_view::walked(view.extensions.as_option()))?;
    Ok((
        InboundFrame::Oam {
            // The id's WIRE width is a full zint and its VALUE width is 16
            // bits, and upstream bridges the two by TRUNCATING
            // (`oam_id_from_wire`). Refusing a wider id would answer `Err` on a
            // message stock zenoh reads to the end, and an `Err` here consumes
            // nothing, so the batch walk would stop and lose every message
            // behind the OAM.
            id: wz_codecs::wire_const::oam_id_from_wire(view.id),
            encoding: view.enc(),
            value,
            body,
            has_ext: view.z(),
            extensions,
        },
        bytes.len().saturating_sub(cursor.remaining()),
    ))
}

// ── R311y578 — G6: `InboundFrame` prints. Measured from OUTSIDE the
//    workspace as a hard `E0277` on `panic!("{other:?}")`, so the gap was
//    a compile error for every consumer that wanted to log, assert on, or
//    view a decode. ──
// It decodes a fragment, which the heap profile reads (`InboundFrame::Fragment`, `alloc`).
#[cfg(all(test, feature = "reassembly", feature = "alloc"))]
mod debug_surface_tests {
    use super::*;
    use alloc::format;

    /// The derive is not decorative: the rendering must carry the decoded
    /// FIELD VALUES, so a log line or a failing assertion says what the
    /// frame actually was. Asserted over a real `parse_inbound` decode of
    /// a real emitted wire, not over a hand-built value.
    #[test]
    fn a_decoded_fragment_renders_its_fields() {
        // T_MID_FRAGMENT (0x06) | R (0x20) | M (0x40): a reliable
        // continuation fragment, VLE sn = 9, payload "hi".
        let wire = [0x06 | 0x20 | 0x40, 0x09, b'h', b'i'];
        let frame = parse_inbound(&wire).expect("decode the fragment");
        let rendered = format!("{frame:?}");
        assert!(
            rendered.contains("Fragment"),
            "the variant is named: {rendered}"
        );
        assert!(
            rendered.contains("sn: 9"),
            "the decoded sequence number is rendered: {rendered}"
        );
        assert!(
            rendered.contains("reliable: true") && rendered.contains("more: true"),
            "the header-flag discriminators are rendered: {rendered}"
        );
        assert!(
            rendered.contains("104") && rendered.contains("105"),
            "the payload bytes are rendered: {rendered}"
        );
    }

    /// The rendering distinguishes two frames that differ only in a field
    /// — a `Debug` that collapsed to a variant name would pass the
    /// containment checks above while telling a consumer nothing.
    #[test]
    fn two_frames_differing_in_one_field_render_differently() {
        let a = parse_inbound(&[0x06 | 0x20, 0x01, b'x']).expect("decode a");
        let b = parse_inbound(&[0x06 | 0x20, 0x02, b'x']).expect("decode b");
        assert_ne!(format!("{a:?}"), format!("{b:?}"));
    }
}

// ── R311y630 (§14.1) — the MANDATORY-extension rule at the PARTICIPANT seam.
//    Measured against the real `libzenohpico.so`: eighteen generated strings
//    were messages wz named and pico refused, and every one of them carried a
//    mandatory extension nothing defines. ──
#[cfg(all(
    test,
    feature = "alloc",
    feature = "session-unicast",
    feature = "codec-frame"
))]
mod mandatory_ext_tests {
    use super::*;
    use crate::ext_admit::ExtAdmission;
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;

    /// A `T_MID_FRAME` with the Z flag, VLE sn, then the caller's ext chain and
    /// a one-byte payload. Built here rather than taken from a fixture because
    /// the ext HEADER is the whole variable under test.
    fn frame_with_chain(chain: &[u8]) -> Vec<u8> {
        let mut wire = alloc::vec![wire_const::T_MID_FRAME | wire_const::FLAG_T_Z, 0x07];
        wire.extend_from_slice(chain);
        wire.push(0xEE);
        wire
    }

    /// THE GATE. A Frame is not a session-state trigger and answers `None`, so
    /// a mandatory extension nobody defines would otherwise reach the drive
    /// loop's DATA path — the frame would be delivered on a message this side
    /// has provably not understood. It must be a framing error instead, which
    /// is what both upstreams do with the whole message.
    #[test]
    fn a_frame_carrying_an_undefined_mandatory_extension_is_a_framing_error() {
        // id 0x4, UNIT encoding, M set, chain terminator.
        let frame = parse_inbound(&frame_with_chain(&[0x14])).expect("the frame still DECODES");
        assert!(
            matches!(
                frame.ext_admission(crate::ext_admit::ChainRules::BUILD),
                ExtAdmission::UnknownMandatory { eid: 0x14 }
            ),
            "the decode must name the offending extension: {frame:?}"
        );
        assert!(matches!(
            inbound_to_fsm_event(&frame),
            Some(E::FramingError)
        ));
    }

    /// An entry with the reserved encoding and the `M` bit CLEAR still DECODES
    /// (as a unit, so the analyzer sees it) and is a framing error for a
    /// participant, as zenoh 1.10.2 refuses the message
    /// (`commons/zenoh-codec/src/common/extension.rs` @ `let body = match self.header & iext::ENC_MASK {`).
    /// Before this rule the same frame reached the data path. The rule is one zenoh-pico's reader
    /// does not have, so a build without `ext-body-rules` admits the frame, as zenoh-pico does.
    /// A session judges a transport message's own chain by the rules it hands the reader, in one
    /// build: the decoded Frame, its head read in place and a KeepAlive read in place each pass an
    /// entry of the reserved encoding with the `M` bit clear under zenoh-pico's rules and refuse
    /// it under C33's. Turned red by a reader that judges by `ChainRules::BUILD` and not by the
    /// rules it is handed.
    #[cfg(feature = "ext-body-rules")]
    #[test]
    fn a_transport_chain_is_judged_by_the_rules_the_reader_is_handed() {
        use crate::ext_admit::ChainRules;
        let refused = ExtAdmission::ReservedEncoding { eid: 0x6F };
        let rules = [
            (ChainRules::PICO, ExtAdmission::Admissible),
            (ChainRules::BODY, refused),
        ];
        let wire = frame_with_chain(&[0x6F]);
        let frame = parse_inbound(&wire).expect("the frame decodes");
        for (rules, expected) in rules {
            assert_eq!(frame.ext_admission(rules), expected, "{rules:?}");
            let head = parse_frame_in_place(rules, &wire).expect("a Frame");
            assert_eq!(head.err(), expected.refusal(), "{rules:?}");
        }
        #[cfg(feature = "codec-keep-alive")]
        for (rules, expected) in rules {
            let keep_alive = [wire_const::T_MID_KEEP_ALIVE | wire_const::FLAG_T_Z, 0x6F];
            let refusal = control_read_of(rules, &keep_alive).err();
            assert_eq!(refusal, expected.refusal(), "{rules:?}");
        }
    }

    /// What a session's read keeps of a handshake chain is judged by the rules it reads by, so an
    /// entry C33 refuses and zenoh-pico's reader reads past does not hide, under zenoh-pico's
    /// rules, a later mandatory entry nothing defines; under C33's the first refusal is the
    /// reserved encoding. The fixed profile keeps the first refused header alone, which is where a
    /// keep judged by the build's rules (`keep_handshake_entry`) turns this red.
    #[cfg(all(feature = "ext-body-rules", feature = "codec-keep-alive"))]
    #[test]
    fn a_handshake_chain_is_kept_by_the_rules_the_session_reads_by() {
        use crate::ext_admit::ChainRules;
        // The reserved encoding with Z set, then id 4 of the unit encoding with M set.
        let wire = [
            wire_const::T_MID_KEEP_ALIVE | wire_const::FLAG_T_Z,
            0xEF,
            0x14,
        ];
        for (rules, expected) in [
            (
                ChainRules::PICO,
                ExtAdmission::UnknownMandatory { eid: 0x14 },
            ),
            (
                ChainRules::BODY,
                ExtAdmission::ReservedEncoding { eid: 0x6F },
            ),
        ] {
            let mut read = InboundFrame::Unknown { mid: 0 };
            let used = parse_inbound_consuming_into(rules, &wire, &mut read).expect("it reads");
            assert_eq!(used, wire.len(), "{rules:?}");
            assert_eq!(read.ext_admission(rules), expected, "{rules:?}");
        }
    }

    #[cfg(feature = "ext-body-rules")]
    #[test]
    fn a_frame_carrying_a_reserved_encoding_extension_is_a_framing_error() {
        // id 0xF, encoding 0b11, M clear, chain terminator.
        let frame = parse_inbound(&frame_with_chain(&[0x6F])).expect("the frame still DECODES");
        assert_eq!(
            frame.ext_admission(crate::ext_admit::ChainRules::BUILD),
            ExtAdmission::ReservedEncoding { eid: 0x6F },
            "{frame:?}"
        );
        assert!(matches!(
            inbound_to_fsm_event(&frame),
            Some(E::FramingError)
        ));
    }

    /// The DISCRIMINATING negative arm, and it is two-sided because two
    /// different mistakes would pass a one-sided one.
    ///
    /// A rule that refused every unrecognised extension would break the
    /// non-mandatory chains zenoh and pico both SKIP, and a rule that never
    /// consulted the per-message space would break the one mandatory extension
    /// the data plane defines (`frame::ext::QoS`, `zextz64!(0x1, true)` =
    /// `0x31`). Both must stay `None` — the Frame's own answer — and neither
    /// can be shown by the positive leg above.
    #[test]
    fn a_non_mandatory_or_understood_extension_leaves_the_frame_deliverable() {
        for chain in [
            // id 0x4, UNIT, mandatory bit CLEAR.
            &[0x04u8][..],
            // `frame::ext::QoS` — mandatory, and understood.
            &[0x31u8, 0x00][..],
        ] {
            let frame = parse_inbound(&frame_with_chain(chain)).expect("decode");
            assert_eq!(
                frame.ext_admission(crate::ext_admit::ChainRules::BUILD),
                ExtAdmission::Admissible,
                "chain {chain:02X?} must be admissible"
            );
            assert!(
                inbound_to_fsm_event(&frame).is_none(),
                "chain {chain:02X?} must stay a data-plane frame"
            );
        }
    }

    /// The rule reaches the HANDSHAKE messages too, and there the effect is
    /// visible as a CHANGED event rather than as `None` becoming `Some`: an
    /// InitSyn that would have been `InitSynReceived` is a framing error when
    /// it carries an extension it marks mandatory and nothing defines.
    #[cfg(all(feature = "codec-init-body", feature = "session-unicast-accept"))]
    #[test]
    fn the_rule_overrides_the_handshake_projection_too() {
        // version, cbyte (zid_len-1 = 0, whatami peer), the 1-byte zid, then
        // the Z-gated chain. No S / A flags, so the base body ends there.
        let admissible = alloc::vec![
            wire_const::T_MID_INIT | wire_const::FLAG_T_Z,
            0x09,
            0x01,
            0xAA,
            0x04
        ];
        let frame = parse_inbound(&admissible).expect("decode the InitSyn");
        assert!(matches!(
            inbound_to_fsm_event(&frame),
            Some(E::InitSynReceived)
        ));

        let mut inadmissible = admissible.clone();
        // Same extension, mandatory marker set.
        *inadmissible.last_mut().expect("chain byte") = 0x14;
        let frame = parse_inbound(&inadmissible).expect("the InitSyn still DECODES");
        assert!(matches!(
            inbound_to_fsm_event(&frame),
            Some(E::FramingError)
        ));
    }
}

// ── R311y605 — the JOIN arm. `parse_inbound` is what the PASSIVE observer
//    reads a capture through, and it reported every multicast peer
//    announcement as `Unknown { mid: 0x07 }` — a successful parse, which is
//    why nothing downstream noticed. ──
// `InboundFrame::Join` is the heap profile's (`alloc`).
#[cfg(all(test, feature = "codec-join", feature = "alloc"))]
mod join_tests {
    use super::*;

    /// Encode a JOIN through the codec, with the header byte's flags supplied
    /// by the caller. The fixture is the CODEC's bytes rather than a hand-laid
    /// string, so a decode that disagrees with the codec fails here.
    fn join_wire(flags: u8, join: &wz_codecs::join::Join<'_>) -> Vec<u8> {
        let mut wire = alloc::vec![wire_const::T_MID_JOIN | flags];
        wire.extend_from_slice(&join.encode_to_vec());
        wire
    }

    fn sample() -> wz_codecs::join::Join<'static> {
        wz_codecs::join::Join {
            version: 0x09,
            // whatami = peer (0x01), zid_len-1 = 3.
            cbyte: (3 << 4) | 0x01,
            zid: sce_forge_runtime::codec::Bytes::try_from(&[0xA0u8, 0xA1, 0xA2, 0xA3] as &[u8])
                .unwrap(),
            s: Some(wz_codecs::join::JoinS {
                sn_res: 0x00,
                batch_size: 0x1000,
            }),
            lease: 10_000,
            next_sn_reliable: 7,
            next_sn_best_effort: 9,
        }
    }

    #[test]
    fn a_join_decodes_into_its_own_variant_with_its_fields() {
        let wire = join_wire(wire_const::FLAG_T_JOIN_S, &sample());
        match parse_inbound(&wire).expect("parse_inbound rejected the join") {
            InboundFrame::Join {
                has_ext,
                body,
                extensions,
            } => {
                assert!(!has_ext);
                assert!(extensions.is_empty());
                assert_eq!(body.version, 0x09);
                assert_eq!(body.zid.as_ref(), &[0xA0, 0xA1, 0xA2, 0xA3]);
                assert_eq!(body.s.map(|s| s.sn_res), Some(0x00));
                assert_eq!(body.s.map(|s| s.batch_size), Some(0x1000));
                assert_eq!(body.lease, 10_000);
                assert_eq!(body.next_sn_reliable, 7);
                assert_eq!(body.next_sn_best_effort, 9);
            }
            other => panic!("not a Join: {other:?}"),
        }
    }

    /// The S-clear form. The discriminating arm: a decode that read the two
    /// optionals unconditionally would consume two bytes too many and either
    /// fail or mis-report the lease, and the S-set leg above cannot see that.
    #[test]
    fn an_s_clear_join_carries_no_capability_pair() {
        let minimal = wz_codecs::join::Join {
            s: None,
            ..sample()
        };
        let wire = join_wire(0, &minimal);
        match parse_inbound(&wire).expect("parse_inbound rejected the minimal join") {
            InboundFrame::Join { body, .. } => {
                assert_eq!(body.s, None);
                assert_eq!(body.lease, 10_000, "the lease must still be read");
                assert_eq!(body.next_sn_best_effort, 9);
            }
            other => panic!("not a Join: {other:?}"),
        }
    }

    /// The T flag makes the lease VLE SECONDS. Projected at this boundary, so
    /// no consumer of a decode ever sees the wire unit — the rule
    /// `Open`'s lease already follows, and the reason a pico beacon
    /// (lease 10000ms, sent as T=1 + VLE 10) is not read as 10ms.
    #[test]
    fn a_t_flagged_lease_is_projected_to_milliseconds() {
        let seconds = wz_codecs::join::Join {
            lease: 10,
            s: None,
            ..sample()
        };
        let wire = join_wire(wire_const::FLAG_T_JOIN_T, &seconds);
        match parse_inbound(&wire).expect("parse_inbound rejected the join") {
            InboundFrame::Join { body, .. } => assert_eq!(body.lease, 10_000),
            other => panic!("not a Join: {other:?}"),
        }
        // Negative arm: the same VLE without T is milliseconds already, so a
        // decode that multiplied unconditionally would show 10_000 here too.
        let wire = join_wire(0, &seconds);
        match parse_inbound(&wire).expect("parse_inbound rejected the join") {
            InboundFrame::Join { body, .. } => assert_eq!(body.lease, 10),
            other => panic!("not a Join: {other:?}"),
        }
    }

    /// A Z-flagged JOIN's ext chain starts where the BASE BODY stopped, which
    /// is why the arm derives that offset from the codec's own consumption
    /// rather than from the field widths. With S set the base body is longer by
    /// three bytes, so a hardcoded offset would read the chain from inside the
    /// body — and the QoS ext is the one zenoh and pico actually send.
    #[test]
    fn a_z_flagged_join_reads_its_ext_chain_after_the_base_body() {
        // `_Z_MSG_EXT_ID_JOIN_QOS` = id 0x1 | M (0x10) | ENC_ZBUF (0x40).
        const JOIN_QOS_EXT_HEADER: u8 = 0x51;
        let mut ext = alloc::vec![JOIN_QOS_EXT_HEADER, 2, 0x11, 0x22];
        let mut wire = join_wire(wire_const::FLAG_T_JOIN_S | wire_const::FLAG_T_Z, &sample());
        wire.append(&mut ext);
        match parse_inbound(&wire).expect("parse_inbound rejected the qos join") {
            InboundFrame::Join {
                has_ext,
                extensions,
                body,
            } => {
                assert!(has_ext);
                assert_eq!(
                    extensions.len(),
                    1,
                    "the chain must be read from after the base body: {extensions:?}"
                );
                assert_eq!(extensions[0].ext_id(), 0x01);
                // The body is still fully read — the chain did not eat into it.
                assert_eq!(body.next_sn_best_effort, 9);
            }
            other => panic!("not a Join: {other:?}"),
        }
    }

    /// A truncated JOIN is a codec ERROR, not an `Unknown` and not a silent
    /// empty body. Absence and failure are different verdicts.
    #[test]
    fn a_truncated_join_reports_the_codec_error() {
        let wire = join_wire(wire_const::FLAG_T_JOIN_S, &sample());
        let err = parse_inbound(&wire[..wire.len() - 2]).expect_err("a short join must not decode");
        assert!(
            matches!(err, InboundParseError::Codec(_)),
            "expected a codec error, got {err:?}"
        );
    }

    /// Every participant's read refuses a JOIN whose role bits name no role, and an observer
    /// reads it whole, so that a capture that holds one still reads past it. CONTROL: a JOIN of
    /// each role is read by both. Turned red by a role the decode does not judge, or one the
    /// observer's read refuses.
    #[test]
    fn a_join_of_no_role_is_refused_by_a_participant_and_read_by_an_observer() {
        for role in 0b00..=0b11u8 {
            let mut join = sample();
            join.set_whatami(role);
            let wire = join_wire(wire_const::FLAG_T_JOIN_S, &join);
            let refused = (role == 0b11).then_some(InboundParseError::UndefinedRole);
            assert_eq!(parse_inbound(&wire).err(), refused, "{role:#04b}");
            let shared = crate::link::RxBytes::lend(wire.clone());
            assert_eq!(
                parse_inbound_consuming_in(&shared).err(),
                refused,
                "{role:#04b}"
            );
            let (observed, used) = parse_inbound_observed(&wire).expect("an observer reads it");
            assert_eq!(used, wire.len());
            assert!(matches!(
                observed,
                InboundFrame::Join { body, .. } if body.whatami() == role
            ));
        }
    }

    /// A JOIN is a group's message and no step of a link's establishment, so the projection told
    /// no state answers it with the framing error the establishment ends on. Turned red by a JOIN
    /// projected to no event, which an establishment would wait past.
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_join_is_a_framing_error_to_the_projection_told_no_state() {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        let wire = join_wire(wire_const::FLAG_T_JOIN_S, &sample());
        let frame = parse_inbound(&wire).expect("decode the join");
        assert!(matches!(frame, InboundFrame::Join { .. }));
        assert!(matches!(
            inbound_to_fsm_event(&frame),
            Some(E::FramingError)
        ));
    }
}

// ── R311y668 (§1.2a) — the NAME. `kind_name` is the word a reader's listing puts
//    on the line, and until this round it came from the leading token of a
//    derived `Debug` rendering, in a crate that could not match these variants.
//    Every name below is asserted over a real `parse_inbound` decode of real
//    wire, on the house rule the `Debug` tests above follow: a name proven over
//    a hand-built value proves the constructor, not the decoder. ──
#[cfg(test)]
mod kind_name_tests {
    use super::*;
    use alloc::vec::Vec;

    /// Every variant this build can reach, as (wire, expected name).
    ///
    /// A VECTOR and not one test per variant, so the distinctness assertion
    /// below sees the whole set at once — two arms answering the same word is a
    /// listing that silently merges two message kinds, and no per-variant test
    /// can see it.
    // `vec![]` cannot express this: every element is `#[cfg]`-gated, and a macro
    // literal has no place to put the attribute. The lint is reading the shape and
    // not the reason.
    #[allow(clippy::vec_init_then_push)]
    fn reachable() -> Vec<(Vec<u8>, &'static str)> {
        let mut cases: Vec<(Vec<u8>, &'static str)> = Vec::new();

        #[cfg(feature = "codec-init-body")]
        // version, cbyte (zid_len-1 = 0, whatami peer), then the 1-byte zid.
        cases.push((
            alloc::vec![wire_const::T_MID_INIT, 0x09, 0x01, 0xAA],
            "Init",
        ));

        #[cfg(feature = "codec-open-body")]
        // The ACK form: `a` clears the cookie fields, so lease + initial_sn is
        // the whole body.
        cases.push((
            alloc::vec![
                wire_const::T_MID_OPEN | wire_const::FLAG_T_OPEN_A,
                0x0A,
                0x01
            ],
            "Open",
        ));

        #[cfg(feature = "codec-close")]
        cases.push((alloc::vec![wire_const::T_MID_CLOSE, 0x00], "Close"));

        #[cfg(feature = "codec-keep-alive")]
        cases.push((alloc::vec![wire_const::T_MID_KEEP_ALIVE], "KeepAlive"));

        #[cfg(all(feature = "alloc", feature = "codec-frame"))]
        cases.push((
            alloc::vec![
                wire_const::T_MID_FRAME | wire_const::FLAG_T_FRAME_R,
                0x07,
                0xEE
            ],
            "Frame",
        ));

        #[cfg(all(feature = "alloc", feature = "reassembly"))]
        cases.push((
            alloc::vec![
                wire_const::T_MID_FRAGMENT | wire_const::FLAG_T_FRAME_R,
                0x09,
                b'h'
            ],
            "Fragment",
        ));

        #[cfg(all(feature = "alloc", feature = "codec-join"))]
        {
            let join = wz_codecs::join::Join {
                version: 0x09,
                cbyte: (3 << 4) | 0x01,
                zid:
                    sce_forge_runtime::codec::Bytes::try_from(&[0xA0u8, 0xA1, 0xA2, 0xA3] as &[u8])
                        .unwrap(),
                s: Some(wz_codecs::join::JoinS {
                    sn_res: 0x00,
                    batch_size: 0x1000,
                }),
                lease: 10_000,
                next_sn_reliable: 7,
                next_sn_best_effort: 9,
            };
            let mut wire = alloc::vec![wire_const::T_MID_JOIN | wire_const::FLAG_T_JOIN_S];
            wire.extend_from_slice(&join.encode_to_vec());
            cases.push((wire, "Join"));
        }

        // ALWAYS present: the fall-through arm is ungated, and a MID outside
        // every namespace is the one case a build with no codec feature at all
        // can still reach.
        cases.push((alloc::vec![0x1F], "Unknown"));
        cases
    }

    /// The names this build MUST be able to produce, stated INDEPENDENTLY of the
    /// vector above.
    ///
    /// The redundancy is the point, and it is the R311y634 rule: pin a SET,
    /// never a count. It is also not hypothetical — it is what went wrong while
    /// this test was being written. This crate's DEFAULT features carry no
    /// `codec-*` at all, so `cargo test -p wz-session-core` reaches only the
    /// ungated fall-through: the vector held ONE case and the suite reported ok
    /// with a deliberately wrong `Init => "Open"` sitting in the tree. A test
    /// that can pass by having nothing to check is not a gate, and the fix has
    /// two halves — this pin, and the lane that runs the module with the
    /// features ON (`scripts/run-ci.sh`, Layer C1bw).
    // `vec![]` cannot express this: every element is `#[cfg]`-gated, and a macro
    // literal has no place to put the attribute. The lint is reading the shape and
    // not the reason.
    #[allow(clippy::vec_init_then_push)]
    fn expected_names() -> Vec<&'static str> {
        let mut want: Vec<&'static str> = Vec::new();
        #[cfg(feature = "codec-init-body")]
        want.push("Init");
        #[cfg(feature = "codec-open-body")]
        want.push("Open");
        #[cfg(feature = "codec-close")]
        want.push("Close");
        #[cfg(feature = "codec-keep-alive")]
        want.push("KeepAlive");
        #[cfg(all(feature = "alloc", feature = "codec-frame"))]
        want.push("Frame");
        #[cfg(all(feature = "alloc", feature = "reassembly"))]
        want.push("Fragment");
        #[cfg(all(feature = "alloc", feature = "codec-join"))]
        want.push("Join");
        want.push("Unknown");
        want
    }

    #[test]
    fn the_fixture_vector_reaches_every_variant_this_build_has() {
        let got: Vec<&'static str> = reachable().into_iter().map(|(_, n)| n).collect();
        for want in expected_names() {
            assert!(
                got.contains(&want),
                "`{want}` is a variant this build compiles and no fixture \
                 reaches it, so nothing checks its name: {got:?}"
            );
        }
    }

    #[test]
    fn every_reachable_variant_is_named_by_its_own_identifier() {
        for (wire, expected) in reachable() {
            let frame = parse_inbound(&wire).expect("the fixture wire decodes");
            assert_eq!(
                frame.kind_name(),
                expected,
                "wire {wire:02X?} decoded to {frame:?}, whose name must be \
                 `{expected}` -- a name that disagrees with the variant is how a \
                 listing renames a message without saying so"
            );
        }
    }

    /// The names must be pairwise DISTINCT. A word reused across two arms makes
    /// a listing report two message kinds as one, which reads as a capture that
    /// carried more of the first and none of the second.
    ///
    /// Over what `kind_name` ACTUALLY answers and not over the expectations in
    /// the vector: those are literals in this file, so a distinctness check on
    /// them would only assert that this file's own list has no duplicate in it.
    /// Measured while writing it — a probe changing `Init` to answer `"Open"`
    /// left that version of this test green.
    #[test]
    fn no_two_variants_answer_the_same_name() {
        let mut names: Vec<&'static str> = reachable()
            .into_iter()
            .map(|(wire, _)| {
                parse_inbound(&wire)
                    .expect("the fixture wire decodes")
                    .kind_name()
            })
            .collect();
        let before = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), before, "two variants share a name: {names:?}");
    }

    /// R2102 (open-debt item 524) — THE NUMBER IS PINNED, because it is an ABI.
    ///
    /// `kind_code` is what a C consumer of the live door switches on, and a
    /// consumer compiled today against `WZ_DISSECT_KIND_FRAME == 5` reads that
    /// value for as long as the library it links exports the symbol. So the
    /// number is not free to move the way an internal discriminant would be,
    /// and the literal below is where it is held down.
    ///
    /// Asserted over a real `parse_inbound` decode, on this module's own house
    /// rule: a code proven over a hand-built value proves the constructor and
    /// not the decoder. The table is keyed by the NAME so the two projections
    /// are checked against each other in one place — a round that renumbered
    /// one arm and not the other fails here rather than in a consumer.
    #[test]
    fn every_reachable_variant_answers_its_pinned_code() {
        for (wire, name) in reachable() {
            let want: u8 = match name {
                "Init" => 1,
                "Open" => 2,
                "Close" => 3,
                "KeepAlive" => 4,
                "Frame" => 5,
                "Fragment" => 6,
                "Join" => 7,
                "Oam" => 8,
                "Unknown" => 255,
                // A NAME this table does not know is a kind the enum gained
                // with no number written down for it, which is precisely the
                // event a consumer cannot survive silently.
                other => panic!(
                    "`{other}` is a message kind with no pinned code. Add it \
                     here AND to `wz_dissect.h`'s WZ_DISSECT_KIND_* set in the \
                     same commit -- a code a consumer has never been told \
                     about is one it has no case for."
                ),
            };
            let frame = parse_inbound(&wire).expect("the fixture wire decodes");
            assert_eq!(
                frame.kind_code(),
                want,
                "wire {wire:02X?} decoded to `{name}`, whose pinned code is \
                 {want} -- a code that moves renames a message for every \
                 consumer already compiled against it"
            );
        }
    }

    /// Turned red by a kind whose number reads back as another, or as none.
    #[test]
    fn a_kind_s_number_reads_back_as_that_kind_and_no_other_number_does() {
        let read: Vec<u8> = (0..=u8::MAX)
            .filter(|code| FrameKind::of_code(*code).is_some_and(|kind| kind as u8 == *code))
            .collect();
        let named: Vec<u8> = (0..=u8::MAX)
            .filter(|code| FrameKind::of_code(*code).is_some())
            .collect();
        assert_eq!(read, named);
        assert_eq!(named, [1, 2, 3, 4, 5, 6, 7, 8, 9, 255]);
        for (wire, name) in reachable() {
            let frame = parse_inbound(&wire).expect("the fixture wire decodes");
            assert_eq!(
                FrameKind::of_code(frame.kind_code()),
                Some(frame.kind()),
                "{name}"
            );
        }
    }

    /// The codes must be pairwise DISTINCT, for the reason the names must be:
    /// two arms answering one number makes a live tap report two message kinds
    /// as one, which reads as traffic that carried more of the first and none
    /// of the second.
    ///
    /// Over what `kind_code` ACTUALLY answers rather than over the table in the
    /// test above — those are literals in this file, so a distinctness check on
    /// them would assert only that this file's own list has no duplicate.
    #[test]
    fn no_two_variants_answer_the_same_code() {
        let mut codes: Vec<u8> = reachable()
            .into_iter()
            .map(|(wire, _)| {
                parse_inbound(&wire)
                    .expect("the fixture wire decodes")
                    .kind_code()
            })
            .collect();
        let before = codes.len();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), before, "two variants share a code: {codes:?}");
    }
}

// The priority of a Frame / Fragment is read from the transport QoS, which is
// told by its identity: `frame::ext::QoS = zextz64!(0x1, true)`, header `0x31`
// (`commons/zenoh-protocol/src/transport/frame.rs` @
// `pub type QoS = zextz64!(0x1, true);`), matched by `iext::eid`
// (`commons/zenoh-codec/src/transport/frame.rs` @ `ext::QoS::ID => {`). The
// same id with the mandatory bit clear is an unknown extension there.
#[cfg(all(test, feature = "alloc", feature = "codec-frame"))]
mod frame_qos_identity_tests {
    use super::*;
    use crate::ext_header::{lookalike_headers, network_eid, EXT_FLAG_Z};
    use crate::transport_profile::ExtEntryOwnedVariant;
    use wz_codecs::ext_zint::ExtZint;

    fn zint(header: u8, value: u64) -> ExtEntryOwned {
        ExtEntryOwned {
            header,
            body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint { value }),
        }
    }

    #[test]
    fn the_transport_qos_is_told_by_its_identity_not_its_id() {
        let want = crate::qos::Priority::from_wire(3);
        for header in [
            network_eid::TRANSPORT_QOS,
            network_eid::TRANSPORT_QOS | EXT_FLAG_Z,
        ] {
            assert_eq!(
                ext_qos_priority(&[zint(header, 3)]),
                want,
                "{header:#04x} is the transport QoS"
            );
        }
        for header in lookalike_headers(network_eid::TRANSPORT_QOS).filter(|h| (h >> 5) & 3 == 1) {
            assert_eq!(
                ext_qos_priority(&[zint(header, 3)]),
                crate::qos::Priority::DEFAULT,
                "{header:#04x} shares only the id with the transport QoS"
            );
        }
    }

    /// A Frame that carries its QoS twice is read by the last, as upstream's Frame and Fragment
    /// decoders read it: their QoS arm assigns each entry it meets
    /// (`commons/zenoh-codec/src/transport/frame.rs` @ `ext_qos = q;`,
    /// `commons/zenoh-codec/src/transport/fragment.rs` @ `ext_qos = q;`).
    #[test]
    fn a_repeated_transport_qos_is_read_by_its_last_entry() {
        let chain = [
            zint(network_eid::TRANSPORT_QOS | EXT_FLAG_Z, 3),
            zint(network_eid::TRANSPORT_QOS, 5),
        ];
        assert_eq!(ext_qos_priority(&chain), crate::qos::Priority::from_wire(5));
    }
}

// An Init declares no MANDATORY extension, so one with the M bit set is refused
// whatever its id: upstream's reader matches `iext::eid(ext)` against the nine
// it knows, every one of them `zextX!(_, false)`
// (`commons/zenoh-codec/src/transport/init.rs` @ `match iext::eid(ext) {`), and
// `extension::skip` refuses what is left when it is mandatory. The decode arm
// used to refuse by the 4-bit id against a list of ids, which let `0x58`, the
// region name as a mandatory ZBuf, through as a KNOWN extension; the decode now
// reads every chain and the participant seam judges it, as for every other
// transport message.
#[cfg(all(
    test,
    feature = "codec-init-body",
    feature = "session-unicast",
    feature = "session-unicast-accept"
))]
mod init_mandatory_identity_tests {
    use super::*;
    use alloc::vec::Vec;

    /// An InitSyn with one extension chain entry: header, then the body the
    /// header's encoding needs (nothing, a zint 0, a ZBuf of length 0).
    fn init_with(header: u8) -> Vec<u8> {
        // version, cbyte (zid_len-1 = 0, whatami peer), the 1-byte zid.
        let mut wire = alloc::vec![
            wire_const::T_MID_INIT | wire_const::FLAG_T_Z,
            0x09,
            0x01,
            0xAA
        ];
        wire.push(header);
        if (header >> 5) & 3 != 0 {
            wire.push(0x00);
        }
        wire
    }

    #[test]
    fn a_mandatory_extension_is_refused_on_an_init_whatever_its_id() {
        use crate::ext_admit::ExtAdmission;
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        for id in 0u8..16 {
            for enc in 0u8..3 {
                let optional = id | (enc << 5);
                let mandatory = optional | crate::ext_header::EXT_FLAG_M;
                let frame = parse_inbound(&init_with(optional)).expect("the optional one decodes");
                assert_eq!(
                    frame.ext_admission(crate::ext_admit::ChainRules::BUILD),
                    ExtAdmission::Admissible,
                    "{optional:#04x} is not mandatory and is skipped"
                );
                assert!(matches!(
                    inbound_to_fsm_event(&frame),
                    Some(E::InitSynReceived)
                ));
                let frame = parse_inbound(&init_with(mandatory)).expect("the decode reads it");
                assert_eq!(
                    frame.ext_admission(crate::ext_admit::ChainRules::BUILD),
                    ExtAdmission::UnknownMandatory { eid: mandatory },
                    "{mandatory:#04x} is mandatory and unknown"
                );
                assert!(matches!(
                    inbound_to_fsm_event(&frame),
                    Some(E::FramingError)
                ));
            }
        }
    }
}

// A link's question of a datagram from a source it has no session with: does it ask
// for one? A header read (`crate::datagram_peer::is_init_syn`, where its own cases
// are tested), so it must agree with what the full decode calls an InitSyn.
#[cfg(all(test, feature = "codec-init-body", feature = "session-unicast"))]
mod init_syn_header_tests {
    use super::*;
    use crate::datagram_peer::is_init_syn;

    #[test]
    fn it_agrees_with_the_full_decode() {
        for wire in [
            alloc::vec![wire_const::T_MID_INIT, 0x09, 0x01, 0xAA],
            alloc::vec![
                wire_const::T_MID_INIT | wire_const::FLAG_T_INIT_A,
                0x09,
                0x01,
                0xAA,
                0x00
            ],
        ] {
            let decoded_as_syn = matches!(
                parse_inbound(&wire),
                Ok(InboundFrame::Init { is_ack: false, .. })
            );
            assert_eq!(is_init_syn(&wire), decoded_as_syn, "{wire:?}");
        }
    }
}

// The zid an INIT names is refused where the message is read when it is zero, as zenoh's
// decoder refuses it; its length is the header's four bits plus one, so always 1..=16.
#[cfg(all(test, feature = "codec-init-body"))]
mod init_zid_tests {
    use super::*;
    use crate::session_zid::ZidError;

    /// An InitSyn from a peer whose zid is `zid`, with no sizing fields and no extensions.
    fn init_syn(zid: &[u8]) -> alloc::vec::Vec<u8> {
        let mut wire = alloc::vec![
            wire_const::T_MID_INIT,
            0x09,
            0x01 | (((zid.len() as u8) - 1) << 4)
        ];
        wire.extend_from_slice(zid);
        wire
    }

    #[test]
    fn an_init_naming_a_zero_zid_is_refused_and_a_zid_with_zero_bytes_is_not() {
        assert_eq!(
            parse_inbound(&init_syn(&[0x00])).err(),
            Some(InboundParseError::InvalidZid(ZidError::AllZero { len: 1 }))
        );
        assert_eq!(
            parse_inbound(&init_syn(&[0x00; 16])).err(),
            Some(InboundParseError::InvalidZid(ZidError::AllZero { len: 16 }))
        );
        // Control: the same message with one byte that is not zero is read, wherever it lies.
        assert!(matches!(
            parse_inbound(&init_syn(&[0x00, 0x01])),
            Ok(InboundFrame::Init { is_ack: false, .. })
        ));
        assert!(matches!(
            parse_inbound(&init_syn(&[0xAA])),
            Ok(InboundFrame::Init { is_ack: false, .. })
        ));
    }

    /// An Init whose role bits name none of the three is refused by a participant, as zenoh's
    /// decoder refuses it (`commons/zenoh-codec/src/transport/init.rs` @
    /// `_ => return Err(DidntRead),`), and read by an observer with the bits it carries. CONTROL:
    /// the same Init of each role is read by both. Turned red by a role the participant's read
    /// does not judge, or one the observer's read refuses.
    #[test]
    fn an_init_of_no_role_is_refused_by_a_participant_and_read_by_an_observer() {
        for role in 0b00..=0b11u8 {
            let mut wire = init_syn(&[0xAA]);
            wire[2] = (wire[2] & !0b11) | role;
            let refused = (role == 0b11).then_some(InboundParseError::UndefinedRole);
            assert_eq!(parse_inbound(&wire).err(), refused, "{role:#04b}");
            match parse_inbound_observed(&wire) {
                Ok((InboundFrame::Init { body, .. }, _)) => assert_eq!(body.whatami(), role),
                other => panic!("not an Init: {other:?}"),
            }
        }
    }
}

/// The in-place reader of a control message is held to the decoder: on every wire, and on every
/// prefix of it, the two read the same facts, the same extent, the same chain verdict and the
/// same event, or refuse with the same error.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "session-unicast"
))]
mod control_read_tests {
    use super::*;
    use alloc::{format, vec, vec::Vec};

    // `vec![]` cannot express this: elements are `#[cfg]`-gated.
    #[allow(clippy::vec_init_then_push)]
    fn wires() -> Vec<Vec<u8>> {
        use wire_const::*;
        let mut wires: Vec<Vec<u8>> = Vec::new();
        #[cfg(feature = "codec-init-body")]
        {
            // version, cbyte (zid length - 1 in the high nibble, the role below), the zid.
            wires.push(vec![T_MID_INIT, 0x09, 0x01, 0xAA]);
            // A zid of one zero byte names no node.
            wires.push(vec![T_MID_INIT, 0x09, 0x01, 0x00]);
            // The S pair: sn_res, then batch_size little-endian.
            wires.push(vec![
                T_MID_INIT | FLAG_T_INIT_S,
                0x09,
                0x01,
                0xAA,
                0x00,
                0x00,
                0x10,
            ]);
            // An InitAck with a cookie, and with the S pair and a cookie.
            wires.push(vec![
                T_MID_INIT | FLAG_T_INIT_A,
                0x09,
                0x12,
                0xAA,
                0xBB,
                0x03,
                0x01,
                0x02,
                0x03,
            ]);
            wires.push(vec![
                T_MID_INIT | FLAG_T_INIT_A | FLAG_T_INIT_S,
                0x09,
                0x12,
                0xAA,
                0xBB,
                0x00,
                0x00,
                0x08,
                0x02,
                0xC0,
                0xC1,
            ]);
            // A chain: a z64 at id 0x7, then a mandatory unit extension of an id no Init defines.
            wires.push(vec![T_MID_INIT | FLAG_T_Z, 0x09, 0x01, 0xAA, 0x27, 0x01]);
            wires.push(vec![T_MID_INIT | FLAG_T_Z, 0x09, 0x01, 0xAA, 0x1F]);
            wires.push(vec![
                T_MID_INIT | FLAG_T_Z,
                0x09,
                0x01,
                0xAA,
                0xA7,
                0x01,
                0x1F,
            ]);
            // Two patch levels and a region name: the first of each is read. A region name of no
            // bytes, and one that is no UTF-8, are no names.
            wires.push(vec![
                T_MID_INIT | FLAG_T_Z,
                0x09,
                0x01,
                0xAA,
                0xA7,
                0x01,
                0xA7,
                0x00,
                0x48,
                0x01,
                b's',
            ]);
            wires.push(vec![T_MID_INIT | FLAG_T_Z, 0x09, 0x01, 0xAA, 0x48, 0x00]);
            wires.push(vec![
                T_MID_INIT | FLAG_T_Z,
                0x09,
                0x01,
                0xAA,
                0x48,
                0x01,
                0xFF,
            ]);
            // A zid that names no node behind a chain the rule refuses: the zid is refused.
            wires.push(vec![T_MID_INIT | FLAG_T_Z, 0x09, 0x01, 0x00, 0x1F]);
            // Another version.
            wires.push(vec![T_MID_INIT, 0x08, 0x01, 0xAA]);
            // Role bits that name no role: alone, beside a zid that names no node, and before a
            // chain the rule refuses.
            wires.push(vec![T_MID_INIT, 0x09, 0x03, 0xAA]);
            wires.push(vec![T_MID_INIT, 0x09, 0x03, 0x00]);
            wires.push(vec![T_MID_INIT | FLAG_T_Z, 0x09, 0x03, 0xAA, 0x1F]);
        }
        #[cfg(feature = "codec-open-body")]
        {
            // lease, initial_sn; the T flag writes the lease in seconds.
            wires.push(vec![T_MID_OPEN | FLAG_T_OPEN_A, 0x0A, 0x01]);
            wires.push(vec![T_MID_OPEN | FLAG_T_OPEN_A | FLAG_T_OPEN_T, 0x0A, 0x01]);
            // An OpenSyn echoes a cookie.
            wires.push(vec![T_MID_OPEN, 0x0A, 0x01, 0x02, 0xC1, 0xC2]);
            wires.push(vec![T_MID_OPEN | FLAG_T_Z, 0x0A, 0x01, 0x00, 0x27, 0x01]);
            // A remote bound that is neither bound, read before a valid one; and a valid one
            // behind an entry no reader takes.
            wires.push(vec![
                T_MID_OPEN | FLAG_T_OPEN_A | FLAG_T_Z,
                0x0A,
                0x01,
                0xA7,
                0x02,
                0x27,
                0x01,
            ]);
            wires.push(vec![
                T_MID_OPEN | FLAG_T_OPEN_A | FLAG_T_Z,
                0x0A,
                0x01,
                0x82,
                0x27,
                0x00,
            ]);
        }
        #[cfg(feature = "codec-close")]
        {
            // A Close whose chain the rule refuses.
            wires.push(vec![T_MID_CLOSE | FLAG_T_Z, 0x00, 0x1F]);
        }
        #[cfg(feature = "codec-close")]
        {
            wires.push(vec![T_MID_CLOSE, 0x00]);
            wires.push(vec![T_MID_CLOSE | FLAG_T_CLOSE_S, 0x07]);
        }
        #[cfg(feature = "codec-keep-alive")]
        {
            wires.push(vec![T_MID_KEEP_ALIVE]);
            wires.push(vec![T_MID_KEEP_ALIVE | FLAG_T_Z, 0x1F]);
        }
        wires.push(vec![T_MID_FRAME | FLAG_T_FRAME_R, 0x07, 0xEE]);
        wires.push(vec![T_MID_FRAGMENT | FLAG_T_FRAGMENT_R, 0x09, b'h']);
        // The OAM's four encodings, the last reserved.
        wires.push(vec![T_MID_OAM, 0x01]);
        wires.push(vec![T_MID_OAM | 0x20, 0x01, 0x05]);
        wires.push(vec![T_MID_OAM | 0x40, 0x01, 0x02, 0xAB, 0xCD]);
        wires.push(vec![T_MID_OAM | 0x60, 0x01]);
        wires.push(vec![T_MID_OAM | FLAG_T_Z, 0x01, 0x27, 0x01]);
        // A ZBuf extension (id 0x2, not mandatory), read to its end and copied nowhere.
        wires.push(vec![T_MID_OAM | FLAG_T_Z, 0x01, 0x42, 0x02, 0xAB, 0xCD]);
        let mut oam = vec![T_MID_OAM | FLAG_T_Z, 0x01];
        oam.extend(every_entry_shape());
        wires.push(oam);
        #[cfg(feature = "codec-join")]
        {
            let join = wz_codecs::join::Join {
                version: 0x09,
                cbyte: (3 << 4) | 0x01,
                zid:
                    sce_forge_runtime::codec::Bytes::try_from(&[0xA0u8, 0xA1, 0xA2, 0xA3] as &[u8])
                        .unwrap(),
                s: Some(wz_codecs::join::JoinS {
                    sn_res: 0x00,
                    batch_size: 0x1000,
                }),
                lease: 10_000,
                next_sn_reliable: 7,
                next_sn_best_effort: 9,
            };
            let mut wire = vec![T_MID_JOIN | FLAG_T_JOIN_S];
            wire.extend_from_slice(&join.encode_to_vec());
            let joins = wires.len();
            wires.push(wire.clone());
            // The QoS extension (id 0x1, mandatory, a ZBuf) behind the body.
            wire[0] |= FLAG_T_Z;
            wire.extend_from_slice(&[0x51, 0x02, 0xAB, 0xCD]);
            wires.push(wire);
            let mut shapes = vec![T_MID_JOIN | FLAG_T_JOIN_S | FLAG_T_Z];
            shapes.extend_from_slice(&join.encode_to_vec());
            shapes.extend(every_entry_shape());
            wires.push(shapes);
            // A zid of zeros, which names no node: refused by both readers, after the chain.
            let unnamed = wz_codecs::join::Join {
                zid: sce_forge_runtime::codec::Bytes::try_from(&[0u8, 0, 0, 0] as &[u8]).unwrap(),
                ..join
            };
            let mut wire = vec![T_MID_JOIN | FLAG_T_JOIN_S];
            wire.extend_from_slice(&unnamed.encode_to_vec());
            wires.push(wire.clone());
            // Role bits that name no role, beside that zid and beside one that names a node.
            wire[2] |= 0b11;
            wires.push(wire);
            let mut roleless = wires[joins].clone();
            roleless[2] |= 0b11;
            wires.push(roleless);
        }
        wires.push(vec![0x1F]);
        wires
    }

    /// A chain of every shape an entry takes, each but the last flagged as followed: a unit, a
    /// z64, a ZBuf of no bytes and one of 300, and an encoding no extension names. A JOIN read past
    /// or OAM reads it with no walk past its read, so the agreement on it is what holds that a
    /// second walk of the chain would refuse nothing.
    fn every_entry_shape() -> Vec<u8> {
        let mut chain = vec![0x82, 0xA1, 0x7F, 0xC2, 0x00, 0xC2, 0xAC, 0x02];
        chain.extend(core::iter::repeat_n(0x5A, 300));
        chain.push(0x62);
        chain
    }

    /// The refusal of `frame`'s chain by this build's rules, as a participant reports it.
    fn chain_refusal(frame: &InboundFrame) -> Option<InboundParseError> {
        frame
            .ext_admission(crate::ext_admit::ChainRules::BUILD)
            .refusal()
    }

    /// Whether `error` is the refusal of an entry of a chain.
    fn is_chain_refusal(error: &InboundParseError) -> bool {
        use InboundParseError as E;
        matches!(
            error,
            E::UnknownMandatoryExt { .. } | E::ReservedExtEncoding { .. } | E::MalformedExt { .. }
        )
    }

    /// The reader against the decoder on one wire.
    fn agree_on(wire: &[u8]) {
        slot_agrees_on(wire);
        let mid = wire.first().map(|header| header & 0x1F);
        let read = control_read_of(crate::ext_admit::ChainRules::BUILD, wire);
        // A Frame or a Fragment is the in-place receive's to read; handed here it is a message
        // this reader does not take, of an extent it does not know.
        if matches!(
            mid,
            Some(wire_const::T_MID_FRAME | wire_const::T_MID_FRAGMENT)
        ) {
            let (message, used) = read.unwrap_or_else(|err| panic!("{wire:02x?}: {err:?}"));
            assert!(
                matches!(message.facts(), ControlFacts::Unread(_)),
                "{wire:02x?}"
            );
            assert_eq!(used, 0, "{wire:02x?}");
            return;
        }
        // The read refuses the message whose chain the rule refuses, which the decode keeps.
        let decoded = match parse_inbound_consuming(wire) {
            Ok((frame, used)) => match chain_refusal(&frame) {
                Some(refusal) => Err(refusal),
                None => Ok((frame, used)),
            },
            Err(error) => Err(error),
        };
        match (read, decoded) {
            (Ok((message, used)), Ok((frame, decoded_used))) => {
                let facts = message.facts();
                let frame_facts = frame.control_facts();
                // The facts are of one type whichever read gave them; the chains are of two, and
                // agree entry by entry.
                assert_eq!(
                    format!("{facts:?}"),
                    format!("{frame_facts:?}"),
                    "{wire:02x?}"
                );
                assert_eq!(
                    format!("{:?}", message.chain()),
                    format!("{:?}", frame.control_chain()),
                    "{wire:02x?}"
                );
                assert_eq!(used, decoded_used, "{wire:02x?}");
                assert_eq!(
                    format!("{:?}", control_event(facts)),
                    format!("{:?}", inbound_to_fsm_event(&frame)),
                    "{wire:02x?}"
                );
                // What the walk of the read answered for the chain's readers is what a walk of
                // the held chain answers.
                #[cfg(feature = "codec-init-body")]
                if matches!(facts, ControlFacts::Init(_)) {
                    assert_eq!(
                        message.chain().patch_and_region(),
                        frame.control_chain().patch_and_region(),
                        "{wire:02x?}"
                    );
                    #[cfg(feature = "static-key-ids")]
                    assert_eq!(
                        message.chain().key_table_digest(),
                        frame.control_chain().key_table_digest(),
                        "{wire:02x?}"
                    );
                }
                #[cfg(feature = "codec-open-body")]
                if matches!(facts, ControlFacts::Open(_)) {
                    assert_eq!(
                        message.chain().remote_bound(),
                        frame.control_chain().remote_bound(),
                        "{wire:02x?}"
                    );
                }
            }
            (Err(read), Err(decoded)) => {
                // The read stops at the entry its chain refuses; the decode reads on, and may
                // refuse what is behind it.
                if !(is_chain_refusal(&read) && !is_chain_refusal(&decoded)) {
                    assert_eq!(format!("{read:?}"), format!("{decoded:?}"), "{wire:02x?}");
                }
            }
            (read, decoded) => panic!(
                "{wire:02x?}: read {:?}, decoded {:?}",
                read.map(|(message, used)| (format!("{:?}", message.facts()), used)),
                decoded.map(|(frame, used)| (frame.kind_name(), used))
            ),
        }
    }

    /// The receive's read into its slot against the decoder on one wire: the same extent, facts
    /// and event, or the same refusal, a JOIN and an OAM included, of which it keeps nothing.
    fn slot_agrees_on(wire: &[u8]) {
        let mut slot = InboundFrame::Unknown { mid: 0 };
        let into =
            parse_inbound_consuming_into(crate::ext_admit::ChainRules::BUILD, wire, &mut slot);
        match (into, parse_inbound_consuming(wire)) {
            (Ok(used), Ok((frame, decoded_used))) => {
                assert_eq!(used, decoded_used, "{wire:02x?}");
                assert_eq!(
                    format!("{:?}", slot.control_facts()),
                    format!("{:?}", frame.control_facts()),
                    "{wire:02x?}"
                );
                assert_eq!(
                    format!("{:?}", inbound_to_fsm_event(&slot)),
                    format!("{:?}", inbound_to_fsm_event(&frame)),
                    "{wire:02x?}"
                );
            }
            // A JOIN and an OAM are read there by the read that refuses their chain, which stops at
            // the entry it refuses.
            (Err(into), Ok((frame, _))) if is_chain_refusal(&into) => {
                assert_eq!(chain_refusal(&frame), Some(into), "{wire:02x?}");
            }
            (Err(into), Err(decoded)) => {
                if !(is_chain_refusal(&into) && !is_chain_refusal(&decoded)) {
                    assert_eq!(format!("{into:?}"), format!("{decoded:?}"), "{wire:02x?}");
                }
            }
            (into, decoded) => panic!(
                "{wire:02x?}: into the slot {into:?}, decoded {:?}",
                decoded.map(|(frame, used)| (frame.kind_name(), used))
            ),
        }
    }

    /// A transport OAM with a ZBuf extension and a ZBuf body is read into the receive's slot to
    /// its end and kept as nothing but its id; the observer's read keeps the body and the chain.
    #[test]
    fn the_receive_keeps_nothing_of_an_oam_the_observer_reads_whole() {
        let wire = [
            wire_const::T_MID_OAM | wire_const::FLAG_T_Z | 0x40,
            0x01,
            0x42,
            0x02,
            0xAB,
            0xCD,
            0x02,
            0xEE,
            0xFF,
        ];
        let mut slot = InboundFrame::Unknown { mid: 0 };
        let used =
            parse_inbound_consuming_into(crate::ext_admit::ChainRules::BUILD, &wire, &mut slot)
                .expect("an OAM");
        assert_eq!(used, wire.len());
        assert!(matches!(
            slot,
            InboundFrame::Refused {
                mid: wire_const::T_MID_OAM
            }
        ));
        assert!(matches!(slot.control_facts(), ControlFacts::Unhandled));
        assert_eq!(slot.kind_code(), 8);
        match parse_inbound(&wire).expect("an OAM") {
            InboundFrame::Oam {
                body, extensions, ..
            } => {
                assert_eq!(body, [0xEE, 0xFF]);
                assert_eq!(extensions.len(), 1);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_in_place_reader_agrees_with_the_decoder_on_every_wire_and_prefix() {
        for wire in wires() {
            for end in 0..=wire.len() {
                agree_on(&wire[..end]);
            }
        }
    }

    /// The wires the decoder is known to read are read by the in-place reader too, so the
    /// agreement above is not an agreement of two refusals.
    #[test]
    fn the_in_place_reader_reads_the_handshake_facts() {
        #[cfg(feature = "codec-init-body")]
        {
            let wire = [
                wire_const::T_MID_INIT | wire_const::FLAG_T_INIT_A,
                0x09,
                0x12,
                0xAA,
                0xBB,
                0x03,
                0x01,
                0x02,
                0x03,
            ];
            let (message, used) =
                control_read_of(crate::ext_admit::ChainRules::BUILD, &wire).expect("an InitAck");
            assert_eq!(used, wire.len());
            match message.facts() {
                ControlFacts::Init(init) => {
                    assert!(init.is_ack);
                    assert_eq!(init.version, 0x09);
                    assert_eq!(init.whatami, 0x02);
                    assert_eq!(init.zid.as_deref(), Some(&[0xAA, 0xBB][..]));
                    assert_eq!(init.cookie, Some(&[0x01u8, 0x02, 0x03][..]));
                    assert!(init.s.is_none());
                }
                other => panic!("{other:?}"),
            }
            assert!(matches!(
                control_read_of(
                    crate::ext_admit::ChainRules::BUILD,
                    &[wire_const::T_MID_INIT, 0x09, 0x01, 0x00]
                ),
                Err(InboundParseError::InvalidZid(_))
            ));
        }
        #[cfg(feature = "codec-open-body")]
        {
            let wire = [
                wire_const::T_MID_OPEN | wire_const::FLAG_T_OPEN_A | wire_const::FLAG_T_OPEN_T,
                0x0A,
                0x01,
            ];
            let (message, _) =
                control_read_of(crate::ext_admit::ChainRules::BUILD, &wire).expect("an OpenAck");
            match message.facts() {
                ControlFacts::Open(open) => {
                    assert!(open.is_ack);
                    assert_eq!(open.lease, 10_000, "seconds on the wire, milliseconds read");
                    assert_eq!(open.initial_sn, 1);
                }
                other => panic!("{other:?}"),
            }
        }
        #[cfg(feature = "codec-close")]
        {
            let (message, _) = control_read_of(
                crate::ext_admit::ChainRules::BUILD,
                &[wire_const::T_MID_CLOSE | wire_const::FLAG_T_CLOSE_S, 0x07],
            )
            .expect("a Close");
            assert!(matches!(
                message.facts(),
                ControlFacts::Close {
                    reason: 0x07,
                    session: true
                }
            ));
        }
        // An OAM is read to its end; an id no reader takes is not read.
        let (message, used) = control_read_of(
            crate::ext_admit::ChainRules::BUILD,
            &[wire_const::T_MID_OAM, 0x01],
        )
        .expect("an OAM");
        assert!(matches!(message.facts(), ControlFacts::Unhandled));
        assert_eq!(used, 2);
        let (message, used) =
            control_read_of(crate::ext_admit::ChainRules::BUILD, &[0x1F]).expect("an unread id");
        assert!(matches!(message.facts(), ControlFacts::Unread(_)));
        assert_eq!(used, 0);
    }

    /// A Frame, a Fragment and an id of no transport message are answered unread, of an extent
    /// the reader cannot know, whatever bytes follow their header: none is read by the transport
    /// message's dispatch, whose default arm would read an unnamed id as an OAM and whose Frame
    /// arm would refuse a head cut short. Turned red by a reader that hands any of them to the
    /// dispatch.
    #[test]
    fn a_frame_a_fragment_and_an_unnamed_id_are_answered_unread_with_no_extent() {
        for unit in [
            &[wire_const::T_MID_FRAME][..],
            &[wire_const::T_MID_FRAME, 0x01, 0x1D][..],
            &[wire_const::T_MID_FRAGMENT][..],
            &[0x08, 0x01][..],
            &[0x1F][..],
        ] {
            let (message, used) = control_read_of(crate::ext_admit::ChainRules::BUILD, unit)
                .unwrap_or_else(|refused| panic!("{unit:02x?}: {refused:?}"));
            assert!(
                matches!(message.facts(), ControlFacts::Unread(_)),
                "{unit:02x?}"
            );
            assert_eq!(used, 0, "{unit:02x?}");
        }
    }

    /// A build that reads no Init answers one unread, of no extent, as it answers an id of no
    /// transport message, whether the codec crate leaves the Init's arm out or holds it by another
    /// consumer's feature. Turned red by an arm a build does not read refused as one left out.
    #[cfg(not(feature = "codec-init-body"))]
    #[test]
    fn a_build_that_reads_no_init_answers_one_unread() {
        let (message, used) = control_read_of(
            crate::ext_admit::ChainRules::BUILD,
            &[wire_const::T_MID_INIT, 0x09],
        )
        .expect("an Init this build does not read");
        assert!(matches!(message.facts(), ControlFacts::Unread(_)));
        assert_eq!(used, 0);
    }

    /// The readers every build links read the chain of an Init read where it lies, and it reads
    /// as the decoded message's owned chain does: the patch level (a z64 at id 0x7) and the
    /// region name (a ZBuf at id 0x8), with nothing of the chain copied out of the unit. A build
    /// without `handshake-regions` answers the region as none from either form of the chain, and
    /// on `session-slot` neither form keeps the region's entry, an extension the build does not
    /// read. Turned red by a reader that reads the region in a build without it, or not in one
    /// with it, or by a form of the chain that keeps an entry the other drops.
    #[cfg(feature = "codec-init-body")]
    #[test]
    fn the_chain_read_in_place_answers_the_readers_as_the_held_chain_does() {
        let wire = [
            wire_const::T_MID_INIT | wire_const::FLAG_T_Z,
            0x09,
            0x01,
            0xAA,
            0xA7,
            0x01,
            0x48,
            0x05,
            b'n',
            b'o',
            b'r',
            b't',
            b'h',
        ];
        let (message, used) = control_read_of(crate::ext_admit::ChainRules::BUILD, &wire)
            .expect("an InitSyn with a chain");
        assert_eq!(used, wire.len());
        assert!(matches!(message.facts(), ControlFacts::Init(_)));
        let (frame, _) = parse_inbound_consuming(&wire).expect("decoded");
        assert!(matches!(frame.control_facts(), ControlFacts::Init(_)));
        // Each read is judged over its own form of the chain.
        let read: ReadChain<'_> = message.chain();
        let held: HeldChain<'_> = frame.control_chain();
        fn answers<'f, C: ExtChainRead<'f>>(chain: C) {
            let north = crate::extregion::RegionName::new("north").expect("a region name");
            // A `session-slot` chain keeps only the extensions the build reads, and a build
            // without `handshake-regions` does not read the region name: its chain holds the
            // patch level alone, and the readers of its entries find no region in it.
            let keeps_region = cfg!(any(
                not(feature = "session-slot"),
                feature = "handshake-regions"
            ));
            let (kept, in_entries): (
                usize,
                Result<Option<crate::extregion::RegionName>, crate::extregion::RegionNameError>,
            ) = if keeps_region {
                (2, Ok(Some(north.clone())))
            } else {
                (1, Ok(None))
            };
            assert_eq!(chain.entries().count(), kept);
            assert_eq!(crate::extpatch::peer_patch_in(chain.entries()), 1);
            assert_eq!(
                crate::extregion::peer_patch_and_region_in(chain.entries()),
                (1, in_entries.clone())
            );
            assert_eq!(
                crate::extregion::peer_region_in(chain.entries()),
                in_entries
            );
            let region = if cfg!(feature = "handshake-regions") {
                Ok(Some(north))
            } else {
                Ok(None)
            };
            assert_eq!(chain.patch_and_region(), (1, region));
        }
        answers(read);
        answers(held);
        assert_eq!(format!("{read:?}"), format!("{held:?}"));
    }

    /// The readers of the extensions a build negotiates read an Init's chain where it lies as
    /// they read the decoded message's owned chain, each handed the entries the chain yields: the
    /// lowlatency, compression and unit QoS offers, wz's unit shared-memory offer beside
    /// upstream's `Shm` body, the authentication extension's body and each method's entry in
    /// it, and the multilink extension. Turned red by a reader that answers otherwise over one
    /// form of the chain, by a form that keeps an entry of a negotiated extension the other
    /// drops, or by a method handed another method's entry.
    #[cfg(all(
        feature = "codec-init-body",
        any(
            feature = "transport-lowlatency",
            feature = "transport-qos",
            feature = "session-extcompression",
            feature = "session-extshm",
            feature = "session-extauth"
        )
    ))]
    #[test]
    fn the_negotiated_extensions_read_in_place_answer_as_the_held_chain_does() {
        let wire = [
            wire_const::T_MID_INIT | wire_const::FLAG_T_Z,
            0x09,
            0x01,
            0xAA,
            // LowLatency, Compression and the unit QoS, each a unit with the chain flag.
            0x85,
            0x86,
            0x81,
            // Upstream's `Shm` ZBuf of two bytes, and wz's unit offer at the same id.
            0xC2,
            0x02,
            0x11,
            0x22,
            0x82,
            // The authentication extension, whose body is two method entries: pubkey's unit,
            // then usrpwd's z64 of 7.
            0xC3,
            0x03,
            0x81,
            0x22,
            0x07,
            // The multilink extension, a ZBuf of two bytes.
            0xC4,
            0x02,
            0xAB,
            0xCD,
            // The patch level, last.
            0x27,
            0x01,
        ];
        let (message, used) = control_read_of(crate::ext_admit::ChainRules::BUILD, &wire)
            .expect("an InitSyn with a chain");
        assert_eq!(used, wire.len());
        let (frame, _) = parse_inbound_consuming(&wire).expect("decoded");
        /// A method that admits a stage only when it is handed `expected`.
        #[cfg(feature = "session-extauth")]
        struct Expecting {
            id: u8,
            expected: Option<crate::auth_dispatch::AuthSubExt<&'static [u8]>>,
        }
        #[cfg(feature = "session-extauth")]
        impl crate::auth_dispatch::AuthMethod for Expecting {
            fn id(&self) -> u8 {
                self.id
            }
            fn accept_recv_init_syn(
                &mut self,
                sub: Option<crate::auth_dispatch::AuthSubExt<&[u8]>>,
            ) -> Result<(), crate::auth_dispatch::AuthError> {
                if sub == self.expected {
                    Ok(())
                } else {
                    Err(crate::auth_dispatch::AuthError::Rejected(
                        "another sub-extension",
                    ))
                }
            }
        }
        #[cfg(feature = "session-extauth")]
        fn expecting(
            id: u8,
            expected: Option<crate::auth_dispatch::AuthSubExt<&'static [u8]>>,
        ) -> alloc::boxed::Box<dyn crate::auth_dispatch::AuthMethod> {
            alloc::boxed::Box::new(Expecting { id, expected })
        }
        fn answers<'f, C: ExtChainRead<'f>>(chain: C) {
            #[cfg(feature = "transport-lowlatency")]
            assert!(crate::extlowlatency::peer_offered_lowlatency(
                chain.entries()
            ));
            #[cfg(feature = "session-extcompression")]
            assert!(crate::extcompression::peer_offered_compression(
                chain.entries()
            ));
            #[cfg(feature = "transport-qos")]
            assert!(crate::extqos::peer_offered_qos(chain.entries()));
            #[cfg(feature = "session-extqos")]
            assert_eq!(
                crate::extqos::peer_qos_ext_state(chain.entries()),
                Ok(crate::extqos::PeerQos::QoS(
                    crate::extqos::QosLinkState::default()
                ))
            );
            #[cfg(feature = "session-extshm")]
            {
                assert!(crate::extshm::peer_offered_shm(chain.entries()));
                assert_eq!(
                    crate::extshm::peer_shm_zbuf_body(chain.entries()),
                    Some(&[0x11, 0x22][..])
                );
            }
            #[cfg(feature = "session-extauth")]
            {
                use crate::auth_dispatch::{id, AuthDispatch, AuthSubExt};
                assert_eq!(
                    crate::extauth::decode_auth_ext(chain.entries()),
                    Some(&[0x81, 0x22, 0x07][..])
                );
                let mut dispatch = AuthDispatch::new(vec![
                    expecting(id::PUBKEY, Some(AuthSubExt::Unit)),
                    expecting(id::USRPWD, Some(AuthSubExt::Z64(7))),
                    expecting(0x3, None),
                ]);
                assert_eq!(dispatch.accept_recv_init_syn(chain.entries()), Ok(()));
            }
            #[cfg(feature = "transport-multilink")]
            {
                use crate::auth_dispatch::AuthSubExt;
                use crate::extmultilink::{
                    decode_multilink_ext, MultiLinkDispatch, MULTILINK_EXT_EID,
                };
                let bytes: &'static [u8] = &[0xAB, 0xCD];
                let body = Some(AuthSubExt::Zbuf(bytes));
                assert_eq!(
                    decode_multilink_ext(chain.entries(), MULTILINK_EXT_EID),
                    body
                );
                let mut dispatch = MultiLinkDispatch::new(expecting(0x1, body));
                assert_eq!(dispatch.accept_recv_init_syn(chain.entries()), Ok(()));
            }
        }
        answers(message.chain());
        answers(frame.control_chain());
    }

    /// One walk of a chain read where it lies answers its readers, or the refusal of an entry the
    /// message's space does not define: of an extension carried twice the last entry is the
    /// answer, as upstream's decoder
    /// assigns each entry it meets (`commons/zenoh-codec/src/transport/open.rs` @
    /// `ext_remote_bound = Some(q);`), the refused value of a remote bound included. A build
    /// without `handshake-regions` judges the same admission and answers the region and the bound
    /// as none, a malformed bound too. Turned red by a walk that keeps an earlier entry over a
    /// later one, that reads a region or a bound in a build without the handshake's regions, or
    /// that hands over a message whose chain is refused.
    #[test]
    fn the_walk_of_a_read_answers_the_readers_or_the_chains_refusal() {
        #[cfg(feature = "codec-init-body")]
        {
            let wire = [
                wire_const::T_MID_INIT | wire_const::FLAG_T_Z,
                0x09,
                0x01,
                0xAA,
                0xA7,
                0x01,
                0x48,
                0x05,
                b'n',
                b'o',
                b'r',
                b't',
                b'h',
            ];
            let (message, used) = control_read_of(crate::ext_admit::ChainRules::BUILD, &wire)
                .expect("an InitSyn with a chain");
            assert_eq!(used, wire.len());
            let refused = [&wire[..6], &[0xC8], &wire[7..], &[0x1F]].concat();
            assert_eq!(
                control_read_of(crate::ext_admit::ChainRules::BUILD, &refused).err(),
                Some(InboundParseError::UnknownMandatoryExt { eid: 0x1F })
            );
            let north = crate::extregion::RegionName::new("north").expect("a region name");
            let region = if cfg!(feature = "handshake-regions") {
                Ok(Some(north))
            } else {
                Ok(None)
            };
            assert_eq!(message.chain().patch_and_region(), (1, region));
        }
        #[cfg(feature = "codec-open-body")]
        for (first, last, read) in [
            (0x02, 0x01, Ok(Some(crate::extbound::Bound::South))),
            (0x01, 0x02, Err(crate::extbound::InvalidBound(2))),
        ] {
            let wire = [
                wire_const::T_MID_OPEN | wire_const::FLAG_T_OPEN_A | wire_const::FLAG_T_Z,
                0x0A,
                0x01,
                0xA7,
                first,
                0x27,
                last,
            ];
            let (message, _) = control_read_of(crate::ext_admit::ChainRules::BUILD, &wire)
                .expect("an OpenAck with a chain");
            let read = if cfg!(feature = "handshake-regions") {
                read
            } else {
                Ok(None)
            };
            assert_eq!(message.chain().remote_bound(), read);
            let (frame, _) = parse_inbound_consuming(&wire).expect("decoded");
            assert_eq!(frame.control_chain().remote_bound(), read);
        }
    }

    /// A KeepAlive's chain is judged by the crate's chain hook in the message's one read as the rule
    /// judges its headers: the first mandatory extension the message's space does not define is
    /// reported over a later entry, and a chain of none is admissible. Turned red by a document of
    /// the KeepAlive that states no admission.
    #[cfg(feature = "codec-keep-alive")]
    #[test]
    fn a_keep_alive_chain_is_judged_by_the_hook_as_the_rule_judges_its_headers() {
        use crate::ext_admit::{judge_ext_chain, ExtAdmission, ExtCarrier};
        let carrier = ExtCarrier::Transport(wire_const::T_MID_KEEP_ALIVE);
        // Id 4 of the unit encoding: 0x04 plain, 0x14 mandatory, 0x84 and 0x94 the same with Z.
        let chains: [(&[u8], ExtAdmission); 5] = [
            (&[], ExtAdmission::Admissible),
            (&[0x04], ExtAdmission::Admissible),
            (&[0x14], ExtAdmission::UnknownMandatory { eid: 0x14 }),
            (&[0x84, 0x14], ExtAdmission::UnknownMandatory { eid: 0x14 }),
            (&[0x94, 0x04], ExtAdmission::UnknownMandatory { eid: 0x14 }),
        ];
        for (chain, expected) in chains {
            let flag = if chain.is_empty() {
                0
            } else {
                wire_const::FLAG_T_Z
            };
            let mut wire = vec![wire_const::T_MID_KEEP_ALIVE | flag];
            wire.extend_from_slice(chain);
            let read = control_read_of(crate::ext_admit::ChainRules::BUILD, &wire);
            match read {
                Ok((_, used)) => {
                    assert_eq!(used, wire.len(), "{chain:02x?}: read whole");
                    assert_eq!(expected, ExtAdmission::Admissible, "{chain:02x?}");
                }
                Err(refused) => assert_eq!(Some(refused), expected.refusal(), "{chain:02x?}"),
            }
            if !chain.is_empty() {
                assert_eq!(
                    expected,
                    judge_ext_chain(
                        crate::ext_admit::ChainRules::BUILD,
                        carrier,
                        chain.iter().copied()
                    ),
                    "{chain:02x?}: as the rule judges the headers"
                );
            }
        }
    }

    /// The region name an Init's chain carries is read at the last region entry the read showed,
    /// and the patch level beside it from the bytes shown: a
    /// region, a unit, a second region, a unit and a patch level answer the second region and the
    /// level. A build without `handshake-regions` answers the region as none. Turned red by a
    /// region taken from the first region entry (`ChainAdmission::finish_over`), or if `ChainAnswers::answers` stops naming the patch level's identity.
    #[cfg(feature = "codec-init-body")]
    #[test]
    fn the_region_is_read_at_the_last_region_entry_the_read_showed() {
        let wire = [
            wire_const::T_MID_INIT | wire_const::FLAG_T_Z,
            0x09,
            0x01,
            0xAA,
            0xC8,
            0x01,
            b'a',
            0x82,
            0xC8,
            0x01,
            b'b',
            0x82,
            0x27,
            0x03,
        ];
        let (message, used) = control_read_of(crate::ext_admit::ChainRules::BUILD, &wire)
            .expect("an InitSyn with a chain");
        assert_eq!(used, wire.len());
        let region = if cfg!(feature = "handshake-regions") {
            Ok(Some(
                crate::extregion::RegionName::new("b").expect("a region name"),
            ))
        } else {
            Ok(None)
        };
        assert_eq!(message.chain().patch_and_region(), (3, region));
        let (frame, _) = parse_inbound_consuming(&wire).expect("decoded");
        assert_eq!(
            message.chain().patch_and_region(),
            frame.control_chain().patch_and_region()
        );
    }

    /// The lent form of an entry the view read holds it whole, whatever its body: a unit, a z64, a
    /// ZBuf of no bytes and of 300, an encoding no extension names. So a lend refuses nothing a
    /// read admitted, which is why the chain hook lends nothing of a handshake chain. Turned red if
    /// the lent form of an entry gains a bound the view's read does not apply.
    #[test]
    fn an_entry_the_view_reads_is_lent_whole() {
        let mut long = vec![0x42, 0xAC, 0x02];
        long.extend(core::iter::repeat_n(0x5A, 300));
        let entries: [&[u8]; 5] = [&[0x02], &[0x21, 0x7F], &[0x42, 0x00], &long, &[0x62]];
        for wire in entries {
            let mut cursor = SceCursor::new(wire);
            let view =
                wz_codecs::ext_entry::ExtEntryView::decode(&mut cursor).expect("an entry reads");
            assert_eq!(cursor.remaining(), 0, "{:02x?}: read whole", &wire[..1]);
            let mut lent = wz_codecs::lent::ExtEntry::default();
            assert_eq!(
                view.into_builder(&mut lent),
                Ok(()),
                "{:02x?}: lent whole",
                &wire[..1]
            );
        }
    }

    /// The facts read alike from both reads, of one type whichever read gave them, and the chain
    /// the judgement reads beside them is an Init's or an Open's only: a Close's chain is judged
    /// for its admission and handed to no reader, by either read.
    #[cfg(feature = "codec-init-body")]
    #[test]
    fn the_facts_agree_across_the_two_reads_and_only_a_handshake_hands_its_chain() {
        let wire = [
            wire_const::T_MID_INIT | wire_const::FLAG_T_Z,
            0x09,
            0x01,
            0xAA,
            0xA7,
            0x01,
            0x48,
            0x05,
            b'n',
            b'o',
            b'r',
            b't',
            b'h',
        ];
        let (message, _) = control_read_of(crate::ext_admit::ChainRules::BUILD, &wire)
            .expect("an InitSyn with a chain");
        let (frame, _) = parse_inbound_consuming(&wire).expect("decoded");
        let read: ControlFacts<'_> = *message.facts();
        let held: ControlFacts<'_> = frame.control_facts();
        assert_eq!(format!("{read:?}"), format!("{held:?}"));
        // A `session-slot` build without `handshake-regions` keeps the patch level alone, an
        // extension it does not read being dropped by both reads.
        let kept = if cfg!(all(
            feature = "session-slot",
            not(feature = "handshake-regions")
        )) {
            1
        } else {
            2
        };
        assert_eq!(message.chain().entries().count(), kept);
        assert_eq!(frame.control_chain().entries().count(), kept);
        #[cfg(feature = "codec-keep-alive")]
        {
            let (keep_alive, _) = control_read_of(
                crate::ext_admit::ChainRules::BUILD,
                &[wire_const::T_MID_KEEP_ALIVE],
            )
            .expect("a KeepAlive");
            assert_eq!(keep_alive.chain().entries().count(), 0);
        }
        // A Close whose chain, behind its reason, carries one entry the admission rule lets pass
        // (a unit at id 0x2, not mandatory): read by both, and handed to the judgement by neither.
        #[cfg(feature = "codec-close")]
        {
            let wire = [wire_const::T_MID_CLOSE | wire_const::FLAG_T_Z, 0x07, 0x02];
            let (close, _) = control_read_of(crate::ext_admit::ChainRules::BUILD, &wire)
                .expect("a Close with a chain");
            let (frame, _) = parse_inbound_consuming(&wire).expect("decoded");
            assert!(matches!(
                close.facts(),
                ControlFacts::Close { reason: 0x07, .. }
            ));
            assert_eq!(close.chain().entries().count(), 0);
            assert_eq!(frame.control_chain().entries().count(), 0);
        }
    }

    /// A build that keeps a cookie in storage of its own size refuses an InitAck whose cookie is
    /// longer, as the slot profile's storing does, and reads one of exactly that size.
    #[cfg(all(
        feature = "codec-init-body",
        feature = "session-fixed-storage",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_cookie_past_the_build_bound_is_refused_in_place() {
        use crate::session_init_params::COOKIE_MAX;
        let init_ack = |len: usize| {
            let mut wire = vec![
                wire_const::T_MID_INIT | wire_const::FLAG_T_INIT_A,
                0x09,
                0x12,
                0xAA,
                0xBB,
            ];
            let mut n = len as u64;
            while n >= 0x80 {
                wire.push((n as u8 & 0x7F) | 0x80);
                n >>= 7;
            }
            wire.push(n as u8);
            wire.extend(core::iter::repeat_n(0x5A, len));
            wire
        };
        let rules = crate::ext_admit::ChainRules::BUILD;
        assert!(control_read_of(rules, &init_ack(COOKIE_MAX)).is_ok());
        assert!(matches!(
            control_read_of(rules, &init_ack(COOKIE_MAX + 1)),
            Err(InboundParseError::Codec(CodecError::CapacityExceeded))
        ));
    }
}

/// The head of a Frame and of a Fragment read in one pass, each entry of its chain decoded once,
/// held to what the header's document reads: the flags, the SN, where the payload starts, the error
/// a head is refused with (a chain the rule refuses among them), and what the in-place chain keeps
/// of the entries the document's walk yields (the priority of the last QoS entry).
#[cfg(all(
    test,
    feature = "codec-frame",
    feature = "storage-profile",
    feature = "session-unicast"
))]
mod head_read_tests {
    use super::*;
    use crate::ext_admit::ExtCarrier;
    use crate::qos::Priority;

    const F: u8 = wire_const::T_MID_FRAME;
    const R: u8 = wire_const::FLAG_T_FRAME_R;
    const Z: u8 = wire_const::FLAG_T_Z;

    /// Heads of every shape the reader takes a branch for: no chain, one entry, an entry that ends
    /// a chain of two, two QoS entries, a mandatory entry of no known id, and cut at each place a
    /// head can be cut (in the chain, in an entry's value, in the SN, before the SN).
    const WIRES: [&[u8]; 9] = [
        &[F | R, 0x07, 0xEE],
        &[F | R | Z, 0x80, 0x01, 0x31, 0x02, 0xEE],
        &[F | Z, 0x07, 0xB1, 0x02, 0x03, 0xEE],
        &[F | Z, 0x07, 0xB1, 0x02, 0x31, 0x06],
        &[F | Z, 0x07, 0x1F, 0xEE],
        &[F | Z, 0x07, 0xB1],
        &[F | Z, 0x07, 0x31, 0x80],
        &[F | R, 0x80],
        &[F],
    ];

    type HeadRead = Result<(bool, u64, Priority, usize), InboundParseError>;

    /// What the one-pass reader makes of `wire`, whose first byte is a Frame's.
    fn in_place(wire: &[u8]) -> HeadRead {
        let (head, payload_at) = parse_frame_in_place(crate::ext_admit::ChainRules::BUILD, wire)
            .expect("the unit begins with a Frame")?;
        Ok((head.reliable, head.sn, head.priority(), payload_at))
    }

    /// What the document reads of the head in `wire`, and what the in-place chain is to keep of
    /// the entries its walk yields: the reading the one-pass reader is held to. A chain the rule
    /// refuses (`judge_ext_chain` over the walk's headers) is the head's refusal.
    fn by_the_document(wire: &[u8]) -> HeadRead {
        let mut cursor = SceCursor::new(wire).observing();
        let view = cursor.read_frame(|reader| {
            wz_codecs::transport_frame_header::TransportFrameHeaderView::read_with(
                reader,
                &mut wz_codecs::Observer,
            )
        })?;
        let carrier = ExtCarrier::Transport(F);
        let mut refused = None;
        let mut priority = Priority::DEFAULT;
        for entry in crate::ext_view::walked(view.extensions.as_option()) {
            if refused.is_none()
                && crate::ext_admit::judge_ext_chain(
                    crate::ext_admit::ChainRules::BUILD,
                    carrier,
                    [entry.header],
                )
                .is_refusal()
            {
                refused = Some(entry.header);
            }
            if crate::ext_header::ext_eid(entry.header)
                == crate::ext_header::network_eid::TRANSPORT_QOS
            {
                priority = qos_priority_of_entry(&entry).unwrap_or(Priority::DEFAULT);
            }
        }
        let admission = crate::ext_admit::judge_ext_chain(
            crate::ext_admit::ChainRules::BUILD,
            carrier,
            refused,
        );
        if let Some(refusal) = admission.refusal() {
            return Err(refusal);
        }
        Ok((
            (view.header & R) != 0,
            view.sn,
            priority,
            wire.len() - cursor.remaining(),
        ))
    }

    /// Turned red by a reader that reads a field out of the document's order, refuses a head with
    /// another error, stops the chain at another entry, or keeps another entry's QoS.
    #[test]
    fn the_frame_head_read_in_one_pass_is_the_documents_reading() {
        for wire in WIRES {
            assert_eq!(
                in_place(wire),
                by_the_document(wire),
                "the head of {wire:02x?}"
            );
        }
    }

    /// The cases above are not all read alike: a chain cut short is refused, a head with no chain
    /// is read, and of two QoS entries the later one holds. Turned red by a reader that refuses
    /// nothing or keeps the first QoS entry.
    #[test]
    fn the_one_pass_reader_refuses_a_cut_chain_and_keeps_the_last_qos() {
        assert!(in_place(&[F | Z, 0x07, 0xB1]).is_err(), "a chain cut short");
        assert_eq!(in_place(&[F | R, 0x07, 0xEE]).map(|read| read.3), Ok(2));
        assert_eq!(
            in_place(&[F | Z, 0x07, 0xB1, 0x02, 0x31, 0x06]).map(|read| read.2),
            Ok(Priority::from_wire(0x06))
        );
    }

    /// What the document reads of the head in `wire`, its chain kept as the owned decode keeps the
    /// entries the document's walk yields: the reading the owned form is held to.
    #[cfg(feature = "alloc")]
    fn owned_by_the_document(
        wire: &[u8],
    ) -> Result<(bool, u64, Vec<ExtEntryOwned>, usize), InboundParseError> {
        let mut cursor = SceCursor::new(wire).observing();
        let view = cursor.read_frame(|reader| {
            wz_codecs::transport_frame_header::TransportFrameHeaderView::read_with(
                reader,
                &mut wz_codecs::Observer,
            )
        })?;
        let entries = crate::ext_view::walked(view.extensions.as_option());
        let chain = crate::ext_chain::collect_ext_chain(entries)?;
        Ok((
            (view.header & R) != 0,
            view.sn,
            chain,
            wire.len() - cursor.remaining(),
        ))
    }

    /// The owned form reads the same chain as the document's walk keeps it, and refuses what the
    /// document refuses with the document's error. Turned red by an owned read that keeps an entry
    /// the document did not check, or stops elsewhere.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_owned_chain_is_the_documents_chain() {
        for wire in WIRES {
            let ours = decode_frame_head(wire)
                .map(|(head, payload_at)| (head.reliable, head.sn, head.chain, payload_at));
            assert_eq!(ours, owned_by_the_document(wire), "the head of {wire:02x?}");
        }
    }

    /// What the fragment header's document reads of the head in `wire`, and what the in-place chain
    /// is to keep of the entries its walk yields.
    #[cfg(feature = "reassembly")]
    fn fragment_by_the_document(wire: &[u8]) -> Result<FragmentRead, InboundParseError> {
        let mut cursor = SceCursor::new(wire).observing();
        let view = cursor.read_frame(|reader| {
            wz_codecs::transport_fragment_header::TransportFragmentHeaderView::read_with(
                reader,
                &mut wz_codecs::Observer,
            )
        })?;
        let mut markers = crate::extfragment::FragmentMarkers::NONE;
        let mut priority = Priority::DEFAULT;
        for entry in crate::ext_view::walked(view.extensions.as_option()) {
            markers = markers.with_header(entry.header);
            if crate::ext_header::ext_eid(entry.header)
                == crate::ext_header::network_eid::TRANSPORT_QOS
            {
                priority = qos_priority_of_entry(&entry).unwrap_or(Priority::DEFAULT);
            }
        }
        Ok(FragmentRead {
            reliable: (view.header & wire_const::FLAG_T_FRAGMENT_R) != 0,
            sn: view.sn,
            more: (view.header & wire_const::FLAG_T_FRAGMENT_M) != 0,
            priority,
            markers,
            payload_at: wire.len() - cursor.remaining(),
        })
    }

    /// What a Fragment's head is read as, field by field.
    #[cfg(feature = "reassembly")]
    #[derive(Debug, PartialEq)]
    struct FragmentRead {
        reliable: bool,
        sn: u64,
        more: bool,
        priority: Priority,
        markers: crate::extfragment::FragmentMarkers,
        payload_at: usize,
    }

    /// What the one-pass reader makes of `wire`, whose first byte is a Fragment's.
    #[cfg(feature = "reassembly")]
    fn fragment_in_place(wire: &[u8]) -> Result<FragmentRead, InboundParseError> {
        let (head, payload_at) = parse_fragment_in_place(crate::ext_admit::ChainRules::BUILD, wire)
            .expect("the unit begins with a Fragment")?;
        Ok(FragmentRead {
            reliable: head.reliable,
            sn: head.sn,
            more: head.more,
            priority: head.priority(),
            markers: head.markers(),
            payload_at,
        })
    }

    /// A Fragment's head is read by the same chain reader: its flags, SN, payload offset and the
    /// fold of its chain are the document's. Turned red by a fragment head read with the Frame's
    /// flags, or a chain whose markers or priority are folded from another entry.
    #[cfg(feature = "reassembly")]
    #[test]
    fn the_fragment_head_read_in_one_pass_is_the_documents_reading() {
        const G: u8 = wire_const::T_MID_FRAGMENT;
        const M: u8 = wire_const::FLAG_T_FRAGMENT_M;
        let wires: [&[u8]; 5] = [
            &[G | M, 0x07, 0xEE],
            &[G | Z, 0x07, 0xB1, 0x05, 0x03, 0xEE],
            &[G | M | Z, 0x80, 0x01, 0x82, 0x31, 0x01],
            &[G | Z, 0x07, 0xB1],
            &[G],
        ];
        for wire in wires {
            assert_eq!(
                fragment_in_place(wire),
                fragment_by_the_document(wire),
                "the head of {wire:02x?}"
            );
        }
    }
}

/// A JOIN reaches a participant's receive only to be refused, but a unit goes on after it: the
/// reader of a unit that is not a `Frame` reads it to its own end, so the message behind it in the
/// unit is read next. Built with and without an allocator, as every session's receive reads a
/// control message by this one reader.
#[cfg(all(
    test,
    feature = "codec-frame",
    feature = "session-unicast",
    feature = "codec-join",
    feature = "codec-keep-alive"
))]
mod join_unit_tests {
    use super::{control_read_of, ControlFacts};
    use sce_forge_runtime::codec::SliceSink;
    use wz_codecs::wire_const::{FLAG_T_JOIN_S, T_MID_JOIN, T_MID_KEEP_ALIVE};

    /// A JOIN, then a KeepAlive, in one unit: the JOIN is read to its own end, not as a
    /// message of no extent that would end the unit, and the KeepAlive is read where it starts.
    /// Turned red by a reader that takes the JOIN as an id it does not read (extent 0, the unit
    /// read no further), or that reads past it into the KeepAlive. CONTROL: the KeepAlive alone
    /// reads as a KeepAlive of one byte.
    #[test]
    fn the_message_behind_a_join_is_read_next() {
        let join = wz_codecs::join::Join {
            version: 0x09,
            cbyte: (3 << 4) | 0x01,
            zid: wz_codecs::Bytes::try_from(&[0xA0u8, 0xA1, 0xA2, 0xA3] as &[u8]).unwrap(),
            s: Some(wz_codecs::join::JoinS {
                sn_res: 0x00,
                batch_size: 0x1000,
            }),
            lease: 10_000,
            next_sn_reliable: 7,
            next_sn_best_effort: 9,
        };
        let mut unit = [0u8; 64];
        unit[0] = T_MID_JOIN | FLAG_T_JOIN_S;
        let mut sink = SliceSink::new(&mut unit[1..]);
        join.encode(&mut sink).expect("the JOIN fits");
        let joined = 1 + sink.position();
        unit[joined] = T_MID_KEEP_ALIVE;
        let unit = &unit[..=joined];
        let rules = crate::ext_admit::ChainRules::BUILD;

        let (passed, used) = control_read_of(rules, unit).expect("a JOIN reads to its end");
        assert!(matches!(passed.facts(), ControlFacts::Unhandled));
        assert_eq!(used, joined, "the JOIN's extent, short of the unit");
        let (next, used) = control_read_of(rules, &unit[used..]).expect("a KeepAlive reads");
        assert!(matches!(next.facts(), ControlFacts::KeepAlive));
        assert_eq!(used, 1);

        let (alone, used) =
            control_read_of(rules, &[T_MID_KEEP_ALIVE]).expect("CONTROL: a KeepAlive reads");
        assert!(matches!(alone.facts(), ControlFacts::KeepAlive));
        assert_eq!(used, 1, "CONTROL");
    }
}

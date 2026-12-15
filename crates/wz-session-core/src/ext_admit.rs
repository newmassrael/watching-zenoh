// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The MANDATORY-extension admission rule — what a conforming PARTICIPANT must
//! refuse, as distinct from what a decoder can read.
//!
//! ## Why this module exists
//!
//! R311y630 (§14.1). The driving oracle's first honest run found 27
//! disagreements between wz and the real `libzenohpico.so` over a generated
//! 1536-string corpus, and eighteen of them are ONE mechanism: the extension
//! chain carries an entry whose `M` bit is set and whose identity the message's
//! extension space does not define. Both upstream implementations refuse the
//! whole message on that; wz read the entry, named the frame, and carried on.
//!
//! That is the entire point of the `M` bit. zenoh
//! (`zenoh-codec-1.5.0/src/common/extension.rs:27-42`, `read_inner`) logs the
//! unknown extension and returns `DidntRead` when `u.is_mandatory()`;
//! zenoh-pico (`src/protocol/codec/ext.c`, `_z_msg_ext_skip_non_mandatory` ->
//! `_z_msg_ext_unknown_error`) returns
//! `_Z_ERR_MESSAGE_EXTENSION_MANDATORY_AND_UNKNOWN`. A sender marks an
//! extension mandatory precisely to say "process this or drop the message", so
//! a receiver that ignores it acts on a message it has provably not understood.
//!
//! ## Why it is a separate module and not a rejection inside the decoder
//!
//! wz decodes for two consumers with opposite obligations, and this workspace
//! has settled that tension the same way four times (`Frame`'s `priority`,
//! `Fragment`'s `markers`, a JOIN on a unicast session, an `Unknown` MID): the
//! decode reads whatever the peer sent, and whether the message is ADMISSIBLE
//! is decided one layer up. An analyzer reading a capture must still see the
//! extension — reporting "this frame carries a mandatory extension nobody
//! implements" is the single most useful thing it can say about it — while a
//! participant must refuse. Folding the refusal into `decode_ext_chain` would
//! delete the analyzer's answer to buy the participant's.
//!
//! So the rule lives here as a PREDICATE over header bytes, the participant
//! seam (`crate::inbound::inbound_to_fsm_event`) consults it, and the decode
//! is unchanged.
//!
//! ## The reading zenoh-pico's reader also does, and the rules it does not have
//!
//! This module is the reading zenoh-pico's reader also does. It walks a chain entry by entry,
//! reads past an extension that is not mandatory and refuses a mandatory one the message does not
//! declare (`vendor/zenoh-pico/src/protocol/codec/ext.c` @ `z_result_t _z_msg_ext_skip_non_mandatory(_z_msg_ext_t *extension, void *ctx) {`),
//! and reads each declared extension whose reader can refuse a body from the bytes the
//! extension's length covers, refusing a body whose fields run past them or whose values that
//! reader refuses (`BodyRule`). Its reader of a Reply's own chain reads no entry at all and
//! refuses the first, mandatory or not, where zenoh's reads past one that is not mandatory: the
//! two presets differ there, and a session reads that chain as its `reply-ext-chain` policy
//! says (`ChainRules::refuses_every_entry`).
//!
//! The rules of a chain zenoh-pico's reader does not have are contract switch C33: the module
//! `ext_body_rules`, behind the session core's `ext-body-rules`, which the zenoh-pico preset
//! leaves off. They refuse the reserved encoding, read a timestamp stack, hold a zid to an id, a
//! suffix to UTF-8 and a schema to 255 bytes, and refuse the bytes a body's fields leave over. This
//! module asks each where the fact it judges is read (`AddedRules`), so a build without the
//! switch carries none of them and admits what zenoh-pico's reader admits.
//!
//! ## Why header bytes rather than decoded entries
//!
//! The rule reads the header byte and nothing else — id, `M`, and encoding are
//! all in it, and the body is irrelevant to admission. Taking an iterator of
//! `u8` keeps this module unconditional (no codec feature, no storage-profile
//! generic) so every consumer reaches one copy of the rule, including builds
//! whose codec set cannot construct an `ExtEntryOwned` at all.
//!
//! ## A declared extension whose body its reader refuses
//!
//! One refusal is not in the header. zenoh 1.10.2 reads each extension a network
//! message or a zenoh body declares with that extension's own typed reader, as the
//! chain walk meets it, and propagates what the reader refuses with `?`: a Request
//! whose target is `3`, a Put whose source info is cut short is refused whole, exactly
//! as one that does not decode
//! (`commons/zenoh-codec/src/network/push.rs` @
//! `let (t, ext): (ext::TimestampType, bool) = eodec.read(&mut *reader)?;`), and zenoh-pico
//! refuses the same two (`vendor/zenoh-pico/src/protocol/codec/network.c` @ `if (msg->_ext_target > 2) {`,
//! `vendor/zenoh-pico/src/protocol/codec/message.c` @ `z_result_t _z_source_info_decode(_z_source_info_t *info, _z_zbuf_t *zbf) {`). The
//! refusal is of EVERY entry the reader meets, not the one a reader of the chain
//! then keeps: an earlier entry the last one supersedes is read, and refused, all
//! the same. wz's chain decode reads an entry by its encoding alone (a ZInt, a
//! length and bytes), so such an entry decodes; the readers of the chain used to
//! read it as absent, which acted on a message upstream never delivers.
//!
//! The length of such an extension's body bounds its fields. wz reads the fields of a timestamp,
//! a responder and a source info from the bytes the length covers and from nothing else, so fields
//! that run past the length are [`ExtAdmission::MalformedExt`], as zenoh-pico reads each from the
//! extension's own body (`vendor/zenoh-pico/src/protocol/codec/network.c` @ `ret = _z_timestamp_decode(&msg->_timestamp, &zbf);`).
//! The bytes the fields leave in the body are a rule zenoh-pico's reader does not have, and
//! `ext_body_rules` holds it. An undeclaration's wire expression and a Query's value are read
//! inside the body by upstream as well (`commons/zenoh-codec/src/network/declare.rs` @
//! `let mut zeader = ext.value.reader();`), so wz reads them as upstream does: the suffix and the
//! payload are the rest of the body.
//!
//! [`judge_ext_entries`] judges the entries of a network or zenoh-body chain,
//! headers and bodies, in chain order, and answers
//! [`ExtAdmission::MalformedExt`] for a body the declared extension's reader
//! refuses. The participant seams that judge a chain by its headers judge those
//! chains by their entries instead, so the held, the lent and the walked forms of
//! a message refuse the same bodies. A transport chain keeps the header rule: its
//! bodies are the handshake's to read.
//!
//! ## One compiled body of the rule
//!
//! Every reader of a chain reaches the rule through ONE function, `judge_entry`, which is
//! not generic and is kept out of line: it takes an entry as the facts the rule reads
//! (`JudgedEntry`: the header, and a ZInt or a run of bytes for a body a declared
//! extension's reader can refuse), never the type a build holds the entry as. The chain
//! judges ([`judge_ext_chain`], [`judge_ext_entries`]) stay generic over what they walk, so
//! a held slice, a walk where the frame lies and a single header are all accepted, but each
//! of their instances is the walk and one call; the carrier lookup, the header rule, the body
//! rules and their readers, and the added rules a build asks inside them, are compiled once
//! whatever number of entry types and walks a build judges. Two parts of the rule are inlined, because they decide without a lookup: the screen
//! (`may_refuse`), which reads past an entry no reader of any carrier can refuse (an extension
//! that is not mandatory and has no body rule, such as a Push's QoS) with no call, and the
//! verdict on a chain whose every entry reads (`judge_end`), which a caller that names its
//! carrier as a constant reads as a constant.
//!
//! [`judge_ext_entries`]: crate::ext_admit::judge_ext_entries
//! [`judge_ext_chain`]: crate::ext_admit::judge_ext_chain
//! [`ExtAdmission::MalformedExt`]: crate::ext_admit::ExtAdmission::MalformedExt

use crate::ext_header::{ext_eid, EXT_FLAG_M};
use crate::policy::ReplyExtChain;
use crate::policy_binding::{Bound, PolicyValue};
use wz_codecs::wire_const;

/// What a conforming PARTICIPANT must do with a decoded extension chain.
///
/// Three answers rather than two, for the reason the driving oracle already
/// had to learn once: "this build cannot judge" is not "this is fine". A
/// reach limit reported as admission is how an observer's blind spot becomes
/// a participant's accepted message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtAdmission {
    /// Every mandatory extension in the chain is one this message's space
    /// defines. A participant may act on the message.
    Admissible,
    /// The chain carries a mandatory extension the message's space does not
    /// define. A participant MUST refuse the whole message; `eid` is the
    /// extension identity (`id | M | enc`, zenoh `iext::eid`) that forced it.
    UnknownMandatory { eid: u8 },
    /// The chain carries an entry whose encoding is the reserved `0b11`, which
    /// has no body shape. A participant MUST refuse the whole message, whatever
    /// the entry's `M` bit says; `eid` is the entry's identity.
    ReservedEncoding { eid: u8 },
    /// The chain carries an extension the message declares whose body the
    /// declared extension's own reader refuses ([`judge_ext_entries`]). A
    /// participant MUST refuse the whole message, as upstream's decoder does; `eid`
    /// is the entry's identity.
    MalformedExt { eid: u8 },
    /// This build has no extension space for that message id, so it has
    /// nothing to judge the chain against. The analyzer's reach limit, not a
    /// verdict about the wire.
    Unjudged,
}

impl ExtAdmission {
    /// Whether a conforming participant must refuse the whole message.
    ///
    /// The one place a caller asks it, so that a refusal added to this enum is
    /// a refusal at every seam rather than at the seams that matched it by name.
    pub const fn is_refusal(self) -> bool {
        matches!(
            self,
            Self::UnknownMandatory { .. }
                | Self::ReservedEncoding { .. }
                | Self::MalformedExt { .. }
        )
    }

    /// The parse error a participant reports its refusal as, or `None` for a
    /// message it may act on (`Admissible`) or cannot judge (`Unjudged`).
    pub const fn refusal(self) -> Option<crate::parse_error::InboundParseError> {
        use crate::parse_error::InboundParseError;
        match self {
            Self::UnknownMandatory { eid } => Some(InboundParseError::UnknownMandatoryExt { eid }),
            Self::ReservedEncoding { eid } => Some(InboundParseError::ReservedExtEncoding { eid }),
            Self::MalformedExt { eid } => Some(InboundParseError::MalformedExt { eid }),
            Self::Admissible | Self::Unjudged => None,
        }
    }
}

/// What a participant does with a Scout or a Hello whose chain carries a mandatory extension:
/// neither message declares one ([`declared_extensions`]), so the admission rule judges every
/// such entry unknown, and the two upstream presets act on that verdict apart. One setting with
/// two values, which a build takes from its preset ([`Self::BUILD`]) and a reader of a scouting
/// message is handed, so its read has one form whatever the preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScoutingExtRule {
    /// Read past it, as zenoh's reader does: each entry of a Scout's and a Hello's chain is read
    /// as an unknown extension and its mandatory bit is never asked
    /// (`commons/zenoh-codec/src/scouting/scout.rs` @
    /// `let (_, more): (ZExtUnknown, bool) = self.codec.read(&mut *reader)?;`); the refusal of
    /// a mandatory entry is `extension::read_inner`'s (`commons/zenoh-codec/src/common/extension.rs`
    /// @ `if u.is_mandatory() {`), which neither message's reader calls.
    ReadPast,
    /// Refuse the message, as zenoh-pico's reader does: its scouting decode reads the chain by
    /// `_z_msg_ext_skip_non_mandatories`, which refuses every mandatory entry
    /// (`vendor/zenoh-pico/src/protocol/codec/ext.c` @
    /// `ret = _z_msg_ext_unknown_error(extension, trace_id);`).
    Refuse,
}

impl ScoutingExtRule {
    /// This build's rule: [`Self::ReadPast`] with the session core's `scouting-ext-read-past`,
    /// the capability of the same name (deploy/wz-config.toml), which the zenoh-pico preset leaves
    /// off; [`Self::Refuse`] without it.
    pub const BUILD: Self = if cfg!(feature = "scouting-ext-read-past") {
        Self::ReadPast
    } else {
        Self::Refuse
    };

    /// The rule a session reads its scouting chains by: [`Self::ReadPast`] only where its
    /// `scouting-ext-read-past` policy is on, which a build without the capability cannot turn on;
    /// [`Self::Refuse`], zenoh-pico's, by default.
    pub fn under(policy: &crate::policy::SessionPolicy) -> Self {
        if cfg!(feature = "scouting-ext-read-past") && policy.scouting_ext_read_past() {
            Self::ReadPast
        } else {
            Self::Refuse
        }
    }

    /// Whether a participant under this rule refuses a scouting message whose chain the
    /// admission rule judged `verdict`. Only an unknown mandatory entry is the rule's to read
    /// past: zenoh's reader of an unknown extension knows the unit, z64 and ZBuf shapes alone
    /// (`commons/zenoh-codec/src/common/extension.rs` @ `iext::ENC_ZBUF => {`) and refuses an
    /// entry of the reserved encoding, so a build that judges the encoding refuses it under both.
    pub const fn refuses(self, verdict: ExtAdmission) -> bool {
        match (self, verdict) {
            (Self::ReadPast, ExtAdmission::UnknownMandatory { .. }) => false,
            (_, verdict) => verdict.is_refusal(),
        }
    }
}

/// The rules a reader of a chain judges it by beyond the reading zenoh-pico's reader also does,
/// which this module is: none, as zenoh-pico reads, or those of contract switch C33 (the module
/// `ext_body_rules`), which refuse as well what zenoh 1.10.2 refuses of the same chains and the
/// bytes a body's fields leave over; and what is done with an extension on a Reply, which no
/// reader declares ([`ReplyExtChain`]). One value every judge of a chain and every chain hook
/// takes, so two sessions of one build read their chains each by its own rules; a reader with no
/// session (a tool, a parity test) takes the build's ([`Self::BUILD`]). A build without the
/// session core's `ext-body-rules` and with one value of `reply-ext-chain` has one value, of no
/// size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChainRules {
    /// The rules added to zenoh-pico's reading.
    added: Added,
    /// What a Reply's own chain is read by.
    reply: Bound<ReplyExtChain, { ReplyExtChain::HELD }>,
}

/// The rules a [`ChainRules`] adds to zenoh-pico's reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Added {
    /// None (`PicoReader`).
    Pico,
    /// The rules of C33 (`ext_body_rules::BodyRules`).
    #[cfg(feature = "ext-body-rules")]
    Body,
}

impl ChainRules {
    /// zenoh-pico's reading: no rule added, and a Reply refused for any extension it carries.
    pub const PICO: Self = Self {
        added: Added::Pico,
        reply: Bound::inside(ReplyExtChain::Refuse),
    };

    /// zenoh-pico's reading and the rules of C33, a Reply's chain read as [`Self::PICO`] reads it.
    #[cfg(feature = "ext-body-rules")]
    pub const BODY: Self = Self {
        added: Added::Body,
        reply: Bound::inside(ReplyExtChain::Refuse),
    };

    /// The rules of a reader with no session: C33's with the session core's `ext-body-rules`,
    /// zenoh-pico's without it, and the build's default of `reply-ext-chain`.
    pub const BUILD: Self = Self {
        #[cfg(feature = "ext-body-rules")]
        added: Added::Body,
        #[cfg(not(feature = "ext-body-rules"))]
        added: Added::Pico,
        reply: Bound::build_default(),
    };

    /// The rules a session judges its chains by: C33's only where its `ext-body-rules` policy is
    /// on, which a build without the rules cannot turn on, zenoh-pico's by default; and a Reply's
    /// chain read as its `reply-ext-chain` policy says.
    pub fn under(policy: &crate::policy::SessionPolicy) -> Self {
        #[cfg(feature = "ext-body-rules")]
        let added = if policy.ext_body_rules() {
            Added::Body
        } else {
            Added::Pico
        };
        #[cfg(not(feature = "ext-body-rules"))]
        let added = Added::Pico;
        Self {
            added,
            reply: Bound::inside(policy.reply_ext_chain()),
        }
    }

    /// These rules with a Reply's chain read by `rule`, where the build's domain of
    /// `reply-ext-chain` holds more than one value; the build's one value where it holds one.
    pub const fn reading_replies_by(self, rule: ReplyExtChain) -> Self {
        Self {
            added: self.added,
            reply: Bound::inside(rule),
        }
    }

    /// What a Reply's own chain is read by.
    pub const fn reply(self) -> ReplyExtChain {
        self.reply.get()
    }

    /// Whether these rules add C33's to zenoh-pico's reading.
    pub const fn adds_body_rules(self) -> bool {
        match self.added {
            Added::Pico => false,
            #[cfg(feature = "ext-body-rules")]
            Added::Body => true,
        }
    }

    /// Whether every entry of a chain of the message `carrier` names is refused, whatever its
    /// header says: a Reply's under [`ReplyExtChain::Refuse`], as zenoh-pico's reader of a Reply
    /// has no arm but the refusal (`vendor/zenoh-pico/src/protocol/codec/message.c` @
    /// `z_result_t _z_reply_decode_extension(_z_msg_ext_t *extension, void *ctx) {`), where zenoh
    /// reads past one that is not mandatory (`commons/zenoh-codec/src/zenoh/reply.rs` @
    /// `let (u, ext) = extension::read(reader, "Reply", ext)?;`). Inlined, so a build of one value
    /// asks only the carrier.
    #[inline(always)]
    const fn refuses_every_entry(self, carrier: ExtCarrier) -> bool {
        matches!(carrier, ExtCarrier::Zenoh(ZenohBody::Reply))
            && matches!(self.reply.get(), ReplyExtChain::Refuse)
    }

    /// The identities a rule these rules add may refuse an entry of where zenoh-pico's reader
    /// reads past it ([`AddedRules::SCREENED`]).
    #[inline(always)]
    const fn added_screened(self) -> u128 {
        match self.added {
            Added::Pico => <PicoReader as AddedRules>::SCREENED,
            #[cfg(feature = "ext-body-rules")]
            Added::Body => <crate::ext_body_rules::BodyRules as AddedRules>::SCREENED,
        }
    }

    /// [`AddedRules::header`] of these rules.
    fn header(self, eid: u8) -> Option<ExtAdmission> {
        match self.added {
            Added::Pico => PicoReader::header(eid),
            #[cfg(feature = "ext-body-rules")]
            Added::Body => crate::ext_body_rules::BodyRules::header(eid),
        }
    }

    /// [`AddedRules::body`] of these rules.
    fn body(self, carrier: ExtCarrier, eid: u8, body: JudgedBody<'_>) -> Option<bool> {
        match self.added {
            Added::Pico => PicoReader::body(carrier, eid, body),
            #[cfg(feature = "ext-body-rules")]
            Added::Body => crate::ext_body_rules::BodyRules::body(carrier, eid, body),
        }
    }

    /// [`AddedRules::id`] of these rules.
    fn id(self, zid: &[u8]) -> bool {
        match self.added {
            Added::Pico => PicoReader::id(zid),
            #[cfg(feature = "ext-body-rules")]
            Added::Body => crate::ext_body_rules::BodyRules::id(zid),
        }
    }

    /// [`AddedRules::suffix`] of these rules.
    fn suffix(self, suffix: &[u8]) -> bool {
        match self.added {
            Added::Pico => PicoReader::suffix(suffix),
            #[cfg(feature = "ext-body-rules")]
            Added::Body => crate::ext_body_rules::BodyRules::suffix(suffix),
        }
    }

    /// [`AddedRules::schema`] of these rules.
    fn schema(self, schema: &[u8]) -> bool {
        match self.added {
            Added::Pico => PicoReader::schema(schema),
            #[cfg(feature = "ext-body-rules")]
            Added::Body => crate::ext_body_rules::BodyRules::schema(schema),
        }
    }

    /// [`AddedRules::rest`] of these rules.
    fn rest(self, rule: BodyRule, left: usize) -> bool {
        match self.added {
            Added::Pico => PicoReader::rest(rule, left),
            #[cfg(feature = "ext-body-rules")]
            Added::Body => crate::ext_body_rules::BodyRules::rest(rule, left),
        }
    }
}

/// WHICH NAMESPACE a message id was read from.
///
/// R311y630d — the id alone is not enough, and this workspace already wrote
/// down why in a different place: "an id is only meaningful together with the
/// carrier it was read from" ([`crate::ext_header::body_ext_id`]). The same
/// hazard is here one level up. `0x01` is `T_MID_INIT` in the transport
/// namespace and `S_MID_SCOUT` in the scouting one, `0x02` is `T_MID_OPEN` and
/// `S_MID_HELLO`, and the two have DIFFERENT extension spaces — INIT declares
/// eight, SCOUT declares none. A bare `u8` key would have silently answered
/// the transport question for a scouting message.
///
/// Making the namespace part of the key means that mistake cannot be written,
/// which is the difference between a rule that is right today and one that
/// stays right when the next namespace arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtCarrier {
    /// A transport message, keyed by its `T_MID_*`.
    Transport(u8),
    /// A scouting message (SCOUT / HELLO), keyed by its `S_MID_*`.
    Scouting(u8),
    /// A network message's own chain: the envelope of a `Push`, a `Request`...
    Network(NetworkEnvelope),
    /// The chain of one declaration inside a `Declare`.
    Declaration(DeclarationKind),
    /// The chain of a zenoh body: a `Put`, a `Del`, a `Query`, a `Reply`, an `Err`.
    Zenoh(ZenohBody),
}

/// The network messages whose OWN extension chain is judged. Named, and not keyed
/// by `N_MID_*`, because those constants are gated on the codec that decodes the
/// message and an observer judges a chain whatever it was built with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkEnvelope {
    /// `Push`.
    Push,
    /// `Request`.
    Request,
    /// `Response`.
    Response,
    /// `ResponseFinal`.
    ResponseFinal,
    /// `Interest`.
    Interest,
    /// `Declare`.
    Declare,
    /// The network `OAM`.
    Oam,
}

/// The declarations a `Declare` carries, each with a chain of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclarationKind {
    /// `DeclareKeyExpr`.
    KeyExpr,
    /// `UndeclareKeyExpr`.
    UndeclKeyExpr,
    /// `DeclareSubscriber`.
    Subscriber,
    /// `UndeclareSubscriber`.
    UndeclSubscriber,
    /// `DeclareQueryable`.
    Queryable,
    /// `UndeclareQueryable`.
    UndeclQueryable,
    /// `DeclareToken`.
    Token,
    /// `UndeclareToken`.
    UndeclToken,
    /// `DeclareFinal`.
    Final,
}

/// The zenoh bodies that carry a chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZenohBody {
    /// `Put`.
    Put,
    /// `Del`.
    Del,
    /// `Query`.
    Query,
    /// `Reply`, whose own chain is the one beside its Put or Del.
    Reply,
    /// `Err`.
    Err,
}

/// The extensions the reader of the message named by `carrier` declares, as
/// [`crate::ext_name`]'s rows for that message: the one table of what each
/// carrier declares, which names an extension for a reader and, here, decides
/// whether a MANDATORY one is understood.
///
/// DERIVED rather than kept beside that table. This module used to hold
/// its own list of the mandatory identities per transport message, a second
/// copy of rows [`crate::ext_name`] already spells one `zext*!` declaration at
/// a time; extending the rule to the network messages and the zenoh bodies
/// would have made it a second copy of most of that table. A row is matched by
/// its whole identity (`id | M | enc`, zenoh `iext::eid`), so a mandatory
/// extension is understood exactly when the carrier declares that identity,
/// and a declared id in another shape is not.
///
/// `Some(&[])` is a message whose reader declares no extension at all, so any
/// mandatory one on it is unknown. `None` means this build cannot name the
/// message, so it has no space to judge against ([`ExtAdmission::Unjudged`]).
///
/// The declarations it comes to, with the encoding bits part of the identity
/// (R311y505):
///
/// - INIT (`zenoh-protocol-1.5.0/src/transport/init.rs`, `mod ext`) declares
///   QoS / QoSLink / Shm / Auth / MultiLink / LowLatency / Compression / Patch
///   and every one of them is `zextX!(_, false)` — NONE is mandatory.
/// - OPEN (`transport/open.rs`, `mod ext`) — same, all seven non-mandatory.
/// - CLOSE (`transport/close.rs`) and KEEP_ALIVE (`transport/keepalive.rs`)
///   declare no `mod ext` at all: their spaces are empty, so ANY mandatory
///   extension on one is unknown.
/// - OAM (`transport/oam.rs`) — `QoS = zextz64!(0x1, true)`, the SAME identity
///   byte the data plane's is, which is why it shares the row below.
/// - FRAME (`transport/frame.rs`) — `QoS = zextz64!(0x1, true)`, the one
///   mandatory transport extension in the data plane.
/// - FRAGMENT (`transport/fragment.rs`) — the same mandatory `QoS`, plus
///   `First` / `Drop` which are `zextunit!(_, false)`.
/// - JOIN (`transport/join.rs`) — `QoS = zextzbuf!(0x1, true)` and
///   `Shm = zextzbuf!(0x2, true)`, both mandatory.
/// - The NETWORK messages: `Push` and `Declare` and `Interest` define
///   the node id (`zextz64!(0x3, true)`, `0x33`) and `Request` that and the target
///   (`zextz64!(0x4, true)`, `0x34`); `Response`, `ResponseFinal` and the network
///   `OAM` define no mandatory extension. A DECLARATION defines none either,
///   except the three `Undeclare*` that carry the wire expression
///   (`zextzbuf!(0x0f, true)`, `0x5F`). The ZENOH bodies define the shared-memory
///   marker (`zextunit!(0x2, true)`, `0x12`) on `Put` and `Err` and nothing
///   mandatory on `Del`, `Query` (whose marker `0x04` is not mandatory) or
///   `Reply`. Each of these is one of the `::ID =>` arms of the message's
///   reader in `commons/zenoh-codec`, kept because it is declared mandatory;
///   the `Put` and `Err` marker is read only in a build with shared memory,
///   which `reads_mandatory` below says.
/// - SCOUT and HELLO declare no `mod ext` AT ALL (zenoh 1.10.2
///   `commons/zenoh-protocol/src/scouting/scout.rs` @ ABSENT `mod ext`,
///   `commons/zenoh-protocol/src/scouting/hello.rs` @ ABSENT `mod ext`), so the scouting
///   namespace's space is empty and any mandatory extension on one is unknown.
///   Whether that refuses the message is not this table's answer but a preset's
///   ([`ScoutingExtRule`]): zenoh's reader does not judge a scouting chain at
///   all, reading each entry as an unknown extension without asking its
///   mandatory bit (`commons/zenoh-codec/src/scouting/hello.rs` @
///   `let (_, more): (ZExtUnknown, bool) = self.codec.read(&mut *reader)?;`),
///   while zenoh-pico's `_z_scouting_message_decode_na` ends in
///   `_z_msg_ext_skip_non_mandatories`, which refuses every mandatory entry
///   (`vendor/zenoh-pico/src/protocol/codec/message.c` @
///   `ret |= _z_msg_ext_skip_non_mandatories(zbf, 0x06);`).
pub fn declared_extensions(carrier: ExtCarrier) -> Option<&'static [(u8, bool, u8, &'static str)]> {
    Some(match space(carrier)? {
        Space::ReadsNone => &[],
        Space::Named(named) => crate::ext_name::rows(named),
    })
}

/// [`declared_extensions`] as identities only (`id | M | enc`, zenoh
/// `iext::eid`), which is all the admission rule compares.
///
/// The rule reads these rather than the rows so that an image which admits but
/// never names an extension does not link the naming table's strings
/// ([`crate::ext_name::identities`] says what that cost). The two answer from
/// one private `space` lookup and one table, so they cannot disagree about a
/// carrier.
pub fn declared_identities(carrier: ExtCarrier) -> Option<&'static [u8]> {
    Some(match space(carrier)? {
        Space::ReadsNone => &[],
        Space::Named(named) => crate::ext_name::identities(named),
    })
}

/// Where the declarations of the message `carrier` names are written down.
enum Space {
    /// Its reader reads no extension, so no row of the naming table stands
    /// for it.
    ReadsNone,
    /// Its reader's declarations are the naming table's rows for this carrier.
    Named(crate::ext_name::ExtCarrier),
}

/// The one mapping from a message to its declarations, which
/// [`declared_extensions`] and [`declared_identities`] both read. `None` is a
/// message this build cannot name. Inlined so that `judge_end`, which asks only whether it
/// is `None`, folds to a constant for a constant carrier.
#[inline]
fn space(carrier: ExtCarrier) -> Option<Space> {
    use crate::ext_name::ExtCarrier as Named;
    let named = match carrier {
        ExtCarrier::Transport(wire_const::T_MID_INIT) => Named::Init,
        ExtCarrier::Transport(wire_const::T_MID_OPEN) => Named::Open,
        ExtCarrier::Transport(wire_const::T_MID_CLOSE | wire_const::T_MID_KEEP_ALIVE) => {
            Named::TransportPlain
        }
        ExtCarrier::Transport(wire_const::T_MID_OAM) => Named::TransportOam,
        ExtCarrier::Transport(wire_const::T_MID_FRAME) => Named::Frame,
        ExtCarrier::Transport(wire_const::T_MID_FRAGMENT) => Named::Fragment,
        ExtCarrier::Transport(wire_const::T_MID_JOIN) => Named::Join,
        // The scouting messages and four of the declarations read no extension
        // (`extension::skip_all`, or `extension::skip` with no arm before it), so
        // no row of the naming table stands for them.
        ExtCarrier::Scouting(wire_const::S_MID_SCOUT | wire_const::S_MID_HELLO)
        | ExtCarrier::Declaration(
            DeclarationKind::KeyExpr
            | DeclarationKind::UndeclKeyExpr
            | DeclarationKind::Subscriber
            | DeclarationKind::Token
            | DeclarationKind::Final,
        ) => return Some(Space::ReadsNone),
        ExtCarrier::Network(NetworkEnvelope::Push) => Named::Push,
        ExtCarrier::Network(NetworkEnvelope::Request) => Named::Request,
        ExtCarrier::Network(NetworkEnvelope::Response) => Named::Response,
        ExtCarrier::Network(NetworkEnvelope::ResponseFinal) => Named::ResponseFinal,
        ExtCarrier::Network(NetworkEnvelope::Interest) => Named::Interest,
        ExtCarrier::Network(NetworkEnvelope::Declare) => Named::Declare,
        ExtCarrier::Network(NetworkEnvelope::Oam) => Named::NetworkOam,
        ExtCarrier::Declaration(
            DeclarationKind::UndeclSubscriber
            | DeclarationKind::UndeclQueryable
            | DeclarationKind::UndeclToken,
        ) => Named::DeclareCommon,
        ExtCarrier::Declaration(DeclarationKind::Queryable) => Named::DeclareQueryable,
        ExtCarrier::Zenoh(ZenohBody::Put) => Named::Put,
        ExtCarrier::Zenoh(ZenohBody::Del) => Named::Del,
        ExtCarrier::Zenoh(ZenohBody::Query) => Named::Query,
        ExtCarrier::Zenoh(ZenohBody::Reply) => Named::Reply,
        ExtCarrier::Zenoh(ZenohBody::Err) => Named::Err,
        ExtCarrier::Transport(_) | ExtCarrier::Scouting(_) => return None,
    };
    Some(Space::Named(named))
}

/// Whether THIS build's participant reads the mandatory extension `eid` on the
/// message `carrier` names, whose reader declares `declared`.
///
/// Declared is not always enough, and the one exception is upstream's own: the
/// reader arm for the shared-memory marker of a `Put` and an `Err` is compiled
/// only with the `shared-memory` feature (`commons/zenoh-codec/src/zenoh/put.rs`
/// @ `ext::Shm::ID => {`, behind `#[cfg(feature = "shared-memory")]`, and the
/// same in `commons/zenoh-codec/src/zenoh/err.rs` @ `ext::Shm::ID => {`), and a
/// default build leaves that feature out. Such a reader
/// refuses the marked message as carrying an unknown mandatory extension, which
/// is the marker's whole purpose: a receiver that cannot map the segment must
/// not read the descriptor in the payload slot as data. wz reads the marker in
/// a build with `transport-shm`, and refuses it in one without, as upstream's
/// default build does.
fn reads_mandatory(carrier: ExtCarrier, declared: &[u8], eid: u8) -> bool {
    let is_declared = declared.contains(&eid);
    let compiled_in = match carrier {
        ExtCarrier::Zenoh(ZenohBody::Put | ZenohBody::Err) => {
            eid != crate::ext_header::body_eid::SHM || cfg!(feature = "transport-shm")
        }
        _ => true,
    };
    is_declared && compiled_in
}

/// Judge a decoded extension chain for the message named by `carrier`.
///
/// `headers` is the raw header byte of each entry in chain order. The
/// chain-continuation `Z` bit is not part of an extension's identity and is
/// masked off by [`ext_eid`], so a chain's LAST entry and the same extension
/// in the middle of one judge identically.
///
/// Reports the FIRST offending entry, matching both upstreams: zenoh's
/// `skip_all` loop and pico's `_z_msg_ext_decode_iter` both abort at the first
/// unknown mandatory extension rather than surveying the rest.
///
/// A build with `ext-body-rules` judges an entry with the reserved encoding
/// before its `M` bit, in zenoh's order: its reader fails on the encoding while
/// it reads the body, and only a body that was read is asked whether it is
/// mandatory.
pub fn judge_ext_chain(
    rules: ChainRules,
    carrier: ExtCarrier,
    headers: impl IntoIterator<Item = u8>,
) -> ExtAdmission {
    for header in headers {
        if let Some(verdict) = judge_one_header(rules, carrier, header) {
            return verdict;
        }
    }
    judge_end(carrier)
}

/// The verdict on one entry's header, `None` for one a participant may read on past: the rule
/// [`judge_entry`] applies to each entry before its body. A header rule `rules` add
/// ([`AddedRules::header`]) is asked first, as zenoh's reader fails on an encoding before it
/// asks whether the entry is mandatory.
fn judge_header(
    rules: ChainRules,
    carrier: ExtCarrier,
    declared: &[u8],
    header: u8,
) -> Option<ExtAdmission> {
    let eid = ext_eid(header);
    if let Some(refusal) = rules.header(eid) {
        return Some(refusal);
    }
    // zenoh-pico's refusal of an entry on a Reply is the one of an unknown mandatory extension
    // (`_z_msg_ext_unknown_error`), whatever the entry's own bit says.
    if rules.refuses_every_entry(carrier)
        || ((eid & EXT_FLAG_M) != 0 && !reads_mandatory(carrier, declared, eid))
    {
        return Some(ExtAdmission::UnknownMandatory { eid });
    }
    None
}

/// Judge the ENTRIES of a decoded network or zenoh-body chain for the message named by
/// `carrier`: each entry's header by the rule [`judge_ext_chain`] applies, and then the body of
/// an extension the message declares by what that extension's reader refuses
/// ([`ExtAdmission::MalformedExt`]), in chain order, the first offender reported. Upstream reads
/// the chain one entry at a time, the unknown ones by their header and the declared ones by their
/// typed reader, and stops at the first it refuses, so whichever offence comes first is the one
/// its decoder fails on.
///
/// `entries` is the chain held (a slice's references) or walked where its frame lies (entries by
/// value). An entry whose body this build holds as something other than plain bytes (a Query's
/// value after a shared-memory marker, a list of slices) is judged by its header alone: the chain
/// decode read its structure, and its reader is the shared-memory one.
pub fn judge_ext_entries<E: crate::ext_view::ExtEntryView>(
    rules: ChainRules,
    carrier: ExtCarrier,
    entries: impl IntoIterator<Item = E>,
) -> ExtAdmission {
    for entry in entries {
        if let Some(verdict) = judge_one(rules, carrier, &entry) {
            return verdict;
        }
    }
    judge_end(carrier)
}

/// [`judge_ext_entries`] over a chain a message may not carry, held as a slice of its entries:
/// `None` is a message with no chain, which carries nothing to refuse
/// ([`ExtAdmission::Admissible`]).
pub fn judge_chain<E: crate::ext_view::ExtEntryView>(
    rules: ChainRules,
    carrier: ExtCarrier,
    chain: Option<&[E]>,
) -> ExtAdmission {
    judge_entries(rules, carrier, chain.map(|chain| chain.iter()))
}

/// [`judge_chain`] over the entries a chain yields, held or walked where its frame lies, so the
/// held, the lent and the walked forms of a message refuse the same chains.
pub fn judge_entries<I>(rules: ChainRules, carrier: ExtCarrier, entries: Option<I>) -> ExtAdmission
where
    I: IntoIterator,
    I::Item: crate::ext_view::ExtEntryView,
{
    entries.map_or(ExtAdmission::Admissible, |entries| {
        judge_ext_entries(rules, carrier, entries)
    })
}

/// `first` unless it is admissible, and then `next()`: the chains of a message are read in the
/// order upstream reads them, the envelope's before the body's, and the first offender is the one
/// reported. A verdict that is no refusal and no admission (`Unjudged`) stops the reading as well,
/// since a build that cannot judge the envelope has no space to judge the body against either.
///
/// The order is the rule's and not a reader's, so every reader of a message (the owned one, and
/// each one read where its frame lies) takes it from here, and it is compiled whatever a build
/// reads: a generic item costs nothing in a build that calls it nowhere.
pub fn then_judge(first: ExtAdmission, next: impl FnOnce() -> ExtAdmission) -> ExtAdmission {
    match first {
        ExtAdmission::Admissible => next(),
        other => other,
    }
}

/// The verdict on a Declare: its own chain (`outer`), then the chain of the declaration it
/// carries (`kind`, `chain`), each against its own space. One rule for the owned message and the
/// Declare read where its frame lies, so the receive path that delivers a Declare without copying
/// it refuses exactly what the one that copies it does.
pub fn judge_declare_chains<E: crate::ext_view::ExtEntryView>(
    rules: ChainRules,
    outer: Option<&[E]>,
    kind: DeclarationKind,
    chain: Option<&[E]>,
) -> ExtAdmission {
    then_judge(
        judge_chain(rules, ExtCarrier::Network(NetworkEnvelope::Declare), outer),
        || judge_chain(rules, ExtCarrier::Declaration(kind), chain),
    )
}

/// The verdict on one entry, `None` for one a participant reads past: what [`judge_entry`]
/// answers, asked only of an entry the rule's screen does not pass ([`may_refuse`]). An entry
/// no reader can refuse (an extension that is not mandatory, of an encoding with a shape, and
/// with no body rule on any carrier) is read past here, inline, with no call.
#[inline(always)]
pub(crate) fn judge_one<E: crate::ext_view::ExtEntryView>(
    rules: ChainRules,
    carrier: ExtCarrier,
    entry: &E,
) -> Option<ExtAdmission> {
    if may_refuse(rules, carrier, entry.header()) {
        judge_entry(rules, carrier, JudgedEntry::of(entry))
    } else {
        None
    }
}

/// [`judge_one`] for an entry judged by its header alone.
#[inline(always)]
pub(crate) fn judge_one_header(
    rules: ChainRules,
    carrier: ExtCarrier,
    header: u8,
) -> Option<ExtAdmission> {
    if may_refuse(rules, carrier, header) {
        judge_entry(rules, carrier, JudgedEntry::header(header))
    } else {
        None
    }
}

/// The rule's screen: whether a rule can refuse the entry whose header is `header` on the message
/// `carrier` names. The header rule refuses a mandatory extension, a body rule exists only for
/// the identities of [`BODY_RULED`], the rules `rules` add only for those of
/// [`AddedRules::SCREENED`], and only a Reply's chain may be refused whole
/// ([`ChainRules::refuses_every_entry`]), so an entry that is none of these is read past on
/// every message this build names, and on one it cannot name the chain's verdict is unjudged
/// whatever its entries are (`judge_end`).
#[inline(always)]
const fn may_refuse(rules: ChainRules, carrier: ExtCarrier, header: u8) -> bool {
    screens_in(rules, header) || rules.refuses_every_entry(carrier)
}

/// The part of the screen ([`may_refuse`]) a header decides on any carrier: a mandatory entry,
/// or one of an identity a body rule or an added rule reads.
#[inline(always)]
const fn screens_in(rules: ChainRules, header: u8) -> bool {
    let eid = ext_eid(header);
    (eid & EXT_FLAG_M) != 0 || (screened(rules) & eid_bit(eid)) != 0
}

/// One entry of a chain as the rule reads it: its header, and its body in the shape a declared
/// extension's reader reads ([`BodyRule`]). What [`judge_entry`] takes, so the one compiled
/// rule serves every type a build holds an entry as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct JudgedEntry<'a> {
    header: u8,
    body: JudgedBody<'a>,
}

/// The body of a [`JudgedEntry`], as far as a body rule reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JudgedBody<'a> {
    /// The value of a z64 body.
    Zint(u64),
    /// A ZBuf body that is a plain run of bytes.
    Plain(&'a [u8]),
    /// No body a rule reads: a unit, a ZBuf this build holds as a list of slices, or an entry
    /// judged by its header alone.
    Unread,
}

impl<'a> JudgedEntry<'a> {
    /// What the rule reads of `entry`. An entry answers a ZInt or plain bytes, never both, as its
    /// encoding says.
    #[inline(always)]
    fn of<E: crate::ext_view::ExtEntryView>(entry: &'a E) -> Self {
        let body = if let Some(value) = entry.zint() {
            JudgedBody::Zint(value)
        } else if let Some(bytes) = entry.plain_zbuf() {
            JudgedBody::Plain(bytes)
        } else {
            JudgedBody::Unread
        };
        Self {
            header: entry.header(),
            body,
        }
    }

    /// An entry judged by its header alone, as the header rule judges a transport chain.
    #[inline(always)]
    const fn header(header: u8) -> Self {
        Self {
            header,
            body: JudgedBody::Unread,
        }
    }
}

/// The verdict on one entry of a chain of the message `carrier` names: `None` for an entry a
/// participant may read on past, else the verdict on the whole chain, which is
/// [`ExtAdmission::Unjudged`] for a message this build cannot name. The one body of the rule
/// every chain reader reaches through the screen ([`judge_one`], [`judge_one_header`]).
#[inline(never)]
fn judge_entry(
    rules: ChainRules,
    carrier: ExtCarrier,
    entry: JudgedEntry<'_>,
) -> Option<ExtAdmission> {
    let Some(declared) = declared_identities(carrier) else {
        return Some(ExtAdmission::Unjudged);
    };
    if let Some(refusal) = judge_header(rules, carrier, declared, entry.header) {
        return Some(refusal);
    }
    // A header judged alone, the transport chains' case, has no body to look a rule up for.
    if matches!(entry.body, JudgedBody::Unread) {
        return None;
    }
    let eid = ext_eid(entry.header);
    let reads = match body_rule(carrier, eid) {
        Some(rule) => body_reads(rules, rule, entry.body),
        None => rules.body(carrier, eid, entry.body)?,
    };
    (!reads).then_some(ExtAdmission::MalformedExt { eid })
}

/// The verdict on a chain whose every entry [`judge_entry`] read past, an empty one included:
/// admissible on a message this build names, unjudged on one it cannot. Inlined, so a caller whose
/// carrier is a constant reads a constant.
#[inline(always)]
fn judge_end(carrier: ExtCarrier) -> ExtAdmission {
    if space(carrier).is_some() {
        ExtAdmission::Admissible
    } else {
        ExtAdmission::Unjudged
    }
}

/// The one chain hook of this crate: what a generated read that judges a chain as it reads it
/// (a view's `decode_with`) shows each entry to, decoded, with the bytes it lies in. One concrete
/// type for every message, told apart by the data it holds (the carrier its message's own chain is
/// judged against) and by the site the read names each chain by, so the generated read is
/// instantiated once for every message that reads through it; a hook type per reader is one more
/// copy of each generated read it reaches.
///
/// Every entry is admitted to the read, so the read goes to the message's end and its own refusals
/// stay its own. Each chain is judged against the space of the message or body that carries it
/// ([`Self::carrier_at`]), in the order the read shows them, and the first chain that is not
/// admissible is the message's verdict ([`Self::verdict`]), as [`then_judge`] orders the chains of
/// a held message. A transport chain is judged by its headers, as [`judge_ext_chain`] judges one;
/// any other by the rule's one body over the entry the read decoded. The hook also answers what
/// the session takes of a handshake chain (`inbound::ChainAnswers`), holds the first refusal of
/// keeping an entry until the read is done ([`Self::finish`]), and keeps the entries a Push's
/// delivery reads ([`Self::push`]).
// The reads of a frame that show it their chains are the storage profile's (`inbound`,
// `network_message`), so a frame codec alone builds none of it.
#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "session-unicast"
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-response-final",
        feature = "rx-response",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "rx-control",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "codec-push",
        feature = "storage-profile",
        any(
            feature = "alloc",
            all(
                feature = "rx-push",
                any(test, feature = "session-unicast", feature = "session-multicast")
            )
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-response",
        feature = "rx-response",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-request",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "scouting-active",
        feature = "alloc",
        feature = "codec-scout",
        feature = "codec-hello",
        target_has_atomic = "ptr"
    )
))]
pub(crate) struct ChainAdmission<'k, 'a> {
    /// The rules the chains are judged by.
    rules: ChainRules,
    /// The carrier of the message's own chain, and of every chain whose site names no other.
    carrier: ExtCarrier,
    /// The carrier of the chain the read shows now; `None` for a chain of a body this build does
    /// not name, which is judged by no rule.
    current: Option<ExtCarrier>,
    /// The verdict of the first entry of the current chain the rule answers for; `None` while
    /// each was read past.
    answer: Option<ExtAdmission>,
    /// The verdict of the first chain the read left that was not admissible: the message's.
    settled: Option<ExtAdmission>,
    /// How many entries the read showed: whether the message carried a chain, and where the last
    /// region entry stands among them.
    shown: usize,
    /// How many entries the read had shown when the current chain began.
    chain_at: usize,
    /// The verdict on a chain of the message whose every entry the rule read past
    /// (`judge_end` of `carrier`): fixed when the hook is made, where a caller names the
    /// carrier as a constant, rather than looked up again for the carrier the read shows now. A
    /// body's chain ends as its message's does, since only a network message, each of which this
    /// build names, carries one, and every body's space is named.
    end: ExtAdmission,
    /// Whether the current chain, a Put's, showed its first shared-memory marker, which the rule
    /// judges by the marker's own header, at the place it stands, and keeps nothing of.
    #[cfg(any(
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-response-final",
            feature = "rx-response",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "rx-control",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "codec-push",
            feature = "storage-profile",
            any(
                feature = "alloc",
                all(
                    feature = "rx-push",
                    any(test, feature = "session-unicast", feature = "session-multicast")
                )
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-response",
            feature = "rx-response",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-request",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        )
    ))]
    marker_seen: bool,
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile",
        any(
            feature = "codec-init-body",
            feature = "codec-open-body",
            feature = "codec-close",
            feature = "codec-keep-alive"
        )
    ))]
    answers: crate::inbound::ChainAnswers<'a>,
    /// The last region entry the read showed, by its place: taken from the view once the read is
    /// done.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile",
        feature = "codec-init-body",
        feature = "handshake-regions"
    ))]
    region_at: Option<usize>,
    /// The first refusal of keeping an entry, as the slot profile's keeping answers it.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "session-slot",
        any(
            feature = "codec-init-body",
            feature = "codec-open-body",
            feature = "codec-close",
            feature = "codec-keep-alive"
        )
    ))]
    refused: Option<crate::parse_error::InboundParseError>,
    /// The entries a Push's delivery reads, kept as the read decodes them; `None` for a read
    /// that keeps none.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-push",
        feature = "storage-profile",
        any(
            feature = "alloc",
            all(
                feature = "rx-push",
                any(test, feature = "session-unicast", feature = "session-multicast")
            )
        ),
        any(
            test,
            all(feature = "rx-push", any(feature = "session-unicast", wz_group_frames))
        )
    ))]
    push: Option<&'k mut crate::network_message::PushExts<'a>>,
    /// The entries a Response's delivery reads, kept as the read decodes them; `None` for a read
    /// that keeps none.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-response",
        feature = "rx-response",
        feature = "storage-profile",
        any(test, feature = "session-unicast", wz_group_frames)
    ))]
    response: Option<&'k mut crate::network_message::ResponseExts<'a>>,
    /// The entries a Request's dispatch reads, kept as the read decodes them; `None` for a read
    /// that keeps none.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "storage-profile",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ))]
    request: Option<&'k mut crate::network_message::RequestExts<'a>>,
    /// The frame the read's chain lies in, which a handshake's answers borrow, and the record
    /// the read keeps entries in.
    _frame: core::marker::PhantomData<(&'a (), &'k ())>,
}

/// The chains of a body, each by the site its generated read names it (the chain rule's constant,
/// so a dispatch on it folds in each instance of the read). A message's own chain is named by no
/// site here: it is judged against the carrier the hook was made with.
#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-response-final",
        feature = "rx-response",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "rx-control",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "codec-push",
        feature = "storage-profile",
        any(
            feature = "alloc",
            all(
                feature = "rx-push",
                any(test, feature = "session-unicast", feature = "session-multicast")
            )
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-response",
        feature = "rx-response",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-request",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-declare",
        feature = "rx-control",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    )
))]
/// What tells the codec a chain's site names from every other with a chain, in one word: the length
/// of its name and its last two letters. A hook asks it of every entry, where the name itself is a
/// string to compare with each it may be.
// Inlined where the site is the read's constant, so it folds.
#[inline(always)]
const fn site_mark(site: &sce_forge_runtime::codec::ChainSite) -> u32 {
    let name = site.codec.as_bytes();
    match name {
        [.., a, b] => ((name.len() as u32) << 16) | ((*a as u32) << 8) | *b as u32,
        _ => 0,
    }
}

#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-response-final",
        feature = "rx-response",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "rx-control",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "codec-push",
        feature = "storage-profile",
        any(
            feature = "alloc",
            all(
                feature = "rx-push",
                any(test, feature = "session-unicast", feature = "session-multicast")
            )
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-response",
        feature = "rx-response",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-request",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    )
))]
mod body_chain {
    use super::site_mark;
    use sce_forge_runtime::codec::ChainSite;

    /// The mark of the chain `codec` declares.
    const fn mark(codec: &'static str) -> u32 {
        site_mark(&ChainSite {
            codec,
            field: "extensions",
        })
    }

    /// The chain of a Put, and of a body of a tag no arm names that the codec reads as a Put's.
    pub(super) const PUT: u32 = mark("msg_put");
    /// The chain of a Del.
    pub(super) const DEL: u32 = mark("msg_del");
    /// The chain of a Reply, its own beside its Put's or Del's.
    pub(super) const REPLY: u32 = mark("reply");
    /// The chain of an Err.
    pub(super) const ERR: u32 = mark("err");
    /// The chain of a Query, and of a body of a tag no arm names that the codec reads as a Query.
    pub(super) const QUERY: u32 = mark("query");
}

#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "session-unicast"
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-response-final",
        feature = "rx-response",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "rx-control",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "codec-push",
        feature = "storage-profile",
        any(
            feature = "alloc",
            all(
                feature = "rx-push",
                any(test, feature = "session-unicast", feature = "session-multicast")
            )
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-response",
        feature = "rx-response",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-request",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "scouting-active",
        feature = "alloc",
        feature = "codec-scout",
        feature = "codec-hello",
        target_has_atomic = "ptr"
    )
))]
impl<'k, 'a> ChainAdmission<'k, 'a> {
    /// The chain of the message `carrier` names, judged by `rules`, before the read shows an
    /// entry.
    pub(crate) fn new(rules: ChainRules, carrier: ExtCarrier) -> Self {
        Self {
            rules,
            carrier,
            current: Some(carrier),
            answer: None,
            settled: None,
            shown: 0,
            chain_at: 0,
            end: judge_end(carrier),
            #[cfg(any(
                all(
                    feature = "codec-frame",
                    feature = "storage-profile",
                    feature = "codec-response-final",
                    feature = "rx-response",
                    any(
                        all(test, feature = "alloc"),
                        feature = "session-unicast",
                        wz_group_frames
                    )
                ),
                all(
                    feature = "codec-frame",
                    feature = "storage-profile",
                    feature = "rx-control",
                    any(
                        all(test, feature = "alloc"),
                        feature = "session-unicast",
                        wz_group_frames
                    )
                ),
                all(
                    feature = "codec-frame",
                    feature = "codec-push",
                    feature = "storage-profile",
                    any(
                        feature = "alloc",
                        all(
                            feature = "rx-push",
                            any(test, feature = "session-unicast", feature = "session-multicast")
                        )
                    )
                ),
                all(
                    feature = "codec-frame",
                    feature = "storage-profile",
                    feature = "codec-response",
                    feature = "rx-response",
                    any(
                        all(test, feature = "alloc"),
                        feature = "session-unicast",
                        wz_group_frames
                    )
                ),
                all(
                    feature = "codec-frame",
                    feature = "storage-profile",
                    feature = "codec-request",
                    any(
                        all(test, feature = "alloc"),
                        feature = "session-unicast",
                        wz_group_frames
                    )
                )
            ))]
            marker_seen: false,
            #[cfg(all(
                feature = "codec-frame",
                feature = "session-unicast",
                feature = "storage-profile",
                any(
                    feature = "codec-init-body",
                    feature = "codec-open-body",
                    feature = "codec-close",
                    feature = "codec-keep-alive"
                )
            ))]
            answers: crate::inbound::ChainAnswers::NONE,
            #[cfg(all(
                feature = "codec-frame",
                feature = "session-unicast",
                feature = "storage-profile",
                feature = "codec-init-body",
                feature = "handshake-regions"
            ))]
            region_at: None,
            #[cfg(all(
                feature = "codec-frame",
                feature = "session-unicast",
                feature = "session-slot",
                any(
                    feature = "codec-init-body",
                    feature = "codec-open-body",
                    feature = "codec-close",
                    feature = "codec-keep-alive"
                )
            ))]
            refused: None,
            #[cfg(all(
                feature = "codec-frame",
                feature = "codec-push",
                feature = "storage-profile",
                any(
                    feature = "alloc",
                    all(
                        feature = "rx-push",
                        any(test, feature = "session-unicast", feature = "session-multicast")
                    )
                ),
                any(
                    test,
                    all(feature = "rx-push", any(feature = "session-unicast", wz_group_frames))
                )
            ))]
            push: None,
            #[cfg(all(
                feature = "codec-frame",
                feature = "codec-response",
                feature = "rx-response",
                feature = "storage-profile",
                any(test, feature = "session-unicast", wz_group_frames)
            ))]
            response: None,
            #[cfg(all(
                feature = "codec-frame",
                feature = "codec-request",
                feature = "rx-request",
                feature = "storage-profile",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ))]
            request: None,
            _frame: core::marker::PhantomData,
        }
    }

    /// The chains of a Push, its own and its body's, keeping the entries its delivery reads in
    /// `exts`, where the record holds them: emptied first, and filled as the read shows each.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-push",
        feature = "storage-profile",
        any(
            feature = "alloc",
            all(
                feature = "rx-push",
                any(test, feature = "session-unicast", feature = "session-multicast")
            )
        ),
        any(
            test,
            all(feature = "rx-push", any(feature = "session-unicast", wz_group_frames))
        )
    ))]
    pub(crate) fn push(
        rules: ChainRules,
        exts: &'k mut crate::network_message::PushExts<'a>,
    ) -> Self {
        *exts = crate::network_message::PushExts::default();
        Self {
            push: Some(exts),
            ..Self::new(rules, ExtCarrier::Network(NetworkEnvelope::Push))
        }
    }

    /// The chains of a Response, its own and its Reply's body's, keeping the entries its delivery
    /// reads in `exts`, as [`Self::push`] keeps a Push's.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-response",
        feature = "rx-response",
        feature = "storage-profile",
        any(test, feature = "session-unicast", wz_group_frames)
    ))]
    pub(crate) fn response(
        rules: ChainRules,
        exts: &'k mut crate::network_message::ResponseExts<'a>,
    ) -> Self {
        *exts = crate::network_message::ResponseExts::default();
        Self {
            response: Some(exts),
            ..Self::new(rules, ExtCarrier::Network(NetworkEnvelope::Response))
        }
    }

    /// The chains of a Request, its own and its Query's, keeping the entries its dispatch reads in
    /// `exts`, as [`Self::push`] keeps a Push's.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "storage-profile",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ))]
    pub(crate) fn request(
        rules: ChainRules,
        exts: &'k mut crate::network_message::RequestExts<'a>,
    ) -> Self {
        *exts = crate::network_message::RequestExts::default();
        Self {
            request: Some(exts),
            ..Self::new(rules, ExtCarrier::Network(NetworkEnvelope::Request))
        }
    }

    /// The rule's verdict on the chains the read showed: the first that is not admissible, each
    /// the first verdict the rule answered in it, else the end of the chain against its carrier's
    /// space; admissible for a message with no chain. Read by the session tier's reads alone.
    #[cfg(any(test, feature = "storage-profile"))]
    pub(crate) fn verdict(&self) -> ExtAdmission {
        self.settled.unwrap_or_else(|| self.chain_verdict())
    }

    /// The verdict on the chain the read shows now.
    // Out of line: every read of a verdict carried a copy of its three tests.
    #[inline(never)]
    fn chain_verdict(&self) -> ExtAdmission {
        if self.current.is_none() {
            return ExtAdmission::Admissible;
        }
        match self.answer {
            Some(answer) => answer,
            None if self.shown > self.chain_at => self.end,
            None => ExtAdmission::Admissible,
        }
    }

    /// The carrier the chain `site` is judged against: a body's own space for a body's chain, none
    /// for the Put's or the Del's of a Request in a build that names neither body there, and the
    /// message's for its own. Inlined where the site is the read's constant, so it folds.
    #[inline(always)]
    fn carrier_at(&self, site: sce_forge_runtime::codec::ChainSite) -> Option<ExtCarrier> {
        #[cfg(any(
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "codec-response-final",
                feature = "rx-response",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ),
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "rx-control",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ),
            all(
                feature = "codec-frame",
                feature = "codec-push",
                feature = "storage-profile",
                any(
                    feature = "alloc",
                    all(
                        feature = "rx-push",
                        any(test, feature = "session-unicast", feature = "session-multicast")
                    )
                )
            ),
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "codec-response",
                feature = "rx-response",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ),
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "codec-request",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            )
        ))]
        {
            let mark = site_mark(&site);
            if mark == body_chain::PUT || mark == body_chain::DEL {
                #[cfg(not(feature = "request-put-del"))]
                if self.carrier == ExtCarrier::Network(NetworkEnvelope::Request) {
                    return None;
                }
                return Some(ExtCarrier::Zenoh(if mark == body_chain::PUT {
                    ZenohBody::Put
                } else {
                    ZenohBody::Del
                }));
            }
            if mark == body_chain::REPLY {
                return Some(ExtCarrier::Zenoh(ZenohBody::Reply));
            }
            if mark == body_chain::ERR {
                return Some(ExtCarrier::Zenoh(ZenohBody::Err));
            }
            if mark == body_chain::QUERY {
                return Some(ExtCarrier::Zenoh(ZenohBody::Query));
            }
        }
        let _ = site;
        Some(self.carrier)
    }

    /// The read has begun a chain judged against `carrier`, or goes on with the one before: a
    /// chain left is whole, so a refusal in it is the message's and no later chain is judged.
    #[inline(always)]
    fn enter(&mut self, carrier: Option<ExtCarrier>) {
        if carrier == self.current {
            return;
        }
        if self.settled.is_none() {
            let verdict = self.chain_verdict();
            if verdict != ExtAdmission::Admissible {
                self.settled = Some(verdict);
            }
        }
        self.current = carrier;
        self.answer = None;
        self.chain_at = self.shown;
        #[cfg(any(
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "codec-response-final",
                feature = "rx-response",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ),
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "rx-control",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ),
            all(
                feature = "codec-frame",
                feature = "codec-push",
                feature = "storage-profile",
                any(
                    feature = "alloc",
                    all(
                        feature = "rx-push",
                        any(test, feature = "session-unicast", feature = "session-multicast")
                    )
                )
            ),
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "codec-response",
                feature = "rx-response",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ),
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "codec-request",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            )
        ))]
        {
            self.marker_seen = false;
        }
    }

    /// The entry headed `header` the read showed, as the rule reads it (`judged`), of a chain
    /// judged against `carrier`: the chain it begins or goes on with, and the rule's judgement of
    /// it. `marked` is whether the Put's codec names the entry its shared-memory marker
    /// (`Self::names_put_marker`). The marker's own header where the entry is a Put's first such
    /// marker (`Self::put_marker`), `None` for every other. Out of line, so the entries of every
    /// type a read shows (`Self::show`, `Self::show_query`) are judged by one body.
    #[inline(never)]
    fn note(
        &mut self,
        carrier: Option<ExtCarrier>,
        header: u8,
        marked: bool,
        judged: JudgedEntry<'_>,
    ) -> Option<u8> {
        self.enter(carrier);
        let marker = self.put_marker(marked);
        self.judge_shown(header, marker, judged);
        marker
    }

    /// Judge the entry headed `header` of the current chain, as the read decoded it (`judged`):
    /// by the marker's own header (`marker`) where it is a Put's first shared-memory marker, else
    /// through the rule's screen.
    #[inline(always)]
    fn judge_shown(&mut self, header: u8, marker: Option<u8>, judged: JudgedEntry<'_>) {
        let Some(carrier) = self.current else {
            return;
        };
        if self.settled.is_some() || self.answer.is_some() {
            return;
        }
        self.answer = if let Some(named) = marker {
            judge_one_header(self.rules, carrier, named)
        } else if may_refuse(self.rules, carrier, header) {
            self.judge(carrier, header, judged)
        } else {
            None
        };
    }

    /// One entry the read showed, decoded, of a chain judged against `carrier`. Out of line: one
    /// body for every read that shows its chains to this hook.
    #[inline(never)]
    fn show(
        &mut self,
        carrier: Option<ExtCarrier>,
        entry: &wz_codecs::ext_entry::ExtEntryView<'a>,
    ) {
        let header = entry.header;
        let marker = self.note(
            carrier,
            header,
            Self::names_put_marker(entry),
            JudgedEntry::of(entry),
        );
        #[cfg(all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "session-slot",
            any(
                feature = "codec-init-body",
                feature = "codec-open-body",
                feature = "codec-close",
                feature = "codec-keep-alive"
            )
        ))]
        if self.refused.is_none()
            && keeps_chain(self.carrier)
            && crate::ext_chain::reads_received_ext(header)
        {
            if let Err(refused) = crate::ext_chain::received_entry(entry) {
                self.refused = Some(refused);
            }
        }
        #[cfg(all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "storage-profile",
            any(
                feature = "codec-init-body",
                feature = "codec-open-body",
                feature = "codec-close",
                feature = "codec-keep-alive"
            )
        ))]
        self.answers.note_shown(entry);
        #[cfg(all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "storage-profile",
            feature = "codec-init-body",
            feature = "handshake-regions"
        ))]
        if ext_eid(header) == ext_eid(crate::extregion::REGION_NAME_EXT_HEADER) {
            self.region_at = Some(self.shown);
        }
        #[cfg(all(
            feature = "codec-frame",
            feature = "codec-push",
            feature = "storage-profile",
            any(
                feature = "alloc",
                all(
                    feature = "rx-push",
                    any(test, feature = "session-unicast", feature = "session-multicast")
                )
            ),
            any(
                test,
                all(feature = "rx-push", any(feature = "session-unicast", wz_group_frames))
            )
        ))]
        if let Some(kept) = self.push.as_mut() {
            match self.current {
                Some(ExtCarrier::Network(NetworkEnvelope::Push)) => kept.keep_push_entry(entry),
                Some(ExtCarrier::Zenoh(ZenohBody::Put)) if marker.is_none() => {
                    kept.keep_body_entry(entry, crate::ext_header::body_eid::PUT_ATTACHMENT)
                }
                Some(ExtCarrier::Zenoh(ZenohBody::Del)) => {
                    kept.keep_body_entry(entry, crate::ext_header::body_eid::DEL_ATTACHMENT)
                }
                _ => {}
            }
        }
        #[cfg(all(
            feature = "codec-frame",
            feature = "codec-response",
            feature = "rx-response",
            feature = "storage-profile",
            any(test, feature = "session-unicast", wz_group_frames)
        ))]
        if let Some(kept) = self.response.as_mut() {
            match self.current {
                Some(ExtCarrier::Network(NetworkEnvelope::Response)) => kept.keep_own_entry(entry),
                Some(ExtCarrier::Zenoh(ZenohBody::Put)) if marker.is_none() => {
                    kept.keep_body_entry(entry, crate::ext_header::body_eid::PUT_ATTACHMENT)
                }
                Some(ExtCarrier::Zenoh(ZenohBody::Del)) => {
                    kept.keep_body_entry(entry, crate::ext_header::body_eid::DEL_ATTACHMENT)
                }
                _ => {}
            }
        }
        #[cfg(all(
            feature = "codec-frame",
            feature = "codec-request",
            feature = "rx-request",
            feature = "storage-profile",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ))]
        if let Some(kept) = self.request.as_mut() {
            match self.current {
                Some(ExtCarrier::Network(NetworkEnvelope::Request)) => kept.keep_own_entry(entry),
                // A publication's body chain, kept as a Push's body's is, by the Push's keeper.
                #[cfg(all(
                    feature = "request-put-del",
                    feature = "codec-push",
                    feature = "rx-push"
                ))]
                Some(ExtCarrier::Zenoh(ZenohBody::Put)) if marker.is_none() => kept
                    .publication
                    .keep_body_entry(entry, crate::ext_header::body_eid::PUT_ATTACHMENT),
                #[cfg(all(
                    feature = "request-put-del",
                    feature = "codec-push",
                    feature = "rx-push"
                ))]
                Some(ExtCarrier::Zenoh(ZenohBody::Del)) => kept
                    .publication
                    .keep_body_entry(entry, crate::ext_header::body_eid::DEL_ATTACHMENT),
                _ => {}
            }
        }
        // A build that keeps no Push's and no Response's entries has no use for the marker.
        let _ = marker;
        // A count of the entries one frame holds, each at least a byte of it: it cannot reach the
        // bound, which it would stay at rather than wrap.
        self.shown = self.shown.saturating_add(1);
    }

    /// One entry of the chain of the declaration a Declare carries, read after the Declare's own:
    /// judged against the space of the declaration whose codec `mark` names ([`site_mark`]). An entry
    /// the screen passes is read on past before the mark is looked at, and no entry is kept, since
    /// no reader of a Declare asks the hook for one.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-declare",
        feature = "rx-control",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ))]
    #[inline(never)]
    fn show_declaration(&mut self, mark: u32, entry: &wz_codecs::ext_entry::ExtEntryView<'a>) {
        // A declaration's chain is never a Reply's, so the screen of an entry's header decides.
        if !screens_in(self.rules, entry.header) {
            return;
        }
        let carrier = declaration_at(mark);
        let judged = JudgedEntry::of(entry);
        let eid = ext_eid(entry.header);
        // The key an undeclaration carries, the one extension a well-formed declaration has that
        // the screen does not pass: its reader is asked at once, as the rule asks it of an
        // extension the message declares.
        let refusal = match body_rule(carrier, eid) {
            Some(rule) => self.rules.header(eid).or_else(|| {
                (!body_reads(self.rules, rule, judged.body))
                    .then_some(ExtAdmission::MalformedExt { eid })
            }),
            None => judge_entry(self.rules, carrier, judged),
        };
        if let Some(refusal) = refusal {
            // The last chain of its message: what it is refused for is the message's verdict,
            // unless the Declare's own chain or an entry before this one was refused first.
            let before = self.verdict();
            self.settled = Some(if before == ExtAdmission::Admissible {
                refusal
            } else {
                before
            });
        }
    }

    /// One entry of a Query's chain the read showed, decoded: judged, and kept where the read keeps
    /// what a Request's dispatch reads (`Self::request`). Out of line, as [`Self::show`] is.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ))]
    #[inline(never)]
    fn show_query(
        &mut self,
        carrier: Option<ExtCarrier>,
        entry: &wz_codecs::query_ext_entry::QueryExtEntryView<'a>,
    ) {
        // A Query's chain carries no Put's marker.
        self.note(
            carrier,
            crate::ext_view::ExtEntryView::header(entry),
            false,
            JudgedEntry::of(entry),
        );
        #[cfg(all(
            feature = "codec-frame",
            feature = "codec-request",
            feature = "rx-request",
            feature = "storage-profile",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ))]
        if let Some(kept) = self.request.as_mut() {
            if carrier == Some(ExtCarrier::Zenoh(ZenohBody::Query)) {
                kept.keep_query_entry(entry);
            }
        }
        self.shown = self.shown.saturating_add(1);
    }

    /// Whether the Put's codec names `entry` its shared-memory marker: the codec's key of the
    /// marker's place among a Put's entries, so the marker's identity is the document's and not a
    /// copy of it here.
    #[inline(always)]
    fn names_put_marker(entry: &wz_codecs::ext_entry::ExtEntryView<'_>) -> bool {
        <wz_codecs::msg_put::MsgPutExtensionsHas0x12Key as sce_forge_runtime::codec::Key<_>>::matches(
            entry,
        )
    }

    /// The marker's own header when the entry the read showed, `marked` as the Put's marker
    /// (`Self::names_put_marker`), is the first shared-memory marker of the current chain, a
    /// Put's: a Put holds that marker as a place among its entries, a unit the rule judges by the
    /// marker's header and a delivery keeps nothing of. `None` for every other entry.
    #[inline(always)]
    fn put_marker(&mut self, marked: bool) -> Option<u8> {
        #[cfg(any(
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "codec-response-final",
                feature = "rx-response",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ),
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "rx-control",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ),
            all(
                feature = "codec-frame",
                feature = "codec-push",
                feature = "storage-profile",
                any(
                    feature = "alloc",
                    all(
                        feature = "rx-push",
                        any(test, feature = "session-unicast", feature = "session-multicast")
                    )
                )
            ),
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "codec-response",
                feature = "rx-response",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ),
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "codec-request",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            )
        ))]
        if self.current == Some(ExtCarrier::Zenoh(ZenohBody::Put)) && !self.marker_seen && marked {
            self.marker_seen = true;
            return Some(wz_codecs::msg_put::MsgPutExtensionsHas0x12Key::named().header);
        }
        let _ = marked;
        None
    }

    /// The verdict on one entry the screen cannot pass: a transport chain's by its header, any
    /// other's by the rule's one body over what the read decoded of the entry (`judged`).
    #[inline(always)]
    fn judge(
        &self,
        carrier: ExtCarrier,
        header: u8,
        judged: JudgedEntry<'_>,
    ) -> Option<ExtAdmission> {
        // A build with no reader of a network or body chain through the hook judges headers alone.
        #[cfg(any(
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "codec-response-final",
                feature = "rx-response",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ),
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "rx-control",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ),
            all(
                feature = "codec-frame",
                feature = "codec-push",
                feature = "storage-profile",
                any(
                    feature = "alloc",
                    all(
                        feature = "rx-push",
                        any(test, feature = "session-unicast", feature = "session-multicast")
                    )
                )
            ),
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "codec-response",
                feature = "rx-response",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            ),
            all(
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "codec-request",
                any(
                    all(test, feature = "alloc"),
                    feature = "session-unicast",
                    wz_group_frames
                )
            )
        ))]
        if !matches!(carrier, ExtCarrier::Transport(_)) {
            return judge_entry(self.rules, carrier, judged);
        }
        let _ = judged;
        judge_entry(self.rules, carrier, JudgedEntry::header(header))
    }

    /// The chain's verdict and what its readers take, or the refusal of keeping an entry: asked
    /// after the read's own refusals of the message, in the decoder's order.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile",
        any(
            feature = "codec-init-body",
            feature = "codec-open-body",
            feature = "codec-close",
            feature = "codec-keep-alive"
        )
    ))]
    pub(crate) fn finish(
        self,
    ) -> Result<
        (ExtAdmission, crate::inbound::ChainAnswers<'a>),
        crate::parse_error::InboundParseError,
    > {
        #[cfg(all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "session-slot",
            any(
                feature = "codec-init-body",
                feature = "codec-open-body",
                feature = "codec-close",
                feature = "codec-keep-alive"
            )
        ))]
        if let Some(refused) = self.refused {
            return Err(refused);
        }
        Ok((self.verdict(), self.answers))
    }

    /// [`Self::finish`] with the region name read off `walk`, the walk of the chain the read showed,
    /// at the last region entry it showed: a walk to that entry, and none for a chain that carries
    /// no region.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile",
        feature = "codec-init-body",
        feature = "handshake-regions"
    ))]
    pub(crate) fn finish_over(
        self,
        mut walk: impl Iterator<Item = wz_codecs::ext_entry::ExtEntryView<'a>>,
    ) -> Result<
        (ExtAdmission, crate::inbound::ChainAnswers<'a>),
        crate::parse_error::InboundParseError,
    > {
        let region_at = self.region_at;
        let (admission, mut answers) = self.finish()?;
        if let Some(region) = region_at.and_then(|at| walk.nth(at)) {
            answers.note_region(&region);
        }
        Ok((admission, answers))
    }
}

/// The carrier the chain of a Declare's declaration is judged against, by the mark ([`site_mark`])
/// of the codec its generated read names it by. A declaration of a tag no arm of the Declare names
/// is read as a Final, so a codec not named here is one too.
#[cfg(all(
    feature = "codec-frame",
    feature = "storage-profile",
    feature = "codec-declare",
    feature = "rx-control",
    any(
        all(test, feature = "alloc"),
        feature = "session-unicast",
        wz_group_frames
    )
))]
fn declaration_at(mark: u32) -> ExtCarrier {
    use wz_codecs as codecs;
    use DeclarationKind as K;
    const NAMED: [(u32, DeclarationKind); 8] = [
        (
            site_mark(&codecs::undecl_subscriber::UNDECL_SUBSCRIBER_EXTENSIONS_SITE),
            K::UndeclSubscriber,
        ),
        (
            site_mark(&codecs::undecl_queryable::UNDECL_QUERYABLE_EXTENSIONS_SITE),
            K::UndeclQueryable,
        ),
        (
            site_mark(&codecs::undecl_token::UNDECL_TOKEN_EXTENSIONS_SITE),
            K::UndeclToken,
        ),
        (
            site_mark(&codecs::decl_subscriber::DECL_SUBSCRIBER_EXTENSIONS_SITE),
            K::Subscriber,
        ),
        (
            site_mark(&codecs::decl_queryable::DECL_QUERYABLE_EXTENSIONS_SITE),
            K::Queryable,
        ),
        (
            site_mark(&codecs::decl_token::DECL_TOKEN_EXTENSIONS_SITE),
            K::Token,
        ),
        (
            site_mark(&codecs::decl_kexpr::DECL_KEXPR_EXTENSIONS_SITE),
            K::KeyExpr,
        ),
        (
            site_mark(&codecs::undecl_kexpr::UNDECL_KEXPR_EXTENSIONS_SITE),
            K::UndeclKeyExpr,
        ),
    ];
    let named = NAMED.iter().find(|(codec, _)| *codec == mark);
    ExtCarrier::Declaration(named.map_or(K::Final, |(_, kind)| *kind))
}

/// The hook as the generated read shows it a chain's entries: each decoded, with the bytes it lies
/// in for as long as the frame, at the chain's site (the chain rule's constant). These impls are the
/// one place the hook names the codec runtime's trait.
#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "session-unicast"
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-response-final",
        feature = "rx-response",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "rx-control",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "codec-push",
        feature = "storage-profile",
        any(
            feature = "alloc",
            all(
                feature = "rx-push",
                any(test, feature = "session-unicast", feature = "session-multicast")
            )
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-response",
        feature = "rx-response",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-request",
        any(
            all(test, feature = "alloc"),
            feature = "session-unicast",
            wz_group_frames
        )
    ),
    all(
        feature = "scouting-active",
        feature = "alloc",
        feature = "codec-scout",
        feature = "codec-hello",
        target_has_atomic = "ptr"
    )
))]
impl<'a> sce_forge_runtime::codec::ChainHook<'a, wz_codecs::ext_entry::ExtEntryView<'a>>
    for ChainAdmission<'_, 'a>
{
    #[inline(always)]
    fn entry(
        &mut self,
        site: sce_forge_runtime::codec::ChainSite,
        entry: &wz_codecs::ext_entry::ExtEntryView<'a>,
        _bytes: &'a [u8],
    ) -> Result<(), sce_forge_runtime::codec::EntryRefused> {
        #[cfg(all(
            feature = "codec-frame",
            feature = "codec-declare",
            feature = "rx-control",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ))]
        if self.carrier == ExtCarrier::Network(NetworkEnvelope::Declare) {
            let mark = site_mark(&site);
            if mark != const { site_mark(&wz_codecs::declare::DECLARE_EXTENSIONS_SITE) } {
                self.show_declaration(mark, entry);
                return Ok(());
            }
        }
        let carrier = self.carrier_at(site);
        self.show(carrier, entry);
        Ok(())
    }
}

/// The hook shown a Query's chain, whose entries are the Query's own form of an extension.
#[cfg(all(
    feature = "codec-frame",
    feature = "storage-profile",
    feature = "codec-request",
    any(
        all(test, feature = "alloc"),
        feature = "session-unicast",
        wz_group_frames
    )
))]
impl<'a> sce_forge_runtime::codec::ChainHook<'a, wz_codecs::query_ext_entry::QueryExtEntryView<'a>>
    for ChainAdmission<'_, 'a>
{
    #[inline(always)]
    fn entry(
        &mut self,
        site: sce_forge_runtime::codec::ChainSite,
        entry: &wz_codecs::query_ext_entry::QueryExtEntryView<'a>,
        _bytes: &'a [u8],
    ) -> Result<(), sce_forge_runtime::codec::EntryRefused> {
        let carrier = self.carrier_at(site);
        self.show_query(carrier, entry);
        Ok(())
    }
}

/// The hook a transport message's read shows its chain to where no step waits on the chain's
/// verdict: a JOIN or a transport OAM whose extent alone is asked, and a group's JOIN, whose terms
/// the group's own rule judges. It is the crate's one chain hook, so every read of an
/// extension chain in the build is the generated walk of one hook type, of which the build links
/// one copy. The hook refuses no entry while the read runs, so the read refuses what a read with
/// no hook refuses; its verdict is not asked.
#[cfg(all(
    any(
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "session-unicast"
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-response-final",
            feature = "rx-response",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "rx-control",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "codec-push",
            feature = "storage-profile",
            any(
                feature = "alloc",
                all(
                    feature = "rx-push",
                    any(test, feature = "session-unicast", feature = "session-multicast")
                )
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-response",
            feature = "rx-response",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-request",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "scouting-active",
            feature = "alloc",
            feature = "codec-scout",
            feature = "codec-hello",
            target_has_atomic = "ptr"
        )
    ),
    any(
        feature = "codec-join",
        all(feature = "storage-profile", feature = "alloc")
    )
))]
pub(crate) fn transport_read_hook<'a>(rules: ChainRules, mid: u8) -> ChainAdmission<'a, 'a> {
    ChainAdmission::new(rules, ExtCarrier::Transport(mid))
}

/// The hook [`transport_read_hook`] makes: what a read of a JOIN takes when its caller holds none
/// (`crate::join_decode::join_at`).
#[cfg(all(
    any(
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "session-unicast"
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-response-final",
            feature = "rx-response",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "rx-control",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "codec-push",
            feature = "storage-profile",
            any(
                feature = "alloc",
                all(
                    feature = "rx-push",
                    any(test, feature = "session-unicast", feature = "session-multicast")
                )
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-response",
            feature = "rx-response",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-request",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "scouting-active",
            feature = "alloc",
            feature = "codec-scout",
            feature = "codec-hello",
            target_has_atomic = "ptr"
        )
    ),
    feature = "codec-join"
))]
pub(crate) type TransportReadHook<'a> = ChainAdmission<'a, 'a>;

/// Whether the slot profile keeps the chain of the message `carrier` names, and so refuses an
/// entry its keeping refuses: a handshake message's, whose read the step takes the chain of. A
/// JOIN or a transport OAM is read past and keeps nothing, and a network message's
/// chain is kept by its own read, so the keeping is neither asked of them nor paid for.
#[cfg(all(
    feature = "codec-frame",
    feature = "session-unicast",
    feature = "session-slot",
    any(
        feature = "codec-init-body",
        feature = "codec-open-body",
        feature = "codec-close",
        feature = "codec-keep-alive"
    )
))]
const fn keeps_chain(carrier: ExtCarrier) -> bool {
    use wz_codecs::wire_const::{T_MID_CLOSE, T_MID_INIT, T_MID_KEEP_ALIVE, T_MID_OPEN};
    matches!(
        carrier,
        ExtCarrier::Transport(T_MID_INIT | T_MID_OPEN | T_MID_CLOSE | T_MID_KEEP_ALIVE)
    )
}

/// `transport_read_hook` of a build that compiles no chain hook: the read with none.
#[cfg(all(
    not(any(
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "session-unicast"
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-response-final",
            feature = "rx-response",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "rx-control",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "codec-push",
            feature = "storage-profile",
            any(
                feature = "alloc",
                all(
                    feature = "rx-push",
                    any(test, feature = "session-unicast", feature = "session-multicast")
                )
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-response",
            feature = "rx-response",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-request",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "scouting-active",
            feature = "alloc",
            feature = "codec-scout",
            feature = "codec-hello",
            target_has_atomic = "ptr"
        )
    )),
    any(
        feature = "codec-join",
        all(feature = "storage-profile", feature = "alloc")
    )
))]
pub(crate) fn transport_read_hook(_rules: ChainRules, _mid: u8) {}

/// `TransportReadHook` of a build that compiles no chain hook: none.
#[cfg(all(
    not(any(
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "session-unicast"
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-response-final",
            feature = "rx-response",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "rx-control",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "codec-push",
            feature = "storage-profile",
            any(
                feature = "alloc",
                all(
                    feature = "rx-push",
                    any(test, feature = "session-unicast", feature = "session-multicast")
                )
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-response",
            feature = "rx-response",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "codec-frame",
            feature = "storage-profile",
            feature = "codec-request",
            any(
                all(test, feature = "alloc"),
                feature = "session-unicast",
                wz_group_frames
            )
        ),
        all(
            feature = "scouting-active",
            feature = "alloc",
            feature = "codec-scout",
            feature = "codec-hello",
            target_has_atomic = "ptr"
        )
    )),
    feature = "codec-join"
))]
pub(crate) type TransportReadHook<'a> = ();

/// What a set of rules adds to the reading of a chain zenoh-pico's reader also does, which this
/// module is. Each is asked where the fact it judges is read, of the set a reader's
/// [`ChainRules`] names: `ext_body_rules::BodyRules`, the rules of contract switch C33, which
/// refuse as well what zenoh 1.10.2 refuses of the same chains and the bytes a body's fields leave
/// over, compiled only with the session core's `ext-body-rules`; or `PicoReader`, which adds
/// nothing.
pub(crate) trait AddedRules {
    /// The identities an added rule may refuse an entry of where zenoh-pico's reader reads past
    /// it, one bit each ([`eid_bit`]): the screen ([`may_refuse`]) hands the rule no other entry.
    const SCREENED: u128;

    /// The refusal of the entry whose identity is `eid` by its header alone, before its `M` bit is
    /// asked.
    fn header(eid: u8) -> Option<ExtAdmission>;

    /// Whether `body` reads as the extension `eid` of the message `carrier` names, for an
    /// extension zenoh-pico's reader reads past unread and an added rule reads; `None` for any
    /// other.
    fn body(carrier: ExtCarrier, eid: u8, body: JudgedBody<'_>) -> Option<bool>;

    /// Whether the bytes a body gives a zid, read within its length, are an id.
    fn id(zid: &[u8]) -> bool;

    /// Whether the suffix of an undeclaration's wire expression, the rest of its body, is one.
    fn suffix(suffix: &[u8]) -> bool;

    /// Whether the schema of a Query's value, read within its length, is one.
    fn schema(schema: &[u8]) -> bool;

    /// Whether a body whose fields, read by `rule`, leave `left` bytes of it unread is read.
    fn rest(rule: BodyRule, left: usize) -> bool;
}

/// The rules of zenoh-pico's reader, which add nothing to this module's reading: the set of
/// [`ChainRules::PICO`].
enum PicoReader {}

impl AddedRules for PicoReader {
    const SCREENED: u128 = 0;

    /// An entry of the reserved encoding is read as one with no body
    /// (`vendor/zenoh-pico/src/protocol/codec/ext.c` @ `z_result_t _z_msg_ext_unknown_body_decode(_z_msg_ext_body_t *body, uint8_t enc, _z_zbuf_t *zbf) {`).
    fn header(_: u8) -> Option<ExtAdmission> {
        None
    }

    /// No reader of a network message has an arm for a timestamp stack, which is read past as an
    /// extension that is not mandatory (`vendor/zenoh-pico/src/protocol/codec/network.c` @ `z_result_t _z_push_decode_ext_cb(_z_msg_ext_t *extension, void *ctx) {`).
    fn body(_: ExtCarrier, _: u8, _: JudgedBody<'_>) -> Option<bool> {
        None
    }

    /// The bytes are copied as they are, none and zeros included
    /// (`vendor/zenoh-pico/src/protocol/codec/message.c` @ `_Z_RETURN_IF_ERR(_z_zbuf_read_exact(zbf, id->id, len));`).
    fn id(_: &[u8]) -> bool {
        true
    }

    /// The bytes are copied as they are
    /// (`vendor/zenoh-pico/src/protocol/codec/declarations.c` @ `_z_zbuf_read_bytes(zbf, (uint8_t *)_z_string_data(&ke->_suffix), 0, len);`).
    fn suffix(_: &[u8]) -> bool {
        true
    }

    /// A schema of any length the body holds is read
    /// (`vendor/zenoh-pico/src/protocol/codec.c` @ `_Z_RETURN_IF_ERR(_z_string_decode(&en->schema, zbf));`).
    fn schema(_: &[u8]) -> bool {
        true
    }

    /// Each body is read from a reader of its own, and what its fields leave is not read
    /// (`vendor/zenoh-pico/src/protocol/codec/network.c` @ `_z_zbuf_t zbf = _z_slice_as_zbuf(extension->_body._zbuf._val);`).
    fn rest(_: BodyRule, _: usize) -> bool {
        true
    }
}

/// How the reader of a declared extension reads its body, for the extensions whose reader can
/// refuse one, as zenoh-pico's reader of each also reads it. Every other declared extension is
/// read by a reader that cannot: a QoS, a node id, a budget, a timeout and a queryable's info take
/// any ZInt (`ext.into()`, `as u32`), an attachment any bytes (`reader.read_zbuf(h.len)`), and a
/// marker has no body. What zenoh's readers refuse of these bodies beyond that is [`AddedRules`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BodyRule {
    /// A `TimestampType` (`commons/zenoh-codec/src/network/mod.rs` @
    /// `let timestamp: uhlc::Timestamp = self.codec.read(&mut *reader)?;`): a ZInt time, a ZInt
    /// length of at most sixteen and that many bytes of an id, as zenoh-pico reads it
    /// (`vendor/zenoh-pico/src/protocol/codec/message.c` @ `if (len > sizeof(id->id)) {`). Whether
    /// the id is one is [`AddedRules::id`].
    Timestamp,
    /// A Request's `QueryTarget` (`commons/zenoh-codec/src/network/request.rs` @
    /// `_ => return Err(DidntRead),`): `0`, `1` or `2`, as zenoh-pico refuses any other
    /// (`vendor/zenoh-pico/src/protocol/codec/network.c` @ `if (msg->_ext_target > 2) {`).
    QueryTarget,
    /// An `EntityGlobalIdType`, a Response's responder (`commons/zenoh-codec/src/network/mod.rs`
    /// @ `RCodec<(ext::EntityGlobalIdType<{ ID }>, bool), &mut R>`): a flags byte whose high
    /// nibble is the zid's length less one, that many bytes of a zid, and a ZInt entity id
    /// ([`read_low_u32`]), as zenoh-pico reads it within the body
    /// (`vendor/zenoh-pico/src/protocol/codec/network.c` @ `_Z_RETURN_IF_ERR(_z_zbuf_read_exact(zbf, msg->_ext_responder._zid.id, zidlen));`).
    EntityGlobalId,
    /// An undeclaration's `WireExprType` (`commons/zenoh-codec/src/network/declare.rs` @
    /// `let mut zeader = ext.value.reader();`): a flags byte, a ZInt scope of at most 16 bits
    /// (`ExprLen`), and, when the flags say a suffix follows, the rest of the body, as zenoh-pico
    /// reads it (`vendor/zenoh-pico/src/protocol/codec/declarations.c` @ `_Z_RETURN_IF_ERR(_z_zint16_decode(&ke->_id, zbf));`).
    /// Whether the suffix is UTF-8 is [`AddedRules::suffix`].
    WireExpr,
    /// A `SourceInfoType` (`commons/zenoh-codec/src/zenoh/mod.rs` @
    /// `RCodec<(ext::SourceInfoType<{ ID }>, bool), &mut R>`): the entity id of
    /// [`Self::EntityGlobalId`] and a ZInt sequence number ([`read_low_u32`]), as zenoh-pico reads
    /// it within the body (`vendor/zenoh-pico/src/protocol/codec/message.c` @ `z_result_t _z_source_info_decode(_z_source_info_t *info, _z_zbuf_t *zbf) {`).
    SourceInfo,
    /// A Query's value read as bytes (`commons/zenoh-codec/src/zenoh/mod.rs` @
    /// `let Some(len) = header.len.checked_sub(start - end) else {`): an `Encoding` that fits the
    /// body, a ZInt id of at most 32 bits and, when its low bit says so, a schema of the length its
    /// ZInt gives, as zenoh-pico reads it (`vendor/zenoh-pico/src/protocol/codec.c` @ `_Z_RETURN_IF_ERR(_z_zint32_decode(&id, zbf));`).
    /// Whether the schema is one is [`AddedRules::schema`]. A Query's own entry reads its value as
    /// its fields by the codec, which refuses what this reader refuses; the rule judges a value
    /// held as a plain ZBuf.
    QueryValue,
}

/// The reader that reads the extension `eid` on the message `carrier` names, when that reader
/// can refuse a body ([`BodyRule`]). Every pair is a row of the naming table
/// ([`declared_identities`]); the test `every_body_rule_is_of_a_declared_extension` holds them
/// to it.
fn body_rule(carrier: ExtCarrier, eid: u8) -> Option<BodyRule> {
    use crate::ext_header::{body_eid, network_eid};
    use DeclarationKind as K;
    use NetworkEnvelope as N;
    use ZenohBody as Z;
    let rule = match (carrier, eid) {
        (ExtCarrier::Network(_), TIMESTAMP_EID) => BodyRule::Timestamp,
        (ExtCarrier::Network(N::Request), TARGET_EID) => BodyRule::QueryTarget,
        (ExtCarrier::Network(N::Response), network_eid::RESPONDER) => BodyRule::EntityGlobalId,
        (
            ExtCarrier::Declaration(K::UndeclSubscriber | K::UndeclQueryable | K::UndeclToken),
            WIRE_EXPR_EID,
        ) => BodyRule::WireExpr,
        (ExtCarrier::Zenoh(Z::Put | Z::Del | Z::Query | Z::Err), body_eid::SOURCE_INFO) => {
            BodyRule::SourceInfo
        }
        (ExtCarrier::Zenoh(Z::Query), body_eid::QUERY_VALUE) => BodyRule::QueryValue,
        _ => return None,
    };
    Some(rule)
}

/// `pub type Timestamp = zextzbuf!(0x2, false);` on every network message.
const TIMESTAMP_EID: u8 =
    crate::ext_header::ext_identity(0x2, false, crate::ext_header::EXT_ENC_ZBUF);
/// `pub type Target = zextz64!(0x4, true);` on a Request.
const TARGET_EID: u8 = crate::ext_header::ext_identity(0x4, true, crate::ext_header::EXT_ENC_Z64);
/// `pub type WireExprExt = zextzbuf!(0x0f, true);` on the three undeclarations that carry it.
const WIRE_EXPR_EID: u8 =
    crate::ext_header::ext_identity(0x0f, true, crate::ext_header::EXT_ENC_ZBUF);

/// Every identity [`body_rule`] names a reader for, whatever the carrier, one bit per identity:
/// the identities whose body a reader can refuse. The arms of `body_rule` and this set are held
/// together by the test `no_entry_the_screen_passes_is_refused`.
const BODY_RULED: u128 = eid_bit(TIMESTAMP_EID)
    | eid_bit(TARGET_EID)
    | eid_bit(crate::ext_header::network_eid::RESPONDER)
    | eid_bit(WIRE_EXPR_EID)
    | eid_bit(crate::ext_header::body_eid::SOURCE_INFO)
    | eid_bit(crate::ext_header::body_eid::QUERY_VALUE);

/// Every identity a rule of `rules` may refuse an entry of that is not mandatory: the body
/// rules' and the added rules'. What the screen ([`may_refuse`]) reads.
#[inline(always)]
const fn screened(rules: ChainRules) -> u128 {
    BODY_RULED | rules.added_screened()
}

/// The bit of an identity, which is seven bits wide, in a set of identities.
pub(crate) const fn eid_bit(eid: u8) -> u128 {
    1u128 << (eid & 0x7f)
}

/// Whether the reader `rule` names reads `body`. A body this build holds as something
/// other than the encoding the rule reads (no ZInt for a ZInt rule, no plain bytes for a ZBuf
/// one) is not this reader's to judge, and reads. The fields are read from the body and from
/// nothing else, so fields that run past it are refused; the bytes they leave over are
/// [`AddedRules::rest`]'s.
// Out of line: inlined in the rule, each identity's arm took a copy of the reader it names.
#[inline(never)]
fn body_reads(rules: ChainRules, rule: BodyRule, body: JudgedBody<'_>) -> bool {
    let bytes = match body {
        JudgedBody::Zint(target) => return rule != BodyRule::QueryTarget || target <= 2,
        JudgedBody::Unread => return true,
        JudgedBody::Plain(bytes) => bytes,
    };
    let mut cursor = sce_forge_runtime::codec::SceCursor::new(bytes);
    let read = match rule {
        BodyRule::Timestamp => read_timestamp(rules, &mut cursor),
        BodyRule::EntityGlobalId => read_entity_global_id(rules, &mut cursor),
        BodyRule::WireExpr => read_wire_expr(rules, &mut cursor),
        BodyRule::SourceInfo => {
            read_entity_global_id(rules, &mut cursor).and_then(|()| read_low_u32(&mut cursor))
        }
        BodyRule::QueryValue => read_encoding(rules, &mut cursor),
        BodyRule::QueryTarget => Some(()),
    };
    read.is_some() && rules.rest(rule, cursor.remaining())
}

/// One byte.
pub(crate) fn read_u8(cursor: &mut sce_forge_runtime::codec::SceCursor<'_>) -> Option<u8> {
    let byte = cursor.peek_u8().ok()?;
    cursor.advance(1).ok()?;
    Some(byte)
}

/// `len` bytes.
pub(crate) fn read_bytes<'a>(
    cursor: &mut sce_forge_runtime::codec::SceCursor<'a>,
    len: usize,
) -> Option<&'a [u8]> {
    let bytes = cursor.peek_slice(len).ok()?;
    cursor.advance(len).ok()?;
    Some(bytes)
}

/// A ZInt length, as upstream reads a `usize`.
pub(crate) fn read_len(cursor: &mut sce_forge_runtime::codec::SceCursor<'_>) -> Option<usize> {
    usize::try_from(cursor.read_vle_u64().ok()?).ok()
}

/// A ZInt upstream reads as a `u32` through plain `Zenoh080`, which reads the whole ZInt and keeps
/// its low 32 bits (`commons/zenoh-codec/src/core/zint.rs` @ `Ok(x as $uint)`): any ZInt of 64
/// bits is read, and one past 32 bits is not refused.
fn read_low_u32(cursor: &mut sce_forge_runtime::codec::SceCursor<'_>) -> Option<()> {
    cursor.read_vle_u64().ok().map(|_| ())
}

/// `len` bytes of a zid, asked of [`AddedRules::id`].
fn read_zid(
    rules: ChainRules,
    cursor: &mut sce_forge_runtime::codec::SceCursor<'_>,
    len: usize,
) -> Option<()> {
    rules.id(read_bytes(cursor, len)?).then_some(())
}

/// [`BodyRule::Timestamp`].
fn read_timestamp(
    rules: ChainRules,
    cursor: &mut sce_forge_runtime::codec::SceCursor<'_>,
) -> Option<()> {
    cursor.read_vle_u64().ok()?;
    let size = read_len(cursor)?;
    if size > crate::session_zid::ZID_MAX {
        return None;
    }
    read_zid(rules, cursor, size)
}

/// [`BodyRule::EntityGlobalId`].
fn read_entity_global_id(
    rules: ChainRules,
    cursor: &mut sce_forge_runtime::codec::SceCursor<'_>,
) -> Option<()> {
    let flags = read_u8(cursor)?;
    read_zid(rules, cursor, usize::from(flags >> 4).saturating_add(1))?;
    read_low_u32(cursor)
}

/// [`BodyRule::WireExpr`]: the suffix, when the flags say one follows, is asked of
/// [`AddedRules::suffix`].
fn read_wire_expr(
    rules: ChainRules,
    cursor: &mut sce_forge_runtime::codec::SceCursor<'_>,
) -> Option<()> {
    let flags = read_u8(cursor)?;
    cursor.read_vle_u16().ok()?;
    if flags & 0x01 == 0 {
        return Some(());
    }
    let rest = cursor.remaining();
    rules.suffix(read_bytes(cursor, rest)?).then_some(())
}

/// [`BodyRule::QueryValue`]: the encoding, its schema asked of [`AddedRules::schema`]; the payload
/// is the rest of the body.
fn read_encoding(
    rules: ChainRules,
    cursor: &mut sce_forge_runtime::codec::SceCursor<'_>,
) -> Option<()> {
    let id = cursor.read_vle_u32().ok()?;
    if id & 0x01 == 0 {
        return Some(());
    }
    let len = read_len(cursor)?;
    rules.schema(read_bytes(cursor, len)?).then_some(())
}

/// Entries of a chain built from their parts, and the checks the tests of this module and of
/// `ext_body_rules` share.
#[cfg(test)]
pub(crate) mod test_entries {
    use super::*;

    /// An entry as a reader of a chain sees it, made of its header and the body this build holds:
    /// the rule asks nothing else, so the tests need no storage profile to build one.
    pub(crate) struct Entry {
        pub(crate) header: u8,
        zint: Option<u64>,
        zbuf: Option<&'static [u8]>,
    }

    impl crate::ext_view::ExtEntryView for Entry {
        fn header(&self) -> u8 {
            self.header
        }

        fn ext_id(&self) -> u8 {
            self.header & 0x0F
        }

        fn enc(&self) -> u8 {
            (self.header >> 5) & 0x03
        }

        fn plain_zbuf(&self) -> Option<&[u8]> {
            self.zbuf
        }

        fn zint(&self) -> Option<u64> {
            self.zint
        }
    }

    pub(crate) fn zbuf(header: u8, body: &'static [u8]) -> Entry {
        Entry {
            header,
            zint: None,
            zbuf: Some(body),
        }
    }

    pub(crate) fn zint(header: u8, value: u64) -> Entry {
        Entry {
            header,
            zint: Some(value),
            zbuf: None,
        }
    }

    pub(crate) fn unit(header: u8) -> Entry {
        Entry {
            header,
            zint: None,
            zbuf: None,
        }
    }

    /// The carriers a network message or a zenoh body names, each with a chain of its own.
    pub(crate) fn network_carriers() -> [ExtCarrier; 21] {
        use DeclarationKind as K;
        use NetworkEnvelope as N;
        use ZenohBody as Z;
        [
            ExtCarrier::Network(N::Push),
            ExtCarrier::Network(N::Request),
            ExtCarrier::Network(N::Response),
            ExtCarrier::Network(N::ResponseFinal),
            ExtCarrier::Network(N::Interest),
            ExtCarrier::Network(N::Declare),
            ExtCarrier::Network(N::Oam),
            ExtCarrier::Declaration(K::KeyExpr),
            ExtCarrier::Declaration(K::UndeclKeyExpr),
            ExtCarrier::Declaration(K::Subscriber),
            ExtCarrier::Declaration(K::UndeclSubscriber),
            ExtCarrier::Declaration(K::Queryable),
            ExtCarrier::Declaration(K::UndeclQueryable),
            ExtCarrier::Declaration(K::Token),
            ExtCarrier::Declaration(K::UndeclToken),
            ExtCarrier::Declaration(K::Final),
            ExtCarrier::Zenoh(Z::Put),
            ExtCarrier::Zenoh(Z::Del),
            ExtCarrier::Zenoh(Z::Query),
            ExtCarrier::Zenoh(Z::Reply),
            ExtCarrier::Zenoh(Z::Err),
        ]
    }

    /// For each carrier in `carriers`, the extension `header` is read with the body its fields fill
    /// exactly and refused with a body one byte `shorter` than its fields. A body one byte
    /// `longer` is refused by the rule of the bytes left over, which a build has with
    /// `ext-body-rules` alone, and read without it, as zenoh-pico reads it.
    #[track_caller]
    pub(crate) fn assert_the_length_is_the_extent(
        carriers: &[ExtCarrier],
        header: u8,
        exact: &'static [u8],
        shorter: &'static [u8],
        longer: &'static [u8],
    ) {
        assert_eq!(
            shorter.len() + 1,
            exact.len(),
            "{header:#04x}: one byte short"
        );
        assert_eq!(
            longer.len(),
            exact.len() + 1,
            "{header:#04x}: one byte over"
        );
        let refused = ExtAdmission::MalformedExt {
            eid: ext_eid(header),
        };
        let left_over = if cfg!(feature = "ext-body-rules") {
            refused
        } else {
            ExtAdmission::Admissible
        };
        for &carrier in carriers {
            assert_eq!(
                judge_ext_entries(ChainRules::BUILD, carrier, [zbuf(header, exact)]),
                ExtAdmission::Admissible,
                "{carrier:?}: {header:#04x}: the body its fields fill"
            );
            assert_eq!(
                judge_ext_entries(ChainRules::BUILD, carrier, [zbuf(header, shorter)]),
                refused,
                "{carrier:?}: {header:#04x}: fields past the length"
            );
            assert_eq!(
                judge_ext_entries(ChainRules::BUILD, carrier, [zbuf(header, longer)]),
                left_over,
                "{carrier:?}: {header:#04x}: a byte the fields leave over"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_entries::{
        assert_the_length_is_the_extent, network_carriers, unit, zbuf, zint, Entry,
    };
    use super::*;
    use crate::ext_header::EXT_ENC_MASK;

    /// The slot profile's keeping of a chain entry is asked of the chain of a handshake message,
    /// whose read the step takes, and of no other: a JOIN or an OAM read past keeps nothing, so its
    /// read costs the heap nothing. Turned red by a `keeps_chain` that answers `true` for every
    /// transport message.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "session-slot",
        any(
            feature = "codec-init-body",
            feature = "codec-open-body",
            feature = "codec-close",
            feature = "codec-keep-alive"
        )
    ))]
    #[test]
    fn the_slot_keeping_is_asked_of_a_handshake_messages_chain_alone() {
        for mid in [
            wire_const::T_MID_INIT,
            wire_const::T_MID_OPEN,
            wire_const::T_MID_CLOSE,
            wire_const::T_MID_KEEP_ALIVE,
        ] {
            assert!(keeps_chain(ExtCarrier::Transport(mid)), "mid {mid:#x}");
        }
        for mid in [wire_const::T_MID_OAM, wire_const::T_MID_JOIN] {
            assert!(
                !keeps_chain(ExtCarrier::Transport(mid)),
                "a message read past keeps nothing: mid {mid:#x}"
            );
        }
        assert!(!keeps_chain(ExtCarrier::Network(NetworkEnvelope::Push)));
    }

    /// The crate's chain hook gives a final's chain the verdict the rule gives the chain's own walk: an entry no rule refuses read past, the first offender kept over a later
    /// one, and a chain against a space this build cannot name unjudged where a message with no
    /// chain is admissible.
    #[cfg(all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-response-final",
        feature = "rx-response",
        any(feature = "alloc", feature = "session-unicast", wz_group_frames)
    ))]
    #[test]
    fn the_chain_hook_gives_a_final_the_verdict_the_rule_gives_its_own_walk() {
        use wz_codecs::response_final::ResponseFinalView;
        let named = ExtCarrier::Network(NetworkEnvelope::ResponseFinal);
        let unnamed = ExtCarrier::Transport(0x1F);
        let mid = wire_const::N_MID_RESPONSE_FINAL;
        let z = wire_const::FLAG_N_Z;
        // Request id 4; 0x0F is id 0xF unit, 0x1F the same with M, 0x9E id 0xE with M and Z.
        let cases: [(&[u8], ExtCarrier, ExtAdmission); 6] = [
            (&[mid, 4], named, ExtAdmission::Admissible),
            (&[mid | z, 4, 0x0F], named, ExtAdmission::Admissible),
            (
                &[mid | z, 4, 0x1F],
                named,
                ExtAdmission::UnknownMandatory { eid: 0x1F },
            ),
            (
                &[mid | z, 4, 0x9E, 0x1F],
                named,
                ExtAdmission::UnknownMandatory { eid: 0x1E },
            ),
            (&[mid, 4], unnamed, ExtAdmission::Admissible),
            (&[mid | z, 4, 0x0F], unnamed, ExtAdmission::Unjudged),
        ];
        for (wire, carrier, expected) in cases {
            let mut cursor = sce_forge_runtime::codec::SceCursor::new(wire);
            let mut view = ResponseFinalView::default();
            let mut hook = ChainAdmission::new(ChainRules::BUILD, carrier);
            ResponseFinalView::decode_with(&mut cursor, &mut view, &mut hook)
                .expect("the final reads");
            assert_eq!(cursor.remaining(), 0, "{wire:02x?}: read whole");
            assert_eq!(view.request_id, 4, "{wire:02x?}");
            assert_eq!(hook.verdict(), expected, "{wire:02x?}");
            let walked = view
                .extensions
                .as_option()
                .map(|chain| crate::ext_view::walked(Some(chain)));
            assert_eq!(
                hook.verdict(),
                judge_entries(ChainRules::BUILD, carrier, walked),
                "{wire:02x?}: as the rule judges the chain's own walk"
            );
        }
    }

    /// An Oam's chain is judged by the same hook against the Oam's space: what its read hands the
    /// walk, the id read and the chain's verdict the rule's over the chain's own walk, the first
    /// offender reported over a later entry. Turned red if the hook stops asking the rule
    /// (`self.judge(carrier, header, judged)` in `ChainAdmission::judge_shown`): the third and
    /// fourth chains would read as admissible.
    #[cfg(all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "rx-control",
        any(feature = "alloc", feature = "session-unicast", wz_group_frames)
    ))]
    #[test]
    fn the_chain_hook_judges_an_oams_chain_against_the_oams_space() {
        use wz_codecs::oam::OamView;
        let carrier = ExtCarrier::Network(NetworkEnvelope::Oam);
        let mid = wire_const::N_MID_OAM;
        let z = wire_const::FLAG_N_Z;
        // Id 6, a unit body; 0x0E is id 0xE unit, 0x1E the same with M, 0x9E with M and Z.
        let cases: [(&[u8], ExtAdmission); 4] = [
            (&[mid, 6], ExtAdmission::Admissible),
            (&[mid | z, 6, 0x0E], ExtAdmission::Admissible),
            (
                &[mid | z, 6, 0x1E],
                ExtAdmission::UnknownMandatory { eid: 0x1E },
            ),
            (
                &[mid | z, 6, 0x9E, 0x0E],
                ExtAdmission::UnknownMandatory { eid: 0x1E },
            ),
        ];
        for (wire, expected) in cases {
            let mut cursor = sce_forge_runtime::codec::SceCursor::new(wire);
            let mut view = OamView::default();
            let mut hook = ChainAdmission::new(ChainRules::BUILD, carrier);
            OamView::decode_with(&mut cursor, &mut view, &mut hook).expect("the oam reads");
            assert_eq!(cursor.remaining(), 0, "{wire:02x?}: read whole");
            assert_eq!(view.id, 6, "{wire:02x?}");
            assert_eq!(hook.verdict(), expected, "{wire:02x?}");
            let walked = view
                .extensions
                .as_option()
                .map(|chain| crate::ext_view::walked(Some(chain)));
            assert_eq!(
                hook.verdict(),
                judge_entries(ChainRules::BUILD, carrier, walked),
                "{wire:02x?}: as the rule judges the chain's own walk"
            );
        }
    }

    /// The hook's verdict on a chain whose every entry the rule read past is the one the message's
    /// own space gives, fixed when the hook is made: admissible for a message this build names,
    /// unjudged for one it cannot, and a message with no chain admissible either way. A body's
    /// chain of a named message ends admissible, and the entries of either chain are judged by
    /// the one body every read shows its entries to (`ChainAdmission::note`). Turned red by an
    /// `end` taken from anything but `judge_end` of the hook's own carrier in
    /// `ChainAdmission::new`, or by a `note` that stops asking the rule.
    #[cfg(all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "rx-control",
        any(feature = "alloc", feature = "session-unicast", wz_group_frames)
    ))]
    #[test]
    fn the_hook_ends_a_chain_read_past_as_its_messages_space_does() {
        let push = ExtCarrier::Network(NetworkEnvelope::Push);
        let put = ExtCarrier::Zenoh(ZenohBody::Put);
        // 0x0F is id 0xF, a unit no rule refuses; 0x1F the same with M.
        let (past, mandatory) = (unit(0x0F), unit(0x1F));
        for (carrier, ended) in [
            (push, ExtAdmission::Admissible),
            (ExtCarrier::Transport(0x1F), ExtAdmission::Unjudged),
        ] {
            let mut hook = ChainAdmission::new(ChainRules::BUILD, carrier);
            assert_eq!(
                hook.verdict(),
                ExtAdmission::Admissible,
                "{carrier:?}: no chain"
            );
            assert_eq!(
                hook.note(Some(carrier), past.header, false, JudgedEntry::of(&past)),
                None
            );
            hook.shown += 1;
            assert_eq!(hook.verdict(), ended, "{carrier:?}: an entry read past");
        }
        let mut hook = ChainAdmission::new(ChainRules::BUILD, push);
        hook.note(Some(push), past.header, false, JudgedEntry::of(&past));
        hook.shown += 1;
        hook.note(Some(put), past.header, false, JudgedEntry::of(&past));
        hook.shown += 1;
        assert_eq!(
            hook.verdict(),
            ExtAdmission::Admissible,
            "a body's chain read past"
        );
        hook.note(
            Some(put),
            mandatory.header,
            false,
            JudgedEntry::of(&mandatory),
        );
        hook.shown += 1;
        assert_eq!(
            hook.verdict(),
            ExtAdmission::UnknownMandatory { eid: 0x1F },
            "the body's chain judged against the Put's space"
        );
    }

    /// The Put's shared-memory marker is the entry the Put's codec names by its key, whatever its
    /// `Z` bit, and the hook takes the first such entry of a Put's chain as the marker, judged by
    /// the marker's own header; one on another chain, or a second one, is an entry like any other.
    /// Turned red by a `names_put_marker` that reads anything but the codec's key, or a
    /// `put_marker` that answers for a chain that is not a Put's or for a second marker.
    #[cfg(all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "rx-control",
        any(feature = "alloc", feature = "session-unicast", wz_group_frames)
    ))]
    #[test]
    fn the_put_marker_is_the_entry_the_puts_codec_names() {
        let read = |wire: &'static [u8]| {
            let mut cursor = sce_forge_runtime::codec::SceCursor::new(wire);
            wz_codecs::ext_entry::ExtEntryView::decode(&mut cursor).expect("an entry reads")
        };
        let cases: [(&'static [u8], bool); 4] = [
            (&[0x12], true),
            (&[0x92], true),
            (&[0x13], false),
            (&[0x02], false),
        ];
        for (wire, named) in cases {
            assert_eq!(
                ChainAdmission::names_put_marker(&read(wire)),
                named,
                "{wire:02x?}"
            );
        }
        let marker = wz_codecs::msg_put::MsgPutExtensionsHas0x12Key::named().header;
        let push = ExtCarrier::Network(NetworkEnvelope::Push);
        let put = ExtCarrier::Zenoh(ZenohBody::Put);
        let entry = unit(0x12);
        let mut hook = ChainAdmission::new(ChainRules::BUILD, push);
        assert_eq!(
            hook.note(Some(push), entry.header, true, JudgedEntry::of(&entry)),
            None,
            "not a Put's chain"
        );
        assert_eq!(
            hook.note(Some(put), entry.header, true, JudgedEntry::of(&entry)),
            Some(marker),
            "the Put's first marker"
        );
        assert_eq!(
            hook.note(Some(put), entry.header, true, JudgedEntry::of(&entry)),
            None,
            "a second marker"
        );
    }

    /// Every codec of the wire documents with an extension chain has a mark of its own, so a hook
    /// told one by its mark is never shown another's chain as that one's. Turned red by a mark of
    /// the name's length and last letter alone (`query` and `reply`).
    #[cfg(all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-declare",
        feature = "rx-control",
        any(feature = "alloc", feature = "session-unicast", wz_group_frames)
    ))]
    #[test]
    fn no_two_codecs_with_a_chain_share_a_mark() {
        let codecs = [
            "reply",
            "transport_close",
            "ext_envelope",
            "transport_keep_alive",
            "response_final",
            "msg_del",
            "transport_join",
            "scouting_scout",
            "request",
            "transport_open",
            "oam",
            "undecl_kexpr",
            "transport_fragment_header",
            "interest",
            "msg_put",
            "decl_token",
            "query",
            "response",
            "decl_kexpr",
            "err",
            "scouting_hello",
            "push",
            "transport_init",
            "undecl_subscriber",
            "decl_final",
            "undecl_token",
            "declare",
            "transport_oam",
            "decl_queryable",
            "decl_subscriber",
            "undecl_queryable",
            "transport_frame_header",
        ];
        let mark = |codec| {
            site_mark(&sce_forge_runtime::codec::ChainSite {
                codec,
                field: "extensions",
            })
        };
        for (at, one) in codecs.iter().enumerate() {
            for other in &codecs[at + 1..] {
                assert_ne!(mark(one), mark(other), "{one} and {other}");
            }
        }
    }

    /// Every chain the hook judges against a carrier other than its message's is a zenoh body's
    /// or a declaration's, and each of their spaces is named, so such a chain whose every entry
    /// is read past ends admissible: what `ChainAdmission::new` fixing the end verdict from the
    /// message alone relies on. Turned red by a body or a declaration `space` cannot name.
    #[test]
    fn every_chain_inside_a_message_ends_admissible() {
        use DeclarationKind as K;
        use ZenohBody as Z;
        for body in [Z::Put, Z::Del, Z::Query, Z::Reply, Z::Err] {
            assert_eq!(
                judge_end(ExtCarrier::Zenoh(body)),
                ExtAdmission::Admissible,
                "{body:?}"
            );
        }
        for kind in [
            K::KeyExpr,
            K::UndeclKeyExpr,
            K::Subscriber,
            K::UndeclSubscriber,
            K::Queryable,
            K::UndeclQueryable,
            K::Token,
            K::UndeclToken,
            K::Final,
        ] {
            assert_eq!(
                judge_end(ExtCarrier::Declaration(kind)),
                ExtAdmission::Admissible,
                "{kind:?}"
            );
        }
    }

    /// A Declare's two chains through the hook: its own judged as the read shows it against the
    /// Declare's space, then its declaration's against the space of the declaration the site names
    /// (`ChainAdmission::show_declaration`), as the rule judges each chain's own walk. An unknown
    /// mandatory extension in both is reported for the Declare's own chain first; the keyexpr
    /// extension (`0x5F`) is admitted on an UndeclSubscriber, whose space names it, though not an
    /// unknown mandatory one after it, and is refused on a DeclSubscriber, whose space does not.
    /// Turned red by a hook that judges the declaration's entries against the Declare's space (a
    /// site not looked at), or one that leaves them unjudged.
    #[cfg(all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-declare",
        feature = "rx-control",
        any(feature = "alloc", feature = "session-unicast", wz_group_frames)
    ))]
    #[test]
    fn the_chain_hook_judges_a_declares_two_chains_each_against_its_own_space() {
        use wz_codecs::declare::{DeclareView, DeclareViewVariant as B};
        let mid = wire_const::N_MID_DECLARE;
        let z = wire_const::FLAG_N_Z;
        // DeclSubscriber 0x02 and UndeclSubscriber 0x03, each with Z (0x80) when a chain follows;
        // the keyexpr extension's body is a literal `a` (inner header, id 0, suffix).
        let keyexpr_ext: [u8; 5] = [0x5F, 0x03, 0x01, 0x00, 0x61];
        let envelope_and_body = [mid | z, 0x1E, 0x82, 0x07, 0x00, 0x1D];
        let undeclared = [&[mid, 0x83, 0x07][..], &keyexpr_ext[..]].concat();
        let declared = [&[mid, 0x82, 0x07, 0x00][..], &keyexpr_ext[..]].concat();
        let continued = [
            &[mid, 0x83, 0x07, keyexpr_ext[0] | z][..],
            &keyexpr_ext[1..],
            &[0x1D],
        ]
        .concat();
        let cases: [(&[u8], bool); 4] = [
            (&envelope_and_body, false),
            (&undeclared, true),
            (&continued, false),
            (&declared, false),
        ];
        for (wire, admitted) in cases {
            let mut cursor = sce_forge_runtime::codec::SceCursor::new(wire);
            let mut view = DeclareView::default();
            let mut hook = ChainAdmission::new(
                ChainRules::BUILD,
                ExtCarrier::Network(NetworkEnvelope::Declare),
            );
            DeclareView::decode_with(&mut cursor, &mut view, &mut hook).expect("the declare reads");
            assert_eq!(cursor.remaining(), 0, "{wire:02x?}: read whole");
            let (kind, chain) = match &view.body {
                B::CodecZenohDeclSubscriber(d) => {
                    (DeclarationKind::Subscriber, d.extensions.as_option())
                }
                B::CodecZenohUndeclSubscriber(u) => {
                    (DeclarationKind::UndeclSubscriber, u.extensions.as_option())
                }
                other => panic!("{wire:02x?}: an unexpected declaration {other:?}"),
            };
            let verdict = hook.verdict();
            assert_eq!(
                verdict == ExtAdmission::Admissible,
                admitted,
                "{wire:02x?}: {verdict:?}"
            );
            let by_rule = then_judge(
                judge_entries(
                    ChainRules::BUILD,
                    ExtCarrier::Network(NetworkEnvelope::Declare),
                    view.extensions
                        .as_option()
                        .map(|own| crate::ext_view::walked(Some(own))),
                ),
                || {
                    judge_entries(
                        ChainRules::BUILD,
                        ExtCarrier::Declaration(kind),
                        chain.map(|chain| crate::ext_view::walked(Some(chain))),
                    )
                },
            );
            assert_eq!(
                verdict, by_rule,
                "{wire:02x?}: as the rule judges each chain's walk"
            );
        }
        // The Declare's own chain is reported before its declaration's.
        let mut cursor = sce_forge_runtime::codec::SceCursor::new(&envelope_and_body);
        let mut view = DeclareView::default();
        let mut hook = ChainAdmission::new(
            ChainRules::BUILD,
            ExtCarrier::Network(NetworkEnvelope::Declare),
        );
        DeclareView::decode_with(&mut cursor, &mut view, &mut hook).expect("the declare reads");
        assert_eq!(hook.verdict(), ExtAdmission::UnknownMandatory { eid: 0x1E });
    }

    /// The generated read of a Declare names the chain of each declaration it carries by that
    /// declaration's codec, so the hook judges the chain against that declaration's own space; a
    /// tag no arm names is read, and judged, as a Final. The keyexpr extension in each chain is one
    /// the screen does not pass, and one an undeclaration of an entity alone reads. Turned red by a
    /// codec `declaration_at` names as another declaration, or not at all.
    #[cfg(all(
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "codec-declare",
        feature = "rx-control",
        any(feature = "alloc", feature = "session-unicast", wz_group_frames)
    ))]
    #[test]
    fn the_chain_of_each_declaration_is_judged_as_that_declarations() {
        use DeclarationKind as K;
        let sites = [
            (
                wz_codecs::decl_kexpr::DECL_KEXPR_EXTENSIONS_SITE,
                K::KeyExpr,
            ),
            (
                wz_codecs::undecl_kexpr::UNDECL_KEXPR_EXTENSIONS_SITE,
                K::UndeclKeyExpr,
            ),
            (
                wz_codecs::decl_subscriber::DECL_SUBSCRIBER_EXTENSIONS_SITE,
                K::Subscriber,
            ),
            (
                wz_codecs::undecl_subscriber::UNDECL_SUBSCRIBER_EXTENSIONS_SITE,
                K::UndeclSubscriber,
            ),
            (
                wz_codecs::decl_queryable::DECL_QUERYABLE_EXTENSIONS_SITE,
                K::Queryable,
            ),
            (
                wz_codecs::undecl_queryable::UNDECL_QUERYABLE_EXTENSIONS_SITE,
                K::UndeclQueryable,
            ),
            (wz_codecs::decl_token::DECL_TOKEN_EXTENSIONS_SITE, K::Token),
            (
                wz_codecs::undecl_token::UNDECL_TOKEN_EXTENSIONS_SITE,
                K::UndeclToken,
            ),
            (wz_codecs::decl_final::DECL_FINAL_EXTENSIONS_SITE, K::Final),
        ];
        for (site, kind) in sites {
            assert_eq!(
                declaration_at(site_mark(&site)),
                ExtCarrier::Declaration(kind)
            );
        }
        let keyexpr_ext: [u8; 5] = [0x5F, 0x03, 0x01, 0x00, 0x61];
        let entry = wz_codecs::ext_entry::ExtEntryView::decode(
            &mut sce_forge_runtime::codec::SceCursor::new(&keyexpr_ext),
        )
        .expect("the extension reads");
        // Each declaration with its Z bit: a declared one's id and key expression, an undeclared
        // one's id.
        let cases: [(&[u8], K, bool); 10] = [
            (&[0x80, 0x07, 0x00], K::KeyExpr, false),
            (&[0x81, 0x07], K::UndeclKeyExpr, false),
            (&[0x82, 0x07, 0x00], K::Subscriber, false),
            (&[0x83, 0x07], K::UndeclSubscriber, true),
            (&[0x84, 0x07, 0x00], K::Queryable, false),
            (&[0x85, 0x07], K::UndeclQueryable, true),
            (&[0x86, 0x07, 0x00], K::Token, false),
            (&[0x87, 0x07], K::UndeclToken, true),
            (&[0x9A], K::Final, false),
            (&[0x9B], K::Final, false),
        ];
        for (declaration, kind, admitted) in cases {
            // The verdict on the declaration with `ext` behind it.
            let judged = |ext: &[u8]| {
                let wire = [&[wire_const::N_MID_DECLARE][..], declaration, ext].concat();
                let mut cursor = sce_forge_runtime::codec::SceCursor::new(&wire);
                let mut view = wz_codecs::declare::DeclareView::default();
                let mut hook = ChainAdmission::new(
                    ChainRules::BUILD,
                    ExtCarrier::Network(NetworkEnvelope::Declare),
                );
                wz_codecs::declare::DeclareView::decode_with(&mut cursor, &mut view, &mut hook)
                    .expect("the declare reads");
                assert_eq!(cursor.remaining(), 0, "{kind:?}: read whole");
                hook.verdict()
            };
            // An extension no declaration reads is refused in any declaration's chain.
            assert_eq!(
                judged(&[0x1D]),
                ExtAdmission::UnknownMandatory { eid: 0x1D },
                "{kind:?}"
            );
            let verdict = judged(&keyexpr_ext);
            assert_eq!(verdict == ExtAdmission::Admissible, admitted, "{kind:?}");
            assert_eq!(
                verdict,
                judge_one(ChainRules::BUILD, ExtCarrier::Declaration(kind), &entry)
                    .unwrap_or(ExtAdmission::Admissible),
                "{kind:?}: as the rule judges the entry"
            );
        }
    }

    /// One build judges a chain by whichever set of rules its reader is handed: zenoh-pico's reads
    /// past an entry of the reserved encoding that is not mandatory, and its screen passes it,
    /// where C33's refuses it; a reader with no session takes the build's set. Turned red by a
    /// judge or a screen that reads its rules off the build and not off `ChainRules`, or by a
    /// `ChainRules::BUILD` that is not the build's switch.
    #[cfg(feature = "ext-body-rules")]
    #[test]
    fn a_chain_is_judged_by_the_rules_its_reader_is_handed() {
        assert!(ChainRules::BUILD.adds_body_rules());
        let push = ExtCarrier::Network(NetworkEnvelope::Push);
        assert!(!screens_in(ChainRules::PICO, 0x6F));
        assert!(screens_in(ChainRules::BODY, 0x6F));
        assert_eq!(
            judge_ext_chain(ChainRules::PICO, push, [0x6F]),
            ExtAdmission::Admissible
        );
        assert_eq!(
            judge_ext_chain(ChainRules::BODY, push, [0x6F]),
            ExtAdmission::ReservedEncoding { eid: 0x6F }
        );
        assert_eq!(
            judge_ext_entries(ChainRules::PICO, push, [test_entries::zbuf(0x6F, &[])]),
            ExtAdmission::Admissible
        );
        assert_eq!(
            judge_ext_entries(ChainRules::BODY, push, [test_entries::zbuf(0x6F, &[])]),
            ExtAdmission::ReservedEncoding { eid: 0x6F }
        );
    }

    /// A session reads its chains by C33's rules only where its `ext-body-rules` policy is on, and
    /// by zenoh-pico's by default and wherever the build's domain holds no `on`. Turned red by
    /// `ChainRules::under` reading the build and not the policy.
    #[test]
    fn a_session_reads_its_chains_by_the_rules_its_policy_states() {
        use crate::policy::{ExtBodyRules, SessionPolicy};
        let defaults = SessionPolicy::defaults();
        assert_eq!(
            ChainRules::under(&defaults).adds_body_rules(),
            cfg!(feature = "ext-body-rules") && defaults.ext_body_rules()
        );
        for value in [ExtBodyRules::Off, ExtBodyRules::On] {
            let mut policy = SessionPolicy::defaults();
            if policy.select_ext_body_rules(value).is_err() {
                continue;
            }
            let on = value == ExtBodyRules::On;
            assert_eq!(
                ChainRules::under(&policy).adds_body_rules(),
                on && cfg!(feature = "ext-body-rules"),
                "{value:?}"
            );
        }
    }

    /// A build without the session core's `ext-body-rules` has zenoh-pico's rules alone, held in
    /// no byte, and its readers take them: the rules take no byte beyond what a Reply's rule holds,
    /// none where the build's domain of `reply-ext-chain` is one value. Turned red by a
    /// `ChainRules` that carries a value such a build cannot judge by.
    #[cfg(not(feature = "ext-body-rules"))]
    #[test]
    fn a_build_without_the_switch_has_one_set_of_rules_of_no_size() {
        assert!(!ChainRules::BUILD.adds_body_rules());
        assert_eq!(
            core::mem::size_of::<ChainRules>(),
            core::mem::size_of::<Bound<ReplyExtChain, { ReplyExtChain::HELD }>>()
        );
    }

    /// The rule's whole job, on the message space that has NO mandatory
    /// extension at all: a `KEEP_ALIVE` whose chain carries one must be
    /// refused, and the same chain without the `M` bit must not be.
    ///
    /// The negative arm is the discriminating one — a predicate that answered
    /// `UnknownMandatory` for every unrecognised extension would pass the
    /// first assertion while refusing the non-mandatory chains zenoh and pico
    /// both skip, and this workspace's own `ext_qos` / `ext_tstamp` emits ride
    /// exactly those.
    #[test]
    fn a_mandatory_unknown_extension_is_refused_and_a_non_mandatory_one_is_not() {
        // id 0x4, UNIT encoding, M set, chain terminator.
        assert_eq!(
            judge_ext_chain(
                ChainRules::BUILD,
                ExtCarrier::Transport(wire_const::T_MID_KEEP_ALIVE),
                [0x14]
            ),
            ExtAdmission::UnknownMandatory { eid: 0x14 }
        );
        // The same extension without the mandatory marker.
        assert_eq!(
            judge_ext_chain(
                ChainRules::BUILD,
                ExtCarrier::Transport(wire_const::T_MID_KEEP_ALIVE),
                [0x04]
            ),
            ExtAdmission::Admissible
        );
    }

    /// The two values of the scouting rule apart: an unknown mandatory entry of a scouting chain
    /// is read past under `ReadPast` and refuses the message under `Refuse`; a chain whose
    /// entries are not mandatory is taken under both, and a refusal that is not of an unknown
    /// entry (the reserved encoding) refuses under both. Turned red by a rule that reads past
    /// every refusal, or one that refuses an admissible chain.
    #[test]
    fn the_scouting_rule_reads_past_or_refuses_an_unknown_mandatory_entry() {
        // id 0x5, UNIT encoding, M set, chain terminator.
        let unknown = judge_ext_chain(
            ChainRules::BUILD,
            ExtCarrier::Scouting(wire_const::S_MID_HELLO),
            [0x15],
        );
        assert_eq!(unknown, ExtAdmission::UnknownMandatory { eid: 0x15 });
        assert!(!ScoutingExtRule::ReadPast.refuses(unknown));
        assert!(ScoutingExtRule::Refuse.refuses(unknown));
        let plain = judge_ext_chain(
            ChainRules::BUILD,
            ExtCarrier::Scouting(wire_const::S_MID_SCOUT),
            [0x05],
        );
        assert_eq!(plain, ExtAdmission::Admissible);
        for rule in [ScoutingExtRule::ReadPast, ScoutingExtRule::Refuse] {
            assert!(!rule.refuses(plain), "{rule:?} refused an admissible chain");
            assert!(
                rule.refuses(ExtAdmission::ReservedEncoding { eid: 0x65 }),
                "{rule:?} read past the reserved encoding"
            );
        }
    }

    /// The build's scouting rule is its preset's: `ReadPast` exactly when the session core is
    /// built with `scouting-ext-read-past`. Turned red by `ScoutingExtRule::BUILD` read off
    /// anything else.
    #[test]
    fn the_build_takes_its_scouting_rule_from_its_preset() {
        assert_eq!(
            ScoutingExtRule::BUILD == ScoutingExtRule::ReadPast,
            cfg!(feature = "scouting-ext-read-past")
        );
    }

    /// A session reads its scouting chains past an unknown mandatory entry only under its
    /// `scouting-ext-read-past` policy: off, as by default, it refuses the message as zenoh-pico
    /// does; on, which only a build carrying the capability admits, it reads past. Turned red by a
    /// rule read off the build rather than the policy (`ScoutingExtRule::under`).
    #[test]
    fn a_session_reads_past_a_scouting_chain_only_under_its_policy() {
        use crate::policy::{ScoutingExtReadPast, SessionPolicy};
        let mut policy = SessionPolicy::defaults();
        policy
            .select_scouting_ext_read_past(ScoutingExtReadPast::Off)
            .expect("every build admits scouting-ext-read-past off");
        assert_eq!(ScoutingExtRule::under(&policy), ScoutingExtRule::Refuse);
        // A build without the capability refuses on, and has no other snapshot to read.
        if policy
            .select_scouting_ext_read_past(ScoutingExtReadPast::On)
            .is_ok()
        {
            let past = if cfg!(feature = "scouting-ext-read-past") {
                ScoutingExtRule::ReadPast
            } else {
                ScoutingExtRule::Refuse
            };
            assert_eq!(ScoutingExtRule::under(&policy), past);
        }
    }

    /// The `Z` bit is not part of the identity: the offending extension is
    /// found whether it terminates the chain or continues it, and the reported
    /// `eid` is the same byte both times.
    #[test]
    fn the_chain_continuation_bit_is_not_part_of_the_identity() {
        assert_eq!(
            judge_ext_chain(
                ChainRules::BUILD,
                ExtCarrier::Transport(wire_const::T_MID_OPEN),
                [0x94u8, 0x00]
            ),
            ExtAdmission::UnknownMandatory { eid: 0x14 }
        );
    }

    /// The data plane's one mandatory extension is UNDERSTOOD, so a Frame
    /// carrying it is admissible — and the identical id with a different
    /// ENCODING is a different extension and is not.
    ///
    /// The second arm is why the table stores identities rather than id
    /// fields: `0x11` and `0x31` share the id column, and admitting on the id
    /// alone would accept an extension nothing in this workspace can read.
    #[test]
    fn the_frame_qos_extension_is_understood_but_only_at_its_own_encoding() {
        assert_eq!(
            judge_ext_chain(
                ChainRules::BUILD,
                ExtCarrier::Transport(wire_const::T_MID_FRAME),
                [0x31]
            ),
            ExtAdmission::Admissible
        );
        assert_eq!(
            judge_ext_chain(
                ChainRules::BUILD,
                ExtCarrier::Transport(wire_const::T_MID_FRAME),
                [0x11]
            ),
            ExtAdmission::UnknownMandatory { eid: 0x11 }
        );
    }

    /// Transport OAM (MID 0x00) declares exactly one mandatory extension
    /// upstream — `ext::QoS = zextz64!(0x1, true)`
    /// (`zenoh-protocol/src/transport/oam.rs`), the same identity byte the
    /// data plane's is — so its chain is JUDGEABLE. A carrier missing from the
    /// table answers `Unjudged`, and this message's whole purpose is to carry
    /// operations traffic a participant is expected to act on: an observer
    /// that cannot judge its chain reports a reach limit where a verdict
    /// exists.
    #[test]
    fn transport_oam_declares_a_judgeable_mandatory_extension_space() {
        assert_eq!(
            judge_ext_chain(
                ChainRules::BUILD,
                ExtCarrier::Transport(wire_const::T_MID_OAM),
                [0x31]
            ),
            ExtAdmission::Admissible
        );
        // The discriminating leg: while the carrier is absent from the table
        // BOTH of these answer `Unjudged`, so only a refusal separates a
        // judged space from an unreached one.
        assert_eq!(
            judge_ext_chain(
                ChainRules::BUILD,
                ExtCarrier::Transport(wire_const::T_MID_OAM),
                [0x14]
            ),
            ExtAdmission::UnknownMandatory { eid: 0x14 }
        );
    }

    /// A message id this build cannot name yields NO verdict. The value of the
    /// distinction is that `Unjudged` can never be mistaken for `Admissible`
    /// by a caller that matches exhaustively.
    #[test]
    fn an_unnameable_message_is_unjudged_rather_than_admissible() {
        assert_eq!(
            judge_ext_chain(ChainRules::BUILD, ExtCarrier::Transport(0x1F), [0x14]),
            ExtAdmission::Unjudged
        );
    }

    /// The FIRST offender is the one reported, like both upstreams' abort.
    #[test]
    fn the_first_offending_extension_is_the_one_reported() {
        assert_eq!(
            judge_ext_chain(
                ChainRules::BUILD,
                ExtCarrier::Transport(wire_const::T_MID_INIT),
                [0x95u8, 0x96, 0x17]
            ),
            ExtAdmission::UnknownMandatory { eid: 0x15 }
        );
    }

    /// Each verdict maps to the refusal it is reported as, and the two that a
    /// participant may proceed past map to none.
    #[test]
    fn each_refusal_is_reported_as_its_own_parse_error() {
        use crate::parse_error::InboundParseError as E;
        assert_eq!(
            ExtAdmission::UnknownMandatory { eid: 0x14 }.refusal(),
            Some(E::UnknownMandatoryExt { eid: 0x14 })
        );
        assert_eq!(
            ExtAdmission::ReservedEncoding { eid: 0x6F }.refusal(),
            Some(E::ReservedExtEncoding { eid: 0x6F })
        );
        assert_eq!(
            ExtAdmission::MalformedExt { eid: 0x41 }.refusal(),
            Some(E::MalformedExt { eid: 0x41 })
        );
        assert!(ExtAdmission::MalformedExt { eid: 0x41 }.is_refusal());
        assert_eq!(ExtAdmission::Admissible.refusal(), None);
        assert_eq!(ExtAdmission::Unjudged.refusal(), None);
        assert!(!ExtAdmission::Admissible.is_refusal());
        assert!(!ExtAdmission::Unjudged.is_refusal());
    }

    /// An empty chain is admissible on every space, including the empty ones.
    #[test]
    fn an_empty_chain_is_admissible() {
        for mid in [
            ExtCarrier::Transport(wire_const::T_MID_INIT),
            ExtCarrier::Transport(wire_const::T_MID_CLOSE),
            ExtCarrier::Transport(wire_const::T_MID_FRAME),
            ExtCarrier::Transport(wire_const::T_MID_JOIN),
            ExtCarrier::Scouting(wire_const::S_MID_SCOUT),
        ] {
            assert_eq!(
                judge_ext_chain(ChainRules::BUILD, mid, []),
                ExtAdmission::Admissible
            );
        }
    }

    /// Every carrier admits EXACTLY the mandatory identities its reader
    /// declares, and refuses every other header with the M bit set, the reserved
    /// encoding included: as that encoding with `ext-body-rules`, and as an
    /// unknown mandatory extension without it, as zenoh-pico refuses it. The admitted bytes are literals read from the
    /// declarations, on purpose: the rule derives them from the naming table, and
    /// a test that derived them the same way would only prove the derivation
    /// agrees with itself.
    ///
    /// The shared-memory marker of a `Put` and an `Err` (`0x12`) is admitted only
    /// in a build that reads it, as upstream's reader arm for it is compiled only
    /// with its `shared-memory` feature (`commons/zenoh-codec/src/zenoh/put.rs` @
    /// `ext::Shm::ID => {`).
    #[test]
    fn every_carrier_admits_exactly_the_mandatory_identities_its_reader_declares() {
        use DeclarationKind as K;
        use NetworkEnvelope as N;
        use ZenohBody as Z;
        let shm: &[u8] = if cfg!(feature = "transport-shm") {
            &[0x12]
        } else {
            &[]
        };
        let cases: [(ExtCarrier, &[u8]); 31] = [
            (ExtCarrier::Transport(wire_const::T_MID_INIT), &[]),
            (ExtCarrier::Transport(wire_const::T_MID_OPEN), &[]),
            (ExtCarrier::Transport(wire_const::T_MID_CLOSE), &[]),
            (ExtCarrier::Transport(wire_const::T_MID_KEEP_ALIVE), &[]),
            (ExtCarrier::Transport(wire_const::T_MID_OAM), &[0x31]),
            (ExtCarrier::Transport(wire_const::T_MID_FRAME), &[0x31]),
            (ExtCarrier::Transport(wire_const::T_MID_FRAGMENT), &[0x31]),
            (ExtCarrier::Transport(wire_const::T_MID_JOIN), &[0x51, 0x52]),
            (ExtCarrier::Scouting(wire_const::S_MID_SCOUT), &[]),
            (ExtCarrier::Scouting(wire_const::S_MID_HELLO), &[]),
            (ExtCarrier::Network(N::Push), &[0x33]),
            (ExtCarrier::Network(N::Request), &[0x33, 0x34]),
            (ExtCarrier::Network(N::Response), &[]),
            (ExtCarrier::Network(N::ResponseFinal), &[]),
            (ExtCarrier::Network(N::Interest), &[0x33]),
            (ExtCarrier::Network(N::Declare), &[0x33]),
            (ExtCarrier::Network(N::Oam), &[]),
            (ExtCarrier::Declaration(K::KeyExpr), &[]),
            (ExtCarrier::Declaration(K::UndeclKeyExpr), &[]),
            (ExtCarrier::Declaration(K::Subscriber), &[]),
            (ExtCarrier::Declaration(K::UndeclSubscriber), &[0x5F]),
            (ExtCarrier::Declaration(K::Queryable), &[]),
            (ExtCarrier::Declaration(K::UndeclQueryable), &[0x5F]),
            (ExtCarrier::Declaration(K::Token), &[]),
            (ExtCarrier::Declaration(K::UndeclToken), &[0x5F]),
            (ExtCarrier::Declaration(K::Final), &[]),
            (ExtCarrier::Zenoh(Z::Put), shm),
            (ExtCarrier::Zenoh(Z::Del), &[]),
            (ExtCarrier::Zenoh(Z::Query), &[]),
            (ExtCarrier::Zenoh(Z::Reply), &[]),
            (ExtCarrier::Zenoh(Z::Err), shm),
        ];
        for (carrier, admitted) in cases {
            for eid in (0u8..0x80).filter(|h| h & EXT_FLAG_M != 0) {
                let reserved = eid & EXT_ENC_MASK == EXT_ENC_MASK;
                let want = if reserved && cfg!(feature = "ext-body-rules") {
                    ExtAdmission::ReservedEncoding { eid }
                } else if admitted.contains(&eid) {
                    ExtAdmission::Admissible
                } else {
                    ExtAdmission::UnknownMandatory { eid }
                };
                assert_eq!(
                    judge_ext_chain(ChainRules::BUILD, carrier, [eid]),
                    want,
                    "{carrier:?}: {eid:#04x}"
                );
            }
        }
    }

    /// A body is judged only for an extension its message declares: upstream reads any other
    /// one as unknown, by its header, and never asks its body. Each rule is also the one its row
    /// names, so a rule moved to the wrong identity fails here and not on the wire.
    #[test]
    fn every_body_rule_is_of_a_declared_extension() {
        use DeclarationKind as K;
        use NetworkEnvelope as N;
        use ZenohBody as Z;
        for carrier in network_carriers() {
            let declared = declared_identities(carrier).expect("a named carrier");
            for eid in 0u8..0x80 {
                if body_rule(carrier, eid).is_some() {
                    assert!(declared.contains(&eid), "{carrier:?}: {eid:#04x}");
                }
            }
        }
        let rows = [
            (ExtCarrier::Network(N::Push), 0x42, BodyRule::Timestamp),
            (ExtCarrier::Network(N::Oam), 0x42, BodyRule::Timestamp),
            (
                ExtCarrier::Network(N::ResponseFinal),
                0x42,
                BodyRule::Timestamp,
            ),
            (ExtCarrier::Network(N::Request), 0x34, BodyRule::QueryTarget),
            (
                ExtCarrier::Network(N::Response),
                0x43,
                BodyRule::EntityGlobalId,
            ),
            (
                ExtCarrier::Declaration(K::UndeclToken),
                0x5F,
                BodyRule::WireExpr,
            ),
            (ExtCarrier::Zenoh(Z::Del), 0x41, BodyRule::SourceInfo),
            (ExtCarrier::Zenoh(Z::Err), 0x41, BodyRule::SourceInfo),
            (ExtCarrier::Zenoh(Z::Query), 0x43, BodyRule::QueryValue),
        ];
        for (carrier, eid, rule) in rows {
            assert_eq!(
                body_rule(carrier, eid),
                Some(rule),
                "{carrier:?}: {eid:#04x}"
            );
        }
        // The same identity on another message is another extension: a Put's attachment is a
        // run of any bytes. A timestamp stack is no rule of zenoh-pico's reader.
        assert_eq!(body_rule(ExtCarrier::Zenoh(Z::Put), 0x43), None);
        assert_eq!(body_rule(ExtCarrier::Network(N::Push), 0x47), None);
    }

    /// Each reader that can refuse a body refuses the bodies zenoh-pico's and zenoh's both refuse:
    /// fields that run past the body, a target past `2`, a scope past 16 bits, and reads the ones
    /// zenoh reads (an entity id past 32 bits among them, which zenoh-pico's reader refuses). Every malformed body is a structurally whole entry, which the chain decode reads:
    /// only its reader can tell. Turned red by a reader that reads past the end of its body, or by
    /// `body_reads` admitting a target of `3`.
    #[test]
    fn each_declared_reader_refuses_the_bodies_both_upstreams_refuse() {
        use DeclarationKind as K;
        use NetworkEnvelope as N;
        use ZenohBody as Z;
        let push = ExtCarrier::Network(N::Push);
        let cases: [(ExtCarrier, Entry, bool); 14] = [
            // A timestamp: a time, a length of at most sixteen, an id of that length.
            (push, zbuf(0x42, &[0x05, 0x01, 0x01]), true),
            (push, zbuf(0x42, &[0x05, 0x02, 0x01]), false),
            (
                push,
                zbuf(
                    0x42,
                    &[
                        0x05, 0x11, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
                    ],
                ),
                false,
            ),
            // A Request's target: 0, 1 or 2.
            (ExtCarrier::Network(N::Request), zint(0x34, 2), true),
            (ExtCarrier::Network(N::Request), zint(0x34, 3), false),
            // A responder: a zid of the length its flags give and an entity id, any ZInt upstream
            // cuts to 32 bits, so one past them is read.
            (
                ExtCarrier::Network(N::Response),
                zbuf(0x43, &[0x00, 0x01, 0x07]),
                true,
            ),
            (
                ExtCarrier::Network(N::Response),
                zbuf(0x43, &[0x10, 0x01]),
                false,
            ),
            (
                ExtCarrier::Network(N::Response),
                zbuf(0x43, &[0x00, 0x01, 0x80, 0x80, 0x80, 0x80, 0x10]),
                true,
            ),
            // An undeclaration's key: a 16-bit scope and a suffix.
            (
                ExtCarrier::Declaration(K::UndeclSubscriber),
                zbuf(0x5F, &[0x01, 0x00, b'a']),
                true,
            ),
            (
                ExtCarrier::Declaration(K::UndeclQueryable),
                zbuf(0x5F, &[0x00, 0x80, 0x80, 0x04]),
                false,
            ),
            // A source info: a zid, an entity id and a sequence number.
            (
                ExtCarrier::Zenoh(Z::Put),
                zbuf(0x41, &[0x00, 0x01, 0x02, 0x03]),
                true,
            ),
            (
                ExtCarrier::Zenoh(Z::Put),
                zbuf(0x41, &[0x00, 0x01, 0x02]),
                false,
            ),
            // A Query's value: an encoding whose schema fits the body, then the payload.
            (ExtCarrier::Zenoh(Z::Query), zbuf(0x43, &[0x00, b'p']), true),
            (
                ExtCarrier::Zenoh(Z::Query),
                zbuf(0x43, &[0x01, 0x05, b'a']),
                false,
            ),
        ];
        for (carrier, entry, reads) in cases {
            let eid = ext_eid(entry.header);
            let want = if reads {
                ExtAdmission::Admissible
            } else {
                ExtAdmission::MalformedExt { eid }
            };
            assert_eq!(
                judge_ext_entries(ChainRules::BUILD, carrier, [entry]),
                want,
                "{carrier:?}: {eid:#04x}"
            );
        }
    }

    /// Upstream reads every entry of a chain with its reader, the ones a later entry supersedes
    /// included, so a malformed entry the reader of the chain would not keep still refuses the
    /// message; and the first offence in chain order, of the header or of the body, is the one
    /// reported, as upstream's decoder stops at it.
    #[test]
    fn every_entry_is_judged_and_the_first_offence_is_reported() {
        use ZenohBody as Z;
        let del = ExtCarrier::Zenoh(Z::Del);
        let good: &'static [u8] = &[0x00, 0x01, 0x02, 0x03];
        let bad: &'static [u8] = &[0x00, 0x01, 0x02];
        assert_eq!(
            judge_ext_entries(ChainRules::BUILD, del, [zbuf(0xC1, bad), zbuf(0x41, good)]),
            ExtAdmission::MalformedExt { eid: 0x41 },
            "a superseded entry is read all the same"
        );
        assert_eq!(
            judge_ext_entries(ChainRules::BUILD, del, [zbuf(0xC1, good), zbuf(0x41, bad)]),
            ExtAdmission::MalformedExt { eid: 0x41 },
            "the last one is read"
        );
        assert_eq!(
            judge_ext_entries(ChainRules::BUILD, del, [zbuf(0xC1, good), zbuf(0x41, good)]),
            ExtAdmission::Admissible
        );
        assert_eq!(
            judge_ext_entries(ChainRules::BUILD, del, [unit(0x94), zbuf(0x41, bad)]),
            ExtAdmission::UnknownMandatory { eid: 0x14 }
        );
        assert_eq!(
            judge_ext_entries(ChainRules::BUILD, del, [zbuf(0xC1, bad), unit(0x14)]),
            ExtAdmission::MalformedExt { eid: 0x41 }
        );
    }

    /// A body is asked of the extension it belongs to and of nothing that looks like it: an
    /// attachment of any bytes, an identity the message does not declare, and an entry whose body
    /// this build holds as something other than the bytes the rule reads.
    #[test]
    fn a_body_is_judged_only_by_its_own_extensions_reader() {
        use NetworkEnvelope as N;
        use ZenohBody as Z;
        // A Del's attachment (`0x42`) is any bytes.
        assert_eq!(
            judge_ext_entries(
                ChainRules::BUILD,
                ExtCarrier::Zenoh(Z::Del),
                [zbuf(0x42, &[0xFF])]
            ),
            ExtAdmission::Admissible
        );
        // A Push's `0x22` is not its timestamp: unknown, not mandatory, skipped by its header.
        assert_eq!(
            judge_ext_entries(
                ChainRules::BUILD,
                ExtCarrier::Network(N::Push),
                [zint(0x22, 0)]
            ),
            ExtAdmission::Admissible
        );
        // A Query's value after a shared-memory marker is a list of slices, not bytes.
        assert_eq!(
            judge_ext_entries(
                ChainRules::BUILD,
                ExtCarrier::Zenoh(Z::Query),
                [unit(0x84), unit(0x43)]
            ),
            ExtAdmission::Admissible
        );
        // A carrier this build cannot name is still unjudged.
        assert_eq!(
            judge_ext_entries(
                ChainRules::BUILD,
                ExtCarrier::Transport(0x1F),
                [zbuf(0x42, &[])]
            ),
            ExtAdmission::Unjudged
        );
    }

    /// A timestamp's length bounds its time, the length of its id and the id, on every network
    /// message. Turned red by `read_timestamp` reading past the body, or by the added rule of the
    /// bytes left over (`AddedRules::rest`) leaving out `BodyRule::Timestamp`.
    #[test]
    fn a_timestamp_body_is_read_within_its_length() {
        use NetworkEnvelope as N;
        let carriers = [
            N::Push,
            N::Request,
            N::Response,
            N::ResponseFinal,
            N::Interest,
            N::Declare,
            N::Oam,
        ]
        .map(ExtCarrier::Network);
        assert_the_length_is_the_extent(
            &carriers,
            TIMESTAMP_EID,
            &[0x05, 0x02, 0x01, 0x8E],
            &[0x05, 0x02, 0x01],
            &[0x05, 0x02, 0x01, 0x8E, 0x8E],
        );
    }

    /// A responder's length bounds its flags, its zid and its entity id. Turned red by
    /// `read_entity_global_id` reading past the body, or by the added rule of the bytes left over
    /// leaving out `BodyRule::EntityGlobalId`.
    #[test]
    fn a_responder_body_is_read_within_its_length() {
        assert_the_length_is_the_extent(
            &[ExtCarrier::Network(NetworkEnvelope::Response)],
            crate::ext_header::network_eid::RESPONDER,
            &[0x00, 0x01, 0x07],
            &[0x00, 0x01],
            &[0x00, 0x01, 0x07, 0x00],
        );
    }

    /// A source info's length bounds its flags, its zid, its entity id and its sequence number, on
    /// every zenoh body that declares it. Turned red by the sequence number read past the body, or
    /// by the added rule of the bytes left over leaving out `BodyRule::SourceInfo`.
    #[test]
    fn a_source_info_body_is_read_within_its_length() {
        use ZenohBody as Z;
        let carriers = [Z::Put, Z::Del, Z::Query, Z::Err].map(ExtCarrier::Zenoh);
        assert_the_length_is_the_extent(
            &carriers,
            crate::ext_header::body_eid::SOURCE_INFO,
            &[0x00, 0x01, 0x07, 0x04],
            &[0x00, 0x01, 0x07],
            &[0x00, 0x01, 0x07, 0x04, 0x04],
        );
    }

    /// An entity id and a sequence number past 32 bits are read, as upstream reads them through
    /// plain `Zenoh080` and keeps their low 32 bits: a responder and a source info carrying one are
    /// admitted. Turned red by reading either at 32 bits, which refuses the message.
    #[test]
    fn an_entity_id_and_a_sequence_number_past_32_bits_are_read_as_upstream_reads_them() {
        // A flags byte, a one-byte zid, then 2^32 as a ZInt (and again for the sequence number).
        assert_eq!(
            judge_ext_entries(
                ChainRules::BUILD,
                ExtCarrier::Network(NetworkEnvelope::Response),
                [zbuf(
                    crate::ext_header::network_eid::RESPONDER,
                    &[0x00, 0x01, 0x80, 0x80, 0x80, 0x80, 0x10]
                )]
            ),
            ExtAdmission::Admissible
        );
        assert_eq!(
            judge_ext_entries(
                ChainRules::BUILD,
                ExtCarrier::Zenoh(ZenohBody::Put),
                [zbuf(
                    crate::ext_header::body_eid::SOURCE_INFO,
                    &[0x00, 0x01, 0x80, 0x80, 0x80, 0x80, 0x10, 0x80, 0x80, 0x80, 0x80, 0x10]
                )]
            ),
            ExtAdmission::Admissible
        );
    }

    /// The readers whose last field is the rest of the body keep reading it: an undeclaration's
    /// wire expression with no suffix ignores the bytes after its scope, and a Query's payload is
    /// whatever follows its encoding, as upstream reads both inside the body. Turned red by
    /// the rule of the bytes left over (`AddedRules::rest`) taking in `BodyRule::WireExpr` or
    /// `BodyRule::QueryValue`.
    #[test]
    fn a_reader_whose_last_field_is_the_rest_of_the_body_reads_what_is_left() {
        assert_eq!(
            judge_ext_entries(
                ChainRules::BUILD,
                ExtCarrier::Declaration(DeclarationKind::UndeclToken),
                [zbuf(WIRE_EXPR_EID, &[0x00, 0x05, 0x77])]
            ),
            ExtAdmission::Admissible
        );
        assert_eq!(
            judge_ext_entries(
                ChainRules::BUILD,
                ExtCarrier::Zenoh(ZenohBody::Query),
                [zbuf(
                    crate::ext_header::body_eid::QUERY_VALUE,
                    &[0x00, b'p', b'q']
                )]
            ),
            ExtAdmission::Admissible
        );
    }

    /// The header rule is the one [`judge_ext_chain`] applies: the entries of a chain are judged
    /// by it before their bodies are read.
    #[test]
    fn the_entries_of_a_chain_are_judged_by_the_header_rule_first() {
        use NetworkEnvelope as N;
        for header in 0u8..=0xFF {
            let carrier = ExtCarrier::Network(N::Push);
            let by_header = judge_ext_chain(ChainRules::BUILD, carrier, [header]);
            if by_header.is_refusal() {
                assert_eq!(
                    judge_ext_entries(ChainRules::BUILD, carrier, [unit(header)]),
                    by_header
                );
            }
        }
    }

    /// What the one body of the rule is handed of an entry: the ZInt or the plain bytes the entry
    /// answers, or neither. Turned red by `JudgedEntry::of` handing a ZInt over as no body, which
    /// would admit a Request whose target is `3`.
    #[test]
    fn an_entry_is_judged_by_the_body_it_answers() {
        assert_eq!(
            JudgedEntry::of(&zint(0x34, 3)),
            JudgedEntry {
                header: 0x34,
                body: JudgedBody::Zint(3),
            }
        );
        assert_eq!(
            JudgedEntry::of(&zbuf(0x42, &[0x05])),
            JudgedEntry {
                header: 0x42,
                body: JudgedBody::Plain(&[0x05]),
            }
        );
        assert_eq!(JudgedEntry::of(&unit(0x12)), JudgedEntry::header(0x12));
    }

    /// The one body answers for one entry: `None` for an entry a participant reads past, the
    /// refusal for one it refuses, and unjudged for any entry of a message this build cannot name.
    /// Turned red by `judge_entry` reading on past a body its reader refuses, or answering an
    /// unnameable message's entry as read.
    #[test]
    fn the_one_body_of_the_rule_answers_for_one_entry() {
        let push = ExtCarrier::Network(NetworkEnvelope::Push);
        assert_eq!(
            judge_entry(ChainRules::BUILD, push, JudgedEntry::header(0x33)),
            None
        );
        assert_eq!(
            judge_entry(ChainRules::BUILD, push, JudgedEntry::header(0x14)),
            Some(ExtAdmission::UnknownMandatory { eid: 0x14 })
        );
        assert_eq!(
            judge_entry(
                ChainRules::BUILD,
                push,
                JudgedEntry::of(&zbuf(0x42, &[0x05, 0x02, 0x01]))
            ),
            Some(ExtAdmission::MalformedExt { eid: 0x42 })
        );
        assert_eq!(
            judge_entry(
                ChainRules::BUILD,
                push,
                JudgedEntry::of(&zbuf(0x42, &[0x05, 0x01, 0x01]))
            ),
            None
        );
        assert_eq!(
            judge_entry(ChainRules::BUILD, push, JudgedEntry::header(0x42)),
            None,
            "a header judged alone reads no body"
        );
        assert_eq!(
            judge_entry(
                ChainRules::BUILD,
                ExtCarrier::Transport(0x1F),
                JudgedEntry::header(0x02)
            ),
            Some(ExtAdmission::Unjudged)
        );
    }

    /// A chain whose every entry reads is admissible on a message this build names and unjudged on
    /// one it cannot, an empty chain included, by both chain judges. Turned red by `judge_end`
    /// answering admissible whatever the carrier.
    #[test]
    fn a_chain_that_reads_through_is_admissible_only_on_a_named_message() {
        let unnamed = ExtCarrier::Transport(0x1F);
        assert_eq!(
            judge_ext_chain(ChainRules::BUILD, unnamed, []),
            ExtAdmission::Unjudged
        );
        assert_eq!(
            judge_ext_entries(ChainRules::BUILD, unnamed, core::iter::empty::<Entry>()),
            ExtAdmission::Unjudged
        );
        assert_eq!(
            judge_ext_chain(ChainRules::BUILD, unnamed, [0x02]),
            ExtAdmission::Unjudged
        );
        for carrier in network_carriers() {
            assert_eq!(
                judge_ext_chain(ChainRules::BUILD, carrier, []),
                ExtAdmission::Admissible,
                "{carrier:?}"
            );
            assert_eq!(
                judge_ext_entries(ChainRules::BUILD, carrier, core::iter::empty::<Entry>()),
                ExtAdmission::Admissible,
                "{carrier:?}"
            );
        }
    }

    /// A Reply's own chain is refused for any entry under `reply-ext-chain` = `refuse`, as
    /// zenoh-pico's reader of a Reply refuses it, and read past for one that is not mandatory under
    /// `read-past`, as zenoh's; a mandatory one is refused under both, an empty chain admitted
    /// under both, and no other carrier's chain is touched by the rule. The screen hands the rule a
    /// Reply's entry under `refuse` and passes it under `read-past`. Turned red by a
    /// `refuses_every_entry` that does not ask the carrier or the rule, or by a screen that passes
    /// a Reply's entry the rule refuses.
    #[test]
    fn a_replys_chain_is_refused_or_read_past_as_its_rule_says() {
        use ZenohBody as Z;
        let reply = ExtCarrier::Zenoh(Z::Reply);
        let refuse = ChainRules::BUILD.reading_replies_by(ReplyExtChain::Refuse);
        let read_past = ChainRules::BUILD.reading_replies_by(ReplyExtChain::ReadPast);
        let mut judged = 0;
        for (rules, rule) in [
            (refuse, ReplyExtChain::Refuse),
            (read_past, ReplyExtChain::ReadPast),
        ] {
            if !ReplyExtChain::DOMAIN.contains(rule) {
                continue;
            }
            judged += 1;
            assert_eq!(rules.reply(), rule);
            let refuses = rule == ReplyExtChain::Refuse;
            for header in [0x0Eu8, 0x2E, 0x4E] {
                let eid = ext_eid(header);
                let want = if refuses {
                    ExtAdmission::UnknownMandatory { eid }
                } else {
                    ExtAdmission::Admissible
                };
                assert_eq!(may_refuse(rules, reply, header), refuses, "{header:#04x}");
                assert_eq!(
                    judge_ext_chain(rules, reply, [header]),
                    want,
                    "{header:#04x}"
                );
                let entry = match header & crate::ext_header::EXT_ENC_MASK {
                    0x00 => unit(header),
                    0x20 => zint(header, 7),
                    _ => zbuf(header, &[0xAA]),
                };
                assert_eq!(
                    judge_ext_entries(rules, reply, [entry]),
                    want,
                    "{header:#04x}"
                );
                // An earlier entry is the one refused, as zenoh-pico's walk stops at it.
                if refuses {
                    assert_eq!(
                        judge_ext_chain(rules, reply, [header | 0x80, 0x0D]),
                        want,
                        "{header:#04x}"
                    );
                }
                for other in [Z::Put, Z::Del, Z::Query, Z::Err] {
                    assert_eq!(
                        judge_ext_chain(rules, ExtCarrier::Zenoh(other), [0x0E]),
                        ExtAdmission::Admissible,
                        "{other:?}"
                    );
                }
            }
            assert_eq!(
                judge_ext_chain(rules, reply, [0x1F]),
                ExtAdmission::UnknownMandatory { eid: 0x1F }
            );
            assert_eq!(judge_ext_chain(rules, reply, []), ExtAdmission::Admissible);
        }
        assert!(judged >= 1, "the build's domain holds a value");
        // A session reads a Reply's chain as its policy says.
        let mut policy = crate::policy::SessionPolicy::from_build();
        for rule in [ReplyExtChain::Refuse, ReplyExtChain::ReadPast] {
            if policy.select_reply_ext_chain(rule).is_ok() {
                assert_eq!(ChainRules::under(&policy).reply(), rule);
            }
        }
    }

    /// The screen passes only entries the rule's body reads past on every carrier: an entry it
    /// passes is never refused, and every identity a body rule names is screened in. Turned red by
    /// dropping an identity from `BODY_RULED` (a Del's source info whose body is cut would be
    /// admitted), or by a screen that passes a mandatory extension.
    #[test]
    fn no_entry_the_screen_passes_is_refused() {
        let carriers = network_carriers()
            .into_iter()
            .chain((0u8..0x20).map(ExtCarrier::Transport))
            .chain((0u8..0x20).map(ExtCarrier::Scouting));
        for carrier in carriers {
            for header in 0u8..=0xFF {
                let eid = ext_eid(header);
                if body_rule(carrier, eid).is_some() {
                    assert!(
                        may_refuse(ChainRules::BUILD, carrier, header),
                        "{carrier:?}: {header:#04x}"
                    );
                }
                if may_refuse(ChainRules::BUILD, carrier, header) {
                    continue;
                }
                for entry in [unit(header), zint(header, 3), zbuf(header, &[])] {
                    let verdict = judge_entry(ChainRules::BUILD, carrier, JudgedEntry::of(&entry));
                    assert!(
                        matches!(verdict, None | Some(ExtAdmission::Unjudged)),
                        "{carrier:?}: {header:#04x}: {verdict:?}"
                    );
                }
            }
        }
        // A Push's QoS is read past with no call; its timestamp and node id are not.
        assert!(!screens_in(ChainRules::BUILD, 0x21));
        assert!(screens_in(ChainRules::BUILD, 0x42));
        assert!(screens_in(ChainRules::BUILD, 0x33));
    }

    /// A message's chains are read in upstream's order, the envelope's before its body's, and the
    /// first offender is the one reported; a chain a message does not carry refuses nothing; a
    /// Declare's envelope and its declaration are each judged against their own space. Turned red
    /// by a `then_judge` that reads the body past a refused envelope or reports the body's verdict
    /// over the envelope's, by a `judge_entries` or `judge_chain` that answers anything but
    /// `Admissible` for no chain, or by a `judge_declare_chains` that reads the body first.
    #[test]
    fn the_envelope_is_judged_before_the_body_and_an_absent_chain_refuses_nothing() {
        let asked = core::cell::Cell::new(0u8);
        let refused = ExtAdmission::UnknownMandatory { eid: 0x14 };
        let after_refusal = then_judge(refused, || {
            asked.set(asked.get() + 1);
            ExtAdmission::MalformedExt { eid: 0x41 }
        });
        assert_eq!(after_refusal, refused);
        assert_eq!(
            asked.get(),
            0,
            "the body is not read past a refused envelope"
        );
        assert_eq!(then_judge(ExtAdmission::Admissible, || refused), refused);
        assert_eq!(
            then_judge(ExtAdmission::Unjudged, || refused),
            ExtAdmission::Unjudged
        );
        assert_eq!(
            judge_entries(
                ChainRules::BUILD,
                ExtCarrier::Zenoh(ZenohBody::Del),
                None::<[Entry; 0]>
            ),
            ExtAdmission::Admissible
        );
        assert_eq!(
            judge_chain::<Entry>(
                ChainRules::BUILD,
                ExtCarrier::Network(NetworkEnvelope::Push),
                None
            ),
            ExtAdmission::Admissible
        );
        // `0x15` and `0x14` are mandatory and declared neither by a Declare nor by its Final.
        assert_eq!(
            judge_declare_chains(
                ChainRules::BUILD,
                Some(&[unit(0x15)][..]),
                DeclarationKind::Final,
                Some(&[unit(0x14)][..])
            ),
            ExtAdmission::UnknownMandatory { eid: 0x15 },
            "the envelope's offender is reported before the declaration's"
        );
        assert_eq!(
            judge_declare_chains(
                ChainRules::BUILD,
                None,
                DeclarationKind::Final,
                Some(&[unit(0x14)][..])
            ),
            ExtAdmission::UnknownMandatory { eid: 0x14 },
            "a declaration's chain is judged when the envelope carries none"
        );
        assert_eq!(
            judge_declare_chains(
                ChainRules::BUILD,
                Some(&[unit(0x04)][..]),
                DeclarationKind::Final,
                None
            ),
            ExtAdmission::Admissible
        );
    }

    /// A build without `ext-body-rules`, as the zenoh-pico preset builds the session core: none of
    /// the rules zenoh-pico's reader does not have is compiled.
    #[cfg(not(feature = "ext-body-rules"))]
    mod without_the_added_rules {
        use super::*;

        /// A Query's value whose schema is 256 bytes: its encoding id with the schema bit, the
        /// schema's length as a ZInt and the schema.
        static SCHEMA_256: [u8; 259] = {
            let mut body = [b'a'; 259];
            body[0] = 0x01;
            body[1] = 0x80;
            body[2] = 0x02;
            body
        };

        /// The screen passes to the rule no identity beyond the body rules' and the mandatory
        /// ones, so an entry of the reserved encoding or a timestamp stack is read past with no
        /// call. Turned red by a build that adds a rule's identities without the switch.
        #[test]
        fn the_screen_holds_the_body_rules_alone() {
            assert_eq!(screened(ChainRules::BUILD), BODY_RULED);
            assert!(
                !screens_in(ChainRules::BUILD, 0x6F),
                "the reserved encoding, not mandatory"
            );
            assert!(!screens_in(ChainRules::BUILD, 0x47), "a timestamp stack");
            assert!(
                screens_in(ChainRules::BUILD, 0x7F),
                "the reserved encoding, mandatory"
            );
        }

        /// Each body zenoh-pico's reader reads, and zenoh's would refuse, is admitted: an entry of
        /// the reserved encoding that is not mandatory on any chain but a Reply's, whose reader
        /// refuses every entry (`a_replys_chain_is_refused_or_read_past_as_its_rule_says`), a timestamp whose id is zero or has no
        /// byte, a malformed timestamp stack, a responder whose zid is zero, a suffix that is not
        /// UTF-8, a schema of 256 bytes and a byte a timestamp's fields leave over. One of the
        /// reserved encoding that is mandatory is refused as an unknown mandatory extension, as
        /// zenoh-pico refuses it. Turned red by any rule of `ext_body_rules` compiled into a build
        /// without the switch.
        #[test]
        fn a_build_without_the_switch_admits_what_zenoh_pico_admits() {
            use DeclarationKind as K;
            use NetworkEnvelope as N;
            use ZenohBody as Z;
            for carrier in [
                ExtCarrier::Transport(wire_const::T_MID_INIT),
                ExtCarrier::Transport(wire_const::T_MID_KEEP_ALIVE),
                ExtCarrier::Transport(wire_const::T_MID_FRAME),
                ExtCarrier::Scouting(wire_const::S_MID_SCOUT),
                ExtCarrier::Network(N::Push),
                ExtCarrier::Declaration(K::Final),
                ExtCarrier::Zenoh(Z::Put),
            ] {
                assert_eq!(
                    judge_ext_chain(ChainRules::BUILD, carrier, [0x6F]),
                    ExtAdmission::Admissible,
                    "{carrier:?}"
                );
                assert_eq!(
                    judge_ext_chain(ChainRules::BUILD, carrier, [0x7F]),
                    ExtAdmission::UnknownMandatory { eid: 0x7F },
                    "{carrier:?}"
                );
            }
            let push = ExtCarrier::Network(N::Push);
            let cases: [(ExtCarrier, Entry); 9] = [
                (push, zbuf(0x42, &[0x05, 0x01, 0x00])),
                (push, zbuf(0x42, &[0x05, 0x00])),
                (push, zbuf(0x42, &[0x05, 0x02, 0x01, 0x8E, 0x8E])),
                (push, zbuf(0x47, &[0x00, 0x00])),
                (push, zbuf(0x47, &[0x01, 0x01, 0x02, 0x02, 0xAA])),
                (
                    ExtCarrier::Network(N::Response),
                    zbuf(0x43, &[0x00, 0x00, 0x07]),
                ),
                (
                    ExtCarrier::Declaration(K::UndeclSubscriber),
                    zbuf(0x5F, &[0x01, 0x00, 0xFF]),
                ),
                (ExtCarrier::Zenoh(Z::Query), zbuf(0x43, &SCHEMA_256)),
                (ExtCarrier::Zenoh(Z::Query), unit(0x6F)),
            ];
            for (carrier, entry) in cases {
                let eid = ext_eid(entry.header);
                assert_eq!(
                    judge_ext_entries(ChainRules::BUILD, carrier, [entry]),
                    ExtAdmission::Admissible,
                    "{carrier:?}: {eid:#04x}"
                );
            }
        }
    }
}

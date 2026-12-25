// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R222 / R225 — application-layer `Sample` type for subscriber callbacks.
//!
//! Mirrors zenoh-pico's `_z_sample_t` (`vendor/zenoh-pico/include/zenoh-pico/
//! net/sample.h` 38-48) — the decoded view of a Push that subscribers
//! actually want to consume. R222 introduced the type with the three
//! load-bearing fields (`keyexpr` / `kind` / `payload`); R225 completes
//! the parity surface by adding the remaining six fields (`timestamp` /
//! `encoding` / `qos` / `attachment` / `source_info` / `reliability`).
//!
//! The struct stays `#[non_exhaustive]` so external crates construct via
//! `Sample::new_put` / `Sample::new_del` plus optional `with_*`
//! setters. Intra-crate code (`dispatch_push` in `pubsub`) uses the
//! struct-literal form directly, which is unaffected by `non_exhaustive`.
//!
//! Field origin per zenoh-pico baseline:
//!
//! * `timestamp` — body-level T flag inline (zenoh-pico `_Z_FLAG_Z_P_T` /
//!   `_Z_FLAG_Z_D_T`). The codec-side `MsgPut` / `MsgDel` struct already
//!   decodes this; the dispatcher projects through `TimestampHint`
//!   (a wz-owned wrap of the codec struct so `Sample` carries
//!   `Clone`/`Debug`/`PartialEq` derives the codec layer omits).
//! * `encoding` — body-level E flag inline on Put only (zenoh-pico
//!   `_Z_FLAG_Z_P_E`). `MsgPut` decodes this; Del has no wire-level
//!   encoding so `Sample::encoding` stays `None` for Del kinds.
//!   Projected through `EncodingHint` for the same wrap rationale
//!   as `TimestampHint`.
//! * `qos` — Push outer extension `_Z_MSG_EXT_ENC_ZINT | 0x01` (zenoh-pico
//!   `src/protocol/codec/network.c` 70-93 `_z_push_decode_ext_cb`).
//!   Dispatcher walks `Push.extensions`; the ZInt value is the raw QoS
//!   byte (priority / congestion / express packed; surfaced as
//!   [`QosLevel::raw`]).
//! * `attachment` — body-level extension, and the ext id depends on WHICH
//!   body carries it: `_Z_MSG_EXT_ENC_ZBUF | 0x03` on a Put
//!   (`commons/zenoh-protocol/src/zenoh/put.rs` @ `pub type Attachment`) but
//!   `| 0x02` on a Del
//!   (`commons/zenoh-protocol/src/zenoh/del.rs` @ `pub type Attachment`).
//!   Dispatcher walks the matching body's extension
//!   chain (`MsgPut.extensions` for Put, `MsgDel.extensions` for Del) at that
//!   body's own id — R2370 repaired the Del arm, which read the Put's.
//!   zenoh-pico DIVERGES here: one shared callback decodes both bodies and
//!   matches attachment only at `| 0x03` (`src/protocol/codec/message.c`
//!   @ `_z_push_body_decode_extensions`), its encoder emits 0x03 for a Del
//!   too (`src/protocol/codec/message.c` @ `if (has_attachment) {`), and
//!   `z_delete_options_t` (`include/zenoh-pico/api/types.h`
//!   @ `} z_delete_options_t;`) has no attachment field at all — so pico
//!   cannot PRODUCE a Del attachment, and a wz-emitted one is ignored by a
//!   pico peer as a non-mandatory unknown ext.
//! * `source_info` — body-level extension `_Z_MSG_EXT_ENC_ZBUF | 0x01`
//!   (same callback; case 309-313). The ZBuf payload is the serialized
//!   `_z_source_info_t`: a header byte whose high nibble is `(zidlen-1)`
//!   followed by `zidlen` bytes of zid + a VLE-encoded `eid` + a
//!   VLE-encoded `source_sn` (`src/protocol/codec/message.c` 196-231
//!   `_z_source_info_decode`).
//! * `reliability` — transport-layer setting, NOT wire-extracted.
//!   zenoh-pico fills this from the link/transport context when the rx
//!   path calls `_z_trigger_push` (`src/session/push.c` 25-39). wz's
//!   `dispatch_push` does not yet have a transport-context handle, so
//!   R225 fills the zenoh-pico default ([`Reliability::Reliable`]) and
//!   leaves the transport wire-up as an R226+ carry.
//!
//! The dispatcher (`pubsub::SubscriberRegistry::dispatch_push`) calls
//! [`extract_qos`], `extract_attachment`, and [`extract_source_info`]
//! to project the relevant extension entries into the typed fields.

#[cfg(feature = "alloc")]
use alloc::string::String;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

#[cfg(feature = "alloc")]
use crate::link::RxBytes;
use crate::vle::read_vle_u64;
#[cfg(feature = "alloc")]
use sce_forge_runtime::codec::{Bounded, CodecError};

use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryStorage};
#[cfg(test)]
use wz_codecs::lent::{ExtEntry, ExtEntryVariant};

/// Whether `zid` names a clock. An id of no set bit, the empty one among them, names none, and no
/// timestamp is written with it: zenoh-pico's encoder refuses it
/// (`vendor/zenoh-pico/src/protocol/codec/message.c` @
/// `_Z_DEBUG("Attempted to encode invalid ID 0");`), and a zenoh peer cannot read one
/// (`commons/zenoh-codec/src/core/timestamp.rs` @
/// `let id = uhlc::ID::try_from(&id[..size]).map_err(|_| DidntRead)?;`).
pub fn names_a_clock(zid: &[u8]) -> bool {
    zid.iter().any(|byte| *byte != 0)
}

/// The zenoh id a timestamp names its clock by: the bytes the wire carries for it, zero to sixteen
/// (the codec's `zid_len` and its bound), held inline with their length.
///
/// The form [`crate::session_zid::SessionZid`] gives a session's own zid, for a value that may be
/// shorter: a timestamp's id may come from any peer and the hint's `Default` has none. It reads as
/// the byte slice it holds (`Deref<Target = [u8]>`), so a caller that passes it on as `&[u8]`
/// needs no conversion, and it compares equal to the same bytes in a slice, an array or a `Vec`.
/// The bytes past the length are always zero, which is what makes the derived equality and hash the
/// equality and hash of the ids. Making one holds nothing on the heap: a put that carries a
/// timestamp copies sixteen bytes and a length.
#[derive(Clone, PartialEq, Eq, Hash, Default)]
pub struct TimestampZid {
    bytes: [u8; crate::session_zid::ZID_MAX],
    len: u8,
}

impl TimestampZid {
    /// The id `src` spells, or `None` past sixteen bytes, which no zenoh id is and no timestamp
    /// on the wire can carry.
    pub fn new(src: &[u8]) -> Option<Self> {
        let mut bytes = [0u8; crate::session_zid::ZID_MAX];
        bytes.get_mut(..src.len())?.copy_from_slice(src);
        Some(Self {
            bytes,
            len: u8::try_from(src.len()).ok()?,
        })
    }

    /// The id whose sixteen bytes on the wire at its widest are `bytes`: its high zero bytes are no
    /// part of it, as [`canonical_zid`](crate::credential_identity::canonical_zid) reads them, so
    /// the id of no set bit is the empty one.
    pub fn of_padded(bytes: [u8; crate::session_zid::ZID_MAX]) -> Self {
        let unset = u128::from_le_bytes(bytes).leading_zeros() / u8::BITS;
        Self {
            bytes,
            len: (u128::BITS / u8::BITS).saturating_sub(unset) as u8,
        }
    }

    /// The bytes the wire carries.
    pub fn as_slice(&self) -> &[u8] {
        // The length is at most the buffer's where it is set; read clamped, the lookup has no
        // other arm to link.
        let len = usize::from(self.len).min(crate::session_zid::ZID_MAX);
        self.bytes.get(..len).unwrap_or(&[])
    }

    /// Whether the id names a clock, as [`names_a_clock`] judges its bytes: those past its length
    /// are zero, so the sixteen are read as one word, which is less code than the call.
    pub fn names_a_clock(&self) -> bool {
        u128::from_ne_bytes(self.bytes) != 0
    }

    /// The entity `eid` of the session this id names; `None` for the empty id, which names none.
    pub fn entity(&self, eid: u32) -> Option<EntityGlobalId> {
        EntityGlobalId::of_padded(self.bytes, self.len, eid)
    }
}

impl core::ops::Deref for TimestampZid {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl AsRef<[u8]> for TimestampZid {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl core::fmt::Debug for TimestampZid {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(self.as_slice(), f)
    }
}

impl From<crate::session_zid::SessionZid> for TimestampZid {
    /// A session's zid is one to sixteen bytes, so it is always a timestamp's id.
    fn from(zid: crate::session_zid::SessionZid) -> Self {
        Self {
            bytes: zid.to_padded(),
            len: zid.as_slice().len() as u8,
        }
    }
}

impl PartialEq<[u8]> for TimestampZid {
    fn eq(&self, other: &[u8]) -> bool {
        self.as_slice() == other
    }
}

impl PartialEq<&[u8]> for TimestampZid {
    fn eq(&self, other: &&[u8]) -> bool {
        self.as_slice() == *other
    }
}

impl<const N: usize> PartialEq<[u8; N]> for TimestampZid {
    fn eq(&self, other: &[u8; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<const N: usize> PartialEq<&[u8; N]> for TimestampZid {
    fn eq(&self, other: &&[u8; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

#[cfg(feature = "alloc")]
impl PartialEq<Vec<u8>> for TimestampZid {
    fn eq(&self, other: &Vec<u8>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

#[cfg(feature = "alloc")]
impl PartialEq<TimestampZid> for Vec<u8> {
    fn eq(&self, other: &TimestampZid) -> bool {
        self.as_slice() == other.as_slice()
    }
}

/// Application-level mirror of [`wz_codecs::timestamp::Timestamp`].
///
/// SCE-emitted codec structs intentionally derive only `Default` so the
/// codec layer can stay generation-policy-uniform (`Clone` / `Debug` /
/// `PartialEq` are application surfaces, not codec ones — see
/// `crates/wz-runtime-tokio/src/reply.rs` ~286-305 for the established
/// wz pattern of wrapping codec struct values into wz-owned mirrors).
/// `TimestampHint` is the same shape as the codec `Timestamp` (NTP64
/// time word + Zenoh ID bytes) but wz-owned, so it carries the
/// `Clone`/`Debug`/`PartialEq` derives a `Sample` field reasonably
/// needs.
///
/// The id is held inline ([`TimestampZid`]), so a timestamp is a value of fixed size with nothing
/// on the heap; one whose id is longer than sixteen bytes cannot be made ([`Self::new`]). The
/// per-session slot profile reads a timestamp where its frame lies, through the codec's borrowed
/// view.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct TimestampHint {
    /// NTP64 time word. zenoh-pico mirror: `_z_timestamp_t._time`.
    pub time: u64,
    /// Zenoh ID prefix bytes, as many as the wire carries (the `zid_len` VLE), no 16-byte
    /// right-pad. zenoh-pico mirror: `_z_timestamp_t._id`.
    pub zid: TimestampZid,
}

#[cfg(feature = "alloc")]
impl TimestampHint {
    /// The timestamp of `time` on the clock `zid` names, or `None` for an id longer than
    /// sixteen bytes, which no timestamp carries.
    pub fn new(time: u64, zid: &[u8]) -> Option<Self> {
        Some(Self {
            time,
            zid: TimestampZid::new(zid)?,
        })
    }

    /// The id's bytes, as many as the wire carries.
    pub fn zid_prefix(&self) -> &[u8] {
        self.zid.as_slice()
    }

    /// Project a decoded codec [`wz_codecs::timestamp::Timestamp`]
    /// into a wz-owned [`TimestampHint`]. The codec holds the zid within the
    /// sixteen bytes a zenoh id has, so the projection keeps every byte; a
    /// longer one, which the codec does not make, is an empty id.
    /// (Generic over the storage profile since R3011: both a received
    /// message's timestamp and a transport one's are projected here.)
    pub fn from_codec<S: wz_codecs::timestamp::TimestampStorage>(
        ts: &wz_codecs::timestamp::TimestampOwned<S>,
    ) -> Self {
        Self {
            time: ts.time,
            zid: TimestampZid::new(ts.zid.as_bytes().into_inner().as_slice()).unwrap_or_default(),
        }
    }

    /// [`Self::from_codec`] over the timestamp as it is decoded, where its
    /// frame lies: the same two fields, so a Put delivered in place reports
    /// the timestamp its owned projection would.
    pub fn from_view(ts: &wz_codecs::lent::Timestamp<'_>) -> Self {
        Self {
            time: ts.time,
            zid: TimestampZid::new(&ts.zid).unwrap_or_default(),
        }
    }

    /// R233 — inverse of `from_codec`: produce a fresh codec
    /// [`wz_codecs::timestamp::Timestamp`] from a wz-side hint so
    /// the publish wire branch can attach a caller-set timestamp to
    /// an outbound `MsgPut`/`MsgDel`. Mirrors the same byte-level
    /// shape (NTP64 `time` word + variable-length `zid` prefix).
    ///
    /// `LengthOutOfRange` for an id that names no clock ([`TimestampZid::names_a_clock`]), and for
    /// one the codec cannot hold, which a hint made by [`Self::new`] never has.
    pub fn to_codec(&self) -> Result<wz_codecs::lent::Timestamp<'_>, CodecError> {
        if !self.zid.names_a_clock() {
            return Err(CodecError::LengthOutOfRange);
        }
        Ok(wz_codecs::lent::Timestamp {
            time: self.time,
            zid_len: self.zid.len() as u64,
            zid: Bounded::try_from(self.zid.as_slice())?,
        })
    }
}

/// A data message's timestamp as a `wz::routing` line names it: the NTP64 time in hex and the
/// stamping node's zid as zenoh prints it (`<time>/<zid>`), or `none`. Upstream's regions tests
/// judge a duplicate delivery by this pair (`unique_timestamps`), so a router's egress lines,
/// its boundary decisions and a peer's receptions name one message by it. Formatted only when a
/// line is written.
#[cfg(feature = "alloc")]
pub struct TimestampText<'a>(pub Option<&'a TimestampHint>);

#[cfg(feature = "alloc")]
impl core::fmt::Display for TimestampText<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            Some(ts) => write!(
                f,
                "{:016x}/{}",
                ts.time,
                crate::zid_hex::zid_to_zenoh_hex(&ts.zid)
            ),
            None => f.write_str("none"),
        }
    }
}

/// The uhlc-faithful ordering key for a timestamp: `(time, zid-as-16-byte
/// little-endian array)`. The SSOT every `alloc` consumer compares on —
/// the storage newer-wins gate ([`timestamp_strictly_newer`]), the storage
/// version-list sort (the storage plane's `storage_history`), and (R311y73+) the
/// ext-pubsub advanced-subscriber timestamped-dedup path — so one place
/// encodes uhlc's `Timestamp` `Ord` contract. R311y73 lifted it here next
/// to its subject [`TimestampHint`] out of the `storage-backend`-gated
/// `storage_state` (the `crate::zid_hex` precedent: a shared recipe must
/// not be trapped behind one consumer's feature gate).
///
/// uhlc's `Timestamp` derives `Ord` over `(time: NTP64, id: ID)`
/// (`uhlc-0.8.1/src/timestamp.rs:33-38`), and `ID` is a `[u8; 16]`
/// (`#[repr(transparent)]`, `uhlc-0.8.2/src/id.rs`
/// @ `pub struct ID([u8; ID::MAX_SIZE]);`) holding the id's FULL
/// little-endian bytes, zero-padded — so uhlc compares the whole 16-byte
/// array. wz's wire/[`TimestampHint`] `zid` is the same LE bytes but
/// length-TRIMMED (zenoh-pico `_z_id_len` drops trailing zero high bytes).
/// Comparing the trimmed `Vec`s lexicographically diverges from uhlc for a
/// non-canonically-encoded zid (a peer's, or a carelessly chosen
/// `local_zid`): the dropped high bytes are NOT guaranteed zero in general,
/// so a shorter zid is not always uhlc-less-than a longer one. Zero-padding
/// both to the full 16-byte array before comparison reproduces uhlc's
/// answer exactly (the trimmed bytes are the LE prefix; the pad supplies
/// the zero high bytes uhlc compares against). A zid longer than 16 (a
/// malformed input) is truncated to 16 — uhlc ids are exactly 16 bytes.
#[cfg(feature = "alloc")]
pub fn timestamp_order_key(ts: &TimestampHint) -> (u64, [u8; 16]) {
    (ts.time, crate::zid_hex::zid_to_le_array(&ts.zid))
}

/// Whether timestamp `a` is *strictly newer* than `b`, by the uhlc
/// `Timestamp` `Ord` semantic — `(time, 16-byte LE id)` lexicographic (see
/// `timestamp_order_key`). The single comparison the storage newer-wins
/// gate keys off.
#[cfg(feature = "alloc")]
// Out of line: each newer-wins gate inlined both order keys and their comparison.
#[inline(never)]
pub fn timestamp_strictly_newer(a: &TimestampHint, b: &TimestampHint) -> bool {
    timestamp_order_key(a) > timestamp_order_key(b)
}

/// Application-level mirror of [`wz_codecs::encoding::Encoding`].
///
/// Same `Clone`-vs-codec rationale as [`TimestampHint`]. The wz wrapper
/// preserves the zenoh-pico `_z_encoding_t` semantic decomposition: a
/// VLE-packed id word whose low bit gates an optional schema.
///
/// The heap profile's value (`schema` is owned bytes); the slot profile reads an
/// encoding where its frame lies.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct EncodingHint {
    /// VLE-encoded id word. The low bit (`packed_id & 0x1`) signals
    /// whether a schema string follows on the wire. zenoh-pico mirror:
    /// `_z_encoding_t._id` (packed shape per RFC §5.B `encoding`
    /// codec).
    pub packed_id: u32,
    /// The schema's bytes. Present iff the codec decoded a non-empty schema
    /// (i.e. `packed_id & 0x1 == 1` and the inline `<u8;z8>` block parsed).
    ///
    /// Bytes, not text: upstream holds the schema as a byte slice and reads it
    /// without a UTF-8 check (`commons/zenoh-protocol/src/core/encoding.rs` @
    /// `pub schema: Option<ZSlice>,`), so a schema that is not UTF-8 is carried
    /// through a session as it came. Each API preset decides how it shows one
    /// ([`crate::encoding_hint`]).
    pub schema: Option<alloc::vec::Vec<u8>>,
}

#[cfg(feature = "alloc")]
impl EncodingHint {
    /// Project a decoded codec [`wz_codecs::encoding::Encoding`] into
    /// a wz-owned [`EncodingHint`].
    pub fn from_codec<S: wz_codecs::encoding::EncodingStorage>(
        encoding: &wz_codecs::encoding::EncodingOwned<S>,
    ) -> Self {
        Self {
            packed_id: encoding.packed_id,
            // The codec holds the schema in its profile's byte container
            // within the schema's bound; copy it into this AP hint's alloc
            // `Option<Vec<u8>>` at the projection boundary.
            schema: encoding
                .schema
                .as_option()
                .map(|s| s.as_bytes().into_inner().as_slice().to_vec()),
        }
    }

    /// The owned hint of an encoding read where it lies, as a record holds it: its packed id and
    /// its schema's bytes, the schema copied ([`EncodingRef::to_hint`]).
    pub fn of((packed_id, schema): (u32, Option<&[u8]>)) -> Self {
        EncodingRef { packed_id, schema }.to_hint()
    }

    /// The schema as text, when it is UTF-8; `None` when there is none or it
    /// is not UTF-8. For a reader that can only show text and says so when it
    /// cannot (a capture row writes `schema_hex` then).
    pub fn schema_text(&self) -> Option<&str> {
        self.schema
            .as_deref()
            .and_then(|s| core::str::from_utf8(s).ok())
    }

    /// [`Self::from_codec`] over the encoding as it is decoded, where its frame
    /// lies: a Put delivered in place reports the encoding its owned projection
    /// would. Only a schema is copied; an encoding that names none costs nothing.
    pub fn from_view(encoding: &wz_codecs::lent::Encoding<'_>) -> Self {
        Self {
            packed_id: encoding.packed_id,
            schema: encoding.schema.as_option().map(|s| s.inner().to_vec()),
        }
    }

    /// R233 — inverse of `from_codec`: produce a fresh codec
    /// [`wz_codecs::encoding::Encoding`] from a wz-side hint so the
    /// publish wire branch can attach a caller-set encoding to an
    /// outbound `MsgPut`. The codec `Encoding` decides whether to
    /// emit a schema string based on `packed_id & 0x1` and a
    /// non-empty `schema`; the hint preserves both fields verbatim.
    ///
    /// `LengthOutOfRange` for a schema past the `u8` length the protocol
    /// reads it with: the codec holds the schema within that bound, so such
    /// an encoding has no frame.
    pub fn to_codec(&self) -> Result<wz_codecs::lent::Encoding<'_>, CodecError> {
        self.view().to_codec()
    }

    /// This encoding read where it lies, as a publish carries it.
    pub fn view(&self) -> EncodingRef<'_> {
        EncodingRef {
            packed_id: self.packed_id,
            schema: self.schema.as_deref(),
        }
    }
}

/// An encoding read where its bytes lie: the packed wire word and the schema, borrowed from what
/// holds them (an `EncodingHint`, a [`BoundedEncoding`], an object of a C ABI). A publish
/// carries one of these, so the encoding it sends is copied nowhere on the way to the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct EncodingRef<'a> {
    /// The packed wire word, as `EncodingHint::packed_id`.
    pub packed_id: u32,
    /// The schema's bytes, as `EncodingHint::schema`.
    pub schema: Option<&'a [u8]>,
}

/// The encoding a hint holds, read where it holds it: what an answer that names an owned hint
/// carries ([`crate::query_sink::AnswerParts`]).
#[cfg(feature = "alloc")]
impl<'a> From<&'a EncodingHint> for EncodingRef<'a> {
    fn from(hint: &'a EncodingHint) -> Self {
        hint.view()
    }
}

impl<'a> EncodingRef<'a> {
    /// The encoding `hint` holds, read where it holds it.
    #[cfg(feature = "alloc")]
    pub fn of(hint: &'a EncodingHint) -> Self {
        hint.view()
    }

    /// A hint of its own with this encoding, the schema copied.
    #[cfg(feature = "alloc")]
    pub fn to_hint(self) -> EncodingHint {
        EncodingHint {
            packed_id: self.packed_id,
            schema: self.schema.map(<[u8]>::to_vec),
        }
    }

    /// The codec's encoding over these bytes, as [`EncodingHint::to_codec`] makes it.
    ///
    /// `LengthOutOfRange` for a schema past the `u8` length the protocol reads it with.
    #[cfg(feature = "alloc")]
    pub fn to_codec(self) -> Result<wz_codecs::lent::Encoding<'a>, CodecError> {
        let schema_len = self.schema.map(|s| s.len() as u64);
        let schema = self.schema.map(Bounded::try_from).transpose()?;
        Ok(wz_codecs::lent::Encoding {
            packed_id: self.packed_id,
            schema_len: schema_len.into(),
            schema: schema.into(),
        })
    }
}

/// An encoding options carry: read where a holder keeps it for as long as the call runs, or the
/// options' own, which options kept past the call they were made for hold.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CarriedEncoding<'a> {
    /// Read where its holder keeps it: nothing is copied for the call.
    Lent(EncodingRef<'a>),
    /// The options' own.
    Owned(EncodingHint),
}

#[cfg(feature = "alloc")]
impl CarriedEncoding<'_> {
    /// The encoding, read where it lies.
    pub fn view(&self) -> EncodingRef<'_> {
        match self {
            Self::Lent(encoding) => *encoding,
            Self::Owned(encoding) => encoding.view(),
        }
    }

    /// The encoding as a hint of its own: a lent one copied, an owned one moved.
    pub fn into_hint(self) -> EncodingHint {
        match self {
            Self::Lent(encoding) => encoding.to_hint(),
            Self::Owned(encoding) => encoding,
        }
    }

    /// The encoding as options kept past their call hold it: a lent one copied.
    pub fn into_owned(self) -> CarriedEncoding<'static> {
        match self {
            Self::Lent(encoding) => CarriedEncoding::Owned(encoding.to_hint()),
            Self::Owned(encoding) => CarriedEncoding::Owned(encoding),
        }
    }
}

// The protocol writes a schema's length in one byte, so no message carries a longer one, and a
// kept encoding holds its length in one.
const _: () = assert!(
    crate::caps::MAX_ENCODING_SCHEMA_BYTES <= u8::MAX as usize,
    "MAX_ENCODING_SCHEMA_BYTES is past the longest schema a message carries"
);

/// An encoding kept to be sent later, its schema in room of its own of
/// [`crate::caps::MAX_ENCODING_SCHEMA_BYTES`] bytes: what a place that holds an encoding past the
/// call that named it keeps, so that keeping one takes no allocation. A longer schema is refused
/// when it is kept ([`Self::of`]), never cut short.
///
/// The schema's room lies last and is read as a value ([`crate::bounded::room`]), so the fields
/// before it lie at the same offsets and its code is one body for every
/// `MAX_ENCODING_SCHEMA_BYTES` (R4800).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct BoundedEncoding {
    packed_id: u32,
    /// The schema's length, `None` for an encoding that carries none (an empty schema is one).
    len: Option<u8>,
    /// The schema's bytes, then zeros.
    schema: [u8; crate::caps::MAX_ENCODING_SCHEMA_BYTES],
}

/// Why an encoding was not kept: its schema is longer than the room a kept one has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemaPastBound {
    /// The schema's length, in bytes.
    pub len: usize,
}

impl BoundedEncoding {
    /// A kept copy of `encoding`, or the refusal of a schema longer than
    /// [`crate::caps::MAX_ENCODING_SCHEMA_BYTES`].
    pub fn of(encoding: EncodingRef<'_>) -> Result<Self, SchemaPastBound> {
        Self::write_into(&mut core::mem::MaybeUninit::uninit(), encoding).copied()
    }

    /// A kept copy of `encoding` written where `room` lies, over whatever kept encoding it held,
    /// so that a holder of a large place keeps one without a copy made on the stack first. A schema
    /// longer than [`crate::caps::MAX_ENCODING_SCHEMA_BYTES`] is refused before anything is
    /// written, so the room keeps what it held.
    pub fn write_into<'room>(
        room: &'room mut core::mem::MaybeUninit<Self>,
        encoding: EncodingRef<'_>,
    ) -> Result<&'room mut Self, SchemaPastBound> {
        let bytes = encoding.schema.unwrap_or_default();
        let past = SchemaPastBound { len: bytes.len() };
        let bound = crate::bounded::room::<{ crate::caps::MAX_ENCODING_SCHEMA_BYTES }>();
        if bytes.len() > bound {
            return Err(past);
        }
        let len = u8::try_from(bytes.len()).map_err(|_| past)?;
        let at = room.as_mut_ptr();
        // Only the bytes past the schema are cleared: a write of the whole room is a write of the
        // build's length, which the compiler lays out apart for each length, where a write of the
        // schema's run-time length is one body for all.
        // SAFETY: `at` is valid for writes of a kept encoding, borrowed through `room`. Each field
        // is written once through a pointer to it, the schema's room as the schema's bytes and then
        // zeros to its end, which the check above holds within the room: the room then holds a whole
        // kept encoding.
        unsafe {
            core::ptr::addr_of_mut!((*at).packed_id).write(encoding.packed_id);
            core::ptr::addr_of_mut!((*at).len).write(encoding.schema.map(|_| len));
            let schema = core::ptr::addr_of_mut!((*at).schema).cast::<u8>();
            schema.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            schema
                .add(bytes.len())
                .write_bytes(0, bound.wrapping_sub(bytes.len()));
            Ok(room.assume_init_mut())
        }
    }

    /// The kept encoding, read where it lies.
    pub fn view(&self) -> EncodingRef<'_> {
        EncodingRef {
            packed_id: self.packed_id,
            // SAFETY: `len` was written by `write_into` with a schema it held within the room, so
            // the first `len` bytes lie in `schema`; read without a compare with the room, which
            // would be the build's length in the code.
            schema: self.len.map(|len| unsafe {
                core::slice::from_raw_parts(self.schema.as_ptr(), usize::from(len))
            }),
        }
    }
}

// R311gb-2 — `SampleKind` hoisted to the unconditional `crate::sample_kind`
// module so the no-alloc `sink::SampleRef` record can name it on
// every profile. Re-exported here so existing `crate::sample::SampleKind`
// paths (and this module's `Sample` field type) are unaffected.
pub use crate::sample_kind::SampleKind;

/// QoS metadata extracted from the Push outer extension chain.
///
/// zenoh-pico mirror: `_z_qos_t { uint8_t _val; }`
/// (`vendor/zenoh-pico/include/zenoh-pico/protocol/core.h` 193-195) — a
/// single byte carrying priority (3-bit) + congestion control (1-bit) +
/// express (1-bit) packed alongside reserved bits. The raw byte is
/// preserved so future helpers can surface individual bit fields without
/// the dispatcher committing to a particular decomposition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct QosLevel {
    /// Raw QoS byte (zenoh-pico `_z_qos_t._val`).
    pub raw: u8,
}

/// `bit` when `set`, and no bit otherwise: a flag of a packed byte.
const fn bit_if(set: bool, bit: u8) -> u8 {
    if set {
        bit
    } else {
        0
    }
}

impl QosLevel {
    /// Construct from the raw QoS byte (typically `(ExtZint.value as u8)`
    /// after the dispatcher has located the matching `ExtEntry`).
    pub fn from_raw(raw: u8) -> Self {
        Self { raw }
    }

    /// R311y255 — the `_z_n_qos_create` bit positions, named ONCE
    /// (`vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/network.h`
    /// 84-89). Every packer, unpacker and per-field merge setter below is
    /// expressed in terms of these three, so the layout is stated in exactly one
    /// place. Before y255 the masks were also open-coded at the `PublishOptions`
    /// setter (`& !0x07`), which quietly falsified [`Self::from_parts`]'s own
    /// "the layout lives once" claim; that setter now delegates here.
    const PRIORITY_MASK: u8 = 0x07; // bits 0-2
    const NODROP_BIT: u8 = 1 << 3; // bit 3 — set when congestion == Block
    const EXPRESS_BIT: u8 = 1 << 4; // bit 4
                                    // R2946 (open-debt item 403) — bit 5, upstream's `QoSType::F_FLAG`: set
                                    // when congestion == BlockFirst, with `nodrop` clear. zenoh-pico has no
                                    // such bit (its `_z_n_qos_create` stops at bit 4), which is where the
                                    // two-bit reading this layout used to state came from.
    const BLOCK_FIRST_BIT: u8 = 1 << 5;

    /// Express flag (zenoh-pico `_Z_N_QOS_IS_EXPRESS_FLAG = 1 << 4`,
    /// `vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/network.h`
    /// 82).
    pub const fn is_express(&self) -> bool {
        (self.raw & Self::EXPRESS_BIT) != 0
    }

    /// R311y255 — decode the congestion-control sub-field (the `nodrop` bit 3)
    /// into the typed [`crate::qos::CongestionControl`]. The unpack twin of
    /// [`Self::with_congestion`], and the congestion sibling of
    /// [`Self::priority`] / [`Self::is_express`] — the three unpackers now cover
    /// all three packed sub-fields.
    ///
    /// R2946 — the sub-field is TWO bits (`nodrop` and block-first), decoded by
    /// [`crate::qos::CongestionControl::from_flags`] as upstream decodes them.
    pub const fn congestion(&self) -> crate::qos::CongestionControl {
        crate::qos::CongestionControl::from_flags(
            (self.raw & Self::NODROP_BIT) != 0,
            (self.raw & Self::BLOCK_FIRST_BIT) != 0,
        )
    }

    /// R311y255 — merge a typed [`crate::qos::Priority`] into the priority
    /// sub-field (low 3 bits), PRESERVING the congestion + express bits. The
    /// per-field merge setter the `PublishOptions` / `Sample` QoS knobs delegate
    /// to, so no consumer re-derives the mask.
    pub const fn with_priority(self, priority: crate::qos::Priority) -> Self {
        Self {
            raw: (self.raw & !Self::PRIORITY_MASK) | priority.wire_byte(),
        }
    }

    /// R311y255 — merge a typed [`crate::qos::CongestionControl`] into the
    /// `nodrop` bit (3), PRESERVING the priority + express bits.
    ///
    /// R2946 — and the block-first bit (5): both congestion flags are cleared
    /// and the one the strategy names is set, as upstream's
    /// `set_congestion_control` does, so re-stamping `Block` over a
    /// `BlockFirst` byte cannot leave both set.
    pub const fn with_congestion(self, congestion: crate::qos::CongestionControl) -> Self {
        Self {
            raw: (self.raw & !(Self::NODROP_BIT | Self::BLOCK_FIRST_BIT))
                | bit_if(congestion.nodrop_flag(), Self::NODROP_BIT)
                | bit_if(congestion.block_first_flag(), Self::BLOCK_FIRST_BIT),
        }
    }

    /// R311y255 — merge the express flag into bit 4, PRESERVING the priority +
    /// congestion bits. The pack twin of [`Self::is_express`].
    pub const fn with_express(self, express: bool) -> Self {
        Self {
            raw: (self.raw & !Self::EXPRESS_BIT) | bit_if(express, Self::EXPRESS_BIT),
        }
    }

    /// R311y226 — pack a typed `(priority, congestion, express)` triple
    /// into the single QoS byte. The SOLE packer for the
    /// `_z_n_qos_create` bit layout
    /// (`vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/network.h`
    /// 84-89): `priority` in the low 3 bits, `nodrop`
    /// (`congestion == Block`) at bit 3, `express` at bit 4. zenoh
    /// `QoSType::new` packs the identical layout
    /// (`commons/zenoh-protocol/src/network/mod.rs`).
    /// `crate::request_build::RequestQueryBuilder::request_qos_typed`
    /// delegates here so the layout lives once (no drift between the
    /// Push-side and Request-side QoS setters).
    ///
    /// R311y255 — now COMPOSED from the three per-field merge setters above
    /// rather than restating the shifts, so "the layout lives once" is
    /// structurally true rather than a comment asking to be believed.
    pub const fn from_parts(
        priority: crate::qos::Priority,
        congestion: crate::qos::CongestionControl,
        express: bool,
    ) -> Self {
        Self { raw: 0 }
            .with_priority(priority)
            .with_congestion(congestion)
            .with_express(express)
    }

    /// R311y226 — the wire-DEFAULT QoS byte: priority `Data` (5),
    /// `Drop` congestion, no express, so `raw == 0x05`
    /// (`_Z_N_QOS_DEFAULT._val = 5`,
    /// `vendor/zenoh-pico/src/protocol/definitions/network.c` 22). The
    /// named sentinel the Push outer-ext encoder suppresses against
    /// (`build_push_outer_extensions`) — NOT the derived
    /// [`QosLevel::default`] (`raw 0` = `Control`), which would mis-gate
    /// a genuine DEFAULT publish.
    pub const DEFAULT: QosLevel = Self::from_parts(
        crate::qos::Priority::DEFAULT,
        crate::qos::CongestionControl::Drop,
        false,
    );

    /// The QoS a query is asked at when its asker states none: data priority, not express, and
    /// [`CongestionControl::DEFAULT_REQUEST`](crate::qos::CongestionControl::DEFAULT_REQUEST).
    /// zenoh's is `QoSType::REQUEST` (`commons/zenoh-protocol/src/network/mod.rs` @
    /// `Self::new(Priority::DEFAULT, CongestionControl::DEFAULT_REQUEST, false);`); zenoh-pico's
    /// `z_get_options_default` writes `Z_PRIORITY_DEFAULT` and no express beside it
    /// (`vendor/zenoh-pico/src/api/api.c` @ `options->priority = Z_PRIORITY_DEFAULT;`). A put's
    /// default drops ([`Self::DEFAULT`]), which is why a default query carries the QoS extension
    /// where a default put does not.
    pub const REQUEST: QosLevel = Self::from_parts(
        crate::qos::Priority::DEFAULT,
        crate::qos::CongestionControl::DEFAULT_REQUEST,
        false,
    );

    /// R311y226 — decode the priority sub-field (low 3 bits) into the
    /// typed [`crate::qos::Priority`]. The unpack twin of
    /// [`Self::from_parts`]; mirrors zenoh-pico `_z_n_qos_get_priority`
    /// (`network.h` 90-92) which masks `& 0x07` with NO Control guard,
    /// so a `Control` (0) band surfaces as-is (pico-faithful; zenoh-Rust
    /// instead collapses `Control` to `Data` at its app-`Priority`
    /// boundary — a NAMED divergence, wz mirrors pico here).
    pub const fn priority(&self) -> crate::qos::Priority {
        crate::qos::Priority::from_wire(self.raw & Self::PRIORITY_MASK)
    }
}

/// Source identification for a Sample.
///
/// zenoh-pico mirror:
/// `_z_source_info_t { _z_entity_global_id_t _source_id; uint32_t _source_sn; }`
/// where `_z_entity_global_id_t = { _z_id_t zid; uint32_t eid; }` and
/// `_z_id_t` is a 16-byte Zenoh identifier (right-zero-padded when the
/// effective length is shorter; the wire transmits only the prefix).
///
/// R231 — `zid_len` carries the effective prefix length (1..=16) so the
/// wire-form `(zidlen - 1)` header nibble round-trips and self-echo
/// dedup can compare against an arbitrary-length `own_zid` without
/// ambiguity (a 4-byte own_zid coincidentally matching the first 4
/// bytes of an 8-byte peer zid would otherwise false-positive). The
/// `Default` impl produces `zid_len = 0` as a sentinel for "no source
/// info" — any value outside `1..=16` should be treated by consumers
/// as an absence-of-source, not a 0-byte zid.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct SourceInfo {
    /// Source Zenoh ID, right-zero-padded to 16 bytes. zenoh-pico
    /// mirror: `_z_id_t.id[16]`. Only the first `zid_len` bytes are
    /// semantically meaningful.
    pub zid: [u8; 16],
    /// Effective length of `zid` in bytes (1..=16 for a valid record;
    /// 0 marks the `Default::default()` sentinel). Mirrors the wire
    /// header's `(zidlen - 1)` high nibble via `zid_len = nibble + 1`.
    pub zid_len: u8,
    /// Source entity ID. zenoh-pico mirror: `_z_entity_global_id_t.eid`.
    pub eid: u32,
    /// Source sequence number. zenoh-pico mirror:
    /// `_z_source_info_t._source_sn`.
    pub sn: u32,
}

impl SourceInfo {
    /// Construct a `SourceInfo` from a variable-length zid prefix plus
    /// the entity id + sequence number. Right-zero-pads the zid into
    /// the fixed 16-byte buffer and records the effective length.
    ///
    /// Panics if `zid_bytes.len()` is outside `1..=16` (the zenoh-pico
    /// `_Z_ID_LENGTH = 16` wire constraint matches the high-nibble
    /// `(zidlen - 1)` encoding range).
    pub fn new(zid_bytes: &[u8], eid: u32, sn: u32) -> Self {
        assert!(
            (1..=16).contains(&zid_bytes.len()),
            "SourceInfo::new requires zid length 1..=16 \
             (zenoh-pico _Z_ID_LENGTH wire constraint)"
        );
        let mut zid = [0u8; 16];
        if let Some(into) = zid.get_mut(..zid_bytes.len()) {
            into.copy_from_slice(zid_bytes);
        }
        Self {
            zid,
            zid_len: zid_bytes.len() as u8,
            eid,
            sn,
        }
    }

    /// The `SourceInfo` of a zid held in the sixteen bytes a zenoh id has, as pico's `_z_id_t`
    /// holds one, zero tail included: every byte is kept, so the length is the array's and there
    /// is no length to refuse.
    pub fn of_padded(zid: [u8; 16], eid: u32, sn: u32) -> Self {
        Self {
            zid,
            zid_len: 16,
            eid,
            sn,
        }
    }

    /// Borrow the meaningful zid prefix (the first `zid_len` bytes of
    /// the padded buffer). Returns an empty slice when `zid_len` is
    /// outside the valid `1..=16` range (i.e. the `Default::default()`
    /// sentinel or an invalid record) so callers performing equality
    /// checks against an `own_zid` slice cannot accidentally match the
    /// all-zero default.
    pub fn zid_prefix(&self) -> &[u8] {
        // A length past the buffer has no prefix, and a length of 0 is the empty one.
        self.zid.get(..usize::from(self.zid_len)).unwrap_or(&[])
    }

    /// The `(zid, eid)` half of this record as ONE value — upstream's
    /// `zenoh/src/api/sample.rs` @ `pub fn source_id(&self) -> &EntityGlobalId {`,
    /// the identity the sequence number is attached to.
    ///
    /// `None` for the `Default` sentinel (and any record whose `zid_len` is
    /// outside `1..=16`), because [`EntityGlobalId`] cannot represent an
    /// absent source: a zero-length zid is "no source info" here, not an
    /// identity to key on.
    pub fn source_id(&self) -> Option<EntityGlobalId> {
        EntityGlobalId::of_padded(self.zid, self.zid_len, self.eid)
    }

    /// This source info read where it lies, as a sample's record carries it.
    pub fn view(&self) -> SourceRef<'_> {
        SourceRef {
            zid: self.zid_prefix(),
            eid: self.eid,
            sn: self.sn,
        }
    }
}

/// A source info read where its bytes lie: the zid borrowed from what holds it (a frame, a
/// [`SourceInfo`]), the two numbers by value. A sample handed to a subscriber carries one of these,
/// so the source of a message is copied by a holder that keeps it alone ([`Self::to_info`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SourceRef<'a> {
    /// The zid's bytes, as [`SourceInfo::zid_prefix`]: 1 to 16 of them off the wire.
    pub zid: &'a [u8],
    /// The entity id, as [`SourceInfo::eid`].
    pub eid: u32,
    /// The sequence number, as [`SourceInfo::sn`].
    pub sn: u32,
}

impl SourceRef<'_> {
    /// The identity the number is attached to, as [`SourceInfo::source_id`]; `None` for a zid that
    /// is not 1 to 16 bytes.
    pub fn source_id(self) -> Option<EntityGlobalId> {
        EntityGlobalId::new(self.zid, self.eid)
    }

    /// A source info of its own with this source, the zid copied: what each holder that keeps a
    /// sample past its callback makes of it.
    pub fn to_info(self) -> SourceInfo {
        let mut zid = [0u8; 16];
        let prefix = self.zid.get(..zid.len()).unwrap_or(self.zid);
        if let Some(into) = zid.get_mut(..prefix.len()) {
            into.copy_from_slice(prefix);
        }
        SourceInfo {
            zid,
            zid_len: prefix.len() as u8,
            eid: self.eid,
            sn: self.sn,
        }
    }
}

pub use crate::entity_global_id::EntityGlobalId;

// R226 — Reliability was hoisted to the crate root so the outbound
// driver hint (session_glue::send_*) and the inbound Sample
// classification share a single typed surface. Re-export keeps the
// sample-module path stable for callers that already imported through
// here.
pub use crate::reliability::Reliability;

/// Application-layer view of a single inbound Push record.
///
/// Constructed by `crate::pubsub::SubscriberTable::dispatch_push`
/// from the decoded `Push` + the registry's peer keyexpr table + the
/// matching body's extension chain. Handed to user-registered callbacks
/// by reference.
///
/// The struct is `#[non_exhaustive]` — future rounds can refine the
/// surface without breaking external callers that read existing fields
/// (R311y226 added [`Sample::priority`], a typed [`crate::qos::Priority`]
/// derived from the `QosLevel` qos ext). External construction is via
/// [`Sample::new_put`] / [`Sample::new_del`] plus optional `with_*`
/// setters; intra-crate `dispatch_push` builds the full literal.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Sample {
    /// Resolved keyexpr literal. The peer DECLARE table lookup +
    /// optional suffix concatenation has already been applied by the
    /// dispatcher, so callers see the same string a peer's
    /// `Declare(DeclKexpr)` carries on the wire.
    pub keyexpr: String,
    /// Whether this sample is data ([`SampleKind::Put`]) or a key
    /// deletion ([`SampleKind::Del`]).
    pub kind: SampleKind,
    /// Payload bytes for Put samples; empty for Del.
    ///
    /// The bytes the peer sent, and on an AP build usually the very bytes the
    /// link read them into: a sample off the wire holds a range of the received
    /// frame (see [`RxBytes`]), so cloning it shares that storage and the
    /// storage goes home when the last holder drops. Holding a sample therefore
    /// keeps its frame's storage out of the pool; a caller that keeps samples
    /// for long and wants the storage back copies the bytes out
    /// ([`RxBytes::into_vec`]). Reads go through `Deref` to `[u8]`.
    pub payload: RxBytes,
    /// Body-level timestamp (zenoh-pico `_z_m_push_commons_t._timestamp`,
    /// gated by `_Z_FLAG_Z_P_T` for Put / `_Z_FLAG_Z_D_T` for Del).
    /// `None` when the wire bit was clear. The hint mirrors the codec
    /// timestamp shape with wz-owned `Clone`/`Debug`/`PartialEq`
    /// derives — see [`TimestampHint`] for the wrap rationale.
    pub timestamp: Option<TimestampHint>,
    /// Body-level encoding (zenoh-pico `_z_msg_put_t._encoding`, gated
    /// by `_Z_FLAG_Z_P_E`). `None` on the wire-clear case and on every
    /// Del sample (Del bodies do not carry encoding). The hint mirrors
    /// the codec encoding shape with wz-owned derives — see
    /// [`EncodingHint`] for the wrap rationale.
    pub encoding: Option<EncodingHint>,
    /// QoS extracted from the Push outer extension chain (zenoh-pico
    /// `_Z_MSG_EXT_ENC_ZINT | 0x01`). `None` when no matching extension
    /// was present.
    pub qos: Option<QosLevel>,
    /// Body-level attachment blob (zenoh-pico
    /// `_Z_MSG_EXT_ENC_ZBUF | 0x03` extension). `None` when no matching
    /// extension was present.
    ///
    /// Held as [`payload`](Self::payload) is: a sample off the wire holds a range
    /// of the received frame, so cloning the sample shares that storage and the
    /// storage goes home when the last holder drops. Reads go through `Deref` to
    /// `[u8]`; a caller that keeps the attachment for long and wants the frame's
    /// storage back copies it out ([`RxBytes::into_vec`]).
    pub attachment: Option<RxBytes>,
    /// Body-level source identification (zenoh-pico
    /// `_Z_MSG_EXT_ENC_ZBUF | 0x01` extension). `None` when no matching
    /// extension was present or the ZBuf payload failed source-info
    /// parsing (truncated header / VLE overflow).
    pub source_info: Option<SourceInfo>,
    /// The timestamp stack the message carried (Push extension `0x7`): which points were
    /// instrumented and what the nodes it crossed recorded. `None` for a message that was not
    /// instrumented, and for one whose extension does not decode.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<crate::ts_stack::TsStack>,
    /// Whether the message came in over a link, and so was routed to this node, as against one this
    /// session published itself: the node that delivers a routed message records its own routing
    /// on the timestamp stack, one that did not route it does not.
    #[cfg(feature = "pubsub-ts-stack")]
    pub routed: bool,
    /// Reliability classification from the link/transport layer.
    /// Defaults to [`Reliability::Reliable`] (zenoh-pico
    /// `Z_RELIABILITY_DEFAULT`); transport-context wire-up is an
    /// R226+ follow-up.
    pub reliability: Reliability,
}

#[cfg(feature = "alloc")]
impl Sample {
    /// The sample as the record a subscriber is handed: every part a borrow of this sample, and
    /// the payload and the attachment named as the shared values they are held in, so a keeper
    /// takes a second reference to them rather than a copy.
    pub fn record(&self) -> crate::sink::SampleRef<'_> {
        crate::sink::SampleRef {
            qos: self.qos,
            attachment: self.attachment.as_deref(),
            source_info: self.source_info.as_ref().map(SourceInfo::view),
            timestamp: self
                .timestamp
                .as_ref()
                .map(|timestamp| (timestamp.time, timestamp.zid.as_slice())),
            encoding: self
                .encoding
                .as_ref()
                .map(|encoding| (encoding.packed_id, encoding.schema.as_deref())),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.ts_stack.as_ref(),
            #[cfg(feature = "pubsub-ts-stack")]
            routed: self.routed,
            payload_shared: Some(&self.payload),
            attachment_shared: self.attachment.as_ref(),
            ..crate::sink::SampleRef::new(&self.keyexpr, &self.payload, self.kind, self.reliability)
        }
    }

    /// Keep the sample `record` is: every part copied, or a second reference taken to the storage
    /// a part lies in where the record names it (`payload_shared`, `attachment_shared`). The owned
    /// hints are made from the record's parts.
    pub fn from_record(record: &crate::sink::SampleRef<'_>) -> Self {
        let mut sample = match record.kind {
            SampleKind::Put => Self::new_put_shared(
                record.keyexpr,
                record
                    .payload_shared_owned()
                    .unwrap_or_else(|| RxBytes::from(record.payload.to_vec())),
            ),
            SampleKind::Del => Self::new_del(record.keyexpr),
        };
        sample.reliability = record.reliability;
        sample.timestamp = record
            .timestamp
            .and_then(|(time, zid)| TimestampHint::new(time, zid));
        sample.encoding = record.encoding.map(EncodingHint::of);
        sample.qos = record.qos;
        sample.attachment = record
            .attachment_shared
            .cloned()
            .or_else(|| record.attachment.map(|bytes| RxBytes::from(bytes.to_vec())));
        sample.source_info = record.source_info.map(SourceRef::to_info);
        #[cfg(feature = "pubsub-ts-stack")]
        {
            sample.ts_stack = record.ts_stack.cloned();
            sample.routed = record.routed;
        }
        sample
    }

    /// Construct a `Sample` carrying Put-kind data with default
    /// (`None` / `Reliable`) metadata fields. Chain `with_*` setters to
    /// attach decoded extension values.
    pub fn new_put(keyexpr: impl Into<String>, payload: impl Into<Vec<u8>>) -> Self {
        Self::new_put_shared(keyexpr, RxBytes::from(payload.into()))
    }

    /// [`Self::new_put`] over bytes that are already a frame's range: the
    /// sample holds them as they are, with no copy. What the receive path calls;
    /// [`Self::new_put`] is for bytes the caller owns as a `Vec`.
    pub fn new_put_shared(keyexpr: impl Into<String>, payload: RxBytes) -> Self {
        Self {
            keyexpr: keyexpr.into(),
            kind: SampleKind::Put,
            payload,
            timestamp: None,
            encoding: None,
            qos: None,
            attachment: None,
            source_info: None,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            #[cfg(feature = "pubsub-ts-stack")]
            routed: false,
            reliability: Reliability::default(),
        }
    }

    /// Construct a `Sample` carrying Del-kind notification. Payload
    /// is always empty for Del; metadata fields default to `None` /
    /// `Reliable`.
    pub fn new_del(keyexpr: impl Into<String>) -> Self {
        Self {
            keyexpr: keyexpr.into(),
            kind: SampleKind::Del,
            payload: RxBytes::from(Vec::new()),
            timestamp: None,
            encoding: None,
            qos: None,
            attachment: None,
            source_info: None,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            #[cfg(feature = "pubsub-ts-stack")]
            routed: false,
            reliability: Reliability::default(),
        }
    }

    /// Attach a body-level timestamp.
    pub fn with_timestamp(mut self, ts: TimestampHint) -> Self {
        self.timestamp = Some(ts);
        self
    }

    /// Attach a body-level encoding. Semantically valid for Put only;
    /// Del callers may still call this but the wire decoder never
    /// produces a Del with encoding (and the parity contract reflects
    /// that — Del-with-encoding is a wire-shape that the protocol does
    /// not define).
    pub fn with_encoding(mut self, encoding: EncodingHint) -> Self {
        self.encoding = Some(encoding);
        self
    }

    /// Attach an outer-level QoS value.
    pub fn with_qos(mut self, qos: QosLevel) -> Self {
        self.qos = Some(qos);
        self
    }

    /// Attach the timestamp stack the message carried.
    #[cfg(feature = "pubsub-ts-stack")]
    pub fn with_ts_stack(mut self, ts_stack: crate::ts_stack::TsStack) -> Self {
        self.ts_stack = Some(ts_stack);
        self
    }

    /// Say whether the message came in over a link.
    #[cfg(feature = "pubsub-ts-stack")]
    pub fn with_routed(mut self, routed: bool) -> Self {
        self.routed = routed;
        self
    }

    /// Attach a body-level attachment blob.
    pub fn with_attachment(self, attachment: impl Into<Vec<u8>>) -> Self {
        self.with_attachment_shared(RxBytes::from(attachment.into()))
    }

    /// [`Self::with_attachment`] over bytes that are already a frame's range:
    /// the sample holds them as they are, with no copy. What the receive path
    /// calls, as [`Self::new_put_shared`] is for the payload.
    pub fn with_attachment_shared(mut self, attachment: RxBytes) -> Self {
        self.attachment = Some(attachment);
        self
    }

    /// Attach a body-level source identification.
    pub fn with_source_info(mut self, source_info: SourceInfo) -> Self {
        self.source_info = Some(source_info);
        self
    }

    /// Set the reliability classification. Most callers leave the
    /// `Reliable` default; the setter exists so transport-context
    /// wire-up (R226+) can attach the link-layer value at dispatch
    /// time.
    pub fn with_reliability(mut self, reliability: Reliability) -> Self {
        self.reliability = reliability;
        self
    }

    /// R311y226 — the transport priority the publisher stamped on this
    /// sample, decoded from the Push outer QoS ext ([`QosLevel`]). The
    /// app-observable priority, mirroring zenoh `Sample::priority()`
    /// (`zenoh/src/api/sample.rs`) and zenoh-pico `z_sample_priority`
    /// (`src/api/api.c` 1261) — both read the PER-MESSAGE Push qos, NOT
    /// the transport frame conduit band. `Priority::DEFAULT` (`Data`)
    /// when the sample carries no QoS ext: a plain publish (the encoder
    /// suppresses the DEFAULT byte), or an `off`-subset build where the
    /// ext is neither emitted nor decoded. Always present on `Sample`
    /// (not `pubsub-*`-gated; `crate::qos::Priority` is no_std / always
    /// compiled), matching [`Self::reliability`]'s unconditional access.
    pub fn priority(&self) -> crate::qos::Priority {
        self.qos
            .map_or(crate::qos::Priority::DEFAULT, |q| q.priority())
    }
}

/// Walk an ExtEntry chain and project its QoS ext into a [`QosLevel`]: the
/// last entry of the extension, as every reader of a received chain picks one
/// ([`crate::ext_view::last_by_eid`]). The matching predicate mirrors zenoh-pico's
/// `_Z_EXT_FULL_ID(extension->_header)` switch in
/// `_z_push_decode_ext_cb` (`vendor/zenoh-pico/src/protocol/codec/
/// network.c` 70-93): the QoS is the extension `zextz64!(0x1, false)`, header
/// `0x21` ([`crate::ext_header::network_eid::QOS`]), told by its IDENTITY (the
/// header without the chain flag), as upstream tells it
/// (`commons/zenoh-codec/src/network/push.rs` @ `ext::QoS::ID => {`). The same id
/// with the mandatory bit set (`0x31`) is the transport QoS of a Frame and is an
/// unknown extension here.
///
/// Returns `None` when no extension in the chain has that identity, or when the
/// matching extension's body variant is unexpectedly not `ExtZint` (which the
/// wire decoder would only produce if the upstream catalog drifted).
pub fn extract_qos<S: ExtEntryStorage>(extensions: &[ExtEntryOwned<S>]) -> Option<QosLevel> {
    extract_qos_in(extensions)
}

/// [`extract_qos`] over any chain a reader can ask
/// ([`ExtEntryView`](crate::ext_view::ExtEntryView)): the owned chain, and the
/// chain of a record read where its frame lies, which is what the in-place
/// receive path delivers a Put from. One predicate for both, so the two paths
/// cannot disagree about which extension is the QoS.
///
/// It takes the entries the chain yields, by reference or by value (a chain walked where its
/// frame lies), as [`extract_source_info_in`] does.
pub fn extract_qos_in<E: crate::ext_view::ExtEntryView>(
    extensions: impl IntoIterator<Item = E>,
) -> Option<QosLevel> {
    let value =
        crate::ext_view::last_by_eid_in(extensions, crate::ext_header::network_eid::QOS)?.zint()?;
    Some(QosLevel::from_raw(value as u8))
}

// The attachment ext-chain predicate moved to the `crate::attachment`
// SSOT module (`decode_attachment_ext`) so the Push (this module) and
// Query (`crate::query`) decode paths share one wire predicate. The Push
// dispatch in `crate::pubsub` calls `decode_attachment_ext(.., PUSH)`.

/// Walk an ExtEntry chain and project its source-info ext into a
/// [`SourceInfo`]: the last entry of the extension
/// ([`crate::ext_view::last_by_eid`]). The extension is `zextzbuf!(0x1, false)`, header `0x41`
/// ([`crate::ext_header::body_eid::SOURCE_INFO`]), told by its IDENTITY as
/// upstream tells it (`commons/zenoh-codec/src/zenoh/put.rs` @
/// `ext::SourceInfo::ID => {`); zenoh-pico's
/// `_z_push_body_decode_extensions` case at line 309-313 reads the same
/// extension. The ZBuf payload is then parsed
/// per `_z_source_info_decode` (`vendor/zenoh-pico/src/protocol/codec/
/// message.c` 196-231):
///
/// 1. 1 byte header — high nibble carries `(zidlen - 1)`; low nibble
///    reserved.
/// 2. `zidlen` bytes of zid (right-padded into the 16-byte buffer).
/// 3. VLE-encoded `eid` (rejected when overflow to u32).
/// 4. VLE-encoded `sn` (rejected when overflow to u32).
///
/// Returns `None` on missing extension, on a non-plain-ZBuf body
/// for the matching tuple, or on any parse failure (truncation
/// / overflow / impossible `zidlen`).
///
/// R3044 -- generic over the entry, because a Query's chain holds its own kind of
/// entry and the other messages' chains hold the generic one
/// ([`crate::ext_view`]).
pub fn extract_source_info<E: crate::ext_view::ExtEntryView>(
    extensions: &[E],
) -> Option<SourceInfo> {
    extract_source_info_in(extensions).map(SourceRef::to_info)
}

/// [`extract_source_info`] over the entries a chain yields, by reference or by value (a chain
/// walked where its frame lies), the source read where the entry's bytes lie.
pub fn extract_source_info_in<'c, T: crate::ext_view::ExtEntryBytes<'c>>(
    extensions: impl IntoIterator<Item = T>,
) -> Option<SourceRef<'c>> {
    let ext =
        crate::ext_view::last_by_eid_in(extensions, crate::ext_header::body_eid::SOURCE_INFO)?;
    read_source_info(ext.plain_zbuf_in()?).map(|(source, _)| source)
}

/// The source of the source-info extension a record's view kept (`entry`), known for it already: what
/// [`extract_source_info_in`] answers of the chain it was kept out of, with nothing walked.
pub fn source_info_of_entry<'c>(
    entry: Option<&impl crate::ext_view::ExtEntryBytes<'c>>,
) -> Option<SourceRef<'c>> {
    read_source_info(entry?.plain_zbuf_in()?).map(|(source, _)| source)
}

/// The source the ZBuf payload of a source-info extension says, read where it lies, and the bytes
/// left behind its number.
// Out of line: each reader of a source info inlined the decode of its body.
#[inline(never)]
pub(crate) fn read_source_info(bytes: &[u8]) -> Option<(SourceRef<'_>, &[u8])> {
    let (&header, body) = bytes.split_first()?;
    // zidlen ranges 1..=16 because the header's high nibble is 4 bits.
    let zidlen = usize::from(header >> 4).saturating_add(1);
    let (zid, rest) = body.split_at_checked(zidlen)?;
    let (eid, width) = read_vle_u64(rest)?;
    let rest = rest.get(width..)?;
    let (sn, width) = read_vle_u64(rest)?;
    let source = SourceRef {
        zid,
        eid: u32::try_from(eid).ok()?,
        sn: u32::try_from(sn).ok()?,
    };
    Some((source, rest.get(width..)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    /// A query asked with no QoS stated blocks, at data priority and not express, so its Request
    /// carries the QoS extension. The CONTROL is the wire's default QoS, a put's, which drops.
    /// Turned red by a request default that drops, or one that is the wire's default and so
    /// leaves the extension off.
    #[test]
    fn a_query_asked_with_no_qos_stated_blocks() {
        assert_eq!(
            QosLevel::DEFAULT.congestion(),
            crate::qos::CongestionControl::Drop,
            "CONTROL: the wire's default drops"
        );
        assert_eq!(
            QosLevel::REQUEST.congestion(),
            crate::qos::CongestionControl::DEFAULT_REQUEST
        );
        assert_eq!(
            crate::qos::CongestionControl::DEFAULT_REQUEST,
            crate::qos::CongestionControl::Block
        );
        assert_eq!(QosLevel::REQUEST.priority(), crate::qos::Priority::Data);
        assert!(!QosLevel::REQUEST.is_express());
        assert_ne!(
            QosLevel::REQUEST,
            QosLevel::DEFAULT,
            "the Request carries it"
        );
    }

    /// A kept encoding reads as the one it was made from: no schema, an empty one and one that
    /// fills the room each come back as they went in, the packed word with them.
    #[test]
    fn a_kept_encoding_reads_as_the_one_it_was_made_from() {
        let full = [b's'; crate::caps::MAX_ENCODING_SCHEMA_BYTES];
        for schema in [None, Some(&b""[..]), Some(&full[..])] {
            let made = EncodingRef {
                packed_id: 0x2d,
                schema,
            };
            let kept = BoundedEncoding::of(made).expect("a schema within the room is kept");
            assert_eq!(kept.view(), made);
        }
    }

    /// A schema one byte past the room is refused with its length, not cut short.
    #[test]
    fn a_schema_past_the_room_of_a_kept_encoding_is_refused() {
        let past = [b's'; crate::caps::MAX_ENCODING_SCHEMA_BYTES + 1];
        let refused = BoundedEncoding::of(EncodingRef {
            packed_id: 1,
            schema: Some(&past),
        });
        assert_eq!(
            refused,
            Err(SchemaPastBound {
                len: crate::caps::MAX_ENCODING_SCHEMA_BYTES + 1
            })
        );
    }

    /// A kept encoding written over a longer one reads as the new one alone and is equal to the
    /// one made apart, so no byte of the old schema is left behind it; a schema past the room is
    /// refused with its length, and an encoding of no schema written after reads as none.
    #[test]
    fn a_kept_encoding_written_over_another_is_the_new_one_alone() {
        let mut room = core::mem::MaybeUninit::uninit();
        let first = EncodingRef {
            packed_id: 0x2d,
            schema: Some(&b"a-longer-schema"[..]),
        };
        BoundedEncoding::write_into(&mut room, first).expect("a schema within the room is kept");
        let second = EncodingRef {
            packed_id: 0x2c,
            schema: Some(&b"short"[..]),
        };
        let kept = *BoundedEncoding::write_into(&mut room, second).expect("kept over the first");
        assert_eq!(kept.view(), second);
        assert_eq!(
            Ok(kept),
            BoundedEncoding::of(second),
            "nothing of the first schema is left in the room"
        );
        let past = [b's'; crate::caps::MAX_ENCODING_SCHEMA_BYTES + 1];
        let refused = BoundedEncoding::write_into(
            &mut room,
            EncodingRef {
                packed_id: 1,
                schema: Some(&past),
            },
        );
        assert_eq!(
            refused.err(),
            Some(SchemaPastBound {
                len: crate::caps::MAX_ENCODING_SCHEMA_BYTES + 1
            })
        );
        let none = EncodingRef {
            packed_id: 0x2c,
            schema: None,
        };
        let cleared = *BoundedEncoding::write_into(&mut room, none).expect("no schema is kept");
        assert_eq!(
            cleared,
            BoundedEncoding::of(none).expect("no schema is kept")
        );
        assert_eq!(cleared.view(), none);
    }

    /// A hint read where it lies and copied back is the hint, and its codec form is the one the
    /// view makes. A hint is the heap profile's.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_hint_read_where_it_lies_is_the_hint() {
        let hint = EncodingHint {
            packed_id: 0x0b,
            schema: Some(b"schema/x".to_vec()),
        };
        assert_eq!(hint.view().to_hint(), hint);
        let codec = hint.to_codec().expect("a short schema has a frame");
        assert_eq!(codec.packed_id, 0x0b);
        assert_eq!(codec.schema_len, Some(8).into());
    }

    /// A session's zid makes the same identity the checked constructor does, at both ends
    /// of the range, and a shorter zid with the same leading bytes is another identity.
    #[test]
    fn a_session_zid_names_the_identity_the_checked_constructor_does() {
        use crate::session_zid::SessionZid;
        for bytes in [&[0x0a][..], &[0x0b; 16][..]] {
            let zid = SessionZid::new(bytes).expect("in range");
            assert_eq!(
                EntityGlobalId::of_session(zid, 7),
                EntityGlobalId::new(bytes, 7).expect("in range")
            );
            assert_eq!(EntityGlobalId::of_session(zid, 7).zid(), bytes);
        }
        assert_ne!(
            EntityGlobalId::of_session(SessionZid::from([0x0b; 15]), 7),
            EntityGlobalId::of_session(SessionZid::from([0x0b; 16]), 7)
        );
    }

    /// Two spellings of one zid, its trailing zeros written and not, name one entity and hash as
    /// one. Turned red by an identity that compares the bytes as they are written.
    #[test]
    fn an_identity_is_its_zids_whatever_its_trailing_zeros() {
        use core::hash::{Hash, Hasher};
        let of_session =
            EntityGlobalId::of_session(crate::session_zid::SessionZid::from([0x0a, 0x0b]), 7);
        let written = EntityGlobalId::new(&[0x0a, 0x0b, 0x00], 7).expect("in range");
        assert_eq!(of_session, written);
        let hash = |id: &EntityGlobalId| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            id.hash(&mut hasher);
            hasher.finish()
        };
        assert_eq!(hash(&of_session), hash(&written));
        assert_ne!(
            of_session,
            EntityGlobalId::new(&[0x0a, 0x0b, 0x01], 7).expect("in range")
        );
    }

    /// An id read from its sixteen bytes is the one its trimmed bytes make, at both ends and where
    /// a byte inside it is zero, and names the entity the checked constructor does; the id of no
    /// set bit is the empty one, which names no entity. Turned red by a length counted from the
    /// first byte, or by an empty id that names one.
    #[test]
    fn a_padded_id_is_its_trimmed_bytes_and_names_their_entity() {
        for trimmed in [&[0x0a][..], &[0x00, 0x0b][..], &[0x0c; 16][..]] {
            let mut padded = [0u8; 16];
            padded[..trimmed.len()].copy_from_slice(trimmed);
            let id = TimestampZid::of_padded(padded);
            assert_eq!(id, TimestampZid::new(trimmed).expect("in range"));
            assert_eq!(id.entity(7), EntityGlobalId::new(trimmed, 7));
            let info = SourceInfo::new(trimmed, 7, 1);
            assert_eq!(info.source_id(), EntityGlobalId::new(trimmed, 7));
        }
        let none = TimestampZid::of_padded([0; 16]);
        assert!(none.is_empty());
        assert_eq!(none.entity(7), None);
        assert_eq!(SourceInfo::default().source_id(), None);
    }

    /// A schema that is not UTF-8 crosses the codec both ways as its bytes:
    /// the hint encodes it, the wire carries it, and the decode reads it back
    /// unchanged, as upstream reads a schema
    /// (`commons/zenoh-codec/src/core/encoding.rs` @ `let zodec = Zenoh080Bounded::<u8>::new();`).
    #[cfg(feature = "alloc")]
    #[test]
    fn a_schema_that_is_not_utf8_crosses_the_codec_unchanged() {
        let raw: &[u8] = &[0xFF, 0xFE, b'x'];
        let hint = crate::encoding_hint::hint_from_schema_bytes(4, raw);
        let wire = hint
            .to_codec()
            .expect("a three-byte schema fits")
            .encode_to_vec();
        let decoded =
            wz_codecs::lent::Encoding::decode(&mut sce_forge_runtime::codec::SceCursor::new(&wire))
                .expect("upstream accepts a schema that is not UTF-8, and so does this decode");
        let back = EncodingHint::from_view(&decoded);
        assert_eq!(back, hint);
        assert_eq!(back.schema.as_deref(), Some(raw));
        assert_eq!(back.schema_text(), None);
    }

    #[test]
    fn sample_kind_numeric_repr_matches_zenoh_pico() {
        // zenoh-pico constants.h:
        //   Z_SAMPLE_KIND_PUT = 0
        //   Z_SAMPLE_KIND_DELETE = 1
        assert_eq!(SampleKind::Put as u8, 0);
        assert_eq!(SampleKind::Del as u8, 1);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn new_put_carries_keyexpr_and_payload_and_defaults() {
        let sample = Sample::new_put("home/temp", b"23.5".to_vec());
        assert_eq!(sample.keyexpr, "home/temp");
        assert_eq!(sample.kind, SampleKind::Put);
        assert_eq!(sample.payload, b"23.5");
        assert!(sample.timestamp.is_none());
        assert!(sample.encoding.is_none());
        assert!(sample.qos.is_none());
        assert!(sample.attachment.is_none());
        assert!(sample.source_info.is_none());
        assert_eq!(sample.reliability, Reliability::Reliable);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn new_del_carries_empty_payload_and_defaults() {
        let sample = Sample::new_del("home/temp");
        assert_eq!(sample.keyexpr, "home/temp");
        assert_eq!(sample.kind, SampleKind::Del);
        assert!(sample.payload.is_empty());
        assert!(sample.timestamp.is_none());
        assert!(sample.encoding.is_none());
        assert!(sample.qos.is_none());
        assert!(sample.attachment.is_none());
        assert!(sample.source_info.is_none());
        assert_eq!(sample.reliability, Reliability::Reliable);
    }

    #[test]
    fn reliability_default_matches_zenoh_pico() {
        // zenoh-pico Z_RELIABILITY_DEFAULT = Z_RELIABILITY_RELIABLE.
        assert_eq!(Reliability::default(), Reliability::Reliable);
        assert_eq!(Reliability::Reliable as u8, 1);
        assert_eq!(Reliability::BestEffort as u8, 0);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn with_setters_chain_through_metadata_fields() {
        let sample = Sample::new_put("topic/a", b"data".to_vec())
            .with_timestamp(TimestampHint::new(0x1234_5678_9ABC_DEF0, &[0x11, 0x22, 0x33]).unwrap())
            .with_encoding(EncodingHint {
                packed_id: 5,
                schema: Some("application/json".into()),
            })
            .with_qos(QosLevel::from_raw(0b0001_1010))
            .with_attachment(b"meta".to_vec())
            .with_source_info(SourceInfo::new(&[1u8; 16], 7, 42))
            .with_reliability(Reliability::BestEffort);
        let ts = sample.timestamp.unwrap();
        assert_eq!(ts.time, 0x1234_5678_9ABC_DEF0);
        assert_eq!(ts.zid, vec![0x11, 0x22, 0x33]);
        let enc = sample.encoding.unwrap();
        assert_eq!(enc.packed_id, 5);
        assert_eq!(enc.schema_text(), Some("application/json"));
        assert_eq!(sample.qos.unwrap().raw, 0b0001_1010);
        assert_eq!(sample.attachment.unwrap(), b"meta");
        let si = sample.source_info.unwrap();
        assert_eq!(si.zid, [1u8; 16]);
        assert_eq!(si.zid_len, 16);
        assert_eq!(si.zid_prefix(), &[1u8; 16][..]);
        assert_eq!(si.eid, 7);
        assert_eq!(si.sn, 42);
        assert_eq!(sample.reliability, Reliability::BestEffort);
    }

    #[test]
    fn source_info_new_pads_zid_and_records_length() {
        // R231 — variable-length zid (1..=16) is right-zero-padded
        // into the fixed [u8; 16] buffer; zid_len carries the
        // effective prefix length so dedup comparisons stay
        // unambiguous (4-byte own_zid vs 8-byte peer that happens to
        // share the first 4 bytes must NOT match).
        let info = SourceInfo::new(&[0xAA, 0xBB, 0xCC, 0xDD], 7, 42);
        assert_eq!(info.zid_len, 4);
        assert_eq!(info.zid_prefix(), &[0xAA, 0xBB, 0xCC, 0xDD][..]);
        // Padding bytes are zero past the effective length.
        assert!(info.zid[4..].iter().all(|&b| b == 0));
        assert_eq!(info.eid, 7);
        assert_eq!(info.sn, 42);
    }

    #[test]
    fn source_info_zid_prefix_returns_empty_for_default_sentinel() {
        // R231 — the derived Default has zid_len = 0 which is outside
        // the valid 1..=16 range. zid_prefix() must return an empty
        // slice for the sentinel so equality checks against any
        // non-empty own_zid cannot accidentally match the zero default.
        let info = SourceInfo::default();
        assert_eq!(info.zid_len, 0);
        assert!(info.zid_prefix().is_empty());
    }

    #[test]
    fn source_info_zid_prefix_returns_empty_when_len_out_of_range() {
        // R231 — defensive: a malformed record (zid_len > 16) must
        // not panic-index into the buffer. zid_prefix() filters it
        // out by returning empty.
        let info = SourceInfo {
            zid: [0xFFu8; 16],
            zid_len: 99,
            eid: 0,
            sn: 0,
        };
        assert!(info.zid_prefix().is_empty());
    }

    /// Turned red by a padded constructor that keeps a length other than the sixteen bytes it
    /// is given, which `new` keeps for the same bytes.
    #[test]
    fn a_padded_zid_is_kept_as_its_sixteen_bytes() {
        let mut zid = [0u8; 16];
        zid[..3].copy_from_slice(&[0xA1, 0xA2, 0xA3]);
        let padded = SourceInfo::of_padded(zid, 7, 42);
        assert_eq!(padded, SourceInfo::new(&zid, 7, 42));
        assert_eq!(padded.zid_prefix(), &zid[..]);
    }

    #[test]
    #[should_panic(expected = "SourceInfo::new requires zid length 1..=16")]
    fn source_info_new_panics_on_zero_length_zid() {
        let _ = SourceInfo::new(&[], 0, 0);
    }

    #[test]
    #[should_panic(expected = "SourceInfo::new requires zid length 1..=16")]
    fn source_info_new_panics_on_17_byte_zid() {
        let _ = SourceInfo::new(&[0u8; 17], 0, 0);
    }

    #[test]
    fn source_info_decode_round_trips_zid_len_through_wire_form() {
        // R231 — the decode path now records zid_len from the wire
        // header's `(zidlen - 1)` high nibble. A 3-byte zid encodes
        // as header `(3-1) << 4 = 0x20`, followed by 3 zid bytes,
        // then VLE eid + sn.
        let mut bytes = vec![0x20]; // (3-1) << 4 = 0x20, low nibble 0
        bytes.extend_from_slice(&[0xDE, 0xAD, 0xBE]);
        bytes.push(0x05); // VLE eid = 5
        bytes.push(0x07); // VLE sn = 7
        let (info, behind) = read_source_info(&bytes).expect("decode");
        assert!(behind.is_empty());
        assert_eq!(info.zid, &[0xDE, 0xAD, 0xBE][..]);
        let info = info.to_info();
        assert_eq!(info.zid_len, 3);
        assert_eq!(info.zid_prefix(), &[0xDE, 0xAD, 0xBE][..]);
        // Padding past zid_len is zero.
        assert!(info.zid[3..].iter().all(|&b| b == 0));
        assert_eq!(info.eid, 5);
        assert_eq!(info.sn, 7);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn timestamp_hint_from_codec_round_trips_fields() {
        let codec: wz_codecs::timestamp::TimestampOwned = wz_codecs::timestamp::TimestampOwned {
            time: 0xDEAD_BEEF,
            zid_len: 4,
            zid: crate::codec_owned::owned_bytes(&[1, 2, 3, 4]).unwrap(),
        };
        let hint = TimestampHint::from_codec(&codec);
        assert_eq!(hint.time, 0xDEAD_BEEF);
        assert_eq!(hint.zid, vec![1, 2, 3, 4]);
    }

    /// An id names a clock by any set bit of it, and a timestamp whose id has none is not handed to
    /// the codec. Turned red by a `to_codec` that writes an id no peer can read.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_timestamp_of_no_clock_is_not_written() {
        let judged = |zid: &[u8], names: bool| {
            assert_eq!(names_a_clock(zid), names, "{zid:?}");
            let hint = TimestampHint::new(1, zid).expect("at most sixteen bytes");
            assert_eq!(hint.zid.names_a_clock(), names, "{zid:?}");
            assert_eq!(hint.to_codec().is_ok(), names, "{zid:?}");
        };
        judged(&[], false);
        for len in [1, 15, 16] {
            judged(&[0; 16][..len], false);
            for set in 0..len {
                let mut zid = [0_u8; 16];
                zid[set] = 1;
                judged(&zid[..len], true);
            }
        }
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn encoding_hint_from_codec_round_trips_fields() {
        let codec: wz_codecs::encoding::EncodingOwned = wz_codecs::encoding::EncodingOwned {
            packed_id: 0x1234,
            schema_len: Some(4).into(),
            schema: Some(crate::codec_owned::owned_bytes(b"text").unwrap()).into(),
        };
        let hint = EncodingHint::from_codec(&codec);
        assert_eq!(hint.packed_id, 0x1234);
        assert_eq!(hint.schema.as_deref(), Some(&b"text"[..]));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn encoding_hint_from_codec_preserves_absent_schema() {
        let codec: wz_codecs::encoding::EncodingOwned = wz_codecs::encoding::EncodingOwned {
            packed_id: 0x4000,
            schema_len: Default::default(),
            schema: Default::default(),
        };
        let hint = EncodingHint::from_codec(&codec);
        assert_eq!(hint.packed_id, 0x4000);
        assert!(hint.schema.is_none());
    }

    #[test]
    fn qos_level_express_flag_matches_zenoh_pico_bit_position() {
        // zenoh-pico _Z_N_QOS_IS_EXPRESS_FLAG = 1 << 4 = 0x10.
        assert!(QosLevel::from_raw(0b0001_0000).is_express());
        assert!(QosLevel::from_raw(0b1111_1111).is_express());
        assert!(!QosLevel::from_raw(0b0000_0000).is_express());
        assert!(!QosLevel::from_raw(0b1110_1111).is_express());
    }

    #[test]
    fn qos_level_from_parts_packs_zenoh_pico_layout() {
        // _z_n_qos_create (network.h:84-89): priority(low 3) | nodrop<<3 | express<<4.
        // RealTime(1) + express + Drop -> 0b0001_0001 = 0x11.
        assert_eq!(
            QosLevel::from_parts(
                crate::qos::Priority::RealTime,
                crate::qos::CongestionControl::Drop,
                true
            )
            .raw,
            0b0001_0001
        );
        // Data(5) + Block(nodrop=1) + no-express -> 0b0000_1101 = 0x0D.
        assert_eq!(
            QosLevel::from_parts(
                crate::qos::Priority::Data,
                crate::qos::CongestionControl::Block,
                false
            )
            .raw,
            0b0000_1101
        );
        // The DEFAULT sentinel is the Data byte (5), NOT the derived
        // QosLevel::default() (raw 0 = Control) — the encoder gates on this.
        assert_eq!(QosLevel::DEFAULT.raw, 0x05);
        assert_ne!(QosLevel::DEFAULT, QosLevel::default());
    }

    /// R311y255 — the three per-field merge setters each touch ONLY their own
    /// sub-field and preserve the other two. This is the property the
    /// `PublishOptions` QoS knobs rely on: a caller may chain
    /// `.with_priority(..).with_congestion_control(..).with_express(..)` in any
    /// order and get the same byte, without one knob clobbering another.
    #[test]
    fn qos_level_per_field_setters_preserve_sibling_bits() {
        use crate::qos::{CongestionControl, Priority};

        // Start from a byte with ALL THREE sub-fields non-default:
        // RealTime(1) | nodrop(bit3) | express(bit4) = 0b0001_1001.
        let full = QosLevel::from_parts(Priority::RealTime, CongestionControl::Block, true);
        assert_eq!(full.raw, 0b0001_1001);

        // Re-setting priority must not disturb nodrop / express.
        let p = full.with_priority(Priority::Background); // 7
        assert_eq!(p.raw, 0b0001_1111, "priority merged, nodrop+express kept");
        assert_eq!(p.priority(), Priority::Background);
        assert_eq!(p.congestion(), CongestionControl::Block);
        assert!(p.is_express());

        // Re-setting congestion must not disturb priority / express.
        let c = full.with_congestion(CongestionControl::Drop);
        assert_eq!(c.raw, 0b0001_0001, "nodrop cleared, priority+express kept");
        assert_eq!(c.priority(), Priority::RealTime);
        assert_eq!(c.congestion(), CongestionControl::Drop);
        assert!(c.is_express());

        // Re-setting express must not disturb priority / congestion.
        let e = full.with_express(false);
        assert_eq!(e.raw, 0b0000_1001, "express cleared, priority+nodrop kept");
        assert_eq!(e.priority(), Priority::RealTime);
        assert_eq!(e.congestion(), CongestionControl::Block);
        assert!(!e.is_express());

        // Chain order is irrelevant — the setters commute, which is what lets the
        // PublishOptions knobs be applied independently.
        let a = QosLevel::DEFAULT
            .with_priority(Priority::RealTime)
            .with_congestion(CongestionControl::Block)
            .with_express(true);
        let b = QosLevel::DEFAULT
            .with_express(true)
            .with_congestion(CongestionControl::Block)
            .with_priority(Priority::RealTime);
        assert_eq!(a.raw, b.raw);
        assert_eq!(a, full, "composing all three reproduces from_parts");
    }

    /// R311y255 — `congestion()` is the unpack twin of `with_congestion` and
    /// completes the trio with `priority()` / `is_express()`; a set express bit
    /// must not be misread as nodrop (and vice versa).
    #[test]
    fn qos_level_congestion_unpacks_the_nodrop_and_block_first_bits() {
        use crate::qos::CongestionControl;
        // express set, nodrop clear -> Drop (bit 4 must not leak into bit 3).
        assert_eq!(
            QosLevel::from_raw(0b0001_0000).congestion(),
            CongestionControl::Drop
        );
        // nodrop set -> Block.
        assert_eq!(
            QosLevel::from_raw(0b0000_1000).congestion(),
            CongestionControl::Block
        );
        // R2946 — block-first alone -> BlockFirst; with nodrop too -> Block
        // (upstream's `(true, _)` arm).
        assert_eq!(
            QosLevel::from_raw(0b0010_0000).congestion(),
            CongestionControl::BlockFirst
        );
        assert_eq!(
            QosLevel::from_raw(0b0010_1000).congestion(),
            CongestionControl::Block
        );
        // The wire DEFAULT byte is Drop.
        assert_eq!(QosLevel::DEFAULT.congestion(), CongestionControl::Drop);
    }

    /// R2946 — `with_congestion` packs each strategy into upstream's byte and
    /// clears the OTHER flag, so re-stamping never leaves both bits set; and
    /// it leaves priority + express alone.
    #[test]
    fn qos_level_with_congestion_packs_upstreams_two_flags() {
        use crate::qos::{CongestionControl, Priority};
        let base = QosLevel::from_parts(Priority::RealTime, CongestionControl::Drop, true);
        assert_eq!(base.raw, 0x11);
        assert_eq!(base.with_congestion(CongestionControl::Block).raw, 0x19);
        assert_eq!(
            base.with_congestion(CongestionControl::BlockFirst).raw,
            0x31
        );
        let restamped = base
            .with_congestion(CongestionControl::BlockFirst)
            .with_congestion(CongestionControl::Block);
        assert_eq!(
            restamped.raw, 0x19,
            "BlockFirst's flag must not survive a Block"
        );
        assert_eq!(restamped.with_congestion(CongestionControl::Drop).raw, 0x11);
    }

    #[test]
    fn qos_level_priority_masks_low_three_bits() {
        // express(bit4) + RealTime(1) = 0x11; priority() must mask & 0x07 so a
        // set express bit does not corrupt the decoded priority.
        assert_eq!(
            QosLevel::from_raw(0x11).priority(),
            crate::qos::Priority::RealTime
        );
        assert_eq!(
            QosLevel::from_raw(0xFF).priority(),
            crate::qos::Priority::Background
        );
        // from_parts / priority round-trip across bands (express set to prove masking).
        for p in [
            crate::qos::Priority::Control,
            crate::qos::Priority::RealTime,
            crate::qos::Priority::Data,
            crate::qos::Priority::Background,
        ] {
            assert_eq!(
                QosLevel::from_parts(p, crate::qos::CongestionControl::Drop, true).priority(),
                p
            );
        }
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn sample_priority_derives_from_qos_ext_else_default() {
        let s = Sample::new_put("k", b"v".to_vec()).with_qos(QosLevel::from_parts(
            crate::qos::Priority::InteractiveHigh,
            crate::qos::CongestionControl::Drop,
            false,
        ));
        assert_eq!(s.priority(), crate::qos::Priority::InteractiveHigh);
        // No qos ext -> DEFAULT (Data), mirroring a plain publish / off-subset.
        assert_eq!(
            Sample::new_put("k", b"v".to_vec()).priority(),
            crate::qos::Priority::DEFAULT
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn sample_clone_preserves_all_metadata() {
        let original = Sample::new_put("topic/b", b"v1".to_vec())
            .with_qos(QosLevel::from_raw(0xAA))
            .with_attachment(b"att".to_vec())
            .with_reliability(Reliability::BestEffort);
        let clone = original.clone();
        assert_eq!(clone.keyexpr, "topic/b");
        assert_eq!(clone.payload, b"v1");
        assert_eq!(clone.qos.unwrap().raw, 0xAA);
        assert_eq!(clone.attachment.unwrap(), b"att");
        assert_eq!(clone.reliability, Reliability::BestEffort);
    }

    // ─── extract_qos ────────────────────────────────────────────────

    #[test]
    fn extract_qos_returns_none_on_empty_chain() {
        assert!(extract_qos::<sce_forge_runtime::codec::DefaultStorage>(&[]).is_none());
    }

    #[test]
    fn extract_qos_returns_none_when_no_matching_ext_id() {
        // ext with ext_id=2 enc=ZInt should not match QoS predicate.
        let mut ext = ExtEntry::new();
        ext.set_ext_id(0x02);
        ext.set_enc(0x01);
        if let ExtEntryVariant::CodecZenohExtZint(z) = &mut ext.body {
            z.value = 0xCC;
        }
        assert!(extract_qos(&[ext.try_into_owned().unwrap()]).is_none());
    }

    #[test]
    fn extract_qos_projects_first_matching_zint() {
        let mut ext = ExtEntry::new();
        ext.set_ext_id(0x01);
        ext.set_enc(0x01);
        ext.body = ExtEntryVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint { value: 0xBE });
        let qos = extract_qos(&[ext.try_into_owned().unwrap()]).unwrap();
        assert_eq!(qos.raw, 0xBE);
    }

    /// The network QoS is told by its identity, `0x21`, and not by the id field:
    /// upstream matches `iext::eid(ext)` against `QoS = zextz64!(0x1, false)`
    /// (`commons/zenoh-codec/src/network/push.rs` @ `ext::QoS::ID => {`), so the
    /// same id with the mandatory bit set (`0x31`, the TRANSPORT QoS of a Frame)
    /// is an unknown extension on a network message. The chain flag is no part of
    /// the identity, so `0xA1` is the QoS.
    #[test]
    fn extract_qos_tells_the_extension_by_its_identity() {
        use crate::ext_header::{lookalike_headers, network_eid, EXT_FLAG_Z};
        let entry = |header: u8| {
            let mut ext = ExtEntry::new();
            ext.header = header;
            ext.body =
                ExtEntryVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint { value: 0xBE });
            ext.try_into_owned().unwrap()
        };
        for header in [network_eid::QOS, network_eid::QOS | EXT_FLAG_Z] {
            assert_eq!(
                extract_qos(&[entry(header)]).map(|q| q.raw),
                Some(0xBE),
                "{header:#04x} is the network QoS"
            );
        }
        for header in lookalike_headers(network_eid::QOS).filter(|h| (h >> 5) & 3 == 1) {
            for h in [header, header | EXT_FLAG_Z] {
                assert!(
                    extract_qos(&[entry(h)]).is_none(),
                    "{h:#04x} shares only the id with the network QoS"
                );
            }
        }
    }

    /// The source info is told by its identity, `0x41`, for the same reason: the
    /// same id as a mandatory ZBuf (`0x51`) is an unknown extension upstream
    /// (`commons/zenoh-codec/src/zenoh/put.rs` @ `ext::SourceInfo::ID => {`).
    #[test]
    fn extract_source_info_tells_the_extension_by_its_identity() {
        use crate::ext_header::{body_eid, lookalike_headers, EXT_FLAG_Z};
        // zidlen 1 + 1 zid byte + VLE eid 7 + VLE sn 42.
        let payload: Vec<u8> = vec![0x00, 0x99, 7, 42];
        let entry = |header: u8| {
            let mut ext = ExtEntry::new();
            ext.header = header;
            ext.body = ExtEntryVariant::CodecZenohExtZbuf(wz_codecs::lent::ExtZbuf {
                value_len: payload.len() as u64,
                value: sce_forge_runtime::codec::Bytes::try_from(payload.as_slice()).unwrap(),
            });
            ext.try_into_owned().unwrap()
        };
        for header in [body_eid::SOURCE_INFO, body_eid::SOURCE_INFO | EXT_FLAG_Z] {
            assert_eq!(
                extract_source_info(&[entry(header)]).map(|s| s.sn),
                Some(42),
                "{header:#04x} is the source info"
            );
        }
        for header in lookalike_headers(body_eid::SOURCE_INFO).filter(|h| (h >> 5) & 3 == 2) {
            for h in [header, header | EXT_FLAG_Z] {
                assert!(
                    extract_source_info(&[entry(h)]).is_none(),
                    "{h:#04x} shares only the id with the source info"
                );
            }
        }
    }

    // attachment decode predicate tests moved with the helper to
    // `crate::attachment` (push/query round-trip + carrier discrimination).

    // ─── extract_source_info ───────────────────────────────────────

    #[test]
    fn extract_source_info_decodes_full_payload() {
        // Wire: 1 byte header (zidlen-1 in high nibble, here 4 → zidlen
        // 5) + 5 zid bytes + VLE eid (single-byte 7) + VLE sn
        // (single-byte 42).
        let mut payload = vec![0x40u8]; // (5 - 1) << 4 = 0x40
        payload.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD, 0xEE]);
        payload.push(7);
        payload.push(42);
        let mut ext = ExtEntry::new();
        ext.set_ext_id(0x01);
        ext.set_enc(0x02);
        ext.body = ExtEntryVariant::CodecZenohExtZbuf(wz_codecs::lent::ExtZbuf {
            value_len: payload.len() as u64,
            value: sce_forge_runtime::codec::Bytes::try_from(payload.as_slice()).unwrap(),
        });
        let si = extract_source_info(&[ext.try_into_owned().unwrap()]).unwrap();
        let mut expected_zid = [0u8; 16];
        expected_zid[..5].copy_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD, 0xEE]);
        assert_eq!(si.zid, expected_zid);
        // R231 — zid_len records the effective wire-header prefix length.
        assert_eq!(si.zid_len, 5);
        assert_eq!(si.zid_prefix(), &[0xAA, 0xBB, 0xCC, 0xDD, 0xEE][..]);
        assert_eq!(si.eid, 7);
        assert_eq!(si.sn, 42);
    }

    #[test]
    fn extract_source_info_returns_none_on_truncated_zid_window() {
        let mut ext = ExtEntry::new();
        ext.set_ext_id(0x01);
        ext.set_enc(0x02);
        // header says zidlen 16, but payload only has 1 byte.
        ext.body = ExtEntryVariant::CodecZenohExtZbuf(wz_codecs::lent::ExtZbuf {
            value_len: 1,
            value: sce_forge_runtime::codec::Bytes::try_from(&[0xF0u8] as &[u8]).unwrap(),
        });
        assert!(extract_source_info(&[ext.try_into_owned().unwrap()]).is_none());
    }

    #[test]
    fn extract_source_info_returns_none_on_empty_payload() {
        let mut ext = ExtEntry::new();
        ext.set_ext_id(0x01);
        ext.set_enc(0x02);
        ext.body = ExtEntryVariant::CodecZenohExtZbuf(wz_codecs::lent::ExtZbuf {
            value_len: 0,
            value: sce_forge_runtime::codec::Bytes::try_from(&[] as &[u8]).unwrap(),
        });
        assert!(extract_source_info(&[ext.try_into_owned().unwrap()]).is_none());
    }

    #[test]
    fn extract_source_info_decodes_multibyte_vle_fields() {
        // zidlen 1 + 1 zid byte + VLE eid 200 (2 bytes: 0xC8 0x01) +
        // VLE sn 16384 (3 bytes: 0x80 0x80 0x01).
        let payload: Vec<u8> = vec![
            0x00, // (1-1) << 4 = 0
            0x99, // zid byte
            0xC8, 0x01, // VLE 200
            0x80, 0x80, 0x01, // VLE 16384
        ];
        let mut ext = ExtEntry::new();
        ext.set_ext_id(0x01);
        ext.set_enc(0x02);
        ext.body = ExtEntryVariant::CodecZenohExtZbuf(wz_codecs::lent::ExtZbuf {
            value_len: payload.len() as u64,
            value: sce_forge_runtime::codec::Bytes::try_from(payload.as_slice()).unwrap(),
        });
        let si = extract_source_info(&[ext.try_into_owned().unwrap()]).unwrap();
        let mut expected_zid = [0u8; 16];
        expected_zid[0] = 0x99;
        assert_eq!(si.zid, expected_zid);
        assert_eq!(si.eid, 200);
        assert_eq!(si.sn, 16384);
    }

    /// Retaining a sample whose attachment is a range of a frame takes a second
    /// reference to that frame; it does not copy the bytes out.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn a_kept_sample_shares_the_attachment_its_record_names_shared() {
        let frame = RxBytes::lend(b"xxATTACHyy".to_vec());
        let attachment = frame.subslice(2..8).expect("a range of the frame");
        let live = Sample::new_put("k", b"p".to_vec()).with_attachment_shared(attachment.clone());

        let kept = Sample::from_record(&live.record());

        let got = kept.attachment.as_ref().expect("the attachment is kept");
        assert_eq!(got.as_slice(), b"ATTACH");
        assert!(got.is_shared(), "the kept attachment is lent storage");
        assert_eq!(
            got.as_ptr(),
            attachment.as_ptr(),
            "and it is the very bytes the live sample holds, not a copy of them"
        );
    }

    /// A kept sample holds every part of its record: the payload and the attachment copied when
    /// the record names no storage they lie in, the timestamp and the encoding as hints made of
    /// their parts. Turned red by a part `Sample::from_record` drops or reads off another.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_kept_sample_holds_every_part_of_its_record() {
        let zid = [0x31u8, 0x32];
        let source = SourceInfo::new(&[0x51], 4, 9);
        let mut record = crate::sink::SampleRef::new(
            "demo/kept",
            b"pay",
            SampleKind::Put,
            Reliability::BestEffort,
        );
        record.timestamp = Some((70, &zid[..]));
        record.encoding = Some((5, Some(&b"sch"[..])));
        record.qos = Some(QosLevel::from_raw(0x1a));
        record.attachment = Some(&b"att"[..]);
        record.source_info = Some(source.view());

        let kept = Sample::from_record(&record);

        assert_eq!(kept.keyexpr.as_str(), "demo/kept");
        assert_eq!(kept.payload.as_slice(), b"pay");
        assert_eq!(kept.kind, SampleKind::Put);
        assert_eq!(kept.reliability, Reliability::BestEffort);
        assert_eq!(kept.timestamp, TimestampHint::new(70, &zid));
        assert_eq!(
            kept.encoding,
            Some(EncodingHint {
                packed_id: 5,
                schema: Some(b"sch".to_vec()),
            })
        );
        assert_eq!(kept.qos, Some(QosLevel::from_raw(0x1a)));
        assert_eq!(
            kept.attachment.as_ref().map(RxBytes::as_slice),
            Some(&b"att"[..])
        );
        assert_eq!(kept.source_info, Some(source));
    }

    /// An owned encoding made of its parts holds the packed id and a copy of the schema, and no
    /// schema when the parts name none.
    #[cfg(feature = "alloc")]
    #[test]
    fn an_owned_encoding_made_of_its_parts_holds_them() {
        let schema = b"utf8".to_vec();
        let hint = EncodingHint::of((9, Some(&schema)));
        assert_eq!(hint.packed_id, 9);
        assert_eq!(hint.schema.as_deref(), Some(&b"utf8"[..]));
        assert_ne!(hint.schema.as_ref().map(Vec::as_ptr), Some(schema.as_ptr()));
        assert_eq!(
            EncodingHint::of((8, None)),
            EncodingHint {
                packed_id: 8,
                schema: None,
            }
        );
    }

    /// A Del record is kept as a Del, its payload not read. Turned red by a Del kept as a Put.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_kept_del_is_a_del() {
        let record =
            crate::sink::SampleRef::new("demo/gone", b"", SampleKind::Del, Reliability::Reliable);
        let kept = Sample::from_record(&record);
        assert_eq!(kept.kind, SampleKind::Del);
        assert_eq!(kept.keyexpr.as_str(), "demo/gone");
    }

    /// A record that names the storage its payload and attachment lie in is kept as second
    /// references to that storage, not as copies. Turned red by `from_record` copying a part
    /// the record names shared.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn a_kept_sample_shares_what_its_record_names_shared() {
        let frame = RxBytes::lend(b"xxPAYyyATTzz".to_vec());
        let payload = frame.subslice(2..5).expect("a range of the frame");
        let attachment = frame.subslice(7..10).expect("a range of the frame");
        let mut record = crate::sink::SampleRef::new(
            "demo/shared",
            payload.as_slice(),
            SampleKind::Put,
            Reliability::Reliable,
        );
        record.attachment = Some(attachment.as_slice());
        record.payload_shared = Some(&payload);
        record.attachment_shared = Some(&attachment);

        let kept = Sample::from_record(&record);

        assert_eq!(kept.payload.as_ptr(), payload.as_ptr());
        let got = kept.attachment.as_ref().expect("the attachment is kept");
        assert_eq!(got.as_ptr(), attachment.as_ptr());
    }

    /// A record that only borrows its attachment names nothing to share, so keeping
    /// it copies, as every retention did before the attachment could be shared.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_kept_sample_copies_the_attachment_a_loose_record_borrows() {
        let bytes = b"loose".to_vec();
        let kept = Sample::from_record(&crate::sink::SampleRef {
            attachment: Some(&bytes),
            ..crate::sink::SampleRef::new("k", b"p", SampleKind::Put, Reliability::Reliable)
        });

        let got = kept.attachment.as_ref().expect("the attachment is kept");
        assert_eq!(got.as_slice(), b"loose");
        assert_ne!(
            got.as_ptr(),
            bytes.as_ptr(),
            "borrowed bytes do not outlive the call, so the sample owns a copy"
        );
    }
}

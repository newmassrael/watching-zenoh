// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Transport messages composed from EXPLICIT fields, and the stream prefix a
//! link puts in front of them.
//!
//! # What this is for, and what it is not
//!
//! `handshake_encode` and `frame_encode` are the session's TX path. They take
//! what a LIVE session knows (`SessionInitParams`, the next sequence number, the
//! negotiated priority) and they decide, on its behalf, the things a session
//! decides: a batch size of `0` is the internal "unset" sentinel and is written
//! as the default, a cookie is the one the handshake minted, a lease is a number
//! of milliseconds that the wire may compact to seconds. That is right for a
//! node and wrong for a caller that has to say EVERY field, because a field the
//! encoder substitutes is a field the caller cannot set.
//!
//! This module is the other reading of the same wire. Each `compose_*` takes the
//! message's semantic fields as plain values and writes exactly those, and the
//! only things it decides are the ones the wire DERIVES from them: the header
//! flags that mean "this part is present" (`S`, `A`, `Z`, `R`, `M`), the lease
//! unit flag (`T`), every length (`cookie_len`, an extension's `value_len`,
//! the stream prefix) and the width of every VLE. It writes through the same
//! generated message documents the session TX path does (`transport_init`,
//! `transport_open`, `transport_close`, `transport_keep_alive`, the Frame and
//! Fragment headers, `StreamEnvelope`) and through the same helpers
//! (`lease_to_wire`, `build_frame_wire`, `build_fragment_wire`), so the
//! bytes are the bytes a conforming sender writes, and a field the caller sets
//! to a value no sender would choose is still written the way the format
//! writes it.
//!
//! It adds no scanning, no destination and no peer. A message out of handshake
//! order is not a mode: it is a different message the caller asked for.
//!
//! # What it deliberately does not do
//!
//! * It does not know a SESSION. Whether a sequence number is inside the ring a
//!   handshake agreed is the caller's question; `sn_ring_max` answers it for a
//!   resolution code, and the build door in `wz-capture` asks it.
//! * It does not write `Join` or `Oam`. Both are later work; the seam is the
//!   `compose_*` family, one function per message.
//! * It does not write an extension chain on `Close` or `KeepAlive`, which
//!   declare none upstream, nor a Frame/Fragment extension other than the QoS
//!   priority and the two Fragment markers.
//!
//! # Where the wire facts come from
//!
//! Read at the pinned upstream (zenoh 1.10.1):
//!
//! * INIT header, `A`/`S`/`Z`, `cbyte`, `sn_res`, `batch_size`, cookie:
//!   `commons/zenoh-protocol/src/transport/init.rs` @ `|zid_len|x|x|wai|`;
//! * OPEN header, `A`/`T`/`Z`, lease, initial_sn, cookie on the SYN only:
//!   `commons/zenoh-protocol/src/transport/open.rs` @ `pub struct OpenSyn {`;
//! * `R`, `M`, `Z`, `sn`, extensions, payload:
//!   `commons/zenoh-protocol/src/transport/frame.rs` @ `pub struct Frame {` and
//!   `commons/zenoh-protocol/src/transport/fragment.rs` @ `pub struct Fragment {`;
//! * `S`, and the reserved bits:
//!   `commons/zenoh-protocol/src/transport/close.rs` @ `pub struct Close {` and
//!   `commons/zenoh-protocol/src/transport/keepalive.rs` @ `pub struct KeepAlive;`;
//! * the stream prefixes, a 16-bit little-endian length for streamed links:
//!   `commons/zenoh-protocol/src/transport/mod.rs` @
//!   `16 bits (2 bytes) may be prepended to the serialized message`, and a
//!   32-bit one once the session is LowLatency:
//!   `io/zenoh-transport/src/unicast/lowlatency/link.rs` @
//!   `len = (buffer.len() - 4) as u32;`.

use alloc::vec::Vec;

use sce_forge_runtime::codec::{Bounded, Bytes, CodecError, FrameSlice, Maybe, VecSink};
use wz_codecs::close::CloseParts;
use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant, ExtEntryParts};
use wz_codecs::ext_unit::ExtUnit;
use wz_codecs::ext_zbuf::ExtZbufOwned;
use wz_codecs::ext_zint::ExtZint;
use wz_codecs::init_body::{InitBodyParts, InitBodyS};
use wz_codecs::open_body::OpenBodyParts;
use wz_codecs::stream_envelope::StreamEnvelope;
use wz_codecs::transport_close::{TransportCloseParts, TransportCloseWire};
use wz_codecs::transport_init::{TransportInitParts, TransportInitWire};
use wz_codecs::transport_keep_alive::{TransportKeepAliveParts, TransportKeepAliveWire};
use wz_codecs::transport_open::{TransportOpenParts, TransportOpenWire};
use wz_codecs::wire_const;

use crate::codec_owned::owned_bytes;
use crate::frame_encode::{build_fragment_wire, build_frame_wire};
use crate::lease::lease_to_wire;
use crate::qos::Priority;

/// Why a message could not be composed.
///
/// Each variant is a value that does not fit the field it was given for, named
/// by what it was given for: the build door turns it into a diagnostic that
/// carries the caller's own key, and nothing here truncates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposeError {
    /// A zid of this many bytes. The wire stores `zid_len - 1` in four bits, so
    /// it holds 1 to 16.
    ZidLength(usize),
    /// A `whatami` code above 3. The wire holds two bits; 3 is the reserved
    /// value upstream names and refuses to read, and is writable here.
    WhatAmI(u8),
    /// A resolution code above 3: the wire holds two bits per resolution.
    ResolutionCode(u8),
    /// A QoS priority above 7: the transport `QoSType` keeps it in three bits
    /// (`commons/zenoh-protocol/src/transport/mod.rs` @
    /// `const P_MASK: u8 = 0b00000111;`).
    Priority(u8),
    /// An extension id above 15: the entry header keeps it in four bits.
    ExtensionId {
        /// Which entry of the chain.
        index: usize,
        /// The id it was given.
        id: u8,
    },
    /// A lease that does not divide into seconds, asked for in seconds: the
    /// wire value would be a rounded one, and nothing here rounds.
    LeaseNotWholeSeconds {
        /// The lease in milliseconds.
        lease_ms: u64,
    },
    /// An extension body this build cannot hold.
    ExtensionBody {
        /// Which entry of the chain.
        index: usize,
    },
    /// A body that does not fit the length prefix of the framing asked for.
    UnitTooLong {
        /// The body's length in bytes.
        len: usize,
        /// The largest length the prefix holds.
        max: u64,
    },
    /// A cookie longer than the length the message reads it with: upstream's
    /// u16 on an InitAck (`commons/zenoh-codec/src/transport/init.rs` @
    /// `let zodec = Zenoh080Bounded::<BatchSize>::new();`) and its usize on an
    /// OpenSyn, which no frame passes.
    CookieLength {
        /// The cookie's length in bytes.
        len: usize,
        /// The longest cookie the message holds.
        max: u64,
    },
}

/// The largest sequence number the ring of a `sn_res` resolution code holds.
///
/// The repository's own answer (`sn::mask_from_res`, zenoh-pico
/// `_z_sn_max`), which is also upstream's: `RES_U8` is `u8::MAX >> 1`, one byte
/// when encoded, up to `RES_U64`, `u64::MAX >> 1`, nine bytes
/// (`io/zenoh-transport/src/common/seq_num.rs` @
/// `const RES_U64: TransportSn = (u64::MAX >> 1) as TransportSn;`). A code above
/// 3 answers with the widest ring, as `mask_from_res` does. Answered in a `u64` whatever word the
/// build steps its own rings in (`sn::Sn`): a frame composed or read here may carry any ring a
/// peer negotiates, the 64-bit one included.
pub const fn sn_ring_max(code: u8) -> u64 {
    match code {
        // `io/zenoh-transport/src/common/seq_num.rs` @ `const RES_U16: TransportSn = (u16::MAX >> 2)`:
        // each ring is the widest number its VLE width holds, seven bits a byte up to the ninth.
        0 => (u8::MAX >> 1) as u64,
        1 => (u16::MAX >> 2) as u64,
        2 => (u32::MAX >> 4) as u64,
        _ => u64::MAX >> 1,
    }
}

/// What the wire stores for `sn_res`: the frame/fragment resolution in bits
/// 0-1 and the request-id resolution in bits 2-3, the upper nibble reserved and
/// written zero (`commons/zenoh-protocol/src/transport/init.rs` @
/// `|x|x|x|x|rid|fsn|`).
const fn pack_sn_res(frame_sn_code: u8, request_id_code: u8) -> u8 {
    (frame_sn_code & 0x03) | ((request_id_code & 0x03) << 2)
}

/// The bits of `sn_res` that hold the frame/fragment resolution, read off the
/// packing above rather than written a second time.
pub const SN_RES_FRAME_MASK: u8 = pack_sn_res(0x03, 0);

/// The bits of `sn_res` that hold the request-id resolution.
pub const SN_RES_REQUEST_ID_MASK: u8 = pack_sn_res(0, 0x03);

/// The size parameters an INIT carries behind its `S` flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeParams {
    /// The frame/fragment sequence number resolution, 0 (8 bit) to 3 (64 bit).
    pub frame_sn_code: u8,
    /// The request id resolution, 0 to 3.
    pub request_id_code: u8,
    /// The batch size, written as given: `0` is a value here, not a sentinel.
    pub batch_size: u16,
}

/// One extension of an INIT or OPEN chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtBody<'a> {
    /// No body (`ZExtUnit`).
    Unit,
    /// One VLE (`ZExtZ64`).
    Z64(u64),
    /// A length-prefixed byte string (`ZExtZBuf`).
    ZBuf(&'a [u8]),
}

/// An extension entry: its id, its mandatory bit and its body. The encoding
/// bits of the header follow from the body, and the chain bit from the
/// entry's place in the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtSpec<'a> {
    /// The id, 0 to 15.
    pub id: u8,
    /// The `M` bit.
    pub mandatory: bool,
    /// The body.
    pub body: ExtBody<'a>,
}

/// The two INIT messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitRole<'a> {
    /// The initiator's INIT: no cookie.
    Syn,
    /// The acceptor's answer, with the cookie it asks to have echoed.
    Ack {
        /// The cookie, written behind its VLE length.
        cookie: &'a [u8],
    },
}

/// An INIT message, field by field.
#[derive(Debug, Clone, Copy)]
pub struct InitSpec<'a> {
    /// Syn or Ack.
    pub role: InitRole<'a>,
    /// The protocol version byte.
    pub version: u8,
    /// The `whatami` code, 0 to 3.
    pub whatami: u8,
    /// The zid bytes in wire order, 1 to 16 of them.
    pub zid: &'a [u8],
    /// The size parameters, or `None` for an INIT whose `S` flag is clear.
    pub size: Option<SizeParams>,
    /// The extension chain, in wire order.
    pub extensions: &'a [ExtSpec<'a>],
}

/// The two OPEN messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenRole<'a> {
    /// The initiator's OPEN, echoing the acceptor's cookie.
    Syn {
        /// The cookie, written behind its VLE length.
        cookie: &'a [u8],
    },
    /// The acceptor's answer: no cookie.
    Ack,
}

/// An OPEN message, field by field.
#[derive(Debug, Clone, Copy)]
pub struct OpenSpec<'a> {
    /// Syn or Ack.
    pub role: OpenRole<'a>,
    /// The lease in milliseconds.
    pub lease_ms: u64,
    /// The unit the lease travels in. `None` lets the wire derive it
    /// ([`lease_to_wire`]: a whole number of seconds travels as seconds, the
    /// form every sender in this tree writes); a unit named here is written as
    /// named, which is how a lease of `10000` ms is sent as `10000` with `T`
    /// clear.
    pub lease_unit: Option<LeaseUnit>,
    /// The initial sequence number, as given.
    pub initial_sn: u64,
    /// The extension chain, in wire order.
    pub extensions: &'a [ExtSpec<'a>],
}

/// The unit an OPEN's lease travels in: the `T` flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseUnit {
    /// `T` clear: the wire value is milliseconds.
    Milliseconds,
    /// `T` set: the wire value is seconds, so the lease must be a whole number
    /// of them.
    Seconds,
}

/// A FRAME, field by field.
#[derive(Debug, Clone, Copy)]
pub struct FrameSpec<'a> {
    /// The channel: `R` is set for the reliable one.
    pub reliable: bool,
    /// The sequence number, as given.
    pub sn: u64,
    /// The QoS priority 0 to 7, written as an `ext_qos` whenever it is given
    /// (including the default priority, which a session would leave out).
    pub priority: Option<u8>,
    /// The bytes behind the header, verbatim.
    pub payload: &'a [u8],
}

/// A FRAGMENT, field by field.
#[derive(Debug, Clone, Copy)]
pub struct FragmentSpec<'a> {
    /// The channel: `R` is set for the reliable one.
    pub reliable: bool,
    /// The `M` flag: more fragments follow.
    pub more: bool,
    /// The sequence number, as given.
    pub sn: u64,
    /// The QoS priority 0 to 7, written as an `ext_qos` whenever it is given.
    pub priority: Option<u8>,
    /// The `First` marker (extension id 2).
    pub first: bool,
    /// The `Drop` marker (extension id 3).
    pub drop_marker: bool,
    /// The fragment bytes, verbatim.
    pub payload: &'a [u8],
}

/// How a unit is framed for the link it goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    /// The body alone: one datagram is one unit (UDP, multicast).
    Datagram,
    /// A 16-bit little-endian length, then the body: a streamed link in its
    /// ordinary mode (TCP, TLS, WebSocket, QUIC stream).
    TcpStream,
    /// A 32-bit little-endian length, then the body: a streamed link whose
    /// session negotiated LowLatency.
    LowLatencyStream,
}

impl Framing {
    /// Every framing, in the order the vocabulary lists them.
    pub const ALL: [Framing; 3] = [
        Framing::Datagram,
        Framing::TcpStream,
        Framing::LowLatencyStream,
    ];

    /// The width of the length prefix in bytes: 0, 2 or 4.
    pub const fn prefix_bytes(self) -> usize {
        match self {
            Framing::Datagram => 0,
            Framing::TcpStream => 2,
            Framing::LowLatencyStream => 4,
        }
    }

    /// The largest body the prefix can announce.
    pub const fn max_body(self) -> u64 {
        match self {
            Framing::Datagram => u64::MAX,
            Framing::TcpStream => u16::MAX as u64,
            Framing::LowLatencyStream => u32::MAX as u64,
        }
    }

    /// The word for this framing.
    pub const fn name(self) -> &'static str {
        match self {
            Framing::Datagram => "datagram",
            Framing::TcpStream => "tcp_stream",
            Framing::LowLatencyStream => "lowlatency_stream",
        }
    }

    /// The framing a word names.
    pub fn named(word: &str) -> Option<Framing> {
        Framing::ALL.into_iter().find(|f| f.name() == word)
    }
}

/// The length of a VLE-encoded `value` in bytes, as the codec writes it: the codec crate's one
/// count ([`wz_codecs::vle::zint_len`]), which its tests hold to the bytes the encoder writes and
/// to pico's, so there is no second opinion about where the 9-byte bucket starts.
pub fn vle_width(value: u64) -> usize {
    wz_codecs::vle::zint_len(value)
}

/// A write to a sink that cannot refuse: its error type has no value.
fn infallible(written: Result<(), core::convert::Infallible>) {
    match written {
        Ok(()) => {}
        Err(never) => match never {},
    }
}

/// The widest VLE the codec writes, in bytes.
pub const VLE_MAX_WIDTH: usize = 9;

/// The smallest and the largest value whose VLE is `width` bytes long, found by
/// asking [`vle_width`] and not by arithmetic; `None` for a width the codec
/// never writes.
///
/// [`vle_width`] never decreases as the value grows, so the largest value of a
/// width is found by bisection, and the smallest is one past the largest value
/// of the width before it.
pub fn vle_range(width: usize) -> Option<(u64, u64)> {
    if width == 0 || width > VLE_MAX_WIDTH {
        return None;
    }
    let largest = |w: usize| -> u64 {
        let (mut lo, mut hi) = (0u64, u64::MAX);
        while lo < hi {
            // The upper middle, above `lo` while `lo < hi`, so the step down from it is exact.
            let mid = lo.saturating_add(hi.saturating_sub(lo).div_ceil(2));
            if vle_width(mid) <= w {
                lo = mid;
            } else {
                hi = mid.saturating_sub(1);
            }
        }
        lo
    };
    let min = if width == 1 {
        0
    } else {
        largest(width.saturating_sub(1)).saturating_add(1)
    };
    Some((min, largest(width)))
}

/// `cookie` as the cookie field of the message whose bound `MAX` is, refused past it.
fn held_cookie<const MAX: usize>(cookie: &[u8]) -> Result<Bytes<'_, MAX>, ComposeError> {
    Bytes::try_from(cookie).map_err(|_: CodecError| ComposeError::CookieLength {
        len: cookie.len(),
        max: MAX as u64,
    })
}

fn check_zid(zid: &[u8]) -> Result<(), ComposeError> {
    if (1..=16).contains(&zid.len()) {
        Ok(())
    } else {
        Err(ComposeError::ZidLength(zid.len()))
    }
}

fn check_priority(priority: Option<u8>) -> Result<Option<Priority>, ComposeError> {
    match priority {
        None => Ok(None),
        Some(p) if p <= 7 => Ok(Some(Priority::from_wire(p))),
        Some(p) => Err(ComposeError::Priority(p)),
    }
}

/// The wire `cbyte`: `whatami` in the low two bits, `zid_len - 1` in the high
/// nibble, the two bits between them reserved and written zero
/// (`commons/zenoh-protocol/src/transport/init.rs` @ `|zid_len|x|x|wai|`).
fn cbyte(whatami: u8, zid_len: usize) -> u8 {
    whatami | ((zid_len as u8).saturating_sub(1) << 4)
}

/// The entries of a chain the caller states, in its order, as the message's
/// document is handed them: the document sets each entry's continuation bit and
/// the header's Z flag.
fn chain_of(extensions: &[ExtSpec<'_>]) -> Result<Vec<ExtEntryOwned>, ComposeError> {
    let mut entries: Vec<ExtEntryOwned> = Vec::with_capacity(extensions.len());
    for (index, ext) in extensions.iter().enumerate() {
        if ext.id > 0x0F {
            return Err(ComposeError::ExtensionId { index, id: ext.id });
        }
        let (enc, body) = match ext.body {
            ExtBody::Unit => (0u8, ExtEntryOwnedVariant::CodecZenohExtUnit(ExtUnit {})),
            ExtBody::Z64(value) => (
                1u8,
                ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint { value }),
            ),
            ExtBody::ZBuf(bytes) => (
                2u8,
                ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                    value_len: bytes.len() as u64,
                    value: owned_bytes(bytes)
                        .map_err(|_: CodecError| ComposeError::ExtensionBody { index })?,
                }),
            ),
        };
        let mut header = ext.id | (enc << 5);
        if ext.mandatory {
            header |= 0x10;
        }
        entries.push(ExtEntryOwned { header, body });
    }
    Ok(entries)
}

/// The body of one entry of a composed chain as the parts its writer reads, borrowed from the
/// entry.
#[derive(Clone, Copy)]
enum HeldBody<'e> {
    Unit,
    Zint(u64),
    Zbuf(Bytes<'e, 4294967295>),
    Unknown(wz_codecs::ext_entry::ExtEntryUnknownTag),
}

/// The body of a unit entry, and of an entry whose encoding the grammar cannot name.
const NO_BODY: wz_codecs::ext_unit::ExtUnitParts = wz_codecs::ext_unit::ExtUnitParts {};

impl<'e> HeldBody<'e> {
    fn of(entry: &'e ExtEntryOwned) -> Self {
        match &entry.body {
            ExtEntryOwnedVariant::CodecZenohExtUnit(_) => Self::Unit,
            ExtEntryOwnedVariant::CodecZenohExtZint(z) => Self::Zint(z.value),
            ExtEntryOwnedVariant::CodecZenohExtZbuf(z) => Self::Zbuf(z.value.as_bytes()),
            ExtEntryOwnedVariant::Default { tag, .. } => Self::Unknown(*tag),
        }
    }

    fn parts(&self, header: u8) -> ExtEntryParts<'_> {
        use wz_codecs::ext_entry::ExtEntryPartsBody as Body;
        let body = match self {
            Self::Unit => Body::CodecZenohExtUnit(NO_BODY),
            Self::Zint(value) => {
                Body::CodecZenohExtZint(wz_codecs::ext_zint::ExtZintParts { value: *value })
            }
            Self::Zbuf(value) => Body::CodecZenohExtZbuf(wz_codecs::ext_zbuf::ExtZbufParts {
                value: Bounded::lent(value),
            }),
            Self::Unknown(tag) => Body::Default {
                tag: *tag,
                body: NO_BODY,
            },
        };
        ExtEntryParts { header, body }
    }
}

/// The entries of the chain [`chain_of`] built, each as the parts its writer reads, borrowed from
/// the bodies they are presented from ([`HeldBody`]).
fn chain_parts<'a>(chain: &[ExtEntryOwned], bodies: &'a [HeldBody<'a>]) -> Vec<ExtEntryParts<'a>> {
    chain
        .iter()
        .zip(bodies)
        .map(|(entry, body)| body.parts(entry.header))
        .collect()
}

/// The chain of `parts` as a message's document reads it: none when it holds no entry.
fn held<'a>(
    parts: &'a [ExtEntryParts<'a>],
) -> Maybe<Bounded<FrameSlice<'a, ExtEntryParts<'a>>, { usize::MAX }, 1>> {
    Bounded::new(FrameSlice::new(parts)).into()
}

/// Compose an INIT message.
///
/// The header's `S` is set iff `size` is present, `A` iff the role is Ack and
/// `Z` iff the chain is not empty; the cookie length is the cookie's.
pub fn compose_init(spec: &InitSpec<'_>) -> Result<Vec<u8>, ComposeError> {
    check_zid(spec.zid)?;
    if spec.whatami > 3 {
        return Err(ComposeError::WhatAmI(spec.whatami));
    }
    if let Some(size) = &spec.size {
        for code in [size.frame_sn_code, size.request_id_code] {
            if code > 3 {
                return Err(ComposeError::ResolutionCode(code));
            }
        }
    }
    let chain = chain_of(spec.extensions)?;
    let cookie = match spec.role {
        InitRole::Syn => None,
        InitRole::Ack { cookie } => Some(cookie),
    };
    let zid: Bytes<'_, 16, 1> = Bytes::try_from(spec.zid)
        .map_err(|_: CodecError| ComposeError::ZidLength(spec.zid.len()))?;
    let cookie = cookie.map(held_cookie).transpose()?;
    let bodies: Vec<HeldBody<'_>> = chain.iter().map(HeldBody::of).collect();
    let parts = chain_parts(&chain, &bodies);
    let message = TransportInitParts {
        header: wire_const::T_MID_INIT,
        body: InitBodyParts {
            version: spec.version,
            cbyte: cbyte(spec.whatami, spec.zid.len()),
            zid: Bounded::lent(&zid),
            cookie: cookie.as_ref().map(Bounded::lent).into(),
            s: spec.size.map(|s| InitBodyS {
                sn_res: pack_sn_res(s.frame_sn_code, s.request_id_code),
                batch_size: s.batch_size,
            }),
        },
        extensions: held(&parts),
    };
    let mut wire = Vec::with_capacity(TransportInitWire::measure(&message).len());
    infallible(TransportInitWire::encode_form(
        &message,
        &mut VecSink::new(&mut wire),
    ));
    Ok(wire)
}

/// Compose an OPEN message.
///
/// `T` follows from the lease ([`lease_to_wire`]: a whole number of seconds
/// travels as seconds) unless the caller names the unit, `A` from the role, `Z`
/// from the chain; the cookie travels on the Syn only, behind its length.
pub fn compose_open(spec: &OpenSpec<'_>) -> Result<Vec<u8>, ComposeError> {
    let chain = chain_of(spec.extensions)?;
    let (in_seconds, wire_lease) = match spec.lease_unit {
        None => lease_to_wire(spec.lease_ms),
        Some(LeaseUnit::Milliseconds) => (false, spec.lease_ms),
        Some(LeaseUnit::Seconds) if spec.lease_ms.is_multiple_of(1000) => {
            (true, spec.lease_ms / 1000)
        }
        Some(LeaseUnit::Seconds) => {
            return Err(ComposeError::LeaseNotWholeSeconds {
                lease_ms: spec.lease_ms,
            })
        }
    };
    let cookie = match spec.role {
        OpenRole::Syn { cookie } => Some(cookie),
        OpenRole::Ack => None,
    };
    let cookie = cookie.map(held_cookie).transpose()?;
    let bodies: Vec<HeldBody<'_>> = chain.iter().map(HeldBody::of).collect();
    let parts = chain_parts(&chain, &bodies);
    let message = TransportOpenParts {
        header: if in_seconds {
            wire_const::T_MID_OPEN | wire_const::FLAG_T_OPEN_T
        } else {
            wire_const::T_MID_OPEN
        },
        body: OpenBodyParts {
            lease: wire_lease,
            initial_sn: spec.initial_sn,
            cookie: cookie.as_ref().map(Bounded::lent).into(),
        },
        extensions: held(&parts),
    };
    let mut wire = Vec::with_capacity(TransportOpenWire::measure(&message).len());
    infallible(TransportOpenWire::encode_form(
        &message,
        &mut VecSink::new(&mut wire),
    ));
    Ok(wire)
}

/// Compose a CLOSE message: `S` set for a whole-session close, clear for a
/// link-only one, then the reason byte as given, written by the message's
/// document with no chain.
pub fn compose_close(reason: u8, session: bool) -> Vec<u8> {
    let message = TransportCloseParts {
        header: if session {
            wire_const::T_MID_CLOSE | wire_const::FLAG_T_CLOSE_S
        } else {
            wire_const::T_MID_CLOSE
        },
        body: CloseParts { reason },
        extensions: Maybe::none(),
    };
    let mut wire = Vec::with_capacity(2);
    infallible(TransportCloseWire::encode_form(
        &message,
        &mut VecSink::new(&mut wire),
    ));
    wire
}

/// Compose a KEEPALIVE message: the header byte and an empty body, written by
/// the message's document with no chain.
pub fn compose_keep_alive() -> Vec<u8> {
    let message = TransportKeepAliveParts {
        header: wire_const::T_MID_KEEP_ALIVE,
        extensions: Maybe::none(),
    };
    let mut wire = Vec::with_capacity(1);
    infallible(TransportKeepAliveWire::encode_form(
        &message,
        &mut VecSink::new(&mut wire),
    ));
    wire
}

/// Compose a FRAME message.
pub fn compose_frame(spec: &FrameSpec<'_>) -> Result<Vec<u8>, ComposeError> {
    let priority = check_priority(spec.priority)?;
    Ok(build_frame_wire(
        spec.sn,
        spec.payload,
        spec.reliable,
        priority,
    ))
}

/// Compose a FRAGMENT message.
pub fn compose_fragment(spec: &FragmentSpec<'_>) -> Result<Vec<u8>, ComposeError> {
    let priority = check_priority(spec.priority)?;
    Ok(build_fragment_wire(
        spec.sn,
        spec.payload,
        spec.reliable,
        spec.more,
        spec.first,
        spec.drop_marker,
        priority,
    ))
}

/// Put `body` behind the length prefix `framing` calls for.
///
/// The 16-bit prefix is the `StreamEnvelope` codec the streamed links use. The
/// 32-bit one has no codec: the LowLatency link writes
/// `(buffer.len() - 4) as u32` little-endian into the first four bytes
/// (`io/zenoh-transport/src/unicast/lowlatency/link.rs` @
/// `len = (buffer.len() - 4) as u32;`), and
/// `wz-runtime-tokio`'s stream driver writes the same four bytes by hand.
pub fn frame_unit(framing: Framing, body: &[u8]) -> Result<Vec<u8>, ComposeError> {
    if body.len() as u64 > framing.max_body() {
        return Err(ComposeError::UnitTooLong {
            len: body.len(),
            max: framing.max_body(),
        });
    }
    Ok(match framing {
        Framing::Datagram => body.to_vec(),
        Framing::TcpStream => StreamEnvelope {
            payload_len: body.len() as u16,
            // The length check above is the prefix's own bound.
            payload: Bytes::try_from(body).map_err(|_: CodecError| ComposeError::UnitTooLong {
                len: body.len(),
                max: framing.max_body(),
            })?,
        }
        .encode_to_vec(),
        Framing::LowLatencyStream => {
            let mut wire = Vec::with_capacity(body.len().saturating_add(4));
            wire.extend_from_slice(&(body.len() as u32).to_le_bytes());
            wire.extend_from_slice(body);
            wire
        }
    })
}

#[cfg(test)]
mod tests;

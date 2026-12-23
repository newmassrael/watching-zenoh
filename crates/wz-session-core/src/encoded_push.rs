// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A Push a router received, encoded once for its fan-out to leaf sessions.
//!
//! A client is a leaf: it is sent a Put under its key as a literal and naming no routing source
//! ([`RelayPush`]). [`RelayPush::encode`] makes that message's bytes from the bytes the Put arrived
//! as, without making the Put whole: a literal head is written for the key, the extensions are
//! copied but the routing source's, and the body is copied, with the timestamp the router stamps
//! written into a Put's. A Put the receive lent is read where its frame lies
//! ([`RoutedPush::Lent`]); one held whole is written by its own writer into the bytes being made
//! and edited there. Only the router
//! reaches this module, so a build without a fan-out links nothing of it.
//!
//! A Push is written header, key expression, extensions, body (`PushWire::encode_source` in
//! `out/wz-codecs/push.rs`), and only the header's `N` and `M` flags and the key expression depend
//! on the key form a destination is sent. So the encoding is kept split where the key expression
//! ends ([`EncodedPush`]): a session frames the head of its key form ([`PushHead`]) followed by the
//! extensions and body every session shares ([`SplicedPush`]), and what the send decides before it
//! builds a frame (the QoS, whether the payload is shared memory, the class the network counters
//! charge) is read off the Put once, when it is encoded, not by each session from a message.

use alloc::vec::Vec;

use sce_forge_runtime::codec::{Bounded, Bytes, CodecError, SceCursor, SceSink, Text, VecSink};
use wz_codecs::ext_entry::{ExtEntryView, ExtEntryWire};
use wz_codecs::push::PushView;
use wz_codecs::timestamp::{TimestampParts, TimestampWire};
use wz_codecs::wireexpr::{WireexprForm, WireexprVariantForm, WireexprWire};
use wz_codecs::wireexpr_local::{WireexprLocalParts, WireexprLocalWire};

use crate::ext_header::{ext_eid, EXT_FLAG_Z};
use crate::ext_nodeid::NODEID_EXT_HEADER;
use crate::push_routing_context::HOPLIMIT_EXT_HEADER;
use crate::routed_push::RoutedPush;
use crate::sample::{QosLevel, TimestampHint};
use crate::wire::PushOwned;

/// The `N` flag of the Push header: the key expression carries a suffix.
const FLAG_PUSH_N: u8 = 0x20;
/// The `M` flag of the Push header: the key expression's id is in the sender's mapping.
const FLAG_PUSH_M: u8 = 0x40;
/// The `Z` flag of the Push header: an extension chain follows the key expression.
const FLAG_PUSH_Z: u8 = 0x80;
/// The `T` flag of a Put's header: a timestamp follows it.
const FLAG_PUT_T: u8 = 0x20;
/// The bits of a body's header that name its message, and the Put's name among them.
const BODY_ID_MASK: u8 = 0x1F;
const BODY_ID_PUT: u8 = 0x01;

/// What a router rewrites of a Push it relays: the key form it is sent under, the routing source
/// it names and the hop budget it carries. Every other byte of it is sent as it came, but the
/// timestamp the router stamps a Put with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rewrite {
    /// Whether a literal the Push came under is kept as it came
    /// ([`crate::push_build::reliteralize_push`]), or every key is written as the sender's literal
    /// ([`crate::push_build::set_push_keyexpr_literal`]). An alias is written as a literal either way.
    pub keeps_literal: bool,
    /// The routing source the Push names, `0` for none
    /// ([`crate::push_routing_context::set_push_source`]), `None` to leave the one it came with.
    pub source: Option<u16>,
    /// The hop budget it carries, `None` to leave the one it came with
    /// ([`crate::push_routing_context::set_push_hoplimit`]).
    pub hop: Option<u16>,
}

impl Rewrite {
    /// A Push delivered to a leaf: under a literal, naming no source, its hop budget as it came.
    pub const LEAF: Self = Self {
        keeps_literal: true,
        source: Some(0),
        hop: None,
    };

    /// A Push only re-keyed, under a literal, as a group with no alias of its sender's is sent
    /// one: its routing source and its hop budget as they came.
    pub const LITERAL: Self = Self {
        keeps_literal: true,
        source: None,
        hop: None,
    };

    /// A Push this node re-forwards on a mesh: as a literal, naming `source`, this node's id for
    /// its origin in the mesh's tree, with `hop` hops left.
    pub const fn transit(source: u16, hop: u16) -> Self {
        Self {
            keeps_literal: false,
            source: Some(source),
            hop: Some(hop),
        }
    }

    /// A Push this node sends into a mesh as its own origin: naming no source, with a fresh budget
    /// of `hop` hops.
    pub const fn originated(hop: u16) -> Self {
        Self {
            keeps_literal: true,
            source: Some(0),
            hop: Some(hop),
        }
    }
}

/// A Push a router received, as it relays it: under its key as a literal, with the routing source
/// and the hop budget of its [`Rewrite`], and with the timestamp the router stamped it with. The
/// message [`Self::to_push`] makes, and the bytes [`Self::encode`] writes without making it.
///
/// Nothing is written until the bytes are made: the head is kept as its parts and the rest is read
/// where the Push lies, so a relay whose faces are lent the received Push makes no bytes at all.
#[derive(Debug, Clone)]
pub struct RelayPush<'a> {
    /// The received Push when it is held whole and is already what it is relayed as.
    as_received: Option<&'a PushOwned>,
    /// The header the Push is relayed under, its `Z` flag clear.
    header: u8,
    /// The suffix of the literal key expression the Push is relayed under, held for the key's parts
    /// to lend it ([`Self::key`]).
    suffix: Option<Text<'a, 65535>>,
    /// Whether the head is the received Push's own, kept as it came.
    kept: bool,
    /// Where the bytes after the key expression are read from.
    received: Received<'a>,
    rewrite: Rewrite,
    /// The timestamp written into the Put's body, and the bytes of the one it replaces.
    stamp: Option<(TimestampHint, usize)>,
    /// The timestamp the Push is relayed with: the stamp, else the one the Put arrived with.
    timestamp: Option<TimestampHint>,
    keyexpr: &'a str,
    qos: QosLevel,
    #[cfg(feature = "transport-shm")]
    shared_memory: bool,
    #[cfg(feature = "transport-stats")]
    class: crate::stats::NetworkStatsClass,
}

/// Where the bytes of a relayed Push after its key expression are read from.
#[derive(Debug, Clone, Copy)]
enum Received<'a> {
    /// The bytes the receive lent: the chain, `chain_len` bytes, then the body.
    Lent { tail: &'a [u8], chain_len: usize },
    /// The Push held whole, written by its own writer into the bytes being made.
    Held(&'a PushOwned),
}

impl<'a> RelayPush<'a> {
    /// `received`, held whole, as it is delivered to a leaf under `keyexpr`, the key the router
    /// resolved it to, with no timestamp of the router's ([`Self::of`], [`Rewrite::LEAF`]).
    pub fn leaf(received: &'a PushOwned, keyexpr: &'a str) -> Result<Self, CodecError> {
        Self::of(RoutedPush::Held(received), keyexpr, None, Rewrite::LEAF)
    }

    /// `received` as it is relayed under `keyexpr`, the key the router resolved it to, rewritten
    /// by `rewrite`, a Put stamped with `stamp`. A Push whose key is a literal kept as it came
    /// does not read `keyexpr` for its bytes. A stamp is written into a Put only, and only by a
    /// build that carries a timestamp, as [`crate::push_build::set_push_timestamp`] writes it.
    /// `LengthOutOfRange` for a key past the protocol's `u16` length, which no literal carries;
    /// a codec error for received bytes that do not hold the chain and body their view was read
    /// with.
    pub fn of<'f: 'a>(
        received: RoutedPush<'a, 'f>,
        keyexpr: &'a str,
        stamp: Option<TimestampHint>,
        rewrite: Rewrite,
    ) -> Result<Self, CodecError> {
        let key = received.key();
        // A literal is kept only when it is the key the Push is relayed under: a router relays a
        // key not in canon form under its form.
        let kept = key.id == 0 && rewrite.keeps_literal && key.suffix == Some(keyexpr);
        let unflagged = received_header(received) & !(FLAG_PUSH_N | FLAG_PUSH_M | FLAG_PUSH_Z);
        let (header, suffix, keyexpr) = if kept {
            // The received key as it came: its suffix, and the mapping its header named.
            let suffix = key
                .suffix
                .map(crate::codec_owned::sent_suffix::<65535>)
                .transpose()?;
            let header = unflagged
                | if suffix.is_some() { FLAG_PUSH_N } else { 0 }
                | if key.senders { FLAG_PUSH_M } else { 0 };
            (header, suffix, key.suffix.unwrap_or_default())
        } else {
            // A literal is in the sender's mapping and carries its key as a suffix.
            let suffix = crate::codec_owned::sent_suffix::<65535>(keyexpr)?;
            (unflagged | FLAG_PUSH_N | FLAG_PUSH_M, Some(suffix), keyexpr)
        };
        let (read_from, names_source) = match received {
            RoutedPush::Lent(_, tail) => {
                let (chain_len, names_source) = read_chain(received_header(received), tail)?;
                (Received::Lent { tail, chain_len }, names_source)
            }
            RoutedPush::Held(push) => (
                Received::Held(push),
                crate::push_routing_context::push_names_a_source(push),
            ),
        };
        #[cfg(feature = "pubsub-timestamp")]
        let stamp = match stamp.filter(|_| received.is_put()) {
            Some(stamp) => {
                let replaced = match read_from {
                    Received::Lent { tail, chain_len } => {
                        carried_timestamp_len(tail.get(chain_len..).unwrap_or_default())?
                    }
                    Received::Held(push) => held_timestamp_len(push)?,
                };
                Some((stamp, replaced))
            }
            None => None,
        };
        #[cfg(not(feature = "pubsub-timestamp"))]
        let stamp: Option<(TimestampHint, usize)> = {
            let _ = stamp;
            None
        };
        let timestamp = match &stamp {
            Some((stamp, _)) => Some(stamp.clone()),
            None => received.timestamp(),
        };
        let source_kept = match rewrite.source {
            None => true,
            Some(source) => source == 0 && !names_source,
        };
        let unchanged = kept && source_kept && rewrite.hop.is_none();
        let as_received = match received {
            RoutedPush::Held(push) if unchanged && stamp.is_none() => Some(push),
            _ => None,
        };
        Ok(Self {
            as_received,
            header,
            suffix,
            kept,
            received: read_from,
            rewrite,
            stamp,
            timestamp,
            keyexpr,
            qos: received.qos(),
            #[cfg(feature = "transport-shm")]
            shared_memory: received.carries_shared_memory(),
            #[cfg(feature = "transport-stats")]
            class: received.stats_class_under(keyexpr),
        })
    }

    /// The received Push itself when it is held whole and already what it is relayed as: a literal
    /// kept as it came, naming no source and none to be named, its hop budget left, and the router
    /// stamped it with nothing.
    pub fn as_received(&self) -> Option<&'a PushOwned> {
        self.as_received
    }

    /// Whether the received Push is already what it is relayed as ([`Self::as_received`]).
    pub fn is_as_received(&self) -> bool {
        self.as_received.is_some()
    }

    /// The QoS the Push is sent with, which decides whether a send of it may be dropped.
    pub fn qos(&self) -> QosLevel {
        self.qos
    }

    /// The payload bytes of the Put relayed, none of another body ([`RoutedPush::payload_len`]):
    /// what a destination that holds the Push counts it at, as it counts a message of its own.
    /// Read where the received Push lies when asked, so a fan-out no destination holds reads none.
    pub fn payload_len(&self) -> usize {
        match self.received {
            Received::Lent { tail, chain_len } => {
                lent_payload_len(tail.get(chain_len..).unwrap_or_default())
            }
            Received::Held(push) => RoutedPush::Held(push).payload_len(),
        }
    }

    /// Whether the Push's payload may be held in shared memory, which a session maps for its own
    /// peer and so cannot be sent as shared bytes ([`RoutedPush::carries_shared_memory`]).
    #[cfg(feature = "transport-shm")]
    pub fn carries_shared_memory(&self) -> bool {
        self.shared_memory
    }

    /// The timestamp the Push is relayed with: the router's when it stamped the Put, else the one
    /// the Put arrived with.
    pub fn timestamp(&self) -> Option<&TimestampHint> {
        self.timestamp.as_ref()
    }

    /// The message relayed, for a destination that must hold one of its own: the bytes
    /// [`Self::encode`] writes, read back as the owned message.
    pub fn to_push(&self) -> Result<PushOwned, CodecError> {
        match self.received {
            Received::Lent { .. } => self.encode().to_push(),
            Received::Held(push) => self.rewritten_copy(push),
        }
    }

    /// [`Self::to_push`] of a Push held whole: a copy of it rewritten by the owned setters, whose
    /// encoding is the bytes [`Self::encode`] writes. Writing those bytes only to read them back
    /// would ask for a buffer, with the stamp's room, that the copy does not need.
    fn rewritten_copy(&self, push: &PushOwned) -> Result<PushOwned, CodecError> {
        let mut made = if self.kept {
            push.clone()
        } else {
            let mut made = push.clone();
            crate::push_build::set_push_keyexpr_literal(&mut made, self.keyexpr)?;
            made
        };
        if let Some(source) = self.rewrite.source {
            crate::push_routing_context::set_push_source(&mut made, source)?;
        }
        if let Some(hop) = self.rewrite.hop {
            crate::push_routing_context::set_push_hoplimit(&mut made, hop)?;
        }
        if let Some((stamp, _)) = &self.stamp {
            crate::push_build::set_push_timestamp(&mut made, stamp)?;
        }
        Ok(made)
    }

    /// The key the Push is relayed under.
    pub fn keyexpr(&self) -> &'a str {
        self.keyexpr
    }

    /// The bytes of the message relayed: the literal head, the received extensions but the routing
    /// source's and the hop budget's where the rewrite names one, then the source and the hop budget the
    /// rewrite names, appended as the owned setters append them, each entry with its chain flag set
    /// but the last's, then the received body, stamped when the router stamped it. One buffer is
    /// asked for, and the vector refuses no write, so the encode has no failure.
    pub fn encode(&self) -> EncodedPush {
        let (bytes, tail_at) = match self.received {
            Received::Lent { tail, chain_len } => self.encode_lent(tail, chain_len),
            Received::Held(push) => self.encode_held(push),
        };
        #[cfg(feature = "transport-stats")]
        let keyexpr_at = tail_at.saturating_sub(self.keyexpr.len())..tail_at;
        #[cfg(feature = "transport-stats")]
        debug_assert_eq!(
            bytes.get(keyexpr_at.clone()),
            Some(self.keyexpr.as_bytes()),
            "a literal key expression ends with its key"
        );
        EncodedPush {
            bytes,
            tail_at,
            qos: self.qos,
            #[cfg(feature = "session-extshm")]
            shared_memory: self.shared_memory,
            #[cfg(feature = "transport-stats")]
            class: self.class,
            #[cfg(feature = "transport-stats")]
            keyexpr_at,
        }
    }

    /// [`Self::encode`] of the bytes the receive lent: the head, then the entries kept and the
    /// body copied from where they lie. The bytes and where the head ends.
    fn encode_lent(&self, tail: &[u8], chain_len: usize) -> (Vec<u8>, usize) {
        let body = tail.get(chain_len..).unwrap_or_default();
        let mut bytes = Vec::with_capacity(
            self.head_len()
                .saturating_add(tail.len())
                .saturating_add(STAMP_ROOM),
        );
        self.write_head(&mut bytes);
        let tail_at = bytes.len();
        let mut last = None;
        for entry in chain_entries(tail.get(..chain_len).unwrap_or_default()) {
            if self.rewritten(entry.first().copied().unwrap_or_default()) {
                continue;
            }
            last = Some(append_entry(&mut bytes, entry));
        }
        let mut room = [0u8; APPENDED_ROOM];
        let (appended, appended_last) = self.appended_entries(&mut room);
        let at = bytes.len();
        bytes.extend_from_slice(appended);
        if let Some(offset) = appended_last {
            last = Some(at.saturating_add(offset));
        }
        close_chain(&mut bytes, last);
        match (&self.stamp, body.split_first()) {
            (Some((stamp, replaced)), Some((&put_header, rest))) => {
                bytes.push(put_header | FLAG_PUT_T);
                write_timestamp(&mut bytes, stamp);
                bytes.extend_from_slice(rest.get(*replaced..).unwrap_or_default());
            }
            _ => bytes.extend_from_slice(body),
        }
        (bytes, tail_at)
    }

    /// [`Self::encode`] of a Push held whole: the Push written by its own writer into the one
    /// buffer, behind the literal head when the key is not kept, then edited in place: its own head
    /// taken out, the entries the rewrite names taken out, the appended entries put in their room
    /// and the body stamped. The bytes and where the head ends.
    fn encode_held(&self, push: &PushOwned) -> (Vec<u8>, usize) {
        let chain: &[crate::wire::parts::ExtEntryOwned] = push
            .extensions
            .as_option()
            .map(core::ops::Deref::deref)
            .map_or(&[], |chain| chain.as_slice());
        let mut room = [0u8; APPENDED_ROOM];
        let (appended, appended_last) = self.appended_entries(&mut room);
        let stamp_room = if self.stamp.is_some() { STAMP_ROOM } else { 0 };
        let literal_head = if self.kept { 0 } else { self.head_len() };
        let mut bytes = Vec::with_capacity(
            literal_head
                .saturating_add(wz_codecs::push::PushWire::measure(push).len())
                .saturating_add(appended.len())
                .saturating_add(stamp_room),
        );
        if !self.kept {
            self.write_head(&mut bytes);
        }
        match push.encode(&mut VecSink::new(&mut bytes)) {
            Ok(()) => {}
            Err(never) => match never {},
        }
        let received_head = WireexprWire::measure(&push.keyexpr).len().saturating_add(1);
        let tail_at = if self.kept {
            // The received head is the head kept; only its header's flags are this relay's.
            if let Some(header) = bytes.first_mut() {
                *header = self.header;
            }
            received_head
        } else {
            literal_head
        };
        // The entries kept move down over the received head and the entries taken out. Every
        // offset is inside the bytes just written: an entry moves down, never up.
        let mut from = literal_head.saturating_add(received_head);
        let mut to = tail_at;
        let mut last = None;
        for entry in chain {
            let end = from.saturating_add(ExtEntryWire::measure(entry).len());
            if !self.rewritten(entry.header) {
                bytes.copy_within(from..end, to);
                if let Some(header) = bytes.get_mut(to) {
                    *header |= EXT_FLAG_Z;
                }
                last = Some(to);
                to = to.saturating_add(end.saturating_sub(from));
            }
            from = end;
        }
        // The body starts at `from`; the appended entries take the room before it.
        replace_range(&mut bytes, to..from, appended);
        if let Some(offset) = appended_last {
            last = Some(to.saturating_add(offset));
        }
        close_chain(&mut bytes, last);
        let body_at = to.saturating_add(appended.len());
        if let Some((stamp, replaced)) = &self.stamp {
            if let Some(put_header) = bytes.get_mut(body_at) {
                *put_header |= FLAG_PUT_T;
                let mut written = [0u8; STAMP_ROOM];
                let stamped = timestamp_bytes(stamp, &mut written);
                let at = body_at.saturating_add(1);
                replace_range(&mut bytes, at..at.saturating_add(*replaced), stamped);
            }
        }
        (bytes, tail_at)
    }

    /// The literal key expression the Push is relayed under, as the codec's parts: id 0, and the
    /// suffix this relay holds.
    fn key(&self) -> WireexprLocalParts<'_> {
        WireexprLocalParts {
            id: 0,
            suffix: self.suffix.as_ref().map(Bounded::lent).into(),
        }
    }

    /// The bytes of the head: the header, then the key expression.
    fn head_len(&self) -> usize {
        WireexprLocalWire::measure(&self.key())
            .len()
            .saturating_add(1)
    }

    /// Write the head into `bytes`.
    fn write_head(&self, bytes: &mut Vec<u8>) {
        bytes.push(self.header);
        match WireexprLocalWire::encode_form(&self.key(), &mut VecSink::new(bytes)) {
            Ok(()) => {}
            Err(never) => match never {},
        }
    }

    /// Whether the entry of `header` is one the rewrite takes out: the routing source's or the hop
    /// budget's, where the rewrite names one.
    fn rewritten(&self, header: u8) -> bool {
        (self.rewrite.source.is_some() && names_the_source(header))
            || (self.rewrite.hop.is_some() && names_the_hop(header))
    }

    /// The entries the rewrite appends after the chain, the source and then the hop budget, each
    /// with its chain flag set, written into `room`; and where the last one starts in them.
    fn appended_entries<'r>(&self, room: &'r mut [u8; APPENDED_ROOM]) -> (&'r [u8], Option<usize>) {
        let entries = [
            self.rewrite
                .source
                .filter(|source| *source != 0)
                .map(|source| (NODEID_EXT_HEADER, u64::from(source))),
            self.rewrite
                .hop
                .map(|hop| (HOPLIMIT_EXT_HEADER, u64::from(hop))),
        ];
        let mut len = 0usize;
        let mut last = None;
        let mut entry_room = [0u8; Z64_ENTRY_ROOM];
        for (header, value) in entries.into_iter().flatten() {
            let entry = z64_entry(&mut entry_room, header, value);
            let end = len.saturating_add(entry.len());
            if let Some(place) = room.get_mut(len..end) {
                place.copy_from_slice(entry);
                if let Some(first) = place.first_mut() {
                    *first |= EXT_FLAG_Z;
                }
                last = Some(len);
                len = end;
            }
        }
        (room.get(..len).unwrap_or_default(), last)
    }
}

/// The most bytes a stamp adds to a Put: the time and the id's length as integers of the protocol,
/// and an id of sixteen bytes.
const STAMP_ROOM: usize = 27;

/// The header of the received Push.
fn received_header(received: RoutedPush<'_, '_>) -> u8 {
    match received {
        RoutedPush::Lent(push, _) => push.header,
        RoutedPush::Held(push) => push.header,
    }
}

/// The head of a Push under `key`: `header` with its `N` and `M` flags following the key's form, as
/// the Push's writer sets them, then the key expression.
fn head_of<K: WireexprForm + ?Sized>(header: u8, key: &K) -> Vec<u8> {
    let n = WireexprWire::input_n(key);
    let m = matches!(
        WireexprForm::body(key),
        WireexprVariantForm::WireexprLocal(_)
    );
    let header = (header & !(FLAG_PUSH_N | FLAG_PUSH_M))
        | if n { FLAG_PUSH_N } else { 0 }
        | if m { FLAG_PUSH_M } else { 0 };
    let mut bytes = Vec::with_capacity(WireexprWire::measure(key).len().saturating_add(1));
    bytes.push(header);
    match WireexprWire::encode_form(key, &mut VecSink::new(&mut bytes)) {
        Ok(()) => {}
        Err(never) => match never {},
    }
    bytes
}

/// The most bytes [`RelayPush::appended_entries`] writes: two entries of [`Z64_ENTRY_ROOM`].
const APPENDED_ROOM: usize = 2 * Z64_ENTRY_ROOM;

/// Close a chain whose last entry starts at `last`: that entry's chain flag taken off and the
/// Push header's `Z` flag set. With no entry the header keeps the clear flag it was written with.
fn close_chain(bytes: &mut [u8], last: Option<usize>) {
    let Some(at) = last else {
        return;
    };
    if let Some(header) = bytes.get_mut(at) {
        *header &= !EXT_FLAG_Z;
    }
    if let Some(header) = bytes.first_mut() {
        *header |= FLAG_PUSH_Z;
    }
}

/// Put `with` in the place of the bytes of `bytes` at `range`, moving what follows it. Within
/// the room the caller reserved nothing is allocated.
fn replace_range(bytes: &mut Vec<u8>, range: core::ops::Range<usize>, with: &[u8]) {
    let len = bytes.len();
    let start = range.start.min(len);
    let end = range.end.clamp(start, len);
    let with_end = start.saturating_add(with.len());
    if with_end > end {
        bytes.resize(len.saturating_add(with_end.saturating_sub(end)), 0);
    }
    bytes.copy_within(end..len, with_end);
    bytes.truncate(with_end.saturating_add(len.saturating_sub(end)));
    if let Some(place) = bytes.get_mut(start..with_end) {
        place.copy_from_slice(with);
    }
}

/// `stamp` as a Put carries its timestamp (`TimestampWire`), written into `room`: nothing for a
/// stamp whose id no timestamp holds, as [`write_timestamp`] writes nothing for it.
fn timestamp_bytes<'r>(stamp: &TimestampHint, room: &'r mut [u8; STAMP_ROOM]) -> &'r [u8] {
    let Ok(zid) = Bytes::<'_, 16>::try_from(stamp.zid.as_slice()) else {
        return &[];
    };
    let parts = TimestampParts {
        time: stamp.time,
        zid: Bounded::lent(&zid),
    };
    let len = TimestampWire::write_window(&parts, room.as_mut_slice()).unwrap_or(0);
    room.get(..len).unwrap_or_default()
}

/// The bytes of the timestamp a held Push's Put carries after its header, none when it carries
/// none: what a stamp replaces, measured with nothing written.
#[cfg(feature = "pubsub-timestamp")]
fn held_timestamp_len(push: &PushOwned) -> Result<usize, CodecError> {
    let Some(carried) = crate::push_build::read_push_timestamp(push) else {
        return Ok(0);
    };
    let zid = Bytes::<'_, 16>::try_from(carried.zid.as_slice())?;
    Ok(TimestampWire::measure(&TimestampParts {
        time: carried.time,
        zid: Bounded::lent(&zid),
    })
    .len())
}

/// How many bytes of `tail` the chain of a Push with `header` occupies, and whether it names a
/// routing source. A chain the bytes do not hold whole is the codec's refusal of them.
fn read_chain(header: u8, tail: &[u8]) -> Result<(usize, bool), CodecError> {
    if header & FLAG_PUSH_Z == 0 {
        return Ok((0, false));
    }
    let mut cursor = SceCursor::new(tail);
    let mut names_source = false;
    loop {
        let entry = ExtEntryView::decode(&mut cursor)?;
        names_source |= names_the_source(entry.header);
        if entry.header & EXT_FLAG_Z == 0 {
            return Ok((tail.len().saturating_sub(cursor.remaining()), names_source));
        }
    }
}

/// The entries of `chain`, a whole chain [`read_chain`] measured, each as the bytes it occupies.
fn chain_entries(chain: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut cursor = SceCursor::new(chain);
    core::iter::from_fn(move || {
        let before = cursor.remaining();
        let at = chain.len().saturating_sub(before);
        ExtEntryView::decode(&mut cursor).ok()?;
        chain.get(at..at.saturating_add(before.saturating_sub(cursor.remaining())))
    })
}

/// The payload bytes of `body`, the body of a Push the receive lent, read as the receive read it
/// ([`crate::put_payload::view_payload_len`]): none of a body that is no Put, or does not read.
fn lent_payload_len(body: &[u8]) -> usize {
    if body.first().map(|header| header & BODY_ID_MASK) != Some(BODY_ID_PUT) {
        return 0;
    }
    wz_codecs::msg_put::MsgPutView::decode(&mut SceCursor::new(body))
        .map_or(0, |put| crate::put_payload::view_payload_len(&put))
}

/// The bytes of the timestamp a Put's `body` carries after its header, none when its `T` flag is
/// clear. A timestamp the bytes do not hold whole is the codec's refusal of them.
#[cfg(feature = "pubsub-timestamp")]
fn carried_timestamp_len(body: &[u8]) -> Result<usize, CodecError> {
    let Some((&put_header, rest)) = body.split_first() else {
        return Err(CodecError::NeedMoreBytes);
    };
    if put_header & FLAG_PUT_T == 0 {
        return Ok(0);
    }
    let mut cursor = SceCursor::new(rest);
    let _time = cursor.read_vle_u64()?;
    let zid_len = cursor.read_vle_u64()?;
    cursor.advance(usize::try_from(zid_len).map_err(|_| CodecError::LengthOutOfRange)?)?;
    Ok(rest.len().saturating_sub(cursor.remaining()))
}

/// Write `stamp` as a Put carries its timestamp (`TimestampWire`).
fn write_timestamp(bytes: &mut Vec<u8>, stamp: &TimestampHint) {
    let Ok(zid) = Bytes::<'_, 16>::try_from(stamp.zid.as_slice()) else {
        return;
    };
    let parts = TimestampParts {
        time: stamp.time,
        zid: Bounded::lent(&zid),
    };
    match TimestampWire::encode_form(&parts, &mut VecSink::new(bytes)) {
        Ok(()) => {}
        Err(never) => match never {},
    }
}

/// Whether `header` is the routing source's, by the extension's identity, as
/// [`crate::ext_nodeid::set_source`] tells the entry it takes out.
fn names_the_source(header: u8) -> bool {
    ext_eid(header) == ext_eid(NODEID_EXT_HEADER)
}

/// Whether `header` is the hop budget's, by the extension's identity, as
/// [`crate::ext_nodeid::set_z64_ext`] tells the entry it replaces.
fn names_the_hop(header: u8) -> bool {
    ext_eid(header) == ext_eid(HOPLIMIT_EXT_HEADER)
}

/// Append `entry` to `bytes` with its chain flag set, as an entry that another follows: where it
/// starts, for the last one appended to have the flag taken off.
fn append_entry(bytes: &mut Vec<u8>, entry: &[u8]) -> usize {
    let at = bytes.len();
    bytes.extend_from_slice(entry);
    if let Some(header) = bytes.get_mut(at) {
        *header |= EXT_FLAG_Z;
    }
    at
}

/// The entry of a 64-bit integer extension of `header` holding `value`, written into `room`, as
/// [`crate::ext_nodeid::set_z64_ext`] makes one: the header, then the value as an integer of the
/// protocol.
fn z64_entry(room: &mut [u8; Z64_ENTRY_ROOM], header: u8, value: u64) -> &[u8] {
    let [first, body @ ..] = room;
    *first = header;
    let len = wz_codecs::vle::encode_zint_out(body, value);
    room.get(..len.saturating_add(1)).unwrap_or_default()
}

/// The most bytes an entry [`z64_entry`] writes takes: its header and the longest integer.
const Z64_ENTRY_ROOM: usize = 1 + wz_codecs::vle::VLE_LEN;

/// A Push encoded once for every session of a fan-out, kept split where its key expression ends:
/// the header and key expression of the key form it was encoded under, then the extensions and the
/// body every key form shares. With it, what a session decides before it builds the frame, read
/// off the Push when it was encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedPush {
    bytes: Vec<u8>,
    tail_at: usize,
    qos: QosLevel,
    #[cfg(feature = "session-extshm")]
    shared_memory: bool,
    #[cfg(feature = "transport-stats")]
    class: crate::stats::NetworkStatsClass,
    /// Where the key's text is in `bytes`: the end of the literal key expression's suffix.
    #[cfg(feature = "transport-stats")]
    keyexpr_at: core::ops::Range<usize>,
}

impl EncodedPush {
    /// The message these bytes encode, read back owned, for a destination that must hold one of
    /// its own.
    pub fn to_push(&self) -> Result<PushOwned, CodecError> {
        let view = PushView::decode(&mut SceCursor::new(&self.bytes))?;
        crate::wire::push_of_view(&view)
    }

    /// The whole Push, under the key form it was encoded under.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The extensions and the body, which every key form shares.
    pub fn tail(&self) -> &[u8] {
        // `tail_at` is where the encoder put the end of the head.
        self.bytes.get(self.tail_at..).unwrap_or_default()
    }

    /// The Push under the key form it was encoded under.
    pub fn spliced(&self) -> SplicedPush<'_> {
        SplicedPush {
            head: self.bytes.get(..self.tail_at).unwrap_or_default(),
            encoded: self,
        }
    }

    /// The header and key expression of the same Push under `key`, another key form of the same
    /// key (an id the destination's mapping holds, with or without a suffix): the header's `N` and
    /// `M` flags follow `key`, and the rest of it is the encoded Push's.
    pub fn head_for<K: WireexprForm + ?Sized>(&self, key: &K) -> PushHead {
        // An encoded Push starts with its header.
        PushHead {
            bytes: head_of(self.bytes.first().copied().unwrap_or_default(), key),
        }
    }

    /// The Push under the key form `head` was made for by [`Self::head_for`].
    pub fn spliced_under<'e>(&'e self, head: &'e PushHead) -> SplicedPush<'e> {
        SplicedPush {
            head: &head.bytes,
            encoded: self,
        }
    }

    /// The Push's QoS, whose congestion control decides whether a send may be dropped.
    pub fn qos(&self) -> QosLevel {
        self.qos
    }

    /// Whether the Push's payload is held in shared memory, which a session maps for its own peer
    /// and so cannot be sent as shared bytes.
    #[cfg(feature = "session-extshm")]
    pub fn carries_shared_memory(&self) -> bool {
        self.shared_memory
    }

    /// The class the network counters charge the Push to, before a session matches it against its
    /// own `stats/filters`.
    #[cfg(feature = "transport-stats")]
    pub fn stats_class(&self) -> crate::stats::NetworkStatsClass {
        self.class
    }

    /// The key the Push is sent under, which a session's `stats/filters` are matched against.
    #[cfg(feature = "transport-stats")]
    pub fn keyexpr(&self) -> Option<&str> {
        core::str::from_utf8(self.bytes.get(self.keyexpr_at.clone())?).ok()
    }
}

/// The header and key expression of an [`EncodedPush`] under one key form
/// ([`EncodedPush::head_for`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushHead {
    bytes: Vec<u8>,
}

/// A Push as a session frames it: the head of the key form it is sent under, then the extensions
/// and the body it shares with every other session of the fan-out.
#[derive(Debug, Clone, Copy)]
pub struct SplicedPush<'e> {
    head: &'e [u8],
    encoded: &'e EncodedPush,
}

impl SplicedPush<'_> {
    /// What the send reads of the Push besides its bytes.
    pub fn encoded(&self) -> &EncodedPush {
        self.encoded
    }

    /// The head this Push is spliced under, owned, or `None` when it is the head its bytes were
    /// encoded under: what a destination that keeps the Push for later keeps beside a counted
    /// reference to the shared bytes, so that a destination sent the encoded form keeps nothing.
    pub fn own_head(&self) -> Option<PushHead> {
        let encoded = self
            .encoded
            .bytes
            .get(..self.encoded.tail_at)
            .unwrap_or_default();
        (self.head != encoded).then(|| PushHead {
            bytes: self.head.to_vec(),
        })
    }

    /// The bytes the Push is framed as.
    pub fn encoded_len(&self) -> usize {
        self.head.len().saturating_add(self.encoded.tail().len())
    }

    /// Write the Push into `sink`: its head, then what it shares.
    pub fn write<K: SceSink>(&self, sink: &mut K) -> Result<(), K::Error> {
        sink.write_bytes(self.head)?;
        sink.write_bytes(self.encoded.tail())
    }

    /// The bytes the Push is framed as, in a vector of their own.
    pub fn to_vec(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.encoded_len());
        match self.write(&mut VecSink::new(&mut bytes)) {
            Ok(()) => {}
            Err(never) => match never {},
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext_header::EXT_ENC_ZBUF;
    use crate::push_build::{
        build_push_aliased, build_push_del_aliased, build_push_literal, reliteralize_push,
        set_push_timestamp,
    };
    use crate::push_routing_context::{push_names_a_source, set_push_source};
    use crate::wire::parts::{ExtEntryOwned, ExtEntryOwnedVariant, ExtZbufOwned};
    use alloc::string::String;
    use alloc::vec;
    use wz_codecs::ext_zint::ExtZint;

    const KEY: &str = "demo/leaf";
    const PAYLOAD: &[u8] = b"fan-out-payload";

    /// The routing source a Put names when it comes from a node of the mesh.
    fn source_entry() -> ExtEntryOwned {
        ExtEntryOwned {
            header: NODEID_EXT_HEADER,
            body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint { value: 7 }),
        }
    }

    /// A QoS that blocks, as `set_push_qos` writes it.
    fn qos_entry() -> ExtEntryOwned {
        let mut scratch = build_push_literal(KEY, b"").expect("a literal push");
        crate::declare_ext_qos::set_push_qos(
            &mut scratch,
            QosLevel::DEFAULT.with_congestion(crate::qos::CongestionControl::Block),
        )
        .expect("a qos");
        scratch
            .extensions
            .as_option()
            .map(core::ops::Deref::deref)
            .expect("a chain of the qos")[0]
            .clone()
    }

    /// The Push timestamp extension (id 2, a ZBuf), which a router carries as it came.
    fn timestamp_entry() -> ExtEntryOwned {
        let value: &[u8] = &[0x81, 0x01, 0x03, 0xAA, 0xBB, 0xCC];
        ExtEntryOwned {
            header: 0x02 | EXT_ENC_ZBUF,
            body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                value_len: value.len() as u64,
                value: crate::codec_owned::owned_bytes(value).expect("a short value"),
            }),
        }
    }

    /// `push` with `chain` as its extension chain, in that order.
    fn with_chain(mut push: PushOwned, chain: Vec<ExtEntryOwned>) -> PushOwned {
        crate::held_list::edit_chain(&mut push.extensions, |list| *list = Some(chain))
            .expect("a message's chain has no bound");
        push
    }

    /// The Puts a router fans out to leaves, each with the key a leaf is sent it under: a literal,
    /// an alias with no suffix, an alias with a suffix, and a Del under an alias; each with no
    /// extension, with each of a routing source, a QoS and a timestamp, and with them together
    /// in different orders, and a Put with a timestamp in its body too.
    fn received_puts() -> Vec<(String, PushOwned, &'static str)> {
        let sources: Vec<(&str, PushOwned, &'static str)> = vec![
            (
                "literal",
                build_push_literal(KEY, PAYLOAD).expect("a literal push"),
                KEY,
            ),
            (
                "alias",
                build_push_aliased(5, None, PAYLOAD).expect("an aliased push"),
                KEY,
            ),
            (
                "alias with suffix",
                build_push_aliased(5, Some("/x"), PAYLOAD).expect("an aliased push"),
                "demo/leaf/x",
            ),
            (
                "del under an alias",
                build_push_del_aliased(5, None).expect("an aliased del"),
                KEY,
            ),
        ];
        let chains: Vec<(&str, Vec<ExtEntryOwned>)> = vec![
            ("no extension", vec![]),
            ("source", vec![source_entry()]),
            ("qos", vec![qos_entry()]),
            ("timestamp", vec![timestamp_entry()]),
            (
                "qos, source, timestamp",
                vec![qos_entry(), source_entry(), timestamp_entry()],
            ),
            ("source, qos", vec![source_entry(), qos_entry()]),
            ("timestamp, source", vec![timestamp_entry(), source_entry()]),
        ];
        let mut cases = Vec::new();
        for (source, push, key) in &sources {
            for (chain, entries) in &chains {
                let case = alloc::format!("{source}, {chain}");
                cases.push((case, with_chain(push.clone(), entries.clone()), *key));
            }
        }
        let mut stamped = with_chain(
            build_push_aliased(5, None, PAYLOAD).expect("an aliased push"),
            vec![source_entry(), qos_entry()],
        );
        // A build without `pubsub-timestamp` leaves the body as it is, and the case is the one before.
        let _ = set_push_timestamp(
            &mut stamped,
            &crate::sample::TimestampHint::new(0x0123_4567, &[0xAA, 0xBB]).unwrap(),
        )
        .expect("a timestamp fits");
        cases.push((String::from("alias, body timestamp"), stamped, KEY));
        cases
    }

    /// What a leaf is sent: the received Push copied, re-keyed and its source reset.
    fn leaf_message(received: &PushOwned, keyexpr: &str) -> PushOwned {
        let mut push = reliteralize_push(received, keyexpr).expect("re-keyed");
        set_push_source(&mut push, 0).expect("the source taken out");
        push
    }

    /// The bytes written from a received Push are the encoding of the message a leaf is sent,
    /// whatever key it named and whatever extensions it carried, and the spliced frame (the head
    /// followed by what is shared) is the same bytes. Turned red by a writer that keeps the
    /// routing source, keeps the received key, leaves a header flag of the received key form, or
    /// splits the head anywhere but where the key expression ends.
    #[test]
    fn a_leaf_push_encodes_to_the_message_a_leaf_is_sent() {
        for (case, received, keyexpr) in received_puts() {
            let leaf = RelayPush::leaf(&received, keyexpr).expect("a literal key");
            let message = leaf_message(&received, keyexpr);
            assert!(!push_names_a_source(&message), "{case}");
            assert_eq!(
                leaf.to_push().expect("the message"),
                message,
                "{case}: the message made"
            );
            let full = message.encode_to_vec();
            let encoded = leaf.encode();
            assert_eq!(encoded.as_bytes(), &full[..], "{case}: the whole encoding");
            let spliced = encoded.spliced();
            assert_eq!(spliced.to_vec(), full, "{case}: the spliced frame");
            assert_eq!(spliced.encoded_len(), full.len(), "{case}");
            assert!(
                full.ends_with(encoded.tail()),
                "{case}: the shared part is the end of the message"
            );
            let head_len = full.len() - encoded.tail().len();
            assert_eq!(
                head_len,
                1 + WireexprWire::measure(&message.keyexpr).len(),
                "{case}: the head is the header and the key expression"
            );
        }
    }

    /// What the send decides before it frames the bytes is read off the received Push when it is
    /// encoded, and is what the message a leaf is sent would give it. Turned red by a QoS, a
    /// class or a key read from anything but the Put the bytes are of.
    #[test]
    fn a_leaf_push_carries_what_the_send_decides_by() {
        for (case, received, keyexpr) in received_puts() {
            let message = leaf_message(&received, keyexpr);
            let encoded = RelayPush::leaf(&received, keyexpr)
                .expect("a literal key")
                .encode();
            assert_eq!(
                encoded.qos(),
                crate::declare_ext_qos::read_push_qos(&message),
                "{case}"
            );
            #[cfg(feature = "session-extshm")]
            assert!(!encoded.carries_shared_memory(), "{case}");
            #[cfg(feature = "transport-stats")]
            {
                assert_eq!(
                    encoded.stats_class(),
                    crate::network_message::push_stats_class(&message, |_| None),
                    "{case}"
                );
                assert_eq!(encoded.keyexpr(), Some(keyexpr), "{case}");
            }
        }
    }

    /// The same Push under another key form a destination's mapping holds is the encoded tail
    /// behind the head of that form: a literal, an id, and an id with a suffix. Turned red by a
    /// head whose `N` or `M` flag does not follow its key form, or one that drops a flag of the
    /// header it was made from.
    #[test]
    fn a_head_of_another_key_form_splices_into_that_forms_message() {
        let forms = [
            (
                "literal",
                build_push_literal(KEY, b"").expect("a literal").keyexpr,
            ),
            (
                "id",
                build_push_aliased(9, None, b"").expect("an id").keyexpr,
            ),
            (
                "id with suffix",
                build_push_aliased(9, Some("/x"), b"")
                    .expect("an id with a suffix")
                    .keyexpr,
            ),
        ];
        for (case, received, keyexpr) in received_puts() {
            let message = leaf_message(&received, keyexpr);
            let encoded = RelayPush::leaf(&received, keyexpr)
                .expect("a literal key")
                .encode();
            for (form, key) in &forms {
                let mut under = message.clone();
                under.keyexpr = key.clone();
                let head = encoded.head_for(key);
                assert_eq!(
                    encoded.spliced_under(&head).to_vec(),
                    under.encode_to_vec(),
                    "{case}, under {form}"
                );
            }
        }
    }

    /// A destination that keeps a spliced Push keeps no head of its own for the form the bytes were
    /// encoded under, and an owned copy of any other form's head, which splices to the same bytes;
    /// the payload count is the Put's own, whatever its key form. Turned red by a head kept for the
    /// encoded form, or a payload counted from the encoding.
    #[test]
    fn a_kept_head_is_only_another_forms_and_the_payload_is_the_puts() {
        let id = build_push_aliased(9, None, b"").expect("an id").keyexpr;
        for (case, received, keyexpr) in received_puts() {
            let encoded = RelayPush::leaf(&received, keyexpr)
                .expect("a literal key")
                .encode();
            assert!(encoded.spliced().own_head().is_none(), "{case}");
            let head = encoded.head_for(&id);
            let kept = encoded
                .spliced_under(&head)
                .own_head()
                .expect("another form's head is kept");
            assert_eq!(kept, head, "{case}");
            let payload = match &received.body {
                crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) => {
                    crate::put_payload::payload_len(put)
                }
                _ => 0,
            };
            let relay = RelayPush::leaf(&received, keyexpr).expect("a literal key");
            assert_eq!(relay.payload_len(), payload, "{case}");
        }
    }

    /// A Push under an id of the receiver's mapping is re-keyed as one under the sender's: the head
    /// that is cut out is the received one, whatever its length and its `M` flag, and a literal
    /// in that arm keeps its own head. Turned red by an encoding that cuts the head by the length
    /// of the key it writes, or that takes the received `M` flag for the literal's.
    #[test]
    fn a_receiver_mapped_push_is_re_keyed_from_its_own_head() {
        let nonlocal = |id: u16, suffix: &str| {
            let mut push = build_push_aliased(5, Some("/x"), PAYLOAD).expect("an aliased push");
            push.keyexpr = crate::wire::parts::WireexprOwned {
                body: crate::wire::parts::WireexprOwnedVariant::WireexprNonlocal(
                    crate::wire::parts::WireexprNonlocalOwned {
                        id,
                        suffix_len: Some(suffix.len() as u64).into(),
                        suffix: Some(crate::wire::wire_string(suffix).expect("a short suffix"))
                            .into(),
                    },
                ),
            };
            push
        };
        let cases = [
            ("receiver-mapped id", nonlocal(5, "/x"), "demo/leaf/x"),
            ("receiver-mapped literal", nonlocal(0, KEY), KEY),
        ];
        for (case, push, keyexpr) in cases {
            for (chain, entries) in [
                ("no extension", vec![]),
                ("qos, source", vec![qos_entry(), source_entry()]),
            ] {
                let received = with_chain(push.clone(), entries);
                let encoded = RelayPush::leaf(&received, keyexpr)
                    .expect("a literal key")
                    .encode();
                assert_eq!(
                    encoded.as_bytes(),
                    &leaf_message(&received, keyexpr).encode_to_vec()[..],
                    "{case}, {chain}"
                );
            }
        }
    }

    /// A received literal that names no source is already what a leaf is sent under its own key;
    /// a literal relayed under another key
    /// (`a_literal_relayed_under_another_key_is_written_under_it`), a literal that names a source
    /// and any aliased Put are not. Turned red by a literal under its own key written anew, or a
    /// Put that names a source taken as it came.
    #[test]
    fn only_a_literal_that_names_no_source_is_sent_as_it_came() {
        let literal = build_push_literal(KEY, PAYLOAD).expect("a literal push");
        let leaf = RelayPush::leaf(&literal, KEY).expect("its own key");
        assert!(leaf.is_as_received());
        assert_eq!(leaf.encode().as_bytes(), &literal.encode_to_vec()[..]);
        assert!(
            !RelayPush::leaf(&literal, "other/key")
                .expect("a literal key")
                .is_as_received(),
            "a literal under another key"
        );
        let sourced = with_chain(literal.clone(), vec![source_entry()]);
        assert!(!RelayPush::leaf(&sourced, KEY)
            .expect("its own key")
            .is_as_received());
        let aliased = build_push_aliased(5, None, PAYLOAD).expect("an aliased push");
        assert!(!RelayPush::leaf(&aliased, KEY)
            .expect("a literal key")
            .is_as_received());
    }

    /// A key past the protocol's `u16` length is refused for any Put relayed under it, as the copy
    /// that re-keys it refuses it: a literal is kept only under its own key, which no literal past
    /// that length carries, so one relayed under such a key is refused as an aliased Put is. The
    /// CONTROL is the literal under its own key. Turned red by a leaf Push that writes a key no
    /// literal carries.
    #[test]
    fn a_key_no_literal_carries_is_refused() {
        let long = "k".repeat(usize::from(u16::MAX) + 1);
        let aliased = build_push_aliased(5, None, PAYLOAD).expect("an aliased push");
        assert_eq!(
            RelayPush::leaf(&aliased, &long).err(),
            Some(CodecError::LengthOutOfRange)
        );
        assert!(
            reliteralize_push(&aliased, &long).is_err(),
            "the copy agrees"
        );
        let literal = build_push_literal(KEY, PAYLOAD).expect("a literal push");
        assert_eq!(
            RelayPush::leaf(&literal, &long).err(),
            Some(CodecError::LengthOutOfRange),
            "a literal relayed under it"
        );
        assert!(
            RelayPush::leaf(&literal, KEY).is_ok(),
            "CONTROL: a literal under its own key"
        );
    }
    /// The Push read where `wire` lies, and its bytes after the key expression.
    fn lent_of(wire: &[u8]) -> (PushView<'_>, &[u8]) {
        let view = PushView::decode(&mut SceCursor::new(wire)).expect("the Push decodes");
        let tail = crate::routed_push::tail_of(wire, &view).expect("the wire holds its head");
        (view, tail)
    }

    /// A Put the receive lent is encoded from the bytes it arrived as into the bytes its held form
    /// encodes to, with the same facts for the send, and read back it is the message a leaf is
    /// sent. Turned red by a chain walked off the wrong bytes, a source entry kept, a chain flag
    /// left on the last kept entry, or a fact read off anything but the Put.
    #[test]
    fn a_lent_push_encodes_to_the_bytes_its_held_form_does() {
        for (case, received, keyexpr) in received_puts() {
            let wire = received.encode_to_vec();
            let (view, tail) = lent_of(&wire);
            let lent = RelayPush::of(RoutedPush::Lent(&view, tail), keyexpr, None, Rewrite::LEAF)
                .expect("a literal key");
            let held = RelayPush::leaf(&received, keyexpr).expect("a literal key");
            assert_eq!(lent.encode(), held.encode(), "{case}");
            assert_eq!(
                lent.to_push().expect("the message"),
                leaf_message(&received, keyexpr),
                "{case}: read back"
            );
            assert_eq!(lent.timestamp(), held.timestamp(), "{case}");
            assert_eq!(lent.payload_len(), held.payload_len(), "{case}: payload");
            assert!(
                lent.as_received().is_none(),
                "{case}: no held message to lend"
            );
        }
    }

    /// The router's stamp is written into a Put where the held form's stamp puts it, in place of
    /// the timestamp the Put came with, and a Del is left as it came. Turned red by a stamp written
    /// anywhere but after the Put's header, a `T` flag left clear, a replaced timestamp left in
    /// the bytes, or a Del stamped.
    #[test]
    fn a_stamp_is_written_into_a_put_as_its_held_form_is_stamped() {
        let stamp = crate::sample::TimestampHint::new(0x0765_4321, &[0x01, 0x02, 0x03]).unwrap();
        for (case, received, keyexpr) in received_puts() {
            let mut stamped = received.clone();
            // A Del, and a build without `pubsub-timestamp`, keep the Push as it is.
            let _ = set_push_timestamp(&mut stamped, &stamp).expect("a timestamp fits");
            let want = leaf_message(&stamped, keyexpr).encode_to_vec();
            let wire = received.encode_to_vec();
            let (view, tail) = lent_of(&wire);
            for (form, leaf) in [
                (
                    "lent",
                    RelayPush::of(
                        RoutedPush::Lent(&view, tail),
                        keyexpr,
                        Some(stamp.clone()),
                        Rewrite::LEAF,
                    ),
                ),
                (
                    "held",
                    RelayPush::of(
                        RoutedPush::Held(&received),
                        keyexpr,
                        Some(stamp.clone()),
                        Rewrite::LEAF,
                    ),
                ),
            ] {
                let leaf = leaf.expect("a literal key");
                assert_eq!(leaf.encode().as_bytes(), &want[..], "{case}, {form}");
                assert_eq!(
                    leaf.to_push().expect("the message"),
                    leaf_message(&stamped, keyexpr),
                    "{case}, {form}: the message made"
                );
                assert_eq!(
                    leaf.timestamp().cloned(),
                    crate::push_build::read_push_timestamp(&stamped),
                    "{case}, {form}"
                );
            }
        }
    }

    /// A held literal that names no source is lent on as the message only while the router has
    /// not stamped it. Turned red by a stamped Put sent as it came, without the stamp.
    #[cfg(feature = "pubsub-timestamp")]
    #[test]
    fn a_stamped_literal_is_not_sent_as_it_came() {
        let literal = build_push_literal(KEY, PAYLOAD).expect("a literal push");
        let stamp = crate::sample::TimestampHint::new(9, &[0x01]).unwrap();
        assert!(RelayPush::leaf(&literal, KEY)
            .expect("its own key")
            .is_as_received());
        assert!(
            !RelayPush::of(RoutedPush::Held(&literal), KEY, Some(stamp), Rewrite::LEAF)
                .expect("its own key")
                .is_as_received()
        );
    }

    /// Received bytes cut inside the chain their view was read with are refused, not relayed.
    /// Turned red by a chain walk that stops at the end of the bytes as at the end of the chain.
    #[test]
    fn received_bytes_cut_inside_the_chain_are_refused() {
        let received = with_chain(
            build_push_literal(KEY, PAYLOAD).expect("a literal push"),
            vec![qos_entry(), source_entry()],
        );
        let wire = received.encode_to_vec();
        let (view, tail) = lent_of(&wire);
        assert!(RelayPush::of(
            RoutedPush::Lent(&view, &tail[..1]),
            KEY,
            None,
            Rewrite::LEAF
        )
        .is_err());
    }
    /// A Put only re-keyed for a group is encoded into the bytes of the received Put re-keyed as
    /// a literal, its routing source and hop budget as they came; a literal held whole is lent on as
    /// it came. Turned red by a source or hop entry dropped where the rewrite names none.
    #[test]
    fn a_push_only_re_keyed_keeps_its_source_and_hop_budget() {
        use crate::push_routing_context::set_push_hoplimit;
        for (case, mut received, keyexpr) in received_puts() {
            set_push_hoplimit(&mut received, 3).expect("room for the hop limit");
            let want = reliteralize_push(&received, keyexpr).expect("re-keyed");
            let wire = received.encode_to_vec();
            let (view, tail) = lent_of(&wire);
            for (form, routed) in [
                ("lent", RoutedPush::Lent(&view, tail)),
                ("held", RoutedPush::Held(&received)),
            ] {
                let relay =
                    RelayPush::of(routed, keyexpr, None, Rewrite::LITERAL).expect("a literal key");
                assert_eq!(
                    relay.encode().as_bytes(),
                    &want.encode_to_vec()[..],
                    "{case}, {form}"
                );
                assert_eq!(
                    relay.encode().to_push().expect("read back"),
                    want,
                    "{case}, {form}"
                );
            }
        }
        let literal = build_push_literal(KEY, PAYLOAD).expect("a literal push");
        let relay = RelayPush::of(RoutedPush::Held(&literal), KEY, None, Rewrite::LITERAL)
            .expect("its own key");
        assert!(relay.is_as_received());
    }

    /// A literal is relayed as it came only under its own text: one relayed under another key (its
    /// canon form) is written under that key, lent and held alike, and is not the received Push.
    /// Turned red by `kept` reading the received literal without the key it is relayed under.
    #[test]
    fn a_literal_relayed_under_another_key_is_written_under_it() {
        let given = "demo/**/**/b";
        let form = "demo/**/b";
        let received = build_push_literal(given, PAYLOAD).expect("a literal push");
        let want = build_push_literal(form, PAYLOAD).expect("a literal push");
        let wire = received.encode_to_vec();
        let (view, tail) = lent_of(&wire);
        for (case, routed) in [
            ("lent", RoutedPush::Lent(&view, tail)),
            ("held", RoutedPush::Held(&received)),
        ] {
            let relay = RelayPush::of(routed, form, None, Rewrite::LEAF).expect("a literal key");
            assert!(!relay.is_as_received(), "{case}");
            assert_eq!(relay.encode().to_push().expect("read back"), want, "{case}");
            assert_eq!(relay.to_push().expect("made"), want, "{case}");
        }
    }

    /// A range is replaced by fewer, more or as many bytes, at the end or between two, in the buffer
    /// the bytes are in. Turned red by a replacement that loses or repeats a byte after the range, or
    /// that moves the bytes to a buffer of its own.
    #[test]
    fn a_range_is_replaced_in_place_by_fewer_more_or_as_many_bytes() {
        /// The bytes, the range replaced, what replaces it, and the bytes after.
        type Replacement<'b> = (&'b [u8], core::ops::Range<usize>, &'b [u8], &'b [u8]);
        let cases: [Replacement<'_>; 5] = [
            (b"abcdef", 2..4, b"XY", b"abXYef"),
            (b"abcdef", 2..4, b"X", b"abXef"),
            (b"abcdef", 2..4, b"XYZW", b"abXYZWef"),
            (b"abcdef", 3..3, b"XY", b"abcXYdef"),
            (b"abcdef", 6..6, b"XY", b"abcdefXY"),
        ];
        for (start, range, with, want) in cases {
            let mut bytes = Vec::with_capacity(16);
            bytes.extend_from_slice(start);
            let before = bytes.as_ptr();
            replace_range(&mut bytes, range.clone(), with);
            assert_eq!(&bytes[..], want, "{range:?} by {with:?}");
            assert_eq!(bytes.as_ptr(), before, "{range:?}: no buffer of its own");
        }
    }

    /// A Put re-forwarded on a mesh and one sent into a mesh as this node's own are encoded into
    /// the bytes the owned setters make of the received Put, whatever routing source and hop
    /// budget it came with. Turned red by a source or hop entry kept beside the one appended, an
    /// entry appended in another order than the setters append it, a literal kept where the
    /// transit writes the sender's literal, or a chain flag left on the last entry.
    #[test]
    fn a_relayed_push_is_rewritten_as_the_owned_setters_rewrite_it() {
        use crate::push_build::set_push_keyexpr_literal;
        use crate::push_routing_context::set_push_hoplimit;
        let mut cases = received_puts();
        for (case, received, keyexpr) in received_puts() {
            let mut hopped = received.clone();
            set_push_hoplimit(&mut hopped, 2).expect("room for the hop limit");
            cases.push((alloc::format!("{case}, hop came"), hopped, keyexpr));
        }
        for (case, received, keyexpr) in cases {
            let mut transit = received.clone();
            set_push_source(&mut transit, 9).expect("room for the source");
            set_push_hoplimit(&mut transit, 4).expect("room for the hop limit");
            set_push_keyexpr_literal(&mut transit, keyexpr).expect("a literal key");
            let mut originated = reliteralize_push(&received, keyexpr).expect("re-keyed");
            set_push_source(&mut originated, 0).expect("the source taken out");
            set_push_hoplimit(&mut originated, 6).expect("room for the hop limit");
            let wire = received.encode_to_vec();
            let (view, tail) = lent_of(&wire);
            for (rewrite, want) in [
                (Rewrite::transit(9, 4), &transit),
                (Rewrite::originated(6), &originated),
            ] {
                for (form, routed) in [
                    ("lent", RoutedPush::Lent(&view, tail)),
                    ("held", RoutedPush::Held(&received)),
                ] {
                    let relay =
                        RelayPush::of(routed, keyexpr, None, rewrite).expect("a literal key");
                    assert_eq!(
                        relay.encode().as_bytes(),
                        &want.encode_to_vec()[..],
                        "{case}, {form}, {rewrite:?}"
                    );
                    assert_eq!(relay.to_push().expect("read back"), *want, "{case}, {form}");
                    assert!(!relay.is_as_received(), "{case}, {form}: rewritten");
                }
            }
        }
    }
}

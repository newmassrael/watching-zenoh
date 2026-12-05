// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a consolidating get holds back, and the rule it holds by.
//!
//! A get asked under `Latest` delivers one reply per key, the most recent, when its last Final
//! arrives; one asked under `Monotonic` delivers a reply as it arrives unless a more recent one
//! of its key went first. Both keep something of every key they have seen until the get ends: the
//! whole reply under `Latest`, its key and its stamp under `Monotonic`. The rule is one function
//! over a [`ReplyHold`] ([`consolidate`], [`flush_latest`]), whatever holds the replies: the
//! owned replies of one get on the heap (`reply_sink::HeapHold`), or the rows of the session's
//! one table of held replies ([`HeldReplies`]), each row tagged with the get it belongs to, its
//! bytes in the row, so holding a reply takes no allocation. A row of that table is made once and
//! then filled, freed and filled again where it lies: a row is the room of a whole reply, and a
//! reply is a few dozen bytes of it, so nothing writes or moves a row whole after it is made.
//!
//! [`ReplyHold`]: crate::reply_hold::ReplyHold
//! [`consolidate`]: crate::reply_hold::consolidate
//! [`flush_latest`]: crate::reply_hold::flush_latest
//! [`HeldReplies`]: crate::reply_hold::HeldReplies

use crate::bounded::{
    BoundedVec, Profile, SeqBacking, SeqGrow, SeqsGrow, Storage, VecColumn, VecRows,
};
use crate::caps;
use crate::query_mode::ConsolidationMode;
use crate::reply_sink::{ReplyKind, ReplyRef};
use crate::reply_stage::TimestampParts;
use crate::sample::{QosLevel, SourceInfo};

/// The bytes one held reply keeps in its row: its key and its payload, and with them its encoding
/// schema and its attachment, which share the room.
pub const HOLD_ROW_BYTES: usize =
    match caps::MAX_REPLY_PAYLOAD_BYTES.checked_add(caps::MAX_KEYEXPR_BYTES) {
        Some(bytes) => bytes,
        None => usize::MAX,
    };

/// The longest id a timestamp or a responder names on the wire.
const ZID_BYTES: usize = 16;

/// Why a reply was not held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldRefused {
    /// Every row of the hold is taken.
    Full,
    /// The reply's key, payload, schema and attachment together are more than a row keeps, or an
    /// id is longer than a timestamp or a responder carries.
    TooLarge,
}

/// What a consolidating get keeps of the replies it has seen, one per key.
pub trait ReplyHold {
    /// Whether `reply` is at least as recent as what is held for its key, or nothing is.
    fn displaces(&self, reply: &ReplyRef<'_>) -> bool;
    /// Hold `reply` as the latest of its key, in place of what was held for it. `whole` is
    /// `false` where only its key and its stamp are read again.
    fn hold(&mut self, reply: &ReplyRef<'_>, whole: bool) -> Result<(), HoldRefused>;
    /// Hand every whole reply held to `each`, and hold nothing after.
    fn drain(&mut self, each: &mut dyn FnMut(&ReplyRef<'_>));
}

/// Whether a reply stamped `new` is at least as recent as one stamped `held`, by the ordering
/// zenoh consolidates with.
///
/// zenoh compares `Option<uhlc::Timestamp>` with `>=` (api/session.rs, the
/// Monotonic + Auto/Latest arms). `uhlc::Timestamp` derives `Ord` over its
/// fields IN ORDER — `time: NTP64` then `id: ID` (uhlc timestamp.rs) — so the
/// rule is lexicographic `(time, zid)`, and `Option`'s own ordering puts `None`
/// BELOW every `Some`. Both halves matter: a stamped reply always beats an
/// unstamped one, and two replies stamped at the same instant by different
/// sources still have a deterministic winner rather than an arrival-order race.
///
/// NAMED DIVERGENCE — pico compares `msg->_commons._timestamp.time <=
/// pen_rep->_tstamp.time` (`vendor/zenoh-pico/src/session/query.c:145`): the
/// TIME WORD ONLY, and it drops on a tie, so pico keeps the FIRST arrival among
/// equal stamps while zenoh keeps the LAST. wz follows zenoh: its order is
/// total, so the delivered reply does not depend on which peer answered first.
/// The tie is also where "no timestamps at all" lands (both read as `None`),
/// which is why the choice is not academic — an unstamped keyexpr consolidates
/// to the LAST reply here and to the FIRST under pico.
pub fn stamp_at_least(new: Option<TimestampParts<'_>>, held: Option<TimestampParts<'_>>) -> bool {
    match (new, held) {
        (None, None) | (Some(_), None) => true,
        (None, Some(_)) => false,
        (Some(n), Some(h)) => (n.time, n.zid) >= (h.time, h.zid),
    }
}

/// What [`consolidate`] did with a reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consolidated {
    /// Handed on now.
    Forwarded,
    /// Held until the get ends.
    Held,
    /// Older than what its key already had: dropped.
    Stale,
    /// Not held for want of room: handed on at once, unconsolidated, and counted by the hold. A
    /// get past its room may so deliver two replies of one key, where an unbounded hold would
    /// deliver the latest; it loses none.
    Refused(HoldRefused),
}

/// Apply `mode` to `reply`, holding in `hold` and handing on through `forward`.
///
/// An Err reply is never consolidated: upstream calls back an Err from an arm of its own that
/// never runs the consolidation match (its Err result has no key to hold it under), so it is
/// forwarded at once in every mode. `None` forwards everything. `Monotonic` forwards a reply
/// that is not stale and keeps its key and stamp. `Latest` holds the reply whole until
/// [`flush_latest`].
pub fn consolidate<H: ReplyHold + ?Sized>(
    mode: ConsolidationMode,
    hold: &mut H,
    reply: &ReplyRef<'_>,
    forward: &mut dyn FnMut(&ReplyRef<'_>),
) -> Consolidated {
    if reply.kind == ReplyKind::Err || mode == ConsolidationMode::None {
        forward(reply);
        return Consolidated::Forwarded;
    }
    if !hold.displaces(reply) {
        return Consolidated::Stale;
    }
    let latest = mode == ConsolidationMode::Latest;
    match hold.hold(reply, latest) {
        Ok(()) if latest => Consolidated::Held,
        Ok(()) => {
            forward(reply);
            Consolidated::Forwarded
        }
        // Under `Monotonic` a reply not held is still not stale: it goes on, and only the
        // staleness record of its key is lost.
        Err(_) if !latest => {
            forward(reply);
            Consolidated::Forwarded
        }
        // Under `Latest` a reply with no room is handed on now rather than lost: the hold is a
        // fixed room, and a reply it cannot keep is still the get's answer.
        Err(why) => {
            forward(reply);
            Consolidated::Refused(why)
        }
    }
}

/// Hand on what a `Latest` get held, at its end (its last Final, or its deadline before the
/// timeout's error); nothing in any other mode, whose hold is only a staleness record.
pub fn flush_latest<H: ReplyHold + ?Sized>(
    mode: ConsolidationMode,
    hold: &mut H,
    forward: &mut dyn FnMut(&ReplyRef<'_>),
) {
    if mode == ConsolidationMode::Latest {
        hold.drain(forward);
    }
}

/// One held reply, read as a reply: whose it is, what it is, and its bytes (key, payload, schema,
/// attachment, in that order) in the row. Its parts are copied out of the hold into a room of the
/// caller's ([`HeldView::take_into`], [`Self::room`]), so it is delivered with no lock on the
/// hold.
pub struct HeldReply<O, P: Storage> {
    /// The get the row holds a reply of; none for a free row of a hold, and for a room.
    owner: Option<O>,
    rid: crate::wire_id::RequestId,
    kind: ReplyKind,
    whole: bool,
    qos: Option<QosLevel>,
    stamp: Option<(u64, BoundedVec<u8, ZID_BYTES, P::Scratch>)>,
    responder: Option<(BoundedVec<u8, ZID_BYTES, P::Scratch>, u32)>,
    source_info: Option<SourceInfo>,
    encoding: Option<u32>,
    key_len: usize,
    payload_len: usize,
    schema_len: Option<usize>,
    attachment_len: Option<usize>,
    #[cfg(feature = "pubsub-ts-stack")]
    ts_stack: Option<crate::ts_stack::TsStack>,
    #[cfg(feature = "pubsub-ts-stack")]
    routed: bool,
    #[cfg(feature = "link-peer")]
    link_peer: Option<crate::session_zid::SessionZid>,
    bytes: BoundedVec<u8, HOLD_ROW_BYTES, P::Scratch>,
}

impl<O, P: Storage> HeldReply<O, P> {
    /// A room a reply taken out of a hold is copied into ([`HeldView::take_into`]), owned by no
    /// get, for its caller to hand out with no lock on the hold.
    pub fn room() -> Self {
        Self::empty(None)
    }

    /// An empty row of `owner`'s, or of nobody's, filled by [`Self::fill`].
    fn empty(owner: Option<O>) -> Self {
        Self {
            owner,
            rid: 0,
            kind: ReplyKind::Put,
            whole: false,
            qos: None,
            stamp: None,
            responder: None,
            source_info: None,
            encoding: None,
            key_len: 0,
            payload_len: 0,
            schema_len: None,
            attachment_len: None,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            #[cfg(feature = "pubsub-ts-stack")]
            routed: false,
            #[cfg(feature = "link-peer")]
            link_peer: None,
            bytes: BoundedVec::default(),
        }
    }

    /// Make the row `reply`, written where it lies; `TooLarge` leaves it to be let go of. Its
    /// owner is the caller's to set. One body for a hold's row and for a room a held reply is copied
    /// into, so neither caller keeps a copy of it.
    #[inline(never)]
    fn fill(&mut self, reply: &ReplyRef<'_>, whole: bool) -> Result<(), HoldRefused> {
        let key = reply.keyexpr.as_bytes();
        let encoding = reply.encoding;
        let schema = encoding.and_then(|(_, schema)| schema);
        let payload = if whole { reply.payload } else { &[] };
        let attachment = if whole { reply.attachment } else { None };
        self.bytes.clear();
        // The row holds no key until the key is copied whole, so a refused fill leaves none.
        self.key_len = 0;
        for part in [
            key,
            payload,
            schema.unwrap_or(&[]),
            attachment.unwrap_or(&[]),
        ] {
            self.bytes
                .extend_from_slice(part)
                .map_err(|_| HoldRefused::TooLarge)?;
        }
        self.stamp = match reply.timestamp {
            Some(stamp) => Some((stamp.time, zid(stamp.zid)?)),
            None => None,
        };
        self.responder = match reply.responder {
            Some((id, eid)) => Some((zid(id)?, eid)),
            None => None,
        };
        self.rid = reply.rid;
        self.kind = reply.kind;
        self.whole = whole;
        self.qos = reply.qos;
        self.source_info = reply.source_info.cloned();
        self.encoding = encoding.map(|(id, _)| id);
        self.key_len = key.len();
        self.payload_len = payload.len();
        self.schema_len = schema.map(<[u8]>::len);
        self.attachment_len = attachment.map(<[u8]>::len);
        #[cfg(feature = "pubsub-ts-stack")]
        {
            self.ts_stack = reply.ts_stack.cloned();
            self.routed = reply.routed;
        }
        #[cfg(feature = "link-peer")]
        {
            self.link_peer = reply.link_peer;
        }
        Ok(())
    }

    /// The bytes of the row from `start`, `len` long; none past what the row holds.
    fn part(&self, start: usize, len: usize) -> &[u8] {
        start
            .checked_add(len)
            .and_then(|end| self.bytes.get(start..end))
            .unwrap_or(&[])
    }

    fn key(&self) -> &str {
        // SAFETY: the row's first `key_len` bytes are a key's text copied whole from a `&str`
        // (`Self::fill`, which keeps `key_len` at zero until the copy is made), and `part`
        // answers those bytes or none, so they are UTF-8 and were checked when they were decoded.
        unsafe { core::str::from_utf8_unchecked(self.part(0, self.key_len)) }
    }

    fn after_key(&self) -> usize {
        self.key_len
    }

    fn after_payload(&self) -> usize {
        self.key_len.saturating_add(self.payload_len)
    }

    fn after_schema(&self) -> usize {
        self.after_payload()
            .saturating_add(self.schema_len.unwrap_or(0))
    }

    fn stamp(&self) -> Option<TimestampParts<'_>> {
        self.stamp
            .as_ref()
            .map(|(time, zid)| TimestampParts { time: *time, zid })
    }

    /// The reply the row holds, as the record a get's sink is handed: every field borrowed from
    /// the row.
    pub fn record(&self) -> ReplyRef<'_> {
        // A Del's body carries no encoding on the wire, so a row of one names none.
        let encoding = match self.kind {
            ReplyKind::Del => None,
            ReplyKind::Put | ReplyKind::Err => self.encoding.map(|id| {
                (
                    id,
                    self.schema_len
                        .map(|len| self.part(self.after_payload(), len)),
                )
            }),
        };
        ReplyRef {
            encoding,
            attachment: self
                .attachment_len
                .map(|len| self.part(self.after_schema(), len)),
            source_info: self.source_info.as_ref(),
            timestamp: self.stamp(),
            qos: self.qos,
            responder: self.responder.as_ref().map(|(id, eid)| (&**id, *eid)),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.ts_stack.as_ref(),
            #[cfg(feature = "pubsub-ts-stack")]
            routed: self.routed,
            #[cfg(feature = "link-peer")]
            link_peer: self.link_peer,
            ..ReplyRef::new(
                self.rid,
                self.key(),
                self.kind,
                self.part(self.after_key(), self.payload_len),
            )
        }
    }
}

/// `id` held in a row, refused past the bytes a timestamp or a responder carries.
fn zid<P: SeqsGrow>(id: &[u8]) -> Result<BoundedVec<u8, ZID_BYTES, P>, HoldRefused> {
    let mut held = BoundedVec::default();
    held.extend_from_slice(id)
        .map_err(|_| HoldRefused::TooLarge)?;
    Ok(held)
}

/// The session's held replies: one row a key a consolidating get has seen, each tagged with its
/// get (`O`, the get's handle in the session's tables), its bytes in the row. A fixed number of
/// rows of a fixed size where the policy fixes them ([`caps::MAX_PENDING_REPLIES`] rows of
/// [`HOLD_ROW_BYTES`]), so holding a reply allocates nothing; a full hold refuses, and counts.
/// Its rows are read and changed through a lend of it ([`Self::lend`]), which is what its set
/// lends it its rows by on the region policy and nothing elsewhere.
pub struct HeldReplies<O, P: Storage = Profile> {
    rows: HeldColumn<O, P>,
    refused: u32,
}

/// The column of a [`HeldReplies`]' rows.
type HeldColumn<O, P> = <P as Storage>::VecColumn<HeldReply<O, P>, { caps::MAX_PENDING_REPLIES }>;

/// What the set of a [`HeldReplies`] lends it its rows by ([`Storage::Lend`]): nothing where the
/// hold keeps them itself.
pub type HeldLend<O, P> =
    <P as Storage>::Lend<VecRows<HeldReply<O, P>, { caps::MAX_PENDING_REPLIES }>>;

impl<O, P: Storage> Default for HeldReplies<O, P> {
    fn default() -> Self {
        Self {
            rows: VecColumn::empty(),
            refused: 0,
        }
    }
}

#[cfg(feature = "alloc")]
impl<O> HeldReplies<O, crate::bounded::OnUse> {
    /// Hold a hold that holds nothing to at most `rows` rows, under the build's bound, their memory
    /// taken at the first reply it holds: what an open writes over a hold where it lies, whose zero
    /// bytes are a hold of the build's bound.
    pub fn count_to(&mut self, rows: usize) {
        self.rows.count_to(rows);
    }
}

// SAFETY: its rows are a column of a policy whose columns are empty at all zero bytes
// (`ZeroSeqs`), and a hold that refused nothing is a zero count.
unsafe impl<O, P: crate::bounded::ZeroSeqs> crate::bounded::ZeroEmpty for HeldReplies<O, P> {}

impl<O, P: crate::bounded::Described> HeldReplies<O, P> {
    /// The line of a description ([`lend_seqs`](crate::bounded::lend_seqs)) of this hold's rows:
    /// the hold at `at`, lent at most `MAX_PENDING_REPLIES` rows.
    pub const fn place(at: usize) -> crate::bounded::SeqPlace {
        crate::bounded::set_column::<P, HeldReply<O, P>>(
            at.wrapping_add(core::mem::offset_of!(Self, rows))
                .wrapping_add(<HeldColumn<O, P> as VecColumn<HeldReply<O, P>>>::LINE_AT),
            caps::MAX_PENDING_REPLIES,
        )
    }
}

impl<O, P: Storage> HeldReplies<O, P> {
    /// How many replies were not held for want of room.
    pub fn refused(&self) -> u32 {
        self.refused
    }

    /// The hold lent its rows for one operation, its set lending `rows`.
    pub fn lend(&mut self, rows: HeldLend<O, P>) -> HeldView<'_, O, P> {
        HeldView {
            rows: self.rows.lent(rows),
            refused: &mut self.refused,
        }
    }

    /// Drop every reply the hold holds, where it lies, its set lending `rows`, for a hold whose
    /// rows its own drop does not reach (the region policy's); nothing for the others.
    ///
    /// # Safety
    /// `rows` is what the hold's set lends it, and no row is reached after.
    pub unsafe fn drop_lent_rows(&mut self, rows: HeldLend<O, P>) {
        // SAFETY: the caller's contract.
        unsafe { self.rows.drop_lent_rows(rows) }
    }
}

/// The tests' face of a hold that keeps its rows itself: each operation lends it its rows
/// (nothing) and makes the one call, as its set's operation does.
#[cfg(test)]
impl<O: Copy + Eq, P: Storage> HeldReplies<O, P>
where
    HeldColumn<O, P>: VecColumn<HeldReply<O, P>, Lend = ()>,
{
    pub(crate) fn len(&mut self) -> usize {
        self.lend(Default::default()).len()
    }

    pub(crate) fn is_empty(&mut self) -> bool {
        self.lend(Default::default()).is_empty()
    }

    pub(crate) fn of(&mut self, owner: O) -> HeldFor<'_, O, P> {
        self.lend(Default::default()).of(owner)
    }

    pub(crate) fn forget(&mut self, owner: O) {
        self.lend(Default::default()).forget(owner);
    }

    pub(crate) fn take_into(&mut self, owner: O, room: &mut HeldReply<O, P>) -> bool {
        self.lend(Default::default()).take_into(owner, room)
    }
}

/// A [`HeldReplies`] lent its rows for one operation ([`HeldReplies::lend`]): every read and
/// change of a hold's rows is made through one, so they are one body for every policy. A row is
/// reached through where the lend says the rows lie, never through the hold.
pub struct HeldView<'h, O: 'h, P: Storage> {
    rows: <HeldColumn<O, P> as VecColumn<HeldReply<O, P>>>::Lent<'h>,
    refused: &'h mut u32,
}

impl<'h, O: Copy + Eq + 'h, P: Storage> HeldView<'h, O, P> {
    /// How many replies are held, of every get: the rows a get owns, not the free ones.
    pub fn len(&self) -> usize {
        self.rows
            .as_slice()
            .iter()
            .filter(|row| row.owner.is_some())
            .count()
    }

    /// Whether no reply is held.
    pub fn is_empty(&self) -> bool {
        self.rows.as_slice().iter().all(|row| row.owner.is_none())
    }

    /// The hold of `owner`'s replies, as the rule reads it.
    pub fn of(self, owner: O) -> HeldFor<'h, O, P> {
        HeldFor { hold: self, owner }
    }

    /// Let go of every reply `owner` holds: a get that ended without delivering them. Their rows
    /// are freed where they lie, for the next holds. Out of line: a walk of the rows is the same
    /// for every retirement, and a get's retirement is inlined where it is called.
    #[inline(never)]
    pub fn forget(&mut self, owner: O) {
        for row in self.rows.as_mut_slice() {
            if row.owner == Some(owner) {
                row.owner = None;
            }
        }
    }

    fn held(&self, owner: O, key: &str) -> Option<&HeldReply<O, P>> {
        self.rows
            .as_slice()
            .iter()
            .find(|row| row.owner == Some(owner) && row.key() == key)
    }

    fn hold(&mut self, owner: O, reply: &ReplyRef<'_>, whole: bool) -> Result<(), HoldRefused> {
        let key = reply.keyexpr;
        // The row of the key, else a free row, else a row made now: a row is made once, and from
        // then on filled where it lies.
        let rows = self.rows.as_slice();
        let found = rows
            .iter()
            .position(|row| row.owner == Some(owner) && row.key() == key)
            .or_else(|| rows.iter().position(|row| row.owner.is_none()));
        let at = match found {
            Some(at) => at,
            None => {
                if self.rows.push(HeldReply::empty(None)).is_err() {
                    *self.refused = self.refused.saturating_add(1);
                    return Err(HoldRefused::Full);
                }
                self.rows.as_slice().len().saturating_sub(1)
            }
        };
        let Some(row) = self.rows.as_mut_slice().get_mut(at) else {
            return Err(HoldRefused::Full);
        };
        if let Err(why) = row.fill(reply, whole) {
            // A row half written names no reply: it is freed, and the key is held no more.
            row.owner = None;
            *self.refused = self.refused.saturating_add(1);
            return Err(why);
        }
        row.owner = Some(owner);
        Ok(())
    }

    fn drain(&mut self, owner: O, each: &mut dyn FnMut(&ReplyRef<'_>)) {
        for row in self.rows.as_mut_slice() {
            if row.owner == Some(owner) {
                row.owner = None;
                if row.whole {
                    each(&row.record());
                }
            }
        }
    }

    /// Copy the next whole reply `owner` holds into `room`, its parts and not its row's room, for
    /// the caller to deliver once the hold is let go, and free its row where it lies; a key held
    /// only for its stamp is freed on the way. `false` once none is left.
    pub fn take_into(&mut self, owner: O, room: &mut HeldReply<O, P>) -> bool {
        for row in self.rows.as_mut_slice() {
            if row.owner != Some(owner) {
                continue;
            }
            row.owner = None;
            // A room is a row's size, so what a row holds fits it.
            if row.whole && room.fill(&row.record(), true).is_ok() {
                return true;
            }
        }
        false
    }
}

/// The replies one get holds in a [`HeldReplies`], through a lend of it ([`HeldView::of`]).
pub struct HeldFor<'h, O: 'h, P: Storage> {
    hold: HeldView<'h, O, P>,
    owner: O,
}

impl<O: Copy + Eq, P: Storage> ReplyHold for HeldFor<'_, O, P> {
    fn displaces(&self, reply: &ReplyRef<'_>) -> bool {
        self.hold
            .held(self.owner, reply.keyexpr)
            .is_none_or(|held| stamp_at_least(reply.timestamp, held.stamp()))
    }

    fn hold(&mut self, reply: &ReplyRef<'_>, whole: bool) -> Result<(), HoldRefused> {
        self.hold.hold(self.owner, reply, whole)
    }

    fn drain(&mut self, each: &mut dyn FnMut(&ReplyRef<'_>)) {
        self.hold.drain(self.owner, each);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounded::Static;
    use std::vec::Vec;

    /// A reply as a test states it: a key, a kind, a payload and a stamp, with an encoding and an
    /// attachment on a Put.
    fn stated<'a>(
        key: &'a str,
        kind: ReplyKind,
        payload: &'a [u8],
        time: Option<u64>,
    ) -> ReplyRef<'a> {
        let put = kind == ReplyKind::Put;
        ReplyRef {
            encoding: put.then_some((0x0B, Some(b"json".as_slice()))),
            attachment: put.then_some(b"att".as_slice()),
            timestamp: time.map(|time| TimestampParts { time, zid: &[1, 2] }),
            ..ReplyRef::new(9, key, kind, payload)
        }
    }

    fn put<'k>(key: &'k str, payload: &'static [u8], time: u64) -> ReplyRef<'k> {
        stated(key, ReplyKind::Put, payload, Some(time))
    }

    type Hold = HeldReplies<u32, Static>;

    /// What each owner forwards, by payload.
    fn apply(
        hold: &mut Hold,
        owner: u32,
        mode: ConsolidationMode,
        reply: &ReplyRef<'_>,
    ) -> (Consolidated, Vec<Vec<u8>>) {
        let mut forwarded = Vec::new();
        let done = consolidate(mode, &mut hold.of(owner), reply, &mut |reply| {
            forwarded.push(reply.payload.to_vec())
        });
        (done, forwarded)
    }

    /// Under `Latest` the newest reply of each key is held, a stale one is dropped, and each get
    /// takes out only its own, whole: key, payload, encoding, attachment and stamp as they came.
    #[test]
    fn latest_holds_the_newest_of_each_key_for_each_get() {
        let mut hold = Hold::default();
        let latest = ConsolidationMode::Latest;
        assert_eq!(
            apply(&mut hold, 1, latest, &put("a", b"old", 10)).0,
            Consolidated::Held
        );
        assert_eq!(
            apply(&mut hold, 1, latest, &put("a", b"new", 20)).0,
            Consolidated::Held
        );
        assert_eq!(
            apply(&mut hold, 1, latest, &put("a", b"stale", 15)).0,
            Consolidated::Stale
        );
        assert_eq!(
            apply(&mut hold, 2, latest, &put("a", b"other", 1)).0,
            Consolidated::Held
        );
        assert_eq!(hold.len(), 2, "one row a key a get");
        let mut taken = HeldReply::room();
        assert!(hold.take_into(1, &mut taken), "get 1 holds one reply");
        let got = taken.record();
        assert_eq!(
            (got.keyexpr, got.payload, got.rid),
            ("a", b"new".as_slice(), 9)
        );
        assert_eq!(got.encoding, Some((0x0B, Some(b"json".as_slice()))));
        assert_eq!(got.attachment, Some(b"att".as_slice()));
        assert_eq!(
            got.timestamp,
            Some(TimestampParts {
                time: 20,
                zid: &[1, 2]
            })
        );
        assert!(!hold.take_into(1, &mut taken), "get 1 held one key");
        assert_eq!(hold.len(), 1, "get 2's reply is still held");
        hold.forget(2);
        assert!(hold.is_empty());
    }

    /// A row is made once and then filled where it lies: a reply held after another was taken out,
    /// or after a get let go of its own, takes the row that was freed and makes none, and what is
    /// taken out of a row is the reply the row held last, whole, with the row free after. Turned
    /// red by a hold that pushes a row while a free one stands, by a take or a forget that leaves
    /// a row owned, and by a take that copies an earlier reply of the row.
    #[test]
    fn a_freed_row_is_filled_again_where_it_lies() {
        let mut hold = Hold::default();
        let latest = ConsolidationMode::Latest;
        let mut room = HeldReply::room();
        assert_eq!(
            apply(&mut hold, 1, latest, &put("a", b"one", 1)).0,
            Consolidated::Held
        );
        assert_eq!(hold.rows.len(), 1, "the first hold makes a row");
        assert!(hold.take_into(1, &mut room));
        let got = room.record();
        assert_eq!((got.keyexpr, got.payload), ("a", b"one".as_slice()));
        assert!(hold.is_empty(), "the row taken out is free");
        assert_eq!(
            apply(&mut hold, 2, latest, &put("bb", b"two", 2)).0,
            Consolidated::Held
        );
        assert_eq!(hold.rows.len(), 1, "the free row is filled, no row is made");
        hold.forget(2);
        assert!(hold.is_empty(), "the forgotten row is free");
        assert_eq!(
            apply(&mut hold, 3, latest, &put("c", b"three", 3)).0,
            Consolidated::Held
        );
        assert_eq!(hold.rows.len(), 1);
        assert!(
            !hold.take_into(2, &mut room),
            "get 2 holds nothing after it let go"
        );
        assert!(hold.take_into(3, &mut room));
        assert_eq!(
            {
                let got = room.record();
                (got.keyexpr, got.payload, got.attachment)
            },
            ("c", b"three".as_slice(), Some(b"att".as_slice())),
            "the room holds the row's last reply"
        );
    }

    /// Under `Monotonic` a reply that is not stale goes on at once and only its key and stamp
    /// stay; a stale one is dropped; nothing is left to take.
    #[test]
    fn monotonic_forwards_at_once_and_keeps_only_the_stamp() {
        let mut hold = Hold::default();
        let mono = ConsolidationMode::Monotonic;
        let (done, forwarded) = apply(&mut hold, 1, mono, &put("a", b"v1", 10));
        assert_eq!(
            (done, forwarded),
            (Consolidated::Forwarded, std::vec![b"v1".to_vec()])
        );
        assert_eq!(
            apply(&mut hold, 1, mono, &put("a", b"v0", 5)).0,
            Consolidated::Stale
        );
        assert_eq!(
            apply(&mut hold, 1, mono, &put("a", b"v2", 20)).0,
            Consolidated::Forwarded
        );
        assert!(
            !hold.take_into(1, &mut HeldReply::room()),
            "a stamp record is not a reply to deliver"
        );
        assert!(hold.is_empty(), "and the take freed its row");
    }

    /// An Err goes on at once in every mode, and is never held.
    #[test]
    fn an_err_is_forwarded_and_never_held() {
        for mode in [
            ConsolidationMode::None,
            ConsolidationMode::Monotonic,
            ConsolidationMode::Latest,
        ] {
            let mut hold = Hold::default();
            let err = stated("a", ReplyKind::Err, b"boom", None);
            let (done, forwarded) = apply(&mut hold, 1, mode, &err);
            assert_eq!(
                (done, forwarded),
                (Consolidated::Forwarded, std::vec![b"boom".to_vec()])
            );
            assert!(hold.is_empty(), "{mode:?}");
        }
    }

    /// A full hold refuses a new key and counts it; a reply longer than a row is refused, counted,
    /// and leaves no row behind. Under `Monotonic` a reply not held still goes on.
    #[test]
    fn a_full_hold_and_a_reply_past_a_row_are_refused_and_counted() {
        let mut hold = Hold::default();
        let latest = ConsolidationMode::Latest;
        let keys: Vec<std::string::String> = (0..=caps::MAX_PENDING_REPLIES)
            .map(|n| std::format!("k/{n}"))
            .collect();
        let (last, first) = keys.split_last().expect("keys");
        for key in first {
            assert_eq!(
                apply(&mut hold, 1, latest, &put(key, b"x", 1)).0,
                Consolidated::Held
            );
        }
        assert_eq!(
            apply(&mut hold, 1, latest, &put(last, b"x", 1)),
            (
                Consolidated::Refused(HoldRefused::Full),
                std::vec![b"x".to_vec()]
            ),
            "a reply with no room is handed on at once, not lost"
        );
        assert_eq!(hold.refused(), 1);
        let (done, forwarded) = apply(
            &mut hold,
            1,
            ConsolidationMode::Monotonic,
            &put(last, b"y", 1),
        );
        assert_eq!((done, forwarded.len()), (Consolidated::Forwarded, 1));
        hold.forget(1);
        let big = std::vec![0u8; HOLD_ROW_BYTES];
        let too_large = stated("big", ReplyKind::Put, &big, Some(1));
        let (done, forwarded) = apply(&mut hold, 1, latest, &too_large);
        assert_eq!(done, Consolidated::Refused(HoldRefused::TooLarge));
        assert_eq!(
            forwarded.len(),
            1,
            "a reply past a row is handed on at once"
        );
        assert!(hold.is_empty(), "a row half written is let go of");
        assert_eq!(hold.refused(), 3);
    }

    /// A hold of the region policy and the handle its set lends it its rows by, in one zeroed block
    /// reached through its pointer alone, the rows laid out apart by their description.
    #[repr(C)]
    struct RegionHold {
        rows: crate::bounded::SetHandle,
        hold: HeldReplies<u32, crate::bounded::Region>,
    }

    /// A row of a hold of the region policy, reached through the block's pointer, still reads the
    /// reply the hold put there after the hold, referenced as `&mut`, held another get's reply in
    /// the next row and let it go through the rows it was lent: the rows lie apart from the hold,
    /// its lend reaches them from the block, and a row does not move while the hold changes. The
    /// reply is then taken out whole. Turned red, under Miri, by a hold that reaches its rows
    /// through a reference to itself or to what holds it, whose writes end the block's pointer to
    /// the row.
    #[test]
    fn a_region_holds_row_read_in_place_stands_while_its_hold_changes() {
        use core::ptr::{addr_of, addr_of_mut, NonNull};
        let layout = std::alloc::Layout::new::<RegionHold>();
        // SAFETY: the layout is of a type of some bytes.
        let block = unsafe { std::alloc::alloc_zeroed(layout) }.cast::<RegionHold>();
        assert!(!block.is_null(), "the test allocator answers");
        let lines = [
            crate::bounded::SeqPlace::handle(core::mem::offset_of!(RegionHold, rows)),
            HeldReplies::<u32, crate::bounded::Region>::place(core::mem::offset_of!(
                RegionHold, hold
            )),
        ];
        // SAFETY: the lines are the block's handle and its hold's column, which holds nothing; the
        // rows go back after the hold's are dropped below.
        let rows = unsafe {
            crate::bounded::TestRows::lend(NonNull::new(block.cast::<u8>()).expect("held"), &lines)
        };
        // SAFETY: the handle the walk wrote, read through the block's pointer.
        let lend: HeldLend<u32, crate::bounded::Region> = unsafe { *addr_of!((*block).rows) };
        let latest = ConsolidationMode::Latest;
        let mut forwarded = 0;
        // SAFETY: the zeroed hold is empty (`ZeroEmpty`); each reference to it ends before the next
        // is made, and none to its rows is made.
        let hold = unsafe { &mut *addr_of_mut!((*block).hold) };
        let done = consolidate(
            latest,
            &mut hold.lend(lend).of(1),
            &put("a", b"one", 1),
            &mut |_| forwarded += 1,
        );
        assert_eq!(done, Consolidated::Held);
        // The first row's place, its provenance the rows' block's: no reference to the hold or to
        // its rows is made of it.
        // SAFETY: the span the walk wrote in the block, which nothing writes during the read.
        let row = unsafe { rows.column(NonNull::new_unchecked(block.cast::<u8>()), &lines[1]) }
            .as_ptr()
            .cast_const()
            .cast::<HeldReply<u32, crate::bounded::Region>>();
        // SAFETY: as above.
        let hold = unsafe { &mut *addr_of_mut!((*block).hold) };
        let done = consolidate(
            latest,
            &mut hold.lend(lend).of(2),
            &put("bb", b"two", 2),
            &mut |_| forwarded += 1,
        );
        assert_eq!(done, Consolidated::Held);
        hold.lend(lend).forget(2);
        assert_eq!((hold.lend(lend).len(), forwarded), (1, 0));
        // SAFETY: the row holds the first get's reply, which nothing changes during the read.
        let (owner, is_a) = unsafe { ((*row).owner, (*row).key() == "a") };
        assert_eq!((owner, is_a), (Some(1), true));
        let mut room = HeldReply::room();
        assert!(hold.lend(lend).take_into(1, &mut room));
        let held = room.record();
        assert_eq!((held.keyexpr, held.payload), ("a", b"one".as_slice()));
        // SAFETY: the lend is the hold's, and its rows are reached by nothing after; the block goes
        // back with the layout it was given with.
        unsafe {
            hold.drop_lent_rows(lend);
            std::alloc::dealloc(block.cast::<u8>(), layout);
        }
        drop(rows);
    }

    /// A row reads back the key it was filled with, and a fill refused part way leaves the row
    /// with no key rather than the part of one. Turned red by a fill that leaves the earlier
    /// key's length in place while the new key's bytes are written.
    #[test]
    fn a_refused_fill_leaves_the_row_no_key() {
        let mut row = HeldReply::<u32, Static>::empty(Some(1));
        assert_eq!(row.fill(&put("a", b"x", 1), true), Ok(()));
        assert_eq!(row.key(), "a");
        let big = std::vec![0u8; HOLD_ROW_BYTES];
        let too_large = stated("bb", ReplyKind::Put, &big, Some(1));
        assert_eq!(row.fill(&too_large, true), Err(HoldRefused::TooLarge));
        assert_eq!(row.key(), "", "no part of a key is read");
    }

    /// The stamp order: a stamped reply displaces an unstamped one and not the other way round,
    /// and a tie goes to the later.
    #[test]
    fn a_stamp_is_ordered_by_time_then_id_and_none_is_lowest() {
        let at = |time: u64, zid: &'static [u8]| Some(TimestampParts { time, zid });
        assert!(stamp_at_least(at(1, &[1]), None));
        assert!(!stamp_at_least(None, at(1, &[1])));
        assert!(stamp_at_least(None, None));
        assert!(stamp_at_least(at(1, &[1]), at(1, &[1])));
        assert!(stamp_at_least(at(1, &[2]), at(1, &[1])));
        assert!(!stamp_at_least(at(1, &[1]), at(2, &[0])));
    }
}

#[cfg(all(test, feature = "link-peer"))]
mod link_peer_tests {
    use super::*;
    use crate::bounded::Static;

    /// A reply a consolidating get holds keeps its link's peer, and the room it is copied out
    /// into hands it on. Turned red by `HeldReply::fill` not copying it, or `HeldReply::record`
    /// not reading it.
    #[test]
    fn a_held_reply_keeps_its_link_peer() {
        let peer = crate::session_zid::SessionZid::new(&[0xc7, 5]).expect("a zid");
        let linked = ReplyRef {
            link_peer: Some(peer),
            ..ReplyRef::new(7, "a/b", ReplyKind::Put, b"answer")
        };
        let mut hold = HeldReplies::<u32, Static>::default();
        ReplyHold::hold(&mut hold.of(1), &linked, true).expect("held");
        let mut room = HeldReply::room();
        assert!(hold.take_into(1, &mut room), "the reply held");
        assert_eq!(room.record().link_peer, Some(peer));
    }
}

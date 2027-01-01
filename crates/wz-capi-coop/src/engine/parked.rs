// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The line of each link the session's reader reads on while it owes answers it had no room for: the
//! Requests it does not hand yet, and behind the first of them every record the link brings
//! (docs/design/reader-stops-for-room.md, section "The read stops past a batch"). The read of
//! such a link goes on, so the bytes its peer wrote leave the stream and the peer finds room for
//! what it owes in turn; a Request it reads then is not dispatched, which would make more answers
//! the link has no room for, but kept here, its key resolved as it was read, and dispatched in the order it came
//! once the link owes nothing (`DirectSink::hand_kept`). So is one read before the link told its peer
//! the end of the declarations, whose answer may be one that waits for that end
//! (`owed::Debts::requests_wait`). A record of any other kind behind it is kept as its frame held it,
//! with what the frame said (`Room::keep`), and handed in its turn, so the program is handed
//! what a peer sent in the order it sent it.
//!
//! A Request waits for room its peer makes, and the peer may make none before what it wrote behind the
//! Request is read: two sessions that fill each other's stream so would wait for each other for good.
//! So the line gives way where it is full, and there alone: the first record of it that is no Request goes
//! before the Requests ahead of it (`Next::Past`), and one more finds room. It is the escape channel of
//! the deadlocks that come of messages waiting for messages (Duato, "A New Theory of Deadlock-Free
//! Adaptive Routing in Wormhole Networks"; Song and Pinkston, on message-dependent deadlock), its model
//! `docs/formal/line-in-order`: the records that wait for nothing never stand in the way of those the peer
//! waits for, and keep their own order whatever they go before.
//!
//! The read stops once the Requests kept take more than one batch of the bytes the build's
//! sessions take (`caps::PICO_UNICAST_BATCH_BYTES`): the record it would read next stays in the
//! stream, and the link is read again once it owes nothing or the kept ones are dispatched
//! (`KeptRecords::takes_another`). It is shared by every link of the session, whose reads several
//! threads may make at once, so the room of a Request is taken before it is read, in the one hold of
//! the lock that says there is some (`KeptRecords::room_for`): one with none is left where its
//! link holds it. The store is a batch and, past it, a message of the most
//! bytes on a key of the session's own bound. The room of a Request is that of the longest key it may
//! be composed under (`KEY_MOST`), as its key is not known before it is read, so one read alone has
//! room for each Request of a batch it is let on to; one with none, a long one rejoined beside others
//! kept or one longer than the store, is not read while its link owes or Requests wait before it. No
//! Request goes before one kept before it. The records behind them take no more than what is there past a
//! batch, so they stop no read and no input of a link's; a Request that finds them where it would go has
//! them give way first, whichever link brought them (`KeptRecords::want`). Each takes its bytes, a head's,
//! and its key's where the
//! key does not lie in those bytes. A record kept lies where it was
//! written until it is let go of: the store moves those after one let go of down only while none is
//! lent to a dispatch, so the bytes a dispatch reads, with the store's lock let go of, are written
//! by no one.
//!
//! Beside the Requests lies input of the links read on by a reply that waits in a callback, for which
//! a link's own buffer had no room (`KeptRecords::keep_input`): bytes as the link's peer sent them,
//! handed to nobody and taken back into the link, in the order they came, before its next step reads it
//! (`KeptRecords::give_input`), or, a group's, whose row takes no input back, lent from here to the
//! walk of its next step (`KeptDatagrams`). A stream's bytes take no more than the batch the Requests kept
//! may, so what is past that is there for one Request whatever they brought meanwhile. A datagram is
//! taken off its socket whole or not at all, and how long it is no one knows before: it is let in as a
//! Request is, while no more than a batch is kept, and may lie past that. A Request that finds no room
//! then stays where its link holds it. Past its bound only the link that finds none is left to its
//! stack. A Request kept of a link came before any input of it kept, as the
//! link had handed it over, and goes first.
//!
//! The bytes are a place the session's plan lays out where the session may open a stream
//! (`arena::PlanShape::streams`). A session of datagram links alone has none and keeps no Request:
//! its link's room is made by its own socket and not by its peer's read, so its read stops at the
//! first answer it owes, the Request it would read next left in its datagram
//! (`DirectSink::leaves_request`; the same document, section 5).

use crate::atomic::{AtomicUsize, Ordering};
use core::mem::{ManuallyDrop, MaybeUninit};
use core::num::NonZeroU32;
use core::ptr::addr_of_mut;

use crate::arena::KeptPlace;
use wz_session_core::caps;
use wz_session_core::qos::Priority;

/// The bytes of Requests kept past which a read stops before its next record: one batch of the
/// most the build's sessions take.
const BATCH: usize = caps::PICO_UNICAST_BATCH_BYTES;

/// The bytes the store has past a batch: a head, a key of the session's own bound
/// (`caps::MAX_KEYEXPR_BYTES`), and the longest message it reads, a batch or one rejoined from its
/// fragments (`caps::PICO_FRAG_MAX_BYTES`).
const REQUEST_MOST: usize = HEAD + caps::MAX_KEYEXPR_BYTES + MESSAGE_MOST;
/// The longest key a Request is sure to be kept under in bytes of its own: one composed of a key its
/// peer declared and what the Request says after it. A longer one is kept where the store has the bytes
/// it needs past these (`Room::keep`), and one that lies in the Request's bytes takes none of its own
/// (`WHERE`).
const KEY_MOST: usize =
    caps::MAX_KEYEXPR_BYTES.saturating_mul(if caps::PEER_KEYS_RUN_LONGER { 4 } else { 1 });
/// The bytes a Request's room has for its head and its key, which are not known before it is read.
const HEAD_AND_KEY: usize = HEAD + KEY_MOST;
/// The longest message the store is sized to keep.
pub(super) const MESSAGE_MOST: usize = if caps::PICO_FRAG_MAX_BYTES > BATCH {
    caps::PICO_FRAG_MAX_BYTES
} else {
    BATCH
};

/// The bytes the records kept share: a batch, and room past it for the one Request a read is let on
/// to (`KeptRecords::takes_another`).
pub(crate) const KEPT_RECORD_BYTES: usize = BATCH + REQUEST_MOST;

/// The bytes the source of a group's datagram takes ahead of it (`source_bytes`).
#[cfg(all(wz_reads_on, any(feature = "group", test)))]
pub(super) const SOURCE: usize = 2 * core::mem::size_of::<u128>();

/// The bytes of a kept Request's head: its place, its link's generation, its key's length and its
/// wire's, two bytes each, and its flags and priority.
const HEAD: usize = 10;

/// The flag of a Request that came on the reliable channel.
const RELIABLE: u8 = 1;
/// The flag of a Request lent to a dispatch.
const LENT: u8 = 2;
/// The flag of a Request let go of, whose bytes a move down takes back.
const FREE: u8 = 4;
/// The flag of a Request whose key lies in its own bytes, in place of which where it starts in them is
/// kept (`WHERE`).
const INSIDE: u8 = 8;

/// The bytes of where a key starts in its Request's bytes.
const WHERE: usize = 2;

/// Where `key` starts in `wire`, where it lies there whole.
fn starts_in(key: &str, wire: &[u8]) -> Option<u16> {
    let at = key.as_ptr().addr().checked_sub(wire.as_ptr().addr())?;
    (at.checked_add(key.len())? <= wire.len())
        .then(|| u16::try_from(at).ok())
        .flatten()
}
/// The flag of input of a link kept as its peer sent it: its head's `key` counts the bytes the link
/// took back already, and its `wire` those that follow them.
const INPUT: u8 = 16;
/// The flag of a record that is no Request, kept as its frame held it: in place of a key the sequence
/// number of that frame lies (`SN`).
const RECORD: u8 = 32;

/// The bytes of the sequence number a record that is no Request is kept with.
const SN: usize = core::mem::size_of::<u64>();

/// The priority whose wire byte is `byte`, as a kept Request's head holds it
/// (`Priority::wire_byte`).
fn priority_of(byte: u8) -> Priority {
    match byte {
        0 => Priority::Control,
        1 => Priority::RealTime,
        2 => Priority::InteractiveHigh,
        3 => Priority::InteractiveLow,
        4 => Priority::DataHigh,
        5 => Priority::Data,
        6 => Priority::DataLow,
        _ => Priority::Background,
    }
}

/// A kept Request's head, as its bytes hold it.
#[derive(Clone, Copy)]
struct Head {
    place: u16,
    link: u16,
    key: u16,
    wire: u16,
    flags: u8,
    priority: u8,
}

impl Head {
    /// The bytes the Request takes with its head.
    fn len(&self) -> usize {
        HEAD.saturating_add(self.key_bytes())
            .saturating_add(usize::from(self.wire))
    }

    /// Whether it is a record of a link's line that is no Request, and is kept still.
    fn is_record(&self) -> bool {
        self.flags & (RECORD | FREE) == RECORD
    }

    /// The bytes between its head and its wire: its key's, or where in the wire that starts, or its
    /// frame's number.
    fn key_bytes(&self) -> usize {
        if self.flags & INSIDE != 0 {
            WHERE
        } else if self.flags & RECORD != 0 {
            SN
        } else {
            usize::from(self.key)
        }
    }

    fn of(bytes: &[u8; HEAD]) -> Self {
        let [p0, p1, l0, l1, k0, k1, w0, w1, flags, priority] = *bytes;
        Self {
            place: u16::from_le_bytes([p0, p1]),
            link: u16::from_le_bytes([l0, l1]),
            key: u16::from_le_bytes([k0, k1]),
            wire: u16::from_le_bytes([w0, w1]),
            flags,
            priority,
        }
    }

    fn bytes(&self) -> [u8; HEAD] {
        let [p0, p1] = self.place.to_le_bytes();
        let [l0, l1] = self.link.to_le_bytes();
        let [k0, k1] = self.key.to_le_bytes();
        let [w0, w1] = self.wire.to_le_bytes();
        [p0, p1, l0, l1, k0, k1, w0, w1, self.flags, self.priority]
    }
}

/// Where a kept Request came from: the place of its face, the generation of the link the place
/// held as it came (`FaceGate::link`), and the channel and priority of its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Origin {
    pub(super) at: usize,
    pub(super) link: u16,
    pub(super) reliable: bool,
    pub(super) priority: Priority,
}

/// What the store's lock keeps: how far its bytes are written, how many past them are taken for
/// records not read yet, how many of those written are of records that are no Request, how many times
/// one went before a Request, how many entries are lent, whether a Request wants the room those
/// records have, and whether a link's read left one since the last that was let go of.
struct Kept {
    used: usize,
    taken: usize,
    records: usize,
    passed: u32,
    lent: u16,
    wanted: bool,
    left: bool,
}

impl Kept {
    /// The bytes that count towards the batch past which a read stops: all but those of the records that
    /// are no Request.
    fn counted(&self) -> usize {
        self.used.saturating_sub(self.records)
    }

    /// The bytes of `head`, which lay at the end or were moved over, are nobody's any more.
    fn forget(&mut self, head: &Head) {
        if head.flags & RECORD != 0 {
            self.records = self.records.saturating_sub(head.len());
        }
    }
}

/// What a link's line holds (`KeptRecords::line`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Line {
    /// Whether the first of it is a record that is no Request, which waits for nothing.
    pub(super) begins: bool,
    /// Whether it holds one anywhere.
    pub(super) holds: bool,
    /// Whether it holds a Request.
    pub(super) asks: bool,
    /// Whether a Request wants the room such records have (`KeptRecords::want`).
    pub(super) wanted: bool,
}

/// Which entry of a link's line is lent (`KeptRecords::lend`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// The first.
    First,
    /// The first that is no Request, past those before it.
    Past,
}

/// The records kept, laid end to end in their bytes in the order they came, each behind its head.
// The bytes are written only under the lock, where none lies yet or at a head's flags, and
// read under the lock or, for one lent, past it: one lent is let go of by no one but
// its lender, and nothing moves while one is lent.
pub(super) struct KeptRecords {
    kept: wz_platform::os::Mutex<Kept>,
    /// How many records are kept and not let go of: what a look with no lock reads first.
    count: AtomicUsize,
    /// Where the bytes lie, `KEPT_RECORD_BYTES` of them and the store's alone; none in a session
    /// that keeps no Request.
    place: Option<KeptPlace>,
}

/// A record kept, lent to its dispatch: its bytes stay where they lie until it is let go of, as
/// this is dropped, or put back.
pub(super) struct LentOfLine<'s> {
    store: &'s KeptRecords,
    at: usize,
    /// What it is handed as.
    pub(super) of: LentOf<'s>,
    /// The record's bytes as its frame held them.
    pub(super) wire: &'s [u8],
    /// Whether it came on the reliable channel.
    pub(super) reliable: bool,
    /// The priority of the frame it came in.
    pub(super) priority: Priority,
}

/// What a record lent is handed as (`LentOfLine::of`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LentOf<'s> {
    /// A Request, on its key as it was resolved when it was read.
    Request(&'s str),
    /// Any other record, on the sequence number of its frame.
    Record(u64),
}

impl LentOfLine<'_> {
    /// Keep the record still, in its place in the line.
    pub(super) fn put_back(self) {
        let lent = ManuallyDrop::new(self);
        lent.store.lend_over(lent.at, true);
    }
}

impl Drop for LentOfLine<'_> {
    fn drop(&mut self) {
        self.store.lend_over(self.at, false);
    }
}

/// Input of a group's row kept, lent to the walk of its step: its bytes stay where they lie until it is
/// let go of, as this is dropped, or put back.
#[cfg(all(wz_reads_on, feature = "group"))]
struct LentInput<'s> {
    store: &'s KeptRecords,
    at: usize,
    bytes: &'s [u8],
}

#[cfg(all(wz_reads_on, feature = "group"))]
impl LentInput<'_> {
    /// Keep the input still, the first of its row's again.
    fn put_back(self) {
        let lent = ManuallyDrop::new(self);
        lent.store.lend_over(lent.at, true);
    }
}

#[cfg(all(wz_reads_on, feature = "group"))]
impl Drop for LentInput<'_> {
    fn drop(&mut self) {
        self.store.lend_over(self.at, false);
    }
}

/// The datagrams the store keeps of a group's row, each behind its source, which the walk of the row's
/// step reads before its socket.
#[cfg(all(wz_reads_on, feature = "group"))]
pub(super) struct KeptDatagrams<'s> {
    store: &'s KeptRecords,
    of: (usize, u16),
    lent: Option<LentInput<'s>>,
}

#[cfg(all(wz_reads_on, feature = "group"))]
impl<'s> KeptDatagrams<'s> {
    /// Those of the row and link `of`, none where the store keeps nothing.
    pub(super) fn of(store: &'s KeptRecords, of: (usize, u16)) -> Option<Self> {
        store.any().then_some(Self {
            store,
            of,
            lent: None,
        })
    }

    /// The next datagram and its source, the one before it let go of.
    #[cold]
    #[inline(never)]
    pub(super) fn lend_next(&mut self) -> Option<(&[u8], core::net::SocketAddr)> {
        self.lent = None;
        self.lent = self.store.lend_input(self.of);
        let bytes: &[u8] = self.lent.as_ref()?.bytes;
        let (source, datagram) = bytes.split_first_chunk::<SOURCE>()?;
        Some((datagram, source_of(source)?))
    }

    /// Keep the datagram lent last, the next again.
    pub(super) fn keep(&mut self) {
        if let Some(lent) = self.lent.take() {
            lent.put_back();
        }
    }
}

/// `source` as the bytes ahead of a datagram kept hold it: its address, an IPv4 one as the IPv6 one that
/// maps it, and then which family it is of, its port, and of an IPv6 one its flow and its scope.
#[cfg(all(wz_reads_on, feature = "group"))]
pub(super) fn source_bytes(source: core::net::SocketAddr) -> [u8; SOURCE] {
    use core::net::SocketAddr;
    let (kind, ip, flow, scope) = match source {
        SocketAddr::V4(source) => (4u8, source.ip().to_ipv6_mapped(), 0, 0),
        SocketAddr::V6(source) => (6, *source.ip(), source.flowinfo(), source.scope_id()),
    };
    let rest = u128::from(kind)
        | u128::from(source.port()) << 8
        | u128::from(flow) << 24
        | u128::from(scope) << 56;
    let mut bytes = [0; SOURCE];
    if let Some(at) = bytes.first_chunk_mut() {
        *at = ip.octets();
    }
    if let Some(at) = bytes.last_chunk_mut() {
        *at = rest.to_le_bytes();
    }
    bytes
}

/// The source `source_bytes` wrote as `bytes`.
#[cfg(all(wz_reads_on, feature = "group"))]
fn source_of(bytes: &[u8; SOURCE]) -> Option<core::net::SocketAddr> {
    use core::net::{Ipv6Addr, SocketAddr, SocketAddrV6};
    let ip = Ipv6Addr::from(*bytes.first_chunk::<16>()?);
    let [kind, port0, port1, f0, f1, f2, f3, s0, s1, s2, s3, ..] = *bytes.last_chunk::<16>()?;
    let port = u16::from_le_bytes([port0, port1]);
    if kind == 4 {
        return Some(SocketAddr::from((ip.to_ipv4_mapped()?, port)));
    }
    let (flow, scope) = ([f0, f1, f2, f3], [s0, s1, s2, s3]);
    let (flow, scope) = (u32::from_le_bytes(flow), u32::from_le_bytes(scope));
    Some(SocketAddr::V6(SocketAddrV6::new(ip, port, flow, scope)))
}

/// The room of one Request in the store, taken before it is read (`KeptRecords::room_for`): what
/// the Request is kept in, and given back as this is dropped.
pub(super) struct Room<'s> {
    store: &'s KeptRecords,
    bytes: NonZeroU32,
}

/// A [`Room`] put by in its bytes alone, for a value that names its store another way: taken still
/// until it is a room again (`KeptRecords::room_of`), which whoever holds this makes of it.
#[must_use = "the room is given back by the `Room` made of this"]
pub(super) struct RoomLeft(NonZeroU32);

impl Drop for Room<'_> {
    fn drop(&mut self) {
        let mut kept = self.store.kept.lock();
        kept.taken = kept.taken.saturating_sub(self.bytes.get() as usize);
    }
}

impl Room<'_> {
    /// The room put by, taken still.
    pub(super) fn left(self) -> RoomLeft {
        RoomLeft(ManuallyDrop::new(self).bytes)
    }

    /// Keep the record `wire` that came from `from`, to be handed as `of`, in this room behind
    /// those kept before it: whether it is kept, which only one longer than the room was taken for
    /// is not, where the store has no more to give it.
    pub(super) fn keep(self, from: Origin, of: LentOf<'_>, wire: &[u8]) -> bool {
        let Origin {
            at,
            link,
            reliable,
            priority,
        } = from;
        let (key, inside, sn) = match of {
            LentOf::Request(key) => (key, starts_in(key, wire).map(u16::to_le_bytes), None),
            LentOf::Record(sn) => ("", None, Some(sn.to_le_bytes())),
        };
        let (Ok(place), Ok(key_len), Ok(wire_len)) = (
            u16::try_from(at),
            u16::try_from(key.len()),
            u16::try_from(wire.len()),
        ) else {
            return false;
        };
        let head = Head {
            place,
            link,
            key: key_len,
            wire: wire_len,
            flags: if reliable { RELIABLE } else { 0 }
                | if inside.is_some() { INSIDE } else { 0 }
                | if sn.is_some() { RECORD } else { 0 },
            priority: priority.wire_byte(),
        };
        let key = match (&inside, &sn) {
            (Some(at), _) => at.as_slice(),
            (None, Some(sn)) => sn.as_slice(),
            (None, None) => key.as_bytes(),
        };
        let len = head.len();
        let (store, taken) = (self.store, self.bytes.get() as usize);
        let mut kept = store.kept.lock();
        let start = kept.used;
        // What the room is short of, taken past all that is kept and taken.
        let short = len.saturating_sub(taken);
        if short > 0 && start.saturating_add(kept.taken).saturating_add(short) > store.room() {
            return false;
        }
        let _ = ManuallyDrop::new(self);
        store.set_head(start, &head);
        // SAFETY: the bytes from `start` on hold no record (`used` ends the last), and `len` of them lie
        // inside the store: what is written and what is taken never pass it (`KeptRecords::room_for`),
        // and `len` passes the room's by no more than what neither reaches. They are written under the
        // lock.
        unsafe {
            let body = store.base().add(start.saturating_add(HEAD));
            core::ptr::copy_nonoverlapping(key.as_ptr(), body, key.len());
            core::ptr::copy_nonoverlapping(wire.as_ptr(), body.add(key.len()), wire.len());
        }
        kept.used = start.saturating_add(len);
        kept.taken = kept.taken.saturating_sub(taken);
        if head.is_record() {
            kept.records = kept.records.saturating_add(len);
        }
        store.count.fetch_add(1, Ordering::AcqRel);
        true
    }
}

impl KeptRecords {
    /// Nothing kept, made in `at` field by field, so the store is never whole in a frame; its
    /// records are kept in `place`, and none is where there is none.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The store is not moved from `at` until it is dropped there. `place`
    /// holds `KEPT_RECORD_BYTES` at least, reached by nothing but the store while it stands.
    pub(super) unsafe fn init_at(at: core::ptr::NonNull<Self>, place: Option<KeptPlace>) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once; the lock's value is written in the
        // place the mutex hands back before it is taken.
        unsafe {
            addr_of_mut!((*at).count).write(AtomicUsize::new(0));
            addr_of_mut!((*at).place).write(place);
            wz_platform::os::mutex_in(
                core::ptr::NonNull::new_unchecked(addr_of_mut!((*at).kept)),
                |place: &mut MaybeUninit<Kept>| {
                    place.write(Kept {
                        used: 0,
                        taken: 0,
                        records: 0,
                        passed: 0,
                        lent: 0,
                        wanted: false,
                        left: false,
                    })
                },
            );
        }
    }

    /// The head of the record at `at`, read under the lock.
    fn head(&self, at: usize) -> Head {
        let mut head = [0; HEAD];
        // SAFETY: `at` is the start of a record written under the lock the caller holds, whose
        // head lies inside the bytes; nothing writes it outside the lock.
        unsafe {
            core::ptr::copy_nonoverlapping(self.base().add(at), head.as_mut_ptr(), HEAD);
        }
        Head::of(&head)
    }

    /// Write `head` at `at`, under the lock.
    fn set_head(&self, at: usize, head: &Head) {
        // SAFETY: `at` is the start of a record inside the bytes, under the lock the caller
        // holds; a lend reads the record's key and wire past its head, never the head itself.
        unsafe {
            core::ptr::copy_nonoverlapping(head.bytes().as_ptr(), self.base().add(at), HEAD);
        }
    }

    /// Where the bytes start: read only where a record is kept or about to be, which no store
    /// with no place holds one of (`Self::room`).
    fn base(&self) -> *mut u8 {
        self.place
            .as_ref()
            .map_or(core::ptr::null_mut(), |place| place.as_ptr().as_ptr())
    }

    /// How many bytes the records kept share.
    fn room(&self) -> usize {
        if self.place.is_some() {
            KEPT_RECORD_BYTES
        } else {
            0
        }
    }

    /// Whether this session keeps no record, its links datagrams alone: the read of a link that
    /// owes answers stops, the next Request left where it was received.
    pub(super) fn keeps_none(&self) -> bool {
        self.place.is_none()
    }

    /// The records under the lock, each with where it starts, in the order they came.
    fn heads(&self, kept: &Kept) -> impl Iterator<Item = (usize, Head)> + '_ {
        let used = kept.used;
        let mut at = 0usize;
        core::iter::from_fn(move || {
            if at.saturating_add(HEAD) > used {
                return None;
            }
            let head = self.head(at);
            let this = at;
            at = at.saturating_add(head.len());
            Some((this, head))
        })
    }

    /// Whether anything is kept: what a look asks first, with no lock.
    pub(super) fn any(&self) -> bool {
        self.count.load(Ordering::Acquire) > 0
    }

    /// The records under the lock of the line of the link `link` names, which place `at` holds.
    fn line_of(
        &self,
        kept: &Kept,
        (at, link): (usize, u16),
    ) -> impl Iterator<Item = (usize, Head)> + '_ {
        self.heads(kept).filter(move |(_, head)| {
            head.flags & (FREE | INPUT) == 0 && usize::from(head.place) == at && head.link == link
        })
    }

    /// Whether the line of the link `link` names holds anything, place `at` holding that link.
    pub(super) fn holds_at(&self, at: usize, link: u16) -> bool {
        self.any() && self.line_of(&self.kept.lock(), (at, link)).next().is_some()
    }

    /// What the line of the link `of` names holds, `None` where nothing is kept of it.
    pub(super) fn line(&self, of: (usize, u16)) -> Option<Line> {
        if !self.any() {
            return None;
        }
        let kept = self.kept.lock();
        let mut records = self.line_of(&kept, of).map(|(_, head)| head.is_record());
        let begins = records.next()?;
        let mut line = Line {
            begins,
            holds: begins,
            asks: !begins,
            wanted: kept.wanted,
        };
        for record in records {
            line.holds |= record;
            line.asks |= !record;
        }
        Some(line)
    }

    /// Whether the read of a link left a Request for want of room (`Self::want`) since this was asked last:
    /// asked by who let go of an entry, the reads to go on where there may be some now.
    pub(super) fn take_left(&self) -> bool {
        core::mem::take(&mut self.kept.lock().left)
    }

    /// The read of a link leaves a Request for want of room: have the records that are no Request give way
    /// to it, of each link `live` names still (`Next::Past`), and say whether there is one. No other is kept
    /// until none is left, so what they free is the Request's. The read is told once an entry is let go of
    /// (`Self::take_left`), and asks for the room once more after this, for one let go of before it.
    pub(super) fn want(&self, live: &dyn Fn(usize, u16) -> bool) -> bool {
        let mut kept = self.kept.lock();
        kept.left = true;
        kept.wanted = self
            .heads(&kept)
            .any(|(_, head)| head.is_record() && live(usize::from(head.place), head.link));
        kept.wanted
    }

    /// Count a record that goes before a Request read before it: how many did, this one among them.
    pub(super) fn pass(&self) -> u32 {
        let mut kept = self.kept.lock();
        kept.passed = kept.passed.saturating_add(1);
        kept.passed
    }

    /// How many records went before a Request (`Self::pass`).
    #[cfg(all(test, feature = "std", feature = "push", feature = "declare"))]
    pub(super) fn passed(&self) -> u32 {
        self.kept.lock().passed
    }

    /// Lend `read` the room for input of the link `link` of place `at` behind all that is kept,
    /// `least` bytes or more, and keep what it answers it wrote: behind the bytes kept of the link last
    /// where nothing was kept since, and as an entry of its own where `apart`. How many it wrote,
    /// `None` where there was not so much room, those let go of and those of a link `live` names no
    /// more taken back first. The store is held while `read` runs, which waits for nothing.
    #[cfg(wz_reads_on)]
    #[cold]
    #[inline(never)]
    pub(super) fn keep_input(
        &self,
        (at, link): (usize, u16),
        least: usize,
        apart: bool,
        live: &dyn Fn(usize, u16) -> bool,
        mut read: wz_runtime_coop::session_drive::OnRoom<'_>,
    ) -> Option<usize> {
        let place = u16::try_from(at).ok()?;
        let mut kept = self.kept.lock();
        // The bytes an entry begun now has for its input: what is kept behind a Request of a link takes
        // none of the batch the input may.
        let free = |kept: &Kept| {
            let counted = kept.counted().saturating_add(kept.taken);
            let there = self
                .room()
                .saturating_sub(kept.used.saturating_add(kept.taken));
            let most = match apart {
                false => BATCH.saturating_sub(counted).min(there),
                true if counted <= BATCH => there,
                true => 0,
            };
            most.saturating_sub(HEAD)
        };
        if free(&kept) < least && kept.lent == 0 {
            self.move_down(&mut kept, live);
        }
        let room = free(&kept);
        if room < least {
            return None;
        }
        let last = self.heads(&kept).last().filter(|(_, head)| {
            !apart
                && head.flags == INPUT
                && usize::from(head.place) == at
                && head.link == link
                && usize::from(head.wire).saturating_add(room) <= usize::from(u16::MAX)
        });
        let start = kept.used;
        // What is read joins the last entry where it lies against it, with no head of its own.
        let body = match last {
            Some(_) => start,
            None => start.saturating_add(HEAD),
        };
        let room = room.min(usize::from(u16::MAX));
        // SAFETY: the bytes from `used` on hold nothing, `room` of them past a head lie inside the
        // store (`free`), written since the session's memory was made, and the lock held keeps every
        // other reader and writer of them off until `read` returned.
        let lent = unsafe { core::slice::from_raw_parts_mut(self.base().add(body), room) };
        let got = read.call(lent).min(room);
        let more = u16::try_from(got).ok()?;
        if more == 0 {
            return Some(0);
        }
        if let Some((from, head)) = last {
            let wire = head.wire.saturating_add(more);
            self.set_head(from, &Head { wire, ..head });
        } else {
            let head = Head {
                place,
                link,
                key: 0,
                wire: more,
                flags: INPUT,
                priority: 0,
            };
            self.set_head(start, &head);
            self.count.fetch_add(1, Ordering::AcqRel);
        }
        kept.used = body.saturating_add(got);
        Some(got)
    }

    /// The first input kept of the link `link` of place `at`, read under the lock `kept` is of: where
    /// its entry lies, its head, and whether more of the link's follows.
    #[cfg(wz_reads_on)]
    #[cold]
    #[inline(never)]
    fn first_input(&self, kept: &Kept, (at, link): (usize, u16)) -> Option<(usize, Head, bool)> {
        let mut mine = self.heads(kept).filter(|(_, head)| {
            head.flags & (INPUT | FREE) == INPUT
                && usize::from(head.place) == at
                && head.link == link
        });
        let (start, head) = mine.next()?;
        Some((start, head, mine.next().is_some()))
    }

    /// Move the first input kept of the link `link` of place `at` into `room`, as much of its entry as
    /// `room` takes: how many bytes, and whether more of the link's is kept.
    #[cfg(wz_reads_on)]
    pub(super) fn give_input(&self, of: (usize, u16), room: &mut [u8]) -> (usize, bool) {
        if !self.any() {
            return (0, false);
        }
        let mut kept = self.kept.lock();
        let Some((start, head, more)) = self.first_input(&kept, of) else {
            return (0, false);
        };
        let gave = usize::from(head.wire).min(room.len());
        let (Ok(taken), Some(room)) = (u16::try_from(gave), room.get_mut(..gave)) else {
            return (0, true);
        };
        // SAFETY: the entry lies inside the store, written under the lock held, its bytes not taken
        // back yet past its head and those that were; `room` is the caller's own.
        unsafe {
            let from = self.base().add(
                start
                    .saturating_add(HEAD)
                    .saturating_add(usize::from(head.key)),
            );
            core::ptr::copy_nonoverlapping(from, room.as_mut_ptr(), gave);
        }
        let left = head.wire.saturating_sub(taken);
        if left == 0 {
            self.let_go(&mut kept, start);
        } else {
            let key = head.key.saturating_add(taken);
            self.set_head(
                start,
                &Head {
                    key,
                    wire: left,
                    ..head
                },
            );
        }
        (gave, more || left > 0)
    }

    /// Lend the first input kept of the link `link` of place `at`, a unit kept apart, as it lies; none
    /// where none is kept, or that one is lent.
    #[cfg(all(wz_reads_on, feature = "group"))]
    #[cold]
    #[inline(never)]
    fn lend_input(&self, of: (usize, u16)) -> Option<LentInput<'_>> {
        if !self.any() {
            return None;
        }
        let mut kept = self.kept.lock();
        let (start, head, _) = self.first_input(&kept, of)?;
        if head.flags & LENT != 0 {
            return None;
        }
        self.set_head(
            start,
            &Head {
                flags: head.flags | LENT,
                ..head
            },
        );
        kept.lent = kept.lent.saturating_add(1);
        // SAFETY: the entry lies inside the store, written under the lock held, and is lent now: no one
        // writes its bytes, nor moves them, until the lend ends.
        let bytes = unsafe {
            let body = self.base().add(start.saturating_add(HEAD)).cast_const();
            core::slice::from_raw_parts(body, usize::from(head.wire))
        };
        Some(LentInput {
            store: self,
            at: start,
            bytes,
        })
    }

    /// The lend of what is kept at `start` is over: it is kept still, where it lies in its link's line,
    /// where `keeps`, and let go of else.
    #[cold]
    #[inline(never)]
    fn lend_over(&self, start: usize, keeps: bool) {
        let mut kept = self.kept.lock();
        kept.lent = kept.lent.saturating_sub(1);
        if keeps {
            let head = self.head(start);
            let flags = head.flags & !LENT;
            self.set_head(start, &Head { flags, ..head });
        } else {
            self.let_go(&mut kept, start);
        }
    }

    /// Whether input of the link `of` names is kept.
    #[cfg(all(wz_reads_on, feature = "group"))]
    pub(super) fn keeps_input_of(&self, of: (usize, u16)) -> bool {
        let kept = self.kept.lock();
        self.first_input(&kept, of).is_some()
    }

    /// Let go of the input of the link `link` of place `at`, which nothing takes any more.
    #[cfg(all(wz_reads_on, feature = "group"))]
    #[cold]
    #[inline(never)]
    pub(super) fn let_go_input(&self, of: (usize, u16)) {
        while let Some(gone) = self.lend_input(of) {
            drop(gone);
        }
    }

    /// Whether a read goes on to its next record while its link owes: the Requests kept,
    /// and those let go of whose bytes are not taken back yet, take a batch or less, what is kept behind
    /// them aside. Those let go
    /// of and those of a link `live` names no more are taken back first, while none is lent, so
    /// bytes nothing holds stop no read. Never in a session that keeps none
    /// (`Self::keeps_none`).
    pub(super) fn takes_another(&self, live: impl Fn(usize, u16) -> bool) -> bool {
        if self.keeps_none() {
            return false;
        }
        if !self.any() {
            return true;
        }
        let mut kept = self.kept.lock();
        if kept.counted() > BATCH && kept.lent == 0 {
            self.move_down(&mut kept, &live);
        }
        kept.counted() <= BATCH
    }

    /// Take the room of a Request of `wire` bytes at most, whatever its key, so the read that is let
    /// on to it keeps it (`Room::keep`) whatever other reads keep meanwhile. Where the bytes do not
    /// fit, and nothing is lent, those let go of and those of a link `live` names no more are
    /// taken back first. `None` where they do not fit even so: the
    /// Request stays where its link holds it.
    pub(super) fn room_for(
        &self,
        wire: usize,
        live: impl Fn(usize, u16) -> bool,
    ) -> Option<Room<'_>> {
        self.take_room(
            &mut self.kept.lock(),
            HEAD_AND_KEY.saturating_add(wire),
            wire,
            &live,
        )
    }

    /// Take the room of a record of `wire` bytes at most that is no Request, as [`Self::room_for`] that
    /// of one. `None` as well where such records have all that is theirs, and while a Request wants what
    /// they have (`Self::want`).
    pub(super) fn room_for_record(
        &self,
        wire: usize,
        live: impl Fn(usize, u16) -> bool,
    ) -> Option<Room<'_>> {
        let bytes = (HEAD + SN).saturating_add(wire);
        let mut kept = self.kept.lock();
        if kept.wanted || kept.records.saturating_add(bytes) > REQUEST_MOST {
            if kept.lent == 0 {
                self.move_down(&mut kept, &live);
            }
            kept.wanted &= kept.records != 0;
            if kept.wanted || kept.records.saturating_add(bytes) > REQUEST_MOST {
                return None;
            }
        }
        self.take_room(&mut kept, bytes, wire, &live)
    }

    /// Take `bytes` for a record of `wire` bytes, under the lock.
    fn take_room(
        &self,
        kept: &mut Kept,
        bytes: usize,
        wire: usize,
        live: &dyn Fn(usize, u16) -> bool,
    ) -> Option<Room<'_>> {
        // One whose length its head has no bits for fits nowhere.
        u16::try_from(wire).ok()?;
        let taken = u32::try_from(bytes).ok().and_then(NonZeroU32::new)?;
        let free = |kept: &Kept| {
            self.room()
                .saturating_sub(kept.used.saturating_add(kept.taken))
        };
        if free(kept) < bytes && kept.lent == 0 {
            self.move_down(kept, live);
        }
        if free(kept) < bytes {
            return None;
        }
        kept.taken = kept.taken.saturating_add(bytes);
        Some(Room {
            store: self,
            bytes: taken,
        })
    }

    /// The room `left` was of this store (`Room::left`).
    pub(super) fn room_of(&self, left: RoomLeft) -> Room<'_> {
        Room {
            store: self,
            bytes: left.0,
        }
    }

    /// Give back the room put by as `left`, in which nothing was kept.
    #[cold]
    #[inline(never)]
    pub(super) fn give_back(&self, left: RoomLeft) {
        drop(self.room_of(left));
    }

    /// Lend the entry `next` names of the line of the link `link`, which place `at` holds, letting go
    /// of each record of the place's earlier links found before it. `None` where
    /// the line holds none, or it is lent already.
    pub(super) fn lend(&self, (at, link): (usize, u16), next: Next) -> Option<LentOfLine<'_>> {
        if !self.any() {
            return None;
        }
        let mut kept = self.kept.lock();
        let mut found = None;
        let mut gone = 0usize;
        for (start, head) in self.heads(&kept) {
            if head.flags & (FREE | INPUT) != 0 || usize::from(head.place) != at {
                continue;
            }
            if head.link != link {
                if head.flags & LENT == 0 {
                    gone = gone.saturating_add(1);
                    self.set_head(
                        start,
                        &Head {
                            flags: head.flags | FREE,
                            ..head
                        },
                    );
                }
                continue;
            }
            if next == Next::Past && !head.is_record() {
                continue;
            }
            found = Some((start, head));
            break;
        }
        if gone > 0 {
            self.count.fetch_sub(gone, Ordering::AcqRel);
        }
        let (start, head) = found?;
        if head.flags & LENT != 0 {
            return None;
        }
        self.set_head(
            start,
            &Head {
                flags: head.flags | LENT,
                ..head
            },
        );
        kept.lent = kept.lent.saturating_add(1);
        let (key_len, wire_len) = (head.key_bytes(), usize::from(head.wire));
        // SAFETY: the record lies inside the bytes, written under the lock, and is lent now: no
        // one writes its key and wire, nor moves them, until the lend is dropped.
        let (key, wire) = unsafe {
            let body = self.base().add(start.saturating_add(HEAD)).cast_const();
            (
                core::slice::from_raw_parts(body, key_len),
                core::slice::from_raw_parts(body.add(key_len), wire_len),
            )
        };
        let of = if head.is_record() {
            LentOf::Record(key.try_into().map_or(0, u64::from_le_bytes))
        } else {
            let key = match <[u8; WHERE]>::try_from(key) {
                Ok(at) if head.flags & INSIDE != 0 => {
                    let at = usize::from(u16::from_le_bytes(at));
                    wire.get(at..at.saturating_add(usize::from(head.key)))
                        .unwrap_or_default()
                }
                _ => key,
            };
            LentOf::Request(core::str::from_utf8(key).unwrap_or_default())
        };
        Some(LentOfLine {
            store: self,
            at: start,
            of,
            wire,
            reliable: head.flags & RELIABLE != 0,
            priority: priority_of(head.priority),
        })
    }

    /// Let go of the record at `start`, under the lock: its bytes are taken back by the next move
    /// down, at once where none is kept after it.
    fn let_go(&self, kept: &mut Kept, start: usize) {
        let head = self.head(start);
        self.set_head(
            start,
            &Head {
                flags: (head.flags | FREE) & !LENT,
                ..head
            },
        );
        self.count.fetch_sub(1, Ordering::AcqRel);
        if start.saturating_add(head.len()) == kept.used {
            kept.used = start;
            kept.forget(&head);
        }
        if self.count.load(Ordering::Acquire) == 0 {
            kept.used = 0;
            kept.records = 0;
        }
    }

    /// Move the records still kept down over those let go of and those of a link `live` names no
    /// more, under the lock while none is lent.
    #[cold]
    #[inline(never)]
    fn move_down(&self, kept: &mut Kept, live: &dyn Fn(usize, u16) -> bool) {
        let (mut from, mut to) = (0usize, 0usize);
        while from.saturating_add(HEAD) <= kept.used {
            let head = self.head(from);
            let len = head.len();
            let gone = head.flags & FREE != 0;
            let stale = !gone && !live(usize::from(head.place), head.link);
            if stale {
                self.count.fetch_sub(1, Ordering::AcqRel);
            }
            if gone || stale {
                kept.forget(&head);
            } else {
                if to != from {
                    // SAFETY: both ranges lie inside the bytes, under the lock, with nothing lent.
                    unsafe { core::ptr::copy(self.base().add(from), self.base().add(to), len) };
                }
                to = to.saturating_add(len);
            }
            from = from.saturating_add(len);
        }
        kept.used = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Have `kept` keep `bytes` as input of the link `from` names, as a read into it does.
    #[cfg(wz_reads_on)]
    fn keep_input(kept: &KeptRecords, from: (usize, u16), apart: bool, bytes: &[u8]) -> bool {
        let mut copy = |room: &mut [u8]| {
            room[..bytes.len()].copy_from_slice(bytes);
            bytes.len()
        };
        let read = wz_runtime_coop::session_drive::OnRoom::new(&mut copy);
        let kept = kept.keep_input(from, bytes.len(), apart, &live, read);
        kept.is_some_and(|got| got == bytes.len())
    }

    /// Input of a link lies beside the Requests: each link's comes back in the order it was read, a
    /// part at a time, each unit kept apart by itself, and no lend of a Request finds any, nor does a
    /// look for one. Input of one read against that of the last takes no head of its own. Turned red by
    /// input lent as a Request, by one link's given to another, or by a part given twice.
    #[cfg(wz_reads_on)]
    #[test]
    fn input_kept_of_a_link_comes_back_in_order_beside_the_requests() {
        let kept = store();
        let mut room = [0u8; 4];
        assert_eq!(kept.give_input((1, 7), &mut room), (0, false), "none kept");
        assert!(keep_input(&kept, (1, 7), false, b"abcd"));
        assert!(keep_input(&kept, (1, 7), false, b"ef"));
        assert_eq!(kept.kept.lock().used, HEAD + 6, "one entry");
        assert!(kept.keep(from(1, 7, true, Priority::Data), "k", b"asked", live));
        assert!(keep_input(&kept, (2, 7), true, b"one"));
        assert!(keep_input(&kept, (2, 7), true, b"two"));
        assert!(keep_input(&kept, (1, 7), false, b"gh"));
        assert!(!kept.holds_at(2, 7), "input is no Request");
        let asked = kept.first(1, 7).expect("the Request");
        assert_eq!((asked.key(), asked.wire), ("k", &b"asked"[..]));
        for (gave, more) in [(&b"abcd"[..], true), (b"ef", true), (b"gh", false)] {
            assert_eq!(kept.give_input((1, 7), &mut room), (gave.len(), more));
            assert_eq!(&room[..gave.len()], gave);
        }
        drop(asked);
        assert_eq!(kept.give_input((2, 8), &mut room), (0, false), "another's");
        for (gave, more) in [(b"one", true), (b"two", false)] {
            assert_eq!(kept.give_input((2, 7), &mut room), (3, more));
            assert_eq!(&room[..3], gave);
        }
        assert!(!kept.any(), "every one let go of");
    }

    /// A stream's input takes no more of the store than a batch, so a Request that takes all that is past
    /// a batch with the longest key fits; a datagram is let in while no more than that is kept, and none after it. The bytes of a link
    /// that is gone are taken back for either. A read that finds nothing keeps nothing. Turned red by a
    /// stream's input that fills the room kept for a Request, by datagrams let in past a batch, or by a
    /// gone link's bytes that stay.
    #[cfg(wz_reads_on)]
    #[test]
    fn input_leaves_the_room_of_a_request_and_a_gone_link_s_is_taken_back() {
        let kept = store();
        assert_eq!(
            kept.keep_input(
                (1, 1),
                1,
                false,
                &live,
                wz_runtime_coop::session_drive::OnRoom::new(&mut |_| 0)
            ),
            Some(0)
        );
        assert!(!kept.any(), "nothing was read");
        let mut took = 0;
        let fill = |room: &mut [u8]| {
            room.fill(0x5a);
            room.len()
        };
        while kept
            .keep_input(
                (1, 1),
                1,
                false,
                &live,
                wz_runtime_coop::session_drive::OnRoom::new(&mut { fill }),
            )
            .is_some()
        {
            took += 1;
        }
        assert!(took >= 1, "CONTROL: some was kept");
        assert_eq!(kept.kept.lock().used, BATCH);
        assert!(
            kept.room_for(REQUEST_MOST.saturating_sub(HEAD_AND_KEY), live)
                .is_some(),
            "a Request that takes all past a batch"
        );
        let other = [0x5b; SOURCE + 1];
        assert!(keep_input(&kept, (3, 1), true, &other), "past a batch");
        assert!(!keep_input(&kept, (2, 1), true, &other), "no other");
        let taken = kept.keep_input(
            (2, 1),
            other.len(),
            true,
            &|place, _| place != 1,
            wz_runtime_coop::session_drive::OnRoom::new(&mut |room| {
                room[..other.len()].copy_from_slice(&other);
                other.len()
            }),
        );
        assert_eq!(
            taken,
            Some(other.len()),
            "the gone link's bytes are taken back"
        );
        let mut room = [0u8; SOURCE + 2];
        assert_eq!(kept.give_input((1, 1), &mut room), (0, false));
        assert_eq!(kept.give_input((2, 1), &mut room), (other.len(), false));
        assert_eq!(room[..other.len()], other);
        assert_eq!(kept.give_input((3, 1), &mut room), (other.len(), false));
        // One as long as a batch finds room behind its source in a store that keeps nothing.
        let longest = BATCH.min(usize::from(wz_session_core::link::UDP_MAX_MTU));
        let longest = alloc::vec![0x5c; SOURCE + longest];
        assert!(keep_input(&kept, (2, 1), true, &longest), "the longest");
    }

    /// The datagrams kept of a group's row are lent one by one in the order they came, each with the
    /// source it came from whole, beside those of another row: one kept again is the next again, and
    /// what is kept meanwhile lies behind it, moving nothing. Turned red by one lent out of its order,
    /// by a source cut short, or by one kept again let go of (`KeptDatagrams`).
    #[cfg(all(wz_reads_on, feature = "group"))]
    #[test]
    fn the_datagrams_kept_of_a_group_are_lent_in_order_with_their_sources() {
        use core::net::SocketAddr;
        let kept = store();
        assert!(KeptDatagrams::of(&kept, (3, 0)).is_none(), "none kept");
        let sources: [SocketAddr; 2] = [
            "10.0.0.9:7447".parse().expect("an address"),
            SocketAddr::V6(core::net::SocketAddrV6::new(
                "fe80::9".parse().expect("an address"),
                7448,
                0x0102_0304,
                0x0506_0708,
            )),
        ];
        let keep = |row, source, bytes: &[u8]| {
            let whole = [&source_bytes(source)[..], bytes].concat();
            assert!(keep_input(&kept, (row, 0), true, &whole));
        };
        keep(3, sources[0], b"one");
        keep(4, sources[0], b"another's");
        keep(3, sources[1], b"two");
        let mut lent = KeptDatagrams::of(&kept, (3, 0)).expect("some kept");
        assert_eq!(lent.lend_next(), Some((&b"one"[..], sources[0])));
        lent.keep();
        keep(3, sources[0], b"three");
        drop(lent);
        let mut lent = KeptDatagrams::of(&kept, (3, 0)).expect("some kept");
        for (bytes, source) in [
            (&b"one"[..], sources[0]),
            (b"two", sources[1]),
            (b"three", sources[0]),
        ] {
            assert!(kept.keeps_input_of((3, 0)));
            assert_eq!(lent.lend_next(), Some((bytes, source)));
        }
        assert_eq!(lent.lend_next(), None);
        assert!(!kept.keeps_input_of((3, 0)), "each let go of");
        assert!(kept.keeps_input_of((4, 0)), "another row's stay");
        assert_eq!(kept.kept.lock().lent, 0);
    }

    /// A store made in place, as the engine makes it, of a session that may open a stream.
    fn store() -> alloc::boxed::Box<KeptRecords> {
        store_in(Some(crate::arena::kept_place(KEPT_RECORD_BYTES)))
    }

    /// A store made in place over `bytes`, none for a session of datagram links alone.
    fn store_in(bytes: Option<KeptPlace>) -> alloc::boxed::Box<KeptRecords> {
        let mut place = alloc::boxed::Box::<KeptRecords>::new_uninit();
        // SAFETY: the box's place is valid and aligned for a store, holds nothing, and the store
        // stays in it.
        unsafe {
            KeptRecords::init_at(core::ptr::NonNull::from(&mut *place).cast(), bytes);
            place.assume_init()
        }
    }

    /// A Request of place `at` and link `link`, on the channel and at the priority given.
    fn from(at: usize, link: u16, reliable: bool, priority: Priority) -> Origin {
        Origin {
            at,
            link,
            reliable,
            priority,
        }
    }

    /// Always live.
    fn live(_: usize, _: u16) -> bool {
        true
    }

    impl KeptRecords {
        /// Keep a Request as a read does: in the room taken for it before it was read. Whether it
        /// is kept.
        fn keep(
            &self,
            from: Origin,
            key: &str,
            wire: &[u8],
            live: impl Fn(usize, u16) -> bool,
        ) -> bool {
            self.room_for(wire.len(), live)
                .is_some_and(|room| room.keep(from, LentOf::Request(key), wire))
        }

        /// Keep a record that is no Request, of the frame `sn` names, as a read does.
        fn keep_record(&self, from: Origin, sn: u64, wire: &[u8]) -> bool {
            self.room_for_record(wire.len(), live)
                .is_some_and(|room| room.keep(from, LentOf::Record(sn), wire))
        }

        /// The first of the line of the link `link` of place `at`, lent.
        fn first(&self, at: usize, link: u16) -> Option<LentOfLine<'_>> {
            self.lend((at, link), Next::First)
        }
    }

    impl<'s> LentOfLine<'s> {
        /// The key of the Request lent.
        fn key(&self) -> &'s str {
            match self.of {
                LentOf::Request(key) => key,
                LentOf::Record(sn) => panic!("a record of frame {sn} is no Request"),
            }
        }
    }

    /// Fill `kept` with Requests of link 1 at place `at` on the key "k", of `wire`, until there is
    /// no room for another: how many it took.
    fn filled(kept: &KeptRecords, at: usize, wire: &[u8]) -> usize {
        let mut took = 0;
        while kept.keep(from(at, 1, true, Priority::Data), "k", wire, live) {
            took += 1;
        }
        took
    }

    /// A session of datagram links alone keeps no Request: its store has no bytes, a read hands no
    /// other while its link owes, and there is room for no Request in it. The CONTROL is the store of a session of streams, which keeps the same Request. Turned red by a
    /// store that takes a Request with no place for it, or lets the read on.
    #[test]
    fn a_session_of_datagram_links_keeps_no_request_and_stops_its_read() {
        let streams = store();
        assert!(!streams.keeps_none() && streams.takes_another(live));
        assert!(
            streams.keep(from(1, 1, true, Priority::Data), "k", b"w", live),
            "CONTROL: kept"
        );
        let none = store_in(None);
        assert!(none.keeps_none());
        assert!(!none.takes_another(live), "the read stops");
        assert!(none.room_for(0, live).is_none());
        assert!(!none.any() && !none.holds_at(1, 1));
        assert!(none.first(1, 1).is_none());
    }

    /// Requests are lent in the order they came, each place's apart, with their key, bytes,
    /// channel and priority as kept; one lent is not lent twice; one let go of is not lent again.
    /// Turned red by a lend out of order, one of another place's Request, or a field read back
    /// other than it was kept.
    #[test]
    fn kept_requests_are_lent_in_their_order_each_place_apart() {
        let kept = store();
        assert!(!kept.any(), "CONTROL: none kept");
        assert!(kept.keep(from(1, 7, true, Priority::DataHigh), "a/1", b"one", live));
        assert!(kept.keep(from(2, 7, false, Priority::Data), "b/1", b"two", live));
        assert!(kept.keep(
            from(1, 7, false, Priority::Background),
            "a/2",
            b"three",
            live
        ));
        assert!(kept.holds_at(1, 7) && kept.holds_at(2, 7));
        assert!(!kept.holds_at(1, 8), "another link of the place holds none");
        let first = kept.first(1, 7).expect("the first of place 1");
        assert_eq!(
            (first.key(), first.wire, first.reliable, first.priority),
            ("a/1", &b"one"[..], true, Priority::DataHigh)
        );
        assert!(kept.first(1, 7).is_none(), "the first is lent already");
        drop(first);
        let second = kept.first(1, 7).expect("the next of place 1");
        assert_eq!(
            (second.key(), second.wire, second.reliable, second.priority),
            ("a/2", &b"three"[..], false, Priority::Background)
        );
        drop(second);
        assert!(!kept.holds_at(1, 7), "place 1 holds none");
        let other = kept.first(2, 7).expect("place 2's");
        assert_eq!((other.key(), other.wire), ("b/1", &b"two"[..]));
        drop(other);
        assert!(!kept.any(), "every one let go of");
    }

    /// A Request whose key lies in its own bytes is kept whatever the key's length, in as many bytes
    /// more than its own as a head and where the key starts take, and lent under that key; the CONTROL
    /// is the same key lying elsewhere, which takes its own bytes. Turned
    /// red by a key copied beside the Request it lies in (`starts_in`), or read back from elsewhere
    /// in it.
    #[test]
    fn a_key_that_lies_in_its_request_takes_no_bytes_of_its_own() {
        let kept = store();
        let wire = alloc::format!("head{}/tail", "k".repeat(KEY_MOST + 1));
        let key = wire
            .get(4..wire.len() - "tail".len())
            .expect("the key in the wire");
        let elsewhere = alloc::string::String::from(key);
        let from = from(1, 1, true, Priority::Data);
        let beside = store();
        assert!(beside.keep(from, &elsewhere, wire.as_bytes(), live));
        assert_eq!(
            beside.kept.lock().used,
            HEAD + key.len() + wire.len(),
            "CONTROL: a key of its own"
        );
        assert!(kept.keep(from, key, wire.as_bytes(), live));
        assert_eq!(kept.kept.lock().used, HEAD + WHERE + wire.len());
        let lent = kept.first(1, 1).expect("kept");
        assert_eq!((lent.key(), lent.wire), (key, wire.as_bytes()));
    }

    /// There is no room for a Request past the bytes left, and the bytes of those let go of are
    /// taken back for the next once none is lent, but not while one is. Turned red by a Request kept
    /// past the store, or bytes taken back under a lend.
    #[test]
    fn there_is_no_room_past_the_bytes_left_until_bytes_are_let_go_of() {
        let kept = store();
        let wire = [0x5a; 64];
        filled(&kept, 1, &wire);
        // As many as take the bytes of one on the longest key.
        for _ in 0..=(HEAD + KEY_MOST + wire.len()) / (HEAD + 1 + wire.len()) {
            drop(kept.first(1, 1).expect("one let go of"));
        }
        let held = kept.first(1, 1).expect("the next, lent");
        assert!(
            kept.room_for(wire.len(), live).is_none(),
            "nothing moves while one is lent"
        );
        drop(held);
        assert!(
            kept.keep(from(2, 1, true, Priority::Data), "k", &wire, live),
            "the bytes of those let go of are taken back"
        );
    }

    /// Two reads let on at once share the room: each Request read has its own, taken before it is
    /// read, and one there is no room for beside the other's is left, neither refused. The room is
    /// given back by a read that keeps nothing in it, and what is past the bytes a Request took by
    /// one that does. The CONTROL is that both reads are let on, the store empty. Turned red by a
    /// room said and not taken (`KeptRecords::room_for`), by one not given back
    /// (`Room`'s drop), or by one given back whole beside the Request kept in it.
    #[test]
    fn two_reads_let_on_at_once_never_take_the_same_room() {
        /// What the first read's room leaves, on the longest key.
        const BESIDE: usize = (KEPT_RECORD_BYTES - MESSAGE_MOST).saturating_sub(2 * HEAD_AND_KEY);
        let kept = store();
        let most = alloc::vec![0xa5; MESSAGE_MOST];
        assert!(
            kept.takes_another(live) && kept.takes_another(live),
            "CONTROL: both let on"
        );
        let first = kept.room_for(most.len(), live).expect("the first read's");
        assert!(
            kept.room_for(most.len(), live).is_none(),
            "the second leaves its Request"
        );
        let beside = kept
            .room_for(BESIDE, live)
            .expect("one that fits beside it is read");
        assert!(first.keep(
            from(1, 1, true, Priority::Data),
            LentOf::Request("a"),
            &most
        ));
        assert!(beside.keep(
            from(2, 1, true, Priority::Data),
            LentOf::Request("b"),
            &most[..BESIDE]
        ));
        for (at, len) in [(1, most.len()), (2, BESIDE)] {
            let lent = kept.first(at, 1).expect("kept whole");
            assert_eq!(lent.wire, &most[..len]);
        }
        assert!(!kept.any());
        for _ in 0..2 {
            assert!(
                kept.room_for(most.len(), live).is_some(),
                "the room of a read that keeps nothing is given back"
            );
        }
        let whole = KEPT_RECORD_BYTES - HEAD_AND_KEY;
        assert_eq!(
            kept.room_for(whole, live).is_some(),
            whole <= usize::from(u16::MAX),
            "nothing is left taken"
        );
    }

    /// A room put by stays taken until it is a room again, which keeps a Request as one never put by,
    /// or until it is given back. Turned red by a room given back as it is put by (`Room::left`), or
    /// by one put by that is never given back (`KeptRecords::give_back`).
    #[test]
    fn a_room_put_by_is_taken_until_it_is_given_back() {
        let kept = store();
        let taken = || kept.kept.lock().taken;
        let left = kept.room_for(5, live).expect("room").left();
        assert_eq!(taken(), HEAD_AND_KEY + 5, "taken still");
        assert!(kept.room_of(left).keep(
            from(1, 1, true, Priority::Data),
            LentOf::Request("k"),
            b"whole"
        ));
        assert_eq!(taken(), 0);
        assert_eq!(kept.first(1, 1).expect("kept").wire, b"whole");
        let left = kept.room_for(5, live).expect("room").left();
        kept.give_back(left);
        assert_eq!(taken(), 0, "given back");
    }

    /// A Request longer than the room taken for it is kept where the store has the bytes it is short of,
    /// past every room taken, and is not where it has not, its room given back. The CONTROL is one as
    /// long as it was taken for, on the longest key a room is taken for. Turned red by a Request written
    /// past its room into another's, or by one refused beside bytes nothing has.
    #[test]
    fn a_request_longer_than_its_room_takes_what_nothing_has_and_no_more() {
        let kept = store();
        let from = from(1, 1, true, Priority::Data);
        let free = || {
            let state = kept.kept.lock();
            kept.room() - state.used - state.taken
        };
        let mut others = alloc::vec::Vec::new();
        while let Some(wire) = free().checked_sub(4 * HEAD_AND_KEY) {
            others.push(kept.room_for(wire.min(MESSAGE_MOST), live).expect("room"));
        }
        let room = |wire| kept.room_for(wire, live).expect("room");
        let taken = kept.kept.lock().taken;
        let first = room(5);
        let key = "k".repeat(KEY_MOST + free() + 1);
        assert!(
            !first.keep(from, LentOf::Request(&key), &[0; 5]),
            "one byte is not there"
        );
        assert!(!kept.any());
        assert_eq!(kept.kept.lock().taken, taken, "its room is given back");
        assert!(
            room(5).keep(from, LentOf::Request(&key[1..]), &[0x5a; 5]),
            "what is left"
        );
        let lent = kept.first(1, 1).expect("kept");
        assert_eq!((lent.key(), lent.wire), (&key[1..], &[0x5a; 5][..]));
        drop(lent);
        drop(others);
        let key = "k".repeat(KEY_MOST);
        assert!(
            room(5).keep(from, LentOf::Request(&key), &[0; 5]),
            "CONTROL"
        );
    }

    /// A read may hand another Request while the Requests kept take a batch or less, and one that takes
    /// all that is past it with the longest key is kept then; past a batch it may not, until the bytes
    /// past it are let go of. Turned red by a store whose room past its batch holds no such Request, or
    /// by a read let on past a batch.
    #[test]
    fn a_read_hands_another_while_a_batch_or_less_is_kept_and_the_most_then_fits() {
        let kept = store();
        assert!(kept.takes_another(live), "CONTROL: none kept");
        let wire = [0x5a; 64];
        for _ in 0..BATCH / (HEAD + 1 + wire.len()) {
            assert!(kept.keep(from(1, 1, true, Priority::Data), "k", &wire, live));
        }
        assert!(kept.takes_another(live), "a batch or less kept");
        let key = "k".repeat(KEY_MOST);
        let most = alloc::vec![0xa5; REQUEST_MOST.saturating_sub(HEAD_AND_KEY)];
        assert!(
            kept.keep(from(2, 1, true, Priority::Data), &key, &most, live),
            "a Request that takes all past a batch is kept"
        );
        assert!(!kept.takes_another(live), "past a batch");
        drop(kept.first(2, 1).expect("the Request past the batch"));
        assert!(
            kept.takes_another(live),
            "the bytes past the batch let go of"
        );
    }

    /// A Request of a link its place holds no more is let go of undispatched: as the place's next link
    /// lends its first, and as the bytes are taken back. Turned red by a
    /// Request lent to a link that did not read it, or one that stays.
    #[test]
    fn a_request_of_a_link_gone_is_let_go_of() {
        let kept = store();
        assert!(kept.keep(from(1, 1, true, Priority::Data), "old", b"w", live));
        assert!(kept.keep(from(1, 2, true, Priority::Data), "new", b"w", live));
        let lent = kept.first(1, 2).expect("the new link's");
        assert_eq!(lent.key(), "new");
        assert!(!kept.holds_at(1, 1), "the old link's let go of");
        drop(lent);
        assert!(!kept.any());
        let wire = [0; 32];
        // Room for the longest key is asked of each, so several of them go with the gone link's.
        for _ in 0..=KEY_MOST / wire.len() {
            assert!(kept.keep(from(3, 1, true, Priority::Data), "k", &wire, live));
        }
        filled(&kept, 4, &wire);
        assert!(
            kept.holds_at(3, 1),
            "CONTROL: until the bytes are asked for"
        );
        assert!(
            kept.keep(
                from(4, 1, true, Priority::Data),
                "k",
                &wire,
                |place, _| place != 3
            ),
            "the gone link's bytes are taken back"
        );
        assert!(!kept.holds_at(3, 1));
    }

    /// A line keeps the records behind a Request in the order they came, each with its frame's number, its
    /// channel and its priority: handed first to last they go behind it, and where the line gives way the
    /// first of them goes past every Request before it, one put back staying the first. The CONTROL is
    /// another link's line, which none of it moves. Turned red by a record lent out of its order, by a
    /// Request lent as the line gives way (`Next::Past`), or by one put back that is gone.
    #[test]
    fn a_line_keeps_what_comes_behind_a_request_in_its_order() {
        let kept = store();
        let here = |priority| from(1, 7, true, priority);
        assert_eq!(kept.line((1, 7)), None, "none kept");
        assert!(kept.keep(here(Priority::Data), "a", b"asks", live));
        assert!(kept.keep_record(here(Priority::DataHigh), u64::MAX, b"one"));
        assert!(kept.keep_record(from(2, 7, false, Priority::Data), 3, b"another's"));
        assert!(kept.keep(here(Priority::Data), "b", b"asks", live));
        assert!(kept.keep_record(here(Priority::Data), 9, b"two"));
        let line = |begins, asks| {
            Some(Line {
                begins,
                holds: true,
                asks,
                wanted: false,
            })
        };
        assert_eq!(kept.line((1, 7)), line(false, true));
        assert_eq!(kept.line((2, 7)), line(true, false), "CONTROL");
        for _ in 0..2 {
            let past = kept.lend((1, 7), Next::Past).expect("past the first");
            assert_eq!(
                (past.of, past.wire),
                (LentOf::Record(u64::MAX), &b"one"[..])
            );
            assert_eq!((past.reliable, past.priority), (true, Priority::DataHigh));
            assert!(kept.lend((1, 7), Next::Past).is_none(), "lent already");
            past.put_back();
        }
        assert_eq!(kept.kept.lock().lent, 0);
        drop(kept.lend((1, 7), Next::Past).expect("past the first"));
        assert_eq!((kept.pass(), kept.pass()), (1, 2), "each counted");
        assert_eq!(kept.first(1, 7).expect("the first").key(), "a");
        assert_eq!(kept.first(1, 7).expect("the next").key(), "b");
        assert_eq!(kept.line((1, 7)), line(true, false));
        assert_eq!(kept.first(1, 7).expect("the last").of, LentOf::Record(9));
        assert!(!kept.holds_at(1, 7) && kept.holds_at(2, 7));
    }

    /// What comes behind the Requests takes no more than the store has past a batch, and none of that
    /// batch, whatever it holds: a read goes on, and a link's input finds as much room, as where none is
    /// kept. Turned red by its bytes counted towards the batch, which would stop the read at them
    /// (`Kept::counted`), or by a line that takes the batch as well.
    #[test]
    fn what_comes_behind_the_requests_takes_none_of_the_batch() {
        let kept = store();
        let here = from(1, 1, true, Priority::Data);
        assert!(kept.keep(here, "k", b"asks", live));
        let used = kept.kept.lock().used;
        let wire = [0x5a; 64];
        while kept.keep_record(here, 1, &wire) {}
        let len = HEAD + SN + wire.len();
        let took = kept.kept.lock().used - used;
        assert_eq!(took, REQUEST_MOST / len * len, "all that is theirs");
        assert_eq!(kept.kept.lock().records, took);
        assert!(kept.takes_another(live), "the read goes on");
        #[cfg(wz_reads_on)]
        {
            let mut lent = 0;
            let read = kept.keep_input(
                (2, 1),
                1,
                false,
                &live,
                wz_runtime_coop::session_drive::OnRoom::new(&mut |room| {
                    lent = room.len();
                    0
                }),
            );
            assert_eq!((read, lent), (Some(0), BATCH - used - HEAD));
        }
        while let Some(record) = kept.lend((1, 1), Next::Past) {
            drop(record);
        }
        assert!(kept.takes_another(live));
        assert!(kept.keep_record(here, 2, &wire), "and theirs again");
        drop(kept.first(1, 1).expect("the Request"));
        drop(kept.first(1, 1).expect("the record"));
        let state = kept.kept.lock();
        assert_eq!((state.used, state.records), (0, 0));
    }

    /// Where a Request finds no room, the records that are no Request of every link give way to it, and no
    /// other is kept until none of them is left: the Request fits then. The CONTROL is a store that holds
    /// Requests alone, or a gone link's records, which have none to give. Turned red by a record kept in the
    /// room a Request waits for (`KeptRecords::want`), or by a wish that outlives what it is for.
    #[test]
    fn the_records_behind_give_way_to_a_request_with_no_room() {
        let kept = store();
        let here = from(1, 1, true, Priority::Data);
        assert!(kept.keep(here, "k", b"asks", live));
        assert!(!kept.want(&live), "CONTROL: Requests alone");
        let most = REQUEST_MOST - HEAD - SN;
        assert!(kept.keep_record(here, 1, &alloc::vec![0x5a; most.min(MESSAGE_MOST)]));
        assert!(!kept.want(&|place, _| place != 1), "CONTROL: a gone link's");
        let asks = BATCH.max(REQUEST_MOST - HEAD_AND_KEY);
        assert!(kept.room_for(asks, live).is_none());
        let wanted = || kept.line((1, 1)).expect("a line").wanted;
        assert!(!wanted(), "CONTROL");
        assert!(kept.want(&live) && wanted());
        assert!(kept.take_left() && !kept.take_left(), "told once");
        assert!(!kept.keep_record(here, 2, b"behind"), "none is kept now");
        drop(kept.lend((1, 1), Next::Past).expect("it gives way"));
        assert!(
            kept.room_for(asks, live).is_some(),
            "what they had is its own"
        );
        assert!(
            kept.keep_record(here, 3, b"behind"),
            "and one is kept again"
        );
        assert!(!wanted());
    }
}

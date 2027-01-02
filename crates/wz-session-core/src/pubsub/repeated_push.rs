// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A Push a link's reader was handed, kept to be known again by its bytes: the Pushes of one
//! publisher on one link begin with the same ones up to the header of their Put or their Del, so one
//! that begins with those another began with is that one's sample, with what its own body says
//! (`docs/design/one-message-paths.md`, R1). Those bytes say the Push's key as its peer names it, its
//! QoS and every extension it carries; what they do not say, and whoever keeps one answers for, is
//! what the peer names by an id, which its declarations alone change, and who hears the key.
//!
//! The key is the one of them a peer changes from a Push to the next: one that says all the others
//! the same is the Push kept on another key ([`RepeatedPush::renamed_by`]), and takes its place once
//! whoever keeps it told what the key is ([`RepeatedPush::rename`]). So a Push is kept from its bytes
//! alone, before its key is told ([`RepeatedPush::learn`]).
//!
//! Whether it is a Put or a Del, its time, its encoding, its source, its attachment and its payload
//! are each record's own to say, so a publisher that changes any of them is known all the same, and
//! nothing of a body is kept. Two of them seldom change among the records of one frame: the body's
//! header, and an encoding right behind it, where no time comes between. A record is compared with
//! the one before it up to there in one go, and where the two differ it is read as the first of a frame
//! is, from the Push kept.
//!
//! What is read here is what the walk of a whole Push reads and judges, and a record the walk may
//! refuse is left to it. One thing it asks is not asked here: whether a sample's source is the
//! session itself, whose own samples are handed to no one where its reads are told who it is. An
//! engine that keeps Pushes tells them none.

use sce_forge_runtime::codec::SceCursor;
use wz_codecs::encoding::EncodingView;
use wz_codecs::ext_entry::ExtEntryView;
use wz_codecs::timestamp::TimestampView;
use wz_codecs::wire_const::{FLAG_Z_PUT_E, FLAG_Z_PUT_T, FLAG_Z_PUT_Z};

use crate::ext_header::{body_eid, network_eid, EXT_FLAG_Z};
use crate::link::UnitFrame;
use crate::qos::Priority;
use crate::reliability::Reliability;
use crate::sample::{extract_qos_in, QosLevel, SourceRef};
use crate::sample_kind::SampleKind;
use crate::sink::SampleRef;
use crate::wire_id::ExprId;
use crate::wireexpr_resolve::ViewedParts;

/// The most bytes kept of a Push where nothing lies beside it: those up to its body's header, and its key
/// where those do not hold it. A Push that says more of itself is read each time.
pub const KEPT_BYTES: usize = 88;

/// Where the key lies in the bytes of a Push that names it whole: behind its header, the id that
/// says there is no other part of it, and its length, one byte each.
const KEY_AT: u8 = 3;

/// The flags of a Push's header that say how its key is named: that a text follows its id, and that the
/// id is one its sender declared.
const TEXT: u8 = 0x20;
const SENDERS: u8 = 0x40;

/// The header with no flag of the two bodies a Push carries, its message's id: a Put's and a Del's.
const PUT: u8 = 0x01;
const DEL: u8 = 0x02;

/// The flag of a body's header that says its time follows, and the one that says its extensions
/// do: a Del's are a Put's, and it has no flag for an encoding.
const TIME: u8 = FLAG_Z_PUT_T;
const CHAIN: u8 = FLAG_Z_PUT_Z;

/// A Push one link's frame carried, kept to be known again by its bytes: those up to its body's
/// header, and what they say of its sample. Its key is told apart, and again wherever what the peer
/// names by it may have changed ([`Self::unname`]).
///
/// It keeps a Push of no more than `ROOM` bytes, and lends whoever holds it the last `BESIDE` of them for as
/// long as the Push kept leaves them ([`Self::beside`]): most say a few, and one that says more is kept as
/// well, with nothing beside it.
///
/// Laid out as declared (`repr(C)`), what tells the kept bytes from the next ones last (`peer_row`, "Lines").
#[repr(C)]
pub struct RepeatedPush<const ROOM: usize = KEPT_BYTES, const BESIDE: usize = 0> {
    /// The key and the front, one room for both: the front behind the key, or, of a Push that names
    /// its key whole, the front alone, the key among it. Behind them, what is kept beside the Push.
    room: [u8; ROOM],
    /// Where the front lies, the bytes up to the body's header, and how many they are: none of them
    /// where nothing is kept. Nothing of the Push lies past the front's end.
    front_at: u8,
    front_len: u8,
    /// How many bytes at the front's end lie behind the key's naming, the extensions
    /// ([`Self::behind_len`]), and in the bit no length reaches the holder's mark ([`Self::mark`]).
    behind: u8,
    /// How long the key is: whole characters of one `str`, as it was told, and none until it is.
    key_len: u8,
    /// The channel and the priority of the frame, which its sample says of it.
    reliable: bool,
    priority: Priority,
    /// The QoS among its extensions, all they say of a sample.
    qos: Option<QosLevel>,
}

impl<const ROOM: usize, const BESIDE: usize> Default for RepeatedPush<ROOM, BESIDE> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const ROOM: usize, const BESIDE: usize> RepeatedPush<ROOM, BESIDE> {
    /// The most bytes a Push says with `BESIDE` kept beside it.
    const SHORT: usize = {
        assert!(BESIDE <= ROOM && ROOM < Self::MARK as usize);
        ROOM.saturating_sub(BESIDE)
    };

    /// The bit of `behind` past every length the room holds.
    const MARK: u8 = 0x80;

    /// Whether the holder marked what it keeps beside the Push ([`Self::mark`]).
    #[inline(always)]
    pub const fn marked(&self) -> bool {
        self.behind & Self::MARK != 0
    }

    /// Keep one word of the holder's own, which says nothing of the Push and stands whichever is kept.
    /// A build whose samples name no sender has none to keep, and keeps none.
    #[inline(always)]
    pub fn mark(&mut self, marked: bool) {
        if cfg!(feature = "sample-link-peer") {
            self.behind = self.behind_len() | if marked { Self::MARK } else { 0 };
        }
    }

    /// How many bytes at the front's end lie behind the key's naming.
    #[inline(always)]
    const fn behind_len(&self) -> u8 {
        if cfg!(feature = "sample-link-peer") {
            self.behind & !Self::MARK
        } else {
            self.behind
        }
    }

    /// Nothing kept, and nothing but zeros beside it.
    #[inline(always)]
    pub const fn new() -> Self {
        Self {
            room: [0; ROOM],
            front_at: 0,
            front_len: 0,
            behind: 0,
            key_len: 0,
            reliable: false,
            priority: Priority::DEFAULT,
            qos: None,
        }
    }

    /// The key of the Push kept is not told any more: what the peer names by it may have changed.
    #[inline(always)]
    pub fn unname(&mut self) {
        self.key_len = 0;
    }

    /// Whether a Push is kept, its key told or not.
    #[inline(always)]
    pub fn holds(&self) -> bool {
        self.front_len != 0
    }

    /// Whether the Push kept leaves the room's last `BESIDE` bytes.
    #[inline(always)]
    fn is_short(&self) -> bool {
        // No sum past a byte: the two lie in the room.
        BESIDE == 0 || usize::from(self.front_at.wrapping_add(self.front_len)) <= Self::SHORT
    }

    /// What is kept beside the Push, for whoever wrote it there ([`Self::beside_mut`]): zeros since a Push
    /// last lay there, and none while the one kept does.
    #[inline(always)]
    pub fn beside(&self) -> Option<&[u8; BESIDE]> {
        self.room.last_chunk().filter(|_| self.is_short())
    }

    /// [`Self::beside`], to write.
    #[inline(always)]
    pub fn beside_mut(&mut self) -> Option<&mut [u8; BESIDE]> {
        let is_short = self.is_short();
        self.room.last_chunk_mut().filter(|_| is_short)
    }

    /// The `len` bytes of the room from `at` on.
    #[inline(always)]
    fn bytes_at(&self, at: u8, len: u8) -> &[u8] {
        let at = usize::from(at);
        self.room
            .get(at..at.saturating_add(usize::from(len)))
            .unwrap_or_default()
    }

    /// The key of the Push kept, as it was told.
    #[inline(always)]
    fn key(&self) -> &str {
        let at = if self.front_at == 0 { KEY_AT } else { 0 };
        // SAFETY: the bytes named are those of the one `str` [`Self::rename`] wrote to the room's
        // start, which the front lies behind, or bytes of a front that lies there itself, which it
        // compared with all of them and found the same; or none, where no key is told.
        unsafe { core::str::from_utf8_unchecked(self.bytes_at(at, self.key_len)) }
    }

    /// Keep the Push `wire`, whole and read off a frame of `reliable` and `priority`, in the place of the
    /// one kept, its key not told: whether it is kept. The one kept stands, its key with it, where this
    /// is that one on some key, and where this may not be kept. Only a Push whose key its peer names is
    /// kept, one on an id of our own space being read against our own declarations, that is read here
    /// as a repeat of itself and begins with no more bytes than are kept.
    // Out of line: its caller is the walk of a frame's records, whose frame lies under every callback a
    // record reaches.
    #[inline(never)]
    pub fn learn(&mut self, wire: &[u8], reliable: bool, priority: Priority) -> bool {
        if self.renamed_by(wire, reliable, priority).is_some() {
            return true;
        }
        let Some((front, behind_len, qos)) = front_of(wire) else {
            return false;
        };
        let mut sample = SampleRef::new("", &[], SampleKind::Put, Reliability::BestEffort);
        let repeats_itself = u8::try_from(front.len())
            .ok()
            .and_then(|len| FrameRepeat::of(len, wire, UnitFrame::default(), &mut sample))
            .and_then(|frame| frame.behind(wire, &mut sample))
            .is_some_and(<[u8]>::is_empty);
        if !repeats_itself || !self.rename("", front) {
            return false;
        }
        self.behind = behind_len | self.behind & Self::MARK;
        (self.reliable, self.priority, self.qos) = (reliable, priority, qos);
        true
    }

    /// The key the record at the front of `rest` names, on a frame of `reliable` and `priority`, and its
    /// bytes up to its body's header, where it says what the Push kept says but the key: its header, but
    /// for how the key is named, its extensions, and its frame. The Push kept is that Push once it is
    /// told what the key is ([`Self::rename`]).
    #[inline]
    pub fn renamed_by<'f>(
        &self,
        rest: &'f [u8],
        reliable: bool,
        priority: Priority,
    ) -> Option<(ViewedParts<'f>, &'f [u8])> {
        const NAMING: u8 = TEXT | SENDERS;
        let (&header, _) = rest.split_first()?;
        let (&kept, _) = self.bytes_at(self.front_at, self.front_len).split_first()?;
        if header & !NAMING != kept & !NAMING
            || self.reliable != reliable
            || self.priority != priority
        {
            return None;
        }
        let (key, behind) = naming_at(rest)?;
        let extensions = self
            .front_at
            .wrapping_add(self.front_len)
            .wrapping_sub(self.behind_len());
        if !peer_names(&key) {
            return None;
        }
        // A Push of no extension has nothing to compare: the header has said so of both.
        let behind_len = self.behind_len();
        if behind_len != 0 && !behind.starts_with(self.bytes_at(extensions, behind_len)) {
            return None;
        }
        let named = rest.len().checked_sub(behind.len())?;
        let front = rest.get(..named.checked_add(usize::from(behind_len))?)?;
        Some((key, front))
    }

    /// The Push kept is on `key` from here, and begins with `front` ([`Self::renamed_by`]): whether the
    /// room holds them, the one kept staying as it is where it does not.
    #[inline]
    pub fn rename(&mut self, key: &str, front: &[u8]) -> bool {
        // The front lies behind the key, so that the key is read from the room's start, or alone where it
        // holds the key.
        let was_short = self.is_short();
        let holds_key = front
            .get(usize::from(KEY_AT)..)
            .is_some_and(|behind| behind.starts_with(key.as_bytes()));
        let beside = if holds_key { "" } else { key };
        let Some((named, behind)) = self.room.split_at_mut_checked(beside.len()) else {
            return false;
        };
        let Some(fronts) = behind.get_mut(..front.len()) else {
            return false;
        };
        named.copy_from_slice(beside.as_bytes());
        fronts.copy_from_slice(front);
        // None is cut: each is of no more bytes than the room.
        self.front_at = beside.len() as u8;
        self.front_len = front.len() as u8;
        self.key_len = key.len() as u8;
        // Bytes of a longer Push are nobody's word beside this one.
        if !was_short {
            if let Some(beside) = self.beside_mut() {
                beside.fill(0);
            }
        }
        true
    }

    /// Whether the record at the front of `rest`, on a frame of `reliable` and `priority`, repeats the
    /// Push kept, whatever its body says, on the key told of it.
    #[inline(always)]
    pub fn repeated_by(&self, rest: &[u8], reliable: bool, priority: Priority) -> bool {
        self.key_len != 0
            && self.reliable == reliable
            && self.priority == priority
            && rest.starts_with(self.bytes_at(self.front_at, self.front_len))
    }

    /// The sample of the Push kept, which says nothing yet of what each that repeats it says of its
    /// own ([`Self::reads`]).
    #[inline(always)]
    pub fn sample(&self) -> SampleRef<'_> {
        let reliability = Reliability::from_reliable_bool(self.reliable);
        let mut sample = SampleRef::new(self.key(), &[], SampleKind::Put, reliability);
        sample.qos = self.qos;
        // A message read off a link was routed to this node.
        #[cfg(feature = "pubsub-ts-stack")]
        {
            sample.routed = true;
        }
        sample
    }

    /// What the records at the front of `rest` are read by, the first of them and those behind it
    /// ([`FrameRepeat::next`]), where the first [repeats](Self::repeated_by) the Push kept: what each says
    /// alike is written to `sample`, the Push's ([`Self::sample`]). `None` where no repeat is read after
    /// the first's header, `sample` then saying nothing to go by.
    #[inline(always)]
    pub fn reads<'s, 'f: 's>(
        &self,
        rest: &'f [u8],
        frame: UnitFrame<'f>,
        sample: &mut SampleRef<'s>,
    ) -> Option<FrameRepeat<'f>> {
        FrameRepeat::of(self.front_len, rest, frame, sample)
    }
}

/// The first record of a frame that repeats a Push kept, as it and those behind it are read by
/// ([`RepeatedPush::reads`]).
#[derive(Clone, Copy)]
pub struct FrameRepeat<'f> {
    /// The front, the body's header and an encoding behind it, as that record says them.
    known: &'f [u8],
    /// The body's header, less the flag of an encoding among them: what is to be read behind them.
    header: u8,
    /// The frame the records lie in, where a sample's payload is named as a range of it.
    frame: UnitFrame<'f>,
}

impl<'f> FrameRepeat<'f> {
    /// The record at the front of `rest`, which begins with a front of `front_len` bytes: its kind and
    /// an encoding right behind its header are written to `sample`. `None` where no repeat is read
    /// after its header, or where it is cut.
    #[inline(always)]
    fn of<'s>(
        front_len: u8,
        rest: &'f [u8],
        frame: UnitFrame<'f>,
        sample: &mut SampleRef<'s>,
    ) -> Option<Self>
    where
        'f: 's,
    {
        let (&header, after) = rest.get(usize::from(front_len)..)?.split_first()?;
        let mut left = header;
        let mut behind = after;
        if header != PUT {
            if !is_repeated(header) {
                return None;
            }
            if header & DEL != 0 {
                sample.kind = SampleKind::Del;
            }
            if header & (TIME | FLAG_Z_PUT_E) == FLAG_Z_PUT_E {
                behind = read_encoding(after, sample)?;
                left &= !FLAG_Z_PUT_E;
            }
        }
        Some(Self {
            known: rest.get(..rest.len().checked_sub(behind.len())?)?,
            header: left,
            frame,
        })
    }

    /// Write what the record at the front of `rest`, one that begins with the bytes known, says behind
    /// them to `sample`: the bytes of `rest` after the record, and `None` where what follows them is no
    /// whole read of it. Every record of one header writes the same parts of the sample, so one written
    /// over another's leaves nothing of it.
    #[inline(always)]
    fn behind<'s, 'r: 's>(&self, rest: &'r [u8], sample: &mut SampleRef<'s>) -> Option<&'r [u8]> {
        let after = rest.get(self.known.len()..)?;
        if self.header == PUT {
            let (payload, behind) = payload_at(after)?;
            sample.payload = payload;
            return Some(behind);
        }
        read_body(self.header, after, sample)
    }

    /// Whether the records known by this one may carry what names a publication, a time or a source
    /// (`crate::message_name::MessageName`): they carry neither where their body's header says that no
    /// time and no extension follows.
    pub fn may_be_named(&self) -> bool {
        self.header & (TIME | CHAIN) != 0
    }

    /// Write what the record at the front of `rest` says of its own to `sample`, which says what the first
    /// one's bytes do or what the record before it was handed as, where it begins as the first did up to
    /// its body's header and an encoding behind it: the bytes of `rest` after it. One that repeats the Push
    /// kept under another header is read by [`RepeatedPush::reads`] again, to a sample that says nothing of
    /// the one before.
    #[inline(always)]
    pub fn next<'s>(&self, rest: &'f [u8], sample: &mut SampleRef<'s>) -> Option<&'f [u8]>
    where
        'f: 's,
    {
        if !rest.starts_with(self.known) {
            core::hint::cold_path();
            return None;
        }
        let behind = self.behind(rest, sample)?;
        sample.lie_in(self.frame);
        Some(behind)
    }
}

/// The number at the front of `after`, and how many bytes it is written in. One of one byte or of two,
/// below 16,384, is read here, and a longer one by the reader of any.
#[inline(always)]
fn number_at(after: &[u8]) -> Option<(usize, usize)> {
    match *after {
        [short, ..] if short < 0x80 => Some((usize::from(short), 1)),
        [low, high, ..] if high < 0x80 => {
            Some((usize::from(low & 0x7F) | (usize::from(high) << 7), 2))
        }
        _ => {
            core::hint::cold_path();
            let (number, width) = crate::vle::read_vle_u64(after)?;
            Some((usize::try_from(number).ok()?, width))
        }
    }
}

/// The bytes whose length is at the front of `after`, and the bytes after them.
#[inline(always)]
fn payload_at(after: &[u8]) -> Option<(&[u8], &[u8])> {
    let (len, width) = number_at(after)?;
    after.get(width..)?.split_at_checked(len)
}

/// How the Push at the front of `wire` names its key, and the bytes behind that. `None` where it is cut
/// or no reader takes it.
#[inline(always)]
fn naming_at(wire: &[u8]) -> Option<(ViewedParts<'_>, &[u8])> {
    let (&header, after) = wire.split_first()?;
    let (id, width) = number_at(after)?;
    let mut behind = after.get(width..)?;
    let mut suffix = None;
    if header & TEXT != 0 {
        let text;
        (text, behind) = payload_at(behind)?;
        suffix = Some(core::str::from_utf8(text).ok()?);
    }
    let key = ViewedParts {
        id: ExprId::try_from(id).ok()?,
        suffix,
        senders: header & SENDERS != 0,
    };
    Some((key, behind))
}

/// Whether a link's peer alone says what `key` names: one on an id of our own space is read against our
/// own declarations.
#[inline(always)]
fn peer_names(key: &ViewedParts<'_>) -> bool {
    key.senders || key.id == 0
}

/// Whether a repeat is read after a body's header `header`: a Put's, or a Del's, which has no flag
/// for an encoding.
fn is_repeated(header: u8) -> bool {
    match header & !(TIME | CHAIN | FLAG_Z_PUT_E) {
        PUT => true,
        DEL => header & FLAG_Z_PUT_E == 0,
        _ => false,
    }
}

/// Write what follows the body's header `header`, one [`is_repeated`] answers for, to `sample`, in
/// the order of the wire: its time and its encoding ([`read_stamps`]), its source, its attachment and
/// its payload. The bytes after them, or `None` where the body's extensions are not at most one source
/// ([`source_at`]), then at most one attachment, whose bytes no reader refuses
/// (`ext_admit::BodyRule`), and where a part is cut or refused: the walk then reads the record and
/// refuses what it refuses, and `sample`, which may say a part by then, is no one's. A part the build
/// hands no sample is read past.
fn read_body<'s, 'f: 's>(
    header: u8,
    after: &'f [u8],
    sample: &mut SampleRef<'s>,
) -> Option<&'f [u8]> {
    let mut behind = read_stamps(header, after, sample)?;
    let puts = header & DEL == 0;
    if header & CHAIN != 0 {
        let (mut entry, mut body) = behind.split_first()?;
        let mut source = None;
        let mut attachment = None;
        let mut more = true;
        if *entry & !EXT_FLAG_Z == body_eid::SOURCE_INFO {
            let said;
            (said, behind) = payload_at(body)?;
            source = Some(source_at(said)?);
            more = *entry & EXT_FLAG_Z != 0;
            if more {
                (entry, body) = behind.split_first()?;
            }
        }
        if more {
            // The header of the attachment says that no extension follows it.
            let of_kind = if puts {
                body_eid::PUT_ATTACHMENT
            } else {
                body_eid::DEL_ATTACHMENT
            };
            if *entry != of_kind {
                return None;
            }
            let said;
            (said, behind) = payload_at(body)?;
            attachment = Some(said);
        }
        if cfg!(feature = "pubsub-source-info") {
            sample.source_info = source;
        }
        if cfg!(feature = "pubsub-attachment") {
            sample.attachment = attachment;
        }
    }
    if puts {
        (sample.payload, behind) = payload_at(behind)?;
    }
    Some(behind)
}

/// The source the source info `said` says. `None` where the walk may refuse it: one of bytes behind
/// its number, and one whose zid ends in a zero, as one of zeros alone does, which is no zid; nor is
/// any other written so, a zid's zeros at its end being left out.
#[inline(always)]
fn source_at(said: &[u8]) -> Option<SourceRef<'_>> {
    let (source, behind) = SourceRef::read(said)?;
    (behind.is_empty() && source.zid().last().is_some_and(|last| *last != 0)).then_some(source)
}

/// Write the time and the encoding the body's header `header` says follow it to `sample`, the time read
/// by the reader the read of a whole body reads it by: the bytes after them.
#[inline(always)]
fn read_stamps<'s, 'f: 's>(
    header: u8,
    after: &'f [u8],
    sample: &mut SampleRef<'s>,
) -> Option<&'f [u8]> {
    let mut behind = after;
    if header & TIME != 0 {
        let mut cursor = SceCursor::new(after);
        let said: TimestampView<'_> = cursor.read_frame(TimestampView::read).ok()?;
        if cfg!(feature = "pubsub-timestamp") {
            sample.timestamp = Some(time_of(&said));
        }
        behind = after.get(after.len().checked_sub(cursor.remaining())?..)?;
    }
    if header & FLAG_Z_PUT_E != 0 {
        behind = read_encoding(behind, sample)?;
    }
    Some(behind)
}

/// Write the encoding at the front of `after` to `sample`: the bytes after it. One whose packed id lies
/// in one byte or two, and whose schema's length in one, is read here, and any other by the reader
/// the read of a whole body reads it by.
#[inline]
fn read_encoding<'s, 'f: 's>(after: &'f [u8], sample: &mut SampleRef<'s>) -> Option<&'f [u8]> {
    let (packed_id, behind) = match after {
        [short, behind @ ..] if *short < 0x80 => (u32::from(*short), behind),
        [low, high, behind @ ..] if *high < 0x80 => {
            (u32::from(low & 0x7F) | (u32::from(*high) << 7), behind)
        }
        _ => return read_any_encoding(after, sample),
    };
    let mut said = (packed_id, None);
    let mut left = behind;
    if packed_id & 1 != 0 {
        let (len, behind) = behind.split_first()?;
        if *len >= 0x80 {
            return read_any_encoding(after, sample);
        }
        let (schema, behind) = behind.split_at_checked(usize::from(*len))?;
        said.1 = Some(schema);
        left = behind;
    }
    if cfg!(feature = "pubsub-encoding") {
        sample.encoding = Some(said);
    }
    Some(left)
}

/// [`read_encoding`] of any encoding.
#[cold]
#[inline(never)]
fn read_any_encoding<'s, 'f: 's>(after: &'f [u8], sample: &mut SampleRef<'s>) -> Option<&'f [u8]> {
    let mut cursor = SceCursor::new(after);
    let said: EncodingView<'_> = cursor.read_frame(EncodingView::read).ok()?;
    if cfg!(feature = "pubsub-encoding") {
        sample.encoding = Some(encoding_of(&said));
    }
    after.get(after.len().checked_sub(cursor.remaining())?..)
}

/// The time `said` says, and the id of the clock that gave it, as a sample hands them.
fn time_of<'f>(said: &TimestampView<'f>) -> (u64, &'f [u8]) {
    (said.time, said.zid.into_inner().as_slice())
}

/// The packed id of the encoding `said` and its schema, as a sample hands them.
fn encoding_of<'f>(said: &EncodingView<'f>) -> (u32, Option<&'f [u8]>) {
    let schema = said.schema.as_option();
    (
        said.packed_id,
        schema.map(|schema| schema.into_inner().as_slice()),
    )
}

/// The bytes of the Push `wire` up to its body's header, its own header, the key it names and its
/// extensions, how many of them the extensions are, and the QoS among those. `None` where its key is
/// not its peer's to name, and where it carries a timestamp stack, which the delivering node adds to.
fn front_of(wire: &[u8]) -> Option<(&[u8], u8, Option<QosLevel>)> {
    let (key, behind) = naming_at(wire)?;
    if !peer_names(&key) {
        return None;
    }
    let mut body = behind.len();
    let (mut qos, mut stacked) = (None, false);
    if wire.first()? & EXT_FLAG_Z != 0 {
        let mut cursor = SceCursor::new(behind);
        cursor
            .read_frame(|reader| loop {
                let entry = ExtEntryView::read(reader);
                match entry.header & !EXT_FLAG_Z {
                    network_eid::QOS if cfg!(feature = "pubsub-qos") => {
                        qos = extract_qos_in([&entry]);
                    }
                    network_eid::TS_STACK => stacked = true,
                    _ => {}
                }
                // A failed read answers zeros, so the walk of a cut chain ends.
                if entry.header & EXT_FLAG_Z == 0 {
                    break;
                }
            })
            .ok()?;
        body = cursor.remaining();
    }
    let front = wire.get(..wire.len().checked_sub(body)?)?;
    let extensions = u8::try_from(behind.len().checked_sub(body)?).ok()?;
    (!stacked).then_some((front, extensions, qos))
}

// A Push is read back as a record only where a build reads Pushes (`RecordView::Push`).
#[cfg(all(
    test,
    feature = "alloc",
    feature = "pubsub-put",
    feature = "codec-push",
    feature = "rx-push"
))]
mod tests {
    use super::*;
    use crate::ext_view::ExtEntryBytes;
    use crate::network_message::PushRead;
    use crate::reliability::Reliability;
    use crate::sample::{kept_source_info, SourceRef};
    use alloc::vec::Vec;
    use wz_codecs::vle::zint_len;

    /// A Push kept with nothing beside it.
    type RepeatedPush = super::RepeatedPush;

    /// The bytes of a Put of `payload` on the peer's id 5.
    fn put(payload: &[u8]) -> Vec<u8> {
        crate::push_build::build_push_aliased(5, None, payload)
            .expect("builds")
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec()
    }

    /// `wire` as its reader reads it.
    fn read(wire: &[u8]) -> PushRead<'_> {
        let mut read = PushRead::default();
        let PushRead { view, .. } = &mut read;
        crate::network_message::push_read::read_push(
            crate::ext_admit::ChainRules::BUILD,
            &mut sce_forge_runtime::codec::SceCursor::new(wire),
            view,
        )
        .expect("the reader reads it");
        read
    }

    /// Keep the Push `wire`, its key told to be `key`.
    fn keep(kept: &mut RepeatedPush, wire: &[u8], key: &str) -> bool {
        if !kept.learn(wire, true, Priority::DataHigh) {
            return false;
        }
        let (_, front) = kept
            .renamed_by(wire, true, Priority::DataHigh)
            .expect("the Push kept");
        kept.rename(key, front)
    }

    /// A frame's channel and priority, on which the Push kept may be repeated.
    #[derive(Clone, Copy)]
    struct OnFrame(bool, Priority);

    impl RepeatedPush {
        /// A frame of `reliable` and `priority`, where the Push kept may be repeated on it.
        fn on_frame(&self, reliable: bool, priority: Priority) -> Option<OnFrame> {
            let front = self.bytes_at(self.front_at, self.front_len);
            self.repeated_by(front, reliable, priority)
                .then_some(OnFrame(reliable, priority))
        }
    }

    /// The first of the records at the front of `rest` read to `sample`: what it and those behind it are read
    /// by, and the bytes after it.
    fn first_of<'s, 'f: 's>(
        kept: &'s RepeatedPush,
        rest: &'f [u8],
        frame: UnitFrame<'f>,
        sample: &mut SampleRef<'s>,
    ) -> Option<(FrameRepeat<'f>, &'f [u8])> {
        let read = kept.reads(rest, frame, sample)?;
        let behind = read.next(rest, sample)?;
        Some((read, behind))
    }

    /// The sample of the record at the front of `rest` where it repeats the Push `kept` keeps on
    /// `frame`, and the bytes after the record.
    fn next_of<'s, 'f: 's>(
        kept: &'s RepeatedPush,
        frame: OnFrame,
        rest: &'f [u8],
    ) -> Option<(SampleRef<'s>, &'f [u8])> {
        if !kept.repeated_by(rest, frame.0, frame.1) {
            return None;
        }
        let mut sample = kept.sample();
        let (_, behind) = first_of(kept, rest, UnitFrame::default(), &mut sample)?;
        Some((sample, behind))
    }

    /// Write what the record at the front of `rest` says to `sample`, as a run hands the records of a
    /// frame: by the record `last` before it, and from the Push kept again where it repeats that under
    /// another header. Whether it was read again, and the bytes after it.
    fn read_on<'s, 'f: 's>(
        kept: &'s RepeatedPush,
        last: &mut FrameRepeat<'f>,
        rest: &'f [u8],
        frame: UnitFrame<'f>,
        sample: &mut SampleRef<'s>,
    ) -> Option<(bool, &'f [u8])> {
        if let Some(after) = last.next(rest, sample) {
            return Some((false, after));
        }
        if !kept.repeated_by(rest, kept.reliable, kept.priority) {
            return None;
        }
        *sample = kept.sample();
        let after;
        (*last, after) = first_of(kept, rest, frame, sample)?;
        Some((true, after))
    }

    /// The payload of the record at the front of `rest` where it repeats the Push `kept` keeps, on
    /// a frame of `reliable` and `priority`, and how many bytes the record lies in.
    fn read_at<'s, 'f: 's>(
        kept: &'s RepeatedPush,
        rest: &'f [u8],
        reliable: bool,
        priority: Priority,
    ) -> Option<(&'s [u8], usize)> {
        let frame = kept.on_frame(reliable, priority)?;
        let (sample, after) = next_of(kept, frame, rest)?;
        Some((sample.payload, rest.len() - after.len()))
    }

    fn plain<'r>(payload: &'r [u8]) -> SampleRef<'r> {
        SampleRef::new("demo/a", payload, SampleKind::Put, Reliability::Reliable)
    }

    /// The Puts that begin with the bytes one kept began with are read off them, whatever their
    /// payload and its length's width, and end where their own payload does; another key's, another
    /// frame's channel or priority, a cut one and one after the reader forgot are not. Red on a
    /// read that compares less than the bytes before the length, or that takes the kept
    /// payload's length for the record's.
    #[test]
    fn a_put_kept_is_known_again_by_its_bytes_whatever_its_payload() {
        let first = put(b"one");
        let mut kept = RepeatedPush::new();
        assert!(
            read_at(&kept, &first, true, Priority::DataHigh).is_none(),
            "nothing is kept yet"
        );
        assert!(kept.learn(&first, true, Priority::DataHigh));
        assert!(
            read_at(&kept, &first, true, Priority::DataHigh).is_none(),
            "its key is not told yet"
        );
        assert!(keep(&mut kept, &first, "demo/a"));

        let long = [7u8; 300];
        for payload in [&b"one"[..], b"four", b"", &long[..127], &long[..128], &long] {
            let wire = put(payload);
            let rest = [wire.as_slice(), &first].concat();
            let (read, len) =
                read_at(&kept, &rest, true, Priority::DataHigh).expect("the same Push");
            assert_eq!(read, payload);
            assert_eq!(len, wire.len(), "{} bytes", payload.len());
            let (sample, _) = kept
                .on_frame(true, Priority::DataHigh)
                .and_then(|frame| next_of(&kept, frame, &rest))
                .expect("the same Push");
            assert_eq!(sample.keyexpr, "demo/a");
            assert_eq!(sample.payload, payload);
            assert_eq!(sample.reliability, Reliability::Reliable);
        }

        assert!(
            read_at(&kept, &first[..first.len() - 1], true, Priority::DataHigh).is_none(),
            "a cut record is the walk's to refuse"
        );
        assert!(read_at(&kept, &[], true, Priority::DataHigh).is_none());
        assert!(
            read_at(&kept, &first, false, Priority::DataHigh).is_none(),
            "another channel's frame"
        );
        assert!(
            read_at(&kept, &first, true, Priority::Data).is_none(),
            "another priority's frame"
        );
        let other = crate::push_build::build_push_aliased(6, None, b"one")
            .expect("builds")
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec();
        assert!(
            read_at(&kept, &other, true, Priority::DataHigh).is_none(),
            "another key's"
        );
        kept.unname();
        assert!(read_at(&kept, &first, true, Priority::DataHigh).is_none());
        assert!(
            kept.renamed_by(&first, true, Priority::DataHigh).is_some(),
            "all but its key stands"
        );
    }

    /// The Push kept is asked of a frame once, and the records of the frame are then read one after
    /// another off what each leaves: a frame of another channel or priority is refused, as is one
    /// read when nothing is kept. Red on a frame read that leaves its record's bytes, or that takes
    /// a frame another channel or priority carries.
    #[test]
    fn a_frame_of_repeats_is_read_off_what_each_record_leaves() {
        let mut kept = RepeatedPush::new();
        assert!(
            kept.on_frame(true, Priority::DataHigh).is_none(),
            "nothing kept"
        );
        let first = put(b"one");
        assert!(keep(&mut kept, &first, "demo/a"));
        assert!(
            kept.on_frame(false, Priority::DataHigh).is_none(),
            "another channel"
        );
        assert!(
            kept.on_frame(true, Priority::Data).is_none(),
            "another priority"
        );
        let frame = kept
            .on_frame(true, Priority::DataHigh)
            .expect("the frame it was kept on");
        let long = [9u8; 200];
        let records = [put(b"two"), put(&long), put(b"")];
        let bytes = records.concat();
        let mut rest = bytes.as_slice();
        for payload in [&b"two"[..], &long[..], b""] {
            let (sample, after) = next_of(&kept, frame, rest).expect("a repeat");
            assert_eq!(sample.payload, payload);
            rest = after;
        }
        assert!(rest.is_empty(), "each record's bytes are left behind");
        assert!(next_of(&kept, frame, rest).is_none());
    }

    /// A repeat is handed with what the Push kept said beside its key and its body: its frame's channel,
    /// the QoS and nothing else of the extensions before its body, and nothing else of a sample. Red
    /// on a repeat that loses either, or that takes another extension for the QoS.
    #[test]
    fn a_repeat_says_what_its_kept_push_said_beside_its_key() {
        for reliable in [true, false] {
            for (chain, qos) in [
                (&[][..], None),
                (&[0x21, 0x15], Some(0x15)),
                (&[0xA1, 0x15, 0x4B, 2, PUT, PUT], Some(0x15)),
                (&[0xCB, 1, 0x21, 0x21, 0x15], Some(0x15)),
                (&[0x4B, 2, 0x21, 0x15], None),
            ] {
                let of = |payload| match chain {
                    [] => put(payload),
                    chain => extended(put(payload), payload.len() + 2, chain),
                };
                let mut kept = RepeatedPush::new();
                let first = of(b"one");
                assert!(
                    kept.learn(&first, reliable, Priority::DataHigh),
                    "{chain:x?}"
                );
                let (_, front) = kept
                    .renamed_by(&first, reliable, Priority::DataHigh)
                    .expect("the Push kept");
                assert!(kept.rename("demo/q", front));
                let second = of(b"two");
                let (sample, _) = kept
                    .on_frame(reliable, Priority::DataHigh)
                    .and_then(|frame| next_of(&kept, frame, &second))
                    .expect("the same Push");
                assert_eq!(sample.keyexpr, "demo/q");
                assert_eq!(sample.payload, b"two");
                assert!(sample.kind == SampleKind::Put);
                assert_eq!(
                    sample.reliability,
                    Reliability::from_reliable_bool(reliable)
                );
                let qos = qos.filter(|_| cfg!(feature = "pubsub-qos"));
                assert_eq!(sample.qos.map(|qos| qos.raw), qos, "{chain:x?}");
                assert!(sample.held.is_none() && sample.payload_cell.is_none());
                assert!(sample.encoding.is_none() && sample.timestamp.is_none());
                assert!(sample.attachment.is_none() && sample.source_info.is_none());
            }
        }
    }

    /// The bytes of a Put of `payload` on the peer's id 5 whose header says `flags`, with `said`
    /// after it.
    fn put_saying(flags: u8, said: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut wire = put(payload);
        let header = wire.len() - payload.len() - zint_len(payload.len() as u64) - 1;
        assert_eq!(wire[header], PUT, "the Put's header");
        wire[header] |= flags;
        let after = wire.split_off(header + 1);
        wire.extend_from_slice(said);
        wire.extend_from_slice(&after);
        wire
    }

    /// The bytes of a Del on the peer's id 5 whose header says `flags`, with `said` after it.
    #[cfg(feature = "pubsub-delete")]
    fn del_saying(flags: u8, said: &[u8]) -> Vec<u8> {
        let mut wire = put(b"");
        assert_eq!(wire.split_off(wire.len() - 2), [PUT, 0], "a Put of nothing");
        wire.push(DEL | flags);
        wire.extend_from_slice(said);
        wire
    }

    /// The one extension of a body's chain that says `bytes` under the header `entry`.
    fn entry(entry: u8, bytes: &[u8]) -> Vec<u8> {
        let len = u8::try_from(bytes.len()).expect("a length of one byte");
        assert!(len < 0x80);
        [&[entry, len][..], bytes].concat()
    }

    /// What a record that repeats a Push kept says of its own: what follows its body's header.
    struct Repeat<'f> {
        kind: SampleKind,
        /// None of a Del.
        payload: &'f [u8],
        /// The time and the id of the clock that gave it, where the header says one follows.
        timestamp: Option<(u64, &'f [u8])>,
        /// The encoding's packed id and its schema, where a Put's header says one follows.
        encoding: Option<(u32, Option<&'f [u8]>)>,
        /// The source, where the header says extensions follow and the first is one.
        source: Option<SourceRef<'f>>,
        /// The attachment, where the header says extensions follow and the last is one.
        attachment: Option<&'f [u8]>,
    }

    /// What the read of the whole Push says a repeat of it says of its own.
    fn said_of<'s>(push: &'s PushRead<'_>) -> Repeat<'s> {
        use wz_codecs::push::PushViewVariant;
        match &push.view.body {
            PushViewVariant::CodecZenohMsgPut(put) => {
                let wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 { payload, .. } =
                    &put.extensions_has_0x12
                else {
                    panic!("a Put whose payload is one run");
                };
                Repeat {
                    kind: SampleKind::Put,
                    payload: payload.into_inner().as_slice(),
                    timestamp: put.timestamp.as_option().map(time_of),
                    encoding: put.encoding.as_option().map(encoding_of),
                    source: kept_source_info(put.source_info.as_option()),
                    attachment: put
                        .attachment
                        .as_option()
                        .and_then(ExtEntryBytes::plain_zbuf_in),
                }
            }
            PushViewVariant::CodecZenohMsgDel(del) => Repeat {
                kind: SampleKind::Del,
                payload: &[],
                timestamp: del.timestamp.as_option().map(time_of),
                encoding: None,
                source: kept_source_info(del.source_info.as_option()),
                attachment: del
                    .attachment
                    .as_option()
                    .and_then(ExtEntryBytes::plain_zbuf_in),
            },
            PushViewVariant::Default { .. } => panic!("a Put or a Del"),
        }
    }

    /// The Push `wire` kept.
    fn kept_of(wire: &[u8]) -> Option<RepeatedPush> {
        let mut kept = RepeatedPush::new();
        keep(&mut kept, wire, "demo/a").then_some(kept)
    }

    /// Hold `sample` to what the read of the whole Push `wire` says.
    fn assert_says(sample: &SampleRef<'_>, wire: &[u8]) {
        let whole = read(wire);
        let whole = said_of(&whole);
        assert!(sample.kind == whole.kind, "{wire:x?}");
        assert_eq!(sample.payload, whole.payload, "{wire:x?}");
        // A part the build hands no sample is read past.
        let time = whole
            .timestamp
            .filter(|_| cfg!(feature = "pubsub-timestamp"));
        assert_eq!(sample.timestamp, time, "{wire:x?}");
        let encoding = whole.encoding.filter(|_| cfg!(feature = "pubsub-encoding"));
        assert_eq!(sample.encoding, encoding, "{wire:x?}");
        let source = whole
            .source
            .filter(|_| cfg!(feature = "pubsub-source-info"));
        assert_eq!(sample.source_info, source, "{wire:x?}");
        let attachment = whole
            .attachment
            .filter(|_| cfg!(feature = "pubsub-attachment"));
        assert_eq!(sample.attachment, attachment, "{wire:x?}");
    }

    /// Hold the record `wire`, which repeats the Push `kept` keeps, to the read of the whole Push:
    /// the same parts, nothing taken of the bytes behind it, and none of it cut anywhere.
    fn assert_repeats_as_read(kept: &RepeatedPush, wire: &[u8]) {
        let frame = kept
            .on_frame(true, Priority::DataHigh)
            .expect("the frame it was kept on");
        let rest = [wire, wire].concat();
        let (sample, behind) = next_of(kept, frame, &rest).expect("the same Push");
        assert_eq!(behind, wire, "{wire:x?}");
        assert_says(&sample, wire);
        for cut in 0..wire.len() {
            assert!(
                next_of(kept, frame, &wire[..cut]).is_none(),
                "{wire:x?} cut at {cut}"
            );
        }
    }

    /// A Put with a time, an encoding or both is known again and says what the read of the whole Push
    /// says: another time, another clock's id, another payload, another encoding with a schema or none,
    /// and another set of those than the Push kept says. One cut anywhere is not, nor one whose clock's
    /// id is longer than an id is. Red on a time or an encoding taken for the kept Push's, on a part
    /// left out of the sample, on one the record does not say left in it, and on a part read other than
    /// the Push's own read reads it.
    #[test]
    fn a_put_with_a_time_and_an_encoding_is_known_by_what_comes_before_them() {
        const TIME: &[u8] = &[0xAC, 0x02, 3, 7, 8, 9];
        const LATER: &[u8] = &[0xAD, 0x82, 0x01, 2, 1, 2];
        const SCHEMA: &[u8] = &[0x0D, 2, b'x', b'y'];
        const NO_SCHEMA: &[u8] = &[0x84, 0x01];
        let parts = [
            (0, Vec::new(), Vec::new()),
            (FLAG_Z_PUT_T, Vec::from(TIME), Vec::from(LATER)),
            (FLAG_Z_PUT_E, Vec::from(SCHEMA), Vec::from(NO_SCHEMA)),
            (
                FLAG_Z_PUT_T | FLAG_Z_PUT_E,
                [TIME, NO_SCHEMA].concat(),
                [LATER, SCHEMA].concat(),
            ),
        ];
        for (flags, one, _) in &parts {
            let kept = kept_of(&put_saying(*flags, one, b"one")).expect("kept");
            for (others, one, other) in &parts {
                for (said, payload) in [(one, &b"one"[..]), (other, &[5; 200]), (other, b"")] {
                    assert_repeats_as_read(&kept, &put_saying(*others, said, payload));
                }
            }
            let long = [&[1, 17][..], &[7; 17]].concat();
            let frame = kept
                .on_frame(true, Priority::DataHigh)
                .expect("the frame it was kept on");
            assert!(next_of(&kept, frame, &put_saying(FLAG_Z_PUT_T, &long, b"one")).is_none());
        }
    }

    /// An encoding is read as the codec reads it, and no byte more or less is taken for it: every two
    /// bytes one may begin with, a packed id not written shortest among them, one of three bytes, a
    /// schema of none, of some and of more than one byte says, and each cut short. Red on a bit of the
    /// second byte lost, on a schema told by another bit than the lowest, and on a cut one read.
    #[test]
    fn an_encoding_is_read_as_the_codec_reads_it() {
        type Encoding<'e> = Option<(u32, Option<&'e [u8]>)>;
        fn of_codec(wire: &[u8]) -> Option<(Encoding<'_>, usize)> {
            let mut cursor = SceCursor::new(wire);
            let said: EncodingView<'_> = cursor.read_frame(EncodingView::read).ok()?;
            Some((Some(encoding_of(&said)), cursor.remaining()))
        }
        fn read(wire: &[u8]) -> Option<(Encoding<'_>, usize)> {
            let mut sample = plain(b"");
            let behind = read_encoding(wire, &mut sample)?;
            Some((sample.encoding, behind.len()))
        }
        let mut room = [7u8; 300];
        for low in 0..=u8::MAX {
            for high in 0..=u8::MAX {
                for schema in [0x00, 0x02, 0x80, 0xFF] {
                    room[..4].copy_from_slice(&[low, high, schema, 0x01]);
                    for held in [0, 1, 2, 3, 4, 5, 140, room.len()] {
                        let wire = &room[..held];
                        let codec = of_codec(wire);
                        let ours = read(wire);
                        assert_eq!(
                            ours.map(|(_, left)| left),
                            codec.map(|(_, left)| left),
                            "{low:#x} {high:#x} {schema:#x} of {held}"
                        );
                        #[cfg(feature = "pubsub-encoding")]
                        assert_eq!(ours, codec, "{low:#x} {high:#x} {schema:#x} of {held}");
                    }
                }
            }
        }
    }

    /// A Push kept in the place of one with an encoding says none of that one's. Red on an encoding
    /// left from the Push kept before.
    #[test]
    fn a_push_kept_after_one_with_an_encoding_says_none_of_it() {
        let first = put_saying(FLAG_Z_PUT_E, &[0x0D, 1, b's'], b"one");
        let second = put(b"two");
        let mut kept = RepeatedPush::new();
        assert!(keep(&mut kept, &first, "demo/a"));
        assert_repeats_as_read(&kept, &first);
        assert!(keep(&mut kept, &second, "demo/a"));
        assert!(kept.sample().encoding.is_none());
        assert_repeats_as_read(&kept, &second);
    }

    /// A Put with an attachment, and one that says all it may, is known again by what comes before
    /// it and says its own attachment, none of its bytes read as another part: empty, longer than
    /// one byte says, beside another time, encoding and payload, and none at all. Red on an attachment left
    /// out of the sample, on a kept one handed for the record's, and on a part read out of its order.
    #[cfg(feature = "pubsub-attachment")]
    #[test]
    fn a_put_with_an_attachment_is_known_by_what_comes_before_it() {
        const TIME: &[u8] = &[0xAC, 0x02, 3, 7, 8, 9];
        const LATER: &[u8] = &[0xAD, 0x82, 0x01, 2, 1, 2];
        const SCHEMA: &[u8] = &[0x0D, 2, b'x', b'y'];
        const NO_SCHEMA: &[u8] = &[0x84, 0x01];
        let eid = body_eid::PUT_ATTACHMENT;
        let long = [&[eid, 0xC8, 0x01][..], &[6; 200]].concat();
        for (flags, one, other) in [
            (0, Vec::new(), Vec::new()),
            (super::TIME, Vec::from(TIME), Vec::from(LATER)),
            (FLAG_Z_PUT_E, Vec::from(SCHEMA), Vec::from(NO_SCHEMA)),
            (
                super::TIME | FLAG_Z_PUT_E,
                [TIME, NO_SCHEMA].concat(),
                [LATER, SCHEMA].concat(),
            ),
        ] {
            let flags = flags | CHAIN;
            let first = put_saying(flags, &[one, entry(eid, b"att")].concat(), b"one");
            let kept = kept_of(&first).expect("kept");
            assert_repeats_as_read(&kept, &first);
            for attached in [entry(eid, b""), entry(eid, b"another"), long.clone()] {
                for payload in [&b"two"[..], b"", &[5; 200]] {
                    let said = [other.as_slice(), &attached].concat();
                    assert_repeats_as_read(&kept, &put_saying(flags, &said, payload));
                }
            }
            assert_repeats_as_read(&kept, &put(b"one"));
        }
    }

    /// A Del is known again by the bytes up to its header, with a time, an attachment, both or
    /// neither, and is handed as a deletion that says its own of them, though the Push kept said others
    /// or was a Put; a Put on its key repeats it as well. Red on a Del handed as a Put or a Put as a
    /// Del, and on a Del read for a payload it has none of.
    #[cfg(feature = "pubsub-delete")]
    #[test]
    fn a_del_is_known_by_what_comes_before_what_it_says() {
        const TIME: &[u8] = &[0xAC, 0x02, 3, 7, 8, 9];
        const LATER: &[u8] = &[0xAD, 0x82, 0x01, 2, 1, 2];
        let eid = body_eid::DEL_ATTACHMENT;
        let mut parts = Vec::from([
            (0, Vec::new(), Vec::new()),
            (super::TIME, Vec::from(TIME), Vec::from(LATER)),
        ]);
        if cfg!(feature = "pubsub-attachment") {
            parts.push((CHAIN, entry(eid, b"att"), entry(eid, b"")));
            parts.push((
                super::TIME | CHAIN,
                [TIME, &entry(eid, b"att")].concat(),
                [LATER, &entry(eid, b"another")].concat(),
            ));
        }
        for (flags, one, _) in &parts {
            let kept = kept_of(&del_saying(*flags, one)).expect("kept");
            for (others, one, other) in &parts {
                assert_repeats_as_read(&kept, &del_saying(*others, one));
                assert_repeats_as_read(&kept, &del_saying(*others, other));
            }
            assert_repeats_as_read(&kept, &put(b"one"));
        }
        let puts = kept_of(&put(b"one")).expect("kept");
        for (flags, one, _) in &parts {
            assert_repeats_as_read(&puts, &del_saying(*flags, one));
        }
    }

    /// A record whose extensions are not one attachment is no repeat, though it begins as the Push
    /// kept: an attachment with another entry behind it or before it, two of them, one that is
    /// mandatory, one of another encoding and the other body's attachment. Each is the
    /// walk's to read, which picks and judges among them. The CONTROL is the same record with one
    /// attachment. Red on an entry told by its number alone, and on one read past where it says
    /// that more follow.
    #[cfg(all(feature = "pubsub-attachment", feature = "pubsub-delete"))]
    #[test]
    fn a_body_whose_extensions_are_not_one_attachment_is_no_repeat() {
        for (kind, eid, other) in [
            (
                SampleKind::Put,
                body_eid::PUT_ATTACHMENT,
                body_eid::DEL_ATTACHMENT,
            ),
            (
                SampleKind::Del,
                body_eid::DEL_ATTACHMENT,
                body_eid::PUT_ATTACHMENT,
            ),
        ] {
            let wire = |said: &[u8]| match kind {
                SampleKind::Put => put_saying(CHAIN, said, b"v"),
                SampleKind::Del => del_saying(CHAIN, said),
            };
            let one = entry(eid, b"a");
            let kept = kept_of(&wire(&one)).expect("kept");
            let frame = kept
                .on_frame(true, Priority::DataHigh)
                .expect("the frame it was kept on");
            assert!(next_of(&kept, frame, &wire(&one)).is_some(), "CONTROL");
            let more = |first: u8, then: &[u8]| [entry(first | EXT_FLAG_Z, b"a"), then.to_vec()];
            for said in [
                more(eid, &[0x0B]).concat(),
                more(eid, &one).concat(),
                [&[0x0B | EXT_FLAG_Z][..], &one].concat(),
                entry(eid | crate::ext_header::EXT_FLAG_M, b"a"),
                Vec::from([eid & 0x0F, 1]),
                Vec::from([(eid & 0x0F) | 0x20, 1]),
                entry(other, b"a"),
            ] {
                assert!(
                    next_of(&kept, frame, &wire(&said)).is_none(),
                    "{kind:?} {said:x?}"
                );
            }
        }
    }

    /// The source info of the zid `zid` and the entity 300 whose number is `number` as it lies: its
    /// entry, `more` saying whether another follows.
    fn source(zid: &[u8], number: &[u8], more: bool) -> Vec<u8> {
        let len = u8::try_from(zid.len()).expect("a zid is 1 to 16 bytes");
        let said = [&[(len - 1) << 4][..], zid, &[0xAC, 0x02], number].concat();
        let more = if more { EXT_FLAG_Z } else { 0 };
        entry(body_eid::SOURCE_INFO | more, &said)
    }

    /// A Push with a source is known again and says its own: one more number, one written in a byte
    /// more than the last (127, then 128), the most a number is, and another node's zid, of the same
    /// length and of another, with an attachment behind it and with none, beside a time and an
    /// encoding, on a Put and on a Del. Red on a source handed for another's, on a length taken for
    /// one kept, and on an attachment read for a source.
    #[test]
    fn a_push_with_a_source_says_its_own_source_and_number() {
        const TIME: &[u8] = &[0xAC, 0x02, 3, 7, 8, 9];
        const SCHEMA: &[u8] = &[0x0D, 2, b'x', b'y'];
        const NUMBERS: [&[u8]; 5] = [
            &[0x7F],
            &[0x80, 0x01],
            &[0x81, 0x01],
            &[0x00],
            &[0xFF, 0xFF, 0xFF, 0xFF, 0x0F],
        ];
        let stamps = [
            (0, Vec::new()),
            (super::TIME, Vec::from(TIME)),
            (FLAG_Z_PUT_E, Vec::from(SCHEMA)),
            (super::TIME | FLAG_Z_PUT_E, [TIME, SCHEMA].concat()),
        ];
        let kinds = [
            SampleKind::Put,
            #[cfg(feature = "pubsub-delete")]
            SampleKind::Del,
        ];
        for kind in kinds {
            let eid = match kind {
                SampleKind::Put => body_eid::PUT_ATTACHMENT,
                SampleKind::Del => body_eid::DEL_ATTACHMENT,
            };
            let puts = matches!(kind, SampleKind::Put);
            for (flags, stamps) in &stamps {
                if !puts && flags & FLAG_Z_PUT_E != 0 {
                    continue;
                }
                for attached in [false, true] {
                    let wire = |zid: &[u8], number: &[u8], att: &[u8], payload: &[u8]| {
                        let mut said = [stamps.as_slice(), &source(zid, number, attached)].concat();
                        if attached {
                            said.extend(entry(eid, att));
                        }
                        if puts {
                            put_saying(flags | CHAIN, &said, payload)
                        } else {
                            #[cfg(feature = "pubsub-delete")]
                            {
                                del_saying(flags | CHAIN, &said)
                            }
                            #[cfg(not(feature = "pubsub-delete"))]
                            {
                                Vec::new()
                            }
                        }
                    };
                    let first = wire(&[8; 4], NUMBERS[0], b"att", b"one");
                    let kept = kept_of(&first).expect("kept");
                    for zid in [&[8u8; 4][..], &[8, 8, 8, 9], &[7; 1], &[9; 16]] {
                        for number in NUMBERS {
                            assert_repeats_as_read(&kept, &wire(zid, number, b"", &[5; 200]));
                        }
                    }
                }
            }
        }
    }

    /// The samples of a stretch are written over one another and each says what its own record does,
    /// whatever the one before it said: every part here and gone again, two encodings, two nodes'
    /// sources, a Put and a Del, each beside each other, in either order. Red on a part of a sample
    /// that is still there in the next, and on a record known by the one before it for what they do
    /// not share.
    #[test]
    fn each_sample_of_a_stretch_says_what_its_own_record_does() {
        const TIME: &[u8] = &[0xAC, 0x02, 3, 7, 8, 9];
        let of = |zid: u8, more: bool| source(&[zid; 16], &[0x80, 0x01], more);
        let attached = entry(body_eid::PUT_ATTACHMENT, b"att");
        let records = [
            put(b"plain"),
            put(b""),
            put_saying(FLAG_Z_PUT_T, TIME, b"time"),
            put_saying(FLAG_Z_PUT_E, &[0x0D, 2, b'x', b'y'], b"schema"),
            put_saying(FLAG_Z_PUT_E, &[0x0D, 2, b'x', b'z'], b"another"),
            put_saying(FLAG_Z_PUT_E, &[0x0C], b"encoding"),
            put_saying(FLAG_Z_PUT_E, &[0x80, 0x80, 0x04], b"wide"),
            put_saying(
                FLAG_Z_PUT_T | FLAG_Z_PUT_E,
                &[TIME, &[0x0C]].concat(),
                b"both",
            ),
            put_saying(CHAIN, &of(7, false), b"source"),
            put_saying(CHAIN, &of(8, false), b"another"),
            put_saying(CHAIN, &attached, b"attachment"),
            put_saying(CHAIN, &[of(7, true), attached.clone()].concat(), b"both"),
            put_saying(
                FLAG_Z_PUT_E | CHAIN,
                &[&[0x0C][..], &of(8, true), &attached].concat(),
                b"all",
            ),
            #[cfg(feature = "pubsub-delete")]
            del_saying(0, &[]),
            #[cfg(feature = "pubsub-delete")]
            del_saying(super::TIME | CHAIN, &[TIME, &of(7, false)].concat()),
        ];
        // Each record before each other, and before itself.
        let turns: Vec<&Vec<u8>> = records
            .iter()
            .flat_map(|one| records.iter().flat_map(move |other| [one, other]))
            .collect();
        let bytes: Vec<u8> = turns.iter().copied().flatten().copied().collect();
        for first in &records {
            let kept = kept_of(first).expect("kept");
            let mut sample = kept.sample();
            let (mut frame, mut rest) =
                first_of(&kept, &bytes, UnitFrame::default(), &mut sample).expect("a repeat");
            assert_says(&sample, turns[0]);
            for pair in turns.windows(2) {
                let (before, wire) = (pair[0], pair[1]);
                let again;
                (again, rest) = read_on(&kept, &mut frame, rest, UnitFrame::default(), &mut sample)
                    .expect("a repeat");
                assert!(!again || before != wire, "the same record is read on");
                assert_eq!(sample.keyexpr, "demo/a");
                assert_says(&sample, wire);
            }
            assert!(rest.is_empty());
            assert!(frame.next(rest, &mut sample).is_none(), "the records end");
        }
    }

    /// Each sample of a stretch whose records lie in a shared frame names its own payload as its range of
    /// it, so a keeper takes a reference to that range and copies nothing, whatever the header its record
    /// says; one of no payload names none. CONTROL: records in no frame name none. Red on a sample that
    /// keeps the range of the one before it, and on one named by its first record alone.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn each_payload_of_a_stretch_is_its_own_range_of_the_frame() {
        let encoded = put_saying(FLAG_Z_PUT_E, &[0x0D, 2, b'x', b'y'], b"encoded");
        let records = [put(b"one"), put(b"longer"), put(b""), encoded, put(b"last")];
        let bodies: [&[u8]; 5] = [b"one", b"longer", b"", b"encoded", b"last"];
        let kept = kept_of(&records[0]).expect("kept");
        let bytes = crate::link::RxBytes::lend(records.concat());
        for frame in [Some(&bytes), None] {
            let mut sample = kept.sample();
            let (mut repeat, mut rest) =
                first_of(&kept, bytes.as_slice(), frame, &mut sample).expect("a repeat");
            for (at, body) in bodies.iter().enumerate() {
                if at != 0 {
                    (_, rest) =
                        read_on(&kept, &mut repeat, rest, frame, &mut sample).expect("a repeat");
                }
                assert_eq!(sample.payload, *body);
                let held = sample.payload_shared_owned();
                assert_eq!(held.is_some(), frame.is_some() && !body.is_empty());
                if let Some(held) = held {
                    assert_eq!(held.as_slice(), *body);
                    assert_eq!(held.as_slice().as_ptr(), sample.payload.as_ptr());
                }
            }
            assert!(rest.is_empty());
        }
    }

    /// A stretch ends at a record that is no repeat, whatever the one before it was known by: one of
    /// another key, one of a header no repeat is read after and one cut in its header or its encoding,
    /// each behind a record with an encoding and one with none. Red on a record told by its body alone.
    #[test]
    fn a_stretch_ends_at_a_record_that_is_no_repeat() {
        let other = crate::push_build::build_push_aliased(6, None, b"one")
            .expect("builds")
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec();
        let encoded = put_saying(FLAG_Z_PUT_E, &[0x0D, 2, b'x', b'y'], b"one");
        let header = put(b"one").len() - b"one".len() - 2;
        let mut refused = put(b"one");
        refused[header] = 0x03;
        let kept = kept_of(&put(b"one")).expect("kept");
        for before in [&put(b"one"), &encoded] {
            for (after, repeats) in [
                (&put(b"two")[..], true),
                (&encoded[..], true),
                (&other[..], false),
                (&refused[..], false),
                (&encoded[..header], false),
                (&encoded[..header + 1], false),
                (&encoded[..header + 3], false),
            ] {
                let bytes = [before, after].concat();
                let mut sample = kept.sample();
                let (mut frame, rest) =
                    first_of(&kept, &bytes, UnitFrame::default(), &mut sample).expect("a repeat");
                assert_eq!(rest, after);
                let next = read_on(&kept, &mut frame, rest, UnitFrame::default(), &mut sample);
                // One of another header or of another encoding is read from the Push kept again.
                let known = &before[..before.len() - b"one".len() - 1];
                let again = repeats.then_some((!after.starts_with(known), 0));
                assert_eq!(
                    next.map(|(again, rest)| (again, rest.len())),
                    again,
                    "{after:x?}"
                );
            }
        }
    }

    /// A record whose source is not read whole as one with a number is no repeat though it begins as
    /// the Push kept: no number, a number or an entity past what one is, bytes behind the number, a
    /// zid of zeros, one that ends in a zero, a mandatory entry, two sources, one behind the
    /// attachment, and one whose entry says other extensions than follow. Each is the walk's to read
    /// and to judge. The CONTROL is a source read whole. Red on what follows a number read past, and
    /// on a zid the rules of a session may refuse handed on.
    #[test]
    fn a_record_whose_source_the_walk_may_refuse_is_no_repeat() {
        let zid = [7u8; 4];
        let kept = kept_of(&put(b"v")).expect("kept");
        let frame = kept
            .on_frame(true, Priority::DataHigh)
            .expect("the frame it was kept on");
        let repeats = |said: &[u8]| next_of(&kept, frame, &put_saying(CHAIN, said, b"v")).is_some();
        let past: &[u8] = &[0xFF, 0xFF, 0xFF, 0xFF, 0x1F];
        assert!(repeats(&source(&zid, &[2], false)), "CONTROL");
        assert!(repeats(&source(&[0, 0, 7], &[2], false)), "CONTROL");
        let mut mandatory = source(&zid, &[2], false);
        mandatory[0] |= crate::ext_header::EXT_FLAG_M;
        let two = [source(&zid, &[2], true), source(&zid, &[3], false)].concat();
        let behind = [
            entry(body_eid::PUT_ATTACHMENT | EXT_FLAG_Z, b"a"),
            source(&zid, &[2], false),
        ]
        .concat();
        for said in [
            source(&zid, &[], false),
            source(&zid, &[0x80], false),
            source(&zid, past, false),
            entry(
                body_eid::SOURCE_INFO,
                &[&[0x00, 7][..], past, &[2]].concat(),
            ),
            source(&zid, &[2, 0], false),
            source(&[0; 4], &[2], false),
            source(&[7, 0], &[2], false),
            entry(body_eid::SOURCE_INFO, &[]),
            mandatory,
            two,
            behind,
            source(&zid, &[2], true),
        ] {
            assert!(!repeats(&said), "{said:x?}");
            assert!(
                kept_of(&put_saying(CHAIN, &said, b"v")).is_none(),
                "{said:x?}"
            );
        }
    }

    /// A repeat is read after a Put's header with any of its three flags and a Del's with a time and
    /// extensions, and after no other: the Del's bit where a Put says its encoding, and every other
    /// message's id, are the walk's to judge. Red on a Del with that bit kept, whose repeats would be
    /// read for an encoding.
    #[test]
    fn a_repeat_is_read_after_twelve_headers_alone() {
        let read: Vec<u8> = (0..=u8::MAX)
            .filter(|header| is_repeated(*header))
            .collect();
        assert_eq!(
            read,
            [0x01, 0x02, 0x21, 0x22, 0x41, 0x61, 0x81, 0x82, 0xA1, 0xA2, 0xC1, 0xE1]
        );
    }

    /// A length read in place is the one the reader of any length reads, and no byte more or less is
    /// taken for it: every two bytes a length may begin with, one not written shortest among them,
    /// one of three bytes, and each cut short. Red on a bit of the second byte lost, on a length of
    /// three bytes read as one of two, and on a cut one read.
    #[test]
    fn a_length_of_two_bytes_is_read_as_any_length_is() {
        let mut room = alloc::vec![7u8; 16_384 + 3];
        for low in 0..=u8::MAX {
            for high in 0..=u8::MAX {
                room[..3].copy_from_slice(&[low, high, 0x01]);
                for held in [0, 1, 2, 3, 200, room.len()] {
                    let wire = &room[..held];
                    let read = crate::vle::read_vle_u64(wire).and_then(|(len, width)| {
                        wire.get(width..)?
                            .split_at_checked(usize::try_from(len).ok()?)
                    });
                    let ends = |read: Option<(&[u8], &[u8])>| {
                        read.map(|(said, behind)| (said.len(), behind.len()))
                    };
                    assert_eq!(
                        ends(payload_at(wire)),
                        ends(read),
                        "{low:#x} {high:#x} of {held}"
                    );
                }
            }
        }
        let long = [&[0xFF, 0x7F][..], &[7; 16_383], b"next"].concat();
        let (payload, behind) = payload_at(&long).expect("the longest of two bytes");
        assert_eq!((payload.len(), behind), (16_383, &b"next"[..]));
    }

    /// Neither set of rules a session may judge its chains by refuses an attachment for its bytes, so
    /// a repeat's is read with no judge asked. Red where a rule comes to read one: a repeat is then
    /// to be judged as the walk judges it.
    #[test]
    fn an_attachment_is_refused_by_no_rule_whatever_its_bytes() {
        use crate::ext_admit::test_entries::zbuf;
        use crate::ext_admit::{
            judge_ext_entries, ChainRules, ExtAdmission, ExtCarrier, ZenohBody,
        };
        static LONG: [u8; 300] = [0xFF; 300];
        for rules in [ChainRules::PICO, ChainRules::BUILD] {
            for (body, eid) in [
                (ZenohBody::Put, body_eid::PUT_ATTACHMENT),
                (ZenohBody::Del, body_eid::DEL_ATTACHMENT),
            ] {
                for bytes in [&[][..], &[0], &[0xFF, 0x00], &LONG] {
                    assert_eq!(
                        judge_ext_entries(rules, ExtCarrier::Zenoh(body), [zbuf(eid, bytes)]),
                        ExtAdmission::Admissible,
                        "{body:?} {} bytes",
                        bytes.len()
                    );
                }
            }
        }
    }

    /// The bytes a Push is known by end at its body's header whatever its own extensions say, one or
    /// several, of each encoding, a body of zeros and headers among them: another Push with the same
    /// ones is known, and one that says another value in them is not. Red on a front that ends in the
    /// chain, or that takes a chain's bytes for the body.
    #[test]
    fn a_push_with_extensions_of_its_own_is_known_by_them_too() {
        for chain in [
            &[0x21, 0x15][..],
            &[0xA1, 0x15, 0x4B, 2, PUT, PUT],
            &[0x8B, 0x4B, 0],
        ] {
            let with = |chain: &[u8], payload: &[u8]| {
                let mut wire = put(payload);
                let body = wire.len() - payload.len() - 2;
                assert_eq!(wire[body], PUT, "the Put's header");
                let behind = wire.split_off(body);
                wire[0] |= EXT_FLAG_Z;
                [wire.as_slice(), chain, &behind].concat()
            };
            let first = with(chain, b"one");
            let kept = kept_of(&first).expect("kept");
            assert_eq!(
                usize::from(kept.front_len),
                first.len() - b"one".len() - 2,
                "up to the Put's header"
            );
            assert_repeats_as_read(&kept, &with(chain, b"another"));
            let mut other = chain.to_vec();
            if let Some(last) = other.last_mut() {
                *last ^= 0x02;
            }
            let frame = kept
                .on_frame(true, Priority::DataHigh)
                .expect("the frame it was kept on");
            assert!(next_of(&kept, frame, &with(&other, b"one")).is_none());
            assert!(next_of(&kept, frame, &put(b"one")).is_none(), "none");
        }
    }

    /// A Push that names its key whole is kept with its key once, among its own bytes, and one on an
    /// id with its key beside them, as long as either may be: each is handed on its key again. A key
    /// and bytes that together are past the room are not kept, nor is a sample of that key left to
    /// hand. Red on a key kept beside the bytes that hold it, on one read from where the bytes do
    /// not hold it, and on a room left half written.
    #[test]
    fn a_push_keeps_its_key_once_wherever_its_bytes_say_it() {
        let wire_of =
            |push: crate::wire::PushOwned| push.try_as_borrowed().expect("a view").encode_to_vec();
        let whole = |key: &str| {
            wire_of(crate::push_build::build_push_literal(key, b"one").expect("builds"))
        };
        let tail = |key: &str| {
            wire_of(crate::push_build::build_push_aliased(5, Some(key), b"one").expect("builds"))
        };
        let said = |key: &str, wire: &[u8], room: usize| {
            let mut kept = RepeatedPush::new();
            assert!(keep(&mut kept, wire, key), "{key}");
            assert_eq!(usize::from(kept.front_at + kept.front_len), room, "{key}");
            let frame = kept
                .on_frame(true, Priority::DataHigh)
                .expect("the frame it was kept on");
            let (sample, _) = next_of(&kept, frame, wire).expect("the same Push");
            assert_eq!(sample.keyexpr, key);
        };
        let long = "k".repeat(80);
        for key in ["demo/a", &long] {
            // The header, the id, the length and the key.
            said(key, &whole(key), key.len() + 3);
            // The key, then the header and the id.
            said(key, &put(b"one"), key.len() + 2);
        }
        // The tail of a key is no whole one, though it lies where one would.
        said("demo/a", &tail("a"), "demo/a".len() + 4);

        let most = "k".repeat(KEPT_BYTES);
        let mut kept = RepeatedPush::new();
        for wire in [whole(&most), put(b"one")] {
            assert!(!keep(&mut kept, &wire, &most), "past the room");
            assert!(kept.on_frame(true, Priority::DataHigh).is_none());
            assert_eq!(kept.key(), "");
        }
    }

    /// What a Push kept takes of its link's records: its room and what is said of it, for each
    /// publisher a link's read keeps one of. Red on a second room, on words where bytes do, and on a
    /// length of the room kept beside what tells it.
    #[test]
    fn a_push_kept_takes_one_room_and_little_beside_it() {
        let kept = core::mem::size_of::<RepeatedPush>();
        assert!(kept <= KEPT_BYTES + 8, "{kept} bytes");
    }

    /// What is kept beside a Push stands while the Pushes that take its place end before it, is none
    /// while one lies there, and is zeros from the next that does not: no byte of a key is read as what
    /// another wrote. A key the room does not hold leaves the Push kept and what lies beside it, and each
    /// that it holds is read back whole. Red on the bound moved by one either way, on the bytes of the
    /// longer Push left as they lay, and on any written before the room is known to hold the key.
    #[test]
    fn what_lies_beside_a_push_kept_goes_with_one_that_takes_its_bytes() {
        const ROOM: usize = 40;
        const BESIDE: usize = 16;
        const SHORT: usize = ROOM - BESIDE;
        let wire = put(b"v");
        let front = &wire[..wire.len() - 3];
        // The key of a Push that ends `end` bytes from the room's start.
        let ends = |end: usize| "k".repeat(end - front.len());
        let mut kept = super::RepeatedPush::<ROOM, BESIDE>::new();
        assert_eq!(core::mem::size_of_val(&kept), ROOM + 8, "one room");
        assert_eq!(kept.beside(), Some(&[0; BESIDE]), "none is kept yet");
        assert!(kept.learn(&wire, true, Priority::DataHigh));
        for past in [SHORT + 1, ROOM] {
            kept.beside_mut().expect("beside a short Push").fill(b'n');
            for end in [SHORT, front.len() + 1, SHORT] {
                assert!(kept.rename(&ends(end), front));
                assert_eq!(kept.beside(), Some(&[b'n'; BESIDE]), "ends at {end}");
                assert_eq!(kept.sample().keyexpr, ends(end));
            }
            assert!(!kept.rename(&ends(ROOM + 1), front), "no room for it");
            assert_eq!(kept.sample().keyexpr, ends(SHORT));
            assert_eq!(kept.beside(), Some(&[b'n'; BESIDE]), "and it stands");
            assert!(kept.rename(&ends(past), front));
            assert_eq!(kept.sample().keyexpr, ends(past));
            assert!(kept.beside().is_none() && kept.beside_mut().is_none());
            assert!(kept.repeated_by(&wire, true, Priority::DataHigh));
            assert!(kept.rename(&ends(SHORT), front));
            assert_eq!(kept.beside(), Some(&[0; BESIDE]), "after one to {past}");
            assert_eq!(kept.sample().keyexpr, ends(SHORT));
        }
    }

    /// A Put with a part not written shortest is known by its front, and hands the part as it is
    /// read, whichever way another repeat writes it. Red on a front told by how many bytes the parts
    /// take when written shortest.
    #[test]
    fn a_put_whose_parts_are_not_written_shortest_is_known_by_its_front() {
        for (flags, said) in [
            (FLAG_Z_PUT_T, &[0x85, 0x00, 1, 9][..]),
            (FLAG_Z_PUT_T, &[0x21, 0x81, 0x00, 9]),
            (FLAG_Z_PUT_E, &[0x84, 0x00]),
            (FLAG_Z_PUT_E, &[0x05, 0x81, 0x00, b's']),
        ] {
            let wire = put_saying(flags, said, b"v");
            let kept = kept_of(&wire).expect("kept");
            assert_repeats_as_read(&kept, &wire);
            let shortest: &[u8] = if flags == FLAG_Z_PUT_T {
                &[5, 1, 9]
            } else {
                &[4]
            };
            assert_repeats_as_read(&kept, &put_saying(flags, shortest, b"another"));
            assert_repeats_as_read(&kept, &put_saying(flags, said, b"another"));
        }
    }

    /// A Push that says more than a repeat reads is not kept, and leaves the one kept standing: one
    /// whose body has an extension no reader of a sample knows, or another beside its attachment, one
    /// that carries a timestamp stack, one that begins with more bytes than are kept, one cut and one
    /// with bytes behind it. The CONTROL is the same Push that says none of them. Red on one learnt
    /// before its body is read, and on one that puts the Push kept out before it is refused.
    #[test]
    fn a_push_that_says_more_than_a_repeat_reads_is_not_kept() {
        let first = put(b"v");
        let mut kept = kept_of(&first).expect("kept");
        // Each says a QoS, so none is the one kept on some key.
        let other = |body: Vec<u8>, chain: &[u8]| {
            let behind = body.len() - put(b"").len() + 2;
            extended(body, behind, chain)
        };
        const QOS: &[u8] = &[0x21, 0x05];
        let beside = [
            entry(body_eid::PUT_ATTACHMENT | EXT_FLAG_Z, b"a"),
            Vec::from([0x0B]),
        ];
        let plain_put = other(put(b"v"), QOS);
        let stack = crate::ext_header::network_eid::TS_STACK;
        let long = [&[0xA1, 0x05, 0x4B, 90][..], &[7; 90]].concat();
        for wire in [
            other(put_saying(CHAIN, &[0x0B], b"v"), QOS),
            other(put_saying(CHAIN, &beside.concat(), b"v"), QOS),
            other(put(b"v"), &[0xA1, 0x05, stack, 1, 0]),
            other(put(b"v"), &long),
            Vec::from(&plain_put[..plain_put.len() - 1]),
            [plain_put.as_slice(), b"v"].concat(),
        ] {
            assert!(!kept.learn(&wire, true, Priority::DataHigh), "{wire:x?}");
            assert!(
                read_at(&kept, &first, true, Priority::DataHigh).is_some(),
                "the one kept stands: {wire:x?}"
            );
        }
        assert!(kept.learn(&plain_put, true, Priority::DataHigh), "CONTROL");
    }

    /// The mark its holder keeps stands whichever Push is kept after, and says nothing of the Push: one
    /// whose extensions are counted beside it is known again on another key, marked or not. Turned red by
    /// a count read with the mark in it, and by a Push kept over the mark.
    #[cfg(feature = "sample-link-peer")]
    #[test]
    fn a_holders_mark_stands_whichever_push_is_kept() {
        let named = |id, extended: bool| {
            let mut wire = crate::push_build::build_push_aliased(id, None, b"v")
                .expect("builds")
                .try_as_borrowed()
                .expect("a view")
                .encode_to_vec();
            if extended {
                let front = wire.len() - 3;
                wire[0] |= EXT_FLAG_Z;
                wire.splice(front..front, [0x21, 0x05]);
            }
            wire
        };
        let mut kept = kept_of(&named(5, true)).expect("kept");
        assert!(!kept.marked());
        for marked in [true, false, true] {
            kept.mark(marked);
            assert_eq!(kept.marked(), marked);
            let another = named(6, true);
            let known = kept.renamed_by(&another, true, Priority::DataHigh);
            assert_eq!(
                known.map(|(key, front)| (key.id, front.len())),
                Some((6, another.len() - 3)),
                "marked {marked}"
            );
            assert_repeats_as_read(&kept, &named(5, true));
        }
        for extended in [false, true] {
            assert!(kept.learn(&named(7, extended), true, Priority::DataHigh));
            assert!(kept.marked(), "extended {extended}");
        }
    }

    /// A Push is known up to its body's header however its key is named: an id of one byte, one of two,
    /// an id and a text, a text whose id is not written shortest, each with an extension behind it and
    /// with none. Red on a key's end told by the id where a text follows it, or by the text where none
    /// does, and on extensions left out of the front.
    #[test]
    fn a_push_is_kept_up_to_its_bodys_header_however_its_key_is_named() {
        let named = |id, suffix| {
            crate::push_build::build_push_aliased(id, suffix, b"v")
                .expect("builds")
                .try_as_borrowed()
                .expect("a view")
                .encode_to_vec()
        };
        let mut longer = named(5, Some("/a"));
        assert_eq!(longer[1], 5, "the id");
        longer.splice(1..2, [0x85, 0x00]);
        for plain_push in [
            named(5, None),
            named(300, None),
            named(5, Some("/a")),
            named(300, Some("/a")),
            longer,
        ] {
            let front = plain_push.len() - 3;
            assert_eq!(plain_push[front..], [PUT, 1, b'v'], "the body");
            let mut extended = plain_push.clone();
            extended[0] |= EXT_FLAG_Z;
            // The QoS of the network's messages, one byte long.
            extended.splice(front..front, [0x21, 0x05]);
            for (wire, front) in [(&plain_push, front), (&extended, front + 2)] {
                let kept = kept_of(wire).expect("kept");
                assert_eq!(
                    kept.bytes_at(kept.front_at, kept.front_len),
                    &wire[..front],
                    "{wire:x?}"
                );
                assert_repeats_as_read(&kept, wire);
            }
        }
    }

    /// A Push whose id is written longer than it may be is known up to its body's header. Red on an end
    /// of the key's naming told by the shortest id.
    #[test]
    fn a_push_is_known_by_its_own_writing_of_its_id() {
        let mut longer = put(b"v");
        assert_eq!(longer[1], 5, "the id");
        longer.splice(1..2, [0x85, 0x00]);
        let kept = kept_of(&longer).expect("kept");
        assert_eq!(usize::from(kept.front_len), longer.len() - 3);
        assert_repeats_as_read(&kept, &longer);
    }

    /// `wire` with `chain` as its own extensions, where its body lies `body` bytes from its end.
    fn extended(mut wire: Vec<u8>, body: usize, chain: &[u8]) -> Vec<u8> {
        let front = wire.len() - body;
        wire[0] |= EXT_FLAG_Z;
        wire.splice(front..front, chain.iter().copied());
        wire
    }

    /// The bytes of a Put of `v`, three of them its body, on the peer's id `id` with `text` behind it,
    /// or on `text` alone.
    fn named(id: ExprId, text: Option<&str>) -> Vec<u8> {
        match (id, text) {
            (0, Some(key)) => crate::push_build::build_push_literal(key, b"v"),
            _ => crate::push_build::build_push_aliased(id, text, b"v"),
        }
        .expect("builds")
        .try_as_borrowed()
        .expect("a view")
        .encode_to_vec()
    }

    /// A Push that says all but its key as the one kept says it names its key, however either is named
    /// and whether they carry extensions, and once the Push kept is told what that key is it is that
    /// Push: its record is a repeat on that key, and the one it was no longer is. Red on a key read
    /// where the last one lay, on extensions left out of the front or left where the longer key's lay,
    /// and on a key kept beside bytes that hold it.
    #[test]
    fn a_push_on_another_key_is_the_one_kept_under_that_key() {
        let long = "k".repeat(70);
        let keys = [
            (0, Some("demo/b"), "demo/b"),
            (5, None, "demo/five"),
            (300, None, "demo/other"),
            (300, Some("/a"), "demo/other/a"),
            (0, Some(long.as_str()), long.as_str()),
            (0, Some("d"), "d"),
        ];
        for chain in [&[][..], &[0x21, 0x05], &[0xA1, 0x15, 0x4B, 2, PUT, PUT]] {
            let wire = |id, text| match chain {
                [] => named(id, text),
                chain => extended(named(id, text), 3, chain),
            };
            for (id, text, key) in keys {
                for (next_id, next_text, next) in keys {
                    let first = wire(id, text);
                    let mut kept = RepeatedPush::new();
                    assert!(keep(&mut kept, &first, key));
                    let other = wire(next_id, next_text);
                    let rest = [other.as_slice(), &first].concat();
                    let (parts, front) = kept
                        .renamed_by(&rest, true, Priority::DataHigh)
                        .expect("the same but for the key");
                    assert_eq!(parts.id, next_id);
                    assert_eq!(parts.suffix, next_text);
                    assert_eq!(front, &other[..other.len() - 3]);
                    assert!(kept.rename(next, front));
                    assert_repeats_as_read(&kept, &other);
                    assert_eq!(kept.sample().keyexpr, next);
                    let same = first == other;
                    assert_eq!(kept.repeated_by(&first, true, Priority::DataHigh), same);
                    let holds = if next_id == 0 { 0 } else { next.len() };
                    let held = usize::from(kept.front_at + kept.front_len);
                    assert_eq!(held, holds + front.len(), "its key once");
                }
            }
        }
    }

    /// A Push that says another QoS than the one kept, or another extension, or one where that says
    /// none or none where it does, on a frame of another channel or priority, is no other key of it:
    /// nor is a record of another kind, one on an id of our own space, one cut in its front, or any
    /// while nothing is kept. Red on any of them left out of the compare.
    #[test]
    fn a_push_that_says_more_than_another_key_is_not_the_one_kept() {
        const QOS: &[u8] = &[0x21, 0x05];
        let (plain_other, first) = (named(7, None), named(5, None));
        let with = |chain: &[u8]| extended(plain_other.clone(), 3, chain);
        let on = |kept: &RepeatedPush, wire: &[u8]| {
            kept.renamed_by(wire, true, Priority::DataHigh).is_some()
        };
        assert!(!on(&RepeatedPush::new(), &plain_other), "nothing is kept");
        let kept = kept_of(&first).expect("kept");
        assert!(on(&kept, &plain_other), "CONTROL");
        assert!(!on(&kept, &with(QOS)), "a QoS where none was said");
        assert!(kept
            .renamed_by(&plain_other, false, Priority::DataHigh)
            .is_none());
        assert!(kept
            .renamed_by(&plain_other, true, Priority::Data)
            .is_none());
        for (at, flip) in [(0, SENDERS), (0, 0x01)] {
            let mut wire = plain_other.clone();
            wire[at] ^= flip;
            assert!(!on(&kept, &wire), "{wire:x?}");
        }
        let kept = kept_of(&extended(first, 3, QOS)).expect("kept");
        let other = with(QOS);
        assert!(on(&kept, &other), "CONTROL");
        assert!(!on(&kept, &plain_other), "no QoS where one was said");
        assert!(!on(&kept, &with(&[0x21, 0x06])), "another QoS");
        assert!(!on(&kept, &with(&[0xA1, 0x05, 0x0B])), "one more extension");
        for cut in 0..other.len() - 3 {
            assert!(!on(&kept, &other[..cut]), "cut at {cut}");
        }
    }

    /// The Push kept stands where another's key is longer than is kept, and where the key fits and its
    /// front behind it does not. Red on a room left half written.
    #[test]
    fn a_key_past_the_room_does_not_take_the_place_of_the_one_kept() {
        let first = named(5, None);
        let mut kept = kept_of(&first).expect("kept");
        let other = named(7, None);
        let front = &other[..other.len() - 3];
        for past in [KEPT_BYTES + 1, KEPT_BYTES, KEPT_BYTES - front.len() + 1] {
            assert!(!kept.rename(&"k".repeat(past), front), "{past}");
            assert_repeats_as_read(&kept, &first);
            assert_eq!(kept.sample().keyexpr, "demo/a");
        }
        assert!(
            kept.rename(&"k".repeat(KEPT_BYTES - front.len()), front),
            "CONTROL"
        );
    }

    /// A Push on an id of our own space is not kept: our own declarations name it, which no record
    /// of the link's changes. Red on one that keeps every id.
    #[test]
    fn a_put_on_an_id_of_our_own_space_is_not_kept() {
        let mut own = put(b"v");
        // The M flag of the header names the sender's space; without it, ours.
        own[0] ^= 0x40;
        assert!(!RepeatedPush::new().learn(&own, true, Priority::DataHigh));
    }
}

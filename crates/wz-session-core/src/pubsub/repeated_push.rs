// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A Push a link's reader was handed, kept to be known again by its bytes: the Pushes of one
//! publisher on one link differ in their time, their encoding and their payload alone, so one that
//! begins with the bytes another began with, up to its Put's header, is that one's sample with its
//! own of those (`docs/design/one-message-paths.md`, R1). The bytes say the Push's key as its peer
//! names it, its QoS, every extension it carries and which parts follow; what they do not say, and
//! whoever keeps one answers for, is what the peer names by an id, which its declarations alone
//! change, and who hears the key.

use core::num::NonZeroU32;

use sce_forge_runtime::codec::SceCursor;
use wz_codecs::encoding::EncodingView;
use wz_codecs::timestamp::TimestampView;
use wz_codecs::vle::zint_len;
use wz_codecs::wire_const::{FLAG_Z_PUT_E, FLAG_Z_PUT_T};

use crate::bounded::{BoundedVec, Static};
use crate::driver_loop::InPlaceRecord;
use crate::qos::Priority;
use crate::reliability::Reliability;
use crate::sample::QosLevel;
use crate::sample_kind::SampleKind;
use crate::sink::SampleRef;
use crate::wireexpr_resolve::ViewedParts;

/// The most bytes kept of a Push: those up to its Put's header, and its key where those do not hold
/// it. A Push that says more of itself is read each time.
const KEPT_BYTES: usize = 88;

/// Where the key lies in the bytes of a Push that names it whole: behind its header, the id that
/// says there is no other part of it, and its length, one byte each.
const KEY_AT: u8 = 3;

/// A Put's header with no flag: its message's id.
const PUT: u8 = 0x01;

/// The flags of a Put's header whose parts a repeat reads: the time and the encoding. Its
/// extensions say another thing each time, and what one says may keep a sample from its subscriber.
const READ_PARTS: u8 = FLAG_Z_PUT_T | FLAG_Z_PUT_E;

/// A Put one link's frame carried, kept to be known again by its bytes: the bytes up to its body's
/// header, and what the sample it was handed as said that every Push that begins with them says
/// the same. Kept in two steps, as its sample is made before its reader knows where its bytes end:
/// [`Self::note`], then [`Self::keep`].
pub struct RepeatedPush {
    /// The key and the bytes up to the Put's header, one room for both: the bytes behind the key,
    /// or, of a Push that names its key whole, those bytes alone, the key among them.
    room: BoundedVec<u8, KEPT_BYTES, Static>,
    /// Where the bytes up to the Put's header lie, that byte the last, and how many: none of them
    /// where nothing is kept.
    front_at: u8,
    front_len: u8,
    /// Where the key lies: whole characters of one `str`, as it was noted.
    key_at: u8,
    key_len: u8,
    /// How many bytes follow the header of the Push noted, whose bytes are not kept yet: a payload's
    /// length and more, so never none.
    noted: Option<NonZeroU32>,
    /// The flags of the Put's header, of [`READ_PARTS`] alone.
    parts: u8,
    /// The channel and the priority of the frame, which its sample says of it.
    reliable: bool,
    priority: Priority,
    /// What the Push noted said beside its key and what a repeat reads, which every Push that begins
    /// with its bytes says the same ([`says_no_more`]): the rest of its sample is empty.
    reliability: Reliability,
    qos: Option<QosLevel>,
    #[cfg(feature = "pubsub-ts-stack")]
    routed: bool,
    #[cfg(feature = "link-peer")]
    link_peer: Option<crate::session_zid::SessionZid>,
    #[cfg(feature = "alloc")]
    plain: bool,
}

impl Default for RepeatedPush {
    fn default() -> Self {
        Self::new()
    }
}

impl RepeatedPush {
    /// Nothing kept: no byte of the room of what would be is written.
    #[inline(always)]
    pub const fn new() -> Self {
        Self {
            room: BoundedVec::new_static(),
            front_at: 0,
            front_len: 0,
            key_at: 0,
            key_len: 0,
            noted: None,
            parts: 0,
            reliable: false,
            priority: Priority::DEFAULT,
            reliability: Reliability::BestEffort,
            qos: None,
            #[cfg(feature = "pubsub-ts-stack")]
            routed: false,
            #[cfg(feature = "link-peer")]
            link_peer: None,
            #[cfg(feature = "alloc")]
            plain: false,
        }
    }

    /// Keep nothing.
    pub fn forget(&mut self) {
        self.front_len = 0;
        self.noted = None;
    }

    /// The `len` bytes of the room from `at` on.
    #[inline(always)]
    fn bytes_at(&self, at: u8, len: u8) -> &[u8] {
        let at = usize::from(at);
        self.room
            .get(at..at.saturating_add(usize::from(len)))
            .unwrap_or_default()
    }

    /// The key of the Push kept or noted.
    #[inline(always)]
    fn key(&self) -> &str {
        // SAFETY: the bytes named are those of the one `str` [`Self::note`] wrote to the room's
        // start, or bytes [`Self::keep`] compared with all of them and found the same: whichever
        // writes the room names the key where it lies then, or names none of it.
        unsafe { core::str::from_utf8_unchecked(self.bytes_at(self.key_at, self.key_len)) }
    }

    /// Keep the Push `record` lends in the place of the one kept, once its bytes are told
    /// ([`Self::keep`]), `sample` what it is handed as: whether it may be, the one kept staying
    /// where it may not. Only a Put that says nothing of itself but its key, its QoS, its time, its
    /// encoding and its payload is kept, a link's, on a key its peer names: one with an attachment
    /// or a source says another each time, or may, and one on an id of our own space is read against
    /// our own declarations.
    pub fn note(&mut self, record: &InPlaceRecord<'_, '_>, sample: &SampleRef<'_>) -> bool {
        self.noted = None;
        let Some(push) = record.push_read() else {
            return false;
        };
        let key = ViewedParts::of(&push.keyexpr().body);
        let peers = record.sender() == 0 && (key.senders || key.id == 0);
        if !peers || sample.payload.is_empty() || sample.keyexpr.len() > KEPT_BYTES {
            return false;
        }
        let Some(follows) = says_no_more(sample)
            .then(|| bytes_after_header(push))
            .flatten()
            .and_then(|follows| u32::try_from(follows).ok())
            .and_then(NonZeroU32::new)
        else {
            return false;
        };
        self.forget();
        self.key_at = 0;
        self.key_len = 0;
        self.room.clear();
        let Ok(key_len) = u8::try_from(sample.keyexpr.len()) else {
            return false;
        };
        if self
            .room
            .extend_from_slice(sample.keyexpr.as_bytes())
            .is_err()
        {
            return false;
        }
        self.key_len = key_len;
        self.reliability = sample.reliability;
        self.qos = sample.qos;
        #[cfg(feature = "pubsub-ts-stack")]
        {
            self.routed = sample.routed;
        }
        #[cfg(feature = "link-peer")]
        {
            self.link_peer = sample.link_peer;
        }
        #[cfg(feature = "alloc")]
        {
            self.plain = sample.plain;
        }
        self.reliable = record.reliable();
        self.priority = record.priority();
        self.noted = Some(follows);
        true
    }

    /// The Push noted ([`Self::note`]) is `wire`, whole: whether it is kept. One whose parts are
    /// not written shortest, or that begins with more bytes than are kept, is not.
    pub fn keep(&mut self, wire: &[u8]) -> bool {
        let Some(front) = self
            .noted
            .take()
            .and_then(|follows| usize::try_from(follows.get()).ok())
            .and_then(|follows| front_of(wire, follows))
        else {
            return false;
        };
        let (Some(header), Ok(front_len)) = (front.last(), u8::try_from(front.len())) else {
            return false;
        };
        let holds_key = front
            .get(usize::from(KEY_AT)..)
            .is_some_and(|behind| behind.starts_with(self.key().as_bytes()));
        let (front_at, key_at) = if holds_key {
            self.room.clear();
            (0, KEY_AT)
        } else {
            (self.key_len, 0)
        };
        if self.room.extend_from_slice(front).is_err() {
            // The room may hold no byte of the key now.
            self.key_len = 0;
            return false;
        }
        self.front_at = front_at;
        self.front_len = front_len;
        self.key_at = key_at;
        self.parts = header & READ_PARTS;
        true
    }

    /// The Push kept as the records of one frame, of `reliable` and `priority`, are known by: `None`
    /// where nothing is kept, or the frame's channel or priority is not the one it was kept on.
    /// Asked once for a frame's records, which all share them.
    #[inline]
    pub fn on_frame(&self, reliable: bool, priority: Priority) -> Option<FrameRepeat<'_>> {
        if self.front_len == 0 || self.reliable != reliable || self.priority != priority {
            return None;
        }
        Some(FrameRepeat {
            front: self.bytes_at(self.front_at, self.front_len),
            parts: self.parts,
        })
    }

    /// The sample of the Push kept, which says nothing yet of what each that repeats it says of its
    /// own ([`FrameRepeat::behind`]).
    #[inline]
    pub fn sample(&self) -> SampleRef<'_> {
        let mut sample = SampleRef::new(self.key(), &[], SampleKind::Put, self.reliability);
        sample.qos = self.qos;
        #[cfg(feature = "pubsub-ts-stack")]
        {
            sample.routed = self.routed;
        }
        #[cfg(feature = "link-peer")]
        {
            sample.link_peer = self.link_peer;
        }
        #[cfg(feature = "alloc")]
        {
            sample.plain = self.plain;
        }
        sample
    }
}

/// What a record that repeats a Push kept says of its own: what follows its Put's header.
struct Repeat<'f> {
    payload: &'f [u8],
    /// The time and the id of the clock that gave it, where the header says one follows.
    timestamp: Option<(u64, &'f [u8])>,
    /// The encoding's packed id and its schema, where the header says one follows.
    encoding: Option<(u32, Option<&'f [u8]>)>,
}

/// A Push kept, as the records of a frame it may repeat are known by ([`RepeatedPush::on_frame`]).
#[derive(Clone, Copy)]
pub struct FrameRepeat<'k> {
    /// The bytes up to the Put's header, never none.
    front: &'k [u8],
    /// The flags of that header, of [`READ_PARTS`] alone.
    parts: u8,
}

impl FrameRepeat<'_> {
    /// Whether the records known by this say nothing of their own but their payload.
    #[inline(always)]
    pub fn says_payload_alone(&self) -> bool {
        self.parts == 0
    }

    /// Whether the record at the front of `rest` is the Push kept, whatever it says of its own.
    #[inline]
    pub fn begins(&self, rest: &[u8]) -> bool {
        rest.starts_with(self.front)
    }

    /// Write what the record at the front of `rest` says of its own to `sample`, the sample of the
    /// Push kept ([`RepeatedPush::sample`]), which the record [begins](Self::begins) as: the bytes
    /// of `rest` after the record, and `None` where what follows its Put's header is no whole read
    /// of it.
    #[inline]
    pub fn behind<'s, 'f: 's>(
        &self,
        rest: &'f [u8],
        sample: &mut SampleRef<'s>,
    ) -> Option<&'f [u8]> {
        let after = rest.get(self.front.len()..)?;
        if self.says_payload_alone() {
            let (payload, behind) = payload_at(after)?;
            sample.payload = payload;
            return Some(behind);
        }
        let (read, behind) = read_parts(self.parts, after)?;
        sample.payload = read.payload;
        #[cfg(feature = "pubsub-timestamp")]
        {
            sample.timestamp = read.timestamp;
        }
        #[cfg(feature = "pubsub-encoding")]
        {
            sample.encoding = read.encoding;
        }
        Some(behind)
    }

    /// The payload of the record at the front of `rest` and the bytes after the record, where it
    /// begins as the Push kept, one that [says its payload alone](Self::says_payload_alone).
    #[inline]
    pub fn payload<'f>(&self, rest: &'f [u8]) -> Option<(&'f [u8], &'f [u8])> {
        payload_at(rest.strip_prefix(self.front)?)
    }
}

/// The payload whose length is at the front of `after`, and the bytes after it.
#[inline(always)]
fn payload_at(after: &[u8]) -> Option<(&[u8], &[u8])> {
    let (len, width) = match *after.first()? {
        short if short < 0x80 => (usize::from(short), 1),
        _ => {
            let (len, width) = crate::vle::read_vle_u64(after)?;
            (usize::try_from(len).ok()?, width)
        }
    };
    after.get(width..)?.split_at_checked(len)
}

/// What follows a Put's header whose flags are `parts`, read by the readers of its parts the read
/// of a whole Put reads them by: a time or an encoding they refuse is no repeat's, and the walk
/// refuses its record.
fn read_parts(parts: u8, after: &[u8]) -> Option<(Repeat<'_>, &[u8])> {
    let mut cursor = SceCursor::new(after);
    let (timestamp, encoding) = cursor
        .read_frame(|reader| {
            let timestamp = (parts & FLAG_Z_PUT_T != 0).then(|| TimestampView::read(reader));
            let encoding = (parts & FLAG_Z_PUT_E != 0).then(|| EncodingView::read(reader));
            (timestamp, encoding)
        })
        .ok()?;
    let read = after.len().checked_sub(cursor.remaining())?;
    let (payload, behind) = payload_at(after.get(read..)?)?;
    let read = Repeat {
        payload,
        timestamp: timestamp.as_ref().map(time_of),
        encoding: encoding.as_ref().map(encoding_of),
    };
    Some((read, behind))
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

/// How many bytes follow the header of a Put that says `read` of its own, each number of them
/// written shortest.
fn bytes_of(read: &Repeat<'_>) -> usize {
    let run = |bytes: &[u8]| zint_len(bytes.len() as u64).saturating_add(bytes.len());
    let timestamp = read
        .timestamp
        .map_or(0, |(time, zid)| zint_len(time).saturating_add(run(zid)));
    let encoding = read.encoding.map_or(0, |(id, schema)| {
        zint_len(u64::from(id)).saturating_add(schema.map_or(0, run))
    });
    run(read.payload)
        .saturating_add(timestamp)
        .saturating_add(encoding)
}

/// [`bytes_of`] the Put `push` carries, `None` for one whose header says more than a repeat reads.
fn bytes_after_header(publication: crate::network_message::Publication<'_, '_>) -> Option<usize> {
    let push = match publication {
        crate::network_message::Publication::Push(push) => push,
        // A Request's bytes are no Push's.
        #[cfg(wz_request_publication)]
        crate::network_message::Publication::Request(_) => return None,
    };
    #[cfg(feature = "pubsub-put")]
    if let wz_codecs::push::PushViewVariant::CodecZenohMsgPut(put) = &push.view.body {
        use wz_codecs::msg_put::MsgPutExtensionsHas0x12;
        let MsgPutExtensionsHas0x12::NotHas0x12 { payload, .. } = &put.extensions_has_0x12 else {
            return None;
        };
        if put.header & !READ_PARTS != PUT {
            return None;
        }
        return Some(bytes_of(&Repeat {
            payload: payload.into_inner().as_slice(),
            timestamp: put.timestamp.as_option().map(time_of),
            encoding: put.encoding.as_option().map(encoding_of),
        }));
    }
    let _ = push;
    None
}

/// The bytes of the Push `wire` up to its Put's header, `follows` bytes of it after that byte;
/// `None` where that byte is no header a repeat is read after, or where what follows it reads as
/// other than that many bytes written shortest.
fn front_of(wire: &[u8], follows: usize) -> Option<&[u8]> {
    let front = wire.get(..wire.len().checked_sub(follows)?)?;
    if front.last()? & !READ_PARTS != PUT {
        return None;
    }
    let (read, behind) = read_parts(front.last()? & READ_PARTS, wire.get(front.len()..)?)?;
    (behind.is_empty() && bytes_of(&read) == follows).then_some(front)
}

/// Whether `sample` says nothing beside its key, what a repeat reads ([`Repeat`]) and what
/// [`RepeatedPush`] keeps of it, where every Push that begins with its bytes says the same.
fn says_no_more(sample: &SampleRef<'_>) -> bool {
    let plain = sample.kind == SampleKind::Put
        && sample.attachment.is_none()
        && sample.source_info.is_none();
    #[cfg(feature = "pubsub-ts-stack")]
    let plain = plain && sample.ts_stack.is_none();
    #[cfg(feature = "alloc")]
    let plain = plain && sample.payload_shared.is_none() && sample.frame.is_none();
    #[cfg(feature = "sample-verdict")]
    let plain = plain && sample.verdict.is_none();
    plain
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
    use crate::network_message::PushRead;
    use crate::reliability::Reliability;
    use alloc::vec::Vec;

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

    /// Note the Push `wire` as it is handed on `key` with `payload`.
    fn note(kept: &mut RepeatedPush, wire: &[u8], sample: &SampleRef<'_>) -> bool {
        let push = read(wire);
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Push(&push),
            true,
            7,
            Priority::DataHigh,
        );
        kept.note(&record, sample)
    }

    /// The sample of the record at the front of `rest` where it repeats the Push `kept` keeps as
    /// `frame`, and the bytes after the record. A record that says its payload alone is read by both
    /// readers, which answer the same.
    fn next_of<'s, 'f: 's>(
        kept: &'s RepeatedPush,
        frame: FrameRepeat<'_>,
        rest: &'f [u8],
    ) -> Option<(SampleRef<'s>, &'f [u8])> {
        let mut sample = kept.sample();
        let behind = frame
            .begins(rest)
            .then(|| frame.behind(rest, &mut sample))
            .flatten();
        if frame.says_payload_alone() {
            let alone = behind.map(|behind| (sample.payload, behind));
            assert_eq!(frame.payload(rest), alone);
        }
        behind.map(|behind| (sample, behind))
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
        assert!(note(&mut kept, &first, &plain(b"one")));
        assert!(
            read_at(&kept, &first, true, Priority::DataHigh).is_none(),
            "its bytes are not told yet"
        );
        assert!(kept.keep(&first));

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
        kept.forget();
        assert!(read_at(&kept, &first, true, Priority::DataHigh).is_none());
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
        assert!(note(&mut kept, &first, &plain(b"one")));
        assert!(kept.keep(&first));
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

    /// A repeat is handed with what the Push kept said beside its key and its payload, its
    /// reliability and its QoS, and nothing else of a sample. Red on a repeat that loses either, or
    /// that carries a part of a sample the kept Push did not say.
    #[test]
    fn a_repeat_says_what_its_kept_push_said_beside_its_key() {
        let first = put(b"one");
        let mut kept = RepeatedPush::new();
        let said = SampleRef {
            qos: Some(crate::sample::QosLevel { raw: 0x15 }),
            ..SampleRef::new("demo/q", b"one", SampleKind::Put, Reliability::BestEffort)
        };
        assert!(note(&mut kept, &first, &said));
        assert!(kept.keep(&first));
        let second = put(b"two");
        let (sample, _) = kept
            .on_frame(true, Priority::DataHigh)
            .and_then(|frame| next_of(&kept, frame, &second))
            .expect("the same Push");
        assert_eq!(sample.keyexpr, "demo/q");
        assert_eq!(sample.payload, b"two");
        assert!(sample.kind == SampleKind::Put);
        assert_eq!(sample.reliability, Reliability::BestEffort);
        assert_eq!(sample.qos.map(|qos| qos.raw), Some(0x15));
        assert!(sample.held.is_none() && sample.payload_cell.is_none());
        assert!(sample.encoding.is_none() && sample.timestamp.is_none());
        assert!(sample.attachment.is_none() && sample.source_info.is_none());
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

    /// The wire a sample says its time and its encoding by, off the read of the whole Push.
    fn said_of<'s>(
        push: &'s PushRead<'_>,
    ) -> (
        Option<(u64, &'s [u8])>,
        Option<(u32, Option<&'s [u8]>)>,
        &'s [u8],
    ) {
        let wz_codecs::push::PushViewVariant::CodecZenohMsgPut(put) = &push.view.body else {
            panic!("a Put");
        };
        let wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 { payload, .. } =
            &put.extensions_has_0x12
        else {
            panic!("a Put whose payload is one run");
        };
        (
            put.timestamp.as_option().map(time_of),
            put.encoding.as_option().map(encoding_of),
            payload.into_inner().as_slice(),
        )
    }

    /// A Put with a time, an encoding or both is known again by the bytes up to its Put's header,
    /// and says of its own what the read of the whole Push says: another time, another clock's id,
    /// another encoding with a schema or none, another payload. A Put that says another set of
    /// parts is not, nor one cut anywhere, nor one whose clock's id is longer than an id is. Red on
    /// a front kept past the header, on a part left out of the sample, and on a part read other
    /// than the Push's own read reads it.
    #[test]
    fn a_put_with_a_time_and_an_encoding_is_known_by_what_comes_before_them() {
        const TIME: &[u8] = &[0xAC, 0x02, 3, 7, 8, 9];
        const LATER: &[u8] = &[0xAD, 0x82, 0x01, 2, 1, 2];
        const SCHEMA: &[u8] = &[0x0D, 2, b'x', b'y'];
        const NO_SCHEMA: &[u8] = &[0x84, 0x01];
        let parts = [
            (FLAG_Z_PUT_T, Vec::from(TIME), Vec::from(LATER)),
            (FLAG_Z_PUT_E, Vec::from(SCHEMA), Vec::from(NO_SCHEMA)),
            (
                FLAG_Z_PUT_T | FLAG_Z_PUT_E,
                [TIME, NO_SCHEMA].concat(),
                [LATER, SCHEMA].concat(),
            ),
        ];
        for (flags, one, other) in &parts {
            let first = put_saying(*flags, one, b"one");
            let mut kept = RepeatedPush::new();
            assert!(note(&mut kept, &first, &plain(b"one")), "flags {flags:#x}");
            assert!(kept.keep(&first), "flags {flags:#x}");
            let frame = kept
                .on_frame(true, Priority::DataHigh)
                .expect("the frame it was kept on");
            assert!(!frame.says_payload_alone());
            for (said, payload) in [(one, &b"one"[..]), (other, &[5; 200]), (other, b"")] {
                let wire = put_saying(*flags, said, payload);
                let rest = [wire.as_slice(), &first].concat();
                let (sample, behind) = next_of(&kept, frame, &rest).expect("the same Push");
                assert_eq!(behind, first.as_slice());
                let whole = read(&wire);
                let (timestamp, encoding, whole_payload) = said_of(&whole);
                assert_eq!(whole_payload, payload, "CONTROL: the whole read");
                assert_eq!(sample.payload, payload);
                #[cfg(feature = "pubsub-timestamp")]
                assert_eq!(sample.timestamp, timestamp);
                #[cfg(feature = "pubsub-encoding")]
                assert_eq!(sample.encoding, encoding);
                let _ = (timestamp, encoding);
                for cut in 0..wire.len() {
                    assert!(
                        next_of(&kept, frame, &wire[..cut]).is_none(),
                        "cut at {cut}"
                    );
                }
            }
            assert!(
                next_of(&kept, frame, &put(b"one")).is_none(),
                "no part at all"
            );
            for (others, said, _) in &parts {
                if others != flags {
                    assert!(next_of(&kept, frame, &put_saying(*others, said, b"one")).is_none());
                }
            }
        }
        let first = put_saying(FLAG_Z_PUT_T, TIME, b"one");
        let mut kept = RepeatedPush::new();
        assert!(note(&mut kept, &first, &plain(b"one")) && kept.keep(&first));
        let long = [&[1, 17][..], &[7; 17]].concat();
        let frame = kept
            .on_frame(true, Priority::DataHigh)
            .expect("the frame it was kept on");
        assert!(next_of(&kept, frame, &put_saying(FLAG_Z_PUT_T, &long, b"one")).is_none());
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
        fn of(key: &str) -> SampleRef<'_> {
            SampleRef::new(key, b"one", SampleKind::Put, Reliability::Reliable)
        }
        let said = |key: &str, wire: &[u8], room: usize| {
            let mut kept = RepeatedPush::new();
            assert!(note(&mut kept, wire, &of(key)), "{key}");
            assert!(kept.keep(wire), "{key}");
            assert_eq!(kept.room.len(), room, "{key}");
            let frame = kept
                .on_frame(true, Priority::DataHigh)
                .expect("the frame it was kept on");
            let (sample, _) = next_of(&kept, frame, wire).expect("the same Push");
            assert_eq!(sample.keyexpr, key);
        };
        let long = "k".repeat(80);
        for key in ["demo/a", &long] {
            // The header, the id, the length, the key and the Put's header.
            said(key, &whole(key), key.len() + 4);
            // The key, then the header, the id and the Put's header.
            said(key, &put(b"one"), key.len() + 3);
        }
        // The tail of a key is no whole one, though it lies where one would.
        said("demo/a", &tail("a"), "demo/a".len() + 5);

        let most = "k".repeat(KEPT_BYTES);
        let mut kept = RepeatedPush::new();
        for wire in [whole(&most), put(b"one")] {
            assert!(note(&mut kept, &wire, &of(&most)));
            assert!(!kept.keep(&wire), "past the room");
            assert!(kept.on_frame(true, Priority::DataHigh).is_none());
            assert_eq!(kept.key(), "");
        }
    }

    /// What a Push kept takes of its link's records: its room and what is said of it, for each
    /// publisher a link's read keeps one of. Red on a second room or on words where bytes do.
    #[test]
    fn a_push_kept_takes_one_room_and_little_beside_it() {
        let beside = core::mem::size_of::<usize>() + 16;
        #[cfg(feature = "link-peer")]
        let beside = beside + core::mem::size_of::<Option<crate::session_zid::SessionZid>>();
        let kept = core::mem::size_of::<RepeatedPush>();
        assert!(
            kept <= (KEPT_BYTES + beside).next_multiple_of(core::mem::align_of::<RepeatedPush>()),
            "{kept} bytes"
        );
    }

    /// A Put with a part not written shortest is not kept, whichever part it is: its header cannot
    /// be told from its length. Red on a keep that takes the byte its count names for the header.
    #[test]
    fn a_put_whose_parts_are_not_written_shortest_is_not_kept() {
        for (flags, said) in [
            (FLAG_Z_PUT_T, &[0x85, 0x00, 1, 9][..]),
            (FLAG_Z_PUT_T, &[0x21, 0x81, 0x00, 9]),
            (FLAG_Z_PUT_E, &[0x84, 0x00]),
            (FLAG_Z_PUT_E, &[0x05, 0x81, 0x00, b's']),
        ] {
            let wire = put_saying(flags, said, b"v");
            let mut kept = RepeatedPush::new();
            assert!(note(&mut kept, &wire, &plain(b"v")), "{said:x?}");
            assert!(!kept.keep(&wire), "{said:x?}");
            assert!(kept.on_frame(true, Priority::DataHigh).is_none());
        }
    }

    /// A Put that says more than its key, its QoS, its time, its encoding and its payload is not
    /// kept, nor one whose key is past what is kept, one with no payload, one whose Put carries an
    /// extension, and one whose bytes are not those of the Push noted. Red on a note that takes any
    /// sample.
    #[test]
    fn a_put_that_says_more_than_a_repeat_reads_is_not_kept() {
        let wire = put(b"v");
        let mut kept = RepeatedPush::new();
        for said in [
            SampleRef {
                attachment: Some(b"a"),
                ..plain(b"v")
            },
            SampleRef {
                kind: SampleKind::Del,
                ..plain(b"v")
            },
            plain(b""),
        ] {
            assert!(!note(&mut kept, &wire, &said), "kept {:?}", said.kind);
            assert!(!kept.keep(&wire));
        }
        // An extension no reader of a sample knows, which its sample says nothing of.
        let extended = put_saying(wz_codecs::wire_const::FLAG_Z_PUT_Z, &[0x0B], b"v");
        assert!(!note(&mut kept, &extended, &plain(b"v")));
        let key = "k".repeat(KEPT_BYTES + 1);
        assert!(!note(
            &mut kept,
            &wire,
            &SampleRef {
                keyexpr: &key,
                ..plain(b"v")
            }
        ));
        assert!(note(&mut kept, &wire, &plain(b"v")), "CONTROL: a plain Put");
        assert!(!kept.keep(b"v"), "bytes that hold no Put's header");
        assert!(!kept.keep(&wire), "the note is spent");
        assert!(note(&mut kept, &wire, &plain(b"v")));
        assert!(kept.keep(&wire));
    }

    /// A Push on an id of our own space is not kept: our own declarations name it, which no record
    /// of the link's changes. Red on a note that keeps every id.
    #[test]
    fn a_put_on_an_id_of_our_own_space_is_not_kept() {
        let mut own = put(b"v");
        // The M flag of the header names the sender's space; without it, ours.
        own[0] ^= 0x40;
        let mut kept = RepeatedPush::new();
        assert!(!note(&mut kept, &own, &plain(b"v")));
    }
}

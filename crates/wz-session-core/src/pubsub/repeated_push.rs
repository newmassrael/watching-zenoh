// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A Push a link's reader was handed, kept to be known again by its bytes: the Pushes of one
//! publisher on one link differ in their payload alone, so one that begins with the bytes another
//! began with, up to the payload's length, is that one's sample with its own payload
//! (`docs/design/one-message-paths.md`, R1). The bytes say the Push's key as its peer names it, its
//! QoS and every extension it carries; what they do not say, and whoever keeps one answers for, is
//! what the peer names by an id, which its declarations alone change, and who hears the key.

use crate::bounded::{BoundedString, Static};
use crate::driver_loop::InPlaceRecord;
use crate::qos::Priority;
use crate::reliability::Reliability;
use crate::sample::QosLevel;
use crate::sample_kind::SampleKind;
use crate::sink::SampleRef;
use crate::wireexpr_resolve::ViewedParts;

/// The most bytes of a Push before its payload's length that are kept, and the most of its key: a
/// Push that says more of itself is read each time.
const KEPT_BYTES: usize = 80;

/// A plain Put one link's frame carried, kept to be known again by its bytes: the bytes before its
/// payload's length, and what the sample it was handed as said beside its key and its payload. Kept in two steps, as its
/// sample is made before its reader knows where its bytes end: [`Self::note`], then [`Self::keep`].
pub struct RepeatedPush {
    /// The bytes before the payload's length, `0` of them where nothing is kept.
    front: [u8; KEPT_BYTES],
    front_len: usize,
    /// The payload's length of the Push noted, whose bytes are not kept yet.
    noted: Option<usize>,
    /// The channel and the priority of the frame, which its sample says of it.
    reliable: bool,
    priority: Priority,
    key: BoundedString<KEPT_BYTES, Static>,
    /// What the Push noted said beside its key and its payload, which every Push that begins with
    /// its bytes says the same ([`says_no_more`]): the rest of its sample is empty.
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
    /// Nothing kept.
    pub const fn new() -> Self {
        Self {
            front: [0; KEPT_BYTES],
            front_len: 0,
            noted: None,
            reliable: false,
            priority: Priority::DEFAULT,
            key: BoundedString::new_static(),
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

    /// Keep the Push `record` lends in the place of the one kept, once its bytes are told
    /// ([`Self::keep`]), `sample` what it is handed as: whether it may be, the one kept staying
    /// where it may not. Only a Put that says
    /// nothing of itself but its key, its QoS and its payload is kept, a link's, on a key its peer
    /// names; a Put with a timestamp, an encoding, an attachment or a source says another each
    /// time, or may, and one on an id of our own space is read against our own declarations.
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
        if !says_no_more(sample) {
            return false;
        }
        self.forget();
        self.key.clear();
        if self.key.push_str(sample.keyexpr).is_err() {
            return false;
        }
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
        self.noted = Some(sample.payload.len());
        true
    }

    /// The Push noted ([`Self::note`]) is `wire`, whole: whether it is kept. One whose bytes do
    /// not end in its payload's length and its payload, or begin with more than are kept, is not.
    pub fn keep(&mut self, wire: &[u8]) -> bool {
        let Some(payload) = self.noted.take() else {
            return false;
        };
        let Some(front) = front_of(wire, payload) else {
            return false;
        };
        let Some(room) = self.front.get_mut(..front.len()) else {
            return false;
        };
        room.copy_from_slice(front);
        self.front_len = front.len();
        self.front_len != 0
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
            front: self.front.get(..self.front_len)?,
        })
    }

    /// The sample of the Push kept, its payload `payload`.
    #[inline]
    pub fn sample<'r>(&'r self, payload: &'r [u8]) -> SampleRef<'r> {
        let mut sample = SampleRef::new(
            self.key.as_str(),
            payload,
            SampleKind::Put,
            self.reliability,
        );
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

/// A Push kept, as the records of a frame it may repeat are known by ([`RepeatedPush::on_frame`]):
/// the bytes before its payload's length, never none.
#[derive(Clone, Copy)]
pub struct FrameRepeat<'k> {
    front: &'k [u8],
}

impl FrameRepeat<'_> {
    /// Whether the record at the front of `rest` is the Push kept, with whatever payload.
    #[inline]
    pub fn begins(&self, rest: &[u8]) -> bool {
        rest.starts_with(self.front)
    }

    /// The payload of the record at the front of `rest`, where it is the Push kept with another
    /// payload, and the bytes of `rest` after the record.
    #[inline]
    pub fn read<'f>(&self, rest: &'f [u8]) -> Option<(&'f [u8], &'f [u8])> {
        self.begins(rest).then(|| self.behind(rest)).flatten()
    }

    /// [`Self::read`] of a record that [begins](Self::begins) with the Push kept.
    #[inline]
    pub fn behind<'f>(&self, rest: &'f [u8]) -> Option<(&'f [u8], &'f [u8])> {
        let after = rest.get(self.front.len()..)?;
        let (len, width) = match *after.first()? {
            short if short < 0x80 => (usize::from(short), 1),
            _ => {
                let (len, width) = crate::vle::read_vle_u64(after)?;
                (usize::try_from(len).ok()?, width)
            }
        };
        after.get(width..)?.split_at_checked(len)
    }
}

/// The bytes of the Push `wire` before its payload's length, its payload being the last
/// `payload` bytes of it; `None` where the bytes before those are not that length as it is
/// written shortest.
fn front_of(wire: &[u8], payload: usize) -> Option<&[u8]> {
    let before = wire.get(..wire.len().checked_sub(payload)?)?;
    let len = u64::try_from(payload).ok()?;
    (1..=9usize).find_map(|width| {
        let at = before.len().checked_sub(width)?;
        let (front, length) = before.split_at_checked(at)?;
        (crate::vle::read_vle_u64(length) == Some((len, width))).then_some(front)
    })
}

/// Whether `sample` says nothing beside its key, its payload and what [`RepeatedPush`] keeps of it,
/// where every Push that begins with its bytes says the same: `false` for one that says more than
/// a plain Put does.
fn says_no_more(sample: &SampleRef<'_>) -> bool {
    let plain = sample.kind == SampleKind::Put
        && sample.encoding.is_none()
        && sample.timestamp.is_none()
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

    /// The payload of the record at the front of `rest` where it repeats the Push `kept` keeps, on
    /// a frame of `reliable` and `priority`, and how many bytes the record lies in.
    fn read_at<'f>(
        kept: &RepeatedPush,
        rest: &'f [u8],
        reliable: bool,
        priority: Priority,
    ) -> Option<(&'f [u8], usize)> {
        let (payload, after) = kept.on_frame(reliable, priority)?.read(rest)?;
        Some((payload, rest.len() - after.len()))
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
            let sample = kept.sample(read);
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
            let (read, after) = frame.read(rest).expect("a repeat");
            assert_eq!(read, payload);
            rest = after;
        }
        assert!(rest.is_empty(), "each record's bytes are left behind");
        assert!(frame.read(rest).is_none());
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
        let sample = kept.sample(b"two");
        assert_eq!(sample.keyexpr, "demo/q");
        assert_eq!(sample.payload, b"two");
        assert!(sample.kind == SampleKind::Put);
        assert_eq!(sample.reliability, Reliability::BestEffort);
        assert_eq!(sample.qos.map(|qos| qos.raw), Some(0x15));
        assert!(sample.held.is_none() && sample.payload_cell.is_none());
        assert!(sample.encoding.is_none() && sample.timestamp.is_none());
        assert!(sample.attachment.is_none() && sample.source_info.is_none());
    }

    /// A Put that says more than its key, its QoS and its payload is not kept, nor one whose key
    /// is past what is kept, one with no payload, and one whose bytes are not those of the Push
    /// noted. Red on a note that takes any sample.
    #[test]
    fn only_a_plain_put_is_kept() {
        let wire = put(b"v");
        let mut kept = RepeatedPush::new();
        for said in [
            SampleRef {
                timestamp: Some((1, &[1][..])),
                ..plain(b"v")
            },
            SampleRef {
                encoding: Some((1, None)),
                ..plain(b"v")
            },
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
        assert!(!kept.keep(b"v"), "bytes that end in no payload's length");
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

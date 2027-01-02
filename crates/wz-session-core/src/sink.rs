// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sample-delivery seam (the [`SampleRef`] record + `SampleSink` trait + the `alloc`-only
//! `BoxedSink` closure adapter) for the application-layer subscriber registries.
//!
//! Model B (statechart-event) callback architecture: a subscriber
//! registry dispatches matched samples through a Dependency-Inversion
//! seam rather than a hard-coded `Box<dyn FnMut>`, so one registry
//! implementation backs both profiles (ARCHITECTURE.md §2.4 static-first,
//! dynamic-opt-in):
//!
//! - **AP / `alloc` on** — `BoxedSink` wraps a heap closure; the
//!   registry stores a homogeneous `BoxedSink`, type-erasing arbitrary
//!   capturing closures via the heap (the §2.3-note dynamic-opt-in side).
//! - **MCU / `alloc` off** — the consumer (a hand-written app, or the
//!   SCE-Mesh / wz-standalone switchboard generator) supplies a closed
//!   `enum` whose variants route to codegen'd Worker producers /
//!   statechart `on_sample` ingress; each variant impls [`SampleSink`]
//!   with no heap. wz provides only the trait + the AP adapter; the no-heap
//!   sink is the consumer's (generated or hand-written) type.
//!
//! **Delivery currency = [`SampleRef`], a record of borrows.** Every producer (the owned
//! `crate::sample::Sample`, a plain `Put` of a received frame, a sample read in place, an
//! advanced cache's entry) makes one, and every consumer reads its fields: there is no accessor
//! trait to implement and no call through a vtable per field. [`deliver`](SampleSink::deliver)
//! takes `&SampleRef`, borrowed for the call, so delivery stays heap-free and copy-free.
//!
//! SCE-generated code never impls [`SampleSink`] directly either: a wz
//! adapter wraps the SCE-owned ingress handle and impls the trait over
//! it. `BoxedSink` (the closure case) is such an adapter. Statechart
//! injection, by contrast, does NOT go through a `SampleSink`: it is a
//! distinct inbound adapter that threads the engine ingress port rather
//! than storing an engine handle — see [`crate::switchboard`] (R311gh
//! supersedes the gc-1 `StatechartSink`-as-`SampleSink` shape).

#[cfg(feature = "alloc")]
use alloc::boxed::Box;

use crate::reliability::Reliability;
use crate::sample_kind::SampleKind;

/// The node a message came from, at the far end of its link or a member of its group, as the engine that
/// read it states it (`sample-link-peer`): held as one value by a sample and by every copy of it.
/// Built in every build, as a keeper of samples is; only a sample's field is the capability's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkPeer {
    /// The zid the link's handshake gave for the node, or its JOIN.
    pub zid: crate::session_zid::SessionZid,
    of: SenderOf,
    /// [`Self::untold_link`], in bytes that are aligned to none: as a word it takes each copy of the peer, and
    /// what holds one, a word more.
    untold: [u8; 4],
}

/// Where a [`LinkPeer`] stands to the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SenderOf {
    /// At the far end of a link.
    Link,
    /// There, and still to say that it told all ([`LinkPeer::until_it_ends`]).
    LinkThatEnds,
    /// A member of a group, which is at the end of no link.
    Group,
}

impl LinkPeer {
    /// The peer `zid`, with nothing of what it told.
    pub const fn told(zid: crate::session_zid::SessionZid) -> Self {
        Self::over(zid, 0)
    }

    /// The peer `zid` over the link `link` ([`Self::untold_link`]).
    pub const fn over(zid: crate::session_zid::SessionZid, link: u32) -> Self {
        Self {
            zid,
            of: SenderOf::Link,
            untold: link.to_ne_bytes(),
        }
    }

    /// The peer `zid` over a link whose node did not say that it told all, as one that counts no nodes says it:
    /// the session that hands the sample on states the count ([`SampleRef::stating_untold_link`]).
    pub const fn untold(zid: crate::session_zid::SessionZid) -> Self {
        Self::over(zid, 1)
    }

    /// The member `zid` of a group, which came as the node `came` of those the session came to reach
    /// ([`Self::untold_link`]): a member never says that it told all it declared.
    pub const fn member(zid: crate::session_zid::SessionZid, came: u32) -> Self {
        Self {
            of: SenderOf::Group,
            ..Self::over(zid, came)
        }
    }

    /// The same link's peer as one that says it once it told all, and had not as the message was read.
    pub const fn until_it_ends(self) -> Self {
        Self {
            of: SenderOf::LinkThatEnds,
            ..self
        }
    }

    /// Whether it is one [`Self::until_it_ends`] made.
    pub const fn ends(&self) -> bool {
        matches!(self.of, SenderOf::LinkThatEnds)
    }

    /// Which of the nodes the session came to reach that node is, by their count as the link came up, where it
    /// did not say, as the message was read, that it told all it declared as the link came up, so word of
    /// it may come behind the message. Zero where it did, where the engine does not say, and for a router,
    /// whose word of a node comes before what it passes on.
    pub const fn untold_link(&self) -> u32 {
        u32::from_ne_bytes(self.untold)
    }
}

/// The sample the session hands its subscribers, as one value: each part a borrow of where it
/// lies (the datagram a link lent, a rejoined message, the session's key arena, a frame of the
/// dispatch, an owned sample) or a value read off it. A producer makes one
/// (`Sample::record`, `PlainSample::record`, [`Self::new`] for loose bytes)
/// and a consumer reads its fields.
///
/// The timestamp and the encoding are held as their parts; a keeper that wants the owned hints
/// makes them from the parts (`Self::timestamp_hint`, `Self::encoding_hint`). QoS, the
/// attachment and the source identification are there on every profile that selects a storage
/// profile; the shared values a keeper takes a second reference to, and what a plain `Put` of a
/// frame says of itself, on the `alloc` profile.
#[derive(Clone, Copy)]
pub struct SampleRef<'a> {
    /// Resolved keyexpr literal.
    pub keyexpr: &'a str,
    /// The key of the session's key arena `keyexpr` is the whole text of, when the producer read
    /// it out of a row that keeps it there (a peer's alias with no suffix): a holder that keeps the
    /// sample past the call may hold the key's block
    /// ([`KeyRef::hold_apart`](crate::key_arena::KeyRef::hold_apart)) rather than copy the text.
    pub held: Option<&'a crate::key_arena::KeyRef>,
    /// Payload bytes. Empty for a Del sample.
    pub payload: &'a [u8],
    /// Where the receive buffer `payload` lies in is found, when it lies in one a holder that keeps
    /// the payload may take a share of rather than copy it; `None` for every other payload. One of
    /// no bytes may name one as well, of which its keeper has nothing to keep.
    pub payload_cell: Option<crate::byte_cells::PayloadCell<'a>>,
    /// Put vs Del discriminant.
    pub kind: SampleKind,
    /// Link-layer reliability classification of the carrying frame.
    pub reliability: Reliability,
    /// The packed encoding id and the schema's bytes, if an encoding is present (Put-only on the
    /// wire).
    pub encoding: Option<(u32, Option<&'a [u8]>)>,
    /// The NTP64 time word and the clock id's bytes, if a timestamp is present.
    pub timestamp: Option<(u64, &'a [u8])>,
    /// QoS level the message carried, if any.
    #[cfg(feature = "storage-profile")]
    pub qos: Option<crate::sample::QosLevel>,
    /// Body-level attachment, if present.
    #[cfg(feature = "storage-profile")]
    pub attachment: Option<&'a [u8]>,
    /// Body-level source identification, if present.
    #[cfg(feature = "storage-profile")]
    pub source_info: Option<crate::sample::SourceRef<'a>>,
    /// Whether the message came in over a link, and so was routed to this node, as against one
    /// this session published itself.
    #[cfg(feature = "pubsub-ts-stack")]
    pub routed: bool,
    /// The timestamp stack the message carried (Push extension `0x7`), if it was instrumented.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<&'a crate::ts_stack::TsStack>,
    /// The zid the handshake of the link the message came over gave for the node at the link's
    /// far end, when the engine that read the message states it: none for a message of this
    /// session's own, one a program made, and one whose engine states no link. Not the node a
    /// routed message names as its source (`source_info`): the link's peer is the node that
    /// forwarded it.
    #[cfg(feature = "sample-link-peer")]
    pub link_peer: Option<LinkPeer>,
    /// The storage `payload` lies in, when it lies in one a keeper may take a second reference to
    /// rather than copy the bytes out: the range of the frame a received sample arrived in.
    #[cfg(feature = "alloc")]
    pub payload_shared: Option<&'a crate::link::RxBytes>,
    /// The storage `attachment` lies in, as `payload_shared`.
    #[cfg(feature = "alloc")]
    pub attachment_shared: Option<&'a crate::link::RxBytes>,
    /// Whether the call the sample is handed in is the last that reads its payload ([`LastCall`]).
    /// `LastCall::Unsaid` is always right.
    #[cfg(feature = "transport-shm")]
    pub last_call: LastCall,
    /// The frame `payload` is a range of, when the producer names it rather than a shared value
    /// of the payload itself: a keeper takes its reference to that range
    /// ([`Self::payload_shared_owned`]), and a sample no one keeps makes none.
    #[cfg(feature = "alloc")]
    pub frame: Option<FrameRange<'a>>,
    /// Whether the producer said the frame it names is ONE run of bytes
    /// ([`crate::link::RxBytes::single_run_len`] is `Some` for it), so that the payload's
    /// slice boundaries are its length.
    #[cfg(feature = "alloc")]
    pub single_run: bool,
    /// Whether this sample's keyexpr is the keyexpr of the sample the caller delivered to the same
    /// callback in the call just before this one, as the caller says. A callback that keeps a copy
    /// of the last key may then leave it as it is. `false` is always right.
    #[cfg(feature = "alloc")]
    pub key_unchanged: bool,
    /// Whether this sample is a plain Put: kind `Put` and no attachment, timestamp, source info
    /// or encoding, so a callback that kept the fields of the sample before reads only what a
    /// plain Put still varies in ([`Self::plain_facts`]). `false` is always right.
    #[cfg(feature = "alloc")]
    pub plain: bool,
    /// The verdict the session's judge gave the sample ([`SampleJudge`]), the one every subscriber
    /// it is handed to reads; `None` for a sample no judge judged.
    #[cfg(feature = "sample-verdict")]
    pub verdict: Option<&'a crate::frame_verdict::Verdict>,
}

/// Whether the call a sample is handed in is the last that reads its payload. In the last call the
/// callee may have the storage let go of the producer's reference to a buffer of shared memory, and
/// whoever it hands the buffer to then holds it alone.
#[cfg(feature = "transport-shm")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LastCall {
    /// The producer says nothing: it, or a call after this one, may read the payload.
    #[default]
    Unsaid,
    /// The producer reads the payload no more once the last call is made, and this is not that call as
    /// far as its maker knows.
    ToCome,
    /// This call is the last: nothing reads the payload after it.
    Now,
}

#[cfg(feature = "transport-shm")]
impl LastCall {
    /// What the maker of the last call says in it: `Now` where the producer promised one, and nothing
    /// of a producer that did not.
    pub const fn made(self) -> Self {
        match self {
            Self::Unsaid => Self::Unsaid,
            Self::ToCome | Self::Now => Self::Now,
        }
    }
}

/// A session's judge of the samples it receives: asked once for each sample before the sample is
/// handed to any subscriber, so every subscriber its key reaches, a wildcard's and a literal's
/// alike, reads the one verdict, and a frame is never judged twice as two frames.
#[cfg(feature = "sample-verdict")]
pub trait SampleJudge: Send + Sync {
    /// The verdict on `sample`, or `None` for a sample the judge does not judge.
    fn judge(&self, sample: &SampleRef<'_>) -> Option<crate::frame_verdict::Verdict>;

    /// Hand `send` what the session puts for `payload` on `keyexpr`: the frame that protects
    /// it, on a key the judge protects, or `payload` as it is on any other. `send` is called
    /// once, unless the judge refuses the put, when nothing is handed to it. The frame lives for
    /// the call alone, and the judge's next frame on the key waits for `send` to return, so the
    /// frames go out in the order of their counters.
    fn protect(
        &self,
        keyexpr: &str,
        payload: &[u8],
        send: &mut dyn FnMut(&[u8]),
    ) -> Result<(), crate::frame_verdict::ProtectRefused>;
}

/// A holder's share of a judge is the judge: the program keeps one and hands the session the other.
#[cfg(all(feature = "sample-verdict", feature = "alloc"))]
impl<J: SampleJudge> SampleJudge for crate::kept::Shared<J> {
    fn judge(&self, sample: &SampleRef<'_>) -> Option<crate::frame_verdict::Verdict> {
        (**self).judge(sample)
    }

    fn protect(
        &self,
        keyexpr: &str,
        payload: &[u8],
        send: &mut dyn FnMut(&[u8]),
    ) -> Result<(), crate::frame_verdict::ProtectRefused> {
        (**self).protect(keyexpr, payload, send)
    }
}

/// The range of a received frame a payload is, as [`SampleRef::frame`] names it.
#[cfg(feature = "alloc")]
#[derive(Clone, Copy)]
pub struct FrameRange<'a> {
    /// The frame, whose storage a keeper takes a reference to.
    pub frame: &'a crate::link::RxBytes,
    /// Where the payload lies in `frame`, as `(start, end)`.
    pub range: (u32, u32),
}

#[cfg(feature = "rx-shared-bytes")]
impl<'a> FrameRange<'a> {
    /// The range of `frame` that `payload` is. `None` for an empty payload and for one that does not
    /// lie in `frame`.
    fn of(payload: &[u8], frame: &'a crate::link::RxBytes) -> Option<Self> {
        if payload.is_empty() {
            return None;
        }
        let bytes = frame.as_slice();
        let start = (payload.as_ptr() as usize).checked_sub(bytes.as_ptr() as usize)?;
        let end = start.checked_add(payload.len())?;
        if end > bytes.len() {
            return None;
        }
        Some(Self {
            frame,
            range: (u32::try_from(start).ok()?, u32::try_from(end).ok()?),
        })
    }
}

/// What [`SampleRef::plain_facts`] hands over for a plain Put.
#[cfg(feature = "alloc")]
pub struct PlainFacts {
    /// The QoS level the record carried, if any.
    pub qos: Option<crate::sample::QosLevel>,
    /// The link-layer reliability of the carrying frame.
    pub reliability: Reliability,
    /// The key is the key of the sample delivered just before ([`SampleRef::key_unchanged`]).
    pub key_unchanged: bool,
    /// The payload as a value the caller owns ([`SampleRef::payload_shared_owned`]).
    pub payload: crate::link::RxBytes,
    /// The payload's length when the caller was told it is ONE run, which is what makes its
    /// slice boundaries a single number; `None` when that is not known.
    pub single_run_len: Option<usize>,
}

impl<'a> SampleRef<'a> {
    /// A sample of `kind` on `keyexpr` with `payload`, carrying nothing else.
    pub const fn new(
        keyexpr: &'a str,
        payload: &'a [u8],
        kind: SampleKind,
        reliability: Reliability,
    ) -> Self {
        Self {
            keyexpr,
            held: None,
            payload,
            payload_cell: None,
            kind,
            reliability,
            encoding: None,
            timestamp: None,
            #[cfg(feature = "storage-profile")]
            qos: None,
            #[cfg(feature = "storage-profile")]
            attachment: None,
            #[cfg(feature = "storage-profile")]
            source_info: None,
            #[cfg(feature = "pubsub-ts-stack")]
            routed: false,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            #[cfg(feature = "sample-link-peer")]
            link_peer: None,
            #[cfg(feature = "alloc")]
            payload_shared: None,
            #[cfg(feature = "alloc")]
            attachment_shared: None,
            #[cfg(feature = "transport-shm")]
            last_call: LastCall::Unsaid,
            #[cfg(feature = "alloc")]
            frame: None,
            #[cfg(feature = "alloc")]
            single_run: false,
            #[cfg(feature = "alloc")]
            key_unchanged: false,
            #[cfg(feature = "alloc")]
            plain: false,
            #[cfg(feature = "sample-verdict")]
            verdict: None,
        }
    }

    /// The same sample with its timestamp hidden and every other part as it is: what a subscriber
    /// that does not see timestamps is handed (`crate::timestamp_visibility`). The timestamp
    /// stack is not the timestamp, and stays.
    pub const fn without_timestamp(self) -> Self {
        Self {
            timestamp: None,
            ..self
        }
    }

    /// The same sample as one read out of `reply` and handed in the call that hands it: the last call
    /// that reads its payload where that is the reply's; the same sample in a build that says nothing
    /// of a last call.
    #[inline(always)]
    pub fn in_the_call_of(self, reply: &crate::reply_sink::ReplyRef<'_>) -> Self {
        #[cfg(feature = "transport-shm")]
        let this = Self {
            last_call: if reply.last_call {
                LastCall::Now
            } else {
                LastCall::Unsaid
            },
            ..self
        };
        #[cfg(not(feature = "transport-shm"))]
        let this = {
            let _ = reply;
            self
        };
        this
    }

    /// The node at the far end of the link the sample came over, as its engine states it: none
    /// where it states none, and in a build whose samples carry none (`sample-link-peer`). For a keeper
    /// of samples, which is built whether they carry one or not.
    pub const fn stated_link_peer(&self) -> Option<crate::session_zid::SessionZid> {
        #[cfg(feature = "sample-link-peer")]
        {
            match self.link_peer {
                Some(of) if !matches!(of.of, SenderOf::Group) => Some(of.zid),
                _ => None,
            }
        }
        #[cfg(not(feature = "sample-link-peer"))]
        {
            None
        }
    }

    /// The node the sample came from: the one [`Self::stated_link_peer`] names, or the member of a group that
    /// sent it, which is at the end of no link.
    pub const fn stated_sender(&self) -> Option<crate::session_zid::SessionZid> {
        #[cfg(feature = "sample-link-peer")]
        {
            match self.link_peer {
                Some(of) => Some(of.zid),
                None => None,
            }
        }
        #[cfg(not(feature = "sample-link-peer"))]
        {
            None
        }
    }

    /// The same sample as one that came over the link `link` ([`LinkPeer::untold_link`]), whose node may still
    /// declare what it held: unchanged where no link's peer is stated, and in a build whose samples carry
    /// none.
    pub const fn stating_untold_link(self, link: u32) -> Self {
        #[cfg(feature = "sample-link-peer")]
        {
            match self.link_peer {
                Some(of) => Self {
                    link_peer: Some(LinkPeer {
                        untold: link.to_ne_bytes(),
                        ..of
                    }),
                    ..self
                },
                None => self,
            }
        }
        #[cfg(not(feature = "sample-link-peer"))]
        {
            let _ = link;
            self
        }
    }

    /// The same sample as one that came over the link of `peer`, as [`Self::stated_link_peer`]
    /// answered it: unchanged in a build whose samples carry none.
    pub const fn stating_link_peer(self, peer: Option<crate::session_zid::SessionZid>) -> Self {
        self.stating_sender(match peer {
            Some(zid) => Some(LinkPeer::told(zid)),
            None => None,
        })
    }

    /// The same sample as one that `of` sent, a link's peer or a member of a group: unchanged in a build
    /// whose samples carry none.
    pub const fn stating_sender(self, of: Option<LinkPeer>) -> Self {
        #[cfg(feature = "sample-link-peer")]
        {
            Self {
                link_peer: of,
                ..self
            }
        }
        #[cfg(not(feature = "sample-link-peer"))]
        {
            let _ = of;
            self
        }
    }

    /// The link the message came over, where the node it reaches may still declare what it held as the link
    /// came up ([`LinkPeer::untold_link`]): zero in a build whose samples carry none of it.
    pub const fn stated_untold_link(&self) -> u32 {
        #[cfg(feature = "sample-link-peer")]
        {
            match self.link_peer {
                Some(of) => of.untold_link(),
                None => 0,
            }
        }
        #[cfg(not(feature = "sample-link-peer"))]
        {
            0
        }
    }

    /// Whether the node the message came from says it once it told all it declared, and had not as the
    /// message was read ([`LinkPeer::until_it_ends`]): word of what it holds may come behind the message
    /// whenever its link came up. Never in a build whose samples carry none of it.
    pub const fn stated_until_it_ends(&self) -> bool {
        #[cfg(feature = "sample-link-peer")]
        {
            match self.link_peer {
                Some(of) => of.ends(),
                None => false,
            }
        }
        #[cfg(not(feature = "sample-link-peer"))]
        {
            false
        }
    }

    /// What tells the sample from every other of its key ([`crate::message_name::MessageName`]).
    #[cfg(feature = "storage-profile")]
    pub fn name(&self) -> Option<crate::message_name::MessageName<'a>> {
        let source = self.source_info;
        crate::message_name::MessageName::of(self.timestamp, source, Some(self.payload))
    }

    /// The owned timestamp a keeper of the sample holds: the record's parts as a hint, or none for
    /// a sample that carried none or whose clock id does not fit one.
    #[cfg(feature = "alloc")]
    pub fn timestamp_hint(&self) -> Option<crate::sample::TimestampHint> {
        self.timestamp
            .and_then(|(time, zid)| crate::sample::TimestampHint::new(time, zid))
    }

    /// The owned encoding a keeper of the sample holds, made from the record's parts.
    #[cfg(feature = "alloc")]
    pub fn encoding_hint(&self) -> Option<crate::sample::EncodingHint> {
        self.encoding.map(crate::sample::EncodingHint::of)
    }

    /// The payload as a value the caller owns, a second reference to the storage it lies in: the
    /// shared value the record names, or the range of the frame it names. `None` for a payload
    /// of loose bytes, which a keeper copies.
    #[cfg(feature = "alloc")]
    pub fn payload_shared_owned(&self) -> Option<crate::link::RxBytes> {
        match (self.payload_shared, self.frame) {
            (Some(shared), _) => Some(shared.clone()),
            (None, Some(frame)) => frame
                .frame
                .subslice(frame.range.0 as usize..frame.range.1 as usize),
            (None, None) => None,
        }
    }

    /// This sample, its payload named as the range of `frame` it lies in ([`Self::frame`]), so a
    /// keeper takes a reference to that range ([`Self::payload_shared_owned`]) rather than copy
    /// the bytes. Unchanged for a sample that already names where its payload lies, an empty
    /// payload, and a payload that does not lie in `frame`.
    #[cfg(feature = "rx-shared-bytes")]
    pub fn in_frame(self, frame: &'a crate::link::RxBytes) -> Self {
        if self.payload_shared.is_some() || self.frame.is_some() {
            return self;
        }
        Self {
            frame: FrameRange::of(self.payload, frame),
            single_run: frame.single_run_len().is_some(),
            ..self
        }
    }

    /// Name this sample's payload as its range of `frame`, the frame its record lies in, in the place
    /// of the range it named: a sample written over the one of the record before it.
    // Of the builds that hand a repeated Push alone, its one caller: the frame's type is a link's,
    // which a build with no session profile has none of.
    #[cfg(all(
        feature = "storage-profile",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    ))]
    #[inline(always)]
    pub fn lie_in(&mut self, frame: crate::link::UnitFrame<'a>) {
        #[cfg(feature = "rx-shared-bytes")]
        {
            self.frame = frame.and_then(|frame| FrameRange::of(self.payload, frame));
            self.single_run = frame.is_some_and(|frame| frame.single_run_len().is_some());
        }
        #[cfg(not(feature = "rx-shared-bytes"))]
        let _ = frame;
    }

    /// For a plain Put ([`Self::plain`]), everything a callback that kept the sample before needs
    /// to take this one. `None` for a sample that is not a plain Put, or whose payload is not a
    /// shared value, and the caller then reads the fields.
    #[cfg(feature = "alloc")]
    pub fn plain_facts(&self) -> Option<PlainFacts> {
        if !self.plain {
            return None;
        }
        Some(PlainFacts {
            qos: self.qos,
            reliability: self.reliability,
            key_unchanged: self.key_unchanged,
            payload: self.payload_shared_owned()?,
            single_run_len: self
                .frame
                .filter(|_| self.single_run)
                .map(|frame| frame.range.1.saturating_sub(frame.range.0) as usize),
        })
    }
}

/// Sample-delivery sink: the Dependency-Inversion seam a subscriber
/// registry dispatches matched samples through. See the [module
/// docs](self) for the AP (`BoxedSink`) vs MCU (consumer-supplied
/// closed `enum`) backing contract.
pub trait SampleSink {
    /// Deliver one matched sample, borrowed for the duration of the call only.
    fn deliver(&mut self, sample: &SampleRef<'_>);

    /// Deliver one matched plain `Put` of a received frame
    /// ([`PlainSample`]). The default delivers its record; a sink that can keep what
    /// it needs of the sample as a range of the frame (a reference to the frame's
    /// storage, not a copy of the payload) overrides it, and then also
    /// [`Self::end_plain_frame`].
    #[cfg(feature = "alloc")]
    fn deliver_plain(&mut self, sample: &PlainSample<'_>) {
        self.deliver(&sample.record());
    }

    /// The frame whose plain `Put`s were just offered through [`Self::deliver_plain`]
    /// has no more records for this table: a sink that gathered them hands over what it
    /// has. Called on every sink of the table after each such frame, matched or not, so
    /// it must cost nothing when nothing was gathered.
    #[cfg(feature = "alloc")]
    fn end_plain_frame(&mut self) {}
}

/// How a table hands a matched subscriber row to the context it is delivered through: as a
/// shared reference where calls of the row may read it where it lies on another thread while the
/// table is held ([`Latched::READS_ROW_IN_PLACE`](crate::row_callback::Latched)), so the
/// dispatch never makes an exclusive reference to a row someone else reads, and exclusively where
/// only the holder of the table reaches the row.
pub enum RowAccess<'r, Row> {
    /// A row read where it lies by calls that may outlive the table's hold, and where the row that
    /// keeps it beside the latch its calls are counted on lies ([`RowPlace`]).
    InPlace(&'r Row, RowPlace<'r>),
    /// A row only the holder of the table reaches.
    Held(&'r mut Row),
}

impl<'r, Row> RowAccess<'r, Row> {
    /// The row, to read.
    pub fn row(&self) -> &Row {
        match self {
            Self::InPlace(row, _) => row,
            Self::Held(row) => row,
        }
    }

    /// The row to change, where the table holds it alone; `None` for a row read in place.
    pub fn held(self) -> Option<&'r mut Row> {
        match self {
            Self::InPlace(..) => None,
            Self::Held(row) => Some(row),
        }
    }

    /// Where the row that keeps the callback lies, for a row read in place; `None` for one the
    /// table holds alone, whose callback is called while held.
    pub fn place(&self) -> Option<RowPlace<'r>> {
        match self {
            Self::InPlace(_, place) => Some(*place),
            Self::Held(_) => None,
        }
    }
}

/// Where a row read in place lies whole ([`RowAccess::InPlace`]): the row that keeps the callback
/// handed beside the latch its calls are counted on
/// ([`Latched`](crate::row_callback::Latched)), so a delivery handed the callback alone may begin
/// a call on its row, which a call names by its place.
#[derive(Clone, Copy, Debug)]
pub struct RowPlace<'r>(core::ptr::NonNull<u8>, core::marker::PhantomData<&'r ()>);

impl<'r> RowPlace<'r> {
    /// The place of `row`, read in place for `'r`.
    pub(crate) fn of<R>(row: &'r R) -> Self {
        Self(
            core::ptr::NonNull::from(row).cast(),
            core::marker::PhantomData,
        )
    }

    /// The row the place names.
    ///
    /// # Safety
    ///
    /// `R` is the type of the row the place was made of: the latched callback of a row of the one
    /// table of entities of the tables that handed it (`SubscriberCallback` of their callbacks).
    pub unsafe fn row<R>(self) -> &'r R {
        // SAFETY: the caller's; the row is read in place, and lies there for `'r`.
        unsafe { self.0.cast::<R>().as_ref() }
    }
}

/// Where a row stands in the fan-out of one sample: the first row the sample is handed, or one after
/// it. Only the dispatch that hands a sample to its rows makes one, once for each sample
/// (`Self::begin`), and every delivery is handed one, so a context that gathers what it is handed
/// tells the rows of one sample from those of the next without comparing the samples, and no path
/// can hand a row a sample without saying which.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FanOut {
    first: bool,
}

impl FanOut {
    /// The turn of the first row a sample is handed.
    pub(crate) const fn begin() -> Self {
        Self { first: true }
    }

    /// The turn of a row after the first, of the same sample.
    pub(crate) const fn later() -> Self {
        Self { first: false }
    }

    /// Whether this is the first row the sample is handed.
    pub const fn is_first(self) -> bool {
        self.first
    }
}

/// What a matched subscriber row is delivered through: the context the dispatch is handed with
/// the sample, so a row holds its own facts and no reference to the state it is delivered into.
/// Each call names the row by the id its table gives it (`Id`), so what the context records of a
/// delivery names the row the table's own way and the row keeps no copy of its id.
///
/// `()` is the context of a row that delivers itself (`Row: SampleSink`), which the table holds
/// alone: the heap profile's closures and a node's closed sinks. A row read in place is delivered
/// by a context of its own, through the shared row; `()` hands it nothing, and no row type that
/// is read in place is a [`SampleSink`].
pub trait SampleDelivery<Row, Id> {
    /// Deliver one matched sample to `row`, the row `id`, at `turn` of the sample's fan-out. The
    /// sample is borrowed for the call.
    fn deliver(&mut self, id: Id, row: RowAccess<'_, Row>, sample: &SampleRef<'_>, turn: FanOut);

    /// Deliver one matched plain `Put` of a received frame ([`PlainSample`]); the default delivers
    /// its record. A context that overrides it to gather a frame's samples also overrides
    /// [`Self::end_plain_frame`].
    #[cfg(feature = "alloc")]
    fn deliver_plain(
        &mut self,
        id: Id,
        row: RowAccess<'_, Row>,
        sample: &PlainSample<'_>,
        turn: FanOut,
    ) {
        self.deliver(id, row, &sample.record(), turn);
    }

    /// The frame whose plain `Put`s were just offered has no more records for the table of
    /// `row`: called for every row after each such frame, matched or not, so it must cost nothing
    /// when nothing was gathered.
    #[cfg(feature = "alloc")]
    fn end_plain_frame(&mut self, id: Id, row: RowAccess<'_, Row>) {
        let _ = (id, row);
    }
}

impl<Row: SampleSink, Id> SampleDelivery<Row, Id> for () {
    fn deliver(&mut self, _id: Id, row: RowAccess<'_, Row>, sample: &SampleRef<'_>, _turn: FanOut) {
        if let Some(row) = row.held() {
            row.deliver(sample);
        }
    }

    #[cfg(feature = "alloc")]
    fn deliver_plain(
        &mut self,
        _id: Id,
        row: RowAccess<'_, Row>,
        sample: &PlainSample<'_>,
        _turn: FanOut,
    ) {
        if let Some(row) = row.held() {
            row.deliver_plain(sample);
        }
    }

    #[cfg(feature = "alloc")]
    fn end_plain_frame(&mut self, _id: Id, row: RowAccess<'_, Row>) {
        if let Some(row) = row.held() {
            row.end_plain_frame();
        }
    }
}

/// A plain `Put` of a received frame: the keyexpr resolved for it, and the payload a range of
/// the frame. Its record ([`Self::record`]) names the frame, so a subscriber that keeps the
/// sample takes a second reference to the frame's storage ([`SampleRef::payload_shared_owned`])
/// instead of copying the payload out; a sink that gathers a frame's samples reads
/// [`Self::frame`] and [`Self::payload_range`] and keeps those.
#[cfg(feature = "alloc")]
pub struct PlainSample<'s> {
    keyexpr: &'s str,
    frame: &'s crate::link::RxBytes,
    range: (u32, u32),
    reliability: Reliability,
    qos: Option<crate::sample::QosLevel>,
    repeats_previous: bool,
    key_unchanged: bool,
    single_run: bool,
}

#[cfg(feature = "alloc")]
impl<'s> PlainSample<'s> {
    /// The sample of the `range` of `frame`, on `keyexpr`.
    pub fn new(
        keyexpr: &'s str,
        frame: &'s crate::link::RxBytes,
        range: (u32, u32),
        reliability: Reliability,
        qos: Option<crate::sample::QosLevel>,
    ) -> Self {
        Self {
            keyexpr,
            frame,
            range,
            reliability,
            qos,
            repeats_previous: false,
            key_unchanged: false,
            single_run: false,
        }
    }

    /// Say that the frame this sample is a range of is ONE run of bytes
    /// ([`crate::link::RxBytes::single_run_len`] is `Some` for it), so that the payload, a
    /// range of it, is one run too and its slice boundaries are its length. A sink that
    /// delivers a whole frame's samples works it out once for the frame.
    #[must_use]
    pub fn with_single_run_frame(mut self) -> Self {
        self.single_run = true;
        self
    }

    /// Say that this sample's key is the key of the sample the caller handed to the same
    /// callback in the call just before this one ([`SampleRef::key_unchanged`]). A caller
    /// sets it only when that is so.
    #[must_use]
    pub fn with_unchanged_key(mut self) -> Self {
        self.key_unchanged = true;
        self
    }

    /// Say that this sample's key is the key of the sample offered just before it in the same
    /// frame, to every sink of the table alike. A caller sets it only when that is so, and a
    /// sink that keeps a list of keys may then reuse the entry it used for the sample before
    /// instead of looking the key up again.
    #[must_use]
    pub fn repeating_the_previous_key(mut self) -> Self {
        self.repeats_previous = true;
        self
    }

    /// Whether this sample's key is the previous sample's, as the caller said
    /// ([`Self::repeating_the_previous_key`]).
    pub fn repeats_previous_key(&self) -> bool {
        self.repeats_previous
    }

    /// The frame the sample arrived in, whose storage a sink may take a reference to.
    pub fn frame(&self) -> &'s crate::link::RxBytes {
        self.frame
    }

    /// Where the payload lies in [`Self::frame`], as `start..end`.
    pub fn payload_range(&self) -> core::ops::Range<usize> {
        self.range.0 as usize..self.range.1 as usize
    }

    /// The keyexpr resolved for the sample.
    pub fn keyexpr(&self) -> &'s str {
        self.keyexpr
    }

    /// The reliability of the frame the sample arrived in.
    pub fn reliability(&self) -> Reliability {
        self.reliability
    }

    /// The sample's QoS, when its message carried one.
    pub fn qos(&self) -> Option<crate::sample::QosLevel> {
        self.qos
    }

    /// The sample as a record: a plain `Put` with nothing beside its QoS, read off a link (so
    /// routed to this node), its payload named as the range of the frame.
    pub fn record(&self) -> SampleRef<'s> {
        SampleRef {
            qos: self.qos,
            #[cfg(feature = "pubsub-ts-stack")]
            routed: true,
            frame: Some(FrameRange {
                frame: self.frame,
                range: self.range,
            }),
            single_run: self.single_run,
            key_unchanged: self.key_unchanged,
            plain: true,
            ..SampleRef::new(
                self.keyexpr,
                self.frame
                    .as_slice()
                    .get(self.payload_range())
                    .unwrap_or_default(),
                SampleKind::Put,
                self.reliability,
            )
        }
    }
}

/// The closed sink of a node with no allocator: a function and the state it works on,
/// stored inline. Where `BoxedSink` erases the type of a capturing closure behind a
/// `Box`, this names it: the state is a field, the function is a plain `fn` that is
/// handed the state and the sample, so the registration stores nothing on the heap and
/// the registry that holds it is typed by `S`.
///
/// A node that makes one kind of registration (the admin node's one config-write
/// subscriber) types its table by this; one that makes several kinds writes the
/// closed `enum` this module's docs describe and implements [`SampleSink`] for it.
pub struct FnSink<S> {
    state: S,
    call: fn(&mut S, &SampleRef<'_>),
}

impl<S> FnSink<S> {
    /// A sink that calls `call` with `state` and each matched sample.
    pub const fn new(state: S, call: fn(&mut S, &SampleRef<'_>)) -> Self {
        Self { state, call }
    }
}

impl<S> SampleSink for FnSink<S> {
    fn deliver(&mut self, sample: &SampleRef<'_>) {
        (self.call)(&mut self.state, sample);
    }
}

/// AP / `alloc`-profile adapter: wraps an arbitrary capturing closure in
/// a heap `Box`, type-erasing it so a registry stores a homogeneous
/// `BoxedSink` list of differently-captured closures (the dynamic-opt-in
/// side, ARCHITECTURE.md §2.3 note / §2.4). No MCU counterpart — the
/// no-heap profile uses a consumer-supplied closed `enum` instead.
/// Heap closure type backing [`BoxedSink`]. Factored to a `type` per
/// `clippy::type_complexity` — the nested `&SampleRef` argument
/// pushes the inline `Box<dyn FnMut(...)>` over the complexity threshold.
#[cfg(feature = "alloc")]
type BoxedSampleFn = Box<dyn FnMut(&SampleRef<'_>) + Send + 'static>;

/// What a [`BoxedSink`] holds: the heap form of a [`SampleSink`], `Send` so the registry
/// that stores it can cross threads. A capturing closure is one (see
/// [`BoxedSink::new`]); a sink that gathers the plain `Put`s of a frame implements the
/// two plain methods itself ([`BoxedSink::from_frame_sink`]).
#[cfg(feature = "alloc")]
pub trait FrameSink: Send + 'static {
    /// [`SampleSink::deliver`].
    fn sample(&mut self, sample: &SampleRef<'_>);
    /// [`SampleSink::deliver_plain`]; the default delivers the sample's record as any other.
    fn plain(&mut self, sample: &PlainSample<'_>) {
        self.sample(&sample.record());
    }
    /// [`SampleSink::end_plain_frame`].
    fn plain_frame_end(&mut self) {}
}

/// A capturing closure as a [`FrameSink`]: every sample is a call of it.
#[cfg(feature = "alloc")]
struct ClosureSink(BoxedSampleFn);

#[cfg(feature = "alloc")]
impl FrameSink for ClosureSink {
    fn sample(&mut self, sample: &SampleRef<'_>) {
        (self.0)(sample)
    }
}

#[cfg(feature = "alloc")]
pub struct BoxedSink {
    inner: Box<dyn FrameSink>,
}

#[cfg(feature = "alloc")]
impl BoxedSink {
    /// Wrap a capturing closure as a heap-stored sink.
    pub fn new(callback: impl FnMut(&SampleRef<'_>) + Send + 'static) -> Self {
        Self {
            inner: Box::new(ClosureSink(Box::new(callback))),
        }
    }

    /// Store a sink that answers the plain-`Put` methods itself.
    pub fn from_frame_sink(sink: impl FrameSink) -> Self {
        Self {
            inner: Box::new(sink),
        }
    }
}

#[cfg(feature = "alloc")]
impl SampleSink for BoxedSink {
    fn deliver(&mut self, sample: &SampleRef<'_>) {
        self.inner.sample(sample)
    }

    fn deliver_plain(&mut self, sample: &PlainSample<'_>) {
        self.inner.plain(sample)
    }

    fn end_plain_frame(&mut self) {
        self.inner.plain_frame_end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record with every part a storage profile carries.
    #[cfg(feature = "alloc")]
    fn every<'a>(source: &'a crate::sample::SourceInfo, zid: &'a [u8]) -> SampleRef<'a> {
        SampleRef {
            qos: Some(crate::sample::QosLevel::from_raw(0x1a)),
            attachment: Some(&b"att"[..]),
            source_info: Some(source.view()),
            encoding: Some((3, Some(&b"sch"[..]))),
            timestamp: Some((7, zid)),
            ..SampleRef::new("demo/every", b"pay", SampleKind::Put, Reliability::Reliable)
        }
    }

    /// The bytes of a sample record in each form of the build, as `size_of` reads them on
    /// x86_64: the fields a storage profile, the timestamp stack and the link's peer each add (the
    /// timestamp stack needs the allocator, which selects a storage profile). A form whose record
    /// has to grow moves its number here, where the change is seen.
    #[cfg(target_pointer_width = "64")]
    const RECORD_BYTES: usize = match (
        cfg!(feature = "storage-profile"),
        cfg!(feature = "pubsub-ts-stack"),
        cfg!(feature = "sample-link-peer"),
    ) {
        (false, _, false) => 112,
        (false, _, true) => 128,
        (true, false, false) => 192,
        (true, true, false) => 200,
        (true, false, true) => 208,
        (true, true, true) => 224,
    } + VERDICT_BYTES;

    /// The pointer to the verdict a judged record carries, in the one form that keeps it.
    #[cfg(target_pointer_width = "64")]
    const VERDICT_BYTES: usize = if cfg!(feature = "sample-verdict") {
        8
    } else {
        0
    };

    /// A sample record is plain data no larger than its form's measured size: a copy of it is a
    /// copy of its parts. Turned red by a field that grows the record past its form's number, or
    /// one that gives it drop glue.
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn a_sample_record_is_plain_data_no_larger_than_its_forms_size() {
        const {
            assert!(
                core::mem::size_of::<SampleRef<'static>>() <= RECORD_BYTES,
                "a sample record grew past its form's number"
            );
            assert!(
                !core::mem::needs_drop::<SampleRef<'static>>(),
                "a sample record owns nothing to drop"
            );
        }
    }

    /// The maker of a last call says so to the producer that promised one alone. Turned red by a call
    /// said to be the last of a producer that reads the payload yet, whose buffer the callee would let
    /// go of.
    #[cfg(feature = "transport-shm")]
    #[test]
    fn a_last_call_is_said_of_a_promised_one_alone() {
        assert_eq!(LastCall::Unsaid.made(), LastCall::Unsaid);
        assert_eq!(LastCall::ToCome.made(), LastCall::Now);
        assert_eq!(LastCall::Now.made(), LastCall::Now);
        let made = SampleRef::new("demo/a", b"p", SampleKind::Put, Reliability::Reliable);
        assert_eq!(made.last_call, LastCall::Unsaid);
    }

    /// A record made from its parts carries no verdict: only a session's judge gives one. Turned
    /// red by a constructor that states a verdict.
    #[cfg(feature = "sample-verdict")]
    #[test]
    fn a_record_made_from_its_parts_carries_no_verdict() {
        let bare = SampleRef::new("k", b"", SampleKind::Put, Reliability::Reliable);
        assert!(bare.verdict.is_none());
        assert!(bare.without_timestamp().verdict.is_none());
    }

    /// The owned hints a keeper holds are made from the record's parts, and a record with no parts
    /// makes none. Turned red by a hint that drops a part or is made from nothing.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_records_owned_hints_are_made_from_its_parts() {
        let source = crate::sample::SourceInfo::new(&[0x51, 0x52], 9, 41);
        let zid = [0x22u8, 0x23];
        let sample = every(&source, &zid);
        assert_eq!(
            sample.timestamp_hint(),
            crate::sample::TimestampHint::new(7, &zid)
        );
        assert_eq!(
            sample.encoding_hint(),
            Some(crate::sample::EncodingHint {
                packed_id: 3,
                schema: Some(b"sch".to_vec()),
            })
        );
        let bare = SampleRef::new("k", b"", SampleKind::Put, Reliability::Reliable);
        assert!(bare.timestamp_hint().is_none() && bare.encoding_hint().is_none());
    }

    /// The sample with its timestamp hidden carries no timestamp, and every other part as the
    /// sample does. Turned red by a hidden sample that keeps the timestamp or drops another part
    /// with it.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_sample_without_its_timestamp_keeps_every_other_part() {
        let source = crate::sample::SourceInfo::new(&[0x51, 0x52], 9, 41);
        let zid = [0x22u8, 0x23];
        let sample = every(&source, &zid);
        let hidden = sample.without_timestamp();
        assert!(hidden.timestamp.is_none() && hidden.timestamp_hint().is_none());
        assert!(sample.timestamp.is_some());
        assert_eq!(
            (hidden.keyexpr, hidden.payload),
            (sample.keyexpr, sample.payload)
        );
        assert_eq!(
            (hidden.kind, hidden.reliability, hidden.qos),
            (sample.kind, sample.reliability, sample.qos)
        );
        assert_eq!(hidden.attachment, sample.attachment);
        assert_eq!(hidden.encoding, sample.encoding);
        assert_eq!(hidden.source_info, sample.source_info);
    }

    /// The record of an owned sample names the shared values the owned sample holds its payload and
    /// attachment in: the same values at the same address, so a holder takes a second reference
    /// to that storage and copies nothing. A record of loose bytes names none. Turned red by a
    /// record that names no shared value for a sample that has one, or one of its own.
    ///
    /// The owned sample holds lent storage, as a received one does: an owned `Vec` has no
    /// storage a second reference can share, and its clone is a copy.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_record_of_an_owned_sample_shares_its_payload_and_attachment() {
        let owned = crate::sample::Sample::new_put_shared(
            "demo/shared",
            crate::link::RxBytes::lend(std::vec![1u8, 2, 3]),
        )
        .with_attachment_shared(crate::link::RxBytes::lend(std::vec![4u8, 5]));
        let held_attachment = owned.attachment.as_ref().expect("an attachment");
        let sample = owned.record();
        for record in [sample, sample.without_timestamp()] {
            assert!(core::ptr::eq(
                record.payload_shared.expect("the payload's storage"),
                &owned.payload
            ));
            assert!(core::ptr::eq(
                record.attachment_shared.expect("the attachment's storage"),
                held_attachment
            ));
            let kept = record.payload_shared_owned().expect("a second reference");
            assert_eq!(kept.as_slice(), owned.payload.as_slice());
            // Without `rx-shared-bytes` a lent payload is owned, and a reference to it a copy.
            #[cfg(feature = "rx-shared-bytes")]
            assert_eq!(kept.as_slice().as_ptr(), owned.payload.as_slice().as_ptr());
        }
        let parts = SampleRef::new("k", b"p", SampleKind::Put, Reliability::Reliable);
        assert!(parts.payload_shared.is_none() && parts.attachment_shared.is_none());
        assert!(parts.payload_shared_owned().is_none());
    }

    /// A sample whose payload lies in a shared frame is named as its range of it, and the payload a
    /// keeper takes is a second reference to that range, not a copy. CONTROL: a payload that lies
    /// outside the frame, and an empty one, are named as no range, and a keeper copies them.
    /// Turned red by `SampleRef::in_frame` naming no range, the wrong one, or one of bytes
    /// outside the frame.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn a_payload_of_a_shared_frame_is_named_as_its_range_of_it() {
        let frame = crate::link::RxBytes::lend(b"..HELLO..".to_vec());
        let payload = frame.as_slice().get(2..7).expect("the payload's range");
        let sample = SampleRef::new("k", payload, SampleKind::Put, Reliability::Reliable);
        let placed = sample.in_frame(&frame);
        let range = placed.frame.map(|named| named.range);
        assert_eq!(range, Some((2, 7)), "named as its range of the frame");
        let kept = placed
            .payload_shared_owned()
            .expect("a reference to the range");
        assert_eq!(kept.as_slice(), b"HELLO");
        assert_eq!(kept.as_slice().as_ptr(), payload.as_ptr(), "not a copy");

        let elsewhere = SampleRef::new("k", b"HELLO", SampleKind::Put, Reliability::Reliable);
        assert!(
            elsewhere.in_frame(&frame).frame.is_none(),
            "CONTROL: bytes outside the frame are no range of it"
        );
        let empty = SampleRef::new("k", &[], SampleKind::Put, Reliability::Reliable);
        assert!(empty.in_frame(&frame).payload_shared_owned().is_none());
    }

    // A no-heap-style concrete sink: the shape an MCU consumer `enum`
    // variant takes. Impls `SampleSink` without `Box`, so it compiles +
    // runs on both the `alloc` and no-`alloc` profiles.
    #[derive(Default)]
    struct CountingSink {
        calls: u32,
        last_len: usize,
        last_key_len: usize,
        last_kind: SampleKind,
    }

    impl SampleSink for CountingSink {
        fn deliver(&mut self, sample: &SampleRef<'_>) {
            self.calls += 1;
            self.last_len = sample.payload.len();
            self.last_key_len = sample.keyexpr.len();
            self.last_kind = sample.kind;
        }
    }

    #[test]
    fn concrete_sink_reads_the_record() {
        let mut sink = CountingSink::default();
        sink.deliver(&SampleRef::new(
            "home/temp",
            b"21.5",
            SampleKind::Put,
            Reliability::Reliable,
        ));
        assert_eq!(sink.calls, 1);
        assert_eq!(sink.last_len, 4);
        assert_eq!(sink.last_key_len, 9);
        assert_eq!(sink.last_kind, SampleKind::Put);
    }

    /// The record of a plain sample is a routed plain Put whose payload is its range of the frame,
    /// and the owned payload a keeper takes is that range. Turned red by a record that reads
    /// another range, names no frame, or does not say it is plain.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_plain_samples_record_names_its_range_of_the_frame() {
        let frame = crate::link::RxBytes::from(b"..HELLO..".to_vec());
        let sample = PlainSample::new("k", &frame, (2, 7), Reliability::Reliable, None);
        let record = sample.record();
        assert_eq!((record.keyexpr, record.payload), ("k", &b"HELLO"[..]));
        assert_eq!(record.kind, SampleKind::Put);
        assert!(record.plain && record.payload_shared.is_none());
        #[cfg(feature = "pubsub-ts-stack")]
        assert!(record.routed, "read off a link");
        let kept = record.payload_shared_owned().expect("a range of the frame");
        assert_eq!(kept.as_slice(), b"HELLO");
    }

    /// The facts of a plain sample give what its fields give, and the payload's length as a single
    /// run only when the sample was told its frame is one; a record that is not a plain Put has
    /// none.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_plain_sample_answers_its_facts_in_one_call() {
        let frame = crate::link::RxBytes::from(b"..HELLO..".to_vec());
        let qos = Some(crate::sample::QosLevel::from_raw(0x1a));
        let plain = || PlainSample::new("k", &frame, (2, 7), Reliability::Reliable, qos);

        let told = plain()
            .with_unchanged_key()
            .with_single_run_frame()
            .record();
        let facts = told.plain_facts().expect("a plain sample has facts");
        assert_eq!(facts.qos, told.qos);
        assert_eq!(facts.reliability, told.reliability);
        assert!(facts.key_unchanged && told.key_unchanged);
        assert_eq!(facts.payload.as_slice(), b"HELLO");
        assert_eq!(facts.single_run_len, Some(5));

        let untold = plain().record();
        let facts = untold.plain_facts().expect("a plain sample has facts");
        assert!(!facts.key_unchanged);
        assert_eq!(facts.single_run_len, None, "not said to be one run");
        assert_eq!(facts.payload.as_slice(), b"HELLO");

        let loose = SampleRef::new("k", b"x", SampleKind::Put, Reliability::Reliable);
        assert!(loose.plain_facts().is_none());
    }

    /// A sink that does not gather a frame's samples is handed a plain sample's record by the
    /// default `deliver_plain`. Turned red by a default that hands nothing on.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_plain_sample_reaches_a_sink_that_reads_records() {
        let frame = crate::link::RxBytes::from(b"..HELLO..".to_vec());
        let mut sink = CountingSink::default();
        sink.deliver_plain(&PlainSample::new(
            "a/b",
            &frame,
            (2, 7),
            Reliability::Reliable,
            None,
        ));
        assert_eq!((sink.calls, sink.last_len, sink.last_key_len), (1, 5, 3));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn boxed_sink_dispatches_to_captured_closure() {
        use std::string::{String, ToString};
        use std::sync::{Arc, Mutex};
        use std::vec::Vec;

        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = Arc::clone(&seen);
        let mut sink = BoxedSink::new(move |sample: &SampleRef<'_>| {
            seen_cb.lock().unwrap().push(sample.keyexpr.to_string());
        });

        sink.deliver(&SampleRef::new(
            "a/b",
            b"",
            SampleKind::Del,
            Reliability::Reliable,
        ));
        sink.deliver(&SampleRef::new(
            "c/d",
            b"x",
            SampleKind::Put,
            Reliability::BestEffort,
        ));

        let got = seen.lock().unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], "a/b");
        assert_eq!(got[1], "c/d");
    }
}

#[cfg(all(test, feature = "sample-link-peer"))]
mod link_peer_tests {
    use super::*;
    use crate::reliability::Reliability;
    use crate::sample_kind::SampleKind;
    use crate::session_zid::SessionZid;

    fn node(last: u8) -> SessionZid {
        SessionZid::new(&[0xc7, last]).expect("a zid")
    }

    /// A sample carries the link's peer its engine states, keeps it when its timestamp is hidden,
    /// and carries none until one is stated.
    #[test]
    fn a_sample_carries_the_link_peer_its_engine_states() {
        let bare = SampleRef::new("a/b", b"p", SampleKind::Put, Reliability::Reliable);
        assert_eq!(bare.link_peer, None, "none until the engine states one");
        let linked = SampleRef {
            link_peer: Some(LinkPeer::told(node(6))),
            ..bare
        };
        assert_eq!(linked.link_peer, Some(LinkPeer::told(node(6))));
        assert_eq!(linked.without_timestamp().stated_link_peer(), Some(node(6)));
        assert_eq!(linked.stated_link_peer(), Some(node(6)));
        assert_eq!(
            bare.stating_link_peer(Some(node(6))).stated_link_peer(),
            Some(node(6))
        );
        assert_eq!(linked.stated_untold_link(), 0);
        assert_eq!(linked.stating_untold_link(7).stated_untold_link(), 7);
        assert_eq!(
            linked.stating_untold_link(7).stated_link_peer(),
            Some(node(6))
        );
        assert_eq!(
            bare.stating_untold_link(7).stated_untold_link(),
            0,
            "no peer, nothing untold"
        );
        assert_eq!(linked.stating_link_peer(None).link_peer, None);
    }

    /// A member of a group is the sender of its sample and no link's peer, whatever came of the sample
    /// since, and takes the sample no more room than a link's. Turned red by a reader that takes every
    /// sender for a link's peer, or by a copy that forgets which it was.
    #[test]
    fn a_member_of_a_group_is_a_sender_at_the_end_of_no_link() {
        let sample = SampleRef {
            link_peer: Some(LinkPeer::member(node(6), 7)),
            ..SampleRef::new("a/b", b"p", SampleKind::Put, Reliability::Reliable)
        };
        for (sample, came) in [(sample, 7), (sample.stating_untold_link(9), 9)] {
            assert_eq!(sample.stated_link_peer(), None);
            assert_eq!(sample.stated_sender(), Some(node(6)));
            assert_eq!(sample.stated_untold_link(), came);
        }
        let linked = sample.stating_link_peer(Some(node(6)));
        assert_eq!(linked.stated_sender(), linked.stated_link_peer());
        let again = linked.stating_sender(Some(LinkPeer::member(node(6), 7)));
        assert_eq!(again.stated_link_peer(), None);
        let untold = again.stating_sender(Some(LinkPeer::untold(node(6))));
        assert_eq!(untold.stated_link_peer(), Some(node(6)));
        assert_ne!(untold.stated_untold_link(), 0);
        assert!(!untold.stated_until_it_ends());
        let ends = untold.stating_sender(Some(LinkPeer::over(node(6), 7).until_it_ends()));
        assert_eq!(ends.stated_link_peer(), Some(node(6)));
        assert_eq!(ends.stated_untold_link(), 7);
        assert!(ends.stated_until_it_ends());
        assert_eq!(
            core::mem::size_of::<Option<LinkPeer>>(),
            core::mem::size_of::<LinkPeer>()
        );
    }

    /// A sample kept whole past its record names the link's peer the record stated, a Put and a
    /// Del alike, and none where the record stated none. Turned red by `Sample::from_record` or
    /// `Sample::record` leaving the peer behind.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_kept_sample_carries_the_link_peer_of_its_record() {
        use crate::sample::Sample;
        for kind in [SampleKind::Put, SampleKind::Del] {
            let bare = SampleRef::new("a/b", b"", kind, Reliability::Reliable);
            for peer in [Some(node(6)), None] {
                let stated = bare.stating_link_peer(peer);
                let kept = Sample::from_record(&stated);
                assert_eq!(kept.record().stated_link_peer(), peer, "{kind:?}");
                // A kept sample says what the live one said of its node, the link it may still tell over too.
                let kept = Sample::from_record(&stated.stating_untold_link(7));
                let link = if peer.is_some() { 7 } else { 0 };
                assert_eq!(kept.record().stated_untold_link(), link, "{kind:?}");
            }
        }
    }
}

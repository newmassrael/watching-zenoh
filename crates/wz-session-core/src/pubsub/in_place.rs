// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! ARCHITECTURE section 9.2 -- a Push delivered where its frame lies.
//!
//! The fixed-memory MCU profile's receive path (`drive::dispatch_datagram`,
//! `wz-runtime-coop`'s `rx-in-place`) decodes a Push record over the datagram
//! the link lends and hands it over as
//! [`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace)
//! instead of projecting it into
//! a boxed owned message. This module is the subscriber side of that: the
//! keyexpr is resolved without a `String`
//! ([`crate::wireexpr_resolve::resolve_viewed_parts_held_over`]), the payload, attachment and every
//! extension are read where they lie (the Push is read as its view, a few words
//! and the bytes its chains occupy), and the subscribers are handed a
//! sample over those bytes ([`SampleRef`]) through the same matcher
//! and the same sinks the owned path uses. A subscriber's contract was already
//! a view borrowed for the call ([`SampleDelivery::deliver`]), so no subscriber
//! changes; one that keeps the sample copies it
//! ([`Sample::from_record`](crate::sample::Sample::from_record)).
//!
//! What it delivers is what
//! [`SubscriberRegistry::dispatch_push`](crate::pubsub::SubscriberRegistry::dispatch_push)
//! delivers for the owned projection of the same record, field for field: the keyexpr by
//! the same resolution rule, the kind, the payload, the reliability, and under
//! the same features the QoS, attachment, source info, timestamp and encoding,
//! with the same self-echo rule. The two timestamp and encoding hints own heap
//! fields (a zid vector, a schema string), so they are built only when a
//! subscriber asks for them, once per delivery.
//!
//! Two kinds of Put are not represented lent and take the owned projection
//! instead, counted in [`InPlaceFallbacks`]: a Put whose payload is a list of
//! slices (joined or resolved into a buffer of its own by
//! `put_payload::collect_wire_payload`), and a Put whose resolved keyexpr is
//! longer than the buffer it is composed in, which only a fixed buffer refuses: a
//! fixed [`crate::wireexpr_resolve::KeyexprBuf`], or the row the bounded policies compose
//! in ([`crate::wireexpr_resolve::ComposeRoom`]). Each is still
//! delivered, as the copying path delivers it, where the build has that path; a build that
//! lends only (`rx-lent-only`) counts it and drops it.

// The view's own timestamp and encoding: they hold their lists inline, where the lent record's
// (`wz_codecs::lent`) are sized for the deployment's node.
use wz_codecs::encoding::Encoding;
use wz_codecs::timestamp::Timestamp;

use super::{InPlaceFallbacks, LocalSubscribers, PeerDelivery, PeerNaming, SubscriberPeer};
use crate::bounded::Storage;
use crate::driver_loop::{InPlaceRecord, OwedToProjection};
use crate::network_message::{Publication, PublicationBody};
use crate::reliability::Reliability;
use crate::sample::{QosLevel, SourceInfo};
use crate::sample_kind::SampleKind;
use crate::sink::{FanOut, SampleDelivery, SampleRef};
use crate::wireexpr_resolve::{
    resolve_viewed_parts_held_planned, resolve_viewed_parts_planned, ComposeRoom, KeyAt,
    KeyexprPastBound, KeyexprRow, ViewedParts,
};

/// The body-level fields of a Put or a Del read in place, before the keyexpr is
/// known: what `dispatch_push`'s body match projects, on the lent form.
///
/// `'s` is the delivery's borrow of the decoded record; `'f` is the frame's, in
/// which the codec's lent timestamp and encoding are invariant.
struct LentBody<'s, 'f> {
    kind: SampleKind,
    payload: &'s [u8],
    timestamp: Option<&'s Timestamp<'f>>,
    encoding: Option<&'s Encoding<'f>>,
    attachment: Option<&'s [u8]>,
    source_info: Option<SourceInfo>,
}

/// Why a Push read in place is delivered through its owned projection instead.
enum Fallback {
    /// Its payload is a list of slices. Only a Put has one.
    #[cfg(feature = "pubsub-put")]
    Sliced,
    /// Its keyexpr does not fit the bounded buffer.
    KeyexprPastBound,
    /// It carries a timestamp stack, which the delivering node adds to.
    #[cfg(feature = "pubsub-ts-stack")]
    Instrumented,
}

impl Fallback {
    /// Count this fallback in `counts`, by why.
    fn count_in(&self, counts: &mut InPlaceFallbacks) {
        let count = match self {
            #[cfg(feature = "pubsub-put")]
            Self::Sliced => &mut counts.sliced,
            Self::KeyexprPastBound => &mut counts.keyexpr_past_bound,
            #[cfg(feature = "pubsub-ts-stack")]
            Self::Instrumented => &mut counts.instrumented,
        };
        *count = count.saturating_add(1);
    }
}

/// What a Push the in-place receive path lent comes to before anyone is handed it
/// (`SubscriberPeer::lend_in_place`): the sample to hand to each subscriber its key reaches
/// from a peer; `None` for nothing to hand anyone (a record that is not a Push, a body or a key
/// the delivery drops, the session's own sample echoed back); [`OwedToProjection`] for a Push
/// the lent form does not represent, which its owned projection delivers.
pub type LentPush<'s> = Result<Option<SampleRef<'s>>, OwedToProjection>;

/// What a lent Push's sample borrows beside the frame and the peer's table: what the policy's
/// room keeps in the delivering call's frame ([`ComposeRoom::Frame`]), the buffer a key is
/// composed in or the hold of the session's room, and the source info read off the body. Held by
/// whoever hands the sample out, for as long as it does.
pub struct LentRoom<Q: Storage> {
    frame: <Q::Compose as ComposeRoom<Q::Keys>>::Frame,
    source_info: Option<SourceInfo>,
}

impl<Q: Storage> Default for LentRoom<Q> {
    fn default() -> Self {
        Self {
            frame: Default::default(),
            source_info: None,
        }
    }
}

/// What the read of one link keeps of its peer's naming for the Pushes it lends with nothing of
/// the session held ([`KeptNaming::lend`]): the key of the one id its peer declared that the
/// link's last such Push named, and the zid the self-echo rule compares, each copied out of the
/// peer's side by a lend made with the side held (`TableViewMut::lend_in_place_kept`). The
/// peer's aliases are written only by its link's own records, which the read that keeps this
/// reads in their order, so a copy holds until that read reads a record that is no Push, which
/// makes it forget the copy ([`Self::forget`]).
pub struct KeptNaming {
    /// Whether anything was kept since the read last forgot it.
    kept: bool,
    /// The id `key` is the peer's key of, `0` for none.
    id: crate::wire_id::ExprId,
    key: KeyexprRow,
    own_zid: super::OwnZid,
}

/// Why a Push is not lent over a [`KeptNaming`]: its key names what the copy does not hold, or
/// its body is one the lent form does not represent, so it is read with the peer's side held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotKept;

impl Default for KeptNaming {
    fn default() -> Self {
        Self::new()
    }
}

impl KeptNaming {
    /// Nothing kept.
    pub const fn new() -> Self {
        Self {
            kept: false,
            id: 0,
            key: KeyexprRow::new_static(),
            own_zid: super::OwnZid::NONE,
        }
    }

    /// Forget what was kept: the peer's naming may have changed since.
    pub fn forget(&mut self) {
        self.kept = false;
        self.id = 0;
    }

    /// The sample of the Push `record` lends, read over the frame and what this keeps of the
    /// peer's naming, the source info written into `source_info`: what the lend with the peer's
    /// side held answers for the frame's own literal and for the id this kept, `None` for what
    /// it drops. [`NotKept`] for every other form of key (a suffix, another id, our own space's,
    /// a member's of a group), for a body the lent form does not represent, and for any Push
    /// while nothing is kept.
    pub fn lend<'r, 'a: 'r>(
        &'r self,
        record: &InPlaceRecord<'a, '_>,
        source_info: &'r mut Option<SourceInfo>,
    ) -> Result<Option<SampleRef<'r>>, NotKept> {
        if !self.kept {
            return Err(NotKept);
        }
        let Some(push) = record.push_read() else {
            return Ok(None);
        };
        let origin = PushOrigin {
            reliability: Reliability::from_reliable_bool(record.reliable()),
            sender: record.sender(),
            #[cfg(all(feature = "alloc", feature = "pubsub-qos"))]
            qos: record.effective_qos(),
        };
        if origin.sender != 0 {
            return Err(NotKept);
        }
        // A fallback is counted by the lend with the side held, which reads the Push again.
        let Some(body) = lent_body_of(push).map_err(|_| NotKept)? else {
            return Ok(None);
        };
        let parts = ViewedParts::of(&push.keyexpr().body);
        let keyexpr: &'r str = if parts.id == 0 {
            match parts.suffix {
                Some(text) => text,
                // The empty keyexpr, dropped as the lend with the side held drops it.
                None => return Ok(None),
            }
        } else if parts.senders && parts.suffix.is_none() && parts.id == self.id {
            self.key.as_str()
        } else {
            return Err(NotKept);
        };
        // A payload of a shared frame is named as its range, which a keeper takes a share of.
        Ok(sample_of(
            body,
            keyexpr,
            None,
            origin,
            push,
            source_info,
            self.own_zid.held(),
        )
        .map(|sample| record.place_in_frame(sample)))
    }

    /// Keep what the lend of `record` with the peer's side held read of the side's naming,
    /// `own_zid` among it, where it lent `lent`: the zid, and of a Push that named its key by an
    /// id its peer declared, that id and the key. A lend that handed nothing keeps nothing.
    fn keep(
        &mut self,
        own_zid: super::OwnZid,
        record: &InPlaceRecord<'_, '_>,
        lent: &LentPush<'_>,
    ) {
        let (Ok(Some(sample)), Some(push)) = (lent, record.push_read()) else {
            return;
        };
        if record.sender() != 0 {
            return;
        }
        self.own_zid = own_zid;
        self.kept = true;
        let parts = ViewedParts::of(&push.keyexpr().body);
        if parts.senders && parts.id != 0 && parts.suffix.is_none() {
            self.key.clear();
            self.id = if self.key.push_str(sample.keyexpr).is_ok() {
                parts.id
            } else {
                0
            };
        }
    }
}

/// The body of `push` as a lent sample delivers it, `Ok(None)` for a body the
/// owned path drops too (an unknown body tag, or a kind this build does not
/// deliver), and the fallback for a Put whose payload is sliced.
///
/// The body's chain is not walked: its attachment and source info are the entries the body's view
/// kept as its read decoded the chain, which lie in the frame, so the bytes those fields hand out
/// stay there.
fn lent_body<'s, 'f>(push: Publication<'s, 'f>) -> Result<Option<LentBody<'s, 'f>>, Fallback> {
    match push.body() {
        #[cfg(feature = "pubsub-put")]
        PublicationBody::Put(put) => {
            let wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 { payload, .. } =
                &put.extensions_has_0x12
            else {
                return Err(Fallback::Sliced);
            };
            Ok(Some(LentBody {
                kind: SampleKind::Put,
                payload: payload.into_inner().as_slice(),
                #[cfg(feature = "pubsub-timestamp")]
                timestamp: put.timestamp.as_option(),
                #[cfg(not(feature = "pubsub-timestamp"))]
                timestamp: None,
                #[cfg(feature = "pubsub-encoding")]
                encoding: put.encoding.as_option(),
                #[cfg(not(feature = "pubsub-encoding"))]
                encoding: None,
                #[cfg(feature = "pubsub-attachment")]
                attachment: crate::attachment::decode_attachment_ext_in(
                    put.attachment.as_option(),
                    crate::attachment::ATTACHMENT_EXT_ID_PUSH,
                ),
                #[cfg(not(feature = "pubsub-attachment"))]
                attachment: None,
                #[cfg(feature = "pubsub-source-info")]
                source_info: crate::sample::extract_source_info_in(put.source_info.as_option()),
                #[cfg(not(feature = "pubsub-source-info"))]
                source_info: None,
            }))
        }
        #[cfg(feature = "pubsub-delete")]
        PublicationBody::Del(del) => {
            // A build that reads none of the Del's own fields reads only its kind.
            #[cfg(not(any(
                feature = "pubsub-timestamp",
                feature = "pubsub-attachment",
                feature = "pubsub-source-info"
            )))]
            let _ = del;
            Ok(Some(LentBody {
                kind: SampleKind::Del,
                payload: &[],
                #[cfg(feature = "pubsub-timestamp")]
                timestamp: del.timestamp.as_option(),
                #[cfg(not(feature = "pubsub-timestamp"))]
                timestamp: None,
                // Encoding is Put-only on the wire.
                encoding: None,
                #[cfg(feature = "pubsub-attachment")]
                attachment: crate::attachment::decode_attachment_ext_in(
                    del.attachment.as_option(),
                    crate::attachment::ATTACHMENT_EXT_ID_DEL,
                ),
                #[cfg(not(feature = "pubsub-attachment"))]
                attachment: None,
                #[cfg(feature = "pubsub-source-info")]
                source_info: crate::sample::extract_source_info_in(del.source_info.as_option()),
                #[cfg(not(feature = "pubsub-source-info"))]
                source_info: None,
            }))
        }
        // An unknown body tag is neither a confirmed Put nor a confirmed Del,
        // and a kind this build does not deliver is dropped, as the owned path
        // drops both.
        _ => Ok(None),
    }
}

/// [`lent_body`], and the fallback for a Push that carries a timestamp stack, which the
/// delivering node adds to: what every lend of a Push reads before its key. The Push's own chain
/// is not walked: what is read of it the view kept as its read decoded it.
fn lent_body_of<'s, 'f>(push: Publication<'s, 'f>) -> Result<Option<LentBody<'s, 'f>>, Fallback> {
    let body = lent_body(push)?;
    #[cfg(feature = "pubsub-ts-stack")]
    if body.is_some() && push.ts_stack() {
        return Err(Fallback::Instrumented);
    }
    Ok(body)
}

/// The sample of the Push `push` whose body is `body` and whose key is `keyexpr`, the key's
/// row of the key arena `held` where the key is one, the source info written into
/// `source_info`; `None` for the session's own sample echoed back, `own` being its zid.
fn sample_of<'s>(
    body: LentBody<'s, '_>,
    keyexpr: &'s str,
    held: Option<&'s crate::key_arena::KeyRef>,
    origin: PushOrigin,
    push: Publication<'s, '_>,
    source_info: &'s mut Option<SourceInfo>,
    own: Option<&[u8]>,
) -> Option<SampleRef<'s>> {
    let PushOrigin {
        reliability,
        sender: _,
        #[cfg(all(feature = "alloc", feature = "pubsub-qos"))]
            qos: effective_qos,
    } = origin;
    // The QoS the host's ingress gave the record, else the one its chain carries.
    #[cfg(all(feature = "alloc", feature = "pubsub-qos"))]
    let qos: Option<QosLevel> = effective_qos.or_else(|| crate::sample::extract_qos_in(push.qos()));
    #[cfg(all(not(feature = "alloc"), feature = "pubsub-qos"))]
    let qos: Option<QosLevel> = crate::sample::extract_qos_in(push.qos());
    #[cfg(not(feature = "pubsub-qos"))]
    let qos: Option<QosLevel> = {
        let _ = push;
        None
    };
    *source_info = body.source_info;
    let source_info: &'s Option<SourceInfo> = source_info;
    // Every field a range of the frame or a value read off it, valid for the delivery call. The
    // timestamp and the encoding are their parts: a keeper makes the owned hints of them. The
    // attachment and the payload are the link's, lent for the call: a subscriber
    // that keeps them copies them, as it does loose bytes.
    let sample = SampleRef {
        held,
        // The session's engine names the receive buffer the payload lies in, which the
        // session's tables do not know.
        payload_cell: None,
        qos,
        attachment: body.attachment,
        encoding: body.encoding.map(|encoding| {
            (
                encoding.packed_id,
                encoding
                    .schema
                    .as_option()
                    .map(|schema| schema.into_inner().as_slice()),
            )
        }),
        timestamp: body
            .timestamp
            .map(|ts| (ts.time, ts.zid.into_inner().as_slice())),
        source_info: source_info.as_ref(),
        // A message is read in place only off a link, so it was routed to this node.
        #[cfg(feature = "pubsub-ts-stack")]
        routed: true,
        // The session's tables do not know the face's peer: its engine states it.
        #[cfg(feature = "link-peer")]
        link_peer: None,
        // The payload and the attachment are the link's, lent for the call: none is a shared
        // value a keeper could take a reference to.
        #[cfg(feature = "alloc")]
        payload_shared: None,
        #[cfg(feature = "alloc")]
        attachment_shared: None,
        #[cfg(feature = "alloc")]
        frame: None,
        #[cfg(feature = "alloc")]
        key_unchanged: false,
        #[cfg(feature = "alloc")]
        plain: false,
        #[cfg(feature = "pubsub-ts-stack")]
        ts_stack: None,
        ..SampleRef::new(keyexpr, body.payload, body.kind, reliability)
    };
    // The self-echo rule of `dispatch_push`, on the same fields: a
    // wire-arrived sample whose source names this session is not fired.
    if let (Some(own), Some(info)) = (own, sample.source_info) {
        let prefix = info.zid_prefix();
        if !prefix.is_empty() && prefix == own {
            return None;
        }
    }
    Some(sample)
}

/// What its set lends of the peer's aliases and interests, to write: each operation lent the
/// set's key handle.
impl<'v, Q: Storage> crate::table_view::TableViewMut<'v, SubscriberPeer<Q>> {
    /// Lend a Push the in-place receive path read: the sample its subscribers are handed, over the
    /// frame, this side's table and `room`, for a caller that hands it to the subscribers itself
    /// (`SessionTables::pin_subscribers`). `subs` are the subscriptions the
    /// sample is delivered to, read for our own id space alone. What the sample borrows of this
    /// side (the peer's literal, the room a key is composed in) is written only by the reading of
    /// this peer's records, so it holds for as long as the caller reads no other.
    ///
    /// A Push the lent form does not represent is counted, as the dispatch counts it, and is
    /// [`OwedToProjection`]: the caller hands out its owned projection
    /// (`Self::project_in_place`).
    pub fn lend_in_place<'a: 'v, L: LocalSubscribers>(
        self,
        subs: &L,
        record: &InPlaceRecord<'a, '_>,
        room: &'v mut LentRoom<Q>,
    ) -> LentPush<'v> {
        let (table, lent) = self.into_lent();
        let keys = lent.keys();
        table.lend_in_place(keys, subs, record, room)
    }

    /// [`Self::lend_in_place`], the sample's key written into `key` wherever it does not lie in
    /// the frame: the sample borrows the frame, `room` and `key` alone, so whoever hands it out
    /// with the tables let go holds nothing of this side, which a holder of the tables may reach
    /// exclusively meanwhile. A key read out of a row of the key arena is copied too: the sample
    /// names no such key ([`SampleRef::held`]). `plan` is written what the delivery plan of a key the
    /// peer declared and the Push names by its id alone named as the Push was read
    /// ([`LocalSubscribers::read_plan`]), and `None` for any other.
    pub fn lend_in_place_apart<'r, 'a: 'r, L: LocalSubscribers>(
        self,
        subs: &L,
        record: &InPlaceRecord<'a, '_>,
        room: &'r mut LentRoom<Q>,
        key: &'r mut KeyexprRow,
        plan: &mut Option<crate::session_tables::Planned>,
    ) -> LentPush<'r> {
        let (table, lent) = self.into_lent();
        let keys = lent.keys();
        table.lend_in_place_apart(keys, subs, record, room, key, plan)
    }

    /// [`Self::lend_in_place_apart`], what the lend read of the peer's naming kept in `kept` for
    /// the Pushes of the same link lent after it with nothing of the session held
    /// ([`KeptNaming::lend`]).
    pub fn lend_in_place_kept<'r, 'a: 'r, L: LocalSubscribers>(
        self,
        subs: &L,
        record: &InPlaceRecord<'a, '_>,
        room: &'r mut LentRoom<Q>,
        key: &'r mut KeyexprRow,
        plan: &mut Option<crate::session_tables::Planned>,
        kept: &mut KeptNaming,
    ) -> LentPush<'r> {
        let (table, lent) = self.into_lent();
        let keys = lent.keys();
        let own_zid = table.naming.own_zid;
        let lent = table.lend_in_place_apart(keys, subs, record, room, key, plan);
        kept.keep(own_zid, record, &lent);
        lent
    }

    /// The owned projection of the Push `record` lends, which the lent form does not represent
    /// ([`OwedToProjection`]): the sample the copying receive delivers for it, owned, so whoever
    /// hands it out holds nothing of this side. `None` for a record that is no Push, one the
    /// projection drops, and every one in a build that lends only (`rx-lent-only`).
    #[cfg(feature = "alloc")]
    pub fn project_in_place<L: LocalSubscribers>(
        &mut self,
        subs: &L,
        record: &InPlaceRecord<'_, '_>,
    ) -> Option<crate::sample::Sample> {
        let (table, keys) = self.parts();
        table.project_in_place(keys, subs, record)
    }
}

impl<Q: Storage> SubscriberPeer<Q> {
    /// Deliver a Push the in-place receive path lent: the subscriber side of
    /// [`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace).
    /// See the module docs for what it delivers and what it hands to the owned
    /// projection.
    ///
    /// This is the sending peer's side, whose aliases the keyexpr resolves through and whose
    /// zid names a self-echo; `subs` are the subscriptions the Push is delivered to.
    ///
    /// One when the record is a Push no subscription took, as `SubscriberPeer::dispatch_record`
    /// counts it, else none.
    pub(super) fn dispatch_in_place<L: LocalSubscribers, X: SampleDelivery<L::Sink, L::RowId>>(
        &mut self,
        keys: &Q::Keys,
        subs: &mut L,
        cx: &mut X,
        record: &InPlaceRecord<'_, '_>,
    ) -> usize {
        // A lent Request or Response is the queryables' or the pending gets'.
        let Some(push) = record.push_read() else {
            return 0;
        };
        let reliability = Reliability::from_reliable_bool(record.reliable());
        let sender = record.sender();
        let origin = PushOrigin {
            reliability,
            sender,
            #[cfg(all(feature = "alloc", feature = "pubsub-qos"))]
            qos: record.effective_qos(),
        };
        match self.deliver_lent(keys, subs, cx, push, origin) {
            Ok(taken) => usize::from(!taken),
            // Each is counted; a build that lends only (`rx-lent-only`) delivers none of them.
            Err(why) => {
                why.count_in(&mut self.in_place_fallbacks);
                #[cfg(all(feature = "alloc", not(feature = "rx-lent-only")))]
                {
                    self.dispatch_owned_projection(keys, subs, cx, push, record)
                }
                #[cfg(not(all(feature = "alloc", not(feature = "rx-lent-only"))))]
                {
                    1
                }
            }
        }
    }

    /// Lend a Push the in-place receive path read: the sample its subscribers are handed, over the
    /// frame, this side's table and `room`, for a caller that hands it to the subscribers itself
    /// (`SessionTables::pin_subscribers`). `subs` are the subscriptions the
    /// sample is delivered to, read for our own id space alone. What the sample borrows of this
    /// side (the peer's literal, the room a key is composed in) is written only by the reading of
    /// this peer's records, so it holds for as long as the caller reads no other. `keys` is the
    /// handle the peer's tables keep their keys through, which the literal is read over.
    ///
    /// A Push the lent form does not represent is counted, as the dispatch counts it, and is
    /// [`OwedToProjection`]: the caller hands out its owned projection
    /// (`Self::project_in_place`).
    pub(crate) fn lend_in_place<'s, 'a: 's, L: LocalSubscribers>(
        &'s mut self,
        keys: &'s Q::Keys,
        subs: &L,
        record: &InPlaceRecord<'a, '_>,
        room: &'s mut LentRoom<Q>,
    ) -> LentPush<'s> {
        // A lent Request or Response is the queryables' or the pending gets'.
        let Some(push) = record.push_read() else {
            return Ok(None);
        };
        let reliability = Reliability::from_reliable_bool(record.reliable());
        let SubscriberPeer {
            naming,
            compose,
            in_place_fallbacks,
            ..
        } = self;
        Self::lend_sample(
            crate::table_view::TableView::new(naming, keys),
            compose,
            subs,
            push,
            &ViewedParts::of(&push.keyexpr().body),
            PushOrigin {
                reliability,
                sender: record.sender(),
                #[cfg(all(feature = "alloc", feature = "pubsub-qos"))]
                qos: record.effective_qos(),
            },
            room,
        )
        .map_err(|why| {
            why.count_in(in_place_fallbacks);
            OwedToProjection
        })
        // A payload of a shared frame is named as its range, which a keeper takes a share of.
        .map(|lent| lent.map(|(sample, _)| record.place_in_frame(sample)))
    }

    /// [`Self::lend_in_place`], the sample's key written into `key` wherever it does not lie in
    /// the frame (`TableViewMut::lend_in_place_apart`): the sample borrows nothing of this side.
    pub(crate) fn lend_in_place_apart<'r, 'a: 'r, L: LocalSubscribers>(
        &mut self,
        keys: &Q::Keys,
        subs: &L,
        record: &InPlaceRecord<'a, '_>,
        room: &'r mut LentRoom<Q>,
        key: &'r mut KeyexprRow,
        plan: &mut Option<crate::session_tables::Planned>,
    ) -> LentPush<'r> {
        // A lent Request or Response is the queryables' or the pending gets'.
        let Some(push) = record.push_read() else {
            return Ok(None);
        };
        let origin = PushOrigin {
            reliability: Reliability::from_reliable_bool(record.reliable()),
            sender: record.sender(),
            #[cfg(all(feature = "alloc", feature = "pubsub-qos"))]
            qos: record.effective_qos(),
        };
        let SubscriberPeer {
            naming,
            in_place_fallbacks,
            ..
        } = self;
        Self::lend_sample_apart(naming, keys, subs, push, origin, room, key)
            .map_err(|why| {
                why.count_in(in_place_fallbacks);
                OwedToProjection
            })
            // A payload of a shared frame is named as its range, which a keeper takes a share of.
            .map(|lent| {
                lent.map(|(sample, planned)| {
                    *plan = planned;
                    record.place_in_frame(sample)
                })
            })
    }

    /// The owned projection of the Push `record` lends, which the lent form does not represent
    /// ([`OwedToProjection`]): the sample the copying receive delivers for it, owned, so whoever
    /// hands it out holds nothing of this side. `None` for a record that is no Push, one the
    /// projection drops, and every one in a build that lends only (`rx-lent-only`).
    #[cfg(feature = "alloc")]
    pub(crate) fn project_in_place<L: LocalSubscribers>(
        &mut self,
        keys: &Q::Keys,
        subs: &L,
        record: &InPlaceRecord<'_, '_>,
    ) -> Option<crate::sample::Sample> {
        #[cfg(not(feature = "rx-lent-only"))]
        {
            let reliability = Reliability::from_reliable_bool(record.reliable());
            // The wire profile is unbounded (`Heap`, or the AP's shared frame ranges), so this
            // projection cannot refuse a Push its view read.
            let mut owned = record.push_read()?.owned()?;
            if let Some(qos) = record.effective_qos() {
                crate::declare_ext_qos::set_push_qos(&mut owned, qos).ok()?;
            }
            self.project_push(keys, subs, &owned, reliability, true, record.sender())
        }
        #[cfg(feature = "rx-lent-only")]
        {
            let _ = (keys, subs, record);
            None
        }
    }

    /// The lent delivery itself: nothing on the heap for a Put whose keyexpr
    /// fits, short of a timestamp or encoding hint a subscriber asks for. Whether a subscription
    /// took the Push; false for one dropped before any match.
    fn deliver_lent<L: LocalSubscribers, X: SampleDelivery<L::Sink, L::RowId>>(
        &mut self,
        keys: &Q::Keys,
        subs: &mut L,
        cx: &mut X,
        push: Publication<'_, '_>,
        origin: PushOrigin,
    ) -> Result<bool, Fallback> {
        let SubscriberPeer {
            naming,
            compose,
            class,
            face,
            ..
        } = self;
        let mut room = LentRoom::default();
        let parts = ViewedParts::of(&push.keyexpr().body);
        // The key and, for a key the peer declared and names by its id alone, its delivery plan,
        // found by the one lookup of the peer's table.
        let Some((sample, plan)) = Self::lend_sample(
            crate::table_view::TableView::new(naming, keys),
            compose,
            &*subs,
            push,
            &parts,
            origin,
            &mut room,
        )?
        else {
            return Ok(false);
        };
        // Through the key gate and, for a key of a closed set, the selection: the one delivery of
        // a message from a peer, as the copying receive takes it. The rows it reaches are handed
        // it in one fan-out, each told its turn.
        let mut turn = FanOut::begin();
        let reached = match plan {
            Some(plan) => {
                subs.deliver_from_peer_planned(sample.keyexpr, *class, *face, plan, |id, row| {
                    cx.deliver(id, row, &sample, turn);
                    turn = FanOut::later();
                })
            }
            None => subs.deliver_from_peer(
                sample.keyexpr,
                *class,
                PeerDelivery {
                    no_allocation: true,
                    face: *face,
                    ..PeerDelivery::default()
                },
                |id, row| {
                    cx.deliver(id, row, &sample, turn);
                    turn = FanOut::later();
                },
            ),
        };
        Ok(reached != 0)
    }

    /// The sample of `push`, over the frame, the peer's table (`naming`, lent its set's keys)
    /// and `room`, and the delivery plan of its key where the peer declared the key and the Push
    /// names it by its id alone; `None`
    /// for a Push the owned path drops too, or the session's own sample echoed back. A keyexpr
    /// that has to be composed is composed in the side's room (`compose`, [`Storage::Compose`]):
    /// a row inline in the table, or the session's room held in `room`, either refusing one past
    /// it; elsewhere `room`'s buffer. Handed the side's fields alone, so a caller counts a
    /// fallback in another.
    fn lend_sample<'s, L: LocalSubscribers>(
        naming: crate::table_view::TableView<'s, PeerNaming<Q>>,
        compose: &'s mut Q::Compose,
        subs: &L,
        push: Publication<'s, '_>,
        parts: &ViewedParts<'s>,
        origin: PushOrigin,
        room: &'s mut LentRoom<Q>,
    ) -> Result<Option<(SampleRef<'s>, Option<crate::session_tables::Planned>)>, Fallback> {
        let (naming, keys) = naming.parts();
        let Some(body) = lent_body_of(push)? else {
            return Ok(None);
        };
        // The keyexpr may be the peer table's own literal, so the table stays borrowed through
        // the delivery; the subscriptions are another value (`subs`). A composed keyexpr lies in
        // the side's room, a field apart from the table, or in `room`.
        let LentRoom { frame, source_info } = room;
        // Our own space is the table set the sample is delivered to: an `M=0` key is copied out
        // of it into the room before the delivery writes it.
        let (keyexpr, held, plan) = match resolve_viewed_parts_held_planned(
            parts,
            naming.spaces(keys).from_sender(origin.sender),
            subs.own_space().as_ref(),
            ComposeRoom::buffer(compose, keys, frame),
        ) {
            Ok(Some(resolved)) => resolved,
            // The empty keyexpr, or an id the space does not hold: dropped, as
            // the owned path drops it. A sliced Put never reaches here, so
            // there are no shared-memory slices to settle.
            Ok(None) => return Ok(None),
            Err(KeyexprPastBound) => return Err(Fallback::KeyexprPastBound),
        };
        let plan = plan.and_then(|plan| subs.read_plan(keyexpr, plan));
        Ok(sample_of(
            body,
            keyexpr,
            held,
            origin,
            push,
            source_info,
            naming.own_zid.held(),
        )
        .map(|sample| (sample, plan)))
    }

    /// [`Self::lend_sample`], its key written into `key` wherever it does not lie in the frame
    /// ([`crate::wireexpr_resolve::resolve_viewed_parts_copied`]): the sample borrows the frame,
    /// `room` and `key` and
    /// nothing of the peer's table, and names no key of the key arena ([`SampleRef::held`]); with
    /// it, the key's plan, where the lookup that found the key found one
    /// ([`resolve_viewed_parts_planned`]).
    fn lend_sample_apart<'r, L: LocalSubscribers>(
        naming: &PeerNaming<Q>,
        keys: &Q::Keys,
        subs: &L,
        push: Publication<'r, '_>,
        origin: PushOrigin,
        room: &'r mut LentRoom<Q>,
        key: &'r mut KeyexprRow,
    ) -> Result<Option<(SampleRef<'r>, Option<crate::session_tables::Planned>)>, Fallback> {
        let Some(body) = lent_body_of(push)? else {
            return Ok(None);
        };
        let parts = ViewedParts::of(&push.keyexpr().body);
        let (keyexpr, plan): (&'r str, _) = match resolve_viewed_parts_planned(
            &parts,
            naming.spaces(keys).from_sender(origin.sender),
            subs.own_space().as_ref(),
            &mut *key,
        ) {
            Ok(Some((KeyAt::Frame(text), plan))) => (text, plan),
            Ok(Some((KeyAt::Out, plan))) => {
                let key: &'r KeyexprRow = key;
                (key.as_str(), plan)
            }
            // Dropped, as `Self::lend_sample` drops it.
            Ok(None) => return Ok(None),
            Err(KeyexprPastBound) => return Err(Fallback::KeyexprPastBound),
        };
        let plan = plan.and_then(|plan| subs.read_plan(keyexpr, plan));
        Ok(sample_of(
            body,
            keyexpr,
            None,
            origin,
            push,
            &mut room.source_info,
            naming.own_zid.held(),
        )
        .map(|sample| (sample, plan)))
    }

    /// The fallback: the owned projection of `push`, the Push `record` lends, delivered by the
    /// path the copying receive takes ([`Self::dispatch_push`]) with the reliability, sender and
    /// QoS the record carries, so a Put the lent form cannot represent is delivered exactly as it
    /// always was. One when no subscription took it, as there.
    #[cfg(all(feature = "alloc", not(feature = "rx-lent-only")))]
    fn dispatch_owned_projection<L: LocalSubscribers, X: SampleDelivery<L::Sink, L::RowId>>(
        &mut self,
        keys: &Q::Keys,
        subs: &mut L,
        cx: &mut X,
        push: Publication<'_, '_>,
        record: &InPlaceRecord<'_, '_>,
    ) -> usize {
        // The wire profile is unbounded (`Heap`, or the AP's shared frame
        // ranges), so this projection cannot refuse a Push its view read.
        let Some(mut owned) = push.owned() else {
            return 1;
        };
        // The projection is delivered with the QoS the host's ingress gave the record.
        if let Some(qos) = record.effective_qos() {
            if crate::declare_ext_qos::set_push_qos(&mut owned, qos).is_err() {
                return 1;
            }
        }
        let reliability = Reliability::from_reliable_bool(record.reliable());
        self.dispatch_push(keys, subs, cx, &owned, reliability, record.sender())
    }
}

// The lent delivery against the owned one on the same record: every field a
// subscriber can read off the `SampleRef` must be the same, the fallbacks must
// deliver what the copying path delivers and be counted, and the self-echo rule
// must hold on both. The allocation count of the path is the lwIP harness's
// (`wz-session-lwip/tests/rx_frame_allocations.rs`), which runs it end to end.
// A Push is lent only by a build that reads one off the wire (`rx-push`).
#[cfg(all(test, feature = "alloc", feature = "pubsub-put", feature = "rx-push"))]
mod tests {
    use super::*;
    use crate::locality::Locality;
    use crate::network_message::NetworkMessage;
    use crate::network_message::PushRead;
    use crate::pubsub::InPlaceFallbacks;
    use crate::sample::{EncodingHint, TimestampHint};
    use crate::sink::BoxedSink;
    use crate::sink::SampleRef;
    use alloc::boxed::Box;
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;
    use sce_forge_runtime::codec::SceCursor;
    use std::sync::{Arc, Mutex};
    use wz_codecs::lent::{Push, PushVariant};

    /// The registry over the AP's closure sink, which records what it is handed.
    type SubscriberRegistry = crate::pubsub::SubscriberRegistry<BoxedSink>;

    /// Everything a subscriber can read through the view, as owned values.
    #[derive(Debug, Clone, PartialEq)]
    struct Seen {
        keyexpr: String,
        payload: Vec<u8>,
        kind: SampleKind,
        reliability: Reliability,
        qos: Option<QosLevel>,
        attachment: Option<Vec<u8>>,
        timestamp: Option<TimestampHint>,
        encoding: Option<EncodingHint>,
        source_info: Option<SourceInfo>,
        #[cfg(feature = "pubsub-ts-stack")]
        ts_stack: Option<crate::ts_stack::TsStack>,
        #[cfg(feature = "pubsub-ts-stack")]
        routed: bool,
    }

    fn recording(pattern: &str) -> (SubscriberRegistry, Arc<Mutex<Vec<Seen>>>) {
        let mut registry = SubscriberRegistry::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let into = seen.clone();
        registry
            .register_sink(
                pattern,
                Locality::Any,
                BoxedSink::new(move |s: &SampleRef<'_>| {
                    into.lock().unwrap().push(Seen {
                        keyexpr: s.keyexpr.to_string(),
                        payload: s.payload.to_vec(),
                        kind: s.kind,
                        reliability: s.reliability,
                        qos: s.qos,
                        attachment: s.attachment.map(<[u8]>::to_vec),
                        timestamp: s.timestamp_hint(),
                        encoding: s.encoding_hint(),
                        source_info: s.source_info.cloned(),
                        #[cfg(feature = "pubsub-ts-stack")]
                        ts_stack: s.ts_stack.cloned(),
                        #[cfg(feature = "pubsub-ts-stack")]
                        routed: s.routed,
                    });
                }),
            )
            .expect("register");
        (registry, seen)
    }

    /// The wire bytes of `push`, as a peer sends them.
    fn wire_of(push: &crate::wire::PushOwned) -> Vec<u8> {
        push.try_as_borrowed().expect("a view").encode_to_vec()
    }

    /// `wire` read as the in-place receive path's reader reads it: the view, which keeps the
    /// extensions its delivery reads as the read decoded them. A Push whose chain the reader
    /// refuses is read as an observer reads it, so the verdict is not asked: a test hands the
    /// delivery a Push the walk refuses as well (a sliced Put without shared memory).
    fn view_of(wire: &[u8]) -> PushRead<'_> {
        let mut read = PushRead::default();
        let PushRead { view, .. } = &mut read;
        if crate::network_message::push_read::read_push(
            crate::ext_admit::ChainRules::BUILD,
            &mut SceCursor::new(wire),
            view,
        )
        .is_err()
        {
            wz_codecs::push::PushView::decode_with(
                &mut SceCursor::new(wire).observing(),
                view,
                &mut wz_codecs::Observer,
            )
            .expect("an observer reads it");
        }
        read
    }

    /// `push` delivered lent (the in-place path) and owned (the copying path)
    /// to two registries prepared alike: what each subscriber saw, and the
    /// lent registry's fallbacks.
    fn both_ways(
        push: &PushRead<'_>,
        pattern: &str,
        prepare: impl Fn(&mut SubscriberRegistry),
    ) -> (Vec<Seen>, Vec<Seen>, InPlaceFallbacks) {
        let (mut lent, lent_seen) = recording(pattern);
        prepare(&mut lent);
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Push(push),
            false,
            7,
            crate::qos::Priority::DEFAULT,
        );
        lent.dispatch_record(&record);

        let (mut owned, owned_seen) = recording(pattern);
        prepare(&mut owned);
        let message = NetworkMessage::Push(Box::new(
            crate::wire::push_of_view(&push.view).expect("an owned projection"),
        ));
        owned.dispatch(&message, Reliability::BestEffort);

        let lent_seen = lent_seen.lock().unwrap().clone();
        let owned_seen = owned_seen.lock().unwrap().clone();
        (lent_seen, owned_seen, lent.in_place_fallbacks())
    }

    /// The timestamp and the encoding `meta` lends.
    fn hints() -> (TimestampHint, EncodingHint) {
        (
            TimestampHint::new(0x0102_0304_0506_0708, &[0xa1, 0xa2, 0xa3]).unwrap(),
            EncodingHint {
                packed_id: 0x0b,
                schema: Some(b"schema/x".to_vec()),
            },
        )
    }

    fn meta((stamp, encoded): &(TimestampHint, EncodingHint)) -> crate::metadata::PushMetadata<'_> {
        crate::metadata::PushMetadata {
            timestamp: Some(stamp),
            encoding: Some(encoded.view()),
            source_info: Some(SourceInfo::new(&[0x51, 0x52, 0x53, 0x54], 9, 41)),
            attachment: Some(&[1, 2, 3, 4, 5]),
            qos: Some(QosLevel::from_raw(0x05)),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        }
    }

    /// A Put the host's ingress gave a QoS is delivered with it, not with the one its chain
    /// carries. Red on a lent delivery that reads the chain alone (`lend_sample`'s QoS).
    #[cfg(feature = "pubsub-qos")]
    #[test]
    fn a_put_the_ingress_gave_a_qos_is_delivered_with_it() {
        let built =
            crate::push_build::build_push_literal_with_meta("demo/a", b"payload", &meta(&hints()))
                .expect("build");
        let wire = wire_of(&built);
        let push = view_of(&wire);
        let given = QosLevel::from_parts(
            crate::qos::Priority::RealTime,
            crate::qos::CongestionControl::Block,
            true,
        );
        let (mut lent, seen) = recording("demo/a");
        let mut record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Push(&push),
            false,
            7,
            crate::qos::Priority::DEFAULT,
        );
        record.set_effective_qos(given);
        lent.dispatch_record(&record);
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 1, "the Put is delivered");
        assert_eq!(seen[0].qos, Some(given), "with the QoS the ingress gave it");
    }

    #[test]
    fn a_literal_put_with_every_field_is_delivered_lent_as_the_owned_path_delivers_it() {
        let built =
            crate::push_build::build_push_literal_with_meta("demo/a", b"payload", &meta(&hints()))
                .expect("build");
        let wire = wire_of(&built);
        let push = view_of(&wire);
        let (lent, owned, fallbacks) = both_ways(&push, "demo/a", |_| {});
        assert_eq!(owned.len(), 1, "the owned path delivers it");
        assert_eq!(
            lent, owned,
            "the lent delivery is the owned one, field for field"
        );
        assert_eq!(lent[0].reliability, Reliability::BestEffort);
        assert_eq!(fallbacks, InPlaceFallbacks::default(), "nothing fell back");
    }

    /// A message that carries a timestamp stack is delivered with it, as a message routed to this
    /// node: the lent form has no stack of its own to hand over, so it takes the owned path, and
    /// says so.
    #[cfg(all(feature = "pubsub-qos", feature = "pubsub-ts-stack"))]
    #[test]
    fn an_instrumented_put_takes_the_owned_path_and_arrives_with_its_stack() {
        use crate::ts_stack::{point, TsStack};

        let mut stack = TsStack::new(point::SEND | point::RECEIVE);
        stack.record(point::SEND, alloc::vec![9, 8, 7], false);
        let hints = hints();
        let instrumented = crate::metadata::PushMetadata {
            ts_stack: Some(stack.clone()),
            ..meta(&hints)
        };
        let built =
            crate::push_build::build_push_literal_with_meta("demo/a", b"payload", &instrumented)
                .expect("build");
        let wire = wire_of(&built);
        let push = view_of(&wire);
        let (lent, owned, fallbacks) = both_ways(&push, "demo/a", |_| {});
        assert_eq!(owned.len(), 1);
        assert_eq!(owned[0].ts_stack.as_ref(), Some(&stack));
        assert!(owned[0].routed, "it came in over a link");
        #[cfg(not(feature = "rx-lent-only"))]
        assert_eq!(lent, owned, "the lent delivery is the owned one");
        // A build that lends only refuses it where it lies.
        #[cfg(feature = "rx-lent-only")]
        assert!(lent.is_empty(), "refused where it lies: {lent:?}");
        assert_eq!(fallbacks.instrumented, 1);

        // One that carries none is delivered lent, and nothing falls back.
        let built =
            crate::push_build::build_push_literal_with_meta("demo/a", b"payload", &meta(&hints))
                .expect("build");
        let wire = wire_of(&built);
        let push = view_of(&wire);
        let (lent, _, fallbacks) = both_ways(&push, "demo/a", |_| {});
        assert_eq!(lent[0].ts_stack, None);
        assert_eq!(fallbacks.instrumented, 0);
    }

    /// A literal Put on `key`, decoded from the wire bytes a peer would send, as both paths read it.
    #[cfg(feature = "key-set-closed")]
    fn put_on<T>(key: &str, then: impl FnOnce(&PushRead<'_>) -> T) -> T {
        let built =
            crate::push_build::build_push_literal_with_meta(key, b"payload", &meta(&hints()))
                .expect("build");
        let wire = wire_of(&built);
        let push = view_of(&wire);
        then(&push)
    }

    /// The lent path was the one delivery that did not go through the key gate: it called the
    /// matcher directly. A closed key set must drop a key outside it there as on the copying path.
    #[cfg(feature = "key-set-closed")]
    #[test]
    fn a_closed_key_set_drops_a_key_outside_it_on_the_lent_path_as_on_the_owned_path() {
        use crate::key_catalogue::tests::TABLE;
        use crate::key_gate::KeyGate;
        // `a/b` is a key of the three-key table and `a/c` is not one; each is subscribed to.
        let closed = |r: &mut SubscriberRegistry| r.set_key_gate(KeyGate::closed(&TABLE));
        let (lent, owned, _) = put_on("a/b", |push| both_ways(push, "a/b", closed));
        assert_eq!(owned.len(), 1, "a key of the set is delivered");
        assert_eq!(lent, owned);
        let (lent, owned, _) = put_on("a/c", |push| both_ways(push, "a/c", closed));
        assert!(
            owned.is_empty(),
            "a key outside the set is dropped on the owned path"
        );
        assert!(lent.is_empty(), "and on the lent path");
        // The same two keys on an open table are both delivered.
        let (lent, owned, _) = put_on("a/c", |push| both_ways(push, "a/c", |_| {}));
        assert_eq!((lent.len(), owned.len()), (1, 1));
    }

    /// The peer's class, which the session says, is what the allowance is asked about on both paths.
    #[cfg(feature = "key-set-closed")]
    #[test]
    fn a_peer_is_allowed_the_keys_of_its_class_on_the_lent_path_as_on_the_owned_path() {
        use crate::key_allowance::{tests::TABLE as ALLOWANCE, ClassId};
        use crate::key_catalogue::tests::TABLE;
        use crate::key_gate::KeyGate;
        // The allowance table of `key_allowance`'s tests: peer 0 may use key 0 (`a`), and key 2 (`a/b`)
        // is in no row of it.
        let prepared = |class: Option<ClassId>| {
            move |r: &mut SubscriberRegistry| {
                r.set_key_gate(KeyGate::closed(&TABLE).with_allowance(&ALLOWANCE));
                r.peer.set_class(class);
            }
        };
        let declared = ClassId::new(0);
        let (lent, owned, _) = put_on("a", |push| both_ways(push, "a", prepared(declared)));
        assert_eq!(owned.len(), 1, "the key its row allows is delivered");
        assert_eq!(lent, owned);
        let (lent, owned, _) = put_on("a/b", |push| both_ways(push, "a/b", prepared(declared)));
        assert!(
            owned.is_empty() && lent.is_empty(),
            "a key its row does not allow is dropped"
        );
        // A peer with no class, on a key that class 0 may use.
        let (lent, owned, _) = put_on("a", |push| both_ways(push, "a", prepared(None)));
        assert!(
            owned.is_empty() && lent.is_empty(),
            "a peer not declared is allowed nothing"
        );
    }

    #[cfg(feature = "pubsub-delete")]
    #[test]
    fn a_del_is_delivered_lent_as_the_owned_path_delivers_it() {
        let built = crate::push_build::build_push_del_literal_with_meta("demo/a", &meta(&hints()))
            .expect("build");
        let wire = wire_of(&built);
        let push = view_of(&wire);
        let (lent, owned, _) = both_ways(&push, "demo/a", |_| {});
        assert_eq!(owned.len(), 1);
        assert_eq!(lent, owned);
        assert_eq!(lent[0].kind, SampleKind::Del);
    }

    /// `push`, whose body's chain carries the attachment and the source info twice each, is
    /// delivered lent as the owned path delivers it, each field read by its LAST entry: the
    /// attachment `last` and the source info of the zid `[0xA0, 2]`, where the first entries
    /// read `first` and `[0xA0, 1]`.
    #[cfg(all(feature = "pubsub-attachment", feature = "pubsub-source-info"))]
    fn assert_reads_the_last_of_each(push: &PushRead<'_>, kind: SampleKind) {
        let (lent, owned, fallbacks) = both_ways(push, "demo/a", |_| {});
        assert_eq!(owned.len(), 1, "the owned path delivers it");
        assert_eq!(lent, owned, "the lent delivery is the owned one");
        assert_eq!(lent[0].kind, kind);
        assert_eq!(lent[0].attachment.as_deref(), Some(&b"last"[..]));
        assert_eq!(
            lent[0].source_info,
            Some(SourceInfo::new(&[0xA0, 2], 2, 2)),
            "the source info of the last entry"
        );
        assert_eq!(fallbacks, InPlaceFallbacks::default(), "nothing fell back");
    }

    /// The source-info entry naming the zid `[0xA0, n]`, entity `n` and sequence number `n`.
    #[cfg(all(feature = "pubsub-attachment", feature = "pubsub-source-info"))]
    fn source_info_entry(n: u8) -> wz_codecs::ext_entry::ExtEntryOwned<crate::wire::WireStorage> {
        crate::source_info_ext::encode_source_info_ext_entry(&[0xA0, n], u32::from(n), u32::from(n))
            .expect("a two-byte zid is a zid")
    }

    /// The attachment entry of the body whose attachment id is `ext_id`, holding `bytes`.
    #[cfg(all(feature = "pubsub-attachment", feature = "pubsub-source-info"))]
    fn attachment_entry(
        ext_id: u8,
        bytes: &[u8],
    ) -> wz_codecs::ext_entry::ExtEntryOwned<crate::wire::WireStorage> {
        crate::attachment::encode_attachment_ext(ext_id, bytes).expect("the heap holds it")
    }

    /// A Put whose chain carries the attachment and the source info twice each is delivered lent
    /// with the last entry of each, from the one walk both are read in. Turned red by a walk that
    /// keeps the first entry of an identity, or one that looks for the Put's attachment by the
    /// Del's identity (`body_eid::DEL_ATTACHMENT`), which finds none.
    #[cfg(all(feature = "pubsub-attachment", feature = "pubsub-source-info"))]
    #[test]
    fn a_puts_repeated_attachment_and_source_info_are_read_lent_by_their_last_entries() {
        use crate::attachment::ATTACHMENT_EXT_ID_PUSH as PUT;
        let mut built = crate::push_build::build_push_literal("demo/a", b"v").expect("build");
        match &mut built.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) => {
                crate::put_payload::set_chain(
                    put,
                    [
                        source_info_entry(1),
                        attachment_entry(PUT, b"first"),
                        source_info_entry(2),
                        attachment_entry(PUT, b"last"),
                    ],
                )
                .expect("an inline Put holds a chain of four entries");
            }
            _ => panic!("a literal put carries a Put"),
        }
        let wire = wire_of(&built);
        assert_reads_the_last_of_each(&view_of(&wire), SampleKind::Put);
    }

    /// A Del whose chain carries the attachment and the source info twice each, and a Put's
    /// attachment after them, is delivered lent with the last entry of each and not the Put's
    /// attachment. Turned red by a walk that keeps the first entry of an identity, or one that
    /// looks for the Del's attachment by the Put's identity (`body_eid::PUT_ATTACHMENT`).
    #[cfg(all(
        feature = "pubsub-delete",
        feature = "pubsub-attachment",
        feature = "pubsub-source-info"
    ))]
    #[test]
    fn a_dels_repeated_attachment_and_source_info_are_read_lent_by_their_last_entries() {
        use crate::attachment::{ATTACHMENT_EXT_ID_DEL as DEL, ATTACHMENT_EXT_ID_PUSH as PUT};
        let mut built = crate::push_build::build_push_del_literal("demo/a").expect("build");
        match &mut built.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgDel(del) => {
                del.extensions = Some(
                    crate::held_list::held(alloc::vec![
                        source_info_entry(1),
                        attachment_entry(DEL, b"first"),
                        source_info_entry(2),
                        attachment_entry(DEL, b"last"),
                        attachment_entry(PUT, b"put"),
                    ])
                    .expect("a chain of five entries is within its bound"),
                )
                .into();
                crate::ext_nodeid::sync_header_z(&mut del.header, true);
            }
            _ => panic!("a literal del carries a Del"),
        }
        let wire = wire_of(&built);
        assert_reads_the_last_of_each(&view_of(&wire), SampleKind::Del);
    }

    /// An `M=1` alias is the peer's literal, lent from its table when there is
    /// no suffix and composed when there is one; an id the peer never declared
    /// is dropped on both paths.
    #[test]
    fn a_peer_alias_resolves_as_the_owned_path_resolves_it() {
        let peer = |r: &mut SubscriberRegistry| {
            let literal = crate::id_map::key_text("demo/a").expect("fits");
            let _ = crate::id_map::IdMap::bind(
                &mut r.peer.naming.aliases_mut(&r.keys),
                5,
                crate::id_map::AliasRow::new(literal),
            );
        };
        for (suffix, key) in [(None, "demo/a"), (Some("/b"), "demo/a/b")] {
            let built = crate::push_build::build_push_aliased(5, suffix, b"v").expect("build");
            let wire = wire_of(&built);
            let push = view_of(&wire);
            let (lent, owned, fallbacks) = both_ways(&push, key, peer);
            assert_eq!(owned.len(), 1, "suffix {suffix:?}");
            assert_eq!(lent, owned, "suffix {suffix:?}");
            assert_eq!(fallbacks, InPlaceFallbacks::default());
        }
        let built = crate::push_build::build_push_aliased(6, None, b"v").expect("build");
        let wire = wire_of(&built);
        let push = view_of(&wire);
        let (lent, owned, _) = both_ways(&push, "**", peer);
        assert_eq!(
            (lent.len(), owned.len()),
            (0, 0),
            "an undeclared id is dropped"
        );
    }

    /// An `M=0` alias names OUR space, which the lent path reads into its
    /// buffer through `OwnMappingSpace::append_own_mapping`.
    #[test]
    fn an_own_space_alias_resolves_as_the_owned_path_resolves_it() {
        let wire = own_space_wire();
        let push = own_space_push(&wire);
        let (lent, owned, _) = both_ways(&push, "mine/x", with_own_space);
        assert_eq!(owned.len(), 1);
        assert_eq!(lent, owned);
        assert_eq!(lent[0].keyexpr, "mine/x");
    }

    /// The anti-vacuity twin of the witness above: the same frame, with no own
    /// space installed (only the peer's space, and nothing declared there), is
    /// delivered by neither path, so the witness measures the install and not a
    /// fixture that resolves either way.
    #[test]
    fn without_an_own_space_the_lent_path_refuses_the_same_alias() {
        let wire = own_space_wire();
        let push = own_space_push(&wire);
        let (lent, owned, _) = both_ways(&push, "**", |_| {});
        assert_eq!((lent.len(), owned.len()), (0, 0));
    }

    /// The wire of an aliased Put (id 3, suffix `x`), before it is read as an
    /// `M=0` alias: the builder writes the peer-space form, rewritten to the `M=0` form that
    /// names OUR space.
    fn own_space_wire() -> Vec<u8> {
        let built = crate::push_build::build_push_aliased(3, Some("x"), b"v").expect("build");
        let wire = wire_of(&built);
        let mut push = Push::decode(&mut SceCursor::new(&wire)).expect("decode");
        let wz_codecs::lent::WireexprVariant::WireexprLocal(local) = &push.keyexpr.body else {
            panic!("the builder writes the peer-space form");
        };
        push.keyexpr.body =
            wz_codecs::lent::WireexprVariant::WireexprNonlocal(wz_codecs::lent::WireexprNonlocal {
                id: local.id,
                suffix_len: local.suffix_len.clone(),
                suffix: local.suffix.clone(),
            });
        push.encode_to_vec()
    }

    /// The Push of [`own_space_wire`], read as its view.
    fn own_space_push(wire: &[u8]) -> PushRead<'_> {
        view_of(wire)
    }

    /// Install our space: id 3 is `mine/`.
    fn with_own_space(r: &mut SubscriberRegistry) {
        let mut table: hashbrown::HashMap<crate::wire_id::ExprId, String> =
            hashbrown::HashMap::new();
        table.insert(3, "mine/".to_string());
        let space: crate::wireexpr_resolve::SharedOwnMappingSpace = Arc::new(table);
        r.set_own_mapping_space(space);
    }

    /// A sliced Put is not delivered lent: it takes the owned projection, which
    /// joins its plain slices, and is counted.
    #[test]
    fn a_sliced_put_takes_the_owned_projection_and_is_counted() {
        let built = crate::push_build::build_push_literal("demo/s", b"").expect("build");
        let wire = wire_of(&built);
        let mut push = Push::decode(&mut SceCursor::new(&wire)).expect("decode");
        let PushVariant::CodecZenohMsgPut(put) = &mut push.body else {
            panic!("a Put");
        };
        let mut slices = sce_forge_runtime::codec::BoundedList::new();
        for bytes in [&b"ab"[..], &b"cd"[..]] {
            let _ = slices.push(wz_codecs::lent::ZbufSlice {
                kind: u32::from(crate::put_payload::SLICE_KIND_RAW),
                len: bytes.len() as u64,
                bytes: sce_forge_runtime::codec::Bytes::try_from(bytes).unwrap(),
            });
        }
        // The sliced layout: the chain is the shared-memory marker alone, which the
        // header's `Z` flag announces, and the payload is the list of slices.
        put.header |= crate::ext_nodeid::MESSAGE_FLAG_Z;
        put.payload_len = Default::default();
        put.slice_count = Some(2).into();
        put.extensions_has_0x12 = wz_codecs::msg_put::MsgPutExtensionsHas0x12::Has0x12 {
            extensions: Default::default(),
            slices: sce_forge_runtime::codec::Bounded::new(slices).unwrap(),
        };
        let sliced = push.encode_to_vec();
        let (lent, owned, fallbacks) = both_ways(&view_of(&sliced), "demo/s", |_| {});
        #[cfg(not(feature = "rx-lent-only"))]
        assert_eq!(lent, owned);
        // A build that lends only refuses it where it lies, and counts it all the same.
        #[cfg(feature = "rx-lent-only")]
        assert!(lent.is_empty(), "refused where it lies: {lent:?}");
        // Without the shared-memory transport the owned projection joins the
        // plain slices. With it, a list of slices goes through the un-swap, which
        // refuses it (and counts it) on a session that negotiated no shared
        // memory, as this one has not: dropped on both paths alike.
        #[cfg(not(feature = "transport-shm"))]
        {
            assert_eq!(owned.len(), 1);
            assert_eq!(owned[0].payload, b"abcd");
        }
        #[cfg(feature = "transport-shm")]
        assert!(
            owned.is_empty(),
            "an unnegotiated list of slices is dropped"
        );
        assert_eq!(
            fallbacks,
            InPlaceFallbacks {
                sliced: 1,
                ..InPlaceFallbacks::default()
            }
        );
    }

    /// A keyexpr past the bounded buffer: refused by the fixed backing, which
    /// counts it and delivers it through the owned projection; composed in a
    /// growable string on the growable backing, which never refuses. Only a wildcard subscribes
    /// to a key past what a pattern may hold, so the test is built where `**` matches.
    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn a_keyexpr_past_the_bound_is_counted_and_still_delivered() {
        // The alias fits the table's text; the alias and the message's suffix
        // together do not fit the buffer a keyexpr is composed in.
        let long_base = "a".repeat(crate::caps::MAX_KEYEXPR_BYTES - 2);
        let base = alloc::format!("{long_base}/");
        let peer = |r: &mut SubscriberRegistry| {
            let literal = crate::id_map::key_text(&base).expect("the alias fits the table");
            let _ = crate::id_map::IdMap::bind(
                &mut r.peer.naming.aliases_mut(&r.keys),
                9,
                crate::id_map::AliasRow::new(literal),
            );
        };
        let built = crate::push_build::build_push_aliased(9, Some("tail"), b"v").expect("build");
        let wire = wire_of(&built);
        let push = view_of(&wire);
        let (lent, owned, fallbacks) = both_ways(&push, "**", peer);
        assert_eq!(owned.len(), 1);
        #[cfg(not(feature = "rx-lent-only"))]
        assert_eq!(lent, owned);
        // A build that lends only delivers it where the key fits its buffer, which is every
        // backing but the fixed one, and refuses it there.
        #[cfg(feature = "rx-lent-only")]
        assert_eq!(
            lent.len(),
            usize::from(!crate::wireexpr_resolve::KEYEXPR_BUF_IS_FIXED),
            "{lent:?}"
        );
        let refused = u32::from(crate::wireexpr_resolve::KEYEXPR_BUF_IS_FIXED);
        assert_eq!(
            fallbacks,
            InPlaceFallbacks {
                keyexpr_past_bound: refused,
                ..InPlaceFallbacks::default()
            }
        );
    }

    /// An arena of `bytes` bytes the test leaks, so it outlives every row lent from it.
    fn arena(bytes: usize) -> crate::bounded::Arena {
        use crate::bounded::ARENA_ALIGN;
        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);
        let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
        let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds at least
        // `bytes` bytes, and is leaked, so nothing else uses it and it outlives every lent row.
        unsafe { crate::bounded::Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) }
    }

    /// A key arena the test leaks, naming the session's pools where the build keeps them, with
    /// the room its peers compose their keys in: the keys a lent side of that session is handed.
    fn session_keys() -> crate::key_arena::LentKeys {
        let bytes = 256;
        let space =
            arena(crate::key_arena::KeySpace::span_bytes(bytes).expect("a small key arena"))
                .lend_keys(
                    bytes,
                    crate::limits::SessionLimits::defaults().max_keyexpr_bytes_held(),
                )
                .expect("the arena is the key arena's span");
        let rows = crate::peer_tables::PeerPoolRows {
            aliases: 4,
            remote_decls: 4,
            interests: 4,
        };
        crate::peer_tables::lend_peer_pools(
            &mut arena(rows.arena_bytes().expect("small pools")),
            space,
            rows,
        )
        .expect("the arena is the pools' span");
        crate::key_arena::LentKeys::from(space)
    }

    /// A peer's side of the lent policy whose own space names `literal` by id 3.
    fn lent_side(literal: &str) -> SubscriberPeer<crate::bounded::Lent> {
        let mut side = SubscriberPeer::<crate::bounded::Lent>::default();
        let mut table: hashbrown::HashMap<crate::wire_id::ExprId, String> =
            hashbrown::HashMap::new();
        table.insert(3, literal.to_string());
        let space: crate::wireexpr_resolve::SharedOwnMappingSpace = Arc::new(table);
        side.set_own_mapping_space(space);
        side
    }

    /// `push` delivered lent from `side`, handed `keys`, to a table that records what matches
    /// `pattern`: the keys the table was handed.
    fn delivered_from(
        side: &mut SubscriberPeer<crate::bounded::Lent>,
        keys: &crate::key_arena::LentKeys,
        push: &PushRead<'_>,
        pattern: &str,
    ) -> Vec<String> {
        let (mut registry, seen) = recording(pattern);
        let (table, _) = registry.split_mut();
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Push(push),
            false,
            7,
            crate::qos::Priority::DEFAULT,
        );
        table.dispatch_record(
            crate::table_view::TableViewMut::new(side, keys),
            &record,
            &crate::declare_reply_sink::Unanswered,
        );
        let seen = seen.lock().unwrap();
        seen.iter().map(|s| s.keyexpr.clone()).collect()
    }

    /// The side of the lent policy composes an `M=0` key with its suffix in its session's room,
    /// on every backing: the key is delivered whole and nothing falls back. Turned red by a room
    /// that refuses what fits it.
    #[test]
    fn a_lent_side_composes_a_key_in_its_sessions_room() {
        let mut side = lent_side("mine/");
        let wire = own_space_wire();
        let keys = delivered_from(&mut side, &session_keys(), &own_space_push(&wire), "mine/x");
        assert_eq!(keys, ["mine/x"]);
        assert_eq!(side.in_place_fallbacks(), InPlaceFallbacks::default());
    }

    /// A key one byte past the session's room is refused where it lies and counted, on every
    /// backing, the growable one too: the row is fixed whatever the build's profile. A build that
    /// lends only drops it; one with the copying path delivers it through that path. Only a
    /// wildcard subscribes to a key past what a pattern may hold, so the test is built where `**`
    /// matches.
    #[cfg(feature = "keyexpr-wildcard-double")]
    #[test]
    fn a_key_past_the_sessions_room_is_counted_on_every_backing() {
        // The literal with the message's one-byte suffix is one byte past the row.
        let literal = alloc::format!("{}/", "a".repeat(crate::caps::MAX_KEYEXPR_BYTES - 1));
        let mut side = lent_side(&literal);
        let wire = own_space_wire();
        let keys = delivered_from(&mut side, &session_keys(), &own_space_push(&wire), "**");
        #[cfg(feature = "rx-lent-only")]
        assert!(keys.is_empty(), "dropped where it lies: {keys:?}");
        #[cfg(not(feature = "rx-lent-only"))]
        assert_eq!(keys, [alloc::format!("{literal}x")]);
        assert_eq!(
            side.in_place_fallbacks(),
            InPlaceFallbacks {
                keyexpr_past_bound: 1,
                ..InPlaceFallbacks::default()
            }
        );
    }

    /// The control of the witness above: a key of exactly the room's length is composed and
    /// delivered, so the witness measures the one byte past it and not a room too short.
    #[test]
    fn a_key_of_the_sessions_room_length_is_delivered() {
        let literal = alloc::format!("{}/", "a".repeat(crate::caps::MAX_KEYEXPR_BYTES - 2));
        let key = alloc::format!("{literal}x");
        let mut side = lent_side(&literal);
        let wire = own_space_wire();
        let keys = delivered_from(&mut side, &session_keys(), &own_space_push(&wire), &key);
        assert_eq!(keys, [key]);
        assert_eq!(side.in_place_fallbacks(), InPlaceFallbacks::default());
    }

    /// A side of the lent policy handed no key arena has no room and refuses the key it would
    /// compose, as it refuses every key it would keep, and counts it; a key it lends from the
    /// message, which needs no composing, is delivered all the same.
    #[cfg(feature = "peer-row-pools")]
    #[test]
    fn a_lent_side_handed_no_key_arena_refuses_only_what_it_would_compose() {
        let mut side = lent_side("mine/");
        let none = crate::key_arena::LentKeys::default();
        let wire = own_space_wire();
        let composed = delivered_from(&mut side, &none, &own_space_push(&wire), "mine/x");
        #[cfg(feature = "rx-lent-only")]
        assert!(composed.is_empty(), "refused: {composed:?}");
        #[cfg(not(feature = "rx-lent-only"))]
        assert_eq!(composed, ["mine/x"]);
        let built = crate::push_build::build_push_literal("mine/y", b"v").expect("build");
        let wire = wire_of(&built);
        let literal = view_of(&wire);
        assert_eq!(
            delivered_from(&mut side, &none, &literal, "mine/y"),
            ["mine/y"]
        );
        assert_eq!(
            side.in_place_fallbacks(),
            InPlaceFallbacks {
                keyexpr_past_bound: 1,
                ..InPlaceFallbacks::default()
            }
        );
    }

    /// Two sides of one session compose in turn in its one room, each its own key, the room let
    /// go of as each delivery ends. Turned red by a room a delivery keeps past its end, which
    /// refuses the next side's key, or by a key composed over the other side's.
    #[test]
    fn two_sides_of_a_session_compose_in_its_one_room_in_turn() {
        let keys = session_keys();
        let (mut mine, mut yours) = (lent_side("mine/"), lent_side("yours/"));
        let wire = own_space_wire();
        let push = own_space_push(&wire);
        assert_eq!(
            delivered_from(&mut mine, &keys, &push, "mine/x"),
            ["mine/x"]
        );
        assert_eq!(
            delivered_from(&mut yours, &keys, &push, "yours/x"),
            ["yours/x"]
        );
        assert_eq!(
            delivered_from(&mut mine, &keys, &push, "mine/x"),
            ["mine/x"]
        );
        assert_eq!(mine.in_place_fallbacks(), InPlaceFallbacks::default());
        assert_eq!(yours.in_place_fallbacks(), InPlaceFallbacks::default());
    }

    /// The counts of two sides add field by field, held at their largest.
    #[test]
    fn fallbacks_add_field_by_field() {
        let sliced = InPlaceFallbacks {
            sliced: 1,
            ..InPlaceFallbacks::default()
        };
        let past = InPlaceFallbacks {
            keyexpr_past_bound: 2,
            ..InPlaceFallbacks::default()
        };
        let both = sliced.plus(past).plus(past);
        assert_eq!((both.sliced, both.keyexpr_past_bound), (1, 4));
        let full = InPlaceFallbacks {
            keyexpr_past_bound: u32::MAX,
            ..InPlaceFallbacks::default()
        };
        assert_eq!(both.plus(full).keyexpr_past_bound, u32::MAX);
    }

    /// A sample whose source names this session is not fired, lent or owned.
    #[cfg(feature = "pubsub-source-info")]
    #[test]
    fn a_self_echo_is_suppressed_on_both_paths() {
        let built =
            crate::push_build::build_push_literal_with_meta("demo/a", b"p", &meta(&hints()))
                .expect("build");
        let wire = wire_of(&built);
        let push = view_of(&wire);
        let own = |r: &mut SubscriberRegistry| {
            assert!(r.set_own_zid(alloc::vec![0x51, 0x52, 0x53, 0x54]));
        };
        let (lent, owned, _) = both_ways(&push, "demo/a", own);
        assert_eq!((lent.len(), owned.len()), (0, 0));
    }

    /// A Push lent to a caller that walks the subscribers itself is the sample the fan-out would
    /// hand: an `M=0` key composed whole in the session's room. A key past that room is owed to
    /// the owned projection and counted once, as the dispatch counts it; the projection holds the
    /// key whole where the build has the copying path. Turned red by a lend that answers a key the
    /// delivery refuses, or one that counts the fallback other than once.
    #[test]
    fn a_lent_push_is_the_sample_the_fan_out_hands_and_a_key_past_the_row_is_owed() {
        let wire = own_space_wire();
        let push = own_space_push(&wire);
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Push(&push),
            false,
            7,
            crate::qos::Priority::DEFAULT,
        );
        let (mut registry, _) = recording("**");
        let (table, _) = registry.split_mut();

        let mut side = lent_side("mine/");
        let keys = session_keys();
        {
            // The room is let go of with the sample's, before the next lend takes it.
            let mut room = LentRoom::default();
            let key = match side.lend_in_place(&keys, &*table, &record, &mut room) {
                Ok(Some(sample)) => sample.keyexpr.to_string(),
                Ok(None) => panic!("a Push the side resolves lent nothing"),
                Err(OwedToProjection) => {
                    panic!("a key that fits the room was owed to the projection")
                }
            };
            assert_eq!(key, "mine/x");
        }
        assert_eq!(side.in_place_fallbacks(), InPlaceFallbacks::default());

        let literal = alloc::format!("{}/", "a".repeat(crate::caps::MAX_KEYEXPR_BYTES - 1));
        let mut past = lent_side(&literal);
        let mut room = LentRoom::default();
        assert!(
            matches!(
                past.lend_in_place(&keys, &*table, &record, &mut room),
                Err(OwedToProjection)
            ),
            "a key past the row was lent"
        );
        assert_eq!(
            past.in_place_fallbacks(),
            InPlaceFallbacks {
                keyexpr_past_bound: 1,
                ..InPlaceFallbacks::default()
            },
            "the fallback counted other than once"
        );
        let projected = past
            .project_in_place(&keys, &*table, &record)
            .map(|sample| sample.keyexpr);
        #[cfg(not(feature = "rx-lent-only"))]
        assert_eq!(projected, Some(alloc::format!("{literal}x")));
        #[cfg(feature = "rx-lent-only")]
        assert_eq!(projected, None, "a build that lends only projects nothing");
    }

    /// A Push lent apart holds its key in the frame or in the caller's buffer and never in the
    /// peer's side: the frame's literal is lent where it lies, and a peer's alias with and without
    /// a suffix and our own space's are each written whole into the buffer, the key the lend over
    /// the side resolves, naming no key of the arena. Red on a lend that hands an alias as the
    /// peer's table keeps it (`resolve_viewed_parts_copied` asking the resolver for a lent key), or that
    /// resolves a key other than the lend over the side.
    #[test]
    fn a_push_lent_apart_holds_its_key_in_the_frame_or_the_callers_buffer() {
        let literal = crate::push_build::build_push_literal("demo/a", b"v").expect("build");
        let alias = crate::push_build::build_push_aliased(5, None, b"v").expect("build");
        let suffixed = crate::push_build::build_push_aliased(5, Some("/b"), b"v").expect("build");
        let cases = [
            (wire_of(&literal), "demo/a", true),
            (wire_of(&alias), "demo/a", false),
            (wire_of(&suffixed), "demo/a/b", false),
            (own_space_wire(), "mine/x", false),
        ];
        for (wire, expected, in_frame) in cases {
            let push = view_of(&wire);
            let record = InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Push(&push),
                false,
                7,
                crate::qos::Priority::DEFAULT,
            );
            let (mut registry, _) = recording("**");
            let text = crate::id_map::key_text("demo/a").expect("fits");
            let _ = crate::id_map::IdMap::bind(
                &mut registry.peer.naming.aliases_mut(&registry.keys),
                5,
                crate::id_map::AliasRow::new(text),
            );
            with_own_space(&mut registry);
            let over_side = {
                let (table, side) = registry.split_mut();
                let mut room = LentRoom::default();
                match side.lend_in_place(&*table, &record, &mut room) {
                    Ok(Some(sample)) => sample.keyexpr.to_string(),
                    _ => panic!("{expected}: the lend over the side lent nothing"),
                }
            };
            let (table, side) = registry.split_mut();
            let mut room = LentRoom::default();
            let mut key = KeyexprRow::new_static();
            let (lent_at, held) =
                match side.lend_in_place_apart(&*table, &record, &mut room, &mut key, &mut None) {
                    Ok(Some(sample)) => {
                        assert_eq!(sample.keyexpr, expected);
                        assert_eq!(sample.keyexpr, over_side, "{expected}: another key");
                        (sample.keyexpr.as_ptr(), sample.held.is_some())
                    }
                    _ => panic!("{expected}: the lend apart lent nothing"),
                };
            assert!(!held, "{expected}: the sample names a key of the arena");
            assert_eq!(
                wire.as_ptr_range().contains(&lent_at),
                in_frame,
                "{expected}: where the key lies"
            );
            if !in_frame {
                assert_eq!(
                    lent_at,
                    key.as_str().as_ptr(),
                    "{expected}: not in the buffer"
                );
            }
        }
    }

    /// A Push lent over what an earlier lend of the same link kept of its peer's naming
    /// ([`KeptNaming`]) is the sample the lend with the side held hands: the frame's literal, and
    /// the key of the id the earlier Push named. Every other form (a suffix, another id, our own
    /// space's) is read with the side held, as is every Push before a lend kept anything and after
    /// the read forgot it. Red on a kept lend that answers a key the side does not, or that answers
    /// a form it was not handed.
    #[test]
    fn a_push_lent_over_the_kept_naming_is_the_one_the_side_lends() {
        let literal =
            wire_of(&crate::push_build::build_push_literal("demo/a", b"v").expect("build"));
        let alias = wire_of(&crate::push_build::build_push_aliased(5, None, b"v").expect("build"));
        let other = wire_of(&crate::push_build::build_push_aliased(6, None, b"v").expect("build"));
        let suffixed =
            wire_of(&crate::push_build::build_push_aliased(5, Some("/b"), b"v").expect("build"));
        let own = own_space_wire();
        let (mut registry, _) = recording("**");
        for (id, key) in [(5, "demo/a"), (6, "demo/c")] {
            let text = crate::id_map::key_text(key).expect("fits");
            let _ = crate::id_map::IdMap::bind(
                &mut registry.peer.naming.aliases_mut(&registry.keys),
                id,
                crate::id_map::AliasRow::new(text),
            );
        }
        with_own_space(&mut registry);
        let mut kept = KeptNaming::new();
        let over_kept = |kept: &KeptNaming, wire: &[u8]| {
            let push = view_of(wire);
            let record = InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Push(&push),
                false,
                7,
                crate::qos::Priority::DEFAULT,
            );
            let mut source_info = None;
            kept.lend(&record, &mut source_info)
                .map(|sample| sample.map(|sample| sample.keyexpr.to_string()))
        };
        let mut held = |kept: &mut KeptNaming, wire: &[u8]| {
            let push = view_of(wire);
            let record = InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Push(&push),
                false,
                7,
                crate::qos::Priority::DEFAULT,
            );
            let (table, side) = registry.split_mut();
            let mut room = LentRoom::default();
            let mut key = KeyexprRow::new_static();
            match side.lend_in_place_kept(&*table, &record, &mut room, &mut key, &mut None, kept) {
                Ok(Some(sample)) => sample.keyexpr.to_string(),
                _ => panic!("the lend with the side held lent nothing"),
            }
        };
        for wire in [&literal, &alias] {
            assert_eq!(
                over_kept(&kept, wire),
                Err(NotKept),
                "lent before anything was kept"
            );
        }
        assert_eq!(held(&mut kept, &alias), "demo/a");
        assert_eq!(over_kept(&kept, &alias), Ok(Some("demo/a".to_string())));
        assert_eq!(over_kept(&kept, &literal), Ok(Some("demo/a".to_string())));
        for wire in [&other, &suffixed, &own] {
            assert_eq!(
                over_kept(&kept, wire),
                Err(NotKept),
                "a form the copy does not hold"
            );
        }
        assert_eq!(held(&mut kept, &other), "demo/c");
        assert_eq!(over_kept(&kept, &other), Ok(Some("demo/c".to_string())));
        assert_eq!(over_kept(&kept, &alias), Err(NotKept), "the id kept before");
        assert_eq!(held(&mut kept, &literal), "demo/a");
        assert_eq!(
            over_kept(&kept, &other),
            Ok(Some("demo/c".to_string())),
            "a literal forgot the id kept"
        );
        kept.forget();
        for wire in [&literal, &other] {
            assert_eq!(
                over_kept(&kept, wire),
                Err(NotKept),
                "lent after the read forgot"
            );
        }
    }

    /// Each change of a side's aliases is counted: a binding moves the count, and a read of the
    /// naming under the count before it does not hold.
    #[test]
    fn a_change_of_the_peers_aliases_is_counted() {
        let mut r = SubscriberRegistry::new();
        let names = r.peer.naming.names;
        let literal = crate::id_map::key_text("demo/a").expect("fits");
        let _ = crate::id_map::IdMap::bind(
            &mut r.peer.naming.aliases_mut(&r.keys),
            5,
            crate::id_map::AliasRow::new(literal),
        );
        assert_ne!(r.peer.naming.names, names, "a binding is a change");
    }

    /// The session's one table set with callbacks told apart by number.
    #[cfg(not(feature = "key-set-closed"))]
    enum NumberRows {}

    #[cfg(not(feature = "key-set-closed"))]
    impl crate::session_tables::RowCallbacks for NumberRows {
        type Subscriber = u32;
        type Queryable = u32;
        type LivelinessSubscriber = u32;
        type Matching = u32;
        type Reply = u32;
        type Latch = crate::row_callback::NoCalls;
        type QueryablePresence = crate::session_tables::Present;
        type LivelinessPresence = crate::session_tables::Present;
        type FilterPresence = crate::session_tables::Present;
        type GetPresence = crate::session_tables::Present;
        type Told<K> = crate::session_tables::told::Untold<K>;
        type GetLegs = crate::get_legs::OwedLegs<1, 2>;
        type Published<Row> = crate::session_tables::Unpublished;
    }

    #[cfg(not(feature = "key-set-closed"))]
    type NumberTables =
        crate::session_tables::SessionTables<NumberRows, crate::built_tables::Built>;

    /// A delivery context that records the number of each row it is handed and the key.
    #[cfg(not(feature = "key-set-closed"))]
    #[derive(Default)]
    struct KeysHeard(Vec<(u32, String)>);

    #[cfg(not(feature = "key-set-closed"))]
    impl SampleDelivery<u32, crate::session_tables::SubscriberHandle> for KeysHeard {
        fn deliver(
            &mut self,
            _id: crate::session_tables::SubscriberHandle,
            row: crate::sink::RowAccess<'_, u32>,
            sample: &SampleRef<'_>,
            _turn: FanOut,
        ) {
            self.0.push((*row.row(), sample.keyexpr.to_string()));
        }
    }

    /// The rows of `tables` the Push `push` reaches through `peer`'s lent delivery, and its key.
    #[cfg(not(feature = "key-set-closed"))]
    fn heard_through(
        peer: &mut SubscriberPeer,
        tables: &mut NumberTables,
        push: &PushRead<'_>,
    ) -> Vec<(u32, String)> {
        let keys = crate::bounded::InlineKeys;
        let mut heard = KeysHeard::default();
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Push(push),
            false,
            7,
            crate::qos::Priority::DEFAULT,
        );
        peer.dispatch_record(
            &keys,
            tables,
            &mut heard,
            &record,
            &crate::declare_reply_sink::Unanswered,
        );
        heard.0
    }

    /// A peer's id is delivered to the subscribers of the key it names when its message arrives,
    /// however often a message on it was delivered before: rebinding the id moves the next message
    /// to the new key's subscribers, and a subscriber declared meanwhile hears it.
    // A build whose key set is closed refuses every key until its image gives the gate its table.
    #[cfg(not(feature = "key-set-closed"))]
    #[test]
    fn a_declared_ids_messages_follow_its_binding_and_the_subscribers_declared() {
        let mut peer: SubscriberPeer = SubscriberPeer::default();
        let mut tables = crate::built_tables::of_build::<NumberRows>();
        for (key, number) in [("demo/a", 1), ("demo/b", 2)] {
            tables
                .declare_subscriber(
                    key,
                    Locality::Any,
                    crate::session_tables::KeyForm::default(),
                    number,
                )
                .expect("a table of the build's bound has room");
        }
        let bind = |peer: &mut SubscriberPeer, key: &str| {
            let literal = crate::id_map::key_text(key).expect("fits");
            let _ = crate::id_map::IdMap::bind(
                &mut peer.naming.aliases_mut(&crate::bounded::InlineKeys),
                5,
                crate::id_map::AliasRow::new(literal),
            );
        };
        bind(&mut peer, "demo/a");
        let built = crate::push_build::build_push_aliased(5, None, b"v").expect("build");
        let wire = wire_of(&built);
        let push = view_of(&wire);
        let on_a = std::vec![(1, "demo/a".to_string())];
        assert_eq!(heard_through(&mut peer, &mut tables, &push), on_a);
        assert_eq!(heard_through(&mut peer, &mut tables, &push), on_a);

        bind(&mut peer, "demo/b");
        let on_b = std::vec![(2, "demo/b".to_string())];
        assert_eq!(heard_through(&mut peer, &mut tables, &push), on_b);

        tables
            .declare_subscriber(
                "demo/b",
                Locality::Remote,
                crate::session_tables::KeyForm::default(),
                3,
            )
            .expect("a table of the build's bound has room");
        assert_eq!(
            heard_through(&mut peer, &mut tables, &push),
            std::vec![(2, "demo/b".to_string()), (3, "demo/b".to_string())]
        );
    }
}

/// Where a lent Push came from: the reliability of the frame it was read in and the peer that
/// sent it, the two facts of its record a sample carries besides its own parts.
#[derive(Clone, Copy)]
struct PushOrigin {
    reliability: Reliability,
    sender: u64,
    /// The QoS the host's ingress gave the record ([`InPlaceRecord::effective_qos`]).
    #[cfg(all(feature = "alloc", feature = "pubsub-qos"))]
    qos: Option<QosLevel>,
}

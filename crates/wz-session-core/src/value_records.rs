// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A reply and a query as one record each: every field a borrow of where it lies or a value read
//! off it, read as a field rather than asked through a view.
//!
//! zenoh-pico hands its callbacks one struct per value, by pointer
//! (`vendor/zenoh-pico/include/zenoh-pico/net/reply.h` @ `typedef struct _z_reply_data_t {`,
//! `vendor/zenoh-pico/include/zenoh-pico/net/query.h` @ `typedef struct _z_query_t {`); each view
//! trait of this crate answers the same fields through a body per implementor and accessor. A
//! record is `Copy`, so it has no drop glue, and the borrow checker bounds it to the call it is
//! lent for. [`crate::sink::SampleRef`] is the sample's.
//!
//! [`ReplyRef::of`] and [`QueryRef::of`] read a record off any view, so a reader can take the
//! record before its producer builds one (`docs/design/s11-value-records.md`, section 8).

use crate::query_sink::QueryView;
use crate::reply_sink::{ReplyKind, ReplyView};
use crate::reply_stage::TimestampParts;
use crate::wire_id::RequestId;

/// A reply to a get, as one value: zenoh-pico's `_z_reply_data_t`, the sample or the error with
/// the id of the node that answered.
#[derive(Clone, Copy)]
pub struct ReplyRef<'a> {
    /// The id of the request the reply answers.
    pub rid: RequestId,
    /// The key the reply is bound to.
    pub keyexpr: &'a str,
    /// The key of the session's key arena `keyexpr` is the whole text of, when it is one.
    pub held: Option<&'a crate::key_arena::KeyRef>,
    /// Put, Del or Err.
    pub kind: ReplyKind,
    /// The payload: the value of a Put, the error's bytes of an Err, empty for a Del.
    pub payload: &'a [u8],
    /// The encoding of `payload` as its packed id and its schema's bytes: the value's for a Put,
    /// the error's for an Err.
    pub encoding: Option<(u32, Option<&'a [u8]>)>,
    /// The attachment a Put carried.
    pub attachment: Option<&'a [u8]>,
    /// The source a Put carried, `(zid, eid, sn)`.
    pub source_info: Option<&'a crate::sample::SourceInfo>,
    /// The value's timestamp, as its parts.
    pub timestamp: Option<TimestampParts<'a>>,
    /// The quality of service the reply was sent at, when the Response carried one.
    pub qos: Option<crate::sample::QosLevel>,
    /// The node that answered, its zid's bytes and its entity id, when the Response named it.
    pub responder: Option<(&'a [u8], u32)>,
    /// The node at the far end of the link the Response came over, as the link's handshake named
    /// it ([`ReplyView::link_peer`]).
    #[cfg(feature = "link-peer")]
    pub link_peer: Option<crate::session_zid::SessionZid>,
    /// The storage `payload` lies in, when a keeper may take a share of it instead of a copy.
    #[cfg(feature = "alloc")]
    pub payload_shared: Option<&'a crate::link::RxBytes>,
    /// The storage `attachment` lies in, as `payload_shared`.
    #[cfg(feature = "alloc")]
    pub attachment_shared: Option<&'a crate::link::RxBytes>,
    /// The timestamp stack the Response carried.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<&'a crate::ts_stack::TsStack>,
    /// Whether the Response came in over a link.
    #[cfg(feature = "pubsub-ts-stack")]
    pub routed: bool,
}

impl<'a> ReplyRef<'a> {
    /// What `view` hands, read once. The encoding is the one of the arm the reply is: the error's
    /// for an Err, the value's for a Put, and none for a Del, whose body carries none on the wire.
    /// The timestamp is read where the view holds it and, where it holds only the owned hint, off
    /// the hint.
    pub fn of(view: &'a dyn ReplyView) -> Self {
        let kind = view.kind();
        Self {
            rid: view.rid(),
            keyexpr: view.keyexpr(),
            held: view.keyexpr_held(),
            kind,
            payload: view.payload(),
            encoding: match kind {
                ReplyKind::Put => view.put_encoding(),
                ReplyKind::Err => view.err_encoding(),
                ReplyKind::Del => None,
            },
            attachment: view.attachment(),
            source_info: view.source_info(),
            #[cfg(feature = "alloc")]
            timestamp: view
                .timestamp_parts()
                .or_else(|| view.timestamp().map(TimestampParts::of)),
            #[cfg(not(feature = "alloc"))]
            timestamp: view.timestamp_parts(),
            qos: view.qos(),
            responder: view.responder(),
            #[cfg(feature = "link-peer")]
            link_peer: view.link_peer(),
            #[cfg(feature = "alloc")]
            payload_shared: view.payload_shared(),
            #[cfg(feature = "alloc")]
            attachment_shared: view.attachment_shared(),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: view.ts_stack(),
            #[cfg(feature = "pubsub-ts-stack")]
            routed: view.routed(),
        }
    }
}

/// A query a queryable is handed, as one value: zenoh-pico's `_z_query_t`.
#[derive(Clone, Copy)]
pub struct QueryRef<'a> {
    /// The id of the request, what every reply to the query echoes.
    pub rid: RequestId,
    /// The key the query asks, resolved.
    pub keyexpr: &'a str,
    /// The parameters, the query string after the key.
    pub parameters: Option<&'a [u8]>,
    /// The value the querier attached.
    pub payload: Option<&'a [u8]>,
    /// The encoding of `payload`, as its packed id and its schema's bytes.
    pub encoding: Option<(u32, Option<&'a [u8]>)>,
    /// The attachment.
    pub attachment: Option<&'a [u8]>,
    /// The source the querier claims, `(zid, eid, sn)`.
    pub source_info: Option<&'a crate::sample::SourceInfo>,
    /// The quality of service the query arrived with, what every reply to it starts from.
    pub qos: crate::sample::QosLevel,
    /// Whether the query was asked by this session, so a reply goes back to it and not onto a
    /// link: zenoh-pico's `_is_local`.
    pub is_local: bool,
    /// The zid the key of the link the query arrived on proved, when it proved one.
    pub requester: Option<[u8; 16]>,
    /// The node at the far end of the link the query came over, as the link's handshake named it
    /// ([`QueryView::link_peer`]).
    #[cfg(feature = "link-peer")]
    pub link_peer: Option<crate::session_zid::SessionZid>,
    /// The storage `payload` lies in, when a keeper may take a share of it instead of a copy.
    #[cfg(feature = "alloc")]
    pub payload_shared: Option<&'a crate::link::RxBytes>,
    /// The storage `attachment` lies in, as `payload_shared`.
    #[cfg(feature = "alloc")]
    pub attachment_shared: Option<&'a crate::link::RxBytes>,
    /// The timestamp stack the query carried.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<&'a crate::ts_stack::TsStack>,
}

impl<'a> QueryRef<'a> {
    /// What `view` hands, read once.
    pub fn of(view: &'a dyn QueryView) -> Self {
        Self {
            rid: view.rid(),
            keyexpr: view.keyexpr(),
            parameters: view.parameters(),
            payload: view.payload(),
            encoding: view.encoding_parts(),
            attachment: view.attachment(),
            source_info: view.source_info(),
            qos: view.qos(),
            is_local: view.is_local(),
            requester: view.requester(),
            #[cfg(feature = "link-peer")]
            link_peer: view.link_peer(),
            #[cfg(feature = "alloc")]
            payload_shared: view.payload_shared(),
            #[cfg(feature = "alloc")]
            attachment_shared: view.attachment_shared(),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: view.ts_stack(),
        }
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::query_sink::{BorrowedQuery, ProvenQuery};
    use crate::reply_sink::BorrowedReply;
    use crate::sample::{EncodingHint, QosLevel, SourceInfo, TimestampHint};

    /// A reply view with every accessor answered, each with its own value, its timestamp held as
    /// parts or only as the owned hint.
    struct Every {
        kind: ReplyKind,
        source: SourceInfo,
        hint: TimestampHint,
        parts: bool,
    }

    impl ReplyView for Every {
        fn rid(&self) -> RequestId {
            17
        }
        fn keyexpr(&self) -> &str {
            "demo/reply"
        }
        fn kind(&self) -> ReplyKind {
            self.kind
        }
        fn payload(&self) -> &[u8] {
            b"pay"
        }
        fn err_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
            Some((9, Some(&b"err"[..])))
        }
        fn put_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
            Some((3, Some(&b"put"[..])))
        }
        fn attachment(&self) -> Option<&[u8]> {
            Some(&b"att"[..])
        }
        fn source_info(&self) -> Option<&SourceInfo> {
            Some(&self.source)
        }
        fn timestamp_parts(&self) -> Option<TimestampParts<'_>> {
            self.parts.then_some(TimestampParts {
                time: 70,
                zid: &[0x70],
            })
        }
        fn timestamp(&self) -> Option<&TimestampHint> {
            Some(&self.hint)
        }
        fn responder(&self) -> Option<(&[u8], u32)> {
            Some((&[0x41, 0x42][..], 4))
        }
        fn qos(&self) -> Option<QosLevel> {
            Some(QosLevel::from_raw(0x1a))
        }
    }

    fn every(kind: ReplyKind, parts: bool) -> Every {
        Every {
            kind,
            source: SourceInfo::new(&[0x51, 0x52], 9, 41),
            hint: TimestampHint::new(5, &[0x11]).expect("a short id"),
            parts,
        }
    }

    /// The record of a reply holds every field its view hands. Turned red by a field
    /// `ReplyRef::of` drops or reads off the wrong accessor.
    #[test]
    fn a_reply_record_holds_every_field_its_view_hands() {
        let view = every(ReplyKind::Put, true);
        let reply = ReplyRef::of(&view);
        assert_eq!((reply.rid, reply.keyexpr), (17, "demo/reply"));
        assert_eq!(reply.kind, ReplyKind::Put);
        assert_eq!(reply.payload, b"pay");
        assert_eq!(reply.encoding, Some((3, Some(&b"put"[..]))));
        assert_eq!(reply.attachment, Some(&b"att"[..]));
        assert_eq!(reply.source_info, Some(&view.source));
        assert_eq!(
            reply.timestamp,
            Some(TimestampParts {
                time: 70,
                zid: &[0x70]
            })
        );
        assert_eq!(reply.qos, Some(QosLevel::from_raw(0x1a)));
        assert_eq!(reply.responder, Some((&[0x41u8, 0x42][..], 4)));
        assert!(reply.held.is_none());
        assert!(reply.payload_shared.is_none());
        assert!(reply.attachment_shared.is_none());
    }

    /// An Err reply's encoding is the error's, a Put's the value's, and a Del has none, whatever
    /// its view answers. Turned red by a record that reads one arm's encoding for another.
    #[test]
    fn a_reply_records_encoding_is_the_one_of_its_arm() {
        let err = every(ReplyKind::Err, true);
        assert_eq!(ReplyRef::of(&err).encoding, Some((9, Some(&b"err"[..]))));
        let put = every(ReplyKind::Put, true);
        assert_eq!(ReplyRef::of(&put).encoding, Some((3, Some(&b"put"[..]))));
        let del = every(ReplyKind::Del, true);
        assert_eq!(ReplyRef::of(&del).encoding, None);
    }

    /// A view that holds its timestamp only as the owned hint hands it as parts of the hint; one
    /// that holds parts hands those. Turned red by a record that reads only one of the two.
    #[test]
    fn a_reply_records_timestamp_is_read_where_it_lies_or_off_the_hint() {
        let hinted = every(ReplyKind::Put, false);
        let reply = ReplyRef::of(&hinted);
        assert_eq!(
            reply.timestamp,
            Some(TimestampParts {
                time: 5,
                zid: &[0x11]
            })
        );
    }

    /// A reply of loose borrowed fields reads into the record field for field, and what it does
    /// not hold reads as absent. Turned red by a default a record invents.
    #[test]
    fn a_borrowed_reply_reads_into_its_record() {
        let view = BorrowedReply {
            rid: 3,
            keyexpr: "demo/loose",
            kind: ReplyKind::Put,
            payload: b"v",
            err_encoding: None,
            attachment: Some(&b"a"[..]),
            put_encoding: Some((1, None)),
        };
        let reply = ReplyRef::of(&view);
        assert_eq!(
            (reply.rid, reply.keyexpr, reply.payload),
            (3, "demo/loose", &b"v"[..])
        );
        assert_eq!(reply.encoding, Some((1, None)));
        assert_eq!(reply.attachment, Some(&b"a"[..]));
        assert!(reply.source_info.is_none());
        assert!(reply.timestamp.is_none());
        assert!(reply.qos.is_none());
        assert!(reply.responder.is_none());
    }

    /// A kept reply holds every part of its record, its timestamp as a hint made of the parts, and
    /// an Err keeps the error's payload and encoding. Turned red by a part
    /// `InboundReply::from_record` drops or reads off another arm.
    #[test]
    fn a_kept_reply_holds_every_part_of_its_record() {
        use crate::reply::{InboundReply, InboundReplyBody};
        let view = every(ReplyKind::Put, true);
        let kept = InboundReply::from_record(&ReplyRef::of(&view));
        assert_eq!(
            (kept.rid, kept.keyexpr_literal.as_str()),
            (17, "demo/reply")
        );
        assert_eq!(kept.responder, Some((std::vec![0x41, 0x42], 4)));
        assert_eq!(kept.qos, Some(QosLevel::from_raw(0x1a)));
        match kept.body {
            InboundReplyBody::Put {
                payload,
                attachment,
                encoding,
                source_info,
                timestamp,
            } => {
                assert_eq!(payload.as_slice(), b"pay");
                assert_eq!(attachment.as_ref().map(|a| a.as_slice()), Some(&b"att"[..]));
                assert_eq!(encoding, Some((3, Some(b"put".to_vec()))));
                assert_eq!(source_info, Some(view.source.clone()));
                assert_eq!(timestamp, TimestampHint::new(70, &[0x70]));
            }
            other => panic!("a Put is kept as a Put, not {other:?}"),
        }

        let err = every(ReplyKind::Err, true);
        let kept = InboundReply::from_record(&ReplyRef::of(&err));
        match kept.body {
            InboundReplyBody::Err { encoding, payload } => {
                assert_eq!(payload, b"pay".to_vec());
                assert_eq!(encoding, Some((9, Some(b"err".to_vec()))));
            }
            other => panic!("an Err is kept as an Err, not {other:?}"),
        }
    }

    fn query<'a>(source: &'a SourceInfo, encoding: Option<&'a EncodingHint>) -> BorrowedQuery<'a> {
        BorrowedQuery {
            keyexpr: "demo/query",
            parameters: Some(&b"p=1"[..]),
            attachment: Some(&b"att"[..]),
            source_info: Some(source),
            payload: Some(&b"val"[..]),
            encoding,
            rid: 23,
            is_local: true,
            qos: QosLevel::from_raw(0x05),
        }
    }

    /// The record of a query holds every field its view hands, the encoding as parts of the hint
    /// the view holds. Turned red by a field `QueryRef::of` drops.
    #[test]
    fn a_query_record_holds_every_field_its_view_hands() {
        let source = SourceInfo::new(&[0x61], 2, 8);
        let hint = EncodingHint {
            packed_id: 7,
            schema: Some(b"s".to_vec()),
        };
        let view = query(&source, Some(&hint));
        let query = QueryRef::of(&view);
        assert_eq!((query.rid, query.keyexpr), (23, "demo/query"));
        assert_eq!(query.parameters, Some(&b"p=1"[..]));
        assert_eq!(query.payload, Some(&b"val"[..]));
        assert_eq!(query.encoding, Some((7, Some(&b"s"[..]))));
        assert_eq!(query.attachment, Some(&b"att"[..]));
        assert_eq!(query.source_info, Some(&source));
        assert_eq!(query.qos, QosLevel::from_raw(0x05));
        assert!(query.is_local);
        assert!(query.requester.is_none());
        assert!(query.payload_shared.is_none());
        assert!(query.attachment_shared.is_none());
    }

    /// A query as its link stands hands the zid the link proved and the encoding where the
    /// dispatcher read it, over the inner view's. Turned red by a record that reads the inner
    /// view past the proven one.
    #[test]
    fn a_proven_querys_record_holds_its_requester_and_its_encodings_parts() {
        let source = SourceInfo::new(&[0x61], 2, 8);
        let inner = query(&source, None);
        let proven = ProvenQuery {
            inner: &inner,
            peer: Some([0x33; 16]),
            encoding: Some((11, Some(&b"laid"[..]))),
        };
        let query = QueryRef::of(&proven);
        assert_eq!(query.requester, Some([0x33; 16]));
        assert_eq!(query.encoding, Some((11, Some(&b"laid"[..]))));
        assert_eq!(query.keyexpr, "demo/query");
    }
}

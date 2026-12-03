// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The node at the far end of the link a message came over, stated by the engine that read it.
//!
//! The session's tables read a message off a face's records and do not know the zid the face's
//! link was given at its handshake; the engine that holds the face does. It states the zid on the
//! view it hands on: a sample carries it as a field (`SampleRef::with_link_peer`), and a query
//! and a reply, whose views the tables build, are wrapped in [`LinkedQuery`] and [`LinkedReply`],
//! which answer it and are the inner view in every other way. A holder that keeps a reply past its
//! call keeps it with the reply (`reply_hold::HeldReply`).
//!
//! The link's peer is not the message's source: a message routed to this node names the node that
//! sent it (`source_info`, a reply's `responder`), and its link's peer is the node that forwarded
//! it to this one.

use crate::query_sink::QueryView;
use crate::reply_sink::{ReplyKind, ReplyView};
use crate::session_zid::SessionZid;

/// A query as the engine that read it hands it on: [`QueryView::link_peer`] answers `link_peer`,
/// and every other accessor is `inner`'s.
pub struct LinkedQuery<'a> {
    /// The query as the session's tables showed it.
    pub inner: &'a dyn QueryView,
    /// The node at the far end of the link the query came over, or `None` when the link named
    /// none.
    pub link_peer: Option<SessionZid>,
}

impl QueryView for LinkedQuery<'_> {
    fn keyexpr(&self) -> &str {
        self.inner.keyexpr()
    }
    fn parameters(&self) -> Option<&[u8]> {
        self.inner.parameters()
    }
    fn attachment(&self) -> Option<&[u8]> {
        self.inner.attachment()
    }
    #[cfg(feature = "storage-profile")]
    fn source_info(&self) -> Option<&crate::sample::SourceInfo> {
        self.inner.source_info()
    }
    fn payload(&self) -> Option<&[u8]> {
        self.inner.payload()
    }
    #[cfg(feature = "alloc")]
    fn payload_shared(&self) -> Option<&crate::link::RxBytes> {
        self.inner.payload_shared()
    }
    #[cfg(feature = "alloc")]
    fn attachment_shared(&self) -> Option<&crate::link::RxBytes> {
        self.inner.attachment_shared()
    }
    #[cfg(feature = "alloc")]
    fn encoding(&self) -> Option<&crate::sample::EncodingHint> {
        self.inner.encoding()
    }
    fn encoding_parts(&self) -> Option<(u32, Option<&[u8]>)> {
        self.inner.encoding_parts()
    }
    fn rid(&self) -> crate::wire_id::RequestId {
        self.inner.rid()
    }
    fn is_local(&self) -> bool {
        self.inner.is_local()
    }
    #[cfg(feature = "pubsub-ts-stack")]
    fn ts_stack(&self) -> Option<&crate::ts_stack::TsStack> {
        self.inner.ts_stack()
    }
    #[cfg(feature = "storage-profile")]
    fn qos(&self) -> crate::sample::QosLevel {
        self.inner.qos()
    }
    fn requester(&self) -> Option<[u8; 16]> {
        self.inner.requester()
    }
    fn link_peer(&self) -> Option<SessionZid> {
        self.link_peer
    }
}

/// A reply as the engine that read it hands it on: [`ReplyView::link_peer`] answers `link_peer`,
/// and every other accessor is `inner`'s.
pub struct LinkedReply<'a> {
    /// The reply as the session's tables showed it.
    pub inner: &'a dyn ReplyView,
    /// The node at the far end of the link the reply came over, or `None` when the link named
    /// none.
    pub link_peer: Option<SessionZid>,
}

impl ReplyView for LinkedReply<'_> {
    fn rid(&self) -> crate::wire_id::RequestId {
        self.inner.rid()
    }
    fn keyexpr(&self) -> &str {
        self.inner.keyexpr()
    }
    fn keyexpr_held(&self) -> Option<&crate::key_arena::KeyRef> {
        self.inner.keyexpr_held()
    }
    fn kind(&self) -> ReplyKind {
        self.inner.kind()
    }
    fn payload(&self) -> &[u8] {
        self.inner.payload()
    }
    fn err_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
        self.inner.err_encoding()
    }
    fn attachment(&self) -> Option<&[u8]> {
        self.inner.attachment()
    }
    fn put_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
        self.inner.put_encoding()
    }
    #[cfg(feature = "storage-profile")]
    fn source_info(&self) -> Option<&crate::sample::SourceInfo> {
        self.inner.source_info()
    }
    #[cfg(feature = "storage-profile")]
    fn timestamp_parts(&self) -> Option<crate::reply_stage::TimestampParts<'_>> {
        self.inner.timestamp_parts()
    }
    #[cfg(feature = "alloc")]
    fn timestamp(&self) -> Option<&crate::sample::TimestampHint> {
        self.inner.timestamp()
    }
    #[cfg(feature = "alloc")]
    fn payload_shared(&self) -> Option<&crate::link::RxBytes> {
        self.inner.payload_shared()
    }
    #[cfg(feature = "alloc")]
    fn attachment_shared(&self) -> Option<&crate::link::RxBytes> {
        self.inner.attachment_shared()
    }
    fn responder(&self) -> Option<(&[u8], u32)> {
        self.inner.responder()
    }
    #[cfg(feature = "storage-profile")]
    fn qos(&self) -> Option<crate::sample::QosLevel> {
        self.inner.qos()
    }
    #[cfg(feature = "pubsub-ts-stack")]
    fn ts_stack(&self) -> Option<&crate::ts_stack::TsStack> {
        self.inner.ts_stack()
    }
    #[cfg(feature = "pubsub-ts-stack")]
    fn routed(&self) -> bool {
        self.inner.routed()
    }
    fn link_peer(&self) -> Option<SessionZid> {
        self.link_peer
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::query_sink::{BorrowedQuery, ProvenQuery};
    use crate::reliability::Reliability;
    use crate::reply_sink::BorrowedReply;
    use crate::sample::QosLevel;
    use crate::sample_kind::SampleKind;
    use crate::sink::{SampleRef, SampleView};

    fn node(last: u8) -> SessionZid {
        SessionZid::new(&[0xc7, last]).expect("a zid")
    }

    fn query() -> BorrowedQuery<'static> {
        BorrowedQuery {
            keyexpr: "a/b",
            parameters: Some(b"x=1"),
            attachment: Some(b"att"),
            source_info: None,
            payload: Some(b"value"),
            encoding: None,
            rid: 42,
            is_local: false,
            qos: QosLevel::DEFAULT,
        }
    }

    fn reply() -> BorrowedReply<'static> {
        BorrowedReply {
            rid: 7,
            keyexpr: "a/b",
            kind: ReplyKind::Put,
            payload: b"answer",
            err_encoding: None,
            attachment: Some(b"att"),
            put_encoding: Some((3, None)),
        }
    }

    /// A query the engine states a link's peer for answers it and is its inner view otherwise;
    /// one whose link named none answers none, as a query the tables showed alone does. Turned red
    /// by a wrapper that answered the inner view's `link_peer` or dropped an accessor.
    #[test]
    fn a_linked_query_answers_its_link_peer_and_the_inner_view_otherwise() {
        let base = query();
        assert_eq!(base.link_peer(), None, "the tables name no link's peer");
        let linked = LinkedQuery {
            inner: &base,
            link_peer: Some(node(1)),
        };
        assert_eq!(linked.link_peer(), Some(node(1)));
        assert_eq!(linked.keyexpr(), "a/b");
        assert_eq!(linked.parameters(), Some(&b"x=1"[..]));
        assert_eq!(linked.attachment(), Some(&b"att"[..]));
        assert_eq!(linked.payload(), Some(&b"value"[..]));
        assert_eq!(linked.rid(), 42);
        assert!(!linked.is_local());
        let unnamed = LinkedQuery {
            inner: &base,
            link_peer: None,
        };
        assert_eq!(unnamed.link_peer(), None);
    }

    /// The view a queryable is handed over a linked query keeps its link's peer, and the zid a
    /// link's key proved stays apart from it. Turned red by `ProvenQuery` answering its own
    /// `None` in place of its inner view's.
    #[test]
    fn a_proven_query_hands_on_the_link_peer_of_its_inner_view() {
        let base = query();
        let linked = LinkedQuery {
            inner: &base,
            link_peer: Some(node(2)),
        };
        let proven = ProvenQuery {
            inner: &linked,
            peer: Some([9; 16]),
            encoding: None,
        };
        assert_eq!(proven.link_peer(), Some(node(2)));
        assert_eq!(proven.requester(), Some([9; 16]));
    }

    /// A reply the engine states a link's peer for answers it and is its inner view otherwise.
    #[test]
    fn a_linked_reply_answers_its_link_peer_and_the_inner_view_otherwise() {
        let base = reply();
        assert_eq!(base.link_peer(), None);
        let linked = LinkedReply {
            inner: &base,
            link_peer: Some(node(3)),
        };
        assert_eq!(linked.link_peer(), Some(node(3)));
        assert_eq!(linked.rid(), 7);
        assert_eq!(linked.keyexpr(), "a/b");
        assert_eq!(linked.kind(), ReplyKind::Put);
        assert_eq!(linked.payload(), b"answer");
        assert_eq!(linked.attachment(), Some(&b"att"[..]));
        assert_eq!(linked.put_encoding(), Some((3, None)));
    }

    /// A reply that hides its timestamp keeps its link's peer, as it keeps every part that is not
    /// the timestamp.
    #[test]
    fn a_reply_with_its_timestamp_hidden_keeps_its_link_peer() {
        let base = reply();
        let linked = LinkedReply {
            inner: &base,
            link_peer: Some(node(4)),
        };
        let hidden = crate::timestamp_visibility::HiddenReplyTimestamp(&linked);
        assert_eq!(hidden.link_peer(), Some(node(4)));
    }

    /// A reply a consolidating get holds keeps its link's peer, and the room it is copied out
    /// into hands it on. Turned red by `HeldReply::fill` not copying it.
    #[test]
    fn a_held_reply_keeps_its_link_peer() {
        let base = reply();
        let linked = LinkedReply {
            inner: &base,
            link_peer: Some(node(5)),
        };
        let mut hold = crate::reply_hold::HeldReplies::<u32, crate::bounded::Static>::default();
        crate::reply_hold::ReplyHold::hold(&mut hold.of(1), &linked, true).expect("held");
        let mut room = crate::reply_hold::HeldReply::room();
        assert!(hold.take_into(1, &mut room), "the reply held");
        assert_eq!(room.link_peer(), Some(node(5)));
    }

    /// A sample carries the link's peer its engine states, keeps it when its timestamp is hidden
    /// and when it is read again off its view, and carries none until one is stated.
    #[test]
    fn a_sample_carries_the_link_peer_its_engine_states() {
        let bare = SampleRef::new("a/b", b"p", SampleKind::Put, Reliability::Reliable);
        assert_eq!(bare.link_peer(), None, "none until the engine states one");
        let linked = bare.with_link_peer(Some(node(6)));
        assert_eq!(linked.link_peer(), Some(node(6)));
        assert_eq!(linked.without_timestamp().link_peer(), Some(node(6)));
        assert_eq!(SampleRef::of(&linked).link_peer(), Some(node(6)));
        let hidden = crate::timestamp_visibility::HiddenTimestamp(&linked);
        assert_eq!(hidden.link_peer(), Some(node(6)));
        assert_eq!(linked.with_link_peer(None).link_peer(), None);
    }
}

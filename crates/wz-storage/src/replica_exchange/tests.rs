// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use alloc::format;
use alloc::sync::Arc;
use alloc::vec;

use wz_session_core::sample::TimestampHint;

use super::*;
use crate::storage_backend::MemoryStorage;
use crate::storage_service::Lock;
use crate::storage_state::StorageState;

/// A wall-clock NTP64 instant of late 2025: the eras are read against it as against now.
const NOW: u64 = 1_765_000_000u64 << 32;

fn cfg() -> ReplicationConfig {
    ReplicationConfig::new("demo/**", None, 20, 5, 6, 30, 250)
}

fn state_with(keys: &[&str], now: u64) -> StorageState<MemoryStorage> {
    let mut st = StorageState::new(MemoryStorage::new()).unwrap();
    for (i, key) in keys.iter().enumerate() {
        st.process_put(
            Some(key),
            vec![i as u8],
            None,
            TimestampHint::new(now, &[0x01]).unwrap(),
        )
        .unwrap();
    }
    st
}

fn shared(st: StorageState<MemoryStorage>) -> SharedState<MemoryStorage> {
    Arc::new(Lock::new(st))
}

#[test]
fn digest_keyexpr_is_zenoh_formatted() {
    let config = cfg();
    // The zid renders as zenoh's ZenohId Display does: [0x01, 0xab] is the u128 0xab01.
    assert_eq!(
        digest_keyexpr(&config, &[0x01, 0xab]),
        format!("@-digest/ab01/{}", config.fingerprint().value())
    );
    assert_eq!(
        digest_subscribe_keyexpr(&config),
        format!("@-digest/*/{}", config.fingerprint().value())
    );
}

#[test]
fn digest_keyexpr_zid_hex_extracts_the_peer_zid() {
    let ke = digest_keyexpr(&cfg(), &[0x01, 0xab]);
    assert_eq!(digest_keyexpr_zid_hex(&ke), Some("ab01"));
    assert_eq!(digest_keyexpr_zid_hex("@-digest/ab01"), None, "missing fp");
    assert_eq!(digest_keyexpr_zid_hex("foo/ab01/9"), None, "wrong prefix");
    assert_eq!(digest_keyexpr_zid_hex("@-digest//9"), None, "empty zid");
    assert_eq!(
        digest_keyexpr_zid_hex("@-digest/ab01/9/x"),
        None,
        "trailing segment"
    );
    assert_eq!(digest_keyexpr_zid_hex("@-digest/a$*/9"), None, "wildcard");
    assert_eq!(digest_keyexpr_zid_hex("@-digest/**/9"), None, "wildcard");
    assert_eq!(digest_keyexpr_zid_hex("@-digest/ZZ/9"), None, "not hex");
}

#[test]
fn digest_frame_carries_the_current_digest_and_keyexpr() {
    let config = cfg();
    let state = shared(state_with(&["demo/a"], NOW));
    let (keyexpr, bytes) = digest_frame(&state, &config, &[0x01], NOW);
    assert_eq!(keyexpr, digest_keyexpr(&config, &[0x01]));
    let hot_upper = config.classify(NOW).0;
    let expected = state.with(|st| st.replication_digest(&config, hot_upper));
    assert_eq!(wire::decode(&bytes), Ok(expected));
}

#[test]
fn a_peer_with_a_key_this_replica_lacks_diverges() {
    let config = cfg();
    let hot_upper = config.classify(NOW).0;
    let mut local = state_with(&["demo/a"], NOW);
    let mut peer = state_with(&["demo/a", "demo/b"], NOW);
    let peer_bytes = wire::encode(&peer.replication_digest(&config, hot_upper));
    let expected = local
        .replication_digest(&config, hot_upper)
        .diff(peer.replication_digest(&config, hot_upper));
    assert!(expected.is_some());
    assert_eq!(
        peer_divergence(&shared(local), &config, &peer_bytes, NOW),
        expected
    );
}

#[test]
fn an_identical_peer_a_corrupt_digest_and_another_configuration_do_not_diverge() {
    let config = cfg();
    let hot_upper = config.classify(NOW).0;
    let mut local = state_with(&["demo/a"], NOW);
    let same = wire::encode(&local.replication_digest(&config, hot_upper));
    let state = shared(local);
    assert_eq!(peer_divergence(&state, &config, &same, NOW), None);
    assert_eq!(
        peer_divergence(&state, &config, &[0xff, 0x00, 0x01], NOW),
        None
    );
    let other = ReplicationConfig::new("other/**", None, 20, 5, 6, 30, 250);
    let other_bytes =
        wire::encode(&state_with(&["x/y"], NOW).replication_digest(&other, other.classify(NOW).0));
    assert_eq!(peer_divergence(&state, &config, &other_bytes, NOW), None);
}

#[cfg(feature = "storage-aligner")]
mod alignment {
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;

    use wz_session_core::query_mode::ConsolidationMode;
    use wz_session_core::query_sink::{AnswerParts, ErrParts, QueryRef, ReplyError, ReplyOut};
    use wz_session_core::sample::{EncodingHint, QosLevel};

    use super::*;
    use crate::storage_aligner::wire::{encode_alignment_query, encode_alignment_reply};
    use crate::storage_aligner::{
        Action, AlignmentFollowup, AlignmentQuery, AlignmentReply, EventMetadata,
    };

    /// `(keyexpr, payload, packed encoding id, attachment)` of one answer.
    type Recorded = (String, Vec<u8>, Option<u32>, Vec<u8>);

    #[derive(Default)]
    struct Recording {
        answers: Vec<Recorded>,
    }

    impl ReplyOut for Recording {
        fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
            self.answers.push((
                parts.key.unwrap_or_default().to_string(),
                parts.body.bytes().unwrap_or_default().to_vec(),
                parts.encoding.map(|e| e.packed_id),
                parts
                    .attachment
                    .map(|attachment| attachment.to_vec())
                    .unwrap_or_default(),
            ));
            Ok(())
        }
        fn send_err(&mut self, _parts: ErrParts<'_>) -> Result<(), ReplyError> {
            Ok(())
        }
        fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
    }

    fn query_view<'a>(keyexpr: &'a str, attachment: Option<&'a [u8]>) -> QueryRef<'a> {
        let mut view = QueryRef::new(1, keyexpr, QosLevel::DEFAULT);
        view.attachment = attachment;
        view
    }

    fn put_state(key: &str, payload: Vec<u8>) -> SharedState<MemoryStorage> {
        let mut st = StorageState::new(MemoryStorage::new()).unwrap();
        st.process_put(
            Some(key),
            payload,
            None,
            TimestampHint::new(NOW, &[0x01]).unwrap(),
        )
        .unwrap();
        shared(st)
    }

    #[test]
    fn the_aligner_keyexprs_are_zenoh_formatted() {
        let config = cfg();
        let fp = config.fingerprint().value();
        assert_eq!(
            aligner_keyexpr(&config, &[0x01, 0xab]),
            format!("@zid/ab01/{fp}/aligner")
        );
        assert_eq!(
            aligner_keyexpr_for_hex(&config, "ab01"),
            aligner_keyexpr(&config, &[0x01, 0xab])
        );
        assert_eq!(discovery_keyexpr(&config), format!("@zid/*/{fp}/aligner"));
        // The aligner a peer's digest names is the one the peer declares.
        let digest_ke = digest_keyexpr(&config, &[0x01, 0xab]);
        let hex = digest_keyexpr_zid_hex(&digest_ke).expect("a digest keyexpr");
        assert_eq!(
            aligner_keyexpr_for_hex(&config, hex),
            aligner_keyexpr(&config, &[0x01, 0xab])
        );
    }

    #[test]
    fn a_discovery_is_answered_with_the_replicas_zid_and_no_value() {
        let config = cfg();
        let state = put_state("demo/a", vec![1, 2, 3]);
        let ke = aligner_keyexpr(&config, &[0x07]);
        let query = encode_alignment_query(&AlignmentQuery::Discovery);
        let mut out = Recording::default();
        answer_alignment_into(
            &state,
            &config,
            &[0x07],
            &query_view(&ke, Some(query.as_slice())),
            &mut out,
            NOW,
        );
        assert_eq!(
            out.answers,
            vec![(
                ke,
                Vec::new(),
                None,
                encode_alignment_reply(&AlignmentReply::Discovery(vec![0x07]))
            )]
        );
    }

    #[test]
    fn an_all_query_is_answered_with_each_response_of_the_storage() {
        let config = cfg();
        let state = put_state("demo/a", vec![9, 8, 7]);
        let ke = aligner_keyexpr(&config, &[0x01]);
        let expected =
            state.with(|st| st.answer_alignment_query(&config, &AlignmentQuery::All, &[0x01], NOW));
        assert!(!expected.is_empty());
        let query = encode_alignment_query(&AlignmentQuery::All);
        let mut out = Recording::default();
        answer_alignment_into(
            &state,
            &config,
            &[0x01],
            &query_view(&ke, Some(query.as_slice())),
            &mut out,
            NOW,
        );
        assert_eq!(out.answers.len(), expected.len());
        for (got, response) in out.answers.iter().zip(&expected) {
            let (payload, encoding) = match &response.value {
                Some(v) => (v.payload.clone(), v.encoding.as_ref().map(|e| e.packed_id)),
                None => (Vec::new(), None),
            };
            assert_eq!(
                got,
                &(
                    ke.clone(),
                    payload,
                    encoding,
                    encode_alignment_reply(&response.reply)
                )
            );
        }
        assert!(out.answers.iter().any(|a| a.1 == [9, 8, 7]));
    }

    #[test]
    fn a_query_with_no_attachment_or_none_that_decodes_is_not_answered() {
        let config = cfg();
        let state = put_state("demo/a", vec![1]);
        let ke = aligner_keyexpr(&config, &[0x01]);
        for attachment in [None, Some(&[0xff, 0x00, 0x01][..])] {
            let mut out = Recording::default();
            answer_alignment_into(
                &state,
                &config,
                &[0x01],
                &query_view(&ke, attachment),
                &mut out,
                NOW,
            );
            assert!(out.answers.is_empty(), "{attachment:?}");
        }
    }

    #[test]
    fn a_discovery_is_asked_monotonic_and_every_other_query_unconsolidated() {
        assert_eq!(
            consolidation_for(&AlignmentQuery::Discovery),
            ConsolidationMode::Monotonic
        );
        assert_eq!(
            consolidation_for(&AlignmentQuery::All),
            ConsolidationMode::None
        );
        assert_eq!(
            consolidation_for(&AlignmentQuery::Events(Vec::new())),
            ConsolidationMode::None
        );
    }

    #[test]
    fn a_reply_with_no_attachment_or_none_that_decodes_is_skipped() {
        assert!(decode_alignment_reply_parts(None, &[], None).is_none());
        assert!(decode_alignment_reply_parts(Some(&[0xff, 0x00, 0x01][..]), &[], None).is_none());
    }

    #[test]
    fn a_metadata_reply_and_a_deletes_retrieval_carry_no_value() {
        let discovery = encode_alignment_reply(&AlignmentReply::Discovery(vec![0xaa]));
        let (reply, value) =
            decode_alignment_reply_parts(Some(discovery.as_slice()), &[], None).expect("decodes");
        assert!(matches!(reply, AlignmentReply::Discovery(_)));
        assert!(value.is_none());

        let delete = EventMetadata::delete(
            Some("demo/a".into()),
            TimestampHint::new(1, &[0x01]).unwrap(),
        );
        let attachment = encode_alignment_reply(&AlignmentReply::Retrieval(delete));
        let (_, value) =
            decode_alignment_reply_parts(Some(attachment.as_slice()), &[], None).expect("decodes");
        assert!(value.is_none(), "a Delete is applied from its metadata");
    }

    #[test]
    fn a_put_and_a_wildcard_puts_retrieval_carry_the_payload_and_encoding() {
        let config = cfg();
        let responses = put_state("demo/a", vec![1])
            .with(|st| st.answer_alignment_query(&config, &AlignmentQuery::All, &[0x01], NOW));
        let put = responses
            .into_iter()
            .find(|r| matches!(r.reply, AlignmentReply::Retrieval(_)))
            .expect("All yields a Retrieval")
            .reply;
        let wildcard = AlignmentReply::Retrieval(EventMetadata::wildcard(
            Some("demo/wild/**".into()),
            TimestampHint::new(1, &[0x01]).unwrap(),
            Action::WildcardPut("demo/wild/**".into()),
        ));
        for reply in [put, wildcard] {
            let attachment = encode_alignment_reply(&reply);
            let (_, value) = decode_alignment_reply_parts(
                Some(attachment.as_slice()),
                &[5, 6],
                Some((7, Some(&b"text/plain"[..]))),
            )
            .expect("decodes");
            let value = value.expect("a value");
            assert_eq!(value.payload, vec![5, 6]);
            assert_eq!(
                value.encoding,
                Some(EncodingHint {
                    packed_id: 7,
                    schema: Some(b"text/plain".to_vec()),
                })
            );
        }
    }

    #[test]
    fn each_followup_leads_to_its_query() {
        let config = cfg();
        let ke = "@zid/01/9/aligner";
        assert!(
            super::super::alignment::next_query(AlignmentFollowup::Done, ke, &config).is_none()
        );
        let (same, query) = super::super::alignment::next_query(
            AlignmentFollowup::Query(AlignmentQuery::All),
            ke,
            &config,
        )
        .expect("a finer query");
        assert_eq!(same, ke);
        assert!(matches!(query, AlignmentQuery::All));
        let (found, query) = super::super::alignment::next_query(
            AlignmentFollowup::DiscoveredReplica(vec![0x01]),
            ke,
            &config,
        )
        .expect("a discovered replica");
        assert_eq!(found, aligner_keyexpr(&config, &[0x01]));
        assert!(matches!(query, AlignmentQuery::All));
    }

    /// The source answers what the pass asks, through the encodings both sides use; the
    /// destination ends with the source's digest. Turned red by a pass that drops a followup or
    /// a reply.
    #[test]
    fn a_pass_converges_the_destination_to_the_source() {
        let config = cfg();
        let source = put_state("demo/a", vec![9, 8, 7]);
        let dest = shared(StorageState::new(MemoryStorage::new()).unwrap());
        let ke = aligner_keyexpr(&config, &[0x01]);
        let mut pass = AlignmentPass::new(ke.clone(), AlignmentQuery::All);
        let mut asked = 0;
        while let Some(ask) = pass.next_ask() {
            asked += 1;
            assert_eq!(ask.keyexpr, ke);
            let mut out = Recording::default();
            answer_alignment_into(
                &source,
                &config,
                &[0x01],
                &query_view(&ask.keyexpr, Some(ask.attachment.as_slice())),
                &mut out,
                NOW,
            );
            let replies = out
                .answers
                .iter()
                .filter_map(|(_, payload, encoding, attachment)| {
                    decode_alignment_reply_parts(
                        Some(attachment.as_slice()),
                        payload,
                        encoding.map(|id| (id, None)),
                    )
                })
                .collect();
            pass.answered(&ask, replies, &dest, &config);
        }
        assert!(asked >= 1);
        let hot = config.classify(NOW).0;
        assert_eq!(
            dest.with(|st| st.replication_digest(&config, hot)),
            source.with(|st| st.replication_digest(&config, hot))
        );
    }

    /// Turned red by a Discovery that keeps a second reply, which would start a second full pull.
    #[test]
    fn a_discovery_takes_its_first_reply_alone() {
        let config = cfg();
        let dest = shared(StorageState::new(MemoryStorage::new()).unwrap());
        let mut pass = AlignmentPass::new(discovery_keyexpr(&config), AlignmentQuery::Discovery);
        let ask = pass.next_ask().expect("the discovery");
        assert_eq!(ask.consolidation, ConsolidationMode::Monotonic);
        let replies = [vec![0x01], vec![0x02]]
            .into_iter()
            .map(|zid| (AlignmentReply::Discovery(zid), None))
            .collect();
        pass.answered(&ask, replies, &dest, &config);
        let next = pass.next_ask().expect("the replica found first is pulled");
        assert_eq!(next.keyexpr, aligner_keyexpr(&config, &[0x01]));
        assert_eq!(
            next.attachment,
            encode_alignment_query(&AlignmentQuery::All)
        );
        assert!(pass.next_ask().is_none(), "and no other");
    }

    /// A peer that answers every query with a replica to pull grows the tree without end; the
    /// pass stops at its bound. Turned red by a pass that asks past it.
    #[test]
    fn a_pass_asks_no_more_than_its_bound() {
        let config = cfg();
        let dest = shared(StorageState::new(MemoryStorage::new()).unwrap());
        let mut pass = AlignmentPass::new(aligner_keyexpr(&config, &[0x01]), AlignmentQuery::All);
        let mut asked = 0;
        while let Some(ask) = pass.next_ask() {
            asked += 1;
            let replies = vec![(AlignmentReply::Discovery(vec![0x02]), None)];
            pass.answered(&ask, replies, &dest, &config);
        }
        assert_eq!(asked, MAX_ALIGNMENT_QUERIES);
    }
}

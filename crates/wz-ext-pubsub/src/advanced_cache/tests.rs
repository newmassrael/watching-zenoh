use super::*;
use wz_session_core::query_sink::{AnswerParts, ErrParts, QueryRef, ReplyError};
use wz_session_core::reply_pass::ReplyPass;
use wz_session_core::reply_stage::{ReplyBounds, ReplyParts};

/// A recorded source identity `(zid_prefix, eid, sn)`, or `None` when the
/// reply carried none.
type RecSource = Option<(Vec<u8>, u32, u32)>;
/// One Del-arm emission: `(keyexpr, timestamp, source_info)`.
type RecDel = (String, u64, RecSource);

/// R311y562 — one recorded emission's value metadata:
/// `(encoding packed_id + schema, attachment)`.
type RecMeta = (Option<(u32, Option<Vec<u8>>)>, Option<Vec<u8>>);

/// Shared `ReplyOut` recorder for the `answer_from_ring` integration
/// tests: captures each reply's `(keyexpr, payload)` and its source
/// identity `(zid_prefix, eid, sn)` (or `None`).
///
/// R311y561 — `arms` records which reply ARM each emission took, in emit
/// order, and `dels` the Del arm's own `(keyexpr, timestamp, source_info)`.
/// Without `arms` a Del replayed on the Put arm (the pre-y561 behaviour, and
/// the resurrect-a-deleted-key bug) is INVISIBLE to a recorder that only
/// collects `(keyexpr, payload)` — a cached Del carries an empty payload, so
/// it would land in `keyed` as `("demo/k", vec![])` and read as a legitimate
/// empty Put.
#[derive(Default)]
struct Rec {
    keyed: Vec<(String, Vec<u8>)>,
    sourced: Vec<RecSource>,
    arms: Vec<&'static str>,
    dels: Vec<RecDel>,
    /// R311y562 — the encoding + attachment each emission carried, in emit
    /// order, read from the answer itself, so a test can tell "the cache
    /// dropped it" from "the recorder dropped it".
    metas: Vec<RecMeta>,
}
impl ReplyOut for Rec {
    fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
        let Some(keyexpr) = parts.key else {
            // An answer under the query's own key is not the cache's: recorded by arm alone.
            match parts.body.bytes() {
                Some(payload) => {
                    self.keyed.push((String::new(), payload.to_vec()));
                    self.arms.push("put");
                }
                None => self.arms.push("bare-del"),
            }
            return Ok(());
        };
        self.metas.push((
            parts
                .encoding
                .map(|e| (e.packed_id, e.schema.map(<[u8]>::to_vec))),
            parts.attachment.map(<[u8]>::to_vec),
        ));
        let source = parts
            .source_info
            .map(|si| (si.zid_prefix().to_vec(), si.eid, si.sn));
        let time = parts
            .timestamp
            .expect("the cache always stamps a timestamp")
            .time;
        match parts.body.bytes() {
            Some(payload) => {
                self.keyed.push((keyexpr.to_string(), payload.to_vec()));
                self.sourced.push(source);
                self.arms.push("put");
            }
            None => {
                self.dels.push((keyexpr.to_string(), time, source));
                self.arms.push("del");
            }
        }
        Ok(())
    }
    fn send_err(&mut self, _: ErrParts<'_>) -> Result<(), ReplyError> {
        Ok(())
    }
    fn with_responder(&mut self, _: &[u8], _: u32) {}
    fn clear_responder(&mut self) {}
    fn responder(&self) -> Option<(&[u8], u32)> {
        None
    }
}

/// A query on `demo/k` carrying `params`.
fn query(params: Option<&'static [u8]>) -> QueryRef<'static> {
    QueryRef {
        parameters: params,
        is_local: true,
        ..QueryRef::new(0, "demo/k", QosLevel::DEFAULT)
    }
}

/// R311y442 REWROTE this test, and the old expectation is the diagnosis: it
/// fed `_sn=10..20&_max=5` and asserted BOTH keys came back, certifying the
/// `&` dialect as the cache's contract. The querier side joined on `&` too,
/// so wz agreed with wz and neither agreed with upstream. The fixture here is
/// now the byte string a real zenoh advanced subscriber sends — `;`-separated
/// and terminated by the bare `_anyke` flag.
#[test]
fn cache_params_extracts_selectors() {
    let zenoh_shaped = cache_params(Some(b"_sn=10..20;_max=5;_anyke"));
    assert_eq!(zenoh_shaped.sn, Some("10..20"));
    assert_eq!(zenoh_shaped.max, Some("5"));
    assert_eq!(zenoh_shaped.time, None);
    assert_eq!(cache_params(Some(b"_sn=10..20")).max, None);
    assert_eq!(cache_params(None).sn, None);
}

/// The three parameters are read in one walk, each its key's first occurrence as upstream's
/// `find` gives it, and a list that is not UTF-8 carries none. Turned red by a walk that lets a
/// later occurrence overwrite the first, or one that reads a key out of a list it cannot read.
#[test]
fn cache_params_take_each_keys_first_occurrence() {
    let read = cache_params(Some(b"_time=[now(-1s)..];_max=2;_sn=3..;_max=9;_sn=7"));
    assert_eq!(read.time, Some("[now(-1s)..]"));
    assert_eq!(read.max, Some("2"));
    assert_eq!(read.sn, Some("3.."));
    let unread = cache_params(Some(b"_max=2;\xff"));
    assert_eq!((unread.sn, unread.max, unread.time), (None, None, None));
}

#[test]
fn parse_sn_range_mirrors_decode_range() {
    assert_eq!(parse_sn_range("10..20"), (Some(10), Some(20)));
    assert_eq!(parse_sn_range("10.."), (Some(10), None));
    assert_eq!(parse_sn_range("..20"), (None, Some(20)));
    assert_eq!(parse_sn_range(".."), (None, None));
    assert_eq!(parse_sn_range("7"), (Some(7), Some(7)));
}

/// A selector's value is read in `u32`'s grammar, as upstream reads `_sn` and `_max`: a leading
/// `+` and leading zeros are a number; a sign, a space, an empty side, a fraction or a value past
/// `u32` is none, and a side that is none is open.
#[test]
fn a_selector_value_is_read_as_a_u32_is() {
    for text in [
        "0",
        "7",
        "+7",
        "007",
        "4294967295",
        "4294967296",
        "-1",
        " 7",
        "7 ",
        "",
        "+",
        "x",
        "1e3",
        "1.5",
    ] {
        assert_eq!(selector_u32(text), text.parse::<u32>().ok(), "{text:?}");
    }
    assert_eq!(selector_u32("+7"), Some(7));
    assert_eq!(selector_u32("4294967296"), None);
    assert_eq!(parse_sn_range("+3..4294967296"), (Some(3), None));
    assert_eq!(parse_sn_range("-1..2"), (None, Some(2)));
    assert_eq!(parse_sn_range(" 5"), (None, None));
}

/// A `_max` past `u32` caps nothing, as no `_max` does, and one with a leading `+` caps as its
/// number does.
#[test]
fn a_max_past_u32_caps_nothing_and_a_signed_one_caps_by_its_number() {
    let ring = test_ring::HeapRing::new(1024);
    let store = ring_store(&ring, 4);
    for sn in 0..3u32 {
        keep_plain(&store, sn);
    }
    assert_eq!(answered(&store, None), vec![0, 1, 2]);
    assert_eq!(answered(&store, Some(b"_max=4294967296")), vec![0, 1, 2]);
    assert_eq!(answered(&store, Some(b"_max=-1")), vec![0, 1, 2]);
    assert_eq!(answered(&store, Some(b"_max=+2")), vec![1, 2]);
    assert_eq!(answered(&store, Some(b"_sn=+1..+1")), vec![1]);
}

/// A bounded `_sn` range holds a sample's sn at both of its ends and refuses one past either, an
/// open end refuses none on its side, a sample with no sn is held only by an unbounded range, and
/// no range holds every sample.
#[test]
fn sample_matches_sn_holds_both_ends_of_a_range() {
    let range = Some((Some(10), Some(20)));
    assert!(sample_matches_sn(Some(10), range), "the lower end is in");
    assert!(sample_matches_sn(Some(20), range), "the upper end is in");
    assert!(!sample_matches_sn(Some(9), range), "under the lower end");
    assert!(!sample_matches_sn(Some(21), range), "past the upper end");
    assert!(
        sample_matches_sn(Some(u32::MAX), Some((Some(10), None))),
        "an open upper end refuses none"
    );
    assert!(
        sample_matches_sn(Some(0), Some((None, Some(20)))),
        "an open lower end refuses none"
    );
    assert!(!sample_matches_sn(None, range), "no sn is outside a bound");
    assert!(sample_matches_sn(None, Some((None, None))));
    assert!(sample_matches_sn(None, None));
}

/// Integration over `answer_from_ring`: a populated ring + a synthetic
/// query exercise the `_sn` filter, the `_max` cap, and the
/// timestamp-stamped reply fan together.
#[test]
fn answer_from_ring_filters_and_replies() {
    let mut ring = VecDeque::new();
    for sn in 0..3u32 {
        ring.push_back(CachedSample::new(
            "demo/k",
            vec![sn as u8],
            Some(SourceInfo::new(&[0x07], 9, sn)),
            TimestampHint::new(100 + sn as u64, &[1]).unwrap(),
            SampleKind::Put,
        ));
    }

    // `_sn=1..` → sn 1 and 2, oldest-first. (No `_time` param, so the
    // `now` argument is irrelevant here — passed `0`.)
    let mut out = Rec::default();
    answer_from_ring(
        &ring,
        &query(Some(b"_sn=1..")),
        &mut out,
        0,
        RepliesConfig::default(),
        &TimeGrammar(wz_session_core::time_range::core_float),
    );
    assert_eq!(
        out.keyed,
        vec![
            ("demo/k".to_string(), vec![1]),
            ("demo/k".to_string(), vec![2])
        ]
    );

    // `_max=1` → only the newest (sn 2).
    let mut out = Rec::default();
    answer_from_ring(
        &ring,
        &query(Some(b"_max=1")),
        &mut out,
        0,
        RepliesConfig::default(),
        &TimeGrammar(wz_session_core::time_range::core_float),
    );
    assert_eq!(out.keyed, vec![("demo/k".to_string(), vec![2])]);

    // No params → all three, each carrying its source_info (zid, eid, sn)
    // so a recovery subscriber can re-key / reorder the retransmissions.
    let mut out = Rec::default();
    answer_from_ring(
        &ring,
        &query(None),
        &mut out,
        0,
        RepliesConfig::default(),
        &TimeGrammar(wz_session_core::time_range::core_float),
    );
    assert_eq!(out.keyed.len(), 3);
    assert_eq!(
        out.sourced,
        vec![
            Some((vec![0x07], 9, 0)),
            Some((vec![0x07], 9, 1)),
            Some((vec![0x07], 9, 2)),
        ],
        "each recovery reply carries the cached sample's source_info",
    );
}

/// R311y561 — a cached DELETE replays on the Del arm, under its own key,
/// carrying its timestamp and its `(zid, eid, sn)`.
///
/// The assertion that carries the weight is `arms`, not the payloads: a Del
/// replayed on the Put arm emits `("demo/k", vec![])`, which a
/// payload-only recorder cannot tell from a legitimate empty Put — and that
/// mistake is exactly the one that resurrects a deleted key on the
/// recovering subscriber. Point the reply arm at `AnswerParts::keyed_sourced`
/// unconditionally (the pre-y561 shape) and this test fails on `arms` while
/// `keyed` still looks plausible.
///
/// The kind-agnostic `_sn` filter is asserted too: the Del occupies sn 1
/// like any other sample, so `_sn=1..` starts AT it. Excluding deletes from
/// the range would re-open the apparent gap the shared sn counter exists to
/// close.
#[test]
fn cached_delete_replays_on_the_del_arm() {
    // sn 0 Put, sn 1 DEL, sn 2 Put — one mixed stream from one publisher.
    let mut ring = VecDeque::new();
    for sn in 0..3u32 {
        let kind = if sn == 1 {
            SampleKind::Del
        } else {
            SampleKind::Put
        };
        ring.push_back(CachedSample::new(
            "demo/k",
            if kind == SampleKind::Del {
                Vec::new()
            } else {
                vec![sn as u8]
            },
            Some(SourceInfo::new(&[0x07], 9, sn)),
            TimestampHint::new(100 + sn as u64, &[1]).unwrap(),
            kind,
        ));
    }

    let mut out = Rec::default();
    answer_from_ring(
        &ring,
        &query(None),
        &mut out,
        0,
        RepliesConfig::default(),
        &TimeGrammar(wz_session_core::time_range::core_float),
    );

    assert_eq!(
        out.arms,
        vec!["put", "del", "put"],
        "the retained kind decides the reply arm, in ring order"
    );
    assert_eq!(
        out.keyed,
        vec![
            ("demo/k".to_string(), vec![0]),
            ("demo/k".to_string(), vec![2])
        ],
        "only the two Puts carry a payload; the Del never reaches the Put arm"
    );
    assert_eq!(
        out.dels,
        vec![("demo/k".to_string(), 101, Some((vec![0x07], 9, 1)))],
        "the Del reply carries its own concrete key, its timestamp, and its \
         (zid, eid, sn) — the identity the subscriber re-keys it by"
    );

    // The `_sn` range is kind-agnostic: `_sn=1..` starts at the DELETE.
    let mut out = Rec::default();
    answer_from_ring(
        &ring,
        &query(Some(b"_sn=1..")),
        &mut out,
        0,
        RepliesConfig::default(),
        &TimeGrammar(wz_session_core::time_range::core_float),
    );
    assert_eq!(
        out.arms,
        vec!["del", "put"],
        "a Del occupies its sequence number like any other sample, so a \
         recovery range starting at it replays it"
    );

    // ... and so is `_max`, which counts the Del as one of the newest.
    let mut out = Rec::default();
    answer_from_ring(
        &ring,
        &query(Some(b"_max=2")),
        &mut out,
        0,
        RepliesConfig::default(),
        &TimeGrammar(wz_session_core::time_range::core_float),
    );
    assert_eq!(out.arms, vec!["del", "put"], "_max counts the Del");
}

/// R311y562 — a recovery reply carries the cached sample's ENCODING and
/// ATTACHMENT, and a cached DELETE carries neither.
///
/// The Put half is the closing of the y561 residual: before this the ring
/// retained neither field and `answer_from_ring` passed a hard-coded `None`
/// encoding with no attachment slot at all, so every recovered sample
/// arrived rendered as the peer's DEFAULT content type with its side-band
/// silently gone. Revert either `with_encoding` / `with_attachment` in
/// `answer_from_ring`'s `meta` chain and the corresponding `metas` entry
/// goes `None` while every other assertion in this file still passes —
/// which is why the fields are asserted by VALUE and not merely for
/// presence.
///
/// The Del half is a claim about the WIRE, not about the cache: a Del body
/// emits no attachment ext (`has_attachment = _is_put && ..`) and no
/// encoding (read only inside the `_is_put` branch),
/// `vendor/zenoh-pico/src/protocol/codec/message.c:263,269-276`. So the
/// `(None, None)` asserted for the Del is upstream parity, and a future
/// round that "fixes" it by threading either field would be building
/// something the codec discards.
#[test]
fn recovery_reply_carries_encoding_and_attachment() {
    let enc = EncodingHint {
        packed_id: 0x0B,
        schema: Some(b"utf8".to_vec()),
    };
    let mut ring = VecDeque::new();
    // sn 0: a Put carrying BOTH metadata fields.
    ring.push_back(
        CachedSample::new(
            "demo/k",
            vec![0xAA],
            Some(SourceInfo::new(&[0x07], 9, 0)),
            TimestampHint::new(100, &[1]).unwrap(),
            SampleKind::Put,
        )
        .with_encoding(Some(enc.clone()))
        .with_attachment(Some(b"side-band".to_vec())),
    );
    // sn 1: a Put carrying NEITHER — the honest-absence arm, so a green
    // result cannot come from the recorder inventing a default.
    ring.push_back(CachedSample::new(
        "demo/k",
        vec![0xBB],
        Some(SourceInfo::new(&[0x07], 9, 1)),
        TimestampHint::new(101, &[1]).unwrap(),
        SampleKind::Put,
    ));
    // sn 2: a DELETE. Carries neither by construction (the wire's rule).
    ring.push_back(CachedSample::new(
        "demo/k",
        Vec::new(),
        Some(SourceInfo::new(&[0x07], 9, 2)),
        TimestampHint::new(102, &[1]).unwrap(),
        SampleKind::Del,
    ));

    let mut out = Rec::default();
    answer_from_ring(
        &ring,
        &query(None),
        &mut out,
        0,
        RepliesConfig::default(),
        &TimeGrammar(wz_session_core::time_range::core_float),
    );

    assert_eq!(out.arms, vec!["put", "put", "del"], "ring order preserved");
    assert_eq!(
        out.metas,
        vec![
            (
                Some((0x0B, Some(b"utf8".to_vec()))),
                Some(b"side-band".to_vec())
            ),
            (None, None),
            (None, None),
        ],
        "the recovery reply replays the cached encoding + attachment by \
         value; a sample that carried neither replays neither; and a Del \
         carries neither because a Del body encodes neither",
    );
}

#[test]
fn sn_filter_includes_and_excludes() {
    // No range → all (incl un-sequenced).
    assert!(sample_matches_sn(Some(5), None));
    assert!(sample_matches_sn(None, None));
    // Unbounded `..` → all.
    assert!(sample_matches_sn(Some(5), Some((None, None))));
    // Open upper (`10..`): recovery's main form.
    assert!(sample_matches_sn(Some(10), Some((Some(10), None))));
    assert!(!sample_matches_sn(Some(9), Some((Some(10), None))));
    // Closed range.
    assert!(sample_matches_sn(Some(15), Some((Some(10), Some(20)))));
    assert!(!sample_matches_sn(Some(21), Some((Some(10), Some(20)))));
    // Bounded range needs a present sn.
    assert!(!sample_matches_sn(None, Some((Some(10), None))));
}

/// The cache filter resolves a `_time` value the way the selector's own grammar
/// does (`crate::time_range` carries the grammar's tests): the wz
/// history-query form, an absolute RFC3339 bound and the `[t;duration]` form
/// all FILTER now, where the first used to be the only one that did.
#[test]
fn the_cache_filter_resolves_every_form_the_grammar_accepts() {
    let now = 1_000u64 << 32; // NTP64 = 1000 wall-clock seconds
    let filter = |selector: &str| {
        time_range::parse(selector).map(|r| time_range::resolve(r, ntp64_to_system_time(now)))
    };
    let at = |secs: u64| secs << 32;
    // `[now(-30s)..]` keeps 970s and later: the wz history-query form.
    let recent = filter("[now(-30s)..]");
    assert!(sample_matches_time(at(970), recent));
    assert!(sample_matches_time(at(1_000), recent));
    assert!(!sample_matches_time(at(969), recent));
    // Exclusive both ends: `]now(-2m)..now(-1m)[` is 880s..940s, ends excluded.
    let window = filter("]now(-2m)..now(-1m)[");
    assert!(sample_matches_time(at(881), window));
    assert!(sample_matches_time(at(939), window));
    assert!(!sample_matches_time(at(880), window));
    assert!(!sample_matches_time(at(940), window));
    // An offset that reaches before the epoch holds everything up to it.
    assert!(sample_matches_time(at(1), filter("[now(-2000s)..]")));
    // An absolute bound: 2024-01-01T00:00:00Z is 1704067200s.
    let absolute = filter("[2024-01-01T00:00:00Z..]");
    assert!(sample_matches_time(at(1_704_067_200), absolute));
    assert!(!sample_matches_time(at(1_704_067_199), absolute));
    // The duration form: one hour from 2024-01-01T00:00:00Z, both ends held.
    let hour = filter("[2024-01-01T00:00:00Z;1h]");
    assert!(sample_matches_time(at(1_704_067_200 + 3_600), hour));
    assert!(!sample_matches_time(at(1_704_067_200 + 3_601), hour));
    // A value zenoh's parser rejects is no range: every sample replies.
    for bad in ["now(-30s)", "[now(-30s)]", "[bogus..]", "[;1h]", ""] {
        let range = filter(bad);
        assert!(range.is_none(), "{bad:?}");
        assert!(sample_matches_time(at(1), range), "{bad:?}");
    }
}

#[test]
fn time_filter_includes_and_excludes() {
    let now = ntp64_to_system_time(100u64 << 32);
    let threshold = 70u64 << 32; // = now(100s) - 30s
                                 // No range -> all.
    assert!(sample_matches_time(60u64 << 32, None));
    // [70s, unbounded): 80s in, 60s out, 70s in (inclusive).
    let r = time_range::parse("[now(-30s)..]").map(|r| time_range::resolve(r, now));
    assert!(sample_matches_time(80u64 << 32, r));
    assert!(sample_matches_time(threshold, r));
    assert!(!sample_matches_time(60u64 << 32, r));
    // Exclusive lower bound drops the boundary sample.
    let rex = time_range::parse("]now(-30s)..]").map(|r| time_range::resolve(r, now));
    assert!(!sample_matches_time(threshold, rex));
}

/// Integration: `answer_from_ring` actually applies the `_time` filter in
/// its reply chain. A ring spanning three wall-clock seconds + a
/// `_time=[now(-30s)..]` query (now = 100s) replies only the samples newer
/// than 70s, oldest-first.
#[test]
fn answer_from_ring_applies_time_filter() {
    let now = 100u64 << 32;
    let mut ring = VecDeque::new();
    for (i, secs) in [60u64, 80, 100].into_iter().enumerate() {
        ring.push_back(CachedSample::new(
            "demo/k",
            vec![i as u8],
            Some(SourceInfo::new(&[0x07], 9, i as u32)),
            TimestampHint::new(secs << 32, &[1]).unwrap(),
            SampleKind::Put,
        ));
    }
    let mut out = Rec::default();
    answer_from_ring(
        &ring,
        &query(Some(b"_time=[now(-30s)..]")),
        &mut out,
        now,
        RepliesConfig::default(),
        &TimeGrammar(wz_session_core::time_range::core_float),
    );
    // threshold = 70s -> the 80s (payload 1) + 100s (payload 2) samples;
    // the 60s (payload 0) sample is dropped.
    assert_eq!(
        out.keyed,
        vec![
            ("demo/k".to_string(), vec![1]),
            ("demo/k".to_string(), vec![2]),
        ],
        "the _time filter drops the out-of-range sample"
    );
}

/// The numbers of a `_time` selector are read by the reader the handler was given: one that
/// reads every number as a minute moves the window's start, and one that refuses them leaves the
/// query with no time filter. Turned red by an answer that reads with core's reader whatever it
/// was handed.
#[test]
fn answer_from_ring_reads_the_time_with_the_reader_named() {
    fn a_minute(_text: &str) -> Result<f64, wz_session_core::time_range::FloatError> {
        Ok(60.0)
    }
    fn refuses(_text: &str) -> Result<f64, wz_session_core::time_range::FloatError> {
        Err(wz_session_core::time_range::FloatError::Invalid)
    }
    let now = 100u64 << 32;
    let mut ring = VecDeque::new();
    for (i, secs) in [30u64, 60, 100].into_iter().enumerate() {
        ring.push_back(CachedSample::new(
            "demo/k",
            vec![i as u8],
            Some(SourceInfo::new(&[0x07], 9, i as u32)),
            TimestampHint::new(secs << 32, &[1]).unwrap(),
            SampleKind::Put,
        ));
    }
    let payloads = |read: wz_session_core::time_range::FloatRead| {
        let mut out = Rec::default();
        answer_from_ring(
            &ring,
            &query(Some(b"_time=[now(-30s)..]")),
            &mut out,
            now,
            RepliesConfig::default(),
            &TimeGrammar(read),
        );
        out.keyed
            .into_iter()
            .map(|(_, p)| p[0])
            .collect::<Vec<u8>>()
    };
    assert_eq!(payloads(wz_session_core::time_range::core_float), vec![2]);
    assert_eq!(
        payloads(a_minute),
        vec![1, 2],
        "the window starts a minute back"
    );
    assert_eq!(payloads(refuses), vec![0, 1, 2], "no window at all");
}

/// The handler a store gives out reads "now" from the function it was given, once per query,
/// and from nothing else: a store built in this crate has no clock of its own, so the same ring
/// answers a `_time` window differently as the host's clock moves.
#[test]
fn the_query_handler_reads_now_from_the_host_and_from_nothing_else() {
    use std::sync::atomic::{AtomicU64, Ordering};

    let store = CacheStore::new(CacheConfig {
        max_samples: 8,
        ..CacheConfig::default()
    });
    for (i, secs) in [60u64, 80, 100].into_iter().enumerate() {
        store.cache_sample(CachedSample::new(
            "demo/k",
            vec![i as u8],
            None,
            TimestampHint::new(secs << 32, &[1]).unwrap(),
            SampleKind::Put,
        ));
    }
    let clock = Arc::new(AtomicU64::new(100u64 << 32));
    let host_clock = Arc::clone(&clock);
    let handler = store.query_handler(move || host_clock.load(Ordering::SeqCst));
    let asked = query(Some(b"_time=[now(-30s)..]"));

    let mut out = Rec::default();
    handler(&asked, &mut out);
    assert_eq!(out.keyed.len(), 2, "at 100s the window holds 80s and 100s");

    // The host's clock moves and the same ring answers for the new now.
    clock.store(200u64 << 32, Ordering::SeqCst);
    let mut out = Rec::default();
    handler(&asked, &mut out);
    assert!(out.keyed.is_empty(), "at 200s the window holds none");
}

/// R2596 — `replies_config` OVERRIDES the query's QoS on every cache reply,
/// on BOTH arms, and an ordinary reply on the same responder still
/// inherits.
///
/// This is the case that separates this round from R2594's. There a reply
/// INHERITED its query's QoS, and a cache that only inherited would pass
/// any test whose query already asks for what the cache would have said.
/// So the query here asks for something the cache must refuse to echo —
/// `RealTime` / `Drop` / express against the cache's `Data` / `Block` /
/// not-express — and every field differs, so an implementation that
/// forwarded any one of them reds.
///
/// The third leg is the anti-vacuity one: `reply` staged directly on the
/// same responder must still carry the QUERY's QoS. Without it this test
/// would also pass against a build that had simply stopped inheriting.
#[test]
fn the_cache_replies_on_its_own_qos_not_the_querys() {
    use wz_session_core::qos::{CongestionControl, Priority};
    use wz_session_core::query::QueryResponder;
    use wz_session_core::reply_acceptance::ReplyKeyExpr;
    use wz_session_core::reply_stage::PartsKind;

    let asked = QosLevel::from_parts(Priority::RealTime, CongestionControl::Drop, true);
    let configured = RepliesConfig::default();
    assert_ne!(
        configured.qos(),
        asked,
        "the fixture is only discriminating while the two differ"
    );

    // One Put and one Del, so both reply arms are exercised.
    let mut ring = VecDeque::new();
    for (sn, kind) in [(0u32, SampleKind::Put), (1u32, SampleKind::Del)] {
        ring.push_back(CachedSample::new(
            "demo/k",
            if kind == SampleKind::Del {
                Vec::new()
            } else {
                vec![sn as u8]
            },
            Some(SourceInfo::new(&[0x07], 9, sn)),
            TimestampHint::new(100 + sn as u64, &[1]).unwrap(),
            kind,
        ));
    }

    let view = QueryRef {
        is_local: true,
        ..QueryRef::new(7, "demo/k", asked)
    };

    // The QoS each reply is written with, and whether it is a data reply.
    let mut staged: Vec<QosLevel> = Vec::new();
    {
        let mut pass = ReplyPass::new(ReplyBounds::BUILD, |parts: ReplyParts<'_>| {
            assert!(
                matches!(parts.kind, PartsKind::Reply { .. }),
                "the cache writes only data replies"
            );
            staged.push(parts.qos);
        });
        let mut responder = QueryResponder::new(
            7,
            "demo/k".to_string(),
            ReplyKeyExpr::MatchingQuery,
            asked,
            &mut pass,
        );
        answer_from_ring(
            &ring,
            &view,
            &mut responder,
            0,
            configured,
            &TimeGrammar(wz_session_core::time_range::core_float),
        );
        // The anti-vacuity leg, written through the SAME responder.
        responder
            .send(AnswerParts::put(b"not-from-the-cache"))
            .expect("a pass refuses nothing by count");
    }

    assert_eq!(staged.len(), 3, "one Put, one Del, one ordinary reply");
    assert_eq!(
        &staged[..2],
        &[configured.qos(), configured.qos()],
        "both cache arms carry the CACHE's QoS, not the query's {asked:?}"
    );
    assert_eq!(
        staged[2], asked,
        "a reply the cache did not make still inherits the query's QoS"
    );

    // And the config is READ rather than defaulted: a different one reaches
    // the wire record.
    let custom = RepliesConfig {
        priority: Priority::InteractiveHigh,
        congestion_control: CongestionControl::Drop,
        is_express: true,
    };
    let mut written: Vec<QosLevel> = Vec::new();
    {
        let mut pass = ReplyPass::new(ReplyBounds::BUILD, |parts: ReplyParts<'_>| {
            written.push(parts.qos)
        });
        let mut responder = QueryResponder::new(
            7,
            "demo/k".to_string(),
            ReplyKeyExpr::MatchingQuery,
            asked,
            &mut pass,
        );
        answer_from_ring(
            &ring,
            &view,
            &mut responder,
            0,
            custom,
            &TimeGrammar(wz_session_core::time_range::core_float),
        );
    }
    assert_eq!(written.len(), 2, "one Put, one Del");
    for qos in written {
        assert_eq!(qos, custom.qos(), "a configured QoS reaches every reply");
    }
}

/// A sample keeps what it retains until the ring lets the sample go — by
/// eviction, which is when the reference library releases the key a cached
/// sample held, and not before.
#[test]
fn a_sample_keeps_what_it_retains_until_the_ring_lets_it_go() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Held(Arc<AtomicUsize>);
    impl Drop for Held {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let released = Arc::new(AtomicUsize::new(0));
    let store = CacheStore::new(CacheConfig {
        max_samples: 1,
        ..CacheConfig::default()
    });
    let sample = |released: &Arc<AtomicUsize>| {
        CachedSample::new(
            "demo/k",
            vec![1],
            None,
            TimestampHint::default(),
            SampleKind::Put,
        )
        .keeping(Some(Retained::new(Arc::new(Held(Arc::clone(released))))))
    };

    store.cache_sample(sample(&released));
    assert_eq!(
        released.load(Ordering::SeqCst),
        0,
        "a sample in the ring holds what it retains"
    );
    store.cache_sample(sample(&released));
    assert_eq!(
        released.load(Ordering::SeqCst),
        1,
        "the evicted sample lets go of what it retained, and only that one"
    );
    drop(store);
    assert_eq!(
        released.load(Ordering::SeqCst),
        2,
        "dropping the store releases the sample still in it"
    );
}

/// A put of `payload` under `sn`, carrying an encoding with a schema and an attachment, as a
/// publisher hands it to its cache.
fn keep_numbered(store: &CacheStore, sn: u32, payload: &[u8]) {
    store.retain(
        SampleBody {
            keyexpr: "demo/k",
            payload,
            kind: SampleKind::Put,
            encoding: Some(EncodingRef {
                packed_id: 0x0B,
                schema: Some(b"utf8"),
            }),
            attachment: Some(b"side-band"),
            #[cfg(feature = "transport-shm")]
            shared: None,
        },
        Some(&SourceInfo::new(&[0x07], 9, sn)),
        &TimestampHint::new(100 + u64::from(sn), &[1]).unwrap(),
    );
}

/// A put of eight bytes under `sn` and nothing else: a record of 104 bytes, a header of 88, the
/// key's 6 and the payload's 8, padded to 104.
fn keep_plain(store: &CacheStore, sn: u32) {
    store.retain(
        SampleBody {
            keyexpr: "demo/k",
            payload: &[sn as u8; 8],
            kind: SampleKind::Put,
            encoding: None,
            attachment: None,
            #[cfg(feature = "transport-shm")]
            shared: None,
        },
        Some(&SourceInfo::new(&[0x07], 9, sn)),
        &TimestampHint::new(100 + u64::from(sn), &[1]).unwrap(),
    );
}

/// The bytes of a ring holding three plain records exactly.
const THREE_PLAIN: usize = ring::RING_HEAD_BYTES + 3 * 104;

/// A cache of `depth` samples in `ring`.
fn ring_store(ring: &test_ring::HeapRing, depth: usize) -> CacheStore {
    CacheStore::in_ring(
        CacheConfig {
            max_samples: depth,
            ..CacheConfig::default()
        },
        Box::new(ring.clone()),
    )
    .expect("the ring holds a record")
}

/// The sequence numbers `store` answers a query of `params` with, in the order it replies.
fn answered(store: &CacheStore, params: Option<&'static [u8]>) -> Vec<u32> {
    let mut replies = Rec::default();
    store.query_handler(|| 0)(&query(params), &mut replies);
    replies
        .sourced
        .iter()
        .map(|source| source.as_ref().map_or(u32::MAX, |(_, _, sn)| *sn))
        .collect()
}

/// A record is its header of 88 bytes and its parts, padded to eight, and the ring keeps 32 bytes
/// of its own: the arithmetic the reasons of `ADVANCED_CACHE_BYTES` state, ten records of the
/// longest key zenoh-pico's advanced tests publish on (58 bytes) and a payload of one byte for
/// the pico preset, of fifteen for the default.
#[test]
fn a_record_is_its_header_and_its_parts_padded_to_eight() {
    assert_eq!(ring::RECORD_HEAD_BYTES, 88);
    assert_eq!(ring::RING_HEAD_BYTES, 32);
    let key = "zenoh-pico/advanced-pubsub/test/retransmission_sample_miss";
    assert_eq!(key.len(), 58);
    let record = |payload: &[u8]| {
        ring::record_bytes(&SampleBody {
            keyexpr: key,
            payload,
            kind: SampleKind::Put,
            encoding: None,
            attachment: None,
            #[cfg(feature = "transport-shm")]
            shared: None,
        })
    };
    assert_eq!(record(b"1"), Some(152));
    assert_eq!(record(&[b'9'; 15]), Some(168));
    assert_eq!(10 * 152 + ring::RING_HEAD_BYTES, 1552);
    assert_eq!(10 * 168 + ring::RING_HEAD_BYTES, 1712);
}

/// A sample made on the heap and pushed into a cache in the ring is copied into a record, as a
/// put's is, and the ring's depth bounds it. Turned red by a push that reaches the heap's form for
/// a store in the ring, or leaves the sample out.
#[test]
fn a_sample_pushed_into_a_cache_in_the_ring_is_kept_as_a_record() {
    let ring = test_ring::HeapRing::new(1024);
    let store = ring_store(&ring, 2);
    for sn in 0..3u32 {
        store.cache_sample(CachedSample::new(
            "demo/k",
            vec![sn as u8],
            Some(SourceInfo::new(&[0x07], 9, sn)),
            TimestampHint::new(u64::from(sn) << 32, &[1]).unwrap(),
            SampleKind::Put,
        ));
    }
    assert_eq!(store.len(), 2, "the oldest went for the third");
    let mut replies = Rec::default();
    store.query_handler(|| 0)(&query(None), &mut replies);
    assert_eq!(
        replies.keyed,
        vec![
            ("demo/k".to_string(), vec![1]),
            ("demo/k".to_string(), vec![2])
        ]
    );
}

/// A cache in the ring answers as one on the heap does: its newest samples of its depth, oldest
/// first, each with its key, payload, number, encoding and attachment.
#[test]
fn a_cache_in_the_ring_replies_its_newest_samples_oldest_first() {
    let ring = test_ring::HeapRing::new(1024);
    let store = ring_store(&ring, 2);
    for sn in 0..3u32 {
        keep_numbered(&store, sn, &[sn as u8; 3]);
    }
    assert_eq!(store.len(), 2, "the oldest went for the third");

    let mut replies = Rec::default();
    store.query_handler(|| 0)(&query(None), &mut replies);
    assert_eq!(
        replies.keyed,
        vec![
            ("demo/k".to_string(), vec![1u8; 3]),
            ("demo/k".to_string(), vec![2u8; 3]),
        ]
    );
    assert_eq!(
        replies.sourced,
        vec![Some((vec![0x07], 9, 1)), Some((vec![0x07], 9, 2))]
    );
    assert_eq!(
        replies.metas,
        vec![
            (
                Some((0x0B, Some(b"utf8".to_vec()))),
                Some(b"side-band".to_vec())
            );
            2
        ]
    );
    assert_eq!(answered(&store, Some(b"_max=1")), vec![2]);
}

/// Two caches keep their records in one ring, each its own depth, and each answers only its own.
#[test]
fn two_caches_share_the_ring_and_each_answers_its_own() {
    let ring = test_ring::HeapRing::new(2048);
    let (first, second) = (ring_store(&ring, 2), ring_store(&ring, 3));
    for sn in 0..4u32 {
        keep_plain(&first, sn);
        keep_plain(&second, 10 + sn);
    }
    assert_eq!(answered(&first, None), vec![2, 3]);
    assert_eq!(answered(&second, None), vec![11, 12, 13]);
}

/// A record that finds no room lets the ring's oldest records go, whichever cache kept them.
#[test]
fn a_record_that_finds_no_room_lets_the_oldest_go_whoever_kept_it() {
    let ring = test_ring::HeapRing::new(THREE_PLAIN);
    let (first, second) = (ring_store(&ring, 5), ring_store(&ring, 5));
    keep_plain(&first, 0);
    keep_plain(&first, 1);
    keep_plain(&second, 10);
    keep_plain(&second, 11);
    assert_eq!(answered(&first, None), vec![1], "the ring's oldest went");
    assert_eq!(answered(&second, None), vec![10, 11]);
}

/// The ring writes a record that does not fit before its end at its start, and answers oldest
/// first across the end.
#[test]
fn the_ring_wraps_and_answers_oldest_first_across_its_end() {
    let ring = test_ring::HeapRing::new(THREE_PLAIN);
    let store = ring_store(&ring, 10);
    for sn in 0..5u32 {
        keep_plain(&store, sn);
    }
    assert_eq!(answered(&store, None), vec![2, 3, 4]);
    assert_eq!(answered(&store, Some(b"_max=2")), vec![3, 4]);
}

/// A cache past its depth lets its own oldest record go and no other cache's; a cache that goes
/// lets all of its records go, and their bytes come back to the others.
#[test]
fn a_cache_lets_its_own_records_go_past_its_depth_and_when_it_goes() {
    let ring = test_ring::HeapRing::new(THREE_PLAIN);
    let (first, second) = (ring_store(&ring, 1), ring_store(&ring, 5));
    keep_plain(&first, 0);
    keep_plain(&first, 1);
    keep_plain(&second, 10);
    assert_eq!(answered(&first, None), vec![1], "its own oldest went");
    assert_eq!(answered(&second, None), vec![10], "the other's stayed");

    drop(first);
    keep_plain(&second, 11);
    keep_plain(&second, 12);
    assert_eq!(
        answered(&second, None),
        vec![10, 11, 12],
        "the records of the cache that went made room before any of this one's"
    );
}

/// A record longer than the whole ring is refused and kept nowhere; a ring too short for one
/// record makes no cache; the heap keeps a sample of any size.
#[test]
fn a_record_past_the_ring_is_refused_and_a_ring_too_short_makes_no_cache() {
    let ring = test_ring::HeapRing::new(THREE_PLAIN);
    let store = ring_store(&ring, 5);
    let heap = CacheStore::new(CacheConfig::default());
    let body = |payload: &'static [u8]| SampleBody {
        keyexpr: "demo/k",
        payload,
        kind: SampleKind::Put,
        encoding: None,
        attachment: None,
        #[cfg(feature = "transport-shm")]
        shared: None,
    };
    static FILLS: [u8; 3 * 104 - 88 - 6] = [0; 3 * 104 - 88 - 6];
    static PAST: [u8; 3 * 104 - 88 - 6 + 1] = [0; 3 * 104 - 88 - 6 + 1];
    assert_eq!(
        store.check_room(&body(&FILLS)),
        Ok(()),
        "the whole ring fits"
    );
    assert_eq!(
        store.check_room(&body(&PAST)),
        Err(PublishError::ExceedsCacheRoom),
        "a byte past it does not"
    );
    assert_eq!(heap.check_room(&body(&PAST)), Ok(()));
    store.retain(body(&PAST), None, &TimestampHint::default());
    assert!(store.is_empty(), "a record past the ring is not kept");
    store.retain(body(&FILLS), None, &TimestampHint::default());
    assert_eq!(store.len(), 1);

    let short = test_ring::HeapRing::new(ring::RING_HEAD_BYTES + 80);
    assert!(CacheStore::in_ring(CacheConfig::default(), Box::new(short)).is_none());
}

/// A lender of a ring that counts how many times the ring is taken.
struct CountedRing {
    ring: test_ring::HeapRing,
    takes: Arc<std::sync::atomic::AtomicUsize>,
}

impl CacheBytes for CountedRing {
    fn with_bytes(&self, with: &mut dyn FnMut(&mut [u8])) {
        self.takes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.ring.with_bytes(with);
    }
}

/// A cache in the ring takes the ring's lock once for an answer, its count of the matches and its
/// replies both, and once for a put, and keeps no lock of its own beside it. Turned red by an
/// answer whose two walks each take the ring (a put between them would change the `_max` cut), or
/// by a put that takes the ring twice.
#[test]
fn a_ring_cache_takes_the_ring_once_for_an_answer_and_once_for_a_put() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let takes = Arc::new(AtomicUsize::new(0));
    let store = CacheStore::in_ring(
        CacheConfig {
            max_samples: 3,
            ..CacheConfig::default()
        },
        Box::new(CountedRing {
            ring: test_ring::HeapRing::new(1024),
            takes: Arc::clone(&takes),
        }),
    )
    .expect("the ring holds a record");
    assert_eq!(takes.load(Ordering::SeqCst), 1, "the cache's owner id");
    takes.store(0, Ordering::SeqCst);
    keep_plain(&store, 0);
    assert_eq!(takes.load(Ordering::SeqCst), 1, "a put takes the ring once");
    keep_plain(&store, 1);
    keep_plain(&store, 2);
    takes.store(0, Ordering::SeqCst);
    assert_eq!(answered(&store, Some(b"_max=+2")), vec![1, 2]);
    assert_eq!(
        takes.load(Ordering::SeqCst),
        1,
        "an answer counts and replies under one take"
    );
}

/// A cache that is data of its publisher's row keeps its newest samples of its depth in the ring
/// it is handed, answers them oldest first, refuses a record longer than the ring, and lets every
/// record go when its publisher is retracted, with no reach of the ring of its own.
///
/// # Control
///
/// A keep that ignores the depth reds the count; an answer that walks another owner's records reds
/// the replies; a `forget` that leaves the records reds the last count.
#[test]
fn a_cache_as_row_data_keeps_answers_and_forgets_in_the_ring_it_is_handed() {
    let ring = test_ring::HeapRing::new(1024);
    let mut rows = None;
    ring.with_bytes(&mut |span| {
        rows = CacheRows::register(
            CacheConfig {
                max_samples: 2,
                ..CacheConfig::default()
            },
            span,
        );
    });
    let rows = rows.expect("the ring holds a record");
    let body = |payload: &'static [u8]| SampleBody {
        keyexpr: "demo/k",
        payload,
        kind: SampleKind::Put,
        encoding: None,
        attachment: None,
        #[cfg(feature = "transport-shm")]
        shared: None,
    };
    for (sn, payload) in [(0u32, b"a"), (1, b"b"), (2, b"c")] {
        let stamp = TimestampHint::new(100 + u64::from(sn), &[1]).unwrap();
        assert_eq!(rows.check_room(&body(&payload[..])), Ok(()));
        ring.with_bytes(&mut |span| {
            rows.keep(
                span,
                body(&payload[..]),
                Some(&SourceInfo::new(&[0x07], 9, sn)),
                &stamp,
            );
        });
    }
    let mut live = 0;
    ring.with_bytes(&mut |span| live = rows.live(span));
    assert_eq!(live, 2, "the oldest went for the third");

    let mut replies = Rec::default();
    ring.with_bytes(&mut |span| {
        rows.answer(
            span,
            &query(None),
            &mut replies,
            0,
            &TimeGrammar(wz_session_core::time_range::core_float),
        );
    });
    assert_eq!(
        replies.keyed,
        vec![
            ("demo/k".to_string(), b"b".to_vec()),
            ("demo/k".to_string(), b"c".to_vec())
        ]
    );

    let long = [0u8; 2048];
    assert_eq!(
        rows.check_room(&SampleBody {
            keyexpr: "demo/k",
            payload: &long,
            kind: SampleKind::Put,
            encoding: None,
            attachment: None,
            #[cfg(feature = "transport-shm")]
            shared: None,
        }),
        Err(PublishError::ExceedsCacheRoom)
    );

    ring.with_bytes(&mut |span| rows.forget(span));
    ring.with_bytes(&mut |span| live = rows.live(span));
    assert_eq!(live, 0, "the publisher's retraction let its records go");
}

/// A cache read with zenoh-pico's reader answers a `_time` range as zenoh-pico's cache does: a
/// `now(...)` bound resolved at the query's moment holds the samples after it, and a bound zenoh's
/// grammar reads and zenoh-pico's does not (an RFC3339 instant) filters nothing.
///
/// # Control
///
/// Answering with zenoh's grammar reads the instant and filters, which reds the last assertion.
#[test]
fn a_cache_read_with_zenoh_picos_reader_answers_its_ranges() {
    let ring = test_ring::HeapRing::new(1024);
    let mut rows = None;
    ring.with_bytes(&mut |span| {
        rows = CacheRows::register(
            CacheConfig {
                max_samples: 4,
                ..CacheConfig::default()
            },
            span,
        );
    });
    let rows = rows.expect("the ring holds a record");
    for (sn, secs) in [(0u32, 10u64), (1, 20), (2, 30)] {
        let stamp = TimestampHint::new(secs << 32, &[1]).unwrap();
        ring.with_bytes(&mut |span| {
            rows.keep(
                span,
                SampleBody {
                    keyexpr: "demo/k",
                    payload: &[sn as u8],
                    kind: SampleKind::Put,
                    encoding: None,
                    attachment: None,
                    #[cfg(feature = "transport-shm")]
                    shared: None,
                },
                Some(&SourceInfo::new(&[0x07], 9, sn)),
                &stamp,
            );
        });
    }
    let answered = |params: &'static [u8]| {
        let mut replies = Rec::default();
        ring.with_bytes(&mut |span| {
            rows.answer(
                span,
                &query(Some(params)),
                &mut replies,
                30u64 << 32,
                &PicoTimeReader(crate::pico_time_range::core_head),
            );
        });
        replies
            .keyed
            .iter()
            .map(|(_, payload)| payload[0])
            .collect::<Vec<u8>>()
    };
    assert_eq!(answered(b"_time=[now(-15s)..]"), vec![1, 2]);
    assert_eq!(answered(b"_time=]now(-10s)..now()["), Vec::<u8>::new());
    assert_eq!(
        answered(b"_time=[2100-01-01T00:00:00Z..]"),
        vec![0, 1, 2],
        "an instant zenoh-pico's reader does not read filters nothing"
    );
}

/// `len` zeroed bytes laid on a record's alignment, and the span over them.
fn lent_words(len: usize) -> (Vec<u64>, core::ptr::NonNull<[u8]>) {
    let mut words = vec![0xA5A5_A5A5_A5A5_A5A5u64; len.div_ceil(8)];
    let base = core::ptr::NonNull::from(&mut words[..]).cast::<u8>();
    (words, core::ptr::NonNull::slice_from_raw_parts(base, len))
}

/// A cache of `depth` over `span`, with `overflow`.
///
/// # Safety
/// `span` outlives the cache and nothing else touches it.
unsafe fn lent_cache(
    span: core::ptr::NonNull<[u8]>,
    depth: usize,
    overflow: Overflow,
) -> LentCache {
    // SAFETY: the caller's.
    unsafe {
        LentCache::over(
            CacheConfig {
                max_samples: depth,
                ..CacheConfig::default()
            },
            overflow,
            span,
        )
    }
    .expect("the span holds a record")
}

/// A plain body of eight bytes: a record of 104 bytes.
fn plain_body(sn: u32) -> SampleBody<'static> {
    const PAYLOADS: [[u8; 8]; 8] = [
        [0; 8], [1; 8], [2; 8], [3; 8], [4; 8], [5; 8], [6; 8], [7; 8],
    ];
    SampleBody {
        keyexpr: "demo/k",
        payload: &PAYLOADS[sn as usize % 8],
        kind: SampleKind::Put,
        encoding: None,
        attachment: None,
        #[cfg(feature = "transport-shm")]
        shared: None,
    }
}

/// Admit and keep a plain sample numbered `sn` in `cache`, as a put does: the admission's
/// answer.
fn lent_put(cache: &LentCache, sn: u32) -> Result<(), PublishError> {
    cache.check_room(&plain_body(sn))?;
    cache.keep(
        plain_body(sn),
        Some(&SourceInfo::new(&[0x07], 9, sn)),
        &TimestampHint::new(100 + u64::from(sn), &[1]).unwrap(),
    );
    Ok(())
}

/// The sequence numbers `cache` answers every sample with, oldest first.
fn lent_answered(cache: &LentCache) -> Vec<u32> {
    let mut replies = Rec::default();
    cache.answer(
        &query(None),
        &mut replies,
        0,
        &TimeGrammar(wz_session_core::time_range::core_float),
    );
    replies
        .sourced
        .iter()
        .map(|source| source.as_ref().map_or(u32::MAX, |(_, _, sn)| *sn))
        .collect()
}

/// A cache in lent bytes that lets its oldest go keeps its newest `depth` samples, and the bytes
/// it is lent are zeroed first, whatever they held. Turned red by a cache made over the bytes as
/// they were (the garbage reads as records), or a keep that ignores the depth.
#[test]
fn a_lent_cache_that_evicts_keeps_its_newest_samples() {
    let (_words, span) = lent_words(1024);
    // SAFETY: `_words` outlives the cache.
    let cache = unsafe { lent_cache(span, 3, Overflow::EvictOldest) };
    assert_eq!(cache.len(), 0, "the lent bytes were zeroed");
    for sn in 0..6 {
        assert_eq!(lent_put(&cache, sn), Ok(()));
    }
    assert_eq!(lent_answered(&cache), [3, 4, 5]);
}

/// A cache in lent bytes that refuses a new sample refuses it past its depth and past its bytes,
/// keeping what it holds, and counts what it admitted and has not kept yet: a second admission
/// that would not fit beside the first is refused until the first is withdrawn. Turned red by an
/// admission that reads only what is kept, or a keep under `Room::Bounded`.
#[test]
fn a_lent_cache_that_refuses_new_keeps_what_it_holds_and_counts_what_it_admitted() {
    let (_words, span) = lent_words(lent_span_bytes(2, 14).expect("a size"));
    assert_eq!(
        lent_span_bytes(2, 14),
        Some(ring::RING_HEAD_BYTES + 2 * 104)
    );
    // SAFETY: `_words` outlives the cache.
    let by_bytes = unsafe { lent_cache(span, 9, Overflow::RefuseNew) };
    assert_eq!(lent_put(&by_bytes, 0), Ok(()));
    assert_eq!(by_bytes.check_room(&plain_body(1)), Ok(()), "admitted");
    assert_eq!(
        by_bytes.check_room(&plain_body(2)),
        Err(PublishError::ExceedsCacheRoom),
        "the bytes are kept or admitted"
    );
    by_bytes.withdraw(&plain_body(1));
    assert_eq!(
        lent_put(&by_bytes, 2),
        Ok(()),
        "the withdrawal gave the room back"
    );
    assert_eq!(lent_put(&by_bytes, 3), Err(PublishError::ExceedsCacheRoom));
    assert_eq!(lent_answered(&by_bytes), [0, 2]);

    let (_words, span) = lent_words(1024);
    // SAFETY: as above.
    let by_depth = unsafe { lent_cache(span, 2, Overflow::RefuseNew) };
    for sn in 0..2 {
        assert_eq!(lent_put(&by_depth, sn), Ok(()));
    }
    assert_eq!(lent_put(&by_depth, 2), Err(PublishError::ExceedsCacheRoom));
    assert_eq!(lent_answered(&by_depth), [0, 1]);
}

/// A sample kept in lent bytes is answered with everything it was sent with: its key, payload,
/// encoding and schema, attachment, time and source. Turned red by a lent cache that keeps frames
/// only.
#[test]
fn a_lent_cache_answers_a_sample_with_all_it_was_sent_with() {
    let (_words, span) = lent_words(1024);
    // SAFETY: `_words` outlives the cache.
    let cache = unsafe { lent_cache(span, 4, Overflow::RefuseNew) };
    let body = || SampleBody {
        keyexpr: "demo/k",
        payload: b"payload",
        kind: SampleKind::Put,
        encoding: Some(EncodingRef {
            packed_id: 0x0B,
            schema: Some(b"utf8"),
        }),
        attachment: Some(b"side-band"),
        #[cfg(feature = "transport-shm")]
        shared: None,
    };
    assert_eq!(cache.check_room(&body()), Ok(()));
    cache.keep(
        body(),
        Some(&SourceInfo::new(&[0x07], 9, 41)),
        &TimestampHint::new(1234, &[1]).unwrap(),
    );
    let mut replies = Rec::default();
    cache.answer(
        &query(None),
        &mut replies,
        0,
        &TimeGrammar(wz_session_core::time_range::core_float),
    );
    assert_eq!(replies.keyed, [("demo/k".to_string(), b"payload".to_vec())]);
    assert_eq!(replies.sourced, [Some((vec![0x07], 9, 41))]);
    assert_eq!(
        replies.metas,
        [(
            Some((0x0B, Some(b"utf8".to_vec()))),
            Some(b"side-band".to_vec())
        )]
    );
}

/// Once a lent cache let its bytes go it reads them no more: it admits, keeps and answers
/// nothing, and a second let-go does nothing. Turned red by a let-go that only forgets the
/// records (a later put writes the program's bytes again).
#[test]
fn a_lent_cache_let_go_of_reads_its_bytes_no_more() {
    let (words, span) = lent_words(1024);
    // SAFETY: `words` outlives the cache.
    let cache = unsafe { lent_cache(span, 4, Overflow::EvictOldest) };
    assert_eq!(lent_put(&cache, 0), Ok(()));
    cache.let_go();
    cache.let_go();
    assert_eq!(cache.len(), 0);
    assert!(lent_answered(&cache).is_empty());
    assert_eq!(
        cache.check_room(&plain_body(1)),
        Err(PublishError::ExceedsCacheRoom)
    );
    let before = words.clone();
    cache.keep(plain_body(1), None, &TimestampHint::new(1, &[1]).unwrap());
    assert_eq!(words, before, "nothing was written after the let-go");
}

/// Bytes too short for one record, or not laid on a record's alignment, make no cache and are
/// left as they were. Turned red by a cache made over a span it cannot hold a record in, or
/// bytes zeroed before the refusal.
#[test]
fn lent_bytes_too_short_or_misaligned_make_no_cache() {
    let (words, span) = lent_words(ring::RING_HEAD_BYTES + ring::RECORD_HEAD_BYTES - 8);
    let config = CacheConfig::default();
    // SAFETY: `words` outlives the call.
    assert!(unsafe { LentCache::over(config, Overflow::EvictOldest, span) }.is_none());
    assert!(words.iter().all(|word| *word == 0xA5A5_A5A5_A5A5_A5A5));
    let (words, span) = lent_words(1024);
    let base = span.cast::<u8>();
    // SAFETY: one byte past the base stays in the words, which outlive the call.
    let skewed = core::ptr::NonNull::slice_from_raw_parts(
        unsafe { core::ptr::NonNull::new_unchecked(base.as_ptr().add(1)) },
        span.len() - 8,
    );
    // SAFETY: as above.
    assert!(unsafe { LentCache::over(config, Overflow::RefuseNew, skewed) }.is_none());
    assert!(words.iter().all(|word| *word == 0xA5A5_A5A5_A5A5_A5A5));
}

/// A cache in lent bytes is the cache a session's ring holds, over bytes of its own: the same
/// depth lets the same oldest go, the same query is answered with the same replies, and a record
/// past its bytes is refused as the rows refuse one past theirs. Turned red by a lent keep that
/// takes another room than the rows' (`Room::Within` for a cache that evicts), or an answer that
/// reads another owner's records or another reply QoS.
#[test]
fn a_lent_cache_keeps_and_answers_as_the_rows_of_a_ring_do() {
    let config = CacheConfig {
        max_samples: 2,
        ..CacheConfig::default()
    };
    let ring = test_ring::HeapRing::new(1024);
    let mut rows = None;
    ring.with_bytes(&mut |span| rows = CacheRows::register(config, span));
    let rows = rows.expect("the ring holds a record");
    let (_words, span) = lent_words(1024);
    // SAFETY: `_words` outlives the cache.
    let lent = unsafe { LentCache::over(config, Overflow::EvictOldest, span) }
        .expect("the span holds a record");
    for sn in 0..3u32 {
        let source = SourceInfo::new(&[0x07], 9, sn);
        let stamp = TimestampHint::new(100 + u64::from(sn), &[1]).unwrap();
        assert_eq!(rows.check_room(&plain_body(sn)), Ok(()));
        ring.with_bytes(&mut |span| rows.keep(span, plain_body(sn), Some(&source), &stamp));
        assert_eq!(lent.check_room(&plain_body(sn)), Ok(()));
        lent.keep(plain_body(sn), Some(&source), &stamp);
    }
    let grammar = TimeGrammar(wz_session_core::time_range::core_float);
    let mut from_rows = Rec::default();
    ring.with_bytes(&mut |span| rows.answer(span, &query(None), &mut from_rows, 0, &grammar));
    let mut from_lent = Rec::default();
    lent.answer(&query(None), &mut from_lent, 0, &grammar);
    assert_eq!(
        from_rows.sourced,
        [Some((vec![0x07], 9, 1)), Some((vec![0x07], 9, 2))]
    );
    assert_eq!(from_lent.sourced, from_rows.sourced);
    assert_eq!(from_lent.keyed, from_rows.keyed);
    assert_eq!(from_lent.metas, from_rows.metas);
    assert_eq!(lent.len(), 2);

    let long = [0u8; 2048];
    let past = SampleBody {
        keyexpr: "demo/k",
        payload: &long,
        kind: SampleKind::Put,
        encoding: None,
        attachment: None,
        #[cfg(feature = "transport-shm")]
        shared: None,
    };
    assert_eq!(rows.check_room(&past), Err(PublishError::ExceedsCacheRoom));
    assert_eq!(lent.check_room(&past), Err(PublishError::ExceedsCacheRoom));
}

/// A reading chosen for each query reads and holds a range as the reader it names does, each
/// refusing what that reader refuses, and its range is that reader's.
#[test]
fn a_chosen_time_filter_reads_and_holds_as_the_reader_it_names() {
    let now = 30u64 << 32;
    let grammar = TimeGrammar(wz_session_core::time_range::core_float);
    let pico = PicoTimeReader(crate::pico_time_range::core_head);
    let (as_grammar, as_pico) = (ChosenTime::Grammar(grammar), ChosenTime::Pico(pico));
    assert!(matches!(
        as_grammar.read("[now(-15s)..]", now),
        Some(ChosenTimeRange::Grammar(_))
    ));
    assert!(matches!(
        as_pico.read("[now(-15s)..]", now),
        Some(ChosenTimeRange::Pico(_))
    ));
    let mut held = 0usize;
    for value in [
        "[now(-15s)..]",
        "]now(-10s)..now()[",
        "[2100-01-01T00:00:00Z..]",
        "not a range",
    ] {
        let (chosen, alone) = (as_grammar.read(value, now), grammar.read(value, now));
        assert_eq!(chosen.is_some(), alone.is_some(), "grammar, {value}");
        if let (Some(chosen), Some(alone)) = (&chosen, &alone) {
            for sample in [10u64 << 32, 20u64 << 32, 29u64 << 32, 31u64 << 32] {
                assert_eq!(
                    ChosenTime::contains(chosen, sample),
                    TimeGrammar::contains(alone, sample),
                    "grammar, {value}, {sample}"
                );
                held += 1;
            }
        }
        let (chosen, alone) = (as_pico.read(value, now), pico.read(value, now));
        assert_eq!(chosen.is_some(), alone.is_some(), "pico, {value}");
        if let (Some(chosen), Some(alone)) = (&chosen, &alone) {
            for sample in [10u64 << 32, 20u64 << 32, 29u64 << 32, 31u64 << 32] {
                assert_eq!(
                    ChosenTime::contains(chosen, sample),
                    PicoTimeReader::contains(alone, sample),
                    "pico, {value}, {sample}"
                );
                held += 1;
            }
        }
    }
    assert!(held >= 8, "both readers held a range");
    assert!(as_pico.read("not a range", now).is_none());
}

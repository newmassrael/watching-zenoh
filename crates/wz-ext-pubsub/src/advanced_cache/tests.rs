use super::*;
use wz_session_core::query_sink::{AnswerParts, ErrParts, QueryRef, ReplyError};
use wz_session_core::reply_pass::ReplyPass;
use wz_session_core::reply_stage::{ReplyBounds, ReplyParts};
use wz_session_core::sample::SourceInfo;

#[cfg(feature = "owed-answers")]
mod owed;

/// The caches of a session in the places of its subscribers nobody holds.
pub(super) mod borrowed;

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
    /// Whether each Put's payload was staged walked across its holder's memory rather than in one
    /// slice, in emit order.
    walked: Vec<bool>,
}
impl ReplyOut for Rec {
    fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
        let Some(keyexpr) = parts.key else {
            // An answer under the query's own key is not the cache's: recorded by arm alone.
            match parts.body.payload() {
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
                .map(|e| (e.packed_id, e.schema.map(|schema| schema.to_vec()))),
            parts.attachment.map(|attachment| attachment.to_vec()),
        ));
        let source = parts
            .source_info
            .map(|si| (si.zid().to_vec(), si.eid(), si.sn()));
        let time = parts
            .timestamp
            .expect("the cache always stamps a timestamp")
            .time;
        match parts.body.payload() {
            Some(payload) => {
                self.keyed.push((keyexpr.to_string(), payload.to_vec()));
                self.walked.push(payload.flat().is_none());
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
    let store = CacheStore::new(CacheConfig {
        max_samples: 4,
        ..CacheConfig::default()
    });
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
        ring.push_back(record(
            "demo/k",
            &[sn as u8],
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
        let payload = [sn as u8];
        ring.push_back(record(
            "demo/k",
            if kind == SampleKind::Del {
                &[]
            } else {
                &payload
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
    let mut ring = VecDeque::new();
    // sn 0: a Put carrying BOTH metadata fields.
    ring.push_back(
        HeapRecord::of(
            &SampleBody {
                encoding: Some(EncodingRef {
                    packed_id: 0x0B,
                    schema: Some(b"utf8"),
                }),
                attachment: Some(b"side-band"),
                ..SampleBody::of("demo/k", &[0xAA], SampleKind::Put)
            },
            Some(SourceInfo::new(&[0x07], 9, 0).view()),
            &TimestampHint::new(100, &[1]).unwrap(),
        )
        .expect("a short record"),
    );
    // sn 1: a Put carrying NEITHER — the honest-absence arm, so a green
    // result cannot come from the recorder inventing a default.
    ring.push_back(record(
        "demo/k",
        &[0xBB],
        Some(SourceInfo::new(&[0x07], 9, 1)),
        TimestampHint::new(101, &[1]).unwrap(),
        SampleKind::Put,
    ));
    // sn 2: a DELETE. Carries neither by construction (the wire's rule).
    ring.push_back(record(
        "demo/k",
        &[],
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
        ring.push_back(record(
            "demo/k",
            &[i as u8],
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
        ring.push_back(record(
            "demo/k",
            &[i as u8],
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
        store.retain(
            SampleBody::of("demo/k", &[i as u8], SampleKind::Put),
            None,
            &TimestampHint::new(secs << 32, &[1]).unwrap(),
        );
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
        let payload = [sn as u8];
        ring.push_back(record(
            "demo/k",
            if kind == SampleKind::Del {
                &[]
            } else {
                &payload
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
        let mut pass = ReplyPass::new(ReplyBounds::BUILD, |parts: &ReplyParts<'_>| {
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
        let mut pass = ReplyPass::new(ReplyBounds::BUILD, |parts: &ReplyParts<'_>| {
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

/// The record a cache on the heap keeps of a sample of `kind` on `keyexpr` whose value is `payload`
/// alone, sent with `source_info` and `timestamp`.
fn record(
    keyexpr: &str,
    payload: &[u8],
    source_info: Option<SourceInfo>,
    timestamp: TimestampHint,
    kind: SampleKind,
) -> HeapRecord {
    HeapRecord::of(
        &SampleBody::of(keyexpr, payload, kind),
        source_info.as_ref().map(SourceInfo::view),
        &timestamp,
    )
    .expect("a short record")
}

/// A put of eight bytes under `sn` and nothing else, as a publisher hands it to its cache.
fn keep_plain(store: &CacheStore, sn: u32) {
    store.retain(
        plain_body(sn),
        Some(SourceInfo::new(&[0x07], 9, sn).view()),
        &TimestampHint::new(100 + u64::from(sn), &[1]).unwrap(),
    );
}

/// The sequence numbers `store` answers a query of `params` with, in the order it replies.
fn answered(store: &CacheStore, params: Option<&'static [u8]>) -> Vec<u32> {
    let mut replies = Rec::default();
    store.query_handler(|| 0)(&query(params), &mut replies);
    sns(&replies)
}

/// A cache stated with no depth keeps its newest sample alone, as upstream's does, and each put comes
/// back from it: the ring is emptied by one before each push, never until it is under its depth.
/// Turned red by a depth of 0 that grows without a bound, or that keeps nothing.
#[test]
fn a_cache_of_no_depth_keeps_its_newest_sample_alone() {
    let store = CacheStore::new(CacheConfig {
        max_samples: 0,
        ..CacheConfig::default()
    });
    assert_eq!(
        answered(&store, None),
        Vec::<u32>::new(),
        "CONTROL: nothing put"
    );
    for sn in 0..3 {
        keep_plain(&store, sn);
        assert_eq!(answered(&store, None), [sn], "after the put of {sn}");
    }
}

/// The sequence numbers of `replies`, in the order they were sent.
fn sns(replies: &Rec) -> Vec<u32> {
    replies
        .sourced
        .iter()
        .map(|source| source.as_ref().map_or(u32::MAX, |(_, _, sn)| *sn))
        .collect()
}

/// An arena laid over bytes of its own, as a session's open lays its caches'.
struct Span {
    /// The bytes the arena lies in, which stand while it does.
    _memory: records::tests::Span,
    table: records::CacheTable,
}

/// The block a queue takes, and the one [`plain_body`]'s sample does under its test stamps.
const QUEUE: usize = records::QUEUE_BYTES;
const PLAIN: usize = records::tests::block_of(1 + 8);

impl Span {
    /// An arena whose blocks are `blocks` bytes.
    fn of(blocks: usize) -> Self {
        let mut memory = records::tests::Span::of_blocks(blocks);
        let table = memory.table();
        Self {
            _memory: memory,
            table,
        }
    }

    /// The arena.
    fn table(&mut self) -> &mut records::CacheTable {
        &mut self.table
    }
}

/// A cache of `depth` samples declared in `span`'s table.
fn declared(span: &mut Span, depth: usize) -> CacheRows {
    CacheRows::declare(
        CacheConfig {
            max_samples: depth,
            ..CacheConfig::default()
        },
        Overflow::EvictOldest,
        span.table(),
    )
    .expect("the arena has a block free")
}

/// A sample under `sn` of `payload`, carrying an encoding with a schema and an attachment.
fn numbered_body(payload: &[u8]) -> SampleBody<'_> {
    SampleBody {
        keyexpr: "demo/k",
        payload,
        kind: SampleKind::Put,
        encoding: Some(EncodingRef {
            packed_id: 0x0B,
            schema: Some(b"utf8"),
        }),
        attachment: Some(b"side-band"),
        other_zid: 1,
        #[cfg(feature = "transport-shm")]
        shared: None,
    }
}

/// Admit and keep `body` numbered `sn` in the cache `rows` of `span`, as a put does: the
/// admission's answer.
fn rows_put(
    rows: &CacheRows,
    span: &mut Span,
    sn: u32,
    body: SampleBody<'_>,
) -> Result<(), PublishError> {
    let room = rows.check_room(span.table(), &body)?;
    rows.keep(
        span.table(),
        room,
        &body,
        Some(SourceInfo::new(&[0x07], 9, sn).view()),
        &TimestampHint::new(100 + u64::from(sn), &[1]).unwrap(),
    );
    Ok(())
}

/// What the cache `rows` of `span` answers a query of `params` with, read with zenoh's grammar.
fn rows_answered(rows: &CacheRows, span: &mut Span, params: Option<&'static [u8]>) -> Rec {
    let mut replies = Rec::default();
    rows.answer(
        span.table(),
        "demo/k",
        &query(params),
        &mut replies,
        0,
        &TimeGrammar(wz_session_core::time_range::core_float),
    );
    replies
}

/// A span a program is told holds its cache's queue and the samples it asked for, one at least.
/// Turned red by a size that counts no queue, or none past the address space.
#[test]
fn a_lent_span_holds_a_queue_and_the_samples_asked_for() {
    for (samples, bytes) in [(0, 17), (1, 0), (3, 16), (16, 100)] {
        let (_words, span) = lent_words(lent_span_bytes(samples, bytes).expect("a size"));
        // SAFETY: `_words` outlives the cache.
        let lent = unsafe { lent_cache(span, 99, Overflow::RefuseNew) };
        let payload = vec![7; bytes];
        for _ in 0..samples.max(1) {
            let body = SampleBody::of("demo/k", &payload, SampleKind::Put);
            let room = lent.cache.check_room(&body).expect("room for each");
            let source = SourceInfo::new(&[1; 16], 9, 0);
            let time = TimestampHint::new(100, &[1; 16]).expect("an id");
            lent.cache.keep(room, &body, Some(source.view()), &time);
        }
        assert_eq!(lent.cache.len(), samples.max(1));
    }
    assert_eq!(lent_span_bytes(usize::MAX, 8), None);
}

/// A cache in its session's arena answers as one on the heap does: its newest samples of its
/// depth, oldest first, each with its payload, number, encoding and attachment, lent where its
/// record keeps them, every one on the publisher's key. Turned red by a sample read from another
/// place of its record than it was written to, or an answer that drops a part.
#[test]
fn a_cache_in_the_arena_replies_its_newest_samples_oldest_first() {
    let mut span = Span::of(1024);
    let rows = declared(&mut span, 2);
    let payloads: Vec<Vec<u8>> = (0..3u8).map(|sn| vec![sn; 200]).collect();
    for (sn, payload) in payloads.iter().enumerate() {
        assert_eq!(
            rows_put(&rows, &mut span, sn as u32, numbered_body(payload)),
            Ok(())
        );
    }
    assert_eq!(rows.live(span.table()), 2, "the oldest went for the third");
    let replies = rows_answered(&rows, &mut span, None);
    assert_eq!(
        replies.keyed,
        vec![
            ("demo/k".to_string(), vec![1u8; 200]),
            ("demo/k".to_string(), vec![2u8; 200]),
        ]
    );
    assert_eq!(replies.walked, vec![false; 2], "each payload in one slice");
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
    assert_eq!(
        sns(&rows_answered(&rows, &mut span, Some(b"_max=1"))),
        vec![2]
    );
}

/// A cache declared once another has filled the arena keeps its samples: the first, which holds more
/// than its share, lets its own oldest go for them down to that share and no further, and each is then
/// left its newest. A cache retracted gives its blocks back to the others. Turned red by a put kept by
/// nobody because its cache has nothing of its own to let go of, by a cache that loses a sample
/// within its share, or by a retraction that leaves its samples' blocks taken.
#[test]
fn a_cache_that_filled_the_arena_makes_room_for_a_later_one_down_to_its_share() {
    let mut span = Span::of(2 * QUEUE + 4 * PLAIN);
    let (first, second) = (declared(&mut span, 10), declared(&mut span, 10));
    for sn in 0..4 {
        assert_eq!(rows_put(&first, &mut span, sn, plain_body(sn)), Ok(()));
    }
    assert_eq!(first.live(span.table()), 4, "CONTROL: the arena is its own");
    for (sn, kept) in [
        (10, [vec![1, 2, 3], vec![10]]),
        (11, [vec![2, 3], vec![10, 11]]),
        (12, [vec![2, 3], vec![11, 12]]),
    ] {
        assert_eq!(rows_put(&second, &mut span, sn, plain_body(sn)), Ok(()));
        let held = [&first, &second].map(|rows| sns(&rows_answered(rows, &mut span, None)));
        assert_eq!(held, kept, "after put {sn}");
    }
    assert_eq!(rows_put(&first, &mut span, 4, plain_body(4)), Ok(()));
    assert_eq!(
        sns(&rows_answered(&first, &mut span, None)),
        vec![3, 4],
        "at its share its own oldest went"
    );
    second.retract(span.table());
    for sn in 5..7 {
        assert_eq!(rows_put(&first, &mut span, sn, plain_body(sn)), Ok(()));
    }
    assert_eq!(
        sns(&rows_answered(&first, &mut span, None)),
        vec![3, 4, 5, 6],
        "the arena is its own again"
    );
}

/// A cache is declared in an arena another's samples fill to the last byte: the one that holds most
/// lets its oldest go for the new one's queue. Turned red by a declaration refused there.
#[test]
fn a_cache_is_declared_in_an_arena_another_fills() {
    let mut span = Span::of(QUEUE + 3 * PLAIN);
    let first = declared(&mut span, 10);
    for sn in 0..3 {
        assert_eq!(rows_put(&first, &mut span, sn, plain_body(sn)), Ok(()));
    }
    assert_eq!(span.table().free_bytes(), 0, "CONTROL: full");
    let second = declared(&mut span, 10);
    assert_eq!(rows_put(&second, &mut span, 9, plain_body(9)), Ok(()));
    assert_eq!(sns(&rows_answered(&second, &mut span, None)), vec![9]);
    assert_eq!(sns(&rows_answered(&first, &mut span, None)), vec![2]);
}

/// A cache answers the newest samples of its own depth whatever another cache of the session
/// puts, as each upstream cache owns its queue: here the arena holds exactly the samples both
/// depths promise, and a busy cache past its depth lets go of its own oldest sample, not the other
/// cache's. A subscriber recovering the quiet cache's first sample asks for it by number. Red on a
/// store that makes room from its oldest sample whichever cache kept it.
#[test]
fn a_busy_cache_lets_go_of_no_sample_another_cache_keeps_within_its_depth() {
    // Both depths, whole.
    let mut span = Span::of(2 * QUEUE + 4 * PLAIN);
    let (quiet, busy) = (declared(&mut span, 2), declared(&mut span, 2));
    for sn in 0..2 {
        assert_eq!(rows_put(&quiet, &mut span, sn, plain_body(sn)), Ok(()));
    }
    for sn in 10..14 {
        assert_eq!(rows_put(&busy, &mut span, sn, plain_body(sn)), Ok(()));
    }
    assert_eq!(
        sns(&rows_answered(&busy, &mut span, None)),
        vec![12, 13],
        "the busy cache's own depth"
    );
    assert_eq!(
        sns(&rows_answered(&quiet, &mut span, Some(b"_sn=0..0"))),
        vec![0],
        "the recovering subscriber gets the sample the quiet cache promised"
    );
    assert_eq!(
        sns(&rows_answered(&quiet, &mut span, None)),
        vec![0, 1],
        "the quiet cache's whole depth"
    );
}

/// A put's admission takes the room its sample will be kept in, so another cache's put admitted
/// after it finds the bytes taken; withdrawn, the room comes back. Turned red by an admission that
/// only counts the bytes free, or a withdrawal that keeps them.
#[test]
fn an_admitted_room_stands_until_it_is_kept_or_withdrawn() {
    let mut span = Span::of(2 * QUEUE + PLAIN);
    let (first, second) = (declared(&mut span, 4), declared(&mut span, 4));
    let room = first
        .check_room(span.table(), &plain_body(0))
        .expect("a block free");
    assert_eq!(
        second.check_room(span.table(), &plain_body(1)),
        Ok(CacheRoom::unreserved()),
        "the one free block is admitted to the first cache's put"
    );
    first.withdraw(span.table(), room);
    assert_eq!(first.live(span.table()), 0, "a withdrawn put keeps nothing");
    assert_eq!(rows_put(&second, &mut span, 1, plain_body(1)), Ok(()));
}

/// A sample longer than the arena holds is admitted with no room by a cache that lets its oldest go,
/// so its put goes on unkept, and refused by one that refuses new samples; neither lets anything go
/// for it. Turned red by an admission that lets the cache's samples go for a sample that can never
/// fit, or that answers both policies alike.
#[test]
fn a_sample_past_the_arena_is_kept_by_no_cache_and_refused_by_one_that_refuses() {
    let mut span = Span::of(QUEUE + 3 * PLAIN);
    let rows = declared(&mut span, 4);
    assert_eq!(rows_put(&rows, &mut span, 0, plain_body(0)), Ok(()));
    let long = [0u8; 2048];
    assert_eq!(rows_put(&rows, &mut span, 1, numbered_body(&long)), Ok(()));
    assert_eq!(rows.live(span.table()), 1, "nothing went for it");
    assert_eq!(sns(&rows_answered(&rows, &mut span, None)), vec![0]);

    let mut span = Span::of(QUEUE + 3 * PLAIN);
    let refusing = CacheRows::declare(
        CacheConfig {
            max_samples: 4,
            ..CacheConfig::default()
        },
        Overflow::RefuseNew,
        span.table(),
    )
    .expect("the arena has a block free");
    assert_eq!(rows_put(&refusing, &mut span, 0, plain_body(0)), Ok(()));
    assert_eq!(
        refusing.check_room(span.table(), &numbered_body(&long)),
        Err(PublishError::ExceedsCacheRoom)
    );
    assert_eq!(refusing.live(span.table()), 1, "nothing went for it");
}

/// A cache keeps a sample that takes every byte its arena has beside its queue, and none a byte
/// longer. Turned red by an admission that counts a sample's block short or long.
#[test]
fn a_cache_keeps_a_sample_as_long_as_its_arena_and_none_longer() {
    const ROOM: usize = 1024;
    let bytes = [7u8; ROOM + 1];
    let kept = |len: usize| {
        let mut span = Span::of(QUEUE + ROOM);
        let rows = declared(&mut span, 4);
        assert_eq!(
            rows_put(&rows, &mut span, 0, numbered_body(&bytes[..len])),
            Ok(())
        );
        // The ask counts one more, so it is told as the first where every sample before it was kept.
        (rows.live(span.table()), span.table().count_unkept())
    };
    let longest = (0..=ROOM)
        .rev()
        .find(|&len| kept(len).0 == 1)
        .expect("a short sample is kept");
    assert!(longest > ROOM - 128, "its head and stamps alone beside it");
    let told = |count| records::CacheTable::TELLS.then_some(count);
    assert_eq!(kept(longest), (1, told(1)), "none was not");
    assert_eq!(kept(longest + 1), (0, told(2)), "one was");
}

/// A sample longer than its cache's share, the others within theirs, is sent and not kept, and is
/// counted apart from those let go of, which hide it from the log otherwise; no cache loses any for
/// it. Turned red by one that goes by untold, or by a cache within its share that gives.
#[test]
fn a_sample_longer_than_its_caches_share_is_told() {
    let mut span = Span::of(2 * QUEUE + 4 * PLAIN);
    let (first, second) = (declared(&mut span, 10), declared(&mut span, 10));
    for sn in 0..5 {
        for rows in [&first, &second] {
            assert_eq!(rows_put(rows, &mut span, sn, plain_body(sn)), Ok(()));
        }
    }
    assert_eq!(second.queue.share(span.table()), 2 * PLAIN);
    let long = [0; 2 * PLAIN];
    assert_eq!(
        rows_put(&second, &mut span, 5, numbered_body(&long)),
        Ok(()),
        "the put goes on"
    );
    for rows in [&first, &second] {
        assert_eq!(sns(&rows_answered(rows, &mut span, None)), vec![3, 4]);
    }
    assert_eq!(
        second.queue.unkept(span.table(), 2 * PLAIN + 1, false),
        (2 * PLAIN, "too long")
    );
    // The ask counts one more: the second, told as such.
    let told = records::CacheTable::TELLS.then_some(2);
    assert_eq!(span.table().count_unkept(), told);
}

/// A sample is counted as never kept where its put goes out and its cache keeps nothing, once: not as
/// it is asked for room, which it may have by the time it is kept, or whose put may be refused its time,
/// and so for one longer than the room it was admitted to. Turned red by a count at the ask, or a sample
/// not kept that goes by uncounted.
#[cfg(feature = "history-counts")]
#[test]
fn a_sample_is_counted_never_kept_as_its_put_keeps_nothing() {
    let counts = wz_session_core::cache_arena::HistoryCounts::new();
    let mut span = Span::of(2 * QUEUE + PLAIN);
    // SAFETY: the counts stand to the end of the test, past the arena.
    unsafe { span.table().count_in(core::ptr::NonNull::from(&counts)) };
    let (first, second) = (declared(&mut span, 4), declared(&mut span, 4));
    let time = TimestampHint::new(100, &[1]).unwrap();
    let room = first
        .check_room(span.table(), &plain_body(0))
        .expect("a block free");
    let none = second.check_room(span.table(), &plain_body(1));
    assert_eq!(none, Ok(CacheRoom::unreserved()));
    first.withdraw(span.table(), room);
    let none = none.expect("admitted with no room");
    second.keep(span.table(), none, &plain_body(1), None, &time);
    assert_eq!(second.live(span.table()), 1, "the room came back");
    assert_eq!((counts.dropped(), counts.not_kept()), (0, 0));

    let long = [0u8; 2048];
    let none = second
        .check_room(span.table(), &numbered_body(&long))
        .expect("admitted with no room");
    second.withdraw(span.table(), none);
    assert_eq!(counts.not_kept(), 0, "its put was refused");
    assert_eq!(
        rows_put(&second, &mut span, 2, numbered_body(&long)),
        Ok(())
    );
    assert_eq!((counts.dropped(), counts.not_kept()), (0, 1));

    second.retract(span.table());
    let third = declared(&mut span, 4);
    let room = third
        .check_room(span.table(), &plain_body(3))
        .expect("a block free");
    third.keep(span.table(), room, &numbered_body(&long), None, &time);
    assert_eq!(third.live(span.table()), 0);
    assert_eq!((counts.dropped(), counts.not_kept()), (0, 2));
}

/// A sample let go of for want of room below its cache's depth is counted lost, and one let go of past
/// the depth is not, nor one never kept, which is counted apart. Turned red by a cache that says nothing of what it lost,
/// or that counts what its depth lets go.
#[test]
fn a_sample_lost_below_its_caches_depth_is_counted() {
    let losses = |depth: usize, long: bool| {
        let mut span = Span::of(QUEUE + 3 * PLAIN);
        let rows = declared(&mut span, depth);
        for sn in 0..5 {
            assert_eq!(rows_put(&rows, &mut span, sn, plain_body(sn)), Ok(()));
        }
        if long {
            assert_eq!(
                rows_put(&rows, &mut span, 5, numbered_body(&[0; 2048])),
                Ok(())
            );
        }
        assert_eq!(rows.live(span.table()), 3);
        // Told at each doubling, so the asks until the next one tell how many were counted.
        let asks = 1
            + (0..8)
                .take_while(|_| span.table().count_lost().is_none())
                .count();
        (sns(&rows_answered(&rows, &mut span, None)), asks)
    };
    let counted = |asks: usize| if records::CacheTable::TELLS { asks } else { 9 };
    assert_eq!(
        losses(3, false),
        (vec![2, 3, 4], counted(1)),
        "the depth's own"
    );
    // Two went below the depth: the next told is the fourth, two asks on.
    assert_eq!(losses(4, false), (vec![2, 3, 4], counted(2)));
    // And one was never kept, which is none of these.
    assert_eq!(losses(4, true), (vec![2, 3, 4], counted(2)));
}

/// A cache that is data of its publisher's row keeps its newest samples of its depth in the table
/// it is handed, answers them oldest first, and lets every sample go when its publisher is
/// retracted, with no reach of the table of its own.
///
/// # Control
///
/// A keep that ignores the depth reds the count; an answer that walks another queue reds the
/// replies; a retraction that leaves the samples reds the last count.
#[test]
fn a_cache_as_row_data_keeps_answers_and_retracts_in_the_table_it_is_handed() {
    let mut span = Span::of(1024);
    let rows = declared(&mut span, 2);
    let other = declared(&mut span, 2);
    assert_eq!(rows_put(&other, &mut span, 9, plain_body(9)), Ok(()));
    for sn in 0..3 {
        assert_eq!(rows_put(&rows, &mut span, sn, plain_body(sn)), Ok(()));
    }
    assert_eq!(rows.live(span.table()), 2, "the oldest went for the third");
    assert_eq!(sns(&rows_answered(&rows, &mut span, None)), vec![1, 2]);
    rows.retract(span.table());
    assert_eq!(sns(&rows_answered(&other, &mut span, None)), vec![9]);
    assert_eq!(
        other.live(span.table()),
        1,
        "the other cache's sample stays"
    );
}

/// A cache read with zenoh-pico's reader answers a `_time` range as zenoh-pico's cache does: a
/// `now(...)` bound resolved at the query's moment holds the samples after it, and a bound zenoh's
/// grammar reads and zenoh-pico's does not (an RFC3339 instant) filters nothing. Under either reader the
/// time a wz subscriber asks the rest of a history from is that word itself.
///
/// # Control
///
/// Answering with zenoh's grammar reads the instant and filters, which reds the last assertion.
#[test]
fn a_cache_read_with_zenoh_picos_reader_answers_its_ranges() {
    let mut span = Span::of(1024);
    let rows = declared(&mut span, 4);
    for (sn, secs) in [(0u32, 10u64), (1, 20), (2, 30)] {
        let body = SampleBody {
            payload: &[sn as u8],
            encoding: None,
            attachment: None,
            ..plain_body(sn)
        };
        let room = rows.check_room(span.table(), &body).expect("room");
        rows.keep(
            span.table(),
            room,
            &body,
            Some(SourceInfo::new(&[0x07], 9, sn).view()),
            &TimestampHint::new(secs << 32, &[1]).unwrap(),
        );
    }
    let mut answered = |params: &'static [u8]| {
        let mut replies = Rec::default();
        rows.answer(
            span.table(),
            "demo/k",
            &query(Some(params)),
            &mut replies,
            30u64 << 32,
            &PicoTimeReader(crate::pico_time_range::core_head),
        );
        replies
            .keyed
            .iter()
            .map(|(_, payload)| payload[0])
            .collect::<Vec<u8>>()
    };
    assert_eq!(answered(b"_time=[now(-15s)..]"), vec![1, 2]);
    assert_eq!(answered(b"_time=]now(-10s)..now()["), Vec::<u8>::new());
    // A time a wz subscriber asks from is read beside the instant this reader leaves unread.
    assert_eq!(
        answered(b"_since=85899345920;_time=[1970-01-01T00:00:20Z..]"),
        vec![1, 2]
    );
    assert_eq!(answered(b"_since=85899345921"), vec![2]);
    assert_eq!(answered(b"_since=x"), vec![0, 1, 2], "no time, no bound");
    assert_eq!(
        answered(b"_time=[2100-01-01T00:00:00Z..]"),
        vec![0, 1, 2],
        "an instant zenoh-pico's reader does not read filters nothing"
    );
}

/// A cache that holds a sample a history is asked for again from answers that and what it kept after,
/// whatever else the get bounds, in the order it kept them and not of their times; of more than one that
/// is named, from the first it holds. One that holds none of those named, as it let go of it or another
/// id stamped at that time, answers as though none were: never less than it has. Turned red by a place
/// found by the time alone, or by the bounds applied to what follows it.
#[test]
fn a_cache_asked_from_a_sample_it_holds_answers_what_it_kept_from_there() {
    use wz_session_core::selector_params::from_word;
    let mut span = Span::of(1024);
    let rows = declared(&mut span, 4);
    // The one at 25 was stamped by another session, behind one stamped later.
    let kept = [
        (0u32, 10u64, 1u8),
        (1, 20, 1),
        (2, 30, 1),
        (3, 25, 2),
        (4, 40, 1),
    ];
    for (sn, secs, id) in kept {
        let body = SampleBody {
            payload: &[sn as u8],
            encoding: None,
            attachment: None,
            ..plain_body(sn)
        };
        let room = rows.check_room(span.table(), &body).expect("room");
        rows.keep(
            span.table(),
            room,
            &body,
            Some(SourceInfo::new(&[0x07], 9, sn).view()),
            &TimestampHint::new(secs << 32, &[id]).unwrap(),
        );
    }
    let mut answered = |params: &str| {
        let params: &'static str = params.to_string().leak();
        let replies = rows_answered(&rows, &mut span, Some(params.as_bytes()));
        (replies.keyed.iter())
            .map(|(_, payload)| payload[0])
            .collect::<Vec<u8>>()
    };
    let name = |secs: u64, id: u8| {
        let word = from_word(secs << 32, &[id]).expect("an id");
        format!("_from={word:x}")
    };
    let all = [1, 2, 3, 4];
    assert_eq!(answered(""), all, "CONTROL: the first was let go of");
    assert_eq!(answered(&name(30, 1)), [2, 3, 4]);
    assert_eq!(answered(&name(25, 2)), [3, 4], "of the other session's");
    assert_eq!(answered(&name(40, 1)), [4], "the last alone");
    let bounded = format!("_max=1;_time=[1970-01-01T00:00:35Z..];{}", name(30, 1));
    assert_eq!(answered(&bounded), [2, 3, 4], "no bound leaves any out");
    let two = format!("{};{}", name(40, 1), name(30, 1));
    assert_eq!(answered(&two), [2, 3, 4], "the first of those it holds");
    let of_another = format!("{};{}", name(30, 9), name(40, 1));
    assert_eq!(answered(&of_another), [4], "one named is held");
    for (none, why) in [
        (name(10, 1), "let go of"),
        (name(30, 2), "stamped by another at that time"),
        ("_from=".into(), "no word"),
        ("_from=x".into(), "no number"),
        ("_from=10000000000000000".into(), "past a word"),
    ] {
        assert_eq!(answered(&none), all, "{why}");
        assert_eq!(answered(&format!("_max=1;{none}")), [4], "{why}, bounded");
    }
}

/// Two samples of two ids that one word names: an answer begins with the first of them, so never past the
/// one meant. No two of one id have one word, as the CONTROL finds the one time the other id has it at.
#[test]
fn a_word_of_two_samples_begins_an_answer_with_the_first() {
    use wz_session_core::selector_params::from_word;
    let meant = 30u64 << 32;
    let word = from_word(meant, &[1]).expect("an id");
    let factor = from_word(1, &[1]).expect("an id") ^ 1;
    // Its inverse by Newton's step, which doubles the bits that are right.
    let mut inverse = factor;
    for _ in 0..5 {
        inverse = inverse.wrapping_mul(2u64.wrapping_sub(factor.wrapping_mul(inverse)));
    }
    let twin = (word ^ 2).wrapping_mul(inverse);
    assert_eq!(from_word(twin, &[2]), Some(word), "CONTROL");
    assert_ne!(from_word(twin, &[1]), Some(word));
    for twin_first in [false, true] {
        let mut span = Span::of(1024);
        let rows = declared(&mut span, 4);
        let (one, other) = ((meant, 1u8), (twin, 2));
        let pair = if twin_first {
            [other, one]
        } else {
            [one, other]
        };
        for (sn, (time, id)) in [(1, 1), pair[0], pair[1]].into_iter().enumerate() {
            let body = SampleBody {
                payload: &[sn as u8],
                encoding: None,
                attachment: None,
                ..plain_body(sn as u32)
            };
            let room = rows.check_room(span.table(), &body).expect("room");
            let stamp = TimestampHint::new(time, &[id]).unwrap();
            rows.keep(span.table(), room, &body, None, &stamp);
        }
        let params: &'static str = format!("_from={word:x}").leak();
        let replies = rows_answered(&rows, &mut span, Some(params.as_bytes()));
        let sent: Vec<u8> = replies.keyed.iter().map(|(_, one)| one[0]).collect();
        assert_eq!(sent, [1, 2], "the twin first {twin_first}");
    }
}

/// `len` bytes laid on a span's alignment, every one set, and the span over them.
fn lent_words(len: usize) -> (Vec<u64>, core::ptr::NonNull<[u8]>) {
    let mut words = vec![0xA5A5_A5A5_A5A5_A5A5u64; len.div_ceil(8)];
    let base = core::ptr::NonNull::from(&mut words[..]).cast::<u8>();
    (words, core::ptr::NonNull::slice_from_raw_parts(base, len))
}

/// A cache in a memory of its own, which stands where it was made while the cache does.
struct Lent {
    memory: Box<CacheMemory>,
    cache: CacheIn,
}

/// A cache of `depth` over `span`, with `overflow`.
///
/// # Safety
/// `span` outlives the cache and nothing else touches it.
unsafe fn lent_cache(span: core::ptr::NonNull<[u8]>, depth: usize, overflow: Overflow) -> Lent {
    let config = CacheConfig {
        max_samples: depth,
        ..CacheConfig::default()
    };
    // SAFETY: the caller's.
    let memory = Box::new(unsafe { CacheMemory::lent(span) }.expect("the span holds an arena"));
    let rows = memory.declare(config, overflow).expect("a block free");
    // SAFETY: the memory stays in its box, held beside the cache.
    let at = unsafe { CacheMemoryAt::new(core::ptr::NonNull::from(&*memory)) };
    Lent {
        cache: CacheIn::new(rows, at),
        memory,
    }
}

/// A plain body of eight bytes: a sample of one [`PLAIN`] block.
fn plain_body(sn: u32) -> SampleBody<'static> {
    const PAYLOADS: [[u8; 8]; 16] = [
        [0; 8], [1; 8], [2; 8], [3; 8], [4; 8], [5; 8], [6; 8], [7; 8], [8; 8], [9; 8], [10; 8],
        [11; 8], [12; 8], [13; 8], [14; 8], [15; 8],
    ];
    SampleBody {
        keyexpr: "demo/k",
        payload: &PAYLOADS[sn as usize % 16],
        kind: SampleKind::Put,
        encoding: None,
        attachment: None,
        other_zid: 1,
        #[cfg(feature = "transport-shm")]
        shared: None,
    }
}

/// Admit and keep a plain sample numbered `sn` in `cache`, as a put does: the admission's
/// answer.
fn lent_put(lent: &Lent, sn: u32) -> Result<(), PublishError> {
    let cache = &lent.cache;
    let room = cache.check_room(&plain_body(sn))?;
    cache.keep(
        room,
        &plain_body(sn),
        Some(SourceInfo::new(&[0x07], 9, sn).view()),
        &TimestampHint::new(100 + u64::from(sn), &[1]).unwrap(),
    );
    Ok(())
}

/// What `cache` answers a query of every sample with.
fn lent_replies(lent: &Lent) -> Rec {
    let mut replies = Rec::default();
    lent.cache.answer(
        "demo/k",
        &query(None),
        &mut replies,
        0,
        &TimeGrammar(wz_session_core::time_range::core_float),
    );
    replies
}

/// A cache in lent bytes that lets its oldest go keeps its newest `depth` samples, whatever the
/// bytes held before. Turned red by a cache that reads them as they were, or a keep that ignores
/// the depth.
#[test]
fn a_lent_cache_that_evicts_keeps_its_newest_samples() {
    let (_words, span) = lent_words(1024);
    // SAFETY: `_words` outlives the cache.
    let lent = unsafe { lent_cache(span, 3, Overflow::EvictOldest) };
    assert!(lent.cache.is_empty(), "what the bytes held is no sample");
    for sn in 0..6 {
        assert_eq!(lent_put(&lent, sn), Ok(()));
    }
    assert_eq!(sns(&lent_replies(&lent)), [3, 4, 5]);
}

/// A cache in lent bytes that refuses a new sample refuses it past its depth and past its bytes,
/// keeping what it holds, and its admissions hold their room: a second admission that would not
/// fit beside the first is refused until the first is withdrawn. Turned red by an admission that
/// reads only what is kept, or a keep that lets a kept sample go.
#[test]
fn a_lent_cache_that_refuses_new_keeps_what_it_holds_and_holds_what_it_admitted() {
    let (_words, span) = lent_words(records::tests::bytes_of_blocks(QUEUE + 2 * PLAIN) + 8);
    // SAFETY: `_words` outlives the cache.
    let by_bytes = unsafe { lent_cache(span, 9, Overflow::RefuseNew) };
    assert_eq!(lent_put(&by_bytes, 0), Ok(()));
    let admitted = by_bytes.cache.check_room(&plain_body(1)).expect("admitted");
    assert_eq!(
        by_bytes.cache.check_room(&plain_body(2)),
        Err(PublishError::ExceedsCacheRoom),
        "the bytes are kept or admitted"
    );
    by_bytes.cache.withdraw(admitted);
    assert_eq!(
        lent_put(&by_bytes, 2),
        Ok(()),
        "the withdrawal gave the room back"
    );
    assert_eq!(lent_put(&by_bytes, 3), Err(PublishError::ExceedsCacheRoom));
    assert_eq!(sns(&lent_replies(&by_bytes)), [0, 2]);

    let (_words, span) = lent_words(1024);
    // SAFETY: as above.
    let by_depth = unsafe { lent_cache(span, 2, Overflow::RefuseNew) };
    for sn in 0..2 {
        assert_eq!(lent_put(&by_depth, sn), Ok(()));
    }
    assert_eq!(lent_put(&by_depth, 2), Err(PublishError::ExceedsCacheRoom));
    assert_eq!(sns(&lent_replies(&by_depth)), [0, 1]);
}

/// A sample kept in lent bytes is answered with everything it was sent with: its key, payload,
/// encoding and schema, attachment, time and source. Turned red by a lent cache that keeps a part
/// short.
#[test]
fn a_lent_cache_answers_a_sample_with_all_it_was_sent_with() {
    let (_words, span) = lent_words(1024);
    // SAFETY: `_words` outlives the cache.
    let lent = unsafe { lent_cache(span, 4, Overflow::RefuseNew) };
    let room = lent
        .cache
        .check_room(&numbered_body(b"payload"))
        .expect("room");
    lent.cache.keep(
        room,
        &numbered_body(b"payload"),
        Some(SourceInfo::new(&[0x07], 9, 41).view()),
        &TimestampHint::new(1234, &[1]).unwrap(),
    );
    let replies = lent_replies(&lent);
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

/// Once a memory let its bytes go a cache there reads them no more: it admits, keeps and answers
/// nothing, its retraction and a second let-go do nothing, and no cache is declared in it nor a
/// share reserved. Turned red by a let-go that leaves the arena (a later put writes the program's
/// bytes again).
#[test]
fn a_lent_cache_let_go_of_reads_its_bytes_no_more() {
    let (words, span) = lent_words(1024);
    // SAFETY: `words` outlives the cache.
    let lent = unsafe { lent_cache(span, 4, Overflow::EvictOldest) };
    let (cache, memory) = (lent.cache, &lent.memory);
    assert_eq!(lent_put(&lent, 0), Ok(()));
    memory.let_go();
    memory.let_go();
    assert_eq!((cache.len(), memory.free()), (0, 0));
    assert!(lent_replies(&lent).sourced.is_empty());
    assert_eq!(
        cache.check_room(&plain_body(1)),
        Err(PublishError::ExceedsCacheRoom)
    );
    assert!(memory
        .declare(CacheConfig::default(), Overflow::EvictOldest)
        .is_none());
    let before = words.clone();
    cache.retract();
    cache.keep(
        CacheRoom::unreserved(),
        &plain_body(1),
        None,
        &TimestampHint::new(1, &[1]).unwrap(),
    );
    assert_eq!(words, before, "nothing was written after the let-go");
}

/// Bytes too few for the cache's queue and one sample, or off a span's alignment, make no cache and
/// are left as they were. Turned red by a cache made over a span it cannot keep a sample in, or
/// bytes written before the refusal.
#[test]
fn lent_bytes_too_short_or_misaligned_make_no_cache() {
    let (words, span) = lent_words(lent_span_bytes(1, 0).expect("a size") - 8);
    // SAFETY: `words` outlives the call.
    assert!(unsafe { CacheMemory::lent(span) }.is_none());
    assert!(words.iter().all(|word| *word == 0xA5A5_A5A5_A5A5_A5A5));
    let (words, span) = lent_words(1024);
    let base = span.cast::<u8>();
    // SAFETY: one byte past the base stays in the words, which outlive the call.
    let skewed = core::ptr::NonNull::slice_from_raw_parts(
        unsafe { core::ptr::NonNull::new_unchecked(base.as_ptr().add(1)) },
        span.len() - 8,
    );
    // SAFETY: as above.
    assert!(unsafe { CacheMemory::lent(skewed) }.is_none());
    assert!(words.iter().all(|word| *word == 0xA5A5_A5A5_A5A5_A5A5));
}

/// A cache in lent bytes is the cache an arena holds, reached through its memory: the same
/// depth lets the same oldest go, the same query is answered with the same replies, and a sample
/// past its bytes takes no room as one past the rows' takes none. Turned red by a keep that
/// takes another room than the rows', or an answer that reads another queue or another reply QoS.
#[test]
fn a_lent_cache_keeps_and_answers_as_the_rows_of_an_arena_do() {
    let config = CacheConfig {
        max_samples: 2,
        ..CacheConfig::default()
    };
    let mut span = Span::of(1024);
    let rows = CacheRows::declare(config, Overflow::EvictOldest, span.table()).expect("a block");
    let (_words, lent_span) = lent_words(1280);
    // SAFETY: `_words` outlives the cache.
    let lent = unsafe { lent_cache(lent_span, 2, Overflow::EvictOldest) };
    let payloads: Vec<Vec<u8>> = (0..3u8).map(|sn| vec![sn; 120]).collect();
    for (sn, payload) in payloads.iter().enumerate() {
        let sn = sn as u32;
        assert_eq!(
            rows_put(&rows, &mut span, sn, numbered_body(payload)),
            Ok(())
        );
        let room = lent
            .cache
            .check_room(&numbered_body(payload))
            .expect("room");
        lent.cache.keep(
            room,
            &numbered_body(payload),
            Some(SourceInfo::new(&[0x07], 9, sn).view()),
            &TimestampHint::new(100 + u64::from(sn), &[1]).unwrap(),
        );
    }
    let (from_rows, from_lent) = (rows_answered(&rows, &mut span, None), lent_replies(&lent));
    assert_eq!(sns(&from_rows), [1, 2]);
    assert_eq!(from_lent.sourced, from_rows.sourced);
    assert_eq!(from_lent.keyed, from_rows.keyed);
    assert_eq!(from_lent.metas, from_rows.metas);
    assert_eq!(lent.cache.len(), 2);

    let long = [0u8; 4096];
    assert_eq!(
        rows.check_room(span.table(), &numbered_body(&long)),
        Ok(CacheRoom::unreserved())
    );
    assert_eq!(
        lent.cache.check_room(&numbered_body(&long)),
        Ok(CacheRoom::unreserved())
    );
}

/// A memory made in a place lies at the place's start, over the rest of it on a granule; its
/// caches' samples come out of the one arena, a retraction gives them back, and a place of a head
/// alone holds no cache. Turned red by an arena laid over its head, or a retraction that leaves bytes
/// taken.
#[test]
fn a_memory_made_in_a_place_shares_its_bytes_among_its_caches() {
    use wz_session_core::cache_arena::{table_bytes, CacheLate};
    let head = CacheMemory::HEAD;
    assert!(head.size() >= core::mem::size_of::<CacheMemory>());
    assert_eq!(head.size() % wz_heap::tlsf::GRANULE, 0);
    let len = head.size() + table_bytes(1024);
    let mut words = vec![0u128; len.div_ceil(16)];
    let place = core::ptr::NonNull::slice_from_raw_parts(
        core::ptr::NonNull::from(&mut words[..]).cast::<u8>(),
        len,
    );
    // SAFETY: the words lie on a granule and outlive the memory, which alone uses them.
    let memory = unsafe { CacheMemory::make_in(place, CacheLate::WHOLE, None) };
    assert_eq!(memory.cast::<u8>(), place.cast::<u8>());
    // SAFETY: as above.
    let at = unsafe { CacheMemoryAt::new(memory) };
    let whole = at.get().free();
    let config = CacheConfig {
        max_samples: 2,
        ..CacheConfig::default()
    };
    let declared = || {
        let rows = at.get().declare(config, Overflow::EvictOldest);
        CacheIn::new(rows.expect("a block free"), at)
    };
    let (cache, other) = (declared(), declared());
    let keep = |sn| {
        let room = cache.check_room(&plain_body(sn)).expect("room");
        let time = TimestampHint::new(1, &[1]).unwrap();
        let source = SourceInfo::new(&[0x07], 9, sn);
        cache.keep(room, &plain_body(sn), Some(source.view()), &time);
    };
    keep(1);
    assert_eq!(cache.len(), 1);
    assert_eq!(at.get().free(), whole - 2 * QUEUE - PLAIN);
    other.retract();
    assert_eq!(at.get().free(), whole - QUEUE - PLAIN);
    keep(2);
    assert_eq!(at.get().free(), whole - QUEUE - 2 * PLAIN);
    cache.retract();
    assert_eq!(at.get().free(), whole);

    let mut words = vec![0u128; head.size().div_ceil(16)];
    let place = core::ptr::NonNull::slice_from_raw_parts(
        core::ptr::NonNull::from(&mut words[..]).cast::<u8>(),
        head.size(),
    );
    // SAFETY: as above.
    let bare = unsafe { CacheMemoryAt::new(CacheMemory::make_in(place, CacheLate::WHOLE, None)) };
    assert!(bare
        .get()
        .declare(CacheConfig::default(), Overflow::EvictOldest)
        .is_none());
}

/// Caches of one memory put into from as many threads at once keep to their shares as they do in turn,
/// whatever order the threads take the memory's lock in: the one whose samples fit its share keeps every
/// one, those put more keep their newest without a hole, and each sample is read back whole. The CONTROL
/// is that those put more let samples go. Turned red by a cache's sample let go of, moved or linked
/// between two takes of the lock, or by one within its share that gives.
#[test]
#[cfg_attr(
    miri,
    ignore = "thousands of schedules; the other tests read the same bodies"
)]
fn caches_put_into_from_several_threads_keep_to_their_shares() {
    use wz_host_sync::model::{check, scope};
    use wz_session_core::cache_arena::{table_bytes, CacheLate};
    /// The samples each cache is put, all but the last before the threads run.
    const PUTS: u32 = 16;
    check(|| {
        let sizes = [1_500, 1_500, 40];
        let len = CacheMemory::HEAD.size() + table_bytes(32 * 1024);
        let mut words = vec![0u128; len.div_ceil(16)];
        let place = core::ptr::NonNull::slice_from_raw_parts(
            core::ptr::NonNull::from(&mut words[..]).cast::<u8>(),
            len,
        );
        // SAFETY: the words lie on a granule and outlive the memory, which alone uses them.
        let at = unsafe { CacheMemoryAt::new(CacheMemory::make_in(place, CacheLate::WHOLE, None)) };
        let config = CacheConfig {
            max_samples: PUTS as usize,
            ..CacheConfig::default()
        };
        let caches = sizes.map(|size| {
            let rows = at.get().declare(config, Overflow::EvictOldest);
            (rows.expect("a block free"), size)
        });
        let share = at.get().free() / sizes.len();
        let put = |rows, size: usize, sn: u32| {
            let cache = CacheIn::new(rows, at);
            let payload = vec![sn as u8; size];
            let body = numbered_body(&payload);
            let room = cache.check_room(&body).expect("its put goes on");
            let time = TimestampHint::new(1, &[1]).expect("a short id");
            let source = SourceInfo::new(&[7], 9, sn);
            cache.keep(room, &body, Some(source.view()), &time);
        };
        for (rows, size) in caches {
            (0..PUTS - 1).for_each(|sn| put(rows, size, sn));
        }
        scope(|threads| {
            for (rows, size) in caches {
                let put = &put;
                threads.spawn(move || put(rows, size, PUTS - 1));
            }
        });
        for (rows, size) in caches {
            let mut kept = Vec::new();
            at.get().with_table(|table| {
                rows.queue.each_at(table, &mut |record| {
                    // SAFETY: a record the cache keeps, read under the memory's lock.
                    let sample = unsafe { records::Record::view(record) };
                    let sn = sample.source_info.map_or(u32::MAX, |by| by.sn());
                    assert_eq!(sample.payload.len(), size);
                    assert!(sample.payload.iter().all(|&byte| byte == sn as u8));
                    kept.push(sn);
                });
            });
            let newest: Vec<u32> = (PUTS - kept.len() as u32..PUTS).collect();
            assert_eq!(kept, newest, "{size} bytes: the newest without a hole");
            // Two puts under way at once are in no share, and each may have cost one sample more.
            let least = (share / (size + 128)).saturating_sub(2);
            assert!(least > 0, "CONTROL: a share holds more than those two");
            assert!(
                kept.len() >= least.min(PUTS as usize),
                "{size} bytes: {}",
                kept.len()
            );
            let whole = kept.len() == PUTS as usize;
            assert_eq!(whole, size == 40, "{size} bytes: {}", kept.len());
        }
    });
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

/// A cache on the heap answers what a cache in an arena answers for the same samples: each reply's
/// arm, key, payload, source, timestamp, encoding with its schema and attachment, in the same
/// order and under the same `_sn` and `_max` filters, past an eviction. Turned red by a heap
/// record whose key is read as another part, or that is let go of while it is kept.
#[test]
fn a_heap_cache_answers_as_a_cache_in_an_arena_for_the_same_samples() {
    let long = [0x5Au8; 40];
    let bodies = [
        numbered_body(&[0xA0, 0xA1]),
        SampleBody::of("demo/k", &long, SampleKind::Put),
        SampleBody::of("demo/k", &[], SampleKind::Del),
        numbered_body(&long),
        SampleBody::of("demo/k", &[0xB0], SampleKind::Put),
    ];
    let config = CacheConfig {
        max_samples: 4,
        ..CacheConfig::default()
    };
    let store = CacheStore::new(config);
    let mut span = Span::of(2048);
    let rows = declared(&mut span, config.max_samples);
    for (sn, body) in (0u32..).zip(bodies) {
        let source = SourceInfo::new(&[0x07], 9, sn);
        let time = TimestampHint::new(100 + u64::from(sn), &[1]).unwrap();
        let copy = SampleBody {
            encoding: body.encoding,
            attachment: body.attachment,
            ..SampleBody::of(body.keyexpr, body.payload, body.kind)
        };
        store.retain(copy, Some(source.view()), &time);
        // Its time is under another's id, as the publisher tells the cache.
        let body = SampleBody {
            other_zid: 1,
            ..body
        };
        rows_put(&rows, &mut span, sn, body).expect("the span holds every sample");
    }
    for params in [
        None,
        Some(&b"_sn=2.."[..]),
        Some(&b"_max=2"[..]),
        Some(&b"_sn=1..3;_max=1"[..]),
    ] {
        let mut heap = Rec::default();
        store.query_handler(|| 0)(&query(params), &mut heap);
        let in_arena = rows_answered(&rows, &mut span, params);
        assert!(!heap.arms.is_empty(), "the query {params:?} is answered");
        assert_eq!(heap.arms, in_arena.arms, "the arms of {params:?}");
        assert_eq!(heap.keyed, in_arena.keyed, "the Puts of {params:?}");
        assert_eq!(heap.sourced, in_arena.sourced, "the sources of {params:?}");
        assert_eq!(heap.dels, in_arena.dels, "the Dels of {params:?}");
        assert_eq!(heap.metas, in_arena.metas, "the encodings of {params:?}");
    }
}

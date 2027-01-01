// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The plain functions and values a subscriber reads around its gets, against no session.

#[cfg(feature = "advanced-recovery")]
use super::*;
#[cfg(feature = "advanced-recovery")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
use crate::advanced_contract::AdvancedContract::Zenoh;
#[cfg(feature = "advanced-recovery")]
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
use crate::advanced_contract::AdvancedContract::ZenohPico;
#[cfg(feature = "advanced-recovery")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
use wz_session_core::zid_hex::zid_to_zenoh_hex;

/// The zid `bytes` held in place, as a parsed token holds it.
#[cfg(feature = "advanced-recovery")]
fn held(bytes: &[u8]) -> TimestampZid {
    TimestampZid::new(bytes).expect("an at most 16-byte test zid")
}

/// The key expression of an `@adv` publisher token parses to the shape it names.
///
/// R2552 — the `uhlc` case is the new one, and the assertion that matters
/// is that it is a VALUE and not `None`: it used to fall into the same
/// answer as a broken key expression, and the two want opposite responses.
/// A malformed discriminator (`xx`) must still be `None`, or "timestamped"
/// would become the catch-all that swallows real parse failures.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn parse_heartbeat_source_round_trips_and_rejects_malformed() {
    let zid = vec![0x09u8, 0xAB];
    let ke = format!("demo/data/@adv/pub/{}/7/_", zid_to_zenoh_hex(&zid));
    assert_eq!(
        parse_heartbeat_source(Zenoh, &ke),
        Some(AdvPublisherSource::Sequenced {
            zid: held(&zid),
            eid: 7
        })
    );
    // The shape wz's own publisher emits for `Sequencing::{Timestamp,None}`.
    let uhlc_ke = format!("demo/data/@adv/pub/{}/uhlc/_", zid_to_zenoh_hex(&zid));
    assert_eq!(
        parse_heartbeat_source(Zenoh, &uhlc_ke),
        Some(AdvPublisherSource::Timestamped { zid: held(&zid) })
    );
    // R2555 — an `@adv/pub` token whose ZID does not decode is the THIRD
    // shape, not a rejection: upstream still queries such a publisher's
    // cache. `zz` is not hex, so `zenoh_hex_to_zid` refuses it exactly
    // where upstream's `ZenohId::from_str` refuses.
    assert_eq!(
        parse_heartbeat_source(Zenoh, "demo/@adv/pub/zz/7/_"),
        Some(AdvPublisherSource::Unidentified),
        "an unreadable zid must be DISTINGUISHABLE from a non-token: one is \
         a publisher whose history is still recoverable, the other is not"
    );
    // ... and the discriminator is not even reached in that case, so a
    // `uhlc` token with an unreadable zid is the same shape.
    assert_eq!(
        parse_heartbeat_source(Zenoh, "demo/@adv/pub/zz/uhlc/_"),
        Some(AdvPublisherSource::Unidentified)
    );
    // Malformed: no @adv, wrong marker, discriminator neither uhlc nor u32.
    // These are the ONLY cases left that mean "nothing to query".
    assert_eq!(parse_heartbeat_source(Zenoh, "demo/data"), None);
    assert_eq!(parse_heartbeat_source(Zenoh, "demo/@adv/sub/ff/7/_"), None);
    assert_eq!(parse_heartbeat_source(Zenoh, "demo/@adv/pub/ff/xx/_"), None);
}

/// The key is read from its first `@adv` chunk on, and a key that ends before a chunk the
/// parse needs is no token: the walk stops where the key does. Turned red by a parse that reads
/// from a later `@adv` than the first, or past the key's end.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_heartbeat_key_is_read_from_its_first_adv_chunk_and_ends_with_the_key() {
    let first = zid_to_zenoh_hex(&[0x09, 0xAB]);
    let second = zid_to_zenoh_hex(&[0xFF]);
    assert_eq!(
        parse_heartbeat_source(
            Zenoh,
            &format!("a/@adv/pub/{first}/7/_/@adv/pub/{second}/9/_")
        ),
        Some(AdvPublisherSource::Sequenced {
            zid: held(&[0x09, 0xAB]),
            eid: 7
        })
    );
    assert_eq!(
        parse_heartbeat_source(Zenoh, &format!("a/@adv/sub/@adv/pub/{second}/9/_")),
        None
    );
    assert_eq!(parse_heartbeat_source(Zenoh, "a/@adv"), None);
    assert_eq!(parse_heartbeat_source(Zenoh, "a/@adv/pub"), None);
    assert_eq!(
        parse_heartbeat_source(Zenoh, &format!("a/@adv/pub/{second}")),
        None
    );
    assert_eq!(
        parse_heartbeat_source(Zenoh, &format!("a/@adv/pub/{second}/uhlc")),
        Some(AdvPublisherSource::Timestamped { zid: held(&[0xFF]) })
    );
}

/// zenoh-pico's reader takes the key's last five chunks from the back: 32 digits of zid that are
/// not all zero, an id `strtoul` reads whole that is not 0, or `uhlc`, and `@adv` four chunks
/// before the end; any other key is dropped, an unreadable zid included, and zenoh's text of a
/// zid with fewer digits is one. Turned red by the zenoh-pico arm reading forward, keeping
/// zenoh's unidentified arm, or taking the id 0.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[test]
fn zenoh_picos_reader_takes_five_chunks_from_the_back_and_drops_the_rest() {
    let wide = "000000000000000000000000000009ab";
    let zid = held(&[0xAB, 0x09]);
    assert_eq!(
        parse_heartbeat_source(ZenohPico, &format!("demo/@adv/pub/{wide}/7/_")),
        Some(AdvPublisherSource::Sequenced {
            zid: zid.clone(),
            eid: 7
        })
    );
    assert_eq!(
        parse_heartbeat_source(ZenohPico, &format!("a/b/@adv/pub/{wide}/uhlc/m")),
        Some(AdvPublisherSource::Timestamped { zid: zid.clone() })
    );
    // The greatest id in its ten digits; a sign would make it eleven, which is refused below.
    assert_eq!(
        parse_heartbeat_source(ZenohPico, &format!("demo/@adv/pub/{wide}/4294967295/_")),
        Some(AdvPublisherSource::Sequenced {
            zid: zid.clone(),
            eid: u32::MAX
        })
    );
    for dropped in [
        // zenoh's text of the same zid, which zenoh's reader takes.
        "demo/@adv/pub/9ab/7/_".to_owned(),
        format!("demo/@adv/pub/{}/7/_", wide.to_uppercase()),
        format!("demo/@adv/pub/0{wide}/7/_"),
        "demo/@adv/pub/00000000000000000000000000000000/7/_".to_owned(),
        format!("demo/@adv/pub/{wide}/0/_"),
        format!("demo/@adv/pub/{wide}/12345678901/_"),
        format!("demo/@adv/pub/{wide}/+4294967295/_"),
        format!("demo/@adv/pub/{wide}/7x/_"),
        // A metadata of two chunks moves the zid out of its place.
        format!("demo/@adv/pub/{wide}/7/m/n"),
        format!("demo/adv/pub/{wide}/7/_"),
        format!("@adv/pub/{wide}/7"),
    ] {
        assert_eq!(
            parse_heartbeat_source(ZenohPico, &dropped),
            None,
            "{dropped}"
        );
    }
    // The kind is not read.
    assert!(parse_heartbeat_source(ZenohPico, &format!("demo/@adv/sub/{wide}/7/_")).is_some());
}

/// zenoh's reader keeps its own reading of zenoh's text of a zid, which zenoh-pico's drops.
/// Turned red by zenoh's arm reading the key as zenoh-pico's does.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn zenohs_reader_takes_the_zid_text_zenoh_picos_drops() {
    assert_eq!(
        parse_heartbeat_source(Zenoh, "demo/@adv/pub/9ab/7/_"),
        Some(AdvPublisherSource::Sequenced {
            zid: held(&[0xAB, 0x09]),
            eid: 7
        })
    );
}

/// `strtoul`'s reading, whole text or none: white space and a sign before the digits, a
/// negative number negated in `unsigned long`. Turned red by a reader that refuses what C's
/// takes, or takes text after the digits.
#[cfg(feature = "advanced-recovery")]
#[test]
fn an_id_is_read_as_strtoul_reads_it() {
    assert_eq!(c_strtoul_u32("7"), Some(7));
    assert_eq!(c_strtoul_u32(" \t7"), Some(7));
    assert_eq!(c_strtoul_u32("+7"), Some(7));
    assert_eq!(c_strtoul_u32("0000000007"), Some(7));
    assert_eq!(c_strtoul_u32("-0"), Some(0));
    let minus_one = if core::mem::size_of::<core::ffi::c_ulong>() == 4 {
        Some(u32::MAX)
    } else {
        None
    };
    assert_eq!(c_strtoul_u32("-1"), minus_one);
    // Past `unsigned long` it reads as its greatest, which a `u32` holds only where they are one.
    assert_eq!(c_strtoul_u32("4294967296"), minus_one);
    for refused in ["", " ", "+", "7 ", "x7", "0x7", "12345678901"] {
        assert_eq!(c_strtoul_u32(refused), None, "{refused:?}");
    }
}

/// R311y92 (review S1) — the `@adv` namespace SSOT round-trip: a KE built by the
/// publisher's `publisher_adv_ke` parses back through the subscriber's
/// `parse_heartbeat_source` to the same `(zid, eid)`. This couples the two sides through
/// the shared `advanced_ke` module, so a drift on either the construct or the parse side
/// fails here (previously the publisher consts + the subscriber inline literals could
/// diverge silently).
#[cfg(feature = "advanced-recovery")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn publisher_adv_ke_round_trips_through_parse() {
    let zid = vec![0x09u8, 0xAB];
    let zid_hex = zid_to_zenoh_hex(&zid);
    let ke = crate::advanced_ke::publisher_adv_ke("demo/data", &zid_hex, "7", None);
    assert!(
        ke.starts_with("demo/data/@adv/pub/") && ke.ends_with("/7/_"),
        "the publisher @adv KE has the @adv/pub/.../_ shape, got {ke}"
    );
    assert_eq!(
        parse_heartbeat_source(Zenoh, &ke),
        Some(AdvPublisherSource::Sequenced {
            zid: held(&zid),
            eid: 7
        }),
        "the publisher-built KE parses back to its source via the shared @adv SSOT"
    );
    // R2552 — the SAME round trip for the shape the publisher emits under
    // `Sequencing::{Timestamp, None}`. Built through `publisher_adv_ke`
    // with the SSOT constant, so this fails if either side ever spells the
    // discriminator itself again.
    let uhlc_ke = crate::advanced_ke::publisher_adv_ke(
        "demo/data",
        &zid_hex,
        crate::advanced_ke::KE_ADV_UHLC,
        None,
    );
    assert_eq!(
        parse_heartbeat_source(Zenoh, &uhlc_ke),
        Some(AdvPublisherSource::Timestamped { zid: held(&zid) }),
        "a timestamped publisher's own KE parses back to the timestamped shape"
    );
}

/// R311y89 (review C3) — the pure timeout-ms conversion. The lower clamp keeps
/// a recovery GET on its own configured timeout. R311y326 — pre-y326 the clamp's
/// bite was that a `0`/sub-ms `Duration` would pass through as the never-expire
/// sentinel and wedge a no-answerer GET; now `effective_timeout_ms` resolves a
/// `0` to the platform default, so the clamp pins intent (a live 1 ms deadline)
/// rather than the platform fallback, not never-expire-avoidance.
#[cfg(feature = "advanced-recovery")]
#[test]
fn recovery_query_timeout_ms_clamps_to_a_live_deadline() {
    // The zenoh default (10s) maps to 10000 ms.
    assert_eq!(recovery_query_timeout_ms(Duration::from_secs(10)), 10_000);
    // A zero / sub-ms timeout clamps UP to 1 ms — a live deadline, not the
    // platform default it would otherwise resolve to.
    assert_eq!(recovery_query_timeout_ms(Duration::ZERO), 1);
    assert_eq!(recovery_query_timeout_ms(Duration::from_micros(500)), 1);
    // A timeout past u32::MAX ms caps at u32::MAX (the with_timeout_ms field is u32).
    assert_eq!(
        recovery_query_timeout_ms(Duration::from_millis(u64::from(u32::MAX) + 1)),
        u32::MAX
    );
}

/// R311y442 — what the selector says is the thing a foreign peer logs: the
/// parts are `;`-joined, the bare `_anyke` flag is ALWAYS there, and the `_time` bound is
/// zenoh's `[now(-<age>s)..]` Display.
///
/// R311y442 REWROTE the expectations, and what they used to say is the
/// point. This test PINNED `_max=2&_time=[now(-30s)..]` and a `None` for the
/// no-knobs case — that is, it certified the two defects as the contract. A
/// wz cache reads the `&` form back (it split on `&` too), so the assertion
/// held on both sides of a wz<->wz round trip while being unreadable to
/// every real zenoh and zenoh-pico peer, and the absent `_anyke` meant a
/// conformant responder would refuse every reply. Neither is observable
/// without a foreign counterparty, which is why the leg in
/// `wz_advanced_pubsub_zenoh_ext_interop.rs` is what closes this, not a
/// stricter unit test.
#[cfg(feature = "advanced-history")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn history_selector_emits_max_and_time() {
    // No knobs is no longer "no parameters": `_anyke` is not optional, it is
    // what makes an `@adv` reply legal at all.
    assert_eq!(history_selector(None, None), "_anyke".to_string());
    assert_eq!(history_selector(Some(2), None), "_max=2;_anyke".to_string());
    assert_eq!(
        history_selector(None, Some(Duration::from_secs(30))),
        "_time=[now(-30s)..];_anyke".to_string()
    );
    assert_eq!(
        history_selector(Some(2), Some(Duration::from_secs(30))),
        "_max=2;_time=[now(-30s)..];_anyke".to_string()
    );
}

/// An age of whole milliseconds, which is every age the C doors hand over, is written as the
/// seconds `f64`'s `Display` prints for it, so the selector reads as zenoh's does; an age finer
/// than a millisecond is written to the nanosecond. Turned red by a fraction written with its
/// trailing zeros, without its leading zeros, or rounded.
#[cfg(feature = "advanced-history")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn an_age_is_written_as_the_seconds_it_is() {
    for ms in [
        1u64,
        10,
        100,
        999,
        1_000,
        1_500,
        60_000,
        86_400_123,
        1_000_000_000_000_000,
    ] {
        let age = Duration::from_millis(ms);
        assert_eq!(
            GetParameters::history(Zenoh, None, Some(age)).as_str(),
            format!("_time=[now(-{}s)..]", ms as f64 / 1000.0),
            "{ms} ms"
        );
    }
    for (age, seconds) in [
        (Duration::from_nanos(1), "0.000000001"),
        (Duration::from_micros(1_500), "0.0015"),
        (Duration::new(3, 120_000_000), "3.12"),
        (Duration::new(7, 999_999_999), "7.999999999"),
    ] {
        assert_eq!(
            GetParameters::history(Zenoh, None, Some(age)).as_str(),
            format!("_time=[now(-{seconds}s)..]"),
        );
    }
}

/// A cache reading the selector picks the samples it picked when the age was written as `f64`
/// seconds: the two texts resolve to one range. Turned red by an age written in another unit or
/// value than the one asked for.
#[cfg(feature = "advanced-history")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_cache_reads_the_age_as_the_range_the_seconds_named() {
    use crate::time_range::{ntp64_to_system_time, of_parameters};

    let now = ntp64_to_system_time(1_000_000u64 << 32);
    for age in [
        Duration::from_millis(1),
        Duration::from_millis(1_500),
        Duration::from_secs(30),
        Duration::from_millis(86_400_123),
        Duration::from_micros(2_500),
        Duration::from_nanos(1_234_567_891),
    ] {
        let written = GetParameters::history(Zenoh, None, Some(age));
        let range = of_parameters(written.as_str(), now);
        assert!(range.is_some(), "{} is a range", written.as_str());
        assert_eq!(
            range,
            of_parameters(&format!("_time=[now(-{}s)..]", age.as_secs_f64()), now),
            "{}",
            written.as_str()
        );
    }
}

/// The parameters a history or recovery get lends are the selector's text without the flag,
/// which the get writes after them; the longest `usize` and age fit the bound, so no part is
/// ever left out. Turned red by a bound under the longest age text.
#[cfg(feature = "advanced-history")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn get_parameters_write_the_selector_and_the_longest_values_fit() {
    assert_eq!(GetParameters::history(Zenoh, None, None).as_bytes(), b"");
    assert_eq!(
        GetParameters::history(Zenoh, Some(2), Some(Duration::from_secs(30))).as_str(),
        "_max=2;_time=[now(-30s)..]"
    );
    assert_eq!(
        GetParameters::history(Zenoh, None, Some(Duration::ZERO)).as_str(),
        "_time=[now()..]"
    );
    assert_eq!(
        GetParameters::recovery(Zenoh, Some(7), None).as_str(),
        "_sn=7.."
    );
    assert_eq!(
        GetParameters::recovery(Zenoh, Some(7), Some(9)).as_str(),
        "_sn=7..9"
    );
    // An open start is left out of the text, as zenoh and zenoh-pico write it.
    assert_eq!(
        GetParameters::recovery(Zenoh, None, None).as_str(),
        "_sn=.."
    );
    assert_eq!(
        GetParameters::recovery(Zenoh, None, Some(9)).as_str(),
        "_sn=..9"
    );
    assert_eq!(
        GetParameters::history(Zenoh, Some(usize::MAX), Some(Duration::MAX)).as_str(),
        format!(
            "_max={};_time=[now(-{}.999999999s)..]",
            usize::MAX,
            u64::MAX
        ),
        "the longest values are written whole"
    );
    assert_eq!(
        GetParameters::recovery(Zenoh, Some(u32::MAX), Some(u32::MAX)).as_str(),
        format!("_sn={}..{}", u32::MAX, u32::MAX)
    );
}

/// Under zenoh-pico's contract every get's parameters open with the flag, as zenoh-pico writes
/// them, so the get writes no second one; a bound of zero is no bound, and the age is the
/// `%.17f` text of its milliseconds in seconds, the longest of each still written whole. Turned
/// red by the flag written after the parameters or not at all, a zero bound written, or the age
/// written in zenoh's text.
#[cfg(feature = "advanced-history")]
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[test]
fn zenoh_picos_parameters_open_with_the_flag_and_write_the_age_as_printf_does() {
    let history = |depth, age| GetParameters::history(ZenohPico, depth, age);
    assert_eq!(history(None, None).as_str(), "_anyke");
    assert!(history(None, None).carries_anyke());
    assert_eq!(
        history(Some(4), Some(Duration::from_millis(100))).as_str(),
        "_anyke;_max=4;_time=[now(-0.10000000000000001s)..]"
    );
    assert_eq!(
        history(Some(0), Some(Duration::from_micros(999))).as_str(),
        "_anyke",
        "a zero depth and an age under a millisecond bound nothing"
    );
    assert_eq!(
        GetParameters::recovery(ZenohPico, Some(7), None).as_str(),
        "_anyke;_sn=7.."
    );
    assert_eq!(
        GetParameters::recovery(ZenohPico, None, Some(9)).as_str(),
        "_anyke;_sn=..9"
    );
    assert_eq!(
        history(Some(usize::MAX), Some(Duration::MAX)).as_str(),
        format!(
            "_anyke;_max={};_time=[now(-18446744073709552s)..]",
            usize::MAX
        ),
        "the longest values are written whole"
    );
}

/// A history asked for again names each sample it is asked from beside its bounds, and leaves out whole
/// one that does not fit, so what is asked stays a list a cache reads. Turned red by a bound left out for
/// a name, or a name cut.
#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
#[test]
fn a_history_asked_for_again_names_what_fits_beside_its_bounds() {
    use wz_session_core::selector_params::{each_param, FROM_PARAM};
    let mut asked = GetParameters::history(ZenohPico, Some(4), None);
    asked.go_on_from(0xab);
    asked.go_on_from(u64::MAX);
    assert_eq!(
        asked.as_str(),
        "_anyke;_max=4;_from=ab;_from=ffffffffffffffff"
    );
    // An age whose seconds take eleven digits before the point and seventeen behind it.
    let of_most_digits = Duration::from_millis(34_359_738_367_001);
    for (most, age, fit) in [
        (None, None, 4),
        (Some(4), None, 3),
        (Some(usize::MAX), Some(Duration::MAX), 1),
        (Some(usize::MAX), Some(of_most_digits), 0),
    ] {
        let mut asked = GetParameters::history(ZenohPico, most, age);
        let bounds = asked.as_str().to_string();
        for _ in 0..8 {
            asked.go_on_from(u64::MAX);
        }
        let names = (asked.as_str().strip_prefix(bounds.as_str())).expect("the bounds stay");
        let named: Vec<_> = each_param(names).filter(|one| !one.0.is_empty()).collect();
        assert_eq!(
            named,
            vec![(FROM_PARAM, "ffffffffffffffff"); fit],
            "{bounds}"
        );
    }
}

/// A get that has no room to name each source names those that lack something before the whole ones,
/// whichever comes first. Turned red by a whole one that keeps one that lacks something out, or that takes
/// its place.
#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
#[test]
fn a_source_that_lacks_something_is_named_before_a_whole_one() {
    for (named, words) in [
        (&[][..], [0; 4]),
        (&[(1, true), (2, false)], [2, 0, 0, 1]),
        (
            &[(1, true), (2, true), (3, true), (4, true), (5, true)],
            [5, 3, 2, 1],
        ),
        (
            &[(1, true), (2, true), (3, true), (4, false), (5, false)],
            [4, 5, 2, 1],
        ),
        (
            &[(1, false), (2, false), (3, false), (4, true), (5, true)],
            [1, 2, 3, 5],
        ),
        (
            &[(1, false), (2, true), (3, false), (4, false), (5, false)],
            [1, 3, 4, 5],
        ),
        (
            &[
                (1, false),
                (2, false),
                (3, false),
                (4, false),
                (5, true),
                (6, false),
            ],
            [1, 2, 3, 4],
        ),
    ] {
        let mut from = AsksFrom::default();
        for (word, whole) in named {
            from.name(*word, *whole);
        }
        assert_eq!(from.words, words, "{named:?}");
    }
}

/// The rest of a history is asked for from a time in both texts a cache may read: the word itself, and
/// the instant, which is no later than the word's and within a nanosecond of it, whatever the day. Turned
/// red by a leap day misplaced, an instant past the word's, or a longest text cut.
#[cfg(feature = "advanced-history")]
#[test]
fn the_rest_of_a_history_is_asked_from_an_instant_every_cache_can_read() {
    use wz_session_core::selector_params::param_value;
    use wz_session_core::time_range::parse_rfc3339_weak;
    let fractions = [0, 1, 1 << 31, u64::from(u32::MAX)];
    // Each day a word names, at a moment that moves through it.
    for day in 0..=u64::from(u32::MAX) / 86_400 {
        let secs = (day * 86_400 + day * 7_919 % 86_400).min(u64::from(u32::MAX));
        let word = secs << 32 | fractions[day as usize % fractions.len()];
        let asked = GetParameters::rest(AdvancedContract::default(), Some(usize::MAX), word);
        assert_eq!(
            param_value(asked.as_str(), "_since"),
            Some(word.to_string().as_str())
        );
        let range = param_value(asked.as_str(), "_time").expect("a range");
        let instant = (range.strip_prefix('['))
            .and_then(|range| range.strip_suffix("..]"))
            .expect("from an instant on");
        let read = parse_rfc3339_weak(instant).expect("zenoh reads it");
        let word_ns = (u128::from(word) * 1_000_000_000) >> 32;
        assert_eq!(read.as_nanos(), word_ns, "{instant}");
    }
}

/// Under zenoh's contract the parameters leave the flag to the get and write the age as the
/// seconds it is. Turned red by zenoh's parameters written in zenoh-pico's text.
#[cfg(feature = "advanced-history")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn zenohs_parameters_leave_the_flag_to_the_get_and_write_the_age_as_its_seconds() {
    assert!(
        !GetParameters::recovery(Zenoh, Some(7), None).carries_anyke(),
        "under zenoh's contract the get writes the flag"
    );
    assert_eq!(
        GetParameters::history(Zenoh, Some(4), Some(Duration::from_millis(100))).as_str(),
        "_max=4;_time=[now(-0.1s)..]"
    );
}

/// A sample recovered from a reply is built from the reply's bytes as they
/// are held: a reply off the wire holds ranges of the frame it arrived in, so
/// the recovered sample holds the very same bytes (payload and attachment),
/// not copies, as a live sample does. The reply here is a Put over one lent
/// buffer, and the pointers say whether the sample took ranges of it.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_recovered_sample_holds_the_storage_its_reply_holds() {
    use wz_session_core::link::RxBytes;
    use wz_session_core::reply::{InboundReply, InboundReplyBody};

    let frame = RxBytes::lend(b"PAYLOADATTACH".to_vec());
    let payload = frame.subslice(0..7).expect("a range of the frame");
    let attachment = frame.subslice(7..13).expect("a range of the frame");
    let reply = InboundReply {
        rid: 1,
        keyexpr_literal: "demo/recovered".into(),
        body: InboundReplyBody::Put {
            payload: payload.clone(),
            attachment: Some(attachment.clone()),
            encoding: None,
            source_info: None,
            timestamp: None,
        },
        responder: None,
        qos: None,
        stamp: Default::default(),
    };

    let sample = recovered_sample_from_reply(&reply.record()).expect("a Put reply recovers");

    assert_eq!(sample.payload.as_slice(), b"PAYLOAD");
    assert_eq!(
        sample.payload.as_ptr(),
        payload.as_ptr(),
        "the recovered payload is the reply's own bytes, not a copy of them"
    );
    let kept = sample.attachment.as_ref().expect("the attachment recovers");
    assert_eq!(kept.as_slice(), b"ATTACH");
    assert_eq!(
        kept.as_ptr(),
        attachment.as_ptr(),
        "and so is the attachment"
    );
}

/// A recovered reply read as a record hands on the reply's own bytes and its encoding, and a sample
/// copied out of that record keeps the encoding, which the record gives only as its parts.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_recovered_record_reads_the_reply_where_it_lies() {
    use wz_session_core::link::RxBytes;
    use wz_session_core::reply::{InboundReply, InboundReplyBody};
    use wz_session_core::sample::EncodingHint;
    use wz_session_core::sample_kind::SampleKind;

    let reply = InboundReply {
        rid: 1,
        keyexpr_literal: "demo/recovered".into(),
        body: InboundReplyBody::Put {
            payload: RxBytes::from(b"PAYLOAD".to_vec()),
            attachment: None,
            encoding: Some((0x0B, Some(b"text".to_vec()))),
            source_info: None,
            timestamp: None,
        },
        responder: None,
        qos: None,
        stamp: Default::default(),
    };

    let record = reply.record();
    let sample = recovered_record(&record).expect("a Put reply recovers");
    assert_eq!(sample.kind, SampleKind::Put);
    assert_eq!(sample.keyexpr, "demo/recovered");
    assert_eq!(
        sample.payload.as_ptr(),
        record.payload.flat().expect("one slice").as_ptr(),
        "the record reads the reply's bytes where they lie"
    );
    assert_eq!(sample.encoding, Some((0x0B, Some(&b"text"[..]))));

    let sample = recovered_sample_from_reply(&reply.record()).expect("a Put reply recovers");
    assert_eq!(
        sample.encoding,
        Some(EncodingHint {
            packed_id: 0x0B,
            schema: Some(b"text".to_vec()),
        }),
        "a sample copied out of the record keeps the encoding the record gives as parts"
    );
}

/// A put reply reads as its sample where it lies, and a sample copied out of it holds every part
/// whole; an error recovers nothing. Turned red by a record that drops a part, or reads an error's
/// payload as a sample's.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_put_reply_is_lent_as_its_sample_and_copied_whole() {
    use wz_session_core::byte_run::ReplyRun;
    use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
    use wz_session_core::sample::EncodingHint;

    let payload = b"PAYLOAD";
    let reply = ReplyRef {
        encoding: Some((0x0B, Some(ReplyRun::of(b"text")))),
        attachment: Some(ReplyRun::of(b"ATTACHED")),
        ..ReplyRef::new(1, "demo/recovered", ReplyKind::Put, payload)
    };
    let lent = recovered_record(&reply).expect("a Put reply recovers");
    assert_eq!(
        lent.payload.as_ptr(),
        payload.as_ptr(),
        "read where it lies"
    );
    let sample = recovered_sample_from_reply(&reply).expect("a Put reply recovers");
    assert_eq!(sample.payload.as_slice(), payload);
    assert_eq!(
        sample.attachment.as_ref().map(|kept| kept.as_slice()),
        Some(&b"ATTACHED"[..])
    );
    assert_eq!(
        sample.encoding,
        Some(EncodingHint {
            packed_id: 0x0B,
            schema: Some(b"text".to_vec()),
        })
    );
    let err = ReplyRef::new(1, "demo/recovered", ReplyKind::Err, payload);
    assert!(
        recovered_sample_from_reply(&err).is_none(),
        "an error recovers nothing"
    );
}

/// A recovered sample is handed in its reply's call, so it says the last call that reads its payload
/// where the reply does, and nothing where the reply says nothing, the CONTROL. Turned red by a record
/// that leaves out what the reply says of its call.
#[cfg(all(feature = "advanced-recovery", feature = "transport-shm"))]
#[test]
fn a_recovered_sample_says_the_last_call_its_reply_says() {
    use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
    use wz_session_core::sink::LastCall;

    let reply = ReplyRef::new(1, "demo/recovered", ReplyKind::Put, b"PAYLOAD");
    let said = |reply: ReplyRef<'_>| {
        recovered_record(&reply)
            .expect("a Put reply recovers")
            .last_call
    };
    assert_eq!(said(reply), LastCall::Unsaid, "CONTROL");
    assert_eq!(said(reply.in_its_last_call()), LastCall::Now);
}

/// A heartbeat's number is read from the four bytes `z_serialize::<u32>` writes, as
/// `z_deserialize::<u32>` reads them, and a payload of any other length carries none.
///
/// # Control
///
/// Reading the bytes most significant first reds the round trip; reading a prefix of a longer
/// payload reds the last assertion.
#[cfg(all(feature = "advanced-recovery", feature = "engine-host"))]
#[test]
fn a_heartbeat_number_is_read_as_the_serializer_writes_it() {
    use wz_session_core::serde_codec::{z_deserialize, z_serialize};
    for n in [0u32, 1, 0x0102_0304, u32::MAX] {
        let payload = z_serialize(&n).expect("a test runs under no serialization quota");
        assert_eq!(heartbeat_number(&payload), Some(n));
        assert_eq!(
            z_deserialize::<u32>(&payload).ok(),
            heartbeat_number(&payload)
        );
    }
    assert_eq!(heartbeat_number(&[1, 2, 3]), None, "too short");
    assert_eq!(
        heartbeat_number(&[1, 2, 3, 4, 5]),
        None,
        "bytes past the number"
    );
}

/// A token's or a beacon's key is read with its zid held in place: parsing one takes no memory,
/// so a callback that reads it allocates nothing for it.
///
/// # Control
///
/// A parse that copies the zid to the heap (`zenoh_hex_to_zid`) counts an allocation.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_token_key_is_read_with_its_zid_held_in_place() {
    let ke = format!("demo/data/@adv/pub/{}/7/_", zid_to_zenoh_hex(&[0x09, 0xAB]));
    let before = crate::test_alloc::allocations();
    let parsed = parse_heartbeat_source(Zenoh, &ke);
    let during = crate::test_alloc::allocations() - before;
    assert_eq!(during, 0, "the zid is held in place");
    assert_eq!(
        parsed,
        Some(AdvPublisherSource::Sequenced {
            zid: held(&[0x09, 0xAB]),
            eid: 7
        })
    );
}

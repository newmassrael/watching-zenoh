// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y442 — the zenoh SELECTOR-PARAMETER dialect, as ONE definition for every
//! wz crate that reads or writes a selector.
//!
//! A selector's parameter list is `;`-separated with `=` between key and value
//! (`LIST_SEPARATOR` / `FIELD_SEPARATOR`,
//! `commons/zenoh-protocol/src/core/parameters.rs:32-33`), and zenoh-pico agrees
//! (`_Z_QUERY_PARAMS_LIST_SEPARATOR ";"`,
//! `vendor/zenoh-pico/include/zenoh-pico/utils/query_params.h:34`).
//!
//! ## Why this lives in the shared crate and not next to one consumer
//!
//! The defect R311y442 fixed was not "one function used the wrong character". It
//! was that the dialect had NO definition, so each site invented one and they
//! drifted independently — the `@adv` cache split on `&`, the `@adv` subscriber
//! joined on `&`, and neither could see the other was wrong because they agreed
//! with each other. The first fix put a definition next to the `@adv` code, which
//! left the SAME bug live one crate away in the REST bridge
//! (`wz-rest/src/bridge.rs`, found in review). A per-consumer SSOT is not an SSOT;
//! this module is the crate both consumers already depend on.
//!
//! `wz-capi-pico` keeps its own byte-level spellings (`PARAM_SEPARATOR: u8`,
//! `ANYKE_PARAM: &[u8]`, `wz-capi-pico/src/query.rs:114-118`) because its whole
//! surface is `&[u8]` at an FFI boundary rather than `&str`, and it does not
//! depend on this crate. Those were already CORRECT — the C-API path is where the
//! right spelling survived while the runtime path lost it.
//!
//! ## `_anyke`
//!
//! An advanced cache replies under the CACHED SAMPLE's own keyexpr, which does not
//! intersect the `@adv` keyexpr the GET is addressed to. zenoh's responder refuses
//! such a reply unless the querier opted in: `Query::_reply_sample` bails unless
//! `_accepts_any_replies()` (`zenoh/src/api/queryable.rs:278-287`), and that is
//! exactly the presence of this token (`Parameters::reply_key_expr_any`,
//! `zenoh/src/api/selector.rs:191-194`).
//!
//! `_anyke` is an opt-OUT of the RESPONDER's guard, not a licence to accept
//! anything: upstream pairs it with a local `key_expr.intersects(reply.key_expr())`
//! in every one of its GET callbacks. A caller that emits the token owes that
//! filter — see `wz-runtime-tokio::advanced_subscriber::issue_recovery_get`.
//!
//! ## `alloc`
//!
//! The READ half — the consts, [`param_value`], [`has_param`] — is pure `&str`
//! and compiles on a no-alloc MCU build, which is where it is actually needed:
//! an `@adv` cache answering a selector PARSES, it does not build. Only the two
//! BUILDERS return `String`, and they are `alloc`-gated accordingly.
//!
//! The first version declared `use alloc::string::String` at module top, which
//! every `wz-session-core` build reached. `extern crate alloc` in this crate is
//! `#[cfg(feature = "alloc")]` (lib.rs:19-20), so the no-alloc lanes went red
//! across three hosted jobs while every local gate was green — those lanes run
//! ONLY on hosted CI. Adding a module to this crate means checking
//! `--no-default-features` (and an MCU target) by hand.

use crate::ascii_split::{split_once, AsciiSep};

/// The parameter-list separator (zenoh `LIST_SEPARATOR`; pico
/// `_Z_QUERY_PARAMS_LIST_SEPARATOR`).
pub const PARAM_LIST_SEPARATOR: char = ';';

/// The key/value separator (zenoh `FIELD_SEPARATOR`, `parameters.rs:33`).
pub const PARAM_FIELD_SEPARATOR: char = '=';

/// [`PARAM_LIST_SEPARATOR`] as the byte a list is cut at.
const LIST_SEPARATOR: AsciiSep<1> = AsciiSep::of_char(PARAM_LIST_SEPARATOR);

/// [`PARAM_FIELD_SEPARATOR`] as the byte a parameter is cut at.
const FIELD_SEPARATOR: AsciiSep<1> = AsciiSep::of_char(PARAM_FIELD_SEPARATOR);

/// The reply-keyexpr-any token (zenoh `REPLY_KEY_EXPR_ANY_SEL_PARAM`,
/// `zenoh/src/api/selector.rs:144`; pico `_Z_QUERY_PARAMS_KEY_ANYKE`,
/// `query_params.h:31`). Carried as a BARE token: `set_reply_key_expr_any`
/// inserts an EMPTY value (`selector.rs:179-181`) and a valueless entry renders
/// as the key alone — see zenoh's own round-trip expectation
/// `"_anyke;_filter;_time=[now(-2s)..now(2s)];_timetrick"` (`selector.rs:381`).
pub const ANYKE_PARAM: &str = "_anyke";

/// The flag alone, as it follows an empty parameter list.
const ANYKE_BARE: &[u8] = ANYKE_PARAM.as_bytes();

/// The separator and the flag, as they follow a parameter list that is not empty.
const ANYKE_SEPARATED: &[u8] = b";_anyke";

/// What follows `parameters` when a get appends [`ANYKE_PARAM`] to them: the bare flag after an
/// empty list, the separator and the flag after any other, the bytes `anyke_params` and zenoh's
/// `set_reply_key_expr_any` write. The list and this are written one after the other where the
/// list is sent, so appending the flag copies nothing.
pub const fn anyke_suffix(parameters: &[u8]) -> &'static [u8] {
    if parameters.is_empty() {
        ANYKE_BARE
    } else {
        ANYKE_SEPARATED
    }
}

/// The time-range token (zenoh `TIME_RANGE_KEY`, `zenoh/src/api/selector.rs:145`;
/// pico `_Z_QUERY_PARAMS_KEY_TIME`, `query_params.h`). Unlike [`ANYKE_PARAM`] it
/// carries a value — `_time=[now(-3s)..]` — but the consolidation carve-out that
/// reads it keys on PRESENCE alone, because upstream's does: `time_range()`
/// returns `Some(Err(..))` for an unparseable range and `session.rs:2249` tests
/// `is_some()`, so a malformed `_time` still holds the resolution at
/// [`crate::query_mode::ConsolidationMode::None`] rather than silently
/// consolidating a window the caller asked for.
pub const TIME_RANGE_PARAM: &str = "_time";

/// The earliest time of the samples a history is asked for again from, an NTP64 word in decimal: a wz
/// advanced cache answers none put before it, however it reads [`TIME_RANGE_PARAM`], and one of another
/// implementation reads nothing of it.
pub const SINCE_PARAM: &str = "_since";

/// A sample a history is asked for again from, the word of its time and of the id it was stamped by
/// ([`from_word`]) in hexadecimal, once for each publisher's: a wz advanced cache that holds one of those
/// answers the first it holds and what it kept after, whatever else the get bounds, and one that holds
/// none answers as though none were named. Of two samples one word names the answer begins with the first,
/// so never past the one meant; where that is not held and another id's is, by a chance of one in 2^64 for
/// each such sample, what that cache kept before it is left out and nothing tells. No other implementation reads it: zenoh's cache reads `_sn`,
/// `_max` and `_time` (`zenoh-ext/src/advanced_cache.rs` @ `.get("_sn")`), and zenoh-pico's the same
/// three (`vendor/zenoh-pico/src/collections/advanced_cache.c` @ `_Z_QUERY_PARAMS_KEY_RANGE_LEN`).
pub const FROM_PARAM: &str = "_from";

/// How many samples a get names so at most, as a history's get has room for no more where nothing else
/// bounds it: a cache reads no more of them.
pub const FROM_MOST: usize = 4;

/// The word [`FROM_PARAM`] names the sample by that the id `zid` stamped at `time`, an NTP64 word, or
/// `None` for an id no session has. No two samples of one id have the same, as an odd factor maps no two
/// times to one word; those of two ids have by a chance of one in 2^64.
// Out of line: who asks and who answers read a sample's word by this one body.
#[inline(never)]
pub fn from_word(time: u64, zid: &[u8]) -> Option<u64> {
    /// 2^64 over the golden ratio, odd (Knuth, volume 3, section 6.4).
    const SPREAD: u64 = 0x9e37_79b9_7f4a_7c15;
    let id = u128::from_le_bytes(crate::credential_identity::zid_from_wire(zid)?);
    let (low, high) = (id as u64, (id >> 64) as u64);
    Some(time.wrapping_mul(SPREAD) ^ low ^ high.rotate_left(32))
}

/// Trim the trailing separators zenoh strips when a receiver builds its
/// `Parameters` from an owned string (`trim_end_matches` over
/// `;` / `=` / `|`, `parameters.rs:359-366`; the queryable side goes through that
/// owned path, `zenoh/src/api/session.rs:2441`).
///
/// Without it `_max=5|` reads as the value `5|`, which fails to parse and drops
/// the cap — silently, and in the over-return direction.
fn trim_trailing(params: &str) -> &str {
    params.trim_end_matches([PARAM_LIST_SEPARATOR, PARAM_FIELD_SEPARATOR, '|'])
}

/// Whether `key` is present at all, with or without a value.
///
/// This is zenoh's `contains_key`, and it is the ONLY correct way to read a
/// valueless flag such as [`ANYKE_PARAM`]: upstream's split yields `(key, "")`
/// for a segment with no `=` (`parameters.rs:36-44`), so a flag IS a key with an
/// empty value rather than a segment with no key.
///
/// The one walk of the list is [`param_value`]'s: a key is present exactly when it has a value,
/// the empty value of a bare flag included.
#[inline]
pub fn has_param(params: &str, key: &str) -> bool {
    param_value(params, key).is_some()
}

/// The value bound to `key`, or `None` when the key is absent.
///
/// A valueless key yields `Some("")`, matching zenoh's `get`
/// (`parameters.rs:36-51`) rather than the "no `=` means no key" reading — that
/// difference is invisible for `_sn` / `_max` / `_time` (an empty value fails
/// their parses exactly as a missing key does) but it is the semantic every
/// future reader inherits, and it is what makes [`has_param`] expressible.
/// First occurrence wins, as upstream's `find` does.
///
/// An empty list, a get's with no parameters, holds no key and is answered with no walk: the
/// split and the trim of the separators cost a get about a hundred instructions for nothing.
pub fn param_value<'a>(params: &'a str, key: &str) -> Option<&'a str> {
    if params.is_empty() {
        return None;
    }
    each_param(params).find(|(k, _)| *k == key).map(|(_, v)| v)
}

/// Every `(key, value)` of the list `params`, in order, each split as [`param_value`] splits it:
/// the one walk a reader of several keys makes, as zenoh-pico's `_z_query_params_next` loop is.
pub fn each_param(params: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut rest = trim_trailing(params);
    core::iter::from_fn(move || next_param(&mut rest))
}

/// The next `(key, value)` of the list `rest` holds, `rest` moved past it and past the empty
/// segments before it; `None` once the list is walked.
// Out of line: every reader's loop calls this one body rather than holding a split of its own.
#[inline(never)]
fn next_param<'a>(rest: &mut &'a str) -> Option<(&'a str, &'a str)> {
    loop {
        let list: &'a str = rest;
        if list.is_empty() {
            return None;
        }
        let (segment, tail) = split_once(list, LIST_SEPARATOR).unwrap_or((list, ""));
        *rest = tail;
        if !segment.is_empty() {
            return Some(split_kv(segment));
        }
    }
}

/// zenoh's `split_once`: everything before the first `=` is the key, everything
/// after is the value, and NO `=` means an empty value (`parameters.rs:36-44`).
fn split_kv(kv: &str) -> (&str, &str) {
    split_once(kv, FIELD_SEPARATOR).unwrap_or((kv, ""))
}

/// Whether `key` stands alone as one whole parameter of `params`, with no value: zenoh-pico's
/// reading of a flag (`vendor/zenoh-pico/src/utils/query_params.c` @ `bool _z_parameters_has_anyke(`),
/// over the list's bytes, each parameter bounded by the list's ends or [`PARAM_LIST_SEPARATOR`].
/// A parameter that gives the key a value, or merely contains it, is not the flag, and the bytes
/// need not be text.
pub fn has_bare_flag(params: &[u8], key: &str) -> bool {
    params
        .split(|byte| char::from(*byte) == PARAM_LIST_SEPARATOR)
        .any(|parameter| parameter == key.as_bytes())
}

/// [`param_value`] over the RAW bytes a [`QueryRef`](crate::query_sink::QueryRef)
/// carries, which is the shape every wire-side caller actually holds.
///
/// R2494 (open-debt item 677) — lifted here rather than re-typed at the second
/// call site. `wz-runtime-tokio`'s advanced cache had this exact three-line
/// adapter, under a comment recording why a copy is not a single source of
/// truth: when the parameter DIALECT lived next to one consumer, the `&`-vs-`;`
/// separator bug stayed live in `wz-rest/src/bridge.rs` one crate away. The
/// dialect moved here then; the byte adapter follows it now, for the same
/// reason and before a second copy can drift.
///
/// Non-UTF-8 parameters answer `None` — a selector this node cannot read is a
/// selector whose keys it must not claim to have found.
pub fn param_value_bytes<'a>(params: Option<&'a [u8]>, key: &str) -> Option<&'a str> {
    param_value(core::str::from_utf8(params?).ok()?, key)
}

/// Join `parts` (each already `key=value`) into a parameter list.
#[cfg(feature = "alloc")]
pub fn join_params(parts: &[alloc::string::String]) -> alloc::string::String {
    use alloc::string::String;
    let mut out = String::new();
    for part in parts {
        if !out.is_empty() {
            out.push(PARAM_LIST_SEPARATOR);
        }
        out.push_str(part);
    }
    out
}

/// [`join_params`] plus the bare [`ANYKE_PARAM`] flag: the selector shape every
/// GET into the `@adv` namespace needs, since all of them are answered under a
/// cached sample's own keyexpr. An empty `parts` yields the bare flag.
#[cfg(feature = "alloc")]
pub fn anyke_params(parts: &[alloc::string::String]) -> alloc::string::String {
    let mut out = join_params(parts);
    if !out.is_empty() {
        out.push(PARAM_LIST_SEPARATOR);
    }
    out.push_str(ANYKE_PARAM);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "alloc")]
    use alloc::string::ToString;

    /// The multi-parameter case the `&` dialect got wrong: under `&` the FIRST
    /// key parses with a corrupted value and every later key is invisible.
    #[test]
    fn reads_the_upstream_semicolon_list() {
        let s = "_max=5;_time=[now(-10s)..];_anyke";
        assert_eq!(param_value(s, "_max"), Some("5"));
        assert_eq!(param_value(s, "_time"), Some("[now(-10s)..]"));
        assert_eq!(param_value(s, "_sn"), None);
    }

    /// An empty list holds no key, whichever key is asked, the empty one included, and a list of
    /// separators alone holds none either.
    #[test]
    fn an_empty_list_holds_no_key() {
        assert!(!has_param("", TIME_RANGE_PARAM));
        assert!(!has_param("", ""));
        assert!(!has_param(";;", TIME_RANGE_PARAM));
        assert!(has_param("_time", TIME_RANGE_PARAM));
    }

    /// Whether a key is present is whether its value is found: the one walk answers both, for a
    /// bare flag, a key with a value, an empty value, trailing separators, an empty list, a key that
    /// is a prefix of another, a key named only as a value and the empty key. Turned red by a
    /// presence read that walks the list by a rule of its own.
    #[test]
    fn a_key_is_present_exactly_when_its_value_is_found() {
        let lists = [
            "",
            ";;",
            "_anyke",
            "_max=3;_anyke",
            "_max=3",
            "_max=",
            "_max=5|;",
            "_anykey=1",
            "x=_anyke",
            "=5",
            "_time=[now(-10s)..];_sn=1..2",
        ];
        let keys = ["_anyke", "_max", "_time", "_sn", "", "x"];
        for list in lists {
            for key in keys {
                assert_eq!(
                    has_param(list, key),
                    param_value(list, key).is_some(),
                    "{key:?} in {list:?}"
                );
            }
        }
        assert!(has_param("_max=", "_max"), "an empty value is a value");
        assert!(has_param("=5", ""), "the empty key, named");
        assert!(
            !has_param("x=_anyke", "_anyke"),
            "a key named only as a value"
        );
    }

    /// A lone parameter is separator-independent, which is why the `&` bug
    /// survived: the recovery GET carries only `_sn`.
    #[test]
    fn reads_a_lone_parameter() {
        assert_eq!(param_value("_sn=7..12", "_sn"), Some("7..12"));
    }

    /// R311y442 review (REVIEWER 1, finding 4) — a valueless key is a key with an
    /// EMPTY value, not an absent key. The earlier reading returned `None` here
    /// and its doc asserted that was correct; it is upstream's model inverted,
    /// and it made the flag unreadable through the value accessor.
    #[test]
    fn a_valueless_key_has_an_empty_value_not_no_value() {
        assert_eq!(param_value("_anyke", "_anyke"), Some(""));
        assert_eq!(param_value("_max=3;_anyke", "_anyke"), Some(""));
        assert_eq!(param_value("_max=3;_anyke", "_max"), Some("3"));
        assert!(has_param("_max=3;_anyke", "_anyke"));
        assert!(!has_param("_max=3", "_anyke"));
        // The substring traps a naive `contains` would fall into.
        assert!(!has_param("no_anyke;x=1", "_anyke"));
        assert!(!has_param("_anykey=1", "_anyke"));
    }

    /// R311y442 review (REVIEWER 1, finding 5) — zenoh trims trailing `;`/`=`/`|`
    /// when a receiver builds Parameters from an owned string. Without the trim
    /// `_max=5|` reads as `5|`, fails to parse, and drops the cap.
    #[test]
    fn trailing_separators_are_trimmed_like_upstream() {
        assert_eq!(param_value("_max=5|", "_max"), Some("5"));
        assert_eq!(param_value("_max=5=", "_max"), Some("5"));
        assert_eq!(param_value("_max=5;", "_max"), Some("5"));
        assert_eq!(param_value("_max=5;;", "_max"), Some("5"));
    }

    /// A value may itself contain `=`; only the FIRST one splits.
    #[test]
    fn only_the_first_field_separator_splits() {
        assert_eq!(param_value("_p=x=y;_q=1", "_p"), Some("x=y"));
        assert_eq!(param_value("_p=x=y;_q=1", "_q"), Some("1"));
    }

    /// First occurrence wins, as upstream's `find` does.
    #[test]
    fn duplicate_keys_take_the_first() {
        assert_eq!(param_value("_max=1;_max=2", "_max"), Some("1"));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn builds_the_upstream_shapes() {
        assert_eq!(join_params(&[]), "");
        assert_eq!(anyke_params(&[]), ANYKE_PARAM);
        assert_eq!(anyke_params(&["_sn=7..".to_string()]), "_sn=7..;_anyke");
        assert_eq!(
            anyke_params(&["_max=5".to_string(), "_time=[now(-3s)..]".to_string()]),
            "_max=5;_time=[now(-3s)..];_anyke"
        );
    }

    /// A bare flag is one whole parameter between the list's ends or separators, in any bytes:
    /// a value, a longer name or a name inside another parameter is not it. Turned red by a
    /// reading that searches for the token as a substring or takes a valued one.
    #[test]
    fn a_bare_flag_is_one_whole_parameter() {
        for list in [
            &b"_anyke"[..],
            b"a=1;_anyke",
            b"_anyke;a=1",
            b"\xff;_anyke",
            b"_anykey=1;_anyke",
        ] {
            assert!(has_bare_flag(list, ANYKE_PARAM), "{list:?}");
        }
        for list in [
            &b""[..],
            b"_anyke=1",
            b"no_anyke",
            b"_anykey=1",
            b"a=1;xx_anyke_yy",
            b"x=_anyke",
        ] {
            assert!(!has_bare_flag(list, ANYKE_PARAM), "{list:?}");
        }
    }

    /// The flag appended after a list is the separator and the flag, and after an empty one the
    /// flag alone: the bytes the owned join writes. Turned red by a suffix that drifts from the
    /// separator or the flag.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_anyke_suffix_is_what_the_join_appends() {
        assert_eq!(anyke_suffix(b""), ANYKE_PARAM.as_bytes());
        let mut separated = alloc::string::String::from(PARAM_LIST_SEPARATOR);
        separated.push_str(ANYKE_PARAM);
        assert_eq!(anyke_suffix(b"_sn=7.."), separated.as_bytes());
        let mut joined = b"_sn=7..".to_vec();
        let suffix = anyke_suffix(&joined);
        joined.extend_from_slice(suffix);
        assert_eq!(joined, anyke_params(&["_sn=7..".to_string()]).into_bytes());
    }

    /// The walk hands every pair in order, a flag with an empty value, and skips the empty segments
    /// and the trailing separators zenoh strips. Turned red by a walk that keeps an empty segment
    /// or reads `_max=5|` as the value `5|`.
    #[test]
    fn each_param_walks_every_pair_in_order() {
        let mut pairs = [("", ""); 4];
        let mut n = 0;
        for pair in each_param("_sn=1..2;;_anyke;_max=5|") {
            pairs[n] = pair;
            n += 1;
        }
        assert_eq!(n, 3);
        assert_eq!(pairs[..n], [("_sn", "1..2"), ("_anyke", ""), ("_max", "5")]);
    }

    /// Round-trip: what a querier BUILDS is what a responder READS. The two sides
    /// drifted apart precisely because nothing tied them together.
    #[cfg(feature = "alloc")]
    #[test]
    fn built_params_parse_back() {
        let built = anyke_params(&["_max=5".to_string(), "_time=[now(-3s)..]".to_string()]);
        assert_eq!(param_value(&built, "_max"), Some("5"));
        assert_eq!(param_value(&built, "_time"), Some("[now(-3s)..]"));
        assert!(has_param(&built, ANYKE_PARAM));
    }

    /// The word a sample is named by tells each time of one id and each id of one time apart, each half of
    /// an id among them, and is one for each spelling of an id. Turned red by a word of the time alone.
    #[test]
    fn a_samples_word_tells_its_time_and_its_id() {
        let word = |time, zid: &[u8]| from_word(time, zid).expect("an id");
        assert_eq!(word(7, &[1]), word(7, &[1, 0, 0]));
        let mut far = [0u8; 16];
        far[0] = 1;
        far[15] = 1;
        let words = [
            word(7, &[1]),
            word(8, &[1]),
            word(7 | 1 << 63, &[1]),
            word(7, &[2]),
            word(7, &far),
        ];
        for (at, one) in words.iter().enumerate() {
            assert!(!words[..at].contains(one), "{at}: {words:x?}");
        }
        assert_eq!(from_word(7, &[]), None);
        assert_eq!(from_word(7, &[0; 16]), None);
        assert_eq!(from_word(7, &[1; 17]), None);
    }
}

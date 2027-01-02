// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an advanced subscriber reads and writes around the gets it asks: the `@adv` publisher
//! token a liveliness sample names, the selector of a history get, a reply turned back into a
//! sample, the timeout of a get, and the bookkeeping of the gets in flight.
//!
//! Each is a plain function or value over strings, numbers and a sample, so the host that issues
//! the get (a runtime session's `query` or an engine's `get`) does not decide any of it
//! again.

#[cfg(feature = "advanced-recovery")]
use core::time::Duration;

#[cfg(feature = "advanced-recovery")]
use crate::advanced_contract::AdvancedContract;

#[cfg(feature = "advanced-recovery")]
use super::HashSet;
#[cfg(feature = "advanced-recovery")]
use crate::prelude::*;
#[cfg(feature = "advanced-recovery")]
use crate::sync::Mutex;
#[cfg(feature = "advanced-recovery")]
use wz_host_sync::CalledGuard;
#[cfg(feature = "advanced-recovery")]
#[cfg(feature = "advanced-recovery")]
use wz_session_core::reliability::Reliability;
#[cfg(feature = "advanced-recovery")]
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
#[cfg(feature = "advanced-recovery")]
use wz_session_core::sample::{Sample, TimestampZid};
#[cfg(feature = "advanced-recovery")]
use wz_session_core::sample_kind::SampleKind;
#[cfg(feature = "advanced-recovery")]
use wz_session_core::sink::SampleRef;

/// R311y89 (review C3) — convert a `RecoveryConfig::query_timeout` `Duration`
/// into the `QueryOptions::with_timeout_ms` `u32` ms value, clamped to
/// `[1, u32::MAX]`. The upper clamp keeps the cast lossless (the
/// `with_timeout_ms` field is `u32`).
///
/// R311y326 — the lower clamp's original correctness bite is superseded but the
/// clamp is kept. It said a `0` (a zero / sub-ms `Duration` truncates to `0`)
/// was the `timeout_ms == 0` "never-expire" sentinel that would wedge a
/// no-answerer recovery GET forever. `ext-pubsub-advanced-recovery` composes
/// `query-timeout` (Cargo.toml), so `QueryOptions::effective_timeout_ms` now
/// resolves a `0` to `DEFAULT_QUERY_TIMEOUT_MS` — a `0` would inherit the 10s
/// platform default, not never-expire, so it can no longer wedge. The clamp
/// stays because a recovery GET should carry ITS configured timeout, not fall
/// back to the platform default; `>= 1` pins that intent (a zero-Duration config
/// still yields a live 1 ms deadline rather than silently becoming 10s).
#[cfg(feature = "advanced-recovery")]
pub fn recovery_query_timeout_ms(query_timeout: Duration) -> u32 {
    query_timeout.as_millis().clamp(1, u32::MAX as u128) as u32
}

/// Rebuild a recovery / history reply as a [`Sample`], field for field. `None`
/// for an Err reply. Shared by the recovery and history GETs.
///
/// R2554 — it decides NOTHING about ordering, and that is the point. It used to
/// return `Option<((Vec<u8>, u32), u32, Sample)>` and so had to open with
/// the reply's `source_info?`, dropping every reply without one — which is exactly
/// a timestamped publisher's whole cache. R2553 replaced the tuple with an enum
/// that named both shapes; R2554 removes the fork from here altogether, because
/// a reply is just a sample and the state's `ordered_by` is where a sample's
/// shape is read. Upstream's GET callbacks do the same thing by construction:
/// they hand the sample straight to `handle_sample`.
///
/// R311y561 — the DEL arm. A Del reply is now rebuilt as a Del sample rather
/// than discarded: the `@adv` cache retains deletes since
/// a cached sample carries its kind, so a
/// recovering subscriber sees the retraction it missed instead of silently
/// keeping a resurrected value. This is also why the `ReplyKind` test is now an
/// Err-exclusion rather than a Put-only admission.
///
/// R311y561 also RESTORES the timestamp: the reply's record carries it
/// (`ReplyRef::timestamp`), so the cached timestamp is re-applied here.
///
/// R311y562 CLOSES the last of it, and the fix was never on this side.
/// A cached sample now retains the `encoding` and the
/// `attachment` too, and the recovery reply carries both
/// (`wz_session_core::query_sink::ReplyMeta`), so the two re-applications
/// below finally receive something. They were written at R311y95 and had been
/// dead code ever since — the reply could not carry what the ring never kept,
/// which is why the gap survived a reader who checked only this function. A
/// recovered sample is now field-for-field the live one, minus nothing.
///
/// The Del arm carries neither, and that is the WIRE's rule rather than a
/// residual: `_z_push_body_encode` gates `has_attachment` on `_is_put` and
/// reads the encoding only inside the `_is_put` branch
/// (`vendor/zenoh-pico/src/protocol/codec/message.c:263,269-276`).
#[cfg(feature = "advanced-recovery")]
pub fn recovered_sample_from_reply(reply: &ReplyRef<'_>) -> Option<Sample> {
    recovered_record(reply).map(|record| Sample::from_record(&record))
}

/// A recovery or history reply read as the sample it recovers, where the reply lies: what
/// [`recovered_sample_from_reply`] copies out, lent for the length of the reply's call, so a
/// recovered sample the subscriber hands on at once takes no memory of its own. `None` for an
/// error reply, which recovers nothing. A Del reply reads as a Del sample with no payload; a reply carries no QoS, and its reliability is the
/// default.
#[cfg(feature = "advanced-recovery")]
pub fn recovered_record<'a>(reply: &ReplyRef<'a>) -> Option<SampleRef<'a>> {
    let (kind, payload, payload_shared) = match reply.kind {
        ReplyKind::Err => return None,
        ReplyKind::Del => (SampleKind::Del, &[][..], None),
        ReplyKind::Put => (SampleKind::Put, reply.payload.flat()?, reply.payload_shared),
    };
    let attachment = match reply.attachment {
        Some(run) => Some(run.flat()?),
        None => None,
    };
    let encoding = match reply.encoding {
        Some((packed_id, Some(schema))) => Some((packed_id, Some(schema.flat()?))),
        Some((packed_id, None)) => Some((packed_id, None)),
        None => None,
    };
    let sample = SampleRef {
        attachment,
        attachment_shared: reply.attachment_shared,
        timestamp: reply.timestamp.map(|stamp| (stamp.time, stamp.zid)),
        source_info: reply.source_info,
        encoding,
        payload_shared,
        ..SampleRef::new(reply.keyexpr, payload, kind, Reliability::default())
    };
    Some(sample.in_the_call_of(reply))
}

/// Build the startup history GET selector from the `_max` cap (`sample_depth`)
/// and the `_time` age bound (`max_age`). The `_time` form `[now(-<age>s)..]`
/// writes the age as a decimal number of seconds, which for every age of whole
/// milliseconds is the text zenoh's `TimeRange<TimeExpr>` Display writes for
/// `[Inclusive(Now{offset_secs:-age})..]` (zenoh-util time_range.rs:128-141/
/// 327-339), so a wz cache and a zenoh cache both filter it exactly.
///
/// R311y442 — two changes, and both are what makes the GET legible to a real
/// zenoh cache. The parts are `;`-joined, not `&`-joined (upstream's separator;
/// see [`wz_session_core::selector_params`]), and the list ALWAYS carries the bare
/// `_anyke` flag. The return is therefore no longer `Option`: even with neither
/// knob set the GET must announce that it accepts replies keyed outside the
/// `@adv` namespace it is addressed to, because that is how every cached sample
/// comes back. Without it zenoh's responder refuses each reply and the
/// subscriber recovers nothing at all — measured as 5 refusals against 5 cached
/// samples on a `z_advanced_pub` oracle.
#[cfg(feature = "advanced-history")]
pub fn history_selector(sample_depth: Option<usize>, max_age: Option<Duration>) -> String {
    let stated = GetParameters::history(
        crate::advanced_contract::AdvancedContract::Zenoh,
        sample_depth,
        max_age,
    );
    let flag = core::str::from_utf8(wz_session_core::selector_params::anyke_suffix(
        stated.as_bytes(),
    ))
    .unwrap_or(wz_session_core::selector_params::ANYKE_PARAM);
    let mut selector = String::from(stated.as_str());
    selector.push_str(flag);
    selector
}

/// The most bytes the parameters of a get take as [`GetParameters`] writes them: the flag and the
/// separator zenoh-pico's text opens with, `_max=` and a `usize`, the separator, and
/// `_time=[now(-`, the longer of the two ages, and `s)..]`, which is more than a `_sn` range of
/// two `u32`s takes, or the time a history is asked for from, twice ([`GetParameters::rest`]).
#[cfg(feature = "advanced-recovery")]
const GET_PARAMETERS_BYTES: usize = {
    let age = "_time=[now(-s)..]".len() + crate::pico_time_range::AGE_SECONDS_BYTES;
    let since = "_since=".len() + U64_DIGITS + 1 + "_time=[..]".len() + INSTANT_BYTES;
    wz_session_core::selector_params::ANYKE_PARAM.len()
        + 1
        + "_max=".len()
        + U64_DIGITS
        + 1
        + if age > since { age } else { since }
};

// zenoh-pico's age, seventeen places, is the longer: zenoh's is a `Duration`'s seconds and nine.
#[cfg(feature = "advanced-recovery")]
const _: () = assert!(crate::pico_time_range::AGE_SECONDS_BYTES >= U64_DIGITS + 1 + 9);

/// The most digits a `u64` takes in decimal.
#[cfg(feature = "advanced-recovery")]
const U64_DIGITS: usize = 20;

/// A number in decimal, as `{n}` prints it, written without `core::fmt`.
#[cfg(feature = "advanced-recovery")]
type Digits = wz_session_core::text_out::FixedText<U64_DIGITS>;

/// `n` in decimal.
#[cfg(feature = "advanced-recovery")]
// Out of line: every number a get's parameters write goes through this one body.
#[inline(never)]
fn digits(n: u64) -> Digits {
    use wz_session_core::text_out::TextOut as _;
    let mut text = Digits::new();
    text.push_u64(n);
    text
}

/// `age` in seconds, `<secs>[.<fraction>]`, the fraction's trailing zeros left out and no
/// fraction for a whole second. Written from the integers the `Duration` holds, so the text is
/// the age exactly; for an age of whole milliseconds it is the text `f64`'s `Display` writes for
/// that number of seconds.
#[cfg(feature = "advanced-history")]
// Out of line: a contract's arm is a body of its own, which an image of the other contract alone
// does not link (`AdvancedContract::linked`) and the cost gate reads by name.
#[inline(never)]
fn seconds_text(age: Duration) -> wz_session_core::text_out::FixedText<{ U64_DIGITS + 10 }> {
    use wz_session_core::text_out::TextOut as _;
    let mut text = wz_session_core::text_out::FixedText::new();
    text.push_u64(age.as_secs());
    text.push_fraction(u64::from(age.subsec_nanos()), 1_000_000_000);
    text
}

/// The bytes [`instant_text`] writes at most.
#[cfg(feature = "advanced-recovery")]
const INSTANT_BYTES: usize = "1970-01-01T00:00:00.123456789Z".len();

/// The instant the NTP64 word `time` names as RFC3339 text, which zenoh's `_time` reads: no later than
/// it is, so a range that begins there holds a sample of that time, read to its nanosecond or past it.
#[cfg(feature = "advanced-history")]
#[inline(never)]
fn instant_text(time: u64) -> wz_session_core::text_out::FixedText<INSTANT_BYTES> {
    use wz_session_core::text_out::TextOut as _;
    let mut text = wz_session_core::text_out::FixedText::new();
    let (secs, fraction) = ((time >> 32) as u32, time & u64::from(u32::MAX));
    // The day in the Gregorian calendar's cycle of 400 years, which begins on a 1 March, as its leap
    // day then ends a year (Hinnant, "chrono-Compatible Low-Level Date Algorithms"). A word's seconds
    // end in 2106, within the second cycle after the one 1970 lies in.
    let days = secs / 86_400 + 719_468;
    let (cycle, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let past_new_year = month >= 10;
    text.push_u64(u64::from(cycle * 400 + year + u32::from(past_new_year)));
    let month_of_year = if past_new_year { month - 9 } else { month + 3 };
    push_two(&mut text, '-', month_of_year);
    push_two(&mut text, '-', day - (153 * month + 2) / 5 + 1);
    push_two(&mut text, 'T', secs / 3_600 % 24);
    push_two(&mut text, ':', secs / 60 % 60);
    push_two(&mut text, ':', secs % 60);
    text.push_fraction((fraction * 1_000_000_000) >> 32, 1_000_000_000);
    text.push('Z');
    text
}

/// Write `before` and the two digits of `n`, which is below 100.
#[cfg(feature = "advanced-history")]
#[inline(never)]
fn push_two(text: &mut wz_session_core::text_out::FixedText<INSTANT_BYTES>, before: char, n: u32) {
    use wz_session_core::text_out::TextOut as _;
    text.push(before);
    text.push_u64(u64::from(n / 10));
    text.push_u64(u64::from(n % 10));
}

/// The selector parameters of one get the subscriber asks, in the text of its contract, written
/// where the caller keeps them and lent to the get for the call, so asking it takes no memory.
/// Every get of the subscriber carries the reply-keyexpr-any flag, which the two upstreams place
/// apart: zenoh-pico writes it first (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `// Allow responses for any key expression`), and so it is written here; zenoh's get appends
/// it after the parameters (`accept_replies`), and so the get writes it
/// (`QueryOptionsOf::with_parameters_lent_anyke`) where [`Self::carries_anyke`] says it is not
/// here.
#[cfg(feature = "advanced-recovery")]
pub struct GetParameters {
    bytes: [u8; GET_PARAMETERS_BYTES],
    len: usize,
    anyke: bool,
}

/// What a history's get is asked from ([`State::asks_from`](super::state::State::asks_from)).
#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
#[derive(Default)]
pub(super) struct AsksFrom {
    /// How many of its names are of sources that lack something, from the first on, and how many of whole
    /// ones, from the last back.
    lacking: usize,
    whole: usize,
    /// The time of the first sample it is asked for, where that is for the rest of a history.
    pub(super) since: Option<u64>,
    /// The samples it names where it is for all of one, by their words
    /// ([`from_word`](wz_session_core::selector_params::from_word)), zero for none.
    pub(super) words: [u64; wz_session_core::selector_params::FROM_MOST],
}

#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
impl AsksFrom {
    /// Name the sample `word` of a source, a `whole` one or one that lacks something. Where there is no
    /// room for both the one that lacks is named, as the other's is for the room its answer takes alone.
    pub(super) fn name(&mut self, word: u64, whole: bool) {
        let at = if whole {
            self.whole += 1;
            (self.words.len().saturating_sub(self.whole)).max(self.lacking)
        } else {
            self.lacking += 1;
            self.lacking - 1
        };
        if let Some(name) = self.words.get_mut(at) {
            *name = word;
        }
    }
}

#[cfg(feature = "advanced-recovery")]
impl GetParameters {
    /// The startup or a late publisher's history get: at most `sample_depth` samples of each
    /// source, none older than `max_age`. Under zenoh-pico's contract a bound of zero is no bound,
    /// as zenoh-pico writes neither part for one, and the age is its whole milliseconds in
    /// zenoh-pico's text ([`crate::pico_time_range::age_seconds_text`]).
    #[cfg(feature = "advanced-history")]
    pub fn history(
        contract: AdvancedContract,
        sample_depth: Option<usize>,
        max_age: Option<Duration>,
    ) -> Self {
        let mut parameters = Self::capped(contract, sample_depth);
        parameters.within(contract, max_age);
        parameters
    }

    /// Ask for none older than `max_age`, in the text of `contract`.
    // Out of line: a history's get and that of what is before a source's first sample write it.
    #[cfg(feature = "advanced-history")]
    #[inline(never)]
    pub(super) fn within(&mut self, contract: AdvancedContract, max_age: Option<Duration>) {
        match (contract.linked(), max_age) {
            (_, None) => {}
            // Upstream's `TimeExpr` Display writes a zero offset as `now()`, not `now(-0s)`
            // (zenoh-util/src/time_range.rs:333-339); both parse to the same instant, and the
            // selector is what a foreign peer logs and a diff compares.
            (AdvancedContract::Zenoh, Some(age)) if age.is_zero() => {
                self.push(&["_time=[now()..]"]);
            }
            (AdvancedContract::Zenoh, Some(age)) => {
                let seconds = seconds_text(age);
                self.push(&["_time=[now(-", seconds.prefix(), "s)..]"]);
            }
            (AdvancedContract::ZenohPico, Some(age)) => {
                let ms = u64::try_from(age.as_millis()).unwrap_or(u64::MAX);
                if ms > 0 {
                    let seconds = crate::pico_time_range::age_seconds_text(ms);
                    self.push(&["_time=[now(-", seconds.prefix(), "s)..]"]);
                }
            }
        }
    }

    /// A get of the rest of a history: at most `sample_depth` samples of each source, none put before
    /// `since`, an NTP64 word. A wz cache reads that word itself, whichever upstream's reading of a
    /// range its session has; zenoh's reads the instant, and zenoh-pico's neither, and answers all.
    #[cfg(feature = "advanced-history")]
    pub fn rest(contract: AdvancedContract, sample_depth: Option<usize>, since: u64) -> Self {
        let mut parameters = Self::capped(contract, sample_depth);
        parameters.push(&["_since=", digits(since).prefix()]);
        parameters.push(&["_time=[", instant_text(since).prefix(), "..]"]);
        parameters
    }

    /// The get of a history that is asked from what `from` says: of the rest of it, or of all its bounds hold
    /// past the samples it names.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn history_from(
        contract: AdvancedContract,
        (sample_depth, max_age): (Option<usize>, Option<Duration>),
        from: &AsksFrom,
    ) -> Self {
        if let Some(since) = from.since {
            return Self::rest(contract, sample_depth, since);
        }
        let mut parameters = Self::history(contract, sample_depth, max_age);
        for word in from.words.iter().filter(|word| **word != 0) {
            parameters.go_on_from(*word);
        }
        parameters
    }

    /// Have the get, one of a history asked for again, ask from the sample `word` names too
    /// ([`FROM_PARAM`](wz_session_core::selector_params::FROM_PARAM)): the bounds stay for a cache that holds
    /// none of those named. One that does not fit is not named, and its publisher answers with all it has:
    /// four fit where nothing bounds the history, and none beside a depth and an age of the most digits.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn go_on_from(&mut self, word: u64) {
        use wz_session_core::text_out::TextOut as _;
        let mut from = wz_session_core::text_out::FixedText::<16>::new();
        from.push_hex_u128(u128::from(word));
        self.push(&["_from=", from.prefix()]);
    }

    /// The parameters of a history's get up to its age: at most `sample_depth` samples of each source.
    // Out of line: the get of a history and that of its rest are asked for by one body, which had this
    // laid out for each.
    #[cfg(feature = "advanced-history")]
    #[inline(never)]
    fn capped(contract: AdvancedContract, sample_depth: Option<usize>) -> Self {
        let mut parameters = Self::none(contract);
        let sample_depth = match contract.linked() {
            AdvancedContract::Zenoh => sample_depth,
            AdvancedContract::ZenohPico => sample_depth.filter(|&max| max > 0),
        };
        if let Some(max) = sample_depth {
            let max = digits(u64::try_from(max).unwrap_or(u64::MAX));
            parameters.push(&["_max=", max.prefix()]);
        }
        parameters
    }

    /// A recovery get: the sequence numbers from `from_sn`, up to `to_sn`, each end left out of
    /// the text when it is open.
    pub fn recovery(contract: AdvancedContract, from_sn: Option<u32>, to_sn: Option<u32>) -> Self {
        let mut parameters = Self::none(contract);
        let from = from_sn.map(|sn| digits(u64::from(sn)));
        let to = to_sn.map(|sn| digits(u64::from(sn)));
        parameters.push(&[
            "_sn=",
            from.as_ref().map_or("", |from| from.prefix()),
            "..",
            to.as_ref().map_or("", |to| to.prefix()),
        ]);
        parameters
    }

    /// Whether the flag is written here, first, as zenoh-pico writes it; the get appends it where
    /// it is not.
    pub fn carries_anyke(&self) -> bool {
        self.anyke
    }

    /// The parameters as the get is handed them, the flag among them where
    /// [`Self::carries_anyke`].
    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.len).unwrap_or_default()
    }

    /// [`Self::as_bytes`] as the text it is: only whole pieces of text are written.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.as_bytes()).unwrap_or_default()
    }

    /// No parameters but the flag zenoh-pico opens every get's with.
    fn none(contract: AdvancedContract) -> Self {
        let mut parameters = Self {
            bytes: [0; GET_PARAMETERS_BYTES],
            len: 0,
            anyke: false,
        };
        if contract.linked() == AdvancedContract::ZenohPico {
            parameters.push(&[wz_session_core::selector_params::ANYKE_PARAM]);
            parameters.anyke = parameters.len != 0;
        }
        parameters
    }

    /// Write one parameter, the text of `pieces` in order, after the separator when one precedes
    /// it. A parameter that does not fit is left out whole, so what is written stays a list of
    /// whole parameters; the bound above leaves none out but of those
    /// [`Self::go_on_from`] adds.
    // Out of line: the flag a get opens with and each parameter a walk writes go through this one
    // body.
    #[inline(never)]
    fn push(&mut self, pieces: &[&str]) {
        let start = self.len;
        let mut separator_bytes = [0u8; 4];
        let separator: &str = if start == 0 {
            ""
        } else {
            wz_session_core::selector_params::PARAM_LIST_SEPARATOR.encode_utf8(&mut separator_bytes)
        };
        let mut end = start;
        for piece in core::iter::once(separator).chain(pieces.iter().copied()) {
            let Some(room) = end
                .checked_add(piece.len())
                .and_then(|after| self.bytes.get_mut(end..after))
            else {
                return;
            };
            room.copy_from_slice(piece.as_bytes());
            end = end.saturating_add(piece.len());
        }
        self.len = end;
    }
}

/// R311y592 — the subscriber's in-flight recovery / history GETs, and the seam
/// a teardown cancels them through.
///
/// This is pico's `_ze_advanced_subscriber_state_t::_cancellation_token`: ONE
/// per subscriber state, carried by every recovery / history GET the subscriber
/// issues (`vendor/zenoh-pico/src/api/advanced_subscriber.c:924-928`) and
/// cancelled in the subscriber's drop handler (`advanced_subscriber.c:1230-1231`)
/// so that every resource is released by the time undeclare returns.
///
/// wz reaches the same guarantee through the registration rather than through a
/// token object, because a session's `cancel_pending_query` already IS this
/// tree's cancellation primitive and pico's own token bottoms out in the same
/// place (`_z_cancel_pending_query` is `_z_unregister_pending_query`,
/// `vendor/zenoh-pico/src/session/query.c:290-298`). Adding a second mechanism
/// would leave two spellings of one idea.
///
/// Why this matters beyond tidiness: `State` owns `on_sample`, and at the C
/// ABI that is a C function pointer plus a context the application may free the
/// moment `ze_undeclare_advanced_subscriber` returns. An in-flight GET keeps its
/// own `Arc<Mutex<State>>`, so without this a reply landing one instant after
/// the undeclare called into freed memory.
#[cfg(feature = "advanced-recovery")]
pub struct PendingGets {
    /// `Some` while the subscriber is live, `None` once cancelled. ONE optional
    /// rather than a set plus a `cancelled` flag, so the two can never disagree
    /// under a concurrent cancel — the discipline `wz-capi-pico`'s `CancelFan`
    /// applies to the C `z_get` fan, for the same reason.
    inner: Mutex<Option<InFlight>>,
}

/// The live half of [`PendingGets`].
///
/// Two sets rather than one because a GET can COMPLETE BEFORE IT IS RECORDED: a
/// `Locality::SessionLocal` / `Any` query is answered by the loopback inside
/// the session's `query`, so `on_final` can run before the call returns the rid
/// there is to record. `finished_early` absorbs exactly that ordering; every
/// entry in it is removed by the matching `record`, so it cannot accumulate.
#[cfg(feature = "advanced-recovery")]
#[derive(Default)]
struct InFlight {
    /// Issued, not yet terminal — the set a teardown must cancel.
    live: HashSet<wz_session_core::wire_id::RequestId>,
    /// Terminal before `record` saw them (the synchronous-loopback ordering).
    finished_early: HashSet<wz_session_core::wire_id::RequestId>,
}

#[cfg(feature = "advanced-recovery")]
impl Default for PendingGets {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "advanced-recovery")]
impl PendingGets {
    /// A table that holds no GET and accepts them.
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Some(InFlight::default())),
        }
    }

    /// Lock. A panic in a reply callback lets the lock go as it was left, which is a whole value:
    /// two sets of request ids with no cross-field invariant a panic can leave half applied.
    fn lock(&self) -> CalledGuard<'_, Option<InFlight>> {
        self.inner.lock_called()
    }

    /// Record a GET that has just been issued. `false` means the subscriber was
    /// torn down while this GET was going out, and the caller must undo the
    /// registration it just made rather than leave a live pending query behind.
    pub fn record(&self, rid: wz_session_core::wire_id::RequestId) -> bool {
        match self.lock().as_mut() {
            Some(in_flight) => {
                // Already terminal (the loopback answered inside `query`): there
                // is nothing left to cancel, so consume the marker instead of
                // adding a rid that would never be removed.
                if !in_flight.finished_early.remove(&rid) {
                    in_flight.live.insert(rid);
                }
                true
            }
            None => false,
        }
    }

    /// A GET reached its terminal Final: forget it.
    pub fn finish(&self, rid: wz_session_core::wire_id::RequestId) {
        if let Some(in_flight) = self.lock().as_mut() {
            if !in_flight.live.remove(&rid) {
                in_flight.finished_early.insert(rid);
            }
        }
    }

    /// Take every still-outstanding rid and refuse all future ones. Idempotent:
    /// a second call answers with an empty list.
    pub fn cancel(&self) -> Vec<wz_session_core::wire_id::RequestId> {
        match self.lock().take() {
            Some(in_flight) => in_flight.live.into_iter().collect(),
            None => Vec::new(),
        }
    }
}

/// R2552 — WHICH SHAPE of `@adv` publisher a token key expression names.
///
/// The `<eid|uhlc>` chunk is a discriminator, not a number: wz's own publisher
/// writes `eid.to_string()` for `Sequencing::SequenceNumber` and the literal
/// `uhlc` for `Sequencing::Timestamp | Sequencing::None`
/// (`crates/wz-ext-pubsub/src/advanced_publisher.rs` @ `let discriminator = match options.sequencing {`),
/// and upstream splits on exactly that — `zenoh-ext/src/advanced_subscriber.rs` @ `if parsed.eid() == KE_UHLC {`.
///
/// THIS TYPE EXISTS BECAUSE ITS ABSENCE MADE THE TIMESTAMPED SHAPE
/// UNEXPRESSIBLE. [`parse_heartbeat_source`] returned `Option<(Vec<u8>, u32)>`,
/// so the only way to report a `uhlc` token was `None` — indistinguishable from
/// a malformed key expression. Two of wz's own three sequencing modes emit that
/// token, so a wz timestamped or unsequenced advanced publisher announced
/// itself and wz's own advanced subscriber discarded the announcement. The
/// handling of that shape is a later part; being able to NAME it is this one,
/// and each caller now says which shapes it serves rather than being handed a
/// pair it cannot question.
///
/// R2555 — AND IT WAS STILL ONE ARM SHORT, which the paragraph above predicts
/// without noticing: upstream branches THREE ways here and this type offered
/// TWO, so "an `@adv/pub` token whose zid I cannot read" had no spelling but
/// `None` — the very sentence above, one case later. Upstream's third arm,
/// `zenoh-ext/src/advanced_subscriber.rs` @ `} else if s.kind() == SampleKind::Put {`,
/// still queries such a publisher's cache; it simply accounts for it globally,
/// because with no identity there is no per-source slot to open.
///
/// THE RULE THIS LEAVES BEHIND, since the defect has now recurred three times
/// in as many rounds (a parser tuple that hid `uhlc`, a reply tuple that hid
/// the timestamped shape, and this): when wz mirrors an upstream dispatch, the
/// wz type needs ONE VARIANT PER UPSTREAM ARM, and the check is to count the
/// arms at the upstream branch rather than to enumerate the cases wz happened
/// to notice.
#[cfg(feature = "advanced-recovery")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdvPublisherSource {
    /// `<eid>` — sequence-number sequencing, the only shape carrying the
    /// per-source sequence numbers the recovery and heartbeat paths key on.
    Sequenced {
        /// The publisher's zid, decoded from the hex chunk and held in place.
        zid: TimestampZid,
        /// The publisher's entity id.
        eid: u32,
    },
    /// `uhlc` — timestamp / none sequencing, ordered by the timestamp's own id
    /// rather than by a sequence number.
    Timestamped {
        /// The publisher's zid, decoded from the hex chunk and held in place.
        zid: TimestampZid,
    },
    /// R2555 — an `@adv/pub` token whose ZID CHUNK does not decode, so no
    /// per-source state can be keyed for it. Upstream's third arm, and it is
    /// NOT a rejection: the publisher's cache is still queried, accounted
    /// globally instead of per source.
    ///
    /// Distinct from `None` on purpose, and that distinction is the whole
    /// point of the variant. `None` means "this key expression is not an
    /// `@adv/pub` token at all", which is unreachable in practice (the
    /// liveliness subscriber is declared on `<base>/@adv/pub/**`, so nothing
    /// else can arrive) and would have nothing to query if it were. Folding
    /// the two together is what hid this case: one of them is a non-event and
    /// the other is a publisher wz can still recover history from.
    Unidentified,
}

/// The last sequence number a heartbeat beacon carries: the four bytes `z_serialize::<u32>` writes
/// (least significant first), as the publisher writes them in place (`heartbeat_payload`), so
/// reading one needs no deserializer. `None` for a payload of any other length, which
/// `z_deserialize::<u32>` refuses too: too short, or with bytes past the number.
#[cfg(feature = "advanced-recovery")]
pub fn heartbeat_number(payload: &[u8]) -> Option<u32> {
    <[u8; 4]>::try_from(payload).ok().map(u32::from_le_bytes)
}

/// The zid a token's hex chunk spells, as [`zenoh_hex_to_zid`](wz_session_core::zid_hex::zenoh_hex_to_zid)
/// reads it (trailing zero bytes trimmed), held in place rather than copied to the heap: a callback
/// that reads a token or a beacon's key takes no memory for it.
#[cfg(feature = "advanced-recovery")]
fn token_zid(hex: &str) -> Option<TimestampZid> {
    let id = wz_session_core::credential_identity::zid_from_key_text(hex)?;
    TimestampZid::new(wz_session_core::zid_hex::canonical_zid(&id))
}

/// The source an `@adv` publisher token's or a heartbeat's key names, read as `contract`'s
/// subscriber reads it (`parse_zenoh_adv_key`, `parse_pico_adv_key`): `None` for a key it
/// drops. The late publisher's and the heartbeat's arms both read through this one reader.
#[cfg(feature = "advanced-recovery")]
pub fn parse_heartbeat_source(
    contract: crate::advanced_contract::AdvancedContract,
    keyexpr: &str,
) -> Option<AdvPublisherSource> {
    match contract.linked() {
        crate::advanced_contract::AdvancedContract::Zenoh => parse_zenoh_adv_key(keyexpr),
        crate::advanced_contract::AdvancedContract::ZenohPico => parse_pico_adv_key(keyexpr),
    }
}

/// zenoh-pico's reading of an `@adv` key
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `static bool _ze_advanced_subscriber_parse_liveliness_keyexpr(const z_loaned_keyexpr_t *ke, _z_entity_global_id_t *id) {`):
/// its last five chunks, from the back. The last is the metadata, one chunk, read past; then the
/// id, `uhlc` or a number `strtoul` reads whole that is not 0; then the zid, exactly zenoh-pico's
/// 32 digits ([`zid_from_wide_text`](wz_session_core::zid_hex::zid_from_wide_text)) and not
/// all zero (`_z_id_check`); then the kind, not read; then `@adv`. Any other key is dropped:
/// zenoh-pico has no arm for a zid it cannot read.
#[cfg(feature = "advanced-recovery")]
// Out of line: a contract's arm is a body of its own, which an image of the other contract alone
// does not link (`AdvancedContract::linked`) and the cost gate reads by name.
#[inline(never)]
fn parse_pico_adv_key(keyexpr: &str) -> Option<AdvPublisherSource> {
    let mut rest = keyexpr;
    let _meta = last_chunk(&mut rest);
    let discriminator = last_chunk(&mut rest);
    let zid = last_chunk(&mut rest);
    let _kind = last_chunk(&mut rest);
    if last_chunk(&mut rest) != crate::advanced_ke::KE_ADV_PREFIX {
        return None;
    }
    let zid = TimestampZid::of_padded(wz_session_core::zid_hex::zid_from_wide_text(zid)?);
    if zid.is_empty() {
        return None;
    }
    if discriminator == crate::advanced_ke::KE_ADV_UHLC {
        return Some(AdvPublisherSource::Timestamped { zid });
    }
    let eid = c_strtoul_u32(discriminator).filter(|eid| *eid != 0)?;
    Some(AdvPublisherSource::Sequenced { zid, eid })
}

/// The last chunk of `rest`, taken off it with the separator before it: the whole of a key of one
/// chunk, and the empty text, which no chunk is, where none is left.
#[cfg(feature = "advanced-recovery")]
// Out of line: the reader takes each of its five chunks through this one body.
#[inline(never)]
fn last_chunk<'k>(rest: &mut &'k str) -> &'k str {
    // Cut by bytes from the end: a char's reverse split links its searcher and `memrchr` for this
    // key alone.
    const CHUNK_SEPARATOR: wz_session_core::ascii_split::AsciiSep<1> =
        wz_session_core::ascii_split::AsciiSep::of_char('/');
    let text: &'k str = rest;
    let (before, chunk) =
        wz_session_core::ascii_split::rsplit_once(text, CHUNK_SEPARATOR).unwrap_or(("", text));
    *rest = before;
    chunk
}

/// What C's `strtoul` in base 10 reads of `text` when it must read all of it, as zenoh-pico reads
/// an `@adv` key's id (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `unsigned long val = strtoul(buf, &endptr, 10);`): at most ten characters, white space, a sign,
/// at least one digit and nothing after; a number past `unsigned long` is its greatest, and a
/// negative one is negated in `unsigned long`, so the target's width of it decides what a sign
/// reads as. `None` for any other text or a value past a `u32`.
#[cfg(feature = "advanced-recovery")]
fn c_strtoul_u32(text: &str) -> Option<u32> {
    if text.is_empty() || text.len() >= 11 {
        return None;
    }
    let bytes = text.as_bytes();
    let mut at = bytes
        .iter()
        .take_while(|b| matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r'))
        .count();
    let negative = match bytes.get(at) {
        Some(b'-') => {
            at += 1;
            true
        }
        Some(b'+') => {
            at += 1;
            false
        }
        _ => false,
    };
    let digits = bytes.get(at..)?;
    if digits.is_empty() {
        return None;
    }
    // At most ten digits, so the magnitude fits a `u64` whatever `unsigned long` is; its greatest
    // is read off its width, which is the target's.
    let greatest = u64::MAX >> (64 - 8 * core::mem::size_of::<core::ffi::c_ulong>());
    let mut magnitude = 0u64;
    for digit in digits {
        if !digit.is_ascii_digit() {
            return None;
        }
        magnitude = magnitude * 10 + u64::from(digit - b'0');
    }
    let value = if magnitude > greatest {
        greatest
    } else if negative {
        magnitude.wrapping_neg() & greatest
    } else {
        magnitude
    };
    u32::try_from(value).ok()
}

/// R311y84 — zenoh's reading of an `@adv` publisher token keyexpr
/// `<base>/@adv/pub/<zid_hex>/<eid|uhlc>/_` back into its source shape, the wz
/// analogue of zenoh's `ke_liveliness::parse`. Returns `None` only on a
/// MALFORMED key expression (bad `@adv/pub` layout, un-decodable zid hex, or a
/// discriminator that is neither `uhlc` nor a `u32`). The trailing `_` meta
/// chunk and any further chunks are ignored.
///
/// R2552 — the `uhlc` discriminator is now a VALUE rather than a parse failure.
/// It was folded into `None` before, which conflated "this publisher orders by
/// timestamp" with "this key expression is broken"; the two want opposite
/// responses from a caller.
#[cfg(feature = "advanced-recovery")]
// Out of line: a contract's arm is a body of its own, which an image of the other contract alone
// does not link (`AdvancedContract::linked`) and the cost gate reads by name.
#[inline(never)]
fn parse_zenoh_adv_key(keyexpr: &str) -> Option<AdvPublisherSource> {
    // The chunks are walked, not collected: the four after the first `@adv` are all it reads.
    const CHUNK_SEPARATOR: wz_session_core::ascii_split::AsciiSep<1> =
        wz_session_core::ascii_split::AsciiSep::of_char('/');
    let mut chunks = wz_session_core::ascii_split::split(keyexpr, CHUNK_SEPARATOR);
    chunks.find(|chunk| *chunk == crate::advanced_ke::KE_ADV_PREFIX)?;
    if chunks.next() != Some(crate::advanced_ke::KE_ADV_PUB) {
        return None;
    }
    // R2555 — a zid chunk that does not decode is the UNIDENTIFIED shape, not a
    // refusal. Upstream reaches its third arm by exactly this test failing
    // (`ZenohId::from_str`), and still queries the publisher's cache.
    let Some(zid) = token_zid(chunks.next()?) else {
        return Some(AdvPublisherSource::Unidentified);
    };
    let discriminator = chunks.next()?;
    if discriminator == crate::advanced_ke::KE_ADV_UHLC {
        return Some(AdvPublisherSource::Timestamped { zid });
    }
    let eid = discriminator.parse::<u32>().ok()?;
    Some(AdvPublisherSource::Sequenced { zid, eid })
}

#[cfg(test)]
mod tests;

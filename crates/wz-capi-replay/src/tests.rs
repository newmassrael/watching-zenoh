// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Round 2441 (open-debt item 693) — the door, driven the way C drives it.
//!
//! Every test here calls through the `extern "C"` functions with raw pointers,
//! not through `wz_replay`. A test that reached past the ABI would be checking
//! the library this crate wraps rather than the wrapping, and the wrapping is
//! the whole of what this crate adds.

use super::*;

/// Pace `times` and hand back the records plus the total and the code.
fn pace(
    timing: c_int,
    gap: u64,
    speed: f64,
    max_gap: u64,
    max_total: u64,
    times: Option<&[u64]>,
) -> (c_int, Vec<WzReplayEmission>, u64) {
    let count = times.map_or(0, <[u64]>::len);
    let mut out = vec![
        WzReplayEmission {
            delay_millis: u64::MAX,
            source: -1,
            reserved: -1,
        };
        count
    ];
    let mut total = u64::MAX;
    let code = unsafe {
        wz_replay_plan_delays(
            timing,
            gap,
            speed,
            max_gap,
            max_total,
            times.map_or(core::ptr::null(), <[u64]>::as_ptr),
            count,
            out.as_mut_ptr(),
            out.len(),
            &mut total,
        )
    };
    (code, out, total)
}

/// Mutate through the door, sizing first and reading second the way the header
/// tells a caller to.
fn mutate(kind: c_int, operand: u64, seed: u64, payload: &[u8]) -> (c_int, Vec<u8>, bool) {
    let mut needed = usize::MAX;
    let mut changed = -1;
    let sizing = unsafe {
        wz_replay_mutate(
            kind,
            operand,
            seed,
            payload.as_ptr(),
            payload.len(),
            core::ptr::null_mut(),
            0,
            &mut needed,
            &mut changed,
        )
    };
    if sizing != WZ_REPLAY_ERR_BUFFER_TOO_SMALL {
        return (sizing, Vec::new(), changed == 1);
    }
    let mut buf = vec![0u8; needed];
    let code = unsafe {
        wz_replay_mutate(
            kind,
            operand,
            seed,
            payload.as_ptr(),
            payload.len(),
            buf.as_mut_ptr(),
            buf.len(),
            &mut needed,
            &mut changed,
        )
    };
    buf.truncate(needed);
    (code, buf, changed == 1)
}

/// THE SENTINEL A CONSUMER FEEDS IN IS THE ONE THE READ HALF HANDS OUT.
///
/// The consumer report asked for "the sentinel `wz_dissect_record` already
/// uses", so that "no reading" is one number across the two libraries. Two
/// libraries agreeing on a number is exactly the kind of fact that stops being
/// true quietly, so it is measured against the other crate rather than asserted
/// in a comment beside a literal. It is the SENTINEL that agrees and nothing
/// else: the units of a real reading differ, see
/// `a_dissect_records_clock_converts_to_the_plans_unit`.
///
/// `wz-capi-dissect` is a DEV-dependency and must stay one: this library does
/// not link the read half, and a real dependency would make a consumer that
/// only paces a plan carry a dissector.
#[test]
fn the_no_timestamp_sentinel_is_the_dissect_one() {
    assert_eq!(
        WZ_REPLAY_NO_TIMESTAMP,
        wz_capi_dissect::WZ_DISSECT_NO_TIMESTAMP,
        "a record that carries no reading must come out of the conversion as \
         the plan's `no reading`; the two sentinels must be one number"
    );
}

/// `ts_ns` of each record a live dissection hands out for these pushes, in the
/// order it hands them out. One flow, one keepalive per push, so a push is a
/// record.
fn dissect_record_clocks(pushes: &[u64]) -> Vec<u64> {
    // Ethernet, IPv4, UDP 7447 -> 7447, a one-byte KeepAlive. The header checksums
    // are left at zero: the reader counts a bad one and decodes the message
    // anyway, and what is measured here is the clock.
    let keepalive = [0x04u8];
    let mut udp = Vec::new();
    udp.extend_from_slice(&7447u16.to_be_bytes());
    udp.extend_from_slice(&7447u16.to_be_bytes());
    udp.extend_from_slice(&((8 + keepalive.len()) as u16).to_be_bytes());
    udp.extend_from_slice(&0u16.to_be_bytes());
    udp.extend_from_slice(&keepalive);
    let mut ip = vec![0x45u8, 0];
    ip.extend_from_slice(&((20 + udp.len()) as u16).to_be_bytes());
    ip.extend_from_slice(&[0, 0, 0, 0, 64, 17, 0, 0, 10, 0, 0, 1, 10, 0, 0, 2]);
    ip.extend_from_slice(&udp);
    let mut frame = vec![0u8; 12];
    frame.extend_from_slice(&[0x08, 0x00]);
    frame.extend_from_slice(&ip);
    while frame.len() < 60 {
        frame.push(0);
    }

    let mut handle: *mut wz_capi_dissect::live::LiveDissection = core::ptr::null_mut();
    let options = wz_capi_dissect::WzDissectLiveOptions {
        limits: wz_capi_dissect::WZ_DISSECT_LIMITS_NONE,
        ..wz_capi_dissect::WzDissectLiveOptions::ZERO
    };
    assert_eq!(
        unsafe { wz_capi_dissect::wz_dissect_live_open(&options, &mut handle) },
        wz_capi_dissect::WZ_DISSECT_OK
    );
    for ts_ns in pushes {
        assert_eq!(
            unsafe {
                wz_capi_dissect::wz_dissect_live_push(
                    handle,
                    1, // LINKTYPE_ETHERNET
                    *ts_ns,
                    frame.as_ptr(),
                    frame.len(),
                )
            },
            wz_capi_dissect::WZ_DISSECT_OK
        );
    }
    // SAFETY: an all-zero record is a valid bit pattern for every field.
    let mut records =
        vec![unsafe { core::mem::zeroed::<wz_capi_dissect::WzDissectRecord>() }; pushes.len() + 4];
    // The drain strides its rows by the first one's size.
    records[0].struct_size = core::mem::size_of::<wz_capi_dissect::WzDissectRecord>();
    let mut written = 0usize;
    assert_eq!(
        unsafe {
            wz_capi_dissect::wz_dissect_live_drain(
                handle,
                records.as_mut_ptr(),
                records.len(),
                &mut written,
            )
        },
        wz_capi_dissect::WZ_DISSECT_OK
    );
    unsafe { wz_capi_dissect::wz_dissect_live_close(handle) };
    assert_eq!(written, pushes.len(), "one record per push");
    records[..written].iter().map(|r| r.ts_ns).collect()
}

/// The conversion the header states, written once so the tests use one spelling.
fn plan_millis(ts_ns: u64) -> u64 {
    if ts_ns == wz_capi_dissect::WZ_DISSECT_NO_TIMESTAMP {
        WZ_REPLAY_NO_TIMESTAMP
    } else {
        ts_ns / 1_000_000
    }
}

/// A DISSECT RECORD'S CLOCK IS NANOSECONDS AND THE PLAN'S IS MILLISECONDS, and
/// the conversion the header states is the one that paces the capture.
///
/// The consumer asked whether `wz_dissect_record.ts_ns` "can be fed straight
/// in", and it cannot: only the sentinel is shared. This drives the whole road --
/// real nanosecond pushes through the read half, the record's own `ts_ns` back
/// out, the header's division, the plan -- and asserts the intervals the pushes
/// were spaced by (1500 ms and 250 ms, with sub-millisecond tails the header's
/// division drops) come out as the delays. The first push carries no clock, so its
/// record reports the sentinel and the next sample has no anchor to measure
/// from.
#[test]
fn a_dissect_records_clock_converts_to_the_plans_unit() {
    let t0: u64 = 1_700_000_000_123_456_789;
    let t1 = t0 + 1_500_400_000;
    let t2 = t1 + 250_000_000;
    let clocks = dissect_record_clocks(&[wz_capi_dissect::WZ_DISSECT_NO_TIMESTAMP, t0, t1, t2]);
    assert_eq!(clocks[0], wz_capi_dissect::WZ_DISSECT_NO_TIMESTAMP);
    assert_eq!(
        clocks[1..],
        [t0, t1, t2],
        "a record's clock is the nanosecond instant of the packet that carried \
         it, so the header's division is the only narrowing on the road"
    );

    let millis: Vec<u64> = clocks.iter().map(|c| plan_millis(*c)).collect();
    assert_eq!(
        millis,
        [
            WZ_REPLAY_NO_TIMESTAMP,
            1_700_000_000_123,
            1_700_000_001_623,
            1_700_000_001_873
        ]
    );
    let (code, out, _) = pace(
        WZ_REPLAY_TIMING_CAPTURE,
        100,
        1.0,
        WZ_REPLAY_NO_CEILING,
        WZ_REPLAY_NO_CEILING,
        Some(millis.as_slice()),
    );
    assert_eq!(code, WZ_REPLAY_OK);
    assert_eq!(out[1].source, WZ_REPLAY_SOURCE_UNMEASURABLE);
    assert_eq!(
        (out[2].delay_millis, out[2].source),
        (1_500, WZ_REPLAY_SOURCE_MEASURED)
    );
    assert_eq!(
        (out[3].delay_millis, out[3].source),
        (250, WZ_REPLAY_SOURCE_MEASURED)
    );
}

/// THE TWO SLIPS THE HEADER NAMES ARE NOT REFUSED, which is why it names them.
///
/// A record's `ts_ns` passed as milliseconds is a legal, enormous reading: the
/// plan answers with a delay a million times too long and `WZ_REPLAY_OK`. The
/// sentinel divided like any other value is an instant in the year 2554, which a
/// plan measures against and calls MEASURED. Both come back as success, so
/// nothing but the header stands between a consumer and either.
#[test]
fn the_two_unit_slips_are_accepted_silently() {
    let t0: u64 = 1_700_000_000_123_456_789;
    let clocks = dissect_record_clocks(&[t0, t0 + 1_500_400_000]);

    let (code, out, _) = pace(
        WZ_REPLAY_TIMING_CAPTURE,
        100,
        1.0,
        WZ_REPLAY_NO_CEILING,
        WZ_REPLAY_NO_CEILING,
        Some(clocks.as_slice()),
    );
    assert_eq!(
        code, WZ_REPLAY_OK,
        "nanoseconds read as milliseconds is not refused"
    );
    assert_eq!(
        out[1].delay_millis, 1_500_400_000,
        "1500.4 ms, kept to the nanosecond by the record, read as 1500400000 ms"
    );

    let divided_sentinel = WZ_REPLAY_NO_TIMESTAMP / 1_000_000;
    assert_ne!(divided_sentinel, WZ_REPLAY_NO_TIMESTAMP);
    let (code, out, _) = pace(
        WZ_REPLAY_TIMING_CAPTURE,
        100,
        1.0,
        WZ_REPLAY_NO_CEILING,
        WZ_REPLAY_NO_CEILING,
        Some(&[divided_sentinel, 1_700_000_000_123]),
    );
    assert_eq!(code, WZ_REPLAY_OK);
    assert_eq!(
        out[1].source, WZ_REPLAY_SOURCE_MEASURED,
        "a divided sentinel is read as a real instant, so the sample after it \
         is measured against the year 2554 and not reported unmeasurable"
    );
}

/// The first emission waits for nothing, on either clock.
#[test]
fn the_first_emission_has_no_delay() {
    for timing in [WZ_REPLAY_TIMING_DECLARED, WZ_REPLAY_TIMING_CAPTURE] {
        let (code, out, total) = pace(
            timing,
            100,
            1.0,
            WZ_REPLAY_NO_CEILING,
            WZ_REPLAY_NO_CEILING,
            Some(&[1_000]),
        );
        assert_eq!(code, WZ_REPLAY_OK);
        assert_eq!(out[0].delay_millis, 0);
        assert_eq!(out[0].source, WZ_REPLAY_SOURCE_DECLARED);
        assert_eq!(total, 0);
    }
}

/// A DECLARED plan spaces by the gap, scaled by the speed, whatever the capture
/// says.
#[test]
fn declared_timing_ignores_the_capture_clock() {
    let (code, out, total) = pace(
        WZ_REPLAY_TIMING_DECLARED,
        100,
        2.0,
        WZ_REPLAY_NO_CEILING,
        WZ_REPLAY_NO_CEILING,
        // Capture times an hour apart, which a declared plan must not read.
        Some(&[0, 3_600_000, 7_200_000]),
    );
    assert_eq!(code, WZ_REPLAY_OK);
    assert_eq!(out[1].delay_millis, 50);
    assert_eq!(out[2].delay_millis, 50);
    assert!(out.iter().all(|e| e.source == WZ_REPLAY_SOURCE_DECLARED));
    assert_eq!(total, 100);
}

/// THE THREE SOURCES ARE TOLD APART, which is the distinction the consumer said
/// they would most likely have got wrong.
///
/// The same 100 ms delay must carry a different word depending on whether the
/// reader asked for capture timing and was not answered, or never asked. That
/// is verbatim what the downstream test pins, so it is what this door has to
/// answer.
#[test]
fn the_same_delay_carries_a_different_source() {
    let never_asked = pace(
        WZ_REPLAY_TIMING_DECLARED,
        100,
        1.0,
        WZ_REPLAY_NO_CEILING,
        WZ_REPLAY_NO_CEILING,
        Some(&[0, 500]),
    );
    let asked_unanswered = pace(
        WZ_REPLAY_TIMING_CAPTURE,
        100,
        1.0,
        WZ_REPLAY_NO_CEILING,
        WZ_REPLAY_NO_CEILING,
        Some(&[WZ_REPLAY_NO_TIMESTAMP, WZ_REPLAY_NO_TIMESTAMP]),
    );
    assert_eq!(never_asked.1[1].delay_millis, 100);
    assert_eq!(asked_unanswered.1[1].delay_millis, 100);
    assert_eq!(never_asked.1[1].source, WZ_REPLAY_SOURCE_DECLARED);
    assert_eq!(
        asked_unanswered.1[1].source, WZ_REPLAY_SOURCE_UNMEASURABLE,
        "a fallback that reads like a choice hides that a measurement was \
         wanted and missing"
    );
}

/// A MEASURED gap comes from the capture and is scaled like any other.
#[test]
fn capture_timing_measures_and_scales() {
    let (code, out, total) = pace(
        WZ_REPLAY_TIMING_CAPTURE,
        100,
        2.0,
        WZ_REPLAY_NO_CEILING,
        WZ_REPLAY_NO_CEILING,
        Some(&[1_000, 1_400, 2_400]),
    );
    assert_eq!(code, WZ_REPLAY_OK);
    assert_eq!(out[1].delay_millis, 200);
    assert_eq!(out[1].source, WZ_REPLAY_SOURCE_MEASURED);
    assert_eq!(out[2].delay_millis, 500);
    assert_eq!(out[2].source, WZ_REPLAY_SOURCE_MEASURED);
    assert_eq!(total, 700);
}

/// A SAMPLE WITH NO TIME DOES NOT RESET THE ANCHOR.
///
/// This is the half of the walk a second implementation gets wrong, and it is
/// why `Pacing` is a type upstream rather than four lines in `plan`. With the
/// anchor sticking, the pair either side of the hole measures ACROSS it; a walk
/// that reset would report `Unmeasurable` twice and replace a real interval
/// with a declared gap.
#[test]
fn a_missing_capture_time_does_not_reset_the_anchor() {
    let (code, out, _) = pace(
        WZ_REPLAY_TIMING_CAPTURE,
        7,
        1.0,
        WZ_REPLAY_NO_CEILING,
        WZ_REPLAY_NO_CEILING,
        Some(&[1_000, WZ_REPLAY_NO_TIMESTAMP, 1_900]),
    );
    assert_eq!(code, WZ_REPLAY_OK);
    assert_eq!(out[1].delay_millis, 7);
    assert_eq!(out[1].source, WZ_REPLAY_SOURCE_UNMEASURABLE);
    assert_eq!(
        out[2].delay_millis, 900,
        "the anchor is the last RESOLVABLE time, so this pair measures 1900-1000"
    );
    assert_eq!(out[2].source, WZ_REPLAY_SOURCE_MEASURED);
}

/// A clock that steps BACKWARDS yields zero, not a wrapped enormity.
#[test]
fn a_backwards_clock_saturates_to_zero() {
    let (_, out, _) = pace(
        WZ_REPLAY_TIMING_CAPTURE,
        50,
        1.0,
        WZ_REPLAY_NO_CEILING,
        WZ_REPLAY_NO_CEILING,
        Some(&[5_000, 1_000]),
    );
    assert_eq!(out[1].delay_millis, 0);
    assert_eq!(out[1].source, WZ_REPLAY_SOURCE_MEASURED);
}

/// The per-gap ceiling caps ONE delay, so an hour of silence cannot make a
/// replay look like a hang.
#[test]
fn the_gap_ceiling_caps_one_delay() {
    let (code, out, total) = pace(
        WZ_REPLAY_TIMING_CAPTURE,
        100,
        1.0,
        2_000,
        WZ_REPLAY_NO_CEILING,
        Some(&[0, 3_600_000]),
    );
    assert_eq!(code, WZ_REPLAY_OK);
    assert_eq!(out[1].delay_millis, 2_000);
    assert_eq!(total, 2_000);
}

/// THE WHOLE-PLAN CEILING REFUSES, AND STILL SHOWS THE PLAN.
///
/// `Plan::within`'s own doc is the reason: the refusal is asked of the plan
/// rather than enforced while building it precisely so an operator who hits it
/// can SEE what was too long. A door answering with an error and an untouched
/// buffer would leave them a number and no listing.
#[test]
fn a_plan_over_its_total_is_refused_with_the_plan_still_written() {
    let (code, out, total) = pace(
        WZ_REPLAY_TIMING_DECLARED,
        1_000,
        1.0,
        WZ_REPLAY_NO_CEILING,
        2_500,
        Some(&[0, 0, 0, 0]),
    );
    assert_eq!(code, WZ_REPLAY_ERR_PLAN_TOO_LONG);
    assert_eq!(total, 3_000);
    assert_eq!(out[3].delay_millis, 1_000);
    assert!(
        out.iter().all(|e| e.delay_millis != u64::MAX),
        "every record was written, not just the ones before the ceiling bit"
    );
}

/// A plan exactly AT its ceiling is played, not refused.
#[test]
fn a_plan_at_its_ceiling_is_not_refused() {
    let (code, _, total) = pace(
        WZ_REPLAY_TIMING_DECLARED,
        1_000,
        1.0,
        WZ_REPLAY_NO_CEILING,
        2_000,
        Some(&[0, 0, 0]),
    );
    assert_eq!(code, WZ_REPLAY_OK);
    assert_eq!(total, 2_000);
}

/// A caller may ask for the verdict alone, before it allocates.
#[test]
fn a_null_buffer_still_answers_the_total_and_the_verdict() {
    let times = [0u64, 0, 0];
    let mut total = u64::MAX;
    let code = unsafe {
        wz_replay_plan_delays(
            WZ_REPLAY_TIMING_DECLARED,
            1_000,
            1.0,
            WZ_REPLAY_NO_CEILING,
            1_500,
            times.as_ptr(),
            times.len(),
            core::ptr::null_mut(),
            0,
            &mut total,
        )
    };
    assert_eq!(code, WZ_REPLAY_ERR_PLAN_TOO_LONG);
    assert_eq!(total, 2_000);
}

/// A null time array is "no sample has a reading", not an error.
#[test]
fn a_null_time_array_paces_as_unmeasurable() {
    let (code, out, _) = pace(
        WZ_REPLAY_TIMING_CAPTURE,
        30,
        1.0,
        WZ_REPLAY_NO_CEILING,
        WZ_REPLAY_NO_CEILING,
        None,
    );
    assert_eq!(code, WZ_REPLAY_OK);
    assert!(out.is_empty());

    let mut records = [WzReplayEmission {
        delay_millis: u64::MAX,
        source: -1,
        reserved: -1,
    }; 2];
    let mut total = 0;
    let code = unsafe {
        wz_replay_plan_delays(
            WZ_REPLAY_TIMING_CAPTURE,
            30,
            1.0,
            WZ_REPLAY_NO_CEILING,
            WZ_REPLAY_NO_CEILING,
            core::ptr::null(),
            2,
            records.as_mut_ptr(),
            2,
            &mut total,
        )
    };
    assert_eq!(code, WZ_REPLAY_OK);
    assert_eq!(records[1].source, WZ_REPLAY_SOURCE_UNMEASURABLE);
    assert_eq!(records[1].delay_millis, 30);
}

/// A buffer shorter than the count is a bug, not a request for a prefix.
#[test]
fn a_short_buffer_is_refused_rather_than_partly_filled() {
    let times = [0u64, 0, 0];
    let mut records = [WzReplayEmission {
        delay_millis: u64::MAX,
        source: -1,
        reserved: -1,
    }; 3];
    let code = unsafe {
        wz_replay_plan_delays(
            WZ_REPLAY_TIMING_DECLARED,
            10,
            1.0,
            WZ_REPLAY_NO_CEILING,
            WZ_REPLAY_NO_CEILING,
            times.as_ptr(),
            3,
            records.as_mut_ptr(),
            2,
            core::ptr::null_mut(),
        )
    };
    assert_eq!(code, WZ_REPLAY_ERR_INVALID_ARG);
    assert!(
        records.iter().all(|r| r.delay_millis == u64::MAX),
        "a refused call writes nothing"
    );
}

/// Both schedule refusals reach C as their own codes, and neither is the
/// generic invalid-argument one.
#[test]
fn the_two_schedule_refusals_have_their_own_codes() {
    assert_eq!(
        wz_replay_schedule_check(WZ_REPLAY_TIMING_DECLARED, 10, 0.0, u64::MAX, u64::MAX),
        WZ_REPLAY_ERR_SPEED_NOT_POSITIVE
    );
    assert_eq!(
        wz_replay_schedule_check(WZ_REPLAY_TIMING_DECLARED, 10, -1.0, u64::MAX, u64::MAX),
        WZ_REPLAY_ERR_SPEED_NOT_POSITIVE
    );
    assert_eq!(
        wz_replay_schedule_check(WZ_REPLAY_TIMING_DECLARED, 10, f64::NAN, u64::MAX, u64::MAX),
        WZ_REPLAY_ERR_SPEED_NOT_FINITE
    );
    assert_eq!(
        wz_replay_schedule_check(
            WZ_REPLAY_TIMING_DECLARED,
            10,
            f64::INFINITY,
            u64::MAX,
            u64::MAX
        ),
        WZ_REPLAY_ERR_SPEED_NOT_FINITE
    );
    assert_eq!(
        wz_replay_schedule_check(WZ_REPLAY_TIMING_DECLARED, 10, 1.0, u64::MAX, u64::MAX),
        WZ_REPLAY_OK
    );
}

/// A timing word this build does not name is REFUSED, not defaulted.
#[test]
fn an_unknown_timing_is_refused_rather_than_defaulted() {
    for bad in [-1, 2, 99] {
        assert_eq!(
            wz_replay_schedule_check(bad, 10, 1.0, u64::MAX, u64::MAX),
            WZ_REPLAY_ERR_UNKNOWN_TIMING,
            "a caller who asked for a pace this build cannot give must not \
             silently get the declared gaps"
        );
        let (code, _, _) = pace(bad, 10, 1.0, u64::MAX, u64::MAX, Some(&[0, 0]));
        assert_eq!(code, WZ_REPLAY_ERR_UNKNOWN_TIMING);
    }
}

/// A schedule refusal beats a buffer complaint: the plan was never playable.
#[test]
fn a_refused_schedule_is_answered_before_the_buffer_is_judged() {
    let times = [0u64, 0];
    let code = unsafe {
        wz_replay_plan_delays(
            WZ_REPLAY_TIMING_DECLARED,
            10,
            0.0,
            u64::MAX,
            u64::MAX,
            times.as_ptr(),
            2,
            core::ptr::null_mut(),
            0,
            core::ptr::null_mut(),
        )
    };
    assert_eq!(code, WZ_REPLAY_ERR_SPEED_NOT_POSITIVE);
}

/// Every mutation arm crosses, and each says whether it changed anything.
#[test]
fn every_mutation_arm_crosses_the_boundary() {
    let payload = [0x11u8, 0x22, 0x33, 0x44];

    let (code, out, changed) = mutate(WZ_REPLAY_MUTATION_NONE, 0, 0, &payload);
    assert_eq!(code, WZ_REPLAY_OK);
    assert_eq!(out, payload);
    assert!(!changed);

    let (code, out, changed) = mutate(WZ_REPLAY_MUTATION_FLIP_BIT, 0, 0, &payload);
    assert_eq!(code, WZ_REPLAY_OK);
    assert_eq!(out, [0x10, 0x22, 0x33, 0x44]);
    assert!(changed);

    let (code, out, changed) = mutate(WZ_REPLAY_MUTATION_TRUNCATE, 2, 0, &payload);
    assert_eq!(code, WZ_REPLAY_OK);
    assert_eq!(out, [0x11, 0x22]);
    assert!(changed);

    let (code, out, changed) = mutate(WZ_REPLAY_MUTATION_EXTEND, 3, 42, &payload);
    assert_eq!(code, WZ_REPLAY_OK);
    assert_eq!(out.len(), 7, "EXTEND is the one arm that grows the payload");
    assert_eq!(&out[..4], &payload);
    assert!(changed);

    let (code, out, changed) = mutate(WZ_REPLAY_MUTATION_SCRAMBLE, 0, 42, &payload);
    assert_eq!(code, WZ_REPLAY_OK);
    assert_eq!(out.len(), 4);
    assert_ne!(out, payload);
    assert!(changed);
}

/// THE SEED IS THE WHOLE POINT: the same command gives the same bytes.
#[test]
fn a_seeded_mutation_repeats_and_a_different_seed_does_not() {
    let payload = [0u8; 16];
    let a = mutate(WZ_REPLAY_MUTATION_SCRAMBLE, 0, 7, &payload);
    let b = mutate(WZ_REPLAY_MUTATION_SCRAMBLE, 0, 7, &payload);
    let c = mutate(WZ_REPLAY_MUTATION_SCRAMBLE, 0, 8, &payload);
    assert_eq!(
        a.1, b.1,
        "a fuzzing run that cannot be repeated is a bug \
                          report nobody can act on"
    );
    assert_ne!(a.1, c.1);
}

/// A mutation whose target is outside the payload says it changed NOTHING.
#[test]
fn a_mutation_that_missed_reports_that_it_missed() {
    let payload = [0xAAu8, 0xBB];
    for (kind, operand) in [
        (WZ_REPLAY_MUTATION_FLIP_BIT, 900u64),
        (WZ_REPLAY_MUTATION_TRUNCATE, 900),
        (WZ_REPLAY_MUTATION_EXTEND, 0),
    ] {
        let (code, out, changed) = mutate(kind, operand, 1, &payload);
        assert_eq!(code, WZ_REPLAY_OK);
        assert_eq!(out, payload);
        assert!(
            !changed,
            "a run that silently changed nothing looks exactly like one that \
             found nothing"
        );
    }
}

/// The sizing call reports the length and writes no bytes.
#[test]
fn the_sizing_call_reports_the_length_without_a_buffer() {
    let payload = [1u8, 2, 3];
    let mut needed = usize::MAX;
    let code = unsafe {
        wz_replay_mutate(
            WZ_REPLAY_MUTATION_EXTEND,
            5,
            1,
            payload.as_ptr(),
            payload.len(),
            core::ptr::null_mut(),
            0,
            &mut needed,
            core::ptr::null_mut(),
        )
    };
    assert_eq!(code, WZ_REPLAY_ERR_BUFFER_TOO_SMALL);
    assert_eq!(needed, 8);
}

/// An extension by a count no memory holds is sized and refused, not allocated:
/// the door used to build the payload on the heap before comparing it with the
/// buffer, and this call ended the process (the `replay` fuzz target found it).
#[test]
fn an_extension_no_memory_holds_is_refused_not_allocated() {
    let payload = [1u8, 2, 3];
    let mut buf = [0xEEu8; 16];
    let (mut needed, mut changed) = (0usize, -1);
    let code = unsafe {
        wz_replay_mutate(
            WZ_REPLAY_MUTATION_EXTEND,
            u64::MAX >> 8,
            1,
            payload.as_ptr(),
            payload.len(),
            buf.as_mut_ptr(),
            buf.len(),
            &mut needed,
            &mut changed,
        )
    };
    assert_eq!(code, WZ_REPLAY_ERR_BUFFER_TOO_SMALL);
    assert_eq!(needed, ((u64::MAX >> 8) as usize).saturating_add(3));
    assert_eq!(changed, 1, "an extension changes the payload");
    assert_eq!(buf, [0xEE; 16], "a refused call writes nothing");
}

/// A mutation in place, with `out` the payload's own buffer, writes the bytes a
/// separate buffer receives.
#[test]
fn a_mutation_in_place_writes_what_a_separate_buffer_gets() {
    for (kind, operand) in [
        (WZ_REPLAY_MUTATION_FLIP_BIT, 9),
        (WZ_REPLAY_MUTATION_TRUNCATE, 2),
        (WZ_REPLAY_MUTATION_EXTEND, 3),
        (WZ_REPLAY_MUTATION_SCRAMBLE, 0),
    ] {
        let (code, separate, changed) = mutate(kind, operand, 7, b"payload");
        assert_eq!(code, WZ_REPLAY_OK);
        let mut buf = [0u8; 16];
        buf[..7].copy_from_slice(b"payload");
        let (mut len, mut in_place_changed) = (0usize, -1);
        // One pointer for both: a second one made from `buf` would end the first.
        let cap = buf.len();
        let at = buf.as_mut_ptr();
        let code = unsafe {
            wz_replay_mutate(
                kind,
                operand,
                7,
                at.cast_const(),
                7,
                at,
                cap,
                &mut len,
                &mut in_place_changed,
            )
        };
        assert_eq!(code, WZ_REPLAY_OK, "{kind}");
        assert_eq!(&buf[..len], separate.as_slice(), "{kind}");
        assert_eq!(in_place_changed == 1, changed, "{kind}");
    }
}

/// A buffer one byte short is refused and left untouched.
#[test]
fn a_short_mutation_buffer_is_refused_and_writes_nothing() {
    let payload = [1u8, 2, 3, 4];
    let mut buf = [0xEEu8; 4];
    let mut needed = 0;
    let code = unsafe {
        wz_replay_mutate(
            WZ_REPLAY_MUTATION_NONE,
            0,
            0,
            payload.as_ptr(),
            payload.len(),
            buf.as_mut_ptr(),
            3,
            &mut needed,
            core::ptr::null_mut(),
        )
    };
    assert_eq!(code, WZ_REPLAY_ERR_BUFFER_TOO_SMALL);
    assert_eq!(needed, 4);
    assert_eq!(buf, [0xEE; 4], "a refused call writes nothing");
}

/// A mutation kind this build does not name is refused.
#[test]
fn an_unknown_mutation_is_refused_rather_than_treated_as_none() {
    let payload = [1u8];
    let mut needed = 0;
    for bad in [-1, 5, 77] {
        let code = unsafe {
            wz_replay_mutate(
                bad,
                0,
                0,
                payload.as_ptr(),
                payload.len(),
                core::ptr::null_mut(),
                0,
                &mut needed,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, WZ_REPLAY_ERR_UNKNOWN_MUTATION);
    }
}

/// An empty payload is a payload, not a null pointer.
#[test]
fn an_empty_payload_crosses() {
    let mut needed = usize::MAX;
    let mut changed = -1;
    let code = unsafe {
        wz_replay_mutate(
            WZ_REPLAY_MUTATION_SCRAMBLE,
            0,
            1,
            core::ptr::null(),
            0,
            core::ptr::null_mut(),
            0,
            &mut needed,
            &mut changed,
        )
    };
    assert_eq!(code, WZ_REPLAY_ERR_BUFFER_TOO_SMALL);
    assert_eq!(needed, 0);
    assert_eq!(changed, 0, "scrambling nothing changes nothing");
}

/// `out_len` is the one pointer with no null spelling: without it the caller
/// cannot learn the length, so the call has no answer to give.
#[test]
fn a_null_out_len_is_refused() {
    let payload = [1u8];
    let code = unsafe {
        wz_replay_mutate(
            WZ_REPLAY_MUTATION_NONE,
            0,
            0,
            payload.as_ptr(),
            1,
            core::ptr::null_mut(),
            0,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    };
    assert_eq!(code, WZ_REPLAY_ERR_INVALID_ARG);
}

/// A payload pointer that is null while the length is not is a caller bug.
#[test]
fn a_null_payload_with_a_length_is_refused() {
    let mut needed = 0;
    let code = unsafe {
        wz_replay_mutate(
            WZ_REPLAY_MUTATION_NONE,
            0,
            0,
            core::ptr::null(),
            4,
            core::ptr::null_mut(),
            0,
            &mut needed,
            core::ptr::null_mut(),
        )
    };
    assert_eq!(code, WZ_REPLAY_ERR_INVALID_ARG);
}

/// The layout door sizes first and reads second, and reports the real struct.
#[test]
fn the_emission_layout_is_reported_by_the_artifact() {
    let count = unsafe { wz_replay_emission_layout(core::ptr::null_mut(), 0) };
    assert_eq!(count, 5);
    let mut short = [0usize; 4];
    assert_eq!(
        unsafe { wz_replay_emission_layout(short.as_mut_ptr(), 4) },
        5
    );
    assert_eq!(short, [0; 4], "a cap below the count writes nothing");

    let mut layout = [0usize; 5];
    assert_eq!(
        unsafe { wz_replay_emission_layout(layout.as_mut_ptr(), 5) },
        5
    );
    assert_eq!(layout[0], core::mem::size_of::<WzReplayEmission>());
    assert_eq!(layout[1], core::mem::align_of::<WzReplayEmission>());
    assert_eq!(layout[2], 0, "delay_millis leads the record");
    assert!(layout[3] < layout[0] && layout[4] < layout[0]);
}

/// The revision a consumer receives is the one this crate declares.
#[test]
fn the_abi_version_is_the_declared_one() {
    assert_eq!(wz_replay_abi_version(), WZ_REPLAY_ABI_VERSION);
}

/// THE HEADER'S REVISION MACRO IS THE REVISION THE LIBRARY REPORTS.
///
/// What a consumer COMPILED against is the define and what it RUNS against is
/// the function, and the two are one number until a header is taken from a
/// different checkout than the library. `capi_replay_abi_pin.py` holds the same
/// equality against the built artifact; this holds it where a header edit is
/// made, before any artifact exists. The define is read off its `#define` line,
/// not found anywhere in the file, because the header discusses the macro in
/// prose and a prose mention with a number after it is not a definition.
#[test]
fn the_headers_revision_macro_is_the_one_the_library_reports() {
    let header = include_str!("../include/wz_replay.h");
    let defined: Vec<c_int> = header
        .lines()
        .filter_map(|line| line.strip_prefix("#define WZ_REPLAY_ABI_REVISION "))
        .map(|n| n.trim().parse().expect("the define is a plain integer"))
        .collect();
    assert_eq!(
        defined,
        [wz_replay_abi_version()],
        "the header must define WZ_REPLAY_ABI_REVISION exactly once, as the \
         number wz_replay_abi_version reports"
    );
}

/// EVERY VOCABULARY CONSTANT IS DISTINCT WITHIN ITS OWN FAMILY.
///
/// Cheap and load-bearing: two constants sharing a value is a mapping that
/// cannot be inverted, and it is a defect no other test here would see because
/// each one asserts the constant it expects rather than that the constants
/// differ.
#[test]
fn each_vocabulary_family_has_distinct_values() {
    let families: [&[c_int]; 4] = [
        &[WZ_REPLAY_TIMING_DECLARED, WZ_REPLAY_TIMING_CAPTURE],
        &[
            WZ_REPLAY_SOURCE_DECLARED,
            WZ_REPLAY_SOURCE_MEASURED,
            WZ_REPLAY_SOURCE_UNMEASURABLE,
        ],
        &[
            WZ_REPLAY_MUTATION_NONE,
            WZ_REPLAY_MUTATION_FLIP_BIT,
            WZ_REPLAY_MUTATION_TRUNCATE,
            WZ_REPLAY_MUTATION_EXTEND,
            WZ_REPLAY_MUTATION_SCRAMBLE,
        ],
        &[
            WZ_REPLAY_OK,
            WZ_REPLAY_ERR_INVALID_ARG,
            WZ_REPLAY_ERR_UNKNOWN_TIMING,
            WZ_REPLAY_ERR_UNKNOWN_MUTATION,
            WZ_REPLAY_ERR_SPEED_NOT_POSITIVE,
            WZ_REPLAY_ERR_SPEED_NOT_FINITE,
            WZ_REPLAY_ERR_PLAN_TOO_LONG,
            WZ_REPLAY_ERR_BUFFER_TOO_SMALL,
        ],
    ];
    for family in families {
        let mut seen = family.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), family.len(), "a family has a repeated value");
    }
}

/// THE DOOR AND THE CLI ANSWER THE SAME PACING FOR THE SAME INPUT.
///
/// This is the property the whole crate is for: the report was that a consumer
/// who cannot call this writes the judgement a second time, and two
/// implementations of one judgement drift. Driving `wz_replay::Pacing` beside
/// the ABI is what makes "no second opinion" a measured fact rather than an
/// architectural intention -- damage either side and this reds.
#[test]
fn the_door_answers_what_the_library_answers() {
    let times = [1_000u64, 1_150, 1_150, 9_999_000];
    let schedule = wz_replay::Schedule {
        timing: wz_replay::Timing::Capture,
        gap_millis: 40,
        speed: 1.5,
        max_gap_millis: Some(5_000),
        max_total_millis: None,
    };
    let mut walk = wz_replay::Pacing::new(schedule);
    let expected: Vec<(u64, c_int)> = times
        .iter()
        .map(|&t| {
            let (delay, source) = walk.next(Some(t));
            (delay, source_code(source))
        })
        .collect();

    let (code, out, _) = pace(
        WZ_REPLAY_TIMING_CAPTURE,
        40,
        1.5,
        5_000,
        WZ_REPLAY_NO_CEILING,
        Some(&times),
    );
    assert_eq!(code, WZ_REPLAY_OK);
    let through_abi: Vec<(u64, c_int)> = out.iter().map(|e| (e.delay_millis, e.source)).collect();
    assert_eq!(through_abi, expected);
}

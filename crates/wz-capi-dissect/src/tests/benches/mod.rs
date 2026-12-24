// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a live handle's calls cost and write as it grows: instruments that print, each asked for by
//! name (`--ignored`), and no verdict on a time.

use super::*;

/// (ABI 69) WHAT THE FLAG SAVES, on captures of many flows of which each step
/// gives two a row: the bytes of every document and the time of every call,
/// with no flag and with the flag, over the same steps. A measurement, not a
/// verdict: run with `--ignored --nocapture`, in release.
#[test]
#[ignore = "a measurement; run with --ignored --nocapture"]
fn what_leaving_out_the_unchanged_heads_saves() {
    for flows in [64u16, 512] {
        let packets = many_flows_packets(flows, 400);
        let (every, changed) = (
            open_live(WZ_DISSECT_LIMITS_NONE).expect("a handle opens"),
            open_live(WZ_DISSECT_LIMITS_NONE).expect("a handle opens"),
        );
        let mut cursor = 0u64;
        let mut steps = 0usize;
        let mut cost = [(0usize, std::time::Duration::ZERO); 2];
        for upto in (usize::from(flows)..=packets.len()).step_by(2) {
            let file = pcap_prefix(&packets, upto);
            for h in [every, changed] {
                assert_eq!(
                    unsafe { wz_dissect_live_follow(h, file.as_ptr(), file.len()) },
                    WZ_DISSECT_OK
                );
            }
            let started = std::time::Instant::now();
            let whole = live_row_facts(every, &file, cursor, 1 << 24);
            let whole_took = started.elapsed();
            let started = std::time::Instant::now();
            let left = live_row_facts_flagged(
                changed,
                &file,
                cursor,
                WZ_DISSECT_ROW_FACTS_CHANGED_HEADS,
                1 << 24,
            );
            let left_took = started.elapsed();
            // The first document, which has every head either way, is not
            // a step of the kind measured.
            if upto > usize::from(flows) {
                cost[0].0 += whole.len();
                cost[0].1 += whole_took;
                cost[1].0 += left.len();
                cost[1].1 += left_took;
                steps += 1;
            }
            cursor =
                through_of_json(&wz_capture::cbor_of_json::json_of_cbor(&whole).expect("one item"));
        }
        unsafe {
            wz_dissect_live_close(every);
            wz_dissect_live_close(changed);
        }
        let per = |(bytes, time): (usize, std::time::Duration)| {
            (bytes / steps, time.as_nanos() / steps as u128)
        };
        eprintln!(
            "flows {flows}, {steps} steps of 2 new rows: no flag {:?} B/ns per step, \
             flag {:?} B/ns per step",
            per(cost[0]),
            per(cost[1])
        );
    }
}

/// (ABI 70) WHERE A ROW'S BYTES GO, on a long TCP session that publishes
/// small samples under a declared key expression, stepped through the
/// flagged door with `WZ_DISSECT_ROW_FACTS_CHANGED_HEADS` many rows at a
/// time: per member path, bytes per row and share, and what each way of
/// writing less could take; then the same steps on a second handle with
/// `WZ_DISSECT_ROW_FACTS_NUMBERED_KEYS` as well, its bytes, its door time
/// and a plain decode of each form, over a few passes on new handles, the
/// two forms taking turns to be asked first. A measurement, not a verdict:
/// run with `--ignored --nocapture`, in release.
#[test]
#[ignore = "a measurement; run with --ignored --nocapture"]
fn where_a_row_facts_rows_bytes_go() {
    const PUSHES: usize = 20_000;
    const PER_STEP: usize = 2_000;
    let file = wz_capture::fixtures::declared_push_run_capture("demo/sensor/temp", PUSHES, 24);
    // Where each record of the classic little-endian pcap ends.
    let mut ends = Vec::new();
    let mut at = 24usize;
    while at < file.len() {
        let len = u32::from_le_bytes(file[at + 8..at + 12].try_into().expect("4 bytes"));
        at += 16 + len as usize;
        ends.push(at);
    }
    let packets = ends.len();
    const PASSES: usize = 5;
    let mut bytes = RowBytes::default();
    let mut example = None;
    let mut digest = 0u64;
    // Per pass and form: document bytes, door time, decode time.
    let mut passes = Vec::new();
    for pass in 0..PASSES {
        let handles = [
            open_live(WZ_DISSECT_LIMITS_NONE).expect("a handle opens"),
            open_live(WZ_DISSECT_LIMITS_NONE).expect("a handle opens"),
        ];
        let flags = [
            WZ_DISSECT_ROW_FACTS_CHANGED_HEADS,
            WZ_DISSECT_ROW_FACTS_CHANGED_HEADS | WZ_DISSECT_ROW_FACTS_NUMBERED_KEYS,
        ];
        let mut cost = [(0usize, std::time::Duration::ZERO, std::time::Duration::ZERO); 2];
        let mut cursor = 0u64;
        let mut upto = 4;
        let mut step = 0usize;
        while upto < packets {
            upto = (upto + PER_STEP).min(packets);
            let prefix = &file[..ends[upto - 1]];
            for h in handles {
                assert_eq!(
                    unsafe { wz_dissect_live_follow(h, prefix.as_ptr(), prefix.len()) },
                    WZ_DISSECT_OK
                );
            }
            let mut docs = [Vec::new(), Vec::new()];
            // Each form asked first on every other step, so neither is
            // always the one that finds the caches warm.
            for turn in 0..2 {
                let form = (turn + step) % 2;
                let started = std::time::Instant::now();
                let doc =
                    live_row_facts_flagged(handles[form], prefix, cursor, flags[form], 1 << 26);
                cost[form].1 += started.elapsed();
                let started = std::time::Instant::now();
                let (tree, end) = decode(&doc, 0);
                cost[form].2 += started.elapsed();
                assert_eq!(end, doc.len());
                digest ^= tree.digest();
                cost[form].0 += doc.len();
                docs[form] = doc;
            }
            assert_eq!(expand_numbered(&docs[1], false), docs[0], "lossless");
            let json = wz_capture::cbor_of_json::json_of_cbor(&docs[0]).expect("one item");
            if pass == 0 {
                bytes.document(&docs[0]);
                if example.is_none() {
                    example = json
                        .find("\"messages\":[{")
                        .map(|at| json[at..(at + 3000).min(json.len())].to_string());
                }
            }
            cursor = through_of_json(&json);
            step += 1;
        }
        for h in handles {
            unsafe { wz_dissect_live_close(h) };
        }
        passes.push(cost);
    }
    let rows = bytes.rows as f64;
    let us = |d: std::time::Duration| d.as_nanos() as f64 / 1_000.0 / rows;
    let mut lines = Vec::new();
    for (form, name) in ["text keys", "numbered keys"].into_iter().enumerate() {
        let doors: Vec<f64> = passes.iter().map(|p| us(p[form].1)).collect();
        let reads: Vec<f64> = passes.iter().map(|p| us(p[form].2)).collect();
        let range = |v: &[f64]| {
            let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = v.iter().copied().fold(0.0, f64::max);
            format!("{lo:.2} to {hi:.2}")
        };
        lines.push(format!(
            "{name}: {:.1} B/row, door {} us/row, decode {} us/row over {PASSES} passes; \
             door by pass {doors:.2?}",
            passes[0][form].0 as f64 / rows,
            range(&doors),
            range(&reads),
        ));
    }
    let numbered_first: usize = passes.iter().filter(|p| p[1].1 <= p[0].1).count();
    eprintln!(
        "{}\nthe numbered door at or below the text door in {numbered_first} of {PASSES} \
         passes\n(decode digest {digest:x})\n{}\none row: {}",
        lines.join("\n"),
        bytes.table(),
        example.unwrap_or_default()
    );
}

/// MEASUREMENT, NOT A GATE (run with `--ignored --nocapture`): what each step of the
/// two since-doors costs as the handle grows, by the work counter and by the clock.
#[test]
#[ignore = "a measurement, printed"]
fn measure_since_step_cost_against_handle_size() {
    let chains: usize = std::env::var("WZ_BENCH_CHAINS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20_000);
    let window: u64 = std::env::var("WZ_BENCH_WINDOW")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4_096);
    let file = wz_capture::fixtures::stream_chain_sequence_capture(chains);
    let ends = pcap_record_ends(&file);

    // The file-open door: the whole capture is in, and the windows are read in order.
    let handle = open_live(WZ_DISSECT_LIMITS_NONE).expect("opens");
    unsafe { (*handle).follow(&file).expect("follows") };
    let (mut cursor, mut calls) = (0u64, 0usize);
    let before = unsafe { (*handle).fields_work() };
    let mut last = before;
    let started = std::time::Instant::now();
    loop {
        let t = std::time::Instant::now();
        let doc = live_fields_window(handle, &file, cursor, window);
        let took = t.elapsed();
        let next = through_seq_of(&doc);
        let work = unsafe { (*handle).fields_work() };
        if calls % 8 == 0 {
            println!(
                "window {calls:>4} after_seq {cursor:>8} walked {:>8} restarted {} took {:?}",
                work.messages_walked - last.messages_walked,
                work.restarted - last.restarted,
                took
            );
        }
        last = work;
        calls += 1;
        if next == cursor {
            break;
        }
        cursor = next;
    }
    println!(
        "FILE-OPEN: {calls} windows, {} rows, walked {} messages, restarted {}, {:?}",
        cursor,
        last.messages_walked,
        last.restarted,
        started.elapsed()
    );
    unsafe { wz_dissect_live_close(handle) };

    // The live door: a packet or a few at a time, asked at the cursor of the last answer.
    let handle = open_live(WZ_DISSECT_LIMITS_NONE).expect("opens");
    let (mut cursor, mut steps) = (0u64, 0usize);
    let mut last = unsafe { (*handle).fields_work() };
    let stride = (ends.len() / 40).max(1);
    let started = std::time::Instant::now();
    for (i, &end) in ends.iter().enumerate() {
        unsafe { (*handle).follow(&file[..end]).expect("follows") };
        if i % 50 != 49 && i + 1 != ends.len() {
            continue;
        }
        let t = std::time::Instant::now();
        let doc = live_fields_since(handle, &file[..end], cursor);
        let took = t.elapsed();
        cursor = through_seq_of(&doc);
        let work = unsafe { (*handle).fields_work() };
        if steps % (stride / 50).max(1) == 0 {
            println!(
                "step {steps:>5} packets {i:>7} rows {cursor:>8} walked {:>6} restarted {} took {:?}",
                work.messages_walked - last.messages_walked,
                work.restarted - last.restarted,
                took
            );
        }
        last = work;
        steps += 1;
    }
    println!(
        "LIVE: {steps} steps, {} rows, walked {} messages, restarted {}, {:?}",
        cursor,
        last.messages_walked,
        last.restarted,
        started.elapsed()
    );
    unsafe { wz_dissect_live_close(handle) };
}

/// MEASUREMENT, NOT A GATE (run with `--ignored --nocapture`): what one step of
/// the selection since door costs as the handle grows, asked under one selector
/// every `WZ_BENCH_STRIDE` packets at the cursor of its last answer, beside what
/// the selection door costs at the same size: the whole walk every since call
/// made before the planes were kept.
#[test]
#[ignore = "a measurement, printed"]
fn measure_selection_since_step_cost_against_handle_size() {
    let env = |name: &str, default: usize| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    let (pushes, stride, every) = (
        env("WZ_BENCH_PUSHES", 100_000),
        env("WZ_BENCH_STRIDE", 100),
        env("WZ_BENCH_REPORT", 10_000) as u64,
    );
    let file = wz_capture::fixtures::push_run_capture(
        pushes,
        wz_capture::fixtures::RunTransport::Datagram,
    );
    let ends = pcap_record_ends(&file);
    // `WZ_BENCH_LIVE_TAP=1` opens the handle under the tap's ceilings, which
    // trim the lists' fronts as the capture grows.
    let limits = if env("WZ_BENCH_LIVE_TAP", 0) == 1 {
        WZ_DISSECT_LIMITS_LIVE_TAP
    } else {
        WZ_DISSECT_LIMITS_NONE
    };
    let handle = open_live(limits).expect("opens");
    let (mut cursor, mut report_at) = (0u64, every);
    let (mut sum, mut max, mut steps) =
        (std::time::Duration::ZERO, std::time::Duration::ZERO, 0u32);
    for (i, &end) in ends.iter().enumerate() {
        unsafe { (*handle).follow(&file[..end]).expect("follows") };
        let last = i + 1 == ends.len();
        if i % stride != stride - 1 && !last {
            continue;
        }
        let t = std::time::Instant::now();
        let doc = live_selection_since(handle, "kind == put", cursor).expect("answers");
        let took = t.elapsed();
        cursor = through_seq_of(&doc);
        sum += took;
        max = max.max(took);
        steps += 1;
        if cursor >= report_at || last {
            let t = std::time::Instant::now();
            let whole = live_selection(handle, "kind == put").expect("answers");
            let walk = t.elapsed();
            println!(
                "rows {cursor:>7}: since mean {:?} max {:?} over {steps} steps; \
                 the whole walk {walk:?} ({} bytes)",
                sum / steps.max(1),
                max,
                whole.len()
            );
            (sum, max, steps) = (std::time::Duration::ZERO, std::time::Duration::ZERO, 0);
            report_at += every;
        }
    }
    println!("WORK: {:?}", unsafe { (*handle).selection_work() });
    unsafe { wz_dissect_live_close(handle) };
}

/// MEASUREMENT, NOT A GATE (run in release with `--ignored --nocapture`): what
/// one beat of the census, retention and row-facts doors costs on a handle
/// holding `WZ_BENCH_HELD` messages under a ceiling that trims its front on
/// every beat once it is full, fed `WZ_BENCH_STRIDE` packets a beat. Beside
/// each door it prints what the census's work counter did, and two references
/// taken at the same state: the walk of every message held that the retention
/// figures stand in for, and the part of a row-facts call that is the
/// conversion of the writer's text to CBOR.
#[test]
#[ignore = "a measurement, printed"]
fn measure_live_door_costs_at_a_large_holding() {
    let env = |name: &str, default: usize| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    let (held, beyond, stride) = (
        env("WZ_BENCH_HELD", 100_000),
        env("WZ_BENCH_BEYOND", 20_000),
        env("WZ_BENCH_STRIDE", 2_000).max(1),
    );
    let file = wz_capture::fixtures::push_run_capture(
        held + beyond,
        wz_capture::fixtures::RunTransport::Datagram,
    );
    let ends = pcap_record_ends(&file);
    let limits = wz_capture::DissectionLimits {
        frames_per_flow: Some(held),
        frames_total: Some(held),
        ..wz_capture::DissectionLimits::for_live_tap()
    };
    let handle = Box::into_raw(Box::new(live::LiveDissection::new(limits)));
    let mut cursor = 0u64;
    let mut census_before = unsafe { (*handle).census_work() };
    println!(
        "held at most {held}, {} packets, a beat every {stride}",
        ends.len()
    );
    for (i, &end) in ends.iter().enumerate() {
        unsafe { (*handle).follow(&file[..end]).expect("follows") };
        if i % stride != stride - 1 && i + 1 != ends.len() {
            continue;
        }
        let t = std::time::Instant::now();
        let census = call_live_census(handle, "").expect("the census renders");
        let census_took = t.elapsed();
        let census_work = unsafe { (*handle).census_work() };

        let t = std::time::Instant::now();
        let retention = live_retention(handle).expect("the retention renders");
        let retention_took = t.elapsed();
        let t = std::time::Instant::now();
        let walked = walk_every_message_held(unsafe { (*handle).dissection() });
        let walk_took = t.elapsed();
        let kept = wz_capture::retention_json::Retention::of(unsafe { (*handle).dissection() });
        assert_eq!(
            (kept.frames + kept.scouting, kept.oldest_ns),
            walked,
            "the kept figures are the walk's"
        );

        let t = std::time::Instant::now();
        let facts = live_row_facts(handle, &file[..end], cursor, 1 << 20);
        let facts_took = t.elapsed();
        let text = wz_capture::cbor_of_json::json_of_cbor(&facts).expect("the document reads back");
        let t = std::time::Instant::now();
        let again = wz_capture::cbor_of_json::cbor_of_json(&text).expect("the text converts");
        let convert_took = t.elapsed();
        // The door writes CBOR itself; the conversion timed here is what it
        // no longer pays, and its result is the door's bytes.
        assert_eq!(
            again, facts,
            "the mapping of the door's own text is the door's bytes"
        );
        cursor = through_seq_of(&text);

        println!(
            "packets {:>7} held {:>7}: census {census_took:?} (folded {}, restarts {}, \
             {} B); retention {retention_took:?} (walk {walk_took:?}, {} B); row facts \
             {facts_took:?} for {} rows (conversion {convert_took:?}, {} B)",
            i + 1,
            walked.0,
            census_work.messages_folded - census_before.messages_folded,
            census_work.restarts - census_before.restarts,
            census.len(),
            retention.len(),
            cbor_rows(&facts),
            facts.len(),
        );
        census_before = census_work;
    }
    unsafe { wz_dissect_live_close(handle) };
}

/// MEASUREMENT, NOT A GATE (run with `--ignored --nocapture`): the live door over MANY
/// interleaved flows, asked every `WZ_BENCH_STRIDE` packets at the cursor of its last
/// answer; what one step costs as the handle grows.
#[test]
#[ignore = "a measurement, printed"]
fn measure_live_steps_over_many_flows() {
    let env = |name: &str, default: usize| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    let (flows, rounds, stride) = (
        env("WZ_BENCH_FLOWS", 40),
        env("WZ_BENCH_ROUNDS", 500),
        env("WZ_BENCH_STRIDE", 200),
    );
    let ceiling = env("WZ_BENCH_CEILING", 0);
    // With `WZ_BENCH_E2E=1` the reader has registered an end-to-end profile and bound
    // keys to it, as the analyzer's profile-aware reads do.
    let declarations = if env("WZ_BENCH_E2E", 0) == 1 {
        E2E_RULES
    } else {
        ""
    };
    let keepalive = [1u8, 0, 0x04];
    let mut next: Vec<u32> = (0..flows).map(|f| 1000 + 10_000 * f as u32).collect();
    let mut packets: Vec<Vec<u8>> = Vec::new();
    for (f, seq) in next.iter_mut().enumerate() {
        let init = framed_init(&[1, 2, 3, (f % 250) as u8]);
        let mut p = tcp_packet(*seq, &init);
        wz_packet_fixtures::set_tcp_source_port(&mut p, 2000 + f as u16);
        *seq += init.len() as u32;
        packets.push(p);
    }
    for _ in 0..rounds {
        for (f, seq) in next.iter_mut().enumerate() {
            let mut p = tcp_packet(*seq, &keepalive);
            wz_packet_fixtures::set_tcp_source_port(&mut p, 2000 + f as u16);
            *seq += keepalive.len() as u32;
            packets.push(p);
        }
        packets.push(scout_to_group([192, 168, 1, 5], 43210));
    }
    let file = pcap_prefix(&packets, packets.len());
    let ends = pcap_record_ends(&file);
    println!(
        "{} flows, {} packets, a step every {stride} packets, ceiling {ceiling}",
        flows,
        ends.len()
    );

    let handle = if ceiling == 0 {
        open_live(WZ_DISSECT_LIMITS_NONE).expect("opens")
    } else {
        let limits = wz_capture::DissectionLimits {
            frames_per_flow: Some(ceiling),
            ..Default::default()
        };
        Box::into_raw(Box::new(live::LiveDissection::new(limits)))
    };
    let (mut cursor, mut steps) = (0u64, 0usize);
    let mut last = unsafe { (*handle).fields_work() };
    let report_every = (ends.len() / stride / 12).max(1);
    let started = std::time::Instant::now();
    for (i, &end) in ends.iter().enumerate() {
        let t_follow = std::time::Instant::now();
        unsafe { (*handle).follow(&file[..end]).expect("follows") };
        let followed = t_follow.elapsed();
        if i % stride != stride - 1 && i + 1 != ends.len() {
            continue;
        }
        let t = std::time::Instant::now();
        let doc = live_fields_since_declaring(handle, &file[..end], cursor, declarations);
        let took = t.elapsed();
        cursor = through_seq_of(&doc);
        let work = unsafe { (*handle).fields_work() };
        if steps % report_every == 0 {
            println!(
                "step {steps:>5} packets {i:>7} rows {cursor:>8} walked {:>6} restarted {} follow {followed:?} fields_since {took:?} doc {} B",
                work.messages_walked - last.messages_walked,
                work.restarted - last.restarted,
                doc.len()
            );
        }
        last = work;
        steps += 1;
    }
    println!(
        "LIVE-MANY: {steps} steps, {} rows, walked {} messages, restarted {}, {:?}",
        cursor,
        last.messages_walked,
        last.restarted,
        started.elapsed()
    );
    unsafe { wz_dissect_live_close(handle) };
}

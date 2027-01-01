// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz_dissect_live_settled_ns` across the boundary: the instant before which a
//! live handle hands out no further record. The bytes still to be read that
//! decide it are held in `wz-capture` (`Dissection::settled_ns`); what this
//! file holds is the door and the promise a consumer numbering its records in
//! time order stands on: no record drained after a reading sorts before it.

use super::*;

/// The settled instant of `handle`, through the ABI.
fn settled(handle: *mut live::LiveDissection) -> u64 {
    let mut at = 0u64;
    let rc = unsafe { wz_dissect_live_settled_ns(handle, &mut at) };
    assert_eq!(rc, WZ_DISSECT_OK, "settled rc");
    at
}

/// A framed batch of `n` KeepAlives: a two-byte little-endian length, then the
/// messages.
fn keepalive_batch(n: usize) -> Vec<u8> {
    let mut out = (n as u16).to_le_bytes().to_vec();
    out.extend(core::iter::repeat_n(KEEPALIVE[0], n));
    out
}

/// A batch whose first message has arrived and whose second has not holds the
/// settled instant at the packet of the first message's first byte, whatever
/// arrives on the other half meanwhile; once the batch completes, nothing is in
/// progress and the instant is the latest packet's. The first message of the
/// batch is handed out with exactly the instant that was read while it waited.
#[test]
fn the_settled_instant_is_the_first_packet_of_a_message_still_being_assembled() {
    let at = |packet: u64| 1_700_000_000_123_456_789u64 + packet * 1_000_003;
    let whole = keepalive_batch(1);
    let split = keepalive_batch(2);
    let handle = open_live(WZ_DISSECT_LIMITS_NONE).expect("NONE is a preset");
    let mut first = whole.clone();
    first.extend_from_slice(&split[..3]);
    push_live(handle, at(0), &tcp_packet(1000, &first));
    push_live(handle, at(1), &tcp_packet_reverse(5000, &whole));

    let records = drain_live(handle, 16);
    let stamps: Vec<u64> = records.iter().map(|r| r.ts_ns).collect();
    assert_eq!(
        stamps,
        [at(0), at(1)],
        "the whole batch of each half, and not the split one"
    );
    assert_eq!(
        settled(handle),
        at(0),
        "the split batch's first message began in packet 0 and is still being \
         assembled, so the later packet does not settle anything"
    );

    push_live(
        handle,
        at(2),
        &tcp_packet(1000 + first.len() as u32, &split[3..]),
    );
    let records = drain_live(handle, 16);
    let stamps: Vec<u64> = records.iter().map(|r| r.ts_ns).collect();
    assert_eq!(
        stamps,
        [at(0), at(2)],
        "each message of the split batch carries its own first byte's packet, \
         the first the very instant that was settled while it waited"
    );
    assert_eq!(
        settled(handle),
        at(2),
        "nothing is in progress, so the latest packet's instant is settled"
    );
    unsafe { wz_dissect_live_close(handle) };
}

/// Before any packet carries an instant, no instant is settled: the sentinel a
/// record carries for no clock, and not zero. A refused call writes nothing.
#[test]
fn no_instant_is_settled_before_a_packet_carries_one_through_the_abi() {
    let handle = open_live(WZ_DISSECT_LIMITS_NONE).expect("NONE is a preset");
    assert_eq!(settled(handle), WZ_DISSECT_NO_TIMESTAMP, "no packet");
    let packet = udp_packet([10, 0, 0, 1], 7447, [10, 0, 0, 2], 7447, &KEEPALIVE);
    push_live(handle, WZ_DISSECT_NO_TIMESTAMP, &packet);
    assert_eq!(
        settled(handle),
        WZ_DISSECT_NO_TIMESTAMP,
        "a packet with no instant sets no clock"
    );
    push_live(handle, 5_000_000, &packet);
    assert_eq!(settled(handle), 5_000_000);

    let mut at = 7u64;
    assert_eq!(
        unsafe { wz_dissect_live_settled_ns(core::ptr::null(), &mut at) },
        WZ_DISSECT_ERR_INVALID_ARG
    );
    assert_eq!(at, 7, "a refused call wrote the instant");
    assert_eq!(
        unsafe { wz_dissect_live_settled_ns(handle, core::ptr::null_mut()) },
        WZ_DISSECT_ERR_INVALID_ARG
    );
    unsafe { wz_dissect_live_close(handle) };
}

/// Forty bytes no zenoh sender wrote hold nothing: their first two read as a
/// length of 32767, which never arrives, and a later packet of another
/// conversation settles at its own instant.
#[test]
fn a_stream_that_is_not_zenoh_does_not_hold_the_settled_instant() {
    let mut junk = vec![0xFFu8, 0x7F];
    junk.resize(40, 0x5A);
    let handle = open_live(WZ_DISSECT_LIMITS_NONE).expect("NONE is a preset");
    push_live(handle, 1_000_000, &tcp_packet(1000, &junk));
    let other = udp_packet([10, 0, 0, 3], 4000, [10, 0, 0, 4], 4001, b"elsewhere");
    push_live(handle, 2_000_000, &other);
    assert_eq!(settled(handle), 2_000_000);
    unsafe { wz_dissect_live_close(handle) };
}

/// A small deterministic generator, so a failing seed reproduces.
struct Xorshift(u64);

impl Xorshift {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// THE PROMISE, over captures in which messages of several flows and both
/// directions are split across packets, interleaved with one another, and
/// sometimes held ahead of a hole: after every push the handle is drained
/// empty and the settled instant read, and no record drained after a reading
/// carries an earlier `ts_ns` than it.
///
/// It also counts the records that a reading of the latest packet's instant
/// would have broken the promise on, and requires some: without them the
/// captures would not tell the settled instant from the end of the feed.
#[test]
fn no_record_drained_after_a_reading_is_earlier_than_the_settled_instant() {
    /// One stream (flow, direction): its port, its direction, and its bytes cut
    /// into segments, each with the sequence number it starts at.
    struct Stream {
        port: u16,
        from_client: bool,
        segments: Vec<(u32, Vec<u8>)>,
    }
    const FLOWS: u16 = 3;
    const BATCHES: usize = 24;
    let mut behind_the_latest = 0usize;
    for seed in 1..=8u64 {
        let mut rng = Xorshift(0x9E37_79B9_7F4A_7C15 ^ seed);
        let mut streams: Vec<Stream> = Vec::new();
        let mut expected = 0usize;
        for flow in 0..FLOWS {
            for from_client in [true, false] {
                let mut bytes = Vec::new();
                for _ in 0..BATCHES {
                    let n = 1 + rng.below(4) as usize;
                    expected += n;
                    bytes.extend_from_slice(&keepalive_batch(n));
                }
                let mut seq = if from_client { 1000u32 } else { 5000 };
                let mut segments = Vec::new();
                let mut rest = bytes.as_slice();
                while !rest.is_empty() {
                    let take = (1 + rng.below(8) as usize).min(rest.len());
                    let (piece, tail) = rest.split_at(take);
                    segments.push((seq, piece.to_vec()));
                    seq += take as u32;
                    rest = tail;
                }
                streams.push(Stream {
                    port: 2000 + flow,
                    from_client,
                    segments,
                });
            }
        }

        // The packets in the order they are pushed: streams interleaved at
        // random, each in order except that a segment after its stream's first
        // sometimes comes one place early, so it waits ahead of a hole.
        let mut next = vec![0usize; streams.len()];
        let mut order: Vec<Vec<u8>> = Vec::new();
        loop {
            let open: Vec<usize> = (0..streams.len())
                .filter(|&s| next[s] < streams[s].segments.len())
                .collect();
            if open.is_empty() {
                break;
            }
            let stream = open[rng.below(open.len() as u64) as usize];
            let Stream {
                port,
                from_client,
                segments,
            } = &streams[stream];
            let i = next[stream];
            let early = [i + 1, i];
            let take: &[usize] = if i >= 1 && i + 1 < segments.len() && rng.below(5) == 0 {
                &early
            } else {
                &early[1..]
            };
            for &j in take {
                let (seq, piece) = &segments[j];
                order.push(tcp_packet_on(*port, *from_client, *seq, piece));
            }
            next[stream] += take.len();
        }

        let at = |packet: usize| 1_700_000_000_000_000_000u64 + packet as u64 * 1_000_003;
        let handle = open_live(WZ_DISSECT_LIMITS_NONE).expect("NONE is a preset");
        let mut floor = 0u64;
        let mut latest_at_floor = 0u64;
        let mut drained = 0usize;
        let mut check = |records: &[WzDissectRecord], floor: u64, latest: u64| {
            for record in records {
                assert_ne!(record.ts_ns, WZ_DISSECT_NO_TIMESTAMP, "seed {seed}");
                assert!(
                    record.ts_ns >= floor,
                    "seed {seed}: a record at {} was drained after the instant {floor} was settled",
                    record.ts_ns
                );
                if record.ts_ns < latest {
                    behind_the_latest += 1;
                }
            }
        };
        for (packet, bytes) in order.iter().enumerate() {
            push_live(handle, at(packet), bytes);
            let records = drain_live(handle, 4096);
            assert!(records.len() < 4096, "the drain emptied the handle");
            check(&records, floor, latest_at_floor);
            drained += records.len();
            let now = settled(handle);
            assert!(now >= floor, "seed {seed}: the instant moved back");
            assert!(
                now <= at(packet),
                "seed {seed}: settled past the latest packet"
            );
            floor = now;
            latest_at_floor = at(packet);
        }
        unsafe { wz_dissect_live_end(handle) };
        let records = drain_live(handle, 4096);
        check(&records, floor, latest_at_floor);
        drained += records.len();
        assert_eq!(
            drained, expected,
            "seed {seed}: every KeepAlive was handed out"
        );
        unsafe { wz_dissect_live_close(handle) };
    }
    assert!(
        behind_the_latest > 0,
        "no record was earlier than the latest packet when it was settled; the \
         captures do not exercise a message in progress"
    );
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Classic pcap files joined end to end, the way a capture tool's rotated
//! files are concatenated, through every door that takes a container: each
//! reads the joined bytes as the one capture they hold, says what the same
//! packets merged into one file say, and reads each file's packets under that
//! file's own header. Joining a pcapng to a classic pcap is refused.
//!
//! The reader that opens a section at each file header is held in
//! `wz-capture` (`pcap`); what this file holds is the doors.

use super::next_container::{
    bytes_of, container, follow_lent, follow_next, follow_next_lent, read_off_section_from,
    session_packets, session_table_of,
};
use super::*;

/// `LINKTYPE_RAW`: bare IP, no link header.
const LINKTYPE_RAW: u32 = 101;

/// [`container`] in either byte order and either timestamp unit, each packet
/// at the same instant.
fn container_as(
    packets: &[Vec<u8>],
    from: usize,
    to: usize,
    big_endian: bool,
    unit: wz_capture::pcap::TimestampUnit,
) -> Vec<u8> {
    let per_millisecond = match unit {
        wz_capture::pcap::TimestampUnit::Microseconds => 1_000,
        wz_capture::pcap::TimestampUnit::Nanoseconds => 1_000_000,
    };
    let rows: Vec<(u32, u32, &[u8])> = packets[from..to]
        .iter()
        .zip(from as u32..)
        .map(|(p, i)| (0u32, i * per_millisecond, p.as_slice()))
        .collect();
    wz_capture::pcap::write_as(big_endian, unit, LINKTYPE_ETHERNET, &rows)
}

/// The capture of [`session_packets`] two ways: `(merged, joined, first)`,
/// merged one little-endian microsecond file, joined that file's first four
/// packets followed by a big-endian nanosecond file of the rest, and `first`
/// the length of the joined bytes' first file.
fn merged_and_joined() -> (Vec<u8>, Vec<u8>, usize) {
    let packets = session_packets();
    let merged = container(&packets, 0, packets.len());
    let first = container(&packets, 0, 4);
    let second = container_as(
        &packets,
        4,
        packets.len(),
        true,
        wz_capture::pcap::TimestampUnit::Nanoseconds,
    );
    let at = first.len();
    (merged, [first, second].concat(), at)
}

/// One `capture_interfaces` entry of a classic pcap's section.
fn interface(section: usize, link_type: u32, resolution: u8, first_packet: u64) -> String {
    format!(
        "{{\"section\":{section},\"id\":0,\"link_type\":{link_type},\"name\":null,\
         \"ts_resolution\":{resolution},\"ts_offset_s\":0,\"comments\":[],\
         \"section_first_packet\":{first_packet}}}"
    )
}

/// A copying handle that followed `bytes` as one container and was ended.
fn followed(bytes: &[u8]) -> *mut live::LiveDissection {
    let h = open_live(WZ_DISSECT_LIMITS_NONE).expect("the preset opens");
    assert_eq!(follow(h, bytes), WZ_DISSECT_OK);
    unsafe { wz_dissect_live_end(h) };
    h
}

/// A handle replaying `bytes` it is lent.
fn replay_lent(bytes: &[u8]) -> Result<*mut live::LiveDissection, c_int> {
    let mut handle: *mut live::LiveDissection = core::ptr::null_mut();
    let rc = unsafe {
        wz_dissect_pcap_replay_lent(
            bytes.as_ptr(),
            bytes.len(),
            WZ_DISSECT_LIMITS_NONE,
            &mut handle,
        )
    };
    if rc != WZ_DISSECT_OK {
        assert!(handle.is_null(), "a refused replay handed back a handle");
        return Err(rc);
    }
    Ok(handle)
}

/// THE ONE-BUFFER DOORS READ JOINED FILES AS THE MERGED CAPTURE: the summary,
/// the session table, the census and the field document say what they say of
/// the same packets merged into one file, the field document listing one
/// section per file and the packet the second begins at; every packet's
/// bytes come back by its number, and the packets of the link type are found
/// where the joined bytes hold them, each at its own instant.
#[test]
fn the_one_buffer_doors_read_joined_files_as_the_merged_capture() {
    let packets = session_packets();
    let (merged, joined, at) = merged_and_joined();
    let none = WZ_DISSECT_LIMITS_NONE;

    let summary = call_summary_keyed(&joined, none, None).expect("the joined files read");
    assert_eq!(
        summary,
        call_summary_keyed(&merged, none, None).expect("the merged file reads")
    );
    let table = call_session_table_keyed(&joined, none, None).expect("the joined files read");
    assert_eq!(
        table,
        call_session_table_keyed(&merged, none, None).expect("the merged file reads")
    );
    assert!(
        table.contains("\"phase\":\"established\""),
        "the session the first file opened goes on in the second: {table}"
    );
    assert_eq!(
        call_census_where_limited(&joined, "", none).expect("the joined files read"),
        call_census_where_limited(&merged, "", none).expect("the merged file reads")
    );

    let doc = call_fields_where_limited(&joined, 0, "", "", none).expect("the joined files read");
    let merged_doc =
        call_fields_where_limited(&merged, 0, "", "", none).expect("the merged file reads");
    let two = format!(
        "\"capture_interfaces\":[{},{}]",
        interface(0, LINKTYPE_ETHERNET, 6, 0),
        interface(1, LINKTYPE_ETHERNET, 9, 4)
    );
    let one = format!(
        "\"capture_interfaces\":[{}]",
        interface(0, LINKTYPE_ETHERNET, 6, 0)
    );
    assert!(doc.contains(&two), "a section per file: {doc}");
    assert!(merged_doc.contains(&one), "one section: {merged_doc}");
    // The second file's packets, from the fourth on, are read off the section it opens.
    let expected = read_off_section_from(&merged_doc, 4, 1);
    assert_ne!(
        expected, merged_doc,
        "CONTROL: the rows past the cut name their section"
    );
    assert_eq!(
        doc.replace(&two, &one),
        expected,
        "every row, packet numbers, instants and sections included"
    );

    for (number, packet) in packets.iter().enumerate() {
        let (rc, needed, bytes) = frame_bytes(&joined, number as u64, 256);
        assert_eq!(
            (rc, needed),
            (WZ_DISSECT_OK, packet.len()),
            "packet {number}"
        );
        assert_eq!(&bytes[..needed], packet.as_slice(), "packet {number}");
    }
    assert_eq!(
        frame_bytes(&joined, packets.len() as u64, 256).0,
        frame_bytes(&merged, packets.len() as u64, 256).0,
        "a number past the last packet"
    );

    let (found, partial) = packets_of_link_type(&joined, LINKTYPE_ETHERNET).expect("reads");
    let (merged_found, _) = packets_of_link_type(&merged, LINKTYPE_ETHERNET).expect("reads");
    assert_eq!(partial, 0);
    assert_eq!(found.len(), packets.len());
    for (i, (packet, merged_packet)) in found.iter().zip(&merged_found).enumerate() {
        let offset = packet.offset as usize;
        assert_eq!(
            &joined[offset..offset + packet.len as usize],
            packets[i].as_slice(),
            "packet {i} is where the joined bytes hold it"
        );
        let header = if i < 4 { 0 } else { 24 };
        assert_eq!(
            WzDissectRawPacket {
                offset: packet.offset - header,
                ..*packet
            },
            *merged_packet,
            "packet {i}: its number and instant are the merged file's"
        );
        assert_eq!(offset >= at, i >= 4, "packet {i} is in its file");
    }
    let (options, malformed, partial) =
        local_options_of_link_type(&joined, LINKTYPE_ETHERNET).expect("reads");
    assert_eq!((options.len(), malformed, partial), (0, 0, 0));
}

/// EACH FILE'S PACKETS ARE READ UNDER ITS OWN HEADER: the second file's bare-IP
/// datagram decodes under its own link type, its instant is read in its own
/// unit and byte order, the link-type door finds each packet under its file's
/// link type, and the field document lists both.
#[test]
fn each_joined_files_packets_are_read_under_its_own_header() {
    let ethernet = udp_packet([10, 0, 0, 1], 7447, [10, 0, 0, 2], 7447, &KEEPALIVE);
    let raw = ethernet[14..].to_vec();
    let first = wz_capture::pcap::write(LINKTYPE_ETHERNET, &[(1, 0, ethernet.as_slice())]);
    let second = wz_capture::pcap::write_as(
        true,
        wz_capture::pcap::TimestampUnit::Nanoseconds,
        LINKTYPE_RAW,
        &[(2, 5, raw.as_slice())],
    );
    let file = [first.clone(), second].concat();

    for (door, handle) in [
        ("replay", replay(&file, WZ_DISSECT_LIMITS_NONE)),
        ("replay_lent", replay_lent(&file)),
    ] {
        let handle = handle.expect("the joined files read");
        let records = drain_all(handle);
        unsafe { wz_dissect_live_close(handle) };
        assert_eq!(
            records
                .iter()
                .map(|r| (r.kind, r.ts_ns))
                .collect::<Vec<_>>(),
            [
                (KIND_KEEPALIVE, 1_000_000_000),
                (KIND_KEEPALIVE, 2_000_000_005)
            ],
            "{door}: a single link type for both files decodes at most one"
        );
    }

    let (ethernet_packets, _) = packets_of_link_type(&file, LINKTYPE_ETHERNET).expect("reads");
    let (raw_packets, _) = packets_of_link_type(&file, LINKTYPE_RAW).expect("reads");
    assert_eq!(
        ethernet_packets
            .iter()
            .map(|p| (p.packet, p.ts_ns, p.offset))
            .collect::<Vec<_>>(),
        [(0, 1_000_000_000, 24 + 16)]
    );
    assert_eq!(
        raw_packets
            .iter()
            .map(|p| (p.packet, p.ts_ns, p.offset))
            .collect::<Vec<_>>(),
        [(1, 2_000_000_005, (first.len() + 24 + 16) as u64)]
    );
    let (rc, needed, bytes) = frame_bytes(&file, 1, 256);
    assert_eq!((rc, &bytes[..needed]), (WZ_DISSECT_OK, raw.as_slice()));

    let doc = call_fields_where_limited(&file, 0, "", "", WZ_DISSECT_LIMITS_NONE)
        .expect("the joined files read");
    let listed = format!(
        "\"capture_interfaces\":[{},{}]",
        interface(0, LINKTYPE_ETHERNET, 6, 0),
        interface(1, LINKTYPE_RAW, 9, 1)
    );
    assert!(doc.contains(&listed), "{doc}");
}

/// THE REPLAY AND FOLLOW DOORS READ JOINED FILES TO THE END: replayed, lent,
/// followed as one container, and followed as the next container after the
/// capture's first, the records, their bytes and the session table are the
/// merged file's.
#[test]
fn the_replay_and_follow_doors_read_joined_files_to_the_end() {
    let packets = session_packets();
    let (merged, joined, _) = merged_and_joined();

    let merged_replay = replay(&merged, WZ_DISSECT_LIMITS_NONE).expect("the merged file reads");
    let replayed = drain_all(merged_replay);
    for (door, handle) in [
        ("replay", replay(&joined, WZ_DISSECT_LIMITS_NONE)),
        ("replay_lent", replay_lent(&joined)),
    ] {
        let handle = handle.expect("the joined files read");
        let records = drain_all(handle);
        assert_eq!(records, replayed, "{door}");
        assert_eq!(
            bytes_of(handle, &records),
            bytes_of(merged_replay, &replayed),
            "{door}"
        );
        assert_eq!(
            session_table_of(handle),
            session_table_of(merged_replay),
            "{door}"
        );
        unsafe { wz_dissect_live_close(handle) };
    }
    unsafe { wz_dissect_live_close(merged_replay) };

    let one = followed(&merged);
    let expected = drain_all(one);
    assert!(
        expected.iter().any(|r| r.kind == KIND_KEEPALIVE),
        "anti-vacuity: the capture has records past the join"
    );

    let copied = followed(&joined);
    let lent = open_live(WZ_DISSECT_LIMITS_NONE).expect("the preset opens");
    assert_eq!(follow_lent(lent, &joined), WZ_DISSECT_OK);
    unsafe { wz_dissect_live_end(lent) };

    // The capture's handshake as one container, then the rest as two files
    // joined: the next container's first packet is the capture's fifth.
    let first = container(&packets, 0, 4);
    let rest = [
        container(&packets, 4, 7),
        container_as(
            &packets,
            7,
            packets.len(),
            true,
            wz_capture::pcap::TimestampUnit::Nanoseconds,
        ),
    ]
    .concat();
    let next = open_live(WZ_DISSECT_LIMITS_NONE).expect("the preset opens");
    assert_eq!(follow(next, &first), WZ_DISSECT_OK);
    assert_eq!(follow_next(next, &rest), (WZ_DISSECT_OK, 4));
    unsafe { wz_dissect_live_end(next) };
    let next_lent = open_live(WZ_DISSECT_LIMITS_NONE).expect("the preset opens");
    assert_eq!(follow_lent(next_lent, &first), WZ_DISSECT_OK);
    assert_eq!(follow_next_lent(next_lent, &rest), (WZ_DISSECT_OK, 4));
    unsafe { wz_dissect_live_end(next_lent) };

    for (door, handle) in [
        ("follow", copied),
        ("follow_lent", lent),
        ("follow_next", next),
        ("follow_next_lent", next_lent),
    ] {
        let mut consumed = usize::MAX;
        assert_eq!(
            unsafe { wz_dissect_live_followed(handle, &mut consumed) },
            WZ_DISSECT_OK
        );
        let walked = if door.starts_with("follow_next") {
            rest.len()
        } else {
            joined.len()
        };
        assert_eq!(consumed, walked, "{door}: the walk reached the end");
        let records = drain_all(handle);
        assert_eq!(records, expected, "{door}");
        assert_eq!(
            bytes_of(handle, &records),
            bytes_of(one, &expected),
            "{door}"
        );
        assert_eq!(session_table_of(handle), session_table_of(one), "{door}");
        unsafe { wz_dissect_live_close(handle) };
    }
    unsafe { wz_dissect_live_close(one) };
}

/// A GROWING CONTAINER CUT INSIDE THE NEXT FILE'S HEADER IS NOT YET READ, NOT
/// REFUSED: a handle followed at every length of the joined bytes answers OK
/// each time, has walked no further than the first file while the second
/// file's header is incomplete, and ends with the merged file's records.
#[test]
fn joined_files_followed_as_they_grow_wait_inside_the_next_header() {
    let (merged, joined, at) = merged_and_joined();
    let one = followed(&merged);
    let expected = drain_all(one);
    unsafe { wz_dissect_live_close(one) };

    for lent in [false, true] {
        let h = open_live(WZ_DISSECT_LIMITS_NONE).expect("the preset opens");
        for len in 0..=joined.len() {
            let prefix = &joined[..len];
            let rc = if lent {
                follow_lent(h, prefix)
            } else {
                follow(h, prefix)
            };
            assert_eq!(rc, WZ_DISSECT_OK, "lent {lent}: a cut at {len}");
            if (at..at + 24).contains(&len) {
                let mut consumed = usize::MAX;
                assert_eq!(
                    unsafe { wz_dissect_live_followed(h, &mut consumed) },
                    WZ_DISSECT_OK
                );
                assert_eq!(
                    consumed, at,
                    "lent {lent}: a cut at {len} waits at the join"
                );
            }
        }
        unsafe { wz_dissect_live_end(h) };
        assert_eq!(drain_all(h), expected, "lent {lent}");
        unsafe { wz_dissect_live_close(h) };
    }
}

/// A PCAPNG JOINED TO A CLASSIC PCAP, IN EITHER ORDER, IS REFUSED: no capture
/// tool writes one, and the replay, follow and summary doors say the bytes
/// are not a capture rather than read part of them as one.
#[test]
fn a_pcapng_joined_to_a_classic_pcap_is_refused_in_either_order() {
    let packet = udp_packet([10, 0, 0, 1], 7447, [10, 0, 0, 2], 7447, &KEEPALIVE);
    let classic = wz_capture::pcap::write(LINKTYPE_ETHERNET, &[(1, 0, packet.as_slice())]);
    let pcapng = wz_capture::pcapng::write(&[(LINKTYPE_ETHERNET, 6)], &[(0, 2_000_000, &packet)]);
    for (order, bytes) in [
        (
            "classic then pcapng",
            [classic.clone(), pcapng.clone()].concat(),
        ),
        ("pcapng then classic", [pcapng, classic].concat()),
    ] {
        assert_eq!(
            replay(&bytes, WZ_DISSECT_LIMITS_NONE).err(),
            Some(WZ_DISSECT_ERR_BAD_CAPTURE),
            "{order}: replay"
        );
        assert_eq!(
            replay_lent(&bytes).err(),
            Some(WZ_DISSECT_ERR_BAD_CAPTURE),
            "{order}: replay_lent"
        );
        let h = open_live(WZ_DISSECT_LIMITS_NONE).expect("the preset opens");
        assert_eq!(
            follow(h, &bytes),
            WZ_DISSECT_ERR_BAD_CAPTURE,
            "{order}: follow"
        );
        unsafe { wz_dissect_live_close(h) };
        assert_eq!(
            call_summary_keyed(&bytes, WZ_DISSECT_LIMITS_NONE, None).err(),
            Some(WZ_DISSECT_ERR_BAD_CAPTURE),
            "{order}: summary"
        );
    }
}

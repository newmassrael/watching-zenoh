// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The row-facts document in its NUMBERED-KEY FORM: the same document, with
//! every key under an array written as a small unsigned integer that indexes a
//! table the document carries once, at its end.
//!
//! # Why
//!
//! A row-facts row is a map of maps, and on a capture of small messages most of
//! its bytes are key text: the same few dozen names spelled again on every row
//! and every carried record. Measured on one long TCP session of 24-byte pushes
//! under a declared key expression, a row was 1,122 bytes and 890 of them were
//! key text. Both the door that writes a row and the reader that decodes it pay
//! per byte, so the form is written by the writer itself
//! ([`wz_session_core::doc_out::NumberedCborOut`]), in the one pass that writes
//! the text-key document, and not by a second pass over it.
//!
//! # The rule
//!
//! - The top-level map and every map reached from it through maps alone
//!   (`document`, `window`, ...) keep their text keys, so a reader names the
//!   document before it reads the table.
//! - Every key of a map with an array anywhere above it is either a text
//!   string, which reads as itself, or an unsigned integer `i`, which reads
//!   as the text the top-level member `keys` maps `i` to. The writer writes a key
//!   [`RowFactsKeys`] holds as its number and any other (a name a capture
//!   supplied) as its text.
//! - `keys` is the top-level map's LAST member, one more than the text-key
//!   document has: a map from each number the document uses, ascending, to
//!   its text.
//!
//! Every value, every array and every map's member order is the text-key
//! document's. Expanding a numbered-key document is: read `keys`, drop it, and
//! replace each integer key with its entry's text.
//!
//! The numbers are [`RowFactsKeys`]'s, the same in every document a build
//! writes, so a row's bytes (and the digest a memory holds of them) are the same
//! from one document to the next. A reader reads them from each document's own
//! table: another build may number a key otherwise.

use wz_session_core::doc_out::KeyTable;

/// How a row-facts document writes its keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keys {
    /// Every key as its text, as the field document's CBOR mapping writes it.
    Text,
    /// The numbered-key form (see the module doc).
    Numbered,
}

/// THE ROW-FACTS KEY TABLE: every key the row-facts document's revision lists
/// but the table's own member, those a row repeats first, so that the keys a
/// row writes most take one byte each (a number below 24). The order is this
/// build's; a reader reads each document's own table.
pub struct RowFactsKeys;

impl KeyTable for RowFactsKeys {
    const ENCODING: &'static str = "cbor-numbered-keys";
    const KEYS: &'static [&'static str] = ROW_FACTS_KEYS;

    fn number(key: &str) -> Option<u32> {
        let mut slot = (digest(key.as_bytes()) as usize) & SLOT_MASK;
        loop {
            match *ROW_FACTS_SLOTS.get(slot)? {
                0 => return None,
                held => {
                    let number = held - 1;
                    if ROW_FACTS_KEYS.get(usize::from(number)) == Some(&key) {
                        return Some(u32::from(number));
                    }
                }
            }
            slot = (slot + 1) & SLOT_MASK;
        }
    }
}

/// The keys, most used first: a carried record's (two to a row on the capture
/// the module doc names), a row's own, the members of a row's nested maps, and
/// then the rest by name.
const ROW_FACTS_KEYS: &[&str] = &[
    "message",
    "body",
    "start",
    "end",
    "keyexpr",
    "keyexpr_cause",
    "keyexpr_id",
    "keyexpr_suffix",
    "keyexpr_source",
    "keyexpr_carriage",
    "keyexpr_wire_id",
    "keyexpr_wire_suffix",
    "keyexpr_mapping",
    "payload",
    "payload_size",
    "declared_id",
    "timestamp_ntp64",
    "closes",
    "answers",
    "ended_transfers",
    "direction",
    "offset_space",
    "message_at",
    "list_id",
    "anchor",
    "batch_index",
    "seq",
    "name",
    "transport_header",
    "unnamed_extensions",
    "carried",
    "above_transport",
    "sn",
    "chain",
    "first_byte",
    "l2",
    "packet_comments",
    "carried_state",
    "packet",
    "payload_offset",
    "frame_offset",
    "interface_id",
    "src",
    "dst",
    "length",
    "conduit",
    "priority",
    "reliable",
    "verdict",
    "filled_sn",
    "missing",
    "hole",
    "hole_remaining",
    "more",
    "size_verdict",
    "at_most_bytes",
    "bytes",
    "shm_descriptor",
    "span_of",
    "encoding",
    "abandoned_at_end",
    "abandoned_on_eviction",
    "absent",
    "ack_gap_ns",
    "addr",
    "addresses",
    "addresses_more",
    "after_seq",
    "alerts",
    "alerts_more",
    "announced_version",
    "answer",
    "answer_ns",
    "answer_packet",
    "answer_to_ack_ns",
    "answered",
    "answered_as",
    "asker",
    "at",
    "at_least",
    "at_ns",
    "attempts",
    "attempts_more",
    "basis",
    "batch_header",
    "batch_size",
    "begun",
    "bodies",
    "body_bytes",
    "body_schema",
    "bursts",
    "called",
    "caps",
    "capture_interfaces",
    "capture_reread",
    "certificate",
    "chain_bytes",
    "chain_id",
    "channel",
    "check",
    "checks",
    "chosen_by",
    "chunk_bytes",
    "chunk_offset",
    "class",
    "client",
    "close_seen",
    "comments",
    "completed",
    "completion_ns",
    "compression",
    "confirmed",
    "connected",
    "context",
    "control",
    "controls",
    "copies_given_up",
    "count",
    "counter",
    "counter_error",
    "counter_reason",
    "counter_step",
    "crc_computed",
    "crc_error",
    "crc_stated",
    "crossed_at_packet",
    "cut",
    "datagram_flows",
    "declaration_checked",
    "declared",
    "declined",
    "declined_by",
    "depth",
    "description",
    "descriptor_bytes",
    "despite_encoding",
    "disagreements",
    "displaced",
    "dns",
    "document",
    "dropped_by_limits",
    "dsack",
    "dsacked",
    "dup_acks",
    "e2e",
    "encoding_schema",
    "end_ns",
    "end_packet",
    "ended_by",
    "ended_chains",
    "ending",
    "enum_number",
    "eps_basis",
    "errors",
    "established",
    "events",
    "evicted",
    "evidence",
    "example",
    "expected_sn",
    "expired_chains",
    "explained",
    "family",
    "fast",
    "fault",
    "fields",
    "fin_seen",
    "first",
    "first_reply",
    "first_sn",
    "flights",
    "flights_more",
    "flow",
    "flows",
    "folded_copies",
    "foreign_zenoh",
    "format",
    "fragments",
    "frames",
    "frames_per_flow",
    "frames_total",
    "from",
    "groups",
    "halves",
    "handshake",
    "head_unchanged",
    "headed_resyncs",
    "headed_units",
    "header",
    "held_bytes",
    "held_fragments",
    "high",
    "icmp_errors",
    "id",
    "id_count",
    "id_sender",
    "identity",
    "idle_ns",
    "index",
    "init_ack",
    "init_syn",
    "initial_resends",
    "initial_sn",
    "initial_sn_derivation",
    "interface_ids",
    "interface_ids_more",
    "invalid",
    "ip_checksum",
    "issuer",
    "joined",
    "last_ack_ns",
    "last_seen_ts_ns",
    "last_sn",
    "lease_ms",
    "length_expected",
    "length_field",
    "length_matches_frame",
    "level",
    "link",
    "link_type",
    "log2_lr_max_millibits",
    "log2_lr_millibits",
    "log2_lr_min_millibits",
    "log2_lr_no_max_millibits",
    "log2_lr_no_millibits",
    "log2_lr_no_min_millibits",
    "low",
    "lowlatency",
    "matched_rule",
    "max",
    "max_flows_per_table",
    "max_gap",
    "max_scout_askers",
    "mdns",
    "median",
    "membership",
    "messages",
    "millibits",
    "min",
    "missing_ranges",
    "model",
    "mss",
    "mtu",
    "named",
    "negotiated",
    "network",
    "no_at_millibits",
    "no_millibits",
    "not_after",
    "not_before",
    "note",
    "offer_seen",
    "offset",
    "omitted",
    "one_flight",
    "open_ack",
    "open_syn",
    "opened",
    "opening_seen",
    "out_of_order",
    "outcome",
    "over_mtu",
    "overlap",
    "packets",
    "parameters",
    "parent",
    "partial",
    "parts",
    "patch",
    "path",
    "pattern",
    "payload_bytes",
    "payload_decode",
    "payload_mapping",
    "payload_mapping_counts_exact",
    "payload_refusals",
    "phase",
    "place",
    "plain_resyncs",
    "plain_units",
    "port",
    "port_reuse",
    "previous_counter",
    "probe",
    "profile",
    "protocol",
    "q_basis",
    "qos",
    "qtype",
    "queries",
    "query_ns",
    "query_packet",
    "quic",
    "raw",
    "rcode",
    "rcode_number",
    "reason",
    "reassembled",
    "reassembly",
    "received_bytes",
    "received_sn",
    "recognized_by",
    "record",
    "request_kind",
    "request_record",
    "request_seq",
    "residual",
    "retransmit",
    "retransmits",
    "revised",
    "revision",
    "role",
    "roles",
    "round_trip_ns",
    "rst_seen",
    "rst_ttl",
    "samples",
    "schema",
    "schema_hex",
    "scout_askers",
    "scouting",
    "section",
    "section_first_packet",
    "segment",
    "segments",
    "selected",
    "send_bursts",
    "sent",
    "server",
    "shm",
    "shown",
    "silence_ms",
    "since_request_ns",
    "since_sent_ns",
    "skipped",
    "skipped_packets",
    "slot",
    "sn_mask",
    "sni",
    "spans",
    "spurious",
    "start_ns",
    "start_packet",
    "starts_at_message",
    "state",
    "stated",
    "status",
    "stream",
    "stream_bytes",
    "stream_bytes_per_direction",
    "stream_bytes_total",
    "stream_flows",
    "strength",
    "subject",
    "subprotocols",
    "syn_gaps_ns",
    "syn_packet",
    "syn_to_answer_ns",
    "syns",
    "target",
    "target_cause",
    "target_keyexpr",
    "tcp",
    "text",
    "through_seq",
    "time_ns",
    "timeout",
    "timeout_error",
    "timeout_ms",
    "tls",
    "transfer",
    "transfer_message",
    "transfer_row",
    "transport_checksum",
    "ts_offset_s",
    "ts_resolution",
    "ttl",
    "ttl_s",
    "type",
    "type_hash",
    "typed",
    "typed_value",
    "undecoded",
    "under",
    "unit_readings",
    "units",
    "unjoined",
    "unjudged_reason",
    "unmatched_answers",
    "unopened_reason",
    "unreachable",
    "unrowed_comments",
    "utf8",
    "valid",
    "value",
    "version",
    "violated",
    "vlan_ids",
    "vlan_ids_more",
    "websocket",
    "what",
    "whole_bytes",
    "why",
    "window",
    "window_full",
    "window_scale",
    "witness",
    "witnesses",
    "wrong",
    "yes_at_millibits",
    "zenoh",
    "zenoh_evidence",
    "zero_window",
    "zid",
];

/// The slots of the open-addressed lookup [`RowFactsKeys::number`] reads: `0`
/// empty, else a key's number plus one. At least twice the keys, so a probe
/// always meets an empty slot.
const SLOTS: usize = 1024;
const SLOT_MASK: usize = SLOTS - 1;
const ROW_FACTS_SLOTS: [u16; SLOTS] = slots_of(ROW_FACTS_KEYS);

/// FNV-1a over `key`.
const fn digest(key: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < key.len() {
        hash ^= key[i] as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    hash
}

/// Whether two byte strings are equal, in a constant.
const fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// The lookup slots of `keys`, built when the crate is compiled: a key listed
/// twice, or more keys than half the slots, is a build error.
const fn slots_of(keys: &[&str]) -> [u16; SLOTS] {
    assert!(
        keys.len() * 2 <= SLOTS,
        "the key table outgrew its lookup slots"
    );
    let mut slots = [0u16; SLOTS];
    let mut n = 0;
    while n < keys.len() {
        let key = keys[n].as_bytes();
        let mut slot = (digest(key) as usize) & SLOT_MASK;
        while slots[slot] != 0 {
            assert!(
                !same(keys[slots[slot] as usize - 1].as_bytes(), key),
                "a key listed twice in the key table"
            );
            slot = (slot + 1) & SLOT_MASK;
        }
        slots[slot] = (n + 1) as u16;
        n += 1;
    }
    slots
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use alloc::string::String;
    use alloc::vec::Vec;
    use wz_session_core::doc_out::{cbor, CborOut, DocOut, NumberedCborOut, KEY_TABLE_MEMBER};

    /// The head of the item at `at` (major, argument, body), read here and not
    /// through the writer's code, so the expansion is a second reading of the
    /// rule.
    fn head_of(b: &[u8], at: usize) -> (u8, u64, usize) {
        let (major, info) = (b[at] >> 5, b[at] & 0x1f);
        let width = match info {
            0..=23 => return (major, u64::from(info), at + 1),
            24 => 1,
            25 => 2,
            26 => 4,
            27 => 8,
            _ => panic!("an indefinite length at {at}"),
        };
        let mut arg = 0u64;
        for &x in &b[at + 1..at + 1 + width] {
            arg = (arg << 8) | u64::from(x);
        }
        (major, arg, at + 1 + width)
    }

    /// Where the item at `at` ends.
    fn end_of(b: &[u8], at: usize) -> usize {
        let (major, arg, mut i) = head_of(b, at);
        match major {
            2 | 3 => i + arg as usize,
            4 | 5 => {
                for _ in 0..arg * u64::from(major - 3) {
                    i = end_of(b, i);
                }
                i
            }
            6 => end_of(b, i),
            _ => i,
        }
    }

    /// What [`expand`] read: the text-key document, and every key under an
    /// array that was written as text.
    pub(crate) struct Expanded {
        pub(crate) document: Vec<u8>,
        pub(crate) text_keys: Vec<String>,
    }

    /// THE CONSUMER'S ALGORITHM, as the header states it: read `keys`, the
    /// top-level map's last member, and write every integer key as its entry's
    /// text. With `keep_table` the `keys` member stays, as its texts in the
    /// order of their numbers (a document whose keys a key-set pin can read as
    /// JSON); without, it goes, and what is left must be
    /// the text-key document byte for byte. Panics on what the rule refuses: a
    /// number with no array above it, a table that is not last, a number with
    /// no text in the table.
    pub(crate) fn expand(doc: &[u8], keep_table: bool) -> Expanded {
        let (major, members, mut at) = head_of(doc, 0);
        assert_eq!(major, 5, "the top level is a map");
        let mut entries = Vec::new();
        for _ in 0..members {
            let (kmajor, klen, kbody) = head_of(doc, at);
            assert_eq!(kmajor, 3, "the top level keeps text keys");
            let key = &doc[kbody..kbody + klen as usize];
            let value = kbody + klen as usize;
            let end = end_of(doc, value);
            entries.push((key, at, value, end));
            at = end;
        }
        assert_eq!(at, doc.len());
        let (last, _, table_at, _) = *entries.last().expect("a member");
        assert_eq!(
            last,
            KEY_TABLE_MEMBER.as_bytes(),
            "the table is the last member"
        );
        let (tmajor, n, mut i) = head_of(doc, table_at);
        assert_eq!(tmajor, 5, "the table is a map");
        let mut table: Vec<Option<&[u8]>> = Vec::new();
        let mut last_number = None;
        for _ in 0..n {
            let (nmajor, number, body) = head_of(doc, i);
            assert_eq!(nmajor, 0, "the table is keyed by number");
            assert!(last_number < Some(number), "the numbers ascend");
            last_number = Some(number);
            let (smajor, len, text) = head_of(doc, body);
            assert_eq!(smajor, 3, "the table holds text");
            if table.len() <= number as usize {
                table.resize(number as usize + 1, None);
            }
            table[number as usize] = Some(&doc[text..text + len as usize]);
            i = text + len as usize;
        }
        let mut out = Vec::new();
        let mut text_keys = Vec::new();
        let kept = if keep_table { members } else { members - 1 };
        cbor::head(cbor::MAJOR_MAP, kept, &mut out);
        for (key, start, value, end) in entries {
            if key == KEYS_TABLE {
                if keep_table {
                    // Kept as its texts in the order of their numbers: what
                    // a key-set pin reads as JSON, which has no number keys.
                    out.extend_from_slice(&doc[start..value]);
                    let held: Vec<&[u8]> = table.iter().flatten().copied().collect();
                    cbor::head(cbor::MAJOR_ARRAY, held.len() as u64, &mut out);
                    for text in held {
                        cbor::head(cbor::MAJOR_TEXT, text.len() as u64, &mut out);
                        out.extend_from_slice(text);
                    }
                }
                continue;
            }
            out.extend_from_slice(&doc[start..value]);
            let after = expand_item(doc, value, false, &table, &mut out, &mut text_keys);
            assert_eq!(after, end);
        }
        Expanded {
            document: out,
            text_keys,
        }
    }

    const KEYS_TABLE: &[u8] = KEY_TABLE_MEMBER.as_bytes();

    fn expand_item(
        b: &[u8],
        at: usize,
        under_array: bool,
        table: &[Option<&[u8]>],
        out: &mut Vec<u8>,
        text_keys: &mut Vec<String>,
    ) -> usize {
        let (major, arg, body) = head_of(b, at);
        match major {
            4 => {
                out.extend_from_slice(&b[at..body]);
                let mut i = body;
                for _ in 0..arg {
                    i = expand_item(b, i, true, table, out, text_keys);
                }
                i
            }
            5 => {
                out.extend_from_slice(&b[at..body]);
                let mut i = body;
                for _ in 0..arg {
                    let (kmajor, karg, kbody) = head_of(b, i);
                    let value = if kmajor == 0 {
                        assert!(under_array, "a number with no array above it");
                        let text = table[karg as usize].expect("a number the table names");
                        cbor::head(cbor::MAJOR_TEXT, text.len() as u64, out);
                        out.extend_from_slice(text);
                        kbody
                    } else {
                        assert_eq!(kmajor, 3, "a key is a number or text");
                        let value = kbody + karg as usize;
                        if under_array {
                            text_keys
                                .push(String::from_utf8(b[kbody..value].to_vec()).expect("utf-8"));
                        }
                        out.extend_from_slice(&b[i..value]);
                        value
                    };
                    i = expand_item(b, value, under_array, table, out, text_keys);
                }
                i
            }
            6 => {
                out.extend_from_slice(&b[at..body]);
                expand_item(b, body, under_array, table, out, text_keys)
            }
            _ => {
                let end = end_of(b, at);
                out.extend_from_slice(&b[at..end]);
                end
            }
        }
    }

    /// A table small enough to read the bytes of.
    struct Tiny;

    impl KeyTable for Tiny {
        const ENCODING: &'static str = "tiny";
        const KEYS: &'static [&'static str] = &["seq", "sn", "list_id", "messages", "verdict"];

        fn number(key: &str) -> Option<u32> {
            Self::KEYS.iter().position(|k| *k == key).map(|n| n as u32)
        }
    }

    /// One document through any writer: a top level with a map and an array of
    /// maps, keys the table holds and keys it does not, at every depth.
    fn sample<W: DocOut>() -> W::Done {
        let mut w = W::document();
        w.open_map();
        w.key("document");
        w.open_map();
        w.key("name");
        w.text("row_facts");
        w.close_map();
        w.key("window");
        w.open_map();
        w.key("seq");
        w.uint(0);
        w.close_map();
        w.key("flows");
        w.open_array();
        w.open_map();
        w.key("list_id");
        w.uint(1);
        w.key("messages");
        w.open_array();
        w.open_map();
        w.key("seq");
        w.uint(1);
        w.key("sn");
        w.open_map();
        w.key("verdict");
        w.text("ok");
        w.key("after_seq");
        w.uint(4);
        w.close_map();
        w.close_map();
        w.close_array();
        w.close_map();
        w.close_array();
        w.close_map();
        w.finish_document()
    }

    fn cbor_of(json: &str) -> Vec<u8> {
        crate::cbor_of_json::cbor_of_json(json).expect("one JSON value")
    }

    /// THE RULE ON A DOCUMENT SMALL ENOUGH TO READ: the top level and the maps
    /// under it alone keep their keys (`window.seq` too, which the table
    /// holds), every key the table holds under an array is its number, a key it
    /// does not hold is its text, the table is the last member, and the
    /// expansion is the text-key document byte for byte.
    #[test]
    fn a_document_numbers_its_keys_below_the_top_level_and_ends_with_its_table() {
        let text = sample::<CborOut>();
        let numbered = sample::<NumberedCborOut<Tiny>>().into_bytes();
        assert_eq!(
            text,
            cbor_of(
                r#"{"document":{"name":"row_facts"},"window":{"seq":0},"flows":[{"list_id":1,"messages":[{"seq":1,"sn":{"verdict":"ok","after_seq":4}}]}]}"#
            )
        );
        let expanded = expand(&numbered, false);
        assert_eq!(expanded.document, text);
        assert_eq!(expanded.text_keys, ["after_seq"]);
        assert!(numbered.windows(4).any(|w| w == b"\x63seq"), "window.seq");
        let kept =
            crate::cbor_of_json::json_of_cbor(&expand(&numbered, true).document).expect("one item");
        assert!(
            kept.ends_with(r#""keys":["seq","sn","list_id","messages","verdict"]}"#),
            "{kept}"
        );
        // One member more at the top, and `flows[0]` keyed 2 (`list_id`).
        assert_eq!(numbered[0], text[0] + 1);
        let flows = numbered
            .windows(6)
            .position(|w| w == b"\x65flows")
            .expect("flows")
            + 6;
        assert_eq!(&numbered[flows..flows + 4], &[0x81, 0xa2, 0x02, 0x01]);
    }

    /// A PIECE WRITTEN APART numbers its own top level (it is spliced into an
    /// array of the document), and the writer it is spliced into writes the
    /// numbers the piece used in its table, and only those.
    #[test]
    fn a_piece_spliced_in_brings_the_numbers_it_used() {
        fn piece<W: DocOut>() -> W::Done {
            let mut w = W::default();
            w.open_map();
            w.key("verdict");
            w.text("ok");
            w.close_map();
            w.finish()
        }
        fn whole<W: DocOut>(piece: &W::Done) -> W::Done {
            let mut w = W::document();
            w.open_map();
            w.key("flows");
            w.open_array();
            w.splice(piece);
            w.close_array();
            w.close_map();
            w.finish_document()
        }
        let numbered_piece = piece::<NumberedCborOut<Tiny>>();
        assert_eq!(numbered_piece.as_bytes(), &[0xa1, 0x04, 0x62, b'o', b'k']);
        let numbered = whole::<NumberedCborOut<Tiny>>(&numbered_piece).into_bytes();
        // The table as written: `keys` maps 4 to `verdict`, and nothing else.
        assert!(
            numbered.ends_with(b"\x64keys\xa1\x04\x67verdict"),
            "{numbered:x?}"
        );
        let text = whole::<CborOut>(&piece::<CborOut>());
        assert_eq!(expand(&numbered, false).document, text);
        let kept =
            crate::cbor_of_json::json_of_cbor(&expand(&numbered, true).document).expect("one item");
        assert_eq!(kept, r#"{"flows":[{"verdict":"ok"}],"keys":["verdict"]}"#);
    }

    /// A DOCUMENT THAT NUMBERS NOTHING carries an empty table and expands back.
    #[test]
    fn a_document_that_numbers_nothing_carries_an_empty_table() {
        fn doc<W: DocOut>() -> W::Done {
            let mut w = W::document();
            w.open_map();
            w.key("seq");
            w.open_array();
            w.uint(1);
            w.close_array();
            w.close_map();
            w.finish_document()
        }
        let numbered = doc::<NumberedCborOut<Tiny>>().into_bytes();
        assert_eq!(numbered, cbor_of(r#"{"seq":[1],"keys":{}}"#));
        assert_eq!(expand(&numbered, false).document, doc::<CborOut>());
    }

    /// A KEY BUILT AT RUN TIME is numbered by its text, not by where it is: the
    /// same buffer holding another key of the same length is that key.
    #[test]
    fn a_key_met_where_another_was_is_read_by_its_text() {
        fn doc<W: DocOut>() -> W::Done {
            let mut key = String::from("seq");
            let mut w = W::default();
            w.open_map();
            for spelled in ["seq", "sn!", "seq", "msg"] {
                key.clear();
                key.push_str(spelled);
                w.key(&key);
                w.uint(7);
            }
            w.close_map();
            w.finish()
        }
        let numbered = doc::<NumberedCborOut<Tiny>>();
        assert_eq!(
            numbered.as_bytes(),
            &[
                0xa4, 0x00, 0x07, 0x63, b's', b'n', b'!', 0x07, 0x00, 0x07, 0x63, b'm', b's', b'g',
                0x07
            ]
        );
    }

    /// A TOP LEVEL OF TWENTY-THREE MEMBERS takes the table as its
    /// twenty-fourth, and its head widens to two bytes.
    #[test]
    fn a_top_level_head_widens_for_the_table() {
        fn doc<W: DocOut>() -> W::Done {
            let mut w = W::document();
            w.open_map();
            for n in 0..23 {
                w.key(&alloc::format!("k{n}"));
                w.open_array();
                w.open_map();
                w.key("sn");
                w.uint(n);
                w.close_map();
                w.close_array();
            }
            w.close_map();
            w.finish_document()
        }
        let text = doc::<CborOut>();
        let numbered = doc::<NumberedCborOut<Tiny>>().into_bytes();
        assert_eq!(text[0], 0xb7);
        assert_eq!(&numbered[..2], &[0xb8, 24]);
        assert_eq!(expand(&numbered, false).document, text);
    }

    /// THE TABLE IS THE REVISION'S KEY SET: every key the row-facts revision
    /// lists but the table's own member, each once, each found at its place,
    /// and nothing else found.
    #[test]
    fn the_row_facts_table_holds_every_key_its_revision_lists() {
        let mut listed: Vec<&str> = crate::doc_revision::newest(crate::doc_revision::ROW_FACTS)
            .expect("row_facts has a revision")
            .keys
            .iter()
            .copied()
            .filter(|k| *k != KEY_TABLE_MEMBER)
            .collect();
        listed.sort_unstable();
        let mut held: Vec<&str> = RowFactsKeys::KEYS.to_vec();
        held.sort_unstable();
        assert_eq!(held, listed);
        for (n, key) in RowFactsKeys::KEYS.iter().enumerate() {
            assert_eq!(RowFactsKeys::number(key), Some(n as u32), "{key}");
        }
        for stranger in ["", "keys", "keyexpr_", "Seq", "seq ", "carried_state_"] {
            assert_eq!(RowFactsKeys::number(stranger), None, "{stranger:?}");
        }
        // The keys a row repeats most take one byte.
        for key in ["message", "keyexpr", "payload", "direction", "list_id"] {
            assert!(RowFactsKeys::number(key).expect("held") < 24, "{key}");
        }
    }

    /// Every list and row numbered by its produced-index, as a handle's.
    struct Coordinates;

    impl crate::fields_json::RowCoordinates for Coordinates {
        fn list_id(&self, list: usize) -> Option<u64> {
            Some(list as u64 + 1)
        }

        fn scouting_list_id(&self, _flow: &crate::link::FlowKey) -> Option<u64> {
            None
        }

        fn row_seq(&self, list: usize, produced: u64) -> Option<u64> {
            Some(list as u64 * 1_000_000 + produced + 1)
        }
    }

    /// The row-facts document over `d` from cursor 0, in `keys`' form, from
    /// a fresh memory.
    pub(crate) fn row_facts(
        d: &crate::Dissection,
        file: &[u8],
        map: Option<&crate::payload::formats::FormatMap<'_>>,
        declared: &str,
        keys: Keys,
    ) -> Vec<u8> {
        use crate::fields_json::{FieldsMemory, Heads, Since, Trees};
        type Write = fn(
            &crate::Dissection,
            &[u8],
            Option<&crate::payload::formats::FormatMap<'_>>,
            Option<&crate::e2e_plane::E2eTable>,
            &str,
            &dyn crate::fields_json::RowCoordinates,
            Since,
            &mut FieldsMemory,
            Option<&crate::Progress<'_>>,
            Heads,
        ) -> Option<Vec<u8>>;
        let write: Write = match keys {
            Keys::Text => crate::fields_json::fields_cbor_since_with_heads,
            Keys::Numbered => crate::fields_json::fields_numbered_cbor_since_with_heads,
        };
        write(
            d,
            file,
            map,
            None,
            declared,
            &Coordinates,
            Since {
                after_seq: 0,
                through_seq: u64::MAX,
            },
            &mut FieldsMemory::with_trees(Trees::Left),
            None,
            Heads::Every,
        )
        .expect("nothing stops the call")
    }

    /// THE WRITER'S NUMBERED FORM OF THE EVERY-PLANE CAPTURE is its text-key
    /// form once expanded, shorter, and leaves no key of its table as text
    /// under an array.
    #[test]
    fn the_every_plane_capture_numbered_expands_to_its_text_form() {
        let (d, file) =
            crate::census_json::fed_tests::every_plane_capture_with_file("demo/temp", None, false);
        let mut map = crate::payload::formats::FormatMap::new();
        map.declare("demo/**=json").expect("a keyexpr pattern");
        let text = row_facts(&d, &file, Some(&map), "demo/**=json", Keys::Text);
        let numbered = row_facts(&d, &file, Some(&map), "demo/**=json", Keys::Numbered);
        let expanded = expand(&numbered, false);
        assert_eq!(expanded.document, text);
        assert!(
            numbered.len() < text.len(),
            "{} of {}",
            numbered.len(),
            text.len()
        );
        let left: Vec<&String> = expanded
            .text_keys
            .iter()
            .filter(|k| RowFactsKeys::number(k).is_some())
            .collect();
        assert!(
            left.is_empty(),
            "keys the table holds written as text: {left:?}"
        );
    }
}

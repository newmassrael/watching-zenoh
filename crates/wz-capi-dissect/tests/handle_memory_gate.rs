// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The memory gate (design D7): what a replayed capture's handle keeps per row.
//!
//! A consumer reported that a dissection handle held five to six times the
//! capture file it was opened from. A list of rows now keeps a packed entry per
//! message (about a dozen bytes, no wider than its values need) and reads its
//! bytes again from a source (the stream, or a unit log), so the handle's heap per
//! row is a small constant. Nothing but this keeps it
//! so: a change that stores a decoded message beside the entry again would pass
//! every behaviour test and bring the multiple back.
//!
//! The gate opens a capture through the C ABI the consumer uses, does what the
//! consumer does (read every row, take a field window, take the census), and
//! reads the handle two ways at two points: what the ALLOCATOR counted (the
//! strings the calls returned already given back), and what the handle REPORTS
//! of itself through `wz_dissect_live_memory`, the `memory` document. The points
//! are after the replay, which is the row structure (the entries, the units'
//! bytes the handle keeps, the index beside them), and after the reads, which
//! adds what the field walk and the census keep for the next call.
//!
//! Three things are held, each failing for a reason of its own:
//!
//! * the allocator's bytes per row, to a ceiling that is the measured value plus
//!   10%, for each transport and each replay door. The doors are separate cases
//!   because the owned door copies what it reads and the lent door keeps only
//!   where it is in the caller's file, and a stream list and a datagram list keep
//!   their rows in different places, so one figure cannot vouch for another. A
//!   ceiling that moved is a decision to be recorded where the measured value is,
//!   not a number to be raised until the test passes;
//! * the report against the allocator: the bytes per row the handle says it holds
//!   agree with the ones the allocator counted within 3%. This is what makes the
//!   report a measurement and not a belief, and it is what shows a structure that
//!   grows with the rows and that no one reported;
//! * the report's own figures per structure, which a failure prints, so a ceiling
//!   that was crossed names the structure that grew.
//!
//! It also fails when
//!
//! * the figure at twice the size exceeds the ceiling, which is what a cost
//!   growing faster than the row count looks like;
//! * closing the handle leaves bytes behind;
//! * the fixed part of an empty handle outgrows its bound.
//!
//! The judgment is in bytes, not time: a byte count does not move with the host.
//! The counter is per thread, so the test harness's own allocations on other
//! threads cannot disturb it; everything this reads runs on the calling thread.

use wz_test_panics as _;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::{c_char, c_int, CStr, CString};

use wz_capi_dissect::live::LiveDissection;
use wz_capi_dissect::{
    wz_dissect_live_census, wz_dissect_live_close, wz_dissect_live_drain,
    wz_dissect_live_field_values_since, wz_dissect_live_fields_since, wz_dissect_live_health,
    wz_dissect_live_memory, wz_dissect_live_open, wz_dissect_live_push,
    wz_dissect_live_row_facts_since, wz_dissect_live_selection_since,
    wz_dissect_live_session_table_since, wz_dissect_live_transfers_since, wz_dissect_pcap_replay,
    wz_dissect_pcap_replay_lent, wz_dissect_string_free, WzDissectLiveOptions, WzDissectRecord,
    WzDissectValueQuestion, WZ_DISSECT_LIMITS_LIVE_TAP, WZ_DISSECT_LIMITS_NONE, WZ_DISSECT_OK,
};
use wz_capture::fixtures::{
    chain_sequence_capture, declared_push_run_capture, large_message_stream_capture,
    push_run_capture, stream_chain_sequence_capture, turning_over_capture, RunTransport,
};
use wz_capture::segment_profile::synthetic;

/// The question the values door is asked: the whole payload, of every message.
const WHOLE_PAYLOAD: WzDissectValueQuestion = WzDissectValueQuestion {
    struct_size: core::mem::size_of::<WzDissectValueQuestion>(),
    path: c"$".as_ptr(),
    keyexpr: core::ptr::null(),
};

thread_local! {
    /// Bytes this thread has allocated and not yet freed. `const`-initialised, so
    /// reading it never allocates.
    static OUTSTANDING: Cell<isize> = const { Cell::new(0) };
    /// The most [`OUTSTANDING`] has been since [`peak_from_here`].
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

/// Count `by` more bytes outstanding, and the most there have been.
fn count(by: isize) {
    let _ = OUTSTANDING.try_with(|now| {
        now.set(now.get() + by);
        let _ = PEAK.try_with(|peak| peak.set(peak.get().max(now.get())));
    });
}

struct Counting;

// SAFETY: every call is forwarded to the system allocator unchanged; the counter
// only observes the sizes.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size as isize - layout.size() as isize);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn outstanding() -> isize {
    OUTSTANDING.with(Cell::get)
}

/// Begin the peak again at what is outstanding now.
fn peak_from_here() {
    PEAK.with(|peak| peak.set(outstanding()));
}

/// The handshake's four messages, which a capture of `pushes` messages also holds.
const HANDSHAKE_ROWS: usize = 4;

/// The size the gate measures at, and twice it for the growth.
const ROWS: usize = 20_000;

/// Rows a field window covers: what a consumer draws a page of.
const FIELD_WINDOW: u64 = 8192;

/// What an empty handle (a handshake and no pushes) may hold. Measured at about
/// 46 KiB first; the bound is what keeps a table sized for the largest capture out
/// of the handle every capture pays for.
///
/// It caught one on 2026-11-10. The selection door's kept planes (one selector's
/// folds, about 10.6 KB on an empty capture) took the tcp case to 65,502 B on
/// `pc2` and 68,958 B on hosted CI, and under them the row columns of the field
/// walk and the selection door each allocated a whole chunk for the handshake's
/// few rows: 8 KiB of digests and 2 KiB of words. The chunks now grow to the rows
/// written in them (`digest_column`'s `grow_to`), and the empty handle reads
/// 54,507, 54,155, 55,458 and 54,722 B on `pc2` (udp owned and lent, tcp owned
/// and lent). The bound did not move.
const FLOOR_BOUND: isize = 64 * 1024;

/// Which replay door opens the capture.
#[derive(Clone, Copy)]
enum Door {
    Owned,
    Lent,
}

/// One capture shape and door, with the ceilings its figures are held to.
///
/// Measured on the generator's fixture at 20 000 and 40 000 pushes (bytes per
/// row, above the empty handle's), each ceiling that value plus 10%, rounded up
/// to an even number:
///
/// | case        | after replay | after reads |
/// |-------------|--------------|-------------|
/// | udp owned   | 46.6         | 59.8        |
/// | udp lent    | 15.7         | 28.9        |
/// | tcp owned   | 61.3         | 82.2        |
/// | tcp lent    | 27.2         | 48.1        |
///
/// (While the selection door's planes kept the verdict of every row they took,
/// the reads were 72.8, 41.9, 95.3 and 61.2: 13 bytes a row for those planes,
/// for the one selector the reads ask under. The planes now give up a row's
/// verdict once its word is final and said, and a later call reads it from the
/// word the door remembers, so the reads are the figures measured before the
/// planes were kept, and so are the ceilings.)
///
/// (Before the entries and the run map were kept as packed columns, D10, these
/// were 82.0 and 95.9, 49.2 and 63.1, 130.4 and 152.2, 90.2 and 112.1: a row's
/// entry was 48 bytes of words and a run 40, most of them zeros.)
///
/// The reads are every field window to the end of the capture, the selection door
/// from the start and again from where it ended, then the census. They add 13 to
/// 21 bytes a row: 12 for what the census's selector said of the row (its
/// coordinate and the number of its answer, `verdict_column`), half a byte for
/// the word the selection door said (`word_column`), which is also what a later
/// call reads of a row whose word is final, so the planes the door keeps for its
/// selector hold no verdict of such a row, and, for a stream capture, 8 for the
/// digest of the row's text (`digest_column`). Before the first and the last two
/// were
/// columns the same reads cost 100 bytes a row (the verdict was a map entry
/// holding its own vector), about 40 more for the selection door's word, and on a
/// stream capture 49 for the digest, each a map entry. This gate first measured
/// 183, 150, 280 and 240 that way, before the selection door was in the reads.
///
/// The capture file is 90 (udp) and 104 (tcp) bytes per row, so the handle holds
/// 0.7 to 1.5 times the file after the reads on this fixture, whose packets are
/// the smallest a Push makes. A capture of larger messages shrinks the multiple,
/// because the per-row figures here do not grow with the payload.
struct Case {
    name: &'static str,
    transport: RunTransport,
    door: Door,
    after_replay_ceiling: f64,
    after_reads_ceiling: f64,
}

/// What one measurement found.
struct Measured {
    /// Rows the drain returned.
    rows: usize,
    /// Bytes the capture file is, for the report only.
    file_bytes: usize,
    /// Bytes the allocator counted the handle holding after the replay.
    after_replay: isize,
    /// Bytes the allocator counted after the consumer's reads, strings given back.
    after_reads: isize,
    /// What the handle reported of itself after the replay.
    reported_replay: usize,
    /// What the handle reported of itself after the reads.
    reported_reads: usize,
    /// The `memory` document after the reads, for a failure to print.
    document: String,
    /// Bytes left over after the handle was closed.
    leaked: isize,
}

fn blank() -> WzDissectRecord {
    WzDissectRecord {
        struct_size: core::mem::size_of::<WzDissectRecord>(),
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        ts_ns: 0,
        flow_id: 0,
        list_id: 0,
        anchor: 0,
        unit_len: 0,
        batch_index: 0,
        unit_offset: 0,
        direction: 0,
        anchor_space: 0,
        origin: 0,
        kind: 0,
        flags: 0,
    }
}

/// A returned string, copied out and given back. It is returned to be judged and
/// must be dropped before the count is taken: the document is the caller's
/// memory, and a count taken while it is alive would call it the handle's.
fn take_string(rc: c_int, out: *mut c_char, what: &str) -> String {
    assert_eq!(rc, WZ_DISSECT_OK, "{what} rc");
    assert!(!out.is_null(), "{what} returned no string");
    let text = unsafe { CStr::from_ptr(out) }
        .to_string_lossy()
        .into_owned();
    unsafe { wz_dissect_string_free(out) };
    text
}

/// The number that follows `key` in `text`.
fn number_after(text: &str, key: &str) -> usize {
    let at = text
        .find(key)
        .unwrap_or_else(|| panic!("the memory document has no {key}: {text}"))
        + key.len();
    text[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or_else(|_| panic!("{key} is not a number in {text}"))
}

/// What the handle says it holds, through the door a consumer uses. The document
/// is copied into `into` (made with room before the count began, so copying it
/// does not move the allocator's figure) and its string is given back.
fn report(handle: *const LiveDissection, into: &mut String) -> usize {
    let mut out: *mut c_char = core::ptr::null_mut();
    let rc = unsafe { wz_dissect_live_memory(handle, &mut out) };
    let text = take_string(rc, out, "memory");
    assert!(
        text.contains("\"scope\":\"rows\""),
        "the memory document does not say what it counts: {text}"
    );
    into.clear();
    into.push_str(&text);
    number_after(&text, "\"total\":")
}

fn measure(pushes: usize, transport: RunTransport, door: Door) -> Measured {
    let file = push_run_capture(pushes, transport);
    // The consumer's own buffer, sized before the count starts: it is the caller's
    // memory and not the handle's.
    let cap = pushes + HANDSHAKE_ROWS + 8;
    let mut buffer = vec![blank(); cap];
    // Room for the document the report copies, for the same reason.
    let mut scratch = String::with_capacity(2048);

    let base = outstanding();
    let mut handle: *mut LiveDissection = core::ptr::null_mut();
    let rc = unsafe {
        match door {
            Door::Owned => wz_dissect_pcap_replay(
                file.as_ptr(),
                file.len(),
                WZ_DISSECT_LIMITS_NONE,
                &mut handle,
            ),
            // `file` stays alive until after the handle is closed below.
            Door::Lent => wz_dissect_pcap_replay_lent(
                file.as_ptr(),
                file.len(),
                WZ_DISSECT_LIMITS_NONE,
                &mut handle,
            ),
        }
    };
    assert_eq!(rc, WZ_DISSECT_OK, "replay rc");
    assert!(!handle.is_null(), "replay returned no handle");
    let after_replay = outstanding() - base;
    let reported_replay = report(handle, &mut scratch);

    let mut written = usize::MAX;
    let rc = unsafe { wz_dissect_live_drain(handle, buffer.as_mut_ptr(), cap, &mut written) };
    assert_eq!(rc, WZ_DISSECT_OK, "drain rc");

    // The field documents, a window at a time to the end of the capture, which is
    // how a consumer that shows every row reads them. What the walk keeps for the
    // rows it has written grows with how far this goes, so a gate that read the
    // first window alone would measure a structure that has not grown yet.
    let last = (pushes + HANDSHAKE_ROWS) as u64;
    let mut after = 0u64;
    let mut windows = 0;
    while after < last {
        let mut out: *mut c_char = core::ptr::null_mut();
        let rc = unsafe {
            wz_dissect_live_fields_since(
                handle,
                core::ptr::null(),
                0,
                c"".as_ptr(),
                after,
                FIELD_WINDOW,
                &mut out,
            )
        };
        // The document is the caller's memory and is gone with this iteration.
        let through =
            number_after(&take_string(rc, out, "fields window"), "\"through_seq\":") as u64;
        assert!(
            through > after,
            "the field window made no progress at {after}: it says it ends at {through}"
        );
        after = through;
        windows += 1;
        assert!(
            windows <= pushes / 1000 + 8,
            "the windows did not reach the end"
        );
    }

    // The selection door, from the start and then from where that ended, so the
    // word it said of each row is kept and then compared with the next.
    let mut cursor = 0u64;
    for _ in 0..2 {
        let mut out: *mut c_char = core::ptr::null_mut();
        let rc = unsafe {
            wz_dissect_live_selection_since(
                handle,
                core::ptr::null(),
                c"kind == put".as_ptr(),
                cursor,
                &mut out,
            )
        };
        cursor = number_after(&take_string(rc, out, "selection"), "\"through_seq\":") as u64;
    }

    let mut out: *mut c_char = core::ptr::null_mut();
    let rc = unsafe { wz_dissect_live_census(handle, c"".as_ptr(), &mut out) };
    {
        let census = take_string(rc, out, "census");
        // The population the figures divide by: every push must have been read as
        // a message. A capture whose batches halt keeps rows that are not
        // messages, and the heap per such row says nothing about the rows of a
        // capture that decodes (the first fixture of this gate was one, and its
        // figures were the cost of rows that were never read).
        assert!(
            census.contains("\"halted_batches\":0,") && census.contains("\"unparsed_bytes\":0"),
            "the fixture's batches did not all parse: {}",
            &census[..census.len().min(400)]
        );
        if pushes > 0 {
            assert!(
                !census.contains("\"keyexprs\":{\"rows\":[],"),
                "the census saw no keyexpr, so no push was read as a message"
            );
        }
    }

    let after_reads = outstanding() - base;
    let reported_reads = report(handle, &mut scratch);
    unsafe { wz_dissect_live_close(handle) };
    let leaked = outstanding() - base;

    Measured {
        rows: written,
        file_bytes: file.len(),
        after_replay,
        after_reads,
        reported_replay,
        reported_reads,
        document: scratch,
        leaked,
    }
}

fn gate(case: &Case) {
    let name = case.name;
    let floor = measure(0, case.transport, case.door);
    assert!(
        floor.after_reads <= FLOOR_BOUND,
        "{name}: an empty handle holds {} B, over the bound of {FLOOR_BOUND}",
        floor.after_reads
    );
    assert_eq!(
        floor.leaked, 0,
        "{name}: closing an empty handle left {} byte(s) behind",
        floor.leaked
    );

    let mut measured: Vec<Measured> = Vec::new();
    for pushes in [ROWS, 2 * ROWS] {
        let m = measure(pushes, case.transport, case.door);
        assert_eq!(
            m.rows,
            pushes + HANDSHAKE_ROWS,
            "{name}: the drain must return every row, or the figures below divide by a \
             population that is not the capture's"
        );
        assert_eq!(
            m.leaked, 0,
            "{name}: closing the handle left {} byte(s) behind",
            m.leaked
        );
        let rows = m.rows as f64;
        let per_row = |bytes: isize, floor: isize| (bytes - floor) as f64 / rows;
        let replay = per_row(m.after_replay, floor.after_replay);
        let reads = per_row(m.after_reads, floor.after_reads);
        let reported_replay = (m.reported_replay as f64 - floor.reported_replay as f64) / rows;
        let reported_reads = (m.reported_reads as f64 - floor.reported_reads as f64) / rows;
        eprintln!(
            "{name}: {} rows, file {:.2} B/row; allocator {replay:.2} then {reads:.2} B/row, \
             handle reports {reported_replay:.2} then {reported_reads:.2} B/row",
            m.rows,
            m.file_bytes as f64 / rows,
        );
        assert!(
            replay <= case.after_replay_ceiling,
            "{name}: the handle holds {replay:.2} B per row after the replay at {} rows, \
             over the ceiling of {}: the row structure grew. It reports {}",
            m.rows,
            case.after_replay_ceiling,
            m.document
        );
        assert!(
            reads <= case.after_reads_ceiling,
            "{name}: the handle holds {reads:.2} B per row after the reads at {} rows, \
             over the ceiling of {}: what the field walk or the census keeps grew. It \
             reports {}",
            m.rows,
            case.after_reads_ceiling,
            m.document
        );
        measured.push(m);
    }

    // Exact: the bytes the handle holds more of at twice the rows are the bytes it
    // reports holding more of, to the byte. The report counts buffers by capacity
    // and holds no model, so a byte of difference is a structure that follows the
    // rows and is left out. It is the slope between two captures and not the
    // distance from an empty handle, because what follows the count of distinct
    // things (the first keyexpr's table, the first node's) is outside the
    // report's `rows` scope, is the same at both sizes, and an empty handle has
    // not made it yet.
    let [small, large] = &measured[..] else {
        unreachable!("two sizes were measured")
    };
    for (stage, held, reported) in [
        (
            "replay",
            large.after_replay - small.after_replay,
            large.reported_replay as isize - small.reported_replay as isize,
        ),
        (
            "reads",
            large.after_reads - small.after_reads,
            large.reported_reads as isize - small.reported_reads as isize,
        ),
    ] {
        assert_eq!(
            held,
            reported,
            "{name}: from {} rows to {} the handle held {held} B more after the {stage} and \
             reports {reported} more ({} B per row): a structure that follows the rows is \
             unreported. It reports {} then {}",
            small.rows,
            large.rows,
            (held - reported) as f64 / (large.rows - small.rows) as f64,
            small.document,
            large.document
        );
    }
}

#[test]
fn a_datagram_capture_s_handle_holds_a_constant_per_row() {
    gate(&Case {
        name: "udp owned",
        transport: RunTransport::Datagram,
        door: Door::Owned,
        after_replay_ceiling: 52.0,
        after_reads_ceiling: 66.0,
    });
}

#[test]
fn a_lent_datagram_capture_s_handle_holds_a_constant_per_row() {
    gate(&Case {
        name: "udp lent",
        transport: RunTransport::Datagram,
        door: Door::Lent,
        after_replay_ceiling: 18.0,
        after_reads_ceiling: 32.0,
    });
}

#[test]
fn a_stream_capture_s_handle_holds_a_constant_per_row() {
    gate(&Case {
        name: "tcp owned",
        transport: RunTransport::Stream,
        door: Door::Owned,
        after_replay_ceiling: 68.0,
        after_reads_ceiling: 92.0,
    });
}

#[test]
fn a_lent_stream_capture_s_handle_holds_a_constant_per_row() {
    gate(&Case {
        name: "tcp lent",
        transport: RunTransport::Stream,
        door: Door::Lent,
        after_replay_ceiling: 30.0,
        after_reads_ceiling: 54.0,
    });
}

/// One message of the large-message flow: past what a batch holds many times over.
const LARGE: usize = 2_000_000;

/// The flow a live tap reads of a publisher of [`LARGE`] messages, a packet at a
/// time, so the test holds one message's packets and not the flow's.
///
/// The fixture's first messages are pushed as they are; every later one is the last
/// of them moved on, its fragments' sequence numbers and its segments' byte
/// positions, the two things of a packet that say where in the flow it is.
struct LargeFlow {
    head: Vec<Vec<u8>>,
    message: Vec<Vec<u8>>,
    /// The bytes of the stream one message takes.
    stream_bytes: u32,
    /// The fragments one message takes.
    pieces: u32,
}

/// The messages the fixture makes whole: enough that the last one's sequence
/// numbers take two bytes, as every later one's do.
const HEAD_MESSAGES: usize = 5;
/// Where a packet's TCP sequence number is, after Ethernet and IPv4.
const SEQ_AT: usize = 14 + 20 + 4;
/// Where a segment's bytes begin.
const UNIT_AT: usize = 14 + 20 + 20;
/// Where a fragment's sequence number is: after the unit's length and the header.
const SN_AT: usize = UNIT_AT + 2 + 1;

impl LargeFlow {
    fn new() -> Self {
        let file = large_message_stream_capture(HEAD_MESSAGES, LARGE);
        let mut packets = Vec::new();
        let mut at = 24;
        while at < file.len() {
            let len = u32::from_le_bytes(file[at + 8..at + 12].try_into().unwrap()) as usize;
            packets.push(file[at + 16..at + 16 + len].to_vec());
            at += 16 + len;
        }
        let pieces = (packets.len() - HANDSHAKE_ROWS) / HEAD_MESSAGES;
        let message = packets[packets.len() - pieces..].to_vec();
        let stream_bytes = message.iter().map(|p| (p.len() - UNIT_AT) as u32).sum();
        Self {
            head: packets,
            message,
            stream_bytes,
            pieces: pieces as u32,
        }
    }

    /// Push message `k`; the first `HEAD_MESSAGES` go in with the handshake at 0.
    fn push(&mut self, handle: *mut LiveDissection, k: usize) {
        let ts = |k: usize| 1_000_000_000 + k as u64 * 100_000_000;
        if k == 0 {
            for packet in &self.head {
                push_packet(handle, ts(0), packet);
            }
            return;
        }
        for packet in &mut self.message {
            let seq = u32::from_be_bytes(packet[SEQ_AT..SEQ_AT + 4].try_into().unwrap());
            packet[SEQ_AT..SEQ_AT + 4]
                .copy_from_slice(&seq.wrapping_add(self.stream_bytes).to_be_bytes());
            let sn = u32::from(packet[SN_AT] & 0x7f) | (u32::from(packet[SN_AT + 1]) << 7);
            let sn = sn + self.pieces;
            assert!(sn < 1 << 14, "the sequence number outgrew its two bytes");
            packet[SN_AT] = (sn & 0x7f) as u8 | 0x80;
            packet[SN_AT + 1] = (sn >> 7) as u8;
            push_packet(handle, ts(k), packet);
        }
    }
}

fn push_packet(handle: *mut LiveDissection, ts_ns: u64, packet: &[u8]) {
    let rc = unsafe { wz_dissect_live_push(handle, 1, ts_ns, packet.as_ptr(), packet.len()) };
    assert_eq!(rc, WZ_DISSECT_OK, "push rc");
}

/// What a live handle holds of the large-message flow, a reader reading as it grows.
struct Held {
    /// Records drained: one a fragment.
    records: usize,
    /// Values read, one a message.
    values: usize,
    /// Bytes the allocator counted when the last message was read.
    now: isize,
    /// The most it counted at any point, the documents and buffers of the calls in it.
    peak: isize,
    /// The `total` of the handle's own report.
    reported: usize,
}

/// Open a live tap whose chains admit a [`LARGE`] message, push `messages` of them ten a
/// second and, after each, ask what a viewer asks: the new records, the word of a selector on
/// each new row, the facts of the new rows and one field of the new samples.
///
/// `ceiling` is the most bytes of bodies the handle may keep.
fn hold(messages: usize, ceiling: usize) -> Held {
    let mut flow = LargeFlow::new();
    let mut records = vec![blank(); 4096];
    let mut facts: Vec<u8> = Vec::with_capacity(16 * LARGE * HEAD_MESSAGES);
    let mut scratch = String::with_capacity(2048);
    let options = WzDissectLiveOptions {
        limits: WZ_DISSECT_LIMITS_LIVE_TAP,
        chain_bytes: 2 * LARGE as u64,
        stream_bytes_total: ceiling as u64,
        ..WzDissectLiveOptions::ZERO
    };
    let base = outstanding();
    peak_from_here();
    let mut handle: *mut LiveDissection = core::ptr::null_mut();
    let rc = unsafe { wz_dissect_live_open(&options, &mut handle) };
    assert_eq!(rc, WZ_DISSECT_OK, "open rc");
    let declarations = c"large/**=text";
    let (mut drained, mut values) = (0, 0);
    let (mut selected, mut valued) = (0u64, 0u64);
    for k in 0..=messages - HEAD_MESSAGES {
        flow.push(handle, k);
        let mut written = 0;
        let rc = unsafe { wz_dissect_live_drain(handle, records.as_mut_ptr(), 4096, &mut written) };
        assert_eq!(rc, WZ_DISSECT_OK, "drain rc");
        drained += written;
        let mut needed = 0;
        let rc = unsafe {
            wz_dissect_live_row_facts_since(
                handle,
                core::ptr::null(),
                0,
                declarations.as_ptr(),
                selected,
                0,
                0,
                0,
                facts.as_mut_ptr(),
                facts.capacity(),
                &mut needed,
            )
        };
        assert_eq!(rc, WZ_DISSECT_OK, "row facts rc");
        assert!(needed <= facts.capacity(), "the facts take {needed} B");
        let mut out: *mut c_char = core::ptr::null_mut();
        let rc = unsafe {
            wz_dissect_live_selection_since(
                handle,
                core::ptr::null(),
                c"kind == put".as_ptr(),
                selected,
                &mut out,
            )
        };
        selected = number_after(&take_string(rc, out, "selection"), "\"through_seq\":") as u64;
        let mut out: *mut c_char = core::ptr::null_mut();
        let rc = unsafe {
            wz_dissect_live_field_values_since(
                handle,
                declarations.as_ptr(),
                c"".as_ptr(),
                &WHOLE_PAYLOAD,
                1,
                0,
                valued,
                0,
                &mut out,
            )
        };
        let text = take_string(rc, out, "values");
        valued = number_after(&text, "\"through_seq\":") as u64;
        values += text.matches("\"state\":\"decoded\"").count();
    }
    let (now, peak) = (outstanding() - base, PEAK.with(Cell::get) - base);
    let reported = report(handle, &mut scratch);
    unsafe { wz_dissect_live_close(handle) };
    // Counted before the line below: a test's captured output is allocated on its thread.
    let left = outstanding() - base;
    eprintln!("{messages} messages of {LARGE} B: {now} B held, {peak} B at most, {scratch}");
    assert_eq!(left, 0, "bytes left after the close");
    Held {
        records: drained,
        values,
        now,
        peak,
        reported,
    }
}

/// A ceiling six messages fill: the `HEAD_MESSAGES` pushed before the first read fit it, and a
/// run of a few more is a run past it.
const CEILING: usize = 12 * 1024 * 1024;
/// The byte ceiling of the live tap's preset (`DissectionLimits::for_live_tap`).
const LIVE_TAP_BYTES: usize = 80 * 1024 * 1024;

/// What a live handle may hold beside the bodies: a message being joined, and one a reader's
/// next call passes. A third is a copy held where no ceiling sees it.
const LARGE_BESIDE: isize = 2 * LARGE as isize + LARGE as isize / 2;

/// A tap of large messages holds what its ceiling says, however long it runs and whatever its
/// reader asks as it grows, and says so itself.
#[test]
fn a_live_handle_over_large_messages_holds_its_ceiling() {
    let (small, large) = (hold(10, CEILING), hold(20, CEILING));
    for (messages, held) in [(10, &small), (20, &large)] {
        assert_eq!(held.values, messages, "every message was read whole, once");
        assert!(held.records > messages, "{} records", held.records);
        assert!(
            held.now <= CEILING as isize + LARGE_BESIDE,
            "{messages} messages: {} B held over a ceiling of {CEILING}",
            held.now
        );
        assert!(
            held.now - held.reported as isize <= LARGE_BESIDE,
            "{messages} messages: {} B held and {} reported",
            held.now,
            held.reported
        );
    }
    assert!(
        large.peak - small.peak < LARGE as isize,
        "twice the messages take {} B more at their most",
        large.peak - small.peak
    );
}

/// The flow of a long run, some 900 MB, under the preset's own ceiling: for a measurement by
/// hand, which takes minutes and asserts nothing the shorter runs do not.
#[test]
#[ignore = "a measurement by hand of a 900 MB flow"]
fn a_long_run_of_large_messages_measured() {
    let held = hold(450, LIVE_TAP_BYTES);
    assert!(
        held.now <= LIVE_TAP_BYTES as isize + LARGE_BESIDE,
        "{} B",
        held.now
    );
}

/// The rows a flow keeps in the runs past the ceiling.
const KEPT: u64 = 1_000;

/// One thing a reader asks of a tap as it grows: the document of the rows after a
/// cursor, or of the whole, which the caller gives back.
type Ask = unsafe fn(*mut LiveDissection, &CStr, u64, &mut *mut c_char) -> c_int;

/// A frame profile whose counter the end-to-end judge follows from sample to sample.
const FRAMES: &str = concat!(
    r#"{"name":"demo-frame","fields":[{"name":"crc","bytes":4},{"name":"length","bytes":2},"#,
    r#"{"name":"counter","bytes":2}],"crc":{"field":"crc","width":32,"poly":"0xF4ACFB13","#,
    r#""init":"0xFFFFFFFF","refin":true,"refout":true,"xorout":"0xFFFFFFFF","#,
    r#""cover":["length","counter","@payload"]},"length":{"field":"length","counts":"frame"},"#,
    r#""counter":{"field":"counter","max_gap":10,"timeout_ms":1000}}"#
);

/// Every kind of rule whose reading of a payload depends on the ones before it, and a rule
/// for every key.
fn run_rules() -> CString {
    let split = synthetic::PROFILE;
    CString::new(format!(
        "#demo-split={split}\n#demo-frame={FRAMES}\nframe/**=demo-frame\n**=demo-split\n**=text"
    ))
    .expect("no NUL")
}

/// What a round publishes beside its own: a message in two pieces.
fn pieces(round: usize) -> Vec<(&'static str, Vec<u8>)> {
    let half = |at: u32| synthetic::piece(1, round as u8, 16, at, b"12345678");
    vec![("split/large", half(0)), ("split/large", half(8))]
}

/// And a counted frame.
fn counted(round: usize) -> Vec<(&'static str, Vec<u8>)> {
    let mut frame = vec![0u8; 4];
    frame.extend_from_slice(&12u16.to_be_bytes());
    frame.extend_from_slice(&(round as u16).to_be_bytes());
    frame.extend_from_slice(b"body");
    vec![("frame/one", frame)]
}

unsafe fn ask_values(
    h: *mut LiveDissection,
    rules: &CStr,
    after: u64,
    out: &mut *mut c_char,
) -> c_int {
    unsafe {
        wz_dissect_live_field_values_since(
            h,
            rules.as_ptr(),
            c"kind == put".as_ptr(),
            &WHOLE_PAYLOAD,
            1,
            0,
            after,
            0,
            out,
        )
    }
}

unsafe fn ask_fields(
    h: *mut LiveDissection,
    rules: &CStr,
    after: u64,
    out: &mut *mut c_char,
) -> c_int {
    unsafe { wz_dissect_live_fields_since(h, core::ptr::null(), 0, rules.as_ptr(), after, 0, out) }
}

unsafe fn ask_selection(
    h: *mut LiveDissection,
    rules: &CStr,
    after: u64,
    out: &mut *mut c_char,
) -> c_int {
    unsafe {
        wz_dissect_live_selection_since(h, rules.as_ptr(), c"kind == put".as_ptr(), after, out)
    }
}

unsafe fn ask_census(h: *mut LiveDissection, _: &CStr, _: u64, out: &mut *mut c_char) -> c_int {
    unsafe { wz_dissect_live_census(h, c"".as_ptr(), out) }
}

unsafe fn ask_sessions(
    h: *mut LiveDissection,
    _: &CStr,
    after: u64,
    out: &mut *mut c_char,
) -> c_int {
    unsafe { wz_dissect_live_session_table_since(h, after, out) }
}

unsafe fn ask_transfers(
    h: *mut LiveDissection,
    rules: &CStr,
    after: u64,
    out: &mut *mut c_char,
) -> c_int {
    unsafe { wz_dissect_live_transfers_since(h, rules.as_ptr(), after, out) }
}

unsafe fn ask_health(h: *mut LiveDissection, _: &CStr, _: u64, out: &mut *mut c_char) -> c_int {
    unsafe { wz_dissect_live_health(h, out) }
}

const DOORS: [(&str, Ask); 7] = [
    ("values", ask_values),
    ("fields", ask_fields),
    ("selection", ask_selection),
    ("census", ask_census),
    ("sessions", ask_sessions),
    ("transfers", ask_transfers),
    ("health", ask_health),
];

/// The most a tap that keeps [`KEPT`] rows held, asked by `doors` every hundred packets, in
/// each of `spans` of the packets of `file`, with the report it made of itself at that point.
fn held_along(
    file: &[u8],
    doors: &[(&str, Ask)],
    spans: &[core::ops::Range<usize>],
) -> Vec<(isize, String)> {
    let options = WzDissectLiveOptions {
        limits: WZ_DISSECT_LIMITS_LIVE_TAP,
        frames_per_flow: KEPT,
        ..WzDissectLiveOptions::ZERO
    };
    let rules = run_rules();
    let mut records = vec![blank(); 4096];
    let mut held: Vec<(isize, String)> = spans
        .iter()
        .map(|_| (0, String::with_capacity(4096)))
        .collect();
    let mut cursors = vec![0u64; doors.len()];
    let base = outstanding();
    let mut handle: *mut LiveDissection = core::ptr::null_mut();
    let rc = unsafe { wz_dissect_live_open(&options, &mut handle) };
    assert_eq!(rc, WZ_DISSECT_OK, "open rc");
    let (mut at, mut packets) = (24, 0usize);
    while at < file.len() {
        let len = u32::from_le_bytes(file[at + 8..at + 12].try_into().unwrap()) as usize;
        push_packet(
            handle,
            packets as u64 * 100_000,
            &file[at + 16..at + 16 + len],
        );
        at += 16 + len;
        packets += 1;
        if packets % 100 != 0 {
            continue;
        }
        let mut written = 0;
        let rc = unsafe { wz_dissect_live_drain(handle, records.as_mut_ptr(), 4096, &mut written) };
        assert_eq!(rc, WZ_DISSECT_OK, "drain rc");
        for ((name, ask), cursor) in doors.iter().zip(&mut cursors) {
            let mut out: *mut c_char = core::ptr::null_mut();
            let rc = unsafe { ask(handle, &rules, *cursor, &mut out) };
            let doc = take_string(rc, out, name);
            if doc.contains("\"through_seq\":") {
                *cursor = number_after(&doc, "\"through_seq\":") as u64;
            }
        }
        let now = outstanding() - base;
        for (span, held) in spans.iter().zip(&mut held) {
            if span.contains(&packets) && now > held.0 {
                held.0 = now;
                report(handle, &mut held.1);
            }
        }
    }
    unsafe { wz_dissect_live_close(handle) };
    let last = spans.last().expect("a span");
    assert!(
        last.contains(&packets) && last.end - packets < 100,
        "the spans cover the {packets} packets"
    );
    held
}

/// Packets a tap at its ceiling has taken at the first of the points it is measured at; the
/// others are at twice and at four times as many.
const FIRST: usize = 6_000;

/// The most packets of a flow of the growth tests below.
const LAST: usize = 4 * FIRST;

/// All the traffic that makes a reader keep something beside the rows, together.
fn all_of_them(packets: usize) -> Vec<u8> {
    turning_over_capture((packets - HANDSHAKE_ROWS) / 8, true, true, &|round| {
        [pieces(round), counted(round)].concat()
    })
}

/// Asserts that no door holds more over `file`, which is four times `first` packets, for the
/// packets doubled the last time.
///
/// A tap at its row ceiling holds what it held, however long it runs, whichever door asks and
/// whatever the traffic makes it keep beside the rows. The most held since the half is
/// compared and not two moments, because the buffers turn over a chunk at a time and the
/// tables give up what no row held needs when they have doubled; and the packets are doubled
/// twice, because what follows the capture adds twice as much the second time and what fills
/// a buffer does not.
fn assert_no_growth(first: usize, flow: &str, file: &[u8]) {
    let grew = growth_of(first, flow, file);
    assert!(grew.is_empty(), "{}", grew.join("\n"));
}

#[test]
fn a_tap_at_its_row_ceiling_stops_growing_over_samples() {
    let file = declared_push_run_capture("gate/row", LAST - HANDSHAKE_ROWS - 1, 16);
    assert_no_growth(FIRST, "samples", &file);
}

#[test]
fn a_tap_at_its_row_ceiling_stops_growing_over_datagram_chains() {
    let file = chain_sequence_capture((LAST - HANDSHAKE_ROWS) / 2);
    assert_no_growth(FIRST, "datagram chains", &file);
}

#[test]
fn a_tap_at_its_row_ceiling_stops_growing_over_stream_chains() {
    let file = stream_chain_sequence_capture((LAST - HANDSHAKE_ROWS) / 2);
    assert_no_growth(FIRST, "stream chains", &file);
}

#[test]
fn a_tap_at_its_row_ceiling_stops_growing_over_keys_declared_again() {
    let file = turning_over_capture((LAST - HANDSHAKE_ROWS) / 2, true, false, &|_| Vec::new());
    assert_no_growth(FIRST, "keys", &file);
}

#[test]
fn a_tap_at_its_row_ceiling_stops_growing_over_queries() {
    let file = turning_over_capture((LAST - HANDSHAKE_ROWS) / 3, false, true, &|_| Vec::new());
    assert_no_growth(FIRST, "queries", &file);
}

#[test]
fn a_tap_at_its_row_ceiling_stops_growing_over_transfer_pieces() {
    let file = turning_over_capture((LAST - HANDSHAKE_ROWS) / 2, false, false, &pieces);
    assert_no_growth(FIRST, "pieces", &file);
}

#[test]
fn a_tap_at_its_row_ceiling_stops_growing_over_counted_frames() {
    let file = turning_over_capture(LAST - HANDSHAKE_ROWS, false, false, &counted);
    assert_no_growth(FIRST, "frames", &file);
}

#[test]
fn a_tap_at_its_row_ceiling_stops_growing_over_all_traffic_together() {
    assert_no_growth(FIRST, "all of them", &all_of_them(LAST));
}

/// The same over eight times as many packets, of all the traffic together: whether what still
/// moves at the last doubling above is a table turning over or one that grows.
#[test]
#[ignore = "a measurement by hand of 192,000 packets"]
fn a_tap_at_its_row_ceiling_measured_over_a_long_run() {
    assert_no_growth(8 * FIRST, "all of them", &all_of_them(8 * LAST));
}

/// The doors, each alone and then all of them, that held more over `file` for the packets
/// doubled the last time than a buffer's chunk and a byte for each packet of the doubling.
fn growth_of(first: usize, flow: &str, file: &[u8]) -> Vec<String> {
    let spans = [first, 2 * first, 4 * first].map(|end| end / 2..end + 1);
    let allowed = 32_768 + 2 * first as isize;
    let mut grew = Vec::new();
    for at in 0..=DOORS.len() {
        let (name, doors) = match DOORS.get(at) {
            Some(door) => (door.0, core::slice::from_ref(door)),
            None => ("every door", &DOORS[..]),
        };
        let held = held_along(file, doors, &spans);
        let more = [held[1].0 - held[0].0, held[2].0 - held[1].0];
        eprintln!(
            "GROWTH {flow}, {name}: {} B at most, {} more at twice, {} more at four times",
            held[0].0, more[0], more[1]
        );
        if more[1] > allowed {
            grew.push(format!(
                "{flow}, {name}: {more:?} B more\n  {}\n  {}",
                held[1].1, held[2].1
            ));
        }
    }
    grew
}

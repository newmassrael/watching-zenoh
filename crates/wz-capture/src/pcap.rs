// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Classic libpcap (`.pcap`) file reading.
//!
//! The format is a 24-byte file header followed by per-packet
//! `[16-byte record header][captured bytes]`. Four magic values are in
//! circulation and all four are accepted here, because a capture handed to a
//! dissector was written by whatever tool the reporter had:
//!
//! | magic        | byte order | timestamp unit |
//! |--------------|------------|----------------|
//! | `0xa1b2c3d4` | native     | microseconds   |
//! | `0xd4c3b2a1` | swapped    | microseconds   |
//! | `0xa1b23c4d` | native     | nanoseconds    |
//! | `0x4d3cb2a1` | swapped    | nanoseconds    |
//!
//! (`pcap-savefile(5)`; the nanosecond magics are the `0x3c4d` variant
//! libpcap 1.5 introduced.)
//!
//! **pcapng is not read here** — it is read by [`crate::pcapng`] (R311y605),
//! because it is a different, block-structured format whose byte order, link
//! type and timestamp resolution are all per-SECTION or per-INTERFACE rather
//! than per-file. Accepting its magic while parsing it as classic pcap would
//! produce confident nonsense, so [`PcapError::LooksLikePcapNg`] still names it
//! explicitly here and the failure stays legible rather than "bad magic".
//! [`crate::Dissection::from_capture`] is the entry point that dispatches
//! between the two on the magic.
//!
//! # Several files joined end to end
//!
//! `tcpdump -C` and `-G` write one capture as a sequence of files, each a
//! whole classic pcap with its own file header, and joining them with `cat`
//! gives one byte stream. The walk reads that stream as one capture: a FILE
//! HEADER where a record header would begin opens the next SECTION, as a
//! Section Header Block opens the next section of a pcapng, and every reader
//! of this format gets it from the one walk ([`PcapCursor`]). A section has
//! its own byte order, timestamp unit, link type and snaplen (which this
//! reader does not use), and a packet is read under its own section's
//! header; [`Packet::section`] says which. Packet numbers run on across
//! sections.
//!
//! ## What tells a file header from a record header
//!
//! The sixteen bytes at a record boundary open a file header when all three
//! hold:
//!
//! 1. the first four are one of the four magics above, as stored;
//! 2. the next four are version 2.4, in the byte order that magic declares;
//! 3. the next eight, `thiszone` and `sigfigs`, are zero.
//!
//! Read as a record header in the current section's byte order, the same
//! sixteen bytes would be a record of `incl_len` = `thiszone` = 0 bytes
//! captured that had `orig_len` = `sigfigs` = 0 bytes on the wire, stamped
//! with the magic as `ts_sec` and the version as `ts_frac`. The walk would
//! then read the snaplen and the link type as the next record's `ts_sec` and
//! `ts_frac`, and the first real record's `ts_sec` (some 1.7e9) as its
//! `incl_len`, a length no file holds: that is where it used to stop.
//!
//! So a record is taken for a file header only when it is a record of a
//! packet that had no bytes on the wire, which no capture tool writes, AND
//! its time is one of eight. In a little-endian section `ts_sec` is
//! `0xa1b2c3d4` (2055-12-19T16:41:56Z) or `0xa1b23c4d` (2055-12-19T07:03:41Z)
//! with `ts_frac` 262 146, or `0xd4c3b2a1` (2083-02-11T18:10:41Z) or
//! `0x4d3cb2a1` (2011-01-23T22:58:41Z) with `ts_frac` 67 109 376; in a
//! big-endian one the same four seconds pair with 131 076 and 33 555 456. The
//! one instant in the past has a fraction only a nanosecond section can hold.
//!
//! What the third condition costs: the format asks writers for zero in
//! `thiszone` and `sigfigs` and readers to ignore them, and an old writer
//! that put something else there is not recognised when its file follows
//! another. Its header is then read as a record, as it was before this rule
//! existed. The FIRST header of the bytes is read on its magic alone, as
//! always.
//!
//! ## A pcapng after a classic pcap is refused
//!
//! `0A 0D 0D 0A` at a record boundary with a pcapng byte-order magic eight
//! bytes on is [`PcapError::PcapngAfterPcap`]. As a record header that is a
//! `ts_sec` of 1975-05-06 with an `incl_len` of `0x1A2B3C4D` or `0x4D3C2B1A`
//! (439 041 101 or 1 295 788 826 bytes), far past the 262 144 bytes libpcap's
//! largest snaplen allows, so no record a capture tool wrote is refused by it.
//! [`crate::pcapng`] refuses the mirror case, a classic file header after a
//! pcapng section, as [`crate::pcapng::PcapngError::PcapAfterPcapng`].
//!
//! Refused rather than read on, because no tool writes such bytes: tcpdump's
//! rotation writes classic pcap throughout and dumpcap's ring buffer writes
//! pcapng throughout, so a stream that changes format is two captures joined
//! by hand. Reading it would have each whole-buffer reader of one format
//! ([`parse`], [`crate::pcapng::parse`]) hand the rest of the buffer to the
//! other. A capture that really is several containers, of either format, is
//! read one container at a time through
//! [`crate::CaptureCursor::next_container`].

use alloc::vec::Vec;
use core::ops::ControlFlow;

/// Classic pcap file-header length.
const FILE_HEADER_LEN: usize = 24;
/// Per-packet record-header length.
const RECORD_HEADER_LEN: usize = 16;

/// pcapng's Section Header Block type, the first four bytes of any pcapng
/// file. Recognised only to produce a better error.
const PCAPNG_SHB: u32 = 0x0A0D_0D0A;

/// What went wrong reading a capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcapError {
    /// Fewer than `FILE_HEADER_LEN` bytes.
    TruncatedFileHeader,
    /// The magic matched none of the four classic variants.
    BadMagic(u32),
    /// The file is pcapng, which this reader does not parse.
    LooksLikePcapNg,
    /// A record header ran past the end of the file.
    TruncatedRecordHeader {
        /// Index of the record that could not be read.
        index: usize,
    },
    /// A pcapng Section Header Block where a record header would begin: a
    /// pcapng joined after a classic pcap, which this reader refuses (see the
    /// module documentation for why, and for what tells the two apart).
    PcapngAfterPcap {
        /// Where the Section Header Block begins.
        offset: usize,
    },
    /// A record's captured length ran past the end of the file.
    TruncatedRecord {
        /// Index of the record that could not be read.
        index: usize,
        /// The captured length the header claimed.
        claimed: usize,
        /// How many bytes were actually left.
        available: usize,
    },
}

/// Timestamp resolution declared by the file magic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimestampUnit {
    /// `0xa1b2c3d4` family.
    Microseconds,
    /// `0xa1b23c4d` family.
    Nanoseconds,
}

impl TimestampUnit {
    /// The resolution of the clock the unit is: what a packet's instant is
    /// compared at ([`crate::capture_time`]).
    pub fn resolution(self) -> crate::capture_time::TsResolution {
        match self {
            Self::Microseconds => crate::capture_time::TsResolution::MICROS,
            Self::Nanoseconds => crate::capture_time::TsResolution::NANOS,
        }
    }
}

/// One captured packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    /// Zero-based index in the file — the anchor a decoded message is
    /// ultimately reported against.
    pub index: usize,
    /// The section the packet is in, counted from 0: `0` for every packet of
    /// one file, and one more for each file header the walk met before it in
    /// files joined end to end. Its header is [`PcapFile::sections`] at this
    /// index, and says the packet's link type and timestamp unit.
    pub section: usize,
    /// Seconds since the Unix epoch.
    pub ts_secs: u32,
    /// Sub-second part, in the unit the file header declared. Kept RAW
    /// rather than normalised so a consumer that only orders packets never
    /// pays for a conversion, and one that prints them knows the precision it
    /// actually has.
    pub ts_frac: u32,
    /// Bytes actually stored. Shorter than `orig_len` when the capture ran
    /// with a snaplen — the truncation a dissector must expect.
    pub data: Vec<u8>,
    /// Length the packet had on the wire.
    pub orig_len: u32,
}

impl Packet {
    /// `true` when the capture stored fewer bytes than the wire carried.
    /// A decode failure on such a packet is a snaplen artefact, not
    /// corruption, and the two must not be reported the same way.
    pub fn is_truncated(&self) -> bool {
        (self.data.len() as u32) < self.orig_len
    }

    /// R311y594 — this packet's capture time in MILLISECONDS, the unit
    /// `wz_session_core::passive::PassiveSession::observe_at` and
    /// `ReassemblyConfig::reassembly_timeout_ms` already speak.
    ///
    /// Converting HERE, where the file's declared unit is in hand, rather than
    /// exporting the raw pair and letting each consumer scale it: `ts_frac` is
    /// microseconds or nanoseconds depending on the file's MAGIC, so a consumer
    /// that assumed either would be right on half the corpus and quietly wrong
    /// on the other — a factor of 1000 in a deadline, which reads as "chains
    /// never expire" or "everything expires".
    ///
    /// Epoch-based rather than capture-relative, because it feeds a monotonic
    /// clock whose ORIGIN is irrelevant and whose DIFFERENCES are not. The
    /// `u64` holds the Unix epoch in milliseconds until well past year 500
    /// million.
    pub fn ts_millis(&self, unit: TimestampUnit) -> u64 {
        millis_of(self.ts_secs, self.ts_frac, unit)
    }

    /// This packet's capture time in NANOSECONDS since the Unix epoch: every
    /// digit the record carries, where [`Self::ts_millis`] keeps only the
    /// millisecond they fall in.
    ///
    /// A microsecond file's fraction is widened (its nanosecond digits are
    /// zero because the file never had them); a nanosecond file's is kept
    /// whole. [`Self::ts_millis`] is this divided by a million, rounded down.
    pub fn ts_nanos(&self, unit: TimestampUnit) -> u64 {
        nanos_of(self.ts_secs, self.ts_frac, unit)
    }
}

/// The one conversion from a record's `(seconds, fraction)` pair to epoch
/// milliseconds, shared by the owned [`Packet`] and the borrowed
/// [`PacketRef`] so the two cannot scale the fraction two ways.
fn millis_of(ts_secs: u32, ts_frac: u32, unit: TimestampUnit) -> u64 {
    let sub_ms = match unit {
        TimestampUnit::Microseconds => u64::from(ts_frac) / 1_000,
        TimestampUnit::Nanoseconds => u64::from(ts_frac) / 1_000_000,
    };
    u64::from(ts_secs) * 1_000 + sub_ms
}

/// The nanosecond twin of [`millis_of`], for the same two types and the same
/// reason. `u32` seconds and a `u32` fraction cannot overflow a `u64` of
/// nanoseconds: the largest sum is under 4.3e18 + 4.3e12.
fn nanos_of(ts_secs: u32, ts_frac: u32, unit: TimestampUnit) -> u64 {
    let sub_ns = match unit {
        TimestampUnit::Microseconds => u64::from(ts_frac) * 1_000,
        TimestampUnit::Nanoseconds => u64::from(ts_frac),
    };
    u64::from(ts_secs) * 1_000_000_000 + sub_ns
}

/// One captured packet whose bytes are BORROWED from the container.
///
/// What [`PcapCursor::advance_with`] hands its sink, where [`Packet`] is what
/// [`PcapCursor::advance`] hands its own. The walk is the same walk; only the
/// ownership of the record's bytes differs. A consumer that reads a packet and
/// drops it (a follower pushing into a dissection, a lookup by index) has no
/// use for a copy of every record the walk passes, and the copy is the whole
/// cost of walking a large container to reach one packet.
///
/// The lifetime is the CONTAINER's, not the call's: `data` is a window of the
/// `bytes` the walk was given, so a sink may keep it for as long as the caller
/// keeps those bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketRef<'a> {
    /// Zero-based index in the file — the number a dissection anchors to.
    pub index: usize,
    /// The section the packet is in, as [`Packet::section`].
    pub section: usize,
    /// Seconds since the Unix epoch.
    pub ts_secs: u32,
    /// Sub-second part, raw, in the unit the file header declared.
    pub ts_frac: u32,
    /// Bytes actually stored, link header included.
    pub data: &'a [u8],
    /// Length the packet had on the wire.
    pub orig_len: u32,
}

impl PacketRef<'_> {
    /// This packet's capture time in milliseconds, as [`Packet::ts_millis`].
    pub fn ts_millis(&self, unit: TimestampUnit) -> u64 {
        millis_of(self.ts_secs, self.ts_frac, unit)
    }

    /// This packet's capture time in nanoseconds, as [`Packet::ts_nanos`].
    pub fn ts_nanos(&self, unit: TimestampUnit) -> u64 {
        nanos_of(self.ts_secs, self.ts_frac, unit)
    }

    /// The same packet with its bytes copied out of the container.
    ///
    /// Not named `to_owned`: the type is `Copy`, so that name would resolve to
    /// the blanket trait method and hand back another borrow.
    pub fn into_packet(self) -> Packet {
        Packet {
            index: self.index,
            section: self.section,
            ts_secs: self.ts_secs,
            ts_frac: self.ts_frac,
            data: self.data.to_vec(),
            orig_len: self.orig_len,
        }
    }
}

/// A parsed classic pcap file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcapFile {
    /// The `LINKTYPE_*` value from the FIRST file header — what the first
    /// bytes of each packet of its section are ([`crate::link`]). For files
    /// joined end to end a packet's own is [`Self::link_type_of`].
    pub link_type: u32,
    /// The first file header's timestamp resolution; a packet's own is
    /// [`Self::timestamp_unit_of`].
    pub timestamp_unit: TimestampUnit,
    /// Every file header read, in order: one for a single file, and one per
    /// file for files joined end to end. A packet's [`Packet::section`]
    /// indexes it.
    pub sections: Vec<SectionHeader>,
    /// The packets, in file order.
    pub packets: Vec<Packet>,
}

impl PcapFile {
    /// The link type of the section `packet` is in. A packet that is not this
    /// file's (its section is past [`Self::sections`]) gets the first one's.
    pub fn link_type_of(&self, packet: &Packet) -> u32 {
        self.sections
            .get(packet.section)
            .map_or(self.link_type, |s| s.link_type)
    }

    /// The timestamp unit of the section `packet` is in, as
    /// [`Self::link_type_of`] reads it.
    pub fn timestamp_unit_of(&self, packet: &Packet) -> TimestampUnit {
        self.sections
            .get(packet.section)
            .map_or(self.timestamp_unit, |s| s.timestamp_unit)
    }
}

/// One classic pcap file header a walk read: the one at the start of the
/// bytes, and in files joined end to end each one after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionHeader {
    /// The section the header opens, counted from 0, as [`Packet::section`]
    /// counts it.
    pub section: usize,
    /// Where the header begins in the bytes walked.
    pub offset: usize,
    /// The `LINKTYPE_*` value the header declares for the section's packets.
    pub link_type: u32,
    /// The timestamp resolution its magic declares.
    pub timestamp_unit: TimestampUnit,
    /// The number the section's first packet takes: how many packets the
    /// sections before it hold.
    pub first_packet: usize,
}

/// R2373 (open-debt item 661) — why a walk over a classic pcap stopped.
///
/// The counterpart of [`crate::pcapng::Halt`], and it carries the same
/// distinction for the same reason: a record header cut in half is TRUNCATION
/// in a file that will never grow and merely an UNFINISHED write in one that
/// is still being appended to. The bytes cannot tell the two apart; the caller
/// can.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Halt {
    /// Every byte handed over was consumed; the walk ended on a record
    /// boundary.
    Complete,
    /// A partial record — or not yet a whole file header — remains. The error
    /// is the one a FINAL container would have raised, carried rather than
    /// raised so the caller decides.
    Partial(PcapError),
}

/// How a walk that a sink may cut short ended.
///
/// A separate type from [`Halt`], which is the walk's own account of the
/// container and stays two-valued for every caller that never stops early. A
/// sink that answers [`ControlFlow::Break`] has asked for something the
/// container did not say, and folding that into [`Halt`] would make every
/// existing `match` on it name a case only one caller can produce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Walk {
    /// The walk ran to where the container ends, and this is why it stopped.
    Halted(Halt),
    /// The sink asked to stop after the record it had just been handed. The
    /// cursor stands on the NEXT record's start, exactly as it would had the
    /// walk continued, so a later call resumes without a gap or a repeat.
    Stopped,
}

/// R2373 (open-debt item 661) — a RESUMABLE walk over a classic pcap
/// container.
///
/// See [`crate::pcapng::PcapngCursor`] for why this shape exists at all. This
/// one is the simpler half: a classic pcap declares its link type and
/// timestamp unit in a 24-byte header, and then repeats a fixed record header.
/// So the only state a resumption needs is the current section's header
/// facts, how many sections have begun, the byte offset, and the packet index
/// — but it needs them for the same reason, and [`parse`] runs this same walk
/// so the two cannot part. Files joined end to end are sections of one walk
/// (see the module documentation).
#[derive(Debug, Clone)]
pub struct PcapCursor {
    /// The header of the section being read, once the first has arrived.
    header: Option<FileHeader>,
    /// How many file headers have been read; the section being read is one
    /// less.
    sections: usize,
    /// How far into the container complete records have been consumed.
    consumed: usize,
    /// The index the next packet will carry.
    index: usize,
}

/// What a classic pcap's 24-byte file header declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileHeader {
    swapped: bool,
    timestamp_unit: TimestampUnit,
    link_type: u32,
}

/// The byte order and timestamp unit a magic declares, from its four bytes as
/// stored; `None` for four bytes that are no classic magic. `true` is a file
/// written big-endian, which this reader calls swapped.
fn magic_of(stored: [u8; 4]) -> Option<(bool, TimestampUnit)> {
    match u32::from_le_bytes(stored) {
        0xa1b2_c3d4 => Some((false, TimestampUnit::Microseconds)),
        0xd4c3_b2a1 => Some((true, TimestampUnit::Microseconds)),
        0xa1b2_3c4d => Some((false, TimestampUnit::Nanoseconds)),
        0x4d3c_b2a1 => Some((true, TimestampUnit::Nanoseconds)),
        _ => None,
    }
}

/// The byte order and timestamp unit of the classic pcap file header `head`
/// begins with: a magic and, in that magic's byte order, version 2.4, which
/// are its first eight bytes. `None` for anything else, fewer than eight
/// bytes included.
///
/// The pcapng walk asks this at a block boundary to name a classic pcap joined
/// after a pcapng (`PcapngError::PcapAfterPcapng`); this walk asks it, and
/// more, at a record boundary (`opens_a_section`).
pub(crate) fn opens_a_file_header(head: &[u8]) -> Option<(bool, TimestampUnit)> {
    let head: &[u8; 8] = head.get(..8)?.try_into().ok()?;
    let (swapped, unit) = magic_of([head[0], head[1], head[2], head[3]])?;
    let u16_at = |at: usize| {
        let raw = [head[at], head[at + 1]];
        if swapped {
            u16::from_be_bytes(raw)
        } else {
            u16::from_le_bytes(raw)
        }
    };
    (u16_at(4) == 2 && u16_at(6) == 4).then_some((swapped, unit))
}

/// What the sixteen bytes at a record boundary begin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AtBoundary {
    /// A record header.
    Record,
    /// The next file header of files joined end to end, in this byte order
    /// and unit.
    FileHeader(bool, TimestampUnit),
    /// A pcapng Section Header Block.
    PcapngSection,
}

/// The rule the module documentation states, over the `RECORD_HEADER_LEN`
/// bytes at a record boundary.
fn opens_a_section(at: &[u8; RECORD_HEADER_LEN]) -> AtBoundary {
    // The pcapng byte-order magic, stored in either order.
    const PCAPNG_BOM: u32 = 0x1A2B_3C4D;
    let be = |off: usize| u32::from_be_bytes([at[off], at[off + 1], at[off + 2], at[off + 3]]);
    if be(0) == PCAPNG_SHB && (be(8) == PCAPNG_BOM || be(8) == PCAPNG_BOM.swap_bytes()) {
        return AtBoundary::PcapngSection;
    }
    match opens_a_file_header(at) {
        // `thiszone` and `sigfigs`: zero in either byte order.
        Some((swapped, unit)) if at[8..].iter().all(|&b| b == 0) => {
            AtBoundary::FileHeader(swapped, unit)
        }
        _ => AtBoundary::Record,
    }
}

/// The link type a 24-byte file header declares, in its own byte order.
fn link_type_of(header: &[u8], swapped: bool) -> u32 {
    let raw = [header[20], header[21], header[22], header[23]];
    if swapped {
        u32::from_be_bytes(raw)
    } else {
        u32::from_le_bytes(raw)
    }
}

/// What the one walk (`PcapCursor::walk`) hands its sink: each file header
/// as it opens a section, and each packet with its section's link type and
/// unit.
enum Yield<'b> {
    Section(SectionHeader),
    Packet(u32, TimestampUnit, PacketRef<'b>),
}

impl Default for PcapCursor {
    fn default() -> Self {
        Self::new()
    }
}

impl PcapCursor {
    /// A walk positioned at the start of a container.
    pub fn new() -> Self {
        Self {
            header: None,
            sections: 0,
            consumed: 0,
            index: 0,
        }
    }

    /// How many bytes of the container have been consumed as COMPLETE records
    /// and file headers.
    pub fn consumed(&self) -> usize {
        self.consumed
    }

    /// How many packets have been produced.
    pub fn packets_produced(&self) -> usize {
        self.index
    }

    /// How many sections have begun: how many file headers have been read,
    /// `0` before the first has arrived.
    pub fn sections(&self) -> usize {
        self.sections
    }

    /// The link type of the section being read, or `None` before the first
    /// file header arrived.
    pub fn link_type(&self) -> Option<u32> {
        self.header.map(|h| h.link_type)
    }

    /// The timestamp unit of the section being read, or `None` before the
    /// first file header arrived.
    pub fn timestamp_unit(&self) -> Option<TimestampUnit> {
        self.header.map(|h| h.timestamp_unit)
    }

    /// Walk every record that is COMPLETE in `bytes` beyond
    /// [`Self::consumed`], handing each to `on`.
    ///
    /// `bytes` is the container from offset zero. A malformed magic is an
    /// error; a header or record that is merely not all there yet is
    /// [`Halt::Partial`], and so is a NEXT file header of files joined end to
    /// end that has not all arrived.
    ///
    /// The sink is handed the LINK TYPE and TIMESTAMP UNIT of the packet's
    /// section with every packet, rather than being told to read them off the
    /// cursor afterwards. A streaming consumer has no afterwards, and the two
    /// facts are per-section in this format and per-packet in the other one —
    /// so the sink that serves both takes them the same way.
    ///
    /// A thin owner of [`Self::advance_with`]: each packet's bytes
    /// are copied out of the container before the sink sees them, which is
    /// what a sink that keeps every packet wants and what a sink that only
    /// reads and drops does not. There is ONE walk; this and `advance_with`
    /// differ in who owns the bytes.
    pub fn advance<F>(&mut self, bytes: &[u8], mut on: F) -> Result<Halt, PcapError>
    where
        F: FnMut(u32, TimestampUnit, Packet),
    {
        match self.advance_with(bytes, |link_type, unit, p| {
            on(link_type, unit, p.into_packet());
            ControlFlow::Continue(())
        })? {
            Walk::Halted(halt) => Ok(halt),
            // The sink above answers `Continue` to every packet, so the walk
            // cannot have been cut short.
            Walk::Stopped => unreachable!("advance never asks its walk to stop"),
        }
    }

    /// [`Self::advance`], handing the sink each packet's bytes as a
    /// BORROW of `bytes` and letting it stop the walk.
    ///
    /// The sink answers [`ControlFlow::Break`] to end the walk after the packet
    /// it was just given; the walk then reports [`Walk::Stopped`] with the
    /// cursor already past that packet, so it is resumable. A packet the sink
    /// never asks to keep costs nothing but reading its 16-byte header.
    ///
    /// Everything else — what a partial tail is, what a bad magic is, where the
    /// cursor stands after either — is the one walk's, which this and
    /// [`section_headers`] read.
    pub fn advance_with<'b, F>(&mut self, bytes: &'b [u8], mut on: F) -> Result<Walk, PcapError>
    where
        F: FnMut(u32, TimestampUnit, PacketRef<'b>) -> ControlFlow<()>,
    {
        self.walk(bytes, |y| match y {
            Yield::Section(_) => ControlFlow::Continue(()),
            Yield::Packet(link_type, unit, p) => on(link_type, unit, p),
        })
    }

    /// THE walk: every file header and every record COMPLETE in `bytes` beyond
    /// [`Self::consumed`], in order.
    fn walk<'b, F>(&mut self, bytes: &'b [u8], mut on: F) -> Result<Walk, PcapError>
    where
        F: FnMut(Yield<'b>) -> ControlFlow<()>,
    {
        if self.header.is_none() {
            // A pcapng SHB is not a bad classic pcap, it is the OTHER
            // format, and four bytes settle it. Below four, a container
            // still being written has said nothing yet.
            if bytes.len() < 4 {
                return Ok(Walk::Halted(Halt::Partial(PcapError::TruncatedFileHeader)));
            }
            let be_magic = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            if be_magic == PCAPNG_SHB {
                return Err(PcapError::LooksLikePcapNg);
            }
            // The whole header before the magic is JUDGED, which is the
            // order `parse` has always answered in: a short file reports
            // truncation rather than a verdict on bytes it does not have
            // all of. A follower loses nothing by it — the same bad magic
            // is refused as soon as the twenty-fourth byte lands.
            if bytes.len() < FILE_HEADER_LEN {
                return Ok(Walk::Halted(Halt::Partial(PcapError::TruncatedFileHeader)));
            }
            let stored = [bytes[0], bytes[1], bytes[2], bytes[3]];
            let Some((swapped, timestamp_unit)) = magic_of(stored) else {
                return Err(PcapError::BadMagic(u32::from_le_bytes(stored)));
            };
            if self.open_section(bytes, 0, swapped, timestamp_unit, &mut on) {
                return Ok(Walk::Stopped);
            }
        }
        if bytes.len() < self.consumed {
            return Ok(Walk::Halted(Halt::Partial(
                PcapError::TruncatedRecordHeader { index: self.index },
            )));
        }

        let mut off = self.consumed;
        while off < bytes.len() {
            let Some(at) = bytes
                .get(off..off + RECORD_HEADER_LEN)
                .and_then(|b| <&[u8; RECORD_HEADER_LEN]>::try_from(b).ok())
            else {
                self.consumed = off;
                return Ok(Walk::Halted(Halt::Partial(
                    PcapError::TruncatedRecordHeader { index: self.index },
                )));
            };
            match opens_a_section(at) {
                AtBoundary::PcapngSection => {
                    self.consumed = off;
                    return Err(PcapError::PcapngAfterPcap { offset: off });
                }
                AtBoundary::FileHeader(swapped, timestamp_unit) => {
                    // Its first sixteen bytes said what it is; the link type is
                    // in the last four, and until they land the section has
                    // not begun.
                    if bytes.len() - off < FILE_HEADER_LEN {
                        self.consumed = off;
                        return Ok(Walk::Halted(Halt::Partial(PcapError::TruncatedFileHeader)));
                    }
                    let stop = self.open_section(bytes, off, swapped, timestamp_unit, &mut on);
                    off = self.consumed;
                    if stop {
                        return Ok(Walk::Stopped);
                    }
                    continue;
                }
                AtBoundary::Record => {}
            }
            let Some(header) = self.header else {
                unreachable!("the first file header was read before any record")
            };
            let u32_at = |off: usize| -> u32 {
                let raw = [bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]];
                if header.swapped {
                    u32::from_be_bytes(raw)
                } else {
                    u32::from_le_bytes(raw)
                }
            };
            let ts_secs = u32_at(off);
            let ts_frac = u32_at(off + 4);
            let incl_len = u32_at(off + 8) as usize;
            let orig_len = u32_at(off + 12);
            let body = off + RECORD_HEADER_LEN;
            let available = bytes.len() - body;
            if incl_len > available {
                // The record's own header says how long it is and the
                // container does not hold that much YET. `self.consumed` stays
                // at the record's START so the next, longer prefix reads it
                // whole rather than resuming inside it.
                self.consumed = off;
                return Ok(Walk::Halted(Halt::Partial(PcapError::TruncatedRecord {
                    index: self.index,
                    claimed: incl_len,
                    available,
                })));
            }
            let flow = on(Yield::Packet(
                header.link_type,
                header.timestamp_unit,
                PacketRef {
                    index: self.index,
                    section: self.sections - 1,
                    ts_secs,
                    ts_frac,
                    data: &bytes[body..body + incl_len],
                    orig_len,
                },
            ));
            // The cursor moves past the record BEFORE the sink's answer is
            // acted on, so a walk that stops here and one that ran on leave the
            // cursor in the same place after this record.
            off = body + incl_len;
            self.consumed = off;
            self.index += 1;
            if flow.is_break() {
                return Ok(Walk::Stopped);
            }
        }
        Ok(Walk::Halted(Halt::Complete))
    }

    /// Begin the section whose whole file header is at `bytes[at..]`, move the
    /// cursor past it and hand it to `on`; whether `on` asked to stop.
    fn open_section<'b, F>(
        &mut self,
        bytes: &[u8],
        at: usize,
        swapped: bool,
        timestamp_unit: TimestampUnit,
        on: &mut F,
    ) -> bool
    where
        F: FnMut(Yield<'b>) -> ControlFlow<()>,
    {
        let link_type = link_type_of(&bytes[at..at + FILE_HEADER_LEN], swapped);
        self.header = Some(FileHeader {
            swapped,
            timestamp_unit,
            link_type,
        });
        self.sections += 1;
        self.consumed = at + FILE_HEADER_LEN;
        on(Yield::Section(SectionHeader {
            section: self.sections - 1,
            offset: at,
            link_type,
            timestamp_unit,
            first_packet: self.index,
        }))
        .is_break()
    }
}

/// Every file header in `bytes`, in order: one for a single classic pcap, and
/// one per file for files joined end to end. Read by [`PcapCursor`]'s walk, so
/// a header it does not reach is not here: the walk ends at a record or
/// header that has not all arrived and at one that breaks the format, and the
/// headers before it are returned. Empty for bytes that are not a classic
/// pcap.
pub fn section_headers(bytes: &[u8]) -> Vec<SectionHeader> {
    let mut out = Vec::new();
    // Where the walk stopped and why is not this answer: the headers before
    // the stop are.
    let _ = PcapCursor::new().walk(bytes, |y| {
        if let Yield::Section(s) = y {
            out.push(s);
        }
        ControlFlow::Continue(())
    });
    out
}

/// Parse a whole classic pcap file from memory.
///
/// Reads the entire capture up front rather than streaming it. That is the
/// right trade for this layer: flow reassembly needs random-ish access across
/// the file anyway, and a dissection session is bounded by the capture the
/// user handed it. A streaming reader for live sources belongs beside the
/// live source, not here.
///
/// R2373 (open-debt item 661) — the record walk moved to [`PcapCursor`] and
/// this is one of its two callers, so the reader of a GROWING container is the
/// same reader rather than a second one.
pub fn parse(bytes: &[u8]) -> Result<PcapFile, PcapError> {
    let mut sections = Vec::new();
    let mut packets = Vec::new();
    let walk = PcapCursor::new().walk(bytes, |y| {
        match y {
            Yield::Section(s) => sections.push(s),
            Yield::Packet(_, _, p) => packets.push(p.into_packet()),
        }
        ControlFlow::Continue(())
    })?;
    match walk {
        Walk::Halted(Halt::Complete) => {}
        // A FILE does not grow, so the tail a follower would wait for is this
        // reader's truncation.
        Walk::Halted(Halt::Partial(e)) => return Err(e),
        Walk::Stopped => unreachable!("the sink above never asks the walk to stop"),
    }
    let Some(first) = sections.first().copied() else {
        unreachable!("a complete walk read the first file header")
    };
    Ok(PcapFile {
        link_type: first.link_type,
        timestamp_unit: first.timestamp_unit,
        sections,
        packets,
    })
}

/// Serialise packets back into a classic pcap file — native byte order,
/// microsecond timestamps.
///
/// Present because the reader's only honest test fixture is a file, and a
/// hand-typed byte string would pin whatever the author believed the layout
/// was. Building the file with this writer and reading it back with
/// [`parse`] is a round trip over ONE author's belief, so the tests pair it
/// with byte-level assertions on the header the writer emits.
pub fn write(link_type: u32, packets: &[(u32, u32, &[u8])]) -> Vec<u8> {
    write_as(false, TimestampUnit::Microseconds, link_type, packets)
}

/// [`write()`] in either byte order (`big_endian`) and either timestamp unit,
/// `ts_frac` being in that unit: the four magics a joined capture's files may
/// each carry.
pub fn write_as(
    big_endian: bool,
    unit: TimestampUnit,
    link_type: u32,
    packets: &[(u32, u32, &[u8])],
) -> Vec<u8> {
    let u32_bytes = |v: u32| {
        if big_endian {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let u16_bytes = |v: u16| {
        if big_endian {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let magic = match unit {
        TimestampUnit::Microseconds => 0xa1b2_c3d4u32,
        TimestampUnit::Nanoseconds => 0xa1b2_3c4d,
    };
    let mut out = Vec::new();
    out.extend_from_slice(&u32_bytes(magic));
    out.extend_from_slice(&u16_bytes(2)); // version major
    out.extend_from_slice(&u16_bytes(4)); // version minor
    out.extend_from_slice(&u32_bytes(0)); // thiszone
    out.extend_from_slice(&u32_bytes(0)); // sigfigs
    out.extend_from_slice(&u32_bytes(262_144)); // snaplen
    out.extend_from_slice(&u32_bytes(link_type));
    for (secs, frac, data) in packets {
        out.extend_from_slice(&u32_bytes(*secs));
        out.extend_from_slice(&u32_bytes(*frac));
        out.extend_from_slice(&u32_bytes(data.len() as u32));
        out.extend_from_slice(&u32_bytes(data.len() as u32));
        out.extend_from_slice(data);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The file header the writer emits, asserted BYTE BY BYTE against
    /// `pcap-savefile(5)` rather than against the reader. Without this the
    /// round trip below would only prove the two halves agree with each
    /// other — including on a layout that no other tool shares.
    #[test]
    fn the_written_file_header_matches_the_documented_layout() {
        let file = write(1, &[]);
        assert_eq!(
            file.len(),
            FILE_HEADER_LEN,
            "an empty capture is header-only"
        );
        assert_eq!(&file[0..4], &[0xd4, 0xc3, 0xb2, 0xa1], "LE 0xa1b2c3d4");
        assert_eq!(&file[4..6], &[0x02, 0x00], "version major 2");
        assert_eq!(&file[6..8], &[0x04, 0x00], "version minor 4");
        assert_eq!(&file[8..12], &[0, 0, 0, 0], "thiszone");
        assert_eq!(&file[12..16], &[0, 0, 0, 0], "sigfigs");
        assert_eq!(
            &file[20..24],
            &[0x01, 0x00, 0x00, 0x00],
            "linktype 1 = EN10MB"
        );
    }

    /// Round trip: two packets in, two packets out, with the fields intact.
    #[test]
    fn packets_round_trip() {
        let file = write(1, &[(7, 500, b"first"), (8, 600, b"second")]);
        let parsed = parse(&file).expect("parse");
        assert_eq!(parsed.link_type, 1);
        assert_eq!(parsed.timestamp_unit, TimestampUnit::Microseconds);
        assert_eq!(parsed.packets.len(), 2);
        assert_eq!(parsed.packets[0].index, 0);
        assert_eq!(parsed.packets[0].ts_secs, 7);
        assert_eq!(parsed.packets[0].ts_frac, 500);
        assert_eq!(parsed.packets[0].data, b"first");
        assert_eq!(parsed.packets[1].index, 1);
        assert_eq!(parsed.packets[1].data, b"second");
        assert!(!parsed.packets[0].is_truncated());
    }

    /// A BYTE-SWAPPED file reads identically. The fixture is the native file
    /// with its magic and every u32 flipped, so the assertion is that the
    /// reader's endianness handling is real and not a coincidence of the
    /// writer's.
    #[test]
    fn a_byte_swapped_file_reads_the_same() {
        let native = write(1, &[(7, 500, b"first")]);
        let mut swapped = native.clone();
        // File header: magic, then two u16s, then three u32s, then linktype.
        swapped[0..4].reverse();
        swapped[4..6].reverse();
        swapped[6..8].reverse();
        for range in [8..12, 12..16, 16..20, 20..24] {
            swapped[range].reverse();
        }
        // The one record header's four u32s.
        for i in 0..4 {
            let at = FILE_HEADER_LEN + i * 4;
            swapped[at..at + 4].reverse();
        }
        let parsed = parse(&swapped).expect("swapped parse");
        assert_eq!(parsed.link_type, 1);
        assert_eq!(parsed.packets.len(), 1);
        assert_eq!(parsed.packets[0].ts_secs, 7);
        assert_eq!(parsed.packets[0].ts_frac, 500);
        assert_eq!(parsed.packets[0].data, b"first");
    }

    /// The nanosecond magics are recognised as such rather than rejected —
    /// a capture written by libpcap >= 1.5 with `-tt` precision is an
    /// ordinary file, and reading it as microseconds would silently rescale
    /// every timestamp by 1000.
    #[test]
    fn nanosecond_magics_declare_their_unit() {
        let mut file = write(1, &[(1, 2, b"x")]);
        file[0..4].copy_from_slice(&0xa1b2_3c4du32.to_le_bytes());
        assert_eq!(
            parse(&file).expect("ns parse").timestamp_unit,
            TimestampUnit::Nanoseconds
        );
    }

    /// pcapng is named, not mistaken for a bad magic. A dissector that says
    /// "bad magic" for the commonest modern capture format sends its user
    /// looking in the wrong place.
    #[test]
    fn pcapng_is_diagnosed_by_name() {
        let shb = [0x0A, 0x0D, 0x0D, 0x0A, 0, 0, 0, 0];
        assert_eq!(parse(&shb), Err(PcapError::LooksLikePcapNg));
    }

    /// Truncation is reported with enough detail to act on, at both levels:
    /// a record header cut in half, and a record whose payload was cut.
    #[test]
    fn truncation_is_reported_with_its_index() {
        let full = write(1, &[(1, 1, b"aaaa"), (2, 2, b"bbbb")]);
        // Cut inside the SECOND record's header.
        let cut = &full[..FILE_HEADER_LEN + RECORD_HEADER_LEN + 4 + 8];
        assert_eq!(
            parse(cut),
            Err(PcapError::TruncatedRecordHeader { index: 1 })
        );
        // Cut inside the second record's payload.
        let cut = &full[..full.len() - 1];
        assert_eq!(
            parse(cut),
            Err(PcapError::TruncatedRecord {
                index: 1,
                claimed: 4,
                available: 3
            })
        );
    }

    /// A snaplen-truncated packet is FLAGGED, because a downstream decode
    /// failure on one is the capture's fault and not the wire's.
    #[test]
    fn a_snaplen_truncated_packet_is_flagged() {
        let mut file = write(1, &[(1, 1, b"abc")]);
        // Raise orig_len past incl_len, as a snaplen capture would.
        let orig_len_at = FILE_HEADER_LEN + 12;
        file[orig_len_at..orig_len_at + 4].copy_from_slice(&99u32.to_le_bytes());
        let parsed = parse(&file).expect("parse");
        assert!(parsed.packets[0].is_truncated());
        assert_eq!(parsed.packets[0].orig_len, 99);
        assert_eq!(parsed.packets[0].data.len(), 3);
    }

    /// An unrecognised magic reports the value it saw.
    #[test]
    fn a_foreign_magic_reports_itself() {
        let mut file = write(1, &[]);
        file[0..4].copy_from_slice(&0xdead_beefu32.to_le_bytes());
        assert_eq!(parse(&file), Err(PcapError::BadMagic(0xdead_beef)));
    }

    /// R2373 (open-debt item 661) — a cursor fed the container in TWO PIECES
    /// reads exactly what [`parse`] reads in one, at every cut.
    ///
    /// The classic format's counterpart of the pcapng sweep, and it is here for
    /// the same reason: [`parse`] is now one of this walk's two callers, so a
    /// difference between resuming and reading whole is a difference between
    /// every door built on either.
    ///
    /// The population is the file's own length, including the offsets inside
    /// the 24-byte header — a prefix that is not yet a whole file header is the
    /// first window a writer ever presents, and it must be legal.
    #[test]
    fn a_cursor_fed_in_two_pieces_reads_what_parse_reads_in_one() {
        let file = write(
            1,
            &[
                (1, 500_000, &[1, 2, 3][..]),
                (2, 250_000, &[4, 5][..]),
                (3, 0, &[6, 7, 8, 9][..]),
            ],
        );
        let whole = parse(&file).expect("the fixture reads");
        assert_eq!(whole.packets.len(), 3);

        let cuts: Vec<usize> = (0..=file.len()).collect();
        assert!(cuts.len() > 1, "the population must not be empty");
        let mut mid_record = 0usize;
        let mut before_the_header = 0usize;

        for cut in cuts {
            let mut cursor = PcapCursor::new();
            let mut packets: Vec<Packet> = Vec::new();
            let mut sink = |_: u32, _: TimestampUnit, p: Packet| packets.push(p);
            cursor
                .advance(&file[..cut], &mut sink)
                .expect("a prefix of a good file is never malformed");
            assert!(cursor.consumed() <= cut);
            if cursor.consumed() == 0 && cut > 0 {
                before_the_header += 1;
            } else if cursor.consumed() < cut {
                mid_record += 1;
            }
            let halt = cursor.advance(&file, &mut sink).expect("the whole reads");
            assert_eq!(halt, Halt::Complete);
            assert_eq!(cursor.consumed(), file.len());
            assert_eq!(
                packets, whole.packets,
                "the file split at byte {cut} read differently from the same \
                 file read whole"
            );
        }
        assert!(
            before_the_header > 0,
            "no cut of this fixture landed inside the file header"
        );
        assert!(
            mid_record > 0,
            "no cut of this fixture landed inside a record, so resumption was \
             never exercised"
        );
    }

    /// The borrowing walk and the owning one are ONE walk, and the
    /// borrow is a window of the container.
    ///
    /// `advance` became a thin owner of `advance_with`. The two must yield the
    /// same packets in the same order with the same link type and unit, and a
    /// borrowed packet's bytes must be the SAME bytes the container holds, at
    /// the address the container holds them: a copy would satisfy equality and
    /// defeat the reason the borrow exists.
    #[test]
    fn the_borrowing_walk_yields_what_the_owning_walk_yields() {
        let file = write(
            1,
            &[
                (1, 500_000, &[1, 2, 3][..]),
                (2, 250_000, &[4, 5][..]),
                (3, 0, &[6, 7, 8, 9][..]),
            ],
        );
        let mut owned: Vec<(u32, TimestampUnit, Packet)> = Vec::new();
        let halt = PcapCursor::new()
            .advance(&file, |l, u, p| owned.push((l, u, p)))
            .expect("the fixture reads");
        assert_eq!(halt, Halt::Complete);
        assert_eq!(owned.len(), 3, "the population must not be empty");

        let mut borrowed: Vec<(u32, TimestampUnit, Packet)> = Vec::new();
        let range = file.as_ptr_range();
        let walk = PcapCursor::new()
            .advance_with(&file, |l, u, p| {
                assert!(
                    range.contains(&p.data.as_ptr()),
                    "a borrowed packet's bytes are not inside the container"
                );
                borrowed.push((l, u, p.into_packet()));
                ControlFlow::Continue(())
            })
            .expect("the fixture reads");
        assert_eq!(walk, Walk::Halted(Halt::Complete));
        assert_eq!(owned, borrowed);
    }

    /// A walk the sink stops resumes where it stopped.
    ///
    /// For every packet in turn: stop after it, and the cursor must have
    /// counted it and nothing after it; a second call over the same container
    /// must then yield exactly the packets `parse` holds beyond it. A stop that
    /// left the cursor on the packet it just delivered would repeat it, and one
    /// that stopped short would lose it.
    #[test]
    fn a_walk_stopped_by_its_sink_resumes_where_it_stopped() {
        let file = write(
            1,
            &[
                (1, 500_000, &[1, 2, 3][..]),
                (2, 250_000, &[4, 5][..]),
                (3, 0, &[6, 7, 8, 9][..]),
            ],
        );
        let whole = parse(&file).expect("the fixture reads");
        assert!(whole.packets.len() >= 3, "the population must not be empty");

        for stop_at in 0..whole.packets.len() {
            let mut cursor = PcapCursor::new();
            let mut seen: Vec<usize> = Vec::new();
            let walk = cursor
                .advance_with(&file, |_, _, p| {
                    seen.push(p.index);
                    if p.index == stop_at {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                })
                .expect("the fixture reads");
            assert_eq!(walk, Walk::Stopped, "stopping at packet {stop_at}");
            assert_eq!(
                seen,
                (0..=stop_at).collect::<Vec<_>>(),
                "the walk delivered a packet after the one it was told to stop at"
            );
            assert_eq!(cursor.packets_produced(), stop_at + 1);

            let mut rest: Vec<Packet> = Vec::new();
            let resumed = cursor
                .advance(&file, |_, _, p| rest.push(p))
                .expect("the container reads on");
            assert_eq!(resumed, Halt::Complete);
            assert_eq!(
                rest,
                whole.packets[stop_at + 1..].to_vec(),
                "resuming after a stop at packet {stop_at} repeated or lost a packet"
            );
        }
    }

    // ── files joined end to end ──

    /// The four magics, as `write_as` takes them.
    const EVERY_MAGIC: [(bool, TimestampUnit); 4] = [
        (false, TimestampUnit::Microseconds),
        (true, TimestampUnit::Microseconds),
        (false, TimestampUnit::Nanoseconds),
        (true, TimestampUnit::Nanoseconds),
    ];

    fn joined(parts: &[&[u8]]) -> Vec<u8> {
        parts.concat()
    }

    /// Two files of every pair of magics, the second with another link type,
    /// joined: one capture of two sections whose packets are each file's own,
    /// read under each file's own header and numbered on across the join.
    #[test]
    fn two_joined_files_of_every_pair_of_magics_read_as_one_capture() {
        let mut pairs = 0usize;
        for (first_be, first_unit) in EVERY_MAGIC {
            for (second_be, second_unit) in EVERY_MAGIC {
                let a = write_as(
                    first_be,
                    first_unit,
                    1,
                    &[(7, 500, &[1, 2, 3][..]), (8, 600, &[4][..])],
                );
                let b = write_as(
                    second_be,
                    second_unit,
                    101,
                    &[
                        (9, 123_456, &[5, 6][..]),
                        (10, 0, &[][..]),
                        (11, 1, &[7][..]),
                    ],
                );
                let one = parse(&a).expect("the first file reads alone");
                let two = parse(&b).expect("the second file reads alone");
                let both = parse(&joined(&[&a, &b])).unwrap_or_else(|e| {
                    panic!("{first_be}/{first_unit:?} then {second_be}/{second_unit:?}: {e:?}")
                });
                assert_eq!(both.packets.len(), 5);
                assert_eq!(
                    both.sections,
                    alloc::vec![
                        SectionHeader {
                            section: 0,
                            offset: 0,
                            link_type: 1,
                            timestamp_unit: first_unit,
                            first_packet: 0,
                        },
                        SectionHeader {
                            section: 1,
                            offset: a.len(),
                            link_type: 101,
                            timestamp_unit: second_unit,
                            first_packet: 2,
                        },
                    ]
                );
                // The first file's header stays the file's.
                assert_eq!((both.link_type, both.timestamp_unit), (1, first_unit));
                for (i, p) in both.packets.iter().enumerate() {
                    let (alone, section, base) = if i < 2 {
                        (&one.packets[i], 0, 0)
                    } else {
                        (&two.packets[i - 2], 1, 2)
                    };
                    assert_eq!(p.index, i, "numbers run on across the join");
                    assert_eq!(p.section, section);
                    assert_eq!(
                        Packet {
                            index: alone.index + base,
                            section,
                            ..alone.clone()
                        },
                        *p,
                        "packet {i} read differently joined than alone"
                    );
                    let (link, unit) = if section == 0 {
                        (1, first_unit)
                    } else {
                        (101, second_unit)
                    };
                    assert_eq!(both.link_type_of(p), link);
                    assert_eq!(both.timestamp_unit_of(p), unit);
                }
                pairs += 1;
            }
        }
        assert_eq!(pairs, 16, "every pair of magics was joined");
    }

    /// A file that holds no packet (a rotation interval nothing crossed) still
    /// opens its section, and the section after it numbers on from the same
    /// packet.
    #[test]
    fn a_joined_file_without_packets_opens_an_empty_section() {
        let a = write(1, &[(1, 1, &[1][..])]);
        let empty = write_as(true, TimestampUnit::Nanoseconds, 113, &[]);
        let b = write(1, &[(2, 2, &[2][..])]);
        let file = parse(&joined(&[&a, &empty, &b])).expect("three joined files read");
        let firsts: Vec<(usize, u32, usize)> = file
            .sections
            .iter()
            .map(|s| (s.offset, s.link_type, s.first_packet))
            .collect();
        assert_eq!(
            firsts,
            alloc::vec![(0, 1, 0), (a.len(), 113, 1), (a.len() + empty.len(), 1, 1)]
        );
        let sections: Vec<usize> = file.packets.iter().map(|p| p.section).collect();
        assert_eq!(sections, alloc::vec![0, 2]);
        assert_eq!(section_headers(&joined(&[&a, &empty, &b])), file.sections);
    }

    /// A cursor fed joined files in two pieces reads what `parse` reads whole,
    /// at every cut. A cut inside the second file's header is a wait and not
    /// an error: `TruncatedRecordHeader` before its sixteenth byte, which is
    /// all a record header would need, and `TruncatedFileHeader` from there
    /// until its link type lands.
    #[test]
    fn joined_files_fed_in_two_pieces_read_what_parse_reads_whole() {
        let a = write(1, &[(1, 500_000, &[1, 2, 3][..]), (2, 0, &[4][..])]);
        let b = write_as(
            true,
            TimestampUnit::Nanoseconds,
            101,
            &[(3, 7, &[5, 6][..]), (4, 8, &[7][..])],
        );
        let file = joined(&[&a, &b]);
        let whole = parse(&file).expect("the joined files read");
        assert_eq!(whole.packets.len(), 4);
        let mut in_second_header = 0usize;
        for cut in 0..=file.len() {
            let mut cursor = PcapCursor::new();
            let mut packets: Vec<Packet> = Vec::new();
            let halt = cursor
                .advance(&file[..cut], |_, _, p| packets.push(p))
                .expect("a prefix of joined files is never malformed");
            if (a.len()..a.len() + FILE_HEADER_LEN).contains(&cut) {
                in_second_header += 1;
                let expected = if cut - a.len() < RECORD_HEADER_LEN {
                    PcapError::TruncatedRecordHeader { index: 2 }
                } else {
                    PcapError::TruncatedFileHeader
                };
                if cut > a.len() {
                    assert_eq!(halt, Halt::Partial(expected), "cut at {cut}");
                }
                assert_eq!(cursor.consumed(), a.len(), "cut at {cut}");
                assert_eq!(cursor.sections(), 1, "cut at {cut}");
            }
            let rest = cursor
                .advance(&file, |_, _, p| packets.push(p))
                .expect("the whole reads");
            assert_eq!(rest, Halt::Complete);
            assert_eq!(cursor.sections(), 2);
            assert_eq!(cursor.link_type(), Some(101));
            assert_eq!(cursor.timestamp_unit(), Some(TimestampUnit::Nanoseconds));
            assert_eq!(
                packets, whole.packets,
                "the joined files split at byte {cut} read differently from whole"
            );
        }
        assert_eq!(in_second_header, FILE_HEADER_LEN);
    }

    /// The sink hands each packet its own section's link type and unit.
    #[test]
    fn the_sink_is_handed_each_sections_link_type_and_unit() {
        let a = write(1, &[(1, 1, &[1][..])]);
        let b = write_as(false, TimestampUnit::Nanoseconds, 147, &[(2, 2, &[2][..])]);
        let mut seen: Vec<(u32, TimestampUnit, usize)> = Vec::new();
        PcapCursor::new()
            .advance(&joined(&[&a, &b]), |l, u, p| seen.push((l, u, p.section)))
            .expect("the joined files read");
        assert_eq!(
            seen,
            alloc::vec![
                (1, TimestampUnit::Microseconds, 0),
                (147, TimestampUnit::Nanoseconds, 1)
            ]
        );
    }

    /// A walk its sink stops resumes where it stopped across the join, as
    /// within one file.
    #[test]
    fn a_walk_stopped_by_its_sink_resumes_across_the_join() {
        let a = write(1, &[(1, 1, &[1][..]), (2, 2, &[2][..])]);
        let b = write_as(true, TimestampUnit::Microseconds, 101, &[(3, 3, &[3][..])]);
        let file = joined(&[&a, &b]);
        let whole = parse(&file).expect("the joined files read");
        for stop_at in 0..whole.packets.len() {
            let mut cursor = PcapCursor::new();
            let walk = cursor
                .advance_with(&file, |_, _, p| {
                    if p.index == stop_at {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                })
                .expect("the joined files read");
            assert_eq!(walk, Walk::Stopped);
            let mut rest: Vec<Packet> = Vec::new();
            cursor
                .advance(&file, |_, _, p| rest.push(p))
                .expect("the joined files read on");
            assert_eq!(
                rest,
                whole.packets[stop_at + 1..].to_vec(),
                "stop at {stop_at}"
            );
        }
    }

    /// What the rule does not take for a file header: a header whose
    /// `thiszone` or `sigfigs` is not zero, and one of another version. Each
    /// is read as a record, so no second section opens.
    #[test]
    fn a_next_header_outside_the_rule_opens_no_section() {
        let a = write(1, &[(1, 1, &[1][..])]);
        let b = write(1, &[(2, 2, &[2, 2, 2, 2][..])]);
        for (what, at, value) in [
            ("thiszone", 8, 60u8),
            ("sigfigs", 12, 1),
            ("minor version", 6, 3),
        ] {
            let mut odd = b.clone();
            odd[at] = value;
            let file = joined(&[&a, &odd]);
            assert_eq!(section_headers(&file).len(), 1, "{what}");
            if let Ok(parsed) = parse(&file) {
                assert!(parsed.packets.iter().all(|p| p.section == 0), "{what}");
            }
        }
    }

    /// The overlap the module documentation counts is real, and exactly that
    /// wide: in a little-endian nanosecond file, a record of nothing captured
    /// and nothing on the wire at 2011-01-23T22:58:41.067109376Z is read as a
    /// file header, and the same record that says one byte was on the wire is
    /// a record.
    #[test]
    fn the_documented_overlap_is_an_empty_record_at_one_of_eight_instants() {
        let record = |orig_len: u32| {
            let mut file = write_as(false, TimestampUnit::Nanoseconds, 1, &[]);
            file.extend_from_slice(&0x4d3c_b2a1u32.to_le_bytes());
            file.extend_from_slice(&67_109_376u32.to_le_bytes());
            file.extend_from_slice(&0u32.to_le_bytes());
            file.extend_from_slice(&orig_len.to_le_bytes());
            // What follows: as a header, its snaplen and link type.
            file.extend_from_slice(&[0u8; 8]);
            file
        };
        assert_eq!(section_headers(&record(0)).len(), 2);
        let one_byte_on_the_wire = record(1);
        assert_eq!(section_headers(&one_byte_on_the_wire).len(), 1);
    }

    /// A pcapng joined after a classic pcap is refused by name at the offset
    /// it begins, once its byte-order magic has arrived; before that the
    /// bytes are a record header not yet whole.
    #[test]
    fn a_pcapng_after_a_classic_pcap_is_refused_by_name() {
        let a = write(1, &[(1, 1, &[1][..])]);
        let ng = crate::pcapng::write(&[(1, 6)], &[(0, 5, &[9][..])]);
        let file = joined(&[&a, &ng]);
        assert_eq!(
            parse(&file),
            Err(PcapError::PcapngAfterPcap { offset: a.len() })
        );
        let mut cursor = PcapCursor::new();
        let halt = cursor
            .advance(&file[..a.len() + RECORD_HEADER_LEN - 1], |_, _, _| {})
            .expect("not yet a whole record header");
        assert_eq!(
            halt,
            Halt::Partial(PcapError::TruncatedRecordHeader { index: 1 })
        );
        assert_eq!(
            cursor.advance(&file, |_, _, _| {}),
            Err(PcapError::PcapngAfterPcap { offset: a.len() })
        );
        assert_eq!(cursor.consumed(), a.len());
    }
}

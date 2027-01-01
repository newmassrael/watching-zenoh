// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pure arithmetic of the Windows host: a `FILETIME` as the time since the Unix epoch the
//! session core's wall clock reads, what a TCP peer took of the bytes its connection sent, and what
//! the flags of a poll say of a stream a send waits on.
//!
//! Plain integers the Win32 calls return, with no Win32 in sight, so a Linux build compiles and
//! tests the rules and a Windows build uses them: a rule checked only on a Windows runner would
//! be checked once, at the end.

use core::sync::atomic::{AtomicU32, Ordering};

use wz_runtime_coop::stream_link::WriteWake;

/// 100 ns `FILETIME` intervals between 1601-01-01 and 1970-01-01.
const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;
/// 100 ns `FILETIME` intervals in a second.
const FILETIME_PER_SECOND: u64 = 10_000_000;

/// The seconds and nanoseconds since the Unix epoch of a `FILETIME` read as one 64-bit count of
/// 100 ns intervals since 1601: `None` for an instant before 1970, which a timestamp cannot carry
/// and which is refused rather than read as the epoch.
pub(crate) fn filetime_since_unix_epoch(intervals: u64) -> Option<(u64, u32)> {
    let since = intervals.checked_sub(FILETIME_UNIX_EPOCH)?;
    let secs = since / FILETIME_PER_SECOND;
    // Below 10^7 intervals of 100 ns, so below 10^9 nanoseconds and inside a `u32`.
    let nanos = ((since % FILETIME_PER_SECOND) * 100) as u32;
    Some((secs, nanos))
}

/// A `FILETIME`'s two 32-bit halves as the one count of 100 ns intervals they spell.
pub(crate) fn filetime_intervals(low: u32, high: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

/// What ended a wait of a send for its stream, whose poll told `told`: `room` are the flags of a
/// stream that takes bytes or has failed, and `input` those of input. Room comes before either of
/// the others, and a flag of neither is the peer's end of its half, which Winsock tells (`POLLHUP`)
/// whatever was asked, where a POSIX host tells it only of a connection both ends ended. So it is no
/// room: a stream it is told of alone may take nothing for as long as its peer reads nothing.
pub(crate) fn woke_to_write(told: i16, room: i16, input: i16) -> WriteWake {
    if told == 0 {
        WriteWake::Spent
    } else if told & room != 0 {
        WriteWake::Room
    } else if told & input != 0 {
        WriteWake::Input
    } else {
        WriteWake::PeerLeft
    }
}

/// The fewest bytes a shut window opens by, of a peer whose receive buffer holds 128 or more: half the
/// buffer or a segment, whichever is less (RFC 9293, section 3.8.6.2.2).
const SMALLEST_OPENING: u32 = 64;
/// Set in [`TakenByPeer`] while the peer's window was shut as its count was last read.
const SHUT: u32 = 1 << 31;

/// What the peer of a connection took of the bytes its stack counts sent and not in flight, the
/// probes of a shut window left out: the count as it was last told, but for its highest bit, which
/// says whether the window was shut then.
///
/// Winsock counts each probe of a shut window as a byte sent (`BytesOut`), and the peer takes none
/// of them, so the count of a peer that stopped grows by one at each probe, the first some 300 ms
/// after the window shut and each twice as long after the one before. So where the window is shut
/// at a reading and was at the one before, what the count grew by is probes, and the count told
/// stands. A window that opened and shut again in between is told by how much went: each probe is one
/// byte, and an opening is [`SMALLEST_OPENING`] at the least. The stack says of neither whether the
/// peer acknowledged it, so the two are told apart by that number alone, which the probes come to as
/// well once they went on for so long that so many were sent. A window that is open is one the peer
/// read for, so what the stack counts is told as it is.
pub(crate) struct TakenByPeer(AtomicU32);

impl TakenByPeer {
    pub(crate) const fn new() -> Self {
        Self(AtomicU32::new(0))
    }

    /// What the peer took, of a stack that counts `count` bytes sent and not in flight, the peer's
    /// window `shut` or not: a count that wraps, as `count` is.
    pub(crate) fn of(&self, count: u32, shut: bool) -> u32 {
        // Two threads may read at once, each with a count of its own: a probe moves neither, as both
        // tell the count that stands, and what else moves it is the peer's taking.
        let told = self.0.load(Ordering::Relaxed);
        let grew = count.wrapping_sub(told) & !SHUT;
        if shut && told & SHUT != 0 && grew < SMALLEST_OPENING {
            return count.wrapping_sub(grew);
        }
        let mark = if shut { SHUT } else { 0 };
        self.0.store((count & !SHUT) | mark, Ordering::Relaxed);
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// When, of `readings` of a connection (milliseconds since the first, the count of its stack,
    /// the peer's window), what the peer took was found moved last, and when the count itself was.
    fn last_moved(readings: &[(u64, u32, u32)]) -> (u64, u64) {
        let taken = TakenByPeer::new();
        let (mut told, mut counted) = (None, None);
        let (mut moved_ms, mut grew_ms) = (0, 0);
        for &(at_ms, count, window) in readings {
            let took = taken.of(count, window == 0);
            if told.replace(took) != Some(took) {
                moved_ms = at_ms;
            }
            if counted.replace(count) != Some(count) {
                grew_ms = at_ms;
            }
        }
        (moved_ms, grew_ms)
    }

    /// What a Windows host counted of a peer that reads nothing, its window shut from the first
    /// reading on: the count grows by a byte at each probe, and the peer took nothing at any. CONTROL:
    /// the count grew to the last. Turned red by a count told as the stack has it.
    #[test]
    fn a_shut_windows_probes_are_nothing_the_peer_took() {
        const FROM: u32 = 65_536;
        let readings = [
            (0, FROM, 0),
            (625, FROM, 0),
            (1_254, FROM + 1, 0),
            (1_880, FROM + 1, 0),
            (2_505, FROM + 2, 0),
            (5_003, FROM + 3, 0),
            (9_380, FROM + 4, 0),
            (19_379, FROM + 5, 0),
        ];
        assert_eq!(last_moved(&readings), (0, 19_379));
    }

    /// What a Windows host counted of a peer whose window stood open for five seconds with nothing
    /// sent into it, then took the 65,281 bytes that filled it, and read nothing: those are what the
    /// peer took, and none of the probes after them. CONTROL: the count grew to the last. Turned red by
    /// a count told as the stack has it, and by one that leaves out what filled the window.
    #[test]
    fn what_fills_a_window_is_taken_and_the_probes_after_it_are_not() {
        const FROM: u32 = 200_000;
        const FILLED: u32 = FROM + 65_281;
        let readings = [
            (0, FROM, 65_280),
            (5_003, FROM, 65_280),
            (5_628, FILLED, 0),
            (6_251, FILLED + 1, 0),
            (7_503, FILLED + 2, 0),
            (10_001, FILLED + 3, 0),
            (14_379, FILLED + 4, 0),
        ];
        assert_eq!(last_moved(&readings), (5_628, 14_379));
        let taken = TakenByPeer::new();
        let told = readings.map(|(_, count, window)| taken.of(count, window == 0));
        assert_eq!(told, [FROM, FROM, FILLED, FILLED, FILLED, FILLED, FILLED]);
    }

    /// Three peers whose window is shut at every reading: one that reads nothing, and one each that
    /// opened a window of 768 and of 300 bytes between two readings and took all of it. What the first
    /// is said to have taken stands from its first reading, and what the other two are said to have
    /// taken moves by those bytes at the reading after them and by none of the probes. Turned red by a
    /// rule that takes an opening smaller than a segment for probes, or a probe for bytes taken.
    #[test]
    fn a_small_window_filled_between_two_readings_was_taken_and_a_probe_was_not() {
        const FROM: u32 = 65_536;
        for opened in [0, 768, 300] {
            let taken = TakenByPeer::new();
            // One probe, the opening filled, and two probes more.
            let counts = [0, 1, 1 + opened, 2 + opened, 3 + opened];
            let told = counts.map(|count| taken.of(FROM + count, true) - FROM);
            let after = if opened == 0 { 0 } else { 1 + opened };
            assert_eq!(told, [0, 0, after, after, after], "a window of {opened}");
        }
    }

    /// A window that opened and shut again between two readings let its smallest opening go at the
    /// least, which the peer took; one found open tells the count as the stack has it, the bytes probed
    /// among it; and the probes after either are left out again. So over the wrap of the count, and of the bits
    /// it is kept in. Turned red by a rule that takes all a shut window grew by for probes.
    #[test]
    fn a_window_that_opened_between_two_readings_was_read_for() {
        for from in [0, 9, SHUT - 2, SHUT, u32::MAX - 1] {
            let taken = TakenByPeer::new();
            let at = |bytes: u32| from.wrapping_add(bytes);
            let readings = [
                (at(0), true, at(0)),
                (at(2), true, at(0)),
                (at(2 + SMALLEST_OPENING), true, at(2 + SMALLEST_OPENING)),
                (at(3 + SMALLEST_OPENING), true, at(2 + SMALLEST_OPENING)),
                (at(3 + SMALLEST_OPENING), false, at(3 + SMALLEST_OPENING)),
                (at(4 + SMALLEST_OPENING), true, at(4 + SMALLEST_OPENING)),
                (at(5 + SMALLEST_OPENING), true, at(4 + SMALLEST_OPENING)),
            ];
            for (count, shut, told) in readings {
                assert_eq!(taken.of(count, shut), told, "{from:#x}: {count:#x}");
            }
        }
    }

    #[test]
    fn a_filetime_reads_as_the_time_since_the_unix_epoch() {
        assert_eq!(filetime_since_unix_epoch(FILETIME_UNIX_EPOCH), Some((0, 0)));
        // 1.5 s and 300 ns past the epoch.
        assert_eq!(
            filetime_since_unix_epoch(FILETIME_UNIX_EPOCH + 15_000_003),
            Some((1, 500_000_300))
        );
        // 2001-09-09T01:46:40Z, the Unix time 1_000_000_000.
        assert_eq!(
            filetime_since_unix_epoch(FILETIME_UNIX_EPOCH + 1_000_000_000 * FILETIME_PER_SECOND),
            Some((1_000_000_000, 0))
        );
    }

    /// A stream whose peer ended its half is told of by that alone while it has no room, and by its
    /// room once it has some or has failed, whether or not input was asked for. The flags are
    /// `winsock2.h`'s. Turned red by an end of the peer's half read as room, which a full stream's
    /// writer would take for leave to write for as long as the peer reads nothing.
    #[test]
    fn a_peers_ended_half_is_no_room() {
        const ERR: i16 = 0x1;
        const HUP: i16 = 0x2;
        const WRITE: i16 = 0x10;
        const READ: i16 = 0x100;
        let told = |flags| woke_to_write(flags, WRITE | ERR, READ);
        assert_eq!(told(0), WriteWake::Spent);
        assert_eq!(told(HUP), WriteWake::PeerLeft);
        assert_eq!(told(HUP | READ), WriteWake::Input);
        assert_eq!(told(HUP | WRITE), WriteWake::Room);
        assert_eq!(told(HUP | ERR), WriteWake::Room, "the write reports it");
        assert_eq!(told(READ | WRITE), WriteWake::Room);
        assert_eq!(woke_to_write(HUP, WRITE | ERR, 0), WriteWake::PeerLeft);
    }

    #[test]
    fn a_filetime_before_1970_is_refused() {
        assert_eq!(filetime_since_unix_epoch(FILETIME_UNIX_EPOCH - 1), None);
        assert_eq!(filetime_since_unix_epoch(0), None);
    }

    #[test]
    fn the_two_halves_of_a_filetime_spell_one_count() {
        assert_eq!(filetime_intervals(0, 0), 0);
        assert_eq!(filetime_intervals(1, 0), 1);
        assert_eq!(filetime_intervals(0, 1), 1 << 32);
        assert_eq!(filetime_intervals(u32::MAX, u32::MAX), u64::MAX);
    }
}

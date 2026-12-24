// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! WHAT A TCP CONNECTION DID UNDER ITS ZENOH SESSION: the receive windows, the
//! acknowledgements, the kinds of retransmission, and each attempt to connect.
//!
//! Much of what a zenoh user sees as a stall or a delay is TCP's: a receiver
//! that closed its window, a sender held at the window's edge, segments resent
//! after a timeout, a small segment waiting for a delayed acknowledgement, a
//! connection refused or never answered. The reassembler counts retransmitted
//! and overlapping bytes per direction (`crate::tcp::StreamAnomalies`) and
//! reads no acknowledgement; this module reads every segment's header beside it
//! and keeps, per direction:
//!
//! * the spans of a ZERO WINDOW: from the first segment advertising a window of
//!   0 to the next advertising more;
//! * WINDOW FULL: a data segment whose end reaches the edge of the window the
//!   peer last advertised, scaled by the shift both SYNs agreed (RFC 7323), and
//!   `None` where the capture lacks a SYN, since the scale is then unknown;
//! * DUPLICATE ACKS: a segment with no data, no SYN, FIN or RST, acknowledging
//!   what the direction's previous acknowledgement did with the same window,
//!   while the peer has data outstanding;
//! * RETRANSMISSIONS by kind: SPURIOUS when the peer had already acknowledged
//!   the data; FAST when the peer sent two or more duplicate acknowledgements
//!   of its start and the last within 20 ms, as Wireshark's TCP analysis
//!   draws it, or any duplicate acknowledgement of its start when the resend
//!   came sooner after the data's first transmission than [`RTO_MIN_NS`];
//!   PROBE when it came that soon and the peer had sent no duplicate
//!   acknowledgement of its start; TIMEOUT otherwise. A keep-alive (one byte
//!   or none just below the next sequence number) is none of them. Each
//!   carries the time from its data's first transmission, and is marked when
//!   a later D-SACK from the peer says it was not needed;
//! * the gap from a SMALL segment (shorter than the receiver's stated maximum
//!   segment size, 536 when the SYN was not seen) to the acknowledgement that
//!   covers it, as its median and maximum: Nagle's algorithm meeting a delayed
//!   acknowledgement shows as gaps near 40 ms or 200 ms;
//! * the SEND BURSTS: from the direction's first data after the handshake, and
//!   from each data segment it sends after an idle of at least
//!   [`IDLE_RESTART_NS`] with nothing outstanding, the new data segments and
//!   bytes of each round trip (each FLIGHT) that follows, until the next
//!   burst. A congestion window that restarts after an idle (RFC 5681,
//!   section 4.1) and grows again shows as flights of 10, 20, 40 segments;
//! * the COPIES: segments read again off another capture interface, folded
//!   into the transmission they copy ([`crate::tcp::SegmentCopies`]) and
//!   counted, so a connection captured on two interfaces counts no
//!   retransmission, duplicate acknowledgement or retried SYN it did not have;
//!
//! and per connection ATTEMPT: how many SYNs it took and how far apart, what
//! answered (a SYN/ACK, a RST, or nothing the capture saw), the two intervals of
//! the handshake, and whether the attempt reused a four-tuple an earlier
//! attempt of the capture had used.
//!
//! # Where the handshake's time was measured
//!
//! Both intervals are taken at the tap. A tap beside the opener measures the
//! round trip in SYN to SYN/ACK and almost nothing in SYN/ACK to ACK; a tap
//! beside the acceptor the reverse. Both are written, so a reader sees which
//! side the tap stood on from which one is large.
//!
//! # Which transmission a retransmission is timed from
//!
//! The first transmission of the data it resends. A retransmission timer
//! (RFC 6298, section 5) starts on a send with nothing outstanding and
//! restarts on an acknowledgement of new data, both at or after the first
//! transmission of the oldest data outstanding, and that is the data its
//! expiry resends (rule 5.4). So an expiry comes at least one timeout after
//! that transmission, and a resend sooner than the smallest timeout is not
//! one. The probe timer of RACK-TLP (RFC 8985, section 7) restarts on each
//! transmission of new data, and a tail loss probe with no new data to send
//! resends the last segment sent, so for a probe the last new data and the
//! resent data's first transmission are one instant. Timed from the last new
//! data instead, an expiry of a timer started long before it would read as a
//! probe. A direction remembers the first transmissions of the last
//! [`SENT_HELD`] segments of its data the peer has not acknowledged; a resend
//! of data older than those, or of a packet with no clock, is not timed, and so
//! is neither a probe nor fast for coming early.
//!
//! # What a D-SACK says of a retransmission
//!
//! A receiver that gets bytes it already holds reports them in the first
//! block of a SACK option (a D-SACK, RFC 2883), which tells the sender its
//! retransmission of them was not needed (RFC 3708). Here the first block,
//! when it lies below the acknowledgement or inside the second block, marks
//! the most recent retransmission of the acknowledged direction that holds it
//! and that no D-SACK marked before: the duplicate a receiver reports is the
//! copy that arrived second, the later transmission. The kind stays what the
//! resend was, so a probe the peer received twice is a probe that was not
//! needed. A D-SACK that names no retransmission the direction remembers (the
//! network duplicated a segment, or the retransmission is older than the last
//! [`RESENT_HELD`]) marks nothing.
//!
//! # Where a flight ends
//!
//! A flight begins with a new data segment and ends when the peer acknowledges
//! that segment; the next new data segment begins the next flight. This is the
//! round a sender's slow start counts (the HyStart round of RFC 9406: the data
//! sent before the acknowledgement of the round's first segment returns). A
//! retransmission, a keep-alive and a segment the capture saw twice are not new
//! data and are in no flight. Read at a tap beside the receiver the flights
//! are the same rounds, each seen half a round trip later. A capture taken on
//! the sending host before segmentation offload shows one large segment where
//! the wire carried several, which is why each flight carries its bytes too.
//!
//! Counted at ingest, so a retention ceiling does not move it, and bounded:
//! each list holds a fixed number and counts what it left out.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use crate::link::Segment;

/// Retransmission events, and zero-window spans, one direction keeps.
pub const EVENTS_HELD: usize = 64;
/// Connection attempts a flow keeps.
pub const ATTEMPTS_HELD: usize = 8;
/// SYN-to-SYN gaps an attempt keeps.
pub const SYN_GAPS_HELD: usize = 8;
/// Small segments awaiting their acknowledgement, per direction.
pub const PENDING_HELD: usize = 64;
/// Acknowledgement gaps one direction keeps for its median.
pub const GAPS_HELD: usize = 4096;
/// How recent the last duplicate acknowledgement must be for a retransmission
/// to be fast.
pub const FAST_RETRANSMIT_NS: u64 = 20_000_000;
/// The smallest retransmission timeout this reading holds a sender to: Linux's
/// `TCP_RTO_MIN`, 200 ms. A resend sooner than this after its data was first
/// sent is read as no timeout. A stack may be set lower (FreeBSD's default
/// floor is 30 ms), so each retransmission carries that time, and a reader
/// that holds a sender to a lower floor reads it as a timeout from there.
pub const RTO_MIN_NS: u64 = 200_000_000;
/// First transmissions of unacknowledged data one direction remembers, to time
/// a retransmission from.
pub const SENT_HELD: usize = 64;
/// Retransmissions one direction remembers for a later D-SACK to mark.
pub const RESENT_HELD: usize = 16;
/// The maximum segment size a receiver is held to when its SYN was not seen
/// (RFC 9293, section 3.7.1).
pub const DEFAULT_MSS: u16 = 536;
/// The idle, with nothing outstanding, after which a direction's next data
/// segment begins a send burst. RFC 5681 (section 4.1) restarts the congestion
/// window after an idle longer than the retransmission timeout, so the idle is
/// [`RTO_MIN_NS`]. A burst names the idle it followed, so a reader that holds
/// a sender to a longer timeout reads past the shorter ones.
pub const IDLE_RESTART_NS: u64 = RTO_MIN_NS;
/// Send bursts of two flights or more one direction keeps.
pub const BURSTS_HELD: usize = 16;
/// Flights a burst keeps.
pub const FLIGHTS_HELD: usize = 16;

/// `a` before `b` in sequence space.
fn seq_lt(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) < 0
}

/// `a` at or before `b` in sequence space.
fn seq_le(a: u32, b: u32) -> bool {
    a == b || seq_lt(a, b)
}

/// The kind of a retransmission. The closed set the documents write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retransmit {
    /// Resent with no sign the peer asked for it, at least [`RTO_MIN_NS`]
    /// after its data was first sent or at a time not known: a timer ran out.
    Timeout,
    /// Resent after the peer's duplicate acknowledgements of it.
    Fast,
    /// Resent although the peer had already acknowledged it.
    Spurious,
    /// Resent sooner than [`RTO_MIN_NS`] after its data was first sent, the
    /// peer having asked for nothing: no retransmission timer could have run
    /// out, and a tail loss probe (RFC 8985, section 7) is what resends so.
    Probe,
}

/// How many kinds [`Retransmit`] has.
pub const RETRANSMIT_KINDS: usize = 4;

impl Retransmit {
    /// The word this kind is written as.
    pub const fn name(self) -> &'static str {
        match self {
            Retransmit::Timeout => "timeout",
            Retransmit::Fast => "fast",
            Retransmit::Spurious => "spurious",
            Retransmit::Probe => "probe",
        }
    }

    /// Where this kind is counted in [`Half::retransmits`] and
    /// [`Half::dsacked`], the order of [`Self::all`].
    pub const fn index(self) -> usize {
        match self {
            Retransmit::Timeout => 0,
            Retransmit::Fast => 1,
            Retransmit::Spurious => 2,
            Retransmit::Probe => 3,
        }
    }

    /// Every kind, from an exhaustive match.
    pub fn all() -> [Retransmit; RETRANSMIT_KINDS] {
        let one = |r: Retransmit| match r {
            Retransmit::Timeout => Retransmit::Timeout,
            Retransmit::Fast => Retransmit::Fast,
            Retransmit::Spurious => Retransmit::Spurious,
            Retransmit::Probe => Retransmit::Probe,
        };
        [
            one(Retransmit::Timeout),
            one(Retransmit::Fast),
            one(Retransmit::Spurious),
            one(Retransmit::Probe),
        ]
    }

    /// Every word, sorted.
    pub fn names() -> Vec<&'static str> {
        let mut words: Vec<&'static str> = Self::all().iter().map(|r| r.name()).collect();
        words.sort_unstable();
        words
    }
}

/// What answered a connection attempt. The closed set the documents write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SynAnswer {
    /// A SYN/ACK.
    SynAck,
    /// A RST: no listener, or a filter.
    Rst,
    /// Nothing the capture saw.
    None,
}

impl SynAnswer {
    /// The word this answer is written as.
    pub const fn name(self) -> &'static str {
        match self {
            SynAnswer::SynAck => "syn_ack",
            SynAnswer::Rst => "rst",
            SynAnswer::None => "none",
        }
    }

    /// Every word, sorted, from an exhaustive match.
    pub fn names() -> Vec<&'static str> {
        let one = |a: SynAnswer| match a {
            SynAnswer::SynAck => SynAnswer::SynAck,
            SynAnswer::Rst => SynAnswer::Rst,
            SynAnswer::None => SynAnswer::None,
        };
        let mut words: Vec<&'static str> = [
            one(SynAnswer::SynAck),
            one(SynAnswer::Rst),
            one(SynAnswer::None),
        ]
        .iter()
        .map(|a| a.name())
        .collect();
        words.sort_unstable();
        words
    }
}

/// Where a moment of the connection was: its capture-global packet and the
/// capture's clock there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// The packet.
    pub packet: usize,
    /// The capture's instant, nanoseconds, when the packet had one.
    pub at_ns: Option<u64>,
}

/// One retransmission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    /// Its kind.
    pub kind: Retransmit,
    /// The segment that resent.
    pub at: Moment,
    /// From the first transmission of the data it resent to it; `None` when
    /// the direction no longer remembers that transmission or a clock is
    /// missing.
    pub since_sent_ns: Option<u64>,
    /// A later D-SACK from the peer reported its bytes received twice: it was
    /// not needed.
    pub dsack: bool,
}

/// A retransmission a later D-SACK may mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Resent {
    start: u32,
    end: u32,
    kind: Retransmit,
    /// Its place in [`Half::events`], when it is listed there.
    event: Option<usize>,
    dsack: bool,
}

/// One span of a zero window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// The first segment that advertised 0.
    pub start: Moment,
    /// The next segment that advertised more, `None` while the window stayed 0.
    pub end: Option<Moment>,
}

/// One attempt to open the connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    /// The opener's direction is `a`.
    pub opener_is_a: bool,
    /// The first SYN.
    pub first_syn: Moment,
    /// The last SYN, the one an answer is measured from.
    last_syn: Moment,
    /// The SYNs the attempt took, its retries included.
    pub syns: u32,
    /// The gaps between successive SYNs, the first few.
    pub syn_gaps_ns: Vec<u64>,
    /// The opener's initial sequence number.
    isn: u32,
    /// What answered.
    pub answer: SynAnswer,
    /// The segment that answered.
    pub answered_at: Option<Moment>,
    /// The acceptor's initial sequence number, from its SYN/ACK.
    acceptor_isn: Option<u32>,
    /// The last SYN to its answer, at the tap.
    pub syn_to_answer_ns: Option<u64>,
    /// The SYN/ACK to the opener's acknowledgement of it, at the tap.
    pub answer_to_ack_ns: Option<u64>,
    /// An earlier attempt of the capture had used this four-tuple.
    pub port_reuse: bool,
}

/// The new data one round trip of a send burst carried.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flight {
    /// The new data segments.
    pub segments: u64,
    /// Their payload bytes.
    pub bytes: u64,
}

/// One send burst: a direction's data from its first segment after the
/// handshake, or after an idle, to the next burst.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Burst {
    /// The segment that began it.
    pub start: Moment,
    /// The idle it followed, from the direction's previous data segment;
    /// `None` for the connection's first data.
    pub idle_ns: Option<u64>,
    /// Its flights in order, the first few.
    pub flights: Vec<Flight>,
    /// Flights past that bound.
    pub flights_more: u64,
}

impl Burst {
    /// A new flight beginning with a segment of `bytes`.
    fn open_flight(&mut self, bytes: u64) {
        if self.flights.len() < FLIGHTS_HELD {
            self.flights.push(Flight { segments: 1, bytes });
        } else {
            self.flights_more += 1;
        }
    }

    /// One more segment of `bytes` in the current flight.
    fn add(&mut self, bytes: u64) {
        // A flight past the bound is counted and not filled.
        if self.flights_more == 0 {
            if let Some(f) = self.flights.last_mut() {
                f.segments += 1;
                f.bytes += bytes;
            }
        }
    }
}

/// Where a direction's open send burst is held.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum OpenBurst {
    /// None is open: no burst began, as when the capture joined the connection
    /// and the direction has not gone idle since.
    #[default]
    No,
    /// In its first flight, held here and in no list: a burst that ends within
    /// one flight shows no growth and is only counted.
    First(Burst),
    /// Past its first flight, the last of `Half::bursts`.
    Listed,
    /// Past its first flight with the list full: its flights are not kept.
    Unlisted,
}

/// What one direction of a connection did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Half {
    /// Its SYN was seen.
    pub saw_syn: bool,
    /// The Window Scale its SYN offered.
    pub offered_scale: Option<u8>,
    /// The maximum segment size its SYN stated.
    pub mss: Option<u16>,
    /// The spans of a zero window, the first few.
    pub zero_spans: Vec<Span>,
    /// Every span of a zero window.
    pub zero_count: u64,
    /// Data segments that reached the edge of the peer's window; `None` while
    /// the scale is unknown.
    pub window_full: Option<u64>,
    /// Duplicate acknowledgements.
    pub dup_acks: u64,
    /// Segments read again off another capture interface, folded into the
    /// transmission they copy and observed no further
    /// ([`TcpFacts::observe_sighting`]).
    pub folded_copies: u64,
    /// Segments given up from those remembered to fold copies into while a
    /// copy of them could still be read off another interface
    /// ([`crate::tcp::SegmentCopies::given_up`]): such a copy is observed as
    /// a transmission, so `folded_copies` may be short by as many, and the
    /// retransmissions and SYNs long.
    pub copies_given_up: u64,
    /// The last acknowledgement seen.
    pub last_ack: Option<Moment>,
    /// Retransmissions by kind, in the order of [`Retransmit::all`].
    pub retransmits: [u64; RETRANSMIT_KINDS],
    /// Retransmissions a later D-SACK from the peer reported as not needed,
    /// by kind, those past the list's bound included.
    pub dsacked: [u64; RETRANSMIT_KINDS],
    /// The retransmissions, the first few.
    pub events: Vec<Event>,
    /// The retransmissions and zero-window spans past the lists' bound.
    pub more: u64,
    /// Small-segment acknowledgement gaps, nanoseconds, the first few thousand.
    pub gaps: Vec<u64>,
    /// Gaps past that bound.
    pub gaps_more: u64,
    /// The send bursts that reached a second flight, the first few.
    pub bursts: Vec<Burst>,
    /// Every send burst, those that ended within one flight included.
    pub burst_count: u64,
    /// Bursts of two flights or more past the list's bound.
    pub bursts_more: u64,
    open: OpenBurst,
    /// The end of the current flight's first segment, until the peer
    /// acknowledges it; `None` then, so the next new data begins a flight.
    flight_mark: Option<u32>,
    /// The direction has sent data, and the instant of the last it sent.
    sent_data: bool,
    last_data_ns: Option<u64>,
    next_seq: Option<u32>,
    ack: Option<u32>,
    window: Option<u16>,
    zero_open: bool,
    dup_run: u32,
    dup_last_ns: Option<u64>,
    pending: VecDeque<(u32, u64)>,
    /// The first transmission of each unacknowledged data segment: its start,
    /// its end and the instant, in sequence order.
    sent: VecDeque<(u32, u32, u64)>,
    /// The last retransmissions, for a D-SACK to mark.
    resent: VecDeque<Resent>,
}

impl Half {
    /// The gap median and maximum, nanoseconds.
    pub fn gap_median_max(&self) -> Option<(u64, u64)> {
        let mut sorted = self.gaps.clone();
        sorted.sort_unstable();
        let max = *sorted.last()?;
        Some((sorted[sorted.len() / 2], max))
    }

    /// The bursts that ended, or so far stand, within one flight.
    pub fn one_flight(&self) -> u64 {
        self.burst_count - self.bursts.len() as u64 - self.bursts_more
    }

    /// A new data segment of `bytes` ending at `end`, at `at`; `quiet` when
    /// the peer had acknowledged everything the direction sent before it.
    fn send(&mut self, end: u32, bytes: u64, at: Moment, quiet: bool) {
        let idle_ns = match (self.last_data_ns, at.at_ns) {
            (Some(f), Some(t)) if t >= f => Some(t - f),
            _ => None,
        };
        let begins = quiet
            && if self.sent_data {
                idle_ns.is_some_and(|i| i >= IDLE_RESTART_NS)
            } else {
                // The connection's first data: a burst only when the handshake
                // was seen, since joined later it is no first.
                self.saw_syn
            };
        if begins {
            self.burst_count += 1;
            self.open = OpenBurst::First(Burst {
                start: at,
                idle_ns: if self.sent_data { idle_ns } else { None },
                flights: alloc::vec![Flight { segments: 1, bytes }],
                flights_more: 0,
            });
            self.flight_mark = Some(end);
        } else if self.flight_mark.is_none() && !matches!(self.open, OpenBurst::No) {
            self.flight_mark = Some(end);
            match core::mem::take(&mut self.open) {
                OpenBurst::First(mut b) => {
                    b.open_flight(bytes);
                    self.open = if self.bursts.len() < BURSTS_HELD {
                        self.bursts.push(b);
                        OpenBurst::Listed
                    } else {
                        self.bursts_more += 1;
                        OpenBurst::Unlisted
                    };
                }
                OpenBurst::Listed => {
                    if let Some(b) = self.bursts.last_mut() {
                        b.open_flight(bytes);
                    }
                    self.open = OpenBurst::Listed;
                }
                other => self.open = other,
            }
        } else {
            match &mut self.open {
                OpenBurst::First(b) => b.add(bytes),
                OpenBurst::Listed => {
                    if let Some(b) = self.bursts.last_mut() {
                        b.add(bytes);
                    }
                }
                OpenBurst::No | OpenBurst::Unlisted => {}
            }
        }
        self.sent_data = true;
        self.last_data_ns = at.at_ns;
    }

    /// A retransmission of `start..end`, remembered for a D-SACK.
    fn record(
        &mut self,
        kind: Retransmit,
        at: Moment,
        since_sent_ns: Option<u64>,
        start: u32,
        end: u32,
    ) {
        self.retransmits[kind.index()] += 1;
        let event = if self.events.len() < EVENTS_HELD {
            self.events.push(Event {
                kind,
                at,
                since_sent_ns,
                dsack: false,
            });
            Some(self.events.len() - 1)
        } else {
            self.more += 1;
            None
        };
        if self.resent.len() == RESENT_HELD {
            self.resent.pop_front();
        }
        self.resent.push_back(Resent {
            start,
            end,
            kind,
            event,
            dsack: false,
        });
    }

    /// When the data at `seq` was first sent, while it is remembered.
    fn first_sent(&self, seq: u32) -> Option<u64> {
        self.sent
            .iter()
            .find(|&&(start, end, _)| seq_le(start, seq) && seq_lt(seq, end))
            .map(|&(_, _, at)| at)
    }

    /// New data `start..end` sent for the first time at `at_ns`.
    fn first_sending(&mut self, start: u32, end: u32, at_ns: u64) {
        // The oldest goes first: a timer's expiry resends the oldest, and at
        // least one timeout has passed since it was sent whether or not it is
        // remembered, while a probe resends the newest.
        if self.sent.len() == SENT_HELD {
            self.sent.pop_front();
        }
        self.sent.push_back((start, end, at_ns));
    }

    /// The peer acknowledged everything before `ack`.
    fn acknowledged(&mut self, ack: u32) {
        while self
            .sent
            .front()
            .is_some_and(|&(_, end, _)| seq_le(end, ack))
        {
            self.sent.pop_front();
        }
    }

    /// The peer reported `left..right` received twice: the most recent
    /// retransmission that holds it and no D-SACK marked is marked.
    fn dsack(&mut self, left: u32, right: u32) {
        let Some(r) = self
            .resent
            .iter_mut()
            .rev()
            .find(|r| !r.dsack && seq_le(r.start, left) && seq_le(right, r.end))
        else {
            return;
        };
        r.dsack = true;
        self.dsacked[r.kind.index()] += 1;
        if let Some(e) = r.event.and_then(|i| self.events.get_mut(i)) {
            e.dsack = true;
        }
    }
}

/// What one TCP flow did, `a` then `b`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TcpFacts {
    halves: [Half; 2],
    attempts: Vec<Attempt>,
    attempts_more: u64,
    /// Whether the most recent attempt is the one held last (false when it
    /// was past the bound).
    current_held: bool,
    /// The segments the flow remembers to tell a copy from a transmission.
    /// The flow's and not a connection's: a SYN that begins a new connection
    /// on the four-tuple has its copy on another interface still to come.
    copies: crate::tcp::SegmentCopies,
}

impl Half {
    /// Bytes the direction's facts hold on the heap.
    fn allocated_bytes(&self) -> usize {
        use wz_session_core::heap_account::vec_bytes;
        // By name, so a list added to the facts is counted or does not compile.
        let Self {
            zero_spans,
            events,
            gaps,
            bursts,
            open,
            pending,
            sent,
            resent,
            saw_syn: _,
            offered_scale: _,
            mss: _,
            zero_count: _,
            window_full: _,
            dup_acks: _,
            folded_copies: _,
            copies_given_up: _,
            last_ack: _,
            retransmits: _,
            dsacked: _,
            more: _,
            gaps_more: _,
            burst_count: _,
            bursts_more: _,
            flight_mark: _,
            sent_data: _,
            last_data_ns: _,
            next_seq: _,
            ack: _,
            window: _,
            zero_open: _,
            dup_run: _,
            dup_last_ns: _,
        } = self;
        let first = match open {
            OpenBurst::First(burst) => vec_bytes(&burst.flights),
            OpenBurst::No | OpenBurst::Listed | OpenBurst::Unlisted => 0,
        };
        vec_bytes(zero_spans)
            + vec_bytes(events)
            + vec_bytes(gaps)
            + vec_bytes(bursts)
            + bursts
                .iter()
                .map(|burst| vec_bytes(&burst.flights))
                .sum::<usize>()
            + first
            + pending.capacity() * core::mem::size_of::<(u32, u64)>()
            + sent.capacity() * core::mem::size_of::<(u32, u32, u64)>()
            + resent.capacity() * core::mem::size_of::<Resent>()
    }
}

impl TcpFacts {
    /// Bytes the facts hold on the heap: every list of them, each bounded.
    pub(crate) fn allocated_bytes(&self) -> usize {
        use wz_session_core::heap_account::vec_bytes;
        self.halves.iter().map(Half::allocated_bytes).sum::<usize>()
            + vec_bytes(&self.attempts)
            + self
                .attempts
                .iter()
                .map(|attempt| vec_bytes(&attempt.syn_gaps_ns))
                .sum::<usize>()
            + self.copies.allocated_bytes()
    }

    /// Direction `a`'s facts, then `b`'s.
    pub fn halves(&self) -> &[Half; 2] {
        &self.halves
    }

    /// The connection attempts, the first few.
    pub fn attempts(&self) -> &[Attempt] {
        &self.attempts
    }

    /// How long a message takes from the capture to each end and one back, `a`'s
    /// then `b`'s, as the first connection's opening took it: the SYN to the
    /// SYN/ACK for the end that accepted, the SYN/ACK to its acknowledgement for
    /// the one that opened. `None` where the capture did not see that. The first
    /// connection's and no later one's, so what is read by it does not move as
    /// the capture grows.
    pub fn round_trips_ns(&self) -> [Option<u64>; 2] {
        match self.attempts.first() {
            Some(first) if first.answer == SynAnswer::SynAck => {
                let (opener, acceptor) = (first.answer_to_ack_ns, first.syn_to_answer_ns);
                if first.opener_is_a {
                    [opener, acceptor]
                } else {
                    [acceptor, opener]
                }
            }
            _ => [None, None],
        }
    }

    /// Attempts past that bound.
    pub fn attempts_more(&self) -> u64 {
        self.attempts_more
    }

    /// The shift the windows direction `d` (0 for `a`) advertises are read
    /// under: the one its SYN offered when both SYNs offered one, 0 when both
    /// SYNs were seen and either offered none, `None` when a SYN was not seen.
    pub fn window_scale(&self, d: usize) -> Option<u8> {
        self.scale(d)
    }

    /// The shift `d`'s windows are scaled by: the one its SYN offered when both
    /// SYNs offered one, 0 when both SYNs were seen and either offered none,
    /// `None` when a SYN was not seen.
    fn scale(&self, d: usize) -> Option<u8> {
        let [a, b] = &self.halves;
        if !(a.saw_syn && b.saw_syn) {
            return None;
        }
        match (a.offered_scale, b.offered_scale) {
            (Some(_), Some(_)) => self.halves[d].offered_scale.map(|s| s.min(14)),
            _ => Some(0),
        }
    }

    fn current(&mut self) -> Option<&mut Attempt> {
        if self.current_held {
            self.attempts.last_mut()
        } else {
            None
        }
    }

    /// One segment of the flow as the capture read it, off whichever interface:
    /// observed as [`Self::observe`] observes it when it is a transmission, and
    /// when it is a copy of one already observed, read off another interface
    /// ([`crate::tcp::SegmentCopies`]), counted in its direction's
    /// [`Half::folded_copies`] and observed no further, since the segment it
    /// copies was. A remembered segment given up while a copy of it may still
    /// come is counted in [`Half::copies_given_up`].
    pub fn observe_sighting(
        &mut self,
        s: &Segment<'_>,
        at_ns: Option<u64>,
    ) -> crate::tcp::Sighting {
        let d = usize::from(!s.from_low);
        let given_up = self.copies.given_up()[d];
        let sighting = self.copies.sight(s);
        match sighting {
            crate::tcp::Sighting::Sent => self.observe(s.from_low, s, at_ns),
            crate::tcp::Sighting::Copy => self.halves[d].folded_copies += 1,
        }
        // After `observe`: a SYN that begins a new connection begins its
        // halves, and a copy given up now is misread in that connection.
        self.halves[d].copies_given_up += self.copies.given_up()[d] - given_up;
        sighting
    }

    /// One segment of the flow, travelling from `low` (`a_to_b`) or not, at the
    /// capture's `at_ns`.
    pub fn observe(&mut self, a_to_b: bool, s: &Segment<'_>, at_ns: Option<u64>) {
        let d = usize::from(!a_to_b);
        let p = 1 - d;
        let at = Moment {
            packet: s.packet_index,
            at_ns,
        };
        let since = |from: Option<u64>| match (from, at_ns) {
            (Some(f), Some(t)) if t >= f => Some(t - f),
            _ => None,
        };
        let len = s.payload.len() as u32;

        // The handshake.
        if s.syn && s.tcp.ack.is_none() {
            let retry = self.current().is_some_and(|c| {
                c.opener_is_a == a_to_b && c.isn == s.seq && c.answer == SynAnswer::None
            });
            if retry {
                let c = self.current().expect("held");
                c.syns += 1;
                if c.syn_gaps_ns.len() < SYN_GAPS_HELD {
                    if let Some(gap) = since(c.last_syn.at_ns) {
                        c.syn_gaps_ns.push(gap);
                    }
                }
                c.last_syn = at;
            } else {
                let port_reuse = !self.attempts.is_empty() || self.attempts_more > 0;
                if port_reuse {
                    // A new connection on the same four-tuple: its sequence
                    // spaces are new.
                    self.halves = Default::default();
                }
                let attempt = Attempt {
                    opener_is_a: a_to_b,
                    first_syn: at,
                    last_syn: at,
                    syns: 1,
                    syn_gaps_ns: Vec::new(),
                    isn: s.seq,
                    answer: SynAnswer::None,
                    answered_at: None,
                    acceptor_isn: None,
                    syn_to_answer_ns: None,
                    answer_to_ack_ns: None,
                    port_reuse,
                };
                if self.attempts.len() < ATTEMPTS_HELD {
                    self.attempts.push(attempt);
                    self.current_held = true;
                } else {
                    self.attempts_more += 1;
                    self.current_held = false;
                }
            }
        }
        if s.syn {
            let h = &mut self.halves[d];
            h.saw_syn = true;
            h.offered_scale = s.tcp.window_scale;
            h.mss = s.tcp.mss;
        }
        let acceptor = self
            .current()
            .is_some_and(|c| c.opener_is_a != a_to_b && c.answer == SynAnswer::None);
        if acceptor && (s.rst || (s.syn && s.tcp.ack.is_some())) {
            let c = self.current().expect("held");
            c.answer = if s.rst {
                SynAnswer::Rst
            } else {
                SynAnswer::SynAck
            };
            c.answered_at = Some(at);
            c.syn_to_answer_ns = since(c.last_syn.at_ns);
            if s.syn {
                c.acceptor_isn = Some(s.seq);
            }
        }
        if let (Some(ack), false) = (s.tcp.ack, s.syn) {
            if let Some(c) = self.current() {
                if c.opener_is_a == a_to_b
                    && c.answer == SynAnswer::SynAck
                    && c.answer_to_ack_ns.is_none()
                    && c.acceptor_isn.map(|i| i.wrapping_add(1)) == Some(ack)
                {
                    c.answer_to_ack_ns = since(c.answered_at.and_then(|m| m.at_ns));
                }
            }
        }

        // The acknowledgement and the window this segment advertises.
        if let Some(ack) = s.tcp.ack {
            if !s.syn && !s.rst {
                let window = s.tcp.window;
                let h = &mut self.halves[d];
                if window == 0 {
                    if !h.zero_open {
                        h.zero_open = true;
                        h.zero_count += 1;
                        if h.zero_spans.len() < EVENTS_HELD {
                            h.zero_spans.push(Span {
                                start: at,
                                end: None,
                            });
                        } else {
                            h.more += 1;
                        }
                    }
                } else if h.zero_open {
                    h.zero_open = false;
                    if h.zero_spans.len() as u64 == h.zero_count {
                        if let Some(span) = h.zero_spans.last_mut() {
                            span.end = Some(at);
                        }
                    }
                }
            }
            let peer_outstanding = self.halves[p].next_seq.is_some_and(|n| seq_lt(ack, n));
            let h = &mut self.halves[d];
            let duplicate = len == 0
                && !s.syn
                && !s.fin
                && !s.rst
                && h.ack == Some(ack)
                && h.window == Some(s.tcp.window)
                && peer_outstanding;
            if duplicate {
                h.dup_acks += 1;
                h.dup_run += 1;
                h.dup_last_ns = at_ns;
            } else if h.ack != Some(ack) {
                h.dup_run = 0;
            }
            h.ack = Some(ack);
            h.window = Some(s.tcp.window);
            h.last_ack = Some(at);
            // The peer's small segments this acknowledgement covers, and the
            // first segment of its current flight.
            let peer = &mut self.halves[p];
            if peer.flight_mark.is_some_and(|m| seq_le(m, ack)) {
                peer.flight_mark = None;
            }
            peer.acknowledged(ack);
            if let Some((left, right)) = s.tcp.dsack {
                peer.dsack(left, right);
            }
            while let Some(&(end, sent)) = peer.pending.front() {
                if !seq_le(end, ack) {
                    break;
                }
                peer.pending.pop_front();
                if let Some(gap) = at_ns.and_then(|t| t.checked_sub(sent)) {
                    if peer.gaps.len() < GAPS_HELD {
                        peer.gaps.push(gap);
                    } else {
                        peer.gaps_more += 1;
                    }
                }
            }
        }

        // The data this segment carries.
        let occupies = len + u32::from(s.syn) + u32::from(s.fin);
        if occupies == 0 {
            return;
        }
        let end = s.seq.wrapping_add(occupies);
        let scale_p = self.scale(p);
        let (peer_ack, peer_window, peer_dup_run, peer_dup_last, peer_mss) = {
            let q = &self.halves[p];
            (q.ack, q.window, q.dup_run, q.dup_last_ns, q.mss)
        };
        let h = &mut self.halves[d];
        let mut resent = false;
        if len > 0 {
            if let Some(next) = h.next_seq {
                let keepalive = len <= 1 && s.seq == next.wrapping_sub(1);
                if seq_lt(s.seq, next) && !keepalive {
                    resent = true;
                    let since_sent_ns = since(h.first_sent(s.seq));
                    let early = since_sent_ns.is_some_and(|gap| gap < RTO_MIN_NS);
                    // The peer's duplicate acknowledgements of its start, and
                    // whether they are the ones Wireshark reads as fast.
                    let asked = peer_ack == Some(s.seq) && peer_dup_run >= 1;
                    let recent_dups = peer_dup_run >= 2
                        && peer_dup_last
                            .zip(at_ns)
                            .is_some_and(|(dup, t)| t >= dup && t - dup <= FAST_RETRANSMIT_NS);
                    let kind = if peer_ack.is_some_and(|a| seq_le(end, a)) {
                        Retransmit::Spurious
                    } else if asked && (recent_dups || early) {
                        Retransmit::Fast
                    } else if early {
                        Retransmit::Probe
                    } else {
                        Retransmit::Timeout
                    };
                    h.record(kind, at, since_sent_ns, s.seq, end);
                }
            }
            // The bytes sent for the first time: all of new data, and the new
            // end of a resend that carried new data after the old.
            if let Some(t) = at_ns {
                let start = match h.next_seq {
                    Some(n) if seq_lt(s.seq, n) => seq_lt(n, end).then_some(n),
                    _ => Some(s.seq),
                };
                if let Some(start) = start {
                    h.first_sending(start, end, t);
                }
            }
            // The window's edge, under the peer's scale.
            match (scale_p, peer_ack, peer_window) {
                (Some(shift), Some(ack), Some(window)) => {
                    let edge = u64::from(window) << shift;
                    let full = u64::from(end.wrapping_sub(ack)) >= edge && edge > 0;
                    let count = h.window_full.get_or_insert(0);
                    if full {
                        *count += 1;
                    }
                }
                (Some(_), _, _) => {
                    h.window_full.get_or_insert(0);
                }
                _ => {}
            }
            // New data, not a retransmission nor a keep-alive, goes to the
            // send bursts; `quiet` when the peer had acknowledged all before it.
            let new_data = match h.next_seq {
                Some(n) => !seq_lt(s.seq, n),
                None => true,
            };
            if new_data {
                let quiet = h.next_seq.zip(peer_ack).is_some_and(|(n, a)| seq_le(n, a));
                h.send(end, u64::from(len), at, quiet);
            }
            let small = len < u32::from(peer_mss.unwrap_or(DEFAULT_MSS));
            if small && !resent && h.pending.len() < PENDING_HELD {
                if let Some(t) = at_ns {
                    h.pending.push_back((end, t));
                }
            }
        }
        // A `match`, not `is_none_or`, which is newer than this workspace's
        // MSRV (`Cargo.toml`).
        let advances = match h.next_seq {
            Some(n) => seq_lt(n, end),
            None => true,
        };
        if advances {
            h.next_seq = Some(end);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::link::{Checksums, Endpoint, IpFacts, LinkKind, TcpHeader, Tunnel};

    /// Connections that between them write every key and every word of a
    /// flow's `tcp`: an answered handshake with a zero window, each kind of
    /// retransmission and a small segment's gap; a refused attempt after a
    /// retried SYN; and an attempt nothing answered, reusing the port. For
    /// the field document's vocabulary gate, which only a `dissect` build has.
    #[cfg(feature = "dissect")]
    pub(crate) fn every_word() -> alloc::vec::Vec<TcpFacts> {
        let mut answered = TcpFacts::default();
        handshake(&mut answered);
        let zero = S {
            seq: 501,
            ack: Some(101),
            window: 0,
            packet: 3,
            ..S::default()
        };
        feed(&mut answered, zero, 1_000);
        feed(
            &mut answered,
            S {
                window: 500,
                packet: 4,
                ..zero
            },
            2_000,
        );
        let data = |seq: u32, len: usize, packet: usize| S {
            a_to_b: true,
            seq,
            ack: Some(501),
            window: 502,
            len,
            packet,
            ..S::default()
        };
        let ack = |n: u32, packet: usize| S {
            seq: 501,
            ack: Some(n),
            window: 500,
            packet,
            ..S::default()
        };
        feed(&mut answered, data(101, 10, 5), 3_000);
        feed(&mut answered, data(111, 100, 6), 4_000);
        feed(&mut answered, ack(111, 7), 40_000_000);
        feed(&mut answered, ack(111, 8), 40_100_000);
        feed(&mut answered, ack(111, 9), 40_200_000);
        feed(&mut answered, data(111, 100, 10), 41_000_000);
        feed(&mut answered, ack(211, 11), 42_000_000);
        feed(&mut answered, data(111, 100, 12), 43_000_000);
        feed(&mut answered, data(211, 100, 13), 44_000_000);
        feed(&mut answered, data(211, 100, 14), 400_000_000);
        // Acknowledged, new data and the same resent 8 ms later with nothing
        // asked: a probe, which the peer then reports received twice.
        feed(&mut answered, ack(311, 15), 401_000_000);
        feed(&mut answered, data(311, 100, 16), 500_000_000);
        feed(&mut answered, data(311, 100, 17), 508_000_000);
        feed(
            &mut answered,
            S {
                dsack: Some((311, 411)),
                ..ack(411, 18)
            },
            510_000_000,
        );

        let mut refused = TcpFacts::default();
        let syn = S {
            a_to_b: true,
            seq: 100,
            syn: true,
            ..S::default()
        };
        feed(&mut refused, syn, 0);
        feed(&mut refused, S { packet: 1, ..syn }, 1_000_000_000);
        let rst = S {
            rst: true,
            ack: Some(101),
            packet: 2,
            ..S::default()
        };
        feed(&mut refused, rst, 1_000_100_000);
        feed(
            &mut refused,
            S {
                seq: 7000,
                packet: 3,
                ..syn
            },
            2_000_000_000,
        );
        alloc::vec![answered, refused]
    }

    const PAYLOAD: [u8; 1500] = [0u8; 1500];

    /// The parts of one segment a test varies.
    #[derive(Clone, Copy, Default)]
    struct S {
        a_to_b: bool,
        seq: u32,
        syn: bool,
        fin: bool,
        rst: bool,
        ack: Option<u32>,
        window: u16,
        scale: Option<u8>,
        mss: Option<u16>,
        len: usize,
        packet: usize,
        interface: Option<u32>,
        dsack: Option<(u32, u32)>,
    }

    fn feed(f: &mut TcpFacts, s: S, at_ns: u64) {
        with_segment(s, |segment| f.observe(s.a_to_b, segment, Some(at_ns)));
    }

    /// `s` as the dissection hands it over, read off `s.interface`.
    fn sight(f: &mut TcpFacts, s: S, at_ns: u64) -> crate::tcp::Sighting {
        with_segment(s, |segment| f.observe_sighting(segment, Some(at_ns)))
    }

    /// `with` given the segment `s` describes.
    fn with_segment<R>(s: S, with: impl FnOnce(&Segment<'_>) -> R) -> R {
        let flow = crate::link::flow_key(
            Endpoint::new(&[10, 0, 0, 1], 43210),
            Endpoint::new(&[10, 0, 0, 2], 7447),
            LinkKind::Tcp,
        );
        let segment = Segment {
            flow,
            from_low: s.a_to_b,
            seq: s.seq,
            syn: s.syn,
            fin: s.fin,
            rst: s.rst,
            payload: &PAYLOAD[..s.len],
            packet_index: s.packet,
            checksums: Checksums {
                ip: None,
                transport: None,
                tunnel: None,
            },
            tunnel: Tunnel::none(),
            ip: IpFacts {
                interface: s.interface.map(|id| crate::ip_facts::PacketInterface {
                    section: 0,
                    id,
                    resolution: crate::capture_time::TsResolution::MICROS,
                }),
                ..IpFacts::default()
            },
            tcp: TcpHeader {
                ack: s.ack,
                window: s.window,
                window_scale: s.scale,
                mss: s.mss,
                dsack: s.dsack,
            },
        };
        with(&segment)
    }

    /// The opener's SYN, the acceptor's SYN/ACK and the opener's ACK, both
    /// offering a scale: the attempt is answered, both intervals are taken and
    /// each direction reads its own shift.
    fn handshake(f: &mut TcpFacts) {
        let syn = S {
            a_to_b: true,
            seq: 100,
            syn: true,
            window: 64240,
            scale: Some(7),
            mss: Some(1460),
            ..S::default()
        };
        feed(f, syn, 0);
        let syn_ack = S {
            seq: 500,
            syn: true,
            ack: Some(101),
            window: 65160,
            scale: Some(8),
            mss: Some(1400),
            packet: 1,
            ..S::default()
        };
        feed(f, syn_ack, 180_000);
        let ack = S {
            a_to_b: true,
            seq: 101,
            ack: Some(501),
            window: 502,
            packet: 2,
            ..S::default()
        };
        feed(f, ack, 220_000);
    }

    #[test]
    fn an_answered_handshake_takes_both_intervals_and_each_directions_scale() {
        let mut f = TcpFacts::default();
        handshake(&mut f);
        let a = &f.attempts()[0];
        assert_eq!(a.answer, SynAnswer::SynAck);
        assert_eq!(a.syns, 1);
        assert_eq!(a.syn_to_answer_ns, Some(180_000));
        assert_eq!(a.answer_to_ack_ns, Some(40_000));
        assert_eq!(f.round_trips_ns(), [Some(40_000), Some(180_000)]);
        assert!(!a.port_reuse);
        assert_eq!(f.window_scale(0), Some(7));
        assert_eq!(f.window_scale(1), Some(8));
        assert_eq!(f.halves()[1].mss, Some(1400));
    }

    #[test]
    fn a_refused_and_retried_attempt_says_so_and_a_lone_syn_is_unanswered() {
        let syn = S {
            a_to_b: true,
            seq: 100,
            syn: true,
            ..S::default()
        };
        let mut f = TcpFacts::default();
        feed(&mut f, syn, 0);
        feed(&mut f, S { packet: 1, ..syn }, 1_000_000_000);
        let rst = S {
            rst: true,
            ack: Some(101),
            packet: 2,
            ..S::default()
        };
        feed(&mut f, rst, 1_000_300_000);
        let a = &f.attempts()[0];
        assert_eq!((a.syns, a.answer), (2, SynAnswer::Rst));
        assert_eq!(a.syn_gaps_ns, alloc::vec![1_000_000_000]);
        assert_eq!(a.syn_to_answer_ns, Some(300_000), "from the last SYN");

        let mut lone = TcpFacts::default();
        feed(&mut lone, syn, 0);
        assert_eq!(lone.attempts()[0].answer, SynAnswer::None);
    }

    #[test]
    fn a_second_syn_of_another_isn_reuses_the_port() {
        let mut f = TcpFacts::default();
        handshake(&mut f);
        let again = S {
            a_to_b: true,
            seq: 9000,
            syn: true,
            packet: 3,
            ..S::default()
        };
        feed(&mut f, again, 5_000_000);
        assert_eq!(f.attempts().len(), 2);
        assert!(f.attempts()[1].port_reuse);
        assert_eq!(
            f.window_scale(0),
            None,
            "the new connection's SYNs are not both seen"
        );
    }

    #[test]
    fn a_zero_window_is_a_span_from_its_first_advertisement_to_the_next_open_one() {
        let mut f = TcpFacts::default();
        handshake(&mut f);
        let zero = S {
            seq: 501,
            ack: Some(101),
            window: 0,
            packet: 5,
            ..S::default()
        };
        feed(&mut f, zero, 1_000);
        feed(&mut f, S { packet: 6, ..zero }, 2_000);
        feed(
            &mut f,
            S {
                window: 1000,
                packet: 8,
                ..zero
            },
            3_000,
        );
        let b = &f.halves()[1];
        assert_eq!(b.zero_count, 1);
        assert_eq!(b.zero_spans[0].start.packet, 5);
        assert_eq!(b.zero_spans[0].end.map(|m| m.packet), Some(8));
    }

    #[test]
    fn each_kind_of_retransmission_is_told_apart() {
        let mut f = TcpFacts::default();
        handshake(&mut f);
        let data = |seq: u32, packet: usize| S {
            a_to_b: true,
            seq,
            ack: Some(501),
            window: 502,
            len: 100,
            packet,
            ..S::default()
        };
        feed(&mut f, data(101, 10), 1_000_000);
        feed(&mut f, data(201, 11), 1_100_000);
        let ack = |n: u32, packet: usize| S {
            seq: 501,
            ack: Some(n),
            window: 500,
            packet,
            ..S::default()
        };
        feed(&mut f, ack(101, 12), 2_000_000);
        feed(&mut f, ack(101, 13), 2_100_000);
        feed(&mut f, ack(101, 14), 2_200_000);
        assert_eq!(f.halves()[1].dup_acks, 2);
        // Resent within 20 ms of the second duplicate: fast.
        feed(&mut f, data(101, 15), 3_000_000);
        // The peer acknowledges all of it; resending it again is spurious.
        feed(&mut f, ack(301, 16), 4_000_000);
        feed(&mut f, data(101, 17), 5_000_000);
        // New data, then resent with no duplicate acknowledgement: a timeout.
        feed(&mut f, data(301, 18), 6_000_000);
        feed(&mut f, data(301, 19), 300_000_000);
        let a = &f.halves()[0];
        assert_eq!(
            a.retransmits,
            [1, 1, 1, 0],
            "timeout, fast, spurious, probe"
        );
        assert_eq!(
            a.events
                .iter()
                .map(|e| (e.kind, e.at.packet))
                .collect::<Vec<_>>(),
            alloc::vec![
                (Retransmit::Fast, 15),
                (Retransmit::Spurious, 17),
                (Retransmit::Timeout, 19),
            ]
        );
    }

    /// Direction `a` sends `seq..seq + 100` as `packet`.
    fn a_data(seq: u32, packet: usize) -> S {
        S {
            a_to_b: true,
            seq,
            ack: Some(501),
            window: 502,
            len: 100,
            packet,
            ..S::default()
        }
    }

    /// Direction `b` acknowledges up to `n` as `packet`, under a window
    /// other than its SYN/ACK's, so its first is no duplicate.
    fn b_ack(n: u32, packet: usize) -> S {
        S {
            seq: 501,
            ack: Some(n),
            window: 500,
            packet,
            ..S::default()
        }
    }

    /// Direction `a`'s retransmissions: kind, packet, time since its data
    /// was first sent, D-SACK mark.
    fn resends(f: &TcpFacts) -> Vec<(Retransmit, usize, Option<u64>, bool)> {
        f.halves()[0]
            .events
            .iter()
            .map(|e| (e.kind, e.at.packet, e.since_sent_ns, e.dsack))
            .collect()
    }

    /// The four kinds, each from a connection of its own: `101..201` sent at
    /// 1 ms and resent.
    #[test]
    fn a_resend_is_told_by_the_time_since_its_data_was_first_sent() {
        let sent = |then: &dyn Fn(&mut TcpFacts)| {
            let mut f = TcpFacts::default();
            handshake(&mut f);
            feed(&mut f, a_data(101, 3), 1_000_000);
            then(&mut f);
            f
        };
        // 8 ms later, nothing asked: no timer could have run out.
        let probe = sent(&|f| feed(f, a_data(101, 4), 9_000_000));
        assert_eq!(
            resends(&probe),
            alloc::vec![(Retransmit::Probe, 4, Some(8_000_000), false)]
        );
        assert_eq!(probe.halves()[0].retransmits, [0, 0, 0, 1]);
        // 250 ms later: a timer's expiry.
        let timeout = sent(&|f| feed(f, a_data(101, 4), 251_000_000));
        assert_eq!(
            resends(&timeout),
            alloc::vec![(Retransmit::Timeout, 4, Some(250_000_000), false)]
        );
        // After three duplicate acknowledgements of its start.
        let fast = sent(&|f| {
            feed(f, a_data(201, 4), 1_100_000);
            feed(f, b_ack(101, 5), 2_000_000);
            for k in 0..3 {
                feed(f, b_ack(101, 6 + k), 2_100_000 + k as u64 * 100_000);
            }
            feed(f, a_data(101, 9), 3_000_000);
        });
        assert_eq!(fast.halves()[1].dup_acks, 3);
        assert_eq!(
            resends(&fast),
            alloc::vec![(Retransmit::Fast, 9, Some(2_000_000), false)]
        );
        // Already acknowledged, however soon.
        let spurious = sent(&|f| {
            feed(f, b_ack(201, 4), 2_000_000);
            feed(f, a_data(101, 5), 9_000_000);
        });
        assert_eq!(resends(&spurious)[0].0, Retransmit::Spurious);
    }

    /// A duplicate acknowledgement too few for Wireshark's fast makes an
    /// early resend fast and leaves a late one a timeout.
    #[test]
    fn one_duplicate_acknowledgement_makes_an_early_resend_fast() {
        let after = |at_ns: u64| {
            let mut f = TcpFacts::default();
            handshake(&mut f);
            feed(&mut f, a_data(101, 3), 1_000_000);
            feed(&mut f, a_data(201, 4), 1_100_000);
            feed(&mut f, b_ack(101, 5), 2_000_000);
            feed(&mut f, b_ack(101, 6), 2_100_000);
            feed(&mut f, a_data(101, 7), at_ns);
            assert_eq!(f.halves()[1].dup_acks, 1);
            resends(&f)[0].0
        };
        assert_eq!(after(50_000_000), Retransmit::Fast);
        assert_eq!(after(250_000_000), Retransmit::Timeout);
    }

    /// Timed from the resent data's first transmission: 10 ms after the last
    /// new data but 205 ms after its own, a resend is a timeout.
    #[test]
    fn a_resend_is_timed_from_its_own_data_and_not_the_last_new_data() {
        let mut f = TcpFacts::default();
        handshake(&mut f);
        feed(&mut f, a_data(101, 3), 1_000_000);
        feed(&mut f, a_data(201, 4), 196_000_000);
        feed(&mut f, a_data(101, 5), 206_000_000);
        assert_eq!(
            resends(&f),
            alloc::vec![(Retransmit::Timeout, 5, Some(205_000_000), false)]
        );
    }

    /// The first transmissions are bounded and the oldest are let go: a resend
    /// of data let go is not timed, one of the newest still is. The peer's
    /// acknowledgement lets go of what it covers.
    #[test]
    fn the_first_transmissions_are_bounded_and_let_go_when_acknowledged() {
        let mut f = TcpFacts::default();
        handshake(&mut f);
        let held = SENT_HELD as u32;
        for k in 0..=held {
            feed(&mut f, a_data(101 + 100 * k, 3 + k as usize), 1_000_000);
        }
        assert_eq!(f.halves()[0].sent.len(), SENT_HELD);
        let last = 101 + 100 * held;
        feed(&mut f, a_data(101, 100), 9_000_000);
        feed(&mut f, a_data(last, 101), 9_000_000);
        assert_eq!(
            resends(&f),
            alloc::vec![
                (Retransmit::Timeout, 100, None, false),
                (Retransmit::Probe, 101, Some(8_000_000), false),
            ]
        );
        feed(&mut f, b_ack(last, 102), 10_000_000);
        assert_eq!(
            f.halves()[0].sent.len(),
            1,
            "only the last is unacknowledged"
        );
        feed(&mut f, b_ack(last + 100, 103), 11_000_000);
        assert!(f.halves()[0].sent.is_empty());
    }

    /// A D-SACK marks the most recent retransmission that holds its block and
    /// that none marked, once: not a second time, not data never resent.
    #[test]
    fn a_dsack_marks_the_retransmission_it_reports_and_no_other() {
        let mut f = TcpFacts::default();
        handshake(&mut f);
        let dsack = |n: u32, block: (u32, u32), packet: usize| S {
            dsack: Some(block),
            ..b_ack(n, packet)
        };
        feed(&mut f, a_data(101, 3), 1_000_000);
        feed(&mut f, a_data(101, 4), 9_000_000);
        feed(&mut f, dsack(201, (101, 201), 5), 10_000_000);
        feed(&mut f, dsack(201, (101, 201), 6), 10_100_000);
        assert_eq!(f.halves()[0].dsacked, [0, 0, 0, 1], "marked once");
        // Bytes never resent.
        feed(&mut f, a_data(201, 7), 20_000_000);
        feed(&mut f, dsack(301, (201, 301), 8), 21_000_000);
        assert_eq!(f.halves()[0].dsacked, [0, 0, 0, 1]);
        // Resent twice: the D-SACK names the later.
        feed(&mut f, a_data(301, 9), 30_000_000);
        feed(&mut f, a_data(301, 10), 38_000_000);
        feed(&mut f, a_data(301, 11), 300_000_000);
        feed(&mut f, dsack(401, (301, 401), 12), 301_000_000);
        assert_eq!(f.halves()[0].dsacked, [1, 0, 0, 1]);
        assert_eq!(
            resends(&f),
            alloc::vec![
                (Retransmit::Probe, 4, Some(8_000_000), true),
                (Retransmit::Probe, 10, Some(8_000_000), false),
                (Retransmit::Timeout, 11, Some(270_000_000), true),
            ]
        );
        assert_eq!(f.halves()[1].dsacked, [0, 0, 0, 0], "b resent nothing");
    }

    /// A retransmission past the events' bound is still marked, in the count,
    /// and the retransmissions a D-SACK can mark are bounded.
    #[test]
    fn a_dsack_past_the_bounds_is_counted_and_the_marks_are_bounded() {
        let mut f = TcpFacts::default();
        handshake(&mut f);
        feed(&mut f, a_data(101, 3), 1_000_000);
        for k in 0..=EVENTS_HELD {
            feed(&mut f, a_data(101, 4 + k), 300_000_000 + k as u64);
        }
        assert_eq!(f.halves()[0].more, 1);
        for packet in 100..=100 + RESENT_HELD {
            feed(
                &mut f,
                S {
                    dsack: Some((101, 201)),
                    ..b_ack(201, packet)
                },
                400_000_000,
            );
        }
        let a = &f.halves()[0];
        assert_eq!(a.dsacked, [RESENT_HELD as u64, 0, 0, 0]);
        let listed = a.events.iter().filter(|e| e.dsack).count();
        assert_eq!(listed, RESENT_HELD - 1, "the last resend is past the list");
    }

    #[test]
    fn the_window_edge_is_read_under_the_scale_and_unknown_without_the_syns() {
        let mut f = TcpFacts::default();
        handshake(&mut f);
        // `b` advertises 1 under its shift of 8: 256 bytes.
        feed(
            &mut f,
            S {
                seq: 501,
                ack: Some(101),
                window: 1,
                packet: 3,
                ..S::default()
            },
            1,
        );
        let fill = S {
            a_to_b: true,
            seq: 101,
            ack: Some(501),
            window: 502,
            len: 256,
            packet: 4,
            ..S::default()
        };
        feed(&mut f, fill, 2);
        assert_eq!(f.halves()[0].window_full, Some(1));

        let mut joined = TcpFacts::default();
        feed(&mut joined, S { len: 0, ..fill }, 0);
        feed(&mut joined, S { packet: 5, ..fill }, 1);
        assert_eq!(joined.window_scale(0), None);
        assert_eq!(joined.halves()[0].window_full, None, "unstated, not zero");
    }

    #[test]
    fn a_small_segment_and_its_acknowledgement_give_a_gap() {
        let mut f = TcpFacts::default();
        handshake(&mut f);
        let small = S {
            a_to_b: true,
            seq: 101,
            ack: Some(501),
            window: 502,
            len: 10,
            packet: 3,
            ..S::default()
        };
        feed(&mut f, small, 1_000_000);
        feed(
            &mut f,
            S {
                seq: 501,
                ack: Some(111),
                window: 500,
                packet: 4,
                ..S::default()
            },
            41_000_000,
        );
        assert_eq!(
            f.halves()[0].gap_median_max(),
            Some((40_000_000, 40_000_000))
        );
    }

    /// Direction `a` sends `n` segments of 1000 bytes from `*seq`, one
    /// microsecond apart from `at`.
    fn send_a(f: &mut TcpFacts, seq: &mut u32, packet: &mut usize, n: u32, at: u64) {
        for i in 0..n {
            feed(
                f,
                S {
                    a_to_b: true,
                    seq: *seq,
                    ack: Some(501),
                    window: 502,
                    len: 1000,
                    packet: *packet,
                    ..S::default()
                },
                at + u64::from(i) * 1_000,
            );
            *seq = seq.wrapping_add(1000);
            *packet += 1;
        }
    }

    /// Direction `b` acknowledges up to `n` at `at`.
    fn ack_b(f: &mut TcpFacts, n: u32, packet: &mut usize, at: u64) {
        feed(
            f,
            S {
                seq: 501,
                ack: Some(n),
                window: 65000,
                packet: *packet,
                ..S::default()
            },
            at,
        );
        *packet += 1;
    }

    fn segments(b: &Burst) -> Vec<u64> {
        b.flights.iter().map(|f| f.segments).collect()
    }

    #[test]
    fn a_burst_after_an_idle_counts_each_round_trips_new_segments() {
        let mut f = TcpFacts::default();
        handshake(&mut f);
        let (mut seq, mut packet) = (101u32, 3usize);
        // The connection's first data: two segments, then four once the
        // first is acknowledged.
        send_a(&mut f, &mut seq, &mut packet, 2, 1_000_000);
        ack_b(&mut f, 1101, &mut packet, 11_000_000);
        send_a(&mut f, &mut seq, &mut packet, 4, 11_100_000);
        ack_b(&mut f, seq, &mut packet, 21_000_000);
        // 300 ms with nothing outstanding: the window restarts at 10 and
        // grows to 20; a resend is in no flight.
        let restart = 11_103_000 + 300_000_000;
        let first = seq;
        send_a(&mut f, &mut seq, &mut packet, 10, restart);
        feed(
            &mut f,
            S {
                a_to_b: true,
                seq: first,
                ack: Some(501),
                window: 502,
                len: 1000,
                packet,
                ..S::default()
            },
            restart + 20_000,
        );
        packet += 1;
        ack_b(&mut f, first + 1000, &mut packet, restart + 10_000_000);
        send_a(&mut f, &mut seq, &mut packet, 20, restart + 10_100_000);
        ack_b(&mut f, seq, &mut packet, restart + 20_000_000);
        // Quiet for less than the restart idle: the same burst, a third flight.
        send_a(&mut f, &mut seq, &mut packet, 1, restart + 170_000_000);
        ack_b(&mut f, seq, &mut packet, restart + 180_000_000);
        // Idle again, one segment: a burst that ends within one flight. An
        // idle while it is outstanding begins nothing.
        send_a(&mut f, &mut seq, &mut packet, 1, restart + 700_000_000);
        send_a(&mut f, &mut seq, &mut packet, 1, restart + 1_000_000_000);

        let a = &f.halves()[0];
        assert_eq!(a.burst_count, 3);
        assert_eq!(a.bursts.len(), 2);
        assert_eq!(a.one_flight(), 1);
        assert_eq!(a.bursts[0].idle_ns, None, "the connection's first data");
        assert_eq!(a.bursts[0].start.packet, 3);
        assert_eq!(segments(&a.bursts[0]), alloc::vec![2, 4]);
        assert_eq!(a.bursts[1].idle_ns, Some(300_000_000));
        assert_eq!(segments(&a.bursts[1]), alloc::vec![10, 20, 1]);
        assert_eq!(a.bursts[1].flights[1].bytes, 20_000);
        assert_eq!(
            a.retransmits,
            [0, 0, 0, 1],
            "the resend, 20 us after its data, is a retransmission and a probe"
        );
        assert!(f.halves()[1].bursts.is_empty(), "b sent no data");
    }

    #[test]
    fn a_capture_that_joined_the_connection_begins_at_its_first_idle() {
        let mut f = TcpFacts::default();
        let (mut seq, mut packet) = (5_000u32, 0usize);
        send_a(&mut f, &mut seq, &mut packet, 3, 0);
        ack_b(&mut f, seq, &mut packet, 10_000_000);
        assert_eq!(f.halves()[0].burst_count, 0, "no first data without a SYN");
        send_a(&mut f, &mut seq, &mut packet, 2, 400_000_000);
        let a = &f.halves()[0];
        assert_eq!(a.burst_count, 1);
        assert_eq!(a.one_flight(), 1, "a first flight stands as one so far");
        assert!(a.bursts.is_empty());
    }

    #[test]
    fn the_flights_and_the_bursts_are_bounded_and_counted_past_it() {
        let mut f = TcpFacts::default();
        handshake(&mut f);
        let (mut seq, mut packet) = (101u32, 3usize);
        let mut at = 1_000_000;
        for _ in 0..FLIGHTS_HELD + 4 {
            send_a(&mut f, &mut seq, &mut packet, 2, at);
            ack_b(&mut f, seq, &mut packet, at + 1_000_000);
            at += 2_000_000;
        }
        for _ in 0..BURSTS_HELD {
            at += IDLE_RESTART_NS;
            for _ in 0..2 {
                send_a(&mut f, &mut seq, &mut packet, 1, at);
                ack_b(&mut f, seq, &mut packet, at + 1_000_000);
                at += 2_000_000;
            }
        }
        let a = &f.halves()[0];
        assert_eq!(a.bursts[0].flights.len(), FLIGHTS_HELD);
        assert_eq!(a.bursts[0].flights_more, 4);
        assert_eq!(a.bursts.len(), BURSTS_HELD);
        assert_eq!(a.bursts_more, 1);
        assert_eq!(a.burst_count, 1 + BURSTS_HELD as u64);
        assert_eq!(a.one_flight(), 0);
    }

    #[test]
    fn the_words_are_the_declared_families() {
        assert_eq!(Retransmit::names(), crate::doc_revision::TCP_RETRANSMIT_R98);
        assert_eq!(SynAnswer::names(), crate::doc_revision::TCP_SYN_ANSWER_R78);
    }

    /// The opener's SYN, the acceptor's SYN/ACK, the opener's ACK and one
    /// data segment each way with its acknowledgement, each read off every
    /// interface of `interfaces` in turn: seven segments, four of them the
    /// opener's.
    fn connection_on(f: &mut TcpFacts, interfaces: &[u32]) {
        let segments = [
            S {
                a_to_b: true,
                seq: 100,
                syn: true,
                window: 64240,
                ..S::default()
            },
            S {
                seq: 500,
                syn: true,
                ack: Some(101),
                window: 65160,
                ..S::default()
            },
            S {
                a_to_b: true,
                seq: 101,
                ack: Some(501),
                window: 502,
                ..S::default()
            },
            S {
                a_to_b: true,
                seq: 101,
                ack: Some(501),
                window: 502,
                len: 10,
                ..S::default()
            },
            S {
                seq: 501,
                ack: Some(111),
                window: 500,
                ..S::default()
            },
            S {
                seq: 501,
                ack: Some(111),
                window: 500,
                len: 20,
                ..S::default()
            },
            S {
                a_to_b: true,
                seq: 111,
                ack: Some(521),
                window: 502,
                ..S::default()
            },
        ];
        // Each reading of a segment is numbered as its first is, so the
        // connection reads the same whatever else the capture held.
        for (k, s) in segments.into_iter().enumerate() {
            for interface in interfaces {
                let at = k as u64 * 1_000_000 + u64::from(*interface);
                sight(
                    f,
                    S {
                        packet: k,
                        interface: Some(*interface),
                        ..s
                    },
                    at,
                );
            }
        }
    }

    /// A connection read off two interfaces is the connection read off one:
    /// one SYN, no retransmission, no duplicate acknowledgement, and every
    /// second reading counted as a folded copy in its direction.
    #[test]
    fn a_connection_read_off_two_interfaces_counts_its_copies_and_nothing_else() {
        let mut one = TcpFacts::default();
        connection_on(&mut one, &[0]);
        let mut two = TcpFacts::default();
        connection_on(&mut two, &[0, 1]);
        for (f, folded) in [(&one, [0, 0]), (&two, [4, 3])] {
            assert_eq!(f.attempts().len(), 1);
            assert_eq!(f.attempts()[0].syns, 1);
            assert_eq!(f.attempts()[0].answer, SynAnswer::SynAck);
            for (h, folded) in f.halves().iter().zip(folded) {
                assert_eq!(h.retransmits, [0, 0, 0, 0]);
                assert!(h.events.is_empty());
                assert_eq!(h.dup_acks, 0);
                assert_eq!(h.folded_copies, folded);
            }
        }
        let unfolded = two.halves().clone().map(|mut h| {
            h.folded_copies = 0;
            h
        });
        assert_eq!(*one.halves(), unfolded);
    }

    /// The segments a direction gives up while a copy of them may still be
    /// read off another interface are counted in that direction's half, and
    /// not while it has been read off one interface.
    #[test]
    fn a_copy_given_up_is_counted_in_its_direction() {
        let mut f = TcpFacts::default();
        handshake(&mut f);
        let data = |k: usize| S {
            a_to_b: true,
            seq: 101 + 10 * k as u32,
            ack: Some(501),
            window: 502,
            len: 10,
            packet: 10 + k,
            interface: Some(0),
            ..S::default()
        };
        for k in 0..crate::tcp::COPIES_HELD + 2 {
            let sighting = sight(&mut f, data(k), 1_000_000 + k as u64);
            assert_eq!(sighting, crate::tcp::Sighting::Sent);
        }
        assert_eq!(f.halves()[0].copies_given_up, 0, "one interface");
        let late = S {
            interface: Some(1),
            packet: 100,
            ..data(0)
        };
        let sighting = sight(&mut f, late, 2_000_000_000);
        assert_eq!(
            sighting,
            crate::tcp::Sighting::Sent,
            "its memory was given up"
        );
        // The two given up before interface 1 was read, and the one this
        // sighting's own memory displaced.
        assert_eq!(f.halves()[0].copies_given_up, 3);
        assert_eq!(f.halves()[0].folded_copies, 0);
        assert_eq!(f.halves()[1].copies_given_up, 0);
    }

    /// Read again off the SAME interface a segment is sent again, whatever the
    /// other interface saw: a SYN retried and a data segment retransmitted are
    /// counted as such, and their own copies fold.
    #[test]
    fn a_segment_read_again_off_the_same_interface_is_sent_again() {
        let mut f = TcpFacts::default();
        let syn = S {
            a_to_b: true,
            seq: 100,
            syn: true,
            ..S::default()
        };
        for (k, interface) in [0, 1, 0, 1].into_iter().enumerate() {
            let s = S {
                packet: k,
                interface: Some(interface),
                ..syn
            };
            sight(&mut f, s, k as u64 * 1_000_000_000);
        }
        assert_eq!(f.attempts()[0].syns, 2, "retried once on interface 0");
        assert_eq!(f.halves()[0].folded_copies, 2);

        let mut f = TcpFacts::default();
        handshake(&mut f);
        let data = S {
            a_to_b: true,
            seq: 101,
            ack: Some(501),
            window: 502,
            len: 100,
            ..S::default()
        };
        let sightings: Vec<crate::tcp::Sighting> = [0, 1, 0, 1]
            .into_iter()
            .enumerate()
            .map(|(k, interface)| {
                let s = S {
                    packet: 10 + k,
                    interface: Some(interface),
                    ..data
                };
                sight(&mut f, s, 1_000_000 + k as u64 * 300_000_000)
            })
            .collect();
        let (sent, copy) = (crate::tcp::Sighting::Sent, crate::tcp::Sighting::Copy);
        assert_eq!(sightings, alloc::vec![sent, copy, sent, copy]);
        assert_eq!(f.halves()[0].retransmits, [1, 0, 0, 0], "one timeout");
        assert_eq!(f.halves()[0].events[0].at.packet, 12);
        assert_eq!(f.halves()[0].folded_copies, 2);
    }
}

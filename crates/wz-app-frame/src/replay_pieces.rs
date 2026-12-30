// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pieces a subscriber of a segmented message receives, joined into the frames they cut.
//!
//! A message whose frames are larger than a deployment puts in one sample is sent as the pieces of
//! a declared segment profile ([`crate::segment_profile`]), live and in the answer of a replay
//! alike (the `replay-reply-shape = segmented` policy). Before a frame can be admitted to the
//! receiving judge ([`crate::replay_admission`]) and judged, its pieces are joined, each put where
//! it stands in the frame ([`wz_app_schema::piece_runs`]):
//!
//! * the live samples are one stream, and the replies to each query another: a responder numbers
//!   the transfers of an answer apart from the ones it publishes, so the two never end each
//!   other's;
//! * a transfer is one frame. A piece of the next transfer ends the one before it, joined or not:
//!   a frame one of whose pieces never came is given up ([`PieceJoiner::abandoned`]) and the frames
//!   around it are joined all the same;
//! * a query's final ends its stream ([`PieceJoiner::close`]); what was still open there is given
//!   up the same way;
//! * the frames being joined hold at most [`MAX_OPEN_BYTES`] together: the one least recently fed
//!   is given up for the next.
//!
//! A payload that is not a piece of the profile, or whose CRC is wrong, or that cannot be placed,
//! joins nothing and is counted ([`PieceJoiner::unjoined`]). So does a piece that would leave more
//! gaps in its frame than are kept track of.
//!
//! What a capture says of each piece (its place, what is missing around it, what ended its
//! transfer) is [`crate::segment_chain`]'s, which a subscriber has no use for.
//!
//! # How a responder numbers its answers is its own
//!
//! A responder may number the transfers of every answer from the same first number, or go on from
//! where its previous answer stopped, as wz's own replay cache does. The joining reads neither,
//! and accepts both alike, by these rules:
//!
//! * the replies to each query are a stream of their own, under the number the caller gives the
//!   query, never under the transfer numbers: a number one answer used, completed or still open,
//!   never meets the same number in another answer;
//! * within one answer a piece whose number differs from the transfer being joined starts the next
//!   transfer, whatever the number is: one more, a jump, a step back or a wrap of the field alike.
//!   No first number is expected, and none is refused;
//! * a frame that two answers both carry is one frame, under whatever number each gave it: the
//!   receiving judge tells it by its counter ([`crate::replay_admission`]) and drops it as a
//!   duplicate or as stale, so it is never judged twice, and never dropped for its number.
//!
//! What the stream of one query cannot tell apart is two responders answering it with pieces whose
//! `stream` fields agree (a get asked of every publisher at once): their transfers then share one
//! stream, and the numbering decides only how they spoil each other. A segment profile keeps
//! responders apart by a `stream` field each sender draws for itself.

use alloc::vec::Vec;

use wz_app_schema::piece_runs::{Added, Runs};
use wz_session_core::bounded::{heap_rows, push_heap_row};
use wz_session_core::byte_cells::zeroed_bytes;

use crate::e2e_profile::DocError;
use crate::segment_chain::MAX_OPEN_BYTES;
use crate::segment_profile::{self, recognise, Piece, SegmentProfile};

/// What one payload did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Joined {
    /// It completed a frame: the whole of it.
    Frame(Vec<u8>),
    /// It is a piece of a frame not yet complete.
    Pending,
    /// It joins nothing: not a piece of the profile, a CRC that does not match, a place that does
    /// not fit, or a piece the heap has no room for.
    Unjoined,
}

/// One stream of transfers, and the transfer it is at.
#[derive(Debug, Clone)]
struct Stream {
    /// The query whose replies it is; `None` for the live samples.
    request: Option<u64>,
    /// The values of the profile's `stream` fields.
    values: Vec<u64>,
    transfer: u64,
    total: u64,
    /// The frame, as long as it is said to be; none once it was handed on.
    room: Vec<u8>,
    arrived: Runs,
    /// When it was last fed, by the joiner's own count.
    fed: u64,
}

impl Stream {
    fn whole(&self) -> bool {
        self.arrived.front() as u64 == self.total
    }
}

/// The joining of one subscriber's pieces, live and replied.
#[derive(Debug, Clone)]
pub struct PieceJoiner {
    profile: SegmentProfile,
    streams: Vec<Stream>,
    /// The most bytes the frames being joined hold together.
    bound: usize,
    /// One for each piece that was placed.
    clock: u64,
    abandoned: u64,
    unjoined: u64,
}

impl PieceJoiner {
    /// A joiner of the pieces `profile_text` describes, received on one key.
    ///
    /// # Errors
    ///
    /// The profile's refusal, with the place.
    pub fn new(profile_text: &str) -> Result<Self, DocError> {
        Ok(Self {
            profile: SegmentProfile::parse(profile_text)?,
            streams: Vec::new(),
            bound: MAX_OPEN_BYTES,
            clock: 0,
            abandoned: 0,
            unjoined: 0,
        })
    }

    /// The profile the pieces are read by.
    pub fn profile(&self) -> &SegmentProfile {
        &self.profile
    }

    /// A live sample's payload.
    pub fn live(&mut self, payload: &[u8]) -> Joined {
        self.join(None, payload)
    }

    /// A reply's payload, to the query the caller numbers `request`.
    pub fn reply(&mut self, request: u64, payload: &[u8]) -> Joined {
        self.join(Some(request), payload)
    }

    /// The query `request` ended: let go of its stream, giving up a frame it left open.
    pub fn close(&mut self, request: u64) {
        while let Some(at) = self.streams.iter().position(|s| s.request == Some(request)) {
            self.let_go(at);
        }
    }

    /// How many frames were given up with a piece missing.
    pub fn abandoned(&self) -> u64 {
        self.abandoned
    }

    /// How many payloads joined nothing.
    pub fn unjoined(&self) -> u64 {
        self.unjoined
    }

    fn join(&mut self, request: Option<u64>, payload: &[u8]) -> Joined {
        let piece = recognise(&self.profile, payload);
        let joined = piece.and_then(|piece| self.put(request, &piece));
        joined.unwrap_or_else(|| {
            self.unjoined = self.unjoined.saturating_add(1);
            Joined::Unjoined
        })
    }

    /// Put `piece` where it stands in the frame it is of; `None` where it stands in none, or the
    /// heap has no room for the frame it begins.
    fn put(&mut self, request: Option<u64>, piece: &Piece<'_>) -> Option<Joined> {
        if piece.crc.is_some_and(|crc| !crc.matches()) {
            return None;
        }
        let (total, offset) = segment_profile::place(&self.profile, piece).ok()?;
        // A piece of the profile has a value for each of its fields.
        let value = |field: usize| piece.values.get(field).copied().unwrap_or_default();
        let transfer = value(self.profile.transfer());
        let of = self.profile.stream().iter().map(|&field| value(field));
        let at = self
            .streams
            .iter()
            .position(|s| s.request == request && of.clone().eq(s.values.iter().copied()));
        let under_way = |at: &usize| {
            let stream = self.streams.get(*at);
            stream.is_some_and(|stream| stream.transfer == transfer)
        };
        let at = match at.filter(under_way) {
            Some(at) => at,
            None => {
                let mut values = heap_rows(self.profile.stream().len()).ok()?;
                values.extend(of);
                self.begin(at, request, values, transfer, total)?
            }
        };
        self.clock += 1;
        let stream = self.streams.get_mut(at)?;
        if stream.total != total {
            return None;
        }
        // Its frame was handed on already.
        if stream.whole() {
            return Some(Joined::Pending);
        }
        stream.fed = self.clock;
        let start = usize::try_from(offset).ok()?;
        match stream.arrived.put(&mut stream.room, start, piece.chunk) {
            Added::Full | Added::Outside => None,
            Added::New if stream.whole() => Some(Joined::Frame(core::mem::take(&mut stream.room))),
            Added::New | Added::Held => Some(Joined::Pending),
        }
    }

    /// Begin the transfer numbered `transfer` of a stream, in place of the one it was at, if any:
    /// the stream's place, or `None` where the heap has no room for it.
    #[inline(never)]
    fn begin(
        &mut self,
        before: Option<usize>,
        request: Option<u64>,
        values: Vec<u64>,
        transfer: u64,
        total: u64,
    ) -> Option<usize> {
        if let Some(at) = before {
            self.let_go(at);
        }
        // The profile's reader held the longest whole to what a buffer may hold.
        let bytes = total as usize;
        while self.held() + bytes > self.bound {
            let open = self.streams.iter().enumerate().filter(|(_, s)| !s.whole());
            let Some((oldest, _)) = open.min_by_key(|(_, s)| s.fed) else {
                break;
            };
            self.let_go(oldest);
        }
        let begun = Stream {
            request,
            values,
            transfer,
            total,
            room: zeroed_bytes(bytes)?,
            arrived: Runs::NONE,
            fed: self.clock,
        };
        push_heap_row(&mut self.streams, begun).ok()?;
        self.streams.len().checked_sub(1)
    }

    /// How many bytes the frames being joined hold.
    fn held(&self) -> usize {
        self.streams.iter().map(|s| s.room.len()).sum()
    }

    /// Forget the stream at `at`, giving up the frame it was at if it was not whole.
    fn let_go(&mut self, at: usize) {
        if !self.streams.swap_remove(at).whole() {
            self.abandoned = self.abandoned.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e2e_frame::{build, Values};
    use crate::e2e_profile::Profile;
    use crate::e2e_receiver::{Keying, Receiver};
    use crate::replay_admission::{admit, Admission};
    use crate::segment_sender::{Rollover, SegmentSender};

    /// A one-byte mark, a stream field and a two-byte number, total and place: synthetic.
    const PROFILE: &str = r#"{"name":"replay-pieces","segments":{"fields":[
      {"name":"mark","bytes":1,"equals":"0x7E"},
      {"name":"source","bytes":2},
      {"name":"seq","bytes":2},
      {"name":"whole","bytes":2},
      {"name":"pos","bytes":2}],
      "stream":["source"],"transfer":"seq","total":"whole","offset":"pos","total_max":1024}}"#;
    const VALUES: &str = r#"{"source": 9}"#;

    fn frame(len: usize, seed: u8) -> Vec<u8> {
        (0..len).map(|i| (i as u8).wrapping_mul(7) ^ seed).collect()
    }

    /// The pieces of `frames`, cut at `chunk` bytes, transfers numbered from `first`.
    fn pieces(frames: &[&Vec<u8>], first: u64, chunk: usize) -> Vec<Vec<Vec<u8>>> {
        let mut sender =
            SegmentSender::new(PROFILE, VALUES, first, Rollover::Refuse).expect("valid");
        frames
            .iter()
            .map(|frame| {
                let mut out = Vec::new();
                sender
                    .split(frame, chunk, |piece| {
                        out.push(piece.to_vec());
                        Ok::<(), ()>(())
                    })
                    .expect("split");
                out
            })
            .collect()
    }

    fn joiner() -> PieceJoiner {
        PieceJoiner::new(PROFILE).expect("valid")
    }

    #[test]
    fn a_frame_larger_than_one_piece_is_joined_on_its_last_piece() {
        let whole = frame(20, 0x31);
        let cut = pieces(&[&whole], 1, 8);
        assert_eq!(cut[0].len(), 3);
        let mut j = joiner();
        assert_eq!(j.reply(4, &cut[0][0]), Joined::Pending);
        assert_eq!(j.reply(4, &cut[0][1]), Joined::Pending);
        assert_eq!(j.reply(4, &cut[0][2]), Joined::Frame(whole));
        assert_eq!((j.abandoned(), j.unjoined()), (0, 0));
    }

    #[test]
    fn two_frames_under_advancing_transfer_numbers_are_each_joined() {
        let (a, b) = (frame(12, 1), frame(9, 2));
        let cut = pieces(&[&a, &b], 7, 5);
        let mut j = joiner();
        let mut got = Vec::new();
        for piece in cut.iter().flatten() {
            if let Joined::Frame(f) = j.reply(1, piece) {
                got.push(f.to_vec());
            }
        }
        assert_eq!(got, [a, b]);
        assert_eq!(j.abandoned(), 0);
    }

    /// A missing piece gives up its own frame and no other: the next transfer's first piece
    /// ends it, and the next frame joins.
    #[test]
    fn a_missing_piece_gives_up_that_frame_only() {
        let (a, b, c) = (frame(15, 3), frame(15, 4), frame(6, 5));
        let cut = pieces(&[&a, &b, &c], 1, 5);
        let mut j = joiner();
        let mut got = Vec::new();
        for (index, frame_pieces) in cut.iter().enumerate() {
            for (at, piece) in frame_pieces.iter().enumerate() {
                if index == 1 && at == 1 {
                    continue;
                }
                if let Joined::Frame(f) = j.reply(2, piece) {
                    got.push(f.to_vec());
                }
            }
        }
        assert_eq!(got, [a, c]);
        assert_eq!(j.abandoned(), 1);
    }

    #[test]
    fn the_replies_to_two_queries_and_the_live_stream_never_end_each_other() {
        let (a, b) = (frame(10, 6), frame(10, 7));
        let cut_a = pieces(&[&a], 1, 6);
        // The same transfer number on another stream: a live send and a second answer.
        let cut_b = pieces(&[&b], 1, 6);
        let mut j = joiner();
        assert_eq!(j.reply(1, &cut_a[0][0]), Joined::Pending);
        assert_eq!(j.live(&cut_b[0][0]), Joined::Pending);
        assert_eq!(j.reply(2, &cut_b[0][0]), Joined::Pending);
        assert_eq!(j.reply(1, &cut_a[0][1]), Joined::Frame(a));
        assert_eq!(j.live(&cut_b[0][1]), Joined::Frame(b.clone()));
        assert_eq!(j.reply(2, &cut_b[0][1]), Joined::Frame(b));
        assert_eq!(j.abandoned(), 0);
    }

    #[test]
    fn a_query_that_ends_with_a_frame_open_gives_it_up() {
        let whole = frame(12, 8);
        let cut = pieces(&[&whole], 1, 5);
        let mut j = joiner();
        assert_eq!(j.reply(3, &cut[0][0]), Joined::Pending);
        j.close(3);
        assert_eq!(j.abandoned(), 1);
        j.close(3);
        assert_eq!(j.abandoned(), 1, "a closed stream ends nothing again");
    }

    #[test]
    fn a_payload_that_is_no_piece_joins_nothing() {
        let mut j = joiner();
        assert_eq!(j.live(b"not a piece"), Joined::Unjoined);
        assert_eq!(j.reply(1, &[]), Joined::Unjoined);
        assert_eq!(j.unjoined(), 2);
        assert!(PieceJoiner::new("{}").is_err());
    }

    /// What follows a frame that was handed on, under its number, is of no other frame; a piece
    /// that says another length is of none at all.
    #[test]
    fn a_piece_under_a_whole_frame_s_number_begins_nothing() {
        let whole = frame(8, 9);
        let cut = pieces(&[&whole], 1, 4);
        let longer = pieces(&[&frame(9, 9)], 1, 4);
        let mut j = joiner();
        assert_eq!(j.live(&cut[0][0]), Joined::Pending);
        assert_eq!(j.live(&longer[0][1]), Joined::Unjoined);
        assert_eq!(j.live(&cut[0][0]), Joined::Pending, "it had arrived");
        assert_eq!(j.live(&cut[0][1]), Joined::Frame(whole));
        assert_eq!(j.live(&cut[0][1]), Joined::Pending);
        assert_eq!(j.live(&longer[0][0]), Joined::Unjoined);
        assert_eq!((j.abandoned(), j.unjoined()), (0, 2));
    }

    #[test]
    fn the_frame_least_recently_fed_is_given_up_for_one_that_has_no_room() {
        let (a, b, c) = (frame(16, 1), frame(16, 2), frame(16, 3));
        let cut = pieces(&[&a, &b, &c], 1, 8);
        let mut j = joiner();
        j.bound = 32;
        assert_eq!(j.reply(1, &cut[0][0]), Joined::Pending);
        assert_eq!(j.reply(2, &cut[1][0]), Joined::Pending);
        // The first answer was fed before the second, so it is the one that goes.
        assert_eq!(j.reply(3, &cut[2][0]), Joined::Pending);
        assert_eq!(j.abandoned(), 1);
        assert_eq!(j.reply(2, &cut[1][1]), Joined::Frame(b));
        assert_eq!(j.reply(3, &cut[2][1]), Joined::Frame(c));
        assert_eq!(j.abandoned(), 1, "a frame handed on is not given up");
        // One longer than the bound by itself is joined alone.
        j.bound = 8;
        assert_eq!(j.reply(4, &cut[0][0]), Joined::Pending);
        assert_eq!(j.reply(4, &cut[0][1]), Joined::Frame(a));
    }

    #[test]
    fn a_frame_keeps_track_of_a_number_of_gaps_and_is_joined_once_they_fill() {
        use wz_app_schema::piece_runs::MAX_RUNS;

        let whole = frame(2 * MAX_RUNS + 2, 4);
        let cut = pieces(&[&whole], 1, 1);
        let mut j = joiner();
        // Every other piece: one run each, the last of them one too many.
        for at in 0..MAX_RUNS {
            assert_eq!(j.live(&cut[0][2 * at]), Joined::Pending, "{at}");
        }
        assert_eq!(j.live(&cut[0][2 * MAX_RUNS]), Joined::Unjoined);
        for at in 0..MAX_RUNS {
            assert_eq!(j.live(&cut[0][2 * at + 1]), Joined::Pending, "{at}");
        }
        assert_eq!(j.live(&cut[0][2 * MAX_RUNS]), Joined::Pending);
        assert_eq!(j.live(&cut[0][2 * MAX_RUNS + 1]), Joined::Frame(whole));
        assert_eq!((j.abandoned(), j.unjoined()), (0, 1));
    }

    /// The pieces of `frames` as one answer sends them, cut at five bytes, its transfers numbered
    /// from `first`, in the order they go out.
    fn answer(frames: &[&Vec<u8>], first: u64) -> Vec<Vec<u8>> {
        pieces(frames, first, 5).into_iter().flatten().collect()
    }

    #[test]
    fn within_one_answer_any_new_number_starts_the_next_transfer() {
        let (a, b, c) = (frame(12, 9), frame(11, 10), frame(9, 11));
        // A jump, a step back and zero: each number new to the stream, so each a frame.
        let mut sent = Vec::new();
        for (whole, number) in [(&a, 40), (&b, 3), (&c, 0)] {
            sent.extend(answer(&[whole], number));
        }
        let mut j = joiner();
        let mut got = Vec::new();
        for piece in &sent {
            if let Joined::Frame(f) = j.reply(5, piece) {
                got.push(f.to_vec());
            }
        }
        assert_eq!(got, [a, b, c]);
        assert_eq!((j.abandoned(), j.unjoined()), (0, 0));
    }

    /// A protected frame's profile: a 32-bit CRC, a two-byte counter and a length; synthetic.
    const PROTECTION: &str = r#"{
      "name": "replay-pieces-e2e",
      "fields": [{"name": "crc", "bytes": 4}, {"name": "counter", "bytes": 2},
                 {"name": "length", "bytes": 2}],
      "crc": {"field": "crc", "width": 32, "poly": "0x1EDC6F41", "init": "0xFFFFFFFF",
              "refin": true, "refout": true, "xorout": "0xFFFFFFFF",
              "cover": ["counter", "length", "@payload"]},
      "length": {"field": "length", "counts": "frame"},
      "counter": {"field": "counter", "max_gap": 3, "timeout_ms": 1000}
    }"#;

    /// The depth of the ring the answers are read from.
    const DEPTH: usize = 4;

    /// The counters the receiving judge is handed when two answers of one publisher are joined
    /// and admitted as the replay subscriber joins and admits them: the first answer carries the
    /// frames of counters 1 and 2, its transfers numbered from 1; the second, to a later query,
    /// carries 1, 2 and 3, numbered from `second_from`. The joiner is handed back for its counts.
    fn judged_over_two_answers(second_from: u64) -> (Vec<u64>, PieceJoiner) {
        let profile = Profile::parse(PROTECTION).expect("valid");
        let protected = |counter: u64| {
            build(
                &profile,
                &Values::new().whole("counter", counter),
                &[counter as u8; 6],
            )
            .expect("builds")
            .bytes
        };
        let mut receiver = Receiver::new(
            profile.clone(),
            &Values::new(),
            Keying::Indexed { streams: 1 },
            None,
            0,
        )
        .expect("made");
        let (one, two, three) = (protected(1), protected(2), protected(3));
        let answers = [
            (1, answer(&[&one, &two], 1)),
            (2, answer(&[&one, &two, &three], second_from)),
        ];
        let mut j = joiner();
        let mut judged = Vec::new();
        for (request, sent) in &answers {
            for piece in sent {
                let Joined::Frame(joined) = j.reply(*request, piece) else {
                    continue;
                };
                if admit(&receiver, 0, &joined, DEPTH) == Admission::Judge {
                    let verdict = receiver.receive(0, &joined, 0).expect("judged");
                    judged.push(verdict.counter.expect("a frame with a header"));
                }
            }
            j.close(*request);
        }
        (judged, j)
    }

    /// A responder that numbers every answer from the same first number: the second answer's
    /// numbers are the first's again, on a stream of their own.
    #[test]
    fn answers_numbered_from_one_first_number_judge_each_frame_once() {
        let (judged, j) = judged_over_two_answers(1);
        assert_eq!(
            judged,
            [1, 2, 3],
            "the frames answered twice are judged once"
        );
        assert_eq!((j.abandoned(), j.unjoined()), (0, 0));
    }

    /// A responder that goes on from where its previous answer stopped.
    #[test]
    fn answers_numbered_on_from_the_last_judge_each_frame_once() {
        let (judged, j) = judged_over_two_answers(3);
        assert_eq!(
            judged,
            [1, 2, 3],
            "the frames answered twice are judged once"
        );
        assert_eq!((j.abandoned(), j.unjoined()), (0, 0));
    }
}

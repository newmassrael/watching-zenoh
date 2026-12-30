// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An answer its query's link takes a part of at a time (`owed-answers`).

use core::cell::Cell;

use wz_session_core::query_sink::QueryRow;
use wz_session_core::time_range::core_float;

use super::*;

/// The block an answer that stopped is kept in.
const OWED: usize = 128;
const NOW: u64 = 130 << 32;

/// A requester whose link takes `room` replies more, and every one of them for good but the one
/// numbered `unwritable`.
#[derive(Default)]
struct Narrow {
    took: Rec,
    room: usize,
    unwritable: Option<u32>,
    refused: usize,
    /// Whether the answer says it goes on from the replies refused for want of room, now and as each of
    /// those was.
    goes_on: bool,
    promised: Vec<bool>,
    /// How many of the replies after one its link takes with it.
    beside: usize,
}

impl ReplyOut for Narrow {
    fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
        if self.unwritable.is_some()
            && parts.source_info.map(|source| source.sn()) == self.unwritable
        {
            return Err(ReplyError::Unwritable);
        }
        if self.room == 0 {
            self.refused += 1;
            self.promised.push(self.goes_on);
            return Err(ReplyError::NoRoom);
        }
        self.room -= 1;
        let sent = self.took.send(parts);
        let mut went = 0;
        if let Some(after) = parts.after {
            after.each(&mut |next| {
                let rides = went < self.beside;
                if rides {
                    went += 1;
                    self.took.send(*next).expect("the recorder takes each");
                }
                rides
            });
            after.went(went);
        }
        sent
    }
    fn send_err(&mut self, _: ErrParts<'_>) -> Result<(), ReplyError> {
        Ok(())
    }
    fn goes_on(&mut self, on: bool) {
        self.goes_on = on;
    }
    fn with_responder(&mut self, _: &[u8], _: u32) {}
    fn clear_responder(&mut self) {}
    fn responder(&self) -> Option<(&[u8], u32)> {
        None
    }
}

fn row(rid: u32) -> QueryRow {
    QueryRow { generation: 3, rid }
}

/// Keep a sample numbered `sn`, made `sn` seconds past 100, in `rows`.
fn put(rows: &CacheRows, span: &mut Span, sn: u32) {
    let body = plain_body(sn);
    let room = rows
        .check_room(span.table(), &body)
        .expect("a cache that evicts admits");
    let time = TimestampHint::new(u64::from(100 + sn) << 32, &[1]).unwrap();
    let source = SourceInfo::new(&[0x07], 9, sn);
    rows.keep(span.table(), room, &body, Some(source.view()), &time);
}

/// Begin the answer to a query of `params`, which is kept as `row` once it stops.
fn begin(
    rows: &CacheRows,
    span: &mut Span,
    params: Option<&'static [u8]>,
    out: &mut Narrow,
    keep: &dyn Fn() -> Option<QueryRow>,
) -> Answer {
    let filter = TimeGrammar(core_float);
    rows.answer_owing(
        span.table(),
        "demo/k",
        &query(params),
        out,
        (NOW, &filter),
        keep,
    )
}

fn go_on(
    rows: &CacheRows,
    span: &mut Span,
    rid: u32,
    out: &mut Narrow,
    stops: bool,
) -> Option<Owes> {
    // SAFETY: `begin` reads with this filter.
    unsafe { rows.go_on::<TimeGrammar>(span.table(), "demo/k", row(rid), out, stops) }
}

/// The numbers `out` took, once its link took `each` replies at a time until the answer went whole.
fn answered_by(
    rows: &CacheRows,
    span: &mut Span,
    params: Option<&'static [u8]>,
    (each, beside): (usize, usize),
) -> Vec<u32> {
    let mut out = Narrow {
        room: each,
        beside,
        ..Narrow::default()
    };
    let mut went = match begin(rows, span, params, &mut out, &|| Some(row(1))) {
        Answer::Whole => Owes::Nothing,
        Answer::Owed(kept) => {
            assert_eq!(kept, row(1));
            Owes::Still
        }
        short => panic!("the arena has a block for it: {short:?}"),
    };
    while went == Owes::Still {
        assert_eq!(
            (out.room, out.refused),
            (0, 1),
            "it stopped at the first refused"
        );
        (out.room, out.refused) = (each, 0);
        went = go_on(rows, span, 1, &mut out, true).expect("the cache owes it");
    }
    assert_eq!(go_on(rows, span, 1, &mut out, true), None, "owed no more");
    sns(&out.took)
}

/// An answer its link takes some of at a time is the answer a link with room for all of it is sent,
/// whatever its query asks: the sample refused is the next one sent, none is sent twice and none is
/// passed over, whether its link takes each alone or with those after it. Turned red by an answer that
/// goes on past the refused sample, one that reads the query's `_max`, `_sn` or `_time` in its first
/// part alone, one that sends again what left with a sample before it, and one that names a sample
/// after another its query did not ask for (`After`).
#[test]
fn an_answer_that_goes_on_is_the_whole_answer_whatever_was_asked() {
    let mut span = Span::of(QUEUE + 12 * PLAIN + OWED);
    let rows = declared(&mut span, 12);
    for sn in 0..12 {
        put(&rows, &mut span, sn);
    }
    let asked: [(Option<&'static [u8]>, Vec<u32>); 6] = [
        (None, (0..12).collect()),
        (Some(b"_max=5"), (7..12).collect()),
        (Some(b"_sn=2..8"), (2..9).collect()),
        (Some(b"_sn=2..8;_max=4"), (5..9).collect()),
        (Some(b"_time=[now(-25s)..]"), (5..12).collect()),
        (Some(b"_sn=40.."), Vec::new()),
    ];
    for (params, whole) in asked {
        for each in 1..=12 {
            for beside in 0..=12 {
                assert_eq!(
                    answered_by(&rows, &mut span, params, (each, beside)),
                    whole,
                    "{params:?} {each} at a time, {beside} beside each"
                );
            }
        }
    }
}

/// A sample refused for good is passed over, by an answer begun and by one gone on with, and the
/// answer owes nothing for it. Turned red by an answer that waits for the room of a reply that no room
/// lets out.
#[test]
fn a_sample_no_room_lets_out_is_passed_over() {
    let mut span = Span::of(1024);
    let rows = declared(&mut span, 6);
    for sn in 0..6 {
        put(&rows, &mut span, sn);
    }
    for unwritable in [1, 4] {
        let mut out = Narrow {
            room: 3,
            unwritable: Some(unwritable),
            ..Narrow::default()
        };
        let went = begin(&rows, &mut span, None, &mut out, &|| Some(row(1)));
        assert_eq!(went, Answer::Owed(row(1)));
        out.room = 3;
        assert_eq!(
            go_on(&rows, &mut span, 1, &mut out, true),
            Some(Owes::Nothing)
        );
        let whole: Vec<u32> = (0..6).filter(|sn| *sn != unwritable).collect();
        assert_eq!(sns(&out.took), whole);
    }
}

/// What a cache keeps after its query came is no part of the answer, and what it lets go of meanwhile
/// is lost from it, the rest sent once each. Turned red by an answer that ends at the newest sample as it
/// goes on, or one whose places do not move with the samples let go of.
#[test]
fn an_answer_goes_on_with_the_samples_its_query_found() {
    // (samples put meanwhile, what the second part then sends)
    let cases: [(u32, Vec<u32>); 5] = [
        (0, vec![2, 3, 4, 5]),
        (1, vec![2, 3, 4, 5]),
        (3, vec![3, 4, 5]),
        (5, vec![5]),
        (9, Vec::new()),
    ];
    for (more, rest) in cases {
        let mut span = Span::of(QUEUE + 7 * PLAIN + OWED);
        let rows = declared(&mut span, 6);
        for sn in 0..6 {
            put(&rows, &mut span, sn);
        }
        let mut out = Narrow {
            room: 2,
            ..Narrow::default()
        };
        let went = begin(&rows, &mut span, None, &mut out, &|| Some(row(1)));
        assert_eq!(went, Answer::Owed(row(1)));
        for sn in 6..6 + more {
            put(&rows, &mut span, sn);
        }
        out.took = Rec::default();
        out.room = 20;
        assert_eq!(
            go_on(&rows, &mut span, 1, &mut out, true),
            Some(Owes::Nothing)
        );
        assert_eq!(sns(&out.took), rest, "{more} put meanwhile");
    }
}

/// A cache owes several queries at once, each its own rest: each is ready once for each time room came,
/// one ended leaves the others as they were, and one ready is not ready again until room comes. Turned
/// red by one place for what a cache owes, or a chain that loses the blocks past one let go of.
#[test]
fn a_cache_owes_each_query_its_own_rest() {
    let mut span = Span::of(1024);
    let rows = declared(&mut span, 4);
    for sn in 0..4 {
        put(&rows, &mut span, sn);
    }
    let mut outs = [1, 2, 3].map(|room| Narrow {
        room,
        ..Narrow::default()
    });
    for (rid, out) in outs.iter_mut().enumerate() {
        let rid = rid as u32;
        assert_eq!(
            begin(&rows, &mut span, None, out, &|| Some(row(rid))),
            Answer::Owed(row(rid))
        );
    }
    let ready = |span: &mut Span, came| rows.queue().next_ready(span.table(), came);
    assert_eq!(ready(&mut span, false), None, "no room came yet");
    let mut each = vec![ready(&mut span, true)];
    while let Some(Some(_)) = each.last() {
        let next = ready(&mut span, false);
        assert!(
            each.len() < 5 && !(next.is_some() && each.contains(&next)),
            "each once: {each:?}"
        );
        each.push(next);
    }
    assert_eq!(each.len(), 4, "each of the three, then none: {each:?}");

    assert!(rows.queue().owes_no_more(span.table(), row(1)));
    assert!(
        !rows.queue().owes_no_more(span.table(), row(1)),
        "let go of once"
    );
    assert_eq!(go_on(&rows, &mut span, 1, &mut outs[1], true), None);
    for (rid, took) in [(0, 1), (2, 3)] {
        let out = &mut outs[rid as usize];
        assert_eq!(sns(&out.took).len(), took);
        out.room = 4;
        assert_eq!(go_on(&rows, &mut span, rid, out, true), Some(Owes::Nothing));
        assert_eq!(sns(&out.took), [0, 1, 2, 3]);
    }
    assert_eq!(ready(&mut span, true), None, "nothing is owed");
}

/// Without a stop, for a query nothing tells the room of, an answer goes on to its end past each sample
/// refused and owes nothing after. It says that it goes on from the reply it stopped at, and of none it
/// passes over. Turned red by a promise that outlasts the stop (`ReplyOut::goes_on`), whose requester
/// would be told of no sample passed over.
#[test]
fn an_answer_nothing_tells_the_room_of_ends_where_it_goes_on() {
    let mut span = Span::of(1024);
    let rows = declared(&mut span, 4);
    for sn in 0..4 {
        put(&rows, &mut span, sn);
    }
    let mut out = Narrow {
        room: 1,
        ..Narrow::default()
    };
    assert_eq!(
        begin(&rows, &mut span, None, &mut out, &|| Some(row(1))),
        Answer::Owed(row(1))
    );
    (out.room, out.refused) = (1, 0);
    assert_eq!(
        go_on(&rows, &mut span, 1, &mut out, false),
        Some(Owes::Nothing)
    );
    assert_eq!((sns(&out.took), out.refused), (vec![0, 1], 2));
    assert_eq!(
        out.promised,
        [true, false, false],
        "it goes on from the first alone"
    );
    assert!(!out.goes_on, "nor from what is answered after it");
    assert_eq!(go_on(&rows, &mut span, 1, &mut out, false), None);
}

/// An answer whose query is not kept, or whose rest finds no block free, says so and names the query
/// its host kept; the cache's samples stay. A query answered whole is not kept at all. Turned red by a
/// sample let go of for what is owed, or a short answer that reads as whole.
#[test]
fn an_answer_its_cache_cannot_keep_the_rest_of_is_said_to_be_short() {
    let mut span = Span::of(QUEUE + 4 * PLAIN);
    let rows = declared(&mut span, 4);
    for sn in 0..4 {
        put(&rows, &mut span, sn);
    }
    let kept = Cell::new(0);
    let keep = |answer: Option<QueryRow>| {
        kept.set(kept.get() + 1);
        answer
    };
    let mut begun = |room, answer| {
        let mut out = Narrow {
            room,
            ..Narrow::default()
        };
        begin(&rows, &mut span, None, &mut out, &|| keep(answer))
    };
    assert_eq!(begun(4, Some(row(1))), Answer::Whole);
    assert_eq!(kept.get(), 0, "a whole answer keeps no query");
    assert_eq!(begun(3, None), Answer::Short(None));
    assert_eq!(begun(3, Some(row(1))), Answer::Short(Some(row(1))));
    assert_eq!(kept.get(), 2);
    assert_eq!(sns(&rows_answered(&rows, &mut span, None)), [0, 1, 2, 3]);
}

/// The samples of a cache are moved together around the blocks it owes by, and an answer goes on after
/// it as before. Turned red by a block of what is owed taken for a sample as those are moved.
#[test]
fn an_answer_goes_on_after_the_samples_were_moved_together() {
    let mut span = Span::of(QUEUE + 5 * PLAIN + OWED);
    let rows = declared(&mut span, 3);
    for sn in 0..3 {
        put(&rows, &mut span, sn);
    }
    let mut out = Narrow {
        room: 1,
        ..Narrow::default()
    };
    let went = begin(&rows, &mut span, None, &mut out, &|| Some(row(1)));
    assert_eq!(went, Answer::Owed(row(1)));
    // The oldest goes for it, and leaves its block free before the others.
    put(&rows, &mut span, 3);
    assert!(
        records::tests::gather(span.table()),
        "CONTROL: a sample moved"
    );
    out.room = 9;
    assert_eq!(
        go_on(&rows, &mut span, 1, &mut out, true),
        Some(Owes::Nothing)
    );
    assert_eq!(sns(&out.took), [0, 1, 2]);
    let put_as = |(sn, (_, payload)): (usize, &(String, Vec<u8>))| *payload == [sn as u8; 8];
    assert!(out.took.keyed.iter().enumerate().all(put_as));
    assert_eq!(sns(&rows_answered(&rows, &mut span, None)), [1, 2, 3]);
}

/// A cache whose publisher ends hands out each query it owes once, owes no other from there on, and
/// answers nothing. Turned red by a query left kept in its session, or one owed anew behind the end.
#[test]
fn a_cache_that_ends_hands_out_the_queries_it_owes() {
    let (_words, span) = lent_words(2048);
    // SAFETY: `_words` outlives the cache.
    let lent = unsafe { lent_cache(span, 4, Overflow::EvictOldest) };
    for sn in 0..4 {
        assert_eq!(lent_put(&lent, sn), Ok(()));
    }
    let ended = Cell::new(false);
    let stands = || !ended.get();
    let filter = TimeGrammar(core_float);
    let begin = |rid, room| {
        let mut out = Narrow {
            room,
            ..Narrow::default()
        };
        let now = (NOW, &filter);
        let keep = || Some(row(rid));
        let went = lent
            .cache
            .answer_owing(&stands, "demo/k", &query(None), &mut out, now, &keep);
        (went, sns(&out.took))
    };
    assert_eq!(begin(1, 1), (Answer::Owed(row(1)), vec![0]));
    assert_eq!(begin(2, 2), (Answer::Owed(row(2)), vec![0, 1]));
    assert_eq!(lent.cache.next_ready(&stands, false), None);
    let ends = || ended.set(true);
    let mut handed = [(); 3].map(|()| lent.cache.owed_at_end(&ends));
    handed.sort_by_key(|row| row.map_or(u32::MAX, |row| row.rid));
    assert_eq!(handed, [Some(row(1)), Some(row(2)), None]);
    assert_eq!(
        begin(3, 1),
        (Answer::Whole, Vec::new()),
        "none begins behind the end"
    );
    assert_eq!(lent.cache.next_ready(&stands, true), None);
    assert!(!lent.cache.owes_no_more(&stands, row(1)));
    let mut out = Narrow::default();
    // SAFETY: read with `filter`'s kind alone.
    let went = unsafe {
        lent.cache
            .go_on::<TimeGrammar>(&stands, "demo/k", row(1), &mut out, true)
    };
    assert_eq!(went, None);
}

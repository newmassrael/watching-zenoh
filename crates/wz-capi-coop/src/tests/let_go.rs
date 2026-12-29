// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a hold's let-go writes (`CoreGuard::letting_go`): nothing where what the write filters'
//! verdicts and the session's own due are read off stands as each was last written, and each part
//! where its own moved, counted through the engine's test seam
//! (`Session::let_goes_written`). Each test runs in the simulated world (`tests::sim`): what the
//! session read is the script's, and no clock or thread of the host is waited on.

#[cfg(feature = "push")]
use wz_capi_port::FilteredPut;
use wz_capi_port::{FilterId, FilterPlane, WireKey};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;

use super::sim::{SetClock, Sim, SimEngine, StandIn};
use super::{CatchAll, Command, Stated};
use crate::engine::BetweenLetGoes;
use crate::{CoopLinks, EngineHold, Session};

/// The seed every test here runs on: the session's and the stand-in's entropy.
const SEED: u64 = 0x5eed_1e70;

/// Each part of what a let-go reads, moved alone in the memo the last writing let-go left, has the
/// next let-go write: every part the build reads is compared. Turned red by a part left out of
/// `Declarations::verdicts_unmoved` or `Timing::due_unmoved`.
#[test]
fn a_let_go_writes_again_where_any_one_part_moved() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let parts = BetweenLetGoes::parts();
    assert!(parts >= 4, "the verdicts' four parts at least: {parts}");
    for part in 0..parts {
        assert_eq!(
            engine.let_goes_written(BetweenLetGoes::PartMoved(part)),
            1,
            "part {part} moved alone"
        );
    }
    // CONTROL: the same two let-goes with nothing moved write nothing.
    assert_eq!(engine.let_goes_written(BetweenLetGoes::Nothing), 0);
}

/// A let-go right after another, with nothing moved between them, writes nothing. Turned red by a
/// let-go that publishes and writes the due whatever it reads (`CoreGuard::due_stands` answering `false`).
#[test]
fn a_let_go_after_a_hold_that_moved_nothing_writes_nothing() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    assert_eq!(engine.let_goes_written(BetweenLetGoes::Nothing), 0);
}

/// A write of the faces' peer tables moves what the verdicts are read off, so the let-go after it
/// writes them. Turned red by the verdicts' inputs leaving out the count of those writes.
#[test]
fn a_let_go_after_the_faces_were_written_writes_again() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    assert_eq!(engine.let_goes_written(BetweenLetGoes::FacesWritten), 1);
}

/// A write of a filter's row asks the next let-go to publish whatever it reads
/// (`EngineHalf::republish`), and it does. Turned red by a `republish` that leaves the memo.
#[test]
fn a_let_go_asked_to_publish_writes_again() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    assert_eq!(engine.let_goes_written(BetweenLetGoes::Republished), 1);
}

/// A subscriber declared before the session's links come up, while no write filter stands, moves
/// neither what the verdicts are read off nor the session's own due: the let-go of its declaration
/// writes neither. Nor does a filter declared after it, which is judged for the first that asks. A
/// write of the faces' tables moves the verdicts' alone, whose let-go writes them once and reads no
/// due. The CONTROL is a matching
/// listener left owed its telling, which is the session's due and no part of the verdicts. Turned
/// red by a declaration no filter is judged by that writes the verdicts
/// (`SessionTables::count_declared`) or by a filter's own, by a let-go that writes the due where the verdicts alone moved
/// (`CoreGuard::letting_go`), or by a due that leaves out what a listener is owed (`Timing::due_unmoved`).
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_declaration_leaves_the_sessions_due_as_it_was_written() {
    use wz_capi_port::{ListenerAsk, SubscriberSink};
    use wz_session_core::sink::SampleRef;

    let sim = Sim::new(SEED);
    let engine = sim.assembled(sim.config());
    engine.hold_links_to_first_step();
    // The first hold let go of writes both parts, whatever it moved.
    let _ = engine.let_goes_written(BetweenLetGoes::Nothing);
    let written = || (engine.verdict_writes(), engine.due_readings());
    let before = written();
    let heard = SubscriberSink::shared(|_: &SampleRef<'_>| {});
    engine
        .declare_entity_on_wire(
            "demo/let-go/early",
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(Locality::Any, heard),
        )
        .expect("a row is free");
    let after = written();
    assert_eq!((after.0 - before.0, after.1 - before.1), (0, 0));
    engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            FIRST,
            &WireKey::literal(),
            None,
            Locality::Any,
            None,
        )
        .expect("a row is free");
    let filtered = written();
    assert_eq!((filtered.0 - after.0, filtered.1 - after.1), (0, 0));
    let after = filtered;
    assert_eq!(engine.let_goes_written(BetweenLetGoes::FacesWritten), 1);
    let faces = written();
    assert_eq!((faces.0 - after.0, faces.1 - after.1), (1, 0));
    assert_eq!(engine.let_goes_written(BetweenLetGoes::ListenerOwed), 1);
    let owed = written();
    assert_eq!(
        (owed.0 - faces.0, owed.1 - faces.1),
        (0, 1),
        "CONTROL: a move of the due alone"
    );
}

/// A peer's declaration on a key no write filter of the session meets moves nothing the filters'
/// verdicts or their listeners are read off, so the faces' tables are not marked written for it
/// and the let-go after it publishes nothing again; one on a filter's key is. The CONTROL is the
/// declaration on the second filter's key, which opens it and is the one write counted. Each wait
/// is for what the session read, never for a time: the router reads both filters' Interests
/// before it is told to declare, so its answers lie ahead of every declaration on the link, and
/// the first filter opening is the barrier past which the engine has read them. Turned red by a
/// Declare's dispatch that marks the tables written whatever the record moved
/// (`Dispatch::dispatch_declare_record` handing the face out as written), and, in a build with
/// liveliness, by the read of a Declare's token marking them (`registry::lend_token`).
#[test]
fn a_peers_declaration_on_a_key_no_filter_meets_marks_nothing_written() {
    let marked = writes_marked_with([Command::DeclareSubscriber(2, "demo/let-go/elsewhere")]);
    assert_eq!(
        marked, 1,
        "the declaration on the second filter's key alone marks the faces' tables written"
    );
}

/// A peer that declares again an id it holds, on a key no filter meets, lets go of the key it named
/// before, so the faces' tables are marked written for it and the filter that key opened is judged
/// again. The CONTROL is the same key declared under an id the peer does not hold, which marks
/// nothing. Turned red by a declaration answered by its new key alone (`Bound::held`).
#[test]
fn a_peers_id_declared_again_marks_the_key_it_named_before() {
    const ELSEWHERE: &str = "demo/let-go/elsewhere";
    assert_eq!(
        writes_marked_with([Command::DeclareSubscriber(2, ELSEWHERE)]),
        1,
        "CONTROL: the declaration on the second filter's key alone"
    );
    assert_eq!(
        writes_marked_with([Command::DeclareSubscriber(1, ELSEWHERE)]),
        2,
        "the id that opened the first filter names another key now"
    );
}

/// A peer's declaration of a key alone moves no row its write filters' verdicts are read off, so
/// it marks the faces' tables written no more than a subscriber on a key no filter meets, though
/// the key is a filter's own. The CONTROL is the same declaration on the filter's key, of a
/// subscriber, which is the one write counted. Turned red by a key's entry
/// that marks the tables whatever its record moved (`ControlParts::dispatch_key_declare`).
#[cfg(feature = "push")]
#[test]
fn a_peers_key_declaration_marks_nothing_written() {
    let marked = writes_marked_with([
        Command::DeclareKeyexpr(8, SECOND),
        Command::DeclareKeyexpr(9, "demo/let-go/elsewhere"),
    ]);
    assert_eq!(
        marked, 1,
        "the subscriber on the second filter's key alone marks the faces' tables written"
    );
}

/// The hold of a peer's declaration that moved nothing a hold's end reads is let go of as a read's: a
/// key's, a token's no subscriber stands to hear, a subscriber's on a key no filter meets, and the
/// undeclaration of each. One that moved something ends as every other hold does: a subscriber's on
/// a filter's key, declared and undeclared. A declaration that answers an Interest is read as any
/// other, of a peer that answered one before and of one that did not. Each is read in a take of
/// its own. A session stepped under its own lock keeps
/// that lock past the record, so no hold of it is a declaration's alone. Turned red by a
/// `DirectSink::on_declare` that tells its end nothing of what the record moved, either way.
#[cfg(feature = "push")]
#[test]
fn a_declaration_that_moved_nothing_lets_the_session_go_as_a_read() {
    use core::sync::atomic::Ordering;
    use wz_session_core::driver_loop::RecordKind;

    const ELSEWHERE: &str = "demo/let-go/elsewhere";
    fn ends_of(
        sim: &Sim,
        router: &StandIn,
        engine: &SimEngine,
        command: Command,
        what: &str,
    ) -> (usize, u64) {
        let read = || {
            (
                engine.takes.quiet_ends.load(Ordering::SeqCst),
                engine.faces_written(),
            )
        };
        let declared =
            || engine.takes.record_entries[RecordKind::Declare as usize].load(Ordering::SeqCst);
        let (before, entered) = (read(), declared());
        router.send(command);
        sim.steps_until(engine, 0, what, || declared() > entered);
        sim.rest(engine);
        let after = read();
        (after.0 - before.0, after.1 - before.1)
    }

    let sim = Sim::new(SEED);
    let (router, engine, _) = filtering(&sim, sim.config());
    sim.rest(&engine);
    let ends = |command, what: &str| ends_of(&sim, &router, &engine, command, what);
    let quiet = (usize::from(!cfg!(wz_one_lock)), 0);
    let moving = (0, 1);
    assert_eq!(ends(Command::DeclareKeyexpr(8, SECOND), "a key"), quiet);
    #[cfg(feature = "liveliness")]
    {
        assert_eq!(ends(Command::DeclareToken(4, SECOND), "a token"), quiet);
        assert_eq!(ends(Command::UndeclareToken(4), "a token to go"), quiet);
    }
    assert_eq!(
        ends(
            Command::DeclareSubscriber(1, ELSEWHERE),
            "a subscriber no filter meets"
        ),
        quiet
    );
    assert_eq!(
        ends(
            Command::PushThenUndeclareSubscriber(1, ELSEWHERE, b"v"),
            "that subscriber to go"
        ),
        quiet
    );
    assert_eq!(
        ends(
            Command::DeclareSubscriber(2, SECOND),
            "a subscriber a filter meets"
        ),
        moving
    );
    assert_eq!(
        ends(
            Command::PushThenUndeclareSubscriber(2, ELSEWHERE, b"v"),
            "that subscriber to go"
        ),
        moving
    );
    let asked = wz_session_core::extbound::INITIAL_INTEREST_ID + 1;
    let answer = || Command::AnswerSubscriber(asked, 3, ELSEWHERE);
    assert_eq!(
        ends(answer(), "an answer of a router that ended one"),
        quiet
    );

    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    router.send(Command::MuteInterests);
    sim.rest(&engine);
    filters_of(&sim, &router, &engine);
    sim.rest(&engine);
    assert_eq!(
        ends_of(&sim, &router, &engine, answer(), "the first answer"),
        quiet
    );
}

/// The hold a run of declarations is read under ends as one that moved something where any of them
/// did, whatever was read under it after: a subscriber on a filter's key opens the filter though a
/// key's declaration ends the run. The three units lie whole in the stream before the session reads,
/// so one take of its input reads them. The CONTROL is the same run without the subscriber, which
/// ends once, as a read. Turned red by a run whose end is told of its last declaration alone
/// (`DirectSink::quiet`).
#[cfg(all(feature = "push", feature = "threads", not(wz_one_lock)))]
#[test]
fn a_run_of_declarations_ends_as_what_any_of_them_moved() {
    use super::sim::STAND_IN_AT;
    use core::sync::atomic::Ordering;

    let sim = Sim::new(SEED);
    let router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::None);
    let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
    let [_, second] = filters_of(&sim, &router, &engine);
    sim.rest(&engine);
    let ends_of = |run: [Command; 3]| {
        let before = engine.takes.quiet_ends.load(Ordering::SeqCst);
        for command in run {
            router.send(command);
            sim.turn();
        }
        sim.rest(&engine);
        engine.takes.quiet_ends.load(Ordering::SeqCst) - before
    };
    let keys = [8, 9, 10].map(|id| Command::DeclareKeyexpr(id, SECOND));
    assert_eq!(ends_of(keys), 1, "CONTROL: one take, let go of as a read");
    assert!(engine.write_filter_active(second), "CONTROL: still shut");
    let moved = ends_of([
        Command::DeclareKeyexpr(11, SECOND),
        Command::DeclareSubscriber(1, SECOND),
        Command::DeclareKeyexpr(12, SECOND),
    ]);
    assert_eq!(moved, 0, "the subscriber moved what the end reads");
    assert!(
        !engine.write_filter_active(second),
        "the end of the run judged the filter"
    );
}

/// A peer's declaration answers the filter it opens where it meets it, and the other filter keeps the
/// answer it had, so the judging after it searches what the peers declared for neither.
/// A router answers the filters in the faces' stead, so a build with one searches for both.
/// Turned red by a dispatch that tells the planes no count (`TakenAhead::written`), by one
/// that tells another than the one write it counts, or by a filter whose answer does not stand where
/// the key met another alone (`WriteFilterRow::stands`).
#[cfg(feature = "push")]
#[test]
fn a_peers_declaration_answers_the_filter_it_opens_with_no_search() {
    let (before, after) = counted_by([], |engine| engine.peer_looks());
    let searched = if cfg!(feature = "router") { 2 } else { 0 };
    assert_eq!(after - before, searched);
}

/// A peer's subscriber that alone had opened a filter shuts it on going, and the other filter keeps
/// its answer, with nothing the peers declared searched for either. One of two on a filter's key
/// leaves it open, and the last of them shuts it, which the peers are searched for. Turned red by a
/// retraction
/// that leaves every filter to be read again (`SessionTables::write_filters_lost`), or by one that
/// shuts a filter another subscriber opens (`PeersAnswer::OpenByOne` kept by a second one).
#[cfg(feature = "push")]
#[test]
fn a_peers_retraction_shuts_the_filter_it_alone_opened_with_no_search() {
    let sim = Sim::new(SEED);
    let (router, engine, [first, second]) = filtering(&sim, sim.config());
    // The router's answer to each filter ended, which is a write of its own.
    sim.rest(&engine);
    let moved = |command, what: &str| {
        let (written, looks) = (engine.faces_written(), engine.peer_looks());
        router.send(command);
        sim.steps_until(&engine, 0, what, || engine.faces_written() > written);
        let shut = [first, second].map(|filter| engine.write_filter_active(filter));
        // A router answers the filters in the faces' stead, whose searches are its own.
        let searches = (!cfg!(feature = "router")).then(|| engine.peer_looks() - looks);
        (shut, searches)
    };
    let searched = |searches| (!cfg!(feature = "router")).then_some(searches);
    let gone = |id| Command::PushThenUndeclareSubscriber(id, "demo/let-go/elsewhere", b"v");
    let opened = moved(Command::DeclareSubscriber(1, FIRST), "the first to come");
    assert_eq!(opened.0, [false, true]);
    let opened = moved(Command::DeclareSubscriber(2, SECOND), "the second to come");
    assert_eq!(opened.0, [false, false]);
    assert_eq!(
        moved(gone(2), "the second to go"),
        ([false, true], searched(0)),
        "it alone had opened the filter"
    );
    for id in [3, 4] {
        assert_eq!(
            moved(Command::DeclareSubscriber(id, SECOND), "one of two to come"),
            ([false, false], searched(0))
        );
    }
    assert_eq!(
        moved(gone(3), "one of two to go"),
        ([false, false], searched(1)),
        "the other one keeps it open"
    );
    assert_eq!(
        moved(gone(4), "the last to go"),
        ([false, true], searched(1)),
        "and is no more"
    );
}

/// A peer's id declared again on another filter's key shuts the filter whose key it named before as
/// it opens the other. The CONTROL is each filter as the id's first declaration left it. Turned red
/// by a declaration of a held id that leaves the filters its new key does not meet their answers
/// (`Watches::unread` where `Bound::held`).
#[cfg(feature = "push")]
#[test]
fn a_peers_id_declared_again_shuts_the_filter_its_old_key_opened() {
    let sim = Sim::new(SEED);
    let (router, engine, [first, second]) = filtering(&sim, sim.config());
    let shut = || [first, second].map(|filter| engine.write_filter_active(filter));
    router.send(Command::DeclareSubscriber(1, FIRST));
    sim.steps_until(&engine, 0, "the first filter to open", || {
        !engine.write_filter_active(first)
    });
    assert_eq!(shut(), [false, true], "CONTROL");
    router.send(Command::DeclareSubscriber(1, SECOND));
    sim.steps_until(&engine, 0, "the second filter to open", || {
        !engine.write_filter_active(second)
    });
    assert_eq!(shut(), [true, false]);
}

/// A declaration past the rows is one no filter can be told of again, so every filter opens, whatever
/// key it named. The CONTROL is both filters shut before the peer declares. Turned red by a
/// refused declaration that leaves the filters its key does not meet their answers
/// (`Watches::unread` where `RemoteDeclPeer::bind` refuses).
#[cfg(feature = "push")]
#[test]
fn a_declaration_past_the_rows_opens_every_filter() {
    use wz_session_core::limit_binding::Quota;
    // A build whose domain is one value states no lower quota.
    if wz_session_core::limits::SessionLimits::defaults()
        .select_max_remote_decls(Quota::at_most(1))
        .is_err()
    {
        return;
    }
    let sim = Sim::new(SEED);
    let mut config = sim.config();
    config
        .limits
        .select_max_remote_decls(Quota::at_most(1))
        .expect("the quota the test began by asking for");
    let (router, engine, filters) = filtering(&sim, config);
    let shut = || filters.map(|filter| engine.write_filter_active(filter));
    assert_eq!(shut(), [true, true], "CONTROL");
    router.send(Command::DeclareSubscriber(1, "demo/let-go/elsewhere"));
    router.send(Command::DeclareSubscriber(2, SECOND));
    sim.steps_until(&engine, 0, "the second filter to open", || {
        !engine.write_filter_active(filters[1])
    });
    assert_eq!(shut(), [false, false]);
}

/// A peer's token moves no row its write filters' verdicts are read off, so its declaration and its
/// undeclaration mark the faces' tables written no more than a key's do, and no verdict is judged
/// again for them, though the token stands on a filter's own key. The CONTROL is the subscriber on
/// that key after them, which is the one write and the one judging counted. Turned red by a token's
/// record answered as a move of what the session reads (`dispatch_declare_view_with_local`).
#[cfg(feature = "liveliness")]
#[test]
fn a_peers_token_marks_nothing_written_and_judges_no_filter_again() {
    let moved = moved_by([
        Command::DeclareToken(8, SECOND),
        Command::DeclareToken(9, "demo/let-go/elsewhere"),
        Command::UndeclareToken(8),
        Command::UndeclareToken(9),
    ]);
    assert_eq!(
        moved,
        (1, 1),
        "(tables marked written, verdicts judged) by the subscriber on the filter's key alone"
    );
}

/// What reads a peer's declarations stays right across its tokens: a filter's verdict, a matching
/// listener and a liveliness subscriber on one key each hear of their own kind alone, a token
/// before and beside a subscriber opening and closing nothing, and the subscriber's coming and going
/// told after tokens as it is without them. The CONTROL is each kind's own declaration, which
/// moves its reader. Turned red by a token counted as a subscriber or a queryable, or by one that
/// keeps the declaration after it from being read.
#[cfg(all(feature = "liveliness", feature = "push"))]
#[test]
fn what_reads_a_peers_declarations_stays_right_across_its_tokens() {
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{ListenerAsk, LivelinessSink};
    use wz_session_core::declare::liveliness_sample::LivelinessSampleKind;

    const KEY: &str = "demo/let-go/first";
    let sim = Sim::new(SEED);
    let router = sim.stream_stand_in();
    let engine = sim.open_ip(sim.stream_config());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            "demo/let-go/**",
            WireKey::literal(),
            None,
            ListenerAsk::liveliness_subscriber(
                false,
                LivelinessSink::shared(move |sample| into.lock().unwrap().push(sample.kind)),
            ),
        )
        .expect("the engine has liveliness");
    let filter = |plane| {
        engine
            .declare_write_filter(
                plane,
                KEY,
                &WireKey::literal(),
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some(KEY),
                    aggregate: false,
                }),
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id
    };
    let publisher = filter(FilterPlane::Subscribers);
    #[cfg(feature = "query")]
    let querier = filter(FilterPlane::Queryables {
        complete_required: false,
    });
    #[cfg(feature = "key-matching-listener")]
    let matched = {
        let matched = Arc::new(Mutex::new(Vec::new()));
        let into = matched.clone();
        engine
            .declare_matching_listener(
                FilterPlane::Subscribers,
                KEY,
                wz_capi_port::MatchingSink::shared(move |matching| {
                    into.lock().unwrap().push(matching)
                }),
                false,
            )
            .expect("a session with rows left declares");
        matched
    };
    let asked = 2 + usize::from(cfg!(feature = "query"));
    sim.reads_until(&engine, "the router to read every Interest", || {
        router.seen(|s| s.interests) >= asked
    });

    // A token's coming is heard, and opens neither filter.
    let tokens = |count: usize, what: &str| {
        sim.reads_until(&engine, what, || heard.lock().unwrap().len() == count);
    };
    router.send(Command::DeclareToken(1, KEY));
    tokens(1, "the token to be heard");
    assert!(engine.write_filter_holds_back(publisher));
    #[cfg(feature = "query")]
    assert!(engine.write_filter_holds_back(querier));

    // A subscriber beside it opens the publisher's, and the token's going closes nothing.
    router.send(Command::DeclareSubscriber(2, KEY));
    sim.reads_until(
        &engine,
        "CONTROL: the subscriber to open the filter",
        || !engine.write_filter_holds_back(publisher),
    );
    router.send(Command::UndeclareToken(1));
    tokens(2, "the token's going to be heard");
    assert!(!engine.write_filter_holds_back(publisher));
    #[cfg(feature = "query")]
    assert!(engine.write_filter_holds_back(querier));

    // The queryables' plane, opened after a token and closed with one standing.
    #[cfg(feature = "key-matching-listener")]
    {
        router.send(Command::DeclareQueryable(3, KEY, true));
        #[cfg(feature = "query")]
        sim.reads_until(&engine, "CONTROL: the queryable to open its filter", || {
            !engine.write_filter_holds_back(querier)
        });
        router.send(Command::DeclareToken(4, KEY));
        tokens(3, "a second token to be heard");
        #[cfg(feature = "query")]
        assert!(!engine.write_filter_holds_back(querier));
        router.send(Command::UndeclareQueryable(3));
        router.send(Command::UndeclareToken(4));
        tokens(4, "the second token's going to be heard");
        #[cfg(feature = "query")]
        assert!(engine.write_filter_holds_back(querier));
        assert!(!engine.write_filter_holds_back(publisher));
    }

    // The subscriber's going closes the publisher's filter, a token standing.
    let stood = heard.lock().unwrap().len();
    router.send(Command::DeclareToken(5, KEY));
    tokens(stood + 1, "the last token to be heard");
    router.send(Command::PushThenUndeclareSubscriber(2, KEY, b"v"));
    sim.reads_until(&engine, "CONTROL: the filter to close", || {
        engine.write_filter_holds_back(publisher)
    });
    #[cfg(feature = "key-matching-listener")]
    assert_eq!(
        *matched.lock().unwrap(),
        [true, false],
        "the listener is told the subscriber's coming and going alone"
    );
    let heard = heard.lock().unwrap();
    assert!(
        heard.iter().enumerate().all(|(at, kind)| {
            *kind
                == if at % 2 == 0 {
                    LivelinessSampleKind::Put
                } else {
                    LivelinessSampleKind::Delete
                }
        }),
        "each token came and went, in order: {heard:?}"
    );
}

/// The last write filter's undeclaration leaves no verdict of it published, though a session that
/// keeps no filter judges none, and a filter declared after it, which may take its slot, has none
/// until it is asked for. The CONTROL is the first filter's own verdict, held back with no peer that
/// declared a match. Turned red by a let-go that leaves the words of a filter that went
/// (`FilterVerdicts::clear` left out of `Declarations::write_verdicts_at`).
#[cfg(feature = "push")]
#[test]
fn the_last_filters_undeclaration_leaves_no_verdict_of_it() {
    let sim = Sim::new(SEED);
    let router = sim.stream_stand_in();
    let engine = sim.open_ip(sim.stream_config());
    // The peer told all it holds: nothing.
    router.send(Command::FinishInitial);
    sim.rest(&engine);
    let filter = || {
        engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                FIRST,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a row is free")
            .id
    };
    let first = filter();
    assert!(engine.write_filter_holds_back(first), "CONTROL");
    assert_eq!(
        engine.verdict_published(first),
        (Some(true), true),
        "CONTROL"
    );
    engine.undeclare_write_filter(first);
    assert_eq!(engine.verdict_published(first), (None, true));
    let second = filter();
    assert_eq!(engine.verdict_published(second), (None, true));
    assert!(engine.write_filter_holds_back(second));
    assert_eq!(engine.verdict_published(second), (Some(true), true));
    assert_eq!(engine.verdict_published(first), (None, true));
}

/// A write filter declared before any link of its session came up has no verdict, asked for or not, while the
/// session refuses a write for want of a link and keeps no entity of its own: no peer said anything it
/// could be judged by, and it holds nothing back, as its word would say. A subscriber of the
/// session's own has it judged, and so does the link that comes up, by which it lets a write through
/// until the peer told all it holds, and holds back from then on, with no match declared. The CONTROL is a session that sends a write whether or not a link is
/// up, whose filter is judged as it is asked for. Turned red by a let-go that leaves a filter unjudged
/// once a link came up or an entity stands (`Declarations::write_verdicts_at`), or by
/// one that judges it before.
#[cfg(feature = "push")]
#[test]
fn a_filter_is_judged_by_none_before_a_link_came_up() {
    use wz_capi_port::{ListenerAsk, SubscriberSink};
    use wz_session_core::policy::SendWithoutLink;
    use wz_session_core::sink::SampleRef;

    for (without_link, subscribed) in [
        (SendWithoutLink::Refuse, false),
        (SendWithoutLink::Refuse, true),
        (SendWithoutLink::Accept, false),
    ] {
        let at = format!("{without_link:?}, subscribed {subscribed}");
        let sim = Sim::new(SEED);
        let router = sim.stream_stand_in();
        let config = sim.stream_config();
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_send_without_link(without_link)
            .expect("the test build's domain holds every value");
        let engine = sim.open_ip_begun_on(super::sim::SESSION_HOST, config, policy);
        assert_eq!(engine.faces_up(), 0, "{at}: the open only began its dial");
        let filter = engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                FIRST,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a row is free")
            .id;
        let refuses = without_link == SendWithoutLink::Refuse;
        assert_eq!(
            engine.verdict_published(filter),
            (None, true),
            "{at}: as it was declared"
        );
        assert_eq!(engine.holds_back(filter), !refuses, "{at}");
        assert_eq!(
            engine.verdict_published(filter),
            ((!refuses).then_some(true), true),
            "{at}: as it was asked for"
        );
        if subscribed {
            engine
                .declare_entity_on_wire(
                    SECOND,
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                    ),
                )
                .expect("a row is free");
            assert_eq!(
                engine.verdict_published(filter),
                (Some(false), true),
                "{at}: an entity of its own stands"
            );
        }
        sim.steps_until(&engine, 0, "the link to come up", || engine.faces_up() == 1);
        sim.rest(&engine);
        assert_eq!(
            engine.verdict_published(filter),
            (Some(false), true),
            "{at}: the link came up, and its peer has told nothing"
        );
        router.send(Command::FinishInitial);
        sim.rest(&engine);
        assert_eq!(
            engine.verdict_published(filter),
            (Some(true), true),
            "{at}: the peer told all it holds, and no match"
        );
    }
}

/// The session's own subscriber that came while no write filter stood is counted by the filter
/// declared after it, and its going is too: a hold that finds no filter judges none, and leaves
/// nothing the filter declared next is judged without. The CONTROL is a filter on a key the
/// subscriber does not reach, held back. Turned red by a let-go that keeps what the verdicts stand
/// at as it was where no filter stands (`Declarations::write_verdicts_at`), or by one that leaves
/// by the words alone, none of which a new filter has yet (`FilterVerdicts::names_none`).
#[cfg(all(feature = "push", feature = "local-subscriber"))]
#[test]
fn a_filter_counts_the_own_subscriber_that_came_while_none_stood() {
    use wz_capi_port::{ListenerAsk, SubscriberSink};
    use wz_session_core::sink::SampleRef;

    let sim = Sim::new(SEED);
    let router = sim.stream_stand_in();
    let engine = sim.open_delivering_on(super::sim::SESSION_HOST, sim.stream_config());
    // The peer told all it holds: nothing.
    router.send(Command::FinishInitial);
    sim.rest(&engine);
    let subscribe = || {
        engine
            .declare_entity_on_wire(
                FIRST,
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("a row is free")
            .id
    };
    let filter = |key: &'static str| {
        engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                key,
                &WireKey::literal(),
                None,
                Locality::Any,
                None,
            )
            .expect("a row is free")
            .id
    };
    let own = subscribe();
    let (first, second) = (filter(FIRST), filter(SECOND));
    assert!(!engine.write_filter_holds_back(first));
    assert_eq!(engine.verdict_published(first), (Some(false), true));
    assert_eq!(
        engine.verdict_published(second),
        (Some(true), true),
        "CONTROL"
    );
    engine.undeclare_entity(own);
    assert_eq!(
        engine.verdict_published(first),
        (Some(true), true),
        "its going is judged while the filter stands"
    );
    let again = subscribe();
    assert_eq!(engine.verdict_published(first), (Some(false), true));
    engine.undeclare_write_filter(first);
    engine.undeclare_write_filter(second);
    engine.undeclare_entity(again);
    assert_eq!(engine.verdict_published(first), (None, true));
    assert!(
        engine.write_filter_holds_back(filter(FIRST)),
        "gone while none stood"
    );
}

/// A write filter's declaration judges nothing, whatever the session holds: its first put has it
/// judged, once, and is held back by what that found, and the puts after it read the word. The
/// CONTROL is the second put, held back too. Turned red by a declaration that has the verdicts
/// judged (`SessionTables::write_row`), by a first put that goes on unjudged (`Session::way_of`
/// answering none), or by puts judged each in its turn.
#[cfg(feature = "push")]
#[test]
fn a_filters_first_put_has_it_judged_once() {
    let sim = Sim::new(SEED);
    let router = sim.stream_stand_in();
    let engine = sim.open_ip(sim.stream_config());
    // The peer told all it holds: nothing.
    router.send(Command::FinishInitial);
    sim.rest(&engine);
    let before = engine.verdict_writes();
    let filter = filter_with(&engine, FIRST, None);
    assert_eq!(engine.verdict_published(filter), (None, true));
    assert_eq!(engine.verdict_writes(), before, "declared");
    let params = plain_params();
    for put in ["the first put", "CONTROL: the put after it"] {
        assert_eq!(
            engine.put_plain_filtered(filter, b"v", &params),
            FilteredPut::Suppressed,
            "{put}"
        );
        assert_eq!(engine.verdict_published(filter), (Some(true), true));
        assert_eq!(engine.verdict_writes() - before, 1, "{put}");
    }
}

/// A filter asked for before its first put is made is judged by the asking, so a door that makes no
/// body for a write held back makes none for the first either. The CONTROL is the filter declared
/// and not asked. Turned red by an answer read off the word alone (`Session::holds_back`).
#[cfg(feature = "push")]
#[test]
fn a_filter_asked_before_its_first_put_answers_as_judged() {
    let sim = Sim::new(SEED);
    let router = sim.stream_stand_in();
    let engine = sim.open_ip(sim.stream_config());
    // The peer told all it holds: nothing.
    router.send(Command::FinishInitial);
    sim.rest(&engine);
    let filter = filter_with(&engine, FIRST, None);
    assert_eq!(engine.verdict_published(filter), (None, true), "CONTROL");
    assert!(engine.holds_back(filter));
    assert_eq!(engine.verdict_published(filter), (Some(true), true));
}

/// The let-go after an undeclaration writes the verdicts of the first filters and none of a filter
/// past them that nobody asked of, whose word would take a page of its own; the first that asks has it judged,
/// and every let-go after that writes it again. The CONTROL is the first filters', which lie with
/// what the open wrote. Turned red by a let-go that writes every filter's word
/// (`FilterVerdicts::writes`), or by one that leaves a word that stands as it was.
#[cfg(feature = "push")]
#[test]
fn a_let_go_writes_no_word_of_a_later_filter_nobody_asked_of() {
    // Past the filters whose words lie with the fields the open writes.
    const MANY: usize = 66;
    // A build of few filters keeps every word there.
    if wz_session_core::session_tables::FILTER_ROWS <= 256 {
        return;
    }
    let sim = Sim::new(SEED);
    let router = sim.stream_stand_in();
    let engine = sim.open_ip(sim.stream_config());
    // The peer told all it holds: nothing.
    router.send(Command::FinishInitial);
    sim.rest(&engine);
    let filters: Vec<_> = (0..MANY)
        .map(|_| filter_with(&engine, FIRST, None))
        .collect();
    let (near, last) = (filters[2], filters[MANY - 1]);
    engine.undeclare_write_filter(filters[0]);
    assert_eq!(
        engine.verdict_published(near),
        (Some(true), true),
        "CONTROL"
    );
    assert_eq!(engine.verdict_published(last), (None, true));
    assert_eq!(
        engine.put_plain_filtered(last, b"v", &plain_params()),
        FilteredPut::Suppressed,
        "the first put has it judged"
    );
    assert_eq!(engine.verdict_published(last), (Some(true), true));
    router.send(Command::DeclareSubscriber(1, FIRST));
    sim.steps_until(&engine, 0, "the filters to open", || {
        !engine.write_filter_active(near)
    });
    assert_eq!(engine.verdict_published(last), (Some(false), true));
}

/// A first put that may be dropped waits for no holder of the session: it is judged by none and
/// answered not plain, for its door to make it again of its options. The CONTROL is the same put
/// with the session free, which has the filter judged and is held back. Turned red by a first put
/// that waits for the session whatever its congestion control
/// (`Session::way_judged_first`), which never returns here, or by one that takes the filter for open.
#[cfg(all(feature = "push", feature = "threads"))]
#[test]
fn a_first_put_that_may_be_dropped_waits_for_no_holder_of_the_session() {
    let sim = Sim::new(SEED);
    let router = sim.stream_stand_in();
    let engine = sim.open_ip(sim.stream_config());
    // The peer told all it holds: nothing.
    router.send(Command::FinishInitial);
    sim.rest(&engine);
    let filter = filter_with(&engine, FIRST, None);
    let params = plain_params();
    let put = || engine.put_plain_filtered(filter, b"v", &params);
    engine.count_a_hold(|| {
        assert_eq!(put(), FilteredPut::NotPlain);
        assert!(!engine.holds_back(filter), "nor does the asking wait");
    });
    assert_eq!(engine.verdict_published(filter), (None, true));
    assert_eq!(put(), FilteredPut::Suppressed, "CONTROL");
}

/// What a peer declares between a filter's declaration and its first put judges the filter, once,
/// and the put after it has nothing judged again. The CONTROL is the filter open to that put.
/// Turned red by a first put that judges a filter that has its word (`Declarations::judge_first`).
#[cfg(feature = "push")]
#[test]
fn a_peers_declaration_before_the_first_put_judges_the_filter_once() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let filter = filter_with(&engine, FIRST, Some(FIRST));
    sim.steps_until(&engine, 0, "the router to read the Interest", || {
        router.seen(|s| s.interests) >= 1
    });
    sim.rest(&engine);
    let before = engine.verdict_writes();
    router.send(Command::DeclareSubscriber(1, FIRST));
    sim.steps_until(&engine, 0, "the filter to open", || {
        !engine.write_filter_active(filter)
    });
    assert_eq!(engine.verdict_published(filter), (Some(false), true));
    assert_eq!(engine.verdict_writes() - before, 1, "by the declaration");
    assert_eq!(
        engine.put_plain_filtered(filter, b"v", &plain_params()),
        FilteredPut::Sent(Ok(0)),
        "CONTROL"
    );
    assert_eq!(engine.verdict_writes() - before, 1, "and by no put");
}

/// Past the loss of its session's one link no filter holds a put back, whatever the link's peer had
/// told and whether the filter was asked for its verdict before: a session that refuses a write no
/// link takes refuses each, and answers none as sent. The CONTROL is the filter the peer told of no
/// match, held back while the link was up. Turned red by a filter that answers as its lost link left
/// it (`Declarations::write_verdicts_at`), or by one judged by the peers a session with no link has.
#[cfg(feature = "push")]
#[test]
fn past_the_loss_of_its_link_no_filter_holds_a_put_back() {
    use wz_session_core::policy::SendWithoutLink;

    use crate::CoopConfig;

    let sim = Sim::new(SEED);
    let router = sim.stream_stand_in();
    let config = sim.stream_config().with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    });
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_send_without_link(SendWithoutLink::Refuse)
        .expect("the test build's domain holds every value");
    let engine = sim.open_ip_under(config, policy);
    let asked = filter_with(&engine, FIRST, Some(FIRST));
    sim.steps_until(&engine, 0, "the router to read the Interest", || {
        router.seen(|s| s.interests) >= 1
    });
    router.send(Command::DeclareSubscriber(1, FIRST));
    sim.steps_until(&engine, 0, "the peer's subscriber to be read", || {
        !engine.write_filter_active(asked)
    });
    router.send(Command::FinishInitial);
    sim.rest(&engine);
    let [matched, held, unasked] =
        [FIRST, SECOND, SECOND].map(|key| filter_with(&engine, key, None));
    assert!(engine.write_filter_holds_back(held), "CONTROL");
    assert_eq!(engine.verdict_published(matched), (Some(false), true));

    router.send(Command::Close);
    drop(router);
    sim.steps_until(&engine, 0, "the link to be lost", || engine.faces_up() == 0);
    for (filter, which) in [
        (matched, "matched"),
        (asked, "matched, and asking"),
        (held, "held back while the link was up"),
        (unasked, "never asked for its verdict"),
    ] {
        assert_eq!(
            engine.put_plain_filtered(filter, b"v", &plain_params()),
            FilteredPut::Sent(Err(wz_capi_port::FanoutError::LinkLost)),
            "{which}"
        );
    }
}

/// The write filter of a publisher on `key` that counts no entity of the session's own, which asks
/// the peers for `asks`.
#[cfg(feature = "push")]
fn filter_with<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    key: &'static str,
    asks: Option<&'static str>,
) -> wz_capi_port::FilterId {
    engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            key,
            &WireKey::literal(),
            asks.map(|key| InterestAsk {
                mapping_id: 0,
                suffix: Some(key),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a row is free")
        .id
}

/// A put's default way, plain.
#[cfg(feature = "push")]
fn plain_params() -> wz_session_core::publish_options::PlainPutParams {
    wz_session_core::publish_options::PublishOptions::put()
        .plain_put_params()
        .expect("a plain put")
}

/// The key of the filter whose opening is the barrier before `writes_marked_with` counts.
const FIRST: &str = "demo/let-go/first";
/// The key of the filter whose opening ends what `writes_marked_with` counts.
const SECOND: &str = "demo/let-go/second";

/// How often the faces' tables are marked written while a session with a write filter on
/// [`FIRST`], open, and one on [`SECOND`] reads `declared` and then a subscriber on [`SECOND`].
fn writes_marked_with(declared: impl IntoIterator<Item = Command>) -> u64 {
    moved_by(declared).0
}

/// [`writes_marked_with`], and how often the filters' verdicts were judged meanwhile.
fn moved_by(declared: impl IntoIterator<Item = Command>) -> (u64, usize) {
    let (before, after) = counted_by(declared, |engine| {
        (engine.faces_written(), engine.verdict_writes())
    });
    (after.0 - before.0, after.1 - before.1)
}

/// A session of `config` with a write filter on [`FIRST`] and one on [`SECOND`], whose Interests its
/// router read.
fn filtering(sim: &Sim, config: Stated) -> (StandIn, EngineHold<SimEngine>, [FilterId; 2]) {
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(config);
    let filters = filters_of(sim, &router, &engine);
    (router, engine, filters)
}

/// A write filter of `engine`'s on [`FIRST`] and one on [`SECOND`], whose Interests `router` read.
fn filters_of<L: CoopLinks + 'static>(
    sim: &Sim,
    router: &StandIn,
    engine: &Session<L, SetClock>,
) -> [FilterId; 2] {
    let filters = [FIRST, SECOND].map(|key| {
        engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                key,
                &WireKey::literal(),
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some(key),
                    aggregate: false,
                }),
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id
    });
    sim.steps_until(engine, 0, "the router to read both Interests", || {
        router.seen(|s| s.interests) >= 2
    });
    filters
}

/// What `count` reads of the session once the filter on [`FIRST`] opened, and once it read
/// `declared` and then the subscriber on [`SECOND`] that opens the other filter.
fn counted_by<T>(
    declared: impl IntoIterator<Item = Command>,
    count: impl Fn(&SimEngine) -> T,
) -> (T, T) {
    let sim = Sim::new(SEED);
    let (router, engine, [first, second]) = filtering(&sim, sim.config());
    router.send(Command::DeclareSubscriber(1, FIRST));
    sim.steps_until(&engine, 0, "the first filter to open", || {
        !engine.write_filter_active(first)
    });
    let before = count(&engine);
    for command in declared {
        router.send(command);
    }
    router.send(Command::DeclareSubscriber(3, SECOND));
    sim.steps_until(&engine, 0, "the second filter to open", || {
        !engine.write_filter_active(second)
    });
    (before, count(&engine))
}

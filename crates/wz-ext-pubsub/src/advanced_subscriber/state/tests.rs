// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The machine against no session: each test drives [`State`] directly and reads what it
//! delivered, what it reported and what it asked for. The clock is an argument, so a test
//! chooses the instant.

use super::*;

#[cfg(feature = "advanced-recovery")]
use std::sync::Arc;
#[cfg(feature = "advanced-recovery")]
use std::sync::Mutex;
#[cfg(feature = "advanced-retention")]
use std::time::Duration;
#[cfg(feature = "advanced-recovery")]
use wz_session_core::sample::SourceInfo;

#[cfg(feature = "engine-host")]
use crate::advanced_cache::records::tests::{block_holding, bytes_of_records};

/// The host's reading of the clock, for a test that does not care when.
#[cfg(feature = "advanced-recovery")]
const NOW: u64 = 1_000;

/// The job outlet of a machine written in place with no host of its jobs: it takes none.
#[cfg(feature = "engine-host")]
fn no_jobs() -> HostOut {
    /// Takes no job.
    unsafe fn refuse(_at: *const (), _job: JobOut) -> bool {
        false
    }
    /// Told of no block's jobs: none is started.
    unsafe fn told(
        _at: *const (),
        _block: usize,
        _jobs: core::ptr::NonNull<crate::advanced_subscriber::host::SourceJob>,
    ) {
    }
    // SAFETY: neither reads anything.
    unsafe { HostOut::new(core::ptr::null(), refuse, told) }
}

/// The [`Miss`] a source of `zid`/`eid` reports for `nb` skipped samples.
#[cfg(feature = "advanced-recovery")]
fn miss_of(zid: &[u8], eid: u32, nb: u32) -> Miss {
    Miss {
        source: EntityGlobalId::new(zid, eid).expect("a 1..=16-byte test zid"),
        nb,
    }
}

/// The key of the sequenced source `zid`/`eid`.
#[cfg(feature = "advanced-recovery")]
fn src(zid: &[u8], eid: u32) -> EntityGlobalId {
    EntityGlobalId::new(zid, eid).expect("a 1..=16-byte test zid")
}

/// The key of the timestamped source `zid`.
#[cfg(feature = "advanced-history")]
fn ts_src(zid: &[u8]) -> TimestampZid {
    TimestampZid::new(zid).expect("an at most 16-byte test zid")
}

/// A registry holding ONE listener that records into `sink` — the shape
/// the state-machine tests below drive [`State`] with directly.
#[cfg(feature = "advanced-recovery")]
fn recording_miss_handlers(sink: Arc<Mutex<Vec<Miss>>>) -> MissHandlers {
    let mut handlers = MissHandlers::default();
    handlers.register(Box::new(move |miss| sink.lock().unwrap().push(miss)));
    handlers
}

/// [`State::new`] where the heap has room for it.
fn made(on_sample: Box<dyn FnMut(Delivery<'_>) + Send>, miss_handlers: MissHandlers) -> State {
    State::new(on_sample, miss_handlers).expect("the test's heap has room")
}

/// A machine configured the way a host configures one: `retransmission` says whether a forward
/// gap buffers and asks, `global_pending_queries` how many history gets are in flight at the
/// start, `max_history_depth` the ceiling of the pending buffers. The history arguments are
/// ignored by a build without history, which has neither.
#[cfg(feature = "advanced-recovery")]
fn machine(
    on_sample: Box<dyn FnMut(Sample) + Send>,
    miss_handlers: MissHandlers,
    retransmission: bool,
    global_pending_queries: usize,
    max_history_depth: usize,
) -> State {
    let state = made(owned_samples(on_sample), miss_handlers).with_retransmission(retransmission);
    #[cfg(feature = "advanced-history")]
    let state = state.with_history(global_pending_queries, max_history_depth);
    #[cfg(not(feature = "advanced-history"))]
    let _ = (global_pending_queries, max_history_depth);
    state
}

/// A machine that discards what it delivers.
#[cfg(feature = "advanced-recovery")]
fn silent(retransmission: bool) -> State {
    machine(
        Box::new(|_| {}),
        MissHandlers::default(),
        retransmission,
        0,
        usize::MAX,
    )
}

/// A sequenced source state that has delivered up to `last_delivered`.
#[cfg(feature = "advanced-recovery")]
fn source_at(last_delivered: Option<u32>) -> SourceState {
    let mut state = SourceState::new(NOW);
    if let Some(sn) = last_delivered {
        state.deliver(u64::from(sn));
    }
    state
}

/// Put `state` in the row of the sequenced source `key` of `machine`'s table; a test's way to
/// set the table up.
#[cfg(feature = "advanced-recovery")]
fn put(machine: &mut State, key: EntityGlobalId, state: SourceState) {
    machine.sources.insert(SourceKey::Sequenced(key), state);
}

/// A history told after its loss was counted by the host is taken off that count, though another came
/// short before the host reads it. Turned red by a loss noted that forgets it
/// (`State::count_unheard`).
#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
#[test]
fn a_loss_to_take_back_outlives_the_next_one_noted() {
    let mut state = silent(false);
    let key = src(&[1], 1);
    put(&mut state, key, source_at(Some(0)));
    seq_mut(&mut state, &key)
        .links
        .set(SourceState::TELLS, true);
    state.count_unheard();
    assert_eq!(state.take_unattributed_losses(), 1, "CONTROL: counted");
    state.numbers_tell(&SourceKey::Sequenced(key));
    state.asks_history();
    state.count_unheard();
    assert_eq!(state.take_unattributed_losses(), 1, "another came short");
    assert!(state.takes_back(), "the first is told");
    assert!(!state.takes_back(), "once");
}

/// Every case of the one rule of a history's debts (`Counted::owed`): what is counted as one more node owes
/// the end of its answer, by what stands counted and what came of that node. What tells takes back its own
/// count alone, so one of a node nothing tells of is for good, and is one with what stands.
#[cfg(feature = "engine-host")]
#[test]
fn a_history_is_one_count_that_its_own_debtors_values_alone_take_back() {
    use CameOf::{LetGo, Nothing as None, Numbers, Times, Told};
    use Counted::{ForGood, Nothing, TakenBack, UntilTold};
    let all = [None, Told, Numbers, Times, LetGo];
    let of = |stands: Counted| all.map(|came| stands.owed(came));
    let good = (ForGood, true);
    let until = (UntilTold, true);
    assert_eq!(of(Nothing), [good, until, until, good, (Nothing, false)]);
    let stands = (UntilTold, false);
    let kept = (ForGood, false);
    assert_eq!(of(UntilTold), [kept, stands, stands, kept, stands]);
    assert_eq!(of(ForGood), [kept; 5]);
    let told = (TakenBack, false);
    assert_eq!(of(TakenBack), [good, told, until, good, told]);
}

/// A node nothing came of is counted once for a history, whatever is counted of it before: where the
/// numbers of another's are to tell what is counted they take nothing back any more, and where they did it
/// is counted anew. The CONTROL is the count they take back with no such node. Turned red by a silent node
/// that leaves the count to those numbers, or by one taken for counted once they told
/// (`Counted::owed`).
#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
#[test]
fn a_silent_node_is_counted_once_whatever_the_numbers_of_others_tell() {
    for (before, after, counted) in [
        (false, false, 0),
        (true, false, 1),
        (false, true, 1),
        (true, true, 1),
    ] {
        let mut state = silent(false);
        let key = src(&[1], 1);
        put(&mut state, key, source_at(Some(0)));
        seq_mut(&mut state, &key)
            .links
            .set(SourceState::TELLS, true);
        state.count_unheard();
        if before {
            state.count_owed(CameOf::Nothing);
        }
        state.numbers_tell(&SourceKey::Sequenced(key));
        if after {
            state.count_owed(CameOf::Nothing);
        }
        state.count_unheard();
        assert_eq!(
            state.take_unattributed_losses(),
            counted,
            "silent before they told {before}, after {after}"
        );
    }
}

/// The numbers of one source of a node that owes every publisher's history take back no count of it where
/// another source of that node has none to tell by. The CONTROL is such a source of another node, which owes
/// nothing. Turned red by a count of the one source alone (`State::count_unheard_by`).
#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
#[test]
fn a_node_owes_a_history_for_each_source_of_it() {
    for (beside, counted) in [(&[1u8], 1), (&[2], 0)] {
        let mut state = silent(false);
        let key = src(&[1], 1);
        put(&mut state, key, source_at(Some(0)));
        seq_mut(&mut state, &key)
            .links
            .set(SourceState::TELLS, true);
        let timed = SourceKey::Timestamped(ts_src(beside));
        state.sources.insert(timed, source_at(Some(1)));
        let mut slot = 0;
        let tag = core::iter::from_fn(|| {
            let (tag, source, _) = state.sources.next_held(&mut slot)?;
            Some((tag, source.eid()))
        })
        .find_map(|(tag, eid)| eid.map(|_| tag));
        state.count_unheard_by(tag.expect("its row"));
        state.numbers_tell(&SourceKey::Sequenced(key));
        assert_eq!(state.take_unattributed_losses(), counted, "{beside:?}");
    }
}

/// A history whose end is not heard is no loss where the numbers told already that none is missing: those of
/// a live sample that came since it was asked for first, however often it was asked for since, its source
/// known from its first sample on. The CONTROLS are a live sample before it was asked for, and a source
/// whose first was live, which are counted until the next number. Turned red by a count that waits for a
/// number heard already (`State::count_owed`), or by one of another history taken for this one's.
#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
#[test]
fn a_history_the_live_numbers_told_whole_is_no_loss() {
    // What comes before the count: an ask for the history, one again as it fell silent, a live sample.
    let asks: fn(&mut State, &mut u32) = |state, _| {
        state.note_asking(None, 11_000, 0, (NOW, 0));
    };
    let again: fn(&mut State, &mut u32) = |state, _| {
        state.every.attempt.again();
        state.note_asking(None, 11_000, 0, (NOW, 0));
    };
    let hears: fn(&mut State, &mut u32) = |state, sn| {
        live(state, &put_at(*sn, 1_000 + u64::from(*sn), 0));
        *sn += 1;
    };
    for (told, first, steps, counted) in [
        ("since it was asked", 0, &[asks, hears][..], 0),
        ("and asked again after", 0, &[asks, hears, again][..], 0),
        ("before it was asked", 0, &[hears, asks][..], 1),
        ("of the one before", 0, &[asks, hears, asks][..], 1),
        ("from a live first on", 5, &[asks, hears, hears][..], 1),
    ] {
        let mut state = silent(false);
        let mut sn = first;
        for step in steps {
            step(&mut state, &mut sn);
        }
        state.count_unheard();
        assert_eq!(state.take_unattributed_losses(), counted, "{told}");
        if first == 0 {
            hears(&mut state, &mut sn);
            let stands = counted - u64::from(state.takes_back());
            assert_eq!(stands, 0, "{told}: the next number tells");
        }
    }
}

/// Whether `machine` has a row for the sequenced source `key`.
#[cfg(feature = "advanced-recovery")]
fn has(machine: &State, key: &EntityGlobalId) -> bool {
    machine.sources.contains_key(&SourceKey::Sequenced(*key))
}

/// The state of the sequenced source `key`, which has a row.
#[cfg(any(feature = "advanced-retention", feature = "advanced-history"))]
fn seq<'a>(machine: &'a State, key: &EntityGlobalId) -> &'a SourceState {
    &machine.sources[&SourceKey::Sequenced(*key)]
}

/// The state of the sequenced source `key`, which has a row, to change.
#[cfg(feature = "advanced-recovery")]
fn seq_mut<'a>(machine: &'a mut State, key: &EntityGlobalId) -> &'a mut SourceState {
    match machine.sources.get_mut(&SourceKey::Sequenced(*key)) {
        Some((_, state)) => state,
        None => panic!("a sequenced source with a row"),
    }
}

/// The state of the timestamped source `key`, which has a row.
#[cfg(feature = "advanced-history")]
fn ts<'a>(machine: &'a State, key: &TimestampZid) -> &'a SourceState {
    &machine.sources[&SourceKey::Timestamped(key.clone())]
}

/// A put on `demo/data` carrying `SourceInfo(zid 0x02, eid 7, sn)` and one payload byte.
#[cfg(feature = "advanced-recovery")]
fn sequenced(sn: u32, v: u8) -> Sample {
    let mut s = Sample::new_put("demo/data", vec![v]);
    s.source_info = Some(SourceInfo::new(&[0x02], 7, sn));
    s
}

/// A put on `demo/data` carrying a timestamp (the id `0x02`) and no source info: the
/// timestamped shape.
#[cfg(feature = "advanced-history")]
fn timestamped(time: u64, v: u8) -> Sample {
    let mut s = Sample::new_put("demo/data", vec![v]);
    s.timestamp = Some(wz_session_core::sample::TimestampHint::new(time, &[0x02u8]).unwrap());
    s
}

/// R311y82 state-machine unit test (recovery core, no session): a live
/// forward gap BUFFERS instead of delivering + asks for a recovery GET;
/// when the recovered sample fills the hole, the buffer drains in order
/// with no miss. Drives [`State`] directly so the buffer / drain logic is
/// exercised without the query plane (the host's composed loopback test
/// covers the genuine GET).
#[cfg(feature = "advanced-recovery")]
#[test]
fn recovery_buffers_forward_gap_and_drains_when_filled() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let misses = Arc::new(Mutex::new(Vec::<Miss>::new()));
    let d = Arc::clone(&delivered);
    let m = Arc::clone(&misses);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        recording_miss_handlers(m),
        true,
        0,
        usize::MAX,
    );
    let key = (vec![0x02u8], 7u32);

    // Live 0,1 in order — no recovery request.
    assert!(state.ingest(sequenced(0, 0xA0), true, NOW).is_none());
    assert!(state.ingest(sequenced(1, 0xA1), true, NOW).is_none());
    // Live gap at 2: sn 3 arrives. retransmission -> buffer + request GET.
    let req = state
        .ingest(sequenced(3, 0xA3), true, NOW)
        .expect("a forward gap with retransmission requests recovery");
    assert_eq!(
        req.source,
        src(&key.0, key.1),
        "GET targets the gapped source"
    );
    assert_eq!(req.from_sn, Some(2), "GET starts at last_delivered+1 = 2");
    assert_eq!(
        *delivered.lock().unwrap(),
        vec![0xA0, 0xA1],
        "sn 3 buffered, not delivered while the hole is open"
    );

    // The recovery GET returns sn 2 — drains 2 then the buffered 3.
    let _ = state.ingest(sequenced(2, 0xA2), false, NOW);
    state.finish_recovery(req.tag);
    assert_eq!(
        *delivered.lock().unwrap(),
        vec![0xA0, 0xA1, 0xA2, 0xA3],
        "the recovered sn 2 fills the hole; the buffered sn 3 drains in order"
    );
    assert!(
        misses.lock().unwrap().is_empty(),
        "the recovery filled the hole -> no Miss"
    );
}

/// A registry lent one listener at declaration makes no map of listeners: a miss is the one call
/// to the lent listener, and the map is made by the first registration, whose listener hears a
/// miss after the lent one. Turned red by a map made with the registry (`MissHandlers::lent`),
/// which a host whose listeners are its own would then link, or by the lent listener fired after
/// the registered ones.
#[test]
fn a_lent_listener_alone_makes_no_map_and_is_heard_first() {
    type Log = std::sync::Mutex<Vec<(u8, u32)>>;
    unsafe fn heard(context: *mut c_void, miss: Miss) {
        // SAFETY: the context is the test's log, which outlives the registry.
        let log = unsafe { &*context.cast::<Log>() };
        log.lock().unwrap().push((0, miss.nb()));
    }
    let log = std::sync::Arc::new(Log::new(Vec::new()));
    let context = std::sync::Arc::as_ptr(&log).cast_mut().cast::<c_void>();
    // SAFETY: `heard` reads the log, which outlives the registry, from any thread, and nothing is
    // let go of.
    let mut handlers = unsafe { MissHandlers::lent(heard, context, None) };
    assert!(!handlers.holds_a_map());
    let source = EntityGlobalId::new(&[0x02], 7).expect("a one-byte zid");
    handlers.fire(Miss::for_test(source, 2));
    assert_eq!(*log.lock().unwrap(), [(0, 2)]);

    let registered = std::sync::Arc::clone(&log);
    let id = handlers.register(Box::new(move |miss: Miss| {
        registered.lock().unwrap().push((1, miss.nb()));
    }));
    assert!(handlers.holds_a_map());
    handlers.fire(Miss::for_test(source, 3));
    assert_eq!(*log.lock().unwrap(), [(0, 2), (0, 3), (1, 3)]);

    handlers.unregister(id);
    handlers.unregister(0);
    handlers.fire(Miss::for_test(source, 4));
    assert_eq!(
        log.lock().unwrap().len(),
        3,
        "both listeners were retracted"
    );
}

/// A state written in its zeroed place is the one the builder makes: a live sample is held back
/// while the history get it was told of is out, a forward gap asks for its range, and both go on in
/// order once their gets end. Turned red by a field written at another value than the builder's, or
/// left as zero where the builder's is not.
#[cfg(feature = "engine-host")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_state_written_in_its_place_is_the_one_the_builder_makes() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let d = Arc::clone(&delivered);
    // Declared before the state's place, so they stand until the state is dropped.
    let mut span = zero_span();
    let mut share = Box::new(None);
    // SAFETY: the span is the test's, zero, reached by nothing but the share, and both stand while
    // the state does.
    let held = unsafe { held_over(span_in(&mut span), &mut share) };
    let mut place = Box::<State>::new_zeroed();
    // SAFETY: the hold-back is the test's, reached by nothing but the state, and stands while it
    // does.
    let state = unsafe {
        State::write_in(
            &mut place,
            HoldIn {
                held,
                overflow: Overflow::EvictOldest,
            },
            no_jobs(),
            true,
            1,
            usize::MAX,
            false,
            crate::advanced_contract::AdvancedContract::Zenoh,
        )
    };
    // A state written in its place hands nothing on itself until a callback is set.
    state.on_sample = OnSample::boxed_mut(owned_samples(Box::new(move |s: Sample| {
        d.lock().unwrap().push(s.payload[0])
    })));
    // A reply of the history get, which asks nothing of its source.
    assert!(state.ingest(sequenced(0, 0xA0), false, NOW).is_none());
    assert!(
        delivered.lock().unwrap().is_empty(),
        "held while the history get is out"
    );
    state.finish_history();
    assert_eq!(*delivered.lock().unwrap(), [0xA0]);
    let request = state
        .ingest(sequenced(2, 0xA2), true, NOW)
        .expect("a forward gap asks for its range");
    assert_eq!(request.from_sn, Some(1));
    let _ = state.ingest(sequenced(1, 0xA1), false, NOW);
    state.finish_recovery(request.tag);
    assert_eq!(*delivered.lock().unwrap(), [0xA0, 0xA1, 0xA2]);
    // SAFETY: the state was written in the place above, and is dropped once, here.
    unsafe { place.assume_init_drop() };
}

/// R311y82 state-machine unit test: a hole the recovery GET does NOT fill
/// surfaces a [`Miss`] at flush, and the buffered sample past it is still
/// delivered (zenoh `flush_sequenced_source` miss arm).
#[cfg(feature = "advanced-recovery")]
#[test]
fn recovery_flush_reports_miss_for_unfilled_hole() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let misses = Arc::new(Mutex::new(Vec::<Miss>::new()));
    let d = Arc::clone(&delivered);
    let m = Arc::clone(&misses);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        recording_miss_handlers(m),
        true,
        0,
        usize::MAX,
    );
    let _ = state.ingest(sequenced(0, 0xB0), true, NOW);
    // Gap at 1: sn 2 buffered, GET requested for _sn=1..
    let req = state
        .ingest(sequenced(2, 0xB2), true, NOW)
        .expect("gap requests recovery");
    assert_eq!(req.from_sn, Some(1));
    // The GET finalises with NOTHING for sn 1 (the cache never had it).
    state.finish_recovery(req.tag);
    assert_eq!(
        *delivered.lock().unwrap(),
        vec![0xB0, 0xB2],
        "the unfillable hole is skipped; the buffered sn 2 still delivers"
    );
    assert_eq!(
        misses.lock().unwrap().clone(),
        vec![miss_of(&[0x02], 7, 1)],
        "the unfilled hole surfaces one Miss(nb=1) at flush"
    );
}

/// A span of the build's for a hold-back, zero.
#[cfg(feature = "advanced-recovery")]
fn zero_span() -> Block<PendingSpan> {
    // SAFETY: zeroes are a span.
    unsafe { Block::try_zeroed() }.expect("the test's heap has room")
}

/// Where the span `kept` holds lies.
#[cfg(feature = "advanced-recovery")]
fn span_in(kept: &mut Block<PendingSpan>) -> core::ptr::NonNull<[u8]> {
    PendingSpan::at(core::ptr::NonNull::from(&mut **kept))
}

/// A machine whose hold-back the heap has no room for is none, and lets go of the callback it was
/// handed. Turned red by a machine that ends the program there, or that is made with nothing to
/// hold samples back in.
#[cfg(feature = "engine-host")]
#[test]
fn a_machine_the_heap_has_no_room_for_is_none() {
    let held = Arc::new(());
    let in_callback = Arc::clone(&held);
    let on_sample = owned_samples(move |_| assert!(Arc::strong_count(&in_callback) > 0));
    let own = core::alloc::Layout::new::<OwnHold>();
    let refused =
        crate::test_alloc::refusing(own, || State::new(on_sample, MissHandlers::default()));
    assert!(refused.is_none());
    assert_eq!(Arc::strong_count(&held), 1, "the callback was let go of");
}

/// The periodic requests `state` hands, in the order it hands them.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
fn periodic(state: &mut State) -> Vec<RecoveryRequest> {
    let mut from = 0;
    core::iter::from_fn(|| state.periodic_next(Job::Periodic, &mut from)).collect()
}

/// R311y83 periodic-trigger unit (no session): `periodic_next` re-asks
/// every retransmission source `_sn=last+1..` once, marking each with a GET
/// in flight so a second tick is a no-op until the GET finalises.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn periodic_requests_reask_each_source_once() {
    let mut state = silent(true);
    put(&mut state, src(&[0x01], 1), source_at(Some(4)));
    put(&mut state, src(&[0x02], 2), source_at(Some(0)));

    let mut reqs = periodic(&mut state);
    reqs.sort_by_key(|r| r.source.eid());
    assert_eq!(reqs.len(), 2);
    assert_eq!(
        (reqs[0].source, reqs[0].from_sn),
        (src(&[0x01], 1), Some(5)),
        "source A re-asks from last_delivered(4)+1"
    );
    assert_eq!(
        (reqs[1].source, reqs[1].from_sn),
        (src(&[0x02], 2), Some(1)),
        "source B re-asks from last_delivered(0)+1"
    );
    assert!(
        periodic(&mut state).is_empty(),
        "a GET is now in flight per source -> no re-ask until it finalises"
    );

    // Retransmission OFF: a period given apart from the recovery asks all the same, as
    // zenoh-pico's does.
    let mut plain = silent(false);
    put(&mut plain, src(&[0x01], 1), source_at(Some(0)));
    assert_eq!(
        periodic(&mut plain)
            .iter()
            .map(|r| (r.source, r.from_sn))
            .collect::<Vec<_>>(),
        vec![(src(&[0x01], 1), Some(1))],
        "a subscriber that does not recover is asked each period too"
    );
}

/// A get the host could not send leaves its source unmarked, so the next period asks it again, as
/// zenoh-pico takes back the mark of a periodic get that failed. Turned red by a refused get whose
/// end leaves the mark: the source is then never asked again.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn a_periodic_get_that_does_not_go_out_is_asked_again_the_next_period() {
    let mut state = silent(true);
    put(&mut state, src(&[0x01], 1), source_at(Some(4)));
    let refused = periodic(&mut state);
    assert_eq!(refused.len(), 1, "the source was asked");
    // The end a host makes of a get it could not send.
    state.finish_recovery(refused[0].tag);
    let again = periodic(&mut state);
    assert_eq!(
        again
            .iter()
            .map(|r| (r.source, r.from_sn))
            .collect::<Vec<_>>(),
        vec![(src(&[0x01], 1), Some(5))],
        "refused, it is asked again from the same number"
    );
    assert!(
        periodic(&mut state).is_empty(),
        "taken, its get is in flight"
    );
}

/// A period asks every source of a full table, in the order met, whichever block its row lies in.
/// Turned red by a walk of the rows that stops before the last: its source would go unasked.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn a_period_asks_every_source_of_a_full_table() {
    let mut state = silent(true);
    let rows = caps::MAX_ADVANCED_SOURCES;
    for eid in 0..rows {
        let eid = u32::try_from(eid).expect("a row's index is a u32");
        let [.., high, low] = eid.to_be_bytes();
        put(&mut state, src(&[0x01, high, low], eid), source_at(Some(0)));
    }
    let list = periodic(&mut state);
    assert_eq!(
        list.iter().map(|r| r.source.eid()).collect::<Vec<_>>(),
        (0..rows)
            .map(|eid| u32::try_from(eid).expect("a row's index is a u32"))
            .collect::<Vec<_>>()
    );
    assert!(
        periodic(&mut state).is_empty(),
        "every source asked has its get in flight"
    );
}

/// A machine asks for its sources in the order it met them: a source takes the first free row of
/// its table, and the re-ask walks the rows in order, so a run is reproducible and needs no
/// entropy.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn periodic_requests_come_in_the_order_the_sources_were_met() {
    let mut state = silent(true);
    let met = caps::MAX_ADVANCED_SOURCES.min(32);
    for eid in 0..met {
        let eid = u8::try_from(eid).expect("at most 32 sources");
        let key = src(&[0x01, eid], u32::from(eid));
        put(&mut state, key, source_at(Some(0)));
    }
    let asked: Vec<u32> = periodic(&mut state)
        .into_iter()
        .map(|r| r.source.eid())
        .collect();
    let expected: Vec<u32> = (0..met)
        .map(|eid| u32::try_from(eid).expect("at most 32 sources"))
        .collect();
    assert_eq!(asked, expected, "one re-ask per source, in the order met");
}

/// R311y84 heartbeat-trigger unit (no session): a beacon ahead of
/// `last_delivered` requests a BOUNDED `_sn=last+1..hb` GET once; a beacon
/// at-or-behind `last_delivered`, or one while a GET is in flight, is a
/// no-op; retransmission-off is inert.
#[cfg(feature = "advanced-recovery")]
#[test]
fn handle_heartbeat_requests_bounded_get_when_ahead() {
    let mut state = silent(true);
    let key = (vec![0x09u8], 4u32);
    put(&mut state, src(&key.0, key.1), source_at(Some(1)));

    // Beacon last sn = 4 > last_delivered 1 -> bounded _sn=2..4.
    let req = state
        .handle_heartbeat(&key.0, key.1, 4, NOW)
        .expect("a beacon ahead of last_delivered requests recovery");
    assert_eq!((req.from_sn, req.to_sn), (Some(2), Some(4)));
    // A GET is now in flight -> a second beacon is a no-op.
    assert!(state.handle_heartbeat(&key.0, key.1, 5, NOW).is_none());
    // A caught-up beacon (<= last_delivered) on a fresh source is a no-op.
    seq_mut(&mut state, &src(&key.0, key.1)).asking.out = 0;
    assert!(state.handle_heartbeat(&key.0, key.1, 1, NOW).is_none());

    let mut plain = silent(false);
    assert!(
        plain.handle_heartbeat(&[0x01], 1, 9, NOW).is_none(),
        "no retransmission -> heartbeat is inert"
    );
}

/// R2621 — the retention sweep reclaims a quiet source, SPARES a live one,
/// and leaves a recently-heard one alone.
///
/// wz reclaimed neither source map: they grew one entry per distinct source
/// ever seen, for the life of the subscriber, where upstream bounds them by
/// a retention period (`zenoh-ext/src/advanced_subscriber.rs`
/// @ `async fn gc_task(statesref: Weak<Mutex<State>>, retention_period: Duration) {`).
///
/// THE MIDDLE ARM IS WHY THE FLAG COULD NOT SHIP SEPARATELY: a sweep without
/// `alive` reclaims a publisher that is still there, destroying its
/// `last_delivered`, and the next sample from it reads as a gap. The third
/// arm is the anti-vacuity control — without it "reclaims a quiet source" is
/// equally consistent with a sweep that empties the map unconditionally.
#[cfg(feature = "advanced-retention")]
#[test]
fn the_retention_sweep_reclaims_only_quiet_sources_that_no_token_calls_live() {
    let mut state = silent(true);

    let retention = Duration::from_secs(60);
    let now: u64 = 1_000_000;
    let long_ago = now - 600_000;
    let quiet = src(&[0xAA], 1);
    let live = src(&[0xBB], 1);
    let recent = src(&[0xCC], 1);

    put(&mut state, quiet, SourceState::new(now));
    seq_mut(&mut state, &quiet).retention = Retention {
        latest_access_ms: long_ago,
        alive: false,
    };
    put(&mut state, live, SourceState::new(now));
    seq_mut(&mut state, &live).retention = Retention {
        latest_access_ms: long_ago,
        alive: true,
    };
    // Recently heard from: a state is stamped with the reading it was created at.
    put(&mut state, recent, SourceState::new(now));

    let reclaimed = state.reclaim_expired_sources(now, retention);

    assert_eq!(
        reclaimed, 1,
        "exactly the quiet, token-less source is dropped"
    );
    assert!(
        !has(&state, &quiet),
        "a source nothing has heard from and no token calls live is reclaimed"
    );
    assert!(
        has(&state, &live),
        "a LIVE publisher must survive being quiet, or its last_delivered is \
         lost and its next sample reads as a gap"
    );
    assert!(
        has(&state, &recent),
        "a recently-heard source is not swept at all"
    );
    assert!(
        seq(&state, &live).retention.latest_access_ms >= now,
        "sparing a live source also REFRESHES its access, so it is not \
         re-examined every tick for the rest of the session"
    );
}

/// A recovery get's end closes its source by the row's tag; with the sweep, a get whose source was
/// let go of while it was in flight closes nothing, not even the source that took the row next.
/// Turned red by a finish that reaches the row by its slot alone (`Sources::tagged_mut` without
/// the generation): the old get would close the new source's get.
#[cfg(feature = "advanced-retention")]
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn a_get_whose_source_was_swept_closes_no_other_source() {
    let mut state = silent(true);
    let now: u64 = 1_000_000;
    let gone = src(&[0xAA], 1);
    put(&mut state, gone, SourceState::new(now));
    let old = periodic(&mut state).pop().expect("the source is asked for");
    assert_eq!(old.source, gone);
    // Nobody heard from it since and no token calls it live: the sweep lets it go, get and all.
    assert_eq!(
        state.reclaim_expired_sources(now + 120_000, Duration::from_secs(60)),
        1
    );

    let next = src(&[0xBB], 1);
    put(&mut state, next, SourceState::new(now));
    let asked = periodic(&mut state)
        .pop()
        .expect("the new source is asked for");
    assert_eq!(
        asked.tag.slot(),
        old.tag.slot(),
        "the new source took the row"
    );
    state.finish_recovery(old.tag);
    assert_eq!(
        seq(&state, &next).asking.out,
        1,
        "the old get closed nothing"
    );
    state.finish_recovery(asked.tag);
    assert_eq!(seq(&state, &next).asking.out, 0, "its own get closes it");
}

/// R2617 — a beacon from a publisher this subscriber has NEVER SEEN is
/// skipped while a GLOBAL pull is in flight, and only then.
///
/// Upstream takes that arm only for a source it just inserted
/// (`zenoh-ext/src/advanced_subscriber.rs` @ `if states.global_pending_queries > 0 {`),
/// because the startup history GET is already fetching that publisher in
/// full; a per-source `_sn=last+1..hb` GET on top of it asks for the same
/// samples twice.
///
/// THREE ARMS, and the last two are the control. "New source + global pull
/// -> skipped" alone is equally consistent with a guard that skips every
/// heartbeat while a pull runs, or with one that skips every new source —
/// both of which would be worse defects than the gap being closed. So a
/// KNOWN source under the same in-flight pull must still recover, and a new
/// source with NO pull in flight must still recover.
#[cfg(feature = "advanced-history")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_beacon_from_a_new_source_is_skipped_only_while_a_global_pull_is_running() {
    let new_state = |global: usize| {
        machine(
            Box::new(|_| {}),
            MissHandlers::default(),
            true,
            global,
            usize::MAX,
        )
    };

    // THE SUBJECT: never-seen source, global pull running -> skipped.
    let mut pulling = new_state(1);
    assert!(
        pulling.handle_heartbeat(&[0x0A], 7, 5, NOW).is_none(),
        "a beacon from a publisher the global query is already pulling must \
         not raise a second, redundant per-source GET"
    );
    // ...and the source is REMEMBERED anyway, or the next beacon would look
    // new all over again and the skip would repeat forever.
    assert!(
        has(&pulling, &src(&[0x0A], 7)),
        "the skipped source must still be recorded, as upstream records it \
         before deciding"
    );

    // CONTROL A: same in-flight pull, but a source already KNOWN -> recovers.
    let mut known = new_state(1);
    put(&mut known, src(&[0x0B], 7), source_at(Some(1)));
    let req = known
        .handle_heartbeat(&[0x0B], 7, 5, NOW)
        .expect("the guard is about NEW sources only; a known one still recovers");
    assert_eq!((req.from_sn, req.to_sn), (Some(2), Some(5)));

    // CONTROL B: never-seen source, NO global pull -> recovers.
    let mut idle = new_state(0);
    let req = idle
        .handle_heartbeat(&[0x0C], 7, 5, NOW)
        .expect("with no global pull in flight a new source must recover normally");
    // Nothing of it delivered yet: asked from no first number.
    assert_eq!((req.from_sn, req.to_sn), (None, Some(5)));
}

/// The machine of [`machine`] under `contract`, recovering, with `global` history gets out.
#[cfg(feature = "advanced-recovery")]
fn beacon_machine(contract: crate::advanced_contract::AdvancedContract, global: usize) -> State {
    machine(
        Box::new(|_| {}),
        MissHandlers::default(),
        true,
        global,
        usize::MAX,
    )
    .with_contract(contract)
}

/// Under zenoh a beacon from a source not met while the history get is out asks nothing but
/// makes the source's row, so the source's next beacon, the history get still out, is a met
/// source's and asks.
#[cfg(feature = "advanced-history")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_beacon_under_the_history_keeps_the_row_of_a_source_not_met_under_zenoh() {
    let mut state = beacon_machine(crate::advanced_contract::AdvancedContract::Zenoh, 1);
    assert!(state.handle_heartbeat(&[0x0D], 3, 5, NOW).is_none());
    assert!(
        has(&state, &src(&[0x0D], 3)),
        "the row is made before the skip"
    );
    let req = state
        .handle_heartbeat(&[0x0D], 3, 6, NOW)
        .expect("a met source's beacon asks, the history get out or not");
    assert_eq!((req.from_sn, req.to_sn), (None, Some(6)));
}

/// Under zenoh-pico a beacon from a source not met while the history get is out makes no row,
/// so every beacon until the history get ends is skipped alike; after its end the source is met
/// by its beacon and asked.
#[cfg(feature = "advanced-history")]
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[test]
fn a_beacon_under_the_history_makes_no_row_under_zenoh_pico() {
    let mut state = beacon_machine(crate::advanced_contract::AdvancedContract::ZenohPico, 1);
    assert!(state.handle_heartbeat(&[0x0E], 3, 5, NOW).is_none());
    assert!(
        !has(&state, &src(&[0x0E], 3)),
        "no row while the history get is out"
    );
    assert!(state.handle_heartbeat(&[0x0E], 3, 6, NOW).is_none());
    assert!(!has(&state, &src(&[0x0E], 3)));
    state.finish_history();
    let req = state
        .handle_heartbeat(&[0x0E], 3, 7, NOW)
        .expect("with the history in, the beacon meets the source and asks");
    assert_eq!((req.from_sn, req.to_sn), (None, Some(7)));
}

/// Under zenoh a source nothing of which was delivered asks once per get: a beacon with its get
/// out asks nothing. Something delivered, the rule is the same in both contracts.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_beacon_of_a_source_with_nothing_delivered_waits_for_its_get_under_zenoh() {
    let mut state = beacon_machine(crate::advanced_contract::AdvancedContract::Zenoh, 0);
    let req = state
        .handle_heartbeat(&[0x0F], 3, 5, NOW)
        .expect("nothing out, the beacon asks from no number");
    assert_eq!((req.from_sn, req.to_sn), (None, Some(5)));
    assert!(state.handle_heartbeat(&[0x0F], 3, 6, NOW).is_none());
    assert_eq!(seq_mut(&mut state, &src(&[0x0F], 3)).asking.out, 1);
}

/// A source nothing of which was delivered is asked for by a beacon only with nothing out that
/// brings it: under zenoh-pico neither while a history get is out, whether the source was met by a
/// sample held for it or not, nor while a get of its own is, and once by the first beacon after. Its
/// sample is handed on as the history and the get it asked itself end. Turned red by a beacon that
/// asks under a get that is out: the sample then waits for that one's end too.
#[cfg(feature = "advanced-history")]
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[test]
fn a_beacon_asks_nothing_more_of_a_source_whose_history_is_out_under_zenoh_pico() {
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |sample: Sample| sink.lock().unwrap().push(sample.payload[0])),
        MissHandlers::default(),
        true,
        1,
        usize::MAX,
    )
    .with_contract(crate::advanced_contract::AdvancedContract::ZenohPico);
    let own = state
        .ingest(sequenced(5, 0xA5), true, NOW)
        .expect("the first sample asks its source");
    assert!(has(&state, &src(&[0x02], 7)), "CONTROL: met by its sample");
    for hb in [5, 6, 7] {
        assert!(state.handle_heartbeat(&[0x02], 7, hb, NOW).is_none());
    }
    assert!(
        delivered.lock().unwrap().is_empty(),
        "CONTROL: held for the history"
    );
    state.finish_recovery(own.tag);
    assert!(
        state.handle_heartbeat(&[0x02], 7, 8, NOW).is_none(),
        "its own get over, the history still brings it"
    );
    state.finish_history();
    assert_eq!(*delivered.lock().unwrap(), [0xA5]);

    let asked = state
        .handle_heartbeat(&[0x10], 3, 5, NOW)
        .expect("nothing out, the beacon asks from no number");
    assert_eq!((asked.from_sn, asked.to_sn), (None, Some(5)));
    assert!(state.handle_heartbeat(&[0x10], 3, 6, NOW).is_none());
    state.finish_recovery(asked.tag);
    assert!(
        state.handle_heartbeat(&[0x10], 3, 7, NOW).is_some(),
        "its get over with nothing brought, the next beacon asks"
    );
}

/// A step that stops at a source's first live sample decides nothing of it but its source's job,
/// asked for once: admitted again it goes on as any first sample does, or is held where a get of
/// the source was asked meanwhile. A sample after it stops no more, and neither does one while a
/// history is out. Turned red by a stop that starts no job, or by one that stands after the first.
#[cfg(feature = "engine-host")]
#[test]
fn a_step_that_stops_at_a_first_sample_leaves_it_whole() {
    let first = sequenced(4, 0xA4);
    for asked in [false, true] {
        let jobs = Arc::new(Mutex::new(Vec::<JobOut>::new()));
        let seen = Arc::clone(&jobs);
        let mut state = silent(true).with_source_jobs(Box::new(move |job| {
            seen.lock().unwrap().push(job);
            true
        }));
        state.stop_at_first(0);
        let record = first.record();
        let run = state.admit(Delivery(&record), Came::Live, NOW);
        assert!(run.stopped_at_first());
        assert!(!state.lent_goes(&run).1);
        assert_eq!(jobs.lock().unwrap().len(), 1);
        if asked {
            let source = SourceKey::Sequenced(src(&[0x02], 7));
            assert!(state.late_source(&source, NOW).is_some());
        }
        let run = state.admit_first(Delivery(&record), NOW);
        assert!(!run.stopped_at_first());
        assert_eq!(state.lent_goes(&run).1, !asked);
        assert_eq!(jobs.lock().unwrap().len(), 1, "one job");
        let next = sequenced(5, 0xA5);
        let next = next.record();
        assert!(!state
            .admit(Delivery(&next), Came::Live, NOW)
            .stopped_at_first());
    }
    let mut state = machine(
        Box::new(|_| {}),
        MissHandlers::default(),
        true,
        1,
        usize::MAX,
    );
    state.stop_at_first(0);
    let record = first.record();
    let run = state.admit(Delivery(&record), Came::Live, NOW);
    assert!(!run.stopped_at_first(), "held for the history");
}

/// A machine walked with no engine's column hands each job's start and stop to its host's
/// callback, the one outlet a walk stages them through: under zenoh's contract a source a live
/// sample first meets has its job asked for while the history get is out, and again at the
/// history get's end; a period of a job whose row holds no source stops it; a start the host
/// does not take leaves the source with no job. Turned red by a job signal that reaches the
/// callback by a path of its own, or none outside a walk.
#[cfg(feature = "advanced-history")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_machine_without_an_engine_hands_its_job_starts_and_stops_to_its_callback() {
    let jobs = Arc::new(Mutex::new(Vec::<JobOut>::new()));
    let taking = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (seen, takes) = (Arc::clone(&jobs), Arc::clone(&taking));
    let mut state = machine(
        Box::new(|_| {}),
        MissHandlers::default(),
        true,
        1,
        usize::MAX,
    )
    .with_source_jobs(Box::new(move |job| {
        seen.lock().unwrap().push(job);
        takes.load(std::sync::atomic::Ordering::SeqCst)
    }));
    assert!(state.ingest(sequenced(0, 0xA0), true, NOW).is_some());
    let started = jobs.lock().unwrap().clone();
    let [JobOut::Start(word)] = started[..] else {
        panic!("one start for the source met, under the history: {started:?}");
    };
    assert!(seq_mut(&mut state, &src(&[0x02], 7))
        .marks
        .has(SourceState::JOB));

    state.finish_history();
    assert_eq!(
        jobs.lock().unwrap()[1..],
        [JobOut::Start(word)],
        "again at its end"
    );

    let empty = SourceTag::of_word(word).slot() + 1;
    let asked = state.periodic_next(Job::Source(empty as u64), &mut 0);
    assert!(asked.is_none());
    assert_eq!(jobs.lock().unwrap()[2..], [JobOut::Stop(empty as u64)]);

    taking.store(false, std::sync::atomic::Ordering::SeqCst);
    let mut other = sequenced(0, 0xB0);
    other.source_info = Some(SourceInfo::new(&[0x03], 7, 0));
    let _ = state.ingest(other, true, NOW);
    assert!(matches!(jobs.lock().unwrap()[3..], [JobOut::Start(_)]));
    assert!(
        !seq_mut(&mut state, &src(&[0x03], 7))
            .marks
            .has(SourceState::JOB),
        "a start the host did not take is no job"
    );
}

/// R311y86 history-gating unit (no session): while `history_pending`, a
/// sample BUFFERS instead of delivering; `finish_history` flushes the
/// buffer oldest-first so the (older) history delivers in order.
#[cfg(feature = "advanced-history")]
#[test]
fn history_pending_buffers_then_flushes_in_order() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        MissHandlers::default(),
        true,
        1,
        usize::MAX,
    );

    // History in flight -> the recovered history buffers, nothing delivers.
    let _ = state.ingest(sequenced(0, 0xA0), false, NOW);
    let _ = state.ingest(sequenced(1, 0xA1), false, NOW);
    assert!(
        delivered.lock().unwrap().is_empty(),
        "samples buffer while the history GET is in flight"
    );
    // History completes -> flush oldest-first.
    state.finish_history();
    assert_eq!(
        *delivered.lock().unwrap(),
        vec![0xA0, 0xA1],
        "the buffered history flushes in order on completion"
    );
}

/// R2555 — the TIMESTAMPED twin of the test above, and this atom's last
/// residual made witnessable.
///
/// It asserts the property that matters and that ordering alone cannot
/// give: a sample arriving LIVE while the startup history GET is in flight
/// must not overtake the OLDER samples that GET is about to return. Feed
/// the newer instant first, then the older two, and the delivered order is
/// the CLOCK's, not the arrival order — which is only possible if the live
/// one was held.
///
/// ⚠ The discriminator is the delivered VECTOR, never the buffer's length:
/// a buffer that held the sample and then dropped it would satisfy "nothing
/// delivered early" exactly as well, and lose it. The R2503 sequenced pair
/// above records the same rule for the same reason.
///
/// ⚠⚠ WITHOUT THE BUFFER this test does not merely fail, it fails in the
/// specific way the residual described: the live sample delivers first and
/// the two older ones are then DROPPED by the strictly-newer test, so the
/// subscriber loses history it successfully recovered. That is the measured
/// red the control probe produces.
#[cfg(feature = "advanced-history")]
#[test]
fn a_live_timestamped_sample_waits_for_the_history_it_would_overtake() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        MissHandlers::default(),
        true,
        1,
        usize::MAX,
    );
    // No source_info: the timestamped shape. One timestamp-id throughout,
    // so the state is the same one and the order is the clock's.

    // The LIVE sample arrives first and is the NEWEST.
    let _ = state.ingest(timestamped(300, 0xC3), true, NOW);
    assert!(
        delivered.lock().unwrap().is_empty(),
        "a timestamped sample waits while the history GET is in flight"
    );
    // The history GET then returns two OLDER samples, out of order.
    let _ = state.ingest(timestamped(200, 0xC2), false, NOW);
    let _ = state.ingest(timestamped(100, 0xC1), false, NOW);
    assert!(
        delivered.lock().unwrap().is_empty(),
        "recovered timestamped samples buffer too, so the drain can order them"
    );

    state.finish_history();
    assert_eq!(
        *delivered.lock().unwrap(),
        vec![0xC1, 0xC2, 0xC3],
        "the buffer drains by CLOCK order, not arrival order: the live \
         sample that arrived first is delivered last because it is newest"
    );
}

/// R2555 — TWO global history GETs outstanding at once, which is the
/// scenario a `bool` could not represent and the reason the flag became a
/// count in the commit before the third liveliness arm.
///
/// The startup GET is in flight when an unidentified publisher's token
/// opens a SECOND global slot. The first completion must NOT release the
/// buffers, because the second GET is still returning samples that may be
/// older than what is held — under a flag it would have, and the
/// strictly-newer test would then have discarded exactly those older
/// samples. So the assertion between the two completions is the whole
/// test: nothing delivered YET.
///
/// ⚠ It drives `State` directly rather than through a session, because the
/// property is about the COUNT and a loopback GET completes synchronously —
/// which is precisely the arrangement in which two GETs are never
/// concurrent, and so the arrangement that cannot grade this.
#[cfg(feature = "advanced-history")]
#[test]
fn a_second_global_get_holds_the_buffers_the_first_would_have_released() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        MissHandlers::default(),
        true,
        // The startup GET, exactly as a host sets it.
        1,
        usize::MAX,
    );

    // An unidentified publisher's token opens a SECOND global slot.
    state.open_global_history_slot();
    assert_eq!(state.every.out, 2);

    let _ = state.ingest(timestamped(300, 0xC3), true, NOW);
    assert!(
        delivered.lock().unwrap().is_empty(),
        "buffered, as expected"
    );

    // FIRST completion. A `bool` would be cleared here and everything held
    // would be released while the second GET is still answering.
    state.finish_history();
    assert_eq!(state.every.out, 1);
    assert!(
        delivered.lock().unwrap().is_empty(),
        "the first of two global GETs must NOT release the buffers"
    );

    // The second GET returns an OLDER sample -- the one a premature flush
    // would have made undeliverable, because 300 would already be the
    // newest delivered and 100 is not strictly newer than it.
    let _ = state.ingest(timestamped(100, 0xC1), false, NOW);

    // SECOND completion: now the buffers drain, in clock order.
    state.finish_history();
    assert_eq!(state.every.out, 0);
    assert_eq!(
        *delivered.lock().unwrap(),
        vec![0xC1, 0xC3],
        "both drain in clock order once the LAST global GET completes"
    );
}

/// The depth bound of the history and what a timestamped source holds back,
/// each fed the identical samples.
///
/// The depth is each publisher's and the row every one's of its node, so a
/// live sample waits at depth 1 too, where both upstreams hand it on at once
/// and drop the older one of another publisher with no word. Turned red by
/// that hand-on.
#[cfg(feature = "advanced-history")]
#[test]
fn a_timestamped_sample_waits_for_the_history_whatever_its_depth() {
    let feed = |depth: usize| {
        let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
        let d = Arc::clone(&delivered);
        let mut state = machine(
            Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
            MissHandlers::default(),
            true,
            1,
            depth,
        );
        let _ = state.ingest(timestamped(300, 0xC3), true, NOW);
        let _ = state.ingest(timestamped(100, 0xC1), false, NOW);
        state.finish_history();
        let out = delivered.lock().unwrap().clone();
        out
    };

    for depth in [1, 2, usize::MAX] {
        assert_eq!(feed(depth), [0xC1, 0xC3], "in clock order at {depth}");
    }
}

/// R2503 clause (4), the HISTORY arm — a PAIR that differs only in the
/// bound, fed the identical two samples.
///
/// ⚠ The delivered vector is the discriminator, never the buffer's length:
/// a bounded buffer that DROPPED the oldest would satisfy any length
/// assertion and lose a sample silently, which is the one outcome
/// upstream's delivering spill exists to prevent.
/// ⚠⚠ Upstream inserts FIRST and then spills, so with `depth = 2` the
/// spill fires on the SECOND sample, and `deliver_and_flush` then drains
/// the contiguous successor with it. Traced by hand before it was written
/// down — the first draft of this case asserted a third sample and would
/// have described a mechanism the code does not have.
#[cfg(feature = "advanced-history")]
#[test]
fn a_bounded_history_buffer_spills_the_oldest_and_delivers_it() {
    let feed = |depth: usize| {
        let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
        let d = Arc::clone(&delivered);
        let mut state = machine(
            Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
            MissHandlers::default(),
            true,
            1,
            depth,
        );
        let _ = state.ingest(sequenced(0, 0xA0), false, NOW);
        let _ = state.ingest(sequenced(1, 0xA1), false, NOW);
        let got = delivered.lock().unwrap().clone();
        got
    };

    assert_eq!(
        feed(2),
        vec![0xA0, 0xA1],
        "at the ceiling the oldest is DELIVERED (and its contiguous \
         successor drained with it), not dropped"
    );
    // ANTI-VACUITY: the same two samples, no bound. Without this arm
    // "the buffer is bounded" and "the test never filled it" look
    // identical -- the population-of-zero shape this tree keeps meeting.
    // `usize::MAX` is also upstream's own default when the user set no
    // `max_samples`, so this pins the unbounded case as a BEHAVIOUR.
    assert!(
        feed(usize::MAX).is_empty(),
        "with no bound the whole history waits for finish_history"
    );
}

/// A recovering source holds a gap past the history's depth until its get ends, as both
/// upstreams hold it with no bound but memory (`zenoh-ext/src/advanced_subscriber.rs` @
/// `if states.retransmission {`); the depth bounds the history arm alone. Turned red by the gap
/// arm spilling at the depth (the gap's hold given `max_history_depth`).
#[cfg(feature = "advanced-history")]
#[test]
fn a_gap_is_held_past_the_history_depth_until_its_get_ends() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let misses = Arc::new(Mutex::new(Vec::<Miss>::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        recording_miss_handlers(Arc::clone(&misses)),
        true,
        0,
        2,
    );
    assert!(state.ingest(sequenced(0, 0xA0), true, NOW).is_none());
    let request = state
        .ingest(sequenced(2, 0xA2), true, NOW)
        .expect("the gap asks for 1");
    for (sn, v) in [(3, 0xA3), (4, 0xA4)] {
        assert!(state.ingest(sequenced(sn, v), true, NOW).is_none());
    }
    assert_eq!(
        *delivered.lock().unwrap(),
        [0xA0],
        "three held past a depth of two"
    );
    state.finish_recovery(request.tag);
    assert_eq!(*delivered.lock().unwrap(), [0xA0, 0xA2, 0xA3, 0xA4]);
    assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], 7, 1)]);
}

/// R311y87 (review C2) regression: a per-source recovery GET that completes
/// WHILE the startup history GET is still in flight must NOT flush — flushing
/// advances `last_delivered`, after which an older-sn history reply is
/// silently dropped. The flush is deferred to `finish_history`. Without the
/// `!history_pending` gate, delivered would be `[0xA1]` (sn 0 LOST); with it,
/// `[0xA0, 0xA1]`.
#[cfg(feature = "advanced-history")]
#[test]
fn recovery_completing_mid_history_defers_flush() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        MissHandlers::default(),
        true,
        1,
        usize::MAX,
    );
    let key = (vec![0x02u8], 7u32);
    // A per-source recovery GET is in flight (pending_queries=1) and has
    // buffered sn 1, while the startup history GET is also in flight.
    let mut source = SourceState::new(NOW);
    source.asking.out = 1;
    put(&mut state, src(&key.0, key.1), source);
    let (slot, row) = state
        .sources
        .get_mut(&SourceKey::Sequenced(src(&key.0, key.1)))
        .unwrap();
    let mut held = state.held.expect("the state's own hold-back");
    assert!(
        held.hold_in(&mut row.held, Order::Sn, &sequenced(1, 0xA1).record()),
        "the hold-back holds sn 1"
    );
    let tag = state.sources.tag(slot);

    // The recovery GET completes mid-history -> must NOT flush.
    state.finish_recovery(tag);
    assert!(
        delivered.lock().unwrap().is_empty(),
        "no flush while history is pending (a flush would lose later history)"
    );
    // An older history reply (sn 0) arrives -> buffered (history-gated).
    let _ = state.ingest(sequenced(0, 0xA0), false, NOW);
    // History completes -> flush 0,1 in order; sn 0 was NOT lost.
    state.finish_history();
    assert_eq!(
        *delivered.lock().unwrap(),
        vec![0xA0, 0xA1],
        "the deferred flush delivers 0,1 in order; the mid-history recovery did not lose sn 0"
    );
}

/// A recovering machine that delivered 0 of the source `[0x02]/7` and has met its history's end,
/// with the first bytes it delivers and the misses it tells.
#[cfg(feature = "advanced-history")]
#[allow(clippy::type_complexity)]
fn past_its_first() -> (State, Arc<Mutex<Vec<u8>>>, Arc<Mutex<Vec<Miss>>>) {
    let (delivered, misses) = <(Arc<Mutex<Vec<u8>>>, Arc<Mutex<Vec<Miss>>>)>::default();
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        recording_miss_handlers(Arc::clone(&misses)),
        true,
        0,
        usize::MAX,
    );
    assert!(state.ingest(sequenced(0, 0), true, NOW).is_none());
    (state, delivered, misses)
}

/// The hole the bounded history of a publisher met again leaves, 20 of the 100 it put meanwhile,
/// is asked for at that get's end and told to nobody; the 20 answered again are handed on once.
/// Turned red by a drain that gives up a hole nobody asked for (`SourceState::unasked`).
#[cfg(feature = "advanced-history")]
#[test]
fn a_hole_a_bounded_history_leaves_is_asked_for_and_not_told() {
    for live_first in [false, true] {
        let (mut state, delivered, misses) = past_its_first();
        let tag = state
            .handle_late_publisher(&[0x02], 7, NOW)
            .expect("the token asks the history");
        for sn in 81..=100u8 {
            assert!(state.ingest(sequenced(sn.into(), sn), false, NOW).is_none());
        }
        if live_first {
            assert!(
                state.ingest(sequenced(101, 101), true, NOW).is_none(),
                "the history get is out"
            );
        }
        let request = state
            .finish_recovery(tag)
            .expect("the hole is asked for at the history's end");
        assert_eq!((request.from_sn, request.to_sn), (Some(1), None));
        assert_eq!(*delivered.lock().unwrap(), [0], "what follows it waits");
        for sn in 1..=100u8 {
            let _ = state.ingest(sequenced(sn.into(), sn), false, NOW);
        }
        assert!(state.finish_recovery(request.tag).is_none());
        let _ = state.ingest(sequenced(101, 101), true, NOW);
        assert_eq!(
            *delivered.lock().unwrap(),
            (0..=101).collect::<Vec<u8>>(),
            "each once and in order, live first {live_first}"
        );
        assert!(misses.lock().unwrap().is_empty());
    }
}

/// What a hole's own recovery did not bring is told once and asked for no more. Turned red by an
/// asked hole asked for again, or by one held for good.
#[cfg(feature = "advanced-history")]
#[test]
fn a_hole_asked_for_and_gone_is_told_once() {
    let (mut state, delivered, misses) = past_its_first();
    let tag = state
        .handle_late_publisher(&[0x02], 7, NOW)
        .expect("the token asks the history");
    let _ = state.ingest(sequenced(5, 5), false, NOW);
    let request = state.finish_recovery(tag).expect("1..=4 are asked for");
    let _ = state.ingest(sequenced(4, 4), false, NOW);
    assert!(state.finish_recovery(request.tag).is_none());
    assert_eq!(*delivered.lock().unwrap(), [0, 4, 5]);
    assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], 7, 3)]);
    assert!(state.ingest(sequenced(6, 6), true, NOW).is_none());
    assert_eq!(*delivered.lock().unwrap(), [0, 4, 5, 6]);
    assert_eq!(misses.lock().unwrap().len(), 1);
}

/// A recovery whose answer brought the start of its hole and no more asks for the rest, as an
/// answer cut short on its way does, and what that one brings none of is told once. Turned red by
/// one get taken to have asked for good.
#[cfg(feature = "advanced-history")]
#[test]
fn the_rest_of_a_hole_answered_in_part_is_asked_for_again() {
    let (mut state, delivered, misses) = past_its_first();
    let first = state
        .ingest(sequenced(6, 6), true, NOW)
        .expect("the gap asks for 1..=5");
    for sn in [1, 2] {
        let _ = state.ingest(sequenced(sn.into(), sn), false, NOW);
    }
    let rest = state.finish_recovery(first.tag).expect("3..=5 are asked");
    assert_eq!((rest.from_sn, rest.to_sn), (Some(3), None));
    assert!(misses.lock().unwrap().is_empty());
    let _ = state.ingest(sequenced(3, 3), false, NOW);
    let rest = state.finish_recovery(rest.tag).expect("4 and 5 are asked");
    assert!(state.finish_recovery(rest.tag).is_none());
    assert_eq!(*delivered.lock().unwrap(), [0, 1, 2, 3, 6]);
    assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], 7, 2)]);
}

/// A hole that opened while a recovery was out, past what was held as it was asked, is asked for
/// at its end, and the one it asked for is told. Turned red by a get taken to have asked past what
/// its asker knew the publisher put.
#[cfg(feature = "advanced-history")]
#[test]
fn a_hole_past_what_a_recovery_asked_for_is_asked_for_next() {
    let (mut state, delivered, misses) = past_its_first();
    let first = state
        .ingest(sequenced(2, 2), true, NOW)
        .expect("the gap asks for 1");
    assert!(state.ingest(sequenced(4, 4), true, NOW).is_none());
    let next = state.finish_recovery(first.tag).expect("3 is asked for");
    assert_eq!((next.from_sn, next.to_sn), (Some(3), None));
    assert_eq!(*delivered.lock().unwrap(), [0, 2]);
    assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], 7, 1)]);
    assert!(state.finish_recovery(next.tag).is_none());
    assert_eq!(*delivered.lock().unwrap(), [0, 2, 4]);
    assert_eq!(misses.lock().unwrap().len(), 2);
}

/// A beacon's get asks up to the beacon's number and no further: a hole that runs past it is asked
/// for whole, though it begins where the beacon's get did. Turned red by a hole judged by its first
/// number alone.
#[cfg(feature = "advanced-history")]
#[test]
fn a_hole_past_a_beacons_get_is_asked_for() {
    let (mut state, delivered, misses) = past_its_first();
    let beacon = state
        .handle_heartbeat(&[0x02], 7, 3, NOW)
        .expect("a beacon ahead asks");
    assert_eq!((beacon.from_sn, beacon.to_sn), (Some(1), Some(3)));
    assert!(state.ingest(sequenced(6, 6), true, NOW).is_none());
    let next = state
        .finish_recovery(beacon.tag)
        .expect("4 and 5 are asked");
    assert_eq!((next.from_sn, next.to_sn), (Some(1), None));
    assert!(misses.lock().unwrap().is_empty());
    assert!(state.finish_recovery(next.tag).is_none());
    assert_eq!(*delivered.lock().unwrap(), [0, 6]);
    assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], 7, 5)]);
}

/// The holes every publisher's history leaves are asked for one source after another once the last
/// such get ended, and none before. Turned red by a history's end that gives them up, or by a walk
/// (`State::next_hole`) that asks while a history is out.
#[cfg(feature = "advanced-history")]
#[test]
fn the_holes_a_history_of_all_leaves_are_asked_for_at_its_end() {
    let (mut state, delivered, misses) = past_its_first();
    state.open_global_history_slot();
    state.open_global_history_slot();
    let _ = state.ingest(sequenced(3, 3), false, NOW);
    state.finish_history();
    assert!(state.next_hole(&mut 0).is_none(), "one is still out");
    state.finish_history();
    let mut from = 0;
    let request = state.next_hole(&mut from).expect("1 and 2 are asked for");
    assert_eq!((request.from_sn, request.to_sn), (Some(1), None));
    assert!(state.next_hole(&mut from).is_none());
    assert_eq!(*delivered.lock().unwrap(), [0]);
    for sn in [1, 2] {
        let _ = state.ingest(sequenced(sn.into(), sn), false, NOW);
    }
    assert!(state.finish_recovery(request.tag).is_none());
    assert_eq!(*delivered.lock().unwrap(), [0, 1, 2, 3]);
    assert!(misses.lock().unwrap().is_empty());
}

/// A subscriber that recovers no hole asks for none at a history's end: what the get brought goes
/// on and the hole is told. Turned red by an end that holds back for a recovery it never asks.
#[cfg(feature = "advanced-history")]
#[test]
fn a_subscriber_with_no_recovery_gives_up_the_hole_at_its_historys_end() {
    let (mut state, delivered, misses) = past_its_first();
    state.retransmission = false;
    let row = seq_mut(&mut state, &src(&[0x02], 7));
    row.went.set(SourceState::DELIVERS, false);
    let tag = state
        .handle_late_publisher(&[0x02], 7, NOW)
        .expect("the token asks the history");
    for sn in [2, 5] {
        let _ = state.ingest(sequenced(sn.into(), sn), false, NOW);
    }
    assert!(state.finish_recovery(tag).is_none());
    assert_eq!(*delivered.lock().unwrap(), [0, 2, 5]);
    assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], 7, 2)]);
}

/// Every token of a late publisher asks its history, a get of it out or not, as both upstreams'
/// liveliness callbacks count one more get for each; independent of `retransmission` (a history
/// trigger). Turned red by a token that asks nothing while a get of its source is out.
#[cfg(feature = "advanced-history")]
#[test]
fn every_token_of_a_late_publisher_asks_its_history() {
    let mut state = silent(false);
    let zid = vec![0x09u8];
    let first = state
        .handle_late_publisher(&zid, 4, NOW)
        .expect("a first token asks");
    assert_eq!(seq(&state, &src(&zid, 4)).asking.out, 1);
    assert_eq!(state.handle_late_publisher(&zid, 4, NOW), Some(first));
    assert_eq!(seq(&state, &src(&zid, 4)).asking.out, 2);
    // A distinct publisher has its own count.
    assert!(state.handle_late_publisher(&zid, 5, NOW).is_some());
    assert_eq!(seq(&state, &src(&zid, 5)).asking.out, 1);
    // One get's end closes one of the two.
    state.finish_recovery(first);
    assert_eq!(seq(&state, &src(&zid, 4)).asking.out, 1);
}

/// R2553 — the TIMESTAMPED trigger's own count, and the property the sequenced test above cannot
/// state: the two kinds are INDEPENDENT. A `uhlc` token and a numeric-entity token from the same
/// zid are two different publishers, and their counts must not alias. Turned red by a token that
/// asks nothing while its source's get is out, or by the two kinds sharing a count.
#[cfg(feature = "advanced-history")]
#[test]
fn every_token_of_a_timestamped_publisher_asks_its_history() {
    let mut state = silent(false);
    let zid = vec![0x09u8];
    let other = vec![0x0Au8];

    let tag = state
        .handle_late_timestamped_publisher(&zid, NOW)
        .expect("a first token asks");
    assert_eq!(
        state.handle_late_timestamped_publisher(&zid, NOW),
        Some(tag)
    );
    assert_eq!(ts(&state, &ts_src(&zid)).asking.out, 2);

    // A SEQUENCED publisher on the SAME zid is a different source.
    assert!(state.handle_late_publisher(&zid, 4, NOW).is_some());
    assert_eq!(seq(&state, &src(&zid, 4)).asking.out, 1);
    assert_eq!(ts(&state, &ts_src(&zid)).asking.out, 2);

    // A distinct zid has its own count.
    assert!(state
        .handle_late_timestamped_publisher(&other, NOW)
        .is_some());
    assert_eq!(ts(&state, &ts_src(&other)).asking.out, 1);

    // A get's terminal Final closes one.
    state.finish_recovery(tag);
    assert_eq!(ts(&state, &ts_src(&zid)).asking.out, 1);
}

/// What the machine hands its callback, recorded as where its payload lies and its first byte, read
/// with no copy of the sample.
#[cfg(feature = "advanced-recovery")]
fn lent_recording(record: Arc<Mutex<Vec<(usize, u8)>>>) -> Box<dyn FnMut(Delivery<'_>) + Send> {
    Box::new(move |delivery: Delivery<'_>| {
        delivery.with_view(|view| {
            let at = view.payload.as_ptr() as usize;
            record.lock().unwrap().push((at, view.payload[0]));
        });
    })
}

/// Where the payload of `sample` lies, and its first byte: what [`lent_recording`] records of one
/// handed on where it came.
#[cfg(feature = "advanced-recovery")]
fn lies(sample: &Sample) -> (usize, u8) {
    let payload = sample.payload.as_slice();
    (payload.as_ptr() as usize, payload[0])
}

/// Whether each payload [`lent_recording`] recorded lies in the share `state` holds samples back
/// in, and its first byte.
#[cfg(feature = "advanced-recovery")]
fn from_the_share(state: &State, record: &[(usize, u8)]) -> Vec<(bool, u8)> {
    let held = state.held.expect("a share");
    let held = |&(at, byte): &(usize, u8)| (held.holds(at), byte);
    record.iter().map(held).collect()
}

/// A live sample the machine delivers as it arrives is handed on as the view the session lent,
/// so nothing of it is copied: an unsequenced one and the first of a sequenced source alike.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_live_sample_delivered_as_it_arrives_is_lent_not_copied() {
    let record = Arc::new(Mutex::new(Vec::new()));
    let mut state = made(lent_recording(Arc::clone(&record)), MissHandlers::default());
    let samples = [
        Sample::new_put("demo/data", vec![0xA0]),
        sequenced(0, 0xA1),
        sequenced(1, 0xA2),
    ];
    for sample in &samples {
        assert!(state.handle_live(&sample.record(), NOW).is_none());
    }
    assert_eq!(*record.lock().unwrap(), samples.each_ref().map(lies));
}

/// A live sample the machine must keep past the call (a history get is in flight) is written
/// once into the subscriber's ring and handed on lent from its record when the ring drains, so
/// holding it takes no memory.
#[cfg(feature = "advanced-history")]
#[test]
fn a_sample_the_machine_held_is_handed_on_lent_from_its_ring() {
    let record = Arc::new(Mutex::new(Vec::new()));
    let mut state = made(lent_recording(Arc::clone(&record)), MissHandlers::default())
        .with_history(1, usize::MAX);
    assert!(state
        .handle_live(&sequenced(0, 0xB0).record(), NOW)
        .is_none());
    assert!(
        record.lock().unwrap().is_empty(),
        "held while the history get is in flight"
    );
    state.finish_history();
    let handed = from_the_share(&state, &record.lock().unwrap());
    assert_eq!(handed, [(true, 0xB0)]);
}

/// A recovered sample the machine hands on at once is read where its reply lies, not copied.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_recovered_sample_handed_on_at_once_is_lent() {
    let record = Arc::new(Mutex::new(Vec::new()));
    let mut state = made(lent_recording(Arc::clone(&record)), MissHandlers::default());
    let sample = sequenced(0, 0xC0);
    assert!(state.handle_recovered(&sample.record(), NOW).is_none());
    assert_eq!(*record.lock().unwrap(), [lies(&sample)]);
}

/// A put on `demo/data` from the publisher `eid` of zid `0x02`, numbered `sn`, carrying
/// `payload`.
#[cfg(feature = "advanced-recovery")]
fn from_publisher(eid: u32, sn: u32, payload: Vec<u8>) -> Sample {
    let mut s = Sample::new_put("demo/data", payload);
    s.source_info = Some(SourceInfo::new(&[0x02], eid, sn));
    s
}

/// A source met while every row is taken has none and its samples go on as they come, twice where
/// they come twice, and every source that has a row keeps it and its order: a late or a repeated
/// sample of the first still goes no further, and a hole of the last is still told. Turned red by a
/// new source that takes the row of another, which the sources past the table would then each do
/// to the next.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_source_past_the_table_takes_the_row_of_none() {
    let rows = u32::try_from(caps::MAX_ADVANCED_SOURCES).expect("a table of a u32 of rows");
    let delivered = Arc::new(Mutex::new(Vec::<(u32, u32)>::new()));
    let misses = Arc::new(Mutex::new(Vec::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| {
            let source = s.source_info.unwrap();
            d.lock().unwrap().push((source.eid(), source.sn()));
        }),
        recording_miss_handlers(Arc::clone(&misses)),
        false,
        0,
        usize::MAX,
    );
    for sn in 0..2 {
        for eid in 0..rows {
            let _ = state.handle_live(&from_publisher(eid, sn, vec![0]).record(), NOW);
        }
    }
    delivered.lock().unwrap().clear();
    for (eid, sn) in [
        (rows, 0),
        (rows + 1, 5),
        (rows, 0),
        (0, 1),
        (0, 0),
        (rows - 1, 3),
    ] {
        let _ = state.handle_live(&from_publisher(eid, sn, vec![0]).record(), NOW);
    }
    assert_eq!(
        *delivered.lock().unwrap(),
        [(rows, 0), (rows + 1, 5), (rows, 0), (rows - 1, 3)]
    );
    assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], rows - 1, 1)]);
    assert!(!has(&state, &src(&[0x02], rows)));
    assert!((0..rows).all(|eid| has(&state, &src(&[0x02], eid))));
}

/// A gap's samples are held in the subscriber's ring until one finds no room; then what the
/// source holds goes on first, in order, with the hole given up reported, and then that sample:
/// the ring's bound gives up the wait and never a sample or its order.
///
/// # Control
///
/// Dropping the sample that found no room (no `self.deliver(sample)` in `Outlet::hold_back`)
/// leaves one sequence number out of the delivered run; delivering it before the held ones (no
/// drain first) breaks the order. Either reds the run's assertion.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_gap_sample_the_ring_has_no_room_for_goes_on_after_what_is_held() {
    let delivered = Arc::new(Mutex::new(Vec::<u32>::new()));
    let misses = Arc::new(Mutex::new(Vec::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.source_info.unwrap().sn())),
        recording_miss_handlers(Arc::clone(&misses)),
        true,
        0,
        usize::MAX,
    );
    // Each record is longer than 400 bytes, so this many cannot all be held.
    let last = u32::try_from(caps::ADVANCED_SUBSCRIBER_PENDING_BYTES / 400 + 2)
        .expect("a ring of a u32 of records");
    assert!(state
        .handle_recovered(&from_publisher(7, 0, vec![0; 400]).record(), NOW)
        .is_none());
    assert!(state
        .handle_recovered(&from_publisher(7, 2, vec![0; 400]).record(), NOW)
        .is_none());
    assert_eq!(
        *delivered.lock().unwrap(),
        vec![0],
        "sn 2 is held while sn 1 is missing"
    );
    for sn in 3..=last {
        assert!(state
            .handle_recovered(&from_publisher(7, sn, vec![0; 400]).record(), NOW)
            .is_none());
    }
    let run: Vec<u32> = core::iter::once(0).chain(2..=last).collect();
    assert_eq!(
        *delivered.lock().unwrap(),
        run,
        "every sample goes on, in order, once the ring is full"
    );
    assert_eq!(*misses.lock().unwrap(), vec![miss_of(&[0x02], 7, 1)]);
}

/// Meeting a new source, holding a gap's samples back and handing them on once the hole is
/// filled take no memory: the source's row is in the subscriber's table and the samples are
/// records of its ring, lent to the callback where they lie.
///
/// # Control
///
/// A source table that allocates its first row (a hashed map) or a buffer that copies a held
/// sample out (`Sample::from_record`) reds the count.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_new_source_and_the_samples_it_holds_back_take_no_memory() {
    let record = Arc::new(Mutex::new(Vec::with_capacity(8)));
    let mut state = made(lent_recording(Arc::clone(&record)), MissHandlers::default())
        .with_retransmission(true);
    let samples: Vec<Sample> = [0u32, 2, 3, 1]
        .iter()
        .map(|&sn| from_publisher(9, sn, vec![u8::try_from(sn).unwrap()]))
        .collect();

    let before = crate::test_alloc::allocations();
    for sample in &samples {
        assert!(state.handle_recovered(&sample.record(), NOW).is_none());
    }
    let during = crate::test_alloc::allocations() - before;

    assert_eq!(
        from_the_share(&state, &record.lock().unwrap()),
        [(false, 0), (false, 1), (true, 2), (true, 3)],
        "sn 2 and 3 waited for sn 1, and went on lent from the ring"
    );
    assert_eq!(during, 0, "the row and the held samples took no memory");
}

/// A timestamped sample held back while a history get is in flight, and the drain that hands it
/// on, take no memory either.
///
/// # Control
///
/// A timestamped buffer that copies the sample out (`Delivery::into_sample`) reds the count.
#[cfg(feature = "advanced-history")]
#[test]
fn a_timestamped_sample_held_for_the_history_takes_no_memory() {
    let record = Arc::new(Mutex::new(Vec::with_capacity(8)));
    let mut state = made(lent_recording(Arc::clone(&record)), MissHandlers::default())
        .with_history(1, usize::MAX);
    let late = timestamped(300, 0xC3);
    let early = timestamped(100, 0xC1);

    let before = crate::test_alloc::allocations();
    assert!(state.handle_live(&late.record(), NOW).is_none());
    assert!(state.handle_recovered(&early.record(), NOW).is_none());
    state.finish_history();
    let during = crate::test_alloc::allocations() - before;

    let handed = from_the_share(&state, &record.lock().unwrap());
    assert_eq!(handed, [(true, 0xC1), (true, 0xC3)]);
    assert_eq!(during, 0, "the row and the held samples took no memory");
}

/// The state's lock, let go by the unwind of a holder that panicked, is handed out again with the
/// state as the holder left it. Turned red by a `lock_state` that refuses a lock a panic let go, or
/// a guard that keeps the lock on an unwind (the try is refused).
#[cfg(feature = "std")]
#[test]
fn a_state_lock_its_holder_panicked_in_is_taken_again() {
    let lock = StateLock::new(made(owned_samples(|_| {}), MissHandlers::default()));
    drop(lock_state(&lock));
    let holder = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| {
        let _guard = lock_state(&lock);
        panic!("the holder panics with the state locked");
    }));
    assert!(holder.is_err(), "the holder panicked");
    assert!(lock.try_lock().is_some(), "the unwind let the lock go");
    drop(lock_state(&lock));
}

/// A program's closure is called through the one form a lent callback takes, as often as a sample
/// is handed on, and let go of once, with the callback. Turned red by a boxed form that calls
/// another closure, or drops the closure early or twice.
#[test]
fn a_boxed_closure_is_called_through_the_lent_form_and_dropped_once() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Dropped(std::sync::Arc<AtomicUsize>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let dropped = std::sync::Arc::new(AtomicUsize::new(0));
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let guard = Dropped(std::sync::Arc::clone(&dropped));
    let counted = std::sync::Arc::clone(&calls);
    let on_sample = OnSample::boxed(Box::new(move |_: Delivery<'_>| {
        let _kept = &guard;
        counted.fetch_add(1, Ordering::SeqCst);
    }));
    let sample = Sample::new_del(std::string::String::from("demo/k"));
    let record = sample.record();
    on_sample.call(Delivery(&record));
    on_sample.call(Delivery(&record));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        dropped.load(Ordering::SeqCst),
        0,
        "the callback holds the closure"
    );
    drop(on_sample);
    assert_eq!(
        dropped.load(Ordering::SeqCst),
        1,
        "let go of once, with the callback"
    );
}

/// One table holds both kinds of source: a sequenced and a timestamped publisher on the same zid
/// are two rows, each of its own kind, and the rows go to whichever kind meets the table first,
/// so a full table refuses a new source of either kind.
///
/// # Control
///
/// Keying the timestamped kind by its zid as a sequenced entity id (`eid` 0) would make the two
/// one row, which reds the count of rows; a table of a row count per kind reds the last
/// assertion.
#[cfg(feature = "advanced-history")]
#[test]
fn both_kinds_of_source_share_one_table_each_row_of_its_own_kind() {
    let mut state = silent(false);
    let zid = vec![0x0Du8];
    assert!(state.handle_late_publisher(&zid, 0, NOW).is_some());
    assert!(state.handle_late_timestamped_publisher(&zid, NOW).is_some());
    let (mut slot, mut kinds) = (0, Vec::new());
    while let Some((_, key, _)) = state.sources.next_held(&mut slot) {
        kinds.push(matches!(key, SourceKey::Sequenced(_)));
    }
    assert_eq!(
        kinds,
        vec![true, false],
        "a row of each kind, keyed as its kind, in the order met"
    );
    // Fill the rest of the table with sequenced sources, each with a get in flight.
    let rows = u32::try_from(caps::MAX_ADVANCED_SOURCES).expect("a table of a u32 of rows");
    for eid in 1..rows.saturating_sub(1) {
        assert!(state.handle_late_publisher(&zid, eid, NOW).is_some());
    }
    assert!(
        state
            .handle_late_timestamped_publisher(&[0x0E], NOW)
            .is_none(),
        "every row is busy, whatever its kind: a new timestamped source has none"
    );
}

/// The one drain of a source's held records goes least key first, takes out each record that
/// goes past the last delivered, with the hole before it, and lets the others go unseen, and leaves
/// none of the source's held and another source's untouched. Turned red by a drain that skips the
/// least key, takes out a record at or before the last delivered, or leaves one held (`next_of`).
#[cfg(feature = "advanced-recovery")]
#[test]
fn the_one_drain_hands_on_what_goes_least_key_first_and_lets_the_rest_go() {
    let mut span = zero_span();
    let mut share = None;
    let mut on_job: OnJob = None;
    let source = SourceKey::Sequenced(src(&[0x02], 7));
    let mut drained = source_at(Some(4));
    // SAFETY: the test's span, zero, reached by nothing but the outlet's hold-back, which the share
    // and the span outlive.
    let held = unsafe { held_over(span_in(&mut span), &mut share) };
    let mut out = Outlet {
        _of: core::marker::PhantomData,
        held,
        overflow: Overflow::EvictOldest,
        #[cfg(feature = "engine-host")]
        host: None,
        source_jobs: false,
        on_job: &mut on_job,
    };
    let mut other = Tree::default();
    for (in_drained, sn) in [(true, 7u32), (true, 3), (false, 5), (true, 5)] {
        let mut sample = Sample::new_put("demo/data", vec![sn as u8]);
        sample.source_info = Some(SourceInfo::new(&[0x02], 7, sn));
        let tree = if in_drained {
            &mut drained.held
        } else {
            &mut other
        };
        assert!(
            out.hold(tree, Order::Sn, &Delivery(&sample.record())),
            "the span has room"
        );
    }
    let mut held = held.expect("the test's hold-back");
    let (mut handed, mut holes) = (Vec::new(), Vec::new());
    let mut how = How::All;
    while let Some(Out { miss, kept }) = next_of(&mut held, &source, &mut drained, &mut how) {
        holes.push(miss.map(|miss| miss.nb()));
        handed.push(held.read(&kept).payload[0]);
        held.let_go(kept);
    }
    assert_eq!(
        handed,
        [5, 7],
        "least key first; the one at or before the last delivered went unseen"
    );
    assert_eq!(holes, [None, Some(1)], "6 is the hole before 7");
    assert_eq!(drained.held.len(), 0, "nothing of the source is left held");
    assert_eq!(
        drained.last_delivered(),
        Some(7),
        "the last handed on is the last delivered"
    );
    assert_eq!(other.len(), 1, "another source's record stays");
    assert!(held.first(&other, Order::Sn).is_some());
}

/// Two sequenced sources whose samples arrive interleaved, each with a hole, and a timestamped one
/// beside them: each source holds back and hands on in its own order through the one admission,
/// a source's get end releases its own held samples alone, and the timestamped source drops an
/// instant before its last. Turned red by an admission that keys one source's samples to another's
/// row, a get end that drains another source, or a timestamped key read in a sequenced order
/// (instant 300 after 200 is then a hole and is held back).
#[cfg(feature = "advanced-history")]
#[test]
fn two_sources_interleaved_hand_each_in_its_order() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let misses = Arc::new(Mutex::new(Vec::<Miss>::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        recording_miss_handlers(Arc::clone(&misses)),
        true,
        0,
        usize::MAX,
    );
    assert!(state
        .ingest(from_publisher(1, 0, vec![0xA0]), true, NOW)
        .is_none());
    assert!(state
        .ingest(from_publisher(2, 0, vec![0xB0]), true, NOW)
        .is_none());
    let a = state
        .ingest(from_publisher(1, 2, vec![0xA2]), true, NOW)
        .expect("source 1's hole asks for it");
    let b = state
        .ingest(from_publisher(2, 2, vec![0xB2]), true, NOW)
        .expect("source 2's hole asks for it");
    assert_eq!((a.source, a.from_sn), (src(&[0x02], 1), Some(1)));
    assert_eq!((b.source, b.from_sn), (src(&[0x02], 2), Some(1)));
    assert!(state
        .ingest(from_publisher(1, 3, vec![0xA3]), true, NOW)
        .is_none());
    assert!(state.ingest(timestamped(200, 0xC2), true, NOW).is_none());
    assert!(state.ingest(timestamped(150, 0xC1), true, NOW).is_none());
    assert!(state
        .ingest(from_publisher(2, 1, vec![0xB1]), false, NOW)
        .is_none());
    state.finish_recovery(b.tag);
    assert_eq!(
        *delivered.lock().unwrap(),
        [0xA0, 0xB0, 0xC2, 0xB1, 0xB2],
        "source 2's hole filled hands on its held sample; source 1's stay held"
    );
    state.finish_recovery(a.tag);
    assert!(state.ingest(timestamped(300, 0xC3), true, NOW).is_none());
    assert_eq!(
        *delivered.lock().unwrap(),
        [0xA0, 0xB0, 0xC2, 0xB1, 0xB2, 0xA2, 0xA3, 0xC3],
        "source 1's get end hands on its own, past the hole it gave up"
    );
    let misses = misses.lock().unwrap();
    assert_eq!(misses.len(), 1, "one hole given up");
    assert_eq!((misses[0].source(), misses[0].nb()), (src(&[0x02], 1), 1));
}

/// A sequenced and a timestamped source of one subscriber hold their samples back through the one
/// admission, each in its own tree by its own order: held while the history is out, each hands
/// them on by its key, the sequenced sources first, as upstream's history end drains its two maps.
/// Turned red by an arm that holds by the other's order (a timestamped tree read by number keys
/// every sample at 0, so one replaces the others), or by a tree that reaches the other source's
/// records.
#[cfg(feature = "advanced-history")]
#[test]
fn a_timestamped_and_a_sequenced_source_each_hand_by_their_own_order() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        MissHandlers::default(),
        true,
        1,
        usize::MAX,
    );
    for sample in [
        sequenced(2, 0xA2),
        timestamped(300, 0xC3),
        sequenced(0, 0xA0),
        timestamped(100, 0xC1),
        sequenced(1, 0xA1),
        timestamped(200, 0xC2),
    ] {
        let _ = state.ingest(sample, false, NOW);
    }
    assert!(
        delivered.lock().unwrap().is_empty(),
        "both kinds wait for the history"
    );
    assert_eq!(seq(&state, &src(&[0x02], 7)).held.len(), 3);
    assert_eq!(ts(&state, &ts_src(&[0x02])).held.len(), 3);
    state.finish_history();
    assert_eq!(
        *delivered.lock().unwrap(),
        [0xA0, 0xA1, 0xA2, 0xC1, 0xC2, 0xC3],
        "each source in its own order, the sequenced first"
    );
}

/// A sample held under a key already held: by number it takes the held one's place, as an insert
/// into upstream's map does; at an instant the first stays, upstream's `or_insert`. Turned red
/// by the one admission keeping the first by number or replacing it by instant.
#[cfg(feature = "advanced-history")]
#[test]
fn a_sample_under_a_held_key_replaces_it_by_number_and_waits_behind_it_by_instant() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        MissHandlers::default(),
        true,
        1,
        usize::MAX,
    );
    for sample in [
        sequenced(1, 0xA1),
        sequenced(1, 0xB1),
        sequenced(0, 0xA0),
        timestamped(100, 0xC1),
        timestamped(100, 0xD1),
    ] {
        let _ = state.ingest(sample, false, NOW);
    }
    assert_eq!(seq(&state, &src(&[0x02], 7)).held.len(), 2);
    assert_eq!(ts(&state, &ts_src(&[0x02])).held.len(), 1);
    state.finish_history();
    assert_eq!(
        *delivered.lock().unwrap(),
        [0xA0, 0xB1, 0xC1],
        "the later sample by number, the first at the instant"
    );
}

/// The hold-back over the whole of `span`, its share kept in `share`, as a host keeps it beside the
/// state.
///
/// # Safety
/// The span and `share` stand where they are, reached by nothing but the hold-back,
/// while it does.
#[cfg(feature = "advanced-recovery")]
unsafe fn held_over(span: NonNull<[u8]>, share: &mut Option<CacheTable>) -> Option<Held> {
    // SAFETY: the caller's.
    unsafe {
        *share = lent_table(span);
        Held::over(share)
    }
}

/// `words`' first `bytes` bytes, on the hold-back alignment as a vector of words is.
#[cfg(feature = "engine-host")]
fn span_of(words: &mut [u64], bytes: usize) -> NonNull<[u8]> {
    assert!(bytes <= core::mem::size_of_val(words));
    NonNull::slice_from_raw_parts(NonNull::from(words).cast::<u8>(), bytes)
}

/// A recovering machine with no history get written in `place` over the lent `span`, shared whole
/// in `share`, as a host shares it, whose full ring does what `overflow` says: the numbers it
/// delivers go to `delivered`, its holes to `misses`.
///
/// # Safety
/// `place` is zero. `span` is valid for reads and writes, and reached by nothing else, and `share`
/// stands where it is, while the state stands.
#[cfg(feature = "engine-host")]
unsafe fn over_lent<'p>(
    place: &'p mut core::mem::MaybeUninit<State>,
    share: &mut Option<CacheTable>,
    span: NonNull<[u8]>,
    overflow: Overflow,
    delivered: &Arc<Mutex<Vec<u32>>>,
    misses: &Arc<Mutex<Vec<Miss>>>,
) -> &'p mut State {
    let d = Arc::clone(delivered);
    // SAFETY: the caller's.
    let held = unsafe { held_over(span, share) };
    // SAFETY: as above.
    let state = unsafe {
        State::write_in(
            place,
            HoldIn { held, overflow },
            no_jobs(),
            true,
            0,
            usize::MAX,
            false,
            crate::advanced_contract::AdvancedContract::default(),
        )
    };
    state.on_sample = OnSample::boxed_mut(owned_samples(Box::new(move |s: Sample| {
        d.lock().unwrap().push(s.source_info.unwrap().sn())
    })));
    state.miss_handlers = recording_miss_handlers(Arc::clone(misses));
    state
}

/// A machine over a span its host lends holds samples back in that span, and a sample its ring
/// has no room for under `Overflow::EvictOldest` gives up the wait: what the source holds goes on,
/// its hole a miss, and then it. The span takes two of the samples here. Turned red by a ring laid in any other bytes, or a full ring that drops the sample.
#[cfg(feature = "engine-host")]
#[test]
fn a_lent_hold_back_that_evicts_gives_up_the_wait_when_full() {
    let bytes = bytes_of_records(2, &sequenced(0, 0).record());
    let mut words = vec![u64::MAX; bytes.div_ceil(8)];
    let span = span_of(&mut words, bytes);
    let (delivered, misses) = (
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let mut share = None;
    let mut place = Box::<State>::new_zeroed();
    // SAFETY: the test's words, reached by nothing but the state, which is dropped before them.
    let state = unsafe {
        over_lent(
            &mut place,
            &mut share,
            span,
            Overflow::EvictOldest,
            &delivered,
            &misses,
        )
    };
    let lent_range = words.as_ptr_range();
    assert_eq!(
        state
            .held
            .map(|held| (lent_range.start.addr()..lent_range.end.addr())
                .contains(&held.first_block_address())),
        Some(true),
        "the hold-back's blocks lie in the lent bytes"
    );

    assert!(state.ingest(sequenced(0, 0), true, NOW).is_none());
    assert!(
        state.ingest(sequenced(2, 2), true, NOW).is_some(),
        "the gap is asked for"
    );
    assert!(state.ingest(sequenced(3, 3), true, NOW).is_none());
    assert_eq!(*delivered.lock().unwrap(), [0], "sn 2 and 3 wait for sn 1");
    assert!(state.ingest(sequenced(4, 4), true, NOW).is_none());
    assert_eq!(
        *delivered.lock().unwrap(),
        [0, 2, 3, 4],
        "the full ring hands on what it held, then the new sample"
    );
    assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], 7, 1)]);
    // SAFETY: the state was written in the place above, and is dropped once, here.
    unsafe { place.assume_init_drop() };
}

/// A lent machine of the tests below, over a span of `records` records of `like`'s size that lets
/// the oldest wait go when full, handed to `run` with what it delivers and the holes it tells.
#[cfg(feature = "engine-host")]
fn full_of(records: usize, like: &Sample, run: impl FnOnce(&mut State, &Told<u32>, &Told<Miss>)) {
    let bytes = bytes_of_records(records, &like.record());
    let mut words = vec![u64::MAX; bytes.div_ceil(8)];
    let span = span_of(&mut words, bytes);
    let (delivered, misses) = (
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let mut share = None;
    let mut place = Box::<State>::new_zeroed();
    // SAFETY: the test's words, reached by nothing but the state, which is dropped before them.
    let state = unsafe {
        over_lent(
            &mut place,
            &mut share,
            span,
            Overflow::EvictOldest,
            &delivered,
            &misses,
        )
    };
    run(state, &delivered, &misses);
    // SAFETY: the state was written in the place above, and is dropped once, here.
    unsafe { place.assume_init_drop() };
}

/// A sample a full hold-back has no room for gives up the oldest hole alone: what follows that hole
/// goes on, and a later one waits on for the get that is out, which fills it. Turned red by every
/// hole given up at once (sn 3 told missed, and then dropped as late once it comes).
#[cfg(feature = "engine-host")]
#[test]
fn a_full_hold_back_gives_up_its_oldest_hole_alone() {
    full_of(3, &sequenced(0, 0), |state, delivered, misses| {
        assert!(state.ingest(sequenced(0, 0), true, NOW).is_none());
        let request = state
            .ingest(sequenced(2, 2), true, NOW)
            .expect("the gap is asked for");
        for sn in [4, 5] {
            assert!(state.ingest(sequenced(sn, 0), true, NOW).is_none());
        }
        assert_eq!(*delivered.lock().unwrap(), [0], "sn 2, 4 and 5 fill it");
        assert!(state.ingest(sequenced(6, 6), true, NOW).is_none());
        assert_eq!(*delivered.lock().unwrap(), [0, 2]);
        assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], 7, 1)]);
        let _ = state.ingest(sequenced(3, 3), false, NOW);
        assert!(state.finish_recovery(request.tag).is_none());
        assert_eq!(*delivered.lock().unwrap(), [0, 2, 3, 4, 5, 6]);
        assert_eq!(misses.lock().unwrap().len(), 1, "sn 1 alone was given up");
    });
}

/// A hole met while another publisher's samples fill the hold-back is asked for: the publisher that
/// holds the most gives up its oldest hole for the room. Turned red by the sample past the new hole
/// handed on at once, its hole told missed with nobody asked.
#[cfg(feature = "engine-host")]
#[test]
fn a_hole_met_while_another_publisher_fills_the_hold_back_is_asked_for() {
    let of = |eid, sn| from_publisher(eid, sn, vec![0]);
    full_of(3, &of(7, 0), |state, delivered, misses| {
        assert!(state.ingest(of(8, 10), true, NOW).is_none());
        assert!(state.ingest(of(7, 0), true, NOW).is_none());
        for sn in 2..5 {
            let _ = state.ingest(of(7, sn), true, NOW);
        }
        assert_eq!(*delivered.lock().unwrap(), [10, 0]);
        let request = state
            .ingest(of(8, 12), true, NOW)
            .expect("the hole is asked for");
        assert_eq!(
            (request.source, request.from_sn),
            (src(&[0x02], 8), Some(11))
        );
        assert_eq!(*delivered.lock().unwrap(), [10, 0, 2, 3, 4]);
        assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], 7, 1)]);
        let _ = state.ingest(of(8, 11), false, NOW);
        assert!(state.finish_recovery(request.tag).is_none());
        assert_eq!(*delivered.lock().unwrap(), [10, 0, 2, 3, 4, 11, 12]);
        assert_eq!(misses.lock().unwrap().len(), 1);
    });
}

/// A sample longer than the whole hold-back goes on past its hole, told, and no other publisher
/// gives up a wait for it. Turned red by the others' waits given up, whose room never holds it.
#[cfg(feature = "engine-host")]
#[test]
fn a_sample_longer_than_the_hold_back_gives_up_no_other_publishers_wait() {
    let of = |eid, sn| from_publisher(eid, sn, vec![0]);
    let long = bytes_of_records(3, &of(7, 0).record());
    full_of(3, &of(7, 0), |state, delivered, misses| {
        for (eid, sn) in [(8, 10), (7, 0), (7, 2)] {
            let _ = state.ingest(of(eid, sn), true, NOW);
        }
        let _ = state.ingest(from_publisher(8, 12, vec![0; long]), true, NOW);
        assert_eq!(*delivered.lock().unwrap(), [10, 0, 12]);
        assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], 8, 1)]);
        let _ = state.ingest(of(7, 1), false, NOW);
        assert_eq!(*delivered.lock().unwrap(), [10, 0, 12, 1, 2]);
    });
}

/// The rows of the publishers past the first ones lie in the hold-back, which has that much less for
/// samples: one longer than the rest goes on past its hole, told, and no other publisher gives up a
/// wait for it, while the same sample with no such rows is held once the other gave up its wait.
/// Turned red by the rows' bytes counted as room a wait given up would leave.
#[cfg(feature = "engine-host")]
#[test]
fn a_sample_the_rows_leave_no_room_for_gives_up_no_other_publishers_wait() {
    const RECORDS: usize = 200;
    let of = |eid, sn| from_publisher(eid, sn, vec![0]);
    // Held in the whole hold-back, and by a record less nowhere.
    let long = (RECORDS - 1) * block_holding(&of(7, 0).record());
    let own_rows = u32::try_from(sources::OWN_ROWS).expect("a few rows");
    for (publishers, went, missed) in [(own_rows, 2, 7), (own_rows + 1, 12, 8)] {
        full_of(RECORDS, &of(7, 0), |state, delivered, misses| {
            let _ = state.ingest(of(7, 0), true, NOW);
            for eid in 8..7 + publishers {
                let _ = state.ingest(of(eid, 10), true, NOW);
            }
            let _ = state.ingest(of(7, 2), true, NOW);
            let met = delivered.lock().unwrap().len();
            assert_eq!(met, publishers as usize, "CONTROL: one each, sn 2 held");
            let _ = state.ingest(from_publisher(8, 12, vec![0; long]), true, NOW);
            assert_eq!(delivered.lock().unwrap()[met..], [went], "{publishers}");
            assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], missed, 1)]);
        });
    }
}

/// A history longer than the hold-back is handed on whole, beside a live sample that came before
/// it: an answer the full hold-back has no room for goes on after what comes before it, and the
/// live one waits on. Turned red by the live one handed on for the room, which drops the rest of the
/// answer as late.
#[cfg(feature = "engine-host")]
#[test]
fn a_history_longer_than_the_hold_back_goes_on_whole_beside_a_live_sample() {
    full_of(3, &sequenced(0, 0), |state, delivered, misses| {
        state.every.out = 1;
        let request = state
            .ingest(sequenced(9, 9), true, NOW)
            .expect("the held sample's source is asked for");
        for sn in 1..9 {
            assert!(state.ingest(sequenced(sn, 0), false, NOW).is_none());
        }
        state.finish_history();
        assert!(state.finish_recovery(request.tag).is_none());
        assert_eq!(*delivered.lock().unwrap(), [1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert!(misses.lock().unwrap().is_empty());
    });
}

/// An answer a full hold-back has no room for, which comes before all its publisher has held, goes
/// on past the hole the answer left, told, and what is held waits on. Turned red by what is held
/// handed on for the room, which drops the answer as late.
#[cfg(feature = "engine-host")]
#[test]
fn an_answer_before_all_that_a_full_hold_back_holds_goes_on() {
    full_of(2, &sequenced(0, 0), |state, delivered, misses| {
        assert!(state.ingest(sequenced(0, 0), true, NOW).is_none());
        let request = state
            .ingest(sequenced(6, 6), true, NOW)
            .expect("the gap is asked for");
        assert!(state.ingest(sequenced(7, 7), true, NOW).is_none());
        for sn in 3..6 {
            let _ = state.ingest(sequenced(sn, 0), false, NOW);
        }
        assert!(state.finish_recovery(request.tag).is_none());
        assert_eq!(*delivered.lock().unwrap(), [0, 3, 4, 5, 6, 7]);
        assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], 7, 2)]);
    });
}

/// A subscriber that recovers no hole, whose history's depth handed its first samples on while the
/// history is out, hands on what it still holds before a later live sample. Turned red by the live one
/// handed on at once, which leaves the held one behind it, never handed on.
#[cfg(feature = "advanced-history")]
#[test]
fn what_a_bounded_history_still_holds_goes_on_before_a_later_live_sample() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let misses = Arc::new(Mutex::new(Vec::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        recording_miss_handlers(Arc::clone(&misses)),
        false,
        1,
        2,
    );
    for sn in [10, 20, 21] {
        assert!(state
            .ingest(sequenced(u32::from(sn), sn), true, NOW)
            .is_none());
    }
    state.finish_history();
    assert_eq!(*delivered.lock().unwrap(), [10, 20, 21]);
    assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], 7, 9)]);
}

/// An answer that comes before the first sample handed on of its publisher, which the history's depth
/// let go while the history was out, is told missed with what lies between, once: one told already,
/// one handed on, and a late live sample are not. Turned red by the answer dropped with no word.
#[cfg(feature = "advanced-history")]
#[test]
fn an_answer_before_the_first_handed_on_is_told_missed() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let misses = Arc::new(Mutex::new(Vec::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        recording_miss_handlers(Arc::clone(&misses)),
        false,
        1,
        2,
    );
    for sn in [10, 11] {
        let _ = state.ingest(sequenced(u32::from(sn), sn), true, NOW);
    }
    assert_eq!(*delivered.lock().unwrap(), [10, 11], "the depth is passed");
    for (sn, live) in [
        (6, true),
        (7, false),
        (8, false),
        (7, false),
        (10, false),
        (5, false),
    ] {
        let _ = state.ingest(sequenced(u32::from(sn), sn), live, NOW);
    }
    state.finish_history();
    assert_eq!(*delivered.lock().unwrap(), [10, 11]);
    let told = [3, 2].map(|nb| miss_of(&[0x02], 7, nb));
    assert_eq!(*misses.lock().unwrap(), told, "7 to 9, then 5 and 6");
}

/// Live samples that fill the hold-back behind the first of their publisher's history leave that history
/// whole: the newest but the last go for the room, brought back where the answer holds them and told by
/// their numbers where it does not, whether it came whole or was cut short, recovery on or off. Turned red
/// by the oldest live one handed on for the room, which drops the history behind it.
#[cfg(feature = "engine-host")]
#[test]
fn a_history_is_handed_on_whole_though_live_samples_fill_the_hold_back() {
    let cases: [(core::ops::Range<u32>, &[u32], &[u32]); 3] = [
        (7..16, &[7, 8, 9, 10, 11, 12, 13, 14, 15], &[]),
        (7..13, &[7, 8, 9, 10, 11, 12, 15], &[2]),
        (7..9, &[7, 8, 10, 11, 15], &[1, 3]),
    ];
    for (answered, handed, missed) in cases {
        for recovers in [false, true] {
            full_of(3, &sequenced(0, 0), |state, delivered, misses| {
                state.every.out = 1;
                state.retransmission = recovers;
                let _ = state.ingest(sequenced(answered.start, 0), false, NOW);
                let mut asked = None;
                for sn in 10..16 {
                    asked = asked.or(state.ingest(sequenced(sn, 0), true, NOW));
                }
                assert_eq!(*delivered.lock().unwrap(), handed[..1], "{answered:?}");
                for sn in answered.clone().skip(1) {
                    let _ = state.ingest(sequenced(sn, 0), false, NOW);
                }
                state.finish_history();
                end_each(state, asked);
                // Asked for again, and the cache has no more than it answered.
                while let Some(request) = state.next_hole(&mut 0) {
                    end_each(state, Some(request));
                }
                assert_eq!(*delivered.lock().unwrap(), handed, "{answered:?}");
                let told: Vec<u32> = misses.lock().unwrap().iter().map(Miss::nb).collect();
                assert_eq!(told, missed, "{answered:?}, recovers {recovers}");
            });
        }
    }
}

/// What a full hold-back let go of while a history was out is asked for by the number of the first as
/// that history ends, where the subscriber recovers, and none of it is told missed once it comes. Turned
/// red by a hole the history's end tells.
#[cfg(feature = "engine-host")]
#[test]
fn what_went_for_room_while_a_history_was_out_is_recovered() {
    full_of(3, &sequenced(0, 0), |state, delivered, misses| {
        state.every.out = 1;
        let _ = state.ingest(sequenced(7, 0), false, NOW);
        let asked = (10..16).fold(None, |asked, sn| {
            asked.or(state.ingest(sequenced(sn, 0), true, NOW))
        });
        for sn in 8..13 {
            let _ = state.ingest(sequenced(sn, 0), false, NOW);
        }
        state.finish_history();
        let request = state
            .finish_recovery(asked.expect("a held sample's source is asked for").tag)
            .expect("the hole is asked for");
        assert_eq!(request.from_sn, Some(13));
        for sn in 13..15 {
            let _ = state.ingest(sequenced(sn, 0), false, NOW);
        }
        assert!(state.finish_recovery(request.tag).is_none());
        assert_eq!(*delivered.lock().unwrap(), (7..16).collect::<Vec<_>>());
        assert!(misses.lock().unwrap().is_empty());
    });
}

/// What a machine hands on from here on, each by its publisher's entity and its number, or by none and
/// its time.
#[cfg(feature = "engine-host")]
fn heard_of(state: &mut State) -> Told<(u32, u64)> {
    let heard = Told::default();
    let into = Arc::clone(&heard);
    state.on_sample = OnSample::boxed_mut(owned_samples(Box::new(move |s: Sample| {
        let at = match (&s.source_info, &s.timestamp) {
            (Some(info), _) => (info.source_id().eid(), u64::from(info.sn())),
            (None, stamp) => (0, stamp.as_ref().expect("a timestamped sample").time),
        };
        into.lock().unwrap().push(at);
    })));
    heard
}

/// The numbers `heard` holds of the publisher `eid`, in the order they were handed on.
#[cfg(feature = "engine-host")]
fn heard_from(heard: &Told<(u32, u64)>, eid: u32) -> Vec<u64> {
    let heard = heard.lock().unwrap();
    heard
        .iter()
        .filter(|at| at.0 == eid)
        .map(|at| at.1)
        .collect()
}

/// Of four publishers whose histories began to come, one of whose samples is long, each is handed on from its
/// history's first sample to its last live one, in order, all that lie between counted once, handed on or
/// told missed; and the long one takes no more of the hold-back than the others leave it. Turned red by
/// one publisher let go of for the others' room, or by the room taken by how many each holds.
#[cfg(feature = "engine-host")]
#[test]
fn a_publisher_of_long_samples_takes_no_others_history() {
    const PUT: u32 = 60;
    let of = |eid, sn| from_publisher(eid, sn, vec![0; if eid == 10 { 600 } else { 1 }]);
    full_of(48, &of(7, 0), |state, _, misses| {
        state.every.out = 1;
        state.retransmission = false;
        let heard = heard_of(state);
        for eid in 7..=10 {
            let _ = state.ingest(of(eid, 0), false, NOW);
        }
        for sn in 10..PUT {
            for eid in 7..=10 {
                let _ = state.ingest(of(eid, sn), true, NOW);
            }
        }
        for eid in 7..=10 {
            assert_eq!(heard_from(&heard, eid), [0], "each waits");
        }
        let holds = |state: &State, eid| seq(state, &src(&[0x02], eid)).held.len();
        assert!(holds(state, 10) >= 2, "its first and its last");
        for eid in 7..10 {
            assert!(holds(state, eid) > 2 * holds(state, 10), "{eid}");
        }
        for eid in 7..=10 {
            for sn in 1..30 {
                let _ = state.ingest(of(eid, sn), false, NOW);
            }
        }
        state.finish_history();
        // Each is asked for what went, of a cache that has no more than it answered.
        while let Some(request) = state.next_hole(&mut 0) {
            end_each(state, Some(request));
        }
        for eid in 7..=10 {
            let handed = heard_from(&heard, eid);
            assert!(handed.is_sorted_by(|one, next| one < next), "{eid}");
            assert_eq!(handed[..30], (0..30).collect::<Vec<_>>(), "{eid}");
            assert_eq!(handed.last(), Some(&u64::from(PUT - 1)), "{eid}");
            let misses = misses.lock().unwrap();
            let of_it = misses.iter().filter(|miss| miss.source().eid() == eid);
            let missed: u32 = of_it.map(Miss::nb).sum();
            assert_eq!(handed.len() as u32 + missed, PUT, "{eid}");
        }
    });
}

/// What a source whose node answered makes room for is not the oldest of one that waits still for its own
/// node: what that holds goes on after its history, however full the hold-back is. The CONTROL is that
/// the one whose node was heard goes on. Turned red by a room made as if no source waited, for the one
/// that makes it does not.
#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
#[test]
fn a_source_whose_node_was_heard_takes_no_room_of_one_that_waits_for_its_own() {
    let of = |sn| {
        let mut sample = from_publisher(7, sn, vec![0]);
        sample.source_info = Some(SourceInfo::new(&[0x03], 7, sn));
        sample
    };
    full_of(4, &of(0), |state, _, _| {
        state.every.out = 1;
        let heard = heard_of(state);
        let own = state.ingest(of(10), true, NOW).expect("asked for").tag;
        assert!(state.finish_recovery(own).is_none());
        assert!(heard_from(&heard, 7).is_empty(), "CONTROL: it waits");
        let run = state.node_answered(own);
        let _ = state.run_here(run, None);
        assert_eq!(heard_from(&heard, 7), [10], "CONTROL: its node was heard");
        let _ = state.ingest(timestamped(100, 0), false, NOW);
        for time in [500, 600] {
            let _ = state.ingest(timestamped(time, 0), true, NOW);
        }
        for sn in 12..16 {
            let _ = state.ingest(of(sn), true, NOW);
        }
        for time in [200, 300] {
            let _ = state.ingest(timestamped(time, 0), false, NOW);
        }
        state.finish_history();
        let timed = heard_from(&heard, 0);
        assert_eq!(timed[..3], [100, 200, 300], "of {timed:?}");
    });
}

/// A sample longer than the whole hold-back, the last of its publisher while its history is out, and the
/// samples of more publishers than the hold-back has records for, go on at once, and what the history
/// then brings of before them is told missed: each put is handed on or told. Turned red by one dropped
/// with no word.
#[cfg(feature = "engine-host")]
#[test]
fn what_no_room_can_be_made_for_goes_on_and_its_history_is_told() {
    let of = |eid, sn| from_publisher(eid, sn, vec![0]);
    let long = bytes_of_records(4, &of(7, 0).record());
    for publishers in [1, 7] {
        full_of(4, &of(7, 0), |state, _, misses| {
            state.every.out = 1;
            state.retransmission = false;
            let heard = heard_of(state);
            let eids = 7..7 + publishers;
            for sn in 5..8 {
                for eid in eids.clone() {
                    let _ = state.ingest(of(eid, sn), true, NOW);
                }
            }
            for eid in eids.clone() {
                let _ = state.ingest(from_publisher(eid, 8, vec![0; long]), true, NOW);
            }
            for eid in eids.clone() {
                for sn in 3..9 {
                    let _ = state.ingest(of(eid, sn), false, NOW);
                }
            }
            state.finish_history();
            for eid in eids {
                let handed = heard_from(&heard, eid);
                assert!(handed.is_sorted_by(|one, next| one < next), "{eid}");
                assert_eq!(handed.last(), Some(&8), "{eid}");
                let misses = misses.lock().unwrap();
                let of_it = misses.iter().filter(|miss| miss.source().eid() == eid);
                let missed: u32 = of_it.map(Miss::nb).sum();
                assert_eq!(handed.len() as u32 + missed, 6, "{eid} of {publishers}");
            }
        });
    }
}

/// The gets that ask the one publisher of a test for what followed are answered by a cache that keeps its
/// samples from `kept` on, each with those put by the time it was asked, `put` of them at first: `live`,
/// handed how many were asked before, brings more before the answer begins and says how many are put.
/// How many are asked until none is, `first` among them where one is out already.
#[cfg(feature = "engine-host")]
fn asked_for_what_followed(
    state: &mut State,
    first: Option<RecoveryRequest>,
    kept: u32,
    mut put: u32,
    mut live: impl FnMut(&mut State, u32) -> u32,
) -> u32 {
    let mut asked = 0;
    let mut next = first.or_else(|| state.next_hole(&mut 0));
    while let Some(request) = next {
        assert_eq!(request.to_sn, None, "all that followed");
        let had = put;
        put = live(state, asked);
        for sn in request.from_sn.unwrap_or(0).max(kept)..had {
            let _ = state.ingest(sequenced(sn, 0), false, NOW);
        }
        asked += 1;
        assert!(asked < 100, "asked without end");
        next = state.finish_recovery(request.tag);
    }
    asked
}

/// The numbered samples a full hold-back let go of or refused while the history was out are asked for as
/// it ends, by a subscriber that recovers no hole as by one that does, again for those let go of while a
/// get is out, until none was: each put is handed on once and in order, and what the cache keeps no more
/// is told missed, alone. The CONTROL is that a history with room asks for nothing. Turned red by a hole
/// the history's end tells, by one asked for where nothing was let go of, by one told while its answer is
/// on its way, or by samples refused with nothing held behind them.
#[cfg(feature = "engine-host")]
#[test]
fn numbered_samples_let_go_of_are_asked_for_until_none_is() {
    const HISTORY: u32 = 5;
    const LIVE: u32 = 30;
    for overflow in [Overflow::EvictOldest, Overflow::RefuseNew] {
        for (kept, room, rounds) in [(0, 4, 3), (0, 2, 3), (20, 4, 0), (0, 64, 0)] {
            for recovers in [false, true] {
                let of = format!("{overflow:?}, {kept}, {room}, {rounds}, {recovers}");
                full_of(room, &sequenced(0, 0), |state, _, misses| {
                    state.every.out = 1;
                    (state.overflow, state.retransmission) = (overflow, recovers);
                    let heard = heard_of(state);
                    // Of what the cache held as it was asked, the first before any live one.
                    let _ = state.ingest(sequenced(0, 0), false, NOW);
                    let mut early = None;
                    for sn in HISTORY..LIVE {
                        let asks = state.ingest(sequenced(sn, 0), true, NOW);
                        early = early.or(asks);
                    }
                    for sn in 1..HISTORY {
                        let _ = state.ingest(sequenced(sn, 0), false, NOW);
                    }
                    state.finish_history();
                    let mut put = LIVE;
                    // What a recovering subscriber asked as the live ones came is answered as the rest.
                    let out = u32::from(early.is_some());
                    let asked = asked_for_what_followed(state, early, kept, put, |state, asked| {
                        if asked < rounds {
                            // A run of live ones the room has no place for, before the answer begins.
                            for sn in put..put + 10 {
                                let _ = state.ingest(sequenced(sn, 0), true, NOW);
                            }
                            put += 10;
                        }
                        put
                    });
                    let heard = heard_from(&heard, 7);
                    let missed: u32 = misses.lock().unwrap().iter().map(Miss::nb).sum();
                    if room == 64 {
                        assert_eq!(asked, out, "CONTROL: {of}");
                    } else {
                        assert!(asked > rounds, "{of}: {asked}");
                    }
                    assert!(heard.is_sorted_by(|one, next| one < next), "{of}");
                    assert_eq!(heard.last(), Some(&u64::from(put - 1)), "{of}");
                    assert_eq!(heard.len() as u32 + missed, put, "{of}: {missed} missed");
                    // What is held stays under the second, so the answer behind it is refused too.
                    let gone = match overflow {
                        _ if room == 64 => 0,
                        Overflow::EvictOldest => kept.saturating_sub(HISTORY),
                        Overflow::RefuseNew => kept.saturating_sub(1),
                    };
                    assert!(missed <= gone, "{of}: {missed} missed, {gone} gone");
                });
            }
        }
    }
}

/// A source whose cache is gone is asked once more for each run of samples let go of and no more: what
/// went is told missed by the number of the next sample, held or still to come. Turned red by a get asked
/// for ever, or by a source that waits on after one answered with nothing.
#[cfg(feature = "engine-host")]
#[test]
fn samples_let_go_of_and_gone_are_told_missed() {
    for overflow in [Overflow::EvictOldest, Overflow::RefuseNew] {
        full_of(1, &sequenced(0, 0), |state, _, misses| {
            state.every.out = 1;
            (state.overflow, state.retransmission) = (overflow, false);
            let heard = heard_of(state);
            let _ = state.ingest(sequenced(0, 0), false, NOW);
            for sn in 1..6 {
                let _ = state.ingest(sequenced(sn, 0), true, NOW);
            }
            state.finish_history();
            let asked = asked_for_what_followed(state, None, u32::MAX, 0, |_, _| 0);
            assert!(asked <= 1, "{overflow:?}: {asked}");
            let _ = state.ingest(sequenced(9, 0), true, NOW);
            let heard = heard_from(&heard, 7);
            assert_eq!(heard.last(), Some(&9), "{overflow:?}: it goes on");
            let missed: u32 = misses.lock().unwrap().iter().map(Miss::nb).sum();
            assert_eq!(heard.len() as u32 + missed, 10, "{overflow:?}");
        });
    }
}

/// Samples of no number that go for the room while their history is out are counted lost as it ends,
/// each once whether it went as it came live, as an answer or as both, where no host asks for them again.
/// Turned red by the oldest handed on for the room, which drops the history behind it with no word, by an
/// answer's counted beside its live one, or by none counted.
#[cfg(feature = "engine-host")]
#[test]
fn samples_of_no_number_that_went_for_room_are_counted_once() {
    full_of(2, &timestamped(0, 0), |state, _, _| {
        state.every.out = 1;
        let heard = heard_of(state);
        let _ = state.ingest(timestamped(50, 0), false, NOW);
        for time in [100, 200, 300, 400, 500, 600] {
            let _ = state.ingest(timestamped(time, 0), true, NOW);
        }
        assert!(heard_from(&heard, 0).len() <= 1, "each waits");
        for time in [100, 200, 300] {
            let _ = state.ingest(timestamped(time, 0), false, NOW);
        }
        assert_eq!(state.unattributed_losses(), 0, "an answer may bring more");
        state.finish_history();
        let heard = heard_from(&heard, 0);
        assert_eq!((heard.first(), heard.last()), (Some(&50), Some(&600)));
        let lost = state.unattributed_losses();
        assert_eq!(heard.len() as u64 + lost, 7, "{heard:?} and {lost}");
    });
}

/// Samples another session stamped that go for the room while the history of the node their link reaches is
/// out are each handed on or counted lost, once, none in silence. Turned red by one of them in neither.
#[cfg(feature = "engine-host")]
#[test]
fn samples_stamped_by_another_that_went_for_room_beside_their_node_are_counted_once() {
    const NODE: [u8; 1] = [0x77];
    for (own, began) in [(true, true), (true, false), (false, true), (false, false)] {
        full_of(6, &timestamped(0, 0), |state, _, _| {
            let heard = heard_of(state);
            let node = wz_session_core::sample::TimestampZid::new(&NODE).expect("an id");
            let tag = (state.late_source(&SourceKey::Timestamped(node), NOW)).expect("a row");
            let put = |state: &mut State, time, came| {
                let mut sample = timestamped(time, 0);
                if own {
                    sample.timestamp = wz_session_core::sample::TimestampHint::new(time, &NODE);
                }
                let record = (sample.record()).stating_link_peer(Some(NODE.into()));
                let _ = state.step_here(Delivery(&record), came, NOW);
            };
            let lives: [u64; 12] = core::array::from_fn(|nth| 100 * (nth as u64 + 1));
            put(state, lives[0], Came::Live);
            assert!(heard_from(&heard, 0).is_empty(), "{began}: it waits");
            if began {
                put(state, 50, Came::Answer(0));
            }
            for time in &lives[1..] {
                put(state, *time, Came::Live);
            }
            if !began {
                put(state, 50, Came::Answer(0));
            }
            let mut run = state.recovery_ended(tag);
            loop {
                if let Some(mut drain) = run.then() {
                    state.drain_here(&mut drain);
                }
                let Some((tag, _)) = state.next_rest(true) else {
                    break;
                };
                run = state.recovery_ended(tag);
            }
            let heard = heard_from(&heard, 0);
            let first = if began { 50 } else { lives[0] };
            let lost = state.unattributed_losses();
            let case = format!("own {own}, {began}: {heard:?} and {lost}");
            assert_eq!(heard.len() as u64 + lost, 13, "{case}");
            let ends = (heard.first(), heard.last());
            assert_eq!(ends, (Some(&first), Some(&1200)), "{case}");
        });
    }
}

/// End the history of `state` as an engine's host does: each time its samples of no number are asked for
/// again `answer` is handed the state and how often they were before, and answers. How often in all.
#[cfg(feature = "engine-host")]
fn asked_for_the_rest(state: &mut State, mut answer: impl FnMut(&mut State, u64)) -> u64 {
    let mut run = state.ended_beside_others();
    let mut asked = 0;
    loop {
        if let Some(mut drain) = run.then() {
            state.drain_here(&mut drain);
        }
        let Some((tag, source)) = state.next_rest(true) else {
            return asked;
        };
        if source.is_some() {
            answer(state, asked);
            asked += 1;
            assert!(asked < 1000, "asked without end");
        }
        run = state.recovery_ended(tag);
    }
}

/// The histories of three publishers of one node whose samples have no number, each longer than all the
/// hold-back has room for, are handed on whole beside what they put meanwhile, each once and each
/// publisher's in order: what went for the room is asked for until it is in. Turned red by a sample
/// handed on ahead of an older one of its publisher, or by a history not asked for again.
#[cfg(feature = "engine-host")]
#[test]
fn histories_longer_than_the_hold_back_are_whole_for_every_publisher_of_a_node() {
    const PUT: u64 = 40;
    let time = |publisher: u64, nth: u64| 10 * nth + publisher + 1;
    // The caches one after another, each from its oldest on.
    let answer = |state: &mut State, put: u64| {
        for publisher in 0..3 {
            for nth in 0..put {
                let _ = state.ingest(timestamped(time(publisher, nth), 0), false, NOW);
            }
        }
    };
    let live = |state: &mut State, nth: u64| {
        for publisher in 0..3 {
            let _ = state.ingest(timestamped(time(publisher, nth), 0), true, NOW);
        }
    };
    for overflow in [Overflow::EvictOldest, Overflow::RefuseNew] {
        for depth in [usize::MAX, 4, 1] {
            full_of(8, &timestamped(0, 0), |state, _, _| {
                state.every.out = 1;
                (state.overflow, state.max_history_depth) = (overflow, depth);
                let heard = heard_of(state);
                let _ = state.ingest(timestamped(time(0, 0), 0), false, NOW);
                for nth in PUT - 10..PUT {
                    live(state, nth);
                }
                assert!(heard_from(&heard, 0).len() <= 1, "each waits, {depth}");
                answer(state, PUT);
                let mut put = PUT;
                let asked = asked_for_the_rest(state, |state, asked| {
                    if asked < 3 {
                        live(state, put);
                        put += 1;
                    }
                    answer(state, put);
                });
                each_publisher_heard_whole(&heard_from(&heard, 0), 3, put, time);
                assert_eq!(state.unattributed_losses(), 0);
                assert!(asked <= 3 * put / 4, "{asked}");
                let _ = state.ingest(timestamped(time(0, put), 0), true, NOW);
                assert_eq!(
                    heard.lock().unwrap().len() as u64,
                    3 * put + 1,
                    "none waits"
                );
            });
        }
    }
}

/// `sample` as the publisher `publisher` of its node puts it, on a key of its own.
#[cfg(feature = "engine-host")]
fn on_key(publisher: u64, mut sample: Sample) -> Sample {
    sample.keyexpr = alloc::format!("demo/data/{publisher}");
    sample
}

/// Whether `heard` is each of `put` samples of each of `publishers`, once and in its publisher's order.
#[cfg(feature = "engine-host")]
#[track_caller]
fn each_publisher_heard_whole(
    heard: &[u64],
    publishers: u64,
    put: u64,
    time: impl Fn(u64, u64) -> u64,
) {
    for publisher in 0..publishers {
        let whole: Vec<u64> = (0..put).map(|nth| time(publisher, nth)).collect();
        let of: Vec<u64> = (heard.iter().copied())
            .filter(|heard| whole.contains(heard))
            .collect();
        assert_eq!(of, whole, "publisher {publisher}");
    }
    assert_eq!(heard.len() as u64, publishers * put, "none beside them");
}

/// Histories of one node with no number, longer than the hold-back, are asked for once: what the
/// caches answer goes on for the room as it comes, and an answer that brings it again, by a get that
/// was out beside the first or by one asked as the first was cut short, hands on none of it twice and
/// the rest whole, though all of the node's publishers put on one key. Where the answers name no entity
/// two gets at once hand on nothing for the room, which is asked for again, and what one asked after a
/// cut brings of two publishers is told where it is not known. Live samples wait till the last answer is
/// in. Turned red by a history asked for again with no live sample let go of, by a sample that is not
/// noted or not looked for by who answered it, by one dropped with no word, or by a live one handed on
/// ahead of the answers.
#[cfg(feature = "engine-host")]
#[test]
fn histories_go_on_as_they_come_once_the_hold_back_is_full() {
    const PUT: u64 = 400;
    let time = |publisher: u64, nth: u64| 10 * nth + publisher + 1;
    let long = |time: u64| {
        let mut sample = timestamped(time, 0);
        sample.payload = Sample::new_put("demo/data", vec![7; 1000]).payload;
        sample
    };
    // The caches one after another, from the sample `from` to `to` of what they answer in all.
    let answer = |state: &mut State, publishers: u64, names: bool, from: u64, to: u64| {
        for at in from..to.min(publishers * PUT) {
            let by = if names { 1 + (at / PUT) as u32 } else { 0 };
            state.ingest_answer(long(time(at / PUT, at % PUT)), (&[0x02], by), NOW);
        }
    };
    for overflow in [Overflow::EvictOldest, Overflow::RefuseNew] {
        for (publishers, names) in [(1, true), (2, true), (3, true), (1, false), (3, false)] {
            let all = publishers * PUT;
            type Gets = fn(&mut State, &dyn Fn(&mut State, u64, u64), u64);
            let gets: [(&str, Gets); 3] = [
                ("one get", |state, answer, all| answer(state, 0, all)),
                ("two gets at once", |state, answer, all| {
                    state.every.out += 1;
                    state.note_get();
                    for at in 0..all {
                        answer(state, at, at + 1);
                        if at >= all / 4 {
                            answer(state, at - all / 4, at - all / 4 + 1);
                        }
                    }
                    let _ = state.ended_beside_others();
                    answer(state, all - all / 4, all);
                }),
                ("cut short and asked again", |state, answer, all| {
                    answer(state, 0, all * 2 / 3);
                    state.every.out += 1;
                    state.note_get();
                    let _ = state.ended_beside_others();
                    answer(state, 0, all);
                }),
            ];
            for (named, gets) in gets {
                for live in [0, 10] {
                    let named = format!(
                        "{overflow:?}, {publishers} publishers {names}, {named}, {live} live"
                    );
                    let keeps_all = !names && named.contains("two gets");
                    let unsure = !names && publishers != 1 && named.contains("cut short");
                    full_of(64, &long(0), |state, _, _| {
                        state.every.out = 1;
                        state.note_get();
                        state.overflow = overflow;
                        let heard = heard_of(state);
                        for nth in PUT - live..PUT {
                            let _ = state.ingest(long(time(0, nth)), true, NOW);
                        }
                        let answer = |state: &mut State, from, to| {
                            answer(state, publishers, names, from, to);
                        };
                        gets(state, &answer, all);
                        let early = heard_from(&heard, 0);
                        let least = if keeps_all { 0 } else { all / 2 };
                        assert!(early.len() as u64 >= least, "{named}: {}", early.len());
                        let waits = time(0, PUT - live);
                        assert!(live == 0 || early.iter().all(|&at| at < waits), "{named}");
                        let asked = asked_for_the_rest(state, |state, _| answer(state, 0, all));
                        if keeps_all {
                            assert!((1..=all / 50).contains(&asked), "{named}: {asked}");
                        } else {
                            assert_eq!(asked, 0, "{named}");
                        }
                        if unsure {
                            let heard = heard_from(&heard, 0);
                            let whole = heard.len() as u64 == all;
                            assert!(whole || state.unattributed_losses() == 1, "{named}");
                            return;
                        }
                        each_publisher_heard_whole(&heard_from(&heard, 0), publishers, PUT, time);
                        assert_eq!(state.unattributed_losses(), 0, "{named}");
                        let _ = state.ingest(long(time(0, PUT - 1)), true, NOW);
                        assert_eq!(heard.lock().unwrap().len() as u64, all, "{named}: a repeat");
                        let _ = state.ingest(long(time(0, PUT)), true, NOW);
                        assert_eq!(heard.lock().unwrap().len() as u64, all + 1, "{named}");
                    });
                }
            }
        }
    }
}

/// A history of as many publishers as there is no room to note, each on a key of its own, is asked for
/// once and goes on as it comes. A second get beside it asks for what went for the room as many times as
/// that holds it, and not once for each sample; a cut one, which brings again what is not known, tells
/// so. Turned red by a wait for the room of a note that comes never, by a sample dropped with no word, or by
/// one handed on twice.
#[cfg(feature = "engine-host")]
#[test]
fn a_history_of_more_keys_than_can_be_noted_is_asked_for_by_the_room_it_takes() {
    const PUBLISHERS: u64 = 65_536;
    let of = |publisher: u64| {
        let mut sample = on_key(publisher, timestamped(publisher + 1, 0));
        // The last takes the room of many, and is kept for being the last.
        let long = if publisher + 1 == PUBLISHERS {
            1000
        } else {
            16
        };
        sample.payload = Sample::new_put("demo/data", vec![7; long]).payload;
        sample
    };
    let answer = |state: &mut State, publisher: u64| {
        state.ingest_answer(of(publisher), (&[0x02], 1 + publisher as u32), NOW);
    };
    let answers = |state: &mut State, _| (0..PUBLISHERS).for_each(|one| answer(state, one));
    // As many as 1 MiB holds.
    let records = (1 << 20) / 96;
    for (gets, most) in [("one", 0), ("two at once", 6), ("cut", 6)] {
        full_of(records, &of(0), |state, _, _| {
            state.every.out = 1;
            state.note_get();
            let heard = heard_of(state);
            match gets {
                "one" => answers(state, 0),
                "two at once" => {
                    state.every.out += 1;
                    state.note_get();
                    for publisher in 0..PUBLISHERS {
                        answer(state, publisher);
                        answer(state, publisher);
                    }
                    let _ = state.ended_beside_others();
                }
                _ => {
                    (0..PUBLISHERS * 3 / 4).for_each(|one| answer(state, one));
                    state.every.out += 1;
                    state.note_get();
                    let _ = state.ended_beside_others();
                    answers(state, 0);
                }
            }
            let asked = asked_for_the_rest(state, answers);
            assert!(asked <= most, "{gets}: {asked}");
            assert_eq!(asked == 0, most == 0, "{gets}: {asked}");
            let mut heard = heard_from(&heard, 0);
            heard.sort_unstable();
            assert!(
                heard.windows(2).all(|two| two[0] != two[1]),
                "{gets}: none twice"
            );
            let told = state.unattributed_losses();
            assert!(
                told != 0 || heard.len() as u64 == PUBLISHERS,
                "{gets}: {}",
                heard.len()
            );
            assert!(told == 0 || gets != "one", "{gets}: {told}");
        });
    }
}

/// Of what went for the room that a cache holds no more, or no answer brings, each is counted lost once
/// and all else is handed on: where the cache kept its newest alone, where the get ends with no answer,
/// and where one ends before the last of its samples. Turned red by a get asked again without end, by one
/// not asked after an answer that brought some, or by what is held left behind as it ends.
#[cfg(feature = "engine-host")]
#[test]
fn what_no_answer_brings_back_is_counted_lost_and_all_else_goes_on() {
    const PUT: u64 = 40;
    // The first of its history came before any live one.
    const FIRST: u64 = 5;
    let whole = (1..=PUT).map(|nth| nth * 10).collect::<Vec<u64>>();
    type Brings = fn(u64, u64) -> bool;
    let answers: [(&str, Brings); 3] = [
        ("the newest alone", |_, nth| nth > PUT - 15),
        ("no more", |_, _| false),
        ("cut short", |asked, nth| asked == 0 && nth < 20),
    ];
    for (named, brings) in answers {
        full_of(8, &timestamped(0, 0), |state, _, _| {
            state.every.out = 1;
            let heard = heard_of(state);
            let _ = state.ingest(timestamped(FIRST, 0), false, NOW);
            for &time in &whole {
                let _ = state.ingest(timestamped(time, 0), true, NOW);
            }
            let asked = asked_for_the_rest(state, |state, asked| {
                for nth in (1..=PUT).filter(|&nth| brings(asked, nth)) {
                    let _ = state.ingest(timestamped(nth * 10, 0), false, NOW);
                }
            });
            let heard = heard_from(&heard, 0);
            assert!(heard.is_sorted_by(|one, next| one < next), "{named}");
            assert_eq!(heard.last(), Some(&(PUT * 10)), "{named}: the newest");
            let lost = state.unattributed_losses();
            assert_eq!(heard.first(), Some(&FIRST), "{named}: the oldest");
            assert_eq!(heard.len() as u64 + lost, PUT + 1, "{named}: asked {asked}");
            assert!(lost != 0 && asked <= 10, "{named}: {lost}, {asked}");
        });
    }
}

/// A sample of no number longer than all the hold-back has room for goes on in its place once those
/// before it did. Turned red by one handed on as it comes, ahead of what an answer is to bring, or never.
#[cfg(feature = "engine-host")]
#[test]
fn a_sample_no_hold_back_holds_goes_on_in_its_place_once_it_is_asked_for_again() {
    let of = |time| {
        let mut sample = timestamped(time, 0);
        if time == 300 {
            sample.payload = vec![0u8; 4096].into();
        }
        sample
    };
    full_of(4, &timestamped(0, 0), |state, _, _| {
        state.every.out = 1;
        let heard = heard_of(state);
        // The history begins to come.
        let _ = state.ingest(of(100), false, NOW);
        for time in [300, 400] {
            let _ = state.ingest(of(time), true, NOW);
        }
        let answer = |state: &mut State| {
            for time in [100, 200, 300, 400] {
                let _ = state.ingest(of(time), false, NOW);
            }
        };
        answer(state);
        assert!(heard.lock().unwrap().is_empty(), "each waits");
        let asked = asked_for_the_rest(state, |state, _| answer(state));
        assert_eq!(heard_from(&heard, 0), [100, 200, 300, 400]);
        assert_eq!((asked, state.unattributed_losses()), (1, 0));
    });
}

/// A sample put from inside the callback a history's end hands one publisher's samples on to waits for
/// what another publisher holds still, of either order. Turned red by it handed on at once, which drops
/// those it overtook with no word.
#[cfg(feature = "engine-host")]
#[test]
fn a_put_from_a_callback_waits_for_what_its_publisher_holds() {
    let of = |eid, sn| from_publisher(eid, sn, vec![0]);
    for recovers in [false, true] {
        full_of(16, &of(7, 0), |state, _, misses| {
            state.every.out = 1;
            state.retransmission = recovers;
            let heard = heard_of(state);
            for sn in 1..3 {
                for eid in [7, 8] {
                    let _ = state.ingest(of(eid, sn), false, NOW);
                }
                let _ = state.ingest(timestamped(u64::from(sn) * 100, 0), false, NOW);
            }
            state.close_global_history_slot();
            let mut drain = state.every_source_goes_on().then().expect("each goes on");
            let out = state.next_out(&mut drain).expect("the first one's first");
            // The first publisher's callback, from inside which the others put.
            let _ = state.ingest(of(8, 3), true, NOW);
            let _ = state.ingest(timestamped(300, 0), true, NOW);
            assert!(heard.lock().unwrap().is_empty(), "recovers {recovers}");
            state.held.expect("a hold-back").let_go(out.kept);
            state.drain_here(&mut drain);
            assert_eq!(heard_from(&heard, 7), [2]);
            assert_eq!(heard_from(&heard, 8), [1, 2, 3]);
            assert_eq!(heard_from(&heard, 0), [100, 200, 300]);
            assert!(misses.lock().unwrap().is_empty());
        });
    }
}

/// End the get `asked` with nothing more answered, and each one asked for what it left.
#[cfg(feature = "engine-host")]
fn end_each(state: &mut State, mut asked: Option<RecoveryRequest>) {
    while let Some(request) = asked {
        asked = state.finish_recovery(request.tag);
    }
}

/// A sample held back finds its place without a walk of what its source holds: eight times as many held
/// cost each no more than twice the records read, whichever order they come in: a history's behind live
/// ones that came before it, every live one ahead of the last, or all of them mixed. Each goes on once
/// and in its order. Turned red by a chain walked from its first record to a sample's place.
#[cfg(feature = "engine-host")]
#[test]
#[cfg_attr(
    miri,
    ignore = "thousands of samples; the tests above read the same bodies"
)]
fn a_held_sample_reads_no_more_records_as_its_source_holds_more() {
    use crate::advanced_cache::records::tests::TOUCHED;
    const LIVE_EVERY: u32 = 8;
    let read_by_each = |count: u32, order: &dyn Fn(u32) -> (u32, bool)| {
        let mut read = 0;
        full_of(
            count as usize + 1,
            &sequenced(0, 0),
            |state, delivered, misses| {
                state.every.out = 1;
                let before = TOUCHED.get();
                let mut asked = None;
                for at in 0..count {
                    let (sn, live) = order(at);
                    asked = asked.or(state.ingest(sequenced(sn, 0), live, NOW));
                }
                read = TOUCHED.get() - before;
                assert!(delivered.lock().unwrap().is_empty(), "CONTROL: all held");
                state.finish_history();
                end_each(state, asked);
                assert_eq!(*delivered.lock().unwrap(), (0..count).collect::<Vec<_>>());
                assert!(misses.lock().unwrap().is_empty());
            },
        );
        read / count as usize
    };
    let [few, many] = [512, 4_096];
    let beside_puts = |count: u32| {
        let answered = count - count / LIVE_EVERY;
        move |at: u32| match at % LIVE_EVERY {
            0 => (answered + at / LIVE_EVERY, true),
            _ => (at - at / LIVE_EVERY - 1, false),
        }
    };
    let backwards = |count: u32| move |at: u32| (count - 1 - at, true);
    // An odd number is prime to a power of two, so each number comes once.
    let mixed = |count: u32| move |at: u32| (at.wrapping_mul(0x9E37_79B1) % count, false);
    for (named, few, many) in [
        (
            "beside puts",
            read_by_each(few, &beside_puts(few)),
            read_by_each(many, &beside_puts(many)),
        ),
        (
            "backwards",
            read_by_each(few, &backwards(few)),
            read_by_each(many, &backwards(many)),
        ),
        (
            "mixed",
            read_by_each(few, &mixed(few)),
            read_by_each(many, &mixed(many)),
        ),
    ] {
        assert!(many <= 2 * few.max(8), "{named}: {few} {many}");
    }
}

/// A history cut short hands on what came of it, and what it did not bring before the first live sample
/// is told missed or asked for, never passed over. Turned red by a hole that goes with neither.
#[cfg(feature = "engine-host")]
#[test]
fn what_a_history_cut_short_did_not_bring_is_not_passed_over() {
    full_of(16, &sequenced(0, 0), |state, delivered, misses| {
        state.every.out = 1;
        let asked = state.ingest(sequenced(10, 0), true, NOW);
        for sn in 0..=5 {
            let _ = state.ingest(sequenced(sn, 0), false, NOW);
        }
        state.finish_history();
        end_each(state, asked);
        assert_eq!(*delivered.lock().unwrap(), [0, 1, 2, 3, 4, 5, 10]);
        assert_eq!(*misses.lock().unwrap(), [miss_of(&[0x02], 7, 4)]);
    });
}

/// A publisher whose history is on its way has its first samples waited for, and one the span has no
/// room for that comes before all that waits goes on at once, whatever the span does when full, with
/// what waits kept and handed on in its turn. Turned red by one refused, or by the later ones handed on
/// before it: either loses the publisher's oldest with no miss told.
#[cfg(feature = "engine-host")]
#[test]
fn a_first_sample_a_full_hold_back_has_no_room_for_goes_on_before_what_waits() {
    for overflow in [Overflow::EvictOldest, Overflow::RefuseNew] {
        let bytes = bytes_of_records(2, &sequenced(0, 0).record());
        let mut words = vec![u64::MAX; bytes.div_ceil(8)];
        let span = span_of(&mut words, bytes);
        let (delivered, misses) = (
            Arc::new(Mutex::new(Vec::new())),
            Arc::new(Mutex::new(Vec::new())),
        );
        let mut share = None;
        let mut place = Box::<State>::new_zeroed();
        // SAFETY: as the test above's.
        let state =
            unsafe { over_lent(&mut place, &mut share, span, overflow, &delivered, &misses) };
        let request = state
            .handle_heartbeat(&[0x02], 7, 4, NOW)
            .expect("the beacon asks for a history");
        for sn in [3, 4] {
            assert!(state.ingest(sequenced(sn, 0), true, NOW).is_none());
        }
        assert!(delivered.lock().unwrap().is_empty(), "both wait");
        assert!(
            state.handle_heartbeat(&[0x02], 7, 5, NOW).is_none(),
            "a beacon asks no more while they wait"
        );
        for sn in 0..3 {
            let _ = state.ingest(sequenced(sn, 0), false, NOW);
        }
        state.finish_recovery(request.tag);
        assert_eq!(*delivered.lock().unwrap(), [0, 1, 2, 3, 4], "{overflow:?}");
        assert!(misses.lock().unwrap().is_empty(), "{overflow:?}");
        // SAFETY: as the test above's.
        unsafe { place.assume_init_drop() };
    }
}

/// A machine whose lent ring refuses new samples keeps what it holds when full: the new sample is
/// neither held nor delivered, and is a hole its source's recovery fills. Turned red by a refusal
/// that flushes what is held (sn 2 and 3 delivered before sn 1) or delivers the refused sample.
#[cfg(feature = "engine-host")]
#[test]
fn a_lent_hold_back_that_refuses_keeps_what_it_holds_when_full() {
    let bytes = bytes_of_records(2, &sequenced(0, 0).record());
    let mut words = vec![u64::MAX; bytes.div_ceil(8)];
    let span = span_of(&mut words, bytes);
    let (delivered, misses) = (
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let mut share = None;
    let mut place = Box::<State>::new_zeroed();
    // SAFETY: as the test above's.
    let state = unsafe {
        over_lent(
            &mut place,
            &mut share,
            span,
            Overflow::RefuseNew,
            &delivered,
            &misses,
        )
    };

    assert!(state.ingest(sequenced(0, 0), true, NOW).is_none());
    let request = state
        .ingest(sequenced(2, 2), true, NOW)
        .expect("the gap is asked for");
    assert!(state.ingest(sequenced(3, 3), true, NOW).is_none());
    assert!(state.ingest(sequenced(4, 4), true, NOW).is_none());
    assert_eq!(
        *delivered.lock().unwrap(),
        [0],
        "the full ring keeps sn 2 and 3 and refuses sn 4"
    );
    assert!(misses.lock().unwrap().is_empty(), "nothing is given up");

    let _ = state.ingest(sequenced(1, 1), false, NOW);
    assert_eq!(*delivered.lock().unwrap(), [0, 1, 2, 3]);
    let _ = state.ingest(sequenced(4, 4), false, NOW);
    state.finish_recovery(request.tag);
    assert_eq!(
        *delivered.lock().unwrap(),
        [0, 1, 2, 3, 4],
        "the refused sample comes back through recovery"
    );
    assert!(misses.lock().unwrap().is_empty());
    // SAFETY: as the test above's.
    unsafe { place.assume_init_drop() };
}

/// A recovered reply that fills the hole a full ring waits on is handed on where it lies, taking
/// no room of the ring; what the ring held goes on after it, and a reply in order after them goes
/// on where it lies too. Turned red by a reply in order copied into the ring first (refused while
/// it is full).
#[cfg(feature = "engine-host")]
#[test]
fn a_recovered_reply_in_order_goes_on_where_it_lies_while_the_ring_is_full() {
    use wz_session_core::reply_sink::{ReplyKind, ReplyRef};

    let bytes = bytes_of_records(2, &sequenced(0, 0).record());
    let mut words = vec![u64::MAX; bytes.div_ceil(8)];
    let span = span_of(&mut words, bytes);
    let (delivered, misses) = (
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let mut share = None;
    let mut place = Box::<State>::new_zeroed();
    // SAFETY: as `a_lent_hold_back_that_evicts_gives_up_the_wait_when_full`'s.
    let state = unsafe {
        over_lent(
            &mut place,
            &mut share,
            span,
            Overflow::RefuseNew,
            &delivered,
            &misses,
        )
    };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&seen);
    state.on_sample = OnSample::boxed_mut(owned_samples(Box::new(move |s: Sample| {
        into.lock()
            .unwrap()
            .push((s.source_info.unwrap().sn(), s.payload.as_slice().to_vec()))
    })));
    let sns = || {
        seen.lock()
            .unwrap()
            .iter()
            .map(|(sn, _)| *sn)
            .collect::<Vec<_>>()
    };

    assert!(state.ingest(sequenced(0, 0), true, NOW).is_none());
    assert!(state.ingest(sequenced(2, 2), true, NOW).is_some());
    assert!(state.ingest(sequenced(3, 3), true, NOW).is_none());
    assert_eq!(sns(), [0], "sn 2 and 3 fill the ring, waiting for sn 1");

    let one = SourceInfo::new(&[0x02], 7, 1);
    let reply_one = ReplyRef {
        source_info: Some(one.view()),
        ..ReplyRef::new(1, "demo/data", ReplyKind::Put, b"\x01one")
    };
    // As an engine's host walks a reply, each step's run handed on here.
    let recover = |state: &mut State, reply: &ReplyRef<'_>| {
        let record = crate::advanced_subscriber::plans::recovered_record(reply);
        let record = record.expect("a put reply");
        let run = state.admit(Delivery(&record), Came::Answer(0), NOW);
        let _ = state.run_here(run, Some(Delivery(&record)));
    };
    recover(state, &reply_one);
    assert_eq!(
        sns(),
        [0, 1, 2, 3],
        "the reply needs no room of the full ring"
    );
    assert_eq!(
        seen.lock().unwrap()[1],
        (1, b"\x01one".to_vec()),
        "read whole"
    );

    let four = SourceInfo::new(&[0x02], 7, 4);
    let reply_four = ReplyRef {
        source_info: Some(four.view()),
        ..ReplyRef::new(4, "demo/data", ReplyKind::Put, b"\x04four")
    };
    recover(state, &reply_four);
    assert_eq!(
        seen.lock().unwrap().last(),
        Some(&(4, b"\x04four".to_vec())),
        "a reply in order goes on whole"
    );
    assert!(misses.lock().unwrap().is_empty());
    // SAFETY: as the test above's.
    unsafe { place.assume_init_drop() };
}

/// A timestamped sample a full lent ring that refuses has no room for takes the place of the newest but
/// the last its own source holds, which, having no source a miss listener could be told of, is counted
/// lost on the subscriber; what is held goes on at the history's end. Turned red by one let go of that
/// is not counted, or by one handed on for the room.
#[cfg(feature = "engine-host")]
#[test]
fn a_timestamped_sample_a_full_ring_has_no_room_for_is_counted_lost() {
    let bytes = bytes_of_records(2, &timestamped(0, 0).record());
    let mut words = vec![u64::MAX; bytes.div_ceil(8)];
    let span = span_of(&mut words, bytes);
    let (delivered, misses) = (
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let mut share = None;
    let mut place = Box::<State>::new_zeroed();
    // SAFETY: as the test above's.
    let state = unsafe {
        over_lent(
            &mut place,
            &mut share,
            span,
            Overflow::RefuseNew,
            &delivered,
            &misses,
        )
    };
    let times = Arc::new(Mutex::new(Vec::new()));
    let t = Arc::clone(&times);
    state.on_sample = OnSample::boxed_mut(owned_samples(Box::new(move |s: Sample| {
        t.lock()
            .unwrap()
            .push(s.timestamp.expect("a timestamped sample").time)
    })));
    state.every.out = 1;
    // The history begins to come.
    let _ = state.ingest(timestamped(50, 0), false, NOW);

    for time in [100, 200, 300] {
        assert!(state.ingest(timestamped(time, 0), true, NOW).is_none());
    }
    assert!(times.lock().unwrap().is_empty(), "nothing goes on early");
    assert_eq!(state.unattributed_losses(), 0, "an answer may bring it");
    state.finish_history();
    assert_eq!(state.unattributed_losses(), 2, "all but the last");
    assert_eq!(*times.lock().unwrap(), [50, 300]);
    assert!(misses.lock().unwrap().is_empty());
    // SAFETY: as the test above's.
    unsafe { place.assume_init_drop() };
}

/// A host's span is refused off the hold-back alignment or shorter than a ring of one record with
/// its queues, and taken at exactly that length. Turned red by a check that reads one byte less
/// or lets a misaligned span through.
#[cfg(feature = "engine-host")]
#[test]
fn a_lent_hold_back_is_refused_misaligned_or_short() {
    let least = hold_back_bytes(1, 0).expect("the least span");
    let mut words = vec![0u64; least.div_ceil(8) + 1];
    let span = span_of(&mut words, least + 1);
    let base = span.cast::<u8>();
    let at = |offset: usize, len: usize| {
        // SAFETY: `offset + len` lies inside the words.
        NonNull::slice_from_raw_parts(unsafe { base.add(offset) }, len)
    };
    // SAFETY: the test's words; no state is made over them.
    unsafe {
        assert!(HoldBack::lent(at(0, least), Overflow::RefuseNew).is_some());
        assert!(HoldBack::lent(at(0, least - 1), Overflow::RefuseNew).is_none());
        assert!(HoldBack::lent(at(1, least), Overflow::EvictOldest).is_none());
    }
    assert_eq!(HOLD_BACK_ALIGN, 8);
}

/// The build's span is the build's bytes on the span's alignment, and a span sized for some samples
/// holds them whatever each has beside its bytes. Turned red by a span sized short.
#[cfg(feature = "engine-host")]
#[test]
fn a_hold_back_span_holds_the_samples_it_is_sized_for() {
    let mut inline = zero_span();
    let span = span_in(&mut inline);
    let built = caps::ADVANCED_SUBSCRIBER_PENDING_BYTES;
    assert_eq!(Some(span.len()), span_aligned(built));
    let zid = [6; 16];
    let source = SourceInfo::new(&[7; 16], 1, 1);
    for (samples, payload) in [(1, 0), (2, 32), (16, 200)] {
        let payload = vec![1; payload];
        let sample = SampleRef {
            source_info: Some(source.view()),
            timestamp: Some((1, &zid)),
            encoding: Some((5, Some(b"schema"))),
            attachment: Some(b"att"),
            ..SampleRef::new(
                "demo/data",
                &payload,
                wz_session_core::sample::SampleKind::Put,
                wz_session_core::reliability::Reliability::Reliable,
            )
        }
        .stating_link_peer(Some([8; 16].into()));
        let beside = "demo/data".len() + "schema".len() + "att".len();
        let bytes = hold_back_bytes(samples, beside + payload.len()).expect("a span");
        let mut words = vec![u64::MAX; bytes.div_ceil(8)];
        let mut share = None;
        // SAFETY: the words and the share outlive the hold-back, which alone reaches them.
        let held = unsafe { held_over(span_of(&mut words, bytes), &mut share) };
        let (mut held, mut tree) = (held.expect("a share"), Tree::default());
        for k in 0..samples {
            assert!(
                held.hold_in(&mut tree, Order::Sn, &sample),
                "sample {k} of {samples}"
            );
        }
    }
    assert_eq!(hold_back_bytes(usize::MAX, 8), None);
}

/// A source's count goes on past `u32::MAX`: a gap across it is a hole of its size, and a
/// number half the ring or more ahead of the last delivered is behind it. Turned red by an arm
/// that compares numbers with `>` (the hole across the wrap read as late and dropped) or counts
/// the hole by plain subtraction.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_gap_across_the_wrap_is_a_hole_of_its_size_and_half_the_ring_ahead_is_behind() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let misses = Arc::new(Mutex::new(Vec::<Miss>::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        recording_miss_handlers(Arc::clone(&misses)),
        false,
        0,
        usize::MAX,
    );
    put(&mut state, src(&[0x02], 7), source_at(Some(u32::MAX - 1)));
    assert!(state.ingest(sequenced(1, 0xC1), true, NOW).is_none());
    assert_eq!(
        *delivered.lock().unwrap(),
        [0xC1],
        "past the wrap, delivered"
    );
    assert_eq!(
        *misses.lock().unwrap(),
        [miss_of(&[0x02], 7, 2)],
        "u32::MAX and 0 are the hole"
    );
    let _ = state.ingest(sequenced(1 + (1 << 31), 0xC2), true, NOW);
    assert_eq!(
        *delivered.lock().unwrap(),
        [0xC1],
        "half the ring ahead is behind"
    );
    // CONTROL: one short of half the ring is ahead.
    let _ = state.ingest(sequenced(1 << 31, 0xC3), true, NOW);
    assert_eq!(*delivered.lock().unwrap(), [0xC1, 0xC3]);
    assert_eq!(
        misses.lock().unwrap().last(),
        Some(&miss_of(&[0x02], 7, (1 << 31) - 2))
    );
}

/// A recovering source holds what came past a hole across `u32::MAX` and, its get over, hands it
/// on in the order it was sent, the numbers before the wrap first. Turned red by a held tree
/// ordered by the plain number (0 handed on before `u32::MAX`, which then reads as late) or a
/// gap across the wrap read as late.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_hold_across_the_wrap_is_handed_on_in_the_order_sent() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let misses = Arc::new(Mutex::new(Vec::<Miss>::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        recording_miss_handlers(Arc::clone(&misses)),
        true,
        0,
        usize::MAX,
    );
    put(&mut state, src(&[0x02], 7), source_at(Some(u32::MAX - 2)));
    let request = state
        .ingest(sequenced(0, 0xD0), true, NOW)
        .expect("a gap across the wrap asks for it");
    assert_eq!(request.from_sn, Some(u32::MAX - 1));
    assert!(state.ingest(sequenced(u32::MAX, 0xDF), true, NOW).is_none());
    assert!(
        delivered.lock().unwrap().is_empty(),
        "both held for the get"
    );
    state.finish_recovery(request.tag);
    assert_eq!(*delivered.lock().unwrap(), [0xDF, 0xD0]);
    assert_eq!(
        *misses.lock().unwrap(),
        [miss_of(&[0x02], 7, 1)],
        "u32::MAX - 1 alone is the hole"
    );
}

/// A beacon past `u32::MAX` is ahead of a source that delivered `u32::MAX`, and asks from 0 to
/// it; one at the last delivered asks nothing. Turned red by a beacon compared with `<=`.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_beacon_past_the_wrap_asks_for_the_range_across_it() {
    let mut state = silent(true);
    put(&mut state, src(&[0x09], 4), source_at(Some(u32::MAX)));
    assert!(
        state.handle_heartbeat(&[0x09], 4, u32::MAX, NOW).is_none(),
        "caught up"
    );
    let request = state
        .handle_heartbeat(&[0x09], 4, 2, NOW)
        .expect("a beacon past the wrap is ahead");
    assert_eq!((request.from_sn, request.to_sn), (Some(0), Some(2)));
}

/// The plain subscriber's count goes on past `u32::MAX` too: a gap across it is reported by its
/// size and delivered past, and a number half the ring ahead is behind. Turned red by the plain
/// arm compared with `>`.
#[cfg(not(feature = "advanced-recovery"))]
#[test]
fn a_plain_subscribers_gap_across_the_wrap_is_a_hole_of_its_size() {
    let delivered = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
    let misses = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u32>::new()));
    let (d, m) = (
        std::sync::Arc::clone(&delivered),
        std::sync::Arc::clone(&misses),
    );
    let mut handlers = MissHandlers::default();
    handlers.register(Box::new(move |miss: Miss| {
        m.lock().unwrap().push(miss.nb())
    }));
    let mut state = made(
        owned_samples(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        handlers,
    );
    let numbered = |sn: u32, v: u8| {
        let mut s = Sample::new_put("demo/data", vec![v]);
        s.source_info = Some(wz_session_core::sample::SourceInfo::new(&[0x02], 7, sn));
        s
    };
    state.handle(&numbered(u32::MAX - 1, 0xE0).record(), 0);
    state.handle(&numbered(1, 0xE1).record(), 0);
    state.handle(&numbered(1 + (1 << 31), 0xE2).record(), 0);
    assert_eq!(*delivered.lock().unwrap(), [0xE0, 0xE1]);
    assert_eq!(*misses.lock().unwrap(), [2]);
}

/// A first live sample held while the history get is out asks its source from no number, as
/// both upstreams' subscriber callbacks ask after the sample whatever get is out; a recovered one
/// asks nothing. The source's held samples then wait for its own get as well as the history's.
/// Turned red by the history arm returning before the trigger (`State::admit`).
#[cfg(feature = "advanced-history")]
#[test]
fn a_first_sample_held_for_the_history_asks_its_source_from_no_number() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        MissHandlers::default(),
        true,
        1,
        usize::MAX,
    );
    let request = state
        .ingest(sequenced(5, 0xF5), true, NOW)
        .expect("held for the history, the sample asks its source");
    assert_eq!(request.source, src(&[0x02], 7));
    assert_eq!((request.from_sn, request.to_sn), (None, None));
    assert!(
        state.ingest(sequenced(6, 0xF6), false, NOW).is_none(),
        "a recovered sample asks nothing"
    );
    state.finish_history();
    assert!(
        delivered.lock().unwrap().is_empty(),
        "the source's own get is still out"
    );
    state.finish_recovery(request.tag);
    assert_eq!(*delivered.lock().unwrap(), [0xF5, 0xF6]);
}

/// The NTP64 time of the millisecond `ms` of a test's clock.
fn ntp64(ms: u64) -> u64 {
    ((ms / 1000) << 32) | (((ms % 1000) << 32) / 1000)
}

/// Sample `sn` of the publisher `(0x02, 7)`, put at the millisecond `ms` of its clock.
fn put_at(sn: u32, ms: u64, v: u8) -> Sample {
    let mut s = Sample::new_put("demo/data", vec![v]);
    s.source_info = Some(wz_session_core::sample::SourceInfo::new(&[0x02], 7, sn));
    s.timestamp = Some(wz_session_core::sample::TimestampHint::new(ntp64(ms), &[0x02u8]).unwrap());
    s
}

/// What a machine handed on, by its payload, and the holes it told, by their size.
type Told<T> = std::sync::Arc<std::sync::Mutex<Vec<T>>>;

/// A machine of one live subscription, what it hands on and the holes it tells.
fn telling() -> (State, Told<u8>, Told<u32>) {
    let (delivered, misses) = (Told::<u8>::default(), Told::<u32>::default());
    let (d, m) = (delivered.clone(), misses.clone());
    let mut handlers = MissHandlers::default();
    handlers.register(Box::new(move |miss: Miss| {
        m.lock().unwrap().push(miss.nb())
    }));
    let state = made(
        owned_samples(move |s: Sample| d.lock().unwrap().push(s.payload[0])),
        handlers,
    );
    #[cfg(feature = "advanced-recovery")]
    let state = state.with_retransmission(true);
    #[cfg(feature = "advanced-history")]
    let state = state.with_history(0, usize::MAX);
    (state, delivered, misses)
}

/// Hand the live `sample` to `state`, whatever the build.
fn live(state: &mut State, sample: &Sample) {
    #[cfg(feature = "advanced-recovery")]
    let _ = state.handle_live(&sample.record(), 1_000);
    #[cfg(not(feature = "advanced-recovery"))]
    state.handle(&sample.record(), 1_000);
}

/// A publisher that starts again under its session's fixed id counts from zero, and is heard from
/// its first sample on: a live number at or behind the last, put a second or more after it. The
/// controls, late samples of the one life, are put no later than the last and stay dropped, and so
/// does one put less than a second after it, which two threads of one publisher send out of order.
/// Turned red by the numbers compared alone (`SourceState::life_of`).
#[test]
fn a_restarted_publisher_is_heard_from_its_first_sample_on() {
    let (mut state, delivered, misses) = telling();
    for sn in 0..=5u8 {
        live(&mut state, &put_at(sn.into(), 100_000 + u64::from(sn), sn));
    }
    live(&mut state, &put_at(3, 100_003, 3));
    live(&mut state, &put_at(5, 100_005, 5));
    live(&mut state, &put_at(4, 100_900, 4));
    assert_eq!(
        *delivered.lock().unwrap(),
        [0, 1, 2, 3, 4, 5],
        "CONTROL: late samples of one life"
    );
    for sn in 0..=1u8 {
        live(
            &mut state,
            &put_at(sn.into(), 160_000 + u64::from(sn), 0x10 + sn),
        );
    }
    assert_eq!(*delivered.lock().unwrap(), [0, 1, 2, 3, 4, 5, 0x10, 0x11]);
    assert!(misses.lock().unwrap().is_empty());
}

/// A publisher that put one sample in each of its lives is heard in each: the number is the same
/// and the time is not. Turned red by a number equal to the last read as the sample itself.
#[test]
fn a_restarted_publishers_only_sample_is_heard() {
    let (mut state, delivered, _misses) = telling();
    live(&mut state, &put_at(0, 100_000, 1));
    live(&mut state, &put_at(0, 160_000, 2));
    assert_eq!(*delivered.lock().unwrap(), [1, 2]);
}

/// A sample of the life before that comes late, by another link, is dropped and moves no count,
/// one put after the last that was handed on too: what follows is still heard. Turned red by a
/// larger number alone read as the next (`Life::Before`).
#[test]
fn a_restarted_publisher_is_heard_past_a_late_sample_of_its_life_before() {
    let (mut state, delivered, misses) = telling();
    for sn in 0..=5u8 {
        live(&mut state, &put_at(sn.into(), 100_000, sn));
    }
    live(&mut state, &put_at(0, 160_000, 0x10));
    live(&mut state, &put_at(5, 100_000, 5));
    live(&mut state, &put_at(9, 130_000, 9));
    live(&mut state, &put_at(1, 160_100, 0x11));
    live(&mut state, &put_at(2, 160_200, 0x12));
    assert_eq!(
        *delivered.lock().unwrap(),
        [0, 1, 2, 3, 4, 5, 0x10, 0x11, 0x12]
    );
    assert!(misses.lock().unwrap().is_empty());
}

/// A publisher heard for years after it started again is still heard: the start its samples are
/// compared with is let go of before the comparison goes round. Turned red by a start kept for good
/// (`SourceState::deliver`).
#[test]
fn a_restarted_publisher_is_heard_for_years_after() {
    /// A year of the test's clock, in milliseconds.
    const YEAR: u64 = 365 * 86_400_000;
    let (mut state, delivered, _misses) = telling();
    live(&mut state, &put_at(5, 100_000, 1));
    live(&mut state, &put_at(0, 160_000, 2));
    for year in 1..=6u8 {
        live(
            &mut state,
            &put_at(year.into(), 160_000 + u64::from(year) * YEAR, 2 + year),
        );
    }
    assert_eq!(*delivered.lock().unwrap(), [1, 2, 3, 4, 5, 6, 7, 8]);
}

/// What the subscriber held back of the life before goes on first, its hole told, and then the life
/// that began. Turned red by a count begun again with the tree still full
/// (`State::admit`): the held sample would go on after the new ones, or never.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_restarted_publishers_samples_held_before_go_on_first() {
    let (mut state, delivered, misses) = telling();
    live(&mut state, &put_at(0, 100_000, 0));
    let request = state
        .handle_live(&put_at(2, 100_002, 2).record(), NOW)
        .expect("the gap asks");
    live(&mut state, &put_at(0, 160_000, 0x10));
    assert_eq!(*delivered.lock().unwrap(), [0, 2]);
    assert_eq!(*misses.lock().unwrap(), [1]);
    state.finish_recovery(request.tag);
    live(&mut state, &put_at(1, 160_001, 0x11));
    assert_eq!(*delivered.lock().unwrap(), [0, 2, 0x10, 0x11]);
    assert_eq!(*misses.lock().unwrap(), [1]);
}

/// A publisher whose token came again and that only answers its history is heard: the history of
/// its new life is handed on whole, with no live sample, and what the answer brings of the life
/// before is not handed on again, whether it was heard or not. Turned red by a reply that begins no
/// life (`renewed` unread), or by an old answer admitted with the new.
#[cfg(feature = "advanced-history")]
#[test]
fn a_restarted_publishers_history_is_handed_on_and_none_of_its_life_before() {
    let (mut state, delivered, misses) = telling();
    for sn in 0..=5u8 {
        live(&mut state, &put_at(sn.into(), 100_000 + u64::from(sn), sn));
    }
    let tag = state
        .handle_late_publisher(&[0x02], 7, NOW)
        .expect("the token asks the history");
    for (sn, ms, v) in [
        (4, 100_004, 4),
        (5, 100_005, 5),
        (0, 160_000, 0x10),
        (1, 160_100, 0x11),
        (5, 100_005, 5),
        (8, 130_000, 8),
        (2, 160_200, 0x12),
    ] {
        let _ = state.ingest(put_at(sn, ms, v), false, NOW);
    }
    state.finish_recovery(tag);
    assert_eq!(
        *delivered.lock().unwrap(),
        [0, 1, 2, 3, 4, 5, 0x10, 0x11, 0x12]
    );
    assert!(misses.lock().unwrap().is_empty());
}

/// A live sample that begins a life while its history is asked for is held for it, and goes on
/// after what was put before it. Turned red by the sample handed on at once, past which the history
/// is a duplicate.
#[cfg(feature = "advanced-history")]
#[test]
fn a_restarted_publishers_live_sample_waits_for_its_history() {
    let (mut state, delivered, misses) = telling();
    for sn in 0..=5u8 {
        live(&mut state, &put_at(sn.into(), 100_000, sn));
    }
    let tag = state
        .handle_late_publisher(&[0x02], 7, NOW)
        .expect("the token asks the history");
    live(&mut state, &put_at(3, 160_300, 0x13));
    for (sn, ms, v) in [
        (2, 100_000, 2),
        (9, 130_000, 9),
        (1, 160_100, 0x11),
        (2, 160_200, 0x12),
    ] {
        let _ = state.ingest(put_at(sn, ms, v), false, NOW);
    }
    assert_eq!(*delivered.lock().unwrap(), [0, 1, 2, 3, 4, 5]);
    state.finish_recovery(tag);
    live(&mut state, &put_at(4, 160_400, 0x14));
    assert_eq!(
        *delivered.lock().unwrap(),
        [0, 1, 2, 3, 4, 5, 0x11, 0x12, 0x13, 0x14]
    );
    assert!(misses.lock().unwrap().is_empty());
}

/// The same publisher on a new link is not one that started again: its token comes anew, its
/// history is what was heard, and a put that waited may come behind the one after it. None goes on
/// twice. Turned red by a token that alone, or with a number behind, begins a life though the
/// sample was put before the last (`SourceState::life_of`).
#[cfg(feature = "advanced-history")]
#[test]
fn a_publisher_on_a_new_link_is_not_a_restarted_one() {
    let (mut state, delivered, misses) = telling();
    for sn in 0..=3u8 {
        live(&mut state, &put_at(sn.into(), 100_000 + u64::from(sn), sn));
    }
    let tag = state
        .handle_late_publisher(&[0x02], 7, NOW)
        .expect("the token asks the history");
    live(&mut state, &put_at(2, 100_002, 2));
    live(&mut state, &put_at(3, 100_003, 3));
    for sn in 0..=3u8 {
        let _ = state.ingest(put_at(sn.into(), 100_000 + u64::from(sn), sn), false, NOW);
    }
    state.finish_recovery(tag);
    live(&mut state, &put_at(4, 107_000, 4));
    assert_eq!(*delivered.lock().unwrap(), [0, 1, 2, 3, 4]);
    assert!(misses.lock().unwrap().is_empty());
}

/// What is live of a publisher whose token came again waits for the history the token asks for, though
/// the subscriber recovers no holes and its history is no deeper than what is live meanwhile: the numbers
/// of a link that came again go on past the last, and so may those of one that started again. Turned red
/// by the live ones handed on past the hole, some of which no miss tells where the numbers began again
/// (`SourceState::waits`), or by a hold-back as deep as the history (`State::admit`).
#[cfg(feature = "advanced-history")]
#[test]
fn live_samples_of_a_publisher_that_came_again_wait_for_its_history_with_no_recovery() {
    const HEARD: u8 = 5;
    const KEPT: u8 = 14;
    const LIVE: u8 = 20;
    for first in [u32::from(HEARD), 0] {
        let (state, delivered, misses) = telling();
        let mut state = state.with_retransmission(false).with_history(0, 4);
        for v in 0..HEARD {
            live(
                &mut state,
                &put_at(v.into(), 100_000 + u64::from(v) * 50, v),
            );
        }
        let tag = state
            .handle_late_publisher(&[0x02], 7, NOW)
            .expect("the token asks the history");
        let put = |v: u8| {
            let nth = u32::from(v - HEARD);
            put_at(first + nth, 160_000 + u64::from(nth) * 50, v)
        };
        let went = HEARD + KEPT;
        for v in went..went + LIVE {
            live(&mut state, &put(v));
        }
        assert_eq!(delivered.lock().unwrap().len(), usize::from(HEARD));
        for v in HEARD..went {
            let _ = state.ingest(put(v), false, NOW);
        }
        state.finish_recovery(tag);
        live(&mut state, &put(went + LIVE));
        let all: Vec<u8> = (0..=went + LIVE).collect();
        assert_eq!(*delivered.lock().unwrap(), all, "from {first} on");
        assert!(misses.lock().unwrap().is_empty(), "from {first} on");
    }
}

/// A publisher that stamps nothing is known to have started again by its token come anew and a live
/// number behind the last, which goes on at once: what its history answers cannot be told from what
/// was heard, so none of it goes on after. Without the token, the CONTROL, and for a number equal
/// to the last, nothing tells it from a late sample. Turned red by an unstamped sample that begins no
/// life, or one begun with no token.
#[cfg(feature = "advanced-history")]
#[test]
fn a_restarted_publisher_that_stamps_nothing_is_known_by_its_token() {
    let (mut state, delivered, misses) = telling();
    for sn in 0..=5u8 {
        live(&mut state, &sequenced(sn.into(), sn));
    }
    live(&mut state, &sequenced(2, 0x12));
    assert_eq!(*delivered.lock().unwrap(), [0, 1, 2, 3, 4, 5], "CONTROL");
    let tag = state
        .handle_late_publisher(&[0x02], 7, NOW)
        .expect("the token asks the history");
    live(&mut state, &sequenced(5, 5));
    live(&mut state, &sequenced(2, 0x12));
    let _ = state.ingest(sequenced(1, 1), false, NOW);
    state.finish_recovery(tag);
    live(&mut state, &sequenced(3, 0x13));
    assert_eq!(*delivered.lock().unwrap(), [0, 1, 2, 3, 4, 5, 0x12, 0x13]);
    assert!(misses.lock().unwrap().is_empty());
}

/// What the history of a publisher that starts again and stamps nothing answers may have been heard in
/// its life before, so none of it is told missed. Turned red by the first number of the life before
/// kept for the new one.
#[cfg(feature = "advanced-history")]
#[test]
fn an_answer_that_may_have_been_heard_in_a_life_before_is_not_told_missed() {
    let (mut state, delivered, misses) = telling();
    for sn in 3..=5u8 {
        live(&mut state, &sequenced(sn.into(), sn));
    }
    let tag = state
        .handle_late_publisher(&[0x02], 7, NOW)
        .expect("the token asks the history");
    live(&mut state, &sequenced(2, 0x12));
    let _ = state.ingest(sequenced(1, 1), false, NOW);
    state.finish_recovery(tag);
    assert_eq!(*delivered.lock().unwrap(), [3, 4, 5, 0x12]);
    assert!(misses.lock().unwrap().is_empty());
}

/// A token's word is over once its history is in and a sample went on past the last: a late one
/// behind it begins no life. Turned red by a word kept for good (`renewed` never taken back).
#[cfg(feature = "advanced-history")]
#[test]
fn a_restarted_publishers_token_says_so_until_its_first_sample_past_the_last() {
    let (mut state, delivered, _misses) = telling();
    live(&mut state, &sequenced(0, 0));
    live(&mut state, &sequenced(1, 1));
    let tag = state
        .handle_late_publisher(&[0x02], 7, NOW)
        .expect("the token asks the history");
    state.finish_recovery(tag);
    live(&mut state, &sequenced(2, 2));
    live(&mut state, &sequenced(0, 0));
    assert_eq!(*delivered.lock().unwrap(), [0, 1, 2]);
}

/// The time of the first get of a source's first samples bounds each asked while they are held, and
/// no get asked once they went on, nor those of the first samples of the publisher's next life. A
/// bound that passed stays, for the host to ask no longer than it can. Turned red by a mark that
/// outlives the samples it was set for (`SourceState::begin_again`, `State::first_by`).
#[cfg(feature = "engine-host")]
#[test]
fn the_first_get_of_first_samples_bounds_the_next_until_they_go_on() {
    let (state, delivered, _misses) = telling();
    let mut state = state.with_history(1, usize::MAX);
    let tag = state
        .handle_live(&put_at(5, 1_000, 5).record(), NOW)
        .expect("a first sample held asks its source")
        .tag;
    assert_eq!(state.first_by(tag, 11_000), 11_000);
    state.note_asking(Some(tag), 11_000, 0, (0, 0));
    assert_eq!(state.first_by(tag, 15_000), 11_000);
    assert_eq!(state.first_by(tag, 30_000), 11_000, "it passed");
    assert_eq!(
        state.first_by(tag, 10_999),
        10_999,
        "never later than asked"
    );
    assert!(state.finish_recovery(tag).is_none());
    state.finish_history();
    assert_eq!(*delivered.lock().unwrap(), [5]);
    assert_eq!(state.first_by(tag, 15_000), 15_000, "they went on");

    let tag = state
        .handle_late_publisher(&[0x02], 7, NOW)
        .expect("the token asks the history");
    live(&mut state, &put_at(0, 5_000, 10));
    assert_eq!(*delivered.lock().unwrap(), [5], "CONTROL: held");
    assert_eq!(state.first_by(tag, 20_000), 20_000, "of a new life");
}

/// The number of a need is counted round, however often the one before it was asked again: the end of the
/// last number's is followed by the first's, with nothing asked of it yet. Turned red by a number counted
/// past the byte that holds it.
#[cfg(feature = "engine-host")]
#[test]
fn a_need_asked_again_as_often_as_is_counted_is_over_whatever_its_number() {
    for need in 0..=Attempt::NEED {
        let mut attempt = Attempt(need);
        for _ in 0..=Attempt::STEPS {
            attempt.again();
            attempt.asked();
        }
        assert_eq!(
            (attempt.need(), attempt.step()),
            (need, Attempt::STEPS),
            "CONTROL"
        );
        attempt.over();
        let next = (need + 1) % (Attempt::NEED + 1);
        assert_eq!((attempt.need(), attempt.step()), (next, 0), "need {need}");
    }
}

/// The two transitions a source's need and every publisher's history share. Turned red by a silence
/// that gives up the gets of a need already asked again, or by a left answer that ends the need.
#[cfg(feature = "engine-host")]
#[test]
fn a_need_is_asked_again_and_settled_by_one_rule() {
    let mut need = Attempt::NEW;
    assert!(
        need.fell_silent(2),
        "two gets of the first asking are given up"
    );
    assert_eq!(need.step(), 1);
    assert!(!need.fell_silent(3), "a need asked again keeps its gets");
    assert_eq!(need.step(), 2);

    let mut left = Attempt::NEW;
    let of = left.need();
    assert_eq!(left.settled(2, GetOutcome::Answered, true), Some(1));
    assert_ne!(left.need(), of, "what was left is asked of anew");

    let mut plain = Attempt::NEW;
    assert_eq!(plain.settled(2, GetOutcome::Answered, false), Some(2));
    assert_eq!(plain.need(), Attempt::NEW.need());
}

/// A live sample waits no less than ten gets' times, and no more than a quarter of one past them, at whatever
/// instant it came and whenever its wait is looked at again; the instant told for the end is the end. Turned
/// red by a part that is named as the one after it (`part_mark`), at which a wait may end before its time,
/// or by an end told past the last part (`after_parts`).
#[cfg(feature = "engine-host")]
#[test]
fn a_live_sample_waits_ten_gets_times_and_no_more_than_a_quarter_past() {
    for patience_ms in [8u32, 100, 1_000, 1_023, 1_024, 10_000, 60_000] {
        let part = 1u64 << part_bits(patience_ms);
        let (least, most) = (
            10 * u64::from(patience_ms),
            10 * u64::from(patience_ms) + u64::from(patience_ms) / 4,
        );
        for nth in 0..2 * 256u64 {
            for past in [0, part / 2, part - 1] {
                let from = (1 << 33) + nth * part + past;
                let mark = part_mark(from, patience_ms);
                assert_ne!(mark, 0, "zero names none");
                let run = format!("{patience_ms} ms, from part {nth} and {past}");
                let left = |at| parts_left(mark, from + at, patience_ms);
                assert_ne!(left(least - 1), 0, "{run}: no less");
                // Looked at again so long after, its end is told.
                for looked in [0, part, least / 2, least - 1] {
                    let at = from + looked;
                    let told = after_parts(at, left(looked), patience_ms);
                    let end = looked + u64::from(told.wrapping_sub(at as u32));
                    assert!(end <= most, "{run}: looked at {looked}, told {end}");
                    assert_eq!(left(end), 0, "{run}: the end told is the end");
                }
            }
        }
    }
}

/// A source's row is held once per source, so what a need's record is made of must not widen it.
/// Turned red by a field, or by a nested record whose padding is not reused.
#[cfg(all(
    feature = "engine-host",
    not(feature = "advanced-retention"),
    target_pointer_width = "64"
))]
#[test]
fn a_source_row_takes_these_bytes() {
    assert!(core::mem::size_of::<SourceState>() <= 56);
}

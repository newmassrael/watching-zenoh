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

/// The host's reading of the clock, for a test that does not care when.
#[cfg(feature = "advanced-recovery")]
const NOW: u64 = 1_000;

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
    let state =
        State::new(owned_samples(on_sample), miss_handlers).with_retransmission(retransmission);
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

/// A source state that has delivered up to `last_delivered`.
#[cfg(feature = "advanced-recovery")]
fn source_at(last_delivered: Option<u32>) -> SourceState {
    let mut state = SourceState::new(NOW);
    state.last_delivered = last_delivered;
    state
}

/// Put `state` in the row of the sequenced source `key` of `machine`'s table; a test's way to
/// set the table up.
#[cfg(feature = "advanced-recovery")]
fn put(machine: &mut State, key: EntityGlobalId, state: SourceState) {
    machine
        .sources
        .insert(SourceKey::Sequenced(key), SourceRow::Sequenced(state));
}

/// Whether `machine` has a row for the sequenced source `key`.
#[cfg(feature = "advanced-recovery")]
fn has(machine: &State, key: &EntityGlobalId) -> bool {
    machine.sources.contains_key(&SourceKey::Sequenced(*key))
}

/// The state of the sequenced source `key`, which has a row.
#[cfg(any(feature = "advanced-retention", feature = "advanced-history"))]
fn seq<'a>(machine: &'a State, key: &EntityGlobalId) -> &'a SourceState {
    match &machine.sources[&SourceKey::Sequenced(*key)] {
        SourceRow::Sequenced(state) => state,
        SourceRow::Timestamped(_) => panic!("a sequenced source's row holds a sequenced state"),
    }
}

/// The state of the sequenced source `key`, which has a row, to change.
#[cfg(feature = "advanced-recovery")]
fn seq_mut<'a>(machine: &'a mut State, key: &EntityGlobalId) -> &'a mut SourceState {
    match machine.sources.get_mut(&SourceKey::Sequenced(*key)) {
        Some((_, SourceRow::Sequenced(state))) => state,
        _ => panic!("a sequenced source with a row of its kind"),
    }
}

/// The state of the timestamped source `key`, which has a row.
#[cfg(feature = "advanced-history")]
fn ts<'a>(machine: &'a State, key: &TimestampZid) -> &'a TimestampedState {
    match &machine.sources[&SourceKey::Timestamped(key.clone())] {
        SourceRow::Timestamped(state) => state,
        SourceRow::Sequenced(_) => panic!("a timestamped source's row holds a timestamped state"),
    }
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

/// A state written in its place is the one the builder makes, whatever the place held before: a
/// live sample is held back while the history get it was told of is out, a forward gap asks for
/// its range, and both go on in order once their gets end. The place is filled with ones first,
/// so a field `State::write_in` left unwritten (the span samples are held back in, above all) is
/// read as it was left. Turned red by a field written at another value than the builder's.
#[cfg(feature = "engine-host")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_state_written_in_its_place_is_the_one_the_builder_makes() {
    let delivered = Arc::new(Mutex::new(Vec::<u8>::new()));
    let d = Arc::clone(&delivered);
    // Declared before the state's place, so it stands until the state is dropped.
    let mut span = Box::new(PendingSpan::empty());
    let mut place = Box::<State>::new_uninit();
    // SAFETY: the place is the box's, valid for writes of a `State`, and holds no state yet.
    unsafe {
        place
            .as_mut_ptr()
            .cast::<u8>()
            .write_bytes(0xFF, core::mem::size_of::<State>());
    }
    // SAFETY: the span is the test's box, reached by nothing but the state, and stands while it
    // does.
    let state = unsafe {
        State::write_in(
            &mut place,
            HoldBack::inline(NonNull::from(&mut *span)),
            true,
            1,
            usize::MAX,
            false,
            crate::advanced_contract::AdvancedContract::Zenoh,
        )
    };
    // A state written in its place hands nothing on itself until a callback is set.
    state.on_sample = OnSample::boxed(owned_samples(Box::new(move |s: Sample| {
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

/// The periodic requests `state` hands, in the order it hands them.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
fn periodic(state: &mut State) -> Vec<RecoveryRequest> {
    let mut requests = Vec::new();
    state.periodic_requests(Job::Periodic, |request| {
        requests.push(request);
        true
    });
    requests
}

/// R311y83 periodic-trigger unit (no session): `periodic_requests` re-asks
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
/// zenoh-pico takes back the mark of a periodic get that failed. Turned red by a refused request
/// whose mark stays: the source is then never asked again.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn a_periodic_get_that_does_not_go_out_is_asked_again_the_next_period() {
    let mut state = silent(true);
    put(&mut state, src(&[0x01], 1), source_at(Some(4)));
    let mut refused = 0;
    state.periodic_requests(Job::Periodic, |_| {
        refused += 1;
        false
    });
    assert_eq!(refused, 1, "the source was asked");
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

/// A period's list holds a request for every row of a full table of sources, in the order met.
/// Turned red by a list shorter than the table: the request past it would be dropped, its source
/// left unasked for a period.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn a_periods_list_holds_every_source_of_a_full_table() {
    let mut state = silent(true);
    let rows = caps::MAX_ADVANCED_SOURCES;
    for eid in 0..rows {
        let eid = u32::try_from(eid).expect("a row's index is a u32");
        let [.., high, low] = eid.to_be_bytes();
        put(&mut state, src(&[0x01, high, low], eid), source_at(Some(0)));
    }
    let list = state.periodic_list(Job::Periodic);
    assert_eq!(
        list.iter().map(|r| r.source.eid()).collect::<Vec<_>>(),
        (0..rows)
            .map(|eid| u32::try_from(eid).expect("a row's index is a u32"))
            .collect::<Vec<_>>()
    );
    assert!(
        state.periodic_list(Job::Periodic).is_empty(),
        "every listed source has its get in flight"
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
    seq_mut(&mut state, &src(&key.0, key.1)).pending_queries = 0;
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
        seq(&state, &next).pending_queries,
        1,
        "the old get closed nothing"
    );
    state.finish_recovery(asked.tag);
    assert_eq!(
        seq(&state, &next).pending_queries,
        0,
        "its own get closes it"
    );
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
    assert_eq!(seq_mut(&mut state, &src(&[0x0F], 3)).pending_queries, 1);
}

/// Under zenoh-pico a source nothing of which was delivered asks on every beacon, a get of it
/// out or not, each ask one more get counted; once something of it is delivered, a beacon with
/// a get out asks nothing, as under zenoh.
#[cfg(feature = "advanced-recovery")]
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[test]
fn a_beacon_of_a_source_with_nothing_delivered_asks_with_its_get_out_under_zenoh_pico() {
    let mut state = beacon_machine(crate::advanced_contract::AdvancedContract::ZenohPico, 0);
    let first = state
        .handle_heartbeat(&[0x10], 3, 5, NOW)
        .expect("nothing out, the beacon asks from no number");
    assert_eq!((first.from_sn, first.to_sn), (None, Some(5)));
    let second = state
        .handle_heartbeat(&[0x10], 3, 6, NOW)
        .expect("nothing delivered, the beacon asks with the first get out");
    assert_eq!((second.from_sn, second.to_sn), (None, Some(6)));
    assert_eq!(seq_mut(&mut state, &src(&[0x10], 3)).pending_queries, 2);

    seq_mut(&mut state, &src(&[0x10], 3)).last_delivered = Some(2);
    assert!(
        state.handle_heartbeat(&[0x10], 3, 7, NOW).is_none(),
        "something delivered, a get out holds the beacon back"
    );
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
    assert!(seq_mut(&mut state, &src(&[0x02], 7)).job);

    state.finish_history();
    assert_eq!(
        jobs.lock().unwrap()[1..],
        [JobOut::Start(word)],
        "again at its end"
    );

    let empty = SourceTag::of_word(word).slot() + 1;
    let list = state.periodic_list(Job::Source(empty as u64));
    assert!(list.is_empty());
    assert_eq!(jobs.lock().unwrap()[2..], [JobOut::Stop(empty as u64)]);

    taking.store(false, std::sync::atomic::Ordering::SeqCst);
    let mut other = sequenced(0, 0xB0);
    other.source_info = Some(SourceInfo::new(&[0x03], 7, 0));
    let _ = state.ingest(other, true, NOW);
    assert!(matches!(jobs.lock().unwrap()[3..], [JobOut::Start(_)]));
    assert!(
        !seq_mut(&mut state, &src(&[0x03], 7)).job,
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
    assert_eq!(state.global_pending_queries, 2);

    let _ = state.ingest(timestamped(300, 0xC3), true, NOW);
    assert!(
        delivered.lock().unwrap().is_empty(),
        "buffered, as expected"
    );

    // FIRST completion. A `bool` would be cleared here and everything held
    // would be released while the second GET is still answering.
    state.finish_history();
    assert_eq!(state.global_pending_queries, 1);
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
    assert_eq!(state.global_pending_queries, 0);
    assert_eq!(
        *delivered.lock().unwrap(),
        vec![0xC1, 0xC3],
        "both drain in clock order once the LAST global GET completes"
    );
}

/// R2555 — the depth bound on the timestamped buffer, as a PAIR that
/// differs only in the bound and is fed the identical samples.
///
/// `max_history_depth == 1` is upstream's escape hatch, not a degenerate
/// case to leave untested: that build must deliver LIVE rather than buffer,
/// because a buffer of one can hold nothing reordering would help. The
/// unbounded arm is the control that proves the difference is the bound and
/// not the samples.
#[cfg(feature = "advanced-history")]
#[test]
fn a_depth_of_one_delivers_live_where_an_unbounded_buffer_reorders() {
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

    assert_eq!(
        feed(1),
        vec![0xC3],
        "at depth 1 the live sample delivers immediately, and the older \
         recovered one is then correctly dropped as not strictly newer"
    );
    assert_eq!(
        feed(usize::MAX),
        vec![0xC1, 0xC3],
        "unbounded, both are held and drain in clock order — the same two \
         samples, so the bound is what differs"
    );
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
    source.pending_queries = 1;
    put(&mut state, src(&key.0, key.1), source);
    let (slot, row) = state
        .sources
        .get_mut(&SourceKey::Sequenced(src(&key.0, key.1)))
        .unwrap();
    let SourceRow::Sequenced(row) = row else {
        panic!("a sequenced source's row");
    };
    // SAFETY: the state's own span, and no other ring over it stands meanwhile.
    let ring = unsafe { RecordRing::over_raw(state.pending) };
    assert!(
        ring.is_some_and(|mut ring| ring.hold_in(
            &mut row.held,
            owner(slot),
            Order::Sn,
            &sequenced(1, 0xA1).record()
        )),
        "the ring holds sn 1"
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
    assert_eq!(seq(&state, &src(&zid, 4)).pending_queries, 1);
    assert_eq!(state.handle_late_publisher(&zid, 4, NOW), Some(first));
    assert_eq!(seq(&state, &src(&zid, 4)).pending_queries, 2);
    // A distinct publisher has its own count.
    assert!(state.handle_late_publisher(&zid, 5, NOW).is_some());
    assert_eq!(seq(&state, &src(&zid, 5)).pending_queries, 1);
    // One get's end closes one of the two.
    state.finish_recovery(first);
    assert_eq!(seq(&state, &src(&zid, 4)).pending_queries, 1);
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
    assert_eq!(ts(&state, &ts_src(&zid)).pending_queries, 2);

    // A SEQUENCED publisher on the SAME zid is a different source.
    assert!(state.handle_late_publisher(&zid, 4, NOW).is_some());
    assert_eq!(seq(&state, &src(&zid, 4)).pending_queries, 1);
    assert_eq!(ts(&state, &ts_src(&zid)).pending_queries, 2);

    // A distinct zid has its own count.
    assert!(state
        .handle_late_timestamped_publisher(&other, NOW)
        .is_some());
    assert_eq!(ts(&state, &ts_src(&other)).pending_queries, 1);

    // A get's terminal Final closes one.
    state.finish_timestamped_recovery(tag);
    assert_eq!(ts(&state, &ts_src(&zid)).pending_queries, 1);
}

/// What the machine hands its callback, recorded as whether it was lent and its payload byte.
#[cfg(feature = "advanced-recovery")]
fn lent_recording(record: Arc<Mutex<Vec<(bool, u8)>>>) -> Box<dyn FnMut(Delivery<'_>) + Send> {
    Box::new(move |delivery: Delivery<'_>| {
        let lent = matches!(delivery, Delivery::Lent(_));
        let byte = delivery.view().payload[0];
        record.lock().unwrap().push((lent, byte));
    })
}

/// A live sample the machine delivers as it arrives is handed on as the view the session lent,
/// so nothing of it is copied: an unsequenced one and the first of a sequenced source alike.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_live_sample_delivered_as_it_arrives_is_lent_not_copied() {
    let record = Arc::new(Mutex::new(Vec::new()));
    let mut state = State::new(lent_recording(Arc::clone(&record)), MissHandlers::default());
    let plain = Sample::new_put("demo/data", vec![0xA0]);
    assert!(state.handle_live(&plain.record(), NOW).is_none());
    assert!(state
        .handle_live(&sequenced(0, 0xA1).record(), NOW)
        .is_none());
    assert!(state
        .handle_live(&sequenced(1, 0xA2).record(), NOW)
        .is_none());
    assert_eq!(
        *record.lock().unwrap(),
        vec![(true, 0xA0), (true, 0xA1), (true, 0xA2)]
    );
}

/// A live sample the machine must keep past the call (a history get is in flight) is written
/// once into the subscriber's ring and handed on lent from its record when the ring drains, so
/// holding it takes no memory.
#[cfg(feature = "advanced-history")]
#[test]
fn a_sample_the_machine_held_is_handed_on_lent_from_its_ring() {
    let record = Arc::new(Mutex::new(Vec::new()));
    let mut state = State::new(lent_recording(Arc::clone(&record)), MissHandlers::default())
        .with_history(1, usize::MAX);
    assert!(state
        .handle_live(&sequenced(0, 0xB0).record(), NOW)
        .is_none());
    assert!(
        record.lock().unwrap().is_empty(),
        "held while the history get is in flight"
    );
    state.finish_history();
    assert_eq!(*record.lock().unwrap(), vec![(true, 0xB0)]);
}

/// A recovered sample the machine hands on at once is read where its reply lies, not copied.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_recovered_sample_handed_on_at_once_is_lent() {
    let record = Arc::new(Mutex::new(Vec::new()));
    let mut state = State::new(lent_recording(Arc::clone(&record)), MissHandlers::default());
    assert!(state
        .handle_recovered(&sequenced(0, 0xC0).record(), NOW)
        .is_none());
    assert_eq!(*record.lock().unwrap(), vec![(true, 0xC0)]);
}

/// A put on `demo/data` from the publisher `eid` of zid `0x02`, numbered `sn`, carrying
/// `payload`.
#[cfg(feature = "advanced-recovery")]
fn from_publisher(eid: u32, sn: u32, payload: Vec<u8>) -> Sample {
    let mut s = Sample::new_put("demo/data", payload);
    s.source_info = Some(SourceInfo::new(&[0x02], eid, sn));
    s
}

/// A source met while every row is taken takes the row of the idle source met longest ago, and
/// the others keep theirs; while every row is busy (a get in flight), the new source's sample is
/// delivered as it came and takes no row.
///
/// # Control
///
/// A table that took the row met most recently (`max_by_key` for `min_by_key` in
/// `Sources::entry`) lets source 0 go, which reds the second assertion; one that took a busy row
/// reds the last two.
#[cfg(feature = "advanced-recovery")]
#[test]
fn a_new_source_takes_the_row_of_the_idle_one_met_longest_ago() {
    let rows = u32::try_from(caps::MAX_ADVANCED_SOURCES).expect("a table of a u32 of rows");
    assert!(rows >= 2, "the test meets two sources at least");
    let delivered = Arc::new(Mutex::new(Vec::<u32>::new()));
    let d = Arc::clone(&delivered);
    let mut state = machine(
        Box::new(move |s: Sample| d.lock().unwrap().push(s.source_info.unwrap().eid)),
        MissHandlers::default(),
        true,
        0,
        usize::MAX,
    );
    for eid in 0..rows {
        assert!(state
            .handle_recovered(&from_publisher(eid, 0, vec![0]).record(), NOW)
            .is_none());
    }
    // Source 0 is met again, so source 1 is the one met longest ago.
    assert!(state
        .handle_recovered(&from_publisher(0, 1, vec![0]).record(), NOW)
        .is_none());
    assert!(state
        .handle_recovered(&from_publisher(rows, 0, vec![0]).record(), NOW)
        .is_none());
    assert!(has(&state, &src(&[0x02], rows)));
    assert!(
        has(&state, &src(&[0x02], 0)),
        "the source met again keeps its row"
    );
    assert!(
        !has(&state, &src(&[0x02], 1)),
        "the source met longest ago gave its row"
    );

    // Every row busy: a new source has none, and its sample still goes on.
    for (_, _, row) in state.sources.iter_mut() {
        if let SourceRow::Sequenced(source) = row {
            source.pending_queries = 1;
        }
    }
    delivered.lock().unwrap().clear();
    assert!(state
        .handle_recovered(&from_publisher(rows + 1, 0, vec![0]).record(), NOW)
        .is_none());
    assert_eq!(*delivered.lock().unwrap(), vec![rows + 1]);
    assert!(
        !has(&state, &src(&[0x02], rows + 1)),
        "no busy row is taken"
    );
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
        Box::new(move |s: Sample| d.lock().unwrap().push(s.source_info.unwrap().sn)),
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
    let mut state = State::new(lent_recording(Arc::clone(&record)), MissHandlers::default())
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
        *record.lock().unwrap(),
        vec![(true, 0), (true, 1), (true, 2), (true, 3)],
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
    let mut state = State::new(lent_recording(Arc::clone(&record)), MissHandlers::default())
        .with_history(1, usize::MAX);
    let late = timestamped(300, 0xC3);
    let early = timestamped(100, 0xC1);

    let before = crate::test_alloc::allocations();
    assert!(state.handle_live(&late.record(), NOW).is_none());
    assert!(state.handle_recovered(&early.record(), NOW).is_none());
    state.finish_history();
    let during = crate::test_alloc::allocations() - before;

    assert_eq!(*record.lock().unwrap(), vec![(true, 0xC1), (true, 0xC3)]);
    assert_eq!(during, 0, "the row and the held samples took no memory");
}

/// The state's lock is handed out while healthy, and refused with the state's own message once a
/// panic of its holder poisoned it, as `std`'s `expect` refused it. Turned red by a `lock_state`
/// that hands a poisoned lock out or panics with another message.
#[cfg(feature = "std")]
#[test]
fn a_state_lock_its_holder_panicked_in_is_refused_with_the_state_message() {
    let lock = std::sync::Arc::new(StateLock::new(State::new(
        owned_samples(|_| {}),
        MissHandlers::default(),
    )));
    drop(lock_state(&lock));
    let holder = {
        let lock = std::sync::Arc::clone(&lock);
        std::thread::spawn(move || {
            let _guard = lock_state(&lock);
            panic!("the holder panics with the state locked");
        })
    };
    assert!(holder.join().is_err(), "the holder panicked");
    let refused = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| {
        drop(lock_state(&lock));
    }));
    let payload = refused.expect_err("a poisoned state lock is refused");
    assert_eq!(
        payload.downcast_ref::<String>().map(String::as_str),
        Some(STATE_POISONED)
    );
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
    let mut on_sample = OnSample::boxed(Box::new(move |_: Delivery<'_>| {
        let _kept = &guard;
        counted.fetch_add(1, Ordering::SeqCst);
    }));
    let mut sample = Sample::new_del(std::string::String::from("demo/k"));
    on_sample.call(Delivery::Held(&mut sample));
    on_sample.call(Delivery::Held(&mut sample));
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
    let kinds: Vec<(bool, bool)> = state
        .sources
        .iter_mut()
        .map(|(_, key, row)| {
            (
                matches!(key, SourceKey::Sequenced(_)),
                matches!(row, SourceRow::Sequenced(_)),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        vec![(true, true), (false, false)],
        "a row of each kind, keyed and held as its kind, in the order met"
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

/// The one drain of a source's held records goes least key first, hands on each record its
/// callback admits and lets the others go unseen, and leaves none of the source's held and another
/// source's untouched. Turned red by a drain that skips the least key, hands on a record its
/// callback refused, or leaves one held.
#[cfg(feature = "advanced-recovery")]
#[test]
fn the_one_drain_hands_on_what_goes_least_key_first_and_lets_the_rest_go() {
    let mut span = PendingSpan::empty();
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let d = Arc::clone(&delivered);
    let mut on_sample = OnSample::boxed(Box::new(move |s: Delivery<'_>| {
        d.lock().unwrap().push(s.view().payload[0]);
    }));
    let mut miss_handlers = MissHandlers::default();
    #[cfg(feature = "advanced-history")]
    let mut lost = 0;
    let mut on_job: OnJob = None;
    // The outlet borrows the callback for this block alone, which then reads what it was handed.
    {
        // SAFETY: the test's span, over which no other ring stands while the outlet does.
        let ring = unsafe { RecordRing::over_raw(PendingSpan::at(NonNull::from(&mut span))) };
        let mut out = Outlet {
            ring,
            overflow: Overflow::EvictOldest,
            on_sample: &mut on_sample,
            miss_handlers: &mut miss_handlers,
            #[cfg(feature = "engine-host")]
            stage: None,
            #[cfg(feature = "advanced-history")]
            lost: &mut lost,
            source_jobs: false,
            on_job: &mut on_job,
        };
        let (mut drained, mut other) = (Chain::default(), Chain::default());
        for (in_drained, sn) in [(true, 7u32), (true, 3), (false, 5), (true, 5)] {
            let mut sample = Sample::new_put("demo/data", vec![sn as u8]);
            sample.source_info = Some(SourceInfo::new(&[0x02], 7, sn));
            let chain = if in_drained { &mut drained } else { &mut other };
            assert!(
                out.hold(
                    chain,
                    owner(0),
                    Order::Sn,
                    &Delivery::Lent(&sample.record())
                ),
                "the ring has room"
            );
        }
        let mut seen = Vec::new();
        out.drain(&mut drained, Order::Sn, &mut |key, _, _| {
            seen.push(key);
            key != 5
        });
        assert_eq!(seen, [3, 5, 7], "least key first, each once");
        assert_eq!(drained.held(), 0, "nothing of the source is left held");
        assert_eq!(other.held(), 1, "another source's record stays");
        assert!(out.first(&other, Order::Sn).is_some());
    }
    assert_eq!(
        *delivered.lock().unwrap(),
        [3, 7],
        "the refused one went unseen"
    );
}

/// A sequenced and a timestamped source of one subscriber hold their samples back through the one
/// admission, each in its own chain by its own order: held while the history is out, each hands
/// them on by its key, the sequenced sources first, as upstream's history end drains its two maps.
/// Turned red by an arm that holds by the other's order (a timestamped chain read by number keys
/// every sample at 0, so one replaces the others), or by a chain walked past the other source's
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
    assert_eq!(seq(&state, &src(&[0x02], 7)).held.held(), 3);
    assert_eq!(ts(&state, &ts_src(&[0x02])).held.held(), 3);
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
    assert_eq!(seq(&state, &src(&[0x02], 7)).held.held(), 2);
    assert_eq!(ts(&state, &ts_src(&[0x02])).held.held(), 1);
    state.finish_history();
    assert_eq!(
        *delivered.lock().unwrap(),
        [0xA0, 0xB1, 0xC1],
        "the later sample by number, the first at the instant"
    );
}

/// `words`' first `bytes` bytes, on the hold-back alignment as a vector of words is.
#[cfg(feature = "engine-host")]
fn span_of(words: &mut [u64], bytes: usize) -> NonNull<[u8]> {
    assert!(bytes <= core::mem::size_of_val(words));
    NonNull::slice_from_raw_parts(NonNull::from(words).cast::<u8>(), bytes)
}

/// A recovering machine with no history get written in `place` over the lent `span`, whose
/// full ring does what `overflow` says: the numbers it delivers go to `delivered`, its holes to
/// `misses`.
///
/// # Safety
/// `span` is valid for reads and writes, and reached by nothing else, while the state stands.
#[cfg(feature = "engine-host")]
unsafe fn over_lent<'p>(
    place: &'p mut core::mem::MaybeUninit<State>,
    span: NonNull<[u8]>,
    overflow: Overflow,
    delivered: &Arc<Mutex<Vec<u32>>>,
    misses: &Arc<Mutex<Vec<Miss>>>,
) -> &'p mut State {
    let d = Arc::clone(delivered);
    // SAFETY: the caller's.
    let hold_back = unsafe { HoldBack::lent(span, overflow) }.expect("an aligned span of room");
    // SAFETY: as above.
    let state = unsafe {
        State::write_in(
            place,
            hold_back,
            true,
            0,
            usize::MAX,
            false,
            crate::advanced_contract::AdvancedContract::default(),
        )
    };
    state.on_sample = OnSample::boxed(owned_samples(Box::new(move |s: Sample| {
        d.lock().unwrap().push(s.source_info.unwrap().sn)
    })));
    state.miss_handlers = recording_miss_handlers(Arc::clone(misses));
    state
}

/// Whether `inner` lies wholly inside `outer`.
#[cfg(feature = "engine-host")]
fn lies_in(inner: NonNull<[u8]>, outer: NonNull<[u8]>) -> bool {
    let (start, base) = (
        inner.cast::<u8>().as_ptr() as usize,
        outer.cast::<u8>().as_ptr() as usize,
    );
    start >= base && start + inner.len() <= base + outer.len()
}

/// A machine over a span its host lends holds samples back in that span, and a sample its ring
/// has no room for under `Overflow::EvictOldest` gives up the wait: what the source holds goes on,
/// its hole a miss, and then it. The span takes two samples of up to 32 bytes, each sample here
/// taking ten. Turned red by a ring laid in any other bytes, or a full ring that drops the sample.
#[cfg(feature = "engine-host")]
#[test]
fn a_lent_hold_back_that_evicts_gives_up_the_wait_when_full() {
    let bytes = hold_back_bytes(2, 32).expect("a span of two samples");
    let mut words = vec![u64::MAX; bytes.div_ceil(8)];
    let span = span_of(&mut words, bytes);
    let (delivered, misses) = (
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let mut place = Box::<State>::new_uninit();
    // SAFETY: the test's words, reached by nothing but the state, which is dropped before them.
    let state = unsafe { over_lent(&mut place, span, Overflow::EvictOldest, &delivered, &misses) };
    assert!(lies_in(state.ring(), span), "the ring is in the lent bytes");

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

/// A machine whose lent ring refuses new samples keeps what it holds when full: the new sample is
/// neither held nor delivered, and is a hole its source's recovery fills. Turned red by a refusal
/// that flushes what is held (sn 2 and 3 delivered before sn 1) or delivers the refused sample.
#[cfg(feature = "engine-host")]
#[test]
fn a_lent_hold_back_that_refuses_keeps_what_it_holds_when_full() {
    let bytes = hold_back_bytes(2, 32).expect("a span of two samples");
    let mut words = vec![u64::MAX; bytes.div_ceil(8)];
    let span = span_of(&mut words, bytes);
    let (delivered, misses) = (
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let mut place = Box::<State>::new_uninit();
    // SAFETY: as the test above's.
    let state = unsafe { over_lent(&mut place, span, Overflow::RefuseNew, &delivered, &misses) };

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

/// A recovered reply whose parts each lie in one slice is handed on where it lies, taking no room
/// of the ring, and one whose parts lie walked across its answerer's memory is copied whole into a
/// record of the ring first and handed on from there: a full ring that refuses new samples admits
/// the one-slice reply that fills its hole, and refuses a walked one it has no room to copy.
/// Turned red by a one-slice reply copied into the ring (refused while it is full), or a walked
/// one read as its first slice alone.
#[cfg(feature = "engine-host")]
#[test]
fn a_recovered_reply_is_read_where_it_lies_or_copied_whole_into_the_ring() {
    use wz_session_core::byte_run::{RunRef, RunWalk};
    use wz_session_core::reply_sink::{ReplyKind, ReplyRef};

    struct Two(&'static [u8], &'static [u8]);
    impl RunWalk for Two {
        fn len(&self) -> usize {
            self.0.len() + self.1.len()
        }
        fn each(&self, f: &mut dyn FnMut(&[u8])) {
            f(self.0);
            f(self.1);
        }
    }
    let bytes = hold_back_bytes(2, 32).expect("a span of two samples");
    let mut words = vec![u64::MAX; bytes.div_ceil(8)];
    let span = span_of(&mut words, bytes);
    let (delivered, misses) = (
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let mut place = Box::<State>::new_uninit();
    // SAFETY: as `a_lent_hold_back_that_evicts_gives_up_the_wait_when_full`'s.
    let state = unsafe { over_lent(&mut place, span, Overflow::RefuseNew, &delivered, &misses) };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&seen);
    state.on_sample = OnSample::boxed(owned_samples(Box::new(move |s: Sample| {
        into.lock()
            .unwrap()
            .push((s.source_info.unwrap().sn, s.payload.as_slice().to_vec()))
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
    let walked = Two(b"\x01", b"one");
    let walked_one = ReplyRef {
        payload: RunRef::Walked(&walked),
        source_info: Some(&one),
        ..ReplyRef::new(1, "demo/data", ReplyKind::Put, &[])
    };
    let _ = state.handle_recovered_reply(&walked_one, NOW);
    assert_eq!(
        sns(),
        [0],
        "a walked reply the full ring cannot copy is refused"
    );

    let flat_one = ReplyRef {
        source_info: Some(&one),
        ..ReplyRef::new(1, "demo/data", ReplyKind::Put, &b"\x01one"[..])
    };
    let _ = state.handle_recovered_reply(&flat_one, NOW);
    assert_eq!(
        sns(),
        [0, 1, 2, 3],
        "the one-slice reply needs no room of the ring"
    );

    let four = SourceInfo::new(&[0x02], 7, 4);
    let walked = Two(b"\x04", b"four");
    let walked_four = ReplyRef {
        payload: RunRef::Walked(&walked),
        source_info: Some(&four),
        ..ReplyRef::new(4, "demo/data", ReplyKind::Put, &[])
    };
    let _ = state.handle_recovered_reply(&walked_four, NOW);
    assert_eq!(
        seen.lock().unwrap().last(),
        Some(&(4, b"\x04four".to_vec())),
        "a walked reply with room is copied whole"
    );
    assert!(misses.lock().unwrap().is_empty());
    // SAFETY: as the test above's.
    unsafe { place.assume_init_drop() };
}

/// A timestamped sample a full lent ring refuses is neither held nor delivered, and, having no
/// source a miss listener could be told of, is counted lost on the subscriber; what is held goes
/// on at the history's end. Turned red by a refusal of no number that is not counted, or one that
/// flushes or delivers.
#[cfg(feature = "engine-host")]
#[test]
fn a_timestamped_sample_a_full_ring_refuses_is_counted_lost() {
    let bytes = hold_back_bytes(2, 32).expect("a span of two samples");
    let mut words = vec![u64::MAX; bytes.div_ceil(8)];
    let span = span_of(&mut words, bytes);
    let (delivered, misses) = (
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let mut place = Box::<State>::new_uninit();
    // SAFETY: as the test above's.
    let state = unsafe { over_lent(&mut place, span, Overflow::RefuseNew, &delivered, &misses) };
    let times = Arc::new(Mutex::new(Vec::new()));
    let t = Arc::clone(&times);
    state.on_sample = OnSample::boxed(owned_samples(Box::new(move |s: Sample| {
        t.lock()
            .unwrap()
            .push(s.timestamp.expect("a timestamped sample").time)
    })));
    state.global_pending_queries = 1;

    for time in [100, 200, 300] {
        assert!(state.ingest(timestamped(time, 0), true, NOW).is_none());
    }
    assert!(times.lock().unwrap().is_empty(), "nothing goes on early");
    assert_eq!(state.unattributed_losses(), 1, "the third is refused");
    state.finish_history();
    assert_eq!(*times.lock().unwrap(), [100, 200]);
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

/// A hold-back span is laid out as its ring and, after it, the queue sized for the most records
/// that ring holds, inside the span: the build's span holds a ring of at least the build's bytes,
/// and a span sized for some samples a ring of the bytes a lent cache of them takes. Turned red by
/// a queue sized for another ring, laid over the ring or past the span's end.
#[cfg(feature = "engine-host")]
#[test]
fn a_hold_back_span_is_its_ring_then_the_queue_that_ring_needs() {
    use crate::advanced_subscriber::ring::most_records;
    fn laid_out(span: NonNull<[u8]>) -> Carved {
        let carved = carve(span);
        let records = most_records(carved.ring.len());
        assert_eq!(carved.records, records);
        assert_eq!(
            carved.kept.1,
            2 * records + 4 * caps::MAX_ADVANCED_SOURCES + 4
        );
        let ring_end = carved.ring.cast::<u8>().as_ptr() as usize + carved.ring.len();
        let kept_at = carved.kept.0.as_ptr() as usize;
        assert!(kept_at >= ring_end, "the queue lies after the ring");
        let end = kept_at + carved.kept.1 * core::mem::size_of::<Option<KeptOut>>();
        assert!(end <= span.cast::<u8>().as_ptr() as usize + span.len());
        carved
    }
    let mut inline = Box::new(PendingSpan::empty());
    let carved = laid_out(PendingSpan::at(NonNull::from(&mut *inline)));
    let built = caps::ADVANCED_SUBSCRIBER_PENDING_BYTES;
    assert!(carved.ring.len() >= built);
    assert!(carved.ring.len() <= span_aligned(built).expect("the build's span"));

    for (samples, sample_bytes) in [(1, 0), (2, 32), (16, 200)] {
        let bytes = hold_back_bytes(samples, sample_bytes).expect("a span of the samples");
        let mut words = vec![0u64; bytes.div_ceil(8)];
        let carved = laid_out(span_of(&mut words, bytes));
        assert!(
            carved.ring.len()
                >= crate::advanced_subscriber::ring::span_for(samples, sample_bytes)
                    .expect("a ring"),
            "the ring of {samples} samples of {sample_bytes} bytes"
        );
    }
}

/// What one entry of the staging's queue of what the walks keep takes, on a 64-bit target: every hold-back span carries `kept_outs` of them, so a field added to `KeptOut` or to
/// what it carries (`Ask`, `EntityGlobalId`) grows every span by that many times its bytes, and
/// this says so before a span size does. Turned red by any such growth.
#[cfg(all(feature = "engine-host", target_pointer_width = "64"))]
#[test]
fn a_staging_entry_takes_the_bytes_a_span_is_sized_by() {
    assert_eq!(core::mem::size_of::<Option<KeptOut>>(), 56);
}

/// A hole the staging keeps joins the last hole of its source while no sample of that source was
/// kept after it, so a source's holes stay in their order with its samples; another source's
/// sample between them does not part them. Holes of distinct sources past `holes_bound` are
/// counted on the subscriber, and what was kept goes out in the order kept. Turned red by a hole
/// joined across a sample of its source (`Staging::keep_hole`), one kept past the bound, or one
/// past it neither kept nor counted.
#[cfg(feature = "engine-host")]
#[test]
fn a_hole_joins_its_sources_last_hole_and_one_past_the_bound_is_counted() {
    let bytes = hold_back_bytes(1, 0).expect("a span of one record");
    let mut words = vec![0u64; bytes.div_ceil(8)];
    let carved = carve(span_of(&mut words, bytes));
    let records = carved.records;
    // SAFETY: the test's words, which nothing else reaches while the staging stands.
    let mut staging = unsafe { Staging::over(&carved) };
    let source = |n: u8| EntityGlobalId::new(&[n], 7).expect("a one-byte zid");
    let (a, b) = (source(1), source(2));

    staging.keep_hole(a, 1);
    staging.keep_hole(b, 2);
    staging.keep_hole(a, 3);
    assert_eq!(staging.holes, 2, "a's second hole joins its first");
    assert!(staging.keep(KeptOut::Held {
        at: 0,
        source: Some(a),
    }));
    staging.keep_hole(a, 1);
    staging.keep_hole(b, 1);
    assert_eq!(
        staging.holes, 3,
        "a's held sample parts its holes, b's do not"
    );

    let bound = holes_bound(records).expect("a bound");
    let mut n = 3;
    while staging.holes < bound {
        staging.keep_hole(source(n), 1);
        n += 1;
    }
    assert_eq!(staging.lost, 0, "nothing past the bound yet");
    staging.keep_hole(source(n), 5);
    assert_eq!(staging.holes, bound, "a hole past the bound is not kept");
    assert_eq!(staging.lost, 5, "it is counted");

    let mut out = Vec::new();
    while let Some(kept) = staging.pop() {
        out.push(kept);
    }
    assert!(matches!(out[0], KeptOut::Miss { source, nb: 4 } if source == a));
    assert!(matches!(out[1], KeptOut::Miss { source, nb: 3 } if source == b));
    assert!(matches!(out[2], KeptOut::Held { at: 0, .. }));
    assert!(matches!(out[3], KeptOut::Miss { source, nb: 1 } if source == a));
    assert_eq!(out.len(), 1 + bound);
    assert_eq!(
        (staging.holes, staging.entry),
        (0, false),
        "the counts go with the pops"
    );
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
/// on in the order it was sent, the numbers before the wrap first. Turned red by a held chain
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
    let mut state = State::new(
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

/// A queue turned round its places more than once hands its values back in the order they were
/// put, holds no more than its places, and one of no places holds nothing. Turned red by a place
/// taken round the ring wrong (`Fifo::around`), which hands a value out of order, loses one or
/// reaches past the places.
#[cfg(feature = "engine-host")]
#[test]
fn a_fifo_turned_round_its_places_keeps_its_order() {
    let mut items: [Option<u32>; 3] = [None; 3];
    // SAFETY: the three entries are this queue's alone while it stands.
    let mut fifo = unsafe { Fifo::over(NonNull::from(&mut items).cast::<Option<u32>>(), 3) };
    assert!(fifo.push(1) && fifo.push(2) && fifo.push(3));
    assert!(!fifo.push(4), "a full queue refuses a value");
    let mut next_out = 1;
    for value in 4..20 {
        assert_eq!(fifo.pop(), Some(next_out));
        next_out += 1;
        assert!(fifo.push(value), "a place was let go");
        assert_eq!(
            fifo.nth_mut(2).copied(),
            Some(value),
            "the last value is the third"
        );
        assert_eq!(fifo.front(), Some(next_out));
    }
    assert_eq!(fifo.nth_mut(3), None, "no value past the length");
    for expected in next_out..20 {
        assert_eq!(fifo.pop(), Some(expected));
    }
    assert_eq!(fifo.pop(), None, "an empty queue hands nothing");

    // SAFETY: a queue of no places reaches no entry.
    let mut none = unsafe { Fifo::<u32>::over(NonNull::dangling(), 0) };
    assert!(!none.push(1), "a queue of no places is full");
    assert_eq!(none.pop(), None);
    assert_eq!(none.nth_mut(0), None);
}

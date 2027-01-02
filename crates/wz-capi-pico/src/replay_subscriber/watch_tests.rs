// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A replay subscriber whose declaration watch told of a loss, on sessions of the simulated world: the
//! watch is let go of while a publisher comes or goes, and told of the loss as the library tells it.

use alloc::sync::Arc;
use core::sync::atomic::AtomicUsize;
use std::sync::Mutex;

use wz_host_test_support::program_storage::ProgramStorage;

use super::*;
use crate::closures::zext_closure_replay_sample;
use crate::e2e::door_world::{Node, World};
use crate::e2e_receiver::{
    zext_e2e_receiver_move, zext_e2e_receiver_new, zext_e2e_receiver_options_default,
    zext_e2e_receiver_options_t, zext_owned_e2e_receiver_t,
};
use crate::query::{
    z_closure_query, z_closure_query_move, z_declare_queryable, z_loaned_query_t,
    z_owned_closure_query_t, z_owned_query_t, z_owned_queryable_t, z_query_clone, z_query_drop,
    z_query_loan, z_query_move, z_query_reply, z_query_reply_err, z_queryable_move,
    z_undeclare_queryable,
};
use crate::{
    z_bytes_copy_from_buf, z_bytes_move, z_owned_bytes_t, z_session_loan, z_view_keyexpr_from_str,
};

const KEY: &core::ffi::CStr = c"demo/replay/watched";
const REPLAY_KEY: &core::ffi::CStr = c"demo/replay/watched/ask";

/// A judge's profile and a segment profile, synthetic; no frame crosses here.
const PROFILE: &core::ffi::CStr = cr#"{"name":"watched",
  "fields":[{"name":"crc","bytes":4},{"name":"counter","bytes":2},{"name":"length","bytes":2}],
  "crc":{"field":"crc","width":32,"poly":"0x1EDC6F41","init":"0xFFFFFFFF","refin":true,
         "refout":true,"xorout":"0xFFFFFFFF","cover":["counter","length","@payload"]},
  "length":{"field":"length","counts":"frame"},
  "counter":{"field":"counter","max_gap":3,"timeout_ms":60000}}"#;
const SEGMENTS: &core::ffi::CStr = cr#"{"name":"watched-pieces","segments":{"fields":[
  {"name":"mark","bytes":1,"equals":"0x7E"},{"name":"source","bytes":2},{"name":"seq","bytes":2},
  {"name":"whole","bytes":2},{"name":"pos","bytes":2}],
  "stream":["source"],"transfer":"seq","total":"whole","offset":"pos","total_max":1024}}"#;

/// What a publisher's queryable was asked: how often, and, of one that keeps its queries, each until
/// the test lets go of it.
#[derive(Default)]
struct Asked {
    times: AtomicUsize,
    keeps: bool,
    kept: Mutex<Vec<z_owned_query_t>>,
}

unsafe extern "C" fn hear_query(query: *const z_loaned_query_t, context: *mut c_void) {
    let asked = &*context.cast_const().cast::<Asked>();
    asked.times.fetch_add(1, Ordering::Relaxed);
    if asked.keeps {
        let mut kept: z_owned_query_t = core::mem::zeroed();
        assert_eq!(z_query_clone(&mut kept, query), Z_OK);
        asked.kept.lock().expect("no test failed in it").push(kept);
    }
}

unsafe extern "C" fn no_sample(_: *const crate::closures::zext_replay_sample_t, _: *mut c_void) {}

/// The samples a subscriber handed on, in their order.
type Heard = Mutex<Vec<Vec<u8>>>;

/// Keep the frame of a sample, taken from the heap whatever the test refuses the subscriber.
unsafe extern "C" fn keep_sample(
    sample: *const crate::closures::zext_replay_sample_t,
    context: *mut c_void,
) {
    let heard = &*context.cast_const().cast::<Heard>();
    let sample = &*sample.cast::<zext_replay_sample_t>();
    let frame = bytes_arg(sample.frame, sample.len);
    wz_heap::test_heap::uncounted(|| {
        heard
            .lock()
            .expect("no test failed in it")
            .push(frame.to_vec());
    });
}

/// What a sample said of its judgment, with the verdict it pointed at; `None` of one that pointed
/// at none.
type Judged = Mutex<Option<(bool, zext_e2e_verdict_t)>>;

unsafe extern "C" fn keep_verdict(
    sample: *const crate::closures::zext_replay_sample_t,
    context: *mut c_void,
) {
    let judged = &*context.cast_const().cast::<Judged>();
    let sample = &*sample.cast::<zext_replay_sample_t>();
    *judged.lock().expect("no test failed in it") = sample
        .verdict
        .as_ref()
        .map(|verdict| (sample.judged, *verdict));
}

/// The listening session of `world`, its config stating `policy` as `value`.
fn listening_under(
    world: &Arc<World>,
    policy: &'static core::ffi::CStr,
    value: &'static core::ffi::CStr,
) -> Node {
    world.configure_next_open(move |config| {
        // SAFETY: the config the open is about to consume, loaned, and two C strings.
        let stated = unsafe {
            crate::config_policy::zext_config_set_policy(config, policy.as_ptr(), value.as_ptr())
        };
        assert_eq!(stated, Z_OK, "a test build's domain holds it");
    });
    world.listening()
}

/// A receiver of [`PROFILE`], of one stream.
unsafe fn judge() -> zext_owned_e2e_receiver_t {
    let mut judge: zext_e2e_receiver_options_t = core::mem::zeroed();
    judge.struct_size = core::mem::size_of::<zext_e2e_receiver_options_t>();
    zext_e2e_receiver_options_default(&mut judge);
    judge.streams = 1;
    let mut receiver: zext_owned_e2e_receiver_t = core::mem::zeroed();
    assert_eq!(
        zext_e2e_receiver_new(
            &mut receiver,
            PROFILE.as_ptr(),
            core::ptr::null(),
            &judge,
            core::ptr::null_mut(),
        ),
        Z_OK
    );
    receiver
}

/// The closure that hands each sample to `call` with `context`.
unsafe fn hands_to(
    call: unsafe extern "C" fn(*const crate::closures::zext_replay_sample_t, *mut c_void),
    context: *mut c_void,
) -> zext_owned_closure_replay_sample_t {
    let mut callback: zext_owned_closure_replay_sample_t = core::mem::zeroed();
    assert_eq!(
        zext_closure_replay_sample(&mut callback, Some(call), None, context),
        Z_OK
    );
    callback
}

unsafe extern "C" fn no_event<E>(_: *const E, _: *mut c_void) {}

/// A publisher as the subscriber meets it: a session with a queryable on the replay key.
struct Publisher {
    node: Node,
    queryable: z_owned_queryable_t,
    asked: Box<Asked>,
}

impl Publisher {
    /// One that dials the listener of `world`, its declaration told once this returns.
    fn dial(world: &Arc<World>) -> Self {
        Self::hearing(world, Asked::default())
    }

    /// One whose queryable keeps the queries it is asked, whose answers the test sends and ends.
    fn dial_keeping(world: &Arc<World>) -> Self {
        let keeps = true;
        Self::hearing(
            world,
            Asked {
                keeps,
                ..Asked::default()
            },
        )
    }

    fn hearing(world: &Arc<World>, asked: Asked) -> Self {
        let node = world.dialling();
        let asked = Box::new(asked);
        // SAFETY: zeroed blocks are the null ones, which the doors write; the count outlives the
        // queryable (`Self::leave`).
        let queryable = unsafe {
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, REPLAY_KEY.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            let context = core::ptr::from_ref(&*asked).cast_mut().cast::<c_void>();
            assert_eq!(
                z_closure_query(&mut closure, Some(hear_query), None, context),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&*node),
                    &mut queryable,
                    z_view_keyexpr_loan(&key),
                    z_closure_query_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            queryable
        };
        world.turns_to_rest();
        Self {
            node,
            queryable,
            asked,
        }
    }

    fn asked(&self) -> usize {
        self.asked.times.load(Ordering::Relaxed)
    }

    /// Answer the query it keeps with a sample, or with `error`; told once this returns.
    fn answer(&self, world: &World, error: Option<&[u8]>) {
        {
            let kept = self.asked.kept.lock().expect("no test failed in it");
            let of = error.unwrap_or(b"a sample");
            // SAFETY: zeroed blocks are the null ones, which the doors write; the query is kept.
            let replied = unsafe {
                let query = z_query_loan(kept.first().expect("a kept query"));
                let mut payload: z_owned_bytes_t = core::mem::zeroed();
                assert_eq!(
                    z_bytes_copy_from_buf(&mut payload, of.as_ptr(), of.len()),
                    Z_OK
                );
                if error.is_some() {
                    z_query_reply_err(query, z_bytes_move(&mut payload), core::ptr::null())
                } else {
                    let mut key: z_view_keyexpr_t = core::mem::zeroed();
                    assert_eq!(z_view_keyexpr_from_str(&mut key, REPLAY_KEY.as_ptr()), Z_OK);
                    z_query_reply(
                        query,
                        z_view_keyexpr_loan(&key),
                        z_bytes_move(&mut payload),
                        core::ptr::null(),
                    )
                }
            };
            assert_eq!(replied, Z_OK);
        }
        world.turns_to_rest();
    }

    /// Let go of the queries it keeps, their ends told once this returns.
    fn finish(&self, world: &World) {
        let kept = core::mem::take(&mut *self.asked.kept.lock().expect("no test failed in it"));
        for mut query in kept {
            // SAFETY: a query kept by `hear_query`, let go of once.
            unsafe { z_query_drop(z_query_move(&mut query)) };
        }
        world.turns_to_rest();
    }

    /// Undeclare the queryable, the undeclaration told once this returns.
    fn leave(&mut self, world: &World) {
        // SAFETY: the queryable declared above, let go of once: gone, the door finds none.
        unsafe { z_undeclare_queryable(z_queryable_move(&mut self.queryable)) };
        world.turns_to_rest();
    }
}

/// How often each publisher of `of` was asked: a get of these sessions is asked of every node that
/// stands, so the first counts them all.
fn asked<const N: usize>(of: [&Publisher; N]) -> [usize; N] {
    of.map(Publisher::asked)
}

/// A subscriber with `rows` rows for publishers, on the listening session of a world.
struct Watched {
    world: Arc<World>,
    node: Node,
    subscriber: zext_owned_replay_subscriber_t,
    storage: ProgramStorage,
}

impl Watched {
    fn listen(rows: usize) -> Self {
        Self::listen_asking(rows, 0)
    }

    /// One that asks `most` publishers at once at most, 0 for as many as its session lets it.
    fn listen_asking(rows: usize, most: usize) -> Self {
        Self::listen_by(rows, most, |_| core::ptr::null())
    }

    /// One whose deadlines are the time's of its world, as its session's are.
    fn listen_on_world_time(rows: usize) -> Self {
        Self::listen_by(rows, 0, World::time_base)
    }

    fn listen_by(rows: usize, most: usize, time: impl FnOnce(&World) -> TimeBaseLoan) -> Self {
        let world = World::new();
        let node = world.listening();
        // SAFETY: a closure of a function that reads no context.
        let callback = unsafe { hands_to(no_sample, core::ptr::null_mut()) };
        Self::over(world, node, (rows, most), time, callback)
    }

    /// One of a single row whose session states `policy` as `value`, and which keeps each sample it
    /// hands on in `heard`, whose test keeps it until the subscriber went.
    fn hearing(
        policy: &'static core::ffi::CStr,
        value: &'static core::ffi::CStr,
        heard: &Heard,
    ) -> Self {
        let world = World::new();
        let node = listening_under(&world, policy, value);
        let context = core::ptr::from_ref(heard).cast_mut().cast();
        // SAFETY: the function reads a `Heard`, which the caller keeps.
        let callback = unsafe { hands_to(keep_sample, context) };
        Self::over(world, node, (1, 0), |_| core::ptr::null(), callback)
    }

    /// One of a single row whose closure counts in `drops` the runs of its drop.
    fn counting(drops: &AtomicUsize) -> Self {
        let world = World::new();
        let node = world.listening();
        let context = core::ptr::from_ref(drops).cast_mut().cast();
        // SAFETY: a closure of a function that reads no context, whose drop reads the count.
        let callback = unsafe {
            let mut callback: zext_owned_closure_replay_sample_t = core::mem::zeroed();
            assert_eq!(
                zext_closure_replay_sample(
                    &mut callback,
                    Some(no_sample),
                    Some(count_drop),
                    context
                ),
                Z_OK
            );
            callback
        };
        Self::over(world, node, (1, 0), |_| core::ptr::null(), callback)
    }

    fn over(
        world: Arc<World>,
        node: Node,
        (rows, max_in_flight): (usize, usize),
        time: impl FnOnce(&World) -> TimeBaseLoan,
        mut callback: zext_owned_closure_replay_sample_t,
    ) -> Self {
        // SAFETY: zeroed blocks are the null ones, which the doors write; the storage goes after
        // the subscriber (`Self::end`).
        unsafe {
            let mut receiver = judge();
            let options = zext_replay_subscriber_options_t {
                slot_count: rows,
                max_in_flight,
                held_count: 1,
                held_cell: 64,
                progress_ms: 3_000,
                round_ms: 9_000,
                segment_profile: SEGMENTS.as_ptr(),
                time_base: time(&world),
                ..zext_replay_subscriber_options_t::default()
            };
            let mut len = 0;
            assert_eq!(
                zext_replay_subscriber_storage_size(&options, &mut len),
                Z_OK
            );
            let storage = ProgramStorage::holding(len, 1);
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, KEY.as_ptr()), Z_OK);
            let mut subscriber = zext_owned_replay_subscriber_t::null_value();
            assert_eq!(
                zext_replay_subscriber_new_in(
                    &mut subscriber,
                    storage.at(),
                    storage.bytes(),
                    z_session_loan(&*node),
                    z_view_keyexpr_loan(&key),
                    c"/ask".as_ptr(),
                    zext_e2e_receiver_move(&mut receiver),
                    zext_closure_replay_sample_move(&mut callback),
                    &options
                ),
                Z_OK
            );
            Self {
                world,
                node,
                subscriber,
                storage,
            }
        }
    }

    fn shared(&self) -> &Counted<Shared> {
        // SAFETY: the subscriber stands until `Self::end`.
        &unsafe { handle_of(zext_replay_subscriber_loan(&self.subscriber)) }
            .expect("a live subscriber")
            .shared
    }

    /// Let go of the watch, so what is declared from here on it is not told of.
    fn blind(&self) {
        let listener =
            core::mem::replace(&mut locked(&self.shared().watch).listener, no_listener());
        // SAFETY: the subscriber's own, held by no one else.
        unsafe { undeclare(listener) };
    }

    /// Tell the subscriber its watch lost one declaration.
    fn lose(&self) {
        let event = zext_declaration_event_t {
            struct_size: core::mem::size_of::<zext_declaration_event_t>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            kind: ZEXT_DECLARATION_LOST,
            entity: ZEXT_ENTITY_QUERYABLE,
            reserved: [0; 5],
            id: 1,
            keyexpr: core::ptr::null(),
            keyexpr_len: 0,
            node: crate::zid::z_id_t::empty(),
            phase: 0,
        };
        let context = Counted::as_ptr(self.shared()).as_ptr().cast::<c_void>();
        // SAFETY: the share this borrows is the handle's, which stands for the call.
        unsafe { on_declaration(&event, context) };
        self.world.turns_to_rest();
    }

    fn poll(&self) {
        // SAFETY: a live subscriber.
        let polled =
            unsafe { zext_replay_subscriber_poll(zext_replay_subscriber_loan(&self.subscriber)) };
        assert_eq!(polled, Z_OK);
        self.world.turns_to_rest();
    }

    /// Whether the watch stands and was declared since the last loss.
    fn knows_all(&self) -> bool {
        let watch = locked(&self.shared().watch);
        // SAFETY: a local listener.
        let stands =
            unsafe { crate::decl_watch::zext_internal_declaration_listener_check(&watch.listener) };
        stands && watch.knows == self.shared().losses.load(Ordering::Relaxed)
    }

    fn counts(&self) -> zext_replay_subscriber_counts_t {
        let mut counts = zext_replay_subscriber_counts_t::default();
        // SAFETY: a live subscriber and a local struct of its size.
        let read = unsafe {
            zext_replay_subscriber_get_counts(
                zext_replay_subscriber_loan(&self.subscriber),
                &mut counts,
            )
        };
        assert_eq!(read, Z_OK);
        counts
    }

    /// The abandoned rounds, and those of them that no progress, the round's time, a full hold and an
    /// answer that was an error ended.
    fn abandoned(&self) -> [u64; 5] {
        let counts = self.counts();
        [
            counts.abandoned,
            counts.abandoned_no_progress,
            counts.abandoned_round_time,
            counts.abandoned_hold_full,
            counts.abandoned_query_failed,
        ]
    }

    /// Declare listeners on the subscriber's session until it admits no more.
    fn fill(&self) -> Vec<zext_owned_declaration_listener_t> {
        let mut others = Vec::new();
        loop {
            let mut listener = no_listener();
            // SAFETY: zeroed blocks are the null ones, which the doors write.
            let declared = unsafe {
                let mut closure: zext_owned_closure_declaration_event_t = core::mem::zeroed();
                zext_closure_declaration_event(
                    &mut closure,
                    Some(no_event),
                    None,
                    core::ptr::null_mut(),
                );
                zext_declare_declaration_listener(
                    z_session_loan(&*self.node),
                    &mut listener,
                    ZEXT_ENTITY_QUERYABLE,
                    zext_closure_declaration_event_move(&mut closure),
                    core::ptr::null(),
                )
            };
            if declared != Z_OK {
                return others;
            }
            others.push(listener);
            assert!(others.len() < 64, "a session bounds its listeners");
        }
    }

    /// Drop the subscriber.
    fn let_go(&mut self) {
        // SAFETY: the subscriber made above, whose second drop does nothing.
        unsafe { zext_replay_subscriber_drop(zext_replay_subscriber_move(&mut self.subscriber)) };
    }

    fn end(mut self, publishers: impl IntoIterator<Item = Publisher>) {
        self.let_go();
        let mut nodes = vec![self.node];
        for mut publisher in publishers {
            publisher.leave(&self.world);
            nodes.push(publisher.node);
        }
        self.world.end(nodes);
    }
}

/// A sample of a stream the receiver judges none of points at a verdict of zeros that states its size,
/// so a program reads one whatever `judged` says. Turned red by a sample that points at none.
#[test]
fn a_sample_no_judge_judged_points_at_a_verdict_of_zeros() {
    let judged = Judged::default();
    let world = World::new();
    let node = world.listening();
    let context = core::ptr::from_ref(&judged).cast_mut().cast();
    // SAFETY: the function reads a `Judged`, which outlives the subscriber.
    let callback = unsafe { hands_to(keep_verdict, context) };
    let watched = Watched::over(world, node, (1, 0), |_| core::ptr::null(), callback);
    {
        let mut state = locked(&watched.shared().state);
        // The receiver was made with one stream, the first.
        state.outlet.stream = 1;
        state.outlet.hand_on(b"a frame", None, None);
    }
    watched.end([]);
    assert_eq!(
        *judged.lock().expect("no test failed in it"),
        Some((false, zext_e2e_verdict_t::default()))
    );
}

/// A publisher whose declaration the watch lost is asked once the watch tells of the loss, one asked
/// before is not asked again, and one whose going was lost gives its row to the next. Turned red by a
/// loss that is counted alone, or by a watch declared again whose first events are read as new
/// declarations.
#[test]
fn a_publisher_the_watch_lost_is_asked_once_the_loss_is_told() {
    let watched = Watched::listen(2);
    let mut first = Publisher::dial(&watched.world);
    assert_eq!(first.asked(), 1);

    watched.blind();
    let second = Publisher::dial(&watched.world);
    assert_eq!(asked([&first, &second]), [1, 0], "CONTROL: unheard");
    watched.lose();
    assert_eq!(asked([&first, &second]), [2, 1], "each get is every node's");
    assert!(watched.knows_all());

    watched.blind();
    first.leave(&watched.world);
    watched.lose();
    let third = Publisher::dial(&watched.world);
    assert_eq!(
        asked([&first, &second, &third]),
        [2, 2, 1],
        "in the first's row"
    );
    let counts = watched.counts();
    assert_eq!((counts.declarations_lost, counts.table_full), (2, 0));
    watched.end([first, second, third]);
}

/// The door hands each count of the abandoned rounds as its own, their sum as `abandoned`, and all of
/// them 0 while none was lost: here 2 of no progress, 3 of the round's time, 1 of a full hold (it
/// holds for the first round alone) and 4 of an answer that was an error, of a round that holds back
/// whatever the build's sessions do. Turned red by a count handed in another's place.
#[test]
fn an_abandoned_round_is_told_by_what_ended_it() {
    let watched = Watched::listen(1);
    // The subscriber's round never gives its storage back, which it may read until it is dropped.
    let round = ReplaySubscriber::new(
        Box::leak(Box::new([PublisherSlot::EMPTY])),
        Box::leak(Box::new([0; 68])),
        64,
        Deadlines {
            progress: 3_000,
            round: 9_000,
        },
        Quota::at_most(1),
        wz_session_core::policy::ReplayLiveBeforeAnswer::HoldBack,
        None,
    );
    locked(&watched.shared().state).round = Some(round.expect("storage enough"));
    assert_eq!(watched.abandoned(), [0; 5], "CONTROL: none was lost");
    let drive = |rounds: u32, end: &dyn Fn(&mut ReplaySubscriber<'static>, u32)| {
        for round in 0..rounds {
            let from = 100_000 * (round + 1);
            let mut state = locked(&watched.shared().state);
            let sub = state.round.as_mut().expect("a live subscriber");
            assert_eq!(sub.appeared(&[0xc1], 1, Some(from)), Ok(Some(0)));
            end(sub, from);
            sub.query_ended(0, Some(from + 50_000));
        }
    };
    drive(1, &|sub, _| {
        assert_eq!(sub.live(&[0; 65]), LiveFate::Deliver, "longer than a cell");
    });
    drive(2, &|sub, from| assert!(sub.poll(Some(from + 3_000))));
    drive(3, &|sub, from| {
        for at in [2_900, 5_800, 8_700] {
            sub.reply(0, Some(from + at));
        }
        assert!(sub.poll(Some(from + 9_000)));
    });
    drive(4, &|sub, _| sub.reply_failed(0));
    drive(1, &|_, _| ());
    assert_eq!(watched.abandoned(), [10, 2, 3, 1, 4]);
    watched.end([]);
}

/// A round whose replies come all the while is ended by its time, whenever the program polls: as its
/// time passed, a little later, or later than the time a round waits for a reply too, before the
/// session steps or after its get timed out. A get that hears no reply is ended by no progress the same.
/// The CONTROL is a peer's error, ended by it before the time passed though it says what a get's own
/// deadline says. Turned red by a get's own deadline read as an error a peer answered, or by a cause
/// read from the time of the poll.
#[test]
fn a_round_is_counted_under_its_time_whenever_the_program_polls() {
    // The round lasts 9 s and waits 3 s for a reply; the last reply comes 8 s in, or none does.
    for (replies, counted) in [(4, [1, 0, 1, 0, 0]), (0, [1, 1, 0, 0, 0])] {
        for (late, polled_first) in [
            (0, true),
            (90, false),
            (90, true),
            (3_500, false),
            (3_500, true),
        ] {
            let watched = Watched::listen_on_world_time(1);
            let publisher = Publisher::dial_keeping(&watched.world);
            assert_eq!(publisher.asked(), 1);
            for _ in 0..4 {
                watched.world.advance_ms(2_000);
                if replies > 0 {
                    publisher.answer(&watched.world, None);
                } else {
                    watched.world.turns_to_rest();
                }
            }
            assert_eq!(watched.abandoned(), [0; 5], "CONTROL: nothing judged it");
            watched.world.advance_ms(1_000 + late);
            if !polled_first {
                // A step acts on the get's deadline, which a world at rest is not turned for.
                watched.world.turn();
            }
            watched.poll();
            let of = (replies, late, polled_first);
            assert_eq!(watched.abandoned(), counted, "{of:?}");
            publisher.finish(&watched.world);
            assert_eq!(watched.abandoned(), counted, "{of:?}: once");
            watched.end([publisher]);
        }
    }

    let watched = Watched::listen_on_world_time(1);
    let publisher = Publisher::dial_keeping(&watched.world);
    publisher.answer(&watched.world, Some(b"Timeout"));
    publisher.finish(&watched.world);
    assert_eq!(watched.abandoned(), [1, 0, 0, 0, 1], "CONTROL: a peer's");
    watched.end([publisher]);
}

/// Where the session admits no listener more, a loss told keeps the watch that told it, and the next
/// poll declares it again in its own place. Turned red by a watch let go of with none in its place, or
/// a loss forgotten once the watch was refused.
#[test]
fn a_watch_refused_a_second_place_is_declared_again_by_a_poll() {
    let watched = Watched::listen(4);
    let first = Publisher::dial(&watched.world);
    let mut others = watched.fill();
    watched.lose();
    assert!(!watched.knows_all(), "CONTROL: refused");
    let second = Publisher::dial(&watched.world);
    assert_eq!(asked([&first, &second]), [2, 1], "the old one stands");
    assert!(!watched.knows_all(), "and is refused at its next event too");

    watched.poll();
    assert!(watched.knows_all());
    assert_eq!(asked([&first, &second]), [2, 1], "not asked again");
    let third = Publisher::dial(&watched.world);
    assert_eq!(asked([&first, &second, &third]), [3, 2, 1]);
    for listener in others.drain(..) {
        // SAFETY: a listener declared above, let go of once.
        unsafe { undeclare(listener) };
    }
    watched.end([first, second, third]);
}

/// A watch declared again from inside its own call, as the session hands it an event, tells what the
/// peers hold once that call returned, and the old one is let go of whole. Turned red by a publisher
/// asked twice for one declaration, or a share of the subscriber the old watch keeps.
#[test]
fn a_watch_is_declared_again_from_inside_its_own_call() {
    let watched = Watched::listen(4);
    let first = Publisher::dial(&watched.world);
    let shares = Counted::holders(watched.shared());
    watched.shared().losses.fetch_add(1, Ordering::Relaxed);
    let second = Publisher::dial(&watched.world);
    assert!(watched.knows_all(), "at the event of the second");
    assert_eq!(asked([&first, &second]), [2, 1]);
    assert_eq!(Counted::holders(watched.shared()), shares);
    let third = Publisher::dial(&watched.world);
    assert_eq!(
        asked([&first, &second, &third]),
        [3, 2, 1],
        "the new one stands"
    );
    watched.end([first, second, third]);
}

/// A subscriber of pieces is refused each allocation of its making by the code of a full heap, and
/// left null, its receiver and its closure dropped. Turned red by an allocation that ends the program
/// when it is refused.
#[test]
fn a_full_heap_is_answered_by_the_making_of_a_subscriber() {
    let world = World::new();
    let node = listening_under(&world, c"replay-reply-shape", c"segmented");
    let made = refused_in_turn(&world, &node, || ());
    assert!(made > 0, "CONTROL: a subscriber is made on the heap");
    world.end([node]);
}

/// One made while publishers stand asks them before it is made, and asking takes nothing from the heap:
/// what it needs was taken with the subscriber. Turned red by a query whose place is allocated as it is
/// asked, which a full heap leaves unasked.
#[test]
fn asking_the_publishers_that_stand_takes_no_memory() {
    let world = World::new();
    let node = world.listening();
    let alone = refused_in_turn(&world, &node, || ());
    let publishers = [
        Publisher::dial_keeping(&world),
        Publisher::dial_keeping(&world),
    ];
    let asking = refused_in_turn(&world, &node, || {
        for publisher in &publishers {
            publisher.finish(&world);
        }
    });
    assert_eq!(asking, alone);
    let mut nodes = vec![node];
    for mut publisher in publishers {
        assert!(publisher.asked() > 0, "CONTROL: asked by the last at least");
        publisher.leave(&world);
        nodes.push(publisher.node);
    }
    world.end(nodes);
}

/// A subscriber that is made has asked the publisher that stands, whichever allocation of its making is
/// refused; any other is answered the code of a full heap. The CONTROL is the making no refusal reaches.
/// Turned red by a query refused its memory that the making answers `Z_OK` over: the publisher is never
/// asked for what it kept, and nothing says so.
#[test]
fn a_subscriber_made_has_asked_the_publisher_that_stands_whatever_memory_is_refused() {
    let world = World::new();
    let node = world.listening();
    let mut publisher = Publisher::dial_keeping(&world);
    let (mut given, mut reached) = (0, true);
    while reached {
        let before = publisher.asked();
        let mut asked = 0;
        let code;
        (code, reached) = with_options(&world, |options| {
            make(&node, options, given, || {
                world.turns_to_rest();
                asked = publisher.asked() - before;
            })
        });
        publisher.finish(&world);
        if code == Z_OK {
            assert_eq!(asked, 1, "made with allocation {given} refused: {reached}");
        } else {
            assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY, "allocation {given}");
            assert!(reached, "CONTROL: nothing was refused");
        }
        given += 1;
    }
    assert!(given > 1, "CONTROL: its making takes memory");
    publisher.leave(&world);
    world.end([node, publisher.node]);
}

/// Get on `node` what never comes back, each query lost on its way, until the session holds as many gets
/// as it admits, the next refused as one there is no memory for: the token that ends them all. The next
/// batch of the world is lost too, the refused get having sent none.
fn fill_gets(world: &World, node: &Node) -> QueriesToken {
    let token = QueriesToken::new().expect("a token's room");
    let mut waiting = 0;
    loop {
        world.lose_batch(0);
        // SAFETY: zeroed blocks are the null ones, which the doors write.
        let code = unsafe {
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, REPLAY_KEY.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                z_closure_reply(&mut closure, None, None, core::ptr::null_mut()),
                Z_OK
            );
            let mut options: z_get_options_t = core::mem::zeroed();
            z_get_options_default(&mut options);
            token.with(|handle| {
                options.cancellation_token = handle;
                crate::get::z_get(
                    z_session_loan(&**node),
                    z_view_keyexpr_loan(&key),
                    core::ptr::null(),
                    z_closure_reply_move(&mut closure),
                    &mut options,
                )
            })
        };
        if code != Z_OK {
            assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
            break;
        }
        waiting += 1;
        assert!(
            waiting <= wz_session_core::caps::MAX_PENDING_QUERIES,
            "a session bounds its gets"
        );
        world.turn();
    }
    assert!(waiting > 0, "CONTROL: a get within the bound");
    token
}

/// A subscriber whose session has no room to ask a publisher that stands is not made: the call answers
/// the refusal of the query, and nothing of the subscriber is left. The CONTROL is one made once the
/// session has room. Turned red by a query refused that the making answers `Z_OK` over.
#[test]
fn a_subscriber_that_could_not_ask_a_publisher_that_stands_is_not_made() {
    let world = World::new();
    let node = world.listening();
    let publisher = Publisher::dial_keeping(&world);
    let others = fill_gets(&world, &node);
    with_options(&world, |options| {
        let refused = make(&node, options, usize::MAX, || ());
        assert_eq!(refused.0, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        world.turns_to_rest();
        assert_eq!(publisher.asked(), 0, "CONTROL: not asked");
        others.cancel();
        let made = make(&node, options, usize::MAX, || world.turns_to_rest());
        assert_eq!(made.0, Z_OK);
        assert_eq!(publisher.asked(), 1);
    });
    world.turns_to_rest();
    publisher.finish(&world);
    let mut publisher = publisher;
    publisher.leave(&world);
    world.end([node, publisher.node]);
}

/// Count a drop of the program's closure.
unsafe extern "C" fn count_drop(context: *mut c_void) {
    (*context.cast_const().cast::<AtomicUsize>()).fetch_add(1, Ordering::Relaxed);
}

/// How many allocations the making of a subscriber on `node` asks for, each refused alone in a
/// making of its own ([`wz_heap::test_heap::each_refused`]); `between` runs after each.
fn refused_in_turn(world: &Arc<World>, node: &Node, between: impl Fn()) -> usize {
    with_options(world, |options| {
        wz_heap::test_heap::each_refused(&Z_OK, &Z_ERR_SYSTEM_OUT_OF_MEMORY, |given| {
            let answer = make(node, options, given, || ());
            world.turns_to_rest();
            between();
            answer
        })
    })
}

/// `run`, handed the options of a subscriber of two rows and pieces.
fn with_options<R>(world: &World, run: impl FnOnce(&zext_replay_subscriber_options_t) -> R) -> R {
    run(&zext_replay_subscriber_options_t {
        slot_count: 2,
        held_count: 1,
        held_cell: 64,
        progress_ms: 3_000,
        round_ms: 9_000,
        segment_profile: SEGMENTS.as_ptr(),
        time_base: World::time_base(world),
        ..zext_replay_subscriber_options_t::default()
    })
}

/// Drop the subscriber `subscriber` points at.
unsafe extern "C" fn drop_it(subscriber: *mut c_void) {
    let subscriber = subscriber.cast::<zext_owned_replay_subscriber_t>();
    zext_replay_subscriber_drop(zext_replay_subscriber_move(&mut *subscriber));
}

/// A subscriber let go of by `drop_by` while a callback of its query runs: the place of that query lies
/// in the program's storage, so the closure, whose drop gives the storage back, is kept until the
/// callback let go, and the storage is written only after.
fn the_closure_waits_for_the_querys_callback(drop_by: unsafe fn(*mut c_void)) {
    let drops = AtomicUsize::new(0);
    let mut watched = Watched::counting(&drops);
    let place = &watched.shared().places.all()[0];
    let context = core::ptr::from_ref(place).cast_mut().cast::<c_void>();
    let share = share_out(watched.shared().clone());
    place.share.store(share, Ordering::Release);
    let (at, bytes) = (watched.storage.at().cast::<u8>(), watched.storage.bytes());
    let lent = at..at.wrapping_add(bytes);
    assert!(lent.contains(&context.cast()), "the place is lent");
    // SAFETY: a live subscriber, and the callbacks of a query of its one row,
    // which holds a share; the storage is written only once the closure's drop ran.
    unsafe {
        let subscriber = core::ptr::addr_of_mut!(watched.subscriber).cast::<c_void>();
        drop_by(subscriber);
        assert_eq!(
            drops.load(Ordering::Relaxed),
            0,
            "a query's callback runs yet"
        );
        on_reply_end(crate::get_end::ZEXT_GET_REFUSED, context);
        on_reply_drop(context);
        assert_eq!(drops.load(Ordering::Relaxed), 1, "the last callback let go");
        at.write_bytes(0xff, bytes);
    }
    watched.end([]);
}

/// Each publisher's query has its place in the program's storage, and a subscriber dropped while a
/// callback of that query runs keeps the program's closure until it let go: a program does not free the
/// storage because the drop returned. Turned red by a place outside the storage, or a closure dropped with
/// the subscriber.
#[test]
fn a_drop_while_a_querys_callback_runs_keeps_the_closure_until_it_let_go() {
    // SAFETY: the subscriber the body makes.
    the_closure_waits_for_the_querys_callback(|subscriber| unsafe { drop_it(subscriber) });
}

/// The same for a drop made inside a callback of the library.
#[test]
fn a_drop_inside_a_callback_keeps_the_closure_until_the_querys_callback_let_go() {
    // SAFETY: as above.
    the_closure_waits_for_the_querys_callback(|subscriber| unsafe {
        assert_eq!(
            zext_interface_run_in_callback(Some(drop_it), subscriber),
            Z_OK
        );
    });
}

/// A subscriber dropped outside every callback, no callback of its queries running, has run the closure's
/// drop as the drop returns, a query of it in flight too. Turned red by a closure kept past the drop for a
/// query that only waits for its reply.
#[test]
fn a_drop_with_a_query_in_flight_has_run_the_closures_drop_as_it_returns() {
    let drops = AtomicUsize::new(0);
    let mut watched = Watched::counting(&drops);
    let publisher = Publisher::dial_keeping(&watched.world);
    assert_eq!(publisher.asked(), 1, "CONTROL: in flight");
    watched.let_go();
    assert_eq!(drops.load(Ordering::Relaxed), 1);
    watched.world.turns_to_rest();
    publisher.finish(&watched.world);
    watched.end([publisher]);
}

/// What a subscriber's options take of the heap as it is made is the same for any number of publishers, and
/// for a longer held sample: the place of each publisher's query and its held samples are in the program's
/// storage. The CONTROL is that its making takes some, which the count sees. Turned red by a row, a place,
/// or the room a held sample is released through, taken from the heap.
#[test]
fn a_subscriber_takes_no_heap_for_its_publishers() {
    let world = World::new();
    let node = world.listening();
    let taken = |slot_count, held_cell| {
        with_options(&world, |options| {
            let options = zext_replay_subscriber_options_t {
                slot_count,
                held_cell,
                ..*options
            };
            let mut taken = 0;
            let made = make_measured(&node, &options, usize::MAX, || (), &mut taken);
            assert_eq!(made.0, Z_OK);
            world.turns_to_rest();
            taken
        })
    };
    let least = taken(1, 64);
    assert!(least > 0, "CONTROL: the count sees its making");
    assert_eq!(taken(512, 64), least, "of 512 publishers");
    assert_eq!(taken(1, 4096), least, "of held samples of 4096 bytes");
    world.end([node]);
}

/// What the making of a subscriber on `node` answers with the allocation after `given` others refused,
/// as [`wz_heap::test_heap::refused_at`] tells it; `meanwhile` runs while the subscriber stands, which is
/// dropped here. A refused one leaves the gravestone, and the program's closure is dropped once.
fn make(
    node: &Node,
    options: &zext_replay_subscriber_options_t,
    given: usize,
    meanwhile: impl FnOnce(),
) -> (ZResult, bool) {
    make_measured(node, options, given, meanwhile, &mut 0)
}

/// [`make`], the bytes its making asked the heap for left in `taken`.
fn make_measured(
    node: &Node,
    options: &zext_replay_subscriber_options_t,
    given: usize,
    meanwhile: impl FnOnce(),
    taken: &mut usize,
) -> (ZResult, bool) {
    // SAFETY: zeroed blocks are the null ones, which the doors write; the storage and the count stand
    // past the subscriber, which is dropped here.
    unsafe {
        let mut len = 0;
        assert_eq!(zext_replay_subscriber_storage_size(options, &mut len), Z_OK);
        let storage = ProgramStorage::holding(len, 1);
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, KEY.as_ptr()), Z_OK);
        let mut receiver = judge();
        let drops = AtomicUsize::new(0);
        let mut callback: zext_owned_closure_replay_sample_t = core::mem::zeroed();
        let context = core::ptr::from_ref(&drops).cast_mut().cast();
        assert_eq!(
            zext_closure_replay_sample(&mut callback, Some(no_sample), Some(count_drop), context),
            Z_OK
        );
        let mut subscriber = zext_owned_replay_subscriber_t::null_value();
        let (answer, bytes) = wz_heap::test_heap::bytes_taken(|| {
            wz_heap::test_heap::refused_at(given, || {
                zext_replay_subscriber_new_in(
                    &mut subscriber,
                    storage.at(),
                    storage.bytes(),
                    z_session_loan(&**node),
                    z_view_keyexpr_loan(&key),
                    c"/ask".as_ptr(),
                    zext_e2e_receiver_move(&mut receiver),
                    zext_closure_replay_sample_move(&mut callback),
                    options,
                )
            })
        });
        *taken = bytes;
        let made = zext_internal_replay_subscriber_check(&subscriber);
        assert_eq!(made, answer.0 == Z_OK);
        assert_eq!(drops.load(Ordering::Relaxed), usize::from(!made));
        meanwhile();
        zext_replay_subscriber_drop(zext_replay_subscriber_move(&mut subscriber));
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        answer
    }
}

/// A publisher a later round could not ask, its session having no room for the query, brought nothing:
/// the round is told abandoned as one of a query that failed, once, with the publisher that waited for
/// its place asked in turn. Turned red by a query refused whose round ends as one that was answered.
#[test]
fn a_round_whose_queries_the_session_refused_is_abandoned() {
    let watched = Watched::listen_asking(2, 1);
    watched.blind();
    let publisher = Publisher::dial_keeping(&watched.world);
    let others = fill_gets(&watched.world, &watched.node);
    let shared = watched.shared();
    let next = shared.appeared(&[0xc1], 1).expect("asked at once");
    assert!(shared.appeared(&[0xc2], 2).is_none(), "waits for its place");
    assert_eq!(watched.abandoned(), [0; 5], "CONTROL: under way");
    // SAFETY: a live subscriber's state over a session that stands.
    unsafe { ask(shared, next) };
    assert_eq!(watched.abandoned(), [1, 0, 0, 0, 1]);
    let phase = locked(&shared.state)
        .round
        .as_ref()
        .map(ReplaySubscriber::phase);
    assert_eq!(phase, Some(Phase::Abandoned));
    others.cancel();
    watched.end([publisher]);
}

/// A subscriber let go of leaves no query of its own on the session: one in flight ends with it, and
/// so does one asked as it goes. Turned red by a query that keeps what the subscriber shares until its
/// publisher ends it.
#[test]
fn a_subscriber_let_go_of_ends_the_queries_it_asked() {
    let mut watched = Watched::listen(1);
    let publisher = Publisher::dial_keeping(&watched.world);
    let shared = watched.shared().clone();
    let late = locked(&shared.state).ask_of(0).expect("its row");
    assert_eq!(publisher.asked(), 1, "CONTROL: in flight");
    watched.let_go();
    assert_eq!(Counted::holders(&shared), 1, "this test's alone");
    // SAFETY: the session stands, and the query is one the subscriber was about to ask.
    unsafe { ask(&shared, late) };
    assert_eq!(Counted::holders(&shared), 1);
    watched.world.turns_to_rest();
    publisher.finish(&watched.world);
    watched.end([publisher]);
}

/// A sample held back is handed on once the round is over, with nothing taken from the heap. Turned
/// red by a sample copied into a place of its own, which ends the program when it is refused.
#[test]
fn a_held_sample_is_handed_on_with_the_heap_full() {
    let heard = Heard::default();
    let watched = Watched::hearing(c"replay-live-before-answer", c"hold-back", &heard);
    let publisher = Publisher::dial_keeping(&watched.world);
    let shared = watched.shared();
    shared.live(b"held back");
    let handed = || heard.lock().expect("no test failed in it").clone();
    assert!(handed().is_empty(), "CONTROL: held for the answer");
    let next = wz_heap::test_heap::refused(|| shared.query_ended(0));
    assert!(next.is_none(), "no other publisher waits");
    assert_eq!(handed(), [b"held back"]);
    publisher.finish(&watched.world);
    watched.end([publisher]);
}

/// A piece there is no memory to join is counted as one that joins nothing, and the frame after it
/// is joined once there is room. Turned red by a piece's place, or its frame's, taken by an
/// allocation that ends the program when it is refused.
#[test]
fn a_piece_the_heap_has_no_room_for_joins_nothing() {
    let heard = Heard::default();
    let watched = Watched::hearing(c"replay-reply-shape", c"segmented", &heard);
    let shared = watched.shared();
    // A mark, a source, a number, the whole's length, where the chunk stands, and the chunk.
    let piece = |number: u8, at: u8, chunk: &[u8]| {
        let head = [0x7E, 0, 9, 0, number, 0, 6, 0, at];
        [&head[..], chunk].concat()
    };
    let mut refusals: u8 = 0;
    loop {
        let (first, last) = (piece(refusals, 0, b"whole"), piece(refusals, 5, b"!"));
        let unjoined = watched.counts().unjoined_pieces;
        let ((), reached) =
            wz_heap::test_heap::refused_at(usize::from(refusals), || shared.live(&first));
        let joins_nothing = watched.counts().unjoined_pieces - unjoined;
        assert_eq!(joins_nothing, u64::from(reached), "allocation {refusals}");
        if !reached {
            shared.live(&last);
            break;
        }
        refusals += 1;
    }
    assert!(refusals > 0, "CONTROL: a frame is joined on the heap");
    assert_eq!(*heard.lock().expect("no test failed in it"), [b"whole!"]);
    watched.end([]);
}

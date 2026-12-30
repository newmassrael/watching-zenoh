// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A replay subscriber whose declaration watch told of a loss, on sessions of the simulated world: the
//! watch is let go of while a publisher comes or goes, and told of the loss as the library tells it.

use core::sync::atomic::AtomicUsize;

use super::*;
use crate::closures::zext_closure_replay_sample;
use crate::e2e_receiver::{
    zext_e2e_receiver_move, zext_e2e_receiver_new, zext_e2e_receiver_options_default,
    zext_e2e_receiver_options_t, zext_owned_e2e_receiver_t,
};
use crate::query::{
    z_closure_query, z_closure_query_move, z_declare_queryable, z_loaned_query_t,
    z_owned_closure_query_t, z_owned_queryable_t, z_queryable_move, z_undeclare_queryable,
};
use crate::sim_world::{Node, World};
use crate::{z_session_loan, z_view_keyexpr_from_str};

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

unsafe extern "C" fn count_query(_: *const z_loaned_query_t, context: *mut c_void) {
    (*context.cast_const().cast::<AtomicUsize>()).fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn no_sample(_: *const crate::closures::zext_replay_sample_t, _: *mut c_void) {}

unsafe extern "C" fn no_event<E>(_: *const E, _: *mut c_void) {}

/// A publisher as the subscriber meets it: a session with a queryable on the replay key.
struct Publisher {
    node: Node,
    queryable: z_owned_queryable_t,
    asked: Arc<AtomicUsize>,
}

impl Publisher {
    /// One that dials the listener of `world`, its declaration told once this returns.
    fn dial(world: &Arc<World>) -> Self {
        let node = world.dialling();
        let asked = Arc::new(AtomicUsize::new(0));
        // SAFETY: zeroed blocks are the null ones, which the doors write; the count outlives the
        // queryable (`Self::leave`).
        let queryable = unsafe {
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, REPLAY_KEY.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            let context = Arc::as_ptr(&asked).cast_mut().cast::<c_void>();
            assert_eq!(
                z_closure_query(&mut closure, Some(count_query), None, context),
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
        self.asked.load(Ordering::Relaxed)
    }

    /// Undeclare the queryable, the undeclaration told once this returns.
    fn leave(&mut self, world: &World) {
        // SAFETY: the queryable declared above, let go of once: gone, the door finds none.
        unsafe { z_undeclare_queryable(z_queryable_move(&mut self.queryable)) };
        world.turns_to_rest();
    }
}

/// A subscriber with `rows` rows for publishers, on the listening session of a world.
struct Watched {
    world: Arc<World>,
    node: Node,
    subscriber: zext_owned_replay_subscriber_t,
    _slots: Vec<zext_replay_publisher_slot_t>,
    _held: Vec<u8>,
}

impl Watched {
    fn listen(rows: usize) -> Self {
        let world = World::new();
        let node = world.listening();
        // SAFETY: zeroed blocks are the null ones, which the doors write; the storage goes after
        // the subscriber (`Self::end`).
        unsafe {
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
            let mut slots: Vec<zext_replay_publisher_slot_t> = vec![core::mem::zeroed(); rows];
            let mut held = vec![0_u8; 68];
            let options = zext_replay_subscriber_options_t {
                slots: slots.as_mut_ptr(),
                slot_count: rows,
                held: held.as_mut_ptr(),
                held_len: held.len(),
                held_cell: 64,
                progress_ms: 3_000,
                round_ms: 9_000,
                segment_profile: SEGMENTS.as_ptr(),
                ..zext_replay_subscriber_options_t::default()
            };
            let mut callback: zext_owned_closure_replay_sample_t = core::mem::zeroed();
            let made = zext_closure_replay_sample(
                &mut callback,
                Some(no_sample),
                None,
                core::ptr::null_mut(),
            );
            assert_eq!(made, Z_OK);
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, KEY.as_ptr()), Z_OK);
            let mut subscriber = zext_owned_replay_subscriber_t::null_value();
            assert_eq!(
                zext_replay_subscriber_new(
                    &mut subscriber,
                    z_session_loan(&*node),
                    z_view_keyexpr_loan(&key),
                    c"/ask".as_ptr(),
                    zext_e2e_receiver_move(&mut receiver),
                    zext_closure_replay_sample_move(&mut callback),
                    &options,
                ),
                Z_OK
            );
            Self {
                world,
                node,
                subscriber,
                _slots: slots,
                _held: held,
            }
        }
    }

    fn shared(&self) -> &Arc<Shared> {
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
            zid_len: 0,
            reserved: [0; 5],
            id: 1,
            keyexpr: core::ptr::null(),
            keyexpr_len: 0,
            zid: [0; ZID_MAX],
            phase: 0,
            reserved_tail: [0; 7],
        };
        let context = Arc::as_ptr(self.shared()).cast_mut().cast::<c_void>();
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

    /// How many publishers were asked, each as often as it was.
    fn asks(&self) -> u64 {
        locked(&self.shared().state).next_request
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

    fn end(mut self, publishers: impl IntoIterator<Item = Publisher>) {
        // SAFETY: the subscriber made above, dropped once.
        unsafe { zext_replay_subscriber_drop(zext_replay_subscriber_move(&mut self.subscriber)) };
        let mut nodes = vec![self.node];
        for mut publisher in publishers {
            publisher.leave(&self.world);
            nodes.push(publisher.node);
        }
        self.world.end(nodes);
    }
}

/// A publisher whose declaration the watch lost is asked once the watch tells of the loss, one asked
/// before is not asked again, and one whose going was lost gives its row to the next. Turned red by a
/// loss that is counted alone, or by a watch declared again whose first events are read as new
/// declarations.
#[test]
fn a_publisher_the_watch_lost_is_asked_once_the_loss_is_told() {
    let watched = Watched::listen(2);
    let mut first = Publisher::dial(&watched.world);
    assert_eq!((watched.asks(), first.asked()), (1, 1));

    watched.blind();
    let second = Publisher::dial(&watched.world);
    assert_eq!((watched.asks(), second.asked()), (1, 0), "CONTROL: unheard");
    watched.lose();
    assert_eq!((watched.asks(), second.asked()), (2, 1));
    assert!(watched.knows_all());

    watched.blind();
    first.leave(&watched.world);
    watched.lose();
    let third = Publisher::dial(&watched.world);
    assert_eq!(
        (watched.asks(), third.asked()),
        (3, 1),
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
    let by = |counts: zext_replay_subscriber_counts_t| {
        [
            counts.abandoned,
            counts.abandoned_no_progress,
            counts.abandoned_round_time,
            counts.abandoned_hold_full,
            counts.abandoned_query_failed,
        ]
    };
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
    assert_eq!(by(watched.counts()), [0; 5], "CONTROL: none was lost");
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
    assert_eq!(by(watched.counts()), [10, 2, 3, 1, 4]);
    watched.end([]);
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
    assert_eq!(
        (watched.asks(), second.asked()),
        (2, 1),
        "the old one stands"
    );
    assert!(!watched.knows_all(), "and is refused at its next event too");

    watched.poll();
    assert!(watched.knows_all());
    assert_eq!(watched.asks(), 2, "each was asked before");
    let third = Publisher::dial(&watched.world);
    assert_eq!((watched.asks(), third.asked()), (3, 1));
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
    let shares = Arc::strong_count(watched.shared());
    watched.shared().losses.fetch_add(1, Ordering::Relaxed);
    let second = Publisher::dial(&watched.world);
    assert!(watched.knows_all(), "at the event of the second");
    assert_eq!((watched.asks(), second.asked()), (2, 1));
    assert_eq!(Arc::strong_count(watched.shared()), shares);
    let third = Publisher::dial(&watched.world);
    assert_eq!(
        (watched.asks(), third.asked()),
        (3, 1),
        "the new one stands"
    );
    watched.end([first, second, third]);
}

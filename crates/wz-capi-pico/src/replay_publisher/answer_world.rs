// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The answer of a history cache to peers that stop reading, over the simulated world
//! (`crate::e2e::door_world`), whose links the peers' alone are: a replay publisher's, beside an
//! advanced publisher's. The world's time moves as a session reads it, so how long a step of the
//! session waits is a fact of the step.

use core::ffi::{c_void, CStr};
use std::sync::{Arc, Mutex};

use super::{
    zext_owned_replay_publisher_t, zext_replay_publisher_drop, zext_replay_publisher_loan,
    zext_replay_publisher_move, zext_replay_publisher_new_in, zext_replay_publisher_record,
    zext_replay_publisher_serve, zext_replay_publisher_storage_size, zext_replay_shape_t,
};
use crate::advanced::{
    ze_advanced_publisher_loan, ze_advanced_publisher_move, ze_advanced_publisher_options_default,
    ze_advanced_publisher_options_t, ze_advanced_publisher_put, ze_declare_advanced_publisher,
    ze_owned_advanced_publisher_t, ze_undeclare_advanced_publisher,
};
use crate::e2e::door_world::{Node, World};
use crate::ext_interface::{
    zext_after_answer_t, zext_interface_after_answer, ZEXT_AFTER_ANSWER_OVER,
};
use crate::get::z_query_consolidation_none;
use crate::pubsub::{
    z_declare_publisher, z_loaned_sample_t, z_owned_publisher_t, z_publisher_drop,
    z_publisher_loan, z_publisher_move, z_sample_payload,
};
use crate::query::{
    z_closure_query, z_closure_query_move, z_declare_background_queryable, z_loaned_query_t,
    z_owned_closure_query_t, z_owned_query_t, z_query_clone, z_query_drop, z_query_loan,
    z_query_move,
};
use crate::result::Z_OK;
use crate::{
    z_bytes_copy_from_buf, z_bytes_move, z_bytes_to_slice, z_closure_reply, z_closure_reply_move,
    z_get, z_get_options_default, z_get_options_t, z_loaned_reply_t, z_owned_bytes_t,
    z_owned_closure_reply_t, z_owned_slice_t, z_reply_is_ok, z_reply_ok, z_session_loan,
    z_slice_data, z_slice_drop, z_slice_len, z_slice_loan, z_slice_move, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t,
};

const KEY: &CStr = c"demo/cache/one";
/// The samples a cache keeps, more than its link takes and a session holds for it, and the bytes of
/// each.
const KEPT: usize = 32;
const BYTES: usize = 4_000;
/// How far the world's time moves at each look.
const STEP_MS: u64 = 1;
/// More than the looks of a turn that waits for nothing, and less than any wait for room.
const TURN_AT_MOST_MS: u64 = 500;
/// The queries of one session waited for at once, as the interface states them (`zext_spi.h`).
const MOST_QUERIES: usize = 32;

/// The caches of the library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Caches {
    /// An advanced publisher's.
    Advanced,
    /// A replay publisher's.
    Replay,
}

/// What keeps a full cache on [`KEY`].
enum Cache {
    Advanced(ze_owned_advanced_publisher_t),
    Replay {
        publisher: z_owned_publisher_t,
        cache: zext_owned_replay_publisher_t,
        _storage: Vec<u8>,
    },
}

/// The `at`th sample's payload.
fn sample(at: usize) -> Vec<u8> {
    let mut payload = vec![at as u8 ^ 0x5c; BYTES];
    payload[..8].copy_from_slice(&(at as u64).to_le_bytes());
    payload
}

unsafe fn view(text: &CStr) -> z_view_keyexpr_t {
    let mut key: z_view_keyexpr_t = core::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut key, text.as_ptr()), Z_OK);
    key
}

/// An advanced publisher of the session `serving` whose cache is full.
unsafe fn advanced(serving: &Node) -> Cache {
    let key = view(KEY);
    let mut options: ze_advanced_publisher_options_t = core::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = true;
    options.cache.max_samples = KEPT;
    let mut publisher: ze_owned_advanced_publisher_t = core::mem::zeroed();
    let declared = ze_declare_advanced_publisher(
        z_session_loan(serving.place()),
        &mut publisher,
        z_view_keyexpr_loan(&key),
        &options,
    );
    assert_eq!(declared, Z_OK);
    for at in 0..KEPT {
        let bytes = sample(at);
        let mut payload: z_owned_bytes_t = core::mem::zeroed();
        let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
        assert_eq!(copied, Z_OK);
        // It is kept whomever it reached.
        let _ = ze_advanced_publisher_put(
            ze_advanced_publisher_loan(&publisher),
            z_bytes_move(&mut payload),
            core::ptr::null_mut(),
        );
    }
    Cache::Advanced(publisher)
}

/// A replay publisher of the session `serving` whose cache is full, answering beside the caches of
/// [`advanced`]'s kind.
unsafe fn replay(world: &World, serving: &Node) -> Cache {
    let session = z_session_loan(serving.place());
    let key = view(KEY);
    let key = z_view_keyexpr_loan(&key);
    let mut publisher: z_owned_publisher_t = core::mem::zeroed();
    let declared = z_declare_publisher(session, &mut publisher, key, core::ptr::null());
    assert_eq!(declared, Z_OK);
    let shape = zext_replay_shape_t {
        struct_size: size_of::<zext_replay_shape_t>(),
        frame_max: BYTES,
        depth: KEPT as u32,
        instances: 1,
    };
    let mut size = 0;
    let sized = zext_replay_publisher_storage_size(&shape, &mut size);
    assert_eq!(sized, Z_OK);
    let mut storage = vec![0u8; size];
    let mut cache: zext_owned_replay_publisher_t = core::mem::zeroed();
    let made = zext_replay_publisher_new_in(
        &mut cache,
        storage.as_mut_ptr().cast(),
        storage.len(),
        session,
        z_publisher_loan(&publisher),
        &shape,
        core::ptr::null_mut(),
    );
    assert_eq!(made, Z_OK);
    let loan = zext_replay_publisher_loan(&cache);
    for at in 0..KEPT {
        let frame = sample(at);
        let now_ms = world.now_ms();
        let recorded = zext_replay_publisher_record(loan, 0, now_ms, frame.as_ptr(), frame.len());
        assert_eq!(recorded, Z_OK);
    }
    let served = zext_replay_publisher_serve(
        loan,
        key,
        c"/@adv/ask".as_ptr(),
        core::ptr::null(),
        core::ptr::null_mut(),
    );
    assert_eq!(served, Z_OK);
    Cache::Replay {
        publisher,
        cache,
        _storage: storage,
    }
}

impl Cache {
    unsafe fn full(of: Caches, world: &World, serving: &Node) -> Self {
        match of {
            Caches::Advanced => advanced(serving),
            Caches::Replay => replay(world, serving),
        }
    }

    unsafe fn let_go(self) {
        match self {
            Self::Advanced(mut publisher) => {
                let moved = ze_advanced_publisher_move(&mut publisher);
                assert_eq!(ze_undeclare_advanced_publisher(moved), Z_OK);
            }
            Self::Replay {
                mut publisher,
                mut cache,
                _storage,
            } => {
                zext_replay_publisher_drop(zext_replay_publisher_move(&mut cache));
                z_publisher_drop(z_publisher_move(&mut publisher));
            }
        }
    }
}

/// What a get was handed.
#[derive(Clone, Default, Debug)]
struct Handed {
    /// Which samples, by the count each begins with, in the order they came.
    samples: Vec<usize>,
    /// Samples that are not as they were put.
    broken: usize,
    errors: usize,
    done: bool,
}

unsafe fn bytes_of(sample: *const z_loaned_sample_t) -> Vec<u8> {
    let mut slice: z_owned_slice_t = core::mem::zeroed();
    if z_bytes_to_slice(z_sample_payload(sample), &mut slice) != Z_OK {
        return Vec::new();
    }
    let loan = z_slice_loan(&slice);
    let bytes = core::slice::from_raw_parts(z_slice_data(loan), z_slice_len(loan)).to_vec();
    z_slice_drop(z_slice_move(&mut slice));
    bytes
}

unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    let handed = &*context.cast_const().cast::<Mutex<Handed>>();
    let mut handed = handed.lock().expect("no test failed in it");
    if !z_reply_is_ok(reply) {
        handed.errors += 1;
        return;
    }
    let bytes = bytes_of(z_reply_ok(reply));
    let count = bytes.first_chunk::<8>().map(|at| u64::from_le_bytes(*at));
    let at = count.map_or(usize::MAX, |at| at as usize);
    handed.broken += usize::from(at >= KEPT || bytes != sample(at));
    handed.samples.push(at);
}

unsafe extern "C" fn on_done(context: *mut c_void) {
    let handed = Arc::from_raw(context.cast_const().cast::<Mutex<Handed>>());
    handed.lock().expect("no test failed in it").done = true;
}

/// Ask every cache of [`KEY`] from `asker`, for longer than every wait of the test: a get that ends ends
/// by its final.
unsafe fn ask(asker: &Node) -> Arc<Mutex<Handed>> {
    let handed: Arc<Mutex<Handed>> = Arc::default();
    let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
    let context = Arc::into_raw(Arc::clone(&handed)).cast_mut().cast();
    let made = z_closure_reply(&mut closure, Some(on_reply), Some(on_done), context);
    assert_eq!(made, Z_OK);
    let key = view(c"demo/cache/one/@adv/**");
    let mut options: z_get_options_t = core::mem::zeroed();
    z_get_options_default(&mut options);
    options.timeout_ms = 600_000;
    options.consolidation = z_query_consolidation_none();
    // An advanced publisher's cache replies on the publisher's key, which the asked one does not meet.
    options.accept_replies = 0;
    let asked = z_get(
        z_session_loan(asker.place()),
        z_view_keyexpr_loan(&key),
        core::ptr::null(),
        z_closure_reply_move(&mut closure),
        &mut options,
    );
    assert_eq!(asked, Z_OK);
    handed
}

/// How many messages the session `node` says it lost on its links.
#[cfg(feature = "link-facts")]
unsafe fn lost_of(node: &Node) -> u64 {
    let mut links = crate::link_facts::zext_session_links_t::default();
    let told = crate::link_facts::zext_session_get_links(z_session_loan(node.place()), &mut links);
    assert_eq!(told, Z_OK);
    links.counts.messages_lost_this_life
}

/// A build that tells no facts of a link counts none.
#[cfg(not(feature = "link-facts"))]
unsafe fn lost_of(_: &Node) -> u64 {
    0
}

/// What the answer of `of` to a peer that stopped reading for `stopped_ms` came to on a session of
/// `links` links, driven by the application where `driven`: the longest turn of the world meanwhile, what
/// the peer was told by its end, what once it read again, and how many messages the session lost by then.
unsafe fn answered(
    of: Caches,
    driven: bool,
    links: usize,
    stopped_ms: u64,
) -> (u64, Handed, Handed, u64) {
    let world = World::moving(STEP_MS);
    let serving = if driven {
        world.listening_driven()
    } else {
        world.listening()
    };
    let mut nodes: Vec<_> = (0..links).map(|_| world.dialling()).collect();
    let cache = Cache::full(of, &world, &serving);
    world.turns_to_rest();
    // The puts that filled the cache as the links came up are none of the answer's.
    let lost_before = lost_of(&serving);
    world.stop_reading(&nodes[0], 0);
    let handed = ask(&nodes[0]);
    let told = || handed.lock().expect("no test failed in it").clone();
    let from_ms = world.now_ms();
    let mut longest_ms = 0;
    while world.now_ms() - from_ms < stopped_ms {
        let turn_ms = world.now_ms();
        world.turn();
        longest_ms = longest_ms.max(world.now_ms() - turn_ms);
        world.advance_ms(20);
    }
    let part = told();
    world.read_again();
    let _ended = world.turn_until(|| told().done);
    let (whole, lost) = (told(), lost_of(&serving) - lost_before);
    cache.let_go();
    nodes.push(serving);
    world.end(nodes);
    (longest_ms, part, whole, lost)
}

/// The answer of a cache to a peer that stops reading holds up no step of the session, whether the
/// application drives it or not and that peer's link is its only one or not, and is whole
/// once the peer reads again: every sample once and in order, and no error, though it stopped for longer
/// than a send waits. The session counts none lost, as each reply its link had no room for went after. The CONTROL is that the answer filled the link: the peer is told a part of it at
/// most and no end while it stands. Turned red by a cache's reply that waits for room inside the query's
/// callback, by an answer given up on a link that lives, or by a reply counted lost that went as it was
/// made again.
#[test]
fn a_caches_answer_to_a_peer_that_stops_reading_holds_up_no_step() {
    let mut wrong = Vec::new();
    let drives = [false, true];
    let caches = [Caches::Advanced, Caches::Replay];
    let of_each = caches
        .iter()
        .flat_map(|of| drives.map(|driven| (*of, driven)));
    for (of, driven) in of_each {
        for (links, stopped_ms) in [(1, 300), (1, 8_000), (2, 300), (2, 8_000)] {
            let case =
                format!("{of:?}, driven {driven}, {links} links, stopped for {stopped_ms} ms");
            // SAFETY: the handles are of that frame, over sessions of its world's.
            let (longest_ms, part, whole, lost) =
                unsafe { answered(of, driven, links, stopped_ms) };
            assert!(
                part.samples.len() < KEPT && !part.done,
                "CONTROL: {case}: {part:?}"
            );
            let is_whole = whole.samples.iter().copied().eq(0..KEPT)
                && whole.done
                && (whole.broken, whole.errors) == (0, 0);
            if longest_ms >= TURN_AT_MOST_MS || !is_whole || lost != 0 {
                wrong.push(format!(
                    "{case}: a turn of {longest_ms} ms, {lost} lost, {whole:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The answer of a cache to a peer goes on as its own link has room, whatever another peer's does: one
/// that stopped reading, whose question came first, is told a part and no end, and the peer behind it
/// every sample once and in order. Turned red by answers that wait for one link's room between them,
/// where the one behind stands for as long as the first peer reads nothing.
#[test]
fn a_caches_answer_waits_for_the_room_of_its_own_link() {
    for of in [Caches::Advanced, Caches::Replay] {
        for driven in [false, true] {
            let case = format!("{of:?}, driven {driven}");
            // SAFETY: the handles are of this frame, over sessions of the world's, let go of below.
            unsafe {
                let world = World::moving(STEP_MS);
                let serving = if driven {
                    world.listening_driven()
                } else {
                    world.listening()
                };
                let mut nodes = vec![world.dialling(), world.dialling()];
                let cache = Cache::full(of, &world, &serving);
                world.turns_to_rest();
                let lost_before = lost_of(&serving);
                for node in &nodes {
                    world.stop_reading(node, 0);
                }
                let stopped = ask(&nodes[0]);
                let told = |of: &Mutex<Handed>| of.lock().expect("no test failed in it").clone();
                let stands = || {
                    let from_ms = world.now_ms();
                    while world.now_ms() - from_ms < TURN_AT_MOST_MS {
                        world.turn();
                        world.advance_ms(20);
                    }
                };
                stands();
                let reads = ask(&nodes[1]);
                stands();
                let waits = told(&reads);
                assert!(!waits.done, "CONTROL: {case}: {waits:?}");
                world.reads_again(&nodes[1]);
                let _ended = world.turn_until(|| told(&reads).done);
                let (part, whole) = (told(&stopped), told(&reads));
                assert!(
                    part.samples.len() < KEPT && !part.done,
                    "CONTROL: {case}: {part:?}"
                );
                assert!(
                    whole.samples.iter().copied().eq(0..KEPT) && whole.done,
                    "{case}: {whole:?}"
                );
                assert_eq!((whole.broken, whole.errors), (0, 0), "{case}");
                world.read_again();
                let _ended = world.turn_until(|| told(&stopped).done);
                assert!(told(&stopped).samples.iter().copied().eq(0..KEPT), "{case}");
                assert_eq!(lost_of(&serving), lost_before, "{case}: each went");
                cache.let_go();
                nodes.push(serving);
                world.end(nodes);
            }
        }
    }
}

/// Queries a queryable keeps, each until the test lets go of it.
type Queries = Mutex<Vec<z_owned_query_t>>;

unsafe extern "C" fn keeps(query: *const z_loaned_query_t, context: *mut c_void) {
    let queries = &*context.cast_const().cast::<Queries>();
    let mut kept: z_owned_query_t = core::mem::zeroed();
    assert_eq!(z_query_clone(&mut kept, query), Z_OK);
    queries.lock().expect("no test failed in it").push(kept);
}

/// Two peers that stopped reading ask the replay publishers' caches of a session, one or two, that waits
/// for as many queries as it can, all but one the program's own, or all: a reply to each is refused, and
/// the session has no place to wait for their links' room. Each is told every sample of each cache once,
/// those of one alone in order, once they read again, no error, and the session counts no message lost.
/// The CONTROLS are that each peer waits, told a part. Turned red by an answer given up for want of a
/// place, cut short with its refused reply counted lost.
#[test]
fn an_answer_a_full_session_cannot_tell_of_room_is_whole_and_loses_nothing() {
    const ANOTHERS: &CStr = c"demo/cache/anothers";
    unsafe extern "C" fn nothing(_: *mut c_void) {}
    unsafe extern "C" fn no_reply(_: *mut z_loaned_reply_t, _: *mut c_void) {}
    let forms = [(1, MOST_QUERIES - 1), (1, MOST_QUERIES), (2, MOST_QUERIES)];
    let runs = forms.map(|form| [false, true].map(|driven| (form, driven)));
    for ((caches, kept_by_another), driven) in runs.into_iter().flatten() {
        let case = format!("caches {caches}, kept {kept_by_another}, driven {driven}");
        // SAFETY: the handles are of this frame, over sessions of the world's, let go of below; what the
        // queryable and the node lend outlives the world's end.
        unsafe {
            let queries = Box::<Queries>::default();
            let after = Box::new(core::cell::UnsafeCell::new(zext_after_answer_t {
                run: Some(nothing),
                context: core::ptr::null_mut(),
                next: core::ptr::null_mut(),
                waits: 0,
                awaits: ZEXT_AFTER_ANSWER_OVER,
            }));
            let world = World::moving(STEP_MS);
            let serving = if driven {
                world.listening_driven()
            } else {
                world.listening()
            };
            let mut nodes = vec![world.dialling(), world.dialling(), world.dialling()];
            let caches =
                Vec::from_iter((0..caches).map(|_| Cache::full(Caches::Replay, &world, &serving)));
            let key = view(ANOTHERS);
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            let context = core::ptr::from_ref(&*queries).cast_mut().cast();
            let made = z_closure_query(&mut closure, Some(keeps), None, context);
            assert_eq!(made, Z_OK);
            let declared = z_declare_background_queryable(
                z_session_loan(serving.place()),
                z_view_keyexpr_loan(&key),
                z_closure_query_move(&mut closure),
                core::ptr::null(),
            );
            assert_eq!(declared, Z_OK);
            world.turns_to_rest();
            for _ in 0..kept_by_another {
                let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
                let made =
                    z_closure_reply(&mut closure, Some(no_reply), None, core::ptr::null_mut());
                assert_eq!(made, Z_OK);
                let mut options: z_get_options_t = core::mem::zeroed();
                z_get_options_default(&mut options);
                options.timeout_ms = 600_000;
                let asked = z_get(
                    z_session_loan(nodes[2].place()),
                    z_view_keyexpr_loan(&key),
                    core::ptr::null(),
                    z_closure_reply_move(&mut closure),
                    &mut options,
                );
                assert_eq!(asked, Z_OK);
                world.turns_to_rest();
            }
            {
                let kept = queries.lock().expect("no test failed in it");
                assert_eq!(kept.len(), kept_by_another, "CONTROL: {case}");
                for query in kept.iter() {
                    let code = zext_interface_after_answer(z_query_loan(query), after.get());
                    assert_eq!(code, Z_OK, "CONTROL");
                }
            }

            let lost_before = lost_of(&serving);
            let told = |of: &Mutex<Handed>| of.lock().expect("no test failed in it").clone();
            let asked = [0, 1].map(|at: usize| {
                world.stop_reading(&nodes[at], 0);
                let handed = ask(&nodes[at]);
                let from_ms = world.now_ms();
                while world.now_ms() - from_ms < TURN_AT_MOST_MS {
                    world.turn();
                    world.advance_ms(20);
                }
                handed
            });
            for handed in &asked {
                let part = told(handed);
                assert!(
                    part.samples.len() < KEPT * caches.len() && !part.done,
                    "CONTROL: {case}: {part:?}"
                );
            }
            world.read_again();
            let _ended = world.turn_until(|| asked.iter().all(|of| told(of).done));
            for handed in &asked {
                let whole = told(handed);
                let of = |at| whole.samples.iter().filter(|&&of| of == at).count();
                let each = (0..KEPT).all(|at| of(at) == caches.len());
                let in_order = caches.len() != 1 || whole.samples.is_sorted();
                assert!(each && in_order && whole.done, "{case}: {whole:?}");
                assert_eq!((whole.broken, whole.errors), (0, 0), "{case}");
            }
            assert_eq!(lost_of(&serving), lost_before, "{case}: each went");

            let kept = core::mem::take(&mut *queries.lock().expect("no test failed in it"));
            for mut query in kept {
                z_query_drop(z_query_move(&mut query));
            }
            world.turns_to_rest();
            caches.into_iter().for_each(|cache| cache.let_go());
            nodes.push(serving);
            world.end(nodes);
            drop((queries, after));
        }
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one thread pays for the router's tables: a write of an admission, a route found by the
//! index and by a scan, a delivery's lookups of its faces, a declaration
//! (`docs/router-table-snapshots.md`). What the faces' threads and the writers cost each other is
//! `threads`'s, which runs both.
//!
//! MEASUREMENTS. Each prints its figures and the population they are of, and judges neither: figures
//! whose population does not hold measured something else.

use super::super::test_engine::TestLocks;
use super::*;
use crate::route_cache::TEST_KEYS;
use std::time::Instant;

mod threads;

/// How long each write took, from the call to its return: the wait for the tables and the work.
#[derive(Default)]
struct Waits(Vec<Duration>);

impl Waits {
    fn time(&mut self, write: impl FnOnce()) {
        let began = Instant::now();
        write();
        self.0.push(began.elapsed());
    }

    /// The count, the median, the 99th percentile and the longest, in microseconds.
    fn line(&mut self) -> String {
        self.0.sort_unstable();
        let at = |q: usize| {
            let index = (self.0.len() * q / 100).min(self.0.len().saturating_sub(1));
            self.0.get(index).map_or(0, Duration::as_micros)
        };
        format!(
            "n={} p50={}us p99={}us max={}us",
            self.0.len(),
            at(50),
            at(99),
            self.0.last().map_or(0, Duration::as_micros)
        )
    }
}

/// How many client faces the admission instrument brings up, as many as the starved router of
/// the data-plane scaling tests admits.
const ADMITTED: u64 = 2048;

/// The admission instrument reports its writes in bands of this many faces.
const BAND: u64 = 256;

/// What a copy of `value` costs and what letting the copy go costs, the least of a few tries.
fn copy_cost<T: Clone>(value: &T) -> (Duration, Duration) {
    let (mut copy, mut drop_) = (Duration::MAX, Duration::MAX);
    for _ in 0..5 {
        let began = Instant::now();
        let copied = std::hint::black_box(value.clone());
        copy = copy.min(began.elapsed());
        let began = Instant::now();
        drop(copied);
        drop_ = drop_.min(began.elapsed());
    }
    (copy, drop_)
}

fn cost_line(name: &str, (copy, drop_): (Duration, Duration)) {
    println!(
        "table-sharing: copy of {name} {}us, its release {}us",
        copy.as_micros(),
        drop_.as_micros()
    );
}

/// The kinds of write a face of the admission makes, in the order it makes them. A build without
/// the token tables makes no token write and prints no token line.
const ADMISSION_WRITES: [&str; 6] = [
    "register",
    "subscribe",
    "interest",
    "queryable",
    "queryable_interest",
    "token",
];

/// The faces of a starved router's admission, one after another with nothing else running: each
/// comes up, declares a subscriber of a key of its own and asks for the subscribers of the next
/// face's key, as each session of `wz_router_hat_data_plane_scaling` does, then declares a
/// queryable of its key, asks for the queryables of the next face's key and declares a liveliness
/// token of its key, the client store of each plane growing with the faces. Prints each kind of
/// write's time against how many faces were already up, then what a copy of the whole tables and
/// of each component a write reaches costs with every face up: the profile phase 6 of
/// `docs/router-table-snapshots.md` reads to choose which tables become persistent.
#[test]
#[ignore = "a measurement of what a write of the router's tables copies (docs/router-table-snapshots.md, \
            phase 6); run with --release --ignored --nocapture on a build host"]
fn the_writes_of_an_admission_measured_against_the_faces_already_up() {
    let fwd = RouterForwarder::new(zid(0x01));
    let mut held = Vec::new();
    let mut bands: Vec<[Waits; ADMISSION_WRITES.len()]> = Vec::new();
    for i in 0..ADMITTED {
        if i % BAND == 0 {
            bands.push(Default::default());
        }
        let waits = bands.last_mut().expect("a band is open");
        let peer = Zid::from_slice(&(0x0010_0000 + i as u32).to_be_bytes());
        let (actions, sink) = client(peer);
        let face = FaceId(i);
        waits[0].time(|| fwd.register(face, &actions));
        let own = format!("mesh/dev_{i}");
        waits[1].time(|| bring(&fwd, face, declare_sub(&own)));
        let next = format!("mesh/dev_{}", (i + 1) % ADMITTED);
        let interest = wz_session_core::interest_build::build_interest_subscribers(
            1,
            true,
            true,
            0,
            Some(&next),
        )
        .expect("build interest");
        waits[2].time(|| bring(&fwd, face, NetworkMessage::Interest(interest)));
        let queryable = build_declare_queryable_with_info(
            wz_session_core::policy::DeclareQosExt::Stamped,
            &own,
            QueryableInfo::local(true),
        )
        .expect("build queryable");
        waits[3].time(|| bring(&fwd, face, NetworkMessage::Declare(Box::new(queryable))));
        let interest = wz_session_core::interest_build::build_interest_queryables(
            2,
            true,
            true,
            0,
            Some(&next),
        )
        .expect("build interest");
        waits[4].time(|| bring(&fwd, face, NetworkMessage::Interest(interest)));
        #[cfg(feature = "routing-token-tables")]
        {
            let token = wz_session_core::lent_control::LentDeclaration::Token {
                id: 1,
                mapping_id: 0,
                suffix: Some(&own),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back()
            .expect("build token");
            waits[5].time(|| bring(&fwd, face, NetworkMessage::Declare(Box::new(token))));
        }
        held.push((actions, sink));
    }
    let (_, receiver) = &held[1];
    receiver.reset();
    let put =
        wz_session_core::push_build::build_push_literal("mesh/dev_1", b"x").expect("build push");
    bring(&fwd, FaceId(0), NetworkMessage::Push(Box::new(put)));
    println!(
        "table-sharing: population faces={ADMITTED} queryables_held={} puts_sent=1 \
         given_to_the_subscriber={}",
        fwd.client_queryables_seen(),
        receiver.frame_count()
    );

    let structure = fwd.table_sharing().id();
    for (band, waits) in bands.iter_mut().enumerate() {
        let from = band as u64 * BAND;
        for (kind, waits) in ADMISSION_WRITES.iter().zip(waits.iter_mut()) {
            if waits.0.is_empty() {
                continue;
            }
            println!(
                "table-sharing: structure={structure} faces_up={from}..{} {kind} {}",
                from + BAND,
                waits.line()
            );
        }
    }

    let tables = fwd.tables.read();
    cost_line("the tables (every map's spine)", copy_cost(&*tables));
    cost_line("faces (the map)", copy_cost(&tables.faces));
    cost_line("future_subs", copy_cost(&*tables.future_subs));
    cost_line("future_qabls", copy_cost(&*tables.future_qabls));
    #[cfg(feature = "routing-token-tables")]
    cost_line("future_tokens", copy_cost(&*tables.future_tokens));
    cost_line("mesh_ids", copy_cost(&*tables.mesh_ids));
    cost_line("keys", copy_cost(&*tables.keys));
    for hat in tables.hats.values() {
        match hat {
            Hat::Broker(hat) => {
                cost_line("a broker hat's subs", copy_cost(&*hat.subs));
                cost_line("a broker hat's qabls", copy_cost(&*hat.qabls));
                #[cfg(feature = "routing-token-tables")]
                cost_line("a broker hat's tokens", copy_cost(&*hat.tokens));
            }
            Hat::Mesh(hat) => {
                cost_line("a mesh hat's net", copy_cost(&*hat.net));
                cost_line("a mesh hat's subs", copy_cost(&*hat.subs));
            }
        }
    }
}

/// The keys a client leg's memo keeps, in the steps the route memo instrument measures at, each
/// declared by one of [`ADMITTED`] client faces. `WZ_MEMO_KEYS` names other steps.
const MEMO_KEYS: [u64; 4] = [256, 2_048, 16_384, 65_536];

/// How many times the route memo instrument times each write that reaches no route or one.
const MEMO_WRITES: u64 = 64;

/// How many times the route memo instrument empties its memos with a key that meets every route.
const MEMO_WIDE_ROUNDS: u64 = 3;

/// The declaration id of the route memo instrument's writes, apart from the ids its keys are
/// declared under (1 and up).
const MEMO_WRITE_ID: u64 = u64::MAX;

/// Durations in nanoseconds: the count, the median, the 99th percentile and the longest.
fn nanos_line(samples: &mut [Duration]) -> String {
    samples.sort_unstable();
    let at = |q: usize| {
        let index = (samples.len() * q / 100).min(samples.len().saturating_sub(1));
        samples.get(index).map_or(0, Duration::as_nanos)
    };
    format!(
        "n={} p50={}ns p99={}ns max={}ns",
        samples.len(),
        at(50),
        at(99),
        samples.last().map_or(0, Duration::as_nanos)
    )
}

/// Route every key of `names` through `memo` as a reader of `store`'s version does, every key
/// taken as declared, and answer the time a route took.
fn route_every_key(
    memo: &ClientRoutes<FaceId, TestLocks>,
    store: &ClientSubStore,
    keys: &KeyTree,
    names: &[String],
) -> Duration {
    let declared = |_: &str| true;
    let began = Instant::now();
    for name in names {
        std::hint::black_box(client_route(
            store,
            keys,
            Cached {
                routes: memo,
                names_a_resource: &declared,
            },
            name,
            true,
            Some,
        ));
    }
    began.elapsed() / names.len().max(1) as u32
}

/// Bring `memo` to `store`'s version as the writer does before it publishes, and answer the time
/// it took. The memo it replaces is let go after the clock stops, as a retired version is let go
/// after the publish.
fn bring_timed(
    memo: &mut Arc<ClientRoutes<FaceId, TestLocks>>,
    store: &ClientSubStore,
) -> Duration {
    let retired = Arc::clone(memo);
    let began = Instant::now();
    bring_client_routes(memo, store);
    let took = began.elapsed();
    drop(retired);
    took
}

/// What the writer pays to leave out of a client leg's memo the routes a change reaches, found by
/// the memo's index and by a scan of every route kept, and what keeping the index costs a reader
/// that misses (`docs/router-table-snapshots.md`, section 6.9).
///
/// [`ADMITTED`] client faces declare the keys of each step of [`MEMO_KEYS`], `mesh/dev_<k>`, and
/// four memos of the client leg route every one of them: `scan`, built with no index and taking
/// each route a change reaches out one by one, as the memos were before section 6.9; `index`,
/// indexed and taking each reached route out one by one, as section 6.9 built them;
/// `index_wholesale`, which starts the new memo from the routes that stay when a change reaches
/// more than half of them, its index walked to the end; and `index_bounded`, the memo as the router
/// builds it now, whose walk for a changed key stops past one route in eight and asks the key of
/// every route instead. Every write moves the store once
/// and brings each memo to it, timed alone: a key no route meets (declared, then withdrawn), a key
/// one route meets (a second face declaring it, then withdrawing it), and `mesh/**`, which meets
/// every route. A miss is timed by routing every key into an emptied memo, and a hit by routing
/// them again. The forms take turns, each turn starting at the next, in one process. Prints its
/// population: after how many writes a memo kept another number of routes than the write leaves.
#[test]
#[ignore = "a measurement of the routes a change reaches found by an index and by a scan \
            (docs/router-table-snapshots.md, section 6.9); run with --release --ignored \
            --nocapture on a build host"]
fn the_routes_a_change_reaches_measured_found_by_the_index_and_by_a_scan() {
    const FORMS: [&str; 4] = ["scan", "index", "index_wholesale", "index_bounded"];
    const WRITES: [&str; 3] = [
        "reaches_no_route",
        "reaches_one_route",
        "reaches_every_route",
    ];
    let order = |turn: u64| -> [usize; 4] {
        let first = (turn % 4) as usize;
        std::array::from_fn(|n| (first + n) % 4)
    };
    let steps: Vec<u64> = std::env::var("WZ_MEMO_KEYS").map_or_else(
        |_| MEMO_KEYS.to_vec(),
        |steps| {
            steps
                .split(',')
                .map(|keys| keys.parse().expect("WZ_MEMO_KEYS names numbers of keys"))
                .collect()
        },
    );
    for keys in steps {
        let names: Vec<String> = (0..keys).map(|k| format!("mesh/dev_{k}")).collect();
        let mut tree = KeyTree::new(TEST_KEYS);
        let mut store = ClientSubStore::new(&mut tree);
        for (k, name) in (0..keys).zip(&names) {
            store.insert(&mut tree, FaceId(k % ADMITTED), 1 + k / ADMITTED, name, ());
        }
        let mut memos = [
            ClientRoutes::new(TEST_KEYS).retiring_by_route(),
            ClientRoutes::indexed(TEST_KEYS).retiring_by_route(),
            ClientRoutes::indexed(TEST_KEYS).retiring_wholesale_unbounded(),
            ClientRoutes::indexed(TEST_KEYS),
        ];
        for memo in &mut memos {
            bring_client_routes(memo, &store);
        }
        let mut kept_other = [0u64; 4];
        let mut kept = |memos: &[Arc<ClientRoutes<FaceId, TestLocks>>; 4], want: usize| {
            for (memo, other) in memos.iter().zip(&mut kept_other) {
                *other += u64::from(memo.len() != want);
            }
        };
        let mut misses: [Vec<Duration>; 4] = Default::default();
        let mut hits: [Vec<Duration>; 4] = Default::default();
        let mut writes: [[Vec<Duration>; 4]; 3] = Default::default();
        let wide = "mesh/**";
        for turn in 0..MEMO_WIDE_ROUNDS {
            for (step, change) in [true, false].into_iter().enumerate() {
                for f in order(turn) {
                    misses[f].push(route_every_key(&memos[f], &store, &tree, &names));
                    hits[f].push(route_every_key(&memos[f], &store, &tree, &names));
                }
                kept(&memos, keys as usize);
                if change {
                    store.insert(&mut tree, FaceId(0), MEMO_WRITE_ID, wide, ());
                } else {
                    store.remove_id(&mut tree, FaceId(0), MEMO_WRITE_ID);
                }
                for f in order(turn + step as u64) {
                    writes[2][f].push(bring_timed(&mut memos[f], &store));
                }
                kept(&memos, 0);
            }
        }
        for f in order(0) {
            misses[f].push(route_every_key(&memos[f], &store, &tree, &names));
        }
        for turn in 0..MEMO_WRITES {
            let face = FaceId(turn % ADMITTED);
            store.insert(
                &mut tree,
                face,
                MEMO_WRITE_ID,
                &format!("mesh/fresh_{turn}"),
                (),
            );
            for f in order(turn) {
                writes[0][f].push(bring_timed(&mut memos[f], &store));
            }
            store.remove_id(&mut tree, face, MEMO_WRITE_ID);
            for f in order(turn + 1) {
                writes[0][f].push(bring_timed(&mut memos[f], &store));
            }
            kept(&memos, keys as usize);

            let reached = (turn * 7_919 % keys) as usize;
            let other = FaceId((reached as u64 + 1) % ADMITTED);
            let one = std::slice::from_ref(&names[reached]);
            store.insert(&mut tree, other, MEMO_WRITE_ID, &names[reached], ());
            for f in order(turn) {
                writes[1][f].push(bring_timed(&mut memos[f], &store));
            }
            kept(&memos, keys as usize - 1);
            for memo in &memos {
                route_every_key(memo, &store, &tree, one);
            }
            store.remove_id(&mut tree, other, MEMO_WRITE_ID);
            for f in order(turn + 1) {
                writes[1][f].push(bring_timed(&mut memos[f], &store));
            }
            kept(&memos, keys as usize - 1);
            for memo in &memos {
                route_every_key(memo, &store, &tree, one);
            }
        }
        for (f, form) in FORMS.into_iter().enumerate() {
            println!(
                "route-memo: keys={keys} faces={ADMITTED} form={form} \
                 writes_that_kept_another_number={} miss_per_route {} hit_per_route {}",
                kept_other[f],
                nanos_line(&mut misses[f]),
                nanos_line(&mut hits[f])
            );
            for (w, write) in WRITES.into_iter().enumerate() {
                println!(
                    "route-memo: keys={keys} faces={ADMITTED} form={form} write={write} bring {}",
                    nanos_line(&mut writes[w][f])
                );
            }
        }
    }
}

/// The fan-outs the face lookup instrument measures a delivery at.
const DELIVERY_FAN_OUTS: [u64; 4] = [1, 4, 64, 512];

/// How many faces each window of the face lookup instrument visits, whatever the fan-out.
const LOOKUPS_A_WINDOW: u64 = 4_000_000;

/// How many windows of each form the face lookup instrument takes, the forms taking turns.
const LOOKUP_WINDOWS: u64 = 6;

/// What a delivery's lookups of its faces by id cost against the faces the router holds
/// (`docs/router-table-snapshots.md`, section 6.9): `by_id` is a route that names its faces by id,
/// whose every delivery finds each one in the version's face table and reads its tier, as the
/// targeted fan-out did before its routes named seats. `seated` is the route as the client leg
/// keeps it now ([`FaceSeat`]), whose delivery reads each face's tier in its seat, as
/// `fan_out_to_held_faces` does.
///
/// Client faces come up [`BAND`] at a time to [`ADMITTED`], and at each band a route of each fan-out
/// in [`DELIVERY_FAN_OUTS`] is spread over the faces up. The two forms take turns over
/// [`LOOKUP_WINDOWS`] windows each, in one process; a window delivers [`LOOKUPS_A_WINDOW`] face
/// visits. Prints the median and the spread of the nanoseconds a delivery took in each form.
/// Prints its population: the visits that found their face in its tier, of those made.
#[test]
#[ignore = "a measurement of what a delivery's lookups of its faces by id cost against the faces \
            held (docs/router-table-snapshots.md, section 6.9); run with --release --ignored \
            --nocapture on a build host"]
fn the_face_lookups_of_a_delivery_measured_against_the_faces_held() {
    const FORMS: [&str; 2] = ["by_id", "seated"];
    let fwd = RouterForwarder::new(zid(0x01));
    let structure = fwd.table_sharing().id();
    let mut held = Vec::new();
    for band in 1..=ADMITTED / BAND {
        for i in (band - 1) * BAND..band * BAND {
            let peer = Zid::from_slice(&(0x0010_0000 + i as u32).to_be_bytes());
            let (actions, sink) = client(peer);
            fwd.register(FaceId(i), &actions);
            held.push((actions, sink));
        }
        let up = band * BAND;
        let tables = fwd.tables.read();
        for fan_out in DELIVERY_FAN_OUTS
            .into_iter()
            .filter(|fan_out| *fan_out <= up)
        {
            let ids: Vec<FaceId> = (0..fan_out).map(|n| FaceId(n * up / fan_out)).collect();
            let seats: Vec<FaceSeat> = ids
                .iter()
                .map(|id| tables.faces.seat_of(id).expect("the face is held"))
                .collect();
            let tier = tables.faces.held(ids[0]).runtime.tier;
            let deliveries = LOOKUPS_A_WINDOW / fan_out;
            let mut took: [Vec<Duration>; 2] = Default::default();
            let mut found_in_tier = [0u64; 2];
            for window in 0..LOOKUP_WINDOWS {
                let forms = if window % 2 == 0 { [0, 1] } else { [1, 0] };
                for form in forms {
                    let mut found = 0u64;
                    let began = Instant::now();
                    for _ in 0..deliveries {
                        if form == 0 {
                            for id in std::hint::black_box(&ids) {
                                found += u64::from(
                                    tables
                                        .faces
                                        .get(id)
                                        .is_some_and(|state| state.runtime.tier == tier),
                                );
                            }
                        } else {
                            for seat in std::hint::black_box(&seats) {
                                // SAFETY: the seats were read of `tables`, held since.
                                let face = unsafe { tables.faces.seated(*seat) };
                                found += u64::from(face.tier == tier);
                            }
                        }
                    }
                    took[form].push(began.elapsed() / deliveries as u32);
                    found_in_tier[form] += found;
                }
            }
            for (form, name) in FORMS.into_iter().enumerate() {
                println!(
                    "face-lookups: structure={structure} faces_up={up} fan_out={fan_out} \
                     form={name} found_in_tier={}/{} per_delivery {}",
                    found_in_tier[form],
                    LOOKUP_WINDOWS * deliveries * fan_out,
                    nanos_line(&mut took[form])
                );
            }
        }
    }
}

/// The totals the declaration throughput instrument runs, one after the other on one router.
const CHURN_TOTALS: [u64; 3] = [1_000, 10_000, 100_000];

/// How many declarations each frame of the throughput instrument carries, one router each: one, as
/// a client that sends each control message in a frame of its own brings them, and many, as one
/// whose control messages share the frame open while they are staged does.
const CHURN_PER_FRAME: [usize; 2] = [1, 64];

/// One client face declares a queryable and withdraws it, again and again, each time with an id
/// it has not used, as a session does that declares and undeclares beside its own traffic, in
/// frames of each size of [`CHURN_PER_FRAME`]. Prints what one declaration costs the face's thread
/// for each total, run one after the other on the same router, so a later total is measured
/// behind every declaration that came before it.
///
/// That the tables keep nothing of a declaration withdrawn, so that the cost has nothing to grow
/// with, is `a_declaration_withdrawn_leaves_nothing_on_the_heap`'s; this prints the population:
/// how many queryables are held once every one declared was withdrawn.
#[test]
#[ignore = "a measurement of the declarations one face can bring the router a second; run with \
            --release --ignored --nocapture on a build host"]
fn the_declarations_of_one_face_measured_against_their_count() {
    for per_frame in CHURN_PER_FRAME {
        let fwd = RouterForwarder::new(zid(0x01));
        let face = FaceId(1);
        let (actions, _sink) = client(zid(0xC1));
        fwd.register(face, &actions);
        let mut last_id = 0u64;
        for total in CHURN_TOTALS {
            let began = Instant::now();
            let mut frame = Vec::with_capacity(per_frame);
            for _ in 0..total / 2 {
                last_id += 1;
                let declare = wz_session_core::lent_control::LentDeclaration::Queryable {
                    id: last_id,
                    mapping_id: 0,
                    suffix: Some("demo/beside/admin"),
                    info: QueryableInfo::local(false),
                }
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .read_back()
                .expect("build queryable");
                for message in [
                    declare,
                    wz_session_core::lent_control::LentDeclaration::UndeclareQueryable {
                        id: last_id,
                        key: None,
                    }
                    .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                    .read_back()
                    .expect("a retraction"),
                ] {
                    frame.push(NetworkMessage::Declare(Box::new(message)));
                    if frame.len() == per_frame {
                        bring_frame(&fwd, face, std::mem::take(&mut frame));
                    }
                }
            }
            if !frame.is_empty() {
                bring_frame(&fwd, face, frame);
            }
            let cost = began.elapsed() / u32::try_from(total).expect("a total fits");
            println!(
                "declaration-churn: structure={} per_frame={per_frame} declarations={total} \
                 held_after={} per_declaration={}ns per_second={:.0}",
                fwd.table_sharing().id(),
                fwd.client_queryables_seen(),
                cost.as_nanos(),
                1e9 / cost.as_nanos().max(1) as f64,
            );
        }
    }
}

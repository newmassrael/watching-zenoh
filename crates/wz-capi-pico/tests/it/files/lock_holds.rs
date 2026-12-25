// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How many holds of the host's locks one put costs the session that sends it, and one get the two
//! sessions it crosses, between two sessions of the simulated world (`crate::world`) over streams
//! of the program's transport (`crate::streams`), each hold counted as it is let go of
//! (`wz_host_sync::takes`) on the test's thread, the one thread that runs either session.
//!
//! The sender's share is what a program that steps its sessions itself pays for one put: the put,
//! the time told and the sender's steps until the other session's subscriber hears it. The
//! receiver's steps, and its taking of what the sender's link carried in the sender's own send
//! (`streams::delivering`), are the receiver's, and are not counted. A get is counted whole, in
//! both sessions: the get, the time told and both sessions' steps until its final. Every wait is a
//! count of turns, so the count is the same on every host and every run.

// The two sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::backtrace::Backtrace;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use crate::heard_publisher::{on_a_heard_publisher, put, without_arguments, PUTS};
use crate::streams::delivering;

/// The most holds one put may cost its sender: what it costs in the widest form, and no less than in
/// each form the legs build this file in. A change that takes a hold off the path lowers it; one
/// that adds a hold is red here.
const MOST_PER_PUT: usize = 4;

/// Whose holds let go of on this thread are counted.
#[derive(Clone, Copy, PartialEq)]
enum Counting {
    /// None.
    Off,
    /// The sending session's alone: none its link's delivery hands the other session.
    Sender,
    /// Both sessions'.
    Both,
}

std::thread_local! {
    /// Whose holds let go of on this thread are counted.
    static COUNTING: Cell<Counting> = const { Cell::new(Counting::Off) };
    /// Where each counted hold was let go of.
    static HOLDS: RefCell<Vec<Backtrace>> = const { RefCell::new(Vec::new()) };
}

/// The call each release makes (`wz_host_sync::takes::tell`): kept where it is counted.
fn released() {
    let _ = COUNTING.try_with(|on| {
        let whose = on.get();
        if whose == Counting::Both || (whose == Counting::Sender && !delivering()) {
            // Off while the trace is taken, so nothing the capture holds is counted.
            on.set(Counting::Off);
            let trace = Backtrace::force_capture();
            let _ = HOLDS.try_with(|holds| holds.borrow_mut().push(trace));
            on.set(whose);
        }
    });
}

/// Run `f` with the holds of `whose` counted.
fn counted<R>(whose: Counting, f: impl FnOnce() -> R) -> R {
    COUNTING.with(|on| on.set(whose));
    let out = f();
    COUNTING.with(|on| on.set(Counting::Off));
    out
}

/// The files whose functions only take a lock for their caller.
const LOCK_KINDS: [&str; 2] = ["wz-runtime-coop/src/sync.rs", "wz-platform/src/sync.rs"];

/// The frames of `trace` past the release, the guard that made it, the lock kinds it was taken
/// through and the standard library's glue, each as its function and its place: the take's site.
fn site(trace: &Backtrace) -> String {
    let text = trace.to_string();
    let mut frames: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(at) = line.strip_prefix("at ") {
            if let Some(last) = frames.last_mut() {
                let at = at.rsplit_once("crates/").map_or(at, |(_, rest)| rest);
                last.1 = at.to_owned();
            }
        } else if let Some((_, name)) = line.split_once(": ") {
            frames.push((without_arguments(name), String::new()));
        }
    }
    let past_release = frames
        .iter()
        .rposition(|(name, _)| name.contains("wz_host_sync::"))
        .map_or(0, |at| at + 1);
    frames[past_release..]
        .iter()
        .filter(|(name, at)| {
            !at.starts_with("/rustc/")
                && !name.starts_with("core::")
                && !name.contains("drop_in_place")
                && !name.contains("wz_host_sync::")
                && !LOCK_KINDS.iter().any(|file| at.starts_with(file))
        })
        .take(3)
        .map(|(name, at)| format!("{name} @ {at}"))
        .collect::<Vec<_>>()
        .join(" <- ")
}

/// Each site the holds were let go of at, with how many per operation of `PUTS`, the most first.
fn sites(holds: &[Backtrace]) -> String {
    let mut by_site: BTreeMap<String, usize> = BTreeMap::new();
    for trace in holds {
        *by_site.entry(site(trace)).or_default() += 1;
    }
    let mut by_count: Vec<_> = by_site.into_iter().collect();
    by_count.sort_by(|one, other| other.1.cmp(&one.1).then_with(|| one.0.cmp(&other.0)));
    by_count
        .iter()
        .map(|(site, count)| format!("{:>6.2}  {site}", *count as f64 / PUTS as f64))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One put costs the session that sends it no more holds of the host's locks than
/// [`MOST_PER_PUT`]: the put of a publisher that blocks for room, the time told once a pass and
/// the sender's steps until the receiver hears it, as a program over its own transport pays them.
/// CONTROL: every put is heard once, and holds are counted at all. Turned red by a take more on
/// that path; the message names each site and its holds per put.
#[test]
fn a_put_costs_its_sender_no_more_holds_than_it_did() {
    let _program = crate::programs::admit();
    wz_host_sync::takes::tell(Some(released));
    let (holds, per_put) = on_a_heard_publisher(|pair| {
        HOLDS.with(|holds| holds.borrow_mut().clear());
        for _ in 0..PUTS {
            pair.until_heard(
                1,
                // SAFETY: the pair's publisher is live.
                || counted(Counting::Sender, || unsafe { put(pair.publisher) }),
                |pair| counted(Counting::Sender, || pair.sender_pass()),
            );
        }
        let holds = HOLDS.with(|holds| std::mem::take(&mut *holds.borrow_mut()));
        let per_put = sites(&holds);
        (holds.len(), per_put)
    });
    wz_host_sync::takes::tell(None);
    println!(
        "holds per put of the sender: {:.2}\n{per_put}",
        holds as f64 / PUTS as f64
    );
    assert!(holds > 0, "CONTROL: the sender's holds are counted");
    assert!(
        holds <= MOST_PER_PUT * PUTS,
        "a put cost its sender {:.2} holds, past {MOST_PER_PUT}:\n{per_put}",
        holds as f64 / PUTS as f64
    );
}

/// One get, asked of a queryable of the other session and answered by it, costs the two sessions no
/// more holds of the host's locks than [`get::MOST_PER_GET`].
#[cfg(all(feature = "query", feature = "queryable"))]
mod get {
    use super::*;

    use std::ffi::{c_void, CStr};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use wz_capi_pico::platform::z_bytes_from_static_buf;
    use wz_capi_pico::{
        z_bytes_move, z_closure_query, z_closure_query_move, z_closure_reply, z_closure_reply_move,
        z_declare_queryable, z_get, z_loaned_query_t, z_loaned_reply_t, z_owned_bytes_t,
        z_owned_closure_query_t, z_owned_queryable_t, z_query_keyexpr, z_query_reply,
        z_queryable_move, z_session_loan, z_undeclare_queryable, z_view_keyexpr_from_str,
        z_view_keyexpr_loan, z_view_keyexpr_t, Z_OK,
    };

    use crate::heard_publisher::{config, step, TURNS, WARM};
    use crate::streams::Streams;
    use crate::world::{Node, World, TURN_MS};

    /// The most holds one get may cost the two sessions: what it costs in the widest form, whose
    /// sends read the link's QoS and its key form under the session's facts, and no less than in
    /// each form the legs build this file in. A change that takes a hold off the path lowers it;
    /// one that adds a hold is red here.
    pub(super) const MOST_PER_GET: usize = 43;

    /// The key the queryable answers on and the get asks.
    const KEY: &CStr = c"demo/get/holds";

    /// The bytes each reply carries, described where they lie, as the queryable of a program
    /// replies with a buffer of its own.
    static REPLY: [u8; 8] = *b"wz-reply";

    /// What the gets were told: how many were asked, replied to and ended.
    #[derive(Default)]
    struct Told {
        asked: AtomicUsize,
        replies: AtomicUsize,
        finals: AtomicUsize,
    }

    /// The queryable's callback: a reply on the query's own key.
    unsafe extern "C" fn on_query(query: *const z_loaned_query_t, _ctx: *mut c_void) {
        // SAFETY: the query is the session's, live for the call; a payload of this frame, moved
        // into the reply; the bytes are static.
        unsafe {
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(
                z_bytes_from_static_buf(&mut payload, REPLY.as_ptr(), REPLY.len()),
                Z_OK
            );
            assert_eq!(
                z_query_reply(
                    query,
                    z_query_keyexpr(query),
                    z_bytes_move(&mut payload),
                    std::ptr::null()
                ),
                Z_OK,
                "the reply is taken"
            );
        }
    }

    /// A reply to a get.
    unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, ctx: *mut c_void) {
        // SAFETY: the context is the test's `Told`, which outlives every get.
        unsafe { &*ctx.cast_const().cast::<Told>() }
            .replies
            .fetch_add(1, Ordering::SeqCst);
    }

    /// A get's final: its reply closure let go of.
    unsafe extern "C" fn on_final(ctx: *mut c_void) {
        // SAFETY: as `on_reply`.
        unsafe { &*ctx.cast_const().cast::<Told>() }
            .finals
            .fetch_add(1, Ordering::SeqCst);
    }

    /// A get of `session`'s on [`KEY`], told to `told`.
    unsafe fn ask(session: &Node, told: &Told) {
        // SAFETY: a key and a closure of this frame, the closure moved into the get; the context
        // is `told`, which outlives the get.
        unsafe {
            let mut key: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, KEY.as_ptr()), Z_OK);
            let mut closure = std::mem::zeroed();
            let ctx = std::ptr::from_ref(told).cast_mut().cast::<c_void>();
            assert_eq!(
                z_closure_reply(&mut closure, Some(on_reply), Some(on_final), ctx),
                Z_OK
            );
            assert_eq!(
                z_get(
                    z_session_loan(&**session),
                    z_view_keyexpr_loan(&key),
                    std::ptr::null(),
                    z_closure_reply_move(&mut closure),
                    std::ptr::null_mut(),
                ),
                Z_OK,
                "the get is asked"
            );
        }
        told.asked.fetch_add(1, Ordering::SeqCst);
    }

    /// One get costs the two sessions no more holds of the host's locks than [`MOST_PER_GET`]:
    /// the get of the session that listens, the time told once a pass and both sessions' steps
    /// until the get's final, its one reply the dialler's queryable made, as a program over its own
    /// transport pays them. CONTROL: every get is answered once and ends once, and holds are
    /// counted at all. Turned red by a take more on that path; the message names each site and
    /// its holds per get.
    #[test]
    fn a_get_costs_its_sessions_no_more_holds_than_it_did() {
        let _program = crate::programs::admit();
        wz_host_sync::takes::tell(Some(released));
        let world = World::new();
        let streams = Streams::new();
        let told = Told::default();
        // SAFETY: configs, sessions and a queryable of this frame, all let go of before it
        // returns; every get's context is `told`, which outlives them.
        let (holds, per_get) = unsafe {
            let querier = streams.open_listening(&world, &mut config());
            let answerer = streams.open_dialling(&world, &mut config());
            let mut key: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, KEY.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_query_t = std::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, Some(on_query), None, std::ptr::null_mut()),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&*answerer),
                    &mut queryable,
                    z_view_keyexpr_loan(&key),
                    z_closure_query_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );

            // Until the querier knows the queryable: a get every 20 ms of the program's time.
            world.every_until(
                "the queryable answers the querier",
                20,
                || ask(&querier, &told),
                || told.replies.load(Ordering::SeqCst) > 0,
            );
            world.until("every get asked so far to end", || {
                told.finals.load(Ordering::SeqCst) == told.asked.load(Ordering::SeqCst)
            });
            let answered = |counting: bool| {
                let (replies, finals) = (
                    told.replies.load(Ordering::SeqCst),
                    told.finals.load(Ordering::SeqCst),
                );
                let whose = if counting {
                    Counting::Both
                } else {
                    Counting::Off
                };
                counted(whose, || {
                    ask(&querier, &told);
                    for _ in 0..TURNS {
                        if told.finals.load(Ordering::SeqCst) > finals {
                            break;
                        }
                        world.advance_ms(TURN_MS);
                        step(&querier);
                        step(&answerer);
                    }
                });
                assert_eq!(
                    (
                        told.replies.load(Ordering::SeqCst),
                        told.finals.load(Ordering::SeqCst)
                    ),
                    (replies + 1, finals + 1),
                    "CONTROL: the get is answered once and ends once"
                );
            };
            for _ in 0..WARM {
                answered(false);
            }
            HOLDS.with(|holds| holds.borrow_mut().clear());
            for _ in 0..PUTS {
                answered(true);
            }
            let holds = HOLDS.with(|holds| std::mem::take(&mut *holds.borrow_mut()));
            let per_get = sites(&holds);

            z_undeclare_queryable(z_queryable_move(&mut queryable));
            world.close(answerer);
            world.close(querier);
            (holds.len(), per_get)
        };
        wz_host_sync::takes::tell(None);
        println!(
            "holds per get of the two sessions: {:.2}\n{per_get}",
            holds as f64 / PUTS as f64
        );
        assert!(holds > 0, "CONTROL: the sessions' holds are counted");
        assert!(
            holds <= MOST_PER_GET * PUTS,
            "a get cost its sessions {:.2} holds, past {MOST_PER_GET}:\n{per_get}",
            holds as f64 / PUTS as f64
        );
    }
}

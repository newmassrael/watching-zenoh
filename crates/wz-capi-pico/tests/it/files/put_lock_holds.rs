// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How many holds of the host's locks one put costs the session that sends it, between two
//! sessions of the simulated world (`crate::world`) over streams of the program's transport
//! (`crate::streams`), each hold counted as it is let go of (`wz_host_sync::takes`) on the
//! test's thread, the one thread that runs either session.
//!
//! The sender's share is what a program that steps its sessions itself pays for one put: the put,
//! the time told and the sender's steps until the other session's subscriber hears it. The
//! receiver's steps, and its taking of what the sender's link carried in the sender's own send
//! (`streams::delivering`), are the receiver's, and are not counted. Every wait is a count of
//! turns, so the count is the same on every host and every run.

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
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};

use wz_capi_pico::platform::z_bytes_from_static_buf;
use wz_capi_pico::session_step::zext_session_step;
use wz_capi_pico::{
    z_bytes_move, z_closure_sample, z_closure_sample_move, z_config_default, z_config_loan_mut,
    z_congestion_control_t, z_declare_publisher, z_declare_subscriber, z_loaned_sample_t,
    z_owned_bytes_t, z_owned_config_t, z_owned_publisher_t, z_owned_subscriber_t, z_publisher_drop,
    z_publisher_loan, z_publisher_move, z_publisher_options_default, z_publisher_options_t,
    z_publisher_put, z_session_loan, z_subscriber_move, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
    Z_CONFIG_MODE_KEY, Z_OK,
};

use crate::streams::{delivering, Streams};
use crate::world::{Node, World, TURN_MS};

/// The key the sender puts on and the receiver hears.
const KEY: &CStr = c"demo/put/holds";

/// zenoh-pico's `Z_CONGESTION_CONTROL_BLOCK`
/// (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @ `Z_CONGESTION_CONTROL_BLOCK = 1,`).
const CONGESTION_BLOCK: z_congestion_control_t = 1;

/// zenoh-pico's `Z_CONFIG_MULTICAST_SCOUTING_KEY`
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_MULTICAST_SCOUTING_KEY 0x45`).
const MULTICAST_SCOUTING_KEY: u8 = 0x45;

/// The puts that warm the path before any is counted: the first carries the declarations' answers.
const WARM: usize = 4;
/// The puts counted.
const PUTS: usize = 8;
/// The most turns a put waits to be heard.
const TURNS: usize = 64;

/// The most holds one put may cost its sender: what it costs in every form the legs build this file
/// in. A change that takes a hold off the path lowers it; one that adds a hold is red here.
const MOST_PER_PUT: usize = 16;

std::thread_local! {
    /// Whether the holds let go of on this thread are the sender's, to count.
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    /// Where each counted hold was let go of.
    static HOLDS: RefCell<Vec<Backtrace>> = const { RefCell::new(Vec::new()) };
}

/// The call each release makes (`wz_host_sync::takes::tell`): kept where the sender counts.
fn released() {
    let _ = COUNTING.try_with(|on| {
        if on.get() && !delivering() {
            // Off while the trace is taken, so nothing the capture holds is counted.
            on.set(false);
            let trace = Backtrace::force_capture();
            let _ = HOLDS.try_with(|holds| holds.borrow_mut().push(trace));
            on.set(true);
        }
    });
}

/// Run `f` as the sender's work, its holds counted.
fn counted<R>(f: impl FnOnce() -> R) -> R {
    COUNTING.with(|on| on.set(true));
    let out = f();
    COUNTING.with(|on| on.set(false));
    out
}

/// Step `node`'s session once, waiting for nothing.
fn step(node: &Node) {
    // SAFETY: a session of the world, on its drive thread, and no report.
    let stepped = unsafe { zext_session_step(z_session_loan(&**node), 0, std::ptr::null_mut()) };
    assert_eq!(stepped, Z_OK, "a step of a session of the world");
}

/// One pass of the program: the time moved on and told, then the sender stepped, both the
/// sender's, then the receiver stepped.
fn pass(world: &World, sender: &Node, receiver: &Node) {
    counted(|| {
        world.advance_ms(TURN_MS);
        step(sender);
    });
    step(receiver);
}

/// How many samples the receiver's subscriber was handed.
unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    // SAFETY: the context is the test's count, which outlives the subscriber.
    unsafe { &*ctx.cast_const().cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

/// A config of a peer that scouts for nobody: its link is the one the streams carry.
unsafe fn config() -> z_owned_config_t {
    // SAFETY: a config of this frame, filled by the door.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        let loaned = z_config_loan_mut(&mut cfg);
        assert_eq!(
            zp_config_insert(loaned, Z_CONFIG_MODE_KEY, c"peer".as_ptr()),
            Z_OK
        );
        assert_eq!(
            zp_config_insert(loaned, MULTICAST_SCOUTING_KEY, c"false".as_ptr()),
            Z_OK
        );
        cfg
    }
}

/// `name` without its generic arguments, which make a frame of this engine's types unreadable:
/// a `<` after a name or a path separator opens arguments, dropped with their separator; one that
/// opens a qualified path is kept.
fn without_arguments(name: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut kept = 0usize;
    for ch in name.chars() {
        match ch {
            '<' if depth > 0 => depth += 1,
            '<' if out.ends_with(|before: char| {
                before.is_alphanumeric() || before == '_' || before == ':'
            }) =>
            {
                if out.ends_with("::") {
                    out.truncate(out.len() - 2);
                }
                depth = 1;
            }
            '>' if depth > 0 => depth -= 1,
            '<' => {
                kept += 1;
                out.push(ch);
            }
            '>' if kept > 0 => {
                kept -= 1;
                out.push(ch);
            }
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

/// The frames of `trace` past the release, the guard that made it and the standard library's
/// glue, each as its function and its place: the take's site.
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
        })
        .take(3)
        .map(|(name, at)| format!("{name} @ {at}"))
        .collect::<Vec<_>>()
        .join(" <- ")
}

/// Each site the holds were let go of at, with how many per put, the most first.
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

/// The eight bytes each put carries, described where they lie, as a program puts a buffer of its
/// own: no copy is made of them.
static PAYLOAD: [u8; 8] = *b"wz-holds";

/// A put of the publisher's.
unsafe fn put(publisher: &z_owned_publisher_t) {
    // SAFETY: a payload of this frame, filled by the door and moved into the put; the bytes are
    // static; the publisher is the caller's, live.
    unsafe {
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_from_static_buf(&mut payload, PAYLOAD.as_ptr(), PAYLOAD.len()),
            Z_OK
        );
        assert_eq!(
            z_publisher_put(
                z_publisher_loan(publisher),
                z_bytes_move(&mut payload),
                std::ptr::null()
            ),
            Z_OK,
            "the put is taken"
        );
    }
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
    let world = World::new();
    let streams = Streams::new();
    let heard = AtomicUsize::new(0);
    // SAFETY: configs, sessions, a publisher and a subscriber of this frame, all let go of before
    // it returns; the subscriber's context is `heard`, which outlives it.
    let (holds, per_put) = unsafe {
        let sender = streams.open_listening(&world, &mut config());
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, KEY.as_ptr()), Z_OK);
        let mut options: z_publisher_options_t = std::mem::zeroed();
        z_publisher_options_default(&mut options);
        options.congestion_control = CONGESTION_BLOCK;
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&*sender),
                &mut publisher,
                z_view_keyexpr_loan(&key),
                &options
            ),
            Z_OK
        );

        let receiver = streams.open_dialling(&world, &mut config());
        let mut closure = std::mem::zeroed();
        let ctx = std::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_sample), None, ctx),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&*receiver),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );

        // Until the sender knows the subscriber: a put every 20 ms of the program's time.
        world.every_until(
            "the receiver hears the sender",
            20,
            || put(&publisher),
            || heard.load(Ordering::SeqCst) > 0,
        );
        let wait_heard = |counting: bool| {
            let want = heard.load(Ordering::SeqCst) + 1;
            if counting {
                counted(|| put(&publisher));
            } else {
                put(&publisher);
            }
            for _ in 0..TURNS {
                if heard.load(Ordering::SeqCst) >= want {
                    break;
                }
                pass(&world, &sender, &receiver);
            }
            assert_eq!(
                heard.load(Ordering::SeqCst),
                want,
                "CONTROL: the put is heard once"
            );
        };
        for _ in 0..WARM {
            wait_heard(false);
        }
        HOLDS.with(|holds| holds.borrow_mut().clear());
        for _ in 0..PUTS {
            wait_heard(true);
        }
        let holds = HOLDS.with(|holds| std::mem::take(&mut *holds.borrow_mut()));
        let per_put = sites(&holds);

        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        z_publisher_drop(z_publisher_move(&mut publisher));
        world.close(receiver);
        world.close(sender);
        (holds.len(), per_put)
    };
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

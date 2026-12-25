// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publisher of one session of the simulated world (`crate::world`) whose samples a subscriber of
//! another hears over streams of the program's transport (`crate::streams`), for the files that
//! read what a put costs, and the names a file of them prints.
#![allow(dead_code)]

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

use crate::streams::Streams;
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
pub(crate) const WARM: usize = 4;
/// The puts counted, and the gets.
pub(crate) const PUTS: usize = 8;
/// The most turns a put waits to be heard, or a get for its final.
pub(crate) const TURNS: usize = 64;

/// Step `node`'s session once, waiting for nothing.
pub(crate) fn step(node: &Node) {
    // SAFETY: a session of the world, on its drive thread, and no report.
    let stepped = unsafe { zext_session_step(z_session_loan(&**node), 0, std::ptr::null_mut()) };
    assert_eq!(stepped, Z_OK, "a step of a session of the world");
}

/// How many samples the receiver's subscriber was handed.
unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    // SAFETY: the context is the test's count, which outlives the subscriber.
    unsafe { &*ctx.cast_const().cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

/// A config of a peer that scouts for nobody: its link is the one the streams carry.
pub(crate) unsafe fn config() -> z_owned_config_t {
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
pub(crate) fn without_arguments(name: &str) -> String {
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

/// The eight bytes each put carries, described where they lie, as a program puts a buffer of its
/// own: no copy is made of them.
pub(crate) static PAYLOAD: [u8; 8] = *b"wz-holds";

/// A put of the publisher's.
pub(crate) unsafe fn put(publisher: &z_owned_publisher_t) {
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

/// A publisher of one session of the world, which blocks for room, and a subscriber of another that
/// hears its samples, both stepped by the test.
pub(crate) struct Heard<'a> {
    world: &'a World,
    pub(crate) sender: &'a Node,
    receiver: &'a Node,
    pub(crate) publisher: &'a z_owned_publisher_t,
    /// How many samples the subscriber was handed.
    heard: &'a AtomicUsize,
}

impl Heard<'_> {
    /// The sender's half of a pass of the program: the time moved on and told, then the sender
    /// stepped.
    pub(crate) fn sender_pass(&self) {
        self.world.advance_ms(TURN_MS);
        step(self.sender);
    }

    /// Run `puts`, which makes `count` puts, then passes of the program, the sender's half of each
    /// by `sender_pass`, until the subscriber was handed as many samples more, each once.
    pub(crate) fn until_heard(
        &self,
        count: usize,
        puts: impl FnOnce(),
        sender_pass: impl Fn(&Self),
    ) {
        let want = self.heard.load(Ordering::SeqCst) + count;
        puts();
        for _ in 0..TURNS {
            if self.heard.load(Ordering::SeqCst) >= want {
                break;
            }
            sender_pass(self);
            step(self.receiver);
        }
        assert_eq!(
            self.heard.load(Ordering::SeqCst),
            want,
            "CONTROL: each put is heard once"
        );
    }
}

/// Run `f` between two sessions of the world, the publisher of one known to be heard by the
/// subscriber of the other and warmed by `WARM` puts, and close both.
pub(crate) fn on_a_heard_publisher<R>(f: impl FnOnce(&Heard<'_>) -> R) -> R {
    let world = World::new();
    let streams = Streams::new();
    let heard = AtomicUsize::new(0);
    // SAFETY: configs, sessions, a publisher and a subscriber of this frame, all let go of before
    // it returns; the subscriber's context is `heard`, which outlives it.
    unsafe {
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
        let pair = Heard {
            world: &world,
            sender: &sender,
            receiver: &receiver,
            publisher: &publisher,
            heard: &heard,
        };
        for _ in 0..WARM {
            pair.until_heard(1, || put(&publisher), Heard::sender_pass);
        }
        let out = f(&pair);

        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        z_publisher_drop(z_publisher_move(&mut publisher));
        world.close(receiver);
        world.close(sender);
        out
    }
}

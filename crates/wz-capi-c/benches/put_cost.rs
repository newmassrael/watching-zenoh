// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The instructions one `z_publisher_put` costs, for a profiler to run under: `put_cost [PUTS]` puts
//! `PUTS` times (1,000 when not given) on a declared publisher of a client whose peer, in this
//! process too, subscribes to its key.
//!
//! `valgrind --tool=callgrind --toggle-collect=z_publisher_put` of it collects what runs inside the
//! call alone, so neither the receiving side nor the setup is in the number. Run it at 0 and at a
//! count, and divide the difference by the count: the first run is the control that nothing else is
//! collected. The send path has lanes whose whole value is an instruction count, which a change that
//! has nothing to do with the lane loses quietly.
//!
//! It judges no time and no count. It ends once every put arrived, so what it profiles is no put that
//! was dropped.

// The sessions of the crate's tests on the host, and the owner of one.
#[path = "../tests/it/opened.rs"]
mod opened;
#[path = "../tests/system/session.rs"]
mod session;

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use wz_capi_c::abi::{
    z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_sample_t, z_moved_publisher_t,
    z_moved_subscriber_t, z_owned_bytes_t, z_owned_closure_sample_t, z_owned_publisher_t,
    z_owned_subscriber_t, z_view_keyexpr_t,
};
use wz_capi_c::bytes::{z_bytes_copy_from_buf, z_bytes_len};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::publisher::{
    z_declare_publisher, z_publisher_loan, z_publisher_put, z_undeclare_publisher,
};
use wz_capi_c::result::Z_OK;
use wz_capi_c::sample::z_sample_payload;
use wz_capi_c::session::z_session_loan;
use wz_capi_c::sub::{z_closure_sample, z_declare_subscriber, z_undeclare_subscriber};
use wz_host_test_support::stall::until;

/// The bytes of a counted put, and of one that is not.
const COUNTED: [u8; 64] = [7; 64];
const UNCOUNTED: usize = 4;

/// The most puts the receiver is let behind by. A sender that runs ahead of its receiver, as under
/// valgrind, which runs one thread at a time, fills the link's queue and waits for room inside the
/// call, and what the wait costs is then counted.
const BEHIND: usize = 100;

unsafe extern "C" fn arrived(sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the context is `main`'s leaked counter, and the sample is live for the call.
    unsafe {
        if z_bytes_len(z_sample_payload(sample)) == COUNTED.len() {
            (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
        }
    }
}

fn main() {
    // `cargo bench` hands a program of its own harness `--bench`.
    let puts: usize = std::env::args()
        .skip(1)
        .find(|arg| arg != "--bench")
        .map_or(1_000, |arg| arg.parse().expect("PUTS is a number"));
    let count: &'static AtomicUsize = Box::leak(Box::default());
    let peer = session::listening("tcp/127.0.0.1:0", &[]);
    let at = format!("tcp/127.0.0.1:{}", session::port_of(&peer));
    let client = session::dialled(&at, &[]);
    // SAFETY: every handle is a local of this function's, handed on by move, and what a door borrows
    // stands for its call; the counter is leaked.
    unsafe {
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"bench/put".as_ptr()),
            Z_OK
        );
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        let context = std::ptr::from_ref(count).cast_mut().cast();
        z_closure_sample(&mut closure, Some(arrived), None, context);
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        let declared = z_declare_subscriber(
            z_session_loan(&*peer),
            &mut subscriber,
            z_view_keyexpr_loan(&key),
            (&raw mut closure).cast::<z_moved_closure_sample_t>(),
            std::ptr::null_mut(),
        );
        assert_eq!(declared, Z_OK);
        // Behind it the client knows of a subscriber of the key.
        session::a_put_crosses(&client, &peer, "bench/put", UNCOUNTED);

        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        let declared = z_declare_publisher(
            z_session_loan(&*client),
            &mut publisher,
            z_view_keyexpr_loan(&key),
            std::ptr::null_mut(),
        );
        assert_eq!(declared, Z_OK);
        for put in 1..=puts {
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            let copied = z_bytes_copy_from_buf(&mut payload, COUNTED.as_ptr(), COUNTED.len());
            assert_eq!(copied, Z_OK);
            let sent = z_publisher_put(
                z_publisher_loan(&publisher),
                (&raw mut payload).cast::<z_moved_bytes_t>(),
                std::ptr::null_mut(),
            );
            assert_eq!(sent, Z_OK);
            if put % BEHIND == 0 || put == puts {
                until(format_args!("put {put} to arrive"), || {
                    count.load(Ordering::SeqCst) == put
                });
            }
        }
        z_undeclare_publisher((&raw mut publisher).cast::<z_moved_publisher_t>());
        z_undeclare_subscriber((&raw mut subscriber).cast::<z_moved_subscriber_t>());
    }
    println!("{puts} puts of {} bytes arrived", COUNTED.len());
}

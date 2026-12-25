//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-shm 1.10.2, file
// src/watchdog/periodic_task.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a
// partial derivative and a modified one: what is here are this crate's own tests of
// the watchdog's thread on the host;
// upstream has no file of them, and none of them is upstream's.

//! The watchdog of the process over the buffers of two providers, one of them left unwatched.

use wz_host_test_support::stall::until;
use zenoh_buffers::ZSlice;
use zenoh_core::Wait;
use zenoh_shm::{
    api::{
        buffer::zshm::ZShm,
        protocol_implementations::posix::posix_shm_provider_backend::PosixShmProviderBackend,
        provider::shm_provider::{ShmProvider, ShmProviderBuilder},
    },
    ShmBufInner,
};

type Provider = ShmProvider<PosixShmProviderBackend>;

fn provider() -> Provider {
    ShmProviderBuilder::default_backend(1usize << 16)
        .wait()
        .expect("a provider")
}

/// Leave a buffer of `provider` that one reference is counted of and nobody confirms, as one on
/// its way to a receiver is.
fn leave_a_buffer_on_its_way(provider: &Provider) {
    let buffer: ZShm = provider.alloc(64).wait().expect("a buffer").into();
    let slice = ZSlice::from(buffer);
    let held = slice
        .downcast_ref::<ShmBufInner>()
        .expect("a buffer of shared memory");
    // SAFETY: the reference is never given back, which keeps the buffer from its provider until the
    // watchdog gives up on it: what is under test. Nothing reads the buffer after.
    unsafe { held.inc_ref_count() };
}

/// The bytes of the largest buffer `provider` takes back, one the watchdog gave up on included.
fn taken_back(provider: &Provider) -> usize {
    // SAFETY: nobody reads a buffer of these providers.
    unsafe { provider.garbage_collect_unsafe() }
}

/// The watchdog gives up on a watched provider's buffer that nobody confirms, beside a provider
/// left unwatched in the same process, whose buffer it never takes though it was left first. So a
/// simulated world and a test of the watchdog can share a process. The second watched buffer is
/// left once the first was given up on, so by its end the watchdog has walked what it watches at
/// least twice with the unwatched one unconfirmed. Turned red by a provider left unwatched whose
/// buffers are handed to the watchdog, and it never ends where leaving one unwatched stops the
/// watchdog for all.
#[test]
fn the_watchdog_gives_up_on_the_buffers_of_a_watched_provider_alone() {
    let (left, watched) = (provider().unwatched(), provider());
    assert!(!left.is_watched() && watched.is_watched());
    leave_a_buffer_on_its_way(&left);
    for _ in 0..2 {
        leave_a_buffer_on_its_way(&watched);
        until("the watchdog to give up on a buffer", || {
            taken_back(&watched) > 0
        });
    }
    assert_eq!(taken_back(&left), 0, "the unwatched one is still counted");
}

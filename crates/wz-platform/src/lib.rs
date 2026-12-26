// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The platform an engine and a C ABI stand on: what they ask of the system they run on.
//!
//! - [`sync`]: the one lock shared state is held under, the host's or a critical section an MCU
//!   image links, and the debug mark of a session's lock held by the calling thread.
//! - [`os`]: the mutex held across a step, the condition variable a thread waits on with it, the
//!   identity of the calling thread, a thread of its own and a sleep: the host's own calls
//!   (`wz-host-sync`), with `std` or without (`os-sys`), or in an MCU image the kernel's, through
//!   the `wz_os_*` functions the image links; and the set of threads inside a section
//!   (`os::ThreadSet`), marked without thread-local storage.
//! - `file`: a file of the host read whole into the heap, a full heap answered, through the host's
//!   own calls.
//! - `host_load`: how busy the host's CPUs are and how many threads the process runs, as the host
//!   says it (`std`).
//! - [`tls_material`]: the TLS material an open carries, resolved to PEM bytes, which both engines
//!   build their channels from.
//! - [`caller_span`]: the tracing span of the code that opens or closes a session, carried across
//!   the threads and onto the tasks an engine does that work on (`tracing-instrument`).
//!
//! It names no session and no engine: the session core, the engine port, the engines and the C
//! ABIs are built on it, and it is built on none of them.

#![cfg_attr(not(feature = "std"), no_std)]
// Total functions in release code (docs/c-abi-architecture.md, P6): no panic is reachable from
// input. A module not yet converted is allowed by name with its row of the totality debt register
// (section 7 of that document), which scripts/lib/totality_debt_gate.py holds to these attributes.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented,
        clippy::arithmetic_side_effects
    )
)]

#[cfg(test)]
use wz_test_panics as _;

extern crate alloc;

pub mod caller_span;
#[cfg(all(any(unix, windows), any(feature = "std", feature = "os-sys")))]
pub mod file;
#[cfg(feature = "std")]
pub mod host_load;
pub mod os;
pub mod secret_bytes;
pub mod sync;
pub mod tls_material;

// The functions an image links for `os`, in a test build of neither host form, this crate's or
// that of a crate over it (`image-stand-in`): the kernel arm's callers link as an image's do.
#[cfg(all(
    any(test, feature = "image-stand-in"),
    not(feature = "std"),
    not(feature = "os-sys")
))]
mod image_stand_in;

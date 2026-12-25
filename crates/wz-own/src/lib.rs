// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ownership kernel: the one place a count of a value's holders ([`DynCount`], [`Owed`]) and
//! a claim of a place ([`ClaimCell`], [`Claim`]) are taken and given back.
//!
//! A value whose drop gives something back is made here from the evidence that it was taken, a
//! type whose fields no other crate can name: a holder of a count is a newtype over [`Owed`], made
//! by a take that succeeded and by nothing on the path of one refused, and its drop is the
//! `Owed`'s; a claim of a place is a [`Claim`], made by [`ClaimCell::try_claim`] alone. So a
//! holder built and dropped where nothing was taken, which would give back a count no one took or
//! free a place another holds, does not compile outside this crate, and the count of a value is
//! the number of its live `Owed`. What re-enters from a raw pointer ([`Owed::from_raw`],
//! [`Owed::another_of`]), where a held value's count lies ([`CountLayout`]) and a child's
//! reference to the parent it lies under, which counts nothing ([`Under::of`]), are the trusted
//! surface left, each an `unsafe` its caller states the contract of. A parent retires those
//! children first, in its last holder's run ([`RetiresFirst`]). A broken invariant found at run
//! time, a count given back where no holder was left, ends the program by one body ([`trap`]).
//!
//! Every atomic of the kernel goes through one module (`sync`), which a test build with
//! `--cfg loom` makes loom's, so loom searches the interleavings of the counts and the claims
//! (`interleavings`); the enumerations (`sequences`) run every short sequence of operations
//! against a model of the holders. The design, its invariants and its steps:
//! `docs/design/own-kernel.md`.

#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
#![deny(
    clippy::undocumented_unsafe_blocks,
    clippy::multiple_unsafe_ops_per_block,
    clippy::missing_safety_doc
)]

#[cfg(test)]
use wz_test_panics as _;

#[cfg(test)]
extern crate std;

mod sync;

pub mod claim;
pub mod count;
pub mod fatal;
pub mod owed;
pub mod under;

#[cfg(all(test, loom))]
mod interleavings;
#[cfg(all(test, not(loom)))]
mod sequences;

pub use claim::{Claim, ClaimCell};
pub use count::{DynCount, MOST_HOLDERS, ONE_THREAD_LETS_GO};
pub use fatal::trap;
pub use owed::{CountLayout, Owed};
pub use under::{RetiresFirst, Under};

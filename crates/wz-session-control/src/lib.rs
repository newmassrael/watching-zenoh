// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's control plane as one body over values (`docs/design/control-plane-non-generic.md`).
//!
//! What the session decides to tell its peers is written here over no link stack, clock source or
//! callback of an ABI: this crate is built against the session core alone, so it cannot name one,
//! and an engine instantiated over each of them shares the one copy of it.
//!
//! [`Change`] is a change of the session's declarations as a peer is told it, generic over the
//! form of its texts alone: borrowed from the tables that keep them, or kept by a holder that needs
//! them after the tables are let go of. [`Change::in_form`] carries a change from one form into
//! another by the one walk over its text fields ([`Texts`]). [`ControlMsg`] is what a link is
//! written: a change, or one of the messages a link is sent beside the declarations. [`owed`] is
//! the one writer of what a face is owed of the declarations, read off the tables.

#![no_std]

#[cfg(test)]
use wz_test_panics as _;

mod change;
mod message;
pub mod owed;

#[cfg(feature = "group")]
pub use change::{Asked, FilterAsk, GroupGone};
pub use change::{Change, Interest, Texts, Wire};
pub use message::ControlMsg;

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a row of a multicast group's member table
//! (`multicast_dispatch::MulticastDispatcher`) is made of past the table's own columns: the word
//! its member's gates are kept in ([`WordCell`]), and what the group's read keeps of the member's
//! messages between two datagrams ([`MemberColumn`]). One type names both ([`MemberRow`]), so a
//! host states its table's row once and everything that walks the table is made over that name.
//!
//! A word alone names a row that keeps nothing of its member's messages: the chains lie where the
//! host put them, as in a reassembly Router keyed by the row. [`RowWithChains`] names one whose
//! member's chains lie in it, as zenoh-pico's member entry holds its own two buffers
//! (`_z_transport_peer_multicast_t`), so the table that admits a member and lets it go is the one
//! that holds its chains, and no second table follows the first.

use crate::runtime_cell::WordCell;

/// The rows of a group's member table: see the module's text.
pub trait MemberRow {
    /// The word each member's gates are kept in.
    type Word: WordCell;
    /// What the row keeps of its member's messages.
    type Chains: MemberColumn;
}

/// What a row of a group's member table keeps of its member's messages between two datagrams.
pub trait MemberColumn {
    /// The column of a row no member holds, and of a member no message of which is under way.
    const EMPTY: Self;
    /// The most chain buffers the column holds claimed at once.
    const CHAINS: usize;
}

impl MemberColumn for () {
    const EMPTY: Self = ();
    const CHAINS: usize = 0;
}

impl<W: WordCell> MemberRow for W {
    type Word = W;
    type Chains = ();
}

/// A row whose member's gates are kept in `W` and whose member's chains lie in it, in `C`.
pub struct RowWithChains<W, C>(core::marker::PhantomData<(W, C)>);

impl<W: WordCell, C: MemberColumn> MemberRow for RowWithChains<W, C> {
    type Word = W;
    type Chains = C;
}

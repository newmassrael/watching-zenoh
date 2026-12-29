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
//!
//! A row's told column ([`MemberTold`]) is what the session's watchers of its faces are still to be
//! told of the row's member: the host's, as the places of the faces' changes are. A row whose column
//! holds it is given to no new member, as a face's place whose departure is untold is given to no
//! face, so the member table is the one record of a member for every reader.

use crate::runtime_cell::WordCell;

/// The rows of a group's member table: see the module's text.
pub trait MemberRow {
    /// The word each member's gates are kept in.
    type Word: WordCell;
    /// What the row keeps of its member's messages.
    type Chains: MemberColumn;
    /// What the session's watchers of its faces are still to be told of the row's member.
    type Told: MemberTold;
    /// Whether a member met at another address while it stands at one keeps its row, and what it
    /// declared, in doubt until it says it again
    /// (`crate::multicast_dispatch::JoinOutcome::Moved`): of a host that marks a member's
    /// declarations and lets go of those left marked.
    const TAKES_OVER: bool = false;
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

/// What a row of a group's member table holds of what its member's watchers are still to be told.
/// The table keeps the row for it while it holds the row ([`Self::holds`]): a member that went is
/// told gone before another member takes its row.
pub trait MemberTold {
    /// The column of a row no member ever held.
    const EMPTY: Self;
    /// Whether the column keeps the row from the next member.
    fn holds(&self) -> bool;
}

impl MemberTold for () {
    const EMPTY: Self = ();

    #[inline]
    fn holds(&self) -> bool {
        false
    }
}

impl<W: WordCell> MemberRow for W {
    type Word = W;
    type Chains = ();
    type Told = ();
}

/// A row whose member's gates are kept in `W`, whose member's chains lie in it, in `C`, and whose
/// told column is `T`, and which a member met at another address keeps where `TAKES_OVER`.
pub struct RowWithChains<W, C, T = (), const TAKES_OVER: bool = false>(
    core::marker::PhantomData<(W, C, T)>,
);

impl<W: WordCell, C: MemberColumn, T: MemberTold, const TAKES_OVER: bool> MemberRow
    for RowWithChains<W, C, T, TAKES_OVER>
{
    type Word = W;
    type Chains = C;
    type Told = T;
    const TAKES_OVER: bool = TAKES_OVER;
}

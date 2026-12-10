// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Shared registration-failure taxonomy for the application-layer
//! registries.
//!
//! R311gb (Track 2) — every bounded registry's `register*` /
//! `on_*_declared_sink` entry point can fail in exactly the same two ways
//! on the fixed (MCU) backing: the backing table is at its declared
//! [`crate::caps`] capacity, or a stored keyexpr exceeds
//! [`crate::caps::MAX_KEYEXPR_BYTES`]. Rather than each registry minting a
//! byte-identical private error enum (the R311hd..hg state had five),
//! they share this single type — the SSOT for "a bounded registry
//! rejected a registration."
//!
//! Not every registry produces every variant: the reply registry and the
//! declaration-observer registries store no keyexpr, so they only ever
//! return [`RegisterError::TableFull`]. This is the idiomatic shared-error
//! shape (cf. `std::io::Error`'s kinds) — a single operation produces a
//! subset of the type's variants. On the growable (AP) backing no variant
//! but [`RegisterError::IdsExhausted`] is ever returned, and that one only
//! after four billion registrations: the table and keyexpr buffer grow past
//! the advisory capacity, so the closure-taking convenience wrappers
//! `.expect()` the result -- which is why those wrappers are not compiled with
//! `bounded-heapless`, the fixed backing an MCU build selects while still
//! linking an allocator ([`crate::bounded::ENFORCES_CAPACITY`]).

/// Failure modes of a bounded registry registration, on every backing.
/// Shared across [`crate::pubsub`], [`crate::query`],
/// [`crate::reply`], and the [`crate::declare`] registries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterError {
    /// The registry holds as many entries as it admits: its fixed backing is
    /// at its declared [`crate::caps`] capacity, or it holds the quota its
    /// creator stated in the session's limits ([`crate::limits`]), or the
    /// session's key arena has no room for the entry's key
    /// ([`crate::key_arena`], on the lent storage policy).
    TableFull,
    /// A stored keyexpr exceeds [`crate::caps::MAX_KEYEXPR_BYTES`].
    /// Produced by registries that store a keyexpr pattern
    /// (subscriber / queryable / liveliness-subscriber) and, since
    /// R311y833, by the REPLY registry too: a pending z_get stores the
    /// keyexpr it was asked under so it can keep zenoh's matching-reply
    /// guarantee ([`crate::reply_acceptance`]). This doc previously said
    /// "never by the reply ... registries"; that ceased to be true when the
    /// guarantee landed. The declaration-observer registry still never
    /// produces it.
    KeyexprTooLong,
    /// The image is built with a closed key set and does not declare this entity on this key
    /// (`key-set-closed`). Produced only by the subscriber table of a closed build.
    KeyNotInSet,
    /// Every declaration id the session can put on the wire has been handed
    /// out. A declaration id is an `EntityId`, a `u32`
    /// (`commons/zenoh-protocol/src/core/mod.rs` @ `pub type EntityId = u32;`),
    /// and upstream's decoder refuses a wider one, so the registry refuses the
    /// registration rather than reuse an id a live declaration may still hold.
    /// Produced by the subscriber table and the queryable registry, whose
    /// ids are the declaration ids on the wire.
    IdsExhausted,
    /// The entity the declaration is made on is not declared: a matching listener's write filter,
    /// undeclared with its publisher or querier.
    OwnerGone,
    /// A key expression declaration the entity's row would hold (the one its key is named by, or
    /// the one of its own key) has as many holders as its count holds
    /// ([`crate::session_tables::KeyexprHolds`]).
    KeyexprHoldsFull,
    /// The entries of the entry's kind, counted with the slots kept past those of its kind that went
    /// while told to a peer, are as many as it admits, though those standing alone are fewer: room
    /// held for retractions not yet told, given back as each peer takes them. Produced only by
    /// tables that keep what each peer was told.
    RetractionsOwed,
}

impl core::fmt::Display for RegisterError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TableFull => {
                f.write_str("registry table full: at its capacity or at its stated quota")
            }
            Self::KeyexprTooLong => f.write_str("registry keyexpr exceeds declared capacity"),
            Self::KeyNotInSet => f.write_str("keyexpr is not declared in the image's key set"),
            Self::IdsExhausted => {
                f.write_str("registry has handed out every 32-bit declaration id")
            }
            Self::OwnerGone => f.write_str("the entity the declaration is made on is not declared"),
            Self::KeyexprHoldsFull => {
                f.write_str("a declaration the entity names has no room for one more holder")
            }
            Self::RetractionsOwed => {
                f.write_str("registry room is held by retractions not yet told to a peer")
            }
        }
    }
}

impl core::error::Error for RegisterError {}

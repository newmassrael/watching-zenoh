// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The widths zenoh gives the two identifiers a session allocates and the wire
//! carries: a key expression's scope and a request's id.
//!
//! Upstream reads both bounded, so a peer that states a wider value is refused
//! rather than truncated (`commons/zenoh-codec/src/core/wire_expr.rs` @
//! `let zodec = Zenoh080Bounded::<ExprId>::new();`,
//! `commons/zenoh-codec/src/network/request.rs` @
//! `let id: RequestId = bodec.read(&mut *reader)?;`). The codecs read them at
//! these widths (`sources/codecs/wireexpr_local.scxml`,
//! `wireexpr_nonlocal.scxml`, `request.scxml`, `response.scxml`,
//! `response_final.scxml`), which is where the refusal happens; a session holds
//! them at the same widths, so an identifier it allocates is one the wire can
//! carry and one it reads needs no narrowing.

/// A key expression's scope, and the id a `DeclareKeyExpr` maps it under
/// (`commons/zenoh-protocol/src/core/wire_expr.rs` @ `pub type ExprId = u16;`).
pub type ExprId = u16;

/// The `ExprId` a `DeclareKeyExpr` or `UndeclareKeyExpr` names, or the scope a
/// declaration's key expression extension carries, from the 64 bits it is read
/// into.
///
/// Upstream reads both UNBOUNDED and narrows them, so a wider value is
/// truncated and not refused (`commons/zenoh-codec/src/network/declare.rs` @
/// `let id: ExprId = self.codec.read(&mut *reader)?;` and @
/// `let scope: ExprLen = self.codec.read(&mut zeader)?;`, `Zenoh080` reads that
/// end in `x as $uint`), unlike the scope of a key expression, which it bounds.
/// The codec keeps those fields at 64 bits for that reason, and this is the one
/// place a session narrows them.
pub const fn declared_expr_id(wire: u64) -> ExprId {
    wire as ExprId
}

/// The key an `ExprId` has in a PEER's mapping table.
///
/// A peer's table is a session's generic id map (`crate::id_map::IdMap`, a
/// plain `HashMap` on the heap profile), which every kind of declared id shares
/// and which keys by 64 bits; an `ExprId` enters it widened, losing nothing.
/// Our own table (`crate::declared_keyexprs::DeclaredKeyexprs`) holds only ids we
/// allocate; it shares the id map, so it keys by the `ExprId` widened the same way.
pub const fn peer_key(id: ExprId) -> u64 {
    id as u64
}

/// [`peer_key`] of the id a `DeclareKeyExpr` or `UndeclareKeyExpr` names, as
/// upstream narrows it ([`declared_expr_id`]): what a peer's declaration binds
/// and unbinds.
pub const fn declared_peer_key(wire: u64) -> u64 {
    peer_key(declared_expr_id(wire))
}

/// The key the id `id` a sender declared has in an alias table that holds the declarations of
/// more than one sender, the members of a group among them: `sender` in the high half and the id
/// in the low, so the same id from two senders is two keys, as each peer's declarations are a name
/// space of their own. A table of one peer's declarations reads them as sender 0, whose key is
/// [`peer_key`] itself.
pub const fn sender_peer_key(sender: u64, id: ExprId) -> u64 {
    (sender << 32) | peer_key(id)
}

/// [`sender_peer_key`] of the id a `DeclareKeyExpr` or `UndeclareKeyExpr` names, narrowed as
/// [`declared_peer_key`] narrows it.
pub const fn declared_sender_peer_key(sender: u64, wire: u64) -> u64 {
    sender_peer_key(sender, declared_expr_id(wire))
}

/// A request's id, which its responses name
/// (`commons/zenoh-protocol/src/network/request.rs` @ `pub type RequestId = u32;`).
pub type RequestId = u32;

/// The low bits of a request id that carry the row its entry was held in, in a table of pending
/// gets whose ids each name one entry ([`request_id_at`]).
pub const REQUEST_ROW_BITS: u32 = 8;

/// The mask of the [`REQUEST_ROW_BITS`] of a request id.
const REQUEST_ROW_MASK: RequestId = (1 << REQUEST_ROW_BITS) - 1;

/// The request id of an entry held in row `row` of its table of pending gets, `serial` being
/// what the face's counter gave: the serial above the row, so the answer that names the id names
/// the row, and the table reads that row before it walks any other. The serial is what keeps a
/// row held again from being named by the id of the entry it held before; it wraps, as upstream's
/// counter does. A row past the [`REQUEST_ROW_BITS`] is carried cut, which the table reads as a
/// row that does not hold the id, and walks.
pub const fn request_id_at(serial: RequestId, row: usize) -> RequestId {
    (serial << REQUEST_ROW_BITS) | (row as RequestId & REQUEST_ROW_MASK)
}

/// The row a request id carries ([`request_id_at`]).
pub const fn request_row(rid: RequestId) -> usize {
    (rid & REQUEST_ROW_MASK) as usize
}

/// The id a session declares an entity under: a subscriber, a queryable, a
/// token (`commons/zenoh-protocol/src/core/mod.rs` @ `pub type EntityId = u32;`).
pub type EntityId = u32;

/// The value a `u32` id space's counter moves to when the id it holds, `held`,
/// is taken, or `None` when `held` is past `u32::MAX` and the space is spent.
///
/// The counter is 64 bits wide so that it can stand one past `u32::MAX` and stay
/// there: a space that wrapped would hand out an id a live declaration may still
/// hold, where upstream's counter wraps (`zenoh/src/net/runtime/mod.rs` @
/// `self.next_id.fetch_add(1, Ordering::SeqCst)`). It is a plain step so that a
/// counter of any atomic type can take it as a `fetch_update`, and a counter
/// under a lock can apply it directly; [`u32_id_taken`] reads the result.
pub const fn next_u32_id(held: u64) -> Option<u64> {
    if held <= u32::MAX as u64 {
        // `held` is at most `u32::MAX` here, so the next id fits.
        Some(held.saturating_add(1))
    } else {
        None
    }
}

/// The id a `fetch_update` of a `u32` id space's counter by [`next_u32_id`]
/// took, or `None` when the space was spent and the counter did not move.
pub fn u32_id_taken(update: Result<u64, u64>) -> Option<u32> {
    update.ok().and_then(|held| u32::try_from(held).ok())
}

/// The entity id of the `index`th of a fixed list of declarations numbered from
/// 1, or `None` for an index past the last `u32` id: a list that long sends its
/// tail under no id rather than under a wrapped one.
pub fn listed_entity_id(index: usize) -> Option<EntityId> {
    index
        .checked_add(1)
        .and_then(|id| EntityId::try_from(id).ok())
}

/// An interest's id (`commons/zenoh-protocol/src/network/interest.rs` @
/// `pub type InterestId = u32;`), which also correlates a liveliness get's
/// replies, as a request id correlates a get's.
pub type InterestId = u32;

/// The `InterestId` a session's 64-bit interest id is on the wire.
///
/// A session allocates interest ids in the `u32` space and tables them at 64
/// bits, so for its own ids this loses nothing; upstream reads one unbounded and narrows it (`commons/zenoh-codec/src/network/interest.rs`
/// @ `let id = self.codec.read(&mut *reader)?;`, into an `InterestId`), so this
/// is the id a peer answers with, and the one a reply sink is handed.
pub const fn interest_id_as_read(id: u64) -> InterestId {
    id as InterestId
}

/// The Interest ids a session asks its liveliness snapshots under: every id with this bit set,
/// each the request id of its get under that bit ([`snapshot_interest_id`]). Every other Interest
/// the session asks (a liveliness subscriber's, a matching listener's, a write filter's) takes an
/// id below it ([`next_interest_id`]), so on one link a snapshot and any other Interest never
/// share an id, and the answer to a snapshot is found by its get's row as a query's reply is, with
/// no id registered per face.
pub const SNAPSHOT_INTERESTS: InterestId = 1 << 31;

/// The Interest id the liveliness snapshot of the get whose request id is `rid` is asked under:
/// `rid` with [`SNAPSHOT_INTERESTS`] set, its row kept ([`request_row`]), so the answer names the
/// get's row as a query's reply does.
pub const fn snapshot_interest_id(rid: RequestId) -> InterestId {
    SNAPSHOT_INTERESTS | rid
}

/// The value an Interest id counter moves to when the id it holds, `held`, is taken, or `None`
/// once `held` reaches [`SNAPSHOT_INTERESTS`]: the space of a session's other Interests ends
/// where its snapshots' begins, and stays spent there, as [`next_u32_id`] stays past `u32::MAX`.
pub const fn next_interest_id(held: u64) -> Option<u64> {
    if held < SNAPSHOT_INTERESTS as u64 {
        // `held` is below the snapshots' first id here, so the next value fits.
        Some(held.saturating_add(1))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declared_id_wider_than_the_scope_is_truncated_as_upstream_reads_it() {
        assert_eq!(declared_expr_id(7), 7);
        assert_eq!(declared_expr_id(u64::from(ExprId::MAX)), ExprId::MAX);
        assert_eq!(declared_expr_id(u64::from(ExprId::MAX) + 1), 0);
        assert_eq!(declared_expr_id(0x1_0005), 5);
    }

    #[test]
    fn a_peer_key_is_the_id_widened_and_a_declared_one_is_narrowed_first() {
        assert_eq!(peer_key(ExprId::MAX), 0xFFFF);
        assert_eq!(declared_peer_key(0x1_0005), 5);
        assert_eq!(declared_peer_key(42), 42);
    }

    #[test]
    fn a_u32_id_space_steps_to_one_past_its_last_id_and_no_further() {
        assert_eq!(next_u32_id(1), Some(2));
        assert_eq!(
            next_u32_id(u64::from(u32::MAX)),
            Some(u64::from(u32::MAX) + 1)
        );
        assert_eq!(next_u32_id(u64::from(u32::MAX) + 1), None);
    }

    #[test]
    fn a_taken_u32_id_is_the_counter_before_the_step() {
        assert_eq!(u32_id_taken(Ok(7)), Some(7));
        assert_eq!(u32_id_taken(Ok(u64::from(u32::MAX))), Some(u32::MAX));
        assert_eq!(u32_id_taken(Err(u64::from(u32::MAX) + 1)), None);
    }

    #[test]
    fn a_listed_declaration_is_numbered_from_one_up_to_the_last_u32_id() {
        assert_eq!(listed_entity_id(0), Some(1));
        assert_eq!(listed_entity_id(4), Some(5));
        let last = usize::try_from(u32::MAX - 1).expect("a u32 index fits usize here");
        assert_eq!(listed_entity_id(last), Some(u32::MAX));
        assert_eq!(listed_entity_id(last + 1), None);
        assert_eq!(listed_entity_id(usize::MAX), None);
    }

    #[test]
    fn an_interest_id_is_narrowed_to_the_width_upstream_reads() {
        assert_eq!(interest_id_as_read(9), 9);
        assert_eq!(
            interest_id_as_read(u64::from(InterestId::MAX)),
            InterestId::MAX
        );
        assert_eq!(interest_id_as_read(u64::from(InterestId::MAX) + 3), 2);
    }

    /// An Interest counter hands out the id below the snapshots' first and then nothing, and stays
    /// spent: a counter set past it (the whole `u32` space handed out) hands out nothing either.
    /// Turned red by a `next_interest_id` bounded by `u32::MAX`, which hands a snapshot's id.
    #[test]
    fn an_interest_id_space_ends_below_the_snapshots_ids() {
        let first = u64::from(SNAPSHOT_INTERESTS);
        assert_eq!(next_interest_id(0), Some(1));
        assert_eq!(next_interest_id(first - 1), Some(first));
        assert_eq!(next_interest_id(first), None);
        assert_eq!(next_interest_id(u64::from(u32::MAX) + 1), None);
    }

    /// A snapshot's Interest id is its get's request id with the top bit set, whatever that id's
    /// serial: so it is never an id the Interest counter hands out, and two rows are two ids.
    /// Turned red by a `snapshot_interest_id` that leaves the bit off, or masks the row.
    #[test]
    fn a_snapshots_interest_id_is_its_request_id_over_the_reserved_bit() {
        for rid in [0, 1, request_id_at(5, 3), SNAPSHOT_INTERESTS - 1, u32::MAX] {
            let id = snapshot_interest_id(rid);
            assert_ne!(id & SNAPSHOT_INTERESTS, 0, "rid {rid:#x}");
            assert_eq!(id & !SNAPSHOT_INTERESTS, rid & !SNAPSHOT_INTERESTS);
            assert_eq!(request_row(id), request_row(rid), "the row is kept");
        }
        assert_ne!(
            snapshot_interest_id(request_id_at(5, 3)),
            snapshot_interest_id(request_id_at(5, 4))
        );
    }

    /// A request id carries its row below its serial: the row read back is the row held, two
    /// serials of one row are two ids, and a row past the carried bits is carried cut. Turned red
    /// by the serial written over the row, or by the row's bits not masked off the serial.
    #[test]
    fn a_request_id_carries_its_row_below_its_serial() {
        assert_eq!(request_row(request_id_at(5, 3)), 3);
        assert_eq!(request_row(request_id_at(u32::MAX, 0)), 0);
        assert_ne!(request_id_at(5, 3), request_id_at(6, 3));
        assert_eq!(request_id_at(1, 0), 1 << REQUEST_ROW_BITS);
        assert_eq!(request_row(request_id_at(2, 256 + 7)), 7);
        assert_eq!(request_id_at(2, 256 + 7) >> REQUEST_ROW_BITS, 2);
    }
}

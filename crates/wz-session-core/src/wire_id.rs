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
/// space of their own, and so are those a member makes at each of its addresses ([`at_address`]). A
/// table of one peer's declarations reads them as sender 0, whose key is [`peer_key`] itself.
pub const fn sender_peer_key(sender: u64, id: ExprId) -> u64 {
    names_of(sender) | peer_key(id)
}

/// [`sender_peer_key`] of the id a `DeclareKeyExpr` or `UndeclareKeyExpr` names, narrowed as
/// [`declared_peer_key`] narrows it.
pub const fn declared_sender_peer_key(sender: u64, wire: u64) -> u64 {
    sender_peer_key(sender, declared_expr_id(wire))
}

/// The id a table that holds the entities of more than one sender, the members of a group, holds the
/// entity `id` of `sender` under: `sender` in the high half, the id in the low, narrowed as upstream
/// narrows it, so no id a sender names reaches another's rows. A link's one peer is sender 0, whose
/// entities are held under their own ids.
pub const fn sender_entity_id(sender: u64, id: u64) -> u64 {
    names_of(sender) | (id & u32::MAX as u64)
}

/// The sender an entity held under `id` is of, as [`sender_entity_id`] put it there: the tag of a
/// group's member, at whichever of its addresses it said it.
pub const fn entity_sender(id: u64) -> u64 {
    id >> MEMBER_SHIFT
}

/// The bit of an id a table holds an entity of a group's member under from which it says the member, all
/// of whose ids so lie beside each other, and the one from which it says the address: the number the
/// member gives it is below.
pub(crate) const MEMBER_SHIFT: u32 = ADDRESS_SHIFT + ADDRESS_BITS;
pub(crate) const ADDRESS_SHIFT: u32 = 32;

/// How many bits of such an id say the address, and as many the member; none in a build that joins no
/// group.
const ADDRESS_BITS: u32 = if cfg!(feature = "session-multicast") {
    15
} else {
    0
};
#[cfg(feature = "session-multicast")]
const ADDRESS_MASK: u64 = (1 << ADDRESS_BITS) - 1;

/// The most rows a table of a group's members has: each member's tag, and each of its addresses but the
/// first, is the place of a row counted from one.
#[cfg(feature = "session-multicast")]
pub(crate) const MOST_MEMBERS: usize = ADDRESS_MASK as usize;

/// The bit of a sender from which it says the address its member spoke from ([`at_address`]).
#[cfg(feature = "session-multicast")]
const SPOKE_FROM_SHIFT: u32 = 34;

/// The member tagged `tag` as the sender of what it says from the address of the row `row`: a node that
/// stands at two addresses may number what it declares for each of them apart, as zenoh does for each
/// link it joins a group by. `home`, where the row is the one the tag is of, which names none, so that
/// a node of one address is held under its tag alone.
#[cfg(all(
    feature = "session-multicast",
    feature = "alloc",
    feature = "codec-declare",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close",
    feature = "storage-profile"
))]
pub(crate) const fn at_address(tag: u64, row: usize, home: bool) -> u64 {
    if home {
        tag
    } else {
        // A usize fits 64 bits on every target.
        tag | (((row as u64).saturating_add(1) & ADDRESS_MASK) << SPOKE_FROM_SHIFT)
    }
}

/// What the ids of all `sender` declares begin with: its member's tag, then its address.
const fn names_of(sender: u64) -> u64 {
    #[cfg(feature = "session-multicast")]
    {
        let address = (sender >> SPOKE_FROM_SHIFT) & ADDRESS_MASK;
        ((sender & ADDRESS_MASK) << MEMBER_SHIFT) | (address << ADDRESS_SHIFT)
    }
    #[cfg(not(feature = "session-multicast"))]
    {
        sender << ADDRESS_SHIFT
    }
}

/// The sender of what is held under `id`, its address with it: what [`sender_entity_id`] was given.
#[cfg(all(
    feature = "session-multicast",
    feature = "alloc",
    feature = "codec-declare",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close",
    feature = "storage-profile"
))]
pub(crate) const fn id_sender(id: u64) -> u64 {
    entity_sender(id) | (((id >> ADDRESS_SHIFT) & ADDRESS_MASK) << SPOKE_FROM_SHIFT)
}

/// The ids all the member tagged `tag` declared is held under, at whichever of its addresses.
pub(crate) const fn member_ids(tag: u64) -> core::ops::RangeInclusive<u64> {
    let first = names_of(sender_tag(tag));
    first..=(first | ((1 << MEMBER_SHIFT) - 1))
}

/// The ids every member's entities are held under ([`sender_entity_id`]) end here: a member's tag is
/// its place in the member table, counted from one, and what a table holds under ids of its own lies
/// from here on.
pub(crate) const MEMBER_IDS_END: u64 = 1 << 62;

/// The tag of the group's member an entity or a key held under `id` is of: `None` for one of a link's
/// one peer, whichever of the ids its table holds it under, and in a build that joins no group.
pub(crate) const fn entity_member(id: u64) -> Option<u64> {
    if !cfg!(feature = "session-multicast") {
        return None;
    }
    match entity_sender(id) {
        0 => None,
        _ if id >= MEMBER_IDS_END => None,
        member => Some(member),
    }
}

/// The mark on the tag of a group's member that no number of it which it declared no key by is read in
/// this session's list of keys (`group-key-form`): it said another list, or nothing yet. A bit past
/// the tag's own, so what a table holds its declarations under ([`sender_peer_key`],
/// [`sender_entity_id`]) does not change with it.
#[cfg(feature = "group-key-form")]
pub const HOLDS_NO_LIST: u64 = 1 << 32;

/// The mark beside it that the node was met at another address since it was at the one a word of it
/// came from: nothing on the wire says of that word whether the life the node is in said it, or one
/// before whose word came late.
pub const MET_ELSEWHERE_SINCE: u64 = 1 << 33;

/// The tag of the sender `sender` names, without the marks beside it (`HOLDS_NO_LIST`,
/// [`MET_ELSEWHERE_SINCE`]) and the address it spoke from (`at_address`): what names a node of a group, and what an entity's id gives back
/// ([`entity_sender`]).
#[inline(always)]
pub const fn sender_tag(sender: u64) -> u64 {
    sender & u32::MAX as u64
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

/// The request id of a row named by a word whose low half is the row's index and whose high half
/// is the row's generation, as the ids of one table of gets are read back: the generation is the
/// serial above the index ([`request_id_at`]), and what of the index is past the
/// [`REQUEST_ROW_BITS`] stands above the generation. An id is written in as few bytes as its
/// value takes, so a get of a table of up to 255 rows is named in two bytes until its row's 64th
/// generation, where the word itself takes three from the second. Every word is one id
/// ([`request_word`]), so a row is named by the id of an earlier get of it no sooner than its
/// word is.
pub const fn request_id_of_word(word: u32) -> RequestId {
    swap_index_bytes(word).rotate_right(REQUEST_ROW_BITS)
}

/// The word [`request_id_of_word`] named by `rid`.
pub const fn request_word(rid: RequestId) -> u32 {
    swap_index_bytes(rid.rotate_left(REQUEST_ROW_BITS))
}

/// `word` with the two bytes of its low half, the index's, in the other order: the byte an id
/// holds lowest and the one it holds highest are then beside each other, so a turn of the whole by
/// [`REQUEST_ROW_BITS`] puts both in place.
const fn swap_index_bytes(word: u32) -> u32 {
    (word & !(u16::MAX as u32)) | (word as u16).swap_bytes() as u32
}

/// The row a request id carries ([`request_id_at`]).
pub const fn request_row(rid: RequestId) -> usize {
    (rid & REQUEST_ROW_MASK) as usize
}

/// The request ids a session gives its queries once one of its links agreed on a request id of
/// eight or sixteen bits, which the id a row's word makes ([`request_id_of_word`]) does not keep
/// to: counted by the session, each kept in its query's row. No peer sends an answer to an id past
/// the size it agreed on; zenoh's session goes on counting past it
/// (`zenoh/src/api/session.rs` @ `let qid = state.qid_counter.fetch_add(1, Ordering::SeqCst);`).
///
/// One count for the session: a query is asked of every link under one id, so the narrowest link
/// sizes it, and the size stays after that link is lost, as an answer may still come to a query
/// asked before. An id is given again only after every other one of the size was, and none while an
/// answer to a query it was given to may still come (`crate::session_tables`, `abandoned`). A group
/// is asked under the id the row makes, as a member that never sends its Final would else hold a
/// narrow one for as long as the group is joined.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NarrowRequests {
    /// The highest id a link's agreed size takes; 0 while no link agreed on one under 32 bits.
    mask: u16,
    /// The id given last.
    last: u16,
}

impl NarrowRequests {
    /// The least generation a row whose query is asked under an id of these is taken at: the id
    /// the row's own word makes is then past sixteen bits, so an id of these finds no such row by
    /// its word and is looked for among the rows' columns.
    pub const ROWS_FROM: u16 = 1 << (u16::BITS - REQUEST_ROW_BITS);

    /// Keep to the size `bits` a link agreed on, as an INIT states it.
    pub fn keep_to(&mut self, bits: RequestIdBits) {
        let Ok(mask) = u16::try_from(bits.highest()) else {
            return;
        };
        if self.mask == 0 || mask < self.mask {
            self.mask = mask;
        }
    }

    /// Whether a link agreed on a size under 32 bits.
    pub const fn is_narrow(self) -> bool {
        self.mask != 0
    }

    /// The id after the last one given, of those `taken` does not say are kept back, by a pending
    /// get or by an answer still to come; `None` once each is.
    pub fn next(&mut self, taken: impl Fn(RequestId) -> bool) -> Option<u16> {
        // Counted up to the size, not through its highest id: a closed range's last step is laid out
        // apart, and `taken`, a walk of the session's gets, with it.
        (0..u32::from(self.mask).saturating_add(1)).find_map(|_| {
            self.last = self.last.wrapping_add(1) & self.mask;
            // An id whose row's bits are zero names no row ([`request_word`]), so none is given.
            let names_a_row = self.last & REQUEST_ROW_MASK as u16 != 0;
            (names_a_row && !taken(RequestId::from(self.last))).then_some(self.last)
        })
    }
}

/// The size of a request id two ends of a link agreed on: the smaller of the two each stated in
/// its INIT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestIdBits {
    Eight,
    Sixteen,
    /// 32 bits or 64: every id a session draws is within it.
    Wide,
}

impl RequestIdBits {
    /// The size an INIT's two bits `code` state.
    pub const fn of_code(code: u8) -> Self {
        match code {
            0 => Self::Eight,
            1 => Self::Sixteen,
            _ => Self::Wide,
        }
    }

    /// The highest id of the size a session gives: its ids are of 32 bits at most.
    pub const fn highest(self) -> RequestId {
        match self {
            Self::Eight => u8::MAX as RequestId,
            Self::Sixteen => u16::MAX as RequestId,
            Self::Wide => RequestId::MAX,
        }
    }
}

/// How the ids of a session's requests read on one of its transports, and where a session whose
/// entities are to be apart from another's counts them from.
///
/// Every session draws its ids from its own rows and generations, so the first get of each carries
/// the same one. On a link that names no other's get, as its one peer answers this session alone.
/// On a group every member hears every answer, and neither a Response nor a ResponseFinal says
/// whose request it answers: the session answered by an id another member's get carries too would
/// take that member's replies and Finals for its own get's. zenoh-pico counts each session's ids
/// from one and is so confused (`vendor/zenoh-pico/src/session/utils.c` @ `zn->_query_id = 1;`).
///
/// The entities a session declares, and the Interests it asks by, are named by the ids of one count,
/// and a declaration names no more of the member that made it: such a session counts from a place of
/// its own ([`Self::entities_from`]), so its links and its groups are told one id. So does one under a
/// zid that a session of its node before it may have had: an entity is named by the zid and the id
/// alone, of which the id then says the life of the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestNames(RequestId);

impl RequestNames {
    /// The names of a link: each id as the session drew it, in the few bytes it takes.
    pub const LINK: Self = Self(0);

    /// The names the session of `zid` gives its requests on a group: each id turned by a word of
    /// the zid, a session's own among the group's members. Two members' ids meet only where their
    /// words differ by what their ids do, and zids that differ in one byte alone, whichever it is,
    /// differ by more than any count of either reaches.
    // Out of line: the get's issue and the read of each answer on a group ask it, and a link neither.
    #[inline(never)]
    pub fn on_group(zid: &[u8]) -> Self {
        // The zid's bytes as the digits of a polynomial in the prime of FNV: each is added, so two
        // words of zids that differ in one byte differ by that byte's difference times a power of
        // the prime.
        Self(zid.iter().fold(0x811c_9dc5, |word: RequestId, byte| {
            word.wrapping_add(RequestId::from(*byte))
                .wrapping_mul(0x0100_0193)
        }))
    }

    /// The first id the session of `zid` numbers its entities and its Interests by, where its opening
    /// drew `drawn` and its ids are to be apart from another's: from those of its node's session before
    /// it, which had the zid, and, where it joins a group, from the other members'. A node that opens
    /// again under its zid numbers other entities, and a zenoh-pico member holds those of the session
    /// before by their ids, past its lease (`vendor/zenoh-pico/src/session/liveliness.c` @
    /// `const _z_keyexpr_t *pkeyexpr = _z_keyexpr_intmap_get(&zn->_remote_tokens, id);`). Nodes that
    /// drew alike count as far apart as their zids put them. None past [`Self::LAST_START`].
    pub fn entities_from(zid: &[u8], drawn: u32) -> EntityId {
        Self::on_group(zid).0.wrapping_add(drawn) >> Self::START_SHIFT
    }

    const START_SHIFT: u32 = 5;

    /// The last id [`Self::entities_from`] starts a session at: in the lowest part of the ids, so many
    /// follow it below the last a peer's token's row keeps whole (`RowSaid::token`).
    pub const LAST_START: EntityId = EntityId::MAX >> Self::START_SHIFT;

    /// The id the transport carries for the session's own `id`, and the session's own for one the
    /// transport carried: the turn is its own inverse.
    pub const fn turned(self, id: RequestId) -> RequestId {
        id ^ self.0
    }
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
/// counter of any atomic type can take it as a `try_update`, and a counter
/// under a lock can apply it directly; [`u32_id_taken`] reads the result.
pub const fn next_u32_id(held: u64) -> Option<u64> {
    if held <= u32::MAX as u64 {
        // `held` is at most `u32::MAX` here, so the next id fits.
        Some(held.saturating_add(1))
    } else {
        None
    }
}

/// The id a `try_update` of a `u32` id space's counter by [`next_u32_id`]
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

    /// An id says the member and the address it spoke from, and nothing else its sender is marked with;
    /// all a member's lie beside each other, before the next member's and below those a table numbers
    /// itself, and one it says at the address its tag is of lies as one of a member of no other does.
    /// Turned red by a tag with the address in it (`entity_sender`), or a member whose ids end with the
    /// first address (`member_ids`).
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "session-multicast",
        feature = "storage-profile"
    ))]
    #[test]
    fn an_id_says_its_member_and_the_address_it_spoke_from() {
        let last = MOST_MEMBERS as u64;
        for tag in [1, 2, last] {
            let ids = member_ids(tag);
            assert_eq!(at_address(tag, 6, true), tag);
            assert_eq!(*ids.start(), sender_entity_id(tag, 0));
            let mut said = std::vec::Vec::new();
            for row in [0, 1, MOST_MEMBERS - 1] {
                let sender = at_address(tag, row, false);
                assert_eq!(sender_tag(sender), tag);
                let id = sender_entity_id(sender | MET_ELSEWHERE_SINCE, u64::MAX);
                assert_eq!(id, sender_entity_id(sender, u64::from(u32::MAX)));
                assert_eq!((entity_sender(id), id_sender(id)), (tag, sender));
                assert!(ids.contains(&id) && id < MEMBER_IDS_END);
                said.push(id);
            }
            said.dedup();
            assert_eq!(said.len(), 3, "each address has names of its own");
            assert_eq!(said.last(), Some(ids.end()));
            let next = if tag == last {
                MEMBER_IDS_END
            } else {
                *member_ids(tag + 1).start()
            };
            assert_eq!(next, ids.end() + 1);
        }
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

    /// Every generation of a row is an id of its own, read back to the row and the generation, so
    /// a row is named by an earlier get's id only once its whole generation wraps. Turned red by
    /// a bit of the generation or of the index dropped, or read back into the other.
    #[test]
    fn a_row_repeats_a_request_id_only_after_every_generation() {
        for index in [1, 0x7F, 0xFF, 0x100, 0x1FF, 0xFFFF] {
            for generation in 0..=u32::from(u16::MAX) {
                let word = (generation << 16) | index;
                assert_eq!(request_word(request_id_of_word(word)), word, "{word:#010x}");
            }
        }
    }

    /// An id turned for a group is read back to itself, and a link's is carried as it was drawn.
    /// Turned red by a turn that is not its own inverse, or a link's ids turned.
    #[test]
    fn a_turned_request_id_is_read_back() {
        let names = RequestNames::on_group(&[7; 16]);
        for id in [0, 1, 0x101, RequestId::MAX] {
            assert_eq!(names.turned(names.turned(id)), id);
            assert_ne!(names.turned(id), id);
            assert_eq!(RequestNames::LINK.turned(id), id);
        }
    }

    /// No id of a row of the low 255 that one member of a group carries is carried by another, at
    /// any generation of either, for every two zids of one byte, as a program that names its nodes
    /// by number gives them. Turned red by ids turned by the zid's own bytes, or not turned.
    #[test]
    fn members_named_by_number_carry_no_id_in_common() {
        let mut words = [0; 1 << u8::BITS];
        for (zid, word) in (0..=u8::MAX).zip(&mut words) {
            *word = RequestNames::on_group(&[zid]).turned(0);
        }
        for (at, one) in words.iter().enumerate() {
            for other in &words[at + 1..] {
                // The ids of those rows leave the highest byte clear, as the control reads.
                assert_ne!((one ^ other) >> 24, 0, "{one:#010x} {other:#010x}");
            }
        }
        assert_eq!(request_id_of_word((0xFFFF << 16) | 0xFF) >> 24, 0);
    }

    /// Sessions whose zids differ in one byte, as a program that numbers its nodes gives them, count
    /// their entities from places further apart than a session declares: whichever byte it is, of a
    /// zid of any length, and whatever the others are and each drew, where they drew alike. Turned
    /// red by a word the bytes are xored into, which leaves two bytes ahead of the last a few ids
    /// apart, or by a start past the last (`RequestNames::LAST_START`).
    #[test]
    fn sessions_named_by_number_count_their_entities_far_apart() {
        let drew = [0, 0x9E37_79B9, u32::MAX];
        let others = [0x00, 0x01, 0x5A, 0xA7, 0xFF];
        for (drawn, others) in drew
            .into_iter()
            .flat_map(|drawn| others.map(|of| (drawn, of)))
        {
            for len in 1..=16 {
                for at in 0..len {
                    let mut starts: alloc::vec::Vec<EntityId> = (0..=u8::MAX)
                        .map(|named| {
                            let mut zid = [others; 16];
                            zid[at] = named;
                            RequestNames::entities_from(&zid[..len], drawn)
                        })
                        .collect();
                    starts.sort_unstable();
                    let narrowest = starts.windows(2).map(|two| two[1] - two[0]).min();
                    assert!(
                        narrowest.is_some_and(|gap| gap > 65_536),
                        "byte {at} of {len}, the others {others:#04x}: {narrowest:?}"
                    );
                    assert!(starts[255] <= RequestNames::LAST_START);
                }
            }
        }
    }

    /// A node that opens again under its zid counts from as far from where it did as its draws are
    /// apart. Turned red by a start that leaves the draw out.
    #[test]
    fn a_session_opened_again_counts_its_entities_from_another_place() {
        let [before, again] =
            [7, 7 + (1 << 21)].map(|drawn| RequestNames::entities_from(&[1; 4], drawn));
        assert_eq!(before.abs_diff(again), 1 << 16);
    }

    /// A row of the low 255 is named in one byte at its first generation and in two until its
    /// 64th. Turned red by the generation held above the whole index.
    #[test]
    fn a_low_rows_request_id_is_short() {
        assert_eq!(request_id_of_word(1), 1);
        assert_eq!(request_id_of_word((1 << 16) | 1), 0x101);
        assert!(request_id_of_word((63 << 16) | 0xFF) < 1 << 14, "two bytes");
    }
}

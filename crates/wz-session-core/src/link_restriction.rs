// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which links an entity may use: the part of the `entity-link-restriction` policy that every
//! engine shares.
//!
//! # The decision
//!
//! [`crate::locality::Locality`] answers one question about an entity, whether it takes part in
//! traffic of this session, of other nodes, or of both. A node with several links, one to each
//! of several peers or a dialled one beside its listeners, has a second question that
//! locality cannot state: of the links, which ones. An entity may be declared to a node only on
//! the link that reaches the node's own region, a publisher may be wanted on one link and not
//! on the others, a queryable may serve the links of one port only.
//! [`crate::link_restriction::LinkRestriction`] is that answer, and it is a value of the
//! declaration, like locality, so the engines that hold several links apply it where they
//! already apply locality and nowhere else.
//!
//! # What names a link
//!
//! A link is named by a [`crate::link_restriction::LinkSlot`]: a small number the engine
//! derives from how the link came to be. Each endpoint the session dials (its connect row), each
//! listener and each group is one slot, so the faces a listener accepts share its slot, and a
//! restriction naming the slot names all of them and the ones that arrive later. The three
//! ranges follow one another, each as wide as the build's limit on its rows
//! ([`DIAL_SLOTS`], [`LISTENER_SLOTS`], [`GROUP_SLOTS`]), so a slot's number says what kind of
//! link it is; the restriction only holds the set.
//!
//! # The default is no restriction
//!
//! [`crate::link_restriction::LinkRestriction::Any`] is what an entity that states nothing has,
//! and it allows every link, including a link that has no slot: that is upstream's behaviour
//! and the only one a build without the policy has. A restricted entity
//! ([`crate::link_restriction::LinkRestriction::only`]) allows exactly the
//! slots it names; a link that has no slot (the engine could not number it) is not allowed,
//! because an unnamed link cannot have been named. The set is never empty: an entity that may
//! use no link is not a restriction, it is an entity that cannot be reached, and it is refused
//! where it is built.

/// How many slots a restriction can name. A restriction is one machine word, so it costs the
/// entity eight bytes and no allocation, and a build never needs the slot count as a limit.
pub const LINK_SLOTS: u8 = 64;

/// The number of a link, below [`LINK_SLOTS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LinkSlot(u8);

impl LinkSlot {
    /// The slot `n`, or `None` when `n` is past [`LINK_SLOTS`].
    pub const fn new(n: u8) -> Option<Self> {
        if n < LINK_SLOTS {
            Some(Self(n))
        } else {
            None
        }
    }

    /// The number of the slot.
    pub const fn get(self) -> u8 {
        self.0
    }

    /// The slot of connect row `row`: the endpoint in that place of the session's connect list,
    /// in the order the config writes them, whichever of them the link reached. `None` past
    /// [`DIAL_SLOTS`].
    pub const fn dial(row: usize) -> Option<Self> {
        Self::in_range(DIAL_SLOTS, row)
    }

    /// The slot of listener row `row`: its place among the unicast entries of the session's
    /// listen list, in the order the config writes them. `None` past [`LISTENER_SLOTS`].
    pub const fn listener(row: usize) -> Option<Self> {
        Self::in_range(LISTENER_SLOTS, row)
    }

    /// The slot of the session's group `index`, in the order the session joins its groups.
    /// `None` past [`GROUP_SLOTS`].
    pub const fn group(index: usize) -> Option<Self> {
        Self::in_range(GROUP_SLOTS, index)
    }

    /// The kind of link the slot numbers, read off its range.
    pub const fn kind(self) -> SlotKind {
        if self.0 < DIAL_SLOTS.end {
            SlotKind::Dial(self.0)
        } else if self.0 < LISTENER_SLOTS.end {
            SlotKind::Listener(self.0.wrapping_sub(LISTENER_SLOTS.start))
        } else if self.0 < GROUP_SLOTS.end {
            SlotKind::Group(self.0.wrapping_sub(GROUP_SLOTS.start))
        } else {
            SlotKind::Unnumbered
        }
    }

    /// The slot `at` places into `range`, `None` past its end.
    const fn in_range(range: core::ops::Range<u8>, at: usize) -> Option<Self> {
        let width = range.end.saturating_sub(range.start) as usize;
        if at < width {
            // `at` is below the width of a range of `u8`, so it fits a `u8` and the sum stays
            // below the range's end.
            Some(Self(range.start.wrapping_add(at as u8)))
        } else {
            None
        }
    }
}

/// The slots of the endpoints the session dials: connect row `r` is slot `r`
/// ([`LinkSlot::dial`]), one for each of the build's `MAX_STATIC_CONNECT` rows.
pub const DIAL_SLOTS: core::ops::Range<u8> = 0..LISTENER_BASE;

/// The slots of the listeners: listener row `r` is slot `MAX_STATIC_CONNECT + r`
/// ([`LinkSlot::listener`]), one for each of the build's `MAX_ADMIN_LOCATORS` listen rows.
pub const LISTENER_SLOTS: core::ops::Range<u8> = LISTENER_BASE..GROUP_BASE;

/// The slots of the multicast groups: group `k` is slot `MAX_STATIC_CONNECT +
/// MAX_ADMIN_LOCATORS + k` ([`LinkSlot::group`]), one for each of the build's
/// `MAX_SESSION_GROUPS`. The slots past them name none of the session's own links; a table of
/// peers may give them to nodes.
pub const GROUP_SLOTS: core::ops::Range<u8> = GROUP_BASE..GROUP_END;

const LISTENER_BASE: u8 = slot_bound(crate::caps::MAX_STATIC_CONNECT);
const GROUP_BASE: u8 =
    slot_bound(crate::caps::MAX_STATIC_CONNECT.saturating_add(crate::caps::MAX_ADMIN_LOCATORS));
const GROUP_END: u8 = slot_bound(
    crate::caps::MAX_STATIC_CONNECT
        .saturating_add(crate::caps::MAX_ADMIN_LOCATORS)
        .saturating_add(crate::caps::MAX_SESSION_GROUPS),
);

/// `end` as the end of a range of slots. A build whose rows of the three kinds need more slots
/// than a set holds does not compile: a row past the slots would name no link, unseen.
const fn slot_bound(end: usize) -> u8 {
    assert!(
        end <= LINK_SLOTS as usize,
        "MAX_STATIC_CONNECT + MAX_ADMIN_LOCATORS + MAX_SESSION_GROUPS is past the 64 link slots"
    );
    end as u8
}

/// What kind of link a slot numbers ([`LinkSlot::kind`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotKind {
    /// The endpoint of this connect row.
    Dial(u8),
    /// The listener of this row.
    Listener(u8),
    /// The group of this index.
    Group(u8),
    /// No link of the session's own: a slot past [`GROUP_SLOTS`].
    Unnumbered,
}

/// Why a restriction could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkRestrictionError {
    /// The set names no link: an entity that may use none is unreachable, not restricted.
    Empty,
    /// A slot is past [`LINK_SLOTS`].
    SlotOutOfRange(u8),
    /// The build's `entity-link-restriction` policy is off, so no entity may state a set.
    PolicyOff,
}

impl core::fmt::Display for LinkRestrictionError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Empty => f.write_str("a link restriction must name at least one link"),
            Self::SlotOutOfRange(n) => {
                write!(
                    f,
                    "link slot {n} is past the {LINK_SLOTS} a restriction can name"
                )
            }
            Self::PolicyOff => f.write_str(
                "this build does not let an entity be limited to some links \
                 (policy entity-link-restriction is off)",
            ),
        }
    }
}

impl core::error::Error for LinkRestrictionError {}

/// The links an entity may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LinkRestriction {
    /// Every link, including one that has no slot. The default, and upstream's behaviour.
    #[default]
    Any,
    /// Exactly the links of these slots: a non-empty set, one bit per slot.
    Only(u64),
}

impl LinkRestriction {
    /// A restriction to the links of `slots`. Refused when `slots` is empty or names a slot
    /// past [`LINK_SLOTS`]; a slot named twice is named once.
    pub fn only(slots: impl IntoIterator<Item = u8>) -> Result<Self, LinkRestrictionError> {
        let mut mask = 0u64;
        for n in slots {
            let slot = LinkSlot::new(n).ok_or(LinkRestrictionError::SlotOutOfRange(n))?;
            mask |= 1u64 << slot.get();
        }
        if mask == 0 {
            return Err(LinkRestrictionError::Empty);
        }
        Ok(Self::Only(mask))
    }

    /// A restriction to the links of the slots `mask` holds, one bit per slot, as [`Self::only`]
    /// gathers them: refused when it holds none. Each bit of the word is a slot below
    /// [`LINK_SLOTS`], so none is past them.
    pub const fn of_mask(mask: u64) -> Result<Self, LinkRestrictionError> {
        if mask == 0 {
            Err(LinkRestrictionError::Empty)
        } else {
            Ok(Self::Only(mask))
        }
    }

    /// Whether the entity may use the link of `slot`. A link with no slot is allowed only by
    /// [`LinkRestriction::Any`].
    pub const fn allows(self, slot: Option<LinkSlot>) -> bool {
        match self {
            Self::Any => true,
            Self::Only(mask) => match slot {
                Some(slot) => mask & (1u64 << slot.get()) != 0,
                None => false,
            },
        }
    }

    /// Whether the entity is restricted at all.
    pub const fn is_restricted(self) -> bool {
        matches!(self, Self::Only(_))
    }

    /// Whether every link `other` allows, this allows too: what a declaration told to this set
    /// must answer for an entity of `other` that names its key by it, so no peer the entity is
    /// told to meets an id it was never told.
    pub const fn covers(self, other: Self) -> bool {
        match (self, other) {
            (Self::Any, _) => true,
            (Self::Only(_), Self::Any) => false,
            (Self::Only(mine), Self::Only(theirs)) => theirs & !mine == 0,
        }
    }

    /// This restriction, admitted by a policy that is `enabled` or refused: a restricted entity
    /// is [`LinkRestrictionError::PolicyOff`] when the policy is off, and no restriction is
    /// always admitted. The refusal is the whole of what the policy does, so a build without it
    /// has upstream's entities only and a call that states a set says so instead of being
    /// ignored.
    pub const fn admit(self, enabled: bool) -> Result<Self, LinkRestrictionError> {
        if self.is_restricted() && !enabled {
            Err(LinkRestrictionError::PolicyOff)
        } else {
            Ok(self)
        }
    }

    /// [`Self::admit`] by the `entity-link-restriction` policy of `policy`, the snapshot of the
    /// session the entity is declared on: the call an entry point that holds that snapshot makes.
    pub const fn admit_by(
        self,
        policy: &crate::policy::SessionPolicy,
    ) -> Result<Self, LinkRestrictionError> {
        self.admit(policy.entity_link_restriction())
    }
}

/// The link a message came in on, as a row of a table several faces share
/// judges it: the slot of the face that dispatches the message, and the slot a table of peers
/// gives the node at its far end ([`RowLinks::admits`], `FaceLink::with_peer`). Kept with
/// `link-sets`, which an engine whose faces share one table and which honours a set builds (the
/// cooperative engine's); without it no row keeps a set, and this holds no byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FaceLink {
    /// `0` for a link with no slot, else the slot's number and one. A byte whose zero is the
    /// unnamed link, so tables that are empty at zero bytes hold an unnamed face; an
    /// `Option<LinkSlot>` would leave the zero bytes' meaning to the compiler's layout.
    #[cfg(feature = "link-sets")]
    code: u8,
    /// `0` for a face whose peer no table names, else the slot the table gives it and one, coded
    /// as `code` is: the face's second name, which a set may name in place of its first.
    #[cfg(feature = "link-sets")]
    peer: u8,
}

impl FaceLink {
    /// A link with no slot: a face the engine did not number, or a message from no face. Only an
    /// unrestricted row admits it.
    pub const UNNAMED: Self = Self {
        #[cfg(feature = "link-sets")]
        code: 0,
        #[cfg(feature = "link-sets")]
        peer: 0,
    };

    /// The link of `slot`, `None` for a face the engine could not number.
    #[cfg(feature = "link-sets")]
    pub const fn of(slot: Option<LinkSlot>) -> Self {
        match slot {
            // A slot is below `LINK_SLOTS` (64), so its number and one fits the byte.
            Some(slot) => Self {
                code: slot.get().wrapping_add(1),
                peer: 0,
            },
            None => Self::UNNAMED,
        }
    }

    /// This link named besides by `slot`, the slot a table of peers gives the node at its far end
    /// ([`peer_slot_of`]); `None` takes the second name away, as the face's link goes.
    #[cfg(feature = "link-sets")]
    pub const fn with_peer(self, slot: Option<LinkSlot>) -> Self {
        Self {
            code: self.code,
            peer: match slot {
                Some(slot) => slot.get().wrapping_add(1),
                None => 0,
            },
        }
    }

    /// This link whose handshake named a node no table of peers names: the face's second name is
    /// none, as [`Self::with_peer`] of `None` leaves it, and the face is told apart from one whose
    /// node is not named at all, which a row's [`LinkRule::REGISTERED_ONLY`] and a partial set of
    /// peers read apart.
    #[cfg(feature = "entity-link-rules")]
    pub const fn with_unregistered_peer(self) -> Self {
        Self {
            code: self.code,
            peer: UNREGISTERED_PEER,
        }
    }

    /// Whether the link's handshake named a node that no table of peers names
    /// ([`Self::with_unregistered_peer`]).
    #[cfg(feature = "entity-link-rules")]
    pub const fn names_unregistered_peer(self) -> bool {
        self.peer == UNREGISTERED_PEER
    }

    /// The slot a table of peers gives the node at the far end of the link, `None` for a link
    /// whose peer no table names.
    #[cfg(feature = "link-sets")]
    pub const fn peer_slot(self) -> Option<LinkSlot> {
        match self.peer.checked_sub(1) {
            Some(n) => LinkSlot::new(n),
            None => None,
        }
    }

    /// The bit of the link's slot in a set of slots, `0` for an unnamed one: [`Self::slot`] read
    /// without a branch, for a walk that asks it of every link.
    #[cfg(feature = "link-sets")]
    #[inline]
    pub const fn slot_bit(self) -> u64 {
        bit_of_code(self.code)
    }

    /// The slot of the link, `None` for an unnamed one.
    #[cfg(feature = "link-sets")]
    pub const fn slot(self) -> Option<LinkSlot> {
        match self.code.checked_sub(1) {
            Some(n) => LinkSlot::new(n),
            None => None,
        }
    }
}

/// The bit of the slot a byte of [`FaceLink`] codes, a slot's number and one: none for a byte that
/// codes no slot.
#[cfg(feature = "link-sets")]
#[inline]
const fn bit_of_code(code: u8) -> u64 {
    let slot = code.wrapping_sub(1);
    ((slot < LINK_SLOTS) as u64) << (slot % LINK_SLOTS)
}

/// The links that hold a token on one key beside the token a piece of news tells of: what a row
/// that hears the key alive through another of its links judges the news by. A row told of keys
/// is told neither a `Put` that is no key's first nor a `Delete` that is not its last; every row
/// is told no `Delete` of a lost node's token on a key another node it hears still says.
///
/// Every holder's slots are kept in one set, which answers exactly for the rows that ask: a
/// liveliness subscriber's row reads a link by either of its names, as the tables admit none that
/// reads its set by a rule (`SessionTables::declare`).
/// The set is of the one moment the news was made at, and is asked of the rows pinned under later
/// holds too: read again there, a second holder come or gone between would have both its news and
/// this one told to a row, or neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyHolders {
    /// Whether anything holds the key.
    any: bool,
    /// Whether a holder is behind no link, so every row hears it.
    #[cfg(feature = "link-sets")]
    own: bool,
    /// The slots of the links that hold the key, and those their peers are given.
    #[cfg(feature = "link-sets")]
    slots: u64,
}

impl KeyHolders {
    /// Whether anything holds the key: whether it reaches a row of no set.
    pub const fn any(self) -> bool {
        self.any
    }

    /// The link of `face` holds the key.
    pub fn hold(&mut self, face: FaceLink) {
        self.any = true;
        #[cfg(feature = "link-sets")]
        for slot in [face.slot(), face.peer_slot()].into_iter().flatten() {
            self.slots |= 1u64 << slot.get();
        }
        #[cfg(not(feature = "link-sets"))]
        let _ = face;
    }

    /// The session holds the key itself.
    pub fn hold_own(&mut self) {
        self.any = true;
        #[cfg(feature = "link-sets")]
        {
            self.own = true;
        }
    }

    /// Whether a row of `links` hears the key alive through one of the holders.
    pub fn reach(self, links: RowLinks) -> bool {
        #[cfg(feature = "link-sets")]
        if let LinkRestriction::Only(mask) = links.restriction() {
            return self.own || self.slots & mask != 0;
        }
        let _ = links;
        self.any
    }
}

/// The links a row of the application's tables may be reached through and told to: its entity's
/// [`LinkRestriction`], kept in the row where several faces share the table (`link-sets`), so the
/// selection of a delivery and of an answer to a peer reads it beside the row's locality. Without
/// that feature the row holds no byte and admits every face. The set is kept as its mask and a
/// byte of how the row reads it, so a rule (`entity-link-rules`) costs a row no byte: a row is
/// as large with it as without.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RowLinks {
    /// The slots of the set, one bit each; `0` for every link.
    #[cfg(feature = "link-sets")]
    mask: u64,
    /// [`RESTRICTED`] for a set, the bits of its [`LinkRule`], and what [`Self::ruled`] read
    /// of the set once: [`HAS_PATH`] and [`PEERS_OPEN`].
    #[cfg(feature = "link-sets")]
    how: u8,
}

/// A row's set names slots, and every link is not its reading.
#[cfg(feature = "link-sets")]
const RESTRICTED: u8 = 1 << 7;

/// Under [`LinkRule::PATH_AND_PEERS`], the set names a slot the session numbers its own links
/// by, so the link a face came through is a condition.
#[cfg(feature = "entity-link-rules")]
const HAS_PATH: u8 = 1 << 3;

/// Under [`LinkRule::PATH_AND_PEERS`], the set names no peer a table gives, or every one: no
/// condition on the peer.
#[cfg(feature = "entity-link-rules")]
const PEERS_OPEN: u8 = 1 << 4;

impl RowLinks {
    /// Every link: the row of an entity that states no set.
    pub const ANY: Self = Self {
        #[cfg(feature = "link-sets")]
        mask: 0,
        #[cfg(feature = "link-sets")]
        how: 0,
    };

    /// The row of an entity restricted to `links`, read by either name of a face.
    #[cfg(feature = "link-sets")]
    pub const fn of(links: LinkRestriction) -> Self {
        match links {
            LinkRestriction::Any => Self::ANY,
            LinkRestriction::Only(mask) => Self {
                mask,
                how: RESTRICTED,
            },
        }
    }

    /// The row of an entity restricted to `links` read by `rule`, on a session whose table of
    /// peers gives the slots `table` holds. What [`LinkRule::PATH_AND_PEERS`] reads of the set is
    /// read once, here: whether it names a slot of the session's own links, and whether it names
    /// no peer of the table or every one, either of which is no condition on the peer. The two
    /// kinds of slot are apart (`judge_peer_slots`), so the set's mask answers both conditions.
    #[cfg(feature = "entity-link-rules")]
    pub const fn ruled(links: LinkRestriction, rule: LinkRule, table: u64) -> Self {
        let row = Self::of(links);
        let mut how = row.how | (rule.bits() & LinkRule::OF_ROW);
        if rule.path_and_peers() {
            if row.how & RESTRICTED == 0 {
                how |= PEERS_OPEN;
            } else {
                if row.mask & !table != 0 {
                    how |= HAS_PATH;
                }
                let peers = row.mask & table;
                if peers == 0 || peers == table {
                    how |= PEERS_OPEN;
                }
            }
        }
        Self {
            mask: row.mask,
            how,
        }
    }

    /// The rule the row reads its set by.
    #[cfg(feature = "entity-link-rules")]
    pub const fn rule(self) -> LinkRule {
        LinkRule(self.how & LinkRule::OF_ROW)
    }

    /// The restriction the row keeps.
    #[cfg(feature = "link-sets")]
    pub const fn restriction(self) -> LinkRestriction {
        if self.how & RESTRICTED == 0 {
            LinkRestriction::Any
        } else {
            LinkRestriction::Only(self.mask)
        }
    }

    /// What a row keeps of `links`: the set where the build keeps sets, every link otherwise,
    /// which is all a caller of a build without `link-sets` ever states.
    pub const fn keeping(links: LinkRestriction) -> Self {
        #[cfg(feature = "link-sets")]
        {
            Self::of(links)
        }
        #[cfg(not(feature = "link-sets"))]
        {
            let _ = links;
            Self::ANY
        }
    }

    /// Whether every face `other` admits, this row admits too ([`LinkRestriction::covers`]).
    pub const fn covers(self, other: Self) -> bool {
        #[cfg(feature = "link-sets")]
        {
            self.restriction().covers(other.restriction())
        }
        #[cfg(not(feature = "link-sets"))]
        {
            let _ = (self, other);
            true
        }
    }

    /// Whether the set names a slot of `bits` ([`FaceLink::slot_bit`]): every link for a row of no
    /// set, and no link that has no slot, whose bits are none, for a set.
    #[cfg(feature = "link-sets")]
    const fn names(self, bits: u64) -> bool {
        self.how & RESTRICTED == 0 || self.mask & bits != 0
    }

    /// Whether the row may be reached through, and told to, the face of `face`: by the slot of
    /// its making or by the slot its peer is given (`FaceLink::with_peer`), so a set naming a
    /// port reaches every peer it took and one naming a peer's slot reaches that peer alone.
    #[inline]
    pub const fn admits(self, face: FaceLink) -> bool {
        #[cfg(feature = "entity-link-rules")]
        if self.rule().path_and_peers() {
            return self.admits_both(face);
        }
        #[cfg(feature = "link-sets")]
        {
            self.names(face.slot_bit() | bit_of_code(face.peer))
        }
        #[cfg(not(feature = "link-sets"))]
        {
            let _ = (self, face);
            true
        }
    }

    /// Whether a sample that came in on the face of `face` is heard by the row: every face for a
    /// row whose rule hears every link (`LinkRule::HEAR_ALL`), whose declaration alone is
    /// limited to its set, else the faces it [`Self::admits`]. Read by the receive of a sample
    /// alone; what the row is told to and answers through stays [`Self::admits`].
    #[inline]
    pub const fn hears(self, face: FaceLink) -> bool {
        #[cfg(feature = "entity-link-rules")]
        if self.rule().hears_all() {
            return true;
        }
        self.admits(face)
    }

    /// [`Self::admits`] under [`LinkRule::PATH_AND_PEERS`]: the link the face came through, by
    /// the slot of its making, and its peer, each a condition of its own that must hold. A peer
    /// a table names is admitted where the set names no peer or names it; one no table names
    /// wherever the row does not ask registered peers alone; a face whose node is not named at
    /// all only where the set names no condition on the peer and the row does not ask
    /// registered peers alone.
    #[cfg(feature = "entity-link-rules")]
    const fn admits_both(self, face: FaceLink) -> bool {
        let path = self.how & HAS_PATH == 0 || self.names(face.slot_bit());
        let open = self.how & PEERS_OPEN != 0;
        let registered_only = self.rule().registered_only();
        let peer = match face.peer_slot() {
            Some(_) => open || self.names(bit_of_code(face.peer)),
            None if face.names_unregistered_peer() => !registered_only,
            None => open && !registered_only,
        };
        path && peer
    }
}

/// What an entity states of its links: its set, and how a face is read against the set (a
/// `LinkRule`, `entity-link-rules`). With no rule the set reads as it does in every build, by
/// either name of a face. What a declaration hands an engine, which makes the entity's row of it
/// once (`RowLinks::ruled`). A build whose rows keep no set (`link-sets` off) carries none to
/// them either: the statement is of no size, every link, and a set is refused where it is stated
/// ([`Self::stated`]), so no engine of such a build tests what a door handed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EntityLinks {
    #[cfg(feature = "link-sets")]
    set: LinkRestriction,
    #[cfg(feature = "entity-link-rules")]
    rule: LinkRule,
}

// A statement in a build that keeps no set is a constant at every door and every engine.
#[cfg(not(feature = "link-sets"))]
const _: () = assert!(core::mem::size_of::<EntityLinks>() == 0);

impl EntityLinks {
    /// Every link, read with no rule: an entity that states nothing.
    pub const ANY: Self = Self {
        #[cfg(feature = "link-sets")]
        set: LinkRestriction::Any,
        #[cfg(feature = "entity-link-rules")]
        rule: LinkRule::EITHER,
    };

    /// The set `set`, read with no rule.
    #[cfg(feature = "link-sets")]
    pub const fn of(set: LinkRestriction) -> Self {
        Self {
            set,
            #[cfg(feature = "entity-link-rules")]
            rule: LinkRule::EITHER,
        }
    }

    /// The statement `set` makes, read with no rule, as this build carries it: the set itself
    /// where the rows keep sets (`link-sets`); where they keep none, every link for no set and
    /// `None` for a set, which no engine of such a build can honour and the caller refuses by
    /// name.
    pub const fn stated(set: LinkRestriction) -> Option<Self> {
        #[cfg(feature = "link-sets")]
        {
            Some(Self::of(set))
        }
        #[cfg(not(feature = "link-sets"))]
        {
            if set.is_restricted() {
                None
            } else {
                Some(Self::ANY)
            }
        }
    }

    /// The set `set`, read by `rule`.
    #[cfg(feature = "entity-link-rules")]
    pub const fn ruled(set: LinkRestriction, rule: LinkRule) -> Self {
        Self { set, rule }
    }

    /// The set stated: every link in a build that keeps no set.
    pub const fn set(self) -> LinkRestriction {
        #[cfg(feature = "link-sets")]
        {
            self.set
        }
        #[cfg(not(feature = "link-sets"))]
        {
            LinkRestriction::Any
        }
    }

    /// This statement read on `set` in place of its own, its rule kept: the set a table gives an
    /// entity that stated none, read as the entity stated. An entity that stated every link
    /// (`LinkRule::EVERY_LINK`) takes no set.
    #[cfg(feature = "link-sets")]
    pub const fn with_set(self, set: LinkRestriction) -> Self {
        #[cfg(feature = "entity-link-rules")]
        if self.rule.every_link() {
            return self;
        }
        Self {
            set,
            #[cfg(feature = "entity-link-rules")]
            rule: self.rule,
        }
    }

    /// The rule the set is read by.
    #[cfg(feature = "entity-link-rules")]
    pub const fn rule(self) -> LinkRule {
        self.rule
    }

    /// Whether a rule is stated: never in a build without `entity-link-rules`. An engine that
    /// reads no rule refuses a statement of one by name, as it refuses a set it cannot honour.
    pub const fn states_rule(self) -> bool {
        #[cfg(feature = "entity-link-rules")]
        {
            self.rule.bits() != 0
        }
        #[cfg(not(feature = "entity-link-rules"))]
        {
            false
        }
    }

    /// Whether the statement limits the entity: a set, or a rule that keeps the registered peers
    /// alone, which narrows every link. A rule over every link that narrows nothing is no limit.
    pub const fn is_restricted(self) -> bool {
        #[cfg(feature = "entity-link-rules")]
        if self.rule.registered_only() {
            return true;
        }
        self.set().is_restricted()
    }
}

#[cfg(feature = "link-sets")]
impl From<LinkRestriction> for EntityLinks {
    fn from(set: LinkRestriction) -> Self {
        Self::of(set)
    }
}

/// The second name of a face whose handshake named a node no table of peers names
/// ([`FaceLink::with_unregistered_peer`]): past every slot's code, as no slot reaches it.
#[cfg(feature = "entity-link-rules")]
const UNREGISTERED_PEER: u8 = u8::MAX;

/// How a row reads its set ([`RowLinks::ruled`]): a byte of bits, every bit clear for the
/// reading without a rule, either name of a face admitting it.
#[cfg(feature = "entity-link-rules")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct LinkRule(u8);

/// Why a rule's bits are refused.
#[cfg(feature = "entity-link-rules")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkRuleError {
    /// A bit no rule names.
    Unknown(u8),
    /// [`LinkRule::REGISTERED_ONLY`] without [`LinkRule::PATH_AND_PEERS`], whose peer condition
    /// it narrows.
    RegisteredOnlyAlone,
    /// [`LinkRule::HEAR_ALL`] for an entity that hears no sample.
    HearAllNotSubscriber,
    /// [`LinkRule::EVERY_LINK`] with another rule, which would read a set where there is none.
    EveryLinkNotAlone,
}

#[cfg(feature = "entity-link-rules")]
impl LinkRule {
    /// Either name of a face admits it: the reading without a rule.
    pub const EITHER: Self = Self(0);
    /// The link a face came through and its peer are two conditions that must both hold. Of no
    /// liveliness subscriber, as no rule is: its rows are told a token over several holds, and
    /// which of the other links that say the key meet both conditions at the first of them is an
    /// answer of its own for each row, which nothing keeps.
    pub const PATH_AND_PEERS: u8 = 1 << 0;
    /// Of the peers, those a table names alone (with [`Self::PATH_AND_PEERS`]).
    pub const REGISTERED_ONLY: u8 = 1 << 1;
    /// A subscriber hears every link; its declaration alone goes to its set.
    pub const HEAR_ALL: u8 = 1 << 2;
    /// The entity is on every link, whatever set a table names for it
    /// ([`EntityLinks::with_set`]): stated alone, of an entity that states no set.
    pub const EVERY_LINK: u8 = 1 << 3;

    /// The bits a row keeps, which its other marks lie past: [`Self::EVERY_LINK`] is read at the
    /// declaration, whose row is every link's.
    const OF_ROW: u8 = Self::PATH_AND_PEERS | Self::REGISTERED_ONLY | Self::HEAR_ALL;
    const KNOWN: u8 = Self::OF_ROW | Self::EVERY_LINK;

    /// The rule of `bits`, for an entity that hears samples where `subscriber`, or why not.
    pub const fn of_bits(bits: u8, subscriber: bool) -> Result<Self, LinkRuleError> {
        if bits & !Self::KNOWN != 0 {
            return Err(LinkRuleError::Unknown(bits & !Self::KNOWN));
        }
        if bits & Self::REGISTERED_ONLY != 0 && bits & Self::PATH_AND_PEERS == 0 {
            return Err(LinkRuleError::RegisteredOnlyAlone);
        }
        if bits & Self::HEAR_ALL != 0 && !subscriber {
            return Err(LinkRuleError::HearAllNotSubscriber);
        }
        if bits & Self::EVERY_LINK != 0 && bits != Self::EVERY_LINK {
            return Err(LinkRuleError::EveryLinkNotAlone);
        }
        Ok(Self(bits))
    }

    /// The rule's bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether the link and the peer are two conditions ([`Self::PATH_AND_PEERS`]).
    pub const fn path_and_peers(self) -> bool {
        self.0 & Self::PATH_AND_PEERS != 0
    }

    /// Whether the peers a table names are the only peers admitted ([`Self::REGISTERED_ONLY`]).
    pub const fn registered_only(self) -> bool {
        self.0 & Self::REGISTERED_ONLY != 0
    }

    /// Whether the row hears every link ([`Self::HEAR_ALL`]).
    pub const fn hears_all(self) -> bool {
        self.0 & Self::HEAR_ALL != 0
    }

    /// Whether the entity is on every link, whatever set a table names for it
    /// ([`Self::EVERY_LINK`]).
    pub const fn every_link(self) -> bool {
        self.0 & Self::EVERY_LINK != 0
    }
}

/// The most bytes a link's name holds.
pub const LINK_NAME_BYTES: usize = 31;

/// The name a program gives a link of a session, so that the doors that take a set of links can
/// name it: 1 to [`LINK_NAME_BYTES`] bytes of ASCII letters, digits, `_` and `-`, the first a
/// letter, compared byte for byte. A name is local to the session: no wire carries it, so two
/// nodes may use the same names. A value of fixed size, so a table of names allocates nothing.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct LinkName {
    len: u8,
    bytes: [u8; LINK_NAME_BYTES],
}

/// Why a text is no link name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkNameError {
    /// The text is empty.
    Empty,
    /// The text is longer than [`LINK_NAME_BYTES`]: its length.
    TooLong(usize),
    /// The first byte is not an ASCII letter.
    FirstNotALetter,
    /// The byte at this place is not an ASCII letter, a digit, `_` or `-`.
    Byte(usize),
}

impl core::fmt::Display for LinkNameError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Empty => f.write_str("a link name must not be empty"),
            Self::TooLong(len) => write!(
                f,
                "a link name of {len} bytes is past the {LINK_NAME_BYTES} it may hold"
            ),
            Self::FirstNotALetter => f.write_str("a link name must start with an ASCII letter"),
            Self::Byte(at) => write!(
                f,
                "byte {at} of a link name is not an ASCII letter, a digit, '_' or '-'"
            ),
        }
    }
}

impl core::error::Error for LinkNameError {}

impl LinkName {
    /// `name` as a link name, or why it is none.
    pub fn new(name: &str) -> Result<Self, LinkNameError> {
        let raw = name.as_bytes();
        let Some(first) = raw.first() else {
            return Err(LinkNameError::Empty);
        };
        if !first.is_ascii_alphabetic() {
            return Err(LinkNameError::FirstNotALetter);
        }
        if let Some(at) = raw
            .iter()
            .position(|byte| !(byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')))
        {
            return Err(LinkNameError::Byte(at));
        }
        let mut bytes = [0u8; LINK_NAME_BYTES];
        let (Some(place), Ok(len)) = (bytes.get_mut(..raw.len()), u8::try_from(raw.len())) else {
            return Err(LinkNameError::TooLong(raw.len()));
        };
        place.copy_from_slice(raw);
        Ok(Self { len, bytes })
    }

    /// The name's text.
    pub fn as_str(&self) -> &str {
        // Every byte was checked to be ASCII when the name was made.
        self.bytes
            .get(..usize::from(self.len))
            .and_then(|text| core::str::from_utf8(text).ok())
            .unwrap_or_default()
    }
}

impl core::fmt::Debug for LinkName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("LinkName").field(&self.as_str()).finish()
    }
}

/// Why a name could not be added to a [`LinkNames`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkNamesError {
    /// The name is already the name of a link of the session.
    NameTaken,
    /// The slot already has a name.
    SlotNamed,
    /// The table holds as many names as it has rows.
    Full,
}

/// The names of a session's links, each with the slot it stands for: what a door that takes a set
/// of links by name resolves each name through. At most `N` names, held in place, so a session's
/// table allocates nothing; a name and a slot each appear once.
#[derive(Debug, Clone)]
pub struct LinkNames<const N: usize> {
    rows: heapless::Vec<(LinkName, LinkSlot), N>,
}

impl<const N: usize> Default for LinkNames<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> LinkNames<N> {
    /// A table with no name.
    pub const fn new() -> Self {
        Self {
            rows: heapless::Vec::new(),
        }
    }

    /// Name the link of `slot` `name`. Refused, with the table as it was, when another link
    /// has the name, the slot has one, or the table is full.
    pub fn insert(&mut self, name: LinkName, slot: LinkSlot) -> Result<(), LinkNamesError> {
        if self.slot_of(name.as_str()).is_some() {
            return Err(LinkNamesError::NameTaken);
        }
        if self.name_of(slot).is_some() {
            return Err(LinkNamesError::SlotNamed);
        }
        self.rows
            .push((name, slot))
            .map_err(|_| LinkNamesError::Full)
    }

    /// The slot the link named `name` has, `None` for a name no link of the session has.
    pub fn slot_of(&self, name: &str) -> Option<LinkSlot> {
        self.rows
            .iter()
            .find(|(held, _)| held.as_str() == name)
            .map(|&(_, slot)| slot)
    }

    /// The name of the link of `slot`, `None` for an unnamed one.
    pub fn name_of(&self, slot: LinkSlot) -> Option<&LinkName> {
        self.rows
            .iter()
            .find(|&&(_, held)| held == slot)
            .map(|(name, _)| name)
    }

    /// How many links have a name.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether no link has a name.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// One row of a session's table of peers (`peer-slots`): the zid of a node and the slot a face
/// whose handshake names that node is given besides the slot of its making, so that a set can name
/// one peer of the several a port takes. The layout the pico ABI lends (`zext_peer_slot_row_t`),
/// read where the program keeps it.
#[cfg(feature = "link-sets")]
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PeerSlotRow {
    /// The node's zid, its first `zid_len` bytes.
    pub zid: [u8; crate::peer_target::MAX_PEER_ID_BYTES],
    /// How many bytes of `zid` name the node: 1 to 16.
    pub zid_len: u8,
    /// The slot the node's faces are given, below [`LINK_SLOTS`].
    pub slot: u8,
    /// Zero.
    pub reserved: [u8; 6],
}

/// Why a table of peers is refused.
#[cfg(feature = "link-sets")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerSlotError {
    /// A row's zid has no byte, more than 16, or only zero bytes, which no node's zid is.
    Zid,
    /// A row's slot is past [`LINK_SLOTS`].
    SlotOutOfRange(u8),
    /// A reserved byte of a row is set.
    Reserved,
    /// Two rows name one node.
    ZidTwice,
    /// A row's slot is one the session numbers a link of its own by (a connect row's, a port's or
    /// a group's), so a set naming it would name two kinds of link.
    SlotTaken(u8),
}

#[cfg(feature = "link-sets")]
impl PeerSlotRow {
    /// The node the row names: the zid's bytes, `None` for a length out of 1 to 16 or only zero
    /// bytes.
    pub fn node(&self) -> Option<&[u8]> {
        self.zid
            .get(..usize::from(self.zid_len))
            .filter(|zid| !zid.is_empty() && zid.iter().any(|byte| *byte != 0))
    }

    /// The row's slot, or why the row is refused on its own: a zid that is none, a slot past
    /// [`LINK_SLOTS`], a reserved byte set.
    pub fn judged(&self) -> Result<LinkSlot, PeerSlotError> {
        if self.node().is_none() {
            return Err(PeerSlotError::Zid);
        }
        if self.reserved.iter().any(|byte| *byte != 0) {
            return Err(PeerSlotError::Reserved);
        }
        LinkSlot::new(self.slot).ok_or(PeerSlotError::SlotOutOfRange(self.slot))
    }
}

/// `rows` judged as one table of a session whose own links are numbered by the slots `taken`
/// answers true for: each row on its own ([`PeerSlotRow::judged`]), then no two rows naming one
/// node and no row's slot one the session takes. The first refusal, in the rows' order.
#[cfg(feature = "link-sets")]
pub fn judge_peer_slots(
    rows: &[PeerSlotRow],
    taken: impl Fn(LinkSlot) -> bool,
) -> Result<(), PeerSlotError> {
    for (at, row) in rows.iter().enumerate() {
        let slot = row.judged()?;
        if taken(slot) {
            return Err(PeerSlotError::SlotTaken(slot.get()));
        }
        let node = row.node().unwrap_or_default();
        let earlier = rows.get(..at).unwrap_or_default();
        if earlier.iter().any(|other| {
            other
                .node()
                .is_some_and(|seen| crate::peer_target::names_node(seen, node))
        }) {
            return Err(PeerSlotError::ZidTwice);
        }
    }
    Ok(())
}

/// The slot `rows` gives the node of `zid`, as its link's handshake named it: the first row
/// that names the node ([`crate::peer_target::names_node`]), `None` where none does.
#[cfg(feature = "link-sets")]
pub fn peer_slot_of(rows: &[PeerSlotRow], zid: &[u8]) -> Option<LinkSlot> {
    rows.iter()
        .find(|row| {
            row.node()
                .is_some_and(|node| crate::peer_target::names_node(node, zid))
        })
        .and_then(|row| LinkSlot::new(row.slot))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of no set hears any holder, a row of a set the holders its set names by either slot
    /// and the session's own, and no holder reaches none. Turned red by `KeyHolders::hold`
    /// leaving out a slot, or `KeyHolders::reach` reading `any` for a set.
    #[cfg(feature = "link-sets")]
    #[test]
    fn the_holders_of_a_key_reach_the_rows_whose_links_name_one_of_them() {
        let of = |n: u8| RowLinks::of(LinkRestriction::only([n]).unwrap());
        let mut holders = KeyHolders::default();
        assert!(!holders.reach(RowLinks::ANY), "nobody holds the key");
        assert!(!holders.any(), "nobody holds the key");
        holders.hold(FaceLink::of(slot(1)).with_peer(slot(9)));
        assert!(holders.any());
        assert!(holders.reach(RowLinks::ANY));
        assert!(holders.reach(of(1)), "by the link's slot");
        assert!(holders.reach(of(9)), "by its peer's");
        assert!(!holders.reach(of(2)), "a link that holds nothing");
        holders.hold_own();
        assert!(holders.reach(of(2)), "the session's own is behind no link");
    }

    /// A row that states no rule is reached by the holders of a key exactly where it admits the link
    /// of one of them, for every two holders and every set of the slots they are named by. Turned
    /// red by `KeyHolders::hold` or `KeyHolders::reach` reading a link otherwise than
    /// `RowLinks::admits` does.
    #[cfg(feature = "link-sets")]
    #[test]
    fn the_holders_of_a_key_reach_a_row_of_no_rule_where_it_admits_one_of_their_links() {
        let names = [None, slot(1), slot(2), slot(9), slot(10)];
        let links: [FaceLink; 25] =
            core::array::from_fn(|at| FaceLink::of(names[at % 5]).with_peer(names[at / 5]));
        for pair in 0..links.len() * links.len() {
            let (first, second) = (links[pair % 25], links[pair / 25]);
            let mut holders = KeyHolders::default();
            holders.hold(first);
            holders.hold(second);
            for bits in 1u8..16 {
                let named = (names.iter().flatten().enumerate())
                    .filter(|(at, _)| bits & (1u8 << at) != 0)
                    .fold(0u64, |mask, (_, slot)| mask | (1u64 << slot.get()));
                let row = RowLinks::of(LinkRestriction::Only(named));
                assert_eq!(
                    holders.reach(row),
                    row.admits(first) || row.admits(second),
                    "{first:?} and {second:?} of {named:#x}"
                );
            }
            assert!(holders.reach(RowLinks::ANY));
        }
    }

    fn slot(n: u8) -> Option<LinkSlot> {
        LinkSlot::new(n)
    }

    /// A statement of no rule is its set, restricted as the set is; one of a rule is restricted
    /// where the rule keeps the registered peers alone, whatever the set, and a rule that narrows
    /// nothing over every link is no limit. Turned red by `EntityLinks::is_restricted` reading the
    /// set alone, or `EntityLinks::states_rule` reading the set.
    #[cfg(feature = "link-sets")]
    #[test]
    fn an_entitys_statement_limits_it_by_its_set_or_by_a_rule_that_narrows() {
        let one = LinkRestriction::only([1]).unwrap();
        assert!(!EntityLinks::ANY.is_restricted());
        assert!(!EntityLinks::ANY.states_rule());
        assert!(EntityLinks::of(one).is_restricted());
        assert!(!EntityLinks::from(one).states_rule());
        assert_eq!(EntityLinks::from(one).set(), one);
        #[cfg(feature = "entity-link-rules")]
        {
            let rule = |bits| LinkRule::of_bits(bits, true).expect("a rule");
            let registered = rule(LinkRule::PATH_AND_PEERS | LinkRule::REGISTERED_ONLY);
            let any = EntityLinks::ruled(LinkRestriction::Any, registered);
            assert!(any.is_restricted() && any.states_rule());
            let hearing = EntityLinks::ruled(LinkRestriction::Any, rule(LinkRule::HEAR_ALL));
            assert!(!hearing.is_restricted() && hearing.states_rule());
            assert_eq!(EntityLinks::ruled(one, registered).rule(), registered);
        }
    }

    /// No set is every link in every build; a set is carried whole where the rows keep sets and
    /// refused where they keep none, never carried as every link. Turned red by an
    /// `EntityLinks::stated` that drops a set, or one that refuses no set.
    #[test]
    fn a_set_is_carried_whole_or_refused_and_never_widened() {
        let one = LinkRestriction::only([1]).unwrap();
        assert_eq!(
            EntityLinks::stated(LinkRestriction::Any),
            Some(EntityLinks::ANY)
        );
        assert!(!EntityLinks::ANY.is_restricted());
        assert_eq!(EntityLinks::ANY.set(), LinkRestriction::Any);
        #[cfg(feature = "link-sets")]
        assert_eq!(EntityLinks::stated(one), Some(EntityLinks::of(one)));
        #[cfg(not(feature = "link-sets"))]
        {
            assert_eq!(EntityLinks::stated(one), None);
            assert_eq!(core::mem::size_of::<EntityLinks>(), 0);
        }
    }

    /// A face of the port in slot `port` whose node is the peer `peer`: a slot a table gives,
    /// a node no table names (`Unregistered`), or no node named (`Unnamed`).
    #[cfg(feature = "entity-link-rules")]
    fn face(port: u8, peer: Peer) -> FaceLink {
        let link = FaceLink::of(slot(port));
        match peer {
            Peer::Registered(n) => link.with_peer(slot(n)),
            Peer::Unregistered => link.with_unregistered_peer(),
            Peer::Unnamed => link,
        }
    }

    #[cfg(feature = "entity-link-rules")]
    #[derive(Clone, Copy)]
    enum Peer {
        Registered(u8),
        Unregistered,
        Unnamed,
    }

    /// A session whose table of peers gives slots 10 and 11.
    #[cfg(feature = "entity-link-rules")]
    const TABLE: u64 = (1 << 10) | (1 << 11);

    #[cfg(feature = "entity-link-rules")]
    fn rule(bits: u8) -> LinkRule {
        LinkRule::of_bits(bits, true).expect("a rule")
    }

    /// With no rule a row reads its set as it always did, by either name of a face. Turned red
    /// by `RowLinks::admits` reading the two conditions for a row of no rule.
    #[cfg(feature = "entity-link-rules")]
    #[test]
    fn a_row_of_no_rule_admits_a_face_by_either_name() {
        let set = LinkRestriction::only([1, 10]).unwrap();
        let ruled = RowLinks::ruled(set, LinkRule::EITHER, TABLE);
        for face in [
            face(1, Peer::Unnamed),
            face(2, Peer::Registered(10)),
            face(1, Peer::Registered(11)),
            face(2, Peer::Registered(11)),
            face(2, Peer::Unregistered),
        ] {
            assert_eq!(ruled.admits(face), RowLinks::of(set).admits(face));
        }
        assert!(
            ruled.admits(face(2, Peer::Registered(10))),
            "by the peer's name"
        );
        assert!(!ruled.admits(face(2, Peer::Unregistered)));
    }

    /// Under PATH_AND_PEERS a set of a port and a peer admits that peer through that port, a
    /// node no table names through it, and nothing else: another registered peer, a node not
    /// named at all, the chosen peer through another port. Turned red by the arms of
    /// `RowLinks::admits_both`, or a split in `RowLinks::ruled` that puts a peer's slot among
    /// the links.
    #[cfg(feature = "entity-link-rules")]
    #[test]
    fn a_partial_choice_of_peers_admits_them_and_every_unregistered_peer_on_its_links() {
        let set = LinkRestriction::only([1, 10]).unwrap();
        let row = RowLinks::ruled(set, rule(LinkRule::PATH_AND_PEERS), TABLE);
        assert!(row.admits(face(1, Peer::Registered(10))));
        assert!(row.admits(face(1, Peer::Unregistered)));
        assert!(
            !row.admits(face(1, Peer::Registered(11))),
            "a peer not chosen"
        );
        assert!(
            !row.admits(face(1, Peer::Unnamed)),
            "no node named, under a partial choice"
        );
        assert!(
            !row.admits(face(2, Peer::Registered(10))),
            "the chosen peer, another link"
        );
        let only = RowLinks::ruled(
            set,
            rule(LinkRule::PATH_AND_PEERS | LinkRule::REGISTERED_ONLY),
            TABLE,
        );
        assert!(only.admits(face(1, Peer::Registered(10))));
        assert!(
            !only.admits(face(1, Peer::Unregistered)),
            "registered peers alone"
        );
        assert_eq!(
            row.restriction(),
            set,
            "the set read back is the one stated"
        );
    }

    /// A choice of no peer and a choice of every peer of the table are both no condition on the
    /// peer: every registered peer, every unregistered one and a node not named at all, through
    /// the set's links; REGISTERED_ONLY then keeps the registered peers alone. A set of peers
    /// alone sets no condition on the link. Turned red by `RowLinks::ruled` keeping a choice of
    /// every peer as a partial one, or by the `Unnamed` arm of `RowLinks::admits_both`.
    #[cfg(feature = "entity-link-rules")]
    #[test]
    fn a_choice_of_no_peer_or_of_every_peer_is_no_condition_on_the_peer() {
        let and = rule(LinkRule::PATH_AND_PEERS);
        for set in [
            LinkRestriction::only([1]).unwrap(),
            LinkRestriction::only([1, 10, 11]).unwrap(),
        ] {
            let row = RowLinks::ruled(set, and, TABLE);
            for peer in [
                Peer::Registered(10),
                Peer::Registered(11),
                Peer::Unregistered,
                Peer::Unnamed,
            ] {
                assert!(row.admits(face(1, peer)));
                assert!(!row.admits(face(2, peer)), "another link");
            }
            let only = RowLinks::ruled(
                set,
                rule(LinkRule::PATH_AND_PEERS | LinkRule::REGISTERED_ONLY),
                TABLE,
            );
            assert!(only.admits(face(1, Peer::Registered(11))));
            assert!(!only.admits(face(1, Peer::Unregistered)));
            assert!(!only.admits(face(1, Peer::Unnamed)));
        }
        let peers_alone = RowLinks::ruled(LinkRestriction::only([10]).unwrap(), and, TABLE);
        assert!(
            peers_alone.admits(face(2, Peer::Registered(10))),
            "any link"
        );
        assert!(!peers_alone.admits(face(2, Peer::Registered(11))));
    }

    /// A row that hears every link hears a face its set does not admit, which it is still not
    /// told to; a row of no such rule hears what it admits. Turned red by `RowLinks::hears`
    /// returning `admits` for HEAR_ALL, or HEAR_ALL read by `admits`.
    #[cfg(feature = "entity-link-rules")]
    #[test]
    fn a_subscriber_that_hears_every_link_is_declared_to_its_set_alone() {
        let set = LinkRestriction::only([1]).unwrap();
        let hearing = RowLinks::ruled(set, rule(LinkRule::HEAR_ALL), TABLE);
        let other = face(2, Peer::Unnamed);
        assert!(hearing.hears(other));
        assert!(!hearing.admits(other), "declared to its set alone");
        let plain = RowLinks::ruled(set, LinkRule::EITHER, TABLE);
        assert!(!plain.hears(other));
        assert!(plain.hears(face(1, Peer::Unnamed)));
    }

    /// A rule's bits are refused for a bit no rule names, REGISTERED_ONLY without the two
    /// conditions it narrows, and HEAR_ALL for an entity that hears no sample. Turned red by a
    /// check of `LinkRule::of_bits` taken out.
    #[cfg(feature = "entity-link-rules")]
    #[test]
    fn a_rule_of_bits_no_entity_can_read_is_refused() {
        assert_eq!(
            LinkRule::of_bits(1 << 4, true),
            Err(LinkRuleError::Unknown(1 << 4))
        );
        assert_eq!(
            LinkRule::of_bits(LinkRule::EVERY_LINK, false).map(LinkRule::every_link),
            Ok(true),
            "every entity may state every link"
        );
        for other in [LinkRule::PATH_AND_PEERS, LinkRule::HEAR_ALL] {
            assert_eq!(
                LinkRule::of_bits(LinkRule::EVERY_LINK | other, true),
                Err(LinkRuleError::EveryLinkNotAlone)
            );
        }
        assert_eq!(
            LinkRule::of_bits(LinkRule::REGISTERED_ONLY, true),
            Err(LinkRuleError::RegisteredOnlyAlone)
        );
        assert_eq!(
            LinkRule::of_bits(LinkRule::HEAR_ALL, false),
            Err(LinkRuleError::HearAllNotSubscriber)
        );
        assert_eq!(LinkRule::of_bits(0, false), Ok(LinkRule::EITHER));
        let both = LinkRule::PATH_AND_PEERS | LinkRule::REGISTERED_ONLY;
        assert_eq!(LinkRule::of_bits(both, false).map(LinkRule::bits), Ok(both));
    }

    /// An entity that states every link takes no set a table names for it, and its row is the row of
    /// no statement, which a face of no slot is on; the CONTROL is the entity that states nothing,
    /// which takes the table's set. Turned red by an `EntityLinks::with_set` that reads no rule, or a
    /// row that keeps the bit, which its other marks lie on (`RowLinks::ruled`).
    #[cfg(feature = "entity-link-rules")]
    #[test]
    fn an_entity_of_every_link_takes_no_set_of_a_table() {
        let named = LinkRestriction::only([1]).unwrap();
        let every = EntityLinks::ruled(LinkRestriction::Any, rule(LinkRule::EVERY_LINK));
        assert!(every.states_rule() && !every.is_restricted());
        assert_eq!(every.with_set(named), every);
        let row = RowLinks::ruled(every.set(), every.rule(), TABLE);
        assert_eq!(row, RowLinks::ANY);
        assert!(row.admits(FaceLink::UNNAMED) && row.hears(FaceLink::UNNAMED));
        assert_eq!(
            EntityLinks::ANY.with_set(named),
            EntityLinks::of(named),
            "CONTROL: an entity that states nothing"
        );
    }

    #[test]
    fn the_default_allows_every_link_including_one_with_no_slot() {
        let any = LinkRestriction::default();
        assert_eq!(any, LinkRestriction::Any);
        assert!(!any.is_restricted());
        assert!(any.allows(None));
        assert!(any.allows(slot(0)));
        assert!(any.allows(slot(LINK_SLOTS - 1)));
    }

    #[test]
    fn a_restriction_allows_exactly_the_slots_it_names() {
        let only = LinkRestriction::only([1, 5, 63]).expect("three slots");
        assert!(only.is_restricted());
        for n in 0..LINK_SLOTS {
            let named = matches!(n, 1 | 5 | 63);
            assert_eq!(only.allows(slot(n)), named, "slot {n}");
        }
    }

    #[test]
    fn a_link_with_no_slot_is_not_allowed_by_a_restriction() {
        let only = LinkRestriction::only([0]).expect("one slot");
        assert!(!only.allows(None));
    }

    /// Every link covers every set; a set covers the sets within it and never every link, which
    /// allows a link no slot names. Turned red by a set that covers every link, or by a test of
    /// the slots that reads them the wrong way round.
    #[test]
    fn a_set_covers_the_sets_within_it_and_every_link_covers_all() {
        let one = LinkRestriction::only([1]).unwrap();
        let both = LinkRestriction::only([1, 2]).unwrap();
        assert!(LinkRestriction::Any.covers(LinkRestriction::Any));
        assert!(LinkRestriction::Any.covers(both));
        assert!(both.covers(one));
        assert!(both.covers(both));
        assert!(!one.covers(both), "a set covers no wider set");
        assert!(
            !both.covers(LinkRestriction::Any),
            "a set covers no link outside it"
        );
    }

    /// A mask is the set of the slots it holds, as those slots named one by one gather it, and a
    /// mask of no slot is refused as no slot named is. Turned red by a mask read as another set,
    /// or by an empty mask taken as a set.
    #[test]
    fn a_mask_is_the_set_of_the_slots_it_holds() {
        assert_eq!(
            u32::from(LINK_SLOTS),
            u64::BITS,
            "every bit of a mask is a slot"
        );
        for mask in [1u64, 1 << 63, 0b1010_0110, u64::MAX] {
            let named = (0..LINK_SLOTS).filter(|n| mask & (1u64 << n) != 0);
            assert_eq!(LinkRestriction::of_mask(mask), LinkRestriction::only(named));
        }
        assert_eq!(
            LinkRestriction::of_mask(0),
            Err(LinkRestrictionError::Empty)
        );
        assert_eq!(LinkRestriction::of_mask(0), LinkRestriction::only([]));
    }

    #[test]
    fn a_slot_named_twice_is_named_once() {
        assert_eq!(LinkRestriction::only([2, 2, 2]), LinkRestriction::only([2]));
    }

    #[test]
    fn the_policy_decides_whether_a_set_may_be_stated_and_nothing_else() {
        let only = LinkRestriction::only([4]).expect("one slot");
        // Off: no restriction passes, a restriction is refused.
        assert_eq!(LinkRestriction::Any.admit(false), Ok(LinkRestriction::Any));
        assert_eq!(only.admit(false), Err(LinkRestrictionError::PolicyOff));
        // On: both pass, unchanged.
        assert_eq!(LinkRestriction::Any.admit(true), Ok(LinkRestriction::Any));
        assert_eq!(only.admit(true), Ok(only));
        // The build defaults' answer is the policy's: off unless the build stated it.
        let defaults = crate::policy::SessionPolicy::defaults();
        assert_eq!(
            only.admit_by(&defaults).is_ok(),
            defaults.entity_link_restriction()
        );
        assert!(LinkRestriction::Any.admit_by(&defaults).is_ok());
    }

    /// A snapshot's answer is the snapshot's policy, whatever the build's default is: a session
    /// whose snapshot selected the policy admits a restriction, one that left it off refuses it.
    #[test]
    fn a_restriction_is_admitted_by_the_snapshot_it_is_asked_with() {
        use crate::policy::{EntityLinkRestriction, SessionPolicy};
        use crate::policy_binding::PolicyValue;
        let only = LinkRestriction::only([4]).expect("one slot");
        for value in [EntityLinkRestriction::Off, EntityLinkRestriction::On] {
            let mut policy = SessionPolicy::defaults();
            if !EntityLinkRestriction::DOMAIN.contains(value)
                || EntityLinkRestriction::DOMAIN.is_singleton()
            {
                continue;
            }
            policy
                .select_entity_link_restriction(value)
                .expect("the domain holds it");
            let expected = if value.is_on() {
                Ok(only)
            } else {
                Err(LinkRestrictionError::PolicyOff)
            };
            assert_eq!(only.admit_by(&policy), expected, "{}", value.id());
            assert_eq!(
                LinkRestriction::Any.admit_by(&policy),
                Ok(LinkRestriction::Any)
            );
        }
    }

    #[test]
    fn an_empty_set_and_a_slot_out_of_range_are_refused() {
        assert_eq!(
            LinkRestriction::only(core::iter::empty()),
            Err(LinkRestrictionError::Empty)
        );
        assert_eq!(
            LinkRestriction::only([3, LINK_SLOTS]),
            Err(LinkRestrictionError::SlotOutOfRange(LINK_SLOTS))
        );
        assert_eq!(LinkSlot::new(LINK_SLOTS), None);
        assert_eq!(LinkSlot::new(LINK_SLOTS - 1).map(LinkSlot::get), Some(63));
    }

    /// The connect rows come first, then the listen rows, then the groups, each range as wide as
    /// the build's limit on its rows, and a row past its limit names no slot. Turned red by a
    /// range of a fixed width, by a dial role of one slot, or by a kind read off the wrong range.
    #[test]
    fn the_slot_space_is_split_by_the_builds_limits_on_each_kind_of_row() {
        use crate::caps::{MAX_ADMIN_LOCATORS, MAX_SESSION_GROUPS, MAX_STATIC_CONNECT};
        let at = |n: usize| u8::try_from(n).expect("a slot");
        assert_eq!(DIAL_SLOTS.start, 0);
        assert_eq!(usize::from(DIAL_SLOTS.end), MAX_STATIC_CONNECT);
        assert_eq!(DIAL_SLOTS.end, LISTENER_SLOTS.start);
        assert_eq!(LISTENER_SLOTS.end, GROUP_SLOTS.start);
        assert_eq!(LISTENER_SLOTS.len(), MAX_ADMIN_LOCATORS);
        assert_eq!(GROUP_SLOTS.len(), MAX_SESSION_GROUPS);
        for row in 0..MAX_STATIC_CONNECT {
            let slot = LinkSlot::dial(row).expect("a dial slot");
            assert_eq!(slot.get(), at(row), "connect row {row}");
            assert_eq!(slot.kind(), SlotKind::Dial(at(row)), "connect row {row}");
        }
        assert_eq!(
            LinkSlot::dial(MAX_STATIC_CONNECT),
            None,
            "past the connect rows"
        );
        for row in 0..MAX_ADMIN_LOCATORS {
            let slot = LinkSlot::listener(row).expect("a listener slot");
            assert_eq!(slot.get(), at(MAX_STATIC_CONNECT + row), "listen row {row}");
            assert_eq!(slot.kind(), SlotKind::Listener(at(row)), "listen row {row}");
        }
        assert_eq!(
            LinkSlot::listener(MAX_ADMIN_LOCATORS),
            None,
            "past the listen rows"
        );
        for index in 0..MAX_SESSION_GROUPS {
            let slot = LinkSlot::group(index).expect("a group slot");
            assert_eq!(
                slot.get(),
                at(MAX_STATIC_CONNECT + MAX_ADMIN_LOCATORS + index),
                "group {index}"
            );
            assert_eq!(slot.kind(), SlotKind::Group(at(index)), "group {index}");
        }
        assert_eq!(LinkSlot::group(MAX_SESSION_GROUPS), None, "past the groups");
        if let Some(past) = LinkSlot::new(GROUP_SLOTS.end) {
            assert_eq!(past.kind(), SlotKind::Unnumbered);
        }
    }

    #[test]
    fn a_link_name_is_a_letter_then_letters_digits_underscores_and_dashes() {
        for good in [
            "a",
            "uplink",
            "Cell_2",
            "site-B",
            "x123456789012345678901234567890",
        ] {
            let name = LinkName::new(good).expect(good);
            assert_eq!(name.as_str(), good);
        }
        assert_eq!(LinkName::new(""), Err(LinkNameError::Empty));
        assert_eq!(
            LinkName::new("x1234567890123456789012345678901"),
            Err(LinkNameError::TooLong(32))
        );
        assert_eq!(LinkName::new("2nd"), Err(LinkNameError::FirstNotALetter));
        assert_eq!(LinkName::new("_a"), Err(LinkNameError::FirstNotALetter));
        assert_eq!(LinkName::new("a b"), Err(LinkNameError::Byte(1)));
        assert_eq!(LinkName::new("ab.c"), Err(LinkNameError::Byte(2)));
        assert_eq!(LinkName::new("a\u{e9}"), Err(LinkNameError::Byte(1)));
    }

    #[test]
    fn a_name_table_maps_each_name_to_its_slot_and_refuses_a_second_of_either() {
        let name = |text| LinkName::new(text).expect("a name");
        let slot = |n| LinkSlot::new(n).expect("a slot");
        let mut names = LinkNames::<4>::new();
        assert!(names.is_empty());
        names.insert(name("uplink"), slot(0)).expect("first");
        names.insert(name("site"), slot(1)).expect("second");
        names.insert(name("cell"), slot(32)).expect("third");
        assert_eq!(names.len(), 3);
        assert_eq!(names.slot_of("uplink"), Some(slot(0)));
        assert_eq!(names.slot_of("site"), Some(slot(1)));
        assert_eq!(names.slot_of("cell"), Some(slot(32)));
        assert_eq!(names.slot_of("Cell"), None, "compared byte for byte");
        assert_eq!(names.slot_of("other"), None);
        assert_eq!(names.name_of(slot(32)).map(LinkName::as_str), Some("cell"));
        assert_eq!(names.name_of(slot(33)), None);
        assert_eq!(
            names.insert(name("cell"), slot(33)),
            Err(LinkNamesError::NameTaken)
        );
        assert_eq!(
            names.insert(name("again"), slot(32)),
            Err(LinkNamesError::SlotNamed)
        );
        names.insert(name("last"), slot(33)).expect("fourth");
        assert_eq!(
            names.insert(name("over"), slot(34)),
            Err(LinkNamesError::Full)
        );
        assert_eq!(names.len(), 4, "a refused name leaves the table as it was");
    }

    #[test]
    fn an_unrestricted_row_admits_every_face_including_an_unnamed_one() {
        assert!(RowLinks::ANY.admits(FaceLink::UNNAMED));
        assert_eq!(RowLinks::default(), RowLinks::ANY);
        assert_eq!(FaceLink::default(), FaceLink::UNNAMED);
    }

    /// Tables that are empty at zero bytes hold a face's link at zero bytes: that must read as the
    /// unnamed link, and every slot must come back as itself.
    #[cfg(feature = "link-sets")]
    #[test]
    fn a_zero_byte_is_the_unnamed_link_and_each_slot_is_kept() {
        // SAFETY: `FaceLink` is two `u8`s under this feature, valid at every byte value.
        let zeroed: FaceLink = unsafe { core::mem::zeroed() };
        assert_eq!(zeroed, FaceLink::UNNAMED);
        assert_eq!(zeroed.slot(), None);
        assert_eq!(zeroed.peer_slot(), None);
        assert_eq!(FaceLink::of(None), FaceLink::UNNAMED);
        for n in 0..LINK_SLOTS {
            assert_eq!(FaceLink::of(slot(n)).slot(), slot(n), "slot {n}");
        }
    }

    #[cfg(feature = "link-sets")]
    #[test]
    fn a_restricted_row_admits_the_faces_of_its_slots_alone() {
        let row = RowLinks::of(LinkRestriction::only([2]).expect("one slot"));
        assert!(row.admits(FaceLink::of(slot(2))));
        assert!(!row.admits(FaceLink::of(slot(1))));
        assert!(!row.admits(FaceLink::UNNAMED));
        assert!(RowLinks::ANY.admits(FaceLink::of(slot(1))));
        assert_eq!(
            row.restriction(),
            LinkRestriction::only([2]).expect("one slot")
        );
    }

    /// A face named by its port and by its peer is admitted by a set naming either and by no
    /// other; its peer's name goes and its port's stays. Turned red by an admission that reads
    /// the port's slot alone, or a `with_peer` that rewrites the port's.
    #[cfg(feature = "link-sets")]
    #[test]
    fn a_face_is_admitted_by_its_ports_slot_or_its_peers() {
        let port = FaceLink::of(slot(1));
        let named = port.with_peer(slot(9));
        assert_eq!((named.slot(), named.peer_slot()), (slot(1), slot(9)));
        let only = |n: u8| RowLinks::of(LinkRestriction::only([n]).expect("one slot"));
        assert!(only(1).admits(named), "the port's slot");
        assert!(only(9).admits(named), "the peer's slot");
        assert!(!only(2).admits(named), "neither");
        assert!(!only(9).admits(port), "CONTROL: a face no table names");
        assert_eq!(named.with_peer(None), port, "the peer's name goes alone");
        assert!(!only(1).admits(FaceLink::UNNAMED.with_peer(slot(9))));
        assert!(only(9).admits(FaceLink::UNNAMED.with_peer(slot(9))));
    }

    /// The bit of a link's slot is the bit the set of that slot holds, at both ends of the range,
    /// and an unnamed link's is none, nor has a peer no table names a slot's. Turned red by a shift
    /// one place off, or by a byte that codes no slot read as one.
    #[cfg(feature = "link-sets")]
    #[test]
    fn a_links_bit_is_the_one_its_slots_set_holds() {
        for n in 0..LINK_SLOTS {
            let link = FaceLink::of(slot(n));
            let set = LinkRestriction::only([n]).expect("one slot");
            assert_eq!(set, LinkRestriction::Only(link.slot_bit()), "slot {n}");
            let peer = FaceLink::UNNAMED.with_peer(slot(n)).peer;
            assert_eq!(bit_of_code(peer), link.slot_bit(), "peer {n}");
        }
        assert_eq!(FaceLink::UNNAMED.slot_bit(), 0);
        for code in (LINK_SLOTS + 1)..=u8::MAX {
            assert_eq!(bit_of_code(code), 0, "{code} codes no slot");
        }
    }

    #[cfg(feature = "link-sets")]
    fn row(zid: &[u8], slot: u8) -> PeerSlotRow {
        let mut row = PeerSlotRow {
            zid_len: u8::try_from(zid.len()).expect("a test's zid"),
            slot,
            ..PeerSlotRow::default()
        };
        row.zid[..zid.len()].copy_from_slice(zid);
        row
    }

    /// A row is refused on its own for a zid of no byte, past 16 bytes or all zero, a slot past
    /// 63 and a reserved byte set; a good row reads its slot. Turned red by a check that misses
    /// any one of them.
    #[cfg(feature = "link-sets")]
    #[test]
    fn a_row_is_judged_on_its_own() {
        assert_eq!(
            row(&[0xc1, 0xc2], 5).judged(),
            Ok(LinkSlot::new(5).unwrap())
        );
        assert_eq!(row(&[], 5).judged(), Err(PeerSlotError::Zid));
        assert_eq!(row(&[0, 0], 5).judged(), Err(PeerSlotError::Zid));
        let mut long = row(&[1; 16], 5);
        long.zid_len = 17;
        assert_eq!(long.judged(), Err(PeerSlotError::Zid));
        assert_eq!(
            row(&[1], LINK_SLOTS).judged(),
            Err(PeerSlotError::SlotOutOfRange(LINK_SLOTS))
        );
        let mut reserved = row(&[1], 5);
        reserved.reserved[5] = 1;
        assert_eq!(reserved.judged(), Err(PeerSlotError::Reserved));
    }

    /// A table is refused for a slot the session takes and for one node named twice, its padded
    /// zid among them; a table of distinct nodes, two of them sharing a slot, is accepted. Turned
    /// red by a judge that lets a port's slot through, or compares zids as given.
    #[cfg(feature = "link-sets")]
    #[test]
    fn a_table_is_refused_a_taken_slot_and_a_node_named_twice() {
        let taken = |slot: LinkSlot| slot.get() <= 2;
        assert_eq!(
            judge_peer_slots(&[row(&[0xc1], 5), row(&[0xc2], 5)], taken),
            Ok(()),
            "two nodes may share a slot"
        );
        assert_eq!(
            judge_peer_slots(&[row(&[0xc1], 5), row(&[0xc2], 2)], taken),
            Err(PeerSlotError::SlotTaken(2))
        );
        assert_eq!(
            judge_peer_slots(&[row(&[0xc1], 5), row(&[0xc1, 0], 6)], taken),
            Err(PeerSlotError::ZidTwice)
        );
        assert_eq!(
            judge_peer_slots(&[row(&[], 5)], taken),
            Err(PeerSlotError::Zid)
        );
        assert_eq!(judge_peer_slots(&[], taken), Ok(()));
    }

    /// A node's slot is the first row naming it, whatever trailing zero bytes either side carries;
    /// a node no row names has none. Turned red by a lookup that compares the bytes as given.
    #[cfg(feature = "link-sets")]
    #[test]
    fn a_node_is_given_the_slot_of_the_row_naming_it() {
        let rows = [row(&[0xc1; 4], 7), row(&[0xc2], 8)];
        assert_eq!(peer_slot_of(&rows, &[0xc1; 4]), slot(7));
        assert_eq!(peer_slot_of(&rows, &[0xc2, 0, 0]), slot(8));
        assert_eq!(peer_slot_of(&rows, &[0xc3]), None);
        assert_eq!(peer_slot_of(&[], &[0xc1]), None);
    }
}

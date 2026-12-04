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
//! derives from how the link came to be. Each listener of a session is one slot and the
//! dialling role is one slot, so the faces a listener accepts share its slot, and a restriction
//! naming the slot names all of them and the ones that arrive later. The numbering is the
//! engine's (it is stated where the engine derives it), and the restriction only holds the set.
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

/// The link a message came in on, as a row of an application half that several faces share
/// judges it: the slot of the face that dispatches the message ([`RowLinks::admits`]). Kept with
/// `link-sets`, which an engine whose faces share one application half and which honours a set
/// builds (the half of `shared-application-half`, the cooperative engine's tables); without it
/// every face has a half of its own, a restricted entity is simply not registered on a face its
/// set does not name, and this holds no byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FaceLink {
    /// `0` for a link with no slot, else the slot's number and one. A byte whose zero is the
    /// unnamed link, so tables that are empty at zero bytes hold an unnamed face; an
    /// `Option<LinkSlot>` would leave the zero bytes' meaning to the compiler's layout.
    #[cfg(feature = "link-sets")]
    code: u8,
}

impl FaceLink {
    /// A link with no slot: a face the engine did not number, or a message from no face. Only an
    /// unrestricted row admits it.
    pub const UNNAMED: Self = Self {
        #[cfg(feature = "link-sets")]
        code: 0,
    };

    /// The link of `slot`, `None` for a face the engine could not number.
    #[cfg(feature = "link-sets")]
    pub const fn of(slot: Option<LinkSlot>) -> Self {
        match slot {
            // A slot is below `LINK_SLOTS` (64), so its number and one fits the byte.
            Some(slot) => Self {
                code: slot.get().wrapping_add(1),
            },
            None => Self::UNNAMED,
        }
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

/// The links a row of the application half may be reached through and told to: its entity's
/// [`LinkRestriction`], kept in the row where several faces share the half (`link-sets`), so the
/// selection of a delivery and of an answer to a peer reads it beside the row's locality. Without
/// that feature the row holds no byte and admits every face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RowLinks {
    #[cfg(feature = "link-sets")]
    links: LinkRestriction,
}

impl RowLinks {
    /// Every link: the row of an entity that states no set.
    pub const ANY: Self = Self {
        #[cfg(feature = "link-sets")]
        links: LinkRestriction::Any,
    };

    /// The row of an entity restricted to `links`.
    #[cfg(feature = "link-sets")]
    pub const fn of(links: LinkRestriction) -> Self {
        Self { links }
    }

    /// The restriction the row keeps.
    #[cfg(feature = "link-sets")]
    pub const fn restriction(self) -> LinkRestriction {
        self.links
    }

    /// What a row keeps of `links`: the set where the build keeps sets, every link otherwise,
    /// which is all a caller of a build without `link-sets` ever states.
    pub const fn keeping(links: LinkRestriction) -> Self {
        #[cfg(feature = "link-sets")]
        {
            Self { links }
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
            self.links.covers(other.links)
        }
        #[cfg(not(feature = "link-sets"))]
        {
            let _ = (self, other);
            true
        }
    }

    /// Whether the row may be reached through, and told to, the face of `face`.
    #[inline]
    pub const fn admits(self, face: FaceLink) -> bool {
        #[cfg(feature = "link-sets")]
        {
            self.links.allows(face.slot())
        }
        #[cfg(not(feature = "link-sets"))]
        {
            let _ = (self, face);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(n: u8) -> Option<LinkSlot> {
        LinkSlot::new(n)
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
        // SAFETY: `FaceLink` is one `u8` under this feature, valid at every byte value.
        let zeroed: FaceLink = unsafe { core::mem::zeroed() };
        assert_eq!(zeroed, FaceLink::UNNAMED);
        assert_eq!(zeroed.slot(), None);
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
}

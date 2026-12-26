// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a config's doors and its document state of a session's policies, composed as each is
//! stated.
//!
//! An open runs under one snapshot: the ABI's opening policy, the profile in force over it, the
//! document's statements over that, and the caller's own over all ([`crate::policy_document`]).
//! [`StatedPolicies`] holds that snapshot from the first statement on, so an open reads it where it
//! lies and composes nothing. Beside it lie two bits a policy, for whether the document and
//! whether a door of the caller states it: what a statement of a lower layer leaves alone, and
//! what is carried when the layers below change.
//!
//! No statement is held that the build refuses (`admitted_place`), so an open refuses none.

use crate::policy::{SessionPolicy, POLICIES, POLICY_COUNT};
use crate::policy_binding::PolicyEntry;
use crate::policy_document::{admitted_place, PolicySet};

/// How many bytes keep a bit for each policy.
const BYTES: usize = POLICY_COUNT.div_ceil(u8::BITS as usize);

// A policy's place is a byte, as the one of a value among a policy's is ([`StatedPolicies::placed_of_document`]).
const _: () = assert!(POLICY_COUNT <= u8::MAX as usize);

/// A bit for each policy of [`POLICIES`], by its place there: the policies one layer states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layered([u8; BYTES]);

impl Layered {
    const NONE: Self = Self([0; BYTES]);

    /// The byte of the policy at `place` and its bit there.
    const fn at(place: usize) -> (usize, u8) {
        (place >> 3, 1 << (place & 0b111))
    }

    fn states(&self, place: usize) -> bool {
        let (byte, bit) = Self::at(place);
        self.0.get(byte).is_some_and(|held| held & bit != 0)
    }

    fn state(&mut self, place: usize) {
        let (byte, bit) = Self::at(place);
        if let Some(held) = self.0.get_mut(byte) {
            *held |= bit;
        }
    }

    /// Each place this or `other` states, in the order of the table.
    fn with<'l>(&'l self, other: &'l Self) -> impl Iterator<Item = usize> + 'l {
        let bytes = self.0.iter().zip(&other.0).enumerate();
        bytes.flat_map(|(byte, (one, two))| {
            let mut left = one | two;
            core::iter::from_fn(move || {
                let bit = left.trailing_zeros();
                left &= left.checked_sub(1)?;
                Some((byte << 3) | bit as usize)
            })
        })
    }
}

/// The policies a config states, composed: see the module. Nothing stated is no snapshot, so a
/// config that states nothing is written as few bytes and lends an open the ABI's own.
#[derive(Clone, Copy, Debug)]
pub struct StatedPolicies {
    /// What an open runs under, once anything is stated.
    composed: Option<SessionPolicy>,
    /// The policies the document states, those a door states over it among them.
    document: Layered,
    /// The policies the caller's own doors state.
    doors: Layered,
}

impl Default for StatedPolicies {
    fn default() -> Self {
        Self::new()
    }
}

impl StatedPolicies {
    /// A config that states nothing.
    pub const fn new() -> Self {
        Self {
            composed: None,
            document: Layered::NONE,
            doors: Layered::NONE,
        }
    }

    /// What an open runs under: `unstated`, the ABI's opening policy, where nothing is stated.
    pub fn over<'s>(&'s self, unstated: &'s SessionPolicy) -> &'s SessionPolicy {
        self.composed.as_ref().unwrap_or(unstated)
    }

    /// `base`, the profile now in force over the ABI's opening policy, in place of the one the
    /// statements were made over: each stays over it.
    pub fn start_from(&mut self, base: &SessionPolicy) {
        let mut composed = *base;
        if let Some(held) = &self.composed {
            for place in self.document.with(&self.doors) {
                if let Some(entry) = POLICIES.get(place) {
                    entry.carry(held, &mut composed);
                }
            }
        }
        self.composed = Some(composed);
    }

    /// The statements of the document let go, and `base` in place of what they were made over: what
    /// the caller's own doors state stays.
    pub fn leave_document(&mut self, base: &SessionPolicy) {
        self.document = Layered::NONE;
        self.start_from(base);
    }

    /// `value` stated for the policy whose id's bytes are `policy` by a door of the caller, over
    /// `base` where nothing was stated yet, in place of an earlier statement of the policy:
    /// `false`, and nothing written, for one the build refuses (`admitted_place`).
    pub fn admit(&mut self, base: &SessionPolicy, policy: &[u8], value: &[u8]) -> bool {
        let Some((place, entry, at)) = admitted_place(policy, value) else {
            return false;
        };
        self.doors.state(place);
        entry.select_place(self.composed.get_or_insert(*base), at)
    }

    /// [`Self::admit`] of the document, which states each policy once: `false` for a second
    /// statement of one too. What a door states of the policy stays over it.
    pub fn admit_of_document(&mut self, base: &SessionPolicy, policy: &[u8], value: &[u8]) -> bool {
        let Some((place, entry, at)) = admitted_place(policy, value) else {
            return false;
        };
        self.place_of_document(base, place, entry, at)
    }

    /// The value at `at` of the policy at `place`, whose row is `entry`, stated of the document over
    /// `base`, where it does not state the policy already.
    fn place_of_document(
        &mut self,
        base: &SessionPolicy,
        place: usize,
        entry: &PolicyEntry,
        at: usize,
    ) -> bool {
        if self.document.states(place) {
            return false;
        }
        self.document.state(place);
        self.doors.states(place) || entry.select_place(self.composed.get_or_insert(*base), at)
    }

    /// Each policy the document states, as the place of the policy in the build's table and the
    /// place of the value among the policy's: what [`Self::admit_placed`] states of another config
    /// handed the same document. `None` where a door of the caller states one of them too, whose
    /// value the snapshot holds in place of the document's.
    pub fn placed_of_document(&self) -> Option<impl Iterator<Item = [u8; 2]> + '_> {
        let mut both = self.document.0.iter().zip(&self.doors.0);
        if both.any(|(document, doors)| document & doors != 0) {
            return None;
        }
        let places = self.document.with(&Layered::NONE);
        Some(places.filter_map(|place| {
            let at = POLICIES.get(place)?.place_in(self.composed.as_ref()?);
            // Each is a byte: a policy has fewer values than a word has bits.
            Some([u8::try_from(place).ok()?, u8::try_from(at).ok()?])
        }))
    }

    /// [`Self::admit_of_document`] of a policy and its value by their places, as
    /// [`Self::placed_of_document`] answered them.
    pub fn admit_placed(&mut self, base: &SessionPolicy, [place, at]: [u8; 2]) -> bool {
        let place = usize::from(place);
        POLICIES
            .get(place)
            .is_some_and(|entry| self.place_of_document(base, place, entry, usize::from(at)))
    }

    /// Whether the document states a policy.
    pub fn document_states(&self) -> bool {
        self.document != Layered::NONE
    }

    /// The policies the document states and no door of the caller does, each at its value: for a
    /// reader that tells where each value came from.
    pub fn of_document(&self) -> PolicySet {
        self.stated_where(|place| self.document.states(place) && !self.doors.states(place))
    }

    /// The policies the caller's own doors state, each at its value.
    pub fn of_doors(&self) -> PolicySet {
        self.stated_where(|place| self.doors.states(place))
    }

    fn stated_where(&self, states: impl Fn(usize) -> bool) -> PolicySet {
        let mut set = PolicySet::new();
        if let Some(composed) = &self.composed {
            for (place, entry) in POLICIES
                .iter()
                .enumerate()
                .filter(|(place, _)| states(*place))
            {
                let value = entry.values().place_of(entry.value_in(composed));
                if let Some(byte) = value.and_then(|at| u8::try_from(at.checked_add(1)?).ok()) {
                    set.hold(place, byte);
                }
            }
        }
        set
    }
}

#[cfg(test)]
mod tests {
    use super::StatedPolicies;
    use crate::policy::{SessionPolicy, POLICIES, PROFILES};
    use crate::policy_binding::{Binding, PolicyEntry};
    use crate::policy_document::{
        resolve_layers_under, Base, DocumentLayers, Overrides, Profile, Stated,
    };
    use std::vec::Vec;

    /// Each policy a config may state at two values of the build, and those two.
    fn movable() -> Vec<(&'static PolicyEntry, &'static str, &'static str)> {
        POLICIES
            .iter()
            .filter(|entry| entry.binding() != Binding::Build)
            .filter_map(|entry| {
                let mut allowed = entry.domain().iter();
                Some((entry, allowed.next()?, allowed.next()?))
            })
            .collect()
    }

    /// What a resolution by ids answers of the same layers.
    fn resolved(profile: Option<&'static Profile>, stated: &StatedPolicies) -> SessionPolicy {
        let (document, doors) = (stated.of_document(), stated.of_doors());
        let layers = DocumentLayers {
            profile,
            statements: Stated::Set(&document),
            ..DocumentLayers::default()
        };
        let overrides = Overrides {
            statements: Stated::Set(&doors),
            ..Overrides::default()
        };
        let resolved =
            resolve_layers_under(Base::from(SessionPolicy::defaults()), layers, overrides);
        resolved.expect("each statement was admitted").policy
    }

    /// Whatever order the layers are stated in, the snapshot is the one a resolution of them by ids
    /// answers: the caller's value over the document's over the profile's, for a policy each layer
    /// states and for one it states alone. Turned red by a statement of the document written over a
    /// door's, by a profile that drops what was stated before it, and by one written over it.
    #[test]
    fn the_snapshot_is_what_the_layers_resolve_to_in_any_order() {
        let movable = movable();
        let [(both, low, high), (alone, _, own), ..] = movable.as_slice() else {
            panic!("CONTROL: the build lets a config state two policies");
        };
        let unstated = SessionPolicy::defaults();
        let mut tried = 0;
        for profile in PROFILES.iter().filter(|profile| profile.composes()) {
            let base = profile.over(unstated);
            let door = |stated: &mut StatedPolicies, base: &SessionPolicy| {
                assert!(stated.admit(base, both.id().as_bytes(), high.as_bytes()));
            };
            let document = |stated: &mut StatedPolicies, base: &SessionPolicy| {
                assert!(stated.admit_of_document(base, both.id().as_bytes(), low.as_bytes()));
                assert!(stated.admit_of_document(base, alone.id().as_bytes(), own.as_bytes()));
            };
            let mut last = StatedPolicies::new();
            last.start_from(&base);
            document(&mut last, &base);
            door(&mut last, &base);
            let mut first = StatedPolicies::new();
            door(&mut first, &unstated);
            document(&mut first, &unstated);
            first.start_from(&base);
            for stated in [&last, &first] {
                let snapshot = stated.over(&unstated);
                assert_eq!(
                    *snapshot,
                    resolved(Some(profile), stated),
                    "{}",
                    profile.id()
                );
                assert_eq!(both.value_in(snapshot), *high);
                assert_eq!(alone.value_in(snapshot), *own);
                assert_eq!(stated.of_doors().value_of(both.id()), Some(*high));
                assert_eq!(stated.of_doors().len(), 1);
                assert_eq!(stated.of_document().value_of(alone.id()), Some(*own));
                assert_eq!(stated.of_document().len(), 1);
            }
            tried += 1;
        }
        assert!(tried > 0, "CONTROL: a profile an open composes");
    }

    /// A config that states nothing opens under what it is handed, and one whose document is let go
    /// keeps only what its doors stated over the base it is given. Turned red by a document's value
    /// carried past the document, or by a door's let go with it.
    #[test]
    fn a_document_let_go_leaves_what_the_doors_state() {
        let movable = movable();
        let [(doors, _, high), (document, _, own), ..] = movable.as_slice() else {
            panic!("CONTROL: the build lets a config state two policies");
        };
        let unstated = SessionPolicy::defaults();
        let mut stated = StatedPolicies::new();
        assert!(core::ptr::eq(stated.over(&unstated), &unstated));
        assert!(!stated.document_states());
        assert!(stated.admit_of_document(&unstated, document.id().as_bytes(), own.as_bytes()));
        assert!(stated.admit(&unstated, doors.id().as_bytes(), high.as_bytes()));
        assert!(stated.document_states());
        stated.leave_document(&unstated);
        assert!(!stated.document_states());
        let mut expected = unstated;
        doors
            .select(&mut expected, high)
            .expect("a value the build allows");
        assert_eq!(*stated.over(&unstated), expected);
        // Let go, the document may state the policy again.
        assert!(stated.admit_of_document(&unstated, document.id().as_bytes(), own.as_bytes()));
    }

    /// A statement the build refuses writes nothing, of either layer: a policy only the build
    /// decides, a value its domain leaves out, a policy and a value the build does not have, and the
    /// document's second statement of a policy. Turned red by a statement held before it is judged.
    #[test]
    fn a_refused_statement_writes_nothing() {
        let unstated = SessionPolicy::defaults();
        let mut refused = 0;
        for entry in &POLICIES {
            for value in entry.values() {
                let admits = entry.binding() != Binding::Build && entry.domain().contains(value);
                let (policy, bytes) = (entry.id().as_bytes(), value.as_bytes());
                let (mut doors, mut document) = (StatedPolicies::new(), StatedPolicies::new());
                assert_eq!(
                    doors.admit(&unstated, policy, bytes),
                    admits,
                    "{}",
                    entry.id()
                );
                assert_eq!(document.admit_of_document(&unstated, policy, bytes), admits);
                assert_eq!(doors.of_doors().len(), usize::from(admits));
                assert_eq!(document.document_states(), admits);
                assert!(
                    !document.admit_of_document(&unstated, policy, bytes),
                    "twice"
                );
                if admits {
                    assert_eq!(entry.value_in(doors.over(&unstated)), value);
                    assert_eq!(entry.value_in(document.over(&unstated)), value);
                } else {
                    refused += 1;
                    assert!(core::ptr::eq(doors.over(&unstated), &unstated));
                    assert!(core::ptr::eq(document.over(&unstated), &unstated));
                }
            }
        }
        assert!(refused > 0, "CONTROL: the build refuses a statement");
        let mut none = StatedPolicies::new();
        for (policy, value) in [("no-such-policy", "on"), ("key-set", "ajar"), ("", "")] {
            assert!(!none.admit(&unstated, policy.as_bytes(), value.as_bytes()));
            assert!(!none.admit_of_document(&unstated, policy.as_bytes(), value.as_bytes()));
        }
        assert!(none.of_doors().is_empty() && !none.document_states());
    }

    /// The constant a profile is composed in is what a resolution of the profile alone answers, over
    /// the build's policies, each at its place of the table. Turned red by a value the constant
    /// leaves out, or by a row of another profile.
    #[test]
    fn a_profile_in_a_constant_is_its_resolution() {
        static OVER: [SessionPolicy; PROFILES.len()] =
            Profile::each_over(SessionPolicy::defaults());
        let mut moved = 0;
        for profile in PROFILES.iter().filter(|profile| profile.composes()) {
            let row = OVER.get(profile.place()).expect("a row of the table");
            assert_eq!(
                *row,
                resolved(Some(profile), &StatedPolicies::new()),
                "{}",
                profile.id()
            );
            moved += usize::from(*row != SessionPolicy::defaults());
        }
        assert!(
            moved > 0,
            "CONTROL: a profile states a value the build does not run"
        );
    }
}

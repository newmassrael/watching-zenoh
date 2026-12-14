// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The profiles a build holds, which a document names by `zext/profile`, and the checks the
//! build makes of them when it is compiled.
//!
//! [`PROFILES`](crate::policy::PROFILES) holds three kinds, in this order:
//!
//! 1. the profiles the declaration states (`[[profile]]` of `deploy/wz-config.toml`);
//! 2. one profile of each original (`zenoh-pico`, `zenoh-c`, `zenoh`), named by the original's
//!    id, which states every policy a document may state at that original's own value
//!    (`[policy.original_default]`, else the policy's `default`). A session opened under it
//!    behaves as that original whatever the build's defaults are, so this build holds it only
//!    where it can: where the build carries every policy whose own value is not its default,
//!    its domain holds every value the profile states, and every policy only the build decides
//!    is built at the original's value. Where it cannot, the profile is left out and
//!    [`OriginalProfile::departure`] says which policy it departs on and why;
//! 3. the profiles the build itself declares: `[[profile]]` rows of a file kept outside this
//!    tree, which a package that ships a library hands its build by naming the file in
//!    [`PROFILES_FILE_VARIABLE`]. The build script reads the rows (`src/profile_rows.rs`) and
//!    writes each as a profile here, with a constant check of each value it states: a policy or a
//!    limit the build does not have, a value the build's domain leaves out, a policy only the
//!    build decides, a limit no stage after the build may decide and a name another profile has
//!    each fail the build with a sentence that names the row. A build that names no file holds
//!    none, and nothing of this kind is in its image.
//!
//! A row of the file states the policies it changes and, unlike a profile of the declaration, the
//! limits a stage after the build may decide; what it leaves unstated keeps the value the session
//! starts from. Its limits are a layer of the resolution under the document's
//! (`crate::policy_document`), present only in a build whose file states one.

use crate::limit_binding::{LimitEntry, LimitIds, LimitValue};
use crate::limits::{RUNTIME_LIMITS, SESSION_LIMITS};
use crate::policy::{Original, DECLARED_PROFILES, POLICIES};
use crate::policy_binding::{Binding, LimitKind, PolicyEntry};
use crate::policy_document::{PolicySet, Profile};

/// The variable of the build's environment that names the file of the profiles the build
/// declares: an absolute path, or one from the directory of this crate. A build where it is unset
/// declares none.
pub const PROFILES_FILE_VARIABLE: &str = "WZ_SESSION_PROFILES_FILE";

/// The originals, each of which names a profile of its own.
const ORIGINALS: [Original; 3] = [Original::ZenohPico, Original::ZenohC, Original::Zenoh];

/// The value one original's own build gives one policy, whether that value is other than the
/// policy's declared default, which a build that does not carry the policy runs at, and the place
/// among the policy's values of this build's default, which a policy only the build decides runs
/// at.
#[derive(Clone, Copy, Debug)]
pub struct OwnValue {
    /// The policy's id.
    pub policy: &'static str,
    /// The id of the value the original's own build gives it.
    pub value: &'static str,
    /// Whether the value is other than the policy's declared default.
    pub departs_from_default: bool,
    /// The place of this build's default among the policy's values.
    pub built: usize,
}

impl OwnValue {
    /// `policy` at `value`, which is the policy's declared default unless `departs_from_default`,
    /// in a build whose default of it is its value at `built`.
    pub const fn new(
        policy: &'static str,
        value: &'static str,
        departs_from_default: bool,
        built: usize,
    ) -> Self {
        Self {
            policy,
            value,
            departs_from_default,
            built,
        }
    }
}

/// Why a build holds no profile of an original: the first policy, in the declaration's order,
/// whose value in that original's own build this build cannot give a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Departure {
    /// The policy's id.
    pub policy: &'static str,
    /// The id of the original's own value.
    pub value: &'static str,
    /// Why the build cannot give it.
    pub why: DepartureWhy,
}

/// Why a build cannot give a session an original's own value of a policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepartureWhy {
    /// The build does not carry the policy, and so runs at its default, which the value is not.
    NotCarried,
    /// The build's domain of the policy leaves the value out.
    OutsideDomain,
    /// Only the build decides the policy, and it was built at another value.
    BuiltOtherwise,
}

/// The profile of one original, and why this build leaves it out, where it does.
#[derive(Clone, Copy, Debug)]
pub struct OriginalProfile {
    /// The original.
    pub original: Original,
    /// The profile, named by the original's id.
    pub profile: Profile,
    /// The first policy the build cannot hold at the original's own value; `None` where the
    /// build holds the profile.
    pub departure: Option<Departure>,
}

/// The first of `own`, the value each policy has in one original's own build, that this build
/// cannot give a session, or `None` where it can give them all.
pub const fn departure(own: &[OwnValue]) -> Option<Departure> {
    departure_in(&POLICIES, own)
}

/// [`departure`] by the policies of `table`.
const fn departure_in(table: &[PolicyEntry], own: &[OwnValue]) -> Option<Departure> {
    let mut rest = own;
    while let [one, tail @ ..] = rest {
        let why = match row_of(table, one.policy) {
            None if one.departs_from_default => Some(DepartureWhy::NotCarried),
            None => None,
            Some(entry) => match entry.values().place_of(one.value) {
                None => Some(DepartureWhy::OutsideDomain),
                Some(place) => match entry.binding() {
                    Binding::Build if place != one.built => Some(DepartureWhy::BuiltOtherwise),
                    Binding::Build => None,
                    Binding::Open | Binding::Live if entry.allows(place) => None,
                    Binding::Open | Binding::Live => Some(DepartureWhy::OutsideDomain),
                },
            },
        };
        if let Some(why) = why {
            return Some(Departure {
                policy: one.policy,
                value: one.value,
                why,
            });
        }
        rest = tail;
    }
    None
}

/// The row of `table` named `policy`, or `None` where the table has no such policy.
const fn row_of<'t>(table: &'t [PolicyEntry], policy: &str) -> Option<&'t PolicyEntry> {
    let mut rows = table;
    while let [entry, rest @ ..] = rows {
        if entry.is_named(policy) {
            return Some(entry);
        }
        rows = rest;
    }
    None
}

/// How many of `originals` the build holds.
pub const fn held_count(originals: &[OriginalProfile]) -> usize {
    let mut count: usize = 0;
    let mut rest = originals;
    while let [one, tail @ ..] = rest {
        if one.departure.is_none() {
            count = count.saturating_add(1);
        }
        rest = tail;
    }
    count
}

/// A profile that names nothing: what a slot of [`joined`]'s table holds before it is written.
const NO_PROFILE: Profile = Profile {
    id: "",
    statements: PolicySet::new(),
};

/// The table of every profile the build holds: `declared`, then each of `originals` the build
/// holds, then `built`. A length other than theirs together fails the build.
pub const fn joined<const N: usize>(
    declared: &[Profile],
    originals: &[OriginalProfile],
    built: &[Profile],
) -> [Profile; N] {
    let held = declared
        .len()
        .saturating_add(held_count(originals))
        .saturating_add(built.len());
    assert!(
        held == N,
        "the table of profiles is not as long as what it holds"
    );
    let mut table = [NO_PROFILE; N];
    let mut free: &mut [Profile] = &mut table;
    free = place_each(free, declared);
    let mut rest = originals;
    while let [one, tail @ ..] = rest {
        if one.departure.is_none() {
            free = place_each(free, core::slice::from_ref(&one.profile));
        }
        rest = tail;
    }
    let _ = place_each(free, built);
    table
}

/// `from` written into the first slots of `free`, as many as it has: the slots left.
const fn place_each<'t>(mut free: &'t mut [Profile], from: &[Profile]) -> &'t mut [Profile] {
    let mut rest = from;
    while let [one, tail @ ..] = rest {
        let whole = core::mem::replace(&mut free, &mut []);
        let Some((slot, after)) = whole.split_first_mut() else {
            return &mut [];
        };
        *slot = *one;
        free = after;
        rest = tail;
    }
    free
}

/// Whether `a` and `b` are the same text, in a constant.
const fn same_text(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a, b) {
            ([], []) => return true,
            ([x, a_rest @ ..], [y, b_rest @ ..]) if *x == *y => {
                a = a_rest;
                b = b_rest;
            }
            _ => return false,
        }
    }
}

/// Whether `id` names a profile of the declaration or of an original, held by this build or
/// not: a name the profiles a build declares may not take.
pub const fn names_a_core_profile(id: &str) -> bool {
    let mut declared: &[Profile] = &DECLARED_PROFILES;
    while let [one, tail @ ..] = declared {
        if same_text(one.id, id) {
            return true;
        }
        declared = tail;
    }
    let mut originals: &[Original] = &ORIGINALS;
    while let [one, tail @ ..] = originals {
        if same_text(one.id(), id) {
            return true;
        }
        originals = tail;
    }
    false
}

/// What the build makes of one statement of a policy a profile it declares states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatementCheck {
    /// The build has the policy and its domain holds the value.
    Holds,
    /// The build has no policy of that id: none is declared, or its capability is not carried.
    NoPolicy,
    /// The policy has no value of that id.
    NoValue,
    /// Only the build decides the policy, so no profile states it.
    BuildBound,
    /// The build's domain of the policy leaves the value out.
    OutsideDomain,
}

/// What the build makes of `policy` at `value` by the policies of `table`.
pub const fn check_statement(table: &[PolicyEntry], policy: &str, value: &str) -> StatementCheck {
    let mut rest = table;
    while let [entry, tail @ ..] = rest {
        if entry.is_named(policy) {
            return match entry.values().place_of(value) {
                None => StatementCheck::NoValue,
                Some(_) if matches!(entry.binding(), Binding::Build) => StatementCheck::BuildBound,
                Some(place) if entry.allows(place) => StatementCheck::Holds,
                Some(_) => StatementCheck::OutsideDomain,
            };
        }
        rest = tail;
    }
    StatementCheck::NoPolicy
}

/// What the build makes of one statement of a limit a profile it declares states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitCheck {
    /// A stage after the build may select the value.
    Holds,
    /// No limit of that id is one a stage after the build may decide: none is declared, or only
    /// the build decides it (a capacity alone, a constant of the build).
    NoLimit,
    /// The machines of the limit's scope read the build's value, not the snapshot's.
    NotRead,
    /// A bound of `0`, which would admit nothing.
    Zero,
    /// The build's domain of the limit leaves the value out.
    OutsideDomain,
}

/// What the build makes of `limit` at `value`, a limit of a session or of a runtime: what the
/// resolution would make of it, whoever opens the session. Whether the creator that opens it holds
/// a runtime's limits the resolution judges.
pub const fn check_limit(limit: &str, value: LimitValue) -> LimitCheck {
    let mut session: &'static [LimitEntry<crate::limits::SessionLimits>] = &SESSION_LIMITS;
    while let [entry, tail @ ..] = session {
        if entry.is_named(limit) {
            return check_limit_of(entry, value);
        }
        session = tail;
    }
    let mut runtime: &'static [LimitEntry<crate::limits::RuntimeLimits>] = &RUNTIME_LIMITS;
    while let [entry, tail @ ..] = runtime {
        if entry.is_named(limit) {
            return check_limit_of(entry, value);
        }
        runtime = tail;
    }
    LimitCheck::NoLimit
}

/// [`check_limit`] of the limit `entry`.
const fn check_limit_of<S: LimitIds>(entry: &LimitEntry<S>, value: LimitValue) -> LimitCheck {
    if !entry.read_from_snapshot() {
        return LimitCheck::NotRead;
    }
    if matches!(entry.kind(), LimitKind::Bound) && matches!(value, LimitValue::Integer(0)) {
        return LimitCheck::Zero;
    }
    match entry.admits(value) {
        Ok(()) => LimitCheck::Holds,
        Err(_) => LimitCheck::OutsideDomain,
    }
}

/// The profiles the build declares, which the build script writes from the file
/// [`PROFILES_FILE_VARIABLE`] names: none where it names none.
mod built {
    include!(concat!(env!("OUT_DIR"), "/build_profiles.rs"));
}

pub use built::BUILD_PROFILES;
#[cfg(wz_profile_limits)]
pub(crate) use built::BUILD_PROFILE_LIMITS;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limit_binding::LimitValue;
    use crate::limits::{SessionLimits, CAPACITY_LIMITS};
    use crate::policy::{original_default, SessionPolicy, ORIGINAL_PROFILES, PROFILES};
    use crate::policy_binding::{
        Bound, Domain, FieldAt, Mutability, OutsideDomain, PolicyField, PolicyValue, Scope, Wire,
    };
    use crate::policy_document::{resolve_under, Origin, Overrides};

    /// A two-value policy a stage after the build decides, whose build allows only `On`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Pinned {
        Off,
        On,
    }

    impl PolicyValue for Pinned {
        const POLICY: &'static str = "test-pinned";
        const NAMES: &'static str = "test-pinned\0off\0on";
        const ALL: &'static [Self] = &[Self::Off, Self::On];
        const IDS: &'static [&'static str] = &["off", "on"];
        const DOMAIN: Domain<Self> = Domain::from_allowed(&[false, true]);
        const DEFAULT: Self = Self::On;
        const SCOPE: Scope = Scope::Session;
        const BINDING: Binding = Binding::Open;
        const MUTABILITY: Mutability = Mutability::Fixed;
        const WIRE: Wire = Wire::None;
        const BOUNDARY: Option<&'static str> = None;

        fn index(self) -> usize {
            self as usize
        }
    }

    impl PolicyField for Pinned {
        const FIELD: FieldAt = FieldAt::fixture::<Self>();

        fn select_in(_policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
            Bound::<Self, 1>::select(value).map(|_| ())
        }

        fn held_in(_policy: &SessionPolicy) -> Self {
            Self::DEFAULT
        }
    }

    /// A policy only the build decides, every value of it allowed, built at `Off`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum BuildOnly {
        Off,
        On,
    }

    impl PolicyValue for BuildOnly {
        const POLICY: &'static str = "test-build-only";
        const NAMES: &'static str = "test-build-only\0off\0on";
        const ALL: &'static [Self] = &[Self::Off, Self::On];
        const IDS: &'static [&'static str] = &["off", "on"];
        const DOMAIN: Domain<Self> = Domain::from_allowed(&[true, true]);
        const DEFAULT: Self = Self::Off;
        const SCOPE: Scope = Scope::Runtime;
        const BINDING: Binding = Binding::Build;
        const MUTABILITY: Mutability = Mutability::Fixed;
        const WIRE: Wire = Wire::None;
        const BOUNDARY: Option<&'static str> = None;

        fn index(self) -> usize {
            self as usize
        }
    }

    impl PolicyField for BuildOnly {
        const FIELD: FieldAt = FieldAt::fixture::<Self>();

        fn select_in(_policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
            Bound::<Self, 1>::select(value).map(|_| ())
        }

        fn held_in(_policy: &SessionPolicy) -> Self {
            Self::DEFAULT
        }
    }

    /// The two fixtures.
    const FIXTURES: [PolicyEntry; 2] =
        [PolicyEntry::of::<Pinned>(), PolicyEntry::of::<BuildOnly>()];
    const PINNED_BUILT: usize = Pinned::DEFAULT as usize;
    const BUILD_ONLY_BUILT: usize = BuildOnly::DEFAULT as usize;

    fn standard() -> &'static Profile {
        Profile::find("standard").expect("the declaration states the profile `standard`")
    }

    /// The value `original`'s own build gives `policy`: its own where the declaration states one
    /// apart, else the policy's default, which `standard` states.
    fn column(policy: &str, original: Original) -> Option<&'static str> {
        original_default(policy, original).or_else(|| standard().statements.value_of(policy))
    }

    #[test]
    fn a_session_opened_under_an_originals_profile_holds_that_originals_own_values() {
        let bases = [
            SessionPolicy::defaults(),
            SessionPolicy::of_original(Original::ZenohPico),
            SessionPolicy::of_original(Original::ZenohC),
            SessionPolicy::of_original(Original::Zenoh),
        ];
        let mut held = 0;
        for one in &ORIGINAL_PROFILES {
            let id = one.original.id();
            assert_eq!(one.profile.id, id);
            if let Some(departure) = one.departure {
                assert!(Profile::find(id).is_none(), "{id} departs on {departure:?}");
                continue;
            }
            held += 1;
            assert_eq!(Profile::find(id), Some(&one.profile));
            for base in bases {
                let overrides = Overrides {
                    profile: Some(id),
                    ..Overrides::default()
                };
                let resolved = match resolve_under(base, overrides) {
                    Ok(resolved) => resolved,
                    Err(refusals) => panic!("{id}: {refusals:?}"),
                };
                for entry in POLICIES.iter() {
                    let policy = entry.id();
                    if matches!(entry.binding(), Binding::Build) {
                        continue;
                    }
                    assert_eq!(
                        Some(entry.value_in(&resolved.policy)),
                        column(policy, one.original),
                        "{id}: {policy}"
                    );
                    assert_eq!(
                        resolved.provenance.origin(policy),
                        Some(Origin::Profile(id)),
                        "{id}: {policy}"
                    );
                }
                if base == SessionPolicy::defaults() {
                    assert_eq!(
                        resolved.policy,
                        SessionPolicy::of_original(one.original),
                        "{id}"
                    );
                }
            }
        }
        // The build of these tests is built at upstream's values of what only the build decides.
        assert!(held >= 1, "no original's profile is held");
    }

    #[test]
    fn a_departure_is_a_policy_the_build_cannot_give_at_the_originals_value() {
        for one in &ORIGINAL_PROFILES {
            let Some(departure) = one.departure else {
                continue;
            };
            let entry = POLICIES
                .iter()
                .find(|entry| entry.is_named(departure.policy));
            let held = column(departure.policy, one.original);
            match departure.why {
                DepartureWhy::NotCarried => assert!(entry.is_none()),
                DepartureWhy::OutsideDomain => {
                    let entry = entry.expect("a policy the build has");
                    let place = entry.values().place_of(departure.value);
                    assert!(!place.is_some_and(|place| entry.allows(place)));
                }
                DepartureWhy::BuiltOtherwise => {
                    let entry = entry.expect("a policy the build has");
                    assert!(matches!(entry.binding(), Binding::Build));
                    assert_ne!(entry.value_in(&SessionPolicy::defaults()), departure.value);
                }
            }
            if departure.why != DepartureWhy::BuiltOtherwise {
                assert_eq!(held, Some(departure.value), "{departure:?}");
            }
        }
    }

    #[test]
    fn a_departure_names_the_first_value_the_build_cannot_give_and_why() {
        let not_carried = OwnValue::new("test-not-in-build", "on", true, 0);
        let at_default = OwnValue::new("test-not-in-build", "off", false, 0);
        let outside = OwnValue::new("test-pinned", "off", true, PINNED_BUILT);
        let held = OwnValue::new("test-pinned", "on", false, PINNED_BUILT);
        let no_value = OwnValue::new("test-pinned", "sometimes", true, PINNED_BUILT);
        let built_otherwise = OwnValue::new("test-build-only", "on", true, BUILD_ONLY_BUILT);
        let built_so = OwnValue::new("test-build-only", "off", false, BUILD_ONLY_BUILT);
        let why = |own: &[OwnValue]| departure_in(&FIXTURES, own).map(|d| d.why);
        assert_eq!(why(&[not_carried]), Some(DepartureWhy::NotCarried));
        assert_eq!(why(&[at_default, held, built_so]), None);
        assert_eq!(why(&[outside]), Some(DepartureWhy::OutsideDomain));
        assert_eq!(why(&[no_value]), Some(DepartureWhy::OutsideDomain));
        assert_eq!(why(&[built_otherwise]), Some(DepartureWhy::BuiltOtherwise));
        assert_eq!(
            departure_in(&FIXTURES, &[held, built_otherwise, outside]),
            Some(Departure {
                policy: "test-build-only",
                value: "on",
                why: DepartureWhy::BuiltOtherwise,
            })
        );
        assert_eq!(departure(&[]), None);
        // The same value where the build is built at the other one.
        let built_on = OwnValue::new("test-build-only", "off", false, BuildOnly::On as usize);
        assert_eq!(why(&[built_on]), Some(DepartureWhy::BuiltOtherwise));
    }

    #[test]
    fn the_table_holds_the_declared_profiles_then_the_held_originals_then_the_built() {
        let declared = DECLARED_PROFILES.len();
        let originals = ORIGINAL_PROFILES
            .iter()
            .filter(|one| one.departure.is_none());
        assert_eq!(
            PROFILES.len(),
            declared + held_count(&ORIGINAL_PROFILES) + BUILD_PROFILES.len()
        );
        assert_eq!(PROFILES.get(..declared), Some(&DECLARED_PROFILES[..]));
        let held: [Profile; 1] = [Profile {
            id: "held",
            statements: PolicySet::new(),
        }];
        let left: [Profile; 1] = [Profile {
            id: "left",
            statements: PolicySet::new(),
        }];
        let built: [Profile; 1] = [Profile {
            id: "built",
            statements: PolicySet::new(),
        }];
        let away = Some(Departure {
            policy: "p",
            value: "v",
            why: DepartureWhy::NotCarried,
        });
        let fixtures = [
            OriginalProfile {
                original: Original::ZenohC,
                profile: left[0],
                departure: away,
            },
            OriginalProfile {
                original: Original::Zenoh,
                profile: held[0],
                departure: None,
            },
        ];
        let table: [Profile; 3] = joined(&DECLARED_PROFILES[..1], &fixtures, &built);
        assert_eq!(
            table.map(|profile| profile.id),
            ["standard", "held", "built"]
        );
        for (at, one) in originals.enumerate() {
            assert_eq!(PROFILES.get(declared + at), Some(&one.profile));
        }
    }

    #[test]
    #[should_panic(expected = "the table of profiles is not as long as what it holds")]
    fn a_table_of_another_length_than_its_profiles_is_refused() {
        let _: [Profile; 2] = joined(&DECLARED_PROFILES[..1], &[], &[]);
    }

    #[test]
    fn a_built_profile_may_not_take_a_name_of_the_cores() {
        assert!(names_a_core_profile("standard"));
        for original in ORIGINALS {
            assert!(names_a_core_profile(original.id()));
        }
        assert!(!names_a_core_profile("quiet-lantern"));
        assert!(!names_a_core_profile("zenoh-"));
    }

    #[test]
    fn a_statement_is_judged_by_the_policy_its_value_and_the_domain() {
        assert_eq!(
            check_statement(&FIXTURES, "test-pinned", "on"),
            StatementCheck::Holds
        );
        assert_eq!(
            check_statement(&FIXTURES, "test-pinned", "off"),
            StatementCheck::OutsideDomain
        );
        assert_eq!(
            check_statement(&FIXTURES, "test-pinned", "sometimes"),
            StatementCheck::NoValue
        );
        assert_eq!(
            check_statement(&FIXTURES, "test-build-only", "off"),
            StatementCheck::BuildBound
        );
        assert_eq!(
            check_statement(&FIXTURES, "test-not-in-build", "on"),
            StatementCheck::NoPolicy
        );
    }

    #[test]
    fn a_limit_is_judged_as_the_resolution_would_select_it() {
        assert_eq!(
            check_limit("TEST_NO_LIMIT", LimitValue::Integer(1)),
            LimitCheck::NoLimit
        );
        assert!(CAPACITY_LIMITS.contains("MAX_TASKS"));
        for capacity in CAPACITY_LIMITS.iter() {
            assert_eq!(
                check_limit(capacity, LimitValue::Integer(1)),
                LimitCheck::NoLimit
            );
        }
        let defaults = SessionLimits::defaults();
        let mut parameters = 0;
        for entry in SESSION_LIMITS.iter() {
            let id = entry.id();
            let value = entry.value_in(&defaults);
            if !entry.read_from_snapshot() {
                assert_eq!(check_limit(id, value), LimitCheck::NotRead, "{id}");
                continue;
            }
            if entry.kind() != LimitKind::Bound || value != LimitValue::Integer(0) {
                assert_eq!(check_limit(id, value), LimitCheck::Holds, "{id}");
            }
            if entry.kind() == LimitKind::Bound {
                assert_eq!(
                    check_limit(id, LimitValue::Integer(0)),
                    LimitCheck::Zero,
                    "{id}"
                );
            } else {
                // A parameter holds no `unbounded`.
                parameters += 1;
                assert_eq!(
                    check_limit(id, LimitValue::Unbounded),
                    LimitCheck::OutsideDomain,
                    "{id}"
                );
            }
        }
        assert!(parameters > 0);
        assert_eq!(
            check_limit("DECLARATION_SYNC_BURST_MESSAGES", LimitValue::Integer(0)),
            LimitCheck::OutsideDomain
        );
    }

    /// The value `limit`, a limit of a session, holds in `limits`, with its origin.
    #[cfg(wz_profile_limits)]
    fn session_limit(
        limits: &crate::policy_document::ResolvedLimits,
        limit: &str,
    ) -> (LimitValue, Option<Origin>) {
        let entry = SESSION_LIMITS
            .iter()
            .find(|entry| entry.id() == limit)
            .expect("a limit of a session");
        (
            entry.value_in(&limits.session),
            limits.provenance.origin(limit),
        )
    }

    #[cfg(wz_build_profiles)]
    #[test]
    fn each_profile_the_build_declares_opens_a_session_at_the_values_of_its_row() {
        use crate::policy_document::{resolve_under_into, Base};
        use crate::profile_rows::{read, Limit};

        let rows =
            read(include_str!(env!("WZ_SESSION_PROFILES_PATH"))).expect("the rows the build read");
        assert!(!rows.is_empty());
        assert_eq!(BUILD_PROFILES.len(), rows.len());
        let plain =
            resolve_under(SessionPolicy::defaults(), Overrides::default()).expect("no layer");
        assert_eq!(plain.policy, SessionPolicy::defaults());
        for (row, built) in rows.iter().zip(BUILD_PROFILES.iter()) {
            let id = row.id.as_str();
            assert_eq!(built.id, id);
            let profile =
                Profile::find(id).expect("the table holds each profile the build declares");
            assert_eq!(profile, built);
            let overrides = Overrides {
                profile: Some(id),
                ..Overrides::default()
            };
            let resolved = match resolve_under(Base::session(SessionPolicy::defaults()), overrides)
            {
                Ok(resolved) => resolved,
                Err(refusals) => panic!("{id}: {refusals:?}"),
            };
            for entry in POLICIES.iter() {
                let policy = entry.id();
                let stated = row
                    .policies
                    .iter()
                    .find(|(stated, _)| stated.as_str() == policy);
                match stated {
                    Some((_, value)) => {
                        assert_eq!(
                            entry.value_in(&resolved.policy),
                            value.as_str(),
                            "{id}: {policy}"
                        );
                        assert_eq!(
                            resolved.provenance.origin(policy),
                            Some(Origin::Profile(built.id))
                        );
                    }
                    None => {
                        assert_eq!(
                            entry.value_in(&resolved.policy),
                            entry.value_in(&SessionPolicy::defaults()),
                            "{id}: {policy}"
                        );
                        assert_eq!(
                            resolved.provenance.origin(policy),
                            Some(Origin::BuildDefault)
                        );
                    }
                }
            }
            #[cfg(wz_profile_limits)]
            for (limit, value) in &row.limits {
                let value = match *value {
                    Limit::Integer(value) => {
                        LimitValue::Integer(usize::try_from(value).expect("a word of the target"))
                    }
                    Limit::Unbounded => LimitValue::Unbounded,
                };
                assert_eq!(
                    session_limit(&resolved.limits, limit),
                    (value, Some(Origin::Profile(built.id))),
                    "{id}: {limit}"
                );
                assert!(profile
                    .limits()
                    .iter()
                    .any(|stated| stated.limit == limit.as_str() && stated.value == value));
            }
            #[cfg(not(wz_profile_limits))]
            assert!(row.limits.is_empty());
            let (mut policy, mut limits) = (SessionPolicy::defaults(), SessionLimits::defaults());
            resolve_under_into(overrides, &mut policy, &mut limits)
                .expect("what resolve_under took");
            assert_eq!((policy, limits), (resolved.policy, resolved.limits.session));
        }
    }

    /// A document's limits lie over those of the profile it names, which lie over the build's.
    #[cfg(wz_profile_limits)]
    #[test]
    fn a_documents_limit_lies_over_the_profiles() {
        use crate::policy_document::{LimitStatement, StatedLimits};

        let Some((id, limits)) = BUILD_PROFILE_LIMITS
            .iter()
            .find(|(_, limits)| !limits.is_empty())
        else {
            panic!("a build with limits in a profile has one that states one");
        };
        let first = limits.first().expect("a limit");
        let over = [LimitStatement::new(first.limit, LimitValue::Integer(1))];
        let overrides = Overrides {
            profile: Some(*id),
            limits: StatedLimits::Read(&over),
            ..Overrides::default()
        };
        let resolved =
            resolve_under(SessionPolicy::defaults(), overrides).expect("a limit in its domain");
        assert_eq!(
            session_limit(&resolved.limits, first.limit),
            (LimitValue::Integer(1), Some(Origin::Api))
        );
        let plain =
            resolve_under(SessionPolicy::defaults(), Overrides::default()).expect("no layer");
        assert_eq!(
            session_limit(&plain.limits, first.limit).1,
            Some(Origin::BuildDefault)
        );
    }
}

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
//!    behaves as that original's own build of the same capabilities whatever the build's defaults
//!    are, so this build holds it only where it can: where its domain holds every value the
//!    profile states of a policy it carries, and every policy only the build decides is built at
//!    the original's value. A policy whose capability the build does not carry is no departure:
//!    that original's own build without the capability runs it at its default as this build does
//!    (`own_build_policy_value` of `scripts/lib/wz_config.py`). Where the build cannot hold the
//!    profile, it is left out and [`OriginalProfile::departure`] says which policy it departs on
//!    and why;
//! 3. the profiles the build itself declares: `[[profile]]` rows of a file kept outside this
//!    tree, which a package that builds a library hands its build by naming the file in
//!    [`PROFILES_FILE_VARIABLE`]. The build script reads the rows (`src/profile_rows.rs`) and
//!    writes each as a profile here, with a constant check of each value it states: a policy or a
//!    limit the build does not have, a value the build's domain leaves out, a policy only the
//!    build decides, a limit no stage after the build may decide and a name another profile has
//!    each fail the build with a sentence that names the row. A build that names no file holds
//!    none, and nothing of this kind is in its image.
//!
//! A row may also state a policy for a build that has it (`[profile.when-built]`), so that one
//! file serves builds that carry different capabilities. A build that has the policy checks and
//! applies the statement as any other ([`check_when_built`]); one that does not applies nothing
//! and records the statement as not applied ([`not_built`], `Profile::unapplied`). A policy no
//! build lets a profile state, or a value the policy has in no build, fails every build.
//!
//! A row of the file states the policies it changes and, unlike a profile of the declaration, the
//! limits a stage after the build may decide; what it leaves unstated keeps the value the session
//! starts from. Its limits are a layer of the resolution under the document's
//! (`crate::policy_document`), present only in a build whose file states one.

use crate::id_order::{ids_in, place_of, IdAt};
use crate::joined_names;
use crate::limit_binding::{LimitEntry, LimitIds, LimitValue};
use crate::limits::{RUNTIME_LIMITS, SESSION_LIMITS};
use crate::policy::{Original, DECLARED_PROFILES, POLICIES, PROFILE_COUNT, PROFILE_ROWS};
use crate::policy_binding::{names_value, Binding, LimitKind, PolicyEntry};
use crate::policy_document::{PolicySet, Profile, Statement};

/// The variable of the build's environment that names the file of the profiles the build
/// declares, or a directory of such files (each whose name ends in `.toml`, read in the byte
/// order of the names): an absolute path, or one from the directory of this crate. A build where
/// it is unset declares none, and one whose files declare a profile twice is refused.
pub const PROFILES_FILE_VARIABLE: &str = "WZ_SESSION_PROFILES_FILE";

/// The originals, each of which names a profile of its own.
const ORIGINALS: [Original; 3] = [Original::ZenohPico, Original::ZenohC, Original::Zenoh];

/// The value one original's own build gives one policy, and the place among the policy's values
/// of this build's default, which a policy only the build decides runs at.
#[derive(Clone, Copy, Debug)]
pub struct OwnValue {
    /// The policy's id.
    pub policy: &'static str,
    /// The id of the value the original's own build gives it.
    pub value: &'static str,
    /// The place of this build's default among the policy's values.
    pub built: usize,
}

impl OwnValue {
    /// `policy` at `value`, in a build whose default of it is its value at `built`.
    pub const fn new(policy: &'static str, value: &'static str, built: usize) -> Self {
        Self {
            policy,
            value,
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
    /// The build's domain of the policy leaves the value out.
    OutsideDomain,
    /// Only the build decides the policy, and it was built at another value.
    BuiltOtherwise,
}

/// A profile as it is declared: a row the build is compiled from, which no image holds. What a
/// session reads is the [`Profile`] made of it ([`placed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclaredProfile {
    /// The profile's id, as a document names it.
    pub id: &'static str,
    /// The values the profile states, by the build's table ([`PolicySet::declared`]).
    pub statements: PolicySet,
}

/// The profile of one original, and why this build leaves it out, where it does.
#[derive(Clone, Copy, Debug)]
pub struct OriginalProfile {
    /// The original.
    pub original: Original,
    /// The profile, named by the original's id.
    pub profile: DeclaredProfile,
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
            // The build does not carry the policy, nor does the original's build of its capabilities.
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
const NO_PROFILE: DeclaredProfile = DeclaredProfile {
    id: "",
    statements: PolicySet::new(),
};

/// The rows of every profile the build holds: `declared`, then each of `originals` the build
/// holds, then `built`. A length other than theirs together fails the build.
pub const fn joined<const N: usize>(
    declared: &[DeclaredProfile],
    originals: &[OriginalProfile],
    built: &[DeclaredProfile],
) -> [DeclaredProfile; N] {
    let held = declared
        .len()
        .saturating_add(held_count(originals))
        .saturating_add(built.len());
    assert!(
        held == N,
        "the table of profiles is not as long as what it holds"
    );
    let mut table = [NO_PROFILE; N];
    let mut free: &mut [DeclaredProfile] = &mut table;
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

/// `from` written into the first slots of `free`, as many as it has room for: the slots left.
const fn place_each<'t>(
    free: &'t mut [DeclaredProfile],
    from: &[DeclaredProfile],
) -> &'t mut [DeclaredProfile] {
    match (from, free) {
        ([one, tail @ ..], [slot, after @ ..]) => {
            *slot = *one;
            place_each(after, tail)
        }
        (_, free) => free,
    }
}

/// The table a session reads of `rows`: each profile by its place, which its id is read by
/// (`id_at`). More rows than a place counts fail the build.
pub const fn placed<const N: usize>(rows: &[DeclaredProfile; N]) -> [Profile; N] {
    let mut table = [Profile::at(0, PolicySet::new()); N];
    let mut free: &mut [Profile] = &mut table;
    let mut rest: &[DeclaredProfile] = rows;
    let mut at: u8 = 0;
    while let ([slot, after @ ..], [one, tail @ ..]) = (free, rest) {
        assert!(at < u8::MAX, "the profiles are more than a place counts");
        *slot = Profile::at(at, one.statements);
        at = at.saturating_add(1);
        free = after;
        rest = tail;
    }
    table
}

/// The ids of `rows`, in their order.
const fn ids_of<const N: usize>(rows: &[DeclaredProfile; N]) -> [&'static str; N] {
    let mut ids = [""; N];
    let mut free: &mut [&'static str] = &mut ids;
    let mut rest: &[DeclaredProfile] = rows;
    while let ([slot, after @ ..], [one, tail @ ..]) = (free, rest) {
        *slot = one.id;
        free = after;
        rest = tail;
    }
    ids
}

/// The id of each profile of the build, in the order of its table.
const IDS: [&str; PROFILE_COUNT] = ids_of(&PROFILE_ROWS);

/// The ids as one text ([`joined_names`]).
const ID_BYTES: [u8; joined_names::text_len(&IDS)] = joined_names::text_of(&IDS);
const ID_TEXT: &str = joined_names::as_text(&ID_BYTES);

/// Where each id ends in [`ID_TEXT`].
const ID_ENDS: [u16; PROFILE_COUNT] = joined_names::ends_of(&IDS);

/// The ids of the profiles in [`ID_TEXT`].
static IDS_BY_PLACE: [IdAt; PROFILE_COUNT] = ids_in(ID_TEXT, &IDS);

/// The place in the build's table of the profile whose id is `id`.
pub(crate) fn place_of_id(id: &str) -> Option<usize> {
    place_of(ID_TEXT.as_bytes(), &IDS_BY_PLACE, id.as_bytes())
}

/// The id of the profile at `at` of the build's table; empty past the last. Out of line: one body
/// for every reader of a profile's id.
#[inline(never)]
pub(crate) const fn id_at(at: u8) -> &'static str {
    joined_names::name_at(ID_TEXT, &ID_ENDS, at as usize)
}

/// Whether `a` and `b` are the same text, in a constant.
pub(crate) const fn same_text(a: &str, b: &str) -> bool {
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
///
/// The build script writes, for each row it reads, an item of this form (`profile_rows::emit`),
/// so a row named as a profile of the core's, one the declaration states or an original's, stops
/// the build when it is compiled, naming its file and line, before `Profile::find` could take the
/// core's profile for it:
///
/// ```compile_fail,E0080
/// use wz_session_core::profile_table::names_a_core_profile;
/// const _: () = assert!(
///     !names_a_core_profile("standard"),
///     "the profile `standard` the build declares (profiles.toml, line 2): its name is a profile of the core's"
/// );
/// ```
///
/// ```compile_fail,E0080
/// use wz_session_core::profile_table::names_a_core_profile;
/// const _: () = assert!(
///     !names_a_core_profile("zenoh-pico"),
///     "the profile `zenoh-pico` the build declares (profiles.toml, line 2): its name is a profile of the core's"
/// );
/// ```
///
/// A row of a name of its own passes the same item:
///
/// ```
/// use wz_session_core::profile_table::names_a_core_profile;
/// const _: () = assert!(
///     !names_a_core_profile("quiet-lantern"),
///     "the profile `quiet-lantern` the build declares (profiles.toml, line 2): its name is a profile of the core's"
/// );
/// ```
pub const fn names_a_core_profile(id: &str) -> bool {
    let mut declared: &[DeclaredProfile] = &DECLARED_PROFILES;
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

/// What the build makes of one statement a profile it declares makes for a build that has the
/// policy (`[profile.when-built]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhenBuiltCheck {
    /// The build has the policy and its domain holds the value: the profile applies it.
    Holds,
    /// The build does not have the policy, which a build that carries its capability has, with
    /// that value: the profile applies nothing and records the statement as not applied.
    NotBuilt,
    /// No build has a policy of that id that a profile may state: none is declared, or only the
    /// build decides it.
    Undeclared,
    /// The policy has no value of that id, in this build or any other.
    NoValue,
    /// The build has the policy, and only the build decides it.
    BuildBound,
    /// The build has the policy, and its domain leaves the value out.
    OutsideDomain,
}

/// What the build makes of `policy` at `value`, stated for a build that has the policy: by the
/// policies of `table` where it has it, and else by `statable`, the names of every policy a
/// profile may state in any build (`STATABLE_POLICY_NAMES` of `crate::policy`), so that a
/// misspelt policy or value is refused in every build, not left out in silence.
pub const fn check_when_built(
    table: &[PolicyEntry],
    statable: &[&str],
    policy: &str,
    value: &str,
) -> WhenBuiltCheck {
    match check_statement(table, policy, value) {
        StatementCheck::Holds => WhenBuiltCheck::Holds,
        StatementCheck::NoValue => WhenBuiltCheck::NoValue,
        StatementCheck::BuildBound => WhenBuiltCheck::BuildBound,
        StatementCheck::OutsideDomain => WhenBuiltCheck::OutsideDomain,
        StatementCheck::NoPolicy => {
            let mut rest = statable;
            while let [names, tail @ ..] = rest {
                match names_value(names, policy, value) {
                    Some(true) => return WhenBuiltCheck::NotBuilt,
                    Some(false) => return WhenBuiltCheck::NoValue,
                    None => rest = tail,
                }
            }
            WhenBuiltCheck::Undeclared
        }
    }
}

/// How many of `statements` the build does not apply: those whose policy `table` does not have.
pub const fn not_built_count(table: &[PolicyEntry], statements: &[Statement<'_>]) -> usize {
    let mut count: usize = 0;
    let mut rest = statements;
    while let [one, tail @ ..] = rest {
        if row_of(table, one.policy).is_none() {
            count = count.saturating_add(1);
        }
        rest = tail;
    }
    count
}

/// The statements of `statements` whose policy `table` does not have, in their order: what a
/// profile the build declares records as not applied. A length other than their count fails the
/// build.
pub const fn not_built<const N: usize>(
    table: &[PolicyEntry],
    statements: &[Statement<'static>],
) -> [Statement<'static>; N] {
    assert!(
        not_built_count(table, statements) == N,
        "the statements not applied are not as many as their table holds"
    );
    let mut held = [Statement::new("", ""); N];
    let _ = place_not_built(&mut held, table, statements);
    held
}

/// Each of `from` whose policy `table` does not have, written into the first slots of `free`,
/// as many as it has room for: the slots left.
const fn place_not_built<'t>(
    free: &'t mut [Statement<'static>],
    table: &[PolicyEntry],
    from: &[Statement<'static>],
) -> &'t mut [Statement<'static>] {
    match (from, free) {
        ([one, tail @ ..], free) if row_of(table, one.policy).is_some() => {
            place_not_built(free, table, tail)
        }
        ([one, tail @ ..], [slot, after @ ..]) => {
            *slot = *one;
            place_not_built(after, table, tail)
        }
        (_, free) => free,
    }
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

/// The profiles the build declares, which the build script writes from what
/// [`PROFILES_FILE_VARIABLE`] names: none where it names nothing.
mod built {
    include!(concat!(env!("OUT_DIR"), "/build_profiles.rs"));
}

pub use built::BUILD_PROFILES;
#[cfg(wz_profile_limits)]
pub(crate) use built::BUILD_PROFILE_LIMITS;

/// The place in [`PROFILES`](crate::policy::PROFILES) of the first profile the build declares.
#[cfg(wz_profile_limits)]
pub(crate) const FIRST_BUILD_PROFILE: u8 = {
    let first = PROFILE_COUNT - BUILD_PROFILES.len();
    let mut rows: &[(&str, &[(crate::policy_document::LimitAt, LimitValue)])] =
        &BUILD_PROFILE_LIMITS;
    let mut declared: &[DeclaredProfile] = &BUILD_PROFILES;
    while let ([(id, _), rows_rest @ ..], [profile, declared_rest @ ..]) = (rows, declared) {
        assert!(
            same_text(id, profile.id),
            "a row of limits is another profile's"
        );
        rows = rows_rest;
        declared = declared_rest;
    }
    assert!(
        rows.is_empty() && declared.is_empty(),
        "a profile the build declares has no row of limits"
    );
    assert!(first <= u8::MAX as usize, "a place a byte holds");
    first as u8
};
#[cfg(wz_profile_when_built)]
pub(crate) use built::BUILD_PROFILE_UNAPPLIED;

/// `policy` with each policy whose default the owner ruled apart from zenoh-pico's
/// (`owner_default` in deploy/wz-config.toml) at zenoh-pico's own value: what a session opened under
/// the profile `zenoh-pico` holds, where its ABI opens at the defaults.
#[cfg(test)]
pub(crate) fn at_zenoh_picos_own(
    mut policy: crate::policy::SessionPolicy,
) -> crate::policy::SessionPolicy {
    use crate::policy::{HeldPublishDrop, KeepAlivePace, LeaseBesideRead, TxHeldWait};
    policy
        .select_keep_alive_pace(KeepAlivePace::Tick)
        .expect("a build that holds the profile holds its pace");
    policy
        .select_held_publish_drop(HeldPublishDrop::EveryFace)
        .expect("a build that holds the profile holds its drop");
    policy
        .select_lease_beside_read(LeaseBesideRead::Off)
        .expect("a build that holds the profile holds its one executor");
    policy
        .select_tx_held_wait(TxHeldWait::Off)
        .expect("a build that holds the profile holds its drop at once");
    policy
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limit_binding::LimitValue;
    use crate::limits::{SessionLimits, CAPACITY_LIMITS};
    use crate::policy::{
        original_default, HeldPublishDrop, KeepAlivePace, LeaseBesideRead, SessionPolicy,
        TxHeldWait, ORIGINAL_PROFILES, PROFILES, STATABLE_POLICY_NAMES,
    };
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
        const NAMES: &'static str = "test-pinned\x03off\x02on";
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
        const NAMES: &'static str = "test-build-only\x03off\x02on";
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
    /// apart, else the policy's default, which `standard` states. The policies of
    /// `owner_default` in deploy/wz-config.toml are those whose default is not zenoh-pico's own
    /// value, which a session that states nothing does not open at.
    fn column(policy: &str, original: Original) -> Option<&'static str> {
        if original == Original::ZenohPico {
            let own = [
                (HeldPublishDrop::POLICY, HeldPublishDrop::EveryFace.id()),
                (KeepAlivePace::POLICY, KeepAlivePace::Tick.id()),
                (LeaseBesideRead::POLICY, LeaseBesideRead::Off.id()),
                (TxHeldWait::POLICY, TxHeldWait::Off.id()),
            ];
            if let Some((_, value)) = own.iter().find(|(id, _)| *id == policy) {
                return Some(*value);
            }
        }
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
            assert_eq!(
                Profile::find(id).map(|held| (held.id(), held.statements)),
                Some((id, one.profile.statements))
            );
            for base in bases {
                let overrides = Overrides {
                    profile: Profile::find(id),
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
                    let mut opened = SessionPolicy::of_original(one.original);
                    if one.original == Original::ZenohPico {
                        opened = at_zenoh_picos_own(opened);
                    }
                    assert_eq!(resolved.policy, opened, "{id}");
                }
            }
        }
        // The build of these tests is built at upstream's value of each policy only the build
        // decides, and its domains hold every value.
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
            if departure.why == DepartureWhy::OutsideDomain {
                assert_eq!(held, Some(departure.value), "{departure:?}");
            }
        }
    }

    #[test]
    fn a_departure_names_the_first_value_the_build_cannot_give_and_why() {
        let not_carried = OwnValue::new("test-not-in-build", "on", 0);
        let outside = OwnValue::new("test-pinned", "off", PINNED_BUILT);
        let held = OwnValue::new("test-pinned", "on", PINNED_BUILT);
        let no_value = OwnValue::new("test-pinned", "sometimes", PINNED_BUILT);
        let built_otherwise = OwnValue::new("test-build-only", "on", BUILD_ONLY_BUILT);
        let built_so = OwnValue::new("test-build-only", "off", BUILD_ONLY_BUILT);
        let why = |own: &[OwnValue]| departure_in(&FIXTURES, own).map(|d| d.why);
        assert_eq!(why(&[not_carried, held, built_so]), None);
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
        let built_on = OwnValue::new("test-build-only", "off", BuildOnly::On as usize);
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
        assert_eq!(PROFILE_ROWS.get(..declared), Some(&DECLARED_PROFILES[..]));
        let held: [DeclaredProfile; 1] = [DeclaredProfile {
            id: "held",
            statements: PolicySet::new(),
        }];
        let left: [DeclaredProfile; 1] = [DeclaredProfile {
            id: "left",
            statements: PolicySet::new(),
        }];
        let built: [DeclaredProfile; 1] = [DeclaredProfile {
            id: "built",
            statements: PolicySet::new(),
        }];
        let away = Some(Departure {
            policy: "p",
            value: "v",
            why: DepartureWhy::OutsideDomain,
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
        let table: [DeclaredProfile; 3] = joined(&DECLARED_PROFILES[..1], &fixtures, &built);
        assert_eq!(
            table.map(|profile| profile.id),
            ["standard", "held", "built"]
        );
        for (at, one) in originals.enumerate() {
            assert_eq!(PROFILE_ROWS.get(declared + at), Some(&one.profile));
        }
    }

    /// Each profile a session reads is the row declared at its place, by its id and its values, and
    /// a place past the last has no id. Turned red by a place counted from another start, or by an
    /// id cut at another profile's end.
    #[test]
    fn each_profile_of_the_table_is_the_row_declared_at_its_place() {
        assert_eq!(PROFILES.len(), PROFILE_ROWS.len());
        for (held, row) in PROFILES.iter().zip(&PROFILE_ROWS) {
            assert_eq!(held.id(), row.id);
            assert_eq!(held.statements, row.statements, "{}", row.id);
        }
        let last = u8::try_from(PROFILES.len()).expect("a place counts the profiles");
        assert_eq!(id_at(last), "");
    }

    #[test]
    #[should_panic(expected = "the table of profiles is not as long as what it holds")]
    fn a_table_of_another_length_than_its_profiles_is_refused() {
        let _: [DeclaredProfile; 2] = joined(&DECLARED_PROFILES[..1], &[], &[]);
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

    /// The names of every policy a profile may state in any build, as the fixtures see them:
    /// `test-pinned`, which the fixtures' build has, and `test-not-in-build`, which it does not;
    /// not `test-build-only`, which only the build decides.
    const STATABLE_FIXTURES: [&str; 2] = [Pinned::NAMES, "test-not-in-build\x03off\x02on"];

    /// The policy `names` is of and its values, as [`PolicyValue::NAMES`] spells them: each value
    /// after a byte of its length, which no id is spelt in.
    fn spelt(names: &'static str) -> (&'static str, std::vec::Vec<&'static str>) {
        let from = names.find(|c: char| c.is_ascii_control());
        let (policy, mut rest) = names.split_at(from.expect("a policy has a value"));
        let mut values = std::vec::Vec::new();
        while let Some(&len) = rest.as_bytes().first() {
            let (value, after) = rest[1..].split_at(usize::from(len));
            values.push(value);
            rest = after;
        }
        (policy, values)
    }

    /// Each policy of `STATABLE_POLICY_NAMES` the build does not have, with its values.
    fn left_out_of_the_build() -> impl Iterator<Item = (&'static str, std::vec::Vec<&'static str>)>
    {
        STATABLE_POLICY_NAMES
            .into_iter()
            .map(spelt)
            .filter(|(policy, _)| !POLICIES.iter().any(|entry| entry.is_named(policy)))
    }

    /// A statement for a build that has its policy is applied where the build has it, as one of
    /// `[profile.policies]` is. Turned red by the arm of `check_when_built` that reads
    /// `StatementCheck::Holds`, or by `not_built_count` counting a policy the table has.
    #[test]
    fn a_when_built_statement_of_a_policy_the_build_has_is_applied() {
        assert_eq!(
            check_when_built(&FIXTURES, &STATABLE_FIXTURES, "test-pinned", "on"),
            WhenBuiltCheck::Holds
        );
        let pinned = Statement::new("test-pinned", "on");
        assert_eq!(not_built_count(&FIXTURES, &[pinned]), 0);
        let none: [Statement<'static>; 0] = not_built(&FIXTURES, &[pinned]);
        assert!(none.is_empty());
        let mut applied = 0;
        for entry in POLICIES.iter() {
            if matches!(entry.binding(), Binding::Build) {
                continue;
            }
            let id = entry.id();
            let value = entry
                .domain()
                .iter()
                .next()
                .expect("a domain holds a value");
            let statement = Statement::new(id, value);
            assert_eq!(
                check_when_built(&POLICIES, &STATABLE_POLICY_NAMES, id, value),
                WhenBuiltCheck::Holds,
                "{id}"
            );
            assert_eq!(not_built_count(&POLICIES, &[statement]), 0, "{id}");
            assert_eq!(
                PolicySet::declared(&[statement]).value_of(id),
                Some(value),
                "{id}"
            );
            applied += 1;
        }
        assert!(applied > 0);
    }

    /// A statement for a build that has its policy, made to a build that does not, applies
    /// nothing and is recorded as not applied, in the order of the row. Turned red by the arm of
    /// `check_when_built` that answers `NotBuilt`, or by `place_not_built` keeping a statement
    /// whose policy the table has or dropping one it does not have.
    #[test]
    fn a_when_built_statement_of_a_policy_the_build_lacks_is_recorded_not_applied() {
        assert_eq!(
            check_when_built(&FIXTURES, &STATABLE_FIXTURES, "test-not-in-build", "on"),
            WhenBuiltCheck::NotBuilt
        );
        let pinned = Statement::new("test-pinned", "on");
        let missing = Statement::new("test-not-in-build", "on");
        let other = Statement::new("test-not-in-build", "off");
        assert_eq!(not_built_count(&FIXTURES, &[pinned, missing, other]), 2);
        let recorded: [Statement<'static>; 2] = not_built(&FIXTURES, &[missing, pinned, other]);
        assert_eq!(recorded, [missing, other]);
        let mut left_out = 0;
        for (policy, values) in left_out_of_the_build() {
            for value in values {
                assert_eq!(
                    check_when_built(&POLICIES, &STATABLE_POLICY_NAMES, policy, value),
                    WhenBuiltCheck::NotBuilt,
                    "{policy}"
                );
                let statement = Statement::new(policy, value);
                assert!(PolicySet::declared(&[statement]).is_empty(), "{policy}");
                assert_eq!(not_built_count(&POLICIES, &[statement]), 1, "{policy}");
            }
            left_out += 1;
        }
        // Each policy a profile may state is one the build applies or one it records.
        let built = POLICIES
            .iter()
            .filter(|entry| !matches!(entry.binding(), Binding::Build))
            .count();
        assert_eq!(built + left_out, STATABLE_POLICY_NAMES.len());
    }

    /// The same statement made in `[profile.policies]` is refused where the build lacks the
    /// policy: the mark alone lets it be recorded rather than refused. Turned red by
    /// `check_statement` answering anything but `NoPolicy` for a policy the table does not have.
    #[test]
    fn without_the_when_built_mark_the_same_statement_is_refused() {
        assert_eq!(
            check_statement(&FIXTURES, "test-not-in-build", "on"),
            StatementCheck::NoPolicy
        );
        assert_eq!(
            check_when_built(&FIXTURES, &STATABLE_FIXTURES, "test-not-in-build", "on"),
            WhenBuiltCheck::NotBuilt
        );
        for (policy, values) in left_out_of_the_build() {
            for value in values {
                assert_eq!(
                    check_statement(&POLICIES, policy, value),
                    StatementCheck::NoPolicy,
                    "{policy}"
                );
            }
        }
    }

    /// A statement for a build that has its policy names a policy some build lets a profile
    /// state, or it is refused in every build: a misspelt name is not left out in silence. Turned
    /// red by `check_when_built` answering anything but `Undeclared` once no name of `statable`
    /// is the policy's.
    #[test]
    fn a_when_built_statement_of_a_policy_no_build_has_is_refused() {
        assert_eq!(
            check_when_built(&FIXTURES, &STATABLE_FIXTURES, "test-nowhere", "on"),
            WhenBuiltCheck::Undeclared
        );
        // Only the build decides it, so a profile states it in no build, with it or without it.
        assert_eq!(
            check_when_built(&FIXTURES[..1], &STATABLE_FIXTURES, "test-build-only", "off"),
            WhenBuiltCheck::Undeclared
        );
        assert_eq!(
            check_when_built(&POLICIES, &STATABLE_POLICY_NAMES, "no-such-policy", "on"),
            WhenBuiltCheck::Undeclared
        );
        // A name that starts as a declared one does is still another name.
        let (first, _) = spelt(STATABLE_POLICY_NAMES[0]);
        let longer = std::format!("{first}-x");
        assert_eq!(
            check_when_built(&POLICIES, &STATABLE_POLICY_NAMES, &longer, "on"),
            WhenBuiltCheck::Undeclared
        );
    }

    /// A value the policy has in no build is refused with the mark, the build having the policy
    /// or not; a value the build's domain leaves out, or a policy only the build decides, is
    /// refused where the build has it. Turned red by the `Some(false)` arm of `check_when_built`,
    /// or by an arm that reads `NoValue`, `OutsideDomain` or `BuildBound` as applied.
    #[test]
    fn a_when_built_value_outside_the_policys_values_is_refused() {
        for (policy, value, check) in [
            ("test-not-in-build", "sometimes", WhenBuiltCheck::NoValue),
            ("test-pinned", "sometimes", WhenBuiltCheck::NoValue),
            ("test-pinned", "off", WhenBuiltCheck::OutsideDomain),
            ("test-build-only", "on", WhenBuiltCheck::BuildBound),
        ] {
            assert_eq!(
                check_when_built(&FIXTURES, &STATABLE_FIXTURES, policy, value),
                check,
                "{policy} {value}"
            );
        }
        for names in STATABLE_POLICY_NAMES {
            let (policy, _) = spelt(names);
            assert_eq!(
                check_when_built(&POLICIES, &STATABLE_POLICY_NAMES, policy, "no-such-value"),
                WhenBuiltCheck::NoValue,
                "{policy}"
            );
        }
    }

    #[test]
    #[should_panic(expected = "the statements not applied are not as many as their table holds")]
    fn a_when_built_table_of_another_length_than_its_statements_is_refused() {
        let _: [Statement<'static>; 1] =
            not_built(&FIXTURES, &[Statement::new("test-pinned", "on")]);
    }

    /// A profile of the core states nothing for a build that has the policy, and records nothing
    /// as not applied. Turned red by `Profile::unapplied` answering a statement of another
    /// profile.
    #[test]
    fn a_core_profile_records_no_when_built_statement_as_not_applied() {
        for profile in PROFILES.iter() {
            if BUILD_PROFILES.iter().any(|built| built.id == profile.id()) {
                continue;
            }
            assert!(profile.unapplied().is_empty(), "{}", profile.id());
        }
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
        use crate::policy_document::{resolve_layers_into, Base, DocumentLayers};
        use crate::profile_rows::{read, Limit, Row};

        let rows: std::vec::Vec<Row> = super::built::BUILD_PROFILE_TEXTS
            .iter()
            .flat_map(|text| read(text).expect("the rows the build read"))
            .collect();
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
            assert_eq!(profile.statements, built.statements);
            let overrides = Overrides {
                profile: Some(profile),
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
                    .chain(&row.when_built)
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
                    .any(|stated| stated.limit == limit.as_str() && stated.value == value));
            }
            #[cfg(not(wz_profile_limits))]
            assert!(row.limits.is_empty());
            let mut unapplied = profile.unapplied().iter();
            for (policy, value) in &row.when_built {
                if !POLICIES.iter().any(|entry| entry.is_named(policy)) {
                    assert_eq!(
                        unapplied.next(),
                        Some(&Statement::new(policy.as_str(), value.as_str())),
                        "{id}: {policy}"
                    );
                }
            }
            assert_eq!(unapplied.next(), None, "{id}");
            let (mut policy, mut limits) = (SessionPolicy::defaults(), SessionLimits::defaults());
            resolve_layers_into(
                DocumentLayers::default(),
                overrides,
                &mut policy,
                &mut limits,
                None,
            )
            .expect("what resolve_under took");
            assert_eq!((policy, limits), (resolved.policy, resolved.limits.session));
        }
    }

    /// A session of a profile that states the two waits for a full link has them in its queue, and one
    /// that names no profile the build's. Turned red by a wait only the build decides, which no build
    /// that declares the profile compiles with, or by a queue that reads the build's past its session's.
    #[cfg(wz_profile_limits)]
    #[test]
    fn the_waits_a_profile_states_are_those_of_its_sessions_queue() {
        use crate::session_init_params::{TxQueueConf, WAIT_BEFORE_CLOSE_US, WAIT_BEFORE_DROP_US};

        let waits_under = |overrides| {
            let resolved =
                resolve_under(SessionPolicy::defaults(), overrides).expect("the build's profile");
            let queue = TxQueueConf::of_snapshot(&resolved.policy, &resolved.limits.session);
            (queue.wait_before_drop_us, queue.wait_before_close_us)
        };
        let mut found = 0;
        for (id, _) in BUILD_PROFILE_LIMITS {
            let profile = Profile::find(id).expect("a profile the build declares");
            let stated = |limit| {
                profile
                    .limits()
                    .find(|stated| stated.limit == limit)
                    .map(|stated| match stated.value {
                        LimitValue::Integer(value) => value as u64,
                        LimitValue::Unbounded => panic!("{id}: {limit} has no bound"),
                    })
            };
            let (Some(drop_us), Some(close_us)) = (
                stated("WAIT_BEFORE_DROP_US"),
                stated("WAIT_BEFORE_CLOSE_US"),
            ) else {
                continue;
            };
            found += 1;
            assert_ne!(
                (drop_us, close_us),
                (WAIT_BEFORE_DROP_US, WAIT_BEFORE_CLOSE_US)
            );
            assert_eq!(
                waits_under(Overrides {
                    profile: Some(profile),
                    ..Overrides::default()
                }),
                (drop_us, close_us),
                "{id}"
            );
        }
        assert_ne!(
            found, 0,
            "CONTROL: a profile of the build states both waits"
        );
        assert_eq!(
            waits_under(Overrides::default()),
            (WAIT_BEFORE_DROP_US, WAIT_BEFORE_CLOSE_US)
        );
    }

    /// A document's limits lie over those of the profile it names, which lie over the build's.
    #[cfg(wz_profile_limits)]
    #[test]
    fn a_documents_limit_lies_over_the_profiles() {
        use crate::policy_document::{LimitStatement, StatedLimits};

        let Some((id, first)) = BUILD_PROFILE_LIMITS
            .iter()
            .find_map(|(id, _)| Some((*id, Profile::find(id)?.limits().next()?)))
        else {
            panic!("a build with limits in a profile has one that states one");
        };
        let over = [LimitStatement::new(first.limit, LimitValue::Integer(1))];
        let overrides = Overrides {
            profile: Profile::find(id),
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

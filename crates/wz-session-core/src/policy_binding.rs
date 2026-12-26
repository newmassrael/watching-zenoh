// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where the value of a policy or a limit is decided, and the types that carry a policy's value
//! from the build to the stage that selects it.
//!
//! # Domain and selection
//!
//! The build narrows each policy to its domain, the set of values a later stage may select: one
//! `WZ_POLICY_<NAME>_ALLOWS_<VALUE>` per value, `on` allowing the value and `off` leaving it out.
//! A value the build does not name is allowed on a target with an operating system in a build
//! where something selects a policy after it (the `policy-selection` feature), and otherwise only
//! when it is the build's default (`WZ_POLICY_DOMAINS`, `full` or `defaults`, forces either
//! rule; [`Domain::from_stated`]). The value `package`, the answer of the package's crate a build
//! links, is allowed only where the build asks for it ([`Domain::only_if_asked`]), and a build that
//! allows it and links no crate that answers does not compile ([`package_answers`]). The build's
//! default (`WZ_POLICY_<NAME>`) is always inside the domain; a build whose domain leaves it out does
//! not compile. The open (or, for a policy bound `live`, a running session) then selects one value
//! inside the domain with [`Bound::select`].
//!
//! A policy whose domain is one value is a constant of the build: [`Bound::get`] returns it
//! without reading the selected value, decided in a `const` block so the branch that would read it
//! is not compiled into the build, and a [`Bound`] of it holds no byte ([`PolicyValue::HELD`]).
//!
//! # What is generated
//!
//! Each policy's value type implements [`PolicyValue`] in the generated `policy_generated.rs`, and
//! each limit's [`LimitBinding`] is a constant of the generated `caps_binding_generated.rs`
//! (`crate::caps::binding`). The types here are written by hand, so the generator emits only one
//! row per policy and per limit. Each policy's value type also implements [`PolicyField`], and the
//! generated `POLICIES` holds its [`PolicyEntry`], the row a reader that names the policy by its id
//! (the open-stage document, `crate::policy_document`) dispatches on. A limit's value, its domain
//! and its snapshot are `crate::limit_binding`'s. The words of [`Scope`], [`Binding`],
//! [`Mutability`], [`Wire`], [`Storage`], [`LimitKind`] and [`Driven`] are the declaration's
//! (`deploy/wz-config.toml`, "Where a value is bound"), and `scripts/lib/wz_config.py --check`
//! holds the variants here to them.

use core::fmt;
use core::marker::PhantomData;

use crate::id_order::{halve, IdOrder};
use crate::policy::{SessionPolicy, SnapshotField};

/// What holds one value of a policy or a limit. Each scope lies inside the one before it, except
/// that a link and an entity are both inside a session and neither inside the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// One node and everything it opens.
    Runtime,
    /// One session of a node, with one peer or one group.
    Session,
    /// One link of a session.
    Link,
    /// One declared publisher, subscriber, queryable, querier or token of a session.
    Entity,
    /// One call or one message.
    Message,
}

impl Scope {
    /// The scope as the declaration spells it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Runtime => "runtime",
            Self::Session => "session",
            Self::Link => "link",
            Self::Entity => "entity",
            Self::Message => "message",
        }
    }
}

/// The latest stage a value may be decided at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Binding {
    /// When the image or library is compiled.
    Build,
    /// When the thing its scope names is opened; the value then holds for its life.
    Open,
    /// Any moment while it runs.
    Live,
}

impl Binding {
    /// The stage as the declaration spells it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Open => "open",
            Self::Live => "live",
        }
    }
}

/// Whether a policy's value may change once it was first decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mutability {
    /// It may not; every value bound at the build or the open is fixed.
    Fixed,
    /// It may, taking effect only at the moment [`PolicyValue::BOUNDARY`] names.
    Quiescent,
    /// It may, taking effect at its next use.
    Hot,
}

impl Mutability {
    /// The mutability as the declaration spells it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Quiescent => "quiescent",
            Self::Hot => "hot",
        }
    }
}

/// What a peer sees when a value changes within its range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wire {
    /// The bytes a peer receives are the same.
    None,
    /// The same bytes, sent at other moments or in other turns.
    Timing,
    /// Other bytes, which a peer reads without having agreed to them.
    Visible,
    /// The value is exchanged with the peer when the session opens, and both ends adopt what they
    /// agree on.
    Negotiated,
}

impl Wire {
    /// The word as the declaration spells it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Timing => "timing",
            Self::Visible => "visible",
            Self::Negotiated => "negotiated",
        }
    }
}

/// What a limit does to storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Storage {
    /// It sizes storage, so no storage profile decides it while running.
    Capacity,
    /// It bounds storage that is already there, so no storage profile fixes it at the build.
    Quota,
    /// The capacity of the fixed storage profile and a quota of the heap storage profile.
    Both,
    /// A number the code runs with that sizes no storage and only the build decides, so no
    /// storage profile decides it at the open or while running, and nothing it reserves is counted
    /// by it.
    BuildConstant,
}

impl Storage {
    /// The word as the declaration spells it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Capacity => "capacity",
            Self::Quota => "quota",
            Self::Both => "both",
            Self::BuildConstant => "build-constant",
        }
    }
}

/// What a limit's value is to the code that reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LimitKind {
    /// A count or a size past which something is refused, which a build with no capacity of it
    /// may leave unbounded.
    Bound,
    /// A number the code runs with, inside a declared range, and never unbounded.
    Parameter,
}

impl LimitKind {
    /// The kind as the declaration spells it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Bound => "bound",
            Self::Parameter => "parameter",
        }
    }
}

/// Who makes the table a bound limits grow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Driven {
    /// The program's own calls on this node: its declarations, its queries, what it hands in.
    Local,
    /// A peer's messages: its declarations, its queries, its interests, its fragments.
    Remote,
}

impl Driven {
    /// The word as the declaration spells it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
        }
    }
}

/// Where a limit is bound, as the declaration states it. The limit's value is the constant of the
/// same name in [`crate::caps`]; this is what may decide it, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitBinding {
    /// A bound or a parameter.
    pub kind: LimitKind,
    /// Who makes the table a bound limits grow; `None` for a parameter.
    pub driven: Option<Driven>,
    /// The values the code holds, `(least, most)`: a parameter's range, or `(0, most)` for a bound
    /// whose code holds its count in a narrower type; `None` for a bound limited by nothing else.
    pub range: Option<(usize, usize)>,
    /// Whether it sizes storage, bounds storage already there, or both.
    pub storage: Storage,
    /// The scopes that each hold one value, widest first.
    pub scope: &'static [Scope],
    /// The latest stage the heap storage profile decides it at, or `None` where that profile
    /// does not read it.
    pub binding_heap: Option<Binding>,
    /// The latest stage the fixed storage profile decides it at, or `None` where that profile
    /// does not read it.
    pub binding_fixed: Option<Binding>,
    /// What a peer sees when the value changes within its range.
    pub wire: Wire,
}

/// The most values one policy may have: a [`Domain`] holds one bit per value.
pub const MAX_VALUES: usize = 32;

/// The values of one policy a build allows: a set over the positions of [`PolicyValue::ALL`].
pub struct Domain<T> {
    bits: u32,
    _values: PhantomData<fn() -> T>,
}

// Written out rather than derived: a derive would ask `T` for each trait, and a domain is a set of
// bits whatever its value type is.
impl<T> Clone for Domain<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Domain<T> {}

impl<T> PartialEq for Domain<T> {
    fn eq(&self, other: &Self) -> bool {
        self.bits == other.bits
    }
}

impl<T> Eq for Domain<T> {}

impl<T> fmt::Debug for Domain<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Domain").field("bits", &self.bits).finish()
    }
}

impl<T: PolicyValue> Domain<T> {
    /// Every value of the policy.
    pub const fn full() -> Self {
        let count = T::ALL.len();
        assert!(
            count <= MAX_VALUES,
            "a policy has more values than a domain holds"
        );
        let bits = if count == MAX_VALUES {
            u32::MAX
        } else {
            // At least one, since `count` is below the width of a `u32`.
            (1u32 << count).saturating_sub(1)
        };
        Self::with_bits(bits)
    }

    /// The values whose entry in `allowed` is true, `allowed` having one entry per value in the
    /// order of [`PolicyValue::ALL`].
    pub const fn from_allowed(allowed: &[bool]) -> Self {
        assert!(
            allowed.len() == T::ALL.len(),
            "a domain states one entry per value of its policy"
        );
        assert!(
            allowed.len() <= MAX_VALUES,
            "a policy has more values than a domain holds"
        );
        let mut bits = 0u32;
        let mut bit = 1u32;
        let mut rest = allowed;
        while let [allow, tail @ ..] = rest {
            if *allow {
                bits |= bit;
            }
            bit <<= 1;
            rest = tail;
        }
        Self::with_bits(bits)
    }

    /// The domain a build states: `stated` holds each value's `WZ_POLICY_<NAME>_ALLOWS_<VALUE>`
    /// in the order of [`PolicyValue::ALL`], `on` allowing the value and `off` leaving it out.
    /// A value the build does not state is allowed unless `defaults_only`
    /// ([`crate::policy::policy_defaults_only`]), and then only when it is the build's default,
    /// at `default_index`. A stated word that is neither `on` nor `off` stops the build that
    /// evaluates the domain in a constant, as the generated module does for every policy.
    pub const fn from_stated(
        stated: &[Option<&str>],
        default_index: usize,
        defaults_only: bool,
    ) -> Self {
        assert!(
            stated.len() == T::ALL.len(),
            "a domain states one entry per value of its policy"
        );
        assert!(
            stated.len() <= MAX_VALUES,
            "a policy has more values than a domain holds"
        );
        let mut bits = 0u32;
        let mut bit = 1u32;
        let mut index = 0usize;
        let mut rest = stated;
        while let [value, tail @ ..] = rest {
            let unstated = !defaults_only || index == default_index;
            let allowed = crate::policy::policy_allows(*value, unstated);
            assert!(
                allowed.is_some(),
                "a WZ_POLICY_*_ALLOWS_* value is neither `on` nor `off`"
            );
            if matches!(allowed, Some(true)) {
                bits |= bit;
            }
            bit <<= 1;
            index = index.saturating_add(1);
            rest = tail;
        }
        Self::with_bits(bits)
    }

    /// The domain a build states of a policy that turns on what a capability's code carries:
    /// [`Self::from_stated`] where the build carries it (`carried`, the session core's
    /// `carries-<capability>` feature), and otherwise the first value alone, upstream's (a bool's
    /// `off`), since no other value has code to run. A build that does not carry the code and
    /// states an allowance `on` of another value is refused, as is one whose default is another
    /// value: the generated module's check of the default finds it outside the domain.
    pub const fn from_stated_carried(
        stated: &[Option<&str>],
        default_index: usize,
        defaults_only: bool,
        carried: bool,
    ) -> Self {
        let domain = Self::from_stated(stated, default_index, defaults_only);
        if carried {
            return domain;
        }
        if let [_, others @ ..] = stated {
            let mut rest = others;
            while let [value, tail @ ..] = rest {
                assert!(
                    !matches!(crate::policy::policy_allows(*value, false), Some(true)),
                    "a WZ_POLICY_*_ALLOWS_* allows a value of a capability not in the build"
                );
                rest = tail;
            }
        }
        Self::with_bits(domain.bits & 1)
    }

    /// This domain with the value at `index` added where `kept` and the build leaves its allowance
    /// unstated (`stated`, its `WZ_POLICY_<NAME>_ALLOWS_<VALUE>`): the own value of an original
    /// whose ABI the build serves (the session core's `original-<original>` feature), which a build
    /// that keeps only its defaults keeps beside them, so the sessions that ABI opens run it
    /// ([`SessionPolicy::of_original`](crate::policy::SessionPolicy::of_original)). An allowance the
    /// build states is its own word, `on` or `off`, and holds.
    pub const fn keeping(self, stated: Option<&str>, index: usize, kept: bool) -> Self {
        if kept && stated.is_none() && index < MAX_VALUES {
            Self::with_bits(self.bits | (1u32 << index))
        } else {
            self
        }
    }

    /// This domain without the value at `index` where the build neither asks for it (`stated`, its
    /// `WZ_POLICY_<NAME>_ALLOWS_<VALUE>`) nor has it as its default, at `default_index`: the rule of
    /// the value `package`, whatever the target and whatever `WZ_POLICY_DOMAINS` states, since a
    /// build that links no package's crate has no answer for a session to take.
    pub const fn only_if_asked(
        self,
        stated: Option<&str>,
        index: usize,
        default_index: usize,
    ) -> Self {
        if stated.is_none() && index != default_index && index < MAX_VALUES {
            Self::with_bits(self.bits & !(1u32 << index))
        } else {
            self
        }
    }

    const fn with_bits(bits: u32) -> Self {
        Self {
            bits,
            _values: PhantomData,
        }
    }

    /// Whether the value at `index` of [`PolicyValue::ALL`] is allowed; false past the last value.
    pub const fn contains_index(self, index: usize) -> bool {
        index < MAX_VALUES && (self.bits & (1u32 << index)) != 0
    }

    /// Whether `value` is allowed.
    pub fn contains(self, value: T) -> bool {
        self.contains_index(value.index())
    }

    /// How many values are allowed.
    pub const fn len(self) -> usize {
        self.bits.count_ones() as usize
    }

    /// Whether no value is allowed. A domain a build states always holds its default, so only a
    /// domain made by hand is empty.
    pub const fn is_empty(self) -> bool {
        self.bits == 0
    }

    /// Whether exactly one value is allowed, which makes the policy a constant of the build.
    pub const fn is_singleton(self) -> bool {
        self.bits.count_ones() == 1
    }

    /// How many values a holder of the policy keeps: none where the domain is one value, whose
    /// value is then the build's default, and one otherwise. The length of a [`Bound`]'s store.
    pub const fn held(self) -> usize {
        if self.is_singleton() {
            0
        } else {
            1
        }
    }

    /// The one value allowed, when the domain is a singleton.
    pub const fn only(self) -> Option<T> {
        if !self.is_singleton() {
            return None;
        }
        // The one bit's place, walked to in the values: a domain has a bit for each value only.
        let mut skip = self.bits.trailing_zeros();
        let mut rest = T::ALL;
        while let [value, tail @ ..] = rest {
            if skip == 0 {
                return Some(*value);
            }
            skip = skip.saturating_sub(1);
            rest = tail;
        }
        None
    }
}

/// The value type of one policy: its values, the domain the build allows, the build's default,
/// and where the policy is bound. The generated module implements it for every policy's value
/// type; a bool policy's is a two-value enum of its own, `Off` and `On`.
pub trait PolicyValue: Copy + Eq + 'static {
    /// The policy's id, as the declaration spells it.
    const POLICY: &'static str;
    /// Every value, in the declaration's order; a [`Domain`] is a set over these positions.
    const ALL: &'static [Self];
    /// Each value of [`Self::ALL`] as the declaration, the Kconfig and the environment spell it.
    const IDS: &'static [&'static str];
    /// [`Self::POLICY`] and then each of [`Self::IDS`] after a NUL: the one text a row of the
    /// table keeps the policy's names in ([`PolicyEntry::of`], which refuses a build where it
    /// is not those), so the row holds one pointer where it would hold one for each value.
    const NAMES: &'static str;
    /// The values the build allows a later stage to select.
    const DOMAIN: Domain<Self>;
    /// The build's value (`WZ_POLICY_<NAME>`), or upstream's behaviour when it states none;
    /// always inside [`Self::DOMAIN`].
    const DEFAULT: Self;
    /// What holds one value.
    const SCOPE: Scope;
    /// The latest stage the value may be decided at.
    const BINDING: Binding;
    /// Whether the value may change once decided.
    const MUTABILITY: Mutability;
    /// What a peer sees when the value changes.
    const WIRE: Wire;
    /// The moment a change takes effect, for a policy whose mutability is
    /// [`Mutability::Quiescent`]; `None` for every other policy.
    const BOUNDARY: Option<&'static str>;
    /// How many values a [`Bound`] of the policy stores ([`Domain::held`]): none where the build
    /// allows one value.
    const HELD: usize = Self::DOMAIN.held();

    /// The value's position in [`Self::ALL`].
    fn index(self) -> usize;

    /// `self` as the build can hold it ([`in_build`], whose method form this is).
    fn in_build(self) -> Self {
        in_build(self)
    }
}

/// `value` as the build can hold it: the build's default where its domain is one value, and
/// `value` otherwise. For a value a runtime carries outside a [`Bound`] (a field of a stack, an
/// argument), read at the branch that selects code by it: the `const` block decides the branch
/// when the build is compiled, as [`Bound::get`]'s does, so the code a holder runs for a value the
/// domain leaves out is not linked. A value outside the domain never reaches a holder
/// ([`Bound::select`] refuses it). A `const fn`, for the tables a constant is computed from, which
/// cannot call the trait's method form ([`PolicyValue::in_build`]).
pub const fn in_build<P: PolicyValue>(value: P) -> P {
    if const { P::DOMAIN.is_singleton() } {
        P::DEFAULT
    } else {
        value
    }
}

/// Whether the build's default of `P`, at `default_index` of [`PolicyValue::ALL`], is inside the
/// build's domain. The generated module asserts it of every policy in a constant, so a build whose
/// `WZ_POLICY_<NAME>_ALLOWS_*` leave out its default does not compile.
#[doc(hidden)]
pub const fn default_is_allowed<P: PolicyValue>(default_index: usize) -> bool {
    P::DOMAIN.contains_index(default_index)
}

/// Whether a build's domain of `P` holds the value `package`, at `package_index` of
/// [`PolicyValue::ALL`], only where the package's crate the build links states the item the value
/// stands for (`stated`). The generated module asserts it in a constant of each policy with that
/// value, so no session is offered an answer the build does not have.
#[doc(hidden)]
pub const fn package_answers<P: PolicyValue>(package_index: usize, stated: bool) -> bool {
    stated || !P::DOMAIN.contains_index(package_index)
}

/// A policy's value, selected inside the build's domain, kept in `HELD` slots: none where the
/// domain is one value ([`PolicyValue::HELD`]), so a policy the build fixes costs its holder no
/// byte, and one otherwise. The generated `SessionPolicy` names `HELD` per concrete policy, which
/// is how a stable compiler lets the storage depend on the domain: a const generic argument may
/// be any constant expression that names no generic parameter.
// Transparent, so a field of the snapshot that holds one value holds it at its own first byte,
// where a policy's row reads and writes it ([`HeldAt`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct Bound<P: PolicyValue, const HELD: usize> {
    value: [P; HELD],
}

impl<P: PolicyValue, const HELD: usize> Bound<P, HELD> {
    /// `value`, when the build's domain allows it.
    pub fn select(value: P) -> Result<Self, OutsideDomain<P>> {
        if P::DOMAIN.contains(value) {
            Ok(Self {
                value: [value; HELD],
            })
        } else {
            Err(OutsideDomain { value })
        }
    }

    /// The selected value. Where the build's domain is one value, that value is the build's
    /// default and nothing is read: the `const` block decides the branch when the build is
    /// compiled, which a plain call of a `const fn` would not, and a store of no slot has nothing
    /// to read either. A `const fn` itself, so a constant can still be computed from a snapshot.
    pub const fn get(&self) -> P {
        if const { P::DOMAIN.is_singleton() } {
            P::DEFAULT
        } else {
            match self.value.first() {
                Some(value) => *value,
                None => P::DEFAULT,
            }
        }
    }

    /// `value`, which the caller has found inside the build's domain: what the generated
    /// `SessionPolicy::of_original` holds an original's own value in, where `select`, which
    /// reads the domain through a trait method, is not a `const fn`.
    pub(crate) const fn inside(value: P) -> Self {
        Self {
            value: [value; HELD],
        }
    }

    /// The build's default, which the domain always holds. Read by the generated
    /// `SessionPolicy::from_build`, the one place a snapshot starts from the build.
    pub(crate) const fn build_default() -> Self {
        Self {
            value: [P::DEFAULT; HELD],
        }
    }

    /// `value`, the `index`th of the policy's values, where the build's domain holds it, and the
    /// build's default where it does not: a value the build decides while it is compiled, as a
    /// table's rules before any open states the session's, never one a stage selects.
    pub(crate) const fn or_build_default(value: P, index: usize) -> Self {
        if P::DOMAIN.contains_index(index) {
            Self::inside(value)
        } else {
            Self::build_default()
        }
    }
}

impl<P: PolicyValue, const HELD: usize> Default for Bound<P, HELD> {
    /// The build's default.
    fn default() -> Self {
        Self::build_default()
    }
}

/// A value the build's domain leaves out, refused by [`Bound::select`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutsideDomain<P> {
    /// The value refused.
    pub value: P,
}

impl<P: PolicyValue> fmt::Display for OutsideDomain<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the build leaves `{}` out of the domain of the policy `{}`",
            P::IDS.get(self.value.index()).copied().unwrap_or_default(),
            P::POLICY
        )
    }
}

impl<P: PolicyValue + fmt::Debug> core::error::Error for OutsideDomain<P> {}

/// A policy that is a field of [`SessionPolicy`]: how a reader that names a policy by its id
/// reaches the field's `select_*` and the value the field holds. The generated module implements
/// it for every policy's value type, and [`PolicyEntry::of`] makes the policy's row of the table
/// the open-stage reader dispatches on.
pub trait PolicyField: PolicyValue {
    /// Where the policy's row reaches its field and its names: for each policy of the build, its
    /// field of the snapshot.
    const FIELD: FieldAt;

    /// Selects `value` in `policy` through the field's `select_*`, which refuses a value the
    /// build's domain leaves out and then leaves `policy` as it was.
    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>>;

    /// The value `policy` holds.
    fn held_in(policy: &SessionPolicy) -> Self;
}

/// The ids of the values of one policy, in the declaration's order, read from the text its row
/// of the table keeps its names in ([`PolicyValue::NAMES`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ValueNames {
    /// The policy's names: its id, then each value's after a NUL.
    names: &'static str,
    /// Where the NUL before the first value lies in `names`: the length of the policy's id.
    from: u8,
    /// How many values the policy has.
    len: u8,
}

impl ValueNames {
    /// How many values the policy has.
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Whether the policy has no value.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The ids, in the declaration's order.
    pub fn iter(&self) -> ValueNameIter {
        ValueNameIter {
            rest: self.names.get(usize::from(self.from)..).unwrap_or_default(),
            left: self.len,
        }
    }

    /// The id of the value at `place` in the declaration's order.
    // One body for every reader of a value by its place, rather than the walk copied into each.
    #[inline(never)]
    pub fn get(&self, place: usize) -> Option<&'static str> {
        let mut rest = self.names.as_bytes().get(usize::from(self.from)..)?;
        let mut skip = place;
        while let [0, after @ ..] = rest {
            let len = after
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(after.len());
            if skip == 0 {
                // The cut is between NULs, each a byte of its own: at a character's boundary.
                let start = self.names.len().checked_sub(after.len())?;
                return self.names.get(start..start.checked_add(len)?);
            }
            skip = skip.saturating_sub(1);
            rest = after.get(len..)?;
        }
        None
    }

    /// Whether the policy has a value whose id is `id`.
    pub fn contains(&self, id: &str) -> bool {
        self.place_of(id).is_some()
    }

    /// The place in the declaration's order of the value whose id is `id`
    /// ([`Self::place_of_bytes`]).
    pub const fn place_of(&self, id: &str) -> Option<usize> {
        self.place_of_bytes(id.as_bytes())
    }

    /// The place in the declaration's order of the value whose id's bytes are `id`: the one search
    /// of a policy's values by an id, in a constant too. It compares each id as it reads it, so no
    /// byte is read to find where an id ends and again to compare it. A reader of bytes no one
    /// checked asks it as they are: those that are no UTF-8 are no id.
    // One body for every reader at run time, rather than the walk copied into each.
    #[inline(never)]
    pub const fn place_of_bytes(&self, id: &[u8]) -> Option<usize> {
        let Some((_, mut rest)) = self.names.as_bytes().split_at_checked(self.from as usize) else {
            return None;
        };
        let mut place = 0usize;
        while let [0, after @ ..] = rest {
            let (left, is_all) = past_shared(after, id);
            if is_all && matches!(left, [] | [0, ..]) {
                return Some(place);
            }
            rest = past_name(left);
            place = place.saturating_add(1);
        }
        None
    }
}

impl IntoIterator for ValueNames {
    type Item = &'static str;
    type IntoIter = ValueNameIter;

    fn into_iter(self) -> ValueNameIter {
        self.iter()
    }
}

impl fmt::Debug for ValueNames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// The ids of [`ValueNames`], in the declaration's order.
#[derive(Clone, Debug)]
pub struct ValueNameIter {
    /// The text from the NUL before the next id.
    rest: &'static str,
    /// How many ids are left.
    left: u8,
}

impl Iterator for ValueNameIter {
    type Item = &'static str;

    fn next(&mut self) -> Option<&'static str> {
        self.left = self.left.checked_sub(1)?;
        let after = self.rest.get(1..)?;
        let end = after
            .as_bytes()
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(after.len());
        // A NUL is one byte of its own, so each cut is at a character's boundary.
        let (id, rest) = (after.get(..end)?, after.get(end..)?);
        self.rest = rest;
        Some(id)
    }
}

/// `text` past `name` where it starts with it; `None` where it does not or `name` holds a NUL.
const fn strip_name<'t>(text: &'t [u8], name: &[u8]) -> Option<&'t [u8]> {
    match past_shared(text, name) {
        (left, true) => Some(left),
        _ => None,
    }
}

/// `text` past the bytes it shares with the start of `name`, none of them a NUL, and whether they
/// are the whole of `name`.
const fn past_shared<'t>(text: &'t [u8], name: &[u8]) -> (&'t [u8], bool) {
    let (mut text, mut name) = (text, name);
    loop {
        match (text, name) {
            (_, []) => return (text, true),
            ([byte, text_rest @ ..], [want, name_rest @ ..]) if *byte == *want && *want != 0 => {
                text = text_rest;
                name = name_rest;
            }
            _ => return (text, false),
        }
    }
}

/// `text` from its first NUL, or empty where it holds none: a word at a time while a whole one is
/// left.
const fn past_name(text: &[u8]) -> &[u8] {
    const WORD: usize = size_of::<usize>();
    const LOWS: usize = usize::from_ne_bytes([0x01; WORD]);
    const HIGHS: usize = usize::from_ne_bytes([0x80; WORD]);
    let mut rest = text;
    while let Some((word, tail)) = rest.split_first_chunk::<WORD>() {
        let word = usize::from_le_bytes(*word);
        // The high bit of the first byte that is zero, and of bytes past it alone.
        let nuls = word.wrapping_sub(LOWS) & !word & HIGHS;
        if nuls != 0 {
            let before = (nuls.trailing_zeros() >> 3) as usize;
            return match rest.split_at_checked(before) {
                Some((_, from)) => from,
                None => &[],
            };
        }
        rest = tail;
    }
    while let [byte, tail @ ..] = rest {
        if *byte == 0 {
            break;
        }
        rest = tail;
    }
    rest
}

/// Whether `names` is `policy` and then each of `ids` after a NUL ([`PolicyValue::NAMES`]).
const fn names_are(names: &str, policy: &str, ids: &[&str]) -> bool {
    let Some(mut rest) = strip_name(names.as_bytes(), policy.as_bytes()) else {
        return false;
    };
    let mut ids = ids;
    while let [id, tail @ ..] = ids {
        let [0, after @ ..] = rest else {
            return false;
        };
        rest = match strip_name(after, id.as_bytes()) {
            Some(rest) => rest,
            None => return false,
        };
        ids = tail;
    }
    rest.is_empty()
}

/// Of `names`, a policy's names as [`PolicyValue::NAMES`] keeps them: whether the policy has a
/// value whose id is `value` where its id is `policy`, and `None` where its id is another.
pub(crate) const fn names_value(names: &str, policy: &str, value: &str) -> Option<bool> {
    let mut rest = match strip_name(names.as_bytes(), policy.as_bytes()) {
        Some(rest @ ([] | [0, ..])) => rest,
        _ => return None,
    };
    while let [0, after @ ..] = rest {
        if let Some([] | [0, ..]) = strip_name(after, value.as_bytes()) {
            return Some(true);
        }
        rest = past_name(after);
    }
    Some(false)
}

/// Some of the values of one policy, by their ids: the build's domain of the policy, or any other
/// set over the positions of its values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValueSet {
    ids: ValueNames,
    bits: u32,
}

impl ValueSet {
    /// The ids of the values in the set, in the declaration's order.
    pub fn iter(&self) -> impl Iterator<Item = &'static str> {
        let bits = self.bits;
        self.ids
            .iter()
            .enumerate()
            .filter(move |(index, _)| *index < MAX_VALUES && bits & (1u32 << *index) != 0)
            .map(|(_, id)| id)
    }

    /// Whether the value whose id is `id` is in the set.
    pub fn contains(&self, id: &str) -> bool {
        self.iter().any(|held| held == id)
    }
}

impl fmt::Display for ValueSet {
    /// The ids, each in backticks and separated by commas, or `no value` for an empty set.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut values = self.iter();
        match values.next() {
            None => f.write_str("no value"),
            Some(first) => {
                write!(f, "`{first}`")?;
                values.try_for_each(|id| write!(f, ", `{id}`"))
            }
        }
    }
}

/// Why [`PolicyEntry::select`] did not select a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectError {
    /// The policy has no value of that id.
    NoSuchValue,
    /// The build's domain of the policy leaves the value out: the field's `select_*` refused it
    /// with [`OutsideDomain`]. Carries the domain, the values the build allows.
    OutsideDomain(ValueSet),
}

/// Where a policy's row reaches its field of [`SessionPolicy`] and its names
/// ([`PolicyField::FIELD`]). A field of the build's snapshot is named, not addressed, so a table
/// of rows holds no address a loader relocates.
#[derive(Clone, Copy, Debug)]
pub enum FieldAt {
    /// The field of the build's snapshot the policy selects into.
    Snapshot(SnapshotField),
    /// A policy a test of this crate makes, which no field of the snapshot holds: its names and
    /// the readers of its value.
    #[cfg(test)]
    Fixture {
        names: &'static str,
        select: fn(&mut SessionPolicy, usize) -> bool,
        held: fn(&SessionPolicy) -> usize,
    },
}

impl FieldAt {
    /// The field of a policy a test makes, read through its own [`PolicyField`].
    #[cfg(test)]
    pub(crate) const fn fixture<P: PolicyField>() -> Self {
        Self::Fixture {
            names: P::NAMES,
            select: select_at::<P>,
            held: held_at::<P>,
        }
    }

    /// The policy's id and each value's after a NUL ([`PolicyValue::NAMES`]).
    const fn names(self) -> &'static str {
        match self {
            Self::Snapshot(field) => field.names(),
            #[cfg(test)]
            Self::Fixture { names, .. } => names,
        }
    }

    /// Selects the value at `index` of the policy's values in `policy`, which the caller found
    /// inside the build's domain ([`PolicyEntry::allows`]).
    fn select(self, policy: &mut SessionPolicy, index: usize) -> bool {
        match self {
            Self::Snapshot(field) => {
                field.held_at().write(policy, index);
                true
            }
            #[cfg(test)]
            Self::Fixture { select, .. } => select(policy, index),
        }
    }

    /// The place among the policy's values of the one `policy` holds.
    fn held(self, policy: &SessionPolicy) -> usize {
        match self {
            Self::Snapshot(field) => field.held_at().read(policy),
            #[cfg(test)]
            Self::Fixture { held, .. } => held(policy),
        }
    }
}

/// Where the generated [`SessionPolicy`] holds one policy's value, which a reader that names the
/// policy by its id reads and selects through: the byte of its field, none where the build's
/// domain is one value, and the byte each value is held as, read from the policy's own values when
/// the build is compiled. A row of numbers a policy, so a policy the build adds adds data to the
/// one reader and writer of them all rather than code of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HeldAt {
    /// The byte of the snapshot the field lies at, or [`Self::NOT_HELD`].
    at: u16,
    /// The place of the build's default among the values, which a field of no byte reads as.
    default: u8,
    /// The byte of each value, two bits a value in the order of [`PolicyValue::ALL`]; zero where
    /// each value is held as its place.
    codes: u8,
}

impl HeldAt {
    /// The `at` of a policy whose field holds no byte.
    const NOT_HELD: u16 = u16::MAX;

    /// The row of a place past the generated table, which no field's place reaches: a field of no
    /// byte, read as the first value.
    pub(crate) const NONE: Self = Self {
        at: Self::NOT_HELD,
        default: 0,
        codes: 0,
    };

    /// The row of `P`, whose field lies at the byte `at` of the snapshot. A policy whose values
    /// are not each one byte, or whose bytes are neither their places nor at most four values of
    /// two bits, fails to compile, as does a field past what a row counts.
    pub(crate) const fn of<P: PolicyValue>(at: usize) -> Self {
        assert!(
            core::mem::size_of::<P>() == 1,
            "a policy's value is not one byte"
        );
        // Whether each value is held as its place, and the bytes as two bits a value.
        let mut placed = true;
        let mut coded = true;
        let mut codes: u8 = 0;
        let mut place: u32 = 0;
        let mut rest = P::ALL;
        while let [value, tail @ ..] = rest {
            // SAFETY: `value` is a live value of `P`, which is one byte (asserted above), so its
            // byte is initialized and is the byte a field of `P` holds it as.
            let byte = unsafe { *core::ptr::from_ref(value).cast::<u8>() };
            placed = placed && byte as u32 == place;
            match byte.checked_shl(place.saturating_mul(2)) {
                Some(code) if byte <= 0b11 && place < 4 => codes |= code,
                _ => coded = false,
            }
            place = place.saturating_add(1);
            rest = tail;
        }
        assert!(
            placed || coded,
            "a policy's values are held as bytes a row cannot name"
        );
        let held = P::HELD != 0;
        assert!(
            !held || at < Self::NOT_HELD as usize,
            "a policy's field lies past what a row counts"
        );
        Self {
            at: if held { at as u16 } else { Self::NOT_HELD },
            default: P::DOMAIN.bits.trailing_zeros() as u8,
            codes: if placed { 0 } else { codes },
        }
    }

    /// The byte the value at `place` is held as.
    const fn byte_of(self, place: usize) -> u8 {
        if self.codes == 0 {
            return place as u8;
        }
        match self.codes.checked_shr((place as u32).saturating_mul(2)) {
            Some(codes) => codes & 0b11,
            None => 0,
        }
    }

    /// Writes the value at `place` of the policy's values into its field of `policy`: nothing
    /// where the field holds no byte. The caller found `place` inside the build's domain.
    const fn write(self, policy: &mut SessionPolicy, place: usize) {
        if self.at == Self::NOT_HELD {
            return;
        }
        let byte = self.byte_of(place);
        // SAFETY: `at` is where `SessionPolicy` lays out the policy's field (the generated
        // `SnapshotField::held_at` takes it from `core::mem::offset_of!`), a `Bound` of one value,
        // which holds the value at its first byte (`repr(transparent)` over `[P; 1]`), and
        // `byte` is the byte `P` holds the value at `place` as, read from that value itself in
        // `Self::of`, so the field holds a value of `P` after the write.
        unsafe {
            core::ptr::from_mut(policy)
                .cast::<u8>()
                .add(self.at as usize)
                .write(byte);
        }
    }

    /// The place among the policy's values of the one its field of `policy` holds: the build's
    /// default where the field holds no byte.
    fn read(self, policy: &SessionPolicy) -> usize {
        if self.at == Self::NOT_HELD {
            return usize::from(self.default);
        }
        // SAFETY: as in `Self::write`, `at` is the first byte of the policy's field, a value of
        // `P`, which is one initialized byte.
        let byte = unsafe {
            core::ptr::from_ref(policy)
                .cast::<u8>()
                .add(usize::from(self.at))
                .read()
        };
        if self.codes == 0 {
            return usize::from(byte);
        }
        (0..4)
            .find(|&place| self.byte_of(place) == byte)
            .unwrap_or(usize::from(self.default))
    }
}

/// One policy as a reader that names it by its id sees it: its id, the ids of its values, its
/// binding, the build's domain, and the field of [`SessionPolicy`] it selects into. The generated
/// `POLICIES` holds one for every policy, in the order of the snapshot's fields.
#[derive(Clone, Copy, Debug)]
pub struct PolicyEntry {
    /// The field, which holds the policy's names.
    field: FieldAt,
    domain: u32,
    binding: Binding,
    /// How long the policy's id is: where the NUL before its first value lies in its names.
    id_len: u8,
    /// How many values the policy has.
    values: u8,
}

impl PolicyEntry {
    /// The entry of the policy whose value type is `P`.
    pub const fn of<P: PolicyField>() -> Self {
        // The field's names, not the type's, so a field named for another policy is refused.
        assert!(
            names_are(P::FIELD.names(), P::POLICY, P::IDS),
            "a policy's field does not name its id and its values"
        );
        assert!(
            P::POLICY.len() <= u8::MAX as usize && P::IDS.len() <= u8::MAX as usize,
            "a policy's id or its values are past what a row counts"
        );
        Self {
            field: P::FIELD,
            domain: P::DOMAIN.bits,
            binding: P::BINDING,
            id_len: P::POLICY.len() as u8,
            values: P::IDS.len() as u8,
        }
    }

    /// The policy's id, as the declaration spells it ([`PolicyValue::POLICY`]).
    // One body for every reader of an id, rather than its cut copied into each.
    #[inline(never)]
    pub fn id(&self) -> &'static str {
        self.field
            .names()
            .get(..usize::from(self.id_len))
            .unwrap_or_default()
    }

    /// Whether the policy's id is `id`: the one comparison of a policy with an id, which reads no
    /// cut of the names, and none of them for an id of another length, and which a constant can
    /// make.
    pub const fn is_named(&self, id: &str) -> bool {
        self.id_len as usize == id.len()
            && strip_name(self.field.names().as_bytes(), id.as_bytes()).is_some()
    }

    /// The bytes of the policy's id, in a constant too.
    const fn id_bytes(&self) -> &'static [u8] {
        match self
            .field
            .names()
            .as_bytes()
            .split_at_checked(self.id_len as usize)
        {
            Some((id, _)) => id,
            None => &[],
        }
    }

    /// The places of `table`'s rows in the order of their ids.
    pub(crate) const fn order_by_id<const N: usize>(table: &[Self; N]) -> IdOrder<N> {
        let mut ids: [&[u8]; N] = [&[]; N];
        let mut room: &mut [&[u8]] = &mut ids;
        let mut rest: &[Self] = table;
        while let ([slot, after @ ..], [entry, tail @ ..]) = (room, rest) {
            *slot = entry.id_bytes();
            room = after;
            rest = tail;
        }
        IdOrder::of(&ids)
    }

    /// The place in `table` of the policy whose id's bytes are `id`, among `alike`, the places of
    /// the rows whose id is as long ([`IdOrder::of_length`]): the one search of a table by an id at
    /// run time.
    // One body for every reader, rather than the walk copied into each.
    #[inline(never)]
    pub(crate) fn place_by(alike: &[u8], table: &[Self], id: &[u8]) -> Option<usize> {
        halve(alike, |place| Some(table.get(place)?.id_bytes().cmp(id)))
    }

    /// The ids of the policy's values, in the declaration's order ([`PolicyValue::IDS`]).
    pub const fn values(&self) -> ValueNames {
        ValueNames {
            names: self.field.names(),
            from: self.id_len,
            len: self.values,
        }
    }

    /// How many values the policy has.
    pub const fn value_count(&self) -> usize {
        self.values as usize
    }

    /// The latest stage the policy's value may be decided at ([`PolicyValue::BINDING`]).
    pub const fn binding(&self) -> Binding {
        self.binding
    }

    /// The values the build allows a later stage to select ([`PolicyValue::DOMAIN`]).
    pub const fn domain(&self) -> ValueSet {
        ValueSet {
            ids: self.values(),
            bits: self.domain,
        }
    }

    /// Whether the build's domain holds the value at `place` of the policy's values, in a
    /// constant too.
    pub const fn allows(&self, place: usize) -> bool {
        if place >= self.values as usize {
            return false;
        }
        // Under the count of values, which a byte holds.
        match 1u32.checked_shl(place as u32) {
            Some(bit) => self.domain & bit != 0,
            None => false,
        }
    }

    /// Selects the value whose id is `value` in `policy`, through the field's `select_*`. A
    /// refusal leaves `policy` as it was.
    pub fn select(&self, policy: &mut SessionPolicy, value: &str) -> Result<(), SelectError> {
        let Some(index) = self.values().place_of(value) else {
            return Err(SelectError::NoSuchValue);
        };
        if self.select_place(policy, index) {
            Ok(())
        } else {
            Err(SelectError::OutsideDomain(self.domain()))
        }
    }

    /// [`Self::select_place`] in a constant: `policy` as it was where the build leaves the value out.
    pub(crate) const fn write_place(&self, policy: &mut SessionPolicy, place: usize) {
        if !self.allows(place) {
            return;
        }
        match self.field {
            FieldAt::Snapshot(field) => field.held_at().write(policy, place),
            // A constant calls no reader a test hands.
            #[cfg(test)]
            FieldAt::Fixture { .. } => {}
        }
    }

    /// The value `held` holds of the policy, in `policy` too.
    pub(crate) fn carry(&self, held: &SessionPolicy, policy: &mut SessionPolicy) {
        self.field.select(policy, self.field.held(held));
    }

    /// Selects the value at `place` of the policy's values in `policy`, through the field's
    /// `select_*`: false, and `policy` as it was, where the policy has no value there or the
    /// build's domain leaves it out. A reader that holds the place reads none of the names.
    pub fn select_place(&self, policy: &mut SessionPolicy, place: usize) -> bool {
        self.allows(place) && self.field.select(policy, place)
    }

    /// The id of the value `policy` holds.
    pub fn value_in(&self, policy: &SessionPolicy) -> &'static str {
        // The place of the held value among the policy's values, which the entry was made from.
        self.values()
            .get(self.field.held(policy))
            .unwrap_or_default()
    }
}

impl SessionPolicy {
    /// The id of a policy whose value keeps the session from becoming a node, the first of them:
    /// one the node's router does otherwise than the value says, which a session that became one
    /// would state and not run. `None` for a session whose every value the router does, or leaves
    /// to the session (`on_node` of the policy's declaration, `deploy/wz-config.toml`).
    pub fn kept_from_node(&self) -> Option<&'static str> {
        if let Some(uncarried) = crate::policy::OFF_NODE_UNCARRIED.first() {
            return Some(uncarried);
        }
        crate::policy::POLICIES
            .iter()
            .zip(crate::policy::RUNS_ON_NODE.iter())
            .find(|(entry, runs)| {
                // Under the count of values, which a byte holds.
                match 1u32.checked_shl(entry.field.held(self) as u32) {
                    Some(value) => *runs & value == 0,
                    None => true,
                }
            })
            .map(|(entry, _)| entry.id())
    }
}

/// The row ([`HeldAt`]) of the policy `$policy`, whose field of the snapshot is `$field`, made when
/// the build is compiled: what the generated `SnapshotField::held_at` answers for each field.
macro_rules! field_held {
    ($policy:ty, $field:ident) => {
        const {
            $crate::policy_binding::HeldAt::of::<$policy>(::core::mem::offset_of!(
                SessionPolicy,
                $field
            ))
        }
    };
}
pub(crate) use field_held;

/// The selection of a test's policy ([`FieldAt::fixture`]): the value at `index` of
/// [`PolicyValue::ALL`], through [`PolicyField::select_in`]; false where the build's domain
/// refuses it or `index` is past the last value.
#[cfg(test)]
pub(crate) fn select_at<P: PolicyField>(policy: &mut SessionPolicy, index: usize) -> bool {
    match P::ALL.get(index) {
        Some(&value) => P::select_in(policy, value).is_ok(),
        None => false,
    }
}

/// The position in [`PolicyValue::ALL`] of the value `policy` holds of `P`, for a test's policy.
#[cfg(test)]
pub(crate) fn held_at<P: PolicyField>(policy: &SessionPolicy) -> usize {
    P::held_in(policy).index()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session becomes a node only with the values its router does: each value of each policy,
    /// selected alone over one that does become a node, keeps it from it exactly where the
    /// declaration leaves the value out, and is named. A build that leaves out the answer to a
    /// peer's Interest has no session that becomes one. Turned red by
    /// `SessionPolicy::kept_from_node` that reads another policy's value, or passes over a
    /// policy the build has no row of.
    #[test]
    fn a_value_the_router_does_not_do_keeps_a_session_from_a_node() {
        use crate::policy::{InterestAnswer, OFF_NODE_UNCARRIED, POLICIES, RUNS_ON_NODE};
        let mut node = SessionPolicy::defaults();
        if node.select_interest_answer(InterestAnswer::On).is_err() {
            assert_eq!(node.kept_from_node(), Some("interest-answer"));
            return;
        }
        assert_eq!(OFF_NODE_UNCARRIED, [""; 0]);
        assert_eq!(
            node.kept_from_node(),
            None,
            "CONTROL: zenoh-pico's own else"
        );
        let mut kept = 0usize;
        for (entry, runs) in POLICIES.iter().zip(RUNS_ON_NODE) {
            for place in (0..entry.value_count()).filter(|&place| entry.allows(place)) {
                let mut policy = node;
                assert!(entry.select_place(&mut policy, place));
                let runs_here = runs & (1 << place) != 0;
                assert_eq!(
                    policy.kept_from_node(),
                    (!runs_here).then(|| entry.id()),
                    "{} at {}",
                    entry.id(),
                    entry.value_in(&policy)
                );
                kept += usize::from(!runs_here);
            }
        }
        assert_ne!(kept, 0, "a value keeps one");
    }

    /// A three-value policy whose build leaves the middle value out.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Mode {
        Low,
        Mid,
        High,
    }

    impl PolicyValue for Mode {
        const POLICY: &'static str = "test-mode";
        const ALL: &'static [Self] = &[Self::Low, Self::Mid, Self::High];
        const IDS: &'static [&'static str] = &["low", "mid", "high"];
        const NAMES: &'static str = "test-mode\0low\0mid\0high";
        const DOMAIN: Domain<Self> = Domain::from_allowed(&[true, false, true]);
        const DEFAULT: Self = Self::Low;
        const SCOPE: Scope = Scope::Session;
        const BINDING: Binding = Binding::Open;
        const MUTABILITY: Mutability = Mutability::Fixed;
        const WIRE: Wire = Wire::None;
        const BOUNDARY: Option<&'static str> = None;

        fn index(self) -> usize {
            self as usize
        }
    }

    /// A two-value policy whose build allows only `On`, its default.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Pinned {
        Off,
        On,
    }

    impl PolicyValue for Pinned {
        const POLICY: &'static str = "test-pinned";
        const ALL: &'static [Self] = &[Self::Off, Self::On];
        const IDS: &'static [&'static str] = &["off", "on"];
        const NAMES: &'static str = "test-pinned\0off\0on";
        const DOMAIN: Domain<Self> = Domain::from_allowed(&[false, true]);
        const DEFAULT: Self = Self::On;
        const SCOPE: Scope = Scope::Link;
        const BINDING: Binding = Binding::Live;
        const MUTABILITY: Mutability = Mutability::Quiescent;
        const WIRE: Wire = Wire::Timing;
        const BOUNDARY: Option<&'static str> = Some("the next time the link opens");

        fn index(self) -> usize {
            self as usize
        }
    }

    #[test]
    fn a_domain_holds_the_values_it_was_given_and_no_other() {
        let domain = Domain::<Mode>::from_allowed(&[true, false, true]);
        assert!(domain.contains(Mode::Low));
        assert!(!domain.contains(Mode::Mid));
        assert!(domain.contains(Mode::High));
        assert_eq!(domain.len(), 2);
        assert!(!domain.is_empty());
        assert!(!domain.is_singleton());
        assert_eq!(domain.only(), None);
        // A position past the last value, and one past the bits a domain has, are not in it.
        assert!(!domain.contains_index(3));
        assert!(!domain.contains_index(MAX_VALUES + 8));
    }

    /// A value carried outside a `Bound` is the build's default where the domain is one value,
    /// whatever was carried, and itself otherwise. Turned red by `PolicyValue::in_build` handing
    /// back what it was given, which links a holder's code for every value.
    #[test]
    fn a_value_carried_outside_a_bound_is_the_builds_where_the_domain_is_one() {
        assert_eq!(Pinned::Off.in_build(), Pinned::On);
        assert_eq!(Pinned::On.in_build(), Pinned::On);
        assert_eq!(Mode::High.in_build(), Mode::High);
        assert_eq!(Mode::Low.in_build(), Mode::Low);
    }

    /// The const form reads as the method does, in a constant too. Turned red by an `in_build`
    /// that keeps a value its singleton domain leaves out, or that folds a wider domain's.
    #[test]
    fn the_const_form_is_the_builds_value_in_a_constant() {
        const PINNED: Pinned = super::in_build(Pinned::Off);
        const MODE: Mode = super::in_build(Mode::Low);
        assert_eq!(PINNED, Pinned::On);
        assert_eq!(MODE, Mode::Low);
        assert_eq!(super::in_build(Mode::High), Mode::High);
    }

    #[test]
    fn a_full_domain_holds_every_value() {
        let full = Domain::<Mode>::full();
        assert_eq!(full.len(), 3);
        assert!(Mode::ALL.iter().all(|&value| full.contains(value)));
        assert_eq!(full, Domain::from_allowed(&[true, true, true]));
        assert_ne!(full, Mode::DOMAIN);
    }

    #[test]
    fn a_domain_of_one_value_is_a_singleton_that_names_it() {
        let one = Domain::<Mode>::from_allowed(&[false, false, true]);
        assert!(one.is_singleton());
        assert_eq!(one.len(), 1);
        assert_eq!(one.only(), Some(Mode::High));
        let none = Domain::<Mode>::from_allowed(&[false, false, false]);
        assert!(none.is_empty());
        assert!(!none.is_singleton());
        assert_eq!(none.only(), None);
    }

    /// A value allowed only where it is asked for: left out where the build states nothing of it,
    /// kept where the build allows it or runs it by default, and every other value as it was. Turned
    /// red by a package's value that an unstated allowance lets in, or by one an `on` does not keep.
    #[test]
    fn a_value_allowed_only_when_asked_for_is_left_out_unstated() {
        const HIGH: usize = Mode::High as usize;
        let full = Domain::<Mode>::full();
        let unasked = full.only_if_asked(None, HIGH, Mode::Low as usize);
        assert_eq!(unasked, Domain::from_allowed(&[true, true, false]));
        assert_eq!(full.only_if_asked(Some("on"), HIGH, 0), full);
        assert_eq!(full.only_if_asked(None, HIGH, HIGH), full, "the default");
        assert_eq!(full.only_if_asked(None, MAX_VALUES, 0), full);
        // An allowance `off` was already left out of the domain it is handed.
        let off = Domain::<Mode>::from_stated(&[None, None, Some("off")], 0, false);
        assert_eq!(off.only_if_asked(Some("off"), HIGH, 0), off);
        assert!(!off.contains(Mode::High));
    }

    /// A build that allows the package's value and links no crate that states its item is refused;
    /// one that leaves the value out needs no such crate.
    #[test]
    fn a_domain_with_the_packages_value_needs_a_package_that_answers() {
        // `Mode`'s domain holds `High` and not `Mid`.
        assert!(!package_answers::<Mode>(Mode::High as usize, false));
        assert!(package_answers::<Mode>(Mode::High as usize, true));
        assert!(package_answers::<Mode>(Mode::Mid as usize, false));
    }

    #[test]
    fn a_domain_is_computed_in_a_constant() {
        const ONLY: Option<Pinned> = Pinned::DOMAIN.only();
        const LEN: usize = Mode::DOMAIN.len();
        assert_eq!(ONLY, Some(Pinned::On));
        assert_eq!(LEN, 2);
    }

    #[test]
    #[should_panic(expected = "one entry per value of its policy")]
    fn a_domain_that_does_not_state_every_value_is_refused() {
        Domain::<Mode>::from_allowed(&[true, true]);
    }

    #[test]
    fn select_takes_a_value_inside_the_domain_and_refuses_one_outside() {
        assert_eq!(
            Bound::<Mode, 1>::select(Mode::High).map(|bound| bound.get()),
            Ok(Mode::High)
        );
        assert_eq!(
            Bound::<Mode, 1>::select(Mode::Low).map(|bound| bound.get()),
            Ok(Mode::Low)
        );
        assert_eq!(
            Bound::<Mode, 1>::select(Mode::Mid),
            Err(OutsideDomain { value: Mode::Mid })
        );
        assert_eq!(
            Bound::<Pinned, 0>::select(Pinned::Off),
            Err(OutsideDomain { value: Pinned::Off })
        );
    }

    #[test]
    fn a_refusal_names_the_value_and_the_policy() {
        let refused = Bound::<Mode, 1>::select(Mode::Mid).unwrap_err();
        assert_eq!(
            std::format!("{refused}"),
            "the build leaves `mid` out of the domain of the policy `test-mode`"
        );
    }

    #[test]
    fn get_of_a_singleton_domain_is_the_default_whatever_was_stored() {
        // Only a value inside the domain can be selected; the field is set here directly to
        // show that `get` does not read it.
        let stored_off = Bound::<Pinned, 1> {
            value: [Pinned::Off],
        };
        assert_eq!(stored_off.get(), Pinned::On);
        assert_eq!(Bound::<Pinned, 0>::default().get(), Pinned::On);
    }

    #[test]
    fn get_of_a_wider_domain_is_the_stored_value() {
        let stored_high = Bound::<Mode, 1> {
            value: [Mode::High],
        };
        assert_eq!(stored_high.get(), Mode::High);
        assert_eq!(Bound::<Mode, 1>::default().get(), Mode::Low);
    }

    /// A policy the build fixes to one value is held in no byte, and a wider one in the bytes of
    /// its value: the store's length is the domain's.
    #[test]
    fn a_one_value_domain_is_held_in_no_byte() {
        assert_eq!(Pinned::HELD, 0);
        assert_eq!(Mode::HELD, 1);
        assert_eq!(core::mem::size_of::<Bound<Pinned, { Pinned::HELD }>>(), 0);
        assert_eq!(
            core::mem::size_of::<Bound<Mode, { Mode::HELD }>>(),
            core::mem::size_of::<Mode>()
        );
        let pinned = Bound::<Pinned, { Pinned::HELD }>::select(Pinned::On).expect("the default");
        assert_eq!(pinned.get(), Pinned::On);
        assert_eq!(Bound::<Pinned, 0>::build_default(), pinned);
    }

    /// An allowance the build states wins; one it does not allows its value unless the rule keeps
    /// only the default, which then is the one value allowed.
    #[test]
    fn a_stated_domain_is_read_by_the_rule_for_what_it_does_not_state() {
        let unstated = [None, None, None];
        assert_eq!(
            Domain::<Mode>::from_stated(&unstated, 0, false),
            Domain::full()
        );
        let defaults = Domain::<Mode>::from_stated(&unstated, 0, true);
        assert_eq!(defaults.only(), Some(Mode::Low));
        assert_eq!(defaults.held(), 0);
        // An `on` widens a default-only domain, and an `off` narrows a full one.
        let widened = Domain::<Mode>::from_stated(&[None, None, Some("on")], 0, true);
        assert_eq!(widened, Domain::from_allowed(&[true, false, true]));
        assert_eq!(widened.held(), 1);
        let narrowed = Domain::<Mode>::from_stated(&[None, Some("off"), None], 2, false);
        assert_eq!(narrowed, Domain::from_allowed(&[true, false, true]));
        // The default is the one kept, wherever it sits.
        let at_two = Domain::<Mode>::from_stated(&unstated, 2, true);
        assert_eq!(at_two.only(), Some(Mode::High));
    }

    /// A build that carries the capability reads the domain as any other; one that does not keeps
    /// upstream's value alone, whatever the rule for what it does not state.
    #[test]
    fn a_carried_domain_is_upstreams_value_alone_without_the_capability() {
        let unstated = [None, None, None];
        assert_eq!(
            Domain::<Mode>::from_stated_carried(&unstated, 0, false, true),
            Domain::full()
        );
        let without = Domain::<Mode>::from_stated_carried(&unstated, 0, false, false);
        assert_eq!(without.only(), Some(Mode::Low));
        assert_eq!(without.held(), 0);
        assert_eq!(
            Domain::<Mode>::from_stated_carried(&unstated, 0, true, false),
            without
        );
        // An allowance `off` is no claim on the code, so it is read as it is stated.
        assert_eq!(
            Domain::<Mode>::from_stated_carried(&[None, Some("off"), Some("off")], 0, false, false),
            without
        );
        // A default other than upstream's falls outside the domain, which the generated module's
        // check of the default refuses.
        let elsewhere = Domain::<Mode>::from_stated_carried(&unstated, 2, true, false);
        assert!(elsewhere.is_empty());
        // Upstream's own allowance turned off leaves nothing, as `from_stated` would.
        assert!(
            Domain::<Mode>::from_stated_carried(&[Some("off"), None, None], 0, false, false)
                .is_empty()
        );
    }

    /// A build that keeps only its defaults keeps the own value of an original whose ABI it serves
    /// beside them, where its allowance is unstated; an allowance the build states holds, and a
    /// build that does not serve the original keeps nothing more. Turned red by a `keeping` that
    /// adds the value whatever the allowance says, or adds nothing.
    #[test]
    fn a_defaults_only_domain_keeps_an_originals_own_value_beside_the_default() {
        let unstated = [None, None, None];
        let defaults = Domain::<Mode>::from_stated(&unstated, 0, true);
        assert_eq!(defaults.only(), Some(Mode::Low));
        let kept = defaults.keeping(None, 2, true);
        assert_eq!(kept, Domain::from_allowed(&[true, false, true]));
        assert_eq!(kept.held(), 1);
        assert_eq!(defaults.keeping(None, 2, false), defaults);
        assert_eq!(defaults.keeping(Some("off"), 2, true), defaults);
        let on = Domain::<Mode>::from_stated(&[None, None, Some("on")], 0, true);
        assert_eq!(on.keeping(Some("on"), 2, true), on);
        assert_eq!(defaults.keeping(None, MAX_VALUES, true), defaults);
        // A build whose domain already holds the value is unchanged by keeping it.
        assert_eq!(
            Domain::<Mode>::from_stated(&unstated, 0, false).keeping(None, 2, true),
            Domain::full()
        );
    }

    #[test]
    #[should_panic(expected = "of a capability not in the build")]
    fn a_carried_domain_that_allows_another_value_without_the_capability_is_refused() {
        Domain::<Mode>::from_stated_carried(&[None, None, Some("on")], 0, false, false);
    }

    #[test]
    fn a_carried_domain_with_the_capability_reads_an_allowance_on() {
        assert_eq!(
            Domain::<Mode>::from_stated_carried(&[None, None, Some("on")], 0, true, true),
            Domain::from_allowed(&[true, false, true])
        );
    }

    #[test]
    #[should_panic(expected = "one entry per value of its policy")]
    fn a_stated_domain_that_does_not_state_every_value_is_refused() {
        Domain::<Mode>::from_stated(&[None, None], 0, false);
    }

    #[test]
    #[should_panic(expected = "_ALLOWS_* value is neither `on` nor `off`")]
    fn an_allowance_that_is_neither_on_nor_off_stops_the_build() {
        Domain::<Mode>::from_stated(&[None, Some("y"), None], 0, false);
    }

    #[test]
    fn the_default_is_allowed_only_where_the_domain_holds_it() {
        assert!(default_is_allowed::<Mode>(0));
        assert!(!default_is_allowed::<Mode>(1));
        assert!(default_is_allowed::<Pinned>(1));
        assert!(!default_is_allowed::<Pinned>(0));
    }

    #[test]
    fn each_word_is_spelled_as_the_declaration_spells_it() {
        assert_eq!(Scope::Entity.id(), "entity");
        assert_eq!(Binding::Live.id(), "live");
        assert_eq!(Mutability::Quiescent.id(), "quiescent");
        assert_eq!(Wire::Negotiated.id(), "negotiated");
        assert_eq!(Storage::Both.id(), "both");
        assert_eq!(Storage::BuildConstant.id(), "build-constant");
        assert_eq!(LimitKind::Parameter.id(), "parameter");
        assert_eq!(Driven::Remote.id(), "remote");
        assert_eq!(Pinned::BOUNDARY, Some("the next time the link opens"));
        assert_eq!(Mode::BOUNDARY, None);
    }

    /// The names a value type states are its id and then its values, each after a NUL, and
    /// nothing else: a value missing, one more, another id, or an id that holds a NUL is refused.
    #[test]
    fn a_policys_names_are_its_id_and_then_its_values() {
        assert!(names_are(Mode::NAMES, Mode::POLICY, Mode::IDS));
        assert!(names_are(Pinned::NAMES, Pinned::POLICY, Pinned::IDS));
        assert!(names_are("p\0a\0b", "p", &["a", "b"]));
        assert!(!names_are("p\0a", "p", &["a", "b"]));
        assert!(!names_are("p\0a\0b\0c", "p", &["a", "b"]));
        assert!(!names_are("q\0a\0b", "p", &["a", "b"]));
        assert!(!names_are("p\0a\0b", "p", &["a\0b"]));
        assert!(!names_are("pa\0b", "p", &["b"]));
    }

    /// A statement for a build that has its policy is read against these names: a value of the
    /// policy named is found, another is not, and names of another policy say nothing of it.
    #[test]
    fn a_when_built_value_is_read_from_the_policys_names_alone() {
        assert_eq!(names_value("p\0a\0bc", "p", "a"), Some(true));
        assert_eq!(names_value("p\0a\0bc", "p", "bc"), Some(true));
        assert_eq!(names_value("p\0a\0bc", "p", "b"), Some(false));
        assert_eq!(names_value("p\0a\0bc", "p", "c"), Some(false));
        assert_eq!(names_value("p\0a\0bc", "p", "a\0bc"), Some(false));
        assert_eq!(names_value("p\0a", "pa", "a"), None);
        assert_eq!(names_value("pa\0b", "p", "b"), None);
        assert_eq!(names_value("q\0a", "p", "a"), None);
        assert_eq!(
            names_value(Pinned::NAMES, Pinned::POLICY, Pinned::IDS[0]),
            Some(true)
        );
    }

    /// Every row of the build's table names a field of the snapshot no other row names, whose
    /// names start with the row's id; a row a test makes reads its own names. Turned red by an arm
    /// of `SnapshotField::names` that reads another policy's, or a fixture's row that reads a field.
    #[test]
    fn each_row_names_its_own_field_and_reads_its_names_there() {
        let rows = &crate::policy::POLICIES;
        for (place, entry) in rows.iter().enumerate() {
            let FieldAt::Snapshot(field) = entry.field else {
                panic!("the row at {place} is not a field of the snapshot");
            };
            assert_eq!(field.names().split('\0').next(), Some(entry.id()));
            let named = rows
                .iter()
                .filter(|row| matches!(row.field, FieldAt::Snapshot(other) if other == field))
                .count();
            assert_eq!(named, 1, "{}", entry.id());
        }
        let fixture = FieldAt::Fixture {
            names: "test-fixture\0off\0on",
            select: |_, index| index == 1,
            held: |_| 1,
        };
        assert_eq!(fixture.names(), "test-fixture\0off\0on");
        let mut policy = SessionPolicy::defaults();
        assert!(fixture.select(&mut policy, 1) && !fixture.select(&mut policy, 0));
        assert_eq!(fixture.held(&policy), 1);
    }

    /// The names of every field of the snapshot are cut from one text, in the order of the table,
    /// each followed by a NUL: a field holds where its names end, not their address. Turned red by
    /// names a field reads from a text of their own.
    #[test]
    fn every_fields_names_are_cut_from_one_text_in_the_order_of_the_table() {
        let mut next: Option<*const u8> = None;
        for entry in crate::policy::POLICIES.iter() {
            let FieldAt::Snapshot(field) = entry.field else {
                panic!("the row of {} is not a field of the snapshot", entry.id());
            };
            let names = field.names();
            if let Some(at) = next {
                assert_eq!(names.as_ptr(), at, "{}", entry.id());
            }
            next = Some(names.as_ptr().wrapping_add(names.len() + 1));
        }
        assert!(next.is_some(), "the build has no policy");
    }

    /// The text from its first NUL is found wherever that lies, in a word or past the last whole
    /// one, whatever bytes come before and after it, and nothing is left of a text without one.
    /// Turned red by a byte whose high bit is set, or a one after the NUL, read as a NUL.
    #[test]
    fn a_name_ends_at_its_first_nul_wherever_it_lies() {
        for byte in [b'a', 0x01, 0x7f, 0x80, 0x81, 0xff] {
            for len in 0..=20 {
                let text = std::vec![byte; len];
                assert!(past_name(&text).is_empty(), "{byte} {len}");
                for at in 0..len {
                    let mut text = text.clone();
                    text[at] = 0;
                    assert_eq!(past_name(&text), &text[at..], "{byte} {len} {at}");
                    text[len - 1] = 0;
                    assert_eq!(past_name(&text), &text[at..], "{byte} {len} {at}");
                }
            }
        }
    }

    /// Every row of the build's table reads back each value at its place, finds each by its id,
    /// in a constant too, and is named by its id alone: not by a part of it nor by more.
    #[test]
    fn every_row_reads_its_names_back_by_place_and_by_id() {
        let table = &crate::policy::POLICIES;
        let order = PolicyEntry::order_by_id(table);
        let place_in =
            |id: &str| PolicyEntry::place_by(order.of_length(id.len()), table, id.as_bytes());
        assert_eq!(place_in(""), None);
        for (row, entry) in table.iter().enumerate() {
            let (id, values) = (entry.id(), entry.values());
            assert!(!id.is_empty() && !values.is_empty(), "{id}");
            assert!(entry.is_named(id));
            assert_eq!(place_in(id), Some(row), "{id}");
            // One of the id's length and none of its first letter, and one past what a row counts.
            let other = std::format!("#{}", &id[1..]);
            assert_eq!(place_in(&other), None, "{id}");
            let long = std::format!("{id}{}", "x".repeat(256));
            assert_eq!(place_in(&long), None, "{id}");
            assert!(!entry.is_named(&id[..id.len() - 1]), "{id}");
            assert!(!entry.is_named(&std::format!("{id}x")), "{id}");
            assert!(!entry.is_named(&std::format!("{id}\0")), "{id}");
            assert_eq!(values.iter().count(), values.len(), "{id}");
            for (place, value) in values.iter().enumerate() {
                assert!(!value.is_empty() && !value.contains('\0'), "{id}");
                assert_eq!(values.get(place), Some(value), "{id}");
                assert_eq!(values.place_of(value), Some(place), "{id}");
                assert!(values.contains(value), "{id}");
                // A part of an id, more than it and one that runs into the next are no id of it,
                // unless the policy has a value of that name too.
                for other in [
                    std::string::String::from(&value[..value.len() - 1]),
                    std::format!("{value}x"),
                    std::format!("{value}\0"),
                ] {
                    let listed = values.iter().position(|each| each == other);
                    assert_eq!(values.place_of(&other), listed, "{id} {other:?}");
                }
            }
            assert_eq!(values.get(values.len()), None, "{id}");
            assert_eq!(values.place_of(id), None, "{id}");
            assert_eq!(values.place_of(""), None, "{id}");
            assert_eq!(values.place_of("no-such-value"), None, "{id}");
            assert_eq!(entry.value_in(&SessionPolicy::defaults()), {
                let held = entry.field.held(&SessionPolicy::defaults());
                values.get(held).unwrap()
            });
        }
    }

    /// The row of a policy holds each value as the byte the value is: its place where the two
    /// agree, the byte read from the value where they do not, as the wire codes of a coded policy;
    /// a field of no byte reads as the place of the build's default. Turned red by a row that
    /// writes a value's place where its byte differs, or reads a field of no byte.
    #[test]
    fn a_row_holds_each_value_as_the_byte_it_is() {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        enum Coded {
            Wide = 2,
            Narrow = 0,
            Mid = 1,
            Widest = 3,
        }

        impl PolicyValue for Coded {
            const POLICY: &'static str = "test-coded";
            const ALL: &'static [Self] = &[Self::Wide, Self::Narrow, Self::Mid, Self::Widest];
            const IDS: &'static [&'static str] = &["wide", "narrow", "mid", "widest"];
            const NAMES: &'static str = "test-coded\0wide\0narrow\0mid\0widest";
            const DOMAIN: Domain<Self> = Domain::from_allowed(&[true, true, true, true]);
            const DEFAULT: Self = Self::Wide;
            const SCOPE: Scope = Scope::Session;
            const BINDING: Binding = Binding::Open;
            const MUTABILITY: Mutability = Mutability::Fixed;
            const WIRE: Wire = Wire::None;
            const BOUNDARY: Option<&'static str> = None;

            fn index(self) -> usize {
                match self {
                    Self::Wide => 0,
                    Self::Narrow => 1,
                    Self::Mid => 2,
                    Self::Widest => 3,
                }
            }
        }

        let coded = HeldAt::of::<Coded>(3);
        assert_eq!(coded.at, 3);
        assert_eq!([0, 1, 2, 3].map(|place| coded.byte_of(place)), [2, 0, 1, 3]);
        let placed = HeldAt::of::<Mode>(5);
        assert_eq!((placed.at, placed.codes), (5, 0));
        assert_eq!([0, 1, 2].map(|place| placed.byte_of(place)), [0, 1, 2]);
        let pinned = HeldAt::of::<Pinned>(7);
        assert_eq!(pinned.at, HeldAt::NOT_HELD);
        assert_eq!(
            pinned.read(&SessionPolicy::defaults()),
            1,
            "its default, `on`"
        );
    }

    /// Every row of the build's table selects, through its numbers alone, each value its domain
    /// allows and reads it back, leaving every other policy as it was, and refuses each value its
    /// domain leaves out with the snapshot unchanged. Turned red by a row whose byte is another
    /// field's, whose codes name another value, or a select that writes outside the domain.
    #[test]
    fn every_row_selects_and_reads_back_each_value_of_its_domain() {
        let rows = &crate::policy::POLICIES;
        for entry in rows.iter() {
            let values = entry.values();
            for (place, value) in values.iter().enumerate() {
                let mut policy = SessionPolicy::defaults();
                let before = policy;
                if entry.allows(place) {
                    assert_eq!(entry.select(&mut policy, value), Ok(()), "{}", entry.id());
                    assert_eq!(entry.value_in(&policy), value, "{}", entry.id());
                    for other in rows.iter().filter(|other| other.id() != entry.id()) {
                        assert_eq!(
                            other.value_in(&policy),
                            other.value_in(&before),
                            "{} moved {}",
                            entry.id(),
                            other.id()
                        );
                    }
                } else {
                    assert!(entry.select(&mut policy, value).is_err(), "{}", entry.id());
                    assert_eq!(policy, before, "{}", entry.id());
                }
            }
        }
    }

    /// Each field of the snapshot reads the row its own policy makes, at its place in the table:
    /// a row holds a byte exactly where its policy's domain is wider than one value, at a byte no
    /// other row names, and reads a field of no byte as the place of its policy's default; a value
    /// selected through a policy's row is the one its field holds, read through its type. Turned
    /// red by a table whose rows lie in another order than the fields.
    #[test]
    fn each_field_reads_the_row_its_own_policy_makes() {
        fn reads_through_its_type<P: PolicyField>() {
            let entry = PolicyEntry::of::<P>();
            for place in 0..P::ALL.len() {
                let mut policy = SessionPolicy::defaults();
                if entry.allows(place) {
                    let id = entry.values().get(place).unwrap();
                    assert_eq!(entry.select(&mut policy, id), Ok(()), "{id}");
                    assert_eq!(P::held_in(&policy).index(), place, "{id}");
                }
            }
        }

        let mut bytes = std::vec::Vec::new();
        for entry in crate::policy::POLICIES.iter() {
            let FieldAt::Snapshot(field) = entry.field else {
                panic!("{} is not a field of the snapshot", entry.id());
            };
            let row = field.held_at();
            let singleton = entry.domain.count_ones() == 1;
            assert_eq!(row.at == HeldAt::NOT_HELD, singleton, "{}", entry.id());
            assert_eq!(
                u32::from(row.default),
                entry.domain.trailing_zeros(),
                "{}",
                entry.id()
            );
            if !singleton {
                assert!(!bytes.contains(&row.at), "{}", entry.id());
                bytes.push(row.at);
            }
        }
        reads_through_its_type::<crate::policy::SubscriberOverload>();
        reads_through_its_type::<crate::policy::LeaseExpiry>();
    }

    /// The names a row was made from are its value type's, value for value.
    #[test]
    fn a_rows_values_are_its_types_ids() {
        let entry = PolicyEntry::of::<crate::policy::SubscriberOverload>();
        assert_eq!(entry.id(), "subscriber-overload");
        assert!(entry
            .values()
            .iter()
            .eq(<crate::policy::SubscriberOverload as PolicyValue>::IDS
                .iter()
                .copied()));
        assert_eq!(
            std::format!("{:?}", entry.values()),
            r#"["block", "reject", "keep-latest"]"#
        );
    }
}

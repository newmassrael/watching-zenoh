// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The value of a limit, the values of it a build allows, and the types that carry it from the
//! build to the stage that selects it.
//!
//! # Capacity and quota
//!
//! A limit has the two values `setrlimit` gives a resource. Its **capacity** is the hard limit:
//! the number of rows or bytes of storage the build sized by it, decided when the image is
//! compiled and never above. Its **quota** is the soft limit: the most the running code admits,
//! decided when the thing its scope names is opened, and never above the capacity. A build whose
//! storage the limit does not size (a growable table, or a limit that sizes nothing) has no
//! capacity, which is the hard limit `RLIM_INFINITY` stands for, and only there may the quota be
//! [`Quota::UNBOUNDED`].
//!
//! # Bound and parameter
//!
//! A limit of the kind [`LimitKind::Bound`] is a count or a size past which something is refused,
//! and its value is a [`Quota`]; who makes the table it limits grow, the program or a peer, is
//! its [`Driven`]. A limit of the kind [`LimitKind::Parameter`] is a number the code
//! runs with and never "no limit" (a time, a window, a batch size), and its value is an integer
//! inside the range the declaration states, whose ends are what the code assumes of it.
//!
//! # Domain and selection
//!
//! The build narrows each limit to its domain ([`LimitDomain`]), the values a later stage may
//! select: a bound's is `1..=capacity`, or every count and `unbounded` where it has no capacity; a
//! parameter's is its declared range, and no more than its capacity where it sizes storage. On a
//! target with no operating system, and in a build nothing after which states a limit
//! ([`limits_unselected`]), the domain is the build's value alone (`WZ_LIMIT_DOMAINS`,
//! `full` or `defaults`, forces either rule; [`limit_defaults_only`]), as the policies' is
//! (`WZ_POLICY_DOMAINS`). A limit whose domain is one value is a constant of the build:
//! [`Limited::get`] returns it without reading the selected value, decided in a `const` block, and
//! a [`Limited`] of it holds no byte ([`LimitSpec::HELD`]).
//!
//! # What is generated
//!
//! Each limit a stage after the build may decide has a type of its own in the generated
//! `limits_generated.rs` (`crate::limits`) that implements [`LimitSpec`]: its id, kind, who makes
//! it grow, whether its machines read it from the snapshot, its capacity in this build, its domain
//! and the build's value. The snapshots that hold one value of each, `SessionLimits` and
//! `RuntimeLimits`, are generated there too, and the tables `SESSION_LIMITS` and `RUNTIME_LIMITS`
//! hold the [`LimitEntry`] a reader that names a limit by its id dispatches on. The types here
//! are written by hand, so the generator emits only one row per limit.

use core::fmt;
use core::marker::PhantomData;
use core::ptr;

use crate::bounded::Storage;
use crate::policy_binding::{Driven, LimitKind};

/// The quota of a bound: the most the running code admits, or no bound at all.
///
/// Held as `setrlimit` holds a limit: one word, whose every bit set (`usize::MAX`, what
/// `RLIM_INFINITY` is) is no bound. That is exact rather than a sentinel: a quota of `usize::MAX`
/// admits every count a `usize` can hold, which is what no bound admits, so the two are one value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Quota(usize);

/// The word a snapshot keeps a limit's value in, of one width on every target: a build's menu states
/// no value past it ([`LIMIT_WORD_MOST`]), and every bit set is a bound that is none.
type LimitWord = u32;

/// The most a limit's word holds.
pub(crate) const LIMIT_WORD_MOST: usize = LimitWord::MAX as usize;

/// Whether a limit's word holds `value`: every one where a `usize` is no wider than the word.
const fn word_holds(value: usize) -> bool {
    value as LimitWord as usize == value
}

// SAFETY: a `Quota` is one `usize`; zero is `at_most(0)`, which admits nothing and holds nothing.
unsafe impl crate::bounded::ZeroEmpty for Quota {}

impl Quota {
    /// No bound: every request is admitted. Only a build with no capacity of the limit allows it.
    pub const UNBOUNDED: Self = Self(usize::MAX);

    /// At most `most`. `0` admits nothing, which is what a build that sizes a table of no rows
    /// runs with.
    pub const fn at_most(most: usize) -> Self {
        Self(most)
    }

    /// Whether a holder that would have `count` once admitted is inside the quota. Asked before
    /// any state changes, with the count the request would leave (`occupied + 1`, or a size), so a
    /// quota lowered under what is held keeps what is in and refuses what is new.
    pub const fn admits(self, count: usize) -> bool {
        count <= self.0
    }

    /// Whether there is no bound.
    pub const fn is_unbounded(self) -> bool {
        self.0 == usize::MAX
    }

    /// Whether `self` admits what `other` admits and no more: the two hold one word. The
    /// comparison `==` makes, where a `const fn` asks it.
    pub const fn is(self, other: Self) -> bool {
        self.0 == other.0
    }

    /// The bound, or `None` where there is none.
    pub const fn most(self) -> Option<usize> {
        if self.is_unbounded() {
            None
        } else {
            Some(self.0)
        }
    }

    /// The quota as a statement names it.
    pub const fn as_value(self) -> LimitValue {
        match self.most() {
            None => LimitValue::Unbounded,
            Some(most) => LimitValue::Integer(most),
        }
    }

    /// The quota a statement names. The most a limit's word holds names no bound
    /// ([`Self::from_build`]), on every target alike.
    pub const fn of_value(value: LimitValue) -> Self {
        match value {
            LimitValue::Unbounded | LimitValue::Integer(LIMIT_WORD_MOST) => Self::UNBOUNDED,
            LimitValue::Integer(most) => Self(most),
        }
    }

    /// The quota a snapshot's word keeps: no bound where every bit of it is set.
    const fn of_word(word: LimitWord) -> Self {
        // Every bit set wraps to zero before it widens and to every bit of the wide word after, so
        // no value is compared; where the two words are one width, the two steps are none.
        Self((word.wrapping_add(1) as usize).wrapping_sub(1))
    }

    /// The quota a build's value of a limit states where no storage is sized by it: the number,
    /// or no bound where the number is `0` and the limit reads `0` as none (`zero_unbounded`), and
    /// where it is the most a limit's word holds, the last value of a build's menu.
    pub const fn from_build(value: usize, zero_unbounded: bool) -> Self {
        if (value == 0 && zero_unbounded) || value == LIMIT_WORD_MOST {
            Self::UNBOUNDED
        } else {
            Self(value)
        }
    }

    /// The build's quota of a bound: its capacity where the build sized storage by it, else
    /// `uncapped`, what the build runs with when nothing is sized.
    pub const fn of_build(capacity: Option<usize>, uncapped: Self) -> Self {
        match capacity {
            Some(capacity) => Self(capacity),
            None => uncapped,
        }
    }

    /// The quota a session opens at of a count its open reserves `capacity` for at most: `opening`,
    /// or the capacity where that is less, and no bound where nothing is sized.
    pub const fn opened(capacity: Option<usize>, opening: usize) -> Self {
        match capacity {
            Some(capacity) => Self(opening_value(opening, capacity)),
            None => Self::UNBOUNDED,
        }
    }

    /// The tighter of `self` and `other`: a holder bound by both is bound by this one. No bound
    /// is the widest quota, so it is the other whenever one of the two has a number.
    pub const fn tighter(self, other: Self) -> Self {
        if self.0 <= other.0 {
            self
        } else {
            other
        }
    }

    /// How many rows (or bytes) the storage this bound sizes is lent when its session opens
    /// (`binding_fixed = "open"`, `crate::bounded::Lent`), `self` being the value the open
    /// selected and `ceiling` the build's value of the limit.
    ///
    /// The build fixes the most memory a session may take, and a stage after it chooses within
    /// that and never adds to it, so `self` is lent where it is at most the ceiling and refused
    /// where it is more. A quota of no bound states no bound tighter than the build's own and is
    /// lent the ceiling: a build that sizes storage by the limit has no such quota in its domain,
    /// and on one whose table grows it is the growable table's "no bound of its own". A ceiling of
    /// no bound sizes nothing and is refused.
    pub const fn lent_under(self, ceiling: Self) -> Result<usize, UnlentRows> {
        let Some(ceiling) = ceiling.most() else {
            return Err(UnlentRows::NoCeiling);
        };
        match self.most() {
            None => Ok(ceiling),
            Some(value) if value <= ceiling => Ok(value),
            Some(value) => Err(UnlentRows::OverCeiling { value, ceiling }),
        }
    }
}

/// Why a bound gives the storage it sizes no length at open ([`Quota::lent_under`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlentRows {
    /// The build states no value of the limit (a build value of `0` read as no bound), so
    /// nothing sizes the storage, and storage lent at open needs a number.
    NoCeiling,
    /// The value selected is over the build's: a stage after the build only lowers it.
    OverCeiling {
        /// The value selected.
        value: usize,
        /// The build's value.
        ceiling: usize,
    },
}

impl fmt::Display for UnlentRows {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoCeiling => f.write_str(
                "the build states no value of the limit, so the storage it sizes has no length",
            ),
            Self::OverCeiling { value, ceiling } => write!(
                f,
                "{value} is over the build's {ceiling}, which a later stage may only lower"
            ),
        }
    }
}

impl core::error::Error for UnlentRows {}

impl fmt::Display for Quota {
    /// `unbounded`, or the number.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.as_value(), f)
    }
}

/// The word a statement and the build's environment name an unbounded quota by.
pub const UNBOUNDED: &str = "unbounded";

/// One value of a limit as a statement names it, whatever the limit's kind: an integer, or
/// `unbounded`. A bound reads it as a [`Quota`]; a parameter reads the integer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LimitValue {
    /// `unbounded`.
    Unbounded,
    /// An integer.
    Integer(usize),
}

impl fmt::Display for LimitValue {
    /// `unbounded`, or the number.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unbounded => f.write_str(UNBOUNDED),
            Self::Integer(value) => write!(f, "{value}"),
        }
    }
}

/// The type a limit's value is held in: a [`Quota`] for a bound, a `usize` for a parameter.
/// Sealed: an entry reads and writes the value as one word of its snapshot ([`LimitField`]), which
/// only these two are read from.
pub trait LimitValueType: sealed::OneWord + Copy + Eq + fmt::Debug + 'static {
    /// The kind of limit whose value this is.
    const KIND: LimitKind;

    /// The value as a statement names it.
    fn to_value(self) -> LimitValue;
}

mod sealed {
    /// The types whose every value is one `usize` word, bit for bit.
    pub trait OneWord {}

    impl OneWord for super::Quota {}

    impl OneWord for usize {}
}

impl LimitValueType for Quota {
    const KIND: LimitKind = LimitKind::Bound;

    fn to_value(self) -> LimitValue {
        self.as_value()
    }
}

impl LimitValueType for usize {
    const KIND: LimitKind = LimitKind::Parameter;

    fn to_value(self) -> LimitValue {
        LimitValue::Integer(self)
    }
}

/// The values of one limit a build allows a later stage to select: `unbounded` or not, and the
/// integers `least..=most` (none where `least > most`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitDomain {
    kind: LimitKind,
    unbounded: bool,
    least: usize,
    most: usize,
    /// Whether `most` is the capacity of the build rather than the end of a declared range.
    capped: bool,
    /// Whether the build keeps its own value alone ([`limit_defaults_only`]).
    pinned: bool,
}

impl LimitDomain {
    /// The domain of a bound whose capacity in this build is `capacity` (`None`: the build has
    /// none): `0..=capacity`, or every count and `unbounded`. A quota of `0` admits nothing, which
    /// is what a build that sizes a table of no rows runs with; a document that states `0` is
    /// refused by the document's own rule, not by the domain.
    pub const fn bound(capacity: Option<usize>) -> Self {
        // Every bit of a snapshot's word set is no bound, so the integers stop under it.
        Self::bound_within(capacity, LIMIT_WORD_MOST.saturating_sub(1))
    }

    /// [`Self::bound`] of a bound whose code holds no count above `most` (a counter of a narrower
    /// type): `0..=most` and `unbounded` where the build has no capacity, and no more than the
    /// capacity where it has one. A count above `most` is refused as outside its range.
    pub const fn bound_within(capacity: Option<usize>, most: usize) -> Self {
        match capacity {
            None => Self::with(LimitKind::Bound, true, 0, most, false),
            Some(capacity) if capacity <= most => {
                Self::with(LimitKind::Bound, false, 0, capacity, true)
            }
            Some(_) => Self::with(LimitKind::Bound, false, 0, most, false),
        }
    }

    /// The domain of a parameter whose declared range is `least..=most`, and no more than
    /// `capacity` where the build sizes storage by it.
    pub const fn parameter(least: usize, most: usize, capacity: Option<usize>) -> Self {
        assert!(least <= most, "a parameter's range is empty");
        match capacity {
            Some(capacity) if capacity < most => {
                Self::with(LimitKind::Parameter, false, least, capacity, true)
            }
            _ => Self::with(LimitKind::Parameter, false, least, most, false),
        }
    }

    /// The domain a build allows of a bound whose capacity is `capacity` and whose build value is
    /// `value`: [`Self::bound`], kept to `value` alone where `defaults_only`.
    pub const fn of_bound(capacity: Option<usize>, value: Quota, defaults_only: bool) -> Self {
        Self::bound(capacity).keeping(value.as_value(), defaults_only)
    }

    /// [`Self::of_bound`] of a bound whose code holds no count above `most`
    /// ([`Self::bound_within`]).
    pub const fn of_bound_within(
        capacity: Option<usize>,
        most: usize,
        value: Quota,
        defaults_only: bool,
    ) -> Self {
        Self::bound_within(capacity, most).keeping(value.as_value(), defaults_only)
    }

    /// The domain a build allows of a parameter whose range is `least..=most`, whose capacity is
    /// `capacity` and whose build value is `value`: [`Self::parameter`], kept to `value` alone
    /// where `defaults_only`.
    pub const fn of_parameter(
        least: usize,
        most: usize,
        capacity: Option<usize>,
        value: usize,
        defaults_only: bool,
    ) -> Self {
        Self::parameter(least, most, capacity).keeping(LimitValue::Integer(value), defaults_only)
    }

    /// The domain of a bound that counts what a session's open reserves memory for, whose build
    /// value is `value`: no more than `value`, the bound the build sizes for, and every count under
    /// it, a build that keeps only its defaults included, so an open lays out the few it is told to
    /// and refuses a count past the bound ([`Self::up_to`]). Kept to `value` alone where
    /// `unselected`: a build no open of which is told a count ([`limits_unselected`]).
    pub const fn of_count(capacity: Option<usize>, value: Quota, unselected: bool) -> Self {
        Self::bound(capacity)
            .up_to(value.as_value())
            .keeping(value.as_value(), unselected)
    }

    /// [`Self::of_count`] of a bound whose code holds no count above `most`.
    pub const fn of_count_within(
        capacity: Option<usize>,
        most: usize,
        value: Quota,
        unselected: bool,
    ) -> Self {
        Self::bound_within(capacity, most)
            .up_to(value.as_value())
            .keeping(value.as_value(), unselected)
    }

    /// [`Self::of_count`] of a bound a session opens at `value` of, under what the build sizes for:
    /// a statement raises it up to `capacity` as well as lowers it.
    pub const fn of_opened_count(capacity: Option<usize>, value: Quota, unselected: bool) -> Self {
        Self::bound(capacity).keeping(value.as_value(), unselected)
    }

    /// `self` with nothing past `value`, the build's own: `self` itself where `value` is
    /// `unbounded`, which every count is under. `value` must be inside `self`; a domain that
    /// leaves it out does not compile.
    pub const fn up_to(self, value: LimitValue) -> Self {
        assert!(
            self.contains(value),
            "a limit's build value is outside the domain the build allows"
        );
        match value {
            LimitValue::Unbounded => self,
            LimitValue::Integer(value) => Self {
                unbounded: false,
                most: value,
                ..self
            },
        }
    }

    /// `self` with no integer under `least`, the floor a derived limit holds (`[limit.derived]` of
    /// `deploy/wz-config.toml`), read from the build's values of the limits it is derived from: a
    /// statement under it is refused as [`Outside::Below`]. A build whose own value is under it
    /// does not compile.
    pub const fn at_least(self, least: usize) -> Self {
        assert!(
            self.unbounded || least <= self.most,
            "a limit's build value is under the least it holds"
        );
        Self {
            least: if least > self.least {
                least
            } else {
                self.least
            },
            ..self
        }
    }

    /// `self` where the build keeps every value it allows, or only `value`, the build's own, where
    /// `defaults_only`. `value` must be inside `self`; a domain that leaves it out does not compile.
    pub const fn keeping(self, value: LimitValue, defaults_only: bool) -> Self {
        assert!(
            self.contains(value),
            "a limit's build value is outside the domain the build allows"
        );
        if !defaults_only {
            return self;
        }
        match value {
            LimitValue::Unbounded => Self {
                unbounded: true,
                least: 1,
                most: 0,
                pinned: true,
                ..self
            },
            LimitValue::Integer(value) => Self {
                unbounded: false,
                least: value,
                most: value,
                pinned: true,
                ..self
            },
        }
    }

    const fn with(
        kind: LimitKind,
        unbounded: bool,
        least: usize,
        most: usize,
        capped: bool,
    ) -> Self {
        assert!(
            match kind {
                LimitKind::Bound => most < LIMIT_WORD_MOST,
                LimitKind::Parameter => word_holds(most),
            },
            "a limit's domain is past what its snapshot's word holds"
        );
        Self {
            kind,
            unbounded,
            least,
            most,
            capped,
            pinned: false,
        }
    }

    /// The kind of the limit this is a domain of.
    pub const fn kind(self) -> LimitKind {
        self.kind
    }

    /// Whether `unbounded` is allowed.
    pub const fn allows_unbounded(self) -> bool {
        self.unbounded
    }

    /// The integers allowed, `(least, most)`, or `None` where no integer is.
    pub const fn integers(self) -> Option<(usize, usize)> {
        if self.least <= self.most {
            Some((self.least, self.most))
        } else {
            None
        }
    }

    /// Whether `value` is allowed.
    pub const fn contains(self, value: LimitValue) -> bool {
        match value {
            LimitValue::Unbounded => self.unbounded,
            LimitValue::Integer(value) => self.least <= value && value <= self.most,
        }
    }

    /// Whether exactly one value is allowed, which makes the limit a constant of the build.
    pub const fn is_singleton(self) -> bool {
        if self.unbounded {
            self.least > self.most
        } else {
            self.least == self.most
        }
    }

    /// How many values a holder of the limit keeps: none where the domain is one value, whose value
    /// is then the build's, and one otherwise. The length of a [`Limited`]'s store.
    pub const fn held(self) -> usize {
        if self.is_singleton() {
            0
        } else {
            1
        }
    }

    /// The one value a domain of one value allows ([`Self::is_singleton`]): `unbounded` where it
    /// allows that, else its least integer.
    const fn only(self) -> LimitValue {
        if self.unbounded {
            LimitValue::Unbounded
        } else {
            LimitValue::Integer(self.least)
        }
    }

    /// `Ok` where `value` is allowed, else why it is not.
    pub const fn check(self, value: LimitValue) -> Result<(), Outside> {
        if self.contains(value) {
            return Ok(());
        }
        if self.pinned {
            return Err(Outside::Pinned { only: self.only() });
        }
        Err(match value {
            LimitValue::Unbounded => match self.kind {
                LimitKind::Parameter => Outside::UnboundedParameter,
                LimitKind::Bound => Outside::UnboundedOverCapacity {
                    capacity: self.most,
                },
            },
            LimitValue::Integer(value) if value < self.least => {
                Outside::Below { least: self.least }
            }
            LimitValue::Integer(_) if self.capped => Outside::OverCapacity {
                capacity: self.most,
            },
            LimitValue::Integer(_) => Outside::OutsideRange {
                least: self.least,
                most: self.most,
            },
        })
    }
}

/// Why a value is outside a limit's domain ([`LimitDomain::check`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outside {
    /// The build keeps its own value alone (`WZ_LIMIT_DOMAINS`, a target with no operating
    /// system, or a build nothing after which states a limit), and this is another.
    Pinned {
        /// The one value the build allows.
        only: LimitValue,
    },
    /// `unbounded` for a parameter, which has no such value.
    UnboundedParameter,
    /// `unbounded` for a bound the build sized storage by: its quota is at most the capacity.
    UnboundedOverCapacity {
        /// The build's capacity of the limit.
        capacity: usize,
    },
    /// An integer under the least the limit allows: `1` for a bound, the low end of a parameter's
    /// range, the floor of a derived limit ([`LimitDomain::at_least`]).
    Below {
        /// The least value allowed.
        least: usize,
    },
    /// An integer over the capacity the build sized storage by.
    OverCapacity {
        /// The build's capacity of the limit.
        capacity: usize,
    },
    /// An integer outside a parameter's declared range.
    OutsideRange {
        /// The low end of the range.
        least: usize,
        /// The high end of the range.
        most: usize,
    },
}

/// A value refused by [`Limited::select`] or [`LimitEntry::select`]: the limit, the value, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutsideLimitDomain {
    /// The limit's id, as the declaration spells it.
    pub limit: &'static str,
    /// The value refused.
    pub value: LimitValue,
    /// The domain it is outside of.
    pub domain: LimitDomain,
    /// Why.
    pub why: Outside,
}

impl fmt::Display for OutsideLimitDomain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_outside(f, self.limit, self.value, self.why)
    }
}

impl core::error::Error for OutsideLimitDomain {}

/// Why `value` is outside the domain of the limit `limit`, as a sentence: what
/// [`OutsideLimitDomain`] says, and what a document's refusal of the value says after it.
pub(crate) fn write_outside(
    f: &mut fmt::Formatter<'_>,
    limit: &str,
    value: LimitValue,
    why: Outside,
) -> fmt::Result {
    match why {
        Outside::Pinned { only } => match only {
            LimitValue::Integer(only) => write!(
                f,
                "the build fixes the limit `{limit}` at {only}; `{value}` is another value"
            ),
            LimitValue::Unbounded => write!(
                f,
                "the build fixes the limit `{limit}` at `{UNBOUNDED}`; `{value}` is another value"
            ),
        },
        Outside::UnboundedParameter => write!(
            f,
            "the limit `{limit}` is a parameter, which is never `{UNBOUNDED}`"
        ),
        Outside::UnboundedOverCapacity { capacity } => write!(
            f,
            "the build sizes the storage of the limit `{limit}` at {capacity}, so it is not \
             `{UNBOUNDED}`"
        ),
        Outside::Below { least } => write!(
            f,
            "the limit `{limit}` is at least {least}; `{value}` is less"
        ),
        Outside::OverCapacity { capacity } => write!(
            f,
            "the build sizes the storage of the limit `{limit}` at {capacity}; `{value}` is more"
        ),
        Outside::OutsideRange { least, most } => write!(
            f,
            "the limit `{limit}` is between {least} and {most}; `{value}` is outside"
        ),
    }
}

/// Whether the engine this build links lends the bytes of every parameter bound at the open
/// (`binding_fixed = "open"`), and the rows of every bound an open counts (`open_count`), from a
/// session's arena under the build's value, whatever the policy of this crate's own tables
/// (`limits-lent-at-open`). Where it does, the [`LimitSpec::CAPACITY`] of such a limit is the
/// build's value, so its domain stops there and a stage after the build only lowers it: a document
/// that states more is refused by name, not by the open's arena.
pub const LIMITS_LENT_AT_OPEN: bool = cfg!(feature = "limits-lent-at-open");

/// Whether a limit's domain keeps only the build's value: what `WZ_LIMIT_DOMAINS` states (`full`
/// keeps every value the build allows, `defaults` only its own), else whether the target has no
/// operating system or nothing after the build states a limit ([`limits_unselected`]). A value that is neither word is a compile error, not a default: the
/// assertion below judges the build's own word.
pub const fn limit_defaults_only(stated: Option<&str>) -> bool {
    match stated {
        None => cfg!(target_os = "none") || limits_unselected(None),
        Some(text) => same(text, "defaults"),
    }
}

/// Whether no stage after the build states the value of a limit: a build whose engine lends what a
/// limit bounds at the open ([`LIMITS_LENT_AT_OPEN`], which a C library's final build names) and
/// that has no door that states one (`limit-selection`). Every session of it opens under the
/// build's values, so every limit is a constant of the build, a count an open reserves memory for
/// among them ([`LimitDomain::of_count`]), and a snapshot of the limits holds no byte; unless
/// `stated`, the build's `WZ_LIMIT_DOMAINS`, keeps every value (`full`).
pub const fn limits_unselected(stated: Option<&str>) -> bool {
    LIMITS_LENT_AT_OPEN
        && !cfg!(feature = "limit-selection")
        && match stated {
            None => true,
            Some(text) => same(text, "defaults"),
        }
}

/// The value a session opens at of a parameter with an opening (`[limit.opening]` of
/// `deploy/wz-config.toml`): `opening`, or `build`, the build's value and the parameter's capacity,
/// where that is less. A config states another up to `build`.
pub const fn opening_value(opening: usize, build: usize) -> usize {
    if opening < build {
        opening
    } else {
        build
    }
}

/// The widest of `units` and `plus` more: the floor of a derived limit (`[limit.derived]` of
/// `deploy/wz-config.toml`) from the build's values of the limits it is derived from, which the
/// generated domain holds the limit to ([`LimitDomain::at_least`]).
pub const fn widest_plus(units: &[usize], plus: usize) -> usize {
    let mut widest = 0;
    let mut rest = units;
    while let Some((&unit, tail)) = rest.split_first() {
        if unit > widest {
            widest = unit;
        }
        rest = tail;
    }
    widest.saturating_add(plus)
}

/// Whether `stated` is no word or one of the two `WZ_LIMIT_DOMAINS` takes.
const fn limit_domains_word(stated: Option<&str>) -> bool {
    match stated {
        None => true,
        Some(text) => same(text, "full") || same(text, "defaults"),
    }
}

const _: () = assert!(
    limit_domains_word(option_env!("WZ_LIMIT_DOMAINS")),
    "WZ_LIMIT_DOMAINS is neither `full` nor `defaults`"
);

const fn same(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a, b) {
            ([x, a_rest @ ..], [y, b_rest @ ..]) => {
                if *x != *y {
                    return false;
                }
                a = a_rest;
                b = b_rest;
            }
            ([], []) => return true,
            _ => return false,
        }
    }
}

/// One limit a stage after the build may decide: its id, its kind, who makes it grow, its capacity
/// in this build, the values the build allows and the build's value. The generated module
/// implements it for one type per limit.
pub trait LimitSpec: 'static {
    /// The type the value is held in: [`Quota`] for a bound, `usize` for a parameter.
    type Value: LimitValueType;
    /// The limit's id, as the declaration spells it.
    const LIMIT: &'static str;
    /// Who makes the table a bound limits grow; `None` for a parameter.
    const DRIVEN: Option<Driven>;
    /// Whether the machines of the limit's scope read it from the snapshot their creator hands
    /// them, in this build. Where they still read the build's value, a value a later stage states
    /// would be taken and never read, so a reader of a document refuses a statement of the limit
    /// by name. A limit only the machines of one capability read (the declaration's `read_by`) is
    /// read in a build with that capability's feature alone, and refused the same way in another.
    const READ_FROM_SNAPSHOT: bool;
    /// The capacity this build sized storage by, or `None` where it sized none by this limit.
    const CAPACITY: Option<usize>;
    /// The values the build allows a later stage to select.
    const DOMAIN: LimitDomain;
    /// The build's value: what the code admits or runs with when no later stage states one.
    /// Always inside [`Self::DOMAIN`].
    const DEFAULT: Self::Value;
    /// How many values a [`Limited`] of the limit stores ([`LimitDomain::held`]): none where the
    /// build allows one value.
    const HELD: usize = Self::DOMAIN.held();
}

/// A limit's value, selected inside the build's domain, kept in `HELD` slots: none where the domain
/// is one value ([`LimitSpec::HELD`]), so a limit the build fixes costs its holder no byte. The
/// generated snapshots name `HELD` per limit, as `SessionPolicy` does for a policy's `Bound`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct Limited<L: LimitSpec, const HELD: usize> {
    value: [L::Value; HELD],
}

// SAFETY: `HELD` values of the limit, each `ZeroEmpty`. A limit of zero bytes holds the value zero,
// a bound that admits nothing where the build allows a choice (the build's value where it allows
// one, which no byte holds): a region's limits refuse everything until its open states them.
unsafe impl<L: LimitSpec, const HELD: usize> crate::bounded::ZeroEmpty for Limited<L, HELD> where
    L::Value: crate::bounded::ZeroEmpty
{
}

impl<L: LimitSpec, const HELD: usize> Limited<L, HELD> {
    /// `value`, when the build's domain allows it.
    pub fn select(value: L::Value) -> Result<Self, OutsideLimitDomain> {
        let stated = value.to_value();
        match L::DOMAIN.check(stated) {
            Ok(()) => Ok(Self {
                value: [value; HELD],
            }),
            Err(why) => Err(OutsideLimitDomain {
                limit: L::LIMIT,
                value: stated,
                domain: L::DOMAIN,
                why,
            }),
        }
    }

    /// The selected value. Where the build's domain is one value, that value is the build's and
    /// nothing is read: the `const` block decides the branch when the build is compiled.
    pub const fn get(&self) -> L::Value {
        if const { L::DOMAIN.is_singleton() } {
            L::DEFAULT
        } else {
            match self.value.first() {
                Some(value) => *value,
                None => L::DEFAULT,
            }
        }
    }

    /// The build's value, which the domain always holds. Read by the generated snapshots'
    /// `from_build`, the one place a snapshot of the limits starts from the build.
    pub(crate) const fn build_default() -> Self {
        Self {
            value: [L::DEFAULT; HELD],
        }
    }

    /// No value stated yet: all zero bytes, which admit nothing where the build's domain is more
    /// than one value (and are the build's value where it is one, which no byte holds). What a
    /// table that lies in a `static` holds until its creator states the session's value: a
    /// `static` of zero bytes is `.bss`, and one byte of the build's value anywhere in it puts all
    /// of it in `.data`, in flash as well as in RAM.
    pub(crate) const UNSTATED: Self = Self {
        value: [of_held(0); HELD],
    };

    /// The value a snapshot's `words` keep from the word `at` on: `HELD` words, none where the
    /// domain is one value. Read by the generated snapshots' accessors. A word past `words`, which
    /// [`LimitField`] rules out, reads as the build's value rather than stopping the program.
    pub(crate) const fn in_words(words: &[u32], at: usize) -> Self {
        let value = if HELD == 0 {
            L::DEFAULT
        } else {
            match words.split_at_checked(at) {
                Some((_, [word, ..])) => of_word(*word),
                _ => L::DEFAULT,
            }
        };
        Self {
            value: [value; HELD],
        }
    }

    /// Keeps the value in a snapshot's `words` from the word `at` on, where [`Self::in_words`]
    /// reads it: nothing where the domain is one value.
    pub(crate) const fn keep_in(&self, words: &mut [u32], at: usize) {
        if let (Some(value), Some((_, [word, ..]))) =
            (self.value.first(), words.split_at_mut_checked(at))
        {
            *word = word_of(value);
        }
    }
}

/// `held` as the value type of a limit.
const fn of_held<V: LimitValueType>(held: usize) -> V {
    // SAFETY: `LimitValueType` is sealed to `Quota`, transparent over a `usize`, and `usize`, so
    // every `usize` is a value of `V`, bit for bit, at its alignment.
    unsafe { ptr::from_ref(&held).cast::<V>().read() }
}

/// The value a snapshot's `word` keeps, of the value type of a limit.
const fn of_word<V: LimitValueType>(word: LimitWord) -> V {
    of_held(match V::KIND {
        LimitKind::Bound => Quota::of_word(word).0,
        LimitKind::Parameter => word as usize,
    })
}

/// The word `value`, inside its limit's domain, is kept in.
const fn word_of<V: LimitValueType>(value: &V) -> LimitWord {
    // SAFETY: as in `of_held`: `V` is one `usize`.
    let held = unsafe { ptr::from_ref(value).cast::<usize>().read() };
    // No integer of a domain is past the word (`LimitDomain::with`), and no bound keeps every bit.
    held as LimitWord
}

/// The word after those of `L` in the snapshot `S`: where the limit after it keeps its value, or,
/// after the last, how many words `S` keeps. Read by the generated snapshots.
pub(crate) const fn word_after<L: LimitField<S>, S>() -> usize {
    L::WORD.saturating_add(L::HELD)
}

impl<L: LimitSpec<Value = Quota>, const HELD: usize> Limited<L, HELD> {
    /// Whether the table this bound limits admits a holder that would leave `count` in it. Asked
    /// before any state changes, with the count the request would leave (`occupied + 1`, or a
    /// size), so a quota lowered under what is held keeps what is in and refuses what is new.
    /// A table that keeps its rows by a storage policy asks [`Self::admits_in`].
    pub const fn admits(&self, count: usize) -> bool {
        self.get().admits(count)
    }

    /// [`Self::admits`], asked by a table that then puts the holder in storage of the policy
    /// `P` and hands back that storage's own refusal.
    ///
    /// Where the build's domain is one value, that value is the capacity the storage was sized by
    /// and `P` enforces a capacity, the storage is the bound: it refuses the same request this
    /// would. Nothing is read or compared then, decided in a `const` block when the build is
    /// compiled, so an image that fixes the bound carries no comparison of its own. A policy that
    /// grows refuses nothing by itself, whatever the build sized by the limit, so the bound is
    /// compared there.
    pub const fn admits_in<P: Storage>(&self, count: usize) -> bool {
        if const { P::ENFORCES_CAPACITY && L::DOMAIN.is_singleton() && storage_is_the_bound::<L>() }
        {
            true
        } else {
            self.admits(count)
        }
    }
}

/// Whether the build's value of `L` is the capacity its storage was sized by, so that storage
/// that enforces its capacity refuses past the value by itself.
const fn storage_is_the_bound<L: LimitSpec<Value = Quota>>() -> bool {
    match (L::CAPACITY, L::DEFAULT.most()) {
        (Some(capacity), Some(most)) => capacity == most,
        _ => false,
    }
}

impl<L: LimitSpec, const HELD: usize> Default for Limited<L, HELD> {
    /// The build's value.
    fn default() -> Self {
        Self::build_default()
    }
}

/// A limit that is held by the snapshot `S`: which of the snapshot's words keeps its value. A
/// snapshot is one array of `u32` words, one for each of its limits whose domain is more than
/// one value, so two snapshots compare as one slice. Every entry of a table selects and reads
/// through the same two bodies, which reach the word by its index, so no limit links a function of
/// its own. The generated module implements it for every limit's type.
///
/// # Safety
///
/// `S` is `#[repr(transparent)]` over `[u32; N]`, and where [`LimitSpec::HELD`] is one, `WORD`
/// is less than `N` and no other limit of `S` keeps its value there: the word keeps the value
/// ([`LimitValueType`] is sealed to [`Quota`] and `usize`, and [`Limited`] is transparent). Where
/// the domain is one value the limit keeps no word and `WORD` is never read.
pub unsafe trait LimitField<S>: LimitSpec {
    /// The index, among the snapshot's words, of the word that keeps the limit's value.
    const WORD: usize;
}

/// A snapshot whose table names its limits by id: the text the ids of the table are kept in, each
/// after a NUL and the last followed by one ([`id_text`]). A row of the table holds its id as
/// where it lies in this text and how long it is, so no row holds a pointer.
pub trait LimitIds: 'static {
    /// The ids of the snapshot's limits, in one text.
    const IDS: &'static str;
}

/// The length of the text [`id_text`] joins `ids` into: a NUL before each id and one after the
/// last.
pub const fn id_text_len(ids: &[&str]) -> usize {
    let mut len = 1usize;
    let mut rest = ids;
    while let [id, tail @ ..] = rest {
        len = len.saturating_add(id.len()).saturating_add(1);
        rest = tail;
    }
    len
}

/// The text a table's ids are kept in ([`LimitIds::IDS`]): each of `ids` after a NUL, and a NUL
/// after the last. A build whose `LEN` is not [`id_text_len`] of `ids`, or one of whose ids holds a
/// NUL, fails to compile.
pub const fn id_text<const LEN: usize>(ids: &[&str]) -> [u8; LEN] {
    assert!(
        id_text_len(ids) == LEN,
        "the room of a table's ids is not their length"
    );
    let mut text = [0u8; LEN];
    let mut room: &mut [u8] = &mut text;
    let mut rest = ids;
    while let [id, tail @ ..] = rest {
        // The NUL before the id: the room's next byte, left as it is.
        let [_, after @ ..] = room else {
            break;
        };
        room = after;
        let mut bytes = id.as_bytes();
        while let [byte, more @ ..] = bytes {
            assert!(*byte != 0, "a limit's id holds a NUL");
            let [slot, after @ ..] = room else {
                break;
            };
            *slot = *byte;
            room = after;
            bytes = more;
        }
        rest = tail;
    }
    text
}

/// `text` as the text of a table's ids; a build whose text is not UTF-8 fails to compile.
pub const fn id_str(text: &'static [u8]) -> &'static str {
    let read = core::str::from_utf8(text);
    assert!(read.is_ok(), "a table's ids are not UTF-8");
    match read {
        Ok(text) => text,
        Err(_) => "",
    }
}

/// Whether `text` starts with `id` and a NUL after it.
const fn starts_with_id(text: &[u8], id: &[u8]) -> bool {
    let (mut text, mut id) = (text, id);
    loop {
        match (text, id) {
            ([0, ..], []) => return true,
            ([byte, text_rest @ ..], [want, id_rest @ ..]) if *byte == *want => {
                text = text_rest;
                id = id_rest;
            }
            _ => return false,
        }
    }
}

/// Where `id` lies in `text`, the text of a table's ids ([`id_text`]): the place of its first
/// byte, after a NUL and before one. A table that holds a limit its snapshot's text does not fails
/// to compile.
const fn id_at(text: &str, id: &str) -> usize {
    let id = id.as_bytes();
    let mut found = None;
    let mut at = 0usize;
    let mut rest = text.as_bytes();
    while let [byte, tail @ ..] = rest {
        at = at.saturating_add(1);
        if *byte == 0 && starts_with_id(tail, id) {
            found = Some(at);
            break;
        }
        rest = tail;
    }
    assert!(
        found.is_some(),
        "a limit of the table is not among its snapshot's ids"
    );
    match found {
        Some(at) => at,
        None => 0,
    }
}

/// One limit as a reader that names it by its id sees it, in the snapshot `S` that holds it.
pub struct LimitEntry<S: 'static> {
    row: LimitRow,
    snapshot: PhantomData<fn(&mut S)>,
}

/// What an entry knows of its limit, apart from the type of the snapshot that holds it: one
/// selection and one read serve every limit of every snapshot.
///
/// A table holds a row for each limit of its snapshot, so the row keeps each fact in the fewest
/// bytes that hold it: the three integers in the width of a snapshot's word, the word's index in the
/// integer every snapshot's words fit, and every yes-or-no in one byte of flags
/// ([`LimitRow::KIND_PARAMETER`] and the rest). [`LimitRow::domain`] and
/// [`LimitRow::capacity`] give back what [`LimitEntry::of`] was handed. The id is where it lies
/// in the text of the snapshot's ids ([`LimitIds::IDS`]), which the entry reads it from.
#[derive(Clone, Copy)]
struct LimitRow {
    /// The least integer of the domain ([`LimitDomain`]).
    least: LimitWord,
    /// The most integer of the domain.
    most: LimitWord,
    /// The capacity this build sized storage by, where [`LimitRow::HAS_CAPACITY`] is set; `0`
    /// where the build has none.
    capacity: LimitWord,
    /// The index of the word the snapshot keeps the value in ([`LimitField::WORD`]), read only
    /// where the domain is more than one value: a limit of one value keeps no word.
    word: u16,
    /// Where the id starts in the text of the snapshot's ids.
    id_at: u16,
    /// How long the id is.
    id_len: u8,
    flags: u8,
    driven: Option<Driven>,
}

// Written out rather than derived: a derive would ask `S` for each trait, and an entry holds no `S`.
impl<S> Clone for LimitEntry<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for LimitEntry<S> {}

impl<S: LimitIds> fmt::Debug for LimitEntry<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let row = &self.row;
        f.debug_struct("LimitEntry")
            .field("id", &self.id())
            .field("kind", &row.kind())
            .field("driven", &row.driven)
            .field("read_from_snapshot", &row.read_from_snapshot())
            .field("capacity", &row.capacity())
            .field("domain", &row.domain())
            .finish()
    }
}

impl<S: LimitIds> LimitEntry<S> {
    /// The entry of the limit whose type is `L`.
    pub const fn of<L: LimitField<S>>() -> Self {
        // A limit that keeps a value keeps it in one word of the snapshot's words; a word past
        // them, or a snapshot that is not words, is refused where the table is evaluated.
        assert!(
            L::HELD == 0
                || (core::mem::size_of::<Limited<L, 1>>() == core::mem::size_of::<usize>()
                    && core::mem::align_of::<S>() == core::mem::align_of::<LimitWord>()
                    && matches!(
                        core::mem::size_of::<S>().checked_div(core::mem::size_of::<LimitWord>()),
                        Some(words) if L::WORD < words
                    )),
            "a limit's word is not inside its snapshot"
        );
        Self {
            row: LimitRow::new(
                <L::Value as LimitValueType>::KIND,
                L::DRIVEN,
                L::READ_FROM_SNAPSHOT,
                L::CAPACITY,
                L::DOMAIN,
                L::WORD,
            )
            .with_id(id_at(S::IDS, L::LIMIT), L::LIMIT.len()),
            snapshot: PhantomData,
        }
    }

    /// The limit's id, as the declaration spells it ([`LimitSpec::LIMIT`]).
    // One body for every reader of an id, rather than its cut copied into each.
    #[inline(never)]
    pub fn id(&self) -> &'static str {
        // The row was made by `Self::of`, which found the id in this text, so the range is there;
        // an id is bounded by NULs, so each cut is at a character's boundary.
        let at = usize::from(self.row.id_at);
        at.checked_add(usize::from(self.row.id_len))
            .and_then(|end| S::IDS.get(at..end))
            .unwrap_or_default()
    }

    /// Whether it is a bound or a parameter.
    pub const fn kind(&self) -> LimitKind {
        self.row.kind()
    }

    /// Who makes the table a bound limits grow; `None` for a parameter ([`LimitSpec::DRIVEN`]).
    pub const fn driven(&self) -> Option<Driven> {
        self.row.driven
    }

    /// Whether, in this build, the machines of the limit's scope read it from the snapshot their
    /// creator hands them ([`LimitSpec::READ_FROM_SNAPSHOT`]).
    pub const fn read_from_snapshot(&self) -> bool {
        self.row.read_from_snapshot()
    }

    /// The capacity this build sized storage by ([`LimitSpec::CAPACITY`]).
    pub const fn capacity(&self) -> Option<usize> {
        self.row.capacity()
    }

    /// The values the build allows a later stage to select ([`LimitSpec::DOMAIN`]).
    pub const fn domain(&self) -> LimitDomain {
        self.row.domain()
    }

    /// Whether the limit's id is `id`, in a constant too: what a table the build evaluates when it
    /// is compiled finds a limit by.
    pub const fn is_named(&self, id: &str) -> bool {
        // The length first, which the row holds: a search through a table then reads the text of
        // the few ids as long as the one asked for.
        if self.row.id_len as usize != id.len() {
            return false;
        }
        let (mut own, mut asked) = (self.id_bytes(), id.as_bytes());
        loop {
            match (own, asked) {
                ([], []) => return true,
                ([byte, own_rest @ ..], [want, asked_rest @ ..]) if *byte == *want => {
                    own = own_rest;
                    asked = asked_rest;
                }
                _ => return false,
            }
        }
    }

    /// The bytes of the limit's id, in a constant too. The row was made by [`Self::of`], which found
    /// the id in this text, so the range is there.
    const fn id_bytes(&self) -> &'static [u8] {
        let Some((_, from)) = S::IDS.as_bytes().split_at_checked(self.row.id_at as usize) else {
            return &[];
        };
        match from.split_at_checked(self.row.id_len as usize) {
            Some((id, _)) => id,
            None => &[],
        }
    }

    /// Whether a stage after the build may select `value`, in a constant too: `Ok` where
    /// [`Self::select`] would take it, else why it would not. A limit no machine reads from the
    /// snapshot is not asked here; [`Self::read_from_snapshot`] answers for it.
    pub const fn admits(&self, value: LimitValue) -> Result<(), Outside> {
        match self.row.admits(value) {
            Ok(_) => Ok(()),
            Err((_, why)) => Err(why),
        }
    }

    /// Selects `value` in `snapshot`. A refusal leaves `snapshot` as it was. `None` for a limit no
    /// machine reads from the snapshot ([`Self::read_from_snapshot`]), which has no selector: a
    /// value selected in a field nothing reads would be accepted and never applied.
    pub fn select(
        &self,
        snapshot: &mut S,
        value: LimitValue,
    ) -> Option<Result<(), OutsideLimitDomain>> {
        Some(
            self.select_placed(snapshot, value)?
                .map_err(|(value, why)| OutsideLimitDomain {
                    limit: self.id(),
                    value,
                    domain: self.row.domain(),
                    why,
                }),
        )
    }

    /// [`Self::select`] with the refusal as the value judged and why, not naming the limit: a
    /// reader that holds the limit by its place reads none of the ids.
    pub fn select_placed(
        &self,
        snapshot: &mut S,
        value: LimitValue,
    ) -> Option<Result<(), (LimitValue, Outside)>> {
        if !self.row.read_from_snapshot() {
            return None;
        }
        // SAFETY: the entry was made by `Self::of` from a `LimitField<S>`, whose `WORD` is the
        // index of the limit's word in `S`, and `snapshot` is borrowed for the write.
        Some(unsafe {
            self.row
                .select_at(ptr::from_mut(snapshot).cast::<LimitWord>(), value)
        })
    }

    /// `value`, which the limit admits ([`Self::admits`]) and a reader of the snapshot reads
    /// ([`Self::read_from_snapshot`]), in `snapshot`: judged by whoever holds it, so not again.
    pub(crate) fn write_admitted(&self, snapshot: &mut S, value: LimitValue) {
        debug_assert!(self.read_from_snapshot() && self.admits(value).is_ok());
        if self.row.domain().is_singleton() {
            return;
        }
        // SAFETY: as in `Self::select_placed`, for the word of a limit whose domain is wider than
        // one value.
        unsafe {
            ptr::from_mut(snapshot)
                .cast::<LimitWord>()
                .add(self.row.word())
                .write(word_of(&Quota::of_value(value)));
        }
    }

    /// The value `snapshot` holds.
    pub fn value_in(&self, snapshot: &S) -> LimitValue {
        // SAFETY: as in `Self::select`, for a read.
        unsafe {
            self.row
                .value_at(ptr::from_ref(snapshot).cast::<LimitWord>())
        }
    }

    /// `snapshot` as its `Debug` shows it: `name`, and each limit of `entries` by its id with the
    /// value `snapshot` holds. The generated snapshots' `Debug`, whose words name no limit.
    pub(crate) fn fmt_snapshot(
        entries: &[Self],
        name: &str,
        snapshot: &S,
        f: &mut fmt::Formatter<'_>,
    ) -> fmt::Result {
        let mut out = f.debug_struct(name);
        for entry in entries {
            out.field(entry.id(), &entry.value_in(snapshot));
        }
        out.finish()
    }
}

/// `flag` where `set`, else no flag.
const fn flag(set: bool, flag: u8) -> u8 {
    if set {
        flag
    } else {
        0
    }
}

impl LimitRow {
    /// The limit's value is a parameter's (else a bound's).
    const KIND_PARAMETER: u8 = 1;
    /// A machine reads the limit from the snapshot: `false` for one no machine reads, a statement
    /// of which is refused before any value is selected.
    const READ_FROM_SNAPSHOT: u8 = 1 << 1;
    /// The build sized storage by the limit (`LimitRow::capacity` holds it).
    const HAS_CAPACITY: u8 = 1 << 2;
    /// The domain is a parameter's.
    const DOMAIN_PARAMETER: u8 = 1 << 3;
    /// The domain holds `unbounded`.
    const DOMAIN_UNBOUNDED: u8 = 1 << 4;
    /// The domain's `most` is the build's capacity.
    const DOMAIN_CAPPED: u8 = 1 << 5;
    /// The domain keeps the build's value alone.
    const DOMAIN_PINNED: u8 = 1 << 6;

    /// The row of a limit, of the facts its spec states.
    const fn new(
        kind: LimitKind,
        driven: Option<Driven>,
        read_from_snapshot: bool,
        capacity: Option<usize>,
        domain: LimitDomain,
        word: usize,
    ) -> Self {
        assert!(
            word <= u16::MAX as usize,
            "a snapshot keeps more words than a row's index reaches"
        );
        let capacity_held = match capacity {
            Some(capacity) => capacity,
            None => 0,
        };
        assert!(
            word_holds(capacity_held),
            "a limit's capacity is past what a row keeps"
        );
        let flags = flag(matches!(kind, LimitKind::Parameter), Self::KIND_PARAMETER)
            | flag(read_from_snapshot, Self::READ_FROM_SNAPSHOT)
            | flag(capacity.is_some(), Self::HAS_CAPACITY)
            | flag(
                matches!(domain.kind, LimitKind::Parameter),
                Self::DOMAIN_PARAMETER,
            )
            | flag(domain.unbounded, Self::DOMAIN_UNBOUNDED)
            | flag(domain.capped, Self::DOMAIN_CAPPED)
            | flag(domain.pinned, Self::DOMAIN_PINNED);
        Self {
            // No integer of a domain is past the word (`LimitDomain::with`), and the other two are
            // asserted above to fit.
            least: domain.least as LimitWord,
            most: domain.most as LimitWord,
            capacity: capacity_held as LimitWord,
            word: word as u16,
            id_at: 0,
            id_len: 0,
            flags,
            driven,
        }
    }

    /// The row with its id where it lies in the text of its snapshot's ids: `len` bytes from
    /// `at`.
    const fn with_id(mut self, at: usize, len: usize) -> Self {
        assert!(
            at <= u16::MAX as usize && len <= u8::MAX as usize,
            "a limit's id lies past where a row reaches in its snapshot's ids"
        );
        // Asserted above to fit.
        self.id_at = at as u16;
        self.id_len = len as u8;
        self
    }

    /// Whether `flag` is set.
    #[inline]
    const fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    /// Whether it is a bound or a parameter.
    const fn kind(&self) -> LimitKind {
        if self.has(Self::KIND_PARAMETER) {
            LimitKind::Parameter
        } else {
            LimitKind::Bound
        }
    }

    /// Whether the limit's machines read it from the snapshot.
    const fn read_from_snapshot(&self) -> bool {
        self.has(Self::READ_FROM_SNAPSHOT)
    }

    /// The capacity this build sized storage by.
    const fn capacity(&self) -> Option<usize> {
        if self.has(Self::HAS_CAPACITY) {
            Some(self.capacity as usize)
        } else {
            None
        }
    }

    /// The values the build allows a later stage to select.
    const fn domain(&self) -> LimitDomain {
        LimitDomain {
            kind: if self.has(Self::DOMAIN_PARAMETER) {
                LimitKind::Parameter
            } else {
                LimitKind::Bound
            },
            unbounded: self.has(Self::DOMAIN_UNBOUNDED),
            least: self.least as usize,
            most: self.most as usize,
            capped: self.has(Self::DOMAIN_CAPPED),
            pinned: self.has(Self::DOMAIN_PINNED),
        }
    }

    /// The index of the word the snapshot keeps the value in.
    const fn word(&self) -> usize {
        self.word as usize
    }

    /// Selects `value` in the snapshot whose words start at `base`; a refusal writes nothing.
    ///
    /// # Safety
    ///
    /// `base` points at a snapshot's words, writable, whose word `self.word` keeps the limit's
    /// value.
    unsafe fn select_at(
        &self,
        base: *mut LimitWord,
        value: LimitValue,
    ) -> Result<(), (LimitValue, Outside)> {
        let word = self.admits(value)?;
        if !self.domain().is_singleton() {
            // SAFETY: the caller's contract.
            unsafe { base.add(self.word()).write(word) };
        }
        Ok(())
    }

    /// The value the snapshot whose words start at `base` holds: the domain's one value where it
    /// is one, else the word the limit keeps, read as the limit's kind.
    ///
    /// # Safety
    ///
    /// `base` points at a snapshot's words, whose word `self.word` keeps the limit's value.
    unsafe fn value_at(&self, base: *const LimitWord) -> LimitValue {
        let domain = self.domain();
        if domain.is_singleton() {
            return domain.only();
        }
        // SAFETY: the caller's contract.
        let word = unsafe { base.add(self.word()).read() };
        match self.kind() {
            LimitKind::Bound => Quota::of_word(word).as_value(),
            LimitKind::Parameter => LimitValue::Integer(word as usize),
        }
    }

    /// The word `value` is kept in where the domain allows it, else the value as it was judged and
    /// why it was refused. A bound states the value as its quota does, so every bit set is
    /// `unbounded`; a parameter has no `unbounded`, refused before its domain is asked, whatever
    /// the domain keeps.
    const fn admits(&self, value: LimitValue) -> Result<LimitWord, (LimitValue, Outside)> {
        let (stated, word) = match (self.kind(), value) {
            (LimitKind::Bound, _) => {
                let quota = Quota::of_value(value);
                (quota.as_value(), word_of(&quota))
            }
            (LimitKind::Parameter, LimitValue::Integer(integer)) => (value, word_of(&integer)),
            (LimitKind::Parameter, LimitValue::Unbounded) => {
                return Err((value, Outside::UnboundedParameter));
            }
        };
        match self.domain().check(stated) {
            Ok(()) => Ok(word),
            Err(why) => Err((stated, why)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bound of a build that sized no storage by it: every quota, `unbounded` the build's.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Open;

    impl LimitSpec for Open {
        type Value = Quota;
        const LIMIT: &'static str = "TEST_OPEN";
        const DRIVEN: Option<Driven> = Some(Driven::Remote);
        const READ_FROM_SNAPSHOT: bool = true;
        const CAPACITY: Option<usize> = None;
        const DOMAIN: LimitDomain = LimitDomain::bound(Self::CAPACITY);
        const DEFAULT: Quota = Quota::UNBOUNDED;
    }

    /// A bound of a build that sized a table of 8 rows by it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Sized8;

    impl LimitSpec for Sized8 {
        type Value = Quota;
        const LIMIT: &'static str = "TEST_SIZED";
        const DRIVEN: Option<Driven> = Some(Driven::Local);
        const READ_FROM_SNAPSHOT: bool = false;
        const CAPACITY: Option<usize> = Some(8);
        const DOMAIN: LimitDomain = LimitDomain::bound(Self::CAPACITY);
        const DEFAULT: Quota = Quota::of_build(Self::CAPACITY, Quota::UNBOUNDED);
    }

    /// A parameter in `1..=64` the build keeps at its own 4 alone.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Pinned4;

    impl LimitSpec for Pinned4 {
        type Value = usize;
        const LIMIT: &'static str = "TEST_PINNED";
        const DRIVEN: Option<Driven> = None;
        const READ_FROM_SNAPSHOT: bool = true;
        const CAPACITY: Option<usize> = None;
        const DOMAIN: LimitDomain =
            LimitDomain::parameter(1, 64, None).keeping(LimitValue::Integer(4), true);
        const DEFAULT: usize = 4;
    }

    /// A bound of a build that sized a table of 8 rows by it, read from the snapshot.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Read8;

    impl LimitSpec for Read8 {
        type Value = Quota;
        const LIMIT: &'static str = "TEST_READ";
        const DRIVEN: Option<Driven> = Some(Driven::Local);
        const READ_FROM_SNAPSHOT: bool = true;
        const CAPACITY: Option<usize> = Some(8);
        const DOMAIN: LimitDomain = LimitDomain::bound(Self::CAPACITY);
        const DEFAULT: Quota = Quota::of_build(Self::CAPACITY, Quota::UNBOUNDED);
    }

    /// A parameter in `1..=64` whose every value the build leaves to a later stage.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Range64;

    impl LimitSpec for Range64 {
        type Value = usize;
        const LIMIT: &'static str = "TEST_RANGE";
        const DRIVEN: Option<Driven> = None;
        const READ_FROM_SNAPSHOT: bool = true;
        const CAPACITY: Option<usize> = None;
        const DOMAIN: LimitDomain = LimitDomain::parameter(1, 64, None);
        const DEFAULT: usize = 4;
    }

    /// A snapshot laid out as the generated ones are: one word for each limit whose domain is more
    /// than one value, in the order of its limits.
    #[derive(Clone, Copy, PartialEq, Eq)]
    #[repr(transparent)]
    struct Snapshot {
        words: [u32; SNAPSHOT_WORDS],
    }

    const SNAPSHOT_WORDS: usize = word_after::<Pinned4, Snapshot>();

    const SNAPSHOT_IDS: [&str; 5] = [
        Open::LIMIT,
        Sized8::LIMIT,
        Read8::LIMIT,
        Range64::LIMIT,
        Pinned4::LIMIT,
    ];

    const SNAPSHOT_ID_TEXT: [u8; id_text_len(&SNAPSHOT_IDS)] = id_text(&SNAPSHOT_IDS);

    impl LimitIds for Snapshot {
        const IDS: &'static str = id_str(&SNAPSHOT_ID_TEXT);
    }

    static SNAPSHOT_LIMITS: [LimitEntry<Snapshot>; 5] = [
        LimitEntry::of::<Open>(),
        LimitEntry::of::<Sized8>(),
        LimitEntry::of::<Read8>(),
        LimitEntry::of::<Range64>(),
        LimitEntry::of::<Pinned4>(),
    ];

    impl Snapshot {
        fn build() -> Self {
            let mut snapshot = Self {
                words: [0; SNAPSHOT_WORDS],
            };
            snapshot.keep(&Limited::<Open, { Open::HELD }>::build_default());
            snapshot.keep(&Limited::<Sized8, { Sized8::HELD }>::build_default());
            snapshot.keep(&Limited::<Read8, { Read8::HELD }>::build_default());
            snapshot.keep(&Limited::<Range64, { Range64::HELD }>::build_default());
            snapshot.keep(&Limited::<Pinned4, { Pinned4::HELD }>::build_default());
            snapshot
        }

        fn limit<L: LimitField<Self>, const HELD: usize>(&self) -> Limited<L, HELD> {
            Limited::in_words(&self.words, L::WORD)
        }

        fn keep<L: LimitField<Self>, const HELD: usize>(&mut self, held: &Limited<L, HELD>) {
            held.keep_in(&mut self.words, L::WORD);
        }

        fn open(&self) -> Quota {
            self.limit::<Open, { Open::HELD }>().get()
        }

        fn sized(&self) -> Quota {
            self.limit::<Sized8, { Sized8::HELD }>().get()
        }

        fn read(&self) -> Quota {
            self.limit::<Read8, { Read8::HELD }>().get()
        }

        fn range(&self) -> usize {
            self.limit::<Range64, { Range64::HELD }>().get()
        }

        fn pinned(&self) -> usize {
            self.limit::<Pinned4, { Pinned4::HELD }>().get()
        }
    }

    impl fmt::Debug for Snapshot {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            LimitEntry::fmt_snapshot(&SNAPSHOT_LIMITS, "Snapshot", self, f)
        }
    }

    // SAFETY: `Snapshot` is transparent over its words, and each `WORD` follows the words of the
    // limits before it, inside `SNAPSHOT_WORDS`.
    unsafe impl LimitField<Snapshot> for Open {
        const WORD: usize = 0;
    }

    // SAFETY: as above.
    unsafe impl LimitField<Snapshot> for Sized8 {
        const WORD: usize = word_after::<Open, Snapshot>();
    }

    // SAFETY: as above.
    unsafe impl LimitField<Snapshot> for Read8 {
        const WORD: usize = word_after::<Sized8, Snapshot>();
    }

    // SAFETY: as above.
    unsafe impl LimitField<Snapshot> for Range64 {
        const WORD: usize = word_after::<Read8, Snapshot>();
    }

    // SAFETY: as above.
    unsafe impl LimitField<Snapshot> for Pinned4 {
        const WORD: usize = word_after::<Range64, Snapshot>();
    }

    /// An entry gives back each fact of its limit's spec it was made of, a bound's and a
    /// parameter's, with a capacity and without, read from the snapshot and not, a range and a
    /// domain kept to one value, in a row of six words. Turned red by a flag of the row read as
    /// another, a capacity read as none, or a row that widens.
    #[test]
    fn an_entry_gives_back_what_its_spec_states() {
        fn facts<L: LimitField<Snapshot>>() {
            let entry = LimitEntry::<Snapshot>::of::<L>();
            assert_eq!(entry.id(), L::LIMIT);
            assert_eq!(
                entry.kind(),
                <L::Value as LimitValueType>::KIND,
                "{}",
                L::LIMIT
            );
            assert_eq!(entry.driven(), L::DRIVEN, "{}", L::LIMIT);
            assert_eq!(
                entry.read_from_snapshot(),
                L::READ_FROM_SNAPSHOT,
                "{}",
                L::LIMIT
            );
            assert_eq!(entry.capacity(), L::CAPACITY, "{}", L::LIMIT);
            assert_eq!(entry.domain(), L::DOMAIN, "{}", L::LIMIT);
        }
        facts::<Open>();
        facts::<Sized8>();
        facts::<Read8>();
        facts::<Range64>();
        facts::<Pinned4>();
        assert!(
            core::mem::size_of::<LimitEntry<Snapshot>>() <= 3 * core::mem::size_of::<u32>() + 8,
            "a row is three integers and eight bytes of the rest, its id among them"
        );
    }

    /// An id is found in the text of a table's ids only whole, between two NULs, so an id that
    /// ends or starts another is told from it, and each is read back as it was joined. Turned red
    /// by a search that matches inside another id.
    #[test]
    fn an_id_is_found_whole_in_the_text_of_its_tables_ids() {
        const IDS: [&str; 4] = ["MAX_A", "SESSION_MAX_A", "MAX", "A"];
        const TEXT: [u8; id_text_len(&IDS)] = id_text(&IDS);
        let text = id_str(&TEXT);
        assert_eq!(text, "\0MAX_A\0SESSION_MAX_A\0MAX\0A\0");
        for id in IDS {
            let at = id_at(text, id);
            assert_eq!(text.get(at..at + id.len()), Some(id));
            assert_eq!(text.get(at - 1..at), Some("\0"), "{id}");
            assert_eq!(
                text.get(at + id.len()..at + id.len() + 1),
                Some("\0"),
                "{id}"
            );
        }
        assert_eq!(id_at(text, "A"), text.len() - 2);
        assert_eq!(id_text_len(&[]), 1);
    }

    /// A count's domain is every count up to the build's value, whatever the build keeps of its
    /// defaults: a few is selectable and one past the value is not, and an `unbounded` build
    /// value leaves the bound's whole domain. Turned red by a count domain pinned to the build's
    /// value, or one left open past it.
    #[test]
    fn a_counts_domain_is_every_count_up_to_the_builds_value() {
        let count = LimitDomain::of_count(None, Quota::at_most(8), false);
        assert!(count.contains(LimitValue::Integer(0)));
        assert!(count.contains(LimitValue::Integer(1)));
        assert!(count.contains(LimitValue::Integer(8)));
        assert!(!count.contains(LimitValue::Integer(9)));
        assert!(!count.contains(LimitValue::Unbounded));
        let within = LimitDomain::of_count_within(None, 65535, Quota::at_most(8), false);
        assert!(within.contains(LimitValue::Integer(2)));
        assert!(!within.contains(LimitValue::Integer(9)));
        let pinned = LimitDomain::of_bound(None, Quota::at_most(8), true);
        assert!(
            !pinned.contains(LimitValue::Integer(1)),
            "CONTROL: a defaults-only bound keeps its value alone"
        );
        let unbounded = LimitDomain::of_count(None, Quota::UNBOUNDED, false);
        assert!(unbounded.contains(LimitValue::Unbounded));
        assert!(unbounded.contains(LimitValue::Integer(1000)));
    }

    /// A count no stage after the build states is the build's value, and no byte holds it. Turned
    /// red by a count's domain that keeps the counts under its value there.
    #[test]
    fn a_count_no_stage_states_is_the_builds_value_alone() {
        for domain in [
            LimitDomain::of_count(None, Quota::at_most(8), true),
            LimitDomain::of_count_within(None, 65535, Quota::at_most(8), true),
        ] {
            assert!(domain.is_singleton());
            assert_eq!(domain.held(), 0);
            assert!(domain.contains(LimitValue::Integer(8)));
            assert_eq!(
                domain.check(LimitValue::Integer(7)),
                Err(Outside::Pinned {
                    only: LimitValue::Integer(8)
                })
            );
        }
    }

    /// A limit whose domain is more than one value keeps one word, after the limits before it,
    /// and one of one value keeps none, so the snapshot is its words and no padding. Turned red by
    /// a word kept for a limit of one value, or two limits that share a word.
    #[test]
    fn a_snapshot_keeps_one_word_for_each_limit_left_open_and_none_for_one_value() {
        assert_eq!(
            [
                <Open as LimitField<Snapshot>>::WORD,
                <Sized8 as LimitField<Snapshot>>::WORD,
                <Read8 as LimitField<Snapshot>>::WORD,
                <Range64 as LimitField<Snapshot>>::WORD,
            ],
            [0, 1, 2, 3]
        );
        assert_eq!(SNAPSHOT_WORDS, 4, "the pinned limit keeps no word");
        assert_eq!(
            core::mem::size_of::<Snapshot>(),
            4 * core::mem::size_of::<u32>()
        );
        let mut snapshot = Snapshot::build();
        assert_eq!(snapshot.words, [u32::MAX, 8, 8, 4], "the build's values");
        snapshot.keep(&Limited::<Range64, { Range64::HELD }>::select(9).expect("inside"));
        assert_eq!(snapshot.words, [u32::MAX, 8, 8, 9]);
        snapshot.keep(&Limited::<Pinned4, { Pinned4::HELD }>::build_default());
        assert_eq!(
            snapshot.words,
            [u32::MAX, 8, 8, 9],
            "one value keeps nothing"
        );
        assert_eq!(snapshot.range(), 9);
        assert_eq!(snapshot.pinned(), 4);
    }

    /// A word past a snapshot's words reads as the build's value and keeps nothing, where an index
    /// would stop the program; both are evaluated in a `const` too, as the generated snapshots are.
    /// Turned red by indexing `words` at `at` in `in_words` or `keep_in`.
    #[test]
    fn a_word_past_the_snapshots_words_reads_the_build_value_and_keeps_nothing() {
        type Range = Limited<Range64, { Range64::HELD }>;
        const READ: usize = Range::in_words(&[7, 9], 1).get();
        const KEPT: [u32; 2] = {
            let mut words = [7; 2];
            Range::build_default().keep_in(&mut words, 1);
            Range::build_default().keep_in(&mut words, 2);
            words
        };
        assert_eq!(READ, 9);
        assert_eq!(KEPT, [7, 4], "the build's value of the limit");

        let mut words = [7_u32; 2];
        assert_eq!(
            Range::in_words(&words, 2).get(),
            Range64::DEFAULT,
            "past the words"
        );
        assert_eq!(
            Range::in_words(&words, 1).get(),
            7,
            "CONTROL: a word inside is read"
        );
        let held = Range::select(9).expect("inside");
        held.keep_in(&mut words, 2);
        assert_eq!(words, [7, 7], "nothing kept past the words");
        held.keep_in(&mut words, 1);
        assert_eq!(words, [7, 9], "CONTROL: a word inside keeps it");
    }

    /// Two snapshots are equal where every limit holds the same value: the words compare as one
    /// slice. Turned red by a comparison that misses a word.
    #[test]
    fn two_snapshots_are_equal_where_every_limit_holds_the_same_value() {
        let build = Snapshot::build();
        let mut other = build;
        assert_eq!(other, build);
        other.keep(&Limited::<Open, { Open::HELD }>::select(Quota::at_most(3)).expect("inside"));
        assert_ne!(other, build, "the first word");
        other = build;
        other.keep(&Limited::<Range64, { Range64::HELD }>::select(5).expect("inside"));
        assert_ne!(other, build, "the last word");
        other.keep(&Limited::<Range64, { Range64::HELD }>::select(4).expect("inside"));
        assert_eq!(other, build, "the same values again");
    }

    /// A snapshot's `Debug` names each limit by its id with the value it holds, as its words do
    /// not. Turned red by a `Debug` that shows the words.
    #[test]
    fn a_snapshot_shows_each_limit_by_its_id() {
        let mut snapshot = Snapshot::build();
        snapshot.keep(&Limited::<Open, { Open::HELD }>::select(Quota::at_most(5)).expect("in"));
        assert_eq!(
            std::format!("{snapshot:?}"),
            "Snapshot { TEST_OPEN: Integer(5), TEST_SIZED: Integer(8), TEST_READ: Integer(8), \
             TEST_RANGE: Integer(4), TEST_PINNED: Integer(4) }"
        );
    }

    #[test]
    fn a_quota_admits_up_to_its_bound_and_unbounded_admits_every_count() {
        let three = Quota::at_most(3);
        assert!(three.admits(3));
        assert!(!three.admits(4));
        assert_eq!(three.most(), Some(3));
        assert!(Quota::at_most(0).admits(0));
        assert!(!Quota::at_most(0).admits(1));
        assert!(Quota::UNBOUNDED.admits(usize::MAX));
        assert_eq!(Quota::UNBOUNDED.most(), None);
        // A quota of every count a `usize` holds is no bound: the two are one value.
        assert_eq!(Quota::at_most(usize::MAX), Quota::UNBOUNDED);
        assert_eq!(std::format!("{}", Quota::UNBOUNDED), "unbounded");
        assert_eq!(std::format!("{three}"), "3");
    }

    #[test]
    fn a_build_value_of_zero_is_no_bound_only_where_the_limit_reads_it_so() {
        assert_eq!(Quota::from_build(0, true), Quota::UNBOUNDED);
        assert_eq!(Quota::from_build(0, false), Quota::at_most(0));
        assert_eq!(Quota::from_build(5, true), Quota::at_most(5));
        assert_eq!(
            Quota::of_build(Some(8), Quota::UNBOUNDED),
            Quota::at_most(8)
        );
        assert_eq!(Quota::of_build(None, Quota::UNBOUNDED), Quota::UNBOUNDED);
    }

    #[test]
    fn the_tighter_of_two_quotas_is_the_smaller_and_no_bound_is_the_widest() {
        let unbounded = Quota::UNBOUNDED;
        assert!(unbounded.is(Quota::UNBOUNDED) && Quota::at_most(4).is(Quota::at_most(4)));
        assert!(!unbounded.is(Quota::at_most(4)) && !Quota::at_most(4).is(Quota::at_most(3)));
        assert_eq!(unbounded.tighter(unbounded), unbounded, "neither bounds");
        assert_eq!(unbounded.tighter(Quota::at_most(4)), Quota::at_most(4));
        assert_eq!(Quota::at_most(4).tighter(unbounded), Quota::at_most(4));
        assert_eq!(
            Quota::at_most(3).tighter(Quota::at_most(4)),
            Quota::at_most(3)
        );
        assert_eq!(
            Quota::at_most(4).tighter(Quota::at_most(3)),
            Quota::at_most(3)
        );
        assert_eq!(
            Quota::at_most(0).tighter(unbounded),
            Quota::at_most(0),
            "a quota that admits nothing is the tightest"
        );
    }

    #[test]
    fn a_bound_with_no_capacity_allows_unbounded_and_every_count() {
        let domain = Open::DOMAIN;
        assert_eq!(domain.kind(), LimitKind::Bound);
        assert!(domain.allows_unbounded());
        assert!(domain.contains(LimitValue::Unbounded));
        assert!(domain.contains(LimitValue::Integer(0)));
        assert!(domain.contains(LimitValue::Integer(1 << 20)));
        assert!(!domain.is_singleton());
        assert_eq!(Open::HELD, 1);
    }

    #[test]
    fn a_bound_with_a_capacity_allows_up_to_it_and_names_it_past_it() {
        let domain = Sized8::DOMAIN;
        assert!(!domain.allows_unbounded());
        assert_eq!(domain.integers(), Some((0, 8)));
        assert_eq!(domain.check(LimitValue::Integer(8)), Ok(()));
        assert_eq!(
            domain.check(LimitValue::Integer(9)),
            Err(Outside::OverCapacity { capacity: 8 })
        );
        assert_eq!(
            domain.check(LimitValue::Unbounded),
            Err(Outside::UnboundedOverCapacity { capacity: 8 })
        );
        assert_eq!(Sized8::DEFAULT, Quota::at_most(8));
        // A table of no rows has the one quota that admits nothing.
        let none = LimitDomain::bound(Some(0));
        assert!(none.is_singleton());
        assert!(none.contains(LimitValue::Integer(0)));
    }

    #[test]
    fn a_bound_its_code_holds_in_a_narrower_count_stops_there() {
        let open = LimitDomain::bound_within(None, 65535);
        assert!(open.allows_unbounded());
        assert!(open.contains(LimitValue::Integer(65535)));
        assert_eq!(
            open.check(LimitValue::Integer(65536)),
            Err(Outside::OutsideRange {
                least: 0,
                most: 65535
            })
        );
        // A capacity under the count is the capacity; one over it is the count.
        assert_eq!(
            LimitDomain::bound_within(Some(8), 65535).check(LimitValue::Integer(9)),
            Err(Outside::OverCapacity { capacity: 8 })
        );
        assert_eq!(
            LimitDomain::bound_within(Some(70000), 65535).integers(),
            Some((0, 65535))
        );
        assert_eq!(
            LimitDomain::bound(None),
            LimitDomain::bound_within(None, u32::MAX as usize - 1)
        );
    }

    /// A limit is kept in one width on every target: a bound of the most integer its domain holds
    /// and one of none are told apart and read back whole, the most a word holds is no bound as a
    /// statement and as a build's value, and a count past it is refused and not cut. Turned red by a
    /// word widened as it stands, whose no bound would be a number, or by a domain that ends at the
    /// target's own width.
    #[test]
    fn a_bound_is_told_from_none_and_a_count_past_a_word_is_refused() {
        let open = LimitEntry::<Snapshot>::of::<Open>();
        let mut snapshot = Snapshot::build();
        let mut select = |value| {
            open.select(&mut snapshot, value)
                .expect("a limit read from the snapshot has a selector")
                .map(|()| (open.value_in(&snapshot), snapshot.open()))
        };
        let most = u32::MAX as usize;
        for bound in [0, 1, 1 << 31, most - 1] {
            assert_eq!(
                select(LimitValue::Integer(bound)),
                Ok((LimitValue::Integer(bound), Quota::at_most(bound)))
            );
        }
        for none in [LimitValue::Unbounded, LimitValue::Integer(most)] {
            assert_eq!(
                select(none),
                Ok((LimitValue::Unbounded, Quota::UNBOUNDED)),
                "{none}"
            );
        }
        assert_eq!(Quota::from_build(most, false), Quota::UNBOUNDED);
        assert_eq!(Quota::from_build(most - 1, false), Quota::at_most(most - 1));
        #[cfg(target_pointer_width = "64")]
        for past in [most + 1, usize::MAX - 1] {
            let refused = select(LimitValue::Integer(past)).unwrap_err();
            assert_eq!(
                refused.why,
                Outside::OutsideRange {
                    least: 0,
                    most: most - 1
                }
            );
        }
        let parameter = LimitDomain::parameter(0, most, None);
        assert!(parameter.contains(LimitValue::Integer(most)));
    }

    /// A domain whose integers a word cannot keep does not compile. Turned red by a domain made of
    /// any width.
    #[cfg(target_pointer_width = "64")]
    #[test]
    #[should_panic(expected = "a limit's domain is past what its snapshot's word holds")]
    fn a_domain_past_a_snapshots_word_is_refused() {
        let _ = LimitDomain::parameter(0, u32::MAX as usize + 1, None);
    }

    #[test]
    fn a_parameter_is_never_unbounded_and_stays_in_its_range_and_capacity() {
        let domain = LimitDomain::parameter(1, 64, None);
        assert_eq!(domain.kind(), LimitKind::Parameter);
        assert_eq!(
            domain.check(LimitValue::Unbounded),
            Err(Outside::UnboundedParameter)
        );
        assert_eq!(
            domain.check(LimitValue::Integer(0)),
            Err(Outside::Below { least: 1 })
        );
        assert_eq!(
            domain.check(LimitValue::Integer(65)),
            Err(Outside::OutsideRange { least: 1, most: 64 })
        );
        let sized = LimitDomain::parameter(1, 64, Some(24));
        assert_eq!(sized.integers(), Some((1, 24)));
        assert_eq!(
            sized.check(LimitValue::Integer(25)),
            Err(Outside::OverCapacity { capacity: 24 })
        );
        // A capacity above the range leaves the range as it is.
        assert_eq!(
            LimitDomain::parameter(1, 64, Some(100)).integers(),
            Some((1, 64))
        );
    }

    /// A derived limit's floor: under it is refused as below and the floor itself is the control;
    /// a floor under the domain's own least leaves the domain as it was, and a domain kept to the
    /// build's value keeps that value alone. Turned red by a floor that keeps the lower least, or
    /// by a widest that is not the widest of its sources.
    #[test]
    fn a_derived_floor_refuses_under_it_and_holds_it() {
        let least = widest_plus(&[2048, 8192, 4096], 2);
        assert_eq!(least, 8194);
        let floored = LimitDomain::bound(None).at_least(least);
        assert_eq!(floored.check(LimitValue::Integer(8194)), Ok(()));
        assert_eq!(
            floored.check(LimitValue::Integer(8193)),
            Err(Outside::Below { least: 8194 })
        );
        assert!(floored.allows_unbounded());
        assert_eq!(
            LimitDomain::parameter(4, 64, None).at_least(2).integers(),
            Some((4, 64))
        );
        let kept = LimitDomain::of_bound(None, Quota::at_most(9000), true).at_least(least);
        assert!(kept.is_singleton());
        assert_eq!(kept.check(LimitValue::Integer(9000)), Ok(()));
        assert!(matches!(
            kept.check(LimitValue::Integer(least)),
            Err(Outside::Pinned { .. })
        ));
        assert_eq!(widest_plus(&[], 2), 2);
        assert_eq!(widest_plus(&[usize::MAX], 2), usize::MAX);
    }

    /// A count a session opens at under what the build sizes for is stated up to that size, and in a
    /// build no session of which is told a count it is kept to what a session opens at. Turned red by
    /// a domain that ends at the opening.
    #[test]
    fn an_opened_counts_domain_is_every_count_up_to_the_capacity() {
        let opened = Quota::opened(Some(1024), 16);
        assert_eq!(opened, Quota::at_most(16));
        assert_eq!(Quota::opened(Some(8), 16), Quota::at_most(8));
        assert_eq!(Quota::opened(None, 16), Quota::UNBOUNDED);
        let count = LimitDomain::of_opened_count(Some(1024), opened, false);
        for value in [0, 16, 17, 1024] {
            assert_eq!(count.check(LimitValue::Integer(value)), Ok(()));
        }
        assert_eq!(
            count.check(LimitValue::Integer(1025)),
            Err(Outside::OverCapacity { capacity: 1024 })
        );
        let kept = LimitDomain::of_opened_count(Some(1024), opened, true);
        assert!(kept.is_singleton());
        assert_eq!(kept.check(LimitValue::Integer(16)), Ok(()));
    }

    /// A parameter with an opening opens at it under a larger build value, which is its capacity:
    /// the domain runs up to the capacity, so a statement raises the session's value to it and no
    /// further, and a build whose value is under the opening opens at its own. A build that keeps
    /// its defaults alone keeps the opening. Turned red by an opening that is not the lesser of the
    /// two, or by a capacity that does not cap the range.
    #[test]
    fn an_opening_is_the_lesser_of_it_and_the_capacity_the_domain_runs_to() {
        assert_eq!(opening_value(2048, 8192), 2048);
        assert_eq!(opening_value(2048, 2048), 2048);
        assert_eq!(opening_value(2048, 1024), 1024);
        let opened = opening_value(2048, 8192);
        let domain = LimitDomain::of_parameter(1, 65535, Some(8192), opened, false);
        assert_eq!(domain.integers(), Some((1, 8192)));
        assert_eq!(domain.check(LimitValue::Integer(8192)), Ok(()));
        assert!(domain.check(LimitValue::Integer(8193)).is_err());
        let kept = LimitDomain::of_parameter(1, 65535, Some(8192), opened, true);
        assert!(kept.is_singleton());
        assert_eq!(kept.check(LimitValue::Integer(2048)), Ok(()));
    }

    #[test]
    fn a_domain_kept_to_the_build_value_is_one_value_and_held_in_no_byte() {
        assert!(Pinned4::DOMAIN.is_singleton());
        assert_eq!(Pinned4::HELD, 0);
        assert_eq!(
            core::mem::size_of::<Limited<Pinned4, { Pinned4::HELD }>>(),
            0
        );
        assert_eq!(
            Pinned4::DOMAIN.check(LimitValue::Integer(5)),
            Err(Outside::Pinned {
                only: LimitValue::Integer(4)
            })
        );
        assert_eq!(Limited::<Pinned4, 0>::default().get(), 4);
        let unbounded = LimitDomain::bound(None).keeping(LimitValue::Unbounded, true);
        assert!(unbounded.is_singleton());
        assert!(unbounded.contains(LimitValue::Unbounded));
        assert!(!unbounded.contains(LimitValue::Integer(3)));
        // The refusal names the value the build keeps, so a reader that holds no domain can say it.
        assert_eq!(
            unbounded.check(LimitValue::Integer(3)),
            Err(Outside::Pinned {
                only: LimitValue::Unbounded
            })
        );
        // Without the rule the domain is what the build allows.
        assert_eq!(
            LimitDomain::bound(None).keeping(LimitValue::Unbounded, false),
            LimitDomain::bound(None)
        );
    }

    #[test]
    fn an_unstated_limit_is_zero_bytes_and_admits_nothing_until_a_value_is_stated() {
        let unstated = Limited::<Sized8, 1>::UNSTATED;
        // SAFETY: `Limited` is transparent over one `Quota`, a `usize`, of which zero is a value.
        assert_eq!(unstated, unsafe {
            core::mem::zeroed::<Limited<Sized8, 1>>()
        });
        assert_eq!(unstated.get(), Quota::at_most(0));
        assert!(!unstated.admits(1));
        assert!(Limited::<Sized8, 1>::build_default().admits(1));
        // Where the domain is one value nothing is held, and the build's value is read.
        assert_eq!(Limited::<Pinned4, 0>::UNSTATED.get(), 4);
    }

    #[test]
    #[should_panic(expected = "outside the domain the build allows")]
    fn a_build_value_outside_the_domain_is_refused() {
        LimitDomain::parameter(1, 16, None).keeping(LimitValue::Integer(17), false);
    }

    /// A bound of a row's own bytes the build fixes at that room is left to the rows of a policy
    /// that refuses past it, and compared in a table whose rows grow, which would keep any length.
    /// Turned red by an `admits_in` that reads the build alone and not the policy. A caller that
    /// names no storage is compared too: the bound cannot tell what would refuse in its place.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_bound_the_build_fixes_is_compared_where_the_rows_grow() {
        use crate::bounded::{Heap, Static};

        struct Fixed8;
        impl LimitSpec for Fixed8 {
            type Value = Quota;
            const LIMIT: &'static str = "TEST_FIXED";
            const DRIVEN: Option<Driven> = Some(Driven::Remote);
            const READ_FROM_SNAPSHOT: bool = true;
            const CAPACITY: Option<usize> = Some(8);
            const DOMAIN: LimitDomain =
                LimitDomain::bound(Self::CAPACITY).keeping(LimitValue::Integer(8), true);
            const DEFAULT: Quota = Quota::at_most(8);
        }

        let fixed = Limited::<Fixed8, { Fixed8::HELD }>::build_default();
        assert_eq!(core::mem::size_of_val(&fixed), 0, "held in no byte");
        assert!(fixed.admits_in::<Heap>(8));
        assert!(!fixed.admits_in::<Heap>(9));
        assert!(!fixed.admits(9), "no storage is named to refuse it");
        assert!(fixed.admits_in::<Static>(9), "left to the row's own room");
        let open = Limited::<Sized8, 1>::select(Quota::at_most(2)).expect("inside");
        assert!(!open.admits_in::<Static>(3), "a stated bound is compared");
    }

    #[test]
    fn a_quota_is_held_in_one_word_and_a_selection_outside_the_domain_is_refused() {
        assert_eq!(core::mem::size_of::<Quota>(), core::mem::size_of::<usize>());
        let refused = Limited::<Sized8, 1>::select(Quota::at_most(9)).unwrap_err();
        assert_eq!(refused.limit, "TEST_SIZED");
        assert_eq!(
            std::format!("{refused}"),
            "the build sizes the storage of the limit `TEST_SIZED` at 8; `9` is more"
        );
        assert_eq!(
            Limited::<Sized8, 1>::select(Quota::at_most(2)).map(|held| held.get()),
            Ok(Quota::at_most(2))
        );
    }

    #[test]
    fn an_entry_selects_by_the_value_a_statement_names_and_reads_it_back() {
        let mut snapshot = Snapshot::build();
        let open = LimitEntry::<Snapshot>::of::<Open>();
        let sized = LimitEntry::<Snapshot>::of::<Sized8>();
        assert_eq!(open.id(), "TEST_OPEN");
        assert_eq!(open.driven(), Some(Driven::Remote));
        // An entry carries whether the limit's machines read the snapshot, as its type states it.
        assert!(open.read_from_snapshot());
        assert!(!sized.read_from_snapshot());
        assert_eq!(sized.capacity(), Some(8));
        assert_eq!(open.value_in(&snapshot), LimitValue::Unbounded);
        open.select(&mut snapshot, LimitValue::Integer(12))
            .expect("a limit read from the snapshot has a selector")
            .expect("inside");
        assert_eq!(open.value_in(&snapshot), LimitValue::Integer(12));
        // A limit read from the build has no selector in its entry.
        assert!(sized
            .select(&mut snapshot, LimitValue::Integer(4))
            .is_none());
        let read = LimitEntry::<Snapshot>::of::<Read8>();
        let refused = read
            .select(&mut snapshot, LimitValue::Unbounded)
            .expect("a limit read from the snapshot has a selector")
            .unwrap_err();
        assert_eq!(refused.limit, "TEST_READ");
        assert_eq!(refused.why, Outside::UnboundedOverCapacity { capacity: 8 });
        // A refusal leaves the snapshot as it was.
        assert_eq!(read.value_in(&snapshot), LimitValue::Integer(8));
        assert_eq!(snapshot.read(), Quota::at_most(8));
        assert_eq!(sized.value_in(&snapshot), LimitValue::Integer(8));
    }

    /// An entry writes the word of its own limit and no other: the one selection reaches each
    /// word by the index its `LimitField` states. Turned red by a write that ignores the index,
    /// or a read of a word that is not the limit's.
    #[test]
    fn an_entry_writes_its_own_field_and_no_other() {
        let mut snapshot = Snapshot::build();
        let select = |entry: LimitEntry<Snapshot>, snapshot: &mut Snapshot, value| {
            entry
                .select(snapshot, value)
                .expect("a limit read from the snapshot has a selector")
                .expect("inside the domain");
        };
        select(
            LimitEntry::of::<Open>(),
            &mut snapshot,
            LimitValue::Integer(12),
        );
        select(
            LimitEntry::of::<Range64>(),
            &mut snapshot,
            LimitValue::Integer(9),
        );
        select(
            LimitEntry::of::<Read8>(),
            &mut snapshot,
            LimitValue::Integer(3),
        );
        assert_eq!(snapshot.open(), Quota::at_most(12));
        assert_eq!(snapshot.range(), 9);
        assert_eq!(snapshot.read(), Quota::at_most(3));
        assert_eq!(snapshot.sized(), Quota::at_most(8), "not selected");
        assert_eq!(snapshot.pinned(), 4, "one value");
        let range = LimitEntry::<Snapshot>::of::<Range64>();
        assert_eq!(range.value_in(&snapshot), LimitValue::Integer(9));
        assert_eq!(range.kind(), LimitKind::Parameter);
    }

    /// A parameter has no `unbounded`: it is refused as such before the domain is asked, even
    /// where the build keeps one value, which another integer is refused by. The one value is read
    /// from the domain, as a field of one value keeps no byte. Turned red by a parameter's
    /// `unbounded` judged by its domain first, or a pinned value read from the snapshot.
    #[test]
    fn a_parameter_is_never_unbounded_whatever_its_domain_keeps() {
        let mut snapshot = Snapshot::build();
        let range = LimitEntry::<Snapshot>::of::<Range64>();
        let refused = range
            .select(&mut snapshot, LimitValue::Unbounded)
            .expect("a limit read from the snapshot has a selector")
            .unwrap_err();
        assert_eq!(refused.why, Outside::UnboundedParameter);
        assert_eq!(refused.value, LimitValue::Unbounded);
        assert_eq!(
            std::format!("{refused}"),
            "the limit `TEST_RANGE` is a parameter, which is never `unbounded`"
        );
        assert_eq!(
            range.select(&mut snapshot, LimitValue::Integer(0)),
            Some(Err(OutsideLimitDomain {
                limit: "TEST_RANGE",
                value: LimitValue::Integer(0),
                domain: Range64::DOMAIN,
                why: Outside::Below { least: 1 },
            }))
        );
        assert_eq!(snapshot.range(), 4, "refused, so the build's");
        let pinned = LimitEntry::<Snapshot>::of::<Pinned4>();
        assert_eq!(
            pinned
                .select(&mut snapshot, LimitValue::Unbounded)
                .map(|selected| selected.map_err(|refused| refused.why)),
            Some(Err(Outside::UnboundedParameter))
        );
        assert_eq!(
            pinned
                .select(&mut snapshot, LimitValue::Integer(5))
                .map(|selected| selected.map_err(|refused| refused.why)),
            Some(Err(Outside::Pinned {
                only: LimitValue::Integer(4)
            }))
        );
        assert_eq!(
            pinned.select(&mut snapshot, LimitValue::Integer(4)),
            Some(Ok(()))
        );
        assert_eq!(pinned.value_in(&snapshot), LimitValue::Integer(4));
    }

    /// A bound states a value as its quota holds it: every bit set is `unbounded`, so that is the
    /// value a refusal names and the value read back. Turned red by a refusal that names the
    /// integer as it came, or a quota read back as an integer.
    #[test]
    fn a_bound_of_every_bit_set_is_unbounded() {
        let mut snapshot = Snapshot::build();
        let read = LimitEntry::<Snapshot>::of::<Read8>();
        let refused = read
            .select(&mut snapshot, LimitValue::Integer(usize::MAX))
            .expect("a limit read from the snapshot has a selector")
            .unwrap_err();
        assert_eq!(refused.value, LimitValue::Unbounded);
        assert_eq!(refused.why, Outside::UnboundedOverCapacity { capacity: 8 });
        let open = LimitEntry::<Snapshot>::of::<Open>();
        open.select(&mut snapshot, LimitValue::Integer(5))
            .expect("a limit read from the snapshot has a selector")
            .expect("inside");
        open.select(&mut snapshot, LimitValue::Integer(usize::MAX))
            .expect("a limit read from the snapshot has a selector")
            .expect("no bound, which a build with no capacity allows");
        assert_eq!(open.value_in(&snapshot), LimitValue::Unbounded);
        assert_eq!(snapshot.open(), Quota::UNBOUNDED);
    }

    /// A limit whose `LimitField` states a word past its snapshot is refused when its entry is
    /// made, before anything is read or written there. Turned red by an entry made of any word.
    #[test]
    #[should_panic(expected = "a limit's word is not inside its snapshot")]
    fn an_offset_outside_the_snapshot_is_refused() {
        struct Past;

        impl LimitSpec for Past {
            type Value = usize;
            const LIMIT: &'static str = "TEST_PAST";
            const DRIVEN: Option<Driven> = None;
            const READ_FROM_SNAPSHOT: bool = true;
            const CAPACITY: Option<usize> = None;
            const DOMAIN: LimitDomain = LimitDomain::parameter(1, 64, None);
            const DEFAULT: usize = 4;
        }

        // SAFETY: deliberately not a word of `Snapshot`; the entry refuses it before any access.
        unsafe impl LimitField<Snapshot> for Past {
            const WORD: usize = SNAPSHOT_WORDS;
        }

        let _ = LimitEntry::<Snapshot>::of::<Past>();
    }

    #[test]
    fn each_refusal_names_the_limit_and_why() {
        let refused = |domain: LimitDomain, value| OutsideLimitDomain {
            limit: "X",
            value,
            domain,
            why: domain.check(value).unwrap_err(),
        };
        let parameter = LimitDomain::parameter(1, 64, None);
        assert_eq!(
            std::format!("{}", refused(parameter, LimitValue::Unbounded)),
            "the limit `X` is a parameter, which is never `unbounded`"
        );
        assert_eq!(
            std::format!("{}", refused(parameter, LimitValue::Integer(0))),
            "the limit `X` is at least 1; `0` is less"
        );
        assert_eq!(
            std::format!("{}", refused(parameter, LimitValue::Integer(70))),
            "the limit `X` is between 1 and 64; `70` is outside"
        );
        assert_eq!(
            std::format!(
                "{}",
                refused(LimitDomain::bound(Some(4)), LimitValue::Unbounded)
            ),
            "the build sizes the storage of the limit `X` at 4, so it is not `unbounded`"
        );
        let pinned = parameter.keeping(LimitValue::Integer(4), true);
        assert_eq!(
            std::format!("{}", refused(pinned, LimitValue::Integer(5))),
            "the build fixes the limit `X` at 4; `5` is another value"
        );
        let unbounded = LimitDomain::bound(None).keeping(LimitValue::Unbounded, true);
        assert_eq!(
            std::format!("{}", refused(unbounded, LimitValue::Integer(5))),
            "the build fixes the limit `X` at `unbounded`; `5` is another value"
        );
    }

    #[test]
    fn an_unset_rule_keeps_every_value_on_a_target_with_an_operating_system() {
        assert!(!limit_defaults_only(Some("full")));
        assert!(limit_defaults_only(Some("defaults")));
        // Nothing after a build whose engine lends at the open and that has no door for a limit
        // states one, on any target.
        let doorless = cfg!(feature = "limits-lent-at-open") && !cfg!(feature = "limit-selection");
        assert_eq!(
            limit_defaults_only(None),
            cfg!(target_os = "none") || doorless
        );
    }

    /// A value the open selects at or under the build's is lent as selected, `0` included: a
    /// table of no rows admits nothing.
    #[test]
    fn a_quota_at_or_under_the_ceiling_is_lent_as_selected() {
        let ceiling = Quota::at_most(8);
        assert_eq!(Quota::at_most(3).lent_under(ceiling), Ok(3));
        assert_eq!(Quota::at_most(8).lent_under(ceiling), Ok(8));
        assert_eq!(Quota::at_most(0).lent_under(ceiling), Ok(0));
    }

    /// A value over the build's is refused, naming both: the build fixes the most a session may
    /// take, and a later stage only lowers it.
    #[test]
    fn a_quota_over_the_ceiling_is_refused() {
        assert_eq!(
            Quota::at_most(9).lent_under(Quota::at_most(8)),
            Err(UnlentRows::OverCeiling {
                value: 9,
                ceiling: 8
            })
        );
    }

    /// A quota of no bound is lent the ceiling; a ceiling of no bound sizes nothing, whatever the
    /// quota.
    #[test]
    fn no_bound_is_lent_the_ceiling_and_no_ceiling_is_refused() {
        assert_eq!(Quota::UNBOUNDED.lent_under(Quota::at_most(8)), Ok(8));
        assert_eq!(
            Quota::at_most(3).lent_under(Quota::UNBOUNDED),
            Err(UnlentRows::NoCeiling)
        );
        assert_eq!(
            Quota::UNBOUNDED.lent_under(Quota::from_build(0, true)),
            Err(UnlentRows::NoCeiling)
        );
    }
}

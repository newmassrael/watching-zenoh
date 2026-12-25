// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The open stage of the policies: the values a document states, composed in layers over the
//! snapshot a creator starts from, into one snapshot and where each of its values came from.
//!
//! # Layers
//!
//! A creator resolves its snapshot from layers, the lowest first, a later one overriding an
//! earlier one:
//!
//! 1. the snapshot it starts from, the build defaults ([`Origin::BuildDefault`]);
//! 2. a named profile, a set of policy values the declaration states (`[[profile]]` of
//!    `deploy/wz-config.toml`, generated into `PROFILES`), which the document names by
//!    `zext/profile` ([`Origin::Profile`]);
//! 3. the document's own `zext/policies` members ([`Origin::Document`]);
//! 4. what the open's caller states beside the document ([`Origin::Api`]).
//!
//! [`resolve`] takes the layers as a slice, so a caller states the ones it has.
//!
//! # Limits
//!
//! The same resolution composes the limits a stage after the build may decide
//! ([`crate::limits`]): the document's `zext/limits` states a limit by its id, as an integer or
//! `unbounded`, and what the open's caller states beside the document ([`Overrides::limits`]) is
//! the layer over it. A profile the declaration states, or an original's, states no limit; a
//! profile the build declares may (`crate::profile_table`), and its limits are then the layer
//! under the document's, whose values take [`Origin::Profile`]. A limit is selected into the
//! snapshot that holds it, [`SessionLimits`] or [`RuntimeLimits`], through its field's
//! `select_*`, which refuses a value the build's domain leaves out, and a bound stated as `0`,
//! which would admit nothing, is refused too. A limit only the build decides (a capacity alone, or
//! a constant of the build) is refused by name, as is a limit whose machines still read the
//! build's value rather than the snapshot
//! ([`LimitEntry::read_from_snapshot`]): its value would be taken and never read. A limit of a
//! runtime is refused to a creator that holds a session's limits alone ([`Base`]). The policies
//! and the limits are one resolution: one refusal of either refuses both.
//!
//! # All or nothing
//!
//! Every statement of every layer is checked: that its policy exists, that the layer states it
//! once, that a stage after the build may decide it, that it names a value of the policy, and
//! that the build's domain allows that value, which the field's `select_*` decides. The layers
//! are composed into a snapshot of the resolver's own, which the caller gets only when no
//! statement was refused: one refusal refuses the whole document, and a partly applied
//! configuration never reaches a creator. Every refusal found is reported, up to
//! [`MAX_REPORTED`], with a count of the rest ([`Refusals`]), so the core needs no heap.
//!
//! # The document
//!
//! With `alloc`, `statements_from_json5` reads the `zext` member of a parsed JSON5 document (the
//! zenoh configuration a node is opened with) into the profile it names and its statements, and
//! `resolve_document` resolves them over a base. `resolve_document_under` adds what the open's
//! caller states beside the document ([`Overrides`]), the same way for every ABI.
//!
//! `zext/key-ids` states the key ids every node of a deployment shares: `dictionary`, a list of
//! `{ id, key }`, and `links`, a list of `{ locator, form }` that states the key-wire form of one
//! endpoint apart from the session's. A build with the `key-wire-forms` capability reads it into
//! the statements' `key_ids` (`crate::shared_key_ids::KeyIdsAtOpen`), and its refusals
//! ([`KeyIdsReason`]) are found by the same reader, so they refuse the document as a refused
//! policy does. A build without the capability refuses the member by name, and one without the
//! `shared-key-ids` capability, which holds the dictionary, refuses `dictionary` by name.
//!
//! `zext/owned-address` states the node's own IPv4 address, which heads the zid
//! `zid-derivation = address-ports` derives in place of a listener's, so a node that only dials
//! has one (`crate::zid_derivation`). It is read into the statements' `owned_address`; text
//! that is no IPv4 address of a node is refused ([`Reason::OwnedAddress`]) whichever value the
//! policy takes, and it states no policy.

use core::fmt;
use core::ops::ControlFlow;

use crate::id_order::IdOrder;
use crate::keyexpr_canon::KeyexprRefusal;
use crate::limit_binding::{write_outside, LimitEntry, LimitIds, LimitValue, Outside, UNBOUNDED};
#[cfg(feature = "shared-key-ids")]
use crate::limit_binding::{LimitSpec, Quota};
#[cfg(feature = "shared-key-ids")]
use crate::limits::MaxSharedKeyIds;
use crate::limits::{
    RuntimeLimits, SessionLimits, BUILD_CONSTANT_LIMITS, CAPACITY_LIMITS, RUNTIME_LIMITS,
    RUNTIME_LIMIT_COUNT, SESSION_LIMITS, SESSION_LIMIT_COUNT,
};
use crate::policy::{KeyWireForm, Original, SessionPolicy, POLICIES, POLICY_COUNT, PROFILES};
use crate::policy_binding::{
    Binding, LimitKind, PolicyEntry, PolicyValue, Scope, ValueNames, ValueSet,
};
#[cfg(wz_profile_limits)]
use crate::profile_table::BUILD_PROFILE_LIMITS;
use crate::zid_derivation::OwnedAddressRefused;

/// The name of the member of a document's top-level object that holds the extension statements
/// (`profile`, `policies`, `limits`, `key-ids`), as a literal: `ext_member!()` is the member
/// and `ext_member!("limits")` a path below it. A literal, so that a refusal's `&'static str` and
/// a `concat!` of another crate spell the member from the one place
/// [`EXT_MEMBER`](crate::policy_document::EXT_MEMBER) does.
#[macro_export]
macro_rules! ext_member {
    () => {
        "zext"
    };
    ($below:literal) => {
        concat!($crate::ext_member!(), "/", $below)
    };
}

/// The member of a document's top-level object that holds the extension statements. Every ABI's
/// reader of a document reads this one name, so one document states the same to each of them.
pub const EXT_MEMBER: &str = crate::ext_member!();

/// The version of the document's format this build reads, which `zext/version` may state; a
/// document that states another is refused ([`Reason::UnsupportedVersion`]), so a document
/// written for a later format is never read by the rules of this one.
pub const DOCUMENT_VERSION: u64 = 1;

/// What a document's `zext/transport` states the links of its session open on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentTransport {
    /// The system's sockets, which a session opens its links on when nothing else is stated.
    System,
    /// The transport the program hands the open (`zext_config_set_transport`), on which every link
    /// of the session opens: the document asks for one, and the open is refused without it
    /// ([`Reason::TransportMissing`]).
    Application,
}

impl DocumentTransport {
    /// Every value, as a document states it.
    pub const IDS: [&'static str; 2] = ["system", "application"];

    /// The value a document states as `id`, or `None` for an id the document has no value for.
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "system" => Some(Self::System),
            "application" => Some(Self::Application),
            _ => None,
        }
    }

    /// The id a document states the value by.
    pub const fn id(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Application => "application",
        }
    }

    /// Why an open is refused that a document states `self` for, when the open is handed a
    /// transport of the program's (`program_transport`) or not; `None` when it may open.
    pub const fn refusal(self, program_transport: bool) -> Option<Reason<'static>> {
        match (self, program_transport) {
            (Self::Application, false) => Some(Reason::TransportMissing),
            _ => None,
        }
    }
}

/// Where a policy's value in a snapshot came from: the layer that stated it last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The snapshot the resolution started from, the build defaults or an original's own
    /// ([`Resolved::over_original`]): no layer stated it.
    BuildDefault,
    /// The named profile, by its id.
    Profile(&'static str),
    /// The document's own `zext/policies`.
    Document,
    /// What the open's caller stated beside the document.
    Api,
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BuildDefault => f.write_str("the build defaults"),
            Self::Profile(id) => write!(f, "the profile `{id}`"),
            Self::Document => f.write_str("the document"),
            Self::Api => f.write_str("the open's overrides"),
        }
    }
}

/// One statement of a layer: a policy, by its id, and the value it is to take, by the value's id.
/// Both are borrowed from whatever the layer was read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Statement<'a> {
    /// The policy's id, as the declaration spells it.
    pub policy: &'a str,
    /// The value's id, as the declaration spells it.
    pub value: &'a str,
}

impl<'a> Statement<'a> {
    /// `policy` is to take `value`.
    pub const fn new(policy: &'a str, value: &'a str) -> Self {
        Self { policy, value }
    }
}

/// One limit a layer states: a limit, by its id as the layer spells it, and the value it is to
/// take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitStatement<'a> {
    /// The limit's id, as the declaration spells it.
    pub limit: &'a str,
    /// The value: an integer, or `unbounded`.
    pub value: LimitValue,
}

impl<'a> LimitStatement<'a> {
    /// `limit` is to take `value`.
    pub const fn new(limit: &'a str, value: LimitValue) -> Self {
        Self { limit, value }
    }
}

/// The policies one layer states, each once, by the build's table: for each policy of
/// [`POLICIES`], the place among its values of the value it is to take, or none. The facts of a
/// layer of [`Statement`]s whose ids its holder found in the table, a byte a policy where the
/// two ids take four words a statement, read by the resolution where they lie ([`Stated::Set`]).
/// A later statement of a policy replaces an earlier one, so the order the policies were stated
/// in is no fact the set keeps, and no resolution reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicySet {
    /// One more than the place of each policy's value among its values; `0` where the set states
    /// none.
    values: [u8; POLICY_COUNT],
    /// One more than the place of the last policy the set states, `0` where it states none: where a
    /// walk of it ends.
    past: u8,
}

const _: () = assert!(
    POLICY_COUNT <= u8::MAX as usize,
    "a place past the last policy is past what a byte holds"
);

impl Default for PolicySet {
    fn default() -> Self {
        Self::new()
    }
}

impl PolicySet {
    /// A set that states nothing.
    pub const fn new() -> Self {
        Self {
            values: [0; POLICY_COUNT],
            past: 0,
        }
    }

    /// `byte`, one more than a value's place among its policy's, held for the policy at `place`.
    const fn hold(&mut self, place: usize, byte: u8) {
        if let Some((_, [held, ..])) = self.values.split_at_mut_checked(place) {
            *held = byte;
            // Under the count of policies, which a byte holds.
            let past = (place as u8).saturating_add(1);
            if past > self.past {
                self.past = past;
            }
        }
    }

    /// `statement` held in the set, in place of an earlier statement of its policy: refused, the
    /// set left as it was, for a policy the build does not have and a value the policy does not
    /// have. Whether a stage after the build may decide the policy, and whether the build's domain
    /// holds the value, the resolution judges, as it judges a statement of a slice.
    pub fn state<'a>(&mut self, statement: Statement<'a>) -> Result<(), Reason<'a>> {
        let (policy, value) = (statement.policy, statement.value);
        let Some((entry, place)) = row_of(policy.as_bytes()) else {
            return Err(Reason::UnknownPolicy { policy, value });
        };
        match byte_of(entry, value) {
            Some(byte) => {
                self.hold(place, byte);
                Ok(())
            }
            None => Err(Reason::UnknownValue {
                policy: entry.id(),
                value,
                values: entry.values(),
            }),
        }
    }

    /// `value` stated for the policy whose id's bytes are `policy`, in place of an earlier
    /// statement of it, where the resolution of the set would select it: `false`, the set left as
    /// it was, for a policy or a value the build does not have, a policy only the build decides
    /// and a value its domain leaves out. The resolution selects each policy a set states by that
    /// policy's row alone (`select_policy_place`), so a set that resolves resolves with what this
    /// holds, and nothing else is judged again.
    pub fn admit(&mut self, policy: &[u8], value: &[u8]) -> bool {
        row_of(policy).is_some_and(|(entry, place)| self.admit_at(entry, place, value))
    }

    /// [`Self::admit`] for a reader whose text states each policy once: `false` for a policy the
    /// set states already too. One search of the build's policies finds the policy, whether it is
    /// stated and where it is held.
    pub fn admit_once(&mut self, policy: &[u8], value: &[u8]) -> bool {
        row_of(policy).is_some_and(|(entry, place)| {
            self.values.get(place) == Some(&0) && self.admit_at(entry, place, value)
        })
    }

    /// `value` held for the policy `entry`, whose place is `place`, where a resolution selects it.
    fn admit_at(&mut self, entry: &PolicyEntry, place: usize, value: &[u8]) -> bool {
        let at = entry
            .values()
            .place_of_bytes(value)
            .filter(|at| entry.binding() != Binding::Build && entry.allows(*at));
        let Some(byte) = at.and_then(|at| u8::try_from(at.checked_add(1)?).ok()) else {
            return false;
        };
        self.hold(place, byte);
        true
    }

    /// Whether the resolution of the set selects each policy it states, which [`Self::admit`]
    /// answers of one statement as it is held: for a set the build declares, in a constant.
    const fn composes(&self) -> bool {
        let mut entries: &[PolicyEntry] = &POLICIES;
        let mut held: &[u8] = &self.values;
        while let ([entry, entries_rest @ ..], [byte, held_rest @ ..]) = (entries, held) {
            if let Some(place) = (*byte as usize).checked_sub(1) {
                if matches!(entry.binding(), Binding::Build) || !entry.allows(place) {
                    return false;
                }
            }
            entries = entries_rest;
            held = held_rest;
        }
        true
    }

    /// The id of the value the set states for the policy whose id is `policy`, which is the
    /// build's own; `None` when it states none.
    pub fn value_of(&self, policy: &str) -> Option<&'static str> {
        let row = BUILD_POLICIES.place(policy.as_bytes())?;
        let place = usize::from(*self.values.get(row)?).checked_sub(1)?;
        POLICIES.get(row)?.values().get(place)
    }

    /// The first policy at or after `from` in [`POLICIES`] the set states, by its place there, and
    /// the byte the set holds for it. The bytes of policies it does not state are passed over a
    /// word at a time and none past the last it states is read, so a walk of the set is of what it
    /// states, not of the build's table.
    fn next_stated(&self, from: usize) -> Option<(usize, u8)> {
        const WORD: usize = size_of::<usize>();
        let mut at = from;
        while at < usize::from(self.past) {
            let rest = self.values.get(at..)?;
            let Some(whole) = rest.first_chunk::<WORD>() else {
                // The bytes short of a word, a byte each: gathered into one, they were a second
                // loop whose counts every word before them kept.
                let place = rest.iter().position(|byte| *byte != 0)?;
                return Some((at.checked_add(place)?, *rest.get(place)?));
            };
            let word = usize::from_le_bytes(*whole);
            if word != 0 {
                // The first byte that is not zero is the lowest such of the word.
                let place = word.trailing_zeros() >> 3;
                let byte = word.checked_shr(place << 3)?.to_le_bytes()[0];
                return Some((at.checked_add(place as usize)?, byte));
            }
            at = at.saturating_add(WORD);
        }
        None
    }

    /// Whether the set states nothing.
    pub const fn is_empty(&self) -> bool {
        self.past == 0
    }

    /// How many policies the set states.
    pub const fn len(&self) -> usize {
        let mut count: usize = 0;
        let mut rest: &[u8] = &self.values;
        while let [held, tail @ ..] = rest {
            if *held != 0 {
                count = count.saturating_add(1);
            }
            rest = tail;
        }
        count
    }

    /// The set `statements` state, by the ids of [`POLICIES`], for a table the declaration states
    /// and the build evaluates when it is compiled (a profile's): the set holds a byte a policy and
    /// none of the ids. A statement whose policy or value the build does not have is not held, nor
    /// is the second of a policy stated twice, so a table that compares [`Self::len`] with the count
    /// of its statements in a constant refuses the build on either; [`Self::state`] is the reading
    /// that tells which.
    pub const fn declared(statements: &[Statement<'_>]) -> Self {
        let mut set = Self::new();
        let mut rest = statements;
        while let [statement, tail @ ..] = rest {
            set.declare(statement);
            rest = tail;
        }
        set
    }

    /// Holds `statement` when the build has its policy and value and the set states no value of
    /// the policy yet.
    const fn declare(&mut self, statement: &Statement<'_>) {
        let mut entries: &[PolicyEntry] = &POLICIES;
        let mut held: &[u8] = &self.values;
        let mut place = 0usize;
        while let ([entry, entries_rest @ ..], [byte, held_rest @ ..]) = (entries, held) {
            if entry.is_named(statement.policy) {
                if let (0, Some(value)) = (*byte, held_place(entry.values(), statement.value)) {
                    self.hold(place, value);
                }
                return;
            }
            entries = entries_rest;
            held = held_rest;
            place = place.saturating_add(1);
        }
    }

    /// Each statement the set holds, in the order of [`POLICIES`].
    pub fn iter(&self) -> SetStatements {
        SetStatements {
            set: *self,
            next: 0,
        }
    }
}

/// The build's policy whose id's bytes are `policy`, and its place in [`POLICIES`].
fn row_of(policy: &[u8]) -> Option<(&'static PolicyEntry, usize)> {
    let place = BUILD_POLICIES.place(policy)?;
    Some((POLICIES.get(place)?, place))
}

/// The byte a [`PolicySet`] holds for `value` of the policy `entry`: one more than its place among
/// the policy's values; `None` for a value the policy does not have.
fn byte_of(entry: &PolicyEntry, value: &str) -> Option<u8> {
    let place = entry.values().place_of(value)?;
    u8::try_from(place.checked_add(1)?).ok()
}

/// One more than the place of `word` among `values`, the byte a [`PolicySet`] holds for it; none
/// for a word `values` does not have, or one past the places a byte holds.
const fn held_place(values: ValueNames, word: &str) -> Option<u8> {
    match values.place_of(word) {
        Some(place) if place < u8::MAX as usize => (place as u8).checked_add(1),
        _ => None,
    }
}

impl IntoIterator for PolicySet {
    type Item = Statement<'static>;
    type IntoIter = SetStatements;

    fn into_iter(self) -> SetStatements {
        self.iter()
    }
}

/// The statements a [`PolicySet`] holds, by the ids of [`POLICIES`], in its order.
#[derive(Clone, Debug)]
pub struct SetStatements {
    set: PolicySet,
    /// The place in [`POLICIES`] of the next policy to look at.
    next: usize,
}

impl Iterator for SetStatements {
    type Item = Statement<'static>;

    fn next(&mut self) -> Option<Statement<'static>> {
        while let Some((at, held)) = self.set.next_stated(self.next) {
            self.next = at.saturating_add(1);
            let entry = POLICIES.get(at)?;
            let value = usize::from(held)
                .checked_sub(1)
                .and_then(|place| entry.values().get(place));
            if let Some(value) = value {
                return Some(Statement::new(entry.id(), value));
            }
        }
        None
    }
}

/// The limits of a session one layer states, each once, by the build's table: for each limit of
/// [`SESSION_LIMITS`], the value it is to take, or none. The facts of a layer of
/// [`LimitStatement`]s of a session's limits whose ids its holder found in the table, read by the
/// resolution where they lie ([`StatedLimits::Set`]). A limit of a runtime and a capacity alone
/// are not limits of a session, and a holder whose layer states one refuses it as it reads it.
///
/// Each fact is kept in a word or a bit, so a set that states nothing is all zeros, and asking
/// whether it states anything reads a few words, not a value for each limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitSet {
    /// A bit for each limit of [`SESSION_LIMITS`], in its order: set where the set states it.
    stated: [usize; LIMIT_SET_WORDS],
    /// A bit for each limit: set where the value it states is `unbounded`.
    unbounded: [usize; LIMIT_SET_WORDS],
    /// The whole number stated for each limit, where it states one; `0` elsewhere.
    integers: [usize; SESSION_LIMIT_COUNT],
}

/// Policies and the places of their rows in the order of their ids: what a statement's policy is
/// found in. The build's is [`BUILD_POLICIES`], and a test makes one of a policy no build has.
struct PolicyTable<'t> {
    rows: &'t [PolicyEntry; POLICY_COUNT],
    by_id: IdOrder<POLICY_COUNT>,
}

/// [`POLICIES`] with their order.
static BUILD_POLICIES: PolicyTable<'static> = PolicyTable::of(&POLICIES);

impl<'t> PolicyTable<'t> {
    const fn of(rows: &'t [PolicyEntry; POLICY_COUNT]) -> Self {
        Self {
            rows,
            by_id: PolicyEntry::order_by_id(rows),
        }
    }

    /// The place of the policy whose id's bytes are `id`.
    fn place(&self, id: &[u8]) -> Option<usize> {
        PolicyEntry::place_by(self.by_id.of_length(id.len()), self.rows, id)
    }
}

/// The places of [`SESSION_LIMITS`] in the order of their ids.
static SESSION_LIMITS_BY_ID: IdOrder<SESSION_LIMIT_COUNT> =
    LimitEntry::order_by_id(&SESSION_LIMITS);

/// The place in [`SESSION_LIMITS`] of the limit whose id is `id`.
fn session_limit(id: &str) -> Option<usize> {
    LimitEntry::place_by(
        SESSION_LIMITS_BY_ID.of_length(id.len()),
        &SESSION_LIMITS,
        id,
    )
}

/// How many words keep a bit for each limit of [`SESSION_LIMITS`].
const LIMIT_SET_WORDS: usize = SESSION_LIMIT_COUNT.div_ceil(usize::BITS as usize);

impl Default for LimitSet {
    fn default() -> Self {
        Self::new()
    }
}

impl LimitSet {
    /// A set that states nothing.
    pub const fn new() -> Self {
        Self {
            stated: [0; LIMIT_SET_WORDS],
            unbounded: [0; LIMIT_SET_WORDS],
            integers: [0; SESSION_LIMIT_COUNT],
        }
    }

    /// The word of a bit set and the bit of the limit at `index` of [`SESSION_LIMITS`].
    fn bit(index: usize) -> Option<(usize, usize)> {
        let width = usize::BITS as usize;
        let word = index.checked_div(width)?;
        let shift = u32::try_from(index.checked_rem(width)?).ok()?;
        Some((word, 1usize.checked_shl(shift)?))
    }

    /// The value the set states for the limit at `index` of [`SESSION_LIMITS`], or `None`.
    fn held(&self, index: usize) -> Option<LimitValue> {
        let (word, bit) = Self::bit(index)?;
        if self.stated.get(word).copied().unwrap_or(0) & bit == 0 {
            return None;
        }
        if self.unbounded.get(word).copied().unwrap_or(0) & bit != 0 {
            return Some(LimitValue::Unbounded);
        }
        self.integers.get(index).copied().map(LimitValue::Integer)
    }

    /// Each limit the set states, by its place in [`SESSION_LIMITS`] and with its entry and its
    /// value, in the order of that table: the bits of what is stated are walked, not the table.
    fn stated(
        &self,
    ) -> impl Iterator<Item = (usize, &'static LimitEntry<SessionLimits>, LimitValue)> + '_ {
        let mut left = self.stated;
        let mut word = 0usize;
        core::iter::from_fn(move || {
            // The next word that holds a bit: the last, once each of its bits was read, ends the
            // walk.
            let bits = loop {
                match left.get_mut(word)? {
                    0 => word = word.saturating_add(1),
                    bits => break bits,
                }
            };
            let lowest = bits.trailing_zeros() as usize;
            *bits &= bits.saturating_sub(1);
            let index = word
                .checked_mul(usize::BITS as usize)?
                .checked_add(lowest)?;
            Some((index, SESSION_LIMITS.get(index)?, self.held(index)?))
        })
    }

    /// `value` held for the limit at `index` of [`SESSION_LIMITS`]; `false`, the set left as it was,
    /// past the table.
    fn hold(&mut self, index: usize, value: LimitValue) -> bool {
        let (Some((word, bit)), Some(integer)) = (Self::bit(index), self.integers.get_mut(index))
        else {
            return false;
        };
        let (Some(stated), Some(unbounded)) =
            (self.stated.get_mut(word), self.unbounded.get_mut(word))
        else {
            return false;
        };
        *stated |= bit;
        match value {
            LimitValue::Unbounded => *unbounded |= bit,
            LimitValue::Integer(value) => *integer = value,
        }
        true
    }

    /// `value` stated for the limit whose id is `limit`, once, where the resolution of the set
    /// would select it. Refused, the set is left as it was. The resolution selects each limit a set
    /// states by that limit's row alone (`select_limit_place`), so nothing else is judged again.
    pub fn admit(&mut self, limit: &str, value: LimitValue) -> Result<(), LimitNotAdmitted> {
        let Some((index, entry)) =
            session_limit(limit).and_then(|index| Some((index, SESSION_LIMITS.get(index)?)))
        else {
            return Err(LimitNotAdmitted::NoLimitOfASession);
        };
        let admitted = self.held(index).is_none()
            && selectable(entry, value).is_ok()
            && entry.admits(value).is_ok()
            && self.hold(index, value);
        if admitted {
            Ok(())
        } else {
            Err(LimitNotAdmitted::Refused)
        }
    }

    /// `statement` held in the set: refused, the set left as it was, for an id that is no limit of
    /// a session the build has, and for a limit the set states already, as the resolution refuses a
    /// limit a layer states twice. The value the resolution judges, as it judges a statement of a
    /// slice: how a test makes a set the build refuses, which no reader holds ([`Self::admit`]).
    #[cfg(test)]
    fn state<'a>(&mut self, statement: LimitStatement<'a>) -> Result<(), Reason<'a>> {
        let limit = statement.limit;
        let Some((index, entry)) =
            session_limit(limit).and_then(|index| Some((index, SESSION_LIMITS.get(index)?)))
        else {
            return Err(Reason::UnknownLimit { limit });
        };
        if self.held(index).is_some() {
            return Err(Reason::LimitStatedTwice { limit: entry.id() });
        }
        assert!(self.hold(index, statement.value), "a limit of the table");
        Ok(())
    }

    /// The value the set states for the limit whose id is `limit`; `None` when it states none.
    pub fn value_of(&self, limit: &str) -> Option<LimitValue> {
        session_limit(limit).and_then(|index| self.held(index))
    }

    /// Whether the set states nothing.
    pub fn is_empty(&self) -> bool {
        self.stated.iter().all(|word| *word == 0)
    }
}

/// Why [`LimitSet::admit`] holds no statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitNotAdmitted {
    /// The build has no limit of a session of that id: a runtime's has another holder.
    NoLimitOfASession,
    /// The set states the limit already, no machine reads it, or the build leaves the value out.
    Refused,
}

/// What one layer states of the policies: the statements as its source spelled them, each id
/// found in the build's table as the resolution reads it, or a set a holder keeps by that table.
/// One resolution reads both: a statement of a slice becomes the place of its policy and its value
/// in the table, where a set holds them already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stated<'s, 'a> {
    /// Statements by their ids, each policy once, in the order the layer states them.
    Read(&'s [Statement<'a>]),
    /// Statements by the build's table.
    Set(&'s PolicySet),
}

impl Default for Stated<'_, '_> {
    /// Nothing stated.
    fn default() -> Self {
        Self::Read(&[])
    }
}

/// What one layer states of the limits: as [`Stated`] states the policies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatedLimits<'s, 'a> {
    /// Statements by their ids, each limit once, in the order the layer states them.
    Read(&'s [LimitStatement<'a>]),
    /// Statements of a session's limits by the build's table.
    Set(&'s LimitSet),
    /// Statements by the places of the build's tables, each limit once, in the order the layer
    /// states them: a profile the build declares, placed when the build is compiled.
    Placed(&'s [(LimitAt, LimitValue)]),
}

impl Default for StatedLimits<'_, '_> {
    /// Nothing stated.
    fn default() -> Self {
        Self::Read(&[])
    }
}

/// One layer: the statements of one origin, in the order it states them.
#[derive(Clone, Copy, Debug)]
pub struct Layer<'s, 'a> {
    /// Where the statements come from; the origin of each value they set.
    pub origin: Origin,
    /// What the layer states.
    pub statements: Stated<'s, 'a>,
}

/// What the open's caller states beside the document ([`Origin::Api`]): a profile that stands in
/// for the one the document names, and statements over the document's own. The default states
/// nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Overrides<'s, 'a> {
    /// The profile the caller names, if it names one: the door that took its name found it
    /// ([`profile_named`]), so a resolution looks no name up.
    pub profile: Option<&'static Profile>,
    /// What the caller states, each policy once.
    pub statements: Stated<'s, 'a>,
    /// The limits the caller states, each limit once.
    pub limits: StatedLimits<'s, 'a>,
}

/// What a resolution starts from: the snapshot of the policies, and the snapshots of the limits
/// the creator holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Base {
    /// The policies.
    pub policy: SessionPolicy,
    /// The limits of a session.
    pub session_limits: SessionLimits,
    /// The limits of a node or runtime, where the creator holds them. A creator that holds a
    /// session's limits alone states `None`, and a runtime's limit a layer states is refused
    /// ([`Reason::LimitWrongScope`]).
    pub runtime_limits: Option<RuntimeLimits>,
}

impl Base {
    /// `policy` and the build defaults of a session's limits, for a creator that holds no
    /// runtime's limits.
    pub const fn session(policy: SessionPolicy) -> Self {
        Self {
            policy,
            session_limits: SessionLimits::defaults(),
            runtime_limits: None,
        }
    }

    /// `policy` and the build defaults of a session's limits and a runtime's, for the node that
    /// holds both.
    pub const fn node(policy: SessionPolicy) -> Self {
        Self {
            policy,
            session_limits: SessionLimits::defaults(),
            runtime_limits: Some(RuntimeLimits::defaults()),
        }
    }
}

impl From<SessionPolicy> for Base {
    /// [`Base::session`]: a creator that names only the policies holds a session's limits alone.
    fn from(policy: SessionPolicy) -> Self {
        Self::session(policy)
    }
}

/// A named set of policy values the build holds, which a document starts from by naming its id:
/// one the declaration states (`[[profile]]`), an original's, or one the build declares
/// (`crate::profile_table`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    /// Its place in the build's table, which its id is read by.
    at: u8,
    /// The values the profile states, by the build's table ([`PolicySet::declared`]).
    pub statements: PolicySet,
    /// What [`Self::composes`] answers.
    composes: bool,
}

impl Profile {
    /// The profile at `at` of the build's table, which states `statements`.
    pub(crate) const fn at(at: u8, statements: PolicySet) -> Self {
        Self {
            at,
            statements,
            composes: statements.composes() && Self::limits_are_a_sessions(at),
        }
    }

    /// Whether an open composes the profile: the build has each value it states, and each limit is
    /// one of a session. Decided when the build is compiled, so a door that takes a profile judges
    /// it by this alone.
    pub const fn composes(&self) -> bool {
        self.composes
    }

    /// Whether each limit the profile at `at` states is a session's, as an open holds no runtime's.
    /// The build refuses a row whose value of a limit it leaves out
    /// (`crate::profile_table::check_limit`), so nothing else of it is judged.
    const fn limits_are_a_sessions(at: u8) -> bool {
        #[cfg(wz_profile_limits)]
        {
            let id = crate::profile_table::id_at(at);
            let mut rows: &[(&str, &[(LimitAt, LimitValue)])] = &BUILD_PROFILE_LIMITS;
            while let [(held, limits), rows_rest @ ..] = rows {
                if crate::profile_table::same_text(held, id) {
                    let mut limits: &[(LimitAt, LimitValue)] = limits;
                    while let [(limit, _), limits_rest @ ..] = limits {
                        if limit.0 as usize >= SESSION_LIMIT_COUNT {
                            return false;
                        }
                        limits = limits_rest;
                    }
                }
                rows = rows_rest;
            }
        }
        #[cfg(not(wz_profile_limits))]
        let _ = at;
        true
    }

    /// The profile's id, as a document names it.
    pub const fn id(&self) -> &'static str {
        crate::profile_table::id_at(self.at)
    }

    /// The profile of the build whose id is `id`. A door that takes a name finds the profile here
    /// once and carries it: a resolution is handed the profile, not its name.
    pub fn find(id: &str) -> Option<&'static Profile> {
        PROFILES.iter().find(|profile| profile.id() == id)
    }

    /// The profile as a layer, whose values take [`Origin::Profile`].
    pub const fn layer(&'static self) -> Layer<'static, 'static> {
        Layer {
            origin: Origin::Profile(self.id()),
            statements: Stated::Set(&self.statements),
        }
    }

    /// The statements the profile makes for a build that has the policy (`[profile.when-built]`)
    /// that this build does not apply, its policy being one only a build that carries another
    /// capability has, in the order of the file: none but for a profile the build declares with
    /// such a statement (`crate::profile_table`). A session opened under the profile runs without
    /// them; a reader that names the profile reads here what it left out.
    pub fn unapplied(&self) -> &'static [Statement<'static>] {
        #[cfg(wz_profile_when_built)]
        if let Some((_, unapplied)) = crate::profile_table::BUILD_PROFILE_UNAPPLIED
            .iter()
            .find(|(id, _)| *id == self.id())
        {
            return unapplied;
        }
        &[]
    }

    /// The limits the profile states, as a layer of limits, whose values take
    /// [`Origin::Profile`]: none but for a profile the build declares with limits.
    #[cfg(wz_profile_limits)]
    fn limit_layer(&self) -> (LimitOrigin, StatedLimits<'static, 'static>) {
        let found = BUILD_PROFILE_LIMITS
            .iter()
            .enumerate()
            .find(|(_, (id, _))| *id == self.id());
        match found.and_then(|(at, (_, limits))| Some((u8::try_from(at).ok()?, *limits))) {
            Some((at, limits)) => (LimitOrigin::Profile(at), StatedLimits::Placed(limits)),
            None => (LimitOrigin::BuildDefault, StatedLimits::Placed(&[])),
        }
    }

    /// The limits the profile states, by the places of the build's tables: none but for a profile
    /// the build declares with limits.
    fn placed_limits(&self) -> &'static [(LimitAt, LimitValue)] {
        #[cfg(wz_profile_limits)]
        if let StatedLimits::Placed(limits) = self.limit_layer().1 {
            return limits;
        }
        &[]
    }

    /// The limits the profile states, by their ids; none but for a profile the build declares
    /// with limits. Every build answers it, so a reader of a profile's row needs no cfg of the
    /// session core's own.
    pub fn limits(&self) -> impl Iterator<Item = LimitStatement<'static>> {
        self.placed_limits()
            .iter()
            .filter_map(|&(at, value)| Some(LimitStatement::new(at.found()?.id(), value)))
    }
}

/// The layer of limits of the profile chosen, if one was: what [`Profile::limit_layer`] states.
#[cfg(wz_profile_limits)]
fn profile_limits(
    profile: Option<&'static Profile>,
) -> (LimitOrigin, StatedLimits<'static, 'static>) {
    match profile {
        Some(profile) => profile.limit_layer(),
        None => (LimitOrigin::BuildDefault, StatedLimits::Placed(&[])),
    }
}

/// Where each policy's value in a snapshot came from, in the order of the generated `POLICIES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Provenance {
    origins: [Origin; POLICY_COUNT],
}

impl Provenance {
    /// Every value from the build defaults.
    pub const fn build_defaults() -> Self {
        Self {
            origins: [Origin::BuildDefault; POLICY_COUNT],
        }
    }

    /// Where the value of the policy whose id is `policy` came from, or `None` for an id that
    /// names no policy.
    pub fn origin(&self, policy: &str) -> Option<Origin> {
        let place = BUILD_POLICIES.place(policy.as_bytes())?;
        self.origins.get(place).copied()
    }

    /// Each policy with the origin of its value, in the order of the generated `POLICIES`.
    pub fn iter(&self) -> impl Iterator<Item = (&'static PolicyEntry, Origin)> + '_ {
        POLICIES.iter().zip(self.origins.iter().copied())
    }
}

/// A snapshot a creator resolved, and where each of its values came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// The snapshot the creator hands its machines.
    pub policy: SessionPolicy,
    /// Where each value of `policy` came from.
    pub provenance: Provenance,
    /// The limits, resolved with the policies.
    pub limits: ResolvedLimits,
}

impl Resolved {
    /// `base` with no layer over it, and the build defaults of the limits: every value from the
    /// build defaults.
    pub const fn unchanged(base: SessionPolicy) -> Self {
        Self {
            policy: base,
            provenance: Provenance::build_defaults(),
            limits: ResolvedLimits::unchanged(SessionLimits::defaults(), RuntimeLimits::defaults()),
        }
    }

    /// This resolution as though it started from the snapshot an ABI that stands in for
    /// `original` opens from ([`SessionPolicy::of_original`]) rather than the build defaults:
    /// each value no layer stated is that original's own, and each value a layer stated stays.
    /// How such an ABI reads a document that a reader shared with every ABI resolved over the
    /// build defaults; the provenance is unchanged, no layer having stated anything more.
    pub fn over_original(self, original: Original) -> Self {
        let mut policy = SessionPolicy::of_original(original);
        for (entry, origin) in self.provenance.iter() {
            if origin != Origin::BuildDefault {
                let kept = entry.select(&mut policy, entry.value_in(&self.policy));
                // A stated value was admitted by the same domain when its layer stated it.
                debug_assert!(kept.is_ok(), "{}: a stated value is kept", entry.id());
            }
        }
        Self { policy, ..self }
    }
}

/// The layer a limit's value came from, which stands for its [`Origin`] in at most two bytes,
/// where an `Origin` would take a word and a pointer per limit: a profile is named by its place
/// among those the build declares with limits, which only such a build has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LimitOrigin {
    BuildDefault,
    /// A profile the build declares states it, by its place in `BUILD_PROFILE_LIMITS`.
    #[cfg(wz_profile_limits)]
    Profile(u8),
    /// A document states it: the tree reader with `alloc`, or the reader that walks a document
    /// with no tree, which a build without `alloc` has too.
    Document,
    Api,
}

impl LimitOrigin {
    const fn origin(self) -> Origin {
        match self {
            Self::BuildDefault => Origin::BuildDefault,
            #[cfg(wz_profile_limits)]
            Self::Profile(at) => match BUILD_PROFILE_LIMITS.split_at_checked(at as usize) {
                Some((_, [(id, _), ..])) => Origin::Profile(id),
                _ => Origin::BuildDefault,
            },
            Self::Document => Origin::Document,
            Self::Api => Origin::Api,
        }
    }
}

/// Where each limit's value in the snapshots came from, in the order of the generated
/// `SESSION_LIMITS` and then `RUNTIME_LIMITS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitProvenance {
    session: [LimitOrigin; SESSION_LIMIT_COUNT],
    runtime: [LimitOrigin; RUNTIME_LIMIT_COUNT],
}

impl LimitProvenance {
    /// Every value from the build defaults.
    pub const fn build_defaults() -> Self {
        Self {
            session: [LimitOrigin::BuildDefault; SESSION_LIMIT_COUNT],
            runtime: [LimitOrigin::BuildDefault; RUNTIME_LIMIT_COUNT],
        }
    }

    /// Where the value of the limit whose id is `limit` came from, or `None` for an id that
    /// names no limit of either snapshot.
    pub fn origin(&self, limit: &str) -> Option<Origin> {
        match FoundLimit::find(limit)? {
            FoundLimit::Session(index, _) => self.session.get(index).map(|held| held.origin()),
            FoundLimit::Runtime(index, _) => self.runtime.get(index).map(|held| held.origin()),
            FoundLimit::Capacity(_) | FoundLimit::Constant(_) => None,
        }
    }

    /// Each limit, by its id, with the origin of its value: those of `SESSION_LIMITS` and then
    /// those of `RUNTIME_LIMITS`, each in the order of its table.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, Origin)> + '_ {
        let session = SESSION_LIMITS
            .iter()
            .map(LimitEntry::id)
            .zip(self.session.iter().map(|stated| stated.origin()));
        let runtime = RUNTIME_LIMITS
            .iter()
            .map(LimitEntry::id)
            .zip(self.runtime.iter().map(|stated| stated.origin()));
        session.chain(runtime)
    }
}

/// The limits a creator resolved: the snapshot of a session's, the snapshot of a runtime's, and
/// where each of their values came from. A creator that holds no runtime's limits gets the
/// runtime's build defaults, which no layer may change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedLimits {
    /// The limits of a session.
    pub session: SessionLimits,
    /// The limits of a node or runtime.
    pub runtime: RuntimeLimits,
    /// Where each value of `session` and `runtime` came from.
    pub provenance: LimitProvenance,
}

impl ResolvedLimits {
    /// `session` and `runtime` with no layer over them: every value from the build defaults.
    pub const fn unchanged(session: SessionLimits, runtime: RuntimeLimits) -> Self {
        Self {
            session,
            runtime,
            provenance: LimitProvenance::build_defaults(),
        }
    }
}

/// Why a statement, or a part of the document that holds the statements, was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason<'a> {
    /// The statement names no policy of the build.
    UnknownPolicy {
        /// The id the statement names.
        policy: &'a str,
        /// The value it states.
        value: &'a str,
    },
    /// The statement names a value the policy does not have.
    UnknownValue {
        /// The policy.
        policy: &'static str,
        /// The value stated.
        value: &'a str,
        /// The values the policy has.
        values: ValueNames,
    },
    /// The build's domain of the policy leaves the value out: the field's `select_*` refused it.
    OutsideDomain {
        /// The policy.
        policy: &'static str,
        /// The value stated.
        value: &'a str,
        /// The values the build allows.
        domain: ValueSet,
    },
    /// The policy is decided by the build alone ([`Binding::Build`]).
    BuildBound {
        /// The policy.
        policy: &'static str,
        /// The value stated.
        value: &'a str,
    },
    /// The layer states the policy again; the statement refused is the later one.
    StatedTwice {
        /// The policy.
        policy: &'static str,
        /// The value the later statement states.
        value: &'a str,
    },
    /// A member that holds a value's id holds something other than a string.
    NotAString {
        /// The member's parent, `zext` or `zext/policies`.
        within: &'static str,
        /// The member's key.
        member: &'a str,
    },
    /// A member that holds other members holds something other than an object.
    NotAnObject {
        /// The member, `zext` or `zext/policies`.
        member: &'static str,
    },
    /// `zext/profile` names no profile of the build.
    UnknownProfile {
        /// The id it names.
        profile: &'a str,
    },
    /// `zext` holds a member wz does not read.
    UnknownMember {
        /// The member's key.
        member: &'a str,
    },
    /// `zext/version` states a version of the document's format other than
    /// [`DOCUMENT_VERSION`].
    UnsupportedVersion {
        /// The version stated.
        version: u64,
    },
    /// `zext/version` holds something other than a whole number.
    NotAVersion,
    /// `zext/transport` names no value of [`DocumentTransport`].
    UnknownTransport {
        /// The value stated.
        transport: &'a str,
    },
    /// The document states `zext/transport` = `application`, and the open is handed no
    /// transport of the program's.
    TransportMissing,
    /// A member of the document's `zext` tree is stated more than once; JSON5 allows it, and a
    /// later one may not silently win.
    MemberStatedTwice {
        /// The member: `zext`, `zext/profile`, `zext/policies`, `zext/limits`, `zext/key-ids`,
        /// one of the two members of `zext/key-ids`, or `zext/owned-address`.
        member: &'static str,
    },
    /// The statement names no limit of the build.
    UnknownLimit {
        /// The id the statement names.
        limit: &'a str,
    },
    /// The limit is a capacity alone: the build sizes storage by it, and no later stage decides
    /// it.
    LimitBuildOnly {
        /// The limit.
        limit: &'static str,
    },
    /// The limit is a constant of the build: the code runs with the build's value, which sizes
    /// nothing, and no later stage decides it.
    LimitBuildConstant {
        /// The limit.
        limit: &'static str,
    },
    /// The machines of the limit's scope read the build's value and not the snapshot their
    /// creator hands them, so a stated value would be taken and never read.
    LimitNotRead {
        /// The limit.
        limit: &'static str,
    },
    /// The value is one the build's domain of the limit leaves out, or `0` for a bound, which
    /// would admit nothing.
    LimitOutsideDomain {
        /// The limit.
        limit: &'static str,
        /// The value stated.
        value: LimitValue,
        /// Why the value is outside.
        why: Outside,
    },
    /// The limit is held by a scope the creator holds no snapshot of: a runtime's limit stated
    /// to a creator that holds a session's limits alone.
    LimitWrongScope {
        /// The limit.
        limit: &'static str,
        /// The scope whose snapshot holds it.
        scope: Scope,
    },
    /// A member of `zext/limits` holds something other than a whole number a `usize` holds or
    /// `unbounded`: a bool, an object, a negative or fractional number, or other text.
    NotALimitValue {
        /// The member's key.
        limit: &'a str,
    },
    /// The layer states the limit again; the statement refused is the later one.
    LimitStatedTwice {
        /// The limit.
        limit: &'static str,
    },
    /// `zext/key-ids`, or a part of it, is refused.
    KeyIds(KeyIdsReason<'a>),
    /// `zext/owned-address` states text that is no IPv4 address of a node.
    OwnedAddress {
        /// The text stated.
        text: &'a str,
        /// Why it names no address a zid can be derived from.
        why: OwnedAddressRefused,
    },
}

/// Why `zext/key-ids`, or a part of it, was refused. An entry is named by its place in its list,
/// counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyIdsReason<'a> {
    /// The build was made without the `key-wire-forms` capability, which reads the member.
    NotInBuild,
    /// `zext/key-ids/dictionary` is stated to a build that carries the key-wire forms and not the
    /// dictionary (`shared-key-ids`).
    DictionaryNotInBuild,
    /// `zext/key-ids` holds a member other than `dictionary` and `links`.
    UnknownMember {
        /// The member's key.
        member: &'a str,
    },
    /// `dictionary` or `links` holds something other than an array.
    NotAnArray {
        /// The member, `zext/key-ids/dictionary` or `zext/key-ids/links`.
        member: &'static str,
    },
    /// An entry of a list is something other than an object.
    EntryNotAnObject {
        /// The list.
        member: &'static str,
        /// The entry's place in it.
        at: usize,
    },
    /// An entry of a list lacks one of its fields.
    MissingField {
        /// The list.
        member: &'static str,
        /// The entry's place in it.
        at: usize,
        /// The field it lacks.
        field: &'static str,
    },
    /// An entry of a list states a field the entries of that list do not have.
    UnknownField {
        /// The list.
        member: &'static str,
        /// The entry's place in it.
        at: usize,
        /// The field's key.
        field: &'a str,
    },
    /// An entry of a list states one of its fields more than once.
    FieldStatedTwice {
        /// The list.
        member: &'static str,
        /// The entry's place in it.
        at: usize,
        /// The field.
        field: &'static str,
    },
    /// A field that holds text holds something else.
    NotAString {
        /// The list.
        member: &'static str,
        /// The entry's place in it.
        at: usize,
        /// The field.
        field: &'static str,
    },
    /// The `id` of a dictionary entry is not an integer from 0 to 65535, the ids a wireexpr has.
    NotAnId {
        /// The entry's place in the dictionary.
        at: usize,
    },
    /// A dictionary entry names id 0, which is the literal's and no key's.
    ZeroId {
        /// The entry's place in the dictionary.
        at: usize,
    },
    /// A dictionary entry names a key longer than a message can state: `u16::MAX` bytes.
    KeyTooLong {
        /// The entry's place in the dictionary.
        at: usize,
        /// How many bytes the key is.
        bytes: usize,
    },
    /// Two dictionary entries name the same id.
    DuplicateId {
        /// The id.
        id: u16,
    },
    /// Two dictionary entries name the same key.
    DuplicateKey {
        /// The key.
        key: &'a str,
    },
    /// A dictionary entry names a text that is not a canonical key expression.
    NotAKeyExpr {
        /// The entry's place in the dictionary.
        at: usize,
        /// The text.
        key: &'a str,
        /// Where and why the text stops being one.
        refusal: KeyexprRefusal,
    },
    /// No memory was given for the dictionary.
    NoRoom,
    /// The dictionary has more entries than the `MAX_SHARED_KEY_IDS` the document resolves to:
    /// the one it states, or the build's.
    TooMany {
        /// How many it has.
        stated: usize,
        /// How many the limit admits.
        limit: usize,
    },
    /// A link entry names an empty locator, which no endpoint is.
    EmptyLocator {
        /// The entry's place in the links.
        at: usize,
    },
    /// A link entry names a form `key-wire-form` does not have.
    UnknownForm {
        /// The endpoint.
        locator: &'a str,
        /// The form stated.
        form: &'a str,
    },
    /// A link entry names a form the build's domain of `key-wire-form` leaves out.
    FormOutsideDomain {
        /// The endpoint.
        locator: &'a str,
        /// The form stated.
        form: &'a str,
    },
    /// Two link entries name the same locator.
    LinkStatedTwice {
        /// The locator.
        locator: &'a str,
    },
}

impl fmt::Display for KeyIdsReason<'_> {
    /// What the layer states and why it is refused, as the words after the layer's name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const KEY_IDS: &str = crate::ext_member!("key-ids");
        const DICTIONARY: &str = crate::ext_member!("key-ids/dictionary");
        const LINKS: &str = crate::ext_member!("key-ids/links");
        const FORM: &str = <KeyWireForm as PolicyValue>::POLICY;
        match *self {
            Self::NotInBuild => write!(
                f,
                "states `{KEY_IDS}`, which a build without the `key-wire-forms` capability does \
                 not read"
            ),
            Self::DictionaryNotInBuild => write!(
                f,
                "states `{DICTIONARY}`, which a build without the `shared-key-ids` capability \
                 does not read"
            ),
            Self::UnknownMember { member } => write!(
                f,
                "states `{KEY_IDS}/{member}`, which wz does not read (it reads `dictionary` and \
                 `links`)"
            ),
            Self::NotAnArray { member } => {
                write!(f, "states `{member}` as something other than an array")
            }
            Self::EntryNotAnObject { member, at } => write!(
                f,
                "states entry {at} of `{member}` as something other than an object"
            ),
            Self::MissingField { member, at, field } => {
                write!(f, "states entry {at} of `{member}` without its `{field}`")
            }
            Self::UnknownField { member, at, field } => write!(
                f,
                "states `{field}` in entry {at} of `{member}`, which such an entry does not have"
            ),
            Self::FieldStatedTwice { member, at, field } => write!(
                f,
                "states `{field}` more than once in entry {at} of `{member}`"
            ),
            Self::NotAString { member, at, field } => write!(
                f,
                "states the `{field}` of entry {at} of `{member}` as something other than a string"
            ),
            Self::NotAnId { at } => write!(
                f,
                "states the `id` of entry {at} of `{DICTIONARY}` as something other than an \
                 integer from 0 to 65535"
            ),
            Self::ZeroId { at } => write!(
                f,
                "states id 0 in entry {at} of `{DICTIONARY}`, and no key may have it"
            ),
            Self::KeyTooLong { at, bytes } => write!(
                f,
                "states a key of {bytes} bytes in entry {at} of `{DICTIONARY}`, more than the {} a \
                 message can state",
                u16::MAX
            ),
            Self::DuplicateId { id } => {
                write!(f, "states the id {id} more than once in `{DICTIONARY}`")
            }
            Self::DuplicateKey { key } => {
                write!(f, "states the key `{key}` more than once in `{DICTIONARY}`")
            }
            Self::NotAKeyExpr { at, key, refusal } => write!(
                f,
                "states `{key}` in entry {at} of `{DICTIONARY}`, which is not a canonical key \
                 expression ({:?} at byte {})",
                refusal.fault, refusal.offset
            ),
            Self::NoRoom => write!(f, "was given no memory for `{DICTIONARY}`"),
            Self::TooMany { stated, limit } => write!(
                f,
                "states {stated} entries in `{DICTIONARY}`, and the session's limit admits \
                 {limit} (MAX_SHARED_KEY_IDS)"
            ),
            Self::EmptyLocator { at } => {
                write!(f, "states an empty `locator` in entry {at} of `{LINKS}`")
            }
            Self::UnknownForm { locator, form } => {
                write!(
                    f,
                    "states the key-wire form `{form}` for `{locator}`, and `{FORM}` has no \
                     value `{form}` (its values: "
                )?;
                write_ids(f, PolicyEntry::of::<KeyWireForm>().values())?;
                f.write_str(")")
            }
            Self::FormOutsideDomain { locator, form } => write!(
                f,
                "states the key-wire form `{form}` for `{locator}`, and the build leaves `{form}` \
                 out of the domain of `{FORM}` (it allows {})",
                PolicyEntry::of::<KeyWireForm>().domain()
            ),
            Self::LinkStatedTwice { locator } => write!(
                f,
                "states the key-wire form of `{locator}` more than once in `{LINKS}`"
            ),
        }
    }
}

/// A refusal: the layer it was found in, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal<'a> {
    /// The layer that stated what was refused.
    pub layer: Origin,
    /// Why it was refused.
    pub reason: Reason<'a>,
}

impl fmt::Display for Refusal<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let layer = self.layer;
        match self.reason {
            Reason::UnknownPolicy { policy, value } => write!(
                f,
                "{layer} states `{policy}` = `{value}`, and the build has no policy `{policy}`"
            ),
            Reason::UnknownValue {
                policy,
                value,
                values,
            } => {
                write!(
                    f,
                    "{layer} states `{policy}` = `{value}`, and `{policy}` has no value `{value}` \
                     (its values: "
                )?;
                write_ids(f, values.iter())?;
                f.write_str(")")
            }
            Reason::OutsideDomain {
                policy,
                value,
                domain,
            } => write!(
                f,
                "{layer} states `{policy}` = `{value}`, and the build leaves `{value}` out of the \
                 domain of `{policy}` (it allows {domain})"
            ),
            Reason::BuildBound { policy, value } => write!(
                f,
                "{layer} states `{policy}` = `{value}`, and only the build decides `{policy}`"
            ),
            Reason::StatedTwice { policy, value } => write!(
                f,
                "{layer} states `{policy}` again, as `{value}`; a layer states a policy once"
            ),
            Reason::NotAString { within, member } => write!(
                f,
                "{layer} states `{within}/{member}` as something other than a string"
            ),
            Reason::NotAnObject { member } => write!(
                f,
                "{layer} states `{member}` as something other than an object"
            ),
            Reason::UnknownProfile { profile } => {
                write!(
                    f,
                    "{layer} names the profile `{profile}`, and the build has no such profile \
                     (its profiles: "
                )?;
                write_ids(f, PROFILES.iter().map(Profile::id))?;
                f.write_str(")")
            }
            Reason::UnknownMember { member } => write!(
                f,
                "{layer} states `{EXT_MEMBER}/{member}`, which wz does not read (it reads \
                 `{EXT_MEMBER}/version`, `{EXT_MEMBER}/profile`, `{EXT_MEMBER}/policies`, \
                 `{EXT_MEMBER}/limits`, `{EXT_MEMBER}/key-ids`, `{EXT_MEMBER}/owned-address` \
                 and `{EXT_MEMBER}/transport`)"
            ),
            Reason::UnsupportedVersion { version } => write!(
                f,
                "{layer} states `{EXT_MEMBER}/version` = {version}, and this build reads version \
                 {DOCUMENT_VERSION} of the document"
            ),
            Reason::NotAVersion => write!(
                f,
                "{layer} states `{EXT_MEMBER}/version` as something other than a whole number"
            ),
            Reason::UnknownTransport { transport } => {
                write!(
                    f,
                    "{layer} states `{EXT_MEMBER}/transport` = `{transport}`, which is no \
                     transport of the document (its transports: "
                )?;
                write_ids(f, DocumentTransport::IDS)?;
                f.write_str(")")
            }
            Reason::TransportMissing => write!(
                f,
                "{layer} states `{EXT_MEMBER}/transport` = `application`, and the open is handed \
                 no transport of the program's to open its links on"
            ),
            Reason::MemberStatedTwice { member } => {
                write!(f, "{layer} states `{member}` more than once")
            }
            Reason::UnknownLimit { limit } => write!(
                f,
                "{layer} states the limit `{limit}`, and the build has no limit `{limit}`"
            ),
            Reason::LimitBuildOnly { limit } => write!(
                f,
                "{layer} states the limit `{limit}`, and only the build decides `{limit}`: it \
                 sizes storage by it"
            ),
            Reason::LimitBuildConstant { limit } => write!(
                f,
                "{layer} states the limit `{limit}`, and only the build decides `{limit}`: the \
                 code runs with the build's value"
            ),
            Reason::LimitNotRead { limit } => write!(
                f,
                "{layer} states the limit `{limit}`, and the machines of this build do not read \
                 `{limit}` from a statement yet; they run with the build's value"
            ),
            Reason::LimitOutsideDomain { limit, value, why } => {
                write!(f, "{layer} states the limit `{limit}` = `{value}`, and ")?;
                write_outside(f, limit, value, why)
            }
            Reason::LimitWrongScope { limit, scope } => write!(
                f,
                "{layer} states the limit `{limit}`, which each {} holds, and this creator \
                 holds the limits of a session alone",
                scope.id()
            ),
            Reason::NotALimitValue { limit } => write!(
                f,
                "{layer} states `{EXT_MEMBER}/limits/{limit}` as something other than a whole \
                 number from 0 to {} or `{UNBOUNDED}`",
                usize::MAX
            ),
            Reason::LimitStatedTwice { limit } => write!(
                f,
                "{layer} states the limit `{limit}` again; a layer states a limit once"
            ),
            Reason::KeyIds(reason) => write!(f, "{layer} {reason}"),
            Reason::OwnedAddress { text, why } => write!(
                f,
                "{layer} states `{EXT_MEMBER}/owned-address` = `{text}`, which is refused: {why}"
            ),
        }
    }
}

impl core::error::Error for Refusal<'_> {}

/// Each id in backticks, separated by commas, or `none` when there is none.
fn write_ids<'i>(
    f: &mut fmt::Formatter<'_>,
    ids: impl IntoIterator<Item = &'i str>,
) -> fmt::Result {
    let mut ids = ids.into_iter();
    match ids.next() {
        None => f.write_str("none"),
        Some(first) => {
            write!(f, "`{first}`")?;
            ids.try_for_each(|id| write!(f, ", `{id}`"))
        }
    }
}

/// How many refusals [`Refusals`] holds; it counts the rest.
pub const MAX_REPORTED: usize = 8;

/// Every refusal a resolution found: the first [`MAX_REPORTED`] of them, in the order they were
/// found, and how many more there were.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusals<'a> {
    reported: [Option<Refusal<'a>>; MAX_REPORTED],
    found: usize,
}

impl<'a> Refusals<'a> {
    pub(crate) const fn new() -> Self {
        Self {
            reported: [None; MAX_REPORTED],
            found: 0,
        }
    }

    pub(crate) fn push(&mut self, refusal: Refusal<'a>) {
        if let Some(slot) = self.reported.get_mut(self.found) {
            *slot = Some(refusal);
        }
        self.found = self.found.saturating_add(1);
    }

    /// How many refusals were found, those held and those only counted.
    pub const fn found(&self) -> usize {
        self.found
    }

    /// Whether none was found.
    pub const fn is_empty(&self) -> bool {
        self.found == 0
    }

    /// How many were found past the [`MAX_REPORTED`] held.
    pub const fn unreported(&self) -> usize {
        self.found.saturating_sub(MAX_REPORTED)
    }

    /// The refusals held, in the order they were found.
    pub fn iter(&self) -> impl Iterator<Item = &Refusal<'a>> {
        self.reported.iter().flatten()
    }
}

impl fmt::Display for Refusals<'_> {
    /// Each refusal held, separated by `; `, and how many more were found.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, refusal) in self.iter().enumerate() {
            if index > 0 {
                f.write_str("; ")?;
            }
            write!(f, "{refusal}")?;
        }
        match self.unreported() {
            0 => Ok(()),
            more => write!(f, "; and {more} more"),
        }
    }
}

impl core::error::Error for Refusals<'_> {}

/// `base` with `layers` over it, the lowest first: the snapshot and where each value came from,
/// or every refusal found when any statement is refused.
// The refusals are held inline because the core has no heap to box them in.
#[allow(clippy::result_large_err)]
pub fn resolve<'a>(
    base: SessionPolicy,
    layers: &[Layer<'_, 'a>],
) -> Result<Resolved, Refusals<'a>> {
    let mut refusals = Refusals::new();
    let resolved = compose(&BUILD_POLICIES, base, layers, &mut refusals);
    if refusals.is_empty() {
        Ok(resolved)
    } else {
        Err(refusals)
    }
}

/// `layers` over `base` by the policies of `table`, each refusal pushed onto `refusals`. What it
/// returns is the caller's to drop when a refusal was pushed.
fn compose<'a>(
    table: &PolicyTable<'_>,
    base: SessionPolicy,
    layers: &[Layer<'_, 'a>],
    refusals: &mut Refusals<'a>,
) -> Resolved {
    let mut resolved = Resolved::unchanged(base);
    for layer in layers {
        let Resolved {
            policy, provenance, ..
        } = &mut resolved;
        let _ = select_each(table, policy, layer.statements, |outcome| {
            match outcome {
                // The place of a policy in `table`, which the provenance has one origin for each
                // of.
                Ok(index) => {
                    if let Some(held) = provenance.origins.get_mut(index) {
                        *held = layer.origin;
                    }
                }
                Err(reason) => refusals.push(Refusal {
                    layer: layer.origin,
                    reason,
                }),
            }
            ControlFlow::Continue(())
        });
    }
    resolved
}

/// Each statement of `stated`, in its order, selected in `snapshot` by the policies of `table`:
/// `outcome` is handed the place in `table` of each policy selected, or why it was refused, which
/// leaves `snapshot` as it was, and ends the walk by breaking. A statement of a slice is found in
/// `table` by its ids and a statement of a set is there already, so a set is read only by
/// [`POLICIES`], the table it was stated by.
fn select_each<'a>(
    table: &PolicyTable<'_>,
    snapshot: &mut SessionPolicy,
    stated: Stated<'_, 'a>,
    mut outcome: impl FnMut(Result<usize, Reason<'a>>) -> ControlFlow<()>,
) -> ControlFlow<()> {
    match stated {
        Stated::Read(statements) => {
            for (at, statement) in statements.iter().enumerate() {
                let earlier = statements.get(..at).unwrap_or_default();
                outcome(select_policy(table, snapshot, earlier, statement))?;
            }
        }
        Stated::Set(set) => {
            for (index, entry, place) in placed(table.rows, set) {
                outcome(
                    select_policy_place(entry, snapshot, place)
                        .map(|()| index)
                        .map_err(|refused| refused.reason(None)),
                )?;
            }
        }
    }
    ControlFlow::Continue(())
}

/// Each policy `set` states, with its place in `table` and the place of its value, in the order of
/// `table`: a byte past the policy's values states nothing.
fn placed<'t, 's>(
    table: &'t [PolicyEntry; POLICY_COUNT],
    set: &'s PolicySet,
) -> impl Iterator<Item = (usize, &'t PolicyEntry, usize)> + use<'t, 's> {
    let mut next = 0;
    core::iter::from_fn(move || {
        let (index, held) = set.next_stated(next)?;
        next = index.saturating_add(1);
        Some((index, held))
    })
    .filter_map(|(index, held)| {
        let entry = table.get(index)?;
        let place = usize::from(held)
            .checked_sub(1)
            .filter(|place| *place < entry.value_count())?;
        Some((index, entry, place))
    })
}

/// The value at `place` of the policy `entry` selected in `snapshot`, which a refusal leaves as it
/// was: the one selection of a policy, which reads none of the ids.
fn select_policy_place<'t>(
    entry: &'t PolicyEntry,
    snapshot: &mut SessionPolicy,
    place: usize,
) -> Result<(), Refused<'t>> {
    if entry.binding() == Binding::Build {
        return Err(Refused::BuildBound {
            entry,
            value: place,
        });
    }
    if entry.select_place(snapshot, place) {
        Ok(())
    } else {
        Err(Refused::OutsideDomain {
            entry,
            value: place,
        })
    }
}

/// `statement`, which its layer states after `earlier`, found in `table` by its ids and selected
/// in `snapshot`, which a refusal leaves as it was: the place of the policy in `table`.
fn select_policy<'a>(
    table: &PolicyTable<'_>,
    snapshot: &mut SessionPolicy,
    earlier: &[Statement<'a>],
    statement: &Statement<'a>,
) -> Result<usize, Reason<'a>> {
    let (policy, value) = (statement.policy, statement.value);
    let Some((index, entry)) = table
        .place(policy.as_bytes())
        .and_then(|index| Some((index, table.rows.get(index)?)))
    else {
        return Err(Reason::UnknownPolicy { policy, value });
    };
    if earlier.iter().any(|stated| stated.policy == policy) {
        return Err(Reason::StatedTwice {
            policy: entry.id(),
            value,
        });
    }
    select_at(index, entry, snapshot, value)
}

/// The value whose id is `value` for the policy `entry`, at `index` of its table, which its layer
/// states once, selected in `snapshot`, which a refusal leaves as it was: `index`.
fn select_at<'a>(
    index: usize,
    entry: &PolicyEntry,
    snapshot: &mut SessionPolicy,
    value: &'a str,
) -> Result<usize, Reason<'a>> {
    let id = entry.id();
    if entry.binding() == Binding::Build {
        return Err(Reason::BuildBound { policy: id, value });
    }
    let Some(place) = entry.values().place_of(value) else {
        return Err(Reason::UnknownValue {
            policy: id,
            value,
            values: entry.values(),
        });
    };
    select_policy_place(entry, snapshot, place)
        .map(|()| index)
        .map_err(|refused| refused.reason(Some(value)))
}

/// Where a limit's id is found: a field of one of the two snapshots, by its place in that
/// snapshot's table and the entry there, or a capacity alone or a constant of the build, which
/// neither holds.
#[derive(Clone, Copy)]
enum FoundLimit {
    Session(usize, &'static LimitEntry<SessionLimits>),
    Runtime(usize, &'static LimitEntry<RuntimeLimits>),
    Capacity(&'static str),
    Constant(&'static str),
}

impl FoundLimit {
    /// Where the limit whose id is `id` is, or `None` for an id the build has no limit of.
    fn find(id: &str) -> Option<Self> {
        if let Some(index) = session_limit(id) {
            return Some(Self::Session(index, SESSION_LIMITS.get(index)?));
        }
        if let Some(index) = LimitEntry::place_in(&RUNTIME_LIMITS, id) {
            return Some(Self::Runtime(index, RUNTIME_LIMITS.get(index)?));
        }
        CAPACITY_LIMITS
            .iter()
            .find(|capacity| *capacity == id)
            .map(Self::Capacity)
            .or_else(|| {
                BUILD_CONSTANT_LIMITS
                    .iter()
                    .find(|constant| *constant == id)
                    .map(Self::Constant)
            })
    }

    /// The limit's id, as the declaration spells it.
    fn id(self) -> &'static str {
        match self {
            Self::Session(_, entry) => entry.id(),
            Self::Runtime(_, entry) => entry.id(),
            Self::Capacity(id) | Self::Constant(id) => id,
        }
    }
}

/// A limit of either snapshot by its place: in `SESSION_LIMITS`, else past its count in
/// `RUNTIME_LIMITS`. A profile the build declares states its limits so, placed when the build is
/// compiled ([`Self::of`]), and an open that applies the profile compares no limit's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitAt(u8);

// Every limit of the two snapshots has a place a byte holds, `u8::MAX` left for none.
const _: () = assert!(
    match SESSION_LIMIT_COUNT.checked_add(RUNTIME_LIMIT_COUNT) {
        Some(count) => count < u8::MAX as usize,
        None => false,
    },
    "the limits of the two snapshots are past what a byte places"
);

impl LimitAt {
    /// The place of no limit.
    const NONE: Self = Self(u8::MAX);

    /// The place of the limit whose id is `id`, in a constant; the place of none for an id of no
    /// limit of either snapshot, which the build's check of a profile's row refuses first
    /// (`crate::profile_table::check_limit`).
    pub const fn of(id: &str) -> Self {
        let mut at: usize = 0;
        let mut session: &'static [LimitEntry<SessionLimits>] = &SESSION_LIMITS;
        while let [entry, tail @ ..] = session {
            if entry.is_named(id) {
                return Self::byte(at);
            }
            at = at.saturating_add(1);
            session = tail;
        }
        let mut runtime: &'static [LimitEntry<RuntimeLimits>] = &RUNTIME_LIMITS;
        while let [entry, tail @ ..] = runtime {
            if entry.is_named(id) {
                return Self::byte(at);
            }
            at = at.saturating_add(1);
            runtime = tail;
        }
        Self::NONE
    }

    /// The place `at`, which the assertion over the two counts holds in a byte.
    const fn byte(at: usize) -> Self {
        if at < u8::MAX as usize {
            // Under `u8::MAX`, checked above.
            Self(at as u8)
        } else {
            Self::NONE
        }
    }

    /// The place of the limit at `index` of `SESSION_LIMITS`.
    fn session(index: usize) -> Self {
        Self::byte(index)
    }

    /// Where the limit is, as a statement of its id finds it; `None` for no limit.
    fn found(self) -> Option<FoundLimit> {
        let at = usize::from(self.0);
        match SESSION_LIMITS.get(at) {
            Some(entry) => Some(FoundLimit::Session(at, entry)),
            None => {
                let at = at.checked_sub(SESSION_LIMIT_COUNT)?;
                RUNTIME_LIMITS
                    .get(at)
                    .map(|entry| FoundLimit::Runtime(at, entry))
            }
        }
    }
}

/// What a resolution by places refuses, by the rows of the build's tables: what names it
/// ([`Refused::reason`]) reads the ids, so a resolution whose refusal is dropped links none.
#[derive(Clone, Copy, Debug)]
enum Refused<'t> {
    /// The policy `entry` is decided by the build alone; `value` is the place of the value.
    BuildBound {
        entry: &'t PolicyEntry,
        value: usize,
    },
    /// The build's domain of the policy `entry` leaves the value at `value` out.
    OutsideDomain {
        entry: &'t PolicyEntry,
        value: usize,
    },
    /// The limit at `limit`, for `why`.
    Limit { limit: LimitAt, why: LimitRefused },
}

impl Refused<'_> {
    /// The refusal named by the ids: its value by `value`, the id a statement spelt it with, else
    /// by the policy's own.
    fn reason<'a>(self, value: Option<&'a str>) -> Reason<'a> {
        let text = |entry: &PolicyEntry, place: usize| {
            value
                .or_else(|| entry.values().get(place))
                .unwrap_or_default()
        };
        match self {
            Self::BuildBound { entry, value } => Reason::BuildBound {
                policy: entry.id(),
                value: text(entry, value),
            },
            Self::OutsideDomain { entry, value } => Reason::OutsideDomain {
                policy: entry.id(),
                value: text(entry, value),
                domain: entry.domain(),
            },
            Self::Limit { limit, why } => {
                why.reason(limit.found().map_or_else(|| "", |found| found.id()))
            }
        }
    }
}

/// Why a limit's value was refused, the limit not named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LimitRefused {
    /// No machine of the limit's scope reads it from the snapshot.
    NotRead,
    /// A runtime's limit, to a creator that holds no runtime's limits.
    WrongScope,
    /// The build's domain leaves the value, as it was judged, out.
    Outside { value: LimitValue, why: Outside },
}

impl LimitRefused {
    /// The refusal of the limit whose id is `limit`.
    fn reason<'a>(self, limit: &'static str) -> Reason<'a> {
        match self {
            Self::NotRead => Reason::LimitNotRead { limit },
            Self::WrongScope => Reason::LimitWrongScope {
                limit,
                scope: Scope::Runtime,
            },
            Self::Outside { value, why } => Reason::LimitOutsideDomain { limit, value, why },
        }
    }
}

/// The first refusal of a resolution by places ([`resolve_placed_into`]): the layer, and what it
/// refused by the places of the build's tables. A caller that answers a code drops it and reads
/// no id; [`Self::named`] is the refusal a resolution by ids answers.
#[derive(Clone, Copy, Debug)]
pub struct PlaceRefusal {
    /// The layer that stated what was refused.
    pub layer: Origin,
    refused: Refused<'static>,
}

impl PlaceRefusal {
    /// The refusal, its policy, value and limit named by their ids.
    pub fn named(self) -> Refusal<'static> {
        Refusal {
            layer: self.layer,
            reason: self.refused.reason(None),
        }
    }
}

/// The limits `layers` state, the lowest first, over the snapshots of `base`, each refusal pushed
/// onto `refusals`. What it returns is the caller's to drop when a refusal was pushed.
fn compose_limits<'a>(
    base: &Base,
    layers: &[(LimitOrigin, StatedLimits<'_, 'a>)],
    refusals: &mut Refusals<'a>,
) -> ResolvedLimits {
    let runtime = base.runtime_limits.unwrap_or(RuntimeLimits::BUILD);
    let mut resolved = ResolvedLimits::unchanged(base.session_limits, runtime);
    let holds_runtime = base.runtime_limits.is_some();
    for &(origin, statements) in layers {
        let ResolvedLimits {
            session,
            runtime,
            provenance,
        } = &mut resolved;
        let runtime = holds_runtime.then_some(runtime);
        let _ = select_limit_each(session, runtime, statements, |outcome| {
            match outcome {
                // The place of a limit in its table, which the provenance has one origin for each
                // of.
                Ok(FoundLimit::Session(index, _)) => {
                    if let Some(held) = provenance.session.get_mut(index) {
                        *held = origin;
                    }
                }
                Ok(FoundLimit::Runtime(index, _)) => {
                    if let Some(held) = provenance.runtime.get_mut(index) {
                        *held = origin;
                    }
                }
                // A capacity or a constant of the build is refused before anything is selected,
                // so it is never what was selected.
                Ok(FoundLimit::Capacity(_) | FoundLimit::Constant(_)) => {}
                Err(reason) => refusals.push(Refusal {
                    layer: origin.origin(),
                    reason,
                }),
            }
            ControlFlow::Continue(())
        });
    }
    resolved
}

/// Each statement of `stated`, in its order, selected in `session`, or in `runtime` for a limit of
/// a runtime when the creator holds one (`Some`): `outcome` is handed where each limit was found,
/// or why it was refused, which leaves the snapshots as they were, and ends the walk by breaking.
fn select_limit_each<'a>(
    session: &mut SessionLimits,
    mut runtime: Option<&mut RuntimeLimits>,
    stated: StatedLimits<'_, 'a>,
    mut outcome: impl FnMut(Result<FoundLimit, Reason<'a>>) -> ControlFlow<()>,
) -> ControlFlow<()> {
    match stated {
        StatedLimits::Read(statements) => {
            for (at, statement) in statements.iter().enumerate() {
                outcome(select_stated_limit(
                    session,
                    runtime.as_deref_mut(),
                    statements.get(..at).unwrap_or_default(),
                    statement,
                ))?;
            }
        }
        StatedLimits::Set(set) => {
            for (index, entry, value) in set.stated() {
                outcome(select_found(
                    session,
                    runtime.as_deref_mut(),
                    FoundLimit::Session(index, entry),
                    value,
                ))?;
            }
        }
        StatedLimits::Placed(statements) => {
            for &(at, value) in statements {
                // Every place a profile states is a limit's: the build checks the row first.
                let Some(found) = at.found() else {
                    continue;
                };
                outcome(select_found(session, runtime.as_deref_mut(), found, value))?;
            }
        }
    }
    ControlFlow::Continue(())
}

/// `statement`, which its layer states after `earlier`, found by its id and selected as
/// [`select_found`] selects it: where the limit was found.
fn select_stated_limit<'a>(
    session: &mut SessionLimits,
    runtime: Option<&mut RuntimeLimits>,
    earlier: &[LimitStatement<'a>],
    statement: &LimitStatement<'a>,
) -> Result<FoundLimit, Reason<'a>> {
    let (limit, value) = (statement.limit, statement.value);
    let Some(found) = FoundLimit::find(limit) else {
        return Err(Reason::UnknownLimit { limit });
    };
    if earlier.iter().any(|stated| stated.limit == limit) {
        return Err(Reason::LimitStatedTwice { limit: found.id() });
    }
    select_found(session, runtime, found, value)
}

/// `value` for the limit `found`, which its layer states once, selected in `session`, or in
/// `runtime` for a limit of a runtime when the creator holds one (`Some`), which a refusal leaves
/// as they were: `found`.
fn select_found<'a>(
    session: &mut SessionLimits,
    runtime: Option<&mut RuntimeLimits>,
    found: FoundLimit,
    value: LimitValue,
) -> Result<FoundLimit, Reason<'a>> {
    let id = found.id();
    let selected = match found {
        FoundLimit::Capacity(_) => return Err(Reason::LimitBuildOnly { limit: id }),
        FoundLimit::Constant(_) => return Err(Reason::LimitBuildConstant { limit: id }),
        FoundLimit::Session(_, entry) => select_limit_place(entry, session, value),
        // Before the scope: a limit no machine reads is refused whatever is stated.
        FoundLimit::Runtime(_, entry) if !entry.read_from_snapshot() => Err(LimitRefused::NotRead),
        FoundLimit::Runtime(_, entry) => match runtime {
            Some(runtime) => select_limit_place(entry, runtime, value),
            None => Err(LimitRefused::WrongScope),
        },
    };
    selected.map(|()| found).map_err(|why| why.reason(id))
}

/// `value` selected in `snapshot` through `entry`, which refuses what the build's domain leaves
/// out and leaves `snapshot` as it was, the limit named: what [`select_limit_place`] answers.
#[cfg(test)]
fn select_limit<'a, S: LimitIds>(
    entry: &LimitEntry<S>,
    snapshot: &mut S,
    value: LimitValue,
) -> Result<(), Reason<'a>> {
    select_limit_place(entry, snapshot, value).map_err(|why| why.reason(entry.id()))
}

/// `value` selected in `snapshot` through `entry`, which refuses a limit no machine reads and
/// what the build's domain leaves out, and leaves `snapshot` as it was: the one selection of a
/// limit, which reads none of the ids. A bound stated as `0` is refused before the domain: a
/// quota of `0` is what a build that sizes a table of no rows runs with, and a layer that states
/// it would admit nothing.
fn select_limit_place<S: LimitIds>(
    entry: &LimitEntry<S>,
    snapshot: &mut S,
    value: LimitValue,
) -> Result<(), LimitRefused> {
    selectable(entry, value)?;
    match entry.select_placed(snapshot, value) {
        Some(selected) => selected.map_err(|(value, why)| LimitRefused::Outside { value, why }),
        None => Err(LimitRefused::NotRead),
    }
}

/// Whether `entry` takes a statement of `value` at all, its domain not asked: refused for a limit
/// no machine reads and for a bound stated as `0`.
fn selectable<S: LimitIds>(entry: &LimitEntry<S>, value: LimitValue) -> Result<(), LimitRefused> {
    if !entry.read_from_snapshot() {
        return Err(LimitRefused::NotRead);
    }
    if entry.kind() == LimitKind::Bound && value == LimitValue::Integer(0) {
        return Err(LimitRefused::Outside {
            value,
            why: Outside::Below { least: 1 },
        });
    }
    Ok(())
}

/// `base` with what a caller states and no document: the profile `overrides` names, then its
/// statements and its limits ([`Origin::Api`]). It answers what `resolve_document_under` answers
/// for a document with no `zext` member, without reading a document, so a build that is handed none
/// links no reader of one.
// The refusals are held inline because the core has no heap to box them in.
#[allow(clippy::result_large_err)]
pub fn resolve_under<'a>(
    base: impl Into<Base>,
    overrides: Overrides<'_, 'a>,
) -> Result<Resolved, Refusals<'a>> {
    let base = base.into();
    let mut refusals = Refusals::new();
    let stated = overrides.profile;
    let api = Layer {
        origin: Origin::Api,
        statements: overrides.statements,
    };
    let mut resolved = match stated {
        Some(profile) => compose(
            &BUILD_POLICIES,
            base.policy,
            &[profile.layer(), api],
            &mut refusals,
        ),
        None => compose(&BUILD_POLICIES, base.policy, &[api], &mut refusals),
    };
    #[cfg(wz_profile_limits)]
    let limit_layers = [profile_limits(stated), (LimitOrigin::Api, overrides.limits)];
    #[cfg(not(wz_profile_limits))]
    let limit_layers = [(LimitOrigin::Api, overrides.limits)];
    resolved.limits = compose_limits(&base, &limit_layers, &mut refusals);
    if refusals.is_empty() {
        Ok(resolved)
    } else {
        Err(refusals)
    }
}

/// What the `zext` member of a document states, read by a caller that keeps no tree of it: the
/// profile it names, the statements of its `zext/policies` and those of its `zext/limits`, each
/// read in the document's order or held by the build's table. `Default` is a document with no
/// `zext` member.
#[derive(Clone, Copy, Debug, Default)]
pub struct DocumentLayers<'s, 'a> {
    /// The profile `zext/profile` names, if it names one, found by the reader of the document.
    pub profile: Option<&'static Profile>,
    /// The members of `zext/policies`.
    pub statements: Stated<'s, 'a>,
    /// The members of `zext/limits`.
    pub limits: StatedLimits<'s, 'a>,
}

/// `base` with the document's layers and what the caller states over them, as
/// `resolve_document_under` resolves a document whose `zext` member states `document`: the
/// profile `overrides` names, else the document's, then the document's statements
/// ([`Origin::Document`]), then the caller's ([`Origin::Api`]), and the two layers of limits over
/// the limits of `base`. For a reader that walks the document and keeps what it states in storage
/// of its own, with no tree; the key ids a document states are that reader's to judge.
// The refusals are held inline because the core has no heap to box them in.
#[allow(clippy::result_large_err)]
pub fn resolve_layers_under<'a>(
    base: impl Into<Base>,
    document: DocumentLayers<'_, 'a>,
    overrides: Overrides<'_, 'a>,
) -> Result<Resolved, Refusals<'a>> {
    let mut refusals = Refusals::new();
    let resolved = compose_document(
        &BUILD_POLICIES,
        base.into(),
        document,
        overrides,
        &mut refusals,
    );
    if refusals.is_empty() {
        Ok(resolved)
    } else {
        Err(refusals)
    }
}

/// `document` and then `overrides` over `base` by the policies of `table`, each refusal pushed
/// onto `refusals`.
fn compose_document<'a>(
    table: &PolicyTable<'_>,
    base: Base,
    document: DocumentLayers<'_, 'a>,
    overrides: Overrides<'_, 'a>,
    refusals: &mut Refusals<'a>,
) -> Resolved {
    let stated_in_document = Layer {
        origin: Origin::Document,
        statements: document.statements,
    };
    let api = Layer {
        origin: Origin::Api,
        statements: overrides.statements,
    };
    let chosen = overrides.profile.or(document.profile);
    let mut resolved = match chosen {
        Some(profile) => compose(
            table,
            base.policy,
            &[profile.layer(), stated_in_document, api],
            refusals,
        ),
        None => compose(table, base.policy, &[stated_in_document, api], refusals),
    };
    #[cfg(wz_profile_limits)]
    let limit_layers = [
        profile_limits(chosen),
        (LimitOrigin::Document, document.limits),
        (LimitOrigin::Api, overrides.limits),
    ];
    #[cfg(not(wz_profile_limits))]
    let limit_layers = [
        (LimitOrigin::Document, document.limits),
        (LimitOrigin::Api, overrides.limits),
    ];
    resolved.limits = compose_limits(&base, &limit_layers, refusals);
    resolved
}

/// [`resolve_layers_under`] for a creator that keeps no record of where each value came from,
/// written where its snapshots lie: the profile `overrides` names, else the document's, then the
/// document's statements and the caller's over `policy`, then the document's limits and the
/// caller's over `session`, and over `runtime` for a limit of a runtime when the creator holds
/// one (`Some`). Over the same snapshots it accepts what `resolve_layers_under` accepts, writes
/// the snapshots that resolves and answers the first refusal that would list; what was written by
/// then is no resolution, and the caller drops it. A creator that holds no document hands it none
/// (`DocumentLayers::default()`), and resolves what [`resolve_under`] resolves.
///
/// No [`Resolved`] and no [`Refusals`] is made: the origin of every policy and limit and room
/// for eight refusals are what make a resolution heavy on the stack of an open that is to stay
/// shallow.
// The refusal is held inline because the core has no heap to box it in.
#[allow(clippy::result_large_err)]
pub fn resolve_layers_into<'a>(
    document: DocumentLayers<'_, 'a>,
    overrides: Overrides<'_, 'a>,
    policy: &mut SessionPolicy,
    session: &mut SessionLimits,
    mut runtime: Option<&mut RuntimeLimits>,
) -> Result<(), Refusal<'a>> {
    let chosen = overrides.profile.or(document.profile);
    if let Some(profile) = chosen {
        write_layer(&BUILD_POLICIES, policy, &profile.layer())?;
    }
    for layer in [
        Layer {
            origin: Origin::Document,
            statements: document.statements,
        },
        Layer {
            origin: Origin::Api,
            statements: overrides.statements,
        },
    ] {
        write_layer(&BUILD_POLICIES, policy, &layer)?;
    }
    #[cfg(wz_profile_limits)]
    if let Some(profile) = chosen {
        write_limits(
            session,
            runtime.as_deref_mut(),
            Origin::Profile(profile.id()),
            profile.limit_layer().1,
        )?;
    }
    write_limits(
        session,
        runtime.as_deref_mut(),
        Origin::Document,
        document.limits,
    )?;
    write_limits(session, runtime, Origin::Api, overrides.limits)
}

/// The profile of the build `id` names, for a door that answers its caller with the refusal: an id
/// the build has no profile for is refused in `layer`, the layer that named it.
// The refusal is held inline because the core has no heap to box it in.
#[allow(clippy::result_large_err)]
pub fn profile_named<'a>(id: &'a str, layer: Origin) -> Result<&'static Profile, Refusal<'a>> {
    Profile::find(id).ok_or(Refusal {
        layer,
        reason: Reason::UnknownProfile { profile: id },
    })
}

/// Each limit `stated` in `layer`, in its order, selected in `session`, or in `runtime` for a
/// limit of a runtime when the creator holds one (`Some`), up to the first that is refused, which
/// is answered.
// The refusal is held inline because the core has no heap to box it in.
#[allow(clippy::result_large_err)]
fn write_limits<'a>(
    session: &mut SessionLimits,
    runtime: Option<&mut RuntimeLimits>,
    layer: Origin,
    stated: StatedLimits<'_, 'a>,
) -> Result<(), Refusal<'a>> {
    let mut refused = None;
    let _ = select_limit_each(session, runtime, stated, |outcome| match outcome {
        Ok(_) => ControlFlow::Continue(()),
        Err(reason) => {
            refused = Some(reason);
            ControlFlow::Break(())
        }
    });
    match refused {
        Some(reason) => Err(Refusal { layer, reason }),
        None => Ok(()),
    }
}

/// What an open composes, each layer held by the places of the build's tables: the profile a door
/// found, the sets a document's reader kept, and the caller's set.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlacedLayers<'s> {
    /// The profile the caller names, else the document's.
    pub profile: Option<&'static Profile>,
    /// The document's `zext/policies` and `zext/limits`.
    pub document: Option<(&'s PolicySet, &'s LimitSet)>,
    /// What the caller states beside the document.
    pub api: Option<&'s PolicySet>,
}

#[cfg(feature = "shared-key-ids")]
impl PlacedLayers<'_> {
    /// The `MAX_SHARED_KEY_IDS` [`resolve_placed_into`] composes of the layers over `base`, for
    /// layers the build composes: the document's, else the profile's, else `base`'s. A door counts
    /// a dictionary against it before any session is opened, and composes nothing else.
    pub fn max_shared_key_ids(&self, base: &SessionLimits) -> Quota {
        const AT: LimitAt = LimitAt::of(<MaxSharedKeyIds as LimitSpec>::LIMIT);
        let document = self
            .document
            .and_then(|(_, limits)| limits.held(usize::from(AT.0)));
        let of_profile = || {
            let mut limits = self.profile?.placed_limits().iter();
            limits.find_map(|&(limit, value)| (limit == AT).then_some(value))
        };
        match document.or_else(of_profile) {
            Some(value) => Quota::of_value(value),
            None => base.max_shared_key_ids(),
        }
    }
}

/// [`resolve_layers_into`] for an open, whose layers are held by places: the profile, the
/// document's statements and the caller's written over `policy`, then the profile's limits
/// (`[profile.limits]`) and the document's over `session`, up to the first refusal, which is
/// answered by its places. A creator that opens a session holds no runtime's limits, so a
/// runtime's limit a profile states is refused. No id is compared or named here: a caller that
/// answers a code links none of them, and one that names the refusal reads them
/// ([`PlaceRefusal::named`]).
pub fn resolve_placed_into(
    layers: PlacedLayers<'_>,
    policy: &mut SessionPolicy,
    session: &mut SessionLimits,
) -> Result<(), PlaceRefusal> {
    let profile_origin = layers.profile.map(|profile| Origin::Profile(profile.id()));
    let at = |layer: Origin| move |refused: Refused<'static>| PlaceRefusal { layer, refused };
    for (origin, statements) in [
        (
            profile_origin,
            layers.profile.map(|profile| &profile.statements),
        ),
        (
            Some(Origin::Document),
            layers.document.map(|(statements, _)| statements),
        ),
        (Some(Origin::Api), layers.api),
    ] {
        if let (Some(origin), Some(statements)) = (origin, statements) {
            write_policy_set(policy, statements).map_err(at(origin))?;
        }
    }
    if let (Some(origin), Some(profile)) = (profile_origin, layers.profile) {
        write_placed_limits(session, profile.placed_limits()).map_err(at(origin))?;
    }
    if let Some((_, limits)) = layers.document {
        write_limit_set(session, limits).map_err(at(Origin::Document))?;
    }
    Ok(())
}

/// Each policy `set` states selected in `snapshot`, in the order of [`POLICIES`], up to the first
/// that is refused.
fn write_policy_set(snapshot: &mut SessionPolicy, set: &PolicySet) -> Result<(), Refused<'static>> {
    for (_, entry, place) in placed(&POLICIES, set) {
        select_policy_place(entry, snapshot, place)?;
    }
    Ok(())
}

/// Each limit of a session `set` states selected in `session`, in the order of
/// [`SESSION_LIMITS`], up to the first that is refused.
fn write_limit_set(session: &mut SessionLimits, set: &LimitSet) -> Result<(), Refused<'static>> {
    for (index, entry, value) in set.stated() {
        select_limit_place(entry, session, value).map_err(|why| Refused::Limit {
            limit: LimitAt::session(index),
            why,
        })?;
    }
    Ok(())
}

/// Each limit `placed` states, in its order, selected in `session` by its place, up to the first
/// that is refused: a runtime's limit is refused, as a creator that opens a session holds none.
fn write_placed_limits(
    session: &mut SessionLimits,
    placed: &[(LimitAt, LimitValue)],
) -> Result<(), Refused<'static>> {
    for &(limit, value) in placed {
        let selected = match SESSION_LIMITS.get(usize::from(limit.0)) {
            Some(entry) => select_limit_place(entry, session, value),
            // Every place a profile states is a limit's (the build checks the row first), and the
            // build refuses one no machine reads: a place past the session's is a runtime's.
            None => Err(LimitRefused::WrongScope),
        };
        selected.map_err(|why| Refused::Limit { limit, why })?;
    }
    Ok(())
}

/// Each statement of `layer` selected in `snapshot` by the policies of `table`, in its order, up
/// to the first that is refused, which is answered.
// The refusal is held inline because the core has no heap to box it in.
#[allow(clippy::result_large_err)]
fn write_layer<'a>(
    table: &PolicyTable<'_>,
    snapshot: &mut SessionPolicy,
    layer: &Layer<'_, 'a>,
) -> Result<(), Refusal<'a>> {
    let mut refused = None;
    let _ = select_each(table, snapshot, layer.statements, |outcome| match outcome {
        Ok(_) => ControlFlow::Continue(()),
        Err(reason) => {
            refused = Some(reason);
            ControlFlow::Break(())
        }
    });
    match refused {
        Some(reason) => Err(Refusal {
            layer: layer.origin,
            reason,
        }),
        None => Ok(()),
    }
}

#[cfg(feature = "alloc")]
pub use from_json5::{
    resolve_document, resolve_document_under, statements_from_json5, DocumentStatements,
};

#[cfg(feature = "alloc")]
mod from_json5 {
    use alloc::vec::Vec;

    #[cfg(not(feature = "key-wire-forms"))]
    use super::KeyIdsReason;
    use super::{
        compose_document, profile_named, Base, DocumentLayers, DocumentTransport, LimitStatement,
        Origin, Overrides, PolicyTable, Reason, Refusal, Refusals, Resolved, Stated, StatedLimits,
        Statement, BUILD_POLICIES, DOCUMENT_VERSION, EXT_MEMBER,
    };
    use crate::json5::{number_as_u64, Json5Value};
    use crate::limit_binding::{LimitValue, UNBOUNDED};

    /// What the `zext` member of a document states: the profile it names, the statements of its
    /// `zext/policies` and of its `zext/limits`, each in the document's order, the key ids of its
    /// `zext/key-ids`, and the node's own address its `zext/owned-address` states.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct DocumentStatements<'a> {
        /// The id `zext/profile` names, if it names one.
        pub profile: Option<&'a str>,
        /// The members of `zext/policies`, each a policy's id and a value's id.
        pub statements: Vec<Statement<'a>>,
        /// The members of `zext/limits`, each a limit's id and its value.
        pub limits: Vec<LimitStatement<'a>>,
        /// The dictionary and the endpoints' key-wire forms `zext/key-ids` states; nothing when
        /// the document states no such member.
        #[cfg(feature = "key-wire-forms")]
        pub key_ids: crate::shared_key_ids::KeyIdsAtOpen,
        /// The version of the document's format `zext/version` states, if it states one; a
        /// version this build does not read is refused.
        pub version: Option<u64>,
        /// What `zext/transport` states the links of the session open on, if it states it.
        pub transport: Option<DocumentTransport>,
        /// The node's own IPv4 address `zext/owned-address` states, which heads a zid
        /// `zid-derivation = address-ports` derives; `None` when the document states none.
        pub owned_address: Option<[u8; 4]>,
    }

    /// The profile and the statements the `zext` member of `tree` states, or every refusal of its
    /// shape: a `zext`, `zext/policies` or `zext/limits` that is not an object, a policy's value
    /// that is not a string, a limit's value that is neither a whole number nor `unbounded`, a
    /// `zext/version` other than [`DOCUMENT_VERSION`](super::DOCUMENT_VERSION), a
    /// `zext/transport` that names no [`DocumentTransport`](super::DocumentTransport), a member of
    /// `zext` other than `version`, `profile`, `policies`, `limits`, `key-ids`, `owned-address`
    /// and `transport`, a member stated twice, every refusal of `zext/key-ids`
    /// ([`super::KeyIdsReason`]), a `zext/owned-address` that is not a string or names no IPv4
    /// address of a node. A document with no `zext` member states nothing. Whether the policies, the limits, the
    /// values and the profile exist, and whether the open carries the transport stated, is for
    /// [`resolve_document`].
    // The refusals are held inline because the core has no heap to box them in.
    #[allow(clippy::result_large_err)]
    pub fn statements_from_json5(
        tree: &Json5Value,
    ) -> Result<DocumentStatements<'_>, Refusals<'_>> {
        let mut refusals = Refusals::new();
        let read = read_ext_member(tree, &mut refusals);
        if refusals.is_empty() {
            Ok(read)
        } else {
            Err(refusals)
        }
    }

    /// `base` with the profile the `zext` member of `tree` names and then its own policies over
    /// it ([`super::resolve`]), and its own limits over the limits of `base`, or every refusal
    /// found, of the document's shape and of its statements. A document with no `zext` member is
    /// `base`, every value from the build defaults. A `SessionPolicy` is a base that holds a
    /// session's limits alone ([`Base::session`]).
    // The refusals are held inline because the core has no heap to box them in.
    #[allow(clippy::result_large_err)]
    pub fn resolve_document(
        base: impl Into<Base>,
        tree: &Json5Value,
    ) -> Result<Resolved, Refusals<'_>> {
        resolve_document_in(&BUILD_POLICIES, base.into(), tree, Overrides::default())
    }

    /// [`resolve_document`] with what the open's caller states over the document: the profile
    /// `overrides` names stands in for the one the document names, and its statements and its
    /// limits are the last layer ([`Origin::Api`]). A profile the document names that the build
    /// does not have is refused though `overrides` names another: the document is judged whole
    /// whatever is stated over it.
    // The refusals are held inline because the core has no heap to box them in.
    #[allow(clippy::result_large_err)]
    pub fn resolve_document_under<'a>(
        base: impl Into<Base>,
        tree: &'a Json5Value,
        overrides: Overrides<'_, 'a>,
    ) -> Result<Resolved, Refusals<'a>> {
        resolve_document_in(&BUILD_POLICIES, base.into(), tree, overrides)
    }

    // The policies are a parameter so a test can resolve with a policy the build does not have.
    #[allow(clippy::result_large_err)]
    pub(super) fn resolve_document_in<'a>(
        table: &PolicyTable<'_>,
        base: Base,
        tree: &'a Json5Value,
        overrides: Overrides<'_, 'a>,
    ) -> Result<Resolved, Refusals<'a>> {
        let mut refusals = Refusals::new();
        let read = read_ext_member(tree, &mut refusals);
        let profile = read.profile.and_then(|id| {
            profile_named(id, Origin::Document)
                .map_err(|refused| refusals.push(refused))
                .ok()
        });
        let document = DocumentLayers {
            profile,
            statements: Stated::Read(&read.statements),
            limits: StatedLimits::Read(&read.limits),
        };
        let resolved = compose_document(table, base, document, overrides, &mut refusals);
        // The readers of a tree open their links on the system's sockets: none is handed a
        // transport of the program's, so a document that asks for one is refused.
        if let Some(reason) = read
            .transport
            .and_then(|transport| transport.refusal(false))
        {
            refusals.push(Refusal {
                layer: Origin::Document,
                reason,
            });
        }
        // The reader of `zext/key-ids` cannot count the dictionary against a limit the same
        // document may state; the composed limits can.
        #[cfg(feature = "shared-key-ids")]
        if let Err(crate::shared_key_ids::KeyIdsRefused::TooMany { stated, limit }) =
            read.key_ids.check_limits(&resolved.limits.session)
        {
            refusals.push(Refusal {
                layer: Origin::Document,
                reason: Reason::KeyIds(super::KeyIdsReason::TooMany { stated, limit }),
            });
        }
        if refusals.is_empty() {
            Ok(resolved)
        } else {
            Err(refusals)
        }
    }

    /// The members of the document's `zext` tree already read, so a second one is refused.
    #[derive(Default)]
    struct Seen {
        member: bool,
        version: bool,
        transport: bool,
        profile: bool,
        policies: bool,
        limits: bool,
        key_ids: bool,
        owned_address: bool,
    }

    fn refuse<'a>(refusals: &mut Refusals<'a>, reason: Reason<'a>) {
        refusals.push(Refusal {
            layer: Origin::Document,
            reason,
        });
    }

    /// Every `zext` member of `tree` read, each refusal of its shape pushed onto `refusals`.
    fn read_ext_member<'a>(
        tree: &'a Json5Value,
        refusals: &mut Refusals<'a>,
    ) -> DocumentStatements<'a> {
        let mut read = DocumentStatements::default();
        let Json5Value::Object(members) = tree else {
            return read;
        };
        let mut seen = Seen::default();
        for (key, member) in members {
            if key != EXT_MEMBER {
                continue;
            }
            if seen.member {
                refuse(refusals, Reason::MemberStatedTwice { member: EXT_MEMBER });
            }
            seen.member = true;
            match member {
                Json5Value::Object(members) => {
                    read_ext_members(members, &mut seen, &mut read, refusals);
                }
                _ => refuse(refusals, Reason::NotAnObject { member: EXT_MEMBER }),
            }
        }
        read
    }

    fn read_ext_members<'a>(
        members: &'a [(alloc::string::String, Json5Value)],
        seen: &mut Seen,
        read: &mut DocumentStatements<'a>,
        refusals: &mut Refusals<'a>,
    ) {
        for (key, value) in members {
            match key.as_str() {
                "profile" => {
                    if seen.profile {
                        refuse(
                            refusals,
                            Reason::MemberStatedTwice {
                                member: crate::ext_member!("profile"),
                            },
                        );
                    }
                    seen.profile = true;
                    match value {
                        Json5Value::String(id) => {
                            if read.profile.is_none() {
                                read.profile = Some(id.as_str());
                            }
                        }
                        _ => refuse(
                            refusals,
                            Reason::NotAString {
                                within: EXT_MEMBER,
                                member: "profile",
                            },
                        ),
                    }
                }
                "policies" => {
                    if seen.policies {
                        refuse(
                            refusals,
                            Reason::MemberStatedTwice {
                                member: crate::ext_member!("policies"),
                            },
                        );
                    }
                    seen.policies = true;
                    let Json5Value::Object(stated) = value else {
                        refuse(
                            refusals,
                            Reason::NotAnObject {
                                member: crate::ext_member!("policies"),
                            },
                        );
                        continue;
                    };
                    for (policy, value) in stated {
                        match value {
                            Json5Value::String(text) => read
                                .statements
                                .push(Statement::new(policy.as_str(), text.as_str())),
                            _ => refuse(
                                refusals,
                                Reason::NotAString {
                                    within: crate::ext_member!("policies"),
                                    member: policy.as_str(),
                                },
                            ),
                        }
                    }
                }
                "key-ids" => {
                    if seen.key_ids {
                        refuse(
                            refusals,
                            Reason::MemberStatedTwice {
                                member: crate::ext_member!("key-ids"),
                            },
                        );
                    }
                    seen.key_ids = true;
                    #[cfg(feature = "key-wire-forms")]
                    {
                        read.key_ids = crate::shared_key_ids::read_document_member(
                            value,
                            crate::shared_key_ids::form_in_domain,
                            refusals,
                        );
                    }
                    #[cfg(not(feature = "key-wire-forms"))]
                    refuse(refusals, Reason::KeyIds(KeyIdsReason::NotInBuild));
                }
                "limits" => {
                    if seen.limits {
                        refuse(
                            refusals,
                            Reason::MemberStatedTwice {
                                member: crate::ext_member!("limits"),
                            },
                        );
                    }
                    seen.limits = true;
                    let Json5Value::Object(stated) = value else {
                        refuse(
                            refusals,
                            Reason::NotAnObject {
                                member: crate::ext_member!("limits"),
                            },
                        );
                        continue;
                    };
                    for (limit, value) in stated {
                        match limit_value(value) {
                            Some(value) => {
                                read.limits.push(LimitStatement::new(limit.as_str(), value))
                            }
                            None => refuse(
                                refusals,
                                Reason::NotALimitValue {
                                    limit: limit.as_str(),
                                },
                            ),
                        }
                    }
                }
                "version" => {
                    if seen.version {
                        refuse(
                            refusals,
                            Reason::MemberStatedTwice {
                                member: crate::ext_member!("version"),
                            },
                        );
                    }
                    seen.version = true;
                    match version_value(value) {
                        Some(version) if version == DOCUMENT_VERSION => {
                            if read.version.is_none() {
                                read.version = Some(version);
                            }
                        }
                        Some(version) => refuse(refusals, Reason::UnsupportedVersion { version }),
                        None => refuse(refusals, Reason::NotAVersion),
                    }
                }
                "transport" => {
                    if seen.transport {
                        refuse(
                            refusals,
                            Reason::MemberStatedTwice {
                                member: crate::ext_member!("transport"),
                            },
                        );
                    }
                    seen.transport = true;
                    match value {
                        Json5Value::String(id) => match DocumentTransport::from_id(id) {
                            Some(transport) => {
                                if read.transport.is_none() {
                                    read.transport = Some(transport);
                                }
                            }
                            None => refuse(
                                refusals,
                                Reason::UnknownTransport {
                                    transport: id.as_str(),
                                },
                            ),
                        },
                        _ => refuse(
                            refusals,
                            Reason::NotAString {
                                within: EXT_MEMBER,
                                member: "transport",
                            },
                        ),
                    }
                }
                "owned-address" => {
                    if seen.owned_address {
                        refuse(
                            refusals,
                            Reason::MemberStatedTwice {
                                member: crate::ext_member!("owned-address"),
                            },
                        );
                    }
                    seen.owned_address = true;
                    let Json5Value::String(text) = value else {
                        refuse(
                            refusals,
                            Reason::NotAString {
                                within: EXT_MEMBER,
                                member: "owned-address",
                            },
                        );
                        continue;
                    };
                    match crate::zid_derivation::parse_owned_address(text) {
                        Ok(address) => {
                            if read.owned_address.is_none() {
                                read.owned_address = Some(address);
                            }
                        }
                        Err(why) => refuse(
                            refusals,
                            Reason::OwnedAddress {
                                text: text.as_str(),
                                why,
                            },
                        ),
                    }
                }
                other => refuse(refusals, Reason::UnknownMember { member: other }),
            }
        }
    }

    /// The version a document's `zext/version` states: a whole number, read as every number of
    /// the configuration is ([`number_as_u64`]). `None` for anything else.
    fn version_value(value: &Json5Value) -> Option<u64> {
        match value {
            Json5Value::Number(text) => number_as_u64(text),
            _ => None,
        }
    }

    /// The value a member of `zext/limits` states: a whole number a `usize` holds, read as every
    /// number of the configuration is ([`number_as_u64`]), or `unbounded`. `None` for anything
    /// else.
    fn limit_value(value: &Json5Value) -> Option<LimitValue> {
        match value {
            Json5Value::Number(text) => number_as_u64(text)
                .and_then(|number| usize::try_from(number).ok())
                .map(LimitValue::Integer),
            Json5Value::String(text) if text == UNBOUNDED => Some(LimitValue::Unbounded),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limit_binding::{LimitSpec, Quota};
    use crate::limits::MaxSubscriptions;
    use crate::policy::{EventRingFull, KeySet, SubscriberOverload};
    use crate::policy_binding::{
        Bound, Domain, FieldAt, Mutability, OutsideDomain, PolicyField, PolicyValue, Scope,
        SelectError, Wire,
    };
    use std::format;
    use std::string::String;
    use std::vec::Vec;

    /// A two-value policy whose build allows only `On`, its default: a domain of one value, built
    /// as `policy_binding`'s tests build one.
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

    /// No field of the snapshot holds it, so it is selected into a `Bound` of its own, which
    /// refuses what its domain leaves out as a field's `select_*` does.
    impl PolicyField for Pinned {
        const FIELD: FieldAt = FieldAt::fixture::<Self>();

        fn select_in(_policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
            Bound::<Self, 1>::select(value).map(|_| ())
        }

        fn held_in(_policy: &SessionPolicy) -> Self {
            Self::DEFAULT
        }
    }

    /// A policy only the build decides, every value of it allowed.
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

    /// The build's policies with the first replaced by `entry`.
    fn table_with(entry: PolicyEntry) -> [PolicyEntry; POLICY_COUNT] {
        let mut table = POLICIES;
        table[0] = entry;
        table
    }

    fn document<'s, 'a>(statements: &'s [Statement<'a>]) -> Layer<'s, 'a> {
        Layer {
            origin: Origin::Document,
            statements: Stated::Read(statements),
        }
    }

    /// A set holds the facts of the statements it was stated from, and the resolution reads it as
    /// it reads them, in whatever order they came: the same snapshot, from the same layer.
    #[test]
    fn a_set_resolves_as_the_statements_it_holds_in_any_order() {
        let (Some(overload), Some(ring)) =
            (another::<SubscriberOverload>(), another::<EventRingFull>())
        else {
            // The build allows one value of each: there is nothing to state but the defaults.
            return;
        };
        let stated = [
            Statement::new("subscriber-overload", id_of(overload)),
            Statement::new("event-ring-full", id_of(ring)),
        ];
        let reversed = [stated[1], stated[0]];
        let mut set = PolicySet::new();
        for statement in reversed {
            set.state(statement)
                .expect("the build has the policy and the value");
        }
        assert_eq!(set.len(), 2);
        assert!(set.value_of("event-ring-full").is_some() && set.value_of("key-set").is_none());
        let resolved = |statements| {
            resolve(
                SessionPolicy::defaults(),
                &[Layer {
                    origin: Origin::Api,
                    statements,
                }],
            )
            .expect("every value allowed")
        };
        let from_set = resolved(Stated::Set(&set));
        assert_eq!(resolved(Stated::Read(&stated)), from_set);
        assert_eq!(resolved(Stated::Read(&reversed)), from_set);
        assert_eq!(from_set.policy.event_ring_full(), ring);
        assert_eq!(
            from_set.provenance.origin("subscriber-overload"),
            Some(Origin::Api)
        );
    }

    /// A walk of a set finds each policy it states and no other, in the order of the build's table,
    /// wherever two stated ones lie beside each other, a word apart or at the table's end. Turned
    /// red by a word passed over that holds a stated policy, or by a walk that ends before the
    /// last policies, fewer than a word.
    #[test]
    fn a_walk_of_a_set_finds_what_it_states_and_no_more() {
        assert_eq!(PolicySet::new().next_stated(0), None);
        for first in 0..POLICY_COUNT {
            for second in first..POLICY_COUNT {
                let mut set = PolicySet::new();
                set.hold(first, 1);
                set.hold(second, 1);
                let mut stated = std::vec![first];
                if second != first {
                    stated.push(second);
                }
                let walked: std::vec::Vec<_> =
                    placed(&POLICIES, &set).map(|(index, _, _)| index).collect();
                assert_eq!(walked, stated);
                assert_eq!(set.iter().count(), stated.len());
                assert!(!set.is_empty());
                // The byte handed is the policy's own, not a neighbour's of its word.
                set.hold(second, 0x82);
                set.hold(first, 0x81);
                assert_eq!(set.next_stated(0), Some((first, 0x81)));
                let after = (second != first).then_some((second, 0x82));
                assert_eq!(set.next_stated(first + 1), after);
            }
        }
    }

    /// A walk of a set of limits finds each it states with its value, in the order of the table,
    /// the first and the last of a word among them. Turned red by a bit left in place, which a
    /// walk never passes, or by one read in another word's place.
    #[test]
    fn a_walk_of_a_set_of_limits_finds_what_it_states_and_no_more() {
        assert_eq!(LimitSet::new().stated().count(), 0);
        let mut all = LimitSet::new();
        for (index, entry) in SESSION_LIMITS.iter().enumerate().rev() {
            let value = if index % 2 == 0 {
                LimitValue::Unbounded
            } else {
                LimitValue::Integer(index)
            };
            let statement = LimitStatement::new(entry.id(), value);
            let mut one = LimitSet::new();
            one.state(statement).expect("a limit of the build");
            all.state(statement).expect("a limit of the build");
            let walked: std::vec::Vec<_> = one.stated().map(|(at, _, held)| (at, held)).collect();
            assert_eq!(walked, [(index, value)]);
        }
        let walked: std::vec::Vec<_> = all.stated().map(|(at, _, _)| at).collect();
        assert_eq!(
            walked,
            (0..SESSION_LIMITS.len()).collect::<std::vec::Vec<_>>()
        );
    }

    /// A set whose text states a policy once takes the first value of each the resolution selects
    /// and refuses the second, the same one again too, each time left as it was; a policy refused
    /// for its value may be stated after it. Turned red by a second value that replaces the first,
    /// or by a refused one that is held.
    #[test]
    fn a_set_stated_once_refuses_the_second_value_of_a_policy() {
        let mut set = PolicySet::new();
        assert!(!set.admit_once(b"key-set", b"ajar"));
        assert!(!set.admit_once(b"no-such-policy", b"open"));
        assert!(set.is_empty());
        for entry in &POLICIES {
            let policy = entry.id().as_bytes();
            let (mut own, mut any) = (PolicySet::new(), PolicySet::new());
            for value in entry.values() {
                let first = own.is_empty();
                let before = own;
                let selects = any.admit(policy, value.as_bytes());
                assert_eq!(
                    own.admit_once(policy, value.as_bytes()),
                    first && selects,
                    "{} {value}",
                    entry.id()
                );
                assert_eq!(own, if first { any } else { before }, "{}", entry.id());
                assert!(own.is_empty() || !own.admit_once(policy, value.as_bytes()));
            }
        }
    }

    /// A set admits a limit's value where the resolution of a set that states it alone selects it,
    /// and is left as it was by every other: each limit of a session at `0`, at the least, at the
    /// build's value, past it and `unbounded`. A second statement of a limit is refused, and a
    /// limit of a runtime is told from one refused. Turned red by an `admit` that keeps a bound of
    /// `0`, a limit no machine reads or a value the domain leaves out.
    #[test]
    fn a_limit_set_admits_what_the_resolution_selects() {
        let (mut admitted, mut refused) = (0, 0);
        for entry in &SESSION_LIMITS {
            let build = entry.value_in(&SessionLimits::BUILD);
            for value in [
                LimitValue::Integer(0),
                LimitValue::Integer(1),
                build,
                LimitValue::Integer(usize::MAX - 1),
                LimitValue::Unbounded,
            ] {
                let mut alone = LimitSet::new();
                alone
                    .state(LimitStatement::new(entry.id(), value))
                    .expect("a limit of a session");
                let selects = write_limit_set(&mut SessionLimits::defaults(), &alone).is_ok();
                let mut held = LimitSet::new();
                let answer = held.admit(entry.id(), value);
                assert_eq!(answer.is_ok(), selects, "{} {value:?}", entry.id());
                let kept = if selects { alone } else { LimitSet::new() };
                assert_eq!(held, kept, "{} {value:?}", entry.id());
                if selects {
                    assert_eq!(
                        held.admit(entry.id(), value),
                        Err(LimitNotAdmitted::Refused),
                        "{} stated twice",
                        entry.id()
                    );
                    assert_eq!(held, kept, "{}", entry.id());
                }
                admitted += usize::from(selects);
                refused += usize::from(!selects);
            }
        }
        assert!(admitted > 0 && refused > 0, "CONTROL: both answers");
        let mut set = LimitSet::new();
        for limit in RUNTIME_LIMITS
            .iter()
            .map(LimitEntry::id)
            .chain(["NO_SUCH_LIMIT", ""])
        {
            assert_eq!(
                set.admit(limit, LimitValue::Integer(1)),
                Err(LimitNotAdmitted::NoLimitOfASession),
                "{limit}"
            );
        }
        assert!(set.is_empty());
    }

    /// The build's constant of a profile is what the resolution of the profile alone answers, for
    /// each profile the build holds and for sets of one statement, those the build refuses among
    /// them. Turned red by a constant that takes a policy only the build decides or a value its
    /// domain leaves out.
    #[test]
    fn a_profile_composes_where_its_resolution_does() {
        let resolves = |profile| {
            let layers = PlacedLayers {
                profile: Some(profile),
                ..PlacedLayers::default()
            };
            let (mut policy, mut limits) = (SessionPolicy::defaults(), SessionLimits::defaults());
            resolve_placed_into(layers, &mut policy, &mut limits).is_ok()
        };
        for profile in &PROFILES {
            assert_eq!(profile.composes(), resolves(profile), "{}", profile.id());
        }
        let mut refused = 0;
        for entry in &POLICIES {
            for value in entry.values() {
                let mut set = PolicySet::new();
                set.state(Statement::new(entry.id(), value))
                    .expect("the build's own");
                let selects = write_policy_set(&mut SessionPolicy::defaults(), &set).is_ok();
                assert_eq!(set.composes(), selects, "{} {value}", entry.id());
                refused += usize::from(!selects);
            }
        }
        assert!(refused > 0, "CONTROL: the build decides some policy alone");
    }

    /// The one limit a door counts key ids against is the one the whole resolution composes: of the
    /// base, of a document that states it or another limit, and of each profile under either.
    /// Turned red by a layer that is passed over, or by the profile's read before the document's.
    #[cfg(feature = "shared-key-ids")]
    #[test]
    fn the_quota_of_key_ids_is_the_one_the_resolution_composes() {
        let id = <MaxSharedKeyIds as LimitSpec>::LIMIT;
        let policies = PolicySet::new();
        let mut cases = Vec::from([LimitSet::new()]);
        for (limit, value) in [(id, 1), (id, 2), ("MAX_SUBSCRIPTIONS", 1)] {
            let mut set = LimitSet::new();
            if set.admit(limit, LimitValue::Integer(value)).is_ok() {
                cases.push(set);
            }
        }
        assert!(cases.len() > 1, "CONTROL: the build takes a limit");
        let mut seen = Vec::new();
        for limits in &cases {
            for profile in PROFILES.iter().map(Some).chain([None]) {
                if profile.is_some_and(|profile| !profile.composes()) {
                    continue;
                }
                let layers = PlacedLayers {
                    profile,
                    document: Some((&policies, limits)),
                    ..PlacedLayers::default()
                };
                let base = SessionLimits::BUILD;
                let mut composed = base;
                resolve_placed_into(layers, &mut SessionPolicy::defaults(), &mut composed)
                    .map_err(PlaceRefusal::named)
                    .expect("layers the build composes");
                let quota = layers.max_shared_key_ids(&base);
                assert_eq!(
                    quota,
                    composed.max_shared_key_ids(),
                    "{limits:?} {profile:?}"
                );
                if !seen.contains(&quota) {
                    seen.push(quota);
                }
            }
        }
        assert!(seen.len() > 1, "CONTROL: a layer moves the quota");
    }

    /// A set admits a statement where the resolution of a set that states it alone selects it, and
    /// is left as it was, byte for byte, by every other: each value of each policy of the build,
    /// and names no table has. Turned red by an `admit` that keeps a policy only the build decides
    /// or a value its domain leaves out, or one that writes before it judged.
    #[test]
    fn a_set_admits_what_the_resolution_selects_and_keeps_its_bytes_from_the_rest() {
        let (mut admitted, mut refused) = (0, 0);
        for entry in &POLICIES {
            let policy = entry.id().as_bytes();
            let mut held = PolicySet::new();
            for value in entry.values() {
                let mut alone = PolicySet::new();
                alone
                    .state(Statement::new(entry.id(), value))
                    .expect("the build has the policy and the value");
                let selects = write_policy_set(&mut SessionPolicy::defaults(), &alone).is_ok();
                let before = held;
                let admits = held.admit(policy, value.as_bytes());
                assert_eq!(admits, selects, "{} {value}", entry.id());
                assert_eq!(held, if selects { alone } else { before }, "{}", entry.id());
                admitted += usize::from(selects);
                refused += usize::from(!selects);
            }
            let before = held;
            for value in [&b""[..], b"no-such-value", b"\xff\xfe", policy] {
                assert!(!held.admit(policy, value), "{}", entry.id());
            }
            assert_eq!(held, before, "{}", entry.id());
        }
        assert!(admitted > 0, "CONTROL: a later stage decides some policy");
        assert!(refused > 0, "CONTROL: the build decides some policy alone");
        let mut none = PolicySet::new();
        for policy in [&b""[..], b"no-such-policy", b"\xff\xfe", b"key-se"] {
            assert!(!none.admit(policy, b"open"));
        }
        assert_eq!(none, PolicySet::new());
    }

    /// A set keeps the last value stated of a policy, where a slice refuses the second statement;
    /// a policy or a value the build does not have is refused as the resolution of a slice refuses
    /// it, and leaves the set as it was.
    #[test]
    fn a_set_keeps_the_last_value_of_a_policy_and_refuses_what_the_build_lacks() {
        let mut set = PolicySet::new();
        set.state(Statement::new("key-set", "closed"))
            .expect("a value of the policy");
        set.state(Statement::new("key-set", "open"))
            .expect("a value of the policy");
        assert_eq!(set.len(), 1);
        assert_eq!(set.value_of("key-set"), Some("open"));
        assert_eq!(set.value_of("event-ring-full"), None);
        assert_eq!(
            set.state(Statement::new("no-such-policy", "on")),
            Err(Reason::UnknownPolicy {
                policy: "no-such-policy",
                value: "on"
            })
        );
        assert!(matches!(
            set.state(Statement::new("key-set", "ajar")),
            Err(Reason::UnknownValue {
                policy: "key-set",
                value: "ajar",
                ..
            })
        ));
        let resolved = resolve(
            SessionPolicy::defaults(),
            &[Layer {
                origin: Origin::Api,
                statements: Stated::Set(&set),
            }],
        )
        .expect("the last value allowed");
        assert_eq!(resolved.policy.key_set(), KeySet::Open);
        assert!(PolicySet::new().is_empty() && !set.is_empty());
    }

    /// Every value of every policy has a place a set's byte holds.
    #[test]
    fn every_value_of_every_policy_has_a_place_a_set_holds() {
        for entry in POLICIES.iter() {
            assert!(
                entry.values().len() < usize::from(u8::MAX),
                "{}",
                entry.id()
            );
        }
    }

    /// A set of limits resolves as the statements it holds, and refuses a second statement of a
    /// limit and an id that is no limit of a session as it reads them.
    #[test]
    fn a_limit_set_resolves_as_its_statements_and_refuses_a_second_one() {
        let value = SessionLimits::defaults().max_subscriptions().as_value();
        let stated = [LimitStatement::new("MAX_SUBSCRIPTIONS", value)];
        let mut set = LimitSet::new();
        set.state(stated[0]).expect("a limit of a session");
        assert_eq!(set.value_of("MAX_SUBSCRIPTIONS"), Some(value));
        assert_eq!(set.value_of("MAX_QUERYABLES"), None);
        assert_eq!(
            set.state(stated[0]),
            Err(Reason::LimitStatedTwice {
                limit: "MAX_SUBSCRIPTIONS"
            })
        );
        assert_eq!(
            set.state(LimitStatement::new("NO_SUCH_LIMIT", value)),
            Err(Reason::UnknownLimit {
                limit: "NO_SUCH_LIMIT"
            })
        );
        let resolved = |limits| {
            resolve_under(
                SessionPolicy::defaults(),
                Overrides {
                    limits,
                    ..Overrides::default()
                },
            )
            .expect("the build's value")
        };
        let from_set = resolved(StatedLimits::Set(&set));
        assert_eq!(resolved(StatedLimits::Read(&stated)), from_set);
        assert_eq!(
            from_set.limits.provenance.origin("MAX_SUBSCRIPTIONS"),
            Some(Origin::Api)
        );
        assert!(LimitSet::new().is_empty() && !set.is_empty());
    }

    /// Each limit of the two tables is found by its id and no other: the ids of one length are
    /// told apart by their bytes, and an id a byte longer, a byte shorter or empty names none.
    /// Turned red by a search that takes a limit by its length or by the start of its id.
    #[test]
    fn a_limit_is_found_by_its_whole_id_alone() {
        fn finds<S: LimitIds>(table: &[LimitEntry<S>], found: fn(&str) -> Option<usize>) {
            assert_eq!(found(""), None);
            for (at, entry) in table.iter().enumerate() {
                let id = entry.id();
                assert_eq!(found(id), Some(at), "{id}");
                // Before every id of its length, past every one, and past its own alone.
                for first in ["\0", "\u{7f}"] {
                    let other = alloc::format!("{first}{}", &id[1..]);
                    assert_eq!(found(&other), None, "{id}");
                }
                let next = alloc::format!("{}\u{7f}", &id[..id.len() - 1]);
                assert_eq!(found(&next), None, "{id}");
                assert_eq!(found(&alloc::format!("{id}_")), None, "{id}");
                // As long as the id by the byte a row counts in, and 256 longer.
                let long = alloc::format!("{id}{}", "_".repeat(256));
                assert_eq!(found(&long), None, "{id}");
                assert!(!entry.is_named(&id[1..]) && !entry.is_named(&id[..id.len() - 1]));
                assert!(!entry.is_named(""), "{id}");
            }
        }
        finds(&SESSION_LIMITS, session_limit);
        finds(&RUNTIME_LIMITS, |asked| {
            LimitEntry::place_in(&RUNTIME_LIMITS, asked)
        });
    }

    /// A set keeps each limit's value apart, `unbounded` and a whole number alike, the last limit
    /// of the table as the first, and states nothing of a limit it was not handed. Turned red by a
    /// bit of one limit read as another's, or an `unbounded` read as a number.
    #[test]
    fn a_limit_set_keeps_each_limits_value_apart() {
        let first = SESSION_LIMITS.first().expect("a limit of a session");
        let last = SESSION_LIMITS.last().expect("a limit of a session");
        let mut set = LimitSet::new();
        set.state(LimitStatement::new(first.id(), LimitValue::Unbounded))
            .expect("a limit of a session");
        if last.id() != first.id() {
            set.state(LimitStatement::new(last.id(), LimitValue::Integer(7)))
                .expect("a limit of a session");
            assert_eq!(set.value_of(last.id()), Some(LimitValue::Integer(7)));
        }
        assert_eq!(set.value_of(first.id()), Some(LimitValue::Unbounded));
        for entry in SESSION_LIMITS.iter() {
            if entry.id() != first.id() && entry.id() != last.id() {
                assert_eq!(set.value_of(entry.id()), None, "{}", entry.id());
            }
        }
        assert_ne!(set, LimitSet::new());
    }

    /// The one refusal of `refusals`.
    fn only<'a>(refusals: &Refusals<'a>) -> Refusal<'a> {
        assert_eq!(refusals.found(), 1, "{refusals}");
        *refusals.iter().next().expect("one refusal")
    }

    /// A value of `P` other than its build default that the build's domain allows, if any.
    fn another<P: PolicyValue>() -> Option<P> {
        P::ALL
            .iter()
            .copied()
            .find(|value| *value != P::DEFAULT && P::DOMAIN.contains(*value))
    }

    fn id_of<P: PolicyValue>(value: P) -> &'static str {
        P::IDS[value.index()]
    }

    #[test]
    fn no_layer_is_the_base_with_every_value_from_the_build_defaults() {
        let base = SessionPolicy::defaults();
        let resolved = resolve(base, &[]).expect("nothing to refuse");
        assert_eq!(resolved, Resolved::unchanged(base));
        assert!(resolved
            .provenance
            .iter()
            .all(|(_, origin)| origin == Origin::BuildDefault));
        assert_eq!(resolved.provenance.iter().count(), POLICY_COUNT);
    }

    #[test]
    fn a_policy_the_build_does_not_have_is_refused_by_its_id() {
        let stated = [Statement::new("no-such-policy", "on")];
        let refusals = resolve(SessionPolicy::defaults(), &[document(&stated)]).unwrap_err();
        let refusal = only(&refusals);
        assert_eq!(refusal.layer, Origin::Document);
        assert_eq!(
            refusal.reason,
            Reason::UnknownPolicy {
                policy: "no-such-policy",
                value: "on"
            }
        );
        assert_eq!(
            format!("{refusal}"),
            "the document states `no-such-policy` = `on`, and the build has no policy \
             `no-such-policy`"
        );
    }

    #[test]
    fn a_value_the_policy_does_not_have_is_refused_with_its_values() {
        let stated = [Statement::new("subscriber-overload", "sometimes")];
        let refusals = resolve(SessionPolicy::defaults(), &[document(&stated)]).unwrap_err();
        let refusal = only(&refusals);
        assert_eq!(
            refusal.reason,
            Reason::UnknownValue {
                policy: "subscriber-overload",
                value: "sometimes",
                values: PolicyEntry::of::<SubscriberOverload>().values(),
            }
        );
        assert_eq!(
            format!("{refusal}"),
            "the document states `subscriber-overload` = `sometimes`, and `subscriber-overload` \
             has no value `sometimes` (its values: `block`, `reject`, `keep-latest`)"
        );
    }

    /// The domain is the field's: the statement goes through its `select_*`, whose
    /// `OutsideDomain` is carried with the policy's id.
    #[test]
    fn a_value_outside_a_one_value_domain_is_refused_naming_the_domain() {
        let rows = table_with(PolicyEntry::of::<Pinned>());
        let table = PolicyTable::of(&rows);
        let mut refusals = Refusals::new();
        let stated = [Statement::new("test-pinned", "off")];
        compose(
            &table,
            SessionPolicy::defaults(),
            &[document(&stated)],
            &mut refusals,
        );
        let refusal = only(&refusals);
        let Reason::OutsideDomain {
            policy,
            value,
            domain,
        } = refusal.reason
        else {
            panic!("not outside the domain: {refusal:?}");
        };
        assert_eq!((policy, value), ("test-pinned", "off"));
        assert_eq!(domain.iter().collect::<Vec<_>>(), ["on"]);
        assert_eq!(
            format!("{refusal}"),
            "the document states `test-pinned` = `off`, and the build leaves `off` out of the \
             domain of `test-pinned` (it allows `on`)"
        );
        // The one value the domain holds is taken.
        let mut refusals = Refusals::new();
        let stated = [Statement::new("test-pinned", "on")];
        compose(
            &table,
            SessionPolicy::defaults(),
            &[document(&stated)],
            &mut refusals,
        );
        assert!(refusals.is_empty(), "{refusals}");
    }

    /// A document that states `sn-resolution` = `bits-64` is refused where the build leaves
    /// that width out of its domain, as the package form does and as zenoh refuses a
    /// resolution above 32 bits in its configuration
    /// (`commons/zenoh-config/src/lib.rs` @ `fn sequence_number_resolution_validator(b: &Bits) -> bool {`),
    /// and taken where the domain holds it.
    #[test]
    fn a_64_bit_width_is_refused_where_the_domain_leaves_it_out() {
        let stated = [Statement::new("sn-resolution", "bits-64")];
        let outcome = resolve(SessionPolicy::defaults(), &[document(&stated)]);
        match (crate::sn::SN_RESOLUTION_HAS_64, outcome) {
            (true, Ok(resolved)) => {
                assert_eq!(
                    resolved.policy.sn_resolution(),
                    crate::policy::SnResolution::Bits64
                );
            }
            (false, Ok(_)) => panic!("bits-64 was taken outside the domain"),
            (true, Err(refusals)) => panic!("bits-64 was refused inside the domain: {refusals}"),
            (false, Err(refusals)) => {
                let refusal = only(&refusals);
                assert!(
                    matches!(
                        refusal.reason,
                        Reason::OutsideDomain {
                            policy: "sn-resolution",
                            value: "bits-64",
                            ..
                        }
                    ),
                    "{refusal:?}"
                );
            }
        }
    }

    #[test]
    fn a_policy_only_the_build_decides_is_refused() {
        let rows = table_with(PolicyEntry::of::<BuildOnly>());
        let table = PolicyTable::of(&rows);
        let mut refusals = Refusals::new();
        let stated = [Statement::new("test-build-only", "on")];
        compose(
            &table,
            SessionPolicy::defaults(),
            &[document(&stated)],
            &mut refusals,
        );
        let refusal = only(&refusals);
        assert_eq!(
            refusal.reason,
            Reason::BuildBound {
                policy: "test-build-only",
                value: "on"
            }
        );
        assert_eq!(
            format!("{refusal}"),
            "the document states `test-build-only` = `on`, and only the build decides \
             `test-build-only`"
        );
    }

    /// The later statement is refused, not taken; the same policy in two layers is an override.
    #[test]
    fn a_policy_stated_twice_in_one_layer_is_refused() {
        let stated = [
            Statement::new("key-set", "open"),
            Statement::new("event-ring-full", "overwrite-oldest"),
            Statement::new("key-set", "closed"),
        ];
        let refusals = resolve(SessionPolicy::defaults(), &[document(&stated)]).unwrap_err();
        let refusal = only(&refusals);
        assert_eq!(
            refusal.reason,
            Reason::StatedTwice {
                policy: "key-set",
                value: "closed"
            }
        );
        assert_eq!(
            format!("{refusal}"),
            "the document states `key-set` again, as `closed`; a layer states a policy once"
        );
        let open = [Statement::new("key-set", "open")];
        let api = Layer {
            origin: Origin::Api,
            statements: Stated::Read(&open),
        };
        let resolved =
            resolve(SessionPolicy::defaults(), &[document(&open), api]).expect("two layers");
        assert_eq!(resolved.provenance.origin("key-set"), Some(Origin::Api));
        assert_eq!(resolved.policy.key_set(), KeySet::Open);
    }

    /// The document overrides the profile, the profile the build defaults, and each value
    /// records the layer that stated it last.
    #[test]
    fn a_later_layer_overrides_an_earlier_one_and_each_value_records_it() {
        let (Some(overload), Some(ring)) =
            (another::<SubscriberOverload>(), another::<EventRingFull>())
        else {
            // The build allows one value of each: there is nothing to override with.
            return;
        };
        let profile = [
            Statement::new("subscriber-overload", id_of(overload)),
            Statement::new("event-ring-full", id_of(ring)),
        ];
        let doc = [Statement::new(
            "subscriber-overload",
            id_of(SubscriberOverload::DEFAULT),
        )];
        let layers = [
            Layer {
                origin: Origin::Profile("test"),
                statements: Stated::Read(&profile),
            },
            document(&doc),
        ];
        let resolved = resolve(SessionPolicy::defaults(), &layers).expect("every value allowed");
        assert_eq!(
            resolved.policy.subscriber_overload(),
            SubscriberOverload::DEFAULT
        );
        assert_eq!(resolved.policy.event_ring_full(), ring);
        assert_eq!(resolved.policy.key_set(), KeySet::DEFAULT);
        let origin = |policy| resolved.provenance.origin(policy);
        assert_eq!(origin("subscriber-overload"), Some(Origin::Document));
        assert_eq!(origin("event-ring-full"), Some(Origin::Profile("test")));
        assert_eq!(origin("key-set"), Some(Origin::BuildDefault));
        assert_eq!(origin("no-such-policy"), None);
    }

    /// One refused statement refuses the document: the statement beside it, which alone would
    /// change the snapshot, reaches no snapshot.
    #[test]
    fn one_refused_statement_refuses_the_whole_document() {
        let Some(ring) = another::<EventRingFull>() else {
            return;
        };
        let good = [Statement::new("event-ring-full", id_of(ring))];
        let alone = resolve(SessionPolicy::defaults(), &[document(&good)]).expect("allowed");
        assert_eq!(alone.policy.event_ring_full(), ring);
        let with_bad = [
            Statement::new("event-ring-full", id_of(ring)),
            Statement::new("key-set", "ajar"),
        ];
        let refusals = resolve(SessionPolicy::defaults(), &[document(&with_bad)]).unwrap_err();
        assert_eq!(refusals.found(), 1);
        assert!(matches!(
            only(&refusals).reason,
            Reason::UnknownValue {
                policy: "key-set",
                ..
            }
        ));
    }

    #[test]
    fn every_refusal_is_reported_and_those_past_the_bound_are_counted() {
        let stated = [
            Statement::new("unknown-0", "on"),
            Statement::new("unknown-1", "on"),
            Statement::new("unknown-2", "on"),
            Statement::new("unknown-3", "on"),
            Statement::new("unknown-4", "on"),
            Statement::new("unknown-5", "on"),
            Statement::new("unknown-6", "on"),
            Statement::new("unknown-7", "on"),
            Statement::new("unknown-8", "on"),
            Statement::new("key-set", "ajar"),
        ];
        let refusals = resolve(SessionPolicy::defaults(), &[document(&stated)]).unwrap_err();
        assert_eq!(refusals.found(), 10);
        assert_eq!(refusals.iter().count(), MAX_REPORTED);
        assert_eq!(refusals.unreported(), 2);
        let held: Vec<_> = refusals.iter().map(|refusal| refusal.reason).collect();
        assert_eq!(
            held[0],
            Reason::UnknownPolicy {
                policy: "unknown-0",
                value: "on"
            }
        );
        assert_eq!(
            held[MAX_REPORTED - 1],
            Reason::UnknownPolicy {
                policy: "unknown-7",
                value: "on"
            }
        );
        let text = format!("{refusals}");
        assert!(
            text.contains("no policy `unknown-0`; the document"),
            "{text}"
        );
        assert!(text.ends_with("; and 2 more"), "{text}");
    }

    /// Each entry of the table names its policy and reaches its field: the value a snapshot holds
    /// is read back by its id, and a value the policy does not have is refused before the field.
    #[test]
    fn each_entry_names_its_policy_and_reaches_its_field() {
        let defaults = SessionPolicy::defaults();
        for (index, entry) in POLICIES.iter().enumerate() {
            assert!(
                POLICIES[..index]
                    .iter()
                    .all(|other| other.id() != entry.id()),
                "{} is in the table twice",
                entry.id()
            );
            let held = entry.value_in(&defaults);
            assert!(entry.values().contains(held), "{}", entry.id());
            assert!(entry.domain().contains(held), "{}", entry.id());
            let mut policy = defaults;
            assert_eq!(entry.select(&mut policy, held), Ok(()), "{}", entry.id());
            assert_eq!(policy, defaults, "{}", entry.id());
            assert_eq!(
                entry.select(&mut policy, "no-such-value"),
                Err(SelectError::NoSuchValue)
            );
        }
        let entry = POLICIES
            .iter()
            .find(|entry| entry.id() == "subscriber-overload")
            .expect("declared");
        if let Some(other) = another::<SubscriberOverload>() {
            let mut policy = defaults;
            assert_eq!(entry.select(&mut policy, id_of(other)), Ok(()));
            assert_eq!(policy.subscriber_overload(), other);
            assert_eq!(entry.value_in(&policy), id_of(other));
        }
    }

    /// The rows of `POLICIES` a document or a profile may state, in their order: every one but
    /// those the build alone decides (`Binding::Build`), which `select_at` refuses by name.
    fn stated_by_documents() -> impl Iterator<Item = &'static PolicyEntry> {
        POLICIES
            .iter()
            .filter(|entry| entry.binding() != Binding::Build)
    }

    /// The `standard` profile states every policy a document may state once, each at a value the
    /// policy has, and none the build alone decides. Turned red by a profile that leaves a
    /// document's policy out, or states one only the build decides.
    #[test]
    fn the_standard_profile_states_every_policy_once() {
        let standard = Profile::find("standard").expect("declared");
        assert_eq!(standard.statements.len(), stated_by_documents().count());
        for (statement, entry) in standard.statements.iter().zip(stated_by_documents()) {
            assert_eq!(statement.policy, entry.id());
            assert!(entry.values().contains(statement.value), "{statement:?}");
        }
        assert_eq!(
            standard.layer().origin,
            Origin::Profile("standard"),
            "a profile's values take its origin"
        );
        assert_eq!(Profile::find("no-such-profile"), None);
    }

    /// A declared set holds a statement whose policy and value the build has, the first of a
    /// policy stated twice, and none whose policy or value the build does not have; its
    /// statements come back in the order of `POLICIES`, whatever the order they were stated in.
    #[test]
    fn a_declared_set_holds_only_what_the_build_has_once_in_table_order() {
        let (Some(first), Some(last)) = (POLICIES.first(), POLICIES.last()) else {
            return;
        };
        let names = first.values();
        let (value, other) = (names.get(0).unwrap(), names.get(names.len() - 1).unwrap());
        let one = PolicySet::declared(&[Statement::new(first.id(), value)]);
        assert_eq!(one.len(), 1);
        let mut read = one.iter();
        assert_eq!(read.next(), Some(Statement::new(first.id(), value)));
        assert_eq!(read.next(), None);
        let twice = PolicySet::declared(&[
            Statement::new(first.id(), value),
            Statement::new(first.id(), other),
        ]);
        assert_eq!(
            twice.into_iter().collect::<Vec<_>>(),
            [Statement::new(first.id(), value)]
        );
        assert!(PolicySet::declared(&[Statement::new("no-such-policy", value)]).is_empty());
        assert!(PolicySet::declared(&[Statement::new(first.id(), "no-such-value")]).is_empty());
        if POLICY_COUNT > 1 {
            let last_value = last.values().get(0).unwrap();
            let both = PolicySet::declared(&[
                Statement::new(last.id(), last_value),
                Statement::new(first.id(), value),
            ]);
            assert_eq!(
                both.iter().collect::<Vec<_>>(),
                [
                    Statement::new(first.id(), value),
                    Statement::new(last.id(), last_value)
                ]
            );
        }
    }

    #[test]
    fn an_empty_value_set_reads_as_no_value() {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Nothing {
            Off,
            On,
        }

        impl PolicyValue for Nothing {
            const POLICY: &'static str = "test-nothing";
            const NAMES: &'static str = "test-nothing\0off\0on";
            const ALL: &'static [Self] = &[Self::Off, Self::On];
            const IDS: &'static [&'static str] = &["off", "on"];
            const DOMAIN: Domain<Self> = Domain::from_allowed(&[false, false]);
            const DEFAULT: Self = Self::Off;
            const SCOPE: Scope = Scope::Session;
            const BINDING: Binding = Binding::Open;
            const MUTABILITY: Mutability = Mutability::Fixed;
            const WIRE: Wire = Wire::None;
            const BOUNDARY: Option<&'static str> = None;

            fn index(self) -> usize {
                self as usize
            }
        }

        impl PolicyField for Nothing {
            const FIELD: FieldAt = FieldAt::fixture::<Self>();

            fn select_in(
                _policy: &mut SessionPolicy,
                value: Self,
            ) -> Result<(), OutsideDomain<Self>> {
                Bound::<Self, 1>::select(value).map(|_| ())
            }

            fn held_in(_policy: &SessionPolicy) -> Self {
                Self::DEFAULT
            }
        }

        let entry = PolicyEntry::of::<Nothing>();
        assert_eq!(format!("{}", entry.domain()), "no value");
        assert_eq!(format!("{}", PolicyEntry::of::<Pinned>().domain()), "`on`");
        assert_eq!(
            format!("{}", PolicyEntry::of::<BuildOnly>().domain()),
            "`off`, `on`"
        );
    }

    /// The build's value of `MAX_SUBSCRIPTIONS`, a bound the machines of a session read from
    /// the snapshot.
    fn subscriptions() -> Quota {
        SessionLimits::defaults().max_subscriptions()
    }

    /// A count of `MAX_SUBSCRIPTIONS` other than the build's, inside its domain wherever the
    /// build allows more than its own value.
    fn other_subscriptions() -> usize {
        if subscriptions() == Quota::at_most(3) {
            4
        } else {
            3
        }
    }

    /// The first limit of `table` whose machines still read the build's value, where the build
    /// has one. Which limits are read is the build's (each one's `read_by`), and a build whose
    /// machines read every limit of the scope has none: the tests that state such a limit state it
    /// where one remains, and hold the selection of every limit where none does.
    fn unread<S: LimitIds>(table: &'static [LimitEntry<S>]) -> Option<&'static str> {
        table
            .iter()
            .find(|entry| !entry.read_from_snapshot())
            .map(LimitEntry::id)
    }

    /// A limit of either scope whose machines still read the build's value, a session's first.
    fn any_unread() -> Option<&'static str> {
        unread(&SESSION_LIMITS).or_else(|| unread(&RUNTIME_LIMITS))
    }

    /// The open's limits, and nothing else.
    fn limits_alone<'s, 'a>(limits: &'s [LimitStatement<'a>]) -> Overrides<'s, 'a> {
        Overrides {
            limits: StatedLimits::Read(limits),
            ..Overrides::default()
        }
    }

    #[test]
    fn no_limit_stated_is_every_limit_at_the_build_defaults() {
        let resolved = resolve_under(SessionPolicy::defaults(), Overrides::default())
            .expect("nothing to refuse");
        assert_eq!(resolved, Resolved::unchanged(SessionPolicy::defaults()));
        assert_eq!(resolved.limits.session, SessionLimits::defaults());
        assert_eq!(resolved.limits.runtime, RuntimeLimits::defaults());
        assert!(resolved
            .limits
            .provenance
            .iter()
            .all(|(_, origin)| origin == Origin::BuildDefault));
        assert_eq!(
            resolved.limits.provenance.iter().count(),
            SESSION_LIMIT_COUNT + RUNTIME_LIMIT_COUNT
        );
        assert_eq!(resolved.limits.provenance.origin("MAX_TASKS"), None);
        assert_eq!(resolved.limits.provenance.origin("NO_SUCH_LIMIT"), None);
    }

    /// A limit the open states is selected into the session's snapshot and recorded as the
    /// API's; a limit it does not state keeps the build default.
    #[test]
    fn a_limit_the_open_states_is_selected_and_records_the_api() {
        let other = other_subscriptions();
        let stated = [LimitStatement::new(
            "MAX_SUBSCRIPTIONS",
            LimitValue::Integer(other),
        )];
        let resolved = resolve_under(SessionPolicy::defaults(), limits_alone(&stated));
        if MaxSubscriptions::DOMAIN.is_singleton() {
            // A build that keeps its own value alone refuses another, naming its own.
            assert_eq!(
                only(&resolved.unwrap_err()).reason,
                Reason::LimitOutsideDomain {
                    limit: "MAX_SUBSCRIPTIONS",
                    value: LimitValue::Integer(other),
                    why: Outside::Pinned {
                        only: subscriptions().as_value()
                    },
                }
            );
            return;
        }
        let resolved = resolved.expect("inside the domain");
        assert_eq!(
            resolved.limits.session.max_subscriptions(),
            Quota::at_most(other)
        );
        let origin = |limit| resolved.limits.provenance.origin(limit);
        assert_eq!(origin("MAX_SUBSCRIPTIONS"), Some(Origin::Api));
        assert_eq!(origin("MAX_QUERYABLES"), Some(Origin::BuildDefault));
        assert_eq!(resolved.limits.runtime, RuntimeLimits::defaults());
        assert_eq!(resolved.policy, SessionPolicy::defaults());
    }

    /// The open's statement of a limit whose machines still read the build's value is refused by
    /// name, whatever the value and before the scope is asked, and the open selects nothing; a
    /// limit they read from the snapshot is selected and recorded as the open's. Every limit of a
    /// session is stated at the build's value and judged by its own entry, so a build whose
    /// machines read them all still holds the selection. Turned red by a statement selected that
    /// no machine reads, or refused as unread where the machines read it.
    #[test]
    fn a_limit_no_machine_reads_is_refused_to_the_open_and_a_read_one_is_selected() {
        let session = unread(&SESSION_LIMITS);
        let runtime = unread(&RUNTIME_LIMITS);
        let stated: Vec<_> = session
            .map(|limit| LimitStatement::new(limit, LimitValue::Unbounded))
            .into_iter()
            .chain(runtime.map(|limit| LimitStatement::new(limit, LimitValue::Integer(1))))
            .collect();
        if let Some(first) = session.or(runtime) {
            let refusals =
                resolve_under(SessionPolicy::defaults(), limits_alone(&stated)).unwrap_err();
            let found: Vec<_> = refusals
                .iter()
                .map(|refusal| (refusal.layer, refusal.reason))
                .collect();
            let expected: Vec<_> = session
                .into_iter()
                .chain(runtime)
                .map(|limit| (Origin::Api, Reason::LimitNotRead { limit }))
                .collect();
            assert_eq!(found, expected);
            assert_eq!(
                format!("{}", refusals.iter().next().expect("a refusal")),
                format!(
                    "the open's overrides states the limit `{first}`, and the machines of this \
                     build do not read `{first}` from a statement yet; they run with the \
                     build's value"
                )
            );
        }
        let defaults = SessionLimits::defaults();
        for entry in SESSION_LIMITS.iter() {
            let limit = entry.id();
            let build = entry.value_in(&defaults);
            // A bound stated as `0` is refused whatever the build's value.
            if entry.kind() == LimitKind::Bound && build == LimitValue::Integer(0) {
                continue;
            }
            let stated = [LimitStatement::new(limit, build)];
            match resolve_under(SessionPolicy::defaults(), limits_alone(&stated)) {
                Ok(resolved) => {
                    assert!(entry.read_from_snapshot(), "{limit} is selected unread");
                    let origin = resolved.limits.provenance.origin(limit);
                    assert_eq!(origin, Some(Origin::Api), "{limit}");
                    assert_eq!(resolved.limits.session, defaults, "{limit}");
                }
                Err(refusals) => {
                    let refusal = only(&refusals);
                    assert!(!entry.read_from_snapshot(), "{limit}: {refusal}");
                    assert_eq!(refusal.reason, Reason::LimitNotRead { limit }, "{limit}");
                }
            }
        }
        assert!(SESSION_LIMITS
            .iter()
            .any(|entry| entry.id() == "MAX_SUBSCRIPTIONS" && entry.read_from_snapshot()));
        let read = [LimitStatement::new(
            "MAX_SUBSCRIPTIONS",
            subscriptions().as_value(),
        )];
        let resolved = resolve_under(SessionPolicy::defaults(), limits_alone(&read))
            .expect("the build's own value of a limit the machines read");
        let origin = |limit| resolved.limits.provenance.origin(limit);
        assert_eq!(origin("MAX_SUBSCRIPTIONS"), Some(Origin::Api));
        if let Some(session) = session {
            assert_eq!(origin(session), Some(Origin::BuildDefault));
        }
        assert_eq!(resolved.limits.session, SessionLimits::defaults());
    }

    /// A build that counts no run of expiries has no `TX_EXPIRY_CLOSE_AFTER`, and refuses a
    /// statement of it by name, whatever its value: its sessions keep themselves through every
    /// expiry, as zenoh-pico's do. Turned red by the limit in this build's table: the
    /// declaration's `capability` of the limit dropped, or naming another than `tx-expiry-run`.
    #[cfg(not(feature = "tx-expiry-run"))]
    #[test]
    fn a_build_without_the_expiry_run_refuses_its_count() {
        let limit = "TX_EXPIRY_CLOSE_AFTER";
        for value in [
            LimitValue::Integer(1),
            LimitValue::Integer(3),
            LimitValue::Unbounded,
        ] {
            let stated = [LimitStatement::new(limit, value)];
            let refusals =
                resolve_under(SessionPolicy::defaults(), limits_alone(&stated)).unwrap_err();
            assert_eq!(
                only(&refusals).reason,
                Reason::UnknownLimit { limit },
                "{value:?}"
            );
        }
    }

    /// A build that counts the run of expiries reads `TX_EXPIRY_CLOSE_AFTER` from the snapshot:
    /// the build's own count, stated, is selected and recorded as the open's. Turned red by the
    /// limit's `READ_FROM_SNAPSHOT` reading `false` in this build: the declaration's
    /// `capability` of the limit naming a feature the session core's build lacks.
    #[cfg(feature = "tx-expiry-run")]
    #[test]
    fn a_build_with_the_expiry_run_selects_its_count() {
        let limit = <crate::limits::TxExpiryCloseAfter as LimitSpec>::LIMIT;
        let own = SessionLimits::defaults().tx_expiry_close_after();
        let stated = [LimitStatement::new(limit, own.as_value())];
        let resolved = resolve_under(SessionPolicy::defaults(), limits_alone(&stated))
            .expect("the build's own count of a limit its machines read");
        assert_eq!(resolved.limits.provenance.origin(limit), Some(Origin::Api));
        assert_eq!(resolved.limits.session.tx_expiry_close_after(), own);
    }

    /// Each refusal of a limit statement names the limit, and the domain's reason where the
    /// value is outside it. A refusal leaves nothing selected: the resolution answers no
    /// snapshot.
    #[test]
    fn each_limit_refusal_names_the_limit_and_why() {
        let session = unread(&SESSION_LIMITS);
        let runtime = unread(&RUNTIME_LIMITS);
        let build = subscriptions().as_value();
        let stated: Vec<_> = [
            LimitStatement::new("NO_SUCH_LIMIT", LimitValue::Integer(4)),
            LimitStatement::new("MAX_TASKS", LimitValue::Integer(4)),
        ]
        .into_iter()
        .chain(session.map(|limit| LimitStatement::new(limit, LimitValue::Integer(4))))
        .chain([
            LimitStatement::new("QUERIER_MAX_PENDING_QUERIES", LimitValue::Integer(0)),
            LimitStatement::new("MAX_SUBSCRIPTIONS", build),
            LimitStatement::new("MAX_SUBSCRIPTIONS", build),
        ])
        .chain(runtime.map(|limit| LimitStatement::new(limit, LimitValue::Integer(500))))
        .collect();
        let refusals = resolve_under(SessionPolicy::defaults(), limits_alone(&stated)).unwrap_err();
        assert!(refusals.iter().all(|refusal| refusal.layer == Origin::Api));
        let reasons: Vec<_> = refusals.iter().map(|refusal| refusal.reason).collect();
        let expected: Vec<_> = [
            Reason::UnknownLimit {
                limit: "NO_SUCH_LIMIT",
            },
            Reason::LimitBuildOnly { limit: "MAX_TASKS" },
        ]
        .into_iter()
        .chain(session.map(|limit| Reason::LimitNotRead { limit }))
        .chain([
            Reason::LimitOutsideDomain {
                limit: "QUERIER_MAX_PENDING_QUERIES",
                value: LimitValue::Integer(0),
                why: Outside::Below { least: 1 },
            },
            Reason::LimitStatedTwice {
                limit: "MAX_SUBSCRIPTIONS",
            },
        ])
        .chain(runtime.map(|limit| Reason::LimitNotRead { limit }))
        .collect();
        assert_eq!(reasons, expected);
        let text: Vec<_> = refusals
            .iter()
            .map(|refusal| format!("{refusal}"))
            .collect();
        let not_read = |limit: &str| {
            format!(
                "the open's overrides states the limit `{limit}`, and the machines of this build \
                 do not read `{limit}` from a statement yet; they run with the build's value"
            )
        };
        let said: Vec<_> = [
            String::from(
                "the open's overrides states the limit `NO_SUCH_LIMIT`, and the build has no \
                 limit `NO_SUCH_LIMIT`",
            ),
            String::from(
                "the open's overrides states the limit `MAX_TASKS`, and only the build decides \
                 `MAX_TASKS`: it sizes storage by it",
            ),
        ]
        .into_iter()
        .chain(session.map(not_read))
        .chain([
            String::from(
                "the open's overrides states the limit `QUERIER_MAX_PENDING_QUERIES` = `0`, \
                 and the limit `QUERIER_MAX_PENDING_QUERIES` is at least 1; `0` is less",
            ),
            String::from(
                "the open's overrides states the limit `MAX_SUBSCRIPTIONS` again; a layer states \
                 a limit once",
            ),
        ])
        .chain(runtime.map(not_read))
        .collect();
        assert_eq!(text, said);
    }

    /// A value the build's domain leaves out is refused with the domain's reason: outside the
    /// declared range, or, where the build keeps its own value alone, another value; and a
    /// parameter is never `unbounded`, whatever the domain keeps. The document's reader selects through the parameter's
    /// entry, and each refusal leaves the snapshot as it was.
    #[test]
    fn a_limit_value_outside_the_domain_is_refused_with_the_domains_reason() {
        let entry = SESSION_LIMITS
            .iter()
            .find(|entry| entry.id() == "PICO_TX_QUEUE_SIZE")
            .expect("declared");
        assert!(
            entry.read_from_snapshot(),
            "the case is a parameter read from the snapshot"
        );
        assert_eq!(entry.kind(), LimitKind::Parameter);
        let build = entry.value_in(&SessionLimits::defaults());
        let pinned = entry.domain().is_singleton();
        let mut snapshot = SessionLimits::defaults();
        let past = if pinned {
            Outside::Pinned { only: build }
        } else {
            Outside::OutsideRange { least: 1, most: 16 }
        };
        for (value, why) in [
            (LimitValue::Integer(17), past),
            (LimitValue::Unbounded, Outside::UnboundedParameter),
        ] {
            assert_eq!(
                select_limit(entry, &mut snapshot, value),
                Err(Reason::LimitOutsideDomain {
                    limit: "PICO_TX_QUEUE_SIZE",
                    value,
                    why,
                })
            );
        }
        assert_eq!(snapshot, SessionLimits::defaults());
        let refusal = Refusal {
            layer: Origin::Api,
            reason: Reason::LimitOutsideDomain {
                limit: "PICO_TX_QUEUE_SIZE",
                value: LimitValue::Unbounded,
                why: Outside::UnboundedParameter,
            },
        };
        assert_eq!(
            format!("{refusal}"),
            "the open's overrides states the limit `PICO_TX_QUEUE_SIZE` = `unbounded`, and the \
             limit `PICO_TX_QUEUE_SIZE` is a parameter, which is never `unbounded`"
        );
    }

    /// A node holds a runtime's limits: it selects into the runtime's snapshot each one whose
    /// machines read the snapshot, and refuses by name each one whose machines do not.
    #[test]
    fn a_node_selects_a_runtime_limit_into_the_runtimes_snapshot() {
        let base = Base::node(SessionPolicy::defaults());
        let runtime = RuntimeLimits::defaults();
        for entry in RUNTIME_LIMITS.iter() {
            let limit = entry.id();
            let build = entry.value_in(&runtime);
            let stated = [LimitStatement::new(limit, build)];
            let resolved = resolve_under(base, limits_alone(&stated));
            if !entry.read_from_snapshot() {
                assert_eq!(
                    only(&resolved.unwrap_err()).reason,
                    Reason::LimitNotRead { limit },
                    "{limit}"
                );
                continue;
            }
            // A bound stated as `0` is refused whatever the build's value.
            if entry.kind() == LimitKind::Bound && build == LimitValue::Integer(0) {
                continue;
            }
            let resolved = resolved.unwrap_or_else(|refused| panic!("{limit}: {refused}"));
            assert_eq!(resolved.limits.runtime, runtime, "{limit}");
            assert_eq!(
                resolved.limits.session,
                SessionLimits::defaults(),
                "{limit}"
            );
            assert_eq!(
                resolved.limits.provenance.origin(limit),
                Some(Origin::Api),
                "{limit}"
            );
        }
    }

    /// Every capacity alone is in neither snapshot, and a layer that states one is refused by
    /// name, whatever creator resolves it.
    #[test]
    fn a_capacity_alone_is_in_neither_snapshot_and_is_refused_by_name() {
        assert!(CAPACITY_LIMITS.contains("MAX_TASKS"));
        for capacity in CAPACITY_LIMITS.iter() {
            assert!(
                SESSION_LIMITS.iter().all(|entry| entry.id() != capacity),
                "{capacity}"
            );
            assert!(
                RUNTIME_LIMITS.iter().all(|entry| entry.id() != capacity),
                "{capacity}"
            );
            let stated = [LimitStatement::new(capacity, LimitValue::Integer(1))];
            let refusals =
                resolve_under(Base::node(SessionPolicy::defaults()), limits_alone(&stated))
                    .unwrap_err();
            assert_eq!(
                only(&refusals).reason,
                Reason::LimitBuildOnly { limit: capacity }
            );
        }
    }

    /// Every constant of the build is in neither snapshot and is no capacity, and a layer that
    /// states one is refused by name, as a constant: its text says the code runs with the build's
    /// value and nothing of storage. Turned red by a constant held in a snapshot, counted with the
    /// capacities, taken from a layer, or refused as a capacity or a limit the build lacks.
    #[test]
    fn a_build_constant_is_in_neither_snapshot_and_is_refused_by_name() {
        assert!(BUILD_CONSTANT_LIMITS.contains("LINK_CLOSE_LINGER_US"));
        for constant in BUILD_CONSTANT_LIMITS.iter() {
            assert!(!CAPACITY_LIMITS.contains(constant), "{constant}");
            assert!(
                SESSION_LIMITS.iter().all(|entry| entry.id() != constant),
                "{constant}"
            );
            assert!(
                RUNTIME_LIMITS.iter().all(|entry| entry.id() != constant),
                "{constant}"
            );
            let stated = [LimitStatement::new(constant, LimitValue::Integer(1))];
            let refusals =
                resolve_under(Base::node(SessionPolicy::defaults()), limits_alone(&stated))
                    .unwrap_err();
            let refusal = only(&refusals);
            assert_eq!(
                refusal.reason,
                Reason::LimitBuildConstant { limit: constant }
            );
            let text = format!("{refusal}");
            assert!(
                text.contains("the code runs with the build's value") && !text.contains("storage"),
                "{text}"
            );
        }
    }

    /// Every limit whose machines read the snapshot takes the build's own value from a layer, and
    /// every other is refused by name, its build's value too. A limit whose domain is one value (a
    /// target with no operating system, or `WZ_LIMIT_DOMAINS=defaults`) refuses every other, and
    /// a refusal of a kept value names the value the build keeps.
    #[test]
    fn a_limit_takes_the_builds_value_and_one_of_one_value_refuses_every_other() {
        let base = Base::node(SessionPolicy::defaults());
        let runtime_limits = RuntimeLimits::defaults();
        let session = SESSION_LIMITS.iter().map(|entry| {
            let held = entry.value_in(&base.session_limits);
            let read = entry.read_from_snapshot();
            (entry.id(), entry.kind(), entry.domain(), held, read)
        });
        let runtime = RUNTIME_LIMITS.iter().map(|entry| {
            let held = entry.value_in(&runtime_limits);
            let read = entry.read_from_snapshot();
            (entry.id(), entry.kind(), entry.domain(), held, read)
        });
        for (limit, kind, domain, build, read) in session.chain(runtime) {
            if !read {
                let same = [LimitStatement::new(limit, build)];
                let refusals = resolve_under(base, limits_alone(&same)).unwrap_err();
                assert_eq!(
                    only(&refusals).reason,
                    Reason::LimitNotRead { limit },
                    "{limit}"
                );
                continue;
            }
            // A bound stated as `0` is refused whatever the build's value.
            let refused_as_zero = kind == LimitKind::Bound && build == LimitValue::Integer(0);
            if !refused_as_zero {
                let same = [LimitStatement::new(limit, build)];
                let resolved = resolve_under(base, limits_alone(&same))
                    .unwrap_or_else(|refused| panic!("{limit}: {refused}"));
                assert_eq!(
                    resolved.limits.provenance.origin(limit),
                    Some(Origin::Api),
                    "{limit}"
                );
                assert_eq!(resolved.limits.session, base.session_limits, "{limit}");
                assert_eq!(resolved.limits.runtime, runtime_limits, "{limit}");
            }
            if !domain.is_singleton() {
                continue;
            }
            let other = match build {
                LimitValue::Integer(value) => LimitValue::Integer(value + 1),
                LimitValue::Unbounded => LimitValue::Integer(1),
            };
            let another = [LimitStatement::new(limit, other)];
            let refusals = resolve_under(base, limits_alone(&another)).unwrap_err();
            let Reason::LimitOutsideDomain {
                limit: named,
                value,
                why,
            } = only(&refusals).reason
            else {
                panic!("{limit}: {refusals}");
            };
            assert_eq!((named, value), (limit, other));
            if let Outside::Pinned { only: kept } = why {
                assert_eq!(kept, build, "{limit}");
            }
        }
    }

    /// A resolution read over an original's own snapshot takes that original's value of each
    /// policy no layer stated, and keeps each value a layer stated, with where it came from:
    /// zenoh-pico's `handshake-cookie` where the build's domain holds it, and the value an open
    /// states over it. Turned red by an `over_original` that keeps the build defaults, or that
    /// writes the original's value over a stated one.
    #[test]
    fn a_resolution_over_an_original_takes_its_own_value_where_no_layer_stated_one() {
        use crate::policy::HandshakeCookie;
        for original in [Original::Zenoh, Original::ZenohC, Original::ZenohPico] {
            assert_eq!(
                Resolved::unchanged(SessionPolicy::defaults())
                    .over_original(original)
                    .policy,
                SessionPolicy::of_original(original),
                "{}",
                original.id()
            );
        }
        let own = SessionPolicy::of_original(Original::ZenohPico).handshake_cookie();
        let other = <HandshakeCookie as PolicyValue>::ALL
            .iter()
            .copied()
            .find(|value| *value != own && HandshakeCookie::DOMAIN.contains(*value));
        let Some(other) = other else {
            // The build's domain holds one value, which both snapshots open at.
            assert_eq!(own, HandshakeCookie::DEFAULT);
            return;
        };
        let stated = [Statement::new("handshake-cookie", other.id())];
        let overrides = Overrides {
            profile: None,
            statements: Stated::Read(&stated),
            limits: StatedLimits::Read(&[]),
        };
        let resolved = resolve_under(SessionPolicy::defaults(), overrides).expect("allowed");
        let over = resolved.over_original(Original::ZenohPico);
        assert_eq!(
            over.policy.handshake_cookie(),
            other,
            "a stated value stays"
        );
        assert_eq!(over.provenance, resolved.provenance);
        assert_eq!(
            over.provenance.origin("handshake-cookie"),
            Some(Origin::Api)
        );
    }

    /// The profile of the build `id` names, as a door hands it to a resolution.
    fn declared(id: &str) -> Option<&'static Profile> {
        Some(Profile::find(id).expect("a profile of the build"))
    }

    /// A door that takes a profile's name is handed the build's own row, or the refusal of its
    /// layer that names the id. Turned red by a name found as another profile, or refused in
    /// another layer than the one that named it.
    #[test]
    fn a_profiles_name_is_the_builds_row_or_the_refusal_of_its_layer() {
        for profile in PROFILES.iter() {
            assert_eq!(profile_named(profile.id(), Origin::Api), Ok(profile));
        }
        for layer in [Origin::Document, Origin::Api] {
            let refusal = profile_named("no-such-profile", layer).unwrap_err();
            assert_eq!(
                refusal,
                Refusal {
                    layer,
                    reason: Reason::UnknownProfile {
                        profile: "no-such-profile"
                    }
                }
            );
        }
        let refusal = profile_named("no-such-profile", Origin::Api).unwrap_err();
        assert!(
            format!("{refusal}").starts_with(
                "the open's overrides names the profile `no-such-profile`, and the build \
                 has no such profile"
            ),
            "{refusal}"
        );
    }

    /// What a creator that holds no document writes: [`resolve_layers_into`] handed none.
    // The refusal is held inline because the core has no heap to box it in.
    #[allow(clippy::result_large_err)]
    fn resolve_without_a_document<'a>(
        overrides: Overrides<'_, 'a>,
        policy: &mut SessionPolicy,
        limits: &mut SessionLimits,
    ) -> Result<(), Refusal<'a>> {
        resolve_layers_into(DocumentLayers::default(), overrides, policy, limits, None)
    }

    /// The resolution written into the snapshots answers what `resolve_under` answers for a
    /// session's creator: the same snapshots when it accepts, and the first of its refusals when
    /// it refuses, for no statement, a policy, a profile, a policy stated twice, a refused policy
    /// beside a limit, a limit, a limit the build does not have, a limit no machine reads and a
    /// runtime's limit. Turned red by a path that selects otherwise than the resolution that
    /// records where each value came from.
    #[test]
    fn a_resolution_written_into_the_snapshots_answers_what_resolve_under_answers() {
        let base = SessionPolicy::defaults();
        let ring = another::<EventRingFull>().unwrap_or(EventRingFull::DEFAULT);
        let stated = [Statement::new("event-ring-full", id_of(ring))];
        let twice = [
            Statement::new("event-ring-full", id_of(ring)),
            Statement::new("event-ring-full", id_of(EventRingFull::DEFAULT)),
        ];
        let no_such_policy = [Statement::new("no-such-policy", "on")];
        let limit = [LimitStatement::new(
            "MAX_SUBSCRIPTIONS",
            LimitValue::Integer(other_subscriptions()),
        )];
        let no_such_limit = [LimitStatement::new("NO_SUCH_LIMIT", LimitValue::Integer(1))];
        // Empty in a build whose machines read every limit: the case is then no statement.
        let not_read: Vec<_> = any_unread()
            .map(|limit| LimitStatement::new(limit, LimitValue::Integer(1)))
            .into_iter()
            .collect();
        let tasks = [LimitStatement::new("MAX_TASKS", LimitValue::Integer(4))];
        let cases = [
            Overrides::default(),
            Overrides {
                profile: None,
                statements: Stated::Read(&stated),
                limits: StatedLimits::Read(&[]),
            },
            Overrides {
                profile: declared("standard"),
                statements: Stated::Read(&[]),
                limits: StatedLimits::Read(&[]),
            },
            Overrides {
                profile: None,
                statements: Stated::Read(&twice),
                limits: StatedLimits::Read(&[]),
            },
            Overrides {
                profile: None,
                statements: Stated::Read(&no_such_policy),
                limits: StatedLimits::Read(&limit),
            },
            limits_alone(&limit),
            limits_alone(&no_such_limit),
            limits_alone(&not_read),
            limits_alone(&tasks),
        ];
        for overrides in cases {
            let recorded = resolve_under(base, overrides);
            let mut policy = base;
            let mut limits = SessionLimits::defaults();
            let written = resolve_without_a_document(overrides, &mut policy, &mut limits);
            match recorded {
                Ok(resolved) => {
                    assert_eq!(written, Ok(()), "{overrides:?}");
                    assert_eq!(policy, resolved.policy, "{overrides:?}");
                    assert_eq!(limits, resolved.limits.session, "{overrides:?}");
                }
                Err(refusals) => assert_eq!(
                    written,
                    Err(*refusals.iter().next().expect("a refusal is held")),
                    "{overrides:?}"
                ),
            }
        }
        // CONTROL: a value stated over the build default is written into the snapshot.
        if ring != EventRingFull::DEFAULT {
            let mut policy = base;
            let mut limits = SessionLimits::defaults();
            let overrides = Overrides {
                profile: None,
                statements: Stated::Read(&stated),
                limits: StatedLimits::Read(&[]),
            };
            assert_eq!(
                resolve_without_a_document(overrides, &mut policy, &mut limits),
                Ok(())
            );
            assert_ne!(policy, base, "the statement moved the snapshot");
        }
    }

    /// A resolution by places writes what the whole resolution writes of the same profile and
    /// statements, the profile's limits among them, and refuses what it refuses, its refusal named
    /// by the ids of its places: no layer, a statement, a profile, both, a policy only the build
    /// decides and a value its domain leaves out. Turned red by a layer `resolve_placed_into`
    /// skips, writes in another order, refuses apart from `resolve_layers_into`, or names by
    /// another place.
    #[test]
    fn a_resolution_by_places_writes_what_the_whole_one_writes() {
        let base = SessionPolicy::defaults();
        let ring = another::<EventRingFull>().unwrap_or(EventRingFull::DEFAULT);
        let stated = [Statement::new("event-ring-full", id_of(ring))];
        let build_bound: Vec<_> = POLICIES
            .iter()
            .find(|entry| entry.binding() == Binding::Build)
            .and_then(|entry| Some(Statement::new(entry.id(), entry.values().get(0)?)))
            .into_iter()
            .collect();
        let left_out: Vec<_> = POLICIES
            .iter()
            .filter(|entry| entry.binding() != Binding::Build)
            .find_map(|entry| {
                let value = entry
                    .values()
                    .iter()
                    .find(|value| !entry.domain().contains(value))?;
                Some(Statement::new(entry.id(), value))
            })
            .into_iter()
            .collect();
        let cases: [(Option<&'static Profile>, &[Statement<'_>]); 6] = [
            (None, &[]),
            (None, &stated),
            (declared("standard"), &[]),
            (declared("standard"), &stated),
            (None, build_bound.as_slice()),
            (None, left_out.as_slice()),
        ];
        for (profile, statements) in cases {
            let mut whole = base;
            let mut limits = SessionLimits::defaults();
            let answered = resolve_without_a_document(
                Overrides {
                    profile,
                    statements: Stated::Read(statements),
                    limits: StatedLimits::Read(&[]),
                },
                &mut whole,
                &mut limits,
            );
            let mut set = PolicySet::new();
            for statement in statements {
                set.state(*statement)
                    .expect("a policy and a value of the build");
            }
            let mut placed = base;
            let mut placed_limits = SessionLimits::defaults();
            let layers = PlacedLayers {
                profile,
                api: Some(&set),
                ..PlacedLayers::default()
            };
            assert_eq!(
                resolve_placed_into(layers, &mut placed, &mut placed_limits)
                    .map_err(PlaceRefusal::named),
                answered,
                "{profile:?} {statements:?}"
            );
            if answered.is_ok() {
                assert_eq!(
                    (placed, placed_limits),
                    (whole, limits),
                    "{profile:?} {statements:?}"
                );
            }
        }
        // CONTROL: the two refused cases are refused where the build has such a policy, and a value
        // stated over the build default is written into the snapshot.
        for refused in [&build_bound, &left_out] {
            let mut set = PolicySet::new();
            for statement in refused {
                set.state(*statement)
                    .expect("a policy and a value of the build");
            }
            let layers = PlacedLayers {
                api: Some(&set),
                ..PlacedLayers::default()
            };
            let mut policy = base;
            let answer = resolve_placed_into(layers, &mut policy, &mut SessionLimits::defaults());
            assert_eq!(answer.is_err(), !refused.is_empty(), "{refused:?}");
        }
        if ring != EventRingFull::DEFAULT {
            let mut set = PolicySet::new();
            set.state(stated[0]).expect("declared");
            let mut policy = base;
            let layers = PlacedLayers {
                api: Some(&set),
                ..PlacedLayers::default()
            };
            assert!(
                resolve_placed_into(layers, &mut policy, &mut SessionLimits::defaults()).is_ok()
            );
            assert_ne!(policy, base, "the statement moved the snapshot");
        }
    }

    /// A resolution by places of every profile the build holds, and of none, writes what the whole
    /// resolution writes of it, its limits among them, and refuses what it refuses. Turned red by a
    /// profile whose limits an open, which states no limit of its own, does not open at.
    #[test]
    fn a_resolution_of_a_profile_by_places_writes_its_limits_as_the_whole_one_does() {
        let base = SessionPolicy::defaults();
        for profile in PROFILES.iter().map(Some).chain([None]) {
            let mut whole = base;
            let mut whole_limits = SessionLimits::defaults();
            let answered = resolve_without_a_document(
                Overrides {
                    profile,
                    statements: Stated::Read(&[]),
                    limits: StatedLimits::Read(&[]),
                },
                &mut whole,
                &mut whole_limits,
            );
            let mut placed = base;
            let mut placed_limits = SessionLimits::defaults();
            let layers = PlacedLayers {
                profile,
                ..PlacedLayers::default()
            };
            assert_eq!(
                resolve_placed_into(layers, &mut placed, &mut placed_limits)
                    .map_err(PlaceRefusal::named),
                answered,
                "{profile:?}"
            );
            if answered.is_ok() {
                assert_eq!(
                    (placed, placed_limits),
                    (whole, whole_limits),
                    "{profile:?}"
                );
            }
        }
    }

    /// A document's sets resolved by places write what the whole resolution writes of the same
    /// sets, and a limit's value its domain leaves out is refused with the limit and the value the
    /// resolution by ids names. Turned red by a document layer the resolution by places skips, or
    /// a limit named by another place.
    #[test]
    fn a_documents_sets_by_places_resolve_as_the_whole_one_does() {
        let base = SessionPolicy::defaults();
        let read = SESSION_LIMITS
            .iter()
            .find(|entry| entry.read_from_snapshot() && entry.kind() == LimitKind::Bound)
            .map(|entry| entry.id());
        let mut cases = Vec::new();
        cases.push(LimitSet::new());
        if let Some(limit) = read {
            for value in [LimitValue::Integer(0), LimitValue::Integer(1)] {
                let mut set = LimitSet::new();
                set.state(LimitStatement::new(limit, value))
                    .expect("a limit of a session");
                cases.push(set);
            }
        }
        for limits in &cases {
            let statements = PolicySet::new();
            let mut whole = base;
            let mut whole_limits = SessionLimits::defaults();
            let answered = resolve_layers_into(
                DocumentLayers {
                    profile: None,
                    statements: Stated::Set(&statements),
                    limits: StatedLimits::Set(limits),
                },
                Overrides::default(),
                &mut whole,
                &mut whole_limits,
                None,
            );
            let mut placed = base;
            let mut placed_limits = SessionLimits::defaults();
            let layers = PlacedLayers {
                document: Some((&statements, limits)),
                ..PlacedLayers::default()
            };
            assert_eq!(
                resolve_placed_into(layers, &mut placed, &mut placed_limits)
                    .map_err(PlaceRefusal::named),
                answered,
                "{limits:?}"
            );
            if answered.is_ok() {
                assert_eq!((placed, placed_limits), (whole, whole_limits), "{limits:?}");
            }
        }
        // CONTROL: a bound stated as 0 is refused by both, naming the limit.
        if let (Some(limit), Some(zero)) = (read, cases.get(1)) {
            let statements = PolicySet::new();
            let layers = PlacedLayers {
                document: Some((&statements, zero)),
                ..PlacedLayers::default()
            };
            let mut policy = base;
            let refusal = resolve_placed_into(layers, &mut policy, &mut SessionLimits::defaults())
                .expect_err("a bound of 0 admits nothing")
                .named();
            assert!(
                matches!(refusal.reason, Reason::LimitOutsideDomain { limit: named, .. } if named == limit),
                "{refusal:?}"
            );
        }
    }

    /// Of several statements the build refuses, the open answers the refusal of the first by the
    /// build's table, in whatever order they were stated: the document's before the caller's, and
    /// a policy's before a limit's. Turned red by a walk of what a layer states that does not go
    /// by the table's order, or by layers composed in another.
    #[test]
    fn of_several_refused_the_tables_first_is_answered() {
        let answer = |document: (&PolicySet, &LimitSet), api: &PolicySet| {
            let layers = PlacedLayers {
                document: Some(document),
                api: Some(api),
                ..PlacedLayers::default()
            };
            let (mut policy, mut limits) = (SessionPolicy::defaults(), SessionLimits::defaults());
            resolve_placed_into(layers, &mut policy, &mut limits).map_err(PlaceRefusal::named)
        };
        let (no_policy, no_limit) = (PolicySet::new(), LimitSet::new());

        // A policy's first refused value, for each policy with one.
        let policies: Vec<Statement<'static>> = POLICIES
            .iter()
            .filter_map(|entry| {
                entry
                    .values()
                    .iter()
                    .map(|value| Statement::new(entry.id(), value))
                    .find(|statement| {
                        let mut set = PolicySet::new();
                        set.state(*statement).expect("the build's own");
                        answer((&set, &no_limit), &no_policy).is_err()
                    })
            })
            .collect();
        let limits: Vec<LimitStatement<'static>> = SESSION_LIMITS
            .iter()
            .map(|entry| LimitStatement::new(entry.id(), LimitValue::Integer(0)))
            .filter(|statement| {
                let mut set = LimitSet::new();
                set.state(*statement).expect("the build's own");
                answer((&no_policy, &set), &no_policy).is_err()
            })
            .collect();
        assert!(limits.len() > 1, "no two bounds refuse 0");

        for (at, first) in policies.iter().enumerate() {
            let mut alone = PolicySet::new();
            alone.state(*first).expect("the build's own");
            let refusal = answer((&alone, &no_limit), &no_policy);
            let mut all = PolicySet::new();
            for statement in policies.iter().skip(at).rev() {
                all.state(*statement).expect("the build's own");
            }
            let mut stated = LimitSet::new();
            stated.state(limits[0]).expect("the build's own");
            assert_eq!(answer((&all, &stated), &no_policy), refusal, "{first:?}");
            // The caller's layer comes after the document's, whichever policy each refuses.
            let mut lowest = PolicySet::new();
            lowest.state(policies[0]).expect("the build's own");
            assert_eq!(answer((&alone, &no_limit), &lowest), refusal, "{first:?}");
        }
        for (at, first) in limits.iter().enumerate() {
            let mut alone = LimitSet::new();
            alone.state(*first).expect("the build's own");
            let mut all = LimitSet::new();
            for statement in limits.iter().skip(at).rev() {
                all.state(*statement).expect("the build's own");
            }
            assert_eq!(
                answer((&no_policy, &all), &no_policy),
                answer((&no_policy, &alone), &no_policy),
                "{first:?}"
            );
        }
    }

    /// A limit's place is found by its id in a constant, in the session's table and then past it
    /// in the runtime's, and an id of no limit has none. Turned red by a place counted from the
    /// wrong table.
    #[test]
    fn a_limits_place_is_found_by_its_id_in_either_table() {
        for (index, entry) in SESSION_LIMITS.iter().enumerate() {
            let at = LimitAt::of(entry.id());
            assert_eq!(at, LimitAt::session(index), "{}", entry.id());
            assert!(
                matches!(at.found(), Some(FoundLimit::Session(found, _)) if found == index),
                "{}",
                entry.id()
            );
        }
        for (index, entry) in RUNTIME_LIMITS.iter().enumerate() {
            assert!(
                matches!(LimitAt::of(entry.id()).found(), Some(FoundLimit::Runtime(found, _)) if found == index),
                "{}",
                entry.id()
            );
        }
        assert_eq!(LimitAt::of("NO_SUCH_LIMIT"), LimitAt::NONE);
        assert!(LimitAt::NONE.found().is_none());
    }

    /// A resolution of a document written in place writes what the recorded one resolves, and
    /// answers its first refusal, for a session's creator and a node's alike: no layer, a
    /// document's profile, the caller's over it, statements in both
    /// layers, a limit in both, a runtime's limit with and without a runtime held, and a limit
    /// stated twice. Turned red by a layer written out of the order `compose_document` composes,
    /// a refusal `resolve_layers_into` answers that the record does not hold first, or a runtime's
    /// limit selected where the creator holds no runtime.
    #[test]
    fn a_document_resolved_in_place_writes_what_the_recorded_resolution_writes() {
        let ring = another::<EventRingFull>().unwrap_or(EventRingFull::DEFAULT);
        let stated = [Statement::new("event-ring-full", id_of(ring))];
        let back = [Statement::new(
            "event-ring-full",
            id_of(EventRingFull::DEFAULT),
        )];
        let no_such_policy = [Statement::new("no-such-policy", "on")];
        let limit = [LimitStatement::new(
            "MAX_SUBSCRIPTIONS",
            LimitValue::Integer(other_subscriptions()),
        )];
        let twice = [limit[0], limit[0]];
        let tasks = [LimitStatement::new("MAX_TASKS", LimitValue::Integer(4))];
        let no_such_limit = [LimitStatement::new("NO_SUCH_LIMIT", LimitValue::Integer(1))];
        let layers = |profile, statements, limits| DocumentLayers {
            profile,
            statements: Stated::Read(statements),
            limits: StatedLimits::Read(limits),
        };
        let over = |profile, statements, limits| Overrides {
            profile,
            statements: Stated::Read(statements),
            limits: StatedLimits::Read(limits),
        };
        let cases = [
            (DocumentLayers::default(), Overrides::default()),
            (layers(declared("standard"), &[], &[]), Overrides::default()),
            (
                layers(declared("standard"), &stated, &[]),
                over(None, &back, &[]),
            ),
            (
                layers(declared("standard"), &[], &[]),
                over(declared("extended"), &[], &[]),
            ),
            (layers(None, &no_such_policy, &[]), over(None, &stated, &[])),
            (layers(None, &[], &limit), Overrides::default()),
            (layers(None, &[], &limit), over(None, &[], &limit)),
            (layers(None, &[], &twice), Overrides::default()),
            (layers(None, &[], &tasks), Overrides::default()),
            (layers(None, &[], &no_such_limit), over(None, &stated, &[])),
        ];
        let defaults = RuntimeLimits::defaults();
        for base in [
            Base::session(SessionPolicy::defaults()),
            Base::node(SessionPolicy::defaults()),
        ] {
            for (document, overrides) in cases {
                written_as_recorded(base, document, overrides);
            }
            for entry in RUNTIME_LIMITS.iter() {
                let stated = [LimitStatement::new(entry.id(), entry.value_in(&defaults))];
                let limits = StatedLimits::Read(&stated);
                let document = DocumentLayers {
                    limits,
                    ..DocumentLayers::default()
                };
                let overrides = Overrides {
                    limits,
                    ..Overrides::default()
                };
                written_as_recorded(base, document, Overrides::default());
                written_as_recorded(base, DocumentLayers::default(), overrides);
            }
        }
        // CONTROL: the document's limit is written into the session's snapshot, or refused by a
        // build that keeps its own value alone.
        let mut policy = SessionPolicy::defaults();
        let mut session = SessionLimits::defaults();
        let written = resolve_layers_into(
            layers(None, &[], &limit),
            Overrides::default(),
            &mut policy,
            &mut session,
            None,
        );
        let pinned = MaxSubscriptions::DOMAIN.is_singleton();
        assert_eq!(written.is_err(), pinned, "{written:?}");
        assert_eq!(
            session == SessionLimits::defaults(),
            pinned,
            "the limit moved the snapshot"
        );
    }

    /// `resolve_layers_into` over `base`'s snapshots writes what `resolve_layers_under`
    /// resolves, or answers the first refusal it lists.
    fn written_as_recorded(
        base: Base,
        document: DocumentLayers<'_, '_>,
        overrides: Overrides<'_, '_>,
    ) {
        let recorded = resolve_layers_under(base, document, overrides);
        let mut policy = base.policy;
        let mut session = base.session_limits;
        let mut runtime = base.runtime_limits;
        let written = resolve_layers_into(
            document,
            overrides,
            &mut policy,
            &mut session,
            runtime.as_mut(),
        );
        match recorded {
            Ok(resolved) => {
                assert_eq!(written, Ok(()), "{document:?} {overrides:?}");
                assert_eq!(policy, resolved.policy, "{document:?} {overrides:?}");
                assert_eq!(
                    session, resolved.limits.session,
                    "{document:?} {overrides:?}"
                );
                if base.runtime_limits.is_some() {
                    assert_eq!(runtime, Some(resolved.limits.runtime), "{document:?}");
                }
            }
            Err(refusals) => assert_eq!(
                written,
                Err(*refusals.iter().next().expect("a refusal is held")),
                "{document:?} {overrides:?}"
            ),
        }
    }

    #[cfg(feature = "alloc")]
    mod from_a_json5_tree {
        use super::*;
        use crate::json5::parse;

        #[test]
        fn a_document_with_no_wz_member_is_the_base() {
            let tree = parse(r#"{ mode: "peer", connect: { endpoints: [] } }"#).unwrap();
            let base = SessionPolicy::defaults();
            assert_eq!(resolve_document(base, &tree), Ok(Resolved::unchanged(base)));
            assert_eq!(
                statements_from_json5(&tree),
                Ok(DocumentStatements::default())
            );
            let empty = parse(r#"{ zext: {} }"#).unwrap();
            assert_eq!(
                resolve_document(base, &empty),
                Ok(Resolved::unchanged(base))
            );
        }

        #[test]
        fn the_wz_member_is_read_into_its_profile_and_statements() {
            let tree = parse(
                r#"{ zext: { profile: "standard", policies: { "key-set": "open", "sn-resolution": "bits-32" } } }"#,
            )
            .unwrap();
            let read = statements_from_json5(&tree).expect("well formed");
            assert_eq!(read.profile, Some("standard"));
            assert_eq!(
                read.statements,
                [
                    Statement::new("key-set", "open"),
                    Statement::new("sn-resolution", "bits-32")
                ]
            );
        }

        /// The profile is the layer below the document's own policies; a policy neither states
        /// keeps the build default.
        #[test]
        fn a_named_profile_is_read_below_the_documents_policies() {
            let standard = Profile::find("standard").expect("declared");
            let allowed = standard.statements.iter().all(|statement| {
                POLICIES
                    .iter()
                    .find(|entry| entry.id() == statement.policy)
                    .is_some_and(|entry| entry.domain().contains(statement.value))
            });
            let tree =
                parse(r#"{ zext: { profile: "standard", policies: { "key-set": "open" } } }"#)
                    .unwrap();
            let resolved = resolve_document(SessionPolicy::defaults(), &tree);
            if !allowed {
                // The build leaves a value of the standard profile out of a domain: the profile is
                // refused.
                assert!(resolved.is_err());
                return;
            }
            let resolved = resolved.expect("every value of the standard profile allowed");
            let origin = |policy| resolved.provenance.origin(policy);
            assert_eq!(origin("key-set"), Some(Origin::Document));
            assert_eq!(origin("event-ring-full"), Some(Origin::Profile("standard")));
            for statement in standard.statements {
                let entry = POLICIES
                    .iter()
                    .find(|entry| entry.id() == statement.policy)
                    .expect("declared");
                if statement.policy != "key-set" {
                    assert_eq!(entry.value_in(&resolved.policy), statement.value);
                }
            }
        }

        #[test]
        fn a_profile_the_build_does_not_have_is_refused() {
            let tree = parse(r#"{ zext: { profile: "no-such-profile" } }"#).unwrap();
            let refusals = resolve_document(SessionPolicy::defaults(), &tree).unwrap_err();
            let refusal = only(&refusals);
            assert_eq!(
                refusal.reason,
                Reason::UnknownProfile {
                    profile: "no-such-profile"
                }
            );
            // The declared profiles come first; an original's follows where the build holds it,
            // zenoh-pico's wherever the build runs every default. The declaration states only
            // profiles of a general use: one deployment's profile is a row of the session-profile
            // file its package hands the build.
            let held: Vec<String> = PROFILES.iter().map(|p| format!("`{}`", p.id())).collect();
            assert_eq!(held[..2], ["`standard`", "`extended`"].map(String::from));
            assert_eq!(
                format!("{refusal}"),
                format!(
                    "the document names the profile `no-such-profile`, and the build has no such \
                     profile (its profiles: {})",
                    held.join(", ")
                )
            );
        }

        #[test]
        fn a_member_of_wz_it_does_not_read_is_refused() {
            let tree = parse(r#"{ zext: { limits: {}, colour: "blue" } }"#).unwrap();
            let refusal = only(&statements_from_json5(&tree).unwrap_err());
            assert_eq!(refusal.reason, Reason::UnknownMember { member: "colour" });
            assert_eq!(
                format!("{refusal}"),
                "the document states `zext/colour`, which wz does not read (it reads \
                 `zext/version`, `zext/profile`, `zext/policies`, `zext/limits`, `zext/key-ids`, \
                 `zext/owned-address` and `zext/transport`)"
            );
        }

        /// `zext/version` is read when it states the version this build reads, and refused when
        /// it states another, something other than a whole number, or twice. Turned red by a
        /// reader that takes any version, or refuses the member as one it does not read.
        #[test]
        fn the_version_this_build_reads_is_taken_and_any_other_refused() {
            assert_eq!(DOCUMENT_VERSION, 1);
            let tree = parse(r#"{ zext: { version: 1 } }"#).unwrap();
            assert_eq!(statements_from_json5(&tree).unwrap().version, Some(1));
            assert!(resolve_document(SessionPolicy::defaults(), &tree).is_ok());
            let tree = parse(r#"{ zext: { version: 2 } }"#).unwrap();
            let refusal = only(&statements_from_json5(&tree).unwrap_err());
            assert_eq!(refusal.reason, Reason::UnsupportedVersion { version: 2 });
            assert_eq!(
                format!("{refusal}"),
                "the document states `zext/version` = 2, and this build reads version 1 of the \
                 document"
            );
            for document in [
                r#"{ zext: { version: "1" } }"#,
                r#"{ zext: { version: 1.5 } }"#,
                r#"{ zext: { version: -1 } }"#,
            ] {
                let tree = parse(document).unwrap();
                let refusal = only(&statements_from_json5(&tree).unwrap_err());
                assert_eq!(refusal.reason, Reason::NotAVersion, "{document}");
            }
            let tree = parse(r#"{ zext: { version: 1, version: 1 } }"#).unwrap();
            let refusal = only(&statements_from_json5(&tree).unwrap_err());
            assert_eq!(
                refusal.reason,
                Reason::MemberStatedTwice {
                    member: "zext/version"
                }
            );
        }

        /// `zext/transport` is read as one of its two values: `system` resolves, `application` is
        /// refused by a reader of a tree, which is handed no transport of the program's, and any
        /// other value, or one that is no string, is refused by name. Turned red by a reader that
        /// opens on the system's sockets a document that asks for the program's transport.
        #[test]
        fn the_transport_is_read_and_application_needs_a_program_transport() {
            assert_eq!(DocumentTransport::IDS, ["system", "application"]);
            for (id, transport) in [
                ("system", DocumentTransport::System),
                ("application", DocumentTransport::Application),
            ] {
                assert_eq!(DocumentTransport::from_id(id), Some(transport));
                assert_eq!(transport.id(), id);
                let tree = parse(&format!(r#"{{ zext: {{ transport: "{id}" }} }}"#)).unwrap();
                assert_eq!(
                    statements_from_json5(&tree).unwrap().transport,
                    Some(transport)
                );
            }
            assert_eq!(DocumentTransport::from_id("System"), None);
            assert_eq!(DocumentTransport::System.refusal(false), None);
            assert_eq!(DocumentTransport::System.refusal(true), None);
            assert_eq!(DocumentTransport::Application.refusal(true), None);
            assert_eq!(
                DocumentTransport::Application.refusal(false),
                Some(Reason::TransportMissing)
            );
            let system = parse(r#"{ zext: { transport: "system" } }"#).unwrap();
            assert!(resolve_document(SessionPolicy::defaults(), &system).is_ok());
            let application = parse(r#"{ zext: { transport: "application" } }"#).unwrap();
            let refusal =
                only(&resolve_document(SessionPolicy::defaults(), &application).unwrap_err());
            assert_eq!(refusal.reason, Reason::TransportMissing);
            assert_eq!(
                format!("{refusal}"),
                "the document states `zext/transport` = `application`, and the open is handed no \
                 transport of the program's to open its links on"
            );
            let tree = parse(r#"{ zext: { transport: "carrier-pigeon" } }"#).unwrap();
            let refusal = only(&statements_from_json5(&tree).unwrap_err());
            assert_eq!(
                refusal.reason,
                Reason::UnknownTransport {
                    transport: "carrier-pigeon"
                }
            );
            assert_eq!(
                format!("{refusal}"),
                "the document states `zext/transport` = `carrier-pigeon`, which is no transport \
                 of the document (its transports: `system`, `application`)"
            );
            let tree = parse(r#"{ zext: { transport: 1 } }"#).unwrap();
            let refusal = only(&statements_from_json5(&tree).unwrap_err());
            assert_eq!(
                refusal.reason,
                Reason::NotAString {
                    within: "zext",
                    member: "transport"
                }
            );
        }

        /// `zext/owned-address` is read into the statements as the node's four address bytes and
        /// states no policy; text that is no IPv4 address of a node, a value that is not a string
        /// and the member stated twice are refused, and with them the whole document.
        #[test]
        fn the_owned_address_is_read_and_a_malformed_one_refused() {
            use crate::zid_derivation::ZidDerivationError;

            let tree = parse(r#"{ zext: { "owned-address": "127.0.0.1" } }"#).unwrap();
            let read = statements_from_json5(&tree).expect("an address of a node");
            assert_eq!(read.owned_address, Some([127, 0, 0, 1]));
            assert!(read.statements.is_empty() && read.profile.is_none());
            assert_eq!(
                resolve_document(SessionPolicy::defaults(), &tree).expect("states no policy"),
                Resolved::unchanged(SessionPolicy::defaults())
            );
            let silent = parse(r#"{ zext: { profile: "standard" } }"#).unwrap();
            assert_eq!(
                statements_from_json5(&silent).expect("reads").owned_address,
                None,
                "a document that states none holds none"
            );

            for (text, why) in [
                ("10.77.0", OwnedAddressRefused::NotIpv4),
                ("10.77.0.256", OwnedAddressRefused::NotIpv4),
                ("tcp/10.77.0.5:7447", OwnedAddressRefused::NotIpv4),
                (
                    "0.0.0.0",
                    OwnedAddressRefused::NamesNoNode(ZidDerivationError::Unspecified),
                ),
                (
                    "224.0.0.224",
                    OwnedAddressRefused::NamesNoNode(ZidDerivationError::Multicast),
                ),
            ] {
                let text_doc = format!(r#"{{ zext: {{ "owned-address": "{text}" }} }}"#);
                let tree = parse(&text_doc).unwrap();
                let refusals = resolve_document(SessionPolicy::defaults(), &tree).unwrap_err();
                let refusal = only(&refusals);
                assert_eq!(refusal.reason, Reason::OwnedAddress { text, why }, "{text}");
                assert!(
                    format!("{refusal}")
                        .contains(&format!("states `zext/owned-address` = `{text}`")),
                    "{refusal}"
                );
                assert_eq!(
                    statements_from_json5(&tree).unwrap_err(),
                    refusals,
                    "the shape reader refuses it the same"
                );
            }

            let tree = parse(r#"{ zext: { "owned-address": 2130706433 } }"#).unwrap();
            let refusal = only(&statements_from_json5(&tree).unwrap_err());
            assert_eq!(
                refusal.reason,
                Reason::NotAString {
                    within: "zext",
                    member: "owned-address"
                }
            );
            let tree =
                parse(r#"{ zext: { "owned-address": "10.0.0.1", "owned-address": "10.0.0.2" } }"#)
                    .unwrap();
            let refusal = only(&statements_from_json5(&tree).unwrap_err());
            assert_eq!(
                refusal.reason,
                Reason::MemberStatedTwice {
                    member: "zext/owned-address"
                }
            );
        }

        /// `zext/limits` is read into its statements, each a limit's id and its value, and the
        /// resolution selects each into the snapshot that holds it, recorded as the document's.
        #[test]
        fn the_limits_the_document_states_are_read_and_selected() {
            let other = other_subscriptions();
            let text = format!(
                r#"{{ zext: {{ limits: {{ MAX_SUBSCRIPTIONS: {other}, QUERIER_MAX_PENDING_QUERIES: "unbounded" }} }} }}"#
            );
            let tree = parse(&text).unwrap();
            let read = statements_from_json5(&tree).expect("well formed");
            assert_eq!(
                read.limits,
                [
                    LimitStatement::new("MAX_SUBSCRIPTIONS", LimitValue::Integer(other)),
                    LimitStatement::new("QUERIER_MAX_PENDING_QUERIES", LimitValue::Unbounded),
                ]
            );
            let resolved = resolve_document(SessionPolicy::defaults(), &tree);
            if MaxSubscriptions::DOMAIN.is_singleton() {
                // A build that keeps its own value alone refuses another, naming its own.
                let refusals = resolved.unwrap_err();
                let pinned = Reason::LimitOutsideDomain {
                    limit: "MAX_SUBSCRIPTIONS",
                    value: LimitValue::Integer(other),
                    why: Outside::Pinned {
                        only: subscriptions().as_value(),
                    },
                };
                assert!(
                    refusals.iter().any(|refusal| refusal.reason == pinned),
                    "{refusals}"
                );
                return;
            }
            let resolved = resolved.expect("inside the domains");
            assert_eq!(
                resolved.limits.session.max_subscriptions(),
                Quota::at_most(other)
            );
            assert_eq!(
                resolved.limits.session.querier_max_pending_queries(),
                Quota::UNBOUNDED
            );
            let origin = |limit| resolved.limits.provenance.origin(limit);
            assert_eq!(origin("MAX_SUBSCRIPTIONS"), Some(Origin::Document));
            assert_eq!(
                origin("QUERIER_MAX_PENDING_QUERIES"),
                Some(Origin::Document)
            );
            assert_eq!(origin("MAX_QUERYABLES"), Some(Origin::BuildDefault));
            assert_eq!(resolved.policy, SessionPolicy::defaults());
            assert_eq!(resolved.provenance, Provenance::build_defaults());
        }

        /// A member of `zext/limits` that is neither a whole number a `usize` holds nor
        /// `unbounded` is refused by the reader, before any limit is looked up.
        #[test]
        fn a_limit_value_that_is_no_whole_number_or_unbounded_is_refused() {
            let tree = parse(
                r#"{ zext: { limits: { A: true, B: -1, C: 1.5, D: "lots", E: {}, F: 18446744073709551616, G: null } } }"#,
            )
            .unwrap();
            let refusals = statements_from_json5(&tree).unwrap_err();
            let reasons: Vec<_> = refusals.iter().map(|refusal| refusal.reason).collect();
            let expected: Vec<_> = ["A", "B", "C", "D", "E", "F", "G"]
                .into_iter()
                .map(|limit| Reason::NotALimitValue { limit })
                .collect();
            assert_eq!(reasons, expected);
            assert_eq!(
                format!("{}", refusals.iter().next().expect("one refusal")),
                format!(
                    "the document states `zext/limits/A` as something other than a whole number \
                     from 0 to {} or `unbounded`",
                    usize::MAX
                )
            );
            // The resolution reports the reader's refusals and selects nothing.
            assert_eq!(
                resolve_document(SessionPolicy::defaults(), &tree).unwrap_err(),
                refusals
            );
            let tree = parse(r#"{ zext: { limits: [4] } }"#).unwrap();
            let refusal = only(&statements_from_json5(&tree).unwrap_err());
            assert_eq!(
                refusal.reason,
                Reason::NotAnObject {
                    member: "zext/limits"
                }
            );
        }

        /// JSON5 keeps `zext/limits` stated twice, and the later one must not win unnoticed.
        #[test]
        fn a_second_wz_limits_is_refused() {
            let tree = parse(r#"{ zext: { limits: {}, limits: {} } }"#).unwrap();
            let refusal = only(&resolve_document(SessionPolicy::defaults(), &tree).unwrap_err());
            assert_eq!(
                refusal.reason,
                Reason::MemberStatedTwice {
                    member: "zext/limits"
                }
            );
            assert_eq!(
                format!("{refusal}"),
                "the document states `zext/limits` more than once"
            );
        }

        /// The document states a limit once, as it states a policy once.
        #[test]
        fn a_limit_the_document_states_twice_is_refused() {
            let tree = parse(
                r#"{ zext: { limits: { QUERIER_MAX_PENDING_QUERIES: "unbounded", QUERIER_MAX_PENDING_QUERIES: "unbounded" } } }"#,
            )
            .unwrap();
            let refusal = only(&resolve_document(SessionPolicy::defaults(), &tree).unwrap_err());
            assert_eq!(refusal.layer, Origin::Document);
            assert_eq!(
                refusal.reason,
                Reason::LimitStatedTwice {
                    limit: "QUERIER_MAX_PENDING_QUERIES"
                }
            );
        }

        /// One resolution judges the policies and the limits: a refused limit refuses the
        /// document a good policy is in, and both refusals are reported.
        #[test]
        fn a_refused_limit_and_a_refused_policy_refuse_the_document_together() {
            let tree = parse(
                r#"{ zext: { policies: { "key-set": "ajar" }, limits: { NO_SUCH_LIMIT: 1, MAX_TASKS: 2 } } }"#,
            )
            .unwrap();
            let refusals = resolve_document(SessionPolicy::defaults(), &tree).unwrap_err();
            let reasons: Vec<_> = refusals.iter().map(|refusal| refusal.reason).collect();
            assert_eq!(reasons.len(), 3, "{refusals}");
            assert!(matches!(
                reasons[0],
                Reason::UnknownValue {
                    policy: "key-set",
                    ..
                }
            ));
            assert_eq!(
                reasons[1..],
                [
                    Reason::UnknownLimit {
                        limit: "NO_SUCH_LIMIT"
                    },
                    Reason::LimitBuildOnly { limit: "MAX_TASKS" }
                ]
            );
        }

        /// The open's limits are the layer over the document's: a limit both state takes the
        /// open's value, recorded as the API's, and one only the document states keeps the
        /// document's.
        #[test]
        fn the_overrides_limits_are_read_over_the_documents() {
            let (document, api) = (other_subscriptions(), subscriptions());
            let text = format!(
                r#"{{ zext: {{ limits: {{ MAX_SUBSCRIPTIONS: {document}, QUERIER_MAX_PENDING_QUERIES: "unbounded" }} }} }}"#
            );
            let tree = parse(&text).unwrap();
            let stated = [LimitStatement::new("MAX_SUBSCRIPTIONS", api.as_value())];
            let overrides = Overrides {
                limits: StatedLimits::Read(&stated),
                ..Overrides::default()
            };
            let resolved = resolve_document_under(SessionPolicy::defaults(), &tree, overrides);
            if MaxSubscriptions::DOMAIN.is_singleton() {
                // The document's value is not the build's, and the build allows its own alone.
                assert!(resolved.is_err());
                return;
            }
            let resolved = resolved.expect("inside the domains");
            assert_eq!(resolved.limits.session.max_subscriptions(), api);
            let origin = |limit| resolved.limits.provenance.origin(limit);
            assert_eq!(origin("MAX_SUBSCRIPTIONS"), Some(Origin::Api));
            assert_eq!(
                origin("QUERIER_MAX_PENDING_QUERIES"),
                Some(Origin::Document)
            );
            // The document alone keeps its own.
            let alone = resolve_document(SessionPolicy::defaults(), &tree).expect("allowed");
            assert_eq!(
                alone.limits.session.max_subscriptions(),
                Quota::at_most(document)
            );
        }

        /// A runtime's limit in a document is refused to a creator that holds a session's limits
        /// alone, and read by a node, where the node's machines read it from the snapshot; where
        /// they do not, both refuse it by name before its scope is asked.
        #[test]
        fn a_runtime_limit_in_the_document_is_read_by_the_node_alone() {
            let runtime = RuntimeLimits::defaults();
            for entry in RUNTIME_LIMITS.iter() {
                let limit = entry.id();
                let build = entry.value_in(&runtime);
                // A bound stated as `0` is refused whatever the build's value.
                if entry.kind() == LimitKind::Bound && build == LimitValue::Integer(0) {
                    continue;
                }
                let value = match build {
                    LimitValue::Unbounded => format!("\"{UNBOUNDED}\""),
                    LimitValue::Integer(value) => format!("{value}"),
                };
                let tree =
                    parse(&format!("{{ zext: {{ limits: {{ {limit}: {value} }} }} }}")).unwrap();
                let session =
                    only(&resolve_document(SessionPolicy::defaults(), &tree).unwrap_err());
                let node = resolve_document(Base::node(SessionPolicy::defaults()), &tree);
                if !entry.read_from_snapshot() {
                    assert_eq!(session.reason, Reason::LimitNotRead { limit }, "{limit}");
                    assert_eq!(
                        only(&node.unwrap_err()).reason,
                        Reason::LimitNotRead { limit },
                        "{limit}"
                    );
                    continue;
                }
                assert_eq!(
                    session.reason,
                    Reason::LimitWrongScope {
                        limit,
                        scope: Scope::Runtime
                    },
                    "{limit}"
                );
                let node = node.unwrap_or_else(|refused| panic!("{limit}: {refused}"));
                assert_eq!(node.limits.runtime, runtime, "{limit}");
                assert_eq!(
                    node.limits.provenance.origin(limit),
                    Some(Origin::Document),
                    "{limit}"
                );
            }
        }

        /// The document's statement of a limit whose machines still read the build's value is
        /// refused by name, and with it the document; a limit they read from the snapshot is
        /// selected and recorded as the document's.
        #[test]
        fn a_limit_no_machine_reads_is_refused_to_the_document_and_a_read_one_is_selected() {
            if let Some(limit) = any_unread() {
                let tree = parse(&format!(
                    r#"{{ zext: {{ limits: {{ {limit}: 1, QUERIER_MAX_PENDING_QUERIES: "unbounded" }} }} }}"#
                ))
                .unwrap();
                let refusal =
                    only(&resolve_document(SessionPolicy::defaults(), &tree).unwrap_err());
                assert_eq!(refusal.layer, Origin::Document);
                assert_eq!(refusal.reason, Reason::LimitNotRead { limit });
                assert_eq!(
                    format!("{refusal}"),
                    format!(
                        "the document states the limit `{limit}`, and the machines of this build \
                         do not read `{limit}` from a statement yet; they run with the build's \
                         value"
                    )
                );
            }
            let tree =
                parse(r#"{ zext: { limits: { QUERIER_MAX_PENDING_QUERIES: "unbounded" } } }"#)
                    .unwrap();
            let resolved = resolve_document(SessionPolicy::defaults(), &tree)
                .expect("a limit the machines read, at a value its domain holds");
            assert_eq!(
                resolved.limits.session.querier_max_pending_queries(),
                Quota::UNBOUNDED
            );
            let origin = |id| resolved.limits.provenance.origin(id);
            assert_eq!(
                origin("QUERIER_MAX_PENDING_QUERIES"),
                Some(Origin::Document)
            );
            if let Some(limit) = unread(&SESSION_LIMITS) {
                assert_eq!(origin(limit), Some(Origin::BuildDefault));
            }
        }

        /// A build without the capability refuses `zext/key-ids` by name, whatever it holds, and
        /// with it the whole document.
        #[cfg(not(feature = "key-wire-forms"))]
        #[test]
        fn key_ids_are_refused_by_name_in_a_build_without_the_capability() {
            let tree =
                parse(r#"{ zext: { "key-ids": { dictionary: [ { id: 40, key: "lab/rig" } ] } } }"#)
                    .unwrap();
            let refusals = resolve_document(SessionPolicy::defaults(), &tree).unwrap_err();
            let refusal = only(&refusals);
            assert_eq!(refusal.reason, Reason::KeyIds(KeyIdsReason::NotInBuild));
            assert_eq!(
                format!("{refusal}"),
                "the document states `zext/key-ids`, which a build without the `key-wire-forms` \
                 capability does not read"
            );
            assert_eq!(
                statements_from_json5(&tree).unwrap_err(),
                refusals,
                "the shape reader refuses it the same"
            );
        }

        #[test]
        fn a_value_that_is_not_a_string_is_refused() {
            let tree = parse(r#"{ zext: { profile: 1, policies: { "key-set": true } } }"#).unwrap();
            let refusals = resolve_document(SessionPolicy::defaults(), &tree).unwrap_err();
            let reasons: Vec<_> = refusals.iter().map(|refusal| refusal.reason).collect();
            assert_eq!(
                reasons,
                [
                    Reason::NotAString {
                        within: "zext",
                        member: "profile"
                    },
                    Reason::NotAString {
                        within: "zext/policies",
                        member: "key-set"
                    }
                ]
            );
            assert!(format!("{refusals}")
                .contains("states `zext/policies/key-set` as something other than a string"));
        }

        #[test]
        fn a_member_or_policies_that_is_not_an_object_is_refused() {
            let tree = parse(r#"{ zext: "standard" }"#).unwrap();
            let refusal = only(&statements_from_json5(&tree).unwrap_err());
            assert_eq!(refusal.reason, Reason::NotAnObject { member: "zext" });
            let tree = parse(r#"{ zext: { policies: ["key-set", "open"] } }"#).unwrap();
            let refusal = only(&statements_from_json5(&tree).unwrap_err());
            assert_eq!(
                refusal.reason,
                Reason::NotAnObject {
                    member: "zext/policies"
                }
            );
            assert_eq!(
                format!("{refusal}"),
                "the document states `zext/policies` as something other than an object"
            );
        }

        /// JSON5 keeps a member stated twice, and the later one must not win unnoticed.
        #[test]
        fn a_policy_or_a_member_stated_twice_in_the_document_is_refused() {
            let tree =
                parse(r#"{ zext: { policies: { "key-set": "open", "key-set": "closed" } } }"#)
                    .unwrap();
            let refusal = only(&resolve_document(SessionPolicy::defaults(), &tree).unwrap_err());
            assert_eq!(
                refusal.reason,
                Reason::StatedTwice {
                    policy: "key-set",
                    value: "closed"
                }
            );
            let tree = parse(r#"{ zext: { profile: "standard" }, zext: {} }"#).unwrap();
            let refusal = only(&statements_from_json5(&tree).unwrap_err());
            assert_eq!(refusal.reason, Reason::MemberStatedTwice { member: "zext" });
            let tree = parse(r#"{ zext: { profile: "standard", profile: "standard" } }"#).unwrap();
            let refusal = only(&statements_from_json5(&tree).unwrap_err());
            assert_eq!(
                refusal.reason,
                Reason::MemberStatedTwice {
                    member: "zext/profile"
                }
            );
        }

        /// The extension member is read under `zext`: what it states is the document's.
        #[test]
        fn the_ext_member_is_read() {
            assert_eq!(EXT_MEMBER, "zext");
            let tree = parse(r#"{ zext: { policies: { "key-set": "open" } } }"#).unwrap();
            let read = statements_from_json5(&tree).unwrap();
            assert_eq!(read.statements, [Statement::new("key-set", "open")]);
        }

        /// A refusal of the document's shape and one of its statements are both reported.
        #[test]
        fn a_refusal_of_shape_does_not_hide_one_of_a_statement() {
            let tree =
                parse(r#"{ zext: { colour: "blue", policies: { "key-set": "ajar" } } }"#).unwrap();
            let refusals = resolve_document(SessionPolicy::defaults(), &tree).unwrap_err();
            assert_eq!(refusals.found(), 2, "{refusals}");
            let reasons: Vec<_> = refusals.iter().map(|refusal| refusal.reason).collect();
            assert_eq!(reasons[0], Reason::UnknownMember { member: "colour" });
            assert!(matches!(
                reasons[1],
                Reason::UnknownValue {
                    policy: "key-set",
                    value: "ajar",
                    ..
                }
            ));
        }

        /// Whether the build's domains allow every value the `standard` profile states, so that
        /// a resolution that reads the profile is not refused for it.
        fn standard_allowed() -> bool {
            let standard = Profile::find("standard").expect("declared");
            standard.statements.iter().all(|statement| {
                POLICIES
                    .iter()
                    .find(|entry| entry.id() == statement.policy)
                    .is_some_and(|entry| entry.domain().contains(statement.value))
            })
        }

        /// The open's statements are the last layer: over the document's own, each value they
        /// set recorded as the API's, and a policy neither states keeps the build default.
        #[test]
        fn the_overrides_are_read_over_the_documents_policies() {
            let Some(ring) = another::<EventRingFull>() else {
                return;
            };
            let text = format!(
                r#"{{ zext: {{ policies: {{ "event-ring-full": "{}" }} }} }}"#,
                id_of(ring)
            );
            let tree = parse(&text).unwrap();
            let base = SessionPolicy::defaults();
            let document = resolve_document_under(base, &tree, Overrides::default())
                .expect("the document alone");
            assert_eq!(document.policy.event_ring_full(), ring);
            assert_eq!(
                document.provenance.origin("event-ring-full"),
                Some(Origin::Document)
            );
            let stated = [Statement::new(
                "event-ring-full",
                id_of(EventRingFull::DEFAULT),
            )];
            let overrides = Overrides {
                profile: None,
                statements: Stated::Read(&stated),
                limits: StatedLimits::Read(&[]),
            };
            let resolved = resolve_document_under(base, &tree, overrides).expect("allowed");
            assert_eq!(resolved.policy.event_ring_full(), EventRingFull::DEFAULT);
            assert_eq!(
                resolved.provenance.origin("event-ring-full"),
                Some(Origin::Api)
            );
            assert_eq!(
                resolved.provenance.origin("key-set"),
                Some(Origin::BuildDefault)
            );
        }

        /// The layers a reader that keeps no tree read resolve as the tree they came from does:
        /// the same snapshots and provenance for a document's policy and limit under the caller's
        /// statement. Turned red by a composition of the layers other than `resolve_document_under`'s.
        #[test]
        fn layers_read_without_a_tree_resolve_as_their_document_does() {
            let Some(ring) = another::<EventRingFull>() else {
                return;
            };
            // A count the build's domain holds: its own, where it keeps that alone.
            let count = if MaxSubscriptions::DOMAIN.is_singleton() {
                subscriptions().as_value()
            } else {
                LimitValue::Integer(other_subscriptions())
            };
            let count = match count {
                LimitValue::Integer(count) => format!("{count}"),
                LimitValue::Unbounded => String::from(r#""unbounded""#),
            };
            let text = format!(
                r#"{{ zext: {{ policies: {{ "event-ring-full": "{}" }}, limits: {{ MAX_SUBSCRIPTIONS: {count} }} }} }}"#,
                id_of(ring)
            );
            let tree = parse(&text).unwrap();
            let read = statements_from_json5(&tree).expect("well formed");
            assert_eq!(read.profile, None);
            let layers = DocumentLayers {
                profile: None,
                statements: Stated::Read(&read.statements),
                limits: StatedLimits::Read(&read.limits),
            };
            let base = SessionPolicy::defaults();
            let stated = [Statement::new(
                "event-ring-full",
                id_of(EventRingFull::DEFAULT),
            )];
            for overrides in [
                Overrides::default(),
                Overrides {
                    profile: None,
                    statements: Stated::Read(&stated),
                    limits: StatedLimits::Read(&[]),
                },
            ] {
                assert_eq!(
                    resolve_layers_under(base, layers, overrides),
                    resolve_document_under(base, &tree, overrides)
                );
            }
            let resolved =
                resolve_layers_under(base, layers, Overrides::default()).expect("allowed");
            assert_eq!(resolved.policy.event_ring_full(), ring);
            assert_eq!(
                resolved.provenance.origin("event-ring-full"),
                Some(Origin::Document)
            );
        }

        /// A caller handed no document resolves as one handed a document with no `zext` member:
        /// `resolve_under` and the reader answer the same snapshot, the same provenance and the
        /// same refusals, for no statement, a statement, a profile, a limit, a limit the build does
        /// not have and a limit no machine reads. Turned red by a path that composes the caller's
        /// layers apart from the reader's.
        #[test]
        fn no_document_resolves_as_a_document_with_no_wz_member() {
            let empty = parse("{}").unwrap();
            let base = SessionPolicy::defaults();
            let ring = another::<EventRingFull>().unwrap_or(EventRingFull::DEFAULT);
            let stated = [Statement::new("event-ring-full", id_of(ring))];
            let limit = [LimitStatement::new(
                "MAX_SUBSCRIPTIONS",
                LimitValue::Integer(other_subscriptions()),
            )];
            let no_such_limit = [LimitStatement::new("NO_SUCH_LIMIT", LimitValue::Integer(1))];
            // Empty in a build whose machines read every limit: the case is then no statement.
            let not_read: Vec<_> = any_unread()
                .map(|limit| LimitStatement::new(limit, LimitValue::Integer(1)))
                .into_iter()
                .collect();
            let cases = [
                limits_alone(&limit),
                limits_alone(&no_such_limit),
                limits_alone(&not_read),
                Overrides::default(),
                Overrides {
                    profile: None,
                    statements: Stated::Read(&stated),
                    limits: StatedLimits::Read(&[]),
                },
                Overrides {
                    profile: declared("standard"),
                    statements: Stated::Read(&[]),
                    limits: StatedLimits::Read(&[]),
                },
            ];
            for overrides in cases {
                let through_reader = resolve_document_under(base, &empty, overrides);
                let without = super::super::resolve_under(base, overrides);
                assert_eq!(
                    through_reader.as_ref().ok(),
                    without.as_ref().ok(),
                    "{overrides:?}"
                );
                assert_eq!(
                    through_reader.err().map(|refused| format!("{refused}")),
                    without.err().map(|refused| format!("{refused}")),
                    "{overrides:?}"
                );
            }
        }

        /// The profile the open names is read below the document's policies, as the document's
        /// own would be.
        #[test]
        fn the_profile_the_overrides_name_is_read_below_the_document() {
            let tree = parse(r#"{ zext: { policies: { "key-set": "open" } } }"#).unwrap();
            let overrides = Overrides {
                profile: declared("standard"),
                statements: Stated::Read(&[]),
                limits: StatedLimits::Read(&[]),
            };
            let resolved = resolve_document_under(SessionPolicy::defaults(), &tree, overrides);
            if !standard_allowed() {
                assert!(resolved.is_err());
                return;
            }
            let resolved = resolved.expect("every value of the standard profile allowed");
            let origin = |policy| resolved.provenance.origin(policy);
            assert_eq!(origin("key-set"), Some(Origin::Document));
            assert_eq!(origin("event-ring-full"), Some(Origin::Profile("standard")));
        }

        /// The document is judged whole whatever the open states over it: a profile it names
        /// that the build does not have is refused although the open names another.
        #[test]
        fn the_documents_unknown_profile_is_refused_though_the_overrides_name_one() {
            let tree = parse(r#"{ zext: { profile: "no-such-profile" } }"#).unwrap();
            let overrides = Overrides {
                profile: declared("standard"),
                statements: Stated::Read(&[]),
                limits: StatedLimits::Read(&[]),
            };
            let refusals =
                resolve_document_under(SessionPolicy::defaults(), &tree, overrides).unwrap_err();
            let reasons: Vec<_> = refusals
                .iter()
                .map(|refusal| (refusal.layer, refusal.reason))
                .collect();
            assert_eq!(
                reasons[0],
                (
                    Origin::Document,
                    Reason::UnknownProfile {
                        profile: "no-such-profile"
                    }
                )
            );
        }

        /// The open's layer states a policy once, as every layer does.
        #[test]
        fn a_policy_the_overrides_state_twice_is_refused() {
            let tree = parse(r#"{ mode: "peer" }"#).unwrap();
            let default = id_of(KeySet::DEFAULT);
            let stated = [
                Statement::new("key-set", default),
                Statement::new("key-set", default),
            ];
            let overrides = Overrides {
                profile: None,
                statements: Stated::Read(&stated),
                limits: StatedLimits::Read(&[]),
            };
            let refusals =
                resolve_document_under(SessionPolicy::defaults(), &tree, overrides).unwrap_err();
            let refusal = only(&refusals);
            assert_eq!(refusal.layer, Origin::Api);
            assert_eq!(
                refusal.reason,
                Reason::StatedTwice {
                    policy: "key-set",
                    value: default
                }
            );
        }

        /// No override is the document alone: [`resolve_document`] is the same resolution.
        #[test]
        fn no_override_is_the_document_alone() {
            let tree = parse(r#"{ zext: { policies: { "key-set": "open" } } }"#).unwrap();
            let base = SessionPolicy::defaults();
            assert_eq!(
                resolve_document_under(base, &tree, Overrides::default()),
                resolve_document(base, &tree)
            );
        }

        /// The policies of `resolve_document_in` are its parameter: a policy only the build
        /// decides is refused from the document as from any layer.
        #[test]
        fn a_document_that_states_a_policy_only_the_build_decides_is_refused() {
            let rows = table_with(PolicyEntry::of::<BuildOnly>());
            let table = PolicyTable::of(&rows);
            let tree = parse(r#"{ zext: { policies: { "test-build-only": "on" } } }"#).unwrap();
            let refusals = from_json5::resolve_document_in(
                &table,
                Base::session(SessionPolicy::defaults()),
                &tree,
                Overrides::default(),
            )
            .unwrap_err();
            assert_eq!(
                only(&refusals).reason,
                Reason::BuildBound {
                    policy: "test-build-only",
                    value: "on"
                }
            );
        }
    }

    /// A caller that names an original's id opens a session that behaves as that original,
    /// whatever snapshot it starts from: the original's profile states every policy a document may
    /// state at that original's own value. A build is built at the default of each policy only the
    /// build decides, zenoh-pico's own, so it holds the profile of `zenoh-pico`; one that serves
    /// zenoh's or zenoh-c's ABI alone is built at that original's value and holds its profile.
    #[test]
    fn a_session_opened_under_an_originals_id_behaves_as_that_original() {
        let held = match (
            cfg!(feature = "original-zenoh-pico"),
            cfg!(feature = "original-zenoh-c"),
            cfg!(feature = "original-zenoh"),
        ) {
            (false, true, false) => Original::ZenohC,
            (false, false, true) => Original::Zenoh,
            _ => Original::ZenohPico,
        };
        let own = SessionPolicy::of_original(held);
        for base in [
            SessionPolicy::defaults(),
            SessionPolicy::of_original(Original::Zenoh),
            SessionPolicy::of_original(Original::ZenohC),
            SessionPolicy::of_original(Original::ZenohPico),
        ] {
            let overrides = Overrides {
                profile: declared(held.id()),
                ..Overrides::default()
            };
            let resolved = match resolve_under(base, overrides) {
                Ok(resolved) => resolved,
                Err(refusals) => panic!("{refusals:?}"),
            };
            for entry in POLICIES.iter() {
                if matches!(entry.binding(), Binding::Build) {
                    continue;
                }
                let policy = entry.id();
                assert_eq!(
                    entry.value_in(&resolved.policy),
                    entry.value_in(&own),
                    "{policy}"
                );
                assert_eq!(
                    resolved.provenance.origin(policy),
                    Some(Origin::Profile(held.id())),
                    "{policy}"
                );
            }
        }
    }
}

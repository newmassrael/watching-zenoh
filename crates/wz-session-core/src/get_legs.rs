// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The legs of a pending get: a column of the get's row that names the faces still owing it a Final,
//! by their place in the engine's face table ([`OwedLegs`]), so a face's loss ends its own legs.
//! zenoh-pico's pending query counts its Finals and names no peer
//! (`vendor/zenoh-pico/src/session/query.c` @ `pen_qry->_remaining_finals--;`), so there a get
//! asked of a peer that left keeps the replies of the others until its timeout, which discards them.
//!
//! What a get is (the key its replies must intersect, its consolidation, its deadline, its
//! callback, how many of its legs still owe a Final) is its row's, and so are its legs: no leg is
//! held anywhere but in its get's row, so nothing outlives the row and a get's end, its cancel and
//! its sweep have no leg to forget. A face's answer finds the get by the id it carries and ends a
//! leg while that face's bit is set. How a face reads its peer's Responses (the receive side of
//! shared memory) is the face's, not a leg's ([`crate::reply::ReplyReceive`]); which keys a reply may
//! be on is the tables', once for the session ([`crate::session_tables::SessionTables::set_key_gate`]).

use crate::bounded::{room, rows_of, rows_of_mut};

/// The faces a pending get's legs are owed a Final by, a column of the get's row
/// (`crate::session_tables::GetRow`): a bit for each place of the session's face table,
/// `WORDS` words of them, its caller naming the session's own queryables by one place more; and,
/// for each group the get was asked of, at most `GROUPS` of them, the Finals its nodes still owe,
/// counted when it was asked, and which of its members owe them. A face's answer is found by the
/// get's row, which its id names, and ends a leg while that face's bit is set: no leg is held
/// anywhere but in its get's row, so nothing outlives the row.
///
/// A group is a face with a place of its own, so its debt is kept by that place: a node's Final
/// takes one from its group's count, the bit clearing at the last, and a group's loss ends its
/// count alone. A place past the words, or a group past `GROUPS`, is never owed, and a leg asked
/// there is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// Every walk of the groups reads their count as data (`bounded::rows_of`), and one of the words that of a
// set wider than a word (`width`), so a get's legs are one body whatever the face table holds: a
// capacity is data, not code.
pub struct OwedLegs<const WORDS: usize, const GROUPS: usize> {
    owed: LegPlaces<WORDS>,
    /// Ahead, the debt of each group the get was asked of (`GroupDebt`); behind, in the words those
    /// leave, which members owe it (`member_word`).
    groups: [u32; GROUPS],
}

/// What a group's nodes still owe a get, in a word: while the get's column sets the bit of the group's
/// place, that place, their Finals, and whether the next word is another group's. A debt whose bit is
/// clear has ended, and no end clears it, as a get asks the face of a place once
/// ([`LegColumn::owe`]) and reads no ended debt again. Zero is a word no group ever held, and the first
/// word is the first one taken, so a get asked of no group reads it alone.
///
/// The words the debts leave are shared evenly between them: a bit for each of the first rows of the
/// group's member table, set while the member there owes. The Finals are counted beside them, as a node
/// says one Final however many of the rows are its, and a member past the bits is told apart from none.
///
/// Where each member that was asked stands in the first half of the rows a word has a bit for, the other
/// half keeps which of them lost a message since its last reply ([`GroupDebt::MARKS`]): a member of a row
/// past those came later, and owes nothing.
#[derive(Clone, Copy)]
struct GroupDebt(u32);

impl GroupDebt {
    /// The next word is a debt too.
    const FOLLOWED: u32 = 1 << 31;
    /// A member that owes one of the Finals came again since the get was asked
    /// ([`LegColumn::came_again`]).
    const AGAIN: u32 = 1 << 30;
    /// Where one more than the group's place starts, above the Finals.
    const PAST_SHIFT: u32 = 16;
    /// The upper half of each word of the group's bits says what was lost of the members of the lower.
    const MARKS: u32 = 1 << 15;
    /// The Finals, below that.
    const FINALS: u32 = Self::MARKS - 1;

    /// The debt of `finals` Finals to the group at place `at`, `None` past the places a word names, or the
    /// Finals it counts.
    fn of(at: usize, finals: u16) -> Option<Self> {
        let (past, finals) = (u32::try_from(at.checked_add(1)?).ok()?, u32::from(finals));
        (past < Self::AGAIN >> Self::PAST_SHIFT && finals <= Self::FINALS)
            .then_some(Self(past << Self::PAST_SHIFT | finals))
    }

    /// The place of the group.
    fn place(self) -> usize {
        (((self.0 & (Self::AGAIN - 1)) >> Self::PAST_SHIFT) as usize).wrapping_sub(1)
    }

    fn finals(self) -> u16 {
        (self.0 & Self::FINALS) as u16
    }

    /// The word with `finals`, no more than its own, in the place of those.
    fn owing(self, finals: u16) -> u32 {
        self.0 & !Self::FINALS | u32::from(finals) & Self::FINALS
    }

    /// Whether the members' bits keep what was lost of each ([`Self::MARKS`]).
    #[cfg(feature = "session-multicast")]
    fn marks(self) -> bool {
        self.0 & Self::MARKS != 0
    }
}

/// Whether the column was asked of a group.
fn asks_group(groups: &[u32]) -> bool {
    groups.first().is_some_and(|debt| *debt != 0)
}

/// How many of the words of `groups` are debts: the first ones.
// The walks of a column's debts are the rare get's, one asked of a group, and each is one body out of
// line: written into the bodies that end a leg, they would lie in every other get's.
#[cold]
#[inline(never)]
fn debts(groups: &[u32]) -> usize {
    let mut held = 0usize;
    while let Some(debt) = groups.get(held).filter(|debt| **debt != 0) {
        held = held.wrapping_add(1);
        if debt & GroupDebt::FOLLOWED == 0 {
            break;
        }
    }
    held
}

/// Which of the words of `groups` is the debt of the group at place `at`, past them all where none is.
#[cold]
#[inline(never)]
fn debt_of(groups: &[u32], at: usize) -> usize {
    let mut nth = 0usize;
    while let Some(debt) = groups.get(nth) {
        if GroupDebt(*debt).place() == at {
            return nth;
        }
        if debt & GroupDebt::FOLLOWED == 0 {
            break;
        }
        nth = nth.wrapping_add(1);
    }
    groups.len()
}

/// The Finals of the debt of the group at place `at`, 0 where there is none.
fn finals_of(groups: &[u32], at: usize) -> u16 {
    let debt = groups.get(debt_of(groups, at));
    debt.map_or(0, |debt| GroupDebt(*debt).finals())
}

/// How many of `words` words each of `debts` debts has for its members' bits, beside its own.
fn share(words: usize, debts: usize) -> usize {
    words
        .checked_div(debts)
        .map_or(0, |each| each.saturating_sub(1))
}

/// Where of `words` words the word `word` of the `nth` debt's `share` lies: from the back, so the first
/// group's bits stay where they are as another group is asked.
fn bits_at(words: usize, nth: usize, share: usize, word: usize) -> usize {
    // The shares of the debts lie in the words, so none of it wraps.
    let behind = nth.wrapping_mul(share).wrapping_add(word);
    words.wrapping_sub(behind).wrapping_sub(1)
}

/// The word `to` of `groups` made what the word `from` is, or 0 for one past them.
// Out of line: the walk that moves the bits word by word is then no vector of either.
#[cold]
#[inline(never)]
fn move_word(groups: &mut [u32], from: usize, to: usize) {
    let bits = groups.get(from).copied().unwrap_or(0);
    if let Some(into) = groups.get_mut(to) {
        *into = bits;
    }
}

/// Hold `debt` in the first word whose debt has ended, its place one whose bit `owed` does not set, or
/// in one more, no member owing it yet: whether there was one. One more narrows the shares of the bits,
/// and a member whose bit goes with that is told apart from none since.
#[cold]
#[inline(never)]
fn hold_group(groups: &mut [u32], owed: &[u64], debt: GroupDebt) -> bool {
    let (words, held) = (groups.len(), debts(groups));
    let mut nth = 0usize;
    while nth < held
        && (groups.get(nth)).is_some_and(|debt| bit_set(owed, GroupDebt(*debt).place()))
    {
        nth = nth.wrapping_add(1);
    }
    if nth >= words {
        return false;
    }
    let holds = held.max(nth.wrapping_add(1));
    let (had, has) = (share(words, held), share(words, holds));
    // In the order of the debts, each share lies at or past where it lay and so clear of those after it.
    for group in 0..nth.wrapping_add(1) {
        for word in 0..has {
            let from = if group < nth {
                bits_at(words, group, had, word)
            } else {
                words
            };
            move_word(groups, from, bits_at(words, group, has, word));
        }
    }
    if let Some(ahead) = groups.get_mut(nth.wrapping_sub(1)) {
        *ahead |= GroupDebt::FOLLOWED;
    }
    if let Some(word) = groups.get_mut(nth) {
        let followed = if nth < held {
            *word & GroupDebt::FOLLOWED
        } else {
            0
        };
        *word = debt.0 | followed;
    }
    true
}

/// One Final less of the group at place `at`: whether it still owes one, as the face of a place no
/// group had does not.
#[cold]
#[inline(never)]
fn group_owes_on(groups: &mut [u32], at: usize) -> bool {
    let nth = debt_of(groups, at);
    let Some(word) = groups.get_mut(nth) else {
        return false;
    };
    let debt = GroupDebt(*word);
    let finals = debt.finals().saturating_sub(1);
    *word = debt.owing(finals);
    finals > 0
}

/// The row of the group's member table the tag `sender` names, past every row for a link's peer, tagged 0.
#[cfg(feature = "session-multicast")]
fn member_row(sender: u64) -> u64 {
    crate::wire_id::sender_tag(sender).wrapping_sub(1)
}

/// The bit of the member tagged `sender` in its word ([`member_word`]).
#[cfg(feature = "session-multicast")]
fn member_bit(sender: u64) -> u32 {
    1u32.wrapping_shl(member_row(sender) as u32)
}

/// Which word holds the bit of the member of the group at place `at` whose records are handed under the
/// tag `sender`: past them all for a link's peer, a member of a row past the group's bits, and a group the
/// get was not asked of.
#[cfg(feature = "session-multicast")]
#[cold]
#[inline(never)]
fn member_word(groups: &[u32], at: usize, sender: u64) -> usize {
    let (words, nth) = (groups.len(), debt_of(groups, at));
    let word = member_row(sender) >> u32::BITS.trailing_zeros();
    let share = share(words, debts(groups));
    if nth >= words || word >= share as u64 {
        return words;
    }
    bits_at(words, nth, share, word as usize)
}

/// The bits of a word of the members' that mark what was lost of them, where it has such
/// ([`GroupDebt::MARKS`]).
#[cfg(feature = "session-multicast")]
const MARKED: u32 = u32::MAX << MARK_SHIFT;

/// How far above its own a member's mark lies.
#[cfg(feature = "session-multicast")]
const MARK_SHIFT: u32 = u32::BITS / 2;

/// Whether the members' bits of the group at place `at` keep what was lost of each.
#[cfg(feature = "session-multicast")]
fn marks_at(groups: &[u32], at: usize) -> bool {
    (groups.get(debt_of(groups, at))).is_some_and(|debt| GroupDebt(*debt).marks())
}

/// Whether the member tagged `sender` of the group at place `at` stands in a row the marks of that took the
/// bit of: one that came after the get was asked.
#[cfg(feature = "session-multicast")]
fn is_past_marks(groups: &[u32], at: usize, sender: u64) -> bool {
    member_bit(sender) & MARKED != 0
        && marks_at(groups, at)
        && member_word(groups, at, sender) < groups.len()
}

/// The mark of the member tagged `sender` of the group at place `at`, and its word; `None` where none is
/// kept of it.
#[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
#[cold]
#[inline(never)]
fn mark_of(groups: &mut [u32], at: usize, sender: u64) -> Option<(&mut u32, u32)> {
    let bit = member_bit(sender);
    if bit & MARKED != 0 || !marks_at(groups, at) {
        return None;
    }
    let word = member_word(groups, at, sender);
    Some((groups.get_mut(word)?, bit << MARK_SHIFT))
}

/// What the halves the marks lie in hold of the bits of the `nth` debt, `None` where it has no bits.
#[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
#[cold]
#[inline(never)]
fn upper_bits(groups: &[u32], nth: usize) -> Option<u32> {
    let words = groups.len();
    let share = share(words, debts(groups));
    if nth >= words || share == 0 {
        return None;
    }
    let mut upper = 0;
    for word in 0..share {
        let bits = groups.get(bits_at(words, nth, share, word)).copied();
        upper |= bits.unwrap_or(0) & MARKED;
    }
    Some(upper)
}

/// The words of a set of `WORDS`: one where a word names every face, and read as data past that
/// (`bounded::room`), so a wider set is walked by one body whatever its width.
// A set in one word is a number: that is its kind and no capacity of it, the same for every count of
// faces up to a word's bits, so what reads one holds no loop and no load of a width.
#[inline(always)]
fn width<const WORDS: usize>() -> usize {
    if WORDS == 1 {
        1
    } else {
        room::<WORDS>()
    }
}

/// The words of a set, as many as its [`width`].
#[inline(always)]
fn words_of<const WORDS: usize>(words: &[u64; WORDS]) -> &[u64] {
    if WORDS == 1 {
        words
    } else {
        rows_of(words)
    }
}

/// [`words_of`], to change.
#[inline(always)]
fn words_of_mut<const WORDS: usize>(words: &mut [u64; WORDS]) -> &mut [u64] {
    if WORDS == 1 {
        words
    } else {
        rows_of_mut(words)
    }
}

/// Each word of a set replaced by `with` of it and the word of `links` beside it.
// Its width is read at each step, so the walk of two words is one loop, neither vectorised nor
// unrolled for a width it has not.
#[inline(always)]
fn each_word<const WORDS: usize>(
    owed: &mut [u64; WORDS],
    links: &[u64],
    with: impl Fn(u64, u64) -> u64,
) {
    let mut at = 0usize;
    while at < width::<WORDS>() {
        if let (Some(word), Some(links)) = (owed.get_mut(at), links.get(at)) {
            *word = with(*word, *links);
        }
        at = at.wrapping_add(1);
    }
}

impl<const WORDS: usize, const GROUPS: usize> Default for OwedLegs<WORDS, GROUPS> {
    fn default() -> Self {
        Self::NONE
    }
}

/// The word of place `at` and its bit there.
pub(crate) fn owed_bit(at: usize) -> Option<(usize, u64)> {
    let word = at.checked_shr(u64::BITS.trailing_zeros())?;
    let shift = u32::try_from(at & (u64::BITS as usize).wrapping_sub(1)).ok()?;
    Some((word, 1u64.checked_shl(shift)?))
}

/// Whether `owed` sets the bit of place `at`.
pub(crate) fn bit_set(owed: &[u64], at: usize) -> bool {
    owed_bit(at).is_some_and(|(word, bit)| owed.get(word).is_some_and(|held| held & bit != 0))
}

/// A set of the places of a session's face table, a bit for each: the faces a get's issue asks, those
/// whose legs it takes back, those a column's get waits for the room of. It says nothing of what a
/// face owes: that is the get's column ([`OwedLegs`]), which keeps the places that owe in one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegPlaces<const WORDS: usize>([u64; WORDS]);

impl<const WORDS: usize> LegPlaces<WORDS> {
    /// No place.
    pub const NONE: Self = Self([0; WORDS]);

    /// Put place `at` in the set: whether it was not in it and has a word there.
    pub fn insert(&mut self, at: usize) -> bool {
        set_bit(words_of_mut(&mut self.0), at)
    }

    /// Put each place whose bit `places` sets in the set; a bit past its words is none of its.
    pub fn insert_all(&mut self, places: &[u64]) {
        each_word(&mut self.0, places, |word, more| word | more);
    }

    /// Take each place whose bit `places` sets out of the set.
    fn remove_all(&mut self, places: &[u64]) {
        each_word(&mut self.0, places, |word, gone| word & !gone);
    }

    /// The places of the set that `other` does not hold.
    pub fn less(&self, other: &Self) -> Self {
        let mut left = *self;
        left.remove_all(&other.0);
        left
    }

    /// Whether place `at` is in the set.
    pub fn contains(&self, at: usize) -> bool {
        bit_set(self.words(), at)
    }

    /// The first place of the set from `from` on, `None` past the last: a walk of its places, which
    /// reads its words and none of its width.
    pub fn next_from(&self, from: usize) -> Option<usize> {
        first_bit_from(self.words(), from)
    }

    /// How many places the set holds.
    pub fn len(&self) -> usize {
        self.words()
            .iter()
            .map(|word| word.count_ones() as usize)
            .fold(0, usize::saturating_add)
    }

    /// Whether the set holds no place.
    pub fn is_empty(&self) -> bool {
        self.words().iter().all(|word| *word == 0)
    }

    /// The words of the set, a bit for each place in it.
    pub fn words(&self) -> &[u64] {
        words_of(&self.0)
    }

    /// Whether the set names more than one place (`several`).
    #[inline(always)]
    pub fn names_several(&self) -> bool {
        several(self.words())
    }

    /// Narrow the set to the places `asks` keeps (`narrowed`).
    pub fn narrow(&mut self, first: bool, asks: impl FnMut(usize) -> bool) -> bool {
        narrowed(words_of_mut(&mut self.0), first, asks)
    }
}

impl<const WORDS: usize, const GROUPS: usize> OwedLegs<WORDS, GROUPS> {
    /// No leg owed.
    pub const NONE: Self = Self {
        owed: LegPlaces::NONE,
        groups: [0; GROUPS],
    };

    /// The first place from `from` on whose face owes the get a Final, `None` past the last.
    pub fn next_owed(&self, from: usize) -> Option<usize> {
        self.owed.next_from(from)
    }

    /// The Finals the members of the group at place `at` still owe the get, `0` for a place that
    /// is no group's the get was asked of.
    pub fn group_finals(&self, at: usize) -> u16 {
        let groups = rows_of(&self.groups);
        if !asks_group(groups) || !self.owes(at) {
            return 0;
        }
        finals_of(groups, at)
    }

    /// The words of the column's places, a bit for each place owing.
    pub fn words(&self) -> &[u64] {
        self.owed.words()
    }
}

/// What became of a get's request at one face of an issue whose link did not take it, or whose
/// link's gate answered it: a face has one of these, the last its sends came to ([`LegNotes`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegNote {
    /// Its link has no room for the request, so far or to the end of its wait, or was not asked it
    /// yet, and stands: a refusal of the get's, which its link did not count.
    Full,
    /// Its link refused the request, which is a refusal of the get's.
    Refused,
    /// As [`Self::Refused`], and the link is left as it stands: a stream whose end the write found,
    /// to its receive, which reads what the peer sent before its end; a link that dropped the
    /// request alone, and counted it.
    Left,
    /// Its link ended under the send, which the session passes over.
    Ended,
    /// As [`Self::Ended`], and the link is left as it stands: a stream, to its receive; one that
    /// carries no such request.
    Passed,
    /// Its link took the request and its egress gate refused it: answered at once.
    Answered,
}

impl LegNote {
    /// Its bit in each plane of [`LegNotes`]: whether no link took the request for good, whether
    /// nothing of the leg is the get's refusal, and whether the link stays in the view.
    const fn planes(self) -> [bool; 3] {
        match self {
            Self::Full => [false, false, true],
            Self::Refused => [true, false, false],
            Self::Left => [true, false, true],
            Self::Ended => [true, true, false],
            Self::Passed => [true, true, true],
            Self::Answered => [false, true, false],
        }
    }
}

/// What became of a get's request at each face one issue sent it to: the [`LegNote`] of each, its
/// bits in three planes (`LegNote::planes`), a bit for each place of the engine's face table, `WORDS`
/// words of them. A leg whose
/// link took the request and answered nothing of it is noted nowhere, so an issue every link took
/// writes none of this and folds none of it ([`Self::any`]). A fact of
/// the issue alone, apart from what the get owes ([`OwedLegs`], its row's column), into which it
/// is folded once, in the hold after the write ([`Self::given_back`]). zenoh-pico keeps nothing of
/// the kind: its query goes out in one send to its one transport, refused whole on its error
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_Z_CLEAN_RETURN_IF_ERR(ret, _z_unregister_pending_query(zn, qid));`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegNotes<const WORDS: usize> {
    /// Whether a face was noted, one whose link took the request since among them.
    any: bool,
    lost: [u64; WORDS],
    gone: [u64; WORDS],
    left: [u64; WORDS],
}

impl<const WORDS: usize> LegNotes<WORDS> {
    /// No face noted.
    pub const NONE: Self = Self {
        any: false,
        lost: [0; WORDS],
        gone: [0; WORDS],
        left: [0; WORDS],
    };

    /// Note `note` of the face at place `at`, in the place of what an earlier try of it noted; a
    /// place past the table's is noted nowhere.
    pub fn note(&mut self, note: LegNote, at: usize) {
        self.any = true;
        self.set(note.planes(), at);
    }

    /// The bits `planes` of the face at place `at`.
    fn set(&mut self, planes: [bool; 3], at: usize) {
        let words = [&mut self.lost, &mut self.gone, &mut self.left];
        for (plane, set) in words.into_iter().zip(planes) {
            let write = if set { set_bit } else { clear_bit };
            let _ = write(words_of_mut(plane), at);
        }
    }

    /// Whether any face was noted: where none was, every link the issue sent to took its leg.
    pub const fn any(&self) -> bool {
        self.any
    }

    /// The notes of an issue about to ask the faces whose bits `links` sets one by one:
    /// [`LegNote::Full`] of each, until one of its sends says otherwise.
    pub fn unasked(links: &[u64]) -> Self {
        let mut notes = Self::NONE;
        for (left, links) in words_of_mut(&mut notes.left).iter_mut().zip(links) {
            notes.any |= *links != 0;
            *left = *links;
        }
        notes
    }

    /// The link of the face at place `at` took the request, whatever an earlier try of it noted.
    pub fn took(&mut self, at: usize) {
        self.set([false; 3], at);
    }

    /// What was noted of the face at place `at`, `None` of one whose link took the request.
    pub fn noted(&self, at: usize) -> Option<LegNote> {
        let planes = [&self.lost, &self.gone, &self.left].map(|plane| bit_set(words_of(plane), at));
        match planes {
            [false, false, true] => Some(LegNote::Full),
            [true, false, false] => Some(LegNote::Refused),
            [true, false, true] => Some(LegNote::Left),
            [true, true, false] => Some(LegNote::Ended),
            [true, true, true] => Some(LegNote::Passed),
            [false, true, _] => Some(LegNote::Answered),
            [false, false, false] => None,
        }
    }

    /// Whether the link of the face at place `at` leaves the view for what it made of the request:
    /// it refused it, or ended under it.
    pub fn leaves_view(&self, at: usize) -> bool {
        bit_set(words_of(&self.lost), at) && !bit_set(words_of(&self.left), at)
    }

    /// The places whose bits `plane` sets.
    fn places(plane: &[u64; WORDS]) -> LegPlaces<WORDS> {
        LegPlaces(*plane)
    }

    /// Of `planned`, the legs whose link took the request: those the issue went out on.
    pub fn taken(&self, planned: &LegPlaces<WORDS>) -> LegPlaces<WORDS> {
        planned.less(&Self::places(&self.lost)).less(&self.full())
    }

    /// The places of the faces no refusal is the get's of: passed over, or answered at once.
    pub fn passed(&self) -> LegPlaces<WORDS> {
        Self::places(&self.gone)
    }

    /// The places of the faces whose link has no room for the request and stands
    /// ([`LegNote::Full`]).
    pub fn full(&self) -> LegPlaces<WORDS> {
        Self::places(&self.left).less(&Self::places(&self.lost))
    }

    /// The fold of the issue's notes into what the get owes: of `planned`, the legs its row gives
    /// back once the write is over, each whose link did not take the request and each whose link's
    /// gate answered it at once. The rest it owes a Final of.
    pub fn given_back(&self, planned: &LegPlaces<WORDS>) -> LegPlaces<WORDS> {
        planned.less(&self.taken(planned).less(&self.passed()))
    }
}

/// Whether `words` name more than one place: read off the one word most tables have, as every
/// query of a session with one link reads it.
#[inline(always)]
pub(crate) fn several(words: &[u64]) -> bool {
    match words {
        [word] => word & word.wrapping_sub(1) != 0,
        _ => first_bit_from(words, 0)
            .is_some_and(|at| first_bit_from(words, at.wrapping_add(1)).is_some()),
    }
}

/// Narrow the places `words` names, in place and in their order, by `asks`: to every place it
/// answers `true` of, or, where `first`, to the first such place alone and to none fewer where it
/// answers so of none. Whether one place was chosen so.
pub(crate) fn narrowed(
    words: &mut [u64],
    first: bool,
    mut asks: impl FnMut(usize) -> bool,
) -> bool {
    let mut from = 0;
    while let Some(at) = first_bit_from(words, from) {
        from = at.wrapping_add(1);
        if asks(at) == first {
            if first {
                words.fill(0);
                return set_bit(words, at);
            }
            let _ = clear_bit(words, at);
        }
    }
    false
}

/// Set the bit of place `at` in `owed`: whether it was clear and has a word there.
// Out of line, as are the step and the clear below: each is a body of tens of bytes, and every
// table of faces and of told rows sets, steps and clears through it, so a site keeps a call.
#[inline(never)]
pub(crate) fn set_bit(owed: &mut [u64], at: usize) -> bool {
    match owed_bit(at).and_then(|(word, bit)| Some((owed.get_mut(word)?, bit))) {
        Some((word, bit)) if *word & bit == 0 => {
            *word |= bit;
            true
        }
        _ => false,
    }
}

/// The first place from `from` on whose bit `owed` sets, `None` past its words.
#[inline(never)]
pub(crate) fn first_bit_from(owed: &[u64], from: usize) -> Option<usize> {
    // Every walk of the told rows and of the faces owed steps by this, so it reads no checked
    // arithmetic: a word's index times 64 is a place of a slice no larger than memory, and the
    // shift of the first word takes `from`'s low six bits alone, as `wrapping_shl` masks it.
    let mut word = from.wrapping_shr(u64::BITS.trailing_zeros());
    let mut left = owed.get(word)? & u64::MAX.wrapping_shl(from as u32);
    while left == 0 {
        word = word.wrapping_add(1);
        left = *owed.get(word)?;
    }
    Some(word.wrapping_shl(u64::BITS.trailing_zeros()) | left.trailing_zeros() as usize)
}

/// Clear the bit of place `at` in `owed`: whether it was set.
#[inline(never)]
pub(crate) fn clear_bit(owed: &mut [u64], at: usize) -> bool {
    match owed_bit(at).and_then(|(word, bit)| Some((owed.get_mut(word)?, bit))) {
        Some((word, bit)) if *word & bit != 0 => {
            *word &= !bit;
            true
        }
        _ => false,
    }
}

/// The column of a pending get's row that keeps what its legs still owe it: what the session's
/// tables ask of it, whatever the width of the engine's face table ([`OwedLegs`]).
pub trait LegColumn: Copy + Default + core::fmt::Debug {
    /// Whether the face at place `at` owes the get a Final: a reply or a Final that came from it is
    /// the get's while it does.
    fn owes(&self, at: usize) -> bool;

    /// Whether one of the faces whose bit `links` sets owes the get a Final.
    #[cfg(feature = "reply-loss-marks")]
    fn owes_one_of(&self, links: &[u64]) -> bool {
        let mut from = 0;
        while let Some(at) = first_bit_from(links, from) {
            if self.owes(at) {
                return true;
            }
            from = at.saturating_add(1);
        }
        false
    }

    /// Whether a face but those whose bit `links` sets owes the get a Final.
    #[cfg(feature = "reply-loss-marks")]
    fn owes_but(&self, links: &[u64]) -> bool {
        let mut rest = *self;
        rest.take_links(links);
        !rest.is_empty()
    }

    /// A column of links alone, as wide: it counts no group's Finals, and takes no room for them.
    #[cfg(feature = "reply-loss-marks")]
    type Links: LegColumn;

    /// The column's places as a bit for each that owes, a group's among them.
    #[cfg(feature = "reply-loss-marks")]
    fn links(&self) -> &[u64];

    /// The places the column has.
    const PLACES: usize;

    /// The first place from `from` on of a link whose face owes the get its Final, `None` past the
    /// last: a group's place is passed over.
    fn next_link(&self, from: usize) -> Option<usize>;

    /// Whether no face owes the get anything.
    fn is_empty(&self) -> bool;

    /// Whether the member of the group at place `at` whose records are handed under the tag `sender`
    /// (`crate::driver_loop::InPlaceRecord::sender`) owes the get its Final: `None` for one told apart
    /// from no other, a link's peer, tagged 0, among them.
    #[cfg(feature = "session-multicast")]
    fn member_owes(&self, at: usize, sender: u64) -> Option<bool>;

    /// That member owes the get its Final from now on, or no more: whether it did, as
    /// [`Self::member_owes`] says it. The group's count is not touched.
    #[cfg(feature = "session-multicast")]
    fn set_member(&mut self, at: usize, sender: u64, owes: bool) -> Option<bool>;

    /// The members of the group at place `at` that owe the get are all told: from here on what is lost of each
    /// is kept apart from the others' ([`Self::lose_of`]), where each stands in a row there is a mark for.
    #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
    fn mark_losses(&mut self, at: usize);

    /// A message of the member of the group at place `at` tagged `sender` was lost: whether it is kept as
    /// that one's alone.
    #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
    fn lose_of(&mut self, at: usize, sender: u64) -> bool;

    /// Whether one was since the last reply of that member, which it was not from here on.
    #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
    fn take_loss_of(&mut self, at: usize, sender: u64) -> bool;

    /// What is lost of the members of the group at place `at` is kept apart no more, so that one of any row
    /// may owe the get: whether something was of one of them since its last reply, `None` where nothing was
    /// kept apart.
    #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
    fn end_marks(&mut self, at: usize) -> Option<bool>;

    /// Whether something was lost of a member of any group the get was asked of since that one's last reply,
    /// where it is kept apart.
    #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
    fn lost_some(&self) -> bool;

    /// The member of the group at place `at` tagged `sender` came again since the get was asked: whether
    /// it owes the get its Final, which is noted for the group ([`Self::asks_again`]).
    #[cfg(feature = "session-multicast")]
    fn came_again(&mut self, at: usize, sender: u64) -> bool;

    /// Whether a member of the group at place `at` that owed the get its Final came again since it was
    /// asked, and the group owes it still.
    #[cfg(feature = "session-multicast")]
    fn asks_again(&self, at: usize) -> bool;

    /// The Finals a leg asked of the face at place `at` owes the get, no member of a group set as
    /// owing one yet, `leg` saying what it
    /// owes: `None` for a face that owes one already, a place past the column, a group of no member,
    /// or a group past the column's count of groups, which owe nothing more for it. A get asks the
    /// face of a place once.
    fn owe(&mut self, at: usize, leg: LegOwes) -> Option<u16>;

    /// A Final owed by each place whose bit `links` sets, as [`Self::owe`] owes a link's: what a
    /// get's issue owes in one write once it knows the faces it asks. A bit past the column owes
    /// nothing.
    fn owe_links(&mut self, links: &[u64]);

    /// The legs of the places whose bit `links` sets taken back, what each place still owes, a
    /// group's whole count among it: the legs a get's issue sent to nobody, in one write.
    fn take_links(&mut self, links: &[u64]);

    /// The face at place `at` owes the get one Final less, or with `whole` nothing from now on: a
    /// Final came from it, or it was lost. Whether it owed one. A link's leg clears its bit; a group
    /// member's Final takes one from its group's count, the bit clearing at the last, and a group's
    /// loss its whole count.
    fn end(&mut self, at: usize, whole: bool) -> bool;

    /// The group at place `at` owes the get `most` Finals at the most, none of them ending its leg:
    /// whether it owed more. A link's leg is no group's.
    #[cfg(feature = "session-multicast")]
    fn at_most(&mut self, at: usize, most: u16) -> bool;
}

impl<const WORDS: usize, const GROUPS: usize> LegColumn for OwedLegs<WORDS, GROUPS> {
    fn owes(&self, at: usize) -> bool {
        self.owed.contains(at)
    }

    #[cfg(feature = "reply-loss-marks")]
    type Links = OwedLegs<WORDS, 0>;

    #[cfg(feature = "reply-loss-marks")]
    fn links(&self) -> &[u64] {
        self.words()
    }

    const PLACES: usize = WORDS.saturating_mul(u64::BITS as usize);

    fn next_link(&self, mut from: usize) -> Option<usize> {
        loop {
            let at = self.next_owed(from)?;
            if self.group_finals(at) == 0 {
                return Some(at);
            }
            from = at.saturating_add(1);
        }
    }

    fn is_empty(&self) -> bool {
        self.owed.is_empty()
    }

    #[cfg(feature = "session-multicast")]
    fn member_owes(&self, at: usize, sender: u64) -> Option<bool> {
        let groups = rows_of(&self.groups);
        if is_past_marks(groups, at, sender) {
            return Some(false);
        }
        let bits = groups.get(member_word(groups, at, sender))?;
        Some(bits & member_bit(sender) != 0)
    }

    #[cfg(feature = "session-multicast")]
    fn set_member(&mut self, at: usize, sender: u64, owes: bool) -> Option<bool> {
        let groups = rows_of_mut(&mut self.groups);
        if is_past_marks(groups, at, sender) {
            return Some(false);
        }
        let word = member_word(groups, at, sender);
        let (bits, bit) = (groups.get_mut(word)?, member_bit(sender));
        let owed = *bits & bit != 0;
        *bits = if owes { *bits | bit } else { *bits & !bit };
        Some(owed)
    }

    #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
    fn mark_losses(&mut self, at: usize) {
        let groups = rows_of_mut(&mut self.groups);
        let nth = debt_of(groups, at);
        if upper_bits(groups, nth) == Some(0) {
            if let Some(debt) = groups.get_mut(nth) {
                *debt |= GroupDebt::MARKS;
            }
        }
    }

    #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
    fn lose_of(&mut self, at: usize, sender: u64) -> bool {
        let mark = mark_of(rows_of_mut(&mut self.groups), at, sender);
        mark.map(|(bits, mark)| *bits |= mark).is_some()
    }

    #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
    fn take_loss_of(&mut self, at: usize, sender: u64) -> bool {
        let Some((bits, mark)) = mark_of(rows_of_mut(&mut self.groups), at, sender) else {
            return false;
        };
        let lost = *bits & mark != 0;
        *bits &= !mark;
        lost
    }

    #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
    fn end_marks(&mut self, at: usize) -> Option<bool> {
        let groups = rows_of_mut(&mut self.groups);
        if !marks_at(groups, at) {
            return None;
        }
        let (words, nth) = (groups.len(), debt_of(groups, at));
        let share = share(words, debts(groups));
        let lost = upper_bits(groups, nth).is_some_and(|upper| upper != 0);
        for word in 0..share {
            if let Some(bits) = groups.get_mut(bits_at(words, nth, share, word)) {
                *bits &= !MARKED;
            }
        }
        if let Some(debt) = groups.get_mut(nth) {
            *debt &= !GroupDebt::MARKS;
        }
        Some(lost)
    }

    #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
    fn lost_some(&self) -> bool {
        let groups = rows_of(&self.groups);
        (0..debts(groups)).any(|nth| {
            (groups.get(nth)).is_some_and(|debt| GroupDebt(*debt).marks())
                && upper_bits(groups, nth).is_some_and(|upper| upper != 0)
        })
    }

    #[cfg(feature = "session-multicast")]
    fn came_again(&mut self, at: usize, sender: u64) -> bool {
        if !self.owes(at) || self.member_owes(at, sender) != Some(true) {
            return false;
        }
        let groups = rows_of_mut(&mut self.groups);
        let nth = debt_of(groups, at);
        let Some(debt) = groups.get_mut(nth) else {
            return false;
        };
        *debt |= GroupDebt::AGAIN;
        true
    }

    #[cfg(feature = "session-multicast")]
    fn asks_again(&self, at: usize) -> bool {
        let groups = rows_of(&self.groups);
        self.owes(at)
            && (groups.get(debt_of(groups, at))).is_some_and(|debt| debt & GroupDebt::AGAIN != 0)
    }

    fn owe(&mut self, at: usize, leg: LegOwes) -> Option<u16> {
        match leg {
            LegOwes::Final => self.owed.insert(at).then_some(1),
            LegOwes::Members(0) => None,
            LegOwes::Members(members) => {
                let debt = GroupDebt::of(at, members)?;
                // The debt is held before the bit is set: a debt is its place's once the bit is.
                if self.owes(at)
                    || !hold_group(rows_of_mut(&mut self.groups), self.owed.words(), debt)
                {
                    return None;
                }
                self.owed.insert(at).then_some(members)
            }
        }
    }

    fn owe_links(&mut self, links: &[u64]) {
        self.owed.insert_all(links);
    }

    fn take_links(&mut self, links: &[u64]) {
        self.owed.remove_all(links);
    }

    fn end(&mut self, at: usize, whole: bool) -> bool {
        // Every Final of every get comes through here, so its word is found once, for the test of
        // its bit and the clear.
        let owed = words_of_mut(&mut self.owed.0);
        let Some((held, bit)) = owed_bit(at)
            .and_then(|(word, bit)| Some((owed.get_mut(word)?, bit)))
            .filter(|(held, bit)| **held & bit != 0)
        else {
            return false;
        };
        let groups = rows_of_mut(&mut self.groups);
        if whole || !asks_group(groups) || !group_owes_on(groups, at) {
            *held &= !bit;
        }
        true
    }

    #[cfg(feature = "session-multicast")]
    fn at_most(&mut self, at: usize, most: u16) -> bool {
        let owed = words_of_mut(&mut self.owed.0);
        let groups = rows_of_mut(&mut self.groups);
        let nth = debt_of(groups, at);
        let Some(debt) = (groups.get_mut(nth))
            .filter(|debt| GroupDebt(**debt).finals() > most)
            .filter(|_| bit_set(owed, at))
        else {
            return false;
        };
        *debt = GroupDebt(*debt).owing(most);
        if most == 0 {
            clear_bit(owed, at);
        }
        true
    }
}

/// What one leg of a get owes it: a link's or the session's own queryables' one Final, or one of
/// each of a group's members counted when the get is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegOwes {
    /// One Final.
    Final,
    /// A Final from each of this many members.
    Members(u16),
}

#[cfg(test)]
mod tests;

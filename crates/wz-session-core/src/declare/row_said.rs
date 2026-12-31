// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the row of a peer's declaration states beside its key ([`RowSaid`]), and of it what is known
//! of the declaration by the words of its node ([`Marks`]).

use super::remote::DeclKind;
use crate::wire_id::EntityId;

/// What the words of a declaration's node, and the numbers of its that were not heard, say of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Word {
    /// Its node said it, and nothing it sent since is known to be missing: its end was not said.
    #[default]
    Sure,
    /// The same, its node asked since for it: a whole answer that leaves it out ends it.
    Again,
    /// Something its node sent since is missing, and may have been its end.
    Unsure,
    /// The same, and an ask on its key went out since: a whole answer that leaves it out ends it.
    Asked,
}

/// Which life of its node a declaration was said in, a node's lives being told apart by what its JOINs
/// and its frames say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Life {
    /// The one held, before its last JOIN: of that life for sure.
    #[default]
    Now,
    /// The one held, since its last JOIN.
    SinceJoin,
    /// The one that was held as the last doubt of it came.
    Former,
    /// One before that.
    Before,
}

/// What is known of a peer's declaration beside what it states itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    /// What its node's words say of it.
    pub word: Word,
    /// The life it was said in: one of a life that may be over is never sure.
    pub life: Life,
    /// Whether the program was told it is gone, as its node was silent past its lease, which took
    /// nothing back.
    pub untold: bool,
}

/// Which of the subscribers a token reaches are told a word of it: by what each heard of it before, which
/// the entity id it was declared under says of one that asked for history, and nothing of one that asked
/// for none, which is told what comes as it comes. Every one in a build of no group, where each word of
/// a token is heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Audience {
    /// Whether one that asked for no history is.
    #[cfg(feature = "session-multicast")]
    live: bool,
    /// The last id one that asked for history is told nothing up to, and the last it is told by.
    #[cfg(feature = "session-multicast")]
    after: EntityId,
    #[cfg(feature = "session-multicast")]
    upto: EntityId,
}

impl Audience {
    /// Every one.
    pub const EVERY: Self = Self {
        #[cfg(feature = "session-multicast")]
        live: true,
        #[cfg(feature = "session-multicast")]
        after: 0,
        #[cfg(feature = "session-multicast")]
        upto: EntityId::MAX,
    };

    /// Whether the subscriber declared under `id` is told, which asked for `history` or did not.
    pub const fn hears(self, id: EntityId, history: bool) -> bool {
        #[cfg(feature = "session-multicast")]
        {
            if history {
                self.after < id && id <= self.upto
            } else {
                self.live
            }
        }
        #[cfg(not(feature = "session-multicast"))]
        {
            let _ = (id, history);
            true
        }
    }
}

#[cfg(feature = "session-multicast")]
impl Audience {
    /// Those that hold a token there that is unsure since the id `given`. Where the row keeps no more
    /// than the last id it has room for, every one, as who came since it is not told apart.
    const fn told_until(given: EntityId) -> Self {
        Self {
            upto: if given == LAST_GIVEN {
                EntityId::MAX
            } else {
                given
            },
            ..Self::EVERY
        }
    }

    /// Those that asked for history since the id `given`.
    pub(super) const fn since(given: EntityId) -> Self {
        Self {
            live: false,
            after: Self::told_until(given).upto,
            upto: EntityId::MAX,
        }
    }
}

/// How many codes of [`Marks`] say no ask of a key: those an entity's row holds.
const UNASKED_CODES: u32 = 12;

/// How many codes of [`Marks`] say no ask of one that is not sure: those an entity's row holds, in the four
/// bits it has for them. The ones from [`UNASKED_CODES`] on are of [`Word::Again`].
const ENTITY_CODES: u32 = 16;

/// How many codes there are.
const CODES: u32 = 24;

impl Marks {
    /// These, by a number below [`CODES`].
    const fn code(self) -> u32 {
        let life = self.life as u32;
        let untold = self.untold as u32;
        match self.word {
            Word::Again if !self.former() => UNASKED_CODES | untold << 1 | life,
            Word::Asked => ENTITY_CODES | untold << 2 | life,
            word => {
                // One of a life that may be over is unsure whatever it says.
                let at = if self.former() {
                    life ^ 6
                } else {
                    life << 1 | !matches!(word, Word::Sure) as u32
                };
                if self.untold {
                    at.wrapping_add(6)
                } else {
                    at
                }
            }
        }
    }

    /// Those `code` says.
    const fn of(code: u32) -> Self {
        const fn life(at: u32) -> Life {
            match at {
                0 => Life::Now,
                1 => Life::SinceJoin,
                2 => Life::Former,
                _ => Life::Before,
            }
        }
        if code >= ENTITY_CODES {
            return Self {
                word: Word::Asked,
                life: life(code & 3),
                untold: code & 4 != 0,
            };
        }
        if code >= UNASKED_CODES {
            return Self {
                word: Word::Again,
                life: life(code & 1),
                untold: code & 2 != 0,
            };
        }
        let at = code % 6;
        let (sure, at) = if at < 4 {
            (at & 1 == 0, at >> 1)
        } else {
            (false, at ^ 6)
        };
        Self {
            word: if sure { Word::Sure } else { Word::Unsure },
            life: life(at),
            untold: code >= 6,
        }
    }

    /// Whether the declaration's node said it last, and nothing it sent since is missing.
    pub const fn sure(self) -> bool {
        matches!(self.word, Word::Sure | Word::Again)
    }

    /// Whether it was said in a life that may be over.
    pub const fn former(self) -> bool {
        matches!(self.life, Life::Former | Life::Before)
    }

    /// Its node may have said it in the life before the one held, which it was not heard to say it in.
    #[cfg(feature = "session-multicast")]
    pub const FORMER: Self = Self {
        word: Word::Unsure,
        life: Life::Former,
        untold: false,
    };

    /// Its node says it: the member of a group (`member`) in the life held, since its last JOIN.
    pub const fn said(member: bool) -> Self {
        Self {
            word: Word::Sure,
            life: if member { Life::SinceJoin } else { Life::Now },
            untold: false,
        }
    }

    /// Something its node sent is missing.
    pub const fn unsure(self) -> Self {
        Self {
            word: Word::Unsure,
            ..self
        }
    }

    /// An ask went out, on its key or on none that meets it: what an answer to one before says of it is
    /// no answer to this one. One that is sure stays so, and is what its node says still stands: a whole
    /// answer to this one says it again.
    pub const fn asked(self, on_its_key: bool) -> Self {
        let word = match (self.sure(), on_its_key) {
            (false, true) => Word::Asked,
            (false, false) => Word::Unsure,
            (true, true) => Word::Again,
            (true, false) => Word::Sure,
        };
        Self { word, ..self }
    }

    /// The one peer of a link was asked for all it declares, as the link may have lost a word, or the
    /// ask came to no answer, which leaves what it declared as it was read before.
    pub const fn asked_again(self, asked: bool) -> Self {
        let word = match (self.word, asked) {
            (Word::Sure, true) => Word::Again,
            (Word::Again | Word::Unsure, false) => Word::Sure,
            (word, _) => word,
        };
        Self { word, ..self }
    }

    /// Its node named the declaration, one of `kind`, by a word nothing more was read of: no answer
    /// leaves it out. Who is told of a token again is read off its key, which was not.
    pub fn named(self, kind: DeclKind) -> Self {
        let word = match self.word {
            Word::Again => Word::Sure,
            Word::Asked if kind == DeclKind::Token => Word::Unsure,
            Word::Unsure | Word::Asked if kind != DeclKind::Token && !self.former() => Word::Sure,
            word => word,
        };
        Self { word, ..self }
    }

    /// Its node may be in another life than the one it was held in: said in that one, or, where the
    /// doubt is of a life none of it was said in (`again`), in the one it was.
    pub const fn doubted(self, again: bool) -> Self {
        let life = match self.life {
            Life::Now | Life::SinceJoin => Life::Former,
            Life::Former if !again => Life::Before,
            life => life,
        };
        Self {
            word: Word::Unsure,
            life,
            ..self
        }
    }

    /// The life the last doubt was of goes on.
    pub const fn kept(self) -> Self {
        let life = match self.life {
            Life::Former => Life::Now,
            life => life,
        };
        Self { life, ..self }
    }

    /// The life held said a JOIN: what was said before it is of that life.
    pub const fn settled(self) -> Self {
        let life = match self.life {
            Life::SinceJoin => Life::Now,
            life => life,
        };
        Self { life, ..self }
    }

    /// The same, told gone or told there again.
    pub const fn told(self, told: bool) -> Self {
        Self {
            untold: !told,
            ..self
        }
    }
}

/// What the row of a peer's declaration states beside its key, by its kind, in one room.
///
/// Of a token: the last entity id the session had handed out as the token was bound or, of one that is
/// unsure, as it came to be so ([`Self::given`]), with its [`Marks`]: the code of these times
/// [`GIVEN_IDS`], and the id.
///
/// Of a subscriber or a queryable: whether the peer declared it `complete`, which only a queryable
/// states, in the lowest bit; how its key met the session's write filters ([`Met`]), in the twelve bits
/// past it and the low fourteen of the second half; whether the peer said it in answer to an Interest
/// alone ([`Self::answers`]), in the top bit of the first half; and its marks, in the two bits left in
/// each half.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowSaid([u16; 2]);

/// How many ids a token's row tells apart.
const GIVEN_IDS: u32 = u32::MAX / CODES;

/// The greatest entity id a token's row keeps.
pub(super) const LAST_GIVEN: EntityId = GIVEN_IDS - 1;

/// However late a session starts to count, a row keeps the ids it hands out for as long as this many.
const _: () = assert!(
    LAST_GIVEN - crate::wire_id::RequestNames::LAST_START >= 1 << 25,
    "a token's row keeps the ids a session hands out"
);

/// The mark of an entity's row said in answer to an Interest alone, in the first half of its room.
const ANSWERS: u16 = 1 << 15;

/// The bits of the first half of an entity's row [`Met`] takes.
const WHICH: u16 = 0x1ffe;

/// The bits of the second half of an entity's row [`Met`] takes.
const READ_AT: u16 = 0x3fff;

/// Where the lower two bits of the code of an entity's marks lie in the first half of its room.
const LOW_MARKS: u32 = 13;

/// Where the upper two lie in the second.
const HIGH_MARKS: u32 = 14;

/// How many times the session's write filters were declared or undeclared: what a row's answer
/// against them is kept under ([`Met`]). The count stops at its ceiling, under which no answer is
/// kept, so one count never stands for two sets of filters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FilterMoves(u16);

impl FilterMoves {
    /// Filters whose moves are not counted, or no longer: every key is read against them.
    pub const UNCOUNTED: Self = Self(READ_AT);

    /// One filter more or less.
    pub fn moved(&mut self) {
        if *self != Self::UNCOUNTED {
            self.0 = self.0.saturating_add(1);
        }
    }
}

/// Which of the session's write filters the key of a peer's declaration met: none, one alone, told
/// by how many filters stand before it in their table's order, or some that are not told apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Meeting(u16);

impl Meeting {
    /// It met no filter.
    pub const NONE: Self = Self(0);
    /// It met a filter, and which one is not told.
    pub const SOME: Self = Self(1);

    /// It met the filter that `nth` others stand before, and no other: [`Self::SOME`] past the room
    /// a row keeps it in.
    pub fn alone(nth: usize) -> Self {
        let at = u16::try_from(nth).ok().and_then(|nth| nth.checked_add(2));
        at.filter(|at| *at <= WHICH >> 1).map_or(Self::SOME, Self)
    }

    /// Whether it met a filter.
    pub const fn met(self) -> bool {
        self.0 != 0
    }

    /// How many filters stand before the one it met alone.
    pub fn nth(self) -> Option<usize> {
        self.0.checked_sub(2).map(usize::from)
    }
}

/// Which of the session's write filters the key of a peer's declaration met, as its declaration read
/// it ([`Meeting`], past the lowest bit, which is left to the row), with the moves of the filters it was
/// read after ([`FilterMoves`]), from one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Met([u16; 2]);

impl Met {
    /// No answer kept: the row's key was read against no filter, or after uncounted moves.
    pub const UNREAD: Self = Self([0, 0]);

    /// `met`, read after `at` moves.
    pub fn read(at: FilterMoves, met: Meeting) -> Self {
        if at == FilterMoves::UNCOUNTED {
            return Self::UNREAD;
        }
        Self([met.0 << 1, at.0.saturating_add(1)])
    }

    /// The answer kept, where it was read after `at` moves and is still the one.
    pub fn under(self, at: FilterMoves) -> Option<Meeting> {
        let [met, read_at] = self.0;
        (read_at == at.0.saturating_add(1)).then_some(Meeting(met >> 1))
    }
}

impl RowSaid {
    /// Of a subscriber or a queryable.
    pub fn entity(complete: bool, met: Met) -> Self {
        let Met([which, read_at]) = met;
        Self([which | u16::from(complete), read_at])
    }

    /// Of a token bound after `given`, the last entity id handed out: a liveliness subscriber of a
    /// later id finds the token standing, and one of that id or an earlier one is told it as news.
    /// An id past the room is kept as the last one in it.
    pub fn token(given: EntityId) -> Self {
        Self::of_word(given.min(LAST_GIVEN))
    }

    fn of_word(word: u32) -> Self {
        let [a, b, c, d] = word.to_le_bytes();
        Self([u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])])
    }

    fn word(self) -> u32 {
        let ([a, b], [c, d]) = (self.0[0].to_le_bytes(), self.0[1].to_le_bytes());
        u32::from_le_bytes([a, b, c, d])
    }

    /// Of a token its node took back by its word over another link of it, which every row it reaches
    /// was told then: this link's row says nothing more, and stands only until the same word, or the
    /// link's end, lets go of it. No room of any marks and any id.
    pub const TAKEN_BACK: Self = Self([u16::MAX; 2]);

    /// Whether the token's node took it back over another link of it ([`Self::TAKEN_BACK`]).
    pub fn taken_back(self) -> bool {
        self == Self::TAKEN_BACK
    }

    /// What is known of the declaration, one of `kind`.
    // Out of line in a build whose rows say more than one mark: whoever reads one has them all read.
    #[cfg_attr(feature = "session-multicast", inline(never))]
    pub fn marks(self, kind: DeclKind) -> Marks {
        Marks::of(match kind {
            DeclKind::Token => self.word() / GIVEN_IDS,
            _ => u32::from(self.0[0] >> LOW_MARKS & 3 | (self.0[1] >> HIGH_MARKS) << 2),
        })
    }

    /// The same declaration of `kind`, of which `marks` is known. A token taken back over another link
    /// carries none: its row stands for its own word alone. Of a subscriber or a queryable that is not
    /// sure no ask is told apart, as each is on it.
    #[cfg_attr(feature = "session-multicast", inline(never))]
    pub fn marked(self, kind: DeclKind, marks: Marks) -> Self {
        if kind == DeclKind::Token {
            if self.taken_back() {
                return self;
            }
            // Below `CODES` times `GIVEN_IDS`, which a `u32` holds.
            let at = marks.code().wrapping_mul(GIVEN_IDS);
            return Self::of_word(at.wrapping_add(self.given()));
        }
        let word = match marks.word {
            Word::Asked => Word::Unsure,
            word => word,
        };
        // Below `ENTITY_CODES`, in four bits.
        let code = Marks { word, ..marks }.code() as u16;
        Self([
            self.0[0] & !(3 << LOW_MARKS) | (code & 3) << LOW_MARKS,
            self.0[1] & READ_AT | (code >> 2) << HIGH_MARKS,
        ])
    }

    /// The same of `kind`, what is known of it made `change` of, and of a token that comes to be unsure
    /// by it the room of [`Self::given`] now `given`: who finds it standing by the ids up to that one was
    /// told it, or is to be, and who comes later is told nothing of one that may be over.
    pub fn changed(
        self,
        kind: DeclKind,
        given: EntityId,
        change: impl FnOnce(Marks) -> Marks,
    ) -> Self {
        let marks = self.marks(kind);
        let now = change(marks);
        let said = if kind == DeclKind::Token && marks.sure() && !now.sure() && !self.taken_back() {
            Self::token(given)
        } else {
            self
        };
        said.marked(kind, now)
    }

    /// Who is told that the token is over: those that hold it there, and `None` for one told gone before.
    pub fn over(self) -> Option<Audience> {
        if self.is_gone() {
            return None;
        }
        #[cfg(feature = "session-multicast")]
        let told = self.holders();
        #[cfg(not(feature = "session-multicast"))]
        let told = Audience::EVERY;
        Some(told)
    }

    /// Whether the declaration, one of `kind`, was told gone as its node was silent, and may be there
    /// again by no more than the next word of it.
    pub fn untold(self, kind: DeclKind) -> bool {
        self.marks(kind).untold
    }

    /// Whether the peer is held to declare it, one of `kind`, by its own word.
    pub fn known(self, kind: DeclKind) -> bool {
        let marks = self.marks(kind);
        marks.sure() && !marks.untold && !(kind == DeclKind::Token && self.taken_back())
    }

    /// Whether the token was told gone, whichever way: its row stands for none the program holds alive.
    pub fn is_gone(self) -> bool {
        self.taken_back() || self.marks(DeclKind::Token).untold
    }

    /// Whether a walk of what the session knows, made for a reader that took the entity id after
    /// `given`, reads the token: one that stands and is news to none such a reader is told by. One that is
    /// unsure is read for those that came before it was alone: they were told it, or are to be, and what
    /// is told a later one is what is known to stand.
    pub fn stands(self, given: EntityId) -> bool {
        if self.is_gone() {
            return false;
        }
        if self.marks(DeclKind::Token).sure() {
            self.given() <= given
        } else {
            self.given() > given
        }
    }

    /// Whether the peer was asked for the declaration, one of `kind`, since it last said it, or what it
    /// sent since is missing.
    pub fn unheard(self, kind: DeclKind) -> bool {
        !(kind == DeclKind::Token && self.taken_back()) && self.marks(kind).word != Word::Sure
    }

    /// Whether the peer declared the subscriber or the queryable `complete`.
    pub fn complete(self) -> bool {
        self.0[0] & 1 != 0
    }

    /// How the key of the subscriber or the queryable met the session's write filters.
    pub fn met(self) -> Met {
        Met([self.0[0] & WHICH, self.0[1] & READ_AT])
    }

    /// The same subscriber or queryable, said in answer to an Interest alone.
    pub fn in_answer(self) -> Self {
        Self([self.0[0] | ANSWERS, self.0[1]])
    }

    /// Whether the peer said the subscriber or the queryable in answer to an Interest of the
    /// session's and not unasked: it retracts it no more once that Interest ended, as zenoh's peer
    /// lets go of what it answered one with
    /// (`zenoh/src/net/routing/dispatcher/local_resources.rs` @
    /// `pub(crate) fn remove_simple_resource_interest(&mut self, simple_interest: InterestId) {`).
    pub fn answers(self) -> bool {
        self.0[0] & ANSWERS != 0
    }

    /// The last entity id handed out as the token was bound, or came to be unsure.
    pub fn given(self) -> EntityId {
        self.word() % GIVEN_IDS
    }
}

/// What a group's node does to a token beside its words of it.
#[cfg(feature = "session-multicast")]
impl RowSaid {
    /// The same token, said again by its node, a group's `member` or not, after `given`, the last entity
    /// id handed out, and who is told so: every one where it was told gone, and, where it was unsure,
    /// those that asked for history since it was, of which none was told it. One of those whose history is
    /// being read yet may be told it twice, by the row as well: the row, whose one id says no more
    /// who was told, is read by every history from here on, as one that came before it and did not
    /// read it yet would else hear nothing of it.
    pub fn said_again(self, given: EntityId, member: bool) -> (Self, Option<Audience>) {
        let kind = DeclKind::Token;
        if self.taken_back() {
            return (self, None);
        }
        let (marks, now) = (self.marks(kind), Marks::said(member));
        if marks.untold {
            return (Self::token(given).marked(kind, now), Some(Audience::EVERY));
        }
        if marks.sure() {
            return (self.marked(kind, now), None);
        }
        let since = Audience::since(self.given());
        (Self::token(0).marked(kind, now), Some(since))
    }

    /// The same token, told gone as its node is silent past its lease, or there again (`there`) as the
    /// node is heard again in the life it said it in, after `given`, the last entity id handed out; and
    /// who is told so: those that were told it stands. `None` where that is what was told last.
    pub fn told(self, given: EntityId, there: bool) -> Option<(Self, Audience)> {
        let kind = DeclKind::Token;
        let marks = self.marks(kind);
        if self.taken_back() || marks.untold != there {
            return None;
        }
        let said = if there && marks.sure() {
            Self::token(given)
        } else {
            self
        };
        Some((said.marked(kind, marks.told(there)), self.holders()))
    }

    /// Those a token of these marks was told to, were it told there.
    fn holders(self) -> Audience {
        if self.marks(DeclKind::Token).sure() {
            Audience::EVERY
        } else {
            Audience::told_until(self.given())
        }
    }

    /// The same token, unsure, that those hold by from here on who were told `other` there, another on its
    /// key that is over now, `given` the last entity id handed out: they are told of the key by no word
    /// of `other`. `None` where it was told to each of them.
    pub fn told_for(self, other: Audience, given: EntityId) -> Option<Self> {
        let marks = self.marks(DeclKind::Token);
        let upto = other.upto.min(given).min(LAST_GIVEN);
        let widens = !self.is_gone() && !marks.sure() && self.given() < upto;
        widens.then(|| Self::token(upto).marked(DeclKind::Token, marks))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// Every mark there is, as a code says it.
    fn every_mark() -> Vec<Marks> {
        (0..CODES).map(Marks::of).collect()
    }

    /// Each code says marks of its own, that are said by it; one of a life that may be over is never
    /// sure. Turned red by two marks under one code (`Marks::code`).
    #[test]
    fn each_mark_has_a_code_of_its_own() {
        for (code, marks) in (0..CODES).zip(every_mark()) {
            assert_eq!(marks.code(), code, "{marks:?}");
            assert!(!(marks.former() && marks.sure()), "{marks:?}");
            assert_eq!(
                code < UNASKED_CODES,
                matches!(marks.word, Word::Sure | Word::Unsure)
            );
        }
        let former = Marks {
            life: Life::Former,
            ..Marks::default()
        };
        assert!(!Marks::of(former.code()).sure());
    }

    /// A token's row keeps the last id its session handed out, wherever the session counts from and
    /// for a long count after: one kept short is of a token a subscriber declared before it is told
    /// twice, as news and as history. Turned red by a room the marks leave too narrow
    /// (`GIVEN_IDS`), or by a start that leaves the count no room (`RequestNames::entities_from`).
    #[test]
    fn a_tokens_row_keeps_each_id_a_session_counts_to() {
        use crate::wire_id::RequestNames;
        for drawn in (0..64).map(|part| part << 26) {
            let from = RequestNames::entities_from(&[1; 4], drawn);
            for given in [from, from + 1, from + (1 << 25)] {
                assert_eq!(RowSaid::token(given).given(), given, "from {from:#x}");
            }
        }
    }

    /// What a row states beside its key is read back as its kind wrote it, in the room an entity's
    /// two facts take: a token's id across both halves, a queryable's completeness and answer each
    /// from its own. Turned red by a half read for the other, or a room as wide as an id beside the
    /// two facts.
    #[test]
    fn a_row_states_what_its_kind_does_in_one_room() {
        for given in [0, 1, 0xffff, 0x0001_0000, LAST_GIVEN] {
            assert_eq!(RowSaid::token(given).given(), given);
        }
        for past in [LAST_GIVEN + 1, 0x8001_0002, u32::MAX] {
            assert_eq!(RowSaid::token(past).given(), LAST_GIVEN);
        }
        let mets = [Meeting::SOME, Meeting::alone(0), Meeting::alone(usize::MAX)]
            .map(|met| Met::read(FilterMoves::default(), met));
        assert_ne!(mets[0], Met::UNREAD, "CONTROL: an answer to keep");
        for complete in [true, false] {
            for met in mets.into_iter().chain([Met::UNREAD]) {
                let said = RowSaid::entity(complete, met);
                assert_eq!((said.complete(), said.met()), (complete, met));
            }
        }
        assert_eq!(size_of::<RowSaid>(), size_of::<EntityId>());
    }

    /// Each mark is read back off the row that carries it, and what the row states beside it stays: the
    /// id of a token up to the last there is room for, and of an entity its completeness, the filter it
    /// met up to the last told apart, the last count of their moves, and the answer it was said in. A
    /// token taken back over another link carries none. Turned red by a mark in a bit one of those
    /// reaches (`LOW_MARKS`, `HIGH_MARKS`, `GIVEN_IDS`).
    #[test]
    fn a_mark_changes_nothing_else_a_row_states() {
        let token = DeclKind::Token;
        for marks in every_mark() {
            for given in [0, 7, LAST_GIVEN] {
                let said = RowSaid::token(given).marked(token, marks);
                assert_eq!((said.given(), said.marks(token)), (given, marks));
                assert!(!said.taken_back(), "{marks:?}");
                assert_eq!(said.is_gone(), marks.untold);
            }
            assert_eq!(
                RowSaid::TAKEN_BACK.marked(token, marks),
                RowSaid::TAKEN_BACK
            );
        }
        assert!(RowSaid::TAKEN_BACK.is_gone());
        assert!(!RowSaid::TAKEN_BACK.unheard(token));

        let mut last = FilterMoves::default();
        while last != FilterMoves::UNCOUNTED {
            last.moved();
        }
        let last = FilterMoves(last.0 - 1);
        let nth = usize::from(WHICH >> 1) - 2;
        assert_eq!(Meeting::alone(nth).nth(), Some(nth), "CONTROL: told apart");
        for kind in [DeclKind::Subscriber, DeclKind::Queryable] {
            for marks in every_mark() {
                for (complete, answers) in [(true, true), (true, false), (false, true)] {
                    let met = Met::read(last, Meeting::alone(nth));
                    let said = RowSaid::entity(complete, met);
                    let said = if answers { said.in_answer() } else { said };
                    let said = said.marked(kind, marks);
                    assert_eq!(
                        (said.complete(), said.answers(), said.met().under(last)),
                        (complete, answers, Some(Meeting::alone(nth)))
                    );
                    // Each ask is on every one of them.
                    let read = said.marks(kind);
                    let word = match marks.word {
                        Word::Asked => Word::Unsure,
                        word => word,
                    };
                    assert_eq!(read, Marks { word, ..marks });
                    assert_eq!(said.unheard(kind), word != Word::Sure);
                }
            }
        }
    }

    /// A row keeps which filter its key met alone by how many stand before it, up to the last its
    /// room tells, past which it keeps that one was met. Turned red by a count read back one off, or
    /// by one past the room kept as another's.
    #[test]
    fn a_row_keeps_which_filter_its_key_met_alone() {
        let at = FilterMoves::default();
        let kept = |met| Met::read(at, met).under(at).expect("read under this count");
        let last = usize::from(WHICH >> 1) - 2;
        for nth in [0, 1, 2, last] {
            let met = kept(Meeting::alone(nth));
            assert_eq!((met.met(), met.nth()), (true, Some(nth)));
        }
        for met in [Meeting::SOME, Meeting::alone(last + 1)] {
            assert_eq!((kept(met).met(), kept(met).nth()), (true, None));
        }
        let none = kept(Meeting::NONE);
        assert_eq!((none.met(), none.nth()), (false, None), "CONTROL");
    }

    /// The count of the filters' moves stops at its ceiling, where no answer is kept, and an
    /// answer is kept under the count it was read after alone. Turned red by a count that goes
    /// round, or by a `Met` read under another count.
    #[test]
    fn the_filters_moves_stop_where_no_answer_is_kept() {
        let mut at = FilterMoves::default();
        let one = Meeting::alone(0);
        assert_eq!(Met::read(at, Meeting::NONE).under(at), Some(Meeting::NONE));
        assert_eq!(Met::UNREAD.under(at), None, "no row of zero bytes answers");
        for _ in 0..u16::MAX {
            let before = at;
            at.moved();
            assert_eq!(Met::read(before, one).under(at), None);
            if before == FilterMoves::UNCOUNTED {
                assert_eq!(at, before, "stopped");
                assert_eq!(Met::read(at, one), Met::UNREAD);
            }
        }
        assert_eq!(
            at,
            FilterMoves::UNCOUNTED,
            "CONTROL: the ceiling was reached"
        );
    }

    /// What each event of a node makes of a line of its, over every mark: the life it is of, whether an
    /// answer that leaves it out ends it, and that none but a word of the node makes it sure. Turned red
    /// by a doubt that leaves a line sure, an ask that makes one unsure, or a later ask that leaves one
    /// to the answer of an earlier (`Marks::asked`).
    #[test]
    fn a_line_goes_through_what_its_node_does() {
        for marks in every_mark() {
            let as_it_was = (marks.life, marks.untold);
            let of = |marks: Marks| (marks.life, marks.untold);
            assert_eq!(
                marks.unsure(),
                Marks {
                    word: Word::Unsure,
                    ..marks
                }
            );
            for on in [true, false] {
                let asked = marks.asked(on);
                assert_eq!(of(asked), as_it_was);
                assert_eq!(asked.sure(), marks.sure());
                assert_eq!(matches!(asked.word, Word::Asked | Word::Again), on);
                let again = marks.asked_again(on);
                assert_eq!(of(again), as_it_was);
                assert_eq!(
                    again.asked_again(false).word,
                    match marks.word {
                        Word::Asked => Word::Asked,
                        _ => Word::Sure,
                    }
                );
            }
            let token = marks.named(DeclKind::Token);
            assert_ne!(token.word, Word::Asked);
            assert_eq!(token.sure(), marks.sure());
            assert_eq!(marks.named(DeclKind::Subscriber).sure(), !marks.former());
            for again in [true, false] {
                let doubted = marks.doubted(again);
                assert!(doubted.former() && doubted.word == Word::Unsure);
                assert_eq!(doubted.untold, marks.untold);
                let life = match marks.life {
                    Life::Now | Life::SinceJoin => Life::Former,
                    Life::Former if again => Life::Former,
                    Life::Former | Life::Before => Life::Before,
                };
                assert_eq!(doubted.life, life);
            }
            assert_eq!(marks.kept().former(), marks.life == Life::Before);
            assert_eq!(marks.kept().word, marks.word);
            assert_ne!(marks.settled().life, Life::SinceJoin);
            assert_eq!(marks.settled().former(), marks.former());
            for told in [true, false] {
                assert_eq!(
                    marks.told(told),
                    Marks {
                        untold: !told,
                        ..marks
                    }
                );
            }
        }
        for member in [true, false] {
            let said = Marks::said(member);
            assert!(said.sure() && !said.untold);
            assert_eq!(said.life == Life::SinceJoin, member);
        }
    }

    /// A walk made for a subscriber reads the tokens that stood before it, one that is unsure only where
    /// the subscriber was there as it came to be so, and none told gone. Turned red by a walk that tells
    /// one that may be over to a subscriber that came since (`RowSaid::stands`), or by a second doubt
    /// that moves the row's id on (`RowSaid::changed`).
    #[test]
    fn a_token_that_may_be_over_is_read_by_none_that_came_since() {
        let kind = DeclKind::Token;
        let sure = RowSaid::token(5);
        assert_eq!(
            [4, 5, 9].map(|given| sure.stands(given)),
            [false, true, true]
        );
        let unsure = sure.changed(kind, 7, Marks::unsure);
        assert_eq!(unsure.given(), 7);
        let read = [5, 6, 7, 9, EntityId::MAX].map(|given| unsure.stands(given));
        assert_eq!(read, [true, true, false, false, false]);
        for change in [Marks::unsure, |marks: Marks| marks.asked(true), Marks::kept] {
            let again = unsure.changed(kind, 9, change);
            assert_eq!(again.given(), 7, "as it came to be so");
            assert!(!again.stands(EntityId::MAX));
        }
        for asks in [
            |marks: Marks| marks.asked_again(true),
            |marks: Marks| marks.asked(true),
        ] {
            let asked = sure.changed(kind, 7, asks);
            assert!(
                asked.stands(5) && asked.stands(9),
                "CONTROL: nothing of it is known to be missing"
            );
            assert!(asked.unheard(kind));
        }
        for gone in [
            sure.changed(kind, 7, |marks| marks.told(false)),
            unsure.changed(kind, 7, |marks| marks.told(false)),
            RowSaid::TAKEN_BACK,
            RowSaid::TAKEN_BACK.changed(kind, 7, Marks::unsure),
        ] {
            assert!([0, 5, 6, 9, EntityId::MAX]
                .iter()
                .all(|given| !gone.stands(*given)));
        }
    }
    /// Who is told of a token that its node says again, that is told gone and there again, and that is over:
    /// each subscriber once for each move of what it holds, over every mark and a subscriber on each side
    /// of the id the row keeps, one that asked for history and one that did not. The CONTROL is one that is
    /// sure, said again to none. Turned red by a word of an unsure token that leaves out who came since
    /// (`RowSaid::said_again`), or an end told to one it was not told to (`RowSaid::over`).
    #[cfg(feature = "session-multicast")]
    #[test]
    fn a_word_of_a_token_is_told_to_those_it_is_news_to() {
        let kind = DeclKind::Token;
        let hears = |to: Option<Audience>| {
            [(7, true), (8, true), (7, false), (8, false)]
                .map(|(id, history)| to.is_some_and(|to| to.hears(id, history)))
        };
        let (none, every, held, since) = (
            [false; 4],
            [true; 4],
            [true, false, true, true],
            [false, true, false, false],
        );
        for marks in every_mark() {
            let said = RowSaid::token(7).marked(kind, marks);
            let told = if marks.sure() { every } else { held };
            for member in [true, false] {
                let (now, to) = said.said_again(9, member);
                assert_eq!(now.marks(kind), Marks::said(member));
                let (to_whom, given) = match (marks.untold, marks.sure()) {
                    (true, _) => (every, 9),
                    (false, true) => (none, 7),
                    (false, false) => (since, 0),
                };
                assert_eq!((hears(to), now.given()), (to_whom, given), "{marks:?}");
            }
            for there in [true, false] {
                let turned = said.told(9, there);
                assert_eq!(turned.is_some(), marks.untold == there, "{marks:?}");
                if let Some((now, to)) = turned {
                    assert_eq!(hears(Some(to)), told, "{marks:?}");
                    assert_eq!(now.marks(kind), marks.told(there));
                    let moved = there && marks.sure();
                    assert_eq!(now.given(), if moved { 9 } else { 7 });
                }
            }
            let over = if marks.untold { none } else { told };
            assert_eq!(hears(said.over()), over, "{marks:?}");
        }
        let back = RowSaid::TAKEN_BACK;
        assert_eq!(back.said_again(9, true), (back, None));
        assert_eq!(
            (back.told(9, true), back.told(9, false), back.over()),
            (None, None, None)
        );
        let past = RowSaid::token(LAST_GIVEN).changed(kind, EntityId::MAX, Marks::unsure);
        assert_eq!(
            past.over(),
            Some(Audience::EVERY),
            "who came since is not told apart"
        );
    }

    /// Of two tokens on one key, the one that is left, unsure, is held by whoever held the one that is over:
    /// told to those after the id it keeps, as one that is sure was, and no further than the other was.
    /// Turned red by an id that goes back, or that says a later subscriber was told
    /// (`RowSaid::told_for`).
    #[cfg(feature = "session-multicast")]
    #[test]
    fn a_token_left_on_a_key_is_held_by_those_the_other_told() {
        let kind = DeclKind::Token;
        let unsure = |given| RowSaid::token(3).changed(kind, given, Marks::unsure);
        let left = |said: RowSaid, other: RowSaid| {
            let over = other.over().expect("told there");
            said.told_for(over, 9).map(RowSaid::given)
        };
        assert_eq!(left(unsure(5), RowSaid::token(3)), Some(9));
        assert_eq!(left(unsure(5), unsure(7)), Some(7));
        assert_eq!(left(unsure(5), unsure(5)), None);
        assert_eq!(left(unsure(5), unsure(4)), None);
        assert_eq!(
            left(RowSaid::token(3), RowSaid::token(3)),
            None,
            "it told each"
        );
        let gone = unsure(5).marked(kind, Marks::default().unsure().told(false));
        assert_eq!(left(gone, RowSaid::token(3)), None);
        assert_eq!(left(RowSaid::TAKEN_BACK, RowSaid::token(3)), None);
        let widened = unsure(5).told_for(Audience::EVERY, 9).expect("widened");
        assert_eq!(widened.marks(kind), unsure(5).marks(kind));
    }
}

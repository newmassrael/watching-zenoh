// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What each peer has shown of the list of keys this node names keys by: the peer of a link
//! (`shared-key-ids`), and each member of a group (`group-key-form`). What is sent to a peer and how
//! what it sends is read both ask this one word of it ([`PeerList`]), and from the words of a group's
//! members it follows whether the group is named keys by their numbers (`GroupNaming`).
//!
//! A number of the list is read by a node that holds the list and by no other: a zenoh-pico that
//! hears one it was not told leaves its group. So the group is named a key by its number only while
//! every member that stands has shown that it holds the list, and in full, which every node reads,
//! at any other time. The peer of a link that has shown nothing is declared an entry ahead of its
//! first use, and is named every key in full where the link may lose that declaration.
//!
//! # What shows it
//!
//! - The JOIN of a member that says a list, and the Init of a link's peer, says which: this node's,
//!   or another.
//! - A peer that says none and names a key by a number it was not heard to declare holds the list,
//!   where all it had said before was heard: a peer that holds none declares each number ahead of
//!   its first use, on the same channel. A number missing there is a loss whatever carries it.
//! - A member that says none and declares a number of the list, or a key of it under a number of its
//!   own, numbers its keys itself, as long as it lives. A key outside the list it declares under a
//!   number outside it shows nothing: a node that holds the list names such a key so too, and asks its
//!   group for tokens by one (`crate::group_ask`). One that declares an entity on a key of the list in
//!   full is named keys in full from then on, and what it says is read as before: a node that holds the
//!   list may spell one out. An entity it declares by a number alone is a use of that number, and no
//!   declaration of it.
//! - The peer of a link numbers its keys itself where the number it declares is of another key in the
//!   list, or where the deployment vouches for it over a link that may lose a message and it declares an
//!   entity on a key of the list in full: a peer of a link that loses nothing is told each entry, and may
//!   well say the same of a key it numbers as the list does.
//!
//! # Whose numbers are read
//!
//! How a session names what it sends says nothing of how it reads. One that holds the list reads by it a
//! number of a peer that says none where something shows that the number is no key of the peer's own, and
//! never for want of what shows that it is ([`PeerList::is_read`]):
//!
//! - it named a key reliably by a number of the list it was not heard to declare, where nothing it said
//!   reliably was missed from its first message up to that one, or from the start of an answer it ended to
//!   an ask for the keys it numbers. It says there each key it numbers, and one it gives a number later it
//!   declares ahead of naming anything by it: a number of its own was so heard declared;
//! - the deployment states that it holds the list ([`crate::shared_key_ids::ListHolders`]), or vouches by
//!   a form of the group that every node does, and says so of a declaration lost on the way: it is read
//!   as one that need not have been sent ([`PeerList::may_hold`]).
//!
//! What it showed so lasts as long as the member lives, past any loss, and a number of the list it
//! declares or takes back ends it at once. Nothing else shows it. A number it named ahead of its answer may
//! be of a key it no longer holds, whose end it has yet to say. A message off the channel its declarations
//! are sent on shows nothing of what was missed there, so it is read of a member that has shown the list
//! alone. Of a member that sends on a channel for each priority no loss is seen in time.
//!
//! Until then a member something of was missed is asked for its keys ([`PeerList::is_doubted`]), and what
//! it says by such a number is dropped, counted and told of.
//!
//! What a peer has not said shows nothing: one that only listens stays unknown, and only the deployment
//! can state, by its zid, that it holds the list: it is held to from its first JOIN or the end of its
//! handshake on, until what it says shows otherwise.

#[cfg(feature = "group-key-form")]
use core::sync::atomic::AtomicBool;
use core::sync::atomic::{AtomicU8, Ordering};

/// What a peer has shown of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// Nothing yet.
    Unknown,
    /// It reads the numbers of the list.
    Holds,
    /// It reads none of them.
    Lacks,
}

/// Which list the last JOIN of a member, or Init of a link's peer, said it names keys by, beside the
/// session's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// The row holds no member that was asked yet.
    Unheard,
    /// None.
    Silent,
    /// The session's.
    Same,
    /// Another list, or any where the session holds none.
    Other,
}

impl Said {
    /// What a JOIN that says the digest `told` says beside `list`.
    #[cfg(feature = "group-key-form")]
    pub fn of(told: Option<u64>, list: Option<&crate::shared_key_ids::GroupList>) -> Self {
        match told {
            None => Self::Silent,
            Some(told) if list.is_some_and(|list| list.is(told)) => Self::Same,
            Some(_) => Self::Other,
        }
    }
}

/// What one thing a member said shows of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    /// It named a key by a number of the list.
    Numbered,
    /// It declared an entity on a key of the list in full: such a one need not number any.
    InFull,
    /// It declared a number of the list, or a key of it under another: it numbers its keys itself.
    Declared,
}

impl Evidence {
    /// What the message `facts` were read off shows of the list `ids`, `None` for one that shows
    /// nothing. `numbered` is the number it declares a key under or takes one back of, and that key
    /// where it declares it whole (`LentDeclare::numbered_text`).
    #[cfg(all(feature = "group-key-form", feature = "alloc"))]
    pub fn of(
        facts: &crate::judged::JudgedFacts<'_>,
        numbered: Option<(crate::wire_id::ExprId, Option<&str>)>,
        ids: &crate::shared_key_ids::KeyIds,
    ) -> Option<Self> {
        use crate::judged::{JudgedKey, JudgedKind};
        if let Some((number, key)) = numbered {
            let listed = ids.reserves(number) || key.is_some_and(|key| ids.names_entry(key));
            return listed.then_some(Self::Declared);
        }
        let kind = facts.kind();
        let declares = matches!(
            kind,
            JudgedKind::Declare {
                undeclare: false,
                ..
            }
        );
        match facts.key()? {
            JudgedKey::Wire {
                id: 0,
                suffix: Some(key),
                ..
            } if declares && ids.names_entry(key) => Some(Self::InFull),
            JudgedKey::Wire {
                id, senders: true, ..
            } if ids.reserves(id) => Some(Self::Numbered),
            _ => None,
        }
    }
}

/// What one peer has shown: a member's, in its row, or a link's peer's, in what its link knows of the
/// key ids ([`crate::shared_key_ids::LinkKeys`]). A member's is written under the lock the member
/// table is read under, by the read of the group alone; the words are shared for writes as the row's
/// debt is.
#[derive(Debug, Default)]
pub struct PeerList(AtomicU8);

/// What one look at a peer's word ([`PeerList`]) says: all that is asked of the peer at once is asked of
/// this, so no write between two looks tells one answer two things, and the word is read once.
#[derive(Clone, Copy)]
pub struct PeerWord(u8);

impl PeerWord {
    /// What its last JOIN or Init said.
    #[inline]
    pub fn said(self) -> Said {
        match self.0 & PeerList::SAID {
            0 => Said::Unheard,
            1 => Said::Silent,
            2 => Said::Same,
            _ => Said::Other,
        }
    }

    #[inline]
    fn known(self) -> u8 {
        self.0 & PeerList::KNOWN
    }

    /// Whether the deployment states that the peer holds the list.
    #[inline]
    fn is_stated(self) -> bool {
        self.0 & PeerList::STATED != 0
    }

    /// Whether it is named every key in full for its life by what it declared.
    #[inline]
    fn lacks(self) -> bool {
        self.known() == PeerList::OWN || self.0 & PeerList::IN_FULL != 0
    }

    /// Whether it has shown that it holds the list ([`PeerList::shown`]): what each message to the peer
    /// of a link asks.
    #[inline]
    pub fn holds(self) -> bool {
        match self.said() {
            Said::Same => true,
            Said::Silent => !self.lacks() && (self.known() == PeerList::HELD || self.is_stated()),
            Said::Unheard | Said::Other => false,
        }
    }
}

impl Clone for PeerList {
    fn clone(&self) -> Self {
        Self(AtomicU8::new(self.bits()))
    }
}

impl PeerList {
    /// The bits of what the last JOIN said ([`Said`]).
    const SAID: u8 = 0b11;
    /// The bits of what is known of the numbers it names keys by, none where nothing is.
    const KNOWN: u8 = 0b111 << 2;
    /// Nothing it said on its reliable channel was missed since it began, or since it began to say again
    /// each key it numbers.
    const WHOLE: u8 = 0b001 << 2;
    /// Since then it named a key there by a number of the list that it was not heard to declare: it holds
    /// the list for its life.
    const HELD: u8 = 0b010 << 2;
    /// It sends on a channel for each priority, so a declaration lost on one is not seen lost by what
    /// comes on another: no number of it shows anything.
    const BANDS: u8 = 0b011 << 2;
    /// It declared a key as one that numbers its keys itself does, for its life.
    const OWN: u8 = 0b100 << 2;
    /// It is asked for the keys it numbers, and nothing it said on its reliable channel was missed since.
    const ASKED: u8 = 0b101 << 2;
    /// Something it said there was missed, and it is to be asked for them.
    const MISSED: u8 = 0b110 << 2;
    /// It declared an entity on a key of the list in full: it is named keys in full for its life.
    const IN_FULL: u8 = 1 << 5;
    /// Something it said by a number of the list was dropped ([`Self::drops_number`]).
    const DROPPED: u8 = 1 << 6;
    /// The deployment states that the node holds the list.
    const STATED: u8 = 1 << 7;

    /// The word of a row that holds no member.
    pub const fn free() -> Self {
        Self(AtomicU8::new(0))
    }

    /// The word of a link's peer that said nothing of a list yet, nothing of what it says missed.
    pub const fn of_link() -> Self {
        Self(AtomicU8::new(Self::WHOLE | Said::Silent as u8))
    }

    /// The peer of a link said `said` in an Init, whose word stands from here on. What a number
    /// showed ended with the link before; a peer that declared as one that holds no list does and says
    /// none again still holds none.
    pub fn opens(&self, said: Said) {
        let known = if said == Said::Silent && self.numbers_own() {
            Self::OWN
        } else {
            Self::WHOLE
        };
        self.put(known | self.bits() & Self::STATED | said as u8);
    }

    fn bits(&self) -> u8 {
        self.0.load(Ordering::Relaxed)
    }

    /// The word as it stands.
    #[inline]
    pub fn word(&self) -> PeerWord {
        PeerWord(self.bits())
    }

    fn put(&self, bits: u8) {
        self.0.store(bits, Ordering::Relaxed);
    }

    #[inline]
    fn known(&self) -> u8 {
        self.word().known()
    }

    fn knows(&self, known: u8) {
        self.put(self.bits() & !Self::KNOWN | known);
    }

    /// The member's life begins, `whole` where its first message is the next it sends, over `bands`
    /// channels. What the deployment states of it ([`Self::states`]) and what its JOIN says of a list
    /// ([`Self::says`]) are told after it.
    pub fn begins(&self, whole: bool, bands: bool) {
        self.put(match (bands, whole) {
            (true, _) => Self::BANDS,
            (false, true) => Self::WHOLE,
            (false, false) => 0,
        });
    }

    /// The deployment states that the peer holds the list.
    pub fn states(&self) {
        self.put(self.bits() | Self::STATED);
    }

    /// The deployment states nothing of the peer: another node than the one it stated something of.
    pub fn states_nothing(&self) {
        self.put(self.bits() & !Self::STATED);
    }

    /// Whether the deployment states that the peer holds the list.
    #[inline]
    pub fn is_stated(&self) -> bool {
        self.word().is_stated()
    }

    /// What its last JOIN or Init said.
    #[inline]
    pub fn said(&self) -> Said {
        self.word().said()
    }

    /// Its JOIN said `said`: whether that is not what the last one said. A node says one thing of
    /// its list for its life, so one that says another begins anew.
    pub fn says(&self, said: Said) -> bool {
        let before = self.said();
        if before == said {
            return false;
        }
        let kept = match before {
            Said::Unheard => self.bits() & !Self::SAID,
            _ => {
                // Over how many channels one sends is no more known of one that numbers its own.
                let bands = match self.known() {
                    Self::BANDS | Self::OWN => Self::BANDS,
                    _ => 0,
                };
                bands | self.bits() & Self::STATED
            }
        };
        self.put(kept | said as u8);
        true
    }

    /// Something it said on its reliable channel was missed: a declaration of a number, it may be.
    pub fn missed(&self) {
        if matches!(self.known(), 0 | Self::WHOLE | Self::ASKED) {
            self.knows(Self::MISSED);
        }
    }

    /// The session asked it for each key it numbers.
    pub fn asked(&self) {
        if matches!(self.known(), 0 | Self::MISSED) {
            self.knows(Self::ASKED);
        }
    }

    /// It ended its answer to that. One of which something was missed since it was asked, or that was
    /// met after, may have declared a number in what was not heard, and shows nothing by it.
    pub fn heard_whole(&self) {
        if self.known() == Self::ASKED {
            self.knows(Self::WHOLE);
        }
    }

    /// It said what shows `evidence`, on its reliable channel.
    pub fn hears(&self, evidence: Evidence) {
        match evidence {
            Evidence::Numbered if self.known() == Self::WHOLE => self.knows(Self::HELD),
            Evidence::Numbered => {}
            Evidence::InFull => self.put(self.bits() | Self::IN_FULL),
            Evidence::Declared => self.knows(Self::OWN),
        }
    }

    /// Whether it numbers its keys itself, as it declared.
    #[inline]
    fn numbers_own(&self) -> bool {
        self.known() == Self::OWN
    }

    /// Whether what may have been missed of it alone leaves some of its numbers unread
    /// ([`Self::is_read`]): it is asked for with the keys it numbers ([`Self::heard_whole`]).
    pub fn is_doubted(&self) -> bool {
        self.said() == Said::Silent
            && !self.is_stated()
            && matches!(self.known(), 0 | Self::MISSED | Self::ASKED)
    }

    /// Something it said by a number of the list was dropped: whether that is the first of its life, for
    /// the log.
    pub fn drops_number(&self) -> bool {
        // One of any other word is read, or was told of as one of another list.
        let first = self.said() == Said::Silent
            && self.known() != Self::HELD
            && self.bits() & Self::DROPPED == 0;
        if first {
            self.put(self.bits() | Self::DROPPED);
        }
        first
    }

    /// Whether it said something by a number of the list that was dropped, and is doubted still.
    pub fn owes_dropped(&self) -> bool {
        self.is_doubted() && self.bits() & Self::DROPPED != 0
    }

    /// Whether that is owed by one that was asked for its keys and is yet to answer, or something was
    /// missed of: one met late that was asked nothing yet may well answer the first ask.
    pub fn is_mute(&self) -> bool {
        self.owes_dropped() && self.known() != 0
    }

    /// What it has shown.
    pub fn shown(&self) -> Shown {
        match self.said() {
            Said::Same => Shown::Holds,
            Said::Other => Shown::Lacks,
            Said::Unheard => Shown::Unknown,
            Said::Silent if self.word().lacks() => Shown::Lacks,
            Said::Silent if self.holds() => Shown::Holds,
            Said::Silent => Shown::Unknown,
        }
    }

    /// Whether it has shown that it holds the list ([`PeerWord::holds`]).
    #[inline]
    pub fn holds(&self) -> bool {
        self.word().holds()
    }

    /// Whether nothing it said on its reliable channel was missed since it began, or since it said again
    /// each key it numbers, or it has shown since then that it numbers none.
    pub fn is_whole(&self) -> bool {
        matches!(self.known(), Self::WHOLE | Self::HELD)
    }

    /// Whether what it says is still to show whether it holds the list: its JOIN says none, and no
    /// more than the deployment's word is known of it.
    #[inline]
    pub fn awaits(&self) -> bool {
        self.said() == Said::Silent && !matches!(self.known(), Self::HELD | Self::OWN)
    }

    /// Whether it may hold the list for all it said: it says none, and declared no number of its own. The
    /// numbers of such a member are read where the deployment vouches, by a form of the group, that the
    /// group's nodes share the list, whatever was missed of it.
    #[cfg(feature = "group-key-form")]
    pub fn may_hold(&self) -> bool {
        self.said() == Said::Silent && !self.numbers_own()
    }

    /// Whether a number of it that it declared no key by is read in the session's list, in a message on
    /// its reliable channel or not (`reliable`): one of a member that says the same list, and of one that
    /// says none where something shows that it is no key of the member's own. It has shown that it
    /// holds the list or is stated to, or nothing it said ahead of the message was missed.
    pub fn is_read(&self, reliable: bool) -> bool {
        match self.said() {
            Said::Same => true,
            Said::Silent => match self.known() {
                Self::OWN => false,
                Self::HELD => true,
                Self::WHOLE if reliable => true,
                _ => self.is_stated(),
            },
            Said::Unheard | Said::Other => false,
        }
    }
}

/// When a group is named keys by the numbers of the list.
#[cfg(feature = "group-key-form")]
#[derive(Debug)]
pub struct GroupNaming {
    /// Whether what a member has shown, or which members stand, moved since the last look.
    moved: AtomicBool,
    /// Whether every member had shown that it holds the list at that look, one at least.
    all: bool,
    /// The first instant the group is named one by number, 0 before the session's first step: a
    /// member that stood before is met by its next JOIN.
    from_ms: u64,
    /// How the group was last told of in the log, and how many times it went from the one to the other.
    #[cfg(feature = "log")]
    told: Option<bool>,
    #[cfg(feature = "log")]
    changes: u32,
    /// How many times a member said another list than the session's, or lacks the one the deployment
    /// states it holds.
    others: crate::diag::SharedDoublings,
}

#[cfg(feature = "group-key-form")]
impl GroupNaming {
    /// How many intervals of its own JOIN a session that just joined the group names keys in full.
    const OPENING_JOINS: u64 = 2;

    /// The least of that time, in milliseconds, however often the session itself beacons. A
    /// zenoh-pico that stood before is met by its next JOIN alone: it answers no other node's, and
    /// sends one each 2,500 ms
    /// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_JOIN_INTERVAL 2500`), to
    /// which its lease task's own pace adds up to 100. This is two of those and room, so one JOIN
    /// lost leaves it met still.
    const OPENING_LEAST_MS: u64 = 5_500;

    /// How long a session whose JOINs are `interval_ms` apart names the keys of a group it joined in
    /// full.
    pub fn opening_ms(interval_ms: u64) -> u64 {
        interval_ms
            .saturating_mul(Self::OPENING_JOINS)
            .max(Self::OPENING_LEAST_MS)
    }

    /// The state of a session that joins the group now.
    pub const fn new() -> Self {
        Self {
            moved: AtomicBool::new(false),
            all: false,
            from_ms: 0,
            #[cfg(feature = "log")]
            told: None,
            #[cfg(feature = "log")]
            changes: 0,
            others: crate::diag::SharedDoublings::new(),
        }
    }

    /// What a member has shown moved, or one came or went.
    pub fn moved(&self) {
        self.moved.store(true, Ordering::Relaxed);
    }

    /// Whether the group is named keys by number from the step at `now_ms` on, its
    /// opening `opening_ms` long ([`Self::opening_ms`]) and `all` whether every member that stands
    /// holds the list, asked where one moved.
    pub fn step(&mut self, now_ms: u64, opening_ms: u64, all: impl FnOnce() -> bool) -> bool {
        if self.from_ms == 0 {
            self.from_ms = now_ms.saturating_add(opening_ms).max(1);
        }
        if core::mem::take(self.moved.get_mut()) {
            self.all = all();
        }
        self.all && now_ms >= self.from_ms
    }

    /// A member said another list than the session's, or what shows that it lacks the one the
    /// deployment states it holds: how many times one did, itself among them, where the log is to be
    /// told.
    pub fn other_said(&self) -> Option<u32> {
        self.others.count()
    }

    /// Whether the log is to be told that the group, which has a member, is named `by_number` or in
    /// full from the step at `now_ms` on: how many times that changed, itself among them. Nothing while
    /// it opens. The first, second, fourth and each doubling of the changes there and back are told,
    /// both of each, so a group whose members come and go does not fill the log.
    pub fn tells(&mut self, by_number: bool, now_ms: u64) -> Option<u32> {
        #[cfg(feature = "log")]
        {
            if self.told == Some(by_number) || now_ms < self.from_ms {
                return None;
            }
            self.told = Some(by_number);
            self.changes = self.changes.saturating_add(1);
            let there_and_back = self.changes.div_ceil(2);
            there_and_back.is_power_of_two().then_some(self.changes)
        }
        #[cfg(not(feature = "log"))]
        {
            let _ = (by_number, now_ms);
            None
        }
    }
}

#[cfg(feature = "group-key-form")]
impl Default for GroupNaming {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn silent(whole: bool, bands: bool) -> PeerList {
        let list = PeerList::free();
        list.begins(whole, bands);
        assert!(list.says(Said::Silent));
        list
    }

    /// What a member's JOIN says is enough where it says a list, and what a member that says none says
    /// is judged by itself: a number of the list where nothing before it was missed holds it, whichever
    /// of the two is heard first, and stays so past a loss; a declaration of its own lacks it, past
    /// anything that showed it holds it. Turned red by a number taken from a member something of was
    /// missed, or that sends over several channels, or by a loss that takes back what was shown.
    #[test]
    fn a_member_holds_the_list_by_what_it_said_alone() {
        use Evidence::{Declared, Numbered};
        for (said, shown) in [
            (Said::Same, Shown::Holds),
            (Said::Other, Shown::Lacks),
            (Said::Silent, Shown::Unknown),
        ] {
            let list = PeerList::free();
            list.begins(true, false);
            assert_eq!(list.shown(), Shown::Unknown, "it said nothing yet");
            assert!(list.says(said));
            assert!(!list.says(said), "no news");
            assert_eq!(list.shown(), shown, "{said:?}");
            assert_eq!(list.awaits(), said == Said::Silent);
        }

        let first = silent(true, false);
        first.hears(Numbered);
        assert_eq!(first.shown(), Shown::Holds);
        first.missed();
        assert_eq!(
            first.shown(),
            Shown::Holds,
            "it keeps its list for its life"
        );
        first.hears(Declared);
        assert_eq!(first.shown(), Shown::Lacks, "what it declared refutes it");
        let answers = |list: &PeerList| {
            list.asked();
            list.heard_whole();
        };
        answers(&first);
        first.hears(Numbered);
        assert_eq!(first.shown(), Shown::Lacks);

        let late = silent(false, false);
        late.hears(Numbered);
        assert_eq!(
            late.shown(),
            Shown::Unknown,
            "it may have declared it before"
        );
        late.heard_whole();
        late.hears(Numbered);
        assert_eq!(late.shown(), Shown::Unknown, "it was not asked");
        late.asked();
        late.hears(Numbered);
        late.heard_whole();
        assert_eq!(late.shown(), Shown::Unknown, "named ahead of the end");
        late.hears(Numbered);
        assert_eq!(late.shown(), Shown::Holds);

        let gapped = silent(true, false);
        gapped.missed();
        gapped.hears(Numbered);
        assert_eq!(gapped.shown(), Shown::Unknown);
        gapped.asked();
        gapped.missed();
        gapped.heard_whole();
        gapped.hears(Numbered);
        assert_eq!(gapped.shown(), Shown::Unknown, "a loss in the answer");
        answers(&gapped);
        gapped.hears(Numbered);
        assert_eq!(gapped.shown(), Shown::Holds);

        let banded = silent(true, true);
        answers(&banded);
        banded.hears(Numbered);
        assert_eq!(
            banded.shown(),
            Shown::Unknown,
            "a loss on a channel is not seen"
        );
        banded.hears(Declared);
        assert_eq!(banded.shown(), Shown::Lacks);
    }

    /// A member the deployment states holds the list does so from its first JOIN on, over any channels and
    /// whatever was missed of it, and is read as one that does; a list of its own that it says, or a
    /// declaration of its own, stands against the statement for its life, and it is listened to until
    /// what it says shows one or the other. The CONTROL is each of them unstated. Turned red by a
    /// statement that outweighs what the member said (`PeerList::shown`), that is forgotten at another
    /// list (`PeerList::says`), or that leaves a member unheard (`PeerList::awaits`).
    #[test]
    fn a_member_stated_to_hold_the_list_does_until_it_shows_otherwise() {
        for (whole, bands) in [(true, false), (false, false), (true, true)] {
            let list = PeerList::free();
            list.begins(whole, bands);
            list.states();
            assert_eq!(list.shown(), Shown::Unknown, "no JOIN of it was heard");
            assert!(list.says(Said::Silent));
            assert_eq!(list.shown(), Shown::Holds, "{whole} {bands}");
            assert!(list.awaits() && list.is_read(false));
            let unstated = silent(whole, bands);
            assert_eq!(unstated.shown(), Shown::Unknown, "CONTROL");
            list.missed();
            unstated.missed();
            assert_eq!(list.shown(), Shown::Holds, "a loss shows nothing");
            assert!(list.is_read(false) && !unstated.is_read(true));

            list.hears(Evidence::Declared);
            assert_eq!(list.shown(), Shown::Lacks);
            assert!(!list.awaits() && !list.is_read(false) && list.is_stated());
            list.hears(Evidence::Numbered);
            assert_eq!(list.shown(), Shown::Lacks, "for its life");
        }
        let list = PeerList::free();
        list.begins(true, false);
        list.states();
        assert!(list.says(Said::Other));
        assert_eq!(list.shown(), Shown::Lacks);
        assert!(!list.is_read(true));
        assert!(list.says(Said::Silent));
        assert_eq!(list.shown(), Shown::Holds, "another life");
        list.hears(Evidence::Numbered);
        assert!(list.awaits(), "what came before is not known");
        let spoke = PeerList::free();
        spoke.begins(true, false);
        spoke.states();
        spoke.says(Said::Silent);
        spoke.hears(Evidence::Numbered);
        assert!(!spoke.awaits(), "it showed it by itself");
    }

    /// A JOIN that says another thing of a list than the last begins a life, of which nothing is shown.
    #[test]
    fn a_member_that_says_another_list_begins_anew() {
        let list = silent(true, false);
        list.hears(Evidence::Numbered);
        assert!(list.says(Said::Other));
        assert_eq!(list.shown(), Shown::Lacks);
        assert!(list.says(Said::Silent));
        assert_eq!(list.shown(), Shown::Unknown);
        list.hears(Evidence::Numbered);
        assert_eq!(
            list.shown(),
            Shown::Unknown,
            "what came before is not known"
        );
    }

    /// Whose numbers are read in the session's list: of a member that says the same, on either channel,
    /// and of one that says none and was heard whole on its reliable one alone, and of none that says
    /// another or nothing yet. Turned red by a list read of any other, or by a message that overtook what
    /// was lost of the reliable channel (`PeerList::is_read`).
    #[test]
    fn a_member_is_read_by_what_its_join_said() {
        for (said, reliable, other) in [
            (Said::Unheard, false, false),
            (Said::Silent, true, false),
            (Said::Same, true, true),
            (Said::Other, false, false),
        ] {
            let list = PeerList::free();
            list.begins(true, false);
            list.says(said);
            assert_eq!(list.is_read(true), reliable, "{said:?}");
            assert_eq!(list.is_read(false), other, "{said:?}, best effort");
        }
    }

    /// A member that says no list is read by the session's where something shows that a number is no key
    /// of its own: from its first message on, or from the end of its answer to an ask for the keys it
    /// numbers, while nothing it said reliably was missed; and for its life once it named one so. One that
    /// declared a number is read no more. Of one met late, one something was missed of, and one that sends
    /// over several channels nothing shows it. Turned red by any of those read, by an answer taken from one
    /// that was not asked, or by a loss that ends what a number showed (`PeerList::missed`).
    #[test]
    fn a_silent_member_is_read_where_a_number_is_shown_to_be_none_of_its_own() {
        use Evidence::{Declared, Numbered};
        // Nothing, its reliable channel alone, or both.
        let read = |list: &PeerList, reads: u8, what: &str| {
            assert_eq!(list.is_read(true), reads > 0, "{what}");
            assert_eq!(list.is_read(false), reads > 1, "{what}, best effort");
            assert_eq!(list.is_doubted(), reads == 0, "{what}");
        };
        for whole in [true, false] {
            let list = silent(whole, false);
            read(&list, u8::from(whole), "as it is met");
            list.missed();
            read(&list, 0, "something missed");
            list.heard_whole();
            read(&list, 0, "the end of an answer it was not asked for");
            list.asked();
            list.missed();
            list.heard_whole();
            read(&list, 0, "a loss since the ask");
            list.asked();
            list.hears(Numbered);
            read(&list, 0, "a number ahead of the end");
            list.heard_whole();
            read(&list, 1, "it said its keys");
            list.missed();
            read(&list, 0, "a loss ahead of a number");
            list.asked();
            list.heard_whole();
            list.hears(Numbered);
            read(&list, 2, "a number behind the end");
            list.missed();
            read(&list, 2, "a loss past the number");
            list.hears(Declared);
            for reliable in [true, false] {
                assert!(!list.is_read(reliable), "it declared one of its own");
            }
            assert!(!list.is_doubted(), "nothing it says changes that");
        }

        let banded = silent(true, true);
        banded.asked();
        banded.heard_whole();
        banded.hears(Numbered);
        assert!(!banded.is_read(true) && !banded.is_doubted());

        let changed = silent(true, false);
        changed.hears(Numbered);
        assert!(changed.says(Said::Other) && !changed.is_read(true));
        assert!(changed.says(Said::Silent));
        read(&changed, 0, "another life, met late");
    }

    /// An entity declared in full on a key of the list has the member named keys in full for its life,
    /// and leaves how it is read as it was. Turned red by such an entity that ends the reading, or that
    /// leaves the member named by number (`PeerList::hears`), or by a declared number it hides.
    #[test]
    fn an_entity_in_full_changes_how_a_member_is_named_and_not_how_it_is_read() {
        use Evidence::{Declared, InFull, Numbered};
        for ahead in [true, false] {
            let list = silent(true, false);
            if ahead {
                list.hears(Numbered);
            }
            list.hears(InFull);
            assert_eq!(list.shown(), Shown::Lacks);
            assert!(list.is_read(true) && list.is_read(false) == ahead);
            list.hears(Numbered);
            list.missed();
            assert!(list.is_read(false) && !list.is_doubted());
            assert_eq!(list.shown(), Shown::Lacks, "for its life");
            list.hears(Declared);
            for again in [InFull, Numbered] {
                list.hears(again);
                list.asked();
                list.heard_whole();
                assert!(!list.is_read(true) && !list.is_doubted(), "for its life");
            }
        }
        let link = PeerList::of_link();
        link.hears(Declared);
        link.opens(Said::Silent);
        assert!(!link.is_read(true), "one that numbers its keys does still");
    }

    /// The first thing a member's loss has dropped is told once in its life, whatever stands of it
    /// after, and is owed while the member is doubted. The CONTROL is a member that says another list,
    /// told of as such. One met late is mute only once it was asked, and one something was missed of at
    /// once. Turned red by a word forgotten as the member is settled, or kept for the next life
    /// (`PeerList::drops_number`), or by a member mute before it was asked (`PeerList::is_mute`).
    #[test]
    fn what_a_doubted_member_has_dropped_is_told_once_in_its_life() {
        use Evidence::Numbered;
        let list = silent(true, false);
        list.missed();
        assert!(list.is_doubted() && !list.owes_dropped());
        assert!(list.drops_number() && !list.drops_number());
        assert!(list.owes_dropped());
        list.asked();
        assert!(list.owes_dropped(), "it is yet to answer");
        list.heard_whole();
        assert!(!list.owes_dropped(), "its keys are known");
        list.missed();
        assert!(list.owes_dropped() && !list.drops_number());
        assert!(list.is_mute(), "by a loss");
        list.asked();
        list.heard_whole();
        list.hears(Numbered);
        assert_eq!(list.shown(), Shown::Holds);
        assert!(!list.owes_dropped() && !list.drops_number());
        assert!(list.says(Said::Other) && !list.drops_number(), "CONTROL");
        assert!(list.says(Said::Silent));
        assert!(list.drops_number(), "another life");

        let late = silent(false, false);
        assert!(late.drops_number() && late.owes_dropped());
        assert!(!late.is_mute(), "it was asked nothing");
        late.asked();
        assert!(late.is_mute());
        late.heard_whole();
        assert!(!late.is_mute());

        let stood = silent(false, true);
        assert!(stood.drops_number(), "its channels are no word of it");
        assert!(!stood.owes_dropped(), "no answer would settle it");
    }

    /// How long a session names a group it joined in full: two intervals of its own JOIN, and never
    /// less than two of zenoh-pico's, which one that beacons more often than that leaves as they are.
    /// Turned red by an opening read off the session's own interval alone.
    #[cfg(feature = "group-key-form")]
    #[test]
    fn an_opening_outlasts_the_beacon_of_a_node_that_stood_before() {
        assert_eq!(GroupNaming::opening_ms(2_500), 5_500);
        assert_eq!(GroupNaming::opening_ms(250), 5_500);
        assert_eq!(GroupNaming::opening_ms(0), 5_500);
        assert_eq!(GroupNaming::opening_ms(10_000), 20_000);
        assert_eq!(GroupNaming::opening_ms(u64::MAX), u64::MAX);
    }

    /// A group is named keys by number from the end of its opening on, while every member that
    /// stands holds the list, asked only where one moved. Turned red by a look made at each step, or by
    /// a window counted from anything but the first.
    #[cfg(feature = "group-key-form")]
    #[test]
    fn a_group_is_named_by_number_past_its_opening_while_all_hold() {
        let mut naming = GroupNaming::new();
        let unasked = || -> bool { panic!("nothing moved") };
        assert!(!naming.step(70, 200, unasked), "no member");
        naming.moved();
        assert!(!naming.step(80, 200, || true), "still opening");
        assert!(!naming.step(269, 200, unasked));
        assert!(naming.step(270, 200, unasked));
        naming.moved();
        assert!(!naming.step(271, 200, || false));
        assert!(!naming.step(272, 200, unasked));
        naming.moved();
        assert!(naming.step(273, 200, || true));
    }

    /// The log is told how a group is named once its opening is over, and of a change at the first two
    /// there and back, the fourth and each doubling, both of each. Turned red by a line for each change,
    /// or by one while the group opens.
    #[cfg(all(feature = "log", feature = "group-key-form"))]
    #[test]
    fn the_log_is_told_of_a_groups_naming_at_each_doubling() {
        let mut naming = GroupNaming::new();
        naming.step(1, 100, || false);
        assert_eq!(naming.tells(false, 100), None, "opening");
        assert_eq!(naming.tells(false, 101), Some(1));
        assert_eq!(naming.tells(false, 102), None, "no change");
        let told = (2..=20).filter(|nth| naming.tells(nth % 2 == 0, 103).is_some());
        assert_eq!(
            told.collect::<alloc::vec::Vec<u32>>(),
            [2, 3, 4, 7, 8, 15, 16]
        );
    }

    /// What a member's messages show, by the message: a number of the list, on any message that names a
    /// key, with what follows it or without; a declaration of an entity on an entry in full; and
    /// nothing for the rest. Turned red by a number of the reader's own space, or one the
    /// list does not give, taken for the list's, or by an ask or a put in full held against a member.
    #[cfg(all(feature = "alloc", feature = "codec-push", wz_egress_gate))]
    #[test]
    fn a_message_shows_the_list_by_the_key_it_names() {
        use crate::judged::{DataArm, DeclareArm, JudgedFacts, JudgedKey, JudgedKind};
        use crate::shared_key_ids::KeyIds;
        let ids = KeyIds::new([(5, "lab/listed")]).expect("a valid list");
        let declares = |arm, undeclare| JudgedKind::Declare { arm, undeclare };
        let asks = JudgedKind::Interest {
            current: true,
            future: false,
            tokens: true,
        };
        let put = JudgedKind::Push(DataArm::Put);
        let key = |id, suffix, senders| {
            Some(JudgedKey::Wire {
                id,
                suffix,
                senders,
            })
        };
        let full = key(0, Some("lab/listed"), false);
        let subscriber = declares(DeclareArm::Subscriber, false);
        let numbered = Some(Evidence::Numbered);
        let in_full = Some(Evidence::InFull);
        for (kind, key, shows) in [
            (put, key(5, None, true), numbered),
            (put, key(5, Some("/x"), true), numbered),
            (asks, key(5, None, true), numbered),
            (subscriber, key(5, None, true), numbered),
            (put, key(5, None, false), None),
            (put, key(6, None, true), None),
            (put, full, None),
            (asks, full, None),
            (subscriber, full, in_full),
            (declares(DeclareArm::Queryable, false), full, in_full),
            (declares(DeclareArm::Token, false), full, in_full),
            (subscriber, key(0, Some("lab/other"), false), None),
            (declares(DeclareArm::Token, true), full, None),
            (declares(DeclareArm::Final, false), None, None),
        ] {
            let facts = JudgedFacts::of_sent(kind, key, true);
            assert_eq!(Evidence::of(&facts, None, &ids), shows, "{kind:?} {key:?}");
        }
    }

    /// The declaration of a key shows that its member lacks the list by a number of the list, or by a
    /// key of it under any other, and so does the retraction of such a number; a key outside the list
    /// under a number outside it shows nothing, as an ask for tokens declares one. Turned red by that
    /// ask held against a member that holds the list (`Evidence::of`).
    #[cfg(all(feature = "alloc", feature = "codec-push", wz_egress_gate))]
    #[test]
    fn a_declared_key_shows_the_list_by_its_number_and_its_text() {
        use crate::judged::{DeclareArm, JudgedFacts, JudgedKind};
        use crate::shared_key_ids::KeyIds;
        let ids = KeyIds::new([(5, "lab/listed")]).expect("a valid list");
        let declared = Some(Evidence::Declared);
        for (number, key, shows) in [
            (5, Some("lab/other"), declared),
            (5, Some("lab/listed"), declared),
            (6, Some("lab/listed"), declared),
            (5, None, declared),
            (6, Some("lab/other"), None),
            (6, None, None),
            (crate::wire_id::ExprId::MAX, Some("**"), None),
        ] {
            for undeclare in [false, true] {
                let arm = DeclareArm::Keyexpr;
                let facts =
                    JudgedFacts::of_sent(JudgedKind::Declare { arm, undeclare }, None, true);
                let shown = Evidence::of(&facts, Some((number, key)), &ids);
                assert_eq!(shown, shows, "{number} {key:?}");
            }
        }
    }
}

/// Every order in which the nodes of a group start, speak, are lost, answer, start again and go,
/// walked state by state over the words themselves.
#[cfg(all(test, feature = "alloc", feature = "group-key-form"))]
mod walk {
    use super::*;
    use alloc::collections::BTreeSet;
    use alloc::vec::Vec;

    /// What a node of the group is.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Kind {
        /// It holds the list and says so.
        Says,
        /// It holds the list and says none: it names keys by its numbers and declares none.
        Pinned,
        /// As [`Self::Pinned`], but it only listens; the deployment states that it holds the list.
        Listens,
        /// As [`Self::Plain`], and the deployment states, wrongly, that it holds the list.
        Misstated,
        /// It holds no list: it declares each number of its own ahead of its first use, and gives one
        /// the list gives too.
        Plain,
        /// It holds another list, and says so.
        Other,
    }

    impl Kind {
        const ALL: [Self; 6] = [
            Self::Says,
            Self::Pinned,
            Self::Listens,
            Self::Misstated,
            Self::Plain,
            Self::Other,
        ];

        fn says(self) -> Said {
            match self {
                Self::Says => Said::Same,
                Self::Pinned | Self::Listens | Self::Misstated | Self::Plain => Said::Silent,
                Self::Other => Said::Other,
            }
        }

        fn holds(self) -> bool {
            matches!(self, Self::Says | Self::Pinned | Self::Listens)
        }

        fn numbers_its_own(self) -> bool {
            matches!(self, Self::Plain | Self::Misstated)
        }

        fn is_stated(self) -> bool {
            matches!(self, Self::Listens | Self::Misstated)
        }
    }

    /// A rule of the session's, which a walk may be made without.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Rule {
        /// What was missed of a member takes back what its numbers show.
        Missed,
        /// A member met that said something before is not one heard whole.
        MetWhole,
        /// A declaration of its own shows that a member lacks the list.
        Declared,
        /// The JOIN of a member that has not shown the list has the group named in full at once.
        JoinTells,
        /// A session that just joined names keys in full.
        Opening,
        /// What moved is looked at again.
        Moves,
        /// What the deployment states of a member counts.
        Stated,
    }

    /// One node, and what the session keeps of it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Node {
        kind: Kind,
        /// Whether it is up, and whether it was heard by a JOIN of this life.
        up: bool,
        known: bool,
        /// Whether it sent anything, and whether it declared its number, in this life.
        spoke: bool,
        told: bool,
        /// Whether its declaration was heard, in this life.
        heard: bool,
        /// Whether a message of it was lost that nothing after it was heard to follow.
        lost: bool,
        /// Whether its JOIN of this interval was heard.
        joined: bool,
        /// Whether the session holds a row for it, and the row's word.
        met: bool,
        word: u8,
    }

    /// The group as the session finds it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Group {
        nodes: [Node; 2],
        /// The interval it is in, counted while the opening lasts.
        now: u64,
        moved: bool,
        all: bool,
        from: u64,
        by_number: bool,
    }

    #[derive(Clone, Copy, Debug)]
    enum Event {
        /// The node's beacon is heard; a node that is down starts as `kind` by it.
        Join(usize),
        /// The node starts, or starts again, as another: its first JOIN is heard, or lost.
        Start(usize, Kind, bool),
        /// The node's next message, a declaration of its number where it owes one, is heard or lost.
        Speaks(usize, bool),
        /// The node answers the ask of what it declares whole.
        Answers(usize),
        /// The node's Close is heard.
        Leaves(usize),
        /// An interval passes, in which every node's JOIN was heard.
        Passes,
        /// The session steps.
        Steps,
    }

    impl Node {
        const DOWN: Self = Self {
            kind: Kind::Says,
            up: false,
            known: false,
            spoke: false,
            told: false,
            heard: false,
            lost: false,
            joined: false,
            met: false,
            word: 0,
        };
    }

    impl Group {
        /// The group with what nothing after it reads left out and its nodes in one order, so states
        /// that go on alike are one.
        fn plain(mut self) -> Self {
            let opened = self.opened();
            for node in &mut self.nodes {
                if !node.up {
                    *node = Node::DOWN;
                    continue;
                }
                node.spoke |= node.known;
                node.told |= !node.kind.numbers_its_own();
                node.lost &= node.kind.says() == Said::Silent;
                node.joined |= opened;
            }
            self.nodes.sort_unstable();
            self
        }

        /// The group in one number, which no other group has.
        fn packed(&self) -> u64 {
            let bit = |bits: u64, set: bool| bits << 1 | u64::from(set);
            let nodes = self.nodes.iter().fold(0, |bits, node| {
                let bits = bits << 11 | (node.kind as u64) << 8 | u64::from(node.word);
                [
                    node.up,
                    node.known,
                    node.spoke,
                    node.told,
                    node.heard,
                    node.lost,
                    node.joined,
                    node.met,
                ]
                .into_iter()
                .fold(bits, bit)
            });
            let bits = [self.moved, self.all, self.by_number];
            bits.into_iter().fold(nodes, bit) << 4 | self.now << 2 | self.from
        }

        fn opened(&self) -> bool {
            self.from != 0 && self.now >= self.from
        }

        fn new(kinds: [(Kind, bool); 2]) -> Self {
            Self {
                nodes: kinds.map(|(kind, up)| Node {
                    kind,
                    up,
                    // One that is up said what it declares before the session came.
                    spoke: up,
                    told: up,
                    ..Node::DOWN
                }),
                now: 1,
                moved: false,
                all: false,
                from: 0,
                by_number: false,
            }
        }

        fn events() -> Vec<Event> {
            let mut events = alloc::vec![Event::Passes, Event::Steps];
            for at in 0..2 {
                events.extend([
                    Event::Join(at),
                    Event::Speaks(at, true),
                    Event::Speaks(at, false),
                    Event::Answers(at),
                    Event::Leaves(at),
                ]);
                for kind in Kind::ALL {
                    events.extend([true, false].map(|heard| Event::Start(at, kind, heard)));
                }
            }
            events
        }

        /// The group after `event`, `None` where it cannot come now.
        fn after(mut self, event: Event, without: Option<Rule>) -> Option<Self> {
            let keeps = |rule| without != Some(rule);
            match event {
                Event::Join(at) => {
                    let node = &mut self.nodes[at];
                    if !node.up {
                        return None;
                    }
                    let row = PeerList(AtomicU8::new(node.word));
                    let begins = !node.met || !node.known;
                    if begins {
                        row.begins(!node.spoke || !keeps(Rule::MetWhole), false);
                        if node.kind.is_stated() && keeps(Rule::Stated) {
                            row.states();
                        }
                    } else if node.lost && keeps(Rule::Missed) {
                        row.missed();
                    }
                    let news = row.says(node.kind.says());
                    if (begins || news) && keeps(Rule::Moves) {
                        self.moved = true;
                    }
                    if row.shown() != Shown::Holds && keeps(Rule::JoinTells) {
                        self.by_number = false;
                    }
                    node.word = row.bits();
                    (node.met, node.known, node.joined, node.lost) = (true, true, true, false);
                }
                Event::Start(at, kind, heard) => {
                    let node = &mut self.nodes[at];
                    *node = Node {
                        kind,
                        up: true,
                        known: false,
                        spoke: false,
                        told: false,
                        heard: false,
                        lost: false,
                        joined: node.joined,
                        ..*node
                    };
                    if heard {
                        return self.after(Event::Join(at), without);
                    }
                }
                Event::Speaks(at, heard) => {
                    let node = &mut self.nodes[at];
                    if !node.up || node.kind == Kind::Listens {
                        return None;
                    }
                    let declares = node.kind.numbers_its_own() && !node.told;
                    node.spoke = true;
                    node.told = true;
                    if !node.known {
                        return Some(self);
                    }
                    if !heard {
                        node.lost = true;
                        return Some(self);
                    }
                    node.heard |= declares;
                    let said: &[Evidence] = match declares {
                        true => &[Evidence::Declared],
                        false => &[Evidence::Numbered],
                    };
                    self.hears(at, said, false, without);
                }
                Event::Answers(at) => {
                    let node = &mut self.nodes[at];
                    if !(node.up && node.known) || node.kind == Kind::Listens {
                        return None;
                    }
                    node.spoke = true;
                    let row = PeerList(AtomicU8::new(node.word));
                    row.asked();
                    node.word = row.bits();
                    node.heard |= node.kind.numbers_its_own() && node.told;
                    let said: &[Evidence] = match (node.kind, node.told) {
                        (Kind::Plain | Kind::Misstated, true) => {
                            &[Evidence::Declared, Evidence::Numbered]
                        }
                        (Kind::Plain | Kind::Misstated, false) => &[],
                        _ => &[Evidence::Numbered],
                    };
                    self.hears(at, said, true, without);
                }
                Event::Leaves(at) => {
                    let node = &mut self.nodes[at];
                    if !node.up {
                        return None;
                    }
                    self.moved |= node.met && keeps(Rule::Moves);
                    *node = Node::DOWN;
                }
                Event::Passes => {
                    let waits = self.nodes.iter().any(|node| node.up && !node.joined);
                    if waits || self.from == 0 || self.opened() {
                        return None;
                    }
                    self.now += 1;
                    self.nodes.iter_mut().for_each(|node| node.joined = false);
                }
                Event::Steps => {
                    let mut naming = GroupNaming {
                        moved: AtomicBool::new(self.moved),
                        all: self.all,
                        from_ms: self.from,
                        ..GroupNaming::new()
                    };
                    let met = || self.nodes.iter().filter(|node| node.met);
                    let opening = if keeps(Rule::Opening) { 2 } else { 0 };
                    self.by_number = naming.step(self.now, opening, || {
                        met().count() != 0
                            && met().all(|node| {
                                PeerList(AtomicU8::new(node.word)).shown() == Shown::Holds
                            })
                    });
                    self.moved = false;
                    (self.all, self.from) = (naming.all, naming.from_ms);
                }
            }
            Some(self)
        }

        fn hears(&mut self, at: usize, said: &[Evidence], whole: bool, without: Option<Rule>) {
            let node = &mut self.nodes[at];
            let row = PeerList(AtomicU8::new(node.word));
            if node.lost && without != Some(Rule::Missed) {
                row.missed();
            }
            node.lost = false;
            let before = row.shown();
            for evidence in said.iter().copied().filter(|_| row.said() == Said::Silent) {
                if evidence == Evidence::Declared && without == Some(Rule::Declared) {
                    continue;
                }
                row.hears(evidence);
            }
            if whole {
                row.heard_whole();
            }
            node.word = row.bits();
            if row.shown() != before {
                self.moved |= without != Some(Rule::Moves);
                // The declaration of a member that held the list by all it said has the group named in
                // full at once, as its JOIN would.
                if row.shown() == Shown::Lacks {
                    self.by_number = false;
                }
            }
        }

        /// No node the session knows to be up is named what it does not read, but for one the deployment
        /// states wrongly to hold the list and that said nothing against it yet.
        fn reads_all(&self) -> bool {
            !self.by_number
                || self.nodes.iter().all(|node| {
                    let misled = node.kind == Kind::Misstated && !node.heard;
                    !node.known || node.kind.holds() || misled
                })
        }

        /// Whether the group, told no more than what its nodes say again of themselves, comes to be
        /// named by number: each beacons, answers what it was asked and speaks again, and the opening passes.
        fn comes_to_numbers(mut self, without: Option<Rule>) -> bool {
            let up = |group: &Self| (0..2).filter(|at| group.nodes[*at].up).collect::<Vec<_>>();
            let speaks = |at| Event::Speaks(at, true);
            for event in [Event::Join, Event::Answers, speaks] {
                for at in up(&self) {
                    self = self.after(event(at), without).unwrap_or(self);
                }
            }
            for _ in 0..4 {
                self = self.after(Event::Steps, without).unwrap_or(self);
                for at in up(&self) {
                    self = self.after(Event::Join(at), without).unwrap_or(self);
                }
                self = self.after(Event::Passes, without).unwrap_or(self);
            }
            self.after(Event::Steps, without)
                .is_some_and(|group| group.by_number)
        }
    }

    /// What a walk found wrong first, and how many states it came to.
    fn walked(without: Option<Rule>) -> (Option<&'static str>, usize) {
        let mut seen = BTreeSet::new();
        let mut next = Vec::new();
        for one in Kind::ALL {
            for other in Kind::ALL {
                for up in [(true, true), (true, false), (false, false)] {
                    next.push(Group::new([(one, up.0), (other, up.1)]));
                }
            }
        }
        let events = Group::events();
        while let Some(group) = next.pop().map(Group::plain) {
            if !seen.insert(group.packed()) {
                continue;
            }
            if !group.reads_all() {
                return (
                    Some("a node that lacks the list is named a number"),
                    seen.len(),
                );
            }
            let mut standing = group.nodes.iter().filter(|node| node.up).peekable();
            if standing.peek().is_some()
                && standing.all(|node| node.kind.holds())
                && !group.comes_to_numbers(without)
            {
                return (
                    Some("a group that all holds is named in full for good"),
                    seen.len(),
                );
            }
            next.extend(
                events
                    .iter()
                    .filter_map(|event| group.after(*event, without)),
            );
        }
        (None, seen.len())
    }

    /// In whatever order nodes of every kind start, speak, are lost, answer, start again and go: no
    /// member known to the session is named a number it does not read, one stated wrongly to hold the list
    /// once it declared; and a group whose nodes all hold the list and say something, or are stated to,
    /// comes to be named by number. The CONTROL is each rule left out in its turn, which the walk finds.
    #[test]
    fn no_order_names_a_number_to_a_member_that_lacks_the_list() {
        let (wrong, states) = walked(None);
        assert_eq!(wrong, None);
        assert!(states > 1_000, "the walk came to {states} states");
        for rule in [
            Rule::Missed,
            Rule::MetWhole,
            Rule::Declared,
            Rule::JoinTells,
            Rule::Moves,
            Rule::Stated,
        ] {
            assert!(walked(Some(rule)).0.is_some(), "{rule:?} is not needed");
        }
    }

    /// A session that joins a group of nodes that stand names no key by number before each of them was
    /// met, where their JOINs are heard: the member that lacks the list is the one it met last. The
    /// CONTROL is the opening left out. Turned red by a session that opens at once (`GroupNaming::from_ms`).
    #[test]
    fn a_session_that_joins_waits_for_every_member_to_be_met() {
        let named_early = |without| {
            let mut next = alloc::vec![Group::new([(Kind::Says, true), (Kind::Plain, true)])];
            let mut seen = BTreeSet::new();
            let events = [
                Event::Join(0),
                Event::Join(1),
                Event::Answers(0),
                Event::Answers(1),
                Event::Passes,
                Event::Steps,
            ];
            while let Some(group) = next.pop() {
                if !seen.insert(group) {
                    continue;
                }
                if group.by_number {
                    return true;
                }
                next.extend(
                    events
                        .iter()
                        .filter_map(|event| group.after(*event, without)),
                );
            }
            false
        };
        assert!(!named_early(None));
        assert!(named_early(Some(Rule::Opening)));
    }
}

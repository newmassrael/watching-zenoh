// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! When a face asks its peer again for what it declares, after its link may have lost a declaration
//! ([`crate::driver_loop::IterationEvent::DeclarationsMissed`]).
//!
//! What the peer declared is marked unheard as it is asked, each declaration of it heard from then on
//! clears its own mark, and the end of the answer lets go of what is marked still: a retraction that
//! was lost. A link that loses a frame while it answers has answered nothing: the marks are taken
//! back, and the peer is asked again later, each time after twice the wait, up to the link's lease. A
//! peer that answers none of [`AT_THE_LEASE`] asks made at that pace is asked no more over the link,
//! and what it declared stays read as missing one.
//!
//! An answer that names a key by a number the link lost the key of is not whole either, and no ask
//! makes it so: a zenoh node says a key it numbered on a link once
//! (`zenoh/src/net/routing/dispatcher/resource.rs` @
//! `if let Some(expr_id) = ctx.local_expr_id {`). The link is then closed for a new one, over which
//! the peer numbers its keys anew ([`Turn::Reopen`]): at once the first time, and again after the
//! waits an unanswered ask is made again after, as often as those ([`Reopened`] counts them from
//! link to link), until an answer comes whole.
//!
//! A message that names its key by a number the peer is not known to have said the key of
//! ([`Reask::unread`]) lost that key's declaration, whatever else the link lost, and nothing the peer
//! sends by itself says the key again. The peer is asked for the key of that one number
//! ([`Turn::Name`]), which a node of this library answers with the key's declaration, or with its
//! retraction where it never made one ([`Said`]). A peer that answers nothing says its keys anew over
//! a new link alone, so a link this session dials again is closed for one, once for the peer
//! ([`Pace::reopens`]); over any other the peer is asked a few times more, and then its numbers
//! nobody said the key of are counted and no more. One number is asked for at a time, and what it was
//! asked for is waited for as long as an answer is, so a declaration its own message overtook settles
//! the ask before the link is closed for it.
//!
//! Only the steps are here, with no clock, link or table of their own: a dispatch says what the read
//! brought ([`Reask::gap`], [`Reask::hears`], [`Reask::unread`], [`Reask::said`]), and the look at the
//! face takes the step that is due ([`Reask::turn`]) and carries it out.

use crate::wire_id::ExprId;

/// How many asks at the longest wait go unanswered before the peer is asked no more over its link.
pub const AT_THE_LEASE: u8 = 4;

/// How long a step the link could not take waits to be taken again.
const RETRY_US: u64 = 10_000;

/// A failure count past every wait: the peer is asked no more.
const PAST_ALL: u8 = u8::MAX;

/// The Interest an ask for the key of the number 0 would be of: the ask of each other number is of
/// that many past it, so an answer that comes late is still told by its number. A session numbers
/// what it declares from 1 and never comes here.
const KEY_ASKS: u32 = 0xFFFE_0000;

/// What the asks of a link are paced by, read off it as each step is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    /// The first wait: the interval of the link's KeepAlives, in which a frame lost behind the last
    /// one shows.
    pub interval_us: u64,
    /// The longest wait: the lease the link is let go for once its peer is quiet.
    pub lease_us: u64,
    /// How long an ask waits past the last of its answer for the next.
    pub answer_us: u64,
    /// Whether a link closed here is made again: one this session dialled, or one to a node of a
    /// role that dials again. A peer whose link is closed for good is heard no more at all.
    pub reopens: bool,
}

impl Pace {
    /// The pace of a link of a KeepAlive each `interval_ms` and the lease `lease_ms`, whose peer's
    /// first declarations may keep quiet for `answer_ms`: no longer than the lease here, past which
    /// the link is let go.
    pub fn of_link(interval_ms: u64, lease_ms: u64, answer_ms: u64) -> Self {
        Self {
            interval_us: interval_ms.max(1).saturating_mul(1000),
            lease_us: lease_ms.saturating_mul(1000),
            answer_us: answer_ms.min(lease_ms).max(1).saturating_mul(1000),
            reopens: false,
        }
    }

    /// This pace, of a link that is made again once it is closed where `reopens` says so.
    pub fn reopening(self, reopens: bool) -> Self {
        Self { reopens, ..self }
    }

    /// The wait for the key of a number, after `failed` asks nothing answered.
    fn named_us(&self, failed: u8) -> u64 {
        1u64.checked_shl(u32::from(failed))
            .map_or(u64::MAX, |by| self.answer_us.saturating_mul(by))
            .min(self.lease_us.max(self.answer_us))
    }

    /// `times` doublings of the first wait, no bound on them.
    fn doubled(&self, times: u8) -> u64 {
        1u64.checked_shl(u32::from(times))
            .map_or(u64::MAX, |by| self.interval_us.saturating_mul(by))
    }

    /// The wait before the ask that follows `failed` unanswered ones.
    fn wait_us(&self, failed: u8) -> u64 {
        self.doubled(failed).min(self.lease_us)
    }

    /// Whether `failed` unanswered asks are [`AT_THE_LEASE`] of them made after the longest wait.
    fn spent(&self, failed: u8) -> bool {
        failed
            .checked_sub(AT_THE_LEASE)
            .is_some_and(|first| self.doubled(first) >= self.lease_us)
    }
}

/// Where a face stands in asking its peer again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
enum Step {
    /// Nothing was lost, or what was is heard again.
    #[default]
    Quiet,
    /// A frame was lost: the wait before the ask starts at the next look.
    Gapped,
    /// The ask is made at the due time.
    Waits,
    /// Asked: the answer comes, or is given up on at the due time.
    Asked,
    /// The answer came whole: what is marked still is to go.
    Answered,
    /// What is marked still goes.
    Sweeps,
    /// The peer is to be told that the ask ended.
    Ends,
    /// The link is closed for a new one at the due time.
    Reopens,
    /// The peer is asked no more over this link.
    Stopped,
    /// The peer is asked for the key of a number at the due time.
    Names,
    /// Asked for it: the answer came, or is given up on, at the due time.
    Named,
}

/// What the peer said of the number it was asked the key of ([`Reask::said`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// Its key, which is held from now on.
    Key,
    /// Its key, which the face's rows had no room for: no answer is held.
    Refused,
    /// That it stands for no key.
    None,
}

/// What a look is to carry out for a face ([`Reask::turn`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Nothing now.
    Idle,
    /// Mark what the peer declared and ask it: [`Reask::asked`] once the link took it, else
    /// [`Reask::unasked`], or [`Reask::stop`] where the link carries no such ask.
    Ask,
    /// Take the marks back: the peer did not answer.
    Unmark,
    /// Let go of what is marked still, then [`Reask::swept`].
    Sweep,
    /// Tell the peer the ask of this id ended: [`Reask::ended`] once told, [`Reask::put_off`] where
    /// the link had no room.
    End(u32),
    /// Close the link for a new one, the `n`th in a row ([`Reopened`]): [`Reask::stop`] once it is,
    /// [`Reask::put_off`] where another holds the link.
    Reopen(u8),
    /// Ask the peer for the key of this number: [`Reask::asked_key`] once the link took it,
    /// [`Reask::put_off`] where it had no room, and [`Reask::named`] where the key is known by now
    /// or the link carries no such ask.
    Name(ExprId),
    /// The wait for the key of this number is over: [`Reask::named`].
    Named(ExprId),
}

/// How often in a row the links to one peer were closed for new ones ([`Turn::Reopen`]), kept in a
/// word that outlives each link: the count in its low byte beside a mark of the peer's zid, zero for
/// none. Two peers of one mark share a count, which spaces their links' closings further apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reopened(u32);

impl Reopened {
    /// The links to the peer `zid` were closed `times` in a row.
    pub fn of(zid: &[u8], times: u8) -> Self {
        // FNV-1a.
        let mark = zid.iter().fold(0x811c_9dc5_u32, |mark, byte| {
            (mark ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
        });
        Self((mark << 8) | u32::from(times))
    }

    /// What the word `word` counts ([`Self::word`]).
    pub const fn read(word: u32) -> Self {
        Self(word)
    }

    /// The word that counts this.
    pub const fn word(self) -> u32 {
        self.0
    }

    /// How often in a row, where the word counts the links to the peer `zid`.
    pub fn times(self, zid: &[u8]) -> Option<u8> {
        let [.., times] = self.0.to_be_bytes();
        (times != 0 && self == Self::of(zid, times)).then_some(times)
    }
}

/// Where a face stands in asking its peer again for what it declares. Its empty value is
/// a face whose link lost nothing. See the module.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reask {
    /// When the step is due, on the session's clock.
    due_us: u64,
    /// The id of the last ask, 0 before the first.
    id: u32,
    /// How many asks in a row went unanswered.
    failed: u8,
    /// How many links to the peer in a row were closed for a new one before this one.
    reopened: u8,
    at: Step,
    marks: Marks,
}

/// What a face remembers beside its step, a bit each: a row keeps one byte of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Marks(u8);

impl Marks {
    /// The peer is to be asked again once the last ask is ended.
    const AGAIN: Self = Self(1);
    /// Some of the answer came since the due time was last set.
    const HEARD: Self = Self(2);
    /// The link lost a frame.
    const LOST: Self = Self(4);
    /// The answer named a key by a number the peer never said the key of.
    const UNKNOWN: Self = Self(8);
    /// The number last asked for stands for no key, as the peer said.
    const NONE: Self = Self(16);
    /// No number is asked for over this link any more.
    const DEAF: Self = Self(32);
    /// The peer was asked no more ([`Step::Stopped`]) before the number was asked for.
    const STOOD: Self = Self(64);
    /// A declaration was let go of with the number it named.
    const DECLARED: Self = Self(128);

    fn has(self, mark: Self) -> bool {
        self.0 & mark.0 != 0
    }

    fn set(&mut self, mark: Self) {
        self.0 |= mark.0;
    }

    /// Whether it stood; it stands no more.
    fn take(&mut self, mark: Self) -> bool {
        let stood = self.has(mark);
        self.0 &= !mark.0;
        stood
    }
}

/// The id of the Interest that asks for the key of `number`.
pub fn key_ask(number: ExprId) -> u64 {
    u64::from(KEY_ASKS | u32::from(number))
}

impl Reask {
    /// The link may have lost a declaration. Whether the marks of an ask under way are to be taken
    /// back: its answer may be what was lost.
    #[must_use]
    pub fn gap(&mut self) -> bool {
        self.marks.set(Marks::LOST);
        match self.at {
            Step::Quiet | Step::Gapped | Step::Waits => {
                self.at = Step::Gapped;
                self.due_us = 0;
                false
            }
            Step::Asked | Step::Answered => {
                self.fail();
                true
            }
            // What the answer left marked is gone whatever is lost after it.
            Step::Sweeps | Step::Ends | Step::Names | Step::Named => {
                self.marks.set(Marks::AGAIN);
                false
            }
            Step::Reopens | Step::Stopped => false,
        }
    }

    /// The peer named a key by a number it is not known to have said the key of, in a declaration
    /// under the Interest `named`. In the answer of the ask under way it says that no answer brings
    /// the key. In any other declaration the peer is asked again for what it declares, as after a
    /// loss where the link is known to have lost a frame, and at once where `gaps_told` says that a
    /// lost frame is told of nowhere ([`Self::gap`]). On a link that tells of them and lost none it
    /// is the peer's own doing, and nothing follows. Whether the marks are to be taken back, as
    /// [`Self::gap`] says it.
    #[must_use]
    pub fn unknown_number(&mut self, named: Option<u64>, gaps_told: bool) -> bool {
        if self.at == Step::Asked && self.names(named) {
            self.marks.set(Marks::UNKNOWN);
            return false;
        }
        if self.marks.has(Marks::LOST) {
            return self.gap();
        }
        if gaps_told {
            return false;
        }
        let first = !self.marks.has(Marks::DECLARED);
        self.marks.set(Marks::DECLARED);
        match self.at {
            Step::Quiet => self.asks_now(),
            Step::Stopped if first => self.asks_now(),
            Step::Names | Step::Named if first => {
                let _ = self.marks.take(Marks::STOOD);
            }
            _ => {}
        }
        false
    }

    /// A message was let go of for its key's `number`, which the peer is not known to have said the
    /// key of: the peer is asked for that key, at once. Not where a number is asked for by now or an
    /// ask for what the peer declares is out, nor where the peer said that this one stands for none:
    /// the next message to name it comes here again.
    pub fn unread(&mut self, number: ExprId) {
        let id = KEY_ASKS | u32::from(number);
        let none = self.marks.has(Marks::NONE);
        if self.marks.has(Marks::DEAF) || (none && id == self.id) {
            return;
        }
        match self.at {
            // After a number that stands for none, no sooner than the due time that left.
            Step::Quiet if none => {}
            Step::Quiet => self.due_us = 0,
            Step::Stopped => {
                self.marks.set(Marks::STOOD);
                self.failed = 0;
                if !none {
                    self.due_us = 0;
                }
            }
            Step::Gapped | Step::Waits => {
                self.marks.set(Marks::AGAIN);
                self.due_us = 0;
            }
            _ => return,
        }
        let _ = self.marks.take(Marks::NONE);
        self.id = id;
        self.at = Step::Names;
    }

    /// The peer declared or took back the key of `number`: whether that is what it was asked for, and
    /// the next look settles it.
    pub fn said(&mut self, number: ExprId, said: Said) -> bool {
        let asked =
            matches!(self.at, Step::Names | Step::Named) && self.id == KEY_ASKS | u32::from(number);
        if asked {
            self.at = Step::Named;
            self.due_us = 0;
            match said {
                Said::Key => {}
                Said::Refused => self.marks.set(Marks::DEAF),
                Said::None => self.marks.set(Marks::NONE),
            }
        }
        asked
    }

    /// The number asked for, or waited for the key of.
    fn number(&self) -> ExprId {
        let [_, _, high, low] = self.id.to_be_bytes();
        ExprId::from_be_bytes([high, low])
    }

    /// The number whose key is asked for, or waited for: `None` where the next step is for what the
    /// peer declares.
    pub fn asked_number(&self) -> Option<ExprId> {
        self.asks_a_number().then(|| self.number())
    }

    /// Whether a step for the key of a number is next ([`Self::asked_number`]).
    #[inline(always)]
    pub fn asks_a_number(&self) -> bool {
        matches!(self.at, Step::Names | Step::Named)
    }

    /// The link took the ask for the key of a number at `now_us`, or carries none: either way what is
    /// to come of it comes within the wait for an answer, the number's own declaration among it.
    pub fn asked_key(&mut self, now_us: u64, pace: &Pace) {
        self.at = Step::Named;
        self.due_us = now_us.saturating_add(pace.named_us(self.failed));
    }

    /// What the ask for the key of a number came to at `now_us`, the key `known` by now or not. One
    /// not known has the link closed for a new one where that is made again and none was closed
    /// before it, else the peer is asked again until its asks are spent. Whether that was the last:
    /// no number is asked for over this link any more.
    pub fn named(&mut self, known: bool, now_us: u64, pace: &Pace) -> bool {
        let none = self.marks.has(Marks::NONE);
        let settled = known || none || self.marks.has(Marks::DEAF);
        if !settled {
            if pace.reopens && self.reopened == 0 {
                self.at = Step::Reopens;
                self.due_us = now_us;
                return false;
            }
            self.failed = self.failed.saturating_add(1);
            if !pace.spent(self.failed) {
                self.at = Step::Names;
                self.due_us = now_us;
                return false;
            }
            self.marks.set(Marks::DEAF);
        }
        self.failed = 0;
        self.goes_on(now_us, pace);
        if none && matches!(self.at, Step::Quiet | Step::Stopped) {
            self.due_us = now_us.saturating_add(pace.interval_us);
        }
        !settled
    }

    /// Go on from where the ask for a number was made.
    fn goes_on(&mut self, now_us: u64, pace: &Pace) {
        let again = self.marks.take(Marks::AGAIN);
        if self.marks.take(Marks::STOOD) {
            self.stop();
        } else if self.marks.has(Marks::DECLARED) && !self.marks.has(Marks::LOST) {
            self.asks_now();
        } else if again {
            self.wait(now_us, pace);
        } else {
            self.at = Step::Quiet;
        }
    }

    /// Ask for what the peer declares at the next look.
    fn asks_now(&mut self) {
        self.at = Step::Waits;
        self.due_us = 0;
    }

    /// Whether the link is to be closed for a new one for a declaration that was let go of, whose
    /// peer did not say it again: the link is made again, and none was closed before it. A link known
    /// to have lost a frame is asked over as often as its waits say instead.
    fn reopens_for_declared(&self, pace: &Pace) -> bool {
        self.marks.has(Marks::DECLARED)
            && !self.marks.has(Marks::LOST)
            && pace.reopens
            && self.reopened == 0
    }

    /// The link carries no ask for what its peer declares: the peer is asked no more, or the link is
    /// closed for a new one at `now_us` for what was let go of.
    pub fn unaskable(&mut self, now_us: u64, pace: &Pace) {
        if self.reopens_for_declared(pace) {
            self.at = Step::Reopens;
            self.due_us = now_us;
        } else {
            self.stop();
        }
    }

    /// The links to the peer were closed `times` in a row for a new one, this one, before it.
    pub fn reopened(&mut self, times: u8) {
        self.reopened = times;
    }

    /// The peer declared under the Interest `named`: the end of its answer (`ends`), or an entity,
    /// under the id 0 where `unnumbered`. Whether the marks are to be taken back: an answer under no
    /// id clears no mark, so the peer is asked no more, and one that named a number nobody said the
    /// key of ([`Self::unknown_number`]) is not whole.
    #[must_use]
    pub fn hears(&mut self, named: Option<u64>, ends: bool, unnumbered: bool) -> bool {
        // The answer to an ask for a number ended: its key came with it or does not come.
        if ends && self.at == Step::Named && self.names(named) {
            self.due_us = 0;
        }
        if self.at != Step::Asked || !self.names(named) {
            return false;
        }
        if ends && self.marks.has(Marks::UNKNOWN) {
            self.at = Step::Ends;
            self.due_us = 0;
            return true;
        }
        if ends {
            self.at = Step::Answered;
            self.due_us = 0;
        } else if unnumbered {
            self.fail();
            self.failed = PAST_ALL;
            return true;
        } else {
            self.marks.set(Marks::HEARD);
        }
        false
    }

    /// Whether `named` is the last ask's Interest: what an answer to it brings is news, as what the
    /// link lost would have been.
    #[inline]
    pub fn names(&self, named: Option<u64>) -> bool {
        self.id != 0 && named == Some(u64::from(self.id))
    }

    /// When a look is to take the next step, none where nothing is asked.
    #[inline]
    pub fn due_us(&self) -> Option<u64> {
        (!matches!(self.at, Step::Quiet | Step::Stopped)).then_some(self.due_us)
    }

    /// The step due at `now_us`.
    pub fn turn(&mut self, now_us: u64, pace: &Pace) -> Turn {
        if self.due_us().is_none_or(|due_us| now_us < due_us) {
            return Turn::Idle;
        }
        match self.at {
            Step::Quiet | Step::Stopped => Turn::Idle,
            Step::Gapped => {
                self.wait(now_us, pace);
                Turn::Idle
            }
            Step::Waits => Turn::Ask,
            Step::Asked if self.marks.take(Marks::HEARD) => {
                self.due_us = now_us.saturating_add(pace.answer_us);
                Turn::Idle
            }
            Step::Asked => {
                self.fail();
                Turn::Unmark
            }
            Step::Answered | Step::Sweeps => {
                self.at = Step::Sweeps;
                (self.failed, self.reopened) = (0, 0);
                let _ = self.marks.take(Marks::AGAIN);
                let _ = self.marks.take(Marks::DECLARED);
                Turn::Sweep
            }
            Step::Ends => Turn::End(self.id),
            Step::Reopens => Turn::Reopen(self.reopened.saturating_add(1)),
            Step::Names => Turn::Name(self.number()),
            Step::Named => Turn::Named(self.number()),
        }
    }

    /// The link took the ask `id` at `now_us`.
    pub fn asked(&mut self, id: u32, now_us: u64, pace: &Pace) {
        *self = Self {
            due_us: now_us.saturating_add(pace.answer_us),
            id,
            failed: self.failed,
            reopened: self.reopened,
            at: Step::Asked,
            marks: Marks(self.marks.0 & (Marks::LOST.0 | Marks::DEAF.0 | Marks::DECLARED.0)),
        };
    }

    /// The link had no room for the ask: as one unanswered, with nothing to end. Whether the peer is
    /// asked no more.
    pub fn unasked(&mut self, now_us: u64, pace: &Pace) -> bool {
        self.fail();
        self.ended(now_us, pace)
    }

    /// The peer of this link is not to be asked, or no id is left to ask it under.
    pub fn stop(&mut self) {
        self.at = Step::Stopped;
    }

    /// Everything marked is gone.
    pub fn swept(&mut self) {
        if self.at == Step::Sweeps {
            self.at = Step::Ends;
            self.due_us = 0;
        }
    }

    /// The link could not take the step due at `now_us`: it is taken again a little later.
    pub fn put_off(&mut self, now_us: u64) {
        self.due_us = now_us.saturating_add(RETRY_US);
    }

    /// The ask is ended: the peer is asked again where it did not answer, or where the link lost a
    /// frame since, and the link is closed for a new one where the answer named a number nobody said
    /// the key of. Whether it is asked no more, its unanswered asks, or its closed links, spent.
    pub fn ended(&mut self, now_us: u64, pace: &Pace) -> bool {
        if self.marks.take(Marks::UNKNOWN) {
            let closed_for_declared =
                !self.marks.has(Marks::LOST) && (!pace.reopens || self.reopened != 0);
            if closed_for_declared || pace.spent(self.reopened) {
                self.stop();
                return true;
            }
            self.at = Step::Reopens;
            let wait_us = self.reopened.checked_sub(1).map_or(0, |n| pace.wait_us(n));
            self.due_us = now_us.saturating_add(wait_us);
            return false;
        }
        if !self.marks.take(Marks::AGAIN) {
            self.at = Step::Quiet;
            return false;
        }
        if self.reopens_for_declared(pace) {
            self.at = Step::Reopens;
            self.due_us = now_us;
            return false;
        }
        if pace.spent(self.failed) {
            self.stop();
            return true;
        }
        self.wait(now_us, pace);
        false
    }

    /// The ask under way got no answer to go by: it is ended, and made again.
    fn fail(&mut self) {
        self.failed = self.failed.saturating_add(1);
        self.marks.set(Marks::AGAIN);
        self.at = Step::Ends;
        self.due_us = 0;
    }

    /// Ask after the wait the unanswered asks have come to.
    fn wait(&mut self, now_us: u64, pace: &Pace) {
        self.at = Step::Waits;
        self.due_us = now_us.saturating_add(pace.wait_us(self.failed));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTERVAL_US: u64 = 2_500_000;
    const LEASE_US: u64 = 10_000_000;
    const ANSWER_US: u64 = 1_000_000;

    fn pace() -> Pace {
        Pace::of_link(2_500, 10_000, 1_000)
    }

    /// A face that asked under `id` for the first time after a loss at time 0, and when.
    fn asking(id: u32) -> (Reask, u64) {
        let mut reask = Reask::default();
        assert!(!reask.gap(), "nothing is marked before the first ask");
        assert_eq!(reask.turn(0, &pace()), Turn::Idle);
        assert_eq!(reask.due_us(), Some(INTERVAL_US));
        assert_eq!(reask.turn(INTERVAL_US - 1, &pace()), Turn::Idle);
        assert_eq!(reask.turn(INTERVAL_US, &pace()), Turn::Ask);
        reask.asked(id, INTERVAL_US, &pace());
        (reask, INTERVAL_US)
    }

    /// A number nobody said the key of, named in the answer, has the ask ended, nothing swept and
    /// the link closed for a new one, at once the first time and after the longer waits next, until
    /// they are spent. Turned red by an answer whole for its end alone, and by a count with no last.
    #[test]
    fn an_answer_that_names_an_unknown_number_reopens_the_link() {
        for (before, wait_us) in [
            (0, Some(0)),
            (1, Some(INTERVAL_US)),
            (2, Some(2 * INTERVAL_US)),
            (3, Some(LEASE_US)),
            (5, Some(LEASE_US)),
            (6, None),
        ] {
            let (mut reask, at) = asking(7);
            reask.reopened(before);
            assert!(!reask.hears(Some(7), false, false));
            assert!(
                !reask.unknown_number(Some(7), true),
                "the answer comes still"
            );
            assert!(reask.hears(Some(7), true, false), "the marks go back");
            assert_eq!(reask.turn(at, &pace()), Turn::End(7), "{before}");
            assert_eq!(reask.ended(at, &pace()), wait_us.is_none(), "{before}");
            assert_eq!(reask.due_us(), wait_us.map(|wait_us| at + wait_us));
            if let Some(wait_us) = wait_us {
                assert!(!reask.gap(), "a loss past it changes nothing");
                assert_eq!(
                    reask.turn(at + wait_us, &pace()),
                    Turn::Reopen(before + 1),
                    "{before}"
                );
                reask.stop();
                assert_eq!(reask.due_us(), None, "once");
            }
        }
    }

    /// A number nobody said the key of, named in no answer, is nothing on a link that lost no
    /// frame, and has the peer asked on one that did, a whole answer since or not. Turned red by a
    /// link that forgets its loss with the answer.
    #[test]
    fn an_unknown_number_has_the_peer_asked_where_the_link_lost_a_frame() {
        let mut clean = Reask::default();
        assert!(!clean.unknown_number(None, true));
        assert_eq!(clean, Reask::default(), "CONTROL: nothing was lost");
        let (mut reask, at) = asking(7);
        assert!(!reask.hears(Some(7), true, false));
        assert_eq!(reask.turn(at, &pace()), Turn::Sweep);
        reask.swept();
        assert_eq!(reask.turn(at, &pace()), Turn::End(7));
        assert!(!reask.ended(at, &pace()));
        assert_eq!(reask.due_us(), None, "CONTROL: answered whole");
        assert!(!reask.unknown_number(None, true));
        assert_eq!(reask.turn(at, &pace()), Turn::Idle);
        assert_eq!(reask.turn(at + INTERVAL_US, &pace()), Turn::Ask);
        reask.asked(8, at + INTERVAL_US, &pace());
        assert!(
            reask.unknown_number(None, true),
            "beside the answer: as a loss"
        );
    }

    /// A face that asked for the key of the number 5 at time 0.
    fn asking_for_five(pace: &Pace) -> Reask {
        let mut reask = Reask::default();
        reask.unread(5);
        assert_eq!(reask.turn(0, pace), Turn::Name(5));
        reask.asked_key(0, pace);
        assert_eq!(reask.due_us(), Some(ANSWER_US));
        reask
    }

    /// A number nobody said the key of has the peer asked for its key at once and once, whatever
    /// names it or another meanwhile, and the key ends the ask before its end does. Turned red by an
    /// ask made after a wait, and by one made for each message.
    #[test]
    fn a_number_unread_is_asked_for_once_until_its_key_comes() {
        let mut reask = asking_for_five(&pace());
        assert!(reask.names(Some(key_ask(5))), "its own Interest");
        reask.unread(5);
        reask.unread(6);
        assert_eq!(reask.turn(ANSWER_US - 1, &pace()), Turn::Idle);
        assert!(!reask.said(6, Said::Key), "another number's");
        assert!(!reask.hears(Some(key_ask(6)), true, false));
        assert_eq!(reask.due_us(), Some(ANSWER_US), "CONTROL: not its answer");
        assert!(reask.said(5, Said::Key));
        assert_eq!(reask.turn(1, &pace()), Turn::Named(5));
        assert!(!reask.named(true, 1, &pace()));
        assert_eq!(reask.due_us(), None);
        reask.unread(6);
        assert_eq!(reask.turn(1, &pace()), Turn::Name(6), "the next one");
    }

    /// A number the peer says stands for no key is asked for no more, and another one after the
    /// first wait alone. Turned red by a face that asks for it again.
    #[test]
    fn a_number_that_stands_for_no_key_is_asked_for_no_more() {
        let mut reask = asking_for_five(&pace().reopening(true));
        assert!(reask.said(5, Said::None));
        assert_eq!(reask.turn(1, &pace()), Turn::Named(5));
        assert!(!reask.named(false, 1, &pace().reopening(true)));
        assert_eq!(reask.due_us(), None);
        reask.unread(5);
        assert_eq!(reask.due_us(), None, "said once");
        reask.unread(6);
        assert_eq!(reask.due_us(), Some(1 + INTERVAL_US));
    }

    /// A link made again is closed for the key of a number once nothing answered for it, within the
    /// wait for an answer and not before; one whose peer had a link closed for it before is not, nor
    /// is one that is not made again: the peer is asked until its asks are spent and no number is
    /// asked for after. Turned red by a link closed whoever makes it again, or at each number.
    #[test]
    fn a_peer_that_answers_for_no_number_has_its_link_closed_once() {
        let again = pace().reopening(true);
        let mut reask = asking_for_five(&again);
        assert_eq!(reask.turn(ANSWER_US - 1, &again), Turn::Idle);
        assert_eq!(reask.turn(ANSWER_US, &again), Turn::Named(5));
        assert!(!reask.named(false, ANSWER_US, &again));
        assert_eq!(reask.turn(ANSWER_US, &again), Turn::Reopen(1));

        for (pace, before) in [(again, 1), (pace(), 0)] {
            let mut reask = asking_for_five(&pace);
            reask.reopened(before);
            let mut asked = 1;
            loop {
                let now = reask.due_us().expect("an ask is out");
                assert_eq!(reask.turn(now, &pace), Turn::Named(5));
                if reask.named(false, now, &pace) {
                    break;
                }
                assert_eq!(reask.turn(now, &pace), Turn::Name(5));
                reask.asked_key(now, &pace);
                asked += 1;
            }
            assert_eq!(asked, 6, "as many as an ask for what it declares");
            assert_eq!(reask.due_us(), None);
            reask.unread(6);
            assert_eq!(reask.due_us(), None, "no number after");
        }
    }

    /// A key the face had no room for closes no link and is asked for no more, nor is another.
    #[test]
    fn a_key_with_no_room_ends_the_asks_for_numbers() {
        let again = pace().reopening(true);
        let mut reask = asking_for_five(&again);
        assert!(reask.said(5, Said::Refused));
        assert_eq!(reask.turn(1, &again), Turn::Named(5));
        assert!(!reask.named(false, 1, &again), "the refusal was told");
        reask.unread(6);
        assert_eq!(reask.due_us(), None);
    }

    /// An ask for a number leaves what it was made beside: a wait for the ask of a loss starts over
    /// after it, and a peer asked no more is asked no more. Turned red by a face that forgets the
    /// loss, or asks a peer again it gave up on.
    #[test]
    fn an_ask_for_a_number_goes_on_from_where_it_was_made() {
        let mut reask = Reask::default();
        assert!(!reask.gap());
        reask.unread(5);
        assert_eq!(reask.turn(0, &pace()), Turn::Name(5));
        reask.asked_key(0, &pace());
        assert!(!reask.gap(), "nothing is marked");
        assert!(!reask.named(true, 7, &pace()));
        assert_eq!(reask.due_us(), Some(7 + INTERVAL_US));
        assert_eq!(reask.turn(7 + INTERVAL_US, &pace()), Turn::Ask);
        reask.stop();
        reask.unread(6);
        assert_eq!(reask.turn(8, &pace()), Turn::Name(6));
        assert!(!reask.named(true, 8, &pace()));
        assert_eq!(reask.due_us(), None);
    }

    /// Where no lost frame is told of, a declaration by a number nobody said the key of has the peer
    /// asked at once for what it declares, and one that does not answer has a link that is made again
    /// closed, once. Turned red by a face that waits for a loss to be told.
    #[test]
    fn a_declaration_by_an_unread_number_has_the_peer_asked_at_once() {
        let again = pace().reopening(true);
        let mut reask = Reask::default();
        assert!(!reask.unknown_number(None, false));
        assert_eq!(reask.turn(0, &again), Turn::Ask);
        reask.asked(7, 0, &again);
        let mut answered = reask;
        assert!(!answered.hears(Some(7), true, false));
        assert_eq!(answered.turn(1, &again), Turn::Sweep);
        answered.swept();
        assert!(!answered.ended(1, &again));
        assert_eq!(answered.due_us(), None, "said again");

        assert_eq!(reask.turn(ANSWER_US, &again), Turn::Unmark);
        let mut kept = reask;
        assert!(!reask.ended(ANSWER_US, &again));
        assert_eq!(reask.turn(ANSWER_US, &again), Turn::Reopen(1));
        assert!(!kept.ended(ANSWER_US, &pace()), "not made again: asked on");
        assert_eq!(kept.due_us(), Some(ANSWER_US + 2 * INTERVAL_US));
    }

    /// A link that carries no ask for what its peer declares is closed for a declaration let go of
    /// where it is made again, once, and otherwise asks nothing more.
    #[test]
    fn a_link_with_no_ask_is_closed_for_a_declaration_or_left() {
        for (reopens, before, closed) in [(true, 0, true), (true, 1, false), (false, 0, false)] {
            let pace = pace().reopening(reopens);
            let mut reask = Reask::default();
            assert!(!reask.unknown_number(None, false));
            reask.reopened(before);
            assert_eq!(reask.turn(0, &pace), Turn::Ask);
            reask.unaskable(0, &pace);
            let next = if closed { Turn::Reopen(1) } else { Turn::Idle };
            assert_eq!(reask.turn(0, &pace), next, "{reopens} {before}");
            if !closed {
                assert!(!reask.unknown_number(None, false));
                assert_eq!(reask.due_us(), None, "once");
            }
        }
    }

    /// The count of a peer's closed links is read for that peer alone, and a word of none for no one.
    #[test]
    fn a_count_of_closed_links_is_its_peers_alone() {
        let kept = Reopened::read(Reopened::of(&[1, 2], 3).word());
        assert_eq!(kept.times(&[1, 2]), Some(3));
        assert_eq!(kept.times(&[2, 1]), None);
        assert_eq!(Reopened::default().times(&[1, 2]), None);
        assert_eq!(Reopened::default().times(&[]), None);
    }

    /// The empty value asks nothing, and a face pays 16 bytes for its own.
    #[test]
    fn the_empty_value_asks_nothing() {
        assert_eq!(core::mem::size_of::<Reask>(), 16);
        let mut empty = Reask::default();
        assert_eq!(empty.due_us(), None);
        assert_eq!(empty.turn(u64::MAX, &pace()), Turn::Idle);
        assert!(!empty.names(Some(0)), "no ask has the id 0");
    }

    /// An answer that comes whole sweeps once, ends the ask and leaves nothing due.
    #[test]
    fn a_whole_answer_is_swept_and_ended() {
        let (mut reask, at) = asking(7);
        assert!(!reask.hears(Some(7), false, false));
        assert!(!reask.hears(Some(7), true, false));
        assert_eq!(reask.turn(at, &pace()), Turn::Sweep);
        reask.swept();
        assert_eq!(reask.turn(at, &pace()), Turn::End(7));
        reask.put_off(at);
        assert_eq!(reask.turn(at, &pace()), Turn::Idle, "the link had no room");
        assert_eq!(reask.turn(at + RETRY_US, &pace()), Turn::End(7));
        assert!(!reask.ended(at + RETRY_US, &pace()));
        assert_eq!(reask.due_us(), None);
        assert!(reask.names(Some(7)), "what comes late is news still");
    }

    /// Each declaration of the answer puts the end of the wait off; another Interest's does not.
    #[test]
    fn an_answer_still_coming_is_waited_for() {
        let (mut reask, at) = asking(7);
        assert!(!reask.hears(Some(7), false, false));
        assert_eq!(reask.turn(at + ANSWER_US, &pace()), Turn::Idle);
        assert!(!reask.hears(Some(8), true, false), "another's end");
        assert!(!reask.hears(None, false, false), "a declaration unasked");
        assert_eq!(reask.turn(at + 2 * ANSWER_US, &pace()), Turn::Unmark);
    }

    /// A peer that never answers is asked at doubled waits up to the lease and four times at it,
    /// then no more, whatever is lost after.
    #[test]
    fn a_silent_peer_is_asked_at_growing_waits_and_then_no_more() {
        let (mut reask, mut now) = asking(1);
        for (id, wait) in (2..).zip([2 * INTERVAL_US, LEASE_US, LEASE_US, LEASE_US, LEASE_US]) {
            now += ANSWER_US;
            assert_eq!(reask.turn(now, &pace()), Turn::Unmark);
            assert_eq!(reask.turn(now, &pace()), Turn::End(id - 1));
            assert!(!reask.ended(now, &pace()), "before ask {id}");
            now += wait;
            assert_eq!(reask.due_us(), Some(now), "ask {id}");
            assert_eq!(reask.turn(now, &pace()), Turn::Ask);
            reask.asked(id, now, &pace());
        }
        now += ANSWER_US;
        assert_eq!(reask.turn(now, &pace()), Turn::Unmark);
        assert_eq!(reask.turn(now, &pace()), Turn::End(6));
        assert!(reask.ended(now, &pace()), "the sixth was the last");
        assert!(!reask.gap());
        assert_eq!(reask.due_us(), None);
    }

    /// An answer forgives the asks before it that went unanswered.
    #[test]
    fn an_answer_starts_the_waits_over() {
        let (mut reask, at) = asking(1);
        let mut now = at + ANSWER_US;
        assert_eq!(reask.turn(now, &pace()), Turn::Unmark);
        assert!(!reask.ended(now, &pace()));
        now = reask.due_us().expect("asked again");
        assert_eq!(reask.turn(now, &pace()), Turn::Ask);
        reask.asked(2, now, &pace());
        assert!(!reask.hears(Some(2), true, false));
        assert_eq!(reask.turn(now, &pace()), Turn::Sweep);
        reask.swept();
        assert!(!reask.ended(now, &pace()));
        assert!(!reask.gap());
        assert_eq!(reask.turn(now, &pace()), Turn::Idle);
        assert_eq!(reask.due_us(), Some(now + INTERVAL_US));
    }

    /// A loss during the answer, or behind its end before it is swept, takes the marks back and asks
    /// again; one after the sweep began asks again and takes back nothing.
    #[test]
    fn a_loss_asks_again() {
        for ended in [false, true] {
            let (mut reask, at) = asking(1);
            if ended {
                assert!(!reask.hears(Some(1), true, false));
            }
            assert!(reask.gap(), "the marks go, ended: {ended}");
            assert_eq!(reask.turn(at, &pace()), Turn::End(1));
            assert!(!reask.ended(at, &pace()));
            assert_eq!(reask.due_us(), Some(at + 2 * INTERVAL_US));
        }
        let (mut reask, at) = asking(1);
        assert!(!reask.hears(Some(1), true, false));
        assert_eq!(reask.turn(at, &pace()), Turn::Sweep);
        assert!(!reask.gap());
        reask.swept();
        assert_eq!(reask.turn(at, &pace()), Turn::End(1));
        assert!(!reask.ended(at, &pace()));
        assert_eq!(reask.due_us(), Some(at + INTERVAL_US));
    }

    /// A loss during the wait before an ask starts the wait over.
    #[test]
    fn a_loss_before_the_ask_starts_its_wait_over() {
        let mut reask = Reask::default();
        assert!(!reask.gap());
        assert_eq!(reask.turn(0, &pace()), Turn::Idle);
        assert!(!reask.gap());
        assert_eq!(reask.turn(INTERVAL_US, &pace()), Turn::Idle);
        assert_eq!(reask.due_us(), Some(2 * INTERVAL_US));
    }

    /// An answer under no id of its own cannot be told from the marks: they go, and the peer is asked
    /// no more.
    #[test]
    fn an_answer_under_no_id_is_the_last() {
        let (mut reask, at) = asking(3);
        assert!(reask.hears(Some(3), false, true));
        assert_eq!(reask.turn(at, &pace()), Turn::End(3));
        assert!(reask.ended(at, &pace()));
        assert_eq!(reask.due_us(), None);
    }

    /// An ask the link had no room for counts as one unanswered.
    #[test]
    fn an_ask_with_no_room_waits_longer() {
        let mut reask = Reask::default();
        assert!(!reask.gap());
        assert_eq!(reask.turn(0, &pace()), Turn::Idle);
        assert_eq!(reask.turn(INTERVAL_US, &pace()), Turn::Ask);
        assert!(!reask.unasked(INTERVAL_US, &pace()));
        assert_eq!(reask.due_us(), Some(3 * INTERVAL_US));
        reask.stop();
        assert_eq!(reask.due_us(), None);
    }

    /// The wait for an answer is no longer than the lease, and a lease of no time stops the asks
    /// after four.
    #[test]
    fn the_pace_is_held_to_the_lease() {
        assert_eq!(Pace::of_link(5, 20, u64::MAX).answer_us, 20_000);
        let none = Pace::of_link(0, 0, 0);
        assert_eq!((none.interval_us, none.answer_us), (1000, 1000));
        assert_eq!(none.wait_us(3), 0);
        assert!(!none.spent(3));
        assert!(none.spent(4));
        assert!(pace().spent(PAST_ALL));
    }
}

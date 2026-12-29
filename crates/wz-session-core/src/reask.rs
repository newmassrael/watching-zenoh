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
//! Only the steps are here, with no clock, link or table of their own: a dispatch says what the read
//! brought ([`Reask::gap`], [`Reask::hears`]), and the look at the face takes the step that is due
//! ([`Reask::turn`]) and carries it out.

/// How many asks at the longest wait go unanswered before the peer is asked no more over its link.
pub const AT_THE_LEASE: u8 = 4;

/// How long a step the link could not take waits to be taken again.
const RETRY_US: u64 = 10_000;

/// A failure count past every wait: the peer is asked no more.
const PAST_ALL: u8 = u8::MAX;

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
        }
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
            Step::Sweeps | Step::Ends => {
                self.marks.set(Marks::AGAIN);
                false
            }
            Step::Reopens | Step::Stopped => false,
        }
    }

    /// The peer named a key by a number it is not known to have said the key of, in a declaration
    /// under the Interest `named`. On a link that lost no frame that is the peer's own doing, and
    /// nothing follows. On one that did, the key was lost: in the answer of the ask under way it says
    /// that no answer brings the key, and in any other declaration the peer is asked, as after a loss.
    /// Whether the marks are to be taken back, as [`Self::gap`] says it.
    #[must_use]
    pub fn unknown_number(&mut self, named: Option<u64>) -> bool {
        if !self.marks.has(Marks::LOST) {
            return false;
        }
        if self.at == Step::Asked && self.names(named) {
            self.marks.set(Marks::UNKNOWN);
            return false;
        }
        self.gap()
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
                Turn::Sweep
            }
            Step::Ends => Turn::End(self.id),
            Step::Reopens => Turn::Reopen(self.reopened.saturating_add(1)),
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
            marks: Marks::LOST,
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
            if pace.spent(self.reopened) {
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
            assert!(!reask.unknown_number(Some(7)), "the answer comes still");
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
        assert!(!clean.unknown_number(None));
        assert_eq!(clean, Reask::default(), "CONTROL: nothing was lost");
        let (mut reask, at) = asking(7);
        assert!(!reask.hears(Some(7), true, false));
        assert_eq!(reask.turn(at, &pace()), Turn::Sweep);
        reask.swept();
        assert_eq!(reask.turn(at, &pace()), Turn::End(7));
        assert!(!reask.ended(at, &pace()));
        assert_eq!(reask.due_us(), None, "CONTROL: answered whole");
        assert!(!reask.unknown_number(None));
        assert_eq!(reask.turn(at, &pace()), Turn::Idle);
        assert_eq!(reask.turn(at + INTERVAL_US, &pace()), Turn::Ask);
        reask.asked(8, at + INTERVAL_US, &pace());
        assert!(reask.unknown_number(None), "beside the answer: as a loss");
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

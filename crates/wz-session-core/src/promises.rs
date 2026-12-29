// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a publish sent under promises keeps of its faces between asking them for room and sending
//! to them: each face's promise ([`Promises`]) and what its link's egress gate answered
//! ([`Verdicts`]), each at the face's place.
//!
//! A face's send state is the transport's (layer L2 of `docs/c-abi-architecture.md`), so it is kept
//! here and not in an engine: the engine asks its links and makes the sends, and what a promise
//! holds is its own (the parameter `H`). The decision over the answers is
//! [`crate::atomic_tx`]'s.

use core::mem::MaybeUninit;

use crate::handed::FaceSlots;
use crate::session_actions::EgressAsk;

/// The promises a publish holds between asking its faces for room and sending to them, one at most
/// at each face's place: one set for every pass of the publish, emptied by each pass that sends
/// nothing ([`Self::give_back`]), every promise still held given back as it drops. A row for each
/// of `N` faces lies where the publish keeps them, on the publishing thread's stack, so a publish
/// sent under promises takes nothing of the heap. `WORDS` is as many words as name `N` places.
pub struct Promises<H, const N: usize, const WORDS: usize> {
    /// The name the publish's promises are asked and its sends made under, zero for a publish that
    /// waits for no room: such a one cannot come back for the rest of a chain, and is promised
    /// every frame or none.
    sender: u64,
    /// The places whose rows were written since the last [`Self::give_back`].
    on: FaceSlots<WORDS>,
    rows: [MaybeUninit<Option<H>>; N],
}

impl<H, const N: usize, const WORDS: usize> Promises<H, N, WORDS> {
    /// No promise, of a publish whose sends are named `sender`.
    pub fn of_sender(sender: u64) -> Self {
        Self {
            sender,
            on: FaceSlots::none(0),
            rows: [const { MaybeUninit::uninit() }; N],
        }
    }

    /// The name the publish's sends are made under.
    pub const fn sender(&self) -> u64 {
        self.sender
    }

    /// The places of the faces that promised since the last [`Self::give_back`].
    pub fn places(&self) -> &FaceSlots<WORDS> {
        &self.on
    }

    /// Keep `held`, the promise of the face at place `at`, in place of one kept for it before:
    /// whether it was kept. A place past the build's faces is no face's, and its promise is given
    /// back.
    pub fn keep(&mut self, at: usize, held: H) -> bool {
        self.give_back_at(at);
        let Some(row) = self.rows.get_mut(at) else {
            return false;
        };
        row.write(Some(held));
        self.on.insert(at);
        true
    }

    /// The promise of the face at place `at`, taken out: `None` for a face that made none, or
    /// whose promise was taken already.
    pub fn take(&mut self, at: usize) -> Option<H> {
        if !self.on.contains(at) {
            return None;
        }
        let row = self.rows.get_mut(at)?;
        // SAFETY: a place enters `on` only once its row is written (`Self::keep`).
        unsafe { row.assume_init_mut() }.take()
    }

    /// The promise of the face at place `at`, kept as the face's Push is sent under it: `None` for
    /// a face that made none, or whose promise was taken or given back.
    pub fn held_mut(&mut self, at: usize) -> Option<&mut H> {
        if !self.on.contains(at) {
            return None;
        }
        let row = self.rows.get_mut(at)?;
        // SAFETY: a place enters `on` only once its row is written (`Self::keep`).
        unsafe { row.assume_init_mut() }.as_mut()
    }

    /// Whether the face at place `at` has a promise still held: one it made that was not taken.
    pub fn holds(&self, at: usize) -> bool {
        // SAFETY: a place enters `on` only once its row is written (`Self::keep`).
        self.on.contains(at)
            && self
                .rows
                .get(at)
                .is_some_and(|row| unsafe { row.assume_init_ref() }.is_some())
    }

    /// Give the promise of the face at place `at` back, where one is held.
    // Out of line: every way a promise ends drops it here, so the image holds its drop once.
    #[inline(never)]
    pub fn give_back_at(&mut self, at: usize) {
        drop(self.take(at));
    }

    /// Give every promise still held back.
    pub fn give_back(&mut self) {
        if let Some(last) = self.on.last() {
            for at in 0..=last {
                self.give_back_at(at);
            }
        }
        self.on = FaceSlots::none(0);
    }
}

impl<H, const N: usize, const WORDS: usize> Drop for Promises<H, N, WORDS> {
    fn drop(&mut self) {
        self.give_back();
    }
}

/// What each face's egress gate answered of a publish's Push when a pass first asked it, by the
/// face's place. A rule that keeps what it admitted (a rate limit) counts a Push each time it is
/// asked whether it leaves, so a further pass asks a face its gate admitted for the QoS alone and
/// does not ask one it refused: the Push is one message, however many passes offer it.
pub struct Verdicts<const WORDS: usize> {
    answered: FaceSlots<WORDS>,
    /// The faces of those whose gate admitted it.
    admitted: FaceSlots<WORDS>,
}

impl<const WORDS: usize> Verdicts<WORDS> {
    /// No face asked yet.
    pub const fn none() -> Self {
        Self {
            answered: FaceSlots::none(0),
            admitted: FaceSlots::none(0),
        }
    }

    /// How the gate of the face at `at` is asked on this pass: whole when no pass asked it yet,
    /// its QoS alone once it admitted the Push, and not at all once it refused it (`None`).
    pub fn ask_at(&self, at: usize) -> Option<EgressAsk> {
        if !self.answered.contains(at) {
            Some(EgressAsk::Admission)
        } else if self.admitted.contains(at) {
            Some(EgressAsk::Qos)
        } else {
            None
        }
    }

    /// The faces some pass asked the gate of: those the publish is made to.
    pub const fn asked(&self) -> &FaceSlots<WORDS> {
        &self.answered
    }

    /// Keep what the gate of the face at `at` answered when it was first asked: a later answer
    /// does not replace it.
    // Out of line: a pass notes an answer at each place it asks a gate, so the image holds it once.
    #[inline(never)]
    pub fn note(&mut self, at: usize, admitted: bool) {
        if !self.answered.contains(at) {
            self.answered.insert(at);
            if admitted {
                self.admitted.insert(at);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// The faces the rows of these tests hold.
    const FACES: usize = 3;

    /// A promise that counts itself held while it lives.
    struct Held<'a>(&'a Cell<usize>);

    impl<'a> Held<'a> {
        fn new(count: &'a Cell<usize>) -> Self {
            count.set(count.get() + 1);
            Self(count)
        }
    }

    impl Drop for Held<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() - 1);
        }
    }

    /// A face's promise is taken out once, at its place and no other; one kept again for a place
    /// gives the one before it back; and every promise not taken is given back as the pass gives
    /// its own back, or as the publish ends.
    /// Turned red by a row dropped twice or never, by a promise handed to another face's send, or
    /// by one taken that is still told as held.
    #[test]
    fn a_promise_is_taken_once_at_its_place_and_the_rest_are_given_back() {
        let count = &Cell::new(0);
        let mut promises = Promises::<Held<'_>, FACES, 1>::of_sender(0);
        assert!(!promises.holds(0), "no face promised");
        assert!(promises.take(0).is_none(), "no face promised");
        assert!(promises.keep(0, Held::new(count)));
        assert!(promises.keep(1, Held::new(count)));
        assert!(promises.keep(1, Held::new(count)), "the face asked again");
        assert_eq!(count.get(), 2, "one promise a face");
        assert!(promises.holds(0));
        drop(promises.take(0).expect("the face promised"));
        assert!(!promises.holds(0), "a promise taken is held no longer");
        assert!(promises.take(0).is_none(), "taken once");
        assert!(promises.holds(1), "the other face's");
        assert_eq!(count.get(), 1, "the other face's stays held");
        promises.give_back();
        assert_eq!(count.get(), 0, "the pass gave it back");
        assert!(promises.take(1).is_none(), "no promise outlives its pass");
        assert!(promises.keep(1, Held::new(count)));
        drop(promises);
        assert_eq!(count.get(), 0, "the publish ended");
    }

    /// A promise a Push is sent under is reached at its face's place and no other, stays held for
    /// the rest of that Push, and is given back alone once the send is done with it.
    /// Turned red by a send that uses its face's promise up, which leaves a longer chain's second
    /// send none, or by one that gives another face's back.
    #[test]
    fn a_promise_stays_held_as_it_is_sent_under_until_it_is_given_back() {
        let count = &Cell::new(0);
        let mut promises = Promises::<Held<'_>, FACES, 1>::of_sender(0);
        assert!(promises.held_mut(0).is_none(), "no face promised");
        assert!(promises.keep(0, Held::new(count)));
        assert!(promises.keep(2, Held::new(count)));
        assert!(promises.held_mut(0).is_some());
        assert!(promises.held_mut(0).is_some(), "the rest of the Push");
        assert!(promises.held_mut(1).is_none(), "a face that made none");
        promises.give_back_at(0);
        assert_eq!(count.get(), 1, "the other face's stays held");
        assert!(promises.held_mut(0).is_none());
        assert!(promises.held_mut(2).is_some());
        promises.give_back_at(0);
        assert_eq!(count.get(), 1, "given back once");
        drop(promises);
        assert_eq!(count.get(), 0, "the publish ended");
    }

    /// The places told are those of the faces that promised, until the pass gives its promises
    /// back. Turned red by a place told after that, or by a face that promised left out.
    #[test]
    fn the_places_told_are_those_kept_since_the_last_give_back() {
        let mut promises = Promises::<(), FACES, 1>::of_sender(9);
        assert_eq!(promises.sender(), 9);
        assert!(promises.places().is_empty());
        assert!(promises.keep(2, ()));
        assert!(promises.places().contains(2) && !promises.places().contains(1));
        promises.give_back();
        assert!(promises.places().is_empty());
    }

    /// A place past the faces a session holds keeps no promise and gives it back at once. Turned
    /// red by a promise leaked there.
    #[test]
    fn a_place_past_the_rows_keeps_no_promise() {
        let count = Cell::new(0);
        let mut promises = Promises::<Held<'_>, FACES, 1>::of_sender(0);
        assert!(promises.keep(FACES - 1, Held::new(&count)));
        assert!(!promises.keep(FACES, Held::new(&count)));
        assert_eq!(count.get(), 1, "the last face's alone");
    }

    /// A face's gate is asked whole on the first pass that reaches the face, its QoS alone on each
    /// pass after it admitted the Push, and not at all after it refused it; each face apart, and a
    /// later answer replaces no first one. Turned red by a pass that asks an admitting gate whole
    /// again (`Verdicts::ask_at`), which a rate limit would count as a second message, or by a
    /// refusal a later pass forgets (`Verdicts::note`).
    #[test]
    fn a_faces_gate_is_asked_whole_once_and_a_refusal_keeps_it_out() {
        let mut verdicts = Verdicts::<1>::none();
        assert_eq!(verdicts.ask_at(3), Some(EgressAsk::Admission), "first pass");
        verdicts.note(3, true);
        verdicts.note(5, false);
        assert_eq!(verdicts.ask_at(3), Some(EgressAsk::Qos), "admitted before");
        assert_eq!(verdicts.ask_at(5), None, "refused before");
        assert_eq!(
            verdicts.ask_at(4),
            Some(EgressAsk::Admission),
            "a face no pass reached"
        );
        verdicts.note(5, true);
        verdicts.note(3, false);
        assert_eq!(verdicts.ask_at(5), None, "the first answer stands");
        assert_eq!(verdicts.ask_at(3), Some(EgressAsk::Qos));
    }
}

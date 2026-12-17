// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's reader keeps across its passes (`KeptWaits`), and what a pass on the set
//! of waits it keeps takes as read.
//!
//! A pass waits on the set a steady pass kept, with no walk of the rows, and steps the faces the
//! set names alone (`Session::pass_on_kept`). Two facts spare it what a pass gathered whole checks,
//! and the set's entries say both: each face's entry names its row (`LinkWait::face_row`), and the
//! set was gathered with an entry of every face and asks for room on none (`IdleWait::steady`). So
//! what its last wait found is faces' entries alone where every entry found names a row, and the
//! faces a pass on the set steps are the rows its entries name, with no list of them kept beside
//! it, as zenoh-pico's wait marks each peer it found ready on the peer itself. A set held anew is
//! waited on by no pass until a pass's end judged it (`KeptWaits::settle`), and a pass gathered
//! whole, or a face turned whole, voids that judgement. The set stays in the reader's seat from
//! one read to the next, which no borrow spans. A pass on the set borrows the set from the seat for
//! as long as it lasts (`OnKept`).

use super::*;

/// The faces' entries of `set`, each with its face's row (`LinkWait::face_row`): an entry of a
/// port, a wake or a dial names none.
fn faces_of(set: Option<&IdleWait>) -> impl Iterator<Item = (WaitOn, usize)> + '_ {
    let on: &[LinkWait] = match set {
        Some(IdleWait::Input { on, .. }) => on,
        _ => &[],
    };
    on.iter()
        .filter_map(|entry| entry.face_row().map(|at| (entry.on, at)))
}

/// What the session's reader keeps across its passes (`Session::pump`), in its seat
/// (`ReaderOwn`): the wait the last gathered wait made, its buffer out of the reader's room,
/// held whole between two passes, whether that pass stepped a face with no look, the count of the
/// changes of the rows it stepped them at, and whether that pass turned anything whole. A pass
/// makes its wait on the buffer, with nothing of the session held, while every face it turns stays
/// quiet and no row changed. The set outlives the read that kept it, so a read that follows a
/// steady one, the read task's or a program's, gathers nothing. Where reads lead and follow each
/// other (`leader_seat`), the faces a pass claimed are turned once its read stood up, and what
/// their turns came to reaches the set as their rows are given back in the seat
/// (`Session::give_back`); a pass waits on the set only while no row is lent.
pub(super) struct KeptWaits {
    /// The session's buffer of waits, between two passes that hold it.
    set: Option<IdleWait>,
    /// Whether a pass's end judged the held set steady (`Self::settle`), which a pass gathered
    /// whole since voids.
    judged: bool,
    /// Whether the last whole pass stepped a face with no look.
    stepped: bool,
    /// Whether the last pass turned a face or a group's row whole, or stepped a face whose entry
    /// it could not name.
    turned_whole: bool,
    /// The count of the changes of what the rows hold (`PumpRows::moves`) as the last whole pass
    /// began: a face placed, let go of, come to rest or woken since leaves the set naming the
    /// wrong faces.
    pub(super) moves: usize,
    /// The reading of the clock of the last pass, which the next wait's bound is counted from.
    pub(super) now_us: u64,
    /// Whether that reading is an earlier read's, the set resumed by this one: a wait on the set
    /// reads the clock for its bound first, a pass on held input waits for nothing and does not.
    pub(super) resumed: bool,
    /// The passes made, which a read that leads others tells its pass's end by (`LedPass`).
    #[cfg(wz_leaders)]
    pub(super) passes: usize,
    /// The run of read tasks whose read the passes are (`Session::reader_run`), the run that
    /// read's thread was made in, `None` for a read of no task: a stop ends them.
    pub(super) run: Option<usize>,
    /// The row a pass that leaves faces to the read that leads next reaches its faces from, the
    /// one after the face the last pass claimed: such a pass claims one face
    /// (`Session::leaves_to_follower`), and one that always began at the first row would leave the
    /// faces after it to no read while the first ones are owed a turn on and on.
    #[cfg(all(wz_leaders, any(feature = "listen", feature = "group")))]
    pub(super) from: usize,
}

impl KeptWaits {
    /// No buffer held, for no read task's run yet: the pump marks the run its passes are of
    /// (`Self::resume`).
    pub(super) fn new() -> Self {
        Self {
            set: None,
            judged: false,
            stepped: false,
            turned_whole: false,
            moves: 0,
            now_us: 0,
            resumed: false,
            #[cfg(wz_leaders)]
            passes: 0,
            run: None,
            #[cfg(all(wz_leaders, any(feature = "listen", feature = "group")))]
            from: 0,
        }
    }

    /// Made ready for a read's passes: of the run of read tasks `run` the read holds, never a
    /// reading of the engine's run as the read begins, which a stop made since would have moved to
    /// the run it began; and, where the read resumes a set kept by an earlier read, the last pass's
    /// reading marked as that read's, which a wait on the set reads the clock again for
    /// (`Session::pass_on_kept`).
    pub(super) fn resume(&mut self, run: Option<usize>) {
        self.run = run;
        self.resumed = self.set.is_some();
    }

    /// A whole pass begins, at the rows' count of changes `moves`: none of its faces stepped or
    /// turned yet, and the set it ends with judged anew.
    pub(super) fn begin_pass(&mut self, moves: usize) {
        self.judged = false;
        self.stepped = false;
        self.turned_whole = false;
        self.moves = moves;
        #[cfg(wz_leaders)]
        {
            self.passes = self.passes.saturating_add(1);
        }
    }

    /// A face was stepped with no look, its wait entry `own`: one that names none is turned whole
    /// by the next pass, which gathers its wait.
    pub(super) fn stepped(&mut self, own: Option<WaitOn>) {
        match own {
            Some(_) => self.stepped = true,
            None => self.whole(),
        }
    }

    /// A face or a group's row was turned whole: no pass waits on the set until a pass gathered
    /// whole begins (`Self::begin_wait`), and the end of this one keeps none (`Self::settle`).
    pub(super) fn whole(&mut self) {
        self.turned_whole = true;
    }

    /// The faces' entries of the held set, each with its face's row.
    #[cfg(wz_leaders)]
    pub(super) fn faces(&self) -> impl Iterator<Item = (WaitOn, usize)> + '_ {
        faces_of(self.set.as_ref())
    }

    /// The faces' entries of the held set, for a pass the set served to step, beside the one write
    /// its steps make (`Turned`): the set is read and the flag written as two fields, so a step
    /// that turns its face whole marks it where it is, with no flag of the pass's own to carry out.
    pub(super) fn faces_turned(
        &mut self,
    ) -> (impl Iterator<Item = (WaitOn, usize)> + '_, Turned<'_>) {
        let Self {
            set, turned_whole, ..
        } = self;
        (faces_of(set.as_ref()), Turned(turned_whole))
    }

    /// Whether a set is held for the next pass.
    pub(super) fn holds(&self) -> bool {
        self.set.is_some()
    }

    /// The held set, taken out. Its judgement stays, and says nothing while no set is held: a set
    /// held anew clears it (`Self::fresh`).
    // Out of line: no pass the held set serves takes it, and each pass that does moves the whole
    // wait.
    #[inline(never)]
    pub(super) fn take_set(&mut self) -> Option<IdleWait> {
        self.set.take()
    }

    /// Hold `set`, a wait nothing is known of, where no set is held: judged at the end of the pass
    /// that holds it (`Self::settle`), and waited on by no pass before. Handed back where a set is
    /// held.
    pub(super) fn hold(&mut self, set: Option<IdleWait>) -> Option<IdleWait> {
        match set {
            Some(set) if self.set.is_none() => {
                self.fresh(set);
                None
            }
            set => set,
        }
    }

    /// Hold `set` where none is, not judged: what was judged of the set held before is not of it.
    fn fresh(&mut self, set: IdleWait) {
        self.judged = false;
        self.set = Some(set);
    }

    /// A pass on the held set begins (`Session::pass_on_kept`): `None` where no set is held that a
    /// pass's end judged steady, or where a face was turned whole since (`Self::whole`). A set held
    /// and not judged is judged at a pass's end (`Self::settle`), never here: the pass it does not
    /// serve gathers its wait whole. The pass borrows the set from the reader's seat for as long as
    /// it lasts (`OnKept`). Until the pass waits on the set, it found nothing: the last pass served
    /// what the last wait found, and a set handed back unwaited (a pass that ends before its wait,
    /// or steps input its faces held with no wait) asks no port as found ready (`FoundPorts`). Read
    /// as every entry found, it would ask a port with no connection waiting, whose asking moves the
    /// links' count and owes the session a look.
    pub(super) fn begin_wait(&mut self) -> Option<OnKept<'_>> {
        let Self {
            set,
            judged,
            turned_whole,
            moves,
            now_us,
            resumed,
            ..
        } = self;
        let set = set.as_mut()?;
        if !*judged || *turned_whole {
            return None;
        }
        let IdleWait::Input { found, .. } = set else {
            return None;
        };
        *found = 0;
        Some(OnKept {
            set,
            moves: *moves,
            now_us,
            resumed,
        })
    }

    /// The held set where what its last wait found holds an entry that names no face (a port,
    /// the session's wake, a dial), which the pass's end tells the session (`Session::end_pass`).
    pub(super) fn found_unowned(&self) -> Option<&IdleWait> {
        let set = self.set.as_ref()?;
        set.found()
            .iter()
            .any(|entry| entry.face_row().is_none())
            .then_some(set)
    }

    /// The end of a pass: `wait`, the wait it gathered whole, held where no set is, then the held
    /// set judged (`Self::settle`). A pass the held set served gathered none. What is not kept is
    /// handed back, for the pass's end to tell and put back.
    #[cfg(any(test, not(wz_leaders)))]
    pub(super) fn keep(
        &mut self,
        now_us: Option<u64>,
        wait: Option<IdleWait>,
        open: bool,
    ) -> Option<IdleWait> {
        if let Some(back) = self.hold(wait) {
            return Some(back);
        }
        self.settle(now_us, open)
    }

    /// Whether the next pass may wait on the held set, which is handed back where it may not:
    /// this pass, made at `now_us`, the pass's reading, stepped a face with no look, turned
    /// nothing whole, the session stays `open`, and the set was gathered with an entry of every
    /// face by its row and asks for room on none (`IdleWait::steady`).
    pub(super) fn settle(&mut self, now_us: Option<u64>, open: bool) -> Option<IdleWait> {
        if let Some(now_us) = now_us {
            self.now_us = now_us;
            self.resumed = false;
        }
        let steady = now_us.is_some() && open && !self.turned_whole && self.stepped;
        if let Some(set) = self.set.as_ref().filter(|_| steady) {
            if self.judged || set.steady() {
                self.judged = true;
                return None;
            }
        }
        self.take_set()
    }
}

/// What a step of a face the set names writes of the reader's seat (`KeptWaits::faces_turned`):
/// that it turned its face whole, and nothing else.
pub(super) struct Turned<'k>(&'k mut bool);

impl Turned<'_> {
    /// The face stepped was turned whole (`KeptWaits::whole`).
    pub(super) fn whole(&mut self) {
        *self.0 = true;
    }
}

/// A pass on the held set (`KeptWaits::begin_wait`), made where a pass's end judged the set
/// steady: the set and the pass's reading, borrowed from the reader's seat while the pass lasts.
pub(super) struct OnKept<'k> {
    set: &'k mut IdleWait,
    /// The count of the changes of what the rows hold as the last whole pass began
    /// (`KeptWaits::moves`).
    pub(super) moves: usize,
    /// The reading of the clock of the last pass (`KeptWaits::now_us`).
    pub(super) now_us: &'k mut u64,
    /// Whether that reading is an earlier read's (`KeptWaits::resumed`).
    pub(super) resumed: &'k mut bool,
}

impl OnKept<'_> {
    /// The faces' entries of the set, each with its face's row.
    pub(super) fn faces(&self) -> impl Iterator<Item = (WaitOn, usize)> + '_ {
        faces_of(Some(&*self.set))
    }

    /// The wait on the set, for at most `us` microseconds, with the stack's `waits`, sleeping
    /// with `sleep` where there is nothing to wait on (`IdleWait::wait`). The wait moves the
    /// entries it found ready to the front, which leaves what the set names as it was; what it
    /// found is checked by `Self::serve`.
    pub(super) fn wait(&mut self, us: u64, waits: &impl LinkWaits, sleep: impl FnOnce(u64)) {
        if let IdleWait::Input { us: bound, .. } = self.set {
            *bound = us;
        }
        self.set.wait(waits, sleep);
    }

    /// Whether the set asks for room on any entry, which a test counts of the waits made on it.
    #[cfg(test)]
    pub(super) fn asks_room(&self) -> bool {
        matches!(&*self.set, IdleWait::Input { on, .. } if on.iter().any(|entry| entry.room))
    }

    /// The entries the last wait on the set found ready.
    #[cfg(test)]
    pub(super) fn found(&self) -> &[LinkWait] {
        self.set.found()
    }

    /// Whether the set served the pass: what its last wait found is faces' entries alone, each
    /// naming its row, each handed to `each`. An entry of a port, of the session's wake or of a
    /// dial is served by a pass gathered whole, as is every entry found where `each` refuses one (a
    /// run of ready entries with no room left). The pass ends here, its loan of the seat given back.
    pub(super) fn serve(self, mut each: impl FnMut(WaitOn) -> bool) -> bool {
        self.set
            .found()
            .iter()
            .all(|entry| entry.face_row().is_some() && each(entry.on))
    }
}

#[cfg(test)]
mod tests {
    use super::KeptWaits;
    use wz_runtime_coop::faces::IdleWait;
    use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, SessionWake, WaitOn};

    const FACE: WaitOn = WaitOn::Socket(3);
    const WAKE: WaitOn = WaitOn::Wake(9);

    /// The entry of the face of row 0.
    const fn face() -> LinkWait {
        LinkWait::input(FACE).of_face(0)
    }

    /// A wake no wait in these tests names.
    struct NoWake;

    impl SessionWake for NoWake {
        fn on(&self) -> WaitOn {
            WAKE
        }

        fn wake(&self) {}

        unsafe fn waker(&self) -> core::task::Waker {
            core::task::Waker::noop().clone()
        }
    }

    /// A stack whose wait finds the first `.0` entries of a set ready.
    struct Finds(usize);

    impl LinkWaits for Finds {
        type Wake = NoWake;

        fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}

        fn wait_ready(&self, _on: &mut [LinkWait], _timeout_us: u64) -> usize {
            self.0
        }

        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }
    }

    /// A wait on `on`, which found its first `found` entries ready, gathered `steady` or not.
    fn set(on: &[LinkWait], found: usize, steady: bool) -> IdleWait {
        IdleWait::Input {
            on: on.to_vec(),
            us: 0,
            found,
            steady,
        }
    }

    /// A reader whose whole pass stepped the face of row 0 with no look.
    fn stepping() -> KeptWaits {
        let mut kept = KeptWaits::new();
        kept.begin_pass(0);
        kept.stepped(Some(FACE));
        kept
    }

    /// A pass gathered whole keeps a steady wait, judged so; a wait not steady, none, a pass that
    /// found the session closed, turned a face whole, stepped no face or read no clock hands it
    /// back.
    ///
    /// # Control
    ///
    /// The kept case. A `settle` that read no `IdleWait::steady` reds the first refusal; one that
    /// kept with no reading reds the last.
    #[test]
    fn a_whole_pass_keeps_a_steady_wait_and_judges_it() {
        let mut kept = stepping();
        let on = [face(), LinkWait::input(WAKE)];
        assert!(
            kept.keep(Some(1), Some(set(&on, 2, true)), true).is_none(),
            "CONTROL: kept"
        );
        assert!(kept.holds() && kept.judged);
        assert_eq!(kept.now_us, 1);

        let refused = |kept: &mut KeptWaits, wait: IdleWait, now_us: Option<u64>, open: bool| {
            let back = kept.keep(now_us, Some(wait), open);
            assert!(back.is_some() && !kept.holds() && !kept.judged);
        };
        refused(&mut stepping(), set(&on, 2, false), Some(1), true);
        refused(&mut stepping(), IdleWait::None, Some(1), true);
        refused(&mut stepping(), set(&on, 2, true), Some(1), false);
        let mut whole = stepping();
        whole.whole();
        refused(&mut whole, set(&on, 2, true), Some(1), true);
        let mut none = KeptWaits::new();
        none.begin_pass(0);
        refused(&mut none, set(&on, 2, true), Some(1), true);
        refused(&mut stepping(), set(&on, 2, true), None, true);
    }

    /// A wait on the held set whose entries found all name a face's row serves its pass, each
    /// face's entry handed on, and the pass's end finds nothing for the session; one that found
    /// the session's wake does not, and the end finds it.
    ///
    /// # Control
    ///
    /// The served case. A `serve` that read no entry's row reds the refusal of the wake; a
    /// `found_unowned` that read no row reds the last assertion.
    #[test]
    fn a_set_whose_wait_found_its_faces_alone_served_its_pass() {
        let mut kept = stepping();
        let on = [face(), LinkWait::input(WAKE)];
        assert!(kept.keep(Some(1), Some(set(&on, 2, true)), true).is_none());
        let mut pass = kept.begin_wait().expect("steady");
        assert!(
            pass.found().is_empty(),
            "a pass's wait found nothing before it waits"
        );
        pass.wait(5, &Finds(1), |_| {});
        assert_eq!(pass.found().len(), 1);
        let mut refused = 0;
        assert!(
            !pass.serve(|_| {
                refused += 1;
                false
            }),
            "a run with no room serves nothing"
        );
        assert_eq!(refused, 1);
        assert!(matches!(kept.set, Some(IdleWait::Input { us: 5, .. })));

        let mut pass = kept.begin_wait().expect("steady");
        pass.wait(5, &Finds(1), |_| {});
        let mut handed = None;
        assert!(
            pass.serve(|on| {
                handed = Some(on);
                true
            }),
            "CONTROL: served"
        );
        assert_eq!(handed, Some(FACE));
        assert!(kept.found_unowned().is_none());
        assert!(
            kept.settle(Some(2), true).is_none(),
            "a served set stays steady"
        );

        let mut pass = kept.begin_wait().expect("steady");
        if let IdleWait::Input { on, .. } = &mut *pass.set {
            on.swap(0, 1);
        }
        pass.wait(5, &Finds(1), |_| {});
        assert!(
            !pass.serve(|_| true),
            "the wake found is served by a pass gathered whole"
        );
        assert!(kept.found_unowned().is_some());
    }

    /// The faces a pass on the set steps are the rows its entries name, and a face turned whole
    /// since, or a pass gathered whole, lets no pass wait on the set until a pass's end judges it.
    ///
    /// # Control
    ///
    /// The set judged and nothing turned since is waited on. A `begin_wait` that read no face
    /// turned whole reds the first refusal, a `Turned::whole` that wrote no flag the second, a
    /// `begin_pass` that left the judgement the third.
    #[test]
    fn a_face_turned_whole_or_a_pass_begun_lets_no_pass_wait_on_the_set() {
        let on = [face(), LinkWait::input(WAKE)];
        let mut turned = stepping();
        assert!(turned
            .keep(Some(1), Some(set(&on, 0, true)), true)
            .is_none());
        turned.whole();
        assert!(
            turned.begin_wait().is_none(),
            "a face turned whole since voids the judgement"
        );
        let mut stepped = stepping();
        assert!(stepped
            .keep(Some(1), Some(set(&on, 0, true)), true)
            .is_none());
        let (faces, _) = stepped.faces_turned();
        assert_eq!(
            faces.collect::<Vec<_>>(),
            [(FACE, 0)],
            "the face by its row, and no other entry"
        );
        assert!(
            stepped.begin_wait().is_some(),
            "CONTROL: steps that turned nothing whole leave the judgement"
        );
        stepped.faces_turned().1.whole();
        assert!(
            stepped.begin_wait().is_none(),
            "a step that turned its face whole voids the judgement"
        );
        let mut begun = stepping();
        assert!(begun.keep(Some(1), Some(set(&on, 0, true)), true).is_none());
        begun.begin_pass(0);
        assert!(
            begun.begin_wait().is_none(),
            "a pass gathered whole judges the set anew"
        );
    }

    /// A set held with nothing known of it is waited on by no pass until a pass's end judged it,
    /// and a set held anew bears no judgement of the one taken out; a set is held only where none
    /// is.
    ///
    /// # Control
    ///
    /// A set judged steady is waited on. A `begin_wait` that took a set not judged reds the first
    /// and last refusals; a `fresh` that kept the judgement reds the assertion after the set is
    /// taken out; a `hold` that replaced the set held reds the last assertion.
    #[test]
    fn a_loose_set_is_judged_before_a_wait_on_it() {
        let mut kept = stepping();
        assert!(kept.hold(Some(set(&[face()], 1, true))).is_none());
        assert!(!kept.judged);
        assert!(kept.begin_wait().is_none(), "no pass's end judged the set");
        assert!(kept.settle(Some(1), true).is_none());
        assert!(kept.begin_wait().is_some(), "CONTROL: judged steady");
        assert!(kept.take_set().is_some());
        assert!(kept.hold(Some(set(&[face()], 1, true))).is_none());
        assert!(
            !kept.judged,
            "a set held anew bears no judgement of the set taken out"
        );
        assert!(
            kept.begin_wait().is_none(),
            "the set held anew is not judged yet"
        );
        assert!(
            kept.hold(Some(set(&[LinkWait::input(WAKE)], 1, true)))
                .is_some(),
            "a set is held already"
        );
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's reader keeps across its passes (`KeptWaits`), and what a pass on the set
//! of waits it keeps takes as read.
//!
//! A pass waits on the set a steady pass kept, with no walk of the rows, and steps the faces the
//! set owns alone (`Session::pass_on_kept`). Two facts spare it what a pass gathered whole checks:
//! the set names the entry of every face it owns and asks for room on none, and what its last wait
//! found is the entries of those faces alone. Each is a mark beside the held set (`Mark`) that only
//! this module writes, by the check it names, over the faces this module alone writes
//! (`KeptWaits::owns`). Every write of the faces voids the mark, so no mark outlives a change of
//! what it was checked against; a set held anew bears none, a wait on the set voids what the last
//! one found, and a set held with no mark is waited on by no pass until a pass's end judged it.
//! The mark is a value beside the set, not a loan of it: the set stays in the reader's seat from
//! one read to the next, which no borrow spans. A pass on the set borrows the set and the faces
//! from the seat for as long as it lasts (`OnKept`).

use super::*;

/// The faces' own entries a pass stepped with no look, each with its face's row.
type Owns = BoundedVec<(WaitOn, usize), QUIET_RUN, Static>;

/// What a check found of the held set since the faces owned were last written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mark {
    /// Nothing: a set held anew, or one whose faces were written since its check.
    Unchecked,
    /// The set names the entry of every face owned and asks for room on none (`names`).
    Steady,
    /// As `Steady`, and what its last wait found is the entries of faces owned alone.
    Served,
}

/// Whether `set` is a wait on entries that names the entry of every face of `owns` and asks for
/// room on none. A face whose link waited for a receive buffer as the set was gathered gave it no
/// entry (`LinkSupervisor::idle_wait`); stepped once the buffer came back, its input is found
/// only by a wait gathered anew. A wait an entry asks for room in is made once: a stream has room
/// almost always, so a wait that asked again once its link owes nothing would end at once, its
/// read step a link that brought nothing, and go on so without a sleep until something else was
/// due.
fn names(set: &IdleWait, owns: &[(WaitOn, usize)]) -> bool {
    let IdleWait::Input { on, .. } = set else {
        return false;
    };
    !on.iter().any(|entry| entry.room)
        && owns
            .iter()
            .all(|(own, _)| on.iter().any(|entry| entry.on == *own))
}

/// Whether every entry of `found` is a face's of `owns`.
fn owned_alone(found: &[LinkWait], owns: &[(WaitOn, usize)]) -> bool {
    found
        .iter()
        .all(|entry| owns.iter().any(|(on, _)| *on == entry.on))
}

/// What the session's reader keeps across its passes (`Session::pump`), in its seat
/// (`ReaderOwn`): the wait the last gathered wait made, its buffer out of the reader's room,
/// held whole between two passes, the faces' own entries the last pass stepped with no look, the
/// count of the changes of the rows it stepped them at, and whether that pass turned anything
/// whole. A pass makes its wait on the buffer, with nothing of the session held, while every face
/// it turns stays quiet and no row changed. The set outlives the read that kept it, so a read that
/// follows a steady one, the read task's or a program's, gathers nothing. Where reads lead and
/// follow each other (`leader_seat`), the faces a pass claimed are turned once its read stood up,
/// and what their turns came to reaches the set as their rows are given back in the seat
/// (`Session::give_back`); a pass waits on the set only while no row is lent.
pub(super) struct KeptWaits {
    /// The session's buffer of waits, between two passes that hold it.
    set: Option<IdleWait>,
    /// The faces' own entries the last pass stepped with no look, each with its face's row.
    owns: Owns,
    /// What a check found of the held set, voided by each write of `owns`.
    mark: Mark,
    /// Whether the last pass turned a face or a group's row whole, or stepped a face whose entry
    /// it could not name.
    turned_whole: bool,
    /// The count of the changes of what the rows hold (`PumpRows::moves`) as the last whole pass
    /// began: a face placed, let go of, come to rest or woken since leaves `owns` naming the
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
            owns: BoundedVec::new_static(),
            mark: Mark::Unchecked,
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

    /// The faces owned were written: no check made before says anything of them now.
    fn wrote_owns(&mut self) {
        self.mark = Mark::Unchecked;
    }

    /// A whole pass begins, at the rows' count of changes `moves`: none of its faces stepped or
    /// turned yet.
    pub(super) fn begin_pass(&mut self, moves: usize) {
        self.owns.clear();
        self.wrote_owns();
        self.turned_whole = false;
        self.moves = moves;
        #[cfg(wz_leaders)]
        {
            self.passes = self.passes.saturating_add(1);
        }
    }

    /// The face of row `at` was stepped with no look, its wait entry `own`.
    pub(super) fn own(&mut self, own: Option<WaitOn>, at: usize) {
        match own {
            Some(own) if self.owns.push((own, at)).is_ok() => self.wrote_owns(),
            _ => self.whole(),
        }
    }

    /// A face or a group's row was turned whole: no pass waits on the set until a pass gathered
    /// whole begins (`Self::begin_wait`), and the end of this one keeps none (`Self::settle`).
    pub(super) fn whole(&mut self) {
        self.turned_whole = true;
    }

    /// The faces' own entries the last whole pass stepped with no look, each with its face's row.
    #[cfg(wz_leaders)]
    pub(super) fn owns(&self) -> &[(WaitOn, usize)] {
        &self.owns
    }

    /// The faces owned, for a pass the held set served to step, beside the one write its steps
    /// make (`Turned`): the faces are read and the flag written as two fields, so a step that
    /// turns its face whole marks it where it is, with no flag of the pass's own to carry out.
    #[cfg(any(test, not(wz_leaders)))]
    pub(super) fn owns_turned(&mut self) -> (&[(WaitOn, usize)], Turned<'_>) {
        (&self.owns, Turned(&mut self.turned_whole))
    }

    /// Whether a set is held for the next pass.
    pub(super) fn holds(&self) -> bool {
        self.set.is_some()
    }

    /// The held set, taken out. Its mark stays, and says nothing while no set is held: a set held
    /// anew clears it (`Self::fresh`).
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

    /// Hold `set` where none is, with no mark: what was known of the set held before is not of it.
    fn fresh(&mut self, set: IdleWait) {
        self.mark = Mark::Unchecked;
        self.set = Some(set);
    }

    /// A pass on the held set begins (`Session::pass_on_kept`): `None` where no set is held that
    /// a mark says names the entry of every face owned and asks for room on none, a mark made only
    /// by the end of a pass that stepped a face with no look and turned nothing whole, or where a
    /// face was turned whole since (`Self::whole`). A set held with no mark is judged at a pass's
    /// end (`Self::settle`), never here: the pass it does not serve gathers its wait whole. The
    /// pass borrows the set and the faces owned from the reader's seat for as long as it lasts
    /// (`OnKept`), so nothing writes the faces or takes the set between the mark read here and
    /// the one its end makes. Until the pass waits on the set, it found nothing: the last pass
    /// served what the last wait found, and a set handed back unwaited (a pass that ends before
    /// its wait, or steps input its faces held with no wait) tells no port it was ready
    /// (`LinkSupervisor::seen`). Told every entry found, it would mark a port ready with no
    /// connection waiting, whose asking moves the links' count and owes the session a look.
    pub(super) fn begin_wait(&mut self) -> Option<OnKept<'_>> {
        let Self {
            set,
            owns,
            mark,
            turned_whole,
            moves,
            now_us,
            resumed,
            ..
        } = self;
        let set = set.as_mut()?;
        if *mark == Mark::Unchecked || *turned_whole {
            return None;
        }
        let IdleWait::Input { found, .. } = set else {
            return None;
        };
        *found = 0;
        Some(OnKept {
            set,
            owns,
            mark,
            moves: *moves,
            now_us,
            resumed,
        })
    }

    /// The held set where what its last wait found holds an entry no face owned names (a port,
    /// the session's wake), which the pass's end tells the session (`Session::end_pass`). A set
    /// marked as having served its pass has none, unread.
    pub(super) fn found_unowned(&self) -> Option<&IdleWait> {
        let set = self.set.as_ref()?;
        if self.mark == Mark::Served {
            return None;
        }
        (!owned_alone(set.found(), &self.owns)).then_some(set)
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
    /// nothing whole, the session stays `open`, and the set names the entry of each face the pass
    /// stepped and asks for room on none (`names`), which a mark of the set says with no walk of
    /// its entries.
    pub(super) fn settle(&mut self, now_us: Option<u64>, open: bool) -> Option<IdleWait> {
        if let Some(now_us) = now_us {
            self.now_us = now_us;
            self.resumed = false;
        }
        let steady = now_us.is_some() && open && !self.turned_whole && !self.owns.is_empty();
        if let Some(set) = self.set.as_ref().filter(|_| steady) {
            if self.mark != Mark::Unchecked {
                return None;
            }
            if names(set, &self.owns) {
                self.mark = Mark::Steady;
                return None;
            }
        }
        self.take_set()
    }
}

/// What a step of a face owned writes of the reader's seat (`KeptWaits::owns_turned`): that
/// it turned its face whole, and nothing else.
#[cfg(any(test, not(wz_leaders)))]
pub(super) struct Turned<'k>(&'k mut bool);

#[cfg(any(test, not(wz_leaders)))]
impl Turned<'_> {
    /// The face stepped was turned whole (`KeptWaits::whole`).
    pub(super) fn whole(&mut self) {
        *self.0 = true;
    }
}

/// A pass on the held set (`KeptWaits::begin_wait`), made where a mark says the set names the
/// entry of every face owned and asks for room on none: the set, the faces owned and the pass's
/// reading, borrowed from the reader's seat while the pass lasts.
pub(super) struct OnKept<'k> {
    set: &'k mut IdleWait,
    owns: &'k Owns,
    /// The set's mark, `Steady` or `Served` as the pass begins, which no write of the faces
    /// voids while the pass lasts.
    mark: &'k mut Mark,
    /// The count of the changes of what the rows hold as the last whole pass began
    /// (`KeptWaits::moves`).
    pub(super) moves: usize,
    /// The reading of the clock of the last pass (`KeptWaits::now_us`).
    pub(super) now_us: &'k mut u64,
    /// Whether that reading is an earlier read's (`KeptWaits::resumed`).
    pub(super) resumed: &'k mut bool,
}

impl OnKept<'_> {
    /// The faces' own entries the last whole pass stepped with no look, each with its face's row.
    pub(super) fn owns(&self) -> &[(WaitOn, usize)] {
        self.owns
    }

    /// The wait on the set, for at most `us` microseconds, with the stack's `waits`, sleeping
    /// with `sleep` where there is nothing to wait on (`IdleWait::wait`). The wait moves the
    /// entries it found ready to the front, which leaves what the set names as it was; what it
    /// found is checked by `Self::serve`, and no mark made before says anything of it.
    pub(super) fn wait(&mut self, us: u64, waits: &impl LinkWaits, sleep: impl FnOnce(u64)) {
        *self.mark = Mark::Steady;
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

    /// Whether the set served the pass: what its last wait found is the entries of faces owned
    /// alone, each handed to `each`, marked so where it is, for the pass's end to read
    /// (`KeptWaits::found_unowned`). An entry of a port or of the session's wake is served by a
    /// pass gathered whole, as is every entry found where `each` refuses one (a run of ready
    /// entries with no room left). The pass ends here, its loan of the seat given back.
    pub(super) fn serve(self, mut each: impl FnMut(WaitOn) -> bool) -> bool {
        for entry in self.set.found() {
            if !self.owns.iter().any(|(on, _)| *on == entry.on) || !each(entry.on) {
                return false;
            }
        }
        *self.mark = Mark::Served;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{KeptWaits, Mark};
    use wz_runtime_coop::faces::IdleWait;
    use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, SessionWake, WaitOn};

    const FACE: WaitOn = WaitOn::Socket(3);
    const OTHER: WaitOn = WaitOn::Socket(5);
    const WAKE: WaitOn = WaitOn::Wake(9);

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

    /// A wait on `on`, which found its first `found` entries ready.
    fn set(on: &[LinkWait], found: usize) -> IdleWait {
        IdleWait::Input {
            on: on.to_vec(),
            us: 0,
            found,
        }
    }

    /// A reader whose whole pass stepped the face of row 0 with no look, its entry `FACE`.
    fn owning() -> KeptWaits {
        let mut kept = KeptWaits::new();
        kept.begin_pass(0);
        kept.own(Some(FACE), 0);
        kept
    }

    /// Whether the held set is marked steady, and marked as having served its pass, now.
    fn marks(kept: &KeptWaits) -> (bool, bool) {
        (kept.mark != Mark::Unchecked, kept.mark == Mark::Served)
    }

    /// A pass gathered whole keeps its wait where the wait names its face's entry and asks for no
    /// room, marked steady; a wait that names another face, asks for room, or a pass that turned a
    /// face whole, owns no face, found the session closed or read no clock hands it back.
    ///
    /// # Control
    ///
    /// The kept case. A `names` that read no entry reds the second and third refusals; a
    /// `settle` that kept with no reading reds the last.
    #[test]
    fn a_whole_pass_keeps_a_wait_that_names_its_faces_and_asks_no_room() {
        let mut kept = owning();
        let on = [LinkWait::input(FACE), LinkWait::input(WAKE)];
        assert!(
            kept.keep(Some(1), Some(set(&on, 2)), true).is_none(),
            "CONTROL: kept"
        );
        assert!(kept.holds());
        assert_eq!(marks(&kept), (true, false));
        assert_eq!(kept.now_us, 1);

        let refused = |kept: &mut KeptWaits, wait: IdleWait, now_us: Option<u64>, open: bool| {
            let back = kept.keep(now_us, Some(wait), open);
            assert!(back.is_some() && !kept.holds());
        };
        refused(
            &mut owning(),
            set(&[LinkWait::input(OTHER)], 1),
            Some(1),
            true,
        );
        refused(
            &mut owning(),
            set(&[LinkWait::input_or_room(FACE)], 1),
            Some(1),
            true,
        );
        refused(&mut owning(), IdleWait::None, Some(1), true);
        refused(&mut owning(), set(&on, 2), Some(1), false);
        let mut whole = owning();
        whole.whole();
        refused(&mut whole, set(&on, 2), Some(1), true);
        let mut none = KeptWaits::new();
        none.begin_pass(0);
        refused(&mut none, set(&on, 2), Some(1), true);
        refused(&mut owning(), set(&on, 2), None, true);
    }

    /// A wait on the held set whose entries found are its faces' alone marks the set as having
    /// served its pass, which the pass's end reads as nothing found for the session; one that
    /// found the session's wake does not, its wait voids that mark, and the end finds it.
    ///
    /// # Control
    ///
    /// The served case. A `serve` that read no entry found reds the refusals; a `wait` that left
    /// the mark served reds the last two assertions.
    #[test]
    fn a_set_whose_wait_found_its_faces_alone_served_its_pass() {
        let mut kept = owning();
        let on = [LinkWait::input(FACE), LinkWait::input(WAKE)];
        assert!(kept.keep(Some(1), Some(set(&on, 2)), true).is_none());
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
        assert_eq!((refused, marks(&kept)), (1, (true, false)));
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
        assert_eq!(marks(&kept), (true, true));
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
        assert_eq!(
            marks(&kept),
            (true, false),
            "the wait voided the mark served"
        );
        assert!(kept.found_unowned().is_some());
    }

    /// A write of the faces owned voids the marks made before it: a set marked served is read
    /// again for what its wait found, and a set marked steady is checked again against the faces
    /// as they are now, and handed back where it no longer names them.
    ///
    /// # Control
    ///
    /// The marks hold while no face is written. A `begin_wait` that read no face turned whole
    /// reds the second assertion, a `Turned::whole` that wrote no flag the sixth; a `begin_pass` or `own` that left the mark reds the ones after
    /// it.
    #[test]
    fn a_write_of_the_owned_faces_voids_the_marks() {
        let mut kept = owning();
        let on = [LinkWait::input(FACE), LinkWait::input(WAKE)];
        assert!(kept.keep(Some(1), Some(set(&on, 2)), true).is_none());
        assert!(
            kept.begin_wait().is_some_and(|pass| pass.serve(|_| true)),
            "CONTROL: served"
        );
        let mut turned = owning();
        assert!(turned.keep(Some(1), Some(set(&on, 0)), true).is_none());
        turned.whole();
        assert!(
            turned.begin_wait().is_none(),
            "a face turned whole since voids the mark"
        );
        let mut stepped = owning();
        assert!(stepped.keep(Some(1), Some(set(&on, 0)), true).is_none());
        let (owns, _) = stepped.owns_turned();
        assert!(
            owns.len() == 1 && owns[0].0 == FACE && owns[0].1 == 0,
            "the face owned, by its row"
        );
        assert!(
            stepped.begin_wait().is_some(),
            "CONTROL: steps that turned nothing whole leave the mark"
        );
        stepped.owns_turned().1.whole();
        assert!(
            stepped.begin_wait().is_none(),
            "a step that turned its face whole voids the mark"
        );
        kept.own(Some(OTHER), 1);
        assert!(
            kept.begin_wait().is_none(),
            "a write of the faces lets no pass wait on the set"
        );
        assert!(kept.settle(Some(2), true).is_some(), "handed back");

        let mut kept = owning();
        assert!(kept.keep(Some(1), Some(set(&on, 2)), true).is_none());
        if let Some(IdleWait::Input { found, .. }) = kept.set.as_mut() {
            *found = 2;
        }
        kept.mark = Mark::Served;
        kept.begin_pass(0);
        kept.own(Some(FACE), 0);
        assert!(
            kept.found_unowned().is_some(),
            "a write of the faces voids the mark served"
        );
    }

    /// A set held with nothing known of it is waited on by no pass until a pass's end judged it,
    /// and a set held anew bears no mark of the one taken out; a set is held only where none is.
    ///
    /// # Control
    ///
    /// A set judged steady is waited on. A `begin_wait` that took a set with no mark reds the
    /// first and last refusals; a `fresh` that kept the marks reds the assertion after the set is
    /// taken out; a `hold` that replaced the set held reds the last assertion.
    #[test]
    fn a_loose_set_is_judged_before_a_wait_on_it() {
        let mut kept = owning();
        assert!(kept.hold(Some(set(&[LinkWait::input(FACE)], 1))).is_none());
        assert_eq!(marks(&kept), (false, false));
        assert!(kept.begin_wait().is_none(), "no pass's end judged the set");
        assert!(kept.settle(Some(1), true).is_none());
        assert!(kept.begin_wait().is_some(), "CONTROL: judged steady");
        assert_eq!(marks(&kept), (true, false));
        assert!(kept.take_set().is_some());
        assert!(kept.hold(Some(set(&[LinkWait::input(FACE)], 1))).is_none());
        assert_eq!(
            marks(&kept),
            (false, false),
            "a set held anew bears no mark of the set taken out"
        );
        assert!(
            kept.begin_wait().is_none(),
            "the set held anew is not judged yet"
        );
        assert!(
            kept.hold(Some(set(&[LinkWait::input(OTHER)], 1))).is_some(),
            "a set is held already"
        );
    }
}

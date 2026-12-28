// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the program runs once an answer is over, or once there is room to go on with one
//! (`wz_capi_port::SessionApi::after_answer`): the session's table of what waits (`AnswerWaits`),
//! under its lock.
//!
//! A query's row of the plane stands until its Final left (`FinalHolds::has_row`), so a node waits
//! while its query holds a row and is run by whoever looks next: the end of the answer, or the walk
//! of what the links are owed, which sent a Final its link had no room for. The session's close runs
//! what waits still. Each is run out of the lock with nothing of the session held, since it sends.
//!
//! A node whose run puts what its program held back for the answer (`AfterAnswer::putting`) runs on
//! whatever thread ended the answer, the session's reader among them, which waits for no room. A put
//! of its run therefore waits nowhere and is dropped nowhere: the links that had room take it, and
//! the ones that had none are what the put stands on (`PutStands`), each marked
//! (`owed::OwesMark`) to be looked at with what it is owed. The node keeps its turn, and the walk
//! that looked at them runs it again, whose first put goes to those links alone, from the fragment
//! a link stopped at. A link that went meanwhile is looked at too, and the put then goes to the links
//! that stand. A put of the run that nothing takes, a link of the session's or a subscriber of its own,
//! is answered as one its link lost (`FanoutError::LinkLost`), though one a peer makes by itself with
//! no link is answered as sent: it was held back, and its program was told it would go.

use core::marker::PhantomData;
use core::ptr::{addr_of_mut, NonNull};

use crate::atomic::{AtomicBool, AtomicUsize, Ordering};
use wz_capi_port::{AfterAnswer, AfterRefused, AfterRun, EngineCallbacks, FanoutError, QueryRow};
use wz_platform::os::{self, Mutex};
use wz_session_core::after_answer::AnswerWaits;

use super::seat::this_thread;
use super::table_rows::{RowsHeld, UnmadeRows};

/// The rows of the queries waited for, which the engine's open hands the table's maker.
pub(super) type WaitedRows = UnmadeRows<
    wz_session_core::after_answer::WaitedQuery,
    { wz_session_core::after_answer::MOST_QUERIES },
>;

/// What the put of the run that puts stands on. Where every send ends in its call each such put waits
/// there, and stands on nothing.
#[cfg(wz_owes_answers)]
type PutStands = wz_session_core::after_answer::PutStands<{ crate::arena::FACE_SLOT_WORDS }>;

/// The faces a put waits for to come again, the set a write names of them.
#[cfg(wz_owes_answers)]
pub(super) type PutFaces = wz_session_core::handed::FaceSlots<{ crate::arena::FACE_SLOT_WORDS }>;

/// How a put of the calling thread begins ([`Answered::begin_put`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PutBegins {
    /// It is no put of a run that puts, or one made inside such a put.
    Ordinary,
    /// It is a put of the run, until [`Answered::end_put`].
    OfRun,
    /// The run's last put waits for its links, so this one, behind it, is sent nowhere.
    #[cfg(wz_owes_answers)]
    Behind,
}

/// The nodes that wait for the Final of their queries.
pub(super) struct Answered<Abi: EngineCallbacks> {
    /// Whether a node may wait, so an answer of a session with none costs one atomic read.
    waits: AtomicBool,
    nodes: Mutex<AnswerWaits<RowsHeld>>,
    /// The thread a run that puts is on ([`this_thread`]), 0 for none: the one word a put asks to
    /// find it is no put of such a run.
    puts_on: AtomicUsize,
    /// That run is inside a put of its own.
    in_put: AtomicBool,
    /// Taken with nothing else taken under it.
    #[cfg(wz_owes_answers)]
    stands: Mutex<PutStands>,
    /// How the ABI runs its program's callbacks.
    _abi: PhantomData<fn() -> Abi>,
}

impl<Abi: EngineCallbacks> Answered<Abi> {
    /// A table no node waits in over `rows`, made at `at`, its lock where it stays.
    ///
    /// # Safety
    /// `at` is valid for writes of a table and aligned for it, and what it held is overwritten
    /// without being dropped. The table is not moved from `at` until it is dropped there.
    pub(super) unsafe fn init_at(at: NonNull<Self>, rows: WaitedRows) {
        let at = at.as_ptr();
        // SAFETY: the caller's contract; each field is written once, the lock where it stays.
        unsafe {
            addr_of_mut!((*at).waits).write(AtomicBool::new(false));
            os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).nodes)), |nodes| {
                nodes.write(AnswerWaits::over(rows.table()))
            });
            addr_of_mut!((*at).puts_on).write(AtomicUsize::new(0));
            addr_of_mut!((*at).in_put).write(AtomicBool::new(false));
            #[cfg(wz_owes_answers)]
            os::mutex_in(
                NonNull::new_unchecked(addr_of_mut!((*at).stands)),
                |stands| stands.write(PutStands::NONE),
            );
        }
    }

    /// Keep `node` until what it waits for of `row` has come, `waits` saying whether it has not.
    ///
    /// # Safety
    /// `AnswerWaits::keep`'s.
    pub(super) unsafe fn keep(
        &self,
        node: NonNull<AfterAnswer>,
        row: QueryRow,
        waits: impl FnOnce(QueryRow) -> bool,
    ) -> Result<(), AfterRefused> {
        let mut nodes = self.nodes.lock();
        // Told before the row is read: an answer that ends after the read finds it told, and looks.
        self.waits.store(true, Ordering::SeqCst);
        let kept = if waits(row) {
            // SAFETY: the caller's.
            unsafe { nodes.keep(node, (row.generation, row.rid)) }
        } else {
            Err(AfterRefused::Over)
        };
        self.waits.store(!nodes.is_empty(), Ordering::SeqCst);
        kept
    }

    /// The Final of the query `names` answers for left behind the whole of its answer, told before its
    /// row goes (`AnswerWaits::went_whole`): one atomic read where no node waits.
    pub(super) fn went_whole(&self, names: &dyn Fn(QueryRow) -> bool) {
        if self.waits.load(Ordering::SeqCst) {
            self.nodes
                .lock()
                .went_whole(&|generation, rid| names(QueryRow { generation, rid }));
        }
    }

    /// Run each node of a query `over` answers for, once for the query, asked with whether the node
    /// waits for its room and not for its end. A run that puts and found links with no room has `ask`
    /// mark their faces, and runs again once `looked` answers that each was looked at. One that came
    /// again and did not make that put has `leave` let go of what the links keep of it. `call` calls the
    /// program with each. Called with nothing of the session held.
    pub(super) fn run(
        &self,
        over: &dyn Fn(bool, QueryRow) -> bool,
        call: &dyn Fn(AfterRun),
        #[cfg(wz_owes_answers)] looked: &dyn Fn(&PutFaces) -> bool,
        #[cfg(wz_owes_answers)] ask: &dyn Fn(&PutFaces),
        #[cfg(wz_owes_answers)] leave: &dyn Fn(&PutFaces),
    ) {
        while self.waits.load(Ordering::SeqCst) {
            let mut nodes = self.nodes.lock();
            let taken = nodes.take_over(
                &|room, generation, rid| over(room, QueryRow { generation, rid }),
                &|| {
                    #[cfg(wz_owes_answers)]
                    {
                        let faces = *self.stands.lock().faces();
                        looked(&faces)
                    }
                    // No run of it asked to come again.
                    #[cfg(not(wz_owes_answers))]
                    true
                },
            );
            self.waits.store(!nodes.is_empty(), Ordering::SeqCst);
            drop(nodes);
            let Some(after) = taken else {
                return;
            };
            let Some(turn) = after.puts() else {
                call(after);
                continue;
            };
            self.puts_on.store(this_thread(), Ordering::Relaxed);
            call(after);
            self.puts_on.store(0, Ordering::Relaxed);
            #[cfg(wz_owes_answers)]
            let again = match self.run_ended() {
                // Asked before the node waits: a look that comes first is read at the next turn here.
                Some((faces, true)) => {
                    ask(&faces);
                    true
                }
                Some((faces, false)) => {
                    leave(&faces);
                    false
                }
                None => false,
            };
            #[cfg(not(wz_owes_answers))]
            let again = false;
            let mut nodes = self.nodes.lock();
            nodes.end_run(turn, again);
            self.waits.store(!nodes.is_empty(), Ordering::SeqCst);
        }
    }

    /// What the put of the run that ended stands on (`PutStands::end_run`).
    #[cfg(wz_owes_answers)]
    fn run_ended(&self) -> Option<(PutFaces, bool)> {
        self.stands.lock().end_run()
    }

    /// Whether the calling thread is in a run that puts.
    #[inline(always)]
    pub(super) fn runs_here(&self) -> bool {
        let on = self.puts_on.load(Ordering::Relaxed);
        on != 0 && on == this_thread()
    }

    /// Whether the calling thread is in a put of such a run, which waits for no room and comes back.
    #[inline(always)]
    pub(super) fn comes_back(&self) -> bool {
        self.runs_here() && self.in_put.load(Ordering::Relaxed)
    }

    /// Begin a put of the calling thread.
    #[inline(always)]
    pub(super) fn begin_put(&self) -> PutBegins {
        if !self.runs_here() || self.in_put.load(Ordering::Relaxed) {
            return PutBegins::Ordinary;
        }
        #[cfg(wz_owes_answers)]
        if self.stands.lock().lacked() {
            return PutBegins::Behind;
        }
        self.in_put.store(true, Ordering::Relaxed);
        PutBegins::OfRun
    }

    /// End the put [`Self::begin_put`] began, which came to `sent`: what its caller is told.
    pub(super) fn end_put(&self, sent: Result<usize, FanoutError>) -> Result<usize, FanoutError> {
        self.in_put.store(false, Ordering::Relaxed);
        #[cfg(wz_owes_answers)]
        let sent = self.stands.lock().end_put(sent, FanoutError::ComesBack);
        sent
    }

    /// End a put that its door makes again another way.
    pub(super) fn leave_put(&self) {
        self.in_put.store(false, Ordering::Relaxed);
    }

    /// End a put its filter held back: the faces whose links may keep a chain of it.
    #[cfg(wz_owes_answers)]
    pub(super) fn drop_put(&self) -> Option<PutFaces> {
        self.leave_put();
        self.stands.lock().drop_put()
    }

    /// Nothing took the put, though no link refused it.
    #[cfg(all(wz_owes_answers, wz_puts_let_go))]
    pub(super) fn untaken(&self) {
        self.stands.lock().untaken();
    }

    /// Whether the put went nowhere, `up` saying whether a link or a group is up
    /// (`PutStands::went_nowhere`).
    #[cfg(wz_owes_answers)]
    pub(super) fn went_nowhere(&self, up: bool) -> bool {
        self.stands.lock().went_nowhere(up)
    }

    /// Whether the put its filter held back is lost and not unwanted, `gone` saying whether a link of
    /// those it stood on went (`PutStands::lost`).
    #[cfg(wz_owes_answers)]
    pub(super) fn lost(&self, gone: impl FnOnce(&PutFaces) -> bool) -> bool {
        self.stands.lock().lost(gone)
    }

    /// What the sends of the put on its links came to, as its caller reads on
    /// (`PutStands::settle`).
    #[cfg(wz_owes_answers)]
    pub(super) fn settle(&self, sent: Result<usize, FanoutError>) -> Result<usize, FanoutError> {
        self.stands.lock().settle(sent, FanoutError::ComesBack)
    }

    /// The put found no room on `faces`, and a link or a group took it where `took`.
    #[cfg(all(wz_owes_answers, not(wz_dial_alone)))]
    pub(super) fn lacks(&self, faces: &PutFaces, took: bool) {
        self.stands.lock().lacks(faces, took);
    }

    /// The put found no room on the dial role's one face.
    #[cfg(all(wz_owes_answers, wz_dial_alone))]
    pub(super) fn lacks_dial(&self) {
        let mut dialled = PutFaces::none(0);
        dialled.insert(0);
        self.stands.lock().lacks(&dialled, false);
    }

    /// The faces the put made again goes to, of those `up` says hold a link (`PutStands::left`).
    #[cfg(all(wz_owes_answers, not(wz_dial_alone)))]
    pub(super) fn faces_left(&self, up: impl Fn(usize) -> bool) -> Option<PutFaces> {
        self.stands.lock().left(up)
    }

    /// Whether the put is made again and something took it before, so no group is sent it again.
    #[cfg(all(
        wz_owes_answers,
        any(
            all(wz_puts_let_go, not(any(wz_face_places, wz_send_lock))),
            all(feature = "group", wz_face_places),
            all(feature = "group", feature = "multicast-beside-unicast", wz_send_lock)
        )
    ))]
    pub(super) fn took_before(&self) -> bool {
        self.stands.lock().took_before()
    }

    /// Run `f`, which calls into the program inside a put of the run, with no put of the program's
    /// taken for one of the run's.
    #[cfg(feature = "local-subscriber")]
    pub(super) fn outside_put<R>(&self, f: impl FnOnce() -> R) -> R {
        if !self.comes_back() {
            return f();
        }
        let on = self.puts_on.swap(0, Ordering::Relaxed);
        let done = f();
        self.puts_on.store(on, Ordering::Relaxed);
        done
    }

    /// Run whatever waits, and keep nothing from here on.
    #[inline(never)]
    pub(super) fn close(&self) {
        loop {
            // The lock is let go of before the node runs.
            let taken = self.nodes.lock().close();
            let Some(after) = taken else {
                return;
            };
            // Its puts are ordinary ones, refused by a closed session: none waits for a link.
            let turn = after.puts();
            Abi::run_after(after);
            if let Some(turn) = turn {
                self.nodes.lock().end_run(turn, false);
            }
        }
    }
}

/// A session let go of unclosed runs what waits still, which lets go of what the program handed it.
impl<Abi: EngineCallbacks> Drop for Answered<Abi> {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use core::cell::Cell;
    use std::boxed::Box;
    use wz_capi_port::PortCallbacks;

    /// A query answered already keeps nothing, and leaves an answer's end nothing to look for; one
    /// that waits is looked for until it ran, and a table let go of unclosed runs what waits. Turned
    /// red by a refusal that leaves the table to be looked through at every answer's end, one that
    /// hides a node that waits, or a table dropped with a node in it.
    #[test]
    fn a_table_is_looked_through_while_a_node_waits() {
        unsafe extern "C" fn count(context: *mut core::ffi::c_void) {
            // SAFETY: the counter below, which outlives the table.
            let ran = unsafe { &*context.cast::<Cell<u32>>() };
            ran.set(ran.get() + 1);
        }
        let ran = Cell::new(0);
        let node = AfterAnswer::new(count, core::ptr::from_ref(&ran).cast_mut().cast());
        let place = Box::into_raw(Box::new(
            core::mem::MaybeUninit::<Answered<PortCallbacks>>::uninit(),
        ));
        let place = place.cast::<Answered<PortCallbacks>>();
        // SAFETY: the box's memory is a table's, and stays where it is until the box is dropped.
        let table = unsafe {
            Answered::init_at(NonNull::new_unchecked(place), UnmadeRows::for_a_test(0xa5));
            Box::from_raw(place)
        };
        let keep = |rid, answers| {
            let row = QueryRow { generation: 1, rid };
            // SAFETY: the node outlives the table, and runs on this thread alone.
            unsafe { table.keep(NonNull::from(&node), row, |_| answers) }
        };
        assert_eq!(keep(1, false), Err(AfterRefused::Over));
        assert!(!table.waits.load(Ordering::SeqCst));
        assert_eq!(keep(2, true), Ok(()));
        assert_eq!(keep(3, false), Err(AfterRefused::Over));
        assert!(table.waits.load(Ordering::SeqCst), "one waits");
        let run = |over: &dyn Fn(bool, QueryRow) -> bool| {
            table.run(
                over,
                &PortCallbacks::run_after,
                #[cfg(wz_owes_answers)]
                &|_| true,
                #[cfg(wz_owes_answers)]
                &|_| unreachable!("no run of the table puts"),
                #[cfg(wz_owes_answers)]
                &|_| unreachable!("no run of the table puts"),
            )
        };
        run(&|_, _| false);
        assert_eq!(ran.get(), 0, "CONTROL: answered yet");
        run(&|_, row| row.rid == 2);
        assert_eq!(ran.get(), 1);
        assert!(!table.waits.load(Ordering::SeqCst), "nothing looked for");
        assert_eq!(keep(4, true), Ok(()));
        drop(table);
        assert_eq!(ran.get(), 2, "the drop ran what waited");
    }
}

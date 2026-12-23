// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the program runs once an answer is over (`wz_capi_port::SessionApi::after_answer`): a
//! list, through each node's own memory, of what waits for the Final of a query.
//!
//! A query's row of the plane stands until its Final left (`FinalHolds::has_row`), so a node waits
//! while its query holds a row and is run by whoever looks next: the end of the answer, or the walk
//! of what the links are owed, which sent a Final its link had no room for. The session's close runs
//! what waits still. Each is run out of the list's lock with nothing of the session held, since it
//! sends.

use core::ptr::{addr_of_mut, NonNull};

use crate::atomic::{AtomicBool, Ordering};
use wz_capi_port::{AfterAnswer, QueryRow};
use wz_platform::os::{self, Mutex};

/// The nodes that wait for the Final of their query.
pub(super) struct Answered {
    /// Whether a node may wait, so an answer of a session with none costs one atomic read.
    waits: AtomicBool,
    nodes: Mutex<AnswerNodes>,
}

struct AnswerNodes {
    /// The node kept last, null for none.
    last: *mut AfterAnswer,
    /// The session closed: a node kept from here would wait for good.
    closed: bool,
}

// SAFETY: the nodes are reached under the list's lock alone, and each names what may be called on
// any thread (`AfterAnswer::new`).
unsafe impl Send for AnswerNodes {}

impl Answered {
    /// A list no node waits in, made at `at`, its lock where it stays.
    ///
    /// # Safety
    /// `at` is valid for writes of a list and aligned for it, and what it held is overwritten
    /// without being dropped. The list is not moved from `at` until it is dropped there.
    pub(super) unsafe fn init_at(at: NonNull<Self>) {
        let at = at.as_ptr();
        // SAFETY: the caller's contract; each field is written once, the lock where it stays.
        unsafe {
            addr_of_mut!((*at).waits).write(AtomicBool::new(false));
            os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).nodes)), |nodes| {
                nodes.write(AnswerNodes {
                    last: core::ptr::null_mut(),
                    closed: false,
                })
            });
        }
    }

    /// Keep `node` until its query's answer is over, `answers` saying whether a query's is not:
    /// `false`, keeping nothing, once it is, and on a session closed.
    ///
    /// # Safety
    /// `node` stands, unmoved, until it has run, and is kept once.
    pub(super) unsafe fn keep(
        &self,
        node: NonNull<AfterAnswer>,
        answers: impl FnOnce(QueryRow) -> bool,
    ) -> bool {
        // SAFETY: the caller's.
        let kept = unsafe { node.as_ref() };
        let mut nodes = self.nodes.lock();
        // Told before the row is read: an answer that ends after the read finds it told, and looks.
        self.waits.store(true, Ordering::SeqCst);
        if nodes.closed || !answers(kept.row()) {
            self.waits.store(!nodes.last.is_null(), Ordering::SeqCst);
            return false;
        }
        kept.link(nodes.last);
        nodes.last = node.as_ptr();
        true
    }

    /// Run each node `over` names the query of, in the order they were kept. Called with nothing
    /// of the session held.
    pub(super) fn run(&self, over: &dyn Fn(QueryRow) -> bool) {
        if self.waits.load(Ordering::SeqCst) {
            self.run_taken(Some(over));
        }
    }

    /// Run every node, and keep none from here on.
    pub(super) fn close(&self) {
        self.run_taken(None);
    }

    /// Run the nodes `over` names the query of, out of the list, in the order they were kept:
    /// with no `over`, every node, the list closed. One body for every caller, the session's close
    /// and its drop among them.
    #[inline(never)]
    fn run_taken(&self, over: Option<&dyn Fn(QueryRow) -> bool>) {
        let mut nodes = self.nodes.lock();
        nodes.closed |= over.is_none();
        let mut taken = core::ptr::null_mut();
        let mut before: Option<NonNull<AfterAnswer>> = None;
        let mut at = nodes.last;
        while let Some(here) = NonNull::new(at) {
            // SAFETY: a node in the list stands until it has run (`Self::keep`).
            let node = unsafe { here.as_ref() };
            at = node.next();
            if over.is_some_and(|over| !over(node.row())) {
                before = Some(here);
                continue;
            }
            match before {
                // SAFETY: as above.
                Some(before) => unsafe { before.as_ref() }.link(at),
                None => nodes.last = at,
            }
            node.link(taken);
            taken = here.as_ptr();
        }
        self.waits.store(!nodes.last.is_null(), Ordering::SeqCst);
        drop(nodes);
        let mut first = taken;
        while let Some(here) = NonNull::new(first) {
            // SAFETY: a node taken stands until it has run, which is here, once; its link is read
            // before.
            unsafe {
                first = here.as_ref().next();
                AfterAnswer::run(here);
            }
        }
    }
}

/// A session let go of unclosed runs what waits still, which lets go of what the program handed it.
impl Drop for Answered {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use std::boxed::Box;
    use std::cell::RefCell;
    use std::vec::Vec;

    std::thread_local! {
        static RAN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    /// A list made where it lies in its box.
    fn list() -> Box<Answered> {
        let place = Box::into_raw(Box::new(core::mem::MaybeUninit::<Answered>::uninit()));
        let place = place.cast::<Answered>();
        // SAFETY: the box's memory is a list's, and stays where it is until the box is dropped.
        unsafe {
            Answered::init_at(NonNull::new(place).expect("a box"));
            Box::from_raw(place)
        }
    }

    fn row(rid: u32) -> QueryRow {
        QueryRow { generation: 1, rid }
    }

    unsafe fn ran(at: *mut core::ffi::c_void) {
        RAN.with(|ran| ran.borrow_mut().push(at as usize as u32));
    }

    /// Keep a node of the query `rid` in `list`, whose run is told by that id.
    fn keep(list: &Answered, rid: u32, answers: bool) -> bool {
        // SAFETY: the function reads no memory.
        let node = unsafe { AfterAnswer::new(ran, rid as usize as *mut _, row(rid)) };
        // SAFETY: a node leaked stands for good.
        unsafe { list.keep(NonNull::from(Box::leak(Box::new(node))), |_| answers) }
    }

    fn told() -> Vec<u32> {
        RAN.with(|ran| core::mem::take(&mut *ran.borrow_mut()))
    }

    /// The nodes of the answers that are over run, once, in the order they were kept, and the rest
    /// wait, wherever in the list they lie. Turned red by a take that loses the nodes beside one it
    /// unlinks, or leaves it linked.
    #[test]
    fn each_node_runs_once_its_answer_is_over() {
        let list = list();
        for rid in 1..=5 {
            assert!(keep(&list, rid, true));
        }
        list.run(&|row| row.rid % 2 == 1);
        assert_eq!(told(), [1, 3, 5]);
        list.run(&|row| row.rid % 2 == 1);
        assert_eq!(told(), [], "once");
        list.run(&|_| true);
        assert_eq!(told(), [2, 4], "CONTROL: the rest waited");
        assert!(!list.waits.load(Ordering::SeqCst), "nothing looked for");
    }

    /// A node of a query answered already, and one on a list closed, is kept nowhere and never
    /// runs; the close runs what waited. Turned red by a refused node that runs, or by one kept
    /// after the close, which nothing would run.
    #[test]
    fn a_query_answered_already_and_a_closed_session_keep_nothing() {
        let list = list();
        assert!(!keep(&list, 1, false), "answered already");
        assert!(!list.waits.load(Ordering::SeqCst));
        assert!(keep(&list, 2, true));
        assert!(!keep(&list, 3, false), "refused beside one that waits");
        assert!(list.waits.load(Ordering::SeqCst), "which is looked for yet");
        list.close();
        assert_eq!(told(), [2], "CONTROL: the close runs what waited");
        assert!(!keep(&list, 4, true), "closed");
        drop(list);
        assert_eq!(told(), []);
    }
}

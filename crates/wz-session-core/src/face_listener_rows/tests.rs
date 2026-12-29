// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;
use crate::face::LinkTexts;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::Mutex as StdMutex;

/// The rows a listener reaches back into, by the pointer the test hands it once it is declared.
struct RowsAt<L>(*const ListenerRows<L>);

impl<L> RowsAt<L> {
    fn of(rows: &ListenerRows<L>) -> Self {
        Self(core::ptr::from_ref(rows))
    }

    /// The rows.
    ///
    /// # Safety
    /// The rows outlive the borrow, as a test's rows outlive every listener of it.
    unsafe fn rows<'a>(self) -> &'a ListenerRows<L> {
        // SAFETY: the caller's.
        unsafe { &*self.0 }
    }
}

/// Where a listener finds its own row once it is declared: the rows and its id, written after.
type RowOnceDeclared<L> = Arc<StdMutex<Option<(RowsAt<L>, usize)>>>;

impl<L> Clone for RowsAt<L> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<L> Copy for RowsAt<L> {}

// SAFETY: the rows are read through it alone, and they are `Sync` as the test's listeners are.
unsafe impl<L> Send for RowsAt<L> {}
// SAFETY: as `Send`.
unsafe impl<L> Sync for RowsAt<L> {}

/// What the listeners of a test did, in order: each by its name.
#[derive(Default)]
struct Log(StdMutex<Vec<(&'static str, &'static str)>>);

impl Log {
    fn push(&self, name: &'static str, what: &'static str) {
        self.0
            .lock()
            .expect("an unpoisoned lock")
            .push((name, what));
    }

    fn taken(&self) -> Vec<(&'static str, &'static str)> {
        core::mem::take(&mut *self.0.lock().expect("an unpoisoned lock"))
    }
}

/// A listener: the change it is owed from, the transport it is narrowed to, its name, the log it
/// writes, and the listener it undeclares from inside its call, when it is to, by the address of
/// the rows and its id. Its end is logged as it drops.
struct Heard {
    since: u64,
    transport: Option<([u8; 16], bool)>,
    name: &'static str,
    log: Arc<Log>,
    undeclares: RowOnceDeclared<Heard>,
}

impl FaceListener for Heard {
    fn since(&self) -> u64 {
        self.since
    }

    fn transport(&self) -> Option<([u8; 16], bool)> {
        self.transport
    }

    fn call(&self, _: ListenerPlane, _: FaceEventKind, _: &NumberedRow) {
        self.log.push(self.name, "heard");
        let undeclares = self.undeclares.lock().expect("an unpoisoned lock").take();
        if let Some((rows, id)) = undeclares {
            // SAFETY: the rows the address names outlive every call of the test.
            unsafe { rows.rows() }.undeclare(id);
            self.log.push(self.name, "undeclared");
        }
    }
}

impl Drop for Heard {
    fn drop(&mut self) {
        self.log.push(self.name, "ended");
    }
}

/// The listeners of a session of `limits`, in a box they stay in.
fn listeners(limits: &SessionLimits) -> Box<ListenerRows<Heard>> {
    // SAFETY: the box's place is valid for writes of the listeners, which stay there.
    crate::plane_lock::boxed_at(|at| unsafe { ListenerRows::init_at(at, limits) })
}

/// A listener named `name` of `plane`, owed the changes from `since` of every transport,
/// writing `log`.
fn declare(
    rows: &ListenerRows<Heard>,
    plane: ListenerPlane,
    since: u64,
    name: &'static str,
    log: &Arc<Log>,
) -> Option<usize> {
    rows.declare(plane, heard(since, None, name, log)).ok()
}

/// A listener named `name` writing `log`, owed the changes from `since` of `transport`.
fn heard(
    since: u64,
    transport: Option<([u8; 16], bool)>,
    name: &'static str,
    log: &Arc<Log>,
) -> Heard {
    Heard {
        since,
        transport,
        name,
        log: log.clone(),
        undeclares: Arc::default(),
    }
}

/// The one row of a face of one link to the peer `zid`, numbered `at`.
fn told_of(at: u64, zid: u8) -> NumberedRow {
    let (ends, group, texts) = LinkTexts::written("tcp/a", "tcp/b", None);
    let row = FaceLinkRow {
        cause: crate::link::LinkCause::UNSTATED,
        zid: [zid; 16],
        whatami: 1,
        is_qos: false,
        is_multicast: false,
        is_shm: false,
        link: 0,
        links: 1,
        ends,
        kind: None,
        mtu: 0,
        group,
        closed_whole: false,
        said: crate::face::SaidAt::NONE,
    };
    NumberedRow::new(at, row, texts)
}

/// [`told_of`] the peer 3.
fn told(at: u64) -> NumberedRow {
    told_of(at, 3)
}

/// An arrival is told the transport listener and then the link listener, and a departure the
/// link listener first, whatever order they were declared in; a listener is told no change taken
/// out before it was written. Turned red by a walk of the rows in one direction for both changes,
/// by rows given in the order of the declares, or by a row told past its number.
#[test]
fn a_change_is_told_in_picos_order_to_the_listeners_owed_it() {
    let log = Arc::new(Log::default());
    let rows = listeners(&SessionLimits::BUILD);
    assert!(!rows.listening(), "CONTROL: none declared");
    declare(&rows, ListenerPlane::Links, 5, "link", &log).expect("a row");
    declare(&rows, ListenerPlane::Transports, 6, "transport", &log).expect("a row");
    assert!(rows.listening());
    rows.tell(FaceEventKind::Up, &told(4));
    assert_eq!(log.taken(), [], "taken out before either was written");
    rows.tell(FaceEventKind::Up, &told(5));
    assert_eq!(log.taken(), [("link", "heard")], "owed by one");
    rows.tell(FaceEventKind::Up, &told(6));
    assert_eq!(log.taken(), [("transport", "heard"), ("link", "heard")]);
    rows.tell(FaceEventKind::Down, &told(7));
    assert_eq!(log.taken(), [("link", "heard"), ("transport", "heard")]);
    rows.close();
    assert!(!rows.listening(), "the close let go of both");
    assert_eq!(log.taken(), [("transport", "ended"), ("link", "ended")]);
}

/// The rows of `rows` whose gate is made.
fn made(rows: &ListenerRows<Heard>) -> Vec<usize> {
    (0..ROWS).filter(|at| rows.made(*at).is_some()).collect()
}

/// An open makes no row's gate: the declare that first takes a row does, and the next listener of
/// the row takes the same gate. Neither a change told nor a close reads a gate not made. Turned red
/// by rows made with the listeners, or by a declare that makes the gate of a row again.
#[test]
fn a_rows_gate_is_made_by_the_declare_that_first_takes_it() {
    let log = Arc::new(Log::default());
    let rows = listeners(&SessionLimits::BUILD);
    assert!(made(&rows).is_empty(), "none by the open");
    rows.tell(FaceEventKind::Up, &told(0));
    let first = declare(&rows, ListenerPlane::Links, 0, "first", &log).expect("a row");
    assert_eq!(made(&rows), [FIRST_LINK_ROW], "the row it took alone");
    rows.undeclare(first);
    assert!(!rows.listening(), "a gate made is no listener");
    let next = declare(&rows, ListenerPlane::Links, 0, "next", &log).expect("the row it left");
    assert_eq!(made(&rows), [FIRST_LINK_ROW], "the same row");
    assert_eq!(
        Some(next),
        first.checked_add(ROWS),
        "the row numbers on from its last, so its gate was not made again"
    );
    rows.tell(FaceEventKind::Up, &told(1));
    drop(rows);
    assert_eq!(
        log.taken(),
        [("first", "ended"), ("next", "heard"), ("next", "ended")],
        "the listeners' own drop ends the one that stands"
    );
}

/// A row whose gate another declare makes now is that declare's: one beside it takes the next row,
/// and neither a change told nor a close waits for the gate. The CONTROL is the first row taken once
/// its gate is no longer being made. Turned red by a declare that makes the gate of a row another
/// has begun, or by a reader of a gate not made.
#[test]
fn a_row_whose_gate_another_declare_makes_is_passed_over() {
    if MAX_LINK_EVENTS_LISTENERS < 2 {
        return;
    }
    let log = Arc::new(Log::default());
    let rows = listeners(&SessionLimits::BUILD);
    rows.ids[FIRST_LINK_ROW].store(MAKING, Ordering::Relaxed);
    let beside = declare(&rows, ListenerPlane::Links, 0, "beside", &log).expect("the next row");
    assert_ne!(row_of(beside), FIRST_LINK_ROW);
    assert_eq!(
        made(&rows),
        [row_of(beside)],
        "the other's is not made here"
    );
    rows.tell(FaceEventKind::Up, &told(0));
    rows.close();
    assert_eq!(log.taken(), [("beside", "heard"), ("beside", "ended")]);
    rows.ids[FIRST_LINK_ROW].store(UNMADE, Ordering::Relaxed);
    let first = declare(&rows, ListenerPlane::Links, 0, "first", &log).expect("a row");
    assert_eq!(row_of(first), FIRST_LINK_ROW, "CONTROL: free to be made");
}

/// Two declares that come to one row whose gate is not made each end with a row of its own, whichever
/// of them the row falls to, and neither waits for the other: the one that read the row as free to
/// make finds it taken by one beside it and takes the next, and one that comes while the gate is
/// being made passes it over. The second declare runs inside the first, between its steps, so no
/// thread decides which comes first. Turned red by a declare that takes the row it read without asking
/// whether another took it since: both would hold the first row, and the first's listener would be
/// lost under the second.
#[test]
fn two_declares_at_one_unmade_row_each_take_a_row() {
    if MAX_LINK_EVENTS_LISTENERS < 2 {
        return;
    }
    for (step, outer, inner) in [
        (UNMADE, FIRST_LINK_ROW + 1, FIRST_LINK_ROW),
        (MAKING, FIRST_LINK_ROW, FIRST_LINK_ROW + 1),
    ] {
        let log = Arc::new(Log::default());
        let rows = listeners(&SessionLimits::BUILD);
        let second = core::cell::Cell::new(None);
        let first = rows
            .declare_beside(
                ListenerPlane::Links,
                heard(0, None, "first", &log),
                |word| {
                    if word == step && second.get().is_none() {
                        second.set(declare(&rows, ListenerPlane::Links, 0, "second", &log));
                    }
                },
            )
            .ok()
            .expect("a row");
        let second = second.get().expect("the other declare's row");
        assert_eq!(
            (row_of(first), row_of(second)),
            (outer, inner),
            "the second came at the word {step}"
        );
        rows.tell(FaceEventKind::Up, &told(0));
        let mut told_to = log.taken();
        told_to.sort_unstable();
        assert_eq!(
            told_to,
            [("first", "heard"), ("second", "heard")],
            "both stand"
        );
        rows.undeclare(first);
        assert_eq!(log.taken(), [("first", "ended")], "each by its own id");
        rows.close();
        assert_eq!(log.taken(), [("second", "ended")]);
    }
}

/// The listeners of one plane are told a change in the order they were declared in, a departure as
/// an arrival, while the planes are told a departure in the other order. CONTROL: the arrival, which
/// a walk back along every row on a departure tells the same. Turned red by that walk, which tells
/// a departure to the listener declared last first.
#[test]
fn the_listeners_of_a_plane_are_told_a_departure_in_the_order_they_were_declared() {
    let log = Arc::new(Log::default());
    let rows = listeners(&SessionLimits::BUILD);
    for (plane, name) in [
        (ListenerPlane::Transports, "transport 1"),
        (ListenerPlane::Links, "link 1"),
        (ListenerPlane::Transports, "transport 2"),
        (ListenerPlane::Links, "link 2"),
    ] {
        declare(&rows, plane, 0, name, &log).expect("a row");
    }
    rows.tell(FaceEventKind::Up, &told(0));
    assert_eq!(
        log.taken(),
        ["transport 1", "transport 2", "link 1", "link 2"].map(|name| (name, "heard")),
        "CONTROL: an arrival"
    );
    rows.tell(FaceEventKind::Down, &told(1));
    assert_eq!(
        log.taken(),
        ["link 1", "link 2", "transport 1", "transport 2"].map(|name| (name, "heard")),
        "a departure"
    );
    rows.close();
}

/// A link listener narrowed to one transport hears that transport's links alone, and a transport
/// listener hears a face's arrival by its first row alone. CONTROL: a link listener of every
/// transport hears every link. Turned red by a row that reads no narrowing (`hears`), or tells a
/// transport listener a row that is not its face's first.
#[test]
fn a_listener_hears_only_the_changes_of_what_it_listens_to() {
    let log = Arc::new(Log::default());
    let rows = listeners(&SessionLimits::BUILD);
    let narrowed = heard(0, Some(([3; 16], false)), "narrowed", &log);
    assert!(rows.declare(ListenerPlane::Links, narrowed).is_ok());
    declare(&rows, ListenerPlane::Links, 0, "every", &log).expect("a row");
    declare(&rows, ListenerPlane::Transports, 0, "transport", &log).expect("a row");
    rows.tell(FaceEventKind::Up, &told_of(0, 9));
    assert_eq!(
        log.taken(),
        [("transport", "heard"), ("every", "heard")],
        "another transport's link reaches the listener of every transport alone"
    );
    let mut second = told(1);
    second.row.link = 1;
    second.row.links = 2;
    rows.tell(FaceEventKind::Up, &second);
    assert_eq!(
        log.taken(),
        [("narrowed", "heard"), ("every", "heard")],
        "CONTROL: its own transport's link reaches both; the transport listener hears no second row"
    );
    rows.close();
}

/// A listener undeclared from inside its own call is let go of as the call returns, not while its
/// closure runs, and is told nothing after; its row goes to the next listener, whose id the
/// first's does not name. CONTROL: undeclared from outside, a listener ends at once. Turned red by
/// an undeclare that waits on the call it is made from (the test never ends), that ends the
/// closure inside its call, or by an id that names whichever listener its row holds.
#[test]
fn a_listener_undeclared_inside_its_call_ends_as_the_call_returns() {
    let log = Arc::new(Log::default());
    let rows = listeners(&SessionLimits::BUILD);
    let first = heard(0, None, "first", &log);
    let undeclares = first.undeclares.clone();
    let id = rows
        .declare(ListenerPlane::Links, first)
        .ok()
        .expect("a row");
    *undeclares.lock().expect("an unpoisoned lock") = Some((RowsAt::of(&rows), id));
    rows.tell(FaceEventKind::Up, &told(0));
    assert_eq!(
        log.taken(),
        [
            ("first", "heard"),
            ("first", "undeclared"),
            ("first", "ended")
        ]
    );
    rows.tell(FaceEventKind::Down, &told(1));
    assert_eq!(log.taken(), [], "told nothing after");
    let next = declare(&rows, ListenerPlane::Links, 0, "second", &log).expect("the row it freed");
    assert_ne!(next, id, "an id names one listener");
    assert_eq!(next.checked_rem(ROWS), id.checked_rem(ROWS), "in one row");
    rows.undeclare(id);
    rows.tell_announced(id, FaceEventKind::Up, &told(2));
    assert_eq!(log.taken(), [], "the first's id reaches no later listener");
    rows.tell_announced(next, FaceEventKind::Up, &told(2));
    rows.undeclare(next);
    assert_eq!(
        log.taken(),
        [("second", "heard"), ("second", "ended")],
        "CONTROL: told by its id, and ended at once"
    );
}

/// A listener that looks, as it ends, whether its row's gate is free: by the address of the rows
/// and its id, written once it is declared; it undeclares itself from inside its call when
/// `inside` says so.
struct LooksAtGate {
    log: Arc<Log>,
    at: RowOnceDeclared<LooksAtGate>,
    inside: bool,
}

impl LooksAtGate {
    fn rows_and_id(&self) -> Option<(&ListenerRows<LooksAtGate>, usize)> {
        let (rows, id) = (*self.at.lock().expect("an unpoisoned lock"))?;
        // SAFETY: the rows the address names outlive every listener of the test.
        Some((unsafe { rows.rows() }, id))
    }
}

impl FaceListener for LooksAtGate {
    fn since(&self) -> u64 {
        0
    }

    fn transport(&self) -> Option<([u8; 16], bool)> {
        None
    }

    fn call(&self, _: ListenerPlane, _: FaceEventKind, _: &NumberedRow) {
        self.log.push("looks", "heard");
        if !self.inside {
            return;
        }
        if let Some((rows, id)) = self.rows_and_id() {
            rows.undeclare(id);
        }
    }
}

impl Drop for LooksAtGate {
    fn drop(&mut self) {
        let free = self
            .rows_and_id()
            .and_then(|(rows, id)| Some(rows.made(row_of(id))?.gate.gate.try_lock().is_some()));
        self.log.push(
            "looks",
            match free {
                Some(true) => "ended past the gate",
                Some(false) => "ended under the gate",
                None => "ended",
            },
        );
    }
}

/// A listener's end runs with its row's gate let go of, so the end may reach the session and the
/// rows: undeclared from another call and undeclared from inside its own. Turned red by a let-go
/// of the listener before the guard of its gate is dropped.
#[test]
fn a_listener_ends_past_its_rows_gate() {
    let log = Arc::new(Log::default());
    let rows: Box<ListenerRows<LooksAtGate>> = crate::plane_lock::boxed_at(|at| {
        // SAFETY: the box's place is valid for writes of the listeners, which stay there.
        unsafe { ListenerRows::init_at(at, &SessionLimits::BUILD) }
    });
    for inside in [false, true] {
        let at = Arc::new(StdMutex::new(None));
        let listener = LooksAtGate {
            log: log.clone(),
            at: at.clone(),
            inside,
        };
        let id = rows
            .declare(ListenerPlane::Links, listener)
            .ok()
            .expect("a row");
        *at.lock().expect("an unpoisoned lock") = Some((RowsAt::of(&rows), id));
        if inside {
            rows.tell(FaceEventKind::Up, &told(0));
        } else {
            rows.undeclare(id);
        }
    }
    assert_eq!(
        log.taken(),
        [
            ("looks", "ended past the gate"),
            ("looks", "heard"),
            ("looks", "ended past the gate")
        ]
    );
}

/// A plane's listeners are held to its share of the rows and to what the session's limits admit
/// of it, and leave the other plane its own; one past them is handed back and ended by the
/// caller. Turned red by a declare that counts the rows of both planes, or reads the build's share
/// alone.
#[test]
fn each_plane_is_held_to_its_own_share() {
    let log = Arc::new(Log::default());
    let mut limited = SessionLimits::BUILD;
    let one = limited.select_max_transport_events_listeners(Quota::at_most(1));
    let rows = listeners(&limited);
    let held = |plane| {
        (0..ROWS)
            .take_while(|_| declare(&rows, plane, 0, "each", &log).is_some())
            .count()
    };
    let transports = if one.is_ok() {
        1
    } else {
        MAX_TRANSPORT_EVENTS_LISTENERS
    };
    assert_eq!(held(ListenerPlane::Transports), transports);
    assert_eq!(held(ListenerPlane::Links), MAX_LINK_EVENTS_LISTENERS);
    assert_eq!(
        log.taken(),
        [("each", "ended"), ("each", "ended")],
        "each refused listener was the caller's to end"
    );
    rows.close();
}

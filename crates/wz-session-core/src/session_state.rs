// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's state as its layer (L3) holds it, apart from what the links carry and from the
//! engine that drives both: what the session declared and asked, over every link.
//!
//! The state is a value with no I/O of its own. An engine names the parts it keeps of an engine of
//! its own kind through [`SessionParts`]: the application's half that holds its tables, what
//! builds each face's set, the plane its queryables answer through and the like, each the engine's
//! own type, and `()` for a part its build leaves out, so a build without a plane keeps no field
//! of it and no `cfg` of a feature reaches the struct: this crate's features are unified across
//! the workspace and the engine's are not, so a field that followed either could be there for one
//! and not the other.
//! What every engine keeps alike (the count of the session's own requests, where the matching
//! listeners were last read) is this crate's; where the session's keys are kept follows the policy
//! of its tables, which the engine names with them ([`SessionParts::Keys`]).
//!
//! [`SessionParts`]: crate::session_state::SessionParts

use core::cell::Cell;

use crate::bounded::Storage;
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
use crate::face_plane::{FaceReports, Seat, Untold};
use crate::replay_pacing::ReplayPacing;
use crate::rising_count::RisingCount;
use crate::session_tables::{KeyForm, KeyexprRef, Retraction, RowCallbacks, SessionTables};
use crate::wire_id::{EntityId, RequestId};

/// The parts of a session's state an engine keeps in types of its own: each is `()` where the
/// engine's build leaves the part out. The application's half is the one part the state reads
/// itself: it keeps the session's tables ([`Self::tables`]), which the session's own declarations
/// are numbered and named by and its pending gets are rows of.
pub trait SessionParts {
    /// What the engine keeps of its own beside the session under the same hold: its links and
    /// what they run on, its config and its policies. The state's first part, dropped first, so a
    /// link is let go of before the tables and keys its declarations name.
    type Engine;
    /// The session's table of its faces: each face's row, what its watchers are still to be told of
    /// it, and the kind of face each place holds ([`crate::face_table::FaceTable`]), the rows its
    /// link machine reads by the face's place. Dropped after the engine's part and before the
    /// session's other parts: its rows read the keys the application's half holds.
    type Faces;
    /// What the application holds: the session's tables, once for the session however many faces
    /// it holds. Dropped after the faces' rows, whose sets read the keys it holds.
    type App;
    /// What the faces that went still owe the program, kept apart from the faces' records: the
    /// tokens of a lost link not yet retracted to the liveliness subscribers, in the order the
    /// faces went.
    type Departed;
    /// The callbacks the rows of the session's tables hold.
    type Callbacks: RowCallbacks;
    /// Where the session's tables keep their rows.
    type Storage: Storage;
    /// The handle of the store the rows of those tables keep their keys in, as their policy keeps
    /// them: the session's key arena where the tables take their memory at the open
    /// ([`KeySpace`](crate::key_arena::KeySpace)), its key budget where they take it at their
    /// first row.
    type Keys;
    /// Where a face coming up or going is reported.
    type Watchers;
    /// The program's watches of what the peers declare, beside the watchers of the faces: what
    /// the dispatch of a face's records tells them is held for them.
    type DeclWatches;
    /// Where what the dispatch of a face's records matches goes: a handle of the session's
    /// queryables' plane, which each dispatch borrows.
    type Delivery;
    /// How many rows each table of the session's own declarations was lent: what a write filter of
    /// each plane is held to.
    type Entities;
    /// The plane the session's queryables answer through.
    type Queryables;
    /// The plane the session's gets are handed their replies through.
    type Gets;
    /// The key ids every node of the deployment shares, which the session was opened with
    /// (`shared_key_ids`, an `Option` of them where the engine keeps them).
    type KeyIds;
    /// The ids of the session's gets of its own queryables ([`LocalRequests`]).
    type LocalRequests;
    /// What the state keeps only to drop it after every other part: the memory the other parts lie
    /// in and the owners that give it back. The state's last part.
    type Holds;

    /// The session's tables, where `app` keeps them, to read.
    fn tables(app: &Self::App) -> &SessionTables<Self::Callbacks, Self::Storage>;

    /// [`Self::tables`], to write.
    fn tables_mut(app: &mut Self::App) -> &mut SessionTables<Self::Callbacks, Self::Storage>;
}

impl<P: SessionParts> SessionState<P> {
    /// The session's tables, to read.
    pub fn tables(&self) -> &SessionTables<P::Callbacks, P::Storage> {
        P::tables(&self.app)
    }

    /// The session's tables, to write.
    pub fn tables_mut(&mut self) -> &mut SessionTables<P::Callbacks, P::Storage> {
        P::tables_mut(&mut self.app)
    }

    /// The session's next entity id, taken: what a declaration and an Interest of the session are
    /// numbered by, from 1; `None` once every one has been handed out, which refuses the
    /// declaration rather than wrap onto a live id.
    // Out of line: every declaration that numbers an entity of its own takes the id through it.
    #[inline(never)]
    pub fn take_entity_id(&mut self) -> Option<EntityId> {
        self.tables_mut().take_entity_id()
    }

    /// The form an entity's key whose wire names the declaration `declared` (id `0` for none)
    /// takes in the session's tables, read at the row its holder names, retracted naming what
    /// `retraction` says ([`SessionTables::key_form_at`]).
    // Out of line: each declaration of an entity on a key asks it, each a copy inlined.
    #[inline(never)]
    pub fn key_form(&self, declared: KeyexprRef, retraction: Retraction) -> KeyForm {
        self.tables().key_form_at(declared, retraction)
    }
}

/// The session's part of an engine's state: the tables of what it declared and asked, over every
/// link, between what the engine keeps beside them and what is held only to be dropped after them.
/// Its fields are dropped in the order they are declared: the engine's part, the faces' table, the
/// application's half, and the held parts last. Laid out as declared (`repr(C)`), so the engine's
/// part stays at the start, where its small fields lead.
#[repr(C)]
pub struct SessionState<P: SessionParts> {
    /// What the engine keeps beside the session ([`SessionParts::Engine`]).
    pub engine: P::Engine,
    /// The session's table of its faces ([`SessionParts::Faces`]).
    pub faces: P::Faces,
    /// What the application holds: the session's tables.
    pub app: P::App,
    /// What the faces that went still owe the program ([`SessionParts::Departed`]).
    pub departed: P::Departed,
    /// Where a face coming up or going is reported.
    pub watchers: P::Watchers,
    /// The program's watches of what the peers declare.
    pub decl_watches: P::DeclWatches,
    /// Where what the dispatch of a face's records matches goes ([`SessionParts::Delivery`]):
    /// before the plane it reaches, so it goes before it.
    pub delivery: P::Delivery,
    /// How many rows each table of the session's own declarations was lent.
    pub entities: P::Entities,
    /// The store the rows of those tables keep their keys in ([`SessionParts::Keys`]).
    pub keys: P::Keys,
    /// The key ids every node of the deployment shares, which the session was opened with: each
    /// link it opens is handed them, its key expressions are declared under ids past theirs, and a
    /// key goes on the wire as the session's key-wire form says.
    pub key_ids: P::KeyIds,
    /// The ids of the session's gets of its own queryables.
    pub local_requests: P::LocalRequests,
    /// Where the matching listeners were last read.
    pub matching: MatchingRead,
    /// How a link that comes up is told the declarations the session holds: a burst at a time at
    /// this pace, or all in one turn (`None`). One for the session, which every face's replay
    /// reads, as the policies the session opened under state it or a caller set it since.
    pub replay_pacing: Option<ReplayPacing>,
    /// The plane the session's queryables answer through.
    pub plane: P::Queryables,
    /// The plane the session's gets are handed their replies through.
    pub gets: P::Gets,
    /// What is held only to be dropped after every other part ([`SessionParts::Holds`]).
    pub holds: P::Holds,
}

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl<P: SessionParts> SessionState<P>
where
    P::Watchers: FaceReports,
{
    /// Whether a face that comes up or goes is worth its rows: something watches the faces.
    /// Watchers that can never watch answer `false` as a constant, so their build reads no row.
    pub fn faces_watched(&self) -> bool {
        <P::Watchers as FaceReports>::WATCHES && self.watchers.watched()
    }

    /// Hold untold in `place`, the place of the session's faces `seat` names, that its face came,
    /// to be told to the watchers of the faces with the session's other deliveries
    /// ([`Self::faces_watched`] says whether there is anyone to tell).
    pub fn note_came<T>(&self, place: &mut Untold<T>, seat: Seat) {
        self.watchers.came(place, seat);
    }

    /// Hold untold in `place` that its face went, as `of`, as [`Self::note_came`] holds an
    /// arrival.
    pub fn note_went<T>(&self, place: &mut Untold<T>, of: T, seat: Seat) {
        self.watchers.went(place, of, seat);
    }

    /// Count a face refused for want of a place that a departure untold held
    /// ([`crate::face_plane::FacePlane::refused_for_untold`]).
    pub fn note_refused_for_untold(&self) {
        self.watchers.refused_for_untold();
    }
}

impl<P: SessionParts> SessionState<P> {
    /// At or before the earliest pending get's deadline: a query's or a liveliness snapshot's, on
    /// any face, read off the tables, whose rows the gets are, on the clock and in the unit the
    /// driver set their deadlines in. A get that ended may leave it early; the tables' walk of the
    /// expired gets settles it ([`SessionTables::time_out_gets`]).
    pub fn next_get_deadline(&self) -> Option<u64> {
        self.tables().next_get_deadline()
    }

    /// End the session's gets whose deadline passed by `now`, a reading of the clock their
    /// deadlines were set on, in their unit, each timed out where it stands, its callback owed a
    /// timeout after what it held. The tables keep a due time at or before the
    /// earliest deadline of a standing get, read with no walk, so a call no get is due at walks
    /// none; a walk runs to its end, where the tables settle the due time on the gets still
    /// standing.
    pub fn time_out_gets(&mut self, now: u64) {
        self.tables_mut().time_out_gets(now);
    }
}

/// The request ids of a session's gets of its own queryables, counted apart from the ids its links
/// hand out: from 0, wrapping, as a link's own count does.
#[derive(Debug, Default)]
pub struct LocalRequests {
    next: RequestId,
}

impl LocalRequests {
    /// The next id, taken.
    pub fn take(&mut self) -> RequestId {
        let id = self.next;
        self.next = id.wrapping_add(1);
        id
    }
}

/// The count of the faces' writes, and the count the session's matching listeners were last read
/// at: a verdict read then holds until the count moves, and a step that finds it moved reads them
/// again. The count moves each time a face's peer tables are handed out to a write that may change
/// what its peer declared, and each time a face comes or goes; a Push and the drains after a run of
/// them write no declaration and move it not, so a stream of samples owes the step no bookkeeping.
#[derive(Debug, Default)]
pub struct MatchingRead {
    written: RisingCount,
    at: Cell<u64>,
}

// SAFETY: a count of no write and a reading at zero are all zero bytes, its default, and hold
// nothing.
unsafe impl crate::bounded::ZeroEmpty for MatchingRead {}

impl MatchingRead {
    /// A face's peer tables may be written from here on, or a face came or went.
    pub fn wrote(&self) {
        self.written.wrote();
    }

    /// The count of the faces' writes: an answer read off what the peers declared holds for as
    /// long as this reads what it read when the answer was taken.
    pub fn written(&self) -> u64 {
        self.written.get()
    }

    /// Whether the faces were written since the listeners were last read, `written` being the
    /// count of their writes now.
    pub fn moved(&self, written: u64) -> bool {
        self.at.get() != written
    }

    /// The listeners were read at `written` writes of the faces.
    pub fn read_at(&self, written: u64) {
        self.at.set(written);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounded::{Arena, ARENA_ALIGN};
    use crate::built_tables::Built;
    use crate::key_arena::KeySpace;
    use crate::limits::SessionLimits;
    use crate::session_tables::Absent;
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    use core::cell::RefCell;
    use core::ptr::NonNull;

    /// The matching read an open leaves as its zeroed image holds it reads no write and has not
    /// moved since its listeners were read at none. Turned red by a read whose empty value is not
    /// all zero bytes.
    #[test]
    fn a_zeroed_matching_read_reads_no_write() {
        // SAFETY: the read is `ZeroEmpty`: all zero bytes are a valid value of it.
        let zeroed: MatchingRead = unsafe { core::mem::zeroed() };
        let made = MatchingRead::default();
        assert_eq!(zeroed.written(), made.written());
        assert_eq!(zeroed.written(), 0);
        assert!(!zeroed.moved(0));
    }

    /// Rows that hold no callback, of no optional kind.
    enum NoCallbacks {}

    impl RowCallbacks for NoCallbacks {
        type Subscriber = ();
        type Queryable = ();
        type LivelinessSubscriber = ();
        type Matching = ();
        type Reply = ();
        type Latch = crate::row_callback::NoCalls;
        type QueryablePresence = Absent;
        type LivelinessPresence = Absent;
        type FilterPresence = Absent;
        type GetPresence = Absent;
        type Told<K> = crate::session_tables::told::Untold<K>;
        type GetLegs = crate::get_legs::OwedLegs<0, 0>;
        type Published<Row> = crate::session_tables::Unpublished;
    }

    /// Rows that hold no callback, whose tables keep the session's gets.
    enum GetCallbacks {}

    impl RowCallbacks for GetCallbacks {
        type Subscriber = ();
        type Queryable = ();
        type LivelinessSubscriber = ();
        type Matching = ();
        type Reply = ();
        type Latch = crate::row_callback::NoCalls;
        type QueryablePresence = Absent;
        type LivelinessPresence = Absent;
        type FilterPresence = Absent;
        type GetPresence = crate::session_tables::Present;
        type Told<K> = crate::session_tables::told::Untold<K>;
        type GetLegs = crate::get_legs::OwedLegs<1, 2>;
        type Published<Row> = crate::session_tables::Unpublished;
    }

    /// Tables a test's state is opened with: of no rows, of the build's policy.
    trait BuiltApp {
        fn built() -> Self;
    }

    impl<F: RowCallbacks> BuiltApp for SessionTables<F, Built> {
        fn built() -> Self {
            crate::built_tables::of_build::<F>()
        }
    }

    /// The parts of an engine whose application's half is its tables alone, of rows that hold
    /// `$calls` (none where unnamed), which builds no face's set, reports its faces to `$watchers`
    /// and keeps no other part.
    macro_rules! tables_only {
        ($name:ident, $watchers:ty) => {
            tables_only!($name, $watchers, NoCallbacks);
        };
        ($name:ident, $watchers:ty, $calls:ty) => {
            enum $name {}

            impl SessionParts for $name {
                type Engine = ();
                type App = SessionTables<$calls, Built>;
                type Callbacks = $calls;
                type Storage = Built;
                type Keys = KeySpace;
                type Watchers = $watchers;
                type DeclWatches = ();
                type Departed = ();
                type Faces = ();
                type Delivery = ();
                type Entities = ();
                type Queryables = ();
                type Gets = ();
                type KeyIds = ();
                type LocalRequests = LocalRequests;
                type Holds = ();

                fn tables(app: &SessionTables<$calls, Built>) -> &SessionTables<$calls, Built> {
                    app
                }

                fn tables_mut(
                    app: &mut SessionTables<$calls, Built>,
                ) -> &mut SessionTables<$calls, Built> {
                    app
                }
            }
        };
    }

    tables_only!(Unwatched, ());
    tables_only!(WithGets, (), GetCallbacks);
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    tables_only!(Watched, WatchedPlane);

    /// A plane of the faces, made in a box of its own, as the state's field of a test.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    struct WatchedPlane(alloc::boxed::Box<crate::face_plane::FacePlane<CellLocks>>);

    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    impl Default for WatchedPlane {
        fn default() -> Self {
            // SAFETY: the box's place is valid for writes of the plane, which stays there.
            let plane = crate::plane_lock::boxed_at(|at| unsafe {
                crate::face_plane::FacePlane::init_at(
                    at,
                    &crate::limits::SessionLimits::BUILD,
                    crate::face_plane::SeatCells::none(),
                )
            });
            // The one place a test of the state holds a change of.
            assert!(plane.room_for(1), "the heap has room for a test's place");
            Self(plane)
        }
    }

    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    impl core::ops::Deref for WatchedPlane {
        type Target = crate::face_plane::FacePlane<CellLocks>;

        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }

    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    impl crate::face_plane::FaceReports for WatchedPlane {
        const WATCHES: bool = true;

        fn watched(&self) -> bool {
            self.0.watched()
        }

        fn came<T>(&self, place: &mut crate::face_plane::Untold<T>, seat: Seat) {
            self.0.came(place, seat);
        }

        fn went<T>(&self, place: &mut crate::face_plane::Untold<T>, of: T, seat: Seat) {
            self.0.went(place, of, seat);
        }

        fn room_for(&self, cells: usize) -> bool {
            self.0.room_for(cells)
        }

        fn refused_for_untold(&self) {
            self.0.refused_for_untold();
        }
    }

    /// One block of an arena's memory, aligned as an arena's spans start.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block {
        _bytes: [u8; ARENA_ALIGN],
    }

    /// A key arena of `bytes` bytes of blocks, lent from an arena over memory the test process
    /// leaks, so it outlives every key.
    fn keys(bytes: usize) -> KeySpace {
        let span = KeySpace::span_bytes(bytes).unwrap();
        let blocks = span.div_ceil(ARENA_ALIGN).max(1);
        let region: &'static mut [Block] =
            std::vec![Block { _bytes: [0; ARENA_ALIGN] }; blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds at least `span`
        // bytes, and is leaked, so nothing else uses it and it outlives every key.
        let mut arena = unsafe { Arena::over(NonNull::from(region).cast::<u8>(), span) };
        arena
            .lend_keys(bytes, SessionLimits::defaults().max_keyexpr_bytes_held())
            .unwrap()
    }

    fn new_state<P>() -> SessionState<P>
    where
        P: SessionParts<
            Engine = (),
            Departed = (),
            Faces = (),
            DeclWatches = (),
            Delivery = (),
            Entities = (),
            Queryables = (),
            Gets = (),
            KeyIds = (),
            Keys = KeySpace,
            LocalRequests = LocalRequests,
            Holds = (),
        >,
        P::App: BuiltApp,
        P::Watchers: Default,
    {
        SessionState {
            engine: (),
            app: <P::App as BuiltApp>::built(),
            departed: (),
            faces: (),
            watchers: Default::default(),
            decl_watches: (),
            delivery: (),
            entities: (),
            keys: keys(64),
            key_ids: (),
            local_requests: LocalRequests::default(),
            matching: MatchingRead::default(),
            replay_pacing: None,
            plane: (),
            gets: (),
            holds: (),
        }
    }

    /// The deadline of the gets pending is read off the tables, whose rows the gets are: a state
    /// whose tables hold no get has none, as the tables say. Turned red by a state that keeps a
    /// deadline of its own beside the tables'.
    #[test]
    fn the_deadline_of_the_gets_is_read_off_the_tables() {
        let state = new_state::<Unwatched>();
        assert_eq!(state.tables().next_get_deadline(), None, "no get stands");
        assert_eq!(
            state.next_get_deadline(),
            state.tables().next_get_deadline(),
            "read off the tables"
        );
    }

    /// The gets whose deadline passed are timed out where they stand, and only those: a get due
    /// later stands on, and the tables' due time moves past the get that timed out. A call before
    /// any deadline ends none. Turned red by a call that ends a get not yet due, or leaves a due one
    /// standing (`SessionState::time_out_gets`).
    #[test]
    fn the_gets_past_their_deadline_time_out_and_the_others_stand() {
        use crate::query_mode::ConsolidationMode;
        use crate::reply_acceptance::ReplyAcceptance;
        use crate::reply_sink::DeadlineTold;
        use crate::session_tables::{GetEnd, GetKind, PendingGetAsk, PendingGetHandle};
        let ask = |deadline| PendingGetAsk {
            kind: GetKind::Query,
            accept: ReplyAcceptance::Any,
            mode: ConsolidationMode::None,
            deadline,
            told: DeadlineTold::Reply,
        };
        let end = |state: &SessionState<WithGets>, get: PendingGetHandle| {
            state.tables().kept_pending_get(get).map(|row| row.end())
        };
        let mut state = new_state::<WithGets>();
        let early = state.tables_mut().begin_get(ask(50), ()).unwrap().handle;
        let late = state.tables_mut().begin_get(ask(100), ()).unwrap().handle;
        state.time_out_gets(40);
        assert_eq!(
            (end(&state, early), end(&state, late)),
            (Some(GetEnd::Standing), Some(GetEnd::Standing)),
            "no deadline passed"
        );
        state.time_out_gets(60);
        assert_eq!(end(&state, early), Some(GetEnd::TimedOut));
        assert_eq!(
            end(&state, late),
            Some(GetEnd::Standing),
            "a get due later stands"
        );
        assert_eq!(
            state.next_get_deadline(),
            Some(100),
            "the due time moved past the get that timed out"
        );
    }

    /// One timing out of the gets leaves the due time at the earliest deadline of a get that still
    /// stands, whatever the deadlines of the gets that ended before it or by it: an answered get
    /// due earliest, two gets due before the time and one due after it. Turned red by a walk that
    /// reads the deadline of a get no longer standing (the due stays at the answered get's or the
    /// timed out one's), or that times out a get not yet due.
    #[test]
    fn after_the_gets_time_out_the_due_time_is_the_earliest_standing_deadline() {
        use crate::query_mode::ConsolidationMode;
        use crate::reply_acceptance::ReplyAcceptance;
        use crate::reply_sink::DeadlineTold;
        use crate::session_tables::{GetEnd, GetKind, LegEnded, PendingGetAsk, PendingGetHandle};
        let ask = |deadline| PendingGetAsk {
            kind: GetKind::Query,
            accept: ReplyAcceptance::Any,
            mode: ConsolidationMode::None,
            deadline,
            told: DeadlineTold::Reply,
        };
        let end = |state: &SessionState<WithGets>, get: PendingGetHandle| {
            state.tables().kept_pending_get(get).map(|row| row.end())
        };
        let mut state = new_state::<WithGets>();
        let answered = state.tables_mut().begin_get(ask(30), ()).unwrap().handle;
        let early = state.tables_mut().begin_get(ask(50), ()).unwrap().handle;
        let late = state.tables_mut().begin_get(ask(120), ()).unwrap().handle;
        let middle = state.tables_mut().begin_get(ask(80), ()).unwrap().handle;
        assert_eq!(
            state.tables_mut().settle_get(answered),
            Some(LegEnded::Over),
            "CONTROL: a get that owes nothing ends answered"
        );
        assert_eq!(
            state.next_get_deadline(),
            Some(30),
            "CONTROL: an end leaves the due time where it was"
        );
        state.time_out_gets(90);
        assert_eq!(
            (
                end(&state, answered),
                end(&state, early),
                end(&state, middle),
                end(&state, late)
            ),
            (
                Some(GetEnd::Answered),
                Some(GetEnd::TimedOut),
                Some(GetEnd::TimedOut),
                Some(GetEnd::Standing)
            )
        );
        assert_eq!(
            state.next_get_deadline(),
            Some(120),
            "the due time is the deadline of the one get that stands"
        );
        state.time_out_gets(100);
        assert_eq!(end(&state, late), Some(GetEnd::Standing), "not due yet");
        state.time_out_gets(120);
        assert_eq!(end(&state, late), Some(GetEnd::TimedOut));
        assert_eq!(state.next_get_deadline(), None, "no get stands");
    }

    /// The state numbers the session's entities by the ids its tables hand out, each once.
    #[test]
    fn the_state_takes_each_entity_id_from_its_tables_once() {
        let mut state = new_state::<Unwatched>();
        assert_eq!(state.take_entity_id(), Some(1));
        assert_eq!(state.take_entity_id(), Some(2));
        assert_eq!(
            state.tables().next_entity_id(),
            Some(3),
            "the tables moved past the ids the state took"
        );
    }

    /// The state names an entity's key by the declaration of its tables the wire names, and by
    /// none for a wire that names none.
    #[test]
    fn the_state_names_a_key_by_the_declaration_its_tables_hold() {
        let mut state = new_state::<Unwatched>();
        let declared = state.tables_mut().declare_keyexpr("demo/").unwrap();
        assert_eq!(
            state.key_form(KeyexprRef::by_id(declared.id), Retraction::AsAnnounced),
            KeyForm {
                prefix: Some(declared.handle),
                own: None,
                retraction: Retraction::AsAnnounced
            }
        );
        assert_eq!(
            state.key_form(KeyexprRef::by_id(0), Retraction::ById),
            KeyForm::default()
        );
    }

    /// A session's own request ids count from 0 and wrap past the last.
    #[test]
    fn local_request_ids_count_from_zero_and_wrap() {
        let mut ids = LocalRequests::default();
        assert_eq!((ids.take(), ids.take()), (0, 1));
        let mut last = LocalRequests {
            next: RequestId::MAX,
        };
        assert_eq!((last.take(), last.take()), (RequestId::MAX, 0));
    }

    /// The listeners read at no write yet are current until the faces are written, and current
    /// again once read at the new count.
    #[test]
    fn the_matching_listeners_are_read_again_once_the_faces_moved() {
        let read = MatchingRead::default();
        assert!(!read.moved(0), "nothing was written since the open");
        assert!(read.moved(1));
        read.read_at(1);
        assert!(!read.moved(1));
        assert!(read.moved(2));
    }

    /// The count of the faces' writes moves once for each write and only then, and the listeners
    /// read at it are current until it moves again. Turned red by a write that moves the count by
    /// other than one, or a read that does not hold the count it was handed.
    #[test]
    fn the_faces_writes_are_counted_where_the_listeners_read_them() {
        let read = MatchingRead::default();
        assert_eq!(read.written(), 0, "CONTROL: nothing written since the open");
        read.wrote();
        read.wrote();
        assert_eq!(read.written(), 2);
        assert!(read.moved(read.written()));
        read.read_at(read.written());
        assert!(
            !read.moved(read.written()),
            "current once read at the count"
        );
        read.wrote();
        assert!(
            read.moved(read.written()),
            "and moved again by the next write"
        );
    }

    /// Locks of one thread, which is all a test needs.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    enum CellLocks {}

    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    impl crate::plane_lock::LockFamily for CellLocks {
        type Lock<T> = RefCell<T>;

        unsafe fn init_at<T>(
            place: core::ptr::NonNull<RefCell<T>>,
            make: impl FnOnce(&mut core::mem::MaybeUninit<T>) -> &mut T,
        ) {
            // SAFETY: `place` is valid for writes of the lock (the caller's contract).
            unsafe {
                place
                    .as_ptr()
                    .write(RefCell::new(crate::plane_lock::made_value(make)))
            }
        }

        fn with<T, R>(lock: &RefCell<T>, f: impl FnOnce(&mut T) -> R) -> R {
            f(&mut lock.borrow_mut())
        }
    }

    /// A state whose build watches no face is never watched, and a change held through it is
    /// held nowhere.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    #[test]
    fn a_state_that_watches_no_face_is_never_watched() {
        let state = new_state::<Unwatched>();
        assert!(!state.faces_watched(), "no row is read for nobody");
        let mut place = Untold::<u8>::new();
        state.note_came(&mut place, Seat::new(0));
        assert!(place.is_empty());
    }

    /// A state with a plane is watched only while something watches, and a change held through it
    /// is held in its place and owed by the plane. Turned red by a state that reads itself watched
    /// with no watcher, which would read every face's rows for nobody.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    #[test]
    fn a_state_holds_a_faces_change_in_its_place_while_it_is_watched() {
        let state = new_state::<Watched>();
        assert!(!state.faces_watched(), "nothing watches yet");
        let watched =
            state
                .watchers
                .watch(crate::face::FaceRowSink::of_arc(alloc::sync::Arc::new(
                    |_: crate::face::FaceEventKind, _: &crate::face::NumberedRow| {},
                )));
        assert!(watched.is_ok(), "a plane with room takes the watch");
        assert!(state.faces_watched());
        let mut place = Untold::<u8>::new();
        state.note_went(&mut place, 7, Seat::new(0));
        assert!(state.watchers.owed());
        assert_eq!(
            place.take_first(),
            Some(crate::face_plane::UntoldChange::Went(7))
        );
        assert!(place.is_empty(), "one change, held once");
    }
}

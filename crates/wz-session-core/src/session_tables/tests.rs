// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::went::Undone;
use super::*;
use crate::bounded::{BoundedVec, Static};
use crate::built_tables::{of_build, rows, Built};
use crate::key_arena::KeySpace;
use crate::limits::SessionLimits;
use crate::placed::{ValuePlace, ValueWritten};
use crate::query_mode::ConsolidationMode;
use crate::reply_acceptance::ReplyAcceptance;
use crate::row_callback::{CClosure, RowCall};
use crate::session_tables::GetsOwner;
use crate::sink::RowAccess;
use core::cell::Cell;
use core::mem::MaybeUninit;
use core::ptr::NonNull;
use std::vec::Vec;

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// [`Self::take_get`], its get moved out of the place it was written at: for a test that keeps it.
    fn taken_get(
        &mut self,
        picked: GetsPicked,
        cursor: &mut usize,
        ender: &mut impl EndsGets<F>,
    ) -> Option<TakenGet<F, P>> {
        let mut place = MaybeUninit::uninit();
        self.take_get(picked, cursor, ender, ValuePlace::new(&mut place))
            .map(ValueWritten::into_value)
    }

    /// The next write filter at or after `cursor` whose status moved for its listeners, with the
    /// status it moved to: the filters asked one after another, as a hold that judges them does.
    fn next_matching_change(
        &self,
        cursor: &mut usize,
        peers: &impl PeerDeclarations,
    ) -> Option<(WriteFilterHandle, bool)> {
        while let Some((handle, row)) = self.next_kept_write_filter(cursor) {
            if self.matching_moved(row, peers) {
                return Some((handle, row.matching()));
            }
        }
        None
    }
}

/// A test's callback the tables call only while they are held.
macro_rules! called_while_held {
    ($($ty:ty),*) => {$(
        impl RowCallback for $ty {
            const CALLED: bool = false;
        }
    )*};
}

called_while_held!(u32);
#[cfg(feature = "alloc")]
called_while_held!(FrameEnds);

/// A walk's ender of a test: it notes how each get it marks stood.
#[derive(Default)]
pub(super) struct Ender {
    marks: Vec<GetFate>,
    /// What the answer of each was short of, in the order of the marks.
    short: Vec<ShortOf>,
    /// Whether it tells no get that it was cut short (`get-tells-cut-short` off).
    silent: bool,
}

impl EndsGets<Calls> for Ender {
    fn mark(&mut self, _: &ReplyCallback<Calls>, end: GetFate, short: ShortOf) {
        self.marks.push(end);
        self.short.push(short);
    }

    fn tells_cut(&self) -> bool {
        !self.silent
    }
}

impl EndsGets<Latched> for Ender {
    fn mark(&mut self, _: &ReplyCallback<Latched>, end: GetFate, short: ShortOf) {
        self.marks.push(end);
        self.short.push(short);
    }

    fn tells_cut(&self) -> bool {
        !self.silent
    }
}

/// The gets of the owner `owner` names a walk finds, each with how it stands.
fn gets_of(tables: &Tables, owner: u32) -> Vec<(PendingGetHandle, GetFate)> {
    let picked = GetsPicked::Owner(GetsOwner::of_filter(owner));
    let mut cursor = 0;
    core::iter::from_fn(|| tables.next_to_end(picked, &mut cursor)).collect()
}

/// A standing query asked for the owner `owner` names, its row filled as an engine fills one
/// (`GetSlot::fill`), its callback `owner` too.
pub(super) fn begin_owned(tables: &mut Tables, owner: u32) -> PendingGetHandle {
    tables
        .reserve_get(&PendingGetAsk {
            kind: GetKind::Query,
            accept: ReplyAcceptance::Any,
            mode: ConsolidationMode::None,
            deadline: u64::MAX,
        })
        .unwrap()
        .fill(
            owner,
            false,
            Some(GetsOwner::of_filter(owner)),
            &[],
            GetArrival::default(),
        )
        .0
        .handle
}

/// An owner's standing gets are counted apart from every other owner's, and one that ended is not
/// counted while its row waits for its callback to be told. Turned red by a count of the rows, or
/// by one that asks no row its owner (`SessionTables::standing_gets_of`).
#[test]
fn an_owners_standing_gets_are_counted_apart_from_its_ended_ones() {
    let mut tables = of_build::<Calls>();
    let mut begin = |owner| begin_owned(&mut tables, owner);
    let _ = (begin(7), begin(8));
    let last = begin(7);
    let count = |tables: &Tables, owner| tables.standing_gets_of(GetsOwner::of_filter(owner));
    assert_eq!(
        [count(&tables, 7), count(&tables, 8), count(&tables, 9)],
        [2, 1, 0]
    );
    assert_eq!(
        tables.settle_get_issue(last, &[], None),
        Some(LegEnded::Over)
    );
    assert_eq!(gets_of(&tables, 7).len(), 2, "CONTROL: its row stays");
    assert_eq!([count(&tables, 7), count(&tables, 8)], [1, 1]);
}

/// How many replies the tables hold, of every get, read through what their set lends the hold.
#[cfg(feature = "storage-profile")]
fn rows_held<P: Storage>(tables: &mut SessionTables<Calls, P>) -> usize {
    let lend = tables.held_lend();
    tables.held.lend(lend, &tables.keys).len()
}

/// The keys and payloads the standing get `get` holds back, in order, read where they lie.
#[cfg(feature = "storage-profile")]
fn held_by<F: RowCallbacks, P: crate::bounded::Storage>(
    tables: &mut SessionTables<F, P>,
    get: PendingGetHandle,
) -> Vec<(std::string::String, Vec<u8>)> {
    let Some(chain) = tables.kept_pending_get(get).map(|row| row.held.get()) else {
        return Vec::new();
    };
    let lend = tables.held_lend();
    let mut held = Vec::new();
    tables.held.lend(lend, &tables.keys).each_of(&chain, |row| {
        let reply = row.record(super::request_of(get));
        let mut payload = Vec::new();
        reply
            .payload
            .each(crate::thin_call::OnBytes::new(&mut |slice| {
                payload.extend_from_slice(slice)
            }));
        held.push((reply.keyexpr.into(), payload));
    });
    held
}

/// The keys of the whole replies `lent` lends, in the order they were held, read where they lie.
#[cfg(feature = "storage-profile")]
fn lent_keys<P: crate::bounded::Storage>(
    lent: &crate::reply_hold::HeldLentChain<P>,
) -> Vec<std::string::String> {
    let mut keys = Vec::new();
    // SAFETY: the tables these tests lend rows of stand and are not moved while they are read.
    unsafe { lent.each(|row| keys.push(row.record(0).keyexpr.into())) };
    keys
}

/// A C closure whose call is the number `n`, with no context and no drop.
fn latched(n: u32) -> CClosure<u32> {
    // SAFETY: neither the call, a number, nor the absent drop reads the context.
    unsafe { CClosure::new(n, core::ptr::null_mut(), None) }
}

/// Callbacks a call of runs after the tables are let go: a C closure each.
enum Latched {}

impl RowCallbacks for Latched {
    type Subscriber = CClosure<u32>;
    type Queryable = CClosure<u32>;
    type LivelinessSubscriber = CClosure<u32>;
    type Matching = CClosure<u32>;
    type Reply = CClosure<u32>;
    type Latch = crate::row_callback::CallLatch;
    type QueryablePresence = Present;
    type LivelinessPresence = Present;
    type FilterPresence = Present;
    type GetPresence = Present;
    type Told = crate::session_tables::told::Untold;
    type GetLegs = crate::get_legs::OwedLegs<1, 4>;
    type Published<Row> = Told<Row>;
}

/// The callbacks of [`Latched`], of tables that keep what each face was told.
#[cfg(feature = "told-rows")]
enum LatchedTold {}

#[cfg(feature = "told-rows")]
impl RowCallbacks for LatchedTold {
    type Subscriber = CClosure<u32>;
    type Queryable = CClosure<u32>;
    type LivelinessSubscriber = CClosure<u32>;
    type Matching = CClosure<u32>;
    type Reply = CClosure<u32>;
    type Latch = crate::row_callback::CallLatch;
    type QueryablePresence = Present;
    type LivelinessPresence = Present;
    type FilterPresence = Present;
    type GetPresence = Present;
    type Told = crate::session_tables::told::ToldRows<1>;
    type GetLegs = crate::get_legs::OwedLegs<1, 2>;
    type Published<Row> = Unpublished;
}

/// Tables of [`LatchedTold`] and, for each number of `calls`, a queryable of it told to the face at
/// place 0.
#[cfg(feature = "told-rows")]
fn told_queryables<const ROWS: usize>(
    calls: [u32; ROWS],
) -> (SessionTables<LatchedTold, Region>, [DeclaredRow; ROWS]) {
    let mut tables = placed::<LatchedTold>(&rows(), PLACED_KEY_BYTES).0;
    let rows = calls.map(|call| {
        let row = DeclaredRow::of(
            tables
                .declare_queryable(
                    &std::format!("told/{call}"),
                    Locality::Any,
                    false,
                    KeyForm::default(),
                    latched(call),
                )
                .expect("under the queryables' bound")
                .handle,
        );
        tables.settle_owed(0, told::Owed::Declared(row));
        row
    });
    (tables, rows)
}

/// Where latched tables publish their subscribers' rows in these tests: nowhere until a test names
/// a [`Board`], which then keeps each row told and not withdrawn.
struct Told<Row>(Option<NonNull<core::cell::RefCell<Board<Row>>>>);

impl<Row> Default for Told<Row> {
    fn default() -> Self {
        Self(None)
    }
}

/// The rows told to a [`Told`] and not withdrawn, in the order of their places, the places
/// withdrawn, and the key gate last told.
struct Board<Row> {
    rows: Vec<(usize, NonNull<Row>)>,
    withdrawn: Vec<usize>,
    open: Option<bool>,
}

impl<Row> Board<Row> {
    fn new() -> core::cell::RefCell<Self> {
        core::cell::RefCell::new(Self {
            rows: Vec::new(),
            withdrawn: Vec::new(),
            open: None,
        })
    }

    /// The handle that tells this board, which outlives the tables told.
    fn told(board: &core::cell::RefCell<Self>) -> Told<Row> {
        Told(Some(NonNull::from(board)))
    }

    /// The places of the rows told and not withdrawn.
    #[cfg(all(
        feature = "keyexpr-wildcard-single",
        feature = "keyexpr-wildcard-double"
    ))]
    fn places(&self) -> Vec<usize> {
        self.rows.iter().map(|(place, _)| *place).collect()
    }
}

// SAFETY: all zero bytes and `Default` are `None`, which tells no one.
unsafe impl<Row> RowsPublished<Row> for Told<Row> {
    const TOLD: bool = true;

    fn written(&mut self, place: usize, row: NonNull<Row>) {
        let Some(board) = self.0 else { return };
        // SAFETY: the board outlives the tables that tell it, and no test holds it borrowed while
        // the tables are changed.
        let mut board = unsafe { board.as_ref() }.borrow_mut();
        let at = board.rows.partition_point(|(told, _)| *told < place);
        assert!(
            board.rows.get(at).is_none_or(|(told, _)| *told != place),
            "a place told twice"
        );
        board.rows.insert(at, (place, row));
    }

    fn withdrawn(&mut self, place: usize) {
        let Some(board) = self.0 else { return };
        // SAFETY: as for `written`.
        let mut board = unsafe { board.as_ref() }.borrow_mut();
        let at = board.rows.iter().position(|(told, _)| *told == place);
        board.rows.remove(at.expect("a place withdrawn was told"));
        board.withdrawn.push(place);
    }

    fn gated(&mut self, open: bool) {
        let Some(board) = self.0 else { return };
        // SAFETY: as for `written`.
        unsafe { board.as_ref() }.borrow_mut().open = Some(open);
    }
}

/// A row of latched tables, as their board keeps it.
type LatchedRow = Subscriber<Latched, Region>;

/// The tables of the region policy, whose rows lie beside them in the region, with latched
/// callbacks.
type LatchedTables = SessionTables<Latched, Region>;

/// The rows of a group's members a get of [`Latched`] tells apart, by the tags from 1 on, where it is
/// asked of one group: 32 in each word its column has past the group's debt. Of two groups it tells 32
/// each.
#[cfg(all(feature = "session-multicast", feature = "storage-profile"))]
const ROWS_TOLD: u64 = 96;
#[cfg(all(feature = "session-multicast", feature = "storage-profile"))]
const ROWS_TOLD_OF_TWO: u64 = 32;

/// Latched tables placed every table at the build's bound.
fn latched_tables() -> LatchedTables {
    placed(&rows(), PLACED_KEY_BYTES).0
}

/// End `call`, begun on a row that has not moved since.
fn ended<Row: crate::row_callback::LatchedRow>(call: RowCall<Row>) -> bool {
    // SAFETY: the tables these tests begin calls on are not moved while a call runs.
    unsafe { call.end() }
}

/// A call one pin of the latched tables begins, of any kind.
type PinnedCall = RowCall<SubscriberCallback<Latched>>;

/// The number of the C closure a call of latched tables was begun on, read where its row lies.
trait CallNumber {
    fn call(&self) -> u32;
}

impl CallNumber for PinnedCall {
    fn call(&self) -> u32 {
        // SAFETY: the tables these tests begin calls on are not moved while a call runs.
        match unsafe { self.row() }.callback() {
            Listener::Samples(closure) | Listener::Tokens(closure) | Listener::Queries(closure) => {
                closure.call()
            }
            Listener::Matching(row) => row.callback().call(),
            _ => panic!("a row that calls nothing begins no call"),
        }
    }
}

impl CallNumber for RowCall<PendingGet<Latched, Region>> {
    fn call(&self) -> u32 {
        // SAFETY: as above.
        unsafe { self.row() }.callback().callback().call()
    }
}

/// The kind of the row a call of latched tables was begun on.
fn kind_of(call: &PinnedCall) -> ListenerKind {
    // SAFETY: the tables these tests begin calls on are not moved while a call runs.
    unsafe { call.row() }.kind()
}

/// A call begun on the row of latched tables a delivery handed in place, as a delivery that
/// makes its call after the tables are let go begins it.
fn begun_in_place(row: &RowAccess<'_, CClosure<u32>>) -> Option<PinnedCall> {
    // SAFETY: latched tables hand the place of a row of their one table of entities.
    unsafe { row.place()?.row::<SubscriberCallback<Latched>>() }.begin()
}

/// The call the one begin of every kind ([`SessionTables::begin_entity`]) begins on the entity
/// `handle` names, of latched tables.
fn begun<K: DeclaredKind, P: Storage>(
    tables: &SessionTables<Latched, P>,
    handle: Handle<K>,
) -> Option<PinnedCall> {
    tables.begin_entity(DeclaredRow::of(handle))
}

/// Let go of the entity `handle` names, retired while a call of it ran, once that call ended
/// last ([`SessionTables::release_entity`]): whether a row was let go of.
fn released<F: RowCallbacks, P: Storage, K: DeclaredKind>(
    tables: &mut SessionTables<F, P>,
    handle: Handle<K>,
) -> bool {
    tables.release_entity(DeclaredRow::of(handle)).is_some()
}

/// Callbacks the tests can tell apart: a number each.
pub(crate) enum Calls {}

impl RowCallbacks for Calls {
    type Subscriber = u32;
    type Queryable = u32;
    type LivelinessSubscriber = u32;
    type Matching = u32;
    type Reply = u32;
    type Latch = crate::row_callback::NoCalls;
    type QueryablePresence = Present;
    type LivelinessPresence = Present;
    type FilterPresence = Present;
    type GetPresence = Present;
    type Told = crate::session_tables::told::Untold;
    type GetLegs = crate::get_legs::OwedLegs<1, 2>;
    type Published<Row> = Unpublished;
    const PATIENCE_TICKS: u64 = 10;
}

type Tables = std::boxed::Box<SessionTables<Calls, Built>>;

/// What the tests read the tables by apart from what the session asks of them.
impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Give back a chain a taken get lent, through the hold: what a test that reached the tables
    /// since the take does (`HeldLentChain::give_back` reaches the rows with no hold).
    #[cfg(feature = "storage-profile")]
    fn give_held_back(&mut self, lent: crate::reply_hold::HeldLentChain<P>) {
        let held = self.held_lend();
        self.held.lend(held, &self.keys).give_chain_back(lent);
    }

    /// The one exit of a hold taken with its row whatever the session rules
    /// ([`KeyGoes::WithRow`]), as the tests read it: the id to retract when that was the last
    /// hold of a told declaration.
    pub(super) fn undeclare_keyexpr(&mut self, handle: KeyexprHandle) -> Option<ExprId> {
        self.let_go_of_keyexpr(handle, KeyGoes::WithRow)
            .filter(|gone| gone.told)
            .map(|gone| gone.id)
    }

    /// A matching listener declared on the write filter `filter` ([`Self::declare_matching`]),
    /// what it left handed back with the refusal.
    pub(super) fn declare_matching_listener(
        &mut self,
        filter: WriteFilterHandle,
        callback: F::Matching,
    ) -> Result<MatchingListenerHandle, Refused<TakenRow<F>>> {
        let mut left = None;
        self.declare_matching(MatchingOn::Filter(filter), callback, &mut left)
            .map(|watching| watching.handle)
            .map_err(|why| Refused::new(why, left.expect("the callback left")))
    }

    /// The key expressions the session declared, as the id space a peer's key is resolved in.
    #[cfg(all(feature = "alloc", feature = "storage-profile"))]
    fn declared_space(&self) -> crate::wireexpr_resolve::OwnSpace<'_, P> {
        crate::pubsub::LocalSubscribers::own_space(self).expect("the tables are a space")
    }

    /// The liveliness subscribers lent to be told, apart from any key space.
    fn liveliness_lent(&mut self) -> LivelinessSubscribersMut<'_, F, P> {
        LivelinessSubscribersMut(self.subscribers_mut())
    }

    /// The queryables lent to be asked, apart from any key space.
    fn queryables_lent(&mut self) -> OwnQueriesMut<'_, F, P> {
        OwnQueriesMut(self.subscribers_mut())
    }
}

/// How many write filters of `tables` hold an Interest open.
fn held_interests<F: RowCallbacks, P: Storage>(tables: &SessionTables<F, P>) -> usize {
    tables.kept_write_filters().map_or(0, |filters| {
        filters.iter().filter(|(_, row)| row.asks_peers()).count()
    })
}

/// The id of the Interest the write filter `filter` holds open, read off its row.
fn asked_id<F: RowCallbacks<FilterPresence = Present>, P: Storage>(
    tables: &SessionTables<F, P>,
    filter: WriteFilterHandle,
) -> EntityId {
    tables
        .write_filter(filter)
        .and_then(|row| tables.filter_interest(row))
        .expect("the filter holds an Interest")
        .id
}

fn subscribe(
    tables: &mut Tables,
    key: &str,
    origin: Locality,
    callback: u32,
) -> Declared<kind::Subscriber> {
    tables
        .declare_subscriber(key, origin, KeyForm::default(), callback)
        .unwrap()
}

/// The callbacks of the subscribers a sample on `key` reaches.
fn reached(tables: &Tables, key: &str, local: bool) -> Vec<u32> {
    tables
        .subscribers_for(key, local)
        .map(|(_, row)| *row.callback().samples().unwrap())
        .collect()
}

/// Peers whose answer the test sets, counting how often they are asked.
#[derive(Default)]
struct Peers {
    declares: Cell<bool>,
    /// The one node whose face declared, by the one byte of its identity: what an ask of one
    /// node's face answers by; `None` for no node's.
    declared_by: Cell<Option<u8>>,
    /// What a listener on a key is answered where that is not what a write filter is: `None`
    /// answers both alike.
    on_key: Cell<Option<bool>>,
    /// What a write filter that asked for an aggregated answer is answered where that is not what
    /// another filter is: `None` answers both alike.
    aggregated: Cell<Option<bool>>,
    /// Whether one of them is still to say it told all it holds.
    untold: Cell<bool>,
    /// Whether one of them is on a link that states no write is held back from it.
    #[cfg(feature = "link-write-filter")]
    unfiltered: Cell<bool>,
    written: Cell<u64>,
    asked: Cell<u32>,
}

impl PeerDeclarations for Peers {
    fn untold(&self, _told_all: ToldAll, _links: RowLinks, _node: Option<&[u8]>) -> bool {
        self.untold.get()
    }

    #[cfg(feature = "link-write-filter")]
    fn unfiltered(&self, _links: RowLinks, _node: Option<&[u8]>) -> bool {
        self.unfiltered.get()
    }

    fn declares(&self, _plane: Plane, _key: &str) -> bool {
        self.asked.set(self.asked.get() + 1);
        self.declares.get()
    }

    fn matching_declares(&self, plane: Plane, key: &str) -> bool {
        match self.on_key.get() {
            Some(answer) => {
                self.asked.set(self.asked.get() + 1);
                answer
            }
            None => self.declares(plane, key),
        }
    }

    fn declares_asked(&self, plane: Plane, key: &str, aggregated: Option<FaceMarks>) -> bool {
        match (aggregated, self.aggregated.get()) {
            (Some(_), Some(answer)) => {
                self.asked.set(self.asked.get() + 1);
                answer
            }
            _ => self.declares(plane, key),
        }
    }

    fn declares_at(&self, _plane: Plane, _key: &str, node: &[u8]) -> bool {
        self.asked.set(self.asked.get() + 1);
        self.declared_by
            .get()
            .is_some_and(|by| crate::peer_target::names_node(node, &[by]))
    }

    fn written(&self) -> u64 {
        self.written.get()
    }
}

/// Every kind of entity is admitted by the one body (`admit_key`) and holds the declaration
/// its key is named under as every other kind does: once while it stands, and not after it goes.
///
/// # Control
///
/// A kind whose declaration skips the hold of its prefix, or whose undeclaration keeps
/// the hold, reds that kind's line.
#[test]
fn every_kind_of_entity_holds_its_prefix_declaration_alike() {
    let mut tables = of_build::<Calls>();
    let prefix = tables.declare_keyexpr("demo").unwrap();
    let holds = |tables: &Tables| tables.keyexprs().declared(prefix.handle).unwrap().holds();
    let alone = holds(&tables);
    let form = KeyForm {
        prefix: Some(prefix.handle),
        own: None,
        retraction: Retraction::ById,
    };
    let sub = tables
        .declare_subscriber("demo/s", Locality::Any, form, 1)
        .unwrap();
    assert_eq!(holds(&tables), alone + 1, "a subscriber holds its prefix");
    let qbl = tables
        .declare_queryable("demo/q", Locality::Any, true, form, 2)
        .unwrap();
    assert_eq!(holds(&tables), alone + 2, "a queryable holds its prefix");
    let token = tables.declare_token("demo/t", form).unwrap();
    assert_eq!(holds(&tables), alone + 3, "a token holds its prefix");
    let live = tables
        .declare_liveliness_subscriber("demo/l", true, form, 3)
        .unwrap();
    assert_eq!(
        holds(&tables),
        alone + 4,
        "a liveliness subscriber holds its prefix"
    );
    assert_eq!([sub.id, qbl.id, token.id, live.id], [1, 2, 3, 4]);
    assert!(tables.undeclare_subscriber(sub.handle).is_some());
    assert!(tables.undeclare_queryable(qbl.handle).is_some());
    assert!(tables.undeclare_token(token.handle).is_some());
    assert!(tables
        .undeclare_liveliness_subscriber(live.handle)
        .is_some());
    assert_eq!(holds(&tables), alone, "each kind let its hold go");
}

/// The declaration the loan at `loan` lends its key with, read off the loan's own words.
fn lent_with(loan: NonNull<[usize; KEY_LOAN_WORDS]>) -> Option<KeyexprHandle> {
    // SAFETY: the words are a standing row's loan, written as a `LentKey` when the row was put.
    unsafe { (*loan.cast::<LentKey>().as_ptr()).held }
}

/// Each kind's declaration answers its key as the row it was put in keeps it: the row's own text,
/// at the row's address, lent with the declaration of the entity's own key where the form states
/// one, else with the one the key is named by.
///
/// # Control
///
/// A key named by no declaration is lent with none; a declaration that read its key off anything
/// but the row it was put in reds the address line.
#[test]
fn every_kind_of_entity_answers_its_key_as_its_row_keeps_it() {
    let mut tables = of_build::<Calls>();
    let prefix = tables.declare_keyexpr("demo").unwrap();
    let own = tables.declare_keyexpr("demo/s").unwrap();
    let form = KeyForm {
        prefix: Some(prefix.handle),
        own: None,
        retraction: Retraction::ById,
    };
    let sub = tables
        .declare_subscriber(
            "demo/s",
            Locality::Any,
            form.owning(Some(OwnDeclaration::held(own.handle))),
            1,
        )
        .unwrap();
    let row = tables.subscribers().get(sub.handle).unwrap().key().as_str();
    // SAFETY: the subscriber's row stands.
    let text = unsafe { KeyLoan::lent_text(sub.loan) };
    assert_eq!(
        (text, text.as_ptr()),
        (row, row.as_ptr()),
        "the row's own text, where the row keeps it"
    );
    assert_eq!(
        lent_with(sub.loan),
        Some(own.handle),
        "lent with the entity's own key's declaration"
    );
    let qbl = tables
        .declare_queryable("demo/q", Locality::Any, true, form, 2)
        .unwrap();
    assert_eq!(
        lent_with(qbl.loan),
        Some(prefix.handle),
        "lent with the declaration the key is named by"
    );
    let token = tables.declare_token("demo/t", form).unwrap();
    assert_eq!(lent_with(token.loan), Some(prefix.handle));
    let live = tables
        .declare_liveliness_subscriber("demo/l", true, form, 3)
        .unwrap();
    // SAFETY: the liveliness subscriber's row stands.
    assert_eq!(unsafe { KeyLoan::lent_text(live.loan) }, "demo/l");
    let bare = tables
        .declare_subscriber("other", Locality::Any, KeyForm::default(), 4)
        .unwrap();
    assert_eq!(
        lent_with(bare.loan),
        None,
        "CONTROL: a key named by no declaration is lent with none"
    );
}

#[test]
fn every_kind_of_entity_takes_its_id_from_one_space() {
    let mut tables = of_build::<Calls>();
    let sub = subscribe(&mut tables, "a", Locality::Any, 1);
    let qbl = tables
        .declare_queryable("b", Locality::Any, true, KeyForm::default(), 2)
        .unwrap();
    let token = tables.declare_token("c", KeyForm::default()).unwrap();
    let live = tables
        .declare_liveliness_subscriber("d", true, KeyForm::default(), 3)
        .unwrap();
    assert_eq!([sub.id, qbl.id, token.id, live.id], [1, 2, 3, 4]);
    assert_eq!(
        tables
            .subscribers()
            .get(sub.handle)
            .unwrap()
            .callback()
            .samples(),
        Some(&1)
    );
    assert_eq!(
        tables.subscribers().get(sub.handle).unwrap().key().as_str(),
        "a"
    );
    assert!(tables.queryables().get(qbl.handle).unwrap().complete());
    assert_eq!(tables.tokens().get(token.handle).unwrap().id(), 3);
    assert!(tables
        .liveliness_subscribers()
        .get(live.handle)
        .unwrap()
        .history());
}

#[test]
fn a_full_table_refuses_before_an_id_is_spent_and_hands_the_callback_back() {
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        subscribers: 1,
        ..rows()
    });
    subscribe(&mut tables, "a", Locality::Any, 1);
    let refused = tables
        .declare_subscriber("b", Locality::Any, KeyForm::default(), 2)
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    assert_eq!(handed(refused.callback), 2);
    // The refusal spent no id: the next entity takes the one after the first.
    let token = tables.declare_token("c", KeyForm::default()).unwrap();
    assert_eq!(token.id, 2);
}

/// A row's callback is made once, of what its ask held, its facts as the door made them; a full
/// table takes the ask all the same and leaves the callback made of it in the caller's place, for
/// the caller to let go of, and spends no id; an empty place declares nothing. Turned red by a
/// maker called more than once, a row that loses its ask's facts, or a refusal that keeps the
/// callback or an id (`SessionTables::declare`, `SessionTables::write_row`).
#[test]
fn a_rows_callback_is_made_once_and_a_refusal_leaves_it_in_the_callers_place() {
    use crate::declare_refusal::{DeclareRefusal, Refusal};
    use crate::session_tables::own_key::RowAsk;
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        subscribers: 1,
        ..rows()
    });
    let made = Cell::new(0);
    let declare = |tables: &mut Tables, key: &str, ask: &mut Option<ListenerAsk<_>>| {
        let mut left = None;
        let declared = tables.declare(
            key,
            &given_stated(KeyexprRef::default()),
            None,
            crate::limit_binding::Quota::UNBOUNDED,
            &mut RowAsk::Listener(ask),
            |parts: EntityCallback<u16, u16, (), u16>| -> ListenerCallback<Calls> {
                made.set(made.get() + 1);
                match parts {
                    EntityCallback::Samples(part) => Listener::Samples(u32::from(part) * 10),
                    _ => unreachable!("only a subscriber is asked"),
                }
            },
            &mut || false,
            &mut None,
            &mut left,
            None,
        );
        (declared.map(|made| made.entity.id), left)
    };
    let mut ask = Some(ListenerAsk::subscriber(Locality::SessionLocal, 7));
    let (declared, left) = declare(&mut tables, "a", &mut ask);
    assert_eq!(declared, Ok(1));
    assert!(ask.is_none() && left.is_none(), "taken into the row");
    assert_eq!(made.get(), 1, "made once");
    assert_eq!(reached(&tables, "a", true), std::vec![70]);
    assert!(
        reached(&tables, "a", false).is_empty(),
        "the origin as the door made it: the session's own samples alone"
    );
    let mut ask = Some(ListenerAsk::subscriber(Locality::Any, 8));
    let (refused, left) = declare(&mut tables, "b", &mut ask);
    assert_eq!(refused, Err(DeclareRefusal::Entity(Refusal::TableFull)));
    assert!(matches!(left, Some(TakenRow::Subscriber(80))), "left whole");
    let (refused, left) = declare(&mut tables, "b", &mut None);
    assert_eq!(refused, Err(DeclareRefusal::Entity(Refusal::NotBuilt)));
    assert!(left.is_none(), "an empty place makes nothing");
    let token = tables.declare_token("c", KeyForm::default()).unwrap();
    assert_eq!(token.id, 2, "the refusals spent no id");
}

#[test]
fn spent_entity_ids_refuse_a_declaration_rather_than_wrap() {
    let mut tables = of_build::<Calls>();
    tables.entity_ids_from(Some(u32::MAX));
    assert_eq!(subscribe(&mut tables, "a", Locality::Any, 1).id, u32::MAX);
    let refused = tables
        .declare_subscriber("b", Locality::Any, KeyForm::default(), 2)
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::IdsExhausted);
    assert_eq!(handed(refused.callback), 2);
    assert_eq!(tables.subscribers().len(), 1);
}

#[test]
fn a_key_longer_than_a_fixed_row_holds_is_refused_before_an_id_is_spent() {
    let mut tables = fixed_tables();
    let long = "k".repeat(caps::MAX_KEYEXPR_BYTES + 1);
    let refused = tables
        .declare_subscriber(&long, Locality::Any, KeyForm::default(), 5)
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::KeyexprTooLong);
    assert_eq!(handed(refused.callback), 5);
    assert_eq!(
        tables
            .declare_subscriber("k", Locality::Any, KeyForm::default(), 6)
            .unwrap()
            .id,
        1
    );
}

#[test]
fn an_undeclared_entity_hands_its_callback_back_and_its_handle_goes_stale() {
    let mut tables = of_build::<Calls>();
    let sub = subscribe(&mut tables, "a", Locality::Any, 7);
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert_eq!(undeclared.id, sub.id);
    assert_eq!(undeclared.taken.unwrap(), 7);
    assert_eq!(undeclared.key, None);
    assert!(tables.undeclare_subscriber(sub.handle).is_none());
    assert!(reached(&tables, "a", false).is_empty());
}

#[test]
fn a_subscriber_undeclared_while_its_callback_runs_is_let_go_by_the_last_call() {
    let mut tables = latched_tables();
    let sub = tables
        .declare_subscriber("a", Locality::Any, KeyForm::default(), latched(7))
        .unwrap();
    let call = begun(&tables, sub.handle).unwrap();
    assert_eq!(call.call(), 7);
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert_eq!(undeclared.id, sub.id);
    assert!(undeclared.taken.is_none(), "a call of it runs");
    // No later sample reaches it and no call of it begins, while the running call still holds it.
    assert!(tables.subscribers_for("a", false).next().is_none());
    assert!(begun(&tables, sub.handle).is_none());
    assert!(tables.subscribers().holds_slot(sub.handle));
    assert!(ended(call), "the last call lets it go");
    assert!(released(&mut tables, sub.handle));
    assert!(!tables.subscribers().holds_slot(sub.handle));
    assert!(tables.subscribers().is_empty());
}

#[test]
fn a_row_no_call_of_which_runs_is_let_go_when_it_is_undeclared() {
    let mut tables = latched_tables();
    let sub = tables
        .declare_subscriber("a", Locality::Any, KeyForm::default(), latched(7))
        .unwrap();
    let call = begun(&tables, sub.handle).unwrap();
    assert!(!ended(call), "a live row is let go of by no call");
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert!(
        undeclared.taken.is_some(),
        "no call runs: the undeclarer lets it go"
    );
    assert!(!released(&mut tables, sub.handle));
}

/// The one begin of every kind begins a call on the row a word names only when the word's table
/// names the row's kind: a word over the same handle's bits naming another kind's table begins
/// none, nor does one naming a table that holds no entity. The CONTROL is each row's own word,
/// which begins its call. Turned red by a begin that reads the row by its handle's bits alone.
#[test]
fn a_word_of_one_kind_begins_no_call_of_another_kinds_row() {
    let mut tables = latched_tables();
    let sub = tables
        .declare_subscriber("s", Locality::Any, KeyForm::default(), latched(1))
        .unwrap();
    let qbl = tables
        .declare_queryable("q", Locality::Any, false, KeyForm::default(), latched(2))
        .unwrap();
    let live = tables
        .declare_liveliness_subscriber("l", false, KeyForm::default(), latched(3))
        .unwrap();
    let words = [
        (DeclaredRow::of(sub.handle), 1),
        (DeclaredRow::of(qbl.handle), 2),
        (DeclaredRow::of(live.handle), 3),
    ];
    for (word, n) in words {
        let call = tables
            .begin_entity(word)
            .expect("CONTROL: its own word begins its call");
        assert_eq!(call.call(), n);
        assert!(!ended(call), "a live row's call marks nothing");
        for table in [
            DeclaredTable::Keyexprs,
            DeclaredTable::Subscribers,
            DeclaredTable::Interests,
            DeclaredTable::Queryables,
            DeclaredTable::Tokens,
            DeclaredTable::LivelinessSubscribers,
        ] {
            if table == word.table {
                continue;
            }
            let other = DeclaredRow {
                table,
                row: word.row,
            };
            assert!(
                tables.begin_entity(other).is_none(),
                "{table:?} over the bits of a row of {:?}",
                word.table
            );
        }
    }
}

/// A walk of the one table of entities by its first standing row, as the session's close walks
/// it, names each row by its own kind's table, so the lookups that read the row's kind (the join
/// of its calls among them) find it: a subscriber's, a queryable's and a liveliness subscriber's,
/// in their slots' order. A row retired while a call of it runs stands no more, so the walk moves
/// past it and ends; that call lets it go. CONTROL: the rows no call of which runs are handed back
/// as they are undeclared. Turned red by `first_entity` naming every row by the subscribers'
/// table, whose lookup of the queryable's row finds none, or by one that names a retired row.
#[test]
fn the_first_entity_names_each_row_by_its_own_kinds_table() {
    let mut tables = latched_tables();
    let sub = tables
        .declare_subscriber("s", Locality::Any, KeyForm::default(), latched(1))
        .unwrap();
    let qbl = tables
        .declare_queryable("q", Locality::Any, false, KeyForm::default(), latched(2))
        .unwrap();
    let live = tables
        .declare_liveliness_subscriber("l", false, KeyForm::default(), latched(3))
        .unwrap();
    let call = begun(&tables, qbl.handle).expect("the queryable's call begins");
    let mut walked = Vec::new();
    while let Some(row) = tables.first_entity() {
        assert!(
            tables.entity_of(row).is_some(),
            "{:?}'s row is found by the name the walk gives it",
            row.table
        );
        let undeclared = tables
            .undeclare_entity(row)
            .expect("each row is undeclared");
        walked.push((row, undeclared.taken.is_some()));
    }
    assert_eq!(
        walked,
        [
            (DeclaredRow::of(sub.handle), true),
            (DeclaredRow::of(qbl.handle), false),
            (DeclaredRow::of(live.handle), true),
        ],
        "CONTROL: the rows no call of which runs are handed back"
    );
    assert!(ended(call), "the last call lets it go");
    assert!(released(&mut tables, qbl.handle));
    assert!(tables.subscribers().is_empty());
}

#[test]
fn every_kind_with_a_callback_is_let_go_by_its_last_call() {
    let mut tables = latched_tables();
    let qbl = tables
        .declare_queryable("q", Locality::Any, false, KeyForm::default(), latched(1))
        .unwrap();
    let live = tables
        .declare_liveliness_subscriber("l", false, KeyForm::default(), latched(2))
        .unwrap();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "m", false)
        .unwrap()
        .handle;
    let listener = tables
        .declare_matching_listener(filter, latched(3))
        .unwrap();
    let get = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Matching("g"),
                mode: ConsolidationMode::None,
                deadline: 10,
            },
            latched(4),
        )
        .unwrap();
    let calls = (
        begun(&tables, qbl.handle).unwrap(),
        begun(&tables, live.handle).unwrap(),
        begun(&tables, listener).unwrap(),
        tables.begin_reply(get.handle).unwrap(),
    );
    assert_eq!(
        (
            calls.0.call(),
            calls.1.call(),
            calls.2.call(),
            calls.3.call()
        ),
        (1, 2, 3, 4)
    );
    assert!(tables
        .undeclare_queryable(qbl.handle)
        .unwrap()
        .taken
        .is_none());
    assert!(tables
        .undeclare_liveliness_subscriber(live.handle)
        .unwrap()
        .taken
        .is_none());
    assert!(tables
        .undeclare_matching_listener(listener)
        .unwrap()
        .taken
        .is_none());
    assert!(matches!(
        tables.cancel_get(get.handle, |_| {}),
        Some(Removal::AfterCalls)
    ));
    assert!(ended(calls.0));
    assert!(released(&mut tables, qbl.handle));
    assert!(ended(calls.1));
    assert!(released(&mut tables, live.handle));
    assert!(ended(calls.2));
    assert!(released(&mut tables, listener));
    assert!(
        tables.begin_reply(get.handle).is_none(),
        "an ended get begins no call"
    );
    assert!(ended(calls.3));
    assert!(tables.release_get(get.handle).is_some());
}

#[test]
fn a_key_expression_declared_twice_is_held_twice_and_retracted_by_its_last_holder() {
    let mut tables = of_build::<Calls>();
    let first = tables.declare_keyexpr("demo/").unwrap();
    assert!(first.new);
    assert_eq!(first.id, 1);
    let again = tables.declare_keyexpr("demo/").unwrap();
    assert!(!again.new);
    assert_eq!((again.handle, again.id), (first.handle, first.id));
    assert_eq!(tables.undeclare_keyexpr(first.handle), None);
    assert_eq!(tables.undeclare_keyexpr(first.handle), Some(1));
    assert!(tables.keyexprs().is_empty());
    assert_eq!(tables.undeclare_keyexpr(first.handle), None);
}

/// A declaration names where the row its hold was taken in lies, a new row's and one held again
/// alike, so a holder names its row with no second look at the table, and reads the facts, the key
/// and its length there, on tables that keep their rows apart from themselves as an engine's do.
/// Turned red by another row's place, a hold not taken on the count there, or a head that no longer
/// leads its row.
#[test]
fn a_key_expression_declaration_names_its_row() {
    let (mut tables, _) = placed::<Calls>(&rows(), PLACED_KEY_BYTES);
    let first = tables.declare_keyexpr("demo/").unwrap();
    let again = tables.declare_keyexpr("demo/").unwrap();
    let row = tables
        .keyexprs()
        .declared(first.handle)
        .expect("the declared row");
    assert_eq!(first.at, row.held_at(), "the new row");
    assert_eq!(again.at, first.at, "the row held again is the same row");
    assert!(
        core::ptr::eq(
            first.at.as_ptr().cast_const().cast(),
            core::ptr::from_ref(row.head())
        ),
        "the facts a holder reads lie at the head its slot keeps"
    );
    // SAFETY: the row stands, held by both declarations, apart from the tables.
    let (facts, held) = unsafe {
        (
            first.at.as_ref(),
            SessionTables::<Calls, crate::bounded::Region>::row_held(again.at),
        )
    };
    assert_eq!(facts.count().holds(), 2, "both holds taken on its count");
    assert_eq!(held.key(), "demo/", "its key is read at its address");
    assert_eq!(
        held.head().key_len(),
        "demo/".len(),
        "and how much it covers"
    );
}

/// The session a hold of these tests is given back to: it counts the holds that reach it, each the
/// last of its declaration, which the tables let go of, and answers each as a link that took no
/// retraction does, an answer a hold makes of itself for none.
#[derive(Default)]
pub(super) struct GivenBack(core::sync::atomic::AtomicUsize);

impl KeyHolds for GivenBack {
    fn release_keyexpr(&self, _: KeyexprHandle) -> crate::declare_refusal::Retraction {
        self.0.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        crate::declare_refusal::Retraction::Unsent
    }

    fn declared_prefix(&self, _: KeyexprHandle, _: &str) -> Option<(ExprId, usize)> {
        None
    }
}

/// A hold of a declaration in `tables`, and the facts it reads where its row lies, kept while the
/// tables change: the declaration held again, a declaration put in the next slot, a walk that takes
/// and gives back a hold on both rows by the tables' own borrows, and a copy of the hold counted at
/// the row with no borrow of the tables. The hold then reads its id, its count and its key where its
/// row lies, and gives itself back there.
fn a_hold_kept_across_the_tables_writes<P: crate::bounded::Storage>(
    tables: &mut SessionTables<Calls, P>,
) {
    let first = tables.declare_keyexpr("demo/held").unwrap();
    // SAFETY: the tables keep their rows apart from themselves (`row_held` below refuses tables
    // that do not), so the row stays where it was put while a hold counts it.
    let hold = unsafe { KeyHold::taken(first.handle, first.at) };
    // SAFETY: the tables stand for the test, and the hold counts the row until its facts are last
    // read, before it is given back.
    let facts = unsafe { hold.head() }.expect("a hold the tables placed");
    let again = tables.declare_keyexpr("demo/held").unwrap();
    assert_eq!((again.handle, again.at), (first.handle, first.at));
    let other = tables.declare_keyexpr("demo/other").unwrap();
    assert_ne!(
        other.at, first.at,
        "CONTROL: the next declaration has a row of its own"
    );
    let mut walked: Vec<KeyexprHandle> = tables
        .keyexpr_rows()
        .map(|(handle, row)| {
            assert_eq!(row.count().retain(handle), Ok(()), "a standing declaration");
            handle
        })
        .collect();
    walked.sort_by_key(|handle| handle.to_bits());
    let mut both = [first.handle, other.handle];
    both.sort_by_key(|handle| handle.to_bits());
    assert_eq!(walked, both, "one walk touched both rows");
    for (handle, row) in tables.keyexpr_rows() {
        assert!(row.count().release_shared(handle), "the walk's own hold");
    }
    // SAFETY: as `hold`'s: a copy counted where the row lies.
    let copied = unsafe { KeyexprFacts::count_at(first.at) }.retain(first.handle);
    assert_eq!(copied, Ok(()), "room for a copy");
    // SAFETY: as `hold`'s.
    let copy = unsafe { KeyHold::taken(first.handle, first.at) };
    assert_eq!(facts.id(), first.id, "the id read where the row lies");
    assert_eq!(
        facts.count().holds(),
        3,
        "the hold, the declaration held again and the copy"
    );
    // SAFETY: the tables stand and the hold counts the row.
    assert_eq!(unsafe { hold.mapping_id() }, first.id);
    // SAFETY: as above.
    let held = unsafe { SessionTables::<Calls, P>::row_held(first.at) };
    assert_eq!(held.key(), "demo/held", "the key read at the row's address");
    let session = GivenBack::default();
    for held in [copy, hold] {
        assert_eq!(
            held.release(&session),
            crate::declare_refusal::Retraction::Retracted,
            "a hold that is not the last leaves nothing untold"
        );
    }
    assert_eq!(
        session.0.load(core::sync::atomic::Ordering::Relaxed),
        0,
        "neither was the last hold, so neither reached the session"
    );
    assert_eq!(
        // SAFETY: the row stands, held by the declaration held again, in tables that stand.
        unsafe { KeyexprFacts::count_at(first.at) }.holds(),
        1,
        "both given back at the row"
    );
    assert_eq!(tables.undeclare_keyexpr(again.handle), Some(first.id));
    assert_eq!(tables.undeclare_keyexpr(other.handle), Some(other.id));
    assert!(tables.keyexprs().is_empty());
}

/// A hold kept while the tables of the region policy change reads its facts and its key and gives
/// itself back where its row lies: the tables an engine of the cooperative build lays out. Turned
/// red by a row put, held, walked or counted through a borrow that reaches the held row's head
/// (an exclusive borrow of the row's slot, or of every slot of its column), which the interpreter
/// reads as the end of what the hold's address reaches, or by a hold counted at another place.
#[test]
fn a_hold_kept_across_a_region_tables_writes_reads_where_its_row_lies() {
    let (mut tables, _) = placed::<Calls>(&rows(), PLACED_KEY_BYTES);
    a_hold_kept_across_the_tables_writes(&mut tables);
}

/// [`a_hold_kept_across_a_region_tables_writes_reads_where_its_row_lies`] on tables of the
/// growable policy, whose rows lie in pages only ever added: the tables of the engine of the
/// growable build.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_hold_kept_across_a_growable_tables_writes_reads_where_its_row_lies() {
    let mut tables = SessionTables::<Calls, crate::bounded::Heap>::new();
    a_hold_kept_across_the_tables_writes(&mut tables);
}

/// Put a later declaration in the slot the declaration `went` held, once its last hold was given
/// back, retracting and giving back every other declaration the walk to it put: the table's free
/// slots are walked until the slot comes up.
fn the_slot_taken_again<P: Storage>(
    tables: &mut SessionTables<Calls, P>,
    went: &KeyexprDeclared,
) -> KeyexprDeclared {
    for _ in 0..4096 {
        let later = tables
            .declare_keyexpr("demo/later")
            .expect("room for a declaration");
        if later.at == went.at {
            return later;
        }
        assert_eq!(tables.retract_keyexpr(later.handle), Some(later.id));
        assert_eq!(tables.undeclare_keyexpr(later.handle), None);
    }
    panic!("the slot its last hold freed is never taken again");
}

/// A hold whose declaration a retraction took whatever held it keeps the declaration's slot, row
/// and all: it names none (`0`), reads its own key and length where the row lies, and a
/// declaration of the same key takes a slot of its own. Given back, the last hold frees the slot,
/// with nothing retracted again, and a later declaration takes it, whose hold names its own id
/// until the session's close takes it whatever held it.
///
/// # Control
///
/// A retraction that frees the slot while a hold of it is counted reds the slot the same key's
/// declaration takes; a `KeyHold::mapping_id` that reads the id unmarked reds the retracted read.
fn a_retracted_hold_keeps_its_slot_until_it_is_given_back<P: Storage>(
    tables: &mut SessionTables<Calls, P>,
) {
    let key = "demo/stale";
    let first = tables.declare_keyexpr(key).unwrap();
    // SAFETY: the declaration's own hold, at the address of its row, in tables that keep their
    // rows apart from themselves and stand to the end of the test.
    let stale = unsafe { KeyHold::taken(first.handle, first.at) };
    // SAFETY: as above.
    assert_eq!(
        unsafe { stale.mapping_id() },
        first.id,
        "CONTROL: held, its id"
    );
    assert_eq!(tables.retract_keyexpr(first.handle), Some(first.id));
    assert!(tables.keyexprs().declared(first.handle).is_none());
    assert_eq!(tables.keyexpr_by_id(first.id), None);
    // SAFETY: as above: the hold keeps the row's slot.
    assert_eq!(unsafe { stale.mapping_id() }, 0, "retracted, it names none");
    assert_eq!(tables.keyexprs().len(), 1, "its slot stays for its hold");
    let again = tables.declare_keyexpr(key).unwrap();
    assert!(again.new, "the key is declared anew");
    assert_ne!(again.at, first.at, "in a slot of its own");
    assert_ne!(again.id, first.id);
    // SAFETY: as above.
    let held = unsafe { SessionTables::<Calls, P>::row_held(first.at) };
    assert_eq!(held.key(), key, "the retracted row's key, where it lies");
    assert_eq!(held.head().key_len(), key.len());
    // SAFETY: as above.
    assert_eq!(unsafe { stale.mapping_id() }, 0);
    let session = GivenBack::default();
    stale.release(&session);
    assert_eq!(
        session.0.load(core::sync::atomic::Ordering::Relaxed),
        1,
        "the last hold goes to the session"
    );
    assert_eq!(
        tables.undeclare_keyexpr(first.handle),
        None,
        "which frees the slot with nothing to retract again"
    );
    assert_eq!(
        tables.keyexprs().len(),
        1,
        "the same key's declaration alone"
    );
    assert_eq!(tables.undeclare_keyexpr(again.handle), Some(again.id));
    let later = the_slot_taken_again(tables, &first);
    assert_ne!(later.handle, first.handle, "at the slot's next generation");
    // SAFETY: as `stale`'s.
    let held = unsafe { KeyHold::taken(later.handle, later.at) };
    // SAFETY: as above.
    assert_eq!(
        unsafe { held.mapping_id() },
        later.id,
        "the later one's own"
    );
    tables.close_keyexpr_counts();
    // SAFETY: as above: the close leaves the rows where they lie.
    assert_eq!(unsafe { held.mapping_id() }, 0, "the close took it");
    held.release(&session);
    assert_eq!(session.0.load(core::sync::atomic::Ordering::Relaxed), 2);
}

/// A hold on its session is given back to it as it goes ([`KeyHoldOn`]): at the row while another
/// hold of the declaration is counted, and to the session as the last. One that holds nothing
/// reaches no session.
///
/// # Control
///
/// A `KeyHoldOn` whose drop gives nothing back reds the count after the copy and the session's
/// count after the declaration's own.
#[test]
fn a_hold_on_its_session_is_given_back_as_it_goes() {
    let (mut tables, _) = placed::<Calls>(&rows(), PLACED_KEY_BYTES);
    let declared = tables.declare_keyexpr("demo/on").unwrap();
    // SAFETY: the row stands, held by the declaration, in tables that keep their rows apart from
    // themselves and stand to the end of the test.
    let count = unsafe { KeyexprFacts::count_at(declared.at) };
    assert_eq!(count.retain(declared.handle), Ok(()), "a copy's hold");
    let session = GivenBack::default();
    {
        // SAFETY: as `count`'s: the copy's hold, taken at the row.
        let copy = unsafe { KeyHold::taken(declared.handle, declared.at) }.on(&session);
        assert_eq!(copy.hold().row(), Some(declared.handle));
    }
    assert_eq!(count.holds(), 1, "the copy went back at the row");
    assert_eq!(session.0.load(core::sync::atomic::Ordering::Relaxed), 0);
    {
        // SAFETY: as above: the declaration's own hold.
        let _own = unsafe { KeyHold::taken(declared.handle, declared.at) }.on(&session);
    }
    assert_eq!(
        session.0.load(core::sync::atomic::Ordering::Relaxed),
        1,
        "the last went to the session"
    );
    drop(KeyHold::NONE.on(&session));
    assert_eq!(
        session.0.load(core::sync::atomic::Ordering::Relaxed),
        1,
        "a hold of nothing reaches none"
    );
    assert_eq!(tables.undeclare_keyexpr(declared.handle), Some(declared.id));
}

/// [`a_retracted_hold_keeps_its_slot_until_it_is_given_back`] on tables of the region policy.
#[test]
fn a_retracted_hold_of_a_region_table_keeps_its_slot_until_it_is_given_back() {
    let (mut tables, _) = placed::<Calls>(&rows(), PLACED_KEY_BYTES);
    a_retracted_hold_keeps_its_slot_until_it_is_given_back(&mut tables);
}

/// [`a_retracted_hold_keeps_its_slot_until_it_is_given_back`] on tables of the growable policy.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_retracted_hold_of_a_growable_table_keeps_its_slot_until_it_is_given_back() {
    let mut tables = SessionTables::<Calls, crate::bounded::Heap>::new();
    a_retracted_hold_keeps_its_slot_until_it_is_given_back(&mut tables);
}

/// A retracted hold read on another thread, its id, its key and its key's length, while the
/// session's thread declares its key again and another key, retracts each and gives it back, in
/// every schedule and every store each step may read that the model checker searches: each later
/// declaration takes a slot of its own, so every read names none and reads the hold's own key, with
/// no lock of the session. Its bytes are read beside those writes under the interpreter
/// (`interpreted`).
///
/// # Control
///
/// A retraction that frees the slot while the hold is counted reds the slot a later declaration
/// takes.
#[cfg(feature = "model")]
#[test]
fn a_retracted_hold_reads_its_own_declaration_beside_later_ones_on_another_thread() {
    use wz_host_sync::model::{check, scope, switch_point};
    check(|| {
        let (mut tables, _) = placed::<Calls>(&rows(), PLACED_KEY_BYTES);
        let key = "demo/stale";
        let first = tables.declare_keyexpr(key).unwrap();
        // SAFETY: the declaration's own hold, at the address of its row, in tables that keep their
        // rows apart from themselves and stand past the scope that reads it.
        let stale = unsafe { KeyHold::taken(first.handle, first.at) };
        assert_eq!(tables.retract_keyexpr(first.handle), Some(first.id));
        scope(|threads| {
            threads.spawn(|| {
                let at = stale.row_address().expect("a hold the tables placed");
                for _ in 0..2 {
                    // SAFETY: the tables stand past the scope, and the hold keeps the row's slot.
                    assert_eq!(unsafe { stale.mapping_id() }, 0, "names none");
                    // SAFETY: as above.
                    let held = unsafe { SessionTables::<Calls, Region>::row_held(at) };
                    assert_eq!(held.key(), key, "its own key");
                    assert_eq!(held.head().key_len(), key.len(), "and its length");
                    switch_point();
                }
            });
            for text in [key, "demo/stale/later"] {
                let later = tables.declare_keyexpr(text).unwrap();
                assert_ne!(later.at, first.at, "a slot of its own");
                assert_eq!(tables.retract_keyexpr(later.handle), Some(later.id));
                assert_eq!(tables.undeclare_keyexpr(later.handle), None);
            }
        });
        stale.release(&GivenBack::default());
        assert_eq!(tables.undeclare_keyexpr(first.handle), None);
        assert!(tables.keyexprs().is_empty(), "the last hold freed the slot");
    });
}

/// A retracted declaration's row stays counted against the table's rows while a hold of it is: a
/// full table refuses another declaration, its own key's included, as full, and takes it once the
/// last hold freed the slot. The bound is the table's as before, so the rows it lays out do not
/// grow.
///
/// # Control
///
/// A retraction that frees the slot while a hold of it is counted reds the first refusal.
#[test]
fn a_retracted_hold_keeps_its_row_counted_against_a_full_table() {
    let mut tables = held_tables(&small_rows());
    let first = tables.declare_keyexpr("k/0").unwrap();
    let _second = tables.declare_keyexpr("k/1").unwrap();
    assert_eq!(tables.retract_keyexpr(first.handle), Some(first.id));
    assert_eq!(
        tables.declare_keyexpr("k/2").map(|_| ()),
        Err(RegisterError::TableFull),
        "the held row's slot is not free"
    );
    assert_eq!(
        tables.declare_keyexpr("k/0").map(|_| ()),
        Err(RegisterError::TableFull),
        "nor for its own key, which takes a slot of its own"
    );
    assert_eq!(tables.undeclare_keyexpr(first.handle), None);
    let again = tables.declare_keyexpr("k/0").unwrap();
    assert_eq!(again.at, first.at, "the slot its last hold freed");
    assert_ne!(again.handle, first.handle);
}

/// A declaration no hold counts leaves its slot as it is retracted: one retired with no holder,
/// under `at-close`. One the session's close emptied stays, for the holders its count no longer
/// counts.
///
/// # Control
///
/// A retraction that keeps every row in its slot reds the first emptiness; one that frees a row
/// the close emptied reds the last count.
#[test]
fn a_retracted_declaration_no_hold_counts_leaves_its_slot_at_once() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire};
    let mut tables = ruled(DeclaredKeyAnnounce::AtDeclare, DeclaredKeyRetire::AtClose);
    let retired = tables.declare_keyexpr("demo/retired").unwrap();
    assert_eq!(
        tables.let_go_of_keyexpr(retired.handle, KeyGoes::AsRuled),
        None
    );
    assert_eq!(stage_of(&tables, &retired), KeyexprStage::Retired);
    assert_eq!(tables.retract_keyexpr(retired.handle), Some(retired.id));
    assert!(tables.keyexprs().is_empty());

    let closed = tables.declare_keyexpr("demo/closed").unwrap();
    tables.close_keyexpr_counts();
    assert_eq!(tables.retract_keyexpr(closed.handle), Some(closed.id));
    assert_eq!(tables.keyexprs().len(), 1, "the closed row stays");
    assert_eq!(tables.undeclare_keyexpr(closed.handle), None);
    assert_eq!(tables.keyexprs().len(), 1, "no hold is counted to free it");
}

/// A hold taken for a copied holder keeps the declaration until that holder lets go too; a handle
/// that names no row takes none.
#[test]
fn a_retained_key_expression_is_retracted_by_its_last_holder() {
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/").unwrap();
    assert!(tables.retain_keyexpr(declared.handle));
    assert_eq!(tables.undeclare_keyexpr(declared.handle), None);
    assert_eq!(tables.undeclare_keyexpr(declared.handle), Some(declared.id));
    assert!(
        !tables.retain_keyexpr(declared.handle),
        "a retracted one takes none"
    );
    assert!(tables.keyexprs().is_empty());
}

/// The last id a key the session declares may take: one short of the number its groups are asked for
/// tokens by, in a build of groups.
const LAST_OWN: ExprId = if cfg!(feature = "session-multicast") {
    ExprId::MAX - 1
} else {
    ExprId::MAX
};

/// Ids minted from the last wrap past it to 1, and skip one a row still holds. Turned red by a
/// mint that refuses past the last id, or one that hands out an id a row holds.
#[test]
fn key_expression_ids_minted_from_the_last_wrap_and_skip_one_still_declared() {
    let mut tables = of_build::<Calls>();
    let one = tables.declare_keyexpr("a").unwrap();
    assert_eq!(one.id, 1);
    tables.expr_ids_from(LAST_OWN);
    assert_eq!(tables.declare_keyexpr("b").unwrap().id, LAST_OWN);
    assert_eq!(
        tables.declare_keyexpr("c").unwrap().id,
        2,
        "1 is still declared"
    );
}

/// The rows are searched for an id only once ids are minted again: a declaration before the count
/// went past the last id makes one lookup of the rows, of its key, and each after it one more, of
/// its id, the last id itself made without. Turned red by a mint that searches the rows for an id no
/// declaration ever took, or stops searching once the count went round.
#[test]
fn a_key_expression_ids_rows_are_searched_only_once_ids_are_minted_again() {
    let mut tables = of_build::<Calls>();
    let mut declares =
        |key: &str| crate::slot_map::finds::of(|| tables.declare_keyexpr(key).expect("room").id);
    let (first, id) = declares("a");
    assert_eq!(id, 1);
    let (second, id) = declares("b");
    assert_eq!((second, id), (first, 2), "however many rows there are");
    tables.expr_ids_from(LAST_OWN);
    let mut declares =
        |key: &str| crate::slot_map::finds::of(|| tables.declare_keyexpr(key).expect("room").id);
    assert_eq!(declares("c"), (first, LAST_OWN), "the last id is new");
    // 1 and 2 are still declared: three ids are looked for.
    assert_eq!(declares("d"), (first + 3, 3));
    assert_eq!(declares("e"), (first + 1, 4), "every id from here on");
}

/// Beside a dictionary of shared key ids a key it holds is declared under its own id there, once,
/// and any other key under none of its, before the count went round and after it. Turned red by a
/// key of the dictionary under another id, or by another key under an id of it.
#[cfg(feature = "shared-key-ids")]
#[test]
fn a_key_of_the_dictionary_is_declared_under_its_id_and_no_other_is() {
    let ids = crate::shared_key_ids::KeyIds::new([(1, "lab/a"), (3, "lab/b")]).expect("valid");
    let mut tables = of_build::<Calls>();
    tables.hold_shared_key_ids(Some(ids));
    let mut declare = |key: &str, apart: bool| {
        tables
            .declare_keyexpr_where(key, apart)
            .map(|declared| (declared.id, declared.new))
    };
    assert_eq!(declare("lab/b", false), Ok((3, true)));
    assert_eq!(declare("lab/b", false), Ok((3, false)), "held once more");
    assert_eq!(
        declare("lab/b", true),
        Ok((2, true)),
        "a declaration apart is not the dictionary's: its id is held"
    );
    assert_eq!(declare("lab/x", false), Ok((4, true)));
    tables.expr_ids_from(LAST_OWN);
    let mut declare = |key: &str| {
        tables
            .declare_keyexpr_where(key, false)
            .map(|declared| declared.id)
    };
    assert_eq!(declare("lab/y"), Ok(LAST_OWN));
    assert_eq!(
        declare("lab/z"),
        Ok(5),
        "past the dictionary's and the held"
    );
    assert_eq!(declare("lab/a"), Ok(1), "its own id, still free");

    let top = crate::shared_key_ids::KeyIds::new([(ExprId::MAX, "lab/top")]).expect("valid");
    let mut tables = of_build::<Calls>();
    tables.hold_shared_key_ids(Some(top));
    let mut declare = |key: &str| {
        tables
            .declare_keyexpr_where(key, false)
            .map(|declared| declared.id)
    };
    assert_eq!(declare("lab/x"), Ok(1));
    assert_eq!(declare("lab/top"), Ok(ExprId::MAX));
    let mut tables = of_build::<Calls>();
    let none = tables.declare_keyexpr("lab/top");
    assert_eq!(none.map(|declared| declared.id), Ok(1), "CONTROL");
}

/// The number a session asks its groups for tokens by is the largest no list holds, and no key it
/// declares takes it or one past it, however far the count went. Turned red by a key declared under it,
/// which each ask would take back from the members (`OwnIds`).
#[cfg(feature = "session-multicast")]
#[test]
fn the_number_a_group_is_asked_by_is_no_keys() {
    let mut tables = of_build::<Calls>();
    let asks = |tables: &Tables| tables.group_ask_number().map(core::num::NonZero::get);
    assert_eq!(asks(&tables), Some(ExprId::MAX));
    tables.expr_ids_from(ExprId::MAX);
    assert_eq!(tables.declare_keyexpr("lab/a").map(|key| key.id), Ok(1));

    #[cfg(feature = "shared-key-ids")]
    {
        let last = ExprId::MAX;
        let entries = [
            (last, "lab/top"),
            (last - 1, "lab/next"),
            (last - 3, "lab/low"),
        ];
        let ids = crate::shared_key_ids::KeyIds::new(entries).expect("valid");
        let mut tables = of_build::<Calls>();
        tables.hold_shared_key_ids(Some(ids));
        assert_eq!(asks(&tables), Some(last - 2));
        tables.expr_ids_from(last - 4);
        let mut declare = |key: &str| tables.declare_keyexpr(key).map(|key| key.id);
        assert_eq!(declare("lab/a"), Ok(last - 4));
        assert_eq!(declare("lab/b"), Ok(1), "past what the group is asked by");
        assert_eq!(declare("lab/top"), Ok(last), "the list's own");
    }
}

/// Under `at-first-match` a key the dictionary names is made as `at-declare` makes it, in as many
/// looks for a row, where every peer that stands holds the dictionary, and held back where one does
/// not; a key outside it is held back either way. A peer's declaration, read against the keys that
/// wait, looks for the row of none. One told by match is lacked by some link where a peer does not
/// hold the dictionary, and by none where each does. Turned red by a row whose stage is read off the
/// policy alone, a walk that looks for the row it stands on (`SessionTables::held_back_for`), or a
/// dictionary's key said to be lacked where each peer holds it (`KeyDeclarationRow::told_in_part`).
#[cfg(feature = "shared-key-ids")]
#[test]
fn a_key_every_peer_holds_waits_for_no_match() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire, WriteFilterScope};
    let ids = || crate::shared_key_ids::KeyIds::new([(7, "lab/a"), (9, "lab/b")]).expect("valid");
    let lacked = |tables: &Tables, key, held| {
        tables
            .keyexpr(key)
            .expect("a declaration that stands")
            .told_in_part(held)
    };
    for scope in [WriteFilterScope::Session, WriteFilterScope::Link] {
        let mut policy = keys_policy(
            DeclaredKeyAnnounce::AtFirstMatch,
            DeclaredKeyRetire::AtUndeclare,
            crate::policy::RedeclaredKeyAnnounce::Once,
        );
        policy
            .select_write_filter_scope(scope)
            .expect("every value");
        let mut tables = of_build::<Calls>();
        tables.rule(&policy);
        tables.hold_shared_key_ids(Some(ids()));
        for (key, held, stage) in [
            ("lab/a", true, KeyexprStage::OnWire),
            ("lab/b", false, KeyexprStage::Local),
            ("lab/x", true, KeyexprStage::Local),
        ] {
            tables.peers_hold_shared_key_ids(held);
            let made = tables.declare_keyexpr(key).expect("room");
            assert_eq!(stage_of(&tables, &made), stage, "{scope:?}, {key}");
            assert_eq!(made.told, stage != KeyexprStage::Local, "{scope:?}, {key}");
            assert!(!lacked(&tables, made.handle, held), "{scope:?}, {key}");
        }
        // Matched for a peer that does not hold the dictionary, then held again.
        let b = tables.declare_keyexpr("lab/b").expect("a hold").handle;
        assert_eq!(tables.tell_matched_keyexpr(b), Some(b));
        for held in [false, true] {
            tables.peers_hold_shared_key_ids(held);
            let again = tables.declare_keyexpr("lab/b").expect("a hold");
            let some_lacks = !held && tables.tells_by_match();
            assert_eq!(
                lacked(&tables, again.handle, held),
                some_lacks,
                "{scope:?}, {held}"
            );
        }
        use crate::slot_map::finds;
        let walked = finds::of(|| tables.held_back_for(&mut 0, |_, key| key == "lab/none"));
        assert_eq!(walked, (0, None), "{scope:?}");

        policy
            .select_declared_key_announce(DeclaredKeyAnnounce::AtDeclare)
            .expect("every value");
        let mut plain = of_build::<Calls>();
        plain.rule(&policy);
        let mut fresh = of_build::<Calls>();
        policy
            .select_declared_key_announce(DeclaredKeyAnnounce::AtFirstMatch)
            .expect("every value");
        fresh.rule(&policy);
        let made = |tables: &mut Tables| {
            tables.hold_shared_key_ids(Some(ids()));
            tables.peers_hold_shared_key_ids(true);
            finds::of(|| tables.declare_keyexpr("lab/a").map(|made| made.id))
        };
        assert_eq!(made(&mut fresh), made(&mut plain), "{scope:?}");
    }
}

/// A rule that refuses the ids up to `held` and those from `end` on, and counts how often it is
/// asked.
struct HeldIds<'a> {
    held: ExprId,
    end: ExprId,
    asked: &'a core::cell::Cell<usize>,
}

impl<F: RowCallbacks, P: Storage> KeyIdRule<F, P> for HeldIds<'_> {
    fn next_from(&self, _tables: &SessionTables<F, P>, from: ExprId) -> Option<ExprId> {
        self.asked.set(self.asked.get() + 1);
        Some(from.max(self.held + 1)).filter(|id| *id < self.end)
    }
}

/// Ids a rule refuses in a row are passed by one question to it, and a rule that refuses every id
/// up to the last sends the count round as the last id does: from there on the rows are searched,
/// so an id still declared is not minted twice. Turned red by a mint that asks for each id, or one
/// that searches no row where the rule and not the count passed the last id
/// (`SessionTables::mint_expr`).
#[test]
fn ids_refused_in_a_row_are_passed_at_once_and_past_the_last_the_rows_are_searched() {
    let asked = core::cell::Cell::new(0);
    let minted = |tables: &mut SessionTables<Calls, _>| {
        asked.set(0);
        let rule = HeldIds {
            held: 24,
            end: 60_000,
            asked: &asked,
        };
        let id = tables.mint_expr("minted", rule).map(|minted| minted.id);
        (asked.get(), id, tables.next_expr, tables.exprs_reused)
    };
    let first = minted(&mut of_build::<Calls>());
    assert_eq!(first, (1, Some(25), 26, false));
    let mut tables = of_build::<Calls>();
    tables.expr_ids_from(25);
    for (key, id) in [("a", 25), ("b", 26)] {
        assert_eq!(tables.declare_keyexpr(key).map(|made| made.id), Ok(id));
    }
    tables.expr_ids_from(60_000);
    // None is left from the count on, then 25 and 26 are declared.
    assert_eq!(minted(&mut tables), (4, Some(27), 28, true));
}

#[test]
fn a_key_expression_id_skips_one_still_declared() {
    let mut tables = of_build::<Calls>();
    let one = tables.declare_keyexpr("a").unwrap();
    tables.expr_ids_from(one.id);
    let two = tables.declare_keyexpr("b").unwrap();
    assert_ne!(two.id, one.id);
    assert_ne!(two.id, 0);
}

#[test]
fn an_entity_names_its_key_by_the_declaration_it_starts_with_and_holds_it() {
    let mut tables = of_build::<Calls>();
    let prefix = tables.declare_keyexpr("demo/").unwrap();
    let form = KeyForm {
        prefix: Some(prefix.handle),
        own: None,
        retraction: Retraction::AsAnnounced,
    };
    let sub = tables
        .declare_subscriber("demo/x", Locality::Any, form, 1)
        .unwrap();
    let key = tables.subscribers().get(sub.handle).unwrap().key();
    assert_eq!(key.retraction(), Retraction::AsAnnounced);
    assert_eq!(key.prefix(), Some(prefix.handle));
    assert_eq!(
        tables.wire_of(key),
        WireForm {
            mapping: prefix.id,
            suffix: "x"
        }
    );
    assert_eq!(
        tables.keyexprs().declared(prefix.handle).unwrap().holds(),
        2
    );
    // The program lets go of its declaration; the subscriber still holds it.
    assert_eq!(tables.undeclare_keyexpr(prefix.handle), None);
    // The subscriber's retraction retracts the declaration with it.
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert_eq!(undeclared.key.map(|gone| gone.id), Some(prefix.id));
    assert!(tables.keyexprs().is_empty());
}

/// A row's retraction names its key as the row says, read off the row by the one undeclaration:
/// a liveliness subscriber's names none, its retraction being its Interest's Final, whatever form
/// its key was declared in, and its facts are handed all the same: its kind and its key. The
/// CONTROL is the subscriber of the same form, whose retraction names its key. Turned red by
/// `end_entity` reading another kind, by `end_entity` naming a key it says is
/// not retracted by one, or by a retraction handed only where it names a key.
#[test]
fn a_liveliness_subscribers_undeclaration_names_no_key_whatever_its_form() {
    let mut tables = of_build::<Calls>();
    let form = KeyForm {
        prefix: None,
        own: None,
        retraction: Retraction::AsAnnounced,
    };
    let sub = tables
        .declare_subscriber("r/s", Locality::Any, form, 1)
        .unwrap();
    let live = tables
        .declare_liveliness_subscriber("r/l", false, form, 2)
        .unwrap();
    let sub = tables
        .undeclare_entity(DeclaredRow::of(sub.handle))
        .unwrap();
    assert!(
        sub.retraction
            .as_ref()
            .and_then(Retracting::names)
            .is_some(),
        "CONTROL: a subscriber's retraction names its key"
    );
    let live = tables
        .undeclare_entity(DeclaredRow::of(live.handle))
        .unwrap();
    assert!(matches!(
        live.taken,
        Some(TakenRow::LivelinessSubscriber(2))
    ));
    let live = live
        .retraction
        .expect("a liveliness subscriber's facts are handed");
    assert_eq!(live.names(), None, "its retraction names no key");
    assert!(live.retraction_key().is_none());
    assert_eq!(live.key(), "r/l");
}

#[test]
fn a_prefix_the_key_does_not_start_with_or_that_is_gone_is_not_used() {
    let mut tables = of_build::<Calls>();
    let other = tables.declare_keyexpr("other/").unwrap();
    let gone = tables.declare_keyexpr("demo/").unwrap();
    assert_eq!(tables.undeclare_keyexpr(gone.handle), Some(gone.id));
    for prefix in [other.handle, gone.handle] {
        let form = KeyForm {
            prefix: Some(prefix),
            own: None,
            retraction: Retraction::ById,
        };
        let token = tables.declare_token("demo/x", form).unwrap();
        let key = tables.tokens().get(token.handle).unwrap().key();
        assert_eq!(key.prefix(), None);
        assert_eq!(
            tables.wire_of(key),
            WireForm {
                mapping: 0,
                suffix: "demo/x"
            }
        );
    }
    assert_eq!(tables.keyexprs().declared(other.handle).unwrap().holds(), 1);
}

#[test]
fn a_sample_reaches_the_subscribers_its_key_and_origin_admit() {
    let mut tables = of_build::<Calls>();
    subscribe(&mut tables, "a/b", Locality::Any, 1);
    subscribe(&mut tables, "a/b", Locality::Remote, 2);
    subscribe(&mut tables, "a/b", Locality::SessionLocal, 3);
    subscribe(&mut tables, "c", Locality::Any, 4);
    assert_eq!(reached(&tables, "a/b", false), std::vec![1, 2]);
    assert_eq!(reached(&tables, "a/b", true), std::vec![1, 3]);
    assert_eq!(reached(&tables, "c", false), std::vec![4]);
    assert!(reached(&tables, "d", false).is_empty());
}

// A build whose key set is closed refuses every key of a peer's until its image gives the gate
// its table, so these deliver nothing there.
#[cfg(not(feature = "key-set-closed"))]
/// The callbacks a peer's message on `key` is handed through its plan `plan`, read as the message
/// is ([`crate::pubsub::LocalSubscribers::read_plan`],
/// [`crate::pubsub::LocalSubscribers::deliver_from_peer_planned`]), or, with no plan or in a build
/// that reads none, as a message read in place is delivered, in the order they are handed it.
fn delivered_planned(tables: &mut Tables, key: &str, plan: Option<&KeyPlan>) -> Vec<u32> {
    use crate::pubsub::{LocalSubscribers, PeerDelivery};
    let mut seen = Vec::new();
    let read = plan.and_then(|plan| LocalSubscribers::read_plan(&**tables, key, plan));
    let fired = match read {
        Some(read) => tables
            .deliver_from_peer_planned(key, None, PEER_LINK, read, |_, row| seen.push(*row.row())),
        None => tables.deliver_from_peer(
            key,
            None,
            PeerDelivery {
                no_allocation: true,
                ..PeerDelivery::default()
            },
            |_, row| seen.push(*row.row()),
        ),
    };
    assert_eq!(fired, seen.len());
    seen
}

/// The link of the face the peer's messages of these tests come in on: none named.
const PEER_LINK: crate::link_restriction::FaceLink = crate::link_restriction::FaceLink::UNNAMED;

#[cfg(all(feature = "rx-key-plans", not(feature = "key-set-closed")))]
/// How many times the subscribers were matched against a key on this thread.
fn scans() -> usize {
    crate::pubsub::MATCH_SCANS.with(|count| count.get())
}

/// How many plans were compiled on this thread.
#[cfg(any(
    all(feature = "alloc", not(feature = "heap-tables-refused")),
    not(feature = "key-set-closed")
))]
fn compiles() -> usize {
    crate::session_tables::plans::COMPILES.with(core::cell::Cell::get)
}

/// A key meets the pattern of a subscriber, of a queryable and of a liveliness subscriber alike,
/// and as the matcher answers the two texts: a pattern that is the key's text, one that covers it,
/// one that parts from it, a key with an empty chunk and one deeper than the fixed backing's bound.
/// The session's own token, handed no record, meets no key. Turned red by a kind left out of the
/// rule or one taken into it, or by a pair whose facts answer otherwise than the walk of the texts
/// (`pattern_meets`).
#[test]
fn a_key_meets_the_pattern_of_every_kind_of_row_alike() {
    let deep = "a/".repeat(crate::keyexpr_match::MAX_KEYEXPR_CHUNKS) + "b";
    for pattern in ["a/b", "a/*", "**", "a//b"] {
        let mut tables = of_build::<Calls>();
        let form = KeyForm::default();
        tables
            .declare_subscriber(pattern, Locality::Any, form, 1)
            .unwrap();
        tables
            .declare_queryable(pattern, Locality::Any, true, form, 2)
            .unwrap();
        tables
            .declare_liveliness_subscriber(pattern, true, form, 3)
            .unwrap();
        tables.declare_token(pattern, form).unwrap();
        for key in ["a/b", "a/c", "a/**", "a", "a//b", deep.as_str()] {
            let mut asked = AskedKey::new(key);
            let met: Vec<bool> = tables
                .entity_rows()
                .map(|(_, row)| pattern_meets(row, &mut asked))
                .collect();
            let want = keyexpr_intersects(pattern, key);
            assert_eq!(
                met,
                std::vec![want, want, want, false],
                "{pattern:?} and {key:?}"
            );
        }
    }
}

/// A pin reads the facts of its message's key where a row's answer needs them, and once: a row whose
/// pattern is the key's text or holds a wildcard answers without them, whether the walk matches the
/// rows or its key's plan names them. Turned red by
/// a walk that reads the facts as it is made (`PinnedFanOut::from_origin`) or again for each row.
#[cfg(all(feature = "rx-key-plans", not(feature = "key-set-closed")))]
#[test]
fn a_pin_reads_the_facts_of_its_key_only_for_a_row_that_needs_them() {
    let read = crate::keyexpr_match::keys_read;
    let mut tables = latched_tables();
    let mut declare = |key: &str, n| {
        tables
            .declare_subscriber(key, Locality::Any, KeyForm::default(), latched(n))
            .unwrap();
    };
    declare("a/b", 1);
    declare("a/*", 2);
    let plan = KeyPlan::default();
    let planned = tables.read_plan("a/b", &plan);
    let before = read();
    for mut fan in [
        PinnedFanOut::new("a/b", None),
        PinnedFanOut::of_peer("a/b", None, planned),
        PinnedFanOut::local("a/b"),
    ] {
        assert_eq!(pinned_in_turn(&mut tables, &mut fan), std::vec![1, 2]);
    }
    assert!(tables.own_sample_reaches_any("a/b"));
    assert_eq!(read() - before, 0, "no row needed them");
    for (n, key) in [(3, "c"), (4, "d")] {
        tables
            .declare_subscriber(key, Locality::Any, KeyForm::default(), latched(n))
            .unwrap();
    }
    let before = read();
    let mut fan = PinnedFanOut::new("a/b", None);
    assert_eq!(pinned_in_turn(&mut tables, &mut fan), std::vec![1, 2]);
    assert_eq!(read() - before, 1, "two rows needed them");
}

/// The call of a message whose key one row alone hears is begun off the key's plan, and is the one a pin
/// begins; a key of no row or of several begins none, nor does one whose row hears no peer or takes no
/// message. A key named by its text has the same one begun, found by a walk. Turned red by a row begun by its plan alone
/// (`FanReach::hears`), and by the first of several begun.
#[cfg(all(feature = "rx-key-plans", not(feature = "key-set-closed")))]
#[test]
fn the_one_row_a_planned_key_reaches_has_its_call_begun_with_no_pin() {
    let mut tables = latched_tables();
    for (n, key, origin) in [
        (1, "one", Locality::Any),
        (2, "two/*", Locality::Remote),
        (3, "two/b", Locality::Any),
        (4, "own", Locality::SessionLocal),
    ] {
        tables
            .declare_subscriber(key, origin, KeyForm::default(), latched(n))
            .unwrap();
    }
    tables
        .declare_queryable("asked", Locality::Any, true, KeyForm::default(), latched(5))
        .unwrap();
    let alone_by = |tables: &LatchedTables, fan: &mut PinnedFanOut<'_>| {
        let (at, call) = tables.begin_alone(fan, |row| row.begin())?;
        let (_, row) = tables.next_entity(&mut { at }).expect("the row's place");
        assert_eq!(
            core::ptr::NonNull::from(row.callback()).cast(),
            call.place()
        );
        let n = call.call();
        assert!(!ended(call), "a live row's call");
        Some(n)
    };
    let alone = |tables: &LatchedTables, key: &str| {
        let planned = tables.read_plan(key, &KeyPlan::default());
        alone_by(
            tables,
            &mut PinnedFanOut::of_peer(key, None, planned).through(PEER_LINK),
        )
    };
    for (key, one, pinned) in [
        ("one", Some(1), std::vec![1]),
        ("two/a", Some(2), std::vec![2]),
        ("two/b", None, std::vec![2, 3]),
        ("own", None, std::vec![]),
        ("asked", None, std::vec![]),
        ("none", None, std::vec![]),
    ] {
        assert_eq!(alone(&tables, key), one, "{key}");
        let planned = tables.read_plan(key, &KeyPlan::default());
        let mut fan = PinnedFanOut::of_peer(key, None, planned).through(PEER_LINK);
        assert_eq!(pinned_in_turn(&mut tables, &mut fan), pinned, "{key}");
        // Named by its text it has no plan, and the walk of the rows finds the same.
        let mut fan = PinnedFanOut::new(key, None).through(PEER_LINK);
        assert_eq!(alone_by(&tables, &mut fan), one, "{key}");
    }
}

/// A message no plan was read for has the call begun on the one row that hears it, found by a walk that
/// ends at a second: the pin that follows walks from the first of several, and passes no row twice where
/// the walk reached the table's end. Turned red by the first of several begun, by a pin begun past the
/// first of them, and by one that walks again rows that do not hear the message.
#[cfg(not(feature = "key-set-closed"))]
#[test]
fn a_message_of_no_plan_has_its_one_row_found_by_a_walk_to_the_second() {
    let mut tables = latched_tables();
    for (n, key) in [(1, "x"), (2, "a/*"), (3, "y"), (4, "a/b"), (5, "a/b")] {
        tables
            .declare_subscriber(key, Locality::Any, KeyForm::default(), latched(n))
            .unwrap();
    }
    // A build with no wildcard matches `a/*` as the text it is: its row hears neither key, and the
    // second of `a/b` is the row after.
    let (wild, second, both) = if cfg!(feature = "keyexpr-wildcard-single") {
        (Some(2), 4, std::vec![2, 4, 5])
    } else {
        (None, 5, std::vec![4, 5])
    };
    for (key, one, walked, pinned) in [
        // The rows walked: every one and the table's end, or as many as the second one's place.
        ("y", Some(3), 6, std::vec![]),
        ("a/c", wild, 6, std::vec![]),
        ("none", None, 6, std::vec![]),
        ("a/b", None, second, both),
    ] {
        let mut fan = PinnedFanOut::new(key, None).through(PEER_LINK);
        let before = plans::WALKED.with(|count| count.get());
        let found = tables.begin_alone(&mut fan, |row| row.begin());
        assert_eq!(
            plans::WALKED.with(|count| count.get()) - before,
            walked,
            "{key}"
        );
        let found = found.map(|(at, call)| {
            let (_, row) = tables.next_entity(&mut { at }).expect("the row's place");
            assert_eq!(
                core::ptr::NonNull::from(row.callback()).cast(),
                call.place()
            );
            let n = call.call();
            assert!(!ended(call), "a live row's call");
            n
        });
        assert_eq!(found, one, "{key}");
        assert_eq!(pinned_in_turn(&mut tables, &mut fan), pinned, "{key}");
    }
}

/// A message on a key deeper than the fixed backing's bound pins no row, the one of every key
/// included, as the match answers for it: a growable backing, which has no bound, pins that row.
/// Turned red by a match that takes such a key.
#[cfg(all(not(feature = "key-set-closed"), feature = "keyexpr-wildcard-double"))]
#[test]
fn a_key_deeper_than_the_bound_pins_no_row() {
    let mut tables = latched_tables();
    let deep = "a/".repeat(crate::keyexpr_match::MAX_KEYEXPR_CHUNKS) + "b";
    tables
        .declare_subscriber("**", Locality::Any, KeyForm::default(), latched(5))
        .unwrap();
    let reached = pinned_in_turn(&mut tables, &mut PinnedFanOut::new(&deep, None));
    assert_eq!(reached.is_empty(), crate::bounded::ENFORCES_CAPACITY);
}

/// A message on a key a peer declared reaches the rows a walk reaches through the key's plan, and
/// none is matched. Turned red by a planned message matched, or a plan that reaches a row of the
/// session's own alone.
#[cfg(all(feature = "rx-key-plans", not(feature = "key-set-closed")))]
#[test]
fn a_planned_key_reaches_its_rows_with_no_message_matched() {
    let mut tables = of_build::<Calls>();
    subscribe(&mut tables, "a/b", Locality::Any, 1);
    subscribe(&mut tables, "a/b", Locality::SessionLocal, 2);
    subscribe(&mut tables, "c", Locality::Any, 3);
    let plan = KeyPlan::default();
    let before = scans();
    for n in 0..3 {
        assert_eq!(
            delivered_planned(&mut tables, "a/b", Some(&plan)),
            std::vec![1],
            "message {n}"
        );
    }
    assert_eq!(
        scans() - before,
        0,
        "a planned key is matched by no message"
    );
}

/// A row written after a key's plan was read is in its plan from the next message on, and a row
/// undeclared is out of it. Turned red by a write or an undeclaration that leaves the count of
/// moves as it stood (`write_row`, `end_entity`).
#[cfg(not(feature = "key-set-closed"))]
#[test]
fn a_subscriber_declared_after_a_key_was_planned_hears_the_next_message() {
    let mut tables = of_build::<Calls>();
    let first = subscribe(&mut tables, "a/b", Locality::Any, 1);
    let plan = KeyPlan::default();
    assert_eq!(
        delivered_planned(&mut tables, "a/b", Some(&plan)),
        std::vec![1]
    );
    subscribe(&mut tables, "a/b", Locality::Remote, 4);
    subscribe(&mut tables, "a/c", Locality::Remote, 5);
    assert_eq!(
        delivered_planned(&mut tables, "a/b", Some(&plan)),
        std::vec![1, 4]
    );
    // Undeclared, it hears no more, and the one that stands still does.
    assert!(tables.undeclare_subscriber(first.handle).is_some());
    assert_eq!(
        delivered_planned(&mut tables, "a/b", Some(&plan)),
        std::vec![4]
    );
}

/// A key planned to reach no row reaches the row declared on it after, with no message matched.
#[cfg(all(feature = "rx-key-plans", not(feature = "key-set-closed")))]
#[test]
fn a_key_planned_to_reach_no_one_reaches_the_subscriber_declared_on_it() {
    let mut tables = of_build::<Calls>();
    subscribe(&mut tables, "c", Locality::Any, 3);
    let plan = KeyPlan::default();
    let before = scans();
    assert!(delivered_planned(&mut tables, "a/*", Some(&plan)).is_empty());
    subscribe(&mut tables, "a/b", Locality::Any, 5);
    assert_eq!(
        delivered_planned(&mut tables, "a/*", Some(&plan)),
        std::vec![5]
    );
    assert_eq!(
        scans() - before,
        0,
        "a planned key is matched by no message"
    );
}

/// A plan names every row whose pattern meets its key, whatever links the row is limited to, and a
/// message read through it is handed to the rows its face's link admits alone. The CONTROL is the
/// message through the link of the limited row's own set, which reaches both. Turned red by a plan
/// that names the rows of one link (`compiled`), or a planned delivery that hands a row a face its
/// links do not admit (`FanReach::hears`).
#[cfg(all(
    feature = "rx-key-plans",
    feature = "link-sets",
    not(feature = "key-set-closed")
))]
#[test]
fn a_plan_names_every_link_and_a_message_reaches_the_rows_its_face_hears() {
    let mut tables = latched_tables();
    let limited = tables
        .declare_entity_on(
            "a/b",
            KeyForm::default(),
            EntityAsk::subscriber(Locality::Any, latched(1)),
            only(2),
        )
        .unwrap();
    let anywhere = tables
        .declare_subscriber("a/b", Locality::Any, KeyForm::default(), latched(2))
        .unwrap();
    let plan = KeyPlan::default();
    let one = limited
        .row
        .handle::<kind::Subscriber>()
        .expect("a subscriber's row")
        .place();
    let two = anywhere.handle.place();
    let mut both = std::vec![one, two];
    both.sort_unstable();
    let read = tables
        .read_plan("a/b", &plan)
        .expect("a build that keeps plans reads one");
    assert_eq!(read.rows.places().collect::<Vec<_>>(), both, "every link");
    let through = |tables: &mut LatchedTables, link| {
        let mut fan = PinnedFanOut::of_peer("a/b", None, Some(read)).through(link);
        pinned_in_turn(tables, &mut fan)
    };
    assert_eq!(through(&mut tables, face_of(2)), std::vec![1, 2], "CONTROL");
    assert_eq!(through(&mut tables, face_of(1)), std::vec![2]);
}

/// A plan is compiled as it is first read, and again at the first read after each move of the
/// rows: a row declared and a row undeclared each reach the next message, and a message read where
/// nothing moved compiles nothing; nor does one after the key gate is replaced, a plan holding
/// nothing of the gate. Turned red by a move that leaves a plan read as current (the count of moves
/// not moved by `write_row` or `end_entity`), or a plan compiled again with nothing
/// moved (`KeyPlan::read` comparing no count).
#[cfg(all(feature = "rx-key-plans", not(feature = "key-set-closed")))]
#[test]
fn a_plan_is_compiled_again_at_the_first_read_after_a_move_and_only_then() {
    let mut tables = of_build::<Calls>();
    subscribe(&mut tables, "a/b", Locality::Any, 1);
    let plan = KeyPlan::default();
    let read = |tables: &mut Tables, reached: &[u32], compiled: usize, what: &str| {
        let before = compiles();
        assert_eq!(
            delivered_planned(tables, "a/b", Some(&plan)),
            reached,
            "{what}"
        );
        assert_eq!(compiles() - before, compiled, "{what}");
    };
    read(&mut tables, &[1], 1, "the first read compiles it");
    read(&mut tables, &[1], 0, "nothing moved");
    let second = subscribe(&mut tables, "a/b", Locality::Any, 2);
    read(&mut tables, &[1, 2], 1, "a row declared");
    read(&mut tables, &[1, 2], 0, "nothing moved since the row");
    assert!(tables.undeclare_subscriber(second.handle).is_some());
    read(&mut tables, &[1], 1, "a row undeclared");
    tables.set_key_gate(KeyGate::open());
    read(&mut tables, &[1], 0, "the gate replaced");
}

/// Two peers that declare the same key each keep its plan in their own alias's row: each plan is
/// compiled at its own first read, and after a move each is compiled again once, at its own next
/// read, and not again. Turned red by one peer's read answered from the other's plan, or a move
/// that compiles a plan more than once or not at all.
#[cfg(all(feature = "rx-key-plans", not(feature = "key-set-closed")))]
#[test]
fn two_peers_planning_one_key_compile_it_each_once_and_again_once_after_a_move() {
    let mut tables = of_build::<Calls>();
    subscribe(&mut tables, "a/b", Locality::Any, 1);
    let (one, two) = (KeyPlan::default(), KeyPlan::default());
    let read = |tables: &mut Tables, plan: &KeyPlan, reached: &[u32], compiled: usize, what| {
        let before = compiles();
        assert_eq!(
            delivered_planned(tables, "a/b", Some(plan)),
            reached,
            "{what}"
        );
        assert_eq!(compiles() - before, compiled, "{what}");
    };
    read(&mut tables, &one, &[1], 1, "the first peer's first read");
    read(&mut tables, &two, &[1], 1, "the second peer's first read");
    read(&mut tables, &one, &[1], 0, "the first peer's plan stands");
    read(&mut tables, &two, &[1], 0, "the second peer's plan stands");
    subscribe(&mut tables, "a/b", Locality::Any, 2);
    read(
        &mut tables,
        &one,
        &[1, 2],
        1,
        "the first peer's after the move",
    );
    read(
        &mut tables,
        &two,
        &[1, 2],
        1,
        "the second peer's after the move",
    );
    read(&mut tables, &one, &[1, 2], 0, "the first peer's once again");
    read(
        &mut tables,
        &two,
        &[1, 2],
        0,
        "the second peer's once again",
    );
}

/// At the last value of the count of moves no plan is current, each message's rows compiled for
/// it, until the holder of the faces turns the count: every plan forgotten, the count from 1 again.
/// A plan compiled under count 1 before the turn and not read since is compiled again after it, not
/// read as current, and from then on each plan is compiled once at its first read and kept. The
/// CONTROL is a turn asked short of the last value, which forgets nothing. Turned red by a turn that
/// leaves the plans as they stood (the old plan's rows read under the count handed out again), or a
/// plan read as current at the last value (`plans::current`).
#[cfg(all(feature = "rx-key-plans", not(feature = "key-set-closed")))]
#[test]
fn a_turn_of_the_count_of_moves_forgets_every_plan_and_plans_are_kept_again() {
    let mut tables = of_build::<Calls>();
    subscribe(&mut tables, "a/b", Locality::Any, 1);
    tables.plan_moves_at(1);
    let (old, live) = (KeyPlan::default(), KeyPlan::default());
    assert_eq!(
        delivered_planned(&mut tables, "a/b", Some(&old)),
        std::vec![1]
    );
    assert!(!tables.plans_turn_due());
    tables.turn_plans(|| panic!("CONTROL: no turn short of the last value"));
    tables.plan_moves_at(u32::MAX - 1);
    subscribe(&mut tables, "a/b", Locality::Any, 2);
    assert!(tables.plans_turn_due(), "the count is at its last value");
    let start = compiles();
    for _ in 0..2 {
        assert_eq!(
            delivered_planned(&mut tables, "a/b", Some(&live)),
            std::vec![1, 2]
        );
    }
    // Each message compiles as its plan is read and again as it is delivered: at the last value
    // no rows read before are current, those just read among them.
    assert_eq!(
        compiles() - start,
        4,
        "no plan is current at the last value"
    );
    tables.turn_plans(|| {
        old.forget();
        live.forget();
    });
    assert!(!tables.plans_turn_due(), "the count starts again");
    for (plan, what) in [
        (&old, "the plan of count 1 before the turn"),
        (&live, "the other"),
    ] {
        let start = compiles();
        assert_eq!(
            delivered_planned(&mut tables, "a/b", Some(plan)),
            std::vec![1, 2],
            "{what}"
        );
        assert_eq!(compiles() - start, 1, "{what}: compiled again once");
        let start = compiles();
        assert_eq!(
            delivered_planned(&mut tables, "a/b", Some(plan)),
            std::vec![1, 2],
            "{what}"
        );
        assert_eq!(compiles() - start, 0, "{what}: kept again");
    }
}

/// Where the build keeps no plan (`rx-key-plans` off), the tables read none for a key a peer's
/// alias names, its count of moves never comes to a turn, and each message walks the rows, its key
/// matched against each: the rows reached are the ones a plan would name, and no plan is compiled
/// however often the key is named. The CONTROL is the rows each message reaches, a wild one where
/// the build reads its `*`. Turned red by a plan read where none is kept
/// (`LocalSubscribers::read_plan` answering one, or `SessionTables::walk_rows` reading one), or a
/// count of moves kept where no plan is.
#[cfg(all(not(feature = "rx-key-plans"), not(feature = "key-set-closed")))]
#[test]
fn a_build_without_key_plans_reads_none_and_walks_the_rows() {
    use crate::pubsub::LocalSubscribers;
    let mut tables = of_build::<Calls>();
    subscribe(&mut tables, "a/b", Locality::Any, 1);
    subscribe(&mut tables, "a/*", Locality::Any, 2);
    subscribe(&mut tables, "c", Locality::Any, 3);
    let plan = KeyPlan::default();
    assert!(
        LocalSubscribers::read_plan(&*tables, "a/b", &plan).is_none(),
        "no plan is read"
    );
    tables.plan_moves_at(u32::MAX);
    assert!(!tables.plans_turn_due(), "no count of moves is kept");
    let met = if cfg!(feature = "keyexpr-wildcard-single") {
        std::vec![1, 2]
    } else {
        std::vec![1]
    };
    let start = compiles();
    for _ in 0..3 {
        assert_eq!(
            delivered_planned(&mut tables, "a/b", Some(&plan)),
            met,
            "CONTROL: the rows the key meets"
        );
    }
    assert_eq!(compiles() - start, 0, "each message walks the rows");
}

/// A face forgets the plan of every alias its peer declared as the count of moves turns
/// (`PeerTables::forget_plans`): each is compiled again once at its next read, then kept. The
/// CONTROL is the reads before, each plan kept. Turned red by a walk that passes an alias, or one
/// that forgets nothing (the reads after it compile nothing).
#[cfg(all(
    feature = "rx-key-plans",
    feature = "alloc",
    feature = "codec-declare",
    feature = "storage-profile",
    not(feature = "key-set-closed")
))]
#[test]
fn a_face_forgets_the_plan_of_every_alias_its_peer_declared() {
    use crate::peer_tables::PeerTables;
    use crate::transport_profile::owned::DeclareOwnedVariant;
    use wz_session_core_test_support as fx;

    let mut tables = of_build::<Calls>();
    subscribe(&mut tables, "a/b", Locality::Any, 1);
    let mut peer: PeerTables = PeerTables::new();
    for (id, key) in [(1, "a/b"), (2, "c")] {
        peer.subscribers.absorb_declare(
            &peer.keys,
            &DeclareOwnedVariant::CodecZenohDeclKexpr(fx::decl_kexpr(id, key)),
            None::<&crate::wireexpr_resolve::OwnSpace<'_, Static>>,
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
    }
    let kept =
        <<crate::bounded::Profile as crate::bounded::Storage>::PlanPresence as Presence>::KEPT;
    let plans =
        [(1, "a/b"), (2, "c")].map(|(id, key)| (peer.subscribers.alias_plan(&peer.keys, id), key));
    if !kept {
        assert!(
            plans.iter().all(|(plan, _)| plan.is_none()),
            "no plan where the policy keeps none"
        );
        return;
    }
    let read_all = |tables: &SessionTables<Calls, Built>| {
        let start = compiles();
        for (plan, key) in &plans {
            tables.read_plan(key, plan.expect("the alias's plan"));
        }
        compiles() - start
    };
    assert_eq!(read_all(&tables), 2, "each plan compiled at its first read");
    assert_eq!(read_all(&tables), 0, "CONTROL: each plan kept");
    peer.forget_plans();
    assert_eq!(
        read_all(&tables),
        2,
        "each alias's plan compiled again once"
    );
    assert_eq!(read_all(&tables), 0, "and kept again");
}

/// A key named by its text alone reaches its subscriber at each message, past any number of other
/// keys, its rows compiled for the message. Turned red by a key no plan names taken as one that
/// reaches nobody.
#[cfg(not(feature = "key-set-closed"))]
#[test]
fn a_key_named_by_its_text_reaches_its_subscriber_past_other_keys() {
    use crate::pubsub::{LocalSubscribers, PeerDelivery};
    let mut tables = of_build::<Calls>();
    subscribe(&mut tables, "a/b", Locality::Any, 1);
    for how in [
        PeerDelivery::default(),
        PeerDelivery {
            no_allocation: true,
            ..PeerDelivery::default()
        },
    ] {
        for round in 0..2 {
            for n in 0..4 {
                let key = std::format!("x/{n}");
                let mut seen = Vec::new();
                tables.deliver_from_peer(&key, None, how, |_, row| seen.push(*row.row()));
                assert!(seen.is_empty(), "{key} reaches no subscriber");
            }
            let mut seen = Vec::new();
            tables.deliver_from_peer("a/b", None, how, |_, row| seen.push(*row.row()));
            assert_eq!(seen, std::vec![1], "round {round}");
        }
    }
}

/// The numbers of the rows a peer's message on `key` reaches through its plan `plan`, each row's
/// call begun and ended at once.
fn latched_planned(tables: &mut LatchedTables, key: &str, plan: &KeyPlan) -> Vec<u32> {
    use crate::pubsub::{LocalSubscribers, PeerDelivery};
    let mut calls = Vec::new();
    let begin = |_, row: RowAccess<'_, _>| {
        if let Some(call) = begun_in_place(&row) {
            calls.push(call);
        }
    };
    // A build that reads no plan delivers the message as one named by its text.
    match LocalSubscribers::read_plan(&*tables, key, plan) {
        Some(read) => tables.deliver_from_peer_planned(key, None, PEER_LINK, read, begin),
        None => tables.deliver_from_peer(key, None, PeerDelivery::default(), begin),
    };
    calls
        .into_iter()
        .map(|call| {
            let n = call.call();
            assert!(!ended(call), "a live row's call");
            n
        })
        .collect()
}

/// A row undeclared while a call of it runs keeps its slot until that call ends, so a row
/// declared meanwhile takes another; a plan bound before a declaration reaches the row
/// declared on its key from the next message on, and a row declared on another key in a slot let
/// go of hears nothing on this one. Turned red by a plan that keeps the place of a row gone, a
/// declaration the plan is not told, or a slot let go of while its call runs.
#[cfg(not(feature = "key-set-closed"))]
#[test]
fn a_slot_is_taken_again_only_after_its_last_call_and_a_plan_never_names_it() {
    let mut tables = latched_tables();
    let first = tables
        .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(1))
        .unwrap();
    let plan = KeyPlan::default();
    assert_eq!(latched_planned(&mut tables, "k", &plan), std::vec![1]);
    // A call of the first row begun from the plan, still running.
    let mut running = Vec::new();
    let begin = |_, row: RowAccess<'_, _>| running.extend(begun_in_place(&row));
    match tables.read_plan("k", &plan) {
        Some(read) => crate::pubsub::LocalSubscribers::deliver_from_peer_planned(
            &mut tables,
            "k",
            None,
            PEER_LINK,
            read,
            begin,
        ),
        None => crate::pubsub::LocalSubscribers::deliver_from_peer(
            &mut tables,
            "k",
            None,
            crate::pubsub::PeerDelivery::default(),
            begin,
        ),
    };
    assert_eq!(running.len(), 1);
    assert!(
        tables
            .undeclare_subscriber(first.handle)
            .unwrap()
            .taken
            .is_none(),
        "a call runs: the row stays"
    );
    assert!(tables.subscribers().holds_slot(first.handle));
    let second = tables
        .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(2))
        .unwrap();
    assert_ne!(
        second.handle.place(),
        first.handle.place(),
        "the slot of a running call is not taken"
    );
    assert_eq!(
        latched_planned(&mut tables, "k", &plan),
        std::vec![2],
        "the row declared on the key hears it, the undeclared one does not"
    );
    for call in running {
        assert!(ended(call), "the last call of a retired row");
    }
    assert!(released(&mut tables, first.handle));
    assert!(!tables.subscribers().holds_slot(first.handle));
    // The plan now names the second row's slot alone; let go of, it is taken by a row on
    // another key.
    assert!(
        tables
            .undeclare_subscriber(second.handle)
            .unwrap()
            .taken
            .is_some(),
        "no call runs: let go of at once"
    );
    tables
        .declare_subscriber("other", Locality::Any, KeyForm::default(), latched(3))
        .unwrap();
    assert!(
        latched_planned(&mut tables, "k", &plan).is_empty(),
        "a row on another key, wherever it lies, hears nothing on this one"
    );
}

/// Deliveries through a key's plan on a thread of their own race an undeclaration of the row it
/// names, and a declaration after it, in every schedule the model checker searches: each delivery
/// begins its row's call whole or not at all, none begins once the undeclaration is done, the row
/// is let go of by the call that ends last, and a row declared meanwhile takes another slot while a
/// call of the old one runs. The CONTROL is that a call ran across the undeclaration in some of
/// them. Turned red by a plan read past an undeclaration, or a slot let go of, or taken
/// again, while a call of it runs (`CallLatch::retire`).
#[cfg(all(feature = "model", not(feature = "key-set-closed")))]
#[test]
fn an_undeclaration_racing_deliveries_lets_each_begin_whole_or_not_at_all() {
    use std::sync::atomic::AtomicUsize as Seen;
    use std::sync::Arc;
    use wz_host_sync::atomic::{AtomicUsize, Ordering};
    use wz_host_sync::{model, spawn_fn, Mutex};

    /// The tables, handed to the reading thread, with whether the row was undeclared and what the
    /// reader heard, each under the lock the undeclaration is made under.
    struct Shared {
        tables: LatchedTables,
        gone: bool,
        heard: Vec<u32>,
        after: usize,
        released: usize,
    }
    // SAFETY: every closure of these tables has a null context and a number for its call, so
    // nothing a row holds belongs to the thread that made it; the tables are reached only under
    // the mutex, and a call begun under it is ended by the thread that began it.
    unsafe impl Send for Shared {}

    let across = Arc::new(Seen::new(0));
    let counted = Arc::clone(&across);
    model::check(move || {
        let mut tables = latched_tables();
        let row = tables
            .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(1))
            .unwrap()
            .handle;
        // Boxed, as the record of a thread has no room for a wide build's plan in its body.
        let plan = alloc::boxed::Box::new(KeyPlan::default());
        let shared = Arc::new(Mutex::new(Shared {
            tables,
            gone: false,
            heard: Vec::new(),
            after: 0,
            released: 0,
        }));
        // The calls begun and not yet at their end, counted down before each ends: what reads one
        // here reads a call that runs. Each count is a step the search may run the other thread
        // before.
        let running = Arc::new(AtomicUsize::new(0));
        let reader = {
            let (shared, running) = (Arc::clone(&shared), Arc::clone(&running));
            spawn_fn(move || {
                for _ in 0..2 {
                    let mut held = shared.lock();
                    let gone = held.gone;
                    let mut calls = Vec::new();
                    let begin = |_, row: RowAccess<'_, _>| calls.extend(begun_in_place(&row));
                    match held.tables.read_plan("k", &plan) {
                        Some(read) => crate::pubsub::LocalSubscribers::deliver_from_peer_planned(
                            &mut held.tables,
                            "k",
                            None,
                            PEER_LINK,
                            read,
                            begin,
                        ),
                        None => crate::pubsub::LocalSubscribers::deliver_from_peer(
                            &mut held.tables,
                            "k",
                            None,
                            crate::pubsub::PeerDelivery::default(),
                            begin,
                        ),
                    };
                    running.fetch_add(calls.len(), Ordering::SeqCst);
                    drop(held);
                    for call in calls {
                        let heard = call.call();
                        running.fetch_sub(1, Ordering::SeqCst);
                        let last = ended(call);
                        let mut held = shared.lock();
                        held.heard.push(heard);
                        held.after += usize::from(gone);
                        if last {
                            assert!(held.tables.release_entity(DeclaredRow::of(row)).is_some());
                            held.released += 1;
                        }
                    }
                }
            })
            .expect("a thread of the model")
        };
        let taken_at_once = {
            let mut held = shared.lock();
            let undone = held.tables.undeclare_subscriber(row).expect("declared");
            let runs = running.load(Ordering::SeqCst) > 0;
            counted.fetch_add(usize::from(runs), Ordering::SeqCst);
            assert!(
                !(runs && undone.taken.is_some()),
                "the row of a running call is let go of"
            );
            held.gone = true;
            let second = held
                .tables
                .declare_subscriber("other", Locality::Any, KeyForm::default(), latched(2))
                .unwrap();
            if runs || held.tables.subscribers().holds_slot(row) {
                assert_ne!(
                    second.handle.place(),
                    row.place(),
                    "the slot of a running call is not taken"
                );
            }
            undone.taken.is_some()
        };
        reader.join();
        let held = shared.lock();
        assert!(
            held.heard.iter().all(|n| *n == 1),
            "only the row on the key heard it"
        );
        assert_eq!(held.after, 0, "no call begun after the undeclaration");
        assert_eq!(
            held.released,
            usize::from(!taken_at_once),
            "the row is let go of once, by the undeclaration or by the last call"
        );
        assert!(!held.tables.subscribers().holds_slot(row));
    });
    assert!(
        across.load(Ordering::SeqCst) > 0,
        "CONTROL: a schedule ran a call across the undeclaration"
    );
}

#[test]
fn replacing_the_key_gate_moves_the_subscriber_epoch() {
    let mut tables = of_build::<Calls>();
    let epoch = crate::pubsub::LocalSubscribers::epoch(&*tables);
    let declared = tables.declared_epoch();
    tables.set_key_gate(KeyGate::of_build());
    assert_ne!(crate::pubsub::LocalSubscribers::epoch(&*tables), epoch);
    assert_ne!(tables.declared_epoch(), declared);
}

/// A subscriber declared and one undeclared each move the subscribers' epoch once; a declaration
/// the tables refuse and an undeclaration of a row already gone move nothing. Turned red by an
/// epoch moved on a refusal, or one left where it was by a declaration or an undeclaration that
/// changed the subscribers (the tables' answer handed back as made, `undeclare_subscriber`).
#[test]
fn only_a_change_of_the_subscribers_moves_their_epoch() {
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        subscribers: 1,
        ..rows()
    });
    let epoch = |tables: &Tables| crate::pubsub::LocalSubscribers::epoch(&**tables);
    let start = epoch(&tables);
    let first = subscribe(&mut tables, "a", Locality::Any, 1);
    assert_eq!(epoch(&tables), start.wrapping_add(1), "declared");
    let refused = tables
        .declare_subscriber("b", Locality::Any, KeyForm::default(), 2)
        .unwrap_err();
    assert_eq!(
        (refused.why, handed(refused.callback)),
        (RegisterError::TableFull, 2)
    );
    assert_eq!(
        epoch(&tables),
        start.wrapping_add(1),
        "a refusal moves nothing"
    );
    let undeclared = tables
        .undeclare_subscriber(first.handle)
        .expect("the row stands");
    assert_eq!(undeclared.taken, Some(1), "its callback is handed back");
    assert_eq!(epoch(&tables), start.wrapping_add(2), "undeclared");
    assert!(tables.undeclare_subscriber(first.handle).is_none());
    assert_eq!(
        epoch(&tables),
        start.wrapping_add(2),
        "a row already gone moves nothing"
    );
}

/// Each move of the subscribers' rows is told to the readers apart from the tables as it moves the
/// epoch their match cache is read under, in the one write that moves it: a
/// subscriber declared is told written, one undeclared withdrawn, a key gate replaced gated, each
/// with the epoch moved once; a queryable declared moves and tells nothing. Turned red by a row's
/// write or going that leaves the door out (`write_row`, `end_entity`), or a gate
/// replaced past it (`set_key_gate`).
#[test]
fn each_move_of_the_rows_is_told_as_it_moves_their_epoch() {
    let board = Board::<LatchedRow>::new();
    let mut tables = latched_tables();
    tables.publish_rows_to(Board::told(&board));
    let open = board.borrow().open;
    assert!(open.is_some(), "CONTROL: the gate is told as the rows are");
    let seen = |tables: &LatchedTables| {
        let board = board.borrow();
        (
            crate::pubsub::LocalSubscribers::epoch(tables),
            board.rows.len(),
            board.withdrawn.len(),
        )
    };
    let (start, ..) = seen(&tables);
    let row = tables
        .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(1))
        .unwrap();
    assert_eq!(seen(&tables), (start.wrapping_add(1), 1, 0), "declared");
    tables
        .declare_queryable("k", Locality::Any, false, KeyForm::default(), latched(2))
        .unwrap();
    assert_eq!(seen(&tables), (start.wrapping_add(1), 1, 0), "a queryable");
    assert!(tables.undeclare_subscriber(row.handle).is_some());
    assert_eq!(seen(&tables), (start.wrapping_add(2), 0, 1), "undeclared");
    board.borrow_mut().open = None;
    tables.set_key_gate(KeyGate::of_build());
    assert_eq!(seen(&tables), (start.wrapping_add(3), 0, 1), "a gate");
    assert_eq!(board.borrow().open, open, "the gate told");
}

/// A filter holds its entity's writes until its entity lifts it, and lifting one says nothing of
/// another, nor of a row let go of. Turned red by `SessionTables::lift_write_filter` writing
/// another row, or answering for one that went.
#[cfg(feature = "alloc")]
#[test]
fn a_filter_holds_its_entitys_writes_until_it_is_lifted() {
    let mut tables = of_build::<Calls>();
    let declare = |tables: &mut Tables, key: &str| {
        tables
            .declare_write_filter(Plane::Subscribers, key, false)
            .unwrap()
            .handle
    };
    let lifted = declare(&mut tables, "lifted");
    let held = declare(&mut tables, "held");
    let gone = declare(&mut tables, "gone");
    assert!(tables.undeclare_filter_alone(gone).is_some());
    assert!(tables.lift_write_filter(lifted));
    assert!(!tables.lift_write_filter(gone), "a row let go of");
    let holds = |filter| {
        tables
            .write_filter(filter)
            .expect("the filter stands")
            .holds_writes()
    };
    assert!(!holds(lifted));
    assert!(holds(held), "CONTROL: the other filter is as it was");
}

/// A write filter's verdict is judged by what the session reads of itself: nothing held back where
/// no peer's declarations judge a write, nor for a filter addressed to no node while the session holds
/// a group; else held back as the row's answer says. One of the session's own subscribers wants
/// its key only where the session delivers to them. Turned red by a verdict that holds back an
/// unjudged write, or one that reads the subscribers the session does not deliver to
/// (`SessionTables::judge_filter`).
#[test]
fn a_filters_verdict_is_judged_by_what_the_session_reads_of_itself() {
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    subscribe(&mut tables, "k", Locality::Any, 7);
    let row = tables.write_filter(filter).expect("the filter stands");
    let judging = FilterJudging {
        judged: true,
        grouped: false,
        own_subscribers: true,
        own_queryables: false,
    };
    let answer = tables.write_filter_row_answer(row, &NoPeers, true);
    let verdict = tables.judge_filter(row, judging, None, &NoPeers);
    assert_eq!(verdict.holds_back, !answer.by_row);
    assert_eq!(verdict.shut_peers, !answer.peers);
    assert!(verdict.wanted_here, "a subscriber of its own on the key");
    let unjudged = tables.judge_filter(
        row,
        FilterJudging {
            judged: false,
            ..judging
        },
        None,
        &NoPeers,
    );
    assert!(!(unjudged.holds_back || unjudged.shut_own || unjudged.shut_peers));
    let grouped = tables.judge_filter(
        row,
        FilterJudging {
            grouped: true,
            ..judging
        },
        None,
        &NoPeers,
    );
    assert!(
        !grouped.holds_back,
        "addressed to no node, the session on a group"
    );
    let not_delivered = tables.judge_filter(
        row,
        FilterJudging {
            own_subscribers: false,
            ..judging
        },
        None,
        &NoPeers,
    );
    assert!(!not_delivered.wanted_here);
}

/// A verdict that stood while the peers' declarations alone moved is judged again of the peers and
/// keeps what the session's own entities answered, none of them walked: the subscriber declared
/// since, which the caller says did not come (`stood`), is read by neither half. The CONTROL is the
/// same row judged with nothing that stood, which reads it. Turned red by a walk of the session's
/// own entities for a peer's declaration, or by the peers' half kept with them
/// (`SessionTables::judge_filter`).
#[test]
fn a_verdict_the_peers_moved_keeps_what_the_sessions_own_entities_answered() {
    use crate::filter_verdicts::RowVerdict;
    let carried = cfg!(feature = "carries-local-subscriber");
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", true)
        .unwrap()
        .handle;
    let peers = Peers::default();
    let judging = FilterJudging {
        judged: true,
        grouped: false,
        own_subscribers: true,
        own_queryables: false,
    };
    let judged = |tables: &SessionTables<Calls, Built>, stood| {
        let row = tables.write_filter(filter).expect("the filter stands");
        tables.judge_filter(row, judging, stood, &peers)
    };
    let before = judged(&tables, None);
    let shut = RowVerdict {
        holds_back: true,
        wanted_here: false,
        shut_own: true,
        shut_peers: true,
    };
    assert_eq!(before, shut, "nothing declared by anyone");

    subscribe(&mut tables, "k", Locality::Any, 7);
    peers.declares.set(true);
    peers.written.set(1);
    let open = RowVerdict {
        holds_back: false,
        shut_peers: false,
        ..shut
    };
    let read = RowVerdict {
        wanted_here: true,
        shut_own: !carried,
        ..open
    };
    assert_eq!(
        judged(&tables, None),
        read,
        "CONTROL: the subscriber is read where nothing stood"
    );
    // A build that delivers nothing to its own entities keeps no answer of theirs.
    let kept = if OWN_COUNTED { open } else { read };
    assert_eq!(judged(&tables, Some(before)), kept, "the peers' half alone");
}

/// A link that states no write is held back from it opens the filter's verdict, so the write is
/// taken and that link sent it, and opens neither the filter's matching status nor the answer the
/// links that state nothing are sent it by; a peer's declaration opens all three. Turned red by a
/// verdict that reads no link's rule, a status that reads one
/// (`SessionTables::write_filter_row_answer`), or the session's answer read with it
/// (`SessionTables::session_lets_through`).
#[cfg(feature = "link-write-filter")]
#[test]
fn a_link_that_states_no_filter_opens_the_verdict_for_itself_alone() {
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    let row = tables.write_filter(filter).expect("the filter stands");
    let peers = Peers::default();
    let judging = FilterJudging {
        judged: true,
        grouped: false,
        own_subscribers: true,
        own_queryables: false,
    };
    let read = |judging| {
        (
            !tables.judge_filter(row, judging, None, &peers).holds_back,
            tables.write_filter_row_open(row, &peers),
            tables.session_lets_through(row, judging, (true, true), &peers),
        )
    };
    assert_eq!(read(judging), (false, false, false), "nothing declared");
    peers.unfiltered.set(true);
    assert_eq!(read(judging), (true, false, false), "the link's rule alone");
    for (what, unjudged) in [
        (
            "not judged",
            FilterJudging {
                judged: false,
                ..judging
            },
        ),
        (
            "beside a group",
            FilterJudging {
                grouped: true,
                ..judging
            },
        ),
    ] {
        assert_eq!(read(unjudged), (true, false, true), "{what}");
    }
    peers.unfiltered.set(false);
    peers.untold.set(true);
    assert_eq!(read(judging), (true, false, true), "a peer still to tell");
    peers.untold.set(false);
    peers.declares.set(true);
    peers.written.set(1);
    assert_eq!(read(judging), (true, true, true), "a peer declared a match");
    if WRITE_FILTERS_KEEP_PEERS {
        assert!(
            !tables.session_lets_through(row, judging, (true, false), &peers),
            "a write that may go to no peer is let through by none"
        );
    }
}

/// Under `write-filter-scope = off` a filter asks its peers what they hold where a link states that
/// its own peer's declarations hold writes back from it, and none where the links state nothing or
/// state that nothing is held back. Turned red by a filter that reads the scope alone
/// (`DeclareRules::filters_ask_none`), or a rule read as the other.
#[cfg(all(feature = "alloc", feature = "link-write-filter"))]
#[test]
fn with_the_filter_off_a_link_that_states_one_has_its_peer_asked() {
    use crate::link_settings::LinkWriteFilter;
    let mut policy = upstream_policy();
    policy
        .select_write_filter_scope(crate::policy::WriteFilterScope::Off)
        .expect("the test build's domain holds every value");
    for (stated, asks) in [
        (&[][..], false),
        (&[LinkWriteFilter::Off][..], false),
        (&[LinkWriteFilter::Off, LinkWriteFilter::On][..], true),
    ] {
        let mut tables = of_build::<Calls>();
        tables.rule(&policy);
        tables.read_link_filters(stated.iter().copied());
        assert_eq!(tables.links_state_filters(), !stated.is_empty());
        let filter = filter_to(Locality::Remote, None, false, own_key::Asking::Always);
        let ask = Asked {
            key: "k",
            stated: own_stated(own_key::OwnPrefix::Whole, None, false),
            links: None,
        };
        let made =
            declare_in(&mut tables, ask, Entity::Filter(filter)).expect("a filter with room");
        let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
        let row = tables.write_filter(handle).expect("the filter stands");
        assert_eq!(row.asks_peers(), asks, "{stated:?}");
    }
}

/// Each row's read is handed the verdict its word was last written with, every bit as written,
/// and nothing for a row written for the first time, so a session that keeps a row's verdict as it
/// stood writes it back unchanged. Turned red by a read handed nothing where a word stands
/// (`FilterVerdicts::publish` not reading the row's word before it writes), or a word read back
/// with a bit lost (`verdict_of`).
#[test]
fn a_rows_read_is_handed_the_verdict_it_was_last_written_with() {
    use crate::filter_verdicts::{FilterVerdicts, RowVerdict};
    let mut tables = of_build::<Calls>();
    let verdicts = FilterVerdicts::new();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "kept", false)
        .unwrap()
        .handle;
    let every = RowVerdict {
        holds_back: true,
        wanted_here: true,
        shut_own: true,
        shut_peers: true,
    };
    let mut handed = Some(Some(RowVerdict::default()));
    verdicts.publish(
        tables.kept_write_filter_rows(),
        true,
        |_| (),
        |_, before| {
            handed = Some(before);
            every
        },
    );
    assert_eq!(
        handed,
        Some(None),
        "a row written for the first time stood at nothing"
    );
    verdicts.publish(
        tables.kept_write_filter_rows(),
        true,
        |_| (),
        |_, before| {
            handed = Some(before);
            before.unwrap_or_default()
        },
    );
    assert_eq!(handed, Some(Some(every)));
    assert_eq!(
        verdicts.holds_back(filter),
        Some(true),
        "the verdict written back stands"
    );
    let one = RowVerdict {
        shut_peers: true,
        ..RowVerdict::default()
    };
    verdicts.publish(tables.kept_write_filter_rows(), true, |_| (), |_, _| one);
    verdicts.publish(
        tables.kept_write_filter_rows(),
        true,
        |_| (),
        |_, before| {
            handed = Some(before);
            RowVerdict::default()
        },
    );
    assert_eq!(handed, Some(Some(one)), "each bit is read back as written");
}

/// A walk nobody asked a verdict of writes the word of the first filters and of each later one that
/// has its word, reads nothing for the others, and hands every row on; one that was asked writes them all.
/// Turned red by a walk that writes a later filter's first word unasked, by one that leaves a word that
/// stands as it was, or by a row handed on only where its word is written.
#[test]
fn a_walk_nobody_asked_leaves_a_later_filter_without_its_word() {
    use crate::filter_verdicts::{FilterVerdicts, RowVerdict};
    const MANY: usize = 66;
    if FILTER_ROWS <= 256 {
        return;
    }
    let mut tables = of_build::<Calls>();
    let verdicts = FilterVerdicts::new();
    let filters: Vec<_> = (0..MANY)
        .map(|_| {
            tables
                .declare_write_filter(Plane::Subscribers, "kept", false)
                .unwrap()
                .handle
        })
        .collect();
    let last = filters[MANY - 1];
    // How many rows were handed on and read by a walk that says `holds_back` of each.
    let walk = |asked, holds_back| {
        let (mut handed, mut read) = (0, 0);
        verdicts.publish(
            tables.kept_write_filter_rows(),
            asked,
            |_| handed += 1,
            |_, _| {
                read += 1;
                RowVerdict {
                    holds_back,
                    ..RowVerdict::default()
                }
            },
        );
        (handed, read)
    };
    let (handed, read) = walk(false, true);
    assert_eq!(handed, MANY);
    assert!(read < MANY, "{read} rows were read");
    assert_eq!(verdicts.holds_back(filters[0]), Some(true), "CONTROL");
    assert_eq!(verdicts.holds_back(last), None);
    assert_eq!(walk(true, true), (MANY, MANY), "the walk that was asked");
    assert_eq!(verdicts.holds_back(last), Some(true));
    assert_eq!(walk(false, false), (MANY, MANY), "each has its word now");
    assert_eq!(verdicts.holds_back(last), Some(false));
}

/// The verdict each write filter's row was published with is read back through its handle, and
/// through no other: a row let go of answers nothing once the walk that follows is published, and a
/// handle of a row whose slot was taken again answers nothing either, though a verdict stands at
/// its place. Turned red by a walk that leaves a let-go row's word (`publish_rows` skipping the
/// places between rows), or a read that does not compare the row's generation (`word_of`).
#[test]
fn a_filters_published_verdict_is_read_through_its_own_handle_alone() {
    use crate::filter_verdicts::{FilterVerdicts, RowVerdict};
    let mut tables = of_build::<Calls>();
    let verdicts = FilterVerdicts::new();
    let declare = |tables: &mut Tables, key: &str| {
        tables
            .declare_write_filter(Plane::Subscribers, key, false)
            .unwrap()
            .handle
    };
    let held = declare(&mut tables, "held");
    let open = declare(&mut tables, "open");
    assert_eq!(verdicts.holds_back(held), None, "nothing published yet");
    verdicts.publish(
        tables.kept_write_filter_rows(),
        true,
        |_| (),
        |row, _| RowVerdict {
            holds_back: row.key() == "held",
            ..RowVerdict::default()
        },
    );
    assert_eq!(verdicts.holds_back(held), Some(true));
    assert_eq!(verdicts.holds_back(open), Some(false));
    assert!(tables.undeclare_filter_alone(held).is_some());
    verdicts.publish(
        tables.kept_write_filter_rows(),
        true,
        |_| (),
        |_, _| RowVerdict::default(),
    );
    assert_eq!(
        verdicts.holds_back(held),
        None,
        "a row let go of answers nothing"
    );
    assert_eq!(
        verdicts.holds_back(open),
        Some(false),
        "CONTROL: the other row stands"
    );
    let again = declare(&mut tables, "again");
    verdicts.publish(
        tables.kept_write_filter_rows(),
        true,
        |_| (),
        |_, _| RowVerdict::default(),
    );
    assert_eq!(
        tables.write_filters().iter().count(),
        2,
        "CONTROL: the new row took the slot let go of"
    );
    assert_eq!(verdicts.holds_back(again), Some(false));
    assert_eq!(
        verdicts.holds_back(held),
        None,
        "a handle of the slot's earlier row reads the later row's verdict"
    );
}

/// A walk writes no word at a place no row stands at, wherever the place lies: before the first
/// row that stands, between two, after the last, and every place once no row is left; the row
/// that stands keeps its word. Turned red by a pass that leaves a place's word as it was where no
/// row is next (the `0` of `publish_rows`), or that writes a row's word at another place than
/// its own (its `place() == at`).
#[test]
fn a_walk_clears_every_place_no_row_stands_at() {
    use crate::filter_verdicts::{FilterVerdicts, RowVerdict};
    let mut tables = of_build::<Calls>();
    let verdicts = FilterVerdicts::new();
    let declare = |tables: &mut Tables, key: &str| {
        tables
            .declare_write_filter(Plane::Subscribers, key, false)
            .unwrap()
            .handle
    };
    let held = |verdicts: &FilterVerdicts, tables: &Tables| {
        verdicts.publish(
            tables.kept_write_filter_rows(),
            true,
            |_| (),
            |_, _| RowVerdict {
                holds_back: true,
                ..RowVerdict::default()
            },
        );
    };
    let [first, middle, gap, last] =
        ["first", "middle", "gap", "last"].map(|key| declare(&mut tables, key));
    held(&verdicts, &tables);
    for filter in [first, middle, gap, last] {
        assert_eq!(
            verdicts.holds_back(filter),
            Some(true),
            "CONTROL: every row written"
        );
    }
    for gone in [first, gap, last] {
        assert!(tables.undeclare_filter_alone(gone).is_some());
    }
    held(&verdicts, &tables);
    assert_eq!(
        verdicts.holds_back(first),
        None,
        "before the first row that stands"
    );
    assert_eq!(verdicts.holds_back(gap), None, "after a row that stands");
    assert_eq!(
        verdicts.holds_back(last),
        None,
        "after the last row that stands"
    );
    assert_eq!(
        verdicts.holds_back(middle),
        Some(true),
        "the row that stands keeps its own word"
    );
    assert!(tables.undeclare_filter_alone(middle).is_some());
    verdicts.publish(
        tables.kept_write_filter_rows(),
        true,
        |_| (),
        |_, _| RowVerdict::default(),
    );
    assert_eq!(verdicts.holds_back(middle), None, "no row is left");
}

/// A walk clears the place of every row let go of since the walk before it, wherever the place lies
/// in the set of places the walks keep (`publish_rows`'s `Written`, a bit a place in words of 32):
/// the first and last place of a word and the first of the next, and the rows that stand keep their
/// words. Turned red by a place read into another word or bit of the set (`place_bit`), a word's
/// places counted from another base, or a walk that clears no place it wrote before.
#[test]
fn a_walk_clears_the_places_it_wrote_across_the_words_of_its_set() {
    use crate::filter_verdicts::{FilterVerdicts, RowVerdict};
    let mut tables = of_build::<Calls>();
    let verdicts = FilterVerdicts::new();
    let rows = FILTER_ROWS.min(70);
    let filters: Vec<_> = (0..rows)
        .map(|_| {
            tables
                .declare_write_filter(Plane::Subscribers, "k", false)
                .unwrap()
                .handle
        })
        .collect();
    let held = |verdicts: &FilterVerdicts, tables: &Tables| {
        verdicts.publish(
            tables.kept_write_filter_rows(),
            true,
            |_| (),
            |_, _| RowVerdict {
                holds_back: true,
                ..RowVerdict::default()
            },
        );
    };
    held(&verdicts, &tables);
    assert!(
        filters
            .iter()
            .all(|filter| verdicts.holds_back(*filter) == Some(true)),
        "CONTROL: every row written"
    );
    let gone_at = [0, 31, 32, 63, 64, rows - 1];
    let (gone, kept): (Vec<WriteFilterHandle>, Vec<WriteFilterHandle>) = filters
        .iter()
        .copied()
        .partition(|filter| gone_at.contains(&filter.place()));
    assert_eq!(
        gone.len(),
        gone_at.iter().filter(|at| **at < rows).count(),
        "CONTROL: a row stood at each place let go of"
    );
    for filter in &gone {
        assert!(tables.undeclare_filter_alone(*filter).is_some());
    }
    held(&verdicts, &tables);
    for filter in &gone {
        assert_eq!(
            verdicts.holds_back(*filter),
            None,
            "the row let go of at place {} answers nothing",
            filter.place()
        );
    }
    for filter in &kept {
        assert_eq!(
            verdicts.holds_back(*filter),
            Some(true),
            "the row at place {} keeps its word",
            filter.place()
        );
    }
    for filter in &kept {
        assert!(tables.undeclare_filter_alone(*filter).is_some());
    }
    verdicts.publish(
        tables.kept_write_filter_rows(),
        true,
        |_| (),
        |_, _| RowVerdict::default(),
    );
    assert!(
        filters
            .iter()
            .all(|filter| verdicts.holds_back(*filter).is_none()),
        "no row is left"
    );
}

/// The tables' one-call walks visit what a walk through each table's lend visits, in slot order,
/// a row let go of left out: the entities (`SessionTables::entity_rows`) and the write filters
/// (`SessionTables::kept_write_filter_rows`). Turned red by either walking a table other than its
/// own, or reading a row let go of as standing.
#[test]
fn the_tables_one_call_walks_visit_what_their_lends_visit() {
    let mut tables = of_build::<Calls>();
    let gone = subscribe(&mut tables, "a", Locality::Any, 1);
    let kept = subscribe(&mut tables, "b", Locality::Any, 2);
    assert!(tables.undeclare_subscriber(gone.handle).is_some());
    let token = tables.declare_token("t", KeyForm::default()).unwrap();
    let walked: std::vec::Vec<u32> = tables.entity_rows().map(|(_, row)| row.id).collect();
    let lent: std::vec::Vec<u32> = tables.subscribers().iter().map(|(_, row)| row.id).collect();
    assert_eq!(walked, lent, "the walk its lend makes");
    assert_eq!(walked.len(), 2, "the row let go of is left out");
    assert!(walked.contains(&kept.id) && walked.contains(&token.id));

    let declare = |tables: &mut Tables, key: &str| {
        tables
            .declare_write_filter(Plane::Subscribers, key, false)
            .unwrap()
            .handle
    };
    let first = declare(&mut tables, "first");
    let second = declare(&mut tables, "second");
    assert!(tables.undeclare_filter_alone(first).is_some());
    let walked: std::vec::Vec<_> = tables
        .kept_write_filter_rows()
        .map(|(handle, row)| (handle, row.key().len()))
        .collect();
    let lent: std::vec::Vec<_> = tables
        .write_filters()
        .iter()
        .map(|(handle, row)| (handle, row.key().len()))
        .collect();
    assert_eq!(walked, lent, "the walk its lend makes");
    assert_eq!(walked, [(second, "second".len())]);
}

/// A reader on another thread that reads a row's verdict while the session lets the row go and
/// takes its slot again for rows that let everything through reads the row's own verdict or none,
/// never a later row's, and once it reads none it reads what the walk that let the row go was
/// published after, in every schedule and every store each read may take that the model checker
/// searches: the release of each word and the acquire of its read order them. The CONTROL is that
/// both the row's own verdict and none were read among the runs. Turned red by a word stored
/// before the facts it answers for, a word stored or read with no order, or a read that does not
/// compare the row's generation.
#[cfg(feature = "model")]
#[test]
fn a_verdict_read_while_its_rows_slot_is_taken_again_is_its_own_or_none() {
    use crate::filter_verdicts::{FilterVerdicts, RowVerdict};
    use std::sync::atomic::AtomicUsize as Seen;
    use std::sync::Arc;
    use wz_host_sync::atomic::{AtomicU32, Ordering};
    use wz_host_sync::{model, spawn_fn};

    let seen = Arc::new([Seen::new(0), Seen::new(0)]);
    let counted = Arc::clone(&seen);
    model::check(move || {
        let mut tables = of_build::<Calls>();
        tables.limit_to(&TableRows {
            publishers: 1,
            queriers: 0,
            matching_listeners: 0,
            key_listeners: 0,
            ..rows()
        });
        let verdicts = Arc::new(FilterVerdicts::new());
        let turns = Arc::new(AtomicU32::new(0));
        let first = tables
            .declare_write_filter(Plane::Subscribers, "held", false)
            .unwrap()
            .handle;
        verdicts.publish(
            tables.kept_write_filter_rows(),
            true,
            |_| (),
            |_, _| RowVerdict {
                holds_back: true,
                ..RowVerdict::default()
            },
        );
        let reader = {
            let (verdicts, turns, seen) = (
                Arc::clone(&verdicts),
                Arc::clone(&turns),
                Arc::clone(&counted),
            );
            spawn_fn(move || {
                for _ in 0..2 {
                    match verdicts.holds_back(first) {
                        Some(true) => {
                            seen[0].fetch_add(1, Ordering::Relaxed);
                        }
                        Some(false) => panic!("a later row's verdict was read through the first"),
                        None => {
                            assert!(
                                turns.load(Ordering::Relaxed) >= 1,
                                "the row read gone before the walk that let it go was published"
                            );
                            seen[1].fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            })
            .expect("a thread of the model")
        };
        let mut row = first;
        for turn in 1..=2u32 {
            assert!(tables.undeclare_filter_alone(row).is_some());
            row = tables
                .declare_write_filter(Plane::Subscribers, "open", false)
                .unwrap()
                .handle;
            turns.store(turn, Ordering::Relaxed);
            verdicts.publish(
                tables.kept_write_filter_rows(),
                true,
                |_| (),
                |_, _| RowVerdict::default(),
            );
        }
        reader.join();
        assert_eq!(verdicts.holds_back(first), None);
    });
    let [own, none] = &*seen;
    assert!(
        own.load(std::sync::atomic::Ordering::Relaxed) > 0,
        "CONTROL: a run read the row's own verdict"
    );
    assert!(
        none.load(std::sync::atomic::Ordering::Relaxed) > 0,
        "CONTROL: a run read the row gone"
    );
}

/// A put through a write filter reads its whole way in the row's word: held back whatever it
/// brings where the filter holds back; a bare put of a row that keeps no way, and a plain put a
/// subscriber of the session wants by a destination that admits the session, not plain; a plain
/// put that keeps to the peers, and a put by options, as they came; a row let go of answers
/// nothing. Turned red by a bit read for another (`FilterVerdicts::way`), a way's destination not
/// read (`way_bits`), or a put by options answered by the row's way. A build with no Push codec
/// keeps no plain way.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
#[test]
fn a_puts_way_is_read_off_its_filters_word() {
    use crate::filter_verdicts::{FilterVerdicts, PutBrings, PutWay, RowVerdict};
    use crate::publish_options::PlainPutParams;
    let mut tables = of_build::<Calls>();
    let verdicts = FilterVerdicts::new();
    let declare = |tables: &mut Tables, key: &str| {
        tables
            .declare_write_filter(Plane::Subscribers, key, false)
            .unwrap()
            .handle
    };
    let bare = declare(&mut tables, "bare");
    let to_peers = declare(&mut tables, "peers");
    let to_all = declare(&mut tables, "all");
    let way = |destination| PlainPutParams {
        destination,
        qos: None,
        send: crate::publish_options::SendAs {
            reliable: true,
            express: false,
            priority: crate::qos::Priority::DEFAULT,
        },
    };
    tables.keep_write_filter_plain(
        to_peers,
        Some(crate::publish_options::QosLevels::of_plain(&way(
            Locality::Remote,
        ))),
    );
    tables.keep_write_filter_plain(
        to_all,
        Some(crate::publish_options::QosLevels::of_plain(&way(
            Locality::Any,
        ))),
    );
    let publish = |tables: &Tables, holds_back: bool, wanted_here: bool| {
        verdicts.publish(
            tables.kept_write_filter_rows(),
            true,
            |_| (),
            |_, _| RowVerdict {
                holds_back,
                wanted_here,
                shut_own: holds_back,
                shut_peers: holds_back,
            },
        );
    };
    publish(&tables, false, false);
    assert_eq!(
        verdicts.way(bare, PutBrings::Nothing),
        Some(PutWay::NotPlain),
        "a bare put of a row that keeps no way"
    );
    assert_eq!(
        verdicts.way(bare, PutBrings::Facts(Locality::Any)),
        Some(PutWay::Goes),
        "CONTROL: a plain put that brings its facts"
    );
    assert_eq!(
        verdicts.way(bare, PutBrings::Options(Locality::Any)),
        Some(PutWay::Goes)
    );
    assert_eq!(
        verdicts.way(to_all, PutBrings::Nothing),
        Some(PutWay::Goes),
        "CONTROL: no subscriber of the session wants it"
    );
    publish(&tables, false, true);
    assert_eq!(
        verdicts.way(to_all, PutBrings::Nothing),
        Some(PutWay::NotPlain),
        "a way that admits the session, wanted there"
    );
    assert_eq!(
        verdicts.way(to_peers, PutBrings::Nothing),
        Some(PutWay::Goes),
        "a way that keeps to the peers"
    );
    assert_eq!(
        verdicts.way(to_peers, PutBrings::Facts(Locality::SessionLocal)),
        Some(PutWay::NotPlain),
        "facts that admit the session"
    );
    assert_eq!(
        verdicts.way(to_all, PutBrings::Options(Locality::Any)),
        Some(PutWay::Goes),
        "a put by options is the general publish's already"
    );
    publish(&tables, true, false);
    for brings in [
        PutBrings::Options(Locality::Any),
        PutBrings::Facts(Locality::Remote),
        PutBrings::Nothing,
    ] {
        assert_eq!(
            verdicts.way(to_all, brings),
            Some(PutWay::HeldBack),
            "{brings:?}"
        );
    }
    assert!(tables.undeclare_filter_alone(bare).is_some());
    publish(&tables, false, false);
    assert_eq!(
        verdicts.way(bare, PutBrings::Options(Locality::Any)),
        None,
        "a row let go of"
    );
}

/// A plain put of a write filter addressed to one node is plain where a subscriber of the session
/// wants its key too, as none is handed that node's writes; the CONTROL, one addressed to none, is
/// not. A put by options goes either way. Turned red by a verdict that counts the session's own
/// subscribers for an addressed row (`SessionTables::judge_filter`).
#[cfg(all(
    feature = "alloc",
    feature = "publish-statements",
    feature = "carries-local-subscriber"
))]
#[test]
fn a_plain_put_of_a_filter_addressed_to_one_node_is_plain_whoever_wants_its_key_here() {
    use crate::filter_verdicts::{FilterVerdicts, PutBrings, PutWay};
    let mut tables = of_build::<Calls>();
    let verdicts = FilterVerdicts::new();
    subscribe(&mut tables, "demo/one", Locality::Any, 7);
    let every = tables
        .declare_write_filter(Plane::Subscribers, "demo/one", false)
        .unwrap()
        .handle;
    let node = SessionZid::new(&[0xc7]).expect("a zid");
    let one = addressed(&mut tables, "demo/one", Locality::Remote, node);
    let judging = FilterJudging {
        judged: false,
        grouped: false,
        own_subscribers: true,
        own_queryables: false,
    };
    verdicts.publish(
        tables.kept_write_filter_rows(),
        true,
        |_| (),
        |row, _| tables.judge_filter(row, judging, None, &NoPeers),
    );
    for (filter, plain) in [(every, PutWay::NotPlain), (one, PutWay::Goes)] {
        assert_eq!(
            verdicts.way(filter, PutBrings::Facts(Locality::Any)),
            Some(plain)
        );
        assert_eq!(
            verdicts.way(filter, PutBrings::Options(Locality::Any)),
            Some(PutWay::Goes)
        );
    }
}

/// Every write filter undeclared, and while one stands every subscriber and queryable declared or
/// undeclared, moves the declared epoch once: a filter that counts the session's own entities reads
/// them anew after any of them. While none stands a subscriber and a queryable move nothing, as no
/// verdict is kept of them, and the filter declared next moves nothing either: it is judged for the
/// first that asks. A token and a liveliness subscriber, which no verdict reads, move neither it nor
/// the epoch a sample's match cache is read under, as they come and as they go. A refusal and an undeclaration
/// of a row already gone move nothing. The CONTROL of each kind that moves nothing is that its row
/// stands. Turned red by a kind a verdict reads whose declaration or undeclaration leaves the count
/// where it was while a filter stands, or moves it while none does
/// (`SessionTables::count_declared`), by a kind none reads that moves it
/// (`ListenerKind::judges_writes`), by a filter whose declaration moves it
/// (`SessionTables::write_row`), or by one undeclared without it (`undeclare_write_filter`).
#[test]
fn every_row_a_verdict_reads_moves_the_declared_epoch_once() {
    let mut tables = of_build::<Calls>();
    let mut filters = tables.filter_moves();
    tables.limit_to(&TableRows {
        subscribers: 1,
        ..rows()
    });
    let mut at = tables.declared_epoch();
    let mut moved = |tables: &Tables, what: &str, by: u64| {
        assert_eq!(tables.declared_epoch(), at.wrapping_add(by), "{what}");
        at = tables.declared_epoch();
    };
    let early = subscribe(&mut tables, "a", Locality::Any, 1);
    assert!(tables.undeclare_subscriber(early.handle).is_some());
    let early = tables
        .declare_queryable("q", Locality::Any, false, KeyForm::default(), 3)
        .unwrap();
    assert!(tables.undeclare_queryable(early.handle).is_some());
    moved(&tables, "each declared and gone while no filter stands", 0);
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "m", true)
        .unwrap()
        .handle;
    moved(&tables, "a write filter declared: none judged it yet", 0);
    filters.moved();
    assert_eq!(
        tables.filter_moves(),
        filters,
        "and moves the filters' count"
    );
    let subscriber = subscribe(&mut tables, "a", Locality::Any, 1);
    moved(&tables, "a subscriber declared", 1);
    assert!(tables
        .declare_subscriber("b", Locality::Any, KeyForm::default(), 2)
        .is_err());
    moved(&tables, "a refusal moves nothing", 0);
    let queryable = tables
        .declare_queryable("q", Locality::Any, false, KeyForm::default(), 3)
        .unwrap();
    moved(&tables, "a queryable declared", 1);
    assert!(tables.undeclare_subscriber(subscriber.handle).is_some());
    moved(&tables, "a subscriber undeclared", 1);
    assert!(tables.undeclare_queryable(queryable.handle).is_some());
    moved(&tables, "a queryable undeclared", 1);
    assert!(tables.undeclare_filter_alone(filter).is_some());
    moved(&tables, "a write filter undeclared", 1);
    filters.moved();
    let samples = crate::pubsub::LocalSubscribers::epoch(&*tables);
    let token = tables.declare_token("m", KeyForm::default()).unwrap();
    let live = tables
        .declare_liveliness_subscriber("m", false, KeyForm::default(), 4)
        .unwrap();
    assert_eq!(
        (
            tables.tokens().iter().count(),
            tables.liveliness_subscribers().iter().count()
        ),
        (1, 1),
        "CONTROL: both stand"
    );
    moved(&tables, "a token and a liveliness subscriber declared", 0);
    for row in [DeclaredRow::of(token.handle), DeclaredRow::of(live.handle)] {
        assert!(tables.undone(row, None, Going::Told, false).is_some());
    }
    moved(&tables, "both undeclared", 0);
    assert_eq!(
        crate::pubsub::LocalSubscribers::epoch(&*tables),
        samples,
        "no row a sample reaches came or went"
    );
    assert!(tables.undeclare_subscriber(subscriber.handle).is_none());
    assert!(tables.undeclare_filter_alone(filter).is_none());
    moved(&tables, "a row already gone moves nothing", 0);
    assert_eq!(
        tables.filter_moves(),
        filters,
        "the filters' count moves with the filters alone"
    );
}

/// A subscriber declared moves the subscribers' epoch; one refused, by a full table or by a key
/// the tables cannot keep once its slot was taken, declares nothing, moves no epoch, gives its
/// slot back and hands its callback back. Turned red by a refusal that leaves a row or its slot
/// taken, or a declaration that does not move the subscribers' epoch
/// (`SessionTables::write_row`).
#[test]
fn a_refused_subscriber_declares_nothing_and_gives_its_slot_back() {
    let mut tables = fixed_tables();
    tables.limit_to(&TableRows {
        subscribers: 1,
        ..rows()
    });
    let epoch =
        |tables: &SessionTables<Calls, Static>| crate::pubsub::LocalSubscribers::epoch(tables);
    let start = epoch(&tables);
    let long = "k".repeat(caps::MAX_KEYEXPR_BYTES + 1);
    let refused = tables
        .declare_subscriber(&long, Locality::Any, KeyForm::default(), 3)
        .unwrap_err();
    assert_eq!(
        (refused.why, handed(refused.callback)),
        (RegisterError::KeyexprTooLong, 3)
    );
    assert_eq!(tables.subscribers().len(), 0);
    assert_eq!(epoch(&tables), start, "nothing was declared");
    let declared = tables
        .declare_subscriber("a/b", Locality::Any, KeyForm::default(), 4)
        .expect("the slot is free again");
    assert_eq!(epoch(&tables), start.wrapping_add(1));
    assert_eq!(
        tables
            .subscribers()
            .get(declared.handle)
            .and_then(|row| row.callback().samples().copied()),
        Some(4)
    );
    let refused = tables
        .declare_subscriber("c", Locality::Any, KeyForm::default(), 5)
        .unwrap_err();
    assert_eq!(
        (refused.why, handed(refused.callback)),
        (RegisterError::TableFull, 5)
    );
    assert_eq!(epoch(&tables), start.wrapping_add(1));
}

#[cfg(feature = "keyexpr-wildcard-single")]
#[test]
fn a_sample_reaches_a_subscriber_whose_pattern_intersects_its_key() {
    let mut tables = of_build::<Calls>();
    subscribe(&mut tables, "a/*", Locality::Any, 1);
    assert_eq!(reached(&tables, "a/b", false), std::vec![1]);
    assert!(reached(&tables, "b/a", false).is_empty());
}

#[test]
fn queries_tokens_and_liveliness_reach_by_their_keys() {
    let mut tables = of_build::<Calls>();
    tables
        .declare_queryable("q", Locality::Remote, true, KeyForm::default(), 1)
        .unwrap();
    tables
        .declare_liveliness_subscriber("t", false, KeyForm::default(), 2)
        .unwrap();
    let token = tables.declare_token("t", KeyForm::default()).unwrap();
    let qbls: Vec<u32> = tables
        .queryables_for("q", false)
        .filter_map(|(_, row)| row.callback().queries().copied())
        .collect();
    assert_eq!(qbls, std::vec![1]);
    assert_eq!(tables.queryables_for("q", true).count(), 0);
    let live: Vec<u32> = tables
        .liveliness_subscribers_for("t")
        .map(|(_, row)| *row.callback())
        .collect();
    assert_eq!(live, std::vec![2]);
    let tokens: Vec<_> = tables.tokens_for("t").map(|(handle, _)| handle).collect();
    assert_eq!(tokens, std::vec![token.handle]);
    assert_eq!(tables.tokens_for("u").count(), 0);
}

/// A peer's declaration meets the tables' write filters of its own kind on a key it intersects: a
/// subscriber a publisher's filter and a queryable a querier's, never the other plane's, and a
/// token every filter, since what reads it is not one. The CONTROL is the tables before any
/// filter, which meet nothing. The keys are whole ones in every build; a build that reads
/// wildcards also meets a wild declaration with a filter's key and a declaration with a wild
/// filter's. Turned red by a match that reads another plane's filter, that reads the declaration's
/// key against no filter's (`SessionTables::write_filters_meet`), or that asks the
/// filter's own key again.
/// An entity's row answers whether its key meets another by what was read of the key as the entity was
/// declared: a key equal to it is met with neither text read again. CONTROL: the same key asked of the
/// text alone is read. Turned red by a row that asks with its text and not its facts
/// (`EntityKey::asked`).
#[test]
fn a_rows_key_is_asked_with_what_its_declaration_read_of_it() {
    use crate::keyexpr_match::keys_read;
    let mut tables = of_build::<Calls>();
    let of = tables.declare_token("demo/a", KeyForm::default()).unwrap();
    let key = tables.tokens().get(of.handle).expect("declared").key();
    let start = keys_read();
    assert!(key.asked().meets("demo/a"));
    assert!(!key.asked().meets("demo/b"));
    assert_eq!(keys_read(), start);
    assert!(AskedKey::new("demo/a").meets("demo/a"));
    assert_eq!(keys_read(), start + 1, "CONTROL");
}

/// What a filter asks the peers for: under its own Interest alone where one is named, of its plane's
/// kind, each key it meets, or its own key where the answer is aggregated; one that asks nothing asks
/// for none, nor does one that ended. Turned red by an aggregated filter that asks for every key it
/// meets, or by an id or a kind not read (`SessionTables::asks_peers_for`).
#[cfg(feature = "keyexpr-wildcard-single")]
#[test]
fn a_filter_asks_the_peers_for_what_its_interest_names() {
    use crate::declare::remote::DeclKind::{Queryable, Subscriber};
    use crate::link_restriction::FaceLink;
    let mut tables = of_build::<Calls>();
    let mut declare = |key, ask| {
        tables
            .declare_write_filter_as(Plane::Subscribers, key, false, ask, None)
            .unwrap()
            .handle
    };
    let plain = declare("demo/*", Some(false));
    let aggregated = declare("agg/*", Some(true));
    let quiet = declare("quiet/*", None);
    let id = |filter| tables.write_filters().get(filter).unwrap().named.spent();
    let ids = [plain, aggregated].map(|filter| id(filter).unwrap());
    let asks =
        |interest, kind, key| tables.asks_peers_for(interest, kind, key, FaceLink::UNNAMED, true);
    for interest in [None, Some(ids[0])] {
        assert!(asks(interest, Subscriber, "demo/a"));
        assert!(!asks(interest, Queryable, "demo/a"));
        assert!(!asks(interest, Subscriber, "other/a"));
    }
    assert!(asks(Some(ids[1]), Subscriber, "agg/*"));
    assert!(!asks(Some(ids[1]), Subscriber, "agg/a"));
    assert!(!asks(Some(ids[1]), Subscriber, "demo/a"));
    let apart = |key| tables.asks_peers_for(None, Subscriber, key, FaceLink::UNNAMED, false);
    assert!(apart("agg/a"), "of a peer that aggregates no answer");
    assert!(!apart("other/a"));
    assert!(!asks(None, Subscriber, "quiet/a"));
    assert!(ids.iter().all(|&id| tables.asks_under(id)));
    assert!(id(quiet).is_none_or(|id| !tables.asks_under(id)));
    let _ = tables.undone(DeclaredRow::of(plain), None, Going::Told, false);
    assert!(!tables.asks_under(ids[0]));
    assert!(!tables.asks_peers_for(None, Subscriber, "demo/a", FaceLink::UNNAMED, true));
}

#[test]
fn a_peers_declaration_meets_the_filters_of_its_kind_on_a_key_they_share() {
    use crate::declare::remote::DeclKind;
    let mut tables = of_build::<Calls>();
    assert!(
        !tables
            .write_filters_meet(DeclKind::Subscriber, "demo/a", None)
            .met(),
        "CONTROL: tables with no filter meet nothing"
    );
    tables
        .declare_write_filter(Plane::Subscribers, "demo/a", false)
        .unwrap();
    tables
        .declare_write_filter(
            Plane::Queryables {
                complete_required: false,
            },
            "q/a",
            false,
        )
        .unwrap();
    assert!(tables
        .write_filters_meet(DeclKind::Subscriber, "demo/a", None)
        .met());
    let start = crate::keyexpr_match::intersect_walks();
    assert!(tables
        .write_filters_meet(DeclKind::Subscriber, "demo/a", None)
        .met());
    assert_eq!(
        crate::keyexpr_match::intersect_walks(),
        start,
        "a second declaration on the filter's own key reads neither text"
    );
    assert!(!tables
        .write_filters_meet(DeclKind::Subscriber, "other/a", None)
        .met());
    assert!(
        !tables
            .write_filters_meet(DeclKind::Subscriber, "q/a", None)
            .met(),
        "a querier's filter meets no subscriber"
    );
    assert!(tables
        .write_filters_meet(DeclKind::Queryable, "q/a", None)
        .met());
    assert!(
        !tables
            .write_filters_meet(DeclKind::Queryable, "demo/a", None)
            .met(),
        "a publisher's filter meets no queryable"
    );
    assert!(tables
        .write_filters_meet(DeclKind::Token, "anything", None)
        .met());
    #[cfg(feature = "keyexpr-wildcard-double")]
    assert!(
        tables
            .write_filters_meet(DeclKind::Subscriber, "demo/**", None)
            .met(),
        "a wild declaration that intersects the filter's key meets it"
    );
    #[cfg(feature = "keyexpr-wildcard-single")]
    {
        assert!(tables
            .write_filters_meet(DeclKind::Queryable, "q/*", None)
            .met());
        tables
            .declare_write_filter(Plane::Subscribers, "wild/*", false)
            .unwrap();
        assert!(
            tables
                .write_filters_meet(DeclKind::Subscriber, "wild/a", None)
                .met(),
            "a declaration on a key a wild filter covers meets it"
        );
    }
}

/// Each write filter that asks opens an Interest of its own, a second one on the same kind and
/// key too, as zenoh-pico's `_z_write_filter_create` adds one for each filter; a listener on a
/// filter reads its filter's and opens none. Turned red by a search that hands the second filter
/// the first's Interest, or a Final held back while another filter on the key stands.
#[test]
fn each_filter_opens_an_interest_of_its_own_its_listeners_read() {
    let mut tables = of_build::<Calls>();
    let first = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap();
    let opened = first.interest.unwrap();
    let asked = asked_id(&tables, opened);
    let second = tables
        .declare_write_filter(Plane::Subscribers, "k", true)
        .unwrap();
    let again = second
        .interest
        .expect("a second filter on the same kind and key asks apart");
    let again_id = asked_id(&tables, again);
    assert_ne!(again_id, asked);
    assert_ne!(again, opened);
    let listener = tables.declare_matching_listener(first.handle, 9).unwrap();
    // Another kind on the same key asks apart too.
    let querier = tables
        .declare_write_filter(
            Plane::Queryables {
                complete_required: false,
            },
            "k",
            false,
        )
        .unwrap();
    assert!(querier.interest.is_some_and(|new| {
        let new = asked_id(&tables, new);
        new != asked && new != again_id
    }));
    assert_eq!(held_interests(&tables), 3, "the listener opened none");
    assert_eq!(
        opened, first.handle,
        "the Interest is told from its filter's row"
    );
    let interest = tables
        .filter_interest(tables.write_filters().get(first.handle).unwrap())
        .unwrap();
    assert_eq!(
        (interest.id, interest.key, interest.kind),
        (asked, "k", InterestKind::Subscribers),
        "the filter holds the Interest it opened"
    );
    assert_eq!(
        tables.matching_listeners().get(listener).unwrap().filter(),
        first.handle,
        "a listener is its filter's callback"
    );
    // Each filter's Final goes with it; the listener goes with its filter.
    let mut gone = Vec::new();
    assert_eq!(
        tables
            .undeclare_write_filter(first.handle, |handle, removal| gone.push((handle, removal)))
            .unwrap()
            .interest_final,
        Some(asked)
    );
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0].0, listener);
    assert_eq!(gone[0].1, Some(9));
    assert!(tables.matching_listeners().get(listener).is_none());
    assert_eq!(
        tables
            .undeclare_write_filter(second.handle, |_, _| unreachable!("no listener on it"))
            .unwrap()
            .interest_final,
        Some(again_id)
    );
    assert_eq!(held_interests(&tables), 1);
}

#[test]
fn a_listener_on_no_filter_is_refused_with_its_callback() {
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    let _ = tables.undeclare_write_filter(filter, |_, _| {});
    let refused = tables.declare_matching_listener(filter, 5).unwrap_err();
    assert_eq!(refused.why, RegisterError::OwnerGone);
    assert_eq!(handed(refused.callback), 5);
}

#[test]
fn a_filter_undeclared_while_its_listener_is_called_leaves_it_to_the_last_call() {
    let mut tables = latched_tables();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    let listener = tables
        .declare_matching_listener(filter, latched(4))
        .unwrap();
    let call = begun(&tables, listener).unwrap();
    let mut gone = Vec::new();
    let _ = tables.undeclare_write_filter(filter, |handle, row| gone.push((handle, row.is_none())));
    assert_eq!(gone, [(listener, true)], "its row stays for the call out");
    assert!(begun(&tables, listener).is_none());
    assert!(ended(call));
    assert!(released(&mut tables, listener));
}

#[test]
fn a_full_listener_table_refuses_and_hands_the_callback_back() {
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        matching_listeners: 0,
        ..rows()
    });
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    let refused = tables.declare_matching_listener(filter, 4).unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    assert_eq!(handed(refused.callback), 4);
    assert_eq!(held_interests(&tables), 1, "the filter's alone");
}

#[test]
fn a_write_filter_keeps_the_peers_answer_until_their_tables_change() {
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    let peers = Peers::default();
    assert_eq!(tables.write_filter_open(filter, &peers), Some(false));
    assert_eq!(peers.asked.get(), 1);
    // A peer declares, but the count has not moved: the kept answer stands, and nobody is asked.
    peers.declares.set(true);
    assert_eq!(tables.write_filter_open(filter, &peers), Some(false));
    assert_eq!(peers.asked.get(), 1);
    peers.written.set(1);
    assert_eq!(tables.write_filter_open(filter, &peers), Some(true));
    assert_eq!(peers.asked.get(), 2);
    let _ = tables.undeclare_write_filter(filter, |_, _| {});
    assert_eq!(tables.write_filter_open(filter, &peers), None);
}

/// The session's own subscribers count for a filter that asks, where their origin admits them and
/// the build carries the session's own delivery to its subscribers (`carries-local-subscriber`);
/// a build without it counts none of them, whatever the filter asked. Turned red by a filter that
/// counts them where it did not ask, where their origin refuses, or in a build that does not carry
/// them (`CountsOwn`).
#[test]
fn the_sessions_own_subscribers_count_only_where_the_filter_asks_and_their_origin_admits() {
    let carried = cfg!(feature = "carries-local-subscriber");
    let mut tables = of_build::<Calls>();
    let counting = tables
        .declare_write_filter(Plane::Subscribers, "k", true)
        .unwrap()
        .handle;
    let blind = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    assert_eq!(
        tables.write_filters().get(counting).unwrap().count_local(),
        carried,
        "the row keeps what it asked where the build carries it"
    );
    assert!(!tables.write_filters().get(blind).unwrap().count_local());
    let remote_only = subscribe(&mut tables, "k", Locality::Remote, 1);
    assert_eq!(tables.write_filter_open(counting, &NoPeers), Some(false));
    let _ = tables.undeclare_subscriber(remote_only.handle);
    subscribe(&mut tables, "k", Locality::Any, 2);
    assert_eq!(tables.write_filter_open(counting, &NoPeers), Some(carried));
    assert_eq!(tables.write_filter_open(blind, &NoPeers), Some(false));
}

/// A change of a filter's reach (`SessionTables::reach_write_filter`) moves what its answer counts as a
/// declaration with that reach would: a filter that counted the peers alone and is changed to the
/// session's own alone is shut by the peers and opened by the session's own subscriber where the
/// build carries it, and changed back is opened by the peers again. The plain way, worked out from
/// the reach before, is let go of. A filter the tables do not hold is refused. CONTROL: the answer
/// before the change. Turned red by a change that leaves `count_peers` or `count_local` as they
/// were, or keeps the plain way.
#[test]
fn a_filters_reach_changed_moves_what_its_answer_counts() {
    let carried = cfg!(feature = "carries-local-subscriber");
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    subscribe(&mut tables, "k", Locality::Any, 1);
    let peers = Peers::default();
    peers.declares.set(true);
    assert_eq!(
        tables.write_filter_open(filter, &peers),
        Some(true),
        "CONTROL: the peers open it"
    );
    // A build with no Push codec keeps no plain way to let go of.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    {
        let way = crate::publish_options::PlainPutParams {
            destination: Locality::Remote,
            qos: None,
            send: crate::publish_options::SendAs {
                reliable: true,
                express: false,
                priority: crate::qos::Priority::DEFAULT,
            },
        };
        tables.keep_write_filter_plain(
            filter,
            Some(crate::publish_options::QosLevels::of_plain(&way)),
        );
        assert!(tables
            .write_filters()
            .get(filter)
            .unwrap()
            .plain()
            .is_some());
    }
    assert!(tables.reach_write_filter(filter, true, false));
    let row = tables.write_filters().get(filter).unwrap();
    assert_eq!(row.count_local(), carried);
    assert_eq!(row.counts_peers(), !WRITE_FILTERS_KEEP_PEERS);
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    assert!(
        row.plain().is_none(),
        "the way of the reach before is let go of"
    );
    peers.written.set(1);
    assert_eq!(
        tables.write_filter_open(filter, &peers),
        Some(carried || !WRITE_FILTERS_KEEP_PEERS),
        "the session's own subscriber opens it where carried, the peers no more"
    );
    assert!(tables.reach_write_filter(filter, false, true));
    peers.written.set(2);
    assert_eq!(tables.write_filter_open(filter, &peers), Some(true));
    assert!(!tables.write_filters().get(filter).unwrap().count_local());
    let _ = tables.undeclare_write_filter(filter, |_, _| {});
    assert!(
        !tables.reach_write_filter(filter, true, true),
        "a filter gone"
    );
}

/// Each half of a filter's reach is answered apart, whatever reach the row keeps
/// (`SessionTables::write_filter_row_answer`): the peers' answer by what they declare, the
/// session's own by its subscribers where the session delivers to them; a row addressed to one node
/// is opened by no subscriber of the session. A write that states its own reach is judged by the
/// word's halves (`FilterVerdicts::way`): one that may reach the session's own alone goes where
/// that half is open though the row's own reach is held back, one that may reach the peers alone
/// is held back where theirs is shut. Turned red by a reach read off the row's counts, or a way
/// that judges a stated reach by the row's verdict.
#[test]
fn a_write_that_states_its_reach_is_judged_by_that_reach_alone() {
    use crate::filter_verdicts::{FilterVerdicts, PutBrings, PutWay, RowVerdict};
    let carried = cfg!(feature = "carries-local-subscriber");
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    subscribe(&mut tables, "k", Locality::Any, 1);
    let peers = Peers::default();
    let row = tables.write_filters().get(filter).unwrap();
    let on_the_key = tables.local_declares(Plane::Subscribers, "k");
    let answer = tables.write_filter_row_answer(row, &peers, on_the_key);
    assert_eq!(
        answer.own, carried,
        "the row asked none, the half is read all the same"
    );
    assert!(!answer.peers);
    assert!(!answer.by_row, "the row counts the peers alone");
    assert_eq!(
        Some(answer.by_row),
        tables.write_filter_open(filter, &peers),
        "the row's answer is the one the filter gives"
    );
    assert!(
        !tables.write_filter_row_answer(row, &peers, false).own,
        "not delivered here"
    );
    let verdicts = FilterVerdicts::new();
    verdicts.publish(
        tables.kept_write_filter_rows(),
        true,
        |_| (),
        |_, _| RowVerdict {
            holds_back: true,
            shut_own: false,
            shut_peers: true,
            ..RowVerdict::default()
        },
    );
    assert_eq!(
        verdicts.way(filter, PutBrings::Options(Locality::SessionLocal)),
        Some(PutWay::Goes)
    );
    assert_eq!(
        verdicts.way(filter, PutBrings::Options(Locality::Remote)),
        Some(PutWay::HeldBack),
        "the peers' half is shut"
    );
    assert_eq!(
        verdicts.way(filter, PutBrings::Facts(Locality::Any)),
        Some(PutWay::Goes),
        "plain facts open by the session's own half"
    );
    assert_eq!(
        verdicts.way(filter, PutBrings::Nothing),
        Some(PutWay::HeldBack),
        "a bare put is judged by the row's reach"
    );
    verdicts.publish(
        tables.kept_write_filter_rows(),
        true,
        |_| (),
        |_, _| RowVerdict {
            shut_own: true,
            shut_peers: false,
            ..RowVerdict::default()
        },
    );
    assert_eq!(
        verdicts.way(filter, PutBrings::Options(Locality::SessionLocal)),
        Some(if WRITE_FILTERS_KEEP_PEERS {
            PutWay::HeldBack
        } else {
            PutWay::Goes
        }),
        "a build whose rows keep no column for the peers counts them for every write"
    );
    #[cfg(feature = "publish-statements")]
    {
        let node = SessionZid::new(&[0xc7]).expect("a zid");
        let filter = addressed(&mut tables, "k", Locality::Remote, node);
        let row = tables.write_filters().get(filter).unwrap();
        assert!(
            !tables.write_filter_row_answer(row, &peers, true).own,
            "a write to one node reaches no subscriber of the session"
        );
    }
}

/// Every matching listener is declared by the one declaration, by where it listens: one on a
/// filter asks nothing of its own, one on a key that counts the peers opens an Interest of its
/// own, and one on a key that counts the session's own entities alone asks nothing; a build that
/// keeps no filter of a listener on a key refuses one there as a full table, its callback left in
/// the caller's place. Turned red by a key's listener taken as a filter's or the other way
/// (`SessionTables::declare_matching`).
#[test]
fn a_matching_listener_is_declared_by_where_it_listens() {
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    let on_filter = tables
        .declare_matching(MatchingOn::Filter(filter), 1, &mut None)
        .expect("room for a listener");
    assert_eq!(
        on_filter.interest, None,
        "a filter's listener asks nothing of its own"
    );
    let on_key = |peers| MatchingOn::Key {
        plane: Plane::Subscribers,
        key: "m",
        count_local: false,
        peers,
    };
    #[cfg(feature = "key-matching-listener")]
    {
        let asking = tables
            .declare_matching(on_key(true), 2, &mut None)
            .expect("room for a key's listener");
        assert!(
            asking.interest.is_some(),
            "one that counts the peers asks them"
        );
        let local = tables
            .declare_matching(on_key(false), 3, &mut None)
            .expect("room for a local listener");
        assert_eq!(
            local.interest, None,
            "one that counts the session alone asks nothing"
        );
    }
    #[cfg(not(feature = "key-matching-listener"))]
    {
        let mut left = None;
        let refused = tables
            .declare_matching(on_key(true), 2, &mut left)
            .map(|_| ())
            .expect_err("no filter of a key's listener");
        assert_eq!(refused, RegisterError::TableFull);
        assert!(
            matches!(left, Some(TakenRow::Matching(2))),
            "its callback is left in the caller's place"
        );
    }
}

/// The listeners declared on one matching filter are one Interest, each told what it counts, and all
/// go with it, whichever was declared first. Turned red by a filter that goes and leaves a listener
/// of its own standing, or by a second listener that takes the first's place.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_matching_filter_takes_every_listener_on_it() {
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_matching_filter(Plane::Subscribers, "m", false, true)
        .expect("room for a matching filter");
    assert_eq!(filter.interest, Some(filter.handle), "it asks the peers");
    for callback in [3, 4] {
        let on = tables
            .declare_matching(MatchingOn::Filter(filter.handle), callback, &mut None)
            .expect("room for a listener");
        assert_eq!(on.interest, None, "its listeners ask nothing more");
    }
    let mut gone = Vec::new();
    let ended = tables.undeclare_write_filter(filter.handle, |_, taken| gone.push(taken));
    assert!(ended.is_some_and(|ended| ended.interest_final.is_some()));
    gone.sort();
    assert_eq!(gone, [Some(3), Some(4)]);
    assert!(tables.matching_listeners().iter().next().is_none());
}

/// A write filter declared to count no peer, an entity's that sends to its own session alone, is
/// opened by nothing the peers declared and asks them nothing, on either plane, and its listener
/// is told of none; the session's own entity opens it where the build delivers to the entities of
/// its plane. In a build whose rows keep no column for it ([`WRITE_FILTERS_KEEP_PEERS`]) it counts
/// the peers as every filter does. CONTROL: the filter beside it that counts the peers is opened by
/// them. Turned red by a row that drops `count_peers` (`put_filter`), or an answer that reads the
/// peers whatever the row says (`write_filter_row_open`).
#[test]
fn a_filter_that_counts_no_peer_is_opened_by_the_sessions_own_alone() {
    let planes = [
        Plane::Subscribers,
        Plane::Queryables {
            complete_required: false,
        },
    ];
    for plane in planes {
        let mut tables = of_build::<Calls>();
        let filter = |count_peers| EntityAsk::WriteFilter {
            plane,
            count_local: true,
            count_peers,
            ask: Some(false),
            schema: None,
        };
        let own: WriteFilterHandle = tables
            .declare_entity("k", KeyForm::default(), filter(false))
            .unwrap()
            .row
            .handle()
            .unwrap();
        let any: WriteFilterHandle = tables
            .declare_entity("k", KeyForm::default(), filter(true))
            .unwrap()
            .row
            .handle()
            .unwrap();
        assert_eq!(
            tables.write_filters().get(own).unwrap().counts_peers(),
            !WRITE_FILTERS_KEEP_PEERS,
            "{plane:?}"
        );
        tables.declare_matching_listener(own, 3).unwrap();
        let peers = Peers::default();
        peers.declares.set(true);
        assert_eq!(
            tables.write_filter_open(any, &peers),
            Some(true),
            "CONTROL: {plane:?}: a filter that counts the peers is opened by them"
        );
        let asked = peers.asked.get();
        assert_eq!(
            tables.write_filter_open(own, &peers),
            Some(!WRITE_FILTERS_KEEP_PEERS),
            "{plane:?}"
        );
        if WRITE_FILTERS_KEEP_PEERS {
            assert_eq!(peers.asked.get(), asked, "{plane:?}: no peer is asked");
            assert_eq!(
                tables.next_matching_change(&mut 0, &peers),
                None,
                "{plane:?}: its listener is told of none"
            );
        }
        match plane {
            Plane::Subscribers => {
                subscribe(&mut tables, "k", Locality::Any, 1);
            }
            Plane::Queryables { .. } => {
                tables
                    .declare_queryable("k", Locality::Any, false, KeyForm::default(), 2)
                    .unwrap();
            }
        }
        // The session's own entity counts where the build delivers to the entities of its plane.
        let carried = match plane {
            Plane::Subscribers => cfg!(feature = "carries-local-subscriber"),
            Plane::Queryables { .. } => cfg!(feature = "carries-local-queryable"),
        };
        assert_eq!(
            tables.write_filter_open(own, &peers),
            Some(carried || !WRITE_FILTERS_KEEP_PEERS),
            "{plane:?}: the session's own entity opens it"
        );
    }
}

/// Where the build carries the session's own delivery to its queryables
/// (`carries-local-queryable`), one counts, and only a complete one where completeness is
/// required; a build without it counts none of them. Turned red by a partial queryable counted
/// where completeness is required, or by one counted in a build that does not carry them.
#[test]
fn only_a_complete_queryable_counts_where_completeness_is_required() {
    let carried = cfg!(feature = "carries-local-queryable");
    let mut tables = of_build::<Calls>();
    let complete = Plane::Queryables {
        complete_required: true,
    };
    let any = Plane::Queryables {
        complete_required: false,
    };
    let partial = tables
        .declare_queryable("k", Locality::Any, false, KeyForm::default(), 1)
        .unwrap();
    assert_eq!(tables.matches(any, "k", true, &NoPeers), carried);
    assert!(!tables.matches(complete, "k", true, &NoPeers));
    let _ = tables.undeclare_queryable(partial.handle);
    tables
        .declare_queryable("k", Locality::Any, true, KeyForm::default(), 2)
        .unwrap();
    assert_eq!(tables.matches(complete, "k", true, &NoPeers), carried);
    assert!(!tables.matches(complete, "k", false, &NoPeers));
}

/// A listener is told each change of its filter's status once: the session's own subscriber's,
/// where the build carries the session's own delivery to its subscribers
/// (`carries-local-subscriber`), and a peer's in every build. Turned red by a change told twice,
/// or by the session's own subscriber told in a build that does not carry it.
#[test]
fn a_matching_listener_is_told_each_change_once() {
    let carried = cfg!(feature = "carries-local-subscriber");
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", true)
        .unwrap()
        .handle;
    let mut cursor = 0;
    assert_eq!(
        tables.next_matching_change(&mut cursor, &NoPeers),
        None,
        "a filter no listener is declared on is not read"
    );
    tables.declare_matching_listener(filter, 3).unwrap();
    let mut cursor = 0;
    assert_eq!(tables.next_matching_change(&mut cursor, &NoPeers), None);
    let sub = subscribe(&mut tables, "k", Locality::Any, 1);
    let mut cursor = 0;
    assert_eq!(
        tables.next_matching_change(&mut cursor, &NoPeers),
        carried.then_some((filter, true))
    );
    assert_eq!(tables.next_matching_change(&mut cursor, &NoPeers), None);
    let mut cursor = 0;
    assert_eq!(tables.next_matching_change(&mut cursor, &NoPeers), None);
    assert_eq!(
        tables.write_filters().get(filter).unwrap().matching(),
        carried
    );
    let _ = tables.undeclare_subscriber(sub.handle);
    let mut cursor = 0;
    assert_eq!(
        tables.next_matching_change(&mut cursor, &NoPeers),
        carried.then_some((filter, false))
    );
    // A peer's declaration counts too, read once the peers' tables moved.
    let peers = Peers::default();
    peers.declares.set(true);
    peers.written.set(1);
    let mut cursor = 0;
    assert_eq!(
        tables.next_matching_change(&mut cursor, &peers),
        Some((filter, true))
    );
}

/// The status of the one filter a listener is declared on is read by the listener's own handle, the
/// new one recorded as owed; another filter's change is left for its own reading, and a listener
/// undeclared reads none. The change is told of where another listener of the filter is owed it: a
/// lone one's is its own to begin. Turned red by a reading that walks to another filter's row, that
/// records nothing, or that tells of a lone listener's change.
#[test]
fn a_listeners_own_filter_is_read_by_its_handle() {
    let mut tables = of_build::<Calls>();
    let mut filter = || {
        tables
            .declare_write_filter(Plane::Subscribers, "k", false)
            .unwrap()
            .handle
    };
    let (one, other) = (filter(), filter());
    let listener = tables.declare_matching_listener(one, 3).unwrap();
    tables.declare_matching_listener(other, 4).unwrap();
    let peers = Peers::default();
    assert!(!tables.read_listened(listener, &peers), "nothing declared");
    peers.declares.set(true);
    peers.written.set(1);
    assert!(!tables.read_listened(listener, &peers), "its own to begin");
    let matching = |tables: &Tables, filter| tables.write_filters().get(filter).unwrap().matching();
    assert_eq!(
        (matching(&tables, one), matching(&tables, other)),
        (true, false)
    );
    tables.declare_matching_listener(one, 5).unwrap();
    peers.declares.set(false);
    peers.written.set(2);
    assert!(
        tables.read_listened(listener, &peers),
        "another is owed it too"
    );
    assert!(!tables.read_listened(listener, &peers), "read once");
    let _ = tables.undeclare_matching_listener(listener);
    peers.declares.set(true);
    peers.written.set(3);
    assert!(!tables.read_listened(listener, &peers), "undeclared");
}

/// A listener's verdict is read and recorded through a shared borrow of the tables, so an engine
/// reads it beside what its peers declared, both borrowed from one owner. Turned red by a read that
/// needs the tables to write, or that records no verdict.
#[test]
fn a_matching_verdict_is_recorded_through_shared_tables() {
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    tables.declare_matching_listener(filter, 3).unwrap();
    let peers = Peers::default();
    peers.declares.set(true);
    let shared: &Tables = &tables;
    let mut cursor = 0;
    assert_eq!(
        shared.next_matching_change(&mut cursor, &peers),
        Some((filter, true))
    );
    assert!(shared.write_filters().get(filter).unwrap().matching());
    let mut cursor = 0;
    assert_eq!(
        shared.next_matching_change(&mut cursor, &peers),
        None,
        "told once"
    );
}

/// A listener's callback is handed each verdict it is owed once, is owed nothing for a change
/// undone before it was handed, and stays owed while a call of it runs, so two calls of one
/// listener never overlap. Its verdict is taken by the one pin of the one table of entities, one
/// listener a pin, and a pin that leaves none owed says so. Turned red by a pin that hands a
/// verdict twice (`PinReach::reaches` recording no `told`), that hands a change undone before it
/// was handed, that begins a call beside one that runs, or that leaves that call untold of it
/// (`SessionTables::owed_status` asking no `leave`).
#[test]
fn a_listeners_callback_is_owed_its_verdict_until_it_takes_it() {
    let mut tables = latched_tables();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    let listener = tables
        .declare_matching_listener(filter, latched(3))
        .unwrap();
    let owed = |tables: &mut LatchedTables| {
        let mut matching = false;
        let mut calls = BoundedVec::<_, 8, Static>::new_static();
        let reach = PinReach::Verdict {
            now: &mut matching,
            taken: false,
            more: false,
        };
        let whole = tables.pin(reach, &mut calls, |callback| callback.begin());
        assert!(
            calls
                .iter()
                .all(|call| kind_of(call) == ListenerKind::Matching),
            "a verdict pins a matching listener alone"
        );
        let taken = numbers(&calls);
        assert!(whole, "no other listener is owed");
        assert!(!end_all(&mut calls), "a standing row is not let go");
        taken.first().map(|&number| (matching, number))
    };
    assert_eq!(owed(&mut tables), None, "nothing moved");
    let peers = Peers::default();
    peers.declares.set(true);
    assert_eq!(
        tables.next_matching_change(&mut 0, &peers),
        Some((filter, true))
    );
    let running = begun(&tables, listener).unwrap();
    assert_eq!(owed(&mut tables), None, "a call of it runs");
    // SAFETY: the row stands where the call was begun on it, and the call is ended once.
    let end = unsafe { running.finish() };
    assert_eq!(end, crate::row_callback::Finish::Again, "left to its call");
    assert_eq!(
        owed(&mut tables),
        Some((true, 3)),
        "still owed once its call ended"
    );
    assert_eq!(owed(&mut tables), None, "handed once");
    peers.declares.set(false);
    peers.written.set(1);
    assert_eq!(
        tables.next_matching_change(&mut 0, &peers),
        Some((filter, false))
    );
    peers.declares.set(true);
    peers.written.set(2);
    assert_eq!(
        tables.next_matching_change(&mut 0, &peers),
        Some((filter, true))
    );
    assert_eq!(
        owed(&mut tables),
        None,
        "a change undone before it was handed owes nothing"
    );
}

/// The hold that declares a matching listener begins the call it is owed on its own row, told the
/// status read there and recorded as told, so no pin after it finds the listener owed; one whose
/// filter has no match is owed none, and one undeclared begins none. The CONTROL is the pin of the
/// first listener, owed by the same change. Turned red by a begin that records nothing as told
/// (`SessionTables::begin_owed`), or one that begins a call of a listener owed nothing.
#[test]
fn a_listener_declared_on_a_matching_filter_begins_its_own_first_call() {
    let mut tables = latched_tables();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    let first = tables
        .declare_matching_listener(filter, latched(3))
        .unwrap();
    let peers = Peers::default();
    assert!(!tables.read_listened(first, &peers));
    assert!(tables.begin_owed(first).is_none(), "nothing declared");
    peers.declares.set(true);
    peers.written.set(1);
    let second = tables
        .declare_matching_listener(filter, latched(4))
        .unwrap();
    assert!(tables.read_listened(second, &peers), "the status moved");
    let (call, matching) = tables.begin_owed(second).expect("owed its first call");
    assert_eq!((call.call(), matching), (4, true));
    assert!(!ended(call), "a standing row is not let go");
    assert!(tables.begin_owed(second).is_none(), "told once");
    let pinned = |tables: &mut LatchedTables| {
        let mut calls = BoundedVec::<_, 8, Static>::new_static();
        let reach = PinReach::Verdict {
            now: &mut false,
            taken: false,
            more: false,
        };
        tables.pin(reach, &mut calls, |callback| callback.begin());
        let taken = numbers(&calls);
        end_all(&mut calls);
        taken
    };
    assert_eq!(pinned(&mut tables), [3], "CONTROL: the first is owed it");
    assert_eq!(pinned(&mut tables), [0_u32; 0], "the second was told");
    let _ = tables.undeclare_matching_listener(second);
    assert!(tables.begin_owed(second).is_none(), "undeclared");
}

/// A verdict's pin takes the first listener owed and says whether another is owed after it, so the
/// last listener's pin is the walk's last. The CONTROL is a listener of another filter, which moved
/// nothing. Turned red by a pin that ends the walk at its first listener, or one that asks for a
/// walk that finds none.
#[test]
fn a_verdicts_pin_says_whether_another_listener_is_owed() {
    let mut tables = latched_tables();
    let mut filter = |key| {
        tables
            .declare_write_filter(Plane::Subscribers, key, false)
            .unwrap()
            .handle
    };
    let (moves, stands) = (filter("k"), filter("other"));
    for (filter, number) in [(moves, 3), (stands, 4), (moves, 5), (stands, 6)] {
        tables
            .declare_matching_listener(filter, latched(number))
            .unwrap();
    }
    let peers = Peers::default();
    peers.declares.set(true);
    assert_eq!(
        tables.next_matching_change(&mut 0, &peers),
        Some((moves, true)),
        "the other filter is not read"
    );
    let mut pinned = || {
        let mut calls = BoundedVec::<_, 8, Static>::new_static();
        let reach = PinReach::Verdict {
            now: &mut false,
            taken: false,
            more: false,
        };
        let whole = tables.pin(reach, &mut calls, |callback| callback.begin());
        let taken = numbers(&calls);
        end_all(&mut calls);
        (taken, whole)
    };
    assert_eq!(pinned(), (std::vec![3], false));
    assert_eq!(pinned(), (std::vec![5], true));
    assert_eq!(pinned(), (Vec::new(), true), "CONTROL: none is owed");
}

/// A get whose deadline its issue took is timed out by no sweep until it is given one back, which may
/// have passed, and is walked for then; one that ended meanwhile takes none, and neither lends one.
#[test]
fn a_get_whose_deadline_is_taken_is_swept_once_it_has_it_back() {
    use crate::get_legs::LegOwes;
    let mut tables = of_build::<Calls>();
    let ask = PendingGetAsk {
        kind: GetKind::Query,
        accept: ReplyAcceptance::Matching("k"),
        mode: ConsolidationMode::Latest,
        deadline: 100,
    };
    let get = tables.begin_get(ask, 7).unwrap().handle;
    assert!(tables.owe_leg(get, 0, LegOwes::Final));
    assert_eq!(tables.take_deadline(get), Some(100));
    tables.time_out_gets(200);
    let fate = |tables: &SessionTables<_, _>| tables.kept_pending_get(get).map(GetRow::fate);
    assert_eq!(fate(&tables), Some(GetFate::Standing));
    assert_eq!(tables.next_get_deadline(), None);
    assert!(tables.give_deadline(get, 100));
    assert_eq!(tables.next_get_deadline(), Some(100));
    tables.time_out_gets(200);
    assert_eq!(fate(&tables), Some(GetFate::TimedOut));
    assert_eq!(tables.take_deadline(get), None);
    assert!(!tables.give_deadline(get, 300), "an ended get stays ended");
}

#[test]
fn a_get_is_found_by_its_request_and_ended_by_its_last_leg_or_its_deadline() {
    use crate::get_legs::LegOwes;
    let mut tables = of_build::<Calls>();
    let first = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Matching("k"),
                mode: ConsolidationMode::Latest,
                deadline: 100,
            },
            7,
        )
        .unwrap();
    assert!(tables.owe_leg(first.handle, 0, LegOwes::Final));
    assert!(tables.owe_leg(first.handle, 1, LegOwes::Final));
    let second = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 50,
            },
            8,
        )
        .unwrap();
    assert_ne!(first.request(), second.request());
    let (found, row) = tables.pending_get(first.request()).unwrap();
    assert_eq!(found, first.handle);
    assert_eq!(
        (
            row.gate(),
            row.mode(),
            owed_finals(row.owed()),
            row.deadline(),
            row.fate()
        ),
        (
            Some("k"),
            ConsolidationMode::Latest,
            2,
            100,
            GetFate::Standing
        )
    );
    assert_eq!(
        tables
            .pending_get(second.request())
            .map(|(_, row)| row.gate()),
        Some(None),
        "a get that takes any key keeps none"
    );
    assert_eq!(tables.next_get_deadline(), Some(50));
    assert!(tables.time_out_get(second.handle));
    assert!(
        !tables.time_out_get(second.handle),
        "an ended get times out once"
    );
    assert_eq!(
        tables.next_get_deadline(),
        Some(50),
        "a get that stopped standing leaves the due time a lower bound"
    );
    let end = |tables: &Tables, get| tables.kept_pending_get(get).map(|row| row.fate());
    tables.time_out_gets(60);
    assert_eq!(
        end(&tables, first.handle),
        Some(GetFate::Standing),
        "a get not yet due stands"
    );
    assert_eq!(
        tables.next_get_deadline(),
        Some(100),
        "the walk that finds the due passed moves it past the get that stopped standing"
    );
    assert_eq!(tables.answer_leg(first.handle, 0), Some(LegEnded::Owed));
    assert_eq!(tables.answer_leg(first.handle, 1), Some(LegEnded::Over));
    tables.time_out_gets(200);
    assert_eq!(
        end(&tables, first.handle),
        Some(GetFate::Answered),
        "a get its answer ended is not timed out"
    );
    assert_eq!(tables.next_get_deadline(), None, "no get stands");
    assert_eq!(
        tables.settle_get_issue(first.handle, &[], None),
        None,
        "an ended get has no leg"
    );
    assert!(
        !tables.owe_leg(first.handle, 2, LegOwes::Final),
        "nor takes one"
    );
    let claim = tables.take_ended_gets().expect("two gets ended");
    let ends = claimed(&tables, claim);
    assert_eq!(ends.len(), 2, "each ended get is found once");
    assert!(ends.contains(&(first.handle, GetFate::Answered)));
    assert!(ends.contains(&(second.handle, GetFate::TimedOut)));
    match tables.cancel_get(first.handle, |_| {}) {
        Some(Removal::Taken(row)) => assert_eq!(row.into_callback().into_callback(), 7),
        _ => panic!("a get no call runs on is handed back at once"),
    }
    assert!(tables.pending_get(first.request()).is_none());
}

/// The bytes of a payload its reply lends in one slice, read in a build with no `alloc` too.
fn flat_bytes(payload: &crate::byte_run::ReplyRun<'_>) -> Vec<u8> {
    payload.flat().expect("one slice").to_vec()
}

/// A get that ended short of a Final it was owed is handed the reply that says why, once: zenoh's
/// timeout where its deadline ended it, the end of a link where a face it was asked of was lost,
/// though another face sent its Final after. One whose Finals all came, and one whose leg moved to
/// another face that sent its own, is handed none, and neither is any get by an ender that tells
/// none. Turned red by `TakenGet::cut_reply` reading anything but the get's end and its ender, or
/// by a loss that leaves no mark on a get another face still owes (`GetRow::cut`).
#[test]
fn a_get_cut_short_is_handed_the_reply_that_says_why_and_no_other_is() {
    use crate::get_legs::LegOwes;
    let ends = |silent| {
        let mut tables = of_build::<Calls>();
        let mut begin = |owner| begun_get(&mut tables, GetKind::Query, owner).handle;
        let (late, lost, whole, moved) = (begin(1), begin(2), begin(3), begin(4));
        for at in [3, 5] {
            assert!(tables.owe_leg(lost, at, LegOwes::Final));
            assert!(tables.owe_leg(whole, at + 1, LegOwes::Final));
        }
        assert!(tables.owe_leg(moved, 3, LegOwes::Final));
        assert!(tables.owe_leg(moved, 7, LegOwes::Final));
        assert_eq!(
            tables.settle_leg(moved, LegSettle::Moved { at: 3 }),
            Some(LegEnded::Owed)
        );
        assert!(tables.time_out_get(late));
        tables.lose_face_legs(3);
        assert_eq!(tables.answer_leg(lost, 5), Some(LegEnded::Over));
        assert_eq!(tables.answer_leg(moved, 7), Some(LegEnded::Over));
        assert_eq!(tables.answer_leg(whole, 4), Some(LegEnded::Owed));
        assert_eq!(tables.answer_leg(whole, 6), Some(LegEnded::Over));
        let claim = tables.take_ended_gets().expect("the gets ended");
        let mut ender = Ender {
            silent,
            ..Ender::default()
        };
        let (mut cursor, mut said) = (0, Vec::new());
        while let Some(taken) = tables.taken_get(GetsPicked::Claim(claim), &mut cursor, &mut ender)
        {
            let rid = request_of(taken.handle);
            let reply = taken.cut_reply(rid).map(|reply| {
                assert_eq!((reply.rid, reply.encoding), (rid, Some((2, None))));
                flat_bytes(&reply.payload)
            });
            said.push((taken.handle == late, taken.handle == lost, reply));
        }
        said
    };
    let lost = crate::session_tables::get_row::MAY_TELL_CUT.then(|| b"Link lost".to_vec());
    assert_eq!(
        ends(false),
        [
            (true, false, Some(b"Timeout".to_vec())),
            (false, true, lost),
            (false, false, None),
            (false, false, None),
        ]
    );
    assert!(ends(true).iter().all(|(_, _, reply)| reply.is_none()));
}

/// A get whose issue took back a leg no link took goes on for the other face and is handed, before
/// its end, the one reply that a link was full, as is one whose other face is lost behind that; one
/// its deadline ended is handed the deadline's alone, and an ender that tells none hands none. Where
/// a call of it runs as it ends, that reply is left to the call and handed after it. Turned red by
/// `TakenGet::cut_reply` reading that end as another, by a later cut told in place of the first
/// (`GetRow::cut`), or by an end told beside a call that runs (`SessionTables::take_get`).
#[test]
fn a_get_not_every_peer_was_asked_is_handed_the_word_of_the_full_link_alone() {
    use crate::get_legs::LegOwes;
    #[derive(Clone, Copy)]
    enum Other {
        Answers,
        IsLost,
        IsLate,
    }
    let told = |other, silent, in_a_call: bool| {
        let mut tables = latched_tables();
        let ask = PendingGetAsk {
            kind: GetKind::Query,
            accept: ReplyAcceptance::Any,
            mode: ConsolidationMode::None,
            deadline: u64::MAX,
        };
        let get = tables.begin_get(ask, latched(1)).unwrap().handle;
        let running = in_a_call.then(|| tables.begin_reply(get).expect("a call of the get"));
        for at in [3, 5] {
            assert!(tables.owe_leg(get, at, LegOwes::Final));
        }
        let full = Some(GetFate::Unasked);
        assert_eq!(
            tables.settle_get_issue(get, &[1 << 3], full),
            Some(LegEnded::Owed),
            "the other face owes its Final still"
        );
        match other {
            Other::Answers => assert_eq!(tables.answer_leg(get, 5), Some(LegEnded::Over)),
            Other::IsLost => {
                tables.lose_face_legs(5);
            }
            Other::IsLate => assert!(tables.time_out_get(get)),
        }
        let mut claim = tables.take_ended_gets().expect("the get ended");
        let mut ender = Ender {
            silent,
            ..Ender::default()
        };
        if let Some(running) = running {
            let beside = tables.taken_get(GetsPicked::Claim(claim), &mut 0, &mut ender);
            assert!(beside.is_none(), "left to the call that runs");
            // SAFETY: the row stands where the call was begun on it, and the call is ended once.
            let end = unsafe { running.finish() };
            assert_eq!(end, crate::row_callback::Finish::Again, "owed its end");
            claim = tables.take_left_gets().expect("the get was left");
        }
        let taken = tables
            .taken_get(GetsPicked::Claim(claim), &mut 0, &mut ender)
            .expect("the get is handed out");
        taken
            .cut_reply(request_of(get))
            .map(|reply| flat_bytes(&reply.payload))
    };
    let full = crate::session_tables::get_row::MAY_TELL_CUT.then(|| b"Link full".to_vec());
    for in_a_call in [false, true] {
        assert_eq!(told(Other::Answers, false, in_a_call), full);
        assert_eq!(told(Other::IsLost, false, in_a_call), full);
        let late = Some(b"Timeout".to_vec());
        assert_eq!(told(Other::IsLate, false, in_a_call), late);
        assert_eq!(told(Other::Answers, true, in_a_call), None);
    }
}

/// Retiring the earliest get never loses the next one's due: the due it leaves is a lower bound,
/// at or before the next get's deadline, and the walk that finds it passed with no get expired
/// moves it to that deadline. The CONTROL is the due before the retirement. Turned red by a miss
/// that settles nothing (the due stays at the retired get's) or by a retirement that drops the
/// due (none is left for the standing get).
#[test]
fn retiring_the_earliest_get_never_loses_the_next_due() {
    let mut tables = of_build::<Calls>();
    let mut begin = |deadline, callback| {
        tables
            .begin_get(
                PendingGetAsk {
                    kind: GetKind::Query,
                    accept: ReplyAcceptance::Any,
                    mode: ConsolidationMode::None,
                    deadline,
                },
                callback,
            )
            .unwrap()
            .handle
    };
    let earliest = begin(50, 1);
    let next = begin(100, 2);
    assert_eq!(
        tables.next_get_deadline(),
        Some(50),
        "CONTROL: the earliest get is due"
    );
    assert!(tables.cancel_get(earliest, |_| {}).is_some());
    assert!(
        tables.next_get_deadline().is_some_and(|due| due <= 100),
        "the due left is never past the standing get's deadline"
    );
    let end = |tables: &Tables| tables.kept_pending_get(next).map(|row| row.fate());
    tables.time_out_gets(60);
    assert_eq!(
        end(&tables),
        Some(GetFate::Standing),
        "no get is expired at 60"
    );
    assert_eq!(
        tables.next_get_deadline(),
        Some(100),
        "the miss settles the due on the standing get"
    );
    tables.time_out_gets(100);
    assert_eq!(end(&tables), Some(GetFate::TimedOut));
}

/// The gets of a subscriber's column are each over once nothing came for it, nor for one asked before
/// it, for as long as its owner waits, however late that is: the end of the one ahead starts the time
/// of the one behind. One asked before a get that is answered ends at its deadline all the same, as
/// does a program's own, answered or not. Turned red by a deadline that stands whatever comes, by one
/// that moves for every answer of the session, or for a get of no column.
#[cfg(feature = "storage-profile")]
#[test]
fn a_columns_get_waits_on_the_last_answer_and_a_programs_ends_at_its_deadline() {
    use crate::get_legs::LegOwes;
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let mut tables = keys_open(of_build::<Calls>());
    let place = 7u32;
    let column = Some(GetsOwner::of_column(&place, 100));
    let mut ask = |owner| {
        let get = tables
            .reserve_get(&PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::Latest,
                deadline: 1_000,
            })
            .unwrap()
            .fill(1, false, owner, &[], GetArrival::default())
            .0
            .handle;
        assert!(tables.owe_leg(get, ASKED_AT, LegOwes::Final));
        get
    };
    let (silent, own, answered, behind) = (ask(column), ask(None), ask(column), ask(column));
    let hear = |tables: &mut Tables, get, at, payload: &[u8]| {
        tables.time_out_gets(at);
        let reply = ReplyRef::new(0, "a", ReplyKind::Put, payload);
        let _ = tables.admit_reply(get, GetKind::Query, ASKED_AT, &reply);
    };
    let fates = |tables: &Tables| {
        [silent, own, answered, behind]
            .map(|get| (tables.kept_pending_get(get)).map_or(GetFate::Closed, |row| row.fate()))
    };
    use GetFate::{Answered, Standing, TimedOut};
    hear(&mut tables, own, 500, b"own");
    hear(&mut tables, answered, 600, b"one");
    tables.time_out_gets(999);
    assert_eq!(fates(&tables), [Standing; 4], "CONTROL: none is due");
    tables.time_out_gets(1_000);
    assert_eq!(fates(&tables), [TimedOut, TimedOut, Standing, Standing]);
    assert_eq!(
        tables.next_get_deadline(),
        Some(1_600),
        "from the last answer"
    );
    // Of an answer in parts, each is one: from the face asked, and no other.
    tables.time_out_gets(1_550);
    tables.hear_part(answered, GetKind::Query, ASKED_AT + 1, None, 1_560);
    tables.hear_part(answered, GetKind::Query, ASKED_AT, None, 1_550);
    tables.time_out_gets(1_600);
    assert_eq!(fates(&tables)[2..], [Standing; 2], "its answer comes");
    assert_eq!(
        tables.next_get_deadline(),
        Some(2_550),
        "from its last part"
    );
    assert_eq!(tables.answer_leg(answered, ASKED_AT), Some(LegEnded::Over));
    tables.time_out_gets(1_600);
    assert_eq!(fates(&tables), [TimedOut, TimedOut, Answered, Standing]);
    tables.time_out_gets(2_549);
    assert_eq!(fates(&tables)[3], Standing, "CONTROL: its time runs still");
    tables.time_out_gets(2_550);
    assert_eq!(
        fates(&tables)[3],
        TimedOut,
        "nothing came for as long as it waits"
    );
}

/// A get of a column waits once more for each wait in which a part of something else came on a link that
/// owes it an answer, ten waits in all from its last answer, and an answer gives it as many again. A
/// program's own get is over at its deadline, and so is a column's that no such part came for, or one on
/// another link alone. Turned red by a wait given for a part that came in an earlier one, by more than ten
/// of them, or by an answer that gives none back.
#[cfg(feature = "reply-loss-marks")]
#[test]
fn parts_are_heard_of_what_an_answer_lies_behind_for_ten_waits_at_most() {
    use crate::get_legs::LegOwes;
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let place = 7u32;
    let column = Some(GetsOwner::of_column(&place, 100));
    let asked = |owner| {
        let mut tables = keys_open(of_build::<Calls>());
        let get = tables
            .reserve_get(&PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 1_000,
            })
            .unwrap()
            .fill(1, false, owner, &[], GetArrival::default())
            .0
            .handle;
        assert!(tables.owe_leg(get, ASKED_AT, LegOwes::Final));
        (tables, get)
    };
    // When it is over, where a part came at each of `parts` on the link at a place.
    let over = |owner, parts: &[(u64, usize)], answer: Option<u64>| {
        let (mut tables, get) = asked(owner);
        for now in (0..).step_by(50) {
            for (_, at) in parts.iter().filter(|(ms, _)| *ms == now) {
                tables.part_ahead(*at);
            }
            tables.time_out_gets(now);
            if answer == Some(now) {
                let reply = ReplyRef::new(0, "a", ReplyKind::Put, b"one");
                let _ = tables.admit_reply(get, GetKind::Query, ASKED_AT, &reply);
            }
            let row = tables.kept_pending_get(get).expect("its row stands");
            if row.fate() != GetFate::Standing {
                assert_eq!(row.fate(), GetFate::TimedOut);
                return now;
            }
        }
        unreachable!()
    };
    let here = |ms: u64| (ms, ASKED_AT);
    assert_eq!(over(column, &[], None), 1_000, "CONTROL: nothing came");
    assert_eq!(over(None, &[here(500)], None), 1_000, "a program's");
    assert_eq!(
        over(column, &[(500, ASKED_AT + 1)], None),
        1_000,
        "elsewhere"
    );
    assert_eq!(over(column, &[here(500)], None), 2_000, "once");
    assert_eq!(over(column, &[here(500), here(1_500)], None), 3_000);
    assert_eq!(over(column, &[here(500), here(2_500)], None), 2_000);
    let all: Vec<_> = (0..40).map(|nth| here(500 + 1_000 * nth)).collect();
    assert_eq!(over(column, &all, None), 10_000, "ten waits");
    assert_eq!(over(column, &all, Some(8_000)), 18_000, "from its answer");
    assert_eq!(over(column, &[here(500)], Some(900)), 1_900, "before it");
}

/// A part of an answer is heard for a standing get of a column alone: with none asked, with a
/// program's own, and once the column's is over, no part is read. Turned red by a get of no column
/// heard for, or one that is over.
#[cfg(feature = "reply-loss-marks")]
#[test]
fn parts_are_heard_for_a_columns_standing_get_alone() {
    let mut tables = keys_open(of_build::<Calls>());
    let place = 7u32;
    assert!(!tables.hears_parts(), "none asked");
    for (owner, hears, deadline) in [
        (None, false, 1_000),
        (Some(GetsOwner::of_column(&place, 100)), true, 500),
    ] {
        let get = tables
            .reserve_get(&PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::Latest,
                deadline,
            })
            .unwrap()
            .fill(1, false, owner, &[], GetArrival::default())
            .0
            .handle;
        assert!(tables.owe_leg(get, ASKED_AT, crate::get_legs::LegOwes::Final));
        assert_eq!(tables.hears_parts(), hears, "{deadline}");
    }
    tables.time_out_gets(500);
    assert!(!tables.hears_parts(), "over, the program's own stands");
}

/// A get owes each leg asked of it and ends answered at the last Final, not before: its end read
/// while a leg is owed leaves it standing. Turned red by `settle_get_issue` ending a get whose column
/// still owes.
#[test]
fn a_get_owes_the_legs_asked_of_it_and_ends_at_the_last_final() {
    use crate::get_legs::LegOwes;
    let mut tables = of_build::<Calls>();
    let get = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            1,
        )
        .unwrap();
    assert_eq!(
        tables.next_get_deadline(),
        None,
        "a get with no deadline is never due"
    );
    assert!(tables.owe_leg(get.handle, 0, LegOwes::Final));
    assert!(tables.owe_leg(get.handle, 1, LegOwes::Final));
    assert_eq!(
        tables.settle_get_issue(get.handle, &[], None),
        Some(LegEnded::Owed),
        "read once its legs are asked, it stands while they owe"
    );
    assert_eq!(tables.answer_leg(get.handle, 0), Some(LegEnded::Owed));
    assert_eq!(tables.answer_leg(get.handle, 1), Some(LegEnded::Over));
    assert_eq!(
        tables.pending_get(get.request()).map(|(_, row)| row.fate()),
        Some(GetFate::Answered)
    );
}

/// A get stands from its beginning until it ends, answered or timed out, and a retired one stands
/// no more: a leg is owed only while the get stands. Turned red by `owe_leg` reading an ended row
/// as standing, or the slot of a retired get.
#[test]
fn a_get_stands_until_it_ends_or_is_retired() {
    use crate::get_legs::LegOwes;
    let mut tables = of_build::<Calls>();
    let answered = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 100,
            },
            1,
        )
        .unwrap();
    let timed = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 50,
            },
            2,
        )
        .unwrap();
    assert!(
        tables.owe_leg(answered.handle, 1, LegOwes::Final),
        "a begun get stands"
    );
    assert!(tables.owe_leg(timed.handle, 1, LegOwes::Final));
    assert_eq!(
        tables.answer_leg(answered.handle, 1),
        Some(LegEnded::Over),
        "its one Final ends it"
    );
    assert!(
        !tables.owe_leg(answered.handle, 2, LegOwes::Final),
        "an answered get stands no more"
    );
    assert!(tables.time_out_get(timed.handle));
    assert!(
        !tables.owe_leg(timed.handle, 2, LegOwes::Final),
        "nor one that timed out"
    );
    assert!(tables.cancel_get(answered.handle, |_| {}).is_some());
    assert!(
        !tables.owe_leg(answered.handle, 2, LegOwes::Final),
        "nor a retired one"
    );
}

/// A get's gate admits a Put or a Del on a key it intersects and every Err; a get that takes any
/// key admits every reply.
#[test]
fn a_gets_gate_admits_its_key_and_every_err() {
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let reply = |keyexpr, kind| ReplyRef::new(0, keyexpr, kind, &[]);
    let mut tables = of_build::<Calls>();
    let gated = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Matching("a/b"),
                mode: ConsolidationMode::None,
                deadline: 0,
            },
            1,
        )
        .unwrap();
    let any = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 0,
            },
            2,
        )
        .unwrap();
    let gated = tables.pending_get(gated.request()).unwrap().1;
    assert!(gated.admits(&reply("a/b", ReplyKind::Put)));
    assert!(gated.admits(&reply("a/b", ReplyKind::Del)));
    assert!(!gated.admits(&reply("c/d", ReplyKind::Put)));
    assert!(gated.admits(&reply("c/d", ReplyKind::Err)));
    let any = tables.pending_get(any.request()).unwrap().1;
    assert!(any.admits(&reply("c/d", ReplyKind::Put)));
}

/// The first walk of a peer's message is told from the session's own, from a token's and from the walk
/// of a second copy. Turned red by a walk of another kind taken for one, whose key would be looked at.
#[test]
fn a_walk_says_whether_it_is_a_peers_first_copy() {
    assert!(PinnedFanOut::new("a", None).is_a_peers_first_copy());
    assert!(!PinnedFanOut::local("a").is_a_peers_first_copy());
    assert!(!PinnedFanOut::token("a", false).is_a_peers_first_copy());
    #[cfg(feature = "group-link-once")]
    {
        let mut second = PinnedFanOut::new("a", None);
        second.told_through(Some(crate::link_restriction::FaceLink::default()));
        assert!(!second.is_a_peers_first_copy());
    }
}

/// A get's request id is its handle's: one look finds it, and a row held again is named by another
/// id, so an answer to the get the row held before reaches no later get.
#[test]
fn a_request_id_names_its_get_and_no_later_get_of_its_row() {
    let mut tables = of_build::<Calls>();
    let first = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 0,
            },
            1,
        )
        .unwrap();
    assert_eq!(first.request(), request_of(first.handle));
    assert_ne!(first.request(), 0, "no get is asked under id 0");
    match tables.cancel_get(first.handle, |_| {}) {
        Some(Removal::Taken(row)) => assert_eq!(row.into_callback().into_callback(), 1),
        _ => panic!("a get no call runs on is handed back at once"),
    }
    let again = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 0,
            },
            2,
        )
        .unwrap();
    assert_eq!(
        again.handle.place(),
        first.handle.place(),
        "the freed row is held again"
    );
    assert_ne!(again.request(), first.request(), "under another id");
    assert!(
        tables.pending_get(first.request()).is_none(),
        "the earlier id names no get"
    );
    assert_eq!(
        tables
            .pending_get(again.request())
            .map(|(handle, _)| handle),
        Some(again.handle)
    );
    assert!(tables.pending_get(0).is_none(), "id 0 names no get");
}

/// A query of a session a link keeps to eight-bit request ids is asked under an id of eight bits,
/// which finds it for a reply, its Final and what its answers wait on; the next is asked under the
/// next id, past the one an earlier query still waits under, and an id comes round again only after
/// all the others. CONTROL: the first two queries of a session no link narrowed are asked under
/// their rows' ids, the second past eight bits. Turned red by an id made of the row's word.
#[test]
fn a_narrow_sessions_queries_are_asked_under_ids_of_the_agreed_size() {
    use crate::wire_id::RequestIdBits;
    fn end(tables: &mut Tables, get: GetBegun) {
        assert!(matches!(
            tables.cancel_get(get.handle, |_| {}),
            Some(Removal::Taken(_))
        ));
    }
    let mut wide = of_build::<Calls>();
    wide.keep_requests_to(RequestIdBits::Wide);
    let first = begun_get(&mut wide, GetKind::Query, 1);
    end(&mut wide, first);
    let second = begun_get(&mut wide, GetKind::Query, 2);
    assert_eq!((first.asked, second.asked), (1, 0x101), "CONTROL");

    let mut tables = counting_tables();
    tables.keep_requests_to(RequestIdBits::Eight);
    let waiting = begun_get(&mut tables, GetKind::Query, 1);
    assert_eq!(waiting.asked, 1);
    for turn in 0..2 {
        for asked in 2..=u32::from(u8::MAX) {
            let get = begun_get(&mut tables, GetKind::Query, 2);
            assert_eq!(get.asked, asked, "turn {turn}");
            assert_eq!(tables.request_carried(get.handle), Some(asked));
            assert!(tables.owe_leg(get.handle, ASKED_AT, crate::get_legs::LegOwes::Final));
            assert!(tables.awaits_answer(asked, ASKED_AT));
            assert_eq!(tables.pending_query(asked), Some(get.handle));
            let named = get_of_request(asked).expect("an id that names a row");
            assert_eq!(tables.answer_leg(named, ASKED_AT), Some(LegEnded::Over));
            assert!(!tables.awaits_answer(asked, ASKED_AT), "its Final ended it");
            end(&mut tables, get);
            assert!(
                tables.pending_get(asked).is_none(),
                "a late answer names no get"
            );
        }
    }
    assert_eq!(
        tables.pending_query(1),
        Some(waiting.handle),
        "the query that waits all along keeps its id"
    );
}

/// A leaked key arena past its near blocks, which has the room beside its keys that a session
/// counts its abandoned narrow ids in.
#[cfg(feature = "storage-profile")]
fn roomy_keys() -> crate::key_arena::LentKeys {
    const BYTES: usize = 1 << 20;
    type Keys = crate::key_arena::KeyArena<BYTES>;
    // SAFETY: the layout is of a type of some bytes; the arena is zero bytes, as one not yet opened
    // is, and leaked, so it stands where it is, reached by the space alone.
    unsafe {
        let arena = std::alloc::alloc_zeroed(std::alloc::Layout::new::<Keys>()).cast::<Keys>();
        crate::key_arena::LentKeys::from(Keys::space_at(
            NonNull::new(arena).expect("the test allocator answers"),
            BYTES,
            SessionLimits::defaults().max_keyexpr_bytes_held(),
        ))
    }
}

/// [`of_build`]'s tables, whose session counts its abandoned narrow ids: with [`roomy_keys`] where
/// the build's tables keep their keys in an arena, as those of other policies need no room for it.
fn counting_tables() -> Tables {
    let tables = of_build::<Calls>();
    #[cfg(all(feature = "alloc", feature = "heap-tables-refused"))]
    let tables = {
        let mut tables = tables;
        tables.keep_keys_in(roomy_keys());
        tables
    };
    tables
}

/// [`latched_tables`] whose keys lie in [`roomy_keys`].
#[cfg(feature = "storage-profile")]
fn roomy_tables() -> LatchedTables {
    let mut tables = latched_tables();
    tables.keep_keys_in(roomy_keys());
    tables
}

/// A query of narrow tables, asked of the link at `at`.
#[cfg(feature = "storage-profile")]
fn narrow_query(tables: &mut LatchedTables, at: usize) -> Result<GetBegun, RegisterError> {
    let get = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 1,
            },
            latched(1),
        )
        .map_err(|refused| refused.why)?;
    assert!(tables.owe_leg(get.handle, at, crate::get_legs::LegOwes::Final));
    Ok(get)
}

/// `get` ends at its deadline with its links' Finals still owed, and its row goes.
#[cfg(feature = "storage-profile")]
fn unanswered(tables: &mut LatchedTables, get: GetBegun) -> u32 {
    assert!(tables.time_out_get(get.handle));
    assert!(tables.cancel_get(get.handle, |_| {}).is_some());
    get.asked
}

/// The Final of the query asked under `asked` comes from the link at `at`.
#[cfg(feature = "storage-profile")]
fn final_comes(tables: &mut LatchedTables, asked: u32, at: usize) -> Option<LegEnded> {
    tables.answer_leg(get_of_request(asked).expect("an id that names a row"), at)
}

/// Queries asked of the link at `at` one after another, each answered before the next: the id each
/// of `many` was asked under.
#[cfg(feature = "storage-profile")]
fn answered_ids(tables: &mut LatchedTables, at: usize, many: usize) -> Vec<u32> {
    let mut ids = Vec::new();
    for _ in 0..many {
        let get = narrow_query(tables, at).expect("an id is free");
        assert_eq!(final_comes(tables, get.asked, at), Some(LegEnded::Over));
        assert!(tables.cancel_get(get.handle, |_| {}).is_some());
        ids.push(get.asked);
    }
    ids
}

/// An id of eight bits whose query ended before its link's Final came is given to no query until
/// that Final comes, or the link ends; the ids of the others go round meanwhile. A Final of another
/// link gives none back, nor does the loss of one. Turned red by an id given while the Final of an
/// earlier query of it may still come (`SessionTables::narrow_request`).
#[cfg(feature = "storage-profile")]
#[test]
fn a_narrow_id_whose_final_never_came_is_asked_under_no_later_query() {
    use crate::wire_id::RequestIdBits;
    let mut tables = roomy_tables();
    tables.keep_requests_to(RequestIdBits::Eight);
    let round = usize::from(u8::MAX);
    let first = narrow_query(&mut tables, 3).expect("the first");
    let first = unanswered(&mut tables, first);
    let without = |ids: &[u32], id: u32| !ids.contains(&id);
    assert!(without(&answered_ids(&mut tables, 3, 2 * round), first));
    assert_eq!(final_comes(&mut tables, first, 4), None);
    tables.lose_face_legs(4);
    assert!(without(&answered_ids(&mut tables, 3, round), first));
    assert_eq!(final_comes(&mut tables, first, 3), None, "no get stands");
    assert!(
        answered_ids(&mut tables, 3, round).contains(&first),
        "its Final came"
    );

    let second = narrow_query(&mut tables, 3).expect("another");
    let second = unanswered(&mut tables, second);
    assert!(without(&answered_ids(&mut tables, 3, round), second));
    tables.lose_face_legs(3);
    assert!(
        answered_ids(&mut tables, 3, round).contains(&second),
        "its link ended"
    );
}

/// A Final that comes between a query's end and its row's going gives the id back as one that comes
/// after both. Turned red by a Final the ended row lets pass (`SessionTables::settle_leg`), whose
/// leg is then owed for ever.
#[cfg(feature = "storage-profile")]
#[test]
fn a_final_that_comes_as_its_query_ends_leaves_the_narrow_id_free() {
    use crate::wire_id::RequestIdBits;
    let mut tables = roomy_tables();
    tables.keep_requests_to(RequestIdBits::Eight);
    let get = narrow_query(&mut tables, 3).expect("the first");
    assert!(tables.time_out_get(get.handle));
    assert_eq!(
        final_comes(&mut tables, get.asked, 3),
        None,
        "it ended before"
    );
    assert!(tables.cancel_get(get.handle, |_| {}).is_some());
    let ids = answered_ids(&mut tables, 3, usize::from(u8::MAX));
    assert!(ids.contains(&get.asked), "nothing more is to come under it");
}

/// Once the Final of every id's query is still to come, a query is refused as one a full table has no
/// row for, and one Final gives its id to the next. Turned red by a query asked under an id whose
/// answer may still come.
#[cfg(feature = "storage-profile")]
#[test]
fn a_query_is_refused_while_an_answer_may_come_under_every_narrow_id() {
    use crate::wire_id::RequestIdBits;
    let mut tables = roomy_tables();
    tables.keep_requests_to(RequestIdBits::Eight);
    for asked in 1..=u32::from(u8::MAX) {
        let get = narrow_query(&mut tables, 0).expect("an id is free");
        assert_eq!(get.asked, asked, "CONTROL: each id once");
        unanswered(&mut tables, get);
    }
    assert_eq!(narrow_query(&mut tables, 0), Err(RegisterError::TableFull));
    assert_eq!(final_comes(&mut tables, 7, 0), None);
    assert_eq!(narrow_query(&mut tables, 0).map(|get| get.asked), Ok(7));
}

/// The same of ids of sixteen bits, over a whole round of them. The ids are kept free of by the
/// block of them their high byte names. Turned red as the test of eight bits is.
#[cfg(feature = "storage-profile")]
#[test]
fn a_sixteen_bit_id_whose_final_never_came_is_asked_under_no_later_query() {
    use crate::wire_id::RequestIdBits;
    const ROUND: usize = 0xFF00;
    let mut tables = roomy_tables();
    tables.keep_requests_to(RequestIdBits::Sixteen);
    let _ = answered_ids(&mut tables, 0, 0x3FF);
    let first = narrow_query(&mut tables, 3).expect("the first");
    let first = unanswered(&mut tables, first);
    assert!(first > u32::from(u8::MAX), "CONTROL: past eight bits");
    assert!(!answered_ids(&mut tables, 3, ROUND).contains(&first));
    assert_eq!(final_comes(&mut tables, first, 3), None);
    assert!(
        answered_ids(&mut tables, 3, ROUND).contains(&first),
        "its Final came"
    );
}

/// A query that ended while its issue ran leaves no id kept back for a link that took no request,
/// where its row went before the issue told of that link as where it stands still. The CONTROL is the link
/// that took it. Turned red by an id held for a Final no peer owes (`SessionTables::never_asked`,
/// `SessionTables::settle_leg`).
#[cfg(feature = "storage-profile")]
#[test]
fn a_link_never_asked_keeps_no_narrow_id_back() {
    use crate::wire_id::RequestIdBits;
    let round = usize::from(u8::MAX);
    for row_goes_first in [true, false] {
        let mut tables = roomy_tables();
        tables.keep_requests_to(RequestIdBits::Eight);
        let get = narrow_query(&mut tables, 3).expect("the first");
        assert!(tables.owe_leg(get.handle, 5, crate::get_legs::LegOwes::Final));
        assert!(tables.time_out_get(get.handle));
        let goes = |tables: &mut LatchedTables| {
            assert!(tables.cancel_get(get.handle, |_| {}).is_some());
        };
        if row_goes_first {
            goes(&mut tables);
        }
        assert_eq!(tables.settle_get_issue(get.handle, &[1 << 5], None), None);
        tables.never_asked(get, &[1 << 5]);
        if !row_goes_first {
            goes(&mut tables);
        }
        assert!(
            !answered_ids(&mut tables, 5, round).contains(&get.asked),
            "CONTROL: the other took it"
        );
        tables.lose_face_legs(3);
        assert!(
            answered_ids(&mut tables, 5, round).contains(&get.asked),
            "the row went first: {row_goes_first}"
        );
    }
}

/// A session whose arena has no room beside its keys to count abandoned ids in refuses a query a
/// link keeps to a narrow id, as a full table does, and takes the snapshots, and every query while its
/// links are wide. Turned red by a query asked under an id nothing keeps back.
#[cfg(feature = "storage-profile")]
#[test]
fn a_narrow_query_is_refused_where_its_id_could_not_be_kept_back() {
    use crate::wire_id::RequestIdBits;
    let mut tables = placed::<Latched>(&rows(), PLACED_KEY_BYTES).0;
    let wide = narrow_query(&mut tables, 0).expect("CONTROL: under its row's id");
    assert_eq!(
        final_comes(&mut tables, wide.asked, 0),
        Some(LegEnded::Over)
    );
    tables.keep_requests_to(RequestIdBits::Eight);
    assert_eq!(narrow_query(&mut tables, 0), Err(RegisterError::TableFull));
}

/// A count at its end stays there whatever Finals come, as those past it were not counted, and goes
/// with its link; one below it is counted down. Turned red by a count that wraps, or one counted
/// down from its end while an answer may still come.
#[cfg(feature = "storage-profile")]
#[test]
fn a_count_of_abandoned_ids_at_its_end_goes_with_its_link_alone() {
    use crate::get_legs::{LegColumn, LegOwes, OwedLegs};
    const LINKS: usize = 9;
    let keys = roomy_keys();
    let mut abandoned = abandoned::Abandoned::default();
    assert!(abandoned.lay::<Region>(&keys, LINKS));
    let mut owed = OwedLegs::<1, 0>::default();
    assert_eq!(owed.owe(8, LegOwes::Final), Some(1));
    // The block 0x07xx, counted with the id 7.
    let ids = || (0x0701..=0x07FF).chain([7]);
    for id in ids().take(0xFE) {
        abandoned.count(LINKS, id, &owed, &[]);
    }
    for id in ids().take(0xFE) {
        assert!(abandoned.holds(LINKS, id.into()), "{id:#x}");
        abandoned.answered(LINKS, id.into(), 8);
    }
    assert!(!abandoned.holds(LINKS, 7), "CONTROL: counted down to none");
    for id in ids() {
        abandoned.count(LINKS, id, &owed, &[]);
    }
    for id in ids() {
        abandoned.answered(LINKS, id.into(), 8);
    }
    assert!(abandoned.holds(LINKS, 7), "one more than the count tells");
    assert!(!abandoned.holds(LINKS, 6), "the block beside it");
    abandoned.link_ended(LINKS, 8);
    assert!(!abandoned.holds(LINKS, 7));
}

/// The narrowest link sizes the ids, and a wider one that comes up after it changes nothing.
/// Turned red by the size of the last link up.
#[test]
fn the_narrowest_link_sizes_the_request_ids() {
    use crate::wire_id::{NarrowRequests, RequestIdBits};
    let highest = |sizes: &[RequestIdBits]| {
        let mut ids = NarrowRequests::default();
        for size in sizes {
            ids.keep_to(*size);
        }
        (0..=u16::MAX).filter_map(|_| ids.next(|_| false)).max()
    };
    let (eight, sixteen) = (RequestIdBits::Eight, RequestIdBits::Sixteen);
    assert_eq!(highest(&[RequestIdBits::Wide]), None);
    assert_eq!(highest(&[sixteen, RequestIdBits::Wide]), Some(u16::MAX));
    assert_eq!(highest(&[sixteen, eight]), Some(0xFF));
    assert_eq!(highest(&[eight, sixteen]), Some(0xFF));
}

/// Each id of the size is given once a round and none that names no row, whichever waits; with a
/// query under every one of them there is none to give. Turned red by an id whose low byte is zero,
/// which the read of its answer takes for no row's.
#[test]
fn a_request_id_is_given_while_one_of_the_size_is_free() {
    use crate::wire_id::{NarrowRequests, RequestIdBits};
    let mut ids = NarrowRequests::default();
    ids.keep_to(RequestIdBits::Sixteen);
    for _ in 0..0x201 {
        let id = ids.next(|_| false).expect("an id is free");
        assert!(get_of_request(u32::from(id)).is_some(), "{id:#06x}");
    }
    let mut ids = NarrowRequests::default();
    ids.keep_to(RequestIdBits::Eight);
    assert_eq!(ids.next(|id| id != 7), Some(7));
    assert_eq!(
        ids.next(|id| id != 7),
        Some(7),
        "the one free is given again"
    );
    assert_eq!(ids.next(|_| true), None);
}

/// A get that waits since before a link narrowed the session's requests keeps the id its row makes:
/// no later query is asked under it, and an answer that carries it reaches that get. The same of a
/// snapshot's row, whose id no request carries. Turned red by an id given with no look at the rows'
/// own.
#[test]
fn a_narrow_request_id_is_none_an_earlier_gets_row_makes() {
    use crate::wire_id::RequestIdBits;
    let mut tables = counting_tables();
    let earlier = begun_get(&mut tables, GetKind::Query, 1);
    assert_eq!(earlier.asked, 1, "CONTROL: the id its row makes");
    #[cfg(feature = "liveliness-get")]
    let _snapshot = begun_get(&mut tables, GetKind::Snapshot, 2);
    let next = if cfg!(feature = "liveliness-get") {
        3
    } else {
        2
    };
    tables.keep_requests_to(RequestIdBits::Eight);
    let get = begun_get(&mut tables, GetKind::Query, 3);
    assert_eq!(get.asked, next);
    assert_eq!(tables.pending_query(1), Some(earlier.handle));
    assert_eq!(tables.pending_query(next), Some(get.handle));
}

/// A reply is admitted to the query that carries its narrow id, and the call it is handed in is
/// taken ahead of its read by that id too. Turned red by an admission, or a taking, that reads the
/// row the id's word names alone.
#[cfg(feature = "storage-profile")]
#[test]
fn a_reply_reaches_the_query_asked_under_its_narrow_id() {
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let mut tables = keys_open(roomy_tables());
    tables.keep_requests_to(crate::wire_id::RequestIdBits::Eight);
    let begun: Vec<_> = [4, 5]
        .into_iter()
        .map(|callback| {
            let get = tables
                .begin_get(
                    PendingGetAsk {
                        kind: GetKind::Query,
                        accept: ReplyAcceptance::Any,
                        mode: ConsolidationMode::None,
                        deadline: 10,
                    },
                    latched(callback),
                )
                .unwrap();
            assert!(tables.owe_leg(get.handle, ASKED_AT, crate::get_legs::LegOwes::Final));
            (get, callback)
        })
        .collect();
    for (get, callback) in begun {
        let named = get_of_request(get.asked).expect("an id that names a row");
        assert_ne!(named, get.handle, "CONTROL: not the id its row makes");
        let reply = ReplyRef::new(get.asked, "a/b", ReplyKind::Put, &[]);
        for placed in [false, true] {
            let mut taken = None;
            if placed {
                let turn = crate::answer_line::Turn::ALONE;
                assert_eq!(tables.get_of_answer(named), Some(get.handle));
                match tables.place_answer(named, GetKind::Query, ASKED_AT, 1, turn) {
                    AnswerPlace::Taken(place @ Reserved::Call(_)) => taken = Some(place),
                    _ => panic!("an answer read ahead is given the query's call"),
                }
            }
            match tables.admit_reply_placed(
                named,
                GetKind::Query,
                ASKED_AT,
                (None, 0),
                &reply,
                &mut taken,
            ) {
                ReplyAdmitted::Passed(Some(call)) => {
                    assert_eq!(call.call(), callback);
                    assert!(!ended(call), "the get still stands");
                }
                _ => panic!("the reply reaches the query of its id"),
            }
        }
    }
}

#[test]
fn a_reserved_get_dropped_unfilled_keeps_nothing_of_it() {
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        pending_gets: 1,
        ..rows()
    });
    let ask = || PendingGetAsk {
        kind: GetKind::Query,
        accept: ReplyAcceptance::Matching("k"),
        mode: ConsolidationMode::None,
        deadline: 100,
    };
    let reserved = tables.reserve_get(&ask()).unwrap().begun();
    assert_eq!(
        tables
            .pending_get(reserved.request())
            .map(|(handle, _)| handle),
        None,
        "a reservation dropped unfilled leaves no row"
    );
    assert_eq!(
        tables.next_get_deadline(),
        None,
        "nor a due time for a get that never began"
    );
    let begun = tables
        .begin_get(ask(), 7)
        .expect("the one row the reservation took is free again");
    assert_ne!(begun.handle, reserved.handle, "at its next generation");
}

/// A get's row is begun as its reservation named it, owing a Final of each face its caller states:
/// the Final of the one face ends it. Turned red by a `fill` that begins the row owing nothing,
/// whose Final would be a stray one.
#[test]
fn a_filled_get_is_the_row_its_request_finds() {
    let mut tables = of_build::<Calls>();
    let slot = tables
        .reserve_get(&PendingGetAsk {
            kind: GetKind::Query,
            accept: ReplyAcceptance::Matching("k"),
            mode: ConsolidationMode::Latest,
            deadline: 100,
        })
        .unwrap();
    let reserved = slot.begun();
    let (begun, row) = slot.fill(7, false, None, &[1 << 3], GetArrival::default());
    assert_eq!(begun, reserved, "the get is what its reservation named");
    let handed: *const _ = row;
    let (found, kept) = tables.pending_get(begun.request()).unwrap();
    assert_eq!(found, begun.handle);
    assert!(
        core::ptr::eq(handed, kept),
        "the row handed at the fill is the one its request finds"
    );
    assert_eq!(**kept.callback(), 7);
    assert_eq!(
        (kept.gate(), kept.mode()),
        (Some("k"), ConsolidationMode::Latest)
    );
    assert_eq!(owed_finals(kept.owed()), 1);
    assert_eq!(tables.next_get_deadline(), Some(100));
    assert_eq!(tables.answer_leg(begun.handle, 3), Some(LegEnded::Over));
}

#[test]
fn a_full_get_table_refuses_and_hands_the_callback_back() {
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        pending_gets: 0,
        ..rows()
    });
    let refused = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Matching("k"),
                mode: ConsolidationMode::None,
                deadline: 0,
            },
            5,
        )
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    assert_eq!(refused.callback, 5);
}

/// A session begins as many gets as it is asked for, one after another, however long it stands: with
/// room for one get at a time, each of far more gets than a row's handle tells apart is begun and
/// found by the request its legs carry, which no other get is asked under until every row served as
/// many as a handle tells apart. Turned red by a table whose rows are spent for good
/// (`slot_map`'s `Core::revive`), which refuses every get past its rows' 65536th each as
/// full, with none pending.
#[test]
fn a_session_goes_on_beginning_gets_past_every_generation_of_its_rows() {
    let (mut tables, _space) = placed::<Calls>(
        &TableRows {
            pending_gets: 1,
            ..small_rows()
        },
        64,
    );
    // The gets the build's rows serve before an id is asked under again.
    let round = (PENDING_GET_ROWS as u64) << 16;
    let mut ids = std::collections::HashSet::new();
    for n in 0..(1 << 17) + 1_u32 {
        let get = tables
            .begin_get(
                PendingGetAsk {
                    kind: GetKind::Query,
                    accept: ReplyAcceptance::Any,
                    mode: ConsolidationMode::None,
                    deadline: u64::MAX,
                },
                n,
            )
            .unwrap_or_else(|refused| panic!("get {n} is refused: {:?}", refused.why));
        let found = tables.pending_get(get.request()).map(|(row, _)| row);
        assert_eq!(found, Some(get.handle), "get {n}");
        assert_eq!(
            ids.insert(get.asked),
            u64::from(n) < round,
            "get {n}: each id once a round"
        );
        assert!(matches!(
            tables.cancel_get(get.handle, |_| {}),
            Some(Removal::Taken(_))
        ));
    }
}

/// A get retired while a call of it ran keeps its slot until that call ends, and is then let go
/// of by its handle, as the other rows a call may outlive are. The CONTROL is the slot the get
/// still holds while the call runs.
#[test]
fn a_get_retired_while_its_call_ran_is_let_go_once_the_call_ended() {
    let mut tables = latched_tables();
    let get = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            latched(1),
        )
        .unwrap();
    let call = tables.begin_reply(get.handle).unwrap();
    assert!(matches!(
        tables.cancel_get(get.handle, |_| {}),
        Some(Removal::AfterCalls)
    ));
    assert!(
        tables.begin_reply(get.handle).is_none(),
        "a retired get begins no call"
    );
    assert!(
        tables.pending_gets().holds_slot(get.handle),
        "CONTROL: its call still runs"
    );
    assert!(ended(call), "the last call of a retired get");
    assert!(tables.release_get(get.handle).is_some());
    assert!(!tables.pending_gets().holds_slot(get.handle));
}

/// A walk of the gets by their callbacks finds every get its pick names, standing or ended, each
/// once, and none of another asker's; a get retired is not found again.
#[test]
fn a_walk_finds_each_get_its_pick_names_standing_or_ended() {
    let mut tables = of_build::<Calls>();
    let mut begin = |owner| begin_owned(&mut tables, owner);
    let (first, other, last) = (begin(7), begin(8), begin(7));
    assert_eq!(
        tables.settle_get_issue(last, &[], None),
        Some(LegEnded::Over)
    );
    assert_eq!(
        gets_of(&tables, 7),
        [(first, GetFate::Standing), (last, GetFate::Answered)],
        "each once, the ended get too, and not the other asker's"
    );
    assert_eq!(gets_of(&tables, 8), [(other, GetFate::Standing)]);
    assert!(tables.cancel_get(first, |_| {}).is_some());
    assert_eq!(
        gets_of(&tables, 7),
        [(last, GetFate::Answered)],
        "a retired get is not found again"
    );
    assert!(tables.holds_a_get());
    for get in [other, last] {
        assert!(tables.cancel_get(get, |_| {}).is_some());
    }
    assert!(!tables.holds_a_get(), "the last get left");
}

/// Takes of the gets a pick names take each once, marking each before it leaves, standing or
/// ended, its row handed back by value where no call runs, each saying whether another follows;
/// a get a call of which runs is retired to leave after the call, not refused, and is not taken
/// again. Turned red by a take that reads a get twice (a cursor not moved past a get it took), by
/// a get left unmarked, by a `more` that says another follows the last or none follows the first,
/// or by a retirement refused while a call runs.
#[test]
fn takes_take_each_get_their_pick_names_once_and_mark_it_first() {
    let mut tables = of_build::<Calls>();
    let mut begin = |owner| begin_owned(&mut tables, owner);
    let (first, other, last) = (begin(7), begin(8), begin(7));
    assert_eq!(
        tables.settle_get_issue(last, &[], None),
        Some(LegEnded::Over)
    );
    let claim = tables.take_ended_gets().expect("a get ended");
    let mut ender = Ender::default();
    let mut retired = Vec::new();
    let mut cursor = 0;
    while let Some(get) = tables.taken_get(
        GetsPicked::Owner(GetsOwner::of_filter(7)),
        &mut cursor,
        &mut ender,
    ) {
        assert!(get.callback.is_some(), "no call runs");
        assert!(
            get.cut_reply(request_of(get.handle)).is_none(),
            "a pick's take hands no error"
        );
        #[cfg(feature = "storage-profile")]
        assert!(get.held.is_empty(), "nor lends what it held");
        retired.push((get.handle, get.more));
    }
    assert_eq!(
        retired,
        [(first, true), (last, false)],
        "each once, the ended get too, the last saying none follows"
    );
    assert_eq!(
        ender.marks,
        [GetFate::Cancelled, GetFate::Cancelled],
        "each marked before it left, with the stop its owner's end writes"
    );
    assert_eq!(claimed(&tables, claim), [], "the ended get is retired");
    assert_eq!(
        gets_of(&tables, 8),
        [(other, GetFate::Standing)],
        "CONTROL: another asker's get stands"
    );
    let mut cursor = 0;
    let one = tables
        .taken_get(GetsPicked::One(other), &mut cursor, &mut Ender::default())
        .expect("a cancel of one get takes it with no walk");
    assert_eq!(one.handle, other);
    assert!(!one.more, "and finds no other");
    assert!(
        tables
            .taken_get(GetsPicked::One(other), &mut cursor, &mut Ender::default())
            .is_none(),
        "nor takes it again"
    );

    let mut held = latched_tables();
    let get = held
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            latched(1),
        )
        .unwrap();
    let call = held.begin_reply(get.handle).unwrap();
    let retired = held
        .taken_get(GetsPicked::Each, &mut 0, &mut Ender::default())
        .expect("a get a call of which runs is retired, not refused");
    assert_eq!(retired.handle, get.handle);
    assert!(retired.callback.is_none(), "a call runs");
    assert!(!retired.more, "no other get stands");
    assert!(ended(call), "the last call of a retired get");
    assert!(held.release_get(get.handle).is_some());
}

/// One get is cancelled by its handle alone, with no walk: marked, then retired, the other gets
/// left standing; a handle of a get already gone, whose row a later get took, retires nothing and
/// marks nothing. The CONTROL is the other get, which still stands. Turned red by a cancel that
/// retires a get it does not mark, or one that reaches a later get through a stale handle.
#[test]
fn a_get_is_cancelled_by_its_handle_and_a_stale_one_reaches_no_later_get() {
    let mut tables = of_build::<Calls>();
    let cancelled = begin_owned(&mut tables, 7);
    let other = begin_owned(&mut tables, 8);
    let marked = core::cell::Cell::new(0u32);
    let removal = tables
        .cancel_get(cancelled, |callback| {
            assert_eq!(**callback, 7, "the get its handle names");
            marked.set(marked.get().saturating_add(1));
        })
        .expect("a standing get is retired");
    assert!(matches!(removal, Removal::Taken(_)), "no call runs");
    assert_eq!(marked.get(), 1, "marked before it left");
    assert!(
        tables
            .cancel_get(cancelled, |_| marked.set(marked.get().saturating_add(1)))
            .is_none(),
        "a get gone is not retired again"
    );
    assert_eq!(marked.get(), 1, "nor marked");
    let later = begin_owned(&mut tables, 9);
    assert!(
        tables
            .cancel_get(cancelled, |_| marked.set(marked.get().saturating_add(1)))
            .is_none(),
        "the stale handle reaches no later get"
    );
    assert_eq!(
        gets_of(&tables, 9),
        [(later, GetFate::Standing)],
        "the later get stands"
    );
    assert_eq!(
        gets_of(&tables, 8),
        [(other, GetFate::Standing)],
        "CONTROL: the other get stands"
    );
}

/// A `Latest` get holds its replies in the tables until its caller takes them out, and a get
/// retired with replies still held lets them go with it.
#[cfg(feature = "storage-profile")]
#[test]
fn a_latest_get_holds_its_replies_until_they_are_taken_and_retires_with_the_rest() {
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let reply = |keyexpr, payload| ReplyRef::new(0, keyexpr, ReplyKind::Put, payload);
    let mut tables = keys_open(of_build::<Calls>());
    let latest = ConsolidationMode::Latest;
    let first = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: latest,
                deadline: 0,
            },
            1,
        )
        .unwrap();
    assert!(tables.owe_leg(first.handle, ASKED_AT, crate::get_legs::LegOwes::Final,));
    let second = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: latest,
                deadline: 0,
            },
            2,
        )
        .unwrap();
    assert!(tables.owe_leg(second.handle, ASKED_AT, crate::get_legs::LegOwes::Final,));
    assert!(matches!(
        tables.admit_reply(first.handle, GetKind::Query, ASKED_AT, &reply("a", b"one")),
        ReplyAdmitted::Held
    ));
    // Two unstamped replies tie: the tables' `consolidation-tie` names the one held.
    let first_kept = tables.consolidation_tie.get() == crate::policy::ConsolidationTie::First;
    let again = tables.admit_reply(first.handle, GetKind::Query, ASKED_AT, &reply("a", b"two"));
    if first_kept {
        assert!(
            matches!(again, ReplyAdmitted::Dropped),
            "the later of a tie is stale"
        );
    } else {
        assert!(
            matches!(again, ReplyAdmitted::Held),
            "the later of a tie is held"
        );
    }
    assert!(matches!(
        tables.admit_reply(
            second.handle,
            GetKind::Query,
            ASKED_AT,
            &reply("b", b"other")
        ),
        ReplyAdmitted::Held
    ));
    let kept: &[u8] = if first_kept { b"one" } else { b"two" };
    assert_eq!(
        held_by(&mut tables, first.handle),
        [(std::string::String::from("a"), kept.to_vec())],
        "the first get holds the one of its tied replies the rule keeps, alone"
    );
    assert_eq!(rows_held(&mut tables), 2, "CONTROL: each get holds a row");
    assert!(tables.cancel_get(second.handle, |_| {}).is_some());
    assert_eq!(
        rows_held(&mut tables),
        1,
        "what a retired get held went with it"
    );
    assert_eq!(held_by(&mut tables, first.handle).len(), 1, "and no other");
}

/// A get keeps of two unstamped replies of a key the one its session's `consolidation-tie`
/// names, as the open rules the tables by it ([`SessionTables::rule`]): the first under `first`,
/// the later under `last`. A value outside the build's domain is refused and the session keeps
/// its own; the default build holds one value, and the leg that allows `last` runs both. Turned
/// red by an admission that reads the build's value in place of the session's, or a `rule` that
/// leaves the tie as it was.
#[cfg(feature = "storage-profile")]
#[test]
fn a_get_keeps_of_a_tie_the_reply_its_sessions_policy_names() {
    use crate::policy::{ConsolidationTie, SessionPolicy};
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let reply = |payload: &'static [u8]| ReplyRef::new(0, "a", ReplyKind::Put, payload);
    for value in [ConsolidationTie::First, ConsolidationTie::Last] {
        let mut policy = SessionPolicy::defaults();
        let in_domain = <ConsolidationTie as PolicyValue>::DOMAIN.contains(value);
        assert_eq!(
            policy.select_consolidation_tie(value).is_ok(),
            in_domain,
            "{value:?}"
        );
        let mut tables = keys_open(of_build::<Calls>());
        tables.rule(&policy);
        let get = tables
            .begin_get(
                PendingGetAsk {
                    kind: GetKind::Query,
                    accept: ReplyAcceptance::Any,
                    mode: ConsolidationMode::Latest,
                    deadline: 0,
                },
                1,
            )
            .unwrap();
        assert!(tables.owe_leg(get.handle, ASKED_AT, crate::get_legs::LegOwes::Final));
        let admit = |tables: &mut Tables, payload: &'static [u8]| {
            tables.admit_reply(get.handle, GetKind::Query, ASKED_AT, &reply(payload))
        };
        assert!(matches!(admit(&mut tables, b"one"), ReplyAdmitted::Held));
        let first = policy.consolidation_tie() == ConsolidationTie::First;
        let again = admit(&mut tables, b"two");
        let kept: &[u8] = if first {
            assert!(matches!(again, ReplyAdmitted::Dropped), "{value:?}: stale");
            b"one"
        } else {
            assert!(matches!(again, ReplyAdmitted::Held), "{value:?}: held");
            b"two"
        };
        assert_eq!(
            held_by(&mut tables, get.handle),
            [(std::string::String::from("a"), kept.to_vec())],
            "{value:?}: the session's rule names the reply kept"
        );
    }
}

/// A get retired with replies still held hands back every row it held, in one step at its
/// retirement: none is held after it, and a get begun after it holds its keys in those rows, on
/// every policy. The CONTROL is the rows held under the first get. Turned red by a retirement that
/// leaves the rows in the retired get's chain (they are still held, and the later get's rows are
/// made beside them or refused).
#[cfg(feature = "storage-profile")]
#[test]
fn a_retired_get_hands_back_every_row_it_held() {
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let keys: Vec<std::string::String> = (0..crate::reply_hold::HELD_ROWS)
        .map(|n| std::format!("k/{n}"))
        .collect();
    let mut tables = keys_open(of_build::<Calls>());
    let begin = |tables: &mut Tables, callback| {
        let get = tables
            .begin_get(
                PendingGetAsk {
                    kind: GetKind::Query,
                    accept: ReplyAcceptance::Any,
                    mode: ConsolidationMode::Latest,
                    deadline: u64::MAX,
                },
                callback,
            )
            .unwrap()
            .handle;
        assert!(tables.owe_leg(get, ASKED_AT, crate::get_legs::LegOwes::Final));
        get
    };
    let first = begin(&mut tables, 1);
    for key in &keys {
        let reply = ReplyRef::new(0, key, ReplyKind::Put, b"1");
        assert!(matches!(
            tables.admit_reply(first, GetKind::Query, ASKED_AT, &reply),
            ReplyAdmitted::Held
        ));
    }
    let held = rows_held;
    assert_eq!(held(&mut tables), keys.len(), "CONTROL: a row a key held");
    assert!(tables.cancel_get(first, |_| {}).is_some());
    assert_eq!(held(&mut tables), 0, "the retired get's rows are free");
    let second = begin(&mut tables, 2);
    for key in &keys {
        let reply = ReplyRef::new(0, key, ReplyKind::Put, b"2");
        assert!(
            matches!(
                tables.admit_reply(second, GetKind::Query, ASKED_AT, &reply),
                ReplyAdmitted::Held
            ),
            "the rows the retired get held are held again: {key}"
        );
    }
    assert_eq!(
        (held(&mut tables), tables.held_refused()),
        (keys.len(), 0),
        "the later get's keys are held in the rows handed back, none refused"
    );
    let held = held_by(&mut tables, second);
    assert_eq!(held.len(), keys.len());
    assert!(held.iter().all(|(_, payload)| payload == b"2"));
}

/// A take of a claim hands each ended get back by value where no call of it runs, with what it
/// held lent whole and the reply that says what cut it short, each get marked once with
/// how it stood, the first saying another follows and the last none; and so does the close's, of
/// gets that ended before it, whose ends it leaves as they were. The CONTROL is the rows the
/// get holds before the take. Turned red by a take that retires a get before it lent what it held
/// (the chain left on the row by `SessionTables::take_get`), one that hands a lost get a timeout, a
/// close that marks an ended get as its own, a lent row freed before it is given back, or a give
/// back that keeps it.
#[cfg(feature = "storage-profile")]
#[test]
fn a_claims_take_hands_each_get_back_with_what_it_held_and_its_timeout() {
    for closes in [false, true] {
        a_take_hands_each_ended_get_back(closes);
    }
}

/// The gets ended and taken by the claim of the hold, or by the close's pick where it `closes`.
#[cfg(feature = "storage-profile")]
fn a_take_hands_each_ended_get_back(closes: bool) {
    use crate::reply_sink::{ReplyKind, ReplyRef};
    fn held(tables: &mut LatchedTables) -> usize {
        let lend = tables.held_lend();
        tables.held.lend(lend, &tables.keys).len()
    }
    let mut tables = keys_open(latched_tables());
    let mut begin = |n| {
        let get = tables
            .begin_get(
                PendingGetAsk {
                    kind: GetKind::Query,
                    accept: ReplyAcceptance::Any,
                    mode: ConsolidationMode::Latest,
                    deadline: 10,
                },
                latched(n),
            )
            .unwrap()
            .handle;
        assert!(tables.owe_leg(get, ASKED_AT, crate::get_legs::LegOwes::Final));
        get
    };
    let (late, lost) = (begin(1), begin(2));
    for key in ["k/0", "k/1"] {
        let reply = ReplyRef::new(0, key, ReplyKind::Put, b"1");
        assert!(matches!(
            tables.admit_reply(late, GetKind::Query, ASKED_AT, &reply),
            ReplyAdmitted::Held
        ));
    }
    assert_eq!(held(&mut tables), 2, "CONTROL: a row a key held");
    assert!(tables.time_out_get(late));
    tables.lose_face_legs(ASKED_AT);
    if closes {
        tables.close_gets();
    }
    let claim = tables.take_ended_gets().expect("both gets ended");
    let picked = if closes {
        GetsPicked::Each
    } else {
        GetsPicked::Claim(claim)
    };
    let mut ender = Ender::default();
    let mut cursor = 0;
    let mut taken = Vec::new();
    while let Some(get) = tables.taken_get(picked, &mut cursor, &mut ender) {
        assert!(
            get.callback.is_some(),
            "no call of it runs, so its callback is in hand"
        );
        if get.handle == late {
            assert_eq!(
                held(&mut tables),
                2,
                "the rows lent are not free until they are given back"
            );
        }
        let keys = lent_keys(&get.held);
        let why = get
            .cut_reply(request_of(get.handle))
            .map(|reply| flat_bytes(&reply.payload));
        taken.push((get.handle, get.end, keys, why, get.more));
        tables.give_held_back(get.held);
    }
    assert_eq!(
        taken,
        [
            (
                late,
                GetFate::TimedOut,
                std::vec![
                    std::string::String::from("k/0"),
                    std::string::String::from("k/1")
                ],
                Some(b"Timeout".to_vec()),
                true
            ),
            (
                lost,
                GetFate::Lost,
                Vec::new(),
                Some(b"Link lost".to_vec()),
                false
            ),
        ],
        "what the get held in order, then why it ended"
    );
    assert_eq!(
        ender.marks,
        [GetFate::TimedOut, GetFate::Lost],
        "each marked once"
    );
    assert!(ender.short[0].has(ShortOf::TIMED_OUT));
    assert_eq!(ender.short[1], ShortOf::CUT);
    assert_eq!(held(&mut tables), 0, "every row the gets held is free");
}

/// An answer not read yet takes what it is handed or kept by in the hold that asks: the get's call
/// where none runs, so a second answer asked for before the first is admitted has a place and no call;
/// beside a call a place, till the hold has none left, and then it is left and the call's end says that
/// something waits. A link that is not the first of those that wait for the same takes neither, though it is
/// free. Nothing is taken for a get that is over, one of another kind, or a face that owes it nothing. A
/// reply admitted with the last place waits in it though the hold is full; one admitted with a place or a
/// call it does not need leaves it to its holder. What there is for an answer left says the same of each.
/// Turned red by a first answer that takes nothing, whose second is then admitted beside its call with
/// no place, by a turn that is not asked (`SessionTables::place_answer`), or by a call an answer left
/// leaves nothing to (`SessionTables::left_answer_has`).
#[cfg(feature = "storage-profile")]
#[test]
fn an_answer_takes_its_gets_call_or_a_place_beside_it_before_it_is_read() {
    use crate::answer_line::{Has, Turn, Waited};
    use crate::reply_sink::{ReplyKind, ReplyRef};
    use crate::row_callback::Finish;
    type Taken = Option<Reserved<RowCall<PendingGet<Latched, Region>>>>;
    let mut tables = keys_open(latched_tables());
    let get = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            latched(1),
        )
        .unwrap()
        .handle;
    assert!(tables.owe_leg(get, ASKED_AT, crate::get_legs::LegOwes::Final));
    let ask_in =
        |tables: &mut LatchedTables, kind, at, turn| tables.place_answer(get, kind, at, 1, turn);
    let ask = |tables: &mut LatchedTables, kind, at| ask_in(tables, kind, at, Turn::ALONE);
    let row = Waited::answer_of(get).row().expect("an answer to a get");
    let has = |tables: &mut LatchedTables| tables.left_answer_has(row, ASKED_AT);
    let of_another = Turn {
        first_of_all: false,
        ..Turn::ALONE
    };
    let behind = Turn {
        first_of_its: false,
        first_of_all: false,
    };
    let admit_of = |tables: &mut LatchedTables, face, taken: &mut Taken| {
        let reply = ReplyRef::new(0, "k/0", ReplyKind::Put, b"1");
        tables.admit_reply_placed(get, GetKind::Query, face, (None, 0), &reply, taken)
    };
    for (kind, at) in [
        (GetKind::Snapshot, ASKED_AT),
        (GetKind::Query, ASKED_AT + 1),
    ] {
        assert!(matches!(ask(&mut tables, kind, at), AnswerPlace::Unneeded));
    }
    assert_eq!(tables.left_answer_has(row, ASKED_AT + 1), Has::Unneeded);
    assert_eq!(has(&mut tables), Has::Free);
    assert!(
        matches!(
            ask_in(&mut tables, GetKind::Query, ASKED_AT, behind),
            AnswerPlace::Full
        ),
        "the call is another's that waited longer"
    );
    // Two links ask before either's answer is admitted. The call is the first's of its get, though a
    // link of another get waits longer for a place.
    let AnswerPlace::Taken(first @ Reserved::Call(_)) =
        ask_in(&mut tables, GetKind::Query, ASKED_AT, of_another)
    else {
        panic!("no call runs, so the first answer has it");
    };
    assert!(
        matches!(
            ask_in(&mut tables, GetKind::Query, ASKED_AT, of_another),
            AnswerPlace::Full
        ),
        "a place is the first's of all"
    );
    let mut places = Vec::new();
    while let AnswerPlace::Taken(taken) = ask(&mut tables, GetKind::Query, ASKED_AT) {
        assert!(matches!(taken, Reserved::Place(_)), "no second call");
        places.push(taken);
    }
    assert!(!places.is_empty(), "CONTROL: a hold with room gives places");
    let mut taken = Some(first);
    let ReplyAdmitted::Passed(Some(running)) = admit_of(&mut tables, ASKED_AT, &mut taken) else {
        panic!("handed in the call it holds");
    };
    assert!(taken.is_none());
    // The second waits in its place though the hold is full of places taken.
    let mut second = places.pop();
    assert!(matches!(
        admit_of(&mut tables, ASKED_AT, &mut second),
        ReplyAdmitted::Held
    ));
    assert!(second.is_none());
    // SAFETY: as in [`ended`].
    assert_eq!(unsafe { running.finish() }, Finish::Again, "one waits");
    // Asked while one waits and no call runs: behind it, and there is no place.
    assert!(matches!(
        ask(&mut tables, GetKind::Query, ASKED_AT),
        AnswerPlace::Full
    ));
    let waited = tables.take_waiting().expect("the second");
    // SAFETY: as above, and the row lent is read no more.
    unsafe {
        assert_eq!(waited.call.finish(), Finish::Running);
        waited.held.give_back();
    }
    // What a reply no get takes was given is left to its holder.
    let mut unused = places.pop();
    assert!(matches!(
        admit_of(&mut tables, ASKED_AT + 1, &mut unused),
        ReplyAdmitted::Dropped
    ));
    let Some(Reserved::Place(place)) = unused else {
        panic!("left to be let go of");
    };
    tables.let_go_place(place);
    let AnswerPlace::Taken(call @ Reserved::Call(_)) = ask(&mut tables, GetKind::Query, ASKED_AT)
    else {
        panic!("no call runs and none waits");
    };
    let mut unused = Some(call);
    assert!(matches!(
        admit_of(&mut tables, ASKED_AT + 1, &mut unused),
        ReplyAdmitted::Dropped
    ));
    let Some(Reserved::Call(call)) = unused else {
        panic!("left to be ended");
    };
    // An answer left while the call runs is what its end is told waits.
    assert_eq!(has(&mut tables), Has::Busy);
    // SAFETY: as above.
    assert_eq!(unsafe { call.finish() }, Finish::Again);
    assert!(tables.take_waiting().is_none(), "no reply waits");
    assert_eq!(has(&mut tables), Has::Free);
    for taken in places {
        if let Reserved::Place(place) = taken {
            tables.let_go_place(place);
        }
    }
    assert!(tables.time_out_get(get));
    assert!(matches!(
        ask(&mut tables, GetKind::Query, ASKED_AT),
        AnswerPlace::Unneeded
    ));
    assert_eq!(has(&mut tables), Has::Unneeded);
}

/// A reply let through after a message of the get's face was lost says so, whether it is handed at once or
/// waited for a call of the get that ran, and no other does: not the one that call hands, nor the next.
/// Turned red by a loss the waiting reply does not keep, or by one the call that hands what waited tells
/// of each (`SessionTables::take_waiting`).
#[cfg(feature = "reply-loss-marks")]
#[test]
fn a_loss_is_told_by_a_reply_whether_it_waited_or_not() {
    use crate::reply_sink::{LostBefore, ReplyKind, ReplyRef};
    if !MAY_TELL_CUT {
        return;
    }
    let mut tables = keys_open(latched_tables());
    let ask = PendingGetAsk {
        kind: GetKind::Query,
        accept: ReplyAcceptance::Any,
        mode: ConsolidationMode::None,
        deadline: u64::MAX,
    };
    let get = tables.begin_get(ask, latched(1)).unwrap().handle;
    assert!(tables.owe_leg(get, ASKED_AT, crate::get_legs::LegOwes::Final));
    let none = LostBefore::Nothing;
    let admit = |tables: &mut LatchedTables| {
        let reply = ReplyRef::new(0, "k/0", ReplyKind::Put, b"1");
        tables.admit_reply(get, GetKind::Query, ASKED_AT, &reply)
    };
    let passed = |tables: &mut LatchedTables| match admit(tables) {
        ReplyAdmitted::Passed(Some(call)) => call,
        _ => panic!("handed at once"),
    };
    let running = passed(&mut tables);
    // SAFETY: the tables are not moved while a call runs, here and below.
    assert_eq!(unsafe { running.row() }.after_loss(), none, "CONTROL");
    tables.miss_replies(ASKED_AT, None, 0);
    for _ in 0..2 {
        assert!(matches!(admit(&mut tables), ReplyAdmitted::Held));
    }
    // SAFETY: as above.
    assert_eq!(
        unsafe { running.row() }.after_loss(),
        none,
        "it came before"
    );
    // SAFETY: as above.
    let _ = unsafe { running.finish() };
    let mut said = Vec::new();
    while let Some(waited) = tables.take_waiting() {
        // SAFETY: as above, and the rows lent are read no more past their giving back.
        unsafe {
            assert_eq!(waited.call.row().after_loss(), none);
            waited
                .held
                .each(|reply| said.push(reply.record(0).after_loss));
            let _ = waited.call.finish();
            waited.held.give_back();
        }
    }
    let any = LostBefore::OfAny;
    assert_eq!(said, [any, none], "the one after the loss alone");
    tables.miss_replies(ASKED_AT, None, 0);
    for after in [any, none] {
        let call = passed(&mut tables);
        // SAFETY: as above.
        unsafe {
            assert_eq!(call.row().after_loss(), after);
            let _ = call.finish();
        }
    }
}

/// What the queries of a column were answered by one face is told of that face alone: whole once it owes
/// none of them, whatever another owes or lost, and once no call hands or is waited for by a reply. One
/// of another owner is not read. Turned red by an answer told of before each reply of it was handed, or
/// held up by another face's.
#[cfg(feature = "reply-loss-marks")]
#[test]
fn a_face_is_heard_apart_from_every_other() {
    use crate::get_legs::LegOwes;
    use crate::reply_sink::{ReplyKind, ReplyRef};
    const HEARD: usize = 3;
    const SILENT: usize = 5;
    const LOST: usize = 7;
    /// The tag of a link's peer.
    const LINK: u64 = 0;
    let mut tables = keys_open(latched_tables());
    let place = 7u32;
    let column = GetsOwner::of_column(&place, 100);
    let ask = |tables: &mut LatchedTables, owner| {
        let get = tables
            .reserve_get(&PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            })
            .unwrap()
            .fill(latched(1), false, owner, &[], GetArrival::default())
            .0
            .handle;
        for at in [HEARD, SILENT, LOST] {
            assert!(tables.owe_leg(get, at, LegOwes::Final));
        }
        get
    };
    let (first, second) = (
        ask(&mut tables, Some(column)),
        ask(&mut tables, Some(column)),
    );
    let program = ask(&mut tables, None);
    assert!(tables.is_columns_query(first) && !tables.is_columns_query(program));
    assert_eq!(tables.heard_of_face(column, HEARD, LINK), FaceHeard::InPart);
    assert_eq!(tables.answer_leg(first, HEARD), Some(LegEnded::Owed));
    assert_eq!(
        tables.heard_of_face(column, HEARD, LINK),
        FaceHeard::InPart,
        "it owes the other"
    );
    assert_eq!(tables.answer_leg(second, HEARD), Some(LegEnded::Owed));
    assert_eq!(tables.heard_of_face(column, HEARD, LINK), FaceHeard::Whole);
    tables.lose_face_legs(LOST);
    assert_eq!(tables.heard_of_face(column, HEARD, LINK), FaceHeard::Whole);
    assert_eq!(
        tables.heard_of_face(column, SILENT, LINK),
        FaceHeard::InPart
    );

    let admit = |tables: &mut LatchedTables| {
        let reply = ReplyRef::new(0, "k", ReplyKind::Put, b"1");
        tables.admit_reply(first, GetKind::Query, SILENT, &reply)
    };
    let ReplyAdmitted::Passed(Some(call)) = admit(&mut tables) else {
        panic!("CONTROL: no call runs, so the reply is handed at once");
    };
    assert_eq!(
        tables.heard_of_face(column, HEARD, LINK),
        FaceHeard::BehindACall
    );
    assert!(matches!(admit(&mut tables), ReplyAdmitted::Held));
    // SAFETY: as in [`ended`].
    assert_eq!(
        unsafe { call.finish() },
        crate::row_callback::Finish::Again,
        "one waits"
    );
    assert_eq!(
        tables.heard_of_face(column, HEARD, LINK),
        FaceHeard::BehindACall
    );
    let waited = tables.take_waiting().expect("the one that waited");
    assert_eq!(
        tables.heard_of_face(column, HEARD, LINK),
        FaceHeard::BehindACall
    );
    // SAFETY: as above, and the row lent is read no more.
    unsafe {
        let end = waited.call.finish();
        assert_eq!(end, crate::row_callback::Finish::Again, "asked beside it");
        waited.held.give_back();
    }
    assert_eq!(tables.heard_of_face(column, HEARD, LINK), FaceHeard::Whole);
}

/// A query that ended and whose end is not told yet is short of the faces that owed it alone: one that
/// answered is told apart from one that did not, whether the query was answered or ran out of its time.
/// Nothing a face answered is whole until that end is told. Turned red by an untold end read as an
/// answer of every face still to come, or as one of none (`SessionTables::heard_of_face`).
#[cfg(feature = "reply-loss-marks")]
#[test]
fn a_query_that_ended_untold_is_short_of_who_owed_it_alone() {
    use crate::get_legs::LegOwes;
    const HEARD: usize = 3;
    const OWES: usize = 5;
    const LINK: u64 = 0;
    let mut tables = keys_open(latched_tables());
    let place = 7u32;
    let column = GetsOwner::of_column(&place, 100);
    let ask = |tables: &mut LatchedTables, faces: &[usize]| {
        let get = tables
            .reserve_get(&PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            })
            .unwrap()
            .fill(latched(1), false, Some(column), &[], GetArrival::default())
            .0
            .handle;
        for &at in faces {
            assert!(tables.owe_leg(get, at, LegOwes::Final));
        }
        get
    };
    let over = ask(&mut tables, &[HEARD]);
    assert_eq!(tables.heard_of_face(column, HEARD, LINK), FaceHeard::InPart);
    assert_eq!(tables.answer_leg(over, HEARD), Some(LegEnded::Over));
    assert_eq!(tables.heard_of_face(column, HEARD, LINK), FaceHeard::Untold);
    let timed_out = ask(&mut tables, &[HEARD, OWES]);
    assert_eq!(tables.answer_leg(timed_out, HEARD), Some(LegEnded::Owed));
    for ends in [false, true] {
        assert_eq!(ends, ends && tables.time_out_get(timed_out));
        let heard = [HEARD, OWES].map(|at| tables.heard_of_face(column, at, LINK));
        assert_eq!(heard, [FaceHeard::Untold, FaceHeard::InPart], "{ends}");
    }
}

/// Nothing a face answered is whole to a column whose query lacks a part of an answer, a face not asked
/// or a reply lost, though a link lost before cut the query first. The CONTROL is the lost link alone.
/// Turned red by the first cut read as the only one (`GetRow::cut`).
#[cfg(feature = "reply-loss-marks")]
#[test]
fn a_part_of_an_answer_lost_is_not_hidden_by_a_link_lost_before() {
    use crate::get_legs::LegOwes;
    /// The tag of a link's peer.
    const LINK: u64 = 0;
    let place = 7u32;
    let column = GetsOwner::of_column(&place, 100);
    for lost in [false, true] {
        let mut tables = keys_open(of_build::<Calls>());
        let get = tables
            .reserve_get(&PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            })
            .unwrap()
            .fill(1, false, Some(column), &[], GetArrival::default())
            .0
            .handle;
        for at in [3, 5, 7] {
            assert!(tables.owe_leg(get, at, LegOwes::Final));
        }
        tables.lose_face_legs(7);
        if lost {
            tables.lose_reply(get, GetKind::Query, 3, None);
        }
        assert_eq!(tables.answer_leg(get, 3), Some(LegEnded::Owed));
        let heard = if lost {
            FaceHeard::Holed
        } else {
            FaceHeard::Whole
        };
        assert_eq!(tables.heard_of_face(column, 3, LINK), heard);
        // Of one that owes its end that is what is told.
        assert_eq!(tables.heard_of_face(column, 5, LINK), FaceHeard::InPart);
        assert_eq!(tables.answer_leg(get, 5), Some(LegEnded::Over));
        assert_eq!(
            tables.kept_pending_get(get).map(|row| row.fate()),
            Some(GetFate::Lost),
            "what cut it first"
        );
    }
}

/// A get left out of the links that had no room goes on owing them as if they were asked: a loss of one
/// cuts those that wait for it and no other, and room on any of them ends the wait of each get that owes
/// one, told of both. One whose time passed first is told of a node not asked beside. The CONTROL
/// is a get that waits for none. Turned red by a loss told to a get left out of another link
/// (`SessionTables::lose_face_legs`), or by one of the two hiding the other (`GetRow::short`).
#[cfg(feature = "reply-loss-marks")]
#[test]
fn a_loss_is_told_by_the_gets_left_out_of_that_link_alone() {
    use crate::get_legs::LegOwes;
    if !MAY_TELL_CUT {
        return;
    }
    const FIRST: u64 = 1 << 5;
    const BOTH: u64 = FIRST | 1 << 7;
    let mut tables = keys_open(of_build::<Calls>());
    let ask = PendingGetAsk {
        kind: GetKind::Query,
        accept: ReplyAcceptance::Any,
        mode: ConsolidationMode::None,
        deadline: u64::MAX,
    };
    let mut asked = |of: u32, at: &[usize]| {
        let get = tables.begin_get(ask, of).unwrap().handle;
        for &at in at {
            assert!(tables.owe_leg(get, at, LegOwes::Final));
        }
        get
    };
    let (one, two) = (asked(1, &[3, 5]), asked(2, &[3, 5, 7]));
    let (due, none) = (asked(3, &[5]), asked(4, &[3, 7]));
    tables.wait_for_room(one, &[FIRST]);
    tables.wait_for_room(two, &[BOTH]);
    tables.wait_for_room(due, &[FIRST]);
    for get in [one, two, none] {
        assert_eq!(tables.answer_leg(get, 3), Some(LegEnded::Owed));
    }
    assert!(tables.time_out_get(due));
    tables.lose_face_legs(7);
    let fate = |tables: &Tables, get| tables.kept_pending_get(get).map(|row| row.fate());
    assert_eq!(fate(&tables, none), Some(GetFate::Lost), "CONTROL");
    for get in [one, two] {
        assert_eq!(fate(&tables, get), Some(GetFate::Standing));
    }
    tables.links_have_room(&[FIRST]);
    let claim = tables.take_ended_gets().expect("each ended");
    let (mut ender, mut cursor, mut ended) = (Ender::default(), 0, Vec::new());
    while let Some(get) = tables.taken_get(GetsPicked::Claim(claim), &mut cursor, &mut ender) {
        ended.push(get.handle);
    }
    let short = |get| {
        let at = ended.iter().position(|ended| *ended == get);
        ender.short[at.expect("it ended")]
    };
    assert_eq!(short(one), ShortOf::UNASKED);
    assert_eq!(short(two), ShortOf::UNASKED.with(ShortOf::CUT));
    assert_eq!(short(due), ShortOf::TIMED_OUT.with(ShortOf::UNASKED));
    assert_eq!(short(none), ShortOf::CUT);
}

/// A get left out of links with no room keeps the leg of each to its end, which names those that still
/// stand and none that went, whenever it went: before the asked ones were done, or with the get ended
/// and not taken yet, beside the word that a node was lost. Room of one link ends no get that waits for
/// another alone. The CONTROL is a get that timed out, whose silent face is told apart from the ones never
/// asked. Turned red by a leg taken back as its link has room (`SessionTables::links_have_room`), by an
/// end that waits for the legs of such links (`SessionTables::end_unasked`), or by a loss an ended get is
/// not told of (`SessionTables::lose_face_legs`).
#[cfg(feature = "reply-loss-marks")]
#[test]
fn a_loss_is_told_by_the_legs_a_get_ends_with() {
    use crate::get_legs::{LegColumn, LegOwes};
    if !MAY_TELL_CUT {
        return;
    }
    const FIRST: u64 = 1 << 5;
    const LAST: u64 = 1 << 7;
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Goes {
        Never,
        BeforeTheEnd,
        AfterTheEnd,
        TimedOut,
    }
    for goes in [
        Goes::Never,
        Goes::BeforeTheEnd,
        Goes::AfterTheEnd,
        Goes::TimedOut,
    ] {
        let mut tables = keys_open(of_build::<Calls>());
        let ask = PendingGetAsk {
            kind: GetKind::Query,
            accept: ReplyAcceptance::Any,
            mode: ConsolidationMode::None,
            deadline: u64::MAX,
        };
        let mut asked = |of: u32, at: &[usize]| {
            let get = tables.begin_get(ask, of).unwrap().handle;
            for &at in at {
                assert!(tables.owe_leg(get, at, LegOwes::Final));
            }
            get
        };
        let (get, other) = (asked(1, &[3, 5, 7]), asked(2, &[7]));
        tables.wait_for_room(get, &[FIRST | LAST]);
        tables.wait_for_room(other, &[LAST]);
        assert_eq!(tables.unasked_links().links(), [FIRST | LAST]);
        tables.links_have_room(&[FIRST]);
        let stands = |tables: &Tables, get| {
            tables.kept_pending_get(get).map(|row| row.fate()) == Some(GetFate::Standing)
        };
        assert!(stands(&tables, get), "{goes:?}: one it was asked of owes");
        assert!(stands(&tables, other), "{goes:?}: its own link has none");
        if goes == Goes::BeforeTheEnd {
            tables.lose_face_legs(5);
        }
        if goes == Goes::TimedOut {
            assert!(tables.time_out_get(get));
        } else {
            assert_eq!(tables.answer_leg(get, 3), Some(LegEnded::Over));
        }
        if goes == Goes::AfterTheEnd {
            tables.lose_face_legs(5);
        }
        assert!(stands(&tables, other), "{goes:?}");

        let claim = tables.take_ended_gets().expect("it ended");
        let mut ender = Ender::default();
        let taken = (tables.taken_get(GetsPicked::Claim(claim), &mut 0, &mut ender))
            .expect("the one that ended");
        assert_eq!(taken.handle, get);
        let (asked, unasked, short) = match goes {
            Goes::Never => (0, FIRST | LAST, ShortOf::UNASKED),
            Goes::BeforeTheEnd | Goes::AfterTheEnd => {
                (0, LAST, ShortOf::UNASKED.with(ShortOf::CUT))
            }
            Goes::TimedOut => (
                1 << 3,
                FIRST | LAST,
                ShortOf::UNASKED.with(ShortOf::TIMED_OUT),
            ),
        };
        assert_eq!(taken.asked.links(), [asked], "{goes:?}");
        assert_eq!(taken.unasked.links(), [unasked], "{goes:?}");
        assert_eq!(ender.short, [short], "{goes:?}");
        assert_eq!(tables.unasked_links().links(), [LAST], "{goes:?}");
    }
}

/// A link that had no room for a get's request keeps no narrow id back at the end of that get, as no
/// Final of it is to come, and one that took it before it filled up keeps it as any other does. Turned red
/// by the leg of a link never asked counted (`SessionTables::retire_entry`), or by one that was asked
/// taken for such a one (`SessionTables::wait_for_room`).
#[cfg(feature = "reply-loss-marks")]
#[test]
fn a_loss_is_told_by_no_narrow_id_of_a_link_never_asked() {
    use crate::get_legs::LegOwes;
    use crate::wire_id::RequestIdBits;
    const FIRST: u64 = 1 << 5;
    const LAST: u64 = 1 << 7;
    let round = usize::from(u8::MAX);
    let mut tables = roomy_tables();
    tables.keep_requests_to(RequestIdBits::Eight);
    let ends = |tables: &mut LatchedTables, get: GetBegun| {
        assert!(tables.time_out_get(get.handle));
        let claim = tables.take_ended_gets().expect("it ended");
        let mut ender = Ender::default();
        let taken = tables.taken_get(GetsPicked::Claim(claim), &mut 0, &mut ender);
        assert!(taken.is_some());
        let short = ShortOf::TIMED_OUT.with(ShortOf::UNASKED);
        assert_eq!(ender.short, [short], "a link it was not asked of");
    };
    let get = narrow_query(&mut tables, 3).expect("the first");
    assert!(tables.owe_leg(get.handle, 5, LegOwes::Final));
    tables.wait_for_room(get.handle, &[FIRST]);
    ends(&mut tables, get);
    assert!(
        !answered_ids(&mut tables, 3, round).contains(&get.asked),
        "CONTROL: the other took it"
    );
    assert_eq!(final_comes(&mut tables, get.asked, 3), None);
    assert!(answered_ids(&mut tables, 3, round).contains(&get.asked));

    for asked_first in [true, false] {
        let get = narrow_query(&mut tables, 5).expect("another");
        assert!(tables.owe_leg(get.handle, 7, LegOwes::Final));
        let other = narrow_query(&mut tables, 5).expect("one beside");
        if asked_first {
            // The other finds the link full after this one was asked of it.
            tables.wait_for_room(get.handle, &[LAST]);
            tables.wait_for_room(other.handle, &[FIRST]);
        } else {
            // It was full for the other already, and took this one's.
            tables.wait_for_room(other.handle, &[FIRST]);
            tables.wait_for_room(get.handle, &[LAST]);
        }
        ends(&mut tables, other);
        ends(&mut tables, get);
        assert!(!answered_ids(&mut tables, 3, round).contains(&get.asked));
        assert_eq!(final_comes(&mut tables, get.asked, 5), None);
        assert!(answered_ids(&mut tables, 3, round).contains(&get.asked));
    }
}

/// A reply let through while a call of its get runs waits for that call's end, which answers that
/// more is owed, and is then taken with those that came after it, in their order, in one call; a
/// get ended meanwhile is left to the taker, and handed its end after them. The CONTROL is the first
/// reply, handed at once. Turned red by an admission that begins a second call beside the running one
/// (`SessionTables::admit_reply`), by one that passes a reply those waiting stand before, and by a
/// take that ends a get whose replies still wait (`SessionTables::left_to_its_call`).
#[cfg(feature = "storage-profile")]
#[test]
fn a_reply_beside_a_running_call_waits_for_its_end() {
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let mut tables = keys_open(latched_tables());
    let get = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            latched(1),
        )
        .unwrap()
        .handle;
    assert!(tables.owe_leg(get, ASKED_AT, crate::get_legs::LegOwes::Final));
    let admit = |tables: &mut LatchedTables, key: &str| {
        tables.admit_reply(
            get,
            GetKind::Query,
            ASKED_AT,
            &ReplyRef::new(0, key, ReplyKind::Put, b"1"),
        )
    };
    let ReplyAdmitted::Passed(Some(first)) = admit(&mut tables, "k/0") else {
        panic!("CONTROL: no call runs, so the reply is handed at once");
    };
    assert!(tables.take_waiting().is_none(), "nothing waits");
    for key in ["k/1", "k/2"] {
        assert!(matches!(admit(&mut tables, key), ReplyAdmitted::Held));
    }
    assert!(
        tables.take_waiting().is_none(),
        "the call they wait for still runs"
    );
    // SAFETY: as in [`ended`].
    let first = unsafe { first.finish() };
    assert_eq!(
        first,
        crate::row_callback::Finish::Again,
        "the end is told that more came"
    );
    assert!(
        matches!(admit(&mut tables, "k/3"), ReplyAdmitted::Held),
        "behind those that wait"
    );
    assert!(tables.time_out_get(get));
    let claim = tables.take_ended_gets().expect("the get ended");
    assert!(
        tables
            .taken_get(GetsPicked::Claim(claim), &mut 0, &mut Ender::default())
            .is_none(),
        "its replies are handed before its end"
    );
    let mut keys = Vec::new();
    while let Some(waited) = tables.take_waiting() {
        assert_eq!(waited.handle, get);
        assert!(tables.take_waiting().is_none(), "one call at a time");
        let before = keys.len();
        // SAFETY: the tables are not reached while the rows are read, nor the rows after.
        unsafe {
            waited.held.each(|row| {
                keys.push(std::string::String::from(
                    row.record(request_of(get)).keyexpr,
                ))
            });
            waited.held.give_back();
        }
        assert_eq!(keys.len(), before + 1, "a reply a call");
        let _ = ended(waited.call);
    }
    assert_eq!(keys, ["k/1", "k/2", "k/3"]);
    let left = tables.take_left_gets().expect("its end was left");
    let taken = tables
        .taken_get(GetsPicked::Claim(left), &mut 0, &mut Ender::default())
        .expect("nothing is before its end now");
    assert!(taken.callback.is_some());
    assert_eq!(taken.end, GetFate::TimedOut);
}

/// The replies of two gets wait, and each get is brought another while its call hands one: the gets are
/// served by turns, so one that is never done holds the other's back for one call. Turned red by a take
/// that looks for a get from the table's first row each time (`SessionTables::take_waiting`).
#[cfg(feature = "storage-profile")]
#[test]
fn gets_whose_replies_wait_are_served_by_turns() {
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let mut tables = keys_open(latched_tables());
    let admit = |tables: &mut LatchedTables, get| {
        let reply = ReplyRef::new(0, "k", ReplyKind::Put, b"1");
        tables.admit_reply(get, GetKind::Query, ASKED_AT, &reply)
    };
    let gets = [1, 2].map(|callback| {
        let ask = PendingGetAsk {
            kind: GetKind::Query,
            accept: ReplyAcceptance::Any,
            mode: ConsolidationMode::None,
            deadline: u64::MAX,
        };
        let get = tables.begin_get(ask, latched(callback)).unwrap().handle;
        assert!(tables.owe_leg(get, ASKED_AT, crate::get_legs::LegOwes::Final));
        get
    });
    for get in gets {
        let ReplyAdmitted::Passed(Some(first)) = admit(&mut tables, get) else {
            panic!("CONTROL: no call of the get runs");
        };
        assert!(matches!(admit(&mut tables, get), ReplyAdmitted::Held));
        let _ = ended(first);
    }
    let served: Vec<_> = (0..6)
        .map(|_| {
            let waited = tables.take_waiting().expect("each get has one that waits");
            let get = waited.handle;
            assert!(
                matches!(admit(&mut tables, get), ReplyAdmitted::Held),
                "brought another meanwhile"
            );
            // SAFETY: no row is read.
            unsafe { waited.held.give_back() };
            let _ = ended(waited.call);
            gets.iter().position(|&one| one == get)
        })
        .collect();
    assert_eq!(served, [0, 1, 0, 1, 0, 1].map(Some));
}

/// A reply with no room to wait for its get's running call is let go of, and the get is told so by
/// one error once its Finals came, a link lost after it telling nothing more; one its deadline ended
/// is told of that alone. Turned red by a loss that marks nothing (`SessionTables::admit_reply`), by
/// a later cut told in its place, or by a deadline that does not take its place.
#[cfg(feature = "storage-profile")]
#[test]
fn a_reply_with_no_room_to_wait_is_told_of_at_the_gets_end() {
    use crate::reply_sink::{ReplyKind, ReplyRef};
    #[derive(Clone, Copy)]
    enum Ends {
        Answered,
        LinkLost,
        TimedOut,
    }
    let told = |ends| {
        let mut tables = keys_open(latched_tables());
        let get = tables
            .begin_get(
                PendingGetAsk {
                    kind: GetKind::Query,
                    accept: ReplyAcceptance::Any,
                    mode: ConsolidationMode::None,
                    deadline: u64::MAX,
                },
                latched(1),
            )
            .unwrap()
            .handle;
        assert!(tables.owe_leg(get, ASKED_AT, crate::get_legs::LegOwes::Final));
        let running = tables.begin_reply(get).expect("a call of the get");
        let reply = ReplyRef::new(0, "k", ReplyKind::Put, b"1");
        for _ in 0..crate::reply_hold::HELD_ROWS {
            assert!(matches!(
                tables.admit_reply(get, GetKind::Query, ASKED_AT, &reply),
                ReplyAdmitted::Held
            ));
        }
        assert!(matches!(
            tables.admit_reply(get, GetKind::Query, ASKED_AT, &reply),
            ReplyAdmitted::Lost
        ));
        match ends {
            Ends::Answered => {
                assert_eq!(tables.answer_leg(get, ASKED_AT), Some(LegEnded::Over));
            }
            Ends::LinkLost => {
                tables.lose_face_legs(ASKED_AT);
            }
            Ends::TimedOut => assert!(tables.time_out_get(get)),
        }
        let _ = ended(running);
        let mut waited = 0;
        while let Some(one) = tables.take_waiting() {
            // SAFETY: no row is read.
            unsafe { one.held.give_back() };
            let _ = ended(one.call);
            waited += 1;
        }
        assert_eq!(waited, crate::reply_hold::HELD_ROWS, "those that had room");
        let claim = tables.take_ended_gets().expect("the get ended");
        let taken = tables
            .taken_get(GetsPicked::Claim(claim), &mut 0, &mut Ender::default())
            .expect("no call of it runs");
        taken
            .cut_reply(request_of(get))
            .map(|reply| flat_bytes(&reply.payload))
    };
    let lost = crate::session_tables::get_row::MAY_TELL_CUT.then(|| b"Reply lost".to_vec());
    assert_eq!(told(Ends::Answered), lost);
    assert_eq!(told(Ends::LinkLost), lost);
    assert_eq!(told(Ends::TimedOut), Some(b"Timeout".to_vec()));
}

/// The tokens a snapshot's issue left are found once no call of it runs, and the last handed end
/// the legs they are owed on, the session's own first and then the peers', which one that left none keeps
/// for its issue; a snapshot that ended meanwhile leaves none. Turned red by a mark nobody reads
/// (`SessionTables::next_tokens_left`), by one found beside the call that runs, or by a leg ended
/// for a snapshot that left none (`SessionTables::own_tokens_over`).
#[cfg(all(feature = "storage-profile", feature = "liveliness-get"))]
#[test]
fn tokens_left_by_the_issue_are_found_as_the_call_ends() {
    let (own_at, known_at) = (ASKED_AT + 1, ASKED_AT + 2);
    let mut tables = keys_open(latched_tables());
    let begun = |tables: &mut LatchedTables| {
        let get = tables
            .begin_get(
                PendingGetAsk {
                    kind: GetKind::Snapshot,
                    accept: ReplyAcceptance::Matching("k"),
                    mode: ConsolidationMode::None,
                    deadline: u64::MAX,
                },
                latched(1),
            )
            .expect("a snapshot's row")
            .handle;
        for at in [ASKED_AT, own_at, known_at] {
            assert!(tables.owe_leg(get, at, crate::get_legs::LegOwes::Final));
        }
        tables.answer_by_own_tokens(get, Some(0));
        get
    };
    let left = begun(&mut tables);
    let running = tables.begin_reply(left).expect("a call of the get");
    assert_eq!(tables.next_tokens_left(), None, "none was left yet");
    tables.leave_tokens(left);
    assert_eq!(tables.next_tokens_left(), None, "beside its call");
    let _ = ended(running);
    let interest = tables.snapshot_interest(left).expect("a snapshot");
    assert_eq!(tables.next_tokens_left(), Some((interest, left)));
    assert_eq!(tables.own_tokens_over(left, own_at), Some(LegEnded::Owed));
    assert_eq!(
        tables.next_tokens_left(),
        Some((interest, left)),
        "a peer's are still to be handed"
    );
    assert_eq!(
        tables.left_tokens_over(left, &[1 << known_at]),
        Some(LegEnded::Owed)
    );
    assert_eq!(tables.next_tokens_left(), None, "all were handed");
    assert_eq!(tables.answer_leg(left, ASKED_AT), Some(LegEnded::Over));

    let kept = begun(&mut tables);
    assert_eq!(tables.own_tokens_over(kept, own_at), None);
    assert_eq!(tables.answer_leg(kept, ASKED_AT), Some(LegEnded::Owed));

    let ends = begun(&mut tables);
    tables.leave_tokens(ends);
    assert!(tables.time_out_get(ends));
    assert_eq!(tables.next_tokens_left(), None, "it ended meanwhile");
}

/// The tokens a peer's tables hold for a snapshot are handed in one call, begun where none of it runs;
/// beside one that runs they are left, and that call is told so as it ends; and a snapshot that ended is
/// begun none. Turned red by a call begun beside another (`SessionTables::begin_tokens`), by tokens refused a
/// call and left to nobody, or by a call that ends told of nothing.
#[cfg(all(feature = "storage-profile", feature = "liveliness-get"))]
#[test]
fn the_tokens_of_a_peers_tables_take_one_call_or_are_left_to_the_one_that_runs() {
    let mut tables = keys_open(latched_tables());
    let get = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Snapshot,
                accept: ReplyAcceptance::Unjudged("k"),
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            latched(1),
        )
        .expect("a snapshot's row")
        .handle;
    assert!(tables.owe_leg(get, ASKED_AT, crate::get_legs::LegOwes::Final));
    let AnswerPlace::Taken(Reserved::Call(call)) = tables.begin_tokens(get) else {
        panic!("no call of it runs");
    };
    assert!(matches!(tables.begin_tokens(get), AnswerPlace::Full));
    assert_eq!(tables.next_tokens_left(), None, "beside the call that runs");
    // SAFETY: the tables were not moved while the call ran.
    let end = unsafe { call.finish() };
    assert_eq!(end, crate::row_callback::Finish::Again, "told of them");
    assert_eq!(tables.next_tokens_left().map(|(_, left)| left), Some(get));
    assert_eq!(
        tables.left_tokens_over(get, &[1 << ASKED_AT]),
        Some(LegEnded::Over)
    );
    assert!(matches!(tables.begin_tokens(get), AnswerPlace::Unneeded));
}

/// The tokens left to a call are handed though another call of the snapshot began as that one ended,
/// before its maker looked for them: the second is told to look as it ends. Turned red by a look that
/// passes over a snapshot whose call runs and tells that call nothing (`SessionTables::next_tokens_left`):
/// the leg they are owed on then ends by the get's deadline alone.
#[cfg(all(feature = "storage-profile", feature = "liveliness-get"))]
#[test]
fn the_tokens_left_to_a_call_outlive_the_next_call_that_began_before_they_were_looked_for() {
    use crate::row_callback::Finish;
    let mut tables = keys_open(latched_tables());
    let get = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Snapshot,
                accept: ReplyAcceptance::Unjudged("k"),
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            latched(1),
        )
        .expect("a snapshot's row")
        .handle;
    for at in [ASKED_AT, ASKED_AT + 1] {
        assert!(tables.owe_leg(get, at, crate::get_legs::LegOwes::Final));
    }
    let first = tables.begin_reply(get).expect("a peer's answer");
    assert!(matches!(tables.begin_tokens(get), AnswerPlace::Full));
    // SAFETY: the tables were not moved while the call ran.
    assert_eq!(unsafe { first.finish() }, Finish::Again);
    let second = tables.begin_reply(get).expect("another peer's");
    assert_eq!(tables.next_tokens_left(), None, "beside the second");
    assert_eq!(tables.answer_leg(get, ASKED_AT), Some(LegEnded::Owed));
    // SAFETY: as above.
    assert_eq!(unsafe { second.finish() }, Finish::Again, "told of them");
    assert_eq!(tables.next_tokens_left().map(|(_, left)| left), Some(get));
    assert_eq!(
        tables.left_tokens_over(get, &[1 << (ASKED_AT + 1)]),
        Some(LegEnded::Over)
    );
}

/// A get is told at its end that a reply was lost where a face that owes it an answer lost one, and is
/// not where that was no answer to it: of another kind, or of a face it was not asked of, or one that
/// ended its answer already; and so is one asked under a narrow id. Turned red by a loss that asks
/// nothing of the get's row, or that reads the row the id's word names alone
/// (`SessionTables::lose_reply`).
#[cfg(feature = "storage-profile")]
#[test]
fn a_get_is_told_of_a_reply_lost_by_a_face_that_owes_it() {
    let told = |narrow, answers, at| {
        let mut tables = keys_open(roomy_tables());
        if narrow {
            tables.keep_requests_to(crate::wire_id::RequestIdBits::Eight);
        }
        let begun = tables
            .begin_get(
                PendingGetAsk {
                    kind: GetKind::Query,
                    accept: ReplyAcceptance::Any,
                    mode: ConsolidationMode::None,
                    deadline: u64::MAX,
                },
                latched(1),
            )
            .unwrap();
        let get = begun.handle;
        let named = get_of_request(begun.asked).expect("an id that names a row");
        assert_eq!(named != get, narrow, "CONTROL: the id its row makes");
        assert!(tables.owe_leg(get, ASKED_AT, crate::get_legs::LegOwes::Final));
        tables.lose_reply(named, answers, at, None);
        assert_eq!(tables.answer_leg(get, ASKED_AT), Some(LegEnded::Over));
        tables.lose_reply(named, GetKind::Query, ASKED_AT, None);
        let claim = tables.take_ended_gets().expect("the get ended");
        let taken = tables
            .taken_get(GetsPicked::Claim(claim), &mut 0, &mut Ender::default())
            .expect("no call of it runs");
        taken
            .cut_reply(request_of(get))
            .map(|reply| flat_bytes(&reply.payload))
    };
    let lost = crate::session_tables::get_row::MAY_TELL_CUT.then(|| b"Reply lost".to_vec());
    for narrow in [false, true] {
        assert_eq!(told(narrow, GetKind::Query, ASKED_AT), lost, "{narrow}");
        assert_eq!(told(narrow, GetKind::Query, ASKED_AT + 1), None);
        #[cfg(feature = "liveliness-get")]
        assert_eq!(told(narrow, GetKind::Snapshot, ASKED_AT), None);
    }
}

/// What one member of a group lost is told with that one's next reply, of its node alone, and with no
/// other's. From the first reply on that is of another node than the member that sends it, it is told with
/// the next of anyone's, and what was lost before that first one again. One no reply came after is told at the get's end as one that may have been
/// the last. Turned red by a loss of one member told with another's reply (`GetRow::lose_reply`), by one
/// kept apart though a member answers for others (`GetRow::passes_loss`), or by an end that forgets it
/// (`GetRow::joins_losses`).
#[cfg(all(feature = "reply-loss-marks", feature = "session-multicast"))]
#[test]
fn what_one_member_lost_is_told_with_its_next_reply_alone() {
    use crate::reply_sink::{LostBefore, ReplyKind, ReplyRef};
    use LostBefore::{Nothing, OfAny, OfResponder};
    if !MAY_TELL_CUT {
        return;
    }
    const LOSES: u64 = 1;
    const OTHER: u64 = 2;
    let begin = |tables: &mut LatchedTables| {
        let ask = PendingGetAsk {
            kind: GetKind::Query,
            accept: ReplyAcceptance::Any,
            mode: ConsolidationMode::None,
            deadline: u64::MAX,
        };
        let get = tables.begin_get(ask, latched(1)).unwrap().handle;
        assert!(tables.owe_members(get, ASKED_AT, 2, [LOSES, OTHER].into_iter()));
        get
    };
    // What the member `from` answers with of the node `of`, and what is told before it.
    let answer = |tables: &mut LatchedTables, get, from: u64, of: Option<u8>| {
        let (member, of) = ([from as u8], of.map(|of| [of]));
        let mut reply = ReplyRef::new(0, "k/0", ReplyKind::Put, b"1");
        reply.timestamp =
            (of.as_ref()).map(|zid| crate::reply_stage::TimestampParts { time: 1, zid });
        let from = (Some(&member[..]), from);
        match tables.admit_reply_from(get, GetKind::Query, ASKED_AT, from, &reply) {
            // SAFETY: the tables are not moved while the call runs.
            ReplyAdmitted::Passed(Some(call)) => unsafe {
                let after = call.row().after_loss();
                let _ = call.finish();
                after
            },
            _ => panic!("handed at once"),
        }
    };
    let mut tables = keys_open(latched_tables());
    let get = begin(&mut tables);
    assert_eq!(answer(&mut tables, get, OTHER, Some(2)), Nothing, "CONTROL");
    tables.miss_replies(ASKED_AT, None, LOSES);
    assert_eq!(
        answer(&mut tables, get, OTHER, Some(2)),
        Nothing,
        "another's"
    );
    assert_eq!(answer(&mut tables, get, LOSES, Some(1)), OfResponder);
    assert_eq!(
        answer(&mut tables, get, LOSES, Some(1)),
        Nothing,
        "told once"
    );
    // One that says nothing of whose it is names no node the loss is of.
    tables.miss_replies(ASKED_AT, None, LOSES);
    assert_eq!(answer(&mut tables, get, LOSES, None), OfAny);
    assert_eq!(
        answer(&mut tables, get, OTHER, Some(9)),
        OfAny,
        "told again"
    );
    assert_eq!(
        answer(&mut tables, get, OTHER, Some(9)),
        Nothing,
        "and once"
    );
    tables.miss_replies(ASKED_AT, None, LOSES);
    assert_eq!(
        answer(&mut tables, get, OTHER, Some(2)),
        OfAny,
        "of any node's"
    );

    for (followed, ends) in [(true, ShortOf::HOLED_EARLIER), (false, ShortOf::HOLED)] {
        let mut tables = keys_open(latched_tables());
        let get = begin(&mut tables);
        tables.miss_replies(ASKED_AT, None, LOSES);
        if followed {
            assert_eq!(answer(&mut tables, get, LOSES, Some(1)), OfResponder);
        }
        assert_eq!(answer(&mut tables, get, OTHER, Some(2)), Nothing);
        assert_eq!(tables.answer_leg(get, ASKED_AT), Some(LegEnded::Owed));
        assert_eq!(tables.answer_leg(get, ASKED_AT), Some(LegEnded::Over));
        let claim = tables.take_ended_gets().expect("the get ended");
        let mut ender = Ender::default();
        let _ = tables.taken_get(GetsPicked::Claim(claim), &mut 0, &mut ender);
        assert_eq!(ender.short, [ends], "followed {followed}");
    }
}

/// Every standing get a face owes an answer is told at its end that a reply was lost where the face
/// lost messages nobody knows the kind of; a get it was not asked, or whose answer it ended already,
/// is not. Turned red by a loss that marks the first get it finds alone, or one the face owes nothing
/// (`SessionTables::miss_replies`).
#[cfg(feature = "storage-profile")]
#[test]
fn each_get_a_face_owes_is_told_of_messages_it_lost() {
    let mut tables = keys_open(latched_tables());
    let mut begin = |n: u32, at: usize| {
        let get = tables
            .begin_get(
                PendingGetAsk {
                    kind: GetKind::Query,
                    accept: ReplyAcceptance::Any,
                    mode: ConsolidationMode::None,
                    deadline: u64::MAX,
                },
                latched(n),
            )
            .unwrap()
            .handle;
        assert!(tables.owe_leg(get, at, crate::get_legs::LegOwes::Final));
        get
    };
    let gets = [
        (begin(1, ASKED_AT), ASKED_AT),
        (begin(2, ASKED_AT + 1), ASKED_AT + 1),
        (begin(3, ASKED_AT), ASKED_AT),
    ];
    tables.miss_replies(ASKED_AT, None, 0);
    let told = gets.map(|(get, at)| {
        assert_eq!(tables.answer_leg(get, at), Some(LegEnded::Over));
        tables.miss_replies(at, None, 0);
        let claim = tables.take_ended_gets().expect("the get ended");
        let taken = tables
            .taken_get(GetsPicked::Claim(claim), &mut 0, &mut Ender::default())
            .expect("no call of it runs");
        taken
            .cut_reply(request_of(get))
            .map(|reply| flat_bytes(&reply.payload))
    });
    let cut = crate::session_tables::get_row::MAY_TELL_CUT;
    let cut = cut.then(|| b"the answer was cut short".to_vec());
    assert_eq!(told, [cut.clone(), None, cut]);
}

/// A loss of a group's member cuts the gets that member still owes alone: not one its Final came for,
/// nor one asked before it came, though the group owes it for another. A member of a row past those
/// told apart is taken to owe while its group does, and the members of a group asked in another get's
/// row owe that one. Turned red by a member's Final or its coming that marks no row
/// (`SessionTables::end_member`, `SessionTables::owe_members`), by a mark of one member read as
/// another's, or by one past the bits read as one of them (`get_legs::member_word`).
#[cfg(all(feature = "storage-profile", feature = "session-multicast"))]
#[test]
fn a_members_loss_cuts_the_gets_it_owes_alone() {
    /// The rows of the group's members are counted from one.
    const ENDS: u64 = 1;
    const OWES: u64 = 2;
    const COMES: u64 = 3;
    const FAR: u64 = ROWS_TOLD + 1;
    let mut told = Vec::new();
    for loses in [ENDS, COMES, OWES, FAR] {
        let mut tables = keys_open(latched_tables());
        let begin = |tables: &mut LatchedTables, n: u32, stand: &[u64]| {
            let ask = PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            };
            let get = tables.begin_get(ask, latched(n)).unwrap().handle;
            assert!(tables.owe_members(get, ASKED_AT, 2, stand.iter().copied()));
            get
        };
        let get = begin(&mut tables, 1, &[ENDS, OWES]);
        tables.end_member(get, ASKED_AT, ENDS);
        assert_eq!(tables.answer_leg(get, ASKED_AT), Some(LegEnded::Owed));
        let after = begin(&mut tables, 2, &[ENDS, OWES, COMES]);
        tables.miss_replies(ASKED_AT, None, loses);
        let cut = [get, after].map(|get| {
            let row = tables.kept_pending_get(get).expect("the get stands");
            row.over() == GetFate::Holed
        });
        told.push(cut);
    }
    let may = crate::session_tables::get_row::MAY_TELL_CUT;
    assert_eq!(
        told,
        [[false, may], [false, may], [may, may], [may, may]],
        "of the get asked first and of the one after"
    );
}

/// What a member of a group answered a column is told apart from what the others owe it: whole at its own
/// Final, while its group owes for one that says nothing, in a second group a get asks as in the first.
/// A member past those the get tells apart is heard as its whole group is. Turned red by a group read as
/// one answerer (`GetRow::owes_from`), or by the members of the first group alone told apart.
#[cfg(all(feature = "reply-loss-marks", feature = "session-multicast"))]
#[test]
fn a_groups_member_is_heard_apart_from_the_others() {
    /// The rows of the group's members are counted from one.
    const HEARD: u64 = 1;
    const SILENT: u64 = 2;
    const FAR: u64 = ROWS_TOLD_OF_TWO + 1;
    const SECOND_GROUP: usize = ASKED_AT + 1;
    let place = 7u32;
    let column = GetsOwner::of_column(&place, 100);
    let mut tables = keys_open(latched_tables());
    let get = tables
        .reserve_get(&PendingGetAsk {
            kind: GetKind::Query,
            accept: ReplyAcceptance::Any,
            mode: ConsolidationMode::None,
            deadline: u64::MAX,
        })
        .unwrap()
        .fill(latched(1), false, Some(column), &[], GetArrival::default())
        .0
        .handle;
    for at in [ASKED_AT, SECOND_GROUP] {
        assert!(tables.owe_members(get, at, 3, [HEARD, SILENT, FAR].into_iter()));
    }
    let heard = |tables: &mut LatchedTables, at| {
        [HEARD, SILENT, FAR].map(|member| tables.heard_of_face(column, at, member))
    };
    assert_eq!(heard(&mut tables, ASKED_AT), [FaceHeard::InPart; 3]);
    for (at, member) in [(ASKED_AT, HEARD), (ASKED_AT, FAR), (SECOND_GROUP, HEARD)] {
        tables.end_member(get, at, member);
        assert_eq!(tables.answer_leg(get, at), Some(LegEnded::Owed));
    }
    assert_eq!(
        heard(&mut tables, ASKED_AT),
        [FaceHeard::Whole, FaceHeard::InPart, FaceHeard::InPart]
    );
    assert_eq!(
        heard(&mut tables, SECOND_GROUP),
        [FaceHeard::Whole, FaceHeard::InPart, FaceHeard::InPart]
    );
    assert_eq!(tables.answer_leg(get, ASKED_AT), Some(LegEnded::Owed));
    assert_eq!(
        heard(&mut tables, ASKED_AT),
        [FaceHeard::Whole; 3],
        "all said"
    );
}

/// A get of a group of its members alone, asked of the `stand` of them, and what they are.
#[cfg(all(feature = "session-multicast", feature = "storage-profile"))]
fn asked_of_members(
    tables: &mut LatchedTables,
    kind: GetKind,
    at: usize,
    stand: &[u64],
) -> PendingGetHandle {
    let get = tables
        .begin_get(
            PendingGetAsk {
                kind,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            latched(1),
        )
        .unwrap()
        .handle;
    let finals = stand.len() as u16;
    assert!(tables.owe_members(get, at, finals, stand.iter().copied()));
    get
}

/// How many of the nodes tagged `stand`, those of a group, owe what `over` says of one
/// (`SessionTables::end_left`).
#[cfg(all(feature = "session-multicast", feature = "storage-profile"))]
fn owing(stand: &[u64], over: &dyn Fn(u64, &[u8]) -> bool) -> usize {
    stand.iter().filter(|tag| !over(**tag, &[7])).count()
}

/// A member that leaves its group ends the wait of every get asked of it, a query as a snapshot and
/// whoever asks: cut short where it owed, answered where it said its Final before, and once, however
/// often its leaving is read. One that has its tag since owes none. The CONTROL is the get before
/// it leaves: owed still. Turned red by a bound that counts who left (`SessionTables::end_left`), by a
/// leaving that takes a Final whoever said one, or by a tag's next node taken as asked
/// (`SessionTables::member_left`).
#[cfg(all(feature = "session-multicast", feature = "storage-profile"))]
#[test]
fn a_member_that_leaves_ends_what_it_owed_every_get() {
    const FIRST: u64 = 1;
    const SECOND: u64 = 2;
    let kinds: &[GetKind] = &[
        GetKind::Query,
        #[cfg(feature = "liveliness-get")]
        GetKind::Snapshot,
    ];
    for &kind in kinds {
        // Who said its Final, whether the one that leaves is that one, and the end of the get.
        for (leaves, ends) in [(SECOND, GetFate::Lost), (FIRST, GetFate::Standing)] {
            let mut tables = keys_open(latched_tables());
            let get = asked_of_members(&mut tables, kind, ASKED_AT, &[FIRST, SECOND]);
            tables.end_member(get, ASKED_AT, FIRST);
            assert_eq!(tables.answer_leg(get, ASKED_AT), Some(LegEnded::Owed));
            let stays = FIRST + SECOND - leaves;
            tables.end_left(ASKED_AT, |over| owing(&[FIRST, SECOND], over));
            let fate = |tables: &LatchedTables| {
                let row = tables.kept_pending_get(get);
                row.expect("ended or not, not taken yet").fate()
            };
            assert_eq!(fate(&tables), GetFate::Standing, "CONTROL: both stand");
            tables.member_left(ASKED_AT, leaves);
            // A third node has the tag of the one that left since.
            for _ in 0..2 {
                tables.end_left(ASKED_AT, |over| owing(&[leaves, stays], over));
                assert_eq!(fate(&tables), ends, "{kind:?}, {leaves} left");
            }
            if ends == GetFate::Standing {
                let last = tables.answer_leg(get, ASKED_AT);
                assert_eq!(
                    last,
                    Some(LegEnded::Over),
                    "the Final of the one that stays"
                );
                assert_eq!(fate(&tables), GetFate::Answered, "whole");
            }
        }
    }
}

/// A liveliness get goes on owed by a node that began again, or may have, as one met at another address
/// does, and is asked of its group once more; a query is owed nothing by one that began again, but
/// where it may have gone on, as it would be answered twice. The member that said its end before says
/// nothing new from there on, and one that owes says all of it. The CONTROL is the get before the member
/// comes again: not asked again, and no token of it one said already. Turned red by a query asked again,
/// or by a snapshot that lets go of a member that began again (`SessionTables::member_began_anew`).
#[cfg(all(feature = "session-multicast", feature = "liveliness-get"))]
#[test]
fn a_snapshot_is_asked_once_more_of_a_member_that_came_again() {
    const OVER: u64 = 1;
    const OWES: u64 = 2;
    /// How the member that owes comes again.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Comes {
        Anew,
        MayGoOn,
    }
    for comes in [Comes::Anew, Comes::MayGoOn] {
        for kind in [GetKind::Query, GetKind::Snapshot] {
            let mut tables = keys_open(latched_tables());
            let get = asked_of_members(&mut tables, kind, ASKED_AT, &[OVER, OWES]);
            assert!(tables.end_member(get, ASKED_AT, OVER));
            assert_eq!(tables.answer_leg(get, ASKED_AT), Some(LegEnded::Owed));
            let asked = |tables: &LatchedTables| {
                let again = tables.next_asked_again(ASKED_AT, &mut 0);
                again.map(|row| row.interest())
            };
            assert_eq!(asked(&tables), None, "CONTROL: it came no second time");
            assert!(!tables.said_already(get, ASKED_AT, OVER), "CONTROL");
            let snapshot = kind == GetKind::Snapshot;
            let asks = tables.member_began_anew(ASKED_AT, OWES, comes == Comes::MayGoOn);
            assert_eq!(asks, snapshot, "{comes:?} {kind:?}");
            assert_eq!(asked(&tables), tables.snapshot_interest(get), "{comes:?}");
            assert_eq!(asked(&tables).is_some(), snapshot, "{comes:?} {kind:?}");
            assert_eq!(tables.said_already(get, ASKED_AT, OVER), snapshot);
            assert!(!tables.said_already(get, ASKED_AT, OWES), "it owes");
            let owes = tables.end_member(get, ASKED_AT, OWES);
            assert_eq!(owes, snapshot || comes != Comes::Anew, "{comes:?} {kind:?}");
        }
    }
}

/// A member of a row past those the get tells apart may owe it while it stands, and no longer: once none
/// of its group stands the get ends. A link that owes the get is no group's, and is waited for. Turned
/// red by a member untold apart taken as one that said its Final.
#[cfg(all(feature = "session-multicast", feature = "storage-profile"))]
#[test]
fn a_member_told_apart_from_none_owes_while_it_stands() {
    const NEAR: u64 = 1;
    const FAR: u64 = ROWS_TOLD_OF_TWO + 1;
    const SECOND_GROUP: usize = ASKED_AT + 1;
    const LINK: usize = ASKED_AT + 2;
    let mut tables = keys_open(latched_tables());
    let get = asked_of_members(&mut tables, GetKind::Query, ASKED_AT, &[NEAR, FAR]);
    assert!(tables.owe_members(get, SECOND_GROUP, 2, [NEAR, FAR].into_iter()));
    assert!(tables.owe_leg(get, LINK, crate::get_legs::LegOwes::Final));
    let owed = |tables: &LatchedTables| {
        let row = tables.kept_pending_get(get).expect("the get stands");
        [ASKED_AT, SECOND_GROUP].map(|at| row.owed().group_finals(at))
    };
    for (at, left) in [(ASKED_AT, [1, 2]), (SECOND_GROUP, [1, 1])] {
        tables.end_left(at, |over| owing(&[FAR], over));
        assert_eq!(owed(&tables), left, "the one past the bits stands");
    }
    for (at, left) in [(ASKED_AT, [0, 1]), (SECOND_GROUP, [0, 0])] {
        tables.end_left(at, |over| owing(&[], over));
        assert_eq!(owed(&tables), left);
    }
    tables.end_left(LINK, |over| owing(&[], over));
    assert_eq!(tables.answer_leg(get, LINK), Some(LegEnded::Over));
}

/// The one member that said no Final leaves its group, and the one that said its own stays: the get ends,
/// cut short, at whichever rows of those told apart they stood, and whichever of the groups the get asked
/// they are of. The CONTROL is the get before it leaves: owed still. Turned red by a member of a later
/// row, or of a second group, that said its Final and is taken as one that may owe while it stands.
#[cfg(all(feature = "session-multicast", feature = "storage-profile"))]
#[test]
fn a_member_that_leaves_ends_a_get_from_any_row_and_any_group() {
    const SECOND_GROUP: usize = ASKED_AT + 1;
    for (groups, stays, leaves) in [
        (&[ASKED_AT][..], 2, 1),
        (&[ASKED_AT], 25, 26),
        (&[ASKED_AT], 33, 32),
        (&[ASKED_AT], ROWS_TOLD, 65),
        (&[ASKED_AT, SECOND_GROUP], 2, 1),
        (&[ASKED_AT, SECOND_GROUP], ROWS_TOLD_OF_TWO, 25),
    ] {
        let mut tables = keys_open(latched_tables());
        let get = asked_of_members(&mut tables, GetKind::Query, ASKED_AT, &[stays, leaves]);
        for at in &groups[1..] {
            assert!(tables.owe_members(get, *at, 2, [stays, leaves].into_iter()));
        }
        let fate = |tables: &LatchedTables| {
            let row = tables.kept_pending_get(get);
            row.expect("ended or not, not taken yet").fate()
        };
        for at in groups {
            tables.end_member(get, *at, stays);
            assert_eq!(tables.answer_leg(get, *at), Some(LegEnded::Owed));
        }
        for at in groups {
            tables.end_left(*at, |over| owing(&[stays, leaves], over));
            let said = "CONTROL: it stands and owes";
            assert_eq!(fate(&tables), GetFate::Standing, "{said}: {leaves}");
            tables.end_left(*at, |over| owing(&[stays], over));
        }
        assert_eq!(fate(&tables), GetFate::Lost, "{groups:?}: {leaves} left");
    }
}

/// A Final of a member that owes the get none, one it said before or of a member that came after the get
/// was asked, is told apart from one that ends a leg; one of a member told apart from no other, and one
/// of a get the tables do not hold, is not. Turned red by a second Final of one member that ends the leg
/// of another (`SessionTables::end_member`).
#[cfg(all(feature = "session-multicast", feature = "storage-profile"))]
#[test]
fn a_final_of_a_member_that_owes_none_is_told_apart() {
    const SAYS: u64 = 1;
    const SILENT: u64 = 2;
    const COMES: u64 = 3;
    const FAR: u64 = ROWS_TOLD + 1;
    let mut tables = keys_open(latched_tables());
    let asked = [SAYS, SILENT, FAR];
    let get = asked_of_members(&mut tables, GetKind::Query, ASKED_AT, &asked);
    let owed = [SAYS, SAYS, COMES, FAR, FAR].map(|said| tables.end_member(get, ASKED_AT, said));
    assert_eq!(owed, [true, false, false, true, true]);
    let mut without = keys_open(latched_tables());
    assert!(without.end_member(get, ASKED_AT, SAYS));
}

/// A get of a claim a call of which runs is not taken but left to that call: its row stands, what it
/// held with it, the call's end answers that it is owed more, and a take of what was left then
/// hands its callback back, what it held lent whole and its timeout told. The lent rows stay out of
/// every chain past the get's let go, and a later get's replies fill other rows until they are
/// given back. The CONTROL is the rows held before the take. Turned red by a take that ends a get
/// beside a call of it (`SessionTables::left_to_its_call`), by one that leaves it to nobody, by a
/// retirement that frees a lent row (`SessionTables::retire_marked`), or by a give back that keeps
/// it.
#[cfg(feature = "storage-profile")]
#[test]
fn a_claims_take_leaves_a_get_to_the_call_of_it_that_runs() {
    use crate::reply_sink::{ReplyKind, ReplyRef};
    fn held(tables: &mut LatchedTables) -> usize {
        let lend = tables.held_lend();
        tables.held.lend(lend, &tables.keys).len()
    }
    fn begin(tables: &mut LatchedTables, n: u32) -> PendingGetHandle {
        let get = tables
            .begin_get(
                PendingGetAsk {
                    kind: GetKind::Query,
                    accept: ReplyAcceptance::Any,
                    mode: ConsolidationMode::Latest,
                    deadline: u64::MAX,
                },
                latched(n),
            )
            .unwrap()
            .handle;
        assert!(tables.owe_leg(get, ASKED_AT, crate::get_legs::LegOwes::Final));
        for key in ["k/0", "k/1"] {
            let reply = ReplyRef::new(0, key, ReplyKind::Put, b"1");
            assert!(matches!(
                tables.admit_reply(get, GetKind::Query, ASKED_AT, &reply),
                ReplyAdmitted::Held
            ));
        }
        get
    }
    let mut tables = keys_open(latched_tables());
    let get = begin(&mut tables, 1);
    assert_eq!(held(&mut tables), 2, "CONTROL: a row a key held");
    assert!(tables.time_out_get(get));
    let claim = tables.take_ended_gets().expect("the get ended");
    let running = tables
        .begin_reply(get)
        .expect("a call begun on the get's row");
    assert!(
        tables
            .taken_get(GetsPicked::Claim(claim), &mut 0, &mut Ender::default())
            .is_none(),
        "a call runs, so the get is left to it"
    );
    assert_eq!(held(&mut tables), 2, "what it held with it");
    let beside = tables.take_left_gets().expect("the get was left");
    assert!(
        tables
            .taken_get(GetsPicked::Claim(beside), &mut 0, &mut Ender::default())
            .is_none(),
        "and left again to a taker that comes while the call runs"
    );
    // SAFETY: the row stands where the call was begun on it, and the call is ended once.
    let end = unsafe { running.finish() };
    assert_eq!(end, crate::row_callback::Finish::Again, "owed its end");
    let left = tables.take_left_gets().expect("the get was left");
    let taken = tables
        .taken_get(GetsPicked::Claim(left), &mut 0, &mut Ender::default())
        .expect("no call of it runs");
    assert!(taken.callback.is_some(), "its callback in hand");
    assert!(
        taken.cut_reply(request_of(get)).is_some(),
        "its deadline ended it"
    );
    assert_eq!(lent_keys(&taken.held), ["k/0", "k/1"]);
    assert_eq!(tables.take_left_gets(), None, "taken once");
    assert_eq!(held(&mut tables), 2, "the rows lent out are not free");
    let other = begin(&mut tables, 2);
    assert_eq!(
        held(&mut tables),
        4,
        "a later get's replies fill other rows"
    );
    assert_eq!(
        lent_keys(&taken.held),
        ["k/0", "k/1"],
        "no later reply fills a lent row"
    );
    tables.give_held_back(taken.held);
    assert_eq!(
        held(&mut tables),
        2,
        "given back, the other get's rows stand"
    );
    assert_eq!(held_by(&mut tables, other).len(), 2);
}

/// A reply passes to a get that does not consolidate, and an Err to any get, each with a call
/// begun on the get's row; one off the gate's key, or handed to a get that ended, is dropped, and
/// what an ended get held stays for its end. The gate is a literal key, so what the build's
/// matcher makes of a wildcard (`reply_acceptance`'s tests) is not what this reads.
#[cfg(feature = "storage-profile")]
#[test]
fn a_reply_is_admitted_by_its_gets_gate_mode_and_standing() {
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let reply = |keyexpr, kind| ReplyRef::new(0, keyexpr, kind, &[]);
    let mut tables = keys_open(latched_tables());
    let plain = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Matching("a/b"),
                mode: ConsolidationMode::None,
                deadline: 10,
            },
            latched(4),
        )
        .unwrap();
    assert!(tables.owe_leg(plain.handle, ASKED_AT, crate::get_legs::LegOwes::Final,));
    let latest = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::Latest,
                deadline: 10,
            },
            latched(5),
        )
        .unwrap();
    assert!(tables.owe_leg(latest.handle, ASKED_AT, crate::get_legs::LegOwes::Final,));
    match tables.admit_reply(
        plain.handle,
        GetKind::Query,
        ASKED_AT,
        &reply("a/b", ReplyKind::Put),
    ) {
        ReplyAdmitted::Passed(Some(call)) => {
            assert_eq!(call.call(), 4);
            assert!(!ended(call), "the get still stands");
        }
        _ => panic!("a reply on the gate's key passes, its call begun"),
    }
    assert!(
        matches!(
            tables.admit_reply(
                plain.handle,
                GetKind::Query,
                ASKED_AT,
                &reply("c/d", ReplyKind::Put)
            ),
            ReplyAdmitted::Refused
        ),
        "a reply off the gate's key is the get's to refuse"
    );
    match tables.admit_reply(
        latest.handle,
        GetKind::Query,
        ASKED_AT,
        &reply("x", ReplyKind::Err),
    ) {
        ReplyAdmitted::Passed(Some(call)) => {
            assert_eq!(call.call(), 5);
            assert!(!ended(call));
        }
        _ => panic!("an Err is never held"),
    }
    assert!(matches!(
        tables.admit_reply(
            latest.handle,
            GetKind::Query,
            ASKED_AT,
            &reply("x", ReplyKind::Put)
        ),
        ReplyAdmitted::Held
    ));
    assert!(tables.time_out_get(latest.handle));
    assert!(
        matches!(
            tables.admit_reply(
                latest.handle,
                GetKind::Query,
                ASKED_AT,
                &reply("x", ReplyKind::Err)
            ),
            ReplyAdmitted::Dropped
        ),
        "an ended get takes no reply"
    );
    assert_eq!(
        held_by(&mut tables, latest.handle).len(),
        1,
        "what it held stays for its end"
    );
    let call = tables
        .begin_reply(latest.handle)
        .expect("an ended get's end is handed by calls begun on its row");
    assert!(!ended(call));
}

/// A peer's Response is handed to the query its id names, found in one look, and an id of another
/// generation of the same row names none. Turned red by a `pending_query` that walks past the
/// generation, or answers none for a standing query.
#[test]
fn a_responses_id_names_its_query() {
    let mut tables = of_build::<Calls>();
    let query = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            1,
        )
        .unwrap();
    assert_eq!(tables.pending_query(query.request()), Some(query.handle));
    let stale = query.request() ^ (1 << 16);
    assert_eq!(tables.pending_query(stale), None, "another generation");
    assert_eq!(tables.pending_query(0), None);
}

/// A liveliness snapshot is answered by tokens and its Final, so a Response whose id names its row
/// is handed to no get. The CONTROL is the snapshot found by its id as a get. Turned red by a
/// `pending_query` that reads no kind.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_responses_id_never_names_a_snapshot() {
    let mut tables = of_build::<Calls>();
    let snapshot = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Snapshot,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            2,
        )
        .unwrap();
    assert_eq!(
        tables
            .pending_get(snapshot.request())
            .map(|(handle, _)| handle),
        Some(snapshot.handle),
        "CONTROL: the snapshot's id names its row"
    );
    assert_eq!(tables.pending_query(snapshot.request()), None);
}

/// A reply is admitted by one look at the row its id names: the handle is read off the id with no
/// look (`get_of_request`), and the admission drops a Response to a snapshot's row, a token to a
/// query's, and a Response to another generation of the query's row, while a token passes to the
/// snapshot's row. The CONTROL is the query's Response, passed with its call begun. Turned red by
/// an `admit_reply` that reads no kind (the snapshot takes the Response), one that refuses every
/// row but a query's (the token is dropped), or a `get_of_request` that reads the id past its
/// generation.
#[cfg(all(feature = "liveliness-get", feature = "storage-profile"))]
#[test]
fn a_reply_is_admitted_by_one_look_at_the_row_its_id_names() {
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let reply = ReplyRef::new(0, "a/b", ReplyKind::Put, &[]);
    let mut tables = keys_open(latched_tables());
    let query = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 10,
            },
            latched(4),
        )
        .unwrap();
    assert!(tables.owe_leg(query.handle, ASKED_AT, crate::get_legs::LegOwes::Final,));
    let snapshot = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Snapshot,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 10,
            },
            latched(5),
        )
        .unwrap();
    assert!(tables.owe_leg(snapshot.handle, ASKED_AT, crate::get_legs::LegOwes::Final,));
    assert_eq!(get_of_request(query.request()), Some(query.handle));
    assert_eq!(get_of_request(0), None, "no handle makes the id zero");
    match tables.admit_reply(query.handle, GetKind::Query, ASKED_AT, &reply) {
        ReplyAdmitted::Passed(Some(call)) => {
            assert_eq!(call.call(), 4);
            assert!(!ended(call), "the get still stands");
        }
        _ => panic!("CONTROL: the query's reply passes, its call begun"),
    }
    assert!(
        matches!(
            tables.admit_reply(snapshot.handle, GetKind::Query, ASKED_AT, &reply),
            ReplyAdmitted::Dropped
        ),
        "a snapshot takes no Response"
    );
    assert!(
        matches!(
            tables.admit_reply(query.handle, GetKind::Snapshot, ASKED_AT, &reply),
            ReplyAdmitted::Dropped
        ),
        "a query takes no token"
    );
    match tables.admit_reply(snapshot.handle, GetKind::Snapshot, ASKED_AT, &reply) {
        ReplyAdmitted::Passed(Some(call)) => {
            assert_eq!(call.call(), 5);
            assert!(!ended(call), "the snapshot still stands");
        }
        _ => panic!("a token passes to the snapshot's row, its call begun"),
    }
    let stale = query.request() ^ (1 << 16);
    assert!(
        get_of_request(stale).is_none_or(|handle| matches!(
            tables.admit_reply(handle, GetKind::Query, ASKED_AT, &reply),
            ReplyAdmitted::Dropped
        )),
        "another generation of the row is no get"
    );
}

/// A snapshot asked of a group on a wider key than its own takes the tokens its own key meets and no
/// other; one that ended is narrowed no more. The CONTROL is the token outside its key, taken before.
/// Turned red by a snapshot handed what the wider key brings
/// (`SessionTables::admit_answers_only_on`).
#[cfg(all(
    feature = "liveliness-get",
    feature = "storage-profile",
    feature = "session-multicast"
))]
#[test]
fn a_snapshot_asked_on_a_wider_key_takes_its_own_keys_tokens() {
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let mut tables = keys_open(latched_tables());
    let ask = PendingGetAsk {
        kind: GetKind::Snapshot,
        accept: ReplyAcceptance::Any,
        mode: ConsolidationMode::None,
        deadline: 10,
    };
    let snapshot = tables.begin_get(ask, latched(5)).unwrap().handle;
    assert!(tables.owe_leg(snapshot, ASKED_AT, crate::get_legs::LegOwes::Final));
    let takes = |tables: &mut LatchedTables, key: &str| {
        let reply = ReplyRef::new(0, key, ReplyKind::Put, &[]);
        match tables.admit_reply(snapshot, GetKind::Snapshot, ASKED_AT, &reply) {
            ReplyAdmitted::Passed(Some(call)) => {
                assert!(!ended(call), "the snapshot still stands");
                true
            }
            _ => false,
        }
    };
    assert!(takes(&mut tables, "lab/two"), "CONTROL");
    assert!(tables.admit_answers_only_on(snapshot, "lab/one/*"));
    assert!(takes(&mut tables, "lab/one/a"));
    assert!(!takes(&mut tables, "lab/two"));
    assert!(tables.time_out_get(snapshot));
    assert!(!tables.admit_answers_only_on(snapshot, "lab/two"), "over");
}

/// A request is answered by a face that still owes a standing query its Final, and by no other:
/// not by a face the query was not asked of, nor after its Final, nor by a request no row or a
/// snapshot's row answers to. Turned red by `SessionTables::awaits_answer` reading no leg, no end
/// or no kind. A build holds a snapshot's row only where it takes liveliness gets.
#[test]
fn an_answer_is_awaited_from_the_faces_that_owe_a_standing_query_its_final() {
    let mut tables = latched_tables();
    let mut begun = |kind| {
        let get = tables
            .begin_get(
                PendingGetAsk {
                    kind,
                    accept: ReplyAcceptance::Any,
                    mode: ConsolidationMode::None,
                    deadline: 10,
                },
                latched(4),
            )
            .unwrap();
        assert!(tables.owe_leg(get.handle, ASKED_AT, crate::get_legs::LegOwes::Final));
        get
    };
    let query = begun(GetKind::Query);
    #[cfg(feature = "liveliness-get")]
    let snapshot = begun(GetKind::Snapshot);
    assert!(tables.awaits_answer(query.request(), ASKED_AT), "CONTROL");
    assert!(!tables.awaits_answer(query.request(), ASKED_AT + 1));
    #[cfg(feature = "liveliness-get")]
    assert!(!tables.awaits_answer(snapshot.request(), ASKED_AT));
    assert!(!tables.awaits_answer(query.request() ^ (1 << 16), ASKED_AT));
    assert!(!tables.awaits_answer(0, ASKED_AT));
    assert!(tables.answer_leg(query.handle, ASKED_AT).is_some());
    assert!(!tables.awaits_answer(query.request(), ASKED_AT));
}

/// The one admission takes a reply only from a face that still owes the get its Final: a reply
/// from the face whose Final came is refused, and so is one from a face the get never asked, while
/// the face that still owes one is admitted (the CONTROL). Turned red by an admission that reads
/// no leg (the late reply of the answered face passes).
#[cfg(feature = "storage-profile")]
#[test]
fn a_reply_from_a_face_whose_leg_ended_is_refused() {
    use crate::get_legs::LegOwes;
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let reply = ReplyRef::new(0, "a/b", ReplyKind::Put, &[]);
    let mut tables = keys_open(latched_tables());
    let get = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 10,
            },
            latched(4),
        )
        .unwrap();
    assert!(tables.owe_leg(get.handle, 0, LegOwes::Final));
    assert!(tables.owe_leg(get.handle, 1, LegOwes::Final));
    assert!(
        matches!(tables.answer_leg(get.handle, 0), Some(LegEnded::Owed)),
        "the first face's Final leaves the second face's leg"
    );
    assert!(
        matches!(
            tables.admit_reply(get.handle, GetKind::Query, 0, &reply),
            ReplyAdmitted::Dropped
        ),
        "a reply after its face's Final is refused"
    );
    assert!(
        matches!(
            tables.admit_reply(get.handle, GetKind::Query, 2, &reply),
            ReplyAdmitted::Dropped
        ),
        "a face the get never asked answers nothing"
    );
    match tables.admit_reply(get.handle, GetKind::Query, 1, &reply) {
        ReplyAdmitted::Passed(Some(call)) => {
            assert_eq!(call.call(), 4);
            assert!(!ended(call), "the get still stands");
        }
        _ => panic!("CONTROL: the face that still owes a Final is admitted"),
    }
}

/// The place of the face the admission tests' gets ask their one leg of, in every build: a
/// standing query's answer is awaited by its leg whether or not the session tier is compiled.
const ASKED_AT: usize = 0;

/// `tables` under a gate that takes every key: what the admission tests read a Response through, so
/// a build whose key set is closed admits their keys all the same.
#[cfg(feature = "storage-profile")]
pub(super) fn keys_open<
    F: RowCallbacks,
    P: Storage,
    T: core::borrow::BorrowMut<SessionTables<F, P>>,
>(
    mut tables: T,
) -> T {
    tables.borrow_mut().set_key_gate(KeyGate::open());
    tables
}

/// A Response is read through the tables' key gate by the one admission, before the get's row: one
/// on a key outside a closed set is refused, and counted by that gate, though its get stands and its
/// face owes it a Final; one on a key of the set, and an error, are admitted. A token on a key
/// outside the set, answering a snapshot, is asked of no gate. The CONTROL is the reply outside the
/// set admitted once the gate is open. Turned red by an admission that hands a Response to its row
/// without the gate, or that asks it of a token (`SessionTables::admit_reply`).
#[cfg(all(feature = "key-set-closed", feature = "storage-profile"))]
#[test]
fn a_reply_is_admitted_through_the_tables_one_key_gate() {
    use crate::get_legs::LegOwes;
    use crate::reply_sink::{ReplyKind, ReplyRef};
    let mut tables = latched_tables();
    tables.set_key_gate(KeyGate::closed(&crate::key_catalogue::tests::TABLE));
    let begin = |tables: &mut LatchedTables, kind, n| {
        let get = tables
            .begin_get(
                PendingGetAsk {
                    kind,
                    accept: ReplyAcceptance::Any,
                    mode: ConsolidationMode::None,
                    deadline: 10,
                },
                latched(n),
            )
            .unwrap()
            .handle;
        assert!(tables.owe_leg(get, ASKED_AT, LegOwes::Final));
        get
    };
    let query = begin(&mut tables, GetKind::Query, 4);
    let passes = |tables: &mut LatchedTables, get, kind, reply: &ReplyRef<'_>| match tables
        .admit_reply(get, kind, ASKED_AT, reply)
    {
        ReplyAdmitted::Passed(Some(call)) => {
            assert!(!ended(call), "the get still stands");
            true
        }
        _ => false,
    };
    let outside = ReplyRef::new(0, "a/c", ReplyKind::Put, &[]);
    assert!(
        !passes(&mut tables, query, GetKind::Query, &outside),
        "a reply outside the closed set is refused"
    );
    assert_eq!(tables.key_gate_refused().outside_set, 1);
    for admitted in [
        ReplyRef::new(0, "a/b", ReplyKind::Put, &[]),
        ReplyRef::new(0, "", ReplyKind::Err, &[]),
    ] {
        assert!(passes(&mut tables, query, GetKind::Query, &admitted));
    }
    #[cfg(feature = "liveliness-get")]
    {
        let snapshot = begin(&mut tables, GetKind::Snapshot, 5);
        assert!(passes(&mut tables, snapshot, GetKind::Snapshot, &outside));
    }
    assert_eq!(
        tables.key_gate_refused().outside_set,
        1,
        "and counted nothing more"
    );
    tables.set_key_gate(KeyGate::open());
    assert!(
        passes(&mut tables, query, GetKind::Query, &outside),
        "CONTROL: an open gate admits the same reply"
    );
}

/// A get whose gate is longer than a fixed row keeps is refused before it takes a row, and its
/// callback is handed back.
#[test]
fn a_get_whose_gate_is_too_long_is_refused_and_keeps_no_row() {
    let mut tables = fixed_tables();
    let long = "k".repeat(caps::MAX_KEYEXPR_BYTES + 1);
    let refused = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Matching(&long),
                mode: ConsolidationMode::None,
                deadline: 0,
            },
            6,
        )
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::KeyexprTooLong);
    assert_eq!(refused.callback, 6);
    assert!(
        tables
            .kept_pending_gets()
            .is_some_and(|gets| gets.is_empty()),
        "no row was taken"
    );
}

/// The most bytes of keys a test's placed tables keep: the build's near ones, as they lie in the
/// test's own block, and no fewer than a test of them states.
pub(crate) const PLACED_KEY_BYTES: usize = {
    let near = crate::key_arena::KeySpace::near_bytes(crate::caps::KEY_ARENA_BYTES);
    if near > 4096 {
        near
    } else {
        4096
    }
};

/// A session's tables of the region policy, their rows and their key arena, in a block of their
/// own.
struct Placed<F: RowCallbacks> {
    tables: SessionTables<F, Region>,
    keys: crate::key_arena::KeyArena<PLACED_KEY_BYTES>,
}

// SAFETY: every field is `ZeroEmpty`.
unsafe impl<F: RowCallbacks> ZeroEmpty for Placed<F> {}

/// Tables of the region policy in a zeroed block the test process leaks, lent their rows and the
/// key arena by their set, held to `rows` and keeping at most `key_bytes` of keys, with their key
/// arena's space: what a region of the build's shape opens, the tables moved out of the block.
pub(crate) fn placed<F: RowCallbacks>(
    rows: &TableRows,
    key_bytes: usize,
) -> (SessionTables<F, Region>, KeySpace) {
    let layout = std::alloc::Layout::new::<Placed<F>>();
    // SAFETY: the layout is of a type of some bytes.
    let block = unsafe { std::alloc::alloc_zeroed(layout) };
    assert!(!block.is_null(), "the test allocator answers");
    let session = block.cast::<Placed<F>>();
    // SAFETY: the zeroed block is a `Placed`, every field of which is `ZeroEmpty`; the block is
    // leaked, so the key arena neither moves nor is given back, and it is reached by this one
    // reference, made before any key exists and not used after `space`.
    let space = unsafe {
        (*core::ptr::addr_of_mut!((*session).keys)).space_of(
            key_bytes,
            SessionLimits::defaults().max_keyexpr_bytes_held(),
        )
    };
    // SAFETY: the tables of the zeroed block, which hold no value; their rows are laid out apart
    // and leaked with the block.
    let laid = unsafe {
        crate::bounded::TestRows::lend(
            NonNull::new(session.cast::<u8>()).expect("allocated"),
            SessionTables::<F, Region>::places(core::mem::offset_of!(Placed<F>, tables))
                .seq_lines(),
        )
    };
    // The rows are leaked with the block, so they never move.
    core::mem::forget(laid);
    // SAFETY: the tables' rows and keys lie apart from them, not in them, so the tables moved out
    // reach them where they lie; the block's copy is never read or dropped again.
    let mut tables = unsafe { core::ptr::read(core::ptr::addr_of!((*session).tables)) };
    tables.keep_keys_in(crate::key_arena::LentKeys::from(space));
    tables.limit_to(rows);
    (tables, space)
}

/// The rows of the session's own tokens are listed on their keys, each by its place, and no row of
/// another kind on the same key is: one that goes, first, last or between two, takes itself out of the
/// list alone. Turned red by a row of any other kind that joins, or by one whose key is moved out of
/// it while the list names it.
#[cfg(all(wz_token_lists, feature = "liveliness-token"))]
#[test]
fn a_sessions_own_tokens_are_listed_on_their_keys() {
    use crate::peer_tables::{tokens_on, TokenRow};
    const ON_KEY: usize = 3;
    let mut rows = small_rows();
    rows.tokens = ON_KEY + 1;
    rows.subscribers = 1;
    for first in 0..ON_KEY {
        let (mut tables, space) = placed::<Calls>(&rows, 256);
        let keys = crate::key_arena::LentKeys::from(space);
        let listed = |key: &str| -> Vec<usize> {
            // SAFETY: no row changes while the list is read.
            unsafe { tokens_on(&keys, key) }
                .map(|row| match row {
                    TokenRow::Own(at) => at,
                    peers => panic!("no peer declared one: {peers:?}"),
                })
                .collect()
        };
        let subscriber = tables
            .declare_subscriber("demo/a", Locality::Any, KeyForm::default(), 1)
            .expect("a row is free");
        let other = tables
            .declare_token("demo/b", KeyForm::default())
            .expect("a row is free");
        let mut tokens = [(); ON_KEY].map(|()| {
            tables
                .declare_token("demo/a", KeyForm::default())
                .expect("a row is free")
                .handle
        });
        let places = |tokens: &[TokenHandle]| -> Vec<usize> {
            tokens.iter().rev().map(|token| token.place()).collect()
        };
        assert_eq!(listed("demo/a"), places(&tokens));
        assert_eq!(listed("demo/b"), [other.handle.place()]);
        tokens.rotate_left(first);
        for gone in 0..ON_KEY {
            assert!(tables.undeclare_token(tokens[gone]).is_some());
            let mut left = listed("demo/a");
            left.sort_unstable();
            let mut stand = places(&tokens[gone + 1..]);
            stand.sort_unstable();
            assert_eq!(left, stand, "first {first}, gone {gone}");
        }
        assert_eq!(listed("demo/b"), [other.handle.place()]);
        assert!(tables.undeclare_token(other.handle).is_some());
        assert!(tables.undeclare_subscriber(subscriber.handle).is_some());
        assert_eq!(space.counts().used, 0, "every key given back");
    }
}

/// Tables that keep every row in themselves.
fn fixed_tables() -> std::boxed::Box<SessionTables<Calls, Static>> {
    crate::bounded::boxed_empty()
}

fn small_rows() -> TableRows {
    TableRows {
        keyexprs: 2,
        subscribers: 2,
        queryables: 1,
        history_queryables: 0,
        tokens: 1,
        liveliness_subscribers: 1,
        publishers: 1,
        queriers: 0,
        matching_listeners: 1,
        key_listeners: 1,
        pending_gets: 1,
        held_replies: 1,
    }
}

/// An entity declared with the declaration of its own key keeps that declaration's key, whether the
/// caller hands it the hold it took or the row takes one of its own, and lets go of it as it goes; one
/// whose stated declaration is of another text keeps its own text. With room for two blocks. Turned
/// red by a row that takes the stated declaration's key without reading it, or a holder of the block
/// that is not counted or not given back.
#[test]
fn an_entitys_row_keeps_the_key_of_its_own_declaration() {
    let block = |text: &str| crate::key_arena::block_bytes(text.len()).expect("short");
    let room = block("demo/kept") + block("demo/other");
    let (mut tables, keys) = placed::<Calls>(&small_rows(), room);
    let declared = tables.declare_keyexpr("demo/kept").unwrap();
    for own in [
        OwnDeclaration::handed(tables.declare_keyexpr("demo/kept").unwrap()),
        OwnDeclaration::held(declared.handle),
    ] {
        let form = KeyForm {
            prefix: Some(declared.handle),
            ..KeyForm::default()
        }
        .owning(Some(own));
        let same = tables
            .declare_subscriber("demo/kept", Locality::Any, form, 1)
            .unwrap();
        let read = |tables: &SessionTables<Calls, Region>, handle| {
            tables.subscribers().get(handle).unwrap().key().as_str() == "demo/kept"
        };
        assert!(read(&tables, same.handle));
        assert_eq!(keys.counts().used, block("demo/kept"), "one block");
        let form = KeyForm::default().owning(Some(OwnDeclaration::held(declared.handle)));
        let other = tables
            .declare_subscriber("demo/other", Locality::Any, form, 2)
            .unwrap();
        assert!(!read(&tables, other.handle), "its own text");
        assert_eq!(keys.counts().used, room);
        drop(tables.undeclare_subscriber(other.handle).unwrap());
        drop(tables.undeclare_subscriber(same.handle).unwrap());
        assert_eq!(keys.counts().used, block("demo/kept"), "the declaration's");
    }
    assert!(tables
        .let_go_of_keyexpr(declared.handle, KeyGoes::WithRow)
        .is_some());
    assert_eq!(keys.counts().used, 0, "no holder is left");
}

/// A declaration of a text the session keeps is found by the key the text is kept as, and takes no
/// room of the key arena: with room for one block, the key is declared, held again, and declared
/// apart under an id of its own, all holding that block. Another key is refused past the table's
/// rows with the arena asked nothing, and with room for its row by the arena, which counts it.
/// Turned red by a declaration that makes a block of its own for a kept text (the one declared
/// apart is then refused for want of room), a find that misses the row by its key, or a key made
/// before the table's room is read (the arena then counts the refusal the table made).
#[test]
fn a_declaration_of_a_kept_text_is_found_by_its_key_and_takes_no_room() {
    let block = crate::key_arena::block_bytes("demo/kept".len()).expect("short");
    let (mut tables, keys) = placed::<Calls>(&small_rows(), block);
    let first = tables.declare_keyexpr("demo/kept").unwrap();
    let again = tables.declare_keyexpr("demo/kept").unwrap();
    assert!(
        first.new && !again.new,
        "the second declaration holds the first"
    );
    assert_eq!(again.handle, first.handle);
    let apart = tables
        .declare_keyexpr_where("demo/kept", true)
        .expect("the block that keeps the text");
    assert!(apart.new, "a declaration apart is a row of its own");
    assert_ne!(apart.id, first.id);
    assert_eq!(
        (keys.counts().used, keys.counts().refused),
        (block, 0),
        "one block for the text, no room asked"
    );
    assert_eq!(
        tables.declare_keyexpr("demo/else").err(),
        Some(RegisterError::TableFull)
    );
    assert_eq!(
        keys.counts().refused,
        0,
        "the table refused it, the arena was asked nothing"
    );
    assert_eq!(tables.undeclare_keyexpr(first.handle), None, "held twice");
    assert_eq!(tables.undeclare_keyexpr(first.handle), Some(first.id));
    assert_eq!(keys.counts().used, block, "the row apart holds the block");
    assert_eq!(
        tables.declare_keyexpr("demo/else").err(),
        Some(RegisterError::TableFull)
    );
    assert_eq!(
        keys.counts().refused,
        1,
        "a row's room, and the arena refused it"
    );
    assert_eq!(tables.undeclare_keyexpr(apart.handle), Some(apart.id));
    assert_eq!(keys.counts().used, 0);
}

/// Placed tables held to fewer rows than their build's bound hold those rows and refuse the next.
/// Turned red by `limit_to` leaving a table at its bound.
#[test]
fn placed_tables_hold_the_rows_they_are_limited_to() {
    let rows = small_rows();
    let (mut tables, _) = placed::<Calls>(&rows, 256);
    let sub = tables
        .declare_subscriber("a/b", Locality::Any, KeyForm::default(), 1)
        .unwrap();
    tables
        .declare_subscriber("a/c", Locality::Any, KeyForm::default(), 2)
        .unwrap();
    let refused = tables
        .declare_subscriber("a/d", Locality::Any, KeyForm::default(), 3)
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    assert_eq!(
        tables.subscribers().get(sub.handle).unwrap().key().as_str(),
        "a/b"
    );
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert_eq!(undeclared.taken.unwrap(), 1);
}

/// The subscribers and the liveliness subscribers are rows of one table, each kind held to its own
/// bound there: held to two subscribers' rows and one liveliness subscriber's, the table refuses a
/// third subscriber while a row stands free, and a second liveliness subscriber while a
/// subscriber's row stands free. A sample reaches no liveliness subscriber's row. The CONTROL is
/// each kind declared up to its bound. Turned red by `crowded_room` counting the other
/// kind's rows or no kind's, by `subscriber_rows` lending the table one kind's rows alone, or by a
/// walk of the samples that does not pass a liveliness subscriber's row by
/// (`SubscriberRows::each_row_mut`).
#[test]
fn both_kinds_of_subscriber_share_one_table_each_held_to_its_own_bound() {
    use crate::pubsub::LocalSubscribers;
    let rows = small_rows();
    let (mut tables, _) = placed::<Calls>(&rows, 256);
    assert_eq!(
        tables.subscribers_table().capacity(),
        rows.entity_rows(),
        "one table holds every kind's rows"
    );
    for (n, key) in [(1, "a/b"), (2, "a/c")] {
        tables
            .declare_subscriber(key, Locality::Any, KeyForm::default(), n)
            .expect("CONTROL: under the subscribers' bound");
    }
    let refused = tables
        .declare_subscriber("a/d", Locality::Any, KeyForm::default(), 3)
        .unwrap_err();
    assert_eq!(
        (refused.why, handed(refused.callback)),
        (RegisterError::TableFull, 3)
    );
    assert!(
        tables.subscribers().len() < tables.subscribers_table().capacity(),
        "refused by its kind's bound, a row standing free"
    );
    let live = tables
        .declare_liveliness_subscriber("a/l", false, KeyForm::default(), 9)
        .expect("CONTROL: under the liveliness subscribers' bound");
    let mut heard = Vec::new();
    let fired = tables.fire_matching("a/l", false, false, |_, row: RowAccess<'_, u32>| {
        heard.push(*row.row())
    });
    assert_eq!(
        (fired, heard),
        (0, Vec::new()),
        "a sample reaches no liveliness subscriber"
    );
    let first = tables
        .subscribers_for("a/b", false)
        .map(|(handle, _)| handle)
        .next();
    assert!(tables.undeclare_subscriber(first.unwrap()).is_some());
    let refused = tables
        .declare_liveliness_subscriber("a/m", false, KeyForm::default(), 8)
        .unwrap_err();
    assert_eq!(
        (refused.why, handed(refused.callback)),
        (RegisterError::TableFull, 8),
        "past its kind's bound, a subscriber's row standing free"
    );
    assert!(tables.liveliness_subscribers().get(live.handle).is_some());
}

/// The tables say whether a liveliness subscriber stands from the one written first to the end of
/// the last, by its undeclaration or by an end whose caller names any kind, and a refused one is not
/// said. The CONTROL is the subscriber and the token beside it, which hear no peer's token. Turned
/// red by another kind counted among the hearers, or by one `KindCounts::count` leaves uncounted as it
/// comes or goes.
#[test]
fn the_tables_say_whether_a_liveliness_subscriber_stands() {
    let rows = TableRows {
        liveliness_subscribers: 2,
        ..small_rows()
    };
    let (mut tables, _) = placed::<Calls>(&rows, 256);
    tables
        .declare_subscriber("t/a", Locality::Any, KeyForm::default(), 1)
        .expect("under the subscribers' bound");
    let token = tables
        .declare_token("t/a", KeyForm::default())
        .expect("under the tokens' bound");
    assert!(!tables.hears_tokens(), "CONTROL: neither hears a token");
    let mut hearers = ["t/a", "t/b"].map(|key| {
        tables
            .declare_liveliness_subscriber(key, false, KeyForm::default(), 2)
            .expect("under the liveliness subscribers' bound")
            .handle
    });
    assert!(
        tables
            .declare_liveliness_subscriber("t/c", false, KeyForm::default(), 3)
            .is_err(),
        "past their bound"
    );
    hearers.reverse();
    for hearer in hearers {
        assert!(tables.hears_tokens(), "one stands");
        assert!(tables.undeclare_entity(DeclaredRow::of(hearer)).is_some());
    }
    assert!(!tables.hears_tokens(), "the last one went");
    assert!(tables
        .undeclare_entity(DeclaredRow::of(token.handle))
        .is_some());
    assert!(!tables.hears_tokens(), "a token's end counts no hearer");
}

/// The session's own tokens are rows of the one table of entities, of a kind of their own: each
/// held to its own bound there, reached by no sample's walk and no peer token's fan, read back as
/// a token by its own name and by no other of the table's names, and undeclared by that name alone,
/// its retraction read off its row. The CONTROL is the subscriber on the same key, which a
/// sample reaches. Turned red by `declare_token` writing a row of another kind or none, by
/// `crowded_room` counting another kind's rows for a token, by a walk of the samples or
/// of a peer's tokens that does not pass a token's row by, by `end_entity` handing a token
/// back as another kind, or by a token `KindCounts::count` leaves uncounted as it comes or goes.
#[test]
fn the_sessions_tokens_are_rows_of_the_one_table_of_entities() {
    let rows = small_rows();
    let (mut tables, _) = placed::<Calls>(&rows, 256);
    let sub = tables
        .declare_subscriber("t/a", Locality::Any, KeyForm::default(), 1)
        .expect("under the subscribers' bound")
        .handle;
    let token = tables
        .declare_token("t/a", KeyForm::default())
        .expect("under the tokens' bound");
    assert_eq!(
        tables
            .declare_token("t/b", KeyForm::default())
            .map_err(|refused| refused.why),
        Err(RegisterError::TableFull),
        "past the tokens' bound, a row of the table standing free"
    );
    assert!(tables.subscribers().len() < tables.subscribers_table().capacity());
    assert_eq!(
        DeclaredRow::of(token.handle).row,
        tables
            .slots_of(DeclaredTable::Subscribers)
            .nth_live(1)
            .expect("the token's row follows the subscriber's"),
        "one table holds the subscriber and the token"
    );
    let reached: Vec<SubscriberHandle> = tables
        .subscribers_for("t/a", false)
        .map(|(handle, _)| handle)
        .collect();
    assert_eq!(
        reached,
        [sub],
        "CONTROL: a sample reaches the subscriber alone"
    );
    {
        use crate::declare::liveliness_subscriber::LocalLivelinessSubscribers;
        let told = tables
            .liveliness_lent()
            .fire_matching("t/a", false, |_| true, |_, _| {});
        assert_eq!(told, 0, "a peer's token reaches no token of the session's");
    }
    let tokens: Vec<TokenHandle> = tables.tokens().iter().map(|(handle, _)| handle).collect();
    assert_eq!(tokens, [token.handle]);
    assert_eq!(tables.tokens().len(), 1, "the refused one is not counted");
    let steps = |tables: &SessionTables<Calls, Region>| {
        let walked = || crate::session_tables::plans::WALKED.with(core::cell::Cell::get);
        let before = walked();
        let found = tables.tokens().next_from(&mut 0).is_some();
        (found, walked() - before)
    };
    assert_eq!(
        steps(&tables),
        (true, 2),
        "CONTROL: past the subscriber's row"
    );
    assert!(
        tables.tokens().get(sub.tag()).is_none(),
        "a subscriber's row is no token"
    );
    let word = DeclaredRow {
        table: DeclaredTable::Subscribers,
        row: DeclaredRow::of(token.handle).row,
    };
    assert_eq!(
        tables.entity_of(word).map(|(id, _)| id),
        None,
        "named as a subscriber, no subscriber"
    );
    assert!(
        tables.undeclare_entity(word).is_none(),
        "undeclared as a subscriber, no subscriber"
    );
    let undeclared = tables
        .undeclare_entity(DeclaredRow::of(token.handle))
        .expect("the token's own name undeclares it");
    assert!(matches!(undeclared.taken, Some(TakenRow::Token)));
    assert_eq!(undeclared.id, token.id);
    assert!(!tables.tokens().holds_slot(token.handle));
    assert!(tables.tokens().is_empty() && tables.tokens().iter().next().is_none());
    assert_eq!(
        steps(&tables),
        (false, 0),
        "no row is read where no token stands"
    );
}

/// An entity's row keeps the loan of its key (`KeyLoan`), written as the row is put: the key's
/// text where the row keeps it and, for a key no declaration names, no declaration and nothing it
/// covers; the owner word, the ABI's alone, zero until the ABI writes it there, and read back at one
/// address while the row stands, each row its own; none once the row is undeclared, and a row put
/// in the slot it freed is lent its own key with no owner. The CONTROL is the entity read through
/// the same words. Turned red by a row put with the words its slot's last row left (`owner`), by
/// a loan of another text (`text`, `KeyLoan::lent_text`), by a write of the owner that touches
/// another word, or by words answered for a row undeclared.
#[test]
fn an_entitys_row_lends_its_key_and_keeps_the_abis_word_while_it_stands() {
    let rows = small_rows();
    let (mut tables, _) = placed::<Calls>(&rows, 256);
    let first = tables
        .declare_subscriber("k/a", Locality::Any, KeyForm::default(), 1)
        .expect("under the subscribers' bound")
        .handle;
    let second = tables
        .declare_subscriber("k/bb", Locality::Any, KeyForm::default(), 2)
        .expect("under the subscribers' bound")
        .handle;
    let (a, b) = (DeclaredRow::of(first), DeclaredRow::of(second));
    assert_eq!(
        KEY_LOAN_WORDS, 5,
        "a loan's five words: the four a key is lent in and the declaration's row"
    );
    // The text the words lend, read where they say it lies.
    let lent = |words: NonNull<[usize; KEY_LOAN_WORDS]>| {
        // SAFETY: the words are a standing row's loan, whose text stands with the row.
        std::string::String::from(unsafe { KeyLoan::lent_text(words) })
    };
    assert!(tables.entity_of(a).is_some(), "CONTROL: the row stands");
    let at = tables
        .entity_key_loan(a)
        .expect("a standing row keeps its words");
    assert_eq!(lent(at), "k/a", "text");
    // SAFETY: the words lie in the row, which stands, and nothing else reads them meanwhile.
    unsafe {
        let words = *at.cast::<[usize; 4]>().as_ptr();
        assert_eq!(words[2..], [0; 2], "no declaration, no owner");
        assert_eq!(lent_with(at), None, "no row");
        (*at.as_ptr())[3] = 0xA9;
        assert_eq!((*at.as_ptr())[3], 0xA9, "the owner, where it is written");
        assert_eq!(
            ((*at.as_ptr())[2], lent_with(at)),
            (0, None),
            "the owner's write touches no other word"
        );
    }
    assert_eq!(lent(at), "k/a", "the owner's write leaves the text");
    assert_eq!(
        tables.entity_key_loan(a),
        Some(at),
        "at one address while the row stands"
    );
    assert_eq!(
        tables.entity_of_key_loan(at),
        Some(a),
        "the words' address names their row"
    );
    let other = tables.entity_key_loan(b).expect("the second row's words");
    assert_eq!(
        tables.entity_of_key_loan(other),
        Some(b),
        "each row by its own words"
    );
    assert_ne!(other, at, "each row its own");
    assert_eq!(lent(other), "k/bb", "text");
    // SAFETY: as above.
    unsafe {
        assert_eq!((*other.as_ptr())[3], 0, "the other row's owner untouched");
    }
    assert!(tables.undeclare_subscriber(first).is_some());
    assert_eq!(tables.entity_key_loan(a), None, "none once undeclared");
    assert_eq!(
        tables.entity_of_key_loan(at),
        None,
        "words of a row undeclared name nothing"
    );
    let again = tables
        .declare_subscriber("k/c", Locality::Any, KeyForm::default(), 3)
        .expect("the freed slot takes it")
        .handle;
    let words = tables
        .entity_key_loan(DeclaredRow::of(again))
        .expect("the new row's words");
    assert_eq!(lent(words), "k/c", "text");
    // SAFETY: as above.
    unsafe {
        assert_eq!((*words.as_ptr())[3], 0, "owner");
    }
}

/// An entity's loan names the declaration its row lends its key with: the one of the entity's own
/// key where the row holds one, else the one the key is named by, by its row, the address of its
/// count of holders, the word the ABI reads no more left zero; the CONTROL is a key named by no
/// declaration, lent with none. Turned red by a loan written with the prefix where the entity's own
/// declaration is another (`own`), or with another row's count (`count`).
#[test]
fn an_entitys_loan_names_the_declaration_its_row_lends_its_key_with() {
    let mut tables = of_build::<Calls>();
    let prefix = tables.declare_keyexpr("demo/").unwrap();
    let own = tables.declare_keyexpr("demo/own").unwrap();
    let loan_of = |tables: &Tables, row| tables.entity_key_loan(row).expect("the row's words");
    // One word of the loan; the declaration's row is read as its type, which none leaves unwritten.
    // SAFETY: the words are a standing row's loan, read while nothing writes them.
    let word = |loan: NonNull<[usize; KEY_LOAN_WORDS]>, at: usize| unsafe { (*loan.as_ptr())[at] };
    let count_of = |tables: &Tables, handle: KeyexprHandle| {
        let row = tables.keyexprs().declared(handle).unwrap();
        row.held_at().addr().get()
    };
    let form = KeyForm {
        prefix: Some(prefix.handle),
        own: None,
        retraction: Retraction::ById,
    };
    let named = tables
        .declare_subscriber("demo/x", Locality::Any, form, 1)
        .unwrap();
    let loan = loan_of(&tables, DeclaredRow::of(named.handle));
    assert_eq!(word(loan, 1), "demo/x".len(), "text");
    assert_eq!(word(loan, 2), count_of(&tables, prefix.handle), "count");
    assert_eq!(word(loan, 3), 0, "owner");
    assert_eq!(lent_with(loan), Some(prefix.handle), "row");

    let owning = KeyForm {
        own: Some(OwnDeclaration::held(own.handle)),
        ..form
    };
    let token = tables.declare_token("demo/own", owning).unwrap();
    let loan = loan_of(&tables, DeclaredRow::of(token.handle));
    assert_eq!(word(loan, 2), count_of(&tables, own.handle), "own");
    assert_eq!(lent_with(loan), Some(own.handle), "own");

    let bare = tables
        .declare_subscriber("demo/y", Locality::Any, KeyForm::default(), 2)
        .unwrap();
    let loan = loan_of(&tables, DeclaredRow::of(bare.handle));
    assert_eq!(
        (word(loan, 2), word(loan, 3), lent_with(loan)),
        (0, 0, None),
        "CONTROL: lent with no declaration"
    );
}

/// A key named by a declaration on a set is lent as its text alone (`link-sets`): the program
/// may name the key on any link, and the declaration names it only on the links of its set. The
/// CONTROL is the same key named by a declaration on every link, lent with it. Turned red by a
/// loan that names a declaration whose links are a set (`admit_key`).
#[cfg(feature = "link-sets")]
#[test]
fn a_key_named_by_a_declaration_on_a_set_is_lent_as_its_text_alone() {
    let mut tables = of_build::<Calls>();
    let on_set = tables
        .declare_keyexpr_on("demo/", only(2), false, None)
        .unwrap();
    let anywhere = tables.declare_keyexpr("demo/").unwrap();
    let form = |handle| KeyForm {
        prefix: Some(handle),
        own: None,
        retraction: Retraction::ById,
    };
    let loan_of = |tables: &Tables, row| tables.entity_key_loan(row).expect("the row's words");
    // SAFETY: the words are a standing row's loan, read while nothing writes them.
    let word = |loan: NonNull<[usize; KEY_LOAN_WORDS]>, at: usize| unsafe { (*loan.as_ptr())[at] };
    let set = tables
        .declare_subscriber("demo/x", Locality::Any, form(on_set.handle), 1)
        .unwrap();
    let loan = loan_of(&tables, DeclaredRow::of(set.handle));
    assert_eq!(word(loan, 1), "demo/x".len(), "text");
    assert_eq!(
        (word(loan, 2), lent_with(loan)),
        (0, None),
        "a set's declaration lends nothing"
    );
    let every = tables
        .declare_subscriber("demo/y", Locality::Any, form(anywhere.handle), 2)
        .unwrap();
    let loan = loan_of(&tables, DeclaredRow::of(every.handle));
    assert_ne!(
        word(loan, 2),
        0,
        "CONTROL: lent with the declaration on every link"
    );
}

/// Declare a queryable on `key` through the one declaration, a history cache's with `cache`.
fn declare_queryable_as(
    tables: &mut SessionTables<Calls, Region>,
    key: &str,
    cache: bool,
    callback: u32,
) -> Result<DeclaredRow, RegisterError> {
    tables
        .declare_entity(
            key,
            KeyForm::default(),
            EntityAsk::queryable(Locality::Any, false, cache, callback),
        )
        .map(|declared| declared.row)
        .map_err(|refused| refused.why)
}

/// Placed tables held to `rows`.
fn held_tables(rows: &TableRows) -> SessionTables<Calls, Region> {
    placed::<Calls>(rows, 256).0
}

/// The rows kept for history caches are lent beside the application's queryables, taken by a
/// cache's queryable and never by an application's, and a cache past them takes a row of
/// `MAX_QUERYABLES`. Turned red by `TableRows::queryable_rows` leaving the kept rows out of the
/// one table, by `crowded_room` letting an application take a kept row or counting a
/// cache within the share against the application's bound, or by `counted_under` telling the rows
/// apart by another mark than the row's.
#[test]
fn history_caches_take_the_rows_kept_for_them_and_then_a_common_one() {
    let rows = TableRows {
        queryables: 1,
        history_queryables: 2,
        ..small_rows()
    };
    assert_eq!(rows.queryable_rows(), 3);
    let mut tables = held_tables(&rows);
    assert_eq!(
        tables.history_queryables(),
        HistoryQueryables {
            reserved: 2,
            share: 2,
            declared: 0
        },
        "the caches take every kept row until the session states less"
    );
    let app = declare_queryable_as(&mut tables, "h/app", false, 1).expect("the common row");
    assert_eq!(
        declare_queryable_as(&mut tables, "h/app2", false, 2),
        Err(RegisterError::TableFull),
        "an application's queryable takes no kept row"
    );
    declare_queryable_as(&mut tables, "h/c1", true, 3).expect("a kept row");
    declare_queryable_as(&mut tables, "h/c2", true, 4).expect("the other kept row");
    assert_eq!(
        declare_queryable_as(&mut tables, "h/c3", true, 5),
        Err(RegisterError::TableFull),
        "past the kept rows a cache takes a common row, which the application's holds"
    );
    assert!(tables.undeclare_entity(app).is_some());
    declare_queryable_as(&mut tables, "h/c3", true, 5).expect("the common row, now free");
    assert_eq!(tables.history_queryables().declared, 3);
    assert_eq!(
        declare_queryable_as(&mut tables, "h/app", false, 6),
        Err(RegisterError::TableFull),
        "the cache past the share holds the common row"
    );
}

/// With no rows kept a cache's queryable is counted as an application's: the bound
/// `MAX_QUERYABLES` holds both, and there is no share to state, not even of none. Turned red by a
/// cache refused for want of a kept row, or by a share taken where no row is kept.
#[test]
fn with_no_rows_kept_a_cache_takes_a_common_row() {
    let mut tables = held_tables(&small_rows());
    assert_eq!(tables.history_queryables().reserved, 0);
    assert_eq!(
        [0, 1].map(|share| tables.share_history_queryables(share)),
        [Err(ShareRefused { reserved: 0 }); 2]
    );
    declare_queryable_as(&mut tables, "h/c", true, 1).expect("the common row");
    assert_eq!(
        declare_queryable_as(&mut tables, "h/app", false, 2),
        Err(RegisterError::TableFull),
        "the cache holds the one common row"
    );
}

/// The share is stated within the kept rows and refused past them with nothing changed; a lower
/// share keeps the caches declared and sends the next one to the common rows, and the rows it no
/// longer covers stay out of an application's reach. Turned red by `share_history_queryables`
/// taking a share past the kept rows, or by a lowered share lending a kept row to an
/// application.
#[test]
fn a_share_is_stated_within_the_kept_rows() {
    let rows = TableRows {
        queryables: 1,
        history_queryables: 2,
        ..small_rows()
    };
    let mut tables = held_tables(&rows);
    assert_eq!(
        tables.share_history_queryables(3),
        Err(ShareRefused { reserved: 2 })
    );
    assert_eq!(
        tables.history_queryables().share,
        2,
        "a refusal changes nothing"
    );
    declare_queryable_as(&mut tables, "h/c1", true, 1).expect("a kept row");
    assert_eq!(tables.share_history_queryables(0), Ok(()));
    assert_eq!(
        tables.history_queryables(),
        HistoryQueryables {
            reserved: 2,
            share: 0,
            declared: 1
        },
        "the cache declared stays"
    );
    assert_eq!(
        declare_queryable_as(&mut tables, "h/app", false, 2),
        Err(RegisterError::TableFull),
        "the cache past the lowered share holds the common row, and no kept row is lent"
    );
    assert_eq!(tables.share_history_queryables(2), Ok(()));
    declare_queryable_as(&mut tables, "h/app", false, 2).expect("the common row again");
    declare_queryable_as(&mut tables, "h/c2", true, 3).expect("the second kept row");
}

/// The session's own queryables are rows of the one table of entities, of a kind of their own:
/// held to their own bound there, reached by no sample's walk and no peer token's fan, asked
/// through the queryables' view alone, their completeness kept on the row, read back as a
/// queryable by its own name and by no other of the table's names, and undeclared by that name
/// alone. The CONTROL is the subscriber on the same key, which a sample reaches and a query
/// does not. Turned red by `declare_queryable` writing a row of another kind or none, by
/// `crowded_room` counting another kind's rows for a queryable, by a walk of the
/// samples or of the queryables that does not pass a row of the other kind by, by a row that drops
/// its completeness, or by `end_entity` handing a queryable back as another kind.
#[test]
fn the_sessions_queryables_are_rows_of_the_one_table_of_entities() {
    let rows = small_rows();
    let (mut tables, _) = placed::<Calls>(&rows, 256);
    let sub = tables
        .declare_subscriber("q/a", Locality::Any, KeyForm::default(), 1)
        .expect("under the subscribers' bound")
        .handle;
    let qbl = tables
        .declare_queryable("q/a", Locality::Any, true, KeyForm::default(), 2)
        .expect("under the queryables' bound");
    let refused = tables
        .declare_queryable("q/b", Locality::Any, false, KeyForm::default(), 3)
        .unwrap_err();
    assert_eq!(
        (refused.why, handed(refused.callback)),
        (RegisterError::TableFull, 3),
        "past the queryables' bound, a row of the table standing free"
    );
    assert!(tables.subscribers().len() < tables.subscribers_table().capacity());
    assert_eq!(
        DeclaredRow::of(qbl.handle).row,
        tables
            .slots_of(DeclaredTable::Subscribers)
            .nth_live(1)
            .expect("the queryable's row follows the subscriber's"),
        "one table holds the subscriber and the queryable"
    );
    let reached: Vec<SubscriberHandle> = tables
        .subscribers_for("q/a", false)
        .map(|(handle, _)| handle)
        .collect();
    assert_eq!(
        reached,
        [sub],
        "CONTROL: a sample reaches the subscriber alone"
    );
    {
        use crate::declare::liveliness_subscriber::LocalLivelinessSubscribers;
        let told = tables
            .liveliness_lent()
            .fire_matching("q/a", false, |_| true, |_, _| {});
        assert_eq!(told, 0, "a peer's token reaches no queryable");
    }
    {
        use crate::query::LocalQueryables;
        let mut asked = Vec::new();
        let fired = tables.queryables_lent().fire_matching_queryables(
            "q/a",
            crate::pubsub::HeardFrom::remote_through(
                false,
                crate::link_restriction::FaceLink::UNNAMED,
            ),
            None,
            |handle, row| {
                asked.push((handle, *row.row()));
            },
        );
        assert_eq!(fired, 1);
        assert_eq!(
            asked,
            [(qbl.handle, 2)],
            "a query reaches the queryable alone"
        );
    }
    assert!(
        tables
            .queryables()
            .get(qbl.handle)
            .expect("the queryable's row")
            .complete(),
        "its completeness is kept on its row"
    );
    assert!(
        tables.queryables().get(sub.tag()).is_none(),
        "a subscriber's row is no queryable"
    );
    assert_eq!(
        tables
            .entity_of(DeclaredRow::of(qbl.handle))
            .map(|(id, _)| id),
        Some(qbl.id)
    );
    let word = DeclaredRow {
        table: DeclaredTable::Subscribers,
        row: DeclaredRow::of(qbl.handle).row,
    };
    assert_eq!(
        tables.entity_of(word).map(|(id, _)| id),
        None,
        "named as a subscriber, no subscriber"
    );
    assert!(
        tables.undeclare_entity(word).is_none(),
        "undeclared as a subscriber, no subscriber"
    );
    let undeclared = tables
        .undeclare_entity(DeclaredRow::of(qbl.handle))
        .expect("the queryable's own name undeclares it");
    assert!(matches!(undeclared.taken, Some(TakenRow::Queryable(2))));
    assert_eq!(undeclared.id, qbl.id);
    assert!(!tables.queryables().holds_slot(qbl.handle));
}

/// Every kind's row of the one table of entities is admitted and written by one body, which keeps
/// each kind's facts and moves the epoch a sample's match cache is read under for a subscriber
/// alone: a queryable keeps its origin and completeness, a liveliness subscriber its history, and
/// neither, nor a token, moves the epoch. The CONTROL is the subscriber, which moves it by one.
/// Turned red by `write_row` moving the epoch for a row no sample reaches, or dropping a field
/// of `RowFacts` it was handed.
#[test]
fn one_write_keeps_each_kinds_facts_and_moves_the_sample_epoch_for_subscribers_alone() {
    use crate::pubsub::LocalSubscribers;
    let mut tables = of_build::<Calls>();
    let start = tables.epoch();
    let qbl = tables
        .declare_queryable("e/q", Locality::Remote, true, KeyForm::default(), 1)
        .unwrap();
    let live = tables
        .declare_liveliness_subscriber("e/l", true, KeyForm::default(), 2)
        .unwrap();
    tables.declare_token("e/t", KeyForm::default()).unwrap();
    assert_eq!(tables.epoch(), start, "no row a sample reaches was written");
    let row = tables
        .queryables()
        .get(qbl.handle)
        .expect("the queryable's row");
    assert_eq!(row.origin(), Locality::Remote);
    assert!(row.complete());
    assert!(tables
        .liveliness_subscribers()
        .get(live.handle)
        .expect("the liveliness subscriber's row")
        .history());
    subscribe(&mut tables, "e/s", Locality::Any, 3);
    assert_eq!(
        tables.epoch(),
        start.wrapping_add(1),
        "CONTROL: a subscriber's row moves it"
    );
}

#[test]
fn a_key_the_key_arena_has_no_room_for_is_refused_as_a_full_table() {
    let rows = small_rows();
    let (mut tables, _) = placed::<Calls>(&rows, 16);
    let long = "k".repeat(64);
    let refused = tables
        .declare_subscriber(&long, Locality::Any, KeyForm::default(), 1)
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    assert_eq!(handed(refused.callback), 1);
    // Nothing was taken: a key that fits is declared under the first id.
    assert_eq!(
        tables
            .declare_subscriber("k", Locality::Any, KeyForm::default(), 2)
            .unwrap()
            .id,
        1
    );
}

/// A declaration of any kind refused through the one declaration body spends no entity id and
/// keeps no key: refused for want of room for its key in the key arena, and for want of an id,
/// it leaves the arena's blocks, the declarations and the rows as they were, and the next entity
/// takes the id the refused one would have.
///
/// Turned red by `admit_key` taking an id or keeping the key of a declaration it refuses
/// (`first id`, `no block kept`), or by an arm of `declare_entity_on` that admits a kind past
/// its key's refusal (`refused`).
#[test]
fn a_refused_declaration_spends_no_id_and_keeps_no_key() {
    let rows = small_rows();
    let (mut tables, space) = placed::<Calls>(&rows, 16);
    let used = space.counts().used;
    let long = "k".repeat(64);
    let asks: [EntityAsk<'_, Calls>; 4] = [
        EntityAsk::subscriber(Locality::Any, 1),
        EntityAsk::queryable(Locality::Any, false, false, 2),
        EntityAsk::token(),
        EntityAsk::liveliness_subscriber(false, 3),
    ];
    for ask in asks {
        let refused = tables
            .declare_entity(&long, KeyForm::default(), ask)
            .unwrap_err();
        assert_eq!(refused.why, RegisterError::TableFull, "refused");
    }
    assert_eq!(space.counts().used, used, "no block kept");
    assert_eq!(tables.keyexprs().len(), 0);
    assert_eq!(tables.subscribers().len(), 0);
    assert_eq!(tables.next_entity_id(), Some(1), "first id");

    tables.entity_ids_from(None);
    let refused = tables
        .declare_entity("k", KeyForm::default(), EntityAsk::token())
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::IdsExhausted);
    assert_eq!(space.counts().used, used, "no block kept without an id");
    assert_eq!(tables.subscribers().len(), 0);
}

/// A key's text is read for its facts once by the declaration of an entity whose row keeps them,
/// and not at all by one the tables refuse or by a write filter's, whose row keeps none.
///
/// Turned red by an admission that reads the facts for every row (`admit_key`), or before the
/// declaration is admitted (`write_row`).
#[test]
fn a_declaration_reads_its_keys_facts_once_and_only_for_a_row_that_keeps_them() {
    let read = crate::keyexpr_match::keys_read;
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        subscribers: 1,
        ..rows()
    });
    let filter = EntityAsk::WriteFilter {
        plane: Plane::Subscribers,
        count_local: false,
        count_peers: true,
        ask: Some(false),
        schema: None,
    };
    let subscriber = |callback| EntityAsk::subscriber(Locality::Any, callback);
    let before = read();
    tables
        .declare_entity("demo/a", KeyForm::default(), filter)
        .map_err(|refused| refused.why)
        .expect("a write filter");
    assert_eq!(read() - before, 0, "a write filter's row keeps no facts");
    tables
        .declare_entity("demo/a", KeyForm::default(), subscriber(1))
        .map_err(|refused| refused.why)
        .expect("a subscriber");
    assert_eq!(read() - before, 1, "read once for the row that keeps them");
    let refused = tables
        .declare_entity("demo/b", KeyForm::default(), subscriber(2))
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    assert_eq!(read() - before, 1, "not read for a row refused");
}

/// A declaration refused at its entity's row gives back every hold it took: the declaration its
/// key is named by is held as before, the one of its own key its caller handed stays the
/// caller's, and the refusal names no hold for the caller to let go of.
///
/// Turned red by `admit_key` taking a hold before the row's room
/// is known (`as before`), or by a refusal that takes the hold its caller handed (`the
/// caller's`).
#[test]
fn a_refused_insert_gives_back_every_hold_it_took() {
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        subscribers: 1,
        ..rows()
    });
    subscribe(&mut tables, "demo/a", Locality::Any, 1);
    let held = tables.declare_keyexpr("demo").unwrap();
    let holds = |tables: &Tables, handle| tables.keyexprs().declared(handle).map(|row| row.holds());
    let named = KeyForm {
        prefix: Some(held.handle),
        own: None,
        retraction: Retraction::ById,
    };
    let refused = tables
        .declare_entity("demo/b", named, EntityAsk::subscriber(Locality::Any, 2))
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    assert!(matches!(refused.callback, TakenRow::Subscriber(2)));
    assert_eq!(holds(&tables, held.handle), Some(1), "as before");

    let own = tables.declare_keyexpr("demo/c").unwrap();
    let handed = KeyForm {
        prefix: Some(held.handle),
        own: Some(OwnDeclaration::handed(own)),
        retraction: Retraction::ById,
    };
    let refused = tables
        .declare_entity("demo/c/x", handed, EntityAsk::subscriber(Locality::Any, 3))
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    assert_eq!(holds(&tables, held.handle), Some(1), "as before");
    assert_eq!(holds(&tables, own.handle), Some(1), "the caller's");
    assert_eq!(
        tables.undeclare_keyexpr(own.handle),
        Some(own.id),
        "the caller's hold is the one left"
    );
}

/// Each kind of the one table of entities is held to its own bound: at its bound a kind is
/// refused while the table has room and another kind is admitted, and each kind's walk reads its
/// own rows alone.
///
/// Turned red by `crowded_room` reading another kind's count, or by a view's walk
/// that reads every kind.
#[test]
fn a_kind_at_its_bound_is_refused_while_another_kind_admits() {
    let rows = small_rows();
    let (mut tables, _) = placed::<Calls>(&rows, 256);
    tables
        .declare_queryable("q/1", Locality::Any, false, KeyForm::default(), 1)
        .expect("CONTROL: under the queryables' bound");
    let refused = tables
        .declare_queryable("q/2", Locality::Any, false, KeyForm::default(), 2)
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    assert!(tables.subscribers().len() < tables.subscribers_table().capacity());
    tables
        .declare_token("t/1", KeyForm::default())
        .expect("another kind admits");
    assert!(tables.declare_token("t/2", KeyForm::default()).is_err());
    tables
        .declare_liveliness_subscriber("l/1", false, KeyForm::default(), 3)
        .expect("another kind admits");
    for (n, key) in [(4, "s/1"), (5, "s/2")] {
        tables
            .declare_subscriber(key, Locality::Any, KeyForm::default(), n)
            .expect("under the subscribers' bound");
    }
    assert_eq!(tables.tokens().iter().count(), 1);
    assert_eq!(tables.queryables().iter().count(), 1);
    assert_eq!(tables.liveliness_subscribers().iter().count(), 1);
    // Asked on every row's own key, so the walk reads no other kind's row even where the key is
    // that row's, and no wildcard is asked of a build that reads none.
    let walked: usize = ["q/1", "t/1", "l/1", "s/1", "s/2"]
        .into_iter()
        .map(|key| tables.subscribers_for(key, false).count())
        .sum();
    assert_eq!(walked, 2);
    assert_eq!(tables.subscribers().len(), 5);
}

/// A declaration counts its table's rows under its kind only once the slots taken reach the kind's
/// bound: under it the kind has room whatever took them. Once they do, the count decides: a kind
/// with room of its own is admitted beside the other kind's rows, and one at its bound refused. The
/// same for a write filter's plane. Turned red by a count of the rows under the bound, by the slots
/// taken read as the kind's own rows (the second subscriber is then refused), or by a bound of no
/// rows answered without its refusal.
#[test]
fn a_kinds_rows_are_counted_only_where_the_tables_slots_reach_its_bound() {
    type Placed = SessionTables<Calls, Region>;
    fn subscribe(tables: &mut Placed, key: &str) -> (usize, Result<(), RegisterError>) {
        quota_counts::of(|| {
            tables
                .declare_subscriber(key, Locality::Any, KeyForm::default(), 1)
                .map(|_| ())
                .map_err(|refused| refused.why)
        })
    }
    fn filter(tables: &mut Placed, plane: Plane, key: &str) -> (usize, Result<(), RegisterError>) {
        quota_counts::of(|| tables.declare_write_filter(plane, key, false).map(|_| ()))
    }
    let rows = TableRows {
        subscribers: 2,
        queryables: 2,
        tokens: 0,
        publishers: 2,
        queriers: 1,
        ..small_rows()
    };
    let (mut tables, _) = placed::<Calls>(&rows, 512);
    assert_eq!(subscribe(&mut tables, "s/1"), (0, Ok(())), "an empty table");
    let (counts, token) = quota_counts::of(|| tables.declare_token("t/1", KeyForm::default()));
    assert!(counts > 0, "CONTROL: a bound the slots reach is counted");
    assert_eq!(
        token.err().map(|refused| refused.why),
        Some(RegisterError::TableFull),
        "a bound of no rows"
    );
    let (counts, queryable) = quota_counts::of(|| {
        tables.declare_queryable("q/1", Locality::Any, false, KeyForm::default(), 2)
    });
    assert_eq!((counts, queryable.is_ok()), (0, true), "one slot of two");
    let (counts, second) = subscribe(&mut tables, "s/2");
    assert!(counts > 0, "the slots taken reach the bound");
    assert_eq!(second, Ok(()), "a queryable's row is not a subscriber's");
    assert_eq!(
        subscribe(&mut tables, "s/3").1,
        Err(RegisterError::TableFull)
    );

    let querier = Plane::Queryables {
        complete_required: false,
    };
    assert_eq!(filter(&mut tables, Plane::Subscribers, "p/1"), (0, Ok(())));
    let (counts, first) = filter(&mut tables, querier, "g/1");
    assert!(counts > 0, "a publisher's slot reaches the queriers' bound");
    assert_eq!(first, Ok(()));
    assert_eq!(
        filter(&mut tables, querier, "g/2").1,
        Err(RegisterError::TableFull)
    );
}

/// Rows of one text take one block of the key arena between them, whoever made the first: a
/// subscriber on a key the session declared shares the declaration's block. The CONTROL is a
/// subscriber on another text, which takes a block of its own.
#[test]
fn rows_of_one_text_share_its_block() {
    let rows = small_rows();
    let (mut tables, space) = placed::<Calls>(&rows, 256);
    tables.declare_keyexpr("a/shared").unwrap();
    let one = space.counts().used;
    tables
        .declare_subscriber("a/shared", Locality::Any, KeyForm::default(), 1)
        .unwrap();
    assert_eq!(
        space.counts().used,
        one,
        "the subscriber shares the declaration's block"
    );
    tables
        .declare_subscriber("a/other", Locality::Any, KeyForm::default(), 2)
        .unwrap();
    assert!(
        space.counts().used > one,
        "CONTROL: another text takes a block of its own"
    );
}

/// A write filter's row and its Interest's hold one block of the key arena between them, and both
/// rows are dropped where they lie when the filter is undeclared: the arena has every byte back,
/// and the next filter on the key takes a block again. Turned red by an undeclaration that leaves
/// a row's key held, or one that drops neither row.
#[test]
fn an_undeclared_write_filter_gives_its_key_back_where_its_rows_lay() {
    let rows = small_rows();
    let (mut tables, space) = placed::<Calls>(&rows, 256);
    let before = space.counts().used;
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "w/k", false)
        .unwrap();
    let held = space.counts().used;
    assert!(held > before, "CONTROL: the filter's key takes a block");
    assert!(
        filter.interest.is_some(),
        "the filter asks the peers by an Interest"
    );
    let asked = filter.interest.map(|opened| asked_id(&tables, opened));
    let gone = tables
        .undeclare_write_filter(filter.handle, |_, _| unreachable!("no listener on it"))
        .unwrap();
    assert_eq!(gone.interest_final, asked);
    assert_eq!(gone.keyexpr, None);
    assert_eq!(
        space.counts().used,
        before,
        "both rows' holds of the block went with them"
    );
    assert!(tables.write_filters().get(filter.handle).is_none());
    assert_eq!(held_interests(&tables), 0);
    let again = tables
        .declare_write_filter(Plane::Subscribers, "w/k", false)
        .unwrap();
    assert_eq!(
        space.counts().used,
        held,
        "the next filter takes the block again"
    );
    assert_ne!(again.handle, filter.handle);
}

/// The gets' table holds the rows its open gives it, and none past the build's bound of them
/// (`PENDING_GET_ROWS`). Turned red by a table lent the rows it was asked for whatever the build
/// admits.
#[test]
fn the_gets_table_holds_a_row_for_each_query_and_snapshot_pending() {
    let gets = |pending_gets| {
        let rows = TableRows {
            pending_gets,
            ..small_rows()
        };
        placed::<Calls>(&rows, 64)
            .0
            .pending_gets_table()
            .map(|gets| gets.capacity())
    };
    assert_eq!(gets(1), Some(1));
    assert_eq!(gets(PENDING_GET_ROWS), Some(PENDING_GET_ROWS));
    assert_eq!(gets(PENDING_GET_ROWS + 1), Some(PENDING_GET_ROWS));
}

/// Queries and liveliness snapshots take the rows of one table under one bound: either kind takes all
/// of it, a get of either past it is refused before its callback is taken (`has_room_for_get`), and
/// the row a retired get gives back holds the next of the other kind. The CONTROL is the gets under
/// the bound, held. Turned red by a bound of either kind's own.
#[cfg(feature = "liveliness-get")]
#[test]
fn gets_of_both_kinds_share_one_bound() {
    use GetKind::{Query, Snapshot};
    for [first, second, next] in [
        [Snapshot, Snapshot, Query],
        [Query, Query, Snapshot],
        [Query, Snapshot, Snapshot],
    ] {
        let mut tables = of_build::<Calls>();
        tables.limit_to(&TableRows {
            pending_gets: 2,
            ..rows()
        });
        let any = |tables: &mut Tables, kind, callback| {
            tables.begin_get(
                PendingGetAsk {
                    kind,
                    accept: ReplyAcceptance::Any,
                    mode: ConsolidationMode::None,
                    deadline: u64::MAX,
                },
                callback,
            )
        };
        let held = any(&mut tables, first, 1).expect("CONTROL: the first is held");
        assert!(tables.has_room_for_get(second));
        any(&mut tables, second, 2).expect("CONTROL: the second is held");
        for kind in [Query, Snapshot] {
            assert!(!tables.has_room_for_get(kind));
            let refused = any(&mut tables, kind, 3).unwrap_err();
            assert_eq!(
                (refused.why, refused.callback),
                (RegisterError::TableFull, 3)
            );
        }
        assert!(tables.cancel_get(held.handle, |_| {}).is_some());
        any(&mut tables, next, 4).expect("the row given back holds the next");
        assert!(!tables.has_room_for_get(first));
    }
}

/// Each snapshot a table of many gets holds is found by its Interest's id whatever queries lie around
/// it, whichever snapshot was named last and whichever of them is retired. The CONTROL is the
/// queries, which no Interest's id names. Turned red by a lookup that reads the row named last
/// alone, or that answers a retired snapshot's id.
#[cfg(feature = "liveliness-get")]
#[test]
fn snapshots_are_found_whichever_was_named_last_or_is_retired() {
    let mut tables = of_build::<Calls>();
    let mut held = Vec::new();
    for callback in 0..4 {
        begun_get(&mut tables, GetKind::Query, callback);
        held.push(begun_get(&mut tables, GetKind::Snapshot, callback).handle);
    }
    // One in the middle, the latest, the first, and the one left.
    for retired in [1, 2, 0, 0] {
        for get in &held {
            let id = tables.snapshot_interest(*get).expect("a snapshot's id");
            // Twice: named last, it is the row read first.
            for _ in 0..2 {
                assert_eq!(tables.snapshot_get(id), Some(*get));
            }
        }
        let gone = held.remove(retired);
        let id = tables.snapshot_interest(gone).expect("a snapshot's id");
        assert!(tables.cancel_get(gone, |_| {}).is_some());
        assert_eq!(tables.snapshot_get(id), None, "retired");
    }
    assert_eq!(tables.snapshot_get(0), None, "a query is asked under none");
    assert_eq!(
        tables.pending_gets_table().map(|gets| gets.len()),
        Some(4),
        "CONTROL: the queries stand"
    );
}

/// A snapshot asked of one face ends answered at that face's DeclFinal, its leg owed as the engine
/// owes it: its bit set in the row's column and the row named by its Interest's id; the end read
/// once the leg is asked leaves the face's leg owed, and the one Final the face owes ends that leg
/// and, with it, the snapshot, which the tables then owe as ended. The CONTROL is the snapshot
/// after that read: standing, with no end owed. Turned red by a snapshot's row that owes a leg no
/// face holds, or a face's leg held owing more than its Final.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_snapshot_of_one_face_ends_at_the_faces_final() {
    let mut tables = of_build::<Calls>();
    tables.limit_to(&rows());
    let snapshot = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Snapshot,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            1,
        )
        .expect("a snapshot's row")
        .handle;
    let face = 1;
    assert!(
        tables.owe_leg(snapshot, face, crate::get_legs::LegOwes::Final),
        "the face's leg is counted in the snapshot's row"
    );
    assert_eq!(
        tables.settle_get_issue(snapshot, &[], None),
        Some(LegEnded::Owed),
        "read once its leg is asked, it stands"
    );
    assert_eq!(
        tables.take_ended_gets(),
        None,
        "CONTROL: the snapshot stands for its face's Final"
    );
    assert_eq!(
        tables
            .snapshot_interest(snapshot)
            .and_then(|id| tables.snapshot_get(id)),
        Some(snapshot),
        "its Interest's id names it"
    );
    assert_eq!(tables.answer_leg(snapshot, face), Some(LegEnded::Over));
    let claim = tables.take_ended_gets().expect("the snapshot ended");
    assert_eq!(claimed(&tables, claim), [(snapshot, GetFate::Answered)]);
}

/// A build that asks for no liveliness snapshot holds queries alone: a snapshot finds no row
/// whatever the table has free. The CONTROL is a query, held.
#[cfg(not(feature = "liveliness-get"))]
#[test]
fn a_build_without_snapshots_holds_no_snapshot() {
    let mut tables = of_build::<Calls>();
    tables.limit_to(&rows());
    assert!(tables.has_room_for_get(GetKind::Query), "CONTROL");
    assert!(!tables.has_room_for_get(GetKind::Snapshot));
    let refused = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Snapshot,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            1,
        )
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
}

/// The rows of a session that keeps no queryable.
struct NoQueryables;

impl RowCallbacks for NoQueryables {
    type Subscriber = u32;
    type Queryable = u32;
    type LivelinessSubscriber = u32;
    type Matching = u32;
    type Reply = u32;
    type Latch = crate::row_callback::NoCalls;
    type QueryablePresence = Absent;
    type LivelinessPresence = Present;
    type FilterPresence = Present;
    type GetPresence = Present;
    type Told = crate::session_tables::told::Untold;
    type GetLegs = crate::get_legs::OwedLegs<1, 2>;
    type Published<Row> = Unpublished;
}

/// Tables that keep no queryable hold the one table of entities to no queryable's rows, find none
/// and refuse one, handing its callback back. The CONTROL is the same rows on tables that keep
/// queryables, whose one table holds their rows too and takes the declaration. Turned red by a
/// table holding a queryable's rows its tables keep none of, or a declaration admitted there.
#[test]
fn tables_that_keep_no_queryable_hold_none_and_refuse_one() {
    let rows = small_rows();
    let (mut tables, _) = placed::<NoQueryables>(&rows, 256);
    assert_eq!(
        tables.subscribers_table().capacity(),
        rows.entity_rows() - rows.queryables,
        "the one table of entities holds no queryable's rows"
    );
    assert!(tables.queryables().iter().next().is_none());
    let refused = tables
        .declare_queryable("q", Locality::Any, false, KeyForm::default(), 7)
        .unwrap_err();
    assert_eq!(
        (refused.why, handed(refused.callback)),
        (RegisterError::TableFull, 7)
    );
    assert!(!tables.local_declares(
        Plane::Queryables {
            complete_required: false
        },
        "q"
    ));
    let (mut control, _) = placed::<Calls>(&rows, 256);
    assert_eq!(control.subscribers_table().capacity(), rows.entity_rows());
    assert!(
        control
            .declare_queryable("q", Locality::Any, false, KeyForm::default(), 7)
            .is_ok(),
        "CONTROL: tables that keep queryables take one"
    );
}

/// The rows of a session that keeps none of the kinds a build may leave out.
struct NoneKept;

impl RowCallbacks for NoneKept {
    type Subscriber = u32;
    type Queryable = u32;
    type LivelinessSubscriber = u32;
    type Matching = u32;
    type Reply = u32;
    type Latch = crate::row_callback::NoCalls;
    type QueryablePresence = Absent;
    type LivelinessPresence = Absent;
    type FilterPresence = Absent;
    type GetPresence = Absent;
    type Told = crate::session_tables::told::Untold;
    type GetLegs = crate::get_legs::OwedLegs<0, 0>;
    type Published<Row> = Unpublished;
}

/// Tables that keep none of the kinds a build may leave out are described by their set's handle
/// and the key expressions', the subscribers' and the reply hold's lines alone on the lent policy,
/// and refuse a token, a liveliness subscriber, a write filter and a get, finding none of them.
/// The CONTROL is the same rows on tables that keep every kind, which take each declaration. Turned red by a line of a
/// kind the tables keep none of, or a declaration of one admitted.
#[test]
fn tables_that_keep_no_optional_kind_place_none_and_refuse_each() {
    let rows = small_rows();
    // The set's handle, a line of each table's slots, and one of the held replies where the build
    // holds any.
    let held = usize::from(cfg!(feature = "storage-profile"));
    assert_eq!(
        SessionTables::<NoneKept, crate::bounded::Lent>::places(0)
            .seq_lines()
            .len(),
        1 + 2 + held,
        "the optional kinds take no line"
    );
    assert_eq!(
        SessionTables::<Calls, crate::bounded::Lent>::places(0)
            .seq_lines()
            .len(),
        1 + 4 + held,
        "CONTROL: every kind kept takes its lines"
    );
    let (mut tables, _) = placed::<NoneKept>(&rows, 256);
    assert_eq!(
        tables
            .declare_token("t", KeyForm::default())
            .map_err(|refused| refused.why),
        Err(RegisterError::TableFull)
    );
    let refused = tables
        .declare_liveliness_subscriber("l", false, KeyForm::default(), 3)
        .unwrap_err();
    assert_eq!(
        (refused.why, handed(refused.callback)),
        (RegisterError::TableFull, 3)
    );
    assert_eq!(
        tables
            .declare_write_filter(Plane::Subscribers, "w", false)
            .unwrap_err(),
        RegisterError::TableFull
    );
    let refused = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 10,
            },
            5,
        )
        .unwrap_err();
    assert_eq!(
        (refused.why, refused.callback),
        (RegisterError::TableFull, 5)
    );
    assert_eq!(tables.tokens_for("t").count(), 0);
    assert_eq!(tables.next_get_deadline(), None);
    let (mut control, _) = placed::<Calls>(&rows, 256);
    assert!(
        control.declare_token("t", KeyForm::default()).is_ok(),
        "CONTROL: tables that keep tokens take one"
    );
    assert!(control
        .declare_write_filter(Plane::Subscribers, "w", false)
        .is_ok());
    assert!(control
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 10,
            },
            5
        )
        .is_ok());
}

#[test]
fn a_declaration_apart_takes_an_id_of_its_own_and_skips_the_unusable_ones() {
    let mut tables = of_build::<Calls>();
    let shared = tables.declare_keyexpr("k").unwrap();
    let apart = tables.declare_keyexpr_where("k", true).unwrap();
    assert!(apart.new);
    assert_ne!(apart.id, shared.id);
    let mut minted = |usable: fn(ExprId) -> bool| tables.mint_expr("j", usable).map(|made| made.id);
    assert_eq!(minted(|id| id != 3), Some(4));
    assert_eq!(minted(|_| false), None, "every id is refused");
}

/// An entity's key form names the declaration its wire names while that declaration stands, and
/// none for a wire that names none or one that went.
#[test]
fn a_key_form_names_the_declaration_the_wire_names_while_it_stands() {
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/").unwrap();
    assert_eq!(
        tables.key_form(declared.id, Retraction::AsAnnounced),
        KeyForm {
            prefix: Some(declared.handle),
            own: None,
            retraction: Retraction::AsAnnounced
        }
    );
    assert_eq!(
        tables.key_form(0, Retraction::ById),
        KeyForm {
            prefix: None,
            own: None,
            retraction: Retraction::ById
        },
        "a wire that names no declaration"
    );
    assert_eq!(tables.undeclare_keyexpr(declared.handle), Some(declared.id));
    assert_eq!(
        tables.key_form(declared.id, Retraction::AsAnnounced),
        KeyForm {
            prefix: None,
            own: None,
            retraction: Retraction::AsAnnounced
        },
        "a declaration that went is not named"
    );
}

/// A retraction names what its declaration stated: the id alone, the key as it is announced (by
/// the declaration the row holds while that stands, whole once it went), or the declaration of
/// the entity's own key the ABI named, which need not be the one its announcement names.
///
/// # Control
///
/// Keeping the form's retraction out of the row (every key retracted by id) reds the first
/// assertion; reading a named retraction as the announcement reds the second.
#[test]
fn a_retraction_names_what_its_declaration_stated() {
    let mut tables = of_build::<Calls>();
    let announced = tables.declare_keyexpr("demo/").unwrap();
    let own = tables.declare_keyexpr("demo/x").unwrap();
    let key = "demo/x/**";
    let as_announced = KeyForm {
        prefix: Some(announced.handle),
        own: None,
        retraction: Retraction::AsAnnounced,
    };
    let token = tables.declare_token(key, as_announced).unwrap();
    let row = tables.tokens().get(token.handle).unwrap().key();
    assert_eq!(
        tables.retraction_of(row).map(|names| names.names(key)),
        Some((announced.id, "x/**"))
    );
    let named = KeyForm {
        prefix: Some(announced.handle),
        own: Some(OwnDeclaration::held(own.handle)),
        retraction: Retraction::Own,
    };
    let sub = tables
        .declare_subscriber(key, Locality::Any, named, 1)
        .unwrap();
    let row = tables.subscribers().get(sub.handle).unwrap().key();
    assert_eq!(
        tables.retraction_of(row).map(|names| names.names(key)),
        Some((own.id, "/**")),
        "the retraction names its own declaration, the announcement another"
    );
    assert_eq!(tables.wire_of(row).mapping, announced.id);
    let by_id = KeyForm {
        prefix: Some(announced.handle),
        own: None,
        retraction: Retraction::ById,
    };
    let quiet = tables
        .declare_subscriber(key, Locality::Any, by_id, 2)
        .unwrap();
    let row = tables.subscribers().get(quiet.handle).unwrap().key();
    assert_eq!(tables.retraction_of(row), None);
    // The announcement's declaration goes: the token is retracted naming its key whole.
    assert_eq!(tables.retract_keyexpr(announced.handle), Some(announced.id));
    let row = tables.tokens().get(token.handle).unwrap().key();
    assert_eq!(
        tables.retraction_of(row).map(|names| names.names(key)),
        Some((0, key))
    );
}

/// An entity whose retraction names a declaration holds it as it holds the one its key is named
/// by: the program's letting go of it leaves it declared, and the entity's going retracts it after
/// the entity, by the id the retraction named.
///
/// # Control
///
/// Holding no declaration for a named retraction (`admit_key` without the hold of `named`)
/// reds the first `undeclare_keyexpr` (the program's release retracts it); releasing none in
/// `end_entity` reds `named`.
#[test]
fn a_named_retraction_holds_its_declaration_until_the_entity_goes() {
    let mut tables = of_build::<Calls>();
    let own = tables.declare_keyexpr("demo/n").unwrap();
    let key = "demo/n/**";
    let form = KeyForm {
        prefix: None,
        own: Some(OwnDeclaration::held(own.handle)),
        retraction: Retraction::Own,
    };
    let sub = tables
        .declare_subscriber(key, Locality::Any, form, 1)
        .unwrap();
    assert_eq!(tables.keyexprs().declared(own.handle).unwrap().holds(), 2);
    assert_eq!(
        tables.undeclare_keyexpr(own.handle),
        None,
        "the subscriber still holds it"
    );
    let row = tables.subscribers().get(sub.handle).unwrap().key();
    assert_eq!(
        tables.retraction_of(row).map(|names| names.names(key)),
        Some((own.id, "/**"))
    );
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert_eq!(undeclared.key.map(|gone| gone.id), Some(own.id));
    assert_eq!(tables.keyexpr_by_id(own.id), None);
}

/// An entity's undeclaration hands back the one declaration it held last with the links it was
/// told to, and the entity's own links; the caller's declaration its key was announced on is not
/// the row's to hold, so the program's undeclaration of it retracts it at once. A row named as another kind than its table's name says is not
/// undeclared.
///
/// # Control
///
/// A declaration another row holds still stands after it. An `undeclare` that skips the
/// kind check reds the refusal.
#[test]
fn an_entitys_undeclaration_hands_back_the_declaration_it_held_last() {
    let mut tables = of_build::<Calls>();
    let other = tables.declare_keyexpr("other").unwrap();
    let prefix = tables.declare_keyexpr("demo").unwrap();
    let own = tables.declare_keyexpr("demo/x").unwrap();
    let form = KeyForm {
        prefix: Some(prefix.handle),
        own: Some(OwnDeclaration::held(own.handle)),
        retraction: Retraction::ById,
    };
    let sub = tables
        .declare_subscriber("demo/x", Locality::Any, form, 1)
        .unwrap();
    assert_eq!(
        tables.undeclare_keyexpr(prefix.handle),
        Some(prefix.id),
        "the row holds its own declaration alone"
    );
    assert_eq!(
        tables.undeclare_keyexpr(own.handle),
        None,
        "the row holds it"
    );

    let as_queryable = DeclaredRow {
        table: DeclaredTable::Queryables,
        row: DeclaredRow::of(sub.handle).row,
    };
    assert!(
        tables
            .undone(as_queryable, None, Going::Told, false)
            .is_none(),
        "a subscriber's row named as a queryable's"
    );
    assert!(tables.subscriber(sub.handle).is_some(), "it still stands");

    let Some(Undone::Gone(undeclared)) =
        tables.undone(DeclaredRow::of(sub.handle), None, Going::Told, false)
    else {
        panic!("the subscriber goes");
    };
    assert_eq!(undeclared.id, sub.id);
    assert_eq!(undeclared.links, RowLinks::ANY);
    let told = |gone: Option<KeyexprGone>| gone.map(|gone| (gone.id, gone.on.links()));
    assert_eq!(told(undeclared.key), Some((own.id, RowLinks::ANY)));
    assert!(tables.keyexpr_by_id(other.id).is_some());
}

/// A liveliness subscriber goes through the undeclaration every kind does: it lets go of the one
/// declaration it holds, its own, retracting it where it held it last, and hands its callback back.
///
/// # Control
///
/// Holding the declaration the key is named by besides (`EntityKey::holds` reading `prefix`)
/// reds the first `undeclare_keyexpr`; an `into_parts` of the liveliness subscriber's row that
/// kept its callback reds `taken`.
#[test]
fn a_liveliness_subscriber_lets_go_of_the_declaration_it_holds() {
    let mut tables = of_build::<Calls>();
    let prefix = tables.declare_keyexpr("demo").unwrap();
    let own = tables.declare_keyexpr("demo/l").unwrap();
    let form = KeyForm {
        prefix: Some(prefix.handle),
        own: Some(OwnDeclaration::held(own.handle)),
        retraction: Retraction::ById,
    };
    let live = tables
        .declare_liveliness_subscriber("demo/l", true, form, 3)
        .unwrap();
    assert_eq!(
        tables.undeclare_keyexpr(prefix.handle),
        Some(prefix.id),
        "the row holds its own declaration alone"
    );
    assert_eq!(
        tables.undeclare_keyexpr(own.handle),
        None,
        "the row holds it"
    );
    let undeclared = tables.undeclare_liveliness_subscriber(live.handle).unwrap();
    assert_eq!(undeclared.id, live.id);
    assert_eq!(undeclared.taken, Some(3));
    assert_eq!(undeclared.key.map(|gone| gone.id), Some(own.id));
    assert_eq!(tables.keyexpr_by_id(prefix.id), None);
    assert_eq!(tables.keyexpr_by_id(own.id), None);
    assert!(
        tables
            .undeclare_liveliness_subscriber(live.handle)
            .is_none(),
        "a stale handle is undeclared once"
    );
}

/// A subscriber's undeclaration names its retraction off the row it removes, against the row's own
/// key, which it hands over with it: the declaration the retraction names is named by its id,
/// though the row was its last holder and it went with the row. One retracted by its id alone
/// names nothing.
///
/// # Control
///
/// Reading the retraction after `end_entity` let the row's holds go names the key
/// whole; handing the retraction no key of the row that left names nothing.
#[test]
fn a_subscribers_undeclaration_names_its_retraction_off_the_row_it_removes() {
    let mut tables = of_build::<Calls>();
    let own = tables.declare_keyexpr("demo/r").unwrap();
    let key = "demo/r/**";
    let named = KeyForm {
        prefix: None,
        own: Some(OwnDeclaration::held(own.handle)),
        retraction: Retraction::Own,
    };
    let sub = tables
        .declare_subscriber(key, Locality::Any, named, 1)
        .unwrap();
    assert_eq!(
        tables.undeclare_keyexpr(own.handle),
        None,
        "the subscriber holds it"
    );
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert_eq!(
        undeclared.key.map(|gone| gone.id),
        Some(own.id),
        "it went with the row"
    );
    assert_eq!(tables.keyexpr_by_id(own.id), None);
    assert_eq!(
        undeclared.retraction.as_ref().and_then(Retracting::names),
        Some((own.id, "/**")),
        "the retraction names it as the row did"
    );
    assert_eq!(undeclared.taken, Some(1));
    let quiet = tables
        .declare_subscriber(key, Locality::Any, KeyForm::default(), 2)
        .unwrap();
    let undeclared = tables.undeclare_subscriber(quiet.handle).unwrap();
    let facts = undeclared
        .retraction
        .expect("its facts, retracted by its id alone");
    assert_eq!(facts.names(), None, "retracted by its id alone");
    assert_eq!(facts.key(), key, "its key all the same");
    assert_eq!(undeclared.taken, Some(2));
}

/// A subscriber undeclared while a call of its callback runs names its retraction as one whose row
/// its undeclaration takes out does: the row keeps its key in its slot until the call ends, and
/// the retraction holds the key once more, so the key reads after the row left every lookup and
/// after the call that ended last let the row go.
///
/// # Control
///
/// Taking no hold of the key of a row a call keeps (`kept` always `None` in
/// `undeclare_subscriber`) leaves the retraction nothing to name.
#[test]
fn a_subscriber_undeclared_while_its_callback_runs_names_its_retraction_past_the_row() {
    let mut tables = latched_tables();
    let own = tables.declare_keyexpr("demo/c").unwrap();
    let key = "demo/c/x";
    let named = KeyForm {
        prefix: None,
        own: Some(OwnDeclaration::held(own.handle)),
        retraction: Retraction::Own,
    };
    let sub = tables
        .declare_subscriber(key, Locality::Any, named, latched(7))
        .unwrap();
    let call = begun(&tables, sub.handle).unwrap();
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert!(undeclared.taken.is_none(), "a call of it runs");
    assert!(ended(call), "the last call lets it go");
    assert!(released(&mut tables, sub.handle));
    assert!(!tables.subscribers().holds_slot(sub.handle));
    assert_eq!(
        undeclared.retraction.as_ref().and_then(Retracting::names),
        Some((own.id, "/x")),
        "the retraction's own hold reads the key past the row"
    );
}

/// A queryable's undeclaration names its retraction off the row it removes, as a subscriber's
/// does: against the row's own key, which it hands over with it, the declaration the retraction
/// names named by its id though the row was its last holder and it went with the row. One
/// retracted by its id alone names nothing.
///
/// # Control
///
/// Reading the retraction after `end_entity` let the row's holds go names the key
/// whole; handing the retraction no key of the row that left (`end_entity`) names
/// nothing.
#[test]
fn a_queryables_undeclaration_names_its_retraction_off_the_row_it_removes() {
    let mut tables = of_build::<Calls>();
    let own = tables.declare_keyexpr("demo/qr").unwrap();
    let key = "demo/qr/**";
    let named = KeyForm {
        prefix: None,
        own: Some(OwnDeclaration::held(own.handle)),
        retraction: Retraction::Own,
    };
    let qbl = tables
        .declare_queryable(key, Locality::Any, false, named, 1)
        .unwrap();
    assert_eq!(
        tables.undeclare_keyexpr(own.handle),
        None,
        "the queryable holds it"
    );
    let undeclared = tables.undeclare_queryable(qbl.handle).unwrap();
    assert_eq!(
        undeclared.key.map(|gone| gone.id),
        Some(own.id),
        "it went with the row"
    );
    assert_eq!(tables.keyexpr_by_id(own.id), None);
    assert_eq!(
        undeclared.retraction.as_ref().and_then(Retracting::names),
        Some((own.id, "/**")),
        "the retraction names it as the row did"
    );
    assert_eq!(undeclared.taken, Some(1));
    let quiet = tables
        .declare_queryable(key, Locality::Any, false, KeyForm::default(), 2)
        .unwrap();
    let undeclared = tables.undeclare_queryable(quiet.handle).unwrap();
    let facts = undeclared
        .retraction
        .expect("its facts, retracted by its id alone");
    assert_eq!(facts.names(), None, "retracted by its id alone");
    assert_eq!(facts.key(), key, "its key all the same");
    assert_eq!(undeclared.taken, Some(2));
}

/// A queryable undeclared while a call of its callback runs names its retraction as one whose row
/// its undeclaration takes out does: the row keeps its key in its slot until the call ends, and
/// the retraction holds the key once more, so the key reads after the row left every lookup and
/// after the call that ended last let the row go.
///
/// # Control
///
/// Taking no hold of the key of a row a call keeps (`kept` always `None` in
/// `end_entity`) leaves the retraction nothing to name.
#[test]
fn a_queryable_undeclared_while_its_callback_runs_names_its_retraction_past_the_row() {
    let mut tables = latched_tables();
    let own = tables.declare_keyexpr("demo/qc").unwrap();
    let key = "demo/qc/x";
    let named = KeyForm {
        prefix: None,
        own: Some(OwnDeclaration::held(own.handle)),
        retraction: Retraction::Own,
    };
    let qbl = tables
        .declare_queryable(key, Locality::Any, false, named, latched(7))
        .unwrap();
    let call = begun(&tables, qbl.handle).unwrap();
    let undeclared = tables.undeclare_queryable(qbl.handle).unwrap();
    assert!(undeclared.taken.is_none(), "a call of it runs");
    assert!(ended(call), "the last call lets it go");
    assert!(released(&mut tables, qbl.handle));
    assert!(!tables.queryables().holds_slot(qbl.handle));
    assert_eq!(
        undeclared.retraction.as_ref().and_then(Retracting::names),
        Some((own.id, "/x")),
        "the retraction's own hold reads the key past the row"
    );
}

/// A token's undeclaration names its retraction off the row it removes, as a subscriber's does: a
/// token retracted as it is announced names the declaration its key is named by and the rest of
/// the key, though the row was the declaration's last holder and it went with the row. One
/// retracted by its id alone names nothing.
///
/// # Control
///
/// Reading the retraction after `end_entity` let the row's holds go names the key
/// whole, the declaration gone; handing the retraction no key of the row that left
/// (`end_entity`) names nothing.
#[test]
fn a_tokens_undeclaration_names_its_retraction_off_the_row_it_removes() {
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/tk").unwrap();
    let announced = KeyForm {
        prefix: Some(declared.handle),
        own: None,
        retraction: Retraction::AsAnnounced,
    };
    let token = tables.declare_token("demo/tk/a", announced).unwrap();
    assert_eq!(
        tables.undeclare_keyexpr(declared.handle),
        None,
        "the token holds it"
    );
    let undeclared = tables.undeclare_token(token.handle).unwrap();
    assert_eq!(
        undeclared.key.map(|gone| gone.id),
        Some(declared.id),
        "it went with the row"
    );
    assert_eq!(tables.keyexpr_by_id(declared.id), None);
    assert_eq!(
        undeclared.retraction.as_ref().and_then(Retracting::names),
        Some((declared.id, "/a")),
        "the retraction names it as the row's announcement did"
    );
    assert_eq!(undeclared.taken, Some(()), "a token's row always leaves");
    let quiet = tables
        .declare_token("demo/tk/a", KeyForm::default())
        .unwrap();
    let undeclared = tables.undeclare_token(quiet.handle).unwrap();
    let facts = undeclared
        .retraction
        .expect("its facts, retracted by its id alone");
    assert_eq!(facts.names(), None, "retracted by its id alone");
    assert_eq!(facts.key(), "demo/tk/a");
}

/// The facts of an entity retracted by its id alone are handed by value past its row: the origin
/// it was declared with, its key whole, and the declaration its key was named by while
/// the row stood, though that declaration went with the row. Turned red by `end_entity` reading
/// the alias after the row's holds were let go (`0`), by `end_entity` keeping the declaration
/// without the length of the rest past it, by a retraction handed only where it names
/// a key, or by `Retracting` reading the origin of another row.
#[test]
fn an_entity_retracted_by_its_id_hands_its_facts_past_its_row() {
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/f").unwrap();
    let form = KeyForm {
        prefix: Some(declared.handle),
        own: None,
        retraction: Retraction::ById,
    };
    let sub = tables
        .declare_subscriber("demo/f/x", Locality::Remote, form, 1)
        .unwrap();
    assert_eq!(
        tables.undeclare_keyexpr(declared.handle),
        None,
        "the subscriber holds it"
    );
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert_eq!(
        undeclared.key.map(|gone| gone.id),
        Some(declared.id),
        "it went with the row"
    );
    let facts = undeclared.retraction.expect("its facts");
    assert_eq!(facts.origin(), Locality::Remote);
    assert_eq!(facts.key(), "demo/f/x");
    assert_eq!(
        facts.alias(),
        declared.id,
        "the declaration it was named by"
    );
    assert_eq!(
        facts.wire_form(),
        WireForm {
            mapping: declared.id,
            suffix: "/x"
        },
        "the rest of the key past that declaration"
    );
    assert!(
        facts.retraction_key().is_none(),
        "retracted by its id alone"
    );
    assert_eq!(facts.names(), None);
    let whole = tables
        .declare_subscriber("demo/w", Locality::SessionLocal, KeyForm::default(), 2)
        .unwrap();
    let facts = tables
        .undeclare_subscriber(whole.handle)
        .unwrap()
        .retraction
        .expect("its facts");
    assert_eq!(facts.alias(), 0, "a key sent whole is named by none");
    assert_eq!(
        facts.wire_form(),
        WireForm {
            mapping: 0,
            suffix: "demo/w"
        }
    );
    assert_eq!(facts.origin(), Locality::SessionLocal);
}

/// A queryable retracted by its id alone, undeclared while a call of its callback runs, hands its
/// facts with its key held once more: the row stays in its slot until the call ends, and the key
/// reads after the row went. Turned red by `end_entity` keeping the key of a row a call keeps only
/// where its retraction names it.
#[test]
fn a_queryable_retracted_by_its_id_while_its_callback_runs_hands_its_key_past_the_row() {
    let mut tables = latched_tables();
    let qbl = tables
        .declare_queryable(
            "demo/qi",
            Locality::Any,
            false,
            KeyForm::default(),
            latched(3),
        )
        .unwrap();
    let call = begun(&tables, qbl.handle).unwrap();
    let undeclared = tables.undeclare_queryable(qbl.handle).unwrap();
    assert!(undeclared.taken.is_none(), "a call of it runs");
    assert!(ended(call), "the last call lets it go");
    assert!(released(&mut tables, qbl.handle));
    let facts = undeclared.retraction.expect("its facts");
    assert_eq!(facts.key(), "demo/qi", "the key read past the row");
    assert_eq!(facts.names(), None);
}

/// A declaration an entity's key is named by and its retraction names alike is held once, and
/// retracted once with it.
///
/// # Control
///
/// Holding the named declaration even when it is the key's (`EntityKey::holds` without its
/// filter) reds the count, and the entity's going then leaves it declared.
#[test]
fn one_declaration_named_twice_by_an_entity_is_held_once() {
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/t").unwrap();
    let form = KeyForm {
        prefix: Some(declared.handle),
        own: Some(OwnDeclaration::held(declared.handle)),
        retraction: Retraction::Own,
    };
    let token = tables.declare_token("demo/t", form).unwrap();
    assert_eq!(
        tables.keyexprs().declared(declared.handle).unwrap().holds(),
        2
    );
    assert_eq!(tables.undeclare_keyexpr(declared.handle), None);
    let undeclared = tables.undeclare_token(token.handle).unwrap();
    assert_eq!(undeclared.key.map(|gone| gone.id), Some(declared.id));
    assert_eq!(tables.keyexpr_by_id(declared.id), None);
}

/// A named retraction whose declaration no longer stands holds nothing and retracts the key
/// whole; one whose declaration is retracted whatever held it does too.
///
/// # Control
///
/// Holding a declaration that went (`admit_key`) reds `holds`; naming the key by the row's
/// declaration though it was retracted (`retraction_names`) reds the second literal.
#[test]
fn a_named_retraction_without_its_declaration_names_the_key_whole() {
    let mut tables = of_build::<Calls>();
    let key = "demo/w/x";
    let went = tables.declare_keyexpr("demo/w").unwrap();
    assert_eq!(tables.retract_keyexpr(went.handle), Some(went.id));
    let gone = KeyForm {
        prefix: None,
        own: Some(OwnDeclaration::held(went.handle)),
        retraction: Retraction::Own,
    };
    let token = tables.declare_token(key, gone).unwrap();
    let row = tables.tokens().get(token.handle).unwrap().key();
    assert_eq!(row.holds(), None);
    assert_eq!(
        tables.retraction_of(row).map(|names| names.names(key)),
        Some((0, key))
    );
    let own = tables.declare_keyexpr("demo/w").unwrap();
    let named = KeyForm {
        prefix: None,
        own: Some(OwnDeclaration::held(own.handle)),
        retraction: Retraction::Own,
    };
    let held = tables.declare_token(key, named).unwrap();
    assert_eq!(tables.retract_keyexpr(own.handle), Some(own.id));
    let row = tables.tokens().get(held.handle).unwrap().key();
    assert_eq!(
        tables.retraction_of(row).map(|names| names.names(key)),
        Some((0, key))
    );
    assert_eq!(tables.undeclare_token(held.handle).unwrap().key, None);
}

/// The declaration of an entity's own key the form states is held by its row whatever its
/// retraction names, and goes with the entity after the program let it go: a subscriber announced
/// on another key keeps its own declared key as zenoh-pico's subscription does.
///
/// # Control
///
/// Ignoring `KeyForm::own` in `admit_key` reds the first `undeclare_keyexpr`.
#[test]
fn an_entity_holds_the_declaration_of_its_own_key_its_form_states() {
    let mut tables = of_build::<Calls>();
    let own = tables.declare_keyexpr("demo/o").unwrap();
    let form = KeyForm {
        prefix: None,
        own: Some(OwnDeclaration::held(own.handle)),
        retraction: Retraction::ById,
    };
    let sub = tables
        .declare_subscriber("demo/o/x", Locality::Any, form, 1)
        .unwrap();
    assert_eq!(
        tables.undeclare_keyexpr(own.handle),
        None,
        "the subscriber holds it"
    );
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert_eq!(undeclared.key.map(|gone| gone.id), Some(own.id));
    assert_eq!(tables.keyexpr_by_id(own.id), None);
    assert_eq!(
        KeyForm::default()
            .owning(Some(OwnDeclaration::held(own.handle)))
            .own,
        Some(OwnDeclaration::held(own.handle))
    );
}

/// A row takes over the hold its declaring caller hands it of the declaration of its own key: it
/// takes none of its own, so the declaration goes with the row once the caller let go of it no
/// other way; a full count does not refuse the hold it already counts, nor does the full count of
/// the caller's declaration its key is announced on, which the row does not hold. The same holds
/// where the handed declaration is also the one the key is named by, as a queryable's and a
/// token's are.
///
/// # Control
///
/// `admit_key` holding the handed declaration once more reds the first and the third
/// retractions (the declaration outlives the row); `admit_key` refusing a handed full
/// count reds the full declaration's token; holding the caller's declaration besides
/// (`EntityKey::holds` reading `prefix`) reds the last subscriber's declaration.
#[test]
fn a_row_takes_over_the_hold_its_caller_hands_of_its_own_declaration() {
    let mut tables = of_build::<Calls>();
    // The caller's hold is the declaration's one count; it hands it to the subscriber's row.
    let own = tables.declare_keyexpr("demo/h").unwrap();
    let form = KeyForm::default().owning(Some(OwnDeclaration::handed(own)));
    let sub = tables
        .declare_subscriber("demo/h/**", Locality::Any, form, 1)
        .unwrap();
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert_eq!(
        undeclared.key.map(|gone| gone.id),
        Some(own.id),
        "the row's hold was the last"
    );
    assert_eq!(tables.keyexpr_by_id(own.id), None);

    // A declaration whose count is full with the caller's hold among its holders is not refused.
    let full = tables.declare_keyexpr("demo/f").unwrap();
    while tables.retain_keyexpr(full.handle) {}
    let handed_full = KeyForm {
        prefix: Some(full.handle),
        own: Some(OwnDeclaration::handed(full)),
        retraction: Retraction::ById,
    };
    let token = tables
        .declare_token("demo/f/x", handed_full)
        .expect("the handed hold is counted already");
    assert_eq!(
        tables.keyexprs().declared(full.handle).unwrap().holds(),
        KeyexprHolds::MAX,
        "no hold was taken"
    );
    assert_eq!(tables.undeclare_token(token.handle).unwrap().key, None);

    // Named by the declaration it hands too: held once, and let go of with the row.
    let both = tables.declare_keyexpr("demo/q").unwrap();
    let form = KeyForm {
        prefix: Some(both.handle),
        own: Some(OwnDeclaration::handed(both)),
        retraction: Retraction::ById,
    };
    let token = tables.declare_token("demo/q/x", form).unwrap();
    let row = tables.tokens().get(token.handle).unwrap().key();
    assert_eq!(row.holds(), Some(both.handle));
    let undeclared = tables.undeclare_token(token.handle).unwrap();
    assert_eq!(
        undeclared.key.map(|gone| gone.id),
        Some(both.id),
        "the row's hold was the last"
    );

    // Announced on a full declaration besides the one it owns: that one is not the row's to
    // hold, so its full count refuses nothing and takes no hold.
    while tables.retain_keyexpr(full.handle) {}
    let kept = tables.declare_keyexpr("demo/k").unwrap();
    let besides = KeyForm {
        prefix: Some(full.handle),
        own: Some(OwnDeclaration::handed(kept)),
        retraction: Retraction::ById,
    };
    let sub = tables
        .declare_subscriber("demo/f/k", Locality::Any, besides, 2)
        .expect("its own declaration alone is held");
    assert_eq!(
        tables.keyexprs().declared(full.handle).unwrap().holds(),
        KeyexprHolds::MAX,
        "no hold was taken of the caller's"
    );
    assert_eq!(
        tables
            .undeclare_subscriber(sub.handle)
            .unwrap()
            .key
            .map(|gone| gone.id),
        Some(kept.id),
        "the handed hold was the last"
    );
}

/// An entity whose row would hold a declaration whose count of holders is full is refused, and
/// takes nothing: no row, no entity id, no hold. Whether the declaration is the one its key is
/// named by, the one of its own key its form states, or the one its named retraction names. A
/// declaration that went is held by nothing and refuses nothing.
///
/// # Control
///
/// `admit_key` answering `Ok` for a full count reds the three refusals (a row that names
/// the declaration and holds nothing); the declaration once one holder let it go is declared.
#[test]
fn an_entity_whose_declaration_has_no_room_for_a_holder_is_refused() {
    let mut tables = of_build::<Calls>();
    let full = tables.declare_keyexpr("demo/f").unwrap();
    while tables.retain_keyexpr(full.handle) {}
    assert_eq!(
        tables.keyexprs().declared(full.handle).unwrap().holds(),
        KeyexprHolds::MAX
    );
    let next = tables.next_entity_id();
    let by_prefix = KeyForm {
        prefix: Some(full.handle),
        own: None,
        retraction: Retraction::ById,
    };
    assert_eq!(
        tables
            .declare_token("demo/f/x", by_prefix)
            .map(|_| ())
            .map_err(|refused| refused.why),
        Err(RegisterError::KeyexprHoldsFull)
    );
    let by_own = KeyForm::default().owning(Some(OwnDeclaration::held(full.handle)));
    let Err(refused) = tables.declare_subscriber("demo/f/x", Locality::Any, by_own, 7) else {
        panic!("a subscriber holding the full declaration was declared");
    };
    assert_eq!(refused.why, RegisterError::KeyexprHoldsFull);
    assert_eq!(handed(refused.callback), 7, "the callback is handed back");
    let by_retraction = KeyForm {
        prefix: None,
        own: Some(OwnDeclaration::held(full.handle)),
        retraction: Retraction::Own,
    };
    assert_eq!(
        tables
            .declare_token("demo/f/x", by_retraction)
            .map(|_| ())
            .map_err(|refused| refused.why),
        Err(RegisterError::KeyexprHoldsFull)
    );
    assert_eq!(tables.next_entity_id(), next, "no entity id was taken");
    assert_eq!(
        tables.keyexprs().declared(full.handle).unwrap().holds(),
        KeyexprHolds::MAX,
        "no hold was taken"
    );
    assert_eq!(tables.subscribers().iter().count(), 0);
    // CONTROL: a holder lets go, and the entity takes the room it left.
    assert_eq!(tables.undeclare_keyexpr(full.handle), None);
    let token = tables.declare_token("demo/f/x", by_prefix).unwrap();
    assert_eq!(
        tables.keyexprs().declared(full.handle).unwrap().holds(),
        KeyexprHolds::MAX
    );
    let row = tables.tokens().get(token.handle).unwrap().key();
    assert_eq!(tables.wire_of(row).mapping, full.id);
    // A declaration that went is held by nothing, and the key goes whole.
    let gone = tables.declare_keyexpr("demo/g").unwrap();
    assert_eq!(tables.retract_keyexpr(gone.handle), Some(gone.id));
    let whole = KeyForm {
        prefix: Some(gone.handle),
        own: Some(OwnDeclaration::held(gone.handle)),
        retraction: Retraction::ById,
    };
    let token = tables.declare_token("demo/g/x", whole).unwrap();
    let row = tables.tokens().get(token.handle).unwrap().key();
    assert_eq!(row.holds(), None);
    assert_eq!(tables.wire_of(row).mapping, 0);
}

#[test]
fn a_retracted_declaration_goes_whatever_holds_it() {
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/").unwrap();
    tables.declare_keyexpr("demo/").unwrap();
    let form = KeyForm {
        prefix: Some(declared.handle),
        own: None,
        retraction: Retraction::ById,
    };
    let token = tables.declare_token("demo/x", form).unwrap();
    assert_eq!(tables.retract_keyexpr(declared.handle), Some(declared.id));
    assert_eq!(tables.keyexpr_by_id(declared.id), None);
    let key = tables.tokens().get(token.handle).unwrap().key();
    assert_eq!(tables.wire_of(key).mapping, 0);
    assert_eq!(tables.retract_keyexpr(declared.handle), None);
    // The token's retraction finds no declaration left to let go of.
    assert_eq!(tables.undeclare_token(token.handle).unwrap().key, None);
    assert_eq!(
        tables.keyexprs().len(),
        1,
        "two holds keep the retracted row"
    );
    assert_eq!(tables.undeclare_keyexpr(declared.handle), None);
    assert_eq!(tables.undeclare_keyexpr(declared.handle), None);
    assert!(
        tables.keyexprs().is_empty(),
        "the token's hold went back with it, so the last of the two freed the slot"
    );
}

#[test]
fn a_key_is_named_as_the_session_sends_it_by_the_declaration_that_stands() {
    use crate::named_key::NamedKey;
    use crate::wire_key::{KeyText, MappedId, WireKey};
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/").unwrap();
    let id = MappedId::new(declared.id).unwrap();
    let form = KeyForm {
        prefix: Some(declared.handle),
        own: None,
        retraction: Retraction::ById,
    };
    let token = tables.declare_token("demo/x", form).unwrap();
    let key = tables.tokens().get(token.handle).unwrap().key();
    let named = tables.named(key, Telling::AsMade).unwrap();
    assert_eq!(named.text(), "demo/x");
    assert_eq!(named.wire(), WireKey::mapped(id, KeyText::new("x")));
    // A key the program names by a declaration's id is named by it while the key starts with
    // the declared literal, and whole otherwise.
    assert_eq!(
        tables.named_by("demo/y", declared.id).unwrap().wire(),
        WireKey::mapped(id, KeyText::new("y"))
    );
    assert_eq!(
        tables.named_by("away/y", declared.id),
        NamedKey::literal("away/y")
    );
    assert_eq!(tables.named_by("demo/y", 0), NamedKey::literal("demo/y"));
    assert_eq!(tables.named_by("demo/y", 99), NamedKey::literal("demo/y"));
    assert_eq!(tables.named_by("", declared.id), None);
    // A retracted declaration names no key any more, the token's included.
    assert_eq!(tables.retract_keyexpr(declared.handle), Some(declared.id));
    let key = tables.tokens().get(token.handle).unwrap().key();
    assert_eq!(
        tables.named(key, Telling::AsMade),
        NamedKey::literal("demo/x")
    );
    assert_eq!(
        tables.named_by("demo/y", declared.id),
        NamedKey::literal("demo/y")
    );
}

/// An entity announced on one declaration and owning another is named by the one it is announced
/// on as it is made, and by its own when told again, as zenoh-pico's push to a new peer names a
/// subscription by its own key; one that owns none is told again as it was made. The CONTROL is
/// the key as made. Turned red by `EntityKey::told_by` reading the announced declaration when told
/// again, or the own one as made.
#[test]
fn an_entity_told_again_is_named_by_its_own_declaration() {
    use crate::wire_key::{KeyText, MappedId, WireKey};
    let mut tables = of_build::<Calls>();
    let callers = tables.declare_keyexpr("demo/").unwrap();
    let own = tables.declare_keyexpr("demo/x").unwrap();
    let form = |own: Option<OwnDeclaration>| KeyForm {
        prefix: Some(callers.handle),
        own,
        retraction: Retraction::ById,
    };
    let owning = tables
        .declare_token("demo/x/y", form(Some(OwnDeclaration::held(own.handle))))
        .unwrap();
    let plain = tables.declare_token("demo/z", form(None)).unwrap();
    let wire = |handle, telling| {
        let key = tables.tokens().get(handle).unwrap().key();
        tables.named(key, telling).map(|named| named.wire())
    };
    let by = |declared: ExprId, rest| {
        WireKey::mapped(MappedId::new(declared).unwrap(), KeyText::new(rest))
    };
    assert_eq!(
        wire(owning.handle, Telling::AsMade),
        Some(by(callers.id, "x/y")),
        "CONTROL: as made, on the declaration it is announced on"
    );
    assert_eq!(
        wire(owning.handle, Telling::Again),
        Some(by(own.id, "/y")),
        "told again, by its own declaration"
    );
    assert_eq!(
        wire(plain.handle, Telling::Again),
        wire(plain.handle, Telling::AsMade),
        "an entity that owns no declaration is told again as it was made"
    );
}

/// An entity whose caller's declaration went before it is named by what still stands, as
/// zenoh-pico's subscription, which holds its own declared key alone: told again by its own
/// declaration, as made and in its retraction by its whole key, never by the id of the
/// declaration that went nor by one a later declaration took its place with; its undeclaration
/// retracts its own declaration, the one it held. The CONTROL is the caller's declaration naming
/// the key while it stands.
///
/// # Control
///
/// The row holding the caller's declaration besides (`EntityKey::holds` reading `prefix`) reds
/// `retracted at once`; naming the key by the gone declaration's handle unchecked
/// (`SessionTables::named` without its row lookup) reds `whole once it went`; told again by the
/// announced declaration (`EntityKey::told_by`) reds `by its own declaration`; letting go of
/// the caller's declaration at the entity's going reds `not the entity's`.
#[test]
fn an_entity_outlives_the_callers_declaration_its_key_was_announced_on() {
    use crate::named_key::NamedKey;
    use crate::wire_key::{KeyText, MappedId, WireKey};
    let mut tables = of_build::<Calls>();
    let callers = tables.declare_keyexpr("demo/").unwrap();
    let own = tables.declare_keyexpr("demo/x").unwrap();
    let key = "demo/x/y";
    let form = KeyForm {
        prefix: Some(callers.handle),
        own: Some(OwnDeclaration::held(own.handle)),
        retraction: Retraction::AsAnnounced,
    };
    let sub = tables
        .declare_subscriber(key, Locality::Any, form, 1)
        .unwrap();
    let by = |declared: ExprId, rest| {
        WireKey::mapped(MappedId::new(declared).unwrap(), KeyText::new(rest))
    };
    fn wire(tables: &Tables, handle: SubscriberHandle, telling: Telling) -> Option<WireKey<'_>> {
        let row = tables.subscribers().get(handle).unwrap().key();
        tables.named(row, telling).map(|named| named.wire())
    }
    assert_eq!(
        wire(&tables, sub.handle, Telling::AsMade),
        Some(by(callers.id, "x/y")),
        "CONTROL: announced on the caller's declaration while it stands"
    );
    assert_eq!(
        tables.undeclare_keyexpr(callers.handle),
        Some(callers.id),
        "retracted at once"
    );
    // A declaration of the same key made after may take the slot the caller's left.
    let later = tables.declare_keyexpr("demo/").unwrap();
    let row = tables.subscribers().get(sub.handle).unwrap().key();
    assert_eq!(
        tables.named(row, Telling::AsMade),
        NamedKey::literal(key),
        "whole once it went"
    );
    assert_eq!(
        tables.retraction_of(row).map(|names| names.names(key)),
        Some((0, key)),
        "whole once it went"
    );
    assert_eq!(
        wire(&tables, sub.handle, Telling::Again),
        Some(by(own.id, "/y")),
        "by its own declaration"
    );
    assert_eq!(
        tables.undeclare_keyexpr(own.handle),
        None,
        "the row holds it"
    );
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert_eq!(undeclared.key.map(|gone| gone.id), Some(own.id));
    assert_eq!(tables.keyexpr_by_id(own.id), None);
    assert!(tables.keyexpr(later.handle).is_some(), "not the entity's");
}

/// The session mints no id the build's table lists, whose ids name the table's keys on every node
/// already: from just below the fixture's ids, the first ids free of it are taken, in order. Turned
/// red by a mint that takes an id of the table.
#[cfg(feature = "static-key-ids")]
#[test]
fn a_minted_id_passes_over_every_id_of_the_builds_table() {
    let mut tables = of_build::<Calls>();
    tables.expr_ids_from(60_994);
    let ids: [ExprId; 3] = ["demo/a", "demo/b", "demo/c"]
        .map(|key| tables.declare_keyexpr(key).expect("room for three").id);
    // 60995 to 61000 and 61003 are the fixture's (`static_key_ids/fixture.json`).
    assert_eq!(ids, [60_994, 61_001, 61_002]);
    assert_eq!(
        tables.declare_keyexpr("demo/d").map(|declared| declared.id),
        Ok(61_004)
    );
}

#[test]
fn ids_handed_out_apart_from_any_row_come_from_the_same_space() {
    let mut tables = of_build::<Calls>();
    assert_eq!(tables.take_entity_id(), Some(1));
    assert_eq!(tables.declare_token("t", KeyForm::default()).unwrap().id, 2);
    assert_eq!(tables.next_entity_id(), Some(3));
    tables.entity_ids_from(Some(u32::MAX));
    assert_eq!(tables.take_entity_id(), Some(u32::MAX));
    assert_eq!(tables.take_entity_id(), None);
    assert_eq!(tables.next_entity_id(), None);
}

/// A sink that counts what it is handed, and whose calls may also run after the tables are let go.
#[derive(Default)]
struct Counted(Cell<usize>);

impl Counted {
    /// Count one more delivery, through the shared row a delivery reads in place.
    fn hear(&self) {
        self.0.set(self.0.get() + 1);
    }
}

impl RowCallback for Counted {
    const CALLED: bool = true;
}

impl crate::sink::SampleSink for Counted {
    fn deliver(&mut self, _sample: &crate::sink::SampleRef<'_>) {
        self.hear();
    }
}

/// Callbacks a delivery can be handed: a counting sink for the subscribers.
enum Sinks {}

impl RowCallbacks for Sinks {
    type Subscriber = Counted;
    type Queryable = u32;
    type LivelinessSubscriber = u32;
    type Matching = u32;
    type Reply = u32;
    type Latch = crate::row_callback::CallLatch;
    type QueryablePresence = Present;
    type LivelinessPresence = Present;
    type FilterPresence = Present;
    type GetPresence = Present;
    type Told = crate::session_tables::told::Untold;
    type GetLegs = crate::get_legs::OwedLegs<1, 2>;
    type Published<Row> = Unpublished;
}

#[test]
fn the_tables_read_as_the_sessions_local_subscribers() {
    use crate::pubsub::LocalSubscribers;
    let mut tables = of_build::<Sinks>();
    assert_eq!(tables.epoch(), 0);
    assert_eq!(tables.next_subscription_id(), 1);
    let any = tables
        .declare_subscriber("a/b", Locality::Any, KeyForm::default(), Counted::default())
        .unwrap();
    let remote = tables
        .declare_subscriber(
            "a/b",
            Locality::Remote,
            KeyForm::default(),
            Counted::default(),
        )
        .unwrap();
    assert_eq!(tables.epoch(), 2);
    assert_eq!(tables.next_subscription_id(), 3);
    assert_eq!(tables.pattern_of(u64::from(remote.id)), Some("a/b"));
    assert_eq!(tables.pattern_of(99), None);
    let mut seen = std::vec::Vec::new();
    tables.for_each_subscription(
        crate::link_restriction::FaceLink::UNNAMED,
        &mut |id, pattern, origin| seen.push((id, std::string::String::from(pattern), origin)),
    );
    assert_eq!(
        seen,
        std::vec![
            (u64::from(any.id), "a/b".into(), Locality::Any),
            (u64::from(remote.id), "a/b".into(), Locality::Remote),
        ]
    );
    assert!(tables.has_local_matching("a/b"));
    assert!(!tables.has_local_matching("b"));
    let count = |_, row: RowAccess<'_, Counted>| row.row().hear();
    assert_eq!(tables.fire_matching("a/b", false, false, count), 2);
    assert_eq!(heard(&tables, any.handle), 1);
    assert_eq!(heard(&tables, remote.handle), 1);
    assert_eq!(tables.fire_matching("a/b", true, false, count), 1);
    assert_eq!(heard(&tables, any.handle), 2);
    assert_eq!(
        heard(&tables, remote.handle),
        1,
        "a subscriber of peers only does not hear the session"
    );
    let _ = tables.undeclare_subscriber(any.handle);
    assert_eq!(tables.epoch(), 3);
    assert!(
        !tables.has_local_matching("a/b"),
        "the subscriber of peers only is no local match"
    );
}

/// The table set is the session's own id space: a peer's `M=0` key that names a key expression
/// the session declared is read from the set's own table and reaches the subscriber on that key,
/// with no space installed on the peer's side, and one that names an id the session never declared
/// reaches nothing; a space a host installs there is read before the tables. The CONTROL is the
/// peer's side alone, which holds no own space.
#[cfg(all(
    feature = "alloc",
    feature = "storage-profile",
    feature = "codec-push",
    target_has_atomic = "ptr",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
#[test]
fn the_tables_are_the_own_space_a_peers_alias_is_read_from() {
    let keys = crate::bounded::InlineKeys;
    use crate::network_message::NetworkMessage;
    use crate::pubsub::SubscriberPeer;
    use crate::reliability::Reliability;
    use wz_codecs::lent::{Push, Wireexpr, WireexprNonlocal, WireexprVariant};

    // The Push carries a body this build delivers: `Push::default()` is a Put, and a build with
    // `pubsub-delete` alone drops a Put before its key is read, so there it is a Del.
    let push_naming_ours = |id: ExprId| {
        let push = Push {
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                    id,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        #[cfg(not(feature = "pubsub-put"))]
        let push = {
            let mut push = push;
            push.body = crate::wire::PushOwnedVariant::CodecZenohMsgDel(
                wz_codecs::lent::MsgDel::default()
                    .try_into_owned_in::<crate::wire::WireStorage>()
                    .unwrap(),
            );
            push
        };
        push
    };
    let mut tables = of_build::<Sinks>();
    let declared = tables.declare_keyexpr("ours/temp").unwrap();
    let subscriber = tables
        .declare_subscriber(
            "ours/temp",
            Locality::Any,
            KeyForm::default(),
            Counted::default(),
        )
        .unwrap();
    let mut peer = SubscriberPeer::<crate::bounded::Heap>::default();
    assert!(
        !peer.mapping_spaces(&keys,).has_own(),
        "CONTROL: the peer's side holds no own space"
    );
    peer.dispatch(
        &keys,
        &mut *tables,
        &mut Handed::default(),
        &NetworkMessage::Push(alloc::boxed::Box::new(push_naming_ours(declared.id))),
        Reliability::Reliable,
        &crate::declare_reply_sink::Unanswered,
        (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
    );
    assert_eq!(
        heard(&tables, subscriber.handle),
        1,
        "read from the set's own table"
    );
    peer.dispatch(
        &keys,
        &mut *tables,
        &mut Handed::default(),
        &NetworkMessage::Push(alloc::boxed::Box::new(push_naming_ours(declared.id + 1))),
        Reliability::Reliable,
        &crate::declare_reply_sink::Unanswered,
        (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
    );
    assert_eq!(
        heard(&tables, subscriber.handle),
        1,
        "an id never declared reaches nothing"
    );
    // A space a host installs on the peer's side is read before the tables: the same id names
    // the key the host holds for it.
    let elsewhere = tables
        .declare_subscriber(
            "installed/key",
            Locality::Any,
            KeyForm::default(),
            Counted::default(),
        )
        .unwrap();
    let mut installed = hashbrown::HashMap::new();
    installed.insert(declared.id, std::string::String::from("installed/key"));
    let installed: crate::wireexpr_resolve::SharedOwnMappingSpace =
        alloc::sync::Arc::new(installed);
    peer.set_own_mapping_space(installed);
    peer.dispatch(
        &keys,
        &mut *tables,
        &mut Handed::default(),
        &NetworkMessage::Push(alloc::boxed::Box::new(push_naming_ours(declared.id))),
        Reliability::Reliable,
        &crate::declare_reply_sink::Unanswered,
        (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
    );
    assert_eq!(
        (
            heard(&tables, elsewhere.handle),
            heard(&tables, subscriber.handle)
        ),
        (1, 1),
        "the installed space is read first"
    );
}

/// An id neither the peer nor the session declared is read in the dictionary the session's tables
/// hold, whichever space its `M` bit names, with the tables' space in the pair as with it given
/// apart from it, the key's end after it or none; and one the dictionary does not name reads as
/// nothing. A side whose link says that its peer numbers its own keys reads an id of our space alone,
/// and one whose link says nothing reads none, however the space is lent. The CONTROL is the pair of the peer's side alone, which holds no
/// dictionary. Turned red by a space lent without the dictionary (`SessionTables::own_space`), by
/// one read of the pair alone (`resolve_rows`), or by one read past what the link says
/// (`PeerHalf::reads_dictionary`).
#[cfg(all(
    feature = "alloc",
    feature = "storage-profile",
    feature = "shared-key-ids"
))]
#[test]
fn an_id_of_the_dictionary_the_tables_hold_is_read_whichever_space_it_is_of() {
    use crate::driver_loop::DictionaryRead;
    use crate::wireexpr_resolve::{resolve_plain_parts_over, KeyexprBuf, OwnSpace};
    let keys = crate::bounded::InlineKeys;
    let mut tables = of_build::<Calls>();
    tables.hold_shared_key_ids(Some(
        crate::shared_key_ids::KeyIds::new([(41, "lab/a")]).expect("valid"),
    ));
    let own = tables.declared_space();
    let unread = crate::pubsub::SubscriberPeer::<crate::bounded::Heap>::default();
    let mut ours = crate::pubsub::SubscriberPeer::<crate::bounded::Heap>::default();
    read_dictionary(&mut ours, DictionaryRead::Ours);
    let mut peer = crate::pubsub::SubscriberPeer::<crate::bounded::Heap>::default();
    read_dictionary(&mut peer, DictionaryRead::Every);
    let read_by = |peer: &crate::pubsub::SubscriberPeer<crate::bounded::Heap>,
                   theirs: bool,
                   id: ExprId,
                   rest: Option<&str>,
                   lent: (bool, bool)| {
        let mut out = KeyexprBuf::new();
        let none = None::<&OwnSpace<'_, _>>;
        let apart = if lent.1 { Some(&own) } else { none };
        resolve_plain_parts_over(
            theirs,
            id,
            rest,
            peer.mapping_spaces_over(&keys, lent.0.then_some(own)),
            apart,
            (&mut out).into(),
        )
        .expect("a key within the bound")
        .map(std::string::String::from)
    };
    let read = |theirs, id, rest, lent| read_by(&peer, theirs, id, rest, lent);
    for theirs in [true, false] {
        for lent in [(true, false), (false, true)] {
            assert_eq!(read_by(&unread, theirs, 41, None, lent), None, "{lent:?}");
            for (rest, key) in [(None, "lab/a"), (Some("/b"), "lab/a/b")] {
                let read = read_by(&ours, theirs, 41, rest, lent);
                let key = (!theirs).then_some(key);
                assert_eq!(read.as_deref(), key, "theirs {theirs}, {lent:?}");
            }
            assert_eq!(read(theirs, 41, None, lent).as_deref(), Some("lab/a"));
            assert_eq!(
                read(theirs, 41, Some("/b"), lent).as_deref(),
                Some("lab/a/b")
            );
            assert_eq!(read(theirs, 42, None, lent), None, "not of the dictionary");
        }
        assert_eq!(read(theirs, 41, None, (false, false)), None, "CONTROL");
    }
}

/// Have `peer` read the dictionary for the ids `read` says, as the receive of its link tells it.
#[cfg(all(
    feature = "alloc",
    feature = "storage-profile",
    feature = "shared-key-ids"
))]
fn read_dictionary(
    peer: &mut crate::pubsub::SubscriberPeer<crate::bounded::Heap>,
    read: crate::driver_loop::DictionaryRead,
) {
    use crate::driver_loop::{IterationEvent, KeyTableReading};
    peer.follow_link(IterationEvent::KeyTable(
        KeyTableReading::UNAGREED.with_dictionary(read),
    ));
}

/// The pair a peer's Declare names its key over lends the session's rows for a key named by an id
/// of ours alone, and the dictionary the session holds whatever it names, after one the peer's side
/// was told. The CONTROL is the key named by an id of ours. Turned red by a pair that lends the
/// rows to every declaration, one that lends the dictionary with them alone
/// (`SubscriberPeer::mapping_spaces_of`), or one that puts the session's before the side's own
/// (`MappingSpaces::or_shared`).
#[cfg(all(
    feature = "alloc",
    feature = "storage-profile",
    feature = "shared-key-ids",
    feature = "codec-declare",
    feature = "rx-control"
))]
#[test]
fn a_declare_is_lent_our_rows_for_an_id_of_ours_and_the_dictionary_for_any() {
    use crate::wireexpr_resolve::{resolve_plain_parts_over, KeyexprBuf, OwnSpace};
    use wz_codecs::decl_subscriber::DeclSubscriberView;
    use wz_codecs::declare::{DeclareView, DeclareViewVariant};
    use wz_codecs::wireexpr::{WireexprView, WireexprViewVariant};
    use wz_codecs::wireexpr_local::WireexprLocalView;
    use wz_codecs::wireexpr_nonlocal::WireexprNonlocalView;
    let ids = |key| crate::shared_key_ids::KeyIds::new([(41, key)]).expect("valid");
    let keys = crate::bounded::InlineKeys;
    let mut tables = of_build::<Calls>();
    tables.hold_shared_key_ids(Some(ids("lab/a")));
    let mut peer = crate::pubsub::SubscriberPeer::<crate::bounded::Heap>::default();
    read_dictionary(&mut peer, crate::driver_loop::DictionaryRead::Every);
    for told in [false, true] {
        for theirs in [true, false] {
            let body = if theirs {
                WireexprViewVariant::WireexprLocal(WireexprLocalView {
                    id: 41,
                    ..Default::default()
                })
            } else {
                WireexprViewVariant::WireexprNonlocal(WireexprNonlocalView {
                    id: 41,
                    ..Default::default()
                })
            };
            let declare = DeclareView {
                body: DeclareViewVariant::CodecZenohDeclSubscriber(DeclSubscriberView {
                    id: 1,
                    keyexpr: WireexprView { body },
                    ..Default::default()
                }),
                ..Default::default()
            };
            let record = crate::driver_loop::InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Declare(&declare),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            );
            let lent = record.lent_declare().expect("a Declare");
            let spaces = peer.mapping_spaces_of(&keys, lent, &*tables);
            assert_eq!(spaces.has_own(), !theirs, "our rows");
            let mut out = KeyexprBuf::new();
            let none = None::<&OwnSpace<'_, crate::bounded::Heap>>;
            let read = resolve_plain_parts_over(theirs, 41, None, spaces, none, (&mut out).into())
                .expect("a key within the bound");
            let whose = if told { "side/a" } else { "lab/a" };
            assert_eq!(read, Some(whose), "the dictionary, theirs {theirs}");
        }
        peer.set_shared_key_ids(ids("side/a"));
    }
}

/// A Push naming id `id` in the receiver's own space (`M=0`), or in the sender's (`M=1`) when
/// `theirs`.
#[cfg(all(
    feature = "alloc",
    feature = "storage-profile",
    feature = "codec-push",
    feature = "codec-declare",
    target_has_atomic = "ptr",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
fn push_naming(id: ExprId, theirs: bool) -> crate::wire::PushOwned {
    use wz_codecs::lent::{Push, Wireexpr, WireexprLocal, WireexprNonlocal, WireexprVariant};
    let body = if theirs {
        WireexprVariant::WireexprLocal(WireexprLocal {
            id,
            suffix_len: Default::default(),
            suffix: Default::default(),
        })
    } else {
        WireexprVariant::WireexprNonlocal(WireexprNonlocal {
            id,
            suffix_len: Default::default(),
            suffix: Default::default(),
        })
    };
    Push {
        keyexpr: Wireexpr { body },
        ..Push::default()
    }
    .try_into_owned_in::<crate::wire::WireStorage>()
    .unwrap()
}

/// The peer's declaration of `key` under id `id` in its own space.
#[cfg(all(
    feature = "alloc",
    feature = "storage-profile",
    feature = "codec-push",
    feature = "codec-declare",
    target_has_atomic = "ptr",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
fn peer_declares(id: ExprId, key: &str) -> crate::network_message::NetworkMessage {
    use wz_session_core_test_support as fx;
    crate::network_message::NetworkMessage::Declare(alloc::boxed::Box::new(
        fx::declare_envelope_decl_kexpr(fx::decl_kexpr(u64::from(id), key)),
    ))
}

/// The own-space witness of the table set: the peer and the session each declared the same id, the
/// peer as `theirs/x` and the session as `ours/x`, and a peer's `M=0` alias of that id is read
/// from the session's table and reaches the subscriber on `ours/x` alone. The CONTROL is the
/// same id under `M=1`, read from the peer's space, which reaches `theirs/x`; its twin without
/// an own space is what shows the fixture tells the two spaces apart.
#[cfg(all(
    feature = "alloc",
    feature = "storage-profile",
    feature = "codec-push",
    feature = "codec-declare",
    target_has_atomic = "ptr",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
#[test]
fn an_own_space_resolves_a_peers_alias_to_our_literal_on_a_colliding_id() {
    let keys = crate::bounded::InlineKeys;
    use crate::pubsub::SubscriberPeer;
    use crate::reliability::Reliability;

    let mut tables = of_build::<Sinks>();
    let ours = tables.declare_keyexpr("ours/x").unwrap();
    let on_ours = tables
        .declare_subscriber(
            "ours/x",
            Locality::Any,
            KeyForm::default(),
            Counted::default(),
        )
        .unwrap();
    let on_theirs = tables
        .declare_subscriber(
            "theirs/x",
            Locality::Any,
            KeyForm::default(),
            Counted::default(),
        )
        .unwrap();
    let mut peer = SubscriberPeer::<crate::bounded::Heap>::default();
    let mut cx = Handed::default();
    peer.dispatch(
        &keys,
        &mut *tables,
        &mut cx,
        &peer_declares(ours.id, "theirs/x"),
        Reliability::Reliable,
        &crate::declare_reply_sink::Unanswered,
        (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
    );
    peer.dispatch(
        &keys,
        &mut *tables,
        &mut cx,
        &crate::network_message::NetworkMessage::Push(alloc::boxed::Box::new(push_naming(
            ours.id, true,
        ))),
        Reliability::Reliable,
        &crate::declare_reply_sink::Unanswered,
        (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
    );
    assert_eq!(
        (
            heard(&tables, on_ours.handle),
            heard(&tables, on_theirs.handle)
        ),
        (0, 1),
        "CONTROL: the id in the peer's space is the peer's key"
    );
    peer.dispatch(
        &keys,
        &mut *tables,
        &mut cx,
        &crate::network_message::NetworkMessage::Push(alloc::boxed::Box::new(push_naming(
            ours.id, false,
        ))),
        Reliability::Reliable,
        &crate::declare_reply_sink::Unanswered,
        (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
    );
    assert_eq!(
        (
            heard(&tables, on_ours.handle),
            heard(&tables, on_theirs.handle)
        ),
        (1, 1),
        "the same id in our space is our literal, not the peer's"
    );
}

/// The anti-vacuity twin: the same colliding id and the same alias, read by subscriptions that
/// hold no own space (a subscriber table, whose `own_space` is none), so the peer's space is all
/// there is. The `M=0` alias then resolves to nothing at all, neither key: it is not read from the
/// peer's space in place of ours. The CONTROL is the `M=1` alias, which still reaches `theirs/x`,
/// so the fixture can deliver.
#[cfg(all(
    feature = "alloc",
    feature = "storage-profile",
    feature = "codec-push",
    feature = "codec-declare",
    target_has_atomic = "ptr",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
#[test]
fn without_an_own_space_a_peers_alias_resolves_to_nothing() {
    let keys = crate::bounded::InlineKeys;
    use crate::pubsub::{SubscriberPeer, SubscriberTable};
    use crate::reliability::Reliability;
    use crate::sink::{BoxedSink, SampleRef};
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let id: ExprId = 1;
    let mut subscribers = SubscriberTable::<BoxedSink>::default();
    let count = |seen: &Arc<AtomicUsize>| {
        let seen = Arc::clone(seen);
        BoxedSink::new(move |_: &SampleRef<'_>| {
            seen.fetch_add(1, Ordering::Relaxed);
        })
    };
    let (ours, theirs) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    subscribers
        .register_sink("ours/x", Locality::Any, count(&ours))
        .unwrap();
    subscribers
        .register_sink("theirs/x", Locality::Any, count(&theirs))
        .unwrap();
    let mut peer = SubscriberPeer::<crate::bounded::Heap>::default();
    peer.dispatch(
        &keys,
        &mut subscribers,
        &mut (),
        &peer_declares(id, "theirs/x"),
        Reliability::Reliable,
        &crate::declare_reply_sink::Unanswered,
        (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
    );
    peer.dispatch(
        &keys,
        &mut subscribers,
        &mut (),
        &crate::network_message::NetworkMessage::Push(alloc::boxed::Box::new(push_naming(
            id, true,
        ))),
        Reliability::Reliable,
        &crate::declare_reply_sink::Unanswered,
        (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
    );
    let seen = || (ours.load(Ordering::Relaxed), theirs.load(Ordering::Relaxed));
    assert_eq!(
        seen(),
        (0, 1),
        "CONTROL: the peer's own id is the peer's key"
    );
    peer.dispatch(
        &keys,
        &mut subscribers,
        &mut (),
        &crate::network_message::NetworkMessage::Push(alloc::boxed::Box::new(push_naming(
            id, false,
        ))),
        Reliability::Reliable,
        &crate::declare_reply_sink::Unanswered,
        (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
    );
    assert_eq!(
        seen(),
        (0, 1),
        "with no own space an M=0 alias reaches no key, the peer's least of all"
    );
}

/// How many samples the subscriber `handle` names was handed.
fn heard(tables: &SessionTables<Sinks, Built>, handle: SubscriberHandle) -> usize {
    tables
        .subscribers()
        .get(handle)
        .unwrap()
        .callback()
        .samples()
        .unwrap()
        .0
        .get()
}

/// A pair reads each half under the storage policy that keeps it: the peer's aliases of the
/// static policy, and our own space the table set's declarations of the build's policy, handed
/// beside the pair. Under one id, `M=1` reads the peer's literal and `M=0` ours; with no own space
/// handed the `M=0` key resolves to nothing, and a space installed on the pair is read before the
/// tables.
#[cfg(all(feature = "alloc", feature = "storage-profile"))]
#[test]
fn a_pair_reads_each_half_under_the_policy_that_keeps_it() {
    use crate::id_map::{key_text_as, IdMap, PeerAliases};
    use crate::wireexpr_resolve::{
        resolve_wireexpr_into_over, KeyexprBuf, MappingSpaces, OwnMappingSpace, OwnSpace,
    };
    use wz_codecs::wireexpr::WireexprOwnedVariant;
    use wz_codecs::wireexpr_local::WireexprLocalOwned;
    use wz_codecs::wireexpr_nonlocal::WireexprNonlocalOwned;

    let mut tables = of_build::<Sinks>();
    let declared = tables.declare_keyexpr("ours/temp").unwrap();
    let mut peer: PeerAliases<Static> = Static::ids();
    let key = key_text_as::<Static>(&crate::bounded::InlineKeys, "peers/temp")
        .expect("the key fits a row");
    peer.bind(
        crate::wire_id::peer_key(declared.id),
        crate::id_map::AliasRow::new(key),
    )
    .expect("the table has room");
    let sender: WireexprOwnedVariant = WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
        id: declared.id,
        suffix_len: Default::default(),
        suffix: Default::default(),
    });
    let receiver: WireexprOwnedVariant =
        WireexprOwnedVariant::WireexprNonlocal(WireexprNonlocalOwned {
            id: declared.id,
            suffix_len: Default::default(),
            suffix: Default::default(),
        });
    let spaces = MappingSpaces::<Static, Static>::for_aliases(&peer, None);
    let own = Some(tables.declared_space());
    let mut out = KeyexprBuf::new();
    assert_eq!(
        resolve_wireexpr_into_over(&sender, spaces, own.as_ref(), (&mut out).into()),
        Ok(Some("peers/temp")),
        "M=1 reads the peer's aliases"
    );
    assert_eq!(
        resolve_wireexpr_into_over(&receiver, spaces, own.as_ref(), (&mut out).into()),
        Ok(Some("ours/temp")),
        "M=0 reads the table set's declarations under the same id"
    );
    assert_eq!(
        resolve_wireexpr_into_over(
            &receiver,
            spaces,
            None::<&OwnSpace<'_, Static>>,
            (&mut out).into()
        ),
        Ok(None),
        "CONTROL: with no own space handed the M=0 key resolves to nothing"
    );
    let mut installed: hashbrown::HashMap<crate::wire_id::ExprId, std::string::String> =
        hashbrown::HashMap::new();
    installed.insert(declared.id, std::string::String::from("installed/temp"));
    let with_handle = MappingSpaces::<Static, Static>::for_aliases(
        &peer,
        Some(&installed as &dyn OwnMappingSpace),
    );
    assert_eq!(
        resolve_wireexpr_into_over(&receiver, with_handle, own.as_ref(), (&mut out).into()),
        Ok(Some("installed/temp")),
        "a space installed on the pair is read before the tables"
    );
}

/// A key delivered by its text alone, which no peer's alias names, walks the rows at each delivery,
/// no plan compiled for it, and so reaches a subscriber declared in the place an undeclared one
/// left. Turned red by a delivery read off rows compiled for another (a plan kept by the key's text
/// alone), or a plan compiled for a key no alias names (`SessionTables::walk_rows`).
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_key_delivered_by_its_text_walks_the_rows_at_each_delivery_as_the_subscribers_change() {
    use crate::bounded::Heap;
    use crate::pubsub::LocalSubscribers;
    let count = |_, row: RowAccess<'_, Counted>| row.row().hear();
    let mut tables = SessionTables::<Sinks, Heap>::new();
    let first = tables
        .declare_subscriber("a/x", Locality::Any, KeyForm::default(), Counted::default())
        .unwrap();
    let start = compiles();
    for _ in 0..3 {
        assert_eq!(tables.fire_matching("a/x", false, false, count), 1);
    }
    assert_eq!(compiles() - start, 0, "walked, no plan compiled");
    let gone = tables.undeclare_subscriber(first.handle).unwrap();
    assert_eq!(gone.taken.unwrap().0.get(), 3);
    let second = tables
        .declare_subscriber("a/x", Locality::Any, KeyForm::default(), Counted::default())
        .unwrap();
    assert_eq!(
        second.handle.to_bits().get() & 0xFFFF,
        first.handle.to_bits().get() & 0xFFFF,
        "the second subscriber takes the place the first left"
    );
    for _ in 0..2 {
        assert_eq!(tables.fire_matching("a/x", false, false, count), 1);
    }
    assert_eq!(
        tables
            .subscribers()
            .get(second.handle)
            .unwrap()
            .callback()
            .samples()
            .unwrap()
            .0
            .get(),
        2
    );
}

/// A subscriber undeclared while a call of its callback runs leaves every delivery at once, the
/// cache's answers among them, and the session-local half of a matching verdict, while its row
/// waits in its place for its last call to end.
#[test]
fn a_retired_subscriber_is_neither_delivered_to_nor_counted_as_matching() {
    use crate::pubsub::LocalSubscribers;
    let count = |_, row: RowAccess<'_, Counted>| row.row().hear();
    // A row read in place lies apart from the tables, in the region.
    let rows = small_rows();
    let (mut tables, _) = placed::<Sinks>(&rows, 256);
    let sub = tables
        .declare_subscriber("a/x", Locality::Any, KeyForm::default(), Counted::default())
        .unwrap();
    assert_eq!(tables.fire_matching("a/x", true, false, count), 1);
    assert!(tables.has_local_matching("a/x"));
    let call = tables.begin_entity(DeclaredRow::of(sub.handle)).unwrap();
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert!(undeclared.taken.is_none(), "let go of by the last call");
    assert_eq!(tables.fire_matching("a/x", true, false, count), 0);
    assert_eq!(tables.fire_matching("a/x", false, true, count), 0);
    assert!(!tables.has_local_matching("a/x"));
    assert!(ended(call));
    let Some(TakenRow::Subscriber(callback)) = tables.release_entity(DeclaredRow::of(sub.handle))
    else {
        panic!("the subscriber's row, let go of by its last call");
    };
    assert_eq!(
        callback.0.get(),
        1,
        "delivered to once, before it was undeclared"
    );
}

/// A peer's message on a key no alias names walks the rows, no plan compiled for it, whether the
/// delivery may allocate or not (the in-place receive path), and reaches only the subscribers that
/// hear peers. Turned red by a plan compiled for a key no alias names, or a peer's message handed
/// to a subscriber of the session's own.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_peers_message_on_a_key_no_alias_names_walks_the_rows() {
    use crate::bounded::Heap;
    use crate::pubsub::{LocalSubscribers, PeerDelivery};
    let count = |_, row: RowAccess<'_, Counted>| row.row().hear();
    let mut tables = SessionTables::<Sinks, Heap>::new();
    let peers = tables
        .declare_subscriber(
            "a/x",
            Locality::Remote,
            KeyForm::default(),
            Counted::default(),
        )
        .unwrap();
    let own = tables
        .declare_subscriber(
            "a/x",
            Locality::SessionLocal,
            KeyForm::default(),
            Counted::default(),
        )
        .unwrap();
    let lent = PeerDelivery {
        no_allocation: true,
        ..PeerDelivery::default()
    };
    let start = compiles();
    for how in [lent, lent, PeerDelivery::default(), PeerDelivery::default()] {
        assert_eq!(tables.deliver_from_peer("a/x", None, how, count), 1);
    }
    assert_eq!(compiles() - start, 0, "each delivery walks the rows");
    assert_eq!(
        tables
            .subscribers()
            .get(peers.handle)
            .unwrap()
            .callback()
            .samples()
            .unwrap()
            .0
            .get(),
        4
    );
    assert_eq!(
        tables
            .subscribers()
            .get(own.handle)
            .unwrap()
            .callback()
            .samples()
            .unwrap()
            .0
            .get(),
        0,
        "a subscriber of the session's own messages hears no peer"
    );
}

/// A sink that counts the plain frames it was told ended.
#[cfg(feature = "alloc")]
#[derive(Default)]
struct FrameEnds(usize);

#[cfg(feature = "alloc")]
impl crate::sink::SampleSink for FrameEnds {
    fn deliver(&mut self, _sample: &crate::sink::SampleRef<'_>) {}

    fn end_plain_frame(&mut self) {
        self.0 += 1;
    }
}

/// Callbacks whose subscribers count the ends of plain frames.
#[cfg(feature = "alloc")]
enum FrameSinks {}

#[cfg(feature = "alloc")]
impl RowCallbacks for FrameSinks {
    type Subscriber = FrameEnds;
    type Queryable = u32;
    type LivelinessSubscriber = u32;
    type Matching = u32;
    type Reply = u32;
    type Latch = crate::row_callback::NoCalls;
    type QueryablePresence = Present;
    type LivelinessPresence = Present;
    type FilterPresence = Present;
    type GetPresence = Present;
    type Told = crate::session_tables::told::Untold;
    type GetLegs = crate::get_legs::OwedLegs<1, 2>;
    type Published<Row> = Unpublished;
}

/// The end of a plain frame is told to every subscriber, whatever it hears.
#[cfg(feature = "alloc")]
#[test]
fn every_subscriber_is_told_a_plain_frame_ended() {
    use crate::pubsub::LocalSubscribers;
    let mut tables = of_build::<FrameSinks>();
    let any = tables
        .declare_subscriber("a", Locality::Any, KeyForm::default(), FrameEnds::default())
        .unwrap();
    let own = tables
        .declare_subscriber(
            "b",
            Locality::SessionLocal,
            KeyForm::default(),
            FrameEnds::default(),
        )
        .unwrap();
    tables.end_plain_frame(&mut ());
    assert_eq!(
        tables
            .subscribers()
            .get(any.handle)
            .unwrap()
            .callback()
            .samples()
            .unwrap()
            .0,
        1
    );
    assert_eq!(
        tables
            .subscribers()
            .get(own.handle)
            .unwrap()
            .callback()
            .samples()
            .unwrap()
            .0,
        1
    );
}

/// A delivery context that keeps nothing in the rows: it counts each delivery into the row and
/// records the handle the row was named by.
#[derive(Default)]
struct Handed(Vec<SubscriberHandle>);

impl crate::sink::SampleDelivery<Counted, SubscriberHandle> for Handed {
    fn deliver(
        &mut self,
        id: SubscriberHandle,
        row: RowAccess<'_, Counted>,
        _sample: &crate::sink::SampleRef<'_>,
        _turn: crate::sink::FanOut,
    ) {
        row.row().hear();
        self.0.push(id);
    }
}

/// A sample published by the session reaches, through the context it is handed, every row that
/// hears the session, each named by the handle the tables gave it; a row that hears only peers
/// is not handed it.
#[test]
fn a_delivery_names_each_row_it_reaches_by_its_handle() {
    use crate::pubsub::LocalSubscribers;
    let mut tables = of_build::<Sinks>();
    let any = tables
        .declare_subscriber("a/b", Locality::Any, KeyForm::default(), Counted::default())
        .unwrap();
    let remote = tables
        .declare_subscriber(
            "a/b",
            Locality::Remote,
            KeyForm::default(),
            Counted::default(),
        )
        .unwrap();
    // Literal keys: a build without the wildcard features reads `*` as a literal chunk.
    let own = tables
        .declare_subscriber(
            "a/b",
            Locality::SessionLocal,
            KeyForm::default(),
            Counted::default(),
        )
        .unwrap();
    let sample = crate::sink::SampleRef::new(
        "a/b",
        b"x",
        crate::sample_kind::SampleKind::Put,
        crate::reliability::Reliability::Reliable,
    );
    let mut handed = Handed::default();
    assert_eq!(tables.local_publish(&mut handed, &sample), 2);
    assert_eq!(handed.0, std::vec![any.handle, own.handle]);
    assert_eq!(heard(&tables, any.handle), 1);
    assert_eq!(heard(&tables, own.handle), 1);
    assert_eq!(heard(&tables, remote.handle), 0);
    // The same key again is answered from the match cache, which keeps places: the rows are
    // still named by their handles.
    assert_eq!(tables.local_publish(&mut handed, &sample), 2);
    assert_eq!(
        handed.0,
        std::vec![any.handle, own.handle, any.handle, own.handle]
    );
}

#[test]
fn a_refused_subscriber_leaves_the_epoch_where_it_was() {
    use crate::pubsub::LocalSubscribers;
    let mut tables = of_build::<Sinks>();
    tables.limit_to(&TableRows {
        subscribers: 0,
        ..rows()
    });
    assert!(tables
        .declare_subscriber("a", Locality::Any, KeyForm::default(), Counted::default())
        .is_err());
    assert_eq!(tables.epoch(), 0);
}

#[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
#[test]
fn a_peers_subscriber_interest_is_answered_out_of_the_tables() {
    let keys = crate::bounded::InlineKeys;
    use crate::pubsub::{SubInterestAsk, SubscriberPeer};
    let ask = |interest_id, pattern, current, future| SubInterestAsk {
        interest_id,
        pattern: Some(pattern),
        aggregate: false,
        current,
        future,
    };
    let written = crate::declare_reply_sink::Recorder::default();
    let mut tables = of_build::<Sinks>();
    let sub = tables
        .declare_subscriber("a/b", Locality::Any, KeyForm::default(), Counted::default())
        .unwrap();
    tables
        .declare_subscriber("c", Locality::Any, KeyForm::default(), Counted::default())
        .unwrap();
    let mut peer: SubscriberPeer = SubscriberPeer::default();
    // A CURRENT interest on a/b: one subscription answers it, then the Final.
    assert_eq!(
        peer.answer_subscriber_interest(&keys, &mut *tables, ask(7, "a/b", true, false), &written),
        1
    );
    assert_eq!(
        written.take(),
        [
            std::format!("decl {} a/b 7", u64::from(sub.id)),
            std::string::String::from("final 7")
        ]
    );
    // The remembered row took the next entity id from the tables' one space.
    let after = tables.next_entity_id();
    assert_eq!(after, Some(sub.id + 3));
    // A FUTURE interest is told of a subscription registered after it, and asks no dump.
    assert_eq!(
        peer.answer_subscriber_interest(&keys, &mut *tables, ask(8, "d/e", false, true), &written),
        0
    );
    assert!(written.take().is_empty());
    let later = tables
        .declare_subscriber("d/e", Locality::Any, KeyForm::default(), Counted::default())
        .unwrap();
    peer.reconcile(&keys, &*tables, &written);
    assert_eq!(
        written.take(),
        [std::format!("decl {} d/e 8", u64::from(later.id))]
    );
}

/// A peer's Interest of a link encoded and read back where its frame lies, as the receive lends
/// it: `kinds` on the literal `key`, CURRENT and FUTURE as given.
#[cfg(all(
    feature = "alloc",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
fn lent_interest(
    id: u64,
    kinds: crate::interest_build::InterestKinds,
    (current, future, aggregate): (bool, bool, bool),
    key: &str,
) -> Vec<u8> {
    crate::interest_build::build_interest_kinds_with_aggregate(
        id,
        kinds,
        current,
        future,
        aggregate,
        0,
        Some(key),
    )
    .expect("a literal key builds")
    .try_as_borrowed()
    .expect("a borrowed view")
    .encode_to_vec()
}

/// A linked peer's Interest is read for an answer written from the tables with nothing staged: a
/// CURRENT one is handed over with its kinds, its key and, where its FUTURE half is kept, the id
/// its row took from the tables' one space; its answer having told the aggregated declaration, the
/// row holds it as told, so a later subscriber it meets is not told it again. Its end retires the
/// row and is answered with nothing; a FUTURE one alone is kept and not answered. The CONTROL is
/// the same Interest where the peer keeps nothing: handed over with no row and none kept. Turned
/// red by an answer staged in the side, a row kept where it is not asked, an id the row took
/// that the answer is not handed, or an end that leaves the row.
#[cfg(all(
    feature = "alloc",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
#[test]
fn a_links_interest_is_read_for_its_answer_and_kept_for_its_future() {
    let keys = crate::bounded::InlineKeys;
    use crate::interest_build::InterestKinds;
    use crate::pubsub::{AggregateBy, LinkKey, SubscriberPeer};
    use sce_forge_runtime::codec::SceCursor;
    let read = |peer: &mut SubscriberPeer,
                tables: &mut SessionTables<Sinks, Built>,
                wire: &[u8],
                keeps: bool| {
        let view = wz_codecs::interest::InterestView::decode(&mut SceCursor::new(wire))
            .expect("it decodes");
        let mut answered = Vec::new();
        peer.take_link_interest(
            &keys,
            tables,
            &view,
            0,
            keeps,
            crate::pubsub::OnLinkInterest::new(&mut |_, interest| {
                assert_eq!(interest.key, LinkKey::Key("a/*"), "its key, resolved");
                answered.push((
                    interest.id,
                    interest.subscribers,
                    interest.queryables,
                    interest.aggregate,
                    interest.by,
                ));
                crate::pubsub::KeptTold {
                    subscribers: interest.aggregate && interest.by.is_kept(),
                    queryables: None,
                    whole: true,
                    keeps_key: false,
                }
            }),
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
        answered
    };
    let both = (true, true, true);
    let asked = lent_interest(7, InterestKinds::SUBSCRIBERS, both, "a/*");
    for keeps in [false, true] {
        let mut tables = of_build::<Sinks>();
        tables
            .declare_subscriber("a/b", Locality::Any, KeyForm::default(), Counted::default())
            .unwrap();
        let mut peer: SubscriberPeer = SubscriberPeer::default();
        let next = tables.next_entity_id();
        let answered = read(&mut peer, &mut tables, &asked, keeps);
        assert_eq!(
            answered.len(),
            1,
            "keeps {keeps}: the CURRENT Interest is answered"
        );
        let (id, subscribers, queryables, aggregate, by) = answered[0];
        assert_eq!(
            (id, subscribers, queryables, aggregate),
            (7, true, false, true),
            "keeps {keeps}: its id and what it asks"
        );
        if !keeps {
            assert_eq!(by, AggregateBy::Current, "CONTROL: no row is kept");
            assert_eq!(peer.interest_count(&keys,), 0, "CONTROL: none is held");
            continue;
        }
        assert_eq!(
            Some(by),
            next.map(AggregateBy::Kept),
            "the row took the tables' next id"
        );
        assert_eq!(peer.interest_count(&keys,), 1, "the FUTURE half is kept");
        let mut told = Vec::new();
        assert!(
            !subscriber_moved(&mut peer, &tables, ("a/c", true), &mut |id, key, _| {
                told.push((id, std::string::String::from(key)));
                true
            }),
            "an aggregated Interest asks for no subscriber by itself"
        );
        assert!(
            told.is_empty(),
            "the declaration the answer told is not told again"
        );
        let end = crate::interest_build::build_interest_final(7)
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        assert!(
            read(&mut peer, &mut tables, &end, keeps).is_empty(),
            "its end is answered with nothing"
        );
        assert_eq!(peer.interest_count(&keys,), 0, "its end retires the row");
        let future = lent_interest(8, InterestKinds::SUBSCRIBERS, (false, true, false), "a/**");
        assert!(
            read(&mut peer, &mut tables, &future, keeps).is_empty(),
            "a FUTURE Interest alone is not answered"
        );
        assert_eq!(peer.interest_count(&keys,), 1, "and is kept");
    }
}

/// A linked peer's Interest in subscribers that asks the CURRENT ones alone is answered and kept by
/// no row, so the admin space lists no publisher of it, as upstream's: zenoh refuses such an
/// Interest outright (`zenoh/src/net/routing/dispatcher/interests.rs` @
/// `if msg.mode == InterestMode::Current`) and so never
/// registers it among a face's remote interests (`zenoh/src/net/routing/hat/peer/interests.rs` @
/// `self.face_hat_mut(ctx.src_face).remote_interests.insert(`),
/// which are what its admin space lists. It is still answered: a zenoh-pico peer that reaches no
/// router asks its write filter's subscribers by one (`vendor/zenoh-pico/src/net/filtering.c` @
/// `uint8_t flags = interest_flag | _Z_INTEREST_FLAG_RESTRICTED | _Z_INTEREST_FLAG_CURRENT;`),
/// and a zenoh-pico peer answers it. One that asks the FUTURE too is listed by its key. Turned red
/// by a row kept of a CURRENT-only Interest, or a CURRENT-only one left unanswered.
#[cfg(all(
    feature = "alloc",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "interest-answer",
    feature = "declare-undeclare"
))]
#[test]
fn a_links_current_only_interest_is_answered_and_listed_by_no_key() {
    let keys = crate::bounded::InlineKeys;
    use crate::interest_build::InterestKinds;
    use crate::pubsub::SubscriberPeer;
    use crate::table_view::TableView;
    use sce_forge_runtime::codec::SceCursor;
    let mut tables = of_build::<Sinks>();
    tables
        .declare_subscriber("a/b", Locality::Any, KeyForm::default(), Counted::default())
        .unwrap();
    let mut peer: SubscriberPeer = SubscriberPeer::default();
    let mut read = |peer: &mut SubscriberPeer, wire: &[u8]| {
        let view = wz_codecs::interest::InterestView::decode(&mut SceCursor::new(wire))
            .expect("it decodes");
        let mut answered = 0usize;
        peer.take_link_interest(
            &keys,
            &mut *tables,
            &view,
            0,
            true,
            crate::pubsub::OnLinkInterest::new(&mut |_, _| {
                answered += 1;
                crate::pubsub::KeptTold::default()
            }),
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
        answered
    };
    let current = lent_interest(7, InterestKinds::SUBSCRIBERS, (true, false, false), "a/*");
    assert_eq!(
        read(&mut peer, &current),
        1,
        "the CURRENT-only Interest is answered"
    );
    assert_eq!(
        TableView::new(&peer, &keys).interest_keys().count(),
        0,
        "and listed by no key"
    );
    let both = lent_interest(8, InterestKinds::SUBSCRIBERS, (true, true, false), "a/**");
    assert_eq!(
        read(&mut peer, &both),
        1,
        "CONTROL: one asking the FUTURE too is answered"
    );
    let listed: Vec<&str> = TableView::new(&peer, &keys).interest_keys().collect();
    assert_eq!(listed, ["a/**"], "CONTROL: and listed by its key");
}

/// A linked peer's Interest in subscribers that names no key is kept, for the FUTURE subscribers
/// on every key, and listed as no publisher of the peer's, as upstream keeps no resource of it
/// (`zenoh/src/net/routing/dispatcher/face.rs` @ `pub(crate) fn with_mapped_optional_expr`) and
/// lists only an Interest that holds one (`zenoh/src/net/routing/hat/peer/pubsub.rs` @
/// `i.res.as_ref()`); handed over to the router, it is said again with no key, as the peer asked
/// it. The CONTROL is a keyed one, listed and handed over by its key. Turned red by a keyless row
/// listed under `**` (`interest_keys`), or handed over restricted to it (`PeerTables::hand_over`).
#[cfg(all(
    feature = "alloc",
    feature = "codec-declare",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "interest-answer",
    feature = "declare-undeclare"
))]
#[test]
fn a_links_keyless_interest_is_listed_by_no_key_and_handed_over_with_none() {
    use crate::interest_build::{build_interest_composed, InterestKinds};
    #[cfg(feature = "declare-relay")]
    use crate::network_message::NetworkMessage;
    use crate::peer_tables::PeerTables;
    use crate::table_view::TableView;
    use sce_forge_runtime::codec::SceCursor;
    let wire = |id, key: Option<&str>| {
        build_interest_composed(
            id,
            InterestKinds::SUBSCRIBERS,
            false,
            true,
            false,
            key.map(|key| (0, Some(key))),
        )
        .expect("an Interest builds")
        .try_as_borrowed()
        .expect("a borrowed view")
        .encode_to_vec()
    };
    let mut tables = of_build::<Sinks>();
    let mut peer: PeerTables = PeerTables::default();
    for (id, key) in [(7, None), (8, Some("a/**"))] {
        let asked = wire(id, key);
        let view = wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&asked))
            .expect("it decodes");
        let PeerTables {
            subscribers, keys, ..
        } = &mut peer;
        subscribers.take_link_interest(
            keys,
            &mut *tables,
            &view,
            0,
            true,
            crate::pubsub::OnLinkInterest::new(&mut |_, _| {
                unreachable!("a FUTURE Interest alone is not answered")
            }),
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
    }
    assert_eq!(
        peer.subscribers.interest_count(&peer.keys),
        2,
        "CONTROL: both are kept"
    );
    let listed: Vec<&str> = TableView::new(&peer.subscribers, &peer.keys)
        .interest_keys()
        .collect();
    assert_eq!(listed, ["a/**"], "the keyless one is listed by no key");
    // Handed over by a relay of the peer's declarations, which a build without one has not.
    #[cfg(feature = "declare-relay")]
    {
        let handed: Vec<Vec<u8>> = peer
            .hand_over(crate::policy::DeclareQosExt::Stamped)
            .into_iter()
            .filter_map(|message| match message {
                NetworkMessage::Interest(interest) => Some(
                    interest
                        .try_as_borrowed()
                        .expect("a borrowed view")
                        .encode_to_vec(),
                ),
                _ => None,
            })
            .collect();
        assert!(
            handed.contains(&wire(8, Some("a/**"))),
            "CONTROL: the keyed one is handed over by its key"
        );
        assert!(
            handed.contains(&wire(7, None)) && !handed.contains(&wire(7, Some("**"))),
            "the keyless one is handed over with no key, not under `**`"
        );
    }
}

/// A subscriber on `key` came, or went, of the ones in `tables`: `tell` is handed the id and the key
/// of each aggregated declaration `peer` is told of for it and whether it stands, and says whether
/// it was told; whether the peer is told the subscriber itself.
#[cfg(all(
    feature = "alloc",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
fn subscriber_moved(
    peer: &mut crate::pubsub::SubscriberPeer,
    tables: &SessionTables<Sinks, Built>,
    (key, stands): (&str, bool),
    tell: &mut dyn FnMut(u32, &str, bool) -> bool,
) -> bool {
    let keys = crate::bounded::InlineKeys;
    let moved = crate::pubsub::Moved {
        kind: crate::declare_form::DeclaredKind::Subscriber,
        key,
        stands: stands.then_some(false),
    };
    peer.settle_aggregates(
        &keys,
        tables,
        Some(moved),
        &|_, _| None,
        &mut |_, id, at, now| tell(id, at, now.is_some()),
    );
    peer.tells_itself(&keys, EntityId::MAX, key)
}

/// The FUTURE Interests a peer's side keeps ask for a subscriber as zenoh's peer tells a
/// south-bound face: a plain one by the subscriber's own declaration and retraction, an aggregated
/// one by its declaration under its own key once, at the first subscriber that meets it, and its
/// retraction after the last that met it went; a declaration its frame had no room for is held
/// untold, for the next subscriber to tell. A subscriber neither meets is asked for by none. The
/// CONTROL is a subscriber off both keys. What the peer holds is read back so: a subscriber itself
/// where the plain one asks for it, and the aggregated declaration while it stands. Turned red by an
/// aggregated declaration told again for each subscriber, held as told when it was not, retracted
/// while one still meets it, or a plain Interest not asking.
#[cfg(all(
    feature = "alloc",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
#[test]
fn a_kept_interest_asks_for_a_subscriber_by_itself_or_once_aggregated() {
    let keys = crate::bounded::InlineKeys;
    use crate::interest_build::InterestKinds;
    use crate::pubsub::SubscriberPeer;
    use sce_forge_runtime::codec::SceCursor;
    let mut tables = of_build::<Sinks>();
    let mut peer: SubscriberPeer = SubscriberPeer::default();
    let future = (false, true, false);
    for wire in [
        lent_interest(7, InterestKinds::SUBSCRIBERS, future, "a/**"),
        lent_interest(8, InterestKinds::SUBSCRIBERS, (false, true, true), "a/*"),
    ] {
        let view = wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&wire))
            .expect("it decodes");
        peer.take_link_interest(
            &keys,
            &mut *tables,
            &view,
            0,
            true,
            crate::pubsub::OnLinkInterest::new(&mut |_, _| {
                unreachable!("a FUTURE Interest alone is not answered")
            }),
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
    }
    assert_eq!(peer.interest_count(&keys,), 2, "both are kept");
    let aggregates = |peer: &SubscriberPeer| {
        let mut held = Vec::new();
        peer.each_aggregate_told(&keys, &mut |id, key| {
            held.push((id, std::string::String::from(key)));
        });
        held
    };
    let itself = |key: &str| peer.tells_itself(&keys, EntityId::MAX, key);
    assert!(!itself("b/x"), "CONTROL: asked by none");
    assert!(itself("a/b/c"), "the plain one asks");
    let mut told = Vec::new();
    let none = of_build::<Sinks>();
    let mut declare = |peer: &mut SubscriberPeer, key: &str, room: bool| {
        let plain = subscriber_moved(peer, &none, (key, true), &mut |id, at, stands| {
            assert!(stands);
            told.push((id, std::string::String::from(at)));
            room
        });
        (plain, core::mem::take(&mut told))
    };
    assert_eq!(
        declare(&mut peer, "b/x", true),
        (false, Vec::new()),
        "CONTROL: a subscriber off both keys is asked for by none"
    );
    let untold = declare(&mut peer, "a/b", false);
    assert_eq!(untold.1.len(), 1, "the aggregated one is asked to be told");
    assert_eq!(
        aggregates(&peer),
        Vec::new(),
        "what had no room is not held"
    );
    let first = declare(&mut peer, "a/b", true);
    assert_eq!(first.1, untold.1, "what had no room is told by the next");
    assert!(first.0, "the plain Interest asks for it");
    assert_eq!(first.1.len(), 1, "the aggregated one is told once");
    let (aggregate_id, key) = first.1[0].clone();
    assert_eq!(key, "a/*", "under its own key");
    assert_eq!(aggregates(&peer), first.1, "and is held from then on");
    assert_eq!(
        declare(&mut peer, "a/c", true),
        (true, Vec::new()),
        "the aggregated declaration is not told again"
    );
    let b = tables
        .declare_subscriber("a/b", Locality::Any, KeyForm::default(), Counted::default())
        .unwrap();
    let c = tables
        .declare_subscriber("a/c", Locality::Any, KeyForm::default(), Counted::default())
        .unwrap();
    let mut gone = Vec::new();
    assert!(tables.undeclare_subscriber(b.handle).is_some());
    assert!(
        subscriber_moved(&mut peer, &tables, ("a/b", false), &mut |id, _, _| {
            gone.push(id);
            true
        }),
        "the plain Interest asked for the retraction"
    );
    assert!(gone.is_empty(), "a/c still meets the aggregated one");
    assert!(tables.undeclare_subscriber(c.handle).is_some());
    let mut end = |peer: &mut SubscriberPeer, room: bool| {
        subscriber_moved(peer, &tables, ("a/c", false), &mut |id, _, stands| {
            assert!(!stands);
            if room {
                gone.push(id);
            }
            room
        })
    };
    assert!(end(&mut peer, false), "an end with no room is owed still");
    assert!(end(&mut peer, true));
    assert!(end(&mut peer, true), "and once told is told no more");
    assert_eq!(gone, [aggregate_id], "retracted after the last that met it");
    assert_eq!(aggregates(&peer), Vec::new(), "and held no more");
}

/// What a peer that asked plain Interests is told of a subscriber itself: by one in what comes later
/// alone, one numbered after it and none held as it came; by one that asks for the ones held too,
/// each, and until its answer was written whole in part, as is one that found no row's. One asked
/// again with the other half asks both. The CONTROL is a key none asks for. Turned red by a
/// subscriber told by its key alone (`InboundSubInterest::itself`), or by an answer not held
/// (`InboundSubInterest::hold`).
#[cfg(all(
    feature = "alloc",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
#[test]
fn a_plain_interest_in_what_comes_later_is_told_none_of_what_was_held() {
    use crate::interest_build::InterestKinds;
    use crate::pubsub::{Itself, KeptTold, SubscriberPeer};
    use sce_forge_runtime::codec::SceCursor;
    let keys = crate::bounded::InlineKeys;
    // One a change made the peers' since may be numbered before the Interest too.
    let untold = if cfg!(feature = "entity-change") {
        Itself::InPart
    } else {
        Itself::No
    };
    let mut tables = of_build::<Sinks>();
    let mut peer: SubscriberPeer = SubscriberPeer::default();
    let ask = |peer: &mut SubscriberPeer, tables: &mut _, current: bool, whole: bool| {
        let asks = (current, true, false);
        let wire = lent_interest(7, InterestKinds::SUBSCRIBERS, asks, "a/**");
        let view = wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&wire))
            .expect("it decodes");
        peer.take_link_interest(
            &keys,
            tables,
            &view,
            0,
            true,
            crate::pubsub::OnLinkInterest::new(&mut |_, _| KeptTold {
                whole,
                ..KeptTold::default()
            }),
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
    };
    let declare = |tables: &mut SessionTables<Sinks, Built>, key| {
        tables
            .declare_subscriber(key, Locality::Any, KeyForm::default(), Counted::default())
            .unwrap()
            .id
    };
    let held = declare(&mut tables, "a/b");
    ask(&mut peer, &mut *tables, false, true);
    let later = declare(&mut tables, "a/c");
    let of = |peer: &SubscriberPeer, id| peer.itself(&keys, id, "a/b");
    assert_eq!(of(&peer, later), Itself::Asked, "CONTROL: one after");
    assert_eq!(peer.itself(&keys, later, "b/x"), Itself::No, "CONTROL");
    assert_eq!(of(&peer, held), untold, "none held as it came");
    ask(&mut peer, &mut *tables, true, false);
    assert_eq!(peer.interest_count(&keys), 1, "the one row, asked again");
    assert_eq!(of(&peer, held), Itself::InPart, "an answer not whole yet");
    assert!(!peer.tells_itself(&keys, held, "a/b"));
    ask(&mut peer, &mut *tables, true, true);
    assert_eq!(of(&peer, held), Itself::Asked, "told as it stood");
    assert!(peer.tells_itself(&keys, held, "a/b"));
}

/// The declaration that answers a peer's Interest in the queryables on a key is told again only where
/// one that came or went changes what it says, and the session's queryables are read only where it
/// may: not for one that stands as was told, nor for the end of one while nothing is told. The CONTROL is the read for each other. Turned red by a read for each queryable
/// that meets the key (`Moved::may_change`), which a client's queriers times its own would cost.
#[cfg(all(
    feature = "alloc",
    feature = "declare-queryable",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
#[test]
fn a_queryable_that_changes_no_answer_is_looked_for_in_no_table() {
    use sce_forge_runtime::codec::SceCursor;
    let keys = crate::bounded::InlineKeys;
    let mut tables = of_build::<Sinks>();
    let mut peer: crate::pubsub::SubscriberPeer = Default::default();
    let kinds = crate::interest_build::InterestKinds::QUERYABLES;
    let wire = lent_interest(7, kinds, (false, true, true), "a/*");
    let view =
        wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&wire)).expect("it decodes");
    peer.take_link_interest(
        &keys,
        &mut *tables,
        &view,
        0,
        true,
        crate::pubsub::OnLinkInterest::new(&mut |_, _| {
            unreachable!("a FUTURE Interest alone is not answered")
        }),
        (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
    );
    // What came (complete or not) or went, what stands then, whether the queryables are read, and
    // the word told, if one is.
    let (came, complete, went) = (Some(false), Some(true), None);
    for (step, (stands, now, reads, word)) in [
        (went, None, false, None),
        (came, came, true, Some(came)),
        (came, came, false, None),
        (complete, complete, true, Some(complete)),
        (came, complete, true, None),
        (complete, complete, false, None),
        (went, complete, true, None),
        (came, came, true, Some(came)),
        (went, None, true, Some(None)),
        (went, None, false, None),
    ]
    .into_iter()
    .enumerate()
    {
        let read = core::cell::Cell::new(false);
        let mut told = None;
        let settled = peer.settle_aggregates(
            &keys,
            &*tables,
            Some(crate::pubsub::Moved {
                kind: crate::declare_form::DeclaredKind::Queryable,
                key: "a/b",
                stands,
            }),
            &|_, _| {
                read.set(true);
                now
            },
            &mut |_, _, _, word| {
                told = Some(word);
                true
            },
        );
        assert!(settled, "step {step}");
        assert_eq!((read.get(), told), (reads, word), "step {step}");
    }
}

/// A CURRENT Interest read while the answer to another is under way, whose key finds no room where the
/// peer's rows keep their keys, is kept owed without it and handed as one past the bound, which meets no
/// declaration: its answer ends. The CONTROLs are one whose key is kept, handed under it, and one that
/// names no key, handed as every key. Turned red by an Interest whose key found no room that is kept
/// nowhere (`InterestSide::owe_keyless`), whose asker waits for an end that never comes, or by one
/// handed as every key.
#[cfg(wz_owes_interest)]
#[test]
fn an_interest_whose_key_finds_no_room_is_still_owed_its_end() {
    use crate::interest_build::InterestKinds;
    use crate::pubsub::{KeptTold, LinkKey, OnOwedInterest, SubscriberPeer};
    use sce_forge_runtime::codec::SceCursor;
    let keys = crate::bounded::InlineKeys;
    let mut tables = of_build::<Sinks>();
    let mut peer: SubscriberPeer = SubscriberPeer::default();
    peer.limit_keys_to(
        crate::limits::MaxKeyexprBytesHeld::select(crate::limit_binding::Quota::at_most(3))
            .expect("the build admits a shorter key"),
    );
    let mut peer = crate::table_view::TableViewMut::new(&mut peer, &keys);
    for (id, key) in [(1, Some("a/b")), (2, Some("a/long")), (3, None)] {
        let wire = crate::interest_build::build_interest_exact(
            id,
            InterestKinds::SUBSCRIBERS,
            true,
            false,
            key.map(|key| (0, Some(key))),
        )
        .expect("a literal key builds")
        .try_as_borrowed()
        .expect("a borrowed view")
        .encode_to_vec();
        let view = wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&wire))
            .expect("it decodes");
        peer.owe_link_interest(
            &mut *tables,
            &view,
            0,
            true,
            None,
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
    }
    let mut handed = Vec::new();
    while peer.answer_owed_link_interest(OnOwedInterest::new(&mut |asked, _, _| {
        handed.push((asked.id, asked.subscribers, std::format!("{:?}", asked.key)));
        KeptTold::default()
    })) {}
    let named = |key: LinkKey<&str>| std::format!("{key:?}");
    assert_eq!(
        handed,
        [
            (1, true, named(LinkKey::Key("a/b"))),
            (2, true, named(LinkKey::PastBound)),
            (3, true, named(LinkKey::Every)),
        ]
    );
}

/// What two members of a group asked is answered in a round, in the order they asked, from where it
/// stopped: one whose kinds another tells has its end alone, and one asked while the round goes on, as
/// its member may have lost what that told, is of the next, from its first row. Turned red by a round that
/// takes one asked since, by one that begins an answer again or loses its place, and by kinds told twice.
#[cfg(wz_owes_interest)]
#[test]
fn a_round_answers_what_the_members_asked_before_it() {
    use crate::pubsub::{MembersTold, OwedAsk, OwedBeside, SubscriberPeer};
    let keys = crate::bounded::InlineKeys;
    let tables = of_build::<Sinks>();
    let mut peer: SubscriberPeer = SubscriberPeer::default();
    let mut peer = crate::table_view::TableViewMut::new(&mut peer, &keys);
    let (near, far) = (7, 8);
    for (id, key, sender) in [(1, None, near), (2, None, far), (3, Some("a/b"), far)] {
        let owed = owes_member(&mut peer, &tables, (id, key), sender, OwedBeside::Others);
        assert_eq!(owed, OwedAsk::Kept);
    }
    assert!(!peer.members_told(MembersTold::default()), "none is begun");

    peer.begin_members_round(Some(5));
    let (handed, told) = answered(&mut peer, Some((1, 4)));
    assert_eq!(handed, [(1, true, Some(5), 0)]);
    assert!(peer.members_told(told), "the first is not answered whole");
    assert_eq!(
        owes_member(&mut peer, &tables, (1, None), near, OwedBeside::Others),
        OwedAsk::Kept,
        "what the round told of it by now may be lost"
    );
    let (handed, told) = answered(&mut peer, Some((3, 9)));
    assert_eq!(
        handed,
        [
            (1, true, Some(5), 4),
            (2, false, Some(5), 0),
            (3, true, Some(5), 0),
        ]
    );
    // None of it left: what was handed is handed again.
    assert_eq!(answered(&mut peer, Some((3, 9))), (handed, told));
    assert!(peer.members_told(told));
    let (handed, told) = answered(&mut peer, None);
    assert_eq!(handed, [(3, true, Some(5), 9)]);
    assert!(!peer.members_told(told), "the round is over");

    peer.begin_members_round(None);
    let (handed, told) = answered(&mut peer, None);
    assert_eq!(handed, [(1, true, None, 0)]);
    assert!(!peer.members_told(told));
    assert_eq!(answered(&mut peer, None).0, []);
}

/// What one member's Interest of an id is kept beside: one that asks the same stands for it, whoever
/// asked it, but where each is to be answered, which each then is whole; one of its own that asks otherwise
/// gives way to it where its member is answered once, and another member's does not. One let go of is not
/// answered. Turned red by a row kept or let go of otherwise (`InterestSide::owe_member`).
#[cfg(wz_owes_interest)]
#[test]
fn a_members_interest_is_kept_beside_those_of_its_id_as_its_session_says() {
    use crate::pubsub::{OwedAsk, OwedBeside, SubscriberPeer};
    let keys = crate::bounded::InlineKeys;
    let tables = of_build::<Sinks>();
    let mut peer: SubscriberPeer = SubscriberPeer::default();
    let mut peer = crate::table_view::TableViewMut::new(&mut peer, &keys);
    let (near, far) = (7, 8);
    let mut round = |owes: &[(Option<&str>, u64, OwedBeside, OwedAsk)], let_go: Option<u64>| {
        for (key, sender, beside, owed) in owes {
            let kept = owes_member(&mut peer, &tables, (1, *key), *sender, *beside);
            assert_eq!(kept, *owed, "{key:?} of {sender}");
        }
        if let Some(sender) = let_go {
            peer.let_go_owed_member(sender, 1);
        }
        peer.begin_members_round(None);
        let (handed, told) = answered(&mut peer, None);
        assert!(!peer.members_told(told));
        let asks: Vec<bool> = handed.into_iter().map(|(_, asks, ..)| asks).collect();
        asks
    };
    use OwedAsk::{Kept, Stood};
    use OwedBeside::{Each, OfOthers, Others};
    let same = [(None, near, Others, Kept), (None, far, Others, Stood)];
    assert_eq!(round(&same, None), [true]);
    let both = [(None, near, Others, Kept), (None, near, Each, Kept)];
    assert_eq!(round(&both, None), [true, true]);
    let once = [
        (Some("a"), near, OfOthers, Kept),
        (Some("b"), far, OfOthers, Kept),
        (Some("c"), near, OfOthers, Kept),
        (Some("c"), near, OfOthers, Stood),
    ];
    assert_eq!(round(&once, None), [true, true], "the second and the third");
    assert_eq!(round(&once, Some(near)), [true], "the second");
}

/// Keep the Interest of `asks`' id for the subscribers on its key, which the member `sender` asked, owed
/// `beside` the others.
#[cfg(wz_owes_interest)]
fn owes_member(
    peer: &mut crate::table_view::TableViewMut<'_, crate::pubsub::SubscriberPeer>,
    tables: &SessionTables<Sinks, Built>,
    (id, key): (u64, Option<&str>),
    sender: u64,
    beside: crate::pubsub::OwedBeside,
) -> crate::pubsub::OwedAsk {
    use sce_forge_runtime::codec::SceCursor;
    let wire = crate::interest_build::build_interest_exact(
        id,
        crate::interest_build::InterestKinds::SUBSCRIBERS,
        true,
        false,
        key.map(|key| (0, Some(key))),
    )
    .expect("a literal key builds")
    .try_as_borrowed()
    .expect("a borrowed view")
    .encode_to_vec();
    let view =
        wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&wire)).expect("it decodes");
    peer.owe_member_interest(
        tables,
        &view,
        sender,
        beside,
        (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
    )
}

/// An Interest a round hands on: its id, whether it asks for the subscribers, where a later declaration
/// begins and the place it goes on from.
#[cfg(wz_owes_interest)]
type RoundAsk = (u64, bool, Option<crate::wire_id::EntityId>, u32);

/// The Interests a round hands on, each answered whole but the one `stops` names, which stops at the place
/// beside it.
#[cfg(wz_owes_interest)]
fn answered(
    peer: &mut crate::table_view::TableViewMut<'_, crate::pubsub::SubscriberPeer>,
    stops: Option<(u64, usize)>,
) -> (Vec<RoundAsk>, crate::pubsub::MembersTold) {
    let mut handed = Vec::new();
    let told = peer.answer_members(&mut |owed| {
        let asked = owed.asked;
        handed.push((asked.id, asked.subscribers, owed.made_from, owed.place));
        stops.and_then(|(id, place)| (id == asked.id).then_some(place))
    });
    (handed, told)
}

/// An Interest whose answer stopped where who goes on with it has no place for its key has a row keep
/// it until that answer ends, whether it was answered as it was read or was owed first: it is owed no
/// more, one of its id read again that asks the same leaves its answer going on, and one that asks
/// otherwise takes its place. CONTROL: one whose answer keeps no key leaves no row. Turned red by a
/// side that lets go of the row with the answer's first step (`KeptTold::keeps_key` passed over), by
/// one that hands it out as owed again, and by an end that leaves the row.
#[cfg(wz_owes_interest)]
#[test]
fn a_row_keeps_the_key_of_an_answer_under_way_until_it_ends() {
    use crate::interest_build::InterestKinds;
    use crate::pubsub::{KeptTold, OnLinkInterest, OnOwedInterest, OnceRead, SubscriberPeer};
    use sce_forge_runtime::codec::SceCursor;
    let keys = crate::bounded::InlineKeys;
    let mut tables = of_build::<Sinks>();
    let mut peer: SubscriberPeer = SubscriberPeer::default();
    let mut peer = crate::table_view::TableViewMut::new(&mut peer, &keys);
    let wire = |id, key| {
        crate::interest_build::build_interest_exact(
            id,
            InterestKinds::SUBSCRIBERS,
            true,
            false,
            Some((0, Some(key))),
        )
        .expect("a literal key builds")
        .try_as_borrowed()
        .expect("a borrowed view")
        .encode_to_vec()
    };
    let stopped = |keeps_key| KeptTold {
        keeps_key,
        ..KeptTold::default()
    };
    let mut room = crate::wireexpr_resolve::KeyexprBuf::new();
    let (first, other) = (wire(1, "a/long"), wire(1, "a/other"));
    let read = |wire| {
        wz_codecs::interest::InterestView::decode(&mut SceCursor::new(wire)).expect("it decodes")
    };
    for keeps_key in [false, true] {
        peer.take_link_interest(
            &mut *tables,
            &read(&first),
            0,
            true,
            OnLinkInterest::new(&mut |_, _| stopped(keeps_key)),
            (&mut room).into(),
        );
        assert_eq!(peer.under_way_key(1), keeps_key.then_some("a/long"));
        peer.end_under_way(1);
        assert_eq!(peer.under_way_key(1), None, "it ended");
    }
    peer.owe_link_interest(
        &mut *tables,
        &read(&first),
        0,
        true,
        None,
        (&mut room).into(),
    );
    assert_eq!(peer.under_way_key(1), None, "owed and not under way");
    let mut handed = 0;
    while peer.answer_owed_link_interest(OnOwedInterest::new(&mut |_, _, _| {
        handed += 1;
        stopped(true)
    })) {}
    assert_eq!((handed, peer.under_way_key(1)), (1, Some("a/long")));
    for (wire, comes_to, kept) in [
        (&first, OnceRead::AsUnderWay, Some("a/long")),
        (&other, OnceRead::Taken, None),
    ] {
        let came = peer.owe_link_interest_once(
            &mut *tables,
            &read(wire),
            0,
            true,
            None,
            None,
            (&mut room).into(),
        );
        assert_eq!((came, peer.under_way_key(1)), (comes_to, kept));
    }
}

/// An aggregated Interest its asker ended after it was told of the subscribers leaves the row that holds
/// them told: the next on its key is answered by the same id, one on another by its own, and once the side
/// holds its quota the row is given up for one that finds no place, handed once to take back what was told
/// by that id. The CONTROLS are the end of one told nothing, which leaves none, and an Interest that
/// finds what stands for it. Turned red by an end that lets go of the row with what it told, by an id of
/// its own for the next, or by a row given up for the key it stands for.
#[cfg(wz_owes_interest)]
#[test]
fn an_ended_interest_leaves_what_it_told_to_the_next_on_its_key() {
    use crate::interest_build::{build_interest_kinds_with_aggregate, InterestKinds};
    use crate::pubsub::{AggregateBy, KeptTold, OnLinkInterest, OnOwedInterest, SubscriberPeer};
    use sce_forge_runtime::codec::SceCursor;
    let keys = crate::bounded::InlineKeys;
    let asks = |id, key| {
        build_interest_kinds_with_aggregate(
            id,
            InterestKinds::SUBSCRIBERS,
            true,
            true,
            true,
            0,
            Some(key),
        )
        .expect("a literal key builds")
        .try_as_borrowed()
        .expect("a borrowed view")
        .encode_to_vec()
    };
    let ends = |id| {
        crate::interest_build::build_interest_final(id)
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec()
    };
    for told in [false, true] {
        let mut tables = of_build::<Sinks>();
        let mut side: SubscriberPeer = SubscriberPeer::default();
        let mut peer = crate::table_view::TableViewMut::new(&mut side, &keys);
        peer.limit_interests_to(
            crate::limits::MaxInboundSubInterestsHeld::select(
                crate::limit_binding::Quota::at_most(2),
            )
            .expect("the build admits what a fixed table holds"),
        );
        let mut given_up = Vec::new();
        let mut ids = Vec::new();
        for wire in [
            asks(1, "a/b"),
            ends(1),
            asks(2, "a/c"),
            asks(3, "a/b"),
            ends(3),
            asks(4, "a/d"),
        ] {
            let view = wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&wire))
                .expect("it decodes");
            let mut room = crate::wireexpr_resolve::KeyexprBuf::new();
            if peer.end_one_for(&*tables, &view, 0, (&mut room).into()) {
                assert!(
                    peer.answer_owed_link_interest(OnOwedInterest::new(&mut |asked, _, _| {
                        given_up.push((asked.subscribers, asked.queryables, asked.by));
                        KeptTold::default()
                    }))
                );
            }
            peer.take_link_interest(
                &mut *tables,
                &view,
                0,
                true,
                OnLinkInterest::new(&mut |_, asked| {
                    ids.push(asked.by.id());
                    KeptTold {
                        subscribers: told,
                        ..KeptTold::default()
                    }
                }),
                (&mut room).into(),
            );
        }
        assert!(
            !peer.answer_owed_link_interest(OnOwedInterest::new(&mut |_, _, _| {
                KeptTold::default()
            }))
        );
        let taken_back = [(true, false, AggregateBy::Ended(ids[0]))];
        assert_eq!(given_up, taken_back[..usize::from(told)], "told {told}");
        assert_eq!(ids.len(), 4, "each answered");
        assert_eq!(ids[2] == ids[0], told, "by the id the peer holds");
        assert!(ids[1] != ids[0] && ids[3] != ids[0], "{ids:?}");
        assert!(!peer.interests_past_rows(), "each found a row");
        let kept = crate::table_view::TableView::new(&side, &keys);
        assert_eq!(kept.interest_keys().collect::<Vec<_>>(), ["a/c", "a/d"]);
    }
}

/// The end of a plain Interest leaves its peer told of the end of each subscriber no Interest that stands
/// asks for, as it may hold any of them. The CONTROLS are a subscriber while the Interest stands, one on a key
/// it does not meet, and the end of an aggregated one, which tells none itself. Turned red by an end that
/// leaves nothing of what it told.
#[cfg(wz_owes_interest)]
#[test]
fn a_plain_interest_that_ended_leaves_each_subscriber_its_end() {
    use crate::interest_build::{build_interest_kinds_with_aggregate, InterestKinds};
    use crate::pubsub::{Itself, KeptTold, OnLinkInterest, SubscriberPeer};
    use crate::wire_id::EntityId;
    use sce_forge_runtime::codec::SceCursor;
    let keys = crate::bounded::InlineKeys;
    for aggregate in [true, false] {
        let mut tables = of_build::<Sinks>();
        let mut side: SubscriberPeer = SubscriberPeer::default();
        let mut peer = crate::table_view::TableViewMut::new(&mut side, &keys);
        let asks = |id| {
            build_interest_kinds_with_aggregate(
                id,
                InterestKinds::SUBSCRIBERS,
                true,
                true,
                aggregate,
                0,
                Some("a/b"),
            )
            .expect("a literal key builds")
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec()
        };
        let ends = crate::interest_build::build_interest_final(1)
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let itself = |aggregated, plain| if aggregate { aggregated } else { plain };
        for (wire, asked, unasked) in [
            (asks(1), Itself::Asked, Itself::No),
            (ends, Itself::Ended, Itself::Ended),
            (asks(2), Itself::Asked, Itself::Ended),
        ] {
            let view = wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&wire))
                .expect("it decodes");
            peer.take_link_interest(
                &mut *tables,
                &view,
                0,
                true,
                OnLinkInterest::new(&mut |_, _| KeptTold {
                    whole: true,
                    ..KeptTold::default()
                }),
                (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
            );
            let of = |peer: &mut crate::table_view::TableViewMut<'_, SubscriberPeer>, key| {
                peer.itself(EntityId::MAX, key)
            };
            assert_eq!(of(&mut peer, "a/*"), itself(Itself::No, asked));
            assert_eq!(of(&mut peer, "b"), itself(Itself::No, unasked));
        }
    }
}

/// A peer whose aggregated FUTURE Interest found no row is answered under its key whatever stands, by
/// an id of its own, each such one by another, and told no subscriber beside: its asker reads the
/// answer by its own key alone. One whose plain Interest found none is told every subscriber that
/// comes or goes from then on, until its link is lost, whose next peer is told what it asks for.
/// Either is said to have asked past the rows until then. The CONTROLs are the Interests a row holds,
/// and a CURRENT one alone past them, which nothing is to follow. Turned red by a side that counts the
/// Interest it kept nothing of and tells no more of it, by an answer by subscriber or under an id told
/// before, by one that tells every subscriber for an Interest answered under its key, and by one that
/// tells the next peer of its place every subscriber.
#[cfg(all(
    feature = "alloc",
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare"
))]
#[test]
fn a_peer_with_an_interest_no_row_holds_is_told_every_subscriber() {
    let keys = crate::bounded::InlineKeys;
    use crate::interest_build::InterestKinds;
    use crate::pubsub::{AggregateBy, SubscriberPeer};
    use sce_forge_runtime::codec::SceCursor;
    let mut tables = of_build::<Sinks>();
    let mut peer: SubscriberPeer = SubscriberPeer::default();
    // What the Interest's declarations are told by, and whether it is an id no answer before it had.
    let mut ids = Vec::new();
    let mut ask = |peer: &mut SubscriberPeer, id: u64, future: bool, aggregate: bool| {
        let wire = lent_interest(
            id,
            InterestKinds::SUBSCRIBERS,
            (true, future, aggregate),
            &std::format!("a/{id}"),
        );
        let view = wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&wire))
            .expect("it decodes");
        let mut answered = None;
        peer.take_link_interest(
            &keys,
            &mut *tables,
            &view,
            0,
            true,
            crate::pubsub::OnLinkInterest::new(&mut |_, read| {
                assert_eq!(read.aggregate, aggregate);
                let own = read.by.id();
                answered = Some(match read.by {
                    AggregateBy::Current => "current",
                    _ if ids.contains(&own) => "an id told before",
                    AggregateBy::Kept(_) => "kept",
                    AggregateBy::Open(_) => "open",
                    AggregateBy::Ended(_) => "ended",
                });
                ids.push(own);
                crate::pubsub::KeptTold::default()
            }),
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
        answered.expect("a CURRENT Interest is answered")
    };
    let told = |peer: &mut SubscriberPeer| {
        let itself = peer.tells_itself(&keys, EntityId::MAX, "b/x");
        let none = of_build::<Sinks>();
        let declared = subscriber_moved(peer, &none, ("b/x", true), &mut |_, _, _| true);
        assert_eq!(
            itself, declared,
            "what it is told is what it is held to hold"
        );
        declared
    };
    // Stated, as a table that grows holds what no quota bounds.
    let bound = crate::caps::INLINE_SUB_INTERESTS;
    peer.limit_interests_to(
        crate::limits::MaxInboundSubInterestsHeld::select(crate::limit_binding::Quota::at_most(
            bound,
        ))
        .expect("the build admits what a fixed table holds"),
    );
    let bound = u64::try_from(bound).unwrap();
    for id in 0..bound {
        assert_eq!(ask(&mut peer, id, true, true), "kept", "CONTROL: {id}");
    }
    assert_eq!(ask(&mut peer, bound, false, true), "current", "CONTROL");
    assert!(!told(&mut peer), "CONTROL: asked by none, every one kept");
    let past_rows = |peer: &SubscriberPeer| peer.interests_past_rows();
    assert!(!past_rows(&peer), "CONTROL");
    for past in 1..=2 {
        assert_eq!(ask(&mut peer, bound + past, true, true), "open", "{past}");
    }
    assert!(past_rows(&peer), "asked past the rows");
    assert!(!told(&mut peer), "each is answered under its own key");
    assert_eq!(ask(&mut peer, bound + 3, true, false), "current");
    assert!(told(&mut peer), "told every subscriber");
    peer.forget_interests(&keys);
    assert!(!told(&mut peer), "the next peer of the place asked nothing");
    assert!(!past_rows(&peer), "nor past its rows");
}

/// A declaration that comes or goes is held against the key of each aggregated Interest its peer is
/// still to be told something of, and of no other: a thousand publishers ask, and the first of a
/// hundred subscribers on every key is held against each of theirs, the others against none; the end
/// of one that others stand beside is held against each and told to none, and the end of the last is
/// told to each. The CONTROL is a peer told nothing yet. Turned red by a walk that matches the key of
/// an Interest whose peer holds its declaration already.
#[cfg(all(
    feature = "alloc",
    not(feature = "bounded-heapless"),
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "declare-undeclare",
    feature = "keyexpr-wildcard-double"
))]
#[test]
fn a_declaration_is_held_against_the_interests_it_may_tell_alone() {
    use crate::pubsub::{SubInterestAsk, SubscriberPeer, MATCHED};
    const PUBLISHERS: usize = if crate::caps::MAX_INBOUND_SUB_INTERESTS < 1000 {
        crate::caps::MAX_INBOUND_SUB_INTERESTS
    } else {
        1000
    };
    const SUBSCRIBERS: usize = if crate::caps::MAX_SUBSCRIPTIONS < 100 {
        crate::caps::MAX_SUBSCRIPTIONS
    } else {
        100
    };
    let keys = crate::bounded::InlineKeys;
    let mut tables = of_build::<Sinks>();
    let mut peer: SubscriberPeer = SubscriberPeer::default();
    for id in 0..PUBLISHERS {
        peer.answer_subscriber_interest(
            &keys,
            &mut *tables,
            SubInterestAsk {
                interest_id: id as u64,
                pattern: Some(&std::format!("fleet/{id}")),
                aggregate: true,
                current: false,
                future: true,
            },
            &crate::declare_reply_sink::Unanswered,
        );
    }
    let mut declared = Vec::new();
    for at in 0..SUBSCRIBERS {
        MATCHED.set(0);
        let mut told = 0;
        subscriber_moved(&mut peer, &tables, ("fleet/**", true), &mut |_, _, _| {
            told += 1;
            true
        });
        let each = if at == 0 { PUBLISHERS } else { 0 };
        assert_eq!((MATCHED.get(), told), (each, each), "subscriber {at}");
        declared.push(
            tables
                .declare_subscriber(
                    "fleet/**",
                    Locality::Any,
                    KeyForm::default(),
                    Counted::default(),
                )
                .unwrap()
                .handle,
        );
    }
    let last = declared.len() - 1;
    for (at, handle) in declared.into_iter().enumerate() {
        assert!(tables.undeclare_subscriber(handle).is_some());
        MATCHED.set(0);
        let mut told = 0;
        subscriber_moved(&mut peer, &tables, ("fleet/**", false), &mut |_, _, _| {
            told += 1;
            true
        });
        let ended = if at == last { PUBLISHERS } else { 0 };
        assert_eq!(
            (MATCHED.get(), told),
            (PUBLISHERS, ended),
            "the end of subscriber {at}"
        );
    }
}

/// Tables told to keep no peer's Interest (the `interest-future` policy off) answer a subscriber
/// Interest as zenoh-pico's multicast answer does: an AGGREGATE one by one declaration for each
/// subscription it reaches and its Final, with no row kept and no entity id taken, and a FUTURE one
/// with nothing told of a subscription declared later. The CONTROL is the same Interests on tables
/// told to keep them: one aggregate declaration, a kept row, and the later subscription told.
/// Turned red by tables that keep a row whatever they were told, or keep none when told to.
#[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
#[test]
fn tables_told_to_keep_no_interest_answer_one_by_subscription() {
    let keys = crate::bounded::InlineKeys;
    use crate::pubsub::{SubInterestAsk, SubscriberPeer};
    let written = crate::declare_reply_sink::Recorder::default();
    for keeps in [false, true] {
        let mut tables = of_build::<Sinks>();
        tables.keep_interests(keeps);
        for key in ["a/b", "a/c"] {
            tables
                .declare_subscriber(key, Locality::Any, KeyForm::default(), Counted::default())
                .unwrap();
        }
        let mut peer: SubscriberPeer = SubscriberPeer::default();
        let before = tables.next_entity_id();
        let told = peer.answer_subscriber_interest(
            &keys,
            &mut *tables,
            SubInterestAsk {
                interest_id: 7,
                pattern: Some("a/*"),
                aggregate: true,
                current: true,
                future: true,
            },
            &written,
        );
        let lines = written.take();
        let declared = |aggregated: bool| {
            lines
                .iter()
                .filter(|line| line.starts_with("decl ") && line.ends_with(" a/* 7") == aggregated)
                .count()
        };
        let (concrete, aggregate) = (declared(false), declared(true));
        assert_eq!(
            lines.last().map(|line| line.as_str()),
            Some("final 7"),
            "keeps {keeps}: the answer ends with its Final"
        );
        let later = tables
            .declare_subscriber("a/d", Locality::Any, KeyForm::default(), Counted::default())
            .unwrap();
        peer.reconcile(&keys, &*tables, &written);
        let pushed = written.take();
        if keeps {
            assert_eq!(
                (told, concrete, aggregate),
                (1, 0, 1),
                "CONTROL: one aggregate"
            );
            assert_eq!(
                peer.interest_count(&keys,),
                1,
                "CONTROL: the Interest's row is kept"
            );
            assert_ne!(
                tables.next_entity_id(),
                before,
                "CONTROL: the row took an id"
            );
            assert!(
                !pushed.is_empty(),
                "CONTROL: the later subscription is told"
            );
        } else {
            assert_eq!(
                (told, concrete, aggregate),
                (2, 2, 0),
                "one by subscription"
            );
            assert_eq!(
                peer.interest_count(&keys,),
                0,
                "nothing of the Interest is kept"
            );
            assert_eq!(
                tables.next_entity_id().map(|id| id.saturating_sub(1)),
                Some(later.id),
                "no id was taken but the later subscription's"
            );
            assert!(
                pushed.is_empty(),
                "a later subscription is told no Interest"
            );
        }
    }
}

/// The table set's queryables are matched by the functions the queryable registry's are: a remote
/// query reaches the queryables that answer peers, in declaration order; an `AllComplete` query
/// only the complete one; a session-local one only those that answer the session; and the
/// session-local half of a querier's verdict reads the same rows.
#[test]
fn a_query_reaches_the_table_sets_queryables_by_the_registrys_rule() {
    use crate::query::LocalQueryables;
    use crate::query_mode::QueryTarget;
    let mut tables = of_build::<Calls>();
    for (key, origin, complete, callback) in [
        ("q/a", Locality::Any, false, 1),
        ("q/a", Locality::Remote, true, 2),
        ("q/a", Locality::SessionLocal, true, 3),
        ("other", Locality::Any, true, 4),
    ] {
        tables
            .declare_queryable(key, origin, complete, KeyForm::default(), callback)
            .unwrap();
    }
    let fire = |tables: &mut Tables, remote: bool, target: Option<QueryTarget>| {
        let mut asked = Vec::new();
        let fired = tables.queryables_lent().fire_matching_queryables(
            "q/a",
            crate::pubsub::HeardFrom::remote_through(
                remote,
                crate::link_restriction::FaceLink::UNNAMED,
            ),
            target,
            |_, callback: RowAccess<'_, u32>| asked.push(*callback.row()),
        );
        assert_eq!(fired, asked.len());
        asked
    };
    assert_eq!(fire(&mut tables, true, None), [1, 2]);
    assert_eq!(fire(&mut tables, true, Some(QueryTarget::AllComplete)), [2]);
    assert_eq!(fire(&mut tables, false, None), [1, 3]);
    #[cfg(feature = "storage-profile")]
    {
        assert!(tables.queryables().has_local_queryable("q/a", false));
        assert!(!tables.queryables().has_local_queryable("elsewhere", false));
    }
}

/// The table set's liveliness subscribers are told a peer's tokens by the registry's rule: a live
/// token reaches every subscriber on a key it intersects, a historical one only those that asked
/// for history; a subscriber is found by its Interest's id. A subscriber's row of the one table,
/// on the token's key, is told nothing. Turned red
/// by the liveliness subscribers' walk handing a subscriber's row (`fire_matching`'s kind check).
#[test]
fn a_token_reaches_the_table_sets_liveliness_subscribers_by_the_registrys_rule() {
    use crate::declare::liveliness_subscriber::LocalLivelinessSubscribers;
    let mut tables = of_build::<Calls>();
    // A subscriber's row of the same table, on the same key, is passed by every token.
    subscribe(&mut tables, "l/a", Locality::Any, 7);
    tables
        .declare_liveliness_subscriber("l/a", false, KeyForm::default(), 1)
        .unwrap();
    let history = tables
        .declare_liveliness_subscriber("l/a", true, KeyForm::default(), 2)
        .unwrap();
    tables
        .declare_liveliness_subscriber("other", true, KeyForm::default(), 3)
        .unwrap();
    let tell = |tables: &mut Tables, historical: bool| {
        let mut told = Vec::new();
        let fired = tables.liveliness_lent().fire_matching(
            "l/a",
            historical,
            |_| true,
            |_, row: RowAccess<'_, u32>| told.push(*row.row()),
        );
        assert_eq!(fired, told.len());
        told
    };
    assert_eq!(tell(&mut tables, false), [1, 2]);
    assert_eq!(tell(&mut tables, true), [2]);
    let id = u64::from(
        tables
            .liveliness_subscribers()
            .get(history.handle)
            .unwrap()
            .id(),
    );
    assert_eq!(tables.liveliness_subscribers().pattern_of(id), Some("l/a"));
    assert_eq!(
        tables
            .liveliness_lent()
            .row_of(id)
            .map(|(handle, _)| handle),
        Some(history.handle)
    );
}

/// A filter that asks the peers nothing holds no Interest and spends no id, and is judged on its
/// own key; a listener on it reads that key, and goes with it. Turned red by a filter that still
/// holds an Interest, or a listener that finds no key without one.
#[test]
fn a_filter_that_asks_nothing_is_judged_on_its_own_key() {
    let mut tables = of_build::<Calls>();
    let before = tables.next_entity_id();
    let quiet = tables
        .declare_write_filter_as(Plane::Subscribers, "q", false, None, None)
        .unwrap();
    assert_eq!(quiet.interest, None);
    assert_eq!(held_interests(&tables), 0, "no Interest held");
    assert_eq!(tables.next_entity_id(), before, "no id spent");
    let row = tables.write_filters().get(quiet.handle).unwrap();
    assert_eq!((tables.filter_interest(row), row.key()), (None, "q"));
    let peers = Peers::default();
    peers.declares.set(true);
    assert_eq!(tables.write_filter_open(quiet.handle, &peers), Some(true));
    let listener = tables.declare_matching_listener(quiet.handle, 4).unwrap();
    let mut cursor = 0;
    assert_eq!(
        tables.next_matching_change(&mut cursor, &peers),
        Some((quiet.handle, true)),
        "the filter is read on its own key for its listener"
    );
    let mut gone = Vec::new();
    let unwatched = tables
        .undeclare_write_filter(quiet.handle, |handle, _| gone.push(handle))
        .unwrap();
    assert_eq!(unwatched.interest_final, None);
    assert_eq!(gone, [listener]);
}

/// A write filter asks the session's groups by the id its Interest spent, and a filter that asks
/// nothing asks no group. Turned red by `WriteFilterRow::group_ask_id` answering for a filter that
/// spent no id, or with another id than its Interest's.
#[test]
fn a_filter_asks_the_groups_by_the_id_its_interest_spent() {
    let mut tables = of_build::<Calls>();
    let asking = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap();
    let spent = asked_id(&tables, asking.interest.expect("the filter asks"));
    let quiet = tables
        .declare_write_filter_as(Plane::Subscribers, "q", false, None, None)
        .unwrap();
    let rows = tables.write_filters();
    assert_eq!(rows.get(asking.handle).unwrap().group_ask_id(), Some(spent));
    assert_eq!(rows.get(quiet.handle).unwrap().group_ask_id(), None);
}

/// A matching listener's own filter asks the session's links but no group, though it spent an id.
/// Turned red by `WriteFilterRow::group_ask_id` answering for a listener's filter.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_key_listeners_own_filter_asks_no_group() {
    let mut tables = of_build::<Calls>();
    let listener = tables
        .declare_matching(
            MatchingOn::Key {
                plane: Plane::Subscribers,
                key: "m",
                count_local: true,
                peers: true,
            },
            6,
            &mut None,
        )
        .unwrap();
    assert!(listener.interest.is_some(), "it spent an id for its links");
    let own = tables
        .matching_listeners()
        .get(listener.handle)
        .unwrap()
        .filter();
    let row = tables.write_filters().get(own).unwrap();
    assert_eq!(row.group_ask_id(), None);
}

/// A filter's key goes on the wire named by the declaration its row holds, and whole for a row
/// that holds none. Turned red by `SessionTables::filter_wire_of` reading another declaration than
/// the row's, or naming the key by one it does not hold.
#[test]
fn a_filters_key_goes_on_the_wire_by_the_declaration_its_row_holds() {
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/pub").unwrap();
    let named = tables
        .declare_write_filter_as(
            Plane::Subscribers,
            "demo/pub",
            false,
            Some(false),
            Some(OwnDeclaration::held(declared.handle)),
        )
        .unwrap();
    let whole = tables
        .declare_write_filter(Plane::Subscribers, "demo/pub", false)
        .unwrap();
    let rows = tables.write_filters();
    assert_eq!(
        tables.filter_wire_of(rows.get(named.handle).unwrap()),
        WireForm {
            mapping: declared.id,
            suffix: "",
        }
    );
    assert_eq!(
        tables.filter_wire_of(rows.get(whole.handle).unwrap()),
        WireForm {
            mapping: 0,
            suffix: "demo/pub",
        }
    );
}

/// A write filter's row holds the declaration its entity's key is named by from its declaration to
/// its undeclaration, which lets the row's hold go and answers the declaration gone when the row
/// held it last; a count with no room refuses the filter, keeping nothing and opening no Interest.
/// Turned red by a row that takes no hold, an undeclaration that keeps it (`end_filter` answering
/// no hold), or a filter kept past a full count.
#[test]
fn a_write_filter_holds_its_keys_declaration_until_it_goes() {
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/pub").unwrap();
    let holds = |tables: &Tables| {
        tables
            .keyexprs()
            .declared(declared.handle)
            .map(|row| row.holds())
    };
    let filter = tables
        .declare_write_filter_as(
            Plane::Subscribers,
            "demo/pub",
            false,
            None,
            Some(OwnDeclaration::held(declared.handle)),
        )
        .unwrap();
    assert_eq!(holds(&tables), Some(2), "the declarer's and the row's");
    assert_eq!(
        tables.write_filters().get(filter.handle).unwrap().own(),
        Some(declared.handle)
    );
    assert_eq!(
        tables.undeclare_keyexpr(declared.handle),
        None,
        "the row still holds it"
    );
    let unwatched = tables
        .undeclare_write_filter(filter.handle, |_, _| {})
        .unwrap();
    assert_eq!(
        unwatched.keyexpr.map(|gone| gone.id),
        Some(declared.id),
        "the row's was the last hold"
    );
    assert_eq!(holds(&tables), None, "gone with its last holder");

    let full = tables.declare_keyexpr("demo/full").unwrap();
    while tables.retain_keyexpr(full.handle) {}
    let interests = held_interests(&tables);
    assert!(matches!(
        tables.declare_write_filter_as(
            Plane::Subscribers,
            "demo/full",
            false,
            Some(false),
            Some(OwnDeclaration::held(full.handle)),
        ),
        Err(RegisterError::KeyexprHoldsFull)
    ));
    assert_eq!(held_interests(&tables), interests, "no Interest was opened");
    assert_eq!(
        tables
            .keyexprs()
            .declared(full.handle)
            .map(|row| row.holds()),
        Some(KeyexprHolds::MAX),
        "CONTROL: the count is full"
    );
}

/// A write filter's row takes over the hold its caller hands of the declaration its key is named
/// by: held once, by the row, until the filter goes; a full count that holds the handed hold
/// already does not refuse it; and a refused filter leaves the hold with the caller.
///
/// # Control
///
/// `declare_filter` holding the handed declaration once more reds the first count (two) and the
/// last retraction; `admit_key` refusing a handed full count reds the full filter; a
/// refusal that takes the hold reds the last `undeclare_keyexpr`.
#[test]
fn a_write_filters_row_takes_over_the_hold_its_caller_hands() {
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        publishers: 1,
        ..rows()
    });
    let holds = |tables: &Tables, handle| tables.keyexprs().declared(handle).map(|row| row.holds());
    // The caller's hold is the declaration's one count; it hands it to the filter's row.
    let own = tables.declare_keyexpr("demo/pub").unwrap();
    let filter = tables
        .declare_write_filter_as(
            Plane::Subscribers,
            "demo/pub",
            false,
            Some(false),
            Some(OwnDeclaration::handed(own)),
        )
        .unwrap();
    assert_eq!(holds(&tables, own.handle), Some(1), "the row's hold alone");
    assert_eq!(
        tables.write_filters().get(filter.handle).unwrap().own(),
        Some(own.handle)
    );
    let unwatched = tables
        .undeclare_write_filter(filter.handle, |_, _| {})
        .unwrap();
    assert_eq!(
        unwatched.keyexpr.map(|gone| gone.id),
        Some(own.id),
        "the row's hold was the last"
    );

    // A full count with the handed hold among its holders is not refused, and takes none more.
    let full = tables.declare_keyexpr("demo/full").unwrap();
    while tables.retain_keyexpr(full.handle) {}
    let filter = tables
        .declare_write_filter_as(
            Plane::Subscribers,
            "demo/full",
            false,
            None,
            Some(OwnDeclaration::handed(full)),
        )
        .expect("the handed hold is counted already");
    assert_eq!(holds(&tables, full.handle), Some(KeyexprHolds::MAX));
    assert!(tables.undeclare_filter_alone(filter.handle).is_some());

    // Refused for want of room: the caller keeps the hold it handed.
    let kept = tables.declare_keyexpr("demo/kept").unwrap();
    assert!(tables
        .declare_write_filter_as(Plane::Subscribers, "demo/x", false, None, None)
        .is_ok());
    assert!(matches!(
        tables.declare_write_filter_as(
            Plane::Subscribers,
            "demo/kept",
            false,
            None,
            Some(OwnDeclaration::handed(kept)),
        ),
        Err(RegisterError::TableFull)
    ));
    assert_eq!(
        tables.undeclare_keyexpr(kept.handle),
        Some(kept.id),
        "the caller's hold is the one left"
    );
}

/// A listener declared on a key opens an Interest of its own on the key whole, apart from a filter
/// on the same key and kind, and its undeclaration hands back that Interest's Final; it is told
/// its changes as one on a filter is, the session's own subscriber's where the build carries them
/// (`carries-local-subscriber`). Turned red by a listener that takes the filter's Interest, or
/// keeps its own open once it is gone.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_listener_on_a_key_opens_an_interest_of_its_own() {
    let carried = cfg!(feature = "carries-local-subscriber");
    let mut tables = of_build::<Calls>();
    let alone = tables
        .declare_matching(
            MatchingOn::Key {
                plane: Plane::Subscribers,
                key: "m",
                count_local: true,
                peers: true,
            },
            6,
            &mut None,
        )
        .unwrap();
    let opened = alone.interest.expect("a new Interest");
    let asked = asked_id(&tables, opened);
    let listener = tables.matching_listeners().get(alone.handle).unwrap();
    assert!(listener.owns_filter());
    let own = listener.filter();
    assert_eq!(
        opened, own,
        "the listener's own filter holds the Interest it opened"
    );
    let interest = tables
        .filter_interest(tables.write_filters().get(own).unwrap())
        .unwrap();
    assert_eq!(interest.id, asked);
    assert_eq!(
        (interest.mapping_id, interest.suffix, interest.aggregate),
        (0, Some("m"), false)
    );
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "m", false)
        .unwrap();
    let filters = filter
        .interest
        .expect("the filter asks apart from the listener");
    let filters_id = asked_id(&tables, filters);
    assert_ne!(filters_id, asked);
    assert_eq!(held_interests(&tables), 2);
    let sub = subscribe(&mut tables, "m", Locality::Any, 1);
    let mut cursor = 0;
    assert_eq!(
        tables.next_matching_change(&mut cursor, &NoPeers),
        carried.then_some((own, true)),
        "the listener's own filter is read; the entity's, with no listener, is not"
    );
    let _ = tables.undeclare_subscriber(sub.handle);
    let first = tables.undeclare_matching_listener(alone.handle).unwrap();
    assert_eq!(
        first.interest_final,
        Some(asked),
        "its own filter and Interest end with it"
    );
    assert!(first.taken.is_some());
    assert!(tables.write_filters().get(own).is_none());
    assert_eq!(held_interests(&tables), 1, "the entity's filter's stands");
    assert_eq!(
        tables
            .undeclare_write_filter(filter.handle, |_, _| {})
            .unwrap()
            .interest_final,
        Some(filters_id)
    );
    assert_eq!(held_interests(&tables), 0);
}

/// A publisher's filter is an entity's and the filter a listener on a key owns is not, though both
/// ask an Interest. Turned red by a listener's filter read as a publisher's or a publisher's read
/// as a listener's.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_listeners_own_filter_is_no_entitys() {
    let mut tables = of_build::<Calls>();
    let listener = tables
        .declare_matching(
            MatchingOn::Key {
                plane: Plane::Subscribers,
                key: "m",
                count_local: true,
                peers: true,
            },
            6,
            &mut None,
        )
        .unwrap();
    let own = tables
        .matching_listeners()
        .get(listener.handle)
        .unwrap()
        .filter();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "m", false)
        .unwrap();
    let listeners = tables.write_filters().get(own).unwrap();
    assert!(listeners.asks_peers());
    assert!(!listeners.is_entitys());
    let publishers = tables.write_filters().get(filter.handle).unwrap();
    assert!(publishers.is_entitys());
}

/// A listener on a key counts the peers by the rule of a matching status
/// (`PeerDeclarations::matching_declares`) and an entity's filter on the same key by where its
/// writes go (`PeerDeclarations::declares`), each keeping its own answer while the peers' tables
/// stand. Turned red by `SessionTables::write_filter_row_open` asking `declares` for a listener's
/// filter, or `matching_declares` for an entity's.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_listener_on_a_key_counts_the_peers_by_the_matching_rule() {
    let queryables = Plane::Queryables {
        complete_required: false,
    };
    let mut tables = of_build::<Calls>();
    let listener = tables
        .declare_matching(
            MatchingOn::Key {
                plane: queryables,
                key: "m",
                count_local: false,
                peers: true,
            },
            6,
            &mut None,
        )
        .unwrap();
    let own = tables
        .matching_listeners()
        .get(listener.handle)
        .unwrap()
        .filter();
    let entity = tables
        .declare_write_filter(queryables, "m", false)
        .unwrap()
        .handle;
    // A peer's queryable the get reaches and the status does not count.
    let peers = Peers::default();
    peers.declares.set(true);
    peers.on_key.set(Some(false));
    assert_eq!(tables.write_filter_open(own, &peers), Some(false));
    assert_eq!(tables.write_filter_open(entity, &peers), Some(true));
    // Each row keeps the answer it was given until the peers' tables move.
    peers.on_key.set(Some(true));
    peers.declares.set(false);
    assert_eq!(tables.write_filter_open(own, &peers), Some(false));
    assert_eq!(tables.write_filter_open(entity, &peers), Some(true));
    peers.written.set(1);
    assert_eq!(tables.write_filter_open(own, &peers), Some(true));
    assert_eq!(tables.write_filter_open(entity, &peers), Some(false));
}

/// A matching listener declared on a key judges through a filter of its own, held to the key
/// listeners' rows and not to the publishers' bound, and gone with the listener; one past those
/// rows is refused with its callback, nothing opened. Turned red by a listener's filter counted as
/// a publisher's, one taken past the key listeners' rows, or one left behind by its listener.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_key_listeners_filter_is_held_to_the_key_listeners_rows() {
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        publishers: 1,
        key_listeners: 1,
        ..rows()
    });
    assert!(tables
        .declare_write_filter(Plane::Subscribers, "p", false)
        .is_ok());
    let listener = tables
        .declare_matching(
            MatchingOn::Key {
                plane: Plane::Subscribers,
                key: "m",
                count_local: false,
                peers: true,
            },
            1,
            &mut None,
        )
        .expect("the publishers' bound does not hold a listener's filter");
    let mut left = None;
    let refused = tables
        .declare_matching(
            MatchingOn::Key {
                plane: Plane::Subscribers,
                key: "n",
                count_local: false,
                peers: true,
            },
            2,
            &mut left,
        )
        .unwrap_err();
    assert_eq!(
        (refused, left.map(handed)),
        (RegisterError::TableFull, Some(2))
    );
    assert_eq!(
        held_interests(&tables),
        2,
        "the refused listener opened nothing"
    );
    let _ = tables.undeclare_matching_listener(listener.handle);
    assert_eq!(tables.write_filters().len(), 1, "its filter went with it");
    assert!(
        tables
            .declare_matching(
                MatchingOn::Key {
                    plane: Plane::Subscribers,
                    key: "n",
                    count_local: false,
                    peers: true,
                },
                3,
                &mut None,
            )
            .is_ok(),
        "the row it gave back takes the next"
    );
}

/// A matching listener declared on a key for the session's own entities alone asks the peers
/// nothing and counts none of their declarations: with `count_local` it matches the session's own
/// subscriber while it stands, whatever its origin, and without it nothing. It is held to the key listeners' rows, as
/// one that counts the peers is. Turned red by a local listener's filter that reads the peers,
/// holds an Interest, counts its own without `count_local`, or is bound apart from the others.
/// A build that carries the session's own delivery to its subscribers counts them
/// (`carries-local-subscriber`); the one that does not is the next test's.
#[cfg(all(
    feature = "key-matching-listener",
    feature = "carries-local-subscriber"
))]
#[test]
fn a_local_key_listener_counts_the_sessions_own_entities_alone() {
    let mut tables = of_build::<Calls>();
    let peers = Peers::default();
    peers.declares.set(true);
    let local = tables
        .declare_matching(
            MatchingOn::Key {
                plane: Plane::Subscribers,
                key: "k",
                count_local: true,
                peers: false,
            },
            1,
            &mut None,
        )
        .unwrap();
    let blind = tables
        .declare_matching(
            MatchingOn::Key {
                plane: Plane::Subscribers,
                key: "k",
                count_local: false,
                peers: false,
            },
            2,
            &mut None,
        )
        .unwrap();
    assert!(local.interest.is_none() && blind.interest.is_none());
    assert_eq!(held_interests(&tables), 0, "neither asks the peers");
    let filter_of =
        |tables: &Tables, handle| tables.matching_listeners().get(handle).unwrap().filter();
    let (local_filter, blind_filter) = (
        filter_of(&tables, local.handle),
        filter_of(&tables, blind.handle),
    );
    let mut cursor = 0;
    assert_eq!(
        tables.next_matching_change(&mut cursor, &peers),
        None,
        "a peer's declaration counts for neither"
    );
    assert_eq!(peers.asked.get(), 0, "neither reads the peers");
    let sub = subscribe(&mut tables, "k", Locality::Any, 1);
    let mut cursor = 0;
    assert_eq!(
        tables.next_matching_change(&mut cursor, &peers),
        Some((local_filter, true))
    );
    assert_eq!(tables.next_matching_change(&mut cursor, &peers), None);
    assert!(!tables.write_filters().get(blind_filter).unwrap().matching());
    let _ = tables.undeclare_subscriber(sub.handle);
    let mut cursor = 0;
    assert_eq!(
        tables.next_matching_change(&mut cursor, &peers),
        Some((local_filter, false))
    );
    // A subscriber of the session's own that hears only the peers counts all the same, as
    // zenoh's status counts each of its own whatever its origin; it hears no put of the session.
    let remote_only = subscribe(&mut tables, "k", Locality::Remote, 2);
    assert!(!tables.local_declares(Plane::Subscribers, "k"));
    assert!(tables.local_matches(Plane::Subscribers, "k"));
    let mut cursor = 0;
    assert_eq!(
        tables.next_matching_change(&mut cursor, &peers),
        Some((local_filter, true))
    );
    let _ = tables.undeclare_subscriber(remote_only.handle);

    let mut bound = of_build::<Calls>();
    bound.limit_to(&TableRows {
        key_listeners: 1,
        ..rows()
    });
    assert!(bound
        .declare_matching(
            MatchingOn::Key {
                plane: Plane::Subscribers,
                key: "m",
                count_local: true,
                peers: false,
            },
            3,
            &mut None,
        )
        .is_ok());
    assert_eq!(
        bound
            .declare_matching(
                MatchingOn::Key {
                    plane: Plane::Subscribers,
                    key: "n",
                    count_local: true,
                    peers: true,
                },
                4,
                &mut None,
            )
            .unwrap_err(),
        RegisterError::TableFull,
        "a local listener's filter is held to the key listeners' rows"
    );
}

/// A build that does not carry the session's own delivery to its subscribers
/// (`carries-local-subscriber`) counts none of them for a key listener that asks to: nothing the
/// session sends reaches them, as zenoh-pico's write filter counts none of its own without
/// the feature (`vendor/zenoh-pico/src/net/filtering.c` @ `#if Z_FEATURE_LOCAL_SUBSCRIBER == 1`).
/// The session's subscriber stands and matches the key, so the silence is the build's. Turned red
/// by a `CountsOwn` that keeps what was asked where nothing is carried.
#[cfg(all(
    feature = "key-matching-listener",
    not(feature = "carries-local-subscriber")
))]
#[test]
fn a_local_key_listener_counts_none_of_its_own_where_the_build_carries_no_own_delivery() {
    let mut tables = of_build::<Calls>();
    let local = tables
        .declare_matching(
            MatchingOn::Key {
                plane: Plane::Subscribers,
                key: "k",
                count_local: true,
                peers: false,
            },
            1,
            &mut None,
        )
        .unwrap();
    let filter = tables
        .matching_listeners()
        .get(local.handle)
        .unwrap()
        .filter();
    assert!(
        !tables.write_filters().get(filter).unwrap().count_local(),
        "what it asked is not kept"
    );
    let sub = subscribe(&mut tables, "k", Locality::Any, 1);
    assert!(
        tables.local_matches(Plane::Subscribers, "k"),
        "CONTROL: the session's own subscriber matches the key"
    );
    let mut cursor = 0;
    assert_eq!(
        tables.next_matching_change(&mut cursor, &NoPeers),
        None,
        "the listener is told nothing of it"
    );
    assert!(!tables.write_filters().get(filter).unwrap().matching());
    let _ = tables.undeclare_subscriber(sub.handle);
}

/// The session's own entities are counted on the plane of their kind alone: a queryable on a key
/// meets no subscriber plane's ask and a subscriber no queryable plane's, an incomplete queryable
/// meets no ask that wants a complete one, and one that answers only the peers meets no ask for
/// what the session itself sends, while the status, which counts every origin, meets it. Turned
/// red by the scan's kind test of either plane (`samples`, `queries` in `own_reach`), its
/// `complete_required` read, or its `local_only` origin test dropped or always on.
#[test]
fn own_entities_reach_a_key_on_the_plane_of_their_kind_alone() {
    let mut tables = of_build::<Calls>();
    let any = Plane::Queryables {
        complete_required: false,
    };
    let complete = Plane::Queryables {
        complete_required: true,
    };
    let _sub = subscribe(&mut tables, "k", Locality::Any, 1);
    let _incomplete = tables
        .declare_queryable("q", Locality::Any, false, KeyForm::default(), 2)
        .unwrap();
    let _remote = tables
        .declare_queryable("r", Locality::Remote, true, KeyForm::default(), 3)
        .unwrap();
    assert!(
        tables.local_declares(Plane::Subscribers, "k"),
        "CONTROL: the subscriber meets its own plane"
    );
    assert!(
        tables.local_declares(any, "q"),
        "CONTROL: the queryable meets its own plane"
    );
    assert!(
        !tables.local_declares(Plane::Subscribers, "q"),
        "a queryable meets no subscriber plane's ask"
    );
    assert!(
        !tables.local_declares(any, "k"),
        "a subscriber meets no queryable plane's ask"
    );
    assert!(
        !tables.local_declares(complete, "q"),
        "an incomplete queryable meets no ask for a complete one"
    );
    assert!(
        !tables.local_declares(any, "r"),
        "a queryable that answers only the peers hears nothing the session sends"
    );
    #[cfg(feature = "key-matching-listener")]
    {
        assert!(
            tables.local_matches(complete, "r"),
            "the status counts a queryable whatever its origin"
        );
        assert!(!tables.local_matches(Plane::Subscribers, "q"));
        assert!(!tables.local_matches(any, "k"));
        assert!(!tables.local_matches(complete, "q"));
    }
}

/// An Interest names its filter's key by the declaration the filter's row holds, with the rest of
/// the key past it, and whole where the row holds none or one the key does not start with; it asks
/// for aggregated answers where its filter was declared to. Turned red by a name read of another
/// declaration than the row's, or an `aggregate` the row does not keep
/// (`SessionTables::filter_interest`).
#[test]
fn an_interest_names_its_key_by_the_declaration_its_row_holds() {
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("a/b").unwrap();
    let mut named = |key: &str, aggregate, own: Option<KeyexprHandle>| {
        let filter = tables
            .declare_write_filter_as(
                Plane::Subscribers,
                key,
                false,
                Some(aggregate),
                own.map(OwnDeclaration::held),
            )
            .unwrap();
        let interest = tables
            .filter_interest(tables.write_filters().get(filter.handle).unwrap())
            .unwrap();
        (
            interest.mapping_id,
            interest.suffix.map(std::string::String::from),
            interest.aggregate,
        )
    };
    let rest = |text: &str| Some(std::string::String::from(text));
    let own = Some(declared.handle);
    assert_eq!(named("a/b/c", true, own), (declared.id, rest("/c"), true));
    assert_eq!(
        named("a/b", false, own),
        (declared.id, None, false),
        "the declaration's own key has no rest"
    );
    assert_eq!(
        named("a/b/c", false, None),
        (0, rest("a/b/c"), false),
        "CONTROL: a row that holds none"
    );
    assert_eq!(
        named("s/t", false, own),
        (0, rest("s/t"), false),
        "a key the declaration does not start"
    );
}

/// A write filter on the very key its own declaration covers asks its Interest by that
/// declaration with no rest past it, as an empty rest is no rest (`wire_key::KeyText`): the
/// Interest goes on the wire as the declaration's id alone, with no `N` flag, as zenoh-pico asks
/// it (`vendor/zenoh-pico/src/protocol/codec/interest.c` @
/// `bool has_kesuffix = _z_wireexpr_has_suffix(&interest->_keyexpr);`). The CONTROL is a filter on
/// a key past its declaration, which asks with the rest. Turned red by an Interest that keeps
/// an empty rest (`SessionTables::filter_interest`).
#[test]
fn a_filter_on_its_declarations_own_key_asks_with_no_rest() {
    use crate::session_tables::own_key::OwnPrefix;
    let mut tables = of_build::<Calls>();
    let mut asked = |key: &'static str, cut: OwnPrefix| {
        let made = declare_in(
            &mut tables,
            Asked {
                key,
                stated: own_stated(cut, None, false),
                links: None,
            },
            Entity::Filter(filter_to(
                Locality::Remote,
                None,
                false,
                own_key::Asking::Always,
            )),
        )
        .expect("a filter with room");
        let mine = own_of(&tables, &made);
        let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
        let interest = tables
            .write_filters()
            .get(handle)
            .and_then(|row| tables.filter_interest(row))
            .map(|interest| {
                (
                    interest.mapping_id,
                    interest.suffix.map(std::string::String::from),
                )
            });
        (mine.id, interest)
    };
    let (id, interest) = asked("demo/g/**", OwnPrefix::NonWild);
    assert_eq!(
        interest,
        Some((id, Some(std::string::String::from("/**")))),
        "CONTROL: the rest past the declaration"
    );
    let (id, interest) = asked("demo/h", OwnPrefix::Whole);
    assert_eq!(
        interest,
        Some((id, None)),
        "no rest on the declaration's own key"
    );
}

/// A matching listener is reached through its handle while the listener stands, and not through
/// that handle once the listener is undeclared, even after another took its slot of the one table
/// of entities. Turned red by a read that finds a retired row or ignores the handle's generation,
/// or that reads a row of another kind as a listener.
#[test]
fn a_listener_is_reached_by_its_handle_until_it_goes() {
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "m", false)
        .unwrap()
        .handle;
    let first = tables.declare_matching_listener(filter, 1).unwrap();
    let read = |tables: &Tables, handle| {
        tables
            .matching_listeners()
            .get(handle)
            .map(|row| *row.callback())
    };
    assert_eq!(read(&tables, first), Some(1));
    let _ = tables.undeclare_matching_listener(first);
    assert_eq!(read(&tables, first), None);
    let sub = subscribe(&mut tables, "m", Locality::Any, 2);
    assert_eq!(
        read(&tables, sub.handle.tag()),
        None,
        "a subscriber's row is no listener"
    );
    let _ = tables.undeclare_subscriber(sub.handle);
    let second = tables.declare_matching_listener(filter, 3).unwrap();
    assert_eq!(
        read(&tables, first),
        None,
        "the undeclared listener's handle reaches no row that came since"
    );
    assert_eq!(read(&tables, second), Some(3));
    assert_eq!(tables.matching_listeners().iter().count(), 1);
}

/// A listener declared on an entity's filter does not own it, and its undeclaration leaves the
/// filter and its Interest standing; a build that keeps no listener declared on a key keeps no
/// column for a filter's owner. Turned red by a listener on a filter that takes the filter with
/// it, or by an owner column stored where the build has the entity alone.
#[test]
fn a_listener_on_a_filter_leaves_the_filter_standing() {
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "m", false)
        .unwrap()
        .handle;
    let listener = tables.declare_matching_listener(filter, 1).unwrap();
    assert_eq!(
        tables
            .matching_listeners()
            .get(listener)
            .map(|row| row.owns_filter()),
        Some(false)
    );
    let gone = tables.undeclare_matching_listener(listener).unwrap();
    assert_eq!(
        gone.interest_final, None,
        "the filter's Interest stays open"
    );
    assert!(tables.write_filters().get(filter).is_some());
    assert_eq!(held_interests(&tables), 1);
    #[cfg(not(feature = "key-matching-listener"))]
    assert_eq!(core::mem::size_of::<FilterOwner>(), 0);
}

/// A value of a kept kind is held as itself; one of a kind not kept is refused.
#[test]
fn a_record_of_a_kept_kind_holds_its_value_and_one_not_kept_is_refused() {
    let mut kept = <Present as Presence>::record(6_u64).expect("kept");
    *<Present as Presence>::read_mut(&mut kept) += 1;
    assert_eq!(*<Present as Presence>::read(&kept), 7);
    assert_eq!(<Present as Presence>::take(kept), 7);
    assert!(<Absent as Presence>::record(7_u64).is_none());
}

// Whether a kind is kept is known to the build, of each presence.
const _: () = assert!(<Present as Presence>::KEPT && !<Absent as Presence>::KEPT);

/// A variant that holds a record of a kind not kept takes no room: the enum is as small as its
/// other variant alone, which a kept kind's record outgrows.
#[test]
fn a_variant_of_a_kind_not_kept_takes_no_room() {
    enum Owes<K: Presence> {
        Call(&'static u8),
        Other(K::Record<[u64; 2]>),
    }
    impl<K: Presence> Owes<K> {
        fn first(&self) -> u64 {
            match self {
                Self::Call(byte) => u64::from(**byte),
                Self::Other(other) => K::read(other)[0],
            }
        }
    }
    let both = [Owes::<Present>::Call(&3), Owes::<Present>::Other([5, 6])];
    assert_eq!(both.iter().map(Owes::first).collect::<Vec<_>>(), [3, 5]);
    assert_eq!(
        core::mem::size_of::<Owes<Absent>>(),
        core::mem::size_of::<&u8>()
    );
    assert!(core::mem::size_of::<Owes<Present>>() > core::mem::size_of::<&u8>());
}

/// Each table of declarations is read through its own slots, and a row of any of them named as
/// data has the rank its table's walk gives it; every kind of entity is a row of one table, read
/// through its slots by any of their names. Turned red by a table read through another table's
/// slots, each other table holding a count of rows no other holds.
#[test]
fn each_table_of_declarations_is_read_through_its_own_slots() {
    let mut tables = of_build::<Calls>();
    let keyexpr = tables.declare_keyexpr("k").unwrap();
    let subscribers = [
        subscribe(&mut tables, "s0", Locality::Any, 0),
        subscribe(&mut tables, "s1", Locality::Any, 1),
    ];
    let mut interests = Vec::new();
    for key in ["i0", "i1", "i2"] {
        let filter = tables
            .declare_write_filter(Plane::Subscribers, key, false)
            .unwrap();
        interests.push(filter.interest.unwrap());
    }
    let mut queryables = Vec::new();
    for (n, key) in (0u32..).zip(["q0", "q1", "q2", "q3"]) {
        let declared = tables
            .declare_queryable(key, Locality::Any, false, KeyForm::default(), n)
            .unwrap();
        queryables.push(declared.handle);
    }
    let mut tokens = Vec::new();
    for key in ["t0", "t1", "t2", "t3", "t4"] {
        tokens.push(
            tables
                .declare_token(key, KeyForm::default())
                .unwrap()
                .handle,
        );
    }
    let mut lives = Vec::new();
    for (n, key) in (0u32..).zip(["l0", "l1", "l2", "l3", "l4", "l5"]) {
        let declared = tables
            .declare_liveliness_subscriber(key, false, KeyForm::default(), n)
            .unwrap();
        lives.push(declared.handle);
    }
    let lens = [
        DeclaredTable::Keyexprs,
        DeclaredTable::Subscribers,
        DeclaredTable::Interests,
        DeclaredTable::Queryables,
        DeclaredTable::Tokens,
        DeclaredTable::LivelinessSubscribers,
    ]
    .map(|table| tables.slots_of(table).len());
    assert_eq!(lens, [1, 17, 3, 17, 17, 17]);
    let last = [
        DeclaredRow::of(keyexpr.handle),
        DeclaredRow::of(subscribers[1].handle),
        DeclaredRow::of(interests[2]),
        DeclaredRow::of(queryables[3]),
        DeclaredRow::of(tokens[4]),
        DeclaredRow::of(lives[5]),
    ];
    // The queryables, the tokens and the liveliness subscribers are rows of the one table of
    // entities, declared after the two subscribers: the last queryable the sixth row, the last token
    // the eleventh, the last liveliness subscriber the seventeenth.
    let ranks = [0, 1, 2, 5, 10, 16];
    for (declared, rank) in last.into_iter().zip(ranks) {
        let slots = tables.slots_of(declared.table);
        assert_eq!(slots.rank_of(declared.row), Some(rank));
        assert_eq!(slots.nth_live(rank), Some(declared.row));
    }
    assert_eq!(
        DeclaredRow::of(subscribers[0].handle).table,
        DeclaredTable::Subscribers
    );
}

/// A row's word names its table and its handle, and names that handle back only as a row of its
/// own kind: a subscriber and a liveliness subscriber are two rows of one table (the CONTROL), and
/// each one's word names no row of the other kind, nor does its slot read as one. A word that
/// names no table, or no handle, names no row. Turned red by a word that leaves out its table, a
/// handle read off a row of another kind, or a liveliness subscribers' read of a subscriber's row
/// (`LivelinessSubscribers::get`, `undeclare_subscriber`'s kind check).
#[test]
fn a_rows_word_names_its_handle_in_its_own_table_alone() {
    let mut tables = of_build::<Calls>();
    let subscriber = tables
        .declare_subscriber("s", Locality::Any, KeyForm::default(), 1)
        .unwrap()
        .handle;
    let live = tables
        .declare_liveliness_subscriber("l", false, KeyForm::default(), 2)
        .unwrap()
        .handle;
    assert_ne!(
        DeclaredRow::of(subscriber).row,
        DeclaredRow::of(live).row,
        "CONTROL: the two kinds' rows are two slots of one table"
    );
    assert!(
        tables
            .liveliness_subscribers()
            .get(crate::slot_map::Handle::from_bits(DeclaredRow::of(subscriber).row).unwrap())
            .is_none(),
        "a subscriber's slot reads as no liveliness subscriber"
    );
    assert!(
        tables
            .undeclare_subscriber(
                crate::slot_map::Handle::from_bits(DeclaredRow::of(live).row).unwrap()
            )
            .is_none(),
        "a liveliness subscriber's slot is undeclared as no subscriber"
    );
    assert!(tables.liveliness_subscribers().get(live).is_some());
    let word = DeclaredRow::of(subscriber).to_bits();
    assert_ne!(
        word,
        DeclaredRow::of(live).to_bits(),
        "the table tells them apart"
    );
    let read = DeclaredRow::from_bits(word).expect("a row's word names a row");
    assert_eq!(read, DeclaredRow::of(subscriber));
    assert_eq!(read.handle::<kind::Subscriber>(), Some(subscriber));
    assert_eq!(read.handle::<kind::LivelinessSubscriber>(), None);
    let read = DeclaredRow::from_bits(DeclaredRow::of(live).to_bits()).expect("a row's word");
    assert_eq!(read.handle::<kind::LivelinessSubscriber>(), Some(live));
    assert_eq!(read.handle::<kind::Subscriber>(), None);
    assert_eq!(DeclaredRow::from_bits(0), None, "no handle's bits");
    // The last table of this build: the aggregates' where the build keeps them.
    #[cfg(feature = "declaration-aggregation")]
    let last = DeclaredTable::Aggregates;
    #[cfg(not(feature = "declaration-aggregation"))]
    let last = DeclaredTable::MatchingListeners;
    assert_eq!(
        DeclaredRow::from_bits(
            (u64::from(last as u8) << 32) | u64::from(DeclaredRow::of(subscriber).row.get())
        )
        .map(|read| read.table),
        Some(last),
        "CONTROL: the last table's code names it"
    );
    assert_eq!(
        DeclaredRow::from_bits(
            ((u64::from(last as u8) + 1) << 32) | u64::from(DeclaredRow::of(subscriber).row.get())
        ),
        None,
        "a code past the last table's"
    );
}

/// A write filter that asks nothing holds a place among the Interests' slots, its row read there
/// with no Interest, so a filter declared after it has the rank the filters' walk gives it. Turned
/// red by Interests read through slots other than the filters', or a quiet filter's row that
/// reads as an Interest.
#[test]
fn a_filter_that_asks_nothing_holds_its_place_among_the_interests() {
    let mut tables = of_build::<Calls>();
    let first = tables
        .declare_write_filter(Plane::Subscribers, "f0", false)
        .unwrap();
    let quiet = tables
        .declare_write_filter_as(Plane::Subscribers, "f1", false, None, None)
        .unwrap();
    let last = tables
        .declare_write_filter(Plane::Subscribers, "f2", false)
        .unwrap();
    let slots = tables.slots_of(DeclaredTable::Interests);
    assert_eq!(slots.len(), 3, "the quiet filter's place counts");
    assert_eq!(slots.rank_of(DeclaredRow::of(last.handle).row), Some(2));
    assert_eq!(
        slots.nth_live(1),
        Some(DeclaredRow::of(quiet.handle).row),
        "the quiet filter lies between the two"
    );
    let row = tables.write_filters().get(quiet.handle).unwrap();
    assert!(!row.asks_peers(), "and holds no Interest to tell");
    assert_eq!(
        DeclaredRow::of(first.handle).table,
        DeclaredTable::Interests,
        "a filter is told as its Interest"
    );
}

/// A plane's write filters are held to its own bound in the table the two planes share: a
/// publisher's filter past the publishers' bound is refused while the table has room, asking
/// nothing and spending no id, and a querier's is still taken up to the queriers' bound. The
/// CONTROL is tables given no bound, which take a second publisher's filter. Turned red by a plane
/// bound that is not read, or one read for the other plane.
#[test]
fn a_planes_write_filters_are_held_to_its_own_bound() {
    let querier = Plane::Queryables {
        complete_required: false,
    };
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        publishers: 1,
        queriers: 2,
        ..rows()
    });
    assert!(tables
        .declare_write_filter(Plane::Subscribers, "p0", false)
        .is_ok());
    let before = tables.next_entity_id();
    assert!(matches!(
        tables.declare_write_filter(Plane::Subscribers, "p1", false),
        Err(RegisterError::TableFull)
    ));
    assert_eq!(tables.next_entity_id(), before, "no id spent");
    assert_eq!(held_interests(&tables), 1, "no Interest held for it");
    assert!(tables.declare_write_filter(querier, "q0", false).is_ok());
    assert!(tables.declare_write_filter(querier, "q1", false).is_ok());
    assert!(matches!(
        tables.declare_write_filter(querier, "q2", false),
        Err(RegisterError::TableFull)
    ));

    let mut unbound = of_build::<Calls>();
    assert!(unbound
        .declare_write_filter(Plane::Subscribers, "p0", false)
        .is_ok());
    assert!(
        unbound
            .declare_write_filter(Plane::Subscribers, "p1", false)
            .is_ok(),
        "CONTROL: tables given no bound hold a plane to the table's alone"
    );
}

/// A plain way is planned only for its key named whole by an id, whichever id that is, and its put
/// is read back for that key alone, its bytes wherever they lie, named by that id, until the plan
/// is forgotten. A put on another key leaves the plan standing. A way stated again is planned
/// again. Turned red by a plan kept for a key no id names whole (the literal, or a key past the
/// declaration), by one that names the key by another id than the links did, by a plan read for
/// another key or once forgotten
/// (`WriteFilterRow::forget_plan`), by a key told apart by its place, by a put on another key that
/// drops the plan, or by a way stated again that keeps its plan.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
#[test]
fn a_plain_way_is_planned_for_its_key_by_an_id_alone_until_forgotten() {
    use crate::named_key::NamedKey;
    use crate::publish_options::PlainPutParams;
    use crate::wire_key::{MappedId, WireKey};
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/x").unwrap();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "demo/x", false)
        .unwrap()
        .handle;
    let params = PlainPutParams {
        destination: Locality::Any,
        qos: None,
        send: crate::publish_options::SendAs {
            reliable: true,
            express: false,
            priority: crate::qos::Priority::DEFAULT,
        },
    };
    let at = KeyexprRef::by_id(declared.id);
    tables.keep_write_filter_plain(
        filter,
        Some(crate::publish_options::QosLevels::of_plain(&params)),
    );
    let row = tables.write_filters().get(filter).unwrap();
    assert!(row.planned_put("demo/x").is_none(), "no plan yet");
    assert!(
        !row.keep_plan(NamedKey::literal("demo/x").unwrap()),
        "no id names the literal"
    );
    assert!(row.planned_put("demo/x").is_none());
    let past = tables.named_at("demo/x/y", at).expect("a key");
    assert!(
        !row.keep_plan(past),
        "a key past the declaration is not the filter's key"
    );
    let named = tables.named_at("demo/x", at).expect("a key");
    assert!(row.keep_plan(named));
    let planned = row.planned_put(row.key()).expect("planned");
    assert_eq!(planned.key().text(), "demo/x");
    assert_eq!(
        planned.key().wire(),
        WireKey::Id(MappedId::new(declared.id).unwrap())
    );
    assert!(row.planned_put("demo/x/y").is_none(), "another key");
    let elsewhere = *b"demo/x";
    let elsewhere = core::str::from_utf8(&elsewhere).unwrap();
    let lent = row
        .planned_put(elsewhere)
        .expect("the key's bytes, wherever they lie");
    assert!(
        core::ptr::eq(lent.key().text(), elsewhere),
        "the plan's key is named on the text the sender gave, not the row's"
    );
    assert!(!row.keep_plan(past), "a put on another key plans nothing");
    assert!(
        row.planned_put("demo/x").is_some(),
        "and leaves the plan standing"
    );
    row.forget_plan();
    assert!(
        row.planned_put("demo/x").is_none(),
        "a forgotten plan is not taken"
    );
    let shared = NamedKey::by_id("demo/x", MappedId::new(60_996).unwrap()).expect("a key");
    assert!(row.keep_plan(shared), "an id no declaration of the row's");
    let planned = row.planned_put("demo/x").expect("planned");
    assert_eq!(planned.key().wire(), shared.wire());
    assert!(row.keep_plan(named), "planned again");
    tables.keep_write_filter_plain(
        filter,
        Some(crate::publish_options::QosLevels::of_plain(&params)),
    );
    let row = tables.write_filters().get(filter).unwrap();
    assert!(
        row.planned_put("demo/x").is_none(),
        "a way stated again is planned again"
    );
}

/// A key is named at the row of the declaration its holder names as by the declaration's id; a row
/// that no longer holds the id is passed over for the search by id, and a retracted declaration
/// names nothing. A plain way is kept once stated, and the general way keeps none. Turned red by a
/// read at a row that holds another declaration.
#[cfg(feature = "alloc")]
#[test]
fn a_key_is_named_at_its_declarations_row() {
    use crate::named_key::NamedKey;
    use crate::publish_options::PlainPutParams;
    use crate::wire_key::{KeyText, MappedId, WireKey};
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/").unwrap();
    let other = tables.declare_keyexpr("other/").unwrap();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "demo/x", false)
        .unwrap()
        .handle;
    let params = PlainPutParams {
        destination: Locality::Any,
        qos: None,
        send: crate::publish_options::SendAs {
            reliable: true,
            express: false,
            priority: crate::qos::Priority::DEFAULT,
        },
    };
    let way = |tables: &Tables| {
        tables
            .write_filters()
            .get(filter)
            .and_then(|row| row.plain())
    };
    assert!(way(&tables).is_none(), "no way kept yet");
    let at = KeyexprRef {
        id: declared.id,
        row: Some(declared.handle),
    };
    let stale = KeyexprRef {
        id: declared.id,
        row: Some(other.handle),
    };
    tables.keep_write_filter_plain(
        filter,
        Some(crate::publish_options::QosLevels::of_plain(&params)),
    );
    // A build with no Push codec sends no plain Put, so it keeps no way.
    assert_eq!(way(&tables).is_some(), cfg!(feature = "codec-push"));
    tables.keep_write_filter_plain(filter, None);
    assert!(way(&tables).is_none(), "the general way");

    let id = MappedId::new(declared.id).unwrap();
    let under = Some(WireKey::mapped(id, KeyText::new("y")));
    assert_eq!(
        tables.named_at("demo/y", at).map(|named| named.wire()),
        under
    );
    assert_eq!(
        tables.named_at("demo/y", stale).map(|named| named.wire()),
        under,
        "a row of another declaration is passed over"
    );
    assert_eq!(
        tables
            .named_at("demo/y", KeyexprRef::by_id(declared.id))
            .map(|named| named.wire()),
        under
    );
    assert_eq!(tables.keyexpr_at(KeyexprRef::by_id(0)), None);
    assert_eq!(
        tables.key_form_at(stale, Retraction::ById).prefix,
        Some(declared.handle)
    );
    assert_eq!(tables.retract_keyexpr(declared.handle), Some(declared.id));
    assert_eq!(tables.named_at("demo/y", at), NamedKey::literal("demo/y"));
    assert_eq!(tables.keyexpr_at(at), None);

    // A filter the tables no longer hold keeps nothing, and its row reads as none.
    let _ = tables.undeclare_write_filter(filter, |_, _| {});
    tables.keep_write_filter_plain(
        filter,
        Some(crate::publish_options::QosLevels::of_plain(&params)),
    );
    assert!(way(&tables).is_none());
}

/// A write filter's answer read at the row it holds is its answer read by its handle. Turned red
/// by a row read that keeps the peers' answer apart from the handle's.
#[test]
fn a_write_filter_row_answers_as_its_handle_does() {
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    let peers = Peers::default();
    let row_open = |tables: &Tables| {
        let row = tables.write_filters().get(filter).unwrap();
        tables.write_filter_row_open(row, &peers)
    };
    assert!(!row_open(&tables));
    assert_eq!(tables.write_filter_open(filter, &peers), Some(false));
    assert_eq!(
        peers.asked.get(),
        1,
        "the row read kept the answer the handle read"
    );
    peers.declares.set(true);
    peers.written.set(1);
    assert!(row_open(&tables));
    assert_eq!(tables.write_filter_open(filter, &peers), Some(true));
    assert_eq!(peers.asked.get(), 2);
}

/// A listener's verdict is its filter's answer, read through the one answer the filter keeps until
/// the peers' tables move: the peers are asked once for both, and again once they moved. Turned
/// red by a listeners' read of its own, which asks the peers again.
#[test]
fn a_listeners_verdict_is_its_filters_answer() {
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "k", false)
        .unwrap()
        .handle;
    tables.declare_matching_listener(filter, 3).unwrap();
    let peers = Peers::default();
    peers.declares.set(true);
    assert_eq!(tables.write_filter_open(filter, &peers), Some(true));
    assert_eq!(peers.asked.get(), 1);
    assert_eq!(
        tables.next_matching_change(&mut 0, &peers),
        Some((filter, true))
    );
    assert_eq!(
        peers.asked.get(),
        1,
        "the listener read the filter's answer"
    );
    peers.declares.set(false);
    peers.written.set(1);
    assert_eq!(
        tables.next_matching_change(&mut 0, &peers),
        Some((filter, false))
    );
    assert_eq!(peers.asked.get(), 2, "asked again once the peers moved");
    assert_eq!(tables.write_filter_open(filter, &peers), Some(false));
    assert_eq!(
        peers.asked.get(),
        2,
        "the filter read the listener's answer"
    );
}

/// A row read by its handle names the first bytes of a key it declares, and nothing once it went
/// or for a key it does not start; an entity's row lends the declaration of its own key.
///
/// # Control
///
/// Reading the row without checking the key starts with it reds the second assertion; a row that
/// answers after it went reds the third; an entity row lending the declaration its key is named
/// by in place of its own reds the last.
#[test]
fn a_rows_declaration_names_the_keys_it_starts_and_an_entity_lends_its_own() {
    let mut tables = of_build::<Calls>();
    let announced = tables.declare_keyexpr("demo/").unwrap();
    let own = tables.declare_keyexpr("demo/x").unwrap();
    assert_eq!(
        tables.declared_prefix(announced.handle, "demo/x/**"),
        Some((announced.id, "demo/".len()))
    );
    assert_eq!(tables.declared_prefix(announced.handle, "other/x"), None);
    let form = KeyForm {
        prefix: Some(announced.handle),
        own: Some(OwnDeclaration::held(own.handle)),
        retraction: Retraction::ById,
    };
    let sub = tables
        .declare_subscriber("demo/x/**", Locality::Any, form, 1)
        .unwrap();
    let row = tables.subscribers().get(sub.handle).unwrap().key();
    assert_eq!(row.as_str(), "demo/x/**");
    assert_eq!(row.named(), Some(own.handle));
    let gone = tables.declare_keyexpr("gone/").unwrap();
    assert_eq!(tables.undeclare_keyexpr(gone.handle), Some(gone.id));
    assert_eq!(tables.declared_prefix(gone.handle, "gone/x"), None);
}

/// Entity ids counted from zero: none given hands out 1 first, the last id is `u32::MAX`, and ids
/// from 0 are ids from 1. Turned red by `EntityIds::next` answering 0 for none given.
#[test]
fn entity_ids_of_zero_hand_out_one_first_and_end_at_the_last() {
    let mut ids = EntityIds::default();
    assert_eq!(ids.next(), Some(1));
    assert_eq!(ids.take(), Some(1));
    assert_eq!(ids.take(), Some(2));
    let mut last = EntityIds::from_next(Some(u32::MAX));
    assert_eq!(last.take(), Some(u32::MAX));
    assert_eq!(last.take(), None);
    assert_eq!(EntityIds::from_next(None).next(), None);
    assert_eq!(EntityIds::from_next(Some(0)).next(), Some(1));
    assert_eq!(EntityIds::from_next(Some(7)).next(), Some(7));
}

/// Plane bounds of zero bytes are the build's of each plane, unbound ones bind no plane, and
/// bounds from rows bind an entity's filter to its plane's count and a key listener's to the key
/// listeners' rows. Turned red by `of_filter` reading a bound as another than its difference from
/// the build's.
#[test]
fn plane_bounds_of_zero_are_the_builds_and_bounds_of_rows_bind_each_plane() {
    // SAFETY: bounds are words alone, valid as zero.
    let zero: PlaneBounds = unsafe { core::mem::zeroed() };
    assert_eq!(
        zero.of_filter(Plane::Subscribers, FilterOwner::Entity),
        caps::MAX_PUBLISHERS.min(MAX_SLOTS)
    );
    assert_eq!(
        zero.of_filter(
            Plane::Queryables {
                complete_required: false
            },
            FilterOwner::Entity
        ),
        caps::MAX_QUERIERS.min(MAX_SLOTS)
    );
    let unbound = PlaneBounds::UNBOUND;
    assert_eq!(
        unbound.of_filter(Plane::Subscribers, FilterOwner::Entity),
        MAX_SLOTS,
        "a table's most rows, which bounds nothing"
    );
    #[cfg(feature = "key-matching-listener")]
    assert_eq!(
        unbound.of_filter(Plane::Subscribers, FilterOwner::KeyListener { peers: true }),
        MAX_SLOTS
    );
    let rows = TableRows {
        publishers: 3,
        queriers: 2,
        key_listeners: 1,
        ..small_rows()
    };
    let bound = PlaneBounds::of(&rows);
    assert_eq!(bound.of_filter(Plane::Subscribers, FilterOwner::Entity), 3);
    assert_eq!(
        bound.of_filter(
            Plane::Queryables {
                complete_required: false
            },
            FilterOwner::Entity
        ),
        2
    );
    #[cfg(feature = "key-matching-listener")]
    assert_eq!(
        bound.of_filter(Plane::Subscribers, FilterOwner::KeyListener { peers: true }),
        1
    );
}

/// A bound is read back as the rows it was given, under the build's, at it and past it, and as a
/// table's most where either is past what a table holds. Turned red by a difference kept in fewer
/// bits than a table's rows are counted in, or by rows past a table's most kept as their low bits.
#[test]
fn a_bound_is_read_back_as_its_rows_or_a_tables_most() {
    for build in [0, 4, MAX_SLOTS, usize::MAX] {
        for rows in [
            0,
            3,
            4,
            5,
            MAX_SLOTS - 1,
            MAX_SLOTS,
            MAX_SLOTS + 1,
            usize::MAX,
        ] {
            assert_eq!(
                rows_under(build, under(build, rows)),
                rows.min(MAX_SLOTS),
                "{rows} rows under {build}"
            );
        }
        assert_eq!(under(build, build), 0, "the build's own is kept as zero");
    }
}

/// A session's tables of the region policy, their rows and their key arena, as a region of the
/// build's shape lays them out.
struct OneSession {
    tables: SessionTables<Calls, Region>,
    keys: crate::key_arena::KeyArena<4096>,
}

// SAFETY: every field is `ZeroEmpty`.
unsafe impl ZeroEmpty for OneSession {}

/// Tables of the region policy of all zero bytes are empty, refuse nothing they are asked to read
/// and are no table to declare in until their set lends them rows; lent their rows and the key
/// arena by their set, each holds the build's bound of rows, told by no store of the open, and keeps its keys in the region's key arena. Turned red by a table that reads rows it
/// was not lent, by a declaration taken before the rows are lent, by tables that keep no key
/// arena, by a zero field that is not an empty one, by a kind whose zero bytes are another bound
/// than the build's (an open that lowers none writes none), or, under AddressSanitizer, by a key
/// the tables handed out still held when the block goes back.
#[test]
fn region_tables_of_zero_bytes_lent_their_rows_and_keys_declare_and_undeclare() {
    let layout = std::alloc::Layout::new::<OneSession>();
    // SAFETY: the layout is of a type of some bytes.
    let block = unsafe { std::alloc::alloc_zeroed(layout) };
    assert!(!block.is_null(), "the test allocator answers");
    let session = block.cast::<OneSession>();
    // SAFETY: the zeroed block is a `OneSession`, every field of which is `ZeroEmpty`; the key arena
    // is reached by this one reference, made before any key exists and not used after `space`.
    let space = unsafe {
        (*core::ptr::addr_of_mut!((*session).keys))
            .space(SessionLimits::defaults().max_keyexpr_bytes_held())
    };
    // SAFETY: the tables field alone, projected from the block; the rows and the key arena are
    // reached only through the tables from here on, the key arena staying in the block until it is
    // given back below.
    // SAFETY: the tables field alone, projected from the block, before anything writes it.
    let unlent = unsafe { &mut *core::ptr::addr_of_mut!((*session).tables) };
    assert!(unlent.subscribers().is_empty());
    let refused = unlent
        .declare_subscriber("a/b", Locality::Any, KeyForm::default(), 0)
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    assert_eq!(unlent.next_entity_id(), Some(1), "the refusal spent no id");
    // SAFETY: the tables of the zeroed block, which hold no value; their rows are laid out apart
    // and go back after the tables are dropped below.
    let rows = unsafe {
        crate::bounded::TestRows::lend(
            NonNull::new(session.cast::<u8>()).expect("allocated"),
            SessionTables::<Calls, Region>::places(core::mem::offset_of!(OneSession, tables))
                .seq_lines(),
        )
    };
    let tables = unsafe { &mut *core::ptr::addr_of_mut!((*session).tables) };
    tables.keep_keys_in(crate::key_arena::LentKeys::from(space));
    assert_eq!(tables.next_entity_id(), Some(1));
    // The one table of entities is laid out at the bound of every kind it holds; a subscriber's
    // rows are held to their own bound in it, which the declaration past them meets.
    assert_eq!(tables.subscribers_table().capacity(), SUBSCRIBER_ROWS);
    // An open whose limits are the build's writes no bound of them: each kind's zero is the build's.
    let first = tables
        .declare_subscriber("a/b", Locality::Any, KeyForm::default(), 1)
        .unwrap();
    assert_eq!(tables.subscribers().get(first.handle).unwrap().id(), 1);
    assert_eq!(
        tables
            .subscribers()
            .get(first.handle)
            .unwrap()
            .key()
            .as_str(),
        "a/b"
    );
    for n in 1..caps::MAX_SUBSCRIPTIONS {
        let key = std::format!("a/{n}");
        tables
            .declare_subscriber(&key, Locality::Any, KeyForm::default(), 2)
            .unwrap();
    }
    let refused = tables
        .declare_subscriber("a/full", Locality::Any, KeyForm::default(), 3)
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    let undeclared = tables.undeclare_subscriber(first.handle).unwrap();
    assert_eq!(undeclared.taken.unwrap(), 1);
    // The retraction holds the subscriber's key past its row, in the block's key arena: it is let
    // go of while that arena is still there, not after the block went back below.
    let retraction = undeclared
        .retraction
        .expect("the handle named a subscriber's row");
    assert_eq!(retraction.key(), "a/b");
    drop(retraction);
    let declared = tables.declare_keyexpr("k/one").unwrap();
    assert_eq!(declared.id, 1, "a zero expression id mints 1 first");
    // SAFETY: no key the tables handed out is held any more; the tables are dropped once, in place,
    // while the key arena their keys lie in is still in the block; then the block goes back with
    // its layout.
    unsafe {
        core::ptr::drop_in_place(core::ptr::addr_of_mut!((*session).tables));
        std::alloc::dealloc(block, layout);
    }
    drop(rows);
}

/// A row a call reads where it lies stays valid, and where it was, while its region tables are
/// changed through a fresh exclusive reference to them: their set lends them their rows, which lie
/// apart from the tables (invariant R, a), are reached through the block's pointer and never through
/// a reference to the tables (b), and never move as rows are taken and let go around them (c). Run
/// by the interpreter under each borrow model. Turned red by rows that lie in the tables' own bytes,
/// by a lend whose pointer is made of a reference to the tables, or by a row a later declaration or
/// undeclaration moves.
#[test]
fn a_region_row_read_in_place_stands_while_its_tables_change() {
    let layout = std::alloc::Layout::new::<OneSession>();
    // SAFETY: the layout is of a type of some bytes.
    let block = unsafe { std::alloc::alloc_zeroed(layout) };
    assert!(!block.is_null(), "the test allocator answers");
    let session = block.cast::<OneSession>();
    // SAFETY: the zeroed block is a `OneSession`, every field of which is `ZeroEmpty`; the key arena
    // is reached by this one reference, made before any key exists and not used after `space`.
    let space = unsafe {
        (*core::ptr::addr_of_mut!((*session).keys))
            .space(SessionLimits::defaults().max_keyexpr_bytes_held())
    };
    // SAFETY: the tables of the zeroed block, which hold no value; their rows are laid out apart
    // and go back after the tables are dropped below.
    let rows = unsafe {
        crate::bounded::TestRows::lend(
            NonNull::new(session.cast::<u8>()).expect("allocated"),
            SessionTables::<Calls, Region>::places(core::mem::offset_of!(OneSession, tables))
                .seq_lines(),
        )
    };
    // SAFETY: the tables field alone, projected from the block.
    let tables = unsafe { &mut *core::ptr::addr_of_mut!((*session).tables) };
    tables.keep_keys_in(crate::key_arena::LentKeys::from(space));
    let first = tables
        .declare_subscriber("a/b", Locality::Any, KeyForm::default(), 1)
        .unwrap();
    let row: *const Subscriber<Calls, Region> = tables.subscribers().get(first.handle).unwrap();
    // A fresh exclusive reference to the tables, as the next call the session makes takes one: it
    // reaches none of the rows.
    // SAFETY: the tables field alone, projected from the block; the one before is not used again.
    let tables = unsafe { &mut *core::ptr::addr_of_mut!((*session).tables) };
    let second = tables
        .declare_subscriber("a/c", Locality::Any, KeyForm::default(), 2)
        .unwrap();
    tables
        .declare_subscriber("a/d", Locality::Any, KeyForm::default(), 3)
        .unwrap();
    drop(tables.undeclare_subscriber(second.handle).unwrap());
    let fourth = tables
        .declare_subscriber("a/e", Locality::Any, KeyForm::default(), 4)
        .unwrap();
    // SAFETY: the row of `first`, which stands, written by no call since it was read.
    let read = unsafe { &*row };
    assert_eq!(read.key().as_str(), "a/b", "the row read in place stands");
    assert!(
        core::ptr::eq(tables.subscribers().get(first.handle).unwrap(), row),
        "the row never moved"
    );
    assert_eq!(
        tables
            .subscribers()
            .get(fourth.handle)
            .unwrap()
            .key()
            .as_str(),
        "a/e"
    );
    // SAFETY: no key the tables handed out is held any more; the tables are dropped once, in place,
    // their rows with them, while the key arena their keys lie in is still in the block; then the
    // block goes back with its layout.
    unsafe {
        core::ptr::drop_in_place(core::ptr::addr_of_mut!((*session).tables));
        std::alloc::dealloc(block, layout);
    }
    drop(rows);
}

/// The call one pin with room for one call begins on the next row `fan` reaches: the walk that
/// pins one row at a time. `None` once the walk reached the table's end with no row left.
fn pin_one(tables: &mut LatchedTables, fan: &mut PinnedFanOut<'_>) -> Option<PinnedCall> {
    let mut room = BoundedVec::<_, 1, Static>::new_static();
    tables.pin_subscribers(fan, &mut room);
    room.pop()
}

/// Every row `fan` pins, each call ended at once: the number each row's closure was given.
fn pinned_in_turn(tables: &mut LatchedTables, fan: &mut PinnedFanOut<'_>) -> Vec<u32> {
    let mut seen = Vec::new();
    while let Some(call) = pin_one(tables, fan) {
        seen.push(call.call());
        assert!(!ended(call), "a live row's call marks nothing");
    }
    seen
}

/// A peer's message on a planned key pins the rows its plan names that hear a peer, one pin at a
/// time: the rows a message named by its text pins, in the same order. A row declared on the key
/// between two pins of a message is not reached by the rest of its walk, which goes on from the row
/// it stopped at over the rows its first pin saw; the next message reaches it. That is zenoh-pico's
/// delivery: it takes the subscriptions a key reaches into a list under the session's lock once
/// (lines 230 to 259 of `vendor/zenoh-pico/src/session/subscription.c` @ `static z_result_t _z_subscription_get_infos(_z_session_t *zn, _z_subscriber_kind_t kind,`) and calls each of that list with the lock let go of (lines 266 to
/// 305, `_z_trigger_subscriptions_impl`), so a subscription declared by one of those calls is not
/// in the list. The CONTROL is the message named by its text. Turned red by a pin that does not go
/// on from the row it stopped at, a row named that hears no peer taken (`FanReach::hears`), or a
/// walk that reaches past its fence (`SessionTables::pin`).
#[cfg(not(feature = "key-set-closed"))]
#[test]
fn a_planned_fan_pins_the_rows_its_plan_names_and_not_those_declared_between_its_pins() {
    let mut tables = latched_tables();
    for (n, key, origin) in [
        (1, "a/b", Locality::Any),
        (2, "a/b", Locality::SessionLocal),
        (3, "c", Locality::Any),
        (4, "a/b", Locality::Remote),
    ] {
        tables
            .declare_subscriber(key, origin, KeyForm::default(), latched(n))
            .unwrap();
    }
    assert_eq!(
        pinned_in_turn(&mut tables, &mut PinnedFanOut::new("a/b", None)),
        std::vec![1, 4],
        "CONTROL: the walk"
    );
    let plan = KeyPlan::default();
    let read = tables.read_plan("a/b", &plan);
    assert_eq!(
        pinned_in_turn(&mut tables, &mut PinnedFanOut::of_peer("a/b", None, read)),
        std::vec![1, 4]
    );
    let mut fan = PinnedFanOut::of_peer("a/b", None, read);
    let first = pin_one(&mut tables, &mut fan).expect("the first row the plan names");
    assert_eq!(first.call(), 1);
    assert!(!ended(first), "a live row's call marks nothing");
    tables
        .declare_subscriber("a/b", Locality::Any, KeyForm::default(), latched(5))
        .unwrap();
    assert_eq!(
        pinned_in_turn(&mut tables, &mut fan),
        std::vec![4],
        "the rest of the walk, without the row declared since"
    );
    let read = tables.read_plan("a/b", &plan);
    assert_eq!(
        pinned_in_turn(&mut tables, &mut PinnedFanOut::of_peer("a/b", None, read)),
        std::vec![1, 4, 5],
        "the next message reaches it"
    );
}

/// A message on a planned key asks the table for the rows its plan names and for no other, however
/// many the session declared, by the pin of a read and by the tables' own delivery alike. The
/// CONTROL is the key named by its text, whose walk asks for every row; both ask for the end. Turned
/// red by a walk that passes a row its plan does not name (`SessionTables::walk_rows` or
/// `PinReach::reaches` leaving the place where it stood).
#[cfg(all(feature = "rx-key-plans", not(feature = "key-set-closed")))]
#[test]
fn a_planned_walk_asks_the_table_for_the_rows_its_plan_names_alone() {
    let mut tables = latched_tables();
    const ROWS: u32 = 6;
    for n in 0..ROWS {
        let key = std::format!("a/{}", n % 3);
        tables
            .declare_subscriber(&key, Locality::Any, KeyForm::default(), latched(n))
            .unwrap();
    }
    let walked = || crate::session_tables::plans::WALKED.with(core::cell::Cell::get);
    let plan = KeyPlan::default();
    let read = tables.read_plan("a/1", &plan);
    for (mut fan, want, what) in [
        (PinnedFanOut::new("a/1", None), ROWS as usize + 1, "CONTROL"),
        (
            PinnedFanOut::of_peer("a/1", None, read),
            2 + 1,
            "the plan's",
        ),
    ] {
        let mut calls = BoundedVec::<_, 4, Static>::new_static();
        let before = walked();
        assert!(tables.pin_subscribers(&mut fan, &mut calls), "{what}");
        assert_eq!(walked() - before, want, "{what}");
        let mut seen = Vec::new();
        while let Some(call) = calls.pop() {
            seen.push(call.call());
            assert!(!ended(call), "a live row's call marks nothing");
        }
        assert_eq!(seen, std::vec![4, 1], "{what}, the last first");
    }
    let before = walked();
    assert_eq!(latched_planned(&mut tables, "a/1", &plan), std::vec![1, 4]);
    assert_eq!(walked() - before, 2 + 1, "the tables' own delivery");
}

/// The walk that pins one row at a time reaches the rows a peer's fan-out reaches, in its order: a
/// row whose locality hears no peer, or whose pattern does not meet the key, is passed. Turned red
/// by a walk that skips a row, repeats one, or matches by another rule than the fan-out's.
// Its rows' patterns read `*` and `**` as wildcards, which a build without them matches as text.
#[cfg(all(
    feature = "keyexpr-wildcard-single",
    feature = "keyexpr-wildcard-double"
))]
#[test]
fn the_pinned_walk_reaches_the_rows_a_peers_fan_out_reaches_in_its_order() {
    use crate::pubsub::{LocalSubscribers, PeerDelivery};
    let mut tables = latched_tables();
    let mut declared = Vec::new();
    for (n, key, origin) in [
        (1, "a/b", Locality::Any),
        (2, "a/*", Locality::Remote),
        (3, "c", Locality::Any),
        (4, "a/**", Locality::SessionLocal),
        (5, "a/b", Locality::Any),
    ] {
        let row = tables
            .declare_subscriber(key, origin, KeyForm::default(), latched(n))
            .unwrap();
        declared.push((row.handle, n));
    }
    let mut fanned = Vec::new();
    tables.deliver_from_peer("a/b", None, PeerDelivery::default(), |id, _| {
        fanned.extend(
            declared
                .iter()
                .filter(|(handle, _)| *handle == id)
                .map(|(_, n)| *n),
        );
    });
    assert_eq!(fanned, std::vec![1, 2, 5], "CONTROL: the fan-out's rows");
    let mut fan = PinnedFanOut::new("a/b", None);
    assert_eq!(pinned_in_turn(&mut tables, &mut fan), fanned);
    assert!(
        pin_one(&mut tables, &mut fan).is_none(),
        "a walk that ended stays ended"
    );
}

/// The walk of a message the session itself published reaches the rows its own loopback reaches,
/// in its order: a row whose locality hears only peers is passed, and one that hears only the
/// session is reached. Turned red by a walk of the session's own message that matches the rows by
/// a peer's origin.
// Its rows' patterns read `*` and `**` as wildcards, which a build without them matches as text.
#[cfg(all(
    feature = "keyexpr-wildcard-single",
    feature = "keyexpr-wildcard-double"
))]
#[test]
fn the_pinned_walk_of_the_sessions_own_message_reaches_the_rows_its_loopback_reaches() {
    use crate::pubsub::LocalSubscribers;
    let mut tables = latched_tables();
    let mut declared = Vec::new();
    for (n, key, origin) in [
        (1, "a/b", Locality::Any),
        (2, "a/*", Locality::Remote),
        (3, "c", Locality::Any),
        (4, "a/**", Locality::SessionLocal),
        (5, "a/b", Locality::Any),
    ] {
        let row = tables
            .declare_subscriber(key, origin, KeyForm::default(), latched(n))
            .unwrap();
        declared.push((row.handle, n));
    }
    let mut fanned = Vec::new();
    tables.fire_matching("a/b", true, false, |id, _| {
        fanned.extend(
            declared
                .iter()
                .filter(|(handle, _)| *handle == id)
                .map(|(_, n)| *n),
        );
    });
    assert_eq!(fanned, std::vec![1, 4, 5], "CONTROL: the loopback's rows");
    let mut fan = PinnedFanOut::local("a/b");
    assert_eq!(pinned_in_turn(&mut tables, &mut fan), fanned);
    assert_eq!(
        pinned_in_turn(&mut tables, &mut PinnedFanOut::new("a/b", None)),
        std::vec![1, 2, 5],
        "CONTROL: a peer's message on the same key reaches the rows that hear peers"
    );
}

/// A row undeclared while a call pinned before it runs begins no call, so the walk passes it; a
/// row undeclared while its own call runs keeps its slot until that call ends, which says so and
/// lets it go. Turned red by a walk that pins a retired row, or by a pin that
/// does not hold the row's latch up across its call.
#[test]
fn a_row_undeclared_while_a_pinned_call_runs_is_passed_and_let_go_after() {
    let mut tables = latched_tables();
    let one = tables
        .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(1))
        .unwrap();
    let two = tables
        .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(2))
        .unwrap();
    let three = tables
        .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(3))
        .unwrap();
    let mut fan = PinnedFanOut::new("k", None);
    let first = pin_one(&mut tables, &mut fan).expect("the first row");
    assert_eq!(first.call(), 1);
    // Its own row undeclared under its call: kept, its callback not handed back.
    assert!(tables
        .undeclare_subscriber(one.handle)
        .unwrap()
        .taken
        .is_none());
    // The next row undeclared before the walk reaches it: no call runs, so it goes at once.
    assert!(tables
        .undeclare_subscriber(two.handle)
        .unwrap()
        .taken
        .is_some());
    let next = pin_one(&mut tables, &mut fan).expect("the row after");
    assert_eq!(next.call(), 3, "the undeclared row is passed");
    assert!(!ended(next));
    assert!(pin_one(&mut tables, &mut fan).is_none());
    assert!(
        tables.subscribers().holds_slot(one.handle),
        "CONTROL: the first call still runs"
    );
    assert!(ended(first), "the last call of a retired row");
    assert!(released(&mut tables, one.handle));
    assert!(!tables.subscribers().holds_slot(one.handle));
    assert!(tables.subscribers().contains(three.handle));
}

/// The numbers of the rows `calls` were begun on, in their order.
fn numbers(calls: &[PinnedCall]) -> Vec<u32> {
    calls.iter().map(CallNumber::call).collect()
}

/// End every call of `calls`: whether one was the last call of a row undeclared meanwhile.
fn end_all<const N: usize>(calls: &mut BoundedVec<PinnedCall, N, Static>) -> bool {
    let mut drained = false;
    while let Some(call) = calls.pop() {
        drained |= ended(call);
    }
    drained
}

/// One pin of every row a message reaches begins a call on each row the walk that pins one row at
/// a time reaches, in its order, for a peer's message and for the session's own, and reaches the
/// table's end; a pin from where it ended pins nothing. Turned red by a pin that stops before the
/// last row reached, matches by another rule than the walk's, or leaves the walk where a second pin
/// begins the calls again.
// Its rows' patterns read `*` and `**` as wildcards, which a build without them matches as text.
#[cfg(all(
    feature = "keyexpr-wildcard-single",
    feature = "keyexpr-wildcard-double"
))]
#[test]
fn one_pin_of_every_row_begins_the_calls_the_walk_would_in_its_order() {
    let mut tables = latched_tables();
    for (n, key, origin) in [
        (1, "a/b", Locality::Any),
        (2, "a/*", Locality::Remote),
        (3, "c", Locality::Any),
        (4, "a/**", Locality::SessionLocal),
        (5, "a/b", Locality::Any),
    ] {
        tables
            .declare_subscriber(key, origin, KeyForm::default(), latched(n))
            .unwrap();
    }
    // What makes a fresh fan-out of the message, beside the rows the walk reaches with it.
    type FanOf = fn() -> PinnedFanOut<'static>;
    let fans: [(FanOf, Vec<u32>); 2] = [
        (|| PinnedFanOut::new("a/b", None), std::vec![1, 2, 5]),
        (|| PinnedFanOut::local("a/b"), std::vec![1, 4, 5]),
    ];
    for (fan_of, rows) in fans {
        assert_eq!(
            pinned_in_turn(&mut tables, &mut fan_of()),
            rows,
            "CONTROL: the rows the walk reaches"
        );
        let mut fan = fan_of();
        let mut calls = BoundedVec::<_, 8, Static>::new_static();
        assert!(
            tables.pin_subscribers(&mut fan, &mut calls),
            "the pin reached the table's end"
        );
        assert_eq!(numbers(&calls), rows);
        let mut again = BoundedVec::<_, 8, Static>::new_static();
        assert!(tables.pin_subscribers(&mut fan, &mut again));
        assert!(again.is_empty(), "a walk that ended stays ended");
        assert!(!end_all(&mut calls), "a live row's call marks nothing");
    }
}

/// A pin with room for fewer calls than the rows a message reaches says so and leaves the walk at
/// the first row it had no room for, with no call begun on it: the next pin begins with that row,
/// and once every call ended no row is held by one. Turned red by a pin that begins a call it has
/// no room for, or that leaves the walk past the row.
#[test]
fn a_pin_out_of_room_leaves_the_walk_at_the_row_it_had_no_room_for() {
    let mut tables = latched_tables();
    let mut declared = Vec::new();
    for n in 1..=3 {
        let row = tables
            .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(n))
            .unwrap();
        declared.push(row.handle);
    }
    let mut fan = PinnedFanOut::new("k", None);
    let mut first = BoundedVec::<_, 2, Static>::new_static();
    assert!(
        !tables.pin_subscribers(&mut fan, &mut first),
        "room for two calls of three"
    );
    assert_eq!(numbers(&first), std::vec![1, 2]);
    let mut rest = BoundedVec::<_, 2, Static>::new_static();
    assert!(tables.pin_subscribers(&mut fan, &mut rest));
    assert_eq!(numbers(&rest), std::vec![3], "the next pin begins with it");
    assert!(!end_all(&mut first));
    assert!(!end_all(&mut rest));
    for handle in declared {
        assert!(
            tables.undeclare_subscriber(handle).unwrap().taken.is_some(),
            "no call of the row runs: one begun twice would hold it still"
        );
    }
}

/// A walk that stops at a full room reaches the rows its first pin saw: a row declared after that
/// stop, as a call of the first pin's rows declares one, is not reached by its later pins, and one
/// undeclared after it is passed; a walk begun after the declaration reaches the declared row. As
/// zenoh-pico's delivery calls the subscriptions it listed under its lock once (lines 230 to 259 of
/// `vendor/zenoh-pico/src/session/subscription.c` @ `static z_result_t _z_subscription_get_infos(_z_session_t *zn, _z_subscriber_kind_t kind,`, and `_z_trigger_subscriptions_impl` below it). Turned red by a later pin that reaches a
/// row past the walk's fence (`row.id > fence` in `SessionTables::pin`), or a fence set at a
/// later pin than the first stop (`PinPlace::stop_at`).
#[test]
fn a_walk_past_its_room_reaches_the_rows_its_first_pin_saw() {
    let mut tables = latched_tables();
    let mut declared = Vec::new();
    for n in 1..=3 {
        let row = tables
            .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(n))
            .unwrap();
        declared.push(row.handle);
    }
    let mut fan = PinnedFanOut::new("k", None);
    let mut first = BoundedVec::<_, 2, Static>::new_static();
    assert!(!tables.pin_subscribers(&mut fan, &mut first));
    assert_eq!(
        numbers(&first),
        std::vec![1, 2],
        "CONTROL: the walk stopped"
    );
    let fourth = tables
        .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(4))
        .unwrap();
    let mut rest = BoundedVec::<_, 2, Static>::new_static();
    assert!(tables.pin_subscribers(&mut fan, &mut rest));
    assert_eq!(
        numbers(&rest),
        std::vec![3],
        "the row declared since is passed"
    );
    assert!(!end_all(&mut first));
    assert!(!end_all(&mut rest));

    let mut fan = PinnedFanOut::new("k", None);
    let mut first = BoundedVec::<_, 2, Static>::new_static();
    assert!(!tables.pin_subscribers(&mut fan, &mut first));
    assert_eq!(numbers(&first), std::vec![1, 2]);
    assert!(tables.undeclare_subscriber(declared[2]).is_some());
    let mut rest = BoundedVec::<_, 2, Static>::new_static();
    assert!(tables.pin_subscribers(&mut fan, &mut rest));
    assert_eq!(
        numbers(&rest),
        std::vec![4],
        "the row undeclared since is passed, the one declared before the walk reached"
    );
    assert!(!end_all(&mut first));
    assert!(!end_all(&mut rest));
    assert!(tables.undeclare_subscriber(fourth.handle).is_some());
}

/// A walk over more rows than the room of a pin holds reaches each once and in the table's order,
/// one room after another, whatever the count of rows: the room of every delivery is a chunk
/// (`PIN_CHUNK`), not the most rows of a kind. Turned red by a pin that loses or repeats a row
/// where a room ends (`PinPlace::stop_at`), or a room sized by the rows again.
#[test]
fn a_walk_over_more_rows_than_its_room_reaches_each_once_in_order() {
    const { assert!(PINNED_ROWS <= PIN_CHUNK, "a pin's room is a chunk") };
    let mut tables = latched_tables();
    let count = (2 * PINNED_ROWS + 1).min(caps::MAX_SUBSCRIPTIONS);
    let count = u32::try_from(count).expect("a count of rows");
    for n in 1..=count {
        tables
            .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(n))
            .unwrap();
    }
    let mut fan = PinnedFanOut::new("k", None);
    let (mut seen, mut pins) = (Vec::new(), 0usize);
    loop {
        let mut room = PinnedRoom::<PinnedCall>::new();
        let whole = tables.pin_subscribers(&mut fan, &mut room);
        pins += 1;
        while let Some(call) = room.take() {
            seen.push(call.call());
            assert!(!ended(call), "a live row's call marks nothing");
        }
        if whole {
            break;
        }
    }
    assert_eq!(seen, (1..=count).collect::<Vec<_>>());
    let count = usize::try_from(count).expect("a count of rows");
    assert_eq!(
        pins,
        count.div_ceil(PINNED_ROWS).max(1),
        "one pin a full room and one past"
    );
}

/// One pin of `fan` over the rows `board` keeps, with room for `N` calls and the key gate told
/// `open`: what the pin says, and the numbers of the rows it began calls on, each call ended.
fn pin_told<const N: usize>(
    board: &core::cell::RefCell<Board<LatchedRow>>,
    fan: &mut PinnedFanOut<'_>,
    open: bool,
) -> (Option<bool>, Vec<u32>) {
    let mut calls = BoundedVec::<PinnedCall, N, Static>::new_static();
    let board = board.borrow();
    // SAFETY: each row the board keeps stands where it was told: the tables are not changed while
    // the pin reads it.
    let rows = board
        .rows
        .iter()
        .map(|(place, row)| (*place, unsafe { row.as_ref() }));
    let whole = fan.pin_published(open, rows, &mut calls, SubscriberCallback::<Latched>::begin);
    let seen = numbers(&calls);
    assert!(!end_all(&mut calls), "a live row's call marks nothing");
    (whole, seen)
}

/// The tables tell every subscriber's row, the rows declared before they were told where and those
/// declared after, and no row of another kind; a pin over the rows told reaches the rows the pin of
/// the tables reaches, in its order, for a peer's message and for the session's own; an
/// undeclared subscriber is withdrawn and reached no more, and an undeclared queryable withdraws
/// nothing. Turned red by a row's write that tells nothing (`write_row`), by an undeclaration
/// that withdraws nothing (`end_entity`), or by `publish_rows_to` telling no row declared
/// before it.
// Its rows' patterns read `*` and `**` as wildcards, which a build without them matches as text.
#[cfg(all(
    feature = "keyexpr-wildcard-single",
    feature = "keyexpr-wildcard-double"
))]
#[test]
fn the_rows_told_are_those_a_pin_of_the_tables_reaches_in_its_order() {
    let board = Board::<LatchedRow>::new();
    let mut tables = latched_tables();
    let mut declared = Vec::new();
    let mut declare = |tables: &mut LatchedTables, n: u32, key: &str, origin: Locality| {
        let row = tables
            .declare_subscriber(key, origin, KeyForm::default(), latched(n))
            .unwrap();
        declared.push(row.handle);
    };
    declare(&mut tables, 1, "a/b", Locality::Any);
    declare(&mut tables, 2, "a/*", Locality::Remote);
    tables.publish_rows_to(Board::told(&board));
    assert_eq!(
        board.borrow().places().len(),
        2,
        "the rows held when told where"
    );
    let queryable = tables
        .declare_queryable("a/b", Locality::Any, false, KeyForm::default(), latched(9))
        .unwrap();
    tables
        .declare_liveliness_subscriber("a/b", false, KeyForm::default(), latched(8))
        .unwrap();
    declare(&mut tables, 3, "c", Locality::Any);
    declare(&mut tables, 4, "a/**", Locality::SessionLocal);
    declare(&mut tables, 5, "a/b", Locality::Any);
    let places: Vec<usize> = declared.iter().map(|handle| handle.place()).collect();
    assert_eq!(
        board.borrow().places(),
        places,
        "every subscriber's row, alone"
    );
    type FanOf = fn() -> PinnedFanOut<'static>;
    let fans: [(FanOf, Vec<u32>); 2] = [
        (|| PinnedFanOut::new("a/b", None), std::vec![1, 2, 5]),
        (|| PinnedFanOut::local("a/b"), std::vec![1, 4, 5]),
    ];
    for (fan_of, rows) in &fans {
        let mut calls = BoundedVec::<_, 8, Static>::new_static();
        assert!(tables.pin_subscribers(&mut fan_of(), &mut calls));
        assert_eq!(&numbers(&calls), rows, "CONTROL: the pin of the tables");
        assert!(!end_all(&mut calls));
        assert_eq!(
            pin_told::<8>(&board, &mut fan_of(), true),
            (Some(true), rows.clone())
        );
    }
    assert!(tables.undeclare_queryable(queryable.handle).is_some());
    assert!(
        board.borrow().withdrawn.is_empty(),
        "a queryable is not told"
    );
    assert!(tables.undeclare_subscriber(declared[1]).is_some());
    assert_eq!(board.borrow().withdrawn, std::vec![places[1]]);
    assert_eq!(
        pin_told::<8>(&board, &mut PinnedFanOut::new("a/b", None), true),
        (Some(true), std::vec![1, 5]),
        "an undeclared row is reached no more"
    );
}

/// Each row told lies where the tables' ground says from its place alone, taken before any row was
/// declared: the first slot's, one past a slot let go of and taken again, and one past a row of
/// another kind. Turned red by a ground that reads a slot's metadata for its row, or that steps by
/// a row's own bytes where the slots of the tables beside it lie between.
#[test]
fn a_row_told_lies_where_its_place_alone_says() {
    let board = Board::<LatchedRow>::new();
    let mut tables = latched_tables();
    let ground = tables.entity_ground();
    tables.publish_rows_to(Board::told(&board));
    let declare = |tables: &mut LatchedTables, n: u32| {
        tables
            .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(n))
            .unwrap()
            .handle
    };
    let first = declare(&mut tables, 1);
    declare(&mut tables, 2);
    tables
        .declare_queryable("k", Locality::Any, false, KeyForm::default(), latched(9))
        .unwrap();
    declare(&mut tables, 3);
    assert!(tables.undeclare_subscriber(first).is_some());
    declare(&mut tables, 4);
    let board = board.borrow();
    assert_eq!(board.rows.len(), 3, "CONTROL: every subscriber is told");
    for (place, row) in &board.rows {
        // SAFETY: the row was told written at the place and not withdrawn, and the tables are not
        // changed while it is read.
        let found = unsafe { ground.row(*place) };
        assert_eq!(NonNull::from(found), *row, "the row at {place}");
    }
}

/// A pin over the rows told with room for fewer calls than the rows a message reaches says so and
/// leaves the walk at the first row it had no room for: the next pin begins with that row. Turned
/// red by a pin that begins a call it has no room for, or that leaves the walk past the row.
#[test]
fn a_pin_of_the_rows_told_out_of_room_leaves_the_walk_at_the_row_it_had_no_room_for() {
    let board = Board::<LatchedRow>::new();
    let mut tables = latched_tables();
    tables.publish_rows_to(Board::told(&board));
    for n in 1..=3 {
        tables
            .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(n))
            .unwrap();
    }
    let mut fan = PinnedFanOut::new("k", None);
    assert_eq!(
        pin_told::<2>(&board, &mut fan, true),
        (Some(false), std::vec![1, 2])
    );
    assert_eq!(
        pin_told::<2>(&board, &mut fan, true),
        (Some(true), std::vec![3]),
        "the next pin begins with it"
    );
    assert_eq!(
        pin_told::<2>(&board, &mut fan, true),
        (Some(true), Vec::new()),
        "a walk that ended stays ended"
    );
}

/// A pin over the rows told that stops at a full room fences the walk at the rows told, so the pin
/// of the tables that goes on from it passes a row declared since, as a pin of the tables that
/// stops does. Turned red by a pin over the rows told that leaves its walk unfenced
/// (`PinPlace::stop_at` in `PinnedFanOut::pin_published`).
#[test]
fn a_pin_of_the_rows_told_out_of_room_fences_the_walk_at_the_rows_told() {
    let board = Board::<LatchedRow>::new();
    let mut tables = latched_tables();
    tables.publish_rows_to(Board::told(&board));
    for n in 1..=3 {
        tables
            .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(n))
            .unwrap();
    }
    let mut fan = PinnedFanOut::new("k", None);
    assert_eq!(
        pin_told::<2>(&board, &mut fan, true),
        (Some(false), std::vec![1, 2])
    );
    tables
        .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(4))
        .unwrap();
    let mut rest = BoundedVec::<_, 8, Static>::new_static();
    assert!(tables.pin_subscribers(&mut fan, &mut rest));
    assert_eq!(
        numbers(&rest),
        std::vec![3],
        "the row declared since is passed"
    );
    assert!(!end_all(&mut rest));
    let mut again = BoundedVec::<_, 8, Static>::new_static();
    assert!(tables.pin_subscribers(&mut PinnedFanOut::new("k", None), &mut again));
    assert_eq!(
        numbers(&again),
        std::vec![1, 2, 3, 4],
        "CONTROL: a new walk reaches it"
    );
    assert!(!end_all(&mut again));
}

/// A pin over the rows told leaves to the tables' holder, with nothing of the walk moved, what
/// only the holder walks: a peer's message where the gate asks something of it, and a peer token's
/// fan, whose rows are not told; the session's own message is put to no gate. Turned red by a pin
/// that walks a peer's message past a gate it did not ask, or that moves the walk as it refuses.
#[test]
fn a_pin_of_the_rows_told_leaves_to_the_holder_what_only_the_holder_walks() {
    let board = Board::<LatchedRow>::new();
    let mut tables = latched_tables();
    tables
        .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(1))
        .unwrap();
    tables.publish_rows_to(Board::told(&board));
    assert_eq!(board.borrow().open, Some(true), "the build's gate is open");
    let mut fan = PinnedFanOut::new("k", None);
    assert_eq!(pin_told::<4>(&board, &mut fan, false), (None, Vec::new()));
    assert_eq!(
        pin_told::<4>(&board, &mut fan, true),
        (Some(true), std::vec![1]),
        "CONTROL: the same walk, from where it was, once the gate asks nothing"
    );
    assert_eq!(
        pin_told::<4>(&board, &mut PinnedFanOut::local("k"), false),
        (Some(true), std::vec![1]),
        "the session's own message"
    );
    assert_eq!(
        pin_told::<4>(&board, &mut PinnedFanOut::token("k", false), true),
        (None, Vec::new())
    );
}

/// The tables tell the gate each key gate that replaces theirs asks something of a peer's message
/// or not. Turned red by a `set_key_gate` that tells nothing.
#[cfg(feature = "key-set-closed")]
#[test]
fn the_tables_tell_whether_the_gate_that_replaces_theirs_asks_anything() {
    use crate::key_catalogue::tests::TABLE;
    let board = Board::<LatchedRow>::new();
    let mut tables = latched_tables();
    tables.publish_rows_to(Board::told(&board));
    tables.set_key_gate(KeyGate::closed(&TABLE));
    assert_eq!(board.borrow().open, Some(false));
    tables.set_key_gate(KeyGate::open());
    assert_eq!(board.borrow().open, Some(true));
}

/// The calls one pin begins are the rows that hold of the tables found: a row undeclared after the
/// pin keeps its slot, its callback not handed back, until its call there has ended, and a row
/// declared after it is not among them, nor in the slot of the undeclared one. Turned red by a pin
/// that begins a row's call only when the delivery reaches it, or by a slot given to a declaration
/// while a call pinned on it runs.
#[test]
fn the_rows_one_pin_reaches_are_those_its_hold_of_the_tables_found() {
    let mut tables = latched_tables();
    let one = tables
        .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(1))
        .unwrap();
    let two = tables
        .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(2))
        .unwrap();
    let mut fan = PinnedFanOut::new("k", None);
    let mut calls = BoundedVec::<_, 4, Static>::new_static();
    assert!(tables.pin_subscribers(&mut fan, &mut calls));
    assert!(
        tables
            .undeclare_subscriber(two.handle)
            .unwrap()
            .taken
            .is_none(),
        "its pinned call holds the undeclared row"
    );
    let three = tables
        .declare_subscriber("k", Locality::Any, KeyForm::default(), latched(3))
        .unwrap();
    assert!(
        tables.subscribers().holds_slot(two.handle),
        "the undeclared row keeps its slot while its call is pinned"
    );
    assert_eq!(
        numbers(&calls),
        std::vec![1, 2],
        "the row declared after the pin is not among its calls"
    );
    assert!(end_all(&mut calls), "the last call of the undeclared row");
    assert!(released(&mut tables, two.handle));
    assert!(!tables.subscribers().holds_slot(two.handle));
    assert!(tables.subscribers().contains(one.handle));
    assert!(tables.subscribers().contains(three.handle));
}

/// Three subscribers that hear peers, two on `a/b` and one on `a/c` (numbered 1, 2, 3), in
/// tables whose key gate is `gate`. Of the keys of the test catalogue, `a/b` is one and `a/c`
/// is not.
#[cfg(feature = "key-set-closed")]
fn gated_tables(gate: KeyGate<'static>) -> LatchedTables {
    let mut tables = latched_tables();
    for (n, key) in [(1, "a/b"), (2, "a/b"), (3, "a/c")] {
        tables
            .declare_subscriber(key, Locality::Any, KeyForm::default(), latched(n))
            .unwrap();
    }
    tables.set_key_gate(gate);
    tables
}

/// A closed key set admits a local declaration on a key of the set in a role the image declares
/// there, refuses one on a key outside it and one in a role it does not declare, and counts each
/// by its reason; an open gate admits every one. Turned red by an `admit_declared` that asks the
/// gate of a message's key (no role) or does not ask it.
#[cfg(feature = "key-set-closed")]
#[test]
fn a_closed_key_set_admits_a_local_declaration_in_a_declared_role_alone() {
    use crate::key_catalogue::tests::TABLE;
    use crate::key_gate::{EntityKind, Refusal};
    let mut open = latched_tables();
    open.set_key_gate(KeyGate::open());
    assert_eq!(
        open.admit_declared("a/c", EntityKind::Subscriber),
        Ok(()),
        "CONTROL: an open gate admits every key"
    );
    let mut tables = latched_tables();
    tables.set_key_gate(KeyGate::closed(&TABLE));
    assert_eq!(tables.admit_declared("a/b", EntityKind::Publisher), Ok(()));
    assert_eq!(tables.admit_declared("a/*", EntityKind::Subscriber), Ok(()));
    assert_eq!(
        tables.admit_declared("a/c", EntityKind::Subscriber),
        Err(Refusal::OutsideSet)
    );
    assert_eq!(
        tables.admit_declared("a/b", EntityKind::Subscriber),
        Err(Refusal::RoleNotDeclared(EntityKind::Subscriber))
    );
    assert!(!Refusal::OutsideSet.key_is_of_set());
    assert!(Refusal::RoleNotDeclared(EntityKind::Queryable).key_is_of_set());
    assert_eq!(
        tables.key_gate_refused(),
        crate::key_gate::Refused {
            total: 2,
            outside_set: 1,
            role_not_declared: 1,
            ..crate::key_gate::Refused::default()
        }
    );
}

/// The subscribers a peer of `class` reaches with a message on `key` through the fan-out.
#[cfg(feature = "key-set-closed")]
fn fanned_out(tables: &mut LatchedTables, key: &str, class: Option<ClassId>) -> usize {
    crate::pubsub::LocalSubscribers::deliver_from_peer(
        tables,
        key,
        class,
        crate::pubsub::PeerDelivery::default(),
        |_, _| {},
    )
}

/// A closed key set drops a peer's message on a key outside it before the fan-out reaches any
/// subscriber, and counts it; a key of the set reaches the rows its pattern meets. Turned red by a
/// fan-out of the session's tables that does not put the message to the key gate.
#[cfg(feature = "key-set-closed")]
#[test]
fn a_closed_key_set_drops_a_peers_message_outside_it_from_the_fan_out() {
    use crate::key_catalogue::tests::TABLE;
    let mut open = gated_tables(KeyGate::open());
    assert_eq!(
        fanned_out(&mut open, "a/c", None),
        1,
        "CONTROL: an open gate admits every key"
    );
    let mut tables = gated_tables(KeyGate::closed(&TABLE));
    assert_eq!(fanned_out(&mut tables, "a/b", None), 2, "a key of the set");
    assert_eq!(fanned_out(&mut tables, "a/c", None), 0, "a key outside it");
    assert_eq!(
        tables.key_gate_refused(),
        crate::key_gate::Refused {
            total: 1,
            outside_set: 1,
            ..crate::key_gate::Refused::default()
        }
    );
}

/// A closed key set that declares its peers drops what a peer's row does not allow, and what a
/// peer it does not declare sends, by the class the fan-out is given. Turned red by a fan-out that
/// drops the class it is given.
#[cfg(feature = "key-set-closed")]
#[test]
fn a_closed_key_set_drops_from_the_fan_out_what_the_peers_row_does_not_allow() {
    use crate::key_catalogue::tests::TABLE;
    use crate::key_gate::tests::{ALLOWANCE, PEER_A, PEER_B};
    let mut tables = gated_tables(KeyGate::closed(&TABLE).with_allowance(&ALLOWANCE));
    let a = ALLOWANCE.class_of(&PEER_A);
    let b = ALLOWANCE.class_of(&PEER_B);
    assert_eq!(
        fanned_out(&mut tables, "a/b", a),
        2,
        "CONTROL: A's row allows a/b"
    );
    assert_eq!(fanned_out(&mut tables, "a/b", b), 0, "B's row does not");
    assert_eq!(
        fanned_out(&mut tables, "a/b", None),
        0,
        "a peer not declared"
    );
    assert_eq!(tables.key_gate_refused().peer_not_allowed, 1);
    assert_eq!(tables.key_gate_refused().peer_unknown, 1);
}

/// A message on a planned key the closed set refuses delivers nothing and is counted, each one,
/// until the gate is replaced, after which the key reaches the row its plan names. Reading the
/// plan counts no refusal, and the call of its one row is not begun past the gate. Turned red by a
/// planned message not put to the gate, a gate passed by (`SessionTables::begin_alone`), or a refusal
/// not counted.
#[cfg(feature = "key-set-closed")]
#[test]
fn a_planned_key_the_gate_refuses_is_refused_and_counted_until_the_gate_changes() {
    use crate::key_catalogue::tests::TABLE;
    let mut tables = gated_tables(KeyGate::closed(&TABLE));
    let plan = KeyPlan::default();
    // The call begun on the plan's one row, where the build reads a plan: none past the gate.
    let alone = |tables: &LatchedTables| {
        let read = tables.read_plan("a/c", &plan);
        let mut fan = PinnedFanOut::of_peer("a/c", None, read).through(PEER_LINK);
        let call = tables.begin_alone(&mut fan, |row| row.begin());
        call.map(|(_, call)| (call.call(), ended(call)))
    };
    assert_eq!(alone(&tables), None, "the pin asks the gate");
    assert_eq!(
        tables.key_gate_refused().total,
        0,
        "reading the plan counts no refusal"
    );
    for n in 1..=3 {
        assert!(
            latched_planned(&mut tables, "a/c", &plan).is_empty(),
            "message {n}"
        );
        assert_eq!(tables.key_gate_refused().outside_set, n, "message {n}");
    }
    tables.set_key_gate(KeyGate::open());
    assert_eq!(alone(&tables), Some((3, false)));
    assert!(
        latched_planned(&mut tables, "a/c", &plan).contains(&3),
        "the open gate lets the key reach its row"
    );
    assert_eq!(tables.key_gate_refused().total, 0);
}

/// A peer's message on a planned key the gate refuses pins no row and is counted once, however
/// often its fan is pinned, as the gate counts a walk's message. Turned red by a planned refusal
/// counted at each pin, or not at all (`SessionTables::fan_admitted`).
#[cfg(feature = "key-set-closed")]
#[test]
fn a_planned_fan_the_gate_refuses_is_counted_once_a_message() {
    use crate::key_catalogue::tests::TABLE;
    let mut tables = gated_tables(KeyGate::closed(&TABLE));
    let plan = KeyPlan::default();
    let read = tables.read_plan("a/c", &plan);
    for n in 1..=2 {
        let mut fan = PinnedFanOut::of_peer("a/c", None, read);
        assert!(
            pinned_in_turn(&mut tables, &mut fan).is_empty(),
            "message {n}"
        );
        assert!(
            pin_one(&mut tables, &mut fan).is_none(),
            "message {n} pinned again"
        );
        assert_eq!(tables.key_gate_refused().outside_set, n, "message {n}");
    }
}

/// The walk that pins one row at a time keeps the fan-out's key gate: a peer's message on a key
/// outside a closed set reaches no row, counted once for the message however often the walk is
/// asked, and the session's own message is not gated. Turned red by a pinned walk that does not
/// put the message to the gate, or that asks it at each pin.
#[cfg(feature = "key-set-closed")]
#[test]
fn a_closed_key_set_drops_a_peers_message_outside_it_from_the_pinned_walk() {
    use crate::key_catalogue::tests::TABLE;
    let mut open = gated_tables(KeyGate::open());
    assert_eq!(
        pinned_in_turn(&mut open, &mut PinnedFanOut::new("a/c", None)),
        std::vec![3],
        "CONTROL: an open gate admits every key"
    );
    let mut tables = gated_tables(KeyGate::closed(&TABLE));
    assert_eq!(
        pinned_in_turn(&mut tables, &mut PinnedFanOut::new("a/b", None)),
        std::vec![1, 2],
        "a key of the set"
    );
    let mut fan = PinnedFanOut::new("a/c", None);
    assert!(pin_one(&mut tables, &mut fan).is_none(), "a key outside it");
    assert!(
        pin_one(&mut tables, &mut fan).is_none(),
        "a refused walk stays ended"
    );
    assert_eq!(
        tables.key_gate_refused().outside_set,
        1,
        "counted once for the message"
    );
    assert_eq!(
        pinned_in_turn(&mut tables, &mut PinnedFanOut::local("a/c")),
        std::vec![3],
        "the session's own message is not gated"
    );
    assert_eq!(tables.key_gate_refused().total, 1);
}

/// The pinned walk asks the key gate with the class it carries: what a peer's row does not allow
/// reaches no row. Turned red by a walk that asks the gate without the peer's class.
#[cfg(feature = "key-set-closed")]
#[test]
fn a_closed_key_set_drops_from_the_pinned_walk_what_the_peers_row_does_not_allow() {
    use crate::key_catalogue::tests::TABLE;
    use crate::key_gate::tests::{ALLOWANCE, PEER_A, PEER_B};
    let mut tables = gated_tables(KeyGate::closed(&TABLE).with_allowance(&ALLOWANCE));
    let a = ALLOWANCE.class_of(&PEER_A);
    let b = ALLOWANCE.class_of(&PEER_B);
    assert_eq!(
        pinned_in_turn(&mut tables, &mut PinnedFanOut::new("a/b", a)),
        std::vec![1, 2],
        "CONTROL: A's row allows a/b"
    );
    assert!(pinned_in_turn(&mut tables, &mut PinnedFanOut::new("a/b", b)).is_empty());
    assert_eq!(tables.key_gate_refused().peer_not_allowed, 1);
}

/// The one pin takes the rows of the kind its record is handed to and no other: a message's fan
/// on a key a subscriber and a queryable both declare pins the subscriber alone, and a peer
/// token's fan the liveliness subscriber alone, though each other row's pattern meets the key and
/// its origin admits the record. The CONTROL is every kind's row standing in the one table.
/// Turned red by a reach that matches a row by its pattern alone (`handed` dropped from the arm
/// of `FanReach::hears` that reads `KindRecord::Sample`).
#[test]
fn one_pin_takes_the_rows_of_its_records_kind_alone() {
    use crate::row_callback::ListenerKind;
    let mut tables = latched_tables();
    tables
        .declare_subscriber("demo/k", Locality::Any, KeyForm::default(), latched(1))
        .unwrap();
    tables
        .declare_queryable(
            "demo/k",
            Locality::Any,
            false,
            KeyForm::default(),
            latched(2),
        )
        .unwrap();
    tables
        .declare_liveliness_subscriber("demo/k", false, KeyForm::default(), latched(3))
        .unwrap();
    let kinds = |tables: &mut LatchedTables, mut fan: PinnedFanOut<'_>| {
        let mut calls = BoundedVec::<ListenerKind, 8, Static>::new_static();
        assert!(tables.pin(PinReach::Fan(&mut fan), &mut calls, |callback| {
            Some(callback.kind())
        }));
        calls.iter().copied().collect::<Vec<_>>()
    };
    assert_eq!(
        tables.entity_rows().count(),
        3,
        "CONTROL: every kind's row stands in the one table"
    );
    assert_eq!(
        kinds(&mut tables, PinnedFanOut::local("demo/k")),
        std::vec![ListenerKind::Samples],
        "a message pins the subscriber alone"
    );
    assert_eq!(
        kinds(&mut tables, PinnedFanOut::token("demo/k", false)),
        std::vec![ListenerKind::Tokens],
        "a token pins the liveliness subscriber alone"
    );
}

/// The fan of the session's own token, pinned under a later hold than the one that declared it,
/// reaches the liveliness subscribers that stood then and none declared since, whose history reads
/// it. The CONTROL is the fan of a token declared after both rows, which reaches both. Turned red
/// by a fan that is not fenced at the token's id (`PinnedFanOut::declared_as`).
#[cfg(feature = "liveliness-by-key")]
#[test]
fn an_own_tokens_fan_reaches_no_subscriber_declared_since_the_token() {
    let mut tables = latched_tables();
    let declare = |tables: &mut LatchedTables, number| {
        tables
            .declare_liveliness_subscriber("demo/t", true, KeyForm::default(), latched(number))
            .unwrap();
    };
    declare(&mut tables, 1);
    let token = tables.take_entity_id().unwrap();
    assert_eq!(tables.last_entity_id(), token);
    declare(&mut tables, 2);
    let since = tables.take_entity_id().unwrap();
    let reached = |tables: &mut LatchedTables, id| {
        let mut calls = BoundedVec::<_, 8, Static>::new_static();
        let mut fan = PinnedFanOut::token("demo/t", false).declared_as(id);
        assert!(tables.pin_subscribers(&mut fan, &mut calls));
        let rows = numbers(&calls);
        assert!(!end_all(&mut calls));
        rows
    };
    assert_eq!(reached(&mut tables, since), std::vec![1, 2], "CONTROL");
    assert_eq!(reached(&mut tables, token), std::vec![1]);
}

/// A peer token's fan is the same one walk as a message's, over the same table: it pins, in one
/// hold and in the table's order, each liveliness subscriber whose pattern meets its key, and of a
/// historical token only the rows that asked for history, each call of the liveliness kind; a
/// subscriber's row on the same key is passed. A row a callback undeclares after the pin keeps its
/// slot until its pinned call ended; a row declared after the pin is not among its calls. The
/// CONTROL is the message's fan on the key, which pins the subscriber's row alone. Turned red by
/// a token fan that matches by another rule than `token_reaches`, pins the other kind
/// (`FanReach::hears`), or pins a row at a time so that a row declared meanwhile is reached.
// Its rows' patterns read `*` and `**` as wildcards, which a build without them matches as text.
#[cfg(all(
    feature = "keyexpr-wildcard-single",
    feature = "keyexpr-wildcard-double"
))]
#[test]
fn a_tokens_fan_pins_the_liveliness_subscribers_it_reaches_in_one_hold() {
    let mut tables = latched_tables();
    tables
        .declare_subscriber("demo/t", Locality::Any, KeyForm::default(), latched(9))
        .unwrap();
    tables
        .declare_liveliness_subscriber("demo/**", false, KeyForm::default(), latched(1))
        .unwrap();
    tables
        .declare_liveliness_subscriber("other/**", true, KeyForm::default(), latched(2))
        .unwrap();
    let asked = tables
        .declare_liveliness_subscriber("demo/*", true, KeyForm::default(), latched(3))
        .unwrap();
    let pinned = |tables: &mut LatchedTables, mut fan: PinnedFanOut<'_>| {
        let mut calls = BoundedVec::<_, 8, Static>::new_static();
        assert!(tables.pin_subscribers(&mut fan, &mut calls));
        let kinds: Vec<bool> = calls
            .iter()
            .map(|call| kind_of(call) == ListenerKind::Tokens)
            .collect();
        (numbers(&calls), kinds, calls)
    };
    let (rows, kinds, mut calls) = pinned(&mut tables, PinnedFanOut::local("demo/t"));
    assert_eq!(
        (rows, kinds),
        (std::vec![9], std::vec![false]),
        "CONTROL: a message reaches the subscriber's row alone"
    );
    assert!(!end_all(&mut calls));
    let (rows, kinds, mut calls) = pinned(&mut tables, PinnedFanOut::token("demo/t", true));
    assert_eq!(
        (rows, kinds),
        (std::vec![3], std::vec![true]),
        "a historical token reaches only the rows that asked for history"
    );
    assert!(!end_all(&mut calls));
    let (rows, kinds, mut calls) = pinned(&mut tables, PinnedFanOut::token("demo/t", false));
    assert_eq!(
        (rows, kinds),
        (std::vec![1, 3], std::vec![true, true]),
        "a live token reaches every liveliness subscriber its key meets"
    );
    assert!(
        tables
            .undeclare_liveliness_subscriber(asked.handle)
            .unwrap()
            .taken
            .is_none(),
        "its pinned call holds the undeclared row"
    );
    tables
        .declare_liveliness_subscriber("demo/t", false, KeyForm::default(), latched(4))
        .unwrap();
    assert_eq!(
        numbers(&calls),
        std::vec![1, 3],
        "a row declared after the pin is not among its calls"
    );
    assert!(end_all(&mut calls), "the last call of the undeclared row");
    assert!(released(&mut tables, asked.handle));
    assert!(!tables.liveliness_subscribers().holds_slot(asked.handle));
}

/// A declaration's row is counted at its own address by the generation its holder's row was taken
/// at: one more hold there up to one short of the count's bound, whose last hold only the table
/// takes, the holds given back there down to the last, which only the table lets go of; a hold at
/// another generation is neither taken nor given back there, and the row names its own tables and
/// no other.
///
/// # Control
///
/// A `retain` that does not stop short of the bound reds `the last is the table's`; a table hold
/// past the bound reds `the table's own hold meets the bound`; a `release_shared` that lets go
/// of the last reds the assertion that the row stands until `undeclare_keyexpr`; a count that
/// does not carry the generation reds the assertions on the other generation.
#[test]
fn a_rows_count_is_taken_at_its_address_by_its_generation_and_its_last_hold_by_the_table() {
    let mut tables = of_build::<Calls>();
    let other = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/row").unwrap();
    let at: *const _ = tables.keyexprs().declared(declared.handle).unwrap().head();
    // SAFETY: the row stands where it was put until its last hold goes, at the end; the table's
    // calls in between take no `&mut` of it.
    let head = unsafe { &*at };
    assert!(tables.is_own_row(head));
    assert!(
        !other.is_own_row(head),
        "another table's row is not its own"
    );
    assert_eq!(
        (head.id(), head.key_len(), head.holds()),
        (declared.id, "demo/row".len(), 1)
    );
    // The same row at another generation: a declaration that left it, or one that took it since.
    let stranger = core::num::NonZeroU32::new(declared.handle.to_bits().get() ^ 0x0001_0000)
        .and_then(KeyexprHandle::from_bits)
        .unwrap();
    assert_eq!(head.count().retain(stranger), Err(RowHoldRefused::Released));
    assert_eq!(head.count().retain(declared.handle), Ok(()));
    assert!(!head.count().release_shared(stranger));
    assert_eq!(head.holds(), 2);
    while head.count().retain(declared.handle).is_ok() {}
    assert_eq!(
        head.holds(),
        KeyexprHolds::MAX - 1,
        "the last is the table's"
    );
    assert!(tables.retain_keyexpr(declared.handle));
    assert_eq!(head.holds(), KeyexprHolds::MAX);
    assert_eq!(
        head.count().retain(declared.handle),
        Err(RowHoldRefused::Full)
    );
    assert!(
        !tables.retain_keyexpr(declared.handle),
        "the table's own hold meets the bound"
    );
    while head.count().release_shared(declared.handle) {}
    assert_eq!(
        head.holds(),
        1,
        "the last hold is not let go of at the address"
    );
    assert_eq!(tables.keyexprs().len(), 1);
    assert_eq!(tables.undeclare_keyexpr(declared.handle), Some(declared.id));
    assert!(tables.keyexprs().is_empty());
}

/// The close retracts every declaration's count where its row lies: a copy of a hold taken
/// before the close takes none at the row's address, a hold given back there lets go of nothing,
/// and the table's own release finds no count left, while the rows stay where they were put.
///
/// # Control
///
/// A `close_keyexpr_counts` that leaves a count reds the first refusal (the copy is taken); one
/// that removes the rows reds the length kept.
#[test]
fn the_close_retracts_every_declarations_count_where_its_row_lies() {
    let mut tables = of_build::<Calls>();
    let first = tables.declare_keyexpr("demo/close/a").unwrap();
    let second = tables.declare_keyexpr("demo/close/b").unwrap();
    let at: *const _ = tables
        .keyexprs()
        .declared(first.handle)
        .unwrap()
        .head()
        .count();
    // SAFETY: the close removes no row, so the count stands where it was put to the end.
    let count = unsafe { &*at };
    assert_eq!(
        count.retain(first.handle),
        Ok(()),
        "CONTROL: open, a copy holds"
    );
    assert_eq!(count.holds(), 2);
    tables.close_keyexpr_counts();
    assert_eq!(
        count.retain(first.handle),
        Err(RowHoldRefused::Released),
        "a copy after the close takes no hold"
    );
    assert_eq!(count.holds(), 0, "no holder is counted");
    assert!(
        !count.release_shared(first.handle),
        "a hold given back at the row lets go of nothing"
    );
    assert!(!tables.retain_keyexpr(second.handle));
    assert_eq!(
        tables.undeclare_keyexpr(second.handle),
        None,
        "nothing to retract"
    );
    assert_eq!(tables.keyexprs().len(), 2, "the rows stay where they lie");
}

/// A hold of a retracted declaration is counted apart from every later declaration: a copy takes
/// none at the row, those counted are given back there but the last, which the tables take and
/// free the slot by, and a later declaration takes a row of its own until then. The slot taken
/// again counts the later declaration's holders only, which a stale hold neither takes nor gives
/// back.
///
/// # Control
///
/// A retraction that frees the slot while holds are counted reds the row the second declaration
/// takes; a word that does not carry the slot's generation reds the stale hold's last assertions.
#[test]
fn a_retracted_hold_is_counted_apart_from_every_later_declaration() {
    let mut tables = held_tables(&small_rows());
    let first = tables.declare_keyexpr("demo/row/first").unwrap();
    let at: *const _ = tables
        .keyexprs()
        .declared(first.handle)
        .unwrap()
        .head()
        .count();
    // SAFETY: the table keeps its rows where they were put, and a counted hold keeps the first
    // declaration's slot; the count is read while it or a later declaration stands there.
    let head = unsafe { &*at };
    assert_eq!(head.retain(first.handle), Ok(()));
    assert_eq!(tables.retract_keyexpr(first.handle), Some(first.id));
    assert_eq!(
        head.retain(first.handle),
        Err(RowHoldRefused::Released),
        "a copy of a retracted declaration takes no hold"
    );
    assert_eq!(head.holds(), 2, "its holds stay counted");
    let second = tables.declare_keyexpr("demo/row/second").unwrap();
    let elsewhere: *const _ = tables
        .keyexprs()
        .declared(second.handle)
        .unwrap()
        .head()
        .count();
    assert!(
        !core::ptr::eq(at, elsewhere),
        "the second declaration takes a row of its own"
    );
    assert!(
        head.release_shared(first.handle),
        "a hold that is not the last is given back at the row"
    );
    assert!(
        !head.release_shared(first.handle),
        "the last goes to the tables"
    );
    assert_eq!(head.holds(), 1);
    assert_eq!(
        tables.undeclare_keyexpr(first.handle),
        None,
        "which free the slot with nothing to retract again"
    );
    assert_eq!(tables.keyexprs().len(), 1);
    let third = tables.declare_keyexpr("demo/row/third").unwrap();
    let again: *const _ = tables
        .keyexprs()
        .declared(third.handle)
        .unwrap()
        .head()
        .count();
    assert!(core::ptr::eq(at, again), "the freed slot is taken again");
    assert_ne!(third.handle, first.handle, "at the slot's next generation");
    assert_eq!(
        head.retain(first.handle),
        Err(RowHoldRefused::Released),
        "a stale hold takes none of the later declaration"
    );
    assert_eq!(head.retain(third.handle), Ok(()));
    assert!(
        !head.release_shared(first.handle),
        "and gives back none of it"
    );
    assert_eq!(head.holds(), 2);
}

/// Holds of a retracted declaration are given back at its row's count from another thread, with no
/// lock of the session, while the session's thread declares, retracts and gives back later
/// declarations, in every schedule and every store each step may read that the model checker
/// searches: each declaration takes a row of its own, and each give-back lets go of one hold. That
/// the count races no write of the tables is the interpreter's to say (`interpreted`).
///
/// # Control
///
/// A retraction that frees the slot while holds are counted reds the row a later declaration
/// takes.
#[cfg(feature = "model")]
#[test]
fn a_retracted_hold_given_back_on_another_thread_lets_go_of_one_hold() {
    use wz_host_sync::model::{check, scope};
    const HOLDS: usize = 2;
    check(|| {
        let (mut tables, _) = placed::<Calls>(&rows(), PLACED_KEY_BYTES);
        let first = tables.declare_keyexpr("demo/race/first").unwrap();
        // SAFETY: the declaration's own hold, at the address of its row, in tables that keep their
        // rows apart from themselves and stand past the scope that reads it.
        let own = unsafe { KeyHold::taken(first.handle, first.at) };
        // SAFETY: the tables stand past the scope.
        let count = unsafe { KeyexprFacts::count_at(first.at) };
        for _ in 0..HOLDS {
            assert_eq!(count.retain(first.handle), Ok(()));
        }
        assert_eq!(tables.retract_keyexpr(first.handle), Some(first.id));
        scope(|threads| {
            let giver = threads.spawn(|| {
                (0..HOLDS)
                    .filter(|_| count.release_shared(first.handle))
                    .count()
            });
            for _ in 0..HOLDS {
                let again = tables.declare_keyexpr("demo/race/again").unwrap();
                assert_ne!(
                    again.handle.place(),
                    first.handle.place(),
                    "a row of its own"
                );
                assert!(tables.retract_keyexpr(again.handle).is_some());
                assert_eq!(tables.undeclare_keyexpr(again.handle), None);
            }
            assert_eq!(giver.join(), HOLDS, "every hold but the last");
        });
        own.release(&GivenBack::default());
        assert_eq!(tables.undeclare_keyexpr(first.handle), None);
        assert!(tables.keyexprs().is_empty(), "the last hold freed the slot");
    });
}

/// A declaration's row keeps its key's length in the integer of its table's policy: on a bounded
/// policy the narrowest the build's bound on a key's length fits, so the row's head is as small as
/// its fields allow, and on the growable one `u32`, which takes every key the wire can name. The
/// head's fields are the facts a holder reads (the count, the id, the links), then the length in
/// the first bytes they leave, then the tables' address.
///
/// # Control
///
/// A `KeyLen` chosen apart from the bound reds the width assertion; a bounded policy that keeps
/// the growable one's integer, or facts kept as one field of the head, which pads them to their
/// alignment, reds the size of its head on a build that keeps no links.
#[test]
fn a_bounded_rows_key_length_is_as_wide_as_the_builds_bound() {
    let width = if caps::MAX_KEYEXPR_BYTES <= usize::from(u16::MAX) {
        2
    } else {
        4
    };
    assert_eq!(core::mem::size_of::<caps::KeyLen>(), width);
    let links = crate::link_restriction::RowLinks::ANY;
    let facts_end = (4_usize + 2).next_multiple_of(core::mem::align_of_val(&links))
        + core::mem::size_of_val(&links);
    assert_eq!(
        core::mem::size_of::<KeyexprHead<<Static as Storage>::KeyLen>>(),
        (facts_end.next_multiple_of(width) + width).next_multiple_of(core::mem::size_of::<usize>())
            + core::mem::size_of::<usize>(),
        "the length takes the first bytes the facts leave, before the tables' address"
    );
}

/// A growable table keeps a key of any length the wire can name, past a bounded policy's
/// narrowest integer: its rows keep the length in `u32`.
///
/// # Control
///
/// A growable policy that keeps the bounded policies' integer reds the width assertion, and one
/// that refuses or cuts a key past `u16` reds the declaration's.
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn a_growable_rows_key_length_takes_a_key_past_u16() {
    assert_eq!(
        core::mem::size_of::<<crate::bounded::Heap as Storage>::KeyLen>(),
        4
    );
    type Growable = SessionTables<Calls, crate::bounded::Heap>;
    let mut tables = Growable::new();
    let long = "k".repeat(usize::from(u16::MAX) + 1);
    let declared = tables
        .declare_keyexpr(&long)
        .expect("no bound on a growable table's key");
    let row = tables.keyexprs().declared(declared.handle).unwrap();
    assert_eq!(row.head().key_len(), long.len());
    assert_eq!(row.key(), long);
}

/// Rows of a growable table stay where they were put however many declarations come after them,
/// past the build's bound: the table grows by pages that are only ever added, with no bound but
/// the allocator's. Turned red by a column that moves its rows to grow (the first row's address
/// changes) or one held to the build's bound (a declaration past it refused).
#[cfg(all(feature = "alloc", not(feature = "heap-tables-refused")))]
#[test]
fn growable_rows_stay_where_they_were_put_past_the_builds_bound() {
    type Growable = SessionTables<Calls, crate::bounded::Heap>;
    let mut tables = Growable::new();
    let first = tables.declare_keyexpr("k/0").unwrap();
    let at = |tables: &Growable| -> *const KeyexprHead<u32> {
        tables.keyexprs().declared(first.handle).unwrap().head()
    };
    let before = at(&tables);
    let past = caps::MAX_DECLARED_KEYEXPRS + 64;
    for n in 1..=past {
        tables.declare_keyexpr(&std::format!("k/{n}")).unwrap();
    }
    assert_eq!(tables.keyexprs().len(), past + 1, "no declaration refused");
    assert_eq!(at(&tables), before, "the first row is where it was put");
}

/// A holder's reference finds a declaration by one lookup, whichever reader asks: the row it kept
/// while that row still holds its id, else the declaration of its id, else none. A slot freed and
/// taken by a new declaration is read as the new one only by the new id. Turned red by a lookup
/// that takes a row whose id is another's, or that reads the key off a row other than the one it
/// found.
#[test]
fn a_reference_finds_its_declaration_by_one_lookup_for_every_reader() {
    use crate::named_key::NamedKey;
    let mut tables = of_build::<Calls>();
    let first = tables.declare_keyexpr("demo/a").unwrap();
    let old = tables.declare_keyexpr("demo/k").unwrap();
    let last = tables.declare_keyexpr("demo/z").unwrap();
    assert_eq!(tables.retract_keyexpr(old.handle), Some(old.id));
    assert_eq!(tables.undeclare_keyexpr(old.handle), None, "its last hold");
    let new = tables.declare_keyexpr("demo/k").unwrap();
    assert_ne!(new.id, old.id);
    assert_eq!(
        new.handle.place(),
        old.handle.place(),
        "the slot its last hold freed is taken again"
    );

    let kept_old = KeyexprRef {
        id: new.id,
        row: Some(old.handle),
    };
    assert_eq!(
        tables.keyexpr_at(kept_old),
        Some(new.handle),
        "found by its id"
    );
    assert_eq!(
        tables.named_at("demo/k/x", kept_old),
        tables.named_by("demo/k/x", new.id)
    );
    assert_ne!(
        tables.named_at("demo/k/x", kept_old),
        NamedKey::literal("demo/k/x")
    );

    let stale = KeyexprRef {
        id: old.id,
        row: Some(new.handle),
    };
    assert_eq!(tables.keyexpr_at(stale), None, "a row of another id");
    assert_eq!(tables.keyexpr_by_id(old.id), None);
    assert_eq!(
        tables.named_at("demo/k/x", stale),
        NamedKey::literal("demo/k/x")
    );

    for kept in [first, last] {
        let at = KeyexprRef {
            id: kept.id,
            row: Some(kept.handle),
        };
        assert_eq!(tables.keyexpr_at(at), Some(kept.handle));
        assert_eq!(tables.keyexpr_by_id(kept.id), Some(kept.handle));
    }
}

/// The gets of `claim` as a hand-out walks them.
fn claimed(tables: &Tables, claim: EndedGets) -> Vec<(PendingGetHandle, GetFate)> {
    let mut cursor = 0;
    core::iter::from_fn(|| tables.next_to_end(GetsPicked::Claim(claim), &mut cursor)).collect()
}

/// A hold takes the gets that ended under it and no other: a claim names each of its gets once, the
/// answered and the timed out, and neither a get that stands nor one another claim took, whichever
/// lies first; a claim with nothing ended since the last is none. A get of a claim that is retired
/// before it was handed out leaves the rest of the claim to find, its last among them. The CONTROL
/// is the tables before a get ended, which hold no claim. Turned red by a claim that takes the ends
/// of the one before it, by a walk that picks every ended get, or by one that stops short where a
/// get of the claim left.
#[test]
fn a_claim_names_the_gets_its_own_hold_ended() {
    let mut tables = of_build::<Calls>();
    let gets: Vec<_> = (0..5)
        .map(|callback| begun_get(&mut tables, GetKind::Query, callback).handle)
        .collect();
    assert_eq!(tables.take_ended_gets(), None, "CONTROL: no get ended");
    assert!(tables.time_out_get(gets[3]));
    let first = tables.take_ended_gets().expect("a get ended");
    assert_eq!(tables.take_ended_gets(), None, "and is taken once");
    for (get, answered) in [(gets[0], true), (gets[2], false), (gets[4], true)] {
        if answered {
            assert_eq!(
                tables.settle_get_issue(get, &[], None),
                Some(LegEnded::Over)
            );
        } else {
            assert!(tables.time_out_get(get));
        }
    }
    let second = tables.take_ended_gets().expect("three gets ended");
    assert_eq!(claimed(&tables, first), [(gets[3], GetFate::TimedOut)]);
    assert_eq!(
        claimed(&tables, second),
        [
            (gets[0], GetFate::Answered),
            (gets[2], GetFate::TimedOut),
            (gets[4], GetFate::Answered)
        ]
    );
    assert!(tables.cancel_get(gets[4], |_| {}).is_some());
    assert!(tables.cancel_get(gets[0], |_| {}).is_some());
    assert_eq!(
        claimed(&tables, second),
        [(gets[2], GetFate::TimedOut)],
        "the claim's first and last gone, the one between is found"
    );
    assert_eq!(claimed(&tables, first), [(gets[3], GetFate::TimedOut)]);
    assert!(tables.cancel_get(gets[2], |_| {}).is_some());
    assert!(tables.cancel_get(gets[3], |_| {}).is_some());
    assert_eq!(claimed(&tables, second), []);
    assert_eq!(
        tables.kept_pending_get(gets[1]).map(GetRow::fate),
        Some(GetFate::Standing),
        "CONTROL: the get that stood stands"
    );
}

/// The take of a claim of one get reads that get's row by its handle and no other row, so its
/// cursor ends past every row wherever the get lies, and a second take is none; a claim of more
/// walks from one of its gets to the next. A get of a claim of one that left before its take, its
/// slot another get's by then, is taken by none, and the other stands unmarked. Turned red by a
/// claim of one that names no get (its cursor stops past the row it found), or by a take that
/// reads the row in the get's place whatever its generation.
#[test]
fn a_claim_of_one_get_is_taken_by_its_name() {
    let mut tables = of_build::<Calls>();
    let gets: Vec<_> = (0..4)
        .map(|callback| begun_get(&mut tables, GetKind::Query, callback).handle)
        .collect();
    let take = |tables: &mut Tables, claim, cursor: &mut usize| {
        tables
            .taken_get(GetsPicked::Claim(claim), cursor, &mut Ender::default())
            .map(|taken| (taken.handle, taken.end, taken.more))
    };
    assert!(tables.time_out_get(gets[2]));
    let one = tables.take_ended_gets().expect("a get ended");
    for get in [gets[0], gets[3]] {
        assert!(tables.time_out_get(get));
    }
    let more = tables.take_ended_gets().expect("two gets ended");
    let mut cursor = 0;
    assert_eq!(
        take(&mut tables, one, &mut cursor),
        Some((gets[2], GetFate::TimedOut, false))
    );
    assert_eq!(cursor, usize::MAX);
    assert_eq!(take(&mut tables, one, &mut cursor), None);
    let mut cursor = 0;
    assert_eq!(
        take(&mut tables, more, &mut cursor),
        Some((gets[0], GetFate::TimedOut, true))
    );
    assert_eq!(cursor, 1, "CONTROL: a claim of more walks on");
    assert_eq!(
        take(&mut tables, more, &mut cursor),
        Some((gets[3], GetFate::TimedOut, false))
    );
    assert!(tables.time_out_get(gets[1]));
    let gone = tables.take_ended_gets().expect("the last get ended");
    assert!(tables.cancel_get(gets[1], |_| {}).is_some());
    let after: Vec<_> = (4..8)
        .map(|callback| begun_get(&mut tables, GetKind::Query, callback).handle)
        .collect();
    assert_eq!(take(&mut tables, gone, &mut 0), None);
    for get in after {
        assert_eq!(
            tables.kept_pending_get(get).map(GetRow::fate),
            Some(GetFate::Standing)
        );
    }
}

/// The gets two holds leave for another thread are taken together by the first that asks, and by it
/// alone; a hold that took its own ends meanwhile keeps them. The CONTROL is the leave with nothing
/// ended, which leaves none. Turned red by a leave that drops what an earlier one left, by left
/// gets a claim of another hold takes, or by a second taker that finds them again.
#[test]
fn gets_left_for_another_thread_are_taken_once_and_together() {
    let mut tables = of_build::<Calls>();
    let gets: Vec<_> = (0..3)
        .map(|callback| begun_get(&mut tables, GetKind::Query, callback).handle)
        .collect();
    assert!(!tables.leave_ended_gets(), "CONTROL: no get ended");
    assert_eq!(tables.take_left_gets(), None, "CONTROL: none was left");
    assert!(tables.time_out_get(gets[2]));
    assert!(tables.leave_ended_gets());
    assert!(tables.time_out_get(gets[1]));
    let own = tables.take_ended_gets().expect("a get ended");
    assert_eq!(claimed(&tables, own), [(gets[1], GetFate::TimedOut)]);
    assert!(tables.time_out_get(gets[0]));
    assert!(tables.leave_ended_gets());
    let left = tables.take_left_gets().expect("two gets were left");
    assert_eq!(
        claimed(&tables, left),
        [(gets[0], GetFate::TimedOut), (gets[2], GetFate::TimedOut)]
    );
    assert_eq!(tables.take_left_gets(), None, "taken by the first alone");
    assert_eq!(claimed(&tables, own), [(gets[1], GetFate::TimedOut)]);
}

/// The facts of the entity a row names, read by its table: its id and the declaration it holds,
/// as bits to compare.
fn facts_of(
    tables: &Tables,
    row: DeclaredRow,
) -> Option<(EntityId, Option<core::num::NonZeroU32>)> {
    tables
        .entity_of(row)
        .map(|(id, held)| (id, held.map(Handle::to_bits)))
}

/// One undeclaration serves every kind of entity, the kind read off the row's table: each row is
/// answered with its own id and its own callback, its hold of its prefix let go, and its table no
/// longer holds it.
///
/// # Control
///
/// A live subscriber's bits named as a row of any other table are answered by nothing, the
/// subscriber left standing. An arm of
/// `SessionTables::end_entity` that undeclared another kind's table, or wrapped the callback
/// in another kind's variant, reds the `taken` line.
#[test]
fn one_undeclaration_takes_a_row_of_every_kind_by_its_table() {
    let mut tables = of_build::<Calls>();
    let prefix = tables.declare_keyexpr("demo").unwrap();
    let alone = tables.keyexprs().declared(prefix.handle).unwrap().holds();
    let form = KeyForm {
        prefix: Some(prefix.handle),
        own: None,
        retraction: Retraction::ById,
    };
    let sub = tables
        .declare_subscriber("demo/s", Locality::Any, form, 1)
        .unwrap();
    let qbl = tables
        .declare_queryable("demo/q", Locality::Any, true, form, 2)
        .unwrap();
    let token = tables.declare_token("demo/t", form).unwrap();
    let live = tables
        .declare_liveliness_subscriber("demo/l", true, form, 3)
        .unwrap();
    let rows = [
        DeclaredRow::of(sub.handle),
        DeclaredRow::of(qbl.handle),
        DeclaredRow::of(token.handle),
        DeclaredRow::of(live.handle),
    ];
    let ids = [sub.id, qbl.id, token.id, live.id];
    for (row, id) in rows.iter().zip(ids) {
        assert_eq!(
            facts_of(&tables, *row),
            Some((id, Some(prefix.handle.to_bits()))),
            "each row is read by its own table"
        );
        assert!(tables.holds_row(*row, None));
    }
    let keyexpr = DeclaredRow::of(prefix.handle);
    assert!(tables.entity_of(keyexpr).is_none());
    for table in [
        DeclaredTable::Interests,
        DeclaredTable::Queryables,
        DeclaredTable::Tokens,
        DeclaredTable::LivelinessSubscribers,
        DeclaredTable::MatchingListeners,
    ] {
        let other = DeclaredRow {
            table,
            row: rows[0].row,
        };
        assert!(
            tables.undone(other, None, Going::Told, false).is_none(),
            "{table:?} over a live subscriber's bits names no row of it"
        );
    }
    let taken: Vec<(EntityId, u8, u32)> = rows
        .iter()
        .map(|row| {
            let undeclared = tables.undeclare_entity(*row).unwrap();
            let (kind, callback) = match undeclared.taken.unwrap() {
                TakenRow::Subscriber(n) => (0, n),
                TakenRow::Queryable(n) => (1, n),
                TakenRow::Token => (2, 0),
                TakenRow::LivelinessSubscriber(n) => (3, n),
                TakenRow::WriteFilter => (4, 0),
                TakenRow::Matching(n) => (5, n),
                #[cfg(feature = "declaration-aggregation")]
                TakenRow::Aggregate => (6, 0),
            };
            (undeclared.id, kind, callback)
        })
        .collect();
    assert_eq!(
        taken,
        [
            (sub.id, 0, 1),
            (qbl.id, 1, 2),
            (token.id, 2, 0),
            (live.id, 3, 3)
        ]
    );
    for row in rows {
        assert!(!tables.holds_row(row, None), "the row left its slot");
        assert!(tables.entity_of(row).is_none());
        assert!(
            tables.undeclare_entity(row).is_none(),
            "a stale row is undeclared once"
        );
    }
    assert_eq!(
        tables.keyexprs().declared(prefix.handle).unwrap().holds(),
        alone,
        "each kind let its hold go"
    );
}

/// One declaration serves every kind of entity, the kind read off the ask: each is put in its own
/// table, numbered in turn, and named by a row of that table with the key it keeps; a refusal
/// hands back what the caller drops, of the kind it asked.
///
/// # Control
///
/// An arm of `SessionTables::declare_entity` that declared another kind reds the `tables` line;
/// one that wrapped a refused callback in another kind's variant reds a `matches!` line.
#[test]
fn one_declaration_puts_an_entity_of_every_kind_in_its_own_table() {
    let mut tables = of_build::<Calls>();
    let asks = [
        EntityAsk::subscriber(Locality::Any, 1),
        EntityAsk::queryable(Locality::Any, true, false, 2),
        EntityAsk::token(),
        EntityAsk::liveliness_subscriber(false, 3),
    ];
    let declared: Vec<DeclaredEntity> = asks
        .into_iter()
        .map(|ask| {
            let declared = tables
                .declare_entity("demo/e", KeyForm::default(), ask)
                .unwrap();
            // SAFETY: the row the loan lies in stands, and the tables were not borrowed since it was
            // put: a fixed table's row is reached by its address only until they are next borrowed
            // to change.
            assert_eq!(unsafe { KeyLoan::lent_text(declared.loan) }, "demo/e");
            declared
        })
        .collect();
    assert_eq!(
        declared.iter().map(|d| d.row.table).collect::<Vec<_>>(),
        [
            DeclaredTable::Subscribers,
            DeclaredTable::Queryables,
            DeclaredTable::Tokens,
            DeclaredTable::LivelinessSubscribers
        ],
        "tables"
    );
    assert_eq!(
        declared.iter().map(|d| d.id).collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );
    for d in &declared {
        assert_eq!(tables.entity_of(d.row).map(|(id, _)| id), Some(d.id));
    }
    let mut fixed = fixed_tables();
    let long = "k".repeat(caps::MAX_KEYEXPR_BYTES + 1);
    let refused = fixed
        .declare_entity(
            &long,
            KeyForm::default(),
            EntityAsk::queryable(Locality::Any, false, false, 5),
        )
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::KeyexprTooLong);
    assert!(matches!(refused.callback, TakenRow::Queryable(5)));
    let refused = fixed
        .declare_entity(&long, KeyForm::default(), EntityAsk::token())
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::KeyexprTooLong);
    assert!(matches!(refused.callback, TakenRow::Token));
}

/// A write filter is declared by the one declaration of every kind: its row is in the Interests'
/// table, holds the declaration its key is named by, and is numbered by its Interest, or by the id
/// it spends when it asks nothing; a refused one spends none and hands back a filter's nothing.
///
/// # Control
///
/// An arm of `SessionTables::declare_entity` that put the filter in another table reds `table`;
/// one that held the form's `own` in place of its `prefix` reds `held`; one that spent no id
/// for a filter asking nothing reds `spent`; one that kept the id a refused filter took reds
/// `given back`.
#[test]
fn a_write_filter_is_declared_by_the_one_declaration() {
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/f").unwrap();
    let filter = |ask| EntityAsk::WriteFilter {
        plane: Plane::Subscribers,
        count_local: false,
        count_peers: true,
        ask,
        schema: None,
    };
    let form = KeyForm {
        prefix: Some(declared.handle),
        ..KeyForm::default()
    };
    let asking = tables
        .declare_entity("demo/f", form, filter(Some(false)))
        .unwrap();
    assert_eq!(asking.row.table, DeclaredTable::Interests, "table");
    assert_eq!(asking.id, 1);
    let handle: WriteFilterHandle = asking.row.handle().unwrap();
    let row = tables.write_filters().get(handle).unwrap();
    assert_eq!(
        tables.filter_interest(row).map(|interest| interest.id),
        Some(asking.id)
    );
    assert_eq!(row.own(), Some(declared.handle), "held");
    assert_eq!(lent_with(asking.loan), Some(declared.handle));
    // SAFETY: the row the loan lies in stands.
    assert_eq!(unsafe { KeyLoan::lent_text(asking.loan) }, "demo/f");

    let quiet = tables
        .declare_entity("demo/q", KeyForm::default(), filter(None))
        .unwrap();
    assert_eq!(quiet.id, 2, "spent");
    let handle: WriteFilterHandle = quiet.row.handle().unwrap();
    assert!(!tables.write_filters().get(handle).unwrap().asks_peers());
    let token = tables
        .declare_entity("demo/t", KeyForm::default(), EntityAsk::token())
        .unwrap();
    assert_eq!(token.id, 3);

    let mut fixed = fixed_tables();
    let long = "k".repeat(caps::MAX_KEYEXPR_BYTES + 1);
    let refused = fixed
        .declare_entity(&long, KeyForm::default(), filter(None))
        .unwrap_err();
    assert!(matches!(refused.callback, TakenRow::WriteFilter));
    let token = fixed
        .declare_entity("demo/t", KeyForm::default(), EntityAsk::token())
        .unwrap();
    assert_eq!(token.id, 1, "given back");
}

/// A write filter's row keeps its entity's schema as given, bytes no one reads as text, an empty
/// one as no bytes and none as none; its key loan and its facts lie in the row, the facts zero at
/// the put, and the loan's address finds the filter's row again where an address in the row that
/// is not the loan's finds none.
///
/// # Control
///
/// A schema kept as other bytes, or not kept, reds `schema`; facts not zeroed at the put red
/// `facts`; a loan read back as another row's, or found from another of the row's addresses,
/// reds `loan`.
#[test]
fn a_write_filters_row_keeps_its_schema_loan_and_facts() {
    let mut tables = of_build::<Calls>();
    let schema = [0xff_u8, 0x00, 0xc3, 0x28];
    let filter = |schema| EntityAsk::WriteFilter {
        plane: Plane::Subscribers,
        count_local: false,
        count_peers: true,
        ask: None,
        schema,
    };
    let with = tables
        .declare_entity("demo/s", KeyForm::default(), filter(Some(&schema[..])))
        .unwrap();
    let empty = tables
        .declare_entity("demo/e", KeyForm::default(), filter(Some(&[][..])))
        .unwrap();
    let none = tables
        .declare_entity("demo/n", KeyForm::default(), filter(None))
        .unwrap();
    let (with, empty, none): (WriteFilterHandle, WriteFilterHandle, WriteFilterHandle) = (
        with.row.handle().unwrap(),
        empty.row.handle().unwrap(),
        none.row.handle().unwrap(),
    );
    let rows = tables.write_filters();
    let with_row = rows.get(with).unwrap();
    assert_eq!(with_row.schema(), Some(&schema[..]), "schema");
    assert_eq!(rows.get(empty).unwrap().schema(), Some(&[][..]));
    assert_eq!(rows.get(none).unwrap().schema(), None);
    assert_eq!(with_row.filter_facts().entity(), 0, "facts");
    assert_eq!(
        tables.filter_of_key_loan(with_row.key_loan()),
        Some(with),
        "loan"
    );
    assert_eq!(
        tables.filter_of_key_loan(rows.get(none).unwrap().key_loan()),
        Some(none)
    );
    let facts_at = core::ptr::NonNull::from(with_row.filter_facts()).cast();
    assert_eq!(tables.filter_of_key_loan(facts_at), None, "loan");
}

/// A write filter's row keeps its ABI's word and its entity's id in the facts beside the loan of
/// its key, the word zero at the put and the id zero for a filter declared apart from an entity,
/// both reached from the loan's address the row answers, each row's its own.
///
/// # Control
///
/// A word not zeroed at the put reds `zero`; facts reached from the loan's address that are not
/// the row's (`FilterFacts::beside_loan` off the row's words) red `beside`; an id read from
/// another word reds `entity`; one row's word moved by another's store reds `apart`.
#[test]
fn a_write_filters_row_keeps_its_abis_word_beside_its_facts() {
    use core::sync::atomic::Ordering;
    let mut tables = of_build::<Calls>();
    let filter = || EntityAsk::WriteFilter {
        plane: Plane::Subscribers,
        count_local: false,
        count_peers: true,
        ask: None,
        schema: None,
    };
    let one = tables
        .declare_entity("demo/one", KeyForm::default(), filter())
        .unwrap();
    let two = tables
        .declare_entity("demo/two", KeyForm::default(), filter())
        .unwrap();
    let (one, two): (WriteFilterHandle, WriteFilterHandle) =
        (one.row.handle().unwrap(), two.row.handle().unwrap());
    let rows = tables.write_filters();
    let (one, two) = (rows.get(one).unwrap(), rows.get(two).unwrap());
    // SAFETY: the loans' addresses are the rows', which stand for this test.
    let (at_one, at_two) = unsafe {
        (
            FilterFacts::beside_loan(one.key_loan()),
            FilterFacts::beside_loan(two.key_loan()),
        )
    };
    assert!(core::ptr::eq(at_one, one.filter_facts()), "beside");
    assert!(core::ptr::eq(at_two, two.filter_facts()), "beside");
    assert_eq!((at_one.entity(), at_two.entity()), (0, 0), "entity");
    assert_eq!(at_one.word().load(Ordering::Relaxed), 0, "zero");
    assert_eq!(at_two.word().load(Ordering::Relaxed), 0, "zero");
    at_one.word().store(0x5150_a0a0, Ordering::Relaxed);
    assert_eq!(
        one.filter_facts().word().load(Ordering::Relaxed),
        0x5150_a0a0,
        "beside"
    );
    assert_eq!(at_two.word().load(Ordering::Relaxed), 0, "apart");
    assert_eq!(
        two.filter_facts().word().load(Ordering::Relaxed),
        0,
        "apart"
    );
}

/// A facts word made of an entity's levels and the packed id of its encoding reads both back, its
/// ABI's bits left clear; a word made with no encoding reads none, and a packed id past the bits
/// the word keeps it in makes none. Turned red by a `FilterFacts::word_of` that lays the packed id
/// where `FilterFacts::encoding` does not read it, over the levels, or into the ABI's bits.
#[test]
fn a_facts_word_reads_back_the_levels_and_the_encoding_it_is_made_of() {
    use crate::qos::QosLevels;
    let levels = QosLevels {
        congestion_control: crate::qos::CongestionControl::Block,
        priority: crate::qos::Priority::from_wire(6),
        is_express: true,
        reliability: crate::reliability::Reliability::BestEffort,
        destination: crate::locality::Locality::Remote,
    };
    let widest = (1 << FilterFacts::ENCODING_BITS) - 1;
    for encoding in [None, Some(0), Some(3), Some(widest)] {
        let word = FilterFacts::word_of(levels, encoding).expect("a packed id within its bits");
        let facts = FilterFacts::of(0, word, 0);
        assert_eq!(facts.levels(), levels, "{encoding:?}");
        assert_eq!(facts.encoding(), encoding, "{encoding:?}");
        assert_eq!(
            word >> FilterFacts::KIND_AT,
            0,
            "{encoding:?}: the ABI's bits are clear"
        );
    }
    assert_eq!(FilterFacts::word_of(levels, Some(widest + 1)), None);
}

/// The options a write of the facts is sent the general way with are read off the word: its
/// reliability and destination, its kind, and for a put the encoding with the schema `schema`
/// reads, asked only for a packed id that says it has one; a delete carries no encoding and asks
/// for no schema. Turned red by a `FilterFacts::options` that leaves the levels off, lays the
/// encoding on a delete, or reads the schema of an encoding that has none.
#[cfg(all(feature = "alloc", feature = "pubsub-encoding"))]
#[test]
fn a_facts_options_are_the_levels_and_the_encoding_it_keeps() {
    use crate::publish_options::QosLevels;
    use crate::sample::SampleKind;
    let levels = QosLevels {
        congestion_control: crate::qos::CongestionControl::Block,
        priority: crate::qos::Priority::from_wire(6),
        is_express: true,
        reliability: crate::sample::Reliability::BestEffort,
        destination: crate::locality::Locality::Remote,
    };
    let schema: &[u8] = b"utf8";
    for (packed_id, with_schema) in [(4, false), (5, true)] {
        let facts = FilterFacts::of(0, FilterFacts::word_of(levels, Some(packed_id)).unwrap(), 0);
        let asked = Cell::new(0);
        let read = || {
            asked.set(asked.get() + 1);
            Some(schema)
        };
        let put = facts.options(SampleKind::Put, &read);
        assert_eq!(put.kind, SampleKind::Put);
        assert_eq!(put.reliability, levels.reliability, "{packed_id}");
        assert_eq!(put.allowed_destination, levels.destination, "{packed_id}");
        let encoding = put
            .encoding
            .as_ref()
            .map(crate::publish_options::PublishEncoding::view)
            .expect("a put carries its encoding");
        assert_eq!(encoding.packed_id, packed_id);
        assert_eq!(encoding.schema, with_schema.then_some(schema));
        assert_eq!(asked.get(), usize::from(with_schema), "{packed_id}");
        let del = facts.options(SampleKind::Del, &|| panic!("a delete reads no schema"));
        assert_eq!(del.kind, SampleKind::Del);
        assert!(del.encoding.is_none(), "{packed_id}: a delete carries none");
        assert_eq!(del.reliability, levels.reliability, "{packed_id}");
    }
}

/// The facts word is laid on options a caller brings: its levels over theirs, its encoding only on
/// a put that carries none, the caller's kept, and none on a delete. Turned red by a
/// `FilterFacts::lay_word` that lays the encoding over the caller's or on a delete, or leaves the
/// levels off.
#[cfg(all(feature = "alloc", feature = "pubsub-encoding"))]
#[test]
fn a_facts_word_is_laid_under_what_a_put_brings() {
    use crate::publish_options::{PublishOptions, QosLevels};
    use crate::sample::{EncodingRef, SampleKind};
    let levels = QosLevels {
        congestion_control: crate::qos::CongestionControl::Block,
        priority: crate::qos::Priority::from_wire(6),
        is_express: true,
        reliability: crate::sample::Reliability::BestEffort,
        destination: crate::locality::Locality::Remote,
    };
    let word = FilterFacts::word_of(levels, Some(4)).unwrap();
    let brought = EncodingRef {
        packed_id: 8,
        schema: None,
    };
    let mut carried = PublishOptions::put();
    carried.set_encoding_ref(brought);
    FilterFacts::lay_word(word, &mut carried, &|| {
        panic!("a carried encoding reads no schema")
    });
    assert_eq!(carried.reliability, levels.reliability);
    assert_eq!(carried.allowed_destination, levels.destination);
    let kept = carried
        .encoding
        .as_ref()
        .map(crate::publish_options::PublishEncoding::view);
    assert_eq!(kept, Some(brought), "the caller's encoding is kept");
    let mut bare = PublishOptions::put();
    FilterFacts::lay_word(word, &mut bare, &|| None);
    let laid = bare
        .encoding
        .as_ref()
        .map(crate::publish_options::PublishEncoding::view);
    assert_eq!(laid.map(|encoding| encoding.packed_id), Some(4));
    let mut deleted = PublishOptions::put().with_kind(SampleKind::Del);
    FilterFacts::lay_word(word, &mut deleted, &|| None);
    assert!(deleted.encoding.is_none(), "a delete carries none");
    assert_eq!(deleted.reliability, levels.reliability);
}

/// A write filter's plain way is read off the levels its facts word keeps: the levels stated are
/// kept in the word's low bits, the bits above them as the entity's ABI left them, and the facts a
/// bare put is sent from are those the levels make; a general way keeps none. Turned red by a
/// `SessionTables::keep_write_filter_plain` that writes the levels over the ABI's bits or keeps
/// none, or a `WriteFilterRow::plain_params` read from anything but the word.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
#[test]
fn a_write_filters_plain_way_is_read_off_the_levels_its_word_keeps() {
    use crate::publish_options::QosLevels;
    use core::sync::atomic::Ordering;
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "demo/x", false)
        .unwrap()
        .handle;
    let levels = QosLevels {
        congestion_control: crate::qos::CongestionControl::Block,
        priority: crate::qos::Priority::from_wire(2),
        is_express: true,
        reliability: crate::sample::Reliability::BestEffort,
        destination: Locality::Remote,
    };
    let above = 0b1_0110 << FilterFacts::KIND_AT
        | FilterFacts::HAS_ENCODING
        | 7 << FilterFacts::ENCODING_AT;
    let row = tables.write_filters().get(filter).unwrap();
    row.filter_facts().word().store(above, Ordering::Relaxed);
    tables.keep_write_filter_plain(filter, Some(levels));
    let word = row.filter_facts().word().load(Ordering::Relaxed);
    assert_eq!(word & !QosLevels::MASK, above, "the ABI's bits");
    assert_eq!(row.filter_facts().levels(), levels, "levels");
    assert_eq!(row.filter_facts().encoding(), Some(7), "encoding");
    assert!(row.plain_params().is_some(), "CONTROL: a way kept");
    assert_eq!(row.plain_params(), levels.plain_params(), "the way");
    let own = QosLevels {
        priority: crate::qos::Priority::from_wire(6),
        ..levels
    };
    assert_ne!(own.plain_params(), levels.plain_params(), "CONTROL: apart");
    assert_eq!(
        row.plain_params_by(Some(own.to_bits())),
        own.plain_params(),
        "the levels a write states"
    );
    tables.keep_write_filter_plain(filter, None);
    assert_eq!(row.plain_params(), None, "the general way");
    assert_eq!(
        row.plain_params_by(Some(own.to_bits())),
        None,
        "whatever it states"
    );
}

/// A write filter's row keeps the bytes its entity's ABI asks for, zero at the ask, at one address
/// while the row stands whatever is asked after, and none before it is asked; a filter the tables
/// do not hold is refused.
///
/// # Control
///
/// Bytes not zeroed, of another count, or at another address at a second ask red `room`; a row
/// that answers some before they are asked for reds `none`.
#[cfg(feature = "filter-room")]
#[test]
fn a_write_filters_row_keeps_room_of_zero_bytes_for_its_abi() {
    let mut tables = of_build::<Calls>();
    let mut declare = |key: &str| -> WriteFilterHandle {
        tables
            .declare_entity(
                key,
                KeyForm::default(),
                EntityAsk::WriteFilter {
                    plane: Plane::Subscribers,
                    count_local: false,
                    count_peers: true,
                    ask: None,
                    schema: None,
                },
            )
            .unwrap()
            .row
            .handle()
            .unwrap()
    };
    let (with, gone) = (declare("demo/r"), declare("demo/g"));
    assert_eq!(
        tables.write_filters().get(with).unwrap().room(),
        None,
        "none"
    );
    let mut room = tables.keep_filter_room(with, 12).unwrap();
    // SAFETY: the bytes lie with the row, which stands for this test, and nothing else reads them.
    unsafe {
        assert_eq!(room.as_ref(), [0; 12], "room");
        room.as_mut().fill(0xa5);
    }
    assert_eq!(tables.keep_filter_room(with, 40), Ok(room), "room");
    let row = tables.write_filters().get(with).unwrap();
    assert_eq!(row.room(), Some(room), "room");
    // SAFETY: the words are the row's, which stands for this test.
    let facts = unsafe { FilterFacts::beside_loan(row.key_loan()) };
    assert_eq!(facts.room(), Some(room), "read beside the loan");
    // SAFETY: as above.
    unsafe { assert_eq!(room.as_ref(), [0xa5; 12], "room") };
    let _ = tables.undeclare_filter_alone(gone);
    assert_eq!(
        tables.keep_filter_room(gone, 1),
        Err(RegisterError::OwnerGone)
    );
}

/// The matching listeners reserved for a filter are its own to declare: no other filter takes one,
/// declared or reserved, until it goes, and one undeclared is the filter's again; what stands
/// counts for what is reserved. Past the bound nothing is reserved.
///
/// # Control
///
/// A declaration that reads no reservation reds `reserved`; one that counts a filter's own against
/// itself reds `its own`; a reservation that counts the listeners standing on its filter twice
/// reds `stands`.
#[cfg(feature = "filter-listeners")]
#[test]
fn a_filters_reserved_listeners_are_taken_by_no_other() {
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        matching_listeners: 2,
        ..rows()
    });
    let mut filter = |key: &str| {
        tables
            .declare_write_filter(Plane::Subscribers, key, false)
            .unwrap()
            .handle
    };
    let (kept, plain) = (filter("k"), filter("p"));
    let reserved = |tables: &Tables, filter| {
        let rows = tables.write_filters();
        rows.get(filter).unwrap().reserved_listeners()
    };
    assert_eq!(
        tables.reserve_matching_listeners(kept, 3),
        Err(RegisterError::TableFull)
    );
    assert_eq!(reserved(&tables, kept), 0, "a refusal reserves nothing");
    assert_eq!(tables.reserve_matching_listeners(kept, 1), Ok(()));
    assert_eq!(reserved(&tables, kept), 1);
    tables.declare_matching_listener(plain, 1).unwrap();
    let refused = tables.declare_matching_listener(plain, 2).unwrap_err();
    assert_eq!(
        (refused.why, handed(refused.callback)),
        (RegisterError::TableFull, 2),
        "reserved"
    );
    assert_eq!(
        tables.reserve_matching_listeners(plain, 1),
        Ok(()),
        "stands"
    );
    assert_eq!(
        tables.reserve_matching_listeners(plain, 2),
        Err(RegisterError::TableFull),
        "reserved"
    );
    let held = tables.declare_matching_listener(kept, 3).expect("its own");
    assert!(tables.declare_matching_listener(kept, 4).is_err(), "past");
    assert!(tables.undeclare_matching_listener(held).is_some());
    assert!(
        tables.declare_matching_listener(plain, 5).is_err(),
        "reserved again"
    );
    let _ = tables.undeclare_filter_alone(kept);
    tables
        .declare_matching_listener(plain, 5)
        .expect("a filter that went reserves nothing");
    assert_eq!(
        tables.reserve_matching_listeners(kept, 1),
        Err(RegisterError::OwnerGone)
    );
}

/// A filter needs of the bound the listeners that stand on it or those reserved for it, whichever are
/// more, and one that went needs none and is given none: a declaration on it is refused as its owner
/// is gone, the callback handed back, whatever room there is.
///
/// # Control
///
/// A bound that counted what is reserved beside what stands past it reds `past its own`; one that
/// read what is reserved alone reds `two stand`; a declaration that reads no filter reds `gone`.
#[cfg(feature = "filter-listeners")]
#[test]
fn a_filters_reserved_listeners_or_those_that_stand_are_its_need() {
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        matching_listeners: 3,
        ..rows()
    });
    let mut filter = |key: &str| {
        tables
            .declare_write_filter(Plane::Subscribers, key, false)
            .unwrap()
            .handle
    };
    let (kept, plain) = (filter("k"), filter("p"));
    assert_eq!(tables.reserve_matching_listeners(kept, 1), Ok(()));
    let first = tables.declare_matching_listener(kept, 1).unwrap();
    let past = tables.declare_matching_listener(kept, 2).unwrap();
    tables
        .declare_matching_listener(plain, 3)
        .expect("past its own");
    let refused = tables.declare_matching_listener(plain, 4).unwrap_err();
    assert_eq!(
        (refused.why, handed(refused.callback)),
        (RegisterError::TableFull, 4),
        "two stand"
    );
    for listener in [first, past] {
        assert!(tables.undeclare_matching_listener(listener).is_some());
    }
    let _ = tables.undeclare_filter_alone(kept);
    let refused = tables.declare_matching_listener(kept, 5).unwrap_err();
    assert_eq!(
        (refused.why, handed(refused.callback)),
        (RegisterError::OwnerGone, 5),
        "gone"
    );
}

/// A filter that asks nothing takes no id at its admission, so it is admitted with none left, where
/// one that asks, and an entity's filter that spends one all the same, are refused for want of one.
///
/// # Control
///
/// An admission that took a quiet filter's id, or took it and gave it back, reds `quiet`; one
/// that numbered no filter that asks nothing reds `an entity's`.
#[test]
fn a_quiet_filter_is_admitted_with_no_id_left() {
    let mut tables = of_build::<Calls>();
    tables.entity_ids_from(None);
    assert!(
        tables
            .declare_write_filter_as(Plane::Subscribers, "q", false, None, None)
            .is_ok(),
        "quiet"
    );
    assert_eq!(
        tables
            .declare_write_filter(Plane::Subscribers, "a", false)
            .err(),
        Some(RegisterError::IdsExhausted),
        "asking"
    );
    let refused = tables
        .declare_entity(
            "e",
            KeyForm::default(),
            EntityAsk::WriteFilter {
                plane: Plane::Subscribers,
                count_local: false,
                count_peers: true,
                ask: None,
                schema: None,
            },
        )
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::IdsExhausted, "an entity's");
    assert!(matches!(refused.callback, TakenRow::WriteFilter));
}

/// A write filter is admitted as every entity is: it holds the declaration its key is named by only
/// where its key starts with that declaration's, and a count with no room refuses it, handing back
/// a filter's nothing and keeping no id.
///
/// # Control
///
/// A filter that held a declaration its key does not start with reds `held`; one whose id was
/// taken before its key's declaration was found to have room, and kept, reds `no id kept`.
#[test]
fn a_write_filter_is_admitted_as_every_entity_is() {
    let mut tables = of_build::<Calls>();
    let other = tables.declare_keyexpr("other").unwrap();
    let filter = tables
        .declare_write_filter_as(
            Plane::Subscribers,
            "demo/w",
            false,
            None,
            Some(OwnDeclaration::held(other.handle)),
        )
        .unwrap();
    assert_eq!(
        tables.write_filters().get(filter.handle).unwrap().own(),
        None,
        "held"
    );
    assert_eq!(
        tables
            .keyexprs()
            .declared(other.handle)
            .map(|row| row.holds()),
        Some(1),
        "the declarer's alone"
    );

    let full = tables.declare_keyexpr("demo/full").unwrap();
    while tables.retain_keyexpr(full.handle) {}
    let next = tables.next_entity_id();
    let refused = tables
        .declare_entity(
            "demo/full",
            KeyForm {
                prefix: Some(full.handle),
                ..KeyForm::default()
            },
            EntityAsk::WriteFilter {
                plane: Plane::Subscribers,
                count_local: false,
                count_peers: true,
                ask: None,
                schema: None,
            },
        )
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::KeyexprHoldsFull);
    assert!(matches!(refused.callback, TakenRow::WriteFilter));
    assert_eq!(tables.next_entity_id(), next, "no id kept");
}

/// A write filter's unwatch takes the filter alone, once no listener is declared on it: it is
/// refused while one stands, which goes first as an entity's row goes (`end_entity`), numbered
/// by no id and counted on its filter no more, and the filter's Interest then ends with it.
///
/// # Control
///
/// The filter standing while its listener does is the CONTROL. An unwatch that took the filter
/// with a listener on it reds `refused while a listener stands`; an entity's undeclaration that
/// left the listener counted on its filter reds `counted no more`.
#[test]
fn a_filters_unwatch_waits_for_its_listeners_to_go_as_entities() {
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "w", false)
        .unwrap();
    let asked = asked_id(&tables, filter.interest.expect("a new Interest"));
    let listener = tables.declare_matching_listener(filter.handle, 7).unwrap();
    assert!(
        tables.undeclare_filter_alone(filter.handle).is_none(),
        "refused while a listener stands"
    );
    assert!(
        tables.write_filters().get(filter.handle).is_some(),
        "CONTROL: the filter stands"
    );
    assert_eq!(tables.listener_on(filter.handle), Some(listener));
    let gone = tables.undeclare_entity(DeclaredRow::of(listener)).unwrap();
    assert!(matches!(gone.taken, Some(TakenRow::Matching(7))));
    assert_eq!(gone.id, 0, "a listener is numbered by no id");
    assert_eq!(
        tables.kept_write_filter(filter.handle).unwrap().listeners,
        0,
        "counted no more"
    );
    assert_eq!(tables.listener_on(filter.handle), None);
    let gone = tables.undeclare_filter_alone(filter.handle).unwrap();
    assert_eq!(gone.interest_final, Some(asked));
    assert!(tables.write_filters().get(filter.handle).is_none());
    assert!(tables.undeclare_filter_alone(filter.handle).is_none());
}

/// A write filter's undeclaration hands back the id it spent, which the session's groups were
/// asked by: its Interest's where it asked the peers one, the id it spent where it asked nothing,
/// and none where nothing named it on the wire. Only the first has an Interest to end.
///
/// # Control
///
/// An undeclaration that read the spent id off the Interest alone reds `spent`; one that ended
/// an Interest no peer was asked reds `no Interest`; a quiet filter's row that kept an id reds
/// `quiet`.
#[test]
fn an_undeclared_write_filter_hands_back_the_id_it_spent() {
    let mut tables = of_build::<Calls>();
    let filter = |ask| EntityAsk::WriteFilter {
        plane: Plane::Subscribers,
        count_local: false,
        count_peers: true,
        ask,
        schema: None,
    };
    let asking = tables
        .declare_entity("demo/a", KeyForm::default(), filter(Some(false)))
        .unwrap();
    let handle: WriteFilterHandle = asking.row.handle().unwrap();
    let gone = tables.undeclare_filter_alone(handle).unwrap();
    assert_eq!(
        gone.interest_final,
        Some(asking.id),
        "CONTROL: its Interest ends"
    );
    assert_eq!(gone.asked_groups, Some(asking.id));

    let spending = tables
        .declare_entity("demo/s", KeyForm::default(), filter(None))
        .unwrap();
    let handle: WriteFilterHandle = spending.row.handle().unwrap();
    let gone = tables.undeclare_filter_alone(handle).unwrap();
    assert_eq!(gone.interest_final, None, "no Interest");
    assert_eq!(gone.asked_groups, Some(spending.id), "spent");

    let quiet = tables
        .declare_write_filter_as(Plane::Subscribers, "demo/q", false, None, None)
        .unwrap();
    let gone = tables.undeclare_filter_alone(quiet.handle).unwrap();
    assert_eq!(gone.interest_final, None);
    assert_eq!(gone.asked_groups, None, "quiet");
}

/// The one undeclaration of every table (`SessionTables::undeclare`): a key's row is given back
/// one hold, the last answering the declaration gone; a write filter a listener stands on answers
/// that listener and stays; once the listener went, the filter goes with its Interest's end; and a
/// row that went is no row.
///
/// # Control
///
/// The key standing after its first hold went is the CONTROL. An undeclaration that let go of
/// every hold at once reds `one hold stays`; one that took a filter with a listener on it reds
/// `the listener goes first`; one that dropped the filter's Interest reds `its Interest ends`.
#[test]
fn one_undeclaration_takes_a_row_of_every_table() {
    let mut tables = of_build::<Calls>();
    let key = tables.declare_keyexpr("demo/k").unwrap();
    assert_eq!(tables.declare_keyexpr("demo/k").unwrap().handle, key.handle);
    let row = DeclaredRow::of(key.handle);
    let Some(Undone::Gone(first)) = tables.undone(row, None, Going::Told, false) else {
        panic!("a key's row is given back a hold");
    };
    assert_eq!(first.key, None, "one hold stays");
    assert!(tables.keyexpr(key.handle).is_some(), "CONTROL: it stands");
    let Some(Undone::Gone(last)) = tables.undone(row, None, Going::Told, false) else {
        panic!("a key's row is given back a hold");
    };
    assert_eq!(last.key.map(|gone| gone.id), Some(key.id), "the last hold");
    assert!(tables.keyexpr(key.handle).is_none());

    let filter = tables
        .declare_write_filter(Plane::Subscribers, "w", false)
        .unwrap();
    let asked = asked_id(&tables, filter.interest.expect("a new Interest"));
    let listener = tables.declare_matching_listener(filter.handle, 7).unwrap();
    let row = DeclaredRow::of(filter.handle);
    assert!(
        matches!(tables.undone(row, None, Going::Told, false), Some(Undone::Watched(first)) if first == listener),
        "the listener goes first"
    );
    assert!(tables.write_filters().get(filter.handle).is_some());
    let Some(Undone::Gone(gone)) =
        tables.undone(DeclaredRow::of(listener), None, Going::Told, false)
    else {
        panic!("the listener goes");
    };
    assert!(matches!(gone.taken, Some(TakenRow::Matching(7))));
    assert_eq!(
        gone.row,
        DeclaredRow::of(listener),
        "an entity's filter stays"
    );
    let Some(Undone::Gone(gone)) = tables.undone(row, None, Going::Told, false) else {
        panic!("the filter goes");
    };
    assert_eq!(
        (gone.row, gone.tells, gone.id),
        (row, true, asked),
        "its Interest ends"
    );
    assert!(gone.taken.is_none() && gone.facts.is_none());
    assert!(tables.write_filters().get(filter.handle).is_none());
    assert!(
        tables.undone(row, None, Going::Told, false).is_none(),
        "a row that went is no row"
    );
}

/// An entity's retraction is told where its undeclaration asks it and the entity took more than
/// the session's own traffic: one that heard its own session alone, and a declaration taken back
/// whole, are told to no destination.
///
/// # Control
///
/// The subscriber of any origin told is the CONTROL. An undeclaration that read no origin reds
/// `own traffic alone`; one that told a declaration taken back reds `taken back`.
#[test]
fn an_undeclaration_tells_a_retraction_only_of_what_was_told() {
    let mut tables = of_build::<Calls>();
    let any = subscribe(&mut tables, "demo/any", Locality::Any, 1);
    let own = subscribe(&mut tables, "demo/own", Locality::SessionLocal, 2);
    let back = subscribe(&mut tables, "demo/back", Locality::Any, 3);
    let tells = |tables: &mut Tables, row, going| match tables.undone(row, None, going, false) {
        Some(Undone::Gone(gone)) => gone.tells,
        _ => panic!("the row goes"),
    };
    assert!(
        tells(&mut tables, DeclaredRow::of(any.handle), Going::Told),
        "CONTROL: told"
    );
    assert!(
        !tells(&mut tables, DeclaredRow::of(own.handle), Going::Told),
        "own traffic alone"
    );
    assert!(
        !tells(
            &mut tables,
            DeclaredRow::of(back.handle),
            Going::Untold(&[])
        ),
        "taken back"
    );
}

/// A matching listener declared on a key takes the filter it owns with it, whose Interest ends
/// in the same answer; that filter asked no group of its own.
///
/// # Control
///
/// The listener's callback handed back is the CONTROL. An undeclaration that left the owned filter
/// standing reds `its filter went`; one that answered no Interest reds `ends with it`.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_key_listeners_undeclaration_ends_the_filter_it_owns() {
    let mut tables = of_build::<Calls>();
    let listener = tables
        .declare_matching(
            MatchingOn::Key {
                plane: Plane::Subscribers,
                key: "m",
                count_local: true,
                peers: true,
            },
            6,
            &mut None,
        )
        .unwrap();
    let asked = asked_id(
        &tables,
        listener.interest.expect("it spent an id for its links"),
    );
    let own = tables
        .matching_listeners()
        .get(listener.handle)
        .unwrap()
        .filter();
    let Some(Undone::Gone(gone)) =
        tables.undone(DeclaredRow::of(listener.handle), None, Going::Told, false)
    else {
        panic!("the listener goes");
    };
    assert!(
        matches!(gone.taken, Some(TakenRow::Matching(6))),
        "CONTROL: its callback"
    );
    assert_eq!(
        (gone.row, gone.tells, gone.id, gone.asked_groups),
        (DeclaredRow::of(own), true, asked, false),
        "its filter's Interest ends with it"
    );
    assert!(tables.write_filters().get(own).is_none(), "its filter went");
}

/// A row of any kind undeclared while a call of it runs keeps its slot, and `holds_row` says so
/// until the last call ended and the row was let go: the one wait every kind's undeclaration
/// reads.
///
/// # Control
///
/// `holds_row` read off the live rows alone (`Slots::rank_of`) answers false while the call
/// runs, which reds the line marked "a call keeps it".
#[test]
fn a_row_undeclared_while_called_is_held_until_its_last_call_ends() {
    let mut tables = latched_tables();
    let qbl = tables
        .declare_queryable("q", Locality::Any, false, KeyForm::default(), latched(5))
        .unwrap();
    let row = DeclaredRow::of(qbl.handle);
    let call = begun(&tables, qbl.handle).unwrap();
    let undeclared = tables.undeclare_entity(row).unwrap();
    assert!(undeclared.taken.is_none(), "a call of it runs");
    assert!(tables.holds_row(row, None), "a call keeps it");
    assert!(tables.entity_of(row).is_none(), "it leaves every lookup");
    assert!(ended(call));
    assert!(released(&mut tables, qbl.handle));
    assert!(!tables.holds_row(row, None));
}

/// What a peer is told of an entity is read off its row by one call for every kind: a
/// subscriber's and a queryable's origin, a queryable's completeness, a token's origin as any.
///
/// # Control
///
/// A liveliness subscriber (told as its Interest), a key expression, and a row undeclared since
/// answer nothing. An arm of `SessionTables::declaration_of` that read another kind's table, or
/// dropped a queryable's completeness, reds the `told` line.
#[test]
fn every_declared_kind_is_told_as_its_row_states_it() {
    use crate::declare_form::GroupDeclaration;
    use std::string::String;
    let mut tables = of_build::<Calls>();
    let sub = tables
        .declare_subscriber("t/s", Locality::Remote, KeyForm::default(), 1)
        .unwrap();
    let qbl = tables
        .declare_queryable("t/q", Locality::SessionLocal, true, KeyForm::default(), 2)
        .unwrap();
    let token = tables.declare_token("t/t", KeyForm::default()).unwrap();
    let live = tables
        .declare_liveliness_subscriber("t/l", false, KeyForm::default(), 3)
        .unwrap();
    let keyexpr = tables.declare_keyexpr("t").unwrap();
    let told = |tables: &Tables, row: DeclaredRow| {
        tables.declaration_of(row).map(|declaration| {
            (
                declaration.id,
                String::from(declaration.key.as_str()),
                declaration.origin,
                declaration.what,
            )
        })
    };
    assert_eq!(
        [
            told(&tables, DeclaredRow::of(sub.handle)),
            told(&tables, DeclaredRow::of(qbl.handle)),
            told(&tables, DeclaredRow::of(token.handle)),
        ],
        [
            Some((
                sub.id,
                String::from("t/s"),
                Locality::Remote,
                GroupDeclaration::Subscriber
            )),
            Some((
                qbl.id,
                String::from("t/q"),
                Locality::SessionLocal,
                GroupDeclaration::Queryable { complete: true }
            )),
            Some((
                token.id,
                String::from("t/t"),
                Locality::Any,
                GroupDeclaration::Token
            )),
        ]
    );
    assert!(told(&tables, DeclaredRow::of(live.handle)).is_none());
    assert!(told(&tables, DeclaredRow::of(keyexpr.handle)).is_none());
    assert!(tables.undeclare_token(token.handle).is_some());
    assert!(told(&tables, DeclaredRow::of(token.handle)).is_none());
}

/// The one declaration of every kind reads each kind's facts as data: a queryable declared through
/// it keeps its origin and completeness, a liveliness subscriber its history, each named by the
/// table of its kind; a subscriber the table has no room for is refused with its callback handed
/// back and no id spent, the next entity taking the id the refusal left.
///
/// # Control
///
/// The first subscriber, which the table takes. A put that dropped a fact reds `origin`,
/// `complete` or `history`; a refusal that kept the callback or wrapped it as another kind reds
/// `handed back`; one that spent an id reds `no id spent`.
#[test]
fn the_one_declaration_reads_each_kinds_facts_and_hands_a_refused_callback_back() {
    let mut tables = of_build::<Calls>();
    tables.limit_to(&TableRows {
        subscribers: 1,
        ..rows()
    });
    let first = tables
        .declare_entity(
            "f/s",
            KeyForm::default(),
            EntityAsk::subscriber(Locality::Any, 1),
        )
        .expect("CONTROL: the table takes the first subscriber");
    assert_eq!(first.row.table, DeclaredTable::Subscribers);
    let refused = tables
        .declare_entity(
            "f/s2",
            KeyForm::default(),
            EntityAsk::subscriber(Locality::Any, 2),
        )
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    assert!(
        matches!(refused.callback, TakenRow::Subscriber(2)),
        "handed back"
    );
    let qbl = tables
        .declare_entity(
            "f/q",
            KeyForm::default(),
            EntityAsk::queryable(Locality::Remote, true, false, 3),
        )
        .unwrap();
    assert_eq!(qbl.id, first.id + 1, "no id spent");
    let handle = qbl
        .row
        .handle::<kind::Queryable>()
        .expect("a queryable's row");
    let row = tables
        .queryables()
        .get(handle)
        .expect("the queryable stands");
    assert_eq!(row.origin(), Locality::Remote, "origin");
    assert!(row.complete(), "complete");
    let live = tables
        .declare_entity(
            "f/l",
            KeyForm::default(),
            EntityAsk::liveliness_subscriber(true, 4),
        )
        .unwrap();
    let handle = live
        .row
        .handle::<kind::LivelinessSubscriber>()
        .expect("a liveliness subscriber's row");
    assert!(
        tables
            .liveliness_subscribers()
            .get(handle)
            .expect("the liveliness subscriber stands")
            .history(),
        "history"
    );
}

/// Each table of the one table of entities names its kind and is named back by it, and the tables
/// that hold no entity name none: the one declaration and the one undeclaration read the kind as
/// this data. Each kind's facts name its table and what its call is handed, the session's own
/// token's nothing. Turned red by an arm of `DeclaredTable::listener` or of `ListenerKind::facts`
/// that names another kind's table or record, or by a key expression's or a filter's table that
/// names one.
#[test]
fn each_entity_table_names_its_kind_and_is_named_back() {
    let rows = [
        (
            ListenerKind::Samples,
            DeclaredTable::Subscribers,
            KindRecord::Sample,
        ),
        (
            ListenerKind::Tokens,
            DeclaredTable::LivelinessSubscribers,
            KindRecord::Token,
        ),
        (
            ListenerKind::Token,
            DeclaredTable::Tokens,
            KindRecord::Nothing,
        ),
        (
            ListenerKind::Queries,
            DeclaredTable::Queryables,
            KindRecord::Query,
        ),
        (
            ListenerKind::Matching,
            DeclaredTable::MatchingListeners,
            KindRecord::Verdict,
        ),
    ];
    for (kind, table, record) in rows {
        assert_eq!(kind.facts(), KindFacts { table, record });
        assert_eq!(DeclaredTable::of_listener(kind), table);
        assert_eq!(table.listener(), Some(kind));
    }
    assert_eq!(DeclaredTable::Keyexprs.listener(), None);
    assert_eq!(DeclaredTable::Interests.listener(), None);
}

/// Tables that keep no token refuse one asked of the one declaration, handing back a token's
/// nothing and spending no id. The CONTROL is a subscriber on the same tables, numbered first.
/// Turned red by a token admitted where no token is kept, or a refusal that spent an id.
#[test]
fn tables_that_keep_no_token_refuse_one_through_the_one_declaration() {
    let rows = small_rows();
    let (mut tables, _) = placed::<NoneKept>(&rows, 256);
    let refused = tables
        .declare_entity("t", KeyForm::default(), EntityAsk::token())
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    assert!(matches!(refused.callback, TakenRow::Token));
    let subscriber = tables
        .declare_entity(
            "s",
            KeyForm::default(),
            EntityAsk::subscriber(Locality::Any, 1),
        )
        .expect("CONTROL: a subscriber");
    assert_eq!(subscriber.id, 1, "no id spent");
}

/// A row takes its hold of a declaration as it is declared even where holders without the session's
/// lock took every hold they may: they leave the count's last hold to the tables. Once the table
/// took that last hold, the next entity on the declaration is refused, taking nothing.
///
/// # Control
///
/// A `KeyexprCount::retain` that takes the count's last hold reds `the last is left to the row`;
/// an admission that takes no hold of a full count unrefused reds `refused at admission`.
#[test]
fn a_row_admitted_with_room_takes_its_hold_past_holders_without_the_lock() {
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/r").unwrap();
    let at: *const _ = tables.keyexprs().declared(declared.handle).unwrap().head();
    // SAFETY: the row stands where it was put until the end; the table's calls in between take no
    // `&mut` of it.
    let head = unsafe { &*at };
    let form = KeyForm {
        prefix: Some(declared.handle),
        own: None,
        retraction: Retraction::ById,
    };
    let next = tables.next_entity_id().unwrap();
    while head.count().retain(declared.handle).is_ok() {}
    assert_eq!(
        head.holds(),
        KeyexprHolds::MAX - 1,
        "the last is left to the row"
    );
    let put = tables
        .declare_subscriber("demo/r/x", Locality::Any, form, 1)
        .unwrap();
    assert_eq!(head.holds(), KeyexprHolds::MAX, "the row took the last");
    assert_eq!(put.id, next, "numbered by the id left for it");
    let taken = tables.next_entity_id();
    assert_eq!(taken, next.checked_add(1));
    let refused = tables
        .declare_subscriber("demo/r/y", Locality::Any, form, 2)
        .unwrap_err();
    assert_eq!(
        refused.why,
        RegisterError::KeyexprHoldsFull,
        "refused at admission"
    );
    assert_eq!(tables.next_entity_id(), taken, "no id taken");
    assert_eq!(tables.subscribers().len(), 1);
}

/// An entity takes the hold of each declaration its key names once, as it is declared: one its
/// table has no room for holds nothing and leaves the count as it was; a row keeps its hold; a
/// declaration that is both the key's prefix and its own is held once; and a refusal for one full
/// count gives back the hold it took of the other, where it lies, keeping none.
///
/// # Control
///
/// The first row, which holds the prefix once. A refusal that keeps a hold reds `nothing held
/// refused`; a row that holds a declaration twice reds
/// `held once`; a refusal that keeps the prefix's hold reds `the prefix's hold given back`.
#[test]
fn an_entity_holds_each_declaration_once_from_its_declaration() {
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr("demo/h").unwrap();
    let holds = |tables: &Tables, handle| tables.keyexprs().declared(handle).map(|row| row.holds());
    let form = KeyForm {
        prefix: Some(declared.handle),
        own: None,
        retraction: Retraction::ById,
    };
    tables.limit_to(&TableRows {
        subscribers: 0,
        ..rows()
    });
    tables
        .declare_subscriber("demo/h/x", Locality::Any, form, 1)
        .unwrap_err();
    assert_eq!(
        holds(&tables, declared.handle),
        Some(1),
        "nothing held refused"
    );
    tables.limit_to(&rows());
    tables
        .declare_subscriber("demo/h/x", Locality::Any, form, 1)
        .unwrap();
    assert_eq!(
        holds(&tables, declared.handle),
        Some(2),
        "CONTROL: the row holds it"
    );
    let both = KeyForm {
        own: Some(OwnDeclaration::held(declared.handle)),
        ..form
    };
    tables.declare_token("demo/h/y", both).unwrap();
    assert_eq!(holds(&tables, declared.handle), Some(3), "held once");

    let full = tables.declare_keyexpr("demo/h/f").unwrap();
    while tables.retain_keyexpr(full.handle) {}
    let next = tables.next_entity_id();
    let refusing = KeyForm {
        own: Some(OwnDeclaration::held(full.handle)),
        ..form
    };
    let refused = tables
        .declare_subscriber("demo/h/f", Locality::Any, refusing, 2)
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::KeyexprHoldsFull);
    assert_eq!(
        holds(&tables, declared.handle),
        Some(3),
        "the prefix's hold given back"
    );
    assert_eq!(tables.next_entity_id(), next, "and its id");
}

/// A face's link (`link-sets`): the slot `n` names.
#[cfg(feature = "link-sets")]
fn face_of(n: u8) -> crate::link_restriction::FaceLink {
    crate::link_restriction::FaceLink::of(crate::link_restriction::LinkSlot::new(n))
}

/// The links of an entity limited to slot `n` alone.
#[cfg(feature = "link-sets")]
fn only(n: u8) -> RowLinks {
    RowLinks::of(crate::link_restriction::LinkRestriction::only([n]).expect("one slot"))
}

/// A key declared on a set is a declaration of its own: the same key on another set, or on every
/// link, is declared apart under its own id, and the same key on the same set is held once more.
/// The row answers its set (`links_of`), which is what the peers of its set alone are told by.
/// The CONTROL is the declaration on every link, held again by a second declaration on every
/// link. Turned red by a find that reads the key alone (`declare_keyexpr_on`), or by a key row
/// whose set is not read (`links_of`).
#[cfg(feature = "link-sets")]
#[test]
fn a_key_declared_on_a_set_is_apart_from_the_same_key_on_another_set_or_on_none() {
    let mut tables = of_build::<Calls>();
    let anywhere = tables.declare_keyexpr("demo/").unwrap();
    let on_two = tables
        .declare_keyexpr_on("demo/", only(2), false, None)
        .unwrap();
    assert!(on_two.new, "a set takes no declaration made on every link");
    assert_ne!(on_two.id, anywhere.id);
    let on_three = tables
        .declare_keyexpr_on("demo/", only(3), false, None)
        .unwrap();
    assert!(
        on_three.new,
        "a set takes no declaration made on another set"
    );
    let two_again = tables
        .declare_keyexpr_on("demo/", only(2), false, None)
        .unwrap();
    assert!(!two_again.new, "the same set holds its declaration again");
    assert_eq!(two_again.handle, on_two.handle);
    let anywhere_again = tables.declare_keyexpr("demo/").unwrap();
    assert!(!anywhere_again.new);
    assert_eq!(
        anywhere_again.handle, anywhere.handle,
        "every link takes no declaration made on a set"
    );
    let set_of = |handle| tables.links_of(DeclaredRow::of(handle));
    assert_eq!(set_of(on_two.handle), only(2));
    assert_eq!(set_of(on_three.handle), only(3));
    assert_eq!(set_of(anywhere.handle), RowLinks::ANY);
    assert_eq!(
        tables
            .keyexprs()
            .declared(on_three.handle)
            .map(|row| row.links()),
        Some(only(3))
    );
    assert_eq!(tables.undeclare_keyexpr(on_three.handle), Some(on_three.id));
    assert_eq!(
        tables.links_of(DeclaredRow::of(on_three.handle)),
        RowLinks::ANY,
        "a row that stands no more answers every link"
    );
}

/// A subscriber declared on a set of links is reached by a peer's message through a face of its
/// set and not through another one, nor through a face no slot names; one declared on every link
/// is reached through each. The CONTROL is the unrestricted row, reached through every face.
/// Turned red by a pinned walk that reads no face (`PinnedFanOut::through`), or by a row that
/// keeps no links (`declare_entity_on`, `FanReach::hears`).
#[cfg(feature = "link-sets")]
#[test]
fn a_row_declared_on_a_set_is_reached_through_the_faces_of_its_set_alone() {
    let mut tables = latched_tables();
    let limited = tables
        .declare_entity_on(
            "a/b",
            KeyForm::default(),
            EntityAsk::subscriber(Locality::Any, latched(1)),
            only(2),
        )
        .unwrap();
    tables
        .declare_subscriber("a/b", Locality::Any, KeyForm::default(), latched(2))
        .unwrap();
    assert_eq!(
        tables.links_of(limited.row),
        only(2),
        "the row keeps its set"
    );
    let through = |tables: &mut LatchedTables, face| {
        pinned_in_turn(tables, &mut PinnedFanOut::new("a/b", None).through(face))
    };
    assert_eq!(through(&mut tables, face_of(2)), std::vec![1, 2]);
    assert_eq!(
        through(&mut tables, face_of(1)),
        std::vec![2],
        "a face of another slot reaches the unrestricted row alone"
    );
    assert_eq!(
        through(&mut tables, crate::link_restriction::FaceLink::UNNAMED),
        std::vec![2],
        "a face no slot names reaches the unrestricted row alone"
    );
    assert_eq!(
        pinned_in_turn(&mut tables, &mut PinnedFanOut::local("a/b")),
        std::vec![1, 2],
        "the session's own message is heard by no face, and reaches both"
    );
}

/// A liveliness subscriber declared on a set hears a token that came over a face of its set
/// alone, and one of the session's own, which came over none. The CONTROL is the same token through
/// the face of its set. Turned red by a token's fan that reads no face, or that asks the row's links
/// of an own token (`FanReach::hears`).
#[cfg(feature = "link-sets")]
#[test]
fn a_liveliness_subscriber_on_a_set_hears_the_tokens_of_its_faces_alone() {
    let mut tables = latched_tables();
    tables
        .declare_entity_on(
            "demo/t",
            KeyForm::default(),
            EntityAsk::liveliness_subscriber(false, latched(1)),
            only(0),
        )
        .unwrap();
    let walked = |tables: &mut LatchedTables, mut fan: PinnedFanOut<'_>| {
        let mut calls = BoundedVec::<_, 8, Static>::new_static();
        assert!(tables.pin_subscribers(&mut fan, &mut calls));
        let rows = numbers(&calls);
        assert!(!end_all(&mut calls));
        rows
    };
    let token = || PinnedFanOut::token("demo/t", false);
    assert_eq!(
        walked(&mut tables, token().through(face_of(0))),
        std::vec![1],
        "CONTROL: a token over a face of the set"
    );
    assert!(walked(&mut tables, token().through(face_of(3))).is_empty());
    assert!(
        walked(&mut tables, token()).is_empty(),
        "a peer's token over a face no slot names"
    );
    assert_eq!(walked(&mut tables, token().own()), std::vec![1]);
}

/// A peer's Interest is answered with the subscribers and tokens whose links admit the face it
/// came over, and a row declared on a set names its set where it is asked for one; a row of no
/// entity names every link. The CONTROL is the unrestricted subscriber, told to every face.
/// Turned red by an answer that reads no face (`for_each_subscription`, `each_token`).
#[cfg(feature = "link-sets")]
#[test]
fn a_row_is_told_to_the_faces_its_links_admit() {
    use crate::pubsub::LocalSubscribers;
    let mut tables = of_build::<Calls>();
    let limited = tables
        .declare_entity_on(
            "a/b",
            KeyForm::default(),
            EntityAsk::subscriber(Locality::Any, 1),
            only(1),
        )
        .unwrap();
    let open = subscribe(&mut tables, "a/c", Locality::Any, 2);
    let told = |tables: &Tables, face| {
        let mut ids = Vec::new();
        tables.for_each_subscription(face, &mut |id, _, _| ids.push(id));
        ids
    };
    let open_id = u64::from(open.id);
    let limited_id = u64::from(limited.id);
    assert_eq!(told(&tables, face_of(1)), std::vec![limited_id, open_id]);
    assert_eq!(
        told(&tables, face_of(2)),
        std::vec![open_id],
        "CONTROL: the unrestricted row is told to every face"
    );
    let keyexpr = tables.declare_keyexpr("k").unwrap();
    assert_eq!(
        tables.links_of(DeclaredRow::of(keyexpr.handle)),
        RowLinks::ANY,
        "a key expression is told to every face"
    );
    #[cfg(feature = "liveliness-token")]
    {
        use crate::declare::local_token::HeldTokens;
        let token = tables
            .declare_entity_on("t", KeyForm::default(), EntityAsk::token(), only(1))
            .unwrap();
        let tokens = |tables: &Tables, face| {
            let mut ids = Vec::new();
            tables.each_token(face, &mut |id, _| ids.push(id));
            ids
        };
        assert_eq!(tokens(&tables, face_of(1)), std::vec![u64::from(token.id)]);
        assert!(tokens(&tables, face_of(0)).is_empty());
    }
}

/// A write filter addressed to one node answers, and tells its listeners, what that node's face
/// declared alone: not what another node's face declared, nor the session's own subscriber its
/// reach would count. Turned red by an answer or a listener that reads every face
/// (`write_filter_row_open`, `row_matches`), or by a node the row does not keep from its put
/// (`SessionTables::put_filter`).
#[cfg(feature = "publish-statements")]
#[test]
fn a_write_filter_addressed_to_one_node_counts_that_nodes_face_alone() {
    let mut tables = of_build::<Calls>();
    let mut policy = upstream_policy();
    // `on` is in the domain of a build that carries the session's delivery to its own
    // subscribers alone; elsewhere the build's one value stands, which counts none.
    let _ = policy.select_local_subscriber(crate::policy::LocalSubscriber::On);
    tables.rule(&policy);
    let every = tables
        .declare_write_filter(Plane::Subscribers, "demo/one", true)
        .unwrap()
        .handle;
    subscribe(&mut tables, "demo/one", Locality::Any, 1);
    let peers = Peers::default();
    peers.declares.set(true);
    assert_eq!(
        tables.write_filter_open(every, &peers),
        Some(true),
        "CONTROL: open for every node"
    );
    assert_eq!(tables.write_filters().get(every).unwrap().node(), None);
    let node = SessionZid::new(&[0xc7]).expect("a zid");
    let filter = addressed(&mut tables, "demo/one", Locality::Any, node);
    tables.declare_matching_listener(filter, 3).unwrap();
    assert_eq!(
        tables.write_filters().get(filter).unwrap().node(),
        Some(node)
    );
    assert_eq!(
        tables.write_filter_open(filter, &peers),
        Some(false),
        "no face of the node declared, whatever the others and the session did"
    );
    assert_eq!(tables.next_matching_change(&mut 0, &peers), None);
    peers.declared_by.set(Some(0xd1));
    peers.written.set(1);
    assert_eq!(tables.write_filter_open(filter, &peers), Some(false));
    assert_eq!(tables.next_matching_change(&mut 0, &peers), None);
    peers.declared_by.set(Some(0xc7));
    peers.written.set(2);
    assert_eq!(tables.write_filter_open(filter, &peers), Some(true));
    assert_eq!(
        tables.next_matching_change(&mut 0, &peers),
        Some((filter, true)),
        "its listener is told the node's declaration"
    );
}

/// A write filter addressed to one node keeps its plain way as one addressed to none does, from its
/// put and stated after, but no plan, whose put goes to every face. Turned red by a declaration
/// or a statement that asks the node of a way (`SessionTables::keep_write_filter_plain`), or a plan
/// kept for an addressed filter (`WriteFilterRow::keep_plan`). A build with no Push codec keeps no
/// way.
#[cfg(all(
    feature = "publish-statements",
    feature = "alloc",
    feature = "codec-push"
))]
#[test]
fn a_write_filter_addressed_to_one_node_keeps_its_plain_way_and_no_plan() {
    use crate::publish_options::PlainPutParams;
    let mut tables = of_build::<Calls>();
    let params = PlainPutParams {
        destination: Locality::Any,
        qos: None,
        send: crate::publish_options::SendAs {
            reliable: true,
            express: false,
            priority: crate::qos::Priority::DEFAULT,
        },
    };
    let levels = crate::publish_options::QosLevels::of_plain(&params);
    let mut declare = |node| {
        let made = declare_in(
            &mut tables,
            Asked {
                key: "demo/x",
                stated: own_stated(own_key::OwnPrefix::Whole, None, false),
                links: None,
            },
            Entity::Filter(own_key::FilterAsk {
                node,
                plain: true,
                ..own_key::FilterAsk::new(
                    Plane::Subscribers,
                    levels.to_bits(),
                    own_key::Asking::Always,
                )
            }),
        )
        .expect("a filter with room");
        let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
        handle
    };
    let node = SessionZid::new(&[0xc7]).expect("a zid");
    let every = declare(None);
    let filter = declare(Some(node));
    let row = |tables: &Tables, filter, what: &str, plans: bool| {
        let row = tables.write_filters().get(filter).unwrap();
        assert!(row.plain().is_some(), "{what}");
        let id = crate::wire_key::MappedId::new(5).expect("an id");
        let named = crate::named_key::NamedKey::by_id("demo/x", id).expect("a key");
        assert_eq!(row.keep_plan(named), plans, "{what}: a plan");
        assert_eq!(row.planned_put("demo/x").is_some(), plans, "{what}: a plan");
    };
    row(&tables, every, "CONTROL: kept for every node", true);
    row(&tables, filter, "kept from its put", false);
    tables.keep_write_filter_plain(filter, None);
    tables.keep_write_filter_plain(filter, Some(levels));
    row(&tables, filter, "stated after", false);
}

/// A write filter's row is written from its ask as the declaration filled it: the entity's id, none
/// where it declares none of its key and its caller numbers it, the peers counted where its writes
/// go to them, and the plain way only where a declaration of the entity's own names its key, though
/// its door asked for one. Turned red by a row written from
/// what the door stated alone, or by an ask filled after the row is (`SessionTables::declare`).
#[cfg(all(feature = "alloc", feature = "codec-push"))]
#[test]
fn a_filters_row_is_written_from_its_ask_as_the_declaration_filled_it() {
    let mut tables = of_build::<Calls>();
    let mut declare = |key, cut, destination| {
        let mut filter = filter_to(destination, None, false, own_key::Asking::Never);
        filter.plain = true;
        let ask = Asked {
            key,
            stated: own_stated(cut, None, false),
            links: None,
        };
        let made = declare_in(&mut tables, ask, Entity::Filter(filter)).expect("room");
        let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
        let row = tables.write_filters().get(handle).unwrap();
        (
            row.filter_facts().entity() != 0,
            row.plain().is_some(),
            row.counts_peers(),
        )
    };
    let (whole, wild) = (own_key::OwnPrefix::Whole, own_key::OwnPrefix::NonWild);
    assert_eq!(
        declare("demo/x", whole, Locality::Remote),
        (true, true, true),
        "CONTROL: a declared key"
    );
    assert_eq!(
        declare("**", wild, Locality::Remote),
        (false, false, true),
        "a key with nothing to declare"
    );
    assert_eq!(
        declare("demo/y", whole, Locality::SessionLocal),
        (
            true,
            true,
            !cfg!(any(
                feature = "carries-local-subscriber",
                feature = "carries-local-queryable"
            ))
        ),
        "writes that stay in the session"
    );
}

/// A write filter's plain way let go of is stated again as its declaration kept it, from the
/// levels the row's word holds by then. A build with no QoS byte (`pubsub-qos`) states none for any
/// level. A row that holds no declaration keeps none. Turned red by a way stated from other levels
/// than the word's (`SessionTables::state_write_filter_plain`), or one stated for a row that names
/// its key whole. A build with no Push codec keeps no way.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
#[test]
fn a_write_filters_plain_way_is_stated_again_from_the_levels_its_word_holds() {
    use crate::publish_options::QosLevels;
    use core::sync::atomic::Ordering;
    let mut tables = of_build::<Calls>();
    let declared = QosLevels {
        congestion_control: crate::qos::CongestionControl::Drop,
        priority: crate::qos::Priority::DEFAULT,
        is_express: false,
        reliability: crate::sample::Reliability::Reliable,
        destination: Locality::Any,
    };
    let changed = QosLevels {
        congestion_control: crate::qos::CongestionControl::Block,
        priority: crate::qos::Priority::from_wire(2),
        ..declared
    };
    let made = declare_in(
        &mut tables,
        Asked {
            key: "demo/x",
            stated: own_stated(own_key::OwnPrefix::Whole, None, false),
            links: None,
        },
        Entity::Filter(own_key::FilterAsk {
            plain: true,
            ..own_key::FilterAsk::new(
                Plane::Subscribers,
                declared.to_bits(),
                own_key::Asking::Always,
            )
        }),
    )
    .expect("a filter with room");
    let filter: WriteFilterHandle = made.entity.row.handle().unwrap();
    let whole = tables
        .declare_write_filter(Plane::Subscribers, "demo/y", false)
        .unwrap()
        .handle;
    let row = tables.write_filters().get(filter).unwrap();
    let kept = || row.plain().is_some();
    assert!(kept(), "CONTROL: the way of its declaration");
    for levels in [changed, declared] {
        tables.keep_write_filter_plain(filter, None);
        assert!(!kept(), "let go of");
        row.filter_facts()
            .word()
            .store(levels.to_bits(), Ordering::Relaxed);
        tables.state_write_filter_plain(filter, false);
        let qos = levels.plain_params().and_then(|params| params.qos);
        assert_eq!(qos.is_some(), cfg!(feature = "pubsub-qos"), "{levels:?}");
        assert!(kept(), "{levels:?}");
        assert_eq!(row.plain_params(), levels.plain_params());
    }
    tables.state_write_filter_plain(whole, false);
    assert!(
        tables.write_filters().get(whole).unwrap().plain().is_none(),
        "a key named whole keeps none"
    );
}

/// The plain way of an entity declared with an encoding is one of writes that carry a body, and one
/// declared with none is not, until its way is stated again as the other; no plan of a put of a
/// payload alone is kept for the first. Turned red by a way that does not say so
/// (`PlainWay::bodied`), or by a plan kept all the same (`WriteFilterRow::keep_plan`).
#[cfg(all(feature = "alloc", feature = "codec-push"))]
#[test]
fn a_plain_way_says_whether_each_write_of_its_entity_carries_a_body() {
    let mut tables = of_build::<Calls>();
    let levels = crate::publish_options::QosLevels::of_bits(0);
    let mut declare = |encoding| {
        let made = declare_in(
            &mut tables,
            Asked {
                key: "demo/x",
                stated: own_stated(own_key::OwnPrefix::Whole, None, false),
                links: None,
            },
            Entity::Filter(own_key::FilterAsk {
                plain: true,
                ..own_key::FilterAsk::new(
                    Plane::Subscribers,
                    FilterFacts::word_of(levels, encoding).expect("an id that fits"),
                    own_key::Asking::Always,
                )
            }),
        )
        .expect("a filter with room");
        let filter: WriteFilterHandle = made.entity.row.handle().unwrap();
        filter
    };
    let (encoded, bare) = (declare(Some(2)), declare(None));
    let row = |filter| tables.write_filters().get(filter).unwrap();
    let bodied = |filter| row(filter).plain().expect("a way kept").bodied;
    let id = crate::wire_key::MappedId::new(7).unwrap();
    let named = crate::named_key::NamedKey::by_id("demo/x", id).expect("named by an id");
    assert_eq!(
        (bodied(encoded), bodied(bare)),
        (true, false),
        "as declared"
    );
    assert!(!row(encoded).keep_plan(named), "a put of it carries more");
    tables.state_write_filter_plain(encoded, false);
    tables.state_write_filter_plain(bare, true);
    assert_eq!((bodied(encoded), bodied(bare)), (false, true), "as stated");
    assert!(row(encoded).keep_plan(named), "CONTROL: planned as any");
}

/// A write filter's row keeps every link until its entity's ABI limits it, and the set it is
/// limited to after; a filter the tables hold no more keeps nothing. Turned red by a row that
/// starts limited, a limit that is not kept, or one kept by a filter that went.
#[cfg(feature = "link-sets")]
#[test]
fn a_write_filters_row_keeps_the_links_its_entity_is_limited_to() {
    use crate::link_restriction::{LinkRestriction, RowLinks};
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "demo/limited", false)
        .unwrap()
        .handle;
    let row = |tables: &Tables| tables.write_filters().get(filter).map(|row| row.links());
    assert_eq!(
        row(&tables),
        Some(RowLinks::ANY),
        "every link until limited"
    );
    let one = RowLinks::of(LinkRestriction::only([0]).expect("one slot"));
    assert!(tables.limit_write_filter_links(filter, one));
    assert_eq!(row(&tables), Some(one));
    tables
        .undeclare_write_filter(filter, |_, _| unreachable!("no listener on it"))
        .unwrap();
    assert!(
        !tables.limit_write_filter_links(filter, one),
        "a filter that went keeps nothing"
    );
}

/// A write filter declared on a set keeps it from its declaration, before anything is told of it,
/// and its row answers it as the links its Interest is told through; one declared on none answers
/// every link, and so does a filter that went. Turned red by a declaration that drops the set
/// (`SessionTables::declare_entity_on`, `put_filter`) or a `links_of` that answers every link
/// for a filter's row.
#[cfg(feature = "link-sets")]
#[test]
fn a_write_filter_declared_on_a_set_is_told_through_that_set_alone() {
    use crate::link_restriction::{LinkRestriction, RowLinks};
    let mut tables = of_build::<Calls>();
    let filter = || EntityAsk::WriteFilter {
        plane: Plane::Subscribers,
        count_local: false,
        count_peers: true,
        ask: Some(false),
        schema: None,
    };
    let one = RowLinks::of(LinkRestriction::only([1]).expect("one slot"));
    let limited = tables
        .declare_entity_on("demo/set", KeyForm::default(), filter(), one)
        .unwrap();
    let every = tables
        .declare_entity_on("demo/every", KeyForm::default(), filter(), RowLinks::ANY)
        .unwrap();
    assert_eq!(limited.row.table, DeclaredTable::Interests);
    assert_eq!(
        tables.links_of(limited.row),
        one,
        "the set, from the declaration"
    );
    let handle: WriteFilterHandle = limited.row.handle().unwrap();
    assert_eq!(
        tables.write_filters().get(handle).map(|row| row.links()),
        Some(one),
        "its writes go by the same set"
    );
    assert_eq!(tables.links_of(every.row), RowLinks::ANY, "CONTROL: no set");
    tables
        .undeclare_write_filter(handle, |_, _| unreachable!("no listener on it"))
        .unwrap();
    assert_eq!(
        tables.links_of(limited.row),
        RowLinks::ANY,
        "a filter that went answers every link"
    );
}

/// A get of `kind` begun owing nothing, with no deadline.
fn begun_get(tables: &mut Tables, kind: GetKind, callback: u32) -> GetBegun {
    tables
        .begin_get(
            PendingGetAsk {
                kind,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            callback,
        )
        .unwrap()
}

/// The Finals the row of a get still owes, read off its column: one of each link it owes, a
/// group's members' count.
fn owed_finals<const WORDS: usize, const GROUPS: usize>(
    owed: &crate::get_legs::OwedLegs<WORDS, GROUPS>,
) -> u16 {
    let mut finals = 0;
    let mut from = 0;
    while let Some(at) = owed.next_owed(from) {
        from = at + 1;
        finals += owed.group_finals(at).max(1);
    }
    finals
}

/// A leg of the issue's own holds the get standing until its group is asked, and goes in the one
/// write that closes the hold that asked it: the members counted there end the get, at the last of
/// their Finals. Turned red by a take-back that takes the group's leg with the issue's, or by an
/// end read before the group's leg was owed.
#[test]
fn a_groups_leg_is_owed_the_members_its_write_counts() {
    use crate::get_legs::LegOwes;
    let (group, issue) = (6, 5);
    let mut tables = of_build::<Calls>();
    let get = begun_get(&mut tables, GetKind::Query, 1);
    assert!(tables.owe_legs(get.handle, &[1 << issue]));
    assert!(tables.owe_leg(get.handle, group, LegOwes::Members(2)));
    assert_eq!(
        tables.settle_get_issue(get.handle, &[1 << issue], None),
        Some(LegEnded::Owed),
        "the issue's own leg goes, the group's stays"
    );
    assert_eq!(
        tables
            .pending_get(get.request())
            .map(|(_, row)| owed_finals(row.owed())),
        Some(2),
        "the members the write counts"
    );
    assert_eq!(tables.answer_leg(get.handle, group), Some(LegEnded::Owed));
    assert_eq!(
        tables.answer_leg(get.handle, group),
        Some(LegEnded::Over),
        "the second member's Final ends it"
    );
}

/// A get asked of a link and of two groups, as the engine asks it (each group owed a Final of
/// each of its members, counted when the get is asked),
/// counts each group's Finals by that group's place: a member's Final of one group leaves the
/// other's count, the link's Final ends its own leg alone, and the get ends answered once, at the
/// very last Final, with every later Final stray. Turned red by a member's Final taken from
/// another group's count, by a group's bit cleared before its last member answers, or by a get
/// that ends twice or before its last leg.
#[test]
fn a_get_of_a_link_and_two_groups_counts_each_groups_finals_by_place_and_ends_once() {
    use crate::get_legs::LegOwes;
    let (link, first, second) = (1, 4, 9);
    let mut tables = of_build::<Calls>();
    let get = begun_get(&mut tables, GetKind::Query, 1);
    assert!(tables.owe_leg(get.handle, link, LegOwes::Final));
    assert!(tables.owe_leg(get.handle, first, LegOwes::Members(2)));
    assert!(tables.owe_leg(get.handle, second, LegOwes::Members(3)));
    assert_eq!(
        tables
            .pending_get(get.request())
            .map(|(_, row)| owed_finals(row.owed())),
        Some(6),
        "the link's one Final and each member's"
    );
    assert_eq!(tables.answer_leg(get.handle, second), Some(LegEnded::Owed));
    assert_eq!(tables.answer_leg(get.handle, first), Some(LegEnded::Owed));
    assert_eq!(tables.answer_leg(get.handle, link), Some(LegEnded::Owed));
    assert_eq!(
        tables.answer_leg(get.handle, link),
        None,
        "the link answered"
    );
    assert_eq!(tables.answer_leg(get.handle, first), Some(LegEnded::Owed));
    assert_eq!(
        tables.answer_leg(get.handle, first),
        None,
        "the first group's members all answered"
    );
    assert_eq!(
        tables.take_ended_gets(),
        None,
        "CONTROL: the second group still owes"
    );
    assert_eq!(tables.answer_leg(get.handle, second), Some(LegEnded::Owed));
    assert_eq!(tables.answer_leg(get.handle, second), Some(LegEnded::Over));
    assert_eq!(
        tables.answer_leg(get.handle, second),
        None,
        "a Final past the last ends nothing"
    );
    let claim = tables.take_ended_gets().expect("the get ended");
    assert_eq!(
        claimed(&tables, claim),
        [(get.handle, GetFate::Answered)],
        "ended answered, and once"
    );
}

/// A get's legs are bits of its row: each face asked owes one Final, and the get ends answered at
/// the last Final. A Final of a face the get was not
/// asked of, or a second one of a face that answered, ends nothing; a face asked twice, or past
/// the row's column, is refused. Turned red by `answer_leg` ending a leg without the face's bit,
/// or by `owe_leg` owing a face twice.
#[test]
fn a_gets_legs_are_the_faces_of_its_row_and_its_last_final_ends_it() {
    use crate::get_legs::LegOwes;
    let mut tables = of_build::<Calls>();
    let get = begun_get(&mut tables, GetKind::Query, 1);
    assert!(tables.owe_leg(get.handle, 2, LegOwes::Final));
    assert!(!tables.owe_leg(get.handle, 2, LegOwes::Final), "asked once");
    assert!(
        !tables.owe_leg(get.handle, 64, LegOwes::Final),
        "past the column"
    );
    assert!(
        tables.owe_leg(get.handle, 5, LegOwes::Final),
        "a second face"
    );
    assert_eq!(
        tables
            .pending_get(get.request())
            .map(|(_, row)| owed_finals(row.owed())),
        Some(2)
    );
    assert_eq!(tables.answer_leg(get.handle, 3), None, "a face never asked");
    assert_eq!(tables.answer_leg(get.handle, 2), Some(LegEnded::Owed));
    assert_eq!(
        tables.answer_leg(get.handle, 2),
        None,
        "a face that answered"
    );
    assert_eq!(tables.answer_leg(get.handle, 5), Some(LegEnded::Over));
    assert_eq!(
        tables.pending_get(get.request()).map(|(_, row)| row.fate()),
        Some(GetFate::Answered)
    );
    assert!(
        !tables.owe_leg(get.handle, 7, LegOwes::Final),
        "an ended get takes none"
    );
}

/// A group's leg owes a Final of each of its members counted at the ask, kept by the group's
/// place: each member's Final ends one, one past its count or of a group the get was not asked of
/// is stray, and two groups count apart. A leg that went out to nobody is taken back whole, the
/// get's end read in the same write. Turned red by a member's Final taken from another group's
/// count, by a take-back that takes one leg of a group's, or by one that ends a get still owed.
#[test]
fn a_groups_leg_owes_a_final_of_each_member_and_an_unsent_leg_is_taken_back() {
    use crate::get_legs::{LegColumn, LegOwes};
    let mut tables = of_build::<Calls>();
    let get = begun_get(&mut tables, GetKind::Query, 1);
    assert!(
        !tables.owe_leg(get.handle, 9, LegOwes::Members(0)),
        "no member"
    );
    assert!(tables.owe_leg(get.handle, 9, LegOwes::Members(2)));
    assert!(tables.owe_leg(get.handle, 11, LegOwes::Members(3)));
    assert!(
        !tables.owe_leg(get.handle, 12, LegOwes::Members(1)),
        "past the column's groups"
    );
    assert!(tables.owe_leg(get.handle, 4, LegOwes::Final));
    let legs = |tables: &Tables| {
        tables
            .pending_get(get.request())
            .map(|(_, row)| owed_finals(row.owed()))
    };
    assert_eq!(legs(&tables), Some(6));
    assert_eq!(
        tables.answer_leg(get.handle, 10),
        None,
        "a group never asked"
    );
    assert_eq!(tables.answer_leg(get.handle, 9), Some(LegEnded::Owed));
    assert_eq!(tables.answer_leg(get.handle, 9), Some(LegEnded::Owed));
    assert_eq!(legs(&tables), Some(4), "the first group's two Finals came");
    assert_eq!(tables.answer_leg(get.handle, 9), None, "past its members");
    assert!(
        tables
            .pending_get(get.request())
            .is_some_and(|(_, row)| row.owed().group_finals(11) == 3 && !row.owed().owes(9)),
        "the other group's count is its own"
    );
    assert_eq!(
        tables.settle_get_issue(get.handle, &[1 << 11], None),
        Some(LegEnded::Owed),
        "a group's leg is taken back whole, the link's still owed"
    );
    assert_eq!(legs(&tables), Some(1), "the link's leg is left");
    assert_eq!(
        tables.settle_get_issue(get.handle, &[1 << 4], None),
        Some(LegEnded::Over),
        "the get's end, read once it owes nothing"
    );
    assert_eq!(
        tables.settle_get_issue(get.handle, &[], None),
        None,
        "read once"
    );
}

/// An issue owes its links' legs in one write and, done with a hold, takes back in one write those
/// that went to nobody, a group's whole count among them, reading the get's end with it: a hold
/// that leaves a leg owed ends nothing, the one that leaves none ends the get answered, once, and
/// a get no longer standing takes neither. A bit past the column owes nothing. Turned red by an
/// `owe_links` that owes a place its bits do not set, a `take_links` that leaves a group's count,
/// or a `LegSettle::TakeBack` that reads no end.
#[test]
fn an_issue_owes_its_legs_in_one_write_and_takes_back_what_went_to_nobody() {
    use crate::get_legs::LegOwes;
    let mut tables = of_build::<Calls>();
    let get = begun_get(&mut tables, GetKind::Query, 1);
    let legs = |tables: &Tables| {
        tables
            .pending_get(get.request())
            .map(|(_, row)| owed_finals(row.owed()))
    };
    // Faces 1, 3 and 5, and a bit past the one word of the column.
    assert!(tables.owe_legs(get.handle, &[0b10_1010, 1]));
    assert_eq!(legs(&tables), Some(3), "a Final of each face its bits set");
    assert!(tables.owe_leg(get.handle, 9, LegOwes::Members(2)));
    assert_eq!(
        tables.settle_get_issue(get.handle, &[(1 << 3) | (1 << 9)], None),
        Some(LegEnded::Owed),
        "a face and a group taken back, two faces still owed"
    );
    assert_eq!(legs(&tables), Some(2), "the group's whole count went");
    assert_eq!(
        tables.answer_leg(get.handle, 9),
        None,
        "the group owes nothing"
    );
    assert_eq!(tables.answer_leg(get.handle, 1), Some(LegEnded::Owed));
    assert_eq!(
        tables.settle_get_issue(get.handle, &[1 << 5], None),
        Some(LegEnded::Over),
        "the last leg taken back, the end read in the same write"
    );
    assert_eq!(
        tables.pending_get(get.request()).map(|(_, row)| row.fate()),
        Some(GetFate::Answered)
    );
    assert_eq!(
        tables.settle_get_issue(get.handle, &[], None),
        None,
        "read once"
    );
    assert!(
        !tables.owe_legs(get.handle, &[1 << 2]),
        "an ended get takes none"
    );

    // One of the links it was to go to ended under the request, or did not take it: the get is cut
    // short of that peer's answer, whether another still owes one as it is taken back or none does.
    for (left, cut) in [(0, GetFate::Lost), (1 << 5, GetFate::Unasked)] {
        let get = begun_get(&mut tables, GetKind::Query, 2);
        assert!(tables.owe_legs(get.handle, &[(1 << 3) | left]));
        let settled = tables.settle_get_issue(get.handle, &[1 << 3], Some(cut));
        if left != 0 {
            assert_eq!(settled, Some(LegEnded::Owed));
            assert_eq!(tables.answer_leg(get.handle, 5), Some(LegEnded::Over));
        } else {
            assert_eq!(settled, Some(LegEnded::Over));
        }
        assert_eq!(
            tables.pending_get(get.request()).map(|(_, row)| row.fate()),
            Some(cut)
        );
    }
}

/// A face's loss ends its leg of every standing get, the last ending a get lost, and a
/// group's loss ends exactly its own count, another group's left standing. Turned red by
/// `lose_face_legs` passing over a get past the first, or by a group's loss taking another
/// group's count.
#[test]
fn a_faces_loss_ends_its_legs_and_no_others() {
    use crate::get_legs::LegOwes;
    let mut tables = of_build::<Calls>();
    let one = begun_get(&mut tables, GetKind::Query, 1);
    let two = begun_get(&mut tables, GetKind::Query, 2);
    assert!(tables.owe_leg(one.handle, 3, LegOwes::Final));
    assert!(tables.owe_leg(two.handle, 3, LegOwes::Final));
    assert!(tables.owe_leg(two.handle, 6, LegOwes::Members(3)));
    assert!(tables.owe_leg(two.handle, 7, LegOwes::Members(2)));
    tables.lose_face_legs(3);
    let end = |tables: &Tables, get: &GetBegun| {
        tables.pending_get(get.request()).map(|(_, row)| row.fate())
    };
    let legs = |tables: &Tables, get: &GetBegun| {
        tables
            .pending_get(get.request())
            .map(|(_, row)| owed_finals(row.owed()))
    };
    assert_eq!(
        end(&tables, &one),
        Some(GetFate::Lost),
        "its one leg was that face's"
    );
    assert_eq!(legs(&tables, &two), Some(5), "the groups still owe 3 and 2");
    tables.lose_face_legs(6);
    assert_eq!(legs(&tables, &two), Some(2), "the lost group's 3 alone");
    assert_eq!(tables.answer_leg(two.handle, 7), Some(LegEnded::Owed));
    tables.lose_face_legs(7);
    assert_eq!(
        end(&tables, &two),
        Some(GetFate::Lost),
        "the last group's loss ends it"
    );
}

/// A face's loss takes its bit from a get its deadline ended as from a standing one, and ends
/// neither again: the timed-out get keeps its end, and a standing get another face still owes
/// stands. Turned red by a loss that passes over a get no longer standing (its bit kept, so the
/// face that takes the place next is read as owing it), or that ends a get another face owes.
#[test]
fn a_faces_loss_takes_its_bit_from_an_ended_get_and_ends_no_get_another_face_owes() {
    use crate::get_legs::{LegColumn, LegOwes};
    let mut tables = of_build::<Calls>();
    let ended = begun_get(&mut tables, GetKind::Query, 1);
    let owed = begun_get(&mut tables, GetKind::Query, 2);
    assert!(tables.owe_leg(ended.handle, 3, LegOwes::Final));
    assert!(tables.owe_leg(owed.handle, 3, LegOwes::Final));
    assert!(tables.owe_leg(owed.handle, 5, LegOwes::Final));
    assert!(tables.time_out_get(ended.handle));
    tables.lose_face_legs(3);
    let row = |tables: &Tables, get: &GetBegun| {
        tables
            .pending_get(get.request())
            .map(|(_, row)| (row.fate(), row.owed().owes(3), row.owed().owes(5)))
    };
    assert_eq!(
        row(&tables, &ended),
        Some((GetFate::TimedOut, false, false)),
        "the ended get's bit is taken and its end kept"
    );
    assert_eq!(
        row(&tables, &owed),
        Some((GetFate::Standing, false, true)),
        "the other face still owes the standing get"
    );
    assert_eq!(
        tables.answer_leg(owed.handle, 3),
        None,
        "CONTROL: the lost face's Final is stray"
    );
    assert_eq!(tables.answer_leg(owed.handle, 5), Some(LegEnded::Over));
}

/// A snapshot's Interest id is the next of the session's entity ids, which the session's other
/// Interests take theirs from: a live get's id names it, two live gets' ids differ from each other
/// and from an entity's taken before them, a retired get's id names nothing, and no later get is
/// asked under it. A query's row is asked under none and spends no id. Turned red by a snapshot
/// id drawn from a count of its own (the first snapshot and the first entity then share id 1),
/// by one read off the row's place (a later get in the row answers the old id), or by
/// `snapshot_get` reading a query's row as a snapshot.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_snapshots_interest_id_is_an_entity_id_of_its_own() {
    let mut tables = of_build::<Calls>();
    let entity = tables.take_entity_id().expect("an entity id");
    let first = begun_get(&mut tables, GetKind::Snapshot, 1);
    let second = begun_get(&mut tables, GetKind::Snapshot, 2);
    let one = tables
        .snapshot_interest(first.handle)
        .expect("a snapshot's id");
    let two = tables
        .snapshot_interest(second.handle)
        .expect("a snapshot's id");
    assert_eq!(
        (entity, one, two),
        (1, 2, 3),
        "one count for entities and snapshots"
    );
    assert_eq!(tables.snapshot_get(one), Some(first.handle));
    assert_eq!(tables.snapshot_get(two), Some(second.handle));
    assert_eq!(
        tables.snapshot_get(entity),
        None,
        "an entity's id names no snapshot"
    );
    assert!(matches!(
        tables.cancel_get(first.handle, |_| {}),
        Some(Removal::Taken(_))
    ));
    assert_eq!(tables.snapshot_get(one), None, "a retired get");
    assert_eq!(tables.snapshot_interest(first.handle), None);
    let later = begun_get(&mut tables, GetKind::Snapshot, 3);
    assert_eq!(tables.snapshot_interest(later.handle), Some(4), "a new id");
    assert_eq!(tables.snapshot_get(one), None, "the old id stays retired");
    assert_eq!(tables.snapshot_get(4), Some(later.handle));
    let query = begun_get(&mut tables, GetKind::Query, 4);
    assert_eq!(
        tables.snapshot_interest(query.handle),
        None,
        "a query's row is asked under no Interest"
    );
    assert_eq!(tables.next_entity_id(), Some(5), "a query spends no id");
}

/// A session whose entity ids are spent refuses a snapshot whole, its callback handed back and no
/// row held, as it refuses an entity; a query, which takes no id, is still held. The CONTROL is the
/// snapshot begun while the last id is free. Turned red by a snapshot that wraps or reuses an id
/// once the count is spent.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_snapshot_is_refused_once_the_entity_ids_are_spent() {
    let mut tables = of_build::<Calls>();
    tables.entity_ids_from(Some(u32::MAX));
    let last = begun_get(&mut tables, GetKind::Snapshot, 1);
    assert_eq!(
        tables.snapshot_interest(last.handle),
        Some(u32::MAX),
        "CONTROL: the last id is free"
    );
    let refused = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Snapshot,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            2,
        )
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::IdsExhausted);
    assert_eq!(refused.callback, 2);
    let query = begun_get(&mut tables, GetKind::Query, 3);
    assert_eq!(tables.snapshot_interest(query.handle), None);
}

/// The tables' one-call reads (`keyexpr`, `subscriber`, `write_filter`, `matching_listener`)
/// find, in place, the row a read through each table's lend finds, and nothing once it is
/// undeclared. Turned red by a read that takes another table's lend, or finds a row gone.
#[test]
fn the_tables_one_call_reads_find_what_their_lends_find() {
    let mut tables = latched_tables();
    let key = tables.declare_keyexpr("one/key").unwrap();
    let sub = tables
        .declare_subscriber("one/sub", Locality::Any, KeyForm::default(), latched(1))
        .unwrap();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "one/filter", false)
        .unwrap();
    let listener = tables
        .declare_matching_listener(filter.handle, latched(2))
        .unwrap();
    assert!(core::ptr::eq(
        tables.keyexpr(key.handle).unwrap().row(),
        tables.keyexprs().get(key.handle).unwrap()
    ));
    assert!(core::ptr::eq(
        tables.subscriber(sub.handle).unwrap(),
        tables.subscribers().get(sub.handle).unwrap()
    ));
    assert!(core::ptr::eq(
        tables.write_filter(filter.handle).unwrap(),
        tables.write_filters().get(filter.handle).unwrap()
    ));
    assert!(core::ptr::eq(
        tables.kept_matching_listener(listener).unwrap(),
        tables.matching_listeners().get(listener).unwrap()
    ));
    assert_eq!(
        tables.subscriber(sub.handle).unwrap().key().as_str(),
        "one/sub"
    );
    assert_eq!(
        tables.kept_matching_listener(listener).unwrap().filter(),
        filter.handle
    );

    assert!(tables.undeclare_matching_listener(listener).is_some());
    assert!(tables
        .undeclare_write_filter(filter.handle, |_, _| {})
        .is_some());
    assert!(tables.undeclare_subscriber(sub.handle).is_some());
    assert_eq!(tables.undeclare_keyexpr(key.handle), Some(key.id));
    assert!(tables.kept_matching_listener(listener).is_none());
    assert!(tables.write_filter(filter.handle).is_none());
    assert!(tables.subscriber(sub.handle).is_none());
    assert!(tables.keyexpr(key.handle).is_none());
}

/// The kept tables' one-call reads (`kept_write_filter`, `kept_matching_listener`,
/// `kept_pending_get`) find, in place, the row a read through the table's lend finds; their changes
/// in one call reach the same row (a filter's count of its listeners, a get's legs); and tables
/// that keep none of those kinds find none. Turned red by a kept read or change that takes another
/// table's lend, or that answers for a kind the tables do not keep.
#[test]
fn the_kept_tables_one_call_reads_find_what_their_lends_find() {
    let mut tables = latched_tables();
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "kept/filter", false)
        .unwrap();
    let listener = tables
        .declare_matching_listener(filter.handle, latched(1))
        .unwrap();
    let get = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: u64::MAX,
            },
            latched(2),
        )
        .unwrap();
    assert!(core::ptr::eq(
        tables.kept_write_filter(filter.handle).unwrap(),
        tables
            .kept_write_filters()
            .unwrap()
            .get(filter.handle)
            .unwrap()
    ));
    assert!(core::ptr::eq(
        tables.kept_matching_listener(listener).unwrap(),
        tables.matching_listeners().get(listener).unwrap()
    ));
    assert!(core::ptr::eq(
        tables.kept_pending_get(get.handle).unwrap(),
        tables.kept_pending_gets().unwrap().get(get.handle).unwrap()
    ));
    assert_eq!(
        tables.kept_write_filter(filter.handle).unwrap().listeners,
        1,
        "the listener is counted on its filter's row"
    );

    assert!(tables.owe_leg(get.handle, 1, crate::get_legs::LegOwes::Final));
    assert_eq!(
        tables.settle_get_issue(get.handle, &[], None),
        Some(LegEnded::Owed)
    );
    assert_eq!(tables.answer_leg(get.handle, 1), Some(LegEnded::Over));

    assert!(tables.undeclare_matching_listener(listener).is_some());
    assert_eq!(
        tables.kept_write_filter(filter.handle).unwrap().listeners,
        0,
        "its count goes with it"
    );
    assert!(tables.kept_matching_listener(listener).is_none());
    assert!(tables
        .undeclare_write_filter(filter.handle, |_, _| {})
        .is_some());
    assert!(tables.kept_write_filter(filter.handle).is_none());

    let (none, _) = placed::<NoneKept>(&small_rows(), 256);
    assert!(none.kept_write_filter(filter.handle).is_none());
    assert!(none.kept_matching_listener(listener).is_none());
    assert!(none.kept_pending_get(get.handle).is_none());
}

/// A holder that keeps a declaration's count reads its facts at the count's address with no lock:
/// the id the wire names the declaration by and the links it was told to, the count first among
/// them, as the declaration answered them. Turned red by a head whose facts do not begin at its
/// count (a field put before them), which reads another field as the id.
#[test]
fn a_declarations_facts_are_read_at_its_counts_address() {
    let mut tables = of_build::<Calls>();
    let first = tables.declare_keyexpr("demo/facts/first").unwrap();
    let second = tables
        .declare_keyexpr_on(
            "demo/facts/second",
            crate::link_restriction::RowLinks::ANY,
            true,
            None,
        )
        .unwrap();
    assert_ne!(first.id, second.id);
    for declared in [&first, &second] {
        let row = tables.keyexprs().declared(declared.handle).unwrap();
        assert_eq!(
            row.held_at(),
            declared.at,
            "the declaration names its row where the table keeps it"
        );
        assert_eq!(
            core::ptr::from_ref(row.head().count()).cast::<u8>(),
            core::ptr::from_ref(row.head().facts()).cast::<u8>(),
            "the count is the first of the facts"
        );
        // SAFETY: the row stands for the read, at the address the declaration named, reached by
        // the tables' borrow that reads it: a fixed table's row is reached by an address taken in an
        // earlier borrow only until the tables are next borrowed to change.
        let facts = unsafe { row.held_at().as_ref() };
        assert_eq!(facts.id(), declared.id);
        assert!(facts.links() == row.links());
        assert_eq!(facts.count().holds(), 1);
    }
}

/// The declaration an aggregate's subscribers stand on is told to the peers as a subscriber on
/// the aggregate and hears nothing; a subscriber under it is told to no peer and hears by its own
/// key as any subscriber does.
///
/// # Control
///
/// A subscriber declared on the same key without the aggregate: told, not untold, and heard. An
/// arm of `SessionTables::declaration_of` that told the aggregate as another kind or as nothing
/// reds `told`; a put that indexed the aggregate's row among the hearing subscribers reds
/// `hears nothing`; an `EntityAsk::untold` that left the fact unset reds `untold`; one that
/// also took the row out of the hearing subscribers reds `both hear`.
#[cfg(feature = "declaration-aggregation")]
#[test]
fn an_aggregate_is_told_as_a_subscriber_and_its_subscribers_are_untold_but_hear() {
    use crate::declare_form::GroupDeclaration;
    use crate::pubsub::LocalSubscribers;
    let mut tables = of_build::<Sinks>();
    let aggregate = tables
        .declare_entity("a/**", KeyForm::default(), EntityAsk::Aggregate)
        .unwrap();
    assert_eq!(aggregate.row.table, DeclaredTable::Aggregates);
    let told = tables.declaration_of(aggregate.row).map(|declaration| {
        (
            declaration.key.as_str() == "a/**",
            declaration.origin,
            declaration.what,
        )
    });
    assert_eq!(
        told,
        Some((true, Locality::Any, GroupDeclaration::Subscriber)),
        "told"
    );
    let count = |_, row: RowAccess<'_, Counted>| row.row().hear();
    assert_eq!(
        tables.fire_matching("a/b", false, false, count),
        0,
        "hears nothing"
    );

    let under = tables
        .declare_entity(
            "a/b",
            KeyForm::default(),
            EntityAsk::subscriber(Locality::Any, Counted::default()).untold(),
        )
        .unwrap();
    let control = tables
        .declare_entity(
            "a/b",
            KeyForm::default(),
            EntityAsk::subscriber(Locality::Any, Counted::default()),
        )
        .unwrap();
    let under: SubscriberHandle = under.row.handle().unwrap();
    let control: SubscriberHandle = control.row.handle().unwrap();
    let untold = |tables: &SessionTables<Sinks, Built>, handle| {
        tables.subscribers().get(handle).unwrap().untold()
    };
    assert!(untold(&tables, under), "untold");
    assert!(!untold(&tables, control));
    assert_eq!(
        tables.fire_matching("a/b", false, false, count),
        2,
        "both hear"
    );
    assert_eq!(heard(&tables, under), 1);
    assert_eq!(heard(&tables, control), 1);
}

/// An aggregate's write filter holds the one Interest its publishers share, named as asked, and
/// is held as no entity's: it counts none of the session's own subscribers and asks no group.
///
/// # Control
///
/// An entity's filter on the same key that counts the session's own: open on the session's
/// subscriber where the build carries its own delivery to it (`carries-local-subscriber`), shut
/// where it does not. An `FilterOwner::Aggregate` arm of `write_filter_row_open` that read the
/// session's own reds `counts none`; an `is_entitys` that held it as an entity's reds
/// `no entity`; a filter put without its Interest reds `interest`.
#[cfg(feature = "declaration-aggregation")]
#[test]
fn an_aggregate_filter_holds_the_shared_interest_and_counts_none_of_the_sessions_own() {
    let mut tables = of_build::<Calls>();
    subscribe(&mut tables, "a/b", Locality::Any, 1);
    let aggregate = tables.declare_aggregate_filter("a/**").unwrap();
    assert_eq!(aggregate.row.table, DeclaredTable::Interests);
    let handle: WriteFilterHandle = aggregate.row.handle().unwrap();
    let row = tables.write_filters().get(handle).unwrap();
    assert_eq!(
        tables.filter_interest(row).map(|interest| interest.id),
        Some(aggregate.id),
        "interest"
    );
    assert!(!row.is_entitys(), "no entity");
    assert!(row.group_ask_id().is_none());
    assert_eq!(
        tables.write_filter_open(handle, &NoPeers),
        Some(false),
        "counts none"
    );
    let control = tables
        .declare_write_filter(Plane::Subscribers, "a/**", true)
        .unwrap()
        .handle;
    assert_eq!(
        tables.write_filter_open(control, &NoPeers),
        Some(cfg!(feature = "carries-local-subscriber"))
    );
}

/// A write of an entity goes to the peers while one of them is still to say it told all it holds,
/// and its filter's own answer, a matching status, matches none meanwhile. The CONTROL is the same
/// filter once every peer told: neither. Turned red by a half of a reach that counts the peers'
/// declarations alone (`SessionTables::write_filter_row_answer`), or a status that counts a peer that
/// has not told (`SessionTables::write_filter_row_open`).
#[test]
fn a_peer_still_telling_lets_a_write_through_and_is_no_match() {
    let mut tables = of_build::<Calls>();
    let filter = tables
        .declare_write_filter_as(Plane::Subscribers, "demo/a", false, Some(false), None)
        .unwrap()
        .handle;
    let peers = Peers::default();
    let answered = |tables: &Tables| {
        let row = tables.write_filters().get(filter).unwrap();
        let answer = tables.write_filter_row_answer(row, &peers, false);
        (answer.by_row, answer.peers, answer.own)
    };
    for untold in [true, false] {
        peers.untold.set(untold);
        assert_eq!(answered(&tables), (untold, untold, false));
        assert_eq!(tables.write_filter_open(filter, &peers), Some(false));
    }
}

/// The end of a peer's answer to a filter's Interest is kept of the face it came over and of that
/// filter alone, until the face's link ends; a filter that asks nothing is told by the end of a
/// peer's initial declarations, whatever ended. An Interest of no filter's ends no answer. Turned red
/// by an end kept of another filter or face (`SessionTables::filter_answered`), or past its link
/// (`SessionTables::forget_answers`).
#[test]
fn the_end_of_an_answer_is_kept_of_its_filter_and_its_face() {
    let mut tables = of_build::<Calls>();
    let mut filter = |key, ask| {
        tables
            .declare_write_filter_as(Plane::Subscribers, key, false, ask, None)
            .unwrap()
            .handle
    };
    let [asks, beside, quiet] = [
        filter("demo/a", Some(false)),
        filter("demo/b", Some(false)),
        filter("demo/c", None),
    ];
    let told = |filter| tables.told_all(tables.write_filters().get(filter).unwrap());
    let has = |filter, at| match told(filter) {
        ToldAll::Answered(faces) => faces.has(at),
        ToldAll::Initial => panic!("it asks the peers"),
    };
    let interest = tables
        .filter_interest(tables.write_filters().get(asks).unwrap())
        .expect("it asks")
        .id;
    let last = told::ROW_FACES - 1;
    assert!(!has(asks, last), "CONTROL: nothing ended");
    assert!(!tables.filter_answered(interest.wrapping_add(0x1000), last, None));
    assert!(tables.filter_answered(interest, last, None));
    assert!(has(asks, last));
    assert!(!has(beside, last), "of its own Interest alone");
    assert!(last == 0 || !has(asks, 0), "of its own face alone");
    assert!(!has(asks, told::ROW_FACES), "a place past the table's");
    assert_eq!(told(quiet), ToldAll::Initial);
    assert!(tables.filter_answered(interest, 0, None));
    tables.forget_answers(last);
    assert!(!has(asks, last), "its link ended");
    assert!(last == 0 || has(asks, 0), "the other face's stands");
}

/// A publisher's filter that asks nothing because an aggregate asks for it is told by the end of the
/// answer to the Interest of an aggregate whose key includes its own, and by no other's. Turned red
/// by one read by the peer's initial declarations, or by an aggregate that does not include its key
/// (`SessionTables::told_all`).
#[cfg(all(
    feature = "declaration-aggregation",
    feature = "keyexpr-includes",
    feature = "keyexpr-wildcard-double"
))]
#[test]
fn a_filter_an_aggregate_asks_for_is_told_by_the_aggregates_answer() {
    let mut tables = of_build::<Calls>();
    let wider = tables.declare_aggregate_filter("demo/**").unwrap();
    let apart = tables.declare_aggregate_filter("other/**").unwrap();
    let mut filter = |key| {
        tables
            .declare_write_filter_as(Plane::Subscribers, key, false, None, None)
            .unwrap()
            .handle
    };
    let (under, alone) = (filter("demo/a"), filter("lone/a"));
    let told = |filter| tables.told_all(tables.write_filters().get(filter).unwrap());
    let has = |filter| matches!(told(filter), ToldAll::Answered(faces) if faces.has(0));
    assert!(tables.filter_answered(apart.id, 0, None));
    assert!(!has(under), "another aggregate's answer");
    assert!(tables.filter_answered(wider.id, 0, None));
    assert!(has(under));
    assert_eq!(told(alone), ToldAll::Initial, "CONTROL: none asks for it");
}

/// A peer's declaration answers each filter it opens under the count it is told, so the filter is read
/// open with no peer asked, and closed again by their answer once the count moves on. A filter it does
/// not open by meeting alone keeps no answer and asks the peers: one on another key, one of the other
/// plane, a querier's of complete queryables, one that asked for an aggregated answer on a key other
/// than its own, and one addressed to one node. The CONTROL is the same declaration told no count,
/// which answers none. Turned red by a walk that ends at the first filter met, or a filter answered
/// that counts more than the meeting (`WriteFilterRow::opened_by`).
#[cfg(feature = "keyexpr-wildcard-double")]
#[test]
fn a_peers_declaration_answers_the_filters_it_opens_alone() {
    use crate::declare::remote::DeclKind;
    let mut tables = of_build::<Calls>();
    let mut filter = |plane, key, ask| {
        tables
            .declare_write_filter_as(plane, key, false, ask, None)
            .unwrap()
            .handle
    };
    let subscribers = Plane::Subscribers;
    let queryables = |complete_required| Plane::Queryables { complete_required };
    let opened = [
        filter(subscribers, "demo/a", Some(false)),
        filter(subscribers, "demo/b", None),
        filter(queryables(false), "demo/a", Some(false)),
    ];
    let aggregated = filter(subscribers, "demo/c", Some(true));
    let asking = [
        filter(subscribers, "other/a", Some(false)),
        filter(queryables(true), "demo/a", Some(false)),
        aggregated,
    ];
    #[cfg(feature = "publish-statements")]
    let addressed = {
        let node = SessionZid::new(&[0xc7]).expect("a zid");
        addressed(&mut tables, "demo/a", Locality::Remote, node)
    };
    let peers = Peers::default();
    let answered = |filter| {
        let asked = peers.asked.get();
        let open = tables.write_filter_open(filter, &peers).unwrap();
        (open, peers.asked.get() - asked)
    };
    let declare = |key, at: Option<u64>| {
        let at = at.and_then(core::num::NonZeroU64::new);
        assert!(tables
            .write_filters_meet(DeclKind::Subscriber, key, at)
            .met());
        assert!(tables
            .write_filters_meet(DeclKind::Queryable, key, at)
            .met());
        peers.written.set(peers.written.get() + 1);
    };
    declare("demo/**", None);
    for filter in opened {
        assert_eq!(answered(filter), (false, 1), "CONTROL: told no count");
    }
    declare("demo/**", Some(2));
    for filter in opened {
        assert_eq!(answered(filter), (true, 0), "opened by the declaration");
    }
    for filter in asking {
        assert_eq!(answered(filter), (false, 1), "read off the peers");
    }
    #[cfg(feature = "publish-statements")]
    assert_eq!(answered(addressed), (false, 1), "one node's peer is asked");
    peers.written.set(3);
    assert_eq!(answered(opened[0]), (false, 1), "the count moved on");
    assert!(tables
        .write_filters_meet(
            DeclKind::Subscriber,
            "demo/c",
            core::num::NonZeroU64::new(4)
        )
        .met());
    peers.written.set(4);
    assert_eq!(answered(aggregated), (true, 0), "on its own key");
}

/// Peers that hold subscribers on keys, each with the filters its declaration met, and answer by them.
#[cfg(feature = "keyexpr-wildcard-double")]
#[derive(Default)]
struct Holding {
    held: core::cell::RefCell<Vec<(&'static str, crate::declare::remote::Meeting)>>,
    written: Cell<u64>,
    asked: Cell<u32>,
}

#[cfg(feature = "keyexpr-wildcard-double")]
impl Holding {
    fn any(&self, holds: impl Fn(&str) -> bool) -> bool {
        self.asked.set(self.asked.get() + 1);
        self.held.borrow().iter().any(|(key, _)| holds(key))
    }
}

#[cfg(feature = "keyexpr-wildcard-double")]
impl PeerDeclarations for Holding {
    fn untold(&self, _told_all: ToldAll, _links: RowLinks, _node: Option<&[u8]>) -> bool {
        false
    }

    fn declares(&self, plane: Plane, key: &str) -> bool {
        self.any(|held| plane == Plane::Subscribers && keyexpr_intersects(held, key))
    }

    fn declares_asked(&self, plane: Plane, key: &str, aggregated: Option<FaceMarks>) -> bool {
        if aggregated.is_some() {
            return self.any(|held| plane == Plane::Subscribers && held == key);
        }
        self.declares(plane, key)
    }

    fn declares_at(&self, _plane: Plane, _key: &str, _node: &[u8]) -> bool {
        false
    }

    fn written(&self) -> u64 {
        self.written.get()
    }
}

/// What a filter keeps of the peers' answer through their declarations and retractions is what they
/// answer, for every order of four of them and whichever of them the filters are read after: on a
/// filter's own key, on a wider one that meets it alone and on one that meets several, with a filter
/// that counts its own key alone and one of the other plane among them. The CONTROL is that the peers
/// were asked less often than the filters were read. Turned red by a filter that shuts while another
/// declaration opens it, that stays open past its last, or that keeps an answer of before a move that
/// changed it (`WriteFilterRow::gained`, `WriteFilterRow::lost`, `WriteFilterRow::stands`).
#[cfg(feature = "keyexpr-wildcard-double")]
#[test]
fn a_filter_keeps_what_the_peers_answer_through_every_order_of_their_moves() {
    use crate::declare::remote::DeclKind;
    const KEYS: [&str; 4] = ["demo/a", "demo/c/x", "demo/c/**", "demo/**"];
    // Each key declared, then the first and the last held retracted; each move read after or not.
    const MOVES: usize = KEYS.len() + 2;
    const STEPS: u32 = 4;
    let mut tables = of_build::<Calls>();
    let of = [
        (Plane::Subscribers, "demo/a", false),
        (Plane::Subscribers, "demo/c/x", true),
        (
            Plane::Queryables {
                complete_required: false,
            },
            "demo/a",
            false,
        ),
    ];
    let filters = of.map(|(plane, key, aggregate)| {
        tables
            .declare_write_filter_as(plane, key, false, Some(aggregate), None)
            .unwrap()
            .handle
    });
    let peers = Holding::default();
    let (mut reads, mut searches) = (0, 0);
    let mut read = |order: usize| {
        for (filter, (plane, key, aggregate)) in filters.into_iter().zip(of) {
            let asked = peers.asked.get();
            let open = tables.write_filter_open(filter, &peers);
            searches += peers.asked.get() - asked;
            reads += 1;
            assert_eq!(
                open,
                Some(peers.declares_asked(plane, key, aggregate.then_some(FaceMarks::NONE))),
                "{key} after {:?}, order {order}",
                peers.held.borrow()
            );
        }
    };
    for order in 0..(2 * MOVES).pow(STEPS) {
        peers.held.borrow_mut().clear();
        peers.written.set(peers.written.get() + 2);
        let mut rest = order;
        for _ in 0..STEPS {
            let (step, read_after) = (rest % (2 * MOVES) / 2, rest % 2 == 1);
            rest /= 2 * MOVES;
            let next = peers.written.get() + 1;
            let at = core::num::NonZeroU64::new(next);
            let met = if let Some(&key) = KEYS.get(step) {
                let met = tables.write_filters_meet(DeclKind::Subscriber, key, at);
                peers.held.borrow_mut().push((key, met));
                met
            } else {
                let gone = {
                    let mut held = peers.held.borrow_mut();
                    match held.len() {
                        0 => continue,
                        len => held.remove(if step == KEYS.len() { 0 } else { len - 1 }),
                    }
                };
                tables.write_filters_lost(gone.0, gone.1, at);
                gone.1
            };
            if met.met() {
                peers.written.set(next);
            }
            if read_after {
                read(order);
            }
        }
        read(order);
    }
    assert!(searches < reads / 2, "CONTROL: {searches} of {reads}");
}

/// A write filter whose Interest asked its peers for an aggregated answer is read by their answer
/// for such a filter (`PeerDeclarations::declares_asked`), and one that asked for answers one
/// by one, or asked nothing, by their answer for any filter. The CONTROL is the filter on the same
/// key that asked for answers one by one, which the peers' declaration opens throughout. Turned red
/// by a verdict that reads every filter alike (`SessionTables::write_filter_row_open`).
#[test]
fn a_filter_that_asked_for_an_aggregated_answer_reads_the_peers_answer_for_one() {
    let mut tables = of_build::<Calls>();
    let mut filter = |ask| {
        tables
            .declare_write_filter_as(Plane::Subscribers, "demo/agg/a", false, ask, None)
            .unwrap()
            .handle
    };
    let (aggregated, one_by_one, quiet) = (filter(Some(true)), filter(Some(false)), filter(None));
    let peers = Peers::default();
    peers.declares.set(true);
    peers.aggregated.set(Some(false));
    assert_eq!(
        tables.write_filter_open(one_by_one, &peers),
        Some(true),
        "CONTROL: the peers' declaration opens a filter that asked for answers one by one"
    );
    assert_eq!(
        tables.write_filter_open(quiet, &peers),
        Some(true),
        "and one that asked nothing"
    );
    assert_eq!(
        tables.write_filter_open(aggregated, &peers),
        Some(false),
        "a filter that asked for an aggregated answer reads the answer for one"
    );
    peers.aggregated.set(Some(true));
    peers.written.set(peers.written.get() + 1);
    assert_eq!(
        tables.write_filter_open(aggregated, &peers),
        Some(true),
        "and opens when that answer does"
    );
}

/// The end of a peer's answer to the Interest of a filter that asked an aggregated answer has that
/// filter ask the peers again, as their rows are read by another rule for it, and leaves what every
/// other filter was answered, though the end moves the count no declaration moved. The CONTROL is the
/// end of a filter that asked for answers one by one, which asks nothing again. Turned red by an
/// answer kept past the end that changed its rule, or one lost to another filter's
/// (`SessionTables::filter_answered`).
#[test]
fn the_end_of_an_aggregated_answer_has_its_filter_alone_read_again() {
    let mut tables = of_build::<Calls>();
    let mut filter = |key, aggregate| {
        tables
            .declare_write_filter_as(Plane::Subscribers, key, false, Some(aggregate), None)
            .unwrap()
            .handle
    };
    let filters = [
        filter("demo/agg/a", true),
        filter("demo/agg/b", true),
        filter("demo/agg/c", false),
    ];
    let peers = Peers::default();
    peers.declares.set(true);
    peers.aggregated.set(Some(true));
    let open = || filters.map(|filter| tables.write_filter_open(filter, &peers));
    assert_eq!(open(), [Some(true); 3]);
    // What an aggregated filter is answered from here on, which one that is not read again keeps from.
    peers.aggregated.set(Some(false));
    let end = |filter| {
        let interest = tables
            .filter_interest(tables.write_filters().get(filter).unwrap())
            .expect("it asks")
            .id;
        let next = peers.written.get() + 1;
        assert!(tables.filter_answered(interest, 0, core::num::NonZeroU64::new(next)));
        peers.written.set(next);
    };
    end(filters[2]);
    assert_eq!(open(), [Some(true); 3], "CONTROL");
    end(filters[0]);
    assert_eq!(open(), [Some(false), Some(true), Some(true)]);
}

/// A write filter's key is met where a peer's declaration opens the filter, asked once, and where
/// one meets the key of a filter that asked for an aggregated answer and does not open it, which
/// stays shut. A filter that asked for answers one by one, one whose key nothing meets and one that
/// counts no peer are met by none. Turned red by a key met only where its filter opens, or by a
/// second question where the first answered (`SessionTables::peers_meet`).
#[test]
fn a_filters_key_is_met_by_a_declaration_that_does_not_open_it() {
    let mut tables = of_build::<Calls>();
    let mut filter = |ask, counts_own| {
        tables
            .declare_write_filter_as(Plane::Subscribers, "demo/agg/a", counts_own, ask, None)
            .unwrap()
            .handle
    };
    let (aggregated, one_by_one) = (filter(Some(true), false), filter(Some(false), false));
    let met = |tables: &SessionTables<Calls, _>, filter, declares, opens, asks| {
        let peers = Peers::default();
        peers.declares.set(declares);
        peers.aggregated.set(Some(opens));
        peers
            .written
            .set(peers.written.get() + 1 + u64::from(declares) + 2 * u64::from(opens));
        let met = tables.peers_meet(DeclaredRow::of(filter), &peers);
        assert_eq!(
            peers.asked.get(),
            asks,
            "declares {declares}, opens {opens}"
        );
        (met, tables.write_filter_open(filter, &peers))
    };
    assert_eq!(met(&tables, aggregated, true, true, 1), (true, Some(true)));
    assert_eq!(
        met(&tables, aggregated, true, false, 2),
        (true, Some(false))
    );
    assert_eq!(
        met(&tables, aggregated, false, false, 2),
        (false, Some(false))
    );
    assert_eq!(met(&tables, one_by_one, true, false, 1), (true, Some(true)));
    assert_eq!(
        met(&tables, one_by_one, false, true, 1),
        (false, Some(false))
    );
}

/// The bounds the tables are sized by, read off their rows' types, are the build's bounds of the
/// kinds each table lays out: a write filter for each publisher, querier and matching listener, an
/// entity row for each kind a test build lays out, a pending get for each query (and snapshot where
/// the build asks for them), and a pin's room for the most rows of one kind. Turned red by a
/// table's type that names another bound than the one the session's limits are lent under.
#[test]
fn the_tables_rows_are_the_builds_bounds_of_their_kinds() {
    assert_eq!(
        FILTER_ROWS,
        caps::MAX_PUBLISHERS + caps::MAX_QUERIERS + caps::MAX_MATCHING_LISTENERS
    );
    assert_eq!(
        SUBSCRIBER_ROWS,
        caps::MAX_SUBSCRIPTIONS
            + caps::MAX_LIVELINESS_SUBSCRIPTIONS
            + caps::MAX_LOCAL_TOKENS
            + caps::MAX_QUERYABLES
            + caps::MAX_HISTORY_QUERYABLES
            + caps::MAX_MATCHING_LISTENERS
    );
    assert_eq!(PENDING_GET_ROWS, caps::MAX_PENDING_QUERIES);
    let queryables = caps::MAX_QUERYABLES + caps::MAX_HISTORY_QUERYABLES;
    assert_eq!(
        PINNED_ROWS,
        caps::MAX_SUBSCRIPTIONS
            .max(caps::MAX_LIVELINESS_SUBSCRIPTIONS)
            .max(queryables)
            .min(PIN_CHUNK)
    );
    // A plan holds a bit for every place of the one table of entities, so a row a key reaches
    // anywhere in a table held to the build's bound is planned.
    assert_eq!(PlannedRows::WIDTH, SUBSCRIBER_ROWS.div_ceil(64) * 64);
}

/// An ask states its kind and the facts only that kind states, made where the kind is known; its
/// callback is made into the row's by its kind's maker, the facts as they were, and a maker that
/// refuses hands the ask back whole. Turned red by a constructor that states another kind or loses
/// a fact, a cache mark on another kind, or a refusal that loses the callback.
#[test]
fn a_listener_ask_states_its_kind_and_makes_its_callback_by_it() {
    type Ask = ListenerAsk<EntityCallback<u8, u16, (), u32>>;
    let queryable = Ask::queryable(Locality::Remote, true, false, 7);
    assert_eq!(queryable.kind(), ListenerKind::Queries);
    assert_eq!(
        (
            queryable.origin(),
            queryable.complete(),
            queryable.history()
        ),
        (Locality::Remote, true, false)
    );
    let cache = queryable.history_cache();
    assert!(cache.history(), "a queryable is marked a history cache's");
    let subscriber = Ask::subscriber(Locality::SessionLocal, 3).history_cache();
    assert_eq!(
        (subscriber.kind(), subscriber.origin(), subscriber.history()),
        (ListenerKind::Samples, Locality::SessionLocal, false),
        "another kind is no cache's"
    );
    let tokens = Ask::liveliness_subscriber(true, 5);
    assert_eq!(
        (tokens.kind(), tokens.origin(), tokens.history()),
        (ListenerKind::Tokens, Locality::Any, true)
    );
    let token = Ask::token(());
    assert_eq!(
        (token.kind(), token.origin()),
        (ListenerKind::Token, Locality::Any)
    );

    let Ok(made) = cache.try_make(
        'w',
        |w, s| -> Result<u8, (char, u8)> { Err((w, s)) },
        |w, l| -> Result<u16, (char, u16)> { Err((w, l)) },
        |w, t| -> Result<(), (char, ())> { Err((w, t)) },
        |_w, q| -> Result<u64, (char, u32)> { Ok(u64::from(q) + 1) },
    ) else {
        panic!("the queryable's maker makes it");
    };
    assert_eq!(
        (made.kind(), made.complete(), made.history()),
        (ListenerKind::Queries, true, true),
        "the facts as they were"
    );
    assert!(matches!(made.into_callback(), EntityCallback::Queries(8)));

    let Err((with, refused)) = subscriber.try_make(
        'w',
        |w, s| -> Result<u8, (char, u8)> { Err((w, s)) },
        |_w, l| -> Result<u16, (char, u16)> { Ok(l) },
        |_w, t| -> Result<(), (char, ())> { Ok(t) },
        |_w, q| -> Result<u32, (char, u32)> { Ok(q) },
    ) else {
        panic!("the subscriber's maker refuses it");
    };
    assert_eq!(with, 'w', "what the maker was handed comes back");
    assert_eq!(
        (refused.kind(), refused.origin()),
        (ListenerKind::Samples, Locality::SessionLocal)
    );
    assert!(matches!(
        refused.into_callback(),
        EntityCallback::Samples(3)
    ));
}

/// A get narrowed to one node takes the replies and the Final of the member of a group that is
/// that node, and none of another member's or of no member named; before it is narrowed it takes
/// any member's (the CONTROL). Turned red by an admission that does not read the member
/// (`SessionTables::admit_reply_placed`, `answered_by`), or by a leg another member's Final ends
/// (`SessionTables::settle_leg`'s `LegSettle::Final`).
#[cfg(all(feature = "storage-profile", feature = "addressed-gets"))]
#[test]
fn a_get_narrowed_to_one_node_takes_that_members_replies_and_final_alone() {
    use crate::reply_sink::{ReplyKind, ReplyRef};
    use crate::session_zid::SessionZid;
    let mut tables = keys_open(of_build::<Calls>());
    let get = tables
        .begin_get(
            PendingGetAsk {
                kind: GetKind::Query,
                accept: ReplyAcceptance::Any,
                mode: ConsolidationMode::None,
                deadline: 0,
            },
            1,
        )
        .unwrap()
        .handle;
    assert!(tables.owe_leg(get, ASKED_AT, crate::get_legs::LegOwes::Members(1)));
    let reply = ReplyRef::new(0, "k/0", ReplyKind::Put, b"1");
    let node: &[u8] = &[0xa1, 0x02];
    let other: &[u8] = &[0xb0];
    let admitted = |tables: &mut SessionTables<Calls, Built>, member: Option<&[u8]>| {
        matches!(
            tables.admit_reply_from(get, GetKind::Query, ASKED_AT, (member, 0), &reply),
            ReplyAdmitted::Passed(_)
        )
    };
    assert!(
        admitted(&mut tables, Some(other)),
        "CONTROL: a get not narrowed takes any member's reply"
    );
    assert!(tables.admit_answers_only_of(get, SessionZid::from([0xa1, 0x02])));
    assert!(!admitted(&mut tables, Some(other)), "another member's");
    assert!(!admitted(&mut tables, None), "a reply of no member named");
    assert!(admitted(&mut tables, Some(node)), "the node's");
    assert!(
        admitted(&mut tables, Some(&[0xa1, 0x02, 0, 0])),
        "the node's id padded with zero bytes names it"
    );
    assert_eq!(
        tables.answer_leg_from(get, ASKED_AT, Some(other)),
        None,
        "another member's Final ends nothing"
    );
    assert!(admitted(&mut tables, Some(node)), "the get still stands");
    assert_eq!(
        tables.answer_leg_from(get, ASKED_AT, Some(node)),
        Some(LegEnded::Over),
        "the node's Final ends the get"
    );
}

/// The build's policies with the three of its declarations' life on the wire at `announce`,
/// `retire` and `redeclared`, the rest at their defaults.
fn keys_policy(
    announce: crate::policy::DeclaredKeyAnnounce,
    retire: crate::policy::DeclaredKeyRetire,
    redeclared: crate::policy::RedeclaredKeyAnnounce,
) -> crate::policy::SessionPolicy {
    let mut policy = crate::policy::SessionPolicy::defaults();
    let every = "the test build's domain holds every value";
    policy.select_declared_key_announce(announce).expect(every);
    policy.select_declared_key_retire(retire).expect(every);
    policy
        .select_redeclared_key_announce(redeclared)
        .expect(every);
    policy
}

/// The policies of upstream's declarations, `policy` as `keys_policy` makes it of upstream's
/// three values.
fn upstream_policy() -> crate::policy::SessionPolicy {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire, RedeclaredKeyAnnounce};
    keys_policy(
        DeclaredKeyAnnounce::AtDeclare,
        DeclaredKeyRetire::AtUndeclare,
        RedeclaredKeyAnnounce::Once,
    )
}

/// The tables of a session whose `declared-key-announce` and `declared-key-retire` are `announce`
/// and `retire`.
fn ruled(
    announce: crate::policy::DeclaredKeyAnnounce,
    retire: crate::policy::DeclaredKeyRetire,
) -> Tables {
    let mut tables = of_build::<Calls>();
    tables.rule(&keys_policy(
        announce,
        retire,
        crate::policy::RedeclaredKeyAnnounce::Once,
    ));
    tables
}

/// Where the row of `declared` stands toward the peers.
fn stage_of<P: crate::bounded::Storage>(
    tables: &SessionTables<Calls, P>,
    declared: &KeyexprDeclared,
) -> KeyexprStage {
    tables
        .keyexprs()
        .declared(declared.handle)
        .expect("the declared row")
        .stage()
}

/// Under `at-first-entity` a declaration is the session's alone until its first entity tells it:
/// a key it begins goes whole, as an entity's key named by it does, and the first tell moves it on
/// the wire once. Upstream's `at-declare` makes it told. Turned red by a new row made told
/// whatever the rule (`KeyexprRules::made`), or by a naming that reads a held-back row's id
/// (`SessionTables::named_at`, `wire_form_under`).
#[test]
fn a_declaration_held_back_names_no_key_until_its_first_entity_tells_it() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire};
    let mut tables = ruled(
        DeclaredKeyAnnounce::AtFirstEntity,
        DeclaredKeyRetire::AtUndeclare,
    );
    let declared = tables.declare_keyexpr("demo/k").unwrap();
    let by_id = KeyexprRef::by_id(declared.id);
    assert_eq!(stage_of(&tables, &declared), KeyexprStage::Local);
    assert!(!tables.names_on_wire(by_id));
    assert_eq!(
        tables
            .named_by("demo/k/x", declared.id)
            .map(|named| named.wire().id()),
        Some(0),
        "a put on it goes whole"
    );
    let form = tables.key_form(declared.id, Retraction::AsAnnounced);
    let sub = tables
        .declare_subscriber("demo/k/x", Locality::Any, form, 1)
        .unwrap();
    let key = tables.subscribers().get(sub.handle).unwrap().key();
    assert_eq!(
        tables.wire_of(key).mapping,
        0,
        "an entity on it is named whole"
    );

    assert_eq!(tables.tell_keyexpr(declared.handle), Some(declared.handle));
    assert_eq!(tables.tell_keyexpr(declared.handle), None, "told once");
    assert_eq!(stage_of(&tables, &declared), KeyexprStage::OnWire);
    assert!(tables.names_on_wire(by_id));
    assert_eq!(
        tables
            .named_by("demo/k/x", declared.id)
            .map(|named| named.wire().id()),
        Some(declared.id)
    );
    let key = tables.subscribers().get(sub.handle).unwrap().key();
    assert_eq!(tables.wire_of(key).mapping, declared.id);
    // A tell no peer took holds it back again.
    tables.untell_keyexprs(&[Some(declared.handle), None]);
    assert_eq!(stage_of(&tables, &declared), KeyexprStage::Local);
    assert!(tables.retract_keyexpr(declared.handle).is_none());
    assert_eq!(
        tables.tell_keyexpr(declared.handle),
        None,
        "a row that went is told no more"
    );

    // CONTROL: upstream's rule tells a declaration as it is made.
    let mut upstream = of_build::<Calls>();
    let told = upstream.declare_keyexpr("demo/k").unwrap();
    assert_eq!(stage_of(&upstream, &told), KeyexprStage::OnWire);
    assert_eq!(upstream.tell_keyexpr(told.handle), None);
}

/// A declaration no peer was told goes with its last holder with nothing to retract, by every way
/// a declaration goes; a told one is retracted as before. Turned red by a gone declaration that
/// says it was told whatever its stage (`release_keyexpr`), or a retraction of a held-back one
/// that answers its id (`SessionTables::retract_keyexpr`, `SessionTables::undeclare_keyexpr`).
#[test]
fn a_declaration_no_peer_was_told_goes_with_nothing_to_retract() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire};
    let mut tables = ruled(
        DeclaredKeyAnnounce::AtFirstEntity,
        DeclaredKeyRetire::AtUndeclare,
    );
    let held = tables.declare_keyexpr("demo/held").unwrap();
    let gone = tables
        .let_go_of_keyexpr(held.handle, KeyGoes::AsRuled)
        .expect("the last hold");
    assert_eq!((gone.id, gone.told), (held.id, false));
    assert!(tables.keyexprs().is_empty());

    let taken_back = tables.declare_keyexpr("demo/back").unwrap();
    assert_eq!(tables.undeclare_keyexpr(taken_back.handle), None);
    assert!(tables.keyexprs().is_empty());

    let retracted = tables.declare_keyexpr("demo/retracted").unwrap();
    assert_eq!(tables.retract_keyexpr(retracted.handle), None);
    assert_eq!(tables.undeclare_keyexpr(retracted.handle), None, "its hold");
    assert!(tables.keyexprs().is_empty());

    let told = tables.declare_keyexpr("demo/told").unwrap();
    assert!(tables.tell_keyexpr(told.handle).is_some());
    let gone = tables
        .let_go_of_keyexpr(told.handle, KeyGoes::AsRuled)
        .expect("the last hold");
    assert_eq!((gone.id, gone.told), (told.id, true));
}

/// Under `at-first-match` a write filter tells its key only where a peer already declared what the
/// key names, its own declaration and its caller's alike, and answers a held-back one neither told
/// nor to tell again; a listener's key is told with it as under `at-first-entity`, and so is a
/// write filter's there. Turned red by a filter that tells its key whatever the peers answer
/// (`SessionTables::tell_waiting`) or a listener that waits for a peer (`SessionTables::declare`'s
/// `waits`), or a held-back key answered to be told again.
#[test]
fn a_write_filters_key_waits_for_a_peers_match_where_the_policy_says() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire, RedeclaredKeyAnnounce};
    let first_match = DeclaredKeyAnnounce::AtFirstMatch;
    for (announce, declares, stage) in [
        (first_match, false, KeyexprStage::Local),
        (first_match, true, KeyexprStage::OnWire),
        (
            DeclaredKeyAnnounce::AtFirstEntity,
            false,
            KeyexprStage::OnWire,
        ),
    ] {
        let mut tables = of_build::<Calls>();
        tables.rule(&keys_policy(
            announce,
            DeclaredKeyRetire::AtUndeclare,
            RedeclaredKeyAnnounce::Again,
        ));
        let held = own_declared(&mut tables, "demo/given")
            .0
            .expect("a key with room");
        let given = given_stated(KeyexprRef {
            id: held.id,
            row: Some(held.handle),
        });
        for (key, stated, own) in [
            ("demo/given", given, false),
            (
                "demo/own",
                own_stated(own_key::OwnPrefix::Whole, None, false),
                true,
            ),
        ] {
            let ask = Asked {
                key,
                stated,
                links: None,
            };
            let mut made = declare_routed(&mut tables, ask, numbered(), &mut || false, &mut None)
                .expect("a filter with room");
            assert_eq!(
                made.waits.get(),
                announce == first_match,
                "{announce:?}: {key}"
            );
            if made.waits.get() {
                tables.tell_waiting(&mut made, declares);
            }
            let filter: WriteFilterHandle = made.entity.row.handle().unwrap();
            let named = tables.write_filters().get(filter).unwrap().own();
            let named = named.expect("its key's declaration");
            assert_eq!(
                tables.keyexprs().declared(named).expect("its row").stage(),
                stage,
                "{announce:?}, a peer declares {declares}: {key}"
            );
            let told = (stage == KeyexprStage::OnWire).then_some(named);
            assert_eq!(
                (made.told, made.again),
                (if own { [told, None] } else { [None, told] }, None),
                "{announce:?}, a peer declares {declares}: {key}"
            );
            let ask = Asked {
                key,
                stated: own_stated(own_key::OwnPrefix::Whole, None, false),
                links: None,
            };
            let mut again = declare_routed(&mut tables, ask, numbered(), &mut || false, &mut None)
                .expect("a second filter with room");
            assert_eq!(again.waits.get(), told.is_none(), "{key} again");
            if again.waits.get() {
                tables.tell_waiting(&mut again, declares);
            }
            assert_eq!((again.told, again.again), ([None; 2], told), "{key} again");
        }
        let ask = Asked {
            key: "demo/heard",
            stated: own_stated(own_key::OwnPrefix::Whole, None, false),
            links: None,
        };
        let subscriber = Entity::Listener(ListenerAsk::subscriber(Locality::Any, 5));
        let made = declare_routed(&mut tables, ask, subscriber, &mut || false, &mut None)
            .expect("a row with room");
        assert!(!made.waits.get(), "{announce:?}: a listener's key");
        assert!(made.told[0].is_some(), "{announce:?}: a listener's key");
    }
}

/// Under `at-first-match` a held-back key is found for a peer's subscriber or queryable that meets
/// it or a key beneath it, once: not for a token's declaration, another key's, one already told, or
/// under another rule. One made, or held back again, moves the count a peer's cached answer stands
/// under. Turned red by a key looked for past its telling (`SessionTables::held_back_for`), a
/// kind no write goes to (`SessionTables::held_back_reached`), or a held-back key that leaves
/// the count where it was (`SessionTables::declare_keyexpr_on`,
/// `SessionTables::untell_keyexprs`).
// The observer's tables, which ask it, are compiled with the storage profile.
#[cfg(feature = "storage-profile")]
#[test]
fn a_held_back_key_is_found_for_the_peers_declaration_it_waits_for() {
    use crate::declare::remote::{DeclKind, RowMove};
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire};
    use crate::slot_observer::ObserverTables;
    let mut tables = ruled(
        DeclaredKeyAnnounce::AtFirstMatch,
        DeclaredKeyRetire::AtUndeclare,
    );
    let mut moves = tables.filter_moves();
    let declared = tables.declare_keyexpr("demo/k").unwrap();
    moves.moved();
    assert_eq!(tables.filter_moves(), moves, "one held back more");
    let watched = |tables: &SessionTables<Calls, _>, kind, key| {
        tables
            .watches_declared(kind, key, RowMove::Gone, None)
            .met()
    };
    for (kind, key, reached) in [
        (DeclKind::Subscriber, "demo/k", true),
        (DeclKind::Queryable, "demo/k/beneath", true),
        (DeclKind::Subscriber, "demo", false),
        (DeclKind::Subscriber, "other/k", false),
    ] {
        assert_eq!(watched(&tables, kind, key), reached, "{kind:?} on {key}");
    }
    assert!(!tables.held_back_reached(DeclKind::Token, "demo/k"));
    let found = |tables: &SessionTables<Calls, _>| tables.held_back_for(&mut 0, |_, _| true);
    assert_eq!(found(&tables), Some(declared.handle));
    assert_eq!(tables.held_back_for(&mut 0, |_, key| key != "demo/k"), None);
    let mut from = 0;
    let walked = |from: &mut usize| tables.held_back_for(from, |_, _| true);
    assert_eq!(walked(&mut from), Some(declared.handle));
    assert_eq!(
        walked(&mut from),
        None,
        "a walk goes on past the one it found"
    );

    assert_eq!(tables.tell_keyexpr(declared.handle), Some(declared.handle));
    assert_eq!(found(&tables), None, "told already");
    assert!(!watched(&tables, DeclKind::Subscriber, "demo/k"));
    tables.untell_keyexprs(&[Some(declared.handle)]);
    moves.moved();
    assert_eq!(tables.filter_moves(), moves, "held back again");
    assert_eq!(found(&tables), Some(declared.handle));

    let mut other = ruled(
        DeclaredKeyAnnounce::AtFirstEntity,
        DeclaredKeyRetire::AtUndeclare,
    );
    let before = other.filter_moves();
    other.declare_keyexpr("demo/k").unwrap();
    assert_eq!(other.filter_moves(), before, "CONTROL: no peer is read");
    assert_eq!(found(&other), None);
    assert!(!watched(&other, DeclKind::Subscriber, "demo/k"));
}

/// Under `at-close` a told declaration's last holder retires it: its row and its id stay, nothing
/// is answered to retract, an entity's going included, and the next declaration of its key holds
/// it again under the same id with nothing new to tell. The take-back of a declaration no link
/// took removes it whatever the rule. Turned red by a release that removes a told row under
/// `at-close` (`release_keyexpr`), or a declaration that makes a new row beside a retired one
/// (`SessionTables::declare_keyexpr_on`).
#[test]
fn a_retired_declaration_keeps_its_id_and_is_held_again_with_nothing_told() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire};
    let mut tables = ruled(DeclaredKeyAnnounce::AtDeclare, DeclaredKeyRetire::AtClose);
    let declared = tables.declare_keyexpr("demo/kept").unwrap();
    assert_eq!(
        tables.let_go_of_keyexpr(declared.handle, KeyGoes::AsRuled),
        None
    );
    assert_eq!(stage_of(&tables, &declared), KeyexprStage::Retired);
    assert_eq!(tables.keyexprs().len(), 1, "the row stays");
    assert_eq!(tables.keyexpr_by_id(declared.id), Some(declared.handle));

    let again = tables.declare_keyexpr("demo/kept").unwrap();
    assert!(!again.new, "nothing new to tell");
    assert_eq!((again.handle, again.id), (declared.handle, declared.id));
    assert_eq!(stage_of(&tables, &again), KeyexprStage::OnWire);
    assert_eq!(tables.keyexprs().declared(again.handle).unwrap().holds(), 1);

    // An entity's going retires the declaration its key is named by, as its holder's does.
    let form = tables.key_form(again.id, Retraction::AsAnnounced);
    let sub = tables
        .declare_subscriber("demo/kept/x", Locality::Any, form, 1)
        .unwrap();
    assert_eq!(
        tables.let_go_of_keyexpr(again.handle, KeyGoes::AsRuled),
        None,
        "the subscriber holds it"
    );
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert_eq!(undeclared.key, None, "nothing to retract");
    assert_eq!(stage_of(&tables, &again), KeyexprStage::Retired);

    // A declaration taken back goes, retired or not.
    let held = tables.declare_keyexpr("demo/kept").unwrap();
    assert_eq!(tables.undeclare_keyexpr(held.handle), Some(held.id));
    assert!(tables.keyexprs().is_empty());

    // CONTROL: upstream's rule retracts with the last holder.
    let mut upstream = of_build::<Calls>();
    let told = upstream.declare_keyexpr("demo/kept").unwrap();
    let gone = upstream
        .let_go_of_keyexpr(told.handle, KeyGoes::AsRuled)
        .expect("retracted");
    assert_eq!((gone.id, gone.told), (told.id, true));
}

/// Under `at-undeclare`, once the close has begun undeclaring the session's entities, a told
/// declaration's last holder retires it, an entity's going included, and nothing is answered to
/// retract, while the entity's own retraction is answered as before; a close that stopped and
/// left the session open retracts with the last holder again. The CONTROL is the same tables
/// before the close began. Turned red by a release that reads no close
/// (`release_keyexpr`), or a rule of the open that clears a close begun
/// (`SessionTables::rule`).
#[cfg(feature = "close-undeclarations")]
#[test]
fn a_close_begun_retracts_no_key_whose_last_holder_goes() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire};
    let mut tables = ruled(
        DeclaredKeyAnnounce::AtDeclare,
        DeclaredKeyRetire::AtUndeclare,
    );
    let control = tables.declare_keyexpr("demo/close/control").unwrap();
    let gone = tables
        .let_go_of_keyexpr(control.handle, KeyGoes::AsRuled)
        .expect("CONTROL: retracted before the close");
    assert_eq!((gone.id, gone.told), (control.id, true));

    let declared = tables.declare_keyexpr("demo/close").unwrap();
    let form = tables.key_form(declared.id, Retraction::AsAnnounced);
    let sub = tables
        .declare_subscriber("demo/close/x", Locality::Any, form, 1)
        .unwrap();
    assert_eq!(
        tables.let_go_of_keyexpr(declared.handle, KeyGoes::AsRuled),
        None,
        "the subscriber holds it"
    );
    tables.begin_close_undeclarations(true);
    tables.rule(&keys_policy(
        DeclaredKeyAnnounce::AtDeclare,
        DeclaredKeyRetire::AtUndeclare,
        crate::policy::RedeclaredKeyAnnounce::Once,
    ));
    let undeclared = tables.undeclare_subscriber(sub.handle).unwrap();
    assert_eq!(undeclared.id, sub.id, "the entity's own retraction");
    assert!(undeclared.retraction.is_some(), "read off its row");
    assert_eq!(undeclared.key, None, "no key to retract");
    assert_eq!(stage_of(&tables, &declared), KeyexprStage::Retired);
    assert_eq!(tables.keyexpr_by_id(declared.id), Some(declared.handle));

    tables.begin_close_undeclarations(false);
    let again = tables.declare_keyexpr("demo/close").unwrap();
    assert_eq!(again.id, declared.id, "still declared under its id");
    let gone = tables
        .let_go_of_keyexpr(again.handle, KeyGoes::AsRuled)
        .expect("a close that stopped retracts again");
    assert_eq!((gone.id, gone.told), (declared.id, true));
}

/// A full table under `at-close` makes room of a retired declaration, answered to be retracted,
/// and refuses while none is retired. Turned red by an eviction that takes a held row, or answers
/// a retired one untold (`SessionTables::evict_retired_keyexpr`).
#[test]
fn a_full_table_makes_room_of_a_retired_declaration() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire};
    let mut tables = held_tables(&small_rows());
    tables.rule(&keys_policy(
        DeclaredKeyAnnounce::AtDeclare,
        DeclaredKeyRetire::AtClose,
        crate::policy::RedeclaredKeyAnnounce::Once,
    ));
    let first = tables.declare_keyexpr("k/0").unwrap();
    let second = tables.declare_keyexpr("k/1").unwrap();
    assert_eq!(
        tables.declare_keyexpr("other").map(|_| ()),
        Err(RegisterError::TableFull)
    );
    assert_eq!(tables.evict_retired_keyexpr(), None, "none is retired");
    assert_eq!(
        tables.let_go_of_keyexpr(first.handle, KeyGoes::AsRuled),
        None
    );
    let gone = tables.evict_retired_keyexpr().expect("the retired row");
    assert_eq!((gone.id, gone.told), (first.id, true));
    assert_eq!(tables.keyexpr_by_id(first.id), None);
    assert!(tables.declare_keyexpr("other").is_ok());
    assert_eq!(
        stage_of(&tables, &second),
        KeyexprStage::OnWire,
        "the held row stays"
    );
}

/// The key step's own declaration makes room of a retired one only on a full table, and answers
/// the one it evicted for its retraction to be told; with none retired the table refuses it at the
/// key, nothing evicted, and so does a declaration whose caller takes no eviction. Turned red by an
/// eviction on a table with room, one that answers no evicted row, or one made for a caller that
/// tells none (`SessionTables::declare_keyexpr_on`).
#[test]
fn a_key_step_evicts_a_retired_declaration_only_on_a_full_table() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire, RedeclaredKeyAnnounce};
    let mut tables = held_tables(&small_rows());
    tables.rule(&keys_policy(
        DeclaredKeyAnnounce::AtDeclare,
        DeclaredKeyRetire::AtClose,
        RedeclaredKeyAnnounce::Once,
    ));
    let (first, evicted) = own_declared(&mut tables, "k/0");
    let first = first.expect("room");
    assert_eq!(evicted, None, "a table with room evicts nothing");
    assert_eq!(
        stage_of(&tables, &first),
        KeyexprStage::OnWire,
        "told as it is made"
    );
    let second = own_declared(&mut tables, "k/1").0.expect("room");
    assert_eq!(
        own_declared(&mut tables, "other"),
        (Err(RegisterError::TableFull), None),
        "none is retired"
    );
    assert_eq!(
        tables.let_go_of_keyexpr(first.handle, KeyGoes::AsRuled),
        None
    );
    assert_eq!(
        tables
            .declare_keyexpr_on("other", RowLinks::ANY, false, None)
            .map(|declared| declared.id),
        Err(RegisterError::TableFull),
        "a caller that tells no eviction is refused"
    );
    assert_eq!(
        tables.keyexpr_by_id(first.id),
        Some(first.handle),
        "CONTROL: the retired row stays"
    );
    let (made, evicted) = own_declared(&mut tables, "other");
    made.expect("the retired row's room");
    let evicted = evicted.expect("the retired row");
    assert_eq!((evicted.id, evicted.told), (first.id, true));
    assert_eq!(tables.keyexpr_by_id(first.id), None);
    assert_eq!(
        stage_of(&tables, &second),
        KeyexprStage::OnWire,
        "the held row stays"
    );
}

/// What a declaration tells a peer, as its words: every part its teller is handed.
#[derive(Debug, PartialEq, Eq)]
struct Words(std::string::String);

impl<'t> told::OwedAs<'t> for Words {
    fn keyexpr(id: ExprId, key: &'t str) -> Self {
        Self(std::format!("keyexpr {id} {key}"))
    }

    fn entity(
        kind: crate::declare_form::DeclaredKind,
        id: EntityId,
        key: Option<NamedKey<'t>>,
        complete: bool,
        origin: Locality,
    ) -> Self {
        Self(std::format!(
            "entity {kind:?} {id} {key:?} {complete} {origin:?}"
        ))
    }

    fn ask(id: EntityId, key: &'t str, form: WireForm<'t>, history: bool) -> Self {
        let WireForm { mapping, suffix } = form;
        Self(std::format!("ask {id} {key} {mapping}+{suffix} {history}"))
    }

    fn filter(
        plane: Plane,
        links: Option<FilterInterest<'t>>,
        groups: Option<FilterInterest<'t>>,
    ) -> Option<Self> {
        Some(Self(std::format!("filter {plane:?} {links:?} {groups:?}")))
    }

    fn keyexpr_gone(id: ExprId) -> Self {
        Self(std::format!("keyexpr gone {id}"))
    }

    fn entity_gone(
        kind: crate::declare_form::DeclaredKind,
        id: EntityId,
        names: Option<(ExprId, &'t str)>,
        key: Option<&'t str>,
        _: Option<(ExprId, &'t str)>,
        _: bool,
    ) -> Self {
        Self(std::format!("entity gone {kind:?} {id} {names:?} {key:?}"))
    }

    fn interest_ends(id: EntityId) -> Self {
        Self(std::format!("interest ends {id}"))
    }
}

/// What `says`, answered for a declaration on `key`, says of the declaration `row` names, held to
/// what the row's one reader says of it and to the links it is told on; `None` where it leaves the
/// row to that reader.
fn said_as_read<F: RowCallbacks, P: Storage>(
    tables: &SessionTables<F, P>,
    says: &told::MadeSays,
    row: DeclaredRow,
    key: &str,
) -> Option<Words> {
    let (on, words) = says.said::<Words>(row, key)?;
    let read = tables.declared_as::<Words>(row, Telling::AsMade);
    assert_eq!(read.as_ref(), Some(&words), "of {row:?} on {key}");
    assert_eq!(tables.told_on(row), Some(on), "the links of {row:?}");
    let mut said = None;
    assert!(says.say_to(row, key, FACE, &mut said), "of {row:?}");
    assert_eq!(said.as_ref(), Some(&words), "written for a face told it");
    Some(words)
}

/// A face told every row that states no link.
const FACE: told::ToldFace = told::ToldFace::of(crate::link_restriction::FaceLink::UNNAMED);

/// A peer that asks for the key of a number it was told is said it, and those of the numbers next
/// after it up to one it takes no more of; one asking for a number that stands for no key it was told
/// is said nothing. Turned red by a key said that its peer was not told, and by an ask answered with
/// every key declared (`SessionTables::say_keys_from`).
#[cfg(feature = "session-unicast")]
#[test]
fn a_number_asked_for_is_said_with_those_next_after_it() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire, RedeclaredKeyAnnounce};
    use alloc::{format, string::String};
    const HELD: usize = 40;
    let of = |announce| {
        let mut tables = of_build::<Calls>();
        tables.rule(&keys_policy(
            announce,
            DeclaredKeyRetire::AtUndeclare,
            RedeclaredKeyAnnounce::Once,
        ));
        let ids: Vec<ExprId> = (0..HELD)
            .map(|nth| {
                tables
                    .declare_keyexpr(&format!("demo/{nth}"))
                    .expect("a key")
                    .id
            })
            .collect();
        (tables, ids)
    };
    let (tables, ids) = of(DeclaredKeyAnnounce::AtDeclare);
    for (asked, takes, says) in [(0, HELD, 32), (0, 3, 3), (30, HELD, 10), (39, HELD, 1)] {
        let mut said = Vec::new();
        let known = tables.say_keys_from(ids[asked], FACE, &mut |number, key| {
            said.push((number, String::from(key)));
            said.len() < takes
        });
        said.sort();
        let expected: Vec<_> = (asked..asked + says)
            .map(|nth| (ids[nth], format!("demo/{nth}")))
            .collect();
        assert!(known, "{asked}");
        assert_eq!(said, expected, "{asked}, {takes} taken");
    }
    let (untold, unsaid) = of(DeclaredKeyAnnounce::AtFirstEntity);
    let past = ids[HELD - 1] + 1;
    for (tables, number) in [(&tables, 0), (&tables, past), (&untold, unsaid[0])] {
        let mut says = |_: ExprId, key: &str| -> bool { panic!("said {key}") };
        assert!(!tables.say_keys_from(number, FACE, &mut says), "{number}");
    }
}

/// What a declaration answers its rows are told as is what their one reader says of them, for each
/// kind, each cut of the key and each way it is named: by the entity's own declaration, whole, by the
/// caller's, one that covers the cut and one that begins the key. An entity told to no peer and a
/// write filter are left to the reader, a key of either told all the same. Turned red by a value
/// that names a key by a declaration the peers were not told, measures it from the wrong end, or
/// mixes up a fact, or by a declaration made otherwise where its caller asks for no such value
/// (`SessionTables::declare`, `MadeSays::said`).
#[test]
fn a_declaration_answers_what_its_rows_are_told_as() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire, RedeclaredKeyAnnounce};
    use own_key::OwnPrefix;
    type OrderedFor = ListenerAsk<OrderOf<Calls>>;
    let kinds: [(fn() -> OrderedFor, bool); 7] = [
        (
            || ListenerAsk::subscriber(Locality::Any, 1),
            cfg!(feature = "declare-subscriber"),
        ),
        (
            || ListenerAsk::subscriber(Locality::Remote, 1),
            cfg!(feature = "declare-subscriber"),
        ),
        (|| ListenerAsk::subscriber(Locality::SessionLocal, 1), false),
        (
            || ListenerAsk::queryable(Locality::Any, true, false, 2),
            cfg!(feature = "declare-queryable"),
        ),
        (|| ListenerAsk::token(()), cfg!(feature = "declare-token")),
        (|| ListenerAsk::liveliness_subscriber(true, 3), true),
        (|| ListenerAsk::liveliness_subscriber(false, 3), true),
    ];
    let key = "demo/a/**";
    let announces = [
        DeclaredKeyAnnounce::AtDeclare,
        DeclaredKeyAnnounce::AtFirstEntity,
        DeclaredKeyAnnounce::AtFirstMatch,
    ];
    for announce in announces {
        for (order, told) in kinds {
            for cut in [OwnPrefix::Whole, OwnPrefix::NonWild, OwnPrefix::Nothing] {
                // What the caller holds, by the bytes of the key it covers, and whether the entity
                // is announced on it.
                for (covers, announced) in [(0, false), (0, true), (4, true), (6, false), (6, true)]
                {
                    let mut tables = of_build::<Calls>();
                    tables.rule(&keys_policy(
                        announce,
                        DeclaredKeyRetire::AtUndeclare,
                        RedeclaredKeyAnnounce::Once,
                    ));
                    let held = (covers != 0).then(|| {
                        let held = tables.declare_keyexpr(&key[..covers]).expect("a key");
                        own_key::HeldDeclaration {
                            declaration: KeyexprRef {
                                id: held.id,
                                row: Some(held.handle),
                            },
                            prefix_len: covers,
                        }
                    });
                    let stated = own_key::KeyStated {
                        announced,
                        ..own_stated(cut, held, false)
                    };
                    let ask = Asked {
                        key,
                        stated,
                        links: None,
                    };
                    let (made, says) = declare_said(&mut tables, ask, Entity::Listener(order()))
                        .expect("a row with room");
                    let case = std::format!(
                        "{announce:?} {:?} {cut:?} {covers} {announced}",
                        made.entity.row.table
                    );
                    let entity = said_as_read(&tables, &says, made.entity.row, key);
                    let asks = made.entity.row.table == DeclaredTable::LivelinessSubscribers;
                    // One announced on the caller's key while its row holds its own declaration may
                    // be told once the caller's went.
                    let own_covers = match cut {
                        OwnPrefix::Whole => key.len(),
                        OwnPrefix::NonWild => 6,
                        OwnPrefix::Nothing => 0,
                    };
                    let apart =
                        asks && announced && covers != 0 && own_covers != 0 && covers != own_covers;
                    assert_eq!(entity.is_some(), told && !apart, "{case}");
                    if !told {
                        let row = made.entity.row;
                        let read = tables.declared_as::<Words>(row, Telling::AsMade);
                        assert_eq!(read, None, "CONTROL: {case} is told to no peer");
                    }
                    // The declaration made of the key here is spoken for, and no other.
                    let own = made.told[0].filter(|_| made.made);
                    for told in made.told.into_iter().flatten() {
                        let said = said_as_read(&tables, &says, DeclaredRow::of(told), key);
                        assert_eq!(said.is_some(), Some(told) == own, "{case}");
                    }
                }
            }
        }
    }

    let mut tables = of_build::<Calls>();
    let ask = Asked {
        key,
        stated: own_stated(OwnPrefix::Whole, None, false),
        links: None,
    };
    let (made, says) = declare_said(&mut tables, ask, numbered()).expect("a filter with room");
    let own = DeclaredRow::of(made.told[0].expect("its key is told"));
    assert!(said_as_read(&tables, &says, own, key).is_some());
    assert_eq!(
        said_as_read(&tables, &says, made.entity.row, key),
        None,
        "a write filter's row is read"
    );
    // Asked for by none, the same declaration is made: what its caller tells by row is the same.
    let mut tables = of_build::<Calls>();
    let unsaid = declare_in(&mut tables, ask, numbered()).expect("a filter with room");
    let tells = |made: own_key::Made| {
        let entity = made.entity;
        (entity.row, entity.id, made.made, made.again, made.told)
    };
    assert_eq!(
        tells(unsaid),
        tells(made),
        "what a declaration says changes nothing it makes"
    );
}

/// What the program's own declaration of a key answers its row is told as is what the row's reader
/// says of it, and is written for a face that is told the row alone. Turned red by a value that
/// states other links, or that speaks of a row it was not made for (`MadeSays::of_keyexpr`), or by
/// one written for a face whose peer holds the key already (`MadeSays::say_to`).
#[test]
fn a_key_declared_alone_answers_what_it_is_told_as() {
    let key = "demo/alone";
    let mut tables = of_build::<Calls>();
    let declared = tables.declare_keyexpr(key).expect("a key with room");
    let row = DeclaredRow::of(declared.handle);
    let says = told::MadeSays::of_keyexpr(&declared, key.len(), RowLinks::ANY);
    assert!(said_as_read(&tables, &says, row, key).is_some());
    let other = tables
        .declare_keyexpr("demo/other")
        .expect("a key with room");
    assert_eq!(
        said_as_read(&tables, &says, DeclaredRow::of(other.handle), key),
        None,
        "it speaks of its own row alone"
    );
    let mut said = None::<Words>;
    assert!(
        !says.say_to(DeclaredRow::of(other.handle), key, FACE, &mut said),
        "another row is its reader's"
    );
    assert_eq!(said, None);
    #[cfg(feature = "shared-key-ids")]
    {
        let declared = KeyexprDeclared {
            in_dictionary: true,
            ..declared
        };
        let says = told::MadeSays::of_keyexpr(&declared, key.len(), RowLinks::ANY);
        use crate::shared_key_ids::KeysTold;
        for (keys, told) in [
            (KeysTold::Every, true),
            (KeysTold::Outside, false),
            (KeysTold::None, false),
        ] {
            let mut said = None::<Words>;
            assert!(says.say_to(row, key, FACE.told(keys), &mut said));
            assert_eq!(said.is_some(), told, "a peer told {keys:?}");
        }
    }
}

/// A key an entity's declaration holds once more is told once, and a declaration's id skips each
/// one the dictionary the tables hold names. Under `redeclared-key-announce` `again` a told key held once more is
/// answered to be told again, one made now is not. Turned red by an id of the dictionary, or a
/// held key told as a new one (`SessionTables::declare_keyexpr_on`, `SessionTables::declare`).
#[test]
fn a_key_step_skips_the_shared_ids_and_tells_a_held_key_once() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire, RedeclaredKeyAnnounce};
    let mut tables = of_build::<Calls>();
    #[cfg(feature = "shared-key-ids")]
    tables.hold_shared_key_ids(Some(
        crate::shared_key_ids::KeyIds::new([(1, "lab/a")]).expect("valid"),
    ));
    let made = own_declared(&mut tables, "demo/ok")
        .0
        .expect("a key with room");
    #[cfg(feature = "shared-key-ids")]
    assert_eq!(made.id, 2, "the shared id 1 is not taken");
    let told = |tables: &mut SessionTables<Calls, _>, key| {
        let ask = Asked {
            key,
            stated: own_stated(own_key::OwnPrefix::Whole, None, false),
            links: None,
        };
        let made = declare_in(tables, ask, numbered()).expect("a filter with room");
        (made.made, made.told[0], made.again)
    };
    assert_eq!(
        told(&mut tables, "demo/ok"),
        (false, None, None),
        "told once"
    );

    tables.rule(&keys_policy(
        DeclaredKeyAnnounce::AtDeclare,
        DeclaredKeyRetire::AtUndeclare,
        RedeclaredKeyAnnounce::Again,
    ));
    assert_eq!(
        told(&mut tables, "demo/ok"),
        (false, None, Some(made.handle))
    );
    let (now, first, again) = told(&mut tables, "demo/new");
    assert!(now && first.is_some(), "made now, told as any other");
    assert_eq!(again, None, "and not told again");
}

/// The session's own declaration of `prefix` as an entity's declaration makes it, and the
/// declaration evicted for its room.
fn own_declared<F: RowCallbacks, P: Storage>(
    tables: &mut SessionTables<F, P>,
    prefix: &str,
) -> (Result<KeyexprDeclared, RegisterError>, Option<KeyexprGone>) {
    let mut evicted = None;
    let made = tables.declare_keyexpr_on(prefix, RowLinks::ANY, false, Some(&mut evicted));
    (made, evicted)
}

/// What the callback of a refused row handed back is.
fn handed<F>(left: TakenRow<F>) -> u32
where
    F: RowCallbacks<Subscriber = u32, Queryable = u32, LivelinessSubscriber = u32, Matching = u32>,
{
    match left {
        TakenRow::Subscriber(called)
        | TakenRow::Queryable(called)
        | TakenRow::LivelinessSubscriber(called)
        | TakenRow::Matching(called) => called,
        _ => panic!("a row that calls nothing hands nothing back"),
    }
}

/// The entity's own declaration, which `made` declared, by its id and its row.
fn own_of<F: RowCallbacks, P: Storage>(
    tables: &SessionTables<F, P>,
    made: &own_key::Made,
) -> KeyexprRef {
    assert!(made.made, "a declaration of its own made now");
    let row = made.told[0].expect("told first");
    KeyexprRef {
        id: tables.keyexprs().declared(row).expect("its row").id(),
        row: Some(row),
    }
}

/// What a declaration in the tables' tests states of its key, as the helpers hand it to the
/// tables ([`SessionTables::declare`]), on a session that holds a key of any length.
#[derive(Clone, Copy)]
struct Asked<'k> {
    key: &'k str,
    stated: own_key::KeyStated,
    links: Option<RowLinks>,
}

/// A key the caller names by `named`, stating no declaration as the entity's own, its retraction
/// naming its id alone.
fn given_stated(named: KeyexprRef) -> own_key::KeyStated {
    own_key::KeyStated::on_callers(named, false)
}

/// A key named by the entity's own declaration up to `cut`, the caller holding `held`, announced
/// on that declaration, its retraction naming the key where `retracts`.
fn own_stated(
    cut: own_key::OwnPrefix,
    held: Option<own_key::HeldDeclaration>,
    retracts: bool,
) -> own_key::KeyStated {
    own_key::KeyStated {
        cut,
        held,
        retracts,
        announced: false,
        gated: true,
        needs_link: false,
        owner: core::ptr::null(),
    }
}

/// The order a door hands for an entity whose row keeps a callback, as the tables' tests make it.
type OrderOf<F> = EntityCallback<
    <F as RowCallbacks>::Subscriber,
    <F as RowCallbacks>::LivelinessSubscriber,
    (),
    <F as RowCallbacks>::Queryable,
>;

/// A declaration refused: why, and the callback made of its ask, left in the caller's place.
struct StepRefused<F: RowCallbacks> {
    at: crate::declare_refusal::DeclareRefusal,
    left: Option<TakenRow<F>>,
}

impl<F: RowCallbacks> fmt::Debug for StepRefused<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StepRefused")
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// What a declaration in the tables' tests writes beside its key: an entity's order, which the
/// helper keeps in its own place, or a write filter's ask, kept so too.
enum Entity<'k, F: RowCallbacks> {
    Listener(ListenerAsk<OrderOf<F>>),
    Filter(own_key::FilterAsk<'k>),
}

/// A publisher's write filter as a door states one: its writes go where `destination` says, to
/// the one `node` where it names one, its Interest aggregated where `aggregate` says so and asked
/// as `asks` says, with no encoding and no plain way.
fn filter_to<'k>(
    destination: Locality,
    node: Option<SessionZid>,
    aggregate: bool,
    asks: own_key::Asking,
) -> own_key::FilterAsk<'k> {
    let word = crate::qos::QosLevels {
        destination,
        ..crate::qos::QosLevels::of_bits(0)
    }
    .to_bits();
    own_key::FilterAsk {
        node,
        aggregate,
        ..own_key::FilterAsk::new(Plane::Subscribers, word, asks)
    }
}

/// A publisher's write filter declared on `key` with writes to the one node `node`, which go where
/// `destination` says.
#[cfg(feature = "publish-statements")]
fn addressed<F: RowCallbacks, P: Storage>(
    tables: &mut SessionTables<F, P>,
    key: &str,
    destination: Locality,
    node: SessionZid,
) -> WriteFilterHandle {
    let filter = filter_to(destination, Some(node), false, own_key::Asking::Always);
    declare_in(
        tables,
        Asked {
            key,
            stated: given_stated(KeyexprRef::default()),
            links: None,
        },
        Entity::Filter(filter),
    )
    .expect("a filter with room")
    .entity
    .row
    .handle()
    .expect("a write filter's row")
}

/// A write filter that asks nothing, the entity a declaration numbers apart between its key and
/// its row.
fn numbered<'k, F: RowCallbacks>() -> Entity<'k, F> {
    Entity::Filter(numbered_filter())
}

/// The filter [`numbered`] declares.
fn numbered_filter<'k>() -> own_key::FilterAsk<'k> {
    filter_to(Locality::Remote, None, false, own_key::Asking::Never)
}

/// The one declaration of `entity` as `ask` names it, under every id, its row's callback made
/// of its order as the order states it.
fn declare_in<'k, F: RowCallbacks, P: Storage>(
    tables: &mut SessionTables<F, P>,
    ask: Asked<'k>,
    entity: Entity<'k, F>,
) -> Result<own_key::Made, StepRefused<F>> {
    declare_told(tables, ask, entity).0
}

/// [`declare_in`], beside it the declaration evicted for its room.
fn declare_told<'k, F: RowCallbacks, P: Storage>(
    tables: &mut SessionTables<F, P>,
    ask: Asked<'k>,
    entity: Entity<'k, F>,
) -> (Result<own_key::Made, StepRefused<F>>, Option<KeyexprGone>) {
    let mut evicted = None;
    let made = declare_routed(tables, ask, entity, &mut || false, &mut evicted);
    (made, evicted)
}

/// [`declare_in`], beside it what its rows are told as.
fn declare_said<'k, F: RowCallbacks, P: Storage>(
    tables: &mut SessionTables<F, P>,
    ask: Asked<'k>,
    entity: Entity<'k, F>,
) -> Result<(own_key::Made, told::MadeSays), StepRefused<F>> {
    let mut says = None;
    let made = declare_into(
        tables,
        ask,
        entity,
        &mut || false,
        &mut None,
        Some(&mut says),
    )?;
    Ok((
        made,
        says.expect("a declaration made says what it is told as"),
    ))
}

/// [`declare_in`], what the declaration reads beside the tables read of `side` and the
/// declaration evicted for its room written to `evicted`.
fn declare_routed<'k, F: RowCallbacks, P: Storage>(
    tables: &mut SessionTables<F, P>,
    ask: Asked<'k>,
    entity: Entity<'k, F>,
    side: &mut impl own_key::DeclareSide,
    evicted: &mut Option<KeyexprGone>,
) -> Result<own_key::Made, StepRefused<F>> {
    declare_into(tables, ask, entity, side, evicted, None)
}

/// [`declare_routed`], what its rows are told as written to `says`.
fn declare_into<'k, F: RowCallbacks, P: Storage>(
    tables: &mut SessionTables<F, P>,
    ask: Asked<'k>,
    entity: Entity<'k, F>,
    side: &mut impl own_key::DeclareSide,
    evicted: &mut Option<KeyexprGone>,
    says: Option<&mut Option<told::MadeSays>>,
) -> Result<own_key::Made, StepRefused<F>> {
    let (mut place, mut stated);
    let mut entity = match entity {
        Entity::Listener(order) => {
            place = Some(order);
            own_key::RowAsk::Listener(&mut place)
        }
        Entity::Filter(filter) => {
            stated = filter;
            own_key::RowAsk::WriteFilter(&mut stated)
        }
    };
    let make = |order: OrderOf<F>| {
        order
            .into_listener(|()| <F::LivelinessPresence as Presence>::uncalled().ok_or(()))
            .ok()
            .expect("a kind the tables keep")
    };
    let mut left = None;
    tables
        .declare(
            ask.key,
            &ask.stated,
            ask.links,
            crate::limit_binding::Quota::UNBOUNDED,
            &mut entity,
            make,
            side,
            evicted,
            &mut left,
            says,
        )
        .map_err(|at| StepRefused { at, left })
}

/// The entity's own key is cut where its declaration ends, named by the caller's declaration
/// where that covers exactly the cut and by none for an empty cut; a key the caller named is not
/// cut, nor measured. Turned red by a cut at the wrong chunk, or by a held declaration of another
/// length taken for the cut (`KeyStated::cut`).
#[test]
fn an_own_key_is_cut_where_its_declaration_ends() {
    use crate::limit_binding::Quota;
    use crate::session_tables::own_key::{HeldDeclaration, OwnCut, OwnPrefix};
    let held = |prefix_len| HeldDeclaration {
        declaration: KeyexprRef::by_id(7),
        prefix_len,
    };
    let cut = |key, cut, held| own_stated(cut, held, false).cut(key, Quota::UNBOUNDED);
    assert_eq!(
        cut("demo/a/**", OwnPrefix::NonWild, None),
        Ok(OwnCut {
            prefix: "demo/a",
            named: None,
        })
    );
    assert_eq!(
        cut("demo/a/**", OwnPrefix::NonWild, Some(held(6)))
            .unwrap()
            .named,
        Some(KeyexprRef::by_id(7)),
        "the caller's declaration of exactly the cut names it"
    );
    assert_eq!(
        cut("demo/a/**", OwnPrefix::Whole, Some(held(6))),
        Ok(OwnCut {
            prefix: "demo/a/**",
            named: None,
        }),
        "a held declaration of another length is not the cut's"
    );
    assert_eq!(
        cut("**/x", OwnPrefix::NonWild, None),
        Ok(OwnCut {
            prefix: "",
            named: Some(KeyexprRef::by_id(0)),
        }),
        "a key that opens wild declares nothing"
    );
    assert_eq!(
        own_stated(OwnPrefix::Whole, None, false).cut("demo/long", Quota::at_most(4)),
        Err(RegisterError::KeyexprTooLong)
    );
    assert_eq!(
        given_stated(KeyexprRef::by_id(7)).cut("demo/a/**", Quota::UNBOUNDED),
        Ok(OwnCut {
            prefix: "",
            named: Some(KeyexprRef::by_id(0)),
        }),
        "a key the caller named declares nothing of its own"
    );
}

/// A refusal before the key step is read at the step the key step would answer it at: a key the
/// entity's own declaration names past the session's bound at the key, whatever refused; a kind
/// the build keeps no row of at the entity; any other at the key where the step would declare
/// one, and at the entity where the caller declared the key or a declaration names it already.
/// Turned red by a refusal read at the wrong step
/// (`KeyStated::refused`).
#[test]
fn a_refusal_before_the_key_step_is_read_at_the_step_it_would_refuse() {
    use crate::declare_refusal::{DeclareRefusal, Refusal, StatementNotHonoured};
    use crate::limit_binding::Quota;
    use crate::session_tables::own_key::{HeldDeclaration, OwnPrefix};
    let refused = |key, stated: own_key::KeyStated, longest, why| stated.refused(key, longest, why);
    let unnamed = own_stated(OwnPrefix::Whole, None, false);
    let named = own_stated(
        OwnPrefix::Whole,
        Some(HeldDeclaration {
            declaration: KeyexprRef::by_id(3),
            prefix_len: "demo".len(),
        }),
        false,
    );
    let given = given_stated(KeyexprRef::default());
    let wide = Quota::UNBOUNDED;
    assert_eq!(
        refused("demo", unnamed, wide, Refusal::Closed),
        DeclareRefusal::Key(Refusal::Closed)
    );
    assert_eq!(
        refused("demo", named, wide, Refusal::Closed),
        DeclareRefusal::Entity(Refusal::Closed)
    );
    assert_eq!(
        refused(
            "demo",
            given,
            wide,
            Refusal::NotHonoured(StatementNotHonoured::Links)
        ),
        DeclareRefusal::Entity(Refusal::NotHonoured(StatementNotHonoured::Links))
    );
    assert_eq!(
        refused("demo", unnamed, wide, Refusal::NotBuilt),
        DeclareRefusal::Entity(Refusal::NotBuilt),
        "a kind the build keeps no row of is the entity's"
    );
    for (why, stated) in [
        (Refusal::Closed, named),
        (Refusal::NotBuilt, named),
        (Refusal::Closed, given),
    ] {
        assert_eq!(
            refused("demo/long", stated, Quota::at_most(4), why),
            DeclareRefusal::Key(Refusal::KeyTooLong),
            "the key's refusal first: {why:?}"
        );
    }
}

/// The declaration a key goes on the wire by is read off how its caller states it: the one a key
/// the caller names states, and for an entity with a declaration of its own the one the caller
/// holds, where the entity is announced on the caller's key and the held one covers no more than
/// the key. The CONTROL is the same holder announced on its own declaration, which names none.
/// Turned red by `KeyStated::named` reading the holder's declaration whatever is announced, or
/// one longer than the key.
#[test]
fn a_key_is_named_by_the_declaration_its_statement_says() {
    use crate::session_tables::own_key::{HeldDeclaration, KeyStated, OwnPrefix};
    let of = |id| KeyexprRef::by_id(id);
    let held = |announced, prefix_len| KeyStated {
        cut: OwnPrefix::Whole,
        held: Some(HeldDeclaration {
            declaration: of(3),
            prefix_len,
        }),
        retracts: false,
        announced,
        gated: true,
        needs_link: false,
        owner: core::ptr::null(),
    };
    assert_eq!(given_stated(of(5)).named("demo/a"), of(5), "stated");
    assert_eq!(held(true, 4).named("demo/a"), of(3), "held, a prefix");
    assert_eq!(held(true, 6).named("demo/a"), of(3), "held, the whole key");
    assert_eq!(held(true, 7).named("demo/a"), of(0), "longer than the key");
    assert_eq!(held(false, 4).named("demo/a"), of(0), "CONTROL: its own");
    let unheld = own_stated(OwnPrefix::Whole, None, false);
    assert_eq!(unheld.named("demo/a"), of(0), "nothing held");
}

/// An entity that declares nothing of its key cuts it before its first byte: the step names the
/// empty declaration, which declares nothing, a declaration the caller holds of the whole key not
/// taken for the cut. Turned red by a cut of `Nothing` that
/// covers any of the key (`OwnPrefix::split`).
#[test]
fn an_entity_that_declares_nothing_names_its_whole_key_past_an_empty_cut() {
    use crate::limit_binding::Quota;
    use crate::session_tables::own_key::{HeldDeclaration, OwnCut, OwnPrefix};
    assert_eq!(OwnPrefix::Nothing.split("demo/a/**"), ("", "demo/a/**"));
    let whole = HeldDeclaration {
        declaration: KeyexprRef::by_id(7),
        prefix_len: "demo/a".len(),
    };
    for held in [None, Some(whole)] {
        assert_eq!(
            own_stated(OwnPrefix::Nothing, held, false).cut("demo/a", Quota::UNBOUNDED),
            Ok(OwnCut {
                prefix: "",
                named: Some(KeyexprRef::by_id(0)),
            }),
            "held {held:?}"
        );
    }
}

/// Each value of `entity-key-declaration` gives each kind the rule its library declares that
/// kind's key by: upstream's announces a subscriber and a queryable on their own non-wild prefix
/// and a token and a liveliness subscriber's Interest on the caller's key with no declaration of
/// their own; zenoh-pico's announces a subscriber on the caller's key and declares the whole key of
/// a token and of a liveliness subscriber; a publisher and a querier declare the whole key under
/// both. Turned red by any one rule written as another's
/// (`EntityKeyDeclaration::rule`).
#[test]
fn each_value_of_entity_key_declaration_gives_each_kind_its_librarys_rule() {
    use crate::policy::EntityKeyDeclaration::{Zenoh, ZenohPico};
    use crate::session_tables::own_key::KeyedKind::{
        LivelinessSubscriber, Publisher, Querier, Queryable, Subscriber, Token,
    };
    use crate::session_tables::own_key::{OwnKeyRule, OwnPrefix};
    let rule = |own, on_callers_key| OwnKeyRule {
        own,
        on_callers_key,
    };
    let cases = [
        (Zenoh, Subscriber, rule(OwnPrefix::NonWild, false)),
        (Zenoh, Queryable, rule(OwnPrefix::NonWild, false)),
        (Zenoh, Token, rule(OwnPrefix::Nothing, true)),
        (Zenoh, LivelinessSubscriber, rule(OwnPrefix::Nothing, true)),
        (ZenohPico, Subscriber, rule(OwnPrefix::NonWild, true)),
        (ZenohPico, Queryable, rule(OwnPrefix::NonWild, false)),
        (ZenohPico, Token, rule(OwnPrefix::Whole, false)),
        (
            ZenohPico,
            LivelinessSubscriber,
            rule(OwnPrefix::Whole, false),
        ),
        (Zenoh, Publisher, rule(OwnPrefix::Whole, false)),
        (Zenoh, Querier, rule(OwnPrefix::Whole, false)),
        (ZenohPico, Publisher, rule(OwnPrefix::Whole, false)),
        (ZenohPico, Querier, rule(OwnPrefix::Whole, false)),
    ];
    for (value, kind, want) in cases {
        assert_eq!(value.rule(kind), want, "{value:?} {kind:?}");
    }
}

/// A key an entity's caller names by its text is stated as `entity-key-declaration` rules under
/// `zenoh`: a subscriber's and a queryable's declared to its first wild chunk and announced on
/// that, a token's and a liveliness subscriber's announced as handed with nothing declared; under
/// `zenoh-pico`, and where the caller names a declaration of its own, it goes as the caller named
/// it. Turned red by the rule of the policy left out of any of them (`KeyStated::rule`).
#[test]
fn a_key_named_by_its_text_is_stated_as_the_policy_rules() {
    use crate::limit_binding::Quota;
    use crate::policy::EntityKeyDeclaration::{Zenoh, ZenohPico};
    use crate::row_callback::ListenerKind::{Queries, Samples, Token, Tokens};
    use crate::session_tables::own_key::{KeyStated, OwnPrefix};
    let text = KeyexprRef::by_id(0);
    for kind in [Samples, Queries, Token, Tokens] {
        for retracts in [false, true] {
            let on_callers = KeyStated::on_callers(text, retracts);
            let under = |mut stated: KeyStated, keys| {
                stated.rule(keys, kind);
                stated
            };
            let by_text = under(on_callers, Zenoh);
            if matches!(kind, Samples | Queries) {
                assert_eq!(
                    by_text,
                    KeyStated {
                        cut: OwnPrefix::NonWild,
                        announced: false,
                        ..on_callers
                    },
                    "{kind:?}"
                );
                let cut = by_text
                    .cut("demo/a/**", Quota::UNBOUNDED)
                    .expect("no key is past this bound");
                assert_eq!((cut.prefix, cut.named), ("demo/a", None), "{kind:?}");
            } else {
                assert_eq!(by_text, on_callers, "{kind:?}");
            }
            assert_eq!(under(on_callers, ZenohPico), on_callers, "{kind:?}");
            let named = KeyStated::on_callers(KeyexprRef::by_id(7), retracts);
            for value in [Zenoh, ZenohPico] {
                assert_eq!(under(named, value), named, "{value:?} {kind:?}");
            }
        }
    }
}

/// What an entity's retraction names beside its id is read off its kind: a token's names its key
/// as its announcement does, a liveliness subscriber's and a write filter's their id alone, a
/// subscriber's and a queryable's their key; an order of a kind this build keeps no row of is
/// refused at its kind, and the tables' one declaration refuses it at the entity with nothing
/// taken. Turned red by any kind read as another's (`RowAsk::retract`, `SessionTables::declare`).
#[test]
fn an_entitys_retraction_is_read_off_its_kind() {
    use crate::declare_refusal::{DeclareRefusal, Refusal};
    use crate::session_tables::own_key::RowAsk;
    let of = |ask: ListenerAsk<OrderOf<Calls>>| RowAsk::Listener(&mut Some(ask)).retract();
    assert_eq!(of(ListenerAsk::token(())), Ok(Retraction::AsAnnounced));
    assert_eq!(
        of(ListenerAsk::liveliness_subscriber(false, 3)),
        Ok(Retraction::ById)
    );
    assert_eq!(
        of(ListenerAsk::subscriber(Locality::Any, 1)),
        Ok(Retraction::Own)
    );
    assert_eq!(
        RowAsk::<OrderOf<Calls>>::WriteFilter(&mut numbered_filter()).retract(),
        Ok(Retraction::ById)
    );
    assert_eq!(
        RowAsk::<OrderOf<Calls>>::Listener(&mut None).retract(),
        Err(Refusal::NotBuilt)
    );

    let mut tables = of_build::<Calls>();
    let next = tables.next_entity_id();
    let mut evicted = None;
    let mut left = None;
    let mut says = None;
    let refused = tables
        .declare(
            "demo/n",
            &own_stated(own_key::OwnPrefix::Whole, None, false),
            None,
            crate::limit_binding::Quota::UNBOUNDED,
            &mut RowAsk::<OrderOf<Calls>>::Listener(&mut None),
            |_| unreachable!("no row is made of no order"),
            &mut || false,
            &mut evicted,
            &mut left,
            Some(&mut says),
        )
        .map(|_| ())
        .expect_err("a kind with no row");
    assert_eq!(refused, DeclareRefusal::Entity(Refusal::NotBuilt));
    assert!(evicted.is_none() && left.is_none(), "nothing to tell");
    assert_eq!(says, None, "and nothing said of it");
    assert!(tables.keyexprs().is_empty(), "nothing declared");
    assert_eq!(tables.next_entity_id(), next, "no id taken");
}

/// The closed key gate admits an entity's key in the role its row's kind says: a filter that counts
/// subscribers as a publisher's and one that counts queryables as a querier's, a listener as its
/// own kind, and a liveliness subscriber in none, its key an Interest's pattern. Turned red by any
/// kind read as another's (`RowAsk::gated_kind`).
#[test]
fn an_entity_is_gated_as_the_kind_its_row_says() {
    use crate::key_gate::EntityKind;
    let of =
        |ask: ListenerAsk<OrderOf<Calls>>| own_key::RowAsk::Listener(&mut Some(ask)).gated_kind();
    assert_eq!(
        of(ListenerAsk::subscriber(Locality::Any, 1)),
        Some(EntityKind::Subscriber)
    );
    assert_eq!(
        of(ListenerAsk::token(())),
        Some(EntityKind::LivelinessToken)
    );
    assert_eq!(of(ListenerAsk::liveliness_subscriber(false, 3)), None);
    let of = |plane| {
        let filter = &mut own_key::FilterAsk::new(plane, 0, own_key::Asking::Never);
        own_key::RowAsk::<OrderOf<Calls>>::WriteFilter(filter).gated_kind()
    };
    assert_eq!(of(Plane::Subscribers), Some(EntityKind::Publisher));
    let queriers = Plane::Queryables {
        complete_required: false,
    };
    assert_eq!(of(queriers), Some(EntityKind::Querier));
}

/// The key step refuses a set of links the session honours none of, at the key where it would
/// declare one and at the entity where the key is named already, with nothing declared; an
/// entity numbered apart that finds no id left is refused at the id, its key's declaration taken
/// back. Turned red by a refusal read at the wrong step, or a declaration left after one
/// (`SessionTables::declare`).
#[test]
fn a_key_step_refuses_a_set_and_a_spent_id_with_nothing_declared() {
    use crate::declare_refusal::{DeclareRefusal, Refusal, StatementNotHonoured};
    use crate::link_restriction::RowLinks;
    use crate::session_tables::own_key::{HeldDeclaration, OwnPrefix};
    let mut tables = of_build::<Calls>();
    let subscriber = || Entity::Listener(ListenerAsk::subscriber(Locality::Any, 1));
    let ask = |stated, restricted: bool| Asked {
        key: "demo/a/**",
        stated,
        links: restricted.then_some(RowLinks::ANY),
    };
    let own = own_stated(OwnPrefix::NonWild, None, true);
    let refused = declare_in(&mut tables, ask(own, true), subscriber());
    assert_eq!(
        refused.map(|_| ()).map_err(|refused| refused.at),
        Err(DeclareRefusal::Key(Refusal::NotHonoured(
            StatementNotHonoured::Links
        )))
    );
    let named_already = own_stated(
        OwnPrefix::NonWild,
        Some(HeldDeclaration {
            declaration: KeyexprRef::by_id(3),
            prefix_len: "demo/a".len(),
        }),
        true,
    );
    let refused = declare_in(&mut tables, ask(named_already, true), subscriber());
    assert_eq!(
        refused.map(|_| ()).map_err(|refused| refused.at),
        Err(DeclareRefusal::Entity(Refusal::NotHonoured(
            StatementNotHonoured::Links
        )))
    );
    assert!(tables.keyexprs().is_empty(), "nothing declared");

    tables.entity_ids_from(None);
    let refused = declare_in(&mut tables, ask(own, false), numbered());
    assert_eq!(
        refused.map(|_| ()).map_err(|refused| refused.at),
        Err(DeclareRefusal::Id)
    );
    assert!(
        tables.keyexprs().is_empty(),
        "the key's declaration went back"
    );

    tables.entity_ids_from(Some(5));
    let made = declare_in(&mut tables, ask(own, false), numbered()).expect("CONTROL: an id left");
    let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
    let row = tables.write_filters().get(handle).unwrap();
    assert_eq!(
        (row.filter_facts().entity(), made.entity.id),
        (5, 6),
        "the entity, then its Interest"
    );
    assert_eq!(row.own(), own_of(&tables, &made).row);
}

/// A liveliness subscriber whose set is read by a rule is refused by name, whichever rule it is,
/// with nothing declared and its callback left to the caller. The CONTROLs are its set with no rule
/// and, by each rule, a subscriber and a token, each made. Turned red by a rule let through to the
/// row (`RowAsk::refuses_rule_of`), or refused of an entity that answers by it.
#[cfg(feature = "entity-link-rules")]
#[test]
fn a_liveliness_subscriber_takes_no_rule_of_its_links() {
    use crate::declare_refusal::{DeclareRefusal, Refusal, StatementNotHonoured};
    use crate::link_restriction::{LinkRestriction, LinkRule, RowLinks};
    use crate::policy::{EntityLinkRestriction, SessionPolicy};
    use crate::policy_binding::PolicyValue;
    use crate::session_tables::own_key::OwnPrefix;
    // A build that fixes the policy off refuses every set, whoever's it is.
    if !EntityLinkRestriction::DOMAIN.contains(EntityLinkRestriction::On) {
        return;
    }
    let mut tables = of_build::<Calls>();
    let mut policy = SessionPolicy::defaults();
    policy
        .select_entity_link_restriction(EntityLinkRestriction::On)
        .expect("the test build's domain holds every value");
    tables.rule(&policy);
    let set = LinkRestriction::only([1, 10]).expect("two slots");
    let ask = |links| Asked {
        key: "demo/a/**",
        stated: own_stated(OwnPrefix::NonWild, None, true),
        links: Some(links),
    };
    let hears_tokens = || Entity::Listener(ListenerAsk::liveliness_subscriber(false, 1));
    let both = LinkRule::PATH_AND_PEERS;
    for bits in [both, both | LinkRule::REGISTERED_ONLY, LinkRule::HEAR_ALL] {
        let rule = LinkRule::of_bits(bits, true).expect("a rule");
        let ruled = RowLinks::ruled(set, rule, 1 << 10);
        let refused = declare_in(&mut tables, ask(ruled), hears_tokens());
        assert_eq!(
            refused.map(|_| ()).map_err(|refused| refused.at),
            Err(DeclareRefusal::Key(Refusal::NotHonoured(
                StatementNotHonoured::Links
            ))),
            "{rule:?}"
        );
        assert!(tables.keyexprs().is_empty(), "nothing declared");
    }
    declare_in(&mut tables, ask(RowLinks::of(set)), hears_tokens())
        .expect("CONTROL: its set with no rule");
    let ruled = RowLinks::ruled(
        set,
        LinkRule::of_bits(both, false).expect("a rule"),
        1 << 10,
    );
    let subscriber = Entity::Listener(ListenerAsk::subscriber(Locality::Any, 1));
    declare_in(&mut tables, ask(ruled), subscriber).expect("CONTROL: a subscriber by the rule");
    let token = Entity::Listener(ListenerAsk::token(()));
    declare_in(&mut tables, ask(ruled), token).expect("CONTROL: a token by the rule");
}

/// An entity refused at its id gives back the hold its key step took of a retired declaration it
/// held again: the declaration is retired once more, still the peers'; one the step made now goes
/// with its row, as no peer was told it; and the retired one a full table evicted for that one is
/// left to the caller to retract. Turned red by a give-back that discards the revived declaration
/// or retires the one made now (`SessionTables::declare`), or a refusal that drops what was
/// evicted on the way (`SessionTables::declare`).
#[test]
fn a_refused_id_retires_a_revived_declaration_again() {
    use crate::declare_refusal::DeclareRefusal;
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire, RedeclaredKeyAnnounce};
    use crate::session_tables::own_key::OwnPrefix;
    let mut tables = of_build::<Calls>();
    tables.rule(&keys_policy(
        DeclaredKeyAnnounce::AtDeclare,
        DeclaredKeyRetire::AtClose,
        RedeclaredKeyAnnounce::Once,
    ));
    let made = own_declared(&mut tables, "demo/r").0;
    let handle = made.expect("a key with room").handle;
    assert_eq!(
        tables.keyexprs().declared(handle).map(|row| row.stage()),
        Some(KeyexprStage::OnWire),
        "CONTROL: told as it is made"
    );
    assert_eq!(
        tables.let_go_of_keyexpr(handle, KeyGoes::AsRuled),
        None,
        "retired, not gone"
    );
    let stage = |tables: &SessionTables<Calls, _>| {
        tables.keyexprs().declared(handle).map(|row| row.stage())
    };
    assert_eq!(stage(&tables), Some(KeyexprStage::Retired));

    let ask = |key| Asked {
        key,
        stated: own_stated(OwnPrefix::Whole, None, false),
        links: None,
    };
    tables.entity_ids_from(None);
    let refused = |tables: &mut SessionTables<Calls, _>, key| {
        let (made, evicted) = declare_told(tables, ask(key), numbered());
        let refused = made.map(|_| ()).expect_err("no id left");
        assert_eq!(refused.at, DeclareRefusal::Id);
        evicted.map(|gone| (gone.handle, gone.told))
    };
    assert_eq!(refused(&mut tables, "demo/r"), None);
    assert_eq!(
        stage(&tables),
        Some(KeyexprStage::Retired),
        "the revived declaration retired once more"
    );

    assert_eq!(refused(&mut tables, "demo/s"), None);
    assert_eq!(tables.keyexprs().len(), 1, "made now, it goes with its row");

    tables.limit_to(&TableRows {
        keyexprs: 1,
        ..rows()
    });
    assert_eq!(
        refused(&mut tables, "demo/s"),
        Some((handle, true)),
        "the retired row a full table made room of is the caller's to retract"
    );
    assert!(tables.keyexprs().is_empty());
}

/// What the key step took is given back when no peer was told it: a
/// declaration it made taken back whole and its id given back, as a row refused after its id
/// does. Rows held `Local` again from a place on keep the ones before it told. Turned red by an
/// untold declaration answered to be retracted, an id kept, or a told row put back
/// (`SessionTables::declare`, `Going::Untold`).
#[test]
fn a_key_step_gives_back_what_no_peer_was_told() {
    let mut tables = of_build::<Calls>();
    let ask = Asked {
        key: "demo/b",
        stated: own_stated(own_key::OwnPrefix::Whole, None, false),
        links: None,
    };
    let next = tables.next_entity_id();
    tables.limit_to(&TableRows {
        publishers: 0,
        ..rows()
    });
    let refused = declare_in(&mut tables, ask, numbered())
        .map(|_| ())
        .expect_err("the filter's row refused");
    assert_eq!(
        refused.at,
        crate::declare_refusal::DeclareRefusal::Entity(crate::declare_refusal::Refusal::TableFull)
    );
    assert!(tables.keyexprs().is_empty());
    assert_eq!(tables.next_entity_id(), next, "its id given back");

    tables.limit_to(&TableRows {
        publishers: 2,
        ..rows()
    });
    // Each declaration is taken back whole, its key's declaration held back from `back` on.
    let mut key_told = |key, back: usize| {
        let made =
            declare_in(&mut tables, Asked { key, ..ask }, numbered()).expect("a row with room");
        assert!(made.told[0].is_some(), "made now, told as it is made");
        match tables.undone(
            made.entity.row,
            None,
            Going::Untold(&made.told[back..]),
            false,
        ) {
            Some(Undone::Gone(gone)) => gone.key.map(|key| key.told),
            _ => panic!("the row goes"),
        }
    };
    assert_eq!(
        key_told("demo/b", 1),
        Some(true),
        "CONTROL: the row before the place stays told"
    );
    assert_eq!(
        key_told("demo/c", 0),
        Some(false),
        "held back, it goes with nothing to retract"
    );
}

/// The loan of a declared key names the owner its declaration states, a listener's and a filter's
/// alike, beside the text the core lent; one that states none leaves the word zero. Turned red by
/// a kind whose declaration writes no owner, or one written over another of the loan's words
/// (`KeyLoan::own`).
#[test]
fn a_loan_names_the_owner_its_declaration_states() {
    use std::borrow::ToOwned;
    let mut tables = of_build::<Calls>();
    let engine = 0u64;
    let owner = core::ptr::from_ref(&engine).cast::<()>();
    let mut lent = |key, owner, entity| {
        let ask = Asked {
            key,
            stated: own_key::KeyStated {
                owner,
                ..own_stated(own_key::OwnPrefix::Whole, None, false)
            },
            links: None,
        };
        let loan = declare_in(&mut tables, ask, entity)
            .expect("a row with room")
            .entity
            .loan;
        // SAFETY: the loan lies in the row just declared, which stands.
        unsafe { (KeyLoan::lent_text(loan).to_owned(), loan.as_ref()[3]) }
    };
    let filter = lent("demo/filter", owner, numbered());
    assert_eq!(filter, ("demo/filter".to_owned(), owner.addr()));
    let token = Entity::Listener(ListenerAsk::token(()));
    let listener = lent("demo/token", owner, token);
    assert_eq!(listener, ("demo/token".to_owned(), owner.addr()));
    let unstated = lent("demo/unstated", core::ptr::null(), numbered());
    assert_eq!(unstated, ("demo/unstated".to_owned(), 0), "CONTROL");
}

/// One take declares the key and the row: the row is written with the step's own declaration and
/// the retraction its kind names; a refused row gives back what the step took, nothing left
/// declared and nothing to retract. Turned red by a row written before its key, a retraction read
/// off the caller's key where the entity's own is asked, or a refused row that leaves its key
/// declared (`SessionTables::declare`).
#[test]
fn a_declaration_takes_its_key_and_row_in_one_step() {
    use crate::declare_refusal::{DeclareRefusal, Refusal};
    use crate::session_tables::own_key::OwnPrefix;
    let mut tables = of_build::<Calls>();
    let ask = Asked {
        key: "demo/c/**",
        stated: own_stated(OwnPrefix::NonWild, None, true),
        links: None,
    };
    let subscriber = |callback| Entity::Listener(ListenerAsk::subscriber(Locality::Any, callback));
    tables.limit_to(&TableRows {
        subscribers: 0,
        ..rows()
    });
    let refused = declare_in(&mut tables, ask, subscriber(7))
        .map(|_| ())
        .expect_err("the row refused");
    assert_eq!(refused.at, DeclareRefusal::Entity(Refusal::TableFull));
    assert!(
        matches!(refused.left, Some(TakenRow::Subscriber(7))),
        "its callback left in the caller's place"
    );
    assert!(tables.keyexprs().is_empty(), "nothing left declared");

    tables.limit_to(&TableRows {
        subscribers: 1,
        ..rows()
    });
    let made = declare_in(&mut tables, ask, subscriber(8)).expect("CONTROL: a row with room");
    let own = own_of(&tables, &made);
    let declared = tables.declaration_of(made.entity.row).expect("its row");
    assert_eq!(
        declared.key.retraction(),
        Retraction::Own,
        "the entity's own key"
    );
    assert_eq!(
        tables
            .retraction_of(declared.key)
            .map(|names| names.names("demo/c/**")),
        Some((own.id, "/**")),
        "past its declaration"
    );
    assert_eq!(
        declared.key.prefix(),
        own.row,
        "named on the wire by its own declaration"
    );
    // A build that reads no `**` names the row's key and matches nothing past it.
    let met = if cfg!(feature = "keyexpr-wildcard-double") {
        std::vec![8]
    } else {
        std::vec![]
    };
    assert_eq!(reached(&tables, "demo/c/x", false), met);
}

/// A declaration on a key the caller named moves the caller's declaration to the wire with its
/// first entity once the entity's row stands, and a refused row leaves it `Local`, untold.
/// Turned red by a declaration told before its row's write and left told by a refusal, or one
/// the first entity on it does not tell (`SessionTables::declare`).
#[test]
fn a_callers_declaration_goes_to_the_wire_once_its_first_row_stands() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire, RedeclaredKeyAnnounce};
    let mut tables = of_build::<Calls>();
    tables.rule(&keys_policy(
        DeclaredKeyAnnounce::AtFirstEntity,
        DeclaredKeyRetire::AtUndeclare,
        RedeclaredKeyAnnounce::Once,
    ));
    let held = own_declared(&mut tables, "demo/g")
        .0
        .expect("a key with room");
    assert_eq!(
        stage_of(&tables, &held),
        KeyexprStage::Local,
        "CONTROL: held local until its first entity"
    );
    let handle = held.handle;
    let stage = |tables: &SessionTables<Calls, _>| {
        tables.keyexprs().declared(handle).expect("its row").stage()
    };
    let ask = Asked {
        key: "demo/g",
        stated: given_stated(KeyexprRef {
            id: held.id,
            row: Some(handle),
        }),
        links: None,
    };
    let subscriber = |callback| Entity::Listener(ListenerAsk::subscriber(Locality::Any, callback));
    tables.limit_to(&TableRows {
        subscribers: 0,
        ..rows()
    });
    declare_in(&mut tables, ask, subscriber(5))
        .map(|_| ())
        .expect_err("the row refused");
    assert_eq!(
        stage(&tables),
        KeyexprStage::Local,
        "a refused row tells nothing"
    );

    tables.limit_to(&TableRows {
        subscribers: 1,
        ..rows()
    });
    let made = declare_in(&mut tables, ask, subscriber(6)).expect("a row with room");
    assert_eq!((made.made, made.told), (false, [None, Some(handle)]));
    assert_eq!(stage(&tables), KeyexprStage::OnWire);
}

/// A closed key set is asked for an entity whose own declaration names its key, and not for one on
/// a key its caller named, which its caller judged, nor for a liveliness subscriber, whose key is
/// the pattern of an Interest; an open one refuses none. Turned red by a declaration that asks the
/// gate whatever its key's statement says (`KeyStated::gated`), whatever the entity's kind
/// (`SessionTables::admit_closed`), or never.
#[cfg(feature = "key-set-closed")]
#[test]
fn a_closed_key_set_is_asked_for_an_entitys_own_key_and_not_for_its_callers() {
    use crate::declare_refusal::{DeclareRefusal, Refusal};
    use crate::session_tables::own_key::OwnPrefix;
    let mut tables = latched_tables();
    tables.set_key_gate(KeyGate::closed(&crate::key_catalogue::tests::TABLE));
    let asked = |stated| Asked {
        key: "a/c",
        stated,
        links: None,
    };
    let own = asked(own_stated(OwnPrefix::Whole, None, false));
    assert_eq!(
        declare_in(&mut tables, own, numbered())
            .expect_err("outside the set")
            .at,
        DeclareRefusal::Entity(Refusal::KeyOutsideSet)
    );
    let callers = asked(given_stated(KeyexprRef::default()));
    declare_in(&mut tables, callers, numbered()).expect("a key its caller named");

    let mut tables = of_build::<Calls>();
    tables.set_key_gate(KeyGate::closed(&crate::key_catalogue::tests::TABLE));
    let subscriber = || Entity::Listener(ListenerAsk::subscriber(Locality::Any, 1));
    assert_eq!(
        declare_in(&mut tables, own, subscriber())
            .expect_err("outside the set")
            .at,
        DeclareRefusal::Entity(Refusal::KeyOutsideSet)
    );
    let tokens = Entity::Listener(ListenerAsk::liveliness_subscriber(false, 2));
    declare_in(&mut tables, own, tokens).expect("a pattern, which no gate judges");
    tables.set_key_gate(KeyGate::open());
    declare_in(&mut tables, own, subscriber()).expect("an open gate");
}

/// A write filter whose own declaration names its key asks its Interest by that declaration,
/// the rest of its key past it; one on a key the caller named by the caller's declaration. The session's rules say whether it asks at all and whether
/// it counts the session's own entities. Turned red by an Interest named by the whole key where a
/// declaration covers it, a caller's key read as the entity's own, or a filter that asks or
/// counts what the rules refuse (`SessionTables::filter_interest`, `SessionTables::declare`).
#[test]
fn a_filters_interest_names_its_key_as_its_own_declaration_does() {
    use crate::session_tables::own_key::OwnPrefix;
    let mut tables = of_build::<Calls>();
    let filter = |aggregate| {
        Entity::Filter(filter_to(
            Locality::Remote,
            None,
            aggregate,
            own_key::Asking::Always,
        ))
    };
    let ask = |key, stated| Asked {
        key,
        stated,
        links: None,
    };
    let own = own_stated(OwnPrefix::NonWild, None, false);
    let made =
        declare_in(&mut tables, ask("demo/f/**", own), filter(true)).expect("a filter with room");
    let mine = own_of(&tables, &made);
    let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
    let interest = tables
        .write_filters()
        .get(handle)
        .and_then(|row| tables.filter_interest(row))
        .map(|interest| (interest.mapping_id, interest.suffix, interest.aggregate));
    assert_eq!(interest, Some((mine.id, Some("/**"), true)));

    let given = KeyexprRef {
        id: mine.id,
        row: mine.row,
    };
    let made = declare_in(
        &mut tables,
        ask("demo/f/b", given_stated(given)),
        filter(false),
    )
    .expect("a second filter with room");
    assert!(!made.made, "a key the caller named");
    let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
    let row = tables.write_filters().get(handle).unwrap();
    assert_eq!(
        tables
            .filter_interest(row)
            .map(|interest| (interest.mapping_id, interest.suffix)),
        Some((mine.id, Some("/b"))),
        "asked by the caller's declaration"
    );
    assert_eq!(row.own(), mine.row, "named by the caller's declaration");
    assert!(
        !row.count_local(),
        "the session delivers to none of its own"
    );

    let mut policy = upstream_policy();
    policy
        .select_write_filter_scope(crate::policy::WriteFilterScope::Off)
        .expect("the test build's domain holds every value");
    // `on` is in the domain of a build that carries the session's delivery to its own
    // subscribers alone; elsewhere the build's one value stands, which counts none.
    let _ = policy.select_local_subscriber(crate::policy::LocalSubscriber::On);
    tables.rule(&policy);
    let counting =
        |destination| Entity::Filter(filter_to(destination, None, false, own_key::Asking::Always));
    let given = || ask("demo/f/c", given_stated(given));
    let made = declare_in(&mut tables, given(), counting(Locality::Any))
        .expect("a third filter with room");
    let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
    let row = tables.write_filters().get(handle).unwrap();
    assert!(!row.asks_peers(), "write-filter-scope off asks none");
    assert!(tables.filter_group_ask(row).is_none(), "nor its groups");
    assert_eq!(
        row.count_local(),
        CountsOwn::new(Plane::Subscribers, true).get(),
        "its own subscribers, which it sends to, where the build counts them"
    );
    let made = declare_in(&mut tables, given(), counting(Locality::Remote))
        .expect("a fourth filter with room");
    let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
    assert!(
        !tables.write_filters().get(handle).unwrap().count_local(),
        "an entity that does not send to its own session counts none of it"
    );
}

/// A filter declared for its entity keeps, from its put, the entity's id, the levels and the
/// timeout it was declared with in its facts and its plain way, where a declaration of its own
/// names the key; on a key the caller named it keeps no way and no id, and asked none it keeps none. The
/// declaration answers the words the key is lent in, the row's own, a subscriber's as a filter's.
/// Turned red by facts left zero or holding another id, level or timeout, a way kept where no own
/// declaration names the key, or a loan of other words (`SessionTables::declare`,
/// `SessionTables::put_filter`, `PlainWay::of`).
#[cfg(feature = "alloc")]
#[test]
fn a_filter_declared_for_its_entity_keeps_its_id_and_plain_way_from_its_put() {
    use crate::publish_options::PlainPutParams;
    use crate::session_tables::own_key::OwnPrefix;
    let mut tables = of_build::<Calls>();
    let params = PlainPutParams {
        destination: Locality::Remote,
        qos: None,
        send: crate::publish_options::SendAs {
            reliable: true,
            express: false,
            priority: crate::qos::Priority::DEFAULT,
        },
    };
    let filter = |plain| {
        Entity::Filter(own_key::FilterAsk {
            timeout_ms: 1_234,
            plain,
            ..own_key::FilterAsk::new(
                Plane::Subscribers,
                crate::publish_options::QosLevels::of_plain(&params).to_bits(),
                own_key::Asking::Never,
            )
        })
    };
    let ask = |key, stated| Asked {
        key,
        stated,
        links: None,
    };
    let own = own_stated(OwnPrefix::Whole, None, false);

    let made =
        declare_in(&mut tables, ask("demo/p", own), filter(true)).expect("a filter with room");
    let mine = own_of(&tables, &made);
    let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
    let row = tables.write_filters().get(handle).unwrap();
    assert_eq!(
        (row.filter_facts().entity(), made.entity.id),
        (1, 2),
        "the entity numbered before its Interest"
    );
    assert_eq!(
        row.filter_facts().levels(),
        crate::publish_options::QosLevels::of_plain(&params),
        "levels"
    );
    #[cfg(feature = "storage-profile")]
    {
        let mut asked = crate::query_parts::QueryAsk::PLAIN;
        row.filter_facts().query_into(&mut asked);
        assert_eq!(asked.parts.timeout_ms, 1_234, "the timeout of its gets");
    }
    // A build with no Push codec sends no plain Put, so its rows keep no way.
    assert_eq!(
        row.plain().is_some(),
        cfg!(feature = "codec-push"),
        "a way kept from the put"
    );
    assert_eq!(made.entity.loan, row.key_loan(), "loan");

    let made = declare_in(&mut tables, ask("demo/q", own), filter(false))
        .expect("a second filter with room");
    let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
    let row = tables.write_filters().get(handle).unwrap();
    assert!(row.plain().is_none(), "asked none, kept none");

    let given = KeyexprRef {
        id: mine.id,
        row: mine.row,
    };
    let made = declare_in(
        &mut tables,
        ask("demo/p", given_stated(given)),
        filter(true),
    )
    .expect("a third filter with room");
    let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
    let row = tables.write_filters().get(handle).unwrap();
    assert!(row.plain().is_none(), "a key the caller named keeps no way");
    assert_eq!(row.filter_facts().entity(), 0, "no entity numbered");
    assert_eq!(made.entity.loan, row.key_loan(), "its loan");

    let made = declare_in(
        &mut tables,
        ask("demo/s", own),
        Entity::Listener(ListenerAsk::subscriber(Locality::Any, 7)),
    )
    .expect("a subscriber with room");
    assert_eq!(
        Some(made.entity.loan),
        tables.entity_key_loan(made.entity.row),
        "a subscriber's loan"
    );
}

/// A row's plain way is made without reading its levels, since every levels word is sent plain
/// where the build sends any so. Turned red by a word of levels no plain Put is made of
/// (`QosLevels::plain_params_in`), which a row would then keep a way for (`PlainWay::of`).
#[cfg(feature = "alloc")]
#[test]
fn a_plain_way_is_kept_of_every_levels_word() {
    use crate::publish_options::QosLevels;
    for word in 0..=QosLevels::MASK {
        for bodied in [false, true] {
            let way = PlainWay::of(bodied);
            assert_eq!(way.map(|way| way.bodied), {
                QosLevels::plain_params_in(word).map(|_| bodied)
            });
        }
    }
}

/// An entity's word names its row by the whole generation the row was taken at: read back while
/// the row stands, and of no row once it went, nor for a word whose generation differs from the
/// row's above the 16 bits a handle names. The CONTROL is the word read back as it was made.
/// Turned red by `row_of_entity_word` comparing the low half alone, or answering for a row gone.
#[test]
fn an_entitys_word_names_its_row_by_the_whole_generation() {
    let mut tables = of_build::<Calls>();
    let sub = tables
        .declare_subscriber("demo/s", Locality::Any, KeyForm::default(), 1)
        .unwrap();
    let row = DeclaredRow::of(sub.handle);
    let word = tables.entity_word(row).expect("a standing entity's word");
    assert_ne!(word, 0);
    assert_eq!(tables.row_of_entity_word(word), Ok(row), "CONTROL");
    let higher = word + (1 << 32);
    assert_eq!(
        tables.row_of_entity_word(higher),
        Err(StaleWord::Unknown),
        "the same low half, another generation"
    );
    assert!(tables.undeclare_subscriber(sub.handle).is_some());
    assert_eq!(tables.row_of_entity_word(word), Err(StaleWord::Unknown));
    assert_eq!(tables.entity_word(row), None, "no word of a row gone");
}

/// A word of no table, or of an index of zero, names no row; a key expression's row is named by
/// its own table's word, which names no entity. Turned red by `DeclaredRow::in_word` reading a
/// word of no table or of no index as a row.
#[test]
fn a_word_of_no_row_names_none() {
    let mut tables = of_build::<Calls>();
    let key = DeclaredRow::of(tables.declare_keyexpr("demo").unwrap().handle);
    let key_word = tables.entity_word(key).expect("a key's word");
    assert_eq!(tables.row_of_entity_word(key_word), Ok(key));
    let sub = tables
        .declare_subscriber("demo/s", Locality::Any, KeyForm::default(), 1)
        .unwrap();
    let word = tables
        .entity_word(DeclaredRow::of(sub.handle))
        .expect("CONTROL: an entity's word");
    for refused in [word & !0xFFFF, word | (0x3F << ENTITY_WORD_TABLE_SHIFT)] {
        assert_eq!(tables.row_of_entity_word(refused), Err(StaleWord::Unknown));
    }
}

/// Tables seeded at the floor the tables before them left take their rows past every generation
/// those took theirs at: a word of the earlier tables names no row of the later ones, even at the
/// same place, and is told apart as one of an earlier session; the later tables' own word names
/// their row (the CONTROL). Seeding is refused once the table added a slot. Turned red by a seed
/// that leaves the slots added at generation zero (`Core::adopt`), or a floor not past the
/// highest generation (`next_generation_floor`).
#[test]
fn tables_seeded_past_the_ones_before_take_no_generation_of_theirs() {
    let mut before = of_build::<Calls>();
    let kept = before
        .declare_subscriber("demo/s", Locality::Any, KeyForm::default(), 1)
        .unwrap();
    let stale = before.entity_word(DeclaredRow::of(kept.handle)).unwrap();
    let floor = before.next_generation_floor().expect("generations left");
    assert_eq!(floor, 1, "past the generation of the row held");
    assert!(!before.seed_generations(floor), "a table that added a slot");

    let mut after = of_build::<Calls>();
    assert!(after.seed_generations(floor));
    let sub = after
        .declare_subscriber("demo/s", Locality::Any, KeyForm::default(), 1)
        .unwrap();
    assert_eq!(sub.handle.place(), kept.handle.place(), "the same place");
    let row = DeclaredRow::of(sub.handle);
    let word = after.entity_word(row).unwrap();
    assert_eq!(after.row_of_entity_word(word), Ok(row), "CONTROL");
    assert_eq!(
        after.row_of_entity_word(stale),
        Err(StaleWord::EarlierSession)
    );
    assert_eq!(
        (word >> 16) as u32,
        floor,
        "the first row is taken at the floor"
    );
}

/// A write filter whose rule asks while some peer is a router asks the faces its Interest only
/// where one is, the router read for that rule alone; whatever its rule, its row keeps the name
/// each group is asked by and the id it spent for that ask, whether the faces are asked or not,
/// and none under `write-filter-scope = off`. Turned red by a filter that asks whatever its peers
/// are, the router read for a rule that does not ask it, a name kept where none is asked
/// (`Asking::asks`, `SessionTables::declare`), or a row that keeps the name only where the faces
/// are asked (`FilterName::Names`, `SessionTables::filter_group_ask`).
#[test]
fn a_filter_asks_its_faces_as_its_rule_says_and_keeps_its_groups_name() {
    use crate::session_tables::own_key::Asking;
    let mut tables = of_build::<Calls>();
    let given = |key| Asked {
        key,
        stated: given_stated(KeyexprRef::default()),
        links: None,
    };
    // `router` `None` for a rule that must not read whether a router is a peer.
    let declared =
        |tables: &mut SessionTables<_, _>, key: &'static str, asks, router: Option<bool>| {
            let filter = Entity::Filter(filter_to(Locality::Remote, None, false, asks));
            let mut router =
                move || router.expect("the router is read for the rule that asks it alone");
            let made = declare_routed(tables, given(key), filter, &mut router, &mut None)
                .expect("a filter with room");
            let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
            let row = tables.write_filters().get(handle).unwrap();
            let faces = row.asks_peers();
            let asked = tables.filter_group_ask(row);
            let groups =
                asked.map(|ask| (ask.mapping_id, ask.suffix.map(std::string::String::from)));
            assert_eq!(
                asked.map(|ask| ask.id),
                groups.as_ref().map(|_| made.entity.id),
                "{key}: by the id the filter spent"
            );
            (faces, groups)
        };
    let whole = |key| Some((0, Some(std::string::String::from(key))));
    assert_eq!(
        declared(&mut tables, "demo/r/a", Asking::Always, None),
        (true, whole("demo/r/a"))
    );
    assert_eq!(
        declared(&mut tables, "demo/r/n", Asking::Never, None),
        (false, whole("demo/r/n")),
        "its groups are asked all the same"
    );
    assert_eq!(
        declared(
            &mut tables,
            "demo/r/w",
            Asking::WhileRouterPeer,
            Some(false)
        ),
        (false, whole("demo/r/w")),
        "no router is a peer"
    );
    assert_eq!(
        declared(&mut tables, "demo/r/x", Asking::WhileRouterPeer, Some(true)),
        (true, whole("demo/r/x")),
        "a router is a peer"
    );
    let mut policy = upstream_policy();
    policy
        .select_write_filter_scope(crate::policy::WriteFilterScope::Off)
        .expect("the test build's domain holds every value");
    tables.rule(&policy);
    assert_eq!(
        declared(&mut tables, "demo/r/o", Asking::Always, None),
        (false, None),
        "write-filter-scope off asks no one"
    );
}

/// A subscriber an aggregate of the caller's stands for is told to no peer, and a publisher's
/// filter one stands for asks the faces nothing of its own, its groups asked all the same; a
/// subscriber none stands for is told, and the caller is not asked of a querier's filter nor of a
/// filter that would not ask. Turned red by an aggregate the row does not read, or one asked of
/// where no aggregate is kept (`DeclareSide::stands_on` in `SessionTables::declare`).
#[cfg(feature = "declaration-aggregation")]
#[test]
fn an_entity_an_aggregate_stands_for_is_told_to_no_peer_and_asks_nothing() {
    use crate::session_tables::own_key::{Asking, DeclareSide};
    struct Aggregates {
        under: &'static str,
        asked: Vec<(std::string::String, Option<Locality>)>,
    }
    impl DeclareSide for Aggregates {
        fn router_peer(&self) -> bool {
            false
        }
        fn stands_on(&mut self, key: &str, origin: Option<Locality>) -> bool {
            self.asked.push((key.into(), origin));
            key.starts_with(self.under)
        }
    }
    let mut tables = of_build::<Calls>();
    let mut side = Aggregates {
        under: "demo/agg/",
        asked: Vec::new(),
    };
    let given = |key| Asked {
        key,
        stated: given_stated(KeyexprRef::default()),
        links: None,
    };
    let mut untold = |side: &mut Aggregates, key| {
        let subscriber = Entity::Listener(ListenerAsk::subscriber(Locality::Remote, 1));
        let made =
            declare_routed(&mut tables, given(key), subscriber, side, &mut None).expect("room");
        let handle: SubscriberHandle = made.entity.row.handle().unwrap();
        tables.subscriber(handle).unwrap().untold()
    };
    assert!(
        untold(&mut side, "demo/agg/s"),
        "one an aggregate stands for"
    );
    assert!(!untold(&mut side, "demo/plain/s"), "one none stands for");
    let mut faces_asked = |side: &mut Aggregates, key, plane, asks| {
        let mut filter = filter_to(Locality::Remote, None, false, asks);
        filter.plane = plane;
        let filter = Entity::Filter(filter);
        let made = declare_routed(&mut tables, given(key), filter, side, &mut None).expect("room");
        let handle: WriteFilterHandle = made.entity.row.handle().unwrap();
        let row = tables.write_filters().get(handle).unwrap();
        assert!(
            tables.filter_group_ask(row).is_some(),
            "{key}: its groups are asked"
        );
        row.asks_peers()
    };
    let publishers = Plane::Subscribers;
    let queriers = Plane::Queryables {
        complete_required: false,
    };
    assert!(!faces_asked(
        &mut side,
        "demo/agg/p",
        publishers,
        Asking::Always
    ));
    assert!(faces_asked(
        &mut side,
        "demo/plain/p",
        publishers,
        Asking::Always
    ));
    assert!(faces_asked(
        &mut side,
        "demo/agg/q",
        queriers,
        Asking::Always
    ));
    assert!(!faces_asked(
        &mut side,
        "demo/agg/n",
        publishers,
        Asking::Never
    ));
    assert_eq!(
        side.asked,
        [
            (
                std::string::String::from("demo/agg/s"),
                Some(Locality::Remote)
            ),
            (
                std::string::String::from("demo/plain/s"),
                Some(Locality::Remote)
            ),
            (std::string::String::from("demo/agg/p"), None),
            (std::string::String::from("demo/plain/p"), None),
        ]
    );
}

/// A complete queryable whose key is held as the program declared it, not in canon form, answers
/// a complete query on what its canon form includes: the three keys whose inclusion the matcher
/// reads apart from their form's. Turned red by `includes` reading the text as held.
#[cfg(all(
    feature = "keyexpr-wildcard-single",
    feature = "keyexpr-wildcard-double",
    feature = "keyexpr-dollar-star",
    feature = "keyexpr-includes"
))]
#[test]
fn a_complete_queryable_held_as_given_answers_what_its_canon_form_includes() {
    for (held, asked) in [("**/*", "a/**"), ("a/$*", "a/*"), ("a/$*/b", "a/*/b")] {
        assert!(answers(held, true, asked, true), "{held} answers {asked}");
        assert!(
            !answers(held, false, asked, true),
            "{held}: only a complete one counts"
        );
    }
}

/// The tables' rules of their keys read each policy as the session's open stated it, and a close
/// begun retires a told declaration whatever `declared-key-retire` says. The CONTROL is the rules
/// of tables no open ruled, upstream's, which hold back, retire and tell again nothing. Turned red
/// by a rule read off another policy than its own (`KeyexprRules::of`), or a close begun that
/// retires nothing.
#[test]
fn the_keys_rules_read_each_policy_as_the_open_stated_it() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire, RedeclaredKeyAnnounce};
    let unruled = KeyexprRules::default();
    assert_eq!(
        (unruled.made(), unruled.retires(), unruled.again()),
        (KeyexprStage::OnWire, false, false),
        "CONTROL"
    );
    assert!(!unruled.waits_for_match(), "CONTROL");
    let stated = KeyexprRules::of(
        &keys_policy(
            DeclaredKeyAnnounce::AtFirstEntity,
            DeclaredKeyRetire::AtClose,
            RedeclaredKeyAnnounce::Again,
        ),
        false,
    );
    assert_eq!(
        (stated.made(), stated.retires(), stated.again()),
        (KeyexprStage::Local, true, true)
    );
    assert!(!stated.waits_for_match(), "its first entity tells it");
    let matched = KeyexprRules::of(
        &keys_policy(
            DeclaredKeyAnnounce::AtFirstMatch,
            DeclaredKeyRetire::AtUndeclare,
            RedeclaredKeyAnnounce::Once,
        ),
        false,
    );
    assert_eq!(
        (matched.made(), matched.waits_for_match()),
        (KeyexprStage::Local, true)
    );
    #[cfg(feature = "close-undeclarations")]
    {
        let closing = KeyexprRules::of(&upstream_policy(), true);
        assert_eq!(
            (closing.made(), closing.retires(), closing.again()),
            (KeyexprStage::OnWire, true, false),
            "a close begun retires"
        );
    }
}

/// A build whose closes retire no key (no `close-undeclarations`) retracts a told key with its
/// last holder under `at-undeclare` even where a close's mark is set, keeps no row of it, and has
/// none to evict. Turned red by a rule that reads the mark in such a build (`KeyexprRules::retires`).
#[cfg(not(feature = "close-undeclarations"))]
#[test]
fn a_build_that_retires_no_key_retracts_each_with_its_last_holder() {
    use crate::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire};
    let mut tables = ruled(
        DeclaredKeyAnnounce::AtDeclare,
        DeclaredKeyRetire::AtUndeclare,
    );
    tables.keyexpr_rules.close_begun = true;
    let told = tables.declare_keyexpr("demo/kept").unwrap();
    let gone = tables
        .let_go_of_keyexpr(told.handle, KeyGoes::AsRuled)
        .expect("retracted");
    assert_eq!((gone.id, gone.told), (told.id, true));
    assert!(tables.keyexprs().is_empty(), "no row is kept");
    assert_eq!(tables.evict_retired_keyexpr(), None);
}

/// The close under `closed-entity-key` = `keep` (`Going::Closed`) takes an entity's callback
/// and keeps its row for the key its handle reads: the row leaves every lookup, its words stay
/// where they lay, read by its word, and its handle's undeclaration lets it go. A key
/// expression's row is no row the close keeps, and a standing row's word lends nothing through
/// the closed read.
///
/// Turned red by a close that takes the row whole ("the key stays where it lay"), one that keeps
/// the callback ("the callback goes at the close"), an undeclaration that leaves the row ("the
/// row goes at its handle's undeclaration"), or a `holds_row` that reads a word's low half alone
/// ("another's word").
#[cfg(feature = "carries-zenoh-session-rules")]
#[test]
fn a_row_the_close_keeps_lends_its_key_until_its_handle_lets_it_go() {
    let (mut tables, _) = placed::<Calls>(&rows(), 256);
    let sub = tables
        .declare_subscriber("k/kept", Locality::Any, KeyForm::default(), 4)
        .expect("under the subscribers' bound")
        .handle;
    let other = tables
        .declare_subscriber("k/open", Locality::Any, KeyForm::default(), 6)
        .expect("under the subscribers' bound")
        .handle;
    let (row, open) = (DeclaredRow::of(sub), DeclaredRow::of(other));
    let word = tables.entity_word(row).expect("a standing entity's word");
    let open_word = tables.entity_word(open).expect("a standing entity's word");
    let at = tables
        .entity_key_loan(row)
        .expect("CONTROL: a standing row's words");
    assert_eq!(
        tables.closed_entity_key_loan(open_word),
        None,
        "a standing row lends through its own read alone"
    );
    let Some(Undone::Gone(gone)) = tables.undone(row, None, Going::Closed, false) else {
        panic!("the row stood");
    };
    assert!(
        matches!(gone.taken, Some(TakenRow::Subscriber(4))),
        "the callback goes at the close"
    );
    assert!(gone.facts.is_none() && !gone.tells, "no retraction is told");
    assert!(tables.entity_of(row).is_none(), "it leaves every lookup");
    assert_eq!(
        tables.closed_entity_key_loan(word),
        Some(at),
        "the key stays where it lay"
    );
    // SAFETY: the words are the kept row's loan, whose text stands with the row.
    assert_eq!(unsafe { KeyLoan::lent_text(at) }, "k/kept", "text");
    assert!(tables.holds_row(row, None), "the row keeps its slot");
    assert!(tables.holds_row(row, Some(word)), "by its word");
    assert!(tables.holds_row(open, Some(open_word)), "a standing one");
    // A word of the same handle's bits, its generation another above the half a handle names.
    let another = word + (1 << 32);
    assert!(!tables.holds_row(row, Some(another)), "another's word");
    let key = DeclaredRow::of(
        tables
            .declare_keyexpr("k/held")
            .expect("under the key expressions' bound")
            .handle,
    );
    let key_word = tables.entity_word(key).expect("a key's word");
    assert!(
        tables.release_closed(key, key_word).is_none(),
        "a key expression's row is no row the close keeps"
    );
    assert!(
        tables.release_closed(open, open_word).is_none(),
        "a standing row is no row the close kept"
    );
    assert!(
        matches!(tables.release_closed(row, word), Some(TakenRow::Token)),
        "what the close left calls nothing"
    );
    assert!(
        !tables.holds_row(row, None),
        "the row goes at its handle's undeclaration"
    );
    assert_eq!(tables.closed_entity_key_loan(word), None, "no key past it");
    assert!(
        tables.entity_of(open).is_some(),
        "CONTROL: the other row stands"
    );
}

/// A row the close keeps while a call of it runs keeps its callback until that call ended, which
/// the end of the call takes then, by where the row lies, the row left for its key; a handle let
/// go of meanwhile leaves the row to the call, whose end lets it go whole.
///
/// Turned red by a callback taken while its call runs ("a call of it runs"), one never taken
/// after ("its last call ended"), or a row the handle's undeclaration let go of under its call
/// ("the call keeps it").
#[cfg(feature = "carries-zenoh-session-rules")]
#[test]
fn a_row_closed_while_called_gives_its_callback_as_its_last_call_ends() {
    let mut tables = latched_tables();
    let kept = tables
        .declare_queryable(
            "q/kept",
            Locality::Any,
            false,
            KeyForm::default(),
            latched(5),
        )
        .unwrap();
    let row = DeclaredRow::of(kept.handle);
    let word = tables.entity_word(row).expect("a standing entity's word");
    let call = begun(&tables, kept.handle).unwrap();
    let at = call.place();
    let Some(Undone::Gone(gone)) = tables.undone(row, None, Going::Closed, false) else {
        panic!("the row stood");
    };
    assert!(gone.taken.is_none(), "a call of it runs");
    assert!(ended(call));
    let Some(TakenRow::Queryable(callback)) = tables.release_entity_over(at) else {
        panic!("its last call ended");
    };
    assert_eq!(callback.call(), 5, "the row's own callback");
    assert!(
        tables.closed_entity_key_loan(word).is_some(),
        "the key stays"
    );
    assert!(matches!(
        tables.release_closed(row, word),
        Some(TakenRow::Token)
    ));
    assert!(!tables.holds_row(row, None));

    let left = tables
        .declare_queryable(
            "q/left",
            Locality::Any,
            false,
            KeyForm::default(),
            latched(7),
        )
        .unwrap();
    let row = DeclaredRow::of(left.handle);
    let word = tables.entity_word(row).expect("a standing entity's word");
    let call = begun(&tables, left.handle).unwrap();
    let at = call.place();
    assert!(tables.undone(row, None, Going::Closed, false).is_some());
    assert!(
        tables.release_closed(row, word).is_none(),
        "a call of it runs"
    );
    assert!(tables.holds_row(row, None), "the call keeps it");
    assert!(ended(call));
    let Some(TakenRow::Queryable(callback)) = tables.release_entity_over(at) else {
        panic!("the end of its last call lets it go");
    };
    assert_eq!(
        callback.call(),
        7,
        "the row's own callback, never taken by the close"
    );
    assert!(!tables.holds_row(row, None), "the row went whole");
}

/// A row that went owing its retraction while a call of it ran hands its callback to that call's end,
/// whichever of the two ends first: the undeclaring caller waits for the call and not for the peer,
/// and the slot goes with the later of them. The CONTROL is the call running as the row goes.
///
/// Turned red by a callback taken under its call ("a call of it runs"), by one the debt keeps past
/// the call ("its last call ended"), by a wait for the peer ("nothing runs"), or by a slot let go of
/// with the first of the two pins given back.
#[cfg(feature = "told-rows")]
#[test]
fn a_row_owing_its_retraction_gives_its_callback_as_its_last_call_ends() {
    let (mut tables, rows) = told_queryables([5, 7]);
    for (row, number, peer_first) in [(rows[0], 5, false), (rows[1], 7, true)] {
        let owed = told::Owed::Retraction(row);
        let slots = tables.slots_of(DeclaredTable::Queryables).len();
        let call = tables.begin_entity(row).expect("a standing row's call");
        let at = call.place();
        let Some(Undone::Gone(gone)) = tables.undone(row, None, Going::Told, false) else {
            panic!("the row stood");
        };
        assert!(gone.taken.is_none(), "a call of it runs");
        assert!(tables.owed_retraction(row).is_some());
        if peer_first {
            tables.settle_owed(0, owed);
            assert!(tables.owed_retraction(row).is_none(), "the peer took it");
        }
        assert!(tables.holds_row(row, None), "CONTROL: the call keeps it");
        assert!(ended(call));
        let Some(TakenRow::Queryable(callback)) = tables.release_entity_over(at) else {
            panic!("its last call ended");
        };
        assert_eq!(callback.call(), number, "the row's own callback");
        assert!(!tables.holds_row(row, None), "nothing runs");
        if !peer_first {
            assert_eq!(
                tables.slots_of(DeclaredTable::Queryables).len(),
                slots,
                "held for the peer"
            );
            assert_eq!(
                tables.owed_retraction(row).map(|gone| gone.table),
                Some(DeclaredTable::Queryables),
                "of the kind its callback was"
            );
            tables.settle_owed(0, owed);
        }
        assert_eq!(tables.slots_of(DeclaredTable::Queryables).len(), slots - 1);
    }
}

/// The close's keep of a row for its key and the hold of its retraction part: the key is lent until
/// the handle lets the row go and not until the peer took the retraction, the handle gives back its
/// own hold alone, once, and the row leaves with the later of the two. The CONTROL is the row the
/// close kept, its key lent. Turned red by a debt's hold read as the close's ("held for the peer
/// alone"), or by a second letting go that gives back the debt's.
#[cfg(all(feature = "told-rows", feature = "carries-zenoh-session-rules"))]
#[test]
fn a_row_the_close_keeps_and_its_retraction_are_let_go_of_apart() {
    let (mut tables, rows) = told_queryables([5, 7]);
    for (row, peer_first) in [(rows[0], false), (rows[1], true)] {
        let owed = told::Owed::Retraction(row);
        let slots = tables.slots_of(DeclaredTable::Queryables).len();
        let word = tables.entity_word(row).expect("a standing entity's word");
        assert!(tables.undone(row, None, Going::Closed, false).is_some());
        assert!(tables.closed_entity_key_loan(word).is_some(), "CONTROL");
        assert!(tables.owed_retraction(row).is_some());
        if peer_first {
            tables.settle_owed(0, owed);
            assert!(tables.closed_entity_key_loan(word).is_some(), "lent still");
            assert!(tables.holds_row(row, Some(word)));
        }
        let _ = tables.release_closed(row, word);
        assert!(tables.closed_entity_key_loan(word).is_none());
        assert!(!tables.holds_row(row, Some(word)));
        if !peer_first {
            assert!(tables.release_closed(row, word).is_none());
            assert_eq!(
                tables.slots_of(DeclaredTable::Queryables).len(),
                slots,
                "held for the peer alone"
            );
            tables.settle_owed(0, owed);
        }
        assert_eq!(tables.slots_of(DeclaredTable::Queryables).len(), slots - 1);
    }
}

/// A querier's facts give back what every get of it asks, each field from its own bits, the
/// encoding's packed id beside them, and an encoding the word cannot hold is refused. Turned red
/// by a field `FilterFacts::query_into` reads from another's bits, by one `query_word` leaves
/// out, or by `query_word` keeping a packed id past `ENCODING_BITS`.
#[cfg(feature = "storage-profile")]
#[test]
fn a_queriers_facts_give_back_what_its_gets_ask() {
    use crate::query_mode::QueryTarget;
    use crate::query_parts::QueryAsk;

    let mut stated = QueryAsk::PLAIN;
    stated.parts.target = Some(QueryTarget::AllComplete);
    stated.parts.consolidation = Some(ConsolidationMode::Monotonic);
    stated.parts.anyke = true;
    stated.parts.qos = crate::sample::QosLevel::from_parts(
        crate::qos::Priority::RealTime,
        crate::qos::CongestionControl::Drop,
        true,
    );
    stated.allowed_destination = Locality::Remote;
    let word = FilterFacts::query_word(&stated, Some(9)).expect("a packed id the word holds");
    let facts = FilterFacts::of(0, word, 1_234);
    let mut asked = QueryAsk::PLAIN;
    facts.query_into(&mut asked);
    assert_eq!(asked.parts.target, Some(QueryTarget::AllComplete));
    assert_eq!(
        asked.parts.consolidation,
        Some(ConsolidationMode::Monotonic)
    );
    assert!(asked.parts.anyke);
    assert_eq!(asked.parts.qos, stated.parts.qos);
    assert_eq!(asked.allowed_destination, Locality::Remote);
    assert_eq!(asked.parts.timeout_ms, 1_234);
    assert_eq!(facts.encoding(), Some(9));

    // CONTROL: a querier that names nothing gives back nothing named, whatever its gets held.
    let mut plain = QueryAsk::PLAIN;
    plain.parts.target = None;
    plain.parts.consolidation = None;
    plain.parts.anyke = false;
    let facts = FilterFacts::of(
        0,
        FilterFacts::query_word(&plain, None).expect("no encoding"),
        7,
    );
    facts.query_into(&mut asked);
    assert_eq!(
        (
            asked.parts.target,
            asked.parts.consolidation,
            asked.parts.anyke
        ),
        (None, None, false)
    );
    assert_eq!(asked.parts.timeout_ms, 7);
    assert_eq!(facts.encoding(), None);
    assert_eq!(
        FilterFacts::query_word(&plain, Some(1 << FilterFacts::ENCODING_BITS)),
        None,
        "a packed id past the word's bits"
    );
}

/// One declaration looks for its key's declaration once, by the key, and for no row again: the
/// entity's row is written of what that find answered and the peers are told it by what the
/// declaration answers, as zenoh-pico finds a resource once on a declaration. A key declared for
/// the first time takes an id no declaration took before, and looks for none that holds it. Turned
/// red by a second look at a row the declaration holds, in its key's admission (`admit_key`) or in its
/// telling (`SessionTables::tell_keyexpr`), or by a search for a key whose text the key arena holds
/// for nothing.
#[test]
fn a_declaration_finds_the_declaration_of_its_key_once() {
    use crate::bounded::{KeyFound, KeyMaker};
    use crate::slot_map::finds;

    type Key = <Built as Storage>::Key;
    let mut tables = of_build::<Calls>();
    // Keys that are shared answer that nothing holds a new text, and no declaration is looked for
    // by it.
    let unheld = <<Built as Storage>::Keys as KeyMaker<Key>>::lookup(&tables.keys, "demo/once");
    let by_key = usize::from(!KeyFound::<Key>::held_by_none(&unheld));
    let mut finds_of = |entity| {
        let ask = Asked {
            key: "demo/once",
            stated: own_stated(own_key::OwnPrefix::Whole, None, false),
            links: None,
        };
        let (finds, made) = finds::of(|| declare_in(&mut tables, ask, entity));
        let made = made.expect("declared");
        (finds, made.made, made.entity.row)
    };
    let subscriber = |callback| Entity::Listener(ListenerAsk::subscriber(Locality::Any, callback));
    let (first, made, row) = finds_of(subscriber(1));
    assert!(made, "CONTROL: the first declares the key");
    assert_eq!(first, by_key, "the key, and no row for the id it takes");
    let held = [
        ("a subscriber", subscriber(2)),
        (
            "a queryable",
            Entity::Listener(ListenerAsk::queryable(Locality::Any, true, false, 3)),
        ),
        ("a token", Entity::Listener(ListenerAsk::token(()))),
        (
            "a liveliness subscriber",
            Entity::Listener(ListenerAsk::liveliness_subscriber(false, 4)),
        ),
        (
            "a publisher",
            Entity::Filter(filter_to(
                Locality::Any,
                None,
                false,
                own_key::Asking::Always,
            )),
        ),
    ];
    for (kind, entity) in held {
        let (finds, made, _) = finds_of(entity);
        assert!(!made, "CONTROL: {kind} holds the key declared");
        assert_eq!(finds, 1, "{kind}");
    }
    let (found, standing) = finds::of(|| tables.entity_of(row).is_some());
    assert!(standing);
    assert_ne!(found, 0, "CONTROL: a row found by its handle is counted");
}

/// Where the policy's keys are shared ones, an entity whose own declaration covers its whole key
/// takes the key that declaration keeps: its text is looked for once, by the declaration. One whose
/// declaration covers a part of it has a text of its own, looked for besides, and its row keeps the
/// whole of it. Turned red by an admission that searches for a text the declaration keeps, or by one
/// that takes the declaration's key whatever its text (`admit_key`).
#[test]
fn an_entity_takes_the_key_its_own_declaration_keeps() {
    use crate::bounded::{KeyFound, KeyMaker};
    use crate::slot_map::finds;

    type Key = <Built as Storage>::Key;
    let mut tables = of_build::<Calls>();
    let unheld = <<Built as Storage>::Keys as KeyMaker<Key>>::lookup(&tables.keys, "demo/none");
    // A policy whose keys are each their own text searches for none.
    let shared = usize::from(KeyFound::<Key>::held_by_none(&unheld));
    let mut searches_of = |key: &'static str, cut| {
        let ask = Asked {
            key,
            stated: own_stated(cut, None, false),
            links: None,
        };
        let entity = Entity::Listener(ListenerAsk::subscriber(Locality::Any, 1));
        let (searches, made) = finds::of_texts(|| declare_in(&mut tables, ask, entity));
        let row = made.expect("declared").entity.row;
        let row = tables.entity_row(row).expect("stands");
        assert_eq!(text(&row.key.key), key);
        searches
    };
    assert_eq!(searches_of("demo/whole", own_key::OwnPrefix::Whole), shared);
    assert_eq!(
        searches_of("demo/whole", own_key::OwnPrefix::Whole),
        shared,
        "of a key declared already"
    );
    assert_eq!(
        searches_of("demo/part/**", own_key::OwnPrefix::NonWild),
        2 * shared,
        "a text apart from its declaration's"
    );
}

/// A row's undeclaration looks for a row twice: the row going, its word's whole generation read
/// off it, then its key's declaration, whose hold it gives back. A word of another generation is
/// refused at the one look, and the row it does not name stands. Turned red by a second look at
/// the row going (`SessionTables::end_entity`, `SessionTables::end_filter`), at its key
/// (`SessionTables::let_go_of_keyexpr`), or by an undeclaration that reads no generation.
#[test]
fn an_undeclaration_finds_its_row_once_and_its_key_once() {
    use crate::slot_map::finds;

    let mut tables = of_build::<Calls>();
    let entities = [
        (
            "a subscriber",
            Entity::Listener(ListenerAsk::subscriber(Locality::Any, 1)),
        ),
        (
            "a queryable",
            Entity::Listener(ListenerAsk::queryable(Locality::Any, true, false, 2)),
        ),
        ("a token", Entity::Listener(ListenerAsk::token(()))),
        (
            "a publisher",
            Entity::Filter(filter_to(
                Locality::Any,
                None,
                false,
                own_key::Asking::Always,
            )),
        ),
    ];
    for (kind, entity) in entities {
        let ask = Asked {
            key: "demo/once",
            stated: own_stated(own_key::OwnPrefix::Whole, None, false),
            links: None,
        };
        let row = declare_in(&mut tables, ask, entity)
            .expect("declared")
            .entity
            .row;
        let word = tables.entity_word(row).expect("a standing row's word");
        let (looks, refused) =
            finds::of(|| tables.undone(row, Some(word + (1 << 32)), Going::Told, false));
        assert!(refused.is_none(), "{kind}: a word of another generation");
        assert_eq!(looks, 1, "{kind}: refused at its look");
        assert_eq!(tables.entity_word(row), Some(word), "{kind}: it stands");
        let (looks, gone) = finds::of(|| tables.undone(row, Some(word), Going::Told, false));
        let Some(Undone::Gone(gone)) = gone else {
            panic!("{kind} stood");
        };
        assert!(gone.key.is_some(), "CONTROL: {kind} held its key last");
        assert_eq!(looks, 2, "{kind}");
        assert_eq!(tables.entity_word(row), None, "{kind} went");
    }
}

/// An undeclaration asked to join its row's calls answers the latch of a row a call of which runs,
/// and none of a row no call of which runs, nor where it was asked for none. Turned red by a join
/// read after the row is retired, left out, or answered of a row that left its slot
/// (`SessionTables::end_entity`).
#[test]
fn an_undeclaration_joins_a_row_whose_call_runs() {
    // A row read in place lies apart from the tables, in the region.
    let rows = small_rows();
    let (mut tables, _) = placed::<Sinks>(&rows, 256);
    for (calling, joins) in [(true, true), (true, false), (false, true)] {
        let sub = tables
            .declare_subscriber("a/x", Locality::Any, KeyForm::default(), Counted::default())
            .unwrap();
        let row = DeclaredRow::of(sub.handle);
        let call = calling.then(|| tables.begin_entity(row).expect("a standing row's call"));
        let Some(Undone::Gone(gone)) = tables.undone(row, None, Going::Told, joins) else {
            panic!("the subscriber stood");
        };
        assert_eq!(gone.taken.is_none(), calling, "kept for its call");
        assert_eq!(gone.joined.is_some(), calling && joins);
        if let Some(call) = call {
            assert_eq!(
                ended(call),
                !joins,
                "a row joined is left for its undeclaration"
            );
            assert!(tables.release_entity(row).is_some(), "let go of at its end");
        }
    }
}

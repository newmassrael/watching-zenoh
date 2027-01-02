// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host against a scripted engine: an engine that records what is declared of it, hands the
//! test the callbacks it was given and lets the test say when a get's legs end. What the machine
//! decides is tested without an engine ([`super::super::state`]); what is tested here is what the
//! host does with it: the entities and the order they are declared and retracted in, the get each
//! trigger issues, what ends a get, and what a teardown stops.

use std::convert::Infallible;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Barrier, Condvar, Mutex, Weak};
use std::time::Duration;

use wz_capi_port::cancellation::TokenRef;
use wz_capi_port::column::{Column, Entry};
use wz_capi_port::{
    BatchStep, Comers, EntityRow, FanoutError, FilterId, FilterPlane, FilteredPut, FilteredWrite,
    GetOutcome, LegLeft, LegsLeft, ListenerAsk, LivelinessSink, MatchId, MatchingSink, NextNode,
    Refusal, ReplyCallback, SessionApi, SubId, SubscriberSink, Tick, TickerId, WireKey,
};
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::declare_form::{InterestAsk, RetractionKey};
use wz_session_core::link::RxBytes;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::{PlainPutParams, PublishOptions};
use wz_session_core::query_parts::QueryAsk;
use wz_session_core::reply::{InboundReply, InboundReplyBody};
use wz_session_core::reply_sink::{LostBefore, ReplyRef};
use wz_session_core::row_callback::EntityCallback;
use wz_session_core::sample::{EntityGlobalId, Sample, SourceInfo, TimestampHint};
use wz_session_core::serde_codec::z_serialize;
use wz_session_core::session_tables::{KeyLoan, KEY_LOAN_WORDS};
use wz_session_core::session_zid::SessionZid;

use super::super::state::hold_back_bytes;
use crate::advanced_cache::records::tests::bytes_of_records;
use crate::advanced_contract::AdvancedContract;

#[cfg(any(
    feature = "periodic-jobs-per-source",
    not(feature = "periodic-jobs-at-declare")
))]
use super::super::options::PeriodicJobs;
use super::super::options::{
    AdvancedSubscriberOptions, EntityForm, HistoryConfig, Kept, RecoveryConfig, SubscriberDetection,
};
use super::super::state::{Delivery, Miss, MissHandlers, OnSample, State};
use super::{
    Callbacks, Declarer, EngineSubscriber, EntityRole, HostError, LentCore, Literal, SubscriberCore,
};
use crate::test_alloc::allocations;
use wz_capi_port::lodge::{Lodging, Strong};

/// The zid the scripted session has, as the port hands it: padded to 16 bytes.
pub(crate) const ZID: [u8; 4] = [0xAB, 0xCD, 0xEF, 0x01];

/// Whom a reply named as its responder: a zid and an entity id, or no one.
#[cfg(feature = "publisher-host")]
pub(crate) type Replier = Option<(Vec<u8>, u32)>;

/// What a subscription's sink mints.
type SampleFn = Box<dyn FnMut(&wz_session_core::sink::SampleRef<'_>) + Send>;
/// A liveliness subscription's callback as a test calls it.
type TokenFn = Box<dyn FnMut(LivelinessSample<'_>) + Send>;

/// A subscriber with what its callbacks collected: the payloads delivered and the sizes of the
/// holes reported.
type Recorded<E = Arc<wz_capi_port::PortEngine>> = (
    EngineSubscriber<E>,
    Arc<Mutex<Vec<u8>>>,
    Arc<Mutex<Vec<u32>>>,
);

/// One subscription the engine declared: its id, its keyexpr, its key on the wire and its sink.
type SubscriptionRecord = (SubId, String, WireKey, Arc<RowSink>, Box<KeyLoan>);

/// A subscription's sink as the script calls it: while its row stands, as an engine hands a sample
/// to the rows a key reaches, and never once the row is retracted, whose column, and the
/// subscriber's part the sink reads, may be let go of then (`undeclare_entity`).
struct RowSink {
    sink: SubscriberSink,
    stands: core::sync::atomic::AtomicBool,
}

/// One liveliness subscription the engine declared: its id, its keyexpr, whether it asked for the
/// tokens already alive, and its sink.
type LivelinessRecord = (SubId, String, bool, Arc<LivelinessSink>, Box<KeyLoan>);

/// The loan of `key`, the text a record of the script keeps in a buffer of its own, named whole.
fn lent_whole(key: &str) -> Box<KeyLoan> {
    let loan = Box::new(KeyLoan::zero());
    // SAFETY: the loan is new, lent to no one; the record keeps the text in a buffer of its own,
    // which stays where it is when the records move and goes with it, beside the loan.
    unsafe { loan.lend(key, None) };
    loan
}

/// One get the engine was asked: where, with what parameters, and its legs, each holding a share
/// of the get's one callback, as an engine whose legs are queries of their own counts them; the
/// owner it was asked for, which a cancellation of the owner's gets finds it by, and its callback,
/// which goes with the last share.
struct GetRecord {
    keyexpr: String,
    /// The parameters as the get sends them, the reply-keyexpr-any flag included.
    parameters: String,
    /// The parameters the host stated, which the flag rides beside rather than in.
    #[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
    stated: String,
    #[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
    destination: Locality,
    /// The node the get was addressed to and where it was asked.
    addressed: (Option<SessionZid>, Locality),
    legs: Vec<Arc<Mutex<Option<Arc<GetCallback>>>>>,
    owner: Option<wz_capi_port::GetsOwner>,
    /// The instant of the script's clock the get is over at, and how long it waits on its last
    /// answer, as an engine keeps a column's.
    over_by: u64,
    waits_ms: u64,
    callback: Weak<GetCallback>,
    /// Hangs up once the callback was let go of.
    over: Arc<Mutex<mpsc::Receiver<Infallible>>>,
}

/// The one callback of a get: let go of in its fields' order, the callback, whose drop is the get's
/// end, then the column that owns the get, then the end of a line nothing is sent on, whose hanging
/// up tells a waiting cancellation that the callback is gone.
struct GetCallback {
    callback: ReplyCallback,
    _column: Option<Arc<ScriptColumn>>,
    _line: mpsc::Sender<Infallible>,
}

impl Deref for GetCallback {
    type Target = ReplyCallback;

    fn deref(&self) -> &ReplyCallback {
        &self.callback
    }
}

/// An engine that records and hands over.
#[derive(Default)]
pub(crate) struct Script {
    next: AtomicU64,
    now: AtomicU64,
    closed: AtomicBool,
    /// Whether the engine runs periodic jobs.
    pub(crate) no_tickers: AtomicBool,
    /// Whether the engine refuses every liveliness token, as one with no row left for one does.
    pub(crate) tokens_refused: AtomicBool,
    /// Whether the session has handed out every declaration id, so a subscription is refused.
    ids_spent: AtomicBool,
    /// How many legs a get is issued as.
    legs: Mutex<usize>,
    /// Whether the engine refuses every get, as one whose table of them is full does.
    gets_refused: AtomicBool,
    /// How many gets at once the engine has rows for, or none for as many as are asked.
    get_rows: Mutex<Option<usize>>,
    /// Whether the engine tells its columns of room for a get it refused them.
    tells_room: AtomicBool,
    /// Whether no link takes a get, as one that ended does not.
    unsent: AtomicBool,
    /// Whether the session reaches no node, whose gets have no leg, and tells its columns once it
    /// does.
    lone: AtomicBool,
    /// How many more questions of the subscriber's of its nodes and gets the engine is asked before
    /// a `lone` session comes to its first node, of its opening; zero for a script that reaches none
    /// so.
    comes_in: AtomicU32,
    /// The nodes the session came to reach past the first, which it reaches while not `lone`.
    came: AtomicU32,
    /// The instant a column that waits for a node asked last to be told by.
    told_by: AtomicU64,
    /// How long an answer of the engine says nothing before it is taken for silent, zero where none
    /// is, and the first instant a column asked to be told by, zero for none.
    silence: AtomicU32,
    tells_by: AtomicU64,
    /// Whether the session's opening stands, and the nodes its links came to, each with the count it
    /// came as and its name where the script tells one.
    opens: AtomicBool,
    opening: Mutex<Vec<(u32, Option<SessionZid>)>>,
    /// The nodes that came once it was over, so.
    after_opening: Mutex<Vec<(u32, Option<SessionZid>)>>,
    /// The nodes that lie behind another, which a get addressed to one alone does not reach.
    behind: Mutex<Vec<SessionZid>>,
    /// Whether a peer of the session is still telling what it declares.
    telling: AtomicBool,
    /// The keys a token stands on, as the subscriber asks of them.
    standing: Mutex<Vec<String>>,
    /// Whether the node of an answer has one cache alone to answer with, and of whom and on what key that was
    /// asked.
    one_cache: AtomicBool,
    caches_asked: Mutex<Vec<(Vec<u8>, String)>>,
    /// The nodes that gave all of their answer to each get that is out.
    answered: Mutex<Vec<SessionZid>>,
    /// The nodes a get that is out waits for.
    owing: Mutex<Vec<SessionZid>>,
    /// Whether each cancellation of an owner's gets was asked to wait, in order.
    cancels: Mutex<Vec<bool>>,
    /// What was declared and retracted, in order.
    events: Mutex<Vec<String>>,
    subscriptions: Mutex<Vec<SubscriptionRecord>>,
    liveliness: Mutex<Vec<LivelinessRecord>>,
    /// The ids of the tokens declared, which a retraction is told apart by.
    tokens: Mutex<Vec<SubId>>,
    /// The id and the keyexpr of each queryable declared.
    #[cfg(feature = "publisher-host")]
    queryables: Mutex<Vec<(SubId, String)>>,
    /// The id and the callback of each queryable declared, which [`Self::ask`] calls.
    #[cfg(feature = "publisher-host")]
    query_sinks: Mutex<Vec<(SubId, Arc<wz_capi_port::QueryableSink>)>>,
    /// Whom each reply of a queryable named as its responder, in the order they were written.
    #[cfg(feature = "publisher-host")]
    repliers: Mutex<Vec<Replier>>,
    gets: Mutex<Vec<GetRecord>>,
    /// A count of losses, and what it read as each get was asked: a program's own queryable, which an
    /// engine asks within the call, reads it there.
    counted: Mutex<Option<(Arc<AtomicU64>, Vec<u64>)>>,
    tickers: Mutex<Vec<(TickerId, u64, Tick)>>,
    /// A pause the next reader of the clock meets twice, set by a test that acts between the two.
    pause_now: Mutex<Option<Arc<Barrier>>>,
    /// The columns attached, by the row's word: walked under the column's own lock, as an engine
    /// walks them.
    columns: Mutex<Vec<(u64, Arc<ScriptColumn>)>>,
    /// Told as a column leaves `columns`.
    column_gone: Condvar,
    /// The columns' places whose walks a thread makes now, by that thread, read
    /// apart from `columns`, whose entry the row's retraction takes out while a walk holds it.
    walking: Mutex<Vec<(usize, std::thread::ThreadId)>>,
    /// The jobs stopped, which run no more.
    stopped: Mutex<Vec<TickerId>>,
    /// The holds of the columns that own the jobs started, by job.
    job_holds: Mutex<Vec<(TickerId, Arc<ScriptColumn>)>>,
    /// How many events were recorded each time the engine's let-goes were joined
    /// ([`wz_capi_port::SessionApi::join_let_gos`]), in order.
    let_gos_joined: Mutex<Vec<usize>>,
    /// Whether the engine tells its faces, and the watch it was handed.
    #[cfg(feature = "link-history-gate")]
    tells_faces: AtomicBool,
    #[cfg(feature = "link-history-gate")]
    faces: Mutex<Option<wz_session_core::face::FaceRowSink>>,
    /// The peers the session holds, which [`SessionApi::next_peer`] lists.
    #[cfg(feature = "link-history-gate")]
    peers: Mutex<Vec<SessionZid>>,
    /// Those of them that are routers.
    #[cfg(feature = "link-history-gate")]
    routers: Mutex<Vec<SessionZid>>,
    /// A node a link comes to as the faces are watched, told no earlier than the test tells it.
    #[cfg(feature = "link-history-gate")]
    comes_at_watch: Mutex<Option<SessionZid>>,
}

/// A column the script holds: the machine, the lock its walks are made under, its turn, and the
/// thread that holds it.
struct ScriptColumn {
    column: Column,
    lock: Mutex<()>,
    holder: Mutex<Option<std::thread::ThreadId>>,
    /// The script's hold of the column's place, let go of as the last count of the column goes.
    _hold: wz_capi_port::column::ColumnHold,
}

impl ScriptColumn {
    /// Whether the calling thread walks this column now.
    fn held_here(&self) -> bool {
        *self.holder.lock().unwrap() == Some(std::thread::current().id())
    }
}

/// The node of the one byte `zid`, as a leg names it.
fn named(zid: u8) -> Option<SessionZid> {
    SessionZid::new(&[zid]).ok()
}

impl Script {
    /// The link that came up last, by the count of its nodes.
    fn last_link(&self) -> u32 {
        self.came.load(Ordering::SeqCst) + 1
    }

    pub(crate) fn new(legs: usize) -> Arc<Self> {
        let script = Self::default();
        *script.legs.lock().unwrap() = legs;
        // Room for the walks of every column at once, so a walk takes no memory of the script's.
        script.walking.lock().unwrap().reserve(8);
        script.next.store(100, Ordering::SeqCst);
        Arc::new(script)
    }

    /// Ask the queryable declared at `at` a query on `keyexpr`, whose callback answers within this
    /// call: its id, and whom each reply named as its responder.
    #[cfg(feature = "publisher-host")]
    pub(crate) fn ask(&self, at: usize, keyexpr: &str) -> (SubId, Vec<Replier>) {
        let (id, sink) = self.query_sinks.lock().unwrap()[at].clone();
        let query = wz_session_core::query_sink::QueryRef::new(
            0,
            keyexpr,
            wz_session_core::sample::QosLevel::DEFAULT,
        );
        let row = wz_capi_port::QueryRow {
            generation: 1,
            rid: 0,
        };
        sink.call(&query, row, id);
        (id, core::mem::take(&mut *self.repliers.lock().unwrap()))
    }

    /// The subscriber asks the engine of its nodes, or a get: its first node comes before the answer
    /// where that is when it does ([`Self::comes_in`]).
    fn is_asked(&self) {
        let left = (self.comes_in).try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
            left.checked_sub(1)
        });
        if left == Ok(1) {
            let first = SessionZid::new(&[0x0B]).unwrap();
            self.opening.lock().unwrap().push((1, Some(first)));
            self.lone.store(false, Ordering::SeqCst);
        }
    }

    /// The next id the script hands out, for every kind it records.
    fn take_id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::SeqCst)
    }

    fn event(&self, what: impl Into<String>) {
        self.events.lock().unwrap().push(what.into());
    }

    pub(crate) fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }

    /// The `n`th subscription's callback, called as an engine calls it: a side subscription's is
    /// walked through the column its route names, as an engine walks it, and a sample for a row
    /// retracted since is handed nothing, as an engine finds no row for it.
    fn callback(self: &Arc<Self>, n: usize) -> SampleFn {
        let row = Arc::clone(&self.subscriptions.lock().unwrap()[n].3);
        let script = Arc::clone(self);
        Box::new(move |sample: &wz_session_core::sink::SampleRef<'_>| {
            if !row.stands.load(Ordering::SeqCst) {
                return;
            }
            match row.sink.column_route() {
                Some(route) => script.walk_column(route.row, Entry::Side(route.side, sample)),
                None => row.sink.call(sample),
            }
        })
    }

    /// The `n`th liveliness subscription's callback, called as an engine calls it, a side
    /// subscription's walked through its column as [`Self::callback`] walks one.
    fn token_callback(self: &Arc<Self>, n: usize) -> TokenFn {
        let sink = Arc::clone(&self.liveliness.lock().unwrap()[n].3);
        let script = Arc::clone(self);
        Box::new(
            move |sample: LivelinessSample<'_>| match sink.column_route() {
                Some(row) => script.walk_column(row, Entry::Token(&sample, false)),
                None => sink.call(sample),
            },
        )
    }

    /// The column whose place is `owner`, if one stands: what an owned get or job holds.
    fn column_at(&self, owner: Option<usize>) -> Option<Arc<ScriptColumn>> {
        let owner = owner?;
        self.columns
            .lock()
            .unwrap()
            .iter()
            .find(|(_, column)| column.column.at() as usize == owner)
            .map(|(_, column)| Arc::clone(column))
    }

    fn get_count(&self) -> usize {
        self.gets.lock().unwrap().len()
    }

    /// Run the `n`th job started once, as an engine runs it: moved out of the table for the run,
    /// with the table unlocked, and back after it. Whether it goes on.
    pub(crate) fn tick(&self, n: usize) -> bool {
        // A stopped job runs no more, as an engine's.
        let stopped = self.tickers.lock().unwrap()[n].0;
        if self.stopped.lock().unwrap().contains(&stopped) {
            return false;
        }
        let (id, period, tick) = self.tickers.lock().unwrap().remove(n);
        let goes_on = tick.call();
        self.tickers.lock().unwrap().insert(n, (id, period, tick));
        goes_on
    }

    /// Feed a reply to leg `leg` of get `get`, if it is still there. The call holds a share of the
    /// callback and no lock of the script's, as an engine's call does: a cancel made during it
    /// takes the leg, and the callback goes with the last share, as the call ends.
    fn reply(&self, get: usize, leg: usize, reply: &InboundReply) {
        let slot = Arc::clone(&self.gets.lock().unwrap()[get].legs[leg]);
        let callback = slot.lock().unwrap().clone();
        if let Some(callback) = callback {
            let mut gets = self.gets.lock().unwrap();
            gets[get].over_by = self.now.load(Ordering::SeqCst) + gets[get].waits_ms;
            drop(gets);
            callback.call(&reply.record());
        }
    }

    /// [`Self::reply`], where a message of the node was lost since the reply before (`after_loss`).
    fn reply_after(&self, get: usize, reply: &InboundReply, after_loss: bool) {
        let after_loss = if after_loss {
            LostBefore::OfAny
        } else {
            LostBefore::Nothing
        };
        self.reply_past(get, reply, after_loss);
    }

    /// [`Self::reply`], after what was lost that `after_loss` says.
    fn reply_past(&self, get: usize, reply: &InboundReply, after_loss: LostBefore) {
        let callback = self.calling(get, 0);
        callback.call(&ReplyRef {
            after_loss,
            ..reply.record()
        });
    }

    /// End leg `leg` of get `get`: the engine drops its callback.
    fn end_leg(&self, get: usize, leg: usize) {
        let slot = Arc::clone(&self.gets.lock().unwrap()[get].legs[leg]);
        let callback = slot.lock().unwrap().take();
        drop(callback);
    }

    /// End leg `leg` of get `get`, its last, as its Final does.
    fn answer_leg(&self, get: usize, leg: usize) {
        self.calling(get, leg).note_end(GetOutcome::Answered);
        self.end_leg(get, leg);
    }

    /// End leg `leg` of get `get`, its last, as its link's end does.
    fn cut_leg(&self, get: usize, leg: usize) {
        self.calling(get, leg).note_end(GetOutcome::CUT);
        self.end_leg(get, leg);
    }

    /// End leg `leg` of get `get`, its last, as its Final does after a message of the node was lost.
    fn hole_leg(&self, get: usize, leg: usize) {
        self.calling(get, leg).note_end(GetOutcome::HOLED);
        self.end_leg(get, leg);
    }

    /// End leg `leg` of get `get`, its last, as `end` says and with the legs `left`, as an engine that
    /// keeps them does.
    fn end_with(&self, get: usize, leg: usize, end: GetOutcome, left: &[LegLeft]) {
        let callback = self.calling(get, leg);
        callback.note_end(end);
        let mut left = left.iter().copied();
        callback.tell_end(LegsLeft::new(&mut || left.next()));
        drop(callback);
        self.end_leg(get, leg);
    }

    /// End leg `leg` of get `get`, its last, as the nodes of the one byte `zids` have it end whose links
    /// had no room for it, once those have some: none of them where its link refused it for more.
    fn leave_unasked(&self, get: usize, leg: usize, zids: &[u8]) {
        let left: Vec<_> = zids
            .iter()
            .map(|zid| LegLeft::Unasked(named(*zid)))
            .collect();
        self.end_with(get, leg, GetOutcome::UNASKED, &left);
    }

    /// End leg `leg` of get `get`, its last, as the get's time running out does.
    fn time_out_leg(&self, get: usize, leg: usize) {
        self.calling(get, leg).note_end(GetOutcome::TIMED_OUT);
        self.end_leg(get, leg);
    }

    /// The clock comes to `now`, and the engine ends each get whose time that is.
    fn time_comes(&self, now: u64) {
        self.now.store(now, Ordering::SeqCst);
        for get in self.gets_out().collect::<Vec<_>>() {
            if self.gets.lock().unwrap()[get].over_by <= now {
                self.time_out_leg(get, 0);
            }
        }
    }

    /// The node of the one byte `zid` comes by a new link once the session's opening is over.
    fn node_comes(&self, zid: u8) {
        let count = self.came.fetch_add(1, Ordering::SeqCst) + 2;
        let node = SessionZid::new(&[zid]).unwrap();
        self.after_opening.lock().unwrap().push((count, Some(node)));
    }

    /// The key of each get asked past the first `from`, and the node it is addressed to.
    fn asked_of(&self, from: usize) -> Vec<(String, Option<SessionZid>)> {
        let gets = self.gets.lock().unwrap();
        gets.iter()
            .skip(from)
            .map(|get| (get.keyexpr.clone(), get.addressed.0))
            .collect()
    }

    /// A share of the callback of leg `leg` of get `get`, as a call of it that runs holds one.
    fn calling(&self, get: usize, leg: usize) -> Arc<GetCallback> {
        let slot = Arc::clone(&self.gets.lock().unwrap()[get].legs[leg]);
        let callback = slot.lock().unwrap().clone();
        callback.expect("the leg stands")
    }

    /// Whether get `get` is over: its callback was let go of, which ended it.
    fn get_over(&self, get: usize) -> bool {
        self.gets.lock().unwrap()[get].callback.strong_count() == 0
    }

    /// The gets still out, in the order they were asked.
    fn gets_out(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.get_count()).filter(|&get| !self.get_over(get))
    }

    /// Whether every get asked is over.
    fn gets_over(&self) -> bool {
        (0..self.get_count()).all(|get| self.get_over(get))
    }
}

impl wz_capi_port::KeyHolds for Script {
    // The script declares no key (`acquire_keyexpr` above), so no hold reaches here.
    fn release_keyexpr(
        &self,
        _row: wz_session_core::session_tables::KeyexprHandle,
    ) -> wz_capi_port::Retraction {
        wz_capi_port::Retraction::Retracted
    }

    // The script declares no key, so no row is its.
    fn declared_prefix(
        &self,
        _row: wz_session_core::session_tables::KeyexprHandle,
        _key: &str,
    ) -> Option<(wz_session_core::wire_id::ExprId, usize)> {
        None
    }
}

impl wz_capi_port::Tickers for Script {
    fn start_ticker(&self, period_ms: u64, tick: Tick) -> Result<TickerId, Refusal> {
        if self.no_tickers.load(Ordering::SeqCst) {
            return Err(Refusal::NotBuilt);
        }
        let id = self.take_id();
        self.event(format!("start ticker {period_ms}"));
        // A job a column owns holds the column until it is stopped, as an engine holds it.
        if let Some(column) = self.column_at(tick.owner().map(|owner| owner as usize)) {
            self.job_holds.lock().unwrap().push((id, column));
        }
        self.tickers.lock().unwrap().push((id, period_ms, tick));
        Ok(id)
    }
    fn stop_ticker(&self, id: TickerId) {
        self.event("stop ticker");
        self.stopped.lock().unwrap().push(id);
        // The job runs no more, so its hold of the column goes, after the script's lock.
        let hold = {
            let mut holds = self.job_holds.lock().unwrap();
            holds
                .iter()
                .position(|(job, _)| *job == id)
                .map(|at| holds.swap_remove(at))
        };
        drop(hold);
    }
}

// The script calls the subscriber from the test's own frames, which no wait of it waits under.
impl wz_capi_port::EngineDeliveries for Script {
    fn delivers_here(&self) -> bool {
        false
    }
}

impl wz_capi_port::SessionApi for Script {
    type Callbacks = wz_capi_port::PortCallbacks;

    fn declare_entity_on_wire(
        &self,
        keyexpr: &str,
        wire: WireKey,
        _retraction: Option<RetractionKey>,
        order: ListenerAsk<wz_capi_port::OrderCallback>,
    ) -> Result<wz_capi_port::Declared<EntityRow>, Refusal> {
        let history = order.history();
        #[cfg(feature = "publisher-host")]
        let complete = order.complete();
        match order.into_callback() {
            EntityCallback::Samples(sink) => {
                if self.ids_spent.load(Ordering::SeqCst) {
                    return Err(Refusal::NoEntityId);
                }
                let id = self.next_entity_id().ok_or(Refusal::NoEntityId)?;
                self.event(format!("declare subscriber {keyexpr}"));
                // The script's record keeps the text in a buffer of its own, which stays where it
                // is when the records move.
                let key = keyexpr.to_owned();
                let loan = lent_whole(&key);
                self.subscriptions.lock().unwrap().push((
                    id,
                    key,
                    wire,
                    Arc::new(RowSink {
                        sink,
                        stands: core::sync::atomic::AtomicBool::new(true),
                    }),
                    loan,
                ));
                Ok(wz_capi_port::Declared { id }.by_id())
            }
            EntityCallback::Token(()) => {
                if self.tokens_refused.load(Ordering::SeqCst) {
                    return Err(Refusal::TableFull);
                }
                let id = self.next_entity_id().ok_or(Refusal::NoEntityId)?;
                self.event(format!("declare token {keyexpr}"));
                self.tokens.lock().unwrap().push(id);
                Ok(wz_capi_port::Declared {
                    id: EntityRow::by_id(id),
                })
            }
            EntityCallback::Tokens(sink) => {
                let id = self.next_entity_id().ok_or(Refusal::NoEntityId)?;
                self.event(format!("declare liveliness {keyexpr}"));
                let key = keyexpr.to_owned();
                let loan = lent_whole(&key);
                self.liveliness
                    .lock()
                    .unwrap()
                    .push((id, key, history, Arc::new(sink), loan));
                Ok(wz_capi_port::Declared { id }.by_id())
            }
            #[cfg(feature = "publisher-host")]
            EntityCallback::Queries(sink) => {
                let id = self.next_entity_id().ok_or(Refusal::NoEntityId)?;
                self.event(format!(
                    "declare queryable {keyexpr} (history {history}, complete {complete})"
                ));
                self.queryables
                    .lock()
                    .unwrap()
                    .push((id, keyexpr.to_owned()));
                self.query_sinks.lock().unwrap().push((id, Arc::new(sink)));
                Ok(wz_capi_port::Declared {
                    id: EntityRow::by_id(id),
                })
            }
            // The script hosts no queryable here; another crate of the build may have added the kind.
            #[cfg(not(feature = "publisher-host"))]
            EntityCallback::Queries(_) => Err(Refusal::NotBuilt),
        }
    }

    #[cfg(feature = "publisher-host")]
    fn reply_query(
        &self,
        _row: wz_capi_port::QueryRow,
        _query_key: &str,
        _answer: &wz_session_core::query_sink::QueryAnswer<'_>,
        from: wz_session_core::query_sink::ReplyFrom<'_>,
    ) -> Result<(), wz_session_core::query_sink::ReplyError> {
        self.repliers
            .lock()
            .unwrap()
            .push(from.responder.map(|(zid, eid)| (zid.to_vec(), eid)));
        Ok(())
    }

    fn declare_matching_listener(
        &self,
        _plane: FilterPlane,
        _keyexpr: &str,
        _sink: MatchingSink,
        _count_local: bool,
    ) -> Result<MatchId, Refusal> {
        Ok(0)
    }

    fn declare_filter_matching_listener(
        &self,
        _filter: FilterId,
        _sink: MatchingSink,
    ) -> Result<EntityRow, Refusal> {
        Ok(EntityRow::of_matching(0))
    }

    fn undeclare_matching_listener(&self, _id: MatchId) {}

    fn declare_write_filter(
        &self,
        _plane: FilterPlane,
        _keyexpr: &str,
        _wire: &WireKey,
        _ask: Option<InterestAsk<'_>>,
        _destination: Locality,
        _schema: Option<&[u8]>,
    ) -> Result<wz_capi_port::Declared<FilterId>, Refusal> {
        // The script keeps no write filter's key.
        Ok(wz_capi_port::Declared { id: 0 })
    }

    // The script keeps no write filter's words nor its schema.
    fn filter_key_loan(
        &self,
        _id: FilterId,
    ) -> Option<core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>> {
        None
    }

    fn filter_schema(&self, _id: FilterId) -> Option<wz_capi_port::BytesView> {
        None
    }

    fn write_filter_active(&self, _id: FilterId) -> bool {
        false
    }

    fn write_filter_holds_back(&self, _id: FilterId) -> bool {
        false
    }

    fn undeclare_write_filter(&self, _id: FilterId) {}
    fn keep_write_filter_plain(
        &self,
        _filter: FilterId,
        _plain: Option<(
            wz_session_core::publish_options::QosLevels,
            wz_session_core::session_tables::KeyexprRef,
        )>,
    ) {
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn next_entity_id(&self) -> Option<u32> {
        u32::try_from(self.take_id()).ok()
    }

    // The script ends every row it is asked to: none of its sessions closes.
    fn undeclare_entity(&self, row: EntityRow) -> wz_capi_port::Retraction {
        // The row goes first: no sample reaches a subscription's sink from here on, as an engine
        // finds no row for it, so nothing reads the part its column lets go of below.
        if let Some(record) = self
            .subscriptions
            .lock()
            .unwrap()
            .iter()
            .find(|s| Some(s.0) == row.as_id())
        {
            record.3.stands.store(false, Ordering::SeqCst);
        }
        // A subscription's column goes with its row, its place let go of once no walk holds it;
        // dropped after the table's lock.
        let column = {
            let mut columns = self.columns.lock().unwrap();
            columns
                .iter()
                .position(|(bits, _)| *bits == row.bits())
                .map(|at| columns.swap_remove(at))
        };
        self.column_gone.notify_all();
        drop(column);
        let id = row.as_id();
        let token = self.tokens.lock().unwrap().iter().any(|t| Some(*t) == id);
        if token {
            self.event("retract token");
            return wz_capi_port::Retraction::Retracted;
        }
        let known = self
            .subscriptions
            .lock()
            .unwrap()
            .iter()
            .find(|s| Some(s.0) == id)
            .map(|s| s.1.clone())
            .or_else(|| {
                self.liveliness
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|s| Some(s.0) == id)
                    .map(|s| s.1.clone())
            });
        #[cfg(feature = "publisher-host")]
        let known = known.or_else(|| {
            self.queryables
                .lock()
                .unwrap()
                .iter()
                .find(|q| Some(q.0) == id)
                .map(|q| q.1.clone())
        });
        self.event(format!("retract {}", known.unwrap_or_default()));
        wz_capi_port::Retraction::Retracted
    }

    fn entity_key_loan(
        &self,
        row: EntityRow,
    ) -> Option<core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>> {
        let id = row.as_id()?;
        let found = self
            .subscriptions
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.0 == id)
            .map(|s| s.4.words());
        found.or_else(|| {
            self.liveliness
                .lock()
                .unwrap()
                .iter()
                .find(|s| s.0 == id)
                .map(|s| s.4.words())
        })
    }

    fn join_let_gos(&self) {
        let recorded = self.events.lock().unwrap().len();
        self.let_gos_joined.lock().unwrap().push(recorded);
    }

    fn publish_on_wire_all(
        &self,
        keyexpr: &str,
        _wire: &WireKey,
        payload: &[u8],
        _opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        self.event(format!("publish {keyexpr} {payload:?}"));
        Ok(0)
    }

    fn put_plain_filtered(
        &self,
        _filter: FilterId,
        _payload: &[u8],
        _params: &PlainPutParams,
    ) -> FilteredPut {
        FilteredPut::NotPlain
    }

    fn publish_filtered(
        &self,
        _filter: FilterId,
        _payload: &[u8],
        _write: FilteredWrite<'_>,
    ) -> FilteredPut {
        // The script keeps no write filter's key, and sends nothing, as its general publish does,
        // which a bare write goes where it is not plain.
        FilteredPut::Sent(Ok(0))
    }

    fn batch_all(&self, _step: BatchStep) -> usize {
        0
    }

    fn issue_get(
        &self,
        order: &wz_capi_port::GetOrder<'_>,
        _token: Option<TokenRef>,
        callback: ReplyCallback,
    ) -> Result<usize, Refusal> {
        self.is_asked();
        if let Some((count, read)) = self.counted.lock().unwrap().as_mut() {
            read.push(count.load(Ordering::SeqCst));
        }
        // The script asks queries alone, as the subscriber does.
        let wz_capi_port::GetOf::Query(query) = &order.of else {
            return Err(Refusal::NotBuilt);
        };
        let rows = *self.get_rows.lock().unwrap();
        if self.gets_refused.load(Ordering::SeqCst)
            || rows.is_some_and(|rows| self.gets_out().count() >= rows)
        {
            return Err(Refusal::TableFull);
        }
        if self.unsent.load(Ordering::SeqCst) {
            return Err(Refusal::Unavailable);
        }
        let keyexpr = order.keyexpr;
        let owner = query.owner;
        // A get a column owns holds the column until its callback is let go of, after its end, as
        // an engine holds it.
        let column = self.column_at(callback.owned_context().map(|at| at as usize));
        if let Some(column) = column.as_ref() {
            let came = self.came.load(Ordering::SeqCst);
            (column._hold).note_nodes_asked(came + u32::from(!self.lone.load(Ordering::SeqCst)));
        }
        // The get's callback goes with its last share: a get of no leg is over as this returns.
        let (line, over) = mpsc::channel();
        let callback = Arc::new(GetCallback {
            callback,
            _column: column,
            _line: line,
        });
        let kept = Arc::downgrade(&callback);
        let mut legs = Vec::new();
        let behind =
            (query.target_peer).is_some_and(|peer| self.behind.lock().unwrap().contains(&peer));
        let reached = if behind || self.lone.load(Ordering::SeqCst) {
            0
        } else {
            *self.legs.lock().unwrap()
        };
        for _ in 0..reached {
            legs.push(Arc::new(Mutex::new(Some(Arc::clone(&callback)))));
        }
        let count = legs.len();
        self.event(format!("get {keyexpr}"));
        self.gets.lock().unwrap().push(GetRecord {
            keyexpr: keyexpr.to_owned(),
            parameters: String::from_utf8(
                query
                    .parts
                    .sent_parameters()
                    .unwrap_or_default()
                    .into_owned(),
            )
            .expect("parameters are text"),
            #[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
            stated: String::from_utf8(query.parts.parameters.to_vec())
                .expect("parameters are text"),
            #[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
            destination: query.allowed_destination,
            addressed: (query.target_peer, query.allowed_destination),
            legs,
            owner,
            over_by: self.now.load(Ordering::SeqCst) + u64::from(query.parts.timeout_ms),
            waits_ms: u64::from(query.parts.timeout_ms),
            callback: kept,
            over: Arc::new(Mutex::new(over)),
        });
        Ok(count)
    }

    fn tells_get_room(&self) -> bool {
        self.tells_room.load(Ordering::SeqCst)
    }

    fn awaits_node(&self) -> bool {
        self.is_asked();
        self.lone.load(Ordering::SeqCst)
    }

    fn nodes_came(&self) -> u32 {
        self.is_asked();
        self.came.load(Ordering::SeqCst) + u32::from(!self.lone.load(Ordering::SeqCst))
    }

    fn silence_ms(&self) -> u32 {
        self.silence.load(Ordering::SeqCst)
    }

    fn tells_by(&self, by_ms: u64) {
        let first = |by| (by == 0 || by_ms < by).then_some(by_ms);
        let _ = (self.tells_by).try_update(Ordering::SeqCst, Ordering::SeqCst, first);
    }

    fn awaits_node_after(&self, since: u32, by_ms: Option<u64>) -> bool {
        let waits = self.nodes_came() == since;
        if let Some(by_ms) = by_ms.filter(|_| waits) {
            self.told_by.store(by_ms, Ordering::SeqCst);
        }
        waits
    }

    fn node_after(&self, since: u32, of: Comers) -> NextNode {
        self.is_asked();
        let mut comers = self.opening.lock().unwrap().clone();
        match of {
            Comers::Opening => {}
            Comers::Later => comers.extend(self.after_opening.lock().unwrap().iter()),
        }
        // The count wraps.
        let after = |count: u32| (1..=u32::MAX / 2).contains(&count.wrapping_sub(since));
        match comers.into_iter().find(|(count, _)| after(*count)) {
            Some((count, node)) => NextNode::Came { count, node },
            None if of != Comers::Opening || self.opens.load(Ordering::SeqCst) => NextNode::Awaited,
            None => NextNode::Over,
        }
    }

    fn node_answered(&self, _: wz_capi_port::GetsOwner, node: &[u8], since: Option<u32>) -> bool {
        if since.is_none() {
            let owing = self.owing.lock().unwrap();
            return !owing.iter().any(|one| one.as_slice() == node);
        }
        let answered = self.answered.lock().unwrap();
        answered.iter().any(|one| one.as_slice() == node)
    }

    fn links_moved(&self) -> u64 {
        7 << 32 | u64::from(self.last_link())
    }

    fn may_declare(&self, node: &[u8], since: u64) -> bool {
        assert!(node != &ZID[..], "a publisher of this session");
        assert_eq!(since >> 32, 7, "as they were at the declare");
        // A router never says that it told all, so nothing is waited for on its word.
        node != [ROUTER] && self.telling.load(Ordering::SeqCst)
    }

    fn one_answers(&self, node: &[u8], keyexpr: &str) -> bool {
        let mut asked = self.caches_asked.lock().unwrap();
        asked.push((node.to_vec(), keyexpr.to_owned()));
        self.one_cache.load(Ordering::SeqCst)
    }

    fn token_stands(&self, keyexpr: &str) -> bool {
        // A build without the wildcards matches no key that has one.
        (self.standing.lock().unwrap().iter()).any(|on| on == keyexpr)
    }

    fn cancel_gets_of(&self, owner: wz_capi_port::GetsOwner, wait: bool) {
        // A cancellation made inside a walk of the owner's column waits for no call: a call of
        // a get waits for the column this thread holds.
        let held_here = self.walking.lock().unwrap().iter().any(|&(at, thread)| {
            owner.is_column_at(core::ptr::without_provenance::<u8>(at))
                && thread == std::thread::current().id()
        });
        let wait = wait && !held_here;
        self.cancels.lock().unwrap().push(wait);
        let (forgotten, ending): (Vec<Arc<GetCallback>>, Vec<_>) = {
            let gets = self.gets.lock().unwrap();
            let of_owner: Vec<&GetRecord> =
                gets.iter().filter(|get| get.owner == Some(owner)).collect();
            (
                of_owner
                    .iter()
                    .flat_map(|get| get.legs.iter())
                    .filter_map(|slot| slot.lock().unwrap().take())
                    .collect(),
                of_owner.iter().map(|get| Arc::clone(&get.over)).collect(),
            )
        };
        drop(forgotten);
        if wait {
            for over in ending {
                // Nothing is ever sent, so what is received is the hanging up.
                let _ = over.lock().unwrap().recv();
            }
        }
    }

    /// The script forgets each leg of the owner's gets, dropping its callback after letting go of
    /// its own lock; waiting, it returns once no call of them holds a share of a callback.
    unsafe fn attach_column(
        &self,
        row: EntityRow,
        column: Column,
        life: core::ptr::NonNull<wz_capi_port::column::ColumnLife>,
    ) -> Result<(), Refusal> {
        self.columns.lock().unwrap().push((
            row.bits(),
            Arc::new(ScriptColumn {
                column,
                lock: Mutex::new(()),
                holder: Mutex::new(None),
                // SAFETY: the caller's: no hold of the place was taken; the script keeps no list.
                _hold: unsafe {
                    wz_capi_port::column::ColumnLife::first_hold(
                        life,
                        wz_capi_port::column::Finisher::at_once(),
                    )
                },
            }),
        ));
        Ok(())
    }

    fn walk_column(&self, row: EntityRow, entry: Entry<'_>) {
        let found = self
            .columns
            .lock()
            .unwrap()
            .iter()
            .find(|(bits, _)| *bits == row.bits())
            .map(|(_, column)| Arc::clone(column));
        let Some(held) = found else {
            return;
        };
        // Read before the lock, as a reply that paused on the clock (`pause_now`) has found the
        // column and not yet taken the machine.
        let now = self.now_ms();
        let nested = held.held_here();
        let _guard = (!nested).then(|| {
            let guard = held.lock.lock().unwrap();
            *held.holder.lock().unwrap() = Some(std::thread::current().id());
            self.walking
                .lock()
                .unwrap()
                .push((held.column.at() as usize, std::thread::current().id()));
            guard
        });
        // A row retracted while this walk waited for its lock is walked no more, as an engine's.
        let stands = self
            .columns
            .lock()
            .unwrap()
            .iter()
            .any(|(_, column)| Arc::ptr_eq(column, &held));
        if stands {
            // SAFETY: the walks of the column are made one at a time under its lock, or inside
            // this thread's hold of it.
            unsafe { held.column.walk(entry, now) };
        }
        if !nested {
            *held.holder.lock().unwrap() = None;
            let mine = (held.column.at() as usize, std::thread::current().id());
            let mut walking = self.walking.lock().unwrap();
            if let Some(at) = walking.iter().position(|walk| *walk == mine) {
                walking.swap_remove(at);
            }
        }
    }

    fn session_zid(&self) -> SessionZid {
        ZID.into()
    }

    fn now_ms(&self) -> u64 {
        let pause = self.pause_now.lock().unwrap().take();
        if let Some(pause) = pause {
            pause.wait();
            pause.wait();
        }
        self.now.load(Ordering::SeqCst)
    }

    #[cfg(not(feature = "link-history-gate"))]
    fn next_peer(&self, _from: u64) -> Option<(u64, wz_capi_port::PeerIdentity)> {
        None
    }

    #[cfg(feature = "link-history-gate")]
    fn next_peer(&self, from: u64) -> Option<(u64, wz_capi_port::PeerIdentity)> {
        let at = usize::try_from(from).ok()?;
        let zid = *self.peers.lock().unwrap().get(at)?;
        let whatami = u8::from(!self.routers.lock().unwrap().contains(&zid));
        Some((from, wz_capi_port::PeerIdentity { zid, whatami }))
    }

    fn reaches_node(&self, _node: &[u8], _falls_back: bool) -> bool {
        false
    }

    #[cfg(feature = "link-history-gate")]
    fn watch_face_rows(&self, sink: wz_session_core::face::FaceRowSink) -> Result<u64, Refusal> {
        if !self.tells_faces.load(Ordering::SeqCst) {
            return Err(Refusal::NotBuilt);
        }
        self.event("watch faces");
        let comes = self.comes_at_watch.lock().unwrap().take();
        self.peers.lock().unwrap().extend(comes);
        *self.faces.lock().unwrap() = Some(sink);
        Ok(self.take_id())
    }

    #[cfg(feature = "link-history-gate")]
    fn unwatch_faces(&self, _id: u64) -> bool {
        self.event("unwatch faces");
        // Let go of out of the table's lock, as an engine lets a watcher go.
        let sink = self.faces.lock().unwrap().take();
        sink.is_some()
    }

    fn face_link_at(
        &self,
        _at: usize,
    ) -> Option<(
        wz_session_core::face::FaceLinkRow,
        wz_session_core::face::LinkTexts,
    )> {
        None
    }

    fn has_router_peer(&self) -> bool {
        false
    }

    fn acquire_keyexpr(&self, _keyexpr: &str) -> Result<wz_capi_port::KeyHold, Refusal> {
        Err(Refusal::NotBuilt)
    }
}

pub(crate) fn engine(script: &Arc<Script>) -> Arc<wz_capi_port::PortEngine> {
    let engine: Arc<wz_capi_port::PortEngine> = script.clone();
    engine
}

/// A sample on `demo/data` from the publisher `(ZID of 0x02, eid 7)` with sequence number `sn`.
fn sample(sn: u32, v: u8) -> Sample {
    let mut sample = Sample::new_put("demo/data", vec![v]);
    sample.source_info = Some(SourceInfo::new(&[0x02], 7, sn));
    sample
}

/// A recovery reply from the cache, carrying the source identity that re-keys it.
fn reply(sn: u32, v: u8) -> InboundReply {
    InboundReply {
        rid: 1,
        keyexpr_literal: "demo/data".into(),
        body: InboundReplyBody::Put {
            payload: RxBytes::from(vec![v]),
            attachment: None,
            encoding: None,
            source_info: Some(SourceInfo::new(&[0x02], 7, sn)),
            timestamp: None,
        },
        responder: None,
        qos: None,
        stamp: Default::default(),
    }
}

/// A subscriber that records what it delivers and what it misses.
fn recording(script: &Arc<Script>, options: AdvancedSubscriberOptions) -> Recorded {
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let misses = Arc::new(Mutex::new(Vec::new()));
    let d = Arc::clone(&delivered);
    let m = Arc::clone(&misses);
    let subscriber = EngineSubscriber::declare_with_miss_listener(
        &engine(script),
        "demo/data",
        options,
        move |s: Delivery<'_>| d.lock().unwrap().push(first_byte(&s)),
        move |miss| m.lock().unwrap().push(miss.nb()),
    )
    .expect("the subscriber declares on the scripted engine");
    (subscriber, delivered, misses)
}

fn publisher_hex() -> String {
    hex_of(0x02)
}

/// The zid of the one byte `zid` as the contract this image links writes it in an `@adv` key.
fn hex_of(zid: u8) -> String {
    let mut text = wz_session_core::text_out::FixedText::<32>::new();
    AdvancedContract::default().write_zid(&[zid], &mut text);
    String::from(text.finish().unwrap())
}

/// Whether this build sweeps the sources that went away (`advanced-retention`), and so starts the
/// retention job beside what a test asks for.
#[cfg(any(
    feature = "contract-zenoh",
    not(feature = "contract-zenoh-pico"),
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
fn sweeps() -> bool {
    cfg!(feature = "advanced-retention")
}

/// The events of `events` this build records: each one marked as the retention job's (`true`) is
/// left out of a build that starts no such job.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
fn events_of(events: &[(bool, &str)]) -> Vec<String> {
    events
        .iter()
        .filter(|(retention, _)| !retention || sweeps())
        .map(|(_, event)| (*event).to_owned())
        .collect()
}

/// A plain subscriber is one subscription: samples deliver in order, a forward gap is reported
/// and delivered past, and the session's zid is the identity trimmed of its padding.
#[test]
fn a_plain_subscriber_orders_reports_a_miss_and_is_named_by_the_trimmed_zid() {
    let script = Script::new(1);
    let (subscriber, delivered, misses) = recording(&script, AdvancedSubscriberOptions::new());
    assert_eq!(script.events(), ["declare subscriber demo/data"]);
    assert_eq!(
        subscriber.id().zid(),
        ZID,
        "the 16 padded bytes are trimmed"
    );
    assert_eq!(subscriber.keyexpr(), "demo/data");

    let mut callback = script.callback(0);
    callback(&sample(0, 10).record());
    callback(&sample(1, 11).record());
    callback(&sample(1, 99).record()); // a duplicate
    callback(&sample(4, 14).record()); // a forward gap of two
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 14]);
    assert_eq!(*misses.lock().unwrap(), [2]);
    assert_eq!(script.get_count(), 0, "no recovery was asked for");
}

/// How many times the scope of [`the_miss_listeners_are_called_in_their_hosts_scope`] was entered,
/// and how deep in it the calling thread is.
static SCOPES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static SCOPE_DEPTH: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A host's scope that counts its entries and marks the depth for the calls inside it.
fn counting_scope(mut tell: wz_session_core::thin_call::Step<'_>) {
    use std::sync::atomic::Ordering::SeqCst;
    SCOPES.fetch_add(1, SeqCst);
    SCOPE_DEPTH.fetch_add(1, SeqCst);
    tell.call();
    SCOPE_DEPTH.fetch_sub(1, SeqCst);
}

/// A host's scope is entered once for each hole a walk tells, and every listener row of the
/// subscription is called inside it. Turned red by a walk that calls the rows outside the scope,
/// or enters it for no hole.
#[test]
fn the_miss_listeners_are_called_in_their_hosts_scope() {
    use std::sync::atomic::Ordering::SeqCst;
    let script = Script::new(1);
    let subscriber = EngineSubscriber::declare_with(
        &engine(&script),
        "demo/data",
        AdvancedSubscriberOptions::new(),
        Callbacks {
            on_sample: OnSample::boxed(Box::new(|_: Delivery<'_>| {})),
            scope: Some(counting_scope),
        },
    )
    .expect("the subscriber declares on the scripted engine");
    let told = Arc::new(Mutex::new(Vec::new()));
    let t = Arc::clone(&told);
    subscriber
        .sample_miss_listener(move |miss| {
            t.lock()
                .unwrap()
                .push((miss.nb(), SCOPE_DEPTH.load(SeqCst)))
        })
        .background();
    let mut callback = script.callback(0);
    callback(&sample(0, 10).record());
    assert_eq!(SCOPES.load(SeqCst), 0, "no hole, no scope");
    callback(&sample(4, 14).record()); // a forward gap of three
    assert_eq!(*told.lock().unwrap(), [(3, 1)], "told inside the scope");
    assert_eq!(SCOPES.load(SeqCst), 1);
    drop(subscriber);
}

/// A recovering subscriber that sees a gap asks the publisher's cache for the range, buffers what
/// arrived past the hole, and delivers it in order when the get is over.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_gap_asks_the_cache_and_the_get_ends_with_the_last_leg() {
    let script = Script::new(2);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new())
        .with_get_locality(Locality::SessionLocal)
        .with_query_timeout(Duration::from_millis(250));
    let (subscriber, delivered, misses) = recording(&script, options);

    let mut callback = script.callback(0);
    callback(&sample(0, 10).record());
    callback(&sample(3, 13).record());
    assert_eq!(*delivered.lock().unwrap(), [10], "sn 3 waits for the hole");
    assert_eq!(script.get_count(), 1);
    {
        let gets = script.gets.lock().unwrap();
        assert_eq!(
            gets[0].keyexpr,
            crate::advanced_ke::recovery_get_ke("demo/data", &publisher_hex(), 7)
        );
        assert_eq!(
            gets[0].parameters, "_sn=1..;_anyke",
            "the get sends the range and the reply-keyexpr-any flag after it"
        );
        assert_eq!(
            gets[0].stated, "_sn=1..",
            "the flag is not copied into the stated bytes"
        );
        assert_eq!(gets[0].destination, Locality::SessionLocal);
        assert_eq!(gets[0].legs.len(), 2);
    }

    // The first leg answers sn 1 and ends: sn 2 is still missing and the get is not over, so
    // nothing is given up on and sn 3 is still held.
    script.reply(0, 0, &reply(1, 11));
    script.end_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11]);
    assert!(misses.lock().unwrap().is_empty());

    // The last leg ends: the get is over with a part of the hole, so the rest is asked for.
    script.end_leg(0, 1);
    assert_eq!(*delivered.lock().unwrap(), [10, 11]);
    assert_eq!(script.get_count(), 2);
    assert_eq!(script.gets.lock().unwrap()[1].stated, "_sn=2..");

    // That get brings none of it, so sn 2 is a miss and what was held delivers.
    script.end_leg(1, 0);
    script.end_leg(1, 1);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 13]);
    assert_eq!(*misses.lock().unwrap(), [1]);
    drop(subscriber);
}

/// The gets a subscriber of `contract` asks, its history and the recovery a gap asks, carry
/// `history` and `recovery` as their parameters.
fn the_gets_of(contract: AdvancedContract, history: &str, recovery: &str) {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new())
        .with_history(HistoryConfig::new().max_samples(4).max_age(0.1))
        .with_get_locality(Locality::SessionLocal)
        .with_contract(contract);
    let (subscriber, delivered, _misses) = recording(&script, options);
    script.end_leg(0, 0);
    let mut callback = script.callback(0);
    callback(&sample(0, 10).record());
    callback(&sample(3, 13).record());
    assert_eq!(*delivered.lock().unwrap(), [10], "{contract:?}: sn 3 waits");
    let gets = script.gets.lock().unwrap();
    let sent: Vec<&str> = gets.iter().map(|get| get.parameters.as_str()).collect();
    assert_eq!(sent, [history, recovery], "{contract:?}");
    drop(gets);
    drop(subscriber);
}

/// zenoh-pico's gets open with the flag, which the host writes and the get then does not append
/// again, and write the history's age as `%.17f` of its milliseconds in seconds. Turned red by a
/// zenoh-pico get with the flag last or twice, or by its age in zenoh's text.
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[test]
fn a_zenoh_pico_get_writes_anyke_first_and_the_age_as_printf_does() {
    the_gets_of(
        AdvancedContract::ZenohPico,
        "_anyke;_max=4;_time=[now(-0.10000000000000001s)..]",
        "_anyke;_sn=1..",
    );
}

/// zenoh's gets have the get append the flag after the parameters and write the age as the
/// seconds it is. Turned red by zenoh's gets in zenoh-pico's text.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_zenoh_get_appends_anyke_and_writes_the_age_as_its_seconds() {
    the_gets_of(
        AdvancedContract::Zenoh,
        "_max=4;_time=[now(-0.1s)..];_anyke",
        "_sn=1..;_anyke",
    );
}

/// A reply keyed outside the subscription is refused here, though `_anyke` invited it.
#[test]
fn a_reply_outside_the_subscription_is_dropped() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());
    let (_subscriber, delivered, _misses) = recording(&script, options);
    let mut callback = script.callback(0);
    callback(&sample(0, 10).record());
    callback(&sample(2, 12).record());

    let mut stray = reply(1, 11);
    stray.keyexpr_literal = "other/key".into();
    script.reply(0, 0, &stray);
    script.end_leg(0, 0);
    assert_eq!(
        *delivered.lock().unwrap(),
        [10, 12],
        "the stray reply did not fill the hole: sn 2 delivered past it"
    );
}

/// A get no leg was issued for ends at once, after the call returned: the hole is reported and
/// what was buffered delivers.
#[test]
fn a_get_with_no_leg_ends_at_once() {
    let script = Script::new(0);
    let options = AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());
    let (_subscriber, delivered, misses) = recording(&script, options);
    let mut callback = script.callback(0);
    callback(&sample(0, 10).record());
    callback(&sample(2, 12).record());
    assert_eq!(script.get_count(), 1);
    assert_eq!(*delivered.lock().unwrap(), [10, 12]);
    assert_eq!(*misses.lock().unwrap(), [1]);
}

/// Dropping the subscriber retracts the subscription, cancels the get in flight and delivers
/// nothing more: the callback the application gave may be freed the moment the handle is. The
/// engine's let-goes are joined once, after the last retraction, so the column's place a job or a
/// get let go of last has gone too; a drop after an undeclare joins none again.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_teardown_cancels_the_get_and_the_ending_legs_deliver_nothing() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());
    let (subscriber, delivered, misses) = recording(&script, options);
    let mut callback = script.callback(0);
    callback(&sample(0, 10).record());
    callback(&sample(2, 12).record());
    assert_eq!(script.get_count(), 1);

    drop(subscriber);
    assert_eq!(*delivered.lock().unwrap(), [10], "sn 2 was never flushed");
    assert!(misses.lock().unwrap().is_empty());
    // The engine's leg callback was dropped by the cancellation, and a late sample is refused.
    assert!(script.gets.lock().unwrap()[0].legs[0]
        .lock()
        .unwrap()
        .is_none());
    callback(&sample(3, 13).record());
    assert_eq!(*delivered.lock().unwrap(), [10]);
    let get = format!(
        "get {}",
        crate::advanced_ke::recovery_get_ke("demo/data", &publisher_hex(), 7)
    );
    assert_eq!(
        script.events(),
        events_of(&[
            (false, "declare subscriber demo/data"),
            (true, "start ticker 3600000"),
            (false, get.as_str()),
            (false, "retract demo/data"),
            (true, "stop ticker"),
        ])
    );
    assert_eq!(
        *script.let_gos_joined.lock().unwrap(),
        [script.events().len()],
        "the engine's let-goes joined once, after the teardown's last retraction"
    );
}

/// A recovery get whose call runs as the subscriber is undeclared ends once and hands nothing
/// after: the teardown marks the subscriber closing and ends its gets by it, the reply the call
/// hands after that reaches nothing, and the get's end, as the call lets its callback go, runs no
/// finish (nothing held is flushed, no hole is reported). Turned red by a teardown that ends no
/// get by its owner (`Rows`'s drop), whose leg would still stand, or by an end that runs its
/// finish though the subscriber is closing (`finish_get`).
#[test]
fn an_in_flight_recovery_get_at_the_undeclare_ends_once_and_hands_nothing_after() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());
    let (subscriber, delivered, misses) = recording(&script, options);
    let part = subscriber.rows.subscriber.expect("its row");
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    live(&sample(2, 12).record());
    assert_eq!(script.get_count(), 1, "the gap asks the cache");
    let call = script.calling(0, 0);

    // The teardown waits for the call the test holds, so it runs on a thread of its own.
    let tearing_down = std::thread::spawn(move || drop(subscriber));
    wait_until_retracted(&script, part);
    call.call(&(reply(1, 11)).record());
    assert!(!script.get_over(0), "CONTROL: the call still holds the get");
    drop(call);
    tearing_down.join().expect("the teardown");

    assert!(script.get_over(0), "the get ended as its call let it go");
    assert!(
        script.gets.lock().unwrap()[0].legs[0]
            .lock()
            .unwrap()
            .is_none(),
        "the teardown ended the get's leg"
    );
    assert_eq!(
        *script.cancels.lock().unwrap(),
        [true],
        "outside a delivery"
    );
    assert_eq!(
        *delivered.lock().unwrap(),
        [10],
        "nothing after the undeclare"
    );
    assert!(misses.lock().unwrap().is_empty(), "no finish ran");
}

/// A teardown ends its own subscriber's gets and no other's: two subscribers on one engine each
/// have a get in flight, and the first one's undeclare ends its get alone. The CONTROL is the
/// second subscriber's get, standing until its own undeclare. Turned red by a get asked with no
/// owner, or with another owner than the one its teardown names (`issue_get`, `Rows`'s drop).
#[test]
fn a_teardown_ends_its_own_subscribers_gets_and_no_others() {
    let script = Script::new(1);
    let options = || AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());
    let (first, _, _) = recording(&script, options());
    let (second, _, _) = recording(&script, options());
    let (mut to_first, mut to_second) = (script.callback(0), script.callback(1));
    to_first(&sample(0, 10).record());
    to_first(&sample(2, 12).record());
    to_second(&sample(0, 10).record());
    to_second(&sample(2, 12).record());
    assert_eq!(
        script.get_count(),
        2,
        "each subscriber's gap asks the cache"
    );

    drop(first);
    assert!(script.get_over(0), "the first subscriber's get ended");
    assert!(!script.get_over(1), "CONTROL: the second's get stands");
    drop(second);
    assert!(script.get_over(1), "its own undeclare ends it");
}

/// How long a test waits for a call that must return; a call that waits for itself never does.
const RETURNS_WITHIN: Duration = Duration::from_secs(10);

/// Whether `call`, run on a thread of its own, returns within [`RETURNS_WITHIN`]. One that does
/// not is left to the process.
fn returns(call: impl FnOnce() + Send + 'static) -> bool {
    let (done, returned) = mpsc::channel();
    std::thread::spawn(move || {
        call();
        let _ = done.send(());
    });
    match returned.recv_timeout(RETURNS_WITHIN) {
        Ok(()) => true,
        Err(RecvTimeoutError::Timeout) => false,
        Err(RecvTimeoutError::Disconnected) => panic!("the call panicked"),
    }
}

/// What a test keeps of a subscriber it does not hold: its subscription's row, to read whether the
/// teardown retracted it ([`retracted`]).
type Part = EntityRow;

/// Whether the script let go of `part`'s column, as the subscription's retraction does: from there
/// no walk reaches the machine.
fn retracted(script: &Script, part: Part) -> bool {
    !script
        .columns
        .lock()
        .unwrap()
        .iter()
        .any(|(bits, _)| *bits == part.bits())
}

/// Wait until another thread's teardown has [`retracted`] `part`.
fn wait_until_retracted(script: &Script, part: Part) {
    let columns = script.columns.lock().unwrap();
    let _gone = script
        .column_gone
        .wait_while(columns, |columns| {
            columns.iter().any(|(bits, _)| *bits == part.bits())
        })
        .unwrap();
}

/// A recovering subscriber whose own sample callback undeclares it, handing it to `teardown`
/// inside the delivery of the sample whose payload is `at`; with what it delivered and its
/// shared part.
fn undeclaring(
    script: &Arc<Script>,
    at: u8,
    teardown: impl FnOnce(EngineSubscriber) + Send + 'static,
) -> (Arc<Mutex<Vec<u8>>>, Part) {
    let options = AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());
    undeclaring_of(script, options, at, teardown)
}

/// [`undeclaring`] a subscriber of `options`.
fn undeclaring_of(
    script: &Arc<Script>,
    options: AdvancedSubscriberOptions,
    at: u8,
    teardown: impl FnOnce(EngineSubscriber) + Send + 'static,
) -> (Arc<Mutex<Vec<u8>>>, Part) {
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let own: Arc<Mutex<Option<EngineSubscriber>>> = Arc::default();
    let (d, inside) = (Arc::clone(&delivered), Arc::clone(&own));
    let teardown = Mutex::new(Some(teardown));
    let subscriber = EngineSubscriber::declare(
        &engine(script),
        "demo/data",
        options,
        move |s: Delivery<'_>| {
            let v = first_byte(&s);
            d.lock().unwrap().push(v);
            if v != at {
                return;
            }
            let taken = inside.lock().unwrap().take();
            let teardown = teardown.lock().unwrap().take();
            if let (Some(subscriber), Some(teardown)) = (taken, teardown) {
                teardown(subscriber);
            }
        },
    )
    .expect("the subscriber declares on the scripted engine");
    let part = subscriber.rows.subscriber.expect("its row");
    *own.lock().unwrap() = Some(subscriber);
    (delivered, part)
}

/// A program that undeclares the subscriber inside a sample one of its gets recovered has its
/// call back: the teardown cancels the get and waits for none, and the get whose reply runs ends
/// as the call does. Turned red by a teardown that waits for the gets from inside a delivery
/// (`Rows`'s drop asking the engine to wait there): it waits for the get whose reply it is inside
/// of, and the call never returns.
#[test]
fn an_undeclare_inside_a_recovered_sample_returns_and_the_get_ends_after_it() {
    let script = Script::new(1);
    let (delivered, part) = undeclaring(&script, 11, drop);
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    live(&sample(3, 13).record());
    assert_eq!(script.get_count(), 1, "the gap asks the cache");

    let on_reply = Arc::clone(&script);
    assert!(
        returns(move || on_reply.reply(0, 0, &reply(1, 11))),
        "the delivery that undeclares returns"
    );
    assert_eq!(*delivered.lock().unwrap(), [10, 11], "sn 3 waits for sn 2");
    assert!(retracted(&script, part));
    assert!(
        script.gets.lock().unwrap()[0].legs[0]
            .lock()
            .unwrap()
            .is_none(),
        "the teardown cancelled the get"
    );
    assert_eq!(
        *script.cancels.lock().unwrap(),
        [false],
        "a teardown inside a delivery asks the engine to wait for none"
    );
    assert!(script.gets_over(), "the get ended as its call did");
}

/// A program that undeclares the subscriber inside a sample its get's end flushes has its call
/// back: the get that ends is the one whose end the teardown is inside of. Turned red by a get's
/// end that reaches the program with no mark of the machine held (`finish_get` locking it plainly):
/// the teardown then waits for that get's callback, which goes only after its end.
#[test]
fn an_undeclare_inside_a_sample_a_gets_end_flushes_returns() {
    let script = Script::new(1);
    let (delivered, part) = undeclaring(&script, 12, drop);
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    live(&sample(2, 12).record());
    assert_eq!(*delivered.lock().unwrap(), [10], "sn 2 waits for the hole");

    let ender = Arc::clone(&script);
    assert!(
        returns(move || ender.end_leg(0, 0)),
        "the end that flushes into the undeclare returns"
    );
    assert_eq!(*delivered.lock().unwrap(), [10, 12]);
    assert!(script.gets_over());
    assert!(retracted(&script, part));
}

/// A program whose sample callback puts, asks a get and undeclares the subscriber on its own
/// session has its call back: the callback runs inside a walk of the machine's column, in the
/// column's turn, with no lock of the engine held and no lock of the machine's own, so each call
/// into the session is made as from anywhere, and the teardown waits for no call of the column it
/// is inside of. Turned red by a walk made under a lock the put or the get takes again, or a
/// teardown that waits for the walk it runs in: the call never returns.
#[test]
fn a_callback_that_puts_gets_and_undeclares_on_its_own_session_returns() {
    let script = Script::new(1);
    let session = engine(&script);
    let (delivered, part) = undeclaring(&script, 10, move |subscriber| {
        let opts = PublishOptions::put();
        let put = session.publish_on_wire_all("demo/data", &WireKey::literal(), &[1], &opts);
        assert!(put.is_ok(), "the put is made from inside the callback");
        let get = session.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/other",
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(QueryAsk::PLAIN),
            ),
            None,
            ReplyCallback::shared(|_| {}),
        );
        assert!(get.is_ok(), "the get is asked from inside the callback");
        drop(subscriber);
    });
    let mut live = script.callback(0);
    assert!(
        returns(move || live(&sample(0, 10).record())),
        "the delivery whose callback calls its own session returns"
    );
    assert_eq!(*delivered.lock().unwrap(), [10]);
    assert!(
        retracted(&script, part),
        "the callback's undeclare took the subscriber down"
    );
}

/// A reply that passed its first look at the closing before a teardown made inside another
/// delivery, and waits for the machine behind it, delivers nothing once it has it. Turned red by a
/// delivery that reads the closing only before it takes the lock (`walk_machine`): the waiting
/// reply would hand the program sn 2 and the held sn 3 after its undeclare.
#[test]
fn a_reply_waiting_behind_a_teardown_made_inside_a_delivery_delivers_nothing() {
    let script = Script::new(2);
    let pause = Arc::new(Barrier::new(2));
    let behind: Arc<Mutex<Option<std::thread::JoinHandle<()>>>> = Arc::default();
    let (to_script, to_pause, to_behind) =
        (Arc::clone(&script), Arc::clone(&pause), Arc::clone(&behind));
    let (delivered, part) = undeclaring(&script, 11, move |subscriber| {
        // The other leg's reply reads the clock past its first look at the closing and waits there
        // until the subscriber is undeclared; then it waits for the machine this delivery holds.
        *to_script.pause_now.lock().unwrap() = Some(Arc::clone(&to_pause));
        let script = Arc::clone(&to_script);
        let other = std::thread::spawn(move || script.reply(0, 1, &reply(2, 12)));
        *to_behind.lock().unwrap() = Some(other);
        to_pause.wait();
        drop(subscriber);
        to_pause.wait();
    });
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    live(&sample(3, 13).record());

    let on_reply = Arc::clone(&script);
    assert!(
        returns(move || on_reply.reply(0, 0, &reply(1, 11))),
        "the delivery that undeclares returns"
    );
    let other = behind
        .lock()
        .unwrap()
        .take()
        .expect("the other leg's reply was started");
    assert!(
        returns(move || other.join().expect("the other leg's reply")),
        "the reply behind the teardown returns"
    );
    assert_eq!(
        *delivered.lock().unwrap(),
        [10, 11],
        "nothing reached the program after its undeclare"
    );
    assert!(script.gets_over());
    assert!(retracted(&script, part));
}

/// A teardown made outside every delivery waits until the call of a get that runs on another
/// thread has ended, and returns then. Turned red by a teardown that never waits (`Rows`'s drop
/// asking the engine not to wait whatever the thread): it would return while the call still runs.
#[test]
fn a_teardown_outside_a_delivery_waits_for_a_gets_call_on_another_thread() {
    let script = Script::new(1);
    let inside = Arc::new(Barrier::new(2));
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let (d, held) = (Arc::clone(&delivered), Arc::clone(&inside));
    let subscriber = EngineSubscriber::declare(
        &engine(&script),
        "demo/data",
        AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new()),
        move |s: Delivery<'_>| {
            let v = first_byte(&s);
            d.lock().unwrap().push(v);
            if v == 11 {
                // Inside the recovered sample's call until the test has seen the teardown wait.
                held.wait();
                held.wait();
            }
        },
    )
    .expect("the subscriber declares on the scripted engine");
    let part = subscriber.rows.subscriber.expect("its row");
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    live(&sample(3, 13).record());

    let on_reply = Arc::clone(&script);
    let replying = std::thread::spawn(move || on_reply.reply(0, 0, &reply(1, 11)));
    inside.wait();
    let (done, returned) = mpsc::channel();
    let tearing_down = std::thread::spawn(move || {
        drop(subscriber);
        let _ = done.send(());
    });
    assert_eq!(
        returned.recv_timeout(Duration::from_millis(200)),
        Err(RecvTimeoutError::Timeout),
        "the teardown waits while the get's call runs"
    );
    inside.wait();
    assert_eq!(
        returned.recv_timeout(RETURNS_WITHIN),
        Ok(()),
        "the teardown returns once the call has ended"
    );
    replying.join().expect("the reply's call");
    tearing_down.join().expect("the teardown");
    assert_eq!(*delivered.lock().unwrap(), [10, 11]);
    assert!(script.gets_over());
    assert!(retracted(&script, part));
}

/// A heartbeat beacon ahead of what was delivered asks for the bounded range.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_heartbeat_beacon_ahead_of_the_stream_asks_for_the_bounded_range() {
    let script = Script::new(1);
    let options =
        AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new().with_heartbeat());
    let (subscriber, delivered, _misses) = recording(&script, options);
    assert!(subscriber.heartbeat_channel_is_live());
    assert_eq!(
        script.events(),
        events_of(&[
            (false, "declare subscriber demo/data"),
            (true, "start ticker 3600000"),
            (false, "declare subscriber demo/data/@adv/pub/**"),
        ])
    );

    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    live(&sample(1, 11).record());

    let mut beacon = Sample::new_put(
        format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
        z_serialize::<u32>(&4).expect("a test runs under no serialization quota"),
    );
    beacon.source_info = None;
    let mut heartbeat = script.callback(1);
    heartbeat(&beacon.record());
    assert_eq!(script.get_count(), 1);
    assert_eq!(script.gets.lock().unwrap()[0].parameters, "_sn=2..4;_anyke");
    script.reply(0, 0, &reply(2, 12));
    script.reply(0, 0, &reply(3, 13));
    script.reply(0, 0, &reply(4, 14));
    script.end_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 13, 14]);

    // A beacon at or behind the stream asks for nothing.
    heartbeat(&beacon.record());
    assert_eq!(script.get_count(), 1);
}

/// The retention sweep and the periodic re-ask are jobs of the engine, and what the tick does is
/// the machine's: the re-ask for each quiet source, the sweep of the ones nobody heard from. A
/// build without the sweep (`advanced-retention`) starts the re-ask alone and keeps the quiet
/// source, so its next sample past a gap asks for what it missed. Turned red, in the build without
/// the sweep, by a retention job started there.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn the_periodic_jobs_run_on_the_engine_and_stop_with_the_subscriber() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new().with_recovery(
        RecoveryConfig::new()
            .with_periodic_queries(Duration::from_millis(500))
            .with_retention_period(Duration::from_secs(60)),
    );
    let (subscriber, delivered, _misses) = recording(&script, options);
    assert_eq!(
        script.events(),
        events_of(&[
            (false, "declare subscriber demo/data"),
            (true, "start ticker 60000"),
            (false, "start ticker 500"),
        ])
    );

    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    let (periodic, period) = {
        let tickers = script.tickers.lock().unwrap();
        let last = tickers.len() - 1;
        (last, tickers[last].1)
    };
    assert_eq!(period, 500);
    assert!(script.tick(periodic), "the job goes on");
    assert_eq!(script.get_count(), 1);
    assert_eq!(script.gets.lock().unwrap()[0].parameters, "_sn=1..;_anyke");
    script.reply(0, 0, &reply(1, 11));
    script.end_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11]);

    // The sweep reads the engine's clock: far enough on, the quiet source is dropped, and the
    // next sample from it is a first one again. Without the sweep the source is kept, and the
    // sample past its gap is held while its cache is asked.
    let retention = sweeps().then_some(0);
    script.now.store(10 * 60 * 1000, Ordering::SeqCst);
    if let Some(retention) = retention {
        assert!(script.tick(retention));
    }
    live(&sample(7, 17).record());
    if sweeps() {
        assert_eq!(*delivered.lock().unwrap(), [10, 11, 17]);
    } else {
        assert_eq!(*delivered.lock().unwrap(), [10, 11]);
        assert_eq!(script.get_count(), 2, "the kept source asks for its gap");
    }

    drop(subscriber);
    let events = script.events();
    assert_eq!(
        events.iter().filter(|e| *e == "stop ticker").count(),
        if sweeps() { 2 } else { 1 }
    );
    // The jobs end with the subscriber: its teardown stopped them.
    assert!(!script.tick(periodic));
    if let Some(retention) = retention {
        assert!(!script.tick(retention));
    }
}

/// The subscriber's jobs are handed to the engine as plain functions, one static body of each kind,
/// over the subscriber's part, their owner: no closure is made for them, a run moves nothing out of
/// them, and each is the column's, so the engine holds the part for it. Turned red by a job made as
/// a shared closure, or one no column owns (`Tick::raw`).
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn the_subscribers_jobs_are_plain_functions_their_column_owns() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new().with_recovery(
        RecoveryConfig::new()
            .with_periodic_queries(Duration::from_millis(500))
            .with_retention_period(Duration::from_secs(60)),
    );
    let (subscriber, _delivered, _misses) = recording(&script, options);
    {
        let tickers = script.tickers.lock().unwrap();
        assert_eq!(tickers.len(), if sweeps() { 2 } else { 1 });
        assert!(
            tickers
                .iter()
                .all(|(_, _, tick)| matches!(tick, Tick::Raw(_) | Tick::Owned(_))),
            "each job is a plain function over its context"
        );
        let owner = subscriber.rows.gets.expect("the part owns the gets");
        assert!(
            tickers
                .iter()
                .all(|(_, _, tick)| tick.owner().is_some_and(|at| owner.is_column_at(at))),
            "each job is owned by the subscriber's part, which owns its gets"
        );
    }
    let last = script.tickers.lock().unwrap().len() - 1;
    assert!(
        script.tick(last),
        "the re-ask runs while the subscriber stands"
    );
    drop(subscriber);
    assert!(!script.tick(last), "and runs no more once it is stopped");
}

/// An engine named by its own type hosts the same subscriber as the port's object does: the same
/// entities and jobs declared, and the same retracted when it is dropped.
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn an_engine_of_its_own_type_hosts_the_subscriber_as_the_port_object_does() {
    let options = || {
        AdvancedSubscriberOptions::new().with_recovery(
            RecoveryConfig::new()
                .with_periodic_queries(Duration::from_millis(500))
                .with_retention_period(Duration::from_secs(60)),
        )
    };
    let concrete = Script::new(1);
    let subscriber: EngineSubscriber<Arc<Script>> =
        EngineSubscriber::declare(&concrete, "demo/data", options(), |_| {})
            .expect("the subscriber declares on the scripted engine as its own type");
    drop(subscriber);
    let object = Script::new(1);
    let (subscriber, _delivered, _misses) = recording(&object, options());
    drop(subscriber);
    assert_eq!(concrete.events(), object.events());
    assert_eq!(
        concrete
            .events()
            .iter()
            .filter(|e| *e == "stop ticker")
            .count(),
        if sweeps() { 2 } else { 1 }
    );
}

/// A subscriber that wants a periodic job on an engine that runs none is refused, not left
/// without the job.
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn an_engine_without_periodic_jobs_refuses_a_periodic_subscriber() {
    let script = Script::new(1);
    script.no_tickers.store(true, Ordering::SeqCst);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new().with_periodic_queries(Duration::from_millis(500)));
    let refused = EngineSubscriber::declare(&engine(&script), "demo/data", options, |_| {});
    assert!(matches!(refused, Err(HostError::Refused(_))));
    // What was declared before the refusal is retracted.
    assert_eq!(
        script.events(),
        ["declare subscriber demo/data", "retract demo/data"]
    );
}

/// A subscriber whose host asks for no sweep of the sources that went away, as a pico session
/// does unless its `advanced-source-retention` policy is on, starts no retention job and keeps
/// a quiet source, so its next sample past a gap asks for what it missed; asked to sweep, the
/// same subscriber starts the job, stops it with its teardown and lets the quiet source go.
/// Turned red by a declaration that starts the job whatever its host asks
/// (`sweeps_sources` in `EngineSubscriber::declare_entities`).
#[cfg(feature = "advanced-retention")]
#[test]
fn a_subscriber_sweeps_its_sources_only_where_its_host_asks() {
    assert!(
        AdvancedSubscriberOptions::new().sweeps_sources,
        "the default sweeps, as upstream zenoh's subscriber"
    );
    for sweep in [false, true] {
        let script = Script::new(1);
        let options = AdvancedSubscriberOptions::new()
            .with_recovery(RecoveryConfig::new().with_retention_period(Duration::from_secs(60)))
            .with_source_sweep(sweep);
        let (subscriber, delivered, _misses) = recording(&script, options);
        let mut declared = vec!["declare subscriber demo/data"];
        if sweep {
            declared.push("start ticker 60000");
        }
        assert_eq!(script.events(), declared, "sweep {sweep}");

        let mut live = script.callback(0);
        live(&sample(0, 10).record());
        script.now.store(10 * 60 * 1000, Ordering::SeqCst);
        if sweep {
            assert!(script.tick(0), "the sweep goes on");
        }
        live(&sample(7, 17).record());
        if sweep {
            assert_eq!(
                *delivered.lock().unwrap(),
                [10, 17],
                "the quiet source went"
            );
            assert_eq!(script.get_count(), 0);
        } else {
            assert_eq!(*delivered.lock().unwrap(), [10], "the kept source waits");
            assert_eq!(script.get_count(), 1, "the kept source asks for its gap");
        }

        drop(subscriber);
        assert_eq!(
            script
                .events()
                .iter()
                .filter(|e| *e == "stop ticker")
                .count(),
            usize::from(sweep),
            "sweep {sweep}"
        );
    }
}

/// A subscriber given a period apart from any recovery runs its one job from the declaration and
/// asks each period all the same, as zenoh-pico reads the period whether or not it recovers.
/// Turned red by the host reading the period from the recovery alone.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn a_period_given_apart_from_the_recovery_asks_each_period() {
    let script = Script::new(1);
    let options =
        AdvancedSubscriberOptions::new().with_periodic_queries(Duration::from_millis(500));
    let (_subscriber, _delivered, _misses) = recording(&script, options);
    assert_eq!(
        script.events(),
        ["declare subscriber demo/data", "start ticker 500"]
    );
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    assert!(script.tick(0));
    assert_eq!(script.get_count(), 1);
    assert_eq!(script.gets.lock().unwrap()[0].parameters, "_sn=1..;_anyke");
}

/// The options of a subscriber that runs one periodic job for each source, as both upstreams do,
/// under `contract`'s rules for when a job starts and when a period asks.
#[cfg(any(
    feature = "periodic-jobs-per-source",
    not(feature = "periodic-jobs-at-declare")
))]
fn jobs_per_source(contract: AdvancedContract) -> AdvancedSubscriberOptions {
    AdvancedSubscriberOptions::new()
        .with_periodic_queries(Duration::from_millis(500))
        .with_periodic_jobs(PeriodicJobs::PerSource)
        .with_contract(contract)
}

/// The publisher's zid as zenoh-pico writes it in an `@adv` key: 32 digits.
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[cfg(any(
    feature = "periodic-jobs-per-source",
    not(feature = "periodic-jobs-at-declare")
))]
fn wide_publisher_hex() -> String {
    String::from_utf8(wz_session_core::zid_hex::wide_hex(&[0x02]).to_vec()).expect("hex digits")
}

/// A subscriber of one job for each source starts none at its declaration and one for each source
/// a live sample first meets, owned by its part and named by the source; the job asks for what
/// followed the source's last sample, not while the source's get is out, and the teardown stops
/// every one. Turned red by a job started at the declaration, a second job for a source met
/// again, or a job the teardown leaves running.
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[cfg(any(
    feature = "periodic-jobs-per-source",
    not(feature = "periodic-jobs-at-declare")
))]
#[test]
fn a_subscriber_of_jobs_per_source_starts_one_for_each_source_a_live_sample_meets() {
    let script = Script::new(1);
    let (subscriber, delivered, _misses) =
        recording(&script, jobs_per_source(AdvancedContract::ZenohPico));
    assert_eq!(
        script.events(),
        ["declare subscriber demo/data"],
        "no job at the declaration"
    );
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    live(&sample(1, 11).record());
    {
        let tickers = script.tickers.lock().unwrap();
        assert_eq!(tickers.len(), 1, "one job for the one source, started once");
        assert_eq!(tickers[0].1, 500);
        assert!(matches!(tickers[0].2, Tick::Owned(_)));
        let owner = subscriber.rows.gets.expect("the part owns the gets");
        assert!(tickers[0]
            .2
            .owner()
            .is_some_and(|at| owner.is_column_at(at)));
    }
    assert!(script.tick(0), "the job goes on");
    assert_eq!(script.get_count(), 1);
    assert_eq!(script.gets.lock().unwrap()[0].parameters, "_anyke;_sn=2..");
    assert!(script.tick(0));
    assert_eq!(script.get_count(), 1, "not while the source's get is out");
    script.reply(0, 0, &reply(2, 12));
    script.end_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12]);
    assert!(script.tick(0));
    assert_eq!(script.gets.lock().unwrap()[1].parameters, "_anyke;_sn=3..");

    let mut other = sample(0, 20);
    other.source_info = Some(SourceInfo::new(&[0x03], 9, 0));
    live(&other.record());
    assert_eq!(
        script.tickers.lock().unwrap().len(),
        2,
        "a second source, a second job"
    );

    drop(subscriber);
    assert_eq!(
        script
            .events()
            .iter()
            .filter(|e| *e == "stop ticker")
            .count(),
        2,
        "the teardown stops each source's job"
    );
    assert!(!script.tick(0));
    assert!(!script.tick(1));
}

/// A source first met while the history get is out has no job until the history is in, and has
/// one then, as zenoh-pico starts none while its history query is pending and starts each
/// source's at its end. Turned red by a job started while the history is out, or none at its end.
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[cfg(any(
    feature = "periodic-jobs-per-source",
    not(feature = "periodic-jobs-at-declare")
))]
#[test]
fn a_source_met_while_the_history_is_out_has_its_job_once_it_is_in() {
    let script = Script::new(1);
    let options = jobs_per_source(AdvancedContract::ZenohPico)
        .with_history(HistoryConfig::new().max_samples(8));
    let (_subscriber, delivered, _misses) = recording(&script, options);
    let mut live = script.callback(0);
    live(&sample(2, 12).record());
    assert!(
        script.tickers.lock().unwrap().is_empty(),
        "no job while the history is out"
    );
    script.reply(0, 0, &reply(0, 10));
    script.reply(0, 0, &reply(1, 11));
    script.end_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12]);
    assert_eq!(
        script.tickers.lock().unwrap().len(),
        1,
        "its job, at the end"
    );
    assert!(script.tick(0));
    assert_eq!(script.gets.lock().unwrap()[1].parameters, "_anyke;_sn=3..");
}

/// Under zenoh's contract a source first met by a live sample while the history get is out has
/// its job at once, and every period of it asks for what followed its last delivered sample,
/// whatever is out: the history get and the source's own gets. Turned red by a job held back for
/// the history, or a period that waits for a get in flight.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(
    feature = "periodic-jobs-per-source",
    not(feature = "periodic-jobs-at-declare")
))]
#[test]
fn a_zenoh_source_job_starts_under_the_history_and_asks_every_period() {
    let script = Script::new(1);
    let options =
        jobs_per_source(AdvancedContract::Zenoh).with_history(HistoryConfig::new().max_samples(8));
    let (_subscriber, delivered, _misses) = recording(&script, options);
    let mut live = script.callback(0);
    live(&sample(2, 12).record());
    assert_eq!(
        script.tickers.lock().unwrap().len(),
        1,
        "the job starts while the history is out"
    );
    assert_eq!(script.get_count(), 1, "the history get");
    assert!(script.tick(0));
    assert!(script.tick(0));
    assert_eq!(
        script.get_count(),
        3,
        "every period asks, the history get and the first period's own out"
    );
    let gets = script.gets.lock().unwrap();
    assert_eq!(gets[1].parameters, "_sn=..;_anyke");
    assert_eq!(gets[2].parameters, "_sn=..;_anyke");
    drop(gets);
    assert!(delivered.lock().unwrap().is_empty(), "held for the history");
}

/// Under zenoh's contract the history get's end starts every sequenced source's job again, the
/// one it had stopped, so the job's period counts from the end. Turned red by a history end that
/// leaves a running job as it was, as zenoh-pico's does.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(
    feature = "periodic-jobs-per-source",
    not(feature = "periodic-jobs-at-declare")
))]
#[test]
fn the_history_end_starts_every_zenoh_source_job_again() {
    let script = Script::new(1);
    let options =
        jobs_per_source(AdvancedContract::Zenoh).with_history(HistoryConfig::new().max_samples(8));
    let (_subscriber, delivered, _misses) = recording(&script, options);
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    assert_eq!(script.tickers.lock().unwrap().len(), 1);
    script.end_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [10]);
    assert_eq!(
        script.tickers.lock().unwrap().len(),
        2,
        "the end starts the job again"
    );
    assert_eq!(
        script
            .events()
            .iter()
            .filter(|e| *e == "stop ticker")
            .count(),
        1,
        "and stops the one it had"
    );
    assert!(!script.tick(0), "the first job runs no more");
    assert!(script.tick(1));
    assert_eq!(script.gets.lock().unwrap()[1].parameters, "_sn=1..;_anyke");
}

/// A source first met by its publisher's token has its job, and asks from no first number while
/// nothing of it was delivered, as zenoh-pico's job asks before any delivery. Turned red by a
/// token's source left without a job, or a first number asked of a source that has none.
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[cfg(any(
    feature = "periodic-jobs-per-source",
    not(feature = "periodic-jobs-at-declare")
))]
#[test]
fn a_source_met_by_its_token_has_its_job_and_asks_from_no_number() {
    let script = Script::new(1);
    let options = jobs_per_source(AdvancedContract::ZenohPico)
        .with_history(HistoryConfig::new().detect_late_publishers());
    let (_subscriber, _delivered, _misses) = recording(&script, options);
    script.end_leg(0, 0);
    let token = format!("demo/data/@adv/pub/{}/7/_", wide_publisher_hex());
    let mut sink = script.token_callback(0);
    sink(LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &token,
        token_id: 1,
    });
    assert_eq!(
        script.get_count(),
        2,
        "the publisher's history is asked for"
    );
    assert_eq!(
        script.tickers.lock().unwrap().len(),
        1,
        "and its job started"
    );
    assert!(script.tick(0));
    assert_eq!(script.get_count(), 2, "not while the history of it is out");
    script.end_leg(1, 0);
    assert!(script.tick(0));
    assert_eq!(script.get_count(), 3);
    assert_eq!(script.gets.lock().unwrap()[2].parameters, "_anyke;_sn=..");
}

/// A subscriber of one job for each source on an engine that runs none stands, and its sources
/// go unasked, as zenoh-pico ignores a refused spawn. Turned red by the declaration refused, or a
/// sample left undelivered because its source's job was refused.
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[cfg(any(
    feature = "periodic-jobs-per-source",
    not(feature = "periodic-jobs-at-declare")
))]
#[test]
fn a_refused_source_job_leaves_the_subscriber_standing() {
    let script = Script::new(1);
    script.no_tickers.store(true, Ordering::SeqCst);
    let (subscriber, delivered, _misses) =
        recording(&script, jobs_per_source(AdvancedContract::ZenohPico));
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    live(&sample(1, 11).record());
    assert_eq!(*delivered.lock().unwrap(), [10, 11]);
    assert!(script.tickers.lock().unwrap().is_empty());
    drop(subscriber);
    assert_eq!(
        script.events(),
        ["declare subscriber demo/data", "retract demo/data"]
    );
}

/// Every source of a full table has its job, whichever block its row lies in, a source past the
/// table has none, and every job is stopped as the subscriber goes. Turned red by a job kept in the
/// subscriber's own part alone, or one of a block's that the subscriber's end leaves running
/// (`stop_source_jobs`).
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[cfg(any(
    feature = "periodic-jobs-per-source",
    not(feature = "periodic-jobs-at-declare")
))]
#[test]
fn every_source_of_a_full_table_has_its_job_until_the_subscriber_goes() {
    let script = Script::new(1);
    let (subscriber, _delivered, _misses) =
        recording(&script, jobs_per_source(AdvancedContract::ZenohPico));
    let rows = u32::try_from(wz_session_core::caps::MAX_ADVANCED_SOURCES).expect("a u32 of rows");
    let mut live = script.callback(0);
    for eid in 0..=rows {
        live(&of_publisher(eid, 0).record());
    }
    let started = script.tickers.lock().unwrap().len();
    assert_eq!(started, wz_session_core::caps::MAX_ADVANCED_SOURCES);
    drop(live);
    drop(subscriber);
    let stopped = script
        .events()
        .iter()
        .filter(|e| *e == "stop ticker")
        .count();
    assert_eq!(stopped, started);
}

/// A source the sweep lets go of has its job stopped with it. Turned red by the sweep leaving the
/// job of a source it let go of running.
#[cfg(feature = "advanced-retention")]
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[cfg(any(
    feature = "periodic-jobs-per-source",
    not(feature = "periodic-jobs-at-declare")
))]
#[test]
fn the_sweep_stops_the_job_of_a_source_it_lets_go_of() {
    let script = Script::new(1);
    let options = jobs_per_source(AdvancedContract::ZenohPico)
        .with_recovery(RecoveryConfig::new().with_retention_period(Duration::from_secs(60)));
    let (_subscriber, _delivered, _misses) = recording(&script, options);
    assert_eq!(
        script.events(),
        ["declare subscriber demo/data", "start ticker 60000"]
    );
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    assert_eq!(script.tickers.lock().unwrap().len(), 2);
    script.now.store(10 * 60 * 1000, Ordering::SeqCst);
    assert!(script.tick(0), "the sweep");
    assert!(script.events().iter().any(|e| e == "stop ticker"));
    assert!(!script.tick(1), "the source's job runs no more");
}

/// A build without the sweep of the sources that went away (`advanced-retention`, off in the
/// zenoh-pico preset) starts no retention job: a recovering subscriber that asks for no periodic
/// re-ask is declared on an engine that runs no periodic jobs. Turned red by the retention job's
/// start compiled into that build (`EngineSubscriber::declare_over`).
#[cfg(not(feature = "advanced-retention"))]
#[test]
fn a_build_without_the_sweep_starts_no_retention_job() {
    let script = Script::new(1);
    script.no_tickers.store(true, Ordering::SeqCst);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new().with_retention_period(Duration::from_secs(60)));
    let (subscriber, _delivered, _misses) = recording(&script, options);
    assert_eq!(script.events(), ["declare subscriber demo/data"]);
    drop(subscriber);
    assert_eq!(
        script.events(),
        ["declare subscriber demo/data", "retract demo/data"]
    );
}

/// The startup get is issued after the live subscription, holds the live samples until it ends,
/// and delivers the history first.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn the_startup_get_holds_live_samples_until_the_history_is_in() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new())
        .with_history(HistoryConfig::new().max_samples(8));
    let (_subscriber, delivered, _misses) = recording(&script, options);
    let declared = events_of(&[
        (false, "declare subscriber demo/data"),
        (true, "start ticker 3600000"),
        (false, "get demo/data/@adv/**"),
    ]);
    assert_eq!(script.events()[..declared.len()], declared[..]);
    assert_eq!(script.gets.lock().unwrap()[0].parameters, "_max=8;_anyke");

    let mut live = script.callback(0);
    live(&sample(2, 12).record());
    assert!(
        delivered.lock().unwrap().is_empty(),
        "held while the history is out"
    );
    assert_eq!(
        script.gets.lock().unwrap()[1].parameters,
        "_sn=..;_anyke",
        "the held sample asks its source"
    );
    script.reply(0, 0, &reply(0, 10));
    script.reply(0, 0, &reply(1, 11));
    script.end_leg(0, 0);
    assert!(
        delivered.lock().unwrap().is_empty(),
        "the source's own get is still out"
    );
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12]);
}

/// What comes to a subscriber of a publisher whose history two gets bring.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Comes {
    /// The sample of a number, of the get in a place.
    Reply(usize, u32),
    /// The end of the get in a place.
    End(usize),
    /// The live sample that follows the history.
    Live,
}

/// Call `each` with every order the parts of `runs` may come in, each run's own order kept.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
fn every_order(runs: &mut [&[Comes]], so_far: &mut Vec<Comes>, each: &mut dyn FnMut(&[Comes])) {
    let mut over = true;
    for at in 0..runs.len() {
        let run = runs[at];
        if let Some((&next, rest)) = run.split_first() {
            over = false;
            runs[at] = rest;
            so_far.push(next);
            every_order(runs, so_far, each);
            so_far.pop();
            runs[at] = run;
        }
    }
    if over {
        each(so_far);
    }
}

/// A publisher whose history two gets bring, the one of every publisher's and the one its token
/// asked, is handed on whole and in order in whatever order their answers, their ends and a live
/// sample come, and what is held for a get that ends with no answer, as one of a publisher with no
/// cache or past its time does, goes on at its end. Turned red by a sample handed on as the
/// publisher's first while a get of it is out, which drops every older one held or on its way with no
/// miss told, or by one held past the last end.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn two_gets_of_one_history_hand_it_on_whole_in_every_order() {
    use Comes::{End, Live, Reply};
    let answers = |get: usize, answers: bool| {
        let mut run: Vec<Comes> = (0..3)
            .filter(|_| answers)
            .map(|sn| Reply(get, sn))
            .collect();
        run.push(End(get));
        run
    };
    let token = format!("demo/data/@adv/pub/{}/7/_", publisher_hex());
    let mut orders = 0;
    for (all, own, recovers) in [
        (true, true, false),
        (true, true, true),
        (true, false, false),
        (true, false, true),
        (false, true, false),
        (false, true, true),
        (false, false, false),
        (false, false, true),
    ] {
        let (of_all, of_own) = (answers(0, all), answers(1, own));
        let mut runs: [&[Comes]; 3] = [&of_all, &of_own, &[Live]];
        every_order(&mut runs, &mut Vec::new(), &mut |order| {
            orders += 1;
            let script = Script::new(1);
            let mut options = AdvancedSubscriberOptions::new()
                .with_history(HistoryConfig::new().detect_late_publishers());
            if recovers {
                options = options.with_recovery(RecoveryConfig::new());
            }
            let (_subscriber, delivered, misses) = recording(&script, options);
            script.token_callback(0)(LivelinessSample {
                kind: LivelinessSampleKind::Put,
                keyexpr: &token,
                token_id: 1,
            });
            assert_eq!(script.get_count(), 2, "CONTROL: the publisher's own get");
            for &comes in order {
                match comes {
                    Reply(get, sn) => script.reply(get, 0, &reply(sn, sn as u8)),
                    End(get) => script.end_leg(get, 0),
                    Live => script.callback(0)(&sample(3, 3).record()),
                }
            }
            // A get the live sample asked, whose cache has no more to say.
            for get in script.gets_out().collect::<Vec<_>>() {
                script.end_leg(get, 0);
            }
            let whole: &[u8] = if all || own { &[0, 1, 2, 3] } else { &[3] };
            assert_eq!(*delivered.lock().unwrap(), whole, "{order:?}");
            assert!(misses.lock().unwrap().is_empty(), "{order:?}");
        });
    }
    assert_eq!(orders, 2 * (630 + 30 + 30 + 6));
}

/// A publisher that appears after the subscriber joined has its cache recovered, through the
/// liveliness subscription that replays the tokens already alive.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_late_publisher_has_its_cache_recovered() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new())
        .with_history(HistoryConfig::new().detect_late_publishers());
    let (_subscriber, delivered, _misses) = recording(&script, options);
    assert_eq!(
        script.liveliness.lock().unwrap()[0].1,
        "demo/data/@adv/pub/**"
    );
    assert!(
        script.liveliness.lock().unwrap()[0].2,
        "the tokens alive are replayed"
    );

    // The startup get ends with nothing; then a publisher's token arrives.
    script.end_leg(0, 0);
    let token = format!("demo/data/@adv/pub/{}/7/_", publisher_hex());
    let mut sink = script.token_callback(0);
    sink(LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &token,
        token_id: 1,
    });
    assert_eq!(script.get_count(), 2);
    assert_eq!(
        script.gets.lock().unwrap()[1].keyexpr,
        crate::advanced_ke::recovery_get_ke("demo/data", &publisher_hex(), 7)
    );
    script.reply(1, 0, &reply(0, 10));
    script.reply(1, 0, &reply(1, 11));
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11]);

    // The same token again while it is in no get asks again; a departure asks nothing.
    sink(LivelinessSample {
        kind: LivelinessSampleKind::Delete,
        keyexpr: &token,
        token_id: 1,
    });
    assert_eq!(script.get_count(), 2);
}

/// A hole a history leaves is asked for as the get ends, whether the startup get left it or a
/// publisher's met again, and told only once nobody has it. Turned red by an end that gives it up
/// unasked (`State::next_hole` in the one, `Run::ask_after` in the other).
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_hole_a_history_leaves_is_asked_for_as_the_get_ends() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new())
        .with_history(HistoryConfig::new().detect_late_publishers());
    let (_subscriber, delivered, misses) = recording(&script, options);
    let asked = |n: usize| script.gets.lock().unwrap()[n].stated.clone();
    script.reply(0, 0, &reply(0, 10));
    script.reply(0, 0, &reply(2, 12));
    script.end_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [10]);
    assert_eq!(script.get_count(), 2);
    assert_eq!(asked(1), "_sn=1..");
    script.reply(1, 0, &reply(1, 11));
    script.reply(1, 0, &reply(2, 12));
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12]);

    script.token_callback(0)(LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
        token_id: 1,
    });
    script.reply(2, 0, &reply(5, 15));
    script.end_leg(2, 0);
    assert_eq!(script.get_count(), 4);
    assert_eq!(asked(3), "_sn=3..");
    assert!(misses.lock().unwrap().is_empty());
    script.reply(3, 0, &reply(4, 14));
    script.end_leg(3, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 14, 15]);
    assert_eq!(*misses.lock().unwrap(), [1], "3 was asked for and is gone");
    assert_eq!(script.get_count(), 4);
}

/// The one reader of the `@adv` key refuses a key whose id part is missing or is not a number, and
/// neither the heartbeat arm nor the late-publisher arm asks anything for one; a numbered key asks
/// in each. Turned red by an arm that reads the key apart from the reader and accepts what it
/// refuses.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn an_adv_key_without_a_numbered_id_asks_nothing_in_either_arm() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new().with_heartbeat())
        .with_history(HistoryConfig::new().detect_late_publishers());
    let (_subscriber, _delivered, _misses) = recording(&script, options);
    // The startup get ends with nothing.
    script.end_leg(0, 0);
    let asked = script.get_count();
    let refused = [
        format!("demo/data/@adv/pub/{}", publisher_hex()),
        format!("demo/data/@adv/pub/{}/seven/_", publisher_hex()),
    ];
    let mut tokens = script.token_callback(0);
    let mut heartbeat = script.callback(1);
    for keyexpr in &refused {
        tokens(LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: keyexpr.as_str(),
            token_id: 1,
        });
        let mut beacon = Sample::new_put(
            keyexpr.clone(),
            z_serialize::<u32>(&4).expect("a test runs under no serialization quota"),
        );
        beacon.source_info = None;
        heartbeat(&beacon.record());
        assert_eq!(script.get_count(), asked, "{keyexpr} asks nothing");
    }
    // CONTROL: a key with a numbered id asks in each arm, each for a publisher of its own.
    let mut beacon = Sample::new_put(
        format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
        z_serialize::<u32>(&4).expect("a test runs under no serialization quota"),
    );
    beacon.source_info = None;
    heartbeat(&beacon.record());
    assert_eq!(
        script.get_count(),
        asked + 1,
        "the beacon asks for its range"
    );
    let numbered = format!("demo/data/@adv/pub/{}/8/_", publisher_hex());
    tokens(LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &numbered,
        token_id: 2,
    });
    assert_eq!(script.get_count(), asked + 2, "the token asks its cache");
}

/// A subscriber under zenoh-pico's contract reads a publisher's key in each arm as zenoh-pico
/// does, and asks a source's cache on the key zenoh-pico writes: zenoh's text of the zid, the id 0
/// and the zid of zero bytes ask nothing in either arm, and zenoh-pico's text asks in each, the
/// get's key spelling the zid in 32 digits. Turned red by an arm that reads with zenoh's reader
/// under this contract, or a get key written in zenoh's text.
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[test]
fn a_zenoh_pico_subscriber_reads_and_asks_in_zenoh_picos_text_in_each_arm() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new().with_heartbeat())
        .with_history(HistoryConfig::new().detect_late_publishers())
        .with_contract(AdvancedContract::ZenohPico);
    let (_subscriber, _delivered, _misses) = recording(&script, options);
    // The startup get ends with nothing.
    script.end_leg(0, 0);
    let asked = script.get_count();
    let wide = String::from_utf8(wz_session_core::zid_hex::wide_hex(&[0x02]).to_vec())
        .expect("hex digits");
    let refused = [
        "demo/data/@adv/pub/2/7/_".to_owned(),
        format!("demo/data/@adv/pub/{wide}/0/_"),
        "demo/data/@adv/pub/00000000000000000000000000000000/7/_".to_owned(),
    ];
    let mut tokens = script.token_callback(0);
    let mut heartbeat = script.callback(1);
    for keyexpr in &refused {
        tokens(LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: keyexpr.as_str(),
            token_id: 1,
        });
        let mut beacon = Sample::new_put(
            keyexpr.clone(),
            z_serialize::<u32>(&4).expect("a test runs under no serialization quota"),
        );
        beacon.source_info = None;
        heartbeat(&beacon.record());
        assert_eq!(script.get_count(), asked, "{keyexpr} asks nothing");
    }
    let mut beacon = Sample::new_put(
        format!("demo/data/@adv/pub/{wide}/7/_"),
        z_serialize::<u32>(&4).expect("a test runs under no serialization quota"),
    );
    beacon.source_info = None;
    heartbeat(&beacon.record());
    assert_eq!(
        script.get_count(),
        asked + 1,
        "the beacon asks for its range"
    );
    assert_eq!(
        script.gets.lock().unwrap()[asked].keyexpr,
        crate::advanced_ke::recovery_get_ke("demo/data", &wide, 7)
    );
    let numbered = format!("demo/data/@adv/pub/{wide}/8/_");
    tokens(LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &numbered,
        token_id: 2,
    });
    assert_eq!(script.get_count(), asked + 2, "the token asks its cache");
    assert_eq!(
        script.gets.lock().unwrap()[asked + 1].keyexpr,
        crate::advanced_ke::recovery_get_ke("demo/data", &wide, 8)
    );
}

/// A subscriber of every entity holds one count of its engine, which it retracts all of them on,
/// and gives it back when it goes: its entities and its jobs are rows of the engine's tables, which
/// hold no count of their own.
///
/// # Control
///
/// An entity or a job that keeps a count of the engine of its own reds the first assertion.
#[test]
fn a_subscriber_holds_one_count_of_its_engine_for_every_entity() {
    let script = Script::new(1);
    let engine = engine(&script);
    let before = Arc::strong_count(&script);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new().with_heartbeat())
        .with_history(HistoryConfig::new().detect_late_publishers())
        .with_subscriber_detection(SubscriberDetection::new());
    let subscriber = EngineSubscriber::declare(&engine, "demo/data", options, |_| {})
        .expect("a subscriber of every entity declares");
    assert_eq!(
        Arc::strong_count(&script) - before,
        1,
        "one count, the subscriber's, for its four entities and its jobs"
    );
    drop(subscriber);
    assert_eq!(
        Arc::strong_count(&script),
        before,
        "given back with the subscriber"
    );
}

/// The detection token is declared last, named with the subscriber's own identity, and the
/// entities retract in the tokio runtime's order.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn the_detection_token_is_last_and_the_entities_retract_in_order() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new().with_heartbeat())
        .with_history(HistoryConfig::new().detect_late_publishers())
        .with_subscriber_detection(SubscriberDetection::new());
    let (subscriber, _delivered, _misses) = recording(&script, options);
    let id = subscriber.id();
    let token = crate::advanced_ke::subscriber_adv_ke(
        "demo/data",
        &wz_session_core::zid_hex::zid_to_zenoh_hex(id.zid()),
        id.eid(),
        None,
    );
    let declared = script.events();
    assert_eq!(declared.last().unwrap(), &format!("declare token {token}"));
    assert_eq!(
        declared
            .iter()
            .position(|e| e == "declare liveliness demo/data/@adv/pub/**")
            .unwrap()
            + 1,
        declared
            .iter()
            .position(|e| e == "declare subscriber demo/data/@adv/pub/**")
            .unwrap(),
        "the heartbeat subscription follows the late-publisher one"
    );

    script.events.lock().unwrap().clear();
    drop(subscriber);
    assert_eq!(
        script.events(),
        events_of(&[
            (false, "retract demo/data"),
            (true, "stop ticker"),
            (false, "retract demo/data/@adv/pub/**"),
            (false, "retract demo/data/@adv/pub/**"),
            (false, "retract token"),
        ]),
        "the subscription, the retention job, the two liveliness-order subscriptions, the token"
    );
}

/// In the background nothing is retracted and nothing is stopped, and the subscription stands as
/// its declarer named it.
///
/// # Control
///
/// A background that lets an entity retract reds the empty event list; a declaration that names
/// the subscription by anything but its declarer reds the wire's names.
#[test]
fn a_background_subscriber_retracts_nothing() {
    struct Aliased;
    impl Declarer<Arc<wz_capi_port::PortEngine>> for Aliased {
        fn entity(
            &self,
            engine: &Arc<wz_capi_port::PortEngine>,
            keyexpr: &str,
            role: EntityRole,
            order: ListenerAsk<wz_capi_port::OrderCallback>,
        ) -> Result<EntityRow, HostError> {
            if role != EntityRole::Subscriber {
                return Declarer::entity(&Literal, engine, keyexpr, role, order);
            }
            engine
                .declare_entity_on_wire(
                    keyexpr,
                    WireKey::aliased(5, Some("/data".into())),
                    None,
                    order,
                )
                .map(|declared| declared.id)
                .map_err(HostError::Declined)
        }
    }
    let given = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let script = Script::new(1);
    // SAFETY: `core` is free and outlives the subscriber and every holder of its part; `given`
    // outlives the give-back.
    let lent = unsafe {
        LentCore::new(
            core::ptr::NonNull::from(&mut core),
            count_given_back,
            given_back_into(&given),
        )
    };
    let mut place = core::mem::MaybeUninit::<EngineSubscriber>::uninit();
    EngineSubscriber::declare_in(
        &mut place,
        &engine(&script),
        "demo/data",
        &AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new()),
        &Aliased,
        Callbacks {
            on_sample: OnSample::boxed(Box::new(|_: Delivery<'_>| {})),
            scope: None,
        },
        lent,
    )
    .expect("the subscriber declares by its declarer");
    // SAFETY: the declaration wrote the subscriber in `place`, which is read out of it once.
    let subscriber = unsafe { place.assume_init_read() };
    {
        let subscriptions = script.subscriptions.lock().unwrap();
        let (_, keyexpr, wire, _, _) = &subscriptions[0];
        assert_eq!(
            wire.names_in(keyexpr),
            (5, Some("/data")),
            "named as its declarer named it"
        );
    }
    script.events.lock().unwrap().clear();
    subscriber.background();
    assert_eq!(script.events(), Vec::<String>::new());
}

/// Each entity is declared in its own role through the declarer the host is handed, in zenoh-pico's
/// order and on the key the host derives for it, and the identity is the subscription's.
///
/// # Control
///
/// Declaring the heartbeat subscription in the subscriber's role, or the token on the literal path
/// past the declarer, reds the list.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn each_entity_is_declared_in_its_own_role_by_the_declarer() {
    #[derive(Default)]
    struct Named(Mutex<Vec<(&'static str, String)>>);
    impl Named {
        fn note(&self, method: &'static str, keyexpr: &str) {
            self.0.lock().unwrap().push((method, keyexpr.to_owned()));
        }
    }
    impl Declarer<Arc<wz_capi_port::PortEngine>> for Named {
        fn entity(
            &self,
            engine: &Arc<wz_capi_port::PortEngine>,
            keyexpr: &str,
            role: EntityRole,
            order: ListenerAsk<wz_capi_port::OrderCallback>,
        ) -> Result<EntityRow, HostError> {
            let role_name = match role {
                EntityRole::Subscriber => "subscriber",
                EntityRole::Heartbeat => "heartbeat",
                EntityRole::LatePublishers => "late_publishers",
                EntityRole::Token => "token",
            };
            self.note(role_name, keyexpr);
            Declarer::entity(&Literal, engine, keyexpr, role, order)
        }
    }
    let named = Named::default();
    let given = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let script = Script::new(1);
    // SAFETY: `core` is free and outlives the subscriber and every holder of its part; `given`
    // outlives the give-back.
    let lent = unsafe {
        LentCore::new(
            core::ptr::NonNull::from(&mut core),
            count_given_back,
            given_back_into(&given),
        )
    };
    let mut place = core::mem::MaybeUninit::<EngineSubscriber>::uninit();
    let id = EngineSubscriber::declare_in(
        &mut place,
        &engine(&script),
        "demo/data",
        &AdvancedSubscriberOptions::new()
            .with_recovery(RecoveryConfig::new().with_heartbeat())
            .with_history(HistoryConfig::new().detect_late_publishers())
            .with_subscriber_detection(SubscriberDetection::new()),
        &named,
        Callbacks {
            on_sample: OnSample::boxed(Box::new(|_: Delivery<'_>| {})),
            scope: None,
        },
        lent,
    )
    .expect("the subscriber declares by its declarer")
    .id();
    // SAFETY: the declaration wrote the subscriber in `place`, which is read out of it once.
    drop(unsafe { place.assume_init_read() });
    let token = crate::advanced_ke::subscriber_adv_ke(
        "demo/data",
        &wz_session_core::zid_hex::zid_to_zenoh_hex(id.zid()),
        id.eid(),
        None,
    );
    assert_eq!(
        *named.0.lock().unwrap(),
        vec![
            ("subscriber", "demo/data".to_owned()),
            ("late_publishers", "demo/data/@adv/pub/**".to_owned()),
            ("heartbeat", "demo/data/@adv/pub/**".to_owned()),
            ("token", token),
        ]
    );
}

/// A declaration refused at its third entity retracts the two that stood before it, through the
/// one refusal path its sequence has, and declares nothing after: the subscription, then the
/// heartbeat subscription, then the token, which is refused. Turned red by an entity left declared
/// (a step that writes its row after a step that can still refuse, or a refusal that returns past
/// the rows), or one declared after the refusal.
#[test]
fn a_declaration_refused_at_its_third_entity_retracts_the_two_before_it() {
    /// Declares each entity on its literal key until its third, which it refuses.
    #[derive(Default)]
    struct ThirdRefused(AtomicU64);
    impl Declarer<Arc<wz_capi_port::PortEngine>> for ThirdRefused {
        fn entity(
            &self,
            engine: &Arc<wz_capi_port::PortEngine>,
            keyexpr: &str,
            role: EntityRole,
            order: ListenerAsk<wz_capi_port::OrderCallback>,
        ) -> Result<EntityRow, HostError> {
            if self.0.fetch_add(1, Ordering::SeqCst) == 2 {
                return Err(HostError::Refused("the third entity is refused"));
            }
            Declarer::entity(&Literal, engine, keyexpr, role, order)
        }
    }
    let declarer = ThirdRefused::default();
    let given = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let script = Script::new(1);
    // SAFETY: `core` is free and outlives the declaration and every holder of its part; `given`
    // outlives the give-back.
    let lent = unsafe {
        LentCore::new(
            core::ptr::NonNull::from(&mut core),
            count_given_back,
            given_back_into(&given),
        )
    };
    let mut place = core::mem::MaybeUninit::<EngineSubscriber>::uninit();
    let refused = EngineSubscriber::declare_in(
        &mut place,
        &engine(&script),
        "demo/data",
        &AdvancedSubscriberOptions::new()
            .with_recovery(RecoveryConfig::new().with_heartbeat())
            .with_subscriber_detection(SubscriberDetection::new()),
        &declarer,
        Callbacks {
            on_sample: OnSample::boxed(Box::new(|_: Delivery<'_>| {})),
            scope: None,
        },
        lent,
    )
    .map(|_| ());
    assert!(matches!(refused, Err(HostError::Refused(_))));
    assert_eq!(
        declarer.0.load(Ordering::SeqCst),
        3,
        "the sequence stops at its refusal"
    );
    let entities: Vec<String> = script
        .events()
        .into_iter()
        .filter(|event| event.starts_with("declare") || event.starts_with("retract"))
        .collect();
    assert_eq!(
        entities,
        [
            "declare subscriber demo/data",
            "declare subscriber demo/data/@adv/pub/**",
            "retract demo/data",
            "retract demo/data/@adv/pub/**",
        ],
        "the two that stood are retracted, the subscription first"
    );
    let jobs = |what: &str| {
        script
            .events()
            .iter()
            .filter(|e| e.starts_with(what))
            .count()
    };
    assert_eq!(
        jobs("start ticker"),
        jobs("stop ticker"),
        "every job stopped"
    );
    drop(script);
    assert_eq!(given.load(Ordering::SeqCst), 1, "the core goes back once");
}

/// What is refused before anything is declared.
#[test]
fn what_is_refused_declares_nothing() {
    let script = Script::new(1);
    let declare = |options: AdvancedSubscriberOptions| {
        EngineSubscriber::declare(&engine(&script), "demo/data", options, |_| {}).map(|_| ())
    };
    assert_eq!(
        declare(AdvancedSubscriberOptions::new().with_history(HistoryConfig::new().max_samples(0))),
        Err(HostError::HistoryBoundZero {
            knob: "max_samples"
        })
    );
    assert_eq!(
        declare(AdvancedSubscriberOptions::new().with_history(HistoryConfig::new().max_age(0.0))),
        Err(HostError::HistoryBoundZero { knob: "max_age" })
    );
    script.closed.store(true, Ordering::SeqCst);
    assert!(matches!(
        declare(AdvancedSubscriberOptions::new()),
        Err(HostError::Declined(Refusal::Closed))
    ));
    assert!(script.events().is_empty());
}

/// A session with no declaration id left refuses the subscription, and the subscriber is
/// refused with it rather than left without its live subscription.
#[test]
fn a_session_with_no_id_left_refuses_the_subscriber() {
    let script = Script::new(1);
    script.ids_spent.store(true, Ordering::SeqCst);
    let refused = EngineSubscriber::declare(
        &engine(&script),
        "demo/data",
        AdvancedSubscriberOptions::new(),
        |_| {},
    )
    .map(|_| ());
    assert_eq!(refused, Err(HostError::IdsExhausted));
    assert!(script.events().is_empty(), "nothing was declared");
    assert!(script.subscriptions.lock().unwrap().is_empty());
}

/// A subscriber's identity is its engine's zid as the handshake carries it, read from the
/// engine and not from the padded form a C ABI's id holds.
#[test]
fn a_subscriber_is_named_by_its_engines_session_zid() {
    let script = Script::new(1);
    let declared = EngineSubscriber::declare(
        &engine(&script),
        "demo/data",
        AdvancedSubscriberOptions::new(),
        |_| {},
    )
    .expect("the scripted engine declares");
    assert_eq!(declared.id().zid(), &ZID[..]);
}

/// A subscriber whose shared part, or whose span to hold samples back in, the heap has no room for is
/// refused as that, and the callback it was handed is let go of with the refusal. Turned red by a
/// declaration that answers the heap's refusal by ending the program, or that keeps the callback
/// past it.
#[test]
fn a_subscriber_the_heap_has_no_room_for_is_refused() {
    let script = Script::new(1);
    let engine = engine(&script);
    let held = Arc::new(());
    let shared = core::alloc::Layout::new::<super::Shared<Arc<wz_capi_port::PortEngine>>>();
    let span = core::alloc::Layout::new::<super::PendingSpan>();
    for block in [shared, span] {
        let in_callback = Arc::clone(&held);
        let refused = crate::test_alloc::refusing(block, || {
            EngineSubscriber::declare(
                &engine,
                "demo/data",
                AdvancedSubscriberOptions::new(),
                move |_| assert!(Arc::strong_count(&in_callback) > 0),
            )
        });
        assert_eq!(refused.err(), Some(HostError::NoRoom), "{block:?}");
        assert_eq!(Arc::strong_count(&held), 1, "the callback was let go of");
    }
    let declared = EngineSubscriber::declare(
        &engine,
        "demo/data",
        AdvancedSubscriberOptions::new(),
        |_| {},
    );
    assert!(declared.is_ok(), "CONTROL: a heap with room declares it");
}

/// A subscriber made in a core its host lent, with no memory to hold samples back in beside it, is
/// refused where the heap has no room for that, and its core goes back once with its callback let go
/// of. Turned red by a refusal that ends the program, or that keeps the core.
#[test]
fn a_lent_core_goes_back_where_the_heap_has_no_room_to_hold_back_in() {
    let given = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let script = Script::new(1);
    let engine = engine(&script);
    let held = Arc::new(());
    let in_callback = Arc::clone(&held);
    // SAFETY: `core` is free and outlives the declaration; `given` outlives the give-back.
    let lent = unsafe {
        LentCore::new(
            core::ptr::NonNull::from(&mut core),
            count_given_back,
            given_back_into(&given),
        )
    };
    let callbacks = Callbacks {
        on_sample: OnSample::boxed(Box::new(move |_: Delivery<'_>| {
            assert!(Arc::strong_count(&in_callback) > 0)
        })),
        scope: None,
    };
    let mut place = core::mem::MaybeUninit::<EngineSubscriber>::uninit();
    let span = core::alloc::Layout::new::<super::PendingSpan>();
    let refused = crate::test_alloc::refusing(span, || {
        EngineSubscriber::declare_in(
            &mut place,
            &engine,
            "demo/data",
            &AdvancedSubscriberOptions::new(),
            &Literal,
            callbacks,
            lent,
        )
        .map(|_| ())
    });
    assert_eq!(refused, Err(HostError::NoRoom));
    assert_eq!(given.load(Ordering::SeqCst), 1, "the core went back once");
    assert_eq!(Arc::strong_count(&held), 1, "the callback was let go of");
}

// ---------------------------------------------------------------------------------------------
// What asking a get and subscribing take of the heap. The crate's other lib tests run beside these
// on libtest's other threads and allocate as they please; the count is of the thread a test runs
// on (a thread-local cell the allocator bumps), and a window opens and closes on that thread with
// nothing handed to another in between, so what the others allocate never reaches it
// (`crate::test_alloc`).
/// A subscriber's shared part on the scripted engine with its startup get counted in flight,
/// recording what it delivers into `delivered`.
fn shared_on(
    script: &Arc<Script>,
    delivered: &Arc<Mutex<Vec<u8>>>,
) -> &'static super::Shared<Arc<wz_capi_port::PortEngine>> {
    shared_on_key(script, delivered, "demo/data")
}

/// [`shared_on`] subscribing to `base`.
fn shared_on_key(
    script: &Arc<Script>,
    delivered: &Arc<Mutex<Vec<u8>>>,
    base: &str,
) -> &'static super::Shared<Arc<wz_capi_port::PortEngine>> {
    let hold_back = super::HoldBack::heap().expect("the test's heap has room");
    shared_holding_back_in(script, delivered, base, hold_back)
}

/// [`shared_on_key`] holding samples back in `hold_back`.
fn shared_holding_back_in(
    script: &Arc<Script>,
    delivered: &Arc<Mutex<Vec<u8>>>,
    base: &str,
    hold_back: super::HoldBack,
) -> &'static super::Shared<Arc<wz_capi_port::PortEngine>> {
    let d = Arc::clone(delivered);
    let on_sample = OnSample::boxed(Box::new(move |s: Delivery<'_>| {
        d.lock().unwrap().push(first_byte(&s))
    }));
    let handle = Arc::downgrade(&engine(script));
    let base_keyexpr = base;
    let layout = core::alloc::Layout::new::<super::Shared<Arc<wz_capi_port::PortEngine>>>();
    // SAFETY: a part is never of size zero.
    let place = core::ptr::NonNull::new(unsafe { std::alloc::alloc_zeroed(layout) })
        .expect("the test's heap")
        .cast::<super::Shared<Arc<wz_capi_port::PortEngine>>>();
    // SAFETY: the block is zero, valid for one `Shared`, holding none, never moved; the column's let-go
    // frees it, as a declaration's part is freed.
    unsafe {
        super::Shared::write_in(
            place,
            handle,
            hold_back,
            // Written as the host writes it: retransmitting, the startup get in flight, no
            // bound on the samples held back for it.
            |cell, hold| {
                State::write_in(
                    cell,
                    hold,
                    super::host_out(place),
                    true,
                    1,
                    usize::MAX,
                    false,
                    crate::advanced_contract::AdvancedContract::default(),
                )
            },
            on_sample,
            None,
            base_keyexpr,
            Locality::SessionLocal,
            1_000,
            crate::advanced_contract::AdvancedContract::default(),
            super::PlaceBack::Boxed,
        );
    }
    // SAFETY: the part stands until the script lets its column go, which the test makes no
    // earlier than its last read of it.
    let shared: &'static super::Shared<Arc<wz_capi_port::PortEngine>> = unsafe { place.as_ref() };
    // The machine is the column of a row of the script's, as a declaration makes it.
    let row = EntityRow::by_id(u32::try_from(script.take_id()).expect("a small id"));
    shared.row.store(row.bits(), Ordering::SeqCst);
    super::attach_machine(&engine(script), shared, row).expect("the script holds columns");
    shared
}

/// A get's end runs the finish the tag its row kept names, which reads the same finish back, a
/// source's tag kept whole. Turned red by a tag that drops the kind's bit or the source's, or
/// reads them back at another place (`Finish::tag`, `Finish::of_tag`).
#[test]
fn a_gets_end_runs_the_finish_its_tag_names() {
    let source = super::super::state::SourceTag::of_word(3);
    for finish in [
        super::Finish::History,
        super::Finish::Source(source),
        super::Finish::Again(source),
    ] {
        for need in [0, 1, (1 << super::NEED_BITS) - 1] {
            let tag = finish.tag(need);
            assert_eq!(super::Finish::of_tag(tag), finish);
            assert_eq!(super::Finish::need_of_tag(tag), need);
        }
    }
    assert_ne!(
        super::Finish::History.tag(0),
        super::Finish::Source(source).tag(0),
        "the kind is in the tag"
    );
}

/// A get's one callback, a reply keyed outside the subscription and the get's end take no memory:
/// the callback names the subscriber's part, which the engine holds for the get its column owns,
/// and carries the finish as its tag, and its end runs the finish and lets nothing go. Turned red
/// by an end that lets the part go (`end_get`).
#[test]
fn a_gets_callback_and_its_end_take_no_memory() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let shared = shared_on(&script, &delivered);
    let outside = InboundReply {
        keyexpr_literal: "other/data".into(),
        ..reply(0, 10)
    };

    let before = allocations();
    let part = shared.place();
    // SAFETY: the context is the part, which the script's column holds past the get, as the
    // engine's hold does for one `issue_get` makes.
    let callback = unsafe {
        ReplyCallback::of_owner(
            super::on_reply::<Arc<wz_capi_port::PortEngine>>,
            part,
            super::Finish::History.tag(0),
            super::end_get::<Arc<wz_capi_port::PortEngine>>,
        )
    };
    callback.call(&outside.record());
    drop(callback);
    let during = allocations() - before;

    assert_eq!(during, 0, "asking and ending a get allocates nothing");
    assert_eq!(
        Arc::strong_count(&delivered),
        2,
        "the get's end let no part go"
    );
    assert!(
        delivered.lock().unwrap().is_empty(),
        "a reply keyed outside is dropped"
    );
}

/// The subscriber's own subscription callback is made over its part and takes no memory, and its
/// drop lets nothing go: the column the engine holds for the row keeps the part. Turned red by a
/// callback whose drop lets the part go (`own_sink`'s let-go).
#[test]
fn the_subscribers_own_callback_takes_no_memory_and_no_count() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let shared = shared_on(&script, &delivered);

    let before = allocations();
    let sink = super::own_sink(shared, super::on_live::<Arc<wz_capi_port::PortEngine>>);
    let during = allocations() - before;

    assert_eq!(during, 0, "the callback allocates nothing");
    drop(sink);
    assert_eq!(Arc::strong_count(&delivered), 2, "its drop lets no part go");
}

/// The engine's column is the part's one owner: the part stands while the column does and goes,
/// its callbacks with it, as the row's retraction lets the column go. Turned red by a let-go that
/// drops nothing (`let_go_part`), or a part some other count keeps.
#[test]
fn the_engines_column_holds_the_part_until_its_row_goes() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let shared = shared_on(&script, &delivered);
    assert_eq!(
        Arc::strong_count(&delivered),
        2,
        "the part's callback stands"
    );
    let row = shared.row().expect("the column's row");
    script.undeclare_entity(row);
    assert_eq!(
        Arc::strong_count(&delivered),
        1,
        "the row's retraction let the part go, its callback with it"
    );
}

/// A get the engine refuses, as one whose table of gets is full, is over before it starts: its
/// callback is let go of within the call, which runs the finish its tag names and hands on what
/// the history held back. Turned red by a refused get whose end runs no finish.
#[test]
fn a_get_the_engine_refuses_ends_at_once() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let shared = shared_on(&script, &delivered);
    script.gets_refused.store(true, Ordering::SeqCst);
    super::walk(shared.walker(), Entry::Sample(&sample(0, 10).record()));
    assert_eq!(
        script.get_count(),
        0,
        "the source's get the held sample asks is refused"
    );
    assert!(
        delivered.lock().unwrap().is_empty(),
        "a live sample is held while the history is in flight"
    );

    super::issue_get(
        shared,
        "demo/data/@adv/**",
        QueryAsk::PLAIN,
        super::Finish::History,
    );

    assert_eq!(script.get_count(), 0, "no get is held by the engine");
    assert_eq!(
        *delivered.lock().unwrap(),
        [10],
        "the history's end handed on what it held"
    );
}

/// Make `walk` with every get `script`'s engine is asked refused, then let gets go out again.
fn with_gets_refused(script: &Script, walk: impl FnOnce()) {
    script.gets_refused.store(true, Ordering::SeqCst);
    walk();
    script.gets_refused.store(false, Ordering::SeqCst);
}

/// The uhlc token of the test's publisher, its zid in the text of the contract the image reads.
fn timestamped_token() -> String {
    let mut token = String::new();
    crate::advanced_ke::write_entity_adv_ke(
        &mut token,
        crate::advanced_contract::AdvancedContract::default(),
        "demo/data",
        crate::advanced_ke::KE_ADV_PUB,
        &[0x02],
        None,
        None,
    );
    token
}

/// A recovery get the engine refuses ends within its asking, inside the walk that asked it: the
/// source gives up its hole and hands on what it held back, the hole told, as zenoh-pico's get
/// whose closure is let go of at once does, and the next sample follows with no get. Turned red by
/// a get's end walked inside a walk that is dropped or kept back (`walk_machine`), which leaves 12
/// held.
#[test]
fn a_recovery_get_the_engine_refuses_gives_up_its_hole_at_once() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());
    let (_subscriber, delivered, misses) = recording(&script, options);
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    with_gets_refused(&script, || live(&sample(2, 12).record()));
    assert_eq!(script.get_count(), 0, "the refused get went not out");
    assert_eq!(*delivered.lock().unwrap(), [10, 12], "the hole given up");
    assert_eq!(*misses.lock().unwrap(), [1], "and told");
    live(&sample(3, 13).record());
    assert_eq!(*delivered.lock().unwrap(), [10, 12, 13]);
    assert_eq!(script.get_count(), 0, "13 follows 12 with no hole");
}

/// The session of the many publishers. Every bit an arena marks a block free by is set in it, and a
/// size past the arena's, so a block's head overwritten by it is read as such.
const THEIR_SESSION: [u8; 16] = [0xA5; 16];

/// The sample `sn` of the publisher `eid`.
fn of_publisher(eid: u32, sn: u32) -> Sample {
    let mut sample = Sample::new_put("demo/data", vec![0]);
    sample.source_info = Some(SourceInfo::new(&THEIR_SESSION, eid, sn));
    sample
}

/// A cache's reply with the sample `sn` of the publisher `eid`, its payload `v`.
fn reply_of(eid: u32, sn: u32, v: u8) -> InboundReply {
    let mut reply = reply(sn, v);
    if let InboundReplyBody::Put { source_info, .. } = &mut reply.body {
        *source_info = Some(SourceInfo::new(&THEIR_SESSION, eid, sn));
    }
    reply
}

/// A recovering subscriber on an engine of `rows` rows for gets, with what was delivered, by
/// publisher and number, and the holes told, by publisher and size.
struct Many {
    script: Arc<Script>,
    _subscriber: EngineSubscriber<Arc<wz_capi_port::PortEngine>>,
    delivered: Arc<Mutex<Vec<(u32, u32)>>>,
    missed: Arc<Mutex<Vec<(u32, u32)>>>,
}

impl Many {
    fn over(rows: usize) -> Self {
        let options = AdvancedSubscriberOptions::new();
        Self::declared(rows, options.with_recovery(RecoveryConfig::new()))
    }

    /// [`Self::over`] with a subscriber of `options`.
    fn declared(rows: usize, options: AdvancedSubscriberOptions) -> Self {
        let script = Script::new(1);
        *script.get_rows.lock().unwrap() = Some(rows);
        script.tells_room.store(true, Ordering::SeqCst);
        let (delivered, missed) = <(Arc<Mutex<Vec<_>>>, Arc<Mutex<Vec<_>>>)>::default();
        let (d, m) = (Arc::clone(&delivered), Arc::clone(&missed));
        let subscriber = EngineSubscriber::declare_with_miss_listener(
            &engine(&script),
            "demo/data",
            options,
            move |s: Delivery<'_>| {
                s.with_view(|view| {
                    let of = view.source_info.expect("the test's samples are numbered");
                    d.lock().unwrap().push((of.eid(), of.sn()));
                });
            },
            move |miss: Miss| m.lock().unwrap().push((miss.source().eid(), miss.nb())),
        )
        .expect("the subscriber declares on the scripted engine");
        Self {
            script,
            _subscriber: subscriber,
            delivered,
            missed,
        }
    }

    /// Walk the sample `sn` of each publisher in `publishers`.
    fn send(&self, publishers: core::ops::Range<u32>, sn: u32) {
        let mut live = self.script.callback(0);
        for eid in publishers {
            live(&of_publisher(eid, sn).record());
        }
    }

    /// End every get out, each with sample 1 of its publisher where `answered` picks it, and tell
    /// the subscriber of the room: whether any was out.
    fn answer(&self, answered: impl Fn(u32) -> bool) -> bool {
        let out: Vec<usize> = self.script.gets_out().collect();
        for &get in &out {
            let key = self.script.gets.lock().unwrap()[get].keyexpr.clone();
            let mut chunks = key.rsplit('/').skip(1);
            let eid = chunks.next().and_then(|eid| eid.parse().ok());
            let eid: u32 = eid.expect("the publisher the get names");
            if answered(eid) {
                self.script.reply(get, 0, &reply_of(eid, 1, 0));
            }
            self.script.end_leg(get, 0);
            tell_room(&self.script, false);
        }
        !out.is_empty()
    }

    /// The numbers delivered of the publisher `eid`, in order.
    fn of(&self, eid: u32) -> Vec<u32> {
        let delivered = self.delivered.lock().unwrap();
        let of_it = delivered.iter().filter(|(of, _)| *of == eid);
        of_it.map(|&(_, sn)| sn).collect()
    }
}

/// Every publisher of a key that loses the same number has it recovered, or told as missed where no
/// cache answers, once each and in its order, however many publishers they are and however few gets
/// the engine has rows for: those refused are asked as rows come free. Turned red by a table whose
/// publishers past its rows take the rows of others, a hold-back that gives the wait up while the
/// gets are out, or a refused recovery given up at once.
#[test]
fn each_of_many_publishers_has_its_hole_recovered_or_told() {
    for publishers in [17, 40, 300] {
        let many = Many::over(24);
        many.send(0..publishers, 0);
        many.send(0..publishers, 2);
        assert_eq!(
            many.script.gets_out().count(),
            usize::try_from(publishers.min(24)).expect("a small count"),
            "CONTROL: the engine's rows are full"
        );
        // Every third publisher's cache has let its sample go.
        let answered = |eid: u32| !eid.is_multiple_of(3);
        while many.answer(answered) {}
        for eid in 0..publishers {
            let (numbers, holes): (&[u32], usize) = if answered(eid) {
                (&[0, 1, 2], 0)
            } else {
                (&[0, 2], 1)
            };
            assert_eq!(many.of(eid), numbers, "{publishers} publishers, {eid}");
            let missed = many.missed.lock().unwrap();
            let told = missed.iter().filter(|&&of| of == (eid, 1)).count();
            assert_eq!(told, holes, "{publishers} publishers, {eid}");
        }
        let holes = usize::try_from(publishers.div_ceil(3)).expect("a small count");
        assert_eq!(many.missed.lock().unwrap().len(), holes);
    }
}

/// A history that answers for many publishers, one after another, is handed on whole at its end,
/// each publisher's samples once and in order, where the first of them met past the subscriber's own
/// rows is met with samples held back already. Turned red by rows laid over the head of the block
/// they are taken in, which the arena reads as it lets the held samples beside it go.
#[test]
fn a_history_answered_for_many_publishers_is_handed_on_whole() {
    for publishers in [17, 40, 300] {
        for recovers in [false, true] {
            let mut options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
            if recovers {
                options = options.with_recovery(RecoveryConfig::new());
            }
            let many = Many::declared(24, options);
            for eid in 0..publishers {
                for sn in 0..3 {
                    many.script.reply(0, 0, &reply_of(eid, sn, 0));
                }
            }
            assert!(many.delivered.lock().unwrap().is_empty(), "CONTROL: held");
            many.script.end_leg(0, 0);
            for eid in 0..publishers {
                assert_eq!(many.of(eid), [0, 1, 2], "{publishers} publishers, {eid}");
            }
            many.send(0..publishers, 3);
            assert_eq!(many.of(publishers - 1), [0, 1, 2, 3], "and goes on live");
            assert!(many.missed.lock().unwrap().is_empty());
        }
    }
}

/// Recoveries answered while a history is out whose answers bring more publishers than the
/// subscriber's own rows, and after it, each fill their publisher's hole, and the history's samples
/// of the others follow at its end. Turned red as the test above is, or by a recovery's end that
/// reaches another row than its publisher's once there are more.
// A token of no readable id asks every publisher's history under zenoh's contract alone.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn recoveries_answered_while_a_history_brings_more_publishers_fill_their_holes() {
    for publishers in [17, 40, 300] {
        let options = AdvancedSubscriberOptions::new()
            .with_recovery(RecoveryConfig::new())
            .with_history(HistoryConfig::new().detect_late_publishers());
        let many = Many::declared(24, options);
        many.script.end_leg(0, 0);
        many.send(0..16, 0);
        many.send(0..16, 2);
        assert_eq!(many.script.get_count(), 17, "CONTROL: a recovery of each");
        many.script.token_callback(0)(LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: "demo/data/@adv/pub/zz/7/_",
            token_id: 1,
        });
        assert_eq!(many.script.get_count(), 18, "CONTROL: a history is out");
        let recover = |eid: u32| {
            let get = usize::try_from(eid).expect("a small count") + 1;
            many.script.reply(get, 0, &reply_of(eid, 1, 0));
            many.script.end_leg(get, 0);
        };
        for eid in 16..publishers {
            for sn in 0..3 {
                many.script.reply(17, 0, &reply_of(eid, sn, 0));
            }
            if eid == 16 {
                (0..8).for_each(recover);
            }
        }
        many.script.end_leg(17, 0);
        (8..16).for_each(recover);
        for eid in 0..publishers {
            assert_eq!(many.of(eid), [0, 1, 2], "{publishers} publishers, {eid}");
        }
        assert!(many.missed.lock().unwrap().is_empty());
    }
}

/// A program that undeclares the subscriber inside a sample its history's end hands on, the first of
/// a publisher past the subscriber's own rows, has its call back, and the hand-on it is inside of
/// goes on to its end in a part that stands until then. Turned red by a drain that reads a row or a
/// held sample the let-go took.
#[test]
fn an_undeclare_inside_a_history_of_many_publishers_returns() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    let (delivered, part) = undeclaring_of(&script, options, 48, drop);
    for v in 0..120u8 {
        script.reply(0, 0, &reply_of(u32::from(v / 3), u32::from(v % 3), v));
    }
    script.end_leg(0, 0);
    let handed: Vec<u8> = (0..120).collect();
    assert_eq!(*delivered.lock().unwrap(), handed);
    assert!(script.gets_over());
    assert!(retracted(&script, part));
}

/// While a publisher's recovery waits for a row, the samples of the others are delivered as they
/// come, and its own later ones after the hole, in order. Turned red by a wait that stops the walk
/// of what comes meanwhile.
#[test]
fn what_comes_while_a_recovery_waits_for_a_row_goes_on() {
    let many = Many::over(1);
    many.send(0..3, 0);
    many.send(0..2, 2);
    many.send(2..3, 1);
    many.send(1..2, 3);
    assert_eq!(many.of(2), [0, 1], "it has no hole");
    assert_eq!(many.of(1), [0], "CONTROL: its recovery waits");
    assert!(many.answer(|_| true));
    assert!(many.answer(|_| true));
    assert_eq!(many.of(0), [0, 1, 2]);
    assert_eq!(many.of(1), [0, 1, 2, 3]);
    assert!(many.missed.lock().unwrap().is_empty());
}

/// A recovery no row came for by the time its get would have ended is given up: its hole is told,
/// what was held for it goes on, and no get is asked for it later. A word that none came in time
/// does the same at once. Turned red by a recovery owed with no end, which holds a publisher's
/// samples for good.
#[test]
fn a_recovery_no_row_came_for_in_time_is_told_as_missed() {
    for told in [false, true] {
        let many = Many::over(1);
        many.send(0..3, 0);
        many.send(0..2, 2);
        let timeout = AdvancedSubscriberOptions::new().query_timeout;
        let timeout = u64::from(super::recovery_query_timeout_ms(timeout));
        many.script.now.fetch_add(timeout - 1, Ordering::SeqCst);
        many.send(2..3, 1);
        assert_eq!(many.of(1), [0], "CONTROL: it is not over yet");
        if told {
            tell_room(&many.script, true);
        } else {
            many.script.now.fetch_add(1, Ordering::SeqCst);
            many.send(2..3, 2);
        }
        assert_eq!(many.of(1), [0, 2]);
        assert_eq!(*many.missed.lock().unwrap(), [(1, 1)]);
        assert!(many.answer(|_| true));
        assert_eq!(many.script.get_count(), 1, "nothing is owed any more");
        assert_eq!(many.of(0), [0, 1, 2], "the get out went its own way");
    }
}

/// A late publisher's history get the engine refuses ends at once, which takes its source's mark
/// back, so the publisher's next token asks again. Turned red by a refused get whose end runs no
/// finish (`Finish::run`), which leaves the mark standing.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_late_publishers_get_the_engine_refuses_is_asked_again_by_its_next_token() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new())
        .with_history(HistoryConfig::new().detect_late_publishers());
    let (_subscriber, _delivered, _misses) = recording(&script, options);
    script.end_leg(0, 0);
    let token = format!("demo/data/@adv/pub/{}/7/_", publisher_hex());
    let mut sink = script.token_callback(0);
    let put = LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &token,
        token_id: 1,
    };
    with_gets_refused(&script, || sink(put));
    assert_eq!(script.get_count(), 1, "the startup get alone");
    sink(put);
    assert_eq!(script.get_count(), 2, "the next token asks again");
    assert_eq!(
        script.gets.lock().unwrap()[1].keyexpr,
        crate::advanced_ke::recovery_get_ke("demo/data", &publisher_hex(), 7)
    );
}

/// A timestamped publisher's history get is asked on its token's own key, lent for the walk:
/// refused more times than the span holds records, the next token still asks on it. Turned red by
/// a key copied into the hold-back for the get, which runs out of room, or a refused get that
/// leaves the source's mark standing.
#[test]
fn a_timestamped_publishers_get_is_asked_on_its_tokens_key_however_often_refused() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new())
        .with_history(HistoryConfig::new().detect_late_publishers());
    let (_subscriber, _delivered, _misses) = recording(&script, options);
    script.end_leg(0, 0);
    let token = timestamped_token();
    let mut sink = script.token_callback(0);
    let put = LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &token,
        token_id: 1,
    };
    for _ in 0..=State::inline_span_records() {
        with_gets_refused(&script, || sink(put));
    }
    assert_eq!(script.get_count(), 1, "no refused get went out");
    sink(put);
    assert_eq!(script.get_count(), 2, "the next token asks on its key");
    assert_eq!(script.gets.lock().unwrap()[1].keyexpr, token);
}

/// A history get of a publisher whose id the key does not spell, which the engine refuses, ends at
/// once and takes the history's mark back: the history is not out, and a live sample is delivered
/// at once. Turned red by a refused get that leaves the history out, which holds every sample back.
#[test]
fn an_unidentified_publishers_get_the_engine_refuses_leaves_the_history_in() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new())
        .with_history(HistoryConfig::new().detect_late_publishers());
    let (_subscriber, delivered, _misses) = recording(&script, options);
    script.end_leg(0, 0);
    let mut sink = script.token_callback(0);
    with_gets_refused(&script, || {
        sink(LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: "demo/data/@adv/pub/zz/7/_",
            token_id: 1,
        });
    });
    assert_eq!(script.get_count(), 1, "the startup get alone");
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    assert_eq!(*delivered.lock().unwrap(), [10], "no history holds it");
}

/// Tell the column of `script`'s first subscription of a row for a get, as an engine that refused
/// it one does, or, when `last`, that none came in time.
fn tell_room(script: &Script, last: bool) {
    let row = EntityRow::from_bits(script.columns.lock().unwrap()[0].0);
    script.walk_column(row, Entry::GetRoom { last });
}

/// The keys of the gets `script`'s engine took, in the order they were asked.
fn keys_asked(script: &Script) -> Vec<String> {
    let gets = script.gets.lock().unwrap();
    gets.iter().map(|get| get.keyexpr.clone()).collect()
}

/// A subscriber of late publishers on `script`, whose engine tells of room for a get.
fn told_of_room(script: &Arc<Script>) -> Recorded {
    script.tells_room.store(true, Ordering::SeqCst);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new())
        .with_history(HistoryConfig::new().detect_late_publishers());
    recording(script, options)
}

/// The history of a late publisher whose get found no row is owed, numbered publisher or not: what
/// is live is held for it, one get of every publisher's history goes out once the engine tells of
/// room, however many were refused and however often it is told, and its end hands on what was
/// held. Turned red by a refused get whose history is given up, a debt paid once a publisher, or
/// one paid while no row is free that is then forgotten.
#[test]
fn a_late_publishers_refused_history_is_asked_once_there_is_room() {
    let script = Script::new(1);
    let (_subscriber, delivered, _misses) = told_of_room(&script);
    script.end_leg(0, 0);
    let numbered = format!("demo/data/@adv/pub/{}/7/_", publisher_hex());
    let mut sink = script.token_callback(0);
    with_gets_refused(&script, || {
        for (token_id, keyexpr) in [(1, numbered.as_str()), (2, "demo/data/@adv/pub/zz/7/_")] {
            sink(LivelinessSample {
                kind: LivelinessSampleKind::Put,
                keyexpr,
                token_id,
            });
        }
        // The first sample of a source asks for what came before it, which is refused too.
        script.callback(0)(&sample(5, 15).record());
    });
    assert!(
        delivered.lock().unwrap().is_empty(),
        "an older history may still come"
    );
    with_gets_refused(&script, || tell_room(&script, false));
    assert_eq!(script.get_count(), 1, "CONTROL: the startup get alone");
    tell_room(&script, false);
    tell_room(&script, false);
    assert_eq!(
        keys_asked(&script),
        ["demo/data/@adv/**", "demo/data/@adv/**"],
        "one get of every publisher's history"
    );
    assert!(delivered.lock().unwrap().is_empty(), "it is still out");
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [15]);
    tell_room(&script, false);
    assert_eq!(script.get_count(), 2, "nothing is owed any more");
}

/// A history no row came for in time is given up as one nobody answered: what was held for it is
/// handed on, and no get goes out for it later. Turned red by a wait with no end, which holds a
/// live sample for good.
// A token of no readable id asks every publisher's history under zenoh's contract alone.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_history_no_room_came_for_in_time_is_given_up() {
    let script = Script::new(1);
    let (_subscriber, delivered, _misses) = told_of_room(&script);
    script.end_leg(0, 0);
    let mut sink = script.token_callback(0);
    with_gets_refused(&script, || {
        sink(LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: "demo/data/@adv/pub/zz/7/_",
            token_id: 1,
        });
        // The first sample of a source asks for what came before it, which is refused too.
        script.callback(0)(&sample(5, 15).record());
    });
    assert!(delivered.lock().unwrap().is_empty(), "CONTROL: it is held");
    tell_room(&script, true);
    assert_eq!(*delivered.lock().unwrap(), [15]);
    tell_room(&script, false);
    assert_eq!(script.get_count(), 1, "the startup get alone");
}

/// The startup get, refused for want of a row, is owed as a late publisher's is. Turned red by a
/// subscriber declared while the table is full that never learns what was published before it.
#[test]
fn a_refused_startup_get_is_asked_once_there_is_room() {
    let script = Script::new(1);
    script.gets_refused.store(true, Ordering::SeqCst);
    let (_subscriber, delivered, _misses) = told_of_room(&script);
    script.callback(0)(&sample(5, 15).record());
    script.gets_refused.store(false, Ordering::SeqCst);
    assert_eq!(script.get_count(), 0, "CONTROL: the startup get is refused");
    assert!(
        delivered.lock().unwrap().is_empty(),
        "held for the history still owed"
    );
    tell_room(&script, false);
    assert_eq!(keys_asked(&script), ["demo/data/@adv/**"]);
    script.end_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [15]);
}

/// A subscriber declared while its session reaches no node on `script`, which reaches one from
/// where the test says so.
fn declared_alone(script: &Arc<Script>) -> Recorded {
    script.lone.store(true, Ordering::SeqCst);
    let recorded = told_of_room(script);
    assert_eq!(keys_asked(script), ["demo/data/@adv/**"], "the startup get");
    recorded
}

/// The startup get of a session that reaches no node is asked once it reaches one, however late:
/// told by the engine, with no sample of the node come, it goes out once, and the wait of a refused
/// get that ends meanwhile does not end this one's. Turned red by a get that asked nobody taken for
/// one that was answered (`State::await_node`), or by a deadline that gives the wait up.
#[test]
fn a_history_with_no_node_to_ask_is_asked_once_there_is_one() {
    let script = Script::new(1);
    let (_subscriber, delivered, _misses) = declared_alone(&script);
    tell_room(&script, false);
    tell_room(&script, true);
    assert_eq!(script.get_count(), 1, "CONTROL: no node came");
    script.lone.store(false, Ordering::SeqCst);
    tell_room(&script, false);
    tell_room(&script, false);
    assert_eq!(
        keys_asked(&script),
        ["demo/data/@adv/**", "demo/data/@adv/**"]
    );
    script.reply(1, 0, &reply(3, 13));
    script.reply(1, 0, &reply(4, 14));
    assert!(delivered.lock().unwrap().is_empty(), "held to its end");
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [13, 14]);
    tell_room(&script, false);
    assert_eq!(script.get_count(), 2, "nothing is owed any more");
}

/// A history get cut short of a node that went before it answered hands on what the node said and is
/// owed to the next node that comes, however late: its first live sample is held for it, so what
/// the first answer lacked comes before it and none of it is told missed. Asked once, and no more
/// once it is answered. Turned red by a cut get taken for an answered one (`await_next_node`).
#[test]
fn a_history_cut_short_is_asked_of_the_next_node_that_comes() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = told_of_room(&script);
    script.reply(0, 0, &reply(3, 13));
    script.cut_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [13], "what the node said");
    tell_room(&script, false);
    tell_room(&script, true);
    assert_eq!(script.get_count(), 1, "CONTROL: no node came since");
    script.came.fetch_add(1, Ordering::SeqCst);
    script.callback(0)(&sample(5, 15).record());
    assert_eq!(keys_asked(&script)[1], "demo/data/@adv/**");
    assert_eq!(*delivered.lock().unwrap(), [13], "held for the history");
    for sn in 3..=5 {
        script.reply(1, 0, &reply(sn, 10 + sn as u8));
    }
    for get in 1..script.get_count() {
        script.end_leg(get, 0);
    }
    assert_eq!(*delivered.lock().unwrap(), [13, 14, 15]);
    assert!(misses.lock().unwrap().is_empty());
    let asked = script.get_count();
    script.came.fetch_add(1, Ordering::SeqCst);
    tell_room(&script, false);
    assert_eq!(script.get_count(), asked, "nothing is owed any more");
}

/// What a cut history brought of publishers that number nothing waits for the next node, whose answer
/// may hold older samples of another of them, and goes on where none comes for as long as the get
/// would have waited on it, the history then counted as one that came short. Turned red by samples
/// handed on as the link ends, which the older ones come behind, or by ones held for good, as where the
/// engine that told of another get's end is not asked to tell by that instant again.
#[test]
fn what_a_cut_history_brought_of_no_number_waits_for_the_next_node() {
    let brought = |v: u8| {
        let mut reply = reply(0, v);
        if let InboundReplyBody::Put {
            source_info,
            timestamp,
            ..
        } = &mut reply.body
        {
            *source_info = None;
            *timestamp = Some(TimestampHint::new(u64::from(v), &[0x02]).unwrap());
        }
        reply
    };
    for comes in [true, false] {
        let losses = AtomicU64::new(0);
        let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
        let mut words = Vec::new();
        let given = AtomicU64::new(0);
        let script = Script::new(1);
        let lent = lent_core_over(
            &mut core,
            &mut words,
            bytes_of_records(4, &sample(0, 0).record()),
            crate::advanced_cache::Overflow::EvictOldest,
            &given,
        );
        // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after both.
        let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
        let (subscriber, delivered) = asking_history_in(&script, lent);
        script.time_comes(1_000);
        for v in [10, 20] {
            script.reply(0, 0, &brought(v));
        }
        script.cut_leg(0, 0);
        // The engine tells once by the instant it is asked: another get's end tells before it.
        let told_by = || script.told_by.swap(0, Ordering::SeqCst);
        assert_eq!(told_by(), 1_000 + get_timeout());
        tell_room(&script, false);
        assert_eq!(told_by(), 1_000 + get_timeout(), "asked to tell again");
        script.time_comes(1_000 + get_timeout() - 1);
        tell_room(&script, false);
        assert!(delivered.lock().unwrap().is_empty(), "CONTROL: held");
        if comes {
            script.came.fetch_add(1, Ordering::SeqCst);
            tell_room(&script, false);
            assert_eq!(script.get_count(), 2, "its next node is asked");
            script.time_comes(2_000 + get_timeout());
            tell_room(&script, false);
            assert!(delivered.lock().unwrap().is_empty(), "held for its answer");
            for v in [10, 15, 20] {
                script.reply(1, 0, &brought(v));
            }
            script.answer_leg(1, 0);
            assert_eq!(*delivered.lock().unwrap(), [10, 15, 20]);
        } else {
            script.time_comes(1_000 + get_timeout());
            tell_room(&script, false);
            assert_eq!(*delivered.lock().unwrap(), [10, 20]);
        }
        assert_eq!(losses.load(Ordering::SeqCst), u64::from(!comes));
        drop(subscriber);
        drop(script);
    }
}

/// What a cut history brought waits for the next node one get's time after the last answer that brought
/// a new sample, however many nodes come, bring the same again and go: then it goes on, the history
/// counted as one that came short, at the end of the get that is out where that is later. Turned red
/// by an answer that brings nothing new and has it wait anew (`State::brought_new`), or by a wait that
/// is past as its get ends and tells nobody (`State::await_node`).
#[test]
fn a_cut_history_that_brings_the_same_again_is_waited_for_no_longer() {
    const NEW: u64 = 1_000;
    let brought = |v: u8| {
        let mut reply = reply(0, v);
        if let InboundReplyBody::Put {
            source_info,
            timestamp,
            ..
        } = &mut reply.body
        {
            *source_info = None;
            *timestamp = Some(TimestampHint::new(u64::from(v), &[0x02]).unwrap());
        }
        reply
    };
    let end = NEW + get_timeout();
    // The last answer that says nothing new, and the instant the samples go on at.
    for (again, over) in [(end - 500, end), (end + 400, end + 400)] {
        let losses = AtomicU64::new(0);
        let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
        let mut words = Vec::new();
        let given = AtomicU64::new(0);
        let script = Script::new(1);
        let lent = lent_core_over(
            &mut core,
            &mut words,
            bytes_of_records(4, &sample(0, 0).record()),
            crate::advanced_cache::Overflow::EvictOldest,
            &given,
        );
        // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after both.
        let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
        let (subscriber, delivered) = asking_history_in(&script, lent);
        for (get, at) in [NEW, NEW + 500, again].into_iter().enumerate() {
            if get != 0 {
                script.came.fetch_add(1, Ordering::SeqCst);
                tell_room(&script, false);
                assert_eq!(script.get_count(), get + 1, "its next node is asked");
            }
            script.time_comes(at);
            for v in [10, 20] {
                script.reply(get, 0, &brought(v));
            }
            assert!(delivered.lock().unwrap().is_empty(), "held, get {get}");
            script.cut_leg(get, 0);
        }
        if over > again {
            script.time_comes(over - 1);
            tell_room(&script, false);
            assert!(delivered.lock().unwrap().is_empty(), "CONTROL: held");
            script.time_comes(over);
            tell_room(&script, false);
        }
        assert_eq!(*delivered.lock().unwrap(), [10, 20], "at {over}");
        assert_eq!(losses.load(Ordering::SeqCst), 1, "told once");
        drop(subscriber);
        drop(script);
    }
}

/// A numbered history its link was cut from is counted by the clock, with nothing held and no sample
/// after to walk the subscriber: at the end of the time the get would have waited on its last answer
/// where no node came to ask over, and by none where one did, whose answer was whole. The CONTROL is the
/// count a millisecond before. Turned red by a count made for a history that was asked again
/// (`State::waits_for_no_node`), or by one no clock is asked for (`State::wait_ends`).
#[test]
fn a_numbered_history_cut_short_is_counted_unless_a_node_comes_to_ask() {
    for comes in [true, false] {
        let losses = AtomicU64::new(0);
        let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
        let mut words = Vec::new();
        let given = AtomicU64::new(0);
        let script = Script::new(1);
        let lent = lent_core_over(
            &mut core,
            &mut words,
            bytes_of_records(4, &sample(0, 0).record()),
            crate::advanced_cache::Overflow::EvictOldest,
            &given,
        );
        // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after both.
        let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
        let (subscriber, delivered) = asking_history_in(&script, lent);
        let lost = || losses.load(Ordering::SeqCst);
        script.time_comes(1_000);
        script.reply(0, 0, &reply(3, 13));
        script.cut_leg(0, 0);
        assert_eq!(*delivered.lock().unwrap(), [13], "its number orders it");
        let by = 1_000 + get_timeout();
        assert_eq!(script.told_by.swap(0, Ordering::SeqCst), by);
        if comes {
            script.came.fetch_add(1, Ordering::SeqCst);
            tell_room(&script, false);
            assert_eq!(script.get_count(), 2, "its next node is asked");
            script.reply(1, 0, &reply(4, 14));
            script.answer_leg(1, 0);
        }
        script.time_comes(by - 1);
        tell_room(&script, false);
        assert_eq!(lost(), 0, "CONTROL: it is not over");
        script.time_comes(by);
        tell_room(&script, true);
        assert_eq!(lost(), u64::from(!comes));
        drop(subscriber);
        drop(script);
    }
}

/// A history whose answer is short of more than one thing is asked for again for each, none hiding
/// another: the node that was not asked is asked alone, what may have a hole or was not over in its time
/// once more, and a node that went is counted once unless another comes to ask, whatever the others
/// answer to that. A node silent to the end, or whose link was full to it, is counted at once unless it is
/// asked once more itself, and so is one whose link refused the request. The CONTROLs are the ends of one thing. Turned red by an end that
/// is read for one of them alone (`get_ended`), or by a node asked again that hides the silence of another
/// (`count_silent`).
#[test]
fn a_history_short_of_more_than_one_thing_is_asked_and_counted_for_each() {
    use wz_capi_port::ShortOf;
    let (unasked, begun) = (LegLeft::Unasked(named(4)), LegLeft::Silent(named(2)));
    let (silent, unnamed) = (LegLeft::Silent(named(4)), LegLeft::Silent(None));
    let (lacks_room, late) = (ShortOf::UNASKED, ShortOf::TIMED_OUT);
    // Each end with the legs left, the gets asked for it, whether one of them asks the node with room
    // alone, and what is counted of it at once.
    let full = |zid| LegLeft::Full(named(zid));
    let ends: [(ShortOf, &[LegLeft], usize, bool, u64); 15] = [
        (lacks_room, &[unasked], 1, true, 0),
        (ShortOf::HOLED, &[], 1, false, 0),
        (late, &[begun], 1, false, 0),
        (late, &[], 1, false, 0),
        (late, &[unasked], 2, true, 0),
        (late, &[begun, unnamed], 1, false, 0),
        (late, &[begun, silent], 1, false, 1),
        (late, &[silent, unasked, begun], 2, true, 1),
        (lacks_room.with(ShortOf::HOLED), &[unasked], 2, true, 0),
        (lacks_room.with(late), &[unasked, begun], 2, true, 0),
        (lacks_room.with(late), &[], 1, false, 1),
        (lacks_room.with(late), &[begun], 1, false, 1),
        (lacks_room.with(late), &[full(2)], 1, false, 0),
        (lacks_room.with(late), &[full(4), begun], 1, false, 1),
        (ShortOf::HOLED.with(late), &[begun], 1, false, 0),
    ];
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    let mut wrong = Vec::new();
    for (short, left, asked, alone, at_once) in ends {
        for (went, comes) in [(false, false), (true, false), (true, true)] {
            let end = if went {
                short.with(ShortOf::CUT)
            } else {
                short
            };
            let run = format!("{end:?} with {left:?}, comes {comes}");
            counting_where_silent((64 * 1024, 0), &options, |script, delivered, losses| {
                script.time_comes(1_000);
                script.reply(0, 0, &reply(3, 13));
                script.end_with(0, 0, GetOutcome::Short(end), left);
                let of = script.asked_of(1);
                let is_asked = of.iter().any(|(_, of)| *of == named(4));
                let answers = || {
                    for get in script.gets_out().collect::<Vec<_>>() {
                        script.reply(get, 0, &reply(3, 13));
                        script.answer_leg(get, 0);
                    }
                };
                answers();
                if comes {
                    script.came.fetch_add(1, Ordering::SeqCst);
                    tell_room(script, false);
                    assert_eq!(script.get_count(), 2 + of.len(), "{run}: of the next node");
                    answers();
                }
                let by = 1_000 + get_timeout();
                script.time_comes(by - 1);
                tell_room(script, false);
                let before = losses.load(Ordering::SeqCst);
                script.time_comes(by);
                tell_room(script, true);
                assert!(script.gets_over(), "{run}");
                assert_eq!(*delivered.lock().unwrap(), [13], "{run}");
                let said = (of.len(), is_asked, before, losses.load(Ordering::SeqCst));
                let waited = u64::from(went && !comes);
                let want = (asked, alone, at_once, waited.max(at_once));
                if said != want {
                    wrong.push(format!("{run}: {said:?} for {want:?}"));
                }
            });
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A node that said nothing to the end is counted beside one that is asked again, and no number of that
/// one's takes it off the count, as they do of a history short of that one's alone. Turned red by a silent
/// node counted as one whose numbers tell (`State::count_silent`).
#[test]
fn no_numbers_of_another_take_back_the_count_of_a_silent_node() {
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    let (begun, silent) = (LegLeft::Silent(named(2)), LegLeft::Silent(named(4)));
    for (left, lost) in [
        (&[begun][..], 0),
        (&[begun, silent], 1),
        (&[silent, begun], 1),
    ] {
        counting_where_silent((64 * 1024, 0), &options, |script, delivered, losses| {
            let mut live = script.callback(0);
            live(&sample(5, 15).record());
            script.reply(0, 0, &reply(3, 13));
            script.end_with(0, 0, GetOutcome::TIMED_OUT, left);
            let asked = script.asked_of(1);
            assert_eq!(asked.len(), 1, "CONTROL: {asked:?}");
            assert_eq!(asked[0].1, named(2), "CONTROL: the one that began");
            script.reply(1, 0, &reply(4, 14));
            script.answer_leg(1, 0);
            live(&sample(6, 16).record());
            assert_eq!(*delivered.lock().unwrap(), [13, 14, 15, 16]);
            assert_eq!(losses.load(Ordering::SeqCst), lost, "{left:?}");
        });
    }
}

/// A node that went before it was heard to the end is counted beside one that answered, whose numbers do
/// not take it back; and one that went with a part of its own answer heard is counted no more once its
/// numbers go on, as it is back. Turned red by a history cut from its node that is counted as one numbers
/// tell of (`count_gone`), or by one counted for good whoever it came of.
#[cfg(feature = "link-history-gate")]
#[test]
fn no_numbers_of_another_take_back_the_count_of_a_node_that_went() {
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    let late: &[LegLeft] = &[LegLeft::Gone];
    for (end, left) in [(GetOutcome::CUT, &[][..]), (GetOutcome::TIMED_OUT, late)] {
        for stays in [true, false] {
            let case = format!("{end:?}, the one that answered stays {stays}");
            counting_where_silent((64 * 1024, 0), &options, |script, delivered, losses| {
                let mut live = script.callback(0);
                script.time_comes(1_000);
                if stays {
                    script.peers.lock().unwrap().push(named(2).unwrap());
                }
                (0..3).for_each(|sn| script.reply(0, 0, &reply(sn, 10 + sn as u8)));
                script.end_with(0, 0, end, left);
                for get in script.gets_out().collect::<Vec<_>>() {
                    script.answer_leg(get, 0);
                }
                script.time_comes(1_000 + get_timeout());
                tell_room(script, true);
                assert_eq!(losses.load(Ordering::SeqCst), 1, "CONTROL: {case}");
                live(&sample(3, 13).record());
                assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 13], "{case}");
                assert_eq!(losses.load(Ordering::SeqCst), u64::from(stays), "{case}");
            });
        }
    }
}

/// A node whose answer never came is counted once the time of a history is over that was asked again as
/// it fell silent, though its engine waits on for the one that answers, and no number of that one's takes
/// it back. The CONTROL is the one that answered, its end alone lost. Turned red by gets given up for
/// silent whose nodes nobody asks about (`owing`).
#[cfg(feature = "link-history-gate")]
#[test]
fn a_silent_node_is_counted_as_the_gets_that_wait_for_it_are_given_up() {
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    for (owes, lost) in [(2, 0), (4, 1)] {
        let room = (64 * 1024, SILENCE as u32);
        counting_where_silent(room, &options, |script, delivered, losses| {
            (script.peers.lock().unwrap()).extend([2, 4].map(|zid| named(zid).unwrap()));
            script.owing.lock().unwrap().push(named(owes).unwrap());
            (0..3).for_each(|sn| script.reply(0, 0, &reply(sn, 10 + sn as u8)));
            let over = get_timeout();
            (1..)
                .map(|nth| nth * SILENCE)
                .take_while(|&now| now < over)
                .for_each(|now| silence_comes(script, now));
            assert!(script.get_count() > 1, "CONTROL: asked again");
            assert_eq!(losses.load(Ordering::SeqCst), 0, "CONTROL: {owes}");
            // Its gets are out still, as an engine has them that waits for one that speaks.
            script.now.store(over, Ordering::SeqCst);
            tell_room(script, false);
            script.callback(0)(&sample(3, 13).record());
            script.time_comes(2 * over);
            assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 13], "{owes}");
            assert_eq!(losses.load(Ordering::SeqCst), lost, "{owes} owes");
        });
    }
}

/// What came of a node behind a router came of the router's leg: the router is not counted where that
/// node is asked again, and is where the node has a link of its own, whose leg says so. Turned red by a
/// router taken for a node of its own alone, or by one every node lies behind (`count_silent`).
#[cfg(feature = "link-history-gate")]
#[test]
fn a_silent_router_is_counted_unless_a_node_behind_it_is_asked_again() {
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    let router = named(0x0A).unwrap();
    let node = named(2).unwrap();
    for (routes, linked, lost) in [(true, false, 0), (true, true, 1), (false, false, 1)] {
        let case = format!("routes {routes}, linked {linked}");
        counting_where_silent((64 * 1024, 0), &options, |script, _delivered, losses| {
            script.peers.lock().unwrap().push(router);
            if routes {
                script.routers.lock().unwrap().push(router);
            }
            if linked {
                script.peers.lock().unwrap().push(node);
            }
            script.reply(0, 0, &reply(3, 13));
            let left = [LegLeft::Silent(Some(router))];
            script.end_with(0, 0, GetOutcome::TIMED_OUT, &left);
            assert_eq!(script.get_count(), 2, "CONTROL: {case}: asked again");
            assert_eq!(losses.load(Ordering::SeqCst), lost, "{case}");
        });
    }
}

/// A node named as one with room that goes before it is asked leaves the history to the next that comes,
/// and is counted where none does, though another named beside it is asked and answers. Turned red by an
/// asking that reached nobody taken for one that is out (`read_left`).
#[test]
fn a_node_that_goes_as_it_is_asked_is_counted_unless_a_node_comes() {
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    for comes in [true, false] {
        counting_where_silent((64 * 1024, 0), &options, |script, delivered, losses| {
            script.tells_room.store(true, Ordering::SeqCst);
            script.time_comes(1_000);
            script.behind.lock().unwrap().push(named(4).unwrap());
            script.leave_unasked(0, 0, &[4, 2]);
            let out: Vec<usize> = script.gets_out().collect();
            assert_eq!(out.len(), 1, "CONTROL: {:?}", script.asked_of(1));
            script.reply(out[0], 0, &reply(3, 13));
            script.answer_leg(out[0], 0);
            assert_eq!(*delivered.lock().unwrap(), [13]);
            if comes {
                script.came.fetch_add(1, Ordering::SeqCst);
                tell_room(script, false);
                let next: Vec<usize> = script.gets_out().collect();
                assert_eq!(next.len(), 1, "the next node is asked");
                script.answer_leg(next[0], 0);
            }
            let by = 1_000 + get_timeout();
            script.time_comes(by - 1);
            tell_room(script, false);
            assert_eq!(losses.load(Ordering::SeqCst), 0, "CONTROL: not over");
            script.time_comes(by);
            tell_room(script, true);
            assert_eq!(losses.load(Ordering::SeqCst), u64::from(!comes));
        });
    }
}

/// A node that came while the get was out may be the one that went, back again: the cut get's
/// history is asked at once, and once more of the next node, as the one that went may be that one.
/// What is live is held until the first of the two ends. Turned red by a wait that counts the nodes
/// from the get's end, or by one that ends with the get asked at once.
#[test]
fn a_node_back_before_the_cut_gets_end_is_asked_at_once() {
    let script = Script::new(1);
    let (_subscriber, delivered, _misses) = told_of_room(&script);
    script.came.fetch_add(1, Ordering::SeqCst);
    script.callback(0)(&sample(5, 15).record());
    script.cut_leg(0, 0);
    let of_every = || {
        let keys = keys_asked(&script);
        keys.iter()
            .filter(|key| *key == "demo/data/@adv/**")
            .count()
    };
    assert_eq!(of_every(), 2, "asked at once");
    assert!(delivered.lock().unwrap().is_empty(), "held for it");
    for get in script.gets_out().collect::<Vec<_>>() {
        script.end_leg(get, 0);
    }
    assert_eq!(*delivered.lock().unwrap(), [15]);
    tell_room(&script, false);
    assert_eq!(of_every(), 2, "CONTROL: no node came since");
    script.came.fetch_add(1, Ordering::SeqCst);
    tell_room(&script, false);
    assert_eq!(of_every(), 3, "the next one is asked");
    for get in script.gets_out().collect::<Vec<_>>() {
        script.end_leg(get, 0);
    }
    script.came.fetch_add(1, Ordering::SeqCst);
    tell_room(&script, false);
    assert_eq!(of_every(), 3, "nothing is owed any more");
}

/// A subscriber that recovers what it missed, of an engine that tells of a node that comes, its
/// source's sample 0 handed on and 2 held for the hole before it: the hole's get is the first asked.
fn holding(script: &Arc<Script>) -> Recorded {
    script.tells_room.store(true, Ordering::SeqCst);
    let options = AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());
    let recorded = recording(script, options);
    script.callback(0)(&sample(0, 10).record());
    script.callback(0)(&sample(2, 12).record());
    assert_eq!(*recorded.1.lock().unwrap(), [10], "CONTROL: held");
    recorded
}

/// How long a get of a subscriber with no timeout of its own is out, in milliseconds.
fn get_timeout() -> u64 {
    u64::from(super::recovery_query_timeout_ms(
        AdvancedSubscriberOptions::new().query_timeout,
    ))
}

/// A recovery get cut short of a node that went before it answered is asked again of the next that
/// comes, and by no other word of the engine: what the hole held is handed on in order and none of it
/// is told missed. Turned red by a cut get taken for one that says the hole is gone
/// (`State::owe_to_node`), or by one asked again while no node came.
#[test]
fn a_recovery_cut_short_is_asked_of_the_next_node_that_comes() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = holding(&script);
    script.cut_leg(0, 0);
    tell_room(&script, false);
    script.callback(0)(&sample(3, 13).record());
    assert_eq!(script.get_count(), 1, "CONTROL: no node came since");
    assert_eq!(*delivered.lock().unwrap(), [10], "held for the next");
    script.came.fetch_add(1, Ordering::SeqCst);
    tell_room(&script, false);
    let asked = |at: usize| {
        let gets = script.gets.lock().unwrap();
        (gets[at].keyexpr.clone(), gets[at].parameters.clone())
    };
    assert_eq!(asked(1), asked(0));
    script.reply(1, 0, &reply(1, 11));
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 13]);
    assert!(misses.lock().unwrap().is_empty());
    script.came.fetch_add(1, Ordering::SeqCst);
    tell_room(&script, false);
    assert_eq!(script.get_count(), 2, "nothing is owed any more");
}

/// A node that came while the recovery was out may be the one that went, back again, so the cut get is
/// asked again at once, in the time that was left of it. Turned red by a wait that counts the nodes
/// from the get's end.
#[test]
fn a_recovery_cut_once_a_node_came_is_asked_again_at_once() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = holding(&script);
    script.came.fetch_add(1, Ordering::SeqCst);
    script.cut_leg(0, 0);
    assert_eq!(script.get_count(), 2);
    script.end_leg(1, 0);
    assert_eq!(
        *delivered.lock().unwrap(),
        [10, 12],
        "the answer is that it is gone"
    );
    assert_eq!(*misses.lock().unwrap(), [1]);
}

/// No node that comes in the time the cut get had gives every hole it was asked for up at once, told by
/// the engine at that instant, and nothing is asked of one that comes later. Turned red by a wait
/// with no end, by one begun anew for each hole, or by an instant the engine is not asked to tell.
#[test]
fn a_recovery_no_node_came_for_in_time_is_told_as_missed() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = holding(&script);
    script.callback(0)(&sample(5, 15).record());
    script.now.fetch_add(4, Ordering::SeqCst);
    script.cut_leg(0, 0);
    let by = script.told_by.load(Ordering::SeqCst);
    assert_eq!(by + 4, script.now.load(Ordering::SeqCst) + get_timeout());
    script.now.store(by - 1, Ordering::SeqCst);
    tell_room(&script, false);
    assert_eq!(
        *delivered.lock().unwrap(),
        [10],
        "CONTROL: it is not over yet"
    );
    script.now.store(by, Ordering::SeqCst);
    tell_room(&script, true);
    assert_eq!(*delivered.lock().unwrap(), [10, 12, 15]);
    assert_eq!(*misses.lock().unwrap(), [1, 2]);
    script.came.fetch_add(1, Ordering::SeqCst);
    tell_room(&script, false);
    assert_eq!(script.get_count(), 1, "nothing is owed any more");
}

/// A hole found once the session's last node went is asked of the next one that comes, as no one was
/// asked for it: of another's source, and not of this session's own, whose cache said what there is.
/// Turned red by a get that reached nobody taken for one that was answered.
#[test]
fn a_hole_found_with_no_node_to_ask_is_asked_of_the_next() {
    let script = Script::new(1);
    script.lone.store(true, Ordering::SeqCst);
    let (_subscriber, delivered, misses) = holding(&script);
    assert!(script.gets_over(), "CONTROL: it asked nobody");
    let asked = script.get_count();
    script.lone.store(false, Ordering::SeqCst);
    tell_room(&script, false);
    assert_eq!(script.get_count(), asked + 1);
    script.reply(asked, 0, &reply(1, 11));
    script.end_leg(asked, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12]);
    assert!(misses.lock().unwrap().is_empty());

    script.lone.store(true, Ordering::SeqCst);
    for sn in [0, 2] {
        let mut own = sample(sn, 20 + sn as u8);
        own.source_info = Some(SourceInfo::new(&ZID, 7, sn));
        script.callback(0)(&own.record());
    }
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 20, 22]);
    assert_eq!(*misses.lock().unwrap(), [1]);
}

/// What asks for the cache of one publisher is asked of its node alone where a link reaches it, as no other
/// node's cache holds any of it and one may be slow to say so, and of every link where the node lies behind
/// another: for a hole, for the history of a first live sample, and for that of one whose get was cut. The
/// answer of the last of them is waited for, and nothing is told missed. Turned red by one asked of every
/// node at once, by one asked of a node no link reaches and of nobody after (`ask_recovery`), or by what is
/// held going on at the end of the get that reached nobody.
#[test]
fn a_publishers_cache_is_asked_of_its_node_and_of_every_link_where_none_reaches_it() {
    let node = SessionZid::new(&[0x02]).unwrap();
    let key = crate::advanced_ke::recovery_get_ke("demo/data", &publisher_hex(), 7);
    for (why, linked) in ["a hole", "a first sample", "a cut history"]
        .into_iter()
        .flat_map(|why| [(why, true), (why, false)])
    {
        let script = Script::new(1);
        let hole = why == "a hole";
        let (_subscriber, delivered, misses) = told_of_room(&script);
        script.end_leg(0, 0);
        if !linked {
            script.behind.lock().unwrap().push(node);
        }
        let mut live = script.callback(0);
        if hole {
            live(&sample(3, 13).record());
        } else {
            script.telling.store(true, Ordering::SeqCst);
        }
        live(&sample(5, 15).record());
        if why == "a cut history" {
            script.cut_leg(script.get_count() - 1, 0);
            script.came.fetch_add(1, Ordering::SeqCst);
            tell_room(&script, false);
        }
        let whom: &[_] = if linked {
            &[Some(node)]
        } else {
            &[Some(node), None]
        };
        let asked: Vec<_> = whom.iter().map(|to| (key.clone(), *to)).collect();
        let from = script.get_count().saturating_sub(asked.len());
        assert_eq!(script.asked_of(from), asked, "{why}, linked {linked}");
        let before: &[u8] = if hole { &[13] } else { &[] };
        assert_eq!(*delivered.lock().unwrap(), before, "{why}, linked {linked}");
        script.reply(script.get_count() - 1, 0, &reply(4, 14));
        script.end_leg(script.get_count() - 1, 0);
        let whole = [before, &[14, 15]].concat();
        assert_eq!(*delivered.lock().unwrap(), whole, "{why}, linked {linked}");
        assert!(misses.lock().unwrap().is_empty());
    }
}

/// A subscriber whose gets stay in its session asks no node by its name, for a late publisher's history
/// either. Turned red by one that names the publisher's node, which takes the get out of the session
/// (`ask`).
#[test]
fn a_get_that_stays_in_its_session_names_no_node() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers())
        .with_get_locality(Locality::SessionLocal);
    let (_subscriber, _delivered, _misses) = recording(&script, options);
    script.end_leg(0, 0);
    token_stood(
        &script,
        &format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
    );
    assert_eq!(script.get_count(), 2, "its own history");
    let asked = script.gets.lock().unwrap()[1].addressed;
    assert_eq!(asked, (None, Locality::SessionLocal));
}

/// A get sent as its last node's link ends goes to nobody, or is refused by that link, though the
/// session has not read that it ended: a hole's and every publisher's history are asked again of the node
/// that comes. Turned red by a get no link took taken for one that was answered (`Asked::Nobody`).
#[test]
fn a_get_no_link_took_is_asked_of_the_next_node_that_comes() {
    for refused in [false, true] {
        let ending = || {
            let script = Script::new(0);
            script.unsent.store(refused, Ordering::SeqCst);
            script
        };
        let comes = |script: &Script| {
            assert!(script.gets_over(), "CONTROL: it asked nobody");
            *script.legs.lock().unwrap() = 1;
            script.unsent.store(false, Ordering::SeqCst);
            script.came.fetch_add(1, Ordering::SeqCst);
            tell_room(script, false);
            script.get_count() - 1
        };
        let script = ending();
        let (_subscriber, delivered, misses) = holding(&script);
        let get = comes(&script);
        script.reply(get, 0, &reply(1, 11));
        script.end_leg(get, 0);
        assert_eq!(*delivered.lock().unwrap(), [10, 11, 12]);
        assert!(misses.lock().unwrap().is_empty());

        let script = ending();
        let (_subscriber, delivered, _misses) = told_of_room(&script);
        let get = comes(&script);
        assert_eq!(keys_asked(&script)[get], "demo/data/@adv/**");
        script.reply(get, 0, &reply(3, 13));
        script.end_leg(get, 0);
        assert_eq!(*delivered.lock().unwrap(), [13]);
    }
}

/// The history of a late publisher whose node went before it answered is asked again of the next, under
/// the subscriber's bounds, the publisher's first live sample held for it. Turned red by a cut history
/// that lets that sample go on, past which the history is a duplicate, or by one asked with no bound.
#[test]
fn a_late_publishers_history_cut_short_is_asked_of_the_next_node() {
    let script = Script::new(1);
    script.tells_room.store(true, Ordering::SeqCst);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new())
        .with_history(HistoryConfig::new().detect_late_publishers().max_samples(3));
    let (_subscriber, delivered, misses) = recording(&script, options);
    script.end_leg(0, 0);
    let token = format!("demo/data/@adv/pub/{}/7/_", publisher_hex());
    script.token_callback(0)(LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &token,
        token_id: 1,
    });
    script.callback(0)(&sample(5, 15).record());
    assert_eq!(script.get_count(), 2, "CONTROL: its own history");
    script.cut_leg(1, 0);
    assert!(delivered.lock().unwrap().is_empty(), "held for the next");
    script.came.fetch_add(1, Ordering::SeqCst);
    tell_room(&script, false);
    let asked = |at: usize| {
        let gets = script.gets.lock().unwrap();
        (gets[at].keyexpr.clone(), gets[at].parameters.clone())
    };
    assert_eq!(asked(2), asked(1));
    script.reply(2, 0, &reply(4, 14));
    script.end_leg(2, 0);
    assert_eq!(*delivered.lock().unwrap(), [14, 15]);
    assert!(misses.lock().unwrap().is_empty());
}

/// A history get nodes were not asked by, their links having had no room, is asked again of each, of it alone, at once: a live sample held for the first get stays held
/// for those, and what they bring goes before it and once. A get of them left the same way is asked
/// again, and one whose node was asked no more. Turned red by a get left unasked taken for one that
/// was answered or cut (`ask_unasked`), or by one asked of every node again.
#[test]
fn a_history_a_node_was_not_asked_is_asked_of_that_node_alone() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = recovering_nothing(&script);
    script.callback(0)(&sample(5, 15).record());
    script.leave_unasked(0, 0, &[2, 4]);
    let whole = "demo/data/@adv/**".to_owned();
    let node = |zid| Some(SessionZid::new(&[zid]).unwrap());
    let both = [(whole.clone(), node(0x02)), (whole.clone(), node(0x04))];
    assert_eq!(script.asked_of(1), both);
    script.leave_unasked(2, 0, &[4]);
    assert_eq!(script.asked_of(3), [(whole, node(0x04))], "once more");
    for sn in 3..=5 {
        script.reply(1, 0, &reply(sn, 10 + sn as u8));
    }
    script.end_leg(1, 0);
    assert!(delivered.lock().unwrap().is_empty(), "held for the other");
    script.end_leg(3, 0);
    assert_eq!(*delivered.lock().unwrap(), [13, 14, 15]);
    assert!(misses.lock().unwrap().is_empty());
    assert_eq!(script.get_count(), 4);
}

/// Where the node left unasked is gone by the get's end, the history is owed to the next that comes, as
/// one whose node went is. Turned red by a wait for nothing that lets the history go.
#[test]
fn a_history_left_unasked_of_a_node_that_went_is_asked_of_the_next() {
    let script = Script::new(1);
    let (_subscriber, delivered, _misses) = recovering_nothing(&script);
    script.end_with(0, 0, GetOutcome::UNASKED, &[LegLeft::Gone]);
    tell_room(&script, false);
    assert_eq!(script.get_count(), 1, "CONTROL: no node came since");
    script.came.fetch_add(1, Ordering::SeqCst);
    tell_room(&script, false);
    assert_eq!(keys_asked(&script)[1], "demo/data/@adv/**");
    script.reply(1, 0, &reply(3, 13));
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [13]);
}

/// A history whose node went before its link had room for the get, the first of every publisher's or the
/// second that node was asked by, is counted as one its link was cut from: at the end of a get's time, or
/// not at all where a node came to ask over. So is one whose link refused it for more than room, and one
/// that went as it was asked again. The CONTROL is the count a millisecond before. Turned red by
/// such a get taken for one that was answered (`read_left`), whose short history nothing counts.
#[test]
fn a_history_left_unasked_of_a_node_that_went_is_counted_unless_a_node_comes() {
    let (gone, refused): (&[_], &[_]) = (&[LegLeft::Gone], &[]);
    let cases = [
        (false, gone),
        (true, gone),
        (false, refused),
        (true, refused),
    ];
    let each = cases
        .into_iter()
        .flat_map(|case| [(case, true), (case, false)]);
    for ((second, left), comes) in each {
        let case = format!("second {second}, {left:?}, comes {comes}");
        let losses = AtomicU64::new(0);
        let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
        let mut words = Vec::new();
        let given = AtomicU64::new(0);
        let script = Script::new(1);
        let lent = lent_core_over(
            &mut core,
            &mut words,
            bytes_of_records(4, &sample(0, 0).record()),
            crate::advanced_cache::Overflow::EvictOldest,
            &given,
        );
        // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after both.
        let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
        let (subscriber, delivered) = asking_history_in(&script, lent);
        let lost = || losses.load(Ordering::SeqCst);
        script.time_comes(1_000);
        if second {
            script.callback(0)(&sample(4, 14).record());
            script.reply(0, 0, &reply(3, 13));
            script.time_out_leg(0, 0);
        }
        let get = usize::from(second);
        assert_eq!(script.get_count(), get + 1, "CONTROL: {case}");
        script.end_with(get, 0, GetOutcome::UNASKED, left);
        let brought: &[u8] = if second { &[13, 14] } else { &[] };
        assert_eq!(*delivered.lock().unwrap(), brought, "{case}");
        assert_eq!(script.get_count(), get + 1, "nobody to ask, {case}");
        if comes {
            script.came.fetch_add(1, Ordering::SeqCst);
            tell_room(&script, false);
            assert_eq!(script.get_count(), get + 2, "its next node, {case}");
            script.answer_leg(get + 1, 0);
        }
        let by = 1_000 + get_timeout();
        script.time_comes(by - 1);
        tell_room(&script, false);
        assert_eq!(lost(), 0, "CONTROL: it is not over, {case}");
        script.time_comes(by);
        tell_room(&script, true);
        assert_eq!(lost(), u64::from(!comes), "{case}");
        drop(subscriber);
        drop(script);
    }
}

/// A recovery its node was not asked by is asked again at once, over in a time of its own, and what the
/// hole held waits for it. Turned red by one that says the hole is gone, or by its count kept twice,
/// which holds the samples for ever.
#[test]
fn a_recovery_its_node_was_not_asked_is_asked_again() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = holding(&script);
    script.leave_unasked(0, 0, &[2]);
    let asked = |at: usize| {
        let gets = script.gets.lock().unwrap();
        (gets[at].keyexpr.clone(), gets[at].parameters.clone())
    };
    assert_eq!(script.get_count(), 2);
    assert_eq!(asked(1), asked(0));
    assert_eq!(*delivered.lock().unwrap(), [10], "held for it");
    script.reply(1, 0, &reply(1, 11));
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12]);
    assert!(misses.lock().unwrap().is_empty());
    script.callback(0)(&sample(3, 13).record());
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 13]);
}

/// The history of a late publisher whose node was not asked by it is asked again at once, whether or
/// not a sample of the publisher is held for it, and goes before one that is. Turned red by one left to
/// a next sample that asks nothing (`State::asks_unasked`).
#[test]
fn a_late_publishers_history_its_node_was_not_asked_is_asked_again() {
    for held in [false, true] {
        let script = Script::new(1);
        script.tells_room.store(true, Ordering::SeqCst);
        let options = AdvancedSubscriberOptions::new()
            .with_history(HistoryConfig::new().detect_late_publishers());
        let (_subscriber, delivered, misses) = recording(&script, options);
        script.end_leg(0, 0);
        let token = format!("demo/data/@adv/pub/{}/7/_", publisher_hex());
        script.token_callback(0)(LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: &token,
            token_id: 1,
        });
        assert_eq!(script.get_count(), 2, "CONTROL: its own history");
        if held {
            script.callback(0)(&sample(5, 15).record());
        }
        script.leave_unasked(1, 0, &[2]);
        assert_eq!(script.get_count(), 3, "held: {held}");
        assert!(delivered.lock().unwrap().is_empty(), "held for it");
        script.reply(2, 0, &reply(4, 14));
        script.end_leg(2, 0);
        if !held {
            script.callback(0)(&sample(5, 15).record());
        }
        assert_eq!(*delivered.lock().unwrap(), [14, 15], "held: {held}");
        assert!(misses.lock().unwrap().is_empty());
    }
}

/// A subscriber of the history alone on `script`, whose engine tells of room for a get: its live
/// samples ask nothing.
fn recovering_nothing(script: &Arc<Script>) -> Recorded {
    script.tells_room.store(true, Ordering::SeqCst);
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    recording(script, options)
}

/// A history get no node answered in its time is asked of the first node that comes after, however
/// late and of it alone, and what is live is held for the answer; the next node that comes is asked
/// no more. Turned red by a get out of time taken for one that was answered (`ask_again`), by one
/// asked of every node again, or by a wait for a later node that does not end with one
/// (`State::later_asked`).
#[test]
fn a_history_out_of_time_is_asked_of_the_next_node_alone_and_once() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = recovering_nothing(&script);
    script.time_out_leg(0, 0);
    tell_room(&script, false);
    tell_room(&script, true);
    assert_eq!(script.get_count(), 1, "CONTROL: no node came since");
    script.node_comes(0x04);
    script.callback(0)(&sample(5, 15).record());
    let node = SessionZid::new(&[0x04]).unwrap();
    assert_eq!(
        script.asked_of(1),
        [("demo/data/@adv/**".to_owned(), Some(node))]
    );
    assert!(delivered.lock().unwrap().is_empty(), "held for the history");
    for sn in 3..=5 {
        script.reply(1, 0, &reply(sn, 10 + sn as u8));
    }
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [13, 14, 15]);
    assert!(misses.lock().unwrap().is_empty());
    script.node_comes(0x05);
    tell_room(&script, false);
    assert_eq!(script.get_count(), 2, "asked once");
}

/// What a history out of its time twice did not bring of a numbered publisher is told by the next
/// value the publisher puts, its number all that shows how many were left behind: missed, each counted
/// once, by a subscriber that recovers nothing, and by one that recovers once its get for them brings
/// none. Turned red by a hole passed over behind a history that was cut, or counted by what was held.
#[test]
fn what_a_history_out_of_time_left_behind_is_told_at_the_next_value() {
    for recovers in [false, true] {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = if recovers {
            told_of_room(&script)
        } else {
            recovering_nothing(&script)
        };
        for sn in 0..3 {
            script.reply(0, 0, &reply(sn, 10 + sn as u8));
        }
        script.time_out_leg(0, 0);
        assert_eq!(script.get_count(), 2, "CONTROL: asked once more");
        for sn in 0..5 {
            script.reply(1, 0, &reply(sn, 10 + sn as u8));
        }
        script.time_out_leg(1, 0);
        assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 13, 14]);
        assert!(misses.lock().unwrap().is_empty(), "no number shows more");
        script.callback(0)(&sample(9, 19).record());
        if recovers {
            assert_eq!(
                delivered.lock().unwrap().len(),
                5,
                "held for the hole's get"
            );
            script.end_leg(2, 0);
        }
        assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 13, 14, 19]);
        assert_eq!(*misses.lock().unwrap(), [4], "recovers: {recovers}");
    }
}

/// A node that came by a new link while the get was out is asked at once as it runs out of its time,
/// and its live sample held meanwhile stays held for the answer. Turned red by nodes counted from
/// the get's end, or by a sample of a node just asked let go of (`State::node_asked`).
#[test]
fn a_node_that_came_before_the_history_ran_out_of_time_is_asked_at_its_end() {
    let script = Script::new(1);
    let (_subscriber, delivered, _misses) = recovering_nothing(&script);
    script.node_comes(0x02);
    script.callback(0)(&sample(5, 15).record());
    assert_eq!(script.get_count(), 1, "CONTROL: the startup get is out");
    script.time_out_leg(0, 0);
    let node = SessionZid::new(&[0x02]).unwrap();
    assert_eq!(
        script.asked_of(1),
        [("demo/data/@adv/**".to_owned(), Some(node))]
    );
    assert!(delivered.lock().unwrap().is_empty(), "held for the history");
    script.reply(1, 0, &reply(4, 14));
    script.time_out_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [14, 15], "after two gets");
    assert_eq!(script.get_count(), 2, "asked once");
}

/// A node that began to answer a history get as its time ran out is asked once more, of it alone
/// where a link reaches it and of every link where none does, and what its sources hold back waits
/// for the answer. The sample of a node that said nothing goes on at the first get's end, and that
/// node is asked no more, nor the first a third time. Turned red by a cut answer taken for a whole
/// one (`State::node_to_ask_again`), by a silent node's sample held on
/// (`State::waited_whole_get`), or by a second get asked again.
#[test]
fn a_node_that_began_to_answer_is_asked_once_more_and_a_silent_one_is_not() {
    for (linked, answered) in [(true, true), (true, false), (false, true)] {
        let script = Script::new(1);
        let node = SessionZid::new(&[0x02]).unwrap();
        if !linked {
            script.behind.lock().unwrap().push(node);
        }
        let (_subscriber, delivered, misses) = recovering_nothing(&script);
        script.callback(0)(&sample(5, 15).record());
        script.callback(0)(&other_source(8, 38).record());
        script.reply(0, 0, &reply(3, 13));
        assert!(delivered.lock().unwrap().is_empty(), "CONTROL: held");
        script.time_out_leg(0, 0);
        let key = format!("demo/data/@adv/*/{}/**", publisher_hex());
        let whom: &[_] = if linked {
            &[Some(node)]
        } else {
            &[Some(node), None]
        };
        let asked: Vec<_> = whom.iter().map(|to| (key.clone(), *to)).collect();
        assert_eq!(script.asked_of(1), asked);
        let get = whom.len();
        assert_eq!(*delivered.lock().unwrap(), [38], "of the silent node");
        for sn in 3..=4 {
            script.reply(get, 0, &reply(sn, 10 + sn as u8));
        }
        if answered {
            script.end_leg(get, 0);
        } else {
            script.time_out_leg(get, 0);
        }
        assert_eq!(*delivered.lock().unwrap(), [38, 13, 14, 15]);
        assert!(misses.lock().unwrap().is_empty());
        assert_eq!(script.get_count(), get + 1, "asked once");
    }
}

/// What waited a get and the second one of its node goes on at that one's end, though a get of a
/// node that came meanwhile is out still. Turned red by a sample held for a third get
/// (`State::ended_beside_others`).
#[test]
fn a_sample_waits_no_third_get() {
    let script = Script::new(1);
    let (_subscriber, delivered, _misses) = recovering_nothing(&script);
    script.callback(0)(&sample(5, 15).record());
    script.reply(0, 0, &reply(3, 13));
    script.time_out_leg(0, 0);
    script.node_comes(0x04);
    tell_room(&script, false);
    assert_eq!(script.get_count(), 3, "CONTROL: a node that came");
    script.reply(1, 0, &reply(4, 14));
    assert!(delivered.lock().unwrap().is_empty(), "held for the second");
    script.time_out_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [13, 14, 15]);
    assert!(!script.get_over(2), "CONTROL: the third is out");
}

/// A node a history get left out for want of room is asked by that get's end though another came, and
/// was asked, between its link's room and that end. Turned red by an end that asks the nodes past the last
/// one noted (`State::nodes_at_ask`), which the one that came is, so nobody is asked.
#[test]
fn a_node_with_room_is_asked_though_a_later_one_was_asked_ahead_of_it() {
    let script = Script::new(1);
    script.opens.store(true, Ordering::SeqCst);
    let (_subscriber, delivered, misses) = recovering_nothing(&script);
    script.callback(0)(&sample(5, 15).record());
    let node = |zid| Some(SessionZid::new(&[zid]).unwrap());
    let came = script.came.fetch_add(1, Ordering::SeqCst) + 2;
    (script.opening.lock().unwrap()).push((came, node(0x04)));
    tell_room(&script, false);
    let whole = |of| ("demo/data/@adv/**".to_owned(), node(of));
    assert_eq!(script.asked_of(1), [whole(0x04)], "CONTROL: as it comes");
    script.leave_unasked(0, 0, &[2]);
    assert_eq!(script.asked_of(1), [whole(0x04), whole(0x02)]);
    script.reply(2, 0, &reply(4, 14));
    script.end_leg(2, 0);
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [14, 15]);
    assert!(misses.lock().unwrap().is_empty());
    assert_eq!(script.get_count(), 3, "each once");
}

/// The second get of a node whose link had no room for it is asked again as the second once that has
/// some, whether or not another node came since, which is asked by itself: what is held waits for the
/// answer, and goes on at that get's end with no third asked. Turned red by a get left
/// unasked that ends the node's wait (`State::node_unasked`), which hands the held sample on and drops
/// the older.
#[test]
fn a_second_get_a_full_link_did_not_take_is_asked_again_as_the_second() {
    for beside in [false, true] {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = recovering_nothing(&script);
        script.callback(0)(&sample(5, 15).record());
        script.reply(0, 0, &reply(3, 13));
        script.time_out_leg(0, 0);
        let node = |zid| Some(SessionZid::new(&[zid]).unwrap());
        let again = (
            format!("demo/data/@adv/*/{}/**", publisher_hex()),
            node(0x02),
        );
        let second = std::slice::from_ref(&again);
        assert_eq!(script.asked_of(1), second, "CONTROL: the second");
        if beside {
            script.node_comes(0x04);
        }
        tell_room(&script, false);
        let came = ("demo/data/@adv/**".to_owned(), node(0x04));
        let of_the_one_that_came = if beside { vec![came] } else { vec![] };
        assert_eq!(script.asked_of(2), of_the_one_that_came);
        script.leave_unasked(1, 0, &[2]);
        let get = 2 + of_the_one_that_came.len();
        assert_eq!(script.asked_of(get), [again], "beside {beside}");
        assert!(delivered.lock().unwrap().is_empty(), "held, {beside}");
        script.reply(get, 0, &reply(4, 14));
        script.time_out_leg(get, 0);
        assert_eq!(*delivered.lock().unwrap(), [13, 14, 15], "{beside}");
        assert!(misses.lock().unwrap().is_empty(), "{beside}");
        assert_eq!(script.get_count(), get + 1, "no third, {beside}");
    }
}

/// A cache that begins each answer and falls silent is sent two gets and no third, though its link had
/// no room for the second as it was asked: what is counted is what reached the cache, whatever each get
/// was for. Turned red by the refused second asked again as a first (`ask_node_unasked`), which its
/// own time then has asked once more.
#[test]
fn a_cache_that_falls_silent_is_sent_no_third_get_past_a_full_link() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = recovering_nothing(&script);
    script.callback(0)(&sample(5, 15).record());
    script.reply(0, 0, &reply(3, 13));
    script.time_out_leg(0, 0);
    assert_eq!(script.get_count(), 2, "CONTROL: the second");
    script.leave_unasked(1, 0, &[2]);
    let mut get = 2;
    while get < script.get_count() {
        script.reply(get, 0, &reply(4, 14));
        script.time_out_leg(get, 0);
        get += 1;
        assert!(get < 10, "asked without end");
    }
    let refused = 1;
    assert_eq!(get - refused, 2, "gets that reached the cache");
    assert_eq!(*delivered.lock().unwrap(), [13, 14, 15]);
    assert!(misses.lock().unwrap().is_empty());
}

/// Two nodes whose links had no room for the second gets of each are asked again by one get each, once
/// both have some, and what is held of each waits for its own. Turned red by the end of the first of
/// those gets passing over the room of the other's node (`ask_node_unasked`), whose held sample then
/// goes on and drops the older, or by one that asks every node with room.
#[test]
fn two_second_gets_full_links_did_not_take_are_each_asked_again() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = recovering_nothing(&script);
    let of_the_other = || Some(SourceInfo::new(&[0x04], 7, 5));
    let given = |sn: u32, v: u8| {
        let mut given = reply(sn, v);
        if let InboundReplyBody::Put { source_info, .. } = &mut given.body {
            *source_info = Some(SourceInfo::new(&[0x04], 7, sn));
        }
        given
    };
    script.callback(0)(&sample(5, 15).record());
    let mut live = sample(5, 25);
    live.source_info = of_the_other();
    script.callback(0)(&live.record());
    script.reply(0, 0, &reply(3, 13));
    script.reply(0, 0, &given(3, 23));
    script.time_out_leg(0, 0);
    let seconds = script.asked_of(1);
    let node = |zid| Some(SessionZid::new(&[zid]).unwrap());
    let nodes: Vec<_> = seconds.iter().map(|(_, node)| *node).collect();
    assert_eq!(nodes, [node(0x02), node(0x04)], "CONTROL: one of each");
    script.leave_unasked(1, 0, &[2]);
    assert_eq!(script.asked_of(3), seconds[..1]);
    script.leave_unasked(2, 0, &[4]);
    assert_eq!(script.asked_of(3), seconds);
    assert!(delivered.lock().unwrap().is_empty(), "held");
    script.reply(3, 0, &reply(4, 14));
    script.time_out_leg(3, 0);
    assert_eq!(*delivered.lock().unwrap(), [13, 14, 15]);
    script.reply(4, 0, &given(4, 24));
    script.time_out_leg(4, 0);
    assert_eq!(*delivered.lock().unwrap(), [13, 14, 15, 23, 24, 25]);
    assert!(misses.lock().unwrap().is_empty());
    assert_eq!(script.get_count(), 5, "no third of either");
}

/// A node whose link had no room for a hole's get is asked for the hole again and for nothing else,
/// though the subscriber waits for the next node to come since a history of its ran out of time.
/// Turned red by a node with room again whose every history is asked for (`read_left`), as one source's get
/// names no other's.
#[test]
fn a_node_with_room_again_is_not_the_next_that_comes() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = told_of_room(&script);
    script.time_out_leg(0, 0);
    script.callback(0)(&sample(0, 10).record());
    script.callback(0)(&sample(2, 12).record());
    assert_eq!(script.get_count(), 2, "CONTROL: the hole's");
    tell_room(&script, false);
    assert_eq!(script.get_count(), 2, "nobody came");
    script.leave_unasked(1, 0, &[2]);
    tell_room(&script, false);
    let asked = script.asked_of(1);
    assert_eq!(asked.len(), 2, "the hole's once more: {asked:?}");
    assert_eq!(asked[0], asked[1]);
    script.reply(2, 0, &reply(1, 11));
    script.answer_leg(2, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12]);
    assert!(misses.lock().unwrap().is_empty());
    script.node_comes(0x04);
    tell_room(&script, false);
    assert_eq!(script.get_count(), 4, "CONTROL: the next is asked");
}

/// A late publisher's history that began to come as its get ran out of its time is asked for once
/// more, and one of which nothing came is not. Turned red by the source's get taken for a hole's
/// (`State::out_of_time`), or by one asked again without end (`State::source_to_ask_again`).
#[test]
fn a_late_publishers_history_out_of_time_is_asked_once_more_if_it_began() {
    for began in [true, false] {
        let script = Script::new(1);
        let (_subscriber, delivered, _misses) = told_of_room(&script);
        script.end_leg(0, 0);
        let token = format!("demo/data/@adv/pub/{}/7/_", publisher_hex());
        script.token_callback(0)(LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: &token,
            token_id: 1,
        });
        script.callback(0)(&sample(5, 15).record());
        if began {
            script.reply(1, 0, &reply(3, 13));
        }
        script.time_out_leg(1, 0);
        if !began {
            assert_eq!(*delivered.lock().unwrap(), [15]);
            assert_eq!(script.get_count(), 2, "of a node that said nothing");
            continue;
        }
        let keys = keys_asked(&script);
        assert_eq!((keys.len(), &keys[2]), (3, &keys[1]));
        assert!(delivered.lock().unwrap().is_empty(), "held for the second");
        for sn in 3..=4 {
            script.reply(2, 0, &reply(sn, 10 + sn as u8));
        }
        script.time_out_leg(2, 0);
        assert_eq!(*delivered.lock().unwrap(), [13, 14, 15]);
        assert_eq!(script.get_count(), 3, "asked once");
    }
}

/// The first live sample of a source held for the history asks the source's cache for all it has.
/// That get, out of its time, is asked once more where its answer began, and the sample goes on
/// where it did not; one that waited the history's whole time before waits for that get alone.
/// Turned red by a get of a source nothing was handed on of taken for a hole's
/// (`State::out_of_time`), or by a sample let go of while its own get is out or held for a third
/// (`State::waited_whole_get`).
#[test]
fn a_source_asked_for_all_it_has_is_asked_once_more_if_it_began() {
    for (history_answered, began) in [(true, true), (true, false), (false, true)] {
        let script = Script::new(1);
        let (_subscriber, delivered, _misses) = told_of_room(&script);
        script.callback(0)(&sample(5, 15).record());
        if history_answered {
            script.end_leg(0, 0);
        } else {
            script.time_out_leg(0, 0);
        }
        let keys = keys_asked(&script);
        assert_eq!(keys.len(), 2, "CONTROL: the source's own get: {keys:?}");
        assert!(delivered.lock().unwrap().is_empty(), "held for it");
        for sn in 3..5 {
            if began {
                script.reply(1, 0, &reply(sn, 10 + sn as u8));
            }
        }
        script.time_out_leg(1, 0);
        let again = history_answered && began;
        assert_eq!(script.get_count(), 2 + usize::from(again));
        if again {
            assert!(delivered.lock().unwrap().is_empty(), "held for the second");
            assert_eq!(keys_asked(&script)[2], keys[1]);
            script.time_out_leg(2, 0);
            assert_eq!(script.get_count(), 3, "asked once");
        }
        let whole: &[u8] = if began { &[13, 14, 15] } else { &[15] };
        assert_eq!(*delivered.lock().unwrap(), whole);
    }
}

/// While a history nobody ends holds a source's first samples back, each live one asks the source
/// again as its get before is answered, and the end of any of those gets may be lost: the samples go
/// on once the time of the first has passed, whichever was lost and however late it was asked. A
/// hole after them is asked for with a whole get's time. Turned red by a get asked again with a time
/// of its own (`State::first_by`), which holds them for up to a second history's, or by one of a
/// hole cut to the first samples' time.
#[test]
fn first_samples_wait_no_longer_than_their_first_get_would_be_out() {
    const CAME: u64 = 1_000;
    let over = CAME + get_timeout();
    for lost_at in [CAME, CAME + 1, get_timeout() / 2, get_timeout() - 1] {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = told_of_room(&script);
        let mut whole = vec![0];
        script.time_comes(CAME);
        script.callback(0)(&sample(0, 0).record());
        if lost_at != CAME {
            script.end_leg(1, 0);
            script.time_comes(lost_at);
            script.callback(0)(&sample(1, 1).record());
            whole.push(1);
        }
        let last = script.get_count() - 1;
        assert!(!script.get_over(last), "CONTROL: the get whose end is lost");
        script.time_comes(get_timeout());
        assert!(script.get_over(0), "CONTROL: the history ran out of time");
        assert!(
            delivered.lock().unwrap().is_empty(),
            "held for the source's"
        );
        script.time_comes(over);
        assert_eq!(*delivered.lock().unwrap(), whole, "lost at {lost_at}");
        assert_eq!(script.gets_out().count(), 0, "no more is asked for them");

        script.callback(0)(&sample(9, 9).record());
        let hole = script.gets.lock().unwrap().last().map(|get| get.over_by);
        assert_eq!(hole, Some(over + get_timeout()));
        assert!(misses.lock().unwrap().is_empty());
    }
}

/// A second get the engine has no row for leaves the history owed, for which what is held back
/// waits. Turned red by a refused get whose source is let go of (`ask_again`).
#[test]
fn a_second_get_no_row_is_left_for_leaves_the_history_owed() {
    let script = Script::new(1);
    let (_subscriber, delivered, _misses) = recovering_nothing(&script);
    script.callback(0)(&sample(5, 15).record());
    script.reply(0, 0, &reply(3, 13));
    with_gets_refused(&script, || script.time_out_leg(0, 0));
    assert_eq!(script.get_count(), 1, "CONTROL: refused");
    assert!(delivered.lock().unwrap().is_empty(), "held for it");
    tell_room(&script, false);
    assert_eq!(keys_asked(&script)[1], "demo/data/@adv/**");
    script.reply(1, 0, &reply(4, 14));
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [13, 14, 15]);
}

/// Two gets of one publisher that found no row as they were asked again, a hole's recovery and the
/// history its token asked for, are asked once as a row comes, and the end of that one get lets go of
/// what the publisher's samples waited for: the hole told where no cache answers, and what comes
/// after delivered. CONTROL: both were out, and neither found a row. Turned red by a second debt
/// counted beside the one that stands (`State::owe_recovery`), whose count no get's end gives back,
/// so the publisher's samples are held for good.
#[test]
fn two_gets_of_a_publisher_refused_a_row_owe_it_one() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = told_of_room(&script);
    script.end_leg(0, 0);
    script.callback(0)(&sample(0, 10).record());
    script.callback(0)(&sample(2, 12).record());
    script.token_callback(0)(LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
        token_id: 1,
    });
    assert_eq!(script.get_count(), 3, "CONTROL: a recovery and a history");
    with_gets_refused(&script, || {
        script.leave_unasked(1, 0, &[2]);
        script.leave_unasked(2, 0, &[2]);
    });
    assert_eq!(script.get_count(), 3, "CONTROL: both refused");
    assert_eq!(*delivered.lock().unwrap(), [10], "CONTROL: held for them");
    tell_room(&script, false);
    assert_eq!(script.get_count(), 4, "one get asks for what both would");
    script.answer_leg(3, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 12]);
    assert_eq!(*misses.lock().unwrap(), [1], "the hole no cache filled");
    script.callback(0)(&sample(3, 13).record());
    assert_eq!(*delivered.lock().unwrap(), [10, 12, 13], "and goes on");
}

/// A subscriber of the history that detects no late publisher, declared while its session's
/// opening stands on `script`, its startup get answered.
fn declared_in_opening(script: &Arc<Script>, options: AdvancedSubscriberOptions) -> Recorded {
    script.tells_room.store(true, Ordering::SeqCst);
    script.opens.store(true, Ordering::SeqCst);
    let recorded = recording(script, options.with_history(HistoryConfig::new()));
    assert_eq!(keys_asked(script), ["demo/data/@adv/**"], "the startup get");
    script.end_leg(0, 0);
    recorded
}

/// Each node a link of the session's opening comes to is asked its history once, of it alone, and
/// what is live is held for the answer, whichever of the two the engine tells the column of first;
/// a node that comes once the opening is over is not asked. Turned red by an opening not asked of
/// at the walk's start or at the startup get (`ask_opening`), or by a get of it asked of every node.
#[test]
fn a_node_of_the_opening_is_asked_its_history_as_it_comes() {
    let script = Script::new(1);
    let node = |byte: u8| SessionZid::new(&[byte]).unwrap();
    let options = AdvancedSubscriberOptions::new();
    let (_subscriber, delivered, _misses) = declared_in_opening(&script, options);
    tell_room(&script, false);
    assert_eq!(script.get_count(), 1, "CONTROL: no node came");
    let comes = |count: u32| {
        let came = (count, Some(node(count as u8)));
        script.opening.lock().unwrap().push(came);
        script.came.fetch_add(1, Ordering::SeqCst);
    };
    let addressed = |get: usize| {
        let gets = script.gets.lock().unwrap();
        (gets[get].keyexpr.clone(), gets[get].addressed)
    };
    let asked = |byte: u8| {
        (
            "demo/data/@adv/**".to_owned(),
            (Some(node(byte)), Locality::Remote),
        )
    };
    comes(2);
    tell_room(&script, false);
    assert_eq!((script.get_count(), addressed(1)), (2, asked(2)));
    script.callback(0)(&sample(5, 15).record());
    assert!(delivered.lock().unwrap().is_empty(), "held for the history");
    script.reply(1, 0, &reply(4, 14));
    for get in script.gets_out().collect::<Vec<_>>() {
        script.end_leg(get, 0);
    }
    assert_eq!(*delivered.lock().unwrap(), [14, 15]);
    let before = script.get_count();
    comes(3);
    script.callback(0)(&sample(6, 16).record());
    assert_eq!(addressed(before), asked(3), "asked ahead of the sample");
    script.opens.store(false, Ordering::SeqCst);
    for get in script.gets_out().collect::<Vec<_>>() {
        script.end_leg(get, 0);
    }
    let before = script.get_count();
    script.came.fetch_add(1, Ordering::SeqCst);
    tell_room(&script, false);
    assert_eq!(script.get_count(), before, "one that comes late");
}

/// A subscriber declared as its session's first link comes up asks the link's node its history once,
/// wherever in the declaration the link comes, before it or after it, and what is live waits for that
/// one answer, which goes on as it comes however much longer than the hold-back it is and names no
/// publisher. Turned red by a node that came before the startup get chose its links and is taken for
/// one that came after (`State::every_node_asked`), whose second answer has a full hold-back ask for a
/// third, by one that came after and is asked by none, or by a get that found no node taken for one
/// whose answer the next brings again (`State::asked_nobody`).
#[test]
fn a_link_that_comes_up_as_the_subscriber_is_declared_is_asked_once() {
    const LONG: u8 = 60;
    let brought = |v: u8| {
        let mut reply = reply(0, v);
        if let InboundReplyBody::Put {
            payload,
            source_info,
            timestamp,
            ..
        } = &mut reply.body
        {
            *payload = RxBytes::from(vec![v; 400]);
            *source_info = None;
            *timestamp = Some(TimestampHint::new(u64::from(v), &[0x02]).unwrap());
        }
        reply
    };
    let mut live = sample(0, LONG + 1);
    live.source_info = None;
    live.timestamp = Some(TimestampHint::new(u64::from(LONG) + 1, &[0x02]).unwrap());
    let mut among = 0;
    for comes_in in 1..=16 {
        let given = AtomicU64::new(0);
        let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
        let mut words = Vec::new();
        let script = Script::new(1);
        script.tells_room.store(true, Ordering::SeqCst);
        script.opens.store(true, Ordering::SeqCst);
        script.lone.store(true, Ordering::SeqCst);
        script.comes_in.store(comes_in, Ordering::SeqCst);
        let mut one = sample(0, 0);
        one.payload = RxBytes::from(vec![0; 400]);
        let lent = lent_core_over(
            &mut core,
            &mut words,
            bytes_of_records(16, &one.record()),
            crate::advanced_cache::Overflow::EvictOldest,
            &given,
        );
        let (subscriber, delivered) = asking_history_in(&script, lent);
        let after = script.lone.load(Ordering::SeqCst);
        if after {
            script.comes_in.store(1, Ordering::SeqCst);
        }
        tell_room(&script, false);
        script.callback(0)(&live.record());
        assert!(delivered.lock().unwrap().is_empty(), "held, {comes_in}");
        tell_room(&script, false);
        let mut answered = 0;
        while !script.gets_over() {
            let out: Vec<_> = script.gets_out().collect();
            answered += out.len();
            assert!(answered < 8, "asked on and on, {comes_in}");
            for v in 1..=LONG {
                for &get in &out {
                    script.reply(get, 0, &brought(v));
                }
            }
            for get in out {
                script.answer_leg(get, 0);
            }
            tell_room(&script, false);
        }
        let whole: Vec<u8> = (1..=LONG + 1).collect();
        assert_eq!(*delivered.lock().unwrap(), whole, "{comes_in}");
        let asked = script.asked_of(0);
        assert_eq!(answered, 1, "one get asks the node, {comes_in}: {asked:?}");
        drop(subscriber);
        among += u32::from(!after);
    }
    assert!((3..16).contains(&among), "CONTROL: within {among} of them");
}

/// An engine that names no node is asked for every node's history again, and a subscriber that asks
/// its own session alone asks nothing. Turned red by a node of no name passed over, or by a get
/// asked past the subscriber's locality (`asks_nodes`).
#[test]
fn a_node_of_the_opening_without_a_name_has_every_node_asked() {
    for (locality, gets) in [(Locality::Any, 2), (Locality::SessionLocal, 1)] {
        let script = Script::new(1);
        let options = AdvancedSubscriberOptions::new().with_get_locality(locality);
        let _recorded = declared_in_opening(&script, options);
        script.opening.lock().unwrap().push((2, None));
        script.came.fetch_add(1, Ordering::SeqCst);
        tell_room(&script, false);
        tell_room(&script, false);
        assert_eq!(script.get_count(), gets, "{locality:?}");
        assert!(script
            .gets
            .lock()
            .unwrap()
            .iter()
            .all(|get| get.addressed == (None, locality)));
    }
}

/// A live sample that comes before the engine told of its node asks the history itself and is held
/// for it, so the older ones come first and none is lost. Turned red by a first sample handed on
/// at once, past which the whole history is a duplicate.
#[test]
fn the_first_sample_of_a_node_asks_the_history_no_node_was_asked() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = declared_alone(&script);
    script.lone.store(false, Ordering::SeqCst);
    script.callback(0)(&sample(5, 15).record());
    assert_eq!(keys_asked(&script)[1], "demo/data/@adv/**");
    assert!(delivered.lock().unwrap().is_empty(), "held for the history");
    for sn in 2..=5 {
        script.reply(1, 0, &reply(sn, 10 + sn as u8));
    }
    for get in 1..script.get_count() {
        script.end_leg(get, 0);
    }
    assert_eq!(*delivered.lock().unwrap(), [12, 13, 14, 15]);
    assert!(misses.lock().unwrap().is_empty());
    tell_room(&script, false);
    assert_eq!(
        keys_asked(&script)
            .iter()
            .filter(|key| *key == "demo/data/@adv/**")
            .count(),
        2,
        "the engine's word asks no more"
    );
}

/// While a session reaches no node, its own samples go on as they are put, with no get asked for
/// each. Turned red by a wait for a node that holds them back.
#[test]
fn a_lone_sessions_own_samples_are_not_held_for_a_history() {
    let script = Script::new(1);
    let (_subscriber, delivered, _misses) = declared_alone(&script);
    for sn in 0..3 {
        script.callback(0)(&sample(sn, 10 + sn as u8).record());
    }
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12]);
    assert_eq!(script.get_count(), 1, "the startup get alone");
}

/// The first live sample of a numbered source, while a peer still tells what it declares, asks the
/// source's cache and is held for what it answers, as its publisher's token would have it; what
/// follows goes on as it comes and asks nothing. Turned red by a first sample handed on ahead of
/// the token, past which every older value is a duplicate (`State::stops_at_first`), or by one lost
/// or admitted twice.
#[test]
fn the_first_sample_of_a_source_asks_its_cache_while_a_peer_declares() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = told_of_room(&script);
    script.end_leg(0, 0);
    script.telling.store(true, Ordering::SeqCst);
    let mut live = script.callback(0);
    live(&sample(5, 15).record());
    let asked = keys_asked(&script);
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(
        asked[1],
        format!("demo/data/@adv/*/{}/7/**", publisher_hex())
    );
    live(&sample(6, 16).record());
    assert!(delivered.lock().unwrap().is_empty(), "held for its history");
    for sn in 2..=5 {
        script.reply(1, 0, &reply(sn, 10 + sn as u8));
    }
    script.end_leg(1, 0);
    live(&sample(7, 17).record());
    assert_eq!(*delivered.lock().unwrap(), [12, 13, 14, 15, 16, 17]);
    assert!(misses.lock().unwrap().is_empty());
    assert_eq!(script.get_count(), 2, "asked once");
}

/// A first sample asks nothing and goes on at once where every peer told what it declares, where the
/// subscriber detects no late publisher, and of a publisher of this session. Turned red by a get
/// asked for any of the three, or by one of them held.
#[test]
fn a_first_sample_asks_nothing_where_no_token_can_be_on_its_way() {
    let recovers = || AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());
    let detects = || recovers().with_history(HistoryConfig::new().detect_late_publishers());
    let mut own = sample(5, 15);
    own.source_info = Some(SourceInfo::new(&ZID, 7, 5));
    for (options, telling, first) in [
        (detects(), false, sample(5, 15)),
        (
            recovers().with_history(HistoryConfig::new()),
            true,
            sample(5, 15),
        ),
        (detects(), true, own),
    ] {
        let script = Script::new(1);
        let (_subscriber, delivered, _misses) = recording(&script, options);
        script.end_leg(0, 0);
        script.telling.store(telling, Ordering::SeqCst);
        script.callback(0)(&first.record());
        assert_eq!(script.get_count(), 1, "the startup get alone");
        assert_eq!(*delivered.lock().unwrap(), [15]);
    }
}

/// The node of a router, which the script's session reaches some publishers through.
const ROUTER: u8 = 0x09;

/// What a publisher that came back, or was never heard of, names its samples by, and the link they come
/// over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NamedBy {
    /// A number of its own.
    Number,
    /// The time its own session stamped, over that session's own link or through another node.
    Time { direct: bool },
    /// The time another session stamped, over the link of the publisher's own.
    AnothersTime,
}

impl NamedBy {
    /// Each of them.
    const EACH: [Self; 4] = [
        Self::Number,
        Self::Time { direct: true },
        Self::Time { direct: false },
        Self::AnothersTime,
    ];

    /// The token of the publisher.
    fn token(self) -> String {
        let of = if self == Self::Number { "7" } else { "uhlc" };
        format!("demo/data/@adv/pub/{}/{of}/_", publisher_hex())
    }

    /// Its `v`th sample, live.
    fn live(self, v: u8) -> Sample {
        match self {
            Self::Number => sample(u32::from(v), v),
            Self::Time { .. } => stamped_live(v),
            Self::AnothersTime => {
                let mut sample = stamped_live(v);
                sample.timestamp = TimestampHint::new(u64::from(v) << 32, &[0x05]);
                sample
            }
        }
    }

    /// The same one, as its cache answers.
    fn kept(self, v: u8) -> InboundReply {
        let mut kept = match self {
            Self::Number => return reply(u32::from(v), v),
            _ => stamped(v),
        };
        if let (Self::AnothersTime, InboundReplyBody::Put { timestamp, .. }) =
            (self, &mut kept.body)
        {
            *timestamp = TimestampHint::new(u64::from(v) << 32, &[0x05]);
        }
        kept
    }

    /// Hand `v` to `script`'s first subscription as it comes live.
    fn puts(self, script: &Arc<Script>, v: u8) {
        let over = match self {
            Self::Time { direct: false } => [ROUTER],
            _ => [0x02],
        };
        // A router's word of a node comes ahead of what that puts.
        let untold = over != [ROUTER] && script.telling.load(Ordering::SeqCst);
        let link = if untold { script.last_link() } else { 0 };
        let sample = self.live(v);
        let record = (sample.record()).stating_link_peer(SessionZid::new(&over).ok());
        script.callback(0)(&record.stating_untold_link(link));
    }
}

/// A node of `script`'s comes by a new link, over which it is still telling what it declares.
fn comes_telling(script: &Script) {
    script.came.fetch_add(1, Ordering::SeqCst);
    script.telling.store(true, Ordering::SeqCst);
}

/// Tell `script`'s first subscription that the token `keyexpr` is of `kind`.
fn token_told(script: &Arc<Script>, kind: LivelinessSampleKind, keyexpr: &str) {
    script.token_callback(0)(LivelinessSample {
        kind,
        keyexpr,
        token_id: 1,
    });
}

/// A subscriber of late publishers that recovers no hole, its startup get over.
fn detecting(script: &Arc<Script>) -> Recorded {
    script.tells_room.store(true, Ordering::SeqCst);
    let history = HistoryConfig::new().detect_late_publishers();
    let recorded = recording(
        script,
        AdvancedSubscriberOptions::new().with_history(history),
    );
    script.answer_leg(0, 0);
    recorded
}

/// A value of a publisher that comes back, ahead of its token, has the publisher's cache asked as the
/// token would, and waits for what it put while it was away: whatever names its samples, and through
/// whatever it is reached. The token that follows joins that get, and what comes after goes on at once.
/// Turned red by a value that goes on past the older ones, which are then late.
#[test]
fn a_value_of_a_publisher_that_came_back_waits_for_its_history_ahead_of_its_token() {
    for by in NamedBy::EACH {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = detecting(&script);
        token_told(&script, LivelinessSampleKind::Put, &by.token());
        assert_eq!(script.get_count(), 2, "CONTROL: {by:?} is asked");
        script.reply(1, 0, &by.kept(1));
        script.answer_leg(1, 0);
        by.puts(&script, 2);
        assert_eq!(*delivered.lock().unwrap(), [1, 2], "CONTROL: {by:?}");
        token_told(&script, LivelinessSampleKind::Delete, &by.token());
        comes_telling(&script);
        by.puts(&script, 5);
        assert_eq!(script.get_count(), 3, "{by:?}: {:?}", keys_asked(&script));
        let node = format!("demo/data/@adv/*/{}/", publisher_hex());
        assert!(keys_asked(&script)[2].starts_with(&node), "{by:?}");
        token_told(&script, LivelinessSampleKind::Put, &by.token());
        assert_eq!(script.get_count(), 3, "{by:?}: asked once");
        by.puts(&script, 6);
        for v in 3..=5 {
            script.reply(2, 0, &by.kept(v));
        }
        assert_eq!(*delivered.lock().unwrap(), [1, 2], "{by:?}: held");
        script.answer_leg(2, 0);
        by.puts(&script, 7);
        assert_eq!(*delivered.lock().unwrap(), [1, 2, 3, 4, 5, 6, 7], "{by:?}");
        assert!(misses.lock().unwrap().is_empty(), "{by:?}");
        assert_eq!(script.get_count(), 3, "{by:?}: nothing more");
    }
}

/// The first value of a publisher nothing was heard of, while its node still tells what it declares, waits
/// for its history whatever names its samples. One reached through a router is told of by that ahead of
/// what it puts. Turned red by one that goes on for want of a number.
#[test]
fn a_first_value_waits_for_its_history_whatever_names_it() {
    for by in (NamedBy::EACH.into_iter()).filter(|by| *by != NamedBy::Time { direct: false }) {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = detecting(&script);
        comes_telling(&script);
        by.puts(&script, 3);
        assert_eq!(script.get_count(), 2, "{by:?}");
        token_told(&script, LivelinessSampleKind::Put, &by.token());
        assert_eq!(script.get_count(), 2, "{by:?}: asked once");
        for v in 1..=3 {
            script.reply(1, 0, &by.kept(v));
        }
        assert!(delivered.lock().unwrap().is_empty(), "{by:?}: held");
        script.answer_leg(1, 0);
        by.puts(&script, 4);
        assert_eq!(*delivered.lock().unwrap(), [1, 2, 3, 4], "{by:?}");
        assert!(misses.lock().unwrap().is_empty(), "{by:?}");
        assert_eq!(script.get_count(), 2, "{by:?}: nothing more");
    }
}

/// The first value over the link of a node nothing was heard of, which is still telling what it declares,
/// waits for that node's history though the session that stamped it is known by another's: its token may
/// come behind it. The CONTROLS go on at once: over a link that told all, and one of the node again once
/// its history is over. Turned red by a value that stops only where its own source is new.
#[test]
fn a_value_stamped_by_a_session_already_heard_waits_for_the_node_it_came_from() {
    let by = NamedBy::AnothersTime;
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = detecting(&script);
    let puts = |v: u8, over: u8, untold_link: u32| {
        let sample = by.live(v);
        let record = (sample.record()).stating_link_peer(SessionZid::new(&[over]).ok());
        script.callback(0)(&record.stating_untold_link(untold_link));
    };
    puts(1, 0x05, 0);
    comes_telling(&script);
    puts(2, 0x03, 0);
    assert_eq!(*delivered.lock().unwrap(), [1, 2], "CONTROL: a told link");
    assert_eq!(script.get_count(), 1, "CONTROL: a told link");
    puts(4, 0x02, script.last_link());
    assert_eq!(script.get_count(), 2);
    token_told(&script, LivelinessSampleKind::Put, &by.token());
    assert_eq!(script.get_count(), 2, "asked once");
    script.reply(1, 0, &by.kept(3));
    assert_eq!(*delivered.lock().unwrap(), [1, 2], "held");
    script.answer_leg(1, 0);
    puts(5, 0x02, script.last_link());
    assert_eq!(*delivered.lock().unwrap(), [1, 2, 3, 4, 5]);
    assert!(misses.lock().unwrap().is_empty());
    assert_eq!(script.get_count(), 2, "nothing more");
}

/// What comes of a publisher that nothing names its values by, in
/// [`what_nothing_names_its_publisher_by_is_counted_where_it_was_never_heard`].
enum Unnamed {
    /// The value live, through the router.
    Live(u8),
    /// The publisher's token, which asks its cache.
    Token,
    /// The token of a publisher of the session whose time the values bear, which asks that one's.
    TokenOfTheTime,
    /// The cache's answer to the get asked last, whole: these values, each so many times.
    Answer(core::ops::RangeInclusive<u8>, usize),
}

/// What a publisher kept that nothing names it by, its values stamped by another session and come through
/// a router, is counted once each where it is older than the first that session's values were heard from:
/// whenever that came, and however often an answer brings it. One past that is not, as nothing tells
/// whether it was heard: a cache that brings again what came live has lost nothing. Turned red by one let
/// go of and counted by none, by a count of each answer's, or by a count of what was heard.
#[test]
fn what_nothing_names_its_publisher_by_is_counted_where_it_was_never_heard() {
    use Unnamed::{Answer, Live, Token, TokenOfTheTime};
    let by = NamedBy::AnothersTime;
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers());
    let scenes: [(&str, &[Unnamed], &[u8], u64); 13] = [
        ("ahead", &[Live(4), Token, Answer(1..=3, 1)], &[4], 3),
        ("behind", &[Token, Live(4), Answer(1..=3, 1)], &[4], 3),
        ("twice each", &[Live(4), Token, Answer(1..=3, 2)], &[4], 3),
        (
            "live goes on",
            &[Live(4), Live(5), Token, Live(6), Answer(1..=6, 1), Live(7)],
            &[4, 5, 6, 7],
            3,
        ),
        (
            "asked again",
            &[
                Live(4),
                Token,
                Answer(1..=3, 1),
                Live(5),
                Token,
                Answer(1..=5, 1),
            ],
            &[4, 5],
            3,
        ),
        (
            "one older comes later",
            &[Live(4), Token, Answer(2..=3, 1), Token, Answer(1..=4, 1)],
            &[4],
            3,
        ),
        (
            "another's come later",
            &[
                Live(7),
                Token,
                Answer(1..=3, 1),
                Token,
                Answer(4..=6, 1),
                Token,
                Answer(1..=6, 1),
            ],
            &[7],
            6,
        ),
        (
            "what came between two comes later",
            &[
                Live(7),
                Token,
                Answer(1..=3, 1),
                Token,
                Answer(5..=6, 1),
                Token,
                Answer(4..=6, 1),
            ],
            &[7],
            6,
        ),
        (
            "waits for its own after",
            &[
                Live(4),
                Token,
                Answer(1..=3, 1),
                TokenOfTheTime,
                Live(9),
                Answer(1..=8, 1),
                Token,
                Answer(1..=9, 1),
            ],
            &[4, 5, 6, 7, 8, 9],
            3,
        ),
        (
            "its own brings older",
            &[
                Live(4),
                Token,
                Answer(2..=3, 1),
                TokenOfTheTime,
                Live(6),
                Answer(1..=5, 1),
            ],
            &[4, 5, 6],
            3,
        ),
        (
            "both gets out",
            &[Live(4), Token, Token, Answer(1..=3, 1)],
            &[4],
            3,
        ),
        (
            "all heard live",
            &[Live(1), Live(2), Live(3), Token, Answer(1..=3, 1)],
            &[1, 2, 3],
            0,
        ),
        (
            "some never came",
            &[Live(1), Live(4), Token, Answer(1..=4, 1)],
            &[1, 4],
            0,
        ),
    ];
    let mut wrong = Vec::new();
    for (name, comes, heard, lost) in scenes {
        counting_in(64 * 1024, &options, |script, delivered, losses| {
            script.tells_room.store(true, Ordering::SeqCst);
            script.answer_leg(0, 0);
            for come in comes {
                match come {
                    Live(v) => {
                        let sample = by.live(*v);
                        let record = sample.record();
                        let over = SessionZid::new(&[ROUTER]).ok();
                        script.callback(0)(&record.stating_link_peer(over));
                    }
                    Token | TokenOfTheTime => {
                        let asked = script.get_count();
                        let token = match come {
                            Token => by.token(),
                            _ => format!("demo/data/@adv/pub/{}/uhlc/_", hex_of(0x05)),
                        };
                        token_told(script, LivelinessSampleKind::Put, &token);
                        assert!(
                            script.get_count() > asked,
                            "CONTROL: {name}: its cache is asked"
                        );
                    }
                    Answer(values, times) => {
                        let get = script.get_count() - 1;
                        for v in values.clone() {
                            for _ in 0..*times {
                                script.reply(get, 0, &by.kept(v));
                            }
                        }
                        script.answer_leg(get, 0);
                    }
                }
            }
            let (told, counted) = (delivered.lock().unwrap(), losses.load(Ordering::SeqCst));
            if *told != heard || counted != lost {
                wrong.push(format!("{name}: {told:?}, {counted} lost"));
            }
        });
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What is noted of late values gives its room to samples that wait: from there on the earliest late one
/// stands for all, so one that came is counted no more, nor is one between it and the first heard. Turned
/// red by notes that stay while samples are let go of for want of their room, or by a count begun anew once
/// they went.
#[test]
fn the_notes_of_late_values_give_their_room_to_samples() {
    let by = NamedBy::AnothersTime;
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers());
    for full in [false, true] {
        counting_in(16 * 1024, &options, |script, _delivered, losses| {
            script.tells_room.store(true, Ordering::SeqCst);
            script.answer_leg(0, 0);
            let over_router = |sample: &Sample| {
                let over = SessionZid::new(&[ROUTER]).ok();
                script.callback(0)(&sample.record().stating_link_peer(over));
            };
            over_router(&by.live(9));
            token_told(script, LivelinessSampleKind::Put, &by.token());
            script.reply(1, 0, &by.kept(2));
            script.answer_leg(1, 0);
            assert_eq!(losses.load(Ordering::SeqCst), 1, "CONTROL: it came late");
            token_told(script, LivelinessSampleKind::Put, &by.token());
            let get = script.get_count() - 1;
            for v in 1..=if full { 30 } else { 1 } {
                let mut waits = stamped_live(v);
                waits.payload = RxBytes::from(vec![v; 2000]);
                over_router(&waits);
            }
            let before = losses.load(Ordering::SeqCst);
            let late = |v: u8| {
                script.reply(get, 0, &by.kept(v));
                losses.load(Ordering::SeqCst) - before
            };
            assert_eq!(late(2), 0, "full {full}: counted before");
            assert_eq!(late(5), u64::from(!full), "full {full}");
            assert_eq!(late(1), 1 + u64::from(!full), "full {full}: older than all");
        });
    }
}

/// The values of a node that forwards what others stamped and never says that it told all go on at once,
/// with no history asked, over a link the startup get was asked over. Turned red by a wait for the word
/// alone.
#[test]
fn a_node_with_nothing_to_tell_is_waited_for_by_no_value() {
    let by = NamedBy::AnothersTime;
    let script = Script::new(1);
    let (_subscriber, delivered, _misses) = detecting(&script);
    for v in 1..=3 {
        let sample = by.live(v);
        let record = (sample.record()).stating_link_peer(SessionZid::new(&[0x02]).ok());
        script.callback(0)(&record.stating_untold_link(script.last_link()));
        assert_eq!(delivered.lock().unwrap().last(), Some(&v));
    }
    assert_eq!(script.get_count(), 1, "no history asked");
}

/// A node that says it once it told all has its history asked by the first value read before that, though
/// its link was up as the subscriber was made: a cache it declared since is known by its token alone. So it
/// has where the engine read the end by the time the value is handed on, as that came behind the value.
/// Turned red by a wait asked of the engine's links as they stand now.
#[test]
fn a_value_read_ahead_of_its_nodes_end_waits_for_its_history() {
    use wz_session_core::sink::LinkPeer;

    for by in [NamedBy::Number, NamedBy::Time { direct: true }] {
        let script = Script::new(1);
        let (_subscriber, delivered, _misses) = detecting(&script);
        let node = SessionZid::new(&[0x02]).expect("a zid");
        let told = LinkPeer::over(node, script.last_link());
        let puts = |v: u8, of: LinkPeer| {
            let sample = by.live(v);
            script.callback(0)(&(sample.record()).stating_sender(Some(of)));
        };
        puts(2, told.until_it_ends());
        assert_eq!(script.get_count(), 2, "{by:?}");
        script.reply(1, 0, &by.kept(1));
        assert!(delivered.lock().unwrap().is_empty(), "{by:?}: held");
        script.answer_leg(1, 0);
        puts(3, LinkPeer::told(node));
        assert_eq!(*delivered.lock().unwrap(), [1, 2, 3], "{by:?}");
        assert_eq!(script.get_count(), 2, "{by:?}: nothing more");
    }
}

/// Of a node that only sent values so far, the first one over a link that came up anew waits for its
/// history, as the token of a publisher it declared while it was away may come behind: whether its own
/// session stamped it or another. What comes after over that link asks nothing more, though the node never
/// says that it told all, and the first over the next one asks again. Turned red by a node asked only where
/// nothing was heard of it or its token was told gone, or by one asked for each of its values.
#[test]
fn a_value_ahead_of_its_nodes_first_token_waits_for_its_history() {
    for by in [NamedBy::Time { direct: true }, NamedBy::AnothersTime] {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = detecting(&script);
        by.puts(&script, 1);
        assert_eq!(script.get_count(), 1, "CONTROL: {by:?} tells no publisher");
        let mut all = vec![1];
        for get in 1..=2 {
            let of = 4 * get as u8;
            comes_telling(&script);
            by.puts(&script, of);
            assert_eq!(script.get_count(), get + 1, "{by:?}, link {get}");
            token_told(&script, LivelinessSampleKind::Put, &by.token());
            by.puts(&script, of + 1);
            assert_eq!(script.get_count(), get + 1, "{by:?}, link {get}: once");
            script.reply(get, 0, &by.kept(of - 1));
            assert_eq!(*delivered.lock().unwrap(), all, "{by:?}: held");
            script.answer_leg(get, 0);
            by.puts(&script, of + 2);
            all.extend(of - 1..=of + 2);
            assert_eq!(*delivered.lock().unwrap(), all, "{by:?}, link {get}");
            assert_eq!(script.get_count(), get + 1, "{by:?}, link {get}: no more");
        }
        assert!(misses.lock().unwrap().is_empty(), "{by:?}");
    }
}

/// The first value of a node that came after the startup get was asked has its own history asked while
/// that one is out, which that node was not asked by: it is held past the end of that one. Turned red by a
/// value that goes on with the end of a get that did not reach its node.
#[test]
fn a_node_that_came_after_the_startup_get_is_asked_beside_it() {
    for by in (NamedBy::EACH.into_iter()).filter(|by| *by != NamedBy::Time { direct: false }) {
        let script = Script::new(1);
        script.tells_room.store(true, Ordering::SeqCst);
        let history = HistoryConfig::new().detect_late_publishers();
        let options = AdvancedSubscriberOptions::new().with_history(history);
        let (_subscriber, delivered, misses) = recording(&script, options);
        comes_telling(&script);
        by.puts(&script, 3);
        assert_eq!(script.get_count(), 2, "{by:?}");
        script.answer_leg(0, 0);
        assert!(delivered.lock().unwrap().is_empty(), "{by:?}: held");
        for v in 1..=2 {
            script.reply(1, 0, &by.kept(v));
        }
        script.answer_leg(1, 0);
        assert_eq!(*delivered.lock().unwrap(), [1, 2, 3], "{by:?}");
        assert!(misses.lock().unwrap().is_empty(), "{by:?}");
    }
}

/// A value asks nothing and goes on at once where a node that told all it declares took a token back: it
/// is another publisher's of that node, which its clock names alike. Turned red by a get for it.
#[test]
fn a_value_beside_a_publisher_that_went_goes_on_at_once() {
    for by in [NamedBy::Time { direct: true }, NamedBy::AnothersTime] {
        let script = Script::new(1);
        let (_subscriber, delivered, _misses) = detecting(&script);
        token_told(&script, LivelinessSampleKind::Put, &by.token());
        script.answer_leg(1, 0);
        by.puts(&script, 1);
        token_told(&script, LivelinessSampleKind::Delete, &by.token());
        by.puts(&script, 2);
        assert_eq!(*delivered.lock().unwrap(), [1, 2], "{by:?}");
        assert_eq!(script.get_count(), 2, "{by:?}");
    }
}

/// A node reached through a router is taken for gone with the last of its tokens: until then a value of
/// another publisher of it, which its clock names alike, goes on at once. A publisher with numbers is gone
/// with its own token, whatever else its node declares. Turned red by a node gone with one of its tokens,
/// or by another node's taken for its own.
#[test]
fn a_node_is_gone_with_the_last_of_its_tokens() {
    let (number, timed) = (NamedBy::Number, NamedBy::Time { direct: false });
    let of = |zid: u8| format!("demo/data/@adv/*/{}/**", hex_of(zid));
    for (by, stands, asks) in [
        (timed, Some(of(0x02)), false),
        (timed, Some(of(0x77)), true),
        (timed, None, true),
        (number, Some(of(0x02)), true),
    ] {
        let script = Script::new(1);
        let (_subscriber, delivered, _misses) = detecting(&script);
        token_told(&script, LivelinessSampleKind::Put, &by.token());
        script.answer_leg(1, 0);
        by.puts(&script, 1);
        (script.standing.lock().unwrap()).extend(stands.clone());
        token_told(&script, LivelinessSampleKind::Delete, &by.token());
        by.puts(&script, 2);
        assert_eq!(
            script.get_count(),
            2 + usize::from(asks),
            "{by:?}, {stands:?}: {:?}",
            keys_asked(&script)
        );
        if asks {
            assert_eq!(*delivered.lock().unwrap(), [1], "{by:?}, {stands:?}: held");
            script.answer_leg(2, 0);
        }
        assert_eq!(*delivered.lock().unwrap(), [1, 2], "{by:?}, {stands:?}");
    }
}

/// A subscriber that asks for no history, or asks its own session alone, waits for no node. Turned
/// red by a wait made for either, which asks a get nobody chose.
#[test]
fn a_subscriber_that_asks_no_node_waits_for_none() {
    let recovers = AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());
    let of_itself = recovers
        .clone()
        .with_history(HistoryConfig::new())
        .with_get_locality(wz_session_core::locality::Locality::SessionLocal);
    for (options, gets) in [(recovers, 0), (of_itself, 1)] {
        let script = Script::new(1);
        script.lone.store(true, Ordering::SeqCst);
        script.tells_room.store(true, Ordering::SeqCst);
        let (_subscriber, delivered, _misses) = recording(&script, options);
        assert_eq!(script.get_count(), gets, "CONTROL: what its options ask");
        script.lone.store(false, Ordering::SeqCst);
        tell_room(&script, false);
        script.callback(0)(&sample(5, 15).record());
        assert_eq!(script.get_count(), gets);
        assert_eq!(*delivered.lock().unwrap(), [15]);
    }
}

/// A late publisher that finds every source row busy has its history asked for by the get of every
/// publisher's, at once where the engine has room; one that appears while that get is out is asked
/// for again at its end, since the get may have passed its cache by. Turned red by a publisher past
/// the table whose history is never asked for, or one lost to the get already out.
#[test]
fn a_late_publisher_no_source_row_is_left_for_has_its_history_asked_for() {
    let script = Script::new(1);
    let (_subscriber, _delivered, _misses) = told_of_room(&script);
    script.end_leg(0, 0);
    let rows = wz_session_core::caps::MAX_ADVANCED_SOURCES;
    let mut sink = script.token_callback(0);
    let mut appears = |eid: usize| {
        sink(LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: &format!("demo/data/@adv/pub/{}/{eid}/_", publisher_hex()),
            token_id: u64::try_from(eid).expect("a small id"),
        });
    };
    (1..=rows).for_each(&mut appears);
    assert_eq!(script.get_count(), 1 + rows, "CONTROL: a get each");
    appears(rows + 1);
    assert_eq!(script.get_count(), 2 + rows);
    assert_eq!(keys_asked(&script)[1 + rows], "demo/data/@adv/**");
    appears(rows + 2);
    assert_eq!(script.get_count(), 2 + rows, "one is out");
    script.end_leg(1 + rows, 0);
    assert_eq!(script.get_count(), 3 + rows, "asked again at its end");
    assert_eq!(keys_asked(&script)[2 + rows], "demo/data/@adv/**");
    script.end_leg(2 + rows, 0);
    assert_eq!(script.get_count(), 3 + rows, "nothing is owed any more");
}

/// A publisher whose token the engine had no row for has its history asked for by the get of every
/// publisher's; however many are missed while that get is out, one more is asked at its end, and
/// none after that. A token on no publisher's key asks nothing. Turned red by a missed token that
/// asks nothing, or by a get for each one missed.
#[test]
fn the_histories_of_missed_tokens_are_asked_for_by_one_get() {
    let script = Script::new(1);
    let (_subscriber, _delivered, _misses) = told_of_room(&script);
    script.end_leg(0, 0);
    let row = EntityRow::from_bits(script.columns.lock().unwrap()[0].0);
    let missed = |keyexpr: &str| {
        script.walk_column(
            row,
            Entry::TokenMissed(&LivelinessSample {
                kind: LivelinessSampleKind::Put,
                keyexpr,
                token_id: 1,
            }),
        );
    };
    missed("demo/other");
    assert_eq!(script.get_count(), 1, "CONTROL: the startup get alone");
    missed(&format!("demo/data/@adv/pub/{}/7/_", publisher_hex()));
    assert_eq!(script.get_count(), 2);
    for at in 3..9 {
        missed(&format!("demo/data/@adv/pub/{}/7/_", hex_of(at)));
    }
    assert_eq!(script.get_count(), 2, "one is out");
    script.end_leg(1, 0);
    assert_eq!(script.get_count(), 3, "one for the rest");
    script.end_leg(2, 0);
    assert_eq!(script.get_count(), 3, "nothing is owed any more");
    assert_eq!(keys_asked(&script)[1..], ["demo/data/@adv/**"; 2]);
}

/// Tell `script`'s first subscription of the token `keyexpr`, which stood before it asked.
fn token_stood(script: &Script, keyexpr: &str) {
    let row = EntityRow::from_bits(script.columns.lock().unwrap()[0].0);
    let token = LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr,
        token_id: 1,
    };
    script.walk_column(row, Entry::Token(&token, true));
}

/// A publisher whose token stood is asked nothing while every publisher's history is out: an answer
/// that brings a sample of it, before the token or after, brings all of it, and what is live after its
/// end goes on at once. Turned red by a get of its own for its token, which brings the same samples again
/// (`State::joins_every`).
#[test]
fn a_publisher_that_stood_is_asked_with_every_other_once() {
    let token = format!("demo/data/@adv/pub/{}/7/_", publisher_hex());
    for first in [true, false] {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = told_of_room(&script);
        if first {
            token_stood(&script, &token);
            token_stood(&script, &token);
        }
        script.reply(0, 0, &reply(4, 14));
        if !first {
            token_stood(&script, &token);
        }
        script.reply(0, 0, &reply(5, 15));
        script.end_leg(0, 0);
        assert_eq!(*delivered.lock().unwrap(), [14, 15], "first {first}");
        assert!(misses.lock().unwrap().is_empty());
        assert_eq!(keys_asked(&script), ["demo/data/@adv/**"], "first {first}");
        script.callback(0)(&sample(6, 16).record());
        assert_eq!(*delivered.lock().unwrap(), [14, 15, 16], "nothing holds it");
        // With none out it is asked by itself.
        token_stood(&script, &token);
        assert_eq!(script.get_count(), 2);
    }
}

/// A publisher whose token stood and that no answer to every publisher's history brought a sample of
/// is asked by itself at the end of that, numbered or not, and what is live of it waits for its
/// answer. Turned red by a token taken for answered that no answer was of (`State::next_detected`).
#[test]
fn a_publisher_no_history_brought_is_asked_at_its_end() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = told_of_room(&script);
    token_stood(
        &script,
        &format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
    );
    script.callback(0)(&sample(5, 15).record());
    assert_eq!(script.get_count(), 1, "CONTROL: the startup get is out");
    script.end_leg(0, 0);
    let own = crate::advanced_ke::recovery_get_ke("demo/data", &publisher_hex(), 7);
    assert_eq!(keys_asked(&script)[1..], [own]);
    assert!(delivered.lock().unwrap().is_empty(), "held for it");
    script.reply(1, 0, &reply(4, 14));
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [14, 15]);
    assert!(misses.lock().unwrap().is_empty());
    assert_eq!(script.get_count(), 2);

    let script = Script::new(1);
    let _recorded = told_of_room(&script);
    token_stood(&script, &timestamped_token());
    assert_eq!(script.get_count(), 1, "CONTROL: the startup get is out");
    script.end_leg(0, 0);
    let asked = keys_asked(&script);
    assert_eq!(asked.len(), 2);
    let node = format!("demo/data/@adv/*/{}/", publisher_hex());
    assert!(asked[1].starts_with(&node), "{}", asked[1]);
}

/// A publisher is asked at once, every publisher's history out or not, where that may not reach it: one
/// that came since, which a node that says nothing is not to hold up, and one whose node came since. One
/// whose node may still be telling what stood is told as one that stood. Turned red by a token that waits
/// for a get its node was not asked by.
#[test]
fn a_publisher_the_history_did_not_reach_is_asked_at_once() {
    let token = format!("demo/data/@adv/pub/{}/7/_", publisher_hex());
    let put = LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &token,
        token_id: 1,
    };
    for (came, telling, gets) in [
        (false, false, 2),
        (false, true, 1),
        (true, false, 2),
        (true, true, 2),
    ] {
        let script = Script::new(1);
        let _recorded = told_of_room(&script);
        script.telling.store(telling, Ordering::SeqCst);
        if came {
            script.came.fetch_add(1, Ordering::SeqCst);
        }
        script.token_callback(0)(put);
        assert_eq!(script.get_count(), gets, "came {came}, telling {telling}");
    }
}

/// A publisher whose token stood is asked by itself at the end of every publisher's history though a get
/// of its own for what came before its first live sample was out beside that, and its samples wait for
/// both. Turned red by a wait that the end of the one get takes for the other's.
#[test]
fn a_publisher_asked_for_a_hole_waits_for_every_history_too() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = told_of_room(&script);
    script.callback(0)(&sample(5, 15).record());
    assert_eq!(script.get_count(), 2, "CONTROL: what came before it");
    token_stood(
        &script,
        &format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
    );
    assert_eq!(script.get_count(), 2);
    script.end_leg(1, 0);
    assert_eq!(script.get_count(), 2);
    script.end_leg(0, 0);
    assert!(delivered.lock().unwrap().is_empty(), "held for its history");
    assert_eq!(script.get_count(), 3);
    script.reply(2, 0, &reply(4, 14));
    script.end_leg(2, 0);
    assert_eq!(*delivered.lock().unwrap(), [14, 15]);
    assert!(misses.lock().unwrap().is_empty());
}

/// A publisher's node that gave all of its answer ends the wait of its own publishers, numbered or not,
/// while another node's answer to the same get is out: what they kept and put goes on, and one of them
/// whose token stood and that brought nothing is asked by itself. The CONTROL is another node's answer,
/// which ends none of it. Turned red by a wait that ends with the get, or by a token told after it that
/// waits for the get again (`State::joins_every`).
#[test]
fn a_node_heard_whole_ends_its_own_publishers_wait() {
    let [other, own] = [0x0C, 0x02].map(|zid| SessionZid::new(&[zid]).unwrap());
    for numbered in [true, false] {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = told_of_room(&script);
        let of = |at: u32| {
            let mut sample = sample(at, at as u8);
            if !numbered {
                sample.source_info = None;
                let time = u64::from(at) << 32;
                sample.timestamp = wz_session_core::sample::TimestampHint::new(time, &[0x02]);
            }
            sample
        };
        script.callback(0)(&of(5).record());
        let gets = script.get_count();
        if numbered {
            assert_eq!(gets, 2, "CONTROL: what came before it");
            script.end_leg(1, 0);
        }
        script.answered.lock().unwrap().push(other);
        tell_room(&script, false);
        assert!(delivered.lock().unwrap().is_empty(), "another's answer");
        script.answered.lock().unwrap().push(own);
        tell_room(&script, false);
        assert_eq!(*delivered.lock().unwrap(), [5], "numbered {numbered}");
        // Word of what it declared may come after its answer.
        let token = if numbered {
            format!("demo/data/@adv/pub/{}/7/_", publisher_hex())
        } else {
            timestamped_token()
        };
        token_stood(&script, &token);
        script.callback(0)(&of(6).record());
        assert_eq!(*delivered.lock().unwrap(), [5, 6], "nothing holds it");
        assert_eq!(script.get_count(), gets);
        script.end_leg(0, 0);
        assert_eq!(*delivered.lock().unwrap(), [5, 6], "once");
        assert!(misses.lock().unwrap().is_empty());
    }

    let script = Script::new(1);
    let (_subscriber, delivered, _) = told_of_room(&script);
    token_stood(
        &script,
        &format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
    );
    assert_eq!(script.get_count(), 1, "CONTROL: it waits for every history");
    script.answered.lock().unwrap().push(own);
    tell_room(&script, false);
    let own = crate::advanced_ke::recovery_get_ke("demo/data", &publisher_hex(), 7);
    assert_eq!(keys_asked(&script)[1..], [own]);
    script.reply(1, 0, &reply(4, 14));
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [14]);
}

/// What a publisher put goes on within one limit of a get and an eighth, where no node answers for it:
/// the get it is asked by itself, once every publisher's history ran out of its time, has no whole limit
/// of its own where samples are held already. Turned red by a get that begins the wait anew (`State::take_detected`).
#[test]
fn a_publisher_no_node_answers_for_holds_its_samples_for_one_limit() {
    let limit = get_timeout();
    let mut late = Vec::new();
    for (numbered, first) in [(true, true), (true, false), (false, true), (false, false)] {
        let script = Script::new(1);
        let (_subscriber, delivered, _) = told_of_room(&script);
        let (mut put, mut token) = (sample(5, 15), timestamped_token());
        if numbered {
            token = format!("demo/data/@adv/pub/{}/7/_", publisher_hex());
        } else {
            put.source_info = None;
            put.timestamp = wz_session_core::sample::TimestampHint::new(5 << 32, &[0x02]);
        }
        if first {
            token_stood(&script, &token);
        }
        script.callback(0)(&put.record());
        if !first {
            token_stood(&script, &token);
        }
        script.time_comes(limit);
        script.time_comes(limit + limit / 8);
        if *delivered.lock().unwrap() != [15] {
            late.push((numbered, first));
        }
    }
    assert!(late.is_empty(), "numbered, its token first: {late:?}");
}

/// A source's job whose start its engine refuses is not taken as started: the next history end
/// starts it, as each upstream's history end spawns the job of a source that has none (zenoh's
/// spawns every source's). Turned red by a refused start that marks the source's job as running
/// (`start_job`, `start_source_job`).
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(
    feature = "periodic-jobs-per-source",
    not(feature = "periodic-jobs-at-declare")
))]
#[test]
fn a_source_job_its_engine_refuses_is_started_at_the_next_history_end() {
    let script = Script::new(1);
    let options = jobs_per_source(AdvancedContract::Zenoh)
        .with_history(HistoryConfig::new().detect_late_publishers());
    let (_subscriber, _delivered, _misses) = recording(&script, options);
    script.end_leg(0, 0);
    let token = format!("demo/data/@adv/pub/{}/7/_", publisher_hex());
    let mut sink = script.token_callback(0);
    script.no_tickers.store(true, Ordering::SeqCst);
    sink(LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &token,
        token_id: 1,
    });
    script.no_tickers.store(false, Ordering::SeqCst);
    assert!(
        script.tickers.lock().unwrap().is_empty(),
        "the refused start started nothing"
    );
    assert_eq!(script.get_count(), 2, "the publisher's history get");
    sink(LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: "demo/data/@adv/pub/zz/7/_",
        token_id: 2,
    });
    assert_eq!(
        script.get_count(),
        3,
        "a history get of the unidentified one"
    );
    assert!(
        script.tickers.lock().unwrap().is_empty(),
        "not while it is out"
    );
    script.end_leg(2, 0);
    assert_eq!(
        script.tickers.lock().unwrap().len(),
        1,
        "its end starts the source's job"
    );
}

/// A subscriber's get is asked at the request default QoS, which blocks, as upstream's subscriber
/// asks with the session's get: a link with no room holds the get and the Final that ends it,
/// where a get at the wire's default QoS could lose its Final and never see its query end. The
/// CONTROL is the wire's default, which drops. Turned red by the get left at the wire's default.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_subscribers_get_is_asked_at_the_request_qos() {
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::sample::QosLevel;
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let shared = shared_on(&script, &delivered);
    let parameters = super::GetParameters::history(AdvancedContract::Zenoh, Some(4), None);
    let parts = super::asked(shared, &parameters, shared.timeout_ms).parts;
    assert_eq!(
        QosLevel::DEFAULT.congestion(),
        CongestionControl::Drop,
        "CONTROL: the wire's default drops"
    );
    assert_eq!(parts.qos, QosLevel::REQUEST);
    assert_eq!(parts.qos.congestion(), CongestionControl::Block);
}

/// The parameters of a history get are written where the caller keeps them and lent to the get's
/// options with the reply-keyexpr-any flag, which the get writes after them: nothing is allocated,
/// and the get sends the selector the owned spelling builds.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_history_gets_parameters_are_lent_and_take_no_memory() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let shared = shared_on(&script, &delivered);

    let before = allocations();
    let parameters = super::GetParameters::history(
        AdvancedContract::Zenoh,
        Some(4),
        Some(Duration::from_millis(1_500)),
    );
    let parts = super::asked(shared, &parameters, shared.timeout_ms).parts;
    let lent = (
        parts.parameters.as_ptr(),
        parts.parameters.len(),
        parts.anyke,
    );
    let during = allocations() - before;

    assert_eq!(during, 0, "the parameters and the query allocate nothing");
    assert_eq!(
        lent,
        (
            parameters.as_bytes().as_ptr(),
            parameters.as_bytes().len(),
            true
        ),
        "the get reads the caller's bytes and writes the flag after them"
    );
    assert_eq!(
        parts.sent_parameters().as_deref(),
        Some(
            crate::advanced_subscriber::plans::history_selector(
                Some(4),
                Some(Duration::from_millis(1_500))
            )
            .as_bytes()
        ),
    );
}

/// The get of the cache of the publisher `source` alone, asked of every link.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
fn on_cache_of(source: &super::super::state::SourceKey) -> super::GetOn<'_> {
    super::GetOn::Of {
        source,
        token: None,
        whole: false,
        to: None,
        within: 0,
    }
}

/// The numbered publisher of the node `0x02`, by its name.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
fn publisher_key() -> super::super::state::SourceKey {
    let named = EntityGlobalId::new(&[0x02], 7).expect("a one-byte zid");
    super::super::state::SourceKey::Sequenced(named)
}

/// The keys of a history get and of a source's get are written where the issuer keeps them: no
/// memory is taken, and each is the text the owned spelling builds.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_gets_key_is_written_in_place_and_takes_no_memory() {
    let before = allocations();
    let mut history = super::FixedKey::new();
    let mut recovery = super::FixedKey::new();
    let contract = crate::advanced_contract::AdvancedContract::Zenoh;
    let history = super::get_key(&mut history, contract, "demo/data", super::GetOn::History);
    let source = publisher_key();
    let on = on_cache_of(&source);
    let recovery = super::get_key(&mut recovery, contract, "demo/data", on);
    let during = allocations() - before;

    assert_eq!(during, 0, "writing a get's key allocates nothing");
    assert_eq!(
        history.ok(),
        Some(crate::advanced_ke::history_get_ke("demo/data").as_str())
    );
    assert_eq!(
        recovery.ok(),
        Some(crate::advanced_ke::recovery_get_ke("demo/data", &publisher_hex(), 7).as_str())
    );
}

/// Every get of a subscriber takes the one path, its key as data: the history's key, a source's
/// cache key and a token's own key, each with the parameters it is handed.
///
/// # Control
///
/// An arm of `ask` that writes another arm's key, or that drops the parameters, reds the list.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn every_get_is_asked_on_the_key_its_data_names() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let shared = shared_on(&script, &delivered);
    let parameters = super::GetParameters::history(AdvancedContract::Zenoh, Some(2), None);
    let source = publisher_key();
    for on in [
        super::GetOn::History,
        on_cache_of(&source),
        super::GetOn::Token("demo/data/@adv/pub/token"),
    ] {
        super::ask(
            shared,
            on,
            &parameters,
            super::Finish::History,
            shared.timeout_ms,
        );
    }
    let asked: Vec<(String, String)> = script
        .gets
        .lock()
        .unwrap()
        .iter()
        .map(|get| (get.keyexpr.clone(), get.stated.clone()))
        .collect();
    let stated = String::from_utf8(parameters.as_bytes().to_vec()).expect("a selector is text");
    assert_eq!(
        asked,
        [
            (
                crate::advanced_ke::history_get_ke("demo/data"),
                stated.clone()
            ),
            (
                crate::advanced_ke::recovery_get_ke("demo/data", &publisher_hex(), 7),
                stated.clone()
            ),
            ("demo/data/@adv/pub/token".to_owned(), stated),
        ]
    );
}

/// A subscription whose history key is longer than any key a session stores asks no get: the
/// get is over before it starts, which hands on what the history held back.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_history_get_whose_key_does_not_fit_ends_at_once() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let base = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES);
    let shared = shared_on_key(&script, &delivered, &base);
    let mut live = sample(0, 10);
    live.keyexpr = base.clone();
    super::walk(shared.walker(), Entry::Sample(&live.record()));
    assert_eq!(
        script.get_count(),
        0,
        "a live sample during the history asks nothing"
    );
    assert!(
        delivered.lock().unwrap().is_empty(),
        "a live sample is held while the history is in flight"
    );

    super::ask(
        shared,
        super::GetOn::History,
        &super::GetParameters::history(AdvancedContract::Zenoh, None, None),
        super::Finish::History,
        shared.timeout_ms,
    );

    assert_eq!(script.get_count(), 0, "no get is asked of the engine");
    assert_eq!(
        *delivered.lock().unwrap(),
        [10],
        "the history's end handed on what it held"
    );
}

/// A subscriber whose key fits a session but whose publishers' detection key does not is refused
/// as the engine refuses a key no row of a session holds, the key written where the declaration
/// keeps it. Turned red by a detection key made on the heap, which a scripted engine takes.
#[test]
fn a_detection_key_that_does_not_fit_refuses_the_subscriber() {
    let script = Script::new(1);
    let base = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES - 4);
    let refused = EngineSubscriber::declare(
        &engine(&script),
        base.as_str(),
        AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new().with_heartbeat()),
        |_| {},
    );
    assert!(matches!(
        refused,
        Err(HostError::Declined(Refusal::KeyTooLong))
    ));
}

/// What the lent callbacks of a machine saw.
#[derive(Default)]
struct Seen {
    samples: AtomicU64,
    last: AtomicU64,
    missed: AtomicU64,
    dropped: AtomicU64,
}

/// # Safety
/// `context` is a live `Seen`.
unsafe fn seen_sample(context: *mut core::ffi::c_void, sample: Delivery<'_>) {
    // SAFETY: the caller's.
    let seen = unsafe { &*context.cast_const().cast::<Seen>() };
    seen.samples.fetch_add(1, Ordering::SeqCst);
    seen.last
        .store(u64::from(first_byte(&sample)), Ordering::SeqCst);
}

/// # Safety
/// As [`seen_sample`]'s.
unsafe fn seen_miss(context: *mut core::ffi::c_void, miss: Miss) {
    // SAFETY: the caller's.
    let seen = unsafe { &*context.cast_const().cast::<Seen>() };
    seen.missed
        .fetch_add(u64::from(miss.nb()), Ordering::SeqCst);
}

/// # Safety
/// As [`seen_sample`]'s.
unsafe fn seen_drop(context: *mut core::ffi::c_void) {
    // SAFETY: the caller's.
    let seen = unsafe { &*context.cast_const().cast::<Seen>() };
    seen.dropped.fetch_add(1, Ordering::SeqCst);
}

/// A machine whose sample callback and first miss listener are lent takes no memory for them: it
/// calls each through its context, the lent listener hears a miss before one registered after it,
/// retracting the lent listener lets its context go, and dropping the machine lets the sample
/// callback's go, each once.
#[test]
fn lent_callbacks_take_no_memory_and_are_let_go_once() {
    let seen = Seen::default();
    let context = core::ptr::from_ref(&seen)
        .cast_mut()
        .cast::<core::ffi::c_void>();
    let registered = Arc::new(Mutex::new(Vec::new()));

    let before = allocations();
    // SAFETY: `seen` outlives the machine, and every call is made on this thread.
    let (on_sample, misses) = unsafe {
        (
            OnSample::lent(seen_sample, context, Some(seen_drop)),
            MissHandlers::lent(seen_miss, context, Some(seen_drop)),
        )
    };
    let during = allocations() - before;
    assert_eq!(during, 0, "lent callbacks allocate nothing");
    // The machine's own span is its box, not the callbacks'.
    let mut state = State::delivering_to(on_sample, misses).expect("the test's heap has room");

    let r = Arc::clone(&registered);
    let second = state.miss_handlers().register(Box::new(move |miss: Miss| {
        r.lock().unwrap().push(miss.nb());
    }));
    assert_ne!(second, 0, "the lent listener keeps its own id");
    assert!(state.handle_live(&sample(0, 10).record(), 1).is_none());
    assert!(state.handle_live(&sample(2, 12).record(), 2).is_none());
    assert_eq!(
        seen.samples.load(Ordering::SeqCst),
        2,
        "both samples delivered"
    );
    assert_eq!(seen.last.load(Ordering::SeqCst), 12);
    assert_eq!(
        seen.missed.load(Ordering::SeqCst),
        1,
        "the lent listener heard the hole"
    );
    assert_eq!(
        *registered.lock().unwrap(),
        [1],
        "and so did the registered one"
    );

    state.miss_handlers().unregister(0);
    assert_eq!(
        seen.dropped.load(Ordering::SeqCst),
        1,
        "retracting it let it go"
    );
    assert!(state.handle_live(&sample(4, 14).record(), 3).is_none());
    assert_eq!(
        seen.missed.load(Ordering::SeqCst),
        1,
        "a retracted listener hears nothing"
    );
    assert_eq!(*registered.lock().unwrap(), [1, 1]);

    drop(state);
    assert_eq!(
        seen.dropped.load(Ordering::SeqCst),
        2,
        "the machine's drop let the sink go"
    );
}

/// A subscriber's key is kept inline in its shared part, so making the part takes no memory for
/// it; a key longer than a session stores is refused before anything is declared.
#[test]
fn a_subscribers_key_is_kept_inline_and_one_too_long_is_refused() {
    let before = allocations();
    let mut key = super::FixedKey::new();
    let kept = core::fmt::Write::write_str(&mut key, "demo/data").is_ok();
    let during = allocations() - before;
    assert_eq!(during, 0, "keeping the key allocates nothing");
    assert!(kept && key.prefix() == "demo/data");
    assert!(super::FixedKey::fits(
        wz_session_core::caps::MAX_KEYEXPR_BYTES
    ));
    assert!(!super::FixedKey::fits(
        wz_session_core::caps::MAX_KEYEXPR_BYTES + 1
    ));

    let script = Script::new(1);
    let long = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES + 1);
    let refused = EngineSubscriber::declare(
        &engine(&script),
        long.as_str(),
        AdvancedSubscriberOptions::new(),
        |_| {},
    );
    assert!(matches!(
        refused,
        Err(HostError::Declined(Refusal::KeyTooLong))
    ));
    assert!(script.events().is_empty(), "nothing was declared");
}

/// Counts each call of a place's give-back in the `AtomicU64` the context names.
///
/// # Safety
/// `context` is a live `AtomicU64`.
unsafe fn count_given_back(context: *mut core::ffi::c_void) {
    // SAFETY: the caller's.
    unsafe { &*context.cast_const().cast::<AtomicU64>() }.fetch_add(1, Ordering::SeqCst);
}

/// The context [`count_given_back`] counts into.
fn given_back_into(given: &AtomicU64) -> *mut core::ffi::c_void {
    core::ptr::from_ref(given)
        .cast_mut()
        .cast::<core::ffi::c_void>()
}

/// A subscriber whose host lends it the bytes it holds samples back in holds them there, apart
/// from the span its part keeps, and hands them on from there once the hole is filled; its core
/// goes back once. Turned red by a declaration that lays the machine's ring in the part's own span
/// or lets the lent hold-back go.
#[test]
fn a_subscriber_holds_samples_back_in_the_bytes_its_host_lends() {
    let bytes = hold_back_bytes(4, 32).expect("a span of four samples");
    let mut words = vec![u64::MAX; bytes.div_ceil(8)];
    let span = core::ptr::NonNull::slice_from_raw_parts(
        core::ptr::NonNull::from(&mut words[..]).cast::<u8>(),
        bytes,
    );
    let given = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let script = Script::new(1);
    // SAFETY: the words are reached by nothing but the subscriber until its core goes back, which
    // is before they drop.
    let hold_back =
        unsafe { super::HoldBack::lent(span, crate::advanced_cache::Overflow::RefuseNew) }
            .expect("an aligned span of room");
    // SAFETY: `core` is free and outlives the subscriber and every holder of its part; `given`
    // outlives the give-back.
    let lent = unsafe {
        LentCore::new(
            core::ptr::NonNull::from(&mut core),
            count_given_back,
            given_back_into(&given),
        )
    }
    .holding_back_in(hold_back);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let d = Arc::clone(&delivered);
    let mut place = core::mem::MaybeUninit::uninit();
    let _ = EngineSubscriber::declare_in(
        &mut place,
        &engine(&script),
        "demo/data",
        &AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new()),
        &Literal,
        Callbacks {
            on_sample: OnSample::boxed(Box::new(move |s: Delivery<'_>| {
                d.lock().unwrap().push(first_byte(&s))
            })),
            scope: None,
        },
        lent,
    )
    .expect("the subscriber declares in the lent core");
    // SAFETY: the declaration wrote the part in the core, which stands until it goes back.
    let held = unsafe { &*core.0.as_ptr() }
        .held()
        .expect("a hold-back laid");
    let lent_range = words.as_ptr_range();
    assert!(
        (lent_range.start.addr()..lent_range.end.addr()).contains(&held.first_block_address()),
        "the hold-back's blocks lie in the lent bytes"
    );

    let mut callback = script.callback(0);
    callback(&sample(0, 10).record());
    callback(&sample(2, 12).record());
    callback(&sample(3, 13).record());
    assert_eq!(*delivered.lock().unwrap(), [10], "sn 2 and 3 wait for sn 1");
    assert_eq!(script.get_count(), 1);
    script.reply(0, 0, &reply(1, 11));
    script.end_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 13]);

    // SAFETY: the declaration wrote the subscriber in `place`, which is read out of it once.
    drop(unsafe { place.assume_init_read() });
    drop(callback);
    drop(script);
    assert_eq!(given.load(Ordering::SeqCst), 1, "the core goes back once");
}

/// Two subscribers declared one after the other in one place of their host's hold samples back in the
/// bytes the place ends in, the one behind over what the one before left there, and the object before
/// those bytes is the host's alone. Turned red by a hold-back laid over the object, one that reads
/// what the subscriber before it held, or a let-go that leaves how far the bytes are committed
/// unsaid.
#[test]
fn a_places_subscribers_hold_samples_back_in_the_bytes_it_ends_in() {
    use wz_session_core::held_place::HoldBackPlace;
    let place = HoldBackPlace::past(core::alloc::Layout::new::<[u64; 9]>());
    let mut words = vec![0xA5A5_A5A5_A5A5_A5A5_u64; place.layout().size().div_ceil(8) + 2];
    let start = words.as_ptr() as usize;
    let skew = start.next_multiple_of(place.layout().align()) - start;
    // SAFETY: the skew stays in the words.
    let base = unsafe {
        core::ptr::NonNull::from(&mut words[..])
            .cast::<u8>()
            .add(skew)
    };
    // SAFETY: the word is the place's, written as its table's first lending writes it, of bytes that
    // are committed whole.
    unsafe {
        let (_, late) = place.span(base);
        late.keep(|| Some(wz_session_core::cache_arena::CacheLate::WHOLE));
    }
    for _ in 0..2 {
        let script = Script::new(1);
        let delivered = Arc::new(Mutex::new(Vec::new()));
        // SAFETY: the words outlive the subscriber, which alone reaches them past the object.
        let hold_back = unsafe {
            let (span, late) = place.span(base);
            super::HoldBack::in_place(span, late)
        };
        let shared = shared_holding_back_in(&script, &delivered, "demo/data", hold_back);
        // SAFETY: no walk runs meanwhile.
        let share = || unsafe { &*shared.share.get() }.as_ref().expect("a share");
        assert_eq!(
            share().free_bytes(),
            share().area_bytes(),
            "every byte free"
        );
        for (sn, byte) in [(0, 10), (2, 12), (3, 13)] {
            super::walk(shared.walker(), Entry::Sample(&sample(sn, byte).record()));
        }
        assert!(delivered.lock().unwrap().is_empty(), "held for the get");
        assert!(share().free_bytes() < share().area_bytes());
        // SAFETY: no walk of the column runs from here on, as in the part's let-go.
        unsafe { super::keep_hold(shared) };
    }
    assert!(words[..9].iter().all(|word| *word == 0xA5A5_A5A5_A5A5_A5A5));
}

/// A place whose hold-back is too short for a block holds nothing back, and its subscriber is
/// declared all the same. Turned red by a declaration refused for it.
#[test]
fn a_place_with_no_block_to_hold_back_in_declares_its_subscriber() {
    use wz_session_core::held_place::LateAt;
    let mut words = [0_u128; 1];
    let span = core::ptr::NonNull::slice_from_raw_parts(
        core::ptr::NonNull::from(&mut words).cast::<u8>(),
        0,
    );
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    // SAFETY: no byte is lent.
    let hold_back = unsafe { super::HoldBack::in_place(span, LateAt::NONE) };
    let shared = shared_holding_back_in(&script, &delivered, "demo/data", hold_back);
    // SAFETY: no walk runs meanwhile.
    assert!(unsafe { &*shared.share.get() }.is_none());
}

/// The first byte of the payload `sample` carries, read where it lies, with no copy of the sample.
fn first_byte(sample: &Delivery<'_>) -> u8 {
    sample.with_view(|view| view.payload[0])
}

/// The core `lent_core` a host lends a subscriber, given back into `given`, with `words` lent it
/// as `bytes` bytes of a ring that does `overflow` when full. The caller keeps `lent_core`, `words` and `given` past the script.
fn lent_core_over<E: super::SubscriberHost>(
    lent_core: &mut SubscriberCore<E>,
    words: &mut Vec<u64>,
    bytes: usize,
    overflow: crate::advanced_cache::Overflow,
    given: &AtomicU64,
) -> LentCore<E> {
    words.resize(bytes.div_ceil(8), u64::MAX);
    let span = core::ptr::NonNull::slice_from_raw_parts(
        core::ptr::NonNull::from(&mut words[..]).cast::<u8>(),
        bytes,
    );
    // SAFETY: the caller's: the words are reached by nothing but the subscriber until its core
    // goes back.
    let hold_back =
        unsafe { super::HoldBack::lent(span, overflow) }.expect("an aligned span of room");
    // SAFETY: the caller's: `lent_core` is free and outlives the subscriber and every holder of its
    // part; `given` outlives the give-back.
    unsafe {
        LentCore::new(
            core::ptr::NonNull::from(lent_core),
            count_given_back,
            given_back_into(given),
        )
    }
    .holding_back_in(hold_back)
}

/// A recovering subscriber of the script's on `demo/data`, declared in `lent`, handing its samples
/// to `on_sample` and its holes to `on_miss`.
fn declared_in_lent(
    script: &Arc<Script>,
    lent: LentCore<Arc<wz_capi_port::PortEngine>>,
    on_sample: impl Fn(Delivery<'_>) + Send + 'static,
    on_miss: impl Fn(Miss) + Send + 'static,
) -> EngineSubscriber<Arc<wz_capi_port::PortEngine>> {
    let options = AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());
    declared_in_lent_with(script, lent, &options, on_sample, on_miss)
}

/// [`declared_in_lent`] of a subscriber of `options`.
fn declared_in_lent_with(
    script: &Arc<Script>,
    lent: LentCore<Arc<wz_capi_port::PortEngine>>,
    options: &AdvancedSubscriberOptions,
    on_sample: impl Fn(Delivery<'_>) + Send + 'static,
    on_miss: impl Fn(Miss) + Send + 'static,
) -> EngineSubscriber<Arc<wz_capi_port::PortEngine>> {
    let subscriber = declared_in_lent_unheard(script, lent, options, on_sample);
    subscriber.sample_miss_listener(on_miss).background();
    subscriber
}

/// [`declared_in_lent_with`], with no miss listener declared.
fn declared_in_lent_unheard(
    script: &Arc<Script>,
    lent: LentCore<Arc<wz_capi_port::PortEngine>>,
    options: &AdvancedSubscriberOptions,
    on_sample: impl Fn(Delivery<'_>) + Send + 'static,
) -> EngineSubscriber<Arc<wz_capi_port::PortEngine>> {
    let mut place = core::mem::MaybeUninit::uninit();
    let _ = EngineSubscriber::declare_in(
        &mut place,
        &engine(script),
        "demo/data",
        options,
        &Literal,
        Callbacks {
            on_sample: OnSample::boxed(Box::new(on_sample)),
            scope: None,
        },
        lent,
    )
    .expect("the subscriber declares in the lent core");
    // SAFETY: the declaration wrote the subscriber in `place`, which is read out of it once.
    unsafe { place.assume_init_read() }
}

/// [`sample`] with `v` over half the least span a host may lend, which is one record's at its
/// longest head: two of them take that span whatever a head comes to.
fn ring_sample(sn: u32, v: u8) -> Sample {
    let least = hold_back_bytes(1, 0).expect("the least span");
    let mut sample = sample(sn, v);
    sample.payload = RxBytes::from(vec![v; least.div_ceil(2)]);
    sample
}

/// A subscriber of the script's on `demo/data`, declared in `lent_core`, whose host lends it
/// `words` for a ring of `samples` samples ([`ring_sample`]) and not one more, that does
/// `overflow` when full, recording what it delivers and the sizes of the holes it reports. The
/// caller keeps `lent_core`, `words` and `given` past the script.
fn lent_recording(
    script: &Arc<Script>,
    lent_core: &mut SubscriberCore<Arc<wz_capi_port::PortEngine>>,
    words: &mut Vec<u64>,
    samples: usize,
    overflow: crate::advanced_cache::Overflow,
    given: &AtomicU64,
) -> Recorded {
    let bytes = bytes_of_records(samples, &ring_sample(0, 0).record());
    let lent = lent_core_over(lent_core, words, bytes, overflow, given);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let misses = Arc::new(Mutex::new(Vec::new()));
    let (d, m) = (Arc::clone(&delivered), Arc::clone(&misses));
    let subscriber = declared_in_lent(
        script,
        lent,
        move |s: Delivery<'_>| d.lock().unwrap().push(first_byte(&s)),
        move |miss: Miss| m.lock().unwrap().push(miss.nb()),
    );
    (subscriber, delivered, misses)
}

/// The sample of the publisher `(ZID of 0x03, eid 7)` with sequence number `sn`: a second source.
fn other_source(sn: u32, v: u8) -> Sample {
    let mut sample = sample(sn, v);
    sample.source_info = Some(SourceInfo::new(&[0x03], 7, sn));
    sample
}

/// A sample that gives up its source's wait when the lent ring is full goes on after what the
/// source held, in order: the walk hands the held ones on, then its own sample, which it never
/// copied. Turned red by a walk that drops its own sample when the ring has no room for it
/// (`Outlet::hold_back`).
#[test]
fn a_sample_that_evicts_from_a_full_lent_ring_goes_on_after_what_it_evicts() {
    let given = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let mut words = Vec::new();
    let script = Script::new(1);
    let (subscriber, delivered, misses) = lent_recording(
        &script,
        &mut core,
        &mut words,
        2,
        crate::advanced_cache::Overflow::EvictOldest,
        &given,
    );

    let mut callback = script.callback(0);
    callback(&ring_sample(0, 10).record());
    callback(&ring_sample(2, 12).record());
    callback(&ring_sample(3, 13).record());
    assert_eq!(*delivered.lock().unwrap(), [10], "sn 2 and 3 fill the ring");
    callback(&ring_sample(4, 14).record());
    assert_eq!(
        *delivered.lock().unwrap(),
        [10, 12, 13, 14],
        "sn 4 goes on after what it evicted"
    );
    assert_eq!(*misses.lock().unwrap(), [1], "the hole given up is told");

    drop(subscriber);
    drop(callback);
    drop(script);
    assert_eq!(given.load(Ordering::SeqCst), 1, "the core goes back once");
}

/// A source's sample in its order goes on while another source's held samples fill the lent ring,
/// whatever the ring does when full. Turned red by a walk that drops its own sample when its copy
/// finds no room (`Outlet::deliver`).
#[test]
fn a_sample_in_order_goes_on_while_another_sources_samples_fill_the_lent_ring() {
    let given = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let mut words = Vec::new();
    let script = Script::new(1);
    let (subscriber, delivered, misses) = lent_recording(
        &script,
        &mut core,
        &mut words,
        2,
        crate::advanced_cache::Overflow::RefuseNew,
        &given,
    );

    let mut callback = script.callback(0);
    callback(&ring_sample(0, 10).record());
    callback(&ring_sample(2, 12).record());
    callback(&ring_sample(3, 13).record());
    callback(&other_source(0, 20).record());
    assert_eq!(
        *delivered.lock().unwrap(),
        [10, 20],
        "the second source's first sample goes on"
    );
    assert!(misses.lock().unwrap().is_empty(), "nothing was lost");

    drop(subscriber);
    drop(callback);
    drop(script);
    assert_eq!(given.load(Ordering::SeqCst), 1, "the core goes back once");
}

/// A recovered sample that comes in order while the lent ring is full of what waits for it is
/// handed on where its reply lies, in its walk, and what waited goes on after it: it needs no
/// room in the ring, so nothing is told lost. Turned red by a walk that holds an in-order reply
/// back, or tells it as a hole when the ring has no room for it.
#[test]
fn a_recovered_sample_in_order_goes_on_while_the_lent_ring_is_full() {
    let given = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let mut words = Vec::new();
    let script = Script::new(1);
    let (subscriber, delivered, misses) = lent_recording(
        &script,
        &mut core,
        &mut words,
        2,
        crate::advanced_cache::Overflow::RefuseNew,
        &given,
    );

    let mut callback = script.callback(0);
    callback(&ring_sample(0, 10).record());
    callback(&ring_sample(2, 12).record());
    callback(&ring_sample(3, 13).record());
    assert_eq!(script.get_count(), 1, "the hole at sn 1 is asked for");
    script.reply(0, 0, &reply(1, 11));
    script.end_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 13]);
    assert!(misses.lock().unwrap().is_empty(), "nothing was lost");

    drop(subscriber);
    drop(callback);
    drop(script);
    assert_eq!(given.load(Ordering::SeqCst), 1, "the core goes back once");
}

/// What went for the room while a history was out is asked again of a node that was not reached, by a
/// subscriber that recovers no hole: at once where its link had no room for the get and has some now, and
/// of the next node that comes where the one asked went. What is held waits, and none is told missed.
/// Turned red by such a get taken for a hole's that nobody recovers (`State::asks_unasked`,
/// `State::owe_to_node`), which tells as missed what no node was asked for.
#[test]
fn what_went_for_the_room_is_asked_again_of_a_node_not_reached() {
    for cut in [false, true] {
        let given = AtomicU64::new(0);
        let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
        let mut words = Vec::new();
        let script = Script::new(1);
        script.tells_room.store(true, Ordering::SeqCst);
        let lent = lent_core_over(
            &mut core,
            &mut words,
            hold_back_bytes(2, 10).expect("a span of room"),
            crate::advanced_cache::Overflow::EvictOldest,
            &given,
        );
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let misses = Arc::new(Mutex::new(Vec::new()));
        let (d, m) = (Arc::clone(&delivered), Arc::clone(&misses));
        let subscriber = declared_in_lent_with(
            &script,
            lent,
            &AdvancedSubscriberOptions::new().with_history(HistoryConfig::new()),
            move |s| d.lock().unwrap().push(first_byte(&s)),
            move |miss| m.lock().unwrap().push(miss.nb()),
        );
        let mut callback = script.callback(0);
        script.reply(0, 0, &reply(3, 13));
        for sn in 5..10 {
            callback(&ring_sample(sn, 10 + sn as u8).record());
        }
        script.reply(0, 0, &reply(4, 14));
        script.answer_leg(0, 0);
        assert_eq!(script.get_count(), 2, "CONTROL: what went is asked for");
        let before = delivered.lock().unwrap().clone();
        assert!(before.len() < 7, "CONTROL: {before:?}");
        if cut {
            script.cut_leg(1, 0);
            assert_eq!(script.get_count(), 2, "CONTROL: no node came");
            script.came.fetch_add(1, Ordering::SeqCst);
            tell_room(&script, false);
        } else {
            script.leave_unasked(1, 0, &[2]);
        }
        assert_eq!(script.get_count(), 3, "asked again, {cut}");
        assert_eq!(*delivered.lock().unwrap(), before, "held for it, {cut}");
        assert!(misses.lock().unwrap().is_empty(), "{cut}");
        for sn in 5..10 {
            script.reply(2, 0, &reply(sn, 10 + sn as u8));
        }
        script.answer_leg(2, 0);
        assert_eq!(
            *delivered.lock().unwrap(),
            [13, 14, 15, 16, 17, 18, 19],
            "{cut}"
        );
        assert!(misses.lock().unwrap().is_empty(), "{cut}");
        assert_eq!(script.get_count(), 3, "{cut}");
        drop(subscriber);
        drop(callback);
        drop(script);
        assert_eq!(given.load(Ordering::SeqCst), 1, "the core goes back once");
    }
}

/// A sample of no source on `demo/data` with `payload`.
fn unsourced(payload: Vec<u8>) -> Sample {
    Sample::new_put("demo/data", payload)
}

/// A subscriber in a lent core of a ring of `samples` one-byte records counting its losses in
/// `losses`, whose callback records what it is handed and, handed `at`, puts `put` on its own
/// session: each is walked into its column on the callback's thread, as an engine delivers a
/// local put. The caller keeps `core`, `words`, `given` and `losses` past the script.
fn putting_from_its_callback(
    script: &Arc<Script>,
    core: &mut SubscriberCore<Arc<wz_capi_port::PortEngine>>,
    words: &mut Vec<u64>,
    samples: usize,
    (given, losses): (&AtomicU64, &AtomicU64),
    (at, put): (u8, Vec<Sample>),
) -> (
    EngineSubscriber<Arc<wz_capi_port::PortEngine>>,
    Arc<Mutex<Vec<u8>>>,
) {
    let lent = lent_core_over(
        core,
        words,
        hold_back_bytes(samples, 10).expect("a span of room"),
        crate::advanced_cache::Overflow::RefuseNew,
        given,
    );
    // SAFETY: `losses` outlives the subscriber and every holder of its part, as the caller keeps
    // it past the script.
    let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(losses)) };
    let delivered: Arc<Mutex<Vec<u8>>> = Arc::default();
    let session: Arc<Mutex<Option<SampleFn>>> = Arc::default();
    let (d, s) = (Arc::clone(&delivered), Arc::clone(&session));
    let subscriber = declared_in_lent(
        script,
        lent,
        move |sample: Delivery<'_>| {
            let value = first_byte(&sample);
            d.lock().unwrap().push(value);
            if value == at {
                let mut session = s.lock().unwrap();
                let deliver = session.as_mut().expect("the session's delivery");
                for sample in &put {
                    deliver(&sample.record());
                }
            }
        },
        |_| {},
    );
    *session.lock().unwrap() = Some(script.callback(0));
    (subscriber, delivered)
}

/// A local put made inside the program's callback walks the subscriber's column again on the
/// callback's thread, at once, as zenoh-pico's does: the walk around it let go of the state before
/// the call, and committed what it hands on, so the inner walk finds sn 1 delivered. Here sn 1
/// fills the hole that holds sn 2 back, and its callback puts sn 3, which the inner walk holds
/// behind sn 2; the outer walk's run hands on 2, then 3. Turned red by a walk made inside a walk
/// that is dropped, or one that hands a sample before what its source holds before it (`hand_run`
/// handing the records that follow before the sample, `next_of` counting a record delivered after
/// its call).
#[test]
fn a_local_put_inside_a_callback_is_walked_at_once_in_its_sources_order() {
    let (given, losses) = (AtomicU64::new(0), AtomicU64::new(0));
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let mut words = Vec::new();
    let script = Script::new(1);
    let (subscriber, delivered) = putting_from_its_callback(
        &script,
        &mut core,
        &mut words,
        8,
        (&given, &losses),
        (11, vec![sample(3, 13)]),
    );
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    live(&sample(2, 12).record());
    assert_eq!(*delivered.lock().unwrap(), [10], "sn 2 waits for sn 1");
    live(&sample(1, 11).record());
    assert_eq!(
        *delivered.lock().unwrap(),
        [10, 11, 12, 13],
        "the put takes its place in its source's order"
    );
    assert_eq!(losses.load(Ordering::SeqCst), 0, "nothing is lost");
    drop(subscriber);
    drop(script);
    assert_eq!(given.load(Ordering::SeqCst), 1, "the core goes back once");
}

/// Walks made inside a walk, more than the subscriber's own part has rows of sources, are each
/// walked at once, in the order made, and none is lost: nothing bounds them but the program's own stack. Turned
/// red by a walk made inside a walk that is kept back in places of a bound, or counted lost past
/// it.
#[test]
fn walks_made_inside_a_walk_are_walked_at_once_however_many() {
    let (given, losses) = (AtomicU64::new(0), AtomicU64::new(0));
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let mut words = Vec::new();
    let script = Script::new(1);
    let past = 36u8;
    let (subscriber, delivered) = putting_from_its_callback(
        &script,
        &mut core,
        &mut words,
        8,
        (&given, &losses),
        (0, (1..=past).map(|n| unsourced(vec![n])).collect()),
    );
    let mut live = script.callback(0);
    live(&unsourced(vec![0]).record());
    let all: Vec<u8> = (0..=past).collect();
    assert_eq!(*delivered.lock().unwrap(), all, "every one, in order");
    assert_eq!(losses.load(Ordering::SeqCst), 0, "none lost");
    drop(subscriber);
    drop(script);
    assert_eq!(given.load(Ordering::SeqCst), 1, "the core goes back once");
}

/// A walk made inside a walk takes no room of the hold-back: with room for two records, three
/// puts made inside the callback are each delivered, and none is counted lost. Turned red by a
/// walk made inside a walk that copies its sample into the hold-back to keep it for later.
#[test]
fn a_walk_made_inside_a_walk_takes_no_room_of_the_hold_back() {
    let (given, losses) = (AtomicU64::new(0), AtomicU64::new(0));
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let mut words = Vec::new();
    let script = Script::new(1);
    let (subscriber, delivered) = putting_from_its_callback(
        &script,
        &mut core,
        &mut words,
        2,
        (&given, &losses),
        (
            0,
            vec![unsourced(vec![1]), unsourced(vec![2]), unsourced(vec![3])],
        ),
    );
    let mut live = script.callback(0);
    live(&unsourced(vec![0]).record());
    assert_eq!(*delivered.lock().unwrap(), [0, 1, 2, 3]);
    assert_eq!(losses.load(Ordering::SeqCst), 0, "none lost");
    drop(subscriber);
    drop(script);
    assert_eq!(given.load(Ordering::SeqCst), 1, "the core goes back once");
}

/// A deterministic stream of numbers (xorshift64*), so a failing seed replays.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D) % n
    }
}

/// The sources of the property runs: no more than the subscriber's own part has rows for, so each
/// has its row and its order for the run whatever its lent span holds.
const RUN_SOURCES: u8 = 16;
const _: () = assert!(wz_session_core::caps::MAX_ADVANCED_SOURCES >= RUN_SOURCES as usize);

/// The source `n` of the property runs.
fn run_source(n: u8) -> EntityGlobalId {
    EntityGlobalId::new(&[0x80 + n], 7).expect("a one-byte zid")
}

/// Walk the sample `sn` of run source `n`, or of no source for `n` past the run's sources, its
/// payload `n` and `sn`, its gets asked of the script.
fn send_once(column: Column, n: u8, sn: u16) {
    let [lo, hi] = sn.to_le_bytes();
    let mut live = Sample::new_put("demo/data", vec![n, lo, hi]);
    if n < RUN_SOURCES {
        live.source_info = Some(SourceInfo::new(&[0x80 + n], 7, u32::from(sn)));
    }
    // SAFETY: the test's thread alone walks the column, which stands while its row does.
    unsafe { column.walk(Entry::Sample(&live.record()), 0) };
}

/// End every get the script was asked, until none is left.
fn settle(script: &Script) {
    for _ in 0..10_000 {
        let Some(get) = (0..script.get_count()).find(|&get| !script.get_over(get)) else {
            return;
        };
        script.end_leg(get, 0);
    }
}

/// One property run: 400 random samples of the run's sources and of none, with gaps and
/// reorders, walked into a subscriber of a lent ring of `samples` records, its gets ended at
/// random; then everything settled, and each source closed
/// with one more sample. Each source's samples sent or skipped are delivered in order or told as
/// its holes, and each sample of no source is delivered or counted lost.
fn property_run(seed: u64, samples: usize, overflow: crate::advanced_cache::Overflow) {
    let given = AtomicU64::new(0);
    let losses = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let mut words = Vec::new();
    let script = Script::new(1);
    // Each record is `demo/data` and three bytes of payload.
    let bytes = hold_back_bytes(samples, 12).expect("a span of room");
    let lent = lent_core_over(&mut core, &mut words, bytes, overflow, &given);
    // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after both.
    let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
    let delivered: Arc<Mutex<Vec<(u8, u16)>>> = Arc::default();
    let missed: Arc<Mutex<Vec<(EntityGlobalId, u32)>>> = Arc::default();
    let (d, m) = (Arc::clone(&delivered), Arc::clone(&missed));
    let subscriber = declared_in_lent(
        &script,
        lent,
        move |s: Delivery<'_>| {
            let mut payload = [0u8; 3];
            s.with_view(|view| payload.copy_from_slice(view.payload));
            let sn = u16::from_le_bytes([payload[1], payload[2]]);
            d.lock().unwrap().push((payload[0], sn));
        },
        move |miss: Miss| m.lock().unwrap().push((miss.source(), miss.nb())),
    );
    let column = script.columns.lock().unwrap()[0].1.column;
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let sources = usize::from(RUN_SOURCES);
    let mut next = vec![0u16; sources];
    let mut first: Vec<Option<u16>> = vec![None; sources];
    let mut late: Vec<(u8, u16)> = Vec::new();
    let mut unsourced_sent = 0u64;

    for _ in 0..400 {
        let pick = rng.below(100);
        if pick < 8 {
            unsourced_sent += 1;
            send_once(column, u8::MAX, 0);
        } else if pick < 70 {
            let n = u8::try_from(rng.below(u64::from(RUN_SOURCES))).expect("a source");
            let at = usize::from(n);
            let gap = if rng.below(4) == 0 {
                u16::try_from(rng.below(3)).expect("a small gap") + 1
            } else {
                0
            };
            let sn = next[at] + gap;
            next[at] = sn + 1;
            // A source's first sample is never late: what comes before it is no hole of it.
            if first[at].is_none() {
                first[at] = Some(sn);
            } else if rng.below(4) == 0 {
                late.push((n, sn));
                continue;
            }
            send_once(column, n, sn);
        } else if pick < 80 {
            if !late.is_empty() {
                let at = usize::try_from(rng.below(late.len() as u64)).expect("an index");
                let (n, sn) = late.swap_remove(at);
                send_once(column, n, sn);
            }
        } else if pick < 90 {
            // A step that walks nothing: the gets out stay out a while longer.
        } else if let Some(get) = (0..script.get_count()).find(|&get| !script.get_over(get)) {
            script.end_leg(get, 0);
        }
    }
    for (n, sn) in core::mem::take(&mut late) {
        send_once(column, n, sn);
    }
    settle(&script);
    // A sample lost after a source's last is no hole until a later one shows it, as on the wire:
    // each source closes with one more, settled alone, so its ring has room for it.
    for n in 0..RUN_SOURCES {
        let at = usize::from(n);
        if first[at].is_some() {
            send_once(column, n, next[at]);
            next[at] += 1;
            settle(&script);
        }
    }
    assert!(
        script.gets_over(),
        "seed {seed}: every get the script was asked ended"
    );

    let delivered = delivered.lock().unwrap().clone();
    let missed = missed.lock().unwrap().clone();
    for n in 0..RUN_SOURCES {
        let at = usize::from(n);
        let Some(first) = first[at] else { continue };
        let mine: Vec<u16> = delivered
            .iter()
            .filter(|(of, _)| *of == n)
            .map(|(_, sn)| *sn)
            .collect();
        let holes: u64 = missed
            .iter()
            .filter(|(of, _)| *of == run_source(n))
            .map(|(_, nb)| u64::from(*nb))
            .sum();
        assert!(
            mine.windows(2).all(|w| w[0] < w[1]),
            "seed {seed}: source {n} delivers in order: {mine:?}"
        );
        assert_eq!(
            mine.len() as u64 + holes,
            u64::from(next[at] - first),
            "seed {seed}: source {n}'s samples are each delivered or told as a hole"
        );
    }
    let unsourced_got = delivered.iter().filter(|(of, _)| *of == u8::MAX).count() as u64;
    assert_eq!(
        unsourced_got + losses.load(Ordering::SeqCst),
        unsourced_sent,
        "seed {seed}: each sample of no source is delivered or counted"
    );

    drop(subscriber);
    drop(script);
    assert_eq!(
        given.load(Ordering::SeqCst),
        1,
        "seed {seed}: the core goes back once"
    );
}

/// Random holes and samples of every source the table has rows for and of none, in random order,
/// walked into lent rings of one to four records of each overflow: each source's samples are
/// delivered in order or told as its holes, and each sample of no source is delivered or counted.
/// Turned red by a loss that goes untold and uncounted, or a sample delivered out of its order.
#[test]
fn random_holes_and_samples_over_many_walks_lose_nothing_untold() {
    use crate::advanced_cache::Overflow;
    for seed in 1..=24u64 {
        let samples = usize::try_from(seed % 4).expect("a small ring") + 1;
        let overflow = if seed % 2 == 0 {
            Overflow::EvictOldest
        } else {
            Overflow::RefuseNew
        };
        property_run(seed, samples, overflow);
    }
}

/// A value lodged in a place its maker lends takes no memory, nor do its counts: the last count
/// of the value drops it once, a weak count keeps the place and upgrades no more once the value is
/// gone, and the place is given back once, with the last count of either kind.
#[test]
fn a_value_lodged_in_a_lent_place_takes_no_memory_and_goes_back_once() {
    struct Dropped<'a>(&'a AtomicU64);
    impl Drop for Dropped<'_> {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let drops = AtomicU64::new(0);
    let given = AtomicU64::new(0);
    let mut place = Lodging::<Dropped<'_>>::vacant();

    let before = allocations();
    // SAFETY: `place` is free and outlives every count; `given` outlives the give-back.
    let strong = unsafe {
        Strong::lodge(
            core::ptr::NonNull::from(&mut place),
            Dropped(&drops),
            count_given_back,
            given_back_into(&given),
        )
    };
    let raw = Strong::into_raw(strong.clone());
    let weak = Strong::downgrade(&strong);
    let upgraded = weak.upgrade();
    let during = allocations() - before;

    assert_eq!(during, 0, "lodging and counting allocate nothing");
    assert_eq!(Strong::strong_count(&strong), 3);
    drop(upgraded);
    // SAFETY: `raw` is the count `into_raw` gave up above, taken back once.
    drop(unsafe { Strong::<Dropped<'_>>::from_raw(raw) });
    assert_eq!(
        drops.load(Ordering::SeqCst),
        0,
        "a count still holds the value"
    );
    drop(strong);
    assert_eq!(
        drops.load(Ordering::SeqCst),
        1,
        "the last count drops it once"
    );
    assert_eq!(
        given.load(Ordering::SeqCst),
        0,
        "the weak count keeps the place"
    );
    assert!(
        weak.upgrade().is_none(),
        "a value gone is not counted again"
    );
    drop(weak);
    assert_eq!(given.load(Ordering::SeqCst), 1, "the place goes back once");
}

/// A subscriber whose shared part is lodged in a place its host lends gives the place back once,
/// as its handle and the engine's column of its row let go of it; a miss listener that outlives the
/// subscriber names its row in the engine's listener rows and holds nothing of the part. One
/// refused before the part is made gives the place back at once, with nothing declared. Turned red
/// by a listener that holds a count of the part (the place goes back only with the listener).
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn a_subscriber_lodged_in_a_lent_core_gives_it_back_once_after_its_last_holder() {
    let options = || {
        AdvancedSubscriberOptions::new()
            .with_history(HistoryConfig::new().detect_late_publishers())
            .with_recovery(
                RecoveryConfig::new()
                    .with_periodic_queries(Duration::from_millis(500))
                    .with_retention_period(Duration::from_secs(60)),
            )
    };
    let given = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let script = Script::new(1);
    // SAFETY: `core` is free and outlives the subscriber and every holder of its part; `given`
    // outlives the give-back.
    let lent = unsafe {
        LentCore::new(
            core::ptr::NonNull::from(&mut core),
            count_given_back,
            given_back_into(&given),
        )
    };
    let mut place = core::mem::MaybeUninit::uninit();
    let subscriber = EngineSubscriber::declare_in(
        &mut place,
        &engine(&script),
        "demo/data",
        &options(),
        &Literal,
        Callbacks {
            on_sample: OnSample::boxed(Box::new(|_: Delivery<'_>| {})),
            scope: None,
        },
        lent,
    )
    .expect("the subscriber declares in the lent place");
    let listener = subscriber.sample_miss_listener(|_| {});
    // SAFETY: the declaration wrote the subscriber in `place`, which is read out of it once.
    drop(unsafe { place.assume_init_read() });
    assert_eq!(
        given.load(Ordering::SeqCst),
        1,
        "the place goes back with the handle and the row's column"
    );
    drop(listener);
    drop(script);
    assert_eq!(
        given.load(Ordering::SeqCst),
        1,
        "the listener held nothing of it: the place goes back once"
    );

    let refused_back = AtomicU64::new(0);
    let mut refused_core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let script = Script::new(1);
    // SAFETY: as above.
    let lent = unsafe {
        LentCore::new(
            core::ptr::NonNull::from(&mut refused_core),
            count_given_back,
            given_back_into(&refused_back),
        )
    };
    let mut refused_place = core::mem::MaybeUninit::uninit();
    let refused = EngineSubscriber::declare_in(
        &mut refused_place,
        &engine(&script),
        "demo/data",
        &AdvancedSubscriberOptions::new().with_history(HistoryConfig::new().max_samples(0)),
        &Literal,
        Callbacks {
            on_sample: OnSample::boxed(Box::new(|_: Delivery<'_>| {})),
            scope: None,
        },
        lent,
    );
    assert!(matches!(refused, Err(HostError::HistoryBoundZero { .. })));
    assert_eq!(refused_back.load(Ordering::SeqCst), 1, "given back at once");
    assert!(script.events().is_empty(), "nothing was declared");
}

/// A subscriber declared in a place its host gives is written there and handed back as that
/// place, and one refused after its first declaration has retracted what stood once, leaving
/// nothing in the place to drop. Turned red by a declaration that makes the subscriber elsewhere
/// and moves it in, or a refusal that retracts nothing or twice.
#[cfg(any(
    feature = "periodic-jobs-at-declare",
    not(feature = "periodic-jobs-per-source")
))]
#[test]
fn a_subscriber_is_declared_in_the_place_its_host_gives() {
    let given = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let script = Script::new(1);
    // SAFETY: `core` is free and outlives the subscriber and every holder of its part; `given`
    // outlives the give-back.
    let lent = unsafe {
        LentCore::new(
            core::ptr::NonNull::from(&mut core),
            count_given_back,
            given_back_into(&given),
        )
    };
    let mut place = core::mem::MaybeUninit::<EngineSubscriber>::uninit();
    let at = place.as_ptr();
    let declared = EngineSubscriber::declare_in(
        &mut place,
        &engine(&script),
        "demo/data",
        &AdvancedSubscriberOptions::new(),
        &Literal,
        Callbacks {
            on_sample: OnSample::boxed(Box::new(|_: Delivery<'_>| {})),
            scope: None,
        },
        lent,
    )
    .expect("the subscriber declares in the given place");
    assert!(core::ptr::eq(&*declared, at), "handed back as the place");
    assert_eq!(declared.keyexpr(), "demo/data");
    let id = declared.id();
    // SAFETY: the declaration wrote the subscriber in `place`, which is read out of it once.
    let subscriber = unsafe { place.assume_init_read() };
    assert_eq!(
        subscriber.id(),
        id,
        "the place holds the subscriber declared"
    );
    drop(subscriber);
    drop(script);
    assert_eq!(given.load(Ordering::SeqCst), 1, "the core goes back once");

    // An engine that runs no periodic job refuses the subscriber after its subscription stands.
    let refused_back = AtomicU64::new(0);
    let mut refused_core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let script = Script::new(1);
    script.no_tickers.store(true, Ordering::SeqCst);
    // SAFETY: as above.
    let lent = unsafe {
        LentCore::new(
            core::ptr::NonNull::from(&mut refused_core),
            count_given_back,
            given_back_into(&refused_back),
        )
    };
    let mut refused_place = core::mem::MaybeUninit::<EngineSubscriber>::uninit();
    let refused = EngineSubscriber::declare_in(
        &mut refused_place,
        &engine(&script),
        "demo/data",
        &AdvancedSubscriberOptions::new()
            .with_recovery(RecoveryConfig::new().with_periodic_queries(Duration::from_millis(500))),
        &Literal,
        Callbacks {
            on_sample: OnSample::boxed(Box::new(|_: Delivery<'_>| {})),
            scope: None,
        },
        lent,
    )
    .map(|_| ());
    assert!(matches!(refused, Err(HostError::Refused(_))));
    assert_eq!(
        script.events(),
        ["declare subscriber demo/data", "retract demo/data"],
        "what stood before the refusal is retracted"
    );
    drop(script);
    assert_eq!(
        refused_back.load(Ordering::SeqCst),
        1,
        "the core goes back once"
    );
}

/// A form named where it lies reads as the one its builders make, and gives its keep up whole to
/// the entity declared in it: the count is the form's, with none added. Turned red by a setter
/// that writes another field than its builder, or a keep handed on as a copy.
#[test]
fn a_form_named_in_place_reads_as_its_builders_and_gives_up_its_keep() {
    let anchor = Arc::new(());
    let built = EntityForm::aliased(5, Some("/data".into()))
        .keeping(Kept::shared(anchor.clone()))
        .with_retraction_naming(Some(RetractionKey::literal()))
        .with_token_retraction_naming_the_key(true);
    let mut named = EntityForm::aliased(5, Some("/data".into()));
    named.keep(Kept::shared(anchor.clone()));
    named.name_on_retraction(Some(RetractionKey::literal()));
    named.name_key_on_token_retraction(true);
    assert_eq!(format!("{named:?}"), format!("{built:?}"));
    drop(built);
    assert_eq!(
        Arc::strong_count(&anchor),
        2,
        "the named form holds one count"
    );
    let kept = named.into_kept().expect("the form keeps its anchor");
    assert_eq!(
        Arc::strong_count(&anchor),
        2,
        "the keep is the form's own count, handed on"
    );
    drop(kept);
    assert_eq!(Arc::strong_count(&anchor), 1);
}

/// Both side subscriptions are routed through the subscription's column: each one's sink names
/// the subscription's row, so the engine walks what reaches them through the machine and calls no
/// callback of the host's. Turned red by a side row declared with a callback, or routed to
/// another row.
#[test]
fn the_side_subscriptions_are_routed_through_the_subscriptions_column() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new().with_heartbeat())
        .with_history(HistoryConfig::new().detect_late_publishers());
    let _subscriber = EngineSubscriber::declare(&engine(&script), "demo/data", options, |_| {})
        .expect("a subscriber with both side subscriptions declares");
    let subscription = EntityRow::by_id(script.subscriptions.lock().unwrap()[0].0);
    let tokens = Arc::clone(&script.liveliness.lock().unwrap()[0].3);
    assert_eq!(
        tokens.column_route(),
        Some(subscription),
        "the late publishers' tokens are walked through the subscription's column"
    );
    let heartbeat = Arc::clone(&script.subscriptions.lock().unwrap()[1].3);
    assert_eq!(
        heartbeat.sink.column_route(),
        Some(wz_capi_port::ColumnRoute {
            row: subscription,
            side: wz_capi_port::column::Side::Heartbeat,
        }),
        "the heartbeats are walked through it as its heartbeat side"
    );
}

/// A role names the plane an engine lacks when it refuses the role's entity with
/// `Refusal::NotBuilt`: the two subscriptions the subscriber plane, the late publishers'
/// subscription and the token the liveliness plane. Turned red by a role mapped to the other
/// plane's words, which a refusal then reports as the wrong missing plane.
#[test]
fn an_entity_role_names_the_plane_its_refusal_lacks() {
    for role in [EntityRole::Subscriber, EntityRole::Heartbeat] {
        assert_eq!(role.plane(), "this build has no subscribers");
    }
    for role in [EntityRole::LatePublishers, EntityRole::Token] {
        assert_eq!(role.plane(), "this build has no liveliness");
    }
    assert_eq!(
        HostError::of(EntityRole::Token.plane())(Refusal::NotBuilt),
        HostError::Refused("this build has no liveliness")
    );
}

/// A sample-miss listener is a row of its subscriber's own table: declared there, told each hole,
/// retracted by its handle, and the rest let go of with the subscriber. Turned red by a handle
/// that retracts nothing (`retract_miss`), or a teardown that leaves the listeners standing
/// (`retract_all` in `Rows::retract`).
#[test]
fn a_miss_listener_is_a_row_of_its_subscribers_table() {
    let script = Script::new(1);
    let subscriber = EngineSubscriber::declare(
        &engine(&script),
        "demo/data",
        AdvancedSubscriberOptions::new(),
        |_| {},
    )
    .expect("the subscriber declares");
    let (one, two) = (Arc::new(()), Arc::new(()));
    let (in_one, in_two) = (Arc::clone(&one), Arc::clone(&two));
    let first = subscriber.sample_miss_listener(move |_| {
        let _ = &in_one;
    });
    let _second = subscriber.sample_miss_listener(move |_| {
        let _ = &in_two;
    });
    assert_eq!((Arc::strong_count(&one), Arc::strong_count(&two)), (2, 2));
    drop(first);
    assert_eq!(Arc::strong_count(&one), 1, "its handle retracts one");
    assert_eq!(Arc::strong_count(&two), 2);
    drop(subscriber);
    assert_eq!(Arc::strong_count(&two), 1, "the subscriber takes the rest");
}

/// A listener undeclared from inside its own call: the undeclare returns, the call ends, the
/// closure is let go of once it has, and the next hole is told to nobody. Run on a thread of its
/// own and awaited with a bound, as a retraction that waits for the walk calling it never returns.
/// Turned red by a walk that calls a listener under a lock its retraction takes (`each_locked`).
#[test]
fn a_listener_undeclared_from_its_own_call_returns_and_is_told_no_more() {
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering::SeqCst;
    let (done, outcome) = mpsc::channel();
    std::thread::spawn(move || {
        let script = Script::new(1);
        let subscriber = EngineSubscriber::declare(
            &engine(&script),
            "demo/data",
            AdvancedSubscriberOptions::new(),
            |_| {},
        )
        .expect("the subscriber declares");
        let own: Arc<Mutex<Option<super::super::state::SampleMissListener>>> =
            Arc::new(Mutex::new(None));
        let told = Arc::new(AtomicUsize::new(0));
        let held = Arc::new(());
        let (me, count, in_closure) = (Arc::clone(&own), Arc::clone(&told), Arc::clone(&held));
        let listener = subscriber.sample_miss_listener(move |_| {
            let _ = &in_closure;
            count.fetch_add(1, SeqCst);
            let taken = me.lock().unwrap().take();
            if let Some(listener) = taken {
                listener.undeclare();
            }
        });
        *own.lock().unwrap() = Some(listener);
        let mut live = script.callback(0);
        live(&sample(0, 10).record());
        live(&sample(4, 14).record());
        let after_first = Arc::strong_count(&held);
        live(&sample(8, 18).record());
        let _ = done.send((told.load(SeqCst), after_first, Arc::strong_count(&held)));
        drop(live);
        drop(subscriber);
    });
    let (told, after_first, after_second) = outcome
        .recv_timeout(Duration::from_secs(10))
        .expect("an undeclare made inside its own call returns");
    assert_eq!(told, 1, "told the first hole, and not the second");
    assert_eq!(
        after_first, 1,
        "the closure let go of once its call returned"
    );
    assert_eq!(after_second, 1);
}

/// A subscriber of the script's on `demo/data`, declared in `lent`, which asks for its history and for
/// no hole, and the first byte of each sample it is handed.
fn asking_history_in(
    script: &Arc<Script>,
    lent: LentCore<Arc<wz_capi_port::PortEngine>>,
) -> (
    EngineSubscriber<Arc<wz_capi_port::PortEngine>>,
    Arc<Mutex<Vec<u8>>>,
) {
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    asking_in(script, lent, &options)
}

/// A subscriber of `options` on `script` in the lent `lent`, and what it is handed.
fn asking_in(
    script: &Arc<Script>,
    lent: LentCore<Arc<wz_capi_port::PortEngine>>,
    options: &AdvancedSubscriberOptions,
) -> (
    EngineSubscriber<Arc<wz_capi_port::PortEngine>>,
    Arc<Mutex<Vec<u8>>>,
) {
    let delivered: Arc<Mutex<Vec<u8>>> = Arc::default();
    let into = Arc::clone(&delivered);
    let mut place = core::mem::MaybeUninit::uninit();
    let _ = EngineSubscriber::declare_in(
        &mut place,
        &engine(script),
        "demo/data",
        options,
        &Literal,
        Callbacks {
            on_sample: OnSample::boxed(Box::new(move |s: Delivery<'_>| {
                into.lock().unwrap().push(first_byte(&s))
            })),
            scope: None,
        },
        lent,
    )
    .expect("the subscriber declares in the lent core");
    // SAFETY: the declaration wrote the subscriber in `place`, which is read out of it once.
    (unsafe { place.assume_init_read() }, delivered)
}

/// A history is asked for once however much longer than the hold-back it is, of a publisher that numbers
/// its samples or not: it goes on as it comes. Turned red by a history asked for again with no live
/// sample let go of.
#[test]
fn a_history_that_goes_on_whole_is_asked_for_once() {
    for (named, numbered, long) in [
        ("numbered", true, 4),
        ("numbered, longer than the hold-back", true, 60),
        ("of no number", false, 4),
        ("of no number, longer than the hold-back", false, 60),
    ] {
        // As long as makes the note of a time short beside it.
        let payload = |v: u8| RxBytes::from(vec![v; 400]);
        let given = AtomicU64::new(0);
        let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
        let mut words = Vec::new();
        let script = Script::new(1);
        let mut one = sample(0, 0);
        one.payload = payload(0);
        let lent = lent_core_over(
            &mut core,
            &mut words,
            bytes_of_records(16, &one.record()),
            crate::advanced_cache::Overflow::EvictOldest,
            &given,
        );
        let (subscriber, delivered) = asking_history_in(&script, lent);
        for v in 1..=long {
            let mut reply = reply(u32::from(v), v);
            if let InboundReplyBody::Put {
                payload: bytes,
                source_info,
                timestamp,
                ..
            } = &mut reply.body
            {
                *bytes = payload(v);
                *timestamp = Some(TimestampHint::new(u64::from(v), &[0x02]).unwrap());
                if !numbered {
                    *source_info = None;
                }
            }
            script.reply(0, 0, &reply);
        }
        script.answer_leg(0, 0);
        assert_eq!(script.get_count(), 1, "{named}");
        let whole: Vec<u8> = (1..=long).collect();
        assert_eq!(*delivered.lock().unwrap(), whole, "{named}");
        drop(subscriber);
    }
}

/// A history of small samples of no number that is many times its hold-back is asked for once and
/// comes whole, a long sample at its end, whichever publishers of the node hold it on one key, and what
/// a cut one brings twice is handed on once. What each answer costs does not grow with how many came
/// before it. Turned red by a history asked for again while an answer brings but a few of what is
/// missing, or by a search of a note for each sample handed on.
#[test]
fn a_long_history_of_small_samples_costs_as_much_as_it_is_long() {
    /// How many gets asked for `many` samples of each of `publishers`, how many blocks of notes were
    /// read, and what was handed on; its link `cut` half way through the first, or the last `live` of
    /// them of each heard live before it began.
    fn heard(publishers: u32, many: u32, live: u32, cut: bool) -> (usize, usize, Vec<u32>) {
        let brought = |publisher: u32, nth: u32| {
            let at = nth * publishers + publisher;
            let long = if nth + 1 == many { 1_000 } else { 16 };
            let mut bytes = vec![0u8; long];
            bytes[..4].copy_from_slice(&at.to_le_bytes());
            let mut reply = reply(0, 0);
            if let InboundReplyBody::Put {
                payload,
                source_info,
                timestamp,
                ..
            } = &mut reply.body
            {
                *payload = RxBytes::from(bytes);
                *source_info = None;
                *timestamp = Some(TimestampHint::new(u64::from(at) + 1, &[0x02]).unwrap());
            }
            reply.responder = Some((vec![0x02], publisher + 1));
            reply
        };
        let given = AtomicU64::new(0);
        let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
        let mut words = Vec::new();
        let script = Script::new(1);
        let lent = lent_core_over(
            &mut core,
            &mut words,
            64 * 1024,
            crate::advanced_cache::Overflow::EvictOldest,
            &given,
        );
        let delivered: Arc<Mutex<Vec<u32>>> = Arc::default();
        let into = Arc::clone(&delivered);
        let mut place = core::mem::MaybeUninit::uninit();
        let subscriber = EngineSubscriber::declare_in(
            &mut place,
            &engine(&script),
            "demo/data",
            &AdvancedSubscriberOptions::new().with_history(HistoryConfig::new()),
            &Literal,
            Callbacks {
                on_sample: OnSample::boxed(Box::new(move |s: Delivery<'_>| {
                    s.with_view(|view| {
                        let at = view.payload.first_chunk::<4>().expect("four bytes");
                        into.lock().unwrap().push(u32::from_le_bytes(*at));
                    });
                })),
                scope: None,
            },
            lent,
        );
        assert!(subscriber.is_ok());
        // The first of the answer comes before what is live.
        let begins = live != 0;
        if begins {
            script.reply(0, 0, &brought(0, 0));
        }
        for nth in many - live..many {
            for publisher in 0..publishers {
                let brought = brought(publisher, nth);
                let InboundReplyBody::Put {
                    payload, timestamp, ..
                } = &brought.body
                else {
                    unreachable!("a sample");
                };
                let mut sample = Sample::new_put("demo/data", payload.to_vec());
                sample.timestamp = timestamp.clone();
                script.callback(0)(&sample.record());
            }
        }
        let read_before = super::super::held::NOTES_READ.get();
        let mut get = 0;
        while get < script.get_count() && get < 200 {
            let cut = cut && get == 0;
            for publisher in 0..publishers {
                for nth in 0..many {
                    let came = begins && (get, publisher, nth) == (0, 0, 0);
                    if !came && (!cut || publisher == 0 || nth < many / 2) {
                        script.reply(get, 0, &brought(publisher, nth));
                    }
                }
            }
            if cut {
                script.cut_leg(get, 0);
                script.came.fetch_add(1, Ordering::SeqCst);
                tell_room(&script, false);
            } else {
                script.answer_leg(get, 0);
            }
            get += 1;
        }
        let read = super::super::held::NOTES_READ.get() - read_before;
        let heard = delivered.lock().unwrap().clone();
        drop(subscriber);
        // SAFETY: the subscriber declared there, dropped once.
        unsafe { place.assume_init_drop() };
        (script.get_count(), read, heard)
    }
    let mut wrong = Vec::new();
    for (publishers, live, cut) in [
        (1, 0, false),
        (2, 0, false),
        (1, 0, true),
        (2, 0, true),
        (3, 0, true),
        (1, 1_000, false),
        (2, 1_000, false),
    ] {
        for many in [2_000, 8_000] {
            let (gets, read, mut heard) = heard(publishers, many, live, cut);
            // Live samples there was no room for are asked for again, as many as there is room for a get.
            let most = 1 + usize::from(cut) + (publishers * live) as usize / 200;
            let all = publishers * many;
            let came = heard.len();
            heard.sort_unstable();
            heard.dedup();
            let whole = heard.len() as u32 == all && came == heard.len();
            if !whole || gets > most || live == 0 && gets != most || read > 8 * came {
                wrong.push(format!(
                    "{publishers} of {many}, live {live}, cut {cut}: {gets} gets, {read} blocks read, {came} \
                     came, {} of {all}",
                    heard.len()
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What the cache of a publisher that goes on putting does with the get of its history.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cache {
    /// It says nothing, as one whose program keeps the query or stands in its callback of it does.
    Silent,
    /// It answers whole once so many samples were put after the get: they lay before its answer in the
    /// queues of a slow link, or its callback was so slow.
    AnswersAfter(u8),
}

/// A history no answer comes of is waited for as long as the hold-back has room: what is live goes on
/// then, all of it and in its order, whatever the room and whatever the hold-back lets go of, the cache
/// asked nothing more for want of room. The history is counted once its get is over by its time, or by the
/// samples an answer brings after all, which are too old to go on. One whose answer comes while there is
/// room is heard whole and first. Turned red by a wait that ends with its get alone (`unanswered`), by one
/// that ends before the room does, or by a get asked for what a silent cache keeps
/// (`SourceState::SILENT`).
#[test]
fn live_samples_go_on_past_a_cache_that_gives_nothing_and_wait_for_one_that_does() {
    const BYTES: usize = 20_000;
    const PUT: u8 = 240;
    const KEPT: u8 = 10;
    let whole = 1024 * 1024;
    // Whether the answer comes while there is room.
    let cells = [
        (whole, Cache::Silent, false),
        (whole, Cache::AnswersAfter(7), true),
        (whole, Cache::AnswersAfter(40), true),
        (whole, Cache::AnswersAfter(200), false),
        (whole / 4, Cache::Silent, false),
        (whole / 4, Cache::AnswersAfter(7), true),
        (whole / 4, Cache::AnswersAfter(40), false),
        // Room for one, and for none.
        (BYTES * 3 / 2, Cache::Silent, false),
        (BYTES * 3 / 2, Cache::AnswersAfter(7), false),
        (BYTES / 2, Cache::Silent, false),
        (BYTES / 2, Cache::AnswersAfter(7), false),
    ];
    let runs = cells.into_iter().flat_map(|cell| {
        [
            (cell, crate::advanced_cache::Overflow::EvictOldest),
            (cell, crate::advanced_cache::Overflow::RefuseNew),
        ]
    });
    // One that refuses what it has no room for has none for the answer either, and asks for it after.
    let runs = runs.filter(|&((room, _, in_time), overflow)| {
        room == whole || !in_time || overflow == crate::advanced_cache::Overflow::EvictOldest
    });
    for ((room, cache, in_time), overflow) in runs {
        for numbered in [true, false] {
            let run = format!("{cache:?}, room {room}, {overflow:?}, numbered {numbered}");
            let stamp = |v: u8| Some(TimestampHint::new(u64::from(v) << 32, &[0x02]).unwrap());
            let live_of = |v: u8| {
                let mut live = sample(u32::from(v), v);
                live.payload = RxBytes::from(vec![v; BYTES]);
                live.timestamp = stamp(v);
                if !numbered {
                    live.source_info = None;
                }
                live
            };
            let kept_of = |v: u8| {
                let mut kept = reply(u32::from(v), v);
                if let InboundReplyBody::Put {
                    payload,
                    source_info,
                    timestamp,
                    ..
                } = &mut kept.body
                {
                    (*payload, *timestamp) = (RxBytes::from(vec![v; BYTES]), stamp(v));
                    if !numbered {
                        *source_info = None;
                    }
                }
                kept
            };
            let (given, losses) = (AtomicU64::new(0), AtomicU64::new(0));
            let missed = Arc::new(AtomicU64::new(0));
            let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
            let mut words = Vec::new();
            let script = Script::new(1);
            let lent = lent_core_over(&mut core, &mut words, room, overflow, &given);
            // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after both.
            let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
            let (subscriber, delivered) = asking_history_in(&script, lent);
            let told = Arc::clone(&missed);
            subscriber
                .sample_miss_listener(move |miss: Miss| {
                    told.fetch_add(u64::from(miss.nb()), Ordering::SeqCst);
                })
                .background();
            let mut waited = 0;
            for v in KEPT + 1..=PUT {
                script.callback(0)(&live_of(v).record());
                waited = waited.max(
                    usize::from(v - KEPT)
                        - delivered.lock().unwrap().len().min(usize::from(v - KEPT)),
                );
                if cache == Cache::AnswersAfter(v - KEPT) {
                    for old in 1..=v {
                        script.reply(0, 0, &kept_of(old));
                    }
                    script.answer_leg(0, 0);
                }
            }
            let heard = delivered.lock().unwrap().clone();
            let sorted = heard.windows(2).all(|pair| pair[0] < pair[1]);
            assert!(sorted, "{run}: {heard:?}");
            let lost =
                |losses: &AtomicU64| losses.load(Ordering::SeqCst) + missed.load(Ordering::SeqCst);
            let first = if in_time { 1 } else { KEPT + 1 };
            assert_eq!(heard, (first..=PUT).collect::<Vec<u8>>(), "{run}");
            assert!(waited * BYTES <= room, "{run}: {waited} waited");
            // The old ones that came too late, each of them.
            let late = match cache {
                Cache::AnswersAfter(_) if !in_time => u64::from(KEPT),
                _ => 0,
            };
            assert_eq!(lost(&losses), late, "{run}");
            script.time_comes(60_000);
            script.callback(0)(&live_of(PUT + 1).record());
            assert_eq!(delivered.lock().unwrap().last(), Some(&(PUT + 1)), "{run}");
            assert_eq!(script.get_count(), 1, "{run}: asked again");
            let short = u64::from(cache == Cache::Silent);
            assert_eq!(lost(&losses), late + short, "{run}");
            drop(subscriber);
            drop(script);
        }
    }
}

/// A reply of `v` stamped as the `v`th second of its publisher, which numbers nothing.
fn stamped(v: u8) -> InboundReply {
    let mut kept = reply(0, v);
    if let InboundReplyBody::Put {
        source_info,
        timestamp,
        ..
    } = &mut kept.body
    {
        *source_info = None;
        *timestamp = Some(TimestampHint::new(u64::from(v) << 32, &[0x02]).unwrap());
    }
    kept
}

/// A subscriber of `options` on `script` that holds back in `room` bytes, driven by `runs` with what it
/// is handed and what it counts as lost.
fn counting_in(
    room: usize,
    options: &AdvancedSubscriberOptions,
    runs: impl FnOnce(&Arc<Script>, &Mutex<Vec<u8>>, &AtomicU64),
) {
    counting_where_silent((room, SILENCE as u32), options, runs);
}

/// [`counting_in`], on an engine that takes an answer for silent after so many milliseconds, none for zero.
fn counting_where_silent(
    (room, silence): (usize, u32),
    options: &AdvancedSubscriberOptions,
    runs: impl FnOnce(&Arc<Script>, &Mutex<Vec<u8>>, &AtomicU64),
) {
    let (given, losses) = (AtomicU64::new(0), AtomicU64::new(0));
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let mut words = Vec::new();
    let script = Script::new(1);
    script.silence.store(silence, Ordering::SeqCst);
    let overflow = crate::advanced_cache::Overflow::EvictOldest;
    let lent = lent_core_over(&mut core, &mut words, room, overflow, &given);
    // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after.
    let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
    let (subscriber, delivered) = asking_in(&script, lent, options);
    runs(&script, &delivered, &losses);
    drop(subscriber);
    drop(script);
}

/// What a program reads of the count of losses from inside its calls: a sample's by its value, a
/// miss by none.
type ReadInCalls = Arc<Mutex<Vec<(Option<u8>, u64)>>>;

/// A subscriber of `options` on `script`, of one leg a get, driven by `runs`, whose callback and miss listener read the
/// count of losses from inside each call, as does a queryable of the session's own as a get asks it.
fn reading_its_count_in(
    script: Arc<Script>,
    options: &AdvancedSubscriberOptions,
    runs: impl FnOnce(&Arc<Script>, &Mutex<Vec<(Option<u8>, u64)>>, &AtomicU64),
) {
    let given = AtomicU64::new(0);
    let losses = Arc::new(AtomicU64::new(0));
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let mut words = Vec::new();
    let overflow = crate::advanced_cache::Overflow::EvictOldest;
    let lent = lent_core_over(&mut core, &mut words, 64 * 1024, overflow, &given);
    // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after.
    let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&*losses)) };
    *script.counted.lock().unwrap() = Some((Arc::clone(&losses), Vec::new()));
    let read = ReadInCalls::default();
    let (samples, misses) = (Arc::clone(&read), Arc::clone(&read));
    let (at_sample, at_miss) = (Arc::clone(&losses), Arc::clone(&losses));
    let subscriber = declared_in_lent_with(
        &script,
        lent,
        options,
        move |sample: Delivery<'_>| {
            let count = at_sample.load(Ordering::SeqCst);
            (samples.lock().unwrap()).push((Some(first_byte(&sample)), count));
        },
        move |_| {
            let count = at_miss.load(Ordering::SeqCst);
            misses.lock().unwrap().push((None, count));
        },
    );
    runs(&script, &read, &losses);
    drop(subscriber);
    drop(script);
}

/// The live [`stamped`] of the same publisher's node.
fn stamped_live(v: u8) -> Sample {
    let mut sample = sample(0, v);
    sample.source_info = None;
    sample.timestamp = TimestampHint::new(u64::from(v) << 32, &[0x02]);
    sample
}

/// A subscriber that asks for the history, of an engine that tells of room, the node of whose answers has
/// one cache alone to answer with where `one`.
fn asking_caches(one: bool) -> (Arc<Script>, Recorded) {
    let script = Script::new(1);
    script.tells_room.store(true, Ordering::SeqCst);
    script.one_cache.store(one, Ordering::SeqCst);
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    let recorded = recording(&script, options);
    (script, recorded)
}

/// What the one cache of a node answers goes on as it comes, from the second sample on, which tells that
/// the oldest come first; a live one waits for the answer's end, as one between two of the answer is
/// older than what is still to come. The node is asked of once an answer, on the history's key. The
/// CONTROL is a node of which nothing is known, whose samples all wait. Turned red by a source that waits
/// for its history's end whoever answers (`SourceState::runs`), or by a live sample that goes on with
/// the answer's.
#[test]
fn what_one_cache_answers_goes_on_as_it_comes() {
    for one in [false, true] {
        let (script, (_subscriber, delivered, _misses)) = asking_caches(one);
        let so_far = |on: &[u8]| {
            let on = if one { on } else { &[] };
            assert_eq!(*delivered.lock().unwrap(), on, "one {one}");
        };
        script.reply(0, 0, &stamped(10));
        so_far(&[]);
        script.reply(0, 0, &stamped(20));
        so_far(&[10, 20]);
        script.callback(0)(&stamped_live(35).record());
        script.reply(0, 0, &stamped(30));
        so_far(&[10, 20, 30]);
        script.reply(0, 0, &stamped(40));
        so_far(&[10, 20, 30]);
        script.answer_leg(0, 0);
        assert_eq!(*delivered.lock().unwrap(), [10, 20, 30, 35, 40]);
        let asked = script.caches_asked.lock().unwrap().clone();
        assert_eq!(asked, [(vec![0x02], "demo/data/@adv/**".to_owned())]);
    }
}

/// A cache that answers with the latest first tells it by its second sample: all of it waits for the end
/// and goes on in the order of the times. Turned red by an answer handed on before two samples of it tell
/// its order (`Held::ascends`).
#[test]
fn what_one_cache_answers_the_latest_first_waits_for_its_end() {
    let (script, (_subscriber, delivered, _misses)) = asking_caches(true);
    for v in [30, 20, 10] {
        script.reply(0, 0, &stamped(v));
    }
    assert!(delivered.lock().unwrap().is_empty());
    script.answer_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 20, 30]);
}

/// The end of the link amid what one cache answers leaves nothing of it held, and the next answer goes on
/// from there as it comes, each sample once. Where the next link's node has another cache too, what comes
/// waits for the end of the answer, whose older ones may be on their way. Turned red by a node taken for
/// what it was over the link before (`State::note_alone`).
#[test]
fn what_one_cache_answered_before_its_link_ended_is_on_before_the_next() {
    for still_one in [true, false] {
        let (script, (_subscriber, delivered, _misses)) = asking_caches(true);
        for v in [10, 20] {
            script.reply(0, 0, &stamped(v));
        }
        assert_eq!(*delivered.lock().unwrap(), [10, 20]);
        script.cut_leg(0, 0);
        script.one_cache.store(still_one, Ordering::SeqCst);
        script.came.fetch_add(1, Ordering::SeqCst);
        tell_room(&script, false);
        assert_eq!(script.get_count(), 2, "CONTROL: asked again");
        for v in [10, 20, 40, 50] {
            script.reply(1, 0, &stamped(v));
        }
        let on: &[u8] = if still_one {
            &[10, 20, 40, 50]
        } else {
            &[10, 20]
        };
        assert_eq!(*delivered.lock().unwrap(), on, "one still {still_one}");
        if !still_one {
            script.reply(1, 0, &stamped(30));
            script.answer_leg(1, 0);
            assert_eq!(*delivered.lock().unwrap(), [10, 20, 30, 40, 50]);
        }
    }
}

/// A second cache a node declares amid the answer of its one cache is asked by its token, and from the first
/// sample of its own on what both answer waits for the end of both, with what is live: each is handed on
/// once, in the order it was put. What went before is the older cache's, put before the second was there.
/// Turned red by a node read once for all its answers (`Run::begins`).
#[test]
fn a_second_cache_declared_amid_the_answer_of_one_is_waited_for() {
    let script = Script::new(1);
    script.tells_room.store(true, Ordering::SeqCst);
    script.one_cache.store(true, Ordering::SeqCst);
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers());
    let (_subscriber, delivered, _misses) = recording(&script, options);
    for v in [10, 20] {
        script.reply(0, 0, &stamped(v));
    }
    assert_eq!(*delivered.lock().unwrap(), [10, 20], "CONTROL: one cache");
    script.one_cache.store(false, Ordering::SeqCst);
    script.token_callback(0)(LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &format!("demo/data/@adv/pub/{}/uhlc/_", publisher_hex()),
        token_id: 1,
    });
    assert_eq!(script.get_count(), 2, "CONTROL: the second's is asked");
    script.callback(0)(&stamped_live(45).record());
    script.reply(1, 0, &stamped(35));
    for v in [30, 40] {
        script.reply(0, 0, &stamped(v));
    }
    assert_eq!(*delivered.lock().unwrap(), [10, 20]);
    script.end_leg(0, 0);
    assert_eq!(
        *delivered.lock().unwrap(),
        [10, 20],
        "the second answers yet"
    );
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 20, 30, 35, 40, 45]);
}

/// A node that had several caches as an answer to the subscriber began is not taken for one with one
/// cache while it waits: what another gave may be on its way still, though its publisher is gone since.
/// Turned red by the last word alone read (`Run::begins`).
#[test]
fn a_node_that_had_two_caches_is_waited_for_though_one_is_gone() {
    let (script, (_subscriber, delivered, _misses)) = asking_caches(false);
    script.reply(0, 0, &stamped(20));
    script.cut_leg(0, 0);
    script.one_cache.store(true, Ordering::SeqCst);
    script.came.fetch_add(1, Ordering::SeqCst);
    tell_room(&script, false);
    for v in [20, 30] {
        script.reply(1, 0, &stamped(v));
    }
    assert!(delivered.lock().unwrap().is_empty());
    script.answer_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [20, 30]);
}

/// A program that reads the count of losses from inside its sample callback reads what was lost before
/// that sample, in the same walk too: here the history that ran out of its time, counted as what it
/// brought goes on. Turned red by a callback called before the count is written (`hand_sample`).
#[test]
fn a_sample_callback_reads_the_losses_before_its_sample() {
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    reading_its_count_in(Script::new(1), &options, |script, read, losses| {
        for v in [10, 20] {
            script.reply(0, 0, &stamped(v));
        }
        assert!(read.lock().unwrap().is_empty(), "CONTROL: held");
        for asked in 1..=2 {
            script.time_comes(asked * get_timeout());
        }
        assert_eq!(*read.lock().unwrap(), [(Some(10), 1), (Some(20), 1)]);
        assert_eq!(losses.load(Ordering::SeqCst), 1);
    });
}

/// A program that reads the count of losses from inside its miss listener reads what was lost before
/// the hole it is told: the history asked of a node the session's opening came to later began to come
/// and counts one as it runs out of its time, asked again too, and the hole told tells what it left out,
/// so the sample after it reads that one taken back. Turned red by a listener called before the count is
/// written (`tell_miss`), or by one taken back in a walk that never wrote it.
#[test]
fn a_miss_listener_reads_the_losses_before_its_hole() {
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    let opening = Script::new(1);
    opening.opens.store(true, Ordering::SeqCst);
    reading_its_count_in(opening, &options, |script, read, losses| {
        script.answer_leg(0, 0);
        script.callback(0)(&sample(0, 10).record());
        script.opening.lock().unwrap().push((2, None));
        script.came.fetch_add(1, Ordering::SeqCst);
        tell_room(script, false);
        assert_eq!(script.get_count(), 2, "CONTROL: the node is asked");
        script.reply(1, 0, &reply(0, 10));
        script.callback(0)(&sample(2, 12).record());
        assert_eq!(*read.lock().unwrap(), [(Some(10), 0)], "CONTROL: held");
        for asked in 1..=2 {
            script.time_comes(asked * get_timeout());
        }
        assert_eq!(
            *read.lock().unwrap(),
            [(Some(10), 0), (None, 1), (Some(12), 0)]
        );
        assert_eq!(losses.load(Ordering::SeqCst), 0, "the hole told tells it");
    });
}

/// A source that goes on already waits for no history of a later node that has not begun to come, with
/// no recovery asked for: a live sample past a hole goes on at once, the hole told before it, as
/// upstream's does (`zenoh-ext/src/advanced_subscriber.rs` @
/// `"Sample missed: missed {} samples from {:?}.",`). Once that history comes, one past a hole waits
/// for it, and goes on after what fills it. Turned red by a wait for a get that brought nothing, or by
/// none for one that brings (`SourceState::waits`).
#[test]
fn a_source_that_goes_on_waits_for_a_later_history_once_it_comes() {
    let script = Script::new(1);
    script.opens.store(true, Ordering::SeqCst);
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    let (_subscriber, delivered, misses) = recording(&script, options);
    script.answer_leg(0, 0);
    script.callback(0)(&sample(0, 10).record());
    script.opening.lock().unwrap().push((2, None));
    script.came.fetch_add(1, Ordering::SeqCst);
    tell_room(&script, false);
    assert_eq!(script.get_count(), 2, "CONTROL: the node is asked");

    script.callback(0)(&sample(2, 12).record());
    assert_eq!(*delivered.lock().unwrap(), [10, 12], "it has not begun");
    assert_eq!(misses.lock().unwrap().len(), 1, "the hole is told");

    script.reply(1, 0, &reply(2, 12));
    script.callback(0)(&sample(4, 14).record());
    assert_eq!(*delivered.lock().unwrap(), [10, 12], "held for what comes");
    script.reply(1, 0, &reply(3, 13));
    assert_eq!(*delivered.lock().unwrap(), [10, 12, 13, 14]);
    script.answer_leg(1, 0);
    assert_eq!(misses.lock().unwrap().len(), 1, "no hole more");
}

/// A hole kept from before a history came short, told to the listener declared after, says nothing of
/// what that history left out: the hole is counted lost no more, and the history's one stays counted.
/// Turned red by a listener's declaration that notes the hole as one found then
/// (`State::numbers_tell`).
#[test]
fn a_hole_told_late_leaves_the_short_history_counted() {
    let losses = AtomicU64::new(0);
    let given = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let mut words = Vec::new();
    let script = Script::new(1);
    script.opens.store(true, Ordering::SeqCst);
    let overflow = crate::advanced_cache::Overflow::EvictOldest;
    let lent = lent_core_over(&mut core, &mut words, 64 * 1024, overflow, &given);
    // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after.
    let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    let subscriber = declared_in_lent_unheard(&script, lent, &options, |_| {});
    let lost = || losses.load(Ordering::SeqCst);
    script.answer_leg(0, 0);
    script.callback(0)(&sample(0, 10).record());
    script.callback(0)(&sample(2, 12).record());
    assert_eq!(lost(), 1, "CONTROL: the hole, no listener standing");
    script.opening.lock().unwrap().push((2, None));
    script.came.fetch_add(1, Ordering::SeqCst);
    tell_room(&script, false);
    assert_eq!(script.get_count(), 2, "CONTROL: the node is asked");
    script.time_comes(get_timeout());
    assert_eq!(lost(), 2, "CONTROL: its history came short");
    let misses = Arc::new(Mutex::new(Vec::new()));
    let told = Arc::clone(&misses);
    let listener = subscriber.sample_miss_listener(move |miss| {
        told.lock().unwrap().push(miss.nb());
    });
    assert_eq!(*misses.lock().unwrap(), [1], "CONTROL: the hole is told");
    assert_eq!(lost(), 1, "the history's one is told by nothing");
    drop(listener);
    drop(subscriber);
    drop(script);
}

/// A queryable of the session's own, which the engine asks as it takes the get, reads what was lost
/// before that get: here the history no node answered, counted in the walk that asks a detected
/// publisher for its own. Turned red by a get asked before the count is written (`issue_get`).
#[test]
fn a_queryable_of_its_own_reads_the_losses_before_the_get() {
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers());
    reading_its_count_in(Script::new(1), &options, |script, read, _| {
        token_stood(script, &timestamped_token());
        assert_eq!(script.get_count(), 1, "CONTROL: every publisher is asked");
        script.time_comes(get_timeout());
        assert_eq!(script.get_count(), 2, "CONTROL: then the one that stood");
        let counted = script.counted.lock().unwrap();
        assert_eq!(counted.as_ref().map(|(_, at)| &**at), Some(&[0, 1][..]));
        assert!(read.lock().unwrap().is_empty(), "with no call between");
    });
}

/// Samples too late to go on are counted each once, though the get of every publisher's history and that
/// of a publisher that came since both bring them, one after the other or beside each other, and whichever
/// is over first; a publisher that stood is asked once, and its late samples are counted so too. Turned red by a count of what each answer brings (`SourceState::late_is_new`), or by
/// one that forgets what came late once a get is over (`SourceState::drained`).
#[test]
fn a_sample_two_answers_bring_too_late_is_counted_once() {
    const ROOM: usize = 64 * 1024;
    const KEPT: u8 = 10;
    const PUT: u8 = 240;
    let live_of = |v: u8| {
        let mut live = sample(0, v);
        live.payload = RxBytes::from(vec![v; 2000]);
        live.source_info = None;
        live.timestamp = Some(TimestampHint::new(u64::from(v) << 32, &[0x02]).unwrap());
        live
    };
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers());
    counting_in(ROOM, &options, |script, delivered, losses| {
        token_stood(script, &timestamped_token());
        for v in KEPT + 1..=PUT {
            script.callback(0)(&live_of(v).record());
        }
        for old in 1..=KEPT {
            script.reply(0, 0, &stamped(old));
        }
        script.answer_leg(0, 0);
        assert_eq!(script.get_count(), 1, "asked once");
        assert_eq!(delivered.lock().unwrap().first(), Some(&(KEPT + 1)));
        assert_eq!(losses.load(Ordering::SeqCst), u64::from(KEPT));
    });
    for (first, beside) in [(0, false), (1, false), (0, true), (1, true)] {
        let run = format!("get {first} first, beside each other {beside}");
        counting_in(ROOM, &options, |script, delivered, losses| {
            let token = timestamped_token();
            script.token_callback(0)(LivelinessSample {
                kind: LivelinessSampleKind::Put,
                keyexpr: &token,
                token_id: 1,
            });
            assert_eq!(script.get_count(), 2, "CONTROL: a get of its own");
            for v in KEPT + 1..=PUT {
                script.callback(0)(&live_of(v).record());
            }
            assert!(!delivered.lock().unwrap().is_empty(), "CONTROL: it went on");
            let second = 1 - first;
            if beside {
                for old in 1..=KEPT {
                    script.reply(first, 0, &stamped(old));
                    script.reply(second, 0, &stamped(old));
                }
                script.answer_leg(first, 0);
            } else {
                for old in 1..=KEPT {
                    script.reply(first, 0, &stamped(old));
                }
                script.answer_leg(first, 0);
                script.callback(0)(&live_of(PUT + 1).record());
                for old in 1..=KEPT {
                    script.reply(second, 0, &stamped(old));
                }
            }
            script.answer_leg(second, 0);
            script.callback(0)(&live_of(PUT + 2).record());
            let heard = delivered.lock().unwrap().clone();
            assert_eq!(heard.first(), Some(&(KEPT + 1)), "{run}");
            assert_eq!(heard.last(), Some(&(PUT + 2)), "{run}");
            assert_eq!(losses.load(Ordering::SeqCst), u64::from(KEPT), "{run}");
        });
    }
}

/// A sample too late to go on that one answer lost and another brings is counted as the ones beside it are,
/// whichever of the two gets lost it, whether it came before the rest of the other answer or behind it, and
/// in whichever order the cache answers. Turned red by all that lies between two samples that came taken
/// for come (`Held::note`).
#[test]
fn a_late_sample_an_answer_lost_is_counted_as_another_brings_it() {
    const KEPT: u8 = 10;
    const PUT: u8 = 240;
    const LOST: u8 = 5;
    let live_of = |v: u8| {
        let mut live = sample(0, v);
        live.payload = RxBytes::from(vec![v; 2000]);
        live.source_info = None;
        live.timestamp = Some(TimestampHint::new(u64::from(v) << 32, &[0x02]).unwrap());
        live
    };
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers());
    let mut wrong = Vec::new();
    for lossy in [0, 1] {
        for beside in [false, true] {
            for latest_first in [false, true] {
                let run =
                    format!("get {lossy} lost it, beside {beside}, latest first {latest_first}");
                counting_in(64 * 1024, &options, |script, delivered, losses| {
                    let token = timestamped_token();
                    script.token_callback(0)(LivelinessSample {
                        kind: LivelinessSampleKind::Put,
                        keyexpr: &token,
                        token_id: 1,
                    });
                    assert_eq!(script.get_count(), 2, "CONTROL: a get of its own, {run}");
                    for v in KEPT + 1..=PUT {
                        script.callback(0)(&live_of(v).record());
                    }
                    assert!(!delivered.lock().unwrap().is_empty(), "CONTROL: {run}");
                    let mut cache: Vec<u8> = (1..=KEPT).collect();
                    if latest_first {
                        cache.reverse();
                    }
                    let lost = cache.iter().position(|&v| v == LOST).unwrap();
                    let answers = |get, at: usize| {
                        let v = cache[at];
                        if get != lossy {
                            script.reply_after(get, &stamped(v), false);
                        } else if v != LOST {
                            script.reply_after(get, &stamped(v), at == lost + 1);
                        }
                    };
                    if beside {
                        for at in 0..cache.len() {
                            // The other answer is one sample behind.
                            answers(lossy, at);
                            if let Some(before) = at.checked_sub(1) {
                                answers(1 - lossy, before);
                            }
                        }
                        answers(1 - lossy, cache.len() - 1);
                    } else {
                        (0..cache.len()).for_each(|at| answers(lossy, at));
                    }
                    script.calling(lossy, 0).note_end(GetOutcome::HOLED_EARLIER);
                    script.end_leg(lossy, 0);
                    // What is still out, and what is asked for once more, is given whole.
                    while let Some(get) = script.gets_out().next() {
                        assert!(script.get_count() < 6, "{run}: asked without end");
                        for &v in &cache {
                            script.reply_after(get, &stamped(v), false);
                        }
                        script.answer_leg(get, 0);
                    }
                    let counted = losses.load(Ordering::SeqCst);
                    wrong.extend((counted != u64::from(KEPT)).then(|| format!("{run}: {counted}")));
                });
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// How many answers in turn that say nothing new have a history given up (`State::asks_barren`).
const BARREN: usize = 7;

/// The answers to one history that each lost something say together whether anything is missing: each
/// sample one of them brought with nothing lost before it, and the end one of them told with nothing lost
/// before that, leave no place for another. Such a history is asked for no more and counted by none. Where
/// each answer lost something at the same place, a few more are asked for and it is counted once. Turned
/// red by either taken for the other (`State::history_told`), or by a history given up at the first
/// answer that brought nothing new (`State::asks_barren`).
#[test]
fn a_history_is_whole_where_no_place_is_left_that_every_answer_lost() {
    use GetOutcome::Answered;
    const HOLED: GetOutcome = GetOutcome::HOLED;
    const EARLIER: GetOutcome = GetOutcome::HOLED_EARLIER;
    // Each answer: its samples, those that follow a loss marked, and its end.
    type Answer = (&'static [(u8, bool)], GetOutcome);
    let hole: Answer = (&[(1, false), (3, true)], EARLIER);
    let cells: [(&str, Vec<Answer>, &[u8], u64); 6] = [
        (
            "what one lost another brought",
            vec![hole, (&[(1, false), (2, false), (3, false)], HOLED)],
            &[1, 2, 3],
            0,
        ),
        (
            "one lost nothing",
            vec![hole, (&[(1, false), (3, false)], Answered)],
            &[1, 3],
            0,
        ),
        (
            "nothing was before the first",
            vec![(&[(1, true), (2, false)], EARLIER), (&[(1, false)], HOLED)],
            &[1, 2],
            0,
        ),
        ("each lost one place", vec![hole; 1 + BARREN], &[1, 3], 1),
        (
            "each lost its end",
            vec![(&[(1, false), (2, false)], HOLED); 1 + BARREN],
            &[1, 2],
            1,
        ),
        (
            "a later one closes the place",
            vec![hole, hole, (&[(1, false), (3, false)], HOLED)],
            &[1, 3],
            0,
        ),
    ];
    for (name, answers, heard, short) in cells {
        let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
        counting_in(1024 * 1024, &options, |script, delivered, losses| {
            for (at, (samples, end)) in answers.iter().enumerate() {
                assert_eq!(script.get_count(), at + 1, "{name}: asked");
                assert_eq!(losses.load(Ordering::SeqCst), 0, "{name}: still asked for");
                for &(v, after_loss) in *samples {
                    script.reply_after(at, &stamped(v), after_loss);
                }
                script.calling(at, 0).note_end(*end);
                script.end_leg(at, 0);
            }
            assert_eq!(script.get_count(), answers.len(), "{name}: asked no more");
            assert_eq!(*delivered.lock().unwrap(), heard, "{name}");
            assert_eq!(losses.load(Ordering::SeqCst), short, "{name}");
        });
    }
}

/// The history of a publisher, asked of its cache alone as it came after the subscriber or with every
/// other's, counts one where that cache says nothing to the end of the get's time, went before it did, or gave an answer that lost
/// all it had: whether its samples are numbered or not, and whether they waited all that time or filled the
/// hold-back and went on before. Each live one is handed on, and none is told missed. The CONTROL is a
/// publisher whose first live sample is its first of all, by its number: nothing is counted. Turned red by a get of a history taken for one of a hole once its source
/// goes on (`SourceState::asks_hole`), or by a live sample's number taken for one an answer brought
/// (`SourceState::TELLS`).
#[test]
fn a_history_nobody_gave_is_counted_once_though_live_samples_went_on() {
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers());
    let ends = [GetOutcome::TIMED_OUT, GetOutcome::CUT, GetOutcome::HOLED];
    let mut wrong = Vec::new();
    let mut cells = Vec::new();
    for end in ends {
        for (numbered, put) in [(true, 240), (true, 3), (false, 240), (false, 3)] {
            for late in [true, false] {
                cells.push((end, numbered, put, late, 1));
                if numbered {
                    cells.push((end, numbered, put, late, 0));
                }
            }
        }
    }
    for (end, numbered, put, late, from) in cells {
        let run = format!("{end:?}, numbered {numbered}, {put} put from {from}, late {late}");
        counting_in(64 * 1024, &options, |script, delivered, losses| {
            if late {
                script.answer_leg(0, 0);
                let token = if numbered {
                    format!("demo/data/@adv/pub/{}/7/_", publisher_hex())
                } else {
                    timestamped_token()
                };
                script.token_callback(0)(LivelinessSample {
                    kind: LivelinessSampleKind::Put,
                    keyexpr: &token,
                    token_id: 1,
                });
                assert_eq!(script.get_count(), 2, "CONTROL: a get of its own, {run}");
            }
            let live_of = |v: u8| {
                let mut live = sample(u32::from(v - 1 + from), v);
                live.payload = RxBytes::from(vec![v; 2000]);
                live.timestamp = Some(TimestampHint::new(u64::from(v) << 32, &[0x02]).unwrap());
                if !numbered {
                    live.source_info = None;
                }
                live
            };
            for v in 1..=put {
                script.callback(0)(&live_of(v).record());
            }
            let went = !delivered.lock().unwrap().is_empty();
            assert_eq!(went, put == 240, "CONTROL: {run}");
            for now in (1_000..=60_000).step_by(500) {
                for get in script.gets_out().collect::<Vec<_>>() {
                    if end != GetOutcome::TIMED_OUT {
                        script.calling(get, 0).note_end(end);
                        script.end_leg(get, 0);
                    }
                }
                silence_comes(script, now);
            }
            assert!(script.gets_over(), "{run}");
            assert!(script.get_count() < 12, "{run}: asked without end");
            script.callback(0)(&live_of(put + 1).record());
            let heard = delivered.lock().unwrap().clone();
            assert_eq!(heard, (1..=put + 1).collect::<Vec<u8>>(), "{run}");
            let short = losses.load(Ordering::SeqCst);
            // Its numbers from its first of all on tell that nothing was before.
            let left = u64::from(from != 0);
            wrong.extend((short != left).then(|| format!("{run}: {short}")));
        });
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The history of a numbered publisher whose first live sample is not its first of all, however often it
/// is asked for before its time is over: with every other's, of its cache alone, or both beside each
/// other, and once more after a silence or for one that began to come. Where no answer brought a sample
/// one is counted, whatever live ones follow, as their numbers tell nothing of what was before the first.
/// Where one brought some, in time or by the last get asked, the numbers tell: each sample that did not
/// come is counted, and none where all did. Turned red by a live sample's number taken for one an answer
/// brought (`State::count_unheard`).
#[test]
fn a_history_asked_more_than_once_is_counted_by_what_its_answers_brought() {
    /// The live samples there are before the history's end, and after it.
    const LIVE: [u32; 2] = [4, 5];
    const AFTER: [u32; 2] = [6, 7];
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers());
    // What the first get asked of the publisher brings, and what each later one does.
    let answers: [(&[u32], &[u32]); 9] = [
        (&[], &[]),
        (&[1], &[]),
        (&[], &[1]),
        (&[2, 3], &[]),
        (&[1, 3], &[]),
        (&[1], &[2]),
        (&[1], &[1, 2, 3]),
        (&[], &[1, 2, 3]),
        (&[1, 2, 3], &[]),
    ];
    let ends = [GetOutcome::TIMED_OUT, GetOutcome::CUT, GetOutcome::HOLED];
    let (mut wrong, mut twice) = (Vec::new(), 0);
    for silence in [SILENCE as u32, 0] {
        for (every, own) in [(true, false), (false, true), (true, true)] {
            for end in ends {
                for (first, later) in answers {
                    let run = format!(
                        "silence {silence}, every {every}, own {own}, {end:?}, {first:?} then {later:?}"
                    );
                    counting_where_silent(
                        (64 * 1024, silence),
                        &options,
                        |script, delivered, losses| {
                            if !every {
                                script.answer_leg(0, 0);
                            }
                            for sn in LIVE.into_iter().take(usize::from(own)) {
                                script.callback(0)(&sample(sn, sn as u8).record());
                            }
                            if own {
                                script.token_callback(0)(LivelinessSample {
                                    kind: LivelinessSampleKind::Put,
                                    keyexpr: &format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
                                    token_id: 1,
                                });
                            }
                            for sn in LIVE.into_iter().skip(usize::from(own)) {
                                script.callback(0)(&sample(sn, sn as u8).record());
                            }
                            let from = usize::from(!every);
                            let mut next = from;
                            for now in (1_000..=60_000).step_by(500) {
                                while next < script.get_count() {
                                    let brings = if next == from { first } else { later };
                                    for &sn in brings {
                                        script.reply_after(next, &reply(sn, sn as u8), false);
                                    }
                                    next += 1;
                                }
                                for get in script.gets_out().collect::<Vec<_>>() {
                                    if end != GetOutcome::TIMED_OUT {
                                        script.calling(get, 0).note_end(end);
                                        script.end_leg(get, 0);
                                    }
                                }
                                silence_comes(script, now);
                            }
                            assert!(script.gets_over(), "{run}");
                            assert!(next < 2 * (2 + BARREN), "{run}: asked without end");
                            twice += usize::from(next > from + 1);
                            for sn in AFTER {
                                script.callback(0)(&sample(sn, sn as u8).record());
                            }
                            let heard = delivered.lock().unwrap().clone();
                            let short = losses.load(Ordering::SeqCst);
                            let brought =
                                first
                                    .iter()
                                    .chain(if next > from + 1 { later } else { &[] });
                            let missing = |&oldest: &u32| {
                                let put = oldest..=AFTER[1];
                                put.filter(|&sn| !heard.contains(&(sn as u8))).count() as u64
                            };
                            let expected = brought.min().map_or(1, missing);
                            let live = LIVE.into_iter().chain(AFTER);
                            let in_order = heard.is_sorted_by(|a, b| a < b)
                                && live.into_iter().all(|sn| heard.contains(&(sn as u8)));
                            let is_right = in_order && short == expected;
                            wrong.extend((!is_right).then(|| {
                                format!("{run}: {next} gets, {short} not {expected}, {heard:?}")
                            }));
                        },
                    );
                }
            }
        }
    }
    assert!(twice > 0, "CONTROL: some are asked more than once");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A history asked for again as its publisher's token comes anew, which nobody answers, counts none for what
/// an earlier one said of what was before the first live sample: that its cache kept nothing, by an answer
/// that ended whole, or that it was not heard, which is counted already. The CONTROL is the same history
/// asked first. Turned red by an answered history that says nothing of its source, or by a count that says
/// none (`SourceState::TELLS`).
#[test]
fn a_history_asked_again_counts_nothing_the_one_before_it_told() {
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers());
    for (before, short) in [
        (None, 1),
        (Some(GetOutcome::Answered), 0),
        (Some(GetOutcome::TIMED_OUT), 1),
    ] {
        counting_where_silent((64 * 1024, 0), &options, |script, delivered, losses| {
            let token = format!("demo/data/@adv/pub/{}/7/_", publisher_hex());
            let comes = |token_id| {
                script.token_callback(0)(LivelinessSample {
                    kind: LivelinessSampleKind::Put,
                    keyexpr: &token,
                    token_id,
                });
            };
            script.answer_leg(0, 0);
            if let Some(end) = before {
                comes(1);
                assert_eq!(
                    script.get_count(),
                    2,
                    "CONTROL: a get of its own, {before:?}"
                );
                script.callback(0)(&sample(4, 4).record());
                script.calling(1, 0).note_end(end);
                script.end_leg(1, 0);
            } else {
                script.callback(0)(&sample(4, 4).record());
            }
            assert!(script.gets_over(), "{before:?}");
            assert_eq!(*delivered.lock().unwrap(), [4], "CONTROL: {before:?}");
            comes(2);
            assert!(!script.gets_over(), "CONTROL: asked again, {before:?}");
            for now in (1_000..=60_000).step_by(500) {
                silence_comes(script, now);
            }
            assert!(script.gets_over(), "{before:?}");
            for sn in [5, 6] {
                script.callback(0)(&sample(sn, sn as u8).record());
            }
            assert_eq!(*delivered.lock().unwrap(), [4, 5, 6], "{before:?}");
            assert_eq!(losses.load(Ordering::SeqCst), short, "{before:?}");
        });
    }
}

/// The history of a publisher that started again, asked of it alone as its token came anew, that no answer
/// brings whole counts one, whatever a late answer brings of its life before: that answer's numbers tell
/// nothing of the new life's first samples, nor does the count of the life before. The CONTROLs are the same
/// new life met by its first number of all, or by an answer that lost nothing before its first: its
/// numbers tell all, and nothing is counted. Turned red by a sample of the life before, or one that came
/// after a loss, taken for the oldest its cache has (`SourceState::TELLS`).
#[test]
fn an_answer_of_a_restarted_publishers_life_before_tells_nothing_of_the_new_one() {
    const LIVE: bool = true;
    /// How many samples of the life before were heard, past any number of the new one's.
    const OLD: u32 = 9;
    /// Whether a sample is live, its number, when it was put, and whether it came after a loss.
    type Step = (bool, u32, u64, bool);
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers());
    let cells: [(&str, &[Step], u64); 7] = [
        ("no answer", &[(LIVE, 4, 204, false)], 1),
        (
            "an old answer behind the live",
            &[
                (LIVE, 4, 204, false),
                (false, 0, 100, false),
                (false, 1, 101, false),
            ],
            1,
        ),
        (
            "a part of an old answer behind the live",
            &[(LIVE, 4, 204, false), (false, 1, 101, false)],
            1,
        ),
        (
            "an old answer, and a new one that lost its first",
            &[
                (LIVE, 4, 204, false),
                (false, 1, 101, false),
                (false, 3, 203, true),
            ],
            1,
        ),
        ("a new one that lost its first", &[(false, 3, 203, true)], 1),
        (
            "CONTROL: an old answer, and a new one that lost nothing",
            &[
                (LIVE, 4, 204, false),
                (false, 1, 101, false),
                (false, 3, 203, false),
            ],
            0,
        ),
        (
            "CONTROL: its first number of all, and an old answer",
            &[(LIVE, 0, 200, false), (false, 1, 101, false)],
            0,
        ),
    ];
    let mut wrong = Vec::new();
    for end in [GetOutcome::TIMED_OUT, GetOutcome::CUT, GetOutcome::HOLED] {
        for (name, steps, short) in cells {
            let run = format!("{name}, {end:?}");
            counting_in(64 * 1024, &options, |script, delivered, losses| {
                script.answer_leg(0, 0);
                for sn in 0..OLD {
                    script.callback(0)(&put_at(sn, 100 + u64::from(sn), sn as u8).record());
                }
                script.token_callback(0)(LivelinessSample {
                    kind: LivelinessSampleKind::Put,
                    keyexpr: &format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
                    token_id: 2,
                });
                assert_eq!(
                    script.get_count(),
                    2,
                    "CONTROL: its history is asked, {run}"
                );
                let (mut last, mut heard) = (0, (0..OLD as u8).collect::<Vec<_>>());
                for &(live, sn, secs, after_loss) in steps {
                    if live {
                        script.callback(0)(&put_at(sn, secs, sn as u8 + 10).record());
                    } else {
                        script.reply_after(1, &reply_at(sn, secs, sn as u8 + 10), after_loss);
                    }
                    if secs >= 200 {
                        heard.push(sn as u8 + 10);
                        last = last.max(sn);
                    }
                }
                heard[OLD as usize..].sort_unstable();
                for now in (1_000..=60_000).step_by(500) {
                    for get in script.gets_out().collect::<Vec<_>>() {
                        if end != GetOutcome::TIMED_OUT {
                            script.calling(get, 0).note_end(end);
                            script.end_leg(get, 0);
                        }
                    }
                    silence_comes(script, now);
                }
                assert!(script.gets_over(), "{run}");
                let next = last + 1;
                let live = put_at(next, 200 + u64::from(next), next as u8 + 10);
                script.callback(0)(&live.record());
                heard.push(next as u8 + 10);
                let (told, counted) = (delivered.lock().unwrap(), losses.load(Ordering::SeqCst));
                let is_right = *told == heard && counted == short;
                wrong.extend((!is_right).then(|| format!("{run}: {counted}, {told:?}")));
            });
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// As above once the live samples of the new life filled the hold-back and went on: a late sample is of
/// that life by when it was put, though its number is one either life has. The ones it was put with are
/// told by their numbers, the history that came short by one, and an old sample tells of neither. Turned red
/// by the last stamp of the life before let go of as the new one's first sample goes on
/// (`SourceState::over_at`).
#[test]
fn a_late_sample_is_told_from_its_publishers_life_before_once_the_new_one_went_on() {
    const FROM: u32 = 4;
    const PUT: u32 = 60;
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers());
    // The late answer, each its number, when it was put and whether it came after a loss.
    type Late = &'static [(u32, u64, bool)];
    let cells: [(&str, Late, u64); 5] = [
        ("no answer", &[], 1),
        ("an old answer", &[(0, 100, false), (1, 101, false)], 1),
        ("a part of an old answer", &[(2, 102, false)], 1),
        ("a new one that lost its first", &[(2, 202, true)], 2 + 1),
        (
            "CONTROL: a new one that lost nothing",
            &[(2, 202, false)],
            2,
        ),
    ];
    for (name, answer, short) in cells {
        counting_in(64 * 1024, &options, |script, delivered, losses| {
            script.answer_leg(0, 0);
            for sn in 0..9 {
                script.callback(0)(&put_at(sn, 100 + u64::from(sn), sn as u8).record());
            }
            script.token_callback(0)(LivelinessSample {
                kind: LivelinessSampleKind::Put,
                keyexpr: &format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
                token_id: 2,
            });
            let live = |sn: u32| {
                let mut live = put_at(sn, 200 + u64::from(sn), sn as u8 + 10);
                live.payload = RxBytes::from(vec![sn as u8 + 10; 2000]);
                script.callback(0)(&live.record());
            };
            (FROM..PUT).for_each(live);
            assert!(
                delivered.lock().unwrap().len() > 9,
                "CONTROL: {name}: it went on"
            );
            for &(sn, secs, after_loss) in answer {
                script.reply_after(1, &reply_at(sn, secs, sn as u8 + 10), after_loss);
            }
            for now in (1_000..=60_000).step_by(500) {
                silence_comes(script, now);
            }
            assert!(script.gets_over(), "{name}");
            live(PUT);
            let heard: Vec<u8> = (0..9).chain((FROM..=PUT).map(|sn| sn as u8 + 10)).collect();
            assert_eq!(*delivered.lock().unwrap(), heard, "{name}");
            assert_eq!(losses.load(Ordering::SeqCst), short, "{name}");
        });
    }
}

/// A sample an answer of a history lost while the room was full is asked for again before what follows it
/// goes on, wherever in the answer it was: handed on where another answer has it, and counted once where
/// none does. Turned red by letting a sample go on for the room that came after a loss
/// (`Held::first_answered`), or by forgetting the loss of one admitted again as room was made
/// (`State::comes_again`).
#[test]
fn a_sample_a_history_lost_is_asked_for_again_where_its_answers_fill_the_room() {
    const PUT: u8 = 60;
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    // What each answer lost, the last of them each after it, whether none has that, and the count.
    let cells: [(&str, &[&[u8]], bool, u64); 10] = [
        ("nothing", &[&[]], false, 0),
        ("an early one", &[&[3], &[]], false, 0),
        ("one as the room fills", &[&[30], &[]], false, 0),
        ("one past the room", &[&[57], &[]], false, 0),
        // The third brings nothing new and what it lost was let go of, so it counts, before the
        // samples let go of are asked for and all come: no more than one too many.
        ("another each", &[&[3], &[30], &[57], &[]], false, 1),
        ("two, then one of them", &[&[3, 57], &[57], &[]], false, 0),
        ("an early one, by all", &[&[3]], true, 1),
        ("one as the room fills, by all", &[&[30]], true, 1),
        ("one past the room, by all", &[&[57]], true, 1),
        (
            "an early one, and another by all",
            &[&[3, 57], &[57]],
            true,
            1,
        ),
    ];
    let mut wrong = Vec::new();
    for (name, lost, by_all, short) in cells {
        counting_in(64 * 1024, &options, |script, delivered, losses| {
            let mut asked = 0;
            while script.get_count() > asked {
                assert!(asked < 12, "{name}: it is asked for with no end");
                let since = {
                    let gets = script.gets.lock().unwrap();
                    wz_session_core::selector_params::param_value(&gets[asked].parameters, "_since")
                        .map_or(0, |since| since.parse::<u64>().expect("a time"))
                };
                let lost = lost[asked.min(lost.len() - 1)];
                let (mut after, mut end) = (false, GetOutcome::Answered);
                for v in (1..=PUT).filter(|&v| u64::from(v) << 32 >= since) {
                    if lost.contains(&v) {
                        (after, end) = (true, GetOutcome::HOLED_EARLIER);
                        continue;
                    }
                    let mut reply = stamped(v);
                    if let InboundReplyBody::Put { payload, .. } = &mut reply.body {
                        *payload = RxBytes::from(vec![v; 2000]);
                    }
                    script.reply_after(asked, &reply, core::mem::take(&mut after));
                }
                script.calling(asked, 0).note_end(end);
                script.end_leg(asked, 0);
                asked += 1;
            }
            let none_has = lost[lost.len() - 1];
            assert_eq!(by_all, !none_has.is_empty(), "CONTROL: {name}");
            let all: Vec<u8> = (1..=PUT).filter(|v| !none_has.contains(v)).collect();
            let heard = delivered.lock().unwrap();
            let counted = losses.load(Ordering::SeqCst);
            if *heard != all || counted != short {
                let missing: Vec<u8> = (1..=PUT).filter(|v| !heard.contains(v)).collect();
                wrong.push(format!(
                    "{name}: {counted}, without {missing:?}, asked {asked}"
                ));
            }
        });
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What one node lost is no loss of another's: a history of two nodes each of whose samples an answer
/// brought after none was lost is whole, and is asked for no more. It is of every source that node has one of,
/// one first met after it too. The CONTROL is a loss nobody names the node of, after which the other's
/// first is asked for again. Turned red by a loss of one node told of every source
/// (`State::follows_loss`), or of the one it was told with alone.
#[test]
fn what_one_node_lost_is_told_of_its_own_sources_alone() {
    use LostBefore::{Nothing, OfAny, OfResponder};
    /// Who a sample is of: the node that loses, its numbered publisher, or the other node.
    #[derive(Clone, Copy, PartialEq)]
    enum Of {
        Loses,
        Numbers,
        Other,
    }
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    let sample = |of: Of, v: u8| match of {
        Of::Loses => stamped(v),
        Of::Numbers => reply(u32::from(v), v),
        Of::Other => {
            let mut other = stamped(v);
            if let InboundReplyBody::Put { timestamp, .. } = &mut other.body {
                *timestamp = Some(TimestampHint::new(u64::from(v) << 32, &[0x03]).unwrap());
            }
            other
        }
    };
    for (name, loses, lost, met_after, asked) in [
        ("one node's", Of::Loses, OfResponder, Of::Other, 2),
        ("CONTROL: of nobody named", Of::Loses, OfAny, Of::Other, 3),
        (
            "another source of it",
            Of::Numbers,
            OfResponder,
            Of::Loses,
            3,
        ),
    ] {
        counting_in(1024 * 1024, &options, |script, _, losses| {
            // Each answer loses one the other brings, and the other source comes behind that.
            for (get, held) in [[1, 3, 4, 5], [1, 2, 3, 5]].iter().enumerate() {
                let mut before = 0;
                for &v in held {
                    let after = if v == before + 1 { Nothing } else { lost };
                    script.reply_past(get, &sample(loses, v), after);
                    before = v;
                }
                for v in [11, 12] {
                    script.reply_past(get, &sample(met_after, v), Nothing);
                }
                script.calling(get, 0).note_end(GetOutcome::HOLED_EARLIER);
                script.end_leg(get, 0);
            }
            assert_eq!(script.get_count(), asked, "{name}");
            assert_eq!(losses.load(Ordering::SeqCst), 0, "{name}");
        });
    }
}

/// A node that gave all of its answer, nothing lost, ends the wait of its own publisher, whose samples go
/// on while another node's history is asked for again: gone on, they are whole still, and the history is
/// over as the other's is. The CONTROLS are a loss nobody names the node of after them, which may be of a
/// sample of theirs another node keeps, and samples an earlier answer left a hole between, which the whole
/// one begins past, and all of the other's lost each time: what nobody can say of is counted. Turned red by
/// one that went on whole taken for one nothing is known of (`State::node_answered`), by a loss of
/// anybody's that leaves it whole (`State::follows_loss`), by a wait that ends whole whatever is held, or
/// by what went on whole taken for the word of every node (`State::history_told`).
#[test]
fn what_went_on_whole_leaves_no_hole_in_the_history_of_every_node() {
    use LostBefore::{Nothing, OfAny, OfResponder};
    type Part = &'static [(u8, LostBefore)];
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    let of = |node: u8, v: u8| {
        let mut sample = stamped(v);
        if let InboundReplyBody::Put { timestamp, .. } = &mut sample.body {
            *timestamp = Some(TimestampHint::new(u64::from(v) << 32, &[node]).unwrap());
        }
        sample
    };
    let (own, other) = (0x02, 0x03);
    // What each answer brings of the node heard, with the first of which or the second it is heard whole,
    // what the other's loses in the first, none for all of it in each, and how many are counted and asked.
    type Cell = (
        &'static str,
        [Part; 2],
        usize,
        Option<LostBefore>,
        (u64, usize),
    );
    let cells: [Cell; 4] = [
        (
            "whole",
            [&[(1, Nothing), (2, Nothing)], &[]],
            0,
            Some(OfResponder),
            (0, 2),
        ),
        (
            "CONTROL: of nobody named",
            [&[(1, Nothing), (2, Nothing)], &[]],
            0,
            Some(OfAny),
            (1, 3),
        ),
        (
            "CONTROL: past a hole",
            [&[(1, Nothing), (3, OfResponder)], &[(5, Nothing)]],
            1,
            Some(OfResponder),
            (1, 3),
        ),
        (
            "CONTROL: all of the other's",
            [&[(1, Nothing), (2, Nothing)], &[]],
            0,
            None,
            (1, 1 + BARREN),
        ),
    ];
    for (name, brings, heard_at, lost, expected) in cells {
        counting_in(1024 * 1024, &options, |script, delivered, losses| {
            script.tells_room.store(true, Ordering::SeqCst);
            for get in 0..expected.1 {
                for &(v, after) in brings.get(get).copied().unwrap_or_default() {
                    script.reply_past(get, &of(own, v), after);
                }
                if get == heard_at {
                    let node = SessionZid::new(&[own]).unwrap();
                    script.answered.lock().unwrap().push(node);
                    tell_room(script, false);
                    let went: Vec<u8> = brings.concat().iter().map(|&(v, _)| v).collect();
                    assert_eq!(*delivered.lock().unwrap(), went, "{name}");
                }
                // The other's answer loses one the next brings.
                if let Some(lost) = lost {
                    script.reply_past(get, &of(other, 11), Nothing);
                    if get != 0 {
                        script.reply_past(get, &of(other, 12), Nothing);
                    }
                    let after = if get == 0 { lost } else { Nothing };
                    script.reply_past(get, &of(other, 13), after);
                }
                let end = if lost.is_some() {
                    GetOutcome::HOLED_EARLIER
                } else {
                    GetOutcome::HOLED
                };
                script.calling(get, 0).note_end(end);
                script.end_leg(get, 0);
            }
            let came = (losses.load(Ordering::SeqCst), script.get_count());
            assert_eq!(came, expected, "{name}");
        });
    }
}

/// Two histories out at once, whose answers come among each other: together whole they count nothing, and
/// what neither brought is one.
#[test]
fn two_histories_at_once_count_one_for_what_neither_brought() {
    type Part = &'static [(u8, bool)];
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    let cells: [(&str, Part, Part, u64); 3] = [
        (
            "whole in parts",
            &[(1, false), (3, true)],
            &[(1, false), (2, false), (3, false)],
            0,
        ),
        (
            "one lost by both",
            &[(1, false), (3, true)],
            &[(1, false), (3, true)],
            1,
        ),
        (
            "the first lost by both",
            &[(2, true), (3, false)],
            &[(2, true), (3, false)],
            1,
        ),
    ];
    for (name, first, second, short) in cells {
        counting_in(1024 * 1024, &options, |script, delivered, losses| {
            for now in (100..60_000).step_by(100) {
                if script.get_count() < 2 {
                    silence_comes(script, now);
                }
            }
            assert_eq!(script.gets_out().count(), 2, "CONTROL: {name}: two are out");
            for at in 0..first.len().max(second.len()) {
                for (get, of) in [(0, first), (1, second)] {
                    if let Some(&(v, after)) = of.get(at) {
                        script.reply_after(get, &stamped(v), after);
                    }
                }
            }
            let mut asked = 0;
            while script.get_count() > asked {
                assert!(asked < 12, "{name}: it is asked for with no end");
                if asked >= 2 {
                    for &(v, after) in second {
                        script.reply_after(asked, &stamped(v), after);
                    }
                }
                script.calling(asked, 0).note_end(GetOutcome::HOLED_EARLIER);
                script.end_leg(asked, 0);
                asked += 1;
            }
            let mut all: Vec<u8> = first.iter().chain(second).map(|&(v, _)| v).collect();
            all.sort_unstable();
            all.dedup();
            assert_eq!(*delivered.lock().unwrap(), all, "{name}");
            assert_eq!(losses.load(Ordering::SeqCst), short, "{name}");
        });
    }
}

/// Where a subscriber is behind its publisher, the samples put behind the first of an answer fill the
/// hold-back and are in the cache's next. What went for the room is asked for from there on, and each sample is
/// handed on once and in its order, no one of them brought over the link more than twice: live, and by one
/// answer. Turned red by a get that asks for what went on before, or by an answer let go of for a live
/// sample it brings again (`SourceState::reaches`).
#[test]
fn the_rest_of_a_history_is_asked_for_from_where_it_went_on() {
    const PUT: u8 = 200;
    let stamp = |v: u8| Some(TimestampHint::new(u64::from(v) << 32, &[0x02]).unwrap());
    let live_of = |v: u8| {
        let mut live = Sample::new_put("demo/data", vec![v]);
        live.timestamp = stamp(v);
        live
    };
    let kept_of = |v: u8| {
        let mut kept = reply(0, v);
        if let InboundReplyBody::Put {
            source_info,
            timestamp,
            ..
        } = &mut kept.body
        {
            (*source_info, *timestamp) = (None, stamp(v));
        }
        kept
    };
    let (given, losses) = (AtomicU64::new(0), AtomicU64::new(0));
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let mut words = Vec::new();
    let script = Script::new(1);
    let lent = lent_core_over(
        &mut core,
        &mut words,
        bytes_of_records(16, &live_of(0).record()),
        crate::advanced_cache::Overflow::EvictOldest,
        &given,
    );
    // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after both.
    let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
    let (subscriber, delivered) = asking_history_in(&script, lent);
    let mut brought = [0u8; PUT as usize + 1];
    let (mut put, mut get) = (40, 0);
    while get < script.get_count() {
        assert!(get < 20, "asked without end");
        let since = {
            let gets = script.gets.lock().unwrap();
            wz_session_core::selector_params::param_value(&gets[get].parameters, "_since")
                .map_or(0, |since| since.parse::<u64>().expect("a time"))
        };
        // What the cache held as it was asked: nothing, where the one before brought all.
        let kept = put;
        let first = (1..=kept).find(|&v| u64::from(v) << 32 >= since);
        if let Some(first) = first {
            script.reply(get, 0, &kept_of(first));
            brought[usize::from(first)] += 1;
        }
        for v in put + 1..=PUT.min(put + 32) {
            script.callback(0)(&live_of(v).record());
            brought[usize::from(v)] += 1;
            put = v;
        }
        for v in (1..=kept).filter(|&v| Some(v) > first && u64::from(v) << 32 >= since) {
            script.reply(get, 0, &kept_of(v));
            brought[usize::from(v)] += 1;
        }
        script.answer_leg(get, 0);
        get += 1;
    }
    assert_eq!(put, PUT, "CONTROL: put while a history was out");
    let all: Vec<u8> = (1..=PUT).collect();
    assert_eq!(*delivered.lock().unwrap(), all);
    assert_eq!(losses.load(Ordering::SeqCst), 0);
    let more: Vec<usize> = (0..brought.len()).filter(|&v| brought[v] > 2).collect();
    assert_eq!(
        more,
        [] as [usize; 0],
        "brought more than twice in {get} gets"
    );
    drop(subscriber);
    drop(script);
}

/// The history of a publisher whose live samples come behind the first of its answer and before the rest,
/// is handed on whole and before them though they fill the hold-back and take many seconds, however long
/// each does: one that went for the room comes with what is asked for after.
/// Turned red by a wait that ends before its get does (`SourceState::waits`).
#[test]
fn a_history_behind_live_samples_that_fill_the_hold_back_is_heard_first() {
    const ROOM: usize = 4;
    // The live ones come within the get's own time.
    let cells = [(11, 400), (23, 1_200)].map(|live| [true, false].map(|numbered| (numbered, live)));
    for (numbered, (from, apart_ms)) in cells.into_iter().flatten() {
        let stamp = |v: u8| Some(TimestampHint::new(u64::from(v), &[0x02]).unwrap());
        let live_of = |v: u8| {
            let mut live = sample(u32::from(v), v);
            live.timestamp = stamp(v);
            if !numbered {
                live.source_info = None;
            }
            live
        };
        let kept_of = |v: u8| {
            let mut kept = reply(u32::from(v), v);
            if let InboundReplyBody::Put {
                source_info,
                timestamp,
                ..
            } = &mut kept.body
            {
                *timestamp = stamp(v);
                if !numbered {
                    *source_info = None;
                }
            }
            kept
        };
        let (given, losses) = (AtomicU64::new(0), AtomicU64::new(0));
        let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
        let mut words = Vec::new();
        let script = Script::new(1);
        let lent = lent_core_over(
            &mut core,
            &mut words,
            bytes_of_records(ROOM, &live_of(0).record()),
            crate::advanced_cache::Overflow::EvictOldest,
            &given,
        );
        // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after both.
        let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
        script.time_comes(5_000);
        let (subscriber, delivered) = asking_history_in(&script, lent);
        script.reply(0, 0, &kept_of(1));
        for v in from..=30 {
            script.time_comes(5_000 + apart_ms * (u64::from(v - from) + 1));
            script.callback(0)(&live_of(v).record());
        }
        assert!(delivered.lock().unwrap().len() <= 1, "held for the history");
        let mut get = 0;
        while get < script.get_count() && get < 20 {
            for v in 1 + u8::from(get == 0)..=30 {
                script.reply(get, 0, &kept_of(v));
            }
            script.answer_leg(get, 0);
            get += 1;
        }
        let all: Vec<u8> = (1..=30).collect();
        let of = format!("numbered {numbered}, {apart_ms} ms apart");
        assert_eq!(*delivered.lock().unwrap(), all, "{of}");
        assert_eq!(losses.load(Ordering::SeqCst), 0, "{of}");
        drop(subscriber);
        drop(script);
    }
}

/// What a full hold-back let go of a publisher's samples of no number is asked of its node's caches of
/// such samples again and again, each get asked at the end of the one before, and handed on as the
/// samples come; one of a node that answers no more, by its time or by its link, hands on what is held
/// and counts what did not come. Turned red by a history not asked for again, by one asked of every
/// node or of none after the first, or by samples held for good.
#[test]
fn a_history_longer_than_the_hold_back_is_asked_for_again_until_it_is_in() {
    let of = |v: u8| {
        let mut sample = Sample::new_put("demo/data", vec![v]);
        sample.timestamp = Some(TimestampHint::new(u64::from(v), &[0x02]).unwrap());
        sample
    };
    let brought = |v: u8| {
        let mut reply = reply(0, v);
        if let InboundReplyBody::Put {
            source_info,
            timestamp,
            ..
        } = &mut reply.body
        {
            *source_info = None;
            *timestamp = Some(TimestampHint::new(u64::from(v), &[0x02]).unwrap());
        }
        reply
    };
    type Ends = fn(&Script, usize);
    let ends: [(&str, usize, Ends); 3] = [
        ("answered", usize::MAX, |script, get| {
            script.answer_leg(get, 0)
        }),
        ("out of time", 1, |script, get| script.time_out_leg(get, 0)),
        ("cut", 1, |script, get| script.cut_leg(get, 0)),
    ];
    for (named, answered, end) in ends {
        let (given, losses) = (AtomicU64::new(0), AtomicU64::new(0));
        let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
        let mut words = Vec::new();
        let script = Script::new(1);
        let lent = lent_core_over(
            &mut core,
            &mut words,
            bytes_of_records(4, &of(0).record()),
            crate::advanced_cache::Overflow::EvictOldest,
            &given,
        );
        // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after both.
        let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
        let (subscriber, delivered) = asking_history_in(&script, lent);
        let mut live = script.callback(0);
        script.reply(0, 0, &brought(1));
        for v in 11..=20 {
            live(&of(v).record());
        }
        // Each get that is asked, until none is.
        let mut get = 0;
        while get < script.get_count() {
            assert!(get < 20, "{named}: asked without end");
            let whole = get < answered;
            if whole {
                for v in 1 + u8::from(get == 0)..=20 {
                    script.reply(get, 0, &brought(v));
                }
                script.answer_leg(get, 0);
            } else {
                end(&script, get);
            }
            get += 1;
        }
        if named == "cut" {
            // Held for the next node for as long as the get would have waited.
            assert_ne!(delivered.lock().unwrap().last(), Some(&20), "{named}");
            script.time_comes(get_timeout());
            tell_room(&script, false);
        }
        let mut hex = String::new();
        crate::advanced_ke::write_recovery_get_ke(
            &mut hex,
            AdvancedContract::default(),
            "demo/data",
            &[0x02],
            None,
        );
        let keys = keys_asked(&script);
        assert!(keys.len() > 1, "{named}: {keys:?}");
        assert!(keys[1..].iter().all(|key| *key == hex), "{named}: {keys:?}");
        let heard = delivered.lock().unwrap().clone();
        assert_eq!(heard.last(), Some(&20), "{named}: the last is held");
        assert!(heard.is_sorted_by(|one, next| one < next), "{named}");
        let lost = losses.load(Ordering::SeqCst);
        assert_eq!(heard.len() as u64 + lost, 20, "{named}: {heard:?}");
        assert_eq!(lost == 0, answered == usize::MAX, "{named}: {lost}");
        live(&of(21).record());
        assert_eq!(delivered.lock().unwrap().last(), Some(&21), "{named}");
        drop(live);
        drop(subscriber);
        drop(script);
        assert_eq!(given.load(Ordering::SeqCst), 1, "the core goes back once");
    }
}

/// A hole met while no listener stands is counted lost until the first listener declared after is told
/// it, from inside its declaration, once a publisher however many its holes; the next listener is told
/// none of it, and a hole a listener is told is not counted. Turned red by a hole that goes with
/// neither, or with both.
#[test]
fn a_hole_no_listener_stood_for_is_counted_and_told_to_the_next() {
    let (given, losses) = (AtomicU64::new(0), AtomicU64::new(0));
    let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
    let mut words = Vec::new();
    let script = Script::new(1);
    let lent = lent_core_over(
        &mut core,
        &mut words,
        hold_back_bytes(4, 10).expect("a span of room"),
        crate::advanced_cache::Overflow::EvictOldest,
        &given,
    );
    // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after both.
    let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
    let mut place = core::mem::MaybeUninit::uninit();
    let _ = EngineSubscriber::declare_in(
        &mut place,
        &engine(&script),
        "demo/data",
        &AdvancedSubscriberOptions::new(),
        &Literal,
        Callbacks {
            on_sample: OnSample::boxed(Box::new(|_| {})),
            scope: None,
        },
        lent,
    )
    .expect("the subscriber declares in the lent core");
    // SAFETY: the declaration wrote the subscriber in `place`, which is read out of it once.
    let subscriber = unsafe { place.assume_init_read() };
    let mut live = script.callback(0);
    for sn in [0, 3, 4, 6] {
        live(&sample(sn, 0).record());
    }
    assert_eq!(losses.load(Ordering::SeqCst), 3, "sn 1, 2 and 5");
    let told: Arc<Mutex<Vec<(u8, u32)>>> = Arc::default();
    let listen = |name| {
        let told = Arc::clone(&told);
        subscriber.sample_miss_listener(move |miss| told.lock().unwrap().push((name, miss.nb())))
    };
    let first = listen(1);
    assert_eq!(*told.lock().unwrap(), [(1, 3)], "before the door answers");
    assert_eq!(losses.load(Ordering::SeqCst), 0, "each was told");
    let second = listen(2);
    live(&sample(8, 0).record());
    assert_eq!(*told.lock().unwrap(), [(1, 3), (1, 1), (2, 1)]);
    drop((first, second));
    for sn in [10, 12] {
        live(&sample(sn, 0).record());
    }
    assert_eq!(losses.load(Ordering::SeqCst), 2, "sn 9 and 11, and not 7");
    drop(listen(3));
    assert_eq!(told.lock().unwrap().last(), Some(&(3, 2)));
    assert_eq!(losses.load(Ordering::SeqCst), 0);
    drop(live);
    drop(subscriber);
    drop(script);
    assert_eq!(given.load(Ordering::SeqCst), 1, "the core goes back once");
}

/// A listener whose subscriber went first retracts nothing: the subscriber's undeclare let go of
/// its closure, and the listener's own undeclare after it finds nothing and holds nothing. Turned
/// red by a teardown that leaves the listener's closure standing.
#[test]
fn a_listener_retracted_after_its_subscriber_retracts_nothing() {
    let script = Script::new(1);
    let subscriber = EngineSubscriber::declare(
        &engine(&script),
        "demo/data",
        AdvancedSubscriberOptions::new(),
        |_| {},
    )
    .expect("the subscriber declares");
    let held = Arc::new(());
    let in_closure = Arc::clone(&held);
    let listener = subscriber.sample_miss_listener(move |_| {
        let _ = &in_closure;
    });
    assert_eq!(
        Arc::strong_count(&held),
        2,
        "the listener holds its closure"
    );
    drop(subscriber);
    assert_eq!(Arc::strong_count(&held), 1, "the subscriber let go of it");
    listener.undeclare();
    assert_eq!(Arc::strong_count(&held), 1);
}

/// A subscriber holds as many listeners as its bound, each told every hole, and refuses one past
/// it, whose closure is let go of at once and never called; a second subscriber's listeners are
/// told its own holes alone. Turned red by a bound counted across subscribers, or a hole told to
/// another subscriber's listeners.
#[test]
fn a_subscriber_tells_its_own_listeners_up_to_its_bound() {
    let script = Script::new(1);
    let declare = || {
        EngineSubscriber::declare(
            &engine(&script),
            "demo/data",
            AdvancedSubscriberOptions::new(),
            |_| {},
        )
        .expect("the subscriber declares")
    };
    let (first, second) = (declare(), declare());
    let told = Arc::new(Mutex::new(Vec::new()));
    let listeners: Vec<_> = (0..wz_session_core::caps::MAX_SAMPLE_MISS_LISTENERS)
        .map(|n| {
            let told = Arc::clone(&told);
            first.sample_miss_listener(move |miss| told.lock().unwrap().push((n, miss.nb())))
        })
        .collect();
    let held = Arc::new(());
    let in_closure = Arc::clone(&held);
    let refused = first.sample_miss_listener(move |_| {
        let _ = &in_closure;
        panic!("a listener past the bound is never called");
    });
    assert_eq!(Arc::strong_count(&held), 1, "its closure let go of at once");
    let other = Arc::new(Mutex::new(Vec::new()));
    let o = Arc::clone(&other);
    let _second_listener =
        second.sample_miss_listener(move |miss| o.lock().unwrap().push(miss.nb()));
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    live(&sample(3, 13).record());
    let expected: Vec<(usize, u32)> = (0..wz_session_core::caps::MAX_SAMPLE_MISS_LISTENERS)
        .map(|n| (n, 2))
        .collect();
    assert_eq!(
        *told.lock().unwrap(),
        expected,
        "each told once, in the order declared"
    );
    assert!(
        other.lock().unwrap().is_empty(),
        "the other subscriber was told nothing"
    );
    drop(live);
    drop(refused);
    drop(listeners);
}

/// A subscriber run in the background is the engine's alone: its handle let go of holds nothing of
/// its part, which stands while its rows do and is freed once, as the engine lets its column go
/// with them. Turned red by a background that frees the part with the handle, or a part the
/// engine's let-go frees twice or never.
#[test]
fn a_background_subscriber_is_freed_once_with_its_engine() {
    let script = Script::new(1);
    let held = Arc::new(());
    let in_callback = Arc::clone(&held);
    let subscriber = EngineSubscriber::declare(
        &engine(&script),
        "demo/data",
        AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new()),
        move |_| assert!(Arc::strong_count(&in_callback) > 1),
    )
    .expect("the subscriber declares");
    subscriber.background();
    assert_eq!(
        Arc::strong_count(&held),
        2,
        "the part, its callback with it, stands past its handle"
    );
    let mut live = script.callback(0);
    live(&sample(0, 10).record());
    drop(live);
    drop(script);
    assert_eq!(
        Arc::strong_count(&held),
        1,
        "the engine's let-go of its column freed the part, once"
    );
}

/// An advanced subscriber's undeclaration answers the first of its subscriptions' undeclarations
/// that did not end its entity, and `Retracted` where each did, as zenoh-pico's sets its answer
/// only while it is still `Z_OK`. Turned red by an answer the last undeclaration decides
/// (`Retraction::Retracted => next` in `first_not_ended` taken for every answer).
#[test]
fn an_undeclaration_answers_the_first_subscription_not_ended() {
    use wz_capi_port::Retraction::{Closed, Retracted, Unknown};
    assert_eq!(super::first_not_ended(Retracted, Retracted), Retracted);
    assert_eq!(super::first_not_ended(Retracted, Closed), Closed);
    assert_eq!(super::first_not_ended(Closed, Unknown), Closed);
    assert_eq!(super::first_not_ended(Unknown, Retracted), Unknown);
}

/// A row of a subscriber's table of sources zeroed whole runs no job, and hands back the job it ran
/// when it runs another or is taken, the job of id zero as any other. Turned red by a row that
/// reads zero as a job (`(inverted != 0)` in `SourceJob::job` dropped) or keeps its id as given.
#[test]
fn a_source_row_zeroed_runs_no_job_and_hands_back_the_one_it_ran() {
    let row = super::SourceJob {
        tag: AtomicU64::new(0),
        id: AtomicU64::new(0),
    };
    assert_eq!(row.take(), None, "a zeroed row runs no job");
    assert_eq!(row.run(7, 0), None, "a first job replaces none");
    assert_eq!(row.tag.load(Ordering::Relaxed), 7);
    assert_eq!(row.run(8, 5), Some(0), "the job of id zero is a job");
    assert_eq!(row.tag.load(Ordering::Relaxed), 8);
    assert_eq!(row.take(), Some(5));
    assert_eq!(row.take(), None, "a taken row runs none");
}

/// Sample `sn` of the publisher `(0x02, 7)`, put at the second `secs` of its clock.
fn put_at(sn: u32, secs: u64, v: u8) -> Sample {
    let mut sample = sample(sn, v);
    sample.timestamp = TimestampHint::new(secs << 32, &[0x02u8]);
    sample
}

/// The reply that carries [`put_at`]'s sample.
fn reply_at(sn: u32, secs: u64, v: u8) -> InboundReply {
    let mut answered = reply(sn, v);
    if let InboundReplyBody::Put { timestamp, .. } = &mut answered.body {
        *timestamp = TimestampHint::new(secs << 32, &[0x02u8]);
    }
    answered
}

/// A publisher that started again under its session's fixed id is heard on an engine: its
/// history as its token comes anew, with no live sample, and its live samples once the one held
/// back of its life before went on, its hole told. Turned red by a reply or a live sample whose
/// walk admits it once, to a source that still holds samples back (`step_of`).
#[test]
fn a_restarted_publisher_is_heard_on_an_engine() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new())
        .with_history(HistoryConfig::new().detect_late_publishers());
    let (_subscriber, delivered, misses) = recording(&script, options);
    script.end_leg(0, 0);
    let mut live = script.callback(0);
    live(&put_at(0, 100, 1).record());
    live(&put_at(1, 101, 2).record());
    let mut token = script.token_callback(0);
    token(LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
        token_id: 2,
    });
    assert_eq!(script.get_count(), 2, "the token asks the history");
    script.reply(1, 0, &reply_at(0, 200, 3));
    script.reply(1, 0, &reply_at(1, 201, 4));
    script.end_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [1, 2, 3, 4]);

    live(&put_at(3, 203, 5).record());
    assert_eq!(script.get_count(), 3, "the hole is asked for");
    live(&put_at(0, 300, 6).record());
    assert_eq!(*delivered.lock().unwrap(), [1, 2, 3, 4, 5]);
    assert_eq!(*misses.lock().unwrap(), [1]);
    script.end_leg(2, 0);
    live(&put_at(1, 301, 7).record());
    assert_eq!(*delivered.lock().unwrap(), [1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(*misses.lock().unwrap(), [1]);
}

/// What is live of a publisher that started again, and passed the numbers of its life before unheard, is
/// held for its history, which begins that life: all of it goes on in order, once, with no hole told. Of
/// the same publisher, the CONTROL, what its history repeats goes on no more. Turned red by what is held
/// taken for the life before's by a sample put before it (`Life::Over` in `State::admit`), or by the next
/// number handed on while that history is out (`asked` there).
#[test]
fn a_restarted_publishers_history_goes_before_what_is_held_for_it() {
    let lives = [(200, &[1, 2, 3, 4, 5, 6][..]), (100, &[1, 2, 5, 6])];
    // What is live first: past the next number of the life before, or that number itself.
    let cells = lives
        .into_iter()
        .flat_map(|life| [(life, 3, 6), (life, 2, 5)]);
    for ((secs, expected), live_sn, live_v) in cells {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = told_of_room(&script);
        script.end_leg(0, 0);
        let mut live = script.callback(0);
        live(&put_at(0, 100, 1).record());
        live(&put_at(1, 101, 2).record());
        script.token_callback(0)(LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: &format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
            token_id: 2,
        });
        live(&put_at(live_sn, secs + u64::from(live_sn), live_v).record());
        assert_eq!(*delivered.lock().unwrap(), [1, 2], "held for the history");
        let whole = [(0, 3), (1, 4), (2, 5), (3, 6)];
        for (sn, v) in whole {
            script.reply(1, 0, &reply_at(sn, secs + u64::from(sn), v));
        }
        for get in 1..script.get_count() {
            script.answer_leg(get, 0);
        }
        assert_eq!(
            *delivered.lock().unwrap(),
            expected,
            "from {secs}, {live_sn} live"
        );
        assert!(misses.lock().unwrap().is_empty());
    }
}

/// The history of each new link a subscriber's live samples come over: a link that comes up has that of
/// its node asked of it alone, and its live samples are held until that is in.
#[cfg(feature = "link-history-gate")]
mod link_gates {
    use super::*;
    use wz_session_core::face::{
        FaceEventKind, FaceLinkRow, FaceLinks, FaceSnapshot, LinkTexts, NumberedRow,
    };

    /// The node whose identity is the one byte `byte`.
    fn node(byte: u8) -> SessionZid {
        SessionZid::new(&[byte]).unwrap()
    }

    impl Script {
        /// Tell the watch of the faces that the face of `node` came up or went, a group's member's
        /// where `multicast`, by the one row of a face with no link.
        fn face(&self, kind: FaceEventKind, node: SessionZid, multicast: bool) {
            self.row(kind, Self::row_of(node, multicast));
        }

        /// The one row of the face of `node`.
        fn row_of(node: SessionZid, multicast: bool) -> FaceLinkRow {
            FaceLinkRow::of_face_alone(&FaceSnapshot {
                zid: node.to_padded(),
                whatami: 1,
                is_qos: false,
                is_multicast: multicast,
                is_shm: false,
                links: FaceLinks::new(),
                closed_whole: false,
            })
        }

        /// Tell the watch of the faces `row`, of a face that came up or went.
        fn row(&self, kind: FaceEventKind, row: FaceLinkRow) {
            let sink = self.faces.lock().unwrap().clone();
            let told = NumberedRow {
                at: 0,
                row,
                texts: LinkTexts::none(),
            };
            sink.expect("the faces are watched").tell(kind, &told);
        }

        /// What get `get` was addressed to, zero-padded as `peer_target::names_node` compares a
        /// target with a link's node, and where it was asked.
        fn addressed(&self, get: usize) -> (Option<[u8; 16]>, Locality) {
            let (target, locality) = self.gets.lock().unwrap()[get].addressed;
            (target.map(|zid| zid.to_padded()), locality)
        }
    }

    /// Hand `sample` to `live` as one that came over the link of `node`.
    fn over(live: &mut SampleFn, sample: &Sample, node: SessionZid) {
        live(&sample.record().stating_link_peer(Some(node)));
    }

    /// A subscriber that asks the history of each new link, on an engine that tells its faces, with
    /// the startup get ended so nothing is held for it.
    fn gating(script: &Arc<Script>) -> Recorded {
        script.tells_faces.store(true, Ordering::SeqCst);
        let options = AdvancedSubscriberOptions::new()
            .with_history(HistoryConfig::new())
            .with_link_history();
        let recorded = recording(script, options);
        assert_eq!(script.get_count(), 1, "the startup get alone");
        assert_eq!(
            script.addressed(0).0,
            None,
            "the startup get asks every node"
        );
        script.end_leg(0, 0);
        recorded
    }

    /// A sample ordered by its time, at the second `secs` of the clock of the node of the byte `by`.
    fn timed(by: u8, secs: u64, v: u8) -> Sample {
        let mut sample = Sample::new_put("demo/data", vec![v]);
        sample.timestamp = TimestampHint::new(secs << 32, &[by]);
        sample
    }

    /// The reply that carries [`timed`]'s sample.
    fn timed_reply(by: u8, secs: u64, v: u8) -> InboundReply {
        let mut answered = reply(0, v);
        if let InboundReplyBody::Put {
            timestamp,
            source_info,
            ..
        } = &mut answered.body
        {
            (*timestamp, *source_info) = (TimestampHint::new(secs << 32, &[by]), None);
        }
        answered
    }

    /// Turned red by a live sample of a new link that goes on, or is let go of, while its node's
    /// history is out (`links::reads`), or by a link's get asked of every node.
    #[test]
    fn a_link_that_comes_up_holds_its_live_samples_until_its_nodes_history_is_in() {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = gating(&script);
        assert!(script.events().contains(&"watch faces".to_owned()));

        script.face(FaceEventKind::Up, node(0x0B), false);
        assert_eq!(script.get_count(), 2, "the link's history get");
        assert_eq!(script.gets.lock().unwrap()[1].keyexpr, "demo/data/@adv/**");
        assert_eq!(
            script.addressed(1),
            (Some(node(0x0B).to_padded()), Locality::Remote)
        );

        let mut live = script.callback(0);
        over(&mut live, &sample(5, 15), node(0x0B));
        script.reply(1, 0, &reply(4, 14));
        assert!(
            delivered.lock().unwrap().is_empty(),
            "held while the history is out"
        );
        script.answer_leg(1, 0);
        assert_eq!(*delivered.lock().unwrap(), [14, 15]);
        over(&mut live, &sample(6, 16), node(0x0B));
        assert_eq!(*delivered.lock().unwrap(), [14, 15, 16]);
        assert!(misses.lock().unwrap().is_empty(), "nothing was lost");
    }

    /// A publisher heard before its link went is heard on from where it was: what it put while no
    /// link stood is in the history, which goes before what is live over the new link, with no hole
    /// told. Turned red by a live sample past a hole that goes on over a link whose history is out
    /// (`over_new_link` in `State::admit`).
    #[test]
    fn a_link_that_comes_again_brings_what_was_put_between_before_what_is_live() {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = gating(&script);
        let mut live = script.callback(0);
        // The publisher lies behind the node the link reaches.
        script.face(FaceEventKind::Up, node(0x0B), false);
        script.answer_leg(1, 0);
        over(&mut live, &sample(3, 13), node(0x0B));
        script.face(FaceEventKind::Down, node(0x0B), false);
        script.face(FaceEventKind::Up, node(0x0B), false);
        over(&mut live, &sample(5, 15), node(0x0B));
        assert_eq!(*delivered.lock().unwrap(), [13]);
        for (sn, v) in [(3, 13), (4, 14), (5, 15)] {
            script.reply(2, 0, &reply(sn, v));
        }
        script.answer_leg(2, 0);
        over(&mut live, &sample(6, 16), node(0x0B));
        assert_eq!(*delivered.lock().unwrap(), [13, 14, 15, 16]);
        assert!(misses.lock().unwrap().is_empty(), "nothing was lost");
    }

    /// What several publishers of one node put, ordered by time alone, is handed on in its order,
    /// each once, though their caches answer one after another. One get cut while a link reaches the
    /// node still is asked once more. Turned red by an answer of a link's get handed on as it comes,
    /// or a cut one taken for whole (`links::reads`).
    #[test]
    fn the_history_of_several_publishers_of_a_new_links_node_is_whole_and_in_order() {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = gating(&script);
        script.face(FaceEventKind::Up, node(0x0B), false);
        let mut live = script.callback(0);
        over(&mut live, &timed(0x0B, 50, 5), node(0x0B));
        for (secs, v) in [(10, 1), (30, 3)] {
            script.reply(1, 0, &timed_reply(0x0B, secs, v));
        }
        script.cut_leg(1, 0);
        assert_eq!(script.get_count(), 3, "asked once more");
        assert_eq!(script.addressed(2).0, Some(node(0x0B).to_padded()));
        assert!(delivered.lock().unwrap().is_empty());
        for (secs, v) in [(10, 1), (30, 3), (20, 2), (40, 4)] {
            script.reply(2, 0, &timed_reply(0x0B, secs, v));
        }
        script.answer_leg(2, 0);
        assert_eq!(*delivered.lock().unwrap(), [1, 2, 3, 4, 5]);
        assert!(misses.lock().unwrap().is_empty());
        assert_eq!(script.get_count(), 3);
    }

    /// Where no link reaches the node any more, what a cut history brought waits for the next that
    /// comes. Turned red by a cut that waits for none (`links::await_link`), or a link whose history
    /// ends no wait (`State::node_asked_by_link`).
    #[test]
    fn a_history_cut_with_its_nodes_last_link_waits_for_the_next() {
        let script = Script::new(1);
        script.tells_room.store(true, Ordering::SeqCst);
        let (_subscriber, delivered, _misses) = gating(&script);
        script.face(FaceEventKind::Up, node(0x0B), false);
        for (secs, v) in [(10, 1), (30, 3)] {
            script.reply(1, 0, &timed_reply(0x0B, secs, v));
        }
        script.behind.lock().unwrap().push(node(0x0B));
        script.face(FaceEventKind::Down, node(0x0B), false);
        script.cut_leg(1, 0);
        assert!(delivered.lock().unwrap().is_empty());
        script.behind.lock().unwrap().clear();
        let from = script.get_count();
        script.face(FaceEventKind::Up, node(0x0B), false);
        assert_eq!(script.get_count(), from + 1);
        for (secs, v) in [(10, 1), (30, 3), (20, 2), (40, 4)] {
            script.reply(from, 0, &timed_reply(0x0B, secs, v));
        }
        script.answer_leg(from, 0);
        assert_eq!(*delivered.lock().unwrap(), [1, 2, 3, 4]);
    }

    /// A new link's history whose answer may have a hole is asked of its node again, before what is live
    /// over it: a whole answer ends it with nothing lost, and the last in turn that brings nothing new gives it up,
    /// counted once. Turned red by such an answer taken for a whole one, asked again of every node, asked
    /// for on and on, or given up with nobody told (`links::ask_holed`, `State::asks_link_holed`).
    #[test]
    fn a_new_links_history_with_a_hole_is_asked_of_its_node_again() {
        for whole in [true, false] {
            let losses = AtomicU64::new(0);
            let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
            let mut words = Vec::new();
            let given = AtomicU64::new(0);
            let script = Script::new(1);
            script.tells_faces.store(true, Ordering::SeqCst);
            script.tells_room.store(true, Ordering::SeqCst);
            let lent = lent_core_over(
                &mut core,
                &mut words,
                bytes_of_records(16, &sample(0, 0).record()),
                crate::advanced_cache::Overflow::EvictOldest,
                &given,
            );
            // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after both.
            let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
            let options = AdvancedSubscriberOptions::new()
                .with_history(HistoryConfig::new())
                .with_link_history();
            let (subscriber, delivered) = asking_in(&script, lent, &options);
            script.answer_leg(0, 0);
            script.face(FaceEventKind::Up, node(0x0B), false);
            over(&mut script.callback(0), &timed(0x0B, 50, 5), node(0x0B));
            let barren = [&[1, 4][..], &[4], &[1]].into_iter().cycle().take(BARREN);
            let answers: Vec<&[u8]> = if whole {
                vec![&[], &[1, 4], &[1, 2, 3, 4]]
            } else {
                [&[][..], &[1, 4]].into_iter().chain(barren).collect()
            };
            for (at, &values) in answers.iter().enumerate() {
                let get = at + 1;
                assert_eq!(script.get_count(), get + 1);
                assert_eq!(script.addressed(get).0, Some(node(0x0B).to_padded()));
                assert!(delivered.lock().unwrap().is_empty(), "held, get {get}");
                for &v in values {
                    script.reply(get, 0, &timed_reply(0x0B, 10 * u64::from(v), v));
                }
                if whole && at == 2 {
                    script.answer_leg(get, 0);
                } else {
                    script.hole_leg(get, 0);
                }
                if at == 0 {
                    // Asked again though nothing came, and again only for what the next brings.
                    assert_eq!(losses.load(Ordering::SeqCst), 0);
                }
            }
            assert_eq!(script.get_count(), 1 + answers.len(), "and no more");
            let on: &[u8] = if whole { &[1, 2, 3, 4, 5] } else { &[1, 4, 5] };
            assert_eq!(*delivered.lock().unwrap(), on);
            assert_eq!(losses.load(Ordering::SeqCst), u64::from(!whole));
            drop(subscriber);
            drop(script);
        }
    }

    /// A new link's history the link went amid is counted as one that came short once no node came in the
    /// time its get would have waited on its last answer, what it brought of a publisher that numbers its
    /// samples handed on before. The CONTROL is the count a millisecond before. Turned red by a link's own
    /// history cut from its node that is counted by none (`State::history_cut`).
    #[test]
    fn a_new_links_history_cut_short_is_counted_once_no_link_came_in_its_time() {
        let losses = AtomicU64::new(0);
        let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
        let mut words = Vec::new();
        let given = AtomicU64::new(0);
        let script = Script::new(1);
        script.tells_faces.store(true, Ordering::SeqCst);
        script.tells_room.store(true, Ordering::SeqCst);
        let lent = lent_core_over(
            &mut core,
            &mut words,
            bytes_of_records(16, &sample(0, 0).record()),
            crate::advanced_cache::Overflow::EvictOldest,
            &given,
        );
        // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after both.
        let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
        let options = AdvancedSubscriberOptions::new()
            .with_history(HistoryConfig::new())
            .with_link_history();
        let (subscriber, delivered) = asking_in(&script, lent, &options);
        script.answer_leg(0, 0);
        script.time_comes(1_000);
        script.face(FaceEventKind::Up, node(0x0B), false);
        script.reply(1, 0, &reply(3, 13));
        script.face(FaceEventKind::Down, node(0x0B), false);
        script.cut_leg(1, 0);
        assert_eq!(script.get_count(), 2, "there is no node to ask");
        assert_eq!(*delivered.lock().unwrap(), [13]);
        let by = 1_000 + get_timeout();
        script.time_comes(by - 1);
        tell_room(&script, false);
        assert_eq!(losses.load(Ordering::SeqCst), 0, "CONTROL: one may come");
        assert_eq!(script.told_by.load(Ordering::SeqCst), by);
        script.time_comes(by);
        tell_room(&script, true);
        assert_eq!(losses.load(Ordering::SeqCst), 1);
        drop(subscriber);
        drop(script);
    }

    /// A link that comes up as the subscriber is declared, between the links it read and its first get,
    /// is asked by that get alone, however late its coming up is told: what is live over it waits for that
    /// history, and no other is asked. One that takes its place is asked as after any departure,
    /// whichever of the two is told first. Turned red by a link the startup get asked that is not known
    /// (`links::every_link_asked`), or by a departure that leaves it known (`links::tell_face`).
    #[test]
    fn a_link_that_comes_up_during_the_declaration_is_asked_once() {
        for up_first in [true, false] {
            let script = Script::new(1);
            script.tells_faces.store(true, Ordering::SeqCst);
            *script.comes_at_watch.lock().unwrap() = Some(node(0x0B));
            let options = AdvancedSubscriberOptions::new()
                .with_history(HistoryConfig::new())
                .with_link_history();
            let (_subscriber, delivered, _misses) = recording(&script, options);
            let mut live = script.callback(0);
            over(&mut live, &sample(5, 15), node(0x0B));
            script.face(FaceEventKind::Up, node(0x0B), false);
            assert!(delivered.lock().unwrap().is_empty());
            script.answer_leg(0, 0);
            assert_eq!(*delivered.lock().unwrap(), [15]);
            assert_eq!(script.get_count(), 1, "the startup get alone");
            // The peer that stands is the new link's from here.
            let mut told = [FaceEventKind::Up, FaceEventKind::Down];
            if !up_first {
                told.reverse();
            }
            for kind in told {
                script.face(kind, node(0x0B), false);
            }
            assert_eq!(
                script.get_count(),
                2,
                "the new link's, Up first: {up_first}"
            );
            assert_eq!(script.addressed(1).0, Some(node(0x0B).to_padded()));
        }
    }

    /// A new link with no room for the request is asked once it has some, as the get that waited for it ends:
    /// what its history holds goes before what is live once it is out. Another link's history meanwhile is
    /// its own. A link that refused the request for more than room is asked no more, and holds nothing live
    /// back. Turned red by a request that is asked over and over where there is no room, one that is given
    /// up, or a gate no answer opens (`links::reads`).
    #[test]
    fn a_new_link_with_no_room_for_the_request_is_asked_once_it_has_some() {
        for (beside, refused) in [(false, false), (true, false), (false, true), (true, true)] {
            let case = format!("beside {beside}, refused {refused}");
            let script = Script::new(1);
            script.tells_room.store(true, Ordering::SeqCst);
            let (_subscriber, delivered, _misses) = gating(&script);
            script.face(FaceEventKind::Up, node(0x0B), false);
            if beside {
                script.face(FaceEventKind::Up, node(0x0C), false);
                assert_eq!(script.addressed(2).0, Some(node(0x0C).to_padded()));
                script.answer_leg(2, 0);
            }
            let from = script.get_count();
            script.leave_unasked(1, 0, if refused { &[] } else { &[0x0B] });
            let mut live = script.callback(0);
            if refused {
                over(&mut live, &sample(5, 15), node(0x0B));
                assert_eq!(*delivered.lock().unwrap(), [15], "{case}");
                tell_room(&script, false);
                assert_eq!(script.get_count(), from, "{case}");
                continue;
            }
            assert_eq!(script.get_count(), from + 1, "{case}");
            assert_eq!(script.addressed(from).0, Some(node(0x0B).to_padded()));
            over(&mut live, &sample(5, 15), node(0x0B));
            script.reply(from, 0, &reply(4, 14));
            assert!(delivered.lock().unwrap().is_empty(), "{case}");
            script.answer_leg(from, 0);
            assert_eq!(*delivered.lock().unwrap(), [14, 15], "{case}");
            tell_room(&script, false);
            assert_eq!(script.get_count(), from + 1, "asked once, {case}");
        }
    }

    /// What is live over a link whose node's history is in does not wait for another link's. Turned
    /// red by a live sample held for any history that is out (`Came::Beside` in `State::admit`).
    #[test]
    fn a_new_links_history_holds_back_no_other_links_samples() {
        let script = Script::new(1);
        let (_subscriber, delivered, _misses) = gating(&script);
        script.face(FaceEventKind::Up, node(0x0C), false);
        script.answer_leg(1, 0);
        script.face(FaceEventKind::Up, node(0x0B), false);
        let mut live = script.callback(0);
        over(&mut live, &timed(0x0C, 50, 5), node(0x0C));
        over(&mut live, &timed(0x0B, 50, 6), node(0x0B));
        assert_eq!(*delivered.lock().unwrap(), [5]);
        script.answer_leg(2, 0);
        assert_eq!(*delivered.lock().unwrap(), [5, 6]);
    }

    /// A link that had no room for its node's history get, and has some as that get ends, asks it again
    /// then, so the history still goes before what is live. Turned red by a history taken for in at that end
    /// (`links::reads`).
    #[test]
    fn a_link_with_no_room_for_its_history_get_asks_it_again() {
        let script = Script::new(1);
        let (_subscriber, delivered, _misses) = gating(&script);
        script.tells_room.store(true, Ordering::SeqCst);
        script.face(FaceEventKind::Up, node(0x0B), false);
        script.leave_unasked(1, 0, &[0x0B]);
        assert_eq!(script.get_count(), 3);
        assert_eq!(
            script.addressed(2),
            (Some(node(0x0B).to_padded()), Locality::Remote)
        );
        let mut live = script.callback(0);
        over(&mut live, &sample(5, 15), node(0x0B));
        assert!(delivered.lock().unwrap().is_empty(), "held");
        script.reply(2, 0, &reply(5, 15));
        script.end_leg(2, 0);
        over(&mut live, &sample(6, 16), node(0x0B));
        assert_eq!(*delivered.lock().unwrap(), [15, 16]);
    }

    /// A live sample held until the one before it is in names the node of its link as it is
    /// handed on, whether that node sent it first or passed it on; the one a cache answered with
    /// names none. Turned red by a record that keeps no peer (`Record::lay`), or reads one as its
    /// source (`Record::view`).
    #[test]
    fn a_sample_held_for_its_turn_names_the_node_of_its_link() {
        let script = Script::new(1);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&seen);
        let _subscriber = EngineSubscriber::declare_with_miss_listener(
            &engine(&script),
            "demo/data",
            AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new()),
            move |s: Delivery<'_>| {
                let peer = s.with_view(|view| view.stated_link_peer());
                into.lock().unwrap().push((first_byte(&s), peer));
            },
            |_| (),
        )
        .expect("the subscriber declares on the scripted engine");
        let (source, passing) = (node(0x02), SessionZid::from([0x0B; 16]));

        let mut live = script.callback(0);
        over(&mut live, &sample(0, 10), source);
        over(&mut live, &sample(2, 12), source);
        over(&mut live, &sample(3, 13), passing);
        assert_eq!(*seen.lock().unwrap(), [(10, Some(source))], "2 and 3 wait");
        script.reply(0, 0, &reply(1, 11));
        script.end_leg(0, 0);
        assert_eq!(
            *seen.lock().unwrap(),
            [
                (10, Some(source)),
                (11, None),
                (12, Some(source)),
                (13, Some(passing))
            ]
        );
    }

    /// A node that went and came again has its history asked over its link, and where its publisher
    /// started again the answer is handed on, though what is live before it goes on from the numbers of
    /// the life before; where it is the same publisher, the CONTROL, nothing is handed on twice.
    /// Turned red by a link that does not say that its node's sources came anew
    /// (`State::node_came_anew`), by a live sample that goes on as the next of the life before, or by an
    /// answer that hands it on as one of that life (`State::admit`).
    #[test]
    fn a_restarted_publishers_history_goes_before_what_is_live_over_its_link() {
        for (secs, expected) in [(200, &[1, 2, 3, 4, 5][..]), (100, &[1, 2, 5])] {
            let script = Script::new(1);
            let (_subscriber, delivered, misses) = gating(&script);
            script.face(FaceEventKind::Up, node(0x02), false);
            script.end_leg(1, 0);
            let mut live = script.callback(0);
            for (sn, v) in [(0, 1), (1, 2)] {
                over(&mut live, &put_at(sn, 100 + u64::from(sn), v), node(0x02));
            }
            script.face(FaceEventKind::Down, node(0x02), false);
            script.face(FaceEventKind::Up, node(0x02), false);
            assert_eq!(script.get_count(), 3);
            over(&mut live, &put_at(2, secs + 2, 5), node(0x02));
            assert_eq!(*delivered.lock().unwrap(), [1, 2]);
            for (sn, v) in [(0, 3), (1, 4)] {
                script.reply(2, 0, &reply_at(sn, secs + u64::from(sn), v));
            }
            script.end_leg(2, 0);
            assert_eq!(*delivered.lock().unwrap(), expected);
            assert!(misses.lock().unwrap().is_empty());
        }
    }

    /// Turned red by a sample of an unknown link that has no history asked for it
    /// (`Admission::Unknown` in `links::reads`).
    #[test]
    fn a_sample_of_a_link_met_before_its_face_asks_its_nodes_history_and_waits_for_it() {
        let script = Script::new(1);
        let (_subscriber, delivered, _misses) = gating(&script);
        let mut live = script.callback(0);
        over(&mut live, &sample(5, 15), node(0x0C));
        assert!(delivered.lock().unwrap().is_empty());
        assert_eq!(script.addressed(1).0, Some(node(0x0C).to_padded()));
        script.face(FaceEventKind::Up, node(0x0C), false);
        assert_eq!(
            script.get_count(),
            2,
            "a node asked already is asked no second get"
        );
        script.end_leg(1, 0);
        over(&mut live, &sample(6, 16), node(0x0C));
        assert_eq!(*delivered.lock().unwrap(), [15, 16]);
    }

    /// Turned red by the links read at the declaration left unknown (`links::meet_links` not
    /// called).
    #[test]
    fn the_links_that_stand_at_the_declaration_are_asked_nothing_more() {
        let script = Script::new(1);
        script.peers.lock().unwrap().push(node(0x0B));
        let (_subscriber, delivered, _misses) = gating(&script);
        let mut live = script.callback(0);
        over(&mut live, &sample(5, 15), node(0x0B));
        assert_eq!(*delivered.lock().unwrap(), [15]);
        assert_eq!(script.get_count(), 1, "the startup get asked their history");
    }

    /// Turned red by a node's row a face's going leaves standing (`forget` not called on
    /// `FaceEventKind::Down`) or by a ticket that opens a later closing.
    #[test]
    fn the_end_of_a_gone_links_get_is_not_that_of_the_link_after_it() {
        let script = Script::new(1);
        let (_subscriber, delivered, _misses) = gating(&script);
        script.face(FaceEventKind::Up, node(0x0B), false);
        script.face(FaceEventKind::Down, node(0x0B), false);
        script.face(FaceEventKind::Up, node(0x0B), false);
        assert_eq!(
            script.get_count(),
            3,
            "each link that comes up asks its history"
        );
        script.end_leg(1, 0);
        let mut live = script.callback(0);
        over(&mut live, &sample(5, 15), node(0x0B));
        assert!(
            delivered.lock().unwrap().is_empty(),
            "the later link's history is out"
        );
        script.end_leg(2, 0);
        over(&mut live, &sample(6, 16), node(0x0B));
        assert_eq!(*delivered.lock().unwrap(), [15, 16]);
    }

    /// Turned red by a get whose time ran out that leaves its link's samples held (`links::reads`).
    #[test]
    fn what_a_new_link_holds_back_goes_on_at_its_gets_timeout() {
        let script = Script::new(1);
        let (_subscriber, delivered, _misses) = gating(&script);
        script.face(FaceEventKind::Up, node(0x0B), false);
        let mut live = script.callback(0);
        script.time_comes(9_999);
        over(&mut live, &sample(5, 15), node(0x0B));
        assert!(delivered.lock().unwrap().is_empty());
        script.time_comes(10_000);
        assert_eq!(
            *delivered.lock().unwrap(),
            [15],
            "the default timeout is ten seconds"
        );
        over(&mut live, &sample(6, 16), node(0x0B));
        assert_eq!(*delivered.lock().unwrap(), [15, 16]);
    }

    /// Turned red by a group's member asked as a link's node (`face.is_multicast` not read in
    /// `links::tell_face`).
    #[test]
    fn a_groups_member_is_asked_nothing_as_it_comes() {
        let script = Script::new(1);
        let (_subscriber, _delivered, _misses) = gating(&script);
        script.face(FaceEventKind::Up, node(0x0D), true);
        assert_eq!(script.get_count(), 1);
    }

    /// A face of two links is told by two rows and is one arrival: its history is asked once, at the
    /// last of them, though a get asked at the first would have ended between the two. Turned red
    /// by a row that is not its face's last read in `links::tell_face`.
    #[test]
    fn a_face_told_by_two_rows_is_met_once() {
        let script = Script::new(1);
        let (_subscriber, _delivered, _misses) = gating(&script);
        let first = FaceLinkRow {
            links: 2,
            ..Script::row_of(node(0x0B), false)
        };
        script.row(FaceEventKind::Up, first);
        assert_eq!(script.get_count(), 1, "the face has another row");
        script.row(FaceEventKind::Up, FaceLinkRow { link: 1, ..first });
        assert_eq!(script.get_count(), 2);
        script.end_leg(1, 0);
        script.row(FaceEventKind::Down, first);
        let mut live = script.callback(0);
        over(&mut live, &sample(5, 15), node(0x0B));
        assert_eq!(script.get_count(), 2, "the face goes with its last row");
        script.row(FaceEventKind::Down, FaceLinkRow { link: 1, ..first });
        over(&mut live, &sample(6, 16), node(0x0B));
        assert_eq!(script.get_count(), 3, "the link is unknown again");
    }

    /// A second link to a node whose history is in has it asked once more: the next number of a
    /// publisher heard goes on meanwhile, and a reply handed on already is not again. What is known
    /// of the node stands for as long as any link reaches it, and goes with the last. Turned red by a
    /// departure that lets go of it while another link stands, or a second link that asks nothing,
    /// whose publisher then holds its puts back for the whole of its wait.
    #[test]
    fn a_second_link_to_a_node_asks_its_history_again() {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = gating(&script);
        let reached = |links: usize| *script.peers.lock().unwrap() = vec![node(0x0B); links];
        let mut live = script.callback(0);
        reached(1);
        script.face(FaceEventKind::Up, node(0x0B), false);
        script.reply(1, 0, &reply(4, 14));
        script.end_leg(1, 0);
        over(&mut live, &sample(5, 15), node(0x0B));
        assert_eq!(*delivered.lock().unwrap(), [14, 15], "CONTROL: one link");

        reached(2);
        script.face(FaceEventKind::Up, node(0x0B), false);
        assert_eq!(script.get_count(), 3, "the second link's history get");
        assert_eq!(
            script.addressed(2),
            (Some(node(0x0B).to_padded()), Locality::Remote)
        );
        over(&mut live, &sample(6, 16), node(0x0B));
        assert_eq!(
            *delivered.lock().unwrap(),
            [14, 15, 16],
            "the first link's samples pass while the history is asked again"
        );
        script.reply(2, 0, &reply(6, 16));
        script.reply(2, 0, &reply(7, 17));
        assert_eq!(
            *delivered.lock().unwrap(),
            [14, 15, 16, 17],
            "what was handed on is not again, and what a link that died unseen lost is"
        );
        script.end_leg(2, 0);

        reached(1);
        script.face(FaceEventKind::Down, node(0x0B), false);
        over(&mut live, &sample(8, 18), node(0x0B));
        assert_eq!(*delivered.lock().unwrap(), [14, 15, 16, 17, 18]);
        assert_eq!(
            script.get_count(),
            3,
            "a link of two that went asks nothing"
        );
        assert!(misses.lock().unwrap().is_empty(), "nothing was lost");

        reached(0);
        script.face(FaceEventKind::Down, node(0x0B), false);
        over(&mut live, &sample(9, 19), node(0x0B));
        assert_eq!(script.get_count(), 4, "the last link took the node's row");
        assert_eq!(
            *delivered.lock().unwrap(),
            [14, 15, 16, 17, 18, 19],
            "the next number waits for nothing"
        );
    }

    /// What the first link of a node lost as it died unseen is in the history the second asks, so
    /// what is live meanwhile and ordered by time alone waits for that. Turned red by a second link
    /// that leaves the node's history taken for in (`links::ask`).
    #[test]
    fn a_second_link_holds_back_what_no_number_orders() {
        let script = Script::new(1);
        let (_subscriber, delivered, _misses) = gating(&script);
        let mut live = script.callback(0);
        for links in 1..=2 {
            script.peers.lock().unwrap().push(node(0x0B));
            script.face(FaceEventKind::Up, node(0x0B), false);
            assert_eq!(script.get_count(), 1 + links);
            if links == 1 {
                script.answer_leg(1, 0);
                over(&mut live, &timed(0x0B, 10, 1), node(0x0B));
            }
        }
        over(&mut live, &timed(0x0B, 30, 3), node(0x0B));
        assert_eq!(*delivered.lock().unwrap(), [1]);
        script.reply(2, 0, &timed_reply(0x0B, 20, 2));
        script.answer_leg(2, 0);
        assert_eq!(*delivered.lock().unwrap(), [1, 2, 3]);
    }

    /// A second link that comes up while the first's history is out asks it again, and what is live
    /// waits for both. Turned red by a second link that asks nothing, or a first end that hands on
    /// what the second's history goes before.
    #[test]
    fn a_second_link_while_the_first_ones_history_is_out_waits_for_both() {
        for (first, last) in [(1, 2), (2, 1)] {
            let script = Script::new(1);
            let (_subscriber, delivered, _misses) = gating(&script);
            let mut live = script.callback(0);
            for links in 1..=2 {
                script.peers.lock().unwrap().push(node(0x0B));
                script.face(FaceEventKind::Up, node(0x0B), false);
                assert_eq!(script.get_count(), 1 + links);
            }
            over(&mut live, &sample(5, 15), node(0x0B));
            script.end_leg(first, 0);
            assert!(delivered.lock().unwrap().is_empty(), "get {last} is out");
            script.end_leg(last, 0);
            over(&mut live, &sample(6, 16), node(0x0B));
            assert_eq!(*delivered.lock().unwrap(), [15, 16]);
        }
    }

    /// A link that takes the place of one that went, both changes told only once the new one is up:
    /// the departure finds the node still reached and the arrival finds one link to it, the new
    /// one, so its history is asked as after any departure. Turned red by an arrival that reads what is
    /// known of the node and not how many links reach it.
    #[test]
    fn a_link_in_place_of_one_that_went_is_asked_however_late_both_are_told() {
        let script = Script::new(1);
        let (_subscriber, delivered, _misses) = gating(&script);
        let mut live = script.callback(0);
        script.peers.lock().unwrap().push(node(0x0B));
        script.face(FaceEventKind::Up, node(0x0B), false);
        script.end_leg(1, 0);
        script.face(FaceEventKind::Down, node(0x0B), false);
        script.face(FaceEventKind::Up, node(0x0B), false);
        assert_eq!(script.get_count(), 3);
        over(&mut live, &sample(5, 15), node(0x0B));
        assert!(delivered.lock().unwrap().is_empty(), "the new link's");
        script.end_leg(2, 0);
        over(&mut live, &sample(6, 16), node(0x0B));
        assert_eq!(*delivered.lock().unwrap(), [15, 16]);
    }

    /// Turned red by the watch stopped after the subscription, or not at all (`face_watch` not
    /// taken first in `Rows::retract`).
    #[test]
    fn the_teardown_stops_the_watch_of_the_faces_first() {
        let script = Script::new(1);
        let (subscriber, _delivered, _misses) = gating(&script);
        drop(subscriber);
        let events = script.events();
        let unwatched = events.iter().position(|e| e == "unwatch faces");
        let retracted = events.iter().position(|e| e == "retract demo/data");
        assert!(unwatched.is_some() && unwatched < retracted, "{events:?}");
        assert!(script.faces.lock().unwrap().is_none());
    }

    /// The declaration with no history refused before anything is declared, and one on an
    /// engine that tells no faces refused with what stood retracted. Turned red by either check
    /// dropped (`admitted`, `links::watch`'s refusal not answered).
    #[test]
    fn a_links_history_is_refused_without_the_history_and_on_an_engine_that_tells_no_faces() {
        let script = Script::new(1);
        script.tells_faces.store(true, Ordering::SeqCst);
        let refused = EngineSubscriber::declare_with_miss_listener(
            &engine(&script),
            "demo/data",
            AdvancedSubscriberOptions::new().with_link_history(),
            |_: Delivery<'_>| {},
            |_| {},
        );
        assert!(matches!(refused, Err(HostError::LinkGateWithoutHistory)));
        assert!(script.events().is_empty(), "nothing was declared");

        let script = Script::new(1);
        let refused = EngineSubscriber::declare_with_miss_listener(
            &engine(&script),
            "demo/data",
            AdvancedSubscriberOptions::new()
                .with_history(HistoryConfig::new())
                .with_link_history(),
            |_: Delivery<'_>| {},
            |_| {},
        );
        assert!(matches!(refused, Err(HostError::Refused(_))));
        assert!(
            script.events().contains(&"retract demo/data".to_owned()),
            "the subscription that stood was retracted: {:?}",
            script.events()
        );
    }
}

/// The silence of the engine the tests below ask over, which a get lasts several of.
const SILENCE: u64 = 2_500;

/// [`told_of_room`] on a script whose answers fall silent, as a group's do, its history out.
fn told_of_silence(script: &Arc<Script>) -> Recorded {
    script.silence.store(SILENCE as u32, Ordering::SeqCst);
    told_of_room(script)
}

/// The clock of `script` comes to `now`: the gets whose time that is end, and its column is told
/// where it asked to be told by then, as an engine tells it.
fn silence_comes(script: &Script, now: u64) {
    script.time_comes(now);
    let due = |by| (by != 0 && by <= now).then_some(0);
    let told = (script.tells_by).try_update(Ordering::SeqCst, Ordering::SeqCst, due);
    if told.is_ok() {
        tell_room(script, false);
    }
}

/// The parameters of the gets `script`'s engine took past the first `from`.
fn asked_past(script: &Script, from: usize) -> Vec<String> {
    let gets = script.gets.lock().unwrap();
    (gets.iter().skip(from))
        .map(|get| format!("{}?{}", get.keyexpr, get.parameters))
        .collect()
}

/// A first sample held for its source's history goes on once that is asked again after one silence,
/// where the end of the first answer is lost, and after two more where the second answer is lost too:
/// in order and once each, whatever the get of every publisher's history does meanwhile. Where every
/// answer is lost it goes on once nothing came for a get's time and nothing is asked then. The CONTROLs
/// are the instants before. Turned red by a wait for the get's own time (`State::note_asking` that
/// watches nothing), by a silence counted from the ask alone, or by an end that waits for each get
/// that asked the same (`Attempt::ended`).
#[test]
fn a_lost_final_holds_a_first_sample_for_a_silence_and_not_for_the_gets_time() {
    for lost in 0..3 {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = told_of_silence(&script);
        script.callback(0)(&sample(5, 15).record());
        assert_eq!(script.get_count(), 2, "CONTROL: the source's own get");
        let own = asked_past(&script, 1);
        script.time_comes(1_000);
        for sn in 3..5 {
            script.reply(1, 0, &reply(sn, 10 + sn as u8));
        }
        let mut now = 1_000;
        let over = now + get_timeout();
        for step in 0..=lost {
            let asked = script.get_count();
            now += SILENCE << step;
            if now >= over {
                break;
            }
            silence_comes(&script, now - 1);
            assert_eq!(script.get_count(), asked, "CONTROL: it may answer still");
            assert!(delivered.lock().unwrap().is_empty());
            silence_comes(&script, now);
            let again = asked_past(&script, asked);
            assert!(
                again.iter().any(|get| get.contains("/7/")),
                "asked again after {now}: {again:?}, first {own:?}"
            );
            if step == lost {
                let last = (asked..script.get_count())
                    .find(|&get| script.gets.lock().unwrap()[get].keyexpr.contains("/7/"))
                    .expect("the source's own");
                script.reply(last, 0, &reply(4, 14));
                script.answer_leg(last, 0);
                assert_eq!(*delivered.lock().unwrap(), [13, 14, 15], "at {now}");
            }
        }
        if delivered.lock().unwrap().is_empty() {
            silence_comes(&script, over - 1);
            assert!(delivered.lock().unwrap().is_empty(), "CONTROL: lost {lost}");
            silence_comes(&script, over);
            assert_eq!(*delivered.lock().unwrap(), [13, 14, 15], "lost {lost}");
        }
        silence_comes(&script, 2 * over);
        assert_eq!(delivered.lock().unwrap().len(), 3, "once each");
        assert!(misses.lock().unwrap().is_empty());
        assert_eq!(script.gets_out().count(), 0, "nothing is asked for them");
    }
}

/// The clock of `script` goes on from `from` until the sample `last` is handed on, each get asked
/// meanwhile handed to `answer`: the instant it went on at.
fn handed_on_at(
    script: &Script,
    delivered: &Mutex<Vec<u8>>,
    last: u8,
    from: u64,
    mut answer: impl FnMut(usize),
) -> u64 {
    const TICK: u64 = 100;
    let (mut now, mut seen) = (from, script.get_count());
    while !delivered.lock().unwrap().contains(&last) {
        now += TICK;
        assert!(now < 4 * get_timeout(), "held for good");
        silence_comes(script, now);
        let asked = script.get_count();
        (seen..asked).for_each(&mut answer);
        seen = asked;
    }
    now
}

/// The answer to the get `get` of `script` brings the samples 3 and 4 of its source, each named by its
/// number or, where the source is `timed`, by its time alone.
fn brings_two(script: &Script, get: usize, timed: bool) {
    for sn in 3..5 {
        let v = 10 + sn as u8;
        let mut reply = reply(sn, v);
        if let (
            true,
            InboundReplyBody::Put {
                source_info,
                timestamp,
                ..
            },
        ) = (timed, &mut reply.body)
        {
            let time = TimestampHint::new(u64::from(v), &[0x02]).unwrap();
            (*source_info, *timestamp) = (None, Some(time));
        }
        script.reply(get, 0, &reply);
    }
}

/// An answer asked for again that speaks is silent as soon after its last word as the first was: with
/// the ends of two answers lost, a first sample held goes on two silences after the first word, of a
/// source with numbers and of one ordered by time. The CONTROLs are the instants before, and the third
/// asking, which waits twice as long. Turned red by an answer heard that is waited on as long as one
/// that says nothing (`Attempt::before`), or by an engine told of no instant that soon
/// (`State::note_asking`).
#[test]
fn an_answer_that_speaks_is_silent_as_soon_as_the_one_before_it() {
    const NEW: u64 = 1_000;
    for timed in [false, true] {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = told_of_silence(&script);
        let mut live = sample(5, 15);
        if timed {
            live.source_info = None;
            live.timestamp = Some(TimestampHint::new(15, &[0x02]).unwrap());
        }
        script.callback(0)(&live.record());
        script.time_comes(NEW);
        brings_two(&script, usize::from(!timed), timed);
        let mut now = NEW;
        let mut again = 0..0;
        for _ in 0..2 {
            let asked = script.get_count();
            now += SILENCE;
            silence_comes(&script, now - 1);
            assert_eq!(script.get_count(), asked, "CONTROL: before {now}");
            silence_comes(&script, now);
            again = asked..script.get_count();
            assert!(!again.is_empty(), "asked again at {now}, timed {timed}");
            (again.clone()).for_each(|get| brings_two(&script, get, timed));
        }
        silence_comes(&script, now + SILENCE);
        assert_eq!(script.get_count(), again.end, "CONTROL: twice as long");
        assert!(delivered.lock().unwrap().is_empty(), "CONTROL: held");
        again.for_each(|get| script.answer_leg(get, 0));
        assert_eq!(*delivered.lock().unwrap(), [13, 14, 15], "timed {timed}");
        assert!(misses.lock().unwrap().is_empty());
    }
}

/// A first sample held for its source's history goes on though the same answer comes again each time it is
/// asked for and its end is lost each time, as each asking after a silence brings the history from its
/// start: a get's time after the words of the second asking, the last one whose get is not over sooner. A
/// cache whose values are nearly a get's time apart says no more than that by then, so nothing tells the
/// one from the other. Of a source with numbers, which asks for its own, and of one ordered by time, which
/// every publisher's is for. Turned red by a get's time counted from each word (`State::admit`), or by a
/// sample held already that counts as new (`Outlet::hold_back`).
#[test]
fn a_first_sample_goes_on_though_the_same_answer_comes_on_and_on() {
    const NEW: u64 = 1_000;
    let time = |v: u8| Some(TimestampHint::new(u64::from(v), &[0x02]).unwrap());
    for timed in [false, true] {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = told_of_silence(&script);
        let mut live = sample(5, 15);
        if timed {
            (live.source_info, live.timestamp) = (None, time(15));
        }
        script.callback(0)(&live.record());
        let brings = |get| brings_two(&script, get, timed);
        script.time_comes(NEW);
        brings(usize::from(!timed));
        let asked = script.get_count();
        let at = handed_on_at(&script, &delivered, 15, NEW, brings);
        assert!(script.get_count() > asked + 1, "CONTROL: it came again");
        assert_eq!(at, NEW + 2 * SILENCE + get_timeout(), "timed {timed}");
        assert_eq!(*delivered.lock().unwrap(), [13, 14, 15]);
        assert!(misses.lock().unwrap().is_empty());
    }
}

/// A first sample waits for its source's history for as long as that brings new ones, past the time
/// of a get, and for a get's time after the last; for a silence alone where the first its publisher
/// put is among them, as nothing comes before that and no number is missing. Turned red by a wait
/// counted from the ask, or from the sample held.
#[test]
fn a_first_sample_waits_for_as_long_as_its_history_brings_new_ones() {
    const NEW: u32 = 12;
    for (first, waits) in [(1, get_timeout()), (0, SILENCE)] {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = told_of_silence(&script);
        script.callback(0)(&sample(NEW, NEW as u8).record());
        let mut now = 0;
        for sn in first..NEW {
            now += SILENCE - 100;
            silence_comes(&script, now);
            script.reply(1, 0, &reply(sn, sn as u8));
            assert!(delivered.lock().unwrap().is_empty(), "held at {now}");
        }
        assert!(now > get_timeout(), "CONTROL: longer than a get's time");
        let at = handed_on_at(&script, &delivered, NEW as u8, now, |_| {});
        assert_eq!(at, now + waits, "from {first}");
        let whole: Vec<u8> = (first as u8..=NEW as u8).collect();
        assert_eq!(*delivered.lock().unwrap(), whole);
        assert!(misses.lock().unwrap().is_empty());
    }
}

/// A first sample waits no longer than a get's time from when its history left a hole, though each get
/// that asks again brings one more that is new; an answer that still comes by then is heard to its last
/// word, and a silence past it. Turned red by an answer that begins the wait of a hole anew
/// (`State::brought_new`), or by one that comes still and is given up.
#[test]
fn a_first_sample_waits_on_a_hole_of_its_history_by_one_instant() {
    const LIVE: u32 = 40;
    const HOLE: u64 = 1_000;
    for streams in [false, true] {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = told_of_silence(&script);
        script.callback(0)(&sample(LIVE, LIVE as u8).record());
        silence_comes(&script, HOLE);
        for sn in [1, 3] {
            script.reply(1, 0, &reply(sn, sn as u8));
        }
        let (mut now, mut next) = (HOLE, 4);
        while streams && now < HOLE + get_timeout() + SILENCE {
            now += SILENCE - 100;
            silence_comes(&script, now);
            script.reply(1, 0, &reply(next, next as u8));
            assert!(delivered.lock().unwrap().is_empty(), "held at {now}");
            next += 1;
        }
        let at = handed_on_at(&script, &delivered, 3, now, |get| {
            script.reply(get, 0, &reply(next, next as u8));
            next += 1;
        });
        let over = if streams {
            now + SILENCE
        } else {
            HOLE + get_timeout()
        };
        assert!(next > 5, "CONTROL: a new one came past the hole");
        assert_eq!(at, over, "streams {streams}");
        let whole: Vec<u8> = (1..next as u8).filter(|&v| v != 2).collect();
        assert_eq!(delivered.lock().unwrap()[..whole.len()], whole);
        assert_eq!(misses.lock().unwrap()[0], 1, "the hole is told");
    }
}

/// The hole a history leaves before a first sample held is asked for within what is left of that
/// sample's wait, and a silence at the most past it, whichever of the history's gets was answered:
/// `ended` of them lost their end first, and no get for the hole is answered. Turned red by a hole
/// asked for with a whole get's time after the history's (`get_ended`).
#[test]
fn a_hole_after_a_history_does_not_begin_a_first_samples_wait_again() {
    const NEW: u64 = 1_000;
    let waited = [0, 1, 2].map(|ended| {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = told_of_silence(&script);
        script.callback(0)(&sample(5, 15).record());
        script.time_comes(NEW);
        let mut own = 0;
        let mut brings = |get: usize| {
            let of_source = script.gets.lock().unwrap()[get].keyexpr.contains("/7/");
            if !of_source || own > ended {
                return;
            }
            script.reply(get, 0, &reply(3, 13));
            if own == ended {
                script.answer_leg(get, 0);
            }
            own += 1;
        };
        brings(1);
        let at = handed_on_at(&script, &delivered, 15, NEW, brings);
        assert_eq!(*delivered.lock().unwrap(), [13, 15]);
        assert_eq!(*misses.lock().unwrap(), [1]);
        at
    });
    let most = NEW + get_timeout() + SILENCE;
    assert!(waited.iter().all(|&at| at <= most), "{waited:?}");
}

/// What comes before the least sample held of a source nothing was handed on of is asked for again, by
/// its number, and at once where the answer to that may have a hole of its own; the hole between is
/// asked for once that went on. Turned red by an answer with a hole that leaves the need to the first
/// get, whose own answer is lost (`State::takes_end`), or by a whole history asked for again
/// (`State::asked_more`).
#[test]
fn a_history_with_a_hole_is_asked_again_at_once_for_what_it_left() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = told_of_silence(&script);
    script.callback(0)(&sample(5, 15).record());
    script.reply(1, 0, &reply(3, 13));
    let own = |from: usize| -> Vec<(usize, String)> {
        let gets = script.gets.lock().unwrap();
        (gets.iter().enumerate().skip(from))
            .filter(|(_, get)| get.keyexpr.contains("/7/"))
            .map(|(at, get)| (at, get.parameters.clone()))
            .collect()
    };
    let asked = script.get_count();
    silence_comes(&script, SILENCE);
    let again = own(asked);
    assert_eq!(again.len(), 1, "asked again: {again:?}");
    assert!(again[0].1.contains("_sn=..2"), "{again:?}");
    script.reply(again[0].0, 0, &reply(1, 11));
    script.hole_leg(again[0].0, 0);
    let rest = own(again[0].0 + 1);
    assert_eq!(rest.len(), 1, "at once: {rest:?}");
    assert!(rest[0].1.contains("_sn=..0"), "{rest:?}");
    assert!(delivered.lock().unwrap().is_empty(), "held for it");
    script.reply(rest[0].0, 0, &reply(0, 10));
    script.answer_leg(rest[0].0, 0);
    let hole = own(rest[0].0 + 1);
    assert!(hole[0].1.contains("_sn=2.."), "{hole:?}");
    for sn in [2, 4] {
        script.reply(hole[0].0, 0, &reply(sn, 10 + sn as u8));
    }
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 13, 14, 15]);
    assert!(misses.lock().unwrap().is_empty());
}

/// An answer that left a hole of a source heard already is asked again at once for the rest where it
/// brought a sample, and once it falls silent where it brought none; the hole is told as missed in
/// neither. Turned red by an answer that may have a hole taken for the word that what it lacks is gone
/// (`State::asks_holed`).
#[test]
fn a_recovery_whose_answer_may_have_a_hole_is_asked_again() {
    for brought in [true, false] {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = told_of_silence(&script);
        script.answer_leg(0, 0);
        script.callback(0)(&sample(0, 10).record());
        script.callback(0)(&sample(3, 13).record());
        assert_eq!(script.get_count(), 2, "CONTROL: the hole's get");
        if brought {
            script.reply(1, 0, &reply(1, 11));
        }
        script.hole_leg(1, 0);
        assert_eq!(script.get_count(), 2 + usize::from(brought));
        silence_comes(&script, SILENCE);
        let asked = asked_past(&script, 2);
        let from = if brought { "_sn=2.." } else { "_sn=1.." };
        assert!(asked[0].contains(from), "{asked:?}");
        assert!(misses.lock().unwrap().is_empty(), "brought {brought}");
        for sn in [1, 2] {
            script.reply(2, 0, &reply(sn, 10 + sn as u8));
        }
        assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 13]);
        assert!(misses.lock().unwrap().is_empty());
    }
}

/// A history bounded by a count is asked for again whole, as what comes before the least held may be
/// older than its bound. Turned red by a range asked for in its place (`State::asked_more`), which
/// brings more than the subscriber asked for.
#[test]
fn a_bounded_history_is_asked_again_under_its_bound() {
    let script = Script::new(1);
    script.silence.store(SILENCE as u32, Ordering::SeqCst);
    script.tells_room.store(true, Ordering::SeqCst);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new())
        .with_history(HistoryConfig::new().max_samples(4));
    let (_subscriber, delivered, _misses) = recording(&script, options);
    script.callback(0)(&sample(9, 19).record());
    script.reply(1, 0, &reply(7, 17));
    let asked = script.get_count();
    silence_comes(&script, SILENCE);
    let again = asked_past(&script, asked);
    assert!(!again.is_empty(), "asked again");
    assert!(again.iter().all(|get| get.contains("_max=4")), "{again:?}");
    assert!(delivered.lock().unwrap().is_empty(), "held for it");
}

/// The instant a first sample's wait was over at bounds no hole seen after what was held went on: a
/// later one has a get's time of its own. Turned red by a wait that stands with nothing held for it
/// (`State::admit`), which gives the later hole up as it is asked for.
#[test]
fn a_hole_after_a_wait_that_is_over_has_a_time_of_its_own() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = told_of_silence(&script);
    script.callback(0)(&sample(4, 14).record());
    script.reply(1, 0, &reply(1, 11));
    script.reply(1, 0, &reply(3, 13));
    let now = handed_on_at(&script, &delivered, 14, 0, |_| {});
    assert_eq!(
        *misses.lock().unwrap(),
        [1],
        "CONTROL: the first is given up"
    );
    let asked = script.get_count();
    script.callback(0)(&sample(6, 16).record());
    assert_eq!(script.get_count(), asked + 1, "the later hole is asked for");
    let waits_ms = script.gets.lock().unwrap()[asked].waits_ms;
    assert_eq!(waits_ms, get_timeout());
    silence_comes(&script, now + SILENCE);
    script.reply(asked, 0, &reply(5, 15));
    assert_eq!(*delivered.lock().unwrap(), [11, 13, 14, 15, 16]);
}

/// A history longer than a get's time whose last sample and end are lost comes again from its start,
/// and is heard to that sample: nothing of it is given up while it comes, though what it brings first
/// is held already. Turned red by a wait that an answer that says nothing new leaves as it was
/// (`State::admit`).
#[test]
fn a_long_history_that_comes_again_is_heard_to_what_was_lost_of_it() {
    const LOST: u32 = 10;
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = told_of_silence(&script);
    script.callback(0)(&sample(LOST + 1, LOST as u8 + 1).record());
    let brings = |get, to, from: u64| {
        (0..to).fold(from, |came, sn| {
            let now = came + SILENCE - 1_000;
            silence_comes(&script, now);
            script.reply(get, 0, &reply(sn, sn as u8));
            now
        })
    };
    let last = brings(1, LOST, 0);
    let asked = script.get_count();
    silence_comes(&script, last + SILENCE);
    let again = (asked..script.get_count())
        .find(|&get| script.gets.lock().unwrap()[get].keyexpr.contains("/7/"))
        .expect("asked again after a silence");
    let over = brings(again, LOST + 1, last + SILENCE);
    assert!(over > last + get_timeout(), "CONTROL: past a get's time");
    script.answer_leg(again, 0);
    let whole: Vec<u8> = (0..=LOST as u8 + 1).collect();
    assert_eq!(*delivered.lock().unwrap(), whole);
    assert!(misses.lock().unwrap().is_empty());
}

/// A source whose own get is answered waits no longer for the get of every publisher's history,
/// which one idle member's lost end holds out, and that get is asked again after a silence. Turned
/// red by an answered source that waits for every member (`State::takes_end`), or by a history asked
/// again by no silence (`State::silent_every`).
#[test]
fn an_answered_source_waits_for_no_member_that_is_not_heard_to_the_end() {
    let script = Script::new(1);
    let (_subscriber, delivered, _misses) = told_of_silence(&script);
    script.callback(0)(&sample(5, 15).record());
    assert!(delivered.lock().unwrap().is_empty(), "CONTROL: held");
    script.reply(1, 0, &reply(4, 14));
    script.answer_leg(1, 0);
    assert!(!script.get_over(0), "CONTROL: the history is out");
    assert_eq!(*delivered.lock().unwrap(), [14, 15]);
    silence_comes(&script, SILENCE);
    assert_eq!(keys_asked(&script)[2..], ["demo/data/@adv/**"]);
    script.answer_leg(2, 0);
    silence_comes(&script, get_timeout());
    assert_eq!(script.get_count(), 3, "answered, though the first never is");
    script.callback(0)(&sample(6, 16).record());
    assert_eq!(*delivered.lock().unwrap(), [14, 15, 16]);
}

/// A history one of whose answerers says an error is not whole, though its get is answered: it is asked for
/// again as one with a hole is, of the get that heard the error alone, and an error that cannot be
/// told from the end of its get's time changes nothing. Turned red by an error that is nothing to the
/// subscriber (`ToldState::heard`), or one read for another get's.
#[test]
fn a_history_an_answerer_says_an_error_of_is_asked_for_again() {
    let err = InboundReply {
        rid: 1,
        keyexpr_literal: "".into(),
        body: InboundReplyBody::Err {
            encoding: None,
            payload: b"no more of it".to_vec(),
        },
        responder: None,
        qos: None,
        stamp: Default::default(),
    };
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = told_of_room(&script);
    script.callback(0)(&sample(5, 15).record());
    assert_eq!(script.get_count(), 2, "CONTROL: the source's own get");
    script.reply(1, 0, &reply(4, 14));
    script.reply(1, 0, &err);
    script.answer_leg(0, 0);
    assert_eq!(script.get_count(), 2, "the other get heard none");
    script.answer_leg(1, 0);
    assert!(delivered.lock().unwrap().is_empty(), "held for the rest");
    assert_eq!(keys_asked(&script)[2], keys_asked(&script)[1], "its own");
    for sn in 3..5 {
        script.reply(2, 0, &reply(sn, 10 + sn as u8));
    }
    script.answer_leg(2, 0);
    assert_eq!(*delivered.lock().unwrap(), [13, 14, 15]);
    assert_eq!(script.get_count(), 3, "and no more");
    assert!(misses.lock().unwrap().is_empty());
}

/// The first history of a publisher with numbers whose answer may have a hole is asked for again, as no
/// number tells what came before the first it brought: a whole one ends it, and the last in turn
/// that brings nothing new gives it up. Turned red by an answer that may have a hole taken for a whole one
/// (`State::asks_holed`), or by a history asked for on and on (`State::asks_barren`).
#[test]
fn a_numbered_publishers_first_history_with_a_hole_is_asked_for_again() {
    for whole in [true, false] {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = told_of_silence(&script);
        script.callback(0)(&sample(5, 15).record());
        script.reply(1, 0, &reply(4, 14));
        script.hole_leg(1, 0);
        assert!(delivered.lock().unwrap().is_empty(), "held for the rest");
        assert_eq!(script.get_count(), 3, "asked once more");
        assert_eq!(keys_asked(&script)[2], keys_asked(&script)[1], "its own");
        if whole {
            for sn in 3..5 {
                script.reply(2, 0, &reply(sn, 10 + sn as u8));
            }
            script.answer_leg(2, 0);
            assert_eq!(*delivered.lock().unwrap(), [13, 14, 15]);
        } else {
            for get in 2..2 + BARREN {
                assert_eq!(script.get_count(), get + 1, "asked again");
                assert!(delivered.lock().unwrap().is_empty(), "held, get {get}");
                script.reply(get, 0, &reply(4, 14));
                script.hole_leg(get, 0);
            }
            assert_eq!(*delivered.lock().unwrap(), [14, 15]);
        }
        let asked = if whole { 3 } else { 2 + BARREN };
        assert_eq!(script.get_count(), asked, "and no more");
        assert!(misses.lock().unwrap().is_empty());
    }
}

/// A late publisher whose cache had nothing as it was asked, and whose first live sample is not its first by
/// its number, is asked for what came before that one, which waits for the answer: the ones lost on the
/// way come before it, and where the cache has none the first live one goes on with nothing counted. A
/// cache that says nothing to the end counts one. Once alone: the next live one of it asks nothing. The
/// CONTROLS are a first sample of the first number, and a subscriber that recovers no hole. Turned red by
/// an empty answer taken to tell that nothing was before the first live sample (`SourceState::TELLS`).
#[test]
fn a_first_sample_past_the_first_number_asks_what_an_empty_history_left_out() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Cache {
        Gives,
        HasNone,
        Silent,
    }
    let history = || {
        AdvancedSubscriberOptions::new().with_history(HistoryConfig::new().detect_late_publishers())
    };
    let recovers = || history().with_recovery(RecoveryConfig::new());
    for (options, first, asked, cache, counted) in [
        (recovers(), 2u8, true, Cache::Gives, 0),
        (recovers(), 2, true, Cache::HasNone, 0),
        (recovers(), 2, true, Cache::Silent, 1),
        (recovers(), 0, false, Cache::HasNone, 0),
        (history(), 2, false, Cache::HasNone, 0),
    ] {
        let run = format!("first {first}, asked {asked}, {cache:?}");
        counting_in(64 * 1024, &options, |script, delivered, losses| {
            script.answer_leg(0, 0);
            script.token_callback(0)(LivelinessSample {
                kind: LivelinessSampleKind::Put,
                keyexpr: &format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
                token_id: 1,
            });
            assert_eq!(script.get_count(), 2, "CONTROL: a get of its own, {run}");
            script.answer_leg(1, 0);
            script.callback(0)(&sample(first.into(), first).record());
            assert_eq!(script.get_count(), 2 + usize::from(asked), "{run}");
            assert_eq!(delivered.lock().unwrap().is_empty(), asked, "{run}");
            let mut heard = vec![first];
            if asked {
                if cache == Cache::Gives {
                    heard = vec![0, 1, 2];
                    for sn in 0..2u8 {
                        script.reply(2, 0, &reply(sn.into(), sn));
                    }
                }
                if cache == Cache::Silent {
                    for now in (1_000..=60_000).step_by(500) {
                        silence_comes(script, now);
                    }
                } else {
                    script.answer_leg(2, 0);
                }
            }
            assert!(script.gets_over(), "{run}");
            assert_eq!(*delivered.lock().unwrap(), heard, "{run}");
            let gets = script.get_count();
            script.callback(0)(&sample(u32::from(first) + 1, first + 1).record());
            heard.push(first + 1);
            assert_eq!(*delivered.lock().unwrap(), heard, "{run}");
            assert_eq!(script.get_count(), gets, "asks nothing more, {run}");
            assert_eq!(losses.load(Ordering::SeqCst), counted, "{run}");
        });
    }
}

/// What is before a publisher's first live sample is asked for within the age the subscriber's history is
/// bounded by: that the history brought nothing may be because all its cache has is older, which the
/// subscriber did not ask for. The CONTROL is the get of a hole after a sample that was handed on, which
/// has no such bound. Turned red by a get from no first number that says no age (`ask_recovery`).
#[test]
fn what_is_before_a_first_sample_is_asked_for_within_the_histories_age() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers().max_age(30.0))
        .with_recovery(RecoveryConfig::new());
    let (_subscriber, delivered, misses) = recording(&script, options);
    script.answer_leg(0, 0);
    script.token_callback(0)(LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
        token_id: 1,
    });
    script.answer_leg(1, 0);
    script.callback(0)(&sample(50, 50).record());
    let asked = asked_past(&script, 2);
    assert!(
        asked.len() == 1 && asked[0].contains("_sn=..") && asked[0].contains("_time=[now(-30"),
        "{asked:?}"
    );
    script.answer_leg(2, 0);
    assert_eq!(*delivered.lock().unwrap(), [50]);
    script.callback(0)(&sample(52, 52).record());
    let asked = asked_past(&script, 3);
    assert!(
        asked.len() == 1 && asked[0].contains("_sn=51..") && !asked[0].contains("_time"),
        "CONTROL: {asked:?}"
    );
    assert!(misses.lock().unwrap().is_empty());
}

/// A hole behind a publisher's first samples, whose own history never ended nor brought anything, is asked
/// for again a silence after an answer that lost it, and one that opens meanwhile with it: nothing is told
/// missed that a cache holds. The CONTROL is what goes on as the history falls silent, all before the
/// hole. Turned red by a hole that has no more than a silence of its own where no answer was heard before
/// it (`State::note_asking`).
#[test]
fn a_hole_behind_a_history_that_never_ended_is_asked_for_again() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = told_of_silence(&script);
    script.callback(0)(&sample(0, 0).record());
    assert_eq!(script.get_count(), 2, "CONTROL: the source's own get");
    script.answer_leg(0, 0);
    for sn in [1u8, 3] {
        script.callback(0)(&sample(sn.into(), sn).record());
    }
    assert!(delivered.lock().unwrap().is_empty(), "CONTROL: held");
    silence_comes(&script, SILENCE);
    assert_eq!(*delivered.lock().unwrap(), [0, 1], "CONTROL: what is whole");
    let asked = asked_past(&script, 2);
    assert!(
        asked.len() == 1 && asked[0].contains("_sn=2.."),
        "{asked:?}"
    );
    script.reply(2, 0, &reply(3, 3));
    for sn in [4u8, 6] {
        script.callback(0)(&sample(sn.into(), sn).record());
    }
    script.hole_leg(2, 0);
    silence_comes(&script, 2 * SILENCE);
    let asked = asked_past(&script, 3);
    assert!(
        asked.len() == 1 && asked[0].contains("_sn=2.."),
        "{asked:?}"
    );
    for sn in 2..=6u8 {
        script.reply(3, 0, &reply(sn.into(), sn));
    }
    script.answer_leg(3, 0);
    assert_eq!(*delivered.lock().unwrap(), [0, 1, 2, 3, 4, 5, 6]);
    assert!(misses.lock().unwrap().is_empty());
}

/// The history of publishers that number nothing whose answer may have a hole is asked for again for as
/// long as each answer brings a new sample, what is live held meanwhile and nothing handed on twice: a
/// whole one ends it with nothing lost, and the last in turn that brings nothing new gives it up, counted once as a
/// history that came short, where answers fall silent and where they do not. Turned red by such an
/// answer taken for a whole one (`get_ended`), by one asked for on and on, or by a loss nobody is told
/// of (`State::asks_holed`).
#[test]
fn a_history_of_no_number_with_a_hole_is_asked_for_until_it_is_whole_or_brings_nothing() {
    let brought = |v: u8| {
        let mut reply = reply(0, v);
        if let InboundReplyBody::Put {
            source_info,
            timestamp,
            ..
        } = &mut reply.body
        {
            *source_info = None;
            *timestamp = Some(TimestampHint::new(u64::from(v), &[0x02]).unwrap());
        }
        reply
    };
    let mut live = sample(0, 20);
    live.source_info = None;
    live.timestamp = Some(TimestampHint::new(20, &[0x02]).unwrap());
    for (silence, whole) in [(0, true), (0, false), (SILENCE, true), (SILENCE, false)] {
        let losses = AtomicU64::new(0);
        let mut core = SubscriberCore::<Arc<wz_capi_port::PortEngine>>::vacant();
        let mut words = Vec::new();
        let given = AtomicU64::new(0);
        let script = Script::new(1);
        script.silence.store(silence as u32, Ordering::SeqCst);
        script.tells_room.store(true, Ordering::SeqCst);
        let lent = lent_core_over(
            &mut core,
            &mut words,
            bytes_of_records(16, &sample(0, 0).record()),
            crate::advanced_cache::Overflow::EvictOldest,
            &given,
        );
        // SAFETY: `losses` outlives the subscriber and every holder of its part, dropped after both.
        let lent = unsafe { lent.counting_losses_in(core::ptr::NonNull::from(&losses)) };
        let (subscriber, delivered) = asking_history_in(&script, lent);
        script.callback(0)(&live.record());
        let barren = [&[1, 5, 6][..], &[2, 6], &[1, 2]].into_iter().cycle();
        let answers: Vec<&[u8]> = if whole {
            vec![&[1, 5], &[1, 2, 6], &[1, 2, 3, 4, 5, 6]]
        } else {
            let brings = [&[1, 5][..], &[1, 2, 6]].into_iter();
            brings.chain(barren.take(BARREN)).collect()
        };
        for (get, &values) in answers.iter().enumerate() {
            assert_eq!(script.get_count(), get + 1, "asked again");
            assert!(delivered.lock().unwrap().is_empty(), "held, get {get}");
            for &v in values {
                script.reply(get, 0, &brought(v));
            }
            if whole && get == 2 {
                script.answer_leg(get, 0);
            } else {
                script.hole_leg(get, 0);
            }
        }
        assert_eq!(script.get_count(), answers.len(), "and no more");
        assert!(keys_asked(&script)
            .iter()
            .all(|key| key == "demo/data/@adv/**"));
        let on: &[u8] = if whole {
            &[1, 2, 3, 4, 5, 6, 20]
        } else {
            &[1, 2, 5, 6, 20]
        };
        assert_eq!(*delivered.lock().unwrap(), on);
        let told = losses.load(Ordering::SeqCst);
        assert_eq!(told, u64::from(!whole), "silence {silence}");
        drop(subscriber);
        drop(script);
    }
}

/// Where a hole was asked for again, the first answer that may have a hole of its own leaves the need
/// to the get out beside it, whose answer is waited for. Turned red by such an answer taken for a whole
/// one (`Attempt::ended`), which gives the hole up.
#[test]
fn an_answer_that_may_have_a_hole_leaves_the_need_to_the_other_get() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = told_of_silence(&script);
    script.answer_leg(0, 0);
    script.callback(0)(&sample(0, 10).record());
    script.callback(0)(&sample(2, 12).record());
    silence_comes(&script, SILENCE);
    assert_eq!(script.get_count(), 3, "CONTROL: asked again");
    script.hole_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [10], "held for the other");
    script.reply(2, 0, &reply(1, 11));
    script.answer_leg(2, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12]);
    assert!(misses.lock().unwrap().is_empty());
}

/// A hole whose query or answer is lost is asked for again by its number after a silence, and what
/// an answer brings late, the first or the second, goes on in its turn. One that no answer brings is
/// told as missed as the first get's time is over, once, and a get that brings it after that hands
/// nothing on and counts nothing. Turned red by a hole told at a silence, by a late answer dropped
/// or by one counted again.
#[test]
fn a_silent_recovery_is_asked_again_by_number_and_a_late_answer_keeps_its_place() {
    for late in [Some(1), Some(2), None] {
        let script = Script::new(1);
        let (_subscriber, delivered, misses) = told_of_silence(&script);
        script.answer_leg(0, 0);
        script.callback(0)(&sample(0, 10).record());
        script.callback(0)(&sample(2, 12).record());
        let first = asked_past(&script, 1);
        assert_eq!(first.len(), 1, "CONTROL: the hole's get");
        silence_comes(&script, SILENCE - 1);
        assert_eq!(script.get_count(), 2, "CONTROL: it may answer still");
        silence_comes(&script, SILENCE);
        assert_eq!(asked_past(&script, 2), first, "the same number again");
        assert_eq!(*delivered.lock().unwrap(), [10], "held behind the hole");
        if let Some(get) = late {
            script.reply(get, 0, &reply(1, 11));
            assert_eq!(*delivered.lock().unwrap(), [10, 11, 12]);
            assert!(misses.lock().unwrap().is_empty());
            continue;
        }
        // Another source's get, which is out past the first one's time.
        script.time_comes(SILENCE + 1);
        for (sn, v) in [(0, 20), (2, 22)] {
            let mut other = sample(sn, v);
            other.source_info = Some(SourceInfo::new(&[0x03], 7, sn));
            script.callback(0)(&other.record());
        }
        let other = script.get_count() - 1;
        silence_comes(&script, get_timeout());
        assert_eq!(*misses.lock().unwrap(), [1], "told once its time is over");
        assert_eq!(delivered.lock().unwrap()[1..], [20, 12]);
        assert!(!script.get_over(other), "CONTROL: a get is out");
        script.reply(other, 0, &reply(1, 11));
        assert_eq!(delivered.lock().unwrap().len(), 3, "not handed on");
        assert_eq!(*misses.lock().unwrap(), [1], "nor counted again");
    }
}

/// The late answer of the first get ends the wait of both, and the end of the second, whose need is
/// over, says nothing of the next hole. Turned red by an end counted whatever its get was asked for
/// (`State::takes_end`).
#[test]
fn a_late_answer_ends_the_wait_and_the_other_gets_end_ends_no_other() {
    let script = Script::new(1);
    let (_subscriber, delivered, misses) = told_of_silence(&script);
    script.answer_leg(0, 0);
    script.callback(0)(&sample(0, 10).record());
    script.callback(0)(&sample(2, 12).record());
    silence_comes(&script, SILENCE);
    assert_eq!(script.get_count(), 3, "CONTROL: asked again");
    script.answer_leg(1, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 12], "answered: it is gone");
    assert_eq!(*misses.lock().unwrap(), [1]);
    script.callback(0)(&sample(4, 14).record());
    assert_eq!(script.get_count(), 4, "CONTROL: the next hole's get");
    script.answer_leg(2, 0);
    assert_eq!(misses.lock().unwrap().len(), 1, "the next hole is open");
    script.reply(3, 0, &reply(3, 13));
    script.answer_leg(3, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 12, 13, 14]);
    assert_eq!(misses.lock().unwrap().len(), 1);
}

/// Where no answer falls silent, as over a link that carries every datagram, a get is waited for its
/// whole time and the engine is asked to tell of no instant. Turned red by a silence of the machine's
/// own.
#[test]
fn an_engine_whose_answers_never_fall_silent_is_asked_once() {
    let script = Script::new(1);
    let (_subscriber, delivered, _misses) = told_of_room(&script);
    script.callback(0)(&sample(5, 15).record());
    silence_comes(&script, get_timeout() - 1);
    tell_room(&script, false);
    assert_eq!(script.get_count(), 2, "the history and the source's own");
    assert_eq!(script.tells_by.load(Ordering::SeqCst), 0);
    assert!(delivered.lock().unwrap().is_empty());
    silence_comes(&script, get_timeout());
    assert_eq!(*delivered.lock().unwrap(), [15]);
}

/// The first byte of the samples an answer brings, and that of the live one that waits for it.
const OLD: u8 = 1;
const LIVE: u8 = 9;

/// The `nth` sample an answer brings of a publisher that numbers nothing, older than any live one.
fn old_answered(nth: u64) -> InboundReply {
    let mut old = reply(0, OLD);
    if let InboundReplyBody::Put {
        source_info,
        timestamp,
        ..
    } = &mut old.body
    {
        *source_info = None;
        *timestamp = Some(TimestampHint::new(nth << 16, &[0x02]).unwrap());
    }
    old
}

/// How long `live` waits for a history whose answer brings an old sample every `every_ms` and ends after
/// `ends_ms`, where it does: until when it is not handed on and when the history was asked for last, in
/// milliseconds, what is handed on by one answer later, and how many samples are counted lost by then.
/// `silence` is as [`counting_where_silent`]'s.
fn waits_for_an_answer(
    live: &Sample,
    every_ms: u64,
    silence: u32,
    ends_ms: Option<u64>,
) -> ((u64, u64), Vec<u8>, u64) {
    const ROOM: usize = 1 << 20;
    const FROM: u64 = 1_000;
    /// How often the clock is read.
    const TICK_MS: u64 = 500;
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    let mut went = ((0, 0), Vec::new(), 0);
    counting_where_silent((ROOM, silence), &options, |script, delivered, losses| {
        let heard = || delivered.lock().unwrap().contains(&LIVE);
        script.time_comes(FROM);
        script.callback(0)(&live.record());
        assert!(!heard(), "CONTROL: held for the history");
        let (mut nth, mut now, mut asked_ms) = (0, 0, 0);
        while !heard() && now < 20 * get_timeout() {
            now += TICK_MS;
            let count = script.get_count();
            silence_comes(script, FROM + now);
            if script.get_count() != count {
                asked_ms = now;
            }
            if heard() || now % every_ms != 0 {
                continue;
            }
            nth += 1;
            // Each question is answered, one asked again beside the one before it.
            let asked: Vec<usize> = script.gets_out().collect();
            for &get in &asked {
                script.reply(get, 0, &old_answered(nth));
            }
            if ends_ms.is_some_and(|ends_ms| now >= ends_ms) {
                for get in asked {
                    script.answer_leg(get, 0);
                }
                break;
            }
        }
        if ends_ms.is_none() {
            script.reply(0, 0, &old_answered(nth + 1));
        }
        let slow = silence != 0 && every_ms > u64::from(silence);
        assert!(!slow || script.get_count() > 1, "CONTROL: asked again");
        let handed = delivered.lock().unwrap().clone();
        went = ((now, asked_ms), handed, losses.load(Ordering::SeqCst));
    });
    went
}

/// A live sample waits for a history that is answered with one more old sample on and on, for ten gets'
/// times and no more, whether its publisher numbers it or not and whether an answer may fall silent or
/// not; what was to come of its history is counted, or the late sample that came. One slower than a
/// silence is asked for again beside itself and that long is counted from the last time, which comes
/// within the first two gets' times, as each waits for twice the silence. Where the answer ends before, however long after a get's time, it goes on after all of it and nothing is lost. Turned red
/// by a get's time counted from its last answer alone (`WAITS_GETS`), by a total one no longer than a
/// get's or begun anew by each older sample (`State::admit`), or by one that hands on and counts nothing
/// (`SourceState::waited_out`).
#[test]
fn a_live_sample_waits_for_an_answer_with_no_end_ten_gets_times() {
    let timed = {
        let mut live = sample(0, LIVE);
        live.source_info = None;
        live.timestamp = Some(TimestampHint::new(1 << 40, &[0x02]).unwrap());
        live
    };
    let limit = 10 * get_timeout();
    for (live, numbered) in [(sample(5, LIVE), true), (timed, false)] {
        for (every_ms, silence) in [
            (get_timeout() / 4, 0),
            (500, SILENCE as u32),
            (2 * SILENCE, SILENCE as u32),
            (3 * SILENCE, SILENCE as u32),
        ] {
            let run = format!("numbered {numbered}, every {every_ms} ms, silence {silence}");
            let ((waited, asked_ms), handed, lost) =
                waits_for_an_answer(&live, every_ms, silence, None);
            assert!(asked_ms <= 2 * get_timeout(), "{run}: asked at {asked_ms}");
            let most = asked_ms + limit + get_timeout() / 4 + every_ms;
            assert!(
                (limit..=most).contains(&waited),
                "{run}: {waited} ms, asked at {asked_ms}, {handed:?}, {lost} lost"
            );
            assert_eq!(handed.last(), Some(&LIVE), "{run}: nothing old after it");
            assert_eq!(lost, 1, "{run}");

            let ends_ms = limit - get_timeout();
            let (_, mut handed, lost) =
                waits_for_an_answer(&live, every_ms, silence, Some(ends_ms));
            let mut whole = vec![OLD; (ends_ms / every_ms) as usize];
            whole.push(LIVE);
            // Two sources go on beside each other, each in its own order.
            if numbered {
                handed.sort_unstable();
            }
            assert_eq!(handed, whole, "{run}: whole");
            assert_eq!(lost, 0, "{run}: whole");
        }
    }
}

/// A live sample that waits for a history of samples in the order of their times waits ten gets' times from
/// each time that is asked for again after an answer that brought some of what lies before it, so a history
/// that comes in parts is heard whole first, with none counted. Where what an answer brings is newer than the
/// live one it waits no longer, and the place each answer lost is counted. Turned red by a wait counted from
/// the live sample however the history goes on, or begun anew by what comes past it
/// (`SourceState::BRINGS_OLDER`), or by a history given up that counts none of a place its answers lost
/// (`SourceState::waited_out`).
#[test]
fn a_live_sample_waits_on_while_each_answer_brings_some_of_what_is_before_it() {
    const ROOM: usize = 1 << 20;
    const FROM: u64 = 1_000;
    const KEPT: u8 = 60;
    const PAST: u8 = KEPT + 1;
    const LAST: u8 = 200;
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());
    for lacks in [None, Some(5u8)] {
        counting_where_silent((ROOM, 0), &options, |script, delivered, losses| {
            script.time_comes(FROM);
            // Past what the publisher kept, or past its first samples alone.
            let live = lacks.map_or(PAST, |lacks| lacks + 5);
            script.callback(0)(&stamped_live(live).record());
            let heard = || delivered.lock().unwrap().contains(&live);
            let (mut get, mut last) = (0, 0);
            while !heard() && last < LAST {
                assert_eq!(script.get_count(), get + 1, "asked again past {last}");
                last += 1;
                script.time_comes(FROM + u64::from(last) * get_timeout() / 2);
                for v in last.saturating_sub(1).max(1)..=last {
                    if Some(v) != lacks && v != live {
                        script.reply_after(
                            get,
                            &stamped(v),
                            lacks.is_some_and(|lacks| v == lacks + 1),
                        );
                    }
                }
                if lacks.is_none() && last == KEPT {
                    script.answer_leg(get, 0);
                } else {
                    script.hole_leg(get, 0);
                }
                get += 1;
            }
            let lost = losses.load(Ordering::SeqCst);
            if lacks.is_none() {
                let whole: Vec<u8> = (1..=PAST).collect();
                assert_eq!((delivered.lock().unwrap().clone(), lost), (whole, 0));
            } else {
                let most = 24 + 2 * live;
                assert!((20..=most).contains(&last), "waits no longer: {last}");
                assert_eq!(lost, 1, "the place each answer lost");
            }
        });
    }
}

/// A history whose publisher numbers its samples is heard whole before the live one that waits for it,
/// though it takes ten gets' times several times over, as each number that comes is one less to come. One whose
/// answer brings the same number on and on is waited for no longer than any other with no end. Turned red
/// by a wait counted from the live sample however the history goes on, or by one that starts anew with
/// every answer (`SourceState::waits_from`).
#[test]
fn a_numbered_history_is_heard_whole_however_long_it_takes() {
    const ROOM: usize = 1 << 20;
    const FROM: u64 = 1_000;
    const LAST: u32 = 200;
    let every_ms = get_timeout() / 4;
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());

    counting_where_silent((ROOM, 0), &options, |script, delivered, losses| {
        script.time_comes(FROM);
        script.callback(0)(&sample(LAST, LAST as u8).record());
        for sn in 0..LAST {
            script.time_comes(FROM + u64::from(sn + 1) * every_ms);
            script.reply(0, 0, &reply(sn, sn as u8));
            assert!(delivered.lock().unwrap().is_empty(), "held at {sn}");
        }
        script.answer_leg(0, 0);
        let whole: Vec<u8> = (0..=LAST as u8).collect();
        assert_eq!(*delivered.lock().unwrap(), whole);
        assert_eq!(losses.load(Ordering::SeqCst), 0);
    });

    counting_where_silent((ROOM, 0), &options, |script, delivered, _losses| {
        let heard = || delivered.lock().unwrap().contains(&(LAST as u8));
        script.time_comes(FROM);
        script.callback(0)(&sample(LAST, LAST as u8).record());
        let mut nth = 0;
        while !heard() && nth * every_ms < 20 * get_timeout() {
            nth += 1;
            script.time_comes(FROM + nth * every_ms);
            script.reply(0, 0, &reply(1, 1));
        }
        let limit = 10 * get_timeout() + every_ms;
        let most = limit + get_timeout() / 4 + every_ms;
        assert!((limit..=most).contains(&(nth * every_ms)), "answer {nth}");
        assert_eq!(*delivered.lock().unwrap(), [1, LAST as u8]);
    });
}

/// One whose publisher numbers nothing is heard whole where an answer brings it within ten gets' times, and
/// where it takes longer what is live is handed on then, after what came by then, and something is counted:
/// no time tells how many more are older than a live sample. So is it where the answer goes on past the
/// live one. Turned red by a wait that an older sample begins anew (`State::admit`), or by one that what
/// comes past a live sample does (`SourceState::waits_anew`).
#[test]
fn a_history_ordered_by_time_is_waited_for_ten_gets_times_of_an_answer() {
    const ROOM: usize = 1 << 20;
    const FROM: u64 = 1_000;
    const LAST: u8 = 40;
    const LONGER: u8 = 100;
    let every_ms = get_timeout() / 4;
    let options = AdvancedSubscriberOptions::new().with_history(HistoryConfig::new());

    counting_where_silent((ROOM, 0), &options, |script, delivered, losses| {
        script.time_comes(FROM);
        script.callback(0)(&stamped_live(LONGER).record());
        for v in 1..LONGER {
            script.time_comes(FROM + u64::from(v) * every_ms);
            script.reply(0, 0, &stamped(v));
        }
        script.answer_leg(0, 0);
        let handed = delivered.lock().unwrap().clone();
        let came = handed.len() as u8 - 1;
        assert!((LAST..=LAST + 2).contains(&came), "{handed:?}");
        let order: Vec<u8> = (1..=came).chain([LONGER]).collect();
        assert_eq!(handed, order, "what came by then, and what is live");
        assert_ne!(losses.load(Ordering::SeqCst), 0, "told of");
    });

    counting_where_silent((ROOM, 0), &options, |script, delivered, losses| {
        script.time_comes(FROM);
        script.callback(0)(&stamped_live(LAST).record());
        for v in 1..LAST {
            script.time_comes(FROM + u64::from(v) * every_ms);
            script.reply(0, 0, &stamped(v));
            assert!(delivered.lock().unwrap().is_empty(), "held at {v}");
        }
        script.answer_leg(0, 0);
        let whole: Vec<u8> = (1..=LAST).collect();
        assert_eq!(*delivered.lock().unwrap(), whole);
        assert_eq!(losses.load(Ordering::SeqCst), 0);
    });

    counting_where_silent((ROOM, 0), &options, |script, delivered, _losses| {
        const MET: u8 = 3;
        script.time_comes(FROM);
        script.callback(0)(&stamped_live(MET).record());
        let mut v = 0;
        while delivered.lock().unwrap().is_empty() && u64::from(v) * every_ms < 20 * get_timeout() {
            v += 1;
            script.time_comes(FROM + u64::from(v) * every_ms);
            script.reply(0, 0, &stamped(v));
        }
        let limit = 10 * get_timeout();
        let most = limit + get_timeout() / 4 + every_ms;
        assert!(
            (limit..=most).contains(&(u64::from(v) * every_ms)),
            "answer {v}"
        );
        assert_eq!(delivered.lock().unwrap()[..3], [1, 2, MET]);
    });
}

/// So does one past a hole, where the get that asks for it is answered on and on with nothing of its
/// publisher: the hole is told and it goes on. One whose hole fills goes on after all of it, however long
/// that takes, as each number that goes on is one less to wait for. Turned red by a wait that starts
/// anew with any answer, or by one counted from the hole's first sample (`SourceState::waits_from`).
#[test]
fn a_sample_past_a_hole_waits_ten_gets_times_since_its_source_last_went_on() {
    const LAST: u32 = 100;
    let every_ms = get_timeout() / 4;
    let options = || AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());

    let script = Script::new(1);
    let (_subscriber, delivered, misses) = recording(&script, options());
    script.callback(0)(&sample(0, 10).record());
    script.callback(0)(&sample(2, 12).record());
    let heard = || delivered.lock().unwrap().contains(&12);
    assert!(!heard(), "CONTROL: held for the hole");
    let mut nth = 0;
    while !heard() && nth * every_ms < 20 * get_timeout() {
        nth += 1;
        script.time_comes(nth * every_ms);
        script.reply(0, 0, &old_answered(nth));
    }
    let limit = 10 * get_timeout();
    let most = limit + get_timeout() / 4 + every_ms;
    assert!((limit..=most).contains(&(nth * every_ms)), "answer {nth}");
    assert_eq!(*misses.lock().unwrap(), [1]);

    let script = Script::new(1);
    let (_subscriber, delivered, misses) = recording(&script, options());
    script.callback(0)(&sample(0, 0).record());
    script.callback(0)(&sample(LAST, LAST as u8).record());
    for sn in 1..LAST {
        script.time_comes(u64::from(sn) * every_ms);
        script.reply(0, 0, &reply(sn, sn as u8));
    }
    let whole: Vec<u8> = (0..=LAST as u8).collect();
    assert_eq!(*delivered.lock().unwrap(), whole);
    assert!(misses.lock().unwrap().is_empty());
}

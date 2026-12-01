// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host against a scripted engine: an engine that records what is declared of it, hands the
//! test the callbacks it was given and lets the test say when a get's legs end. What the machine
//! decides is tested without an engine ([`super::super::state`]); what is tested here is what the
//! host does with it: the entities and the order they are declared and retracted in, the get each
//! trigger issues, what ends a get, and what a teardown stops.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Barrier, Mutex, Weak};
use std::time::Duration;

use wz_capi_port::cancellation::{CancellableFan, Canceller, FanCanceller, FanKey, TokenRef};
use wz_capi_port::IdentifiedLoan;
use wz_capi_port::{
    BatchStep, EntityOrder, EntityRow, FanoutError, FilterId, FilterPlane, FilteredPut,
    LivelinessSink, MatchId, MatchingSink, Refusal, ReplyCallback, SessionEngine, SubId,
    SubscriberSink, Tick, TickerId, WireKey,
};
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::declare_form::{InterestAsk, RetractionKey};
use wz_session_core::link::RxBytes;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::{PlainPutParams, PublishOptions};
use wz_session_core::query_options::{QueryOptions, QueryOptionsOf};
use wz_session_core::reply::{InboundReply, InboundReplyBody};
use wz_session_core::sample::{Sample, SourceInfo};
use wz_session_core::serde_codec::z_serialize;
use wz_session_core::session_tables::KEY_LOAN_WORDS;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::zid_hex::zid_to_zenoh_hex;

use super::super::options::{
    AdvancedSubscriberOptions, EntityForm, HistoryConfig, Kept, RecoveryConfig, SubscriberDetection,
};
use super::super::state::{Delivery, Miss, MissHandlers, OnSample, State};
use super::{
    Callbacks, Declarer, EngineSubscriber, EntityRole, GetRows, HostError, LentCore, Literal,
    RecoveryGet, Shared, SubscriberCore, TakenRow,
};
use crate::test_alloc::allocations;
use wz_capi_port::lodge::{ByFns, Lodging, Strong};

/// The zid the scripted session has, as the port hands it: padded to 16 bytes.
const ZID: [u8; 4] = [0xAB, 0xCD, 0xEF, 0x01];

/// What a subscription's sink mints.
type SampleFn = Box<dyn FnMut(&dyn wz_session_core::sink::SampleView) + Send>;

/// A subscriber with what its callbacks collected: the payloads delivered and the sizes of the
/// holes reported.
type Recorded = (EngineSubscriber, Arc<Mutex<Vec<u8>>>, Arc<Mutex<Vec<u32>>>);

/// One subscription the engine declared: its id, its keyexpr, its key on the wire and its sink.
type SubscriptionRecord = (
    SubId,
    String,
    WireKey,
    Arc<SubscriberSink>,
    Box<IdentifiedLoan>,
);

/// One liveliness subscription the engine declared: its id, its keyexpr, whether it asked for the
/// tokens already alive, and its sink.
type LivelinessRecord = (
    SubId,
    String,
    bool,
    Arc<LivelinessSink>,
    Box<IdentifiedLoan>,
);

/// One get the engine was asked: where, with what parameters, and its legs, each holding a share
/// of the get's one callback, as an engine whose legs are queries of their own counts them.
struct GetRecord {
    keyexpr: String,
    /// The parameters as the get sends them, the reply-keyexpr-any flag included.
    parameters: String,
    /// The parameters the host stated, which the flag rides beside rather than in.
    stated: String,
    destination: Locality,
    legs: Vec<Arc<Mutex<Option<Arc<ReplyCallback>>>>>,
    /// The key of the fan that cancels the get, when a token can.
    fan: Option<FanKey>,
}

/// An engine that records and hands over.
#[derive(Default)]
struct Script {
    /// What the fans it is attached to reach the script by.
    canceller: Option<&'static ScriptCanceller>,
    next: AtomicU64,
    now: AtomicU64,
    closed: AtomicBool,
    /// Whether the engine runs periodic jobs.
    no_tickers: AtomicBool,
    /// Whether the session has handed out every declaration id, so a subscription is refused.
    ids_spent: AtomicBool,
    /// How many legs a get is issued as.
    legs: Mutex<usize>,
    /// What was declared and retracted, in order.
    events: Mutex<Vec<String>>,
    subscriptions: Mutex<Vec<SubscriptionRecord>>,
    liveliness: Mutex<Vec<LivelinessRecord>>,
    /// The ids of the tokens declared, which a retraction is told apart by.
    tokens: Mutex<Vec<SubId>>,
    gets: Mutex<Vec<GetRecord>>,
    tickers: Mutex<Vec<(TickerId, u64, Tick)>>,
    /// A pause the next reader of the clock meets twice, set by a test that acts between the two.
    pause_now: Mutex<Option<Arc<Barrier>>>,
}

impl Script {
    fn new(legs: usize) -> Arc<Self> {
        Arc::new_cyclic(|this| {
            let script = Self {
                // One for the script's life, left to the process: a fan's canceller stands for
                // the whole process, and this one reaches nothing once the script is gone.
                canceller: Some(Box::leak(Box::new(ScriptCanceller(Weak::clone(this))))),
                ..Self::default()
            };
            *script.legs.lock().unwrap() = legs;
            script.next.store(100, Ordering::SeqCst);
            script
        })
    }

    /// The next id the script hands out, for every kind it records.
    fn take_id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::SeqCst)
    }

    fn event(&self, what: impl Into<String>) {
        self.events.lock().unwrap().push(what.into());
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }

    /// The `n`th subscription's callback, called as an engine calls it.
    fn callback(&self, n: usize) -> SampleFn {
        let sink = Arc::clone(&self.subscriptions.lock().unwrap()[n].3);
        Box::new(move |sample: &dyn wz_session_core::sink::SampleView| sink.call(sample))
    }

    fn get_count(&self) -> usize {
        self.gets.lock().unwrap().len()
    }

    /// Run the `n`th job started once, as an engine runs it: moved out of the table for the run,
    /// with the table unlocked, and back after it. Whether it goes on.
    fn tick(&self, n: usize) -> bool {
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
            callback.call(reply);
        }
    }

    /// End leg `leg` of get `get`: the engine drops its callback.
    fn end_leg(&self, get: usize, leg: usize) {
        let slot = Arc::clone(&self.gets.lock().unwrap()[get].legs[leg]);
        let callback = slot.lock().unwrap().take();
        drop(callback);
    }
}

impl wz_capi_port::KeyHolds for Script {
    fn release_keyexpr(&self, _row: wz_session_core::session_tables::KeyexprHandle) {}

    // The script declares no key (`acquire_keyexpr` above), so no hold reaches here.
    fn retain_keyexpr(
        &self,
        _row: wz_session_core::session_tables::KeyexprHandle,
    ) -> Result<(), wz_capi_port::HoldRefused> {
        Err(wz_capi_port::HoldRefused::Gone)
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
        self.tickers.lock().unwrap().push((id, period_ms, tick));
        Ok(id)
    }
    fn stop_ticker(&self, _id: TickerId) {
        self.event("stop ticker");
    }
}

/// The script as a fan's canceller reaches it: while it stands.
struct ScriptCanceller(Weak<Script>);

impl FanCanceller for ScriptCanceller {
    fn cancel_fan(&self, key: FanKey) {
        if let Some(script) = self.0.upgrade() {
            script.cancel_fan(key);
        }
    }
}

/// What a cancelled get undoes: the script forgets each leg of the gets the fan tagged, dropping
/// its callback, after letting go of its own lock.
impl FanCanceller for Script {
    fn cancel_fan(&self, key: FanKey) {
        let forgotten: Vec<Arc<ReplyCallback>> = self
            .gets
            .lock()
            .unwrap()
            .iter()
            .filter(|get| get.fan == Some(key))
            .flat_map(|get| {
                get.legs
                    .iter()
                    .filter_map(|slot| slot.lock().unwrap().take())
            })
            .collect();
        drop(forgotten);
    }
}

impl SessionEngine for Script {
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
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
    fn next_entity_id(&self) -> Option<u32> {
        u32::try_from(self.take_id()).ok()
    }
    fn next_peer(&self, _from: u64) -> Option<(u64, wz_capi_port::PeerIdentity)> {
        None
    }
    fn has_router_peer(&self) -> bool {
        false
    }
    fn publish_on_wire_all(
        &self,
        _keyexpr: &str,
        _wire: &WireKey,
        _payload: &[u8],
        _opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        Ok(0)
    }
    fn declare_entity_on_wire(
        &self,
        keyexpr: &str,
        wire: WireKey,
        _retraction: Option<RetractionKey>,
        order: EntityOrder,
    ) -> Result<wz_capi_port::Declared<EntityRow>, Refusal> {
        match order {
            EntityOrder::Subscriber { sink, .. } => {
                if self.ids_spent.load(Ordering::SeqCst) {
                    return Err(Refusal::NoEntityId);
                }
                let id = self.next_entity_id().ok_or(Refusal::NoEntityId)?;
                self.event(format!("declare subscriber {keyexpr}"));
                // The script's record keeps the text in a buffer of its own, which stays where it
                // is when the records move.
                let key = keyexpr.to_owned();
                let lent = wz_capi_port::KeyView::literal(&key);
                self.subscriptions.lock().unwrap().push((
                    id,
                    key,
                    wire,
                    Arc::new(sink),
                    Box::new(IdentifiedLoan::new(id)),
                ));
                Ok(wz_capi_port::Declared { id, key: lent }.by_id())
            }
            EntityOrder::Token => {
                let id = self.next_entity_id().ok_or(Refusal::NoEntityId)?;
                self.event(format!("declare token {keyexpr}"));
                self.tokens.lock().unwrap().push(id);
                Ok(wz_capi_port::Declared {
                    id: EntityRow::by_id(id),
                    key: wz_capi_port::KeyView::ABSENT,
                })
            }
            EntityOrder::LivelinessSubscriber { history, sink } => {
                let id = self.next_entity_id().ok_or(Refusal::NoEntityId)?;
                self.event(format!("declare liveliness {keyexpr}"));
                let key = keyexpr.to_owned();
                let lent = wz_capi_port::KeyView::literal(&key);
                self.liveliness.lock().unwrap().push((
                    id,
                    key,
                    history,
                    Arc::new(sink),
                    Box::new(IdentifiedLoan::new(id)),
                ));
                Ok(wz_capi_port::Declared { id, key: lent }.by_id())
            }
            // The script hosts no queryable, nor any kind another crate of the build adds.
            _ => Err(Refusal::NotBuilt),
        }
    }
    fn undeclare_entity(&self, row: EntityRow) {
        let id = row.as_id();
        let token = self.tokens.lock().unwrap().iter().any(|t| Some(*t) == id);
        if token {
            self.event("retract token");
            return;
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
        self.event(format!("retract {}", known.unwrap_or_default()));
    }
    fn entity_key(&self, row: EntityRow) -> wz_capi_port::KeyView {
        let Some(id) = row.as_id() else {
            return wz_capi_port::KeyView::ABSENT;
        };
        let found = self
            .subscriptions
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.0 == id)
            .map(|s| wz_capi_port::KeyView::literal(&s.1));
        found
            .or_else(|| {
                self.liveliness
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|s| s.0 == id)
                    .map(|s| wz_capi_port::KeyView::literal(&s.1))
            })
            .unwrap_or(wz_capi_port::KeyView::ABSENT)
    }
    unsafe fn key_of_loan(
        &self,
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> wz_capi_port::KeyView {
        // SAFETY: the caller's: the words are a standing record's box's.
        match unsafe { IdentifiedLoan::owner_of(words) } {
            wz_capi_port::LoanOwner::Entity(id) => self.entity_key(EntityRow::by_id(id)),
            // The script keeps no write filter's words.
            wz_capi_port::LoanOwner::Filter(_) => wz_capi_port::KeyView::ABSENT,
        }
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
    fn acquire_keyexpr(&self, _keyexpr: &str) -> Result<wz_capi_port::KeyHold, Refusal> {
        Err(Refusal::NotBuilt)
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
    ) -> Result<MatchId, Refusal> {
        Ok(0)
    }
    fn undeclare_matching_listener(&self, _id: MatchId) {}
    fn declare_write_filter(
        &self,
        _plane: FilterPlane,
        _keyexpr: &str,
        _wire: &WireKey,
        _ask: Option<InterestAsk<'_>>,
        _count_local: bool,
        _schema: Option<&[u8]>,
    ) -> Result<wz_capi_port::Declared<FilterId>, Refusal> {
        // The script keeps no write filter's key.
        Ok(wz_capi_port::Declared {
            id: 0,
            key: wz_capi_port::KeyView::ABSENT,
        })
    }
    // The script keeps no write filter's words nor its schema.
    fn filter_key_loan(
        &self,
        _id: FilterId,
    ) -> Option<core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>> {
        None
    }
    fn filter_facts(
        &self,
        _id: FilterId,
    ) -> Option<core::ptr::NonNull<[usize; wz_session_core::session_tables::FILTER_FACTS_WORDS]>>
    {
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
    fn put_plain_filtered(
        &self,
        _filter: FilterId,
        _payload: &[u8],
        _params: &PlainPutParams,
    ) -> FilteredPut {
        FilteredPut::NotPlain
    }
    fn keep_write_filter_plain(
        &self,
        _filter: FilterId,
        _plain: Option<(PlainPutParams, wz_session_core::session_tables::KeyexprRef)>,
    ) {
    }
    fn publish_filtered(
        &self,
        _filter: FilterId,
        _payload: &[u8],
        opts: Option<&PublishOptions>,
    ) -> FilteredPut {
        // The script keeps no write filter's key, and sends nothing, as its general publish does.
        match opts {
            Some(_) => FilteredPut::Sent(Ok(0)),
            None => FilteredPut::NotPlain,
        }
    }
    fn batch_all(&self, _step: BatchStep) -> usize {
        0
    }
    fn get_on_wire(
        &self,
        keyexpr: &str,
        _wire: &WireKey,
        opts: &QueryOptionsOf<'_>,
        fan: Option<&CancellableFan>,
        callback: ReplyCallback,
    ) -> Result<usize, Refusal> {
        // The script is what ends the legs a cancelled fan tagged, as an engine is.
        let tag = match fan {
            Some(fan) => {
                let canceller = self.canceller.expect("made by `Script::new`");
                let key = FanKey::serial();
                if !fan.attach(Canceller::Static(canceller), key) {
                    return Ok(0);
                }
                Some(key)
            }
            None => None,
        };
        // The get's callback goes with its last share: a get of no leg is over as this returns.
        let callback = Arc::new(callback);
        let mut legs = Vec::new();
        for _ in 0..*self.legs.lock().unwrap() {
            legs.push(Arc::new(Mutex::new(Some(Arc::clone(&callback)))));
        }
        let count = legs.len();
        self.event(format!("get {keyexpr}"));
        self.gets.lock().unwrap().push(GetRecord {
            keyexpr: keyexpr.to_owned(),
            parameters: String::from_utf8(opts.sent_parameters().unwrap_or_default().into_owned())
                .expect("parameters are text"),
            stated: String::from_utf8(opts.parameters.as_deref().unwrap_or_default().to_vec())
                .expect("parameters are text"),
            destination: opts.allowed_destination,
            legs,
            fan: tag,
        });
        Ok(count)
    }
}

fn engine(script: &Arc<Script>) -> Arc<dyn SessionEngine> {
    let engine: Arc<dyn SessionEngine> = script.clone();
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
        move |s: Delivery<'_>| d.lock().unwrap().push(s.view().payload()[0]),
        move |miss| m.lock().unwrap().push(miss.nb()),
    )
    .expect("the subscriber declares on the scripted engine");
    (subscriber, delivered, misses)
}

fn publisher_hex() -> String {
    zid_to_zenoh_hex(&[0x02])
}

/// Whether this build sweeps the sources that went away (`advanced-retention`), and so starts the
/// retention job beside what a test asks for.
fn sweeps() -> bool {
    cfg!(feature = "advanced-retention")
}

/// The events of `events` this build records: each one marked as the retention job's (`true`) is
/// left out of a build that starts no such job.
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
    callback(&sample(0, 10));
    callback(&sample(1, 11));
    callback(&sample(1, 99)); // a duplicate
    callback(&sample(4, 14)); // a forward gap of two
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 14]);
    assert_eq!(*misses.lock().unwrap(), [2]);
    assert_eq!(script.get_count(), 0, "no recovery was asked for");
}

/// A recovering subscriber that sees a gap asks the publisher's cache for the range, buffers what
/// arrived past the hole, and delivers it in order when the get is over.
#[test]
fn a_gap_asks_the_cache_and_the_get_ends_with_the_last_leg() {
    let script = Script::new(2);
    let options = AdvancedSubscriberOptions::new()
        .with_recovery(RecoveryConfig::new())
        .with_get_locality(Locality::SessionLocal)
        .with_query_timeout(Duration::from_millis(250));
    let (subscriber, delivered, misses) = recording(&script, options);

    let mut callback = script.callback(0);
    callback(&sample(0, 10));
    callback(&sample(3, 13));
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

    // The last leg ends: the get is over, so sn 2 is a miss and what was held delivers.
    script.end_leg(0, 1);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 13]);
    assert_eq!(*misses.lock().unwrap(), [1]);
    drop(subscriber);
}

/// A reply keyed outside the subscription is refused here, though `_anyke` invited it.
#[test]
fn a_reply_outside_the_subscription_is_dropped() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());
    let (_subscriber, delivered, _misses) = recording(&script, options);
    let mut callback = script.callback(0);
    callback(&sample(0, 10));
    callback(&sample(2, 12));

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
    callback(&sample(0, 10));
    callback(&sample(2, 12));
    assert_eq!(script.get_count(), 1);
    assert_eq!(*delivered.lock().unwrap(), [10, 12]);
    assert_eq!(*misses.lock().unwrap(), [1]);
}

/// Dropping the subscriber retracts the subscription, cancels the get in flight and delivers
/// nothing more: the callback the application gave may be freed the moment the handle is.
#[test]
fn a_teardown_cancels_the_get_and_the_ending_legs_deliver_nothing() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new());
    let (subscriber, delivered, misses) = recording(&script, options);
    let mut callback = script.callback(0);
    callback(&sample(0, 10));
    callback(&sample(2, 12));
    assert_eq!(script.get_count(), 1);

    drop(subscriber);
    assert_eq!(*delivered.lock().unwrap(), [10], "sn 2 was never flushed");
    assert!(misses.lock().unwrap().is_empty());
    // The engine's leg callback was dropped by the cancellation, and a late sample is refused.
    assert!(script.gets.lock().unwrap()[0].legs[0]
        .lock()
        .unwrap()
        .is_none());
    callback(&sample(3, 13));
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

/// What a test keeps of a subscriber it does not hold: its shared part, to read its gets.
type Part = Strong<Shared<Arc<dyn SessionEngine>>, ByFns>;

/// A recovering subscriber whose own sample callback undeclares it, handing it to `teardown`
/// inside the delivery of the sample whose payload is `at`; with what it delivered and its
/// shared part.
fn undeclaring(
    script: &Arc<Script>,
    at: u8,
    teardown: impl FnOnce(EngineSubscriber) + Send + 'static,
) -> (Arc<Mutex<Vec<u8>>>, Part) {
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let own: Arc<Mutex<Option<EngineSubscriber>>> = Arc::default();
    let (d, inside) = (Arc::clone(&delivered), Arc::clone(&own));
    let mut teardown = Some(teardown);
    let subscriber = EngineSubscriber::declare(
        &engine(script),
        "demo/data",
        AdvancedSubscriberOptions::new().with_recovery(RecoveryConfig::new()),
        move |s: Delivery<'_>| {
            let v = s.view().payload()[0];
            d.lock().unwrap().push(v);
            if v != at {
                return;
            }
            let taken = inside.lock().unwrap().take();
            if let (Some(subscriber), Some(teardown)) = (taken, teardown.take()) {
                teardown(subscriber);
            }
        },
    )
    .expect("the subscriber declares on the scripted engine");
    let part = subscriber.shared.clone();
    *own.lock().unwrap() = Some(subscriber);
    (delivered, part)
}

/// Whether every get of `part` is over: a get's fan stands on the token until its record is
/// dropped with its row, so no fan on the token is no record left.
fn no_get_stands(part: &Part) -> bool {
    part.token.active() == 0
}

/// A program that undeclares the subscriber inside a sample one of its gets recovered has its
/// call back: the teardown cancels the get and waits for none, and the get whose reply runs ends
/// as the call does. Turned red by a teardown that waits for the gets from inside a delivery
/// (`GetCancel`'s drop calling `cancel` there): it waits for the get whose reply it is inside of,
/// and the call never returns.
#[test]
fn an_undeclare_inside_a_recovered_sample_returns_and_the_get_ends_after_it() {
    let script = Script::new(1);
    let (delivered, part) = undeclaring(&script, 11, drop);
    let mut live = script.callback(0);
    live(&sample(0, 10));
    live(&sample(3, 13));
    assert_eq!(script.get_count(), 1, "the gap asks the cache");

    let on_reply = Arc::clone(&script);
    assert!(
        returns(move || on_reply.reply(0, 0, &reply(1, 11))),
        "the delivery that undeclares returns"
    );
    assert_eq!(*delivered.lock().unwrap(), [10, 11], "sn 3 waits for sn 2");
    assert!(part.is_closing());
    assert!(
        script.gets.lock().unwrap()[0].legs[0]
            .lock()
            .unwrap()
            .is_none(),
        "the teardown cancelled the get"
    );
    assert!(no_get_stands(&part), "the get ended as its call did");
}

/// A program that undeclares the subscriber inside a sample its get's end flushes has its call
/// back: the get that ends is the one whose end the teardown is inside of. Turned red by a get's
/// end that reaches the program with no mark of the machine held (`finish_get` locking it plainly):
/// the teardown then waits for that get's fan, which goes only after its end.
#[test]
fn an_undeclare_inside_a_sample_a_gets_end_flushes_returns() {
    let script = Script::new(1);
    let (delivered, part) = undeclaring(&script, 12, drop);
    let mut live = script.callback(0);
    live(&sample(0, 10));
    live(&sample(2, 12));
    assert_eq!(*delivered.lock().unwrap(), [10], "sn 2 waits for the hole");

    let ender = Arc::clone(&script);
    assert!(
        returns(move || ender.end_leg(0, 0)),
        "the end that flushes into the undeclare returns"
    );
    assert_eq!(*delivered.lock().unwrap(), [10, 12]);
    assert!(no_get_stands(&part));
}

/// A reply that passed its first look at the closing before a teardown made inside another
/// delivery, and waits for the machine behind it, delivers nothing once it has it. Turned red by a
/// delivery that reads the closing only before it takes the lock (`Shared::deliver`): the waiting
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
    live(&sample(0, 10));
    live(&sample(3, 13));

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
    assert!(no_get_stands(&part));
}

/// A teardown made outside every delivery waits until the call of a get that runs on another
/// thread has ended, and returns then. Turned red by a teardown that never waits
/// (`cancel_without_waiting` whatever the thread): it would return while the call still runs.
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
            let v = s.view().payload()[0];
            d.lock().unwrap().push(v);
            if v == 11 {
                // Inside the recovered sample's call until the test has seen the teardown wait.
                held.wait();
                held.wait();
            }
        },
    )
    .expect("the subscriber declares on the scripted engine");
    let part = subscriber.shared.clone();
    let mut live = script.callback(0);
    live(&sample(0, 10));
    live(&sample(3, 13));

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
    assert!(no_get_stands(&part));
}

/// A heartbeat beacon ahead of what was delivered asks for the bounded range.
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
    live(&sample(0, 10));
    live(&sample(1, 11));

    let mut beacon = Sample::new_put(
        format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
        z_serialize::<u32>(&4),
    );
    beacon.source_info = None;
    let mut heartbeat = script.callback(1);
    heartbeat(&beacon);
    assert_eq!(script.get_count(), 1);
    assert_eq!(script.gets.lock().unwrap()[0].parameters, "_sn=2..4;_anyke");
    script.reply(0, 0, &reply(2, 12));
    script.reply(0, 0, &reply(3, 13));
    script.reply(0, 0, &reply(4, 14));
    script.end_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12, 13, 14]);

    // A beacon at or behind the stream asks for nothing.
    heartbeat(&beacon);
    assert_eq!(script.get_count(), 1);
}

/// The retention sweep and the periodic re-ask are jobs of the engine, and what the tick does is
/// the machine's: the re-ask for each quiet source, the sweep of the ones nobody heard from. A
/// build without the sweep (`advanced-retention`) starts the re-ask alone and keeps the quiet
/// source, so its next sample past a gap asks for what it missed. Turned red, in the build without
/// the sweep, by a retention job started there.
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
    live(&sample(0, 10));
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
    live(&sample(7, 17));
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
    // The jobs end by themselves once what they work on is gone.
    assert!(!script.tick(periodic));
    if let Some(retention) = retention {
        assert!(!script.tick(retention));
    }
}

/// The subscriber's jobs are handed to the engine as plain functions, one static body of each kind,
/// over a weak count of the subscriber: no closure is made for them, and a run moves nothing out of
/// them. Turned red by a job made as a shared closure.
#[test]
fn the_subscribers_jobs_are_plain_functions_over_a_count_of_it() {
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
                .all(|(_, _, tick)| matches!(tick, Tick::Raw(_))),
            "each job is a plain function over its context"
        );
    }
    let last = script.tickers.lock().unwrap().len() - 1;
    assert!(
        script.tick(last),
        "the re-ask runs while the subscriber stands"
    );
    drop(subscriber);
    assert!(!script.tick(last), "and ends once it is gone");
}

/// An engine named by its own type hosts the same subscriber as the port's object does: the same
/// entities and jobs declared, and the same retracted when it is dropped.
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
    live(&sample(2, 12));
    assert!(
        delivered.lock().unwrap().is_empty(),
        "held while the history is out"
    );
    script.reply(0, 0, &reply(0, 10));
    script.reply(0, 0, &reply(1, 11));
    script.end_leg(0, 0);
    assert_eq!(*delivered.lock().unwrap(), [10, 11, 12]);
}

/// A publisher that appears after the subscriber joined has its cache recovered, through the
/// liveliness subscription that replays the tokens already alive.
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
    let sink = Arc::clone(&script.liveliness.lock().unwrap()[0].3);
    sink.call(LivelinessSample {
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
    sink.call(LivelinessSample {
        kind: LivelinessSampleKind::Delete,
        keyexpr: &token,
        token_id: 1,
    });
    assert_eq!(script.get_count(), 2);
}

/// The one reader of the `@adv` key refuses a key whose id part is missing or is not a number, and
/// neither the heartbeat arm nor the late-publisher arm asks anything for one; a numbered key asks
/// in each. Turned red by an arm that reads the key apart from the reader and accepts what it
/// refuses.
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
    let tokens = Arc::clone(&script.liveliness.lock().unwrap()[0].3);
    let mut heartbeat = script.callback(1);
    for keyexpr in &refused {
        tokens.call(LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: keyexpr.as_str(),
            token_id: 1,
        });
        let mut beacon = Sample::new_put(keyexpr.clone(), z_serialize::<u32>(&4));
        beacon.source_info = None;
        heartbeat(&beacon);
        assert_eq!(script.get_count(), asked, "{keyexpr} asks nothing");
    }
    // CONTROL: a key with a numbered id asks in each arm, each for a publisher of its own.
    let mut beacon = Sample::new_put(
        format!("demo/data/@adv/pub/{}/7/_", publisher_hex()),
        z_serialize::<u32>(&4),
    );
    beacon.source_info = None;
    heartbeat(&beacon);
    assert_eq!(
        script.get_count(),
        asked + 1,
        "the beacon asks for its range"
    );
    let numbered = format!("demo/data/@adv/pub/{}/8/_", publisher_hex());
    tokens.call(LivelinessSample {
        kind: LivelinessSampleKind::Put,
        keyexpr: &numbered,
        token_id: 2,
    });
    assert_eq!(script.get_count(), asked + 2, "the token asks its cache");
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
        &zid_to_zenoh_hex(id.zid()),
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
    impl Declarer<Arc<dyn SessionEngine>> for Aliased {
        fn entity(
            &self,
            engine: &Arc<dyn SessionEngine>,
            keyexpr: &str,
            role: EntityRole,
            order: EntityOrder,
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
    let mut core = SubscriberCore::<Arc<dyn SessionEngine>>::vacant();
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
            misses: MissHandlers::default(),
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
#[test]
fn each_entity_is_declared_in_its_own_role_by_the_declarer() {
    #[derive(Default)]
    struct Named(Mutex<Vec<(&'static str, String)>>);
    impl Named {
        fn note(&self, method: &'static str, keyexpr: &str) {
            self.0.lock().unwrap().push((method, keyexpr.to_owned()));
        }
    }
    impl Declarer<Arc<dyn SessionEngine>> for Named {
        fn entity(
            &self,
            engine: &Arc<dyn SessionEngine>,
            keyexpr: &str,
            role: EntityRole,
            order: EntityOrder,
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
    let mut core = SubscriberCore::<Arc<dyn SessionEngine>>::vacant();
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
            misses: MissHandlers::default(),
        },
        lent,
    )
    .expect("the subscriber declares by its declarer")
    .id();
    // SAFETY: the declaration wrote the subscriber in `place`, which is read out of it once.
    drop(unsafe { place.assume_init_read() });
    let token = crate::advanced_ke::subscriber_adv_ke(
        "demo/data",
        &zid_to_zenoh_hex(id.zid()),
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
    impl Declarer<Arc<dyn SessionEngine>> for ThirdRefused {
        fn entity(
            &self,
            engine: &Arc<dyn SessionEngine>,
            keyexpr: &str,
            role: EntityRole,
            order: EntityOrder,
        ) -> Result<EntityRow, HostError> {
            if self.0.fetch_add(1, Ordering::SeqCst) == 2 {
                return Err(HostError::Refused("the third entity is refused"));
            }
            Declarer::entity(&Literal, engine, keyexpr, role, order)
        }
    }
    let declarer = ThirdRefused::default();
    let given = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<dyn SessionEngine>>::vacant();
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
            misses: MissHandlers::default(),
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
        Err(HostError::Refused(_))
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

/// A subscriber whose shared part the heap has no room for is refused as that, and the callback it
/// was handed is let go of with the refusal. Turned red by a declaration that answers the heap's
/// refusal by ending the program, or that keeps the callback past it.
#[test]
fn a_subscriber_the_heap_has_no_room_for_is_refused() {
    let script = Script::new(1);
    let engine = engine(&script);
    let held = Arc::new(());
    let in_callback = Arc::clone(&held);
    let shared = core::alloc::Layout::new::<
        core::mem::MaybeUninit<Lodging<super::Shared<Arc<dyn SessionEngine>>, ByFns>>,
    >();
    let refused = crate::test_alloc::refusing(shared, || {
        EngineSubscriber::declare(
            &engine,
            "demo/data",
            AdvancedSubscriberOptions::new(),
            move |_| assert!(Arc::strong_count(&in_callback) > 0),
        )
    });
    assert_eq!(refused.err(), Some(HostError::NoRoom));
    assert_eq!(Arc::strong_count(&held), 1, "the callback was let go of");
    let declared = EngineSubscriber::declare(
        &engine,
        "demo/data",
        AdvancedSubscriberOptions::new(),
        |_| {},
    );
    assert!(declared.is_ok(), "CONTROL: a heap with room declares it");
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
) -> Strong<super::Shared<Arc<dyn SessionEngine>>, ByFns> {
    shared_on_key(script, delivered, "demo/data")
}

/// [`shared_on`] subscribing to `base`.
fn shared_on_key(
    script: &Arc<Script>,
    delivered: &Arc<Mutex<Vec<u8>>>,
    base: &str,
) -> Strong<super::Shared<Arc<dyn SessionEngine>>, ByFns> {
    shared_on_rows(script, delivered, base, TestRows::leaked().rows())
}

/// The rows a test lends its subscriber's gets, as a host lends its session's: a table of
/// [`TEST_ROWS`] places, each taken under its flag and given back by dropping its record there.
struct TestRows {
    taken: [AtomicBool; TEST_ROWS],
    places: [std::cell::UnsafeCell<std::mem::MaybeUninit<RecoveryGet>>; TEST_ROWS],
}

/// The rows of a [`TestRows`].
const TEST_ROWS: usize = 4;

// SAFETY: a place is written only by the one that took its flag, and read by the get it holds.
unsafe impl Sync for TestRows {}

impl TestRows {
    /// A table with every row free, standing for the rest of the process, as a session's rows
    /// stand for its subscribers.
    fn leaked() -> &'static Self {
        Box::leak(Box::new(Self {
            taken: std::array::from_fn(|_| AtomicBool::new(false)),
            places: std::array::from_fn(|_| {
                std::cell::UnsafeCell::new(std::mem::MaybeUninit::uninit())
            }),
        }))
    }

    /// The table as a subscriber's rows.
    fn rows(&'static self) -> GetRows<Arc<dyn SessionEngine>> {
        // SAFETY: `take_test_row` writes a record whole in a place whose flag it took, or hands it
        // back; `give_back_test_row` drops it there and frees the flag, once, as it asserts; the
        // table stands for the process, and its flags are atomic.
        unsafe {
            GetRows::lent(
                take_test_row,
                give_back_test_row,
                std::ptr::from_ref(self).cast::<std::ffi::c_void>(),
            )
        }
    }

    /// How many rows hold a get.
    fn taken(&self) -> usize {
        self.taken
            .iter()
            .filter(|taken| taken.load(Ordering::SeqCst))
            .count()
    }
}

/// [`TestRows::rows`]' take: the first free place, the record written there.
fn take_test_row(
    context: *const std::ffi::c_void,
    _engine: &Arc<dyn SessionEngine>,
    record: RecoveryGet,
) -> Option<TakenRow> {
    // SAFETY: the context is a table that stands for the process (`TestRows::rows`).
    let table = unsafe { &*context.cast::<TestRows>() };
    let at = table.taken.iter().position(|taken| {
        taken
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    })?;
    let place = table.places[at].get().cast::<RecoveryGet>();
    // SAFETY: the place's flag was taken just above, so nothing else writes or reads it.
    unsafe { place.write(record) };
    let record = std::ptr::NonNull::new(place).expect("a place of the table");
    Some(TakenRow {
        record,
        row: record.cast(),
    })
}

/// [`TestRows::rows`]' give-back: the record dropped in its place, and the place's flag freed.
///
/// # Safety
/// `row` is a place [`take_test_row`] wrote a record in.
unsafe fn give_back_test_row(
    context: *const std::ffi::c_void,
    row: std::ptr::NonNull<std::ffi::c_void>,
) {
    // SAFETY: as `take_test_row`'s.
    let table = unsafe { &*context.cast::<TestRows>() };
    let at = table
        .places
        .iter()
        .position(|place| place.get().cast::<std::ffi::c_void>() == row.as_ptr())
        .expect("a place of the table");
    // SAFETY: the caller's: the place holds a record, dropped once, here.
    unsafe { row.cast::<RecoveryGet>().as_ptr().drop_in_place() };
    assert!(
        table.taken[at].swap(false, Ordering::SeqCst),
        "a row is given back once"
    );
}

/// [`shared_on_key`] keeping its gets' records in `rows`.
fn shared_on_rows(
    script: &Arc<Script>,
    delivered: &Arc<Mutex<Vec<u8>>>,
    base: &str,
    rows: GetRows<Arc<dyn SessionEngine>>,
) -> Strong<super::Shared<Arc<dyn SessionEngine>>, ByFns> {
    let d = Arc::clone(delivered);
    let on_sample = OnSample::boxed(Box::new(move |s: Delivery<'_>| {
        d.lock().unwrap().push(s.view().payload()[0])
    }));
    let handle = Arc::downgrade(&engine(script));
    let base_keyexpr = super::fixed_key(base).expect("a key a session stores");
    let make = |place: core::ptr::NonNull<super::Shared<Arc<dyn SessionEngine>>>| {
        // SAFETY: the place is the box's, valid for one `Shared`, holding none, never moved.
        unsafe {
            super::Shared::write_in(
                place,
                handle,
                rows,
                // Written in its lock as the host writes it: retransmitting, the startup get in
                // flight, no bound on the samples held back for it.
                |cell| {
                    State::write_in(
                        cell,
                        on_sample,
                        MissHandlers::default(),
                        true,
                        1,
                        usize::MAX,
                    )
                },
                base_keyexpr,
                Locality::SessionLocal,
                1_000,
            );
        }
    };
    // SAFETY: `make` makes the whole shared part in the place it is handed.
    unsafe { Strong::try_boxed_own_in(make) }.expect("the test's heap")
}

/// A get's record lies in a row its host lends from its issue until the get is over: one row is
/// taken while its leg stands, and the leg's end gives it back and lets go of the subscriber.
/// Turned red by an end that leaves its row taken (`end_get`'s give-back), or by a get that keeps
/// no row.
#[test]
fn a_get_lies_in_a_row_its_host_lends_until_it_is_over() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let table = TestRows::leaked();
    let shared = shared_on_rows(&script, &delivered, "demo/data", table.rows());

    super::issue_get(
        &shared,
        "demo/data/@adv/**",
        &QueryOptions::get(),
        super::Finish::History,
    );
    assert_eq!(script.get_count(), 1, "the get is asked of the engine");
    assert_eq!(table.taken(), 1, "its record lies in one row");
    assert_eq!(shared.token.active(), 1, "its fan stands on the token");

    script.end_leg(0, 0);
    assert_eq!(table.taken(), 0, "the get's end gave its row back");
    assert_eq!(shared.token.active(), 0, "the fan went with the row");
    assert_eq!(
        Strong::strong_count(&shared),
        1,
        "the callback let go of the subscriber"
    );
}

/// A get the engine ends inside its own issue (one that reached nobody) keeps its row until the
/// issue returns, which gives it back: the fan the engine was handed stands for the whole call.
/// Turned red by an issue that does not give back a row its get's end left to it, or by a row
/// given back twice (the table's give-back asserts it).
#[test]
fn a_get_ended_inside_its_issue_gives_its_row_back_as_the_issue_returns() {
    let script = Script::new(0);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let table = TestRows::leaked();
    let shared = shared_on_rows(&script, &delivered, "demo/data", table.rows());

    super::issue_get(
        &shared,
        "demo/data/@adv/**",
        &QueryOptions::get(),
        super::Finish::History,
    );
    assert_eq!(script.get_count(), 1, "the get was asked");
    assert_eq!(
        table.taken(),
        0,
        "the issue gave the row back as it returned"
    );
    assert_eq!(shared.token.active(), 0, "the fan went with the row");
    assert_eq!(
        Strong::strong_count(&shared),
        1,
        "the callback let go of the subscriber"
    );
}

/// A subscriber whose host lends no rows keeps each get's record in a box, dropped at the get's
/// end with its fan. Turned red by a boxed give-back that does not drop the record (its fan stays
/// on the token).
#[test]
fn a_subscriber_whose_host_lends_no_rows_keeps_each_get_in_a_box() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let shared = shared_on_rows(&script, &delivered, "demo/data", GetRows::boxed());

    super::issue_get(
        &shared,
        "demo/data/@adv/**",
        &QueryOptions::get(),
        super::Finish::History,
    );
    assert_eq!(
        shared.token.active(),
        1,
        "the boxed get's fan stands on the token"
    );
    script.end_leg(0, 0);
    assert_eq!(shared.token.active(), 0, "the box went with its fan");
    assert_eq!(
        Strong::strong_count(&shared),
        1,
        "the callback let go of the subscriber"
    );
}

/// A get's row, its fan's registration, its one callback, a reply keyed outside the subscription
/// and the get's end take no memory: the end leaves the row to the issue still under way, whose
/// return gives it back, drops the fan from the token and lets go of the count of the subscriber
/// the callback held. Turned red by an end that gives its row back while its issue runs.
#[test]
fn a_get_its_callback_and_its_end_take_no_memory() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let table = TestRows::leaked();
    let shared = shared_on_rows(&script, &delivered, "demo/data", table.rows());
    let engine = engine(&script);
    let outside = InboundReply {
        keyexpr_literal: "other/data".into(),
        ..reply(0, 10)
    };

    let before = allocations();
    let record = RecoveryGet {
        owner: Strong::as_raw(&shared),
        finish: Some(super::Finish::History),
        fan: CancellableFan::new(),
        row: std::ptr::null_mut(),
        one_done: AtomicBool::new(false),
    };
    let Some(taken) = shared.rows.take(&engine, record) else {
        panic!("a table with every row free takes the get");
    };
    let record = taken.record;
    // SAFETY: the row was taken just above, and nothing else reaches it yet; the token lies in
    // `shared`, which outlives the get, and the fan lies in the row, which stands until it goes
    // back below.
    let registered = unsafe {
        (*record.as_ptr()).row = taken.row.as_ptr();
        (*record.as_ptr())
            .fan
            .register(TokenRef::placed(&shared.token))
    };
    // SAFETY: the record lies in a row taken for a get of `shared`, and its callback is made once.
    let callback = unsafe { super::get_callback(&shared, record) };
    callback.call(&outside);
    let active = shared.token.active();
    drop(callback);
    let left_to_the_issue = table.taken();
    // SAFETY: the issue's half of the handshake, as `issue_get` makes it after the engine returns.
    unsafe {
        if super::other_done(record) {
            super::give_back_row::<Arc<dyn SessionEngine>>(record);
        }
    }
    let during = allocations() - before;

    assert!(registered, "a token not cancelling takes the fan");
    assert_eq!(active, 1, "the fan stands on the token while the get does");
    assert_eq!(
        left_to_the_issue, 1,
        "the get's end leaves its row to the issue still under way"
    );
    assert_eq!(table.taken(), 0, "the issue's return gave the row back");
    assert_eq!(during, 0, "asking and ending a get allocates nothing");
    assert_eq!(
        shared.token.active(),
        0,
        "the row's give-back dropped its fan"
    );
    assert_eq!(
        Strong::strong_count(&shared),
        1,
        "the callback let go of the subscriber"
    );
    assert!(
        delivered.lock().unwrap().is_empty(),
        "a reply keyed outside is dropped"
    );
}

/// The subscriber's own subscription callback is made over a count of it and takes no memory;
/// the engine letting the callback go lets the count go.
#[test]
fn the_subscribers_own_callback_takes_no_memory_and_holds_it() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let shared = shared_on(&script, &delivered);

    let before = allocations();
    let sink = super::own_sink(&shared, super::on_live::<Arc<dyn SessionEngine>>);
    let during = allocations() - before;

    assert_eq!(during, 0, "the callback allocates nothing");
    assert_eq!(
        Strong::strong_count(&shared),
        2,
        "the callback holds the subscriber"
    );
    drop(sink);
    assert_eq!(
        Strong::strong_count(&shared),
        1,
        "its drop let the subscriber go"
    );
}

/// With every row its host lends holding a get, a get asked is over before it starts: nothing is
/// asked of the engine and its end runs at once, which hands on what the history held back.
/// Turned red by an issue that runs no finish for a get it found no row for.
#[test]
fn a_get_past_the_sessions_bound_ends_at_once() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let table = TestRows::leaked();
    let shared = shared_on_rows(&script, &delivered, "demo/data", table.rows());
    assert!(
        shared.lock().handle_live(&sample(0, 10), 1).is_none(),
        "a live sample during the history asks nothing"
    );
    assert!(
        delivered.lock().unwrap().is_empty(),
        "a live sample is held while the history is in flight"
    );
    for taken in &table.taken {
        taken.store(true, Ordering::SeqCst);
    }

    super::issue_get(
        &shared,
        "demo/data/@adv/**",
        &QueryOptions::get(),
        super::Finish::History,
    );

    assert_eq!(script.get_count(), 0, "no get is asked of the engine");
    assert_eq!(
        *delivered.lock().unwrap(),
        [10],
        "the history's end handed on what it held"
    );
}

/// The parameters of a history get are written where the caller keeps them and lent to the get's
/// options with the reply-keyexpr-any flag, which the get writes after them: nothing is allocated,
/// and the get sends the selector the owned spelling builds.
#[test]
fn a_history_gets_parameters_are_lent_and_take_no_memory() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let shared = shared_on(&script, &delivered);

    let before = allocations();
    let parameters = super::GetParameters::history(Some(4), Some(Duration::from_millis(1_500)));
    let opts = super::get_options(&shared, &parameters);
    let parts = opts.query_parts();
    let lent = (
        parts.parameters.as_ptr(),
        parts.parameters.len(),
        parts.anyke,
    );
    let during = allocations() - before;

    assert_eq!(during, 0, "the parameters and the options allocate nothing");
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
        opts.sent_parameters().as_deref(),
        Some(
            crate::advanced_subscriber::plans::history_selector(
                Some(4),
                Some(Duration::from_millis(1_500))
            )
            .as_bytes()
        ),
    );
}

/// The keys of a history get and of a source's get are written where the issuer keeps them: no
/// memory is taken, and each is the text the owned spelling builds.
#[test]
fn a_gets_key_is_written_in_place_and_takes_no_memory() {
    let before = allocations();
    let history = super::history_key("demo/data");
    let recovery = super::recovery_key("demo/data", &[0x02], 7);
    let during = allocations() - before;

    assert_eq!(during, 0, "writing a get's key allocates nothing");
    assert_eq!(
        history.finish().ok(),
        Some(crate::advanced_ke::history_get_ke("demo/data").as_str())
    );
    assert_eq!(
        recovery.finish().ok(),
        Some(crate::advanced_ke::recovery_get_ke("demo/data", &publisher_hex(), 7).as_str())
    );
}

/// Every get of a subscriber takes the one path, its key as data: the history's key, a source's
/// cache key and a token's own key, each with the parameters it is handed.
///
/// # Control
///
/// An arm of `ask` that writes another arm's key, or that drops the parameters, reds the list.
#[test]
fn every_get_is_asked_on_the_key_its_data_names() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let shared = shared_on(&script, &delivered);
    let parameters = super::GetParameters::history(Some(2), None);
    for on in [
        super::GetOn::History,
        super::GetOn::Source(&[0x02], 7),
        super::GetOn::Token("demo/data/@adv/pub/token"),
    ] {
        super::ask(&shared, on, &parameters, super::Finish::History);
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
#[test]
fn a_history_get_whose_key_does_not_fit_ends_at_once() {
    let script = Script::new(1);
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let base = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES);
    let shared = shared_on_key(&script, &delivered, &base);
    let mut live = sample(0, 10);
    live.keyexpr = base.clone();
    assert!(
        shared.lock().handle_live(&live, 1).is_none(),
        "a live sample during the history asks nothing"
    );
    assert!(
        delivered.lock().unwrap().is_empty(),
        "a live sample is held while the history is in flight"
    );

    super::ask(
        &shared,
        super::GetOn::History,
        &super::GetParameters::history(None, None),
        super::Finish::History,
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
        .store(u64::from(sample.view().payload()[0]), Ordering::SeqCst);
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
    let mut state = unsafe {
        State::delivering_to(
            OnSample::lent(seen_sample, context, Some(seen_drop)),
            MissHandlers::lent(seen_miss, context, Some(seen_drop)),
        )
    };
    let during = allocations() - before;
    assert_eq!(during, 0, "lent callbacks allocate nothing");

    let r = Arc::clone(&registered);
    let second = state.miss_handlers().register(Box::new(move |miss: Miss| {
        r.lock().unwrap().push(miss.nb());
    }));
    assert_ne!(second, 0, "the lent listener keeps its own id");
    assert!(state.handle_live(&sample(0, 10), 1).is_none());
    assert!(state.handle_live(&sample(2, 12), 2).is_none());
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
    assert!(state.handle_live(&sample(4, 14), 3).is_none());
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
    let key = super::fixed_key("demo/data");
    let during = allocations() - before;
    assert_eq!(during, 0, "keeping the key allocates nothing");
    assert_eq!(key.map(|key| key.prefix() == "demo/data"), Some(true));

    let script = Script::new(1);
    let long = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES + 1);
    let refused = EngineSubscriber::declare(
        &engine(&script),
        long.as_str(),
        AdvancedSubscriberOptions::new(),
        |_| {},
    );
    assert!(matches!(refused, Err(HostError::Refused(_))));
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
/// after the last of its handle, the engine's callbacks and jobs, and a miss listener's weak count
/// let go of it; one refused before the part is made gives it back at once, with nothing declared.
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
    let mut core = SubscriberCore::<Arc<dyn SessionEngine>>::vacant();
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
            misses: MissHandlers::default(),
        },
        lent,
    )
    .expect("the subscriber declares in the lent place");
    let listener = subscriber.sample_miss_listener(|_| {});
    // SAFETY: the declaration wrote the subscriber in `place`, which is read out of it once.
    drop(unsafe { place.assume_init_read() });
    assert_eq!(
        given.load(Ordering::SeqCst),
        0,
        "the engine's callbacks and jobs still hold the part"
    );
    drop(script);
    assert_eq!(
        given.load(Ordering::SeqCst),
        0,
        "the listener's weak count keeps the place"
    );
    drop(listener);
    assert_eq!(given.load(Ordering::SeqCst), 1, "the place goes back once");

    let refused_back = AtomicU64::new(0);
    let mut refused_core = SubscriberCore::<Arc<dyn SessionEngine>>::vacant();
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
            misses: MissHandlers::default(),
        },
        lent,
    );
    assert!(matches!(refused, Err(HostError::HistoryBoundZero { .. })));
    assert_eq!(refused_back.load(Ordering::SeqCst), 1, "given back at once");
    assert!(script.events().is_empty(), "nothing was declared");
}

/// A subscriber declared in a place its host gives is written there and handed back as that
/// place, and one refused after its first declaration leaves the place as it found it. Turned red
/// by a declaration that makes the subscriber elsewhere and moves it in, or a refusal that writes
/// the place.
#[test]
fn a_subscriber_is_declared_in_the_place_its_host_gives() {
    let given = AtomicU64::new(0);
    let mut core = SubscriberCore::<Arc<dyn SessionEngine>>::vacant();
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
            misses: MissHandlers::default(),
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
    let mut refused_core = SubscriberCore::<Arc<dyn SessionEngine>>::vacant();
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
    let size = core::mem::size_of::<EngineSubscriber>();
    let mut refused_place = core::mem::MaybeUninit::<EngineSubscriber>::uninit();
    // SAFETY: the place is valid for `size` bytes, written here so they can be read back.
    unsafe {
        refused_place
            .as_mut_ptr()
            .cast::<u8>()
            .write_bytes(0xA5, size)
    };
    let refused = EngineSubscriber::declare_in(
        &mut refused_place,
        &engine(&script),
        "demo/data",
        &AdvancedSubscriberOptions::new()
            .with_recovery(RecoveryConfig::new().with_periodic_queries(Duration::from_millis(500))),
        &Literal,
        Callbacks {
            on_sample: OnSample::boxed(Box::new(|_: Delivery<'_>| {})),
            misses: MissHandlers::default(),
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
    // SAFETY: every byte of the place was written above and the refusal wrote none.
    let bytes = unsafe { core::slice::from_raw_parts(refused_place.as_ptr().cast::<u8>(), size) };
    assert!(
        bytes.iter().all(|&byte| byte == 0xA5),
        "a refusal leaves the place unwritten"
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

/// The late-publisher subscription's callback is the engine's plain form over a count of the
/// subscriber, so declaring it takes no closure of its own, and the engine letting it go lets go
/// of the count.
#[test]
fn the_late_publisher_callback_is_a_count_of_the_subscriber() {
    let script = Script::new(1);
    let options = AdvancedSubscriberOptions::new()
        .with_history(HistoryConfig::new().detect_late_publishers());
    let subscriber = EngineSubscriber::declare(&engine(&script), "demo/data", options, |_| {})
        .expect("a late-publisher subscriber declares");
    let held = Strong::strong_count(&subscriber.shared);
    let sink = script.liveliness.lock().unwrap().remove(0).3;
    assert!(
        matches!(*sink, LivelinessSink::Plain(_)),
        "the callback is the plain form, which allocates no closure"
    );
    drop(sink);
    assert_eq!(
        Strong::strong_count(&subscriber.shared),
        held - 1,
        "letting the callback go let go of its count"
    );
}

/// A role names the plane an engine that refuses its entity as not built lacks: the two
/// subscriptions the subscriber plane, the late publishers' subscription and the token the
/// liveliness plane. Turned red by a role mapped to the other plane's words, which a refusal then
/// reports as the wrong missing plane.
#[test]
fn an_entity_role_names_the_plane_its_refusal_lacks() {
    for role in [EntityRole::Subscriber, EntityRole::Heartbeat] {
        assert_eq!(role.plane(), "the engine has no subscribers");
    }
    for role in [EntityRole::LatePublishers, EntityRole::Token] {
        assert_eq!(role.plane(), "the engine has no liveliness plane");
    }
    assert_eq!(
        HostError::of(EntityRole::Token.plane())(Refusal::NotBuilt),
        HostError::Refused("the engine has no liveliness plane")
    );
}

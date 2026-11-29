use super::*;

use wz_session_core::zid_hex::zid_to_zenoh_hex;

/// A plane that records, in order, what the composite asks of it and what
/// it lets go of — so the ORDER the composite declares its entities in and
/// retracts them in is read off a witness and not off the code.
struct RecordingPlane {
    events: Arc<std::sync::Mutex<Vec<String>>>,
    /// `stamps` as the plane answers it, so a test can refuse timestamps
    /// without a node clock.
    stamps: bool,
    /// The ticks the composite handed the plane's timer, so a test can be the clock.
    ticks: std::sync::Mutex<Vec<Arc<dyn Fn() -> bool + Send + Sync>>>,
    /// The next word `order_stamp` answers, counting up, for a plane that orders the stamps of
    /// its session itself; `None` carries the proposal, as the default does. The word
    /// `u64::MAX` is refused, as a session with no time left refuses it.
    order_from: Option<std::sync::atomic::AtomicU64>,
    /// The time word and the sequence number of each sample sent, in order.
    stamped: std::sync::Mutex<Vec<(Option<u64>, Option<u32>)>>,
    /// The kind and the payload's length of each sample sent, in order.
    sent: std::sync::Mutex<Vec<(SampleKind, usize)>>,
    /// The node clock the plane answers with; `NodeHlc::disabled()` unless a test gives one.
    node: NodeHlc,
    /// The bytes of the ring the session keeps its caches in; `None` keeps them on the heap.
    ring: Option<usize>,
    /// The entity whose declaration the plane refuses: `"cache"`, `"token"` or `"beacon"`.
    refuses: Option<&'static str>,
    /// Whether the cache's queryable keeps a clone of the samples, as a queryable's row holds its
    /// handler while a call of it runs past the retraction.
    keeps_store: bool,
    /// The samples the cache's queryable kept, when it keeps them.
    kept: std::sync::Mutex<Option<CacheStore>>,
}

/// A handle that writes its own name when it is dropped.
struct Named {
    events: Arc<std::sync::Mutex<Vec<String>>>,
    name: &'static str,
}

impl Drop for Named {
    fn drop(&mut self) {
        self.events
            .lock()
            .unwrap()
            .push(format!("drop {}", self.name));
    }
}

impl RecordingPlane {
    fn new(stamps: bool) -> Self {
        Self {
            events: Arc::new(std::sync::Mutex::new(Vec::new())),
            stamps,
            ticks: std::sync::Mutex::new(Vec::new()),
            order_from: None,
            stamped: std::sync::Mutex::new(Vec::new()),
            sent: std::sync::Mutex::new(Vec::new()),
            node: NodeHlc::disabled(),
            ring: None,
            refuses: None,
            keeps_store: false,
            kept: std::sync::Mutex::new(None),
        }
    }

    /// A plane whose cache's queryable keeps a clone of the samples it answers from.
    fn keeping_store() -> Self {
        Self {
            keeps_store: true,
            ..Self::new(true)
        }
    }

    /// A plane that refuses to declare `entity`.
    fn refusing(entity: &'static str) -> Self {
        Self {
            refuses: Some(entity),
            ..Self::new(true)
        }
    }

    /// `entity` declared, or refused when the plane refuses it.
    fn declared(&self, entity: &'static str) -> Result<Named, AdvancedPublisherError> {
        if self.refuses == Some(entity) {
            self.events.lock().unwrap().push(format!("refuse {entity}"));
            return Err(AdvancedPublisherError::Plane { entity, code: -1 });
        }
        Ok(self.handle(entity))
    }

    /// `handle` handed back to be retracted: written, then let go of.
    fn retracted(&self, handle: Named) {
        self.events
            .lock()
            .unwrap()
            .push(format!("retract {}", handle.name));
        drop(handle);
    }

    /// A plane whose session keeps its caches in a ring of `span` bytes.
    fn with_ring(span: usize) -> Self {
        Self {
            ring: Some(span),
            ..Self::new(true)
        }
    }

    /// A plane that orders its session's stamps itself, from `word` up.
    fn ordering_from(word: u64) -> Self {
        Self {
            order_from: Some(std::sync::atomic::AtomicU64::new(word)),
            ..Self::new(true)
        }
    }

    /// A plane over the node clock `node`.
    fn over_node(node: NodeHlc) -> Self {
        Self {
            node,
            ..Self::new(true)
        }
    }

    /// The time word and sequence number of each sample sent, in order.
    fn stamped(&self) -> Vec<(Option<u64>, Option<u32>)> {
        self.stamped.lock().unwrap().clone()
    }

    fn handle(&self, name: &'static str) -> Named {
        self.events.lock().unwrap().push(format!("declare {name}"));
        Named {
            events: Arc::clone(&self.events),
            name,
        }
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }

    /// The publisher every declaration on this plane is answered with, from a plane held by
    /// value or through an `Arc` alike.
    fn declared_publisher(&self) -> DeclaredPublisher<Named> {
        DeclaredPublisher {
            handle: self.handle("publisher"),
            eid: 7,
        }
    }

    /// Run the beacon's tick once, as the plane's timer would at the end of a period.
    #[cfg(feature = "ext-pubsub-sample-miss-detection")]
    fn tick(&self) -> bool {
        let tick = Arc::clone(
            self.ticks
                .lock()
                .unwrap()
                .last()
                .expect("a timer was started"),
        );
        tick()
    }
}

impl AdvancedPublisherPlane for RecordingPlane {
    type Publisher = Named;
    type Queryable = Named;
    type Token = Named;
    type Beacon = Named;
    type Timer = Named;

    fn node_hlc(&self) -> &NodeHlc {
        // The plane's one clock, held for its life: a fresh clock per call would be the
        // duplicate-`ID` defect the node clock exists to remove.
        &self.node
    }

    fn stamps(&self) -> bool {
        self.stamps
    }

    fn order_stamp(&self, proposed: u64) -> Result<u64, PublishError> {
        match &self.order_from {
            Some(next) => match next.fetch_add(1, Ordering::SeqCst) {
                u64::MAX => Err(PublishError::TimestampExhausted),
                word => Ok(word),
            },
            None => Ok(proposed),
        }
    }

    fn declare_publisher(
        &mut self,
        _keyexpr: &str,
        _options: PublishOptions,
    ) -> Result<DeclaredPublisher<Named>, AdvancedPublisherError> {
        Ok(self.declared_publisher())
    }

    fn declare_cache_queryable(
        &self,
        keyexpr: &str,
        store: &CacheStore,
    ) -> Result<Named, AdvancedPublisherError> {
        self.events.lock().unwrap().push(format!("on {keyexpr}"));
        if self.keeps_store {
            *self.kept.lock().unwrap() = Some(store.clone());
        }
        self.declared("cache")
    }

    fn declare_token(&self, keyexpr: &str) -> Result<Named, AdvancedPublisherError> {
        self.events.lock().unwrap().push(format!("on {keyexpr}"));
        self.declared("token")
    }

    fn declare_beacon(
        &self,
        _keyexpr: &str,
        _sporadic: bool,
    ) -> Result<Named, AdvancedPublisherError> {
        self.declared("beacon")
    }

    fn retract_publisher(&self, publisher: Named) {
        self.retracted(publisher);
    }

    fn retract_queryable(&self, queryable: Named) {
        self.retracted(queryable);
    }

    fn retract_token(&self, token: Named) {
        self.retracted(token);
    }

    fn start_beacon_timer(
        &self,
        period: Duration,
        tick: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Named {
        assert!(
            period >= Duration::from_millis(1),
            "the composite hands the timer a period it cannot spin on"
        );
        self.ticks.lock().unwrap().push(tick);
        self.handle("timer")
    }

    fn publish(
        &self,
        _publisher: &Named,
        _keyexpr: &str,
        payload: &[u8],
        options: PublishOptions,
    ) -> Result<usize, PublishError> {
        self.events.lock().unwrap().push(String::from("publish"));
        self.sent
            .lock()
            .unwrap()
            .push((options.kind, payload.len()));
        self.stamped.lock().unwrap().push((
            options.timestamp.map(|timestamp| timestamp.time),
            options.source_info.map(|source| source.sn),
        ));
        Ok(payload.len())
    }

    fn send_beacon(beacon: &Named, _keyexpr: &str, payload: &[u8], sporadic: bool) {
        beacon
            .events
            .lock()
            .unwrap()
            .push(format!("beacon {payload:02x?} sporadic={sporadic}"));
    }

    fn publish_beacon(&self, _keyexpr: &str, payload: &[u8], sporadic: bool) {
        self.events
            .lock()
            .unwrap()
            .push(format!("beacon {payload:02x?} sporadic={sporadic}"));
    }

    fn cache_store(&self, config: CacheConfig) -> Result<CacheStore, AdvancedPublisherError> {
        match self.ring {
            None => Ok(CacheStore::new(config)),
            Some(span) => CacheStore::in_ring(
                config,
                Box::new(crate::advanced_cache::test_ring::HeapRing::new(span)),
            )
            .ok_or(AdvancedPublisherError::CacheRingUnavailable),
        }
    }

    fn retained_key(&self, _publisher: &Named) -> Option<Retained> {
        Some(Retained::new(Arc::new(Named {
            events: Arc::clone(&self.events),
            name: "retained key",
        })))
    }
}

/// The recording plane as a test holds it, so the test reads what the composite asked of the plane
/// it was declared on.
impl AdvancedPublisherPlane for Arc<RecordingPlane> {
    type Publisher = Named;
    type Queryable = Named;
    type Token = Named;
    type Beacon = Named;
    type Timer = Named;

    fn node_hlc(&self) -> &NodeHlc {
        RecordingPlane::node_hlc(self)
    }

    fn stamps(&self) -> bool {
        RecordingPlane::stamps(self)
    }

    fn order_stamp(&self, proposed: u64) -> Result<u64, PublishError> {
        RecordingPlane::order_stamp(self, proposed)
    }

    fn declare_publisher(
        &mut self,
        _keyexpr: &str,
        _options: PublishOptions<'static>,
    ) -> Result<DeclaredPublisher<Named>, AdvancedPublisherError> {
        Ok(self.declared_publisher())
    }

    fn declare_cache_queryable(
        &self,
        keyexpr: &str,
        store: &CacheStore,
    ) -> Result<Named, AdvancedPublisherError> {
        RecordingPlane::declare_cache_queryable(self, keyexpr, store)
    }

    fn cache_store(&self, config: CacheConfig) -> Result<CacheStore, AdvancedPublisherError> {
        RecordingPlane::cache_store(self, config)
    }

    fn declare_token(&self, keyexpr: &str) -> Result<Named, AdvancedPublisherError> {
        RecordingPlane::declare_token(self, keyexpr)
    }

    fn declare_beacon(
        &self,
        keyexpr: &str,
        sporadic: bool,
    ) -> Result<Named, AdvancedPublisherError> {
        RecordingPlane::declare_beacon(self, keyexpr, sporadic)
    }

    fn retract_publisher(&self, publisher: Named) {
        RecordingPlane::retract_publisher(self, publisher);
    }

    fn retract_queryable(&self, queryable: Named) {
        RecordingPlane::retract_queryable(self, queryable);
    }

    fn retract_token(&self, token: Named) {
        RecordingPlane::retract_token(self, token);
    }

    fn start_beacon_timer(
        &self,
        period: Duration,
        tick: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Named {
        RecordingPlane::start_beacon_timer(self, period, tick)
    }

    fn publish(
        &self,
        publisher: &Named,
        keyexpr: &str,
        payload: &[u8],
        options: PublishOptions,
    ) -> Result<usize, PublishError> {
        RecordingPlane::publish(self, publisher, keyexpr, payload, options)
    }

    fn send_beacon(beacon: &Named, keyexpr: &str, payload: &[u8], sporadic: bool) {
        RecordingPlane::send_beacon(beacon, keyexpr, payload, sporadic);
    }

    fn publish_beacon(&self, keyexpr: &str, payload: &[u8], sporadic: bool) {
        RecordingPlane::publish_beacon(self, keyexpr, payload, sporadic);
    }

    fn retained_key(&self, publisher: &Named) -> Option<Retained> {
        RecordingPlane::retained_key(self, publisher)
    }
}

/// The composition is the reference library's, in both directions: the plain
/// publisher first and then the cache, the token; retracted in the order the
/// reference retracts them (`_ze_undeclare_advanced_publisher_clear`) — the
/// publisher, the token, and the cache LAST, after which the ring lets go of
/// the samples whose key it kept. A host that declares key ids shows the
/// order to a peer, so it is asserted here and not left to the field order
/// of a struct.
#[test]
fn a_plane_sees_the_entities_declared_and_retracted_in_the_reference_order() {
    let plane = Arc::new(RecordingPlane::new(true));
    let options = AdvancedPublisherOptions {
        cache: Some(CacheConfig::default()),
        publisher_detection: true,
        ..AdvancedPublisherOptions::default()
    };
    let publisher = AdvancedPublisherOn::declare_on(
        Arc::clone(&plane),
        "demo/order",
        options,
        SessionZid::from([0x01]),
    )
    .expect("the declaration is accepted");
    publisher.put(b"x").expect("a put is accepted");
    drop(publisher);

    let adv = format!("on demo/order/@adv/pub/{}/7/_", zid_to_zenoh_hex(&[0x01]));
    assert_eq!(
        plane.events(),
        [
            "declare publisher".to_string(),
            adv.clone(),
            "declare cache".to_string(),
            adv,
            "declare token".to_string(),
            "publish".to_string(),
            "retract publisher".to_string(),
            "drop publisher".to_string(),
            "retract token".to_string(),
            "drop token".to_string(),
            "retract cache".to_string(),
            "drop cache".to_string(),
            // The ring goes with the cache, and the sample in it keeps the
            // publisher's key until it does.
            "drop retained key".to_string(),
        ],
        "the plane was not asked in the reference library's order"
    );
}

/// The publisher's key a cached sample took goes once the cache is retracted, even while the
/// queryable's handler still holds the samples (a call of it running as the queryable goes), as
/// zenoh-pico's cache lets its samples' keys go when it is freed. Turned red by a key the samples
/// hold (it would go only with the handler's clone), or one let go of before the cache.
#[test]
fn a_cached_key_goes_with_the_cache_while_its_handler_still_holds_the_samples() {
    let plane = Arc::new(RecordingPlane::keeping_store());
    let options = AdvancedPublisherOptions {
        cache: Some(CacheConfig::default()),
        ..AdvancedPublisherOptions::default()
    };
    let publisher = AdvancedPublisherOn::declare_on(
        Arc::clone(&plane),
        "demo/order",
        options,
        SessionZid::from([0x01]),
    )
    .expect("the declaration is accepted");
    publisher.put(b"x").expect("a put is accepted");
    drop(publisher);

    let events = plane.events();
    let at = |event: &str| events.iter().position(|e| e == event);
    let cache_gone = at("drop cache").expect("the cache's queryable was let go of");
    assert_eq!(
        at("drop retained key"),
        Some(cache_gone + 1),
        "the key goes right after the cache: {events:?}"
    );
    assert_eq!(events.last().map(String::as_str), Some("drop retained key"));
    let kept = plane
        .kept
        .lock()
        .unwrap()
        .take()
        .expect("the queryable kept the samples");
    assert_eq!(
        kept.len(),
        1,
        "the handler's samples stand past the publisher"
    );
}

/// The beacon's publisher is declared AFTER the token and retracted between
/// the token and the cache, and the timer that drives it is started once the
/// publisher stands and stopped before it is retracted.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[test]
fn a_plane_sees_the_beacon_publisher_declared_after_the_token_and_retracted_before_the_cache() {
    let plane = Arc::new(RecordingPlane::new(true));
    let options = AdvancedPublisherOptions {
        cache: Some(CacheConfig::default()),
        publisher_detection: true,
        sample_miss_detection: MissDetectionConfig::default().heartbeat(Duration::from_secs(3600)),
        ..AdvancedPublisherOptions::default()
    };
    let publisher = AdvancedPublisherOn::declare_on(
        Arc::clone(&plane),
        "demo/order",
        options,
        SessionZid::from([0x01]),
    )
    .expect("the declaration is accepted");
    drop(publisher);

    let declared: Vec<String> = plane
        .events()
        .into_iter()
        .filter(|e| !e.starts_with("on "))
        .collect();
    assert_eq!(
        declared,
        [
            "declare publisher",
            "declare cache",
            "declare token",
            "declare beacon",
            "declare timer",
            "retract publisher",
            "drop publisher",
            // No sample was cached, so the cache never took the key: it goes with the publisher.
            "drop retained key",
            "retract token",
            "drop token",
            "drop timer",
            "drop beacon",
            "retract cache",
            "drop cache",
        ],
        "the beacon's publisher was not declared and retracted where the reference does, \
         or its timer was not stopped before the publisher it sends on"
    );
}

/// The beacon's timer sends through the beacon and holds no plane: the publisher is the plane's
/// one holder, so a host keeps the plane in the publisher's own place. Turned red by a tick that
/// keeps a hold of the plane.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[test]
fn the_beacons_timer_holds_no_plane() {
    let plane = Arc::new(RecordingPlane::new(true));
    let publisher = AdvancedPublisherOn::declare_on(
        Arc::clone(&plane),
        "demo/beacon",
        AdvancedPublisherOptions {
            cache: None,
            publisher_detection: false,
            sample_miss_detection: MissDetectionConfig::default().heartbeat(Duration::from_secs(1)),
            ..AdvancedPublisherOptions::default()
        },
        SessionZid::from([0x01]),
    )
    .expect("the declaration is accepted");
    assert_eq!(
        Arc::strong_count(&plane),
        2,
        "the test and the publisher hold the plane, the timer's tick does not"
    );
    publisher.put(b"a").unwrap();
    assert!(plane.tick());
    assert_eq!(
        plane
            .events()
            .iter()
            .filter(|e| e.starts_with("beacon "))
            .count(),
        1,
        "the tick sent its beacon through the beacon"
    );
    drop(publisher);
    assert_eq!(
        Arc::strong_count(&plane),
        1,
        "the publisher let its plane go"
    );
}

/// A publisher declared in a place of the host's is the publisher `declare_on` hands back, in
/// that place: refused, the place is left unwritten and the plane given to it is let go; accepted,
/// the place holds the publisher, whose drop retracts what it declared. Turned red by a refusal
/// that keeps the plane, or by a field `declare_in` leaves unwritten.
#[test]
fn a_publisher_is_declared_in_the_place_its_host_gives() {
    let plane = Arc::new(RecordingPlane::new(false));
    let mut place = MaybeUninit::uninit();
    let refused = AdvancedPublisherOn::declare_in(
        &mut place,
        Arc::clone(&plane),
        "demo/in",
        AdvancedPublisherOptions {
            sequencing: Sequencing::Timestamp,
            cache: None,
            publisher_detection: false,
            ..AdvancedPublisherOptions::default()
        },
        SessionZid::from([0x01]),
    );
    assert!(matches!(
        refused,
        Err(AdvancedPublisherError::TimestampingDisabled)
    ));
    assert_eq!(Arc::strong_count(&plane), 1, "the refused plane was let go");
    assert!(plane.events().is_empty(), "nothing was declared");

    let plane = Arc::new(RecordingPlane::new(true));
    let declared = AdvancedPublisherOn::declare_in(
        &mut place,
        Arc::clone(&plane),
        "demo/in",
        AdvancedPublisherOptions {
            cache: None,
            publisher_detection: true,
            ..AdvancedPublisherOptions::default()
        },
        SessionZid::from([0x01]),
    )
    .expect("the declaration is accepted");
    assert_eq!(declared.keyexpr(), "demo/in");
    assert_eq!(declared.eid(), 7);
    assert_eq!(declared.put(b"x"), Ok(1));
    // SAFETY: `declare_in` answered `Ok`, so the place holds the publisher, dropped once here.
    unsafe { place.assume_init_drop() };
    let events = plane.events();
    assert_eq!(
        events
            .iter()
            .filter(|e| e.starts_with("drop "))
            .collect::<Vec<_>>(),
        ["drop publisher", "drop token"],
        "the publisher in the place retracted what it declared, in the reference order: {events:?}"
    );
    assert_eq!(Arc::strong_count(&plane), 1, "and let its plane go");
}

/// A declaration refused after the publisher stood hands what stands back to the plane to
/// retract, in the order the drop retracts it, and lets the plane go: a refused cache queryable
/// hands back the publisher, a refused token the publisher and then the cache. Turned red by a
/// refusal that lets go of an entity without handing it to the plane, or in another order.
#[test]
fn a_refused_declaration_hands_what_stands_back_to_the_plane_in_order() {
    let declare = |entity: &'static str| {
        let plane = Arc::new(RecordingPlane::refusing(entity));
        let refused = AdvancedPublisherOn::declare_on(
            Arc::clone(&plane),
            "demo/refused",
            AdvancedPublisherOptions {
                cache: Some(CacheConfig::default()),
                publisher_detection: true,
                ..AdvancedPublisherOptions::default()
            },
            SessionZid::from([0x01]),
        );
        assert!(
            matches!(&refused, Err(AdvancedPublisherError::Plane { entity: e, .. }) if *e == entity),
            "the plane's refusal of the {entity} is the declaration's"
        );
        drop(refused);
        assert_eq!(Arc::strong_count(&plane), 1, "the refused plane was let go");
        plane
            .events()
            .into_iter()
            .filter(|e| !e.starts_with("on "))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        declare("cache"),
        [
            "declare publisher",
            "refuse cache",
            "retract publisher",
            "drop publisher",
        ]
    );
    assert_eq!(
        declare("token"),
        [
            "declare publisher",
            "declare cache",
            "refuse token",
            "retract publisher",
            "drop publisher",
            "retract cache",
            "drop cache",
        ]
    );
}

/// A refused beacon publisher hands back the publisher, the token and the cache in the drop's
/// order, and starts no timer. Turned red by a refusal of the beacon that lets go of the token or
/// the cache without handing it to the plane.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[test]
fn a_refused_beacon_hands_back_what_stands_before_it() {
    let plane = Arc::new(RecordingPlane::refusing("beacon"));
    let refused = AdvancedPublisherOn::declare_on(
        Arc::clone(&plane),
        "demo/refused",
        AdvancedPublisherOptions {
            cache: Some(CacheConfig::default()),
            publisher_detection: true,
            sample_miss_detection: MissDetectionConfig::default()
                .heartbeat(Duration::from_secs(3600)),
            ..AdvancedPublisherOptions::default()
        },
        SessionZid::from([0x01]),
    );
    assert!(matches!(
        refused,
        Err(AdvancedPublisherError::Plane {
            entity: "beacon",
            ..
        })
    ));
    let events: Vec<String> = plane
        .events()
        .into_iter()
        .filter(|e| !e.starts_with("on "))
        .collect();
    assert_eq!(
        events,
        [
            "declare publisher",
            "declare cache",
            "declare token",
            "refuse beacon",
            "retract publisher",
            "drop publisher",
            "retract token",
            "drop token",
            "retract cache",
            "drop cache",
        ]
    );
}

/// The plane's timer calls the composite's tick, and the tick is the beacon's whole decision: a
/// periodic beacon says the last sequence number every period, a sporadic one only when it moved,
/// and neither says anything before a first put. The tick answers `false` once the publisher is
/// gone, which is how a timer that outlives it is told to stop.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[test]
fn the_tick_is_the_beacons_decision_and_ends_with_the_publisher() {
    let beacons = |plane: &RecordingPlane| -> Vec<String> {
        plane
            .events()
            .into_iter()
            .filter(|e| e.starts_with("beacon "))
            .collect()
    };
    let declare = |sporadic: bool| {
        let plane = Arc::new(RecordingPlane::new(true));
        let config = MissDetectionConfig::default();
        let config = if sporadic {
            config.sporadic_heartbeat(Duration::from_secs(1))
        } else {
            config.heartbeat(Duration::from_secs(1))
        };
        let publisher = AdvancedPublisherOn::declare_on(
            Arc::clone(&plane),
            "demo/beacon",
            AdvancedPublisherOptions {
                cache: None,
                publisher_detection: false,
                sample_miss_detection: config,
                ..AdvancedPublisherOptions::default()
            },
            SessionZid::from([0x01]),
        )
        .expect("the declaration is accepted");
        (plane, publisher)
    };

    // Periodic: nothing before a first put, then the last sn (the counter less one) every tick.
    let (plane, publisher) = declare(false);
    assert!(plane.tick());
    assert!(
        beacons(&plane).is_empty(),
        "nothing has been published, so there is nothing to announce"
    );
    publisher.put(b"a").unwrap();
    publisher.put(b"b").unwrap();
    assert!(plane.tick());
    assert!(plane.tick());
    assert_eq!(
        beacons(&plane).len(),
        2,
        "a periodic beacon repeats the same number every tick"
    );
    assert!(
        beacons(&plane)
            .iter()
            .all(|b| b == &beacons(&plane)[0] && b.ends_with("sporadic=false")),
        "and says the same thing each time: {:?}",
        beacons(&plane)
    );

    // The tick ends with the publisher.
    drop(publisher);
    assert!(
        !plane.tick(),
        "a tick after the publisher went answers false, so the timer stops"
    );

    // Sporadic: only when the number moved.
    let (plane, publisher) = declare(true);
    publisher.put(b"a").unwrap();
    assert!(plane.tick());
    assert!(plane.tick());
    assert_eq!(
        beacons(&plane).len(),
        1,
        "an unmoved number is not repeated"
    );
    publisher.put(b"b").unwrap();
    assert!(plane.tick());
    assert_eq!(beacons(&plane).len(), 2, "a moved one is announced");
    assert!(beacons(&plane)[1].ends_with("sporadic=true"));
}

/// A plane that cannot stamp refuses timestamp sequencing and one that can
/// accepts it, whatever the node clock says: the precondition is the
/// PLANE's, which is what lets a host with its own clock answer for itself.
#[test]
fn timestamp_sequencing_follows_the_planes_answer_and_not_the_node_clock() {
    let options = AdvancedPublisherOptions {
        sequencing: Sequencing::Timestamp,
        cache: None,
        publisher_detection: false,
        ..AdvancedPublisherOptions::default()
    };
    assert!(
        matches!(
            AdvancedPublisherOn::declare_on(
                Arc::new(RecordingPlane::new(false)),
                "demo/ts",
                options.clone(),
                SessionZid::from([0x01]),
            ),
            Err(AdvancedPublisherError::TimestampingDisabled)
        ),
        "a plane that cannot stamp must refuse timestamp sequencing"
    );
    assert!(
        AdvancedPublisherOn::declare_on(
            Arc::new(RecordingPlane::new(true)),
            "demo/ts",
            options,
            SessionZid::from([0x01]),
        )
        .is_ok(),
        "a plane that stamps must accept it with no node clock at all"
    );
}

/// A plane that orders its session's stamps itself is what a Put and a Del carry: the
/// composite asks it for every sample, and sends the word it answers rather than the node
/// clock's proposal (here the wall clock, the plane having no node clock).
#[test]
fn a_put_and_a_delete_carry_the_time_the_plane_orders() {
    let plane = Arc::new(RecordingPlane::ordering_from(42));
    let options = AdvancedPublisherOptions {
        cache: None,
        publisher_detection: false,
        ..AdvancedPublisherOptions::default()
    };
    let publisher = AdvancedPublisherOn::declare_on(
        Arc::clone(&plane),
        "demo/ordered",
        options,
        SessionZid::from([0x01]),
    )
    .expect("the declaration is accepted");
    publisher.put(b"x").expect("a put is accepted");
    publisher.delete().expect("a delete is accepted");
    assert_eq!(plane.stamped(), [(Some(42), Some(0)), (Some(43), Some(1))]);
}

/// A delete is the put's one body with the Del kind and no value: it goes out as a Del with no
/// payload, takes the next number of the same counter, and its cache keeps it beside the puts.
/// Turned red by a delete that leaves the kind of the put it is written with.
#[test]
fn a_delete_is_sent_and_kept_as_a_del_through_the_puts_body() {
    let plane = Arc::new(RecordingPlane::new(true));
    let options = AdvancedPublisherOptions {
        cache: Some(CacheConfig {
            max_samples: 3,
            ..CacheConfig::default()
        }),
        publisher_detection: false,
        ..AdvancedPublisherOptions::default()
    };
    let publisher = AdvancedPublisherOn::declare_on(
        Arc::clone(&plane),
        "demo/del",
        options,
        SessionZid::from([0x01]),
    )
    .expect("the declaration is accepted");
    publisher.put(b"xy").expect("a put is accepted");
    assert_eq!(publisher.delete(), Ok(0), "a Del carries no payload");
    publisher.put(b"z").expect("a put is accepted");
    assert_eq!(
        *plane.sent.lock().unwrap(),
        [
            (SampleKind::Put, 2),
            (SampleKind::Del, 0),
            (SampleKind::Put, 1)
        ]
    );
    assert_eq!(
        plane
            .stamped()
            .iter()
            .map(|(_, sn)| *sn)
            .collect::<Vec<_>>(),
        [Some(0), Some(1), Some(2)],
        "one counter numbers the puts and the Del"
    );
    assert_eq!(
        publisher.cache().map(CacheStore::len),
        Some(3),
        "the cache kept the Del too"
    );
}

/// A plane that does not order stamps carries the node clock's proposal as it is.
#[test]
fn a_plane_that_orders_nothing_carries_the_proposal() {
    let plane = Arc::new(RecordingPlane::new(true));
    let publisher = declare_plain(&plane, "demo/proposed");
    publisher.put(b"x").expect("a put is accepted");
    let stamped = plane.stamped();
    assert_eq!(stamped.len(), 1);
    let time = stamped[0].0.expect("an advanced put is stamped");
    assert!(
        time >> 32 > 1_700_000_000,
        "the wall clock's seconds, the plane having no node clock: {}",
        time >> 32
    );
}

/// An advanced publisher on `plane` with no cache and no detection, sequenced by number.
fn declare_plain(
    plane: &Arc<RecordingPlane>,
    key: &str,
) -> AdvancedPublisherOn<Arc<RecordingPlane>> {
    let options = AdvancedPublisherOptions {
        cache: None,
        publisher_detection: false,
        ..AdvancedPublisherOptions::default()
    };
    AdvancedPublisherOn::declare_on(Arc::clone(plane), key, options, SessionZid::from([0x01]))
        .expect("the declaration is accepted")
}

/// A session with no time left refuses the sample, as zenoh-pico refuses the put whose
/// `z_timestamp_new` failed: nothing is sent, and the refused sample takes no sequence number,
/// so the next one is not reported to a subscriber as a miss.
#[test]
fn a_session_with_no_time_left_refuses_the_sample_and_takes_no_sequence_number() {
    let plane = Arc::new(RecordingPlane::ordering_from(u64::MAX - 1));
    let publisher = declare_plain(&plane, "demo/exhausted");
    publisher.put(b"x").expect("the last time there is");
    assert_eq!(publisher.put(b"y"), Err(PublishError::TimestampExhausted));
    // The test plane's counter has wrapped to 0: the next sample is given a time again.
    publisher.delete().expect("the plane gives a time again");
    assert_eq!(
        plane.stamped(),
        [(Some(u64::MAX - 1), Some(0)), (Some(0), Some(1))],
        "the refused put sent nothing and took no sequence number"
    );
}

/// A node clock under the `trusted-only` policy (`true`) or `always` (`false`).
fn node_clock(trusted_only: bool) -> NodeHlc {
    NodeHlc::for_node_over_source_by(
        &[0x01],
        wz_session_core::WhatAmI::Peer,
        wz_node_time::node_clock::TimestampingEnabled::all(true),
        wz_node_time::timestamp_source::SystemEpoch,
        &wz_session_core::policy::SessionPolicy::defaults(),
        &wz_session_core::limits::RuntimeLimits::BUILD,
    )
    .with_trusted_only_stamping(trusted_only)
}

/// `trusted-only` stamps no data with a clock that is not trusted, and an advanced publisher's
/// sample cannot go out without a time: it is refused, nothing is sent, and no sequence number is
/// taken. Once the host reports the clock synchronised the sample carries the clock's time.
#[test]
fn a_trusted_only_node_refuses_a_sample_until_its_clock_is_trusted() {
    let plane = Arc::new(RecordingPlane::over_node(node_clock(true)));
    let publisher = declare_plain(&plane, "demo/untrusted");
    assert_eq!(publisher.put(b"x"), Err(PublishError::ClockUntrusted));
    assert_eq!(publisher.delete(), Err(PublishError::ClockUntrusted));
    assert!(plane.stamped().is_empty(), "nothing went out");

    assert!(plane.node.report_sync_acquired());
    publisher
        .put(b"x")
        .expect("a trusted clock stamps the sample");
    let stamped = plane.stamped();
    assert_eq!(stamped.len(), 1);
    assert_eq!(stamped[0].1, Some(0), "the refused samples took no number");
    let time = stamped[0].0.expect("the sample carries a time");
    assert!(
        time >> 32 > 1_700_000_000,
        "the node clock's time, over the system clock: {}",
        time >> 32
    );
}

/// With the policy off (`always`, the default and what upstream does) a node's clock stamps every
/// sample whatever its standing.
#[test]
fn with_the_policy_off_every_sample_carries_the_node_clocks_time() {
    let plane = Arc::new(RecordingPlane::over_node(node_clock(false)));
    let publisher = declare_plain(&plane, "demo/always");
    publisher
        .put(b"x")
        .expect("stamped with the clock as it stands");
    publisher.delete().expect("and a delete too");
    let stamped = plane.stamped();
    assert_eq!(stamped.len(), 2);
    let (first, second) = (stamped[0].0.unwrap(), stamped[1].0.unwrap());
    assert!(second > first, "one clock: {first} then {second}");
}

/// R311y93 (review V1) — the sporadic-heartbeat emit gate. Non-sporadic emits
/// every tick regardless of sn movement; sporadic emits only when the put-count
/// advanced past `last_emitted`, so a stalled publisher (sn unchanged) stops
/// re-beaconing. Previously this decision was only compiled inside the spawn
/// loop, never asserted.
/// R2558 — the beacon's congestion asymmetry, as a PAIR so the asymmetry
/// itself is what is asserted rather than one arm's value.
///
/// Upstream blocks on the SPORADIC arm only — that
/// `.congestion_control(CongestionControl::Block)` occurs exactly once in
/// its advanced publisher and it is on that side. A test that pinned just
/// the sporadic arm would pass equally on a build that blocked BOTH, which
/// would be a different (and wrong) publisher: the periodic beacon restates
/// the same number every tick, so blocking it buys latency for nothing.
///
/// This asserts the pure decision function both ways. ⚠ WHAT IT DOES NOT
/// REACH, stated rather than implied: it pins the DECISION, not the wiring
/// that carries `sporadic` from the spawn params and from
/// `heartbeat_sporadic` into it. No fixture in this module reads an emitted
/// frame's QoS back, so that hop is currently unwitnessed.
#[cfg(all(feature = "ext-pubsub-sample-miss-detection", feature = "pubsub-qos"))]
#[test]
fn only_the_sporadic_beacon_blocks_under_congestion() {
    use wz_session_core::qos::CongestionControl;

    let sporadic = heartbeat_publish_options(true);
    assert_eq!(
        sporadic
            .qos
            .expect("the sporadic arm names a QoS")
            .congestion(),
        CongestionControl::Block,
        "a sporadic beacon fires only when the sn MOVED, so each emission is \
         the sole carrier of that advance and must not be dropped"
    );

    let periodic = heartbeat_publish_options(false);
    assert!(
        periodic
            .qos
            .map(|q| q.congestion() != CongestionControl::Block)
            .unwrap_or(true),
        "a periodic beacon restates the same sn every tick, so a dropped one \
         is repaired by the next: blocking it is latency for nothing, and \
         upstream does not"
    );
}

#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[test]
fn should_emit_heartbeat_gates_sporadic_on_advance() {
    // Non-sporadic: always emit (every period), even at an unchanged sn.
    assert!(should_emit_heartbeat(false, 0, 0));
    assert!(should_emit_heartbeat(false, 5, 5));
    assert!(should_emit_heartbeat(false, 3, 7));
    // Sporadic: emit only when sn advanced past last_emitted.
    assert!(should_emit_heartbeat(true, 5, 3), "advanced -> emit");
    assert!(!should_emit_heartbeat(true, 3, 3), "unchanged -> skip");
    assert!(!should_emit_heartbeat(true, 2, 3), "behind -> skip");
    assert!(
        !should_emit_heartbeat(true, 0, 0),
        "nothing published -> skip"
    );
}

/// A beacon's payload is the last number taken, in the bytes the serializer writes for a `u32`,
/// and none before the first sample. Turned red by a payload that says the next number instead of
/// the last, or that differs from `z_serialize::<u32>`.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[test]
fn a_heartbeat_payload_is_the_last_number_as_the_serializer_writes_it() {
    assert_eq!(heartbeat_payload(0), None, "nothing published");
    for next in [1u32, 2, 0x4001, u32::MAX] {
        assert_eq!(
            heartbeat_payload(next).map(|payload| payload.to_vec()),
            Some(wz_session_core::serde_codec::z_serialize::<u32>(
                &(next - 1)
            )),
            "the counter at {next}"
        );
    }
}

/// One run's beacon: periodic every run once a sample was published, sporadic only when the
/// counter moved past the last beacon. Turned red by the sporadic test read the other way, or a
/// beacon before the first sample.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[test]
fn a_heartbeat_is_due_as_the_mode_and_the_counter_say() {
    assert_eq!(heartbeat_due(false, 0, 0), None, "nothing published");
    assert_eq!(heartbeat_due(true, 0, 0), None, "nothing published");
    assert_eq!(heartbeat_due(false, 3, 3), Some(2u32.to_le_bytes()));
    assert_eq!(heartbeat_due(true, 3, 0), Some(2u32.to_le_bytes()));
    assert_eq!(heartbeat_due(true, 3, 3), None, "the counter did not move");
}

/// A node with no clock proposes the wall clock's time for a sample. Turned red by a proposal
/// that refuses the sample, or carries no time, where the node holds no clock.
#[test]
fn a_node_without_a_clock_proposes_the_wall_clocks_time() {
    let proposed = proposed_stamp(&NodeHlc::disabled()).expect("no clock is no refusal");
    assert!(
        proposed >> 32 > 1_700_000_000,
        "the wall clock's seconds: {}",
        proposed >> 32
    );
}

/// The five publisher knobs reach the publish options, and a
/// DEFAULT config still publishes exactly what it did before they existed.
///
/// Upstream carries these on its advanced-publisher builder
/// (`zenoh-ext/src/advanced_publisher.rs` @ `pub fn allowed_destination(mut self, destination: Locality) -> Self {`
/// and its four siblings) where `AdvancedPublisherOptions` carried four
/// fields and none of them, which the atom's clause (2) called structural.
///
/// THE SECOND ARM IS THE CONTROL AND IT GRADES A CLAIM THIS ROUND MAKES IN
/// PROSE: the new defaults are the publish path's own, so a default-built
/// publisher emits what it emitted before. Asserting the folded options
/// equal a bare `PublishOptions::put()` is what stops that sentence being
/// decoration -- if any default were a second opinion about a wire value,
/// this arm fails rather than the claim quietly being false.
#[test]
fn the_publisher_knobs_reach_the_publish_options_and_default_changes_nothing() {
    // ARM 1: non-default knobs all land.
    let opts = AdvancedPublisherOptions {
        allowed_destination: Locality::SessionLocal,
        reliability: Reliability::BestEffort,
        priority: Priority::InteractiveHigh,
        congestion_control: CongestionControl::Block,
        express: true,
        ..AdvancedPublisherOptions::default()
    };
    let folded = WireQos::from_options(&opts).apply(PublishOptions::put());
    assert_eq!(folded.allowed_destination, Locality::SessionLocal);
    assert_eq!(folded.reliability, Reliability::BestEffort);
    #[cfg(feature = "pubsub-qos")]
    {
        let q = folded.qos.expect("the QoS knobs attach a qos byte");
        assert_eq!(q.priority(), Priority::InteractiveHigh);
        assert!(q.is_express(), "express rides the qos byte");
        assert_eq!(q.raw & (1 << 3), 1 << 3, "Block sets the nodrop bit");
    }

    // ARM 2 (CONTROL): the DEFAULT config folds to a bare put().
    let base = PublishOptions::put();
    let unchanged =
        WireQos::from_options(&AdvancedPublisherOptions::default()).apply(PublishOptions::put());
    assert_eq!(
        unchanged.allowed_destination, base.allowed_destination,
        "a default advanced publisher must not move the locality"
    );
    assert_eq!(
        unchanged.reliability, base.reliability,
        "a default advanced publisher must not move the reliability"
    );
    #[cfg(feature = "pubsub-qos")]
    assert_eq!(
        unchanged.qos.map(|q| q.raw),
        base.qos.map(|q| q.raw),
        "a default advanced publisher must not move the qos byte -- and \
         that includes not ATTACHING one where a bare put() has none, \
         which is the way this could regress silently"
    );
}

/// A cache in a ring refuses a sample whose record is longer than the whole ring before the sample
/// takes a time or a sequence number, and nothing is sent; a record of the ring's length is sent
/// and kept, numbered as if the refusal had not been.
#[test]
fn a_cache_in_a_ring_refuses_a_record_past_the_ring_before_anything_is_sent() {
    // Room for 256 bytes of records: a header of 88, the key's 9 and a payload of 159.
    let plane = Arc::new(RecordingPlane::with_ring(32 + 256));
    let options = AdvancedPublisherOptions {
        cache: Some(CacheConfig {
            max_samples: 2,
            ..CacheConfig::default()
        }),
        sequencing: Sequencing::SequenceNumber,
        ..AdvancedPublisherOptions::default()
    };
    let publisher = AdvancedPublisherOn::declare_on(
        Arc::clone(&plane),
        "demo/ring",
        options,
        SessionZid::from([0x01]),
    )
    .expect("the ring holds a record");

    assert_eq!(
        publisher.put(&[0u8; 160]),
        Err(PublishError::ExceedsCacheRoom)
    );
    assert!(plane.stamped().is_empty(), "nothing was sent");

    assert_eq!(publisher.put(&[0u8; 159]), Ok(159));
    assert_eq!(
        plane.stamped().first().map(|(_, sn)| *sn),
        Some(Some(0)),
        "the refused sample took no sequence number"
    );
    assert_eq!(publisher.cache().map(CacheStore::len), Some(1));
}

/// A session whose ring holds no record refuses the cache before anything is declared.
#[test]
fn a_cache_in_a_ring_that_holds_no_record_is_refused_before_anything_is_declared() {
    let plane = Arc::new(RecordingPlane::with_ring(32 + 80));
    let options = AdvancedPublisherOptions {
        cache: Some(CacheConfig::default()),
        ..AdvancedPublisherOptions::default()
    };
    let refused = AdvancedPublisherOn::declare_on(
        Arc::clone(&plane),
        "demo/ring",
        options,
        SessionZid::from([0x01]),
    );
    assert!(matches!(
        refused,
        Err(AdvancedPublisherError::CacheRingUnavailable)
    ));
    assert!(plane.events().is_empty(), "nothing was declared");
}

/// Put options lending an attachment and an encoding of `text/plain`, as a C program's put lends
/// them.
fn lent_options(attachment: &[u8]) -> AdvancedPutOptions<'_> {
    AdvancedPutOptions::default()
        .with_attachment_lent(attachment)
        .with_encoding_ref(EncodingRef {
            packed_id: 3,
            schema: Some(b"text/plain"),
        })
}

/// A lent attachment and a lent schema count in a record as owned ones do: beside a payload of
/// one byte they pass the ring, and alone they fill it.
#[test]
fn a_lent_attachment_and_schema_count_in_the_record() {
    // 256 bytes of records: a header of 88, the key's 9, the schema's 10 and an attachment of 149.
    let plane = Arc::new(RecordingPlane::with_ring(32 + 256));
    let options = AdvancedPublisherOptions {
        cache: Some(CacheConfig::default()),
        ..AdvancedPublisherOptions::default()
    };
    let publisher = AdvancedPublisherOn::declare_on(
        Arc::clone(&plane),
        "demo/ring",
        options,
        SessionZid::from([0x01]),
    )
    .expect("the ring holds a record");

    let attachment = [7u8; 149];
    assert_eq!(
        publisher.put_with(b"x", lent_options(&attachment)),
        Err(PublishError::ExceedsCacheRoom)
    );
    assert_eq!(publisher.cache().map(CacheStore::len), Some(0));
    assert_eq!(publisher.put_with(b"", lent_options(&attachment)), Ok(0));
    assert_eq!(publisher.cache().map(CacheStore::len), Some(1));
}

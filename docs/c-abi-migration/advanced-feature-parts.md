# The API twin's `advanced` feature, part by part

Status: reference, 2026-12-22.

What the `advanced` feature adds to the zenoh-pico preset twin (`pico-api-coop-nostd`) against what
zenoh-pico 1.10.2 adds for the same switches (sections 1 to 3), the steps in byte order (section 4)
and the structure that puts the advanced subscriber and publisher on the session's own rows (section
7: the cause the parts share, the two declarations read body by body, AS1 to AS7). Its figures are
read from the reports of `cd4e64b41a`; a figure a step is expected to move is an **estimate**. What
the doors reading found outside `advanced` is kept in section 5 for the lanes that own it.
`advanced-as-kind.md` carries the structure on: advanced as kinds of the session's rows, with no
host of its own.

## 1. Readings

- The per-feature report: step 8, `+advanced` (`Z_FEATURE_ADVANCED_PUBLICATION`,
  `Z_FEATURE_ADVANCED_SUBSCRIPTION`, `Z_FEATURE_UNSTABLE_API` on in zenoh-pico): wz +94,906 B,
  zenoh-pico +33,748 B, wz - zenoh-pico **+61,158 B**: doors +35,794 (wz +61,519, pico +25,725),
  sessions +17,362 (+20,328, +2,966), driver +4,433, language +2,242, transport +849, keyexpr
  +339, codec +139.
- The two step libraries the report linked, `pico-client-coop-nostd+9` (every feature before
  `advanced`) and `+10` (with it), read symbol by symbol (`nm -S`, demangled): +95,113 B of
  function symbols, 393 symbols changed. This is what the table of section 2 is.
- The frames record of `pico-api-coop-nostd` (`frames-pico-api-coop-nostd.json.gz`, library
  sha256 `7d4b5e9a`), read by inlined frame: each byte to the innermost frame outside the language
  runtime, so an inline copy of a helper is counted where it was copied (section 3).

## 2. What the feature adds, by part

| part | wz bytes | symbols | what it is |
|---|---:|---:|---|
| `wz-ext-pubsub` (`advanced_subscriber` host, state, plans, sources; `advanced_cache` and its ring; `advanced_publisher`; `advanced_ke`; `time_range`) | +43,504 | 107 | the advanced protocol, generic over the engine (`EngineHold<CoopEngine<..>>`), one instantiation per build |
| `wz-capi-pico` advanced doors (`advanced.rs`, `advanced_forms.rs`, `advanced_plane.rs`, the `ze_*` exports) | +27,899 | 79 | `declare_subscriber_state` 8,312, `ze_declare_advanced_publisher` 5,578, `PicoSubscriberForms::form` 2,710, the cache queryable's closure 2,098, the undeclares 1,266 and 1,062 |
| the cooperative engine, beside the bodies below | +8,600 | 47 | the periodic jobs (`ticker`), `hand_lent_push` +1,590, `read_direct` +1,406, `poll_groups` +888, `tell_in_one_lap` 831 |
| `wz-session-core` text and time | +4,349 | 9 | the time range's float reader (`decimal_digits` 1,981, `parse_edge` 1,655, `add_secs` 877), `zenoh_hex_to_zid` 802 |
| the rest of the doors, the port and the session core | +9,833 | 122 | the liveliness and queryable bodies the feature declares through, `check_outbound_keyexpr_pico_safe` 589, the cancellation token 750 |
| bodies outlined for a second caller | -93 | 18 | `get_on_wire` 4,945, `declare_liveliness_subscriber_on_wire` 2,318, `fan_get` 2,899, `declare_queryable_on` 2,496 and three more, each body the feature calls a second time, against the same bytes gone from its first caller (`issue_get` -5,281, `declare_queryable_in` -2,236, ...) |
| language and glue | +1,021 | 11 | |

The outlined bodies are a wash (-93 B over 18 symbols): a body the feature calls again leaves its
first caller's inline copy and becomes one symbol. So the excess is in the protocol's own code
(`wz-ext-pubsub` and the doors that hold it) and not in what it calls of the rest of the session.

zenoh-pico's side: `src/api/advanced_subscriber.c` 15,357 B, its header 2,965, `advanced_publisher.c`
4,785, its header 706 (doors); its time range is `_z_time_range_*` in `language` (about 2.8 KB, with
the C library's `strtod` not counted).

## 3. Causes read in the listing

**Bodies copied into each place that calls them.** The frames record names the helpers whose
inline copies hold more than their one body would:

| helper | copies | bytes in copies | where | the one body |
|---|---:|---:|---|---|
| `<CClosure<C> as Drop>::drop` (`ffi.rs`), the release of a program's closure | 43 | 1,460, and the `HeldIn` drop inside each (50 copies, 491) | every place a closure goes: the advanced subscriber's declaration 133, its sample and miss closures (`let_go_adv_sample` 79, `fire_adv_miss` 54, `MissRooms` 96, the miss listeners 78, `detect_publishers` 42), the get, querier and liveliness doors | nothing in it depends on the callback's type: one release body out of line, each place a call (AD1) |
| `CoopEngine::stop_ticker` (`engine.rs`), the walk of the job table | 3 | about 940: `ze_undeclare_advanced_subscriber` 330, `ze_undeclare_advanced_publisher` 356, `declare_subscriber_state`'s refusal 60 and the out-of-line `Tickers::stop` 254 it calls | the two undeclares and the subscriber's refusal | the engine's door operations are out of line by its own rule (the comment over `SessionEngine for CoopEngine`); `stop_ticker` was not (AD2) |
| `Sources<K, V>` (`state/sources.rs`), one table body per kind of source | 2 instantiations | `vacant_slot` 416 + 405, `find` 152 + 111, `slot_of` copies 277 | the sequenced and the timestamped sources | the search reads only whether a row is held, its `met` and the caller's test: one body over the row's layout (AD3) |

**Bodies larger than the work.** `declare_subscriber_state` (8,312 B) holds `declare_over` 1,889,
the options' reading 615, the detection token 483 and twenty smaller bodies inlined once each;
`ze_declare_advanced_publisher` (5,578) holds `AdvancedPublisherOn::declare_in` 2,405 and the
options' reading 505. These are one caller each: what they hold is the work of the declaration
written out, not copied, and a step on them is a reading of the work against zenoh-pico's
`ze_declare_advanced_subscriber` (3,241) and `ze_declare_advanced_publisher` (2,606) first (AD4).

**Work zenoh-pico counts elsewhere or not at all.** The time range's reader writes a literal for the
platform's `strtod` as zenoh-pico hands it one, and reads it to the same value (`decimal_digits`:
768 significant digits and a sticky one); zenoh-pico calls `strtod` and its bytes are the C
library's, not counted. That is parity of the value read, not a form to shrink without reading what
the owner ruled for it.

## 4. Steps, largest first

Each estimate is of the API twin's total bytes; receive Ir is untouched by every step (no step
changes a body a sample's receive runs: a closure is released at an undeclare or a close, a job is
stopped at an undeclare, a source row is searched for a source not met before).

| step | what | estimate (API twin) | client case | state |
|---|---|---:|---:|---|
| AD1 | the closure release in one body: `CClosure<C>`'s drop is a call of `ffi::release(context, &mut drop, &mut released)`, the hold in a `ManuallyDrop` so the drop glue holds no test of its own | -800 to -1,050 (the feature's share -250 to -350) | -20 to -60 (3 copies) | landed |
| AD2 | the job table's stop in one body: `#[inline(never)]` on `CoopEngine::stop_ticker`, as every other door operation of the engine | -400 to -650 | 0 (no ticker) | landed |
| AD3 | the sources table over a stated layout: one search of a new source's row and one walk off a sample's path for both kinds | -350 to -500 | 0 | measured +633 and reverted |
| AD4 | `declare_subscriber_state` and the publisher's declaration read against zenoh-pico's, body by body | with the steps of section 7.5 (AS1 to AS7) | 0 | read: section 7.4 |

## 5. The doors area outside `advanced` (read before the re-scope)

For the lanes that own these features; each estimate is of the API twin unless named.

| finding | cause | step | estimate |
|---|---|---|---:|
| `z_hello_clone` 1,727 B against zenoh-pico's 9 (`_z_hello_copy` 79 + `_z_svec_copy` 204) | `KeptHello::write_at` loops over `SCOUT_HELLO_LOCATORS` (8), the build's constant, so the loop is unrolled eight times, each with both arms of `StringArrayState::view`; the text's sum before it is vectorised over both arms | one loop over the hello's own count, the locator's bytes read by one body out of line | -1,200 to -1,350 |
| `z_scout` 3,204 B: `lend_hello` 805 and `HelloRow::locator` 615 inlined in it | `core::array::from_fn` over `MAX_ADMIN_LOCATORS` unrolled, each with `HelloRow::locator` and its `from_utf8`; eight copies of `locator` in the library (812 B) | the views filled by one loop over the count; `HelloRow::locator` one body | -700 to -1,000 |
| the connectivity values (`z_*_take`, `_take_from_loaned`, `_clone`, `_drop`, `_null`, `_check` of link, link event, transport, transport event): 24 exports, 2,053 B, and `ConnValue::duplicate` 225 | `value_family!` writes each op's body for each type; each type's null is all zero bits, and what differs is the size, the zid's offset and where its two texts lie | one body per op over a static of the type's facts, as `abi::TypeFacts` is for the handle types | -1,100 to -1,400 |
| `session_handle` (22 copies, 545 B; client 12, 265) and `keyexpr::lent_of` (10 copies, 529; client 5, 402) | inlined into every door that reads a session or a loaned key | each one body out of line | -450 to -550; client -250 to -300 |
| `guarded` (`ffi/boundary.rs`, 2,278 B by the line table) | a premise read false: `guarded` is an `#[inline(always)]` plain call, and the bytes the line table gives its file are the doors' own instructions under its call line (the frames record gives the file none) | none | 0 |
| per-type `loan`, `drop`, `move`, `null`, `check` of the handle types | a premise read false: each is already a jump into the body every family shares (`abi.rs`, `TypeFacts`), and the linker folds the identical ones | none | 0 |

## 6. The steps landed

AD1 (the closure release one body, and only where `advanced` or `connectivity` is built), AD2 (the
job table's stop one body), AS1 (a get's one callback), AS2a and AS2b (the miss listeners and the
subscriber's forms in its kept part), AS3 (a source's get named by its row), AS4 (a job a plain
function over a context) and AS5 (a cache in the session's ring with no lock of its own) landed; AD3
was measured at +633 B and reverted. The teardown inside a delivery that section 7.7 found was fixed
at its cause. The commits hold each step's code and tests.

## 7. The structure: the advanced feature on the session's own rows

Sections 3 and 4 read copies; the copies are a few thousand bytes of the +61,158. This section
reads the rest by the work each body does, names the one cause the parts share, and designs the
structure that removes it. Figures are read from the two step libraries (`nm -S`, demangled,
wz) and from the explain report's symbols (zenoh-pico) at `cd4e64b41a`; a body inlined into
another counts in its caller, so a pairing is of work and not of names.

### 7.1 The excess by work

| work | wz bodies (read) | wz | zenoh-pico bodies (read) | zenoh-pico |
|---|---|---:|---|---:|
| keep a published sample and answer a cache query | `Ring::keep` 971, `RecordRing::write` 928, `held` 849, `in_ring` 621, `pop_tail` 289, `oldest_of` 267, the ring's locks and holders (`Arc<Mutex<Ring>>::drop_slow` 180, `RingCache` closures 360, `SessionCacheBytes::with_bytes` 141), the queryable's closure 2,098, `answer_from_ring` closures 1,338, `for_each_held` 468, `param_value` 603, `selector_u32` 429 | about 9,500 | `_ze_advanced_cache_new` 878, `_add` 166, `_free` 176, `_query_handler` 1,617 | about 2,840 |
| order a sample, hold it back, hand it on | `State::admit` 2,538, `drain_timestamped` 1,575, `Outlet::hold` 1,161, `hold_sequenced` 908, `flush_sequenced` 906, `hold_timestamped` 575, `Outlet::find` 543, `hand_on` 329, `deliver_unsequenced` 255, `State::write_in` 514, `Sources` 1,128 | about 10,400 | `__unsafe_ze_advanced_subscriber_handle_sample` 2,769, `_sequenced_state_init` 554, the sorted map's operations (about 1,060) | about 4,400 |
| the subscriber's gets and its periodic re-ask | `issue_get` 1,016, `issue_get_on` 187, `issue_recovery_query` 1,140, `Finish::run` 1,193, `on_reply` 375, `GetSlot` 292, `get_options` 138, `recovery_key` 363, `history_key` 156, `GetParameters::history` 992, `seconds_text` 343, `periodic_tick` 845, `start_job` 223 | about 7,300 | `_run_query` 737, `_populate_query_params` 1,201, the drop handlers (initial 983, sequenced 588, timestamped 353, the switch 190), `_query_reply_handler` 301, the periodic query (handler 783, spawn 518, its context 231) | about 5,900 |
| late publishers and heartbeats | `on_late_publisher` 2,681, `on_heartbeat` 1,289, `parse_heartbeat_source` 795, `handle_heartbeat`'s closure 240 | about 5,000 | `_liveliness_callback` 1,179, `_heartbeat_callback` 828, `_parse_liveliness_keyexpr` 638 | about 2,650 |
| the subscriber's declaration, its places and its undeclaration | `declare_subscriber_state` 8,312, `PicoSubscriberForms::form` 2,710, `ze_undeclare_advanced_subscriber` 1,266, `ze_declare_background_advanced_subscriber` 1,203, `wire_of` 541, `declare_subscription` 419, the drop glue of the forms 392 and of `Strong<Shared>` 471 | about 15,300 | `ze_declare_advanced_subscriber` 3,297, `_undeclare` 447, `_clear` 339, `_state_clear` 255, `ze_declare_background_advanced_subscriber` 102 | about 4,440 |
| the miss listeners | `fire_adv_miss` 1,015, `MissRooms::insert` 353 and `remove` 471, the drop of `Strong<MissRooms>` 229, the two declares 506 | about 2,570 | `ze_advanced_subscriber_declare_sample_miss_listener` 498, `_ze_sample_miss_listener_drop` 352, the closure family | about 1,200 |
| the publisher: declare, undeclare, put | `ze_declare_advanced_publisher` 5,578, `ze_undeclare_advanced_publisher` 1,062, `Declared::retract_on` 760, `declare_in`'s closure 504, `PicoPlane::declare_publisher` 512, `retained_key` 299, `entity_adv_ke` 1,037, `adv_ke` 449, `put_sample` 2,207, `ze_advanced_publisher_put` 751 | about 13,200 | `ze_declare_advanced_publisher` 2,657, the clear 709, the heartbeat handler 519, put 507, delete 496 | about 4,900 |

What zenoh-pico's bodies call (`z_declare_subscriber`, `z_get`, `z_liveliness_*`, the session's
executor) is its base library's, counted before `advanced`; what wz's call of the session's own
doors is the outlined bodies of section 2, a wash. So the table is the protocol's own code on both
sides, and it holds most of the excess: about 63,300 against 26,300.

### 7.2 The one cause the parts share

Each part keeps its own form of something the session already has, and reaches it through a count:

| the session has | the advanced feature keeps beside it |
|---|---|
| one row per get, holding the get's one callback (`ReplyRow::for_get((ask.mint)(), ..)` in the cooperative engine's `CoopEngine::hold_leg`, minted once, at the first leg) | a table of 16 `GetSlot`s in each subscriber, each counting its holders (the issuer and every leg) and a count of the subscriber per leg (`GetSlot::leg`), because the port lets an engine mint a callback per leg (`SessionEngine::get_on_wire`'s doc); and the C door's `GetPlace` counts the same legs a second time for `z_get` (`fan_get`) |
| the entity rows, whose callback is a `(call, context, drop)` triple and whose undeclare waits for its last call (P11) | a count of the subscriber's shared part in every subscription's context (`own_sink`), its lodging (`LentCore`, `SubscriberCore`), the place's holds and keeps (`AdvSubKept`: `core_hold`, `miss_keep`, `forms_keep`, the anchors' rooms) |
| a session lock, and the ring of cached samples in its region | a second lock and a heap count around the ring (`CacheStore` is an `Arc<Mutex<Ring>>`), a boxed lender (`Box<dyn CacheBytes>`, `SessionCacheBytes` holding the engine) whose every use takes the engine's own lock of the ring and parses its head again (`RecordRing::over`), and owner ids the ring hands out (`register`) and forgets on a drop (`RingCache::drop`) |
| the engine's deadlines, read as one minimum each wait (`CoopEngine::idle_wait`) | periodic jobs held as `Arc<dyn Fn() -> bool>` (`wz_capi_port::Tick`), cloned at each run (`Tickers::take_next_due`), each upgrading a weak count of its subscriber or holding a count of its beacon (`BeaconPublisher`) |
| the session's listener rows (the matching listeners) | `MissRooms`, a lock, a condition variable and a book of rooms lodged behind a count, fired through a lent `MissHandlers` |

The counts are there because the host is a party outside the session: it reaches the session
through the port, and the session hands its callbacks contexts it cannot name. Architecture
section 2 says the other way round (P3: one owner, the session, and no reference counting inside
it; P5: a trait object only where a program supplies one; P11: a callback's lifetime is its
row's), and section 3 says the port leaves the package build. zenoh-pico's own advanced feature is
written the session's way: it calls its session's entry points and keeps one counted state
(`_ze_advanced_subscriber_state_rc_t`), with nothing beside the session's rows but its two
hash maps of sources.

### 7.3 The structure

The advanced subscriber and publisher are ROWS of the session, and everything the session does
for them names the row and not a count.

- **R1. Two tables of advanced rows, lent from the session's region at the open.** The
  extension's rows (`AdvancedRows`) join the plan the arena is reserved from, beside
  `TransportRows`, `SessionRows` and `PlaceRows` (architecture 5, step 6a): a subscriber row
  holds the machine (`State`, its two source tables and its options) and its cancellation
  token; a publisher row its sequence number, its cache's bound, its beacon's period and mode and
  the last number beaconed. A row is reached by a generation-checked handle (P3, P10), `AdvRow`,
  under the session's lock. An engine that reserves no region (the tokio engine) lends the
  tables from its heap, as it keeps a cache's samples there (`cache-heap`).
- **R2. A callback's context is the row's handle.** The subscriptions (the subscriber's own, the
  late publishers', the heartbeats'), the cache's queryable, the gets and the jobs each hand the
  session a triple whose context is the `AdvRow` and whose call is one static body of the
  extension per kind. A call resolves the handle under the lock; a handle whose row was let go of
  resolves to nothing, by its generation. The undeclare's wait for a running call is each session
  row's own protocol (P11), as it is for every plain entity, so no context holds a count and the
  drop of a context lets nothing go.
- **R3. A get is the session's one get row.** The port states what the cooperative engine already
  does: `get_on_wire` takes one callback, which the engine drops once, when the get's row ends
  (after its last leg's Final or its deadline). An engine that issues a query per leg (the tokio
  engine's registry fan) counts its own legs, where they are its fact. Then the subscriber's table
  of gets, the holders' count and the per-leg counts go, and so does the C door's count of legs in
  `GetPlace`. What ends an advanced get (`Finish`: the history, a sequenced source, a
  timestamped source) is the get's tag beside the row in its context: the source's slot in its
  table, which a source with a get in flight keeps against a new source (it is not idle:
  `SourceState::idle`). The sweep (`advanced-retention`, off in the preset) lets a source go
  whatever it waits on (`reclaim_expired_sources` tests its retention alone), so there the tag
  also names the slot's generation (decided in 7.6).
- **R4. A job is a deadline of the engine with a row.** A job entry is `(AdvRow, kind, period,
  due)` and its run a static body per kind (the beacon, the re-ask, the sweep), read by the same
  minimum as the gets' deadlines; `Tick` stops being an `Arc<dyn Fn>` and a run clones nothing.
- **R5. The ring under the session's lock, keyed by the row.** The cache's records and a
  subscriber's held-back samples carry the row (and the source's slot) as their owner, the ring is
  reached through the session under its one lock, and a row's undeclare forgets its records. The
  cache store's `Arc<Mutex<Ring>>`, the boxed lender, the engine's second lock and the ring's
  owner counter go. The record's form is the ring's and stays (7.6 asks whether one kept-sample
  form serves the ring and `z_sample_clone`).
- **R6. A miss listener is a row of a listener table keyed by its subscriber's row**, as a
  matching listener is a row of the session; a miss is fired by walking that subscriber's rows.
  The rooms' lock, condition variable and lodging go; the wait for a running call is the row
  protocol's.
- **R7. The declarations are zenoh-pico's sequence over the rows.** Write the row; declare the
  subscriber, the history get, the late publishers' subscription, the heartbeats' subscription
  and the token in zenoh-pico's order, each through the session's own body; on a refusal retract
  what stands through the one undeclare body. The publisher likewise: the publisher, the cache's
  queryable, the token, the beacon. With R1 to R6 the place keeps only the handle's row, so
  `AdvSubKept`, the lodgings, the holds, the keeps and the forms' keep have nothing to hold.

What does not move: the machine (`State`: ordering, holding back, flushing, misses) and the
plans (the keys, the selector parameters, the `_time` grammar) are pure and stay as they are;
the rulings of `feat-adv.md` sections 4 and 6 stand (O5 in particular: there is one host, written
over the rows once, and both engines host it, the tokio engine by lending the tables from its
heap and counting its own legs); no receive path of a plain subscriber changes.

### 7.4 What each declaration does, body by body (AD4)

`ze_declare_advanced_subscriber`, zenoh-pico (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
`z_result_t ze_declare_advanced_subscriber(`) against wz (`declare_subscriber_state` and what it
inlines):

| step | zenoh-pico | wz now | wz under 7.3 |
|---|---|---|---|
| take the closure and the options | copies the options struct | consumes the closure, reads the options into `AdvancedSubscriberOptions` (615) and the forms (`PicoSubscriberForms::form`, 2,710, out of line) | reads the C options where they lie, writing the row's options |
| the state | `_ze_advanced_subscriber_state_new` (one `z_malloc`, one count) | a place of the session's (`Slot::take_entity`), `Answering::write_at` of the state and the kept part, a count of the closure in the entity, a hold of the place for the host's part, the forms lodged with a keep, the miss set lodged with a keep, `LentCore`, the shared part written in place (`Shared::write_in`: 16 `GetSlot`s, the machine's lock, the token) | the row written in its table (R1) |
| the subscriber | `z_declare_subscriber` with `(callback, drop, state count)` | `declare_subscription` with `own_sink` (a count of the shared part) | the session's declare with `(call, AdvRow, none)` (R2) |
| the history get | `_ze_advanced_subscriber_initial_query` (a `z_malloc`'d context, one count, `z_get`) | `issue_history_query`: a `GetSlot` claimed and opened, its fan registered, a leg minted with a count | the session's get with `(call, AdvRow + History, drop)` (R3) |
| late publishers | `z_liveliness_declare_subscriber` with a count | `declare_liveliness_subscription` with a count | as the subscriber (R2) |
| heartbeats | `z_declare_subscriber` on `<key>/@adv/pub/**` with a count | the same through `declare_subscription` | as the subscriber (R2) |
| the periodic re-ask | none at the declaration: a task per source, spawned when the source is first met | `start_job`: an `Arc` closure over a weak count, started on the engine | a job entry `(AdvRow, Reask)` (R4) |
| the detection token | `_ze_advanced_subscriber_ke_suffix`, `z_keyexpr_join`, `z_liveliness_declare_token` | `declare_detection_token` (483) through `entity_adv_ke` | the session's token body |
| a refusal | `_ze_advanced_subscriber_undeclare` of what stands | the host's drop of what stands, then `retire_entity` of the place | the one undeclare body over the row |

`ze_declare_advanced_publisher`, zenoh-pico (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
`z_result_t ze_declare_advanced_publisher(`) against wz:

| step | zenoh-pico | wz now | wz under 7.3 |
|---|---|---|---|
| the options | copies the struct, refuses a heartbeat of period 0 | the same refusal; the QoS read (`PublisherQos::declared_by`), the options turned into `AdvancedPublisherOptions` (505) | the same refusal, the options written into the row |
| the key | the loaned key, borrowed | the key's text copied into a `String` (`keyexpr_str(keyexpr).to_owned()`), moved into the composite | the publisher row's key, as a plain publisher's |
| the publisher | `z_declare_publisher` | `PicoPlane::new` (the session, its clock and time, the QoS) moved into `AdvancedPublisherOn::declare_in` (2,405), which declares through the plane | the session's publisher body |
| the state | one `z_malloc`, one count, only with miss detection | the composite in a place of the session's (`Slot::try_fill_in_place`) | the row (R1) |
| the cache | `_ze_advanced_cache_new`: the queryable on `<key>/<suffix>` and a heap ring | `CacheStore::in_ring` (an `Arc`, a lock, a boxed lender holding the engine), the queryable through the plane | the queryable with `(call, AdvRow, none)`, the records owned by the row (R5) |
| the token and the beacon | `z_keyexpr_join`, `z_liveliness_declare_token`, `z_declare_publisher` of the beacon and a spawned task with a weak count | the token through the plane; the beacon publisher behind an `Arc` its timer's tick holds | the token; the beacon as a job entry `(AdvRow, Beacon)` sending on the beacon's publisher row (R4) |
| a refusal | each arm clears what stands | `Declared::retract_on` in zenoh-pico's order | the one undeclare body over the row |

Neither table shows a step zenoh-pico does that wz leaves out or one wz does that zenoh-pico does
not, beyond `feat-adv.md` 12.1 (B1 to B6); every row's difference is the form the step is
written in: a place, a lodging and counts where zenoh-pico has one counted state and the session's
entry points. So the declarations shrink with the structure, not before it.

### 7.5 Steps

Each step lands on its own with its tests; none changes a plain subscriber's receive path (the
pico-compare subprofile counts `count_sub`, a plain subscriber); each estimate is of the API twin
and is an estimate from the bodies of 7.1. The order is the dependency order.

| step | what | needs | estimate (API twin) | owner |
|---|---|---|---:|---|
| AS1 | the port's get takes one callback, dropped once when the get ends; the cooperative engine passes the callback it has (it mints once today); the tokio engine counts its own legs; the C door's `GetPlace` and the host's holders' count go | nothing | -1,200 to -1,800 (the host's `GetSlot` holders and per-leg counts, the C door's leg count in `fan_get`); revised to -400 to -700 when written (section 6) | the sessions lane with this one: it changes `wz-capi-port`, both engines and `wz-capi-pico/src/get.rs` |
| AS2 | the extension's tables in the region (R1), the subscriber's and publisher's places reduced to a row handle | AS1 | -2,500 to -4,000 (`AdvSubKept`, the lodgings and holds, `Strong<Shared>`, the composite's place) | this lane |
| AS3 | contexts are row handles (R2), the get's `Finish` its tag (R3) | AS2 | -1,000 to -1,800 (`own_sink`, `GetSlot`, `Finish`'s owned zid) | this lane |
| AS4 | jobs as deadline entries with a row (R4) | AS2; `Tick` changes for the tokio engine too | -600 to -1,000 (`start_job`, `Ticker`, the weak upgrades, `BeaconPublisher`'s count) | this lane with the engine's owner |
| AS5 | the ring under the session's lock, keyed by the row (R5) | AS2 | -1,200 to -2,000 (`CacheStore`'s lock and count, `RingCache`, `SessionCacheBytes`, the engine's second lock, `register` and `forget`) | this lane |
| AS6 | miss listeners as rows (R6) | AS2 | -800 to -1,400 (`MissRooms`, its lodging, `fire_adv_miss`'s walk) | this lane |
| AS7 | the declarations as zenoh-pico's sequence over the rows (R7) | AS2 to AS6 | what is left of `declare_subscriber_state` over 3,300 and of `ze_declare_advanced_publisher` over 2,700 after the steps above, read then | this lane |

Together about -7,300 to -12,000 (estimate). What remains past them is the protocol's own code of
7.1, chiefly the machine's holding back through the ring's records (about 6,000 over zenoh-pico's
sorted maps) and the cache's records (about 6,700 over its heap ring): the form of a kept sample,
which 7.6 asks about before any step is planned on it.

AS2 and AS3 rest on R2, which 7.7 reads false: a context keeps its count of the subscriber. What
stands of the two, and the form AS4 to AS6 take with the counts kept, is written there. AS5 to AS7
are read in 7.8: R5 holds in part, and AS5 is written in that part (section 6); AS6 is a change of
the port and of both engines, split there; AS7 waits for it.

### 7.6 Open, to read before a step

- **One kept-sample form.** The ring writes a sample into a record (`RecordRing::write`) and reads
  it back through `RecordView` and `held`; the C door keeps a sample for `z_sample_clone` as a
  `KeptSample` (`wz-capi-pico/src/pubsub.rs` @ `pub(crate) struct KeptSample {`) in a place of
  its own with its parts' bytes beside it. Two forms of one fact (P4: an owned message exists only
  in a pool). Whether one form serves both turns on a reading not made: a ring packs samples of any
  size and lets the oldest go as it wraps, a pool of places holds a bounded count of bounded
  places; which of the two the cache's `max_samples` and the subscriber's hold-back need, and
  what the pico preset's limits make of each, decides it.
- **The context word's budget (decided).** A get's context word names the subscriber's row by its
  index and the get's tag: its kind (the history, a sequenced source, a timestamped source: two bits)
  and, for a source's get, the source's slot and that slot's generation (next point). It does not name
  the row's generation: a row's undeclare cancels its gets through its token, and the token's cancel
  returns only once every fan is dropped, which follows each get's callback's drop (AS1), so no get's
  callback outlives its row. The budget is `ceil(log2(MAX_ADVANCED_SUBSCRIBERS)) + 2 +
  ceil(log2(MAX_ADVANCED_SOURCES)) + G <= usize::BITS`, with G, the slot generation's bits, at least 16
  where the generation is built (a stale tag taken for a reused slot once in 65,536 reuses of that
  slot while a get is in flight) and 0 where it is not. AS3 states it as a `const` assertion over the
  limits, so a build whose limits exceed it is refused when it is compiled, the limits named in the
  message, and AS3 reads the presets' limits against it. The triple does not grow a word: a build that
  would need one is refused instead, and its limits are what to change.
- **The retention sweep (decided): the tag names the generation.** With `advanced-retention` the sweep
  lets a source go whatever it waits on, as `reclaim_expired_sources` tests its retention alone, and
  AS3 cites upstream's sweep for it. A source's slot then carries a generation, moved on each time the
  slot is let go, and a source's get names the slot and that generation: a get whose source was let go
  finds another generation in the slot and finishes nothing, and a source newly in the slot is not
  finished by an older get. Sparing a source with a get in flight would keep a source the sweep's
  retention says to let go. Without `advanced-retention` no source is let go while its get is in flight
  (`SourceState::idle`), and the generation is not built (G = 0).
- **The tokio engine's L3.** Architecture section 3 has the tokio engine drive the same L2/L3; until
  it does, R1's tables are lent from its heap and R3's legs are counted in its own engine. A step
  of this section that cannot keep the tokio host green on its own is split there, not bridged.

### 7.7 A premise read false: a callback's context keeps its count (AS2, AS3)

R2 says a callback's context is the row's handle and that the drop of a context lets nothing go,
because the undeclare of every session row waits for its running call (P11). That holds for an
undeclare made outside a callback and not for one made inside one, which the doors admit:
`free_advanced_subscriber` (`crates/wz-capi-pico/src/advanced.rs` @
`unsafe fn free_advanced_subscriber(`) waits for the closures unless it is made from inside a
callback, and the cooperative engine lets a subscriber row a call of which runs go once that call
ends (`crates/wz-capi-coop/src/engine.rs` @ `fn undeclare_subscriber(&self, row: EntityRow) {`).
The host calls the program's sample callback from inside `on_live`, `on_reply` and the flushes,
with the machine's guard held (`shared.lock().handle_live(view, now)`). A program that undeclares
the advanced subscriber there retracts the subscription, whose callback the engine lets go of at
the end of the call, and returns; under R2 the row would be let go of then, with `on_live` still
borrowing its machine, and a declaration made next in the same callback would be handed the same
row. So the row may go only with the drop of the last callback that can still be running: that drop
lets the row go, and the row needs a count of the callbacks that stand. That count is the
subscriber's lodging now (`Strong<Shared>` in its place's `SubscriberCore`), and zenoh-pico keeps
the same count for the same reason: each of its callbacks holds a count of the one state
(`_ze_advanced_subscriber_state_rc_t`).

What follows for the steps:

- R1 holds as it stands: the subscriber's place is already a row of the session's region
  (`Slot::<AdvSubPlace>::take_entity(.., Kind::AdvancedSubscriber)`, lent by `PlaceRows`). R2
  does not: no step removes the contexts' counts, and the parts of AS2's and AS3's estimates that
  counted `Strong<Shared>`, `own_sink` and the counts each context holds as going are withdrawn.
- What stands of AS2: the place keeps several counted parts of one subscriber (the host's part with
  the hold of the place, the miss set's lodging and keep, the forms' lodging and keep, the sample
  closure counted in the place), where one count could stand for all of them, as zenoh-pico's one
  count does. To read before a step is planned on it: the owned miss listeners' handles outlive
  the subscriber's owner, which R6 bears on.
- What stands of AS3: the get's `Finish` as a tag of the source's slot (R3's second half and the
  word of 7.6) does not rest on R2.
- R4 to R6 stand with each context a count of the subscriber (a weak one for a job, as now). AS4
  writes a job as one static body per kind over that count, which the engine's table holds and
  moves out for the job's run, so a run clones nothing (section 6).

A finding of the same reading: the teardown cancels the gets through the token, whose `cancel`
waits until every registered fan is dropped (`crates/wz-capi-port/src/cancellation.rs` @
`pub fn cancel(&self) {`), and a get's fan is dropped at its end, after its callback's drop
(`GetSlot::end`). A program that undeclares the advanced subscriber from inside a sample the host
delivers out of a recovered reply (`on_reply`, then `handle_recovered`) waited there for the fan of
the get whose callback was running. Established and fixed in `4ee6961bd8` (section 6): a teardown
made while its thread holds the machine for a delivery cancels without waiting, and every delivery
reads `closing` under the lock. The row then stands past the teardown by the count each get's
callback holds, which 7.6's reading of the token's wait as what keeps a get's callback within its
row's life no longer carries alone: the count does.

Read with it and left as upstream has it: a teardown made inside one sample of a run the machine
hands on (a recovered sample that fills a hole and the held samples after it, `deliver_and_flush`)
does not stop the rest of that run, which is delivered to the callback in the same call, as
zenoh-pico's machine calls its callback for each sample of the run under its state's lock
(`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
`static inline void __unsafe_ze_advanced_subscriber_deliver_and_flush(`). A delivery that takes
the machine after the teardown reaches nothing.

AS2, read (not yet written). Besides its owner and the sample closure counted in it, an advanced
subscriber's place (`AdvSubKept`, `crates/wz-capi-pico/src/advanced.rs` @
`pub(crate) struct AdvSubKept {`) keeps three parts, each lodged with a count of its own and a hold
or keep of the place that the count's last let-go drops:

- the host's part (`core`, `core_hold`): its counts are the contexts' (7.7), and they stand;
- the miss listeners' set (`miss`, `miss_keep`), counted by the owner's `AdvSubState::miss`, by the
  host's lent listener (`fire_adv_miss`, let go of by `let_go_miss_set`) and by each owned
  listener's handle. The host's listener lives in the host's part, whose hold keeps the place, so
  it needs no count of the set; the owner reaches the set through the place. Only an owned
  listener's handle outlives the owner, and a keep of the place stands for it as one stands for
  an anchor. So the set can be a field of the kept part, written with it and dropped with it,
  with no lodging, no count and no `miss_keep`, each owned handle holding a keep of the place
  parted into its one pointer (as `HeldIn::into_place` parts a hold; `KeptIn` needs the same
  pair) and its room in `_pad[0]` as now. This goes: the set's lodging and `Strong<MissRooms>`'s
  drop (229 B in 7.1), `lodge_miss_set`, `let_go_miss_place`, `let_go_miss_set` and the count's
  traffic at each declare and drop of a listener (AS2a, the door alone);
- the forms (`forms`, `forms_keep`), counted by the host's `FormsHandle` (`Kept::lodged`) and by
  each entity's key, whose keep the engine's rows hold past the subscriber. Folding them into the
  place's count asks the port's `Kept` for a form over a count kept elsewhere (the door's
  `KeptIn`), a port change (AS2b).

AS2a and AS2b, written (section 6). The reading of the forms above is false in one part: they cannot
be folded into the place's count and ended with the place. The forms hold weak counts of their
entities' anchors (`PicoSubscriberForms::answered`), and each anchor's room keeps the place until
its last weak count goes (`vacate` in `crates/wz-capi-pico/src/advanced_forms.rs`): a place that
ended the forms would wait for those keeps, which wait for the forms, so it would never go back.
The forms have one holder instead, the host's subscriber, which reads them only while it declares
and while it goes to the background (`EngineSubscriber::background`, which hands its names to
`DeclarationForms::retain`); so they lie in the subscriber's state, lent with no count, and go with
the state, after the subscriber. The port's `Kept` gains no form over a count kept elsewhere. The
miss listeners' set is the one part several holders reach apart, and the place ends it
(`KeptPast::END`).

Read with them and not changed here: the connectivity listeners' kept part (`Listener` in
`crates/wz-capi-pico/src/connectivity.rs`) makes its delivery's lock where it lies
(`Delivery::write_in`, `mutex_in`) and is never dropped: its place keeps it in `ManuallyDrop`, and
`Delivery::retire` takes the closure out and leaves the lock. In an image whose lock is a kernel's
object (the `kernel` arm of `wz_platform::os`, whose `Drop` calls `wz_os_mutex_destroy`), a
listener's lock is then not destroyed when its place goes back. `KeptPast::END` is where that kind
would end it; read, not established by a run, and left to the connectivity lane.

### 7.8 R5 to R7 read against the code (AS5, AS6, AS7)

**R5, read in part false: the ring cannot be under the session's lock.** An answer replies while it
walks the cache's records (`crates/wz-ext-pubsub/src/advanced_cache.rs` @ `fn answer_from_ring<`:
the second walk calls the reply for each record it keeps), so whatever lends the records is held
across the replies. Each reply takes the query's link's place and then the session
(`crates/wz-capi-coop/src/engine.rs` @ `fn send_reply(`: "The query's link's place is taken
before the session"), and a reply to the session's own get hands the reply to the program's
callback on the replying thread (`self.make_get_call(call, &reply);` in the same body). Under the
session's lock an answer would take the link's place after the session, against the order every
send keeps, and call a program's callback with the session held (D8). So the ring keeps one lock of
its own, taken before the link's and the session's, as zenoh-pico's cache keeps its `_mutex` beside
its session (`vendor/zenoh-pico/src/collections/advanced_cache.c` @
`static void _ze_advanced_cache_query_handler(`); zenoh-pico copies the samples into an outbox under
it and replies after, where wz replies from the records under it and copies nothing.

What else R5 names stays, each for a reason of 7.7's kind:

- The ring's owner counter (`crates/wz-ext-pubsub/src/advanced_cache/ring.rs` @
  `pub(super) fn register(&mut self) -> u32 {`). A queryable's row outlives its retraction by a
  call still running (P11), and that call's handler holds the cache's samples; an owner named by the
  publisher's row would be handed to the next publisher of the row while the old handler can still
  read it, and the old cache's drop would forget the new one's records. The counter hands out an id
  no live record carries.
- The boxed lender holding the engine (`crates/wz-capi-pico/src/advanced_plane.rs` @
  `struct SessionCacheBytes(`). The handler, in a row of the engine, is the samples' last holder
  when its call outlives the retraction, and the cache's drop forgets its records through the lender
  then; the engine's count is what makes that reach sound.

What goes is the third lock: the store's own `Mutex` around the samples, which a ring cache took
around the ring's at every put and answer, and the publisher's lock of its unheld key, taken at every
put. A ring cache's owner and bound are fixed when it is made and its records lie under the ring's
lock, so it needs none; the key is the publisher's (written as AS5, section 6).

**R6, read: a change of the port and of both engines.** The miss listeners' rooms
(`crates/wz-capi-pico/src/advanced.rs` @ `pub(crate) struct MissRooms {`) wait, in a retraction made
outside a callback, for the call that runs the listener, as zenoh-pico's undeclare does
(`_z_sync_group_wait`, cited at `fn remove(&self, index: usize, background: bool) {`). The session's
listener rows do not wait: a matching listener's undeclare takes its row out and lets its callback go
there (`crates/wz-capi-coop/src/engine.rs` @ `fn undeclare_matching_listener(&self, id: MatchId) {`),
and a row whose call runs is let go of by that call's end (P11). A miss listener as a row of the
session therefore needs, besides a table of rows keyed by the subscriber's row in the region and a
walk of one subscriber's rows: a port entry for an extension's listener row, which the engine holds
and walks without reading what it fires; and a wait in the row protocol for a retraction made
outside a callback, or a miss listener whose undeclare returns before its callback does, unlike
zenoh-pico's. Both engines host it (the tokio engine's table on its heap, as R1). Split: AS6a the
port's listener row with its wait, both engines, owned with the sessions lane; AS6b the door's miss
listeners as those rows, the rooms, their lock and condition variable gone. Not written here.

**`KeptPast::END`, decided: kept.** While AS6 is unwritten its one user is the advanced subscriber's
kept part (`end_miss_set`). The connectivity listener's kept part takes it too: `Listener`'s
`KeptPast` impl (`crates/wz-capi-pico/src/connectivity.rs` @
`impl crate::object_slot::KeptPast for Listener {}`) gives an `END` that drops the part where it
lies, which runs `Delivery`'s drop (a retire of a gate the hub's retire already emptied) and then
the gate's lock's, so a kernel's lock is destroyed as its place goes back. When AS6b lands, that
listener is the trait's one user, so the trait is not deleted. The change is the connectivity lane's
file and is left to it, as 7.7 says.

**R7, read: the publisher's half has no step of order left.** The publisher already declares in
zenoh-pico's order (the cache's store, the publisher, the cache's queryable, the token, the beacon)
and retracts through one body in its order (`Declared::retract_on`); what is left of
`ze_declare_advanced_publisher` over zenoh-pico's is the place and the forms, read once AS2 to AS6
stand. The subscriber's half needs AS6b, as R7 says.

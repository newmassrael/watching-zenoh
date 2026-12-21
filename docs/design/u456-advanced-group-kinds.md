# U4, U5, U6: advanced, the group and the get, query and token kinds at zenoh-pico's shape

Status: design, 2026-11-30, on `def2719abe` (int-1130a). Rows U4, U5 and U6 of the byte plan for
`pico-api-coop-nostd` (the twin) under zenoh-pico's 280,287 B (`plan.md` sections 1.3, 4 and 5.2): the
three structures the plan priced (-10,000, -10,000 and -6,000) and no lane had stepped. It applies
`docs/c-abi-architecture.md` P1 (one fact, one owner), P3 (region memory), P5 (static composition) and
P11 (a callback's life a property of its row), and steps past the lanes that own each area:
`docs/c-abi-migration/advanced-as-kind.md` sections 5 and 10 (B8, S5, U4a to U4g), `group-face.md`
(G0 to G6, U5a to U5c), `kinds-cost.md` (K1 to K6), `entity-machine.md` (E1 to E5) and `get-querier.md`.
Nothing here was built or measured by this note.

## 0. Reading

The explain report of the twin at `def2719abe`
(`.claude/worktrees/chk-c-1129/crates/target/size-ledger/explain-pico-api-coop-nostd.json`, 582,686 B,
zenoh-pico at its pin `6a881c21dad1` 280,287 B). Every wz figure is a whole body summed over every area
the line tables split it into, named as the explain names it with its module paths and generic
arguments dropped; every zenoh-pico figure is a body or a file (the explain's owner, summed over the
areas) of the same report. The per-body dump of the client case was empty when read, so this note
reads the twin alone; every step is expected to leave `pico-client-coop-nostd` unchanged (the client
links no advanced, group, get, queryable or token body), and main reads it at each step to confirm.

By job (the plan's classifier, `plan.md` 1.3):

| job | base `1a462b7ffa` | `def2719abe` | zenoh-pico | excess now |
|---|---:|---:|---:|---:|
| ADV (owners) | 55,463 | 38,722 | 36,431 | +2,291 |
| GROUP (owners) | 49,997 | 55,910 | 10,598 | +45,312 |
| QUERY (owners) | | 32,641 | 8,239 | +24,402 |
| LIVELINESS (owners) | | 3,863 | 5,522 | -1,659 |

By owner, advanced is at zenoh-pico's already; by body it is not. The 179 bodies of the advanced
entities (a body an advanced owner holds lines of, less `z_open` and the timestamp door) sum to
**56,467 B**: doors 45,698, sessions 4,829, driver 3,070, language 2,365, the rest 505. zenoh-pico's
advanced bodies (its `ze_*` and `_ze_*` bodies and those of its advanced, serialization, time range,
LRU and sequence-number files) sum to **40,151 B**. The 16,316 between them is lines of other owners
inlined into the advanced bodies: the lodge's counts, the locks' entries, the sample views, the gets'
options. That is U4's bar from this tree. The group's excess grew since the base: `multicast_dispatch`
holds 20,403 B of the sessions area, 4,248 of it inlined into the connectivity door's declaration.

## 1. U4: advanced at zenoh-pico's shape to the end

### 1.1 Facts with more than one holder

| fact | holders today (file @ item) |
|---|---|
| a kept sample written into the ring | `crates/wz-ext-pubsub/src/advanced_cache/ring.rs` @ `pub(super) fn keep(` (a put's body and stamps) and @ `pub(crate) fn place(` (a held sample's view), each with its own loop for room; outside the nostd images a second form, `crates/wz-ext-pubsub/src/advanced_cache.rs` @ `pub struct CachedSample {` and @ `struct HeapSamples {` |
| the selector's parameters of a cache query and a recovery get | read by `advanced_cache.rs` @ `fn param_value<'a>(` and @ `fn selector_u32(`, and by the session core's `selector_params`; written by `advanced_subscriber/plans.rs` @ `pub struct GetParameters {` |
| the count of a subscriber's shared part | `crates/wz-capi-port/src/lodge.rs` @ `pub struct Strong<T> {` and @ `pub struct WeakRef<T> {`, and the place's hold, let go at `crates/wz-capi-pico/src/advanced.rs` @ `unsafe fn let_go_core(` |
| which gets a subscriber has outstanding | the host's `advanced_subscriber/host.rs` @ `pub struct GetRows<E: EngineHolder> {`, @ `struct Rows<E: EngineHolder> {`, @ `struct GetCancel<E: EngineHolder> {`, and the session's get row (`SessionTables::pending_gets`, its `GetRecord::Recovery` place) |
| how a get is issued | the host's `host.rs` @ `fn issue_get<E: EngineHolder>(` through `SessionEngine::get_on_wire`, and the door's `crates/wz-capi-pico/src/get.rs` @ `pub(crate) fn issue_get(` and @ `pub(crate) fn fan_get(` |
| the `@adv` key read back | `advanced_subscriber/plans.rs` @ `pub fn parse_heartbeat_source(`, the late publisher's arm `host.rs` @ `fn on_late_publisher_detected<`, and `host.rs` @ `fn detection_key(`, beside the writer `crates/wz-ext-pubsub/src/advanced_ke.rs` @ `pub fn write_entity_adv_ke(` |
| a source's held samples | found by walks of the subscriber's span by owner (`advanced_subscriber/state.rs` @ `struct Outlet<'a> {`, its `held` and `find`), beside the per-source table that names the source but heads none of its records (`state/sources.rs` @ `pub(super) struct Sources<K, V> {`) |
| an advanced subscriber's entities declared | `host.rs` @ `pub trait Declarer<E: EngineHolder> {` (one method per entity: `heartbeat`, `late_publishers`, ...) beside the engine's one `declare_entity` (entity-machine E5) |
| the engine as advanced reaches it | `crates/wz-capi-port/src/engine.rs` @ `pub trait EngineHolder:` over `SessionEngine`, kept in the twin for advanced alone while the doors move to the core (U1 P1, P2) |

Not a second holder, by ruling: the subscriber's ordering lock (`host.rs` @ `struct Shared<E: EngineHolder> {`)
stays while no callback is called under the session's lock (advanced-as-kind 10.8, S5); the ring and
the hold-back stay two spans over one record form (10.2, B8).

### 1.2 The end state, one owner per fact

| fact | its one owner | zenoh-pico's owner | zenoh-pico bytes |
|---|---|---|---:|
| a kept sample: form, write, read | `advanced_cache::ring` (`RecordRing`: one `keep` with the room as data, one `held`) | `src/collections/advanced_cache.c` (`_ze_advanced_cache_add`), `src/collections/lru_cache.c` | 2,576 + 1,527 |
| a cache's answer | one walk of the selector by the session core's parameter reader, one walk of the records | `_ze_advanced_cache_query_handler` (inlined from `include/zenoh-pico/net/sample.h`), `src/utils/query_params.c` (base) | 1,617 |
| the publisher's block: stamp, retain, beacon decision | `crates/wz-capi-pico/src/advanced_block.rs` @ `pub(crate) struct Block {`, the put the plain put stamped from it | `src/api/advanced_publisher.c`, `include/zenoh-pico/api/advanced_publisher.h` | 4,785 + 706 |
| the subscriber's state and its count | the subscriber's place, counted once | `src/api/advanced_subscriber.c`, `include/zenoh-pico/api/advanced_subscriber.h` (`_ze_advanced_subscriber_state_t`, one count) | 15,357 + 3,339 |
| a source's sequence and its held samples | the source's row, heading the chain of its held records | the per-source sorted map in `advanced_subscriber.h`, `include/zenoh-pico/collections/seqnumber.h` | (above) + 229 |
| the `@adv` key read back | one reader, called by the liveliness, heartbeat and detection arms | `_ze_advanced_subscriber_parse_liveliness_keyexpr` | 638 |
| a recovery, history or periodic get | an ordinary get row issued by the door's one issue (U6-1), its reply callback over the subscriber's place | `_ze_advanced_subscriber_run_query`, `_ze_advanced_subscriber_populate_query_params`, then `z_get` | 737 + 1,201 |
| a periodic job | the session's job relation (`crates/wz-session-core/src/periodic_jobs.rs` @ `pub struct PeriodicJobs<J, H, M: DueMoves = NoMoves> {`, `Tick::Raw`) | `src/runtime/executor.c` (its periodic tasks) | (LINKS) |
| the time range | `crates/wz-ext-pubsub/src/pico_time_range.rs` | `src/utils/time_range.c` | 2,369 |
| serialization | `crates/wz-capi-pico/src/serde.rs` | `src/api/serialization.c`, `serialization.h`, `endianness.h` | 4,886 + 457 + 200 |

zenoh-pico's advanced files sum to 36,431 B by owner and its advanced bodies to 40,151 B whole; the
end state is the twin's advanced bodies at or under 40,151.

### 1.3 Steps

"Bodies" are the twin's at `def2719abe`, whole. U4-1 to U4-3 were written on `adv-kind-1130` and are
on main (4.1); their figures are the lane's expectations, and their rows' hashes are main's commits.

| step | change | bodies (B) | twin (est.) | waits on | tests |
|---|---|---|---:|---|---|
| **U4-1** (B8a, `0331cbf71c`) | one out-of-line writer `RecordRing::keep(owner, room, body, stamps)`; `place` keeps through it | `RecordRing::write` 928, `Outlet::hold` 1,161, `RecordRing::pop_tail` 289, `::oldest_of` 267 (2,645) | -300 to -700 | nothing | the lane's: a cache's keep lets its own oldest go past its bound, then the ring's oldest of another owner (red if the bound keeps the owner's oldest); the hold-back's keep refuses while every record is live (red if the spare keep pops a live tail); `a_record_that_finds_no_room_lets_the_oldest_go_whoever_kept_it`, `two_caches_share_the_ring_and_each_answers_its_own` |
| **U4-2** (U4b, `567038f846`) | a cache query's three parameters read in one walk by the session core's reader; the cache's own `param_value` goes. `selector_u32` was to go with it and stays, as the reader of an `_sn` bound (`advanced_cache.rs` @ `fn selector_u32(text: &str) -> Option<u32>`, called by `parse_sn_range`) | `answer_cache` 3,507, `param_value` 603, `selector_u32` 429, `RecordRing::held` 849 (5,388) | -300 to -700 | nothing | `param_value_extracts_selectors` and `a_selector_value_is_read_as_a_u32_is` moved onto the one reader; `the_cache_filter_resolves_every_form_the_grammar_accepts`, `a_cache_read_with_zenoh_picos_reader_answers_its_ranges` (red if a parameter is read past its `;`) |
| **U4-3** (U4g, `190c60547e`) | the subscriber's four entities declared by one entry (`Declarer::entity`, `EntityRole`) | `PlainEntities as Declarer::heartbeat` 865, `::late_publishers` 349 (1,214) | -300 to -700 | nothing | the lane's: each role declares its entity under its own order (red if two roles share an order); `advanced_subscriber_faces.rs` (`tests/it`) |
| **U4-4** (S5a) | the place's count is the one count of a lent subscriber part: a `Strong` of a lent part is a hold of its place, a `WeakRef` a keep | the place's `core_hold` and `let_go_core` 42, `let_go_weak` 23, the lodge's lines for a lent part (`wz_capi_port::lodge`, 2,567 B of lines inlined into `declare_subscriber_state`, `periodic_job`, `end_get`, `drop_advanced_subscriber` 1,112 and others) | -600 to -1,200 | nothing (the boxed form of the zenoh-c ABI keeps the lodge's counters) | advanced-as-kind 10.3's: a part stands while a get's callback or a job holds it after the handle went, and the place goes back once the last lets go (red if the place goes with the handle, or stays after the last hold); a part refused part way gives its place back |
| **U4-5** (U4a) | after U4-1 the publish keeps by one call into the ring's writer, the stamps the plain put's own | `Block::publish` 2,536, `ze_advanced_publisher_put` 730 (3,266) | -400 to -800 | U4-1 | `the_put_body_carries_the_hosts_time_and_a_refused_time_takes_no_number`, `a_sample_the_host_could_not_send_is_not_kept`; new: a put's kept record carries the stamps the wire carried (red if the keep stamps again) |
| **U4-6** (U4c) | the publisher's declaration one out-of-line sequence over the options; the beacon's job holds a keep of the publisher's place, not an `Arc<Sequenced>` and its `Weak` | `ze_declare_advanced_publisher` 4,585, `beacon_run` 269, `beacon_let_go` 33, `free_advanced_publisher` 272, `Block::retract` 711 (5,870) | -800 to -1,500 | U4-5 | `the_tick_is_the_beacons_decision_and_ends_with_its_holder`, `no_heartbeat_is_no_job_and_a_period_is_at_least_a_millisecond`, `a_base_whose_adv_key_is_refused_is_refused_before_anything_is_declared`; new: a beacon that runs after its publisher went sends nothing and ends (red if the keep upgrades a let-go place) |
| **U4-7** (U4d) | after U4-4 the subscriber's declaration is zenoh-pico's sequence over the plain declares | `declare_subscriber_state` 5,129, `ze_declare_background_advanced_subscriber` 329 (5,458) | -500 to -1,200 | U4-3, U4-4 | `a_late_publisher_is_detected_and_its_cache_is_recovered` (`crates/wz-capi-coop/src/tests/advanced.rs`); new: a declaration refused at its third entity retracts the two before it (red if one is left declared) |
| **U4-8** (U4e) | one out-of-line search of an owner's next held record, shared by the sequenced and timestamped arms | `State::admit` 2,287, `drain_timestamped` 1,575, `hold_sequenced` 908, `flush_sequenced` 906, `hold_timestamped` 575, `Outlet::find` 543, `Outlet::hand_on` 329 (7,123) | -400 to -900 | U4-1 | `recovery_buffers_forward_gap_and_drains_when_filled`, `timestamp_sequencing_follows_the_hosts_answer`, `miss_detection_numbers_the_samples_whatever_the_sequencing_said` |
| **U4-9** | a source's row heads the chain of its held records (zenoh-pico's per-source sorted map): a held sample is found by its source's chain, in sequence order, not by a walk of the span | the walks U4-8 leaves, `Sources::slot_of` 307, `SourceRow::idle` 249, `vacant_among` 222, `State::periodic_requests` 483, `hand_adv_sample` 240 (1,501 besides U4-8's) | -800 to -1,500 | U4-8; B8's two spans unchanged | new: two sources' held samples interleaved in the span are handed per source in sequence order (red if a source's chain is walked past another's record); a source let go of frees its chain's records once (red if one stays held) |
| **U4-10** (U4f and more) | one reader of the `@adv` key, called by the liveliness, heartbeat and detection arms; one body that turns a publisher's key into a get | `on_late_publisher` 1,592, `on_heartbeat` 1,072, `parse_heartbeat_source` 1,013, `detect_publishers_on` 760, `detection_key` 202, `adv_ke_is_outbound_safe` 77 (4,716) | -600 to -1,200 | U4-3 | `the_adv_key_names_the_id_only_for_a_numbered_publisher`, `a_heartbeat_ahead_of_the_stream_asks_the_cache_for_the_range`; new: the reader refuses a key whose id part is missing or not a number, in each arm (red if an arm accepts what the reader refuses) |
| **U4-11** | a recovery, history or periodic get is the door's plain get: issued by U6-1's one issue with its selector as data, its reply callback over the subscriber's place; the host's get bookkeeping goes | `issue_get` 847, `ask` 1,055, `Finish::run` 1,022, `end_get` 335, `on_reply` 470, `issue_recovery_query` 123, `GetParameters::history` 992, `::recovery` 795, `periodic_job` 674, `on_live` 554 (6,867) | -1,800 to -3,000 | U6-1, U4-4 | `a_gap_is_filled_from_the_publishers_cache`, `a_periodic_query_asks_for_what_followed_the_last_sample`, `a_get_answered_with_several_replies_hands_the_leg_all_of_them`; new: a recovery get still open when its subscriber is undeclared ends once and hands nothing after (red if its reply reaches the state after the undeclare) |
| **U4-12** (U1 P2) | the host over the core's calls, not `SessionEngine`: the forwarding kept for advanced goes, so U1 P1 deletes the port trait in the twin too | U1's own bodies (`u1-one-session-core.md` 5) | counted in U1 | U4-11; U1 P1 | U1's |
| **U4-13** (B8c) | no second kept-sample form: the heap cache keeps each sample as a record in a box of its own | `CachedSample`, `HeapSamples`, `SampleBody::to_cached` (in no nostd image) | 0 on the twin | U4-1 | the heap cache's answer equals the ring cache's for the same samples |

Sum U4-1 to U4-11: **-6,800 to -13,400**, mostly in the doors area (the advanced bodies lie 81 % there),
against the bar of 16,316. The plan's split (sessions -4,000, doors -4,000, driver -2,000) does not hold:
the sessions and driver lines in these bodies are 4,829 and 3,070. What the steps leave:

- the locks' entries inlined into each advanced door (driver 3,070 of the bodies): plan row TD4, one lock
  entry per door, counted there;
- the miss listener's counted call (`fire_adv_miss` 539 and its doors, 1,250 against zenoh-pico's 742): a
  behaviour row kept under D-API-1 (advanced-as-kind 5.2, at most 1,846);
- S5's delivery turn per subscriber row (10.3): kept only if main measures it at or below zero net, after
  U1 S1.

Order: U4-1, U4-2, U4-3 as written on the lane; U4-4; U4-5, U4-6; U4-7; U4-8, U4-9; U4-10; U4-11 after
U6-1; U4-12 with U1; U4-13 last.

### 1.4 Read on main at `027519cb22` (2026-12-03): what is code, the contract, what is left

The advanced pub/sub of the zenoh-pico C ABI (`wz-capi-pico`, the pico preset) is held to zenoh-pico
1.10.2's advanced publisher and subscriber, read in `vendor/zenoh-pico/src/api/advanced_publisher.c` @
`z_result_t ze_declare_advanced_publisher(` and `vendor/zenoh-pico/src/api/advanced_subscriber.c` @
`z_result_t ze_declare_advanced_subscriber(` (cited below as `pub.c` and `sub.c`, by line at the pin). A guarantee stronger
than zenoh-pico's is a switch, off in the pico preset. The Rust and zenoh-c hosts keep zenoh's contract;
where the two contracts differ the difference is data the door hands to the one body (as
`ReplyKeyDialect` in `wz-session-core/src/reply_acceptance.rs` is), not a second body.

**Landed.** The steps of 1.3 that are the code at `027519cb22`, each by the anchor that says so and the
test that holds it:

| step | anchor | test |
|---|---|---|
| U4-1 | `advanced_cache/ring.rs` @ `// Out of line: the cache's put and the subscriber's hold-back keep through this one body.` | `a_bounded_keep_lets_its_own_oldest_go_then_the_rings_oldest_of_any_owner`, `a_spare_keep_lets_no_live_record_go` |
| U4-2 | `advanced_cache.rs` reads the three parameters by `each_param`; the cache's `param_value` is gone (the session core's `selector_params::param_value` is another reader's), `selector_u32` stays as the `_sn` bound's reader | `a_cache_read_with_zenoh_picos_reader_answers_its_ranges` |
| U4-3 | `advanced_subscriber/host.rs` `Declarer::entity`, `EntityRole` | `the_detection_token_is_last_and_the_entities_retract_in_order` |
| U4-4 | closed by S5b: the machine is the subscription row's column (`column.rs` @ `so the machine keeps no lock of its own`) | `a_subscriber_lodged_in_a_lent_core_gives_it_back_once_after_its_last_holder` |
| U4-5 | `advanced_publisher.rs` @ `.keep(body, opts.source_info.as_ref(), timestamp);` | `a_puts_kept_record_carries_the_stamps_the_wire_carried` |
| U4-6 | `wz-capi-pico/src/advanced.rs` @ `// Out of line: one sequence over the options, apart from the door's checks of its arguments.`; the beacon holds `keep_entity::<AdvPubState, AdvPubKept>` | `a_beacon_that_runs_after_its_publisher_went_sends_nothing_and_ends` |
| U4-7 | the subscriber's declaration over the plain declares | `a_declaration_refused_at_its_third_entity_retracts_the_two_before_it` |
| U4-8 | `state.rs` @ `self.ring.as_ref()?.chain_find(chain, order, key)` | `recovery_buffers_forward_gap_and_drains_when_filled` |
| U4-9 | `ring.rs` `Chain` | `two_sources_interleaved_in_the_ring_are_handed_each_in_its_order`, `a_source_let_go_of_frees_its_chains_records_once` |
| U4-10 | the late-publisher and heartbeat arms both read the key by `plans.rs` `parse_heartbeat_source` | `parse_heartbeat_source_round_trips_and_rejects_malformed`; the per-arm test is U4-17's |
| U4-11 | `host.rs` `issue_get` is `engine.get(..)` with a `Finish` tag on `ReplyCallback::of_owner`; the host's get rows are gone | `an_in_flight_recovery_get_at_the_undeclare_ends_once_and_hands_nothing_after` |

**The contract.** Each row is zenoh-pico's behaviour, what the pico door does at `027519cb22`, and the
verdict:

| row | zenoh-pico 1.10.2 | pico door now | verdict |
|---|---|---|---|
| publisher options' defaults | `pub.c` 101-125 | `advanced.rs` 300-381 | same |
| a heartbeat mode with period 0 | refused, `pub.c` 234-240 | `ze_declare_advanced_publisher` gives `Z_EINVAL` | same |
| the publisher's key | `<ke>/@adv/pub/<zid>/<eid or uhlc>/<meta or _>`, `pub.c` 135-167 | `write_entity_adv_ke` | same but the zid's text (U4-17) |
| the zid's text in every `@adv` key | 32 lowercase hex digits, the bytes reversed, leading zeros written (`z_id_to_string`; `src/utils/uuid.c` 38-40), in the publisher's key (`pub.c` 142-150), the subscriber's per-source query key (`sub.c` 102-120) and its token (`sub.c` 1657-1659) | `write_zenoh_hex` (`wz-session-core/src/zid_hex.rs` 93), which drops leading zeros as zenoh does | **differs**: U4-17 |
| the sporadic beacon's publisher | declared with `Z_CONGESTION_CONTROL_BLOCK`, `pub.c` 318-320 | declared with `PublisherQos::pico_default()` (drop) in both modes, `advanced_block.rs` `declare_rest` | **differs**: U4-14 |
| what a periodic beat sends | every tick, `_z_seqnumber_prev(next)`, so `0xFFFFFFFF` before the first put, `pub.c` 169-213 and 202 | `heartbeat_due` sends nothing before the first put (zenoh's rule) | **differs**: U4-15 |
| what a sporadic beat sends | only when `next > last`, `pub.c` 169-213 | `heartbeat_due` | same |
| the beacon's job refused | the declaration gives `_Z_ERR_FAILED_TO_SPAWN_TASK` (-121) with every entity retracted, `pub.c` 344-353 | `self.ticker = ...start_ticker(..).ok()`: declared with no beacon | **differs**: U4-16 |
| a put's number and time | the number is taken before the time, so a refused time spends a number, `pub.c` 363-388 | a refused time takes no number | stronger: D-c |
| undeclare order | publisher, token, state, cache, `pub.c` 74-95 | `Block::retract`: publisher, token, job, cache | same |
| subscriber options' defaults | `sub.c` 1956-1987 | `advanced.rs` 805-904 | same |
| a zero query timeout | `Z_GET_TIMEOUT_DEFAULT` (10,000 ms), `sub.c` 174-211 | kept at 10 s | same |
| periodic queries on | whenever the period is not 0, whatever the recovery and miss-detection flags (`_has_period`, `sub.c` 185; `_retransmission` is apart, 184) | only with recovery and miss detection on, and the machine stages none without retransmission (`state.rs` `stage_periodic`) | **differs**: D-a, U4-18 |
| the periodic job | one per sequenced source, spawned when the source is first seen (a live sample, `sub.c` 1162-1165; a token, 1475; the history get's end, 813), not while the history get is open; a refused spawn is ignored, `sub.c` 1076-1132. zenoh's is per source too (`zenoh-ext/src/advanced_subscriber.rs` @ `fn spawn_periodic_queries(`) | one job at the declaration over every source; a refused ticker refuses the declaration | **differs**: D-b, U4-18 |
| one periodic run of a source | nothing while the history get is open or a get of the source is open; else `_anyke;_sn=<last+1>..`, or `_anyke;_sn=..` before any delivery, `sub.c` 1000-1068 and 307-406 | `each_periodic`: nothing while a get of the source is open; `_sn=0..` before any delivery; the history get not looked at | **differs**: U4-18 |
| the late publisher's and the heartbeat's key reader | five chunks from the BACK: the last is the meta (one chunk), then the eid (decimal, under 11 digits, 0 refused) or `uhlc`, then the zid (`_z_id_from_string`: exactly 32 lowercase hex, `uuid.c` 43-70; not all zero, `_z_id_check`), then one chunk unchecked, then `@adv`; anything else is dropped, `sub.c` 1239-1331 | `parse_heartbeat_source`: forward from the first `@adv`, `pub` checked, a zid in zenoh's text, an unidentified arm for a zid it cannot read, eid 0 accepted | **differs**: U4-17 |
| the heartbeat subscriber | declared iff recovery, miss detection and period 0, `sub.c` 1681-1841 | `advanced_subscriber_options` | same |

**Steps left**, with what accepts each. A test named "red if" turns red when the named line goes back.

| step | change | accepted when | tests |
|---|---|---|---|
| **U4-14** | the sporadic beacon's publisher is declared with congestion control block, the periodic one with the default | the beacon's declared QoS for a sporadic publisher is block, for a periodic one drop | a sporadic beacon is declared blocking and a periodic one dropping (red if `declare_rest` declares both with the default) |
| **U4-15** | the pico door's periodic beat sends `prev(next)` on every tick, wrapping; the Rust and zenoh-c hosts keep `heartbeat_due`; the rule is data the door hands the beat | a periodic beat before any put sends `[0xFF; 4]`; a sporadic one before any put sends nothing | per rule: periodic before a put, after puts 0..n, sporadic unchanged (red if the pico door's beat calls zenoh's rule) |
| **U4-16** | a refused beacon job refuses the declaration with `Z_ERR_FAILED_TO_SPAWN_TASK` (-121, a new constant in `result.rs`), every entity declared before it retracted and the place given back | an engine that runs no jobs: a heartbeat publisher is refused with -121 and its publisher, token and queryable are gone; one with no heartbeat is declared | both cases (red if `.ok()` comes back) |
| **U4-17** | one `@adv` key dialect as data, zenoh's (the Rust and zenoh-c hosts) and zenoh-pico's (the pico door): it writes the zid (zenoh's trimmed text, or 32 wide) in each key the subscriber and publisher write, and reads the late publisher's and the heartbeat's keys (forward, as now, or zenoh-pico's five chunks from the back) | the pico door writes and reads only zenoh-pico's form; the others are unchanged | per dialect and per arm (late-publisher token, heartbeat): a zid with leading zeros, uppercase, 31 or 33 digits, all zero; eid 0, eid of 11 digits, `uhlc`; a meta of two chunks; a key with no `@adv` (red if an arm accepts what its dialect's reader refuses, or a key is written in the other dialect's zid text) |
| **U4-13** | as 1.3 | as 1.3; after D3-4 lands the queryable port, since it rewrites the heap cache's answer | as 1.3 |
| **U4-12** | as 1.3 | as 1.3 | as 1.3 |

**Decisions** (main, 2026-12-03, each option (1) under the owner's rule that a preset is its upstream
exactly and a stronger guarantee is a switch the preset turns off):

- D-a: the pico door turns periodic queries on whenever the period is not 0, as `sub.c` 185 does, and
  the machine stages them whether or not it retransmits.
- D-b: one periodic job per sequenced source, started when the source is first seen, a refused start
  ignored (that source has no periodic queries, the subscriber stands); wz's one job at the declaration,
  whose refusal refuses the declaration, is the switch `advanced-periodic-at-declare`.
- D-c: the zenoh-pico preset's publisher takes the number before the time, so a refused time spends a
  number; wz's order, the time first and no number for a refused one, is the switch
  `advanced-number-after-time`.

**The two switches**, each a capability of `deploy/wz-config.toml` as the advanced plane's others are
(`advanced-time-grammar`, `advanced-miss-self-retract`): `abis = ["core", "pico"]`,
`upstream_off = ["zenoh-pico"]`, `implies = []` (a behaviour, not a door), on in a build that names
nothing (which has had the behaviour with `advanced`), `=n` in `configs/zenoh-pico_defconfig`, `=y`
in `configs/profiles/host-peer-ext.conf`. The behaviour reaches the one body as data the door hands
it: the Rust and zenoh-c hosts hand zenoh's rule. Which contracts an image links is set by the door
crates' features (D-S9-1, 2026-12-04, `s9-advanced-on-primitives.md` section 3): each door turns on
`wz-ext-pubsub`'s feature of the contract it hands, and an image of one contract alone links no arm
of the other.

| capability | on (wz) | off (zenoh-pico preset) | the zenoh hosts |
|---|---|---|---|
| `advanced-periodic-at-declare` | one periodic job per subscriber, started at its declaration; a refused job refuses the declaration | a job per sequenced source, started when it is first seen; a refused start ignored | per source, as zenoh |
| `advanced-number-after-time` | the time is taken first; a refused time takes no number | the number first; a refused time spends one, which a subscriber sees as a miss | the time first (zenoh's time is never refused) |

The generated files (`deploy/Kconfig.capabilities`, `crates/wz-conformance-build/src/items_generated.rs`,
`statement_vectors.json`) and the rows of `scripts/lib` (the census, the non-default tests, the Windows
package's behaviours) are main's, from the commit that adds each capability.

**Steps left** (continued), with what accepts each:

| step | change | accepted when | tests |
|---|---|---|---|
| **U4-18** | the periodic arm at zenoh-pico's shape: on by the period alone in the pico door (D-a); a job per sequenced source, started when the source is first seen and not while the history get is open, stopped when the source is let go of, a refused start ignored (D-b, switch off); a run asks nothing while the history get or a get of its source is open, and asks `_sn=..` before any delivery | with the switch off: no job before a source is seen; a source seen while the history get is open gets its job at the history's end; an engine that refuses jobs leaves a declared subscriber with no periodic get; with it on: one job at the declaration, refused with the declaration | each case (red if a job starts at the declaration with the switch off, if a run asks while the history get is open, or if the first ask carries `_sn=0..`) |
| **U4-19** | the number and the time in the order the switch names (D-c) | off: a refused time returns the refusal and the next put's number is one more than it would have been; on: as now | both orders (red if the off order takes no number for a refused time) |
| **U4-21** (`d7-one-body-helpers.md` section 9, the row of `periodic_requests`) | the periodic gets leave from fixed storage alone, as each of zenoh-pico's jobs asks its one source's get and holds no list (`sub.c` 1000-1068). Read at `027519cb22`: the machine already holds no list (`State::periodic_requests` hands each request to a closure, `state.rs` 2314; the vector the section-9 row names is gone), and the engine-host door stages each ask into the walk's fixed staging (`Staging::kept`, `KEPT_OUTS` rows, `state.rs` 937). Left: (a) an ask the staging refuses, full, leaves its source marked pending for good, so no get of that source is asked again; it is to be unmarked, as `sub.c` 1052-1065 takes `_pending_queries` back for a get that failed, and the source asked again the next period; (b) the Rust host gathers the period's requests in a `Vec` to issue them past its lock (`run_periodic_tick`): a list of `caps::MAX_ADVANCED_SOURCES` rows, one per row of the fixed source table, which a period cannot overfill | no growing vector on the periodic path of any host; a full staging refuses the ask and the source is asked again the next period | a staging that refuses every ask: after the period the source is not pending, and the next period asks it again (red if the pending mark stays); the Rust host: every source of a full table asked in one period (red if the list drops one) |
| **U4-20** | the rest of the subscriber's machine read against `sub.c` `_ze_advanced_subscriber_handle_sample` (509-725), the reply handlers, the liveliness callback (1333-1499) and the heartbeat callback (1509-1641), with retransmission on and off, each difference a row of this table | every row read is `same` or a step | the rows' own |

Order: U4-14, U4-15, U4-16 (the pico door alone); U4-19; U4-17; U4-21 (a) and (b), then U4-18 on
the same seam; U4-20; U4-13 after D3-4; U4-12 with U1 P2.

**The reading of U4-20.** The subscriber's machine at `0a393d829e` read against both upstreams at
the pinned 1.10.2: `P` is zenoh-pico's `vendor/zenoh-pico/src/api/advanced_subscriber.c` @
`z_result_t ze_declare_advanced_subscriber(`, `Z` is
zenoh's `zenoh-ext-1.10.2/src/advanced_subscriber.rs` (the cargo registry's copy, the last arm of
the one resolver's chain), retransmission on and off:

| row | zenoh-pico 1.10.2 | zenoh 1.10.2 | wz at `0a393d829e` | verdict |
|---|---|---|---|---|
| a first sample while the history get is out, `max_samples` 1 | delivered at once, `P` 555-560 | the same, `Z` 634-638 | held and spilled at once: the same delivery | same |
| a first sample while the history get is out | held, past `max_samples` the oldest delivered with its run, `P` 561-596 | the same, `Z` 639-647 | `hold_sequenced` | same |
| the next number | delivered and the held run after it drained, `P` 604-606, 423-442 | the same, `Z` 610-625, 674 | `deliver_and_flush` | same |
| which number is ahead | `_z_seqnumber_diff`, a signed 32-bit difference (`P` 607, 634, 468, 1604) | `WrappingSn`: ahead by at most half the ring (`zenoh-ext/src/utils.rs` @ `sub if sub <= SourceSn::MAX / 2 => cmp::Ordering::Greater,`; `Z` 650-652, 1338) | `sn > last`: a number past the wrap read as old | **wrong in both**: U4-22 |
| the order of a source's held samples | a map ordered by the plain `u32` (`include/zenoh-pico/api/advanced_subscriber.h` 34-41), flushed in that order (`P` 447: `TODO: Handle sn wraparound`), so the samples before the wrap are dropped behind those after it | a `BTreeMap` of `WrappingSn`, the order sent | a chain ordered by the plain number | **wrong in both**: U4-22; zenoh-pico's order is its own defect, not its contract |
| a gap, recovering | held with no bound, `P` 608-628 | held with no bound, `Z` 653-657 (the depth's bound is on the history arm and the timestamped arm alone, 643, 690) | held, and past the history's `max_samples` the oldest delivered | **wrong in both**: U4-23 |
| a gap, not recovering | a miss of the gap's size, then delivered, `P` 629-640 | the same, `Z` 658-671 | the same | same |
| a timestamped sample | strictly newer, held while any get is out unless the depth is 1, `P` 649-713 | the same, `Z` 678-697 | `deliver_unsequenced`, `hold_timestamped` | same |
| a sample with neither | delivered, `P` 714-718 | the same, `Z` 698-701 | the same | same |
| the live sample's ask | after the sample, a source with samples held and no get of it out asks `_sn=<last+1>..`, the history get out or not, `P` 1166-1185 | the same, `Z` 908-915 | asks, but not for a first sample held while the history get is out | **wrong in both**: U4-24 |
| an ask that does not go out | the mark taken back, nothing flushed, for a get that fails before `z_get` takes its closure (`P` 918-921); one `z_get` refuses runs the get's drop handler, which takes the mark back and flushes (`src/net/primitives.c` 561-589, `P` 829-841), and then the caller takes it back again from 0 in a `uint64_t` (`P` 1063, 1197, 1413, 1493, 1634), so the source is never asked again | a refused `get` drops its handler, whose `Drop` takes the mark back and flushes (`Z` 1613-1633) | one the walk's staging cannot keep is dropped with its mark set, so the source is never asked again; one the engine refuses ends as a get's end does | **wrong in both** for the staging: U4-25; the engine's refusal is zenoh's, and zenoh-pico's second take-back is its own defect, not its contract |
| a reply | handled as a sample when its key meets the subscriber's, `P` 749-783 | the same, `Z` 939-944 | `Entry::Reply` | same |
| the history get's end | each sequenced source flushed when no get of it is out and its job started where it has none, then each timestamped source flushed, `P` 796-827 | each flushed alike, and each sequenced source's job started again whether it had one or not, `Z` 1578-1603 | zenoh-pico's (U4-18) | same as zenoh-pico; zenoh's restart: U4-28 |
| a source's get's end | the mark taken back, the source flushed when no history get is out, `P` 829-855 | the same, `Z` 1613-1663 | `finish_recovery`, `finish_timestamped_recovery` | same |
| a Delete token or beacon | ignored, `P` 1334, 1510 | a Delete token marks the source gone, `Z` 1053-1062, 1126-1135 | marks it gone with `advanced-source-retention` alone (off in the zenoh-pico preset) | same |
| a late publisher's token | its source's mark set and its history asked on every Put, `P` 1400, 1478 | the same, `Z` 1068-1073, 1143-1158, 1203-1212 | asked only when no get of the source is out | **wrong in both**: U4-26 |
| a beacon's payload | exactly a `u32`, `P` 1537-1552 | `z_deserialize::<WrappingSn>`, `Z` 1311 | `heartbeat_number` | same |
| a beacon from a source not met, the history get out | skipped with no row made, `P` 1561-1565 | the row made, then skipped, `Z` 1320-1334 | zenoh's | **differs**: U4-27 |
| a beacon of a source nothing of which was delivered | asks `_sn=..<hb>` even with a get of the source out, `P` 1603-1604 | asks only with no get of it out, `Z` 1337-1340 | zenoh's | **differs**: U4-27 |
| a get's parameters | `_anyke` first, then `_max`, `_time`, `_sn`, `P` 307-406 | `_max`, `_time`, `_sn` (`Z` 984-993, 1080-1091, 704-711), `_anyke` after them from `accept_replies` | zenoh's | **differs**: U4-29 |
| a get's `_time` | `ms * 0.001` in a `double` printed `%.17f`, trailing zeros trimmed (`P` 352, `src/utils/time_range.c` 246-283): `now(-0.10000000000000001s)` | the `f64`'s own text, `now(-0.1s)` (`zenoh-util-1.10.2/src/time_range.rs` 337) | zenoh's | **differs**: U4-29 |
| a get's options | consolidation none, target all, the timeout, `P` 912-919 | consolidation none, the target and the timeout configured, `accept_replies` any, `Z` 1022-1027 | `get_options` | same |
| the periodic gets | one job for each sequenced source, started when the source is met unless the history get is out, and at the history get's end for each source that has none; a period asks nothing while the history get or the source's get is out (`P` 1009-1050, 1076-1088) | one job for each sequenced source, started when the source is met, the history get out or not (`Z` 713-731, 905-908, 1148-1153, 1327-1330), started again at the history get's end (`Z` 1596); every period asks, whatever is out (`Z` 733-790) | one job from the declaration (`advanced-periodic-at-declare`, D-a), or zenoh-pico's per source | **differs**: U4-28 |
| the sources' room | one heap entry for each source, `Z`'s an unbounded `LruCache` (438, 873); one the heap refuses loses its sample | the same | a row of the fixed table, the idle row met longest ago given to a new source | a limit of the build, not a rule |

**What each preset is accepted by.** The coordinator ruled (2026-12-03): what neither upstream does
is a defect, fixed in every door; where the two differ, the door hands the machine its preset's
rule as data (`AdvancedContract`), no switch; a behaviour beyond both stays a wz switch, on in the
wz default build and `upstream_off` in both presets. The zenoh preset is the Rust door given zenoh's
options and the zenoh-c door built without the wz switches; the zenoh-pico preset is the pico door
built without them; the wz default build is each door with its switches on, every contract row still
its door's upstream's.

| step | change | zenoh preset | zenoh-pico preset | wz default | pinned by |
|---|---|---|---|---|---|
| **U4-22** | which number is ahead, a hole's size and a held chain's order, on the ring | serial | serial | serial | `a_gap_across_the_wrap_is_a_hole_of_its_size_and_half_the_ring_ahead_is_behind`, `a_hold_across_the_wrap_is_handed_on_in_the_order_sent`, `a_beacon_past_the_wrap_asks_for_the_range_across_it`, `a_plain_subscribers_gap_across_the_wrap_is_a_hole_of_its_size` |
| **U4-23** | a recovering gap is held with no bound but the ring's | unbounded | unbounded | unbounded | `a_gap_is_held_past_the_history_depth_until_its_get_ends` |
| **U4-24** | a first sample held while the history get is out asks its source `_sn=..` | asks | asks | asks | `a_first_sample_held_for_the_history_asks_its_source_from_no_number` |
| **U4-25** | an ask the walk's staging cannot keep takes its mark back, nothing flushed, its key let go; a job start it cannot keep is started at the next history end | the same | the same | the same | `a_recovery_ask_the_staging_cannot_keep_is_asked_again_by_the_next_sample`, `a_late_publishers_ask_the_staging_cannot_keep_is_asked_again_by_its_next_token`, `a_timestamped_ask_the_staging_cannot_keep_lets_its_key_go_and_is_asked_again`, `an_unidentified_publishers_ask_the_staging_cannot_keep_leaves_the_history_in`, `a_source_job_the_staging_cannot_keep_is_started_at_the_next_history_end` |
| **U4-26** | a late publisher's every Put asks its history, the mark a count | every Put | every Put | every Put | `every_token_of_a_late_publisher_asks_its_history` |
| **U4-27** | the beacon's two rules, as contract data | a row made for a source not met under the history get; nothing asked of a source with a get out | no row; a source nothing of which was delivered asked with its get out | its door's | `a_beacon_under_the_history_keeps_the_row_of_a_source_not_met_under_zenoh`, `a_beacon_under_the_history_makes_no_row_under_zenoh_pico`, `a_beacon_of_a_source_with_nothing_delivered_waits_for_its_get_under_zenoh`, `a_beacon_of_a_source_with_nothing_delivered_asks_with_its_get_out_under_zenoh_pico` |
| **U4-28** | the periodic gets as each preset runs them | a job per source from its meeting, the history get out or not, started again at its end; every period asks | zenoh-pico's (U4-18) | one job from the declaration | `a_zenoh_source_job_starts_under_the_history_and_asks_every_period`, `the_history_end_starts_every_zenoh_source_job_again`; `a_source_met_while_the_history_is_out_has_its_job_once_it_is_in`, `a_subscriber_of_jobs_per_source_starts_one_for_each_source_a_live_sample_meets`; `the_periodic_jobs_run_on_the_engine_and_stop_with_the_subscriber`, `the_c_doors_periodic_jobs_follow_its_build`, `the_doors_periodic_gets_follow_its_build_and_its_period` |
| **U4-28b** | the Rust door's periodic gets on the machine's job signal: the machine hands each job start and stop to its host by one outlet, the engine's column or the callback a host without an engine gives it; the Rust door runs a task for each job, the declaration's one (`Job::Periodic`) and each source's (`Job::Source`), every task over one body (`State::periodic_list` of its job), and `run_periodic_tick` goes | a task per source from its meeting, the history get out or not, started again at its end; every period asks (the Rust door given `PeriodicJobs::PerSource` and zenoh's contract) | the pico door's (U4-28) | one task from the declaration, asking every source with no get of it out, as before | `a_machine_without_an_engine_hands_its_job_starts_and_stops_to_its_callback`; `a_zenoh_rust_subscriber_starts_a_job_for_each_source_under_the_history_and_again_at_its_end`, `every_period_of_a_zenoh_rust_source_job_asks_whatever_is_out`; `a_rust_subscriber_of_one_declared_job_runs_no_job_per_source`, `composed_periodic_tick_recovers_lost_last_sample` |
| **U4-29** | a get's parameters in its preset's text | `_max;_time;_sn;_anyke`, `now(-0.1s)` | `_anyke;_max;_time;_sn`, `now(-0.10000000000000001s)` | its door's | `a_gap_asks_the_cache_and_the_get_ends_with_the_last_leg`, `a_zenoh_pico_get_writes_anyke_first_and_the_age_as_printf_does`, `zenoh_picos_parameters_open_with_the_flag_and_write_the_age_as_printf_does`, `an_age_is_written_as_zenoh_picos_printf_writes_it` |

`advanced-periodic-at-declare` turns `upstream_off` for zenoh and zenoh-c as well as zenoh-pico (U4-28).
Order: U4-25, U4-22 (landed), then U4-24, U4-23, U4-26, U4-27, U4-28, U4-28b, U4-29.

## 2. U5: the multicast group at its end state

The group as a face of the one session is plan row A, stepped by `group-face.md` (G0 to G6) and
`twin-sessions.md` (MC1 to MC8). U5 is what follows: the end state of section 5.1 there, "the link at
U3's form, the JOIN, a member's admission and lease, D3's member scope, D2's hold, the demultiplex by
address: 15,000 to 21,000 B for the step against zenoh-pico's 11,244". No step below deletes a body A,
U1 S2 or U3's group steps delete; each names its prerequisite among them.

### 2.1 Facts with more than one holder

| fact | holders today (file @ item) | removed by |
|---|---|---|
| the group's record, its send state, its turn, its open | `crates/wz-capi-coop/src/engine/group.rs` @ `pub(super) struct GroupTable<`, @ `pub(super) struct GroupSlot<`; `crates/wz-session-mcu/src/group_drive/tx_state.rs` @ `pub struct GroupTxCore<` via `group_drive/stage.rs` @ `pub struct GroupTxStage<`; `engine/direct.rs` @ `fn group_turn(`, @ `fn seat_group(`; `engine.rs` @ `fn put_on_groups(`, @ `fn batch_groups(`, @ `fn upkeep_group(` | A: group-face G1 to G5 |
| a member's frame admitted | `crates/wz-session-core/src/multicast_dispatch.rs` @ `pub fn ingest_frame_by_src_qos(`, @ `pub fn ingest_fragment_by_src_qos(` beside `drive.rs` @ `fn admit_head_in_place<` | A: group-face G6 |
| the members as their readers see them | `multicast_dispatch.rs` @ `pub fn members_in_arrival(` (the connectivity listener's history, inlined into `Connectivity::declare`), `crates/wz-capi-coop/src/engine.rs` @ `fn next_group_member(` (the door's walk), `FaceLinkRow::of_group_member`, `engine/group.rs` @ `struct MemberEvents {` (arrival and departure told), beside the face rows' own walk `engine.rs` @ `fn face_link_at(` | **U5-1** |
| a member's keyexpr ask answered | `crates/wz-session-core/src/multicast_reply_sink.rs` @ `pub struct GroupKeyexprAnswers {` and `engine/group.rs` @ `fn answer_asks<`, beside the session's one Interest answer (`replay::told`) | **U5-2** |
| what the session told a group | `GroupFace`'s declarations (`engine/group.rs` @ `pub(super) struct GroupFace<`; `GroupDeclarations::key`, `::retraction_key`; `wz_capi_port::group`) beside a face's told column | **U5-3** |
| the group's address and its interfaces | `crates/wz-session-core/src/group_locator.rs` @ `pub fn parse_group_locator(` at the config and again inside `crates/wz-runtime-coop/src/transport/state.rs` @ `pub fn open_group(`; sockets per interface in `crates/wz-runtime-posix/src/multicast.rs` @ `fn join_groups<`, @ `fn fill_unspecified(`; the joined sockets in `crates/wz-capi-coop/src/host_group.rs` @ `pub struct HostGroups<S> {` | **U5-4** |
| the JOIN | written by `write_join` in four bodies (`crates/wz-session-core/src/group_step.rs` @ `pub trait GroupHost<`, `engine/group.rs`, `group_drive/tx_state.rs`, `crates/wz-session-mcu/src/group_drive.rs`); read by `JoinIn::read_into`, `TransportJoinView::decode` and `crates/wz-session-core/src/multicast_join.rs` @ `pub fn decode_join_patch(` | **U5-5** |
| a member's datagram walked | `group_step.rs` @ `pub struct GroupStep<` (its `{closure#3}`) and `GroupPlace::step` beside the link's record walk | **U5-6** (after A and U1 S2) |
| the member's and the group's machines | the table-engine instances of `MulticastPeerPolicy` and `SessionFsmMulticastPolicy` beside the link's chart | **U5-7** |

Kept by the owner, not a second holder: D3's member scope (`multicast_member_scope`, 1,500 B of owner
lines; `MulticastDispatcher::member_scope` 347, `::admission` 387), 3,000 to 5,000 B in `plan.md` 5.3.

### 2.2 The end state, one owner per fact

| fact | its one owner | zenoh-pico's owner | zenoh-pico bytes |
|---|---|---|---:|
| the group, its send state, its turn | the face row of kind `Group` (group-face 3), its send place, its read slot | `src/transport/multicast/transport.c` (`_z_multicast_transport_create`, `_z_multicast_open_peer`), `src/transport/multicast.c` | 1,192 + 217 |
| a member | a peer row of the group's face row, walked by every reader through the row's peer chain | the transport's peer list (`_z_transport_peer_multicast_t`), in `transport.c` | (above) |
| a member's datagram | the face row's one walk; the member resolved by address as a peer lookup | `src/transport/multicast/rx.c` (`_z_multicast_handle_transport_message` 3,043), `src/transport/multicast/read.c` | 3,189 + 618 |
| the JOIN beacon, a member's lease | the row's due and the transport chart's lease rule (transport-l2 TR4) | `src/transport/multicast/lease.c` | 1,293 |
| the JOIN on the wire | one encode, one decode (the codec) | `_z_join_encode` 659, `_z_join_decode` 456, `_z_join_decode_ext` 235 in `src/protocol/codec/transport.c` | 1,350 |
| the group's sockets | the closed set's group link (U3 G1, G2), opened from one plan | `src/link/transport/udp/udp_multicast_posix.c`, `src/link/multicast/udp.c` | 3,188 + 891 |
| a member's keyexpr ask, the group's declarations | the session's one Interest answer and the face row's told column | `src/session/interest.c` (shared with every face) | (TABLES) |

zenoh-pico's GROUP job is 10,598 B; with the JOIN codec 11,948. The end state is the group's bodies at
that plus D3's kept scope.

### 2.3 Steps

| step | change | bodies (B) | twin (est.) | waits on | tests |
|---|---|---|---:|---|---|
| **U5-1** (U5a and more) | a member is a peer row of the group's face row for every reader: the connectivity listener's history, the door's member walk and the arrival, departure and change tells walk the row's peers through the face plane's untold, not the dispatcher's arrival iterator and the join's events | `next_group_member` 1,117, `FaceLinkRow::of_group_member` 250, the `members_in_arrival` iterator 2,817, `MulticastDispatcher::depart` 1,111 (5,295), and the member half of `Connectivity::declare` (4,248 of its 7,374 are `multicast_dispatch` lines) | -3,000 to -5,000 | group-face G1; U1 K3 (the face row's peer heads) | `walking_a_groups_members_a_row_at_a_time_allocates_nothing`, `two_members_learn_each_other_by_their_joins_and_a_put_crosses_the_group` (`crates/wz-capi-coop/src/tests/group.rs`), `connectivity_events.rs` (`tests/it`); new: a listener declared with history is told the links and the members present in arrival order by one walk (red if the members come by a second walk or out of order); a member's departure is told once (red if the join's events and the face plane both tell it) |
| **U5-2** (U5b) | a member's keyexpr ask answered by the session's one Interest answer over the group row's told set | `answer_asks` 1,462, `GroupKeyexprAnswers::declared` 438, `GroupTxCore as GroupTxAnswers::advertised` 289, `::admit_reply` 245, `GroupFace::ask_liveliness` 740, `Core::ask_liveliness_subscriber` 569 (3,743) | -1,500 to -2,500 | group-face G3; entity-machine E1 (one tell) | `a_members_keyexpr_interest_is_answered_with_the_keys_it_meets_and_its_final`, `keys_are_answered_in_id_order_and_a_redeclared_id_by_its_new_key` (`multicast_reply_sink.rs`), moved onto the one answer; `a_member_joined_again_asks_for_keyexprs_behind_its_first_join` |
| **U5-3** | what the session told a group is the face row's told column, a link's and a group's alike | `GroupDeclarations::retraction_key` 222, `::key` 149, the `wz_capi_port::group` lines (307) | -300 to -600 | group-face G1, G3 | new: a retraction reaches a group under the key its declaration was told on (red if the group keeps a key of its own); `a_join_asked_between_two_beacons_is_sent_at_once` |
| **U5-4** | the group's link opened from one plan: the locator parsed once at the config, the interfaces and the two sockets (bound to the group, bound to the interface) laid by the plan, as U3 TL3 opens a link | `TransportState::open_group` 11,091 (driver 6,850, sessions 3,491 of locator parsing), `Plan::fill_unspecified` 847, `unicast_addresses_of_multicast_interfaces` 509, `set_multicast_interface` 184, `ipv6_groups` 454, `parse_multicast_locator` 166 (13,251) | -3,000 to -5,500 (driver -2,500 to -4,500) | U3 G1, G2, TL3; group-face G5 | `a_group_the_stack_does_not_join_fails_the_open_by_name`, `a_group_endpoint_read_as_no_group_is_refused_by_its_reason`, `a_group_endpoint_past_its_row_is_refused_before_the_stack_is_asked`, `the_hosts_group_is_held_as_its_own_type`; new: the plan of an endpoint with no interface joins on each interface the host names and sends on one (red if the plan's interface list differs from the host's) |
| **U5-5** | the JOIN read by one reader and written by one writer, the four `write_join` bodies one | `GroupTxCore as GroupTxAnswers::write_join` 1,407, `JoinIn::read_into` 531, `TransportJoinView::decode` 381, `decode_join_patch` 282 (2,601) | -300 to -700 (codec) | codec-forge F1 | the JOIN's codec round trips; `a_join_asked_between_two_beacons_is_sent_at_once`; new: a JOIN with a patch is read to the same member by every arm (red if the patch reader and the decoder disagree) |
| **U5-6** | a member's datagram walked by the face row's one walk: its frame and fragment arms are the link's, the member resolved by address as the row's peer lookup, the JOIN arm the only group arm | what A and U1 S2 leave of `GroupStep::{closure#3}` 11,836, `GroupPlace::step` 4,376, `MulticastDispatcher::session_duties` 1,437, `perform_link_duties` 336 (17,985 today); the step's adapters in `engine/group.rs` that carry `group_step.rs`'s three trait parameters (`StepLink`, `SendsHost`, `RowSends`, `GroupSide`, `RoundReceive`, `DriverPace`, `RowDue`, `GroupNotes`, `GroupLent`, `GroupReads`, `GroupSink`; `group-face.md` 5.2) | -5,500 to -8,500 (the adapters' share set by their count, not read per symbol) | group-face G4, G6; U1 S1, S2 | `a_quiet_read_reads_a_face_and_a_group_in_one_run` (`tests/host_group.rs`), the member-scope tests of `multicast_member_scope`; the receive Ir of a member's Frame not above G6's |
| **U5-7** (U5c) | the member's and the group's machines rows of the one transport chart: the table-engine instances compiled out | `Engine::process_event` of `MulticastPeerPolicy` 175 and `SessionFsmMulticastPolicy` 175, their owners' lines 146 (496) | -200 to -400 | transport-l2 TR6 (SCE ADR 0168 stages 1 to 3 and ADR 0172 are in the pinned SCE); D5 | `a_member_whose_group_link_is_lost_joins_the_group_again`; the lease and Close tests of `tests::group` |

Sum U5-1 to U5-7: **-10,300 to -18,700**, sessions about -7,000 to -12,000, driver -2,500 to -4,500,
codec -300 to -700, the rest in transport. U5-7 reads smaller than group-face 5.1's -3,000 to -5,000: the two instances are
496 B at this tree. U5-6 is the range most at risk of overlap with U1 S2 and G4; main reads the
residue of `GroupStep::{closure#3}` at G6's tip before it is written.

Order: U5-1 and U5-3 after G1; U5-2 after G3; U5-4 after G5 and U3's group steps; U5-5 with codec-forge
F1; U5-6 after U1 S2 and G6; U5-7 after D5, in the commit that generates the chart (TR6).

## 3. U6: gets, queryables and tokens as rows at zenoh-pico's shape

`kinds-cost.md`'s K1 (one let-go walk), K2 (one tell, entity-machine E1) and K4 (one token fan, E3)
are landed; K3 (tokens as rows, E2) landed the remote declarations' Token rows (`194a609e2d`) and
left `PeerTokens` beside them; K5 (the queryable's door) is U2 D1's; K6 (the query object) is not
landed. U1 K2 (a get's legs a relation chained by face) is a prerequisite here, not a step of it.

### 3.1 Facts with more than one holder

| fact | holders today (file @ item) | removed by |
|---|---|---|
| a get's legs and a reply's admission | `crates/wz-capi-coop/src/engine/registry.rs` @ `pub(super) struct FaceTables {` (its `gets: Gets`, @ `pub(super) struct Gets {` holding `legs: GetLegs`), `crates/wz-session-core/src/slot_observer.rs` @ `pub struct Requesters<`, `crates/wz-session-core/src/session_tables.rs` @ `pending_gets: PendingGetsKept<F, P>,`; a reply admitted by `registry.rs` @ `pub(super) fn admit_reply(` and then `session_tables.rs` @ `pub fn admit_reply(` | U1 K2, then **U6-2** |
| a get issued | `crates/wz-capi-pico/src/get.rs` @ `pub(crate) unsafe fn get_door(`, then @ `pub(crate) fn issue_get(`, then @ `pub(crate) fn fan_get(`, then `crates/wz-capi-coop/src/engine.rs` @ `fn get_on_wire(`, then @ `fn ask_get_legs(`, then `session_tables.rs` @ `pub fn begin_get(`; and the advanced host's own `issue_get` (1.1) | **U6-1** (sessions half), U2 G1 (doors half) |
| a reply owed to a get's callback | `crates/wz-session-core/src/reply_hold.rs` @ `pub struct HeldReplies<`, `reply_stage.rs` @ `pub struct ReplyStage<`, `crates/wz-capi-coop/src/engine/query.rs` @ `pub(super) struct Onward<`, the door's `keep_reply_copy` (the observer's drains are the answering side's: `receive-one-reader.md` 8.8) | **U6-2** |
| a query being answered | the door's `crates/wz-capi-pico/src/query.rs` @ `pub(crate) struct QueryMarshal {` and its copies (@ `unsafe fn clone_query_marshal(`, `abi.rs` @ `pub(crate) unsafe fn keep_copy(`), the engine's held query (`engine/query.rs` @ `fn keep_query(`, `crates/wz-capi-port/src/held_slab.rs` @ `pub fn keep(`), the session core's `crates/wz-session-core/src/query.rs` @ `pub struct QueryResponder<'a> {` | **U6-3** |
| a peer's tokens | `crates/wz-session-core/src/declare/liveliness_subscriber.rs` @ `pub struct PeerTokens<` beside `declare/remote.rs` @ `pub struct RemoteDeclPeer<` (Token rows since E2); a lost face's tokens in `liveliness_subscriber.rs` @ `pub struct FaceToken<` and @ `pub struct OwedTokens<`, `Registry::owe_tokens_of`; the session's own tokens answered by `declare/local_token.rs` @ `pub fn answer_record<`, handed the face's link and holding nothing per peer: from the entity table's Token rows on the cooperative engine (`replay::answer_link`), from `LocalTokenRegistry` on the observer engines (U1's residual row T1, `u1-one-session-core.md` section 5) | **U6-4** (done) |
| a get's cancellation | `crates/wz-capi-port/src/cancellation.rs` @ `pub struct TokenLink {`, which lies in the cooperative engine's get row and names the engine and that row from its `register`; the row's `cancelled` flag is the one cancelled state | **U6-5** (done) |

### 3.2 The end state, one owner per fact

| fact | its one owner | zenoh-pico's owner | zenoh-pico bytes |
|---|---|---|---:|
| a get and its legs | the get row and its legs relation (U1 K2) | `src/session/query.c` (pending queries) | 2,013 |
| a get issued | one inherent `get` of the core: the row, its legs, one Request per face in one walk | `_z_query` 1,186 in `src/net/primitives.c`, `_z_n_msg_make_query` 469 | 1,655 |
| a reply handed to its get | one stage over the get row, the consolidation's held replies its column | `_z_trigger_query_reply_partial_inner` 741, `_z_trigger_query_reply_final` 284, `_z_trigger_query_reply_err` 302 (in `query.c`), `src/net/reply.c`, `include/zenoh-pico/net/reply.h` | (above) + 631 + 130 |
| a query being answered | a held query row; a clone a count of it; a reply written from the row | `include/zenoh-pico/net/query.h` (`z_query_clone` a count), `src/net/query.c`, `_z_send_reply` 566 | 888 + 436 + 566 |
| a queryable | an entity row (entity-machine section 8's U2) | `src/session/queryable.c`, `include/zenoh-pico/session/queryable.h` | 1,416 + 561 |
| a peer's tokens | the Token rows of the peer's remote declarations | `src/session/liveliness.c` (`_remote_tokens`) | 1,507 |
| the session's tokens and liveliness asks | entity rows; a snapshot answered from them | `src/net/liveliness.c`, `src/api/liveliness.c`, `include/zenoh-pico/session/liveliness.h` | 3,064 + 851 + 100 |
| a get's cancellation | the get row's end | `src/session/cancellation.c`, `include/zenoh-pico/session/cancellation.h` | 1,121 + 603 |
| the selector's parameters | the session core's one reader | `src/utils/query_params.c` | 370 |

zenoh-pico's QUERY and LIVELINESS jobs are 8,239 and 5,522 B by owner; the twin's are 32,641 and 3,863,
the gap lying in the get's issue, the reply's staging and the query object.

### 3.3 Steps

| step | change | bodies (B) | twin (est.) | waits on | tests |
|---|---|---|---:|---|---|
| **U6-1** | one inherent `get` of the core: it writes the get row, chains its legs and writes the Request on each face in one walk, its options read once; the engine's `get_on_wire`, `ask_get_legs`, `end_asker` and `hand_out_asked_ends` go, the door calls the core | `get_on_wire` 5,813, `make_get_call` 1,347, `SessionTables::begin_get` 853, the sessions lines of `get_door` (2,569 of its 8,102) (10,582) | -3,000 to -5,000 (sessions -2,500 to -4,000) | U1 K2, P1 | `a_get_is_answered_and_ends_with_its_final`, `a_gets_leg_carries_the_id_of_its_row`, `a_get_of_one_peer_holds_the_session_once_for_its_links` (`crates/wz-capi-coop/src/tests/get.rs`), `a_get_for_the_session_alone_is_answered_by_its_own_queryables_inside_the_call`, `a_get_made_inside_a_queryables_own_callback_reaches_it_there_at_once` (`local_query.rs`), `get_roundtrip.rs` (`tests/it`); new: a get refused for want of a row writes no Request on any face and ends its callback once (red if a leg is written before the row is taken) |
| **U6-2** | a reply handed to its get by one stage over the get row: the face's key gate a column of the leg, one admission, the consolidation's held replies the row's column. By ruling the held replies stay one pool the session shares, each get's row holding its chain (`HeldChain`): a column per get would grow a no-heap build's static memory by the rows times the bound, where one shared bound is the shape of zenoh-pico's budget | `HeldReply::fill` 1,143, `HeldReplies::forget` 210, `Onward as StagesReplies::stage_reply` 559, `SessionTables::retire_get` 430, `::raise_get_due` 298, `Registry::forget_get` 156, `forget_unsent_leg` 147, `GetLegs::forget` 88, `keep_reply_copy` 839 (3,870; the observer's drains, 2,936, were the answering side's and left the cooperative engine with D1.9, `receive-one-reader.md` 8.8) | -1,100 to -2,000 | U6-1; U1 K2; one-receive-walk S2 (the one sink) | `a_reply_is_handed_to_the_gets_alone_by_its_kind`, `a_latest_get_hands_each_key_it_held_after_its_final`, `a_gets_replies_come_in_their_order_and_its_end_after_them_once`, `a_latest_get_of_two_legs_hands_one_reply_of_a_key_over_both`; new: a reply on a face whose leg the get no longer holds is refused by the one admission (red if the face's gate and the row disagree) |
| **U6-2b** (owner ruling) | a get's legs a face bitset column of its row: `owed: FaceBits` and `group_finals: u16`, the leg count derived (the bits set plus `group_finals`), not stored. An answer is one handle lookup and a bit test; a Final clears its face's bit or takes one from `group_finals`; a face lost walks the pending gets (at most `MAX_PENDING_QUERIES`) and clears its bit; a reply on a face whose bit is clear is refused by the one admission. A snapshot's Interest id need only be unique on each face: one id per snapshot, and where a session-wide id cannot be shown never to collide with a link's own allocator, the link's id is kept as a column of the row. The `GetLeg` relation and its snapshot copy go (`crates/wz-session-core/src/get_legs.rs`, `Legs::forget`, the leg read of `take_lent_answer`, `forget_unsent_leg`, the legs of `Departed::remove_face`) | `Legs::forget` 1,167, `take_lent_answer` 818, `forget_unsent_leg` 651, `Departed::remove_face` 206 (2,842), and the leg half of `hold_leg` (2,944 whole) | -1,500 to -2,500 | U6-3, U6-3b (taken after them) | the `get_legs.rs` tests become the row's; `a_latest_get_of_two_legs_hands_one_reply_of_a_key_over_both`; new: a reply on a face whose bit is clear is refused (red if it is admitted), a face lost clears its bit on every pending get and ends the get whose last leg it was, and a group's Finals counted down to none end its leg (red if the first Final ends it) |
| **U6-3** (K6) | a query is a held row: the door's marshal a view of it, a clone a count of it, a reply written from the row by one body over its kind; the copies and their seven drops go | `z_owned_query_t::keep_copy` 1,681, `QueryMarshal::reply` 1,654, `CoopHolder as QueryHolder::keep_query` 784, `QueryMarshal::bind` 151, `z_query_reply` 878, `z_query_reply_err` 412, `z_query_reply_del` 289, `send_reply` 644, `QueryResponder::stage` 600, `::borrowing` 463 (7,556), and the responder's 19 reply bodies (2,126) | -2,500 to -4,500 (doors and sessions). **Closed, measured: -2,592** on the gated pico `.text`: -1,424 before `a50fbd4108`, then 607,660 at `a50fbd4108` to 604,364 at `d8196a85ef` (-3,296, of which -2,128 is the transport-chain hook merged in with it): -1,136 for a reply's key judged once, by the core's responder in the dialect of the API that asked, and -32 for the marshal's `anyke` flag. Rejected after measuring: `z_query_accepts_replies` through `ReplyKeyExpr::from_parameter_bytes_in` (+32), `parameters_has_anyke` out of line (+64) | U1 K1; U2 A1 (the accessors read the row) | `a_query_is_answered_and_its_final_follows_the_reply`, `a_kept_query_holds_its_final_until_it_is_dropped`, `a_query_kept_past_its_session_holds_none_of_it`, `keeping_answering_and_letting_go_of_a_query_allocate_nothing` (`crates/wz-capi-coop/src/tests/queryable.rs`), `queryable_roundtrip.rs`, `reply_options_roundtrip.rs`; the key judgement's: `each_dialect_accepts_exactly_the_lists_its_api_does` (`crates/wz-session-core/src/reply_acceptance.rs`, 3,906 lists against zenoh-pico's own scan and zenoh's reading), `the_door_answers_the_responders_verdict_as_pico_does` (`crates/wz-capi-pico/src/query.rs`); new: a cloned query's final leaves once, after the last clone is dropped (red if a clone's drop sends a final) |
| **U6-3b** (U6-3's delivery half) | one query row owns its Final and its route: an arriving Request is one row of a query table (its face's handle, its rid, its QoS, its acceptance and a count) whose sink is resolved once; each call pinned and each keep adds one to the count, each release takes one, and the release that leaves none writes the Final through the row's sink. The four records that a query owes its Final (`crates/wz-session-core/src/query_plane.rs` @ `pub struct FinalHolds<`, `reply_stage.rs` @ `pub struct FinalStage<`, the per-call hold of `query_plane.rs` @ `pub fn admit_call(`, the engine's held-query slab; of these `admit_call` stands as a name, the one row's count taken for a call and no record of its own: 4.1) and the route derived again from the query's generation (`crates/wz-capi-coop/src/engine.rs` @ `fn send_reply(` and `answer`) go, with `owe_finals`, `take_pending_final_rids` and the per-generation dispatch. A full table still refuses before the callback and sends no Final. The row is wz-session-core's, the one model every engine reads, in this order of commits: (1) the row, the coop engine moved onto it (the caller still hands the sink a Final is written through); (2) the row's sink resolved once at arrival and held in the row, so the route derived again from the generation, the per-generation dispatch and `take_pending_final_rids` are deleted. The route names the link SESSION the Request came on, not the face alone: the querier's request id lives in that session, so the row keeps the face's place and that session's generation (a group's slot and its join generation), and a reply or Final whose place now holds another session is dropped and counted. A put's leg is the other rule: it follows its face onto the face's new link; (3) to (5) the tokio engine, wz-admin and the generic observer, each in a commit of its own; (6) `FinalStage` and the `FinalStaging` trait deleted; every dispatch arrives at the one row table (`crates/wz-session-core/src/query_rows.rs` @ `pub struct FinalHolds<`) through `RequestFinals`, kept by ruling as the seam of three keepers that reach the rows differently (directly, `LinkRows`; behind the coop plane's lock, `Arrivals`; with the tokio runtime's release staged behind the handlers, `ArrivingQueries`), and each request a dispatch takes is an `Arrival` it must owe or close: one dropped with neither is counted, owed a Final of the default QoS and stops a debug build. One table per session, sized by `MAX_PENDING_FINALS`, in every engine; the slot's row is 16 B against the stage's 8 B (+64 B per slot, accepted). zenoh-pico keeps one counted query per Request and writes its Final as the last clone drops (`vendor/zenoh-pico/src/session/queryable.c` @ `_z_query_rc_t query = _z_query_rc_new_undefined();`, `vendor/zenoh-pico/src/net/query.c` @ `void _z_query_clear(_z_query_t *q) {`), about 2.4 KB | `DirectSink::hand_request` 2,441, `call_queryables` 2,569, `pin_queryables` 1,039, `answer`'s closures 1,252, `owe_final` 1,700, `take_pending_final_rids` 411 (9,412) | -4,500 to -6,000 | U6-3 (the query a held row) | `a_query_is_answered_and_its_final_follows_the_reply`, `a_kept_query_holds_its_final_until_it_is_dropped` (`crates/wz-capi-coop/src/tests/queryable.rs`); new: a query refused for want of a row calls no queryable and sends no Final (red if a Final follows the refusal), and a query answered by two queryables, one of which keeps it, sends its Final once, after the kept one is dropped (red if the first release sends it) |
| **U6-4** (K3's rest; done) | a peer's tokens are the Token rows of its remote declarations alone: `PeerTokens` goes, a lost face's tokens are read off its peer rows, the session's own tokens answered from the entity table | `PeerTokens::news_undeclared` 703, `::bind_declared` 560, `::take_lost` 541, `::sourced_id` 311, `Registry::owe_tokens_of` 282, `TokenAnswers::answer_record` 818 and its closure 123, `LivelinessRegistry::dispatch_record_unclaimed` 340, `SessionTables as HeldTokens::each_token` 183 (3,861) | -1,200 to -2,000 | U1 K3 (a lost face's rows by its peer chain); E2 (landed). RS3 has landed (`1619838bb5`, `3a7d21de04`), so nothing blocks it. **U6-4a** (`3bae72d7ff`): a peer's token is read by one body, `PeerTokens::read_token_view`, for both the fan to the subscribers and the news a caller hands out; the two copies of that reading (`apply_token_*`, `news_*`) went. U6-4b (the `PeerTokens` type) and U6-4c (the session's own tokens) wait on the session-core tables' key handle. **Reachability, to read against `nm`:** the cooperative engine answers a link's Interest in its own arm (`engine/direct.rs` @ `RecordKind::Interest =>`, then `replay::answer_link`) and hands no record to `SlotObserverOf::dispatch_event` or `::dispatch_interest_record`, so `TokenAnswers::answer_record` and `drain_declare_replies` look unreachable on the twin, and the 818 + 123 B above may be a reading of an older base. **Done.** U6-4b: `b620a9cc84` (a peer's declarations one record; `PeerTokens`, `FaceToken`, `OwedTokens` and `owe_tokens_of` are gone). U6-4c, the twin half: `TokenAnswers` and the peer tables' field that held it went; the answers are free functions of `declare/local_token.rs` handed the face's link (`answer_to`, `answer_record`), so a peer's tables keep no copy of their face's link for them. **The code saving was already realised before U6-4c:** `nm` of pico-client-coop-nostd on main shows no `TokenAnswers`, `LocalTokenRegistry` or `answer_record` symbol, so the 818 + 123 B were an older base's reading; U6-4c saves state (one face link per peer table under `link-sets`) and no code on the twin. The observer engines (tokio, lwip) still answer from `LocalTokenRegistry`; moving them onto the entity table is one session core's, U1's residual row T1 | `a_peer_token_is_a_row_of_the_peers_remote_declarations`, `a_repeated_decl_token_for_a_known_id_fires_no_second_put`, `undecl_token_dispatches_delete_sample_using_remembered_keyexpr`, `link_loss_flushes_every_remote_token_as_a_delete`, `the_tokens_of_faces_that_went_are_owed_as_one_relation_of_tokens`, `a_lost_link_takes_the_routers_tokens_and_a_new_one_is_told_the_sessions` (`crates/wz-capi-coop/src/tests/liveliness.rs`), `liveliness_face_death.rs` |
| **U6-5** | a get's cancellation is its row's end: the fan in the door's place names the get row, no list of its own | `CancellationToken::cancel_without_waiting` 713, `CancellableFan as Drop::drop` 499, `::register` 331, `::attach` 92, `CoopEngine as FanCanceller::cancel_fan` 557 (2,192) | -500 to -1,000 | U6-1 | `a_cancelled_get_ends_without_a_step`, `a_get_cancelled_before_its_answer_is_handed_nothing_after_the_cancel`, `a_fan_cancelled_inside_its_issue_is_ended_by_the_issue` |

Sum U6-1 to U6-5: **-9,200 to -16,000**, sessions about -6,000 to -10,500, the rest in doors. The doors half
of the get's issue (`get_door`'s 4,846 doors lines, the querier's `declare_querier_row` 1,206 and
`free_querier` 413) is U2 G1's and not counted here; the queryable's and the liveliness doors
(`declare_queryable_row` 929, `declare_liveliness_subscriber_in` 523, `declare_liveliness_subscriber_row`
368, `declare_token_row` 368, `marshal_liveliness` 312) are U2 D1's.

Order: U6-4 first (its prerequisite is U1 K3 alone and its behaviour is settled); U6-1 after U1 K2 and
P1; U6-2 and U6-5 on U6-1; U6-3 after U1 K1 and U2 A1; U6-3b with U6-3, as its delivery half; U6-2b
after U6-3 and U6-3b. U6-3b and U6-2b are outside the sum above and add -6,000 to -8,500 to it, nearly
all in sessions.

## 4. Steps, bytes and prerequisites in one table

| step | twin (est., B) | prerequisite | state on main (4.1: `ecad8ad83b`, and `9d23f37f95` for U4-1 to U4-11 and U6) |
|---|---:|---|---|
| U4-1 (B8a) | -300 to -700 | none (written on `adv-kind-1130`) | done (1.4) |
| U4-2 (U4b) | -300 to -700 | none (written on `adv-kind-1130`) | done (1.4) |
| U4-3 (U4g) | -300 to -700 | none (written on `adv-kind-1130`) | done (1.4) |
| U4-4 (S5a) | -600 to -1,200 | none | done (1.4) |
| U4-5 (U4a) | -400 to -800 | U4-1 | done (1.4) |
| U4-6 (U4c) | -800 to -1,500 | U4-5 | done (1.4) |
| U4-7 (U4d) | -500 to -1,200 | U4-3, U4-4 | done (1.4) |
| U4-8 (U4e) | -400 to -900 | U4-1 | done (1.4) |
| U4-9 | -800 to -1,500 | U4-8 | done (1.4) |
| U4-10 (U4f) | -600 to -1,200 | U4-3 | done (1.4) |
| U4-11 | -1,800 to -3,000 | U6-1, U4-4 | done (1.4) |
| U4-12 (U1 P2) | in U1 | U4-11, U1 P1 | partly (U1 5.14) |
| U4-13 (B8c) | 0 | U4-1 | done |
| U4-14 | not priced | none | done |
| U4-15 | not priced | none | done |
| U4-16 | not priced | none | done |
| U4-17 | not priced | none | done |
| U4-18 | not priced | U4-21 | done |
| U4-19 | not priced | none | done |
| U4-20 | 0 (a reading) | none | done |
| U4-21 | not priced | none | done, (a) and (b) |
| U4-22 to U4-29, U4-28b | not priced | U4-20 | done |
| U5-1 | -3,000 to -5,000 | group-face G1, U1 K3 | done on the twin |
| U5-2 | -1,500 to -2,500 | group-face G3, entity-machine E1 | done; the rest leaves with T9 |
| U5-3 | -300 to -600 | group-face G1, G3 | done on the twin |
| U5-4 | -3,000 to -5,500 | U3 G1, G2, TL3; group-face G5 | done; the rest leaves with T9 |
| U5-5 | -300 to -700 | codec-forge F1 | done |
| U5-6 | -5,500 to -8,500 | group-face G4, G6; U1 S1, S2 | the walk done; the rest with D5 |
| U5-7 | -200 to -400 | transport-l2 TR6, after D5 | open |
| U6-1 | -3,000 to -5,000 | U1 K2, P1 | done (4.1) |
| U6-2 | -2,000 to -3,500 | U6-1, U1 K2, one-receive-walk S2 | done (4.1) |
| U6-3 | -2,500 to -4,500 | U1 K1, U2 A1 | done, measured -2,592 (3.3, 4.1) |
| U6-3b | -4,500 to -6,000 | U6-3 | done (4.1) |
| U6-2b | -1,500 to -2,500 | U6-3, U6-3b | done (4.1) |
| U6-4 | -1,200 to -2,000 | U1 K3 | done with U6-4c (`b50e5ce04f`; 4.1) |
| U6-5 | -500 to -1,000 | U6-1 | done (4.1) |
Totals: U4 -6,800 to -13,400 (plan -10,000; bar from this tree 16,316 by body), U5 -13,800 to -23,200
(plan -10,000), U6 -9,200 to -16,000 (plan -6,000 in sessions; this note's sessions share -6,000 to
-10,500). Together -29,800 to -52,600 against the plan's -26,000.

### 4.1 State read on main at `ecad8ad83b` (2026-12-05)

Read from the code and the tests on main; nothing was built for it. A step is **done** when the
bodies its row deletes are gone and the tests that accept it are on main, **partly** when some are,
**open** when none are. A test is named only where it is on main. "On the twin" means the
cooperative engine's form; what another engine still holds is named under "left".

| step | state | commit | held by | left |
|---|---|---|---|---|
| U4-12 | open at this reading; partly at `9d23f37f95` | | | it is U1 P2 (`u1-one-session-core.md` 5.14): the lodge half is done, the host's bound (`EngineHolder` over `SessionApi`) is D3-8's |
| U4-13 | done | `87a303e1fb` | `a_heap_cache_answers_as_a_cache_in_chunks_for_the_same_samples` (`crates/wz-ext-pubsub/src/advanced_cache/tests.rs`) | nothing of the row: the heap cache keeps each sample as the record a cache in chunks writes (`chunks::head_in`, `sample_head`), laid in one box (`struct HeapRecord {`), and `CachedSample`, `Held::of`, `SampleBody::to_cached` and `cache_sample` are gone; a host keeps a sample through `CacheStore::retain`. A heap record holds no `Retained`, which no host handed the heap cache (the C ABI's caches in chunks hold theirs beside the cache). Outside the row: `wz-capi-c`'s publication cache keeps a private sample struct of its own (`crates/wz-capi-c/src/zenoh_ext.rs` @ `struct CachedSample {`) |
| U4-14 | done | `05c92e54e4` | `a_sporadic_beacon_is_declared_blocking_and_a_periodic_one_dropping` | nothing |
| U4-15 | done | `8bbd3a75f5` | `a_zenoh_pico_periodic_beacon_runs_before_the_first_sample_with_the_wrapped_number`, `the_doors_periodic_beacon_beats_before_the_first_sample` | nothing: the rule is data, `heartbeat_due` takes the contract (`AdvancedContract`) the door hands |
| U4-16 | done | `0059fb36e1` | `a_heartbeat_whose_job_is_refused_refuses_the_declaration` | nothing |
| U4-17 | done | `7b25868280` | `zenoh_picos_keys_spell_the_zid_in_32_digits`, `zenohs_keys_spell_the_zid_in_zenohs_text` (`advanced_ke.rs`); `zenoh_picos_reader_takes_five_chunks_from_the_back_and_drops_the_rest` (a short, an uppercase, a 33-digit and an all-zero zid, eid 0, eleven digits, a two-chunk meta, no `@adv`), `zenohs_reader_takes_the_zid_text_zenoh_picos_drops`; `a_zenoh_pico_subscriber_reads_and_asks_in_zenoh_picos_text_in_each_arm` | nothing |
| U4-18 | done | `0a393d829e` | `a_source_met_while_the_history_is_out_has_its_job_once_it_is_in`, `a_refused_source_job_leaves_the_subscriber_standing` | nothing |
| U4-19 | done | `66182f4481` | `a_put_refused_its_time_spends_a_number_as_the_build_says` | nothing |
| U4-20 | done | `00f875af16` | the reading of 1.4: each row is `same`, a step (U4-22 to U4-29, all done) or a limit of the build | nothing |
| U4-21 | done | `d7bbb71650` | (a) `a_periodic_get_that_does_not_go_out_is_asked_again_the_next_period`; (b) `a_periods_list_holds_every_source_of_a_full_table` | nothing: a period's list is the fixed `PeriodicList` (`MAX_ADVANCED_SOURCES` rows), which the Rust door reads (`wz-runtime-tokio/src/advanced_subscriber.rs` @ `periodic_list(job)`); `run_periodic_tick` went with U4-28b |
| U4-22 | done | `88a98fe75b` | `a_gap_across_the_wrap_is_a_hole_of_its_size_and_half_the_ring_ahead_is_behind` | nothing |
| U4-23 | done | `e8bd743710` | `a_gap_is_held_past_the_history_depth_until_its_get_ends` | nothing |
| U4-24 | done | `e8bd743710` | `a_first_sample_held_for_the_history_asks_its_source_from_no_number` | nothing |
| U4-25 | done | `733dc7bbeb` | `a_recovery_ask_the_staging_cannot_keep_is_asked_again_by_the_next_sample` | nothing |
| U4-26 | done | `e8bd743710` | `every_token_of_a_late_publisher_asks_its_history` | nothing |
| U4-27 | done | `8821c8e8f2` | `a_beacon_under_the_history_makes_no_row_under_zenoh_pico` | nothing |
| U4-28 | done | `4e5a33dce8` | `the_history_end_starts_every_zenoh_source_job_again` | nothing |
| U4-28b | done | `71d706fcdd` | `a_machine_without_an_engine_hands_its_job_starts_and_stops_to_its_callback` | nothing |
| U4-29 | done | `b510c23ca4` | `a_zenoh_pico_get_writes_anyke_first_and_the_age_as_printf_does` | nothing |
| U5-1 | done on the twin | `dc5e1c3cfe`, `84d58374f7` | `every_reader_reads_the_members_in_the_order_they_came`, `each_members_departure_is_told_once`, `walking_a_groups_members_a_row_at_a_time_allocates_nothing` (`crates/wz-capi-coop/src/tests/group.rs`) | every reader of the twin walks the group face's peer rows (`next_group_member` over `peers_of`, the told changes, the history); `members_in_arrival` and the member table's own watch are gone. `FaceLinkRow::of_group_member` is gone, its tests read the peer rows (`of_group_peer`). Left: `MulticastDispatcher::depart` stays as the member table's release of a member's machine; `FaceSnapshot::of_group_member`, which the tokio engine's member snapshot reads (`crates/wz-capi-core/src/faces/multicast.rs` @ `fn member_snapshot(`), outside the twin |
| U5-2 | done; the rest closes at the step `docs/design/tokio-engine-exit.md:1225` names | `bba8940932`, `1e14d6953f` | `a_members_interest_is_answered_from_the_tables_behind_a_join`, `a_members_interest_is_answered_with_nothing_in_zenohs_dialects`, `an_aggregate_interest_is_answered_entity_by_entity`, `keys_are_answered_ahead_of_the_entities_only_where_the_group_is_told_them` | the stage's answer (`answer_asks`) and `GroupFace::ask_liveliness` are gone; a member's Interest is answered by the transfer's one scan of the tables. A link's answer and a member's are one body over that scan (`replay::answer_interest`, each reach an `InterestAnswer`; `a_link_and_a_group_asked_the_same_interest_are_answered_the_same_rows_in_order`). Left: `GroupKeyexprAnswers`, kept for the tokio engine alone, whose only user (`GroupKeyexprs`, `crates/wz-runtime-tokio/src/session/mod.rs`) the tokio engine's exit deletes with it, at the step its row names (`docs/design/tokio-engine-exit.md:1225`): nothing of U5-2 is left for the cooperative engine |
| U5-3 | done on the twin | `d94a77ce53`, `a88d4db33e` | `a_key_held_and_let_go_is_declared_and_retracted_on_the_group_by_the_faces_walks`, `a_retraction_reaches_the_group_under_the_key_a_links_retraction_names`, `an_entity_is_retracted_from_the_group_from_its_row_as_it_goes` | a group is told a row's declaration and retraction as a link is, through `replay::told`; `GroupDeclarations::key` and `::retraction_key` are gone, and `GroupDeclarations` stays as the dialect a group reads (`names`, `announced_id`, `retracts`). Left: `retraction_key` in `crates/wz-capi-core/src/faces/multicast.rs`, which the tokio engine's retraction reads (`fn retract_on(`), outside the twin |
| U5-4 | done; the rest closes at the step `docs/design/tokio-engine-exit.md:1227` names | | `the_plan_of_an_endpoint_with_no_interface_joins_and_sends_on_the_hosts_interface`, `a_links_refusals_come_before_either_socket`, `a_links_sender_is_made_from_the_links_plan` (`crates/wz-runtime-posix/src/multicast.rs`) | the cooperative engine opens a group from one plan: the locator is read once at the config (`GroupPlan`, `crates/wz-runtime-coop/src/transport/state.rs`), and the two sockets are laid from one `LinkPlan` that reads the host's interfaces once (`lay_link`). An endpoint with no interface joins and sends on the one interface the host names first, as zenoh's link does (`zenoh-link-udp` 1.10.2 `src/multicast.rs` @ `get_unicast_addresses_of_multicast_interfaces()`, one address, one join), so the new test this row named (a join on each interface) would contradict the preset and is not written. Left: `wz-host-net`'s `multicast` (`Plan::fill_unspecified`, `bind_joined`, `bind_sender`) and `link_interfaces::unicast_addresses_of_multicast_interfaces`, whose users are the tokio runtime's group sockets and the scouting files' stand-in in wz-capi-c's tests, which joins its group with `bind_joined` (`crates/wz-capi-c/tests/it/scout_stand_in.rs:20`); the exit's row says where the stand-in moves and when the module goes (`docs/design/tokio-engine-exit.md:1227`) |
| U5-5 | done | `eba13e707e` | `a_join_with_a_patch_is_read_to_the_same_member_by_every_reader` (`multicast_join.rs`) | the twin's and the MCU seed's hosts write the JOIN through the transmit state (`GroupTxCore::join_at_once`, `::write_join`) over the one encoder (`encode_join_into`, `encode_join` its `Vec` form); every reader goes through `join_decode::join_at`; `JoinIn::read_into` is gone. `decode_join_patch` is built for the tests alone (the receive reads the level off the view, `join_patch`). Left: the tokio engine's beacon writes `encode_join` into its own control queue |
| U5-6 | the walk done; the rest with D5 | `26b8b07eca` | `a_members_frame_whose_own_chain_must_be_refused_is_lent_nothing`, `a_members_two_frames_in_one_datagram_are_both_lent` | a member's datagram is walked by the unit walk and head read a link's receive makes (`unit_walk::walk_units`, `read_head`): a Frame or Fragment whose own chain holds a refused mandatory entry is dropped whole, and a Frame's records end where its batch says, so the next message is read. The link keeps its own copy of the walk and the head read in its dispatch (`drive.rs` @ `fn read_unit<`, `fn dispatch_units<`), as measured: each of three tries that read a link unit's head through `read_head` (`c9140bdd03`, `a72671a97c`, `9e6554a202`) grew `UnicastRx::dispatch_datagram` from 2,000 B to about 2,315 B in `pico-client-coop-nostd` against `0efe6839fb`, with `read_head` already out of line (461 B), so one body for both costs more than the link's copy (`0e224b6e0c`). Left for D5, with the MCU seed's move onto the cooperative engine's types: `GroupStep` (`engine/group.rs`, `group_step.rs`), `GroupPlace::step`, `MulticastDispatcher::session_duties` and `perform_link_duties` are on main; the member's step loses its three trait parameters when members become transport peers |
| U5-7 | open | | | the table-engine instances of `MulticastPeerPolicy` and `SessionFsmMulticastPolicy` are on main (`multicast_dispatch.rs`). The pinned SCE compiles the chart's class (ADR 0168 stages 1 to 3) and reads host words as inputs (ADR 0172), so nothing waits on SCE: `transport.scxml` takes `heard_ms` and `sent_ms` as inputs and one lease superstate (transport-l2 6.10), and moves up after D5 |

**Read again on main at `9d23f37f95` (2026-12-07)**, by grep of the names each row deletes: the rows
whose state 1.4 and 3.3 held, and the three open rows above. U4-13 (`CachedSample`, `HeapSamples`,
`SampleBody::to_cached` stand in `advanced_cache.rs`) and U5-7 (both policies stand in
`multicast_dispatch.rs`) are open as read at `ecad8ad83b`; U4-12 is partly (`EngineHolder` stands).

| step | state | commit | held by | left |
|---|---|---|---|---|
| U4-1 | done | `0331cbf71c` | 1.4's two tests | nothing |
| U4-2 | done | `567038f846` | 1.4's test | nothing: `selector_u32` stays by 1.4's reading, not as a rest |
| U4-3 | done | `190c60547e` | 1.4's test | nothing |
| U4-4 | done | `c8000d1242` | 1.4's test | nothing |
| U4-5 | done | `3c2a3d5f61` | 1.4's test | nothing |
| U4-6 | done | `b298791522` | 1.4's test | nothing |
| U4-7 | done | `647460a3ee` | 1.4's test | nothing |
| U4-8 | done | `959078ee00` | 1.4's test | nothing |
| U4-9 | done | `959078ee00` | 1.4's two tests | nothing |
| U4-10 | done | `5df73e3cea`, `e8716a8199` | 1.4's test | nothing; the per-arm test was U4-17's and is on main with it |
| U4-11 | done | `63e704d74d`, over U6-1's `c75fb516ec` | 1.4's test | nothing |
| U6-1 | done | `c75fb516ec`, `9a5cb740c6` | `a_get_is_answered_and_ends_with_its_final`, `a_gets_leg_carries_the_id_of_its_row`, `a_get_of_one_peer_holds_the_session_once_for_its_links` (`crates/wz-capi-coop/src/tests/get.rs`), `a_get_for_the_session_alone_is_answered_by_its_own_queryables_inside_the_call` (`tests/local_query.rs`) | nothing: `get_on_wire`, `ask_get_legs`, `end_asker` and `hand_out_asked_ends` are gone; every door, the advanced host and the engines ask through the port's one `get`. `make_get_call` and `SessionTables::begin_get` are bodies the row priced, not names it deletes, and stand |
| U6-2 | done | `d92c3af711`, `e2e6e1887d`, `0ab0e59230`, `4d57f1bc9e` | `a_reply_is_handed_to_the_gets_alone_by_its_kind`, `a_latest_get_hands_each_key_it_held_after_its_final`, `a_gets_replies_come_in_their_order_and_its_end_after_them_once`, `a_latest_get_of_two_legs_hands_one_reply_of_a_key_over_both` | nothing: `Onward`, `retire_get`, `raise_get_due`, `forget_get`, `forget_unsent_leg` and `keep_reply_copy` are gone, and a reply's key gate is read in the one admission. `HeldReplies` and `HeldChain` stay by the row's ruling |
| U6-2b | done | `a9b9aa6504`, `7cfd8a01ca` | `a_gets_legs_are_the_faces_of_its_row_and_its_last_final_ends_it`, `a_groups_leg_owes_a_final_of_each_member_and_an_unsent_leg_is_taken_back`, `a_faces_loss_ends_its_legs_and_its_leaving_forgets_them`, `a_reply_from_a_face_whose_leg_ended_is_refused` (`crates/wz-session-core/src/session_tables/tests.rs`); `the_column_holds_every_face_place_and_the_own_queryables_alone` (`crates/wz-capi-coop/src/engine/registry.rs`) | nothing: the `GetLeg` relation is gone. The column the row calls `owed: FaceBits` is `OwedLegs` on main (`get_legs.rs` @ `pub struct OwedLegs<const WORDS: usize, const GROUPS: usize>`: a bit for each place and the group members' Finals); `take_lent_answer` stands as the registry's hand of a Final to its get's column (`engine/registry.rs` @ `fn end_get_leg`), with no leg relation read |
| U6-3 | done | `a50fbd4108`, `d8196a85ef`, `5f0ddb66b5` | the row's tests, all on main | nothing: closed at what was measured (3.3). `QueryHolder` left the port with `5f0ddb66b5`; a kept query is cloned as one count more of the same object (`crates/wz-capi-pico/src/query.rs` @ `pub unsafe extern "C" fn z_query_clone(`) |
| U6-3b | done | `ff457a4262`, `2dc123224b`, `aed019d8b6`, `d92c3af711` | `a_query_is_answered_and_its_final_follows_the_reply`, `a_kept_query_holds_its_final_until_it_is_dropped` | nothing: `FinalStage`, `FinalStaging`, `owe_finals` and `take_pending_final_rids` are gone, and a reply is written by the place its row holds. `QueryPlane::admit_call` stands (`crates/wz-session-core/src/query_plane.rs` @ `pub fn admit_call(`): it is the one row's count taken for a call (`holds.admit(generation, rid)`, given back when no call begins), not a fourth record of the Final |
| U6-4 | done | `3bae72d7ff`, `b620a9cc84`, `b50e5ce04f` | the row's tests but one: `the_tokens_of_faces_that_went_are_owed_as_one_relation_of_tokens` is not on main (it went with `OwedTokens`, `c6ba0ebf05`) | nothing on the twin; the observer engines' answer is U1's residual row T1 |
| U6-5 | done | `522b38a8e3` | `a_cancelled_get_ends_without_a_step`, `a_get_cancelled_before_its_answer_is_handed_nothing_after_the_cancel`; the row's third test, `a_fan_cancelled_inside_its_issue_is_ended_by_the_issue`, is not on main | nothing: `CancellableFan` is gone; one `TokenLink` names its engine and the get's row (`crates/wz-capi-port/src/cancellation.rs` @ `pub const fn of_row(word: u64) -> Self`). `FanCanceller::cancel_fan` stands as the call an engine's canceller answers by that key |

Totals over section 4's 44 steps: 40 done (U5-1 to U5-5 in the twin's form, each with the rest another
engine holds named above), 2 partly (U4-12, U5-6), 2 open (U4-13, U5-7), 0 withdrawn. None of the four
can start in this note alone: U4-12's rest is D3-8's, U4-13 waits on D3-4, U5-6's rest and U5-7 on D5
(U5-7 on TR6 too).

The prerequisites, read the same way: group-face G1 done (`group-face.md` 5.4;
`a_joined_group_is_the_face_row_at_its_place_and_holds_no_link`), G2 and G4 done (5.5); G3 partly
(`ask_groups_for_keyexprs` and `ask_group_for_keyexprs` are gone and a declaration reaches a group by
the faces' walks, `d94a77ce53`; `send_join_on_groups` keeps a walk of its own); G5 partly (G5a's
`66daf4573b`, `44c95ab9bd`; at `ecad8ad83b` `group_joining`, `GroupJoining`, `GroupParts`,
`GroupSessionSeed`, `FaceCells`, `GroupLabel`, `GroupEnd` and `GroupTurn` stood; at `9d23f37f95` only
`GroupLabel` does, in `crates/wz-capi-core/src/drive.rs`); G6 not settled (`ingest_frame_by_src_qos`
and `ingest_fragment_by_src_qos` are gone, and no test of its acceptance was found by name); G7 partly
(`ReplyTable`, `ReplySlots` and `drain_group_replies` are gone at `9d23f37f95`; `MulticastReplySink`
and `RowReplies` stand); U1 S2 done: it was closed at the walk (`u1-one-session-core.md` 5.11), which
keeps `GroupHold` (what the sink of a group's records holds beside a face's) and `AwaitedGroup` (a
group's pump stepped by a read that waits in the group's receive), so the two names standing is its
end state, not a rest (`step_group_row`, `poll_groups` and `read_groups`
are gone).

So U4 is done but for U4-12 and U4-13, which wait on other lanes. U5-1, U5-3 and U5-5 are done on
the twin, each with the small rest named; U5-2 is done but for what T9 deletes; U5-6's walk is done, with a link's copy of it kept, and its rest goes with D5; U5-4 is done
but for what T9 deletes; U5-7 waits on D5 and TR6.

## 5. Interlocks

| lane, step | seam | how this note takes it |
|---|---|---|
| advanced-as-kind B8, S5, U4a to U4g | the same bodies | U4-1 to U4-8 and U4-10 are the lane's steps renumbered; U4-9 and U4-11 are new and the lane's to write |
| U1 K1, K2, K3, P1, P2, S1, S2 (`u1-one-session-core.md` 5) | the tables, the get's legs, the face row, the core's calls, the step | named as prerequisites; U4-12 is U1 P2 and counted there; no step here deletes a body U1 lists |
| U2 A1, D1, G1 (`u2-doors-as-data.md` 4) | the doors of the get, the queryable and the liveliness entities | U6 counts the sessions half; the doors halves are U2's |
| U3 G1, G2, TL3 (`u3-closed-link-set.md` 4) | the group's link type and its open | U5-4 is the group's arm of TL3's open from a plan |
| group-face G0 to G6 | the group's row | prerequisites of U5; U5a and U5b are U5-1 and U5-2, U5c is U5-7 |
| twin-driver TD4 | the locks' entries in each door | the 3,070 driver bytes of the advanced bodies are TD4's |

## 6. What this note does not claim

- Nothing here was built or measured. Every body figure is the explain at `def2719abe`; every range is an
  estimate from those bodies and zenoh-pico's for the same job, to be read by line in its lane before it
  is promised.
- The advanced bar (16,316) compares bodies by name; a body inlined into a non-advanced one is counted
  where it was inlined.
- That the client is unchanged by every step: expected, since it links none of these bodies, and to be
  read by main at each step.

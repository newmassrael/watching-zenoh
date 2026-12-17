# The advanced doors: zenoh-pico's advanced entities, job by job

The register's steps `WS-4`, `ADV-1`, `ADV-2` and `ADV-3` (`deploy/size-steps/register`), owned by
`ws-adv-1216`. This note is the structural replacement of the cell where wz loses most in the
api image: the advanced publisher and subscriber of the pico C ABI, its doors and the
`wz-ext-pubsub` bodies those doors link.

## 0. The cell and the target

Read on 2026-12-17 from the ledger's explain report of `pico-api-coop-nostd`
(`size_ledger_gate.py --explain pico-api-coop-nostd`, zenoh-pico pin `6a881c21dad1`).

| | wz | zenoh-pico |
|---|---:|---:|
| doors area, advanced owners (by owner, each byte once) | 36,421 | 21,732 |
| the cache, which zenoh-pico counts in its language area (`src/collections/advanced_cache.c`) | in the row above | 2,478 |
| the pair | 36,421 | 24,210 |

zenoh-pico's 21,732 are `src/api/advanced_subscriber.c` 13,808, `src/api/advanced_publisher.c`
4,254 and the two headers' inline bodies 2,951 and 719. wz keeps its publisher's cache in this
cell (`wz_ext_pubsub::advanced_cache`), so zenoh-pico's cache is paired with it here and the
target is the pair: **the advanced owners of the doors area at most 24,210 B in
pico-api-coop-nostd**, 12,211 B less than today; with the bodies zenoh-pico reaches only from its
advanced entities outside this cell (section 4.5, paired 2026-12-17) **28,491 B**, 7,930 B less
than today. The client and the peer images link no advanced
body on either side (0 and 0 in `pico-client-coop-nostd` and `pico-peer-coop`), and stay at 0.
No step adds RAM: the samples stay in the chunks the session reserves for them today.

wz's owners of the cell (300 B or more):

| wz owner | bytes |
|---|---:|
| `wz_ext_pubsub::advanced_subscriber::host` | 7,537 |
| `wz_ext_pubsub::advanced_subscriber::state` | 4,614 |
| `wz_capi_pico::advanced` | 3,832 |
| `wz_capi_pico::advanced_block` | 2,801 |
| `wz_ext_pubsub::advanced_cache::chunks` | 2,636 |
| `wz_ext_pubsub::advanced_subscriber::plans` | 1,978 |
| `wz_ext_pubsub::advanced_subscriber::held` | 1,955 |
| `wz_ext_pubsub::advanced_cache` | 1,737 |
| `wz_ext_pubsub::advanced_subscriber::walked` | 1,737 |
| `wz_ext_pubsub::advanced_subscriber::miss_listeners` | 1,282 |
| `wz_ext_pubsub::advanced_subscriber::state::sources` | 1,079 |
| `wz_ext_pubsub::pico_time_range` | 1,041 |
| `wz_ext_pubsub::advanced_ke` | 750 |
| `wz_ext_pubsub::sample_head` | 662 |
| `wz_ext_pubsub::advanced_publisher` | 548 |
| `wz_ext_pubsub::advanced_cache::memory` | 385 |

## 1. zenoh-pico line by line

Every function of the three files, its lines at the pin, the job it does (section 2) and its
bytes as linked (the explain report's symbol bytes, a body's inlined callees counted in it). A
function with no bytes is inlined into its caller: `_ze_advanced_subscriber_timestamped_state_init` (151-156), `_ze_advanced_subscriber_state_init` (174-211), `_ze_advanced_subscriber_state_new` (213-227), `_ze_advanced_subscriber_state_check` (246-249), `__unsafe_ze_advanced_subscriber_trigger_miss_handler_callbacks` (409-421), `__unsafe_ze_advanced_subscriber_deliver_and_flush` (424-444), `__unsafe_ze_advanced_subscriber_flush_sequenced_source` (448-482), `__unsafe_ze_advanced_subscriber_flush_timestamped_source` (485-505), `_ze_advanced_subscriber_query_ctx_null` (743-747), `_ze_advanced_subscriber_query_ctx_free` (885-893), `_ze_advanced_subscriber_initial_query` (935-944), `_ze_advanced_subscriber_sequenced_query` (946-957), `_ze_advanced_subscriber_timestamped_query` (959-970), `_ze_advanced_subscriber_parse_liveliness_keyexpr_u32` (1239-1260), `_ze_advanced_subscriber_ke_suffix` (1652-1679), `_ze_advanced_publisher_state_init` (30-37), `_ze_advanced_publisher_state_check` (39-42), `_ze_advanced_publisher_ke_suffix` (136-167), `_ze_advanced_publisher_sequencing_options` (363-388), `_ze_advanced_cache_query_match_key` (44-47), `_ze_advanced_cache_query_parse_max` (49-57), `_ze_advanced_cache_query_parse_range` (59-76), `_ze_advanced_cache_query_parse_time` (78-86), `_ze_advanced_cache_query_parse_parameters` (88-115), `_ze_advanced_cache_range_contains` (117-120), `_ze_advanced_cache_init` (211-298). The owned-type functions the
headers' macros make (`*_take`, `*_drop`, `*_loan`, `*_move`, `ze_internal_*_null`,
`ze_internal_*_check`) are 864 B more, counted in DECLARE and UNDECLARE below.

| zenoh-pico function | file:lines | job | bytes |
|---|---|---|---:|
| `_ze_advanced_subscriber_state_lock_mutex_if_not_cancelled` | api/advanced_subscriber.c:38-49 | SAMPLE | 55 |
| `_ze_advanced_subscriber_state_unlock_mutex` | api/advanced_subscriber.c:51-55 | SAMPLE | 21 |
| `_ze_sample_miss_listener_clear` | api/advanced_subscriber.c:57-60 | MISS | 37 |
| `_ze_sample_miss_listener_drop` | api/advanced_subscriber.c:62-84 | MISS | 301 |
| `_ze_advanced_subscriber_sequenced_state_init` | api/advanced_subscriber.c:90-127 | DECLARE | 497 |
| `_ze_advanced_subscriber_sequenced_state_clear` | api/advanced_subscriber.c:129-149 | UNDECLARE | 134 |
| `_ze_advanced_subscriber_timestamped_state_clear` | api/advanced_subscriber.c:158-163 | UNDECLARE | 42 |
| `_ze_advanced_subscriber_state_null` | api/advanced_subscriber.c:165-172 | DECLARE | 94 |
| `_ze_advanced_subscriber_state_clear` | api/advanced_subscriber.c:229-244 | UNDECLARE | 180 |
| `_ze_advanced_subscriber_check` | api/advanced_subscriber.c:251-256 | DECLARE | 137 |
| `_ze_advanced_subscriber_null` | api/advanced_subscriber.c:258-266 | DECLARE | 185 |
| `_ze_advanced_subscriber_undeclare` | api/advanced_subscriber.c:268-285 | UNDECLARE | 394 |
| `_ze_advanced_subscriber_clear` | api/advanced_subscriber.c:287-301 | UNDECLARE | 318 |
| `_ze_advanced_subscriber_populate_query_params` | api/advanced_subscriber.c:307-406 | RECOVERY | 496 |
| `__unsafe_ze_advanced_subscriber_handle_sample` | api/advanced_subscriber.c:509-725 | SAMPLE | 2,537 |
| `_ze_advanced_subscriber_query_reply_handler` | api/advanced_subscriber.c:749-788 | RECOVERY | 258 |
| `__unsafe_ze_advanced_subscriber_initial_query_drop_handler` | api/advanced_subscriber.c:796-826 | RECOVERY | 839 |
| `__unsafe_ze_advanced_subscriber_sequenced_query_drop_handler` | api/advanced_subscriber.c:829-840 | RECOVERY | 460 |
| `__unsafe_ze_advanced_subscriber_timestamped_query_drop_handler` | api/advanced_subscriber.c:843-853 | RECOVERY | 282 |
| `_ze_advanced_subscriber_query_drop_handler` | api/advanced_subscriber.c:855-883 | RECOVERY | 190 |
| `_ze_advanced_subscriber_run_query` | api/advanced_subscriber.c:895-933 | RECOVERY | 546 |
| `_ze_advanced_subscriber_periodic_query_ctx_null` | api/advanced_subscriber.c:978-981 | RECOVERY | 27 |
| `_ze_advanced_subscriber_periodic_query_ctx_drop` | api/advanced_subscriber.c:983-989 | RECOVERY | 81 |
| `_ze_advanced_subscriber_periodic_query_ctx_free` | api/advanced_subscriber.c:991-998 | RECOVERY | 41 |
| `_ze_advanced_subscriber_periodic_query_handler` | api/advanced_subscriber.c:1000-1068 | RECOVERY | 458 |
| `_ze_advanced_subscriber_periodic_query_dropper` | api/advanced_subscriber.c:1070-1073 | RECOVERY | 24 |
| `__unsafe_ze_advanced_subscriber_spawn_periodic_query` | api/advanced_subscriber.c:1076-1132 | RECOVERY | 387 |
| `_ze_advanced_subscriber_subscriber_callback` | api/advanced_subscriber.c:1134-1205 | SAMPLE | 494 |
| `_ze_advanced_subscriber_subscriber_drop_handler` | api/advanced_subscriber.c:1207-1237 | SAMPLE | 230 |
| `_ze_advanced_subscriber_parse_liveliness_keyexpr` | api/advanced_subscriber.c:1266-1331 | DETECT | 501 |
| `_ze_advanced_subscriber_liveliness_callback` | api/advanced_subscriber.c:1333-1499 | DETECT | 1,038 |
| `_ze_advanced_subscriber_liveliness_drop_handler` | api/advanced_subscriber.c:1501-1507 | DETECT | 79 |
| `_ze_advanced_subscriber_heartbeat_callback` | api/advanced_subscriber.c:1509-1641 | HEARTBEAT | 693 |
| `_ze_advanced_subscriber_heartbeat_drop_handler` | api/advanced_subscriber.c:1643-1649 | HEARTBEAT | 79 |
| `ze_declare_advanced_subscriber` | api/advanced_subscriber.c:1681-1841 | DECLARE | 3,134 |
| `ze_declare_background_advanced_subscriber` | api/advanced_subscriber.c:1843-1850 | DECLARE | 55 |
| `ze_undeclare_advanced_subscriber` | api/advanced_subscriber.c:1852-1854 | UNDECLARE | 5 |
| `ze_advanced_subscriber_keyexpr` | api/advanced_subscriber.c:1856-1858 | DECLARE | 21 |
| `ze_advanced_subscriber_id` | api/advanced_subscriber.c:1860-1862 | DECLARE | 28 |
| `ze_advanced_subscriber_declare_sample_miss_listener` | api/advanced_subscriber.c:1864-1898 | MISS | 421 |
| `ze_advanced_subscriber_declare_background_sample_miss_listener` | api/advanced_subscriber.c:1900-1906 | MISS | 43 |
| `ze_undeclare_sample_miss_listener` | api/advanced_subscriber.c:1908-1910 | MISS | 5 |
| `ze_advanced_subscriber_detect_publishers` | api/advanced_subscriber.c:1912-1945 | DETECT | 365 |
| `ze_advanced_subscriber_detect_publishers_background` | api/advanced_subscriber.c:1947-1954 | DETECT | 46 |
| `ze_advanced_subscriber_history_options_default` | api/advanced_subscriber.c:1956-1961 | DECLARE | 17 |
| `ze_advanced_subscriber_last_sample_miss_detection_options_default` | api/advanced_subscriber.c:1963-1967 | DECLARE | 12 |
| `ze_advanced_subscriber_recovery_options_default` | api/advanced_subscriber.c:1969-1973 | DECLARE | 23 |
| `ze_advanced_subscriber_options_default` | api/advanced_subscriber.c:1975-1987 | DECLARE | 57 |
| `_ze_advanced_publisher_state_clear` | api/advanced_publisher.c:44-58 | PUB | 133 |
| `_ze_advanced_publisher_check` | api/advanced_publisher.c:60-64 | PUB | 107 |
| `_ze_advanced_publisher_null` | api/advanced_publisher.c:66-72 | PUB | 226 |
| `_ze_undeclare_advanced_publisher_clear` | api/advanced_publisher.c:74-95 | PUB | 423 |
| `ze_advanced_publisher_cache_options_default` | api/advanced_publisher.c:101-108 | PUB | 38 |
| `ze_advanced_publisher_sample_miss_detection_options_default` | api/advanced_publisher.c:110-115 | PUB | 19 |
| `ze_advanced_publisher_options_default` | api/advanced_publisher.c:117-125 | PUB | 49 |
| `ze_advanced_publisher_put_options_default` | api/advanced_publisher.c:127-129 | PUB | 5 |
| `ze_advanced_publisher_delete_options_default` | api/advanced_publisher.c:131-133 | PUB | 5 |
| `_ze_advanced_publisher_heartbeat_handler` | api/advanced_publisher.c:169-213 | PUB | 342 |
| `_ze_advanced_publisher_heartbeat_dropper` | api/advanced_publisher.c:215-219 | PUB | 41 |
| `ze_declare_advanced_publisher` | api/advanced_publisher.c:221-361 | PUB | 2,543 |
| `ze_undeclare_advanced_publisher` | api/advanced_publisher.c:390-392 | PUB | 5 |
| `ze_advanced_publisher_put` | api/advanced_publisher.c:394-408 | PUB | 295 |
| `ze_advanced_publisher_delete` | api/advanced_publisher.c:410-424 | PUB | 282 |
| `ze_advanced_publisher_keyexpr` | api/advanced_publisher.c:426-428 | PUB | 21 |
| `ze_advanced_publisher_id` | api/advanced_publisher.c:430-432 | PUB | 28 |
| `ze_advanced_publisher_get_matching_status` | api/advanced_publisher.c:434-437 | PUB | 21 |
| `ze_advanced_publisher_declare_matching_listener` | api/advanced_publisher.c:439-443 | PUB | 37 |
| `ze_advanced_publisher_declare_background_matching_listener` | api/advanced_publisher.c:445-448 | PUB | 21 |
| `_ze_advanced_cache_query_handler` | collections/advanced_cache.c:122-209 | CACHE | 1,449 |
| `_ze_advanced_cache_new` | collections/advanced_cache.c:300-316 | CACHE | 746 |
| `_ze_advanced_cache_add` | collections/advanced_cache.c:318-337 | CACHE | 148 |
| `_ze_advanced_cache_free` | collections/advanced_cache.c:339-362 | CACHE | 157 |

## 2. The jobs, paired

Symbol bytes on both sides (a body's inlined callees counted with it, so a total is larger than
the owners' 36,421 and 24,210 above). zenoh-pico has no MACHINE and no STORE: its callbacks call
its state under the state's mutex, and it keeps a sample as a `_z_sample_t` copy in its generic
ring and sorted map, which its collections count, not this cell.

| job | zenoh-pico | wz | over |
|---|---:|---:|---:|
| DECLARE | 4,539 | 4,888 | +349 |
| SAMPLE | 3,337 | 3,971 | +634 |
| RECOVERY | 4,089 | 2,526 | -1,563 |
| HEARTBEAT | 772 | 0 | -772 |
| DETECT | 2,084 | 2,355 | +271 |
| MISS | 887 | 1,497 | +610 |
| UNDECLARE | 1,171 | 1,569 | +398 |
| PUB | 5,048 | 7,064 | +2,016 |
| CACHE | 2,500 | 5,307 | +2,807 |
| MACHINE | 0 | 6,636 | +6,636 |
| STORE | 0 | 3,387 | +3,387 |
| OTHER | 0 | 484 | +484 |
| total | 24,427 | 39,684 | +15,257 |

What loses: the MACHINE (6,636, the host's walk of its own column, which zenoh-pico does not
have), the CACHE with the STORE (8,694 against zenoh-pico's 2,500: two forms of a kept sample and
two readers of it), and the publisher's PUB (+2,016: a put of its own beside the plain put).
RECOVERY is under zenoh-pico's (its five drop handlers are one `Finish` here).

## 3. wz's bodies, linked, by job

Every body of 40 B or more the explain report links in the cell.

| job | wz body | bytes |
|---|---|---:|
| DECLARE | `advanced::declare_subscriber_state` | 3,767 |
| DECLARE | `<advanced::PlainEntities as as::host::Declarer<EH>>::entity` | 564 |
| DECLARE | `ze_declare_background_advanced_subscriber` | 181 |
| DECLARE | `advanced::declare_advanced_subscriber` | 118 |
| DECLARE | `<advanced::AdvSubState>::keyexpr` | 85 |
| DECLARE | `ze_advanced_subscriber_id` | 68 |
| DECLARE | `advanced::subscriber_refusal_code` | 44 |
| SAMPLE | `<as::state::State>::admit` | 1,338 |
| SAMPLE | `<as::state::Outlet>::hold_back` | 807 |
| SAMPLE | `<as::state::Outlet>::drain` | 669 |
| SAMPLE | `advanced::hand_adv_sample` | 591 |
| SAMPLE | `<as::state::Outlet>::drain_contiguous` | 234 |
| SAMPLE | `<as::state::Outlet>::pass` | 137 |
| SAMPLE | `advanced::let_go_adv_sample` | 107 |
| SAMPLE | `zext_advanced_subscriber_get_losses` | 52 |
| RECOVERY | `as::host::ask::<EH>` | 688 |
| RECOVERY | `<as::state::State>::finish_history` | 468 |
| RECOVERY | `<as::plans::GetParameters>::history` | 415 |
| RECOVERY | `<as::state::State>::handle_recovered_reply` | 413 |
| RECOVERY | `<as::plans::GetParameters>::push` | 240 |
| RECOVERY | `as::host::ask_recovery` | 98 |
| RECOVERY | `as::host::ask_of_recovery` | 78 |
| DETECT | `advanced::detect_publishers_on` | 497 |
| DETECT | `<as::state::sources::Sources<as::state::SourceKey, as::state::SourceState>>::meet` | 401 |
| DETECT | `as::plans::parse_pico_adv_key` | 392 |
| DETECT | `as::state::sources::vacant_among` | 225 |
| DETECT | `<as::state::sources::Sources<as::state::SourceKey, as::state::SourceState>>::find` | 208 |
| DETECT | `as::plans::c_strtoul_u32` | 205 |
| DETECT | `as::state::meet` | 161 |
| DETECT | `<as::state::sources::Sources<as::state::SourceKey, as::state::SourceState>>::put` | 104 |
| DETECT | `as::plans::last_chunk` | 45 |
| DETECT | `as::plans::digits` | 43 |
| MISS | `<as::miss_listeners::MissListeners>::tell` | 411 |
| MISS | `advanced::declare_miss_listener_on` | 370 |
| MISS | `<wz_capi_port::column::OwnerTurn>::new::call::<as::host::in_turn<EH>>::declare_miss_callba` | 275 |
| MISS | `advanced::release_miss_listener` | 179 |
| MISS | `as::host::out_miss::<EH>` | 157 |
| UNDECLARE | `<as::host::Rows<EH>>::retract` | 763 |
| UNDECLARE | `as::host::let_go_part::<EH>` | 625 |
| UNDECLARE | `advanced::release_advanced_subscriber` | 88 |
| PUB | `advanced::declare_advanced_in` | 2,648 |
| PUB | `<advanced_block::Block>::publish` | 1,569 |
| PUB | `ze_declare_advanced_publisher` | 593 |
| PUB | `ze_advanced_publisher_put` | 493 |
| PUB | `advanced_publisher::stamp_and_send::<<advanced_block::Block>::publish::{closure#1}, <advan` | 442 |
| PUB | `<advanced_block::Block>::retract` | 205 |
| PUB | `advanced_block::beacon_run::<advanced::AdvPubState>` | 166 |
| PUB | `advanced_block::write_own_key` | 123 |
| PUB | `advanced_block::beacon_let_go::<advanced::AdvPubState>` | 103 |
| PUB | `advanced_block::time_head` | 102 |
| PUB | `ze_advanced_publisher_delete` | 75 |
| PUB | `ze_advanced_publisher_id` | 75 |
| PUB | `advanced_block::let_go_of` | 67 |
| PUB | `advanced_ke::publisher_detection_key` | 59 |
| PUB | `advanced::free_advanced_publisher` | 56 |
| PUB | `ze_advanced_publisher_get_matching_status` | 49 |
| CACHE | `advanced_block::answer_cache_with::<advanced_cache::PicoTimeReader>::{closure#0}` | 984 |
| CACHE | `<advanced_cache::chunks::ChunkQueue>::admit` | 599 |
| CACHE | `<advanced_cache::QueuedSamples as advanced_cache::HeldSamples>::for_each_held` | 540 |
| CACHE | `advanced_cache::chunks::read_record` | 497 |
| CACHE | `pico_time_range::parse` | 377 |
| CACHE | `<advanced_cache::chunks::Stream>::put` | 270 |
| CACHE | `pico_time_range::age_seconds_text` | 233 |
| CACHE | `advanced_cache::answer_from_ring::<advanced_cache::QueuedSamples, advanced_cache::PicoTime` | 216 |
| CACHE | `pico_time_range::duration` | 214 |
| CACHE | `pico_time_range::resolve` | 208 |
| CACHE | `<advanced_cache::chunks::Chain>::link_after` | 193 |
| CACHE | `advanced_block::answer_cache` | 190 |
| CACHE | `<advanced_cache::chunks::Chain>::unlink` | 186 |
| CACHE | `advanced_cache::chunks::write_record` | 148 |
| CACHE | `advanced_cache::held_matches::<advanced_cache::PicoTimeReader>` | 142 |
| CACHE | `pico_time_range::bound` | 105 |
| CACHE | `advanced_cache::answer_from_ring::<advanced_cache::QueuedSamples, advanced_cache::PicoTime` | 49 |
| CACHE | `<advanced_cache::chunks::Chain>::next` | 48 |
| CACHE | `advanced_block::let_go_cache_answer` | 47 |
| CACHE | `advanced_cache::chunks::write_record::{closure#0}` | 40 |
| MACHINE | `as::host::step::<EH>` | 2,242 |
| MACHINE | `as::host::walk_machine::<EH>` | 2,125 |
| MACHINE | `as::host::walk_kept::<EH>` | 559 |
| MACHINE | `<wz_capi_port::column::OwnerTurn>::new::call::<as::host::in_turn<EH>>::retract::{closure#0` | 556 |
| MACHINE | `as::host::out_job::<EH>` | 273 |
| MACHINE | `<as::host::Afters>::push` | 178 |
| MACHINE | `<wz_capi_port::column::OwnerTurn>::new::call::<as::host::in_turn<EH>::{closure#0}>::{closu` | 173 |
| MACHINE | `<as::host::Afters>::pop` | 140 |
| MACHINE | `as::host::keep_for_turn::<EH>` | 125 |
| MACHINE | `as::host::keep_lent::<EH>` | 116 |
| MACHINE | `<as::host::Shared<EH>>::walk` | 58 |
| STORE | `<as::held::Held>::place` | 683 |
| STORE | `<as::walked::WalkedSample>::copy_whole` | 411 |
| STORE | `sample_head::write_head` | 363 |
| STORE | `<as::walked::WalkedSample>::view_over` | 345 |
| STORE | `sample_head::read_head` | 335 |
| STORE | `<as::held::HeldRuns>::sample` | 323 |
| STORE | `<as::walked::WalkedSample>::of_reply` | 272 |
| STORE | `<as::walked::WalkedSample>::of` | 223 |
| STORE | `<as::walked::WalkedSample>::flat` | 111 |
| STORE | `<as::held::Held>::runs` | 110 |
| STORE | `<as::walked::WalkedSample>::keyexpr_in` | 105 |
| STORE | `<as::walked::WalkedSample>::timestamp_hint` | 59 |
| STORE | `<as::held::Held>::key_at` | 47 |
| OTHER | `advanced_ke::write_chunks` | 322 |
| OTHER | `<as::state::State>::parts` | 162 |

## 4. The structure, in steps

The target is closed by structure, not by estimate: after the steps, **each job of section 2 is
at most zenoh-pico's bytes for that job**, so the cell is at most zenoh-pico's by construction.
Each step owns the jobs it rewrites and lands as it is ready, its measured deltas in its register
row; the replacement is judged when all have landed (section 5).

| job | zenoh-pico | wz today | owner step | target |
|---|---:|---:|---|---:|
| MACHINE | 0 | 6,636 | ADV-2 | 0 |
| SAMPLE | 3,337 | 3,971 | ADV-2 | 3,337 |
| MISS | 887 | 1,497 | ADV-2 | 887 |
| CACHE and STORE | 2,500 + 4,281 of 4.5 | 8,694 | ADV-1 | 6,781 |
| PUB | 5,048 | 7,064 | ADV-3, OL-8h | 5,048 |
| DECLARE | 4,539 | 4,888 | WS-4 | 4,539 |
| UNDECLARE | 1,171 | 1,569 | WS-4 | 1,171 |
| DETECT | 2,084 | 2,355 | WS-4 | 2,084 |
| RECOVERY and HEARTBEAT | 4,861 | 2,526 | none | 2,526 |

The order is ADV-2, ADV-1, WS-4 (after L3-1's owner rows), ADV-3: the copies of a sample that
ADV-1 would have merged are mostly the ones ADV-2 deletes with the machine.

### 4.1 Step ADV-2: no machine; the state is let go at every call out

zenoh-pico has no machine. Each of its six registered callbacks takes the state's mutex
(`_ze_advanced_subscriber_state_lock_mutex_if_not_cancelled`, L38-49), works on the state, and
calls out from there: the program's callback (`callback(sample, ctx)` in
`__unsafe_ze_advanced_subscriber_deliver_and_flush`, L424-444) and the miss listeners
(`__unsafe_ze_advanced_subscriber_trigger_miss_handler_callbacks`, L409-421) under the mutex, a
query with the mutex let go (L1182-1203). In the single-thread build the image measures, the
mutex is no lock (L38-55): a call the program makes from inside its callback walks the same
state at once, nested.

wz's machine exists to keep such a nested call off a state a walk holds: it copies the nested
entry into a record (`keep_reentered`, `keep_lent`, `keep_for_turn`), queues it with the
walk's gets (`Afters`) and walks it after (`walk_reentered`, `walk_kept`, `step`). ADV-2
removes the reason: no reference to the state lives across a call out. A handler borrows the
state, decides one thing, lets it go, calls out, and borrows it again, finding its source again
by its key. A nested call then walks the state at once, as zenoh-pico's does, and nothing is
kept for later. The order of one source's samples holds: the state counts a sample delivered
before the call that hands it out, so a nested sample of the same source after it is handed in
order and one before it is a duplicate.

**Deletes.** `step`, the reentry half of `walk_machine`, `Walk`, `After`, `Reentered`,
`KeptAs`, `Afters` (`push`, `pop`), `keep_reentered`, `keep_lent`, `keep_for_turn`,
`walk_reentered`, `walk_kept` and its `KEPT_VIEW_BYTES` frame, `ask_kept`'s kept key
(`AskOn::Key`, `Kept::of_word`, `State::keep_key`), `out_ask`, `State::walk` and its
`walking` flag, `Held::keep` and `WalkedSample::keyexpr_in`. `WalkedSample::copy_whole` stays:
it is the one reader of a walked sample in one slice, under the delivery's view, the hold-back's
placing and zenoh-pico's door's hand of a kept sample, none of them the machine's.

**What stays, and its zenoh-pico lines.**

| wz body after ADV-2 | zenoh-pico | lines |
|---|---|---|
| the column's walk, an entry to its handler (`walk_machine`, its match alone) | the six callbacks' heads, `lock_mutex_if_not_cancelled` | 38-49 |
| `State::admit` on a live sample, an ask after it | `_ze_advanced_subscriber_subscriber_callback` | 1134-1205 |
| `walk_reply`: `WalkedSample::of_reply`, then `State::admit` | `_ze_advanced_subscriber_query_reply_handler` | 749-788 |
| `Finish::run` (a get's end) | `_ze_advanced_subscriber_query_drop_handler` and the three drop handlers | 796-883 |
| `walk_heartbeat` | `_ze_advanced_subscriber_heartbeat_callback` | 1509-1641 |
| `walk_late_publisher` | `_ze_advanced_subscriber_liveliness_callback` | 1333-1499 |
| `State::periodic_next`, `periodic_request`, `source_job` | `_ze_advanced_subscriber_periodic_query_handler` | 1000-1068 |
| `State::next_out` over `next_of`, each record handed by `hand_drain` with the state let go | `deliver_and_flush`, `flush_sequenced_source`, `flush_timestamped_source` | 424-505 |
| `out_sample` | `callback(sample, ctx)` | 428, 437 |
| `out_miss` | `trigger_miss_handler_callbacks` | 409-421 |
| `out_job` | `__unsafe_ze_advanced_subscriber_spawn_periodic_query` | 1076-1132 |
| an ask with the state let go (`ask`, `issue_get`) | unlock, query, lock again on a failure | 1182-1203 |
| the owner's turn on the listeners (`OwnerTurn` closures) | the mutex around the listeners' map | 62-84, 1864-1898 |
| `count_losses` | none: `zext_advanced_subscriber_get_losses` is a wz door zenoh-pico lacks | |

Each of these is counted in its zenoh-pico job (SAMPLE, RECOVERY, HEARTBEAT, DETECT, MISS), so
no body of the MACHINE job is left.

**Behaviour.** An entry walked from inside one of the program's callbacks is handled at once,
nested, where before it was handled after the callback returned. The tests of
`advanced_subscriber::host` that assert the later turn are rewritten to assert the nested one and
the order of each source's samples; a nested drop of the subscriber stays the engine's (the
column is gone, the walk under way ends at its next borrow).

### 4.2 Step ADV-1: one kept sample, one reader

**Deletes.** The record's second forms: the cache's `Held`, the answer's own sample, which
`QueuedSamples::for_each_held` laid field by field from a record (the heap's `HeapRecord::held`
lays its one-slice view as the walked sample now); and `HeldRuns` and `Held::runs`, the
hold-back's wrapper of the same record. `held_matches` stays, the answer's one filter, reading
the walked sample.

**Replaces with.** A kept record is read by one reader, `read_record`, and laid as a sample by
one body, `RecordRuns::sample`, into the one form a sample over its parts has, `WalkedSample`:
the hand-over to the program and the cache's answer both take it. zenoh-pico keeps one form,
`_z_sample_t`, in its ring and in its sorted map, and reads both with the same accessors.
`WalkedSample` moves out of the subscriber to the crate's root, beside the cache, so a build
with a cache and no subscriber has it.

**What it does not take.** `WalkedSample::flat`, `view_over` and `copy_whole` stay: wz's C
sample (`pubsub::marshal_sample`) reads each part in one slice, so a record across several
chunks is copied whole for the call. zenoh-pico's `z_bytes` holds fragments, and is opaque, so
wz's C sample bytes taking fragments is a replacement of the ABI's inside, not of its promise:
step ADV-B, the consumer of the byte chain (`docs/size/steps/t-bytes.md` 5.5) after TB-2b, its
lent chain, takes `flat` and `copy_whole` out of the C library and reads the parts over
`view_over`; the copy stays the default policy's, through the chain's one copy body.

### 4.3 Step WS-4: the advanced subscriber a row, its parts rows it owns

As `docs/size/win-design/win-sessions.md` 4.4 (branch `ws-adv-decl`, on L3-1's `l3-decl-a`;
it lands after L3-1, coordinator 2026-12-17): `declare_subscriber_state`'s place half,
`AdvSubState::keyexpr`, `Rows::retract`, `let_go_part`'s walk and `detect_publishers_on`'s own
entry go. It owns DECLARE, UNDECLARE and DETECT.

### 4.4 Step ADV-3: the advanced put is the plain put with its cache handed in

**Deletes.** `ze_advanced_publisher_put`'s and `ze_advanced_publisher_delete`'s own bodies
(493 and 75 B in section 2's reading: each read its options, took its payload, resolved the
publisher and called the block), and `Block::publish` as a body of its own beside them.

**Replaces with.** zenoh-pico's: `ze_advanced_publisher_put` is `_z_publisher_put_impl(...,
pub->_cache)` (`src/api/advanced_publisher.c` @ `ze_advanced_publisher_put`). Both doors are
the plain write's one body (`pubsub::write_family`) with a source of their own
(`WriteSource::Advanced`) and a row of the options they read (`ADVANCED_PUT_SEND`,
`ADVANCED_DELETE_SEND`): the moved payload, encoding and attachment are read and spent there, as
every plain write's are, and its last arm hands them to one out-of-line send
(`advanced_block::send_on_advanced`), which resolves the publisher and runs the one put body
(`publish_sample`) with the block's cache and stamps. A lent payload is read where it lies: the
door no longer copies it, as the cache copies what it keeps.

**What stays, and whose it is.** `stamp_and_send` and the closures `publish_sample` takes are
`OL-8h`'s (owner `preset-api-b`), which this step meets and does not take. `time_head` stays: it
is the cache's reader of a query's `_time` over the C library's `strtod`, as zenoh-pico's cache
reads it, a CACHE body that section 2's reading listed under PUB by its file. So PUB reaches its
target with `OL-8h` (section 4's table), not with this step alone.

### 4.5 The bodies zenoh-pico counts outside the cell, paired

zenoh-pico reaches these bodies only from its advanced entities and counts them outside the
doors cell (explain report of 2026-12-17). The coordinator paired them with the cell on
2026-12-17: one mechanism is one family on both sides, so they count on zenoh-pico's side here.
Every caller at the pin (`grep -rlw <name> src include`, the body's own file and header left
out):

| zenoh-pico body | bytes, area | its callers |
|---|---|---|
| `src/utils/time_range.c` (`_z_time_range_from_str`, `_to_str`, `_contains_at_time`, `_parse_duration`, `_parse_time_bound`, `_resolve_offset`) | 1,988, language | `src/collections/advanced_cache.c`, `src/api/advanced_subscriber.c` |
| `src/collections/sortedmap.c` | 948, language | through the typed sample maps of `include/zenoh-pico/api/advanced_subscriber.h`, used by `src/api/advanced_subscriber.c` alone |
| the sample maps' element frees | 190, language, sessions and codec | the same typed maps |
| `_z_query_params_next` (`src/utils/query_params.c`) | 186, language | `src/collections/advanced_cache.c` |
| `_z_splitstr_next`, `_z_splitstr_split_once` | 143, language | `src/collections/advanced_cache.c`, `src/utils/query_params.c`; `split_once` from `src/utils/string.c` alone |
| `_z_splitstr_nextback` | 109, language | `src/api/advanced_subscriber.c` |
| `_z_str_se_atoui`, `_z_splitstr_is_empty` | 96, language | `src/collections/advanced_cache.c` |
| the share of `_ze_advanced_subscriber_populate_query_params` its inlined string helpers put in the language area | 621, language | the function itself |
| total | 4,281 | |

They are the counterparts of wz's `pico_time_range`, its hold-back's chains and its selector
reading, which wz counts in the cell. Paired, the cell's target is **28,491 B** and the CACHE and
STORE target **6,781 B**. Moving them into the advanced family's zenoh-pico patterns is the size
ledger's family map, handed to the lane that owns that map.

## 5. When the replacement is judged

When ADV-2, ADV-1, WS-4 and ADV-3 have landed: every job at most its target of section 4, so the
cell at most 28,491 B in pico-api-coop-nostd with the pairs of 4.5; no old body
beside its new one; the client and peer images at 0; no RAM added.

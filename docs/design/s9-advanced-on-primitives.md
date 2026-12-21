# S9: the advanced bytes of the twin, by part, against zenoh-pico's

Status: design, 2026-12-04, on `ebab13ef90`. Row S9 of the 12-02 whole-image breakdown (the
largest gap of the twin, `pico-api-coop-nostd`, outside the areas other lanes hold at this date:
the ledger's advanced job, wz 43,775 against zenoh-pico 29,361 by owner lines). It reads where the
advanced bytes lie body by body, after U4 (`u456-advanced-group-kinds.md` section 1) landed, and
names the steps left. S9-1 (D-S9-1, with `PeriodicJobs` and `NumberOrder`) is built; S9-2 to S9-5
are open.

## 0. Reading

The explain report of the twin at `556f86d798` (2026-12-04,
`.claude/worktrees/size-main-1202/crates/target/size-ledger/explain-pico-api-coop-nostd.json`),
zenoh-pico at its pin `6a881c21dad1`. A wz figure is a whole body, summed over every area its line
tables split it into, with the lines of every owner inlined into it; "lines of X" is the part of a
body the report gives owner X. The client (`pico-client-coop-nostd`) links no advanced body, so
every step below is expected to leave it unchanged.

- wz: the bodies of `wz_ext_pubsub`, `wz_capi_pico::advanced` and `advanced_block`, and the
  `ze_*advanced*` and sample-miss doors: **63,856 B** in 138 bodies.
- zenoh-pico: the `ze_*` and `_ze_*` advanced bodies and those of `advanced_cache.c`,
  `lru_cache.c`, `time_range.c` and the sequence numbers, less serialization and the admin
  space: **34,138 B**. Its per-source sorted maps are the shared collection code, counted in
  language, not here; its `snprintf` is the C library's, outside the count.

The gap by body, **+29,718**, is twice the job's by owner (+14,414): half of it is lines of other
owners (the session core's text writers, the ring, the sources table) inlined into advanced bodies.

## 1. By part

| part | wz | zenoh-pico | gap | wz's largest bodies | zenoh-pico's |
|---|---:|---:|---:|---|---|
| the subscriber's machine | 19,452 | 5,332 | +14,120 | `walk_machine` 4,801, `hand_machine` 4,304, `State::admit` 2,144, `Outlet::{hold, drain, hand_on, deliver}` 3,031, `Stage::{miss, ask, held}` 1,531, `hold_sequenced` 911 | `__unsafe_ze_advanced_subscriber_handle_sample` 2,769 (`sub.c` 509), the liveliness callback 1,179 (1333), the heartbeat callback 828 (1509), the subscriber callback 556 (1134) |
| the subscriber's declaration | 12,581 | 9,475 | +3,106 | `declare_subscriber_state` 6,403, the drop of `Rows` 1,346, `detect_publishers_on` 1,093 | `ze_declare_advanced_subscriber` 3,297 (`sub.c` 1681), the sequenced state's init 554 |
| the publisher's declaration | 8,086 | 4,596 | +3,490 | `declare_advanced_in` 4,251, `declare_advanced_publisher` 939, `Block::retract` 753 | `ze_declare_advanced_publisher` 2,657 (`pub.c` 221) |
| the publisher's put and keep | 7,861 | 2,945 | +4,916 | `Block::publish` 2,833, `RecordRing::keep_at` 1,592, `KeepIn::keep` 721 | `ze_advanced_publisher_put` 507 (`pub.c` 394), `_z_lru_cache_insert` 1,053, the beacon 519 (`pub.c` 169) |
| the subscriber's gets | 7,686 | 5,885 | +1,801 | `GetParameters::history` 3,605, `Finish::run` 1,866, `ask` 1,322, `seconds_text` 325 | `_ze_advanced_subscriber_populate_query_params` 1,201 (`sub.c` 307), the drop handlers 1,924 (796-855), the periodic handler 783 (1000), `run_query` 737 (895) |
| the cache's answer | 6,351 | 5,267 | +1,084 | `answer_cache` 1,676, `held_in` 831, the ring's answer 849, the time range 935 | `_ze_advanced_cache_query_handler` 1,617 (`advanced_cache.c` 122), `_ze_advanced_cache_new` 878, the time range 1,528 |
| the `@adv` key read back | 1,839 | 638 | +1,201 | `parse_heartbeat_source` 1,520, `c_strtoul_u32` 319 | `_ze_advanced_subscriber_parse_liveliness_keyexpr` 638 (`sub.c` 1266) |
| **sum** | **63,856** | **34,138** | **+29,718** | | |

`sub.c` is `vendor/zenoh-pico/src/api/advanced_subscriber.c` @
`static bool _ze_advanced_subscriber_parse_liveliness_keyexpr(` and its neighbours, and `pub.c`
is `advanced_publisher.c` beside it, at the pin, by line.

## 2. Where each gap comes from

- **The machine (+14,120).** zenoh-pico calls the program's callback from inside its handler,
  under the subscriber's mutex (`sub.c` 424-442), and holds a source's samples in that source's
  sorted map. wz walks the machine under the engine's lock and hands on what it kept after the
  lock is let go (advanced-as-kind 10.8, S5): the walk stages each out (`Stage`, `KeptOut`), the
  hand-out reads it back (`hand_machine`, `hand_out_one`), and a held sample lies in the ring
  span, found by its source's chain (U4-9). That is the structure ruled, and its two bodies are
  one each. What they carry past it:
  - `walk_machine`: lines of `state` 1,840, of the sources table 1,373, of `host` 1,132.
  - `hand_machine`: lines of `host` 1,914, of `plans` 926 (the recovery get's parameters
    written in line), of `state` 795, of the ring 352.
  - `State::admit`: lines of `state` 1,397 and of the sources table 566.
- **Both upstreams' rules in one image.** `AdvancedContract` is data the door hands
  (u456 1.4), and the pico door hands `ZenohPico` alone, but every body that reads it keeps both
  arms. In the twin the zenoh arms are dead and linked:
  - the zenoh reader of the `@adv` key in `parse_heartbeat_source` (lines of
    `credential_identity` 449 and `ascii_split` 301 of its 1,520; zenoh-pico's reader is 638);
  - zenoh's age text, `seconds_text` 325, and zenoh's arms of `GetParameters::history`;
  - zenoh's zid text (`write_zenoh_hex`) beside the 32-digit one in every key written;
  - zenoh's beacon payload, its job restart at the history's end and its beacon rules in `State`
    (`state.rs` @ `AdvancedContract::Zenoh =>`).
  In the Rust and zenoh-c images the zenoh-pico arms are as dead: its age text alone is 1,612 B
  of lines of `pico_time_range` in `GetParameters::history`.
- **The gets (+1,801).** `GetParameters::history` is 3,605 against zenoh-pico's 1,201: lines of
  `plans` 1,714 (both contracts' texts), of `pico_time_range` 1,612 (`%.17f` written exactly in
  integers, where zenoh-pico calls `snprintf`). `Finish::run` is lines of `state` 1,641: the
  ends of the history get and of a source's get, written in line.
- **The publisher (+8,406 with its declaration).** `declare_advanced_in` holds 2,186 B of lines
  of `advanced_block` (`Block::begin`, `declare_rest`); `Block::publish` holds lines of
  `advanced_publisher` 811, of the ring 479, of the block 442, of the lent cache 248.
  `RecordRing::keep_at` (1,592) is the one writer of the cache and the hold-back (U4-1) against
  zenoh-pico's LRU insert (1,053).
- **The declaration (+3,106).** `declare_subscriber_state` holds lines of `host` 2,411 (the
  entities' sequence, U4-3 and U4-7), of `wz_capi_pico::advanced` 1,519, of `state` 973.

## 3. Decision

**D-S9-1** (ruled 2026-12-04, as below). An image links the rules of the contracts its doors hand, no more. `wz-ext-pubsub`
gains two features, `contract-zenoh` and `contract-zenoh-pico`, each turned on by the door that
hands that contract (`wz-capi-pico` the second; `wz-capi-c` and `wz-runtime-tokio` the first).
Each body still reads the contract the door handed, through one call that answers the only
contract linked when one alone is, so the other's arms fold away; with both or neither on, the
value is read as now. The door's seam is unchanged: the contract is still data the door hands,
and no behaviour is a feature. It differs from u456 1.4's sentence "not as a feature of
`wz-ext-pubsub`" only in that a feature prunes what no door of the image can hand. The same rule
would later reach `PeriodicJobs` and `NumberOrder`, keyed to the door's capability.
Expected: twin -1,500 to -2,500 (the zenoh arms of section 2); the Rust and zenoh-c images lose
zenoh-pico's arms, `pico_time_range`'s age text among them.

The ruling's terms: the behaviour stays data, and a feature removes only an arm no door of the image
can reach, so a workspace build that unifies both features reads each value as before. In a build
of one contract a value of the other is unreachable, refused by a debug build
(`AdvancedContract::linked`). Each contract's arm that reads or writes text of its own is a body of
its own (`parse_zenoh_adv_key` and `seconds_text`; `parse_pico_adv_key` and `age_seconds_text`),
so `capability_cost_gate.py` reads by name that the twin links none of zenoh's and the zenoh-c
default none of zenoh-pico's. `PeriodicJobs` and `NumberOrder` follow, one step each.

`PeriodicJobs` (S9-1b) takes the same terms: `periodic-jobs-at-declare` and
`periodic-jobs-per-source`, read through `PeriodicJobs::linked`. Each door's `advanced` turns on
one job for each source, and its `advanced-periodic-at-declare` the declaration's one job beside it,
so the twin, which leaves that capability off, links no declaration's job
(`advanced_subscriber::host::periodic_job`, a forbid row of the twin and a require row of the
zenoh-c default) and no walk of the state's over every source for it; the Rust host links both.

`NumberOrder` (S9-1c) the same: `number-after-time` and `number-before-time`, read through
`NumberOrder::linked` in the one put body. The pico door's `advanced` turns on the number before the
time and its `advanced-number-after-time` the order after it; the zenoh-c door and the Rust host
hand the order after it alone. The arm each order removes is a few instructions in the put body,
with no body of its own for a cost row to read by name, so the size lane alone judges this step.

## 4. Steps

Each step is one commit, kept only when the twin's `.text` falls and the client's does not rise.

| step | change | bodies (B) | twin (est.) | waits on | tests |
|---|---|---|---:|---|---|
| **S9-1** | D-S9-1 | `parse_heartbeat_source` 1,520, `GetParameters::history` 3,605, `seconds_text` 325, the zid writers, `State`'s contract arms | -1,500 to -2,500 | D-S9-1 | a build of one contract reads every value as that contract (red if a pico-only build reads a zenoh key with zenoh's reader); the crate's own tests of both contracts unchanged with both features off |
| **S9-2** | one out-of-line writer of a get's parameters for both kinds of get, called by the hand-out and the history ask: the recovery's `_sn` range is no longer written in line in `hand_machine` | `hand_machine`'s lines of `plans` 926, `GetParameters::history` | -400 to -800 | S9-1 | `a_gap_asks_the_cache_and_the_get_ends_with_the_last_leg`, `a_zenoh_pico_get_writes_anyke_first_and_the_age_as_printf_does` |
| **S9-3** | the sources table's walks read in `walk_machine`: which of `entry`, `iter_mut`, `retain` and `tagged_mut` each arm keeps in line, and whether an arm off a sample's path (the beacon, the late publisher, the period, the sweep) can share one out-of-line body, as `find` already is | lines of the sources table in `walk_machine` 1,373, `admit` 566 | to be read | nothing | `two_sources_interleaved_in_the_ring_are_handed_each_in_its_order`, the sources table's own |
| **S9-4** | the publisher's declaration read against `pub.c` 221-353 body by body: `Block::begin` and `declare_rest` | `declare_advanced_in` 4,251 | to be read | nothing | `a_base_whose_adv_key_is_refused_is_refused_before_anything_is_declared`, `a_beacon_that_runs_after_its_publisher_went_sends_nothing_and_ends` |
| **S9-5** | the put read against `pub.c` 394 and `_ze_advanced_cache_add` (`advanced_cache.c` 318) | `Block::publish` 2,833, `KeepIn::keep` 721 | to be read | nothing | `a_puts_kept_record_carries_the_stamps_the_wire_carried` |

S9-1 and S9-2 sum to -1,900 to -3,300 against the machine's and the gets' +15,921; the rest of that
gap is the staged hand-out and the ring's hold-back, which are rulings, not debts. `Finish::run`
(1,866) is no step: the ends of the gets are written in line in it alone, so taking them out of line
moves bytes and removes none. The
declaration's `Rows` drop and the retraction it runs are D3's at this date and not a step here;
`wz_capi_port::ext_listeners` is D6's.

## 5. What this note does not claim

No figure here was measured after a change. The estimates are the bodies' lines that a step
removes from the image, less what the call it leaves costs; main's size lane reads each step at
its commit, and a step that does not lower the twin is dropped, as `u456` 1.3's and
`d8-rust-residue.md` 12.7's were.

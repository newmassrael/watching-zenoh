# The CPU a received sample costs, 2026-12-11

What a sample costs the receiving side of a throughput pair, walked layer by layer through the code
of main at `8573a471d6`, and read against the package's reference build. The figure is new on the
boards: `cpu_ns_per_msg_sub` is a held figure of every throughput cell (`perf_matrix.py` GATED,
`deploy/pico_perf_ceiling*.json`) from `f3f84fceee`, so a lead of the sending side no longer hides it
in the sum `cpu_ns_per_msg`.

## 1. The measurement

One run by hand on the measuring host, outside the matrix: TCP over loopback, peer to peer, no router,
scouting off, the subscriber listening, batching on with a batch of 65,535 on both sides, each process
pinned to one CPU, two threads a process (the main thread and the read, the callbacks on the read). The
wz side is the shared library of the package of the profile `host-peer-ext-admin` built from
`412db383c0`; the reference is the package's reference build. The figure is user and system CPU (GNU
time) over the samples received, warm-up included.

| | reference | wz | wz / reference |
|---|---:|---:|---:|
| subscriber, ns a sample, 8 B | 130 | 632 | 4.9 |
| subscriber, ns a sample, 64 B | 147 | 642 | 4.4 |
| user, ns a sample, 8 B | 129 | 576 | 4.5 |
| system, ns a sample, 8 B | 2 | 7 | |
| samples a read (8 B) | 4,648 | 4,119 | |
| wire bytes a sample | 14 | 14 | |
| voluntary switches a 1,000 samples | 0.34 | 0.30 | |
| callgrind Ir a sample, the read thread, warm-up excluded | 561 | 2,699 | 4.81 |

The reference waits with `epoll_wait` after `EAGAIN`, wz with `poll`. The samples a read, the
wakes, the system calls and the hand-offs are level or in wz's favour, so the whole gap is work in user
space on the read thread, and the instructions explain it: 96% of wz's 2,699 Ir are inside the library,
109 in libc (`memcpy` 73). At about 4,100 samples a read everything a read does once is under one
instruction a sample; the gap is in what the read does for each record.

## 2. The receive path, layer by layer

The profile turns on `concurrent-reads`, so its read runs the leader's form (`wz_leaders`,
`crates/wz-capi-coop/build.rs`).

| layer | where | runs |
|---|---|---|
| L0 read task | `wz-capi-coop/src/engine.rs:7161` `ReaderBody::run` -> `engine/direct.rs:6833` `read_on_task` -> `:6892` `lead_read` -> `:6957` `lead` | a wake |
| L1 link | `wz-runtime-coop/src/stream_link.rs:2435` `receive` (`read_room` `:2369`, `input_held` `:2340`) | a read |
| L2 batch | `wz-session-core/src/face_read/walk.rs:353` `walk_rx`; `drive.rs:2390` `frame_in_place`; `drive.rs:2583` `walk_records_in_place`; `driver_loop.rs:2327` `walk_lent_payload` | a batch, then a record |
| L3 a record | `engine/direct.rs:1627` `DirectSink::record` -> `:1033` `hand_record` -> `:1133` `on_record`; `:1713` `takes_another` and `:1768` `reads_on` asked after it | a record |
| L4 a sample | `engine/pinned.rs:59` `hand_lent_push_held` -> `registry.rs:2350` `lend_push` -> `pinned.rs:158` `hand_sample_held` -> `:553` `pin_and_call` -> `:569` `pin_walk` -> `:637` `call_pinned` -> `:772` `hand_subscriber` | a sample |
| L5 the call | `wz-capi-pico/src/pubsub.rs:947` `marshal_sample` -> the C callback | a subscriber |

zenoh-pico's counterpart: `_zp_unicast_read` -> `_z_unicast_process_messages`
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_process_messages(`) -> `_z_trigger_push` (`session/push.c:43`) ->
`_z_trigger_subscriptions_impl` (`session/subscription.c:266`): one lock, one lookup of the
subscribers by key, one call.

## 3. What the profile adds to each record and each sample

The sites in L2 to L4 of per-record and per-sample work that a feature the profile can bring in
compiles, and a build of zenoh-pico's preset does not (`sample-verdict` comes with `config-e2e`;
which of the others the profile's closure holds, and what each costs, the function tables of
section 4 say):

- L2, each record: the transport counters (`drive.rs:2741`, `transport-stats`) and the
  namespace's ingress (`drive.rs:2744`, `routing-namespace`), each called through `dyn`.
- L3, each record: the interceptors' admission (`direct.rs:1663`, `interceptors`), the group's notes
  (`direct.rs:1631`, `group`, which `session-groups` brings), the answers owed asked of every record
  (`direct.rs:1719`, `interest-answer`; `:1723`, `queryable`).
- L4, each sample: the node clock takes the sample's time (`pinned.rs:173`, `stamp-received`), the
  peer's link is looked up (`pinned.rs:192`, `link-peer`), the verdict of end-to-end protection is
  judged (`pinned.rs:654`, `sample-verdict`), the advanced subscriber's route is asked
  (`pinned.rs:778`, `advanced`).

## 4. Where the instructions go

Read on the measuring host with `scripts/pico-compare.sh subprofile 8` and `subprofile-calls`
(`9feeb6eb16`, `ccc6fcd9c1`), 20 messages a read, the reads and the waits under 0.05 a message, so
what a read does once is under 0.02 Ir a message and the gap is in each record:

| arm | callgrind Ir a message | against zenoh-pico's preset | against the reference (561) |
|---|---:|---:|---:|
| zenoh-pico, stock preset (P) | 2,593 | 1.00 | |
| wz, the library a release ships (W) | 2,084 | 0.80 | 3.7 |
| wz, the package of `host-peer-ext-admin` (W) | 2,593 | 1.00 | 4.6 |

`perf stat` counts 2,583 and 2,594 instructions a message for the two package-arm runs. The profile
adds 509 Ir a message to the shipped core; the core alone is 3.7 times the reference build.

The shipped arm, inclusive Ir a message:

| function | Ir | of it |
|---|---:|---|
| `hand_lent_push_held` (`engine/pinned.rs:59`) | 990 | `pin_and_call` 594: `pin_walk` 262, `call_pinned` 196 |
| `read_push` (`network_message/push_read.rs:84`) | 799 | the extension chain about 500, `MsgPutView::read_with` 183 |
| `DirectSink::record`, its own | 72 | |
| `CoreGuard::drop` | 29 | |

The calls a message on the package arm (`subprofile-calls`): `read_vle` 3, a lookup of the face
table 3, `SpanCols::place` 3 and `SpanCols::next` 2, `memcpy` 3, `pthread_self` 2.1, the raw
lock taken and let go 1.2, `CoreGuard::drop` 1.2, and once each `KeyFacts::of`, `resolve_rows`,
the key's `BoundedString` cleared, written and read, the entering and the leaving of a delivery and
one extension entry (the QoS one). What the package arm pays and the shipped one does not, of their
own Ir: `hand_lent_push_held` 211 against 92, `SpanCols` 104 against `next_row` 61,
`CoreGuard` 53 against 29.

Two causes are structural:

- **The key is resolved and matched again for every sample.** A peer that declared its key sends
  every message on it by the same id, but each sample builds its key text (`BoundedString`), reads
  its facts (`KeyFacts::of`, `session_tables.rs:9110`), puts it to the key gate and walks every
  row of the one table of entities (`SessionTables::pin`, `session_tables.rs:7792`, over
  `next_entity`, `:8020`), matching each subscriber's pattern (`fan_reaches`, `:8905`). The
  side's memory of what a key reached (`match_set.rs:226`, four entries checked against
  `subscriber_epoch`) serves only the dispatch path (`pubsub/in_place.rs:705`), not the pinned
  hand the engine takes (`registry.rs:2350` -> `pinned.rs:210`). The reference build makes the
  route when the key is declared and keeps no receive cache: zenoh-pico's own
  (`Z_FEATURE_RX_CACHE`, `vendor/zenoh-pico/src/session/subscription.c` @ `cache_entry = _z_subscription_lru_cache_get(&zn->_subscription_cache, out);`) is linked into it and
  never called.
- **The extension chain is walked as a general chain** (`ext_admit.rs:937` `ChainAdmission`, through
  `sce_forge_runtime::chain::walk_chain_with`) for a record whose one extension is the QoS one.

The first was replaced twice and closed (section 6); the second follows on its own branch.

## 5. How to read it again

```sh
PICO_CMP_PACKAGE_PROFILE=host-peer-ext-admin PICO_CMP_BATCH=1 PICO_CMP_SUBPROF_BASE=200000 \
  PICO_CMP_SUBPROF_CALLGRIND_RATE=20000 scripts/pico-compare.sh subprofile 8 1200000 200000
PICO_CMP_BATCH=1 PICO_CMP_SUBPROF_BASE=200000 PICO_CMP_SUBPROF_CALLGRIND_RATE=20000 \
  scripts/pico-compare.sh subprofile 8 1200000 200000
```

The first reads the package of the profile as arm W, the second the library a release ships; the
difference of the two is what the profile adds, the second against zenoh-pico what the core costs.

## 6. Two routes built, measured and closed

The replacement of section 4's first cause was built twice and closed on 2026-12-12: a route saves
about 67 Ir a received message, and in every form tried it grows each image the size verdict
judges, so it does not land (the bar: no image grows against its base). The receive cell stays a
tie, and its next step reads the cost of the walk itself rather than adding a second hand beside it.

### 6.1 What each design was

- **A: a route made when a key is declared** (branch `rxroute-1212`, tip `51a804a6ae`). Each id a
  peer declared kept beside its key text two sets of one bit a place of the one table of entities
  (the rows its key reaches and those `key/**` reaches), made by one walk when the key was
  declared, and each declaration row of the session one more. A local row written or retired marked
  its place, and the core set or cleared that place in every route the engine's faces lent it
  (`reroute_moved`). The side's memory of what a key reached (`match_set.rs`, `PeerMatches`)
  went, both hands reading the route.
- **B: a route kept as a cache in the key arena** (branch `rxrows-1212`, tip `b56660c492`). The
  route of a key a peer declared lay in the room of the key arena no key used, between its bump
  area and its end, made by one walk on the first message that asked for it. A key that wanted the
  room took it first, so the arena took and refused the keys it took and refused with no route
  (held by a test, the arena full included). A subscriber's row written or retired forgot every
  route; a policy that keeps keys as text (the heap form, which keeps `PeerMatches`) or makes
  them on use kept none and walked. No `.data` or `.bss` grew.

Both asked the key gate and each row's links on the message, and both walked as before for a key
with a suffix, a literal key, a key of the session's own space, a pin resumed in a later hold and
the read that hands a Push with nothing of the session held (`wz_pushes_apart`).

### 6.2 What a route saves

Design A against its base `ccc6fcd9c1` on the measuring host, `scripts/pico-compare.sh
subprofile 8` over TCP: the net Ir a received message falls from 4,050.1 to 3,983.4 (-66.7,
-1.6 %), wz against zenoh-pico (4,042.4) from 1.00 to 0.99, and `KeyFacts::of` from 1.000 calls a
message to none. Design B hands a sample by the same routed pin and was not measured on its own.

### 6.3 What a route costs

The size verdict of each tip against `ccc6fcd9c1`, in bytes (nostd is `pico-client-coop-nostd`,
api `pico-api-coop-nostd`, pdef `pico-default`):

| design | tip | nostd | api | pdef |
|---|---|---:|---:|---:|
| A | `51a804a6ae` | +4,310 | +5,123 | +4,783 |
| B, its first form | `edb5650fad` | +2,477 | +2,893 | +607 |
| B | `b56660c492` | +1,901 | +2,134 | +186 |

Two changes took B from its first form to its last, measured together: a row written or retired
forgets the routes rather than setting its place in each, and a policy that keeps no route carries
none of a route's code (`KeyMaker::KEEPS_ROUTES`). nostd fell by 576 B (`write_listener` 411 to
71, `undeclare_row` 129 to 61, `KeyStore::release` 210 to 129, `keep_route` 240 to 164) and
pdef by 421 B.

Design A's nostd bodies, of the 4,310: `SessionTables::remake` 1,700 and `reroute_moved` 538 (a
route made again for each mark), `hand_lent_push_held` 731, `pin_walk` 293 and
`PinReach::reaches` 190 (the routed hand), the alias table of routes 238 and
`declare_keyexpr_on` 215 (the routes kept in the rows), `row_reaches` 152, `declare_row` 133,
and the rest under 100 each.

Design B's nostd bodies, of the 1,901, and why each stays:

| body | bytes | what it does, and what it does not replace |
|---|---:|---|
| `hand_lent_push_held` | 748 | reads the route, makes one where none is kept and sets up the routed fan; the walk stays beside it for every key the route does not serve (above) |
| `pin_walk` | 291 | the loop that visits the route's places alone, a second loop beside the walk's |
| `LentKeys::keep_route` | 164 | keeps a route in the arena's untouched room |
| `row_reaches` | 152 | now called from two places, the walk and the making of a route, so it stands out of line |
| `LentKeys::route` | 130 | finds the route kept for a key |
| `KeyStore::release` | 129 | forgets the routes when a key that has one is let go of |
| `KeySpace::block` | 96 | the routes give their room to a key that wants it |
| `write_listener` | 71 | a subscriber's row written forgets the routes |
| `undeclare_row` | 61 | a subscriber's row retired forgets the routes |
| `PinReach::reaches` | 31 | the routed arm of the reach |
| `admit_listener`, `lend_session` | 28 | the arena handed to the row's writer |

pdef's 186 is the lend's plumbing (the route handed through `lend_push`, the resolution's answer
with the key it found), which a policy with no route still compiles.

### 6.4 Why it closes

A route is a second hand beside the walk, not a replacement of it. The core of the nostd and api
images has no memory of what a key reached for a route to take the place of (`PeerMatches` lives
only in the heap form), and the walk stays for every key a route does not serve. The one way left
to remove code, handing every peer's message by a route made per message and dropping the walk's
arm for peer samples, takes out one arm of the reach (estimated 150 to 300 B, not measured) against
1,901 B. A tie at 1.00 bought with about 2 KB of each image is against the bar, so the lane closes.

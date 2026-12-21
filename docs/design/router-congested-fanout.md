# The router's fan-out under congestion

Status: in progress, 2026-12-11.

A held destination keeps the fan-out's bytes, not a message of its own. Lane of the AP superiority matrix's losing
cell `router/fanout/r1/16` (`docs/ap-superiority-matrix.md`). Each figure below is READ from a
committed table, COUNTED by a committed test whose run is named, or an ESTIMATE named as one.
No wall-clock figure of this tree has been taken; the steps below are judged by the instruments of
section 4, each against the base of its own step, and a step that does not move its figure is
reverted.

## 1. What is measured, and how old it is

| figure | value | where | tree |
|---|---|---|---|
| `router/fanout/r1/16/msgs_per_s` | 35.84 (bound) | `deploy/ap_superiority.json` | R1, 2026-11-22, before rows 1, 2 and 4 of `docs/router-fanout-cost.md` landed |
| `router/fanout/r1/16/cpu_ns_per_msg` | 21.324 (bound) | the same | the same |
| a blocking Put to 16 subscribers whose links have room | 1 allocation, 58 bytes a forward | `crates/wz-runtime-tokio/tests/router_hot_path_cost.rs` `BUDGET` | this base |
| the same Put when every subscriber's queue is full | 71 allocations, 7,882 bytes a forward (11 and 1,067 at one subscriber) | `crates/wz-runtime-tokio/tests/router_congested_fanout_cost.rs` `BUDGET`, run through `bx` on 2026-12-09 | this base |
| sending what was held, once the queues are read | 1 allocation a Put (the pass's list of destinations), and one encoding of the message for every destination | the same test; the encoding read from `drain_queue` | this base |
| holding the same Put after S1 | 4 allocations a forward at 1 and at 16 subscribers; 184 and 279 bytes | the same test, run through `bx` on 2026-12-09 | S1 |
| instructions a forward, every link has room (`router_hot_path_cost`) | 75,880 at the base; 76,101 after S1; 75,864 after S1c | `bx --command ap-fanout-callgrind`: callgrind at 0 and 400 forwards, the difference over 400, read function by function off the annotations it prints | base, S1, S1c |
| instructions a forward, every queue full (`router_congested_fanout_cost`) | 348,236 at the base; 217,972 after S1; 220,569 after S1c | the same | base, S1, S1c |

R1 is older than the three changes `docs/router-fanout-cost.md` section 5 records (the routing
thread writes no destination's socket; the carrier is encoded once; a Put's key is lent), so 35.8
is not a figure of this tree. The re-measurement (`ap_matrix.py run --cells 'router/fanout/r1/*'`,
`docs/design/ap-preset-losing-cells.md` section 4 M1 and M2) is with the coordinator and waits for a quiet
host. What this note can read now is the path a fan-out runs on in that cell, and its exact cost.

## 2. The path the cell runs on

`z_pub_thr` publishes with congestion control `Block` as fast as its link takes it, and the 16
`z_sub_thr` share four CPUs: the subscribers are slower than the router, so every destination's
outbound queue stays full. The router's egress (`crates/wz-router-core/src/router_forward/egress.rs`)
then runs, for each Put and each destination:

1. `credited_send_shared`: the destination already holds messages (`behind_held`), or its probe
   (`try_send_encoded_push_qos`) finds no room.
2. The carrier is made a message of the destination's own (`SharedCarrier::message`, then
   `LiteralPush::into_message`, a deep copy of the Put in a new box, then `name_keys`), and held
   whole (`Held { msg: NetworkMessage, .. }`) in the destination's queue under its lock, with the
   router's `holding` set locked beside it. This is the 4 allocations and 454 bytes each
   destination past the first adds.
3. Later, the router's pass (`drain_egress`, run on the loop when a destination's writer tells it
   of room) takes each held message and sends it with `try_send_network_message_qos`, which
   measures and encodes the message again for that destination.

So under congestion the fan-out pays, per destination, what row 2 of
`docs/router-fanout-cost.md` removed from the uncongested path: a copy, a box and an encoding.
And the encodings of all destinations are made on the one loop that runs the pass.

## 3. Upstream at the pin

The task that routes the Put pushes it into each destination's stage, a reference to the payload per
destination (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `payload: msg.payload.clone(),`),
under the destination's stage lock (`io/zenoh-transport/src/common/pipeline.rs` @
`let mut queue = zlock!(self.stage_in[idx]);`). A destination with no batch free makes that task
wait for one (`io/zenoh-transport/src/common/pipeline.rs` @
`if !deadline.wait(&self.s_ref)? {`): nothing is copied, queued or encoded twice; the message is
encoded once per destination, into its batch, when there is room.

## 4. The target, and the instruments

The target is AP-5 of `docs/design/ap-preset-losing-cells.md`, taken from the hold path inward:

- **A held destination holds the fan-out's bytes, not a message.** The carrier's encoding, made once
  for the fan-out, is kept in one counted buffer the first time a destination of the fan-out holds
  it; every destination that holds the Put holds a reference to that buffer and the head of its own
  key form (none for the literal form every client is sent). Nothing is copied or boxed per
  destination.
- **Releasing a held Put frames those bytes** through the same shared send the uncongested path uses
  (`try_send_encoded_push_qos`): the destination's session writes the head and the shared tail into
  its batch. No message is decoded, measured or encoded per destination. A message is made only
  where the shared send cannot carry the Put (a chain of fragments, a payload of shared memory), as
  the uncongested path makes one.
- **The budgets count what they counted**: a held Put costs its destination the entry and the
  payload, as a held message does, so the gates trip where they tripped.

Instruments, each run against the base of its step:

- `router_congested_fanout_cost` (exact, any host): the allocations of holding and of releasing.
- The same test's instruction difference (`WZ_CONGESTED_N=0` and `400`, under `perf stat` or
  `callgrind`), which counts the encodings the allocation figure does not see.
- `router/fanout/r1/{1,16}` and `router/thr/r1/8` of the AP matrix on a quiet host (M1, M2).

**What the fan-out cells need of the layout.** A fan-out cell reads the router only while its
subscribers have CPU to spare (`harness_bound` in `scripts/host-bench/ap_matrix.py`, since
2026-11-28): N subscribers each take the whole stream, so the server side does N times the work of
one subscriber while the router side does the fan-out once. The layout's rule of the cores each role
is given (`scripts/host-bench/cpu_layout.py`) gives the server side as many cores as the client
side whatever the cell, and on a host of eight CPUs, one core of two threads a side, every
repetition of `router/fanout/r1/16` and `/128` of both arms was skipped as bound by the
subscribers (M1 on 2026-12-09, `ap-fanout-m1`). The rule needs a fan-out shape: the server side's
cores in proportion to the subscribers the cell runs, the router's beside them, and a host without
that many refused for the cell rather than read. Until it has one, the fan-out cells are judged on a
host with enough cores chosen at the time (`bx --explain-choice`), not on one named here.

The 35.8 of section 1 was read on 2026-11-22, before `harness_bound` existed, so whether it read
the router or saturated subscribers is not known. One explanation the profile (M2, sorted by program)
can confirm or rule out: a router that frames each held Put alone gives every subscriber a read and a
frame for each message, which costs the subscribers more CPU a message than a router that batches,
and bounds the cell sooner on the same cores.

## 5. Steps

| step | change | judged by | expected |
|---|---|---|---|
| S1 | held bytes: `Held` carries either a message or a share of the fan-out's encoding; the carrier keeps the counted buffer; the pass sends a share as spliced bytes | `router_congested_fanout_cost`; the egress tests unchanged; then M1 | READ: holding a Put from 11 to 4 allocations at one subscriber and from 71 to 4 at sixteen, none per destination (6 bytes each, from 454); release encodes nothing per destination. M1 not yet read |
| S1a | the payload a held share is counted at is read when a face holds it, once for the fan-out, not for every Put (`RelayPush::payload_len`) | the instruction count where every link has room | READ: `RoutedPush::payload_len`, `RelayPush::of` and `encode`, 144 a forward that S1 had added, gone |
| S1b, S1c | the counted copy is kept with the credit under a number the fan-out is given on its first hold, not on the carrier: a field of the carrier that must be dropped moved its drop out of the routing function (36 to 88 a forward) | the same | READ: 75,864 a forward against the base's 75,880; the congested path pays a lock a held destination for it (217,972 to 220,569) |
| S2 | the room a destination's writer makes sends what that destination holds, without the loop's pass over every holding destination (`drain_egress` collects every holding face into a list on each notice) | the test's release figure (the list goes), the instruction count, M1 | ESTIMATE: one task hop fewer per release; measured before it is kept |
| S3 | a gated publishing face waits on the room of the destination it is gated on and is woken by that destination's writer (AP-5's second half) | M1 `router/fanout/r1/16`, the gate tests | ESTIMATE, by M2's profile; not begun before M2 reads the gate's share |

Each step is one commit with its test, and is reverted if its instrument does not move.

## 6. Not claimed

No step here is claimed to move `router/fanout/r1/16` by any amount until M1 reads it. The
allocation figures are this tree's on a build host; a toolchain that grows vectors otherwise moves
them, and is recorded as the hot path's are.

# Lane query-heap: the querier's get by stage, and the router's heap peak by site

Status: design and instrumentation, 2026-11-28, on main `b5a09705b1`. Nothing was built or run by
this lane: the stage figures of section 2 are the callgrind files two earlier
`scripts/pico-compare.sh opprofile` runs left on the measuring host, re-read with the rules of
`scripts/host-bench/op_stages.tsv` by a prototype of the reader this lane commits
(`scripts/host-bench/op_stages.py`, which was not run). Section 3 has no figure of wz's router heap
by site: no run has read it; it designs the read and the structure. Both cells are rows of the closure
table (`closure.md`, branch `closure-table-1128`) marked "no design"; this note is that design.

## 1. The two cells

| cell | reading | source | what this note adds |
|---|---|---|---|
| instructions per get, the querier | 19,146.1 against 11,909.7, **1.61** (net of the paced loop) | `win-budget/ir-send-query.md` 1, run of tree `cf6ca0963`, 2026-11-26 | the stage instrumentation (2.1), the stages (2.2), the read on two trees (2.3), the steps (2.5) |
| `router/heap/r1/1024/heap_peak_kib` | ceiling **3.52** (2026-11-22, stale) | `deploy/ap_superiority.json` | the read by allocation site (3.2), the structure (3.3), the steps (3.4) |

**The querier's 1.61 is stale twice.** A later opprofile run, on tree `b950b95bef` (an ancestor of
main, 2026-11-26 `host-20261126T062354`, the window harness), reads the querier's get at 11,233.6
against 12,060.0 net, **0.93**, and the queryable peer at 0.94 net; no document records that run.
Main has moved more than 1,700 commits past `b950b95bef` since (the get held as a row of the session's tables
among them), so neither figure is main's: step G0 re-reads it.

## 2. The querier's get

### 2.1 The instrumentation

`scripts/host-bench/op_stages.py read` reads the two callgrind files opprofile already writes for each
arm (`get-<arm>-200.callgrind`, `get-<arm>-1200.callgrind`) and their `.op` counts, and cuts the
op role's line into stages:

- every instruction callgrind counted is the exclusive cost of one function, so a run's exclusive costs
  add up to its total exactly (the reader refuses a file whose costs do not add up to its summary);
- a row of `op_stages.tsv` names a function's stage (op, arm, stage, shell pattern; the first row that
  matches wins); a shared body (`memcpy`, `malloc`, a lock, a PLT stub, a generic helper of either
  library) is `@caller`: its cost goes to its callers in proportion to what each call of it cost, read
  from the same file's call arcs, and on up while the caller is `@caller` too;
- a stage's figure is its sum in the larger run less the smaller, over the gets the larger did past the
  smaller, as the line is; so the stages of an arm add up to its line, and a function no row names is
  the stage `unclassified`, listed by name. Over 2 percent of the line unclassified, the read says
  NOT-READ and exits 1 (the rows to add are the names it lists).

`opprofile` calls it for every operation that has rows (`opprofile_stages`), writes
`stages-<op>.tsv` beside `per-op.tsv` and the table into `report.txt`. A stage is a reading aid,
not the verdict (`ir-send-query.md` D5): a refused or partial read changes no exit status. The
selftest (`op_stages.py --selftest`, a Layer C0 leg) holds the reader, the hand-up of shared costs,
the rules and the committed table.

**Rejected: callgrind toggles per stage** (`--collect-atstart=no --toggle-collect=<stage entry>`, one
run pair per stage). The shipped library is built with fat LTO, and callgrind keeps the code of one
symbol that came from several source files as several function nodes of one name, with a call between
them. A toggle on that name turns collection off and on again inside the stage, and the nodes'
inclusive costs overlap: on `b950b95bef` the four nodes named `wz_capi_pico::get::issue_get` have
inclusive costs of 3,414, 1,953, 969.6 and 208.8 instructions per get (6,545) under a `z_get` of
3,860. Exclusive costs are additive whatever the nodes are, need no run of their own, and every
opprofile run already holds them. **Rejected: inclusive costs of a stage's entry function** from
`callgrind_annotate --inclusive=yes`, for the same overlap, and because a body two stages call
(the frame writer, the clock) would be counted in both.

### 2.2 The stages

The same names on both arms, each one piece of the get's work. The rows of `op_stages.tsv` place each
function; the second column names the largest on each arm (`b950b95bef`).

| stage | what | wz | zenoh-pico |
|---|---|---|---|
| probe | the probe's loop, its wait for the final and its two callbacks; the same code on both arms, so it is the read's control | `op_get`, `on_reply_final` | the same |
| entry | the door: arguments, key, parameters, closure, the get's place | `get_inner`, `KeyText::kept` and its drop, `Lender::lend`, `GetMoved` | `z_get_with_parameters_substr`, `_z_strstr` |
| register | the pending get: its leg or list node, its request id, its deadline, its options | `issue_get`, `CoopEngine::hold_leg`, `QueryOptionsOf::query_parts` | `_z_query`, `_z_unsafe_register_pending_query` |
| request | the Request encoded, framed and written to the socket | `RequestWriter::encode`, `TxLease::append`, `write_n_msg`, `tx_slot_send` | `_z_send_n_msg`, `_z_wbuf_write_bytes`, `_z_request_encode` |
| wait | the read task's wait for the socket and its wake | `Core::idle_wait`, `poll_on`, `IdleWait::wait` | `_z_socket_wait_readable`, `select`, `_zp_unicast_read_task_fn` |
| executor | the executor's pass over its tasks and the round of deliveries | `CoopEngine::step_after`, `ExecutorState::run_among`, `poll_erased`, `RoundGate` | `_z_executor_spin`, `_z_executor_get_next_fut` |
| read | the batch read from the stream and walked to its records | `StreamDriver::recv_with`, `UnicastRx::dispatch_datagram`, `walk_records` | `_z_unicast_handle_frame`, `_z_unicast_process_messages` |
| decode | the Response and the ResponseFinal decoded | `read_response`, `SceCursor::read_vle_inner`, the views' `decode_into` | `_z_zint64_decode`, `_z_network_message_decode`, `_z_response_decode` |
| reply | the reply handed to its get, consolidated and given to the program's callback | `CoopEngine::deliver`'s closure, `ConsolidatingSink::on_reply`, `ReplyRegistry::deliver_lent`, `FaceDispatch::event`, `leg_callback::call`, the key walk | `_z_trigger_query_reply_partial_inner`, `_z_sample_move`, `_z_declared_keyexpr_move` |
| final | the replies let go, the leg or node ended, the program told | `release_entity<GetPlace>`, `Lender::give_back` | `_z_trigger_query_reply_final`, `_z_default_deleter`, `_z_sample_clear` |
| deadline | the earliest get deadline found again | `Dues::earliest`, `Dues::lower` | none (its lease and timeouts are a task's) |

### 2.3 The read on two trees

Instructions per get, the op role's line (not net of the paced loop: the loop's 155 to 165 is in
`probe`), wz and zenoh-pico from the same run each. Re-read by this lane from the runs' files.

| stage | `cf6ca0963` wz | pico | wz/pico | `b950b95bef` wz | pico | wz/pico |
|---|---:|---:|---:|---:|---:|---:|
| probe | 871 | 865 | 1.01 | 881 | 875 | 1.01 |
| entry | 2,398 | 296 | 8.11 | 786 | 296 | 2.66 |
| register | 1,647 | 1,117 | 1.47 | 1,174 | 1,117 | 1.05 |
| request | 2,310 | 2,271 | 1.02 | 1,814 | 2,271 | 0.80 |
| wait | 1,007 | 922 | 1.09 | 628 | 1,031 | 0.61 |
| executor | 2,626 | 253 | 10.37 | 1,015 | 285 | 3.56 |
| read | 1,662 | 1,405 | 1.18 | 719 | 1,415 | 0.51 |
| decode | 1,758 | 1,730 | 1.02 | 1,267 | 1,730 | 0.73 |
| reply | 4,154 | 1,430 | 2.90 | 2,742 | 1,431 | 1.92 |
| final | 355 | 1,771 | 0.20 | 255 | 1,771 | 0.14 |
| deadline | 336 | 0 | - | 118 | 0 | - |
| unclassified | 177 | 3 | | 0 | 4 | |
| **line** | **19,301** | **12,065** | **1.60** | **11,399** | **12,225** | **0.93** |

The probe stage agrees within 1 percent on both trees: the attribution gives each arm's loop, wait and
callbacks the same instructions, as it should. On `cf6ca0963` the entry stage was the canon check
and the outbound check of the get's key (`keyexpr::canon_key` 778, `outbound_keyexpr` 708), the
reply stage offered each Response to every registry (`dispatch_iteration_event` 888,
`dispatch_event_among` 370) and the executor was twice today's; those went between the two trees.

### 2.4 What wz still pays more for (`b950b95bef`)

| stage | wz past pico | its largest bodies on wz (instructions per get, with the shared bodies they called) |
|---|---:|---|
| reply | +1,311 | `deliver`'s closure 825, `ConsolidatingSink::on_reply` 397, `deliver_lent` 315, `FaceDispatch::event` 289, `leg_callback::call` 250, `dispatch_network_message_in` 166, the reply key against the get's key (`keyexpr_walk` 154, `keyexpr_chunk_intersects` 77, `relate` 26) |
| executor | +730 | `step_after` 386, `run_among` 199, `poll_erased` 143, the round's gate 98, `run_tasks_at` 30, `classify` 29, `hand_out` 28 |
| entry | +490 | `get_inner` 219, `KeyText::kept` 165 and its drop 90, `Lender::lend` 73, `GetMoved::take` 52 and `adopt` 51 |
| deadline | +118 | `Dues::earliest` 85, `Dues::lower` 25, `next_deadline_ms` 8 |
| register | +57 | `issue_get` 583, `hold_leg` 329, `query_parts` 84, `next_up_face` 65, the leg's open under the lock 59 |

wz pays less in request (-457), wait (-403), read (-696), decode (-463) and final (-1,516): no
allocation per get or per reply, no mutex pair per call, a frame read in place.

### 2.5 Steps

Each step names the stage it moves and is judged by that stage's row of `stages-get.tsv` and by the
line (D5). The targets are zenoh-pico's stage figure on `b950b95bef` at most; where
`ir-send-query.md` 4.2 already sets a lower target, it holds.

- **G0. Re-read on main.** `scripts/pico-compare.sh opprofile get` (the window harness; both arms),
  which now writes the stages. A row of `unclassified` over 2 percent names the functions a row of
  `op_stages.tsv` must place: the rows follow the code, in the same commit as the code that renames
  them. The closure table's row takes this reading in place of 1.61.
- **G1. Reply (Q-REPLY of `ir-send-query.md` 6).** The reply is found by the request id's slot
  index and, under consolidation `latest`, held in the get's reply slots and handed to the callback
  at the final, from where the read left it; with section 8 of `c-abi-architecture.md`, handed out
  where it is read: no pass through the round's delivery closure and no offer to the face's dispatch
  of every plane (`FaceDispatch::event`, `dispatch_network_message_in`). A reply whose key is the
  get's own text is admitted without the intersection walk. Target: at most 1,431 (pico); the
  document's 250 + 200 for the dispatch and the final.
- **G2. Executor (section 8 of `c-abi-architecture.md`, steps 2 to 5; 8.14 the quiet read).** The
  reply's batch is read and handed out by the face's read where the bytes lie; the executor's pass and
  the round's gate go from the reply's path. No new design: this read names their cost on the get,
  1,015 per get. Target: at most 285 (pico's executor spin).
- **G3. Entry (step 5 of `c-abi-architecture.md`, the thin façade).** The get's key and parameters
  are views lent for the call (no `KeyText::kept` copy and drop), the closure moved once into the
  get's row, the get's place the row's handle (no `Lender::lend` beside the row). Target: at most 296.
- **G4. Deadline (Q-DEADLINE).** The gets' deadlines in an index whose head is read in O(1); no walk
  per wait. Target: the document's 15.
- **G5. Register (Q-HOLD).** One hold of the session's lock for the whole registration, the request id
  the leg's slot index and generation; `issue_get`'s own 583 and `hold_leg`'s 329 are the bodies the
  read names. Target: at most 1,117; the document's 300.

Order: G0 first. G4 and G5 have no dependency; G1 needs section 8's step 5 for its last part; G2 is
section 8 itself; G3 goes with the façade step. Expected after G1 to G5 at their pico targets, on
`b950b95bef`'s other stages: about 8,690 against 12,225 (0.71, this table's arithmetic: the line
less 1,311 + 730 + 490 + 118 + 57), before the document's lower targets.

## 3. The router's heap peak

### 3.1 What the cell measures

`heap_peak.c`, preloaded into the router (`ap_matrix.py`, workload `heap`): the peak over the
router's whole life of the bytes it holds through the C allocator, as `malloc_usable_size` gives
them; not `mmap` it makes itself, not stacks. The router pair: wz's router (`wz-ap-demo` on the
stock configuration document) against `zenohd` at the pinned version, with upstream's `z_sub_thr`
and `z_pub_thr` as its two clients and 1,024-byte samples, so a difference is the router's. The
figure says how much, not where; no document reads where.

### 3.2 The read: `scripts/host-bench/heap_sites.py`

`heap_sites.py run --bin-dir <an ap_matrix run's bin directory> --run DIR` runs each arm's router
under valgrind's massif (`--peak-inaccuracy=0`, so the peak snapshot is the exact peak) twice, in
the cell's topology: alone for the phase's seconds (idle: what the open and the listener hold) and
under the stream (load). The peak snapshot is read as a tree of call stacks, and every byte of it is
given to one site, the first frame under the allocator that is not allocator plumbing (the global
allocator, `alloc`, `core`, `std`, `hashbrown`); the sites are summed by crate and by module (the
first two segments of a Rust path), and the load phase is read past the idle phase module by module.
A byte massif left below its threshold is a site named by the plumbing frame above it, so the sites
add up to the peak. The selftest (`heap_sites.py --selftest`, a Layer C0 leg) holds the reader and
the attribution.

Massif, as `win-budget/heap.md` 1 read the pico preset: the shim counts and cannot say where. Massif
slows the router, so a queue that fills under the real rate
may fill less or more under massif: the cell's figure stays the shim's, and the read says where that
kind of peak lies. Two readings judge how far massif moved it: each arm's massif peak against the
shim's figure of the same arm, and the idle phase, which no rate moves.

### 3.3 The structure that brings it down

The principles are `ap-architecture.md`'s (branch `ap-layers-1128`, `d1038fc4af`), A2, A3, A5, A6
and A7, over `c-abi-architecture.md` P3. What follows names, for each kind of heap a router holds,
where the target structure puts it; which kind holds wz's excess is the read's to say (H0), and no
part is estimated before it.

- **R1. A face's transport memory is one reservation at the face's open, sized from the
  configuration.** A router's faces come and go, so "reserved at open" is the face's accept, not the
  router's start: the transmit batches of each priority (queue size times the batch size the link
  negotiated), the receive slots and the reassembly chains, from `TransportRows` of step 6a of
  `c-abi-architecture.md`, lent from one region per face and given back whole at its close. Today
  the writer queue bounds each priority at upstream's queue size (`writer_queue.rs`,
  `DEFAULT_QUEUE_SIZE` 2) in units of `BATCH_BYTES` (65,535) until the session's shape replaces the
  unit with the link's batch size; the transmit pool (`link_tx_pool.rs`), the receive slots
  (`link_rx_pool.rs`), the framing read's destination (`frame_arena.rs`) and the reassembly staging
  (`zero_copy.rs`) are each a pool of their own. The target is one plan per face, read by H0 against
  upstream's pipeline per transport, with no spare beyond the configured counts.
- **R2. Nothing on the data path from the heap (A7).** A forwarded sample lies in the receive slot
  it was read into until the faces it goes to have copied it into their transmit batches; no owned
  message per hop, no per-sample job. The load phase past the idle phase is this part: its target is
  the transmit and receive reservations of R1 and nothing else.
- **R3. The routing tables as rows with versions that share what did not change** (A3, A5;
  `router-table-snapshots.md`). A writer that makes a new version holds the old and the new while
  readers finish; when a version is a whole copy, the peak counts the tables twice. Rows in the
  session's tables, a version a set of changed rows reclaimed by epoch, hold one copy and the
  changed rows.
- **R4. The runtime's own heap is the driver's, placed by policy (A6).** Worker threads, per-task
  cells, timers and the I/O driver are counted in both arms (upstream's router runs on the same kind
  of runtime): the comparison is crate against crate, and wz's tasks per face (reader, writer, lease)
  against upstream's.

### 3.4 Steps

- **H0. The read.** `heap_sites.py run` on a quiet host with the bin directory of the AP matrix's
  last run, both arms. Each wz module's bytes are given to R1, R2, R3 or R4 by what the module is,
  beside the crates of `zenohd`'s peak; the result is the table of this section with figures, and the
  cell's expected ratio after each step.
- **H1** (R1) with `ap-architecture.md` S6 (one face lifecycle) and `c-abi-architecture.md` 6a:
  the face's plan and region. Judged by the idle and load phases' transport modules.
- **H2** (R2) with `ap-architecture.md` S3 (delivery in place) and S5 (the routing without a
  runtime). Judged by the load phase past the idle phase, and by the AP matrix's allocation cell
  (S0b) at 0 per forwarded sample.
- **H3** (R3) with S2 and S5. Judged by the routing modules of the load phase.
- **H4** (R4) with S7 (drivers by policy). Judged by the runtime crate against `zenohd`'s.

Order: H0 first; then the steps by the share of the excess the read gives each.

## 4. Files

| file | what |
|---|---|
| `scripts/host-bench/op_stages.py`, `op_stages.tsv` | the stage reader and the get's rules (section 2.1) |
| `scripts/pico-compare.sh` | `opprofile_stages`: the stages written beside the line |
| `scripts/host-bench/heap_sites.py` | the router's heap peak by site (section 3.2) |
| `scripts/run-ci.sh` | the Layer C0 legs of the two selftests |

# Lane query-heap: the querier's get by stage, and the router's heap peak by site

Status: design and instrumentation, 2026-11-28, on main `b5a09705b1`. Nothing was built or run by
this lane: the stage figures of section 2 are the callgrind files two earlier
`scripts/pico-compare.sh opprofile` runs left on the measuring host, re-read with the rules of
`scripts/host-bench/op_stages.tsv` by a prototype of the reader this lane commits
(`scripts/host-bench/op_stages.py`, which was not run). Section 3 has no figure of wz's router heap
by site: no run has read it; it designs the read and the structure. Both cells are rows of the closure
table (`closure.md`, branch `closure-table-1128`) marked "no design"; this note is that design.

**G0 read, 2026-11-28.** The main session ran `scripts/pico-compare.sh opprofile` on this lane's tip
(`916c720d8f`, run `host-20261128T034036`) and both selftests: the querier's get is 13,428.9 against
12,478.1, **1.08**. The rules were written on `b950b95bef`'s names and left 4,636.8 instructions per
get (35 percent of the line) unclassified on main; the rules of step G0 (section 5) place every
function of that run but one of 1.0, and correct two rows that gave request and read work to the
reply. Sections 2.2 to 2.5 are the read with those rules.

## 1. The two cells

| cell | reading | source | what this note adds |
|---|---|---|---|
| instructions per get, the querier | 13,428.9 against 12,478.1, **1.08** (the op role's line; G0 on `916c720d8f`, 2026-11-28); the closure table's 1.61 is `cf6ca0963`'s | `win-budget/ir-send-query.md` 1; this note 2.3 | the stage instrumentation (2.1), the stages (2.2), the read on three trees (2.3), the steps (2.5) |
| `router/heap/r1/1024/heap_peak_kib` | ceiling **3.52** (2026-11-22, stale) | `deploy/ap_superiority.json` | the read by allocation site (3.2), the structure (3.3), the steps (3.4) |

**The querier's 1.61 is stale twice.** A later opprofile run, on tree `b950b95bef` (an ancestor of
main, 2026-11-26 `host-20261126T062354`, the window harness), reads the querier's get at 11,233.6
against 12,060.0 net, **0.93**, and the queryable peer at 0.94 net; no document records that run.
Main has moved more than 1,700 commits past `b950b95bef` since (the get held as a row of the session's tables
among them), so neither figure is main's: step G0 re-read it, at 1.08 (2.3).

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

### 2.1a The get's answer as one event

**Two runs of one tree read 1.08 and 1.20** (G0 and qh2, both on `e243d831c6`'s code: wz 13,429 then
14,231, zenoh-pico 12,478 then 11,885), the difference almost all in wz's wait (1,686, 2,136) and executor
(1,012, 1,236). The cause is in the input, not the code: each library's queryable sends a get's Response
and its ResponseFinal in two sends, and whether the querier's read task finds the second in the socket
when it reads the first is how the host scheduled the two processes. On G0's run wz read 1.068 times a
get and zenoh-pico 1.679 times (`recv` calls of the counted process, the larger run past the smaller over
the gets; both walked 2.000 batches a get), and every extra read is a turn of the read task: its wait, its
look at the link, its clock. A figure that follows the scheduler is not a function of the code.

**The structure: the get's link is a relay** (`scripts/host-bench/get_relay.c`, `pico-compare.sh`
`opprofile_relay`). The querier connects to it and it to the queryable. It reads whole batches of the
stream (each behind its two-byte length) and changes none; a Request the querier sends makes its id
outstanding, and what the queryable sends while an id is outstanding is held until that get's
ResponseFinal is among it (as a batch's first network message, or as its last bytes), then written to the
querier in one send. Each get is one readable event on both arms, released by the protocol's own event,
with no timer. The queryable's sends and its counted window are unchanged.

**Rejected: counting the read task per poll and taking the extra polls off the line.** The turns a get
costs and what each turn costs are two unknowns, and two runs whose turns per get differ only by chance
do not separate them; a line corrected by a modelled turn cost is a model's figure. **Rejected: one
batch per answer at the queryable** (`zp_batch_start` around the reply and the drop of a query taken from
the loan): it moves the queryable's own line, which the same runs measure, and on wz the taken query is
the kept-query path (`z_query_take_from_loaned`, a deep copy and `QueryHolder::keep_query`), not the
answer a callback makes.

**What the run says.** Each get run's relay line (`get_relay requests= finals= releases= held= passed=
overflows= untracked=`), and NOT-MEASURED for an arm whose run released fewer answers in one write than
it saw Requests, saw fewer Requests than gets, or wrote a held run early; and the querier's socket reads
per get (`opprofile_reads`), 1 through the relay on both arms: the turns the line is made of, reported
apart from its instructions.

**Expected.** zenoh-pico's line falls by its 0.68 extra reads a get, each about 925 instructions of wait
and executor on G0's figures (1,554 over 1.679 reads) and a share of its read stage; wz's by its 0.068.
About 11,650 against 13,230 on G0's other figures, 1.13 to 1.15, and the same in every run to the
keep-alives' turn or so a run (under 1 instruction a get).

### 2.2 The stages

The same names on both arms, each one piece of the get's work. The rows of `op_stages.tsv` place each
function; the wz column names the largest on main (`916c720d8f`), the pico column the largest on
zenoh-pico. A name of an earlier tree keeps its row, so a run of that tree reads with the same rows.

| stage | what | wz (main) | zenoh-pico |
|---|---|---|---|
| probe | the probe's loop, its wait for the final and its two callbacks; the same code on both arms, so it is the read's control | `op_get`, `on_reply_final` | the same |
| entry | the door: arguments, key, parameters, closure, the get's place | `get_inner`, `KeyText::kept` and its drop, `Lender::lend_into`, `GetMoved` | `z_get_with_parameters_substr`, `_z_strstr` |
| register | the pending get: its row or list node, its request id, its deadline, its options | `issue_get`, `SessionTables::begin_get`, `CoopEngine::hold_leg`, `next_up_face` | `_z_query`, `_z_unsafe_register_pending_query` |
| request | the Request encoded, framed, handed to its link and written to the socket | `FrameCursor::append`, `RequestWriter::encode`, `dispatch_network_message_in`, `TxRoute::write_n_msg`, the face's send hold (`hold_faces`, `FacesMark`) | `_z_send_n_msg`, `_z_wbuf_write_bytes`, `_z_request_encode` |
| wait | the read task: what it waits on, its wait for the socket and its wake | the read task's body (`run_body`), `CoopEngine::link_wait`, the clock, `poll_on` | `_z_socket_wait_readable`, `select`, `_zp_unicast_read_task_fn` |
| executor | what the read runs and when: zenoh-pico's executor over its futures (read, lease, keep-alive); on wz a face's turn: its life looked at, its pump stepped, its timers' next due, the facts the step tells the face's place, the drain a frame put off | `CoopEngine::face_turn`, `step_pump`, `TransportTimers::next_due_ms`, `DirectSink::drain_pushes`, `DirectSlot::tell_facts` | `_z_executor_spin`, `_z_executor_get_next_fut` |
| read | the batch read from the stream and walked to its records | `UnicastRx`, `StreamDriver::recv_with`, `walk_records`, `walk_records_in_place` | `_z_unicast_handle_frame`, `_z_unicast_process_messages` |
| decode | the Response and the ResponseFinal decoded | `read_response`, `SceCursor::read_vle_inner`, `read_response_final`, the body and extension reads | `_z_zint64_decode`, `_z_network_message_decode`, `_z_response_decode` |
| reply | the reply handed to its get, admitted under its gate and consolidation, given to the program's callback | `deliver`'s pass, `registry::admit_to`, `hand_lent_reply`, `leg_callback::call` and the key walk, `DirectSink::event` | `_z_trigger_query_reply_partial_inner`, `_z_sample_move`, `_z_declared_keyexpr_move` |
| final | the replies let go, the leg or node ended, the get's row retired, the program told | `leg_callback::end_leg`, `SessionTables::retire_get` and `end_leg`, `Registry::forget_get`, `Lender::give_back` | `_z_trigger_query_reply_final`, `_z_default_deleter`, `_z_sample_clear` |
| deadline | the earliest get deadline found again | none on main (2.5, G4); `Dues` on earlier trees | none (its lease and timeouts are a task's) |

### 2.3 The read on three trees

Instructions per get, the op role's line (not net of the paced loop: the loop's 155 to 165 is in
`probe`), wz and zenoh-pico from the same run each, every tree read with the rules of step G0
(section 5). Runs: `cf6ca0963` `host-20261125T224055`, `b950b95bef` `host-20261126T062354`, main
`916c720d8f` `host-20261128T034036`; the last column is main's wz past pico.

| stage | `cf6ca0963` wz | pico | wz/pico | `b950b95bef` wz | pico | wz/pico | main wz | pico | wz/pico | wz - pico |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| probe | 871 | 865 | 1.01 | 881 | 875 | 1.01 | 881 | 875 | 1.01 | 6 |
| entry | 2,400 | 296 | 8.12 | 786 | 296 | 2.66 | 766 | 296 | 2.59 | 471 |
| register | 1,647 | 1,117 | 1.47 | 1,174 | 1,117 | 1.05 | 1,264 | 1,117 | 1.13 | 147 |
| request | 2,310 | 2,271 | 1.02 | 1,980 | 2,271 | 0.87 | 2,154 | 2,271 | 0.95 | -117 |
| wait | 1,007 | 922 | 1.09 | 628 | 1,031 | 0.61 | 1,686 | 1,214 | 1.39 | 472 |
| executor | 2,626 | 253 | 10.37 | 1,015 | 285 | 3.56 | 1,012 | 340 | 2.98 | 673 |
| read | 1,758 | 1,405 | 1.25 | 815 | 1,415 | 0.58 | 1,208 | 1,430 | 0.85 | -221 |
| decode | 1,758 | 1,730 | 1.02 | 1,267 | 1,730 | 0.73 | 1,249 | 1,730 | 0.72 | -481 |
| reply | 4,058 | 1,430 | 2.84 | 2,480 | 1,431 | 1.73 | 2,626 | 1,430 | 1.84 | 1,196 |
| final | 357 | 1,771 | 0.20 | 255 | 1,771 | 0.14 | 580 | 1,771 | 0.33 | -1,191 |
| deadline | 336 | 0 | - | 118 | 0 | - | 0 | 0 | - | 0 |
| unclassified | 173 | 3 | - | 0 | 4 | - | 1 | 3 | - | -2 |
| **line** | 19,301 | 12,065 | 1.60 | 11,399 | 12,225 | 0.93 | 13,429 | 12,478 | 1.08 | 951 |

The probe stage agrees within 1 percent on every tree: the attribution gives each arm's loop, wait
and callbacks the same instructions, as it should. On `cf6ca0963` the entry stage was the canon check
and the outbound check of the get's key (`keyexpr::canon_key` 778, `outbound_keyexpr` 708), the
reply stage offered each Response to every registry (`dispatch_iteration_event` 888,
`dispatch_event_among` 370) and the executor was twice `b950b95bef`'s; those went between the two
trees.

**What the rules of G0 moved on the earlier trees.** `SessionLinkActions::dispatch_network_message_in`
is the Request handed to its link (called by `issue_get` on `b950b95bef`, by `ask_get_legs`'s send on
main) and had a reply row: 166 per get on `b950b95bef` go from reply to request. The per-record
closure of `walk_records_in_place` carries `FaceDispatch` in its name and fell to the reply's row: 96
per get go from reply to read on both earlier trees. No line moved; `b950b95bef`'s reply excess is
+1,049, not +1,311.

**From `b950b95bef` to main, wz grew 2,030 per get.** The largest move is the read task's: wait and
executor together (what fat LTO folds into the read task's body moves between the two) were 1,643 and
are 2,698, +1,055; read +393, final +325, request +174, reply +146, register +90. The executor's pass of
`b950b95bef` went with section 8 of `c-abi-architecture.md`, and the face's turn that replaced it
costs as much (1,015, 1,012). zenoh-pico's line moved 253 between the two runs (its wait +183), the
host's pace, not its code.

### 2.4 What wz still pays more for (main)

| stage | wz past pico | its largest bodies on wz (instructions per get, with the shared bodies they called) |
|---|---:|---|
| reply | +1,196 | `deliver`'s pass over the ended gets 746 (its own 327, a copy of 359, `next_row` 39), `registry::admit_to` 517 (its own 339, `memset` 92 and `memcpy` 57 under it), `hand_lent_reply` 329, `leg_callback::call` 276 with the key walk 254 (`keyexpr_walk` 152, `keyexpr_chunk_intersects` 76, `relate` 26), `DirectSink::event` 149, `take_lent_answer` 78, `Deliveries::within` 64, `Registry::admit_reply` 53, `make_get_call` 50 |
| executor | +673 | `face_turn` 461 (its own 384: the look at the link's life folded in), `step_pump` 172, `TransportTimers::next_due_ms` 124, `DirectSink::drain_pushes` 111 (its own 91, and a hold of the session), `DirectSlot::tell_facts` 103, `pay_site` 22, `LinkSupervisor::read_node` 20 |
| wait | +472 | the read task's body 617 (its own 515), `link_wait` 395 (its own 375), the clock 178 (`now_us`, about 30 a reading), `poll_on` 157 and `poll` 118, `IdleWait::wait` 71, the quiet read's look at its waits 63, `wait_ready` 53 |
| entry | +471 | `get_inner` 206, `KeyText::kept` 162 and its drop 85 (the façade's reply gate's key, G1), `Lender::lend_into` 76, `GetMoved::take` 52 and `adopt` 51, `outbound_keyexpr` 28 |
| register | +147 | `issue_get` 659 (its own 639), `SessionTables::begin_get` 308 (its own 223, the row's slot taken 66, a comparison 19), `hold_leg` 174, `next_up_face` 55 |

wz pays less in request (-117), read (-221), decode (-481) and final (-1,191): no allocation per get
or per reply, no mutex pair per call, a frame read in place.

**The reply's key is judged twice.** The get's row in the session's tables keeps the get's gate
(`SessionTables::begin_get` with `ReplyAcceptance::for_query`), and `SessionTables::admit_reply` admits
a reply by it under the lock, comparing the two texts before any walk
(`reply_acceptance::reply_key_admitted`). The façade keeps the same gate a second time
(`get.rs` `ReplyGate`: the asked key as a `KeyText` and the `_anyke` flag) and `fire_reply` judges
every admitted reply again by `received_reply_is_covered`, which walks with no text comparison first:
the 254 of the key walk, and the `KeyText` kept and dropped per get (247), are that second judgement.
The flag is the same on both: the façade appends `_anyke` to the parameters when the option asks for
any key, and the row's gate reads it back from them (`QueryOptions::effective_accept_replies`). One
fact in two layers (`c-abi-architecture.md` section 5); the row's is the one that stays.

### 2.5 Steps

Each step names the stage it moves and is judged by that stage's row of `stages-get.tsv` and by the
line (D5). The targets are zenoh-pico's stage figure on main's run at most; where
`ir-send-query.md` 4.2 already sets a lower target, it holds.

- **G0. Re-read on main.** Done (section 5): the read of 2.3, every function placed. The closure
  table's row takes 1.08 in place of 1.61.
- **G1. Reply (Q-REPLY of `ir-send-query.md` 6), +1,196.** (a) The façade's reply gate goes: the
  get's row judges the reply's key once, under the lock, as it does now; `fire_reply` hands what the
  row admitted (the key walk's 254 here, and the gate's `KeyText` 247 of entry). A test holds that a
  get asked with `Z_REPLY_KEYEXPR_ANY`, one with `_anyke` written by hand, and a plain one reach the row
  as `Any`, `Any` and `Matching`, and that a reply on a disjoint key reaches no callback. (b) A reply
  held for consolidation `latest` is handed to the callback from the hold it lies in: the copy of 359
  in `deliver`'s pass and the `memset` and `memcpy` under `admit_to` are the read's to name first
  (the held reply or the retired row moved by value), then removed. (c) `hand_lent_reply`'s 329 and
  `DirectSink::event`'s 149 are the lent reply read under the lock and the record's dispatch: one
  dispatch of a Response to the leg its request id's slot names (`take_lent_answer`'s Final path is
  the same look). Target: at most 1,430 (pico); the document's 250 + 200 for the dispatch and the
  final.
- **G2. Executor, the face's turn (section 8 of `c-abi-architecture.md`, 8.14 the quiet read).**
  Judged per turn of the read task, with G6: through the relay a get is one turn on both arms, so the
  stage's figure a get is the cost of one turn. On G0's run wz's turn cost about 2,526 instructions of wait
  and executor (2,698 over 1.068 reads) against zenoh-pico's 925 (1,554 over 1.679): 2.7 times. The
  executor's pass went; what replaced it costs as much. The timers' next due is read again only when what
  it was read under changed (`TransportTimers::next_due_ms` 124 a turn re-gathers the handshake, link and
  wake deadlines at every step); `drain_pushes` holds the session though a get's frames carry no Push: why
  its flag stands is the step's first read; the facts a step tells the face's place (`tell_facts` 103,
  `pay_site` 22) and the look at the life (`face_turn`'s own 384) once per read, not once per step.
  Target, with G6: the sum of wait and executor a turn at most zenoh-pico's, read off the relay's runs.
- **G3. Entry (step 5 of `c-abi-architecture.md`, the thin façade), +471.** The get's key and
  parameters are views lent for the call (the `KeyText` goes with G1 (a)), the closure moved once into
  the get's row (`GetMoved::take` and `adopt`), the get's place the row's handle (no
  `Lender::lend_into` beside the row). Target: at most 296.
- **G4. Deadline (Q-DEADLINE).** Closed by the tree: the session's tables keep the earliest deadline of
  a standing get as gets begin and stop standing (`SessionTables::lower_get_due`, `raise_get_due`), and
  `next_get_deadline` reads it with no walk; the deadline stage is 0 on main (118 on `b950b95bef`).
- **G5. Register (Q-HOLD), +147.** The request id the row's slot index and generation:
  `SessionTables::mint_request` walks every pending row for an id none holds; one hold of the
  session's lock for the whole registration (`issue_get`'s own 639 and `hold_leg`'s 174 are the bodies
  the read names). Target: at most 1,117; the document's 300.
- **G6. Wait, the read task** (new with G0). One reading of the clock per turn, handed to the wait,
  the look at the life and the step (`now_us` 178, about six readings a get); what the wait waits for
  gathered from the facts each face's read told (`SiteFacts`), as `link_wait`'s first branch already
  answers held input, not under the session's lock at every wait (`link_wait`'s own 375); the read
  task's own body (`run_body`'s own 515). Judged with G2 on the sum of wait and executor a turn, which
  fat LTO moves between the two. The figures of 2.3 and 2.4 are G0's run, before the relay: the targets
  are re-read from the first relay run (main's three runs of `opprofile get`), and G2 and G6 take that
  sum against zenoh-pico's in place of 2.4's excess.

Order: G0 and the relay (2.1a) done. G1 (a) with G3 (they share the gate's key); G1 (b) and (c), G5,
then G2 with G6 (one read task), judged per turn on the relay's runs. Expected after G1, G2, G3, G5 and G6 at their pico targets, on main's other stages: about
10,470 against 12,478 (0.84; this table's arithmetic: the line less 1,196 + 673 + 472 + 471 + 147),
before the document's lower targets. That arithmetic is G0's run; the relay's runs restate it.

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

## 5. Steps landed

| commit | step | what it did | what its tests hold |
|---|---|---|---|
| `d036304dea` | instrumentation (2.1) | `op_stages.py` and `op_stages.tsv`; `pico-compare.sh` `opprofile_stages` writes `stages-<op>.tsv` and the table into `report.txt`; a Layer C0 leg runs the selftest | the selftest: the callgrind reader (name compression, call costs apart from own costs, a summary its costs must add up to), the hand-up of `@caller` bodies by call arcs, the first-match rule, the per-operation difference of two runs, the exit 1 over the unclassified share, the committed table read whole |
| `b8bbd4e918` | H0's reader (3.2) | `heap_sites.py`: massif's peak snapshot of each arm's router, every byte given to its first site under the allocator, summed by crate and module, the load phase past the idle | its selftest: the reader and the attribution over synthetic massif files |
| `916c720d8f` | the design | this note: the stages, the read on two trees, steps G0 to G5 and H0 to H4 | none (a note) |
| `e4e17a1cb7` | G0 | rules for every function main's run named unclassified (4,636.8 per get, 35 percent): the face's turn, `link_wait` and the quiet read's look, the reply's admission (`admit_to`, `hand_lent_reply`, `make_get_call`), the final's row retired and leg ended, the Request's send hold and `TxRoute`, the body and extension reads, the codec's shared leaves as `@caller`; `dispatch_network_message_in` moved from reply to request and the walk's per-record closure to read. Left unclassified on main: `session::release_handle` 1.0 (the session's close, not the get) | two arms of the selftest over the committed table: a face's turn (`CoopEngine::face_turn`) is the get's executor stage, red if its row goes; `SessionLinkActions::dispatch_network_message_in` is request, red if its row goes or a reply row that names it comes back ahead of it. The read of section 2.3 is the prototype of this lane over the three runs' files; main's re-run of `opprofile get` is its verdict |
| `1d2dd2fb7d` | 2.1a | `get_relay.c`: the get's link, holding what the queryable sends while a get is outstanding and writing it to the querier in one send once the get's ResponseFinal is among it; `opprofile_trial` starts it for every get run, `opprofile_relay_ok` makes a run NOT-MEASURED when an answer escaped it, `opprofile_reads` reports the querier's socket reads per get; `record.txt` names the link | no unit test (a C program under no harness of its own); its verdict is main's three runs of `opprofile get`: the relay's `releases` equal its `requests` and the gets in every run, `recv` per get 1.000 on both arms, and the line of each arm the same in the three runs |

## 6. The read task's turn and the open, by structure (lane turn-structure-1128)

Status: design, 2026-11-28, on int-1128m `a3c33c58ac`. Nothing was built or run by this lane. The
figures are the callgrind files of two opprofile runs left on the measuring host, read function by
function (exclusive costs, the larger run less the smaller over the operations the larger did past
it, every fat-LTO node of one name summed): the get through the relay (2.1a), `host-20261128T061512`
on `2a30722364`, W 13,363.2 against P 11,829.6 (1.13), `recv` 0.999 a get on W and 0.998 on P; and
the open, `host-20261128T034036` on `916c720d8f`. G2 and G6 of 2.5 are this section's.

### 6.1 What a turn of the read task does for one get

Through the relay a get is one readable event on the querier's one face: its Response and its
ResponseFinal in one batch. The stages wait and executor of that run are the turn: W 1,644.3 + 1,000.7
= 2,645 a get, P 751.8 + 202.7 = 955 (2.8 times). By function, W, a get:

| part | function | own a get | what it does | does one readable event need it |
|---|---|---:|---|---|
| the task's loop | `run_body` (`ReaderBody::run` with `read_faces` and `read_quiet` folded in) | 496 | a whole read: the face table walked, the slots tried, the deliveries entered, the wait handed back, the ports and jobs asked, the quiet read entered again (its slots taken, its set gathered under the lock) | no: one pass of the run |
| the look at the life | `CoopEngine::face_turn` (`life_turn` folded in) | 384 | under the session's lock: the face's end facts, the wait handed back, the clock, `next_input`, and, the ledger being owed, the bookkeeping: `sweep_gets`, `read_matching` (42 more, as `matching.moved` saw the count move), the face's rest mark, `settle_ledger`, `quiet_until` | no: the link is up and nothing of its life moved |
| the wait worked out | `CoopEngine::link_wait` | 375 | the faces walked for held input, the session's lock, `idle_wait`: the wait set gathered again and the deadline found again | no: the run keeps its set |
| the waits | `poll_on` 152, `poll` 48, `IdleWait::wait` 71, `PosixWaits::wait_ready` 50, the run's look at what its wait found 59, `LinkSupervisor::waited` 34 | 414 | two waits a get: the run's (on its kept set) and the whole read's (its set written anew) | one: the run's |
| the step | `step_pump` 153, `TransportTimers::next_due_ms` 114 | 267 | the pump's own due checked, the Router lent, the batch taken; the pump's deadlines gathered again after the step | the step, yes; the deadlines only where the step moved one (8.14.6 Q3) |
| the facts | `DirectSlot::tell_facts` 84, `pay_site` 22, `LinkSupervisor::read_node` 20 | 126 | what the step left of the link told to the face's place | only what moved |
| the drain | `DirectSink::drain_pushes` | 91 | the session held again for `Registry::settle`, owed because the ResponseFinal set `after_pushes` (`engine/direct.rs:424`) | no: a Final stages nothing for the face's peer |
| the clock | `PosixClock::now_us` 108 and `clock_gettime` 77 under it | 185 | six readings a get | one |
| the session's lock | `CoopEngine::live` (eleven takes a get) and `LiveCore` | about 200 | each take above | the dispatch's, and one for the pass's owed question |

**Why a get makes a whole turn.** The quiet read of 8.14 is already the readiness-driven loop: one
wait on a kept set, one clock reading a pass, the ready face stepped with its slot held, no look at
its life. A get leaves it: `Registry::gets_mut` reaches the face's pending gets through
`Registry::face_mut`, which counts a write of the face's peer tables (`writing`,
`engine/registry.rs:937-939`, `1112-1118`, `1220-1225`), and `hold_leg` takes it for every leg
(`engine.rs:11224`). The count is what `Core::seen` hands the ledger (`engine.rs:5863-5868`), so the
run's next pass finds `ledger.owes` (`engine/direct.rs:2770`) and returns, and the next read is a
whole one: `link_wait`, a look that runs the bookkeeping (`direct.rs:3317`), and the quiet read
entered again. One fact in two layers: a leg is the session's own ask, held in the face's table of
gets, and nothing read off the peers' declarations depends on it, yet it moves the count those
answers are cached by: the matching listeners are read again (`direct.rs:3366`) and the session's
send epoch (`engine.rs:6897`) moves, so a write filter's planned put is planned again after every
get. The read side was already made to write nothing for a reply (`DirectSink::event`'s Lease and
KeepAlive arms, `Registry::split_unwritten` for the Response and the Final); the issue side was not.

### 6.2 The turn as an event loop

The target is the textbook loop, which the quiet read is for a quiet session and which every turn
becomes:

- **One wait, a ready set.** The run's kept set (every face's link, the ports, the session's wake)
  waited on with nothing held; what it returns is the ready set.
- **A handler per source.** A face's link ready: its slot taken, one step, what the step left
  handed out, the slot let go of. A port ready: the whole read, which accepts. The wake ready: the
  whole read. The wait's timeout: the timer that fell due, and only that one: a face's pump (its
  own service), the bookkeeping's due (the gets' deadlines, the links' due), a job, the run's bound.
- **The clock once a pass**, read after the wait and handed to every handler of the pass.
- **Nothing the event did not touch.** No walk of the faces for held input, no wait set gathered
  again, no look at a life that did not move, no bookkeeping that no count it follows moved. What
  the bookkeeping follows is the peers' declarations, the face table's moves and time; a get's leg
  is a timer (its deadline lowers the ledger's due, `Ledger::owe_leg_due`) and its end is the
  delivery's (`gets_ended`), neither a write of the peers' tables.

### 6.3 Steps of the turn

Each is judged by the stages wait and executor of `scripts/pico-compare.sh opprofile get` through the
relay (a get is one turn on both arms), and by the subprofile's receive, which no step may raise.

| step | change | removes a get | wait + executor after |
|---|---|---:|---:|
| T1 | a leg held in a face's table of gets is no write of the face's peer tables (`Registry::gets_mut` reaches the face's tables with no count); the run's deadline is lowered at each pass to the ledger's due, so a get asked during the run bounds the run's next wait as the whole read's wait bounded it | the whole read a get: `link_wait`, the look and its bookkeeping, the second wait, the quiet read's entry, `read_matching`, three clock readings, about four takes of the lock: 1,200 to 1,400 | about 1,300 |
| T2 | 8.14.6 Q4: the pass's owed question (the ledger's due and counts, the jobs' next due, the ports to ask, a retraction owed) held as atomics by their writers under `&mut Core`, read with no lock | the pass's take of the session's lock: 150 to 250 | about 1,100 |
| T3 | 8.14.6 Q3: the step keeps the pump's due between its services, re-read only where the step armed or moved a timer (a count the pump keeps); the facts told only where they moved | `next_due_ms` and most of `tell_facts`: about 150 | about 950 |
| T4 | a ResponseFinal puts off no drain: the Final ends its leg and stages nothing for the face's peer, so `after_pushes` is not set by it; first read: what `Registry::settle` drains, against every record a Final can follow in a frame | `drain_pushes` and its take of the lock: 100 to 190 | about 850 |
| T5 | a timer armed from another thread earlier than the run's deadline (a get's deadline) wakes the run through the session's wake in its kept set, so the session's wait bound stops being the latency of such a deadline | none: a latency row | |

After T1 to T4 the turn is at zenoh-pico's 955 or under, and the querier's line about 12,000 against
11,830 before G1, G3 and G5. The size moves by tens of bytes either way: T1 removes `face_mut` and adds
one comparison to the run's pass; T2 and T3 replace reads under the lock by loads.

### 6.4 The open, by stage

W 58,133.7 an open (`host-20261128T034036`, 100 opens past 20). zenoh-pico's arm in that run is not
read: 14 opens past 20 in the window (119 late), 206,126 a counted open, its executor's idle spin
among it; the brief's P 49,777 against W 58,244 is from a run this lane did not find on the host. W's
open by what each function is, exclusive, an open:

| stage | an open | the largest bodies |
|---|---:|---|
| the region: its plan and the tables lent from it | about 13,100 | `lend_session` 1,381, `ArenaPlan::put` 1,320, `TableLender::lend_stride` 1,116, `Arena::cell_spans` 867, `Arena::lend_rows` 840, `Registry::new` 823, `RawRows::retain` 637, `lend_seqs` 573, `ArenaPlan::put_entities` 530, `seq_bytes` 482, `ArenaPlan::lay_out` 428, `TableLender::cell_spans` 357 |
| the link's life, interpreted by the SCE engine | 9,772 | `enter_states_from_rows` 1,347, `Turn::run` 1,173, `select_transition_from_rows` 1,053, `Turn::take_event` 997, `exit_active` 718, `EngineHost`'s store 605 and queue 465, `exit_states_from_rows` 458, `UnicastLink::input` 441, `entry_path` 422 |
| the dial, the handshake's receive and send, the first turns | 9,294 | `link_wait` 1,309, `face_turn` 1,095, `UnicastRx::dispatch_datagram` 800, `StreamDriver`'s receive 796 and send 500, `FaceRecords::dispatch` 500, `open_links` 489, `TxLender::acquire` 324, the waits about 470 |
| the handshake's codec, the first declarations read, the timers | 5,703 + 826 | `read_control` and `read_control_in_place` 790, `read_declare` 526, `TransportTimers::next_due_ms` 466, the lease's frame writer about 600, the first declarations dispatched (`dispatch_event_but_samples` 489, the remote subscribers' table 337) |
| copies and fills | 3,686 | `memcpy` 3,168, `memset` 465 |
| the configuration and the endpoint's text | 3,146 | `strtoul` 485, `kept_text` about 530, `from_utf8` 228, `getaddrinfo` 212, `zp_config_insert` 212, `read_dial_host` 205, `inet_aton_end` 138, the formatting of a number |
| the read task's thread | 1,609 | `pthread_create` 259, its join, its stack and TLS, the cancellation points |
| the rest | about 9,900 | the close the probe makes after each open (`close` 274, `end_links` 230), `assemble` 434, `step_pump` 433, `z_open` 430, `drive_link` 427, `place_link_session` 378, `tell_facts` 319, the clock 496, `open_request` 275, `last_placed` 249, the allocator under `getaddrinfo` and the thread 980 |

The rows are names placed by what each function is, one run, no rules of `op_stages.tsv` (that table
has no rows for open; O0 writes them).

**What the open does more than once.** The region's plan is worked out at every open: the stride of
every table and the span of every cell are computed again from the build's limits and the few
configuration values that size rows, table by table and cell by cell (`cell_spans`, `lend_seqs`,
`seq_bytes`), though they are a function of the build and of those values alone. The endpoint's text
is written by the door (`kept_text`) and read again by the dial (`read_dial_host`). The engine's
parts are built and then moved into their places (`memcpy` 3,168, the largest single body). The
link's handshake is a linear path walked by an interpreter of row tables, an input at a time.

### 6.5 Steps of the open

| step | change | expected an open |
|---|---|---:|
| O0 | the read: rows of `op_stages.tsv` for open by these stages, the callers of `memcpy` and `memset` by call arc (the moves the open makes), and which of the region's bodies run per table and which per cell | none |
| O1 | the region's plan once: each layer's rows a constant of the build (`TransportRows`, `SessionRows`, `PlaceRows`, 6a of `c-abi-architecture.md` section 5), the configuration's counts multiplied in once, each table lent at its offset with one bump and no walk of its cells | -6,000 to -9,000 |
| O2 | each part built where it lies: the engine's parts written into their places as `Placed` writes a row, none built on the stack and moved | -1,500 to -2,500, by O0's read |
| O3 | the endpoint parsed once: the door converts the locator into the dial's typed endpoint, which the dial takes as it is (the doors lane's configuration reader, one owner) | about -500 |
| O4 | the link's handshake as compiled transitions, not interpreted rows: an SCE change reviewed by an SCE session, then a pin move (`sce-seam.md`, step T) | -4,000 to -6,000, SCE's |
| O5 | the open's first turns are the read task's turns, and shrink with T1 to T3 | about -500 |

Order: T1 first (the largest and the one that is a fault of the structure: a fact counted in a layer
that does not own it), T4 after its read, then T2 and T3 (8.14.6 Q4 and Q3), T5; O0 before O1 to O3.

### 6.6 Steps landed

| commit | step | what it did | what its tests hold |
|---|---|---|---|
| `a70a823190` | the design | this section: the relay run's turn read by function, why a get makes a whole turn, the turn as an event loop, steps T1 to T5; the open by stage and steps O0 to O5 | none (a note) |
| `d0e52df349` | T1 | `Registry::gets_mut` reaches a face's gets through `held_mut`, and `Registry::face_mut` (its one caller) went: holding, ending or forgetting a leg moves no `faces_written`, so a get owes neither the bookkeeping, nor a read of the matching listeners, nor a new send epoch. `CoopEngine::read_quiet` lowers the run's deadline to `Ledger::next_due_us` at each pass, under the lock it already takes, so a get asked during the run bounds its next wait | written first on the host's links and timed by the wall clock; rewritten by `9ebf11b0a5` below, which holds them now |
| `81387d03e9` | the world's tests | det-world-1128 (`1e575ee79a`) merged: `tests::get` and `tests::listen` run in the simulated world, and what the read task does on a thread of its own is `tests::listen_host`'s; T1's three tests left their host forms in the merge | none of its own |
| `9ebf11b0a5` | T1's tests | each T1 test rewritten where its subject is judged by events: the get's in the world, the read task's in `listen_host` by what the task counts of itself (`Takes`), with no margin of time. The deadline test's host form here still waited for a look after a whole wait bound of 10 s, and was moved into the world by `d7d4078857` | `tests::get::a_run_of_answered_gets_runs_no_bookkeeping` (each seed, the clock still; red if a leg's hold counts as a write: one service a get); `tests::listen_host::a_run_of_answered_gets_turns_its_face_once_a_deadline_not_once_a_get` (red if the get ends the quiet read: one face turn a get); the deadline test, superseded by `d7d4078857` |
| `0619212e0e` | T4 | a reply owes no drain: `DirectSink`'s ResponseFinal arm leaves `after_pushes` as it found it, and `FaceDispatch` (the round's form) does the same for a Response and a Final, so the read's step of a frame that ends a get takes the session's lock once less and runs no `Registry::settle` for it. `Registry::settle` counts its runs in a test build | `tests::get::a_run_of_answered_gets_settles_no_face` (each seed; red if a reply sets `after_pushes` in either form: one settle a get) |
| `d7d4078857` | T1's deadline test in the world | the world may spend each wait that turned it and found it at rest (`Sim::spend_idle_waits`: the clock moves by the wait's bound, as a host's wait nothing ends; a wait with no bound spends nothing) and run a hook inside the first such wait once its moment holds (`Sim::beside_idle_wait`), the one interleaving a second thread reaches by its schedule; `CoopEngine::read_as_task` makes the read task's read on the test's thread, so the quiet read runs in the world and reaches its deadline on the world's clock. The host form in `listen_host` went | `tests::sim::a_world_that_spends_idle_waits_moves_its_clock_by_their_bound` (red if a wait spends where it found something or before the world spends, or a hook runs before its moment); `tests::listen::a_get_asked_during_a_quiet_read_ends_the_run_at_its_deadline` (each seed: the get asked and a put made inside the first wait of a quiet read, the run ends within 300 ms and 1 ms of the world's clock after the ask, the get then ends by Timeout; red if the run keeps the deadline its entry read, which spends the 10 s bound) |
| `b48a84b654` | the red of the deadline test read by its end | each return of `CoopEngine::read_quiet` notes why its run ended (`QuietEnd`, in `Takes::quiet_end` of a test build, nothing in a shipped one); the deadline test asserts that the run the get was asked in ended at its deadline, where it asserted only that some run of its reads did, which a run before the hook's could satisfy. Under seed `0x5eed0002` the old CONTROL failed; this lane could not run it, so the next run names the end that seed's run took, read before the engine or the test is changed. The get's imports and the hook's slot type are gated with their users (the round form) and the slot is named (`AskedGet`) | `tests::listen::a_get_asked_during_a_quiet_read_ends_the_run_at_its_deadline` (each seed; red names the `QuietEnd` of the run the get was asked in) |
| `a146326470` | T5 | one wake for the session (`Core::wake`, which was the clock's): made at the open for a clock the program moves, else at the read task's start (`CoopEngine::wake_reads`, and `read_as_task` in a test), and watched by the ledger, whose `owe_leg_due` wakes it only where the leg lowered the due, so a run of gets asked within one deadline wakes the read once. The whole read names it beside its links (`wake_beside`, for any clock), and the quiet run keeps it in its set and goes on past a wait it ended, to the pass that reads the clock and the due again, where it ended the run before. The world's stack makes wakes (`SimWaits::wake`, drained when a wait finds them, as a host's are), and a wait a hook ran in that brought nothing about spends its bound | `ledger::tests::a_held_leg_wakes_the_read_only_when_it_lowers_the_due_time` (red if a lowering wakes nothing, or a later deadline wakes); `tests::sim::a_wake_of_the_world_is_found_once_and_a_hook_that_brings_nothing_spends_its_wait`; `tests::listen::a_get_asked_during_a_quiet_wait_wakes_it_and_the_run_ends_at_the_gets_deadline` (each seed, nothing put: red if the get wakes no read, whose wait spends 10 s, or if the wake ends the run); `clock_moves_tests::the_sessions_wake_joins_a_wait_or_a_moved_clock_bounds_it_at_a_look` (POSIX, `time-base`) |
| `7fa6e0bbf6` | T5's wake at the open | the session's wake is made by the open with the session's other holds (`CoopEngine::open`), in every build with `threads` and `query` and, as before, where a clock the program moves asks for it; the ledger is made watching it (`Ledger::watching`, which replaced `Ledger::watch`), and `CoopEngine::wake_reads` and its calls from the read task's start and from `read_as_task` went. A get asked from another thread now ends the wait of whichever read waits, the program's own read among them, and the read task's start allocates nothing again | `tests::starting_the_read_task_makes_nothing_of_the_heap_of_its_own` (red under `a146326470`: one allocation, the wake made at the start); `tests::listen::a_get_asked_during_a_programs_read_ends_its_wait` (each seed: a get asked inside a wait of `SessionDrive::read` with no task started leaves the world's clock where it was asked; red if only the task's start makes the wake, where that wait spends the 10 s bound); `ledger::tests::a_held_leg_wakes_the_read_only_when_it_lowers_the_due_time`, on a watching ledger |
| `7ae7f968e5` | the quiet run entered owing nothing | the look that judges a face quiet comes before the step of the same turn (`CoopEngine::face_turn`: `life_turn`, then `pump_turn`), and that step can read what moves a count the bookkeeping follows (a peer's declaration, through `Registry::split`); the run was entered on the look's judgment and asked the ledger only after its first wait, which a quiet world lets last the session's bound. Its entry now asks the counts under the lock it already takes (`Ledger::counts_moved`, which `Ledger::owes` reads too) and leaves the turn to the whole read where one moved. This is the reading of the red of seed `0x5eed0002` (`QuietEnd::Owed` on the run the get was asked in): only a count can be owed at a pass that has not reached its deadline (a time owed is the run's deadline, which the pass asks first; the flag is set only in the round form), and only that run's entry was not asked. The get deadline tests read the run's end before they ask whether the put was heard, and the helper is split (`the_run_ended_at_the_gets_deadline`, `the_get_ends_by_its_deadline`) | `ledger::tests::the_counts_moved_are_read_apart_from_the_time` (red if the counts read the time or the owing told); `tests::listen::a_declaration_read_after_the_look_keeps_the_read_out_of_its_quiet_run` (each seed: the client declares while the listener is quiet, one read as the task reads ends its run at its entry with `Owed`, no quiet wait begun and the world's clock still; red if the run is entered, whose wait spends 10 s and ends at its deadline); the two get deadline tests under seed `0x5eed0002` |
| `3a9b5268d8` | the wake among a read's inputs | a whole read of a build with `threads` and `query` names the session's wake beside its links from the open on, so the world's record of a read's wait counts it; `read_wait_room`'s note names the wake its room already held | `tests::sim::a_reads_wait_is_recorded_with_its_bound_and_the_inputs_it_names` (one link, and the wake where the build makes one) |
| `8b0e21989a` | a get's wake allocates nothing | with the wake made at the open, every get whose leg lowers the due wakes it inside `get_on_wire`, which the get allocation tests count; the one allocation they found was the world's wake recording its waking (an insert into a set of woken handles), not the session's: the ledger holds the waker it was given at the open (one reference count, then `wake_by_ref` on it) and clones nothing a get. The world now enters each wake at its making and a waking only sets its flag, as a host's write to its descriptor allocates nothing. The waker stays the ledger's own and not a borrow of `Core::wake`: both live in the session's core, and a borrow between them would be a reference into its own holder | `tests::sim::a_wake_of_the_world_is_found_once_and_a_hook_that_brings_nothing_spends_its_wait` (red if the waking allocates); `tests::get::a_cancellable_get_allocates_nothing_and_its_fan_ends_it` and `tests::get::a_get_that_accepts_any_key_allocates_nothing` (each seed, `listen,query,queryable,threads,std` and the round form; red under `7fa6e0bbf6`: one allocation a get, the world's insert) |
| `01b49e26e8` | the idle wait on the world's rest by facts | merge of int-1128m `b459c65392`, whose world rests by facts (a session holds no input, owes no write and has nothing waiting at its host; a stand-in has nothing waiting at its address and nothing held or asked), the passes that moved nothing gone. A wait spends its bound (`Sim::spend_idle_waits`) and runs a test's hook (`Sim::beside_idle_wait`) only where none of its inputs is ready, its session's wake among them, on a turn made while the world rested that leaves it resting (`world_rests`, read before and after the turn), where it was a turn that moved nothing. A woken wake is not read by the world's rest: it is no input, and a step bounded at nothing makes no wait to find it, so a world that counted it would not rest under a session that is only stepped; the wait it ends finds it | `tests::sim::a_wait_is_at_rest_only_while_the_world_rests_by_its_facts` (each seed, `tx-stream-owed`: a handed session owing a put whose room is withheld keeps every wait from rest, the hook unrun, and the turns move nothing; once the room is given the put is heard and a wait at rest runs the hook; red if the gate reads a turn that moved nothing); the listen deadline tests and the two sim wait tests, unchanged |

Expected of T1 on `scripts/pico-compare.sh opprofile get` (through the relay): wait + executor from
2,645 to about 1,300 a get, the querier's line from 13,363 to about 12,050 against P 11,830 (1.02).
The subprofile's receive: one load and one comparison more a pass of the quiet read, read under the
lock the pass already holds, against a stream that never left the run; no step of a receive moved.
The text: `face_mut` gone and its one `writing` call with it, one `min` added to the run: tens of
bytes, down or level.

**What T4 read.** `Registry::settle`, which a drain runs, reconciles the face's subscribers with
what the application registered (`wz_interest_answer`) and flushes what was staged for the face's
peer: the query replies, the declarations' replies and the gets' prunes
(`SlotObserverOf::flush_pending_replies`, `wz-session-core/src/slot_observer.rs`). A ResponseFinal
ends a leg (`Registry::end_get_leg`): the face's `GetLegs` and the get's row in the session's
tables, both the session's own asks, through `split_unwritten`; the engine's `Gets` stage no prune
(`RequesterTables for Gets`: `has_finalized` false, `drain_prunes` empty). So a Final stages
nothing a drain flushes, and in the direct form a Response already owed none (its arm hands the reply
out and returns to `deliver`). A subscriber the application declares, from a reply's callback or
anywhere, is settled by its declaration (`Core::settle_faces`) through the face places its operation
holds, and a read's step holds no send place; only a try that finds a face's place held
(`wire.try_session`, the form of one send place) leaves the settle to the face's next record that
drains, which a Final no longer is. That residue is O-T4: such a settle is to be owed to the face's
place as a debt of its parts (`FaceSite::owe`, paid by whoever holds it under the session's lock),
not carried by whatever record comes next, which today a keep-alive is not either.

Expected of T4 on `scripts/pico-compare.sh opprofile get` (through the relay): `drain_pushes` and
its take of the session's lock leave the get, 100 to 190 a get. The subprofile's receive does not
move: a Push still sets `after_pushes`, and a stream of samples carries no reply. The text: one
store gone from each of three arms, bytes down or level.

**What is left of the turn, as read in the code.**

- **T5** landed (`a146326470`, its wake moved to the open by `7fa6e0bbf6`, above). The ledger
  holds the waker (`Ledger::watching`) rather than answering the asker whether it lowered the due:
  the fact that a lower due must reach the read is the ledger's, and every asker (a link's leg, a
  group's, the session's own, a liveliness snapshot) holds its leg through it. Expected: no figure
  of the get through the relay moves (its gets are answered within one deadline, so the due stands
  and nothing wakes). The text: `wake_reads` and its two calls went; what T5 still costs over
  this lane's base is the stack's wake itself (`PosixWaits::wake`: the eventfd, or a pipe, its
  waker's four functions through `Arc` and its drain), linked now in every build with `threads`
  and `query` where `time-base` alone linked it before, one compare and wake in
  `owe_leg_due`, and the wake named beside the links in each wait. That is the least a wake from
  another thread is on POSIX: the descriptor a wait polls, and a waker that outlives no one, which
  is what the `Arc` is for (a waker over the bare descriptor could write to a number a close
  freed for another socket). The open does one more system call and one allocation, which the
  read task's start no longer does; a session started by the program costs the same. That allocation
  is the stack's (`LinkWaits::wake`), outside the plan the open lays out; laying it in the
  session's arena asks a `LinkWaits::wake` that writes the wake where the plan lays it, and a
  waker none of whose clones outlives the session, which the clock word's clone
  (`ClockMoves::watch`) does today. Open, beside the whole read's wait below.
- **The count a step after the look moved, in the whole read** (open). `7ae7f968e5` keeps the
  quiet run from waiting on it, but the whole read after it waits too: `Core::idle_wait` bounds
  its wait by what falls due in time and by the session's bound, not by a count the last step
  moved, so the bookkeeping a peer's declaration owes (the matching listeners read again among it)
  is served by the next look after that wait. The turn's order is the cause: the look (the
  bookkeeping and the life) comes before the step that reads the input, so what the step moves is
  served a turn late. The textbook order is wait, step, then the bookkeeping the step's events and
  the time owe, then the next wait's bound; a zero bound in `idle_wait` while a count moved would
  also serve it, but a read task that finds a face's slot held waits through the same
  `idle_wait` (`held_elsewhere`) and would spin while that read's callback runs. Not landed; it
  is the next step of this lane after O0.
- **T2** (8.14.6 Q4). The owed question can be read without the lock only from words that lie
  outside the lock (`Core` is reached through a mutex), so each writer of the ledger, of the face
  table's moves, of the registry's written count, of the tickers and of a retraction owed must
  write its word through a handle it is handed: a change of every writer's signature. A word
  published at each release of the session's lock instead would cost every take of the lock the
  whole question, more than the pass's one take it saves. Not landed.
- **T3** (8.14.6 Q3) changes the pump's due in `wz-session-core`'s drive; not begun.
- **O3** (the endpoint parsed once) is the doors lane's: the text is read by its configuration
  reader (`wz-capi-pico`'s `endpoint.rs`, `kept_text`) and again by the dial
  (`locator_text.rs`, `read_dial_host`); one owner converts it to the dial's typed endpoint, and
  that owner is the reader's lane. O4's request is `sce-seam.md` section 10. O0 to O2 wait for an
  opprofile open on the readiness harness, the P column of the run read here not being a figure.
  The harness measures the open now; O0 is a read of that run's callgrind files by function and
  call arc, which lie on the measuring host and are read where the run is (this lane reaches no
  host), and O1 and O2 are written from O0's read, not from the estimates of 6.5.

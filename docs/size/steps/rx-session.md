# The receiving session: the wake-up and the declaration tables

Status: map, 2026-12-23. No step of it is made.

The cell is what a session pays to take in what its peer sent: a Push, and a declaration or an
undeclaration of the peer's. It is split on two axes. The first is what every wake-up costs before
and around the message: the turn of the session and the read of the link. The second is what a
received declaration costs in the session's tables. The decode of the messages is DEC's
(`docs/size/steps/dec.md`), and section 5 says how much of this cell it reaches.

This note maps the cell and names the steps. Axis 1's turn is already designed in
`docs/design/one-read.md`. This note takes that row over and reads its lines again against the
figures below. It does not write it again.

## 0. Where the figures come from

Instructions are Callgrind's, measured by the measuring lane on 2026-12-22. The core is at
`fc4d44604c0` and zenoh-pico at 1.10.2 (`6a881c21dad1`, the core's submodule). The run is the
deterministic simulator: two sessions in one process, and only the receiving session is counted.
Each figure is `(n_hi - n_lo) / (hi - lo)` over two run lengths.

- wz is the all-doors library, read line by line from its own line tables.
- zenoh-pico is the simulator's pico arm. That harness is not `scripts/pico-compare.sh`'s, so its
  figures are not that script's.
- The reference implementation gives layer sums only.

Layers are cut by function and file rules. A few hundred instructions can move between layers by
the rule; the sums cannot. Lines of wz are of the worktree's base, `c2975fdaa81`.

## 1. The cell

| case | wz | reference | zenoh-pico | wz / pico |
|---|---:|---:|---:|---:|
| receive/8, a Push of 8 B | 5,190 | 3,669 | 3,659 | 1.42 |
| decl/pub, a publisher's declaration | 7,013 | 4,631 | 2,149 | 3.26 |
| decl/sub, a subscriber's declaration | 12,118.5 | 8,238 | 3,853 | 3.15 |
| decl/qbl, a queryable's declaration | 11,850 | 9,004 | 3,825 | 3.10 |
| undecl/pub | 6,505 | 3,541 | 1,914 | 3.40 |
| undecl/sub | 11,428 | 7,580 | 3,451 | 3.31 |

The layers, wz (by file) / zenoh-pico:

| layer | receive/8 | decl/pub | decl/sub | undecl/sub |
|---|---|---|---|---|
| link read | 1,247 / 149 | 1,247 / 98 | 1,784 / 145 | 1,784 / 145 |
| batch and frame head | 289 / 237 | 269 / 237 | 453 / 474 | 515 / 474 |
| message decode | 76 / 473 | 484 / 323 | 1,032 / 652 | 1,148 / 663 |
| dispatch: turn, session, locks, clock | 2,878 / 1,038 | 3,604 / 755 | 4,650 / 1,022 | 4,587 / 954 |
| tables: keys, matching, declarations | 177 / 552 | 1,011 / 187 | 3,593 / 732 | 2,836 / 643 |
| callback | 111 / 172 | 14 / 0 | 14 / 0 | 14 / 0 |
| memcpy, memset, alloc | 127 / 601 | 157 / 220 | 269 / 431 | 221 / 212 |
| harness | 285 / 437 | 227 / 329 | 323 / 397 | 323 / 360 |

**Per message and per wake-up.** A run over real sockets (145 messages to a batch) gives the
receiving thread 145.8 Ir a message for wz and 568 for the reference. Solving the two forms for a
fixed cost F per batch and a cost m per message gives wz m ~ 111, F ~ 5,080, and the reference
m ~ 546, F ~ 3,120. This is an estimate that joins two harnesses. It says that wz wins per message
and loses per wake-up. The losses are the dispatch layer and the link read, which every wake-up
pays, and the tables, which every declaration pays.

## 2. Axis 1: the turn of a wake-up

### 2.1 zenoh-pico's read

A peer's read task:

1. `vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(void *ztu_arg, _z_executor_t *executor) {`
   checks the state and the mode.
2. A peer waits on its sockets: `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_wait_peer_event(_z_transport_unicast_t *ztu) {`,
   by an iterator over the peers (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `static bool _z_unicast_wait_iter_next(_z_socket_wait_iter_t *iter) {`).
3. `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _zp_unicast_process_peer_event(_z_transport_unicast_t *ztu) {` takes
   the peers' mutex once. For each pending peer, `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static int _z_unicast_peer_read(`
   reads the socket into the transport's one buffer
   (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `read_size = _z_link_socket_recv_zbuf(ztu->_common._link, &ztu->_common._zbuf, peer->_socket);`)
   and takes the length.
4. `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_process_messages(` views the batch where it lies
   (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `zbuf = _z_zbuf_view(&ztu->_common._zbuf, to_read);`), decodes and handles each
   message, and moves the read position.
5. The buffer is reset and the mutex let go
   (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_transport_peer_mutex_unlock(&ztu->_common);`).

Measured, self Ir an op:

| case | read_task_fn | process_messages | wait_iter_next | mutex lock + unlock |
|---|---:|---:|---:|---:|
| receive/8 | 84 | | | 118 + 80 |
| decl/pub | 84 | 61 | 52 | 81 + 57 |
| decl/sub | 105 | 122 | | 155 + 103 |

`_z_executor_spin` adds 62 in decl/pub. What zenoh-pico pays around a message is about 500 of
its 1,038 in receive/8. The rest of its dispatch is `_z_unicast_handle_frame` (108) and
`_z_handle_network_message`.

### 2.2 wz's turn, body by body

receive/8, self Ir an op, with the lines that carry the most:

| body | where | self | the lines |
|---|---|---:|---|
| `zext_session_step` | `wz-capi-pico/src/session_step.rs:103` | 200 | the door, the report, the drive thread |
| `step_reported` closure | `session_step.rs:154` | 210 | :154 34, `due_word.rs:75` 18, atomics |
| `Session::pump` | `wz-capi-coop/src/engine/direct.rs:10488` | 330 | :10683 28, :10488 26, :10534 16, :10748 16 |
| `Session::seat_wait` | `direct.rs:11726` | 726 | `due_word.rs:75` 38, atomic 34, compares 50, `faces/wait.rs:388` 24 |
| `AppWaits::wait_ready` | `wz-runtime-coop/src/app_link.rs:1420` | 176 | the found entries swapped to the front, :1432 |
| `to_front` | `app_link.rs:1259` | 124 | each entry asked by its mark, or of the table where no mark answers |
| `Session::row_turn` | `direct.rs:12677` | 340 | atomics 39, `due_word.rs:75` 12, :12677 11 |
| `Session::rows_due_us` | `direct.rs:12636` | 156 | :12652 16, :12636 14, `due_word.rs:75` 12 |
| `OnUnit` take_input | `wz-runtime-coop/src/session_drive.rs` | 195 | `thin_call.rs:74`, :86 |
| `DirectSink::walk_lent` | `direct.rs:2570` | 391 | `push/repeats.rs` 48, `sink.rs:187` 16 |

These bodies come to about 2,850, against zenoh-pico's 500 around the message. Read line by line,
the gap is not in any one line. It is in how often the same facts are read:

- The rows' due words are read in `seat_wait`, again in `rows_due_us`, and again in
  `row_turn`'s `step_due` (`due_word.rs:75` appears in all three, and in `step_reported`).
- The wait's entries are gathered from the rows (`seat_wait`), then passed over once more for
  their marks (`to_front` under `Found::pending`), and the link is asked again by its read.
- The step's door and its report read the clock and the dues once more.

zenoh-pico reads a peer's state once, under one mutex, and reads its socket where the wait found
it ready.

`docs/design/one-read.md` section 3.1 cuts the same turn into five lines, measured on the putting
session's step. Its target is a step with input at 1,175 and a step that finds nothing at 685,
against 3,689 now. Section 5 of that note lists the bodies that go. Steps 1 and 2 are made (the
wait that says what it found is `AppWaits::wait_ready` with `to_front` as they stand), and step 3
was taken back. Two steps are left:

- **one-read step 4**: the receive answers its unit; `OnUnit` and its closure go.
- **one-read step 5**: the turn in one loop. `seat_wait`, `row_turn`, `rows_due_us`,
  `step_due`, `step_owed`, `walk` and `walk_read` become the pump's one loop, which reads
  each row's word once.

Read against the figures above, they reach receive/8's dispatch layer as follows (estimates, not
measured):

| step | bodies it takes | receive/8 Ir now | after |
|---|---|---:|---:|
| one-read 4 | `OnUnit` take_input 195 | 195 | ~60 |
| one-read 5 | `seat_wait` 726, `row_turn` 340, `rows_due_us` 156, `pump` 330, `step_reported` 210, `zext_session_step` 200 | 1,962 | ~700 |

That is about -1,400 a wake-up, which leaves dispatch at about 1,550 against zenoh-pico's 1,038.

The wait over the application link (`wait_ready` 176, `to_front` 124) reads the transport's
marks with no lock first (`app_link.rs:1296`, `:1372`), and asks the table only where no mark
answers. Its 300 is a pass over the entries the seat gathered: the measured session is a peer
that listens, so its read is the rows' form and not `one_face_wait` (`direct.rs:10597`). Step 5
gathers the entries once a pass, which is where this shrinks. It is not counted above.

`walk_lent` (391) is the hand-out of the message. `docs/design/rx-per-message.md` found it
level with zenoh-pico's hand-out (925 against 918) and it is not this axis.

## 3. Axis 1: the read of the link

### 3.1 What the simulator's wz reads through

In the simulator, wz's link is the program's own transport, the application link. A received
batch passes through:

1. the program's call, `AppLinkTable::received_meta` (`wz-session-core/src/app_link_table.rs:2266`,
   112), which checks the link and copies the bytes into the link's ring (`:742` to `:746`);
2. the wait over the transport's table (`Found::pending`, `to_front`, 2.2), which takes the
   table's lock only where no mark says the link is ready (`app_link.rs:1372` to `:1381`);
3. the stream's read, `stream_try_read` (`wz-runtime-coop/src/erased_socket.rs:1806`, 107), which
   copies the ring into the stream buffer (`take_into`, `app_link_table.rs:778`);
4. the framing, `StreamFlow::receive` (`wz-runtime-coop/src/stream_link.rs:3509`, 228 self), which
   finds the batch and lends it.

That is two copies of every byte and two holds of the transport's table a batch. zenoh-pico reads
its socket into its one buffer and views the batch where it lies (2.1, steps 3 and 4). Its
layer is 98 to 149, with the harness's copy (`detsim_sim_in`, 154 to 196) counted as harness on
its side.

The like-for-like comparison is therefore wz's 1,247 against zenoh-pico's 149 plus its harness's
copy, about 350.

### 3.2 Over sockets

A link over a socket has no ring: `stream_try_read` reads the socket into the stream buffer.
That is the read the real-socket figure (145.8 Ir a message) runs. The simulator's figure is the
application link's.

### 3.3 The structure

**Step rxs-L1.** A stream link of the program's transport takes the program's bytes into the
room of the link's stream buffer, where the framing reads them. The ring keeps only what does not
fit, and a datagram, whose bounds it keeps. This is one copy, as zenoh-pico's read is.

The constraint is the one `StreamFlow::receive` states: a lent batch is not written under. So
bytes the program hands while a batch is lent go to the ring, and the next receive takes them as
today.

- Deletes: the ring's copy for a stream link with room (`RxRing` push and `take_into` on that
  path).
- The files are the transport lane's (`app_link.rs`, `app_link_table.rs`), as one-read step 1's
  are (`one-read.md` section 8, question 1).
- Estimate: receive/8 link read 1,247 to ~700. Not measured.

## 4. Axis 2: the declaration tables

### 4.1 zenoh-pico's received declaration

`vendor/zenoh-pico/src/session/rx.c` @ `case _Z_DECL_SUBSCRIBER:` hands a subscriber's or a queryable's declaration to
`vendor/zenoh-pico/src/session/interest.c` @ `z_result_t _z_interest_process_declares(_z_session_t *zn, const _z_n_msg_declare_t *decl,`:

1. It resolves the key from the wire
   (`vendor/zenoh-pico/src/session/interest.c` @ `if (_z_get_keyexpr_from_wireexpr(zn, &key, decl_key, peer, true) != _Z_RES_OK) {`).
2. Under the session's mutex, it finds or registers the remote declaration in a list
   (`vendor/zenoh-pico/src/session/interest.c` @ `_z_declare_data_t *prev_decl = _unsafe_z_get_declare(zn, msg.id, decl_type);`).
3. It collects the session's own interests whose key and flags meet the declaration
   (`vendor/zenoh-pico/src/session/interest.c` @ `__unsafe_z_get_interest_by_key_and_flags(zn, flags, &key, decl->_interest_id);`).
4. It lets the mutex go and calls each interest's callback
   (`vendor/zenoh-pico/src/session/interest.c` @ `_Z_RC_IN_VAL(intr)->_callback(&msg, peer, _Z_RC_IN_VAL(&_Z_RC_IN_VAL(intr)->_arg));`).

A write filter is such an interest. Its callback
(`vendor/zenoh-pico/src/net/filtering.c` @ `static void _z_write_filter_callback(const _z_interest_msg_t *msg, _z_transport_peer_common_t *peer, void *arg) {`)
adds or drops one target `(id, peer)` in the filter's own list
(`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_push_target(ctx, peer, msg->id);`). Its state is "no target and no
local target"
(`vendor/zenoh-pico/src/net/filtering.c` @ `ctx->state = (ctx->targets == NULL && ctx->local_targets == 0) ? WRITE_FILTER_ACTIVE : WRITE_FILTER_OFF;`).
The work is per filter met, not per filter held.

Measured: `_z_interest_process_declares` 1,014 with what it calls (decl/sub), of which
`_z_keyexpr_forward_intersects` is 208. A key declaration costs `_z_register_resource` 512
(decl/pub), and its undeclaration costs `_z_unregister_resource` 396.

### 4.2 wz's received declaration

decl/sub, self (with what it calls):

| body | where | self (incl) |
|---|---|---:|
| `lend_view::<DeclareView>` | `wz-session-core/src/network_message/pull.rs` | 445 (3,257) |
| `SlotObserverOf::dispatch_declare_record` | `wz-session-core/src/slot_observer.rs:1944` | 405 (1,782) |
| `SessionState::publish_verdicts_at` | `wz-capi-coop/src/engine.rs:12868` | 410 (1,713) |
| `wz_keyexpr_match::relate` | `wz-keyexpr-match/src/lib.rs:166` | 343 (804) |
| `keyexpr_walk` | generated, `out/wz-keyexpr-match/keyexpr_walk.rs` | 304 (461) |
| `DirectSink::declare` | `direct.rs` | 270 |
| `from_utf8` | the standard library | 243.5 |

The dispatch (`declarations_of_record`, `slot_observer.rs:2330`) relates the declared key with
the session's own write filters, to decide whether it moves them. Where it does,
`self.matching.wrote()` moves the faces' count of writes. That count is an input of the verdicts
(`PlanInputs::written`, `engine.rs:7905`).

The hold's let-go then publishes the verdicts (`publish_verdicts_at`, `engine.rs:12868` to
`:12937`). This judges every kept write filter again (`tables.judge_filter`). The judgement
(`session_tables.rs:7457`) reaches `peers_answer` (`:7391`), whose kept answer is keyed by the
count of writes (`:7399`). That count has just moved, so each filter asks the peers' declarations
again (`declares_asked`, `declares_at` or `matching_declares`), and each of those relates keys.

So one received declaration relates its key with the filters once at the dispatch, and then every
filter with every declaration of the peers. zenoh-pico relates it with its interests once and
moves one target.

### 4.3 The structure

**Step rxs-T1.** A write filter keeps the count of the declarations that meet it, as zenoh-pico's
keeps its targets.

- The dispatch's relate, which is made already, moves that count for each filter it meets: plus
  one for a declaration, minus one for an undeclaration of one it counted, and every count of a
  face's declarations when that face goes.
- A verdict is read off the counts. `publish_verdicts` writes the words of the filters whose count
  crossed zero.
- One relate is made per declaration and filter met, and none per filter held.

The same walk is the let-go's replacement, `docs/size/steps/let-go-verdicts.md` (rows `LG-1`,
`LG-2`, lane `one-owner-1218`), which is judged on bytes. It keeps the walk and the judge, and it
makes them one: one mark, one walk, one judge, and `WriteFilterRow::verdict` deleted (LG-2).
rxs-T1 comes after LG-2 and changes what that one judge reads: counts, not a relate of every
declaration.

Deletes:

- the filter's walk of the peers' declarations in `peers_answer` (`declares_asked`,
  `declares_at` and `matching_declares` as a filter's answer);
- the walk of every kept row in `publish_verdicts_at` for a declaration (the walk stays for what
  moves every filter at once: a link's coming and going, a change of reach, the open).

The counts are kept per face, so a face's going takes its counts off in the one walk of that face's
declarations that its going makes already.

Estimate: decl/sub, decl/qbl and undecl/sub tables -1,200 to -1,500 each. That is
`publish_verdicts_at`'s 1,713 to a write of the words met, and `relate`'s calls from the
judgement. Not measured.

**Step rxs-T2, to read first.** `from_utf8` costs 243.5 a declaration. The key is checked as text
on receipt, which zenoh-pico does not do. Its call site is not in the measured lines, so the step
is to find it before anything is claimed. The owner's ruling of 2026-12-19 checks a key's form
where it is made, and a received key is made by the peer.

## 5. What DEC reaches here

- receive/8: decode is 76 against zenoh-pico's 473. The Push is a hot root already
  (`HOT_DECODE_CODECS`, `xtask/src/main.rs`), and there is nothing for DEC to take.
- The declaration cases: decode is 484 to 1,148 against 213 to 663. The Declare is not a hot root,
  so the straight read SCE is making (DEC S1) does not reach it as the build stands. DEC covers
  none of this cell today.
- Adding `"declare"` to `HOT_DECODE_CODECS` once S1 lands would read its chain straight. What it
  can reach is `lend_view::<DeclareView>`'s own 445 and its records' lines, measured as the
  Request and the Response are (the hot line alone, then with SCE's read; `dec.md` section 8.0).
- A participant's read in the core default is judged by the document's set (`dec.md` section
  8.0), so that read can be the static one.

## 6. Steps

| step | axis | row | lands | judged on |
|---|---|---|---|---|
| one-read 4 | turn | `one-read` | yes | receive/8 dispatch |
| one-read 5 | turn | `one-read` | yes | dispatch in every case; the bodies of `one-read.md` section 5 gone |
| rxs-L1 | link | `rxs-L1` | yes | link read, receive/8 and decl/sub |
| rxs-T1 | tables | `rxs-T1`, after `LG-2` | yes | tables, decl/sub, decl/qbl, undecl/sub |
| rxs-T2 | tables | none until read | | `from_utf8` a declaration |

Each step lands as it is ready, its deltas written in its row, with the tests of its area green.
The cell is judged when they are done: the totals of section 1 against zenoh-pico's, no second
path, no RAM grown.

## 7. Owners

This note takes the open rows of the receiving session whose lanes stopped:

| row | was | why |
|---|---|---|
| `one-read` | `one-drive-1220` | its worktree's last commit is of 2026-12-20, and no process runs in it |
| `PC-4` | `coop-perpass-1219` | its branches stop at 2026-12-22 03:47, with no worktree; `one-read` takes it over already |

Not moved:

- `ONE-sub`: its lane, `one-owner-1218`, still works.
- Rows that landed (`RX`, `RXU-1`, `RXU-2`, `rx-per-message` and its steps, `drv-rx`,
  `D1-left`, `PC-1`, `PC-5`, `PC-6`, the `one-drive` and `one-read-*` steps).

The branches with commits that did not land (RX steps 2 and 3, `one-drive-3`, the declaration
lane's probes) are read against these steps next. A commit a step uses is taken by cherry-pick,
and the rest are abandoned on the record.

## 8. What this note does not claim

- Every figure under "after" or "estimate" is an estimate. None is measured.
- The pico figures are the simulator's pico arm, not `pico-compare.sh`'s.
- The link read's figure is the application link's; over sockets it is another body.

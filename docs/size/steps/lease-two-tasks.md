# The lease and the keep-alive as zenoh-pico's two tasks

The register's step `lease-one` (`deploy/size-steps/register/lease-one.toml`), carried by its
steps `LO-1` to `LO-4`, owned by `lease-one`. A structural replacement of the `lease` cell: the
three areas of the family `lease` (sessions, driver, transport) in the three cases the ledger
reads. It takes over `left-lease` (`docs/size/steps/step-choice.md` 3), which named the rows and
no design.

## 0. The cell

Read on 2026-12-17 from the ledger's explain reports (`size_ledger_gate.py --explain <case>`,
zenoh-pico pin `6a881c21dad1`), each body given to its family by the register's patterns. Bytes
are those the reports give each body in each area.

| case | wz | zenoh-pico | over |
|---|---:|---:|---:|
| `pico-api-coop-nostd` | 3,304 | 1,660 | +1,644 |
| `pico-client-coop-nostd` | 2,042 | 756 | +1,286 |
| `pico-client-coop-nostd-on-use` | 1,992 | 926 | +1,066 |
| `pico-peer-coop` | 2,639 | 1,214 | +1,425 |

The client built with its entities placed on use (`pico-client-coop-nostd-on-use`) is read from
the register's reading of 2026-12-15 (`deploy/size-steps/readings/`; sessions 765 against 47,
transport 1,183 against 647, driver 44 against 232), the explain reports of 2026-12-17 holding no
report of it. Its lease and keep-alive are the client's bodies, so the client's columns below stand
for it, and its steps are the client's.

Three things the cell holds are not the work of zenoh-pico's lease and keep-alive, and are named
here so that the targets of section 5 do not count them as this replacement's:

- **Bodies the pattern `lease` finds inside `release`**: `release_handle`, `release_listener`,
  `release_entity_handle` and the session machine's `release_link`, 158 B in api, 50 in client,
  50 in peer. No lease is in them. The family's pattern that leaves `release` out is the size
  families' lane's (branch `size-family-patterns-1218`), and no step of this note.
- **The executor's part.** zenoh-pico wakes its two tasks from its executor's queue, whose bodies
  (`_z_executor_spin`, `_z_executor_get_next_fut`, `_z_executor_spawn` and the rest, 1,575 B in
  client and peer) the register gives to the family `platform`. wz's counterpart, the walk of the
  rows' due words and the session's own due, matches the pattern `due` and lies in this cell:
  `Session::walk_dues`, `SessionState::left_dues`, `due_inputs`, `settle_ledger`,
  `left_due_us`, `LinkSession::due_ms`, `DueWord::write`, `SessionTimers::lower`. Read together,
  `lease` and `platform` are wz 7,214 against 8,147 in api, 4,152 against 3,562 in client and
  4,964 against 4,020 in peer.
- **The handshake's deadline.** `TransportTimers::read_due` polls the handshake's tracker at
  every turn (`poll_link`, 217 B of the api frames in section 2); zenoh-pico bounds its handshake
  in its open, outside this family.

## 1. zenoh-pico, line by line

The api build of zenoh-pico 1.10.2 at the pin (`libzenohpico.so` of the measured preset), each
function's bytes given to its source lines by its line table (`objdump -dl`), the function's own
size as `nm` gives it. The explain report counts fewer bytes of the same functions (673, 464,
469, 46, 8): the alignment between them is not code of theirs.

`_zp_unicast_lease_task_fn` (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
`_z_fut_fn_result_t _zp_unicast_lease_task_fn(void *ztu_arg, _z_executor_t *executor) {`), 726 B:

| job | lines | bytes |
|---|---|---:|
| entry and return | `{` and the closing `}` | 76 |
| the transport closed or reconnecting | `if (ztu->_common._state == _Z_TRANSPORT_STATE_CLOSED) {` and its `else if`, the ready and suspend results (`runtime/executor.h`) | 90 |
| the session's mode | `z_whatami_t mode = ...`, `if (mode == Z_WHATAMI_CLIENT) {`, `if (mode == Z_WHATAMI_PEER) {` | 26 |
| a client's peer heard since the last turn, or lost | `if (curr_peer->common._received) {`, `curr_peer->common._received = false;`, `return _zp_unicast_failed_result(ztu, executor);` | 39 |
| the next turn a lease on | `_z_fut_fn_result_wake_up_after` inlined (`z_clock_now`, `z_clock_advance_ms`) | 133 |
| a peer's list: the unheard taken out, the rest unmarked | `_z_transport_peer_unicast_slist_extract_all_filter`, the walk that clears `_received`, the peer lock | 188 |
| a peer's lost peers told | `_zp_unicast_report_disconnected_peers` inlined: interest and connectivity events, link properties | 174 |

`_zp_unicast_keep_alive_task_fn` (same file @
`_z_fut_fn_result_t _zp_unicast_keep_alive_task_fn(void *ztu_arg, _z_executor_t *executor) {`),
501 B:

| job | lines | bytes |
|---|---|---:|
| entry and return | `{` and the closing `}` | 68 |
| the transport closed or reconnecting | as the lease task's | 90 |
| the session's mode | as the lease task's | 23 |
| a client: a KeepAlive where the line was silent, its failure the transport's | `if (!ztu->_common._transmitted) {`, `if (_zp_unicast_send_keep_alive(ztu) < 0) {`, the fail, `ztu->_common._transmitted = false;` | 86 |
| a peer: one KeepAlive to every peer where the line was silent | `_z_t_msg_make_keep_alive`, `_z_transport_tx_send_t_msg(&ztu->_common, &t_msg, ztu->_peers)`, the peer lock | 116 |
| the next turn an interval on | `_z_fut_fn_result_wake_up_after` inlined | 118 |

`_zp_unicast_failed_result` (same file @
`_z_fut_fn_result_t _zp_unicast_failed_result(_z_transport_unicast_t *ztu, _z_executor_t *executor) {`),
514 B: entry and return 115; the liveliness subscriptions ended 12; the connectivity event of the
lost peer 205; the close with `_Z_CLOSE_EXPIRED` 13; the transport cleared under the session's
lock, the weak session kept 94; the reconnect task spawned 75. `_zp_unicast_send_keep_alive` 93
(a KeepAlive made and written, entry and return 69 of it), `_zp_unicast_peer_is_expired` 12.

The client build leaves out the peer's lines (no `Z_FEATURE_UNICAST_PEER`) and the connectivity
lines (no `Z_FEATURE_CONNECTIVITY`): its report counts 237, 253, 220, 46. The peer build keeps the
peer's lines and leaves out the connectivity ones: 484, 456, 220, 46, 8.

What zenoh-pico's two tasks are, so: per transport two periodic tasks, each a mark the other side
of the transport sets (`_received` by the read, `_transmitted` by every write), tested and
cleared at each turn; the turn's next time is the executor's. No time is stamped on a receipt, and
no deadline is read again between turns.

## 2. wz, body by body

| wz body | api | client | peer | job |
|---|---:|---:|---:|---|
| `TransportTimers::read_due` | 1,197 | 1,056 | 1,125 | the link's turn: handshake, lease, keep-alive, the due held |
| `drive::lease_deadlines` | 157 | 157 | 157 | the lease's deadline read off the stamps |
| `drive::keepalive_deadlines` | 186 | 178 | 178 | the keep-alive's deadline read off the stamps |
| `zp_send_keep_alive` (its lease areas) | 0 | 221 | 298 | the door's KeepAlive on every link |
| `PeriodicJobs::next_due_ms` | 290 | 0 | 0 | the session's periodic jobs' earliest due |
| `Session::walk_dues` | 466 | 0 | 453 | the executor's part (section 0) |
| `SessionState::left_dues`, `due_inputs`, `settle_ledger`, `left_due_us` | 478 | 33 | 33 | the executor's part |
| `LinkSession::due_ms` | 225 | 229 | 229 | the executor's part |
| `DueWord::write`, `SessionTimers::lower` | 147 | 118 | 116 | the executor's part |
| `release_*` | 158 | 50 | 50 | no lease (section 0) |
| total | 3,304 | 2,042 | 2,639 | |

`TransportTimers::read_due` by what it inlines, from the frames of the api image measured on
2026-12-17 (1,233 B there): the handshake's tracker polled 217 (`handshake_deadline_for` 104);
the held due compared, marked and held 121; the handshake's event stepped 29; `check_link_deadlines`
733, of which the KeepAlive owed since a link had no room 180 (`send_keep_alive` 105 of it),
the keep-alive's judge 192 (`Transmitted::end_tick` with the KeepAlive's send inlined 123), the
lease's judge 100 (`lease_lost` 56), the application layer's wake 16, the events told 49 and its
own comparisons 182; the rest of `read_due` 110. `lease_deadlines`: the stamps read while armed
47, the adopted lease 21, `LeaseExpiry::lost_at` 73. `keepalive_deadlines`: the stamps read
while armed 48, `keepalive_interval_ms` 92, the stamp's word 22.

So the lease and keep-alive's own work in wz, `read_due` without the handshake's tracker and with
the two readers, is 1,323 B in api against zenoh-pico's two tasks and send of 1,191 (its
`_zp_unicast_failed_result` is the close, which in wz is the session machine's and lies in the
family `transport`). Three structures make it larger than it need be:

1. **The KeepAlive is written from three places, each with its own copy of the send**: the tick's
   judge (`Transmitted::end_tick`'s closure), the owed KeepAlive's retry
   (`SessionLinkActions::send_owed_keep_alive`) and, in client and peer, the door
   `zp_send_keep_alive` through the engine's plan.
2. **The keep-alive's duty is a flag beside its word** (`LinkState::keepalive_armed` beside
   `keepalive_tick_at`), so its reader loads the flag, the words and the flag again
   (`stamps_while`), out of line (`keepalive_deadlines`).
3. **The lease's duty is a flag of its own** (`LinkState::lease_armed`), raised and lowered in
   the same steps as the session's phase (`record_established_at` with `start_lease_monitor`,
   `stop_lease_monitor` with `leave_established`), and its reader is a body of its own read under
   a second check of that flag (`stamps_while`, `lease_deadlines`).

## 3. The structure

Per link, the words the two tasks read and nothing else:

| what | zenoh-pico | wz now | wz after |
|---|---|---|---|
| the peer heard | `_received`, set by the read | `last_inbound_at`, the receipt's stamp | the same stamp |
| the lease judged | the lease task's next turn, the executor's | `lease_armed`, raised and lowered with `EstablishPhase::Established` | `EstablishPhase::Established` |
| the line spoke | `_transmitted`, set by every write | `Transmitted` | the same |
| the keep-alive judged | the keep-alive task's next turn, the executor's | `keepalive_armed` beside `keepalive_tick_at`, the tick's start | `keepalive_tick_at` alone: the tick's start, the first tick (which ends at the establishment), or no worker |
| a KeepAlive sent | `_zp_unicast_send_keep_alive` | two inlined copies in the link's turn, and the door's plan | `SessionLinkActions::send_keep_alive`, one body out of line |

The lease stays read off the establishment and the last receipt: a receipt costs one store, a lease
rule of either kind is one comparison at the due, and no word is added. zenoh-pico's mark cleared
at each turn would ask a word for the next judgment's time and a write at every judgment.

The keep-alive's word stays the start of the interval it counts from, as now: the judge ends a
tick by one compare-and-swap of it from the start it read to the instant it judges, so the read and
a turn beside it (`lease_turn`, a path's lease task, the tokio pacer) end one tick once; under
`after-last-send` the interval counts from `LinkTx::sent_at`, which `take_sent_due` takes the
same way. What goes is the flag beside the word: the worker stopped is a value of the word, so a
reader loads one word where it loads a flag, the words and the flag again. A KeepAlive the link had
no room for stays owed in `LinkTx::keep_alive_owed`, judged at every turn and never woken for: it
is the transmit's answer to a refused write, which the one chart leaves to the transport seam's
`dropped`.

### 3.1 The words, as the one transport chart reads them

The one transport chart (`WW-E`, `docs/size/steps/ww-e-chart.md`,
`sources/session/proposed/transport.scxml`) reads the lease and the keep-alive off words the host
writes, and deletes the judges that read them today. The words this replacement leaves are those
words, so that chart deletes the judges above them and writes no word again:

| word after `LO-2` and `LO-3` | its writer | the chart's |
|---|---|---|
| `LinkStamps::last_inbound_at` | the receive, one store (`note_received_at`) | `heard_ms` (`sce:direction="in"`): the later of it and `established_at`, as `StampWords::heard` reads it |
| `LinkStamps::established_at` | `record_established_at`, on `Established`'s entry | the stamp the host writes as it establishes the row, from which the lease's first arm counts; the same action on the chart's `Established` |
| `EstablishPhase::Established` | `record_established_at` raises it, `stop_lease_monitor` lowers it | the state `Heard` holds while a link is `Established`: its entry arms `lease.check`, its exit cancels it |
| `LinkStamps::keepalive_tick_at` (`tick`), `LinkTx::sent_at` (`after-last-send`) | the judge's compare-and-swap; `stamp_sent` | `sent_ms`: the instant the keep-alive's interval counts from, `keepalive.tick` armed for what is left of `keepalive_ms` after it |
| `keepalive_tick_at`'s value of no worker | `stop_keepalive_worker`, `stop_keepalives` | `Established`'s exit, which cancels `keepalive` |
| `LinkTx::keep_alive_owed` | the judge, when the link had no room | the `dropped` answer of the chart's `send_keep_alive` |
| `SessionLinkActions::send_keep_alive` (`LO-1`) | | the chart's `send_keep_alive` duty |

The lease's rule (`LeaseExpiry`) and the keep-alive's pace (`KeepAlivePace`) are the session's
policy in both: which rule a preset's chart reads is the chart's design, and this replacement
keeps both as they are.

What is promised does not move:

| promise | zenoh-pico | wz, before and after |
|---|---|---|
| a peer lost | at the first lease task turn that finds `_received` clear, turns a lease apart from the open | `once-a-lease` in the zenoh-pico preset: lost a lease after the first judgment at or after its last receipt, judgments a lease apart from the establishment (`LeaseExpiry::OnceALease`); `after-last-receipt` in the zenoh preset |
| a KeepAlive sent | at the end of each keep-alive turn the line was silent in, turns `lease / Z_TRANSPORT_LEASE_EXPIRE_FACTOR` apart, the first at the open | under `tick`: at the end of each silent tick, ticks `keepalive_interval_ms` apart, the first ending at the establishment; `after-last-send` in the zenoh preset |
| the Close of a lost client | `_z_unicast_transport_close(ztu, _Z_CLOSE_EXPIRED)`, reason byte 0x05 | `failing_event` raises `LinkFailing` under `lease-expiry-close` and `loss-close`, the Close carrying `CloseReason::Expired`, byte 5 |

## 4. The steps

### 4.1 One KeepAlive send (`LO-1`)

`SessionLinkActions::send_keep_alive` out of line (`#[inline(never)]`), the one body a KeepAlive is
written by: the tick's judge and the owed KeepAlive's retry each call it, where each inlines its
own copy now (`send_owed_keep_alive` 180 B of `read_due`'s frames, 105 of them the send), and so
does the control plane's one write (`ControlMsg::send_to`, `wz-capi-coop/src/engine/replay.rs`),
which the door `zp_send_keep_alive` reaches for each established link. The door itself stays: its
bytes are the engine's plan (`Session::send_keep_alive`, `planned_with(Some(&ControlMsg::KeepAlive),
...)`), which writes what each face is owed before and after the KeepAlive under the session's send
lock, and no copy of the send. Deletes the inlined copies of the send in `TransportTimers::read_due`
and `ControlMsg::send_to`. Estimate: api 60 to 120, client 60 to 200, peer 60 to 220. RAM: none.

### 4.2 The keep-alive's word alone (`LO-2`)

`keepalive_tick_at` takes the worker's state as values of its own (`keepalive_start`): a start
stamp (a tick runs), the first tick (armed, it ends at the establishment) and no worker, the word
of no stamp, which a new link and a reopen's clear write. `set_keepalive_armed(true)` begins the
first tick where no worker ran and keeps a running one's tick, `set_keepalive_armed(false)` writes
no worker, and `keepalive_armed()` reads the word. `drive::keepalive_deadlines` reads the one word
with one load where it read the flag, the words and the flag again, and its deadlines are those of
before: none for no worker, the establishment for the first tick, the later of the establishment
and the start an interval on otherwise (`after-last-send`: `LinkTx::sent_at`'s, as now). Deletes
`LinkState::keepalive_armed`'s flag and its stores, `line_words` and `StampWords::line`, and
`stamps_while` for the keep-alive. `drive::keepalive_deadlines` stays out of line: the link's
turn, the check and the wake each read it, and its delete is `WW-E`'s, whose chart reads
`sent_ms` itself. Estimate: 40 to 120 in each case. RAM: one flag less a link.

### 4.3 The lease judged by the session's phase (`LO-3`)

The lease's duty read off `EstablishPhase::Established`, which `record_established_at` raises and
`stop_lease_monitor` lowers in the steps of the machine that raise and lower `lease_armed` now
(`sources/session/session_fsm_unicast.scxml`, `Established`'s `onentry` and `onexit`);
`start_lease_monitor` and `stop_lease_monitor` keep their place in the machine and re-arm the due.
A reopen lowers the phase before it clears the stamps, as it lowered the flag. Deletes the
`lease_armed` flag, its stores and `LinkState::set_lease_armed`, `lease_monitored` and
`stamps_while`; `LinkState::lease_armed()` stays, the public read of the phase.
`drive::lease_deadlines` stays out of line, read by the link's turn, the check and the wake as the
keep-alive's reader is, and its delete is `WW-E`'s. The declaration watch's deadlines
(`declaration-sync-watch`, `declaration-sync-lose-link`) keep `LeaseDeadlines` under their
features. Estimate: 40 to 100 in each case. RAM: one flag less a link.

### 4.4 The jobs' earliest due as one scan (`LO-4`)

`PeriodicJobs::next_due_ms` reads the rows' dues by `iter().map().filter().min()`, which the api
image builds as a fold of 232 B. A job that runs holds `u64::MAX`, which no minimum takes, so the
filter is the answer's and not the scan's: one loop of the dues, its minimum `None` at `u64::MAX`.
Deletes the fold. Estimate: api 180 to 240; client and peer link no periodic job. RAM: none.

The steps land in that order as each is ready; `LO-2` follows `LO-1`, whose send its judge calls,
and `LO-3` follows `LO-2`, both rewriting `stamps_while`'s readers. `WW-E` follows `LO-2` and
`LO-3` (section 3.1): `TransportTimers::read_due` and the two readers, `drive::lease_deadlines`
and `drive::keepalive_deadlines`, stay its deletes, read after these steps off one word each.

## 5. Targets

| case | now | estimate removed | target of the cell |
|---|---:|---:|---:|
| `pico-api-coop-nostd` | 3,304 | 320 to 580 | at most 2,980 |
| `pico-client-coop-nostd` | 2,042 | 140 to 420 | at most 1,900 |
| `pico-client-coop-nostd-on-use` | 1,992 | 140 to 420 | at most 1,850 |
| `pico-peer-coop` | 2,639 | 140 to 440 | at most 2,500 |

Read with the family's pattern that leaves `release` out (section 0), each target is lower by 158,
50 and 50 B (and the client's in the case placed on use). The two tasks' own work in api, `read_due` less its handshake's tracker and with the
two readers (1,323 B, section 2), is to end at or under zenoh-pico's two tasks and send, 1,191 B;
in client and peer the same reading is made from each case's frames when a step lands, and
recorded in its register row.

The replacement is judged when `LO-1` to `LO-4` have landed: the cell at or under the targets
above, no body of section 4's deletes left beside its replacement, and no RAM more.

## 6. What stays over zenoh-pico, and whose it is

- The executor's part (section 0): `Session::walk_dues` is `WP-1`'s
  (`docs/size/win-design/win-peer.md` 5.1); the session's own due (`left_dues`, `due_inputs`,
  `settle_ledger`) and the rows' words (`DueWord`, `SessionTimers`, `LinkSession::due_ms`) are
  the dues of `docs/size/steps/s1-link-life-owner.md`, whose `S1-4` and `S1R-9` landed. Read
  with `platform`, where zenoh-pico's executor lies, wz is under zenoh-pico in api and over it by
  590 and 944 in client and peer before this replacement.
- The handshake's tracker and the lease's and keep-alive's judges in `read_due`: `WW-E`'s, whose
  chart takes them as its states' delayed sends.
- The `release_*` bodies, 158, 50 and 50 B, until the family's pattern leaves `release` out
  (section 0).

Once `LO-1` to `LO-4` land, the rows of the executor's part still lose, and the register asks a
step or an accept for each; this note files none.

## 7. RAM

No word is added to a link or a session. A link loses `keepalive_armed` (`LO-2`) and
`lease_armed` (`LO-3`), a byte each where the link's layout does not pad them away; the worker's
state takes values of the word the tick's start already has. Static RAM is unchanged: no step adds
a table.

## 8. The tests

| step | test | what it asserts | turned red by |
|---|---|---|---|
| `LO-1` | a KeepAlive leaves behind the batch staged before it, whichever judge sends it | a silent tick and an owed KeepAlive each write the open batch, then one KeepAlive | a judge that writes the frame itself, or a send that does not flush the open batch |
| `LO-2` | `a_keepalive_tick_ends_once` (kept) | two judges of one tick at its end end it once, the second finding the word moved | the word's compare-and-swap replaced by a store |
| `LO-2` | `a_stopped_keepalive_worker_leaves_no_tick_and_sends_nothing` | the stop takes the tick the worker was in, a judge that read it ends nothing, and no judge after sends a KeepAlive | `set_keepalive_armed(false)` leaving the start stamp |
| `LO-2` | `arming_a_running_keepalive_worker_keeps_its_tick` | arming a running worker keeps its tick and deadline; arming a stopped one begins its first tick at the establishment | an arming that writes the first tick over a running one |
| `LO-2` | `the_keepalive_tick_door_writes_a_tick_that_runs` | a start written runs a tick, `None` over a running tick is its first, `None` where no worker runs starts none, the latest start kept below the worker's states | a door that starts a worker for `None`, or whose start leaves the worker stopped |
| `LO-2` | `the_first_keepalive_tick_ends_at_the_establishment` (kept), `a_reopen_clears_every_stamp` (and the worker stopped) | the first tick ends at the establishment; a reopen's clear stops the worker | the first tick read as a start stamp; a clear that leaves the worker |
| `LO-3` | `the_lease_reads_the_stamps_only_while_the_session_is_established` | before the establishment, between a reopen's phase fall and its clear, and after `Established`'s exit the lease reads no deadline; established it does | a reader that does not ask the phase, or `Ended` read as established |
| `LO-3` | `the_lease_duties_move_the_monitor_with_the_phase` | a start with no establishment runs no monitor; the entry runs it and the exit stops it, each re-arming the due | a duty that leaves the held due, or a stop that leaves the session established |
| `LO-3` | `a_reopen_clears_every_stamp` (kept) | a reopen lowers the lease with the stamps | a reopen that leaves the phase standing |
| `LO-4` | `the_earliest_due_passes_over_a_running_job` | jobs due at 10 and 30 read 10; with the first running, 30; all running, `None`; none, `None`; one put back, its next due | a scan that takes `u64::MAX` as a due |

The existing tests of the lease rule (`policy.rs`, `lost_at`), of the keep-alive's judge
(`drive.rs`, `session_actions/bundle_tests.rs`) and of the arming (`wz-runtime-tokio`'s
`session_fsm_coverage`, `session_fsm_lease_deadline`, `session_glue_dispatch`,
`session_keepalive_tx`; `wz-router-core`'s `shed_tests`) stay, reading `lease_armed()` and
`keepalive_armed()` as reads of the phase and of the word, and are run with each step.

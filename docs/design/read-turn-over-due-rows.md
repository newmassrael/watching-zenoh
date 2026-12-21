# One read turn over due rows

Status: in progress, 2026-12-06.

Step E2 of the read turn: E2a and E2b built, E2c not taken, E2d stepped in `face-site-out-of-session-record.md`.
Read against the debug build of the API twin `pico-api-coop-nostd` (t1al-1205, `capability-cost`,
with `.debug_line` and `.debug_info`), which carries the same bodies as the stripped twin at the
same sizes (`session_turn` 7,989, `SessionState::look` 5,940 in both).

## 1. How the bytes were read

- Line ownership: the line table decoded and each address range given to its row's file and line.
  This is the size ledger's rule: a line inlined into another function stays its own file's.
- Inclusive bytes: each `DW_TAG_inlined_subroutine` and out-of-line `DW_TAG_subprogram` with its
  `low_pc`/`high_pc` or `.debug_ranges`, named by its abstract origin. This is the body as
  inlined, its inner inlines included. A sum over nested names counts twice.
- Calls: `call`/`jmp` targets in the disassembly, mapped to the out-of-line bodies.

## 2. What the read turn holds

### 2.1 The out-of-line bodies

| body | B | largest inlined parts | called from |
|---|---:|---|---|
| `session_turn` | 7,989 | `accept_links` 5,073, `run_due_tickers` 2,383 | `end_pass`, `group_read` |
| `SessionState::look` | 5,940 | the link life's `StateLook::look` 5,709 | the face look, `open_links` |
| `pump` | 4,890 | `turn_rows` 2,464, `pump_wait` 1,884, `read_ends` 231 | the read task (`run_body`), `open_besides` |
| `CoopEngine::look` (a face's) | 2,695 | `look_input` 568, `end_closed_facts` 181 | `row_turn` |
| `Core::idle_wait` | 2,645 | `idle_wait_after` 2,172 (the supervisor's `idle_wait` 1,890 inside) | `group_read`, `link_wait` |
| `walk` | 2,599 | `walk_beside` 1,719, `tell_facts` 515 | `pump`, `row_turn` |
| `group_read` | 1,924 | `group_pass` 1,539, `read_ends` 218 | `pump` |
| `fragment_in_face` | 1,805 | `fragment` 1,145 | `dispatch_datagram` |
| `serve_session` | 1,782 | `sweep_gets` 778, `wake_standing_by` 217 | `session_turn` |
| `Core::dues` | 1,125 | the min of five dues | `group_read`, `idle_wait` |
| `Core::left_due_ms` | 1,099 | `quiet_due_ms` 755, `due_inputs` 161 | by address (the hold's due writer) |
| `open_turns` | 905 | | `open_links` |
| `link_wait` | 665 | | `pump`, `open_turns` |
| `walk_dues` | 580 | | `pump`, `group_read`, `open_turns` |
| `end_pass` | 549 | | `pump` |
| `open_besides` | 525 | | `open_links` |

The group's own turn sits beside these: `group_look` 6,166 (`upkeep_group` 1,678, `hold_tx`
1,574) and `step_group` 2,960 (`run` 2,445). Those are the multicast job's (S-D), not the read
turn's.

### 2.2 The supervisor and the face sites (E1, R2)

These are line-owned bytes:

- `faces.rs`: 7,773 B in all. The largest lines are `carry_next` 630, the supervisor's
  `idle_wait` 515, `read_node` 340, `after_let_go` 267, `face_and_row_mut` 264, `moved` 261
  (31 inlined copies), `owing_waits` 189, `place_mut` 180, `place` 173 and `wire` 154.
- `once_rows.rs`: 1,325 B.
- `pump_rows.rs`: 31 B.
- For comparison: `engine.rs` 32,849, `engine/direct.rs` 18,308, `session_tables.rs` 12,166,
  `slot_map.rs` 11,502.

Inclusive copies:

| what | copies | B |
|---|---:|---:|
| `placed` | 27 | 683 |
| `placed` | 11 | 489 |
| `place_mut` | 34 | 825 |
| `place_ref` | 40 | 500 |
| `face_and_row_mut` | 18 | 284 |
| `owing_waits` | 2 | 512 |
| `try_lend` (its closure included) | 5 | 1,464 |
| `carry_next` | 25 | 852 |
| `after_let_go` | 13 | 477 |
| `FaceSite::lend` | 93 | 4,208 |

Judgment of R2 ("`faces` and `once_rows` 15.6K beside `FacePlace`", the size note's E1 row,
-6,000 to -9,000):

- `LinkSupervisor` moved or deleted as a layer frees about 0 B. Its fields are the session's one
  set of ports and counts. Its methods are walks whose bytes are their bodies, inlined where they
  are called.
- The bytes R2 can free are the face site's second holder of a face's link. That is
  `FaceSite`/`FaceAt`/`Wire`, the lend path inlined at 93 sites, and `once_rows`'s lending at the
  open. They go only where the face row's L0 column holds the link under the one lock
  (`session-tasks-system-job-ceilings.md` CP-T2, `u1-one-session-core.md` r3).
- At most 9.1 K is line-owned there. What replaces it is the column's read and one wait over the
  rows (CP-T2's target: 1,500 / 900). So R2 is -4,000 to -6,000 at most, and only with U1 r3's
  record in the row. It is not a step of its own.

E1 as landed instead: `owing_waits` and `write_owed_now` are one body each, and the site's look
after its let go is one body after its fence. The estimate is -0.6 to -0.8 K.

## 3. zenoh-pico's structure

- One executor spins the tasks, each with its wake time in a queue sorted by it
  (`src/runtime/executor.c:104`, `_z_executor_spin`).
- The tasks are:
  - the unicast read task, `src/transport/unicast/read.c:379`; one read is `_zp_unicast_read`
    at :117;
  - the multicast read task, `src/transport/multicast/read.c:81`;
  - the unicast lease, `src/transport/unicast/lease.c:128`, and keep-alive, :172, which end the
    transport through `_zp_unicast_failed_result` (:75);
  - the multicast lease, `src/transport/multicast/lease.c:136`;
  - the client's reopen, `src/net/session.c:554`.
- So zenoh-pico has one read body per transport kind and one spin over every task's due. It has no
  second loop per mode.

## 4. wz's loops today

The rows' read (`pump`) and the group-only read (`group_read`) are two loops. The open's
(`open_turns`) is a third, and the leaders' (`lead_read`, not in the twin) a fourth. Each has
its own:

- wait gathering (`link_wait`, `Core::idle_wait`, `Core::group_receive_ms`);
- read of the rows' dues (`walk_dues`);
- reading of the clock;
- end (`read_ends`, `end_wait`, `session_turn`).

The session's own work is already one entry with one due word (`SessionDue`, served by
`session_turn`). But its due is read by two bodies over overlapping inputs:

- `quiet_due_ms`: the ledger, the ports, `besides_due`, retractions, gossip, the ledger's due,
  the tickers, the ports again;
- `Core::dues`: the gets' deadline, the replays' turns, the tickers, the faces' due, the ports
  again.

## 5. Steps

Each step is its own commit. Each deletes what it replaces and keeps every test.

| step | change | deletes | est. B (twin) | risk |
|---|---|---|---:|---|
| E2a | One loop of the read. The group-only session's read is a pass of `pump` whose walk meets two places at most, the dial role's (no face) and the group's. Its wait is `pump_wait`'s awaited path: where the group is the transport, `link_wait` asks `Core::group_receive_ms` and gathers no wait over the rows; beside links it reads `awaited_alone` as before. | `group_read`, `group_pass` | -1,200 to -1,600 | a group-only read walks two rows and gathers through `link_wait`: the receive's Ir is measured against the merge base |
| E2b | One reading of the session's timers. The tickers' and the refused ports' due is read once with the session's word (`Core::left_dues`, cached by `DueInputs`) and kept beside it; `Core::dues` takes it from there and reads only the gets', the replays' and the faces' itself. The gets stay read from the tables, whose due the ledger only follows. | the second reading of the tickers and the ports in `dues` | -150 to -400 | a timer the cache misses is a wait too long: each input `DueInputs` follows is the word's, as today |
| E2c | Not taken. The open's handshake stays a line of its own (`open_turns`), as zenoh-pico's `_z_unicast_handshake_open` is: nothing is handed out or run before the link is up. Folded into `pump`, a mode argument for the open would eat the saving, as `open_turns` already shares `row_turn`, `link_wait` and the dues' reads. | nothing | 0 | none |
| E2d | The face site's link in the face row's L0 column under the one lock: CP-T2 with U1 r3 | `FaceSite`, `FaceAt`, `Wire`, `LinkSupervisor`'s walks, `once_rows`'s lending | -4,000 to -6,000 | stepped in `face-site-out-of-session-record.md` (F2a, T2-1 to T2-5); none waits on D3-8 |

E2a and E2b come to -1,350 to -2,000. With E2d, -5,350 to -8,000. The coordinator's -6,000 to -10,000
for the read turn holds only with E2d.

The rest of the read turn's 17 K is the work each task does, not a second loop. That is the
accept (`accept_links` 5,073), the link life (`StateLook::look` 5,709) and the tickers
(`run_due_tickers` 2,383). The structure moves none of it. It is a job of the accept (S-F) and of
the life machine.

## 6. Tests each step keeps or adds

- E2a:
  - `tests/group*.rs` and the group read's tests in `engine/direct.rs` unchanged.
  - New: a group-only session's read turns the group row once per pass. It waits in the group's
    receive where the group's half gives one, and on its input where it gives none.
- E2b:
  - `tests/direct_receive.rs` @ `fn a_read_waits_for_the_due_its_faces_hold` unchanged.
  - New: a get's deadline, a ticker and a refused port each bound the wait once the word holds
    them. Each is red if `dues` drops it.

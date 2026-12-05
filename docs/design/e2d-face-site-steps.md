# E2d: the face site out of the session's record, stepped

Status: design, 2026-12-06. Owner: the E-lane (E2d of `e2-one-read-turn.md`, with CP-F2 and CP-T2
of `core-parity-2.md`). Read on the code at the E2b tip and against the debug build of the API
twin `pico-api-coop-nostd` (t1al-1205) that `e2-one-read-turn.md` section 1 reads.

## 1. What CP-F2 and CP-T2 name, against the code

- CP-F2 waits on CP-F1 and U1 K3b. K3b is built (`u1-one-session-core.md` 5.7, S1a), and S1 is
  closed (5.13). What CP-F2 names that the code still holds:
  - `Tickers` (`engine/ticker.rs`), a table of the engine's half (`EngineHalf::tickers`), run by
    `CoopEngine::run_due_tickers` in the session's turn;
  - "the pump's second and third records of a face": the session's record of a face holds a handle
    on the face's send place (`Face::link`, `Link::Wire(DirectWire)`, where `DirectWire` is
    `FaceAt`), and `LinkSupervisor` reads each face's link through that handle. Those are
    CP-T2's deletions too; they are stepped once, below (T2-1 to T2-4).
  - `look`, `walk` and `close` at section 1.8's ceilings: the bodies are the accept and the
    link's life (`e2-one-read-turn.md` section 5), not a second record. Not stepped here.
- CP-T2 deletes `LinkSupervisor`, `FaceSite`, `FaceAt` and `Wire`. Today:
  - `DirectFace` (`engine/direct.rs`), the row of the engine's face table, holds the send place
    (`site`, a `FaceSite`), the read column, the end flags. One per place.
  - The session's record (`engine.rs` @ `struct Face<`) lies in the session's face table at the
    same place and holds `FaceAt`: a pointer to the row's `site`, the end, the link's input and
    room waits, its count. It is made once, where a link is placed (`engine/direct.rs` @
    `FaceAt::new(&face.site`).
  - `LinkSupervisor` (`wz-runtime-coop/src/faces.rs`) is generic over the record
    (`FaceRecord`) and the table (`FacePlaces`). Its walks reach a face's link as
    `place.face.link().wire()`, that is, through `FaceAt` to the row's site.
  - So the facts of a face's link have two readers' paths: the engine's own walks of its rows
    (`faces_hold_input`, the walk of `site.facts().owes_write()`), and the supervisor's through
    the record. The input wait is held twice in a threads build (`FaceAt::input` and the read
    column's `input_on`).
  - `Wire<S, E, N>` is the session half, end and link handle a placed link's parts carry
    (`TransportState::place_wire`), held in the site.

## 2. The bytes (API twin, `faces.rs` line-owned 7,773 B)

| block | B |
|---|---:|
| `LinkSupervisor`'s methods | 3,063 |
| `FaceSite` (lend, carry, placing) | 1,293 |
| `FacePlaces` for the table, `TablePlace` | 971 |
| `DialEndpoint`, `EndpointTexts`, `Dial` | 420 |
| `Link` | 217 |
| `FaceAt` and its `FaceSession`, `FaceWire`, `LendsSession` | 191 |
| `SiteFacts`, `ReadFacts` | 205 |
| `WaitRoom`, `IdleWait` | 336 |
| `Wire` | 24 |
| the rest (lines of no named body) | 816 |

Inclusive, as inlined: the supervisor's `idle_wait` 1,890 (in `Core::idle_wait` 2,645),
`owing_waits` 512 (2 copies), `write_owed_now` about 340, `seen` 285 and more,
`FaceSite::lend` 4,208 (93 sites), `try_lend` 1,464 (5 copies), `carry_next` 852 (25 copies),
`after_let_go` 477 (13 copies). The tickers: `ticker.rs` 695 B line-owned, `run_due_tickers`
2,383 inclusive in `session_turn`.

## 3. Steps

Each step is one commit, deletes what it replaces and keeps every test. "CP-F2" and "D3-8" say
whether the step waits on either; a step that edits a line the other lane edits says so as a
conflict, not a wait.

| step | change | deletes | CP-F2 | D3-8 | est. B, api twin |
|---|---|---|---|---|---:|
| **F2a** (built: `wz_session_core::periodic_jobs`) | One holder of a periodic job's due: the job table is a relation of the session core (`wz_session_core`), owned by the session state; the session's due reads its earliest due with the other timers (`Core::left_dues`), cached by the relation's change count | `engine/ticker.rs`, `EngineHalf::tickers`, the engine's table type | is CP-F2 | none: the port's `Tickers` trait stays, its impl calls the relation; D3-8 deletes the impl | 0 to -400 |
| **T2-1** (T2-1a built: the session's second look at the faces' held input goes) | The waits of a face's link are its row's: the input and room waits are written in the row where the link is placed; the read's wait, `seen`, `links_moved`, `holds_input`, `owes_write`, `write_owed_now` and `owing_waits` walk the engine's rows; the supervisor gathers its ports' waits alone | those walks of `LinkSupervisor`; `FaceAt::input`, `room`; `FaceWire::input_wait`, `room_wait`, `holds_input`, `owes_write`, `write_owed_now`, `look` | none | none | -100 to -300: the walks move, they do not go (6) |
| **T2-2** | The record holds no link handle: `Link::Wire` carries nothing, and every read of the record's wire is a read of the row at the same place | `FaceAt` with its `FaceSession`, `FaceWire`, `LendsSession` impls; `OnWire`, `ActOn`, `LendInto`; `FaceRecord::Wire` and `up` | none | conflict: the record's `link` field, beside the fields D3-8 moves | -500 to -1,200 |
| **T2-3** | A placed link's parts hold its session half, end and handle as fields | `Wire`, `WireOver` | none | none | -50 to -200 |
| **T2-4** | What the supervisor still keeps (ports, the dial's bookkeeping, face ids, the move and generation counts, the tie and admission) is the transport state's, over the engine's one face table | `LinkSupervisor`, `FaceRecord`, `FacePlaces` as traits generic over the record | none | none | 0 to -300 |
| **T2-5** | Where a face's send place is no lock of its own (`wz_one_send_place`, `wz_dial_alone`), it is a column of the row under the session's lock; the next-change carry stays only where another holder can hold the place across the session's lock | `FaceSite`'s carry and its placing guard in those forms | none | none | 0 in the API twin (6); the client's look at the carry alone |

Sum, as first written: -2,850 to -6,600, against `e2-one-read-turn.md`'s -4,000 to -6,000 for E2d.
Read to the line (section 6), the API twin's sum is -300 to -1,500.

Order: F2a (the coordinator's order), then T2-1, T2-2, T2-3, T2-4, T2-5. No step waits on D3-8:
D3-8 moves the record's `replay` and `facts` and deletes the engine's trait impls; T2-2 touches
the same record's `link` field, so whichever lands second is rebased on the other.

## 4. What each step must keep, and the tests

- F2a: `tests/ticker.rs` unchanged, with
  `the_sessions_dues_end_at_the_next_jobs_time`; the relation's tests move with it (a full table
  refuses and hands the job back, a job stopped while it runs keeps its row until its runner lets
  it go, a close finds a running job's row standing), as tests of the core.
- T2-1: `tests/direct_receive.rs` @ `fn a_read_waits_for_the_due_its_faces_hold`,
  `tests/listen.rs`, `engine/room_wait.rs`'s tests unchanged. New: a wait gathered over two
  placed faces and a port names each face's input once and the port's once, a face whose row is
  lent none; a face whose link owes a write is waited on for room.
- T2-2: `tests/one_face.rs`, `tests/listen.rs` unchanged; `faces.rs`'s tests of `FaceAt`
  rewritten over the row's site, not deleted: a close asked while a send holds the place is told
  once as it lets go; a link's facts read with no lend of its place.
- T2-3: the transport's placing tests unchanged.
- T2-4: every test of `faces.rs` that builds a supervisor, over the transport state.
- T2-5: a send held across a read that closes the link on one thread writes nothing after the
  close; the carry's tests kept in the forms that keep it.

## 5. Risks

- T2-1 moves the read's wait gathering from `Core` to the engine, which holds the rows: the
  read's Ir is measured against the merge base, as E2a's was.
- T2-5 depends on whether a nested call on one thread can find the place held (a blocking send's
  wait for room that reads). Read to the line before it is written; if the carry is needed there,
  the step is dropped and the estimate goes with it.
- F2a's bytes are small: its worth is the one holder of the job's due, which D3-6 and D3-8 then
  name as an entity kind.

## 6. Read to the line (2026-12-06)

- **The API twin's form.** Its send places are `FaceSite<LinksLent<Confined<UnderFaceLocks>>>`
  (the twin's symbols at the E2a tip): a `threads` build with the faces' own locks
  (`wz_face_places`), where a read steps a face beside sends of other threads. Each face's place
  is a lock of its own by the form's design, and its next change (`carry_next`, `after_let_go`)
  is what lets the session close or let go of a link a send holds. "The link under the one lock"
  is the `wz_one_lock` form, which the twin is not. So T2-5 frees nothing in the twin: the lend
  path's 4,208 B are the per-face lock the form chose. In the client (one thread,
  `wz_dial_alone`, a flag) `after_let_go` already compiles to nothing, and what is left is the
  inline look at the change byte.
- **T2-1.** The supervisor's walks read the facts the face's read told its site
  (`SiteFacts`) through `FaceAt`, and the input and room waits `FaceAt` alone holds. Walking the
  engine's rows instead moves the gathering, which stays. `seen`'s and `links_moved`'s walks of
  the faces compile to nothing for the direct engine already: `FaceAt` keeps the provided
  `input_seen`, which does nothing. What was there twice is gone in T2-1a: the session's second
  look at the faces' held input, under its lock, after the read had looked at the same words on
  the rows (`CoopEngine::faces_hold_input`).
- **T2-2.** `FaceAt` stands because the session's state (`Core`) does not reach the engine's
  rows: each record holds a pointer to its row's site. Its deletion is one reach of the rows from
  the session's state and the 15 reads of a record's wire; its bytes are `FaceAt`'s own (191
  line-owned) and the trait's plumbing.
- **R1 (D8.3, `face` beside `face_table`).** Not two stores of places. `face_table` holds the
  places; `wz_session_core::face` holds none. It is the plain-value report of a link
  (`FaceLinkRow`, texts by handle) and its copy across the lock (`LinkTexts::copied`, one
  instance, 1,657 B in the twin; the module's out-of-line bodies are 2,357 B there, against the
  6,503 B read at an older point that still held `drive_link`). Every row is read from the
  places already (`engine/told.rs`: `place.up.names`, `place.told`). A change told to watchers
  is read with the session's lock let go of, so its copy stays. A door's read of the faces
  (`face_link_at`, `announced_face_link_at`) could write its locators under the hold instead
  of copying them; that changes the port's `face_link_at` answer, so it is D3-8's to take, and
  is worth at most the copy's share of those two reads.

## 7. The twin's form against zenoh-pico's contract (2026-12-06)

The twin's per-face send places do not come from zenoh-pico's preset. They come from the owner's
ruling of 2026-12-01 (`u1-one-session-core.md` 3.8, `d6-one-lock.md` 4.4 and 10), which
rejected one transport-wide send lock for its head-of-line blocking across faces. zenoh-pico
1.10.2 (`vendor/zenoh-pico`), multi-threaded arm:

| observation | zenoh-pico | one lock (`wz_one_lock`) | face places (`wz_face_places`) |
|---|---|---|---|
| two threads send | a peer's sends share one write buffer and one `_mutex_tx` (`src/transport/common/tx.c` @ `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, &curr_peer->_socket);`), under `_mutex_peer` too (`tx.c` @ `_z_transport_peer_mutex_lock(ztc);`): every send is serial | serial under the session's lock | serial per face |
| a send while the read runs | the read holds `_mutex_peer` across every peer's processing and its callbacks (`src/transport/unicast/read.c` @ `static z_result_t _zp_unicast_process_peer_event`) | waits for one step of a link; the lock is let go while a record is handed out (`tests/one_lock.rs`) | waits only on the same face's place |
| a close beside a send | the close is sent under `_mutex_tx` (`tx.c` @ `_z_transport_tx_mutex_lock(ztc, true);`) | the place is a flag no thread holds past the session's lock | the change is left in the place's next word and carried by its holder (`faces.rs` @ `fn carry_next`, `fn after_let_go`): 3.8 (b)'s "written in the face's row, read by its next writer" |
| a droppable send that finds the place held | dropped for every peer (`tx.c` @ `cong_ctrl == Z_CONGESTION_CONTROL_BLOCK`; `contract-switches.md` C31) | `wz_behind_waiters` | `wz_behind_waiters` |

Both forms keep what zenoh-pico shows a program; the face places add isolation between faces. The
form is chosen by the target, not by a feature (`build.rs` @ `let one_lock = threads && !face_locks;`,
`fn face_locks`; `src/form.rs` @ `type SessionLock = Confined<UnderFaceLocks>;`): a host
with its lock and 8- and 64-bit atomics takes the face places, an image the one lock
(`d6-one-lock.md` 11). The twin is the host twin of the Windows release library
(`scripts/lib/capability_cost_gate.py` module doc), so it measures the form the release ships.

Taking the one lock for the twin would undo the ruling, measure a form the release does not ship
unless the release moved too, turn off `wz_plans`, `wz_finals_kept`, `wz_leaders` and
`wz_transmit_hold` with their tests, and make a program's call wait for the read's step. The
bodies the face places alone keep, read but not measured: `engine/plan.rs` 1,722 line-owned, the
lend path 4,208 inclusive (a flag's try in the one-lock form), the carry 1,329: -3,000 to -6,000
in all. That is the price of the isolation, not a duplicate: it is not taken for bytes.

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
| **T2-3** (built: 9) | A placed link's parts hold its session half and its handle as fields; its end is the row's (`SiteRow::end`) and its waits the record's (`PlacedLink`), so the parts keep neither | `Wire`, `WireOver`, `TaskEnd`, the entries of `LinkReadiness` no place reads | none | none | -50 to -200 |
| **T2-4** (withdrawn: 9) | What the supervisor still keeps (ports, the dial's bookkeeping, face ids, the move and generation counts, the tie and admission) is the transport state's, over the engine's one face table | `LinkSupervisor`, `FaceRecord`, `FacePlaces` as traits generic over the record | none | none | 0 to -300 |
| **T2-5** (built: 9) | Where a face's send place is no lock of its own (the one-lock form, and one thread), no change of it is asked inside a hold, so it keeps none (`UnnestedFlag`); the next-change carry stays where another holder can hold the place across the session's lock: the faces' own locks, and one thread over the program's transport, whose calls a send runs inside its hold (`wz_place_carries`) | `FaceSite`'s carry in those forms | none | none | 0 in the API twin (6); the client's look at the carry alone |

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
- T2-4: every test of `faces.rs` that builds a supervisor, as it stands (9).
- T2-5: a send held across a read that closes the link on one thread writes nothing after the
  close; the carry's tests kept in the forms that keep it.

## 5. Risks

- T2-1 moves the read's wait gathering from `Core` to the engine, which holds the rows: the
  read's Ir is measured against the merge base, as E2a's was.
- T2-5 depends on whether a nested call on one thread can find the place held. Read to the line: a
  blocking send lets go of the place for its wait for room, so no read nests inside a hold; a send
  over the program's transport (`app-transport`) runs the program's `send` inside its hold, where
  a close made from it finds the place held, and that build keeps the carry.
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
unless the release moved too, turn off `wz_plans`, `wz_leaders` and `wz_transmit_hold`
with their tests, and make a program's call wait for the read's step. The
bodies the face places alone keep, read but not measured: `engine/plan.rs` 1,722 line-owned, the
lend path 4,208 inclusive (a flag's try in the one-lock form), the carry 1,329: -3,000 to -6,000
in all. That is the price of the isolation, not a duplicate: it is not taken for bytes.

## 8. T2-2 with T2-4: one record of a face (design, 2026-12-06)

The coordinator chose (a): the face has one record, the engine's row, and the supervisor's walks
read the rows. What moves, what goes, how the tests change, the lock order each step keeps.

### 8.1 What stands today

- The session's record (`engine.rs` @ `struct Face<`) holds `Link::Wire(FaceAt)`, made where
  a link is placed (`engine/direct.rs` @ `let wire = unsafe { FaceAt::new(&face.site,
  face.end_handle(), input, room) };`). `FaceAt` keeps a raw pointer to the row's site, the
  row's end handle, a copy of the link's input and room waits and its count.
- The supervisor reads it through `FaceRecord::Wire` (`place.face.link().wire()`) in
  `idle_wait`, `seen`, `links_moved`, `owing_waits`, `write_owed_now`, `read_node` and the
  close and abort walks (`faces.rs` 3557 to 4482); the engine reads it in `told.rs` (lost
  frames, a row's link), `replay.rs` (four sites) and `engine.rs` (four sites), and sends
  through it (`LendsSession`, `engine.rs` @ `wire: &direct::DirectWire<L, C, Abi>,`).
- The copy of the waits is why `FaceAt` exists beside the row: the row's own `input_on` lies
  in the read slot (`slot.rx_mut().input_on`), which a walk under the session's lock may not
  take.

### 8.2 The structure

- **The record reaches the row through one handle.** `PlacedLink` keeps a handle on the row
  the link was placed from (`PlacedLink::new`, unsafe, called at the engine's one placing,
  `CoopEngine::place_link_session`, where the reason the row outlives the handle is stated in
  order). The design first had the walks find the row by the face's place (`FaceWires::wire`
  read off the engine's table of rows). Measured, that cannot reach the base: every read of a
  link then carries the rows' handle, the place and the row's lookup, against the one load of
  a handle the record kept before, and those reads are most of the bodies that grew (8.7). One
  handle where `FaceAt` kept two (the site and the end, both now read off the row) is the
  record's whole cost of reaching the row.
- **A walk reads a link off the record alone.** What the record keeps of a placed link reads
  as its wire (`PlacedWire`, `Link::wire`, `FaceRecord::up_wire`): `PlacedLink` answers with
  a view of its row, a record whose link lies in it (the test doubles' `TestWire`,
  `ApartWire`) with the link. No walk takes a value beside the table (`FacePlaces`).
  Measured: the door the design first had, `&impl FaceWires` handed to each walk, is a word
  in the walk's iterator even where it names nothing, which the walk's out-of-line step
  (`Held::next`) keeps in memory: 21 B in `put_on_links` alone (8.7).
- **`FaceAt` becomes the view, not a holder.** `SiteWire<'a, R>` holds `&'a PlacedLink<R>`,
  one register, and reads the place and the end off the row (`SiteRow`, which `DirectFace`
  implements). `FaceAt`'s impls of `FaceSession`, `FaceWire` and `LendsSession`, and
  `lend_wire`/`OnWire`/`ActOn`/`LendInto`, move onto it unchanged, since they are the
  sends' try of the place. Nothing of it is stored.
- **The record keeps what the session owns of the link.** `Link::Wire(W)` becomes
  `Link::Placed(PlacedLink)`. `PlacedLink` holds the row's handle, the input and room waits
  and the count, written by the placing under the session's lock as `FaceAt::new` wrote them.
  The handle goes with the record's link: a link let go of or placed over takes it, and a link
  placed again is placed from the same row
  (`a_link_placed_again_reads_its_own_row_and_not_the_last`).
- **`FaceRecord::Wire` goes**, and with it the record's second view of the link. What stays of
  `FaceRecord` is the face's id, life, dial and told mark, which are the session's state.
  T2-4 then reads what the supervisor keeps (ports, dial bookkeeping, face ids, the move and
  generation counts, the tie and admission) as the transport state's. Whether the supervisor
  leaves `wz-runtime-coop` for the engine, with its tests, is decided on T2-2's measurement,
  not here: it stays where it is (9).

### 8.3 Steps, each a commit measured against its parent (api, nostd, pdef at or under)

| step | change | deletes |
|---|---|---|
| T2-2a | `FaceWires` and `SiteWire`; the walks take `&impl FaceWires`; the engine answers from its rows and the record's `PlacedLink`; the test harness answers from its records' wires, so no test changes | the walks' reads of `place.face.link().wire()` |
| T2-2b | the engine's own reads and sends (`told.rs`, `replay.rs`, `engine.rs`) go through the rows' `SiteWire` | `DirectWire` in the engine |
| T2-2c | `Link::Placed(PlacedLink)`; `FaceRecord::Wire` goes; the test doubles move their wires into the harness (8.4) | `FaceAt`'s storage, its `unsafe fn new`, `FaceRecord::Wire`, `Link<W, D>`'s `W` |
| T2-4 (withdrawn: 9) | the supervisor's state as the transport state's (2.4 of this note's table) | `FaceRecord` as a trait of the wire; `LinkSupervisor`'s generic record where the measurement says it pays |

### 8.4 The test doubles

- `TestFace`, `ApartFace` and `SiteFace` (`faces.rs` tests) hold `Link::Placed` and no wire.
  Each harness (`Supervised`, the apart harness) keeps a column of wires by place
  (`Vec<Option<W>>`) and implements `FaceWires` over it. A helper `place_wire(at, wire)` puts
  the record's `Link::Placed` and the column's wire in one call, so the about 30 call sites of
  `put_link(at, Link::Wire(..))` and `link: Link::Wire(..)` stay one line each.
- `TestWire` and `ApartWire` keep their `FaceSession`/`FaceWire` impls; they are the view
  type of the harness (`type Wire<'a> = &'a TestWire`).
- `FaceAt`'s own tests (`SiteFace`, `faces.rs` 6962 to 7141) test `SiteWire` over a
  `FaceSite`: a close asked while a send holds the place is told once as it lets go; a link's
  facts are read with no lend of the place. They are kept, not deleted.
- The engine's tests (`tests/one_face.rs`, `tests/listen.rs`, `tests/direct_receive.rs`,
  `tests/congestion.rs`) run unchanged.

### 8.5 Risks, the lock order first

- **What a walk under the session's lock reads of a row.** Only atomics (`SiteFacts`, the end
  flags), the row's fixed fields and a try of the site that waits for nothing, as `FaceAt` does
  today. It never takes the row's read slot (`StateLock`), which a reader holds without the
  session's lock: that is why the waits move from the slot's copy to the record's
  `PlacedLink`. The order stays send place, then the session's lock; a walk tries the place and
  never waits on it.
- **The rows' life.** `direct` is dropped before the session's state. Today `FaceAt` relies on
  its safety contract that the state reaches the site only while the engine stands. With the
  rows handed by reference, a walk without the engine does not compile. The close path
  (`let_go_link`, the close's `take_all`) is read for a walk made after `direct` goes.
- **A callback on the read task.** It takes the session's lock while its own thread lends the
  row's site, and a walk then tries the site and finds it held, as today. The view changes
  nothing there; `tests/one_lock.rs` and `listen_host` are its tests.
- **Group places.** They hold no face record (`FaceKind`), and `FaceWires` answers `None`
  for them as the record does now.
- **Bytes.** The view is made at each read instead of loaded from the record, so T2-2a may cost
  a few bytes before T2-2c takes the storage; if T2-2a alone measures above its parent, T2-2a and
  T2-2b land as one commit. The faces' repeated bodies the size lane read
  (`try_lend`/`lend_wire` 7+4 hosts, `owing_waits`, `write_owed_now`, the `carry_next` field
  reads) are taken where these steps rewrite their callers, not as steps of their own.

### 8.6 As built (T2-2, one commit)

What the build changed of 8.2 to 8.4, read off the compiler:

- **T2-2a to T2-2c are one commit.** Once the record keeps `PlacedLink`, every read of the
  engine's (`told.rs`, `replay.rs`, `gossip.rs`, `engine.rs`) goes through the rows at
  once; there is no state between where the record holds a wire and a walk reads the rows.
- **The wire is read off the record's link field.** `Link::wire` borrows that field alone, so
  a replay's cursor moves beside the view (`fan_out`, `exclude_refused_now`), which a read
  over the whole record would refuse.
- **The engine reads its rows through one handle, not a borrow.** As first built,
  `direct::RowWires` held a pointer to `CoopEngine::direct`, written once at the open, and
  found each row by its place. The state's walks run where only the session's guard is in hand
  (`Core`'s methods), so no borrow proves the rows outlive a read: the safety contract stays.
  Since the measurement (8.7) it is the record's handle on its row instead, one contract at the
  engine's one placing (8.2), and `RowWires` is gone.
- **The test doubles keep their wires in their records.** `Placed = TestWire` or
  `ApartWire`, each its own `PlacedWire` (the record's link is its wire, `&W` the view), so no
  test's `put_link` changed but the variant's name. `SiteFace` reads through `SiteRows`, one
  site and its end: the engine's shape, of one row. `FaceAt`'s own tests test `SiteWire` over
  a `PlacedLink`.
- **Also gone:** `HeldLink`, `TransportFaces::Wire`, and `push_face`'s link parameter, which
  every caller passed `Link::Idle`. `PlacedLink::room_wait` serves the one record read that
  needs no wire (the room a publish holds as a link comes up).

### 8.7 The bytes of T2-2 as measured, and what took them

Measured by the main session against the merge base `428584e0db` (nm, text):

| tip | nostd | pdef | api |
|---|---:|---:|---:|
| `d5205196f8` (8.6) | +407 | +1,523 | +1,634 |
| `20a40d9ec2` (the row read out of line) | +407 | +958 | +582 |
| `25f7bd2f44` (a view of two handles) | +1,217 | +798 | +509 |
| `7562993e02` (the one row named with no test) | +1,203 | +798 | +509 |
| `3e925ea266` (the record's handle on its row) | +31 | -348 | -388 |
| `563dd46584` (the lend on the record, no field for the wires) | +5 | -339 | -446 |

Read off the api image's disassembly (`read_node`, `link_to_node`, `up_wire`):

- **The row lookup was inlined at every read.** Where the record kept `FaceAt`, a read loaded
  the site's pointer from the record (one load). Through the rows, each read checks the place
  against the rows' count, reads the row's made mark and multiplies the place by the row's
  stride (0xca0 in the api twin), about 35 bytes, inlined at 46 places against 32 before (the
  engine's own `self.direct.get(at)` included). `RowStore::row` of the two tables whose rows
  are made at first use (`LentOnceRows`, `OnceRows`) is one body now; a store of one row
  (`[R; 1]`, no `listen` or `group`) keeps its `at == 0` inline.
- **The view was three handles.** `SiteWire` held the site, the end and the record's keep;
  `up_wire` and `answer_wire` handed it back through memory and every `&wire` wrote three
  words to the stack. It holds the row and the record's keep now: the row gives the place and
  the end (`SiteRow`, which `DirectFace` implements), and a view goes in two registers.
- **nostd** moved by neither: its rows are one, so its +407 is read off its own image. There
  the one-row store's read of a place tested `at == 0` at every step of a walk, and with the
  walk's place out of the compiler's sight (`Iterator::next` out of line) the test split
  `link_wait` and `end_links` into two copies of their walk each (`7562993e02` names the
  one row with no test).
- **What stays by place costs at every read.** In the api image of `25f7bd2f44` the bodies that
  grew are the reads of a link (`put_on_faces` +133, `look` +161, `up_wire` +94,
  `session_turn` +83, `write_plan` +77, `mark_faces_up` +72), and what the deletions gave back
  is about 600 bytes (`pump` -167, `put_on_group_rows` -107, `open_links` -98, `push_face`
  -85). `up_wire` reads the record and returns one word at the base (157 bytes); by place it
  loads the rows' handle, calls the row's read with the place and returns two words (251
  bytes). So the record keeps one handle on its row (8.2).
- **A door value beside the table is a word in every walk.** In the nostd image of
  `563dd46584` `put_on_links` is +25: its two walks (`write_owed_now`, `owing_waits`) keep a
  fifth word after `Held`'s four on the stack (`movq $0x1`, the address of the empty
  `PlacedRows`), as the closure that read the link through it is part of the iterator
  whose step is out of line. The wire is read off the record since (8.2).

### 8.8 T2-4 and the one tell, in order

The one tell is one body owned by these E lanes: A6 (`api-one-body-per-job.md` 3.1, one walk
tells a face or a group what the tables hold), L3P E2 (`l3-parity.md` 7, the groups' asks and
retractions through it), entity-machine E1 (`entity-machine.md` 5, one `LentDeclaration` sent
once) and CP-B1 (`core-parity-2.md`, announce, retract and replay one walk of the face rows over
`&mut dyn SendTo`). zenoh-pico's form is one body for the replay to a new peer and the answer
to an Interest (`interest.c` 194: four walks and the final).

1. **T2-2**, at or under its parent in api, nostd and pdef (8.7): every read of a face's link
   is read off its record (`PlacedWire`).
2. **The one tell**, where its own prerequisites stand (CP-B1: U1 K4 and L3 E1). It reads each
   face through the rows' view that step 1 made and nothing of the supervisor's state that T2-4
   would have moved. It is the larger cut (the api twin's
   `engine::replay` 13,384 B and `engine::registry` 5,611 B by module, before the reading
   that separates `told`, `faces_added` and `pinned`). The groups' part (L3P E2) follows U1 S2,
   as `l3-parity.md` orders it.
3. **T2-4**, the supervisor's state as the transport state's, is withdrawn (9), so the tell waits
   on nothing of this note.

Not decided here: whether the ownership form of U1 T4 lets the plan path (`wz_plans`, where
most of the replay's large bodies are) go. The tell is written over the plan's decide and write
as they stand.

## 9. T2-3 to T2-5 as they ended (2026-12-11)

| step | how it ended | nostd | api | pdef |
|---|---|---:|---:|---:|
| T2-3 | built, `07002efb90` | -151 | -43 | not read |
| T2-4 | withdrawn | | | |
| T2-5 | built, `6da36ff621` | -227 | 0 | 0 |

- **T2-3.** The parts hold the link's session half and its handle and nothing else: the end of the
  link's session is the row's (`SiteRow::end`) and the waits the record's (`PlacedLink`), each
  with one holder, so `faces::Wire`, which held a second of both, is gone. The parts holding the
  end and the waits too, as section 3 first put it, would keep those second holders.
- **T2-4.** The supervisor's state stays its own, and the layer with it:
  - Each image makes one supervisor. `FaceRecord` has one impl outside the tests (the engine's
    `Face`) and `FacePlaces` one (`FaceTable`), so the generics copy no body, and the
    methods' bytes are their walks, inlined where they are called (`e2-one-read-turn.md` 2.2:
    the layer moved or deleted frees about 0 B).
  - The transport state's calls on the supervisor join its own state to the supervisor's (the
    endpoints' texts, the statements of a link, the refusals, the groups), so each body stays
    whole wherever the fields lie. Two did not, `listens` and `idle_wait`, passing their
    arguments on: the engine makes those calls of the supervisor itself.
  - The tests of `faces.rs` drive the supervisor over records of their own with no engine, and in
    builds without `reassembly`, which the transport state is not built without. Over the
    transport state each would name every type of a `TransportFaces`.
  - `TransportSession` and the `Session` type of `TransportFaces`, which nothing read, are gone.
- **T2-5.** The place stays a place, as one holder at a time still has to be told from none; what
  goes is the word that keeps a change for the holder. The read steps a face under its read
  slot and holds the send place for a send alone, so a link it loses is let go of with the send
  place free.

# One session core: the cooperative engine collapsed into L3 (lane U1)

Status: design, 2026-11-29, on the integration base `142c86b033` (int-1129b). Step U1 of the byte plan
for `pico-api-coop-nostd` (the twin) under zenoh-pico's 280,287 B: the structure no lane had designed,
the critical path of the plan (its sections 5.2 and 7) and an estimated -85,000 B (sessions about
-74,000, driver about -8,000). It applies `docs/c-abi-architecture.md` P1 (one fact, one owner), P2
(sans-I/O core, drivers outside), P3 (region memory, slot maps), P5 (static composition), P7 (the C ABI a
façade) and P11 (a callback's life a property of its row), and `twin-budget.md` section 3.0's L3 row
("one session, every face a row; entities and gets are rows, the kind is data; one receive walk, one
sink, one transmit walk"). Nothing here was built or measured by this lane; every figure is the
explain run of the lane base `1a462b7ffa` (`plan.md` section 0) or an estimate named as one.

## 1. Readings

| holder | owner (explain, base `1a462b7ffa`, twin, bytes of the area) | what it holds of a face, an entity, a get |
|---|---|---|
| the port | `wz_capi_port` 6,071 over doors and sessions, `wz_capi_port::lodge` 2,558 | the engine re-described as a trait (`SessionEngine`, which is `SessionApi` since `5589d79313`; `SessionDrive`, `KeyHolds`, `Tickers`), the counted places objects are lodged in |
| the cooperative engine | `wz_capi_coop::engine` 37,466, `::direct` 21,401, `::registry` 5,672 (7,662 whole), `wz_capi_coop::arena` 3,349, `told`/`replay`/`pinned` 5,821, `ticker` 1,958 | each face's read slot and send place (`DirectFace`, `DirectSlot`), each face's tables (`FaceTables`), the open's lend (`lend_session`, `assemble`, `Registry::init_at`), one body per door |
| the session core's tables | `session_tables` 15,058, `slot_map` 12,717, `row_pool` 8,333, `key_arena` 4,293, `face` 5,605, `id_map` 595; `bounded` 14,732 in language | the entity and get rows, the peers' relations, the keys |
| zenoh-pico | the whole session job 40,129 (`session.c`, `interest.c`, `primitives.c`, `utils.h`, `liveliness.c`) | one `_z_session_t`, its intmaps and lists |

The bodies that are the three holders' seams, whole (every area): `CoopEngine::read_faces` 15,651,
`declare_entity_on_wire` 9,645, the told closure 8,466, `drive_link` 7,901, `open_links` 5,650,
`get_on_wire` 5,456, `assemble` 5,021, `Registry::init_at` 4,892, `hand_lent_reply` 4,780,
`lend_session` 4,354, `<CoopEngine as SessionDrive>::close` 3,874, `face_turn` 3,862. zenoh-pico's
`_zp_unicast_read`, `_z_unicast_process_messages`, `_z_open` and `_z_session_close` are 1,461 together.

## 2. One fact, its holders today

| fact | holders today (file @ item) | owner after U1 |
|---|---|---|
| a face's life (where its link stands: dialling, handshake, up, departing, backoff) | the face's record in L0's supervisor (`wz-runtime-coop/src/faces.rs` @ `pub struct LinkSupervisor`, its record's `life: UnicastLink`), reached by the engine through `core.transport.links.face_mut(at)` (`engine/direct.rs` @ `fn drive_link(`) | the face row's `life` column |
| when a face is next due | `DirectSlot::life_due_us`, `pump_due_us`, `DirectFace::due_us` (`engine/direct.rs`), `Core::link_due_us` (`engine.rs`) | the face row's `due_us`; the core's `due_us()` reads the earliest |
| whether a face rests, holds a face, holds a group | `DirectFace::rests`, `holds_face`, `holds_group` atomics | the face row's `kind` and `rests` |
| what a face's peer declared | `FaceTables::peer` (`engine/registry.rs` @ `pub(super) struct FaceTables`), rows in the peers' pools on `slot_map::ChainSlots` (rowstore RS3) | chain heads in the face row; the rows stay the pools' |
| the gets pending on a face | `FaceTables::gets` (`Requesters` or `Gets` per face), the get's own row in `SessionTables::pending_gets` | the get's row, its legs a relation chained by face |
| a face's reassembly | `DirectSlot::router` (`SessionReassembly`), the chains in the session's `ChainSource` | the face row's chain head (L2's column) |
| a face's link session (L2: sn, batches, its actions) | the pump in `DirectSlot::pump` and the dispatch `DirectSlot::records`, built by `place_link_session` in the slot's place | L2's per-face transport value, a column of the face row (TR6's form) |
| a face's send place, its link driver, its dial | `DirectFace::site` (`FaceSite`), `FaceAt` in the supervisor's `Link::Wire`, `DirectSlot::opened` | L0's column of the same row (the pump's), no protocol fact |
| an entity (subscriber, queryable, token, liveliness subscriber, write filter, matching listener) | `SessionTables`'s rows (H1 to H5, H9 of `arch-l3-rows.md` gone); the registry around them (`RegistryOf`, `App = SlotObserverOf<CoopSinks, ..>`, H6); the port's declare and undeclare per kind (`wz-capi-port/src/engine.rs` @ `fn declare_subscriber_on_wire(` and six more) | the entity row; one declare and one undeclare in the core |
| a get | `SessionTables::pending_gets`, `FaceTables::gets` per face (H7's rest), `CoopEngine::get_on_wire` | the get row and its legs |
| a key | `KeyexprRow` rows, their bytes in the key arena | unchanged: the key arena is the bytes column of the rows that name keys |
| the open's plan | `ArenaPlan` and `OpenPlan` (`arena.rs`), `lend_session`, `assemble`, `Registry::init_at` and `lend_rows`, `adding::SpareSets`, `DirectFaces::lent_in`/`made_at` | one const region plan |
| the session as an ABI sees it | `SessionEngine` (65 methods at this reading; the trait is `SessionApi` since `5589d79313`) and `SessionDrive` (11) implemented by `CoopEngine` (`engine.rs` @ `impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> SessionApi`) | inherent methods of the core behind the session's one lock |

A face therefore has four holders (the supervisor's record, the engine's face, the registry's set,
the link session in the slot) where zenoh-pico has one `_z_transport_peer_unicast_t` in its session's
transport.

## 3. The target

### 3.1 The layers after U1

```
L4  doors (wz-capi-pico)        validate, handle to row, one call of the core, one table of codes
L3  the session core            face rows, entity rows, get rows, the peers' relations, keys;
    (wz-session-core,           one step over the face rows; one declare, one undeclare, one put,
     session_state)             one get; the deliveries' pins
L2  per-face transport value    sn, batches, reassembly, the link's machine (TR6, ADR 0168 compiled)
    (wz-session-core)
L0  the pump (wz-runtime-coop)  per face row: the link driver, the receive buffer, the send place,
                                the dial; one wait over every face; the read task
```

The cooperative engine crate keeps only what binds L0 to L3 for the C libraries: the session's one
lock, the pump's wait set and read task (`threads`), the tickers' clock. `CoopEngine`, `Core`,
`DirectFaces`, `Registry` and the arena's lend go. Each fact in the table of section 2 has one row.

### 3.2 The rows

Every table is a slot map on the one untyped core (`slot_map`: `Core`, `RawSlots`, `ChainSlots`), a row's
shape a value (stride, drop) so take, find, remove, pin and walk are one body for every table
(rowstore section 10); what is typed is a column's move in and out.

**Face rows** (`FaceRow`, one table, its columns in the two halves of 3.3, `caps::MAX_FACES` rows: the dial role's face at place 0, accepted
and attached faces, group rows; B2 adds members as peers of a group row):

| column | type | replaces |
|---|---|---|
| `kind` | `FaceKind` (`Dial`, `Taken`, `Attached`, `Group`) | `holds_face`, `holds_group`, the supervisor's place kinds |
| `id` | `FaceId` | `LinkSupervisor::next_face`'s record id, `HeldFace` |
| `life` | `link_life::UnicastLink` | the supervisor record's `life` |
| `due_us` | `u64` (life and pump folded: the earlier) | `life_due_us`, `pump_due_us`, `DirectFace::due_us` |
| `rests` | `bool` (a quiet face the read passes over) | `DirectFace::rests` |
| `walk` | the receive's cursor in the batch the pump lent (offset, the frame's place) | the stack frame of `step_pump` across `DirectSink::let_go`/`hold_again` |
| `transport` | L2's per-face value (sn, batch slots, the link machine) | the pump and the dispatch in `DirectSlot` |
| `chains` | the reassembly chain head | `DirectSlot::router` |
| `peer` | chain heads into the peers' relations (RS3) | `FaceTables::peer` |
| `legs` | chain head into the get legs | `FaceTables::gets` |
| `told` | the face report's mark (`face_plane::Untold`) | the face plane's per-face place |

The pump's column (L0, `wz-runtime-coop`) is a parallel table indexed by the same place
(`FaceHandle::place`), laid in the same region by L0's part of the plan: the link driver (the closed
link set, U3), the receive buffer, the send place (`FaceSite`, `FaceAt`), the dial under way, the end
flags. It holds no protocol fact; the core names it by the handle.

**Entity rows.** `SessionTables` keeps one slot map per kind today, already declared and undeclared by
one body over the kind (twin-tables T2, T3b, T4: `SessionTables::declare_entity`, `undeclare_slot`).
After U1 the kind is a column (`DeclKind`) of one entity relation whose payload column is per kind
(entity-machine E3: "the entity tables merged into one store with the kind as data"); the
registry around the tables (`RegistryOf`, `App`) goes and the core owns `SessionTables` directly.

**Get rows.** `PendingGetRow` (request id, gate key, mode, deadline, legs owing a Final, callback). A
leg is a row of a `legs` relation (the get's handle, the face's handle) chained by face, so the loss
of a face walks its chain and ends each leg (`end_leg`), where today `Registry::end_legs_of` walks
`FaceTables::gets`.

**Peers' relations and keys** stay as rowstore left them (pools on `ChainSlots`, the key arena the
bytes column); only their heads move into the face row.

### 3.3 The one step

The core is a value with no I/O and no task (P2). A face row has two halves by the lock that guards
them, as a face has today (`engine/direct.rs`: the read slot is held by the read with the session's
lock let go, the life is looked at under that lock):

- the **session half** (`kind`, `id`, `life`, the life's due time, `told`, the heads `peer` and
  `legs`), under the session's one lock, beside the entity and get rows it reaches;
- the **read half** (`walk`, `transport`, `chains`, the pump's due time, `rests`), under the face's
  own read slot, which the reader of that face holds with no session lock, so the receive of two
  faces runs on two threads at once (`twin-budget.md` 3.0: "receive stays parallel across faces").

The one step is the pair of bodies over one face row, each over its half, with the shared tables
reached only through a hand the step is given:

```rust
impl<P: SessionParts> SessionState<P> {
    /// Under the session's lock: the face's life told `input` and its effects carried out through
    /// `io`, then the session's bookkeeping when due (the gets' deadlines, the ledger).
    pub fn look<I: FaceIo>(
        &mut self,
        face: FaceHandle,
        input: LinkInput,
        now_us: u64,
        io: &mut I,
    ) -> Looked;

    /// The earliest due time of every face's session half and of the session's bookkeeping.
    pub fn due_us(&self) -> u64;

    /// Close every face (a Close on each, through `io`), retire every row.
    pub fn close<I: FaceIo>(&mut self, io: &mut I);
}

impl FaceRead {
    /// Under the face's read slot alone: the batch the pump read into the face's buffer walked by
    /// L2 (`UnicastRx`), each record handed to `hand`, which takes the session's lock for the
    /// record and lets it go; stops after a record that pinned rows, the cursor kept in `walk`.
    pub fn walk<H: RecordHand>(&mut self, input: ReadInput<'_>, now_ms: u64, hand: &mut H) -> Walked;
}

pub enum ReadInput<'b> {
    Batch(&'b [u8]),          // a batch the pump read, lent for the walk
    Resume,                   // go on in the batch after the callbacks owed were called
    Due,                      // the pump's own time (lease, keep-alive) came
}

pub enum Walked {
    Done,                     // the batch is walked
    Owed,                     // a record pinned rows: call them with no lock, then Resume
    Ended,                    // the link's session ended: the next look tells the life
}
```

**Amended by D1** (`docs/design/receive-one-reader.md`, sections 4.1 to 4.5 and 8.6). The read
half's slot and the `look` from the read are replaced by the one reader and the life on events.
`Walked::Owed` and the `Resume` after owed calls are gone: a hand makes the calls a record pinned
before it returns, so a walk ends `Done` or `Ended`. `RecordHand` is the receive's one sink
(`EventSink`) plus `reads_on`, and `HandSink` is gone; the kind is matched once in the hand's
record (`CoopEngine::on_record`), which is the `on_message` of that note. S3a folds the two
traits into one: `reads_on` is a defaulted method of `EventSink`, `RecordHand` is deleted, and a
walk takes any sink (`walk<H: EventSink>`), a closure among them.

`FaceIo` is today's `link_life::LinkIo` (dial, begin the handshake, lose, take out, the departure)
plus the write of a batch through the face's send place; `carry` stays the one carrier of the
life's effects. `RecordHand` is where the receive's records reach the rows: the one sink keyed by
kind (one-receive-walk S2, S3) and the one hand-off (entity-machine E4) are its body; it is the only
way the read half reaches the session half.

Invariants the step keeps, each a behaviour a test holds today:

- **A record is handed before the next is read.** `Walked::Owed` returns with the cursor in the read
  half and the batch still lent by the pump (whose read slot of the face stays held), so a callback
  finds the session free and sees what the records before its own did, as `DirectSink::let_go` and
  `hold_again` give now (`engine/direct.rs` module doc).
- **A callback runs with no lock** (D8, P11): the pins `hand` takes are called by the pump with the
  session's lock let go (`pinned::hand_row_by_row`), and `Resume` continues.
- **A face's own send lock, held over no I/O but its own leg.** The core never holds a face's
  send lock. An operation (a put, a declaration's tell, a get's ask) computes its route under the
  session's lock into a bounded plan (which faces, which leg each is owed, read once), lets the
  session's lock go, then writes each face's leg under that face's own send lock, one face at a
  time: no lock is held across another face's I/O, and no face waits behind another's congestion
  (section 3.8). With `wz_one_send_place` the session's lock is the one place, as before.
- **The lock order** stays one fixed order: a face's read lock, then the session's lock; a face's
  send lock is taken with neither held, after the plan is made. Nothing is owed to a lock found
  held: a look that changes a face's link makes the change under the session's lock in the face's
  row, and the face's next writer reads the row (section 3.8).

### 3.8 One reader per link, legs written from a plan (the owner's ruling of 2026-12-01)

Scope (2026-12-09): the ruling holds in a build that names `face-send-places`. A build of the
zenoh-pico preset takes zenoh-pico's structure, its sends under one lock
(`docs/design/session-pico-preset.md`, stage 1).

The owner ruled, delegated as the textbook long-term form, against one transport-wide send lock
(one lock for every face's sends would put each face behind every other face's congestion:
head-of-line blocking across faces). Each face keeps its own locks and the order stays one fixed
order; what changes is the mechanism the per-face form had grown around them:

- **(a) One reader per link.** Each link is read by exactly one reader, the reactor's: the read task
  where the program starts one, the program's read where it steps the session itself. A face is
  never handed from one reader to another. Goes: the hand-off of a face between readers and the
  waits behind it (`pass_on_kept`, `hand_back_*`, `HandBack`, `KeptWaits`, `held_elsewhere`, the
  try of a face's read slot by a second reader), and the counts and tests that pin them.
- **(b) No owed send places.** An operation computes its route under the session's lock into a
  bounded plan, lets the session's lock go, then writes each face's leg under that face's own send
  lock, one at a time; no lock is held across I/O. A change of a face's link that a look makes
  (a link placed, a link let go of) is written in the face's row under the session's lock and read
  by the face's next writer under its send lock; nothing is owed and paid later. Goes: `SiteDebt`
  (`owe`, `pay`, `forgo`), `KeptSend`, `FacesMark`, `FacesHeld`, the owe and pay of
  `FaceSite`, the operation's hold of every face's place across its writes (`hold_faces`), and
  the lock-order assertion's send-place rank where it only orders the owed pay.

What this changes in the steps of section 5: S1 carries (a) in the reactor's one read body (the
pump of section 5.7 loses its kept set and its waits behind another read); S2 steps a group's row
as that one reader's row; K4 is the write of (b): the plan's legs written under each face's send
lock, a stale row's leg answering `WriterGone`; L3P P2 (the legs written per face row) is
unblocked by it. A get's legs are, by the same ruling, a column of the get's row (a bitset of the
faces it is owed by, written by the get rows' lane): the K2 relation chained by face
(`get_legs::Legs`) is superseded, and this lane deletes it when that lane asks.

### 3.8.1 How (a) and (b) are built (lane U4)

(a) One reader: the seat.
- The engine has one reader's seat (`ReaderSeat`, engine/direct.rs). It is a ranked lock, first in the
  order, before every face's read lock. The read task takes it at its start and keeps it until its stop;
  a program's read takes it for one read where no read task runs; the open takes it for its handshake's
  turns.
- The seat's holder owns every face's read half and the session's buffer of waits. A face's read slot is
  taken under the seat and is never found held by another reader: a debug assertion, not a try with a
  fallback. Goes: the `None` arm of `try_read_slot`, `held_elsewhere`, `IdleWait::Behind`, `HandBack`,
  `ReadWait::behind`, `wait_on_faces`, `hand_back_held`.
- The buffer of waits moves out of the link half (`LinkSupervisor`) into the seat (`WaitRoom`, held
  by `ReaderOwn`). The reader waits on it with nothing held and tells what it found under the
  session's lock in its turn (`tell_found`), then puts it back with no lock. Goes: `KeptWaits`,
  `pass_on_kept`, `hand_back_wait`. As built, the read task's steady pass keeps its wait in the seat
  (`KeptWait`) and makes it again with nothing of the session held (`wait_on_kept`): without it each
  pass takes the session's lock once more for its wait, against the round trip's two takes a message.
  What remains of `quiet_pass` (the clock and the session's own dues, read once) is one take after
  the wait (`quiet_reading`).
- A read that finds the seat held reads nothing:
  - a program's read beside the read task;
  - a second program thread;
  - a callback, as now.
  It waits on the seat's wake for at most `most_ms`, so a program looping on its read does not spin.
  No face of the session is read on its behalf and none is handed to it: the holder is already
  reading those links.
- This bounded wait is the contract of `zp_read` (ruled by the main session, 2026-12-01). zenoh-pico
  blocks on its receive mutex with no bound. To a program that uses either the read task or `zp_read`,
  as pico documents, the two are the same; the bound keeps a read from waiting on the read task's
  whole run. The `zp_read` doc of the C ABI, and its zext note, say so.

(b) Plans and legs.
- An operation takes the session's lock. The core changes the session's state and writes a bounded plan:
  - the faces the operation's legs go to, a column of the face table numbered by the take (a
    publish keeps its own set of faces instead, `Session::faces_reached`: a column one take
    writes is read by every take before it);
  - the leg each face is owed, a value with no heap: the message with its ids and key form resolved
    per face.
- The operation lets the session's lock go. For each face in the table's order, it takes that face's
  send lock, waiting only for that face's sender, and writes the leg. No lock is held across another
  face's I/O.
- A leg belongs to the face the route chose (the peer), not to the link that face had when the plan
  was made. If the face's link was replaced between the decision and the write (a reconnect), the leg
  is written on the face's current link. Only a face that departed (its row given up, or its peer gone)
  answers `WriterGone` and counts as not reached. Otherwise a reconnect in that window would silently
  drop a reliable put.
- So the plan carries what does not depend on the link: the message and the face it goes to.
  Whatever a link's own session decides is resolved at the write, under the face's send lock, from the
  current link: the key's wire form against the key ids declared on that link, and its sequence
  numbers.
- A look that changes a face's link writes the change beside the face's send place under the session's
  lock, by a try of the place: one byte of the row (`FaceSite`'s next change, none, a close or a let
  go of the parts), atomic where the place's lock can wait for another thread's hold and a plain
  byte where it is a flag of one thread (`PlaceNext`), where the change is left only by a thread
  inside its own hold. The face's next holder of the send lock carries it out as it takes the place and
  as it lets go, whether a writer or the read, so no holder writes on a link let go of and each change
  is made once (`FaceSite::empty_or_next`). Goes: `SiteDebt` (`owe`, `pay`, `forgo`), `KeptSend`,
  `FacesMark`, `FacesHeld`, `Held::Every`, `hold_faces`, `live_on_link`'s hold of every face,
  `FaceSite`'s `owe` and `pay`, `close_or_owe`, `WireParts::pay`, `LendsSession::owe`, and the
  send-place rank where it orders only the owed pay.
- A link placed in a face's place is put in under a hold of that place, never left as a change: the
  parts are built by the face's read under the session's lock with its read slot held, which no
  writer can take, so no writer could build them later, and a copy of them kept in the row would cost
  each row a link's parts. The look tries the place before it builds the parts; a try that finds it
  held by a send leaves the made link in the face's record with its handshake owed, builds nothing,
  and marks the face's row (a flag only the holder of its read slot reads), and the read's next
  look takes the place first, waiting for the send, then the session's lock, and places the link
  under the place (`CoopEngine::owe_placing`). A taken link is placed the same way, its place
  taken before the session's lock (`CoopEngine::take_link`). All of it is a build of threads': on
  one thread no other holder has the place while the read places, so the parts go in at once
  (`FaceSite::fill`), with no hold carried through the look and no owed placing.
  The locks are taken in their one order, read slot, send place, session's lock, so the wait closes no
  cycle. A read may wait for a send place behind a writer's I/O only here, while a link is placed: a
  rare wait, bounded by the one send the writer is making, and a blocking wait on the place's lock,
  never a spin under the session's lock, which on an RTOS of fixed priorities would leave the
  spinner and the session's lock to a preempted holder. A writer never waits for a read slot: it
  takes only its send place and the session's lock, so the read it would wait for could be waiting
  for that writer's place, and the slot is the read's alone (section 3.8 (a)).
- The operations that move are each `live_on_link` caller, about fifteen bodies in engine.rs:
  declarations, interests, get asks, replies, redeclare, key declarations, the replay's turn. Each
  splits into a decision under the session's lock, which returns its plan, and a leg written per face.
- The plan owns its data: no borrow of state the session's lock guards crosses the unlock. An
  operation's plan is one owned, bounded message, the part that does not depend on the link (its kind,
  its ids, the key's bytes copied once into a buffer bounded by the session's key limit, a payload by
  its handle), in a plan region of the session reserved at the open, on neither the stack nor the
  heap. A leg is only the id of the face it goes to.
- Refusals are split by when they are known. Whatever the session's state decides (a limit, a
  validation, a policy) is decided under the lock at the decision, before any leg is written, so a
  declaration that is not made (`OnRefusal::Undo`) leaves every replay and every face exactly as it
  was. A refusal only the write can know (no room on that face) loses nothing: the face's replay
  cursor goes back to that declaration's place, and the reader's replay turn tells it, and what
  follows it in the replay's order, once the face has room. Each face is its own failure domain:
  there is no send that reaches several peers at once, so nothing is undone on one face for another
  face's refusal and no compensating retraction is sent. A later leg of that face whose place lies at
  or past the refused place is left to the replay with it, so the face is told in one order.
- Each face orders its writers. At the decision the operation takes a write ticket of each face its
  legs go to (a column of the face's row), under the session's lock, and moves that face's replay
  cursor past the declaration, so the replay never tells a planned leg again. A writer writes a face's
  leg only at its ticket's turn, under that face's send lock: writers of one face write in the order
  of their decisions. A writer with several faces writes whichever of its faces is at its turn and
  comes back to the others, so no face of one operation waits on another face's earlier writer. This
  is an order among writers of one face, not a send owed for another holder to make.
- One form of the writes for each form of the locks (`wz_plans` in `crates/wz-capi-coop/build.rs`,
  owner's ruling of 2026-12-05). The plan is built where a writer can stand behind the session's
  lock: `threads`, with each face's place a lock of its own. Where none can, an operation writes
  each face's leg under the session's lock, by a try of that face's own place, one face at a time,
  no place held across faces (`Held::Each`, `CoopEngine::live_on_link`): a build of one thread with
  `face-send-places` has no one behind the lock, so a plan buys nothing there and would cost its
  room (`PLAN_SLOTS` plans of `PLAN_ENTRIES` entries and twice the key limit of text) in every
  session of an image without a heap. Without `face-send-places` the session's lock is the one
  place (`wz_one_send_place`), and the one-lock form writes under that lock. The hold of every
  face's place across an operation (`hold_faces`, `FacesMark`, `FacesHeld`, `KeptSend`,
  `Held::Every`) is gone from every form.

Tests:
- (a) Two program threads reading a session of two links: each record is handed out once, in its
  link's order; the seat counts at most one reader inside a turn; both threads return within their
  bound. With the read task running, a program's read returns within `most_ms` having read nothing.
- (b) A write to face B completes while face A's send is blocked: a stand-in holds A's send lock,
  the operation's leg to B is written, and the operation returns.
- (b) A face's link is replaced between the decision and the write: the leg arrives on the new link,
  with the key in the form that link declared. A face that departed in that window answers
  `WriterGone` and is counted as not reached.
- (b) Two operations decided A then B to one face, B's writer arriving first: the face receives A then
  B. A leg the face refuses at the write is told by the face's next replay turn, in the replay's order.

The get legs are not built here. A get's legs are the get row's column (the bitset of the faces it
is owed by), and that column, with the deletion of `get_legs::Legs`, belongs to the get rows' lane
(U2, U6). What (b) moves of a get is the write of its request to each face, as any other leg;
which faces owe it a reply stays where that lane puts it.

Commits: this note; (a); (b) split by operation group, one commit each. Each commit carries its
tests and the pico twin's `.text`, gated.

### 3.8.2 The gets' coop switch: sites and order

Landed in the session core: a get's legs are a column of its row (`get_legs::OwedLegs<WORDS, GROUPS>`
behind `LegColumn`, `PendingGetRow::owed`): a bit per face-table place, the session's own queryables
one place more, and for each group asked its own count of member Finals, kept by the group's place.
The tables answer by place alone (`owe_leg`, `answer_leg`, `unsent_leg`, `lose_face_legs`,
`forget_face_legs`); a snapshot is asked under `snapshot_interest_of(handle)` (the snapshots' bit, the
generation's low bits, the slot, bit split const-asserted from `PENDING_GET_ROWS`) and read back by
`snapshot_get`, a stale answer dropped and counted (`count_stale_answer`). The Interest counter
hands out no id from `SNAPSHOT_INTERESTS` up. The coop engine still sets `GetLegs = OwedLegs<0, 0>`
and keeps the relation chained by face (`get_legs::Legs`); the switch below moves it onto the column
and deletes the relation in the same commit, on the region form R1 lays out.

The switch, in this order, one commit:

1. The column's width. `CoopRows::GetLegs = OwedLegs<{ LEG_FACES.div_ceil(64) }, { arena::GROUP_FACES }>`
   (`registry::LEG_FACES`: every face-table place and, with `local-queryable`, one more for
   `LOCAL_FACE`). A face's bit is its place (`HeldFace::at`, from `faces.held(id)` once
   `faces.set(held)` is `Some`); `LOCAL_FACE` is place `LEG_PLACES`. Row bytes: `WORDS * 8 + GROUPS * 4`.
2. The hold (`CoopEngine::hold_leg`, engine.rs): `gets.has_room` goes (the tables' room is
   `has_room_for_get`); `add_legs` and `gets.hold` become one `owe_leg(get, at, LegOwes::Final |
   Members(finals), last)`. `LegEntry::finals` becomes a `LegOwes`; `LegRid::Taken` of a snapshot
   becomes `snapshot_interest_of(get)` at the write, so the snapshot's `lend_through(..)
   alloc_next_interest_id` in `get_on` goes; the own leg keeps `LegRid::Taken(rid)` of
   `local_requests`.
3. An unsent leg (`forget_unsent_leg`, engine.rs): `tables.unsent_leg(get, at)`, at the link's and both
   group loops' call sites.
4. A get's end, its cancel and its sweep (`cancel_next_get`, `cancel_get_in`, the delivery's retire
   near `gets.forget(handle, faces ..)`): nothing to forget, the column goes with the row.
5. The answers (registry.rs): `end_get_leg` is `tables.answer_leg(get_of_request(rid)?, face.at())`;
   `end_snapshot_leg` is `snapshot_get(id)` then `answer_leg`, `Err(Stale)` counted; the own
   queryables' `own_get_of` / `end_own_leg` read the get by the reply's rid and `LEG_PLACES`;
   `SnapshotAsks::claims` (the observer's token keep) is `snapshot_get(id)` and that row's
   `owed().owes(face.at())`, and so are the token offers that read `snapshots.get_of`.
6. A face's loss and departure: `Dispatch::lose_face` calls `lose_face_legs(at)`;
   `Departed::remove_face`, `depart` and `faces_ended` call `forget_face_legs(at)` for each place they
   let go of, in place of `legs.let_go_of`.
7. The part and its layout go: `registry::Legs`, `SnapshotLegs`, `OwnLegsOf` and `counted_legs` become
   a part holding only the own queryables' `ReplyReceive` (`local-queryable`), by value in every form
   (no `RegionField`); `FaceLegs`, `face_legs`, `impl LegHeads`, `impl LegFaces` and the face row's
   `G` column (`FaceRow<P, R, G>`, session core face_row.rs and its tests) go; `described.rs`
   (`LegRows`, `LEG_LINES`, `legs_places`, `LEGS_LINES`, `leg_bytes`), `placed.rs` and `counted.rs`
   lose the legs' lines; `PartsAt::init` lends no legs; `arena.rs` drops `GetTables::legs` and the
   `ArenaPart::PendingGets` share (the column is counted in the pending gets' own rows), with the
   arena tests that sum the parts.
8. The session core's relation goes: `get_legs.rs` keeps the column alone (`GetLegs`, `GetLegsRows`,
   `GET_LEGS_LINES`, `LegChain`, `LegChains`, `LegRelation`, `NoLegs`, `OwnLegs`,
   `OwnQueryables`, `LegHeads`, `LegFaces`, `Legs`, `asks`), and `get_legs/tests.rs` keeps the
   column's test; `session_tables/tests.rs` loses the relation's use (~3178); registry.rs tests ~3274-3540
   go or move to the column.

Then the write moves onto plans (`get_on` through `planned_with(Some(&send), ..)` and `Legs::own`, as
`send_reply` does), the decision setting each asked face's bit under the session's lock and the write
resolving the key form and the snapshot id per link. A leg is unsent when the own message's
`send_to` returns `false` or is never called (no wire, a leg off its link); the message reports the
faces it wrote, and the bits planned less those written are taken back by `unsent_leg` under the
session's lock after `planned_with` returns. `SendTo::send_to` names no face today: it needs the
face's place (`Legs::own` and `write_entries` have it) or a written-faces report from the plan's
write.

Open points:
- Group Finals: a group's member Final reaches `take_lent_answer` with the group's face, so no group
  flag is needed; a Final from a group whose bit is clear (asked before it joined, or its count spent)
  is stray.
- A get asked of more groups than `GROUP_FACES` refuses the extra legs (`owe` answers `None`), counted
  as unheld.
- The twin's `.text` (594,540 at the parent of (b)) is +8,544 at 361160ecc1; the switch deletes the
  relation in its own commit and reports the delta.
- Round-form lib tests at 361160ecc1: `a_quiet_session_waits_on_its_link_and_wakes_for_a_push` fails
  (known), `tests::group::cut::a_chain_the_lane_has_no_room_for_is_cut_with_the_drop_marker_and_dropped`
  hangs (being attributed).

### 3.4 Where each engine body goes

| today (`wz-capi-coop/src/engine/direct.rs` unless named) | after |
|---|---|
| `read_faces`, `read_direct`, `read_on_task`, `held_elsewhere`, `read_nothing`, `try_read_slot`, `read_ends` | the pump's read: wait (`wait_on_faces`, `link_wait`), for each ready face read into its buffer, `walk` until `Done`, call what is owed, `look` where the face is due |
| `face_turn`, `life_turn`, `pump_turn`, `step_pump`, `take_held_input` | `look` (the life and the bookkeeping, session half) and `walk` (`Batch`, `Resume`, `Due`, read half) |
| `drive_link`, `DirectLinkIo` | `look` over `FaceIo`, `carry` unchanged |
| `open_links`, `open_turn`, `open_wait` | the open: `look(dial, Open)`, then the dial role's own row turned by the one row turn (`row_turn`) after each wait of the open's own, until the dial face is up: a line of its own with no read's pass (`receive-one-reader.md` 4.6, D1.7) |
| `begin_handshake`, `place_link_session` | L2's per-face value written in the face row's column by the core; the pump places the link driver in its column |
| `accept_links`, `take_link`, `drop_taken` | the pump takes the connection; `look(face, Taken)` |
| `turn_replay`, `engine/replay.rs`, `engine/told.rs` | the core's tell over the entity rows (entity-machine E1's one tell) |
| `DirectSink`, `RecordsLent`, `hand_lent_*` (`engine.rs`), `dispatch_records` | `RecordHand`: S2's sink and E4's hand-off |
| `step_group_row`, `poll_groups`, `read_groups` (`engine/group.rs`) | B2: a group row stepped by the same `look` and `walk` |
| `<CoopEngine as SessionDrive>::close` (`engine.rs`) | `SessionState::close` and the pump's let-go |
| `SessionDrive::read`, `step_once`, `spin_once`, `send_keep_alive`, the read task (`ReaderBody`) | the pump |

### 3.5 The door after the port trait (P7)

The pico build reaches the cooperative engine as its own type already
(`wz-capi-pico/src/session.rs` @ `pub(crate) type Engine = wz_capi_coop::CoopEngine<PicoLinks, SessionClockOf>;`),
so the trait costs no dispatch in the release image; it costs the per-door entry bodies that
translate the port's vocabulary into the engine's (`arch-l4-facade.md` 3.2, 3.5). After U1:

```
z_declare_subscriber                    L4: arguments, the key's gate, the place
  session.lock()                        the one session lock (the pump's)
    core.declare_entity(request)        L3: key declaration, id, row, callback, announce
                                        through each face's send place (FaceIo)
  -> Declared { handle, key }           written into the object's place
```

`Engine` becomes the pump-and-core pair (`wz_capi_coop::Session<PicoLinks, SessionClockOf>`: the lock
over `SessionState<CoopParts>` and the pump); the door calls the core's inherent methods, named as the
port's are now so the doors' diff is the receiver alone. What leaves the pico image: the
`impl SessionApi for CoopEngine` (`SessionEngine` then) and `impl SessionDrive` blocks, `KeyHolds` and
`Tickers` as traits of the engine (a key hold names the core's `KeyexprHandle` and the session by its
place), the lodge once nothing lodges an object by counts. What stays, by `arch-l4-facade.md` 3.5 (c):
the trait for the tokio engine and the Rust ABIs until phase P5 deletes that path, and as a generic
bound where `wz-ext-pubsub`'s advanced host is instantiated (`EngineSubscriber<E: EngineHolder>`)
until advanced is on the session's rows (B7, U4).

Read at P1 (5.8), after entity-machine E5: the per-door entry bodies above are one declaration
already, and no build pays a dispatch for the trait. Whether a door names the core's inherent
methods or the trait's is then a question of structure alone, answered here with the pump-and-core
pair, not by a step of its own; the bytes this section's deletions free are the lodge's (P2) and
the drive's (S3).

`docs/design/d3-one-call-path.md` settles the receiver. The door names the compile-time contract
`SessionApi` over L3's types, and the pico release instantiates it once with the cooperative session,
whose methods forward inline to the core's inherent ones (D3-8). What crosses is L3's plain data, not
the port's vocabulary. The door is thereby written once for both engines until P5, and the pico image
pays neither a dispatch nor a translation.

### 3.6 The open as a const region plan

The twin opens on the lent policy (`wz-capi-coop/build.rs` @ `fn table_policy()`: `listen` or `group`
chooses `Lent`), so every open reserves an arena and lends each table from it at run time
(`lend_session`, `assemble`, `Registry::init_at` and `lend_rows`, `adding::SpareSets`, `once_rows`), and
each face's set is built at its place's first face. The region policy, which the client takes, already
lays the registry and the key arena out at build time (`wz-capi-coop/src/region.rs` @
`pub struct RegionBlock`), zeroed, every table empty (`ZeroEmpty`) and placed by one walk.

After U1 the plan is one `const fn` of the limits (`RegionPlan::of` here; built as `ArenaRegion::of`, 5.14):
the bytes and offsets of the face rows (the core's columns and the pump's), the entity and get
tables (`SlotRows::places`, a `const fn`), the peers' pools (`ChainSlots::bytes`, a `const fn`), the
key arena, the L2 values, the reassembly chains. The preset evaluates it at compile time
(`const PLAN`); `runtime-plan` evaluates the same function at run time from the config; both place
the region by the same walk, so the lent policy and its lender go and the storage axis keeps two
forms, region and on-use (the owner's ruling of 2026-11-27). A face's open takes a free face row of
the slot core: its columns lie at their offsets, zero is empty, the L2 value is written in place
(`UnicastLink::init_in` already writes the life in place); nothing is lent and no set is built.

### 3.7 What the contract keeps

| behaviour | where it lies after U1 | held by |
|---|---|---|
| a face's own send place (`face-send-places`, `threads`) | the pump's column of the face row; the core's lock never held across a send place's take | `tests/congestion.rs`, the `faces_reached_by_an_operation` and `places_held_by_an_operation` counts (`engine/direct.rs`) |
| no heap after the open | the region; refusals are values at the call that asks | the heap-count tests of each preset, `tests/arena.rs` |
| a callback outside the lock, its drop once after its last call | the row's latch (`RowCallback`), the pump calls | `closure_drops`, `tests/round.rs`, `tests/direct_receive.rs` |
| a record handed before the next is read | `Walked::Owed` and `Resume` | `tests/direct_receive.rs` |
| the dial role's face is never removed; a lost link is redialled under the same face | the face row at place 0, `kind: Dial` | `link_life` tests, `tests/listen.rs` |

## 4. Callers to move

| step | files |
|---|---|
| K (table core) | `wz-session-core`: `session_state.rs`, `session_tables.rs`, `pending_get.rs`, `slot_observer.rs`, `peer_tables.rs`; `wz-capi-coop`: `engine/registry.rs` and `registry/{adding,described,held,owed,counted,placed}.rs`, `engine.rs` (`CoopSession`'s `SessionParts`), `engine/get.rs`, `engine/liveliness.rs`, `engine/query.rs` |
| R (region open) | `wz-capi-coop`: `arena.rs`, `region.rs`, `engine.rs` (`lend_session`, `LentHold`, `SessionLent`, `assemble`, `by_region`, `from_config`, `engine_of`), `engine/state_places.rs`, `engine/once_rows.rs`, `engine/direct.rs` (`DirectFaces::lent_in`, `counted`, `made_at`, `init_at`), `build.rs`; `wz-session-core`: `bounded.rs` (`TableLender`), `key_arena.rs` (`place_region`), `slot_map.rs`; `wz-capi-pico`: `session.rs` (the open), the region descriptions it hands (`RegionSet`) |
| P (port trait) | `wz-capi-pico`: `keyexpr.rs`, `advanced_block.rs`, `query.rs`, `connectivity.rs`, `write_filter.rs`, `advanced.rs`, `session.rs`, `time_base.rs`, `session_ext.rs`, `pubsub.rs`, `liveliness.rs`, `get.rs`, `decl_watch.rs`, `querier.rs`, `object_slot.rs`, `snapshot.rs`, `sim_world.rs`, `redeclare.rs`, `coop_host.rs`, `admin_space.rs`; `wz-capi-port`: `peers.rs` (`each_peer` over the trait), `held_key.rs`, `cancellation.rs`, `ext_listeners.rs`, `decl_watch.rs`, `lodge.rs`; `wz-ext-pubsub`: `advanced_subscriber/host.rs` (`EngineHolder`); `wz-tls-mbedtls`'s tests (`CoopEngine` with `listen`, `runtime-plan`); `wz-capi-coop`'s tests (`SimEngine as SessionEngine` in `tests/entity_tables.rs` and the rest, at this reading) |
| S (one step) | `wz-capi-coop`: `engine/direct.rs`, `engine.rs` (`SessionDrive`, the read task), `engine/group.rs`, `engine/replay.rs`, `engine/told.rs`, `engine/pinned.rs`, `engine/transport.rs`; `wz-runtime-coop`: `faces.rs` (`LinkSupervisor`'s record loses `life`), `transport/state.rs` (`place_wire`), `session_drive.rs`; `wz-session-core`: `link_life.rs` (`LinkIo` grows the write), `unicast_rx.rs`, `driver_loop.rs` |

## 5. Steps

Each step lands on its own, deletes its old path in the same commit, keeps every test, and is
read on both cases (twin and `pico-client-coop-nostd`) and the client's receive Ir. Estimates are this
lane's from the bodies of section 1, each to be read by line before it is promised.

| step | change | deletes | waits on | twin (est.) | client (est.) |
|---|---|---|---|---:|---:|
| **K1** | the session state owns its tables: `SessionParts::Registry` is the tables and the faces' heads, no registry type around them | `RegistryOf`'s wrapper (H6/D7 of `arch-l3-rows.md`), `App`'s per-kind registries as a second holder | one-receive-walk S3, entity-machine E4 (written on top of both, 5.1) | -4,000 to -8,000 | -300 to -800 |
| **K2** | a get's legs a relation chained by face | `FaceTables::gets`, `Gets`, `Requesters` per face, `Registry::end_legs_of`, `all_gets` | K1; H7c2b/H7c2c of `arch-l3-rows.md` (the same seam: done as one) | -3,000 to -6,000 | 0 (no query) |
| **K3** | the face row: kind, id, life, due, rests, the heads (peer, legs, chains, told) in one table of the core (split K3a, K3b in 5.5) | `DirectFace`'s flags and due times, `DirectSlot::life_due_us`/`pump_due_us`, the supervisor record's `life`, `FaceTables` as a type | K1, K2 | -3,000 to -5,000 | -200 to -500 |
| **K4** | the sans-I/O send: the core hands each send to the face row's L0 column as a write; the holder of the row's send place resolves the row's link (`wz_runtime_coop::row_link::LinkRef`, row and generation) and passes it to the send path per send, a stale handle answering `WriterGone` | `Link::link_driver` (`wz-session-core/src/link.rs`) and its 137 calls (`reconnect.rs` 78, `session_actions.rs` 34, `transport_tx.rs` 17, the rest in `drive.rs` and the bundle tests), each a write on the face row or a call handed the link by its caller | K3 (the row whose L0 column holds the link); U3 TL1a (`row_link`, cherry-picked into this lane when K4 is written) | to be read | to be read |
| **R1** | the open's plan one `const fn`; the region policy admits `listen` and `group` | `lend_session`, `LentHold`, `SessionLent`, `Registry::init_at`/`new`/`lend_rows`, `adding::SpareSets`, `TableLender` uses of the open, `ArenaPlan::lay_direct_faces`, the lent policy (as built `lend_session`, `TableLender` and `lay_direct_faces` stand: 5.14) | K1b, K3 (the face records are what the region lays out, 5.2) | -10,000 to -14,000 | 0 to -500 (the client is region already) |
| **P1** | closed with no bytes (read in 5.8): the doors already reach the engine as its own type through E5's one declaration; whether they name inherent methods or the trait's is 3.5's question | nothing; the client's undeliverable orders go by the port's capability features (5.8) | entity-machine E5 (one `declare_entity` in the port: P1 takes its form) | 0 | 0 |
| **P2** | the advanced host bound to the core (a narrow trait of the calls it makes) or advanced on the rows | the forwarding impl kept for `advanced`, the lodge | advanced-as-kind's AS5 to AS7 (B7) | -2,000 to -3,000 | 0 |
| **S1** | the pump, `SessionState::look` and `FaceRead::walk`: the read, the turn, the drive and the open over face rows | `read_faces`, `face_turn`, `life_turn`, `pump_turn`, `step_pump`, `drive_link`, `open_links`, `open_turn`, `DirectLinkIo`, `DirectFaces`, `DirectSlot` | K3, K4, R1; one-receive-walk S2 and S3 (the sink `RecordHand` is); entity-machine E4 (the hand-off); twin-driver B13 (the read task runs the one read body) | -18,000 to -26,000 | -1,500 to -3,000 |
| **S2** | a group row stepped by the same look and walk | `step_group_row`, `poll_groups`, `read_groups` (`GroupHold` and `AwaitedGroup`, first listed here, stay: 5.11) | B2 (MC5), B3 (MC7) of twin-sessions; the round's arm is deleted by D6.5b (`d6-one-lock.md` 4.3.4), so S2 is built over the direct form alone | -4,000 to -7,000 | 0 (no group) |
| **S3** | the close and the drive's calls of the C ABI on the pump: S3a the pump's step as the walk (`LinkSession::step` over `FaceRead::walk`), S3b folded into D3-8 (the lock's state and the words beside it, read with no lock, cannot be one value; the words go where the engine's replacement holds its session), S3c the close's rows let go of by its one walk, its tokens among them (the gets' retirement in two phases, kept in their slots, measured +1,989 B on the api image against the per-get walk an asker's cancellation shares, and is not taken) | the close's own walk of its tokens under the lock, the pump's own unit loop; type deletion: D3-8 (`CoopEngine` with its `SessionApi` and `SessionDrive` impls, `Core` and `CoreLock`) | S1, S2, P1 | -3,000 to -5,000 | -300 to -700 |
| **S3t** | the tokio `FacePump` onto the walk (`FaceRead::walk` over its receive), its waiting outside the walk | the pump's own unit loop in `wz-runtime-tokio/src/face_pump.rs` | S3a | to be read | 0 |
| **T1** (residual, named by U6-4c) | the observer engines (tokio, lwip) answer a peer's token Interest from the entity table's Token rows, as the cooperative engine does: the generic observer is handed the one session core's tables | `LocalTokenRegistry` as a holder of the session's tokens (`slot_observer.rs` @ `addr_of_mut!((*at).local_tokens),` and its `held_tokens`), its register and unregister in `wz-runtime-tokio` | S3 | to be read (no bytes on the twin: it links none of it) | 0 |

### 5.1 K1 read to the line

K1 as section 5's row states it is two changes the code shows apart (`arch-l3-rows.md` 6.6 and 6.9,
`peer-rows.md` 7.6):

- **The faces' sets.** Most of the registry's bytes are its composition of a face's set: the
  table of sets (`Registry::sets`, a `BoundedVec<FaceTables, MAX_FACE_SETS, RowPolicy>`), the
  marks of which face holds which place (`HeldPlaces`, `holders.split`), the spare sets built at a
  place's first face (`adding::SpareSets`), and their three constructions, one per storage form
  (`Registry::init_at` lent, `registry/counted.rs` on use, `registry/placed.rs` region). The face's
  own record already has a row per place (`Face` in L0's `LinkSupervisor`, `engine.rs` @
  `impl<C: ClockSource + 'static, L: CoopLinks + 'static> FaceRecord<LinkCount> for Face<C, L> {`),
  so the set becomes columns of that row (section 3.2's `peer`, `legs`), and the table of sets,
  the marks and the spares go. This is `peer-rows.md`'s R3b, unblocked since heap-native's
  `FaceToken` and `OwedTokens` landed (`declare/liveliness_subscriber.rs`).
- **The application's half.** `Registry::app` (`App = SlotObserverOf<CoopSinks, RowPolicy, NoWatch>`,
  whose `tables` are the `SessionTables`) is reached by every operation through the registry. It
  becomes a field of the session state beside the faces, and `SessionParts::tables` reads it with no
  registry between.

The observer's dispatch takes one peer's tables by their type (`slot_observer.rs`'s entries over
`&mut PeerTables<T>`) wherever they lie, so moving a set into the face's record changes where the
dispatch is handed them from, not their type: no trait of the peer's side is needed for K1.

The steps, each one commit that keeps every test:

| step | change | deletes | twin (est.) |
|---|---|---|---:|
| K1b | the set of a face the columns of its record: `FaceTables` in `Face`; every registry dispatch is handed the face table beside the registry, which no longer splits a set off itself | `Registry::sets`, `HeldPlaces`, `holders.split`, `adding::SpareSets` and `lend_set`, `FaceTables::rowless_over_zero`, `give_back`, the sets' lines in `described.rs` | -4,000 to -7,000 |
| K1c | the application's half a field of the session state | `Registry` as a type around `app`; `SessionParts::tables`'s reach through it | -500 to -1,500 |

K1b changes the signature of every registry dispatch and its callers (`engine/direct.rs`,
`engine/group.rs`, `engine/replay.rs`), the methods one-receive-walk S3 and entity-machine E4 edit, so
it is written on top of both, not beside them. Where the groups' places hold a set but no record of
L0's table, K1b gives each group's place a record (`FaceKind::Group`), as R5a gave it a read slot's row.

### 5.2 R1 read to the line

R1 waits on K1b, as section 5's table says (it waits on K3). The lent form's registry construction is
the composition of the sets K1b removes: `Registry::init_at` lends the sets' table, the marks and the
spares' span; `adding::SpareSets` builds a set at its place's first face from that span. Flipped to the
region form before K1b, the region would lay out `MAX_FACE_SETS` sets and their marks as fields, a
form K1b then deletes; read against the code, every slice of that flip short of the whole is either
compiled by no build (`build.rs` @ `fn table_policy()` gives `listen` and `group` the lent form, and
about 250 sites in `wz-capi-coop` read `wz_lent`) or builds every set at the open, which the lent form
avoids on purpose (`registry/adding.rs` module doc: a set built for each place at the open writes
pages for faces that may never come). After K1b the region lays out the face records and the peers'
pools: the pools are lent from the arena the region form already reserves after its head
(`SessionArena::reserve_after`), by the same `lend_peer_pools`, and the faces' records lie in L0's
table, so R1 is the policy's choice in `build.rs`, the face table's region form and the open's walk.
The region form writes each face record's non-zero empty parts at the open; what that costs a host's
resident pages is read before R1 is kept.

Sum of the ranges: -51,000 to -81,000 on the twin; the plan's -85,000 counts what the language area's
`bounded` copies and the doors' marshal of the port's vocabulary lose with the holders, which no step
here prices by line yet.

Order: K1 is written on top of one-receive-walk S3 and entity-machine E4 (5.1), then K2, K3, K4 (5.3) and R1 (5.2). P1 lands on entity-machine E5's form or
writes it. S1 waits on S2, S3 of one-receive-walk and E4 of entity-machine: it moves their landed
bodies into the core, so it must not be written beside them; written before them it would make those
lanes rewrite against the core. S2 waits on B2.

### 5.3 K4, the send with no driver reached (the main session's decision for U3)

The core reaches a link's driver today through `fn link_driver(sink: &Self::LinkSink) -> &Self::Driver`
(`wz-session-core/src/link.rs`), which cannot answer that a face's link is gone. K4 makes the core
sans-I/O on its send as well as on its receive (P2): the core never reaches a driver.

- **A send is a write on the face row.** What the core sends is handed to the face row's L0 column;
  the holder of that row's send place resolves the row's link by its handle
  (`wz_runtime_coop::row_link::LinkRef`: the row and its generation) and hands the resolved link to
  the send path as an argument, per send. A handle whose generation moved answers `WriterGone`,
  the refusal of a send whose face went. `link_driver` goes; it does not become fallible.
- **The 137 sites.** Each becomes a write intent on the face row, or a call that receives the link
  from its caller: `reconnect.rs` (78), `session_actions.rs` (34), `transport_tx.rs` (17), the
  rest in `drive.rs` and `session_actions/bundle_tests.rs`.
- **Placement.** A group's driver lies in the group face's row (the group is a face of the one
  session, `FaceKind::Group`); a stack link that wraps another (`PlacesLink`) lies in the row of
  the face it serves.
- **Where U3 lands.** U3's TL1b lands on top of K4: K4 is the step whose send path takes the link
  from the place holder, so TL1b's link types meet no `link_driver` call. K4 waits on K3 (the face
  row and its L0 column) and on TL1a (`row_link`), which this lane cherry-picks when K4 is written.

### 5.4 Steps as built

K1b (`6f380c33b7`) and K1c (`bd34abe598`) landed before this lane's code; R1's design is
`docs/design/u1-r1-region-open.md`. Each step below records the bodies it removed; the bytes are
the lane base's explain reading where it names the body, else "to be read" on main's explain at the
step's SHA (the lane builds nothing).

**K2, a get's legs one relation keyed by face.** The face's `Gets` (its two `GetLegs` tables, of
queries and of snapshots) and the session's own `Registry::local` become one relation of the
session's, `registry::Legs` (`GetLegs<FaceId, PendingGetHandle, RowPolicy, QUERY_LEGS>` and its
snapshots' twin), each leg a row of (face, id, get, Finals owed). How a face reads its peer's
Responses (`ReplyReceive`: the key gate, shared memory) stays the face's, as `FaceTables::replies`;
the session's own queryables' read is `Registry::local_replies`. The plan keeps its count by holder
(`GetTables`: a share for each face and the session's own), and the registry is lent the relation
whole at the open (`GetTables::legs`), so a face's set is lent no row of gets.

- Removed: `registry::Gets` with `forget`, `end_every_leg`, `clear`, `counted` and its
  `RequesterTables` impl; `FaceTables::gets`; `Registry::each_gets`, `Registry::gets_mut`,
  `Dispatch::end_legs_of`; `described::GetRows`, `Gets::places`, `FaceTables::counts`,
  `FaceTables::arena_bytes`, `set_get_bytes`; the gets' lines of a set's description and of its
  region rows; `GetLegs::receive`, `receive_mut`, `reply_to`, `next_row` and the carried-row look
  of `row_of`; `FaceSets::each_mut` in a build without liveliness. Bytes: the lane base's explain
  names none of these bodies apart (`wz_capi_coop::engine::registry` 5,672 B whole, section 1); to
  be read at the step's SHA against the estimate of section 5 (-3,000 to -6,000 on the twin).
- Added: `GetLegs`'s face column and its walks by face (`end_every_leg_of`, `forget_on`,
  `let_go_of`); `Registry::asks` (whether a leg may be held on a face); `SnapshotAsks`, the fan's
  read of one face's snapshots; `leg_bytes`.
- Not yet: the chain by face of section 3.2. A face's walks (its loss, a Final's find) read the
  relation's rows, at most the gets times the holders; the chain head is a column of the face row,
  which K3 makes, so it lands with K3 rather than as a second table of heads here.

### 5.5 K3 read to the line, and why it stops here

K3's row of section 5 deletes two kinds of state the code keeps apart by lock:

- **The session half**, under the session's lock: the engine's face record (`engine.rs` @
  `struct Face<C: ClockSource + 'static, L: CoopLinks + 'static>`: `id`, `life`, `replay`,
  `facts`, `departed`, `untold`, `set`), a row of L0's `LinkSupervisor`, which reads `id` and
  `life` through `FaceRecord` (`wz-runtime-coop/src/faces.rs` @ `pub trait FaceRecord`); its
  `set` is `FaceTables` (`peer`, `replies`, `retracting`), every field a session core type.
- **The read half**, under the face's read slot or read with no lock at all:
  `DirectFace::holds_face`, `holds_group`, `rests`, `due_us`, `quiet` (atomics the read's walk
  loads with no session lock, `engine/direct.rs` @ `for face in self.direct.walked() {` and
  `fn faces_all_quiet`) and `DirectSlot::life_due_us`, `pump_due_us` (under the read slot, which
  the read holds while it waits, `fn due_us(&self) -> u64`).

Section 3.3 puts `kind` and the life's due in the session half. Today's read skips a row by
`holds_face` and `rests` and waits on `DirectSlot::due_us` without taking the session's lock;
moving those into the session half before the read itself moves (S1's pump, which reads them
from `FaceRead` and the row under the step's own lock order) either takes the session's lock in
every walk of the read (a receive cost the plan does not price, and the lock order of 3.3 broken
for the quiet read) or keeps the atomics as mirrors of the row, which is the second holder the
rule forbids. The read half's columns are S1's to delete, with `DirectSlot` and `DirectFaces`.

So K3 is two steps:

| step | change | deletes | waits on |
|---|---|---|---|
| K3a | the session half one type of the session core, `face_row::FaceRow<P>` (`id`, `life`, the face's set columns `peer`, `replies`, `retracting`, the told mark); the engine's record holds it beside its link and replay, `FaceRecord::life` reads it, every registry dispatch takes it where it takes `FaceTables` | `FaceTables` as a type, the record's own `id` and `life` fields | K1, K2 |
| K3b | the read half's columns (`kind`, `rests`, the pump's due, the quiet mark) the read half of the row, `FaceRead` of section 3.3 | `holds_face`, `holds_group`, `rests`, `quiet`, `due_us` of `DirectFace`; `life_due_us`, `pump_due_us` of `DirectSlot` | S1 (it is S1's read half; done as one with S1) |

K4 needs the row's L0 column alone (the place holder that resolves `row_link::LinkRef`), which
the face table's row already is (`DirectFace::site`, the record's `link`), so K4 waits on K3a,
not on K3b. This lane stops at K3a for the main session's word on the split: it is the step whose
lock question the design did not settle.

**K3a as built.** The split was accepted, K3b merged into S1. The session half of a face is one
type of the session core, `wz_session_core::face_row::FaceRow<P, R>` (`id`, `life`, `peer`,
`replies`, `retracting`), with its methods and its description; the engine names it at its policy
(`registry::FaceRow`), and its record holds it as `RowHold` (the row inline where the tables are
lent or taken on use, a pointer to the region's row otherwise). A row is written where it lies in
two parts: its set columns by the storage form (`write_set_over_zero` and `lend_set_at`, or
`count_set_at`), then its number and life by the record as the face is made (`write_face`). The
region's row has its set columns at the open and its face only when the dial role's record is
built, so until then only its peer's tables are reached, through the row's place (`peer_at`). The
told mark (`untold`, `departed`) stays in the record: the decision named the id, the life and the
set's columns.

- Removed: `registry::FaceTables` with `write_unpeered`, `rowless_in`, `rowless_over_zero`,
  `give_back`, `answer_unresolved_with`, `read_shared_key_ids`, `hold_member_aliases`;
  `described`'s `FaceTables::places`, `FaceTables::LINES`, `FaceTables::lend`,
  `FACE_TABLE_LINES`; `sets`'s `FaceTables::count_rows`; `registry::Peer`; the record's own
  `id` and `life` fields and their writes in `Face::build_in`. Bytes: to be read at the step's
  SHA against section 5's -3,000 to -5,000, which counted K3b's atomics too.
- Added: `face_row::FaceRow` (`write_face`, `write_set_over_zero`, `peer_at`, `lend_set_at`,
  `count_set_at`, `give_back`, `answer_unresolved_with`, `read_shared_key_ids`,
  `hold_aliases_for`, `places`, `FACE_ROW_LINES`); `described::row_places`, `ROW_LINES`;
  `RowHold::row_at`. The life is dropped beside the peer's give-back where a lent face goes
  (`let_go_set`), as the record's drop dropped it before.
- Not yet: the chain of a face's legs (section 3.2), a column of this row; recorded with its own
  step below.

**K3a, the legs chained by face.** A leg's row never moves while it is held: a row a leg left goes
on a list of free rows the next leg takes before the relation grows, and each leg names the row of
the next leg of its face. The face's row holds the head of each chain (`FaceRow::legs`, the
engine's `FaceLegs`: its queries' and, with `liveliness-get`, its snapshots'); the session's own
queryables' chain is the legs' own (`Legs::local`). A Final, an answer and a face's loss walk that
face's chain; a get retired walks every leg and takes each out of its face's chain, found by
`LegChains`; a face that goes or departs lets its legs go by a walk of every leg, its chain going
with its row or emptied by its give-back.

- Removed: `GetLegs`'s walks by face over every row (`row_of` and the face column read by
  `get_of`, `end_leg`, `forget_on`, `end_every_leg_of`), its removal and retain of rows;
  `SnapshotAsks`'s face key; the engine's look up of a face's legs by its id
  (`legs.queries.end_leg(face.id, ..)` and the six reads like it).
- Added: `get_legs::LegChain`, `LegChains`; `GetLegs`'s free rows, `find`, `link`, `unlink`,
  `release`; `Legs::hold_query`, `forget_query_on`, `hold_snapshot`, `forget_snapshot_on`,
  `local_get_of`, `end_local_leg`; the engine's `FaceLegs`, `face_legs`, `ChainsOf`.
- Bytes: to be read at the step's SHA; the walks read a face's legs alone, and the relation's code
  gains the free list and the unlink.

### 5.6 K4 read to the line, and why it stops here

TL1a is in this lane (`2133bbbdec`, `9a5e2f5a92`: `feab3f3e1f` and `401914c6d8` of U3, taken by
cherry-pick, the design note first because the TL1a record is written into it). K4 itself is not
written: read against the code, it changes the session core's send seam for every runtime, and two
of its parts need the main session's word before a line of it is kept.

**What holds the link today.** Every `SessionLinkActions` owns its link's sink in its transmit half
(`transport_tx.rs` @ `pub struct LinkTx<R: SessionRuntime> {`: `pub driver: R::LinkSink`), a
counted handle (`CellRc<D, LinkCount>` in the cooperative runtime, `SlotSink<D>` under
`session-slot`, `Arc<dyn BoxedLinkDriver + Send + Sync>` in the tokio one), and reaches the driver
only through `SessionRuntime::link_driver`. The 137 calls, by what they do:

| file | calls | what they are |
|---|---:|---|
| `reconnect.rs` | 78 | `SwappableLink`: a `BoxedLinkDriver` that forwards every method to the sink it holds under a mutex, so a reconnect swaps the link under the bundle (`swap`); 2 of them install the writer-only mark and the idle flush on the next link |
| `session_actions.rs` | 34 | the bundle's reach: sends and their room (`tx_staged`, `tx_fence`, the lease's pick-up, `block_first_acquire_for`), the link's facts read under the session's lock (`link_mtu_for`, `link_rx_capacity`, `batch_length_prefixed_for`, `link_ends`, `link_subject`), and the statechart's two link actions (`link_driver_open` → `open_blocking`, the close → `close_blocking`) |
| `transport_tx.rs` | 17 | the transmit half: a batch's send, its slots (`tx_slot_abort`, `tx_slot_spare`, the lease), `send_urgent`, `tx_fence` |
| `drive.rs`, `link.rs`, `bundle_tests.rs` | 4 | the drive loop's reach, the trait item itself, the tests' runtime |
| `wz-runtime-coop` (2), `wz-runtime-tokio` (1), `wz-session-mcu` (1) | 4 | the two implementations and a group's lent transmit |

**Why it stops.** K4's two rules meet two seams the code has no place for yet:

1. *"A call that receives the link from its caller."* The statechart calls the bundle's link actions
   with the bundle alone (`link_driver_open(&mut self)` and the close, generated from the session's
   SCXML), and the engine's turns call its sends the same way: no caller in that chain holds a
   row's send place, so none has a resolved link to hand. Either the actions become intents the
   step records and the holder of the send place carries out after it (as `link_life::carry` carries
   a life's effects), or each public send of the bundle takes `link: &R::Driver` and every caller of
   it, the tokio engine's and the tests' included, resolves first. The first is the sans-I/O form of
   section 3.3; it changes what the generated actions do, which is SCE's document as well as ours.
2. *"Not fallible."* A `LinkRef` resolves to nothing once its generation moved; with no sink in the
   bundle, the facts the bundle reads under the session's lock (the MTU, the receive capacity, the
   ends) are read off a link the session's lock does not hold. Either those facts are copied into the
   face's row when the link is placed (the life's `up` input, as `UpFacts` copies the peer's), or
   their reads become fallible, which the decision rules out.

`SwappableLink` is what `RowLink` replaces (a swap is a retire and a place under the row's
generation), but only where the link lies in a face's row: the tokio engine keeps no rows, so either
it keeps its own swap seam (a second form of the send path, which P2 and the size plan resist) or
its sessions hold their link in a row of the same shape.

**The steps, once those are answered**, each compiling on its own:

| step | change | removes |
|---|---|---|
| K4a | the link's facts the bundle reads copied into the row at the link's place (`LinkFacts` beside `UpFacts`) | the fact reads through `link_driver` in `session_actions.rs` (MTU, receive capacity, length prefix, ends, subject) |
| K4b | the statechart's open and close of the link recorded as intents of the step and carried out by the holder of the send place | `link_driver_open`'s and the close's `link_driver` |
| K4c | the transmit half handed the resolved link per send (`LinkTx` keeps no sink); the cooperative engine's send place resolves the row's `LinkRef`, a stale one answering `WriterGone` | `LinkTx::driver`, `LinkTx::link_driver` and its 17 calls, the sends and their room in `session_actions.rs` |
| K4d | a reconnect swaps the row's link by retire and place | `SwappableLink` and its 78 forwards |
| K4e | the trait item and its implementations | `SessionRuntime::link_driver` (`LinkSink` was to go where nothing names it; every runtime names it, so it stays: "K4e as built") |


**The main session's decisions on K4**, each by P2 (a sans-I/O core, one owner of each fact, one
shape for every engine):

1. *Intents.* The step's link actions (open, close, send) become intents the step hands out; the
   holder of the send place carries them out with the row's `LinkRef` resolved, and a stale handle's
   `WriterGone` is fed back to the core as an input. No SCE codegen feature is needed for this: the
   bodies of the statechart's link actions are wz's own (`session_actions.rs` @
   `fn link_driver_open(&mut self) {` and the close beside it, which today call
   `a.link_driver().open_blocking()` and `.close_blocking()`); the generated machine only calls
   them. They record the intent in the bundle's outbox, which the holder drains after the step.
2. *Facts copied at placement.* The link's negotiated facts are the row's from the link's placement
   on, written once where the link is placed and read under the session's lock with no fallible
   path; the driver is not asked again. Two of them are borrowed from the driver today and need an
   owned form in the row: `link_ends` (`LinkEnds<'_>`, whose `LinkEnd::Named` borrows the driver's
   text) and, on the heap profile, `link_subject` (`Option<&LinkSubject>`); `peer_credential_zid`
   is a value already and joins them. A reconnect is a placement, so it writes them again.
3. *tokio on a one-row `RowLink`.* The tokio engine holds each session's link in a `RowLink` of the
   same shape; `SwappableLink`'s forwarding is deleted, not kept as a second mechanism.

The steps K4a to K4e above stand, in that order, one commit each, each deleting the `link_driver`
calls it moves.

**K4a as built**, in two commits. The link's facts are the transmit half's own from the link's
placement on (`wz_session_core::link_facts`): `LinkFacts::of` copies them from the driver once,
`PlacedFacts` holds them in `LinkTx`, `SessionLinkActions::place_link_facts` writes the next link's
over them (the tokio reconnect calls it after its swap). The scalars (MTU and length prefix per
class, receive capacity, wire reports, carriage apart per class, proven zid, the subject's kind)
are words a send reads with a load; the ends (`HeldLinkEnds`, owned text) and, with `alloc`, the
subject are under a lock of the runtime's and lent to a reader for the read.

- Removed: the bundle's reads of `link_mtu_for`, `link_rx_capacity`, `batch_length_prefixed_for`,
  `peer_credential_zid`, `link_subject`, `link_ends` through `link_driver`, and the wire-report
  reads in `emit_on_link` and `keepalive_deadlines`; `SessionLinkActions::link_subject` and
  `link_ends` (borrowed from the driver), `InterceptorContext::link_subject`.
- Added: `link_facts` (`LinkFacts`, `FactWords`, `PlacedFacts`, `HeldLinkEnds`), `LinkTx::facts`,
  `placed`, `place_facts`; `SessionLinkActions::place_link_facts`, `with_link_subject`,
  `with_link_ends`, `link_kind`; `InterceptorContext::with_link_subject`.
- Cost to read: every `LinkTx` (a group's too) holds seven words, the ends and the subject's lock;
  a subject-narrowed rule takes that lock per message where it borrowed the driver's field before.

**K4b as built.** The two link actions record an intent (`wz_session_core::link_intent`) in their
link's `LinkState::intents` and do no I/O; `drive::step_session` raises the event and then carries
the intents out (`SessionLinkActions::carry_link_intents`, the open before the close). Every step
of a session's machine outside the tests goes through it: `drive.rs` (14), `transport_timers`,
the tokio open loops and armed wake (8), the cooperative pump's activation (2). The carry still
reaches the driver through the bundle's sink; K4c hands it the resolved link.

**Where K4c stops.** K4c's two rules need two answers the decisions above do not give yet:

1. *A send that is not a step's.* An application's put reaches the bundle from the caller's
   thread, not from a step a holder drains after; as an intent it would wait for the next step of
   the link's machine, and as a call that takes the link it needs the link from a caller that holds
   no row. Which of the two each public send becomes (or a third: the bundle holds a handle that
   resolves per send, `R::LinkPlace` beside `R::Driver`, and a stale one answers `WriterGone` to
   the send's own disposal, which already closes the send gate) decides every send's signature.
2. *Reclaiming a retired link under concurrent senders.* `RowLink::drop_retired` asks its caller
   to exclude every resolve of the row. The cooperative engine's senders resolve under the face's
   slot and the send place; the tokio engine's senders resolve from any task with no common hold,
   so a one-row `RowLink` there needs a hold every resolve takes (the work `SwappableLink`'s mutex
   and its clone of the sink per send do today), or a link kept until the session ends.

**K4c as built** (the main session's word on both open seams: a send that is not a step's is
not an intent; every resolve takes the row's send-place hold). `SessionRuntime` gains
`LinkPlace`, `LinkHold<'a>` (derefs to the driver), `place_link` and `hold_link`; `LinkTx`
keeps `place` and no sink, and every send, room question and lent slot of the transmit half and
of the bundle resolves it per call (`LinkTx::hold`). A place that resolves to nothing answers
`LinkSendOutcome::Dropped(WriterGone)` into the emit's disposal, which closes the send gate; a
wait answers `LinkRoom::Gone`, a reservation a trivial permit, a lent slot of a retired link is
counted lost. `row_link` moved to `wz-session-core` (one shape for every engine) with
`HeldRow`: the place's hold is a count every resolve takes before it reads the generation and
the reclaim of a retired link reads after its retire, so the drop waits for no hold and a resolve
never waits (a flush its link runs on the sender's thread resolves again inside a send). The
cooperative and the tokio profiles bind their counted sinks as places, which always resolve:
TL1b turns the cooperative one into the row's `LinkRef`, K4d the tokio one into a row of its own.

- Removed: `LinkTx::driver`, `LinkTx::link_driver` and its calls, `SessionLinkActions::link_driver`
  and its calls (sends, room, lease pick-up, fences, staged notices, queue shape, writer-only,
  the carry of the open and the close), the keepalive's wire-report read through the sink.
- Added: `LinkTx::hold`, `LinkTx::place`, `LinkFacts::none`, `row_link::HeldRow`, `RowHold`.
- Bytes per link: 0 (the place is the type the sink was, on both profiles).

**K4d and K4e as read, not written.** K4d: the tokio place becomes a row its session owns by
value (the generation its sends resolve kept as a word the placer moves), replaced by retire,
reclaim at no hold and place; the session keeps its writer-only ask as a flag of its half and asks
each link placed again; the idle flush is offered to each placed link by the supervisor, which
sets the session's batching by the link's answer; `SwappableLink`, `LocalSwappableLink`,
`LentSlots`, `IdleFlushHold` go with the swap-seam tests of `session_glue`, `lent_slot_send`
and `session_close_ingress`, which move to the placement. K4e: `link_driver` goes from the trait
and its three impls, `LinkSeed::open` reads the placed facts' ends, the group's lent transmit
(`wz-session-mcu` `lent_tx`) reads its driver through its place, and the `LinkSink: Send + Sync`
bounds of the tokio crate go (each is paired with the bundle's own `Send + Sync` bound).

**K4d as built**, in three commits. `row_link` gains a resolve by the generation's word
(`RowLink::place_word`, `HeldRow::hold_word`, which refuses a word that names no live link), for
a holder that reaches the row through its owner and keeps no address. On it,
`wz_session_core::owned_row::OwnedRow` is a link's row owned by value: the row, the word every
send resolves, and a placing word that makes one retire or placement run at a time. The tokio
profile binds it as its place (`LinkRow`), as the core's test runtime does. A reconnect places
the next link with `session_glue::place_next_link`: the link is vacated
(`SessionLinkActions::vacate_link`: the send gate closed, a frame open in a slot it lent moved to
the heap stage, as off a link that leaves an aggregate), the next link is offered the idle flush
(`offer_idle_flush`, which sets the session's batching from the link's answer), the row retires,
reclaims once no send holds the link and places, and the placement is reported
(`link_placed`: the facts written, the writer-only ask made again from `LinkTx`'s flag). A send
that holds the link keeps it through the ask, which is refused and asked again.

- Removed: `SwappableLink`, `LocalSwappableLink`, `LentSlots`, `IdleFlushHold`, `StagedPull`
  and their tests; `SessionLinkActions::place_link_facts`; the supervisor's seam handle.
- Added: `owned_row`, `RowLink::place_word`, `HeldRow::hold_word`, `LinkTx::ask_writer_only`,
  `ask_placed`, `SessionLinkActions::vacate_link`, `link_placed`, tokio's `LinkRow`,
  `LinkRowHold`, `offer_idle_flush`, `place_next_link`.
- Changed: a frame open in a lent slot at a placement leaves on the next link from the heap stage
  (the seam sent it on the old one); a link that refuses the idle flush runs the session unbatched
  (the seam flushed on the sender's thread).
- Bytes per link: the tokio place 16 B to 48 B; the writer-only flag on every profile.

**K4e as built.** `SessionRuntime::link_driver` and its three implementations are gone. A
bundle's link is placed first and its facts read through the place's hold
(`LinkFacts::placed_in`), and `LinkSeed::open` writes the stats labels from those facts' ends;
`LinkTx::over_place` makes the half over them. The group's lent transmit resolves its driver through
its place (`hold_link`). The tokio crate's 57 `LinkSink: Send + Sync` bounds are dropped (each
was paired with the bundle's own). `LinkSink` stays: it is the type a link is handed to a session
in, which `place_link` places.

**The placement's copies, removed.** What K4a copied at a placement and no send reads is asked of
the link when it is read: its ends (`LinkTx::with_ends`, and `LinkSeed::open` asks the link in the
place for the stats labels) and its subject (`LinkTx::with_subject`); the lock that held each is
gone. The facts a send reads are written from the driver straight into `FactWords`, each asked of
the driver once and each word written once (`FactWords::place`); `LinkFacts`, the value copied
between the driver and the words, is gone, and a reconnect's `link_placed` writes the facts from
the link its place holds (`PlacedFacts::place_in`). Read on the client form's explain: the copy of
the ends was some 565 B of `place_link_session`, the subject's clone 345 B.

**What the explain taught about bodies in and out of line.** Each step below was read on the
client form's explain against the commit before it.

- A body moves out of line when it is several times the cost of the call it leaves at each site:
  the intents a step carries (some 100 B, inlined at nine sites, called after the step returns,
  so the step's stack is unchanged) and the drop of a link's parts, which a read's let-go copied
  beside `drop_link`'s own, came out smaller (-1,149 B the two).
- A small body called from many sites stays inline. `hold_link` (the place's match and the row's
  generation check, some 43 B a site at sixteen sites) out of line grew the client by 35 B and the
  api by 167 B: the body is 30 B, so each site saved little, and each caller that made no call
  before now saves registers and spills what lives across the call, and loses the fold of the
  match into its own `if let`. It also adds a call to every send; reverted.
- A body with one caller gains nothing out of line; its growth is read in what it does, not in
  where it lies.
- A value moved through an `Option` costs a copy at each `?` and each return: a look written
  into the turn its caller holds (`CoopEngine::look`), rather than returned, and a link's parts
  made in the face's place (`FaceSite::hold_made`) and dropped there (`FaceSite::drop_parts`),
  rather than moved in and out, removed those copies (-392 B the look).


### 5.7 S1 as built, and its remaining commits

S1 carries K3b (5.5). Built so far, each commit compiling alone and deleting what it replaces:

- **S1a, K3b's columns** (`a72bc0eb78`). The read half's columns are one type of the session core,
  `wz_session_core::face_read`: `FaceDue` (the life's and the pump's due, one word each, the
  earlier read with `earliest_us`) and `FaceMarks` (the row's `RowKind`, `Free`, `Face` or
  `Group`, and its rest in one word written under the session's lock; the quiet deadline in a word
  of its own written by the slot's holder). Each is a `WordCell`: an atomic with `threads`, a
  cell without. The engine's `ReadHalf` holds them in the face; a table of one face keeps the due
  alone. Removed: `DirectFace::holds_face`, `holds_group`, `rests`, `quiet`, `quiet_until_us`,
  `due_us`, `walked_to`, `note_due`, `mark_quiet`; `DirectSlot::life_due_us`, `pump_due_us`,
  `noted_us`, `due_us`. No noted copy of a due is kept: a read of many faces loads the rows'.
- **S1b, the faces' due has one holder** (`7665989d86`). `Core::link_due_us` goes; the read hands
  `idle_wait` the rows' earliest due. The one face's due test reads the due its wait is given off
  the row (the internal it read, `link_due_us`, is gone).
- **S1c, the walk carries its frame** (`2a3314ef27`). `drive::LentDatagram` (a datagram's bytes
  and `UnitFrame`, the `RxBytes` it lies in where the link lent one) is what a receive dispatches;
  `LentWalk::with_frame` and `InPlaceRecord::frame` carry it to each record, and a lent Request's
  value and attachment are handed on as ranges of it (`query/in_place.rs` @ `fn in_frame`), as the
  owned projection hands them. Tokio's face pump dispatches its `RxFrame` so; the pin is
  `wz-runtime-tokio` `files::query_reply_e2e::a_query_value_and_attachment_reach_the_handler_as_ranges_of_the_frame`.
- **S1d, the walk** (`1051427537`, on the merge of `l3-parity-1130`, `843c2c1965`). The walk is
  `wz_session_core::face_read`'s: `ReadInput` (`Batch`, `Resume`, `Due`), `Walked` (`Done`,
  `Owed`, `Ended`), `RecordHand` (`record`, `event`, `fragment`, `end_records`,
  `takes_another`, `reads_on`, `owes`), `FaceRx` (the face's receive as the walk drives it) and
  `FaceRead::walk`, whose body is the step the cooperative read made: the bookkeeping where the face
  is due, the run of the units an established link holds, the bookkeeping again where the run took
  none. A hand that owes stops the walk after its record (`Walked::Owed`), its sink refusing the
  frame's next record (`HandSink::takes_another`). The cooperative pump is a `FaceRx` (`PumpRx`:
  the slot's Router lent for each unit) and `DirectSink` the hand, H1's `entry_of` reached from
  `RecordHand::record`; a group's step hands its records to the same hand through `HandSink`.
  `SessionPump::walk_datagram` walks a datagram its owner read (`Batch`). Removed: `DirectSink`'s
  `EventSink` impl, `step_pump`, `take_held_input`; the slot's lend of the pump's parts to the walk
  is `CoopEngine::walk_pump` until S1e moves the parts into the row. No cooperative read hands a
  `Batch` or owes yet: `Owed` and the `Resume` after it are D1's, at S1g. The table's "coop override
  of `walk_lent`" does not exist on this base (`DirectSink` took the trait's default), so nothing of
  it was removed. `FaceRead` borrows its receive here; S1e makes it own the row's `transport`
  column, the receive written in place at placement.

- **S1f-1, one carrier of a face's life.** `FaceLook { core, at, io }` (`wz-capi-coop/src/engine.rs`)
  is the one `LinkIo` of both forms of the engine: the life, the clock, a dial given up, the
  refusal a handshake's end or a loss leaves, and the departure are its own; `FaceIo` is the
  form's I/O (`keep_refusal`, `end_link`, `lose`, `bring_up`, `take_out`, `begin_handshake`,
  `dial`), `DirectIo` the read's (the engine, the face, its slot) and `RoundIo` the round's (the
  face's id, the dial the step read, the refusal the pass ends with). `drive_link` and the round's
  `give_face` look through `link_life::look`; the round's `carry_out`, handed effects its step
  already read, carries them through `carry`. Removed: `DirectLinkIo`, `RoundLinkIo`, the round's
  own tell of the life in `give_face`. No behaviour changes: each effect makes the calls it made, in
  the order it made them, the refusal kept before the link goes. `SessionState::look` waits for the
  face records to leave `LinkSupervisor` (S1h): the life is still the record's.
- **S1g-1, the read's turn in the open's order.** `face_turn` looks at the life where it is
  due, steps the pump, and makes the look that step owes in the same turn where it moved the link
  (its session established, its pump ended) or the life's time came, rather than leaving it to
  the next read; `carry_look` carries out each look (the place's pay, the tokens, the replay's
  turn). The open is `look(dial, Open)` and then that turn on the dial row, a wait between, until
  a turn brings the link up; the reason the last endpoint failed is the turn's own
  (`LinkTurn::end`). `tests/open_turn.rs` pins it: the open turns its face as a read does, looks
  after a step once, after the step that established the link, and waits for nothing after it.
  Removed: `open_turn`, `open_wait`, `Takes::open_looks` (now `walk_looks`). `life_turn`
  stays as the look itself until the pump's one wait over the rows replaces `read_pass`.
- **S1g-2, one turn of a face for every pass.** `row_step` is the read's turn of a face: with
  nothing of the session held it reads off the row and the facts whether the look is due
  (`look_due`); where not, it steps the pump with no look and makes the look in the same turn only
  where the step moved the link (its pump ended, a chain staged); where it is, the face is turned
  whole (`face_turn`). Removed: `quiet_step` and its clearing of the quiet mark for the next read.
  The pin is `tests/listen_host.rs` `a_link_a_step_ends_is_looked_at_in_that_turn`.
- **S1g-3, one wait, then the rows.** A read is `pump_wait` then `turn_rows`, the read task's
  loop the two again while its run stays steady. `pump_wait` is the one wait over the rows: the
  kept set served with nothing held (`pass_on_kept`, now `Break` with the pass's reading, or `None`
  where the read ends, or `Continue` with the bound of the wait to gather), else the gathered wait, or behind the leading
  read; then the quiet pass's one take. `pump_wait` answers a `ControlFlow`: `Break` with the read's
  answer, `Continue` with what the wait leaves the turn. Removed: `read_pass` and `KeptPass`. `KeptWaits` stays as
  the pump's state across its passes.
- **S1g-4a, the slot keeps no pointer into its row.** `DirectSlot` held two pointers into the face
  whose slot it is (`read`, the read half, and `row_due`, the row's due word), so its methods could
  write the row's words without the row. They are gone: every method that writes the row's words
  takes the row (`DirectFace`), whose fields a holder of the slot reaches as it reaches the slot
  (`drop_pump`, `drop_link`, `let_go`, `let_go_receive`, `owes_placing`, `clear`, `seat_group`,
  `next_input`, `wait_due`, `group_turn`). The slot's own drop drops the pump alone
  (`drop_receive`): the row, dropped with it, ends what its words held. Next, S1g-4b: the slot's
  columns move into the row's read column type, one per lock (TL4 below), and `DirectSlot` goes.
- **TL4 in S1g-4, by the hold that writes each field.** With `threads` a face is reached under two
  holds: its read slot (the pump's step: receipts, the lease, keep-alives) and its send place (every
  send: sequence numbers, lent slots). One hold for both would put the send place around the pump's
  step, and a step hands records out to callbacks that send (`DirectSink::drain_pushes`), which
  would then wait on the place their own read holds. So the halves are split by the hold that
  writes each field: `LinkState::tx` (`transport_tx::LinkTx`, the transmit half) is written only
  under the send place, and a write the pump owes it (a keep-alive, an acknowledgement) takes the
  place for that write alone, after its records, as a send does; the stamps and the due
  (`StampWords`, `DueWord`) are already words, written by the read and read by anyone. Before the
  locks inside `LinkTx` come out, each field the step writes is listed against its hold, and the
  session's kernel likewise; a field both holds write stays a word. Without `threads` both holds
  are the confined form's cells already.
- **TL4's field split, the inventory (read on `02a2916bcc`).** Every lock of a link's two halves
  that the direct form reaches, with its writers (`session_actions.rs` `sa:`, `transport_tx.rs`
  `tt:`) and the hold each writer runs under there: the read slot (the pump's step, the handshake,
  the look), the send place (a send of the program's, a replay's turn) or the session's lock (a
  placement, an aggregate's join). The hold is read off the caller's role in the direct engine and
  is to be confirmed at each code step by the step's own test.

  | field | writers | holds | split |
  |---|---|---|---|
  | `LinkState::transport_deletion_taken` (`R::Mutex<bool>`) | `peer_deleted_transport` sa:9357, `reset_for_reopen` sa:15870; read by `take_transport_deleted`, `out_of_band_signalled`, `out_of_band_owed` | read slot | a word, the read's |
  | `LinkState::close_reason` (`R::Mutex<Option<CloseReason>>`) | `stage_close_reason` sa:16582 (the machine's duty), `send_close_frame_with_reason` sa:17184, `reset_for_reopen` sa:15865 | read slot, and the send place where the program closes | a word: two holds write it (built: \`LinkState::close_reason\` and \`set_close_reason\` over \`CloseReason::word_of\`) |
  | `LinkState::link_lease` (`R::Mutex<Option<LinkLease>>`) | `install_link_admission` sa:9503, `install_placed_link_admission` sa:9516; read by the admission checks sa:9529 to sa:9610 | session's lock, at the placement, before any step | a fact of the placement, as `PlacedFacts` |
  | `LinkState::declared_reliability`, `priority_range` (`transport-multilink`) | `set_link_reliability` sa:6975, `set_link_priority_range` sa:6985; read by `reliability` sa:2301 and `TxRoute::select_link` tt:1091 | read slot, at establishment, before the send gate opens | facts written before the gate opens; not in the twin's build |
  | `LinkState::shm_rx` (`session-extshm`) | `acknowledge_shm_slice` sa:8485 (a receive), the Open handshake sa:8782, sa:8815, `withdraw_shm_rx` sa:8711; `shm_take_handoff_update` sa:8833 (a send) | read slot and send place | stays a lock: one value both halves move |
  | `LinkTx::shm_tx` (`session-extshm`) | `keep_declared_handoff` sa:8758 (the Open sent); read by `shm_tx_over` sa:11672 for each send | read slot, during the handshake, before the gate opens | a fact of the handshake |
  | `LinkTx::stats_slot` (`transport-stats`) | `add_link` sa:7054, `del_link` sa:7089 | session's lock, at an aggregate's join | a fact of the placement and the join |
  | `TransportTx::conduits` (`R::Mutex<BatchTx>` a priority) | `push` tt:1815 (a send), `drain_conduits` tt:1495 and `send_open_lent_batches` tt:1535 (a send's flush and the step's), `abort_lent_batches` sa:4591 and `move_lent_batches_off` sa:4621 (a loss, at the look) | send place, read slot, session's lock | the send place's: the step's flush and a loss take the place for that write, as a send does |
  | `TransportTx::fragment_credit`, `lanes`, `metrics` | `set_fragment_credit` tt:210 (establishment), `take_fragment_credit` tt:243 (a send); `shape_lanes` tt:276 (placement); `metrics` tt:310 from sends, receives and the stats doors | establishment and the send place; placement; every hold | credit: the send place's once the gate opens; lanes: a fact; metrics: a lock (every hold records) |

  The session's kernel (`SessionCore`: `facts`, `held_answer`, the four handshake chains, `auth`,
  `egress_reply_gate`, `declaration_cache`, `declaration_sync`, `node_ids`, `OutOfBandState`) is
  read the same way at the step that takes its locks out. The first code step made
  `close_reason` a word: the read's tell of a link's facts at every step of its pump took its
  lock (`DirectSlot::tell_facts`, `SessionLinkActions::close_reason`). `transport_deletion_taken`
  is `transport-multilink`'s, not the twin's, and follows with the multilink facts. Next are
  the conduits under the send place, whose test is a step's flush that finds the place held by a
  send waiting for it rather than writing beside it.
- **TL4's conduits, in three commits.** C1 (built): every take of a conduit's lock goes through
  `TxConduits::with_conduit` and `try_with_conduit` (`transport_tx.rs`), the only code that names
  the lock; the send's push, a drain, the lent batches' send, a group JOIN's `advertise`, the
  loss's `abort_lent_batches`, `move_lent_batches_off` and the gauge `batch_staged_messages` call
  them. C2: each take in the direct form with `threads` is made with the face's send place held,
  checked where it is taken: a test build's take asks the runtime whether the calling thread holds
  the place (a mark the place's hold writes), and the suites run with the check. The takes that do
  not hold it today are named by that run; the reading of their callers says which: the loss's
  `abort_lent_batches` and the reconnect's `move_lent_batches_off` are made at the look, under
  the session's lock, which a send takes after the place, so they become owed to the place and paid
  after the lock as `DirectSlot::pay_site` pays the place's change; a flush of the writer's window
  made by the pump's step takes the place for the flush alone. C3: the conduit's lock is the
  runtime's choice (a lock kind of its own beside `Runtime::Mutex`), every runtime but the direct
  form's keeping its mutex, the direct form's a cell whose every take C2's check proved under the
  place: one lock fewer on every send, and a droppable send's try of a conduit, which another send
  of the face can no longer hold, becomes its try of the place, which `LinkRooms` already answers.
- **TL4's conduits, read by C2: they keep their lock.** C2's check (`c27998ce91`, reverted) named
  the takes of a conduit made outside the face's send place: the pump step's keep-alive
  (`FaceRx::serve` to `drive::judge_keepalive` to the session's send) and every write of a
  group's (its step's JOIN through `GroupTxStage`, its program's sends). A group has no other hold
  than its conduits' locks: its senders on any thread and its step meet there, which is why its
  limits drop a message behind a held conduit at once (`GroupTxCore::new`). A face's step could
  take the place for its keep-alive only by waiting on it, and a sender holds the place across its
  wait for room on the link: the read would then stop reading for as long as a send waits for the
  peer to read, and two peers sending into full buffers would wait on each other until
  `wait_before_close`. zenoh-pico's reader never takes its transmit lock (its keep-alive is its
  lease task's); the direct read is both, so its step must not wait on the place. A conduit is
  therefore written under two holds, the place's sends and the read's step, and by TL4's own rule
  it stays a lock: an uncontended one on a send, since the place already orders a face's sends,
  contended only by the step's keep-alive and flush. C3 is not made. C1's funnel
  (`TxConduits::with_conduit`, `try_with_conduit`) stays: the one place the conduit's lock is
  named.
- **TL4, the kernel's locks against their holds.** Read on the same terms as the link's half: the
  handshake's (`facts`, `held_answer`, the four extension chains, `auth`, `shm_auth`) are written
  and read by the step that runs the handshake, and taken once a session, off every send's and
  every receive's path; `declaration_cache` and `declaration_sync` are taken by a declaration and
  by a replay's turn, not by a message; `node_ids` once at the open; `egress_reply_gate` is read
  only where its flag (`egress_reply_gate_set`, a load) says a gate stands. The one taken at every
  step was the out-of-band requests' (`OutOfBand::staged`, from `out_of_band_owed` and the coop
  pump's `owes_out_of_band`): the requests are written by two holds (the program's close and a
  sender's congestion, the loop's take), so they stay behind `R::Local`, and whether one is staged
  is now a flag the raise and the take write as they let go, which the step loads. No other kernel
  lock is on a message's path; they stay.

The commits still to write, in this order:

| step | change | deletes | gives its place to |
|---|---|---|---|
| S1d | `face_read::{ReadInput, Walked, RecordHand}` and `FaceRead::walk<H: RecordHand>` over L2's receive, the batch a `LentDatagram`; the cooperative read hands records through it | `DirectSink` as an `EventSink`, `take_held_input`, `step_pump`, the coop override of `walk_lent` | L3P H1's `entry_of` (moved, not rewritten: S1d is written on H1 once the main session has merged `l3-parity-1130`); MP4's direct hand |
| S1e | the row's `transport` column: the link session (pump and records) and its Router in `FaceRead`, written in place at placement | `DirectSlot::pump`, `records`, `router`, `lend`, `RouterCell`, `place_link_session`'s slot half | TL1d (1): a row word says whether the link's actions are placed; a placement that finds them still placed (`threads`: `site_owed` parts holding the old actions until `pay_site`) keeps the link opened with its handshake owed, and the next look begins it after its pay; `take_link` pays before it takes the session's lock, and `let_go` owes the emptying rather than forgetting it. TL1d (2): the pump's actions handle is a placed reference into the row, counting nothing, not a `CellRc` |
| S1f | `FaceLook` over `FaceIo`, the one `LinkIo` of both forms (S1f-1, built); `SessionState::look` once the face records are the core's (S1h), `carry` unchanged | `DirectLinkIo`, `RoundLinkIo` | TL1d (3): at `take_out` the record is set `Link::Idle` before the slot is cleared |
| S1g | the pump: one wait over the rows (`FaceDue`, `FaceMarks`), `walk` until `Done`, the owed calls made with no lock, `look` where due; the read task runs it; the open: `look(dial, Open)`, then its own row turned by `row_turn` after each wait of its own, with no read's pass, until it is up (`receive-one-reader.md` 4.6, D1.7, the later and measured decision) | `open_turn`, `open_wait` (folded into `open_turns`, the open's one body), `life_turn` (into `look`), `read_faces`, `read_pass`, `face_turn`, `pump_turn` and `walk_pump` (into `walk`), `quiet_step`, `DirectFaces`, `DirectSlot`; the supervisor's `Face` record keeps the link and the dial only | L3P D1's hand-out (after `Walked::Owed`); MP5's blocking read; W1's read-once and W7's dequeue timed by the rows' due |
| S1h | tokio's face pump on `walk` | `EventSink` and `walk_lent` where no group reads through them (the group's arms go with S2) | |

S1g read against `f6abb95be7`: none of the bodies in its deletes column is left (`open_turn`,
`open_wait`, `life_turn`, `read_faces`, `read_pass`, `face_turn`, `pump_turn`, `walk_pump`,
`quiet_step`, `DirectFaces` and `DirectSlot` as types; `tests/open_turn.rs` keeps the name of the
behaviour it pins, and `ArenaPart::DirectFaces` names the face table's rows in the arena's plan).
`LinkSupervisor` holds no face record: each method is handed the session's table of them
(`FacePlaces`). The engine's `Face` record keeps the link, the link a dial made with its owed
handshake, and `FaceUp` (`replay`, `facts`), which moves with S3 (5.10, r3). S1g is closed.

What changes for the lanes that wait on S1: L3P D1 writes its owed list against S1g's pump, and its
`hand_out` is called where `Walked::Owed` returns; H1's `DirectSink::entry_of` is the body S1d
moves into `RecordHand::record`, so `l3-parity-1130` merges before S1d is written. MP5 reads a
group row's due and rest from `FaceDue` and `FaceMarks` (`RowKind::Group`), already built. W7's
wait is timed by `CoopEngine::faces_due_us`, the rows' `FaceDue`, handed to `idle_wait` as a
parameter (S1b).

### 5.8 P1 read to the line, closed with no bytes

Read on main's explain at `f9c1237d46`, on the twin (`pico-api-coop-nostd`) and the client
(`pico-client-coop-nostd`), before anything was written:

- **The twin keeps the impl.** It builds `advanced` (its case forbids no `ADVANCED`), so the row's own
  condition, a build without `advanced` and `engine-tokio`, excludes it, and the advanced host's
  `EngineSubscriber<E: EngineHolder>` still takes the trait as its bound.
- **No dispatch is left to delete.** Without `engine-tokio` the door's `Engine` is the engine's own
  type, so every call is static: the explain holds no table of the trait's methods. The trait's
  method symbols (twin 12,976: `get_on_wire` 5,000, `declare_entity` 2,912, `face_link_at` 1,198,
  `declare_filtered` 865, the rest under 900; client 3,679) are the doors' work itself, the same
  bytes as inherent methods.
- **The port's key step is one body.** `wz_capi_port::declare_request` is 2,050 on the twin
  (`declare_entity` 1,060, `declare_filtered` 674, `OwnDeclaration::take` 339, `settle` 22) and
  1,243 on the client (398, 484, 339, 22); `declare_entity_on_wire` inlines into it and one
  `declare_row` stands out of line. A declaration on the core still takes the key, names it and
  settles the hold, so these bytes move with the code and do not go.
- **What the client pays for nothing.** It builds neither `queryable` nor `liveliness`, yet the
  port's order carries both kinds' sinks, and the engine's `NotBuilt` arm drops them: the drop
  glue of `EntityOrder` is 284 on the client (135 out of line, the rest inlined at three callers).
  It goes when the port's vocabulary is the build's (the capability features of `wz-capi-port`),
  not by a step of P1: the order states a queryable only with `queryable` and a token or a
  liveliness subscriber only with `liveliness`, each turned on by the crates that compile that
  kind, and an engine's one arm for any other kind compiles to nothing where the order has none.

The estimate of section 5 (-4,000 to -7,000 twin, -300 to -800 client) was read before E5 merged the
per-kind doors into one declaration, and counted the lodge (twin 2,278, client none), which goes with
P2 and section 3.5. The sum of section 5 drops P1's share.

#### The lodge after P1: L1 and what stays

Read on main's explain at the integration tip of 2026-11-30 (`pico-api-coop-nostd`): the lodge's
frames (`wz_capi_port::lodge`) are 2,278 B, in three holders of values shared by counts.

| holder | frames (B) | what it shares, and why by counts | goes with |
|---|---:|---|---|
| the advanced subscriber's host | 1,136 (`declare_subscriber_state` 283, `periodic_job` 269, `GetCancel`'s drop 123, `end_get` 121, `let_go` 112, `drop_advanced_subscriber` 103, `ze_declare_background_advanced_subscriber` 103, `let_go_weak` 22) | `Shared<E>`: the per-source machine behind the host's own lock, reached by the subscriber's callbacks, jobs and gets | advanced-as-kind 9.8 (B7, its S5) |
| the connectivity hub | 704 (`z_open` 449, `release_raw::<HubWatch>` 116, `PicoSessionExt`'s drop 76, `ListenerState`'s drop 63) | the listeners' table, reached by the session, by each listener's handle (which may outlive the session's) and by the engine's watch of its faces (whose sink is copied out of the engine's lock before it is told) | L1 below |
| the cancellation token | 306 (`get_door` 162, `register` 63, `z_cancellation_token_new` 35, `release_token` 26, `end_get` 20) | zenoh-pico's token is counted (`_Z_OWNED_TYPE_RC`): a clone and its original are one cancel | stays: the count is the token's meaning |

**L1, the hub with one holder.** Today the hub and its watch are lodged in places of the session's
memory, each place holding a count of that memory (`wz_capi_coop::lodging`), so a listener that
outlives the session's handle, and a tell already copied out of the engine's lock, still find the
hub. A hub with no count of its own needs a holder whose life covers every one of those reaches,
and the session's memory is that holder already: a listener's place holds its session's engine
(`object_slot::Lender`), and the engine's watchers do not outlive the engine. So:

- the cooperative engine keeps one value of the ABI's for the life of its memory: laid out by the
  open's plan, written at the open, dropped by the memory's teardown after the engine's watchers;
- the hub is that value. Its watch is a row sink over it whose retain and release do nothing,
  sound because no copy of the sink outlives the engine, and a listener reaches the hub through its
  place's engine. The session's handle shuts the listeners at the close as it does now;
- deleted: the lodging table (`wz_capi_coop::lodging` 362, `lend_lodging` 111 in frames,
  `HeldPlaces::with_lodgings`, `PlaceLender::lend_lodging`, the open's `LodgingPlaces`),
  `Strong<Connectivity>` and the counted `HubWatch`.

One holder, no second: the hub is never counted and never copied; every reach borrows it within
the life of the memory it lies in, which the reach's own count of the engine already holds.
Twin: -1,177 gross (704 + 362 + 111), about +200 to +400 for the kept value's write and the
listener's reach, so -500 to -800 net; client 0 (no connectivity). It is written once K1 has
merged, since the open's lodgings and the memory's teardown are in `engine.rs`.

### 5.9 2b-core: the split of `Core`, the map

The main session's ruling (a): `Core` becomes two owners and what neither holds, so a look borrows
the session half and the link half apart: `Core { link: EngineHalf<L, C>, session: SessionState<..>,
.. }`, `EngineHalf` owning what the links run on. The code cut waits for the size batch to land on
main (`orw-s3-1130`, `u26-1201`, `adv-1201`, `u5-1201`), so the field moves are made on a main
that has the other lanes' cuts. This map makes that cut mechanical. It was read off
`orw-s3-1130` at `fd257c22cb` by walking each `impl Core` block and each method's `self.<field>`
and `self.<method>(`, closed over the calls between `Core`'s own methods.

`Core` has 106 methods of its own: `engine.rs` 73, `engine/direct.rs` 1, `engine/told.rs` 8, `engine/replay.rs` 18, `engine/faces_added.rs` 6. (The
430 counted before were every method of `engine.rs`, `CoopEngine`'s among them.) The accesses
to a field that moves to `EngineHalf` are 121 inside those methods and 121 outside them
(`engine/faces_added.rs` 4, `engine/direct.rs` 48, `engine.rs` 69), through a guard of the session's lock
(`held.0`, `core.0`, `state`). Each becomes `<receiver>.link.<field>`; the compiler names any
receiver the count missed.

**The owner, as built.** The two owners are the session (`SessionState`) and the engine's half
(`EngineHalf`, `Core::engine`): everything of the engine that is not the session. The fields the
first reading left as "the rest" and that methods read (`config`, `policy`, `released`,
`tickers`, `places`, `face_chains` and their test counters) are the engine's half's too, so the
I/O of a look (`FaceIo`, which the session is lent to per call) holds the whole of what is not the
session. `Core` keeps, after the session, only what is held to be dropped in its order
(`registry_lend` in the round, `_handle`, `_steps`, `_admission`, `_state`, the arena last).
"Core, link half" and "Core" in the method table below read as the engine's half.

**The fields.**

| field | owner after | why |
|---|---|---|
| `local` | `EngineHalf` | the tasks and their runtime: the driver of the links |
| `clock` | `EngineHalf` | the clock the links and the driver read |
| `transport` | `EngineHalf` | what the links carry |
| `session` | session half (`SessionState` and its holds) | what the session declared and asked, and its face table |
| `registry_lend` | session half (`SessionState` and its holds) | where the registry is lent to a pass of the tasks |
| `rooms` | `EngineHalf` | the links' waits for room |
| `wake` | `EngineHalf` | the stack's wake a read waits on beside the links |
| `rx_shares` | `EngineHalf` | the pool of the links' receive buffers |
| `entropy` | `EngineHalf` | the draws of the links' handshakes (and the zid at the open) |
| `config` | `EngineHalf` | the config both halves read |
| `policy` | `EngineHalf` | the policies both halves read |
| `released` | `EngineHalf` | whether the close let go of both |
| `retired_groups` | `EngineHalf` | what the groups' links received |
| `group_pace` | `EngineHalf` | the pace of a group's joins |
| `links_settled` | `EngineHalf` | the links as the last move left them |
| `ledger` | `EngineHalf` | when the step's bookkeeping is owed: read off the links' moves |
| `due_left` | `EngineHalf` | the session's due as the links left it |
| `due_readings` | `EngineHalf` | a test count of that due |
| `services` | `EngineHalf` | a test count of the step's bookkeeping |
| `clock_reads` | `EngineHalf` | a test count of the clock |
| `link_polls` | `EngineHalf` | a test count of the moves of the links |
| `links_let_go` | `EngineHalf` | a test count of the links let go of |
| `filter_rows` | `EngineHalf` | a test count of the write filter's lookups |
| `epoch_reads` | `EngineHalf` | a test count of the send epoch |
| `plan_links` | `EngineHalf` | a test count of a put's plan |
| `group_reads` | `EngineHalf` | the steps that read a group's datagram |
| `group_places_made` | `EngineHalf` | a test count of the group places made |
| `task_clock_reads` | `EngineHalf` | a test count of the tasks' clock |
| `tickers` | `EngineHalf` | the program's periodic jobs |
| `session_time` | `EngineHalf` | the epoch every link measures on |
| `places` | `EngineHalf` | the ABI's places of the entities |
| `_handle` | `Core` (rest) | the ABI handle's allocation (drop only) |
| `_steps` | session half (`SessionState` and its holds) | the places the registry and Router are lent in (drop only) |
| `_admission` | `Core` (rest) | the links' admission, after both halves (drop only) |
| `face_chains` | `EngineHalf` | the chain buffers the faces' Routers lend from |
| `_state` | session half (`SessionState` and its holds) | the state's hold (drop only) |
| `arena` | `Core` (rest) | the arena every part lies in, dropped last |

**The methods.** The owner each moves to: `EngineHalf` or `SessionState` where it reaches that half
alone; `Core` where it reaches one half and the rest (it stays, borrowing that half); "crosses
both" where it reaches both halves, the reason in the last column. A method that crosses both
stays on `Core` and takes the two halves apart at its top (`let Core { link, session, .. } =
self;`); the 19 marked "the session half lent is its face table alone" cross only because the
transport reads the face table, and take `&mut FaceTable` beside the link half instead, which is
the borrow cut 2's `SessionState::look` hands its `FaceIo`.

| file | method | cfg | owner after | what it reaches |
|---|---|---|---|---|
| `engine.rs` | `hand` |  | SessionState | `session` |
| `engine.rs` | `free_place` | `any(feature = "listen", feature = "group")` | SessionState | `session` |
| `engine.rs` | `open_wire` | `wz_round` | crosses both | link: via `start_wire`, `run_tasks`; session: via `start_wire` |
| `engine.rs` | `start_wire` | `wz_round` | crosses both | link: `transport`, `local`, `entropy`, `session_time`; via `link_params`; session: `session`, `registry_lend`; via `link_tables` |
| `engine.rs` | `link_tables` |  | Core, session half | session: `session`; rest: `policy` |
| `engine.rs` | `link_params` |  | Core, link half | link: `entropy`, `transport`; rest: `config`, `policy` |
| `engine.rs` | `link_times` | `feature = "listen"` | Core | `config` |
| `engine.rs` | `dial_endpoint` | `wz_round` | crosses both | link: `transport`; session: `session` (the session half lent is its face table alone) |
| `engine.rs` | `begin_handshake` | `wz_round` | crosses both | link: `transport`; via `open_wire`; session: `session`; via `open_wire` (the session half lent is its face table alone) |
| `engine.rs` | `move_links` | `wz_round` | crosses both | link: `transport`, `links_settled`; via `poll_links`, `links_settle`; session: via `poll_links`, `links_settle` |
| `engine.rs` | `links_settle` | `wz_round` | crosses both | link: `transport`; session: `session` (the session half lent is its face table alone) |
| `engine.rs` | `seen` |  | crosses both | link: `transport`; session: `session` |
| `engine.rs` | `owes_bookkeeping` | `wz_round` | crosses both | link: `ledger`, `session_time`, `transport`; via `seen`; session: via `seen` |
| `engine.rs` | `settle_ledger` |  | crosses both | link: `links_settled`, `ledger`; via `seen`; session: `session`; via `seen` |
| `engine.rs` | `poll_links` | `wz_round` | crosses both | link: `link_polls`, `transport`; via `accept_links`, `poll_groups`, `poll_face`; session: `session`; via `accept_links`, `poll_groups`, `poll_face` (the session half lent is its face table alone) |
| `engine.rs` | `poll_face` | `wz_round` | crosses both | link: `transport`; via `replay_turn`, `run_tasks`; session: `session`; via `replay_turn`, `carry_out` (the session half lent is its face table alone) |
| `engine.rs` | `give_face` | `wz_round` | SessionState | `session` |
| `engine.rs` | `carry_out` | `wz_round` | SessionState | `session` |
| `engine.rs` | `lose_face_link` |  | crosses both | link: `transport`, `rooms`; session: `session`; via `lose_link` |
| `engine.rs` | `end_closed_facts` | `not(wz_round)` | SessionState | `session` |
| `engine.rs` | `redeclare` |  | crosses both | link: `clock`; via `redeclare_on`; session: `session`; via `redeclare_on` (the session half lent is its face table alone) |
| `engine.rs` | `redeclare_on` |  | crosses both | link: via `begin_replay`; session: via `begin_replay` |
| `engine.rs` | `settle_faces` | `wz_interest_answer` | crosses both | link: `transport`; session: `session`; via `settle_links` |
| `engine.rs` | `settle_links` | `all(wz_interest_answer, feature = "interest-answer")` | SessionState | `session` |
| `engine.rs` | `bring_up` | `wz_round` | crosses both | link: via `bring_up_with`; session: via `bring_up_with` |
| `engine.rs` | `bring_up_with` |  | crosses both | link: `rooms`, `transport`; via `owe_link_initial_final`, `begin_replay`, `start_replay`; session: `session`; via `owe_link_initial_final`, `begin_replay`, `start_replay` |
| `engine.rs` | `join_groups` |  | crosses both | link: `transport`; via `join_group`; session: `session`; via `free_place`, `join_group` |
| `engine.rs` | `group_joining` | `feature = "group"` | crosses both | link: `transport`, `group_pace`; session: `session` |
| `engine.rs` | `join_group` | `all(feature = "group", wz_round)` | crosses both | link: `local`, `rooms`; via `group_joining`, `run_tasks`; session: `registry_lend`, `session`; via `group_joining` |
| `engine.rs` | `join_group` | `all(feature = "group", not(wz_round))` | crosses both | link: `rooms`; via `group_joining`; session: `session`; via `group_joining` |
| `engine.rs` | `next_face_on` | `feature = "query"` | SessionState | `session` |
| `engine.rs` | `up_wire` | `feature = "query"` | SessionState | `session` |
| `engine.rs` | `payload_cell` | `all(not(wz_round), not(wz_on_use))` | EngineHalf | `rx_shares` |
| `engine.rs` | `up_wires_at` |  | SessionState | via `up_wires_on` |
| `engine.rs` | `up_wires_on` |  | SessionState | `session` |
| `engine.rs` | `groups_reached` | `feature = "group"` | crosses both | link: `transport`; session: `session` (the session half lent is its face table alone) |
| `engine.rs` | `batch_groups` | `all(feature = "group", wz_round)` | EngineHalf | `transport` |
| `engine.rs` | `answer_wire` | `feature = "queryable"` | SessionState | `session` |
| `engine.rs` | `prefix_retraction` |  | SessionState | `session`; via `place_of` |
| `engine.rs` | `let_go_of_keyexpr` |  | crosses both | link: via `retract_keyexpr`; session: `session`; via `prefix_retraction`, `retract_keyexpr` |
| `engine.rs` | `retract_keyexpr` |  | crosses both | link: via `retract_at`; session: via `retract_at` |
| `engine.rs` | `ask_liveliness_subscriber` | `feature = "liveliness"` | crosses both | link: `transport`; via `announce`; session: `session`; via `announce` |
| `engine.rs` | `poll_groups` | `all(feature = "group", wz_round)` | crosses both | link: `clock`; via `upkeep_group`; session: `session`; via `upkeep_group` (the session half lent is its face table alone) |
| `engine.rs` | `members_went` | `feature = "group"` | SessionState | `session` |
| `engine.rs` | `upkeep_group` | `feature = "group"` | crosses both | link: `transport`, `local`, `retired_groups`; via `rejoin_group_at`, `join_group`; session: `session`; via `lose_link`, `members_went`, `join_group` |
| `engine.rs` | `ask_groups_for_keyexprs` | `all(feature = "group", wz_round)` | crosses both | link: via `ask_group_for_keyexprs`; session: `session`; via `ask_group_for_keyexprs` (the session half lent is its face table alone) |
| `engine.rs` | `ask_group_for_keyexprs` | `all(feature = "group", wz_round)` | crosses both | link: `transport`; session: `session` |
| `engine.rs` | `ask_group` | `all(feature = "group", not(wz_round))` | crosses both | link: `transport`; session: `session` |
| `engine.rs` | `rejoin_group_at` | `feature = "group"` | EngineHalf | `transport` |
| `engine.rs` | `accept_links` | `all(feature = "listen", wz_round)` | crosses both | link: `transport`; via `accept_face`; session: via `accept_face` |
| `engine.rs` | `remove_face` | `feature = "listen"` | crosses both | link: `transport`; via `keep_departed`; session: `session`; via `keep_departed` |
| `engine.rs` | `lose_link` |  | Core, session half | session: via `hand`, `retract_owed`; rest: via `retract_owed` |
| `engine.rs` | `retract_owed` | `all(feature = "liveliness", wz_round)` | Core, session half | session: `session`; rest: `config` |
| `engine.rs` | `move_columns_owed` | `all(feature = "advanced", wz_round)` | SessionState | `session` |
| `engine.rs` | `tell_decl_watches_owed` |  | SessionState | `session` |
| `engine.rs` | `next_decl_watch_call` |  | SessionState | `session` |
| `engine.rs` | `wait_until` |  | no field |  |
| `engine.rs` | `now_us` |  | EngineHalf | `clock_reads`, `clock` |
| `engine.rs` | `send_epoch` |  | crosses both | link: `epoch_reads`, `transport`; session: `session` |
| `engine.rs` | `jobs_due_at` | `feature = "ticker"` | Core | `tickers` |
| `engine.rs` | `jobs_due_at` | `not(feature = "ticker")` | no field |  |
| `engine.rs` | `quiet_due_ms` |  | crosses both | link: `due_readings`, `wake`, `ledger`, `transport`, `session_time`; via `seen`; session: `session`; via `seen` |
| `engine.rs` | `due_inputs` |  | crosses both | link: `ledger`, `transport`; session: `session` |
| `engine.rs` | `left_due_ms` |  | crosses both | link: `due_left`; via `due_inputs`, `quiet_due_ms`; session: via `due_inputs`, `quiet_due_ms` |
| `engine.rs` | `idle_wait` |  | crosses both | link: via `dues`, `now_us`, `idle_wait_after`; session: via `dues`, `idle_wait_after` |
| `engine.rs` | `left_ms` |  | EngineHalf | via `now_us` |
| `engine.rs` | `step_left_ms` | `wz_round` | Core, link half | link: `local`; via `left_ms`, `now_us`; rest: `config` |
| `engine.rs` | `dues` |  | crosses both | link: `transport`; session: `session` |
| `engine.rs` | `idle_wait_after` |  | crosses both | link: `transport`, `clock`, `clock_reads`, `wake`; session: `session` (the session half lent is its face table alone) |
| `engine.rs` | `run_tasks` | `wz_round` | EngineHalf | `task_clock_reads`, `clock`; via `run_tasks_at` |
| `engine.rs` | `run_tasks_at` | `wz_round` | EngineHalf | `local`, `transport` |
| `engine.rs` | `end_links` |  | crosses both | link: `links_let_go`, `transport`, `retired_groups`, `rooms`; via `run_tasks`; session: `session` |
| `engine.rs` | `sweep_gets` |  | SessionState | `session` |
| `engine/direct.rs` | `face_router` |  | Core | `policy`, `face_chains` |
| `engine/told.rs` | `take_face_change` |  | crosses both | link: via `take_first_untold`; session: via `take_first_untold` |
| `engine/told.rs` | `take_first_untold` |  | crosses both | link: `transport`; via `let_go_if_spent`; session: `session`; via `let_go_if_spent` (the session half lent is its face table alone) |
| `engine/told.rs` | `face_link_at` |  | Core, session half | session: `session`; rest: `config` |
| `engine/told.rs` | `announced_face_link_at` |  | Core, session half | session: `session`; rest: `config` |
| `engine/told.rs` | `standing_faces` |  | crosses both | link: `transport`; session: `session` (the session half lent is its face table alone) |
| `engine/told.rs` | `keep_departed` | `feature = "listen"` | crosses both | link: `transport`; session: `session` |
| `engine/told.rs` | `let_go_if_spent` |  | crosses both | link: `transport`; session: `session` (the session half lent is its face table alone) |
| `engine/told.rs` | `full_for_untold` | `feature = "listen"` | Core, session half | session: `session`; rest: `config` |
| `engine/replay.rs` | `place` |  | SessionState | `session` |
| `engine/replay.rs` | `place_of` |  | SessionState | `session` |
| `engine/replay.rs` | `sequence_len` |  | SessionState | `session` |
| `engine/replay.rs` | `emit` |  | SessionState | `session` |
| `engine/replay.rs` | `begin_replay` |  | crosses both | link: via `tell_in_one_lap`, `start_replay`, `replay_turn`; session: via `tell_in_one_lap`, `start_replay`, `replay_turn` |
| `engine/replay.rs` | `start_replay` |  | crosses both | link: `transport`; session: `session`; via `sequence_len` (the session half lent is its face table alone) |
| `engine/replay.rs` | `tell_in_one_lap` |  | crosses both | link: `transport`; via `end_initial_interest`; session: `session`; via `tell_lap`, `end_initial_interest` (the session half lent is its face table alone) |
| `engine/replay.rs` | `tell_lap` |  | SessionState | via `sequence_len`, `emit` |
| `engine/replay.rs` | `owe_link_initial_final` | `any(wz_interest_answer, feature = "listen")` | crosses both | link: `transport`; session: `session` (the session half lent is its face table alone) |
| `engine/replay.rs` | `end_initial_interest` | `any(wz_interest_answer, feature = "listen")` | crosses both | link: `transport`; session: `session` (the session half lent is its face table alone) |
| `engine/replay.rs` | `end_initial_interest` | `not(any(wz_interest_answer, feature = "listen"))` | no field |  |
| `engine/replay.rs` | `replay_turn` |  | crosses both | link: via `tell_turn`, `end_initial_interest`; session: via `tell_turn`, `end_initial_interest` |
| `engine/replay.rs` | `tell_turn` |  | crosses both | link: `transport`; session: `session`; via `emit` |
| `engine/replay.rs` | `announce_row` |  | crosses both | link: `transport`; session: `session`; via `place_of` |
| `engine/replay.rs` | `announce` |  | crosses both | link: via `announce_row`; session: via `announce_row` |
| `engine/replay.rs` | `announce_or_undo` |  | crosses both | link: via `announce_row`; session: via `announce_row` |
| `engine/replay.rs` | `end_interest` |  | crosses both | link: via `retract_at`; session: via `place`, `retract_at` |
| `engine/replay.rs` | `retract_at` |  | crosses both | link: `transport`; session: `session` (the session half lent is its face table alone) |
| `engine/faces_added.rs` | `accept_face` | `wz_round` | crosses both | link: `transport`, `clock`; via `push_face`, `open_wire`, `remove_face`; session: `session`; via `takes_a_face`, `place_for`, `push_face` (+2) (the session half lent is its face table alone) |
| `engine/faces_added.rs` | `take_face` | `not(wz_round)` | crosses both | link: `transport`; via `push_face`; session: via `takes_a_face`, `place_for`, `push_face` |
| `engine/faces_added.rs` | `takes_a_face` |  | Core, session half | session: via `faces_full`; rest: `config`; via `faces_full` |
| `engine/faces_added.rs` | `faces_full` |  | Core, session half | session: `session`; via `full_for_untold`; rest: `config`; via `full_for_untold` |
| `engine/faces_added.rs` | `place_for` |  | SessionState | `session`; via `free_place` |
| `engine/faces_added.rs` | `push_face` |  | crosses both | link: `transport`; session: `session` |

Counts: SessionState 23, crosses both 60, Core, session half 8, Core, link half 2, Core 3, EngineHalf 7, no field 3.

### 5.10 K3 and K4 closed against the code, and the face table's acceptance

Read on main at `1d8244c1e6`. Both rows of section 5 are built; each SHA below is on main.

| step | commit | what it is now |
|---|---|---|
| K3a | `e9e28370fc` | `wz_session_core::face_row::FaceRow` (id, life, the set's columns); `FaceTables` is gone as a type |
| K3b | `a72bc0eb78` (S1a) | the read half's columns, `face_read::FaceDue` and `FaceMarks` |
| the face table | `006a5e9458` | `wz_session_core::face_table::FaceTable`: the kind column (`FaceKind`) and each place's `FacePlace { row, told, record }` |
| the legs | `7cfd8a01ca` | a get's legs a column of its row (3.8.2); the chain by face of 3.2 is superseded |
| K4a to K4e | `7df5cd5d51`, `a9b798cf36`, `56f25258b2`, `f62ab4d566`, `b8940155a2` | facts at placement, intents, the place resolved per send, the owned row, `link_driver` gone; TL1b is in: the cooperative `LinkPlace` is `RowPlace` (`wz-runtime-coop/src/session_runtime.rs` @ `type LinkPlace = RowPlace<D, K::Word>;`) |

Section 7's criteria for K3's face table, and what holds each:

| criterion | held by | state |
|---|---|---|
| a face row taken, found and removed by its place | `face_table/tests.rs` @ `fn a_place_is_held_once_and_its_value_dropped_as_its_face_goes` | held |
| a handle kept past its row names nothing | `wz-capi-coop/src/engine/registry.rs` @ `fn a_faces_row_lies_in_the_tables_place_of_its_face` (a face's id read against its place's row) | held |
| the dial role's row at place 0 refuses removal | the callers alone: each skips place 0 by hand (`registry::remove_in`, the close's `1..places`, `keep_departed`'s `DIAL_FACE`); `FaceTable::let_go` reads no kind | **r1 below** |
| a full table refuses a face and hands its parts back | `fn a_table_holds_no_place_past_its_kinds` and the held place's refusal above: no maker runs; a table every place of which is held is not tested | **r1 below** |
| the earliest due is the minimum of the rows' and moves when a row goes | `wz-capi-coop/src/tests/direct_receive.rs` @ `fn a_read_waits_for_the_due_its_faces_hold` (the minimum); the rows' due words are the cooperative engine's read half (`CoopEngine::faces_due_us`), not a column of the core's table | the minimum held; the move with a row is **r3**'s (the read half becomes the row's) |
| a face's legs ended once at its loss | `session_tables/tests.rs` @ `fn a_faces_loss_ends_its_legs_and_its_leaving_forgets_them` (the column of 3.8.2) | held |

What this lane pays after K3 and K4, each its own commit, its criteria written here before its code:

**r1, the dial role's place kept by the table.** zenoh-pico's session holds its one transport as
a field of itself (`include/zenoh-pico/net/session.h:132`, `_z_transport_t _tp;`). A lease that
ends the link clears that field in place (`src/transport/unicast/lease.c:105`,
`_z_transport_clear(&zs->_tp)`) and the reconnect task opens into the same field
(`src/net/session.c:565`, `_z_open(&zs, ...)` in `_z_client_reopen_task_fn` at :554). The field
is let go of only with the session: `_z_session_clear` (`src/session/utils.c:239`) clears it at
:244. The dial role's place is wz's form of that field, so:

- `FaceTable::let_go` of a place that holds `FaceKind::Dial` is refused: it answers `false`, and
  the value and the kind stay. Only the table's own end (its drop) lets that place go, as only
  `_z_session_clear` clears `_tp`.
- The callers' own skips of place 0 that only restate this rule go (`registry::remove_in`'s
  `face.at() != 0`), so the rule has one owner.
- A take refused (a held place, a place past the places, a table every place of which is held)
  runs no maker, so the parts its maker would have moved in stay the caller's.
- Tests in `face_table/tests.rs`. The dial role's place survives `let_go` and is dropped once by
  the table's drop, with a taken place let go beside it as the CONTROL; red if `let_go` reads no
  kind. A full table refuses a take at every place and its maker's parts are still the caller's.

**r2, the kind has one writer** (the main session's choice (a), 2026-12-03). The fact "what place
`at` holds" has two stores today, each with its own writers. The first is `FaceTable::kinds`
(`FaceKind`), under the session's lock, written by `take` and `let_go`. The second is the
pump row's `FaceMarks` word (`RowKind`), loaded with no lock by a walk of the rows, written by
`PumpRows::hold_face` and `hold_group` from four sites of the engine (`faces_added.rs`
`attach_face`; `direct.rs` `take_out`, the open's group joins, the accept's placement). The
word is the published form of the table's state for the lock-free reader, so it stays a word;
what changes is who may write it.

- The published kind is a function of the table's own state at the place. The table keeps the
  kind and whether the read walks the row (`walked`), and the word is `Free` for a free place or
  a row not walked, `Group` for a walked group, and `Face` for any other walked face. A row is
  held but not walked in three cases: a dial under way before it is placed, a link before its
  session is placed, and a departed face kept for what it still owes (`keep_departed`). That is
  why the word is not the kind alone.
- Only the table writes it. `take`, `walk(at, walks, column)` and `let_go` take the column
  (`face_read::MarksColumn`, a trait of the core) as an argument and write the word whenever the
  function above changes. The word's writer, `FaceMarks::set_kind`, takes a token (`Shown`)
  that only `face_table` can make, so a state where the table and the word disagree cannot be
  made outside the table's own methods: the compiler refuses any other write. `FaceMarks::new`
  makes a free row, and the dial role's row is shown `Face` by its take.
- The pump's walk bound (`RowBound`) is the column's to move inside `MarksColumn::show`. The
  engine's `hold_face` and `hold_group` calls go, and so do `PumpRows::hold_face` and
  `hold_group` as public writers.
- A pump row is made before the table shows its place (the order `make_row` already keeps
  before `push_face`). A column that has no row at the place is shown nothing, and the place is
  refused before its take.
- Tests:
  - `face_table/tests.rs`: over a recording column, after each step of a sequence (take a
    dial, take a face not walked, walk it, keep it departed, take a group and walk it, let each
    go) the word equals the function of the table's state, and the bound covers the last walked
    row. Red if any step leaves the word or the bound behind.
  - A `compile_fail` doctest on `FaceMarks::set_kind`: a write without a `Shown` does not
    compile.
  - `pump_rows`'s tests read the bound through `show`.
- Out of scope: the rest bit (`rests`) and the quiet word are the read's own facts, not the
  kind's, and keep their writers.

**r3, the engine's face record into the row (S1e, S1g-4b, S1h).** Written on main after D1 lands
(the main session's order, 2026-12-03): D1 rewrites most of the bodies below.

- One holder per fact. The receive state of a face's link (the link session's pump and records,
  the reassembly `Router`) is the row's `transport` column of section 3.2, read through
  `FaceRead`. It is written in place when a link is placed and dropped where it lies when the
  link is let go of; nothing is moved in or lent out. The engine's `Face` record
  (`engine.rs` @ `struct Face<C: ClockSource + 'static, L: CoopLinks + 'static> {`) keeps only
  L0's column: the link's send place, the dial under way, and the link a dial made until its
  handshake begins (`opened`, with `handshake_owed`): the made link is the link's own state, so
  it stays in the link place. `replay` (the tell's cursor), `facts` (`UpFacts`), `brought_up`,
  the refusal and the ends' names become columns of the core's face place, under the session's
  lock, beside `told`.
- Done at r3b: the place's `up` column (`wz-session-core/src/face_table.rs` @
  `pub struct FaceUp {`) holds `brought_up`, `refusal` and `names`. `SessionState::look`
  notes a link brought up and keeps the refusal each effect leaves (a dial given up, a
  handshake's end, the last link lost), and hands the kept refusal out with the session's end
  (`SessionEndedBy`); a dial's or a placing's refusal is kept by the engine in the same column.
  `drive_link` is deleted: the open and the read call `SessionState::look` and arm the life
  from its answer (`CoopEngine::after_look`); `SessionState::look` is one body out of line.
- `replay` (`Replay`) and `facts` (`UpFacts`) move with S3, when the engine and its cfgs go
  (the main session's word, 2026-12-05): `wz_plans` reads the target's locks and cannot be a
  feature of the core, and `UpFacts` holds `wz_capi_port::FaceLinkRow`, which the core cannot
  name.
- Deleted with the step that moves each: `DirectSlot` as a type, with its `pump`, `records`,
  `router`, `lend` and `RouterCell`; `place_link_session`'s slot half; for S1h,
  `EventSink` and `walk_lent` wherever no group reads through them.
- Kept behaviour, each pinned by the test that pins it now: a record is handed before the next is
  read (`tests/direct_receive.rs`); the open turns its face as a read does
  (`tests/open_turn.rs`); a link a step ends is looked at in that turn (`tests/listen_host.rs`
  @ `fn a_link_a_step_ends_is_looked_at_in_that_turn`); the tokio pump hands a query's value
  and attachment as ranges of the frame (`wz-runtime-tokio`
  `files::query_reply_e2e::a_query_value_and_attachment_reach_the_handler_as_ranges_of_the_frame`).
- New tests:
  - A face's row after its link is let go of holds no receive state, and the next placement
    writes it at the same address.
  - The earliest due over the rows moves when a row goes: with two faces due at different
    times, letting the earlier one go makes the read wait for the later one. This is the K3
    criterion of section 7 that r3 inherits.
  - A departed face kept for what it still owes holds no receive state and no up facts.
- Done at r3d: the three are `tests/listen.rs` @
  `fn a_row_its_link_left_holds_no_receive_and_the_next_is_written_where_it_lay`,
  `fn the_earliest_due_moves_when_a_row_goes` and
  `fn a_departed_face_kept_for_its_tokens_holds_nothing_of_its_link`, each seen red with the line
  its comment names reverted.
- One commit per step (S1e, S1g-4b, S1h). The twin's and the client's `.text` are read by the
  main session at each SHA.

### 5.11 S2 read against `c40a8235aa`, and its acceptance

Read 2026-12-03 on `g24-1203` at `c40a8235aa`: G1 (a group's kind read from its place), G2 and G4
(one turn of a row, `group-face.md` 5.5) of `group-face.md`, on main `5fd1623d6b`. S2 is written
in the direct form alone: the work form (`wz_round`) is deleted by D6.5b, and S2 writes and changes
nothing of it.

The table's row, item by item:

| S2 names | state | |
|---|---|---|
| `step_group_row`, `read_groups` | no such body on this base: the group's turn went with G4 (`group_turn` is the group's arms of `row_turn`) | done |
| `poll_groups` | the work form's alone (`#[cfg(all(feature = "group", wz_round))]`) | D6.5b's |
| `GroupHold` | the group's part of the one hand (`DirectSink`): its notes, and with `threads` the session's lock the step is made under | kept: the hand S2 walks a group's records into |
| `AwaitedGroup`, `read_awaited` | the reads in a group's receive, a datagram a step, until the read owes the session a turn | gone: the run is the step's own (`StepReads::run`, `crates/wz-session-core/src/group_step.rs`), each read of it the walk below |
| the look | one body over the row's kind since G4 (`row_turn`, `group_look`) | done |
| the walk | a group's step reads its datagrams in a loop of its own, `wz_session_core::group_step::GroupStep::step`, handed the hand through `HandSink` | **S2** |

So S2 is the walk: a group's reads are stepped by `FaceRead::walk`, the body every face's reads are
stepped by, the group's receive a `FaceRx` and the face's hand (`DirectSink`) its `RecordHand`.
The table's -4,000 to -7,000 is not S2's: it counted bodies that are gone, the work form's, or kept
above. What S2 moves is a loop and its sink's adapter; its size is main's reading at its SHA.

**Where the step's bookkeeping lies.** A face's walk serves its session after the first unit of a
run where its time came (`FaceRx::serve`: the lease and the keep-alive). A group's step does not
move its bookkeeping there, and keeps it on both sides of the reads, as `GroupStep::step` orders it
now:

- before the reads, the step's own sends (what the socket refused, the beacon, the holder's drain):
  they leave through the group's row's send place, which a step at the due holds, taken before the
  session's lock, and lets go of before any record is handed out (`GroupHost::sent`), so a record's
  callback that sends on the group finds the place free. Served after the first unit, the beacon
  would hold the place across that unit's records, or take it under the session's lock;
- after the reads, the members' leases and the chains judged at the due, and the due held: a
  member heard anywhere in the step's reads is not judged lapsed by that step, as now.

The group's receive therefore serves nothing inside the walk (`serve` ends no session), reads its
clock once a step (`time_now` owes no serve), and is walked with `ReadInput::Resume`. One order of
the step holds for every holder: the MCU pump's `GroupStep::step` is the same three parts in the
same order.

**The change.**

1. `wz_session_core::group_step::GroupStep` in three parts: `begin` (the stop, the carrier, the
   holder's budget, what the socket refused, the beacon, the drain; the session's outcome where it
   ended), `read_one` (one datagram walked into the sink, or kept where the walk stopped inside it),
   `settle` (a lapse re-armed, the leases and the chains judged at the due, the due held, whether
   the reads ended on their bound). `step` is `begin`, `read_one` up to the bound while the sink
   takes another, then `settle`: the MCU pump calls it as before.
2. `StepReads` (`group_step`, with `session-unicast`, where `face_read::FaceRx` is): the reads of
   one begun step as a face's receive. `take_held` is `read_one` while the step's bound is not
   reached, no datagram was kept and the sink takes another; `holds_input` the bound not reached and
   none kept; `serve` ends nothing; `time_now` the step's one reading; `established` true (a group's
   session is open from its join); it walks no datagram handed from outside (a group's reads take
   each datagram from its socket with its source). `StepReads::settle` ends the step.
3. The engine: `GroupPlace::step` begins the step, has the reader it is handed walk its reads
   (`StepReader::walk`) and settle it (`StepReader::end`). `CoopEngine::step_group` hands
   `DirectSink` itself: it walks the reads into itself (`FaceRead::walk`, `ReadInput::Resume`) and
   is handed the settle's departures through `HandSink`, the one place that adapter stays, since
   what the settle tells is an event and not a record. `GroupPump::leave` hands `Unread`, which
   walks nothing: a leave's step ends at `begin`. Since the group's turn became one body the walk
   and the waits between two of its reads are `StepReads::run`, which reads for a `RunReader`, and
   a leave is `GroupStep::stop`, which begins no step.

**Acceptance.**

- A group's reads are walked by `FaceRead::walk`: `Takes::group_walk_units` (the units the walks of
  a group's step took, `FaceRead::taken`) counts each of a member's datagrams a read of the group
  reads. New test `a_groups_reads_are_walked_by_the_faces_walk` (`tests/group.rs`): red if the
  group's step reads by a loop of its own (the count stays 0 while the subscriber hears the puts).
- One step in three parts, in one order: new test
  `the_parts_of_a_step_walked_as_a_faces_reads_are_the_step` (`group_step.rs`, with
  `session-unicast`): the same socket and members stepped by `step` and by `begin`, a walk of
  `StepReads` and `settle` hand the same events in the same order, send the same beacons, hold the
  same due and read to the same bound. Red if `take_held` reads past the bound or past a kept
  datagram, or `settle` leaves the leases unjudged.
- The refused cases: `a_steps_reads_stop_where_the_hand_takes_no_more` (`group_step.rs`): a hand
  that takes no record reads no datagram, and the step still settles (its due held); a session that
  ends at `begin` (stopped, carrier gone, its link not open) walks nothing:
  `a_step_that_ends_at_its_begin_reads_nothing`.
- Kept behaviour, pinned by the tests that pin it now: a step's own sends leave before anything it
  reads is handed out (`group_step.rs` @ `fn the_holder_is_told_its_sends_are_made_before_the_step_reads`);
  a step reads up to its bound with one beacon (`fn a_step_reads_up_to_its_bound_with_one_beacon_and_says_where_its_reads_ended`);
  a silent member's lease judged at the due (`fn one_body_beacons_at_its_due_and_judges_a_silent_members_lease_on_a_step_that_reads`);
  a kept datagram read on from where the walk stopped (`tests/group.rs`); the group suites of the
  direct form, with and without `multicast-beside-unicast`, and `tests/host_group.rs`.
- Checked per crate: `wz-session-core` with the group step's features and `session-unicast`;
  `wz-session-mcu` (the pump's `step`, unchanged in its signature); `wz-capi-coop` in the direct
  form, with and without `multicast-beside-unicast`.

**Closed at the walk (2026-12-05).** S2 is the walk above, landed with `StepReads`,
`StepReader::walk` and their tests; nothing of S2 is left to delete. The four names the step's
first row listed stay, each for its reason:

- `DirectSink`'s `EventSink` impl: since `1705d10579` a `RecordHand` is the receive's one sink,
  an `EventSink` that says whether reads go on (`HandSink` went with it), so the impl is the
  hand's body, not an adapter onto it;
- `GroupHold`: a group's step holds the session's lock across its records, as now; no plan moves
  it to a take of the lock a record;
- `AwaitedGroup` and `read_awaited`: gone since. The reads in a group's receive are a run of one
  step's reads (`StepReads::run`), which keeps the one receive a datagram of a group that is the
  read's one input;
- `walk_lent`: the group's reads walk through it (the default walk and `Unread`'s pass-over), so
  S1h deletes only the uses no group reads through.


### 5.12 S1h read against `5a8b7dead0`, and its acceptance

S1h is the step of section 5.7's table that writes nothing of the work form (`wz_round`): S3 deletes
`Core` and `CoreLock`, which the work form's open and group poll stand on (`engine.rs` @
`fn open_links(&self, until: OpenUntil)` under `#[cfg(wz_round)]`, `fn poll_groups`), and what is
left of S1f and S1g (`life_turn`, `pump_turn` as `SessionState::look` and the walk) moves the face
records out of `LinkSupervisor`, which both forms hold; both wait for D6.5b. S1h is the tokio host's.

**The read, item by item.**

- Tokio reads a link one `LinkEvent` a read (`session_glue.rs` @ `fn read(`):
  `UnicastRx::dispatch_event` into a `DriveSink` (the records counted for the turn's budget) around
  the sink the host's intake hands (`RecordIntake::read_unit`; a face of the router's,
  `FaceForwarder::read_unit`, hands the router's `FaceRead`, one run of the tables a frame). Those
  three are the tokio host's `EventSink` impls (`HostSink`, `DriveSink`, `router_forward.rs`'s
  `FaceRead`); a test's `Door` is a fourth.
- The tokio link pushes: a datagram arrives as `LinkEvent::Rx` from the read task's select, and the
  receive holds nothing for a take. Its walk is therefore `FaceRead::walk_handed`, over a receive
  that walks a datagram its owner read (`HandedRx`), which only such a host's receive is: a
  cooperative receive reads only what its link holds, which the link keeps where a read stopped.
- The tokio host judges records (its ingress: `EventSink::judges`, `EventSink::admit`, with
  `alloc`). `RecordHand` states no judgement and `HandSink` forwards none: the cooperative hand
  judges nothing. A hand that is the tokio host's must.
- `EventSink` and `walk_lent` stay: the session core's own walk (`drive.rs`, `multicast_rx.rs`,
  `multicast_member_scope.rs`) and the group's step (`GroupStep::read_one`, the MCU pump's too)
  hand records through them. S1h removes the tokio host's impls, not the trait.

**The change.**

1. `wz_session_core::face_read`: `RecordHand::judges` and `RecordHand::admit` (with `alloc`),
   defaulting as `EventSink`'s do; `HandSink` forwards both; a hand lent as an object is a hand
   (`impl<H: RecordHand + ?Sized> RecordHand for &mut H`).
2. `wz-runtime-tokio`: `RecordIntake::read_unit` and `FaceForwarder::read_unit` hand a
   `&mut dyn RecordHand`; `HostSink`, `DriveSink` and the router's `FaceRead` are hands.
   `PushedRx` (`session_glue.rs`): the receive of a link that hands its datagrams up, the session's
   `UnicastRx` lent with its actions and engine; `walk_datagram` is
   `UnicastRx::dispatch_datagram`; it holds nothing (`take_held` and `holds_input` false), serves
   nothing inside a walk (the drive loop's own deadlines serve the session), and is established when
   the session's handshake completed. `SessionDrive::read` walks a `LinkEvent::Rx` by
   `FaceRead::walk(ReadInput::Batch)` over `PushedRx`; `Ready` and `Lost` stay the events their
   dispatch hands, through `HandSink`. Removed: the three `EventSink` impls. What each record
   costs the turn (`DriveSink::units`) is unchanged.

**Acceptance.**

- The host's judgement reaches it through the walk: new test
  `a_hosts_judgement_is_asked_through_the_walk` (`face_read/walk.rs`, with `alloc`): a hand that
  judges and refuses every record is handed none of a batch `FaceRead::walk` reads through
  `HandSink`; CONTROL: a hand that judges nothing is handed each. Red if `HandSink` forwards no
  `judges` or `admit` (every record handed).
- A tokio read hands the intake's own hand each record: new test
  `an_intakes_own_hand_is_handed_each_record_of_a_frame` (`session_glue.rs`): an intake whose
  `read_unit` hands a hand of its own is handed a frame's Push through `RecordHand::record` and
  nothing of it as an event; CONTROL: the default hand passes the Push on to the observer. Red if
  the read hands the intake's hand records as events, or hands them to a sink of its own around
  it.
- Kept behaviour, pinned by the tests that pin it now: the ingress refuses what the intake refuses
  (`session_glue.rs` @ `impl RecordIntake for Refuses`, `tests/it/files/session_ingress_acl_e2e.rs`);
  a router's frame routed under one run of the tables (`router_forward/table_sharing_tests.rs`,
  `tests/router_hot_path_cost.rs`); the drive loop's turn budget (`DriveSink::units` tests).
- Checked per crate: `wz-session-core` (`session-unicast`, `rx-in-place`, with and without
  `alloc`), `wz-runtime-tokio` (default and its router features), `wz-capi-core` (its
  `RecordIntake` impls), `wz-capi-coop` (`HandSink` and the hand's defaults).

**Interlock.** `cut-hang-1203` (`d99243498a`, a branch tip that is not on main) was to make
`EventSink::lend_rejoined` and `end_rejoined` required on every sink, and S1h to carry the pair onto
the hands. On main neither is forwarded: both are provided methods of `EventSink`
(`wz-session-core/src/driver_loop.rs` @ `fn lend_rejoined(&mut self, _message: &crate::byte_cells::KeptBytes) {}`),
and a hand is the sink itself since `bebde90bb7`, so no `HandSink` or `RecordHand` is left to carry them.

**The second part (2026-12-05).** With the hands above landed (`1705d10579`), what was left of
the tokio read beside the walk goes:

- One body reads a tokio link's input, `session_glue.rs` @ `fn read_event`: a datagram walked
  by `FaceRead::walk_handed` over `PushedRx`, `Ready` and `Lost` told to the
  session's machine and their outcomes handed to the hand as events. `SessionDrive::read` and
  `poll_and_dispatch_one` (the open's handshake step) are its two callers.
- Removed: `poll_and_dispatch` and `poll_and_dispatch_at`, a second public receive that only
  tests read, and `UnicastRx::dispatch_event`, which only they and `SessionDrive::read` called.
  The tests that read through them read through the drive loop, one turn a unit
  (`drive_session_until_terminal` with `max_iters`): `hand_responder` in the tokio test support
  and `session_fsm_driver_loop.rs`'s `read_one_unit`. No closure is made a `RecordHand`: no
  caller hands one.
- New test `a_links_opening_and_loss_reach_the_session_through_the_one_read` (`session_glue.rs`):
  `Ready` read by `read_event` is the machine's `LinkOpened` (CONTROL: the handshake's answers
  then reach `Established`), and `Lost` ends the established session, its cause handed as the
  outcome. Red if either stops reaching the machine or the hand.

Host sinks outside S1h, each an `EventSink` a host's own drive hands its receive, named here with
the step that took it. Closed by S3a: one trait, `reads_on` defaulted. A sink is a hand as it is,
and the pump's step hands it what the walk reads, so none of the three changed.

| sink | where | taken by | why there |
|---|---|---|---|
| `PumpedSink` | `wz-capi-core/src/drive.rs` | S3a: one trait, `reads_on` defaulted | the C ABI node's pumped face, which the drive's calls on the pump reach |
| `AcceptorSink` | `wz-mcu-session-acceptor/src/fixed.rs` | S3a: one trait, `reads_on` defaulted | an image's session task over the pump, the MCU acceptor's |
| `EventsOf` | `wz-session-mcu/src/slot_dial.rs` | S3a: one trait, `reads_on` defaulted | the MCU session driver's report to its application layer, over the same pump |

### 5.13 S1 closed against the code on main, and what U1 leaves to later steps

Read on main at `0efe6839fb`. Every name in the deletes column of S1's row is gone from
`wz-capi-coop`, `wz-runtime-coop` and `wz-session-core` (`read_faces`, `face_turn`, `life_turn`,
`pump_turn`, `step_pump`, `drive_link`, `open_turn`, `DirectLinkIo`, `DirectSlot`, `DirectFaces`
as a type). Two of the names now name what replaced the bodies, and stay:

- `open_links` is the open's one body (`engine/direct.rs` @
  `pub(super) fn open_links(&self, until: OpenUntil)`): `look(dial, Open)` and the dial row's
  turns of S1g, with `CoopDrive::open_links` the drive's call of it;
- `ArenaPart::DirectFaces` names the face table's rows in the arena's plan (5.7).

r3's three steps, against the same code:

| step | state | held by |
|---|---|---|
| S1e | done: a row's read column is the core's walk over the link's receive, written in place at placement | `engine/direct.rs` @ `type RowRead<L, C, Abi> = FaceRead<`, the field `DirectFace::slot` |
| S1g-4b | done: `DirectSlot` is gone (5.7, S1g closed) | `tests/listen.rs` @ `fn a_row_its_link_left_holds_no_receive_and_the_next_is_written_where_it_lay` |
| S1h | done in two parts (5.12) | `1705d10579`, `a7074761a3` |

So S1 is closed. What its row and r3 named that S1 does not do:

- **`replay` and `facts`** of the engine's face record (`engine.rs` @ `struct FaceUp {`) stay in
  the record. The record already lies in the face's place (`face_table::FacePlace::record`), so
  each fact has one holder. They become columns of the core's place with D3-8, which deletes the
  engine type whose cfgs (`wz_plans`) and port types (`FaceLinkRow`) the core cannot name (5.10,
  r3).
- **S3b and S3's type deletion** are D3-8's (`d3-one-call-path.md` section 6), which waits on
  D3-2, D3-3, D3-5 and D3-6 (its section 11.8).
- **S3t and T1's tokio half** are not built: they close by the tokio engine's deletion, T6 and T7
  (`tokio-engine-exit.md` section 4).
- **T1's lwip half** has no engine body to move: the lwip crate registers a token in the observer's
  `local_tokens` in one test alone (`wz-session-lwip/src/multicast_drive.rs`). The generic
  observer's `local_tokens` and `held_tokens` go when T6 and T7 delete their last writers in
  `wz-runtime-tokio`.

### 5.14 State of the steps

Read on main at `9d23f37f95` (2026-12-07), each name a step deletes searched in `crates/`. The
sections above are each step's record; this table is where each ended. A step is done when what it
deletes is gone or kept for a reason its record gives, partly when a named rest has another owner,
open when it is not built, withdrawn when it was closed without being built.

| step | state | commit | what is on main | left |
|---|---|---|---|---|
| K1 (K1b, K1c) | done | `6f380c33b7`, `bd34abe598` | no `RegistryOf`, no `Registry` type in `wz-capi-coop`, no `SpareSets`, `lend_set`, `rowless_over_zero`. `HeldPlaces` on main is another type (`crates/wz-capi-coop/src/arena.rs` @ `pub struct HeldPlaces {`, what an ABI keeps of its own in a session's arena) | nothing |
| K2 | done, in the form 3.8.2 replaced it by | the relation `c471c90890`, `8859360b0e`; the column `a9b9aa6504`, `7cfd8a01ca` | a get's legs are a column of its row (`crates/wz-capi-coop/src/engine/registry.rs` @ `pub(super) type GetColumn = wz_session_core::get_legs::OwedLegs<`); no `FaceTables`, `end_legs_of`, `all_gets`, `LegChain`, `LegRelation`, `FaceLegs` of the relation. `Requesters` stands in the generic observer (`wz-session-core/src/slot_observer.rs`), for the engines T1 names | nothing |
| K3 (K3a, K3b, the face table) | done | `e9e28370fc`, `a72bc0eb78`, `006a5e9458` | 5.10; `FaceMarks` stands, `FaceDue` of K3b went since and `life_due_us`, `pump_due_us`, `link_due_us` are gone | nothing |
| K4 (K4a to K4e) | done | `7df5cd5d51`, `a9b798cf36`, `56f25258b2`, `f62ab4d566`, `b8940155a2` | no `link_driver` function (the word stands in two comments about a former module of that name, in `wz-runtime-tokio/src/lib.rs` and `wz-ap-demo/src/main.rs`). `LinkSink` stays (`wz-session-core/src/link.rs` @ `type LinkSink: Clone;`): the cooperative runtime names a sink never handed (`wz-runtime-coop/src/session_runtime.rs` @ `type LinkSink = NoLinkSink;`) | nothing |
| R1 | done | `ffd6992222`, `ac51facda9`, `b3d107eaf3`, `abac547319`, `b0dbc76e2f`, `65ac5d1322`, `3108c67864` | `u1-r1-region-open.md` 3.1: two policies, the region and on-use; no `LentHold`, `SessionLent`, `Registry::init_at`. The const fn is `ArenaRegion::of` (`crates/wz-capi-coop/src/arena.rs` @ `pub const fn of(shape: PlanShape, limits: SessionLimits)`); no `RegionPlan::of` was written. `lend_session`, `TableLender` and `lay_direct_faces` stand as what the region's fallback keeps | nothing |
| P1 | withdrawn | | closed with no bytes (5.8) | |
| L1 (5.8, the hub with one holder) | done | `e4d6e2b26c` | no `wz_capi_coop::lodging`, `lend_lodging`, `LodgingPlaces`, `HubWatch`, `with_lodgings` | nothing |
| P2 (`u456-advanced-group-kinds.md` U4-12) | partly | the lodge: `e4d6e2b26c` (L1), `c8000d1242` (U4-4) | advanced is on the rows (U4-1 to U4-11, u456 4.1). Of 5.8's three lodge holders the hub's is gone (L1), the advanced subscriber's part is counted by its place alone (U4-4), and the cancellation token's count stays, as 5.8 says. The row's wait is over: AS5 and AS6 landed and AS7 was taken back (`2fff97539a`) for the steps U4 then built | the host's bound: `wz-capi-port/src/engine.rs` @ `pub trait EngineHolder:` over `SessionApi` bounds the advanced and the group host of `wz-ext-pubsub`. `d3-one-call-path.md` keeps `SessionApi` as the doors' contract, so the forwarding impl is D3-8's, not a step of U1's |
| S1 (S1a to S1h) | done | S1a `a72bc0eb78`, S1b `7665989d86`, S1c `2a3314ef27`, S1d `1051427537`, S1h `1705d10579`, `a7074761a3`; S1e to S1g in 5.7 | 5.13; `open_links` and `ArenaPart::DirectFaces` stand as the names of what replaced the bodies | nothing; `replay` and `facts` of the engine's face record become columns with D3-8 (5.13) |
| S2 | done | `536d908d9a` | 5.11: no `step_group_row`, `poll_groups`, `read_groups`; `GroupHold` stays, for its reason there (`crates/wz-capi-coop/src/engine/direct.rs` @ `struct GroupHold<`); `AwaitedGroup` and `read_awaited` are the step's own run since (`crates/wz-session-core/src/group_step.rs` @ `pub trait RunReader {`) | nothing |
| S3 | partly | S3a `bebde90bb7`; S3c `978bddff5c`, `7ff4fe7f7c`; the port traits' bodies `25dc1e1020`; the lock folded into the engine (S3b) `1aeedd37ca`; 5.15's (3a) `74c8caf662`, (3b) `ea37e0f9cd`, `edda12d00a`, (3c) `14dbc86155`; (2) the engine's type named `Session` | one sink trait (`wz-session-core/src/driver_loop.rs` @ `pub trait EventSink {`, `fn reads_on(&self) -> bool {` provided); the close ends its gets by an owner's cancel walk and takes its tokens by its one row walk; no `Core` or `CoreLock`: the lock is the engine's and confines the session's state (`EngineState`, 5.15), and the engine is `wz_capi_coop::Session` (3.5) | the port traits' impls for the engine (`SessionApi`, `SessionDrive`), each method a forward to the engine's inherent one: D3-8's (D3-8b to D3-8g1), and `SessionDrive` after T7 (D3-8g2) |
| S3t | withdrawn | | not built and not to be: `wz-runtime-tokio/src/face_pump.rs` @ `pub struct FacePump<R = FaceRouter> {` stands until the tokio engine goes (`tokio-engine-exit.md` T6, T7) | |
| T1 | open | | `LocalTokenRegistry`, the observer's `local_tokens` and `held_tokens` stand (`wz-session-core/src/slot_observer.rs` @ `fn held_tokens(&self) -> &dyn crate::declare::local_token::HeldTokens;`) | waits on `tokio-engine-exit.md` T6 and T7, which delete their last writers; then the observer's two go (5.13) |
| 3.8 (a), one reader | done | `5428ba6b90` | `crates/wz-capi-coop/src/engine/seat.rs` @ `pub(crate) struct ReaderSeat<T> {`; no `HandBack`, `held_elsewhere`, `try_read_slot`, `wait_on_faces`, `hand_back_held`, `hand_back_wait`. The steady pass's kept wait is named `KeptWaits` and its pass `pass_on_kept` on main (`engine/direct.rs` @ `struct KeptWaits {`, a field of the seat's `ReaderOwn`): the two names 3.8.1 lists as going name what it calls `KeptWait` and `wait_on_kept`, which are not in the tree | nothing |
| 3.8 (b), plans and legs | done | `35dd3ffc5d`, `6e2ddda96b`, `9f32de0af1` | `crates/wz-capi-coop/src/engine/plan.rs`, `CoopEngine::planned_with`; no `SiteDebt`, `KeptSend`, `FacesMark`, `FacesHeld`, `hold_faces`, `close_or_owe`; `FaceSite` has no `owe` or `pay` (`wz-runtime-coop/src/faces.rs` @ `pub fn empty_or_next(&self) {`) | nothing |
| 3.8.2, the gets' switch | done | `a9b9aa6504`, `7cfd8a01ca` | as K2's row; a get's request is written from a plan (`engine.rs` @ `let decided = self.planned_with(Some(&send), |core, legs| {`) | nothing |

Totals: 11 done, 2 partly (P2, S3), 1 open (T1), 2 withdrawn (P1, S3t). None can start now: the
rests of P2 and S3 are D3-8's, and T1 waits on the tokio engine's exit.

### 5.15 S3c (3): the session's state is the engine's state, and `Core` goes

Read against `ceb534f30a` (P5-3a on main `495fc4b2d2`).

**What stands.** `Core` (`crates/wz-capi-coop/src/engine.rs` @ `struct Core<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {`)
is three things under the session's one lock, laid out as declared (`repr(C)`): the engine's half
(`EngineHalf`), the session's state (`SessionState<CoopSession<Rec, Abi>>`, wz-session-core's),
and what is held only to be dropped after both (`_handle` on use, `_admission`, `_state`, `arena`
in a region). The engine holds it confined (`state: StateCell<Confined<Core<L, C, Abi>>>`). 130
methods in 10 impl blocks reach it (`engine.rs` 89, `replay.rs` 14, `faces_added.rs` 13,
`told.rs` 10, `group.rs` 2, the rest one each); `.session.` is written about 295 times in the
engine's modules and `.engine.` about 484.

**Why the held parts stay in the confined value.** (1) moved them out of `Core` beside the lock,
and `CoopEngine` was neither `Send` nor `Sync` (E0277): the arena holds a `NonNull` (`bounded::Arena`),
the key space a `NonNull<KeyStore>` (`KeySpace`), a subscriber's row a `Cell<bool>`
(`SubscriberRow`). Their `Send` and `Sync` come from the one value the lock confines: `Confined<T>`
is `Send` for every `T` because only the lock's holder reaches it, and `StateCell<T: Send>` is
`Sync`. A value outside it would need an unsafe impl of its own, a second statement of the same
reasoning, so (1) was taken back and the held parts are the confined value's last part.

**The structure.**

1. wz-session-core: `SessionParts` names two more parts, `Engine`, what the engine keeps beside
   the session under the same lock, and `Holds`, what the state keeps only to drop it after every
   other part. `SessionState` holds `engine: P::Engine` as its first field and `holds: P::Holds` as
   its last, and is laid out as declared (`repr(C)`), so the engine's half stays at offset 0 and its
   small fields lead, the order `EngineHalf`'s own layout was measured for. The parts of the
   crate's tests name `()` for both.
2. wz-capi-coop: `CoopSession<Rec, Abi, Eng = (), Held = ()>`, the record still a parameter so
   the dispatch's tests keep a state of `()` records and no engine; the engine's parts are
   `StateParts<L, C, Abi>`, its record `FaceRec<C, L, Abi>`, `Engine = EngineHalf<L, C, Abi>` and
   `Holds = StateHolds<L, C, Abi>`, whose fields are `_handle`, `_admission`, `_state` and `arena`
   in that order, each under the `cfg` it had in `Core`. The lock confines `EngineState<L, C, Abi>`
   (the session's state of those parts); `Core` goes, and `CoopEngine::core_place` is
   `state_place`. The dispatch (`registry::Dispatch`) takes the two parameters too.
3. **Drop order** is as it stands: the engine's half (a link let go of before the tables and keys
   its declarations name), the session's parts in their order, then the held parts, the arena last
   so every table lent from it goes before it. The open's hold (`OpenHold`) lets go of the same
   fields where they lie.
4. **Where the methods go.** A type of wz-session-core takes no inherent impl of this crate (the
   form RFC 445 gives a foreign type is an extension trait). Each of the 130 methods was read for
   what it touches (the table below, read off each body), and goes where that says, not where its
   impl block stands now:
   - a method that touches the session's parts alone and reads no type of this crate goes to
     wz-session-core, onto the part that holds what it reads: the logic lies with the data, and
     the crate still knows nothing of the engine (`wz_config`'s rule that the core hands
     nothing). `free_place` becomes `FaceTable::first_free_place` and `members_went`
     `FaceTable::peers_went`, which choose by the type of the reports handed in where the engine
     chose by its own feature: a departure is held untold where the reports can watch
     (`FaceReports::WATCHES`, the engine's `connectivity`) and the peer's row freed at once where
     they cannot; `sweep_gets` becomes `SessionState::time_out_gets`, over the tables the parts
     name;
   - a method that touches only the session's parts but reads this crate's records or types stays
     here: the wires and facts of a face's record (`up_wire`, `up_wires_on`, `established_wires_at`,
     `answer_wire`, `has_router_peer`), the dispatch (`hand`), the replay's order (`place`,
     `place_of`, `held_place`), a group's face (`ask_liveliness_of`, `group_place_of`), the
     declaration watches (`next_decl_watch_call`, which becomes `DeclWatches::next_call_on`, a
     method of this crate's watches over the table of faces handed to it: the logic lies with the
     watches it reads); these go to the extension trait of their responsibility, below;
   - every other method touches the engine's half, and goes to one extension trait of the state
     for each responsibility, implemented once, each in the module whose items its bodies read
     (private where the module is the engine's own, `pub(super)` in a submodule): `LinkPlan`
     (16: which endpoints the session listens on and dials, which it retries, and when it goes on
     without one), `Groups` (20: the groups it joins, what it asks of them and keeps of them),
     `GroupFaces` (2, in the group module: a group's face made over its join's column, and a
     member's row), `AddedFaces` (13: a face taken beside the dial role's), `FaceWires` (9: a
     face's wire as the session reads it), `Declarations` (19: the session's own declarations,
     keys and write filters), `Replays` (17: what a face and a group are told the session holds,
     and its retraction), `Timing` (15: when the session is next due and how long a read waits),
     `Telling` (10: what the program is told of the faces and the peers) and `Ending` (4: the
     links' and the session's end);
   - `wait_until` reads no state and becomes a function of the engine.
   - A trait whose methods all needed `C: Clone` is implemented under it; one whose methods were
     written under both bounds is implemented without it, and each method that was written under
     it says so (`where C: Clone`), so a caller that holds no `Clone` (the router's face, the
     dispatch of a reply) still reaches the rest.

   Each call keeps its method form and each body its receiver; each trait method's signature is
   written twice. Refused: a newtype of the state behind `Deref` (a `Core` by another name, and a
   borrow of two parts through `DerefMut` borrows the whole), and free functions (every call
   rewritten and every body without its receiver).
5. **What the engine's half took the session for.** Nineteen methods of `EngineHalf` were handed
   the session's state beside their receiver; with the half a part of that state, each is a method
   of the state, in the trait of its responsibility: `FaceLinks` (8: what a face's tables are told
   of its link, and a link up, joined, lost or taken out: `link_tables`, `link_joined`,
   `joined_link_lost`, `own_link_left`, `lose_face_link`, `bring_up_with`, `remove_face`,
   `lose_link`), `Timing` (`seen`, `settle_ledger`), `AddedFaces` (`note_besides_up`,
   `keep_departed`, `let_go_if_spent`, `let_go_retracted`) and `Replays` (`sequence_len`,
   `begin_replay`, `start_replay`, `transfer`, `owe_link_initial_final`). The read's methods
   that took the two halves (`DirectFace::dial_row`, `dial_endpoint`, `begin_look`, `step_look`,
   `take_dial_answer`; `CoopEngine::begin_handshake`, `owe_placing`, `place_link_session`)
   take the state, and `direct`'s `Halves` goes. The look's I/O (`DirectIo`) holds no half:
   wz-session-core's `FaceIo::now_us` is lent the state as the trait's other calls are. A link's
   maker (`LinkMaking`) holds the plane and the key ids it reads, not the state, so the transport
   beside them is borrowed apart. A get's leg (`CoopEngine::hold_leg`) reads the ledger through
   its dispatch, which now reaches the whole state, and a group's leg reads the group again by its
   place once the leg is held.

| Method | Module | What it touches | Goes to |
|---|---|---|---|
| `hand` | `engine.rs` | session: (whole) | `Declarations` |
| `filters_left_unasked` | `engine.rs` | engine: groups | `Groups` |
| `peers` | `engine.rs` | engine: policy, routed_matches; session: faces | `Declarations` |
| `publish_verdicts` | `engine.rs` | engine: transport, speaks_on_faces, verdicts_at, plans_at, policy; session: app, matching; calls: filters_left_unasked, peers, wanted_here | `Declarations` |
| `wanted_here` | `engine.rs` | engine: policy; session: app | `Declarations` |
| `passes_ended_links` | `engine.rs` | engine: config | `Ending` |
| `free_place` | `engine.rs` | session: faces | wz-session-core `FaceTable::first_free_place` |
| `install_key_gates` | `engine.rs` | engine: key_gate; session: app, gets | `Declarations` |
| `keep_peer_interests` | `engine.rs` | engine: policy; session: app | `Declarations` |
| `open_ports` | `engine.rs` | engine: port_wake, transport, config, policy; calls: listen_behind, listen_retrying, goes_on_without | `LinkPlan` |
| `listen_behind` | `engine.rs` | engine: transport; calls: now_us, listen_again_pace | `LinkPlan` |
| `listen_retrying` | `engine.rs` | engine: config | `LinkPlan` |
| `dial_walks` | `engine.rs` | engine: transport, config | `LinkPlan` |
| `rest_or_require` | `engine.rs` | engine: config, transport; calls: rest_dial | `LinkPlan` |
| `starts_alone` | `engine.rs` | engine: config, policy; calls: dial_walks | `LinkPlan` |
| `rest_dial` | `engine.rs` | session: faces; calls: dial_walks, goes_on_without | `LinkPlan` |
| `link_times` | `engine.rs` | engine: config | `LinkPlan` |
| `end_closed_facts` | `engine.rs` | engine: transport; session: faces | `Ending` |
| `redeclare` | `engine.rs` | engine: clock; session: faces; calls: redeclare_on | `Replays` |
| `redeclare_on` | `engine.rs` | engine: begin_replay; session: faces | `Replays` |
| `group_count` | `engine.rs` | engine: config | `Groups` |
| `group_place_of` | `engine.rs` | session: faces | `Groups` |
| `join_groups` | `engine.rs` | engine: config | `Groups` |
| `plan_group` | `engine.rs` | engine: (whole) | `Groups` |
| `join_group_face` | `engine.rs` | engine: groups, transport; calls: listen_retrying, make_group_face, hold_group_room | `Groups` |
| `group_judged` | `engine.rs` | engine: transport, config; calls: goes_on_without | `Groups` |
| `make_group_face` | `engine.rs` | engine: group_shm, config, key_gate | `Groups` |
| `hold_group_room` | `engine.rs` | engine: rooms | `Groups` |
| `next_face_on` | `engine.rs` | engine: speaks_on_faces; session: faces | `FaceWires` |
| `up_wire` | `engine.rs` | session: faces | `FaceWires` |
| `payload_cell` | `engine.rs` | engine: rx_shares | `FaceWires` |
| `up_wires_at` | `engine.rs` | calls: up_wires_on | `FaceWires` |
| `established_wires_at` | `engine.rs` | session: faces | `FaceWires` |
| `up_wires_on` | `engine.rs` | session: faces | `FaceWires` |
| `groups_reached` | `engine.rs` | engine: groups; session: faces | `Groups` |
| `answer_wire` | `engine.rs` | session: faces | `FaceWires` |
| `answers_unsent` | `engine.rs` | engine: groups; session: faces | `Groups` |
| `remove_row` | `engine.rs` | engine: aggregation; session: app; calls: place_of, retract, retract_keyexpr, remove_row | `Declarations` |
| `stand_on_aggregate` | `engine.rs` | engine: aggregation; session: app; calls: let_go_of_keyexpr, announce_whole, take_back_row | `Declarations` |
| `take_back_row` | `engine.rs` | calls: unwatch_filter, remove_row | `Declarations` |
| `take_entity` | `engine.rs` | session: app; calls: remove_row, unwatch_filter | `Declarations` |
| `unwatch_filter` | `engine.rs` | engine: aggregation; session: app; calls: end_interest, let_go_of_keyexpr, unwatch_filter | `Declarations` |
| `let_go_of_keyexpr` | `engine.rs` | session: app; calls: retract_keyexpr | `Declarations` |
| `take_back_keyexpr` | `engine.rs` | session: app; calls: place_of, retract | `Declarations` |
| `declare_own_key` | `engine.rs` | engine: outbound_gate; session: key_ids, app; calls: announce_whole, take_back_keyexpr | `Declarations` |
| `give_back_own` | `engine.rs` | calls: let_go_of_keyexpr | `Declarations` |
| `name_key` | `engine.rs` | engine: policy; session: app, take_entity_id; calls: declare_own_key, give_back_own | `Declarations` |
| `filter_interest` | `engine.rs` | calls: has_router_peer | `Declarations` |
| `has_router_peer` | `engine.rs` | session: faces | `FaceWires` |
| `retract_keyexpr` | `engine.rs` | calls: place, retract | `Declarations` |
| `ask_liveliness_subscriber` | `engine.rs` | session: app; calls: announce | `Declarations` |
| `members_went` | `engine.rs` | session: faces, watchers | wz-session-core `FaceTable::peers_went` |
| `upkeep_group` | `engine.rs` | engine: groups, retired_groups, lose_link; session: faces; calls: members_went, rejoin_group_at, join_group, hold_group_room | `Groups` |
| `ask_filters_of` | `engine.rs` | engine: policy; session: app | `Groups` |
| `ask_group` | `engine.rs` | engine: groups; session: faces, take_entity_id; calls: ask_liveliness_of, ask_filters_of | `Groups` |
| `ask_liveliness_of` | `engine.rs` | session: app | `Groups` |
| `rejoin_group_at` | `engine.rs` | engine: groups; session: faces | `Groups` |
| `listen_again` | `engine.rs` | engine: transport; calls: port_refused_at | `LinkPlan` |
| `port_refused` | `engine.rs` | calls: port_refused_at, judge_ports | `LinkPlan` |
| `port_refused_at` | `engine.rs` | engine: transport; calls: listen_again_pace, judge_ports | `LinkPlan` |
| `judge_ports` | `engine.rs` | calls: rest_or_end | `LinkPlan` |
| `rest_or_end` | `engine.rs` | engine: groups; session: faces; calls: goes_on_without, rest_dial | `LinkPlan` |
| `listen_again_pace` | `engine.rs` | engine: config | `LinkPlan` |
| `goes_on_without` | `engine.rs` | engine: config, policy; calls: holds_else | `LinkPlan` |
| `holds_else` | `engine.rs` | engine: transport, groups; session: faces | `LinkPlan` |
| `group_join_judged` | `engine.rs` | engine: groups; session: faces; calls: group_refused | `Groups` |
| `group_link_judged` | `engine.rs` | engine: groups; session: faces; calls: group_refused | `Groups` |
| `group_refused` | `engine.rs` | engine: groups; session: faces; calls: listen_again_pace, rest_or_end | `Groups` |
| `next_decl_watch_call` | `engine.rs` | session: decl_watches, faces | `DeclWatches::next_call_on` |
| `wait_until` | `engine.rs` | nothing of the state | a free function of the engine (no state) |
| `now_us` | `engine.rs` | engine: now_us | `Timing` |
| `jobs_due_at` | `engine.rs` | engine: tickers | `Timing` |
| `jobs_due_at` | `engine.rs` | nothing of the state | `Timing` |
| `quiet_dues` | `engine.rs` | engine: tickers, transport, router_tick_us; calls: quiet_due_ms | `Timing` |
| `quiet_due_ms` | `engine.rs` | engine: due_readings, wake, config, ledger, seen, transport, gossip_owes, session_time; session: faces; calls: besides_due | `Timing` |
| `due_inputs` | `engine.rs` | engine: ledger, transport, tickers, router_tick_us; session: matching, departed | `Timing` |
| `left_dues` | `engine.rs` | engine: due_left; calls: due_inputs, quiet_dues | `Timing` |
| `left_due_ms` | `engine.rs` | calls: left_dues | `Timing` |
| `idle_wait` | `engine.rs` | engine: config; calls: hold_ports_while_handshaking, dues, now_us, idle_wait_after, wait_until | `Timing` |
| `left_ms` | `engine.rs` | calls: dues, now_us, wait_until | `Timing` |
| `dues` | `engine.rs` | engine: groups, tickers, transport; session: next_get_deadline_ms, faces; calls: left_dues | `Timing` |
| `wake_left_to_groups` | `engine.rs` | engine: config, wake | `Timing` |
| `group_receive_ms` | `engine.rs` | engine: groups, wake, config; calls: wake_left_to_groups, dues, now_us, wait_until | `Timing` |
| `idle_wait_after` | `engine.rs` | engine: groups, clock, clock_reads, config, wake, scout_answer, transport; session: faces | `Timing` |
| `answer_scouts` | `engine.rs` | engine: (whole) | `Timing` |
| `groups_hold_input` | `engine.rs` | engine: groups | `Groups` |
| `drop_groups` | `engine.rs` | engine: groups | `Ending` |
| `end_links` | `engine.rs` | engine: links_let_go, groups, retired_groups, config, rooms; session: faces, departed, app, matching; calls: drop_groups | `Ending` |
| `sweep_gets` | `engine.rs` | session: app | wz-session-core `SessionState::time_out_gets` |
| `face_router` | `engine/direct.rs` | engine: policy, face_chains | `FaceWires` |
| `besides_due` | `engine/faces_added.rs` | engine: besides; session: faces | `AddedFaces` |
| `besides_pending` | `engine/faces_added.rs` | engine: config, besides; session: faces | `AddedFaces` |
| `besides_short` | `engine/faces_added.rs` | engine: config, besides | `AddedFaces` |
| `dial_besides` | `engine/faces_added.rs` | engine: transport, besides; session: faces; calls: besides_due, now_us, dial_added | `AddedFaces` |
| `dial_added` | `engine/faces_added.rs` | engine: transport; session: faces; calls: faces_full, place_for, link_times, push_face, now_us | `AddedFaces` |
| `dial_named` | `engine/faces_added.rs` | engine: transport; session: faces; calls: faces_full, place_for, link_times, push_face, now_us | `AddedFaces` |
| `take_face` | `engine/faces_added.rs` | engine: transport; calls: takes_a_face, place_for, link_times, push_face | `AddedFaces` |
| `takes_a_face` | `engine/faces_added.rs` | calls: handshakes_full, faces_full | `AddedFaces` |
| `handshakes_full` | `engine/faces_added.rs` | engine: config; session: faces | `AddedFaces` |
| `hold_ports_while_handshaking` | `engine/faces_added.rs` | engine: config, policy, transport; calls: handshakes_full | `AddedFaces` |
| `faces_full` | `engine/faces_added.rs` | engine: config; session: note_refused_for_untold, faces; calls: full_for_untold | `AddedFaces` |
| `place_for` | `engine/faces_added.rs` | calls: free_place | `AddedFaces` |
| `push_face` | `engine/faces_added.rs` | engine: (whole) | `AddedFaces` |
| `member_row` | `engine/group.rs` | engine: groups, config | `GroupFaces` |
| `join_group` | `engine/group.rs` | engine: groups, config, transport, policy, group_pace, group_shm, local, session_time, group_places_made; session: plane | `GroupFaces` |
| `place` | `engine/replay.rs` | session: app | `Replays` |
| `place_of` | `engine/replay.rs` | session: app | `Replays` |
| `held_place` | `engine/replay.rs` | session: app | `Replays` |
| `refused_at_write` | `engine/replay.rs` | engine: transport; session: replay_pacing, faces | `Replays` |
| `excluded_at_write` | `engine/replay.rs` | engine: transport; session: faces | `Replays` |
| `exclude_refused_now` | `engine/replay.rs` | engine: transport; session: faces | `Replays` |
| `replay_totals` | `engine/replay.rs` | engine: sequence_len, transport; session: faces | `Replays` |
| `excluded_faces` | `engine/replay.rs` | engine: transport; session: faces | `Replays` |
| `announce_whole` | `engine/replay.rs` | engine: config; calls: announce | `Replays` |
| `announce` | `engine/replay.rs` | engine: config, asks_faces, speaks_on_faces, transport; session: app, faces; calls: place_of, tell_groups | `Replays` |
| `reannounce` | `engine/replay.rs` | engine: speaks_on_faces, asks_faces, transport; session: app, faces; calls: place_of | `Replays` |
| `end_interest` | `engine/replay.rs` | calls: place, retract | `Replays` |
| `retract` | `engine/replay.rs` | engine: speaks_on_faces, asks_faces, transport; session: app, faces; calls: tell_groups | `Replays` |
| `tell_groups` | `engine/replay.rs` | engine: groups | `Replays` |
| `quiet_replays` | `engine/router_role.rs` | engine: transport; session: faces | `Replays` |
| `take_face_change` | `engine/told.rs` | calls: take_first_untold | `Telling` |
| `take_first_untold` | `engine/told.rs` | engine: groups, let_go_if_spent; session: faces; calls: member_row | `Telling` |
| `face_link_at` | `engine/told.rs` | calls: face_link_saying | `Telling` |
| `face_link_facts_at` | `engine/told.rs` | calls: face_link_saying | `Telling` |
| `face_link_saying` | `engine/told.rs` | engine: groups; session: faces; calls: member_row | `Telling` |
| `announced_face_link_at` | `engine/told.rs` | engine: groups; session: faces; calls: member_row | `Telling` |
| `standing_faces` | `engine/told.rs` | calls: standing_faces_with | `Telling` |
| `standing_faces_with` | `engine/told.rs` | engine: groups; session: faces; calls: member_row | `Telling` |
| `admin_declarations` | `engine/told.rs` | engine: config; session: app, faces | `Telling` |
| `full_for_untold` | `engine/told.rs` | engine: config; session: faces | `Telling` |

6. **Borrows apart.** `core.session.x` becomes `core.x`. The seven functions that take
   `&mut EngineHalf` beside `&mut SessionState` (`engine/direct.rs`: `dial_row`, `dial_endpoint`,
   `begin_look`, `step_look`, `take_dial_answer`, `begin_handshake`, `owe_placing`) take the state
   alone and read its engine part there. Of the 27 that take `&mut SessionState`, one whose caller
   holds a part of the engine across the call takes the parts it reads instead; the compiler names
   each.

**Steps**, each at 0 B by itself (the layout is `Core`'s, declared in the same order):

- **(3a)** wz-session-core: the parts `Engine` and `Holds` and `SessionState`'s two fields; the coop
  engine names `()` for both, so nothing of it moves. The layout (`repr(C)`) comes with (3c), where
  the engine's half enters the state.
- **(3b)** the three methods to wz-session-core, and the rest of `Core`'s methods into the
  extension traits of the table, implemented for `Core`.
- **(3c)** wz-capi-coop: the parts named (`EngineHalf`, `StateHolds`) and the state laid out as
  declared (`repr(C)`), the traits implemented for the state, `Core` deleted, `.session.` taken
  out of every path, and the half's methods that took the session moved onto the state (item 5).

- **(2)** the engine's type `CoopEngine` named `Session` (3.5) once the port's order carried the
  row's ask (P1) and the put's word was in (P2): a rename at 0 B, every name in `crates/`,
  `scripts/` and `deploy/` (the link script's mangled names among them); the design notes keep the
  name they were written with.

## 6. Interlocks with other lanes (what the main session plans the merges by)

| lane, step | the seam | how U1 takes it |
|---|---|---|
| entity-machine E1 (one tell), E3 (one store with the kind as data), E4 (one hand-off), E5 (one `declare_entity` in the port) | `replay::told`, `SessionTables`'s per-kind tables, `hand_lent_*`, the port's per-kind methods | E3's store is the entity relation of 3.2; E4's body is `RecordHand`'s; E5's `declare_entity` is P1's inherent method. Conflict: `engine.rs` and `registry.rs` are edited by both; U1's K1 lands before E4 or after it, never beside it in one integration |
| one-receive-walk S1 to S5 | `DirectSink::hand`, the registries' `dispatch_iteration_event_with_local` | S2's `match record.kind()` is `RecordHand::record`; S3's `Registry::dispatch_record(face, record)` becomes the core's after K1. Conflict: K1 deletes the registry type S3 adds a method to; land S3 first, K1 moves it |
| twin-sessions B2 (MC5), B3 (MC7), B5 (MC8) | the group's walk, wait and open | a group is a face row (`FaceKind::Group`), its members the peers of 3.2; S2 is U1's half of B3 |
| rowstore RS4, RS5 | the region form of the peers' relation, the heap form | R1 places the pools in the region by `ChainSlots::bytes`; RS4's "region form adds pool code the client links none of" stays true: the client has no listen and keeps no pool |
| transport-l2 TR6 (one transport value per link), SCE ADR 0168 | the L2 value in the face row | the face row's `transport` column is TR6's value; S1 needs it to exist as a value, not as the pump |
| twin-driver B13, TD4 | the read task's body, the lock at the doors | B13's one read body is S1's pump; TD4's one entry and exit per door is P1's `session.lock()` |
| U3 (one closed set of link types) | the pump's link driver, the send's reach of it | the pump's column holds U3's enum; K4 takes TL1a's `row_link` and removes `link_driver`, and TL1b lands on K4 (5.3); S1 does not wait on U3 |
| advanced-as-kind (B7, U4) | `EngineHolder`, the lodge | P2 waits on it |

## 7. Tests the steps add

- **Table core.** (Read against the code in 5.10.) For K3's face table: a face row taken, found and removed by its handle; a handle kept
  past its row names nothing; the dial role's row at place 0 refuses removal; a full table refuses a
  face and hands its parts back; the earliest due time is the minimum of the rows' `due_us` and moves
  when a row goes; a face's legs chain is walked and emptied at its loss with each get's leg ended once.
- **Step.** Over a `FaceIo` double that records each effect: `look(dial, Open)` dials the first
  endpoint and sets the life's due time to the dial's deadline; a look past the deadline dials the
  next; on an up dial row `look(Ended)` loses the link and, after the departure, dials again under
  the same row; on a taken row it takes the row out; `close` writes a Close through `io` once per
  up face. Over a `RecordHand` double: `walk(Batch)` of two records whose first pins a row returns
  `Owed` with the cursor after the first, and `Resume` hands the second; a walk takes the hand's lock
  once per record and never across the batch.
- **Region.** `RegionPlan::of` (built as `ArenaRegion::of`, 5.14) at compile time equals its run-time evaluation for the same limits; the
  plan's bytes are the sum of its tables' (`SlotRows::places`, `ChainSlots::bytes`); a zeroed region
  placed by the walk holds no row in any table.

## 8. What this note does not claim

- No figure here was built or measured by this lane; section 1's are the lane base's explain run, the
  steps' are estimates from those bodies.
- That each step moves its estimate: each is read on main's explain at its SHA and taken back if the
  sessions area does not fall.
- That U1 alone reaches the bar: the plan needs U2 (doors as data) after it and every lane of its
  section 4.

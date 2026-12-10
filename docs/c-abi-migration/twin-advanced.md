# The advanced feature as an extension on the session's rows (twin-advanced)

Step B7 of `twin-budget.md` (section 4), under the owner's ruling of its section 3.0: advanced is an
extension on the session's rows, with no host of its own. This lane starts from twin-doors' work
(`twin-doors.md` sections 6 and 7, merged at `de529100e2`) and does not repeat its readings; it
takes what they hold:

- a callback's context keeps its count of the subscriber, because a program may undeclare inside a
  callback (7.7);
- the cache's ring keeps a lock of its own, taken before the link's place and the session, because
  an answer replies, and a reply may call the program, while it walks the records (7.8, D8);
- a miss listener as a session row needs a listener row with a wait in the port and in both engines
  (7.8, AS6a and AS6b).

Nothing in this document was built or measured by it. Every figure is read from main's explain
report of the API twin (`explain-pico-api-coop-nostd.json`, schema 6, `cd4e64b41a`, zenoh-pico
`6a881c21dad1`), whole bodies summed over the areas the report splits them into, or is an
estimate marked "est." with its basis beside it.

## 1. What the miss listeners cost now, line by line

| body | bytes (areas) | what it does |
|---|---:|---|
| `fire_adv_miss` | 1,015 (doors 624, driver 383, sessions 8) | the host's lent listener: `fire_miss` with `MissRooms::each`, `leave_call` and `vacate` inlined, the C call under `InCallback` and `catch` |
| `MissRooms::remove` | 471 (doors 251, driver 220) | retract one room: leave, drop or wait on the condition variable |
| `MissRooms::insert` | 353 (doors 297, driver 56) | the first free room, its closure written under the book's lock |
| the two declares | 506 (owned 243, background 263) | take the closure, insert, keep the place or count the closure in it |
| `ze_undeclare_sample_miss_listener`, `_drop`, `_take` | 179 (71, 69, 39) | adopt the keep, remove the room, drop the keep |
| `Strong<MissRooms>`'s drop, `let_go_miss_place`, `let_go_miss_set` | 279 (229, 45, 5) | gone with AS2a (`643d59d74d`), after this report |
| `give_back_answering::<AdvSubState, AdvSubKept>` | 12 | the place's give-back, which runs `end_miss_set` since AS2a |
| zenoh-pico | 1,200 about (`ze_advanced_subscriber_declare_sample_miss_listener` 498, `_ze_sample_miss_listener_drop` 352, the intmap entry's free 107, the background declare 84, the closure family about 160) | an intmap of closures in the subscriber's counted state |

So the door holds about 2,520 B of miss listeners after AS2a against zenoh-pico's about 1,200. The
excess is not the protocol: zenoh-pico's walk is an intmap iteration, wz's is a book of rooms with
calls counted, so that a listener may retract itself inside its own call and a retraction made
outside a callback waits for the call (zenoh-pico's `_z_sync_group_wait`). The rooms lie in each
advanced subscriber's place: a lock, a condition variable and `MAX_SAMPLE_MISS_LISTENERS` rooms of
a closure (48 B) and a book entry (24 B) each, per subscriber.

## 2. AS6a: the port's extension listener rows, in both engines

**The structure.** `wz_capi_port::ext_listeners::ExtListenerRows`, a table the session holds and an
extension declares listener rows in, each row keyed by its owner (a word the extension names its
entity by, which stands while the owner does), holding a program's callback as plain parts (a
function over an event and a context, the context and its drop) that the table holds and walks
without reading the event. It is the rooms' protocol written once in the port: the calls of a row
are counted under the table's lock; a row is written only while no call reads it; a row retracted
while a call runs it is let go of by the last such call; a retraction waits for that call unless the
caller says it is made from inside a callback (the door knows: `InCallback::here`), as the
rooms did and as zenoh-pico's undeclare does. Added to the rooms: the owner word, a per-owner bound
(the rooms' `MAX_SAMPLE_MISS_LISTENERS`, so no program that ran is refused and none that was
refused runs), and `retract_owner`, which retracts every row of one owner at once.

Each engine holds one table and answers it through the port, as it answers its key arena and its
place lender: `SessionEngine::ext_listeners(&self) -> Option<&ExtListenerRows>`, none by default.
The cooperative engine writes it in its place with its locks made there (`init_at`, as
`HandBack`), sized `MAX_ADVANCED_SUBSCRIBERS * MAX_SAMPLE_MISS_LISTENERS` (8 x 4 = 32 rows by
the catalogue's defaults, `deploy/wz-config.toml`), the same rows the subscribers' places hold now.

**Read before writing it: the tokio engine's bound is open.** `MAX_ADVANCED_SUBSCRIBERS` is
`binding_heap = "open"` and `on_heap = "advisory"` in the catalogue, where
`MAX_SAMPLE_MISS_LISTENERS` is `binding_heap = "build"`: on the heap a session holds as many
advanced subscribers as it is asked for, each with its four rooms. A table of 32 rows there would
refuse the listeners of a ninth subscriber, which run now. So the tokio engine's table grows: rows
in blocks of `MAX_SAMPLE_MISS_LISTENERS`, a block added under the table's lock when no row is free
and never moved or freed while the table stands (a walk reads a row's callback unlocked, by its
address), the blocks' list on the heap. The table is therefore one protocol over two storages, a
fixed array lent with the engine's place and a list of blocks, chosen by the engine that makes it
(`ExtListenerRows::fixed_in`, `ExtListenerRows::growing`); the walk, the retraction and the wait
are one body over a row's address. The cooperative engine's form allocates nothing. The port's `ext-listeners` feature builds it, and
each engine's `advanced` names that feature; an engine built without `advanced` answers none, and
the door, built only with `advanced`, is refused nothing it could ask.

**Why a port table and not a kind of `SessionTables`.** The tokio engine keeps no
`SessionTables` (7.6, "The tokio engine's L3"), so a kind there would leave the tokio host on its
own form, which 7.3 rules out (O5: one host over both engines). The table is non-generic and its
rows are the session's; when B6 gives the cooperative engine its one table set and the tokio engine
drives the same L3, the table becomes a kind of it (a row of `SessionTables` keyed by an entity
row, the call counted by `RowCallback`), and its port entry goes. Named here so that step does
not rediscover it.

**What it costs, est.** The port's bodies are the rooms' bodies moved (insert about 380 with the
owner's bound, remove about 470, the walk about 450, `retract_owner` about 150, new); the engines
gain one entry each (a vtable slot and a body of a few instructions) and the table's in-place
construction (about 60 in the cooperative engine). API twin: sessions +1,050 to +1,250, doors
-800 to -1,000 (the rooms' bodies), net 0 to +250 by itself; it lands with AS6b, which takes the
rest. Client case 0 (no `advanced`, no table). Receive Ir 0 (nothing on a sample's path).

**Tests** (`wz-capi-port`, `ext_listeners::tests`, host locks):

| test | what it holds | the line whose change turns it red |
|---|---|---|
| `rows_are_walked_per_owner_in_declaration_order` | two owners, three rows: a walk of one owner calls its rows alone, in the order declared | the walk's `row.owner == owner` test, or its `min_by_key(id)` |
| `one_past_an_owners_bound_is_refused_and_handed_back` | the bound counts one owner's rows alone; the refused callback comes back undropped | the per-owner count in `insert` |
| `a_row_retracted_inside_its_call_goes_after_it` | a row retracted inside the walk's call of it is dropped as the call returns, one not reached yet is not called | `leave_call`'s take of a leaving row, or the walk's skip of a leaving row |
| `a_retraction_outside_a_callback_waits_for_the_running_call` | a retraction on another thread returns only after the call ends and the drop ran | the wait loop in `retract` |
| `retracting_an_owner_lets_every_row_of_it_go_and_no_other` | background and handled rows of one owner go, another owner's stay; a stale row's later retraction does nothing | `retract_owner`'s owner test, or the row id compared by `retract` |
| `the_table_drops_the_rows_left_in_it` | a table dropped with rows in it runs each row's drop once | `Drop for ExtListenerRows` |

## 3. AS6b: the door's miss listeners as those rows

- The advanced subscriber's kept part loses `miss: MissRooms`: `MissRooms`, `MissBook`,
  `MissRoom`, `miss_set` and `end_miss_set` go, and `CMissClosure` with them (a listener's
  closure is the row's parts, dropped by the row).
- A listener is a row of the session's table whose owner is the subscriber's state (its place's
  address, which no other subscriber has while this one stands). `fire_adv_miss` walks the
  owner's rows; the walk's call builds `ze_miss_t` once per miss and calls each C function under
  `InCallback` and `catch`, as `fire_miss` did.
- The subscriber's undeclare retracts every row it owns, background and handled, waiting for a
  running call outside a callback: zenoh-pico clears every miss handler of the subscriber at its
  undeclare (`vendor/zenoh-pico/src/api/advanced_subscriber.c`
  @ `// clear miss handlers to release user callbacks`), where the rooms let a handled listener's closure stand until its handle
  went. A handle's later undeclare finds its row gone by the row's id and does nothing. A background
  listener's closure is no longer counted in the place: the retraction is its wait.
- A handled listener keeps its subscriber's place as now (`KeptIn::into_place` in the handle's
  word, its row's index and id in `_pad`), and the place keeps the engine, the table's holder: the
  kept part holds the subscriber's engine hold (`AdvSubKept::engine`), written with the part and
  ended with the place (`KeptPast::END`, now `end_kept`), because a place of the tokio engine's
  pools keeps no engine of its own and a handle may outlive the subscriber.
- What stays: the declares' refusals (`Z_ERR_NULL` for a null closure or listener,
  `Z_ERR_SYSTEM_OUT_OF_MEMORY` one past the owner's bound, the closure dropped unlocked), the
  handle's 24 B layout, and `ze_undeclare_sample_miss_listener` returning `Z_OK` for a null or
  emptied handle.

**What it costs, est.** API twin doors -1,000 to -1,400 (the rooms' three bodies leave for the
port, the background declare loses `count_in_entity`, the free loses `leave_background` for one
`retract_owner` call, `end_miss_set` becomes a drop of one engine hold), with AS6a's port
bodies the step pair is -100 to -400 net. RAM: each advanced subscriber's place loses its lock, its
condition variable and its rooms (`MAX_SAMPLE_MISS_LISTENERS` x 72 B on a 64-bit host plus 8 B of
book) and gains one engine hold (8 B); the session's table holds the same number of rows (80 B
each, the owner word added) under one lock and one condition variable. In a kernel's image that is
one kernel lock and condition variable for the session where there was a pair per subscriber. So
the pair is mostly a structural step, as the ruling ranks it, and not a byte step: 7.5's -800 to
-1,400 for AS6 counted the rooms' bodies as going, and they move. Client case 0. Receive Ir 0.

**Tests** (`wz-capi-pico` `advanced` tests, the existing ones kept where they hold):

| test | what it holds | the line whose change turns it red |
|---|---|---|
| `a_subscribers_undeclare_retracts_its_handled_listeners_too` (new, tokio) | a handled listener's closure is dropped by its subscriber's undeclare, and the handle's undeclare after it drops nothing | the `retract_owner` call in `free_advanced_subscriber` |
| `one_past_the_listeners_of_a_subscriber_is_refused` (the existing count test, its bound now per owner) | `MAX_SAMPLE_MISS_LISTENERS` declare, the next is refused with its closure dropped | the bound handed to `insert` |
| the rooms' inside-a-call test, moved to the port (section 2) | | |
| `a_miss_listener_keeps_its_subscribers_place_until_it_goes` (kept) | the handle's keep holds the place past the undeclare | the handle's `keep_entity` |

## 4. The connectivity listener's lock, ended with its place

`Listener` (the transport and link events listeners' kept part) makes its delivery's lock where it
lies (`Delivery::write_in`, `mutex_in`); the place keeps the part in `ManuallyDrop` and the hub's
retire takes the closure out and leaves the lock. In an image whose lock is a kernel's object
(`wz_platform::os`'s `kernel` arm, whose drop calls `wz_os_mutex_destroy`), a listener's lock is
then never destroyed (twin-doors 7.7, read, not established by a run). `Listener`'s `KeptPast`
gives an `END` that drops the part where it lies: `Delivery`'s drop runs its retire on an empty
gate, then the gate's lock's drop. Cost: one body of a few instructions and a branch taken in the
listener's give-back, +30 to +60 B; client case 0 (no `connectivity`).

Test: `a_listeners_kept_part_is_dropped_where_it_lies_as_its_place_goes` writes a `Listener` whose
delivery still holds a counting closure and runs `END`: the closure's drop runs once (red if
`Listener`'s `KeptPast` names no `END`, or `end_listener` forgets the part).

## 5. The cache and the recovery on the session's get and subscriber rows

What stands after twin-doors (section 6): a get takes one callback (AS1), a source's get is named by
its tag (AS3), a job is a plain function over a count (AS4), the cache keeps the ring's lock alone
(AS5). What is left of R3 and R5, priced from the bodies and not yet read to the line:

| step | what | bodies (bytes) | est. | to read first |
|---|---|---|---:|---|
| AS8 | the host's table of 16 `GetSlot`s goes: a get's callback carries its count of the subscriber and its `Finish` itself, its fan registered in the subscriber's token, so the session's get row is the get's one record | `issue_get` (host) 912, `GetSlot::release` 259, `issue_get_on` 187, `Finish::run` 1,193, `on_reply` 451 | -400 to -800 | whether the token's registration of a fan needs the slot's index (`cancellation.rs`), and the teardown's wait of `4ee6961bd8` over a fan held by the callback |
| AS9 | the cache's records owned by the publisher's row: the ring's owner id handed from the publisher's place and not counted out (`register`), if the old handler's reach past the retraction (7.8) can be bounded by the queryable row's own wait | `CacheStore::in_ring` 621, `SessionCacheBytes::with_bytes` 141, `RingCache`'s drop 178 | -200 to -500 | 7.8 says the counter stays; this step is only worth writing if P11's wait for a running call covers the handler, which it does not outside a callback today |
| AS7 | the declarations as zenoh-pico's sequence over the rows | `declare_subscriber_state` 8,342 (doors 7,745) against 3,297; `ze_declare_advanced_publisher` 5,578 against 2,657 | read once AS6b and AS8 stand | the subscriber's half is the forms and the place (7.8); the publisher's half has no step of order left (7.8) |

B8 (one kept-sample form) stays the owner's question (`twin-budget.md` section 7).

### 5.0 AS7 read against the code

Read on the merged tip of main's `cbdfcef433`, against main's explain report of the API twin
(2026-11-29: `declare_subscriber_state` 8,144, of which 3,950 the host's `declare_in` and
`declare_over` inlined; `ze_declare_advanced_publisher` 5,479; `Declared::retract_on` 658 out
of line; `on_late_publisher` 2,639).

- **The order already holds.** The subscriber declares the subscription, the history get, the late
  publishers' subscription, the heartbeats' subscription and the token in zenoh-pico's order
  (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
  `z_result_t ze_declare_advanced_subscriber(`); the publisher declares the publisher, the cache's
  queryable, the token and the beacon in its order. No step of order is left on either side.
- **What R7 still names: a refusal retracts through the one undeclare body.** The subscriber's
  entities were four values each holding a count of the engine of its own (`Subscription`,
  `Token`) and its jobs two `Ticker`s holding two more; a refusal dropped whatever locals stood,
  one by one, in the reverse order, and did not cancel the history get already asked. zenoh-pico
  runs `_ze_advanced_subscriber_undeclare` on every refusal after the subscriber stands. The
  publisher built a `Declared` at each of two refusal sites and retracted the publisher alone at a
  third.
- **The structure.** The subscriber holds its engine once (`EngineSubscriber::engine`); an entity
  is its engine's row and the keep of its name (`DeclaredRow`), a job its ticker id. The
  subscriber is written in its place before the first declaration, each entity in its field as it
  is declared (`declare_entities`), and a refusal drops the subscriber where it lies: its `Drop`
  is the one retraction body, in the tokio runtime's order, the gets cancelled in the middle, for
  an undeclare and for a refusal alike. The publisher likewise: written in its place once its
  publisher stands, its cache, token and beacon declared into it, a refusal dropped there, and its
  `Drop` the one body (`Declared` gone).
- **The late publishers' gets.** Each of the three arms (a sequenced, a timestamped, an
  unidentified source) asked its own get through a body of its own; they name only the key and the
  finish now, and one tail asks.

AS9 after AS7: its condition is unchanged (no queryable row changed).

What is left of the advanced host, largest first, for the next steps (bodies of the report above):
the publisher's beacon is still an `Arc<dyn Fn>` over a weak count of an `Arc` of its publisher,
a `String` copy of the key and an `Arc` of the sequence number (R4 on the publisher's side: a job
of one static body over the publisher's count, a change of `AdvancedPublisherPlane::
start_beacon_timer` and of every plane); the publisher keeps its key and its `@adv` key as two
`String`s on the heap where zenoh-pico borrows the loaned key; `PicoSubscriberForms::form` 2,513;
`put_sample` 2,183 and the cache's query handler 2,076; `AdvSubKept::engine`, a second count of
the engine where the cooperative engine's place lender holds one.

### 5.1 AS8 read against the code

Read before U6-5. Since U6-5 a get's registration is the port's `TokenLink`
(`crates/wz-capi-port/src/cancellation.rs` @ `pub struct TokenLink {`): the cooperative engine keeps
it in the get's row and names itself and that row as it registers it, so `attach_after_issue` and
`tag_of` are gone, and the tokio engine boxes the same link (`fan_on`). The reading below is of the
code before that.

- The fan's registration needs no slot index: `CancellableFan::register` links the fan into its
  token's list by its address, and the key the engine tags legs with is the address and a serial
  (`crates/wz-capi-port/src/cancellation.rs` @ `pub unsafe fn register(&self, token: TokenRef)`).
  What the slot gives the fan is an address that stands from `register` to the fan's drop.
- What one get needs to stand until the engine drops its callback: a count of the subscriber (one
  word), its `Finish` (an enum over `SourceTag`, a slot and a generation: three words or more)
  and its fan (a lock, the token's handle and a link, at that standing address). A
  `ReplyCallback` carries one context word (`ReplyCallback::raw`), so with no table in the host
  that record needs another home of the get's lifetime: the engine's pending-get row.
- So AS8 is a port seam, not a step inside the door: `get_on_wire` would hand the engine the get's
  record (its fan within it), the row would lay it out where the row lies, register the fan there
  and drop the record as the row ends, after the last call and with nothing locked (the fan's drop
  takes its token's lock and tells its canceller). Both engines' pending-get tables change (the
  cooperative engine's rows, `engine.rs` @ `fn tag_of`, `fn attach_after_issue`; the tokio
  engine's get path, `faces.rs` @ `fan: Option<&CancellableFan>`), and so does every other
  caller that owns its fan (the get door, the querier, the liveliness get).
- The teardown's wait (`4ee6961bd8`) holds over such a fan: `CancellationToken::cancel` waits
  for the count each registered fan's drop gives back, and the row ends after its last call; a
  teardown inside a delivery already cancels without waiting.
- Main's decision: the get's continuation lives in the get's own row (the call's context), not
  in host slots per subscriber, and no row is widened by a fixed record: the row holds one tagged
  record whose kind says what finishes the get, sized by the largest kind the build has, so a
  build without `advanced` pays nothing. Section 5.2 is what landed.

### 5.2 AS8 as landed: the get's record in its row

**Which row.** The engine's pending-get row is begun only at the get's first leg (the cooperative
engine's `ReplyRow` moves into the tables there), while the fan must stand at one address from
its registration, made before the first leg as upstream orders it, to its drop. The row that
stands from before the issue to the end is the session's pending-get place (`EntityKind::PendingGet`,
one for each get the session holds pending, laid out at the open for the layout the ABI states),
which the program's gets already lay their record in. So the record lives there, and the
engine's row keeps the three-word raw callback whose context is that record.

**The record.** `wz_capi_pico::get_row::GetRecord`, one enum: `Program` (`GetPlace`: the C
closure, the reply gate, the fan; `z_get`, a querier's get and a liveliness get, which finish the
same way) under `query`, and `Recovery` (`wz_ext_pubsub::advanced_subscriber::RecoveryGet`: a
count of the subscriber, its `Finish`, its fan, the row it lies in and a one-byte handshake)
under `advanced`. Both pools of pending-get places (`Kind::Get`, `Kind::LivelinessGet`) are laid
out for `GetRecord`, and `Kind::Get` is built with `query` or `advanced`, since the door's
`advanced` does not select `query`.

**The host.** The subscriber's table of `MAX_PENDING_QUERIES` `GetSlot`s goes. `GetRows` (three
words in the subscriber's shared part) says where a get's record is laid out: `GetRows::lent`, a
host's rows (the door's `recovery_rows`, the session's `Kind::Get` places), or `GetRows::boxed`,
one heap block a get, for a host that lends none (the zenoh-c ABI and the Rust API, which declare
with `EngineSubscriber::declare`). `LentCore::with_get_rows` hands a lent declaration its rows; a
`LentCore` without them keeps boxes. A get no row is free for ends before it starts, as before.

**The row's return.** The row goes back when both the get's end (its callback's drop) and its
issue's return have come, whichever is last (`RecoveryGet::one_done`). The engine may drop the
callback inside `get_on_wire`, while the `&TokenLink` it was handed is still an argument of
the call; giving the row back there would free (boxed) or hand to the next get (lent) the memory
under that reference. The slots had the same window; the handshake closes it.

**Static RAM, est.** (64-bit host, the explain report's target; from the fields, not measured:
`CancellableFan` about 104 B, `GetPlace` about 160 to 168 B, `RecoveryGet` about 152 B, a
`GetSlot` about 144 B; main reads the exact figures from `process_pool`'s `get` row and
`size_of`):

| build | a pending-get row before | after | rows a session | host slots removed |
|---|---:|---:|---:|---:|
| client (no `advanced`) | `GetPlace` | `GetRecord` of one kind, the same size (no tag) | `MAX_PENDING_QUERIES` (+ `MAX_PENDING_LIVELINESS_GETS`) | none |
| API twin (`advanced`) | `GetPlace` | max(`GetPlace`, `RecoveryGet`) and the tag where no niche holds it: +0 to +8 B | 16 + 8 = 24: +0 to +192 B a session | 16 slots of each advanced subscriber's shared part: about 2,304 B less 24 B of `GetRows`, about 18,240 B a session at `MAX_ADVANCED_SUBSCRIBERS` = 8 |

Code: the host's `GetSlot` bodies (`write_empty`, `open`, `callback`, `end`, `claim` and the
table's write loop) go; `GetRows`, `take_boxed`, the handshake and the door's
`take_recovery_row` come. Receive Ir 0 (the reply's call reads the record the slot's did).

**AS9 after AS8.** Its condition is unchanged: AS8 touches no queryable row, and the queryable
row's wait still does not cover the old handler outside a callback, so AS9 stays unwritten.
AS7 is the next step (section 5's row: read the declarations against zenoh-pico's sequence now
that AS6b and AS8 stand).

**Tests** (`wz-ext-pubsub`, `advanced_subscriber::host::tests`, with a table of rows the test
lends, `TestRows`):

| test | what it holds | the line whose change turns it red |
|---|---|---|
| `a_get_lies_in_a_row_its_host_lends_until_it_is_over` | one row is taken while the get's leg stands; the leg's end gives it back, drops the fan from the token and lets go of the subscriber | `end_get`'s `give_back_row` |
| `a_get_ended_inside_its_issue_gives_its_row_back_as_the_issue_returns` | a get that reached nobody ends inside `get_on_wire`, and the issue's return gives the row back, once | `issue_get`'s closing `other_done` give-back (or a second give-back: the table asserts once) |
| `a_subscriber_whose_host_lends_no_rows_keeps_each_get_in_a_box` | the boxed form drops the record and its fan at the get's end | `give_back_boxed` |
| `a_get_its_callback_and_its_end_take_no_memory` (rewritten) | take, registration, callback, an outside reply and the end allocate nothing over lent rows; the end leaves the row to the issue still under way | `end_get`'s `other_done` test |
| `a_get_past_the_sessions_bound_ends_at_once` (its table full) | with no row free the get is not asked and its finish runs at once | the `Err` arm of `issue_get`'s take |

The door's `a_gets_place_goes_back_with_its_callback` holds the program's kind in its new
record. The door's recovery rows (`take_recovery_row`, `give_back_recovery_row`) have no unit
test of their own: a `RecoveryGet` is made only inside the host.

## 6. The steps landed

| step | commit | what it does | tests |
|---|---|---|---|
| design | `1ebb645bc4` | this document | none (docs) |
| connectivity's lock | `2452de7a5c` | `Listener`'s `KeptPast` gives `END` (`end_listener`), which drops the kept part where it lies as the place goes back: `Delivery`'s drop (a retire of an emptied gate) and the gate's lock's, so a kernel's lock is destroyed; the owner's release now takes `retire_answering`'s `END` branch for this kind, as it does for the advanced subscriber's | `connectivity::kept_tests::a_listeners_kept_part_is_dropped_where_it_lies_as_its_place_goes` (red if `END` is none, or `end_listener` forgets the part); the listener tests of the tokio engine (`closing_a_session_lets_its_listeners_go_with_no_lock_held` and the declare and undeclare counts) hold the give-back unchanged |
| AS6a, the port | `5691969071` | `wz_capi_port::ext_listeners` (feature `ext-listeners`): `ExtListener` (a function over an event and a context, and the context's drop, run once by the row), `ExtRow` (index and id), `ExtListenerRows` made in place (`write_in(place, grows)`): `EXT_LISTENER_ROWS` rows of its own, and blocks of `MAX_SAMPLE_MISS_LISTENERS` rows added under the lock when `grows`, never moved or freed while the table stands; `insert(owner, listener, bound)` hands the callback back when the owner holds `bound` rows or no row is free; `retract(row, wait)`, `retract_owner(owner, wait)`, `each(owner, call)` keep the rooms' protocol (calls counted under the lock, a callback written only while none reads it, the last call of a leaving row lets it go, a retraction waits outside a callback). `SessionEngine::ext_listeners` answers none by default; no engine answers it yet. The feature census and the non-default test gate name the feature | `ext_listeners::tests`, run with `--features ext-listeners`: the six of section 2 and `a_fixed_table_refuses_past_its_rows_and_a_growing_one_adds_a_block` (red if a table grows when made fixed, or never grows) |
| the retraction's wait, ordered | `2145246c7d` | `a_retraction_outside_a_callback_waits_for_the_running_call` holds its order by handshakes, not time: the call signals it entered and holds at a gate; the test opens the gate only once the retraction counts itself waiting (`Book::waiting`, test builds alone) or has returned, and asserts it has not | the test itself (red if `retract`'s wait loop goes: the retraction returns while the call is held) |
| AS6a, the cooperative engine | `4ea1d02f61` | `CoopEngine::ext_listeners`, a field under `advanced` written in place at the open with `grows` false (`EXT_LISTENER_ROWS` rows, no allocation); `advanced` names `wz-capi-port/ext-listeners` | `an_advanced_session_holds_a_fixed_table_of_listener_rows_of_its_own` (`--features advanced`; red if the table grows or the engine answers none) |
| AS6a, the tokio engine | `407d512971` | `SharedSession::ext_listeners`, a box made in place with `grows` true (`ExtListenerRows::boxed`), under `wz-capi-core`'s `advanced`, which names the port's feature | `faces::ext_listener_tests::the_sessions_listener_rows_grow_past_their_own` (`--features advanced`; red if the table is made fixed) |
| a row's name, one word | `b9d5e8d4ae` | `ExtRow` is one word: the row's index in the low half (`INDEX_BITS`, half a word), and in the high half how many times the row was taken. Chosen over a `usize` declaration id beside the index because the handle then keeps its row in one of its two pad words on every target, and a stale name can only alias a later declaration once the SAME row has been taken 2^16 times again on a 32-bit target (2^32 on 64-bit), where a global 32-bit id aliases after 2^32 declarations of any row but costs a second word. A table refuses a row past what the low half names. The walk's order is a separate internal `u64` sequence | `a_rows_name_is_one_word_that_changes_each_time_the_row_is_taken` (red if the name leaves out the take count); the six of section 2 updated |
| AS6b | `f3b01a353b` | as section 3: `MissRooms`, `MissBook`, `MissRoom`, `miss_set`, `end_miss_set` and `CMissClosure` gone; `AdvSubKept::engine` written with the part and dropped by `end_kept`; a listener is a row owned by its subscriber's state address (`owner_of`), declared with the bound `MAX_SAMPLE_MISS_LISTENERS`; `fire_adv_miss` walks the owner's rows, calling each under `InCallback` and `catch` (a C function over `ze_miss_t` called through the row's form, pointer arguments being ABI-compatible; a closure with no function is a row that calls nothing); the subscriber's undeclare retracts every row it owns, waiting outside a callback; the background declare counts nothing in the place; a handle keeps the place and its row's word in `_pad[0]` | tokio: `a_subscribers_undeclare_retracts_its_handled_listeners_too` (red without the `retract_owner` call in `free_advanced_subscriber`), `one_past_the_listeners_of_a_subscriber_is_refused` (red if the bound handed to `insert` is not the subscriber's), `miss_listeners_join_the_set_and_leave_it_one_at_a_time` and `declaring_and_retracting_miss_listeners_takes_no_memory` updated; cooperative: `a_miss_listener_keeps_its_subscribers_place_until_it_goes` kept; the inside-a-call test is the port's |
| gate rows | `1710b0f0f5` | the non-default tests gate runs `wz-capi-coop`'s `tests::an_advanced_session_holds_a_fixed_table_of_listener_rows_of_its_own` and `wz-capi-core`'s `faces::ext_listener_tests::` with `advanced` | the two named |
| AS8 | `7bfafc9351` | as section 5.2 | as section 5.2 |
| AS7, the subscriber | `92a9512a9f` | as section 5.0: one engine count, entities as `DeclaredRow`s and jobs as ticker ids, the subscriber written in its place first and dropped there on a refusal, its `Drop` the one retraction body (the refusal now cancels the history get too) | `host::tests`: `a_declaration_refused_part_way_retracts_what_stands_in_order` (new; red without `place.assume_init_drop()` in `declare_over`'s refusal arm, or with a retraction left out of the drop), `a_subscriber_holds_its_engine_once_for_all_it_declared` (new; red if an entity or a job clones the engine again, or the drop leaves the count), `the_detection_token_is_last_and_the_entities_retract_in_order` and `a_background_subscriber_retracts_nothing` hold the drop's order and the background unchanged |
| AS7, the publisher | `34c7b8c6fe` | as section 5.0: written in its place once the publisher stands, the cache, token and beacon declared into it (`declare_entities`), a refusal dropped there; `Declared` folded into the `Drop` | `advanced_publisher::tests`: `a_refused_declaration_hands_what_stands_back_to_the_plane_in_order`, `a_refused_beacon_hands_back_what_stands_before_it` (red without the refusal arm's `assume_init_drop`), `a_publisher_is_declared_in_the_place_its_host_gives` |
| AS7, the late gets | `b3290420df` | the three late-publisher arms name the key and the finish, one tail asks the get | `host::tests::a_timestamped_or_unidentified_late_publisher_is_asked_on_its_tokens_key` (new); `a_late_publisher_has_its_cache_recovered` holds the sequenced arm |
| AS7 taken back | `2fff97539a` | main measured the twin 2,523 B larger over AS7's three commits (`92a9512a9f`, `34c7b8c6fe`, `b3290420df`); the three files are as the merge `16795ba732` left them, and the host they trimmed is replaced by `advanced-as-kind.md`'s steps rather than trimmed further | none (a restore) |
| AS8's two reds | `90fbd1f2ea` | `TakeRow` answers `Option<TakenRow>`: a host with no row free drops the record, which carries no finish yet, and the issuer runs the finish itself, so no 152 B record goes back by value; `no_get_stands` reads the token alone (a get's fan stands on it until its record is dropped), as AS8 removed the slots it walked | `host::tests::a_get_past_the_sessions_bound_ends_at_once` (red if the refusal arm of `issue_get` runs no finish) |

Not written by this lane yet: AS9 (its condition does not hold, sections 5.0 and 5.2). On the cooperative engine the place's
lender already holds the engine, so `AdvSubKept::engine` is a second count there (one word and
its drop); it is kept on both engines for one body, a trim to read once the rest stands.

Expected of the connectivity step (estimate), API twin: +30 to +60 B (`end_listener` and the
`END` branch of the listener's give-back and of its owner's release); client case 0. Receive Ir 0.

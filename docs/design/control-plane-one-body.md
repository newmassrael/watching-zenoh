# The control plane as one non-generic body (lane CP)

Status: being built, read in main's code on 2026-12-13: CP-1, the owed writer of CP-5, part of CP-6
and the first part of CP-7 (`28258c7278`, `75ff393c8e`, `4bd9047b6e`) are on main; the rest of CP-5
to CP-7 and CP-8 are left (section 4).

The coordinator's decision of 2026-12-09, option (b): the session's control plane is separated from
its data plane as a matter of structure, not of size levels. The control plane is made non-generic
over the host's callback type, and over the link and clock types as well, so that it is compiled
once, in its own crate, whatever the engine is instantiated with. This document is the design that
decision asked for, written before any code: the boundary, the steps, the size expected, and how
the lane relates to D3 (`docs/design/d3-one-call-path.md`), U1 (`docs/design/u1-one-session-core.md`)
and T9 (`docs/design/tokio-engine-exit.md`). The coordinator read it on 2026-12-09;
section 8 holds the decisions taken on it.

## 1. What this lane is, and what it is not

- **Planes.** The data plane is the work done once per message: a put and the turn of a get
  (`z_put`, `z_publisher_put`, `z_get` and its replies), the receive of a Push down to a
  subscriber's callback, and the answer to a query. The control plane is the work done once per
  object, per link event or per timer: the open plan and assembly, the replay of declarations to a
  face that comes up (`engine/replay.rs`), the declarations and interests that arrive, scouting,
  the admin space's answers, and the close. The two planes are told apart by measurement
  (section 2), not by guess, as section 7 of `docs/size/win-budget/text.md` requires.
- **Not a size level.** In `capi-nostd`, `ship` and `capi-small` (`lto = "fat"`,
  `codegen-units = 1`, `crates/Cargo.toml`), the whole library is one LLVM module, optimised at
  the root's level. Cell M1 read this on 2026-11-26: code moved into a crate built at
  `opt-level = "s"` read -1,899 bytes where it left and +1,875 where it arrived
  (`docs/size/win-budget/text.md`, section 1 and section 9, O1). So the crate this lane makes buys no
  size level in any shipped library. A per-crate level is honoured only in a profile without fat
  LTO (`release`, `lto = "thin"`), which ships nothing; cell CP-M2 reads it there before anyone
  relies on it. The crate is for ownership, and for making "one body" a property the dependency
  graph enforces (section 3.5).
- **Not PGO.** Profile-guided optimisation binds the build to a training input, costs
  reproducibility, and would hide the structural problem this lane removes. It is not part of the
  lane.
- **The form is P5's.** `docs/size/win-budget/text.md` P5 already states the rule for cold planes: no
  type parameter, one call site, out of line, no new adapter. This lane applies P5 to the whole
  control plane at once, and gives the boundary its types.

## 2. Readings

Read on 2026-12-09 from the `pico-api-coop-nostd` case of the capability-cost lane (x86_64 Linux,
`capi-nostd`, `libwz_capi_pico.so` with its DWARF): every body reachable from the exports was
classified by the roots that reach it. A body reachable only from control entries is
control-exclusive; a body any data entry reaches is the data plane's.

| set | bytes |
|---|---:|
| data plane (reachable from a data entry) | 286,091 |
| control-exclusive | 266,578 |
| of which codegen'd in the `wz_capi_pico` unit (instantiated there) | 211,050 |
| of which outside it (`wz_session_core` 21.2 K, `wz_ext_pubsub` 15.8 K, `wz_capi_coop` 10.1 K, others) | 55,528 |

The 211,050 bytes in the `wz_capi_pico` unit split by the crate whose source they come from:

| source | bytes | what it is |
|---|---:|---|
| `wz_capi_pico` | 65.5 K | the doors themselves (D3's, not this lane's) |
| `wz_capi_coop` | 86 K | the engine's control methods, instantiated for `Session<L, C, PicoCallbacks>` |
| `wz_session_core` | 23 K | generic helpers of the tables and the declarations, instantiated with the engine's rows |
| `wz_runtime_coop` | 18.5 K | the link runtime's control paths (`LinkActions<C, D>`, dial, lease) |
| `wz_ext_pubsub` | 11.4 K | the advanced plane's control paths |
| others | 6.4 K | |

So about 145 K of the control plane's code is generic code of other crates, compiled where the
engine is instantiated. Fat LTO makes that location irrelevant to its size. What it decides is the
form: a generic body may be inlined into every caller and specialised to the link and clock types,
and it is copied into every build that instantiates the engine with other types. That copying is
the cost this lane removes. Section 1 of `docs/size/win-budget/text.md` measured 30% of the sessions
area as inlined copies; cell CP-M1 reads the same figure for the control set before CP-6.

## 3. The boundary

### 3.1 Today

The engine is `Session<L: CoopLinks, C: ClockSource, Abi: EngineCallbacks>`
(`crates/wz-capi-coop/src/engine.rs`, `pub struct Session<`), and its state is
`EngineState<L, C, Abi>`. The control code is written as methods of those two, and as the trait
`Replays<L, C, Abi>` of `engine/replay.rs` over `Legs<'_, C, L, Abi>`. Each type parameter
reaches the control code in a different way:

- `Abi`, through the rows: the tables are `CoopTables<Abi>`, whose row types
  (`SubscriberRow<Abi>`, `QueryableRow<Abi>`, `ListenerRow<Abi::Matching>`, `ReplyRow<Abi>`, via
  `CoopRows<Abi>`) carry the callback column beside the row's own facts. A walk over the rows is
  generic because one column is.
- `L` and `C`, through the faces: each face's control facts (`FaceUp`: its replay and what
  its link said as it came up) lie in the face's record, `Face<C, L, Abi>`, beside its link, so
  every walk of the faces, and every method that reaches one face's replay, is a method of
  `EngineState<L, C, Abi>`, whether or not it sends. A change of the declarations is sent by one
  body already (`Delta`'s `SendTo`, handed to the walk as `&dyn SendTo<C, D>`); the link-state
  list and the keep-alive are the only control sends written as a closure of their own (read
  2026-12-09).
- `C`, through time: the replay reads the clock once, in `redeclare`; the rest takes `now_ms`.

The face's facts are already non-generic (`FaceUp`), and so is the replay's plan
(`Replay`, `Plan`, `Told`, `Delta`).

### 3.2 After

The control plane is a set of functions with no type parameter, each `#[inline(never)]`, each
called from one generic shell. A shell is a short inherent method of `Session<L, C, Abi>`: it
gathers the plain inputs, calls the plane once, and carries out what the plane returns.

| parameter | today | after | dyn? |
|---|---|---|---|
| `Abi` (host callbacks) | in the row types (`CoopTables<Abi>`) | the rows split into a non-generic head (entity id, kind, key handle, interest state, flags) and the callback column (`Columns<Abi>`), both addressed by the same handle; the plane takes the heads alone; what the plane decides the program is told (a matching status, a token, a hello, a row let go of) it returns as a `HostEvent` value, and the shell hands each to the callback column | no |
| `L` (links) | the walks of the faces are methods over the face records, which hold the links | the shell walks the faces and sends; for each face it lends the plane that face's control facts (`FaceUp`) and the plane decides the face's step (whether it is told, where its replay moves) and is handed the link's answer before the next step; every message is one plain value (`ControlMsg`: a change, a link-state list, a keep-alive) written by one generic `write_control(actions, &ControlMsg) -> bool` | no |
| `C` (clock) | read inside the control code | the shell reads it once and passes `now_ms` (the replay's `plan` and `begin` already take it this way) | no |
| a dial during the open | generic over `L` | the plane returns the dial it wants (a `Verdict`); where it must reach the platform itself, it uses the link record of P7, R1's `LinkDriver`, which is already a trait object | already dyn |

No new trait object is made. That is P5's third rule, and M1's reason for it (an adapter of
`&dyn` cost +880 bytes). No callback runs inside a walk of the plane: the plane returns each event
as a `HostEvent` value and the shell calls the callback after the walk. Only an event whose answer
the walk's result depends on may take a `&mut dyn HostCalls`, for that event alone, and such an
event is named in this section before the step that adds it lands. None is named yet. A link's
answer to what it is told is not a callback: the replay's cursor, a refusal's exclusion and an
aggregate's told mark read it, so the plane takes it as the input of its next step (the shell
sends one step, then hands the plane the answer), and no trait object carries it.

### 3.3 Cost, counted in calls

| event | calls the split adds | indirect calls |
|---|---|---|
| a put, a get's turn, a reply | 0 | 0 |
| a received Push | 0 (the receive's one branch on a non-Push header exists today) | 0 |
| a received control message (declare, interest, final, OAM) | 1 out-of-line call into the plane (text.md S4's `control_in`) | 0 |
| a declaration or undeclaration by the program | 1 call into the plane, then one `write_control` per face it reaches, which is the number of sends today | 0 |
| a face that comes up (the replay) | 1 call per replay turn | 0 |
| open, close, a scout tick, an admin query | 1 each | 0 beyond today's `LinkDriver` |

The per-message path takes no call it does not take today, and no table lookup (P1; D3 3.5,
"interpret where a door runs per object, specialise where it runs per message").

### 3.4 The plane's state

`ControlState`: the row heads, the replay state (`Replay`, `Plan`), the faces' `FaceUp` facts (lent
one face at a time while the shell walks the records that hold them),
the key arena's handles, the session's plan of counts (U1 3.6, "the open as a const region plan"),
all non-generic. The shell lends it to the plane under the session's one lock, as the state is
lent today (`CoreGuard`); the plane takes no lock of its own (D3 3.7, one critical section per
operation).

### 3.5 Where it lives

A crate of its own, `wz-session-control`, made in CP-1 so that the graph holds the boundary from
the first step. `wz-session-control` depends on `wz-session-core` and on nothing that names a
link stack, a clock source or an ABI's callbacks: `wz-session-control` does not depend on
`wz-runtime-coop`, `wz-session-control` does not depend on `wz-capi-port`, and
`wz-session-control` does not depend on `wz-capi-pico`. `wz-capi-coop` depends on
`wz-session-control` and holds the shells.
The crate does not make the code smaller (section 1); it makes "the plane names no `L`, `C` or
`Abi`" a fact the build checks, because the plane cannot name a type of a crate it is not built
against. Each step moves into the crate what names none of the three; what still names one stays in the engine's
crate until the step that frees it, and CP-8 moves the last of it. The rows name `Abi` for good:
their callbacks are the ABI's, and the bodies that touch them stay with the shells (3.6). The rule that a product's name carries no `wz` is for products; this crate is internal.

### 3.6 The rows' callback column (CP-4, not needed)

Read on 2026-12-09. `Abi` reaches the tables in one place: `CoopTables<Abi>` is
`SessionTables<CoopRows<Abi>, RowPolicy>` (`crates/wz-capi-coop/src/engine.rs`), and
`CoopRows<Abi>` is a `RowCallbacks` (`crates/wz-session-core/src/session_tables.rs`) whose five
row types are the ABI's callbacks: `SubscriberRow<Abi>`, `QueryableRow<Abi>`, `LivelinessRow<Abi>`
in the one table of entities, `ListenerRow<Abi::Matching>` in the write filters' table and
`ReplyRow<Abi>` in the pending gets' table. The same trait also carries what is not the ABI's:
the presences of the queryables, the liveliness rows, the filters and the gets, the gets' legs
column and where the subscribers' rows are published. CP-4 splits the two: a non-generic shape of
the tables (those presences, which are the engine's features, not its callbacks) parameterises
`SessionTables`, whose rows keep their heads alone, and `Columns<Abi>` holds each row's callback,
found by the same handle as its head.

A callback's life is its row's (`docs/c-abi-architecture.md` P11): a call is begun on a pin of
the row's slot, and a row removed while pinned is retired and handed back by its last unpin, so
its callback is dropped with no lock held. The column must keep that life. Two forms keep the
column at its head's slot index:

- **(A) a second row array on the same `RawSlots`.** A table whose rows have a column lays out two
  arrays at the open, the heads and the callbacks, at the same slot index, each of its own
  stride; one metadata column (`Meta`: generation, free link, pins, state) and one free list
  serve both. `take` hands back both places, `remove` and the last `unpin` free both, and the
  typed face reads a callback by the handle that found its head, after the one generation check.
- **(B) a `RawSlots` of its own for each column, matched by handle.** The column is a slot map
  of its own; the insert takes the head's slot and then the column's at the same index, and
  every remove, pin, unpin and retirement is made on both.

| | (A) one slot, two arrays | (B) two slot maps by handle |
|---|---|---|
| RAM per slot | the callback's bytes | the callback's bytes and a second `Meta` (8 bytes) |
| RAM per table | 0 | a second `Core` (6 bytes) |
| shared bodies (`take`, `remove`, `unpin`, `release_over`) | each hands back a second place: one multiply and add more, in bodies that are out of line already (estimate +40 to +80 B in all) | unchanged, but called twice |
| call sites | unchanged: one insert, one remove, one pin, one unpin | each of them twice: 178 pin, unpin and release sites in `wz-session-core` and `wz-capi-coop` today, and the insert and remove paths (estimate +10 to +20 B a site) |
| the per-message path | unchanged: a delivery pins the row once, as now | a second pin and unpin on every delivery that calls a callback, which acceptance 1 forbids |
| the invariant "a callback lies at its head's index and lives as long" | held by construction: one free list, one generation, one pin count | held by every caller: the two free lists must stay identical, a column full while the heads have room is a refusal with no meaning, and a generation or pin count that drifts is a callback dropped under a call or a row whose callback was never dropped |

Lane D9 built columns of this kind for the entities and refused them
(`docs/design/d9-entity-relation.md` section 10): its tables already share their untyped core, so a
column view adds a walk, a room check and views at the callers, read at 1,008 B client and 2,202 B
api for the filters and listeners alone, more than the typed shells it removed. The same holds
here in an image of one ABI, where no body is instantiated twice: the column pays only where an
image instantiates more than one ABI over the same tables (T9). CP-4 is therefore built only on a
reading of such an image, and the column of (A) with it, not before.

Which images instantiate more than one: the zenoh-c library on the cooperative engine
(`wz-capi-c` `os-host`) and the zenoh crate on it (`wz` `zenoh-engine-coop`) both take
`wz_capi_port::PortCallbacks`, the default `Abi` of the engine, so a program of both is one
instantiation; the pico library takes `PicoCallbacks` (`crates/wz-capi-pico/src/callbacks.rs`),
and the facade refuses it beside the zenoh-c library (`crates/wz/src/lib.rs`, `api-compat-pico`
with `api-compat-c`). The one build of two is the facade with `api-compat-pico` and
`zenoh-engine-coop`, which no size case builds today.

(A) is chosen. What it asks of T-ROWS: `RawSlots` carries an optional second rows column
(`RowsAt` and its stride, none for a table without one), laid out by the region plan beside the
heads as one more line of the table; `take`, `remove`, `unpin` and `release_over` hand back
the column's place with the head's; the typed face gains a column view addressed by the head's
handle. A removed callback is handed back by value to its caller, as `remove` hands back a row
today, so its drop stays the program's and runs with no lock held.

Neither form is built (coordinator, 2026-12-09). Every shipped image instantiates the engine with
one `Abi`, so the type parameter is the right abstraction: the engine is statically polymorphic
over the C ABI's form, and the column would pay nothing. One callback set for every ABI, with the
parameter deleted (U-ABI), was read and rejected: a marshal builds the object the program is
lent, whose layout the ABI's accessors read, so the set would take pico's object layer below the
port (`bytes.rs`, `encoding.rs`, the loaned key expressions, about ten thousand lines), and the
query's marshal names the cooperative engine's handle, which a crate below the port cannot; for
0 B an image and a layer no other ABI shares, zenoh-c handing `Arc` closures over another layout.

### 3.7 Control in (CP-6)

Read on 2026-12-09 (`crates/wz-capi-coop/src/engine/direct.rs`, `engine/registry.rs`). The read hands
each record by its kind in one match (`DirectSink::on_record`), as zenoh-pico's receive switches on
the tag once. Push, Request and Response are data: each is handed to the program's callbacks and
stays on the path its Ir cells measure. The rest are control: a Declare (its peer's aliases, the
declaration planes, a peer token for the liveliness subscribers or a pending liveliness get), an
Interest (its FUTURE half kept, its CURRENT half answered from the session's tables), a
ResponseFinal (a leg of a get ended), an OAM (a topology list for the session's gossip), and the
events that carry no record (`DirectSink::hand`: a group's member that came or went, the shared
memory a handshake moved, the declaration watches' synced mark).

What makes these arms generic over `L` and `C` is not what they read but the type they borrow it
through: `Dispatch<'_, FaceRec<C, L, Abi>, Abi, EngineHalf<L, C, Abi>, StateHolds<L, C, Abi>>`
(`engine.rs`, `StateDispatch`). Their bodies reach the faces through `dyn FaceSets` already, a
face's row (`FaceRow`) names neither, and every other part they read names neither: the
application's tables (`App<Abi>`), `matching`, `decl_watches`, `delivery`, `gets`, the
session's gossip (`SessionGossip`), the routed matches (`RoutedMatches`) and the policy facts of
the engine's half (`asks_faces`, `aggregate_filter_match`, `querier_matching_includes`).

The boundary:

- **`ControlParts<'a, Abi>`**: borrows of those parts, the engine half's facts read into values,
  made by the shell from the engine's state in one body. The rows keep `Abi` (3.6).
- **`control_in(parts, face, record) -> AfterRecord`**, `#[cold]` and `#[inline(never)]`, one body
  an image: the hot match keeps Push, Request and Response and calls it once for every other kind.
  Each arm is a function over `ControlParts`; `hand`'s events get `control_event` alike.
- **An Interest's CURRENT answer** is a walk the shell steps, as a transfer's is (CP-5 (c)): the plane
  yields each `Delta` of the tables the Interest reaches, and the shell writes it as
  `ControlMsg::Change` through the face's actions and hands back whether the link took it. No sink
  trait object enters the plane (decision 1).
- **The shell keeps** the session's lock, the face's send place an Interest's answer waits for, the
  peer tokens handed to the liveliness subscribers and the gets ended, both with the lock let go
  of (program callbacks), and the declaration watches told after the record.

What is to be read before the code: CP-M1's reading of the copies of these arms inlined into the
hot bodies text.md S4 names (`DirectSink::event` 2,250, `link_turn` 2,284, `drive_link` 2,729),
which decides the order of the arms; and whether the group's reads hand the same arms through a
second copy, which one entry removes (since read: they are walked into `DirectSink` itself).

## 4. Steps

Each step lands alone and is judged by section 6's criteria.

| # | step | depends on | removes |
|---|---|---|---|
| CP-0 | cells CP-M1 (the inlined copies inside the control set, from the image's DWARF) and CP-M2 (a crate's level under `release`) read and written here | none | nothing; decides CP-4's and section 5's estimates |
| CP-1 | one form for a replayed change: `Told` (what the plan keeps, its texts as spans of the plan) and `Delta` (what a face is sent, its texts borrowed) become one enum over the form of its texts, and `told_of` and `Told::delta` one map over its text fields, so each kind's fields are written once; the enum is generic over the text's form alone, never over `L`, `C` or `Abi`, and lives in the crate this step makes | none | the second walk over the kinds |
| CP-5 | the replay as plane functions, `Abi` left in the rows (3.6), in parts that land apart: (a) `ControlMsg` and `write_control`, the link-state list and the keep-alive messages beside a change; (b) the clock out, `redeclare` taking `now_ms` from its shell; (c) the transfer's walk over the places as a plane value the shell steps; (d) the walk of the faces, a face's step decided by the plane from its `FaceUp`, and `Replays<L, C, Abi>`'s methods split into plane functions over the tables and a face's facts and shells that walk and send | CP-1 | the replay's `L` and `C` |
| T-ROWS | text.md S2 (`docs/size/steps/size-steps.md` SS-10): a row written in its slot and read where it lies; opened by this lane | none | the rows moved by value through every caller |
| CP-4 | not needed: every shipped image instantiates one `Abi`, so the rows keep their callbacks and the engine stays generic over the ABI's form (3.6) | - | - |
| U-ABI | rejected: one callback set for every ABI and the `Abi` parameter deleted would move pico's object layer below the port for 0 B an image (3.6) | - | - |
| CP-6 | control in (section 3.7): `ControlParts` and one `#[cold]` `control_in` for the Declare, Interest, ResponseFinal and OAM arms and the events with no record, an Interest's answer a walk the shell steps; `Abi` left in the rows as in CP-5 | CP-5 | the control arms of the generic receive |
| CP-7 | open and close: the open plan and the teardown, as text.md S3 and U1 3.6 state them, `Abi` left in the rows as in CP-5 | CP-5 | the open's and the close's parameters |
| CP-8 | scouting and the admin space's answers; the plane's last body moves into its crate | CP-5 to CP-7 | the last control body that names `L` or `C`; the bodies that touch the rows stay with the shells (3.6) |

The order is CP-1, CP-5, T-ROWS, CP-6, CP-7, CP-8. CP-2 and CP-3 of the first draft are
parts (a) and (b) of CP-5: the sends they were to gather were one body already but two, and the
clock is read once, so neither removes a parameter before the walks do. CP-6 and CP-7 are the rows
text.md names T-READ and T-OPEN. No lane holds those now, and this lane writes them, so one lane
holds the boundary from its first step to its last. A body that names none of `L`, `C` and
`Abi` but reads a cfg the engine's build script decides (`Replay` reads `wz_plans`) moves into
the crate only once the crate reads the same decision.

## 5. Size expected

No credit is taken for a size level (M1). The estimate is the form's alone, against the pico image
of section 2:

| part | today | expected change | basis |
|---|---:|---:|---|
| open, assembly, close (CP-7) | about 15,200 (text.md S3) | -8 to -10.7 K | text.md S3's estimate, which holds by P5's form alone |
| replay and its writers (CP-1, CP-5) | to be read in CP-0 | 0 to -0.5 K | read 2026-12-09: the change's send is one body already and the replay is instantiated once in this image, so what moves out of the record's type is not copied less here; the two closures and the second walk over the kinds go |
| the tables' heads and callback column (CP-4) | the three tables of rows that keep a callback | 0 | not built: one `Abi` an image (3.6) |
| control in (CP-6) | part of text.md S4's 11,600 | -2 to -4 K | the control arms out of the generic receive |
| scouting, admin (CP-8) | to be read in CP-0 | -1 to -3 K | the same form |
| total on the pico image | 145 K of generic control code | -11 to -18 K | |

Where the engine is instantiated more than once with other link or clock types, each further
instantiation now copies the whole control plane; after the split it copies the shells alone.
That is the larger effect, and it is the one T9 needs (section 6). No shipped image instantiates
it with more than one `Abi` (3.6). CP-M1 can move these numbers in either direction; it is read
before CP-6, and this table is rewritten with it.

## 6. Relation to D3, U1 and T9

- **D3 (`SessionApi`).** D3-8 makes the doors generic over `SessionApi`, instantiated once, each
  method an `#[inline(always)]` forwarder to the session's inherent method, so the trait compiles to
  nothing in the pico image (D3 4.3, G1). This lane changes nothing above that line: `SessionApi`
  keeps its methods, and the inherent methods it forwards to become the shells of section 3.2. The
  plane is part of L3, below the session's inherent methods, not a third layer between the doors and
  L3 (D3 3.1). D3-8 and CP-1 and CP-5 are independent; T-ROWS, which this lane
  opens, D3-6 not being on main, changes the rows and not the plane. D3-9 (the
  tokio path deleted with P5) is not a precondition: the tokio engine does not reach the cooperative
  session's control code.
- **U1.** U1 3.6's open as a const region plan is CP-7's input: the plan is the plane's, the placing
  of cells at its offsets the shell's. U1's S3 (the close and the drive's calls of the C ABI on the
  pump) leaves the type deletion to D3-8 (U1 5.13), and this lane's close (CP-7) is the plan read
  backwards, as text.md S3 states it.
- **T9.** T9 moves the remaining consumers of `wz-runtime-tokio` onto the cooperative engine. Each
  of them instantiates the session with its own link stack, clock and callbacks (`std` links, the
  Rust API's callbacks), so each would carry a copy of today's control plane. The condition this
  lane sets for T9 is the one section 3.5 enforces: the plane names no link stack, clock or ABI, so a
  T9 consumer adds its shells and its data plane, and shares the one control plane. A T9 row that
  would need a control behaviour only one consumer has adds it to the plane as data (a kind, a flag),
  not as a type parameter.

## 7. Acceptance

1. **The per-message path does not move.** The receive and send callgrind of text.md section 7
   (cell M2) read no higher Ir per message after each step.
2. **One body.** After CP-8, no function of the plane's crate has a type parameter, and the image of
   each case links one copy of each plane entry (read with `nm`).
3. **The bytes.** Each step reads the control-exclusive bytes of section 2's image before and after,
   with the reachability classification of section 2, and reports them against section 5's table.
4. **The tests.** The engine's replay, declaration, interest, open and close tests pass unchanged; a
   step that changes what a face is sent changes no test's expectation of the wire.

## 8. Decisions

1. No callback runs inside a walk; an event whose answer a walk's result depends on takes a
   `&mut dyn HostCalls` for itself alone and is named in section 3.2 (coordinator, 2026-12-09).
2. The crate is `wz-session-control`, made in CP-1 (coordinator, 2026-12-09).
3. This lane writes CP-6 and CP-7 (coordinator, 2026-12-09).
4. CP-2 and CP-3 are parts of CP-5; CP-5 goes first with `Abi` left in the rows, then T-ROWS,
   which this lane opens, then CP-4 (coordinator, 2026-12-09).
5. CP-6 and CP-7 come before CP-4, as plane functions with `Abi` left in the rows; CP-4 waits for
   the reading of an image of two ABIs (3.6) (coordinator, 2026-12-09).
6. CP-4 is not needed and U-ABI is rejected: every shipped image instantiates one `Abi`, and the
   engine's type parameter over the ABI's form is the abstraction kept (3.6) (coordinator,
   2026-12-09).

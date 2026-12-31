# One call path from a C door to the session (the façade collapsed onto L3)

Status: reference, 2026-12-21.

Design D3, built: section 11.12 reads each step in main's code, and no step that moves the image is
left. Design of 2026-12-02, on `origin/main` `2ba62534de`, kept below as it was written. Deliverable 1 of the D3 lane: the design the
owner rules before any of its code is written. It is step S3 of
`claudedocs/size-whole-image-breakdown-2026-12-02.md` (section 6; the report) and finishes step 5 of
`docs/c-abi-architecture.md` section 5 ("Thin façade (L4)") and its principle P7. It is designed under the
owner's standing order of 2026-12-02 (design the most long-term correct, textbook structure, ignoring cost,
then build it, measured) and the coordinator's contract ruling of the same day (a preset's contract is
exactly the contract of what it replaces; a guarantee stronger than zenoh-pico's is a switch, off in the
zenoh-pico preset and on where a wz profile states it).

Nothing here was built or measured by this lane. Every "measured" figure is the size ledger's explain run
of int-1202w2 that the report reads (`explain-api-w2.txt`, `explain-cc-w2b.txt`, `nm-api-w2.txt`,
`nm-cc-w2b.txt`: case `pico-api-coop-nostd`, the api twin, and `pico-client-coop-nostd`, the client;
zenoh-pico pin `6a881c21dad1`); every figure a step is expected to move is an estimate and is named one.

## 1. The problem, in the report's numbers

### 1.1 What the doors cost against zenoh-pico

| reading (api twin unless named) | wz | zenoh-pico | source |
|---|---:|---:|---|
| doors area | 122,675 | 61,195 (2.00x) | report 3.2 |
| doors job (the doors' own work, by body name) | 52,844 | 26,222 (2.02x) | report 2.2 |
| of it, `doors/query-get` | 15,703 | 5,018 (3.13x) | explain job table |
| of it, `doors/session` | 4,876 | 1,413 (3.45x) | explain job table |
| of it, `doors/keyexpr` | 5,158 | 2,207 (2.34x) | explain job table |
| the port's own code in the doors area (`wz_capi_port`, `::ext_listeners`, `::declare_request`, `::query`) | 8,755 | 0 | explain doors modules |
| language runtime code inlined into the doors (`Option`, `?`, drop glue, moves) | 35,225 | 298 | explain doors header |
| client doors area | 32,535 | 19,034 (1.71x) | report 3.9; its port 2,806 |

Whole bodies (every area, `nm`; a body is counted whole wherever its bytes are placed):

| holder | api | client | what it does |
|---|---:|---:|---|
| `impl SessionEngine for CoopEngine` (17 / 11 bodies) | 12,993 | 5,803 | reads the port's vocabulary back into L3's around the L3 work it calls |
| `impl KeyHolds / Tickers / SessionDrive` (7 / 3) | 8,311 | 1,078 | the same for keys, tickers, the drive |
| the port's sinks (`SubscriberSink`, `QueryableSink`, `LivelinessSink`, `MatchingSink`, `ReplyCallback`, `PlainCallback`) | 3,524 | 631 | an enum of every ABI's callback form, matched at each call, dropped at each refusal |
| the port's stores (`ext_listeners` 2,156, `cancellation` 689, `declare_request` 695, `held_key` 691) | 4,231 | 1,012 | facts L3 also holds, or a second step of an L3 operation |
| the doors' copies of what L3 holds (`keep_copy`, `keep_reply_copy`, `QueryMarshal`, `queryable_sink::marshal`, `get_callback`) | 7,203 | 0 | an owned copy of a query, a reply, a get's record |
| `get_door`, `fan_get`, `end_get` | 5,636 | 0 | the get's options read into a typed copy, its record placed in the door |

### 1.2 What is not the problem

- **Dispatch.** The package build reaches the engine as its own type
  (`crates/wz-capi-pico/src/session.rs` @ `pub(crate) type Engine = wz_capi_coop::CoopEngine<PicoLinks, SessionClockOf>;`),
  so no call goes through a table and the trait's methods are statically resolved. Deleting the trait alone
  removes zero bytes (`docs/design/one-session-core.md` 5.8, read on the twin and the client).
  "The port as a runtime layer" is therefore not the trait: it is the port's **vocabulary** (values a door
  builds and an engine reads back: `DeclareRequest`, `EntityOrder`, `WireKey`, `KeyHold`, `KeyView`,
  `Declared`, `GetAsk`, the sinks, `LetGo`), its **stores** (tables that hold a fact L3 holds too:
  `ext_listeners`, `held_slab`, `held_tick`, `lodge`, `decl_watch`, `face_record`, `face_rows`,
  `listeners`, `observation`, the cancellation fan's list), and its **second steps** (an operation of L3
  split across the boundary: the key step of a declaration, `OwnDeclaration::take` then `settle`).
- **Monomorphisation.** 889 B of the doors area (explain); one engine type per build.
- **The C layout.** A sample, a query and a reply handed to a C callback must be read through zenoh-pico's
  layout prefix (`SampleMarshal`, `crates/wz-capi-pico/src/pubsub.rs` @
  `"SampleMarshal.pico_payload must sit at offsetof(_z_sample_t, payload)"`). A view built on the stack at
  the call costs a few stores; it is the façade's one translation and it stays (section 4).

### 1.3 The cost model this design works from

Each crossing of a layer costs three things, which the readings above show separately: a value built in
the vocabulary of the next layer (stores and moves, `ptr::write` inlined); a drop of that value on every
path, success and refusal, when it owns anything (the drop glue and `Option` inlined into 354 door bodies);
and a reading back of that value into the next layer's own vocabulary (the engine's `SessionEngine` bodies).
zenoh-pico pays none of the three: `z_put` calls `_z_write(_Z_RC_IN_VAL(zs), keyexpr, payload_bytes, ...)`
with the door's own arguments (`vendor/zenoh-pico/src/api/api.c` @
`ret = _z_write(_Z_RC_IN_VAL(zs), keyexpr, payload_bytes, encoding, Z_SAMPLE_KIND_PUT, opt.congestion_control,`),
and `z_declare_subscriber` passes the closure's three words to `_z_declare_subscriber` (@
`return _z_declare_subscriber(&sub->_val, zs, keyexpr, closure.call, closure.drop, closure.context,`). The
structure therefore has to remove crossings, not shrink the values that cross.

### 1.4 The estimate, and what of it this lane owns

The report estimates S3 at -25 to -45 KB (api) and -8 to -15 KB (client). That figure includes the
cooperative engine's per-face ledgers (`Core::dues`, `next_face_on`, `face_link_at`, `next_peer`), which
are the face row of lane U1 (`one-session-core.md` 2, the face row's columns); they are an interlock of
this lane, not its step, and are not counted below. Bottom-up from section 1.1, D3's own prediction is
in section 7.4.

## 2. The call path today and after, per family

Notation: one line a body, or a step inside one; the layer in the right column. "Goes" names the step of
section 6 that removes the line.

### 2.1 Declaring an entity (`z_declare_subscriber`, `z_declare_queryable`, `z_liveliness_declare_token`, `z_liveliness_declare_subscriber`, their background forms)

Today:

```
z_declare_subscriber                                   L4 export (U2: a row of the declare family)
  door::declare (one body, row facts)                  L4
    door::declare_entity                               L4
      session::declaration_prologue                    L4: session handle, key loan, closed check
      (facts.order)(callback, options, engine, then)   L4 -> port: the closure adopted into a port sink
                                                       (SubscriberSink / QueryableSink / LivelinessSink)
                                                       inside an EntityOrder, a LetGo for a background door
      keyexpr::wire_key_of                             L4 -> port: the key described as a WireKey
      door::declare_by -> DeclareRequest               L4 -> port: the request value
      SessionEngine::declare_entity                    port
        declare_request::declare                       port, one body per engine type
          OwnDeclaration::take -> acquire_keyexpr      engine take 1: a KeyHold (L3 key row, counted)
          own.naming -> (WireKey, RetractionKey)       port: the key named again
          CoopEngine::declare_on                       engine take 2: lock, id, L3 row, announce
          own.settle -> handed_over / release          engine take 3: the hold given to the row
      Declared { EntityRow, KeyView }                  port -> L4
    EntityHandle::declared written into the place      L4
```

After:

```
z_declare_subscriber                                   L4 export, a row of the family table (U2)
  door::declare                                        L4: validate, handle -> session, key loan
    session.declare(&Declaration { kind, key, closure, origin, links })
                                                       L3, one hold of the session lock:
                                                       key row, id, entity row with the closure's
                                                       three words in it, announce through L2
    -> Result<EntityHandle, Refusal>                   plain data, no drop
  handle written into the owned block                  L4
```

zenoh-pico's: `z_declare_subscriber` -> `_z_declare_subscriber` -> `_z_register_subscription` under the
session mutex (`vendor/zenoh-pico/src/net/primitives.c` @
`_z_subscription_rc_t sp_s = _z_register_subscription(_Z_RC_IN_VAL(zn), _Z_SUBSCRIBER_KIND_SUBSCRIBER, &s);`).

What disappears, and what it did:

| line today | what it did | where it goes |
|---|---|---|
| the port sink built by `facts.order` | named the ABI's callback in a type every ABI shares | the row's callback column typed by the ABI's callback set (D3-3) |
| `EntityOrder`, `DeclareRequest` | carried kind and options across the boundary | L3's `Declaration`, plain data, built on the door's stack (D3-2) |
| `WireKey` from `wire_key_of` | named the key as a declaration and a rest | L3 reads the key loan's declaration itself (D3-2) |
| `OwnDeclaration::take` / `settle`, `KeyHold` | the key step as a separate take with a counted hold | inside L3's one declare, no hold crosses (D3-2) |
| `Declared { EntityRow, KeyView }` | the answer in the port's types | L3's `EntityHandle` and the key loan its row lends (D3-1) |
| `LetGo` and the session's let-go hold | a background row lets its session's close wait | the row's own latch; the close walks rows (D3-6) |

### 2.2 Undeclaring (`z_undeclare_*`, `z_*_drop` of an entity)

Today: retire family body (U2 R1) -> `EntityHandle`'s drop -> `SessionEngine::undeclare_entity(EntityRow)`
-> `CoopEngine::undeclare_row` (lock, L3 row out, retraction, latch wait). After: retire body ->
`session.undeclare(handle)`. The port layer here is one forwarding body; what goes is the `EntityRow`
round trip (`EntityRow::from_bits`, `DeclaredRow::from_bits`) and the per-kind arms of the port
(`undeclare_matching_listener`, `undeclare_write_filter` beside `undeclare_entity`), which become kinds of
the one row table (U1 K1, entity-machine E-steps already landed for most kinds).

### 2.3 Writing (`z_put`, `z_delete`, `z_publisher_put`, `z_publisher_delete`)

Today, a session write (`crates/wz-capi-pico/src/pubsub.rs` @ `unsafe fn session_write(`):

```
z_put                                                  L4 export
  session_write                                        L4: options read field by field into
                                                       PublishOptions and a PutHeld of moved parts
    take_moved_bytes                                   L4: the payload as a ByteBuf
    wire_key_of                                        L4 -> port: WireKey
    SessionEngine::publish_on_wire_all                 port
      CoopEngine::put_on_links(PutOn { PutNamed, PutBy })  engine: the put described again
        decide, lay, write per face                    L3 / L2
```

A publisher's write: `publisher_write` -> `WriteFilter::publish` -> `SessionEngine::publish_filtered` or
`put_plain_filtered` (`crates/wz-capi-pico/src/write_filter.rs` @ `engine.publish_filtered(self.id, payload, opts)`).

After:

```
z_put                                                  L4 export
  door::write (one body of the write family, U2 W1)    L4: options read where they lie into L3's
                                                       Put { key: KeyLoan, payload: &[u8], opts }
    session.put(&put)                                  L3: decide, lay, write per face (one hold)
```

The put stays out of any request value beyond L3's own `Put` view (the hot path is specialised, section 3.5).
What disappears: `WireKey` (the key loan is L3's `KeyexprRef` and a length, as `arch-l4-facade.md` F10
designed), `PutOn`/`PutNamed`/`PutBy` (the engine's second description of the same put), and the two
publisher arms of the port (`publish_filtered`, `put_plain_filtered`) which become one L3 put on the
filter's row.

### 2.4 Receiving (a sample handed to a C subscriber callback)

Today: L3 pins the subscriber rows (`crates/wz-capi-coop/src/engine/pinned.rs` @ `fn hand_row_by_row(`) ->
`SubscriberSink::call_ref` (match on the sink's form) -> `PlainCallback`'s marshal, a function pointer
loaded from the row -> `marshal_sample` (`pubsub.rs` @ `unsafe fn marshal_sample(`) builds the
`SampleMarshal` on the stack -> the C function. Two indirect calls.

After (`arch-l4-facade.md` 4.7, F7, carried as D3-3): the row's callback is the ABI's type
(`PicoCallbacks::Sample`, the C closure's three words); L3's delivery calls its `call` as a function item;
`marshal_sample` is a direct call the compiler may inline; the C function is the one indirect call, as in
zenoh-pico (`vendor/zenoh-pico/src/session/subscription.c` @ `sub_info->_callback(&sample, sub_info->_arg);`).
What disappears: the sink enum's match and the marshal's pointer in every row.

### 2.5 Asking (`z_get`, `z_querier_get`, `z_liveliness_get`) and the replies to it

Today (`crates/wz-capi-pico/src/get.rs`):

```
z_get                                                  L4 export
  get_door                                             L4: options read into a typed copy (4,128 B)
    fan_get                                            L4: a GetRecord placed in the door's slot,
                                                       the fan, the C closure, the reply gate
      get_callback(place) -> ReplyCallback             L4 -> port: the record wrapped as a port callback
      SessionEngine::get(GetAsk, Publish, ReplyCallback)  port
        CoopEngine::get_on -> ask_legs -> hold_leg     engine: the get's row begun in L3, legs, sends
  reply arrives: GetCall::hand -> ReplyCallback::call  engine -> port
    get_callback::call                                 L4: ReplyMarshal built, the gate applied
      clone_reply_marshal (when kept)                  L4: one copy, then a count of it
      the C function
  end: end_get                                         L4: the place given back
```

After:

```
z_get                                                  L4 export (G1 of U2)
  door::get                                            L4: options read where they lie into L3's Get
    session.get(&Get { key, params, opts, closure })   L3, one hold: the get row (its callback
                                                       column holds the closure's three words, its
                                                       fan entry U6-5's), legs, sends
  reply: L3 stage -> row.callback.call(&ReplyRef)      L3 -> the ABI's reply type (function item)
    marshal on the stack -> the C function             L4: the one translation
  end: the row's end drops the closure once            L3
```

What disappears: `GetRecord`/`GetPlace` in the door (the get's record is the L3 get row, P1), `GetAsk`,
`ReplyCallback` (the port's erased callback), `get_callback`'s second marshal, `keep_reply_copy`, the
reply gate (L3's row judges the reply's key, as U6-3 made it judge a query's reply), the door's options
copy (U2 G1).

A kept reply is counted by the door's object, which the C program owns, as a kept query is since U6-3:
a reply lent to a callback is copied once, into one place of the pool of replies whose parts lie in one
block of their own length (the body a kept sample is copied by), and every owned reply or owned error of
it after that is one count more of the same object, which the last owner's drop gives back
(`crates/wz-capi-pico/src/get.rs` @ `unsafe fn clone_reply_marshal(`). A count of a reply held by L3
was weighed and rejected: L3 holds no reply that is handed out unconsolidated (the callback is lent a
view of the frame), so it would need a table of counted rows of its own, which must outlive the session
(a C program reads a kept reply after its session is closed) and whose rows are of a fixed size, the
longest key and the largest reply, where the door's block is the reply's own length.

### 2.6 Answering (`z_queryable` callback, `z_query_reply`, `z_query_reply_err`, `z_query_reply_del`, `z_query_clone`)

Today: L3 hands a query to the queryable's sink -> `queryable_sink::marshal` builds a `QueryMarshal`
(`query.rs` @ `unsafe fn marshal(`) -> the C callback; a reply door -> `QueryMarshal::reply` ->
`flush_one` -> `&mut dyn ReplyOut` (the session core's `QueryResponder`) while the callback runs, or
`Deferred::reply` -> `SessionEngine::reply_held` -> `CoopHolder` for a kept query; `z_query_clone` ->
`keep_copy` (a count since U6-3, with the escaped parts copied into one block).

After (with U6-3b's query row): the C callback is handed a view of L3's query row; every reply door is one
body (landed: `a50fbd4108`) that calls `session.reply(query_row, &Reply { kind, key, payload, meta })`;
a clone is a count of the row; the Final leaves with the row's last release (U6-3b). What disappears:
`QueryMarshal`'s own copy of the key and parameters, the `&mut dyn ReplyOut` object, `Deferred`,
`reply_held`/`release_held` and the port's `QueryHolder` trait (the held query is L3's row).

### 2.7 Keys (`z_declare_keyexpr`, `z_undeclare_keyexpr`, loans of an entity's key)

Today: `z_declare_keyexpr` -> `acquire_keyexpr` -> a `KeyHold` (`wz_capi_port::held_key`) kept in the
door's `DeclaredKeyexpr` (`kept_with` 864 B) -> `KeyHolds::retain_keyexpr/release_keyexpr` on clone and
drop. After: `session.declare_key(text) -> KeyHandle` (L3 key row, counted in L3); the door's owned block
holds the handle; clone and drop call `session.key_retain/key_release`. What disappears: `KeyHold` with
its drop, the `KeyHolds` trait, `HeldKey`, `SessionKeys`.

### 2.8 Matching listeners, write filters, declaration watches, connectivity listeners, tickers

Each is an L3 row kind reached today through a port method of its own and, for some, a port store:
`ext_listeners::ExtListenerRows` (2,156 B, the advanced subscriber's sample-miss listeners),
`decl_watch`, `listeners`, `face_record`/`face_rows` (the connectivity plane's rows), `held_tick` (a
ticker's record). After: each is a kind of the one entity row table (U1 K1), declared and undeclared by
2.1 and 2.2's bodies; the store goes.

### 2.9 Opening, closing, info, scouting

`z_open` -> `open_request` (1,627 B) -> the engine's open over a region plan (U1 R1, landed in part) ->
the session place. `z_close` -> `SessionDrive::close`. `zp_*` -> `SessionDrive`. After: `z_open` ->
`Session::open(&plan, config)`; `z_close` -> `session.close()`; `zp_*` -> the session's drive. These
cross the port once per call already; what goes is `SessionDrive` as a trait of the engine and the
`EngineHolder` indirection (`downgrade`/`upgrade`/`hold_at`) where the session handle is the place. The
open's request and region assembly are U1 R1 and U2 S1/S2, interlocks.

### 2.10 Process objects (bytes, encodings, configs, hellos, strings)

No session is crossed; nothing of D3 applies. Their excess is `doors/payload` and the language row, the
lane of S11 of the report.

### 2.11 Advanced (`ze_*`)

The advanced plane is hosted over the port (`EngineSubscriber<E: EngineHolder = Arc<dyn SessionEngine>>`;
contract row C20). It moves onto L3 kinds with U4 (`advanced-group-kinds.md`); until then it keeps the
contract trait as a generic bound (section 4.2) and is the reason the trait survives in a build with
`advanced`. Its bytes are U4's.

## 3. The structure, and where it comes from

### 3.1 One core, one façade, no third layer between

The façade pattern (Gamma, Helm, Johnson, Vlissides, *Design Patterns*, 1994, "Facade") gives a subsystem
one simplified interface and keeps the subsystem unaware of it. Its condition is that the façade adds no
state of its own: P7 says the same. Today there are three layers between the C function and the state
(the door, the port, the engine's reading of the port), and the middle one holds state (its stores). The
target has the façade and the core, and the core's API is the interface.

### 3.2 Ports and adapters, bound at build time

The hexagonal architecture (Cockburn, "Hexagonal architecture", 2005) separates the application's port (the
interface it offers) from the adapters that drive it. wz's port was written as that seam, so that a pico ABI,
a zenoh-c ABI and a Rust API could drive either engine. A seam with one adapter per build is paid for only
when it is dynamic; the zero-overhead principle (Stroustrup, *The Design and Evolution of C++*, 1994: what
you do not use you do not pay for, and what you use you could not hand-code better) requires the binding to
be resolved at build time **and** the values crossing to be the core's own. P5 already states the first; this
design adds the second: **the contract is a trait over the core's types, never a vocabulary of its own.**

### 3.3 Data-oriented boundaries: plain data and handles

What crosses the boundary is plain data: requests are borrowed views (`&str`, `&[u8]`, `Copy` option
words), answers are handles and a one-byte refusal. A handle is a generation-checked index
(the "generational index" of the entity-component literature; Weissflog, "Handles are the better pointers",
2018; Fabian, *Data-Oriented Design*, 2018, ch. "Existential processing"), never an owner, so no value
that crosses has a destructor and no path pays a drop. Ownership moves in one direction only, into a row
(the closure's three words), and leaves only by the row's end. This is the textbook form of P1 (one fact, one
owner) and P3 (region memory): a crossing can neither copy nor keep.

### 3.4 Validate once at the boundary ("parse, don't validate")

The door turns raw C arguments into typed views exactly once (null checks, the moved block's state, the
handle's generation, the key's canon form) and hands L3 types that cannot be wrong (King, "Parse, don't
validate", 2019; the same idea as the "trusted kernel / untrusted shell" split of capability systems).
L3 never re-checks what a type states; a door never re-describes what L3 will judge (the key's coverage of a
reply, ruled 12-01, is L3's).

### 3.5 Interpreter for the cold doors, specialised code for the hot paths

The doors are a family of near-identical functions. A table-driven body ("doors as data", U2) is an
interpreter of a door row; a per-door function is that interpreter specialised to its row (partial
evaluation; Futamura, 1971; Jones, Gomard, Sestoft, *Partial Evaluation and Automatic Program Generation*,
1993). The rule this design takes, measured in U2's ownership family: **interpret where a door runs per
object (declare, undeclare, clone, drop), specialise where it runs per message (put, receive, reply)**, so
the per-message path has no table lookup and the per-object path has one body.

### 3.6 Static polymorphism for callbacks, type erasure only at the program's edge

A callback is erased once, at the edge the program supplies it (a C function pointer and context); inside the
library its type is the ABI's, fixed per build (P5; "thin generics": a non-generic core with a typed
wrapper, the form of `Vec`'s `RawVec`). The port's sink enums erase it twice (an enum over every ABI's form,
then a function pointer for the marshal). D3-3 removes the inner erasure.

### 3.7 One critical section per operation; reserve then commit

A door takes the session lock once (the monitor of Hoare, 1974: an operation is one entry). Where a call
needs both an ABI place and an L3 row, it reserves the row and publishes its name in the same hold, and
releases an unused reservation by an owned guard (two-phase commit in its single-site form, as U6-5 built for
a get: reserve, publish, issue). The lock order stays the one `docs/c-abi-architecture.md` 8.4 states;
the cancellation token's lock is a leaf under it (landed with U6-5).

### 3.8 Errors as values, one table

`Refusal` is one byte (`#[repr(u8)]`, no payload), the door maps it through its preset's one table (P10).
A refusal carries no owned value back: the closure a refused declaration was handed is dropped once by L3,
as zenoh-pico's `_z_subscription_clear(&s)` drops it on a failed register
(`vendor/zenoh-pico/src/net/primitives.c` @ `_z_subscription_clear(&s);`, the failed register
in `_z_register_subscriber`).

## 4. The layers after D3

### 4.1 The picture

```
C program
  │ z_* / zp_* / ze_* / zext_*
  ▼
L4  wz-capi-pico     validate once, handle -> row, ONE call of the session, one table of codes;
                     owns only the process pools of pre-session objects (Q1) and the stack views
                     a C callback reads (SampleMarshal, the query's and the reply's)
  │ inherent calls on Session<A> (A: the ABI's callback set), plain data both ways
  ▼
L3  wz-session-core  rows: keys, entities of every kind, gets, queries, replies; one lock;
                     the callback column typed by A
  ▼
L2, L1, L0           unchanged by D3 (U1, U3, codec, driver lanes)
```

`wz-capi-port` after D3 holds no runtime code in the pico package image:

### 4.2 What each module of the port becomes

| module today (`crates/wz-capi-port/src`) | what it is | after D3 |
|---|---|---|
| `engine.rs`: `SessionEngine`, `KeyHolds`, `Tickers`, `EngineHolder` | the engine re-described as traits | one engine trait `SessionApi` and the two narrow seams its handles bind, `KeyHolds` (a key's hold gives itself back through it; its test double `CountedHolds` is a second real use) and `Tickers` (a ticker's handle holds it as an object), which stay `SessionApi`'s supertraits; `SessionEngine` goes (D3-8a). `SessionApi` sits in a contract crate, its methods named as L3's inherent methods, its associated types L3's types; implemented by the cooperative session (each method `#[inline(always)]` forwarding to the inherent one) and by the tokio engine until P5; the doors are generic over it, instantiated once (P5). Compiles to nothing in the pico package image. |
| `drive.rs`: `SessionDrive` | the drive as a trait | the cooperative engine's drive as inherent methods (D3-8g1); the trait goes when `wz-capi-core`, whose `SessionState` is its other implementor, is deleted (T7 of `tokio-engine-exit.md`, D3-8g2) |
| `lib.rs` vocabulary: `WireKey`, `KeyHold`, `KeyView`, `BytesView`, `Declared`, `EntityRow`, `OwnKey`, `KeyAnchor`, `LinkKey`, `FilteredPut`, `FanoutError` | values that cross | L3's own types (`KeyexprRef`, `EntityHandle`, `Refusal`); gone from the crate |
| `lib.rs` sinks: `SubscriberSink`, `LivelinessSink`, `MatchingSink`, `PlainCallback`, `SampleMarshal` type, `LetGo`, `Tick`, `RawTick` | callbacks erased in a shared form | L3's `AbiCallbacks` trait (one associated type per kind); the shared forms are the Rust ABIs' and the tokio engine's set |
| `declare_request.rs` | the key step and the request | L3's one declare (D3-2) |
| `query.rs`: `QueryHolder`, `QueryableSink`, `ReplyCallback`, `HeldQueryId` | the query and the get across the seam | L3's query row and get row (U6-3b, D3-4, D3-5) |
| `held_key.rs`, `held_slab.rs`, `held_tick.rs` | second holders of a key, a query, a ticker | L3 rows; gone |
| `ext_listeners`, `decl_watch`, `listeners`, `face_record`, `face_rows`, `observation` | stores of rows L3 owns | L3 row kinds (D3-6) |
| `column.rs` | the advanced subscriber's machine walked under the session's lock | U4 (advanced on L3 kinds) |
| `cancellation.rs` | the token, its list of get names (U6-5) | stays: the token is a process object of the ABI whose meaning is a count (`_Z_OWNED_TYPE_RC` in zenoh-pico); it moves to L4's objects |
| `lodge.rs`, `abi_places.rs` | counted places of the doors' objects in the session's memory | L4's places (the object pools Q1); the counted form only where the ABI's meaning is a count |
| `refusal.rs` | the refusal | L3's `Refusal`, `#[repr(u8)]` |
| `os.rs`, `sync.rs`, `time_base.rs`, `tls_material.rs`, `runtime_limits.rs`, `image_stand_in.rs` | the platform (locks, threads, time, the image's limits) | L0 (`wz-runtime-coop` or a platform crate of its own); not a port, no bytes move |
| `group.rs`, `peers.rs`, `scout_ask.rs`, `deliveries.rs` | engine facts read by doors | L3 views read by the session's inherent methods |

The contract crate is what `docs/c-abi-architecture.md` section 3 calls "the trait remains only where a
second engine is genuinely selected at build time, and then as a generic parameter instantiated once". It
leaves the pico crate graph with phase P5 of `docs/c-abi-engine-and-memory.md` (D3-9).

### 4.3 Zero overhead: the generality D3 keeps, and where the pico preset cuts it

The rule (Stroustrup's zero-overhead principle, 3.2, made a criterion by the coordinator on 12-02): a
generality that a preset does not use leaves no byte in that preset's image, and the absence is read off
the image (criterion 9), not promised. D3 keeps two generalities (G1, G2), places one contract once (G3),
chooses one detection by the build's threading arm (G4), and removes the rest outright. Each kept
one is paid for at compile time (a type parameter instantiated once, or a `cfg`), never at run time in
the zenoh-pico preset's image. The one run-time erasure left is the C function pointer of a closure, which
is the ABI's own and which zenoh-pico has too (3.6).

| | generality | who uses it | kept as | cut from the zenoh-pico preset by | absence in both pico cases | presence (the control) |
|---|---|---|---|---|---|---|
| G1 | a second engine behind the doors | the tokio C libraries until P5 | `SessionApi`, a type parameter of the doors instantiated once, each method `#[inline(always)]` forwarding to L3's inherent one (4.2) | `cfg(feature = "engine-tokio")`, refused beside `os-host` / `os-zephyr` by `src/lib.rs`; P5 deletes it (D3-9) | `TOKIO_ENGINE` (held today); new `as [a-z_:]*SessionApi>::`: an out-of-line forwarder is a body the trait costs, and none may exist; new `as wz_capi_port::`: no port trait has a body in the image (D3-8) | `capic-client` requires `TOKIO_ENGINE` today; a case that links a port trait body is the second pattern's control until P5 (D3-0 reads which); after D3-8 and P5 none, and the patterns move to `REMOVED` |
| G2 | callbacks of one shape shared by several ABIs (the erased sinks) | the Rust ABI, the zenoh-c ABI, the tokio engine | L3's `AbiCallbacks`: `Session<A>`'s callback column is `A`'s types; the erased set is one `A` | the type parameter: the pico library instantiates `Session<PicoCallbacks>` alone (D3-3) | new `wz_capi_port::(query::)?(SubscriberSink\|QueryableSink\|LivelinessSink\|MatchingSink\|ReplyCallback\|PlainCallback)\b`, path-qualified because `wz-session-core` and `wz-capi-core` hold namesakes; if D3-3 moves the shared set to another crate the pattern follows it in that commit | a case of the Rust or zenoh-c ABI that D3-0 reads a body of the pattern in; else a `CONTROL_PENDING` row saying why |
| G3 | where the join of an undeclaration lives (K1, every build's contract) | every preset | L3's one join (D1.6) | not cut: the join is zenoh-pico's; what goes is the door's second copy of it | the door's own wait (`wz_capi_pico::ffi` `wait_none`, `wait_at_most`) leaves the source in every build and goes to `REMOVED` in D3-10, path-qualified | none (removed) |
| G4 | the mark of a thread inside one of the program's callbacks (the questions with no session: the exported `zext_interface_run_in_callback`, the supervision hook's replacement, the advanced plane's miss callbacks, the door's wait until this step) | a build with `supervision`: since 2026-12-21 the hook's replacement is the one asker left of the four (`rx-per-message.md` RX-5'a), and every other build marks none, as zenoh-pico; since 2026-12-31 the replacement asks nothing of the thread and no build marks one | `InCallback::run` around each call of the program, with no room (D1.6b, `0cab4c23a0`): a thread-local where `std` is linked, `wz_platform::os::ThreadSet` (the owner's word and links in the threads' own frames) without `std` and with threads, one count in the single-threaded arm; an undeclaration's own call is the engine's `Deliveries`' answer, not this mark | `multi-thread` chooses the form; `zext_callbacks_refused` by the `zext` interface door's features, answering 0 in every build | `wz_capi_pico::ffi::callback_table::` in every case (D1.6b took it out); `zext_callbacks_refused` in `pico-api-coop-nostd`, which builds no `zext` door | the frame-linked set: `pico-api-coop-nostd` (multi-threaded, `THREADED` required); the export: a case with a `zext` door (`host-peer-ext`'s) |

What D3 removes rather than keeps (the port's second holders and second steps, section 2's tables) is no
generality any preset uses, so it has no switch: each name goes into the gate's `REMOVED` table in the
commit that takes it out of the source, with the source definition that may not return (`removed_defined`),
forbidden for good in every case that builds the cooperative engine. The names, by step: D3-1 none (its values were plain data already); D3-2
`wz_capi_port::declare_request::OwnDeclaration` and `wz_capi_port::KeyHold`; D3-4 `QueryHolder`,
`reply_held` and `wz_capi_pico::query::Deferred`; D3-5 `wz_capi_pico::get::GetPlace` and
`keep_reply_copy`; D3-6 `wz_capi_port::held_key::HeldKey`, `HeldSlab`, `HeldTick` and the port's stores by
module path. Three of these names have namesakes elsewhere (`OwnDeclaration` in `session_tables.rs`,
`HeldKey` in `wire_key.rs`, `Deferred` in three crates), so their symbol patterns are path-qualified, and
their source definitions cannot be held by name: `Removed.definition` is read over every crate's source
(`removed_defined`), so D3-0 gives a `REMOVED` row an optional file path the definition is read in. Each
pattern is written against the step's own symbol table, since a name the compiler never emitted as a body
forbids nothing; that is what the byte check below is for.

The port's stores that hold planes zenoh-pico has not (the advanced subscriber's miss listeners, the
declaration watch, connectivity rows) become L3 row kinds under the same capability features they have
today (`advanced`, `remote-declaration-watch` / `declarations-synced-event`, `connectivity`). D3-6 gives
each row kind a witness pattern, put in `forbid` of every case whose features leave the capability out
(`pico-client-coop-nostd` already forbids `ADVANCED` and `CONNECTIVITY`) and in `require` of one that has it.

**A symbol check cannot see an inlined body.** Under fat LTO most of what D3 removes was never a body of
its own: it was inlined into a door. So the absence is also read by bytes. The size ledger attributes each
byte of the image to the source file its line table names (`size_ledger_gate.py`, `wz_source_owners`), inlined code included, and that is the check: in both pico
cases, the bytes whose line-table source is under `crates/wz-capi-port/src/` read 0, except
`cancellation.rs` until it moves to L4. The witnesses above say which names may not come back; the byte
check says that nothing of the crate came back under another name.

**Unreached bytes.** The analysis agent's addendum gives the doors area's unreached bytes in the zenoh-pico
preset image (bytes of the area that no zenoh-pico API test or example reaches): **[to be filled from the
addendum; this note does not estimate it]**. D3 is expected to remove part of them (the port's stores and
second holders for planes the preset does not drive) and to leave the rest to U4 and the payload families;
the reading is taken again at D3-0 and at D3-8 by the addendum's method, on the same image, and reported
beside criterion 9 (7.3).

## 5. Contracts this design touches, and the switch that keeps each stronger one

The rule applied (coordinator, 12-02): a preset's contract is exactly zenoh-pico's; a stronger guarantee is a
switch, off in the zenoh-pico preset, on where a wz profile states it. Rows are numbered K1 to K7 here and
are proposed as rows of `docs/c-abi-migration/contract-switches.md` where they are new.

| | contract | zenoh-pico's | wz today | after D3 | switch |
|---|---|---|---|---|---|
| K1 | **an undeclaration returns after the last running call of its callback returned and its drop ran** (P11) | yes: the undeclaration waits on the entity's callback-drop group until no notifier is alive (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t wait_ret = _z_sync_group_check(&sub->_callback_drop_sync_group)`; `src/collections/sync_group.c` @ `while (!state->is_closed && !__unsafe_z_sync_group_has_no_alive_notifiers(sync_group)) {`), and the notifier is dropped by `_z_subscription_clear` right after the closure's dropper (`src/session/subscription.c` @ `_z_sync_group_notifier_drop(&sub->_subscriber_callback_drop_notifier);`), at the last count, which a delivery in flight holds. An undeclaration from inside the entity's own callback therefore waits for itself (the multi-threaded arm) or is refused with `_Z_ERR_GENERIC` (the single-threaded arm) | waits (L3's latch, `arch-l3-rows.md` D6), except for the calling thread's own call (K5) | the latch is L3's (D1's `JoinWait`); the door holds no part of it | **none: every build** (ruling of 12-02, 11.2). The draft of this note read zenoh-pico as not waiting; at the pin it waits, so the join is zenoh-pico's own contract and no switch: the proposed `undeclare-joins-calls` is withdrawn, and D1.6 makes the one join as cheap as zenoh-pico's (a count of calls in flight on the row's pin, not a wait table) |
| K2 | a stale handle is refused | the session's weak upgrade only (`Z_FEATURE_SESSION_CHECK`) | generation-checked (C30) | unchanged; the door checks the generation once (3.4) | C30, already the owner's row |
| K3 | a refused declaration drops the closure once | yes (`_z_subscription_clear` on each error arm) | yes, by the port's sink drop | yes, by L3, once | none: equal |
| K4 | a callback may call the session, from any thread | yes in the threaded build (callbacks called outside the mutex) | yes | yes | none: equal |
| K5 | the library knows which threads run a callback (`ffi::callback_table` until D1.6b, 668 B `enter` in the twin; since D1.6b a mark with no room, `InCallback::run`) and offers `zext_interface_run_in_callback` | no such registry | compiled into every build with callbacks | the self case (an undeclaration from inside the entity's own callback returns, its row ended by that call's end) kept in every build; what the build chooses is how the calling thread's own call is known: for an undeclaration, the engine's `Deliveries` (the owner's word and frame links with threads, one byte without); for the questions with no session, the door's mark (G4), never a table of fixed room; `zext_callbacks_refused` exported only where the `zext` interface door is built | **none: every build** (ruling of 12-02, 11.2): zenoh-pico's self-undeclare deadlocks (threads) or errs (one thread), a defect and not a contract, as `contract-switches.md` C68 rules of a hazard; the proposed `callback-thread-registry` is withdrawn. The detection form follows `multi-thread` (zenoh-pico's `Z_FEATURE_MULTI_THREAD`), and each form's size is an acceptance row of the step that builds it |
| K6 | the advanced plane is one neutral host over both engines (C20) | the plane calls the library's own doors | yes, over the port | unchanged until U4 | C20, the owner's row |
| K7 | the pico ABI runs on the tokio engine (`engine-tokio`) | n/a | yes, through the trait | through the contract trait until P5 | P5 deletes it; no switch |

Equal contracts D3 must keep and its tests hold: the result code of every refusal (P10's one table), the
drop of every moved argument on every path, `Z_ERR_SESSION_CLOSED` before anything is read on a closed
session, a kept query's Final after its last clone (U6-3b), a cancelled get's end (U6-5).

## 6. Migration: each step lands alone

Each step keeps every test green, is measured by section 7's criteria on the two cases, and names the
line whose undoing turns a test red. Order follows dependencies; steps in one row are independent.

| step | change | depends on | prediction (api / client, estimate) |
|---|---|---|---|
| **D3-0** | Baselines under the 12-02 ruler: both cases' stripped ALLOC bytes against zenoh-pico at its best build, per area and job; callgrind receive, open, fragment; the doors' cells of criterion 5 (`scripts/pico-compare.sh opprofile put declare-sub`, already in the tree); stack bound; MCU footprint; static RAM; the coordinator takes every reading (section 11); the capability-cost gate made able to hold a `REMOVED` name by its file (4.3), with its selftest; the amendments of section 8 that do not wait on 11.2 | the ruler's reference build (owner's step 7 of 12-02) | 0 |
| **D3-1** | Plain data at the seam, held when the port is compiled: what a declaration answers (`Declared<EntityRow>`, `Refusal`) needs no drop, and `Refusal` is one byte. Read at D3-1 against the tree: all of it holds already (`Declared`, `EntityRow`, `KeyView` and `Refusal` are `Copy`; `Refusal`'s statement packs into its byte), and the api image's one drop glue of a port value is `EntityOrder`'s (284 B, `nm-api-w2`), the request carrying the sinks, whose drop is K3's refusal path; it moves with the sinks in D3-3. So D3-1 adds the assertions alone | none | 0 / 0 (the design's -3 to -8 / -1 to -2 rested on drop glue the image does not have) |
| **D3-2** | One declare, one take: `declare_request`'s key step moves into L3's `declare` (`OwnDeclaration`, `settle`, `KeyHold` gone from the path); `EntityOrder` and `DeclareRequest` become L3's `Declaration`. Measured in the cooperative engine and not dominating (6.1): the coordinator's ruling of 12-02 lands no code for it, and its one declare becomes the insert of the entity relation D2 designs for `session_tables` (`docs/design/entity-relation.md`), whose acceptance carries it | D3-1; U1 K1 (one entity row table); the entity relation's insert | -2 to -4 KB / -1 to -2 KB predicted; measured +2,032 B / +976 B in the one form read on both (6.1) |
| **D3-3** | Callbacks typed by the ABI (F7a, F7b of `arch-l4-facade.md` 4.7): `AbiCallbacks` in L3, `PicoCallbacks` in L4, the port's sinks only in the shared set | D3-1 | -1 to -3 KB / -0.3 to -0.8 KB; receive Ir -2 to -8 a subscriber |
| **D3-4** | The answered query by view: the queryable callback reads L3's query row; replies `session.reply(row, ..)`; `Deferred`, `reply_held`, `QueryHolder`, `&mut dyn ReplyOut` gone | U6-3b (query row) | -3 to -5 KB / 0 |
| **D3-5** | The get by one call: the get's record is L3's get row (closure column, fan entry); `GetPlace`, `ReplyCallback`, `keep_reply_copy`, the door's reply gate gone; a kept reply a count | U2 G1, U6-2 (one reply stage) | -4 to -7 KB / 0 |
| **D3-6** | The port's stores into L3 rows, in the row layout D5 owns: `ext_listeners`, `decl_watch`, `listeners`, `face_record`/`face_rows`, `observation`, `held_tick`, `held_key`, `held_slab`; D5 is told which stores move, in one message, before the step | U1 K1, D3-2, D5.2 | -3 to -6 KB / -0.5 to -1.5 KB |
| **D3-7** | The platform out of the port: `os`, `sync`, `tls_material` to L0 (`wz-platform`), `time_base` to `wz-node-time`, `runtime_limits` to L3's `process_limits` (11.3) | none | 0 (structure) |
| **D3-8** | The doors over `SessionApi`: the contract crate holds the one trait, the doors are generic over it, the pico library instantiates it with the cooperative session; `impl SessionEngine/KeyHolds/Tickers/SessionDrive for CoopEngine` go | D3-2 to D3-6 | -3 to -8 KB / -1 to -3 KB (the read-back halves of the 17 / 11 engine bodies) |
| **D3-9** | With P5: the tokio engine path of the C libraries deleted; the contract trait leaves the pico crate graph | P5's preconditions | 0 in the image; the tokio legs leave the tests |
| **D3-10** | The door's wait goes (to `REMOVED`): the join is L3's one path (D1.6); the self case's detection is the engine's `Deliveries`, and the door's mark of a thread in a callback has no room since D1.6b (G4); `zext_callbacks_refused` behind the `zext` door's features, answering 0 | D1.6 | the client: the table went with D1.6b, the wait to measure; the api twin: to measure |

The doc amendments of section 8 land with D3-0, before code. Each step's absence patterns (4.3) land in
the step's own commit, so criterion 9 judges the step by the claim it makes.

### 6.1 D3-2 in the cooperative engine: not dominating

The one declare was built in the cooperative engine and measured against its parent (`befa8222dd`) by
local builds of the gate's form (profile `capi-nostd`, its configuration files, fat LTO, line tables),
whose parent reproduces the D3-0 readings' symbol table exactly (`declare_row` 6,124 B client, 11,690 B
api). The port's step leaves the image in every form (`OwnDeclaration::take` -339, `settle` -72,
`has_router_peer` -196, `declare_filtered` -481 client and -722 api), and the step itself grows more
than that. The figures are the growth of `.text`, except the D3-2a row, which is the readings' total of
the size ledger:

| form | client | api |
|---|---|---|
| D3-2a: the key step and the row under one lock, the order renamed after the step | +1,210 (readings) | +1,668 (readings) |
| D3-2a+b: the filter too, its body `row_in` under the caller's lock by reference | +1,872 | not read |
| one body for every kind and the filter, the key named by `Core::named` out of line | +1,888 | not read |
| one body, a kind of no row refused before the lock | +1,568 | not read |
| one body, the key read as plain `KeyNames`, no `WireKey` under the lock | +928 | not read |
| the same, the filter's entity id taken in its own arm | +1,088 | not read |
| the same, the key's form made before the filter's id | +976 | +2,032 |

Where it goes, by each instruction's outermost inlined frame in the closure under the lock: the bytes
that grew sit at the closure's call line (client, the +928 form: 1,742 B against the parent's 732 B), the spills and
re-packs of the step's values (the key's names, its anchor, the step) and of the filter's branches
across L3's `declare_entity_on`, which is inlined into the same frame (4.1 to 4.4 KB of it). Each
rearrangement moves the total by about 100 B; none removes the 1 to 2 KB. The step pays for itself only
where the hold and the row are one table operation, which is the entity relation's insert: the
relation declares and holds the entity's own-prefix declaration as it admits the row, hands back a
declaration it made new for the engine to announce before the row, and undoes it on a link refusal.
Then `KeyStep`, `Core::take_keyexpr`'s second caller and the key's naming leave the engine. The
measured forms are kept on the branches `d3-2-two-locks` (`04d4917903`) and `d3-2-one-body`
(`ec145765ae`); neither lands.

### 6.2 D3-4: one answering model for every engine

Ruled 2026-12-03 (11.4's question): D3-4 lands now, in every engine and every ABI, and the in-callback
reply reads the thread's innermost answer record, so a query's row stays sixteen bytes. The query half of
`edge-doors-scouting-links-advanced.md` DR2 is carried here.

**The structure after the step.**

- A queryable's callback is called with the query's view and the plain name of its row,
  `QueryRow { generation, rid }` (`Copy`, no drop): `QueryableSink::call(&self, query, row)` in every
  form (raw, C, shared). No responder object and no holder object is lent to a callback.
- What a queryable answers is plain data of L3's: `query_sink::AnswerParts` (a sample: key, payload,
  `ReplyMeta`) or `ErrParts` (an Err: encoding, schema, payload), which `ReplyOut::send` and
  `ReplyOut::send_err` write, one body per kind. `query_sink::QueryAnswer` is the enum of the two, for a
  door that holds an answer before it writes it (the pico door's deferred replies, `reply_query`), and
  `QueryAnswer::write_to(&mut dyn ReplyOut)` hands it to the method of its kind. The responder's
  identity and the timestamp stack are written on the lent `ReplyOut` (`with_responder`,
  `with_ts_stack`) inside the write closure, by the door's own writer (the pico door's
  `name_the_responder`, the Rust API's `write_answer`), so an answer carries no copy of them.
- Four operations of the engine name the row. The primitive is
  `answer_query(row, query_key, write: &mut dyn FnMut(&mut dyn ReplyOut))`: the engine lends the
  responder of the row's query to `write` (the dispatch's while the row's callback runs, the kept
  query's after a keep), so a Rust handler that writes through `ReplyOut` keeps every arm of it.
  `reply_query(row, query_key, &QueryAnswer)` is provided over it (`QueryAnswer::write_to`) and no
  engine overrides it. `keep_query(row) -> Result<Option<QueryRow>, Refusal>` (the row a kept query is
  answered and released by, which the cooperative engine answers with `row` itself and an engine that
  keeps a value of its own names; `None` for a row whose callback is not running on the calling
  thread) and `release_query(row)`. A reply inside the callback and one after a keep are the same call;
  a reply on a row neither answered nor kept is `ReplyError::NoQuery`.
- The cooperative engine knows the query a thread's callback answers from `query::answering::HEADS`.
  The record in the frame of `run_queryable` grows from (engine, generation, rid) to also hold the
  query's reply key acceptance, its QoS, its key's facts and the turn's `raised` flag (a `Cell`); a
  reply whose row is the thread's innermost answer is built from the record and raises the link's hold
  of replies at most once a turn, so the replies and the Final still leave in one send. A reply on a kept
  row is built from the kept answer, as today. A reply on a row neither answered nor kept is refused.
- The tokio engines (the registry of faces, the router node) answer through the port's
  `answering` module (`std`): the record of a call lies in the frame of the dispatch that makes it
  (`answering::answering`) and lends the dispatch's responder and the engine's keep of the query for
  the call; the thread's innermost record is found through a thread-local head, put back as the call
  returns or unwinds. A call's row has the bit no kept row has (`CALL_ROWS`, bit 63) and the thread's
  count of its calls, so a row held past its call names neither a later call nor a keep. An engine is
  named to a record by where its slab of kept queries lies. A kept query lies in the engine's
  `HeldSlab`, keyed by `QueryRow`, whose turn is held to 31 bits so a kept row never has the call bit.
- The pico door's query is a view and a row: the marshal is lent the call (the row and the session
  the queryable's row keeps weakly) for the callback, and each reply door writes its answer by
  the row, upgrading the session once per reply as `z_query_reply` does
  (`vendor/zenoh-pico/src/api/api.c` @ `_z_session_weak_upgrade_if_open`); a copy kept past the
  callback holds the kept row and the session weakly, counted by its clones as zenoh-pico counts
  `_z_query_rc_t` (`vendor/zenoh-pico/src/net/query.c` @ `void _z_query_clear(_z_query_t *q) {`).
  The zenoh-c door gathers a callback's replies as before and writes them by the call's row once the
  callback returns, while the call is still the engine's, so they leave before the Final; both doors
  and the Rust API write every reply through `ReplyOut::send` or `ReplyOut::send_err`.

**HEADS in every form (the Miri unit `answer-heads` covers it).** `Heads<CALLBACK_THREADS>` is a static
table under `wz_platform::sync::Lock`: the host's lock with `std` or `os-sys`, the critical section an
image links without them. A thread is told by `wz_platform::os::current()`: the system's thread number
on a host, the kernel's handle (`wz_os_thread_current`) in an image. In the one-thread and cooperative
forms one thread delivers, so one row is ever taken; with `threads`, at most `CALLBACK_THREADS` at once,
a thread past them answering with no record (a keep and a reply by row are then refused, as today a keep
is). No heap, no thread-local. A row holds the address of the innermost record, which lies in the frame
of the call answering it; the step widens the record (its fields above), not the table, and reads it
by reference inside a closure (`Heads::with_innermost`) rather than by copy, so the `raised` flag is
written through it. Each commit that changes `answering.rs` is named to the coordinator, who runs Miri.

**Commits, in order, each green alone.**

1. L3 and the cooperative engine: `QueryAnswer` and its writer; `QueryRow` and the three operations on
   the port's `SessionEngine` beside the old ones, implemented by the cooperative engine over the widened
   HEADS record; the old in-callback responder built from the same record.
2. The callback form changed for every engine and ABI in one commit, as the pico door cannot answer
   by row before its callback is handed one: `QueryableSink::call(query, row)`; the pico door (its
   responder cell goes, its `Deferred` holds the kept row, the three reply doors answer by row, the
   clone and the drop of a kept query call `keep_query` and `release_query`), the tokio engines'
   answering records, the zenoh-c ABI, the Rust API, the advanced and admin planes, the tests.
3. Deleted: `QueryHolder`, `HeldQueryId`, `reply_held`, `release_held`, `CoopHolder`, the
   responder argument of every queryable callback; the names go to the capability-cost gate's `REMOVED`
   table in that commit.

**Acceptance.** Section 7.1 on both pico cases, read on commit 2 (the pico image's change) and on
commit 3. Equal contracts kept, each with a test: a reply keyed outside the query answers
`Z_ERR_KEYEXPR_NOT_MATCH`; a reply on a kept query of a closed session answers `Z_ERR_SESSION_CLOSED`
before anything is read; a reply on a loaned query after its callback returned is refused
(`Z_ERR_GENERIC`); a cloned query's Final leaves once, after the last clone; a query refused for want
of a row calls no queryable. New tests, each with the line whose undoing turns it red:

| test | crate | red when |
|---|---|---|
| `one_body_writes_each_kind_of_answer` | wz-session-core | an Err is written with its packed encoding word, or a Del with an attachment, or the responder's identity is not set |
| `a_reply_in_the_callback_and_one_after_a_keep_are_one_call` | wz-capi-coop | `reply_query` reads the kept row alone (the in-callback reply is lost) or the record alone (the kept reply is lost) |
| `a_reply_on_a_row_no_callback_answers_and_none_keeps_is_refused` | wz-capi-coop | a reply on a released row is sent |
| `a_keep_outside_its_callback_is_refused` | wz-capi-coop | `keep_query` takes a hold for a row that is not the thread's innermost answer |
| `an_answers_replies_are_held_to_leave_with_its_final` | wz-capi-coop | each reply raises the hold (the `raised` flag not written through the record) |
| `the_innermost_record_is_read_in_place_and_written_through` | wz-capi-coop (`answering.rs`, Miri) | `with_innermost` hands a copy, or the head is put back before the frame ends |
| `a_reply_by_a_calls_row_is_written_into_its_responder_and_no_other` | wz-capi-port (`answering.rs`, Miri) | `innermost` matches on the request id alone, or reads the record by copy |
| `nested_calls_are_innermost_in_turn_and_a_panic_puts_the_outer_back` | wz-capi-port (`answering.rs`, Miri) | `answering` does not put the head before it back, or puts it back only on a return |
| `a_reply_inside_a_reply_is_refused` | wz-capi-port (`answering.rs`, Miri) | `reply` lends the responder without taking the record's `writing` flag |
| `no_keep_is_named_with_the_bit_of_the_rows_a_callback_is_handed` | wz-capi-port | the slab's turn wraps at `u32::MAX` rather than at 31 bits |
| `a_raw_row_sink_is_called_with_each_querys_row_and_dropped_once`, `a_shared_row_sink_reads_the_row_it_is_handed` | wz-capi-port | a sink form hands its callback another row than the one it is called with |
| `a_query_kept_past_its_session_holds_none_of_it` | wz-capi-coop | a closed session still answers a kept query, or a keep holds the engine alive |
| `a_routed_query_the_session_keeps_is_answered_and_ended_by_its_release`, `a_query_a_face_keeps_answers_the_routing_sessions_get_and_ends_it`, `the_routing_sessions_latest_get_hands_a_kept_querys_reply_at_its_end` | wz-capi-coop (`tests::router_role`) | a kept row is not answered by `answer_query`, or its `release_query` does not end the ask |
| `a_queryable_rows_session_reaches_its_callbacks_escape` | wz-capi-pico | the row's callback lends its marshal no session (`Z_ERR_GENERIC` for the escape) |
| `a_query_is_escaped_by_the_keep_of_its_calls_row_and_only_then` | wz-capi-c | an escape hands back a copy the engine did not keep, or a copy that carries the call's row |

**The heap vector of answers in the cooperative engine (the D5.5 row of `d7` section 9).** Acceptance,
fixed before it was read: the cooperative engine's answer path holds no `Vec`, `Box` or thread-local;
the records of the calls lie in a table of `CALLBACK_THREADS` rows fixed at build time; a thread past
them answers with no record, a reply and a keep by its row refused; the test
`a_thread_past_the_rows_answers_with_none_of_its_own` turns red when a thread past the rows is given
one. Read on this lane's base: the vector `ANSWERING` was already replaced by `Heads<{CALLBACK_THREADS}>`
(`544b6daa4b`, on main), which meets each criterion; D3-4 changes nothing of it but the record's width.

Prediction (accepts nothing): api -3 to -5 KB, client 0 (section 6's row); the cooperative engine's
`CoopHolder as QueryHolder::keep_query` (784 B, U6-3's reading) and the door's `Deferred` and responder
cell are the bytes expected to leave.

### 6.3 D3-3 against main `a3c47e9d34`: the callback column typed by the ABI

D5.2 took the walk that placed the region out of the tree (`1d72fcc889`: no `place_region`, no
`place_seqs`, no `REGISTRY_REGION_LINES`), which is what 11.3 held D3-3 for. Read against that tree,
four facts fix the step's form.

- **L3 already names the callback column as one set.** `RowCallbacks` has one associated type for each
  kind of row (`crates/wz-session-core/src/session_tables.rs` @ `pub trait RowCallbacks {`). The
  cooperative engine is its one implementor, and its subscriber kind is the port's sink
  (`crates/wz-capi-coop/src/engine.rs` @ `impl RowCallbacks for CoopRows {` and
  `pub(crate) type SubscriberRow = LatchedRow<SubscriberSink, SubscriberShown>;`). So the type of the
  column is chosen once, in the engine, and it is the port's.
- **A delivery makes two indirect calls.** `SubscriberRow::hand` calls the sink
  (`engine.rs` @ `self.sink.call_ref(sample, self.exposes());`). `SubscriberSink::call_ref` matches
  the sink's form and calls the marshal pointer `PlainCallback` keeps (`crates/wz-capi-port/src/lib.rs`
  @ `pub struct PlainCallback<M> {`). That pointer is the pico door's `marshal_sample`
  (`crates/wz-capi-pico/src/pubsub.rs` @ `unsafe fn marshal_sample(`), which calls the C function.
- **The sink reaches the engine in the port's request.** `EntityOrder::Subscriber` carries a
  `SubscriberSink` (`crates/wz-capi-port/src/declare_request.rs` @ `pub enum EntityOrder {`), and
  every ABI hands it through `SessionEngine::declare_entity_on_wire`. Four types implement
  `SessionEngine`: `CoopEngine`, `wz-capi-core`'s `SharedSession` and `RouterState`, and a test's
  `Script`.
- **Who makes a subscriber sink.** The pico door makes only the C form in its source outside tests
  (`pubsub.rs` @ `pub(crate) fn subscriber_sink(`). The advanced subscriber's host makes the
  Rust-function form, and with `column-sides` the column form
  (`crates/wz-ext-pubsub/src/advanced_subscriber/host.rs` @
  `unsafe { SubscriberSink::raw(call, shared.place(), None) }` and
  `sink: SubscriberSink::column(subscriber, Side::Heartbeat),`). The cooperative engine makes a sink
  only in its tests.

**The form.**

1. **L3** gets a module `callbacks` with two traits:
   - `SampleCallback: Send + Sync`, whose one method `hand(&self, sample: &SampleRef<'_>,
     shows_timestamp: bool)` is what a subscriber row calls;
   - `AbiCallbacks: 'static`, whose `type Sample: SampleCallback` is the ABI's subscriber callback.

   The set is L3's because the rows it types are L3's (`RowCallbacks`). It is not the cooperative
   engine's.
2. **The port** implements `SampleCallback` for `SubscriberSink` (its `call_ref`) and names
   `PortCallbacks`, the set whose sample callback is `SubscriberSink`, the form of the tokio engine and
   the Rust ABIs.
   - `SessionEngine` gains `type Callbacks: AbiCallbacks`.
   - `EntityOrder<A: AbiCallbacks = PortCallbacks>` carries `A::Sample`, and
     `declare_entity_on_wire` takes `EntityOrder<Self::Callbacks>`.
   - Stable Rust gives an associated type no default, so each of the four implementors states its set.
     Every engine held as an object names `PortEngine = dyn SessionEngine<Callbacks = PortCallbacks>`
     (the pico ABI's `engine-tokio` alias, `wz-capi-core`, `wz-capi-c`, `wz-zenoh`, and the advanced
     subscriber's host's default parameter).
   - What generic code makes is a bound of its own, `PortSample: SampleCallback`, with `raw` and,
     under `column-sides`, `column`. The host bounds its engine's sample by it, and no other caller
     needs it, so a set without those forms is not made to carry them.
3. **The cooperative engine** takes the set as a third parameter,
   `CoopEngine<L, C, A: AbiCallbacks = PortCallbacks>`.
   - Its rows are `CoopRows<A>`, with `SubscriberRow<A> = LatchedRow<A::Sample, SubscriberShown>`.
   - Its `SessionEngine` impl states `type Callbacks = A`.
   - Its 24 impl blocks take `A`. Its tests keep the default and so the port's set.
4. **The pico ABI** names `PicoCallbacks`. Its `Sample`, `PicoSample`, holds the C closure's parts
   (function, context, drop, let-go), and its `hand` calls `marshal_sample` as a function item.
   - With `advanced`, `PicoSample` is an enum of that form, the Rust-function form and the column
     form, implementing `PortSample`, matched with no load of a function pointer.
   - `session.rs`'s `Engine` alias is `CoopEngine<PicoLinks, SessionClockOf, PicoCallbacks>`.
   - Under `engine-tokio` the alias is `PortEngine`, and the door makes the port's sink as it does
     now. The choice is the engine feature's, which is already a build choice.

**Steps.**

- **D3-3a** (F7a): the subscriber's sample callback, as above, in one commit.
- **D3-3b** (F7b): the liveliness subscriber's, the queryable's, the matching listener's and the reply's
  callbacks, each an associated type of the set. The pico set keeps beside each C form the shared form
  the engine or the admin space makes (`engine/registry.rs`, `engine/get.rs`, `engine/query.rs`,
  `admin_space.rs`), so D3-3b takes the marshal's load alone.

**Acceptance of D3-3a.** The criteria of 7.1, on both cases, read by the coordinator. The step is held by:

- a size assertion in the pico crate: `PicoSample` is smaller than `SubscriberSink` in a build without
  `advanced`. It turns red if the pico form keeps a marshal.
- `pubsub::tests::a_subscriber_rows_callback_calls_the_c_closure_it_holds_and_drops_it_once` and
  `pubsub::tests::a_marshal_told_to_hide_the_timestamp_hands_none`, run on the pico set;
- `wz-capi-coop`'s `closure_drops` and `direct_receive`, run on the port's set, unchanged;
- G2's pattern for the subscriber's sink, `wz_capi_port::SubscriberSink\b`, added to the forbid list
  of both pico cases in D3-3a's own commit. Its control is a case of the Rust or zenoh-c ABI.

**Acceptance of D3-3b.** The criteria of 7.1, on both cases, read by the coordinator, over its four
commits (liveliness, matching, queryable, reply) as one item. The step is held by:

- a size assertion for each kind in the pico crate, in a build without `advanced`: `PicoLiveliness`,
  `PicoMatching`, `PicoQueryable` and `PicoReply` each smaller than the port's form of its kind;
- G2's whole pattern (`PORT_SINKS` in `scripts/lib/capability_cost_gate.py`) in the forbid list of
  both pico cases, in place of the subscriber's alone, after the reply's commit; its control is still
  pending, as D3-3a's was.

The prediction is 4.7's: 0 to -300 B on the client and the peer, and on receive -2 to -8 instructions
a message for each subscriber.

## 7. Acceptance (fixed before any code or measurement of this lane)

### 7.1 Criteria, for each step and for the lane

A step is accepted when it **dominates** its parent on both cases, `pico-client-coop-nostd` and
`pico-api-coop-nostd`, the two sides being the step's commit and its parent, built in one run of the
harness, one host, one toolchain (fat LTO; figures deterministic, no tolerance):

1. **Size, by the 12-02 ruler.** In the stripped shared library, the bytes of every allocated section that
   holds contents (`SHF_ALLOC` and not `SHT_NOBITS`) are lower in total, and no area of the size ledger
   is higher; the ledger's job ceilings of the doors and sessions jobs are not raised. Static RAM
   (`.data` + `.bss`) is not higher. zenoh-pico is read at its best build (its public API alone exported,
   the same compiler, opt-level, LTO and gc-sections); where that reference is not yet the gate's, the two
   sides are still compared with each other and the ratio is reported against whichever reference the gate
   holds, named.
2. **Receive.** callgrind of one received message, collected by `--toggle-collect` on the entry that takes
   one received message, divided by the messages: not higher.
3. **Open.** The same for one handshake: not higher.
4. **Fragmented message.** The same for one fragmented message: not higher.
5. **The doors' own cells**: `scripts/pico-compare.sh opprofile`'s `put` (a publisher's put) and `declare-sub`
   (a subscriber declared and undeclared), the whole process's instructions per operation, the larger count
   less the smaller over the extra operations, both arms in one run: not higher. Not a toggle on the export:
   under fat LTO callgrind keeps one symbol of several source files as several nodes, so a toggle on it
   turns collection off inside the cell (`scripts/host-bench/op_stages.py`, its module doc); the stages of
   `op_stages.py read` are a reading aid beside the line, as there.
6. **Stack.** The image's stack bound (`deploy/stack_call_contracts.json`'s gate): not higher.
7. **MCU.** The firmware ruler (`deploy/upstream_parity.json`, the linked small-app image's text, rodata
   and data): not higher.
8. **Behaviour, a precondition not a criterion.** zenoh-pico's API tests and examples on the all-doors library
   with their controls (P12), the lane's own tests, and until D3-9 the `engine-tokio` legs, all green.
9. **Absence (zero overhead, 4.3).** In both cases the capability-cost gate (`scripts/lib/capability_cost_gate.py`)
   passes with the step's patterns added: each forbidden pattern of 4.3 matches no defined symbol, each
   `REMOVED` name matches no symbol in any cooperative case and no crate's source, each control case
   matches its pattern; and the size ledger's line-table attribution reads 0 bytes from
   `crates/wz-capi-port/src/` (outside `cancellation.rs`) once D3-8 is in. A step that adds a pattern adds
   it in its own commit, so the gate that judges the step is the one that holds its claim.

No axis may be worse, and criterion 1's total must fall. A step that fails one is followed first by the
step that repairs that axis; a step's prediction (section 6) accepts and rejects nothing.

### 7.2 The lane's target

The lane is done when D3-1 to D3-8 are accepted and, on the api twin, the port's crate holds no byte of the
package image (the ledger's owner rows `wz_capi_port*` read 0 outside `cancellation`, which moves to L4)
and no body of the image is an `impl ... for CoopEngine` of a port trait, both read by criterion 9 (the
line-table byte check and the `as wz_capi_port::` pattern), not asserted. The doors area ratio is reported
against zenoh-pico at its best build; this design predicts it, it does not set it.

### 7.3 What is measured that no criterion judges

The waits between messages (criterion 2 to 4's uncollected part), the language row, the doors area's
ratio against the export-all reference (history column only, ruling 12-02 item 2), and the doors area's
unreached bytes in the zenoh-pico preset image (4.3), at D3-0 and at D3-8.

### 7.4 Prediction (tests the model; accepts nothing)

Section 6's sum as designed: api -19 to -41 KB, client -4 to -11 KB (less D3-1's -3 to -8 / -1 to -2, read
at D3-1 as 0), against the report's -25 to -45 / -8 to -15 (which
includes U1's face ledgers). On the current reference the api doors area would fall from 122,675 to about
88,000 to 100,000 (1.44x to 1.63x of 61,195); the rest of the doors' excess is U4 (advanced, +14.7 KB),
the payload and serde families, and the language row's share that is Rust's own (`?` and `Option` that
are the logic itself).

## 8. Documents this design amends (landed with D3-0, before code)

| document | section | amendment | why |
|---|---|---|---|
| `docs/c-abi-architecture.md` | 3, the L4 bullet | "the port trait disappears from the release build" becomes: the port's vocabulary, stores and second steps leave; the trait survives as a compile-time contract over L3's types until P5 | the trait costs no dispatch (U1 5.8); the cost is what crosses |
| same | 4, row "`wz-capi-port` trait objects between doors and engine" | "no trait object exists; the port's values, stores and second steps go to L3, its platform modules to L0" | the row names a cost the build does not have |
| same | 5, step 5 | points to D3's steps | one plan for the step |
| same | P10 | `Refusal` is one byte with no payload | 3.8 |
| same | P11 | its parenthetical on zenoh-pico reads the pin: the undeclaration waits on the entity's callback-drop group (K1); the self case is kept in every build, known by the threading arm's cheapest mark (K5) | the pin read and the ruling of 12-02 (11.2) |
| `docs/c-abi-migration/arch-l4-facade.md` | 3.5, 4.7 | F7 is carried as D3-3, F8 as D3-4/D3-5, F10 as D3-2/D3-8, F11 as D3-9 | one owner per step |
| `docs/design/one-session-core.md` | 3.5 | the door's receiver is `SessionApi` over the cooperative session (D3-8), not a naming question | 3.2 |
| `docs/design/doors-as-data.md` | 2, row "the port's per-door forwarding" | goes by D3-8 | one owner |
| `docs/c-abi-migration/contract-switches.md` | 4 | the join and the self case recorded as kept in every build, with the pin's evidence (K1, K5); no row of section 3, since neither is a switch | the ruling of 12-02 (11.2) |

## 9. Alternatives considered and rejected

- **Keep the port and diet each crossing.** Measured by the architecture note: 2 to 6 KB a change against
  the excess; the three costs of 1.3 are paid per crossing, so only removing the crossing removes them.
- **Make the trait dynamic (`dyn SessionEngine`) and share one door build across engines.** Pays a dispatch
  per call and prevents inlining of the hot paths; P5 refuses it.
- **Make L3's views the C layout** (the sample row read by the C program directly). Couples L3 to one preset:
  zenoh-c's layout differs, and L3 serves both. The on-stack view at the call costs a few stores (1.2) and
  stays.
- **Delete the tokio path first (P5), then remove the port.** P5's preconditions (every upstream suite graded
  on the cooperative engine) are not met; the contract trait lets D3-1 to D3-8 land now and P5 later.
- **Generate the doors from an IDL by a build script.** U2 rejected it (the row's `cfg`, clippy and the
  totality lints read the expansion; the header stays the one statement of the ABI); nothing here changes
  that.
- **A crate per preset holding its own L3.** Two cores diverge (`c-abi-engine-and-memory.md` E1).
- **Copy-on-keep everywhere** (a kept query, reply or sample copied as today). zenoh-pico counts a kept
  query and reply (`_Z_OWNED_TYPE_RC`) and copies a sample; D3 does the same, the copy only where zenoh-pico
  copies.

## 10. What this note does not claim

- No figure here was measured by this lane; the readings are int-1202w2's, before the 12-02 ruler's
  reference build exists.
- The split of the engine's `SessionEngine` bodies into read-back and L3 work is estimated, not measured;
  D3-8's range is wide for that reason.
- The unreached-bytes figure of 4.3 is the analysis agent's; this note leaves its place empty rather than
  estimate it.
- Whether each control of 4.3 exists today (a Rust or zenoh-c case that links the shared sinks, a case
  that links a port trait body) is read at D3-0, not here; a missing one is a `CONTROL_PENDING` row with
  its reason, as the gate already requires.
- The size of each detection form of the self case (the registry, the delivering mark) is not estimated;
  it is an acceptance row of D3-10, the step that builds it (11.2).

## 11. The ruling of 2026-12-02 and the settlements under it

The coordinator ruled this design GO on 80a44d7e25, with the settlements below. They take precedence
over any earlier sentence of this note that they contradict, and the rows above are written to them.

### 11.1 Settled

- **G1 to G4 and criterion 9.** Accepted. Each cut has a forbidden pattern in both pico cases and a
  presence control, as section 4.3 lists them.
- **The gate change of D3-0.** Accepted: a `REMOVED` row may name the file or directory its definition
  is read in (`Removed.within`, `removed_sources`), with its selftest. The lane cannot run a gate (guard
  C4); the coordinator runs the gate and its selftest on the commit.
- **The seam with D5.** D5 owns the layout of L3's rows (inline rows, the session's image). D3-6 lands
  after D5.2 and puts the port's stores into rows in D5's layout; the lane tells D5 which stores move, in
  one message, before D3-6.
- **Measurements.** The coordinator takes every reading: the size ledger's explain per area,
  `nm -S -C`, callgrind receive, open and fragment, the doors' cells, the stack bound, the MCU footprint
  and static RAM. The lane sends a step's code commit. The lane then records the readings the coordinator
  leaves for that commit, as a docs-only commit on top of the step.
- **The baseline.** D3 and D1 share one baseline reading (M0), taken at main `0e84586930`, which this
  branch merged before D3-0's code.
- **The forbid pattern with D1.** Settled with D1 in one exchange (D1's `receive-one-reader.md` at
  `9ba34a77bd`): the door's own wait leaves the source in D3's commit and goes to `REMOVED` there. L3's
  join asks the per-thread record through a hook L3 declares and the library implements, since which
  calls a thread is inside is a fact of the thread, not of the row.

### 11.2 The undeclaration and the self case

At the pin, zenoh-pico's undeclaration waits for the calls in flight and for the closure's dropper
(K1's evidence). The draft of this note, and D1's C3, read it as not waiting. That premise was wrong.
The coordinator ruled on the corrected reading:

1. The join of an undeclaration is zenoh-pico's contract. It is therefore not a stronger guarantee and
   not a switch: it holds in every build. The proposed `undeclare-joins-calls`
   (`CONFIG_WZ_CAP_UNDECLARE_JOINS_CALLS`) is withdrawn, and so is its forbidden pattern. D1.6 makes the
   one join as cheap as zenoh-pico's, by a count of calls in flight on the row's pin rather than a wait
   table.
2. An undeclaration from inside the entity's own callback returns in every build, again with no switch.
   zenoh-pico's form deadlocks in the multi-threaded arm and errs in the single-threaded one; that is a
   defect, not a contract a preset reproduces (`contract-switches.md` C68).
   - What the build chooses is how the thread's own call is known. The multi-threaded arm may keep the
     per-thread registry; the single-threaded and cooperative arms use the session's one-byte delivering
     mark, never a table.
   - `zext_callbacks_refused` stays only where the `zext` interface door is built.
   - The size of each detection form is an acceptance row of the step that builds it (D3-10).

Both are recorded in `docs/c-abi-migration/contract-switches.md` as kept in every build, with this
evidence.

### 11.3 Steps blocked, and the placement of D3-7

- **D3-5 is blocked.** Its preconditions in section 6 (U2 G1, and U6-2's one reply stage) have not
  landed. The get keeps its door record until they do. The coordinator confirmed this reading.
- **D3-8 is blocked.** It needs D3-2 to D3-6 in. D3-3 waits for D5 to lay out L3's rows, and D3-6
  waits for D5.2, so the doors stay over the port's traits until both land.
- **D3-10 waits on D1.6.** D1 is at D1.5 (the one reader), and D1.6 has no code yet.
- **D3-7, placed by the coordinator.** `os`, `sync`, `tls_material` and the image's stand-ins
  go to a new L0 crate, `wz-platform`. `wz-platform` depends on `wz-host-sync` and on no other
  workspace member (`layer_direction_gate.py` rule 9). The program's time base goes to `wz-node-time`'s `time_base`
  under its `time-base` feature. The process's runtime limits go to
  `wz-session-core::process_limits` under `process-runtime`, over `wz-platform`'s lock (L3 over L0).
  The port keeps no re-export: callers name the owners, and the port's features forward.

### 11.4 The blocks re-read on main `027519cb22` (after U1's one session core and D7)

The branch merged main at `027519cb22` (`8bd38eda05`). Each block of 11.3, and each step of section 6
that waits on another lane, read again against that tree:

| step | waited on | on main `027519cb22` | verdict |
|---|---|---|---|
| D3-2 | the entity relation's insert (`entity-relation.md`) | not on main: the note and its code stay on their branch | no code, as ruled |
| D3-3 | D5 laying out L3's rows | not on main: the region is still placed by a walk (`crates/wz-session-core/src/key_arena.rs` @ `pub unsafe fn place_region<`, `crates/wz-capi-coop/src/engine/registry/placed.rs` @ `pub(crate) const REGISTRY_REGION_LINES: usize = APP_LINES;`) | blocked |
| D3-4 | U6-3b (the query row) | landed: one row table per session (`crates/wz-session-core/src/query_rows.rs` @ `pub struct FinalHold {`), `FinalStage` deleted (`aed019d8b6`), a kept query answered under its caller's keep (`b718fc21f7`) | unblocked; its scope is open (below) |
| D3-5 | U2 G1, U6-2 | neither: no `GetFacts` in the tree; the door's reply copy (`crates/wz-capi-pico/src/get.rs` @ `fn keep_reply_copy(`) and its get place stand. The observer's drains are the answering side's, not the get's, and the cooperative engine reaches none of them (`receive-one-reader.md` 8.8) | blocked |
| D3-6 | D5.2 | not on main (as D3-3) | blocked |
| D3-7 | the coordinator's placement | landed as placed (`cb6120cc85`, `97a99d0066`): `wz-platform` holds `os`, `sync`, `tls_material` and the stand-ins, `time_base` is `wz-node-time`'s, `process_limits` is the session core's, and the port re-exports none of them | done |
| D3-8 | D3-2 to D3-6 | D3-2, D3-3, D3-5, D3-6 not in | blocked |
| D3-9 | P5's preconditions | not met | blocked |
| D3-10 | D1.6 | D1.6b on D1's branch (`0cab4c23a0`): the table is gone, the door's wait stands (`crates/wz-capi-pico/src/ffi.rs` @ `pub(crate) fn wait_none(&self) {`); D1.6a, L3's one join, is not in | blocked |

**D3-4's scope.** Section 6 gives D3-4 one precondition, U6-3b, which has landed. Three facts of the tree
bear on how much the step changes:

- The queryable's callback form is shared. `QueryableSink::call(query, out, holder)`
  (`crates/wz-capi-port/src/query.rs` @ `pub fn call(&self, query: &dyn QueryView, out: &mut dyn ReplyOut, holder: &dyn QueryHolder) {`)
  is called by the cooperative engine and by the tokio engine (`wz-capi-core`), and its forms are made by
  the pico ABI, the zenoh-c ABI (`wz-capi-c`), the Rust API (`wz-zenoh`) and the advanced and admin
  planes. Section 4.3 forbids `QueryHolder` and `reply_held` in every crate's source once D3-4 is in, so
  the step reaches every one of them, unless the pico ABI's callback has a type of its own, which is
  D3-3's `AbiCallbacks` and waits on D5.
- A query's row holds no answer of its own. `FinalHold` is sixteen bytes on purpose ("what a reply to a
  kept query is built from is the keeper's to carry, not the row's"); a reply inside the callback is
  built from the view the callback is handed (`crates/wz-capi-coop/src/engine/query.rs` @
  `pub(super) fn responder_for<'a>(`), one after a keep from the kept row. One reply path by row
  either grows the row by the answer (a reply key acceptance and a QoS) or keeps the callback's answer
  in the record of the thread's innermost answer (`answering::HEADS`), which the in-callback reply
  reads.
- `docs/design/edge-doors-scouting-links-advanced.md` DR2 names the same cut from the door's side ("a query lent to a
  queryable is a view of the held query row and a kept query a count of it").

The coordinator chose D3-4 for every engine now (2026-12-03); section 6.2 holds the step.

### 11.5 The blocks re-read on main `2ce0c67a4d` (after D3-4)

The branch merged main at `2ce0c67a4d` (`740c125c80`), whose query record is a plain value
(`query_sink::QueryRef`) and whose answer is `AnswerParts` or `ErrParts`; D3-4 answers by row over
them (section 6.2). Every step left waits on a lane that is still not on main:

| step | on main `2ce0c67a4d` | verdict |
|---|---|---|
| D3-2 | no entity relation in the tree (no note under `docs/design`, no code) | no code, as ruled |
| D3-3, D3-6 | the region still placed by a walk (`crates/wz-session-core/src/key_arena.rs` @ `pub unsafe fn place_region<`, `crates/wz-capi-coop/src/engine/registry/placed.rs` @ `pub(crate) const REGISTRY_REGION_LINES: usize = APP_LINES;`) | blocked on D5 |
| D3-5 | no `GetFacts`; the door's reply copy (`crates/wz-capi-pico/src/get.rs` @ `fn keep_reply_copy(`) stands | blocked on U2 G1, U6-2 |
| D3-8 | D3-2, D3-3, D3-5, D3-6 not in | blocked |
| D3-9 | P5's preconditions not met | blocked |
| D3-10 | the door's wait stands (`crates/wz-capi-pico/src/ffi.rs` @ `pub(crate) fn wait_none(&self) {`); the table went with D1.6b (`0cab4c23a0`) | blocked on D1.6a |

### 11.6 D3-2 re-read after lane D9 (main `3e8febb7e2`)

The branch merged main at `3e8febb7e2` (`9a91774b8e`), which holds lane D9's landing
(`docs/design/entity-relation.md`). D9 does not land the relation: its section 10 refuses every
step by its readings (D9.1, the kind byte with `insert` and `undo` whole, +4,619 B client and +4,469 B
api against its base; D9 complete at every ceiling still +2,645 B client) and folds the session tables
and the engine's declaration back to main's, keeping the declaration's contract tests
(`crates/wz-session-core/src/session_tables/tests.rs`). The tree keeps main's path: the engine's
`declare_row` (`crates/wz-capi-coop/src/engine.rs` @ `fn declare_row(`), the port's key step
(`crates/wz-capi-port/src/declare_request.rs` @ `struct OwnDeclaration<'k> {`) and L3's
`SessionTables::declare_entity`; no `insert` of a relation exists.

Section 6.1 found the one declare pays only as the relation's insert, where the hold and the row are one
table operation; every other form read +928 to +2,032 B. With the relation refused, D3-2 has no form that
does not rise, so it stays without code. It comes back only with a declaration path that is one table
operation by another route (lane D1's dispatch, D9 10.4) and a reading of its build in which neither
image rises. D3-8, which needs D3-2, stays blocked with it.

The lane reopened (coordinator, 2026-12-05). D1.2 landed on main (`8f001280bc`) and took neither the
fan over the one table of entities nor the per-kind pairs D9 leaves open (D9 10.4). D3-2 takes them,
without the relation: main keeps every kind of entity in one table over `slot_map::Core`, the kind the
variant of the row's callback (`crates/wz-session-core/src/session_tables.rs` @
`pub fn undeclare_row(`), so each step deletes per-kind code over that table and adds no kind byte, no
kind directory and no walk of a kind, the three things D9's readings found more costly than what they
replaced (D9 10.3). The one declare of section 6.1 is not among the steps; it comes back only with a form
whose reading does not rise, and D3-8 stays blocked with it.

| step | deletes | adds | callers | contract tests |
|---|---|---|---|---|
| D3-2.1 one begin, one release | `begin_subscriber`, `begin_queryable`, `begin_liveliness_subscriber`, `release_subscriber`, `release_queryable`, `release_liveliness_subscriber`, `pin_next_subscriber`; `release_drained_subscriber` folds into `release_drained_row` | `begin_entity` of a `DeclaredRow`; `release_entity` stays | one outside the tests (`crates/wz-capi-coop/src/engine/pinned.rs` @ `begin_liveliness_subscriber(`); the rest are called by tests alone, so their removal moves no byte of an image | a word of one kind begins no call of another kind's row; a row undeclared while its call runs is released once, by the call that ends last |
| D3-2.2 one pin (done: `SessionTables::pin`) | `pin_queryables` (api 1,137 B) and the kind checks of `fan_reaches`; `pin_subscribers` stays as `pin` of a fan with each row's own begin (client 784, api 1,064 B at D9 9.2's reading) | one walk of the one table, `SessionTables::pin` over a `PinReach` (a fan or a query), a row taken when its kind's facts name the walk's record (`KindRecord`) and matched by that record's rule | one outside the tests (`crates/wz-session-core/src/session_tables.rs` @ `pub fn pin<C>(`, called by `crates/wz-capi-coop/src/engine/pinned.rs` @ `.pin(reach, calls,`), whose one begin takes every kind's call | the pins' tests of `session_tables/tests.rs` and `query/pinned.rs` on `pin`; `one_pin_takes_the_rows_of_its_records_kind_alone` (a sample's fan reaches no queryable, a token's no subscriber) and `a_querys_pin_passes_a_subscribers_row_on_its_key` (a query's no subscriber); a full room resumes at the row it had no room for |
| D3-2.3 one arm for the entity tables | the four-arm matches of `undeclare_row`, `release_entity` and `release_drained_row` (`undeclare_row`'s client 900 and api 3,221 B, and its closure's api 124 B, at D9 9.2's reading, are the ceiling, not the gain) | one arm through `DeclaredTable::listener` | `crates/wz-capi-coop/src/engine.rs` @ `fn undeclare_row(` | `undeclare_row` of a row of each kind answers as that kind's own undeclaration; a key expression's and a write filter's row answer none |

The order is D3-2.1, which frees the names and moves at most its one caller's bytes, then D3-2.2 and
D3-2.3; each step lands alone, on the main it is built on.

Acceptance, for each step against that main, read by the coordinator: the nostd and the pdef images
each at most 0 B; lq is read and reported, and judges nothing. A step whose build rises in either image
does not land: it is abandoned on the record with its reading, and comes back only with another form
whose reading does not rise. Each step carries its contract tests in the commit that changes the code,
and the lane is done when the three steps have landed or been refused by their readings.

### 11.7 D3-10: the door's wait goes, the engine is the one eye

The door's count of closures (`wz_capi_pico::ffi` `OpenClosures`) stays only as what gives an owner's
place back; its wait (`wait_none`, `wait_at_most`) is gone and listed in `REMOVED`. Three windows were
seen by that wait alone, and each is now the engine's: a get's last call or end on another thread at a
querier's undeclaration or a close (the get is ended by its owner, `SessionEngine::cancel_gets_of`, and
the querier's gets are its own, as zenoh-pico's `_z_unregister_pending_queries_from_querier`); a
column's let-go deferred behind a delivery in flight on another thread; and a job's let-go run where the
job's runner lets it go. The undeclaration or close that let them go joins them last
(`SessionEngine::join_let_gos`), which, as D1.6's join, returns at once from inside a delivery.

The join waits for every let-go the engine owes, not only the entity's: a count of them, with no list,
is what keeps it a word. It can therefore wait past its own entity's let-goes, for those of another
entity whose last call or deferred delivery is running on another thread at that moment. That wait is
bounded by the calls running on other threads: a let-go is owed only by such a call, and is paid as
the call returns, so the join returns the first moment none is running that owes one, and never waits
for the program's order or for a thread that runs no call. A call that begins on another thread while
the join waits, and owes a let-go, holds it for as long as that call runs. It never waits from inside
a delivery, where the call being waited for could be the caller's own.

### 11.8 The blocks re-read on main `a3c47e9d34` (after P5 and D5.2)

The branch merged main at `a3c47e9d34`. That main holds:

- the reply written where it is made (P5, `271353bba3`), with no reply stage;
- D5.2's walk taken out (`1d72fcc889`);
- the door's closure wait gone (`a6179606e3`).

D3-5's rows are left to its own reading.

| step | on main `a3c47e9d34` | verdict |
|---|---|---|
| D3-2 | no declaration path that is one table operation; the engine's `declare_row` and the port's `OwnDeclaration` stand | no code, as 11.6 ruled |
| D3-3 | the region is no longer placed by a walk (no `place_region`, `place_seqs` or `REGISTRY_REGION_LINES` in the tree) | unblocked; its form against this tree is section 6.3 |
| D3-6 | D5.2's cut is in; D3-2, which section 6 lists before it, has no code | waits on the coordinator: whether D3-6 goes ahead without D3-2 |
| D3-8 | D3-2, D3-3, D3-5, D3-6 not in | blocked |
| D3-9 | `engine-tokio` stands in the pico crate's features (`crates/wz-capi-pico/Cargo.toml`); `docs/c-abi-engine-and-memory.md` P5's preconditions are not met | blocked |
| D3-10 | the door's wait is gone and listed in `REMOVED` (`DOOR_CLOSURE_WAIT` in `scripts/lib/capability_cost_gate.py`) | done, as 11.7 states |

### 11.9 D3-5 read on this tree

What section 6 lists for D3-5, against the lane's tree after D3-3b:

| item | state | where |
|---|---|---|
| `ReplyCallback` in the pico library | gone from the cooperative engine | D3-3b's reply commit: the row holds `PicoReply` |
| the door's options copy (U2 G1) | landed before this lane read it | `crates/wz-capi-pico/src/get.rs` @ `pub(crate) struct GetFacts {` |
| `keep_reply_copy` | gone before this lane read it | no definition in the tree |
| the door's reply gate | gone: the get's row judges a reply's key | `accept_replies` reaches the row through `GetShape` |
| `GetPlace` / `GetRecord` | gone from the cooperative engine: a told get's end lies in its row (`PicoReply::Told`), and the session lays out no place of a pending get; the tokio engine keeps its told get's place until D3-9 | D3-5a, D3-5b |
| a kept reply a count | not done: `z_reply_clone` of a lent reply copies it (`clone_reply_marshal`), as zenoh-pico's clone copies; a count needs the reply's bytes held past the delivery, which no stage of L3 holds | closed by the coordinator (2026-12-05): the copy stays, as the zenoh-pico preset's contract, and no gain of a count was measured |

`wz_capi_pico::get::GetPlace` cannot go into `REMOVED` while the tokio engine defines it (`removed_defined`); it goes there with D3-9.

A stage that keeps a reply is opened as a lane of its own once a consumer holds a reply past its
delivery or the cost of the copy is measured.

### 11.10 D3-6 read on this tree

What section 6 lists for D3-6, against the lane's tree after D3-6d:

| store | state | where |
|---|---|---|
| `decl_watch` | its vocabulary (the event, its plane and phase, the key, the id) is L3's; a watch's callback is its ABI's own kind (`AbiCallbacks`), the pico library's row keeping the C closure; the port keeps the sink the tokio engine is handed until D3-9 | D3-6a |
| `face_rows` | gone: the gathering of a face's rows into its snapshot is L3's (`wz_session_core::face::RowGathering`); the cooperative engine holds one under a lock in a place of its own for each watcher of snapshots (`told.rs` @ `pub(super) struct SnapshotsOfRows {`) | D3-6b |
| `face_record` | stays: the record of an engine that tells snapshots, which only the tokio engine is; it goes with D3-9 | none |
| `ext_listeners` | the rows, their callback and their walk are L3's (`wz_session_core::ext_listeners`, features `ext-listeners` and `ext-listeners-reentrant`), laid out as before (the table's own `PlacedRows` in the engine's place, the growing blocks a heap engine's); the port's feature answers the core's table (`SessionEngine::ext_listeners`), and whether a thread delivers for an engine (`EngineDeliveries`) is the core's question, which the port re-exports | D3-6c |
| `listeners` | the set of a C program's listeners on one entity is L3's (`wz_session_core::listener_set`, feature `listener-sets`), which only the zenoh-c ABI's engine names and re-exports where it was | D3-6c |
| `observation` | went to the node's time layer, not to L3: the four instruments are the node's and not a session's, and the clock registry and the event log they act on are `wz-node-time`'s, which stands on the session core, so L3 cannot hold them without turning the layers round; the doors of both C ABIs name `wz_node_time::observation`, and the port has no observation feature left | D3-6d |
| `held_key` | the key an object outside the session's lock keeps and its one door are L3's (`wz_session_core::held_key`, beside the key arena), which the port re-exports under the names its engines use | D3-6d |
| `held_slab` | the queries kept on the heap are L3's (`wz_session_core::held_slab`, feature `held-slab`), which only the tokio engine names; the bit of a callback's row lies beside `QueryRow` (`query_sink::CALL_ROWS`), and a full slab is `SlabFull`, which that engine turns into its refusal | D3-6d |
| `held_tick` | a periodic job's holder is L3's (`wz_session_core::held_tick`, feature `held-tick`), generic over the core's `PeriodicJob`, which the port's `Tick` is; only the tokio engine names it | D3-6d |

`wz_capi_port::face_rows::` is not in `REMOVED`: a row there names the case whose reading of the
body the step counted, and this lane holds no reading of a case that linked one (the pico library
watches its faces by rows, through its hub, and never by snapshots).

### 11.11 The blocks re-read on main `0efe6839fb`, and D3-8's form against that tree

| step | on main `0efe6839fb` | verdict |
|---|---|---|
| D3-2 | D3-2.1 in: one begin and one release of an entity's row (`crates/wz-session-core/src/session_tables.rs` @ `pub fn begin_entity(`), and none of the per-kind begins or releases left in the source; D3-2.3 in (`15af2857ef`): `undeclare_row`, `release_entity` and `release_drained_row` take one arm each; D3-2.2 refused by its reading (the coordinator, 2026-12-06: +157 B nostd, +65 B pdef); the one declare of 6.1 has no code | done by 11.6's acceptance: each step landed or was refused by its reading |
| D3-3 | D3-3a and D3-3b in: the engine typed by the ABI's set (`CoopEngine<L, C, Abi: EngineCallbacks>`), the pico set `wz_capi_pico::callbacks::PicoCallbacks`, the port's sinks forbidden in both pico cases (`1b5b080cd6`) | done |
| D3-5 | closed by the coordinator: a kept reply stays a copy (11.9) | done |
| D3-6 | D3-6a to D3-6d in (11.10); `face_record` stays until D3-9 | done |
| D3-8 | D3-2 to D3-6 in or closed | unblocked |

**What the tree fixes of D3-8's form.**

- Four types implement `SessionEngine` and its supertraits `KeyHolds` and `Tickers`: the
  cooperative engine, `wz-capi-core`'s `SharedSession` and `RouterState`, and the advanced
  host's test `Script`. Three implement `SessionDrive`.
- The pico doors reach the cooperative engine as its own type
  (`crates/wz-capi-pico/src/session.rs` @ `pub(crate) type Engine = wz_capi_coop::CoopEngine<`),
  each call resolved when the build is made, and the tokio engine as `PortEngine`, an object of
  `SessionEngine` (`crates/wz-capi-port/src/lib.rs` @ `pub type PortEngine = dyn SessionEngine<`).
- The zenoh-c ABI's doors on the cooperative engine (T3 of `tokio-engine-exit.md`) and the advanced
  host (U1 P2) reach it through the same traits.

**The form.** `SessionApi` is made a supertrait of `SessionEngine` (`SessionEngine: SessionApi`),
so `PortEngine` reaches its methods through the object as it reaches them now, and the pico build
reaches the cooperative engine's statically. One family of doors moves in one commit:

1. its methods leave `SessionEngine` (or `KeyHolds`, `Tickers`, `SessionDrive`) for `SessionApi`,
   their signatures in L3's types;
2. the cooperative engine implements each by an `#[inline(always)]` forward to its inherent method
   of the same name, which does the L3 work with nothing read back;
3. the tokio engines' impls take L3's types at their seam: the conversion the cooperative engine
   made moves to them as a signature's adaptation, and no body is ported to them (A8 of
   `tokio-engine-exit.md`);
4. the doors of every ABI that call the family (pico, zenoh-c, the advanced host) call
   `SessionApi`'s method.

When `SessionEngine` holds no method it goes, and `SessionApi` is the one engine trait of 4.2,
with the two narrow seams its handles bind, `KeyHolds` and `Tickers`, as its supertraits (D3-8a);
`SessionDrive` goes after T7 (D3-8g). It holds signatures alone, so criterion 9's line-table check
reads no byte of it in either image; P5 (D3-9) then leaves it one implementor.

| step | family | the traits' methods it moves |
|---|---|---|
| D3-8a | keys, and `SessionEngine` itself | `SessionEngine` deleted, `SessionApi`'s supertraits `KeyHolds + Tickers + EngineDeliveries` (`KeyHolds` and `Tickers` stay: the port's key hold binds the one, its test double `CountedHolds` a second real use, and a ticker's handle holds the other as an object); `acquire_keyexpr`, `acquire_keyexpr_on`, `admit_declared`, the key loans (`key_of_loan`, `entity_key_loan`, `filter_key_loan`, `entity_key`, `longest_key`, `key_arena`) |
| D3-8b | entities | `declare_entity_on_wire`, `declare_entity_on_link_set`, `undeclare_entity`, `redeclare`, `redeclare_entity`, `entity_id_of`, `next_entity_id` |
| D3-8c | write filters and matching | `declare_write_filter` and its kin, `declare_matching_listener` and its kin |
| D3-8d | puts and gets | `publish_on_wire_all`, `publish_filtered`, `put_plain_filtered`, `batch_all`, `get`, `get_through_filter`, `get_on_link_set`, `cancel_gets_of` |
| D3-8e | queries and columns | `answer_query`, `keep_query`, `release_query`, `attach_column`, `walk_column` (`Tickers` stays a seam, D3-8a) |
| D3-8f | faces, peers and the session's facts | `next_peer`, `next_group_member`, the face snapshots and watches, `session_zid`, `now_ms`, the places |
| D3-8g | the drive | g1: the cooperative engine's `SessionDrive` bodies become its inherent methods, the trait a forward; g2, carried to after T7 (`tokio-engine-exit.md`): `SessionDrive` deleted once `wz-capi-core`'s `SessionState`, its other implementor, is |

Each step is read on both cases by 7.1 and does not land where either image rises. The cooperative
engine's type stays the type `SessionApi` is implemented by: whether `Core` and `CoreLock` become
one (U1 S3b) and whether the engine's face record's `replay` and `facts` become columns of the core's
face place are read again at D3-8g against its tree (`one-session-core.md` 5.13).

### 11.12 What is left, read on main `66025eb6bf` (lane sz-dleft-1210, 2026-12-10)

Read by the source at that commit, not by a build.

| step | on main | evidence |
|---|---|---|
| D3-1 to D3-7 | in or closed by their readings | 11.11 |
| D3-8a to D3-8f | in: `SessionApi` is the one engine trait, `SessionEngine` is gone | `387c4acdef` to `5589d79313` (2026-12-06) |
| D3-8g1 | in: the cooperative engine's `SessionDrive` methods forward to its inherent bodies of the same names | `crates/wz-capi-coop/src/engine.rs` @ `impl` of `SessionDrive` |
| D3-8g2, D3-9 | the tokio engine exit's (T7, P5 of `tokio-engine-exit.md`); 0 bytes in the image by section 6 | not this lane's |
| D3-10 | in: no door waits on its owners (`wait_none` gone); `OpenClosures` stays as the count by which the last of an owner and its closures gives the owner's place back, which nothing waits on | `crates/wz-capi-pico/src/ffi.rs` @ `pub(crate) struct OpenClosures {` |

So no step of D3 that moves the image is left. What keeps the row is three driver cells of the api
twin that no other step reaches (`docs/size/README.md`): admin 134 B, liveliness 114 B and payload
21 B, each against zenoh-pico's 0. The doors cell itself (api 120,028 B against 74,440) is the edge
lane's steps' (DR1 to DR4, DK1, DS1).

| step | change | test, red when | estimate |
|---|---|---|---|
| D3-L1 | the three cells' bodies read by line on the lane's explain reports, and each moved to the plane whose work it is (a driver body that only forwards a door's call goes, the door calling the plane) | the moved body's own tests, unchanged; a test of the door's call that counts one engine call where it counted a forward | 0 to 269 (the three cells whole) |

**D3-L1 read (2026-12-11), and folded.** The three cells on the api twin's explain of 2026-12-09 hold
245 B, and no body among them forwards a door's call: each is runtime code the compiler inlined
into a door or a plane, which the ledger gives to the driver by its line. So D3 has no body to move,
and each line goes to the row whose work writes it:

| cell | body | bytes | what it is | row |
|---|---|---:|---|---|
| admin | `zp_start_admin_space` | 83 | the process lock's take and the C heap's call | D6-left (D6-L1) |
| admin | `zp_stop_admin_space` | 9 | the process lock's take | D6-left (D6-L1) |
| admin | `TransportLink::parse` | 26 | the C heap's call and its refusal | irb-R2 |
| admin | `transport_doc` | 15 | the C heap's call and its refusal | irb-R2 |
| liveliness | `hand_lost_tokens` | 59 | the face table's walk (`wz_runtime_coop::faces`) | irb-R1 |
| liveliness | `LivelinessRegistry`'s declaration reader | 32 | the driver loop's lines and the C heap's call | irb-R1 |
| payload | `z_encoding_to_string` | 21 | the C heap's call and its refusal | irb-R2 |

Sums: admin 133, liveliness 91, payload 21; D6-left 92, irb-R1 91, irb-R2 62. The row also held the
driver's query cell of the client and peer images (212 and 543 B): its bodies there are the dial's
answer and the dial walk inlined (`DirectFace::take_dial_answer` 148, `faces::Dial` 42 in the
client's), which the ledger names a query's by the word; they are the waits' and the walk's, irb-R1's.

Order: last of this lane's rows, after D1-left: the driver area's bodies move with D1-L2's walk.

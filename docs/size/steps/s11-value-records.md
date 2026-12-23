# S11: a value handed to a callback is one record (lane S11)

Status: design, 2026-12-03, base `origin/main` `18d8d16872`. Nothing here was built by this lane.
Every byte figure is read from the measurement of main at `7e1cd6bf3e` (the size justification
ledger's reading of 2026-12-03): the size ledger's frames record of `pico-api-coop-nostd` (each
function's DWARF frame and inline tree with its address ranges), `nm -S -C` of the api twin and of the
client `pico-client-coop-nostd`, and the explain report of the same build (its zenoh-pico side is 6a881c21dad1, built export-all, as the ledger
reads it). No commit between `7e1cd6bf3e` and the base touches a file this
lane changes (`git log 7e1cd6bf3e..18d8d16872` over `sink.rs`, `sample.rs`, `reply_sink.rs`,
`query_sink.rs`, `query.rs`, `reply_hold.rs`, `timestamp_visibility.rs` is empty). A figure that is
an estimate is named as one. Section 7 fixes the acceptance before any code.

## 0. What the brief asked and what the readings say

The brief, from the justification ledger's section 9: the sessions area holds 83.6 KB of inlined
standard library code (zenoh-pico 62 B); the engine (`wz_capi_coop::engine`) and the session core
handle the same tables in two layers; candidate: a callback's value and a table's row as one
`(ptr, len, kind)` instead of generics, -15 to -25 KB (an estimate).

The readings (sections 1 to 4) answer it in four parts:

1. **The 83.6 KB is not one mechanism and not mostly values.** By the generic argument of the
   standard function inlined, values (a sample, a reply, a query) are 2.0% of it (1,822 B); rows and
   handles 12.0% (10,888 B); the engine's own instance types, generic over the link stack, 25.8%
   (23,358 B); the rest is spread over primitives, iterators and the long tail (1.2).
2. **93% of it lies in bodies another running lane already owns** (D2 22%, D1 22%, D9 11%, D5/PO
   11%, U1 8%, U2/D3 6%, the advanced, doors, text, D4 and scouting lanes 12%). What no lane owns is
   6,528 B in 300-odd bodies, none over 325 B (1.3).
3. **The candidate's two halves are already designed elsewhere.** A callback as plain data with
   one release is D8's (section 2.3 of `docs/design/rust-only-residue.md` on its branch: the callback a
   `Copy` record, its release a step of the retraction). A row as an untyped core over
   `(base, stride, count)` with the kind a column is D7's section 5 and 10 and D9's relation. The
   two-layer handling of the tables is U1's (one session core). Section 5 states each boundary.
4. **What is left, and is this lane's, is the value itself.** wz hands a sample, a reply and a query
   through four dyn view traits with many implementors (`SampleView` 5 in the api image, `ReplyView`
   4, `QueryView` 4) and answers a query through a trait of 16 reply methods (`ReplyOut`): 168 outlined
   bodies, 5,432 B, in the api image, none in the client (2.1). zenoh-pico hands one struct by
   pointer: `_z_sample_t`, `_z_reply_data_t`, `_z_query_t`, and answers through one function,
   `_z_send_reply` (2.2). wz already has the sample's record (`SampleRef`), and the C door's subscriber
   path already reads it directly (`SubscriberSink::call_ref(&SampleRef, ..)`); the views are what is
   left beside it.

So this lane's structure is: **a value is one record, borrowed, read by field; the view traits
leave.** Its estimate is -3,600 to -5,300 B in the api image and 0 in the client (section 6), not
-15 to -25 KB. The rest of the brief's figure is in the lanes of section 5, and the 6.5 KB no lane
owns has no seam of its own (1.3).

## 1. The 83.6 KB, read

### 1.1 Method

The ledger counts a byte of inlined standard library code (a file under the toolchain's
`library/`) to the file of its innermost caller outside the runtime. This note reads the same
frames record: for each address range, its chain of frames innermost first; a range whose innermost
frame is a runtime function and that has a caller outside the runtime is inlined runtime code; the
runtime function just inside that caller is the **entry** (the standard function the wz code called,
with its generic arguments: `ptr::write::<T>`, `?`'s `branch::<T, E>`, `drop_glue::<T>`); the body is
the depth-0 frame, named by its address in `nm`. The area is the ledger's (the owner of the caller's
file under `rules.wz.owners`). The record has no line table, so a byte the line table gives to a wz
line inside a runtime frame is counted here as runtime: the sessions area reads 90,663 B against the
ledger's 83,631 (8.4% over). The shares below are of 90,663.

### 1.2 By mechanism and by generic argument

| mechanism (the entry) | B | share |
|---|---:|---:|
| `Option` and `Result` combinators (`map`, `as_ref`, `and_then`, `ok_or`, `take`, ...) | 18,945 | 20.9% |
| other (`get`, `eq`, slices, `from`, ...) | 17,700 | 19.5% |
| iterators (`next`, `position`, `find`, `min_by_key`, `fold`, ...) | 15,680 | 17.3% |
| drop (`drop_glue`, `drop_in_place`, `Drop::drop`) | 10,688 | 11.8% |
| moves (`ptr::write`, `read`, `replace`, `take`, `copy_nonoverlapping`) | 9,558 | 10.5% |
| `?` (`branch`, `from_residual`) | 8,756 | 9.7% |
| arithmetic (`saturating_*`, `checked_*`, `div_ceil`) | 5,560 | 6.1% |
| atomics and cells (`load`, `store`, `fetch_update`) | 3,776 | 4.2% |

| generic argument of the entry | B | share | what it is |
|---|---:|---:|---|
| other types | 29,421 | 32.5% | a long tail: `SocketAddr` (2,037), the group's peer iterators, the tickers' filters, `AppHold`, `MemberDeclarations` |
| the engine's own types (`CoopEngine<L>`, `Core<L>`, `LiveCore<L>`, `CoreGuard<L>`, `DirectParts<L>`, `SiteSend`, `SiteDebt`, the group's) | 23,358 | 25.8% | one instance each (the link stack `L` is one type per image); `drop_glue<LiveCore>` 1,163 B in 46 bodies, `write<GroupTxCore>` 1,178 B in one |
| primitives (`u8` .. `usize`, `bool`, `&str`, `NonNull<u8>`) | 11,630 | 12.8% | |
| no generic argument | 11,374 | 12.5% | arithmetic and atomics |
| rows and handles (`SubscriberRow`, `KeyexprRow`, `Handle<K>`, `TakenRow`, `Listener`, `Legs`, `HeldReply`) | 10,888 | 12.0% | D9's typed halves (1.4) |
| error payloads | 2,170 | 2.4% | `RegisterError`, `OpenError`, `LendRefused`, `Fallback` |
| **values (sample, reply, query, encoding, timestamp)** | **1,822** | **2.0%** | |

The monomorphized generic functions are a smaller figure than the inlining: in the sessions area,
139 wz generic functions have more than one instance; their bodies and inline copies hold 41,858 B,
28,583 B of them in copies past the largest. The largest families are the slot map's typed halves
over each row type (`next_place` 2,394 B in 41 copies, `find` 2,128 in 62, `get` 1,161 in 76,
`find_mut` 702 in 18, `insert` 575 in 5: D9 and D7 section 10), the engine's closures over its
link stack (3,437 B in 113 copies, U1), `face_table::next` (1,819 B in 41, U1 and D1), the text
helpers `face::of<64>` and `as_str<64>` (1,911 B, S10), `row_pool::lent_space` (1,062 B in 44) and
the call latch's `update` (399 B in 20, D8).

### 1.3 By the lane that owns the body

Each body of the 514 that hold the sessions area's inlined runtime code, placed by its name under the
lane whose design names it (the classifier is by name; a figure is within a few hundred bytes):

| lane | B | share | the largest bodies |
|---|---:|---:|---|
| D2 (one multicast transport) | 20,202 | 22.3% | `ReassemblyDispatcher`'s group closure 3,968, `Core::join_group` 3,840, `TransportState::open_group` 2,050, `group_turn` 1,791, `next_group_member` 1,249, `drop_row<GroupSlot>` 966 |
| D1 (one reader, one dispatch) | 19,543 | 21.6% | `pump` 3,511, `deliver::{closure#0}` 2,014, `link_wait` 1,904, `look` 1,548, `drive_link` 881, `drain_query_replies` 861, `hand_lent_push_held` 793 |
| D9 (the entity relation) | 10,030 | 11.1% | `declare_row` 2,556, `undeclare_row` 1,109, `undeclare_retracted` 570, `declare_entity` 475 |
| D5 and PO (the open at build time) | 9,907 | 10.9% | `assemble` 2,362, `close` 2,219, `PartsAt::init` 1,339, `lend_session` 1,195, `LinkTexts::copied` 841 |
| U1 (one session core) | 7,336 | 8.1% | `open_links` 1,293, `put_on_faces` 1,098, `face_link_at` 580, `next_peer` 563 |
| U2 and D3 (the get and query doors) | 5,526 | 6.1% | `get_on` 1,961, `hold_leg` 507, `make_get_call` 360 |
| advanced, doors, S10 text, D4, scouting, tickers | 11,551 | 12.7% | |
| **no lane** | **6,528** | **7.2%** | `send_response_final` 325, `resolve_parts` 210, `declare_filtered` 110, `has_router_peer` 106: about 300 bodies, none over 325 B |

The engine and the session core holding the same tables in two layers is U1's subject (its section
3: one session core, the engine collapsed into L3) and D9's (the relation is the one table both
layers read); it is in the D9, U1 and D1 rows above, and this lane does not take it.

### 1.4 The candidate, measured

- **A callback's value.** The callback cell is already one non-generic form in the C library:
  `CClosure<Call>` (`call`, `context`, `drop`, the latch) and `SubscriberSink::Plain` (a marshal, a
  function, a context). Its own code is `row_callback.rs`, 1,064 B in the sessions area (the latch's
  `update` 399 B of it), plus the drop glue of the rows that hold it (`LatchedRow` 517 B,
  `Listener`, `TakenRow`, `PendingGetRow` 567 B outlined; D8's table). What `(ptr, len, kind)` would
  take from it, D8's `Copy` record and one `release` take.
- **A row.** Every byte whose chain names a row of a callback (`Listener`, `LatchedRow`, the sinks)
  sums to 16,743 B in the sessions area; 1,293 + 1,010 + 495 + 248 B of it are the slot map's typed
  halves over that row, 1,150 B `SessionTables::put`, 784 + 585 B the moves of a `TakenRow`: D9's
  relation and D7's untyped core.

## 2. The value paths

### 2.1 wz: views with many implementors

A value reaches a callback, or an answer leaves one, through a dyn trait whose every implementor
answers every method:

| trait | api bodies | api B | implementors linked (api) | methods | client |
|---|---:|---:|---|---:|---:|
| `sink::SampleView` | 55 | 1,424 | `SampleRef`, `Sample`, `RecoveredView`, `RecordView`, `KeyOnly` | 17 | 0 |
| `reply_sink::ReplyView` | 47 | 1,260 | `HeldReply`, `LentReply`, `BorrowedReply`, `HiddenReplyTimestamp` | 15 | 0 |
| `query_sink::QueryView` | 47 | 622 | `ProvenQuery`, `BorrowedQuery`, `SharedQuery`, `QueryMarshal` | 13 | 0 |
| `query_sink::ReplyOut` | 19 | 2,126 | `QueryResponder` | 19 | 0 |
| **sum** | **168** | **5,432** | | | **0** |

(`nm -S` of the api twin; outlined bodies with what is inlined in them. The client links none: its
subscriber path is `call_ref(&SampleRef)` and it has no get or queryable.)

`ReplyOut` declares 22 methods at the base (19 of them linked in the api image). Sixteen are one
operation in sixteen shapes: `reply`, `try_reply`, `reply_del`, `try_reply_del`, `reply_keyed`,
`reply_keyed_del`, `reply_keyed_stamped`, `reply_keyed_sourced`, `reply_keyed_meta`,
`reply_keyed_del_meta`, `reply_keyed_attached`, `reply_keyed_encoded`, `reply_keyed_encoded_parts`,
`reply_keyed_del_sourced`, `reply_del_sourced`, `reply_err`; each optional field of a reply added
shapes. The other six (`with_responder`, `with_ts_stack`, `clear_responder`, `responder`,
`handle`, `handle_typed`) read or set the responder and are not replies.
`HiddenReplyTimestamp` (185 B in 14 bodies) and `HiddenTimestamp` are wrappers that exist to answer
one method differently (no timestamp where the entity did not opt in).

The value modules of the session core in the sessions area, by line table (all their bodies and
inline copies):

| module | B | copies past the largest | runtime inlined in it |
|---|---:|---:|---:|
| `sample` | 3,460 | 2,350 | 1,729 |
| `query` (`QueryResponder`, `RequestQueryView`) | 2,589 | 250 | 191 |
| `reply_hold` | 2,560 | 440 | 1,064 |
| `sink` | 1,199 | 104 | 264 |
| `reply_stage` | 1,156 | 251 | 482 |
| `reply::in_place` | 1,099 | 77 | 287 |
| `query::in_place` | 1,065 | 0 | 324 |
| `query_sink` | 500 | 163 | 133 |
| `encoding_hint`, `reply`, `reply_sink`, `timestamp_visibility`, `sample_kind` | 653 | 110 | 360 |
| **sum** | **14,281** | **3,745** | **4,834** |

The largest copies: `Sample::new` in 12 bodies (571 B), `Sample::as_slice` in 18 (480 B),
`Sample::view` in 17 (340 B), `decode_source_info_payload` in 3 (729 B).

### 2.2 zenoh-pico: one struct each, one answer

- A sample is one struct, `vendor/zenoh-pico/include/zenoh-pico/net/sample.h` @
  `typedef struct _z_sample_t {`: the key, the payload, the timestamp, the encoding, the kind, the
  QoS, the attachment, the reliability, the source info. The delivery fills it once and hands its
  address to each callback, `vendor/zenoh-pico/src/session/subscription.c` @
  `_z_sample_steal_data(&sample,` and @ `sub_info->_callback(&sample, sub_info->_arg);`.
- A callback is a function pointer over that struct and a context,
  `vendor/zenoh-pico/include/zenoh-pico/session/session.h` @
  `typedef void (*_z_closure_sample_callback_t)(_z_sample_t *sample, void *arg);`, and the same
  for a reply (@ `typedef void (*_z_closure_reply_callback_t)(_z_reply_t *reply, void *arg);`) and a query
  (@ `typedef void (*_z_closure_query_callback_t)(_z_query_rc_t *query, void *arg);`).
- A reply is the sample or an error value with the replier's id,
  `vendor/zenoh-pico/include/zenoh-pico/net/reply.h` @ `typedef struct _z_reply_data_t {`; a query is
  `vendor/zenoh-pico/include/zenoh-pico/net/query.h` @ `typedef struct _z_query_t {`.
- An answer is one function over the reply's fields, `vendor/zenoh-pico/src/net/primitives.c` @
  `z_result_t _z_send_reply(const _z_query_t *query,`, and one for an error, `_z_send_reply_err`.

Bytes, from the explain report of the same build (function bytes, by line table, every area):

| zenoh-pico | B | wz counterpart |
|---|---:|---|
| `src/net/sample.c` 1,432 (7 bodies), `include/zenoh-pico/net/sample.h` 431 | 1,863 | `sample`, `sink`, `SampleView` |
| `src/net/reply.c` 631 (11), `include/zenoh-pico/net/reply.h` 130 | 761 | `reply_hold`, `reply::in_place`, `reply_sink`, `ReplyView` |
| `src/net/query.c` 436 (7), `include/zenoh-pico/net/query.h` 888 | 1,324 | `query::in_place`, `query_sink`, `QueryView` |
| `_z_send_reply` 566, `_z_send_reply_err` 188 (by symbol) | 754 | `ReplyOut` (2,126 outlined) |
| **sum** | **4,702** | **wz 14,281 in the sessions area, with 5,432 of view bodies across areas** |

The delivery and answer bodies around the values (`_z_trigger_subscriptions_impl` 1,908 B by symbol
in every area, `_z_trigger_queryables` 2,508, `_z_trigger_query_reply_partial_inner` 728; wz's
`deliver::{closure#0}` 7,703, `hand_lent_push_held` 4,205, `hand_request` 2,626, `hand_response`
2,476, `drain_query_replies` 2,960) are D1's, and are not counted to this lane.

## 3. The structure

### 3.1 Sources

- Plain data across a boundary: a value handed to a callback is a record of borrowed fields the
  callee reads, not an object it asks (zenoh-pico's `_z_sample_t` above; the C ABI's own
  `z_loaned_sample_t` accessors, which already read a marshal by field).
- The zero-overhead principle: an image that hands no reply links no reply record, and a field a
  build does not carry is a field of no size (Stroustrup, "Foundations of C++", ESOP 2012).
- Rust's own form of it: a struct of `&'a` borrows is checked by the borrow checker for exactly the
  call it is lent for, with no `unsafe` and no vtable; `core::fmt::Arguments` and
  `core::panic::Location` are records of this kind in the standard library.

### 3.2 The records

One record per value, each `Copy`, with no `Drop` (a `const` assertion of `!needs_drop` per record):

| record | fields (zenoh-pico's field set) | wz-only fields, each behind the feature that has it today | replaces |
|---|---|---|---|
| `SampleRef<'a>` (exists; becomes the one sample) | key, payload, kind, reliability, QoS, attachment, encoding as parts, timestamp as parts, source info | the key's arena row (`keyexpr_held`), the payload's cell, `routed` and the timestamp stack (`pubsub-ts-stack`), the shared values a keeper takes a reference to (`alloc`) | `SampleView` and its 5 linked implementors; `HiddenTimestamp` (the record copied with `timestamp: None`) |
| `ReplyRef<'a>` | the request id, the replier's id, the sample's record or the error's payload and encoding | as the sample's | `ReplyView` and its 4; `HiddenReplyTimestamp` |
| `QueryRef<'a>` | key, parameters, payload and encoding, attachment, source info, QoS, whether any key is accepted, whether it is local, the request id | the requester's id | `QueryView` and its 4 |
| `AnswerParts<'a>` | the answer's key, payload, encoding, kind, timestamp, attachment, source info, express | the responder's id | the 16 reply methods of `ReplyOut`: `send(&mut self, AnswerParts<'_>)` and `send_err(&mut self, ErrParts<'_>)` are its two, as zenoh-pico's `_z_send_reply` and `_z_send_reply_err`, and each of today's shapes is a constructor of the parts (field writes, inline); the responder's six accessors stay |

The owned forms stay owned: `Sample` (the `alloc` keeping form), `HeldReply` and the advanced
cache's records each give their record by one method (`as_ref()`), one body per type. The owned
hints the `alloc` profile answers today by building them on first read (`TimestampHint`,
`EncodingHint`, through a `OnceCell` in `SampleRef`) become constructors over the record's parts
(`EncodingHint::of(parts)`), called where a keeper keeps one; the record holds no cell.

What a consumer that took `&dyn SampleView` takes is `&SampleRef<'_>`; a sink's `deliver` takes the
record; the tokio runtime's callbacks, the admin space, the MCU slot client and the C library over
tokio (`wz-capi-c`) take the same records. There is no trait left to implement: a producer makes a
record, a consumer reads one.

### 3.3 Where it is not generic, and where the typed shell stays

The records are not generic over a storage policy or a view type: every producer converges on one
type per value. The typed shell is the constructor of each record from its producer's own form
(`Sample::as_ref`, `HeldReply::as_ref`, `LentReply::record`, the door's `QueryMarshal` to
`QueryRef`), one body per producer, and `AnswerParts`'s constructors. No `unsafe` is added: every
field is a borrow the checker bounds to the call; the C door's existing conversion of a record to a
`z_loaned_*` pointer is unchanged (no Miri unit is needed for this lane; none is added to
`scripts/lib/verify_plan.py`).

### 3.4 The preset contract

The records carry zenoh-pico's field set (3.2), so the pico preset hands a callback what zenoh-pico
hands it, read the same way. No guarantee is added. The one wz switch that changes a value
(`entity-timestamp-opt-in`: a callback sees a timestamp only where the entity opted in) keeps its
default and its contract; it clears the record's timestamp instead of wrapping the view.

## 4. What it deletes

| value (step) | deletes | api B now | estimate after (api) | client |
|---|---|---:|---:|---:|
| samples (S11.5s) | `SampleView` (55 bodies), `HiddenTimestamp`, `SampleRef::hints` (its `source` view left at S11.1s), `Sample`'s per-field view methods; the copies of `Sample::new`, `as_slice`, `view` the views made | 1,424 + 1,211 of copies | 3 producers' `as_ref` (about 360) | 0, held |
| replies (S11.5r) | `ReplyView` (47 bodies), `HiddenReplyTimestamp` | 1,260 | 3 producers' records (about 450) | 0 |
| queries (S11.5q) | `QueryView` (47 bodies) | 622 | 4 producers' records (about 400) | 0 |
| the answer (S11.4) | `ReplyOut`'s 16 reply shapes | 2,126 | `send` and `send_err` (about 750, against zenoh-pico's 754) | 0 |
| **sum** | | **6,643** | **about 1,960** | **0** |

Net estimate: -3,600 to -5,300 B in the api image (the range is the producers' records at 80 to
180 B each and the share of the 3,745 B of copies the records take with them). Each figure is an
estimate from section 2's readings; the size lane reads the base and each step
on its own commit.

## 5. Boundaries with the lanes that hold the rest

| lane | its seam | this lane |
|---|---|---|
| **D9** (entity relation) | the rows of the session's tables, the kind as a column, the slot map's typed halves, `DeclaredRow` as one word | touches no table, row type or handle. `HeldReply` is a row of the held replies; this lane changes only how a held reply is read (`as_ref()` to `ReplyRef`), not where it lives |
| **D7** (one-body helpers, the collections' untyped core, SCE's interpreter) | drops and helpers in one body; `(base, stride, count)` cores; the codecs' readers (`wz_codecs::reply::ReplyView` is a codec view, not this lane's `reply_sink::ReplyView`) | takes no helper out of line and does not touch a codec. If a D7 commit outlines a value helper (`Sample::new`), this lane's step deletes the body instead |
| **D8** (Rust residue) | the callback a `Copy` record with one `release` (its 2.3); door objects as plain data (D8.5: `QueryMarshal`, `EntityOrder`); `SampleRef`'s and the responder's identity fields (`35122f6536` on `d8-panic-sites`) | the callback cell is D8's. `QueryMarshal`'s ownership is D8.5's; this lane only makes it produce a `QueryRef` instead of implementing `QueryView`. The identity fields land in the records as D8 names them; whichever lands second rebases its field names |
| **D1** (one reader, one dispatch) | `deliver`, `hand_lent_push_held`, `hand_request`, `hand_response`, `drain_query_replies`, the dispatch; D1.9: a queryable's reply written to the face's wire inside the reply call, as zenoh-pico's `_z_send_reply`, and the reply stage's drains (`drain_query_replies`, `drain_declare_replies`, `flush_pending_replies`) and rows deleted | hands D1's bodies a record where they hand a view today; the call sites change, the bodies' structure is D1's. A D1 step that rewrites `deliver` takes `&SampleRef` as it finds it. D1.9 and S11.4 both rewrite `ReplyOut`'s implementor (`QueryResponder`): D1.9 changes WHERE a reply goes (the wire, at the call), S11.4 changes the trait's SURFACE (16 shapes to `send` and `send_err`). Neither changes the other's half. The D1 lane is told before S11.4's code (section 8); landed in either order, the second restates the first's body: S11.4 first leaves D1.9 one `send` body to write through, D1.9 first leaves S11.4 its write-through body to put under `send` |
| **U1** (one session core) | the engine and the session core as one; the port trait | changes the port's value types (`wz_capi_port::query`), not its methods |
| **U2** (doors as data), D3 | the door families, A1 accessors by field kind (`FieldFacts`) | A1 reads a marshal's fields; the marshal is filled from the records. This lane changes what the marshal is filled from, not the accessors |
| **D4** (declarations once) | the declarations' fan-out and their transfer; the Interest's answer, made where the tables are read (`replay::answer_member`: the declarations that meet the Interest, then its `DeclareFinal`) | none. The Interest's answer is not a query's reply: it goes through no `ReplyOut` and no `QueryView`, and its declare-event seam (`DeclView`, `DeclSink`) is not one of this lane's traits. Where the answer is staged and flushed (`drain_declare_replies`, `send_declare_final_reply`) is D1.9's |
| **D5, PO** (the open at build time, the values kept) | where a kept value lives and for how long | a kept value is read through its record; its storage is theirs |
| **mem-provider-1203** (the arena's memory source) | `SessionArena` | none |

Files this lane edits that others also edit: `wz-session-core` `sink.rs`, `sample.rs`,
`reply_sink.rs`, `query_sink.rs`, `query.rs`, `reply_hold.rs`, `reply/in_place.rs`,
`query/in_place.rs`, `timestamp_visibility.rs` (D8 and U1 have commits on `query.rs` and
`sink.rs` not yet on main); `wz-capi-coop` `engine.rs` and `engine/direct.rs` call sites (D1, U1,
D9); `wz-capi-pico` `query.rs`, `get.rs`, `pubsub.rs` (U2, D8). The consumers outside the pico
image that take a record where they take a view today, by references to the four traits:
`wz-runtime-tokio` 285 in 30 files, `wz-capi-core` 120 in 10, `wz-capi-c` 65 in 7, `wz-ext-pubsub`
43 in 8, `wz-admin` 43 in 3, `wz-session-mcu` 42 in 8, `wz-capi-port` 37 in 4, `wz-zenoh` 30 in 2,
`wz-ap-demo` 29 in 4, `wz-integration-tests` 16 in 11, `wz-rest` 10 in 4, and seven crates with
fewer; with `wz-session-core` (462 in 42) and `wz-capi-coop` (278 in 40), 1,541 references in 188
files.

## 6. Targets by case

| case | ruler | target | floor |
|---|---|---:|---:|
| `pico-api-coop-nostd` | function bytes (size ledger) and loaded bytes | -3,600 to -5,300 | -3,000 |
| `pico-client-coop-nostd` | the same | 0 | not above the base |
| `pico-client-coop-nostd-on-use`, `pico-peer-coop` | the same | not graded by this lane | not above the base |
| zenoh-pico's own cases | | unchanged | |

## 7. Acceptance, fixed before code

| row | read by | holds |
|---|---|---|
| A1 api | the size lane at the lane's last commit against its base | at or under the floor of section 6 |
| A2 client | the same | not above the base |
| A3 one path | `nm -C` of the api twin; the source tree | no body named `<_ as wz_session_core::sink::SampleView>`, `reply_sink::ReplyView` or `query_sink::QueryView`; `ReplyOut` has `send` and `send_err` and no other reply method; no `pub trait SampleView`, `ReplyView` or `QueryView` in the tree; no `impl` of them in any crate. The old path does not stay beside the new |
| A4 receive Ir | the subscriber cells (8 B over TCP, 8 B over multicast, 4,000 B over TCP) and the get cells (op, peer), one host | not higher than the base |
| A5 plain data | the records' declarations | `SampleRef`, `ReplyRef`, `QueryRef`, `AnswerParts` and `ErrParts` derive `Copy`, which the compiler refuses a type with drop glue (`SampleRef` holds today the owned hints' cells and the view it was read off, which leave); `size_of::<SampleRef>()` not above today's |
| A6 features | `cargo check` and `clippy --all-targets -D warnings`, one crate per command | `wz-session-core` with and without `alloc`, `storage-profile`, `pubsub-ts-stack`, `codec-request`; `wz-capi-coop` with each of `queryable`, `query`, `liveliness` off; every consumer crate of section 5 with its default features |
| A7 contract | each record's unit tests | a record made from each producer reads the producer's every field; a hidden timestamp reads `None` and every other field unchanged; each of `ReplyOut`'s former shapes, as a `AnswerParts`, writes the reply the shape wrote (the existing reply tests restated over `send`) |

## 8. Steps

The order is the coordinator's (2026-12-03): the records first, with no reader changed; the
readers moved after U1 lands, one bundle of crates a step, so each step is small and lands alone
and the surface it shares with another lane is one bundle's; the answer after the D1 lane is told;
the traits last. A reader moves by reading the record (`ReplyRef::of(view)`, and `SampleRef::of`,
`QueryRef::of`) where it asks the view today, so no trait changes until every reader reads
records; then each trait's switch is one mechanical commit across the crates (the handler's
parameter becomes the record, the `of` line leaves). The acceptance of section 7 is read once,
when the last step lands.

| step | what | lands alone | tests it adds or restates |
|---|---|---|---|
| S11.0 | `value_records::{ReplyRef, QueryRef}`, `Copy` records of zenoh-pico's field sets, each with `of(view)`; `SampleRef` is the sample's already. No reader or producer changes, so no image links them | yes, now | `a_reply_record_holds_every_field_its_view_hands`, `a_reply_records_encoding_is_the_one_of_its_arm`, `a_reply_records_timestamp_is_read_where_it_lies_or_off_the_hint`, `a_borrowed_reply_reads_into_its_record`, `a_query_record_holds_every_field_its_view_hands`, `a_proven_querys_record_holds_its_requester_and_its_encodings_parts` |
| S11.1s, S11.1r, S11.1q | `wz-session-core`'s own keepers, one value a step: the readers that copy every field of a value. Samples: `Sample::from_record` keeps a record (`from_view` reads the view into one), and `SampleRef` names the storage its payload and attachment lie in and the timestamp stack as fields, in place of the view it was read off. Replies: `InboundReply::from_record`, the hold's row (`HeldReply::fill`) and the round's place read the record; a Del's record carries no encoding. Queries: the round's place reads the record. An owned hint a keeper keeps is made from the record's parts. A reader that reads a field or two, or hands the value on (the dispatchers, the switchboard, the lifecycle answer), changes with its trait at S11.5 | after U1 | `a_kept_sample_holds_every_part_of_its_record`, `a_kept_del_is_a_del`, `a_kept_sample_shares_what_its_record_names_shared`, `a_kept_reply_holds_every_part_of_its_record`; the keepers' existing tests, unchanged, pass over the record |
| S11.2 | the pico image's crates: `wz-capi-coop` (278 in 40), `wz-capi-port` (37 in 4), `wz-capi-pico` (61 in 7) | after S11.1 | as S11.1 |
| S11.3a to S11.3e | the rest, one bundle a step: `wz-ext-pubsub` (43 in 8); `wz-session-mcu`, `wz-session-lwip`, `wz-mesh-client` (46); `wz-runtime-tokio` (285 in 30); `wz-capi-core`, `wz-capi-c` (185 in 17); `wz-zenoh`, `wz-admin`, `wz-rest`, `wz-storage`, `wz-ap-demo`, `wz-e2e-queryable`, `wz-fuzz`, `wz-tls-mbedtls`, `wz-integration-tests` (the remainder). Moved: the advanced cache's ring; the offload lane's capture and the staged query (`wz-runtime-tokio`); `SampleMeta` and the reply and query marshals (`wz-capi-c`); the API's sample, reply and query (`wz-zenoh`); the REST reply row and event; the storage's capture. `EncodingHint::of` makes the hint a keeper keeps from a record's parts. Left for S11.5, each a partial reader: the kept marshal's reload (`wz-capi-c`; a view whose key is the last one's need not hand one, and a record holds the key), `hold_query`, the aligner's `retrieved_value` and the demo's log lines. The bundles of `wz-session-mcu`, `wz-session-lwip`, `wz-mesh-client`, `wz-capi-coop`, `wz-capi-port`, `wz-capi-core`, `wz-admin`, `wz-e2e-queryable`, `wz-fuzz`, `wz-tls-mbedtls` and `wz-integration-tests` hold no keeper | after S11.1; independent of each other | as S11.1, and per keeper a test of the parts it holds with no hint built over them |
| S11.4 | the answer: `ReplyOut::send(AnswerParts)` and `send_err(ErrParts)`; the 16 shapes become constructors of the parts and leave the trait. `AnswerParts` is today's `ReplyMeta` (the per-reply metadata already gathered in one value) with the key, the payload and the kind, its timestamp as parts, under no allocator. The D1 lane is told before its code. Landed in two commits: the trait's two operations and every implementor writing them, then every caller on a constructor and the shapes gone, with `QueryResponder`'s own `send_reply` forms. The record is `query_sink::AnswerParts`, not `ReplyParts`, which `reply_stage` already names for the staged reply. `ReplyMeta` stays as the gathered metadata the C doors hand over, read by `AnswerParts::keyed_meta`; a build without `query-reply-err` drops an `ErrParts` as it dropped `reply_err`'s arguments | after S11.3 | `each_plain_answer_is_its_key_and_body_and_asks_for_a_stamp`, `an_answer_carries_the_metadata_its_constructor_names_and_no_other`, `a_meta_answer_carries_its_metadata_and_its_del_drops_only_the_encoding`, `an_err_names_an_encoding_only_with_its_id`, `a_keyed_answer_reaches_a_sink_that_writes_only_send_with_its_key`; `a_reply_past_the_querys_key_is_refused` over every keyed constructor |
| S11.5s, S11.5r, S11.5q | each trait's switch: every producer builds its record (`Sample::as_ref`, the held and lent replies', the dispatcher's query), every handler takes the record, `SampleView`, `ReplyView`, `QueryView`, the `of` readers, `HiddenTimestamp` and `HiddenReplyTimestamp` leave; `BorrowedReply`, `BorrowedQuery` and `SharedQuery` are the records. Queries landed first: `query_sink::QueryRef` is the record, `QueryRef::new(rid, keyexpr, qos)` makes one that carries nothing else, and `BorrowedQuery`, `SharedQuery` and `ProvenQuery` became literals of it (the proven zid is its `requester`). A producer that keeps a query hands its `record()`: the routed Request's view, the round's held query, the pinned query, the C ABIs' marshals, the session's own get and the tokio runtime's deferred query, which now keeps the requester the dispatcher saw. Replies came second: `reply_sink::ReplyRef` is the record, `ReplyRef::new(rid, keyexpr, kind, payload)` makes one that carries nothing else, a reply's encoding is the one of its arm (none for a Del), and the hidden timestamp is `ReplyRef::without_timestamp`. `BorrowedReply`, `HiddenReplyTimestamp`, `LinkedReply` and `LinkedQuery` left, and `value_records` and `link_peer` with them: an engine states a message's link peer in the record's field. A producer that holds a reply hands its `record()`: the wire's `InboundReply`, the lent Response, the held reply of a consolidating get, the round's held reply and the session's own queryable's answer. Samples came last: `sink::SampleRef` is the record every sink takes (`SampleSink::deliver(&SampleRef)`, `deliver_ref` gone), `SampleRef::new(keyexpr, payload, kind, reliability)` makes one that carries nothing else, and `BorrowedSample` became literals of it. The owned `Sample` hands `record()`, which names its payload and attachment as shared values; a plain `Put` of a frame hands `PlainSample::record()`, which names its range of the frame and what it says of itself (`frame`, `key_unchanged`, `plain`), read in one call by `plain_facts`. The hidden timestamp is `SampleRef::without_timestamp`; the owned hints a keeper wants are made from the parts (`timestamp_hint`, `encoding_hint`), so the hints the record built once and `once_built` left. An engine states the link peer and the payload's cell by struct update of the record | after S11.4; the lane is judged at the last | `a_hidden_timestamp_clears_only_the_timestamp`; `a_routed_querys_record_is_what_its_request_carries`, `a_staged_query_keeps_every_part_and_the_encoding_read_in_the_frame`, `a_staged_query_of_a_link_that_proved_nobody_names_no_requester`; `a_record_that_states_its_stamp_as_parts_is_ordered_and_kept_by_it`, `a_reply_without_its_timestamp_keeps_what_is_not_the_timestamp`, `from_record_is_lossless_for_a_built_reply_attachment`, and with `link-peer` `a_reply_record_carries_the_link_peer_its_engine_states`, `a_reply_with_its_timestamp_hidden_keeps_its_link_peer`, `a_held_reply_keeps_its_link_peer`, `a_query_record_carries_the_link_peer_its_engine_states`; `a_sample_without_its_timestamp_keeps_every_other_part`, `a_records_owned_hints_are_made_from_its_parts`, `the_record_of_an_owned_sample_shares_its_payload_and_attachment`, `a_plain_samples_record_names_its_range_of_the_frame`, `a_plain_sample_answers_its_facts_in_one_call`; A3's tree check |

The lane is judged when the last S11.5 step lands (the owner's rule: the replacement is judged
complete, a step need not fall on its own). A step that reads larger is still kept only if the
finished replacement is what removes the bytes, and is named so in its report.

## 9. What this note does not claim

- The brief's -15 to -25 KB: sections 1 and 2 place it. This lane's own seam is about 3.6 to 5.3
  KB; the rest of the 83.6 KB is in the lanes of section 1.3, and 6.5 KB is in no lane and has no
  seam a design could take as one (about 300 bodies, none over 325 B).
- That the records lower the receive's instructions. A4 holds that they do not raise them; the
  plain C subscriber already reads `SampleRef` by field, and the paths that change are the advanced
  subscriber's, the get's and the queryable's.
- The per-step estimates of section 4: the producers' bodies are estimated, not read.
- The classification of 1.3: by body name, so a body that serves two lanes is counted once, under
  the first rule that names it.

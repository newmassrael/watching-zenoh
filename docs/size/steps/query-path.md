# The query path: each query job one record from the door to the wire (replacement query-path)

Kind: a structural replacement, `query-path` (`QP`), of the doors' query, get and reply jobs in the
api image (`pico-api-coop-nostd`) together with the seam they cross into the core. It supersedes
the door-only design `door-query` (branch `door-query-1218`, not landed), whose two measured steps
showed that rearranging the door's half alone moves bytes and deletes none: `754976c949` measured
api +160, pdef +352, nostd 0, and the put's shared cold path `4d2f6adbed` api +32, pdef +224,
nostd -112, each against its merge base (section 5.3). Its rows are `QP-1` to `QP-4` of
`deploy/size-steps/register/`; `QP-1`, `QP-2` and `QP-4` are written with the engine's half of
the replacement `GQ` (`one-get-method.md`), whose order (`GetOrder`) is the record `QP-1` writes.

Every wz figure is a whole body's linked bytes in the symbol receipts of `c03dafc88c` (the merge
base of `door-query-1218`, 2026-12-18), api and pdef; nostd links none of them (the client builds
no get and no query door). zenoh-pico's figures are the explain reports' of zenoh-pico
`6a881c21dad1` read in `one-get-method.md` section 1 and in the doors-by-job reading
(`docs/size/readings/doors-by-job.md` 3.1). The ship image was not read.

## 1. zenoh-pico's same work

Read line by line, each of zenoh-pico's jobs is one call whose arguments are the record:

- **J1, a get asked** (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_get_with_parameters_substr(`):
  the closure taken and nulled at its source; the options copied by value, or the defaults; the
  default timeout; the unstable pair read; the QoS byte made (`_z_n_qos_make`); the destination
  read; one call of `_z_query` with every value as an argument; the moved parts dropped. A
  querier's get (`z_querier_get_with_parameters_substr(`) is the same with the querier's kept
  fields for the options' shape, its session upgraded and its write filter read. `_z_query`
  (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_query(`) checks the parameters,
  counts the Finals, copies the key, resolves the consolidation and `_anyke`, registers the record
  field by field and sends one message: the key's form, the session's state and the request's parts
  are the issue's, not the door's.
- **J2, a reply handed**: `_z_trigger_query_reply_partial_inner` builds the `_z_reply_t` once and
  calls the closure with it (`vendor/zenoh-pico/src/session/query.c` @
  `_z_trigger_query_reply_partial_inner(`); `z_reply_ok` reads the sample inside it.
- **J3, a query kept**: the query is a counted object of the dispatch, so keeping it is a count
  (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_query_take_from_loaned(`).
- **J4, a reply sent**: each door reads its options into locals and calls `_z_send_reply` once
  (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t _z_query_reply_sample(`).
- **J5, a reply kept**: a value copy (`vendor/zenoh-pico/src/net/reply.c` @ `_z_reply_data_copy(`).

| job | zenoh-pico bodies | bytes (api) |
|---|---|---:|
| J1 | `z_get` 69, `z_get_with_parameters_substr` 335, `z_querier_get` 67, `z_querier_get_with_parameters_substr` 624 | 1,095 |
| J1's issue | `_z_query` 1,061 and what it calls (`one-get-method.md` section 1) | 2,863 |
| J2 | the hand of `_z_trigger_query_reply_partial_inner` 375, `z_closure_reply_call` 25 | 400 |
| J3 | `z_query_take_from_loaned` 393, `z_query_clone`, `z_query_drop`, `z_query_take` 181 | 574 |
| J4 | `z_query_reply` 278, `_z_query_reply_sample` 254, `z_query_reply_del` 246, `z_query_reply_err` 214 | 992 |
| J4's send | `_z_send_reply` 489, `_z_send_reply_err` 151 | 640 |
| J5 | `z_reply_take`, `_z_reply_data_copy`, `z_reply_clone`, `z_reply_drop` | 334 |
| doors | J1 to J5 | 3,395 |

## 2. wz's bodies of the area

| job | body | api | pdef |
|---|---|---:|---:|
| J1 | `get::get_family` | 1,314 | 1,188 |
| | `Getting::ask` | 1,513 | 1,458 |
| | `get::session_get` | 833 | 796 |
| | `canonized_then::<i8, session_get::{closure#0}>` | 508 | 493 |
| | `GetMoved::of`, `GetShape::of` | 500 | 456 |
| | `GET_MOVED`, `QUERIER_GET_MOVED`, `LIVELINESS_GET_MOVED`, `GET_SHAPE`, `QUERIER_SHAPE` | 352 | 304 |
| | the get doors | 335 | 335 |
| | **J1** | **5,355** | **5,030** |
| J2 | `RowRecord<PicoReply, GetShown>::hand` (`lend_parts` inlined) | 890 | 730 |
| | `get::hand_reply::{closure#0}` (`ReplyMarshal::sample_of`, `ReplyMarshal::lent`) | 856 | 735 |
| | `lend_parts::{closure#1}` and its shim | 51 | 0 |
| | **J2** | **1,797** | **1,465** |
| J3 | `z_owned_query_t::keep_copy` (`escaped_parts`, `write_deferred_copy`, `clone_query_marshal`, `bind`) | 1,627 | 1,601 |
| | `drop_in_place::<QueryMarshal>`, `free_query_marshal`, the three doors | 284 | 279 |
| | **J3** | **1,911** | **1,880** |
| J4 | `QueryMarshal::reply` (the core's responder inlined) | 1,022 | 2,551 |
| | `query::take_reply` | 627 | 627 |
| | `query::send_reply` | 496 | 496 |
| | the three doors | 82 | 82 |
| | **J4** | **2,227** | **3,756** |
| J5 | `z_owned_reply_t::keep_copy`, `KeptReply`'s drop, `free_reply_marshal` | 369 | 326 |
| | **the doors** | **11,659** | **12,457** |

The engine's half these jobs cross into (`one-get-method.md` section 1, api): the issue 9,759
(`Session::get_on` 8,321 with what it inlines), the reply 5,804 (`Session::hand_reply` 2,131 among
it), the end 3,068. `bytes::lend_runs` (1,549 api, 1,071 pdef) lends J2's parts and one advanced
door's; it stays while the advanced door calls it.

## 3. The structural cause

zenoh-pico's door writes the arguments of one call; the issue does the rest once. wz's door
describes each job to the core in a form of its own, and the core reads that form into another:

- **J1**: the door reads the session, the key, its gate, its canon form and its wire form
  (`session_get`), the session's life and whether a link is up, the write filter, the options'
  moved parts through a table (`GetMoved::of`) and their shape through another (`GetShape::of`),
  composes the request's parts (`QueryParts`: `_anyke`, the consolidation, the target, the QoS,
  the value), and hands the core `GetAsk` over `QueryAsk`, which the engine reads into `GetAsked`,
  `PendingGetAsk` and `GetBy` (`one-get-method.md` 3.2, Q1). Everything zenoh-pico's `_z_query`
  does in its lines 545-578 (268 B) is done by the door before the core is reached, and the core's
  issue is still the body that decides. `door-query`'s DQ-1 made the door one body (`ask`) and
  measured api +160: the door's half of a seam cannot delete the seam's record, and the record
  decides what both halves write.
- **J2**: the engine reads a Response into a `ReplyRef` of runs (`Session::hand_reply`), the
  row's callback lays the runs whole (`lend_parts` over `lend_runs`), reshapes them into a
  `SampleRef` (`sample_of`), then into a `ReplyMarshal` (`lent`). A subscriber's sample is
  handed by one body (`pubsub::marshal_sample`) as a view of the `SampleRef` the engine read, with
  nothing reshaped.
- **J3**: a kept query copies the marshal bit by bit and corrects every field that holds or lends
  (`write_deferred_copy`), after laying its bytes (`escaped_parts`), then binds its views again.
- **J4**: what the door was moved is taken into a `PendingReply` in one frame (`take_reply`),
  passed by value to another (`send_reply`), and reshaped into the core's `QueryAnswer`.

## 4. The structure

One form: **each job is one record, written once by the door that is called, in the shape the core
reads it, and read where it lies.** The record is the core's; the door adds no form of its own.

- **A get is the core's order** (`QP-1`, with `GQ-1`): each door writes `GetOrder` on its frame
  from its options as zenoh-pico writes `_z_query`'s arguments: the key as the program lent it,
  the parameters, the moved payload, encoding, attachment, source info and token taken into it,
  the shape (target, consolidation mode, timeout, accept, QoS, destination) read from the options
  or, for a querier, from the querier's kept order, and the closure. The core's issue
  (`SessionTables::issue_get`) does what `_z_query` does: the session's life and the write
  filter, the key's gate, canon form and wire form (one cold room in the core for a key not in
  canon form, for the get and the put alike), `_anyke` and the consolidation, the row, the legs,
  and the callback's one door back on every refusal. `GetAsk`, `GetOf`, `QueryAsk` as a record
  the door writes, `GetAsked`, `PendingGetAsk` and `GetBy` go.
- **A reply is handed as a sample is** (`QP-2`): a get's callback is told whether it shows the
  timestamp, as a subscriber's is, so the engine hands the reply once, as it lies, and the C
  marshal hides the timestamp rather than the engine copying the reply without it; the reply's
  sample is viewed through the one out-of-line body a subscriber's is (`SampleMarshal::viewing`).
  The get's second inlined hand, its `ReplyRef::without_timestamp` copy and the inlined view go.
  Reading a Response into a `SampleRef` was weighed and not taken: a `SampleRef` whose payload
  is a run would add a lend to every subscriber, and the reply's attachment and schema, runs
  under `advanced-cache`, still need `lend_runs` (shared with the advanced subscriber's held
  sample), so it deletes no more than this form (line table of 2026-12-18: J2's 1,797 B are
  `RowRecord<PicoReply>::hand` 890, `hand_reply::{closure#0}` 856, `lend_parts::{closure#1}` 46
  and a shim of 5).
- **A kept query is one copy** (`QP-3`): the bytes laid once into one block of the pools, and the
  marshal written by the dispatch's own constructor over the block's view, where it stays: one
  out-of-line body (`QueryMarshal::write_at`) writes the dispatch's marshal in its frame and a
  kept copy in its slot, and binds each there. `write_deferred_copy`, the copy's `bind` and
  `clone_query_marshal`'s rebinding go.
- **A reply is the core's answer** (`QP-4`, with `GQ-6`): each reply door reads its options and
  what it was moved straight into `QueryAnswer` on its frame and calls the responder once.
  `take_reply`, `PendingReply` and `answer_of` go; `send_reply` stays as the three doors' one
  body, as `_z_send_reply` is zenoh-pico's.

What goes, whole, by step (api / pdef, section 2's bodies), and what each step writes in their
place, read from the line table of `QP-1`'s experiment (`3f9a22d68f`, pico-api-coop-nostd):

| step | deletes | deleted, api | written, api | saving, api | pdef |
|---|---|---:|---:|---:|---:|
| QP-1 | `get_family`, `Getting::ask`, `session_get`, `canonized_then`'s copies for the get and the put, `querier::get_through`, `liveliness::get_tokens`, `GetSource`, `GetFor`, `Asks`, `IssueGet`, `fan_get`, `fan_get_told` | 4,942 | 2,650 to 3,350 | 1,600 to 2,300 | measured at the step |
| QP-2 | the get's second inlined hand and its `ReplyRef::without_timestamp` copy, the view inlined in `hand_reply::{closure#0}` | 600 to 900 of J2's 1,797 | 0 | 600 to 900 | about 600 |
| QP-3 | `write_deferred_copy`, `clone_query_marshal`'s rebinding, the copy's `bind` | about 600 of `keep_copy` | 0 | about 600 | about 600 |
| QP-4 | `take_reply`, `answer_of`, `PendingReply`, and `send_reply` rewritten over them | 1,123 | 0 | 1,123 | 1,123 |

`QP-1`'s written bodies: `order_get` 2,158 with `z_get` alone on it (1,367 of its own lines: the
request's parts, the shape, the key's form and the order, as zenoh-pico's door writes
`_z_query`'s arguments; the rest the key, encoding and callback readers inlined into it), 300 to
700 more for the six other doors' arms, and the engine's reading of the session's life and the
key's form, `issue_get` 428 and `issue_canonized` 132. The door does not shrink to section 3's
1,300: what it keeps is the writing of the request, which zenoh-pico's door does too.

Target per job, api: J1 at or under 3,350 with the engine's reading (zenoh-pico 1,095 and
`_z_query`'s 268), J2 900 to 1,200 (400), J3 700 (574), J4 1,100 (992), J5 as it is (369 against
334): the doors save about 4,400 to 4,700 of their 11,659, against section 3's 7,690. The core's
issue, `get_on` (7,983, of which `ask_legs` 2,255), is not the doors' and no step here changes it;
it is a replacement of its own (`get-issue.md`). nostd, the client and the peer: 0, none of it
linked. Each step's measured experiment replaces these before the step lands.

## 5. Completion proof

### 5.1 What completion deletes

The doors' bodies of section 2, 11,659 api and 12,457 pdef, of which the steps delete about 7,400
to 7,700 api (QP-1 4,942, QP-2 600 to 900, QP-3 about 600, QP-4 1,123) and write the bodies of
section 4 in their place, about 2,650 to 3,350 of them `QP-1`'s: a saving of about 4,400 to 4,700.
nostd 0; ship not read.

### 5.2 Each step's experiment

| step | experiment | deleted, api | nostd | pdef | api | ship | RAM |
|---|---|---:|---:|---:|---:|---:|---:|
| QP-1 | `z_get` alone writing `GetOrder` into the engine's issue, the other get doors left on the old path (`3f9a22d68f`, against its merge-base; nothing deleted yet) | 0 | 0 | +1,968 | +2,672 | | 0 |
| QP-2 | a reply handed once, told whether it shows the timestamp | 600 to 900 | | | | | |
| QP-3 | `z_query_take_from_loaned` as one copy | about 600 | | | | | |
| QP-4 | `z_query_reply` writing `QueryAnswer` | 1,123 | | | | | |

A step lands when its experiment, its new bodies against the bodies it deletes, measured on the
four images, reads toward its job's target; the replacement is judged finished: the doors at or
under section 4's targets, no old body beside its new one, RAM not grown.

### 5.3 Why the door-only design is not taken

`door-query`'s DQ-1 kept `GetAsk` and `QueryAsk` and moved the door's reading into one body:
`75662b0a45` api +576, pdef +752; `8c452456f9` api +160, pdef +384; `754976c949` api +160,
pdef +352; nostd 0 and RAM 0 throughout. Its symbols (`get::ask` 1,801 for `Getting::ask`'s
1,513 and `session_get`'s 833, `get_family` +544, `ask_canonized` 402 for
`canonized_then::<session_get>`'s 508, `write_filter_holds_back` 268 out of line) show the
door's reading moved, not deleted. The put's shared cold path `4d2f6adbed` (api +32, pdef +224,
nostd -112) took `canonized_then::<send_on_session>`'s 331 into `send_keyed` 252 and
`send_canonized` 205. `QP-1` puts the key's canon form in the core's issue once, for the get and
the put, so neither branch is kept: both are abandoned when `QP-1`'s experiment reads toward its
target.

## 6. Steps

Each step deletes its old path whole in the commit that writes the new one, and keeps every test
green.

| step | structure | written with | held by |
|---|---|---|---|
| QP-1 | a get the core's order, written by its door | `GQ-1` | `a_get_from_a_querier_and_from_a_session_adopt_alike`, `a_get_adopts_its_closure_before_a_refusal_for_room` (`get.rs`), `a_get_through_a_querier_let_go_of_is_refused_as_closed` (`vacated_entities.rs`), the canon-form tests of `keyexpr.rs`, `tests/get.rs` |
| QP-2 | a reply handed as a sample is | `GQ`'s `hand_reply` | the reply accessor tests of `get.rs`, `local_query.rs`; the timestamp shown only when told (`get.rs`, the port's `query.rs`) |
| QP-3 | a kept query one copy | | the kept-query tests of `query.rs` |
| QP-4 | a reply the core's answer | `GQ-6` | the reply tests of `query.rs`; a test that each door consumes what it was moved on every refusal |

`QP-1`, `QP-2` and `QP-4` change both halves of a seam, the doors' (lane `door-query`) and the
engine's (`GQ`, lane `perf-tx`): each is one step on one branch, written by the lane the
coordinator assigns it to, so that no record of the seam is kept for one half's sake.

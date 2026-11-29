# Twin lane (twin-query): `query` and `queryable` against zenoh-pico in the API twin

The per-feature reading of the API twin `pico-api-coop-nostd` (`scripts/lib/size_ledger_gate.py
--per-feature`, tree `cd4e64b41a`, zenoh-pico `6a881c21dad1`, cc 13.3.0, cmake 4.4.2,
2026-11-28) steps the twin up from `pico-client-coop-nostd` one feature at a time. After the
transports, `query` and `queryable` cost wz the most over zenoh-pico. This note reads where their
excess lies, says what of it is the codec's and why, states the structure that takes the codec's
share out, and records each step with what its tests hold. `docs/c-abi-migration/feat-query.md`
is the lane before this one (Q1 to Q7); its rows are not repeated here.

## 1. The reading

| area | `query` wz | zenoh-pico | excess | `queryable` wz | zenoh-pico | excess |
|---|---:|---:|---:|---:|---:|---:|
| sessions | +24,976 | +5,298 | +19,678 | +19,972 | +7,121 | +12,851 |
| doors | +13,050 | +2,133 | +10,917 | +9,940 | +1,828 | +8,112 |
| codec | +17,652 | +86 | +17,566 | +6,133 | +29 | +6,104 |
| driver | +3,171 | +75 | +3,096 | +668 | 0 | +668 |
| language | +3,000 | +983 | +2,017 | +855 | +611 | +244 |
| transport | +1,169 | 0 | +1,169 | +607 | 0 | +607 |
| keyexpr | +95 | +129 | -34 | +1,637 | +198 | +1,439 |
| total | +63,113 | +8,704 | +54,409 | +39,812 | +9,787 | +30,025 |

The bodies below are read by symbol (`nm -C -S`) on the libraries the run shipped for each step
(`pico-client-coop-nostd+5` before `query`, `+6` after it, `+7` after `queryable`) and on the
full case's library: +63,988 and +40,096 by symbol for the two steps, within 1.4 % of the ledger.

zenoh-pico's Request and Response codecs are in its base: `_z_request_encode`, `_z_query_encode`,
the Response, Reply, Err and ResponseFinal decoders and encoders are compiled whatever
`Z_FEATURE_QUERY` and `Z_FEATURE_QUERYABLE` say (feat-query section 1), so its two steps add 86
and 29 bytes of codec. The fair pair of wz's query codec is those four codecs of its base: 5,065
bytes (Request encode 1,403, Request decode 1,210, Response decode 1,184, Response encode 1,268).
The client case's codec wins (0.85) because no message of it is a query's.

## 2. The codec half

What the full case links of the query's codec, by body:

| part | bodies | bytes |
|---|---|---:|
| the reply's writer (`lent_response`) | `write_window` 2,217 (the layout over a window), `encode_tx` 2,119 (the layout over a sink in turn, inlined), `direct_len` 1,731, `IdentityBody::new` 477, `new` 418, `direct_bounds` 410, `write_chain` over the window 334 and over the sink 233, `Window::vle` 275 | 8,214 |
| the get's writer (`lent_request`) | `encode::<TxSink>` 1,306, `encoded_len` 957, `checked_body` 664, `measured` 453, `write_body::<TxSink>` 319 | 3,699 |
| the Response's reader | `read_response` 1,821, `read_put::<InPlace>` 1,249, `read_chain::<InPlace>` 782, `read_response_final` 660, `ErrView::decode_into` 568, `read_del`'s walk 294, the lend arms 394, `read_chain::<PushExts>` +242 | 6,010 |
| the Request's reader | `read_request` 1,257, `QueryExtEntryView::read_with` 864, `QueryView::read_with` 683, `judge_entries` 302, the lend arm 199, `walk_chain` 132 | 3,437 |
| the Final's writer | `ResponseFinalOf::write_wire` | 182 |
| total | | 21,542 |

The cause, read in the code:

- **The reply is laid out three times.** `ResponseWriter::write_layout` is generic over its output
  (`LayoutOut`), so it is compiled once for the window a slot lends (`write_window`) and once for
  a sink written in turn (`SinkOut`, inlined into `encode_tx`, for a buffer that hands out no
  window: the fragment window of `transport-fragmentation`, which the twin has). Its count,
  `direct_len`, states the same layout a third time, field by field, and has to be kept equal to
  it by the tests. The responder's and the source info's identity bodies are written by a codec
  sink of their own (`SliceSink`) into a list copied once more (`heapless::Vec::from_slice`).
- **The get is written a field at a time through the transmit sink** (`encode::<TxSink>`: each
  byte a call through the buffer's table) and counted a second time field by field
  (`encoded_len`), its body extensions' lengths a third (`measured`).
- **The readers' bodies are the Push's, instantiated over a sink of their own** (`InPlace`), so
  `read_put`, `read_chain` and `read_del` are compiled beside the Push's instances. Q5 kept them
  apart on purpose: the Push's instances have one caller each and are inlined into its read, and
  folding the reply's onto them makes the Push's `read_put` a shared body out of line on the
  subscriber's receive, which the bound on receive Ir refuses. Not a step of this lane.
- **The owned forms the query step links** (`ItemBody::write_wire` +1,368, `QueryWire::write_source`
  over `Heap` 1,042, `set_z64_ext` over `Heap` 619, the owned Del, Reply and Response envelopes
  and their drops, about 4,700) are reached by the group stage's owned item path in a build with
  `query` and without `queryable`; the `queryable` step's library has none of them (its diff
  takes them out), nor has the full case. No case of the ledger asks without answering, so they
  are no step of this lane; a preset that asks only meets them.

### 2.1 The structure: one layout of a lent message

zenoh-pico writes each message once, into its `_z_wbuf_t`, and counts nothing first. wz's
transmit buffer can lend a window (a slot: `TxBuf::reserve_rest`, `TxBuf::reserve`) or take bytes
in turn (the fragment window, a count of a transmit buffer), so a lent writer meets three places.
The textbook form of that is one layout over one non-generic output that knows the three places,
a thin wrapper per caller (P5 of `docs/c-abi-architecture.md`: a non-generic core and thin typed
wrappers), and the count of a message is the layout run into nothing:

- `lent_layout::Layout` (new): `window` (a window, front to back), `in_turn` (the codec's sink,
  `&mut dyn SceSink<Error = CodecError>`, one table for every sink) and `count` (nothing written,
  each byte counted, saturated). A store that finds its room in the window is a copy and nothing
  else; every other store (past the window, into the sink, counted) is one cold call out of line
  (`past`), so the window's path is the stores it was. `vle` is the codec runtime's VLE, out of
  line as `Window::vle` was; `zbuf_entry` is a ZBuf extension entry with its chain flag.
- A writer lays its message out once (`write_layout(&self, out: &mut Layout)`, out of line): its
  count is `Layout::count` over it, its window `Layout::window`, its windowless buffer
  `Layout::in_turn`. No count is stated field by field beside the layout.

The size ledger places `wz_session_core::lent_layout` in the codec area, as it places
`lent_response` and `lent_request` (`deploy/size_ledger.json`). The inline-copies families of
the window's stores move from `wz_session_core::lent_response::{byte, bytes, store}` to
`wz_session_core::lent_layout::{byte, bytes}`, fewer copies than before (one layout where there
were two); the reading that lands the step sets their rows (`deploy/inline_copies.json`).

### 2.2 Steps

| step | change | bytes, expected | client case | receive Ir | held by |
|---|---|---|---|---|---|
| T1 | the reply's writer on `Layout`: one `write_layout` for the window, the sink in turn and the count; `direct_len` is the layout counted; `encode` takes the codec's sink as one table; the identity bodies laid out in an array of their own | `queryable` step -2,800 to -3,800 (`direct_len` 1,731, the in-turn copy of the layout about 1,900 with its `write_chain` 233, `IdentityBody`'s sink and list about 250, less `past` and the three places' entry, about 300); the full case and `pico-client-coop-query` the same | 0: no `codec-response` | 0: nothing of a receive is touched; a reply into a slot is the same stores, and a count is the layout run into nothing where it was a sum | `lent_layout::tests` (the window refuses a wrong measure and is not overrun, the VLE at every width, the entry's chain flag, the sink's first refusal, the saturated count, each laid out alike in the three places); `lent_response::tests` as before (every reply shape against the codec's encoder and the owned path, the count against the bytes) and `a_buffer_that_hands_out_no_window_is_written_in_turn` |
| T2 | the get's writer on `Layout`: one `write_layout`, its count the layout counted, an `encode_tx` that stores a get in the window a slot lends | `query` step -500 to -1,100 (`encoded_len` 957 and the transmit sink's call per field, less the window's stores inline) | 0: no `codec-request` | 0 | `lent_request::tests` (every get against the owned builder, the count against the bytes, the refusals) |

## 3. The sessions and doors halves

What the two steps add outside the codec, the largest bodies (by symbol, step libraries):

| step | body | bytes | what it is |
|---|---|---:|---|
| `query` | `get::issue_get` | 7,121 | the get's door: the options' readers, the key's resolution and the fan-out over the faces in one body |
| `query` | `CoopEngine::hand_lent_reply` | 3,491 | a reply read where it lies handed to its get's leg |
| `query` | `RemoteQueryableTable::dispatch_iteration_event_with_local` | 3,080 | the asking build keeps its peers' queryables (the querier's matching) |
| `query` | `Registry::admit_reply` | 2,774 | a reply's admission against its pending get |
| `query` | `deliver`'s closure (growth) | 1,806 | the replies' arm of the delivery |
| `query` | `get_inner`, `z_querier_get_with_parameters_substr`, `z_declare_querier`, `free_querier` | 5,704 | the querier's doors |
| `query` | `hold_leg`, `make_get_call`, `leg_callback`, `end_leg`, `forget_unsent_leg`, `begin_get`, `retire_get` | 4,704 | the legs of a get (feat-query O1) |
| `queryable` | `Registry::new` (growth) | 4,411 | the registry's tables made at open, the queryables' among them |
| `queryable` | `query::declare_queryable_in` | 2,972 | the queryable's door |
| `queryable` | `hand_lent_query`, `call_queryables`' two closures, `pin_queryable` | 5,554 | a peer's query handed to the queryables |
| `queryable` | `clone_query_marshal`, `QueryMarshal::reply`, `z_query_reply`, `_del`, `_err`, `flush_one` | 6,955 | the query object and the reply doors |
| `queryable` | `undeclare_queryable`, `free_queryable`, `queryable_sink_at` | 3,402 | the queryable's undeclaration and its sink |

These are the next steps of the lane, each a structure of its own (the get's door against
`_z_query`, the reply doors against `_z_send_reply`); each is read body by body before it is
written, as the codec's half was.

### 3.1 The doors' steps, and what was read and left

The get's path is also the subject of lane `get-querier-1128` (`docs/c-abi-migration/get-querier.md`:
the reply's key judged by its row alone, a fan only for a get with a token, a held reply filled where
it lies; next, the get's row found once). This lane merged its steps Q1 to Q3 (`c7d074ecbd`)
before touching the doors, so the steps below are written on them, and leaves the engine's half of
the get (`get_on_wire`, the legs' walk over the faces, 5,258 bytes of the full case, inlined into
`issue_get` in the `query` step) to that lane.

Read in the step libraries:

- **The reply doors judge and route three times.** `z_query_reply` (1,564), `z_query_reply_del`
  (829) and `z_query_reply_err` (517) each find the query's marshal, refuse a closed session and,
  the first two, read the reply's key, judge it in canon form and against the query's
  (`keyexpr_str`, `judge_canon` twice, the intersection inlined, once as
  `canon_reply_intersects` and once as `relate`), before `QueryMarshal::reply`. zenoh-pico's three
  doors call one body each for a sample and for an Err (`_z_send_reply` with the kind beside the
  payload, `_z_send_reply_err`). `flush_one` (1,035) builds the reply's metadata twice, once for
  a Put and once for a Del, which differ only in the payload.
- **The fan of a get is compiled once for each kind of get.** `fan_get` (the place, the
  cancellation's registration, the legs' count, the release and the refusal's code) is generic
  over the engine's issue, so the query's copy is inlined into `issue_get` and the liveliness
  snapshot's into `z_liveliness_get` (+2,490 in its step, with the snapshot's walk), where P5 of
  `docs/c-abi-architecture.md` asks one non-generic core with the varying part at its edge.
- **The snapshot's walk repeats the query's** (`ask_snapshot_legs` against `ask_get_legs`: the
  next face up, its wire, the key named on the link, the leg forgotten when nothing went out, the
  fan cut short), each inlined into its door. One walk whose hold and send are the leg's own is a
  step of the cooperative engine; not written here, it is the next of the liveliness half.
- **`hand_lent_reply`** (3,491) is `Registry::lend_reply`, `project_reply`, the admission and the
  call inlined. Both reads derive the face's mapping spaces (the session's own space over the
  peer's, from the record's sender) apart, the projection only where the lent form does not hold
  the Response. One derivation handed to both is the candidate; it changes the reply's receive,
  which the receive Ir bound holds, and is not written without that reading.
- **The query object** (`clone_query_marshal` 1,742): the copies of the key, the parameters, the
  payload, the attachment and the encoding, then the keep; each refusal drops the copies made
  before it, seven drop calls in all. The copies taken as one value with one drop is the candidate
  (about 100 bytes).

| step | change | bytes, expected | client case | receive Ir | held by |
|---|---|---|---|---|---|
| D1 | the three reply doors through one body (`send_reply`): the marshal, the closed session, the key's canon form and its cover judged once, an Err with no key; a Put and a Del one sample form (`PendingReply::Sample`), its kind the payload's presence, so `flush_one` builds the metadata once | `queryable` step and the full case -400 to -900 (the judgement's second copy, the marshal and the closed check twice, the Del's metadata, the doors' drops of a reply), `QueryMarshal::reply` inlined into its one caller | 0: no `queryable` | 0: the send of a reply, one call more per reply in the queryable's op | `query::tests` |
| D2 | `fan_get` non-generic: the engine's issue a trait object (`&mut dyn FnMut`) | the liveliness get's step (`+9`, `z_liveliness_get`) and the full case -500 to -800, the fan's second copy; `query` step 0 to +60 (one caller: the fan inlined into `issue_get` as before, the issue called through its table where the compiler does not see through it) | 0: no `query` | 0 | `get::tests` |

## 4. Landed steps

Nothing of them was built in the lane that wrote them; the bytes are the rows' estimates, to be
read by the per-feature reading against `cd4e64b41a`.

- **T1** (`bc44d13736`). `lent_layout::Layout` holds the three places (`window`, `in_turn`,
  `count`), the codec runtime's VLE (`vle`) and a ZBuf entry (`zbuf_entry`); a store past the
  window, into the sink or counted is `past`, cold and out of line, which counts the store and
  hands it to the sink until the sink first refuses. `ResponseWriter::write_layout` takes
  `&mut Layout` and is out of line, one body: `direct_len` is it run into a count,
  `write_direct` and `encode_tx`'s whole-room path into a window, `encode` and `encode_tx`'s
  windowless path into the codec's sink in turn (`encode` takes `&mut dyn SceSink<Error =
  CodecError>`, so it is one body too). `LayoutOut`, `Window`, `SinkOut`, `sum`,
  `encoding_len`, `entry_len` and `BodyExtras::len` are gone. `IdentityBody` is an array and
  its length, laid out by a window, where it was a codec sink and a list copied from it. The tests:
  `lent_layout::tests` hold the window's refusal of a wrong measure without an overrun, the VLE at
  every width, the entry's chain flag, the sink's first refusal, the saturated count, each laid
  out alike in the three places (`each_way`); `lent_response::tests` hold every reply shape
  against the codec's encoder (`encode_generic`) and the owned path, the count (`direct_len`,
  `encoded_len`) against the bytes, and `a_buffer_that_hands_out_no_window_is_written_in_turn`
  the windowless path against the codec's bytes where `transport-fragmentation` reaches it and its
  refusal elsewhere, and a buffer whose room runs out part way. The tests of the window that moved
  to `lent_layout` (`a_window_the_measure_got_wrong_is_refused_and_not_overrun`, the VLE's, the
  saturated count's) left `lent_response` with the types they read.
- **T2** (`a99b7a915f`). `RequestWriter::write_layout` lays a get out over `&mut Layout`, out
  of line, with the body's extensions `checked_body` read (`Body`); `encoded_len` is it run into
  a count (the field-by-field sum is gone), `encode` into the codec's sink in turn, and the new
  `encode_tx` stores a get in the whole room of a slot, in a window of the count of a buffer
  without an end, or in turn into a buffer that hands out no window. The link's send
  (`SessionLinkActions::send_get_parts`) and the group's (`multicast_tx_request`) write through
  `encode_tx`. A source info's nibble is laid out with the bound `body_len` already held. The
  timestamp stack a get carries (`pubsub-ts-stack`) is laid out by its one writer
  (`TsStack::write`) through the layout as a codec sink: `Layout` implements `SceSink`,
  refusing nothing, its position the bytes stored and the bytes past the window (`whole` is the
  window less what a short store gave up). `zbuf_entry` and its test are the response's, under
  `codec-response`, so a build with `codec-request` alone carries no dead body. The tests:
  `lent_request::tests` as before (every get against the owned builder, the count against the
  bytes, the refusals) and `a_get_is_stored_by_the_transmit_path_as_it_is_written_in_turn` (the
  whole room of a slice, a slice held to the get's length, a vector, a buffer with no window, and
  a slice one byte short, which keeps nothing); `lent_layout::tests::a_codec_writer_lays_out_through_the_layout_as_its_sink`.

- **Merge of `get-querier-1128`** (`4c590212c3`, its tip `c7d074ecbd`): Q1 to Q3 taken whole
  (`get.rs`, `liveliness.rs`, `reply_keyexpr.rs`, `reply_hold.rs`, `session_tables.rs`, the
  cooperative engine's `hand_out_ended_gets`), so the doors' steps below are written on them; no
  file of this lane's codec half is one of theirs.
- **D1** (`3d00d9ffe1`). `send_reply`, out of line, is the one body of `z_query_reply`,
  `z_query_reply_del` and `z_query_reply_err`: the marshal (`Z_ERR_INVALID` for none), the closed
  session (`Z_ERR_SESSION_CLOSED`), and for a sample the key's canon form (`Z_ERR_NULL` for a null
  key, the canon check's code) and its cover (`Z_ERR_KEYEXPR_NOT_MATCH`), then
  `QueryMarshal::reply(keyexpr, reply)`; an Err reads no key. Each door consumes what it was moved
  and calls it. `PendingReply` is `Sample { payload: Option<ByteBuf>, attachment, meta }` and
  `Err`; the key travels beside it (`flush_one`, `emit_held`). The tests:
  `each_reply_door_answers_through_one_body` (new: a Put and a Del under the query's key staged as
  their kinds, a Del under `other/k` refused `Z_ERR_KEYEXPR_NOT_MATCH` and staged nothing, a null
  key `Z_ERR_NULL`, an Err staged with a null key, a null query `Z_ERR_INVALID` with its moved
  payload consumed; red if `send_reply` judges an Err's key, skips the cover of a sample, or
  `flush_one` reads a Del as a Put), `a_reply_takes_the_express_bit_of_its_options_and_the_rest_of_the_queries_qos`
  on the sample form, and as before `the_reply_entry_points_read_is_express_from_their_options`,
  `a_reply_with_the_querys_own_key_is_judged_once`, `a_reply_outside_the_callback_is_refused`.
- **D2** (`f610b98ec3`). `fan_get` takes the engine's issue as `&mut dyn FnMut(&str,
  Option<&CancellableFan>, &mut dyn FnMut() -> ReplyCallback) -> Result<usize, Refusal>`; `issue_get`,
  `z_liveliness_get` and the tests hand it `&mut` closures. The tests:
  `a_query_and_a_snapshot_are_fanned_by_one_body` (new, with `liveliness-get`: for `Kind::Get` and
  `Kind::LivelinessGet` the place is taken from that kind's pool and no other's, held by the leg,
  and given back with the leg's end, the drop counted once; red if the fan takes its place from one
  pool whatever the kind, or mints a leg that holds nothing), and
  `a_gets_place_goes_back_with_its_last_leg` as before.

## 5. Verification (the main session's)

- T1: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-response lent_layout::`
  (6 tests) and `... --features codec-response,transport-fragmentation lent_response::` (8 tests);
  `... --features codec-response,pubsub-timestamp,pubsub-attachment,reply-source-info,pubsub-encoding,query-reply-err,transport-fragmentation lent_response::`
  (10) and `... --features shared-key-ids,codec-response lent_response::` (9); clippy of
  `wz-session-core` with `--features codec-response --all-targets` and with
  `--no-default-features --features alloc,codec-response --all-targets`; the group stage that
  writes replies: `cargo test --manifest-path crates/Cargo.toml -p wz-session-mcu --lib --features group,codec-response,codec-response-final,liveliness-token group_drive::stage::`.
- T2: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-request,query-selector-parameters,query-value,query-source-info,query-attachment lent_request::`
  (7 tests), `... --features codec-request,pubsub-ts-stack lent_request::` (8) and
  `... --features codec-request lent_layout::` (5); clippy of `wz-session-core` with
  `--no-default-features --features alloc,codec-request --all-targets` (the layout without the
  response) and `--features codec-request,codec-response,pubsub-ts-stack --all-targets`; the
  group's get: `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --lib --features group,app-transport,query,queryable tests::group::asked` (2 tests).
- The per-feature reading of `pico-api-coop-nostd`: the `queryable` step's codec lower by T1, the
  `query` step's by T2; `pico-client-coop-nostd` byte for byte (neither `codec-response` nor
  `codec-request` is in it) and its receive Ir as before.
- D1: `cargo test --manifest-path crates/Cargo.toml -p wz-capi-pico --lib query::tests::` (the
  query module's tests, `each_reply_door_answers_through_one_body` among them) and
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-pico --all-targets -- -D warnings`.
- D2: `cargo test --manifest-path crates/Cargo.toml -p wz-capi-pico --lib get::tests::` (with the
  default features, which carry `liveliness-get`, so `a_query_and_a_snapshot_are_fanned_by_one_body`
  runs), `cargo test --manifest-path crates/Cargo.toml -p wz-capi-pico --lib liveliness::`, and the
  crate's clippy above; a build without `liveliness-get` is the nondefault-features gate's.
- The per-feature reading: the `queryable` step lower by D1, the `+9` step (`liveliness-get`) lower
  by D2, the `query` step within a few bytes of T2's; `pico-client-coop-nostd` byte for byte.

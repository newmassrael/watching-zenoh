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

## 4. Landed steps

(Filled as each step lands: the commit, what it did and what its tests hold.)

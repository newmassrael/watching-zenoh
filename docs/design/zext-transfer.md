# zext transfer: a message larger than one frame, protected per segment

Status: design, with the cores landed beside it (the receiver's reassembly, the
sender's composition) and the decisions of section 11 taken.
Follows `docs/design/zext-conventions.md`; a rule is named by its id there.

## 1. Purpose

A deployment that protects its payloads end to end (`zext/e2e.h`) states one
protection profile for the frames that fit one message of its link and another
for larger data. A frame of the larger kind can still be larger than what one
sample should carry: a link's message size, a reader's buffer, or the time one
sample may hold a link bound it. Such a message is sent as a TRANSFER: cut into
SEGMENTS, each its own sample on the message's key and each protected on its
own, so that a receiver judges every segment as it judges any protected frame,
then joins the intact segments into the message.

wz already has every part of this but the last:

| Part | Where it is today |
|---|---|
| a header in front of each piece, described as data (transfer number, total, offset, stream fields, marks) | the segment profile, `crates/wz-app-schema/src/segment_profile.rs`, read per sample by `crates/wz-app-frame/src/segment_profile.rs` |
| the writer of the pieces | `crates/wz-app-frame/src/segment_sender.rs`, door `zext_segment_sender_*` (`zext/publication.h`) |
| protection of one frame and its counter per stream | `crates/wz-app-frame/src/e2e_stream_sender.rs`, door `zext_e2e_sender_*` |
| the judgment of one frame in its stream | `crates/wz-app-frame/src/e2e_receiver.rs` over `e2e_judge.rs`, door `zext_e2e_receiver_*` |
| joining pieces, on the heap, for a capture | `crates/wz-app-frame/src/segment_chain.rs` |
| joining a node's segments into storage it lends, with no heap | `crates/wz-app-frame/src/transfer_reassembly.rs` |
| cutting, protecting and handing out one message's segments, with no heap per message | `crates/wz-app-frame/src/transfer_sender.rs` |

The door `zext/transfer.h` composes them: a TRANSFER SENDER that cuts, protects
and puts, and a TRANSFER RECEIVER that judges, joins and hands the message back.
Each side is a capability of its own, `transfer-sender` and `transfer-receiver`,
off by default, as `e2e-sender` and `e2e-receiver` are: a node that only
receives links no sender (section 7).

### Why not zenoh's own fragmentation

zenoh fragments a message larger than a batch at the transport and joins it
again at the next hop, into a buffer of the transport
(`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @
`_z_wbuf_t _dbuf_reliable;`). That is hop by hop and invisible to the
application: a router joins and may cut again, and the receiving application
sees one payload. End-to-end protection is the application's claim about the
bytes its sender wrote, so it must hold across every hop; a segment protected
by the sender is the unit a router cannot rewrite unseen. The two compose: a
segment larger than a batch is still fragmented by the transport below.

## 2. Who owns what

```
 program message (len <= total_max)
   |  transfer sender: cut at segment_bytes, number the transfer
   v
 [segment header | chunk]          segment profile: transfer, total, offset,
   |                                (last), stream fields, marks
   |  e2e sender: protect on the transfer's protection stream
   v
 [protection header | segment header | chunk]   protection profile: CRC,
   |                                             length, counter, identifier
   |  publisher put (one sample per segment)
   v
 zenoh (fragments below if a sample exceeds a batch)
   |
   v
 e2e receiver: judge the frame -> verdict (intact? stream, counter step)
   |  intact only
   v
 segment profile: read the header -> (transfer, total, offset, last, chunk)
   |
   v
 reassembly (one per stream, in lent storage) -> outcome, message
```

| Layer | Owns | Does not own |
|---|---|---|
| protection (e2e sender and receiver, unchanged) | integrity of each segment (CRC, identifier, length), the counter per stream, the counter's verdict, the sender identity under sender keying | which transfer a segment belongs to |
| segment profile (unchanged reader; one optional key added, section 3) | the layout of the segment header, the marks that make a payload a segment | protection; joining |
| reassembly (new, `transfer_reassembly`) | placing, duplicates, gaps, order, completion, timeouts, the memory bound | integrity: it sees only segments the protection judged intact |
| transfer door (new, `zext/transfer.h`) | the composition, the storage layout, the time base, the C names and codes | any rule of the three layers above |

A segment's own CRC field, when its segment profile has one, is still checked
by the segment reader; under protection it is redundant and a deployment
leaves it out.

## 3. Wire shape of a transfer

Each segment is one sample on the message's key. Its payload is one protected
frame whose protected payload (the profile's `@payload`) is a piece of the
segment profile:

```
+--------------------+----------------------------------+-----------------+
| protection header  | segment header                   | chunk           |
| (protection        | transfer | total | offset | last? | segment_bytes,  |
|  profile: CRC,     | stream fields? | marks?           | or the rest for |
|  length, counter,  |                                  | the last        |
|  identifier, ...)  |                                  |                 |
+--------------------+----------------------------------+-----------------+
  the CRC covers the fields its profile lists and @payload
  (= segment header + chunk)
```

- TRANSFER: the segment profile's `transfer` field. The sender's number for
  the message, the rule of `zext_segment_sender_*`: one number per message,
  consumed when the first segment is handed out, refused or restarted after
  the field's largest value (`zext_segment_rollover_t`).
- TOTAL: the message's length, in every segment, so a receiver opens the
  transfer from whichever segment arrives first and knows the storage it needs
  before storing a byte.
- OFFSET: where the chunk starts, in the unit the segment profile states:
  `"offset_unit": "bytes"` (the default) or `"segments"`, an index. A
  profile in segments also states `"segment_bytes"`, the size it scales an
  index by, so a capture's joiner places a piece by the profile alone. The
  reassembly takes the unit in its shape (`TransferShape::unit`): an index
  names the bytes from `index * segment_bytes`, and an index whose scaling
  overflows is refused `past_total`. With the cut rule below either unit
  names the segment's index; no separate segment number is carried.
- SEQUENCE: the protection counter, one step per segment of the protection
  stream the transfer is sent on. It is the protection's: a repetition, a step
  above the gap and a timeout are reported in the frame's verdict as for any
  frame. The reassembly does not read it; order inside a transfer is read from
  the offsets, which is what makes a reordered segment joinable.
- END MARKER: the end of a transfer is where `offset + chunk = total`, stated
  by every segment. A segment profile may also name a `last` field (the
  optional key `"last": "<field>"`; the sender writes 1 on the last segment
  and 0 on the others, a reader takes any value but 0 as the last); the
  reassembly then refuses a segment whose flag disagrees with where it ends
  (`end_marker_disagrees`). A capture's joiner does not judge the flag. Completion is still the received map
  being full: the last segment can arrive first.
- CUT RULE: every segment but the last carries exactly `segment_bytes`, the
  last carries `total - offset`. Both sides state `segment_bytes`; a segment
  cut otherwise is refused (`misaligned`, `wrong_length`). It is what lets the
  receiver keep one bit per segment instead of a list of ranges.
- STREAM: under indexed keying the program names the stream (one message, or
  one instance); under sender keying the protection's slot does. The segment
  profile's `stream` fields, when it has some, must be constant within one
  protection stream.

A segment's frame is at most the protection header, the segment header and
`segment_bytes`; the deployment chooses `segment_bytes` so that this fits the
link's message.

## 4. The sender

State per sender: the next transfer number and the protection stream it
counts on; the frame area (lent storage) is scratch for one segment at a time.

| State | Event | Guard | Action | Next |
|---|---|---|---|---|
| Ready | send(message) | `len` is 0 or past `total_max` | refuse (`Z_EINVAL`), no number used | Ready |
| Ready | send(message) | the number is spent (refuse rollover) | refuse, nothing sent | Ready |
| Ready | send(message) | otherwise | for each segment in order: write the segment header and chunk into the frame area after the protection header's room, protect in place, hand out (put or visitor); the number is used once the first segment is handed out | Ready, or Spent after the field's largest number under refuse |
| Ready | a hand-out fails at segment k | | stop; `result.sent = k`; the number is used | Ready |
| Spent | send | | refuse | Spent |
| any | set_next(n) | | the next number is `n` (a value past the field is refused by the next send, as a first number is) | Ready |

The protection counter moves once per segment protected; a refused message
moves neither the counter nor the number (the e2e sender's rule and the segment
sender's, held together). One sender is one lock: two messages on one sender
never interleave, and a visitor runs inside that lock.

No heap per message: the sender's area (one segment, then its frame) is made
once, when the sender is made, and every segment is written into it by the
segment sender's `split_into` and protected from there by the protection's
`protect_into`. Before the first segment the protection's stream is asked
whether it holds a frame for every segment (`StreamSender::frames_left`), so a
counter that would run out part way refuses the message whole. The protection
counter moves once per frame protected; a frame whose hand-out fails has used
its counter value.

## 5. The receiver

One reassembly per stream, all in the storage lent at `new_in`. Each call
takes the frame's stream (the program's under indexed keying, 0 under sender
keying) and the frame.

### 5.1 Admission

1. The e2e receiver judges the frame in its stream. Not intact
   (`ZEXT_E2E_INTEGRITY`) or of no slot (`ZEXT_E2E_UNSLOTTED`): outcome
   `NOT_INTACT` or `UNSLOTTED`, counted, nothing else moves. A counter error
   (a repetition, a step above the gap) is reported in the verdict and the
   segment is still joined: the reassembly reads duplicates and gaps from the
   offsets, which a reordered segment's counter cannot tell.
2. The segment profile reads the protected payload as a piece, with no
   allocation (`segment_profile::roles`). Not a piece (its marks differ, it is
   shorter than the header, or the segment profile's own CRC, when it has one,
   does not match): outcome `NOT_SEGMENT`, counted.
3. The reassembly of the verdict's stream takes the segment
   (`Reassembler::receive`).

### 5.2 The reassembly machine (step 1, `transfer_reassembly.rs`)

States per stream: Idle, Receiving(transfer), Complete(transfer, message held).
Beside the state, the PREVIOUS number: that of the transfer before the current
one. Before any segment is judged, the open transfer's time is judged (5.3). A
segment is first PLACED, statelessly: a total of 0, a total past `total_max`,
no bytes, an end past the total, an offset that is not a whole number of
segments, a length that is not the cut rule's, or a `last` flag that disagrees
is REFUSED with that word, and nothing moves.

| State | Segment's number | Result | Next |
|---|---|---|---|
| Receiving(t) | t, another total | refused `total_disagrees` | Receiving(t) |
| Receiving(t) | t, index not held | stored: `first`, `continuing`, or `closing` when the map is full | Receiving(t), or Complete(t) |
| Receiving(t) | t, index held | `duplicate` (identical or not); the first bytes stay | Receiving(t) |
| Complete(t) | t, same total | `duplicate`, compared against the held message | Complete(t) |
| Complete(t) | t, another total | refused `total_disagrees` | Complete(t) |
| Receiving(t) or Idle | the previous number | `late`; nothing moves | unchanged |
| Receiving(t) | any other u | t ends `superseded`; u opens with this segment | Receiving(u) or Complete(u) |
| Idle or Complete(t) | any other u | u opens (`first`, or `whole` for a one-segment message); previous becomes t | Receiving(u) or Complete(u) |

A receipt also says whether the segment was stored behind one that lies after
it (`out_of_order`), how many segments are missing below the furthest one
stored (the GAP), and which transfer this call let go (superseded, or timed
out before the segment was judged), with its total and the bytes it had.

A number comes back only after a transfer in between completed; in a sequence
that counts up it always does. A transfer field of one bit alternates, and a
lost transfer there is let go only by a timeout: such a deployment states one.

### 5.3 Time (C2)

The door reads the time base it is given at `new_in` (`zext/node.h`), or the
library's monotonic clock for a NULL one, as the stream supervisor does, in
milliseconds of 32 bits that wrap; the door extends them to the 64 bits the
reassembly takes by adding each call's wrapping step, so a receiver outlives
the wrap. The reassembly takes the instant as an argument and reads no clock.
Both limits are kept (decision 3). Two limits, 0
for none: `silence_ms` from the last segment STORED (a duplicate is not
progress), and `whole_ms` from the transfer's first segment. A transfer past a
limit is let go unjoined (`silence`, judged first, or `deadline`) by the next
receive on its stream or by `poll`, which judges every stream's time alone. A
clock that reads earlier than an instant already seen counts as no time
passed, as the judge's does.

### 5.4 Memory

No heap after `new_in`. The storage the program lends holds, per stream, the
longest message and the received map, one bit per segment of the longest
message:

```
stream_bytes = total_max + ceil(ceil(total_max / segment_bytes) / 8)
storage_size = streams * stream_bytes
```

The receiver's own state (the per-stream state, the counts, the lock, the
profiles) is made on the heap by `new_in`, once, as the e2e doors make
theirs; the storage holds only what grows with the shape.
`zext_transfer_receiver_storage_size` computes it with checked arithmetic
(E4). Nothing a segment says makes the
receiver hold more: a total past `total_max` is refused before a byte is
written, and one transfer per stream is open at a time. The protection and the
segment profile are read on the heap when the receiver is made, as the e2e
doors are today; an image with no allocator at all takes both from the
catalog's static tables, an open item (section 11).

The message lies in the stream's storage from the segment that completed it
until the next call that touches that stream (a receive, a reset, the drop);
`poll` never discards a completed message.

### 5.5 Telling the program

Each receipt says what its frame did, the message among it. Beside it the
program may hand `new_in` a closure (C1, the event first and the context
last), `zext_closure_transfer`, told of every transfer that completes or ends
unjoined, on whichever call it happens: a receive, a poll, a reset. Its event,
`zext_transfer_event_t`, names the stream, the transfer, its total, and either
the message (valid during the call) or the ending and the bytes it had. A
program that drives the receiver by `poll` and the receipts passes NULL; the
counts move either way (decision 5). The closure runs inside the receiver's
lock and must not call its own receiver.

## 6. Results and refusals (E1 to E5)

- A door's return is status only (E4). A segment that is refused, late, a
  duplicate or not intact is a VERDICT, not a door failure: `Z_OK` with the
  receipt, as `zext_e2e_receiver_judge` answers.
- `Z_EINVAL` for an argument the door cannot use: a stream past the shape's,
  a refused message on the sender, an unknown rollover (E2).
- `ZEXT_ERR_NULL` for a NULL or dropped handle, a NULL out, a NULL frame with
  a length.
- `ZEXT_ERR_CONFIG_INVALID_VALUE` (-89) on `new_in` and `new` for a
  profile, values text, shape or option refused, storage shorter than the
  shape takes, a shape whose streams are not the protection's, or a segment
  size the profile's offsets do not count; the refusal says which (E5, last
  parameter, may be NULL).
- From `storage_size`: `ZEXT_ERR_SYSTEM_OUT_OF_MEMORY` for a size past what an
  object may span; `Z_EINVAL` for a `struct_size` short of the struct or a
  shape with no message, no segment or no stream; `ZEXT_ERR_UNSUPPORTED` for
  a longer struct with a non-zero member this library does not have (V3).
- A time base in a build without the time base's doors:
  `ZEXT_ERR_UNSUPPORTED`, as for the stream supervisor.
- No new code: the bands of E3 are not touched.

## 7. Capabilities and their declaration

Two capabilities, as the protection's two sides are (decision 1):
`transfer-sender` (`ZEXT_CAP_TRANSFER_SENDER`, 105) implying `unstable-api`
and `e2e-sender`, and `transfer-receiver` (`ZEXT_CAP_TRANSFER_RECEIVER`, 106)
implying `unstable-api` and `e2e-receiver`. The ids are the next free ones at
this design's base and are checked again when the branch merges. Both are off
by default and of the pico ABI only (the zenoh-c ABI has no unstable surface,
as for `e2e-supervision`). Neither needs `segment-sender`: the transfer sender
composes the segment sender's core, not its door.

`deploy/wz-config.toml` declares each as a `[[capability]]` block, and
`deploy/Kconfig.capabilities` follows from it (`python3
scripts/lib/wz_config.py --write`). The Cargo features:
in `wz-capi-core`, `wz-capi-pico` and `wz-capi-pico-ext` each implies its
protection side (`transfer-receiver = ["e2e-receiver"]`), so a header with
the receiver's doors declares the judge they take. The header macros are `ZEXT_FEATURE_TRANSFER_SENDER` and
`ZEXT_FEATURE_TRANSFER_RECEIVER`. The doors belong to the additional layer, as
the e2e doors they take handles of: in the split form they are
`wz-capi-pico-ext`'s. The cores are `wz-app-frame`'s; the reassembly needs no
feature and links no allocator, the sender's composition is behind `alloc`.

## 8. The C surface, `zext/transfer.h`

The header is the statement; this section names its shape. Final-form
conventions: constants first (H6) as typed families (S3); every type in every
build (H1); the sender's doors under `ZEXT_FEATURE_TRANSFER_SENDER`, the
receiver's under `ZEXT_FEATURE_TRANSFER_RECEIVER`; `ZEXT_API` and `ZEXT_CALL` on
each (H7); sized structs (V3, V3a) with no implicit padding (S1); the out
handle first (L6), the refusal last (E5); a const loan for a door that only
receives, sends or reads, the mutable loan for `set_next` and `reset` (L1);
getters in the `get_` form (L7); a pointer type per door (D1).

Constants: `zext_transfer_outcome_t` (`FIRST`, `CONTINUING`, `CLOSING`,
`WHOLE`, `DUPLICATE`, `DUPLICATE_DIFFERS`, `LATE`, `REFUSED`, `NOT_INTACT`,
`NOT_SEGMENT`, `UNSLOTTED`), `zext_transfer_refusal_t` (the reassembly's eight
words and `NONE`), `zext_transfer_ending_t` (`NONE`, `SUPERSEDED`, `SILENCE`,
`DEADLINE`, `RESET`), `zext_transfer_phase_t` (`IDLE`, `RECEIVING`,
`COMPLETE`, `NO_RECEIVER` for a NULL or dropped receiver or no such stream)
and `zext_transfer_rollover_t` (`REFUSE`, `RESTART`, the segment sender's
rule).

Structs: `zext_transfer_shape_t` (`total_max`, `segment_bytes`, `streams`),
`zext_transfer_receiver_options_t` (`silence_ms`, `whole_ms`, 32 bits each, 0
for no limit), `zext_transfer_receipt_t` (72 bytes on a 64-bit target, 56 on a
32-bit one, laid as `zext_e2e_verdict_t` is), `zext_transfer_counts_t`,
`zext_transfer_event_t` (the closure's event), `zext_transfer_sender_options_t`
(`first_transfer`, `stream`, `rollover`) and `zext_transfer_result_t` (the
number, the segments, how many went out).

The receiver: `zext_transfer_receiver_storage_size(shape, &out)`,
`_options_default`, `_new_in(this_, storage, len, shape, protection,
segment_profile_json, time_base, options, on_transfer, refusal)` taking the
moved `zext_moved_e2e_receiver_t` and the moved closure on every path,
`_receive(this_, stream, frame, len, &receipt, verdict)` (the protection's
verdict may be NULL), `_poll(this_, &ended)`, `_reset(this_, stream)`,
`_get_phase`, `_get_counts`, and the handle forms.

The sender: `zext_transfer_sender_options_default`, `_new(this_, protection,
segment_profile_json, values_json, segment_bytes, options, refusal)` taking the
moved `zext_moved_e2e_sender_t` on every path, `_put(this_, publisher, message,
len, result, refusal)`, `_split(this_, message, len, emit, context, result,
refusal)` with `zext_transfer_frame_fn` (the frame, its length, the context
last), `_get_frame_size`, `_get_next`, `_set_next`, and the handle forms.

Ownership: each handle is the program's from its making to `drop`; the
storage a receiver is lent is the handle's until the drop returns. Threads:
one handle may be called from several threads, each door under its lock; a
visitor, the closure and the time base run inside it and must not call their
own handle.

`zext/handles.h`, in four places per handle (L3), for `transfer_sender`,
`transfer_receiver` and the closure `closure_transfer`: the tags with the
loan, move and drop doors declared again by tag; the forwarders that act on a
handle holding nothing in a build without the capability; the C11 `_Generic`
lists; and the C++ overloads. `zext.h` includes `zext/transfer.h` after
`zext/e2e.h`.

## 9. Test plan

Unit, `crates/wz-app-frame/src/transfer_reassembly.rs` (step 1, landed): the
storage size and its refusals; storage shorter than the shape refused and
bytes past the shape never written; in order; a whole, an exact multiple and
the longest message; out of order with the flag and the gap; every order of
four segments with a duplicate; a duplicate keeping the first bytes, identical
or not, before and after completion; a gap ending by silence and its late
segment; the deadline and a limit of 0; silence named before the deadline; a
timeout judged on a reception; a clock stepping back and a duplicate moving no
deadline; a new transfer superseding and a straggler late; the map cleared
between transfers; a number coming back after a completion; every refusal
named and moving nothing; a message longer than the storage; a reset; the
words distinct.

Unit, the sender's core (`transfer_sender.rs`, `segment_sender.rs`): the
sender refused a segment size the profile does not count, a stream the
protection lacks, a frame its length field cannot state; every frame judged
intact by a receiver of the same protection, its payload a segment, the
segments joined in reverse into the message; a refused message moving neither
the number nor the counter (a counter short of the segments, an empty message,
a short area); a hand-out failing at segment k, the number used; an offset in
segments carrying the index and the last piece flagged; `split_into` writing
what `split` writes and refusing a short area first. The segment profile: the
unit, its size and the last field read and refused at their place; an index
placed at index times the size; the roles read only from a trusted piece.

Door unit tests, `crates/wz-capi-pico/src/transfer_receiver.rs` and
`transfer_sender.rs`: the sized structs (short, longer with a zero tail,
longer with a non-zero tail), NULL and dropped handles, storage short, a
stream past the shape, the moved protection dropped on a refusal, the phase
family answering `ZEXT_TRANSFER_NO_RECEIVER`, the closure told once per
completed or ended transfer.

Loopback, `crates/wz-capi-pico/tests/it/files/transfer_doors.rs` (step 3): the
sender's split into a visitor feeding the receiver in process, the visitor
dropping one segment, swapping two and repeating one, the receipts asserted
per segment; then over a session's publisher and subscriber (a put to a
subscriber whose callback calls `receive`), one message of `total_max` bytes,
the joined bytes equal.

Fuzz, `crates/wz-fuzz/pico-ext/fuzz_targets/pico_transfer.rs`, the receiver's
door: an input read as a shape and
a sequence of (stream, time step, frame bytes) into a receiver over fixed
storage with a canary past it; held: no panic, the canary untouched, a message
only on `closing` or `whole` and equal to a model built on the heap from the
same accepted segments, counts never moving backwards.

## 10. Steps

1. The reassembly core (`transfer_reassembly.rs`), pure and with no
   allocation, with its unit tests. Landed with this document.
2. The decisions of section 11; the segment profile's offset unit and `last`
   field, the segment sender's `split_into`, the protection's `frames_left`,
   and the sender's core (`transfer_sender.rs`).
3. The doors, `zext/transfer.h`, the four places of `zext/handles.h`, the
   capabilities (section 7), the loopback test and the fuzz target of both sides.

## 11. Decisions and open items

Decided:

1. Two capabilities, `transfer-sender` and `transfer-receiver`, as the
   protection's are: a node that only receives links no sender.
2. The segment profile states the unit of its offset field, bytes (the
   default) or segments; the reassembly takes the unit from its shape and
   scales an index by the segment size. The profile states that size beside
   the unit, so a capture's joiner, which has no shape, places a piece too.
3. Both time limits are kept, each 0 for none.
4. Deferred: an image with no allocator at all, which takes both profiles from
   the catalog's static tables (today they hold the protection profile's text
   for a reader on the heap) and makes the receiver's and the sender's own
   state in lent storage. Open item.
5. A completed or ended transfer is told through a closure (C1, the context
   last) as well as by the receipt, `poll` and the counts; the program chooses.

Open: the item of decision 4.

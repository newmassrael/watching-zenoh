# zext transfer: a message larger than one frame, protected per segment

Status: design, with step 1 (the receiver's reassembly core) landed beside it.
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
| joining a node's segments into storage it lends, with no heap | none until step 1: `crates/wz-app-frame/src/transfer_reassembly.rs` |

The door `zext/transfer.h` composes them: a TRANSFER SENDER that cuts, protects
and puts, and a TRANSFER RECEIVER that judges, joins and hands the message back.
It is a capability of its own, `transfer`, off by default.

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
- OFFSET: where the chunk starts. With the cut rule below it names the
  segment's index (`offset / segment_bytes`); no separate segment number is
  carried, and a header that numbers segments instead is open question 2.
- SEQUENCE: the protection counter, one step per segment of the protection
  stream the transfer is sent on. It is the protection's: a repetition, a step
  above the gap and a timeout are reported in the frame's verdict as for any
  frame. The reassembly does not read it; order inside a transfer is read from
  the offsets, which is what makes a reordered segment joinable.
- END MARKER: the end of a transfer is where `offset + chunk = total`, stated
  by every segment. A segment profile may also name a `last` field (a new
  optional key, `"last": "<field>"`, value 1 on the last segment and 0 on the
  others); the reassembly then refuses a segment whose flag disagrees with
  where it ends (`end_marker_disagrees`). Completion is still the received map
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

No heap after `new_in`: the segment header is written into the frame area by
the profile's field writer, not into a `Vec` as `segment_sender` does today;
that writer is step 2 (section 10).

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
2. The segment profile reads the protected payload as a piece. Not a piece
   (its marks differ, or it is shorter than the header): outcome
   `NOT_SEGMENT`, counted.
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
library's monotonic clock for a NULL one, as the stream supervisor does; the
reassembly takes the instant as an argument and reads no clock. Two limits, 0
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
storage_size = header + streams * align(stream_bytes)
```

where `header` is the receiver's own state (the per-stream state, the counts,
the lock), a constant of the build. `zext_transfer_receiver_storage_size`
computes it with checked arithmetic (E4). Nothing a segment says makes the
receiver hold more: a total past `total_max` is refused before a byte is
written, and one transfer per stream is open at a time. The protection and the
segment profile are read on the heap when the receiver is made, as the e2e
doors are today; an image with no allocator at all takes both from the
catalog's static tables (open question 4).

The message lies in the stream's storage from the segment that completed it
until the next call that touches that stream (a receive, a reset, the drop);
`poll` never discards a completed message.

## 6. Results and refusals (E1 to E5)

- A door's return is status only (E4). A segment that is refused, late, a
  duplicate or not intact is a VERDICT, not a door failure: `Z_OK` with the
  receipt, as `zext_e2e_receiver_judge` answers.
- `Z_EINVAL` for an argument the door cannot use: a stream past the shape's,
  a refused message on the sender, an unknown rollover (E2).
- `ZEXT_ERR_NULL` for a NULL or dropped handle, a NULL out, a NULL frame with
  a length.
- `ZEXT_ERR_CONFIG_INVALID_VALUE` (-89) on `new_in` for a profile, values
  text, shape or option refused, or storage shorter than the shape takes; the
  refusal says which (E5, last parameter, may be NULL).
- From `storage_size`: `ZEXT_ERR_SYSTEM_OUT_OF_MEMORY` for a size past what an
  object may span; `Z_EINVAL` for a `struct_size` short of the struct or a
  shape with no message, no segment or no stream; `ZEXT_ERR_UNSUPPORTED` for
  a longer struct with a non-zero member this library does not have (V3).
- A time base in a build without the time base's doors:
  `ZEXT_ERR_UNSUPPORTED`, as for the stream supervisor.
- No new code: the bands of E3 are not touched.

## 7. Capability and its declaration

One capability, `transfer`, id `ZEXT_CAP_TRANSFER` (the next free id at the
merge; 104 at this design's base), off by default, implying `unstable-api`,
`e2e-sender` and `e2e-receiver`; the pico ABI only (the zenoh-c ABI has no
unstable surface, as for `e2e-supervision`).

`deploy/wz-config.toml`:

```toml
[[capability]]
id = "transfer"
kconfig = "WZ_CAP_TRANSFER"
# Off by default: neither zenoh-c nor zenoh-pico has such doors. A participant that sends or
# receives messages larger than one frame under end-to-end protection turns it on; the doors join
# segments into storage the program lends, with no heap after it is made.
default = "off"
os_needs = []
upstream_off = ["zenoh", "zenoh-c", "zenoh-pico"]
abis = ["core", "pico"]
implies = ["unstable-api", "e2e-sender", "e2e-receiver"]
help = "A message larger than one frame sent as protected segments and joined again in storage the program lends (zext_transfer_sender_*, zext_transfer_receiver_*, wz-own doors)."
```

`deploy/Kconfig.capabilities` follows from it (`python3 scripts/lib/wz_config.py
--write`): `config WZ_CAP_TRANSFER`, `bool "transfer"`, `default n`, a
`select` of each implied capability. The Cargo features:
`wz-capi-core/transfer = []` and `wz-capi-pico/transfer = ["unstable-api",
"e2e-sender", "e2e-receiver", "wz-capi-core?/transfer"]`; the header macro
`WZ_FEATURE_TRANSFER`. The core of step 1 is `wz-app-frame`'s and needs no
feature: it links no allocator and is carried only by what calls it.

## 8. Header sketch, `zext/transfer.h`

Final-form conventions: constants first (H6) as typed families (S3); every
type in every build (H1); doors under `WZ_FEATURE_TRANSFER`; `ZEXT_API` and
`ZEXT_CALL` on each (H7); sized structs (V3, V3a) with no implicit padding
(S1); the out handle first (L6), the refusal last (E5); a const loan for a door
that only receives, sends or reads, the mutable loan for `set_next` and
`reset` (L1); getters in the `get_` form (L7); a pointer type per door (D1).

```c
#ifndef INCLUDE_ZEXT_TRANSFER_H
#define INCLUDE_ZEXT_TRANSFER_H

#include "api.h"
#include "errors.h"
#include "handles.h"
#include "e2e.h"         /* the protection's handles, zext_e2e_verdict_t */
#include "publication.h" /* zext_segment_rollover_t, zext_segment_result_t,
                            zext_segment_piece_fn */

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* What one frame did (zext_transfer_receipt_t's outcome). */
typedef uint8_t zext_transfer_outcome_t;
#define ZEXT_TRANSFER_FIRST ((zext_transfer_outcome_t)0)
#define ZEXT_TRANSFER_CONTINUING ((zext_transfer_outcome_t)1)
/* completed the message: the receipt's message is set */
#define ZEXT_TRANSFER_CLOSING ((zext_transfer_outcome_t)2)
#define ZEXT_TRANSFER_WHOLE ((zext_transfer_outcome_t)3)
#define ZEXT_TRANSFER_DUPLICATE ((zext_transfer_outcome_t)4)
/* a duplicate whose bytes differ from those kept */
#define ZEXT_TRANSFER_DUPLICATE_DIFFERS ((zext_transfer_outcome_t)5)
#define ZEXT_TRANSFER_LATE ((zext_transfer_outcome_t)6)
/* the receipt's refusal says why */
#define ZEXT_TRANSFER_REFUSED ((zext_transfer_outcome_t)7)
/* the protection judged it not intact: the verdict says which check */
#define ZEXT_TRANSFER_NOT_INTACT ((zext_transfer_outcome_t)8)
#define ZEXT_TRANSFER_NOT_SEGMENT ((zext_transfer_outcome_t)9)
#define ZEXT_TRANSFER_UNSLOTTED ((zext_transfer_outcome_t)10)

typedef uint8_t zext_transfer_refusal_t;
#define ZEXT_TRANSFER_REFUSAL_NONE ((zext_transfer_refusal_t)0)
#define ZEXT_TRANSFER_REFUSAL_EMPTY_TOTAL ((zext_transfer_refusal_t)1)
#define ZEXT_TRANSFER_REFUSAL_TOTAL_PAST_MAX ((zext_transfer_refusal_t)2)
#define ZEXT_TRANSFER_REFUSAL_EMPTY_CHUNK ((zext_transfer_refusal_t)3)
#define ZEXT_TRANSFER_REFUSAL_PAST_TOTAL ((zext_transfer_refusal_t)4)
#define ZEXT_TRANSFER_REFUSAL_MISALIGNED ((zext_transfer_refusal_t)5)
#define ZEXT_TRANSFER_REFUSAL_WRONG_LENGTH ((zext_transfer_refusal_t)6)
#define ZEXT_TRANSFER_REFUSAL_END_MARKER ((zext_transfer_refusal_t)7)
#define ZEXT_TRANSFER_REFUSAL_TOTAL_DISAGREES ((zext_transfer_refusal_t)8)

typedef uint8_t zext_transfer_ending_t;
#define ZEXT_TRANSFER_ENDING_NONE ((zext_transfer_ending_t)0)
#define ZEXT_TRANSFER_ENDING_SUPERSEDED ((zext_transfer_ending_t)1)
#define ZEXT_TRANSFER_ENDING_SILENCE ((zext_transfer_ending_t)2)
#define ZEXT_TRANSFER_ENDING_DEADLINE ((zext_transfer_ending_t)3)
#define ZEXT_TRANSFER_ENDING_RESET ((zext_transfer_ending_t)4)

typedef uint8_t zext_transfer_phase_t;
#define ZEXT_TRANSFER_IDLE ((zext_transfer_phase_t)0)
#define ZEXT_TRANSFER_RECEIVING ((zext_transfer_phase_t)1)
#define ZEXT_TRANSFER_COMPLETE ((zext_transfer_phase_t)2)
/* a NULL or dropped receiver, or no such stream */
#define ZEXT_TRANSFER_NO_RECEIVER ((zext_transfer_phase_t)255)

/* ================================================ types */

typedef struct zext_owned_transfer_sender_t {
  void *_handle;
} zext_owned_transfer_sender_t;
typedef struct zext_loaned_transfer_sender_t {
  void *_handle;
} zext_loaned_transfer_sender_t;
typedef struct zext_moved_transfer_sender_t {
  zext_owned_transfer_sender_t _this;
} zext_moved_transfer_sender_t;
typedef struct zext_owned_transfer_receiver_t {
  void *_handle;
} zext_owned_transfer_receiver_t;
typedef struct zext_loaned_transfer_receiver_t {
  void *_handle;
} zext_loaned_transfer_receiver_t;
typedef struct zext_moved_transfer_receiver_t {
  zext_owned_transfer_receiver_t _this;
} zext_moved_transfer_receiver_t;

/* How large a transfer may be, how it is cut, and how many streams a
 * receiver joins at once. */
typedef struct zext_transfer_shape_t {
  size_t struct_size;   /* sizeof this struct, set by the program */
  size_t total_max;     /* the longest message */
  size_t segment_bytes; /* every segment's chunk but the last */
  size_t streams;       /* at least 1: the protection's streams or slots */
} zext_transfer_shape_t;

typedef struct zext_transfer_sender_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t first_transfer;          /* the first message's number */
  size_t stream;                    /* the protection stream counted on */
  zext_segment_rollover_t rollover; /* ZEXT_SEGMENT_ROLLOVER_* */
  uint8_t reserved[sizeof(size_t) - 1]; /* zero */
} zext_transfer_sender_options_t;

typedef struct zext_transfer_receiver_options_t {
  size_t struct_size;  /* sizeof this struct, set by the program */
  uint32_t silence_ms; /* 0: no limit after the last segment stored */
  uint32_t whole_ms;   /* 0: no limit after the first segment */
} zext_transfer_receiver_options_t;

/* The answer to one frame. message is valid until the next call that touches
 * the stream. */
typedef struct zext_transfer_receipt_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t transfer;               /* the segment's number, once read */
  zext_transfer_outcome_t outcome; /* ZEXT_TRANSFER_FIRST ... _UNSLOTTED */
  zext_transfer_refusal_t refusal; /* under ZEXT_TRANSFER_REFUSED */
  zext_transfer_ending_t ended;    /* the transfer this call let go */
  bool out_of_order;
  uint8_t reserved[4];
  uint64_t ended_transfer;
  size_t ended_received; /* the bytes the ended transfer held */
  size_t stream;         /* the stream it was joined in */
  size_t missing;        /* segments missing below the furthest stored */
  const uint8_t *message; /* under CLOSING and WHOLE, else NULL */
  size_t message_len;
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_tail; /* zero; the size a whole number of 8 bytes */
#endif
} zext_transfer_receipt_t;

/* What a receiver has done, over every stream. */
typedef struct zext_transfer_counts_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t completed;
  uint64_t superseded;
  uint64_t timed_out;
  uint64_t reset;
  uint64_t duplicates;
  uint64_t late;
  uint64_t refused;
  uint64_t not_intact;
  uint64_t not_segment;
  uint64_t unslotted;
} zext_transfer_counts_t;

/* ================================================ the sender */

#if defined(WZ_FEATURE_TRANSFER) && WZ_FEATURE_TRANSFER == 1
ZEXT_API z_result_t ZEXT_CALL zext_transfer_sender_storage_size(
    const zext_loaned_e2e_sender_t *protection, const char *segment_profile_json,
    size_t segment_bytes, size_t *out);
ZEXT_API void ZEXT_CALL
zext_transfer_sender_options_default(zext_transfer_sender_options_t *options);
ZEXT_API z_result_t ZEXT_CALL zext_transfer_sender_new_in(
    zext_owned_transfer_sender_t *this_, void *storage, size_t len,
    zext_moved_e2e_sender_t *protection, const char *segment_profile_json,
    const char *values_json, size_t segment_bytes,
    const zext_transfer_sender_options_t *options, z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL zext_transfer_sender_put(
    const zext_loaned_transfer_sender_t *this_,
    const z_loaned_publisher_t *publisher, const uint8_t *message, size_t len,
    zext_segment_result_t *result, z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL zext_transfer_sender_split(
    const zext_loaned_transfer_sender_t *this_, const uint8_t *message,
    size_t len, zext_segment_piece_fn *emit, void *context,
    zext_segment_result_t *result, z_owned_string_t *refusal);
ZEXT_API bool ZEXT_CALL zext_transfer_sender_get_next(
    const zext_loaned_transfer_sender_t *this_, uint64_t *out);
ZEXT_API z_result_t ZEXT_CALL zext_transfer_sender_set_next(
    zext_loaned_transfer_sender_t *this_, uint64_t value);
ZEXT_API const zext_loaned_transfer_sender_t *ZEXT_CALL
zext_transfer_sender_loan(const zext_owned_transfer_sender_t *this_);
ZEXT_API zext_loaned_transfer_sender_t *ZEXT_CALL
zext_transfer_sender_loan_mut(zext_owned_transfer_sender_t *this_);
ZEXT_API zext_moved_transfer_sender_t *ZEXT_CALL
zext_transfer_sender_move(zext_owned_transfer_sender_t *this_);
ZEXT_API void ZEXT_CALL
zext_transfer_sender_drop(zext_moved_transfer_sender_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_transfer_sender_null(zext_owned_transfer_sender_t *this_);
ZEXT_API bool ZEXT_CALL
zext_internal_transfer_sender_check(const zext_owned_transfer_sender_t *this_);

/* ================================================ the receiver */

ZEXT_API z_result_t ZEXT_CALL zext_transfer_receiver_storage_size(
    const zext_transfer_shape_t *shape, size_t *out);
ZEXT_API void ZEXT_CALL zext_transfer_receiver_options_default(
    zext_transfer_receiver_options_t *options);
ZEXT_API z_result_t ZEXT_CALL zext_transfer_receiver_new_in(
    zext_owned_transfer_receiver_t *this_, void *storage, size_t len,
    const zext_transfer_shape_t *shape, zext_moved_e2e_receiver_t *protection,
    const char *segment_profile_json, const zext_loaned_time_base_t *time_base,
    const zext_transfer_receiver_options_t *options, z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL zext_transfer_receiver_receive(
    const zext_loaned_transfer_receiver_t *this_, size_t stream,
    const uint8_t *frame, size_t len, zext_transfer_receipt_t *out,
    zext_e2e_verdict_t *verdict);
ZEXT_API z_result_t ZEXT_CALL zext_transfer_receiver_poll(
    const zext_loaned_transfer_receiver_t *this_, size_t *out_ended);
ZEXT_API z_result_t ZEXT_CALL zext_transfer_receiver_reset(
    zext_loaned_transfer_receiver_t *this_, size_t stream);
ZEXT_API zext_transfer_phase_t ZEXT_CALL zext_transfer_receiver_get_phase(
    const zext_loaned_transfer_receiver_t *this_, size_t stream);
ZEXT_API z_result_t ZEXT_CALL zext_transfer_receiver_get_counts(
    const zext_loaned_transfer_receiver_t *this_, zext_transfer_counts_t *out);
ZEXT_API const zext_loaned_transfer_receiver_t *ZEXT_CALL
zext_transfer_receiver_loan(const zext_owned_transfer_receiver_t *this_);
ZEXT_API zext_loaned_transfer_receiver_t *ZEXT_CALL
zext_transfer_receiver_loan_mut(zext_owned_transfer_receiver_t *this_);
ZEXT_API zext_moved_transfer_receiver_t *ZEXT_CALL
zext_transfer_receiver_move(zext_owned_transfer_receiver_t *this_);
ZEXT_API void ZEXT_CALL
zext_transfer_receiver_drop(zext_moved_transfer_receiver_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_transfer_receiver_null(zext_owned_transfer_receiver_t *this_);
ZEXT_API bool ZEXT_CALL zext_internal_transfer_receiver_check(
    const zext_owned_transfer_receiver_t *this_);
#endif /* WZ_FEATURE_TRANSFER */

/* ================================================ pointer types (D1) */

typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_receiver_receive_t)(
    const zext_loaned_transfer_receiver_t *this_, size_t stream,
    const uint8_t *frame, size_t len, zext_transfer_receipt_t *out,
    zext_e2e_verdict_t *verdict);
/* ... and one for every other door above, its signature with ZEXT_CALL. */

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_TRANSFER_H */
```

The receipt holds no padding on either width: on a 64-bit target 72 bytes, on
a 32-bit one 56 with `reserved_size` and `reserved_tail`, as
`zext_e2e_verdict_t` is laid.

Ownership: each handle is the program's from `new_in` to `drop`; `new_in`
takes the moved protection on every path (dropped on a refusal), as
`zext_replay_subscriber_new` takes its receiver; the storage is the handle's
until the drop returns. Threads: one handle may be called from several
threads, each door under its lock; a visitor and the time base run inside it
and must not call their own handle.

`zext/handles.h`, in four places per handle (L3), for `transfer_sender` and
`transfer_receiver` alike:

1. the tags, and the loan, loan_mut, move and drop doors declared again by
   tag, under `WZ_FEATURE_TRANSFER`;
2. the forwarders `zext_internal_generic_transfer_sender_loan`, `_loan_mut`,
   `_move` and `_drop` (and the receiver's), which call the door in a build
   with the capability and act on a handle that holds nothing in one without;
3. the C11 `_Generic` lists of `zext_loan`, `zext_loan_mut`, `zext_move` and
   `zext_drop`;
4. the C++ overloads.

`zext.h` includes `zext/transfer.h` after `zext/e2e.h`, and the sub-header
table of the conventions gains its row.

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

Unit, the sender (step 2): the number used on the first hand-out and not on a
refusal; rollover refuse and restart; the cut rule; a frame area too short
refused when the sender is made; the protection counter one step per segment;
a hand-out failing at segment k.

Door unit tests, `crates/wz-capi-pico/src/transfer.rs` (step 3): the sized
structs (short, longer with a zero tail, longer with a non-zero tail), NULL
and dropped handles, storage short, a stream past the shape, the moved
protection dropped on a refusal, a build without `transfer` refusing by key
path, the phase family answering `ZEXT_TRANSFER_NO_RECEIVER`.

Loopback, `crates/wz-capi-pico/tests/it/files/transfer_doors.rs` (step 3): the
sender's split into a visitor feeding the receiver in process, the visitor
dropping one segment, swapping two and repeating one, the receipts asserted
per segment; then over a session's publisher and subscriber (a put to a
subscriber whose callback calls `receive`), one message of `total_max` bytes,
the joined bytes equal.

Fuzz, `crates/wz-fuzz/fuzz_targets/transfer.rs`: an input read as a shape and
a sequence of (stream, time step, frame bytes) into a receiver over fixed
storage with a canary past it; held: no panic, the canary untouched, a message
only on `closing` or `whole` and equal to a model built on the heap from the
same accepted segments, counts never moving backwards.

## 10. Steps

1. The reassembly core (`transfer_reassembly.rs`), pure and with no
   allocation, with its unit tests. Landed with this document.
2. A segment header writer into a caller's slice (the profile's field writer,
   no `Vec`), the optional `last` key of the segment profile, and the sender's
   core.
3. The doors (`crates/wz-capi-pico/src/transfer.rs`), `zext/transfer.h`, the
   four places of `zext/handles.h`, the capability (section 7), the revision
   move (V1), the loopback test.
4. The fuzz target; the catalog's form of both profiles for an image with no
   allocator.

## 11. Open questions

1. One capability or two. The decision is one, `transfer`; a node that only
   receives then links the sender too. If the size gate measures the sender's
   share as significant, `transfer-sender` and `transfer-receiver` mirror
   `e2e-sender` and `e2e-receiver`.
2. Whether a deployed segment header numbers segments rather than bytes. The
   core takes byte offsets; a header that states an index needs the segment
   profile to scale it (an offset field whose unit is a segment), a reader
   change only.
3. Whether a deployment needs a whole-transfer limit beside the silence one,
   and its value; both are in the core, each 0 for none.
4. An image with no allocator: both profiles from the catalog's static tables,
   which today hold the protection profile's text for a reader on the heap.
5. Whether a receiver should tell the program of an ended transfer by a
   closure (C1) rather than by `poll`'s count, the receipt and the counts.

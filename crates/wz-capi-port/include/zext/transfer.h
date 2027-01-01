/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/transfer.h -- one message larger than one frame, cut into segments
 * that are each protected end to end, and joined again on reception.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_TRANSFER_H
#define INCLUDE_ZEXT_TRANSFER_H

#include "api.h"
#include "errors.h"
#include "handles.h"
#include "e2e.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* What one frame did (zext_transfer_receipt_t's outcome). */
typedef uint8_t zext_transfer_outcome_t;
/* stored, the first segment of a transfer it did not complete */
#define ZEXT_TRANSFER_FIRST ((zext_transfer_outcome_t)0)
/* stored, neither the first nor the one that completed */
#define ZEXT_TRANSFER_CONTINUING ((zext_transfer_outcome_t)1)
/* stored, and it completed the transfer */
#define ZEXT_TRANSFER_CLOSING ((zext_transfer_outcome_t)2)
/* stored, the first, and the whole message by itself */
#define ZEXT_TRANSFER_WHOLE ((zext_transfer_outcome_t)3)
/* a segment already held, with the bytes held */
#define ZEXT_TRANSFER_DUPLICATE ((zext_transfer_outcome_t)4)
/* a segment already held, with other bytes: the held ones are kept */
#define ZEXT_TRANSFER_DUPLICATE_DIFFERS ((zext_transfer_outcome_t)5)
/* a segment of the stream's previous transfer, no longer held */
#define ZEXT_TRANSFER_LATE ((zext_transfer_outcome_t)6)
/* a segment refused: refusal says why */
#define ZEXT_TRANSFER_REFUSED ((zext_transfer_outcome_t)7)
/* the protection judged the frame not intact */
#define ZEXT_TRANSFER_NOT_INTACT ((zext_transfer_outcome_t)8)
/* intact, and its payload is not a segment of the profile */
#define ZEXT_TRANSFER_NOT_SEGMENT ((zext_transfer_outcome_t)9)
/* intact, of a sender no slot of the protection holds */
#define ZEXT_TRANSFER_UNSLOTTED ((zext_transfer_outcome_t)10)

/* Why a segment was refused; nothing moved. */
typedef uint8_t zext_transfer_refusal_t;
#define ZEXT_TRANSFER_REFUSAL_NONE ((zext_transfer_refusal_t)0)
/* a total of 0 */
#define ZEXT_TRANSFER_REFUSAL_EMPTY_TOTAL ((zext_transfer_refusal_t)1)
/* a total longer than the shape's total_max */
#define ZEXT_TRANSFER_REFUSAL_TOTAL_PAST_MAX ((zext_transfer_refusal_t)2)
/* no bytes */
#define ZEXT_TRANSFER_REFUSAL_EMPTY_CHUNK ((zext_transfer_refusal_t)3)
/* the chunk ends past the total */
#define ZEXT_TRANSFER_REFUSAL_PAST_TOTAL ((zext_transfer_refusal_t)4)
/* the offset is not a whole number of segments */
#define ZEXT_TRANSFER_REFUSAL_MISALIGNED ((zext_transfer_refusal_t)5)
/* not a segment's length, nor the rest of the message for the last */
#define ZEXT_TRANSFER_REFUSAL_WRONG_LENGTH ((zext_transfer_refusal_t)6)
/* the last-segment flag disagrees with where the chunk ends */
#define ZEXT_TRANSFER_REFUSAL_END_MARKER_DISAGREES ((zext_transfer_refusal_t)7)
/* a transfer held with another total */
#define ZEXT_TRANSFER_REFUSAL_TOTAL_DISAGREES ((zext_transfer_refusal_t)8)

/* What let a transfer go before it completed. */
typedef uint8_t zext_transfer_ending_t;
/* none: nothing ended, or the transfer completed */
#define ZEXT_TRANSFER_ENDING_NONE ((zext_transfer_ending_t)0)
/* a segment of another transfer began the next one */
#define ZEXT_TRANSFER_ENDING_SUPERSEDED ((zext_transfer_ending_t)1)
/* no segment was stored for longer than silence_ms */
#define ZEXT_TRANSFER_ENDING_SILENCE ((zext_transfer_ending_t)2)
/* the transfer outlived whole_ms from its first segment */
#define ZEXT_TRANSFER_ENDING_DEADLINE ((zext_transfer_ending_t)3)
/* the program reset the stream */
#define ZEXT_TRANSFER_ENDING_RESET ((zext_transfer_ending_t)4)

/* Where a stream of a receiver stands (zext_transfer_receiver_get_phase). */
typedef uint8_t zext_transfer_phase_t;
/* no transfer open and no message held */
#define ZEXT_TRANSFER_IDLE ((zext_transfer_phase_t)0)
/* a transfer is being joined */
#define ZEXT_TRANSFER_RECEIVING ((zext_transfer_phase_t)1)
/* the last transfer completed; its message is held */
#define ZEXT_TRANSFER_COMPLETE ((zext_transfer_phase_t)2)

/* What a sender does after the message that carried the largest transfer
 * number its field holds (zext_transfer_sender_options_t's rollover). */
typedef uint8_t zext_transfer_rollover_t;
/* refuse the next message */
#define ZEXT_TRANSFER_ROLLOVER_REFUSE ((zext_transfer_rollover_t)0)
/* go back to first_transfer */
#define ZEXT_TRANSFER_ROLLOVER_RESTART ((zext_transfer_rollover_t)1)

/* ================================================ the receiver
 *
 * A TRANSFER is one message of the program's, up to a size the program
 * states, carried as SEGMENTS: each segment is the payload of one frame that
 * an end-to-end protection profile protects (zext/e2e.h), and is itself a
 * header a segment profile describes (where the chunk sits, how large the
 * whole is, which transfer it belongs to) and the chunk.
 * Requires: transfer-receiver. Stable.
 *
 * THE RECEIVER judges each frame with the e2e receiver it was handed, reads
 * an intact frame's payload as a segment of the segment profile, and joins
 * the segments of each stream in storage the program lends: per stream the
 * longest message and one bit per segment of it. A stream joins one transfer
 * at a time; a segment of another transfer begins the next and lets the open
 * one go, a segment of the transfer before it is late. Nothing is allocated
 * per frame: the handle's own state is allocated once, when it is made.
 *
 * THE STREAMS are the protection's: the stream the program names under
 * indexed keying, the sender slot the protection chose under sender keying.
 * The shape's streams is the protection's count, and the storage is that
 * many times zext_transfer_receiver_storage_size of one stream.
 *
 * THE OFFSET of a segment counts bytes, or segments of the shape's
 * segment_bytes when the segment profile states "offset_unit": "segments"
 * (its "segment_bytes" is then the shape's). A profile with a "last" field
 * has each segment's flag held to where its chunk ends.
 *
 * TIME is the program's time base given at creation, held until the drop, or
 * the library's monotonic clock for a NULL one, read in milliseconds and
 * extended past the 32-bit wrap by the receiver. A transfer that stores no
 * segment for longer than silence_ms, or that is open longer than whole_ms
 * after its first segment, is let go (0: no limit); a frame looks at its own
 * stream's time, and zext_transfer_receiver_poll at every stream's.
 *
 * WHAT THE PROGRAM IS TOLD. Every frame answers in a receipt; a completed
 * transfer's message is pointed at there, and a transfer let go is named
 * there with what ended it. The same two are told to the program's closure,
 * when it gave one, as they happen, so a program may poll the receipts, take
 * the closure, or both.
 *
 * OWNERSHIP. The receiver is the program's from _new_in until _drop, which
 * leaves the null state; the storage is the receiver's until the drop
 * returns. A completed message points into that storage and is valid until
 * the stream's next receive or reset, or the drop. The receiver takes the e2e
 * receiver and the closure on every path. A refusal string is the program's
 * to drop.
 *
 * THREADS. One receiver may be called from several threads, each function
 * under its lock. The time base and the closure run inside that lock, on the
 * calling thread, so neither may call a function of its own receiver.
 * @arm(single-threaded)
 * A call of a session's functions on another thread meanwhile is a second call
 * at once (session.h).
 * @arm-end
 */

typedef struct zext_owned_transfer_receiver_t {
  void *_handle;
} zext_owned_transfer_receiver_t;
typedef struct zext_loaned_transfer_receiver_t {
  void *_handle;
} zext_loaned_transfer_receiver_t;
typedef struct zext_moved_transfer_receiver_t {
  zext_owned_transfer_receiver_t _this;
} zext_moved_transfer_receiver_t;

/* How large a transfer may be and how it is cut. */
typedef struct zext_transfer_shape_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t total_max;   /* the longest message, in bytes, at least 1 */
  size_t segment_bytes; /* the bytes every segment but a transfer's last
                           carries, at least 1 */
  size_t streams;     /* the protection's streams, or sender slots */
} zext_transfer_shape_t;

/* How a receiver lets an open transfer go; 0 states no limit. */
typedef struct zext_transfer_receiver_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  uint32_t silence_ms; /* the longest silence after the last segment stored */
  uint32_t whole_ms;   /* the longest time after a transfer's first segment */
} zext_transfer_receiver_options_t;

/* The answer to one frame: 72 bytes on a 64-bit target, 56 on a 32-bit one,
 * with no padding. A number that does not apply is 0. */
typedef struct zext_transfer_receipt_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t transfer;       /* the segment's transfer number */
  uint64_t ended_transfer; /* the transfer this frame let go, when ended is
                              not ZEXT_TRANSFER_ENDING_NONE */
  uint64_t missing;        /* the open transfer's segments still missing
                              below the furthest one stored */
  size_t stream;           /* the stream it was joined in */
  size_t ended_received;   /* the bytes the transfer let go had received */
  const uint8_t *message;  /* the joined message, for an outcome that
                              completed one; NULL otherwise */
  size_t message_len;
  zext_transfer_outcome_t outcome; /* ZEXT_TRANSFER_FIRST ... _UNSLOTTED */
  zext_transfer_refusal_t refusal; /* for ZEXT_TRANSFER_REFUSED */
  zext_transfer_ending_t ended;    /* what let a transfer go, if any */
  bool out_of_order; /* stored behind a segment that lies after it */
  uint8_t reserved[4];
} zext_transfer_receipt_t;

/* What a receiver has done since it was made, across its streams, each count
 * stopping at its largest value. */
typedef struct zext_transfer_counts_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t completed;   /* transfers completed */
  uint64_t superseded;  /* open transfers a new one let go */
  uint64_t timed_out;   /* open transfers a limit let go */
  uint64_t reset;       /* open transfers a reset let go */
  uint64_t duplicates;  /* segments already held */
  uint64_t late;        /* segments of a previous transfer */
  uint64_t refused;     /* segments refused */
  uint64_t not_intact;  /* frames the protection judged not intact */
  uint64_t not_segment; /* intact frames whose payload is no segment */
  uint64_t unslotted;   /* intact frames of a sender no slot
                           holds */
} zext_transfer_counts_t;

/* One transfer completed or let go, as the closure reads it: 56 bytes on a
 * 64-bit target, 40 on a 32-bit one, with no padding. It and the message it
 * points to are valid only for the call. */
typedef struct zext_transfer_event_t {
  size_t struct_size; /* the bytes the library filled (THE STRUCTS A
                         CALLBACK IS HANDED, at zext_declaration_event_t in
                         routing.h) */
  size_t stream;     /* the stream it was joined in */
  const uint8_t *message; /* the joined message when it completed; NULL when
                             it was let go */
  size_t received;   /* the bytes it had received: the whole when it
                        completed */
  uint64_t transfer; /* its number */
  uint64_t total;    /* the message's whole length */
  zext_transfer_ending_t ending; /* ZEXT_TRANSFER_ENDING_NONE for a
                                    completed transfer */
  uint8_t reserved[7]; /* zero */
} zext_transfer_event_t;

#if defined(ZEXT_FEATURE_TRANSFER_RECEIVER) && ZEXT_FEATURE_TRANSFER_RECEIVER == 1
/* The bytes of storage one stream of shape takes: the longest message, then
 * one bit per segment of it. Z_OK; ZEXT_ERR_NULL for a NULL shape or out;
 * Z_EINVAL for a struct_size short of the base, a total_max or
 * segment_bytes of 0, or a size past what one object may span. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_receiver_storage_size(
    const zext_transfer_shape_t *shape, size_t *out);

/* No limit on either time. */
ZEXT_API void ZEXT_CALL zext_transfer_receiver_options_default(
    zext_transfer_receiver_options_t *this_);

/* A receiver over len bytes at storage, laid out as shape says, judging each
 * frame with protection and reading each payload as a segment of
 * segment_profile_json, its time read from time_base (NULL: the library's
 * clock), made as options says (NULL: the defaults), telling on_transfer (may
 * be NULL) of each transfer completed or let go. It takes protection and
 * on_transfer on every path, and this_ holds the null state on every error;
 * refusal may be NULL.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL this_, storage, shape or
 * segment_profile_json, a NULL or dropped protection, or a dropped time base;
 * ZEXT_ERR_UNSUPPORTED for a time base in a build without the time base's
 * functions; Z_EINVAL for text that is not UTF-8, a struct_size short of its
 * base, a shape refused as zext_transfer_receiver_storage_size refuses it,
 * or a storage shorter than streams times the size of one stream;
 * ZEXT_ERR_CONFIG_INVALID_VALUE (-89) for a segment profile refused, a shape
 * whose streams is not the protection's, or segment_bytes that are not the
 * profile's, refusal saying why; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap
 * has no room for the receiver. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_receiver_new_in(
    zext_owned_transfer_receiver_t *this_, uint8_t *storage, size_t len,
    const zext_transfer_shape_t *shape, zext_moved_e2e_receiver_t *protection,
    const char *segment_profile_json, const zext_loaned_time_base_t *time_base,
    const zext_transfer_receiver_options_t *options,
    zext_moved_closure_transfer_t *on_transfer, z_owned_string_t *refusal);

/* Judge frame, received now on stream (0 under sender keying), join its
 * segment, and write the receipt; verdict (may be NULL) receives the
 * protection's verdict. The closure is told first of a transfer the frame let
 * go, then of the one it completed.
 *
 * Z_OK with the receipt, whatever its outcome; Z_EINVAL for no such stream
 * (receipt zeroed, nothing moved) and for a struct_size short of its base,
 * nothing written then; ZEXT_ERR_NULL for a NULL or dropped receiver, a NULL
 * receipt, or a NULL frame with a length. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_receiver_receive(
    const zext_loaned_transfer_receiver_t *this_, size_t stream,
    const uint8_t *frame, size_t len, zext_transfer_receipt_t *receipt,
    zext_e2e_verdict_t *verdict);

/* Judge every stream's open transfer at the time now and let go those whose
 * time ran out, telling the closure of each; out_ended (may be NULL) receives
 * how many. Z_OK; ZEXT_ERR_NULL for a NULL or dropped receiver. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_receiver_poll(
    const zext_loaned_transfer_receiver_t *this_, size_t *out_ended);

/* Forget the stream's transfers and its held message, the counts kept; an open
 * transfer is let go and told to the closure. Z_OK; ZEXT_ERR_NULL for a NULL or
 * dropped receiver; Z_EINVAL for no such stream. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_receiver_reset(
    zext_loaned_transfer_receiver_t *this_, size_t stream);

/* Where the stream stands, written to out (zeroed on every error):
 * ZEXT_TRANSFER_IDLE, _RECEIVING or _COMPLETE. Z_OK; Z_EINVAL for no such
 * stream; ZEXT_ERR_NULL for a NULL or dropped receiver or a NULL out. Since
 * revision @abi-revision(one-value-by-its-code). */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_receiver_get_phase(
    const zext_loaned_transfer_receiver_t *this_, size_t stream,
    zext_transfer_phase_t *out);

/* What the receiver has done, written to out. Z_OK; ZEXT_ERR_NULL for a NULL
 * or dropped receiver or a NULL out; Z_EINVAL for a struct_size short of the
 * base, nothing written then. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_receiver_get_counts(
    const zext_loaned_transfer_receiver_t *this_, zext_transfer_counts_t *out);

ZEXT_API const zext_loaned_transfer_receiver_t *ZEXT_CALL
zext_transfer_receiver_loan(const zext_owned_transfer_receiver_t *this_);
ZEXT_API zext_loaned_transfer_receiver_t *ZEXT_CALL
zext_transfer_receiver_loan_mut(zext_owned_transfer_receiver_t *this_);
ZEXT_API zext_moved_transfer_receiver_t *ZEXT_CALL
zext_transfer_receiver_move(zext_owned_transfer_receiver_t *this_);
/* The storage is the program's again once it returns, the time base's hold
 * has ended and the closure's drop has run. Not from the closure or the time
 * base. */
ZEXT_API void ZEXT_CALL
zext_transfer_receiver_drop(zext_moved_transfer_receiver_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_transfer_receiver_null(zext_owned_transfer_receiver_t *this_);
ZEXT_API bool ZEXT_CALL zext_internal_transfer_receiver_check(
    const zext_owned_transfer_receiver_t *this_);
#endif /* ZEXT_FEATURE_TRANSFER_RECEIVER */

/* ================================================ the sender
 *
 * THE SENDER cuts one message into the segments a segment profile describes
 * (segment_bytes each, the last the rest), protects each on one stream of the
 * e2e sender it was handed (zext/e2e.h), and puts each frame on a publisher or
 * hands it to the program's visitor, in order.
 * Requires: transfer-sender. Stable.
 *
 * A message either part would refuse (empty, longer than the profile's
 * total_max, more segments than the protection's counter has frames left, a
 * value past its field, a transfer number spent under
 * ZEXT_TRANSFER_ROLLOVER_REFUSE) is refused before any segment and moves
 * neither the transfer number nor the counter. Once the first frame went out
 * the number is used, and a frame that fails stops the transfer there.
 *
 * Nothing is allocated per message: the area a segment and its frame are
 * written into is allocated once, when the sender is made.
 *
 * OWNERSHIP. The sender is the program's from _new until _drop, which leaves
 * the null state; it takes the e2e sender on every path. A refusal string is
 * the program's to drop.
 *
 * THREADS. One sender may be called from several threads, each function under
 * its lock, so the frames of two messages never interleave; a visitor runs
 * inside that lock and must not call its own sender.
 * @arm(single-threaded)
 * A call of a session's functions on another thread meanwhile, another
 * sender's put among them, is a second call at once (session.h).
 * @arm-end
 */

typedef struct zext_owned_transfer_sender_t {
  void *_handle;
} zext_owned_transfer_sender_t;
typedef struct zext_loaned_transfer_sender_t {
  void *_handle;
} zext_loaned_transfer_sender_t;
typedef struct zext_moved_transfer_sender_t {
  zext_owned_transfer_sender_t _this;
} zext_moved_transfer_sender_t;

/* How a sender is made: 16 bytes and two words, with no padding. */
typedef struct zext_transfer_sender_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t stream;           /* the protection's stream the frames count on */
  uint64_t first_transfer; /* the number the first message carries */
  zext_transfer_rollover_t rollover; /* ZEXT_TRANSFER_ROLLOVER_* */
  uint8_t reserved[7];     /* zero */
} zext_transfer_sender_options_t;

/* How far one put or split went. */
typedef struct zext_transfer_result_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t transfer; /* the number the segments carried; 0 when refused */
  size_t segments;   /* how many segments the message was cut into; 0 when
                        refused */
  size_t sent;       /* how many frames went out */
} zext_transfer_result_t;

/* What a split hands each protected frame to, with the context the split was
 * given last. frame is valid only during the call. Anything but
 * Z_OK stops the transfer, and the split returns it. */
typedef z_result_t ZEXT_CALL
zext_transfer_frame_fn(const uint8_t *frame, size_t len, void *context);

#if defined(ZEXT_FEATURE_TRANSFER_SENDER) && ZEXT_FEATURE_TRANSFER_SENDER == 1
/* A first transfer of 0 on stream 0, refusing after the largest number. */
ZEXT_API void ZEXT_CALL
zext_transfer_sender_options_default(zext_transfer_sender_options_t *this_);

/* A sender that cuts each message into segments of segment_bytes as
 * segment_profile_json describes, with the program's fields in values_json,
 * and protects each on options' stream of protection, made as options says
 * (NULL: the defaults). It takes protection on every path, and this_ holds the
 * null state on every error; refusal may be NULL.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL this_, segment_profile_json or values_json,
 * or a NULL or dropped protection; Z_EINVAL for text that is not UTF-8, a
 * struct_size short of the base, or a rollover this library does not know;
 * ZEXT_ERR_UNSUPPORTED for a reserved byte of options set;
 * ZEXT_ERR_CONFIG_INVALID_VALUE (-89) for a segment profile or values refused,
 * a segment_bytes of 0 or not the profile's, a stream the protection does not
 * keep, or a segment whose frame the protection's length field cannot state,
 * refusal saying why; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap has no room
 * for the sender. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_sender_new(
    zext_owned_transfer_sender_t *this_, zext_moved_e2e_sender_t *protection,
    const char *segment_profile_json, const char *values_json,
    size_t segment_bytes, const zext_transfer_sender_options_t *options,
    z_owned_string_t *refusal);

/* Cut message into segments and put each protected frame on publisher, in
 * order. result and refusal may be NULL; refusal holds the null state when
 * every frame went out and says why otherwise.
 *
 * Z_OK when every frame was put; Z_EINVAL when the message was refused before
 * any segment (no number used) or a frame could not be protected after the
 * transfer started (result.sent says how far it went); the code of the put
 * that failed, after result.sent frames; ZEXT_ERR_NULL for a NULL or dropped
 * sender, a NULL publisher, or a NULL message with a length. A result whose
 * struct_size is short of the base is refused with Z_EINVAL before anything
 * is sent, nothing written to it. A frame one peer took and another missed does
 * not stop the message: the code of the first such frame is answered once every
 * frame was put. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_sender_put(
    const zext_loaned_transfer_sender_t *this_,
    const z_loaned_publisher_t *publisher, const uint8_t *message, size_t len,
    zext_transfer_result_t *result, z_owned_string_t *refusal);

/* As zext_transfer_sender_put, each protected frame handed to emit with
 * context in place of a put; what emit returned when it returned anything but
 * Z_OK, and ZEXT_ERR_NULL for a NULL emit. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_sender_split(
    const zext_loaned_transfer_sender_t *this_, const uint8_t *message,
    size_t len, zext_transfer_frame_fn *emit, void *context,
    zext_transfer_result_t *result, z_owned_string_t *refusal);

/* The bytes of the largest frame, written to out (zeroed on every error): the
 * protection's header, the segment header and a whole segment. Z_OK; ZEXT_ERR_NULL for a NULL or dropped sender or a
 * NULL out. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_sender_get_frame_size(
    const zext_loaned_transfer_sender_t *this_, size_t *out);

/* The number the next message carries, written to out (zeroed on every error).
 * Z_OK; ZEXT_ERR_NOT_FOUND when the largest was sent and the sender does not
 * restart; ZEXT_ERR_NULL for a NULL or dropped sender or a NULL out. Since
 * revision @abi-revision(renamed-past-a-changed-answer). */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_sender_get_next_number(
    const zext_loaned_transfer_sender_t *this_, uint64_t *out);

/* Make value the number the next message carries; a value past the transfer
 * field is refused by the next message. Z_OK; ZEXT_ERR_NULL for a NULL or
 * dropped sender. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_sender_set_next(
    zext_loaned_transfer_sender_t *this_, uint64_t value);

ZEXT_API const zext_loaned_transfer_sender_t *ZEXT_CALL
zext_transfer_sender_loan(const zext_owned_transfer_sender_t *this_);
ZEXT_API zext_loaned_transfer_sender_t *ZEXT_CALL
zext_transfer_sender_loan_mut(zext_owned_transfer_sender_t *this_);
ZEXT_API zext_moved_transfer_sender_t *ZEXT_CALL
zext_transfer_sender_move(zext_owned_transfer_sender_t *this_);
/* Not from a visitor. */
ZEXT_API void ZEXT_CALL
zext_transfer_sender_drop(zext_moved_transfer_sender_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_transfer_sender_null(zext_owned_transfer_sender_t *this_);
ZEXT_API bool ZEXT_CALL zext_internal_transfer_sender_check(
    const zext_owned_transfer_sender_t *this_);
#endif /* ZEXT_FEATURE_TRANSFER_SENDER */

/* ================================================ pointer types of the functions */

typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_receiver_storage_size_t)(
    const zext_transfer_shape_t *shape, size_t *out);
typedef void (ZEXT_CALL *zext_pfn_transfer_receiver_options_default_t)(
    zext_transfer_receiver_options_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_receiver_new_in_t)(
    zext_owned_transfer_receiver_t *this_, uint8_t *storage, size_t len,
    const zext_transfer_shape_t *shape, zext_moved_e2e_receiver_t *protection,
    const char *segment_profile_json, const zext_loaned_time_base_t *time_base,
    const zext_transfer_receiver_options_t *options,
    zext_moved_closure_transfer_t *on_transfer, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_receiver_receive_t)(
    const zext_loaned_transfer_receiver_t *this_, size_t stream,
    const uint8_t *frame, size_t len, zext_transfer_receipt_t *receipt,
    zext_e2e_verdict_t *verdict);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_receiver_poll_t)(
    const zext_loaned_transfer_receiver_t *this_, size_t *out_ended);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_receiver_reset_t)(
    zext_loaned_transfer_receiver_t *this_, size_t stream);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_receiver_get_phase_t)(
    const zext_loaned_transfer_receiver_t *this_, size_t stream,
    zext_transfer_phase_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_receiver_get_counts_t)(
    const zext_loaned_transfer_receiver_t *this_, zext_transfer_counts_t *out);
typedef const zext_loaned_transfer_receiver_t *(
    ZEXT_CALL *zext_pfn_transfer_receiver_loan_t)(
    const zext_owned_transfer_receiver_t *this_);
typedef zext_loaned_transfer_receiver_t *(
    ZEXT_CALL *zext_pfn_transfer_receiver_loan_mut_t)(
    zext_owned_transfer_receiver_t *this_);
typedef zext_moved_transfer_receiver_t *(
    ZEXT_CALL *zext_pfn_transfer_receiver_move_t)(
    zext_owned_transfer_receiver_t *this_);
typedef void (ZEXT_CALL *zext_pfn_transfer_receiver_drop_t)(
    zext_moved_transfer_receiver_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_transfer_receiver_null_t)(
    zext_owned_transfer_receiver_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_transfer_receiver_check_t)(
    const zext_owned_transfer_receiver_t *this_);
typedef void (ZEXT_CALL *zext_pfn_transfer_sender_options_default_t)(
    zext_transfer_sender_options_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_sender_new_t)(
    zext_owned_transfer_sender_t *this_, zext_moved_e2e_sender_t *protection,
    const char *segment_profile_json, const char *values_json,
    size_t segment_bytes, const zext_transfer_sender_options_t *options,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_sender_put_t)(
    const zext_loaned_transfer_sender_t *this_,
    const z_loaned_publisher_t *publisher, const uint8_t *message, size_t len,
    zext_transfer_result_t *result, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_sender_split_t)(
    const zext_loaned_transfer_sender_t *this_, const uint8_t *message,
    size_t len, zext_transfer_frame_fn *emit, void *context,
    zext_transfer_result_t *result, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_sender_get_frame_size_t)(
    const zext_loaned_transfer_sender_t *this_, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_sender_get_next_number_t)(
    const zext_loaned_transfer_sender_t *this_, uint64_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_sender_set_next_t)(
    zext_loaned_transfer_sender_t *this_, uint64_t value);
typedef const zext_loaned_transfer_sender_t *(
    ZEXT_CALL *zext_pfn_transfer_sender_loan_t)(
    const zext_owned_transfer_sender_t *this_);
typedef zext_loaned_transfer_sender_t *(
    ZEXT_CALL *zext_pfn_transfer_sender_loan_mut_t)(
    zext_owned_transfer_sender_t *this_);
typedef zext_moved_transfer_sender_t *(
    ZEXT_CALL *zext_pfn_transfer_sender_move_t)(
    zext_owned_transfer_sender_t *this_);
typedef void (ZEXT_CALL *zext_pfn_transfer_sender_drop_t)(
    zext_moved_transfer_sender_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_transfer_sender_null_t)(
    zext_owned_transfer_sender_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_transfer_sender_check_t)(
    const zext_owned_transfer_sender_t *this_);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_TRANSFER_H */

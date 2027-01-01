/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/e2e.h -- end-to-end protection of the program's payload and reception
 * supervision per stream.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_E2E_H
#define INCLUDE_ZEXT_E2E_H

#include "api.h"
#include "errors.h"
#include "handles.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* Where a supervisor's two gates stand (zext_stream_supervisor_get_phase). */
typedef uint8_t zext_stream_phase_t;
/* no poll has had a clock */
#define ZEXT_STREAM_UNCLOCKED ((zext_stream_phase_t)0)
/* the start delay runs */
#define ZEXT_STREAM_DELAYING ((zext_stream_phase_t)1)
/* the condition does not hold */
#define ZEXT_STREAM_INACTIVE ((zext_stream_phase_t)2)
/* every poll judges the streams */
#define ZEXT_STREAM_ACTIVE ((zext_stream_phase_t)3)

/* What a loss carries: the build's e2e-supervision-notify policy
 * (zext_stream_supervisor_get_notify). */
typedef uint8_t zext_stream_notify_t;
#define ZEXT_STREAM_NOTIFY_STATUS_ONLY ((zext_stream_notify_t)0)
#define ZEXT_STREAM_NOTIFY_LAST_VALUE ((zext_stream_notify_t)1)

/* What a sender does after a stream's largest counter. */
typedef uint8_t zext_e2e_rollover_t;
/* refuse a stream's next frame */
#define ZEXT_E2E_ROLLOVER_REFUSE ((zext_e2e_rollover_t)0)
/* count on from zero */
#define ZEXT_E2E_ROLLOVER_WRAP ((zext_e2e_rollover_t)1)

/* How a receiver's streams are chosen. */
typedef uint8_t zext_e2e_keying_t;
/* the program names the stream */
#define ZEXT_E2E_KEYING_INDEXED ((zext_e2e_keying_t)0)
/* a slot per sender, in arrival order (e2e-sender-demux) */
#define ZEXT_E2E_KEYING_SENDERS_ARRIVAL ((zext_e2e_keying_t)1)
/* a slot per listed sender (e2e-sender-demux) */
#define ZEXT_E2E_KEYING_SENDERS_BOUND ((zext_e2e_keying_t)2)

/* What a verdict's status says. */
typedef uint8_t zext_e2e_status_t;
/* intact, and the next frame */
#define ZEXT_E2E_OK ((zext_e2e_status_t)0)
/* intact, and the stream's baseline */
#define ZEXT_E2E_FIRST ((zext_e2e_status_t)1)
/* intact, the same counter again */
#define ZEXT_E2E_REPEATED ((zext_e2e_status_t)2)
/* intact, a step above the largest gap */
#define ZEXT_E2E_OUT_OF_RANGE ((zext_e2e_status_t)3)
/* either of the two, under a profile that reports them as one */
#define ZEXT_E2E_COUNTER_ERROR ((zext_e2e_status_t)4)
/* not intact: failed says which check */
#define ZEXT_E2E_INTEGRITY ((zext_e2e_status_t)5)
/* intact, of a sender no slot holds: unslotted says why */
#define ZEXT_E2E_UNSLOTTED ((zext_e2e_status_t)6)
/* no frame in the cycle (zext_e2e_receiver_judge_no_data). Since revision
 * @abi-revision(e2egaps-1207). */
#define ZEXT_E2E_NO_NEW_DATA ((zext_e2e_status_t)7)

/* The bits of a verdict's failed. */
typedef uint16_t zext_e2e_failed_t;
#define ZEXT_E2E_FAILED_CRC ((zext_e2e_failed_t)1)
/* the identifier is not the expected one */
#define ZEXT_E2E_FAILED_IDENT ((zext_e2e_failed_t)2)
/* the length field disagrees with the frame */
#define ZEXT_E2E_FAILED_LENGTH ((zext_e2e_failed_t)4)
/* ends before the header does */
#define ZEXT_E2E_FAILED_SHORT ((zext_e2e_failed_t)8)
/* a field or part the profile's judge.expect lists is not the expected one.
 * Since revision @abi-revision(e2egaps-1207). */
#define ZEXT_E2E_FAILED_FIELD ((zext_e2e_failed_t)16)
/* the frame's size lies outside the profile's frame bounds. Since revision
 * @abi-revision(e2egaps-1207). */
#define ZEXT_E2E_FAILED_SIZE ((zext_e2e_failed_t)32)

/* The values of a verdict's unslotted. */
typedef uint8_t zext_e2e_unslotted_t;
#define ZEXT_E2E_SLOTTED ((zext_e2e_unslotted_t)0)
/* the bound list does not name the sender */
#define ZEXT_E2E_NOT_LISTED ((zext_e2e_unslotted_t)1)
/* every slot is another sender's */
#define ZEXT_E2E_SLOTS_FULL ((zext_e2e_unslotted_t)2)

/* The bits of a verdict's has: which of its numbers hold a value (0
 * otherwise). */
typedef uint16_t zext_e2e_has_t;
#define ZEXT_E2E_HAS_COUNTER ((zext_e2e_has_t)1)
#define ZEXT_E2E_HAS_STEP ((zext_e2e_has_t)2)
#define ZEXT_E2E_HAS_KIND ((zext_e2e_has_t)4)
#define ZEXT_E2E_HAS_RESULT ((zext_e2e_has_t)8)
#define ZEXT_E2E_HAS_SENDER ((zext_e2e_has_t)16)
#define ZEXT_E2E_HAS_STREAM ((zext_e2e_has_t)32)
#define ZEXT_E2E_HAS_SILENCE ((zext_e2e_has_t)64)

/* ================================================ reception supervision
 *
 * Reception supervision per stream: whether each periodic stream a program
 * receives keeps arriving. Requires: e2e-supervision. Stable.
 *
 * A stream is one message, of one instance, from one sender. The program adds
 * each with its period and a factor, and its deadline is their product: a
 * stream not received for longer than that is LOST. A loss is told once to the
 * program's callback (an edge, not a level), and the stream's error count and
 * the node's each go up by one, stopping at 255.
 *
 * WHEN ANYTHING IS JUDGED. Nothing is judged until start_delay_ms has passed
 * since the first poll, and then only while the program's
 * condition holds (zext_stream_supervisor_set_condition; it holds until the
 * program says otherwise). Each time the two come to hold together, every
 * stream that can time out has its deadline counted again from that poll and
 * every error count is reset to 0, so a stream that never arrived is lost one
 * deadline after the activation. An awaited stream can time out from the
 * start; one that is not is supervised from its first reception.
 *
 * ABSENT SENDERS. A sender the program marks absent has none of its streams
 * judged, and a loss one was in is withdrawn without being told, until it is
 * marked present again, which counts their deadlines from that moment. The
 * sender is a number of the program's own, given with each stream.
 *
 * STORAGE. The table lies in storage of the program's (STORAGE OF THE
 * PROGRAM'S in zext.h): one row per stream, and under the build's
 * e2e-supervision-notify policy last-value one cell per stream, where its last
 * payload is kept for the loss to hand back. The supervisor owns it until it is
 * dropped. The streams are at most the process's E2E_SUPERVISED_STREAMS
 * (zext_runtime_limits_apply_document), itself at most the build's: a longer
 * table is refused when it is asked for.
 *
 * TIME is milliseconds in 32 bits that wrap, which the library derives from
 * the program's time base given at creation (zext/node.h), or reads from its
 * own monotonic clock when the program gives none.
 *
 * THE POLL is the program's to call on its own cadence, as a program that
 * steps its sessions does.
 * @arm(multi-threaded)
 * zext_stream_supervisor_start_task has the library poll on a task of its own
 * instead.
 * @arm-end
 *
 * THREADS. One supervisor may be called from several threads, each function
 * under its lock. The time base and the closure run inside that lock on the
 * thread that polls, so neither may call a function of its own supervisor.
 * @arm(multi-threaded)
 * Two such calls are answered, and wait for nothing on whichever thread polls:
 * zext_stream_supervisor_stop_task, refused with ZEXT_ERR_GENERIC while the
 * library's task runs, as Z_OK from it says the task has ended; and
 * zext_stream_supervisor_start_task, refused with ZEXT_ERR_GENERIC while
 * another thread starts or stops the task.
 * @arm-end
 * @arm(single-threaded)
 * A call of a session's functions on another thread meanwhile is a second call
 * at once (session.h).
 * @arm-end
 */

/* One loss, as the callback reads it: 40 bytes on a 64-bit target, 24 on a
 * 32-bit one, with no padding. It and the value it points to are valid only for the call. */
typedef struct zext_stream_loss_t {
  size_t struct_size;   /* the bytes the library filled (THE STRUCTS A
                           CALLBACK IS HANDED, at zext_declaration_event_t in
                           routing.h) */
  const uint8_t *value; /* under last-value the stream's last payload; NULL
                           under status-only or when none was kept */
  size_t value_len;
  uint32_t stream;      /* the number zext_stream_supervisor_add gave it */
  uint32_t sender;      /* the sender it was added with */
  uint8_t errors;       /* the stream's error count, this loss included */
  uint8_t node_errors;  /* the node's error count, this loss included */
  uint8_t reserved[sizeof(size_t) - 2]; /* zero */
} zext_stream_loss_t;

typedef struct zext_owned_stream_supervisor_t {
  void *_handle;
} zext_owned_stream_supervisor_t;
typedef struct zext_loaned_stream_supervisor_t {
  void *_handle;
} zext_loaned_stream_supervisor_t;
typedef struct zext_moved_stream_supervisor_t {
  zext_owned_stream_supervisor_t _this;
} zext_moved_stream_supervisor_t;

/* The storage a supervisor of slot_count streams takes, wherever it begins,
 * written to out (0 on every error); under last-value with a cell of value_cell
 * bytes for each stream's last payload (not read under status-only). Z_OK;
 * ZEXT_ERR_NULL for a NULL out; Z_EINVAL for a slot_count of 0 or past 2^32 - 1,
 * and under last-value for such a value_cell; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for
 * a size past what an object may take.
 * Since revision @abi-revision(supervisor-storage-told-its-length). */
#if defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1
ZEXT_API z_result_t ZEXT_CALL zext_stream_supervisor_storage_size(
    size_t slot_count, size_t value_cell, size_t *out);

/* A supervisor of no stream yet, for slot_count streams, made in the len bytes
 * at storage, which may start at any address and hold anything, and are the
 * program's again once the supervisor is dropped. value_cell is as for
 * zext_stream_supervisor_storage_size. It reads the time of time_base, which it
 * holds until it is dropped, or the library's monotonic clock for a NULL one;
 * the start delay runs from its first poll. this_ holds the null state on
 * every error.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL this_ or storage, or a dropped time base;
 * ZEXT_ERR_UNSUPPORTED for a time base in a build without the time base's
 * functions; Z_EINVAL for a slot_count or a value_cell
 * zext_stream_supervisor_storage_size refuses, a len short of what it answers,
 * or a start delay past 2147483647; ZEXT_ERR_OVERFLOW for a slot_count past the
 * process's E2E_SUPERVISED_STREAMS; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap
 * has no room for the supervisor.
 * Since revision @abi-revision(supervisor-storage-told-its-length). */
ZEXT_API z_result_t ZEXT_CALL zext_stream_supervisor_new_in(
    zext_owned_stream_supervisor_t *this_, void *storage, size_t len,
    size_t slot_count, size_t value_cell, uint32_t start_delay_ms,
    const zext_loaned_time_base_t *time_base);

/* Supervise a stream of period_ms that may miss factor periods, from sender,
 * and write its number to out_stream (which may be NULL). An awaited stream can
 * time out before its first reception. A stream of a sender marked absent is
 * absent with it.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL or dropped supervisor; Z_EINVAL for a
 * period or factor of 0, or a deadline past 2147483646 ms; ZEXT_ERR_OVERFLOW when
 * every slot has its stream. */
ZEXT_API z_result_t ZEXT_CALL
zext_stream_supervisor_add(zext_loaned_stream_supervisor_t *this_,
                           uint32_t period_ms, uint16_t factor, uint32_t sender,
                           bool awaited, uint32_t *out_stream);

/* The stream was received now, carrying payload (NULL with 0 for none), which
 * is kept under last-value. A loss it was in is over.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL or dropped supervisor, or a NULL payload with a
 * length; Z_EINVAL for a stream there is none of; ZEXT_ERR_OVERFLOW under
 * last-value for a payload longer than the cell: the reception counts, the
 * value is not kept. */
ZEXT_API z_result_t ZEXT_CALL
zext_stream_supervisor_received(const zext_loaned_stream_supervisor_t *this_,
                                uint32_t stream, const uint8_t *payload,
                                size_t len);

/* Whether the program's condition holds. Z_OK; ZEXT_ERR_NULL for a NULL or
 * dropped supervisor. */
ZEXT_API z_result_t ZEXT_CALL zext_stream_supervisor_set_condition(
    zext_loaned_stream_supervisor_t *this_, bool holds);

/* Mark a sender present or absent. The error counts are left as they are.
 * Z_OK, also when it already was; ZEXT_ERR_NULL for a NULL or dropped supervisor;
 * Z_EINVAL when no stream was added with that sender. */
ZEXT_API z_result_t ZEXT_CALL zext_stream_supervisor_set_sender_present(
    zext_loaned_stream_supervisor_t *this_, uint32_t sender, bool present);

/* Set the closure each loss is told to, or clear it with a NULL one; a loss
 * is counted either way. The closure is taken on every path: the one it
 * replaces is dropped, and on a refusal it is dropped before this returns.
 * It must be safe to call from the thread that polls for as long as it is
 * set. Z_OK; ZEXT_ERR_NULL for a NULL or dropped supervisor. */
ZEXT_API z_result_t ZEXT_CALL zext_stream_supervisor_set_callback(
    zext_loaned_stream_supervisor_t *this_,
    zext_moved_closure_stream_loss_t *callback);

/* Look at every stream now and tell the callback once for each newly lost;
 * out_told (which may be NULL) receives how many. Z_OK; ZEXT_ERR_NULL for a NULL
 * or dropped supervisor. */
ZEXT_API z_result_t ZEXT_CALL
zext_stream_supervisor_poll(const zext_loaned_stream_supervisor_t *this_,
                            size_t *out_told);

/* The stream's error count, written to out (zeroed on every error). Z_OK;
 * ZEXT_ERR_NULL for a NULL or dropped supervisor or a NULL out; Z_EINVAL for a
 * stream there is none of. */
ZEXT_API z_result_t ZEXT_CALL zext_stream_supervisor_get_stream_errors(
    const zext_loaned_stream_supervisor_t *this_, uint32_t stream,
    uint8_t *out);

/* The node's error count since the last activation, which stops at 255; where
 * the two gates stand, ZEXT_STREAM_UNCLOCKED, _DELAYING, _INACTIVE or _ACTIVE;
 * and what a loss carries, ZEXT_STREAM_NOTIFY_STATUS_ONLY or _LAST_VALUE. Each
 * is written to out, zeroed on every error. Z_OK; ZEXT_ERR_NULL for a NULL or
 * dropped supervisor or a NULL out. Since revision
 * @abi-revision(one-value-by-its-code). */
ZEXT_API z_result_t ZEXT_CALL zext_stream_supervisor_get_node_errors(
    const zext_loaned_stream_supervisor_t *this_, uint8_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_stream_supervisor_get_phase(const zext_loaned_stream_supervisor_t *this_,
                                 zext_stream_phase_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_stream_supervisor_get_notify(const zext_loaned_stream_supervisor_t *this_,
                                  zext_stream_notify_t *out);

#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1
/* The library polls every period_ms on a task of its own until stopped or
 * dropped; the callback then runs on that task. Z_OK; ZEXT_ERR_NULL for a NULL or
 * dropped supervisor; Z_EINVAL for a period of 0 or a task already
 * running; ZEXT_ERR_SYSTEM_TASK_FAILED when the host gave no thread, as
 * z_task_init answers; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap has no room
 * for it. Z_OK from the stop says the task has ended, to each thread that stops
 * it, however many do at once, and also when none runs. What each answers from
 * the callback and the time base is at THREADS; a refusal starts and stops
 * nothing. */
ZEXT_API z_result_t ZEXT_CALL
zext_stream_supervisor_start_task(const zext_loaned_stream_supervisor_t *this_,
                                  uint32_t period_ms);
ZEXT_API z_result_t ZEXT_CALL
zext_stream_supervisor_stop_task(const zext_loaned_stream_supervisor_t *this_);
#endif

ZEXT_API const zext_loaned_stream_supervisor_t *ZEXT_CALL
zext_stream_supervisor_loan(const zext_owned_stream_supervisor_t *this_);
ZEXT_API zext_loaned_stream_supervisor_t *ZEXT_CALL
zext_stream_supervisor_loan_mut(zext_owned_stream_supervisor_t *this_);
ZEXT_API zext_moved_stream_supervisor_t *ZEXT_CALL
zext_stream_supervisor_move(zext_owned_stream_supervisor_t *this_);
/* Stops the task first; the storage is the program's again once it returns,
 * the time base's hold has ended and the closure's drop has run. Not from the
 * closure or the time base. */
ZEXT_API void ZEXT_CALL
zext_stream_supervisor_drop(zext_moved_stream_supervisor_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_stream_supervisor_null(zext_owned_stream_supervisor_t *this_);
ZEXT_API bool ZEXT_CALL zext_internal_stream_supervisor_check(
    const zext_owned_stream_supervisor_t *this_);
#endif /* ZEXT_FEATURE_E2E_SUPERVISION */

/* End-to-end protection of the program's payload: a header in front of it
 * that lets a receiver judge whether the frame is the one its sender built
 * (a CRC, an identifier, a length) and whether it is the next one (a
 * counter). The header is described by a PROFILE the program hands over as
 * JSON text, with the rules a receiver judges by; the library holds no
 * deployment's layout or constants. Stable.
 *
 * THE SENDER (e2e-sender capability) protects a payload under the profile and
 * the program's header values, which are fixed when it is made: every field
 * but the CRC, the length and the counter, in the values text the profile
 * describes, and "@address" for the fields and parts the profile derives from
 * the node's address. It keeps a counter for each stream it sends on (the
 * instances of one message); a frame that is built carries the stream's next
 * value, a refused one consumes none. With crc_cache a stream keeps its last
 * frame, and protecting an unchanged payload again gives the same bytes
 * without the full CRC computation.
 *
 * THE RECEIVER (e2e-receiver capability) judges each frame it is handed in the
 * state it keeps per stream, in storage it allocates once when it is made, and
 * writes a verdict; the payload is reported whatever the verdict, and whether
 * a sample reaches the application is the program's choice. Its streams are
 * named by the program (one per message or instance), or, with the
 * e2e-sender-demux capability, kept one per sender, chosen by the sender
 * identity of the profile's message cell: slots taken in arrival order by
 * intact frames, or bound to a list of senders. An intact frame of a sender no
 * slot holds is judged in no stream and counted. One that fails a check is
 * ZEXT_E2E_INTEGRITY whichever sender it names, as that number may be what is
 * damaged; it is judged in a stream where a slot holds the number.
 *
 * A profile whose counter states "judge": false has the counter read and not
 * judged: the verdict reports it and its step, the stream keeps it as its last
 * counter, and every intact frame is ZEXT_E2E_OK, the first one and the same
 * counter again included. The parts of the message cell a frame must carry
 * may be stated for one frame (zext_e2e_receiver_judge_cell), in place of the
 * values the receiver was made with.
 *
 * OWNERSHIP AND THREADS. As for the segment sender: owned from *_new until
 * *_drop, which leaves the null state; the functions take the loan; a refusal
 * string is the program's to drop. One handle may be called from several
 * threads.
 * @arm(single-threaded)
 * A call of a session's functions on another thread meanwhile is a second call
 * at once (session.h).
 * @arm-end
 */

typedef struct zext_owned_e2e_sender_t {
  void *_handle;
} zext_owned_e2e_sender_t;
typedef struct zext_loaned_e2e_sender_t {
  void *_handle;
} zext_loaned_e2e_sender_t;
typedef struct zext_moved_e2e_sender_t {
  zext_owned_e2e_sender_t _this;
} zext_moved_e2e_sender_t;

/* The options of a sender, read by zext_e2e_sender_new under SIZED STRUCTS
 * (zext.h): the program sets struct_size, takes the defaults from
 * zext_e2e_sender_options_default and changes what it needs. */
typedef struct zext_e2e_sender_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t streams;         /* how many streams, at least 1 */
  uint64_t first_counter; /* the first frame of every stream carries it */
  zext_e2e_rollover_t rollover; /* ZEXT_E2E_ROLLOVER_* */
  bool crc_cache;         /* keep each stream's last frame */
  uint8_t reserved[6];    /* zero */
} zext_e2e_sender_options_t;

/* The parts of the profile's message cell one frame states for itself, in
 * place of the values the sender was made with: each value is taken when its
 * states_ flag is set. A node that answers several peers on one message states
 * each answer's peer, kind and result here, and every answer takes the
 * stream's one counter. A receiver is handed the same struct for the parts it
 * expects of one frame (zext_e2e_receiver_judge_cell). Since revision
 * @abi-revision(e2egaps-1207). */
typedef struct zext_e2e_cell_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t kind;      /* the cell's kind part */
  uint64_t result;    /* the cell's result part */
  uint64_t sender;    /* the cell's sender identity part */
  bool states_kind;   /* the frame states kind */
  bool states_result; /* the frame states result */
  bool states_sender; /* the frame states sender */
  uint8_t reserved[5]; /* zero */
} zext_e2e_cell_t;

/* One stream, a first counter of 0, refuse after the largest, no cache. */
#if defined(ZEXT_FEATURE_E2E_SENDER) && ZEXT_FEATURE_E2E_SENDER == 1
ZEXT_API void ZEXT_CALL
zext_e2e_sender_options_default(zext_e2e_sender_options_t *this_);

/* A sender for profile_json with the fixed header values values_json, made as
 * options says (NULL: the defaults). this_ holds the null state on every
 * error; refusal may be NULL and, on ZEXT_ERR_CONFIG_INVALID_VALUE (-89), holds
 * the reason, beginning "profile" or "values" and naming the place.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL this_, profile_json or values_json; Z_EINVAL
 * (-75) for text that is not UTF-8 or an unknown rollover;
 * ZEXT_ERR_CONFIG_INVALID_VALUE for a profile, values text or option refused (no
 * stream, a first counter the counter field cannot hold, values that state
 * the counter or leave a field out); ZEXT_ERR_SYSTEM_OUT_OF_MEMORY, refusal
 * left null, when the heap has no room for the sender. */
ZEXT_API z_result_t ZEXT_CALL
zext_e2e_sender_new(zext_owned_e2e_sender_t *this_, const char *profile_json,
                    const char *values_json,
                    const zext_e2e_sender_options_t *options,
                    z_owned_string_t *refusal);

/* The size of the frame that protects payload_len bytes. Z_OK; ZEXT_ERR_NULL. */
ZEXT_API z_result_t ZEXT_CALL
zext_e2e_sender_get_frame_size(const zext_loaned_e2e_sender_t *this_,
                               size_t payload_len, size_t *out);

/* Protect payload on stream: the frame written to out (room for capacity
 * bytes), its length to written, the counter it carries to counter (may be
 * NULL). Z_OK; ZEXT_ERR_OVERFLOW (-74) when capacity is less than the frame;
 * Z_EINVAL (-75) when the frame is refused (no such stream, the stream sent its
 * largest value and does not wrap, a payload longer than the length field
 * describes, a payload shorter than the bytes the profile places before the
 * header, a frame outside the profile's frame size bounds), refusal saying
 * why; ZEXT_ERR_NULL for a NULL sender, out or
 * written, or a NULL payload with a length. Anything but Z_OK writes nothing
 * to out and consumes no counter value. The frame is written into out where
 * it lies, so out must not overlap payload. */
ZEXT_API z_result_t ZEXT_CALL
zext_e2e_sender_protect(const zext_loaned_e2e_sender_t *this_, size_t stream,
                        const uint8_t *payload, size_t len, uint8_t *out,
                        size_t capacity, size_t *written, uint64_t *counter,
                        z_owned_string_t *refusal);

/* zext_e2e_sender_protect of a frame that states the parts of the message
 * cell cell gives, on the stream's one counter: the frame takes the stream's
 * next value whichever cell it carries. As zext_e2e_sender_protect, and also
 * ZEXT_ERR_NULL for a NULL cell; Z_EINVAL for a cell whose struct_size is
 * short of the base, or a part the frame cannot state (one the profile's
 * cell does not name, one derived from the node's address, a value that does
 * not fit its part), refusal saying why; ZEXT_ERR_UNSUPPORTED for a reserved
 * byte of cell set. Anything but Z_OK writes nothing to out and consumes no
 * counter value. Since revision @abi-revision(e2egaps-1207). */
ZEXT_API z_result_t ZEXT_CALL zext_e2e_sender_protect_cell(
    const zext_loaned_e2e_sender_t *this_, size_t stream,
    const zext_e2e_cell_t *cell, const uint8_t *payload, size_t len,
    uint8_t *out, size_t capacity, size_t *written, uint64_t *counter,
    z_owned_string_t *refusal);

/* The counter the stream's next frame carries, written to out (zeroed on every
 * error). Z_OK; ZEXT_ERR_NOT_FOUND when the stream is spent; Z_EINVAL for no
 * such stream; ZEXT_ERR_NULL for a NULL argument or a dropped sender. Since
 * revision @abi-revision(renamed-past-a-changed-answer). */
ZEXT_API z_result_t ZEXT_CALL
zext_e2e_sender_get_next_counter(const zext_loaned_e2e_sender_t *this_,
                                 size_t stream, uint64_t *out);

/* Make value the stream's next counter. Z_OK; Z_EINVAL for a value the counter
 * field cannot hold or no such stream; ZEXT_ERR_NULL. */
ZEXT_API z_result_t ZEXT_CALL
zext_e2e_sender_set_next(zext_loaned_e2e_sender_t *this_, size_t stream,
                         uint64_t value);

ZEXT_API const zext_loaned_e2e_sender_t *ZEXT_CALL
zext_e2e_sender_loan(const zext_owned_e2e_sender_t *this_);
ZEXT_API zext_loaned_e2e_sender_t *ZEXT_CALL
zext_e2e_sender_loan_mut(zext_owned_e2e_sender_t *this_);
ZEXT_API zext_moved_e2e_sender_t *ZEXT_CALL
zext_e2e_sender_move(zext_owned_e2e_sender_t *this_);
ZEXT_API void ZEXT_CALL zext_e2e_sender_drop(zext_moved_e2e_sender_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_e2e_sender_null(zext_owned_e2e_sender_t *this_);
ZEXT_API bool ZEXT_CALL
zext_internal_e2e_sender_check(const zext_owned_e2e_sender_t *this_);
#endif /* ZEXT_FEATURE_E2E_SENDER */

typedef struct zext_owned_e2e_receiver_t {
  void *_handle;
} zext_owned_e2e_receiver_t;
typedef struct zext_loaned_e2e_receiver_t {
  void *_handle;
} zext_loaned_e2e_receiver_t;
typedef struct zext_moved_e2e_receiver_t {
  zext_owned_e2e_receiver_t _this;
} zext_moved_e2e_receiver_t;

/* The options of a receiver, read by zext_e2e_receiver_new under SIZED
 * STRUCTS (zext.h): the program sets struct_size, takes the defaults from
 * zext_e2e_receiver_options_default and changes what it needs. */
typedef struct zext_e2e_receiver_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  const uint64_t *senders; /* the bound list, BORROWED for the call */
  size_t senders_len;
  size_t streams;         /* streams, or sender slots, at least 1 */
  uint64_t max_gap;       /* the largest gap, at most the profile's ceiling;
                             0 for the profile's own */
  zext_e2e_keying_t keying; /* ZEXT_E2E_KEYING_* */
  uint8_t reserved[7];    /* zero */
} zext_e2e_receiver_options_t;

/* One stream named by the program, the profile's gap. */
#if defined(ZEXT_FEATURE_E2E_RECEIVER) && ZEXT_FEATURE_E2E_RECEIVER == 1
ZEXT_API void ZEXT_CALL
zext_e2e_receiver_options_default(zext_e2e_receiver_options_t *this_);
#endif

/* The verdict on one frame. The payload is frame + payload_offset, for
 * payload_len bytes, whatever the status; under a profile that places the
 * header after an offset (frame.header_offset), the payload's first bytes are
 * the frame's first ones, before the header, and these are the rest. */
typedef struct zext_e2e_verdict_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t stream;     /* the stream or slot it was judged in */
  size_t payload_offset;
  size_t payload_len;
  uint64_t counter;
  uint64_t step;     /* from the stream's baseline */
  uint64_t kind;     /* the message cell's parts */
  uint64_t result;
  uint64_t sender;
  uint64_t silence_ms;
  zext_e2e_failed_t failed;       /* ZEXT_E2E_FAILED_* bits */
  zext_e2e_has_t has;             /* ZEXT_E2E_HAS_* bits */
  zext_e2e_status_t status;       /* ZEXT_E2E_OK ... _NO_NEW_DATA */
  bool timeout;                   /* the stream is silent past the profile's
                                     timeout, this frame judged: never for one
                                     that ends the silence (_OK, _FIRST,
                                     _OUT_OF_RANGE), whose silence_ms says how
                                     long it was; a repeated frame and one that
                                     failed a check end none. A silence is told
                                     while it lasts by
                                     zext_e2e_receiver_judge_no_data. Never
                                     when the profile's timeout_ms is 0, which
                                     states no timeout */
  zext_e2e_unslotted_t unslotted; /* ZEXT_E2E_SLOTTED, _NOT_LISTED or
                                     _SLOTS_FULL */
  uint8_t reserved;
} zext_e2e_verdict_t;

/* The intact frames a receiver judged in no slot, by reason
 * (e2e-sender-demux). */
typedef struct zext_e2e_receiver_counts_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t not_listed; /* of a sender a bound list does not name */
  uint64_t full;       /* of a sender for whom every slot was taken */
} zext_e2e_receiver_counts_t;

/* A receiver of profile_json's frames, made as options says (NULL: the
 * defaults). expected_json gives the identifier the profile's judge.ident
 * names and the fields or parts its judge.expect lists, in the shape of a
 * sender's values text (other fields it states are not read); it may be NULL
 * when the profile judges none of them. this_ holds
 * the null state on every error; refusal may be NULL.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL this_ or profile_json; Z_EINVAL (-75) for text
 * that is not UTF-8, an unknown keying, or a NULL senders with a length;
 * ZEXT_ERR_UNSUPPORTED for sender keying in a build without
 * e2e-sender-demux; ZEXT_ERR_CONFIG_INVALID_VALUE (-89) for a profile, expected
 * text or option refused (no stream, a gap above the profile's ceiling or for
 * a profile whose counter is not judged, sender keying under a cell with no
 * sender, more slots than E2E_SENDER_SLOTS, a bound list that does not fit),
 * refusal saying why; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY, refusal left null, when
 * the heap has no room for the receiver. */
#if defined(ZEXT_FEATURE_E2E_RECEIVER) && ZEXT_FEATURE_E2E_RECEIVER == 1
ZEXT_API z_result_t ZEXT_CALL
zext_e2e_receiver_new(zext_owned_e2e_receiver_t *this_,
                      const char *profile_json, const char *expected_json,
                      const zext_e2e_receiver_options_t *options,
                      z_owned_string_t *refusal);

/* Judge frame, received at now_ms (the program's clock) on stream; under
 * sender keying stream is 0 and the receiver chooses. Z_OK with the verdict;
 * Z_EINVAL for no such stream (out zeroed, nothing moved); ZEXT_ERR_NULL for a
 * NULL receiver or out, or a NULL frame with a length. */
ZEXT_API z_result_t ZEXT_CALL
zext_e2e_receiver_judge(const zext_loaned_e2e_receiver_t *this_, size_t stream,
                        const uint8_t *frame, size_t len, uint64_t now_ms,
                        zext_e2e_verdict_t *out);

/* zext_e2e_receiver_judge of a frame of which cell states the parts of the
 * message cell expected, each in place of the receiver's expected value for
 * this frame alone: a program whose check of each frame is told the kind, the
 * result or the peer it waits for, on one stream for every answer. A stated
 * part replaces its bits in the field of the profile's judge.expect that
 * judges it; the identifier, the length and every other listed field or part
 * are judged as the receiver was made. As zext_e2e_receiver_judge, and also
 * ZEXT_ERR_NULL for a NULL cell; Z_EINVAL for a cell whose struct_size is
 * short of the base, or a part the receiver cannot expect (one the
 * profile's cell does not name, one derived from the node's address, one no
 * field of judge.expect judges, a value that does not fit its part), out
 * zeroed and nothing moved; ZEXT_ERR_UNSUPPORTED for a reserved byte of cell
 * set. With e2e-cell-expect. Since revision
 * @abi-revision(e2e-expected-per-frame). */
#if defined(ZEXT_FEATURE_E2E_CELL_EXPECT) && ZEXT_FEATURE_E2E_CELL_EXPECT == 1
ZEXT_API z_result_t ZEXT_CALL zext_e2e_receiver_judge_cell(
    const zext_loaned_e2e_receiver_t *this_, size_t stream,
    const zext_e2e_cell_t *cell, const uint8_t *frame, size_t len,
    uint64_t now_ms, zext_e2e_verdict_t *out);
#endif

/* The verdict on a cycle in which stream received no frame, at now_ms:
 * ZEXT_E2E_NO_NEW_DATA, with the stream's timeout and silence then; it moves
 * nothing. Under sender keying stream is a slot. Z_OK; Z_EINVAL for no such
 * stream (out zeroed); ZEXT_ERR_NULL for a NULL receiver or out. Since
 * revision @abi-revision(e2egaps-1207). */
ZEXT_API z_result_t ZEXT_CALL
zext_e2e_receiver_judge_no_data(const zext_loaned_e2e_receiver_t *this_,
                                size_t stream, uint64_t now_ms,
                                zext_e2e_verdict_t *out);

/* Hold counter as the last counter stream accepted, so its next intact frame
 * is judged as a step from it rather than becoming the baseline: a stream that
 * starts from a known counter. Under sender keying stream is a slot. Z_OK;
 * Z_EINVAL for no such stream or a counter the counter field cannot hold
 * (nothing changed); ZEXT_ERR_NULL for a NULL receiver. Since revision
 * @abi-revision(e2egaps-1207). */
ZEXT_API z_result_t ZEXT_CALL
zext_e2e_receiver_preset_counter(const zext_loaned_e2e_receiver_t *this_,
                                 size_t stream, uint64_t counter);

/* With e2e-sender-demux: how many frames were judged in no slot, by reason,
 * written to out (Z_OK; ZEXT_ERR_NULL for a NULL receiver or out; Z_EINVAL
 * for a struct_size short of the base, nothing written then), and the
 * sender a slot holds, written to out and zeroed on every error (Z_OK;
 * ZEXT_ERR_NOT_FOUND when no sender holds it, a free slot or no such slot;
 * ZEXT_ERR_NULL for a NULL argument or a dropped receiver). The second since
 * revision @abi-revision(renamed-past-a-changed-answer). */
#if defined(ZEXT_FEATURE_E2E_SENDER_DEMUX) && ZEXT_FEATURE_E2E_SENDER_DEMUX == 1
ZEXT_API z_result_t ZEXT_CALL
zext_e2e_receiver_get_counts(const zext_loaned_e2e_receiver_t *this_,
                             zext_e2e_receiver_counts_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_e2e_receiver_get_slot_sender_id(const zext_loaned_e2e_receiver_t *this_,
                                     size_t slot, uint64_t *out);
#endif

ZEXT_API const zext_loaned_e2e_receiver_t *ZEXT_CALL
zext_e2e_receiver_loan(const zext_owned_e2e_receiver_t *this_);
ZEXT_API zext_moved_e2e_receiver_t *ZEXT_CALL
zext_e2e_receiver_move(zext_owned_e2e_receiver_t *this_);
ZEXT_API void ZEXT_CALL
zext_e2e_receiver_drop(zext_moved_e2e_receiver_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_e2e_receiver_null(zext_owned_e2e_receiver_t *this_);
ZEXT_API bool ZEXT_CALL
zext_internal_e2e_receiver_check(const zext_owned_e2e_receiver_t *this_);
#endif /* ZEXT_FEATURE_E2E_RECEIVER */

/* ================================================ a session's protection
 *
 * A session opened from a config whose document states zext/e2e (see
 * zext_config_apply_document) protects each put on a key of a protected
 * message its node publishes and judges each sample of one it subscribes to,
 * once, before any subscriber is handed it. Since revision
 * @abi-revision(cfge2e-1207-config-e2e). */

/* The verdict the session's judge gave sample, written to out. Z_OK;
 * ZEXT_ERR_NOT_FOUND for a sample of a key no protected message of the node
 * names, a delete, a frame of no stream of its message, a sample of a
 * session whose config states no zext/e2e and a clone of a sample, out
 * zeroed; Z_EINVAL for a struct_size short of the base, nothing written
 * then; ZEXT_ERR_NULL for a NULL sample or out. Requires: config-e2e. */
#if defined(ZEXT_FEATURE_CONFIG_E2E) && ZEXT_FEATURE_CONFIG_E2E == 1
ZEXT_API z_result_t ZEXT_CALL
zext_sample_get_e2e_verdict(const z_loaned_sample_t *sample,
                            zext_e2e_verdict_t *out);

/* The reception supervisor the session was opened with, over the streams
 * the catalog of its config's zext/e2e supervises for the node; the program
 * sets its callback, its condition and the senders present, and polls it,
 * with the functions above, as it would one it made, and never drops it: the
 * session holds it until z_close. NULL for a NULL session and one whose node
 * receives no supervised stream. Requires: config-e2e and e2e-supervision. */
#if defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1
ZEXT_API zext_loaned_stream_supervisor_t *ZEXT_CALL
zext_session_get_stream_supervisor(const z_loaned_session_t *session);
#endif
#endif /* ZEXT_FEATURE_CONFIG_E2E */

/* ================================================ pointer types of the functions */

typedef z_result_t (ZEXT_CALL *zext_pfn_stream_supervisor_storage_size_t)(
    size_t slot_count, size_t value_cell, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_stream_supervisor_new_in_t)(
    zext_owned_stream_supervisor_t *this_, void *storage, size_t len,
    size_t slot_count, size_t value_cell, uint32_t start_delay_ms,
    const zext_loaned_time_base_t *time_base);
typedef z_result_t (ZEXT_CALL *zext_pfn_stream_supervisor_add_t)(
    zext_loaned_stream_supervisor_t *this_, uint32_t period_ms, uint16_t factor,
    uint32_t sender, bool awaited, uint32_t *out_stream);
typedef z_result_t (ZEXT_CALL *zext_pfn_stream_supervisor_received_t)(
    const zext_loaned_stream_supervisor_t *this_, uint32_t stream,
    const uint8_t *payload, size_t len);
typedef z_result_t (ZEXT_CALL *zext_pfn_stream_supervisor_set_condition_t)(
    zext_loaned_stream_supervisor_t *this_, bool holds);
typedef z_result_t (ZEXT_CALL *zext_pfn_stream_supervisor_set_sender_present_t)(
    zext_loaned_stream_supervisor_t *this_, uint32_t sender, bool present);
typedef z_result_t (ZEXT_CALL *zext_pfn_stream_supervisor_set_callback_t)(
    zext_loaned_stream_supervisor_t *this_,
    zext_moved_closure_stream_loss_t *callback);
typedef z_result_t (ZEXT_CALL *zext_pfn_stream_supervisor_poll_t)(
    const zext_loaned_stream_supervisor_t *this_, size_t *out_told);
typedef z_result_t (
    ZEXT_CALL *zext_pfn_stream_supervisor_get_stream_errors_t)(
    const zext_loaned_stream_supervisor_t *this_, uint32_t stream,
    uint8_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_stream_supervisor_get_node_errors_t)(
    const zext_loaned_stream_supervisor_t *this_, uint8_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_stream_supervisor_get_phase_t)(
    const zext_loaned_stream_supervisor_t *this_, zext_stream_phase_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_stream_supervisor_get_notify_t)(
    const zext_loaned_stream_supervisor_t *this_, zext_stream_notify_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_stream_supervisor_start_task_t)(
    const zext_loaned_stream_supervisor_t *this_, uint32_t period_ms);
typedef z_result_t (ZEXT_CALL *zext_pfn_stream_supervisor_stop_task_t)(
    const zext_loaned_stream_supervisor_t *this_);
typedef const zext_loaned_stream_supervisor_t *(
    ZEXT_CALL *zext_pfn_stream_supervisor_loan_t)(
    const zext_owned_stream_supervisor_t *this_);
typedef zext_loaned_stream_supervisor_t *(
    ZEXT_CALL *zext_pfn_stream_supervisor_loan_mut_t)(
    zext_owned_stream_supervisor_t *this_);
typedef zext_moved_stream_supervisor_t *(
    ZEXT_CALL *zext_pfn_stream_supervisor_move_t)(
    zext_owned_stream_supervisor_t *this_);
typedef void (ZEXT_CALL *zext_pfn_stream_supervisor_drop_t)(
    zext_moved_stream_supervisor_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_stream_supervisor_null_t)(
    zext_owned_stream_supervisor_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_stream_supervisor_check_t)(
    const zext_owned_stream_supervisor_t *this_);
typedef void (ZEXT_CALL *zext_pfn_e2e_sender_options_default_t)(
    zext_e2e_sender_options_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_sender_new_t)(
    zext_owned_e2e_sender_t *this_, const char *profile_json,
    const char *values_json, const zext_e2e_sender_options_t *options,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_sender_get_frame_size_t)(
    const zext_loaned_e2e_sender_t *this_, size_t payload_len, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_sender_protect_t)(
    const zext_loaned_e2e_sender_t *this_, size_t stream,
    const uint8_t *payload, size_t len, uint8_t *out, size_t capacity,
    size_t *written, uint64_t *counter, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_sender_protect_cell_t)(
    const zext_loaned_e2e_sender_t *this_, size_t stream,
    const zext_e2e_cell_t *cell, const uint8_t *payload, size_t len,
    uint8_t *out, size_t capacity, size_t *written, uint64_t *counter,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_sender_get_next_counter_t)(
    const zext_loaned_e2e_sender_t *this_, size_t stream, uint64_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_sender_set_next_t)(
    zext_loaned_e2e_sender_t *this_, size_t stream, uint64_t value);
typedef const zext_loaned_e2e_sender_t *(ZEXT_CALL *zext_pfn_e2e_sender_loan_t)(
    const zext_owned_e2e_sender_t *this_);
typedef zext_loaned_e2e_sender_t *(ZEXT_CALL *zext_pfn_e2e_sender_loan_mut_t)(
    zext_owned_e2e_sender_t *this_);
typedef zext_moved_e2e_sender_t *(ZEXT_CALL *zext_pfn_e2e_sender_move_t)(
    zext_owned_e2e_sender_t *this_);
typedef void (ZEXT_CALL *zext_pfn_e2e_sender_drop_t)(
    zext_moved_e2e_sender_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_e2e_sender_null_t)(
    zext_owned_e2e_sender_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_e2e_sender_check_t)(
    const zext_owned_e2e_sender_t *this_);
typedef void (ZEXT_CALL *zext_pfn_e2e_receiver_options_default_t)(
    zext_e2e_receiver_options_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_receiver_new_t)(
    zext_owned_e2e_receiver_t *this_, const char *profile_json,
    const char *expected_json, const zext_e2e_receiver_options_t *options,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_receiver_judge_t)(
    const zext_loaned_e2e_receiver_t *this_, size_t stream,
    const uint8_t *frame, size_t len, uint64_t now_ms, zext_e2e_verdict_t *out);
/* Since revision @abi-revision(e2e-expected-per-frame). */
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_receiver_judge_cell_t)(
    const zext_loaned_e2e_receiver_t *this_, size_t stream,
    const zext_e2e_cell_t *cell, const uint8_t *frame, size_t len,
    uint64_t now_ms, zext_e2e_verdict_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_receiver_judge_no_data_t)(
    const zext_loaned_e2e_receiver_t *this_, size_t stream, uint64_t now_ms,
    zext_e2e_verdict_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_receiver_preset_counter_t)(
    const zext_loaned_e2e_receiver_t *this_, size_t stream, uint64_t counter);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_receiver_get_counts_t)(
    const zext_loaned_e2e_receiver_t *this_, zext_e2e_receiver_counts_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_e2e_receiver_get_slot_sender_id_t)(
    const zext_loaned_e2e_receiver_t *this_, size_t slot, uint64_t *out);
typedef const zext_loaned_e2e_receiver_t *(
    ZEXT_CALL *zext_pfn_e2e_receiver_loan_t)(
    const zext_owned_e2e_receiver_t *this_);
typedef zext_moved_e2e_receiver_t *(ZEXT_CALL *zext_pfn_e2e_receiver_move_t)(
    zext_owned_e2e_receiver_t *this_);
typedef void (ZEXT_CALL *zext_pfn_e2e_receiver_drop_t)(
    zext_moved_e2e_receiver_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_e2e_receiver_null_t)(
    zext_owned_e2e_receiver_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_e2e_receiver_check_t)(
    const zext_owned_e2e_receiver_t *this_);
/* Since revision @abi-revision(cfge2e-1207-config-e2e). */
typedef z_result_t (ZEXT_CALL *zext_pfn_sample_get_e2e_verdict_t)(
    const z_loaned_sample_t *sample, zext_e2e_verdict_t *out);
typedef zext_loaned_stream_supervisor_t *(
    ZEXT_CALL *zext_pfn_session_get_stream_supervisor_t)(
    const z_loaned_session_t *session);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_E2E_H */

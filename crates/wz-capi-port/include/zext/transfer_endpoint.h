/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/transfer_endpoint.h -- a node that sends and receives messages
 * larger than a sample by a transfer protocol the program describes.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_TRANSFER_ENDPOINT_H
#define INCLUDE_ZEXT_TRANSFER_ENDPOINT_H

#include "api.h"
#include "errors.h"
#include "handles.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* What a message of a transfer is (zext_transfer_put_t's kind). */
typedef uint8_t zext_transfer_class_t;
#define ZEXT_TRANSFER_CLASS_OFFER ((zext_transfer_class_t)0)
#define ZEXT_TRANSFER_CLASS_ANSWER ((zext_transfer_class_t)1)
#define ZEXT_TRANSFER_CLASS_PIECE ((zext_transfer_class_t)2)
#define ZEXT_TRANSFER_CLASS_END ((zext_transfer_class_t)3)
#define ZEXT_TRANSFER_CLASS_END_ANSWER ((zext_transfer_class_t)4)
#define ZEXT_TRANSFER_CLASS_ABORT ((zext_transfer_class_t)5)
#define ZEXT_TRANSFER_CLASS_ABORT_ANSWER ((zext_transfer_class_t)6)

/* Whom a sample is put to. */
typedef uint8_t zext_transfer_to_t;
/* whoever subscribes to the channel's key */
#define ZEXT_TRANSFER_TO_KEY ((zext_transfer_to_t)0)
/* the one node the put names, over the link that reaches it */
#define ZEXT_TRANSFER_TO_NODE ((zext_transfer_to_t)1)

/* What came of a put (zext_transfer_endpoint_settle). */
typedef uint8_t zext_transfer_put_outcome_t;
/* the session took it */
#define ZEXT_TRANSFER_PUT_SENT ((zext_transfer_put_outcome_t)0)
/* no link reaches the node it is for */
#define ZEXT_TRANSFER_PUT_UNREACHABLE ((zext_transfer_put_outcome_t)1)
/* the session could not take it now; it is asked for again after the next
 * poll. Since revision @abi-revision(transfer-endpoint-stall) */
#define ZEXT_TRANSFER_PUT_LATER ((zext_transfer_put_outcome_t)2)

/* What an event tells (zext_transfer_endpoint_event_t's kind). */
typedef uint8_t zext_transfer_endpoint_event_kind_t;
/* no event: what a function that found none leaves */
#define ZEXT_TRANSFER_EVENT_NONE ((zext_transfer_endpoint_event_kind_t)0)
/* a message was received whole: whole and whole_len, until given back; asks
 * says whether the program is to keep or reject it first with
 * zext_transfer_endpoint_judge, told so where the options' judges is set */
#define ZEXT_TRANSFER_EVENT_RECEIVED ((zext_transfer_endpoint_event_kind_t)1)
/* a message being received never became whole: failure says why */
#define ZEXT_TRANSFER_EVENT_FAILED ((zext_transfer_endpoint_event_kind_t)2)
/* a message sent is over for one of its receivers: end says how */
#define ZEXT_TRANSFER_EVENT_RECEIVER_ENDED \
  ((zext_transfer_endpoint_event_kind_t)3)
/* a message sent is over for every receiver: its bytes are the program's */
#define ZEXT_TRANSFER_EVENT_OVER ((zext_transfer_endpoint_event_kind_t)4)
/* a transfer is offered and holds place: asks says whether the program is to
 * take or refuse it with zext_transfer_endpoint_admit. Told where the
 * options' decides is set. Since revision
 * @abi-revision(transfer-endpoint-decides) */
#define ZEXT_TRANSFER_EVENT_OFFERED ((zext_transfer_endpoint_event_kind_t)5)

/* How a receiver of a message sent came out (the event's end). */
typedef uint8_t zext_transfer_endpoint_end_t;
/* it said it has the message */
#define ZEXT_TRANSFER_END_RELEASED ((zext_transfer_endpoint_end_t)0)
/* every piece was sent, and the protocol has nothing it says to that: the
 * session took them for the links it has, a multicast group's among them,
 * and what a group was given says nothing of who has it */
#define ZEXT_TRANSFER_END_SENT ((zext_transfer_endpoint_end_t)1)
/* every piece was sent, and it never said it has the message */
#define ZEXT_TRANSFER_END_UNCONFIRMED ((zext_transfer_endpoint_end_t)2)
/* it refused the message: the offer of it, or the message once every piece
 * was sent (its answer to the end was not that it has it) */
#define ZEXT_TRANSFER_END_REFUSED ((zext_transfer_endpoint_end_t)3)
/* it never answered the offer */
#define ZEXT_TRANSFER_END_UNANSWERED ((zext_transfer_endpoint_end_t)4)
/* it gave the transfer up */
#define ZEXT_TRANSFER_END_ABORTED ((zext_transfer_endpoint_end_t)5)
/* no link reaches it */
#define ZEXT_TRANSFER_END_GONE ((zext_transfer_endpoint_end_t)6)
/* the program gave the message up, or a number of it outgrew its place */
#define ZEXT_TRANSFER_END_CANCELLED ((zext_transfer_endpoint_end_t)7)
/* nothing it was owed could be put for as long as the endpoint allows; since
 * revision @abi-revision(transfer-endpoint-stall) */
#define ZEXT_TRANSFER_END_STALLED ((zext_transfer_endpoint_end_t)8)

/* What a receiver answered an offer, or the end of a transfer, by the
 * protocol's word for it (zext_transfer_endpoint_event_t's answer). Since revision
 * @abi-revision(transfer-endpoint-answers). */
typedef uint8_t zext_transfer_answer_t;
/* it answered none, or none the protocol names */
#define ZEXT_TRANSFER_ANSWER_NONE ((zext_transfer_answer_t)0)
/* "accepted": it took the transfer */
#define ZEXT_TRANSFER_ANSWER_ACCEPTED ((zext_transfer_answer_t)1)
/* "no_room": no room for the message now */
#define ZEXT_TRANSFER_ANSWER_NO_ROOM ((zext_transfer_answer_t)2)
/* "busy": as many transfers under way as it takes; asked again */
#define ZEXT_TRANSFER_ANSWER_BUSY ((zext_transfer_answer_t)3)
/* "unsupported": it takes no message of the target offered, or none at all */
#define ZEXT_TRANSFER_ANSWER_UNSUPPORTED ((zext_transfer_answer_t)4)
/* "invalid_size": it can never take a message of that size */
#define ZEXT_TRANSFER_ANSWER_INVALID_SIZE ((zext_transfer_answer_t)5)
/* "invalid_parameter": the offer broke the protocol */
#define ZEXT_TRANSFER_ANSWER_INVALID_PARAMETER ((zext_transfer_answer_t)6)
/* "not_held": asked the end of a transfer, it does not hold the message
 * whole; an answer to an end, never to an offer. Since revision
 * @abi-revision(transfer-endpoint-not-held) */
#define ZEXT_TRANSFER_ANSWER_NOT_HELD ((zext_transfer_answer_t)7)

/* What ended a message being received before it was whole. */
typedef uint8_t zext_transfer_failure_t;
/* a piece said the message cannot become whole */
#define ZEXT_TRANSFER_FAILURE_BROKEN ((zext_transfer_failure_t)0)
/* its sender said it had sent every piece, and one had not arrived */
#define ZEXT_TRANSFER_FAILURE_INCOMPLETE ((zext_transfer_failure_t)1)
/* its sender gave it up */
#define ZEXT_TRANSFER_FAILURE_ABORTED ((zext_transfer_failure_t)2)
/* it was silent for longer than it may */
#define ZEXT_TRANSFER_FAILURE_LEASE ((zext_transfer_failure_t)3)
/* the program gave it up */
#define ZEXT_TRANSFER_FAILURE_CANCELLED ((zext_transfer_failure_t)4)
/* a piece of it was written in another version of the protocol; since
 * revision @abi-revision(transfer-endpoint-keys) */
#define ZEXT_TRANSFER_FAILURE_VERSION ((zext_transfer_failure_t)5)
/* no link reaches its sender any more; since revision
 * @abi-revision(transfer-endpoint-keys) */
#define ZEXT_TRANSFER_FAILURE_GONE ((zext_transfer_failure_t)6)
/* the program rejected it whole (zext_transfer_endpoint_judge); since revision
 * @abi-revision(transfer-endpoint-judges) */
#define ZEXT_TRANSFER_FAILURE_REJECTED ((zext_transfer_failure_t)7)

/* Why an endpoint gives a transfer up, as the abort it sends says, by the
 * protocol's word for it (zext_transfer_endpoint_judge's reason). Since
 * revision @abi-revision(transfer-endpoint-judges). */
typedef uint8_t zext_transfer_abort_reason_t;
/* none: the message is kept */
#define ZEXT_TRANSFER_ABORT_REASON_NONE ((zext_transfer_abort_reason_t)0)
/* "broken": the message cannot become whole, or the program will not take it */
#define ZEXT_TRANSFER_ABORT_REASON_BROKEN ((zext_transfer_abort_reason_t)1)
/* "lease": silent, or not judged, for longer than it may */
#define ZEXT_TRANSFER_ABORT_REASON_LEASE ((zext_transfer_abort_reason_t)2)
/* "gone": no link reaches the other side any more */
#define ZEXT_TRANSFER_ABORT_REASON_GONE ((zext_transfer_abort_reason_t)3)
/* a value of the protocol's own, stated beside the reason, whether the
 * protocol's description names it or not; since revision
 * @abi-revision(transfer-judge-states-a-value) */
#define ZEXT_TRANSFER_ABORT_REASON_STATED ((zext_transfer_abort_reason_t)4)

/* Which numbers of an event a message said (zext_transfer_endpoint_event_t's
 * has, bits). */
typedef uint16_t zext_transfer_has_t;
#define ZEXT_TRANSFER_HAS_SENDER ((zext_transfer_has_t)1)
#define ZEXT_TRANSFER_HAS_TARGET ((zext_transfer_has_t)2)
#define ZEXT_TRANSFER_HAS_TOTAL ((zext_transfer_has_t)4)
#define ZEXT_TRANSFER_HAS_REASON ((zext_transfer_has_t)8)
#define ZEXT_TRANSFER_HAS_RESULT ((zext_transfer_has_t)16)
/* since revision @abi-revision(transfer-endpoint-keys) */
#define ZEXT_TRANSFER_HAS_KEY ((zext_transfer_has_t)32)

/* ================================================ the endpoint
 *
 * A TRANSFER PROTOCOL is how an application moves one message larger than a
 * sample: the channels it puts on (each a key of the program's), the
 * messages it says on them (an offer, the answer, the pieces, the end and the
 * word on it, an abort) and where each number of a message lies. The program
 * hands it over as JSON text; the library holds no protocol of its own.
 * Requires: transfer-endpoint. Stable. Since revision
 * @abi-revision(transfer-endpoint).
 *
 * THE ENDPOINT is one node of such a protocol: it offers each message it
 * sends to its receivers, asks a busy one again, cuts the message into
 * pieces for those that took it and asks each whether it has it; it answers
 * an offer it has room for, joins the pieces in a place of the storage the
 * program lends and tells the program of the message whole. It keeps the
 * protocol's times: an answer awaited, a silent transfer given up, a place
 * that still names the transfer of a message given back.
 *
 * THE PROGRAM CARRIES THE SAMPLES. The endpoint opens no session and
 * declares nothing: the program hands it each sample it receives on the key
 * of one of the protocol's channels (zext_transfer_endpoint_receive, the
 * channel by its place in the protocol's list, zext_transfer_endpoint_find_
 * channel), and asks it for each sample it owes (zext_transfer_endpoint_next_
 * put), puts that sample on the channel's key, to the node it names when it
 * names one, and says what came of the put (zext_transfer_endpoint_settle).
 *
 * TIME is the program's: each function that moves one takes now_ms, milliseconds
 * of a clock the program chooses and never sets back, and
 * zext_transfer_endpoint_get_next_due says when zext_transfer_endpoint_poll
 * next has something to do.
 *
 * WHAT THE PROGRAM IS TOLD is pulled: zext_transfer_endpoint_next_event
 * hands out one event at a time, and no function calls into the program but
 * the wake a bound endpoint's options name.
 *
 * OWNERSHIP. The endpoint is the program's from _new_in until _drop, which
 * leaves the null state; the storage is the endpoint's until the drop
 * returns. A message sent is the caller's and read where it lies, so it is
 * kept unchanged until its ZEXT_TRANSFER_EVENT_OVER, or the drop. A message
 * received whole lies in the storage until it is given back
 * (zext_transfer_endpoint_give_back). A put's bytes lie in the endpoint's own
 * area until the next put is asked for. Nothing is allocated per sample or
 * per message: what the endpoint holds is allocated once, when it is made.
 * A refusal string is the program's to drop.
 *
 * THREADS. One endpoint may be called from several threads, each function
 * under its lock.
 * @arm(single-threaded)
 * A call of a session's functions on another thread meanwhile, another
 * endpoint's drive among them, is a second call at once (session.h).
 * @arm-end
 */

typedef struct zext_owned_transfer_endpoint_t {
  void *_handle;
} zext_owned_transfer_endpoint_t;
typedef struct zext_loaned_transfer_endpoint_t {
  void *_handle;
} zext_loaned_transfer_endpoint_t;
typedef struct zext_moved_transfer_endpoint_t {
  zext_owned_transfer_endpoint_t _this;
} zext_moved_transfer_endpoint_t;

/* How much an endpoint holds at once. */
typedef struct zext_transfer_endpoint_shape_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t messages;    /* messages being sent at once */
  size_t receivers;   /* receivers of all of them together */
  size_t places;      /* messages being received at once; 0: it only sends */
  size_t place_bytes; /* the longest message received, in bytes */
} zext_transfer_endpoint_shape_t;

/* How an endpoint conducts its transfers: 96 bytes on every target, with
 * no padding. A time is in milliseconds. */
typedef struct zext_transfer_endpoint_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t me;    /* the number this node is known by, sending and receiving */
  uint64_t id;    /* the id its transfers have, their counting bits apart */
  uint64_t first; /* the count of its first transfer's id */
  uint32_t piece_bytes;  /* the most bytes a piece carries: offered by a
                            sender, the most a receiver answers and takes;
                            0 as many as a sample of put_bytes holds. One
                            longer, or other than a size the protocol
                            states, is refused */
  uint32_t answer_ms;    /* how long an answer to an offer is awaited */
  uint32_t offers;       /* how often an offer is made in all */
  uint32_t busy_retries; /* how often a busy receiver is asked again */
  uint32_t retry_min_ms; /* the least time before it is asked again */
  uint32_t retry_max_ms; /* the most time before it is asked again */
  uint32_t end_ms;       /* how long a word on the end is awaited */
  uint32_t ends;         /* how often it is asked for in all; end_ms times
                            ends past a lease_ms not 0 is refused, so a
                            sender asks no longer than a receiver
                            remembers */
  uint32_t lease_ms;     /* how long a transfer may be silent where its
                            sender states no time; 0 for ever. A message
                            of the transfer is taken to arrive within it,
                            or never */
  uint32_t linger_ms;    /* how long a transfer that is over is still
                            named, at least: it is for twice the
                            transfer's lease since the last message of it
                            heard where that is longer. Its place is given
                            to the next transfer that needs one, and keeps
                            its name alone; a place that keeps the name of
                            a failed one still named is not given away
                            again before then, the next told busy. So
                            since revision
                            @abi-revision(transfer-endpoint-linger-names).
                            A piece of a failed one still named is of no
                            message: in "arrival" order, where none says
                            its place, each from its node up to the one
                            that says it is the last, where the protocol
                            has one say so, and named for that long since
                            it failed too. Its node is the one at the far
                            end of the link a sample came over, where the
                            program names it. That last one is told
                            ZEXT_TRANSFER_EVENT_FAILED again, of 0 bytes:
                            what it ended may have been the next message,
                            sent again under the name. Where more messages
                            failed, or found every place taken, than the
                            places keep the names of, no piece under an
                            unknown name opens a message until those lost
                            could be named no more: a whole one may be
                            passed over then, told as failed the same way
                            where a place can keep its name */
  uint32_t put_bytes;    /* the most bytes of one sample it puts; 0 the
                            default, 1400. Since revision
                            @abi-revision(transfer-endpoint-put-bytes) */
  uint32_t stall_ms;     /* how long a receiver may go with none of its puts
                            taken before it is given up; 0 the default,
                            500. Since revision
                            @abi-revision(transfer-endpoint-stall) */
  uint32_t decide_ms;    /* how long the program has to judge a transfer
                            offered before its sender is told the receiver
                            is busy; 0 the default, 500. Since revision
                            @abi-revision(transfer-endpoint-decides) */
  uint32_t judge_ms;     /* how long the program has to judge a message
                            received whole before it is given up and its
                            sender told the reason lease; 0 the default,
                            500. Since revision
                            @abi-revision(transfer-endpoint-judges) */
  bool decides;          /* the program judges each transfer offered that
                            there is room for, told
                            ZEXT_TRANSFER_EVENT_OFFERED and answering with
                            zext_transfer_endpoint_admit; false: every one
                            is taken. Since revision
                            @abi-revision(transfer-endpoint-decides) */
  bool judges;           /* the program judges each message received whole,
                            told ZEXT_TRANSFER_EVENT_RECEIVED that asks
                            and answering with
                            zext_transfer_endpoint_judge; false: every one
                            is kept. Since revision
                            @abi-revision(transfer-endpoint-judges) */
  bool continues;        /* first goes on from the ids an endpoint this
                            node had before sent under, and it sends at
                            once; false: it puts nothing of what it sends,
                            and takes nothing it hears for an answer to
                            it, for three times lease_ms since it is
                            first told the time (by
                            zext_transfer_endpoint_poll or another call
                            that says it), by when every word on the
                            former endpoint's transfers has come or
                            never will. Since revision
                            @abi-revision(transfer-endpoint-continues) */
  uint8_t reserved[5];   /* zero */
} zext_transfer_endpoint_options_t;

/* One receiver of a message sent: 24 bytes on every target. An element of
 * an array, so it has no struct_size and never grows.
 *
 * A node all zero is one the program does not know. Where the protocol puts
 * samples to nodes, the first node that answers the offer under number is
 * then the receiver's until the message is over, WHATEVER it answers: one
 * that is busy, or refuses, holds the receiver as one that takes it does, so
 * give each node of a deployment a number of its own. What another node says
 * under the number after is not taken, and counted
 * (zext_transfer_endpoint_get_counts). Since revision
 * @abi-revision(transfer-endpoint-learns). */
typedef struct zext_transfer_recipient_t {
  uint64_t number; /* the number the protocol knows it by */
  z_id_t node;     /* the node its samples are put to, on a channel whose
                      samples are put to one; all zero, not known */
} zext_transfer_recipient_t;

/* What a message is sent with beside its receivers: 24 bytes on every
 * target, with no padding. Since revision
 * @abi-revision(transfer-send-takes-options). */
typedef struct zext_transfer_send_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t key;        /* the instance of the message sent, for a protocol
                          whose messages state a key: transfers of one
                          target under two keys are two transfers, under
                          way at once */
  bool has_key;        /* key is read; false: no key is named */
  uint8_t reserved[7]; /* zero */
} zext_transfer_send_options_t;

/* A sample to put: 56 bytes on a 64-bit target, 36 on a 32-bit one, with no
 * padding. */
typedef struct zext_transfer_put_t {
  size_t struct_size;  /* sizeof this struct, set by the program */
  const uint8_t *bytes; /* its payload, in the endpoint's area until the next
                           put is asked for, or the drop */
  size_t len;
  size_t channel;      /* the channel whose key it is put on, by its place in
                          the protocol's list */
  z_id_t node;         /* the node it is put to, when has_node */
  zext_transfer_class_t kind; /* ZEXT_TRANSFER_CLASS_* */
  zext_transfer_to_t to;       /* ZEXT_TRANSFER_TO_* */
  bool has_node;
  uint8_t reserved[sizeof(size_t) - 3]; /* zero */
} zext_transfer_put_t;

/* What came of a message: 112 bytes on a 64-bit target, 104 on a 32-bit one,
 * with no padding. A number that does not apply is 0. */
typedef struct zext_transfer_endpoint_event_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  const uint8_t *whole; /* the message received whole, in the storage until
                           it is given back; NULL for another event */
  size_t whole_len;
  uint64_t id;       /* the id of the transfer received; 0 for a protocol
                        that states none */
  uint64_t target;   /* the number of the message it moved */
  uint64_t key; /* the key of the instance of the message received */
  uint64_t sender;   /* the number its sender is known by */
  uint64_t receiver; /* the receiver a message sent is over for */
  uint64_t total;    /* the bytes it moved */
  uint64_t bytes;    /* how many bytes of a message that failed had arrived */
  uint64_t reason;   /* the reason its sender gave a transfer up for */
  uint64_t result;   /* what that receiver last said of it */
  uint32_t message;  /* the message sent, by the number its send gave it */
  uint32_t place;    /* the place a message received whole lies in */
  zext_transfer_has_t has; /* ZEXT_TRANSFER_HAS_* of the numbers said */
  zext_transfer_endpoint_event_kind_t kind; /* ZEXT_TRANSFER_EVENT_* */
  zext_transfer_endpoint_end_t end;         /* for _RECEIVER_ENDED */
  zext_transfer_failure_t failure; /* for _FAILED */
  zext_transfer_answer_t answer; /* for _RECEIVER_ENDED, the receiver's
                                    answer to the offer: a refused one's
                                    cause */
  bool asks; /* for _OFFERED, true when the program is to take or refuse the
                transfer with zext_transfer_endpoint_admit; false for one of
                a protocol with no offer, opened by its first piece, which is
                received and given up with
                zext_transfer_endpoint_cancel_received. For _RECEIVED, true
                when the program is to keep or reject the message with
                zext_transfer_endpoint_judge, which it does not give back
                until then */
  uint8_t reserved;  /* zero */
} zext_transfer_endpoint_event_t;

/* What an endpoint counted since it was made: 16 bytes on every target, with
 * no padding. Since revision
 * @abi-revision(transfer-endpoint-learns). */
typedef struct zext_transfer_endpoint_counts_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t other_answers; /* the answers, words on an end and aborts not
                             taken, as another node had answered first under
                             the number of a receiver whose node the program
                             did not say */
} zext_transfer_endpoint_counts_t;

/* A bound endpoint's wake, and its drop. */
typedef void (ZEXT_CALL *zext_transfer_wake_callback_t)(void *context);

/* How an endpoint is bound to its session (zext_transfer_endpoint_bind): 40
 * bytes on a 64-bit target, 20 on a 32-bit one, with no padding; a
 * struct_size of 16 (8), which ends before wake, names none. Since
 * revision @abi-revision(transfer-endpoint-binding); its wake, wake_drop and
 * wake_context since revision @abi-revision(transfer-endpoint-wake). */
typedef struct zext_transfer_binding_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  const zext_loaned_time_base_t *time_base; /* the clock of the endpoint's
                                              times, held while it is bound;
                                              NULL: the host's monotonic
                                              clock from the bind */
  zext_transfer_wake_callback_t wake;      /* called when the endpoint asks
                                              for its program
                                              (zext_transfer_endpoint_bind);
                                              NULL: none */
  zext_transfer_wake_callback_t wake_drop; /* run once with wake_context when
                                              no wake is to come; may be
                                              NULL */
  void *wake_context;                      /* handed to both */
} zext_transfer_binding_options_t;

#if defined(ZEXT_FEATURE_TRANSFER_ENDPOINT) && ZEXT_FEATURE_TRANSFER_ENDPOINT == 1
/* The bytes of storage an endpoint of shape takes: places times
 * place_bytes. Z_OK; ZEXT_ERR_NULL for a NULL shape or out; Z_EINVAL for a
 * struct_size short of the base, a size past what one object may span, or
 * more places or messages than a 32-bit number counts. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_storage_size(
    const zext_transfer_endpoint_shape_t *shape, size_t *out);

/* Known by 0, ids counted from 1, samples of 1400 bytes at most and pieces as
 * long as one holds, a receiver none of whose puts is taken for 500 ms given
 * up, an answer awaited 1000 ms and asked for 3 times, a busy receiver asked
 * again 3 times after 100 to 1000 ms, a word on the end awaited 1000 ms and
 * asked for 3 times, a silent transfer given up after 5000 ms, a place named
 * 5000 ms after its message is given back, every transfer offered that there
 * is room for taken (500 ms to judge one where decides is set). */
ZEXT_API void ZEXT_CALL zext_transfer_endpoint_options_default(
    zext_transfer_endpoint_options_t *this_);

/* No key. Since revision @abi-revision(transfer-send-takes-options). */
ZEXT_API void ZEXT_CALL zext_transfer_send_options_default(
    zext_transfer_send_options_t *this_);

/* An endpoint of the transfer protocol protocol_json describes, holding as
 * much at once as shape says, the messages it receives in the len bytes at
 * storage (NULL where the shape takes none), made as options says (NULL: the
 * defaults). this_ holds the null state on every error; refusal may be NULL.
 *
 * Where no piece says its place in the message, or that it is the last, and
 * none gives the message a name of its own, nothing tells the rest of a
 * message that failed from the next one.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL this_ or protocol_json, or a NULL storage
 * where the shape takes some; Z_EINVAL for text that is not UTF-8, a
 * struct_size short of its base, a shape zext_transfer_endpoint_storage_
 * size refuses, or a storage shorter than it says; ZEXT_ERR_UNSUPPORTED for
 * a reserved byte of the options set; ZEXT_ERR_CONFIG_INVALID_VALUE (-89)
 * for a protocol refused, one with no piece, a piece_bytes longer than a
 * piece can be or other than the size the protocol states, a put_bytes
 * shorter than a message of the protocol, an end_ms times ends past a
 * lease_ms not 0, or a decide_ms or judge_ms the program judges by past it,
 * refusal saying why; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY, refusal left null, when
 * the heap has no room for the endpoint. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_new_in(
    zext_owned_transfer_endpoint_t *this_, uint8_t *storage, size_t len,
    const zext_transfer_endpoint_shape_t *shape, const char *protocol_json,
    const zext_transfer_endpoint_options_t *options, z_owned_string_t *refusal);

/* The place of the channel called name in the protocol's list, written to
 * out. Z_OK; ZEXT_ERR_NULL for a NULL or dropped endpoint, name or out;
 * Z_EINVAL for a name that is not UTF-8; ZEXT_ERR_NOT_FOUND for a name the
 * protocol has no channel of, out untouched. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_find_channel(
    const zext_loaned_transfer_endpoint_t *this_, const char *name,
    size_t *out);

/* Take payload, a sample received at now_ms on the key of channel, which the
 * node from put (NULL: a node the program does not know). An offer the
 * endpoint has room for is taken; one it has none for is answered busy, and
 * an endpoint of no places answers every one unsupported. While the endpoint
 * keeps as many such answers for its next puts as it has room for, one more is
 * not answered, as if the network had lost it. A piece of a protocol whose
 * order is arrival states no place in its message: a program that hands in its
 * first sample while a message is under way is told the rest of it as whole.
 *
 * Z_OK, a message for another node among them; ZEXT_ERR_NULL for a NULL or
 * dropped endpoint, or a NULL payload with a length; Z_EINVAL for a channel
 * the protocol does not have, or an endpoint bound to a session;
 * ZEXT_ERR_PAYLOAD_WIRE for a payload that is no
 * message of the channel, nothing moved. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_receive(
    const zext_loaned_transfer_endpoint_t *this_, size_t channel,
    const uint8_t *payload, size_t len, const z_id_t *from, uint64_t now_ms);

/* Send the len bytes at message, the message the protocol knows by target,
 * to the count receivers at recipients; out_message (may be NULL) receives
 * the number its events name it by. refusal may be NULL. The bytes are not
 * copied: once Z_OK is answered the caller keeps them where they are,
 * unchanged, until the message's ZEXT_TRANSFER_EVENT_OVER, or the drop.
 * options says what it is sent with (NULL: the defaults, no key).
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL or dropped endpoint, or a NULL message or
 * recipients with a length; Z_EINVAL for a message with no bytes or more than
 * the protocol moves, no receiver, one receiver named twice, a number that
 * does not fit its place in the protocol, a receiver whose node is all zero
 * where the protocol puts to a node before an answer to an offer on a key
 * could say which, a key for a protocol whose messages state none, or none for
 * one whose messages do, or a struct_size short of the options' first;
 * ZEXT_ERR_UNSUPPORTED for a reserved byte set;
 * ZEXT_ERR_OVERFLOW while the endpoint holds as many messages or
 * receivers as its shape does, or a protocol with no id moves the same
 * message already. Nothing is sent on a refusal, and refusal says why, NULL
 * where it is the options that are refused. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_send(
    const zext_loaned_transfer_endpoint_t *this_, const uint8_t *message,
    size_t len, uint64_t target, const zext_transfer_recipient_t *recipients,
    size_t count, const zext_transfer_send_options_t *options,
    uint32_t *out_message, z_owned_string_t *refusal);

/* Give up the message sent numbered message, telling its receivers reason.
 * Each receiver that may hold some of it is owed that word, a sample put as
 * any other is (zext_transfer_endpoint_next_put): the message's
 * ZEXT_TRANSFER_EVENT_OVER comes once none is owed one, and at once where
 * nothing of the message was put or the word cannot be (the protocol has
 * none, the receiver's node is not known, reason does not fit its place).
 * Z_OK; ZEXT_ERR_NULL for a NULL or dropped endpoint; ZEXT_ERR_NOT_FOUND for
 * no message of that number, or one that is over. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_cancel(
    const zext_loaned_transfer_endpoint_t *this_, uint32_t message,
    uint64_t reason);

/* Give up, at now_ms, the message being received in the transfer id of the
 * sender known by *sender (NULL: a transfer that names no sender), telling
 * the sender reason. An endpoint bound to a session acts at its binding's
 * time, now_ms unread. Z_OK; ZEXT_ERR_NULL for a NULL or dropped endpoint;
 * ZEXT_ERR_NOT_FOUND for no such message being received. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_cancel_received(
    const zext_loaned_transfer_endpoint_t *this_, uint64_t id,
    const uint64_t *sender, uint64_t reason, uint64_t now_ms);

/* No link reaches the node *node names any more, at now_ms: every transfer
 * with it is over at once. A message being sent ends for each receiver there
 * (ZEXT_TRANSFER_END_GONE); one being received from it fails
 * (ZEXT_TRANSFER_FAILURE_GONE). Z_OK; ZEXT_ERR_NULL for a NULL or dropped
 * endpoint or a NULL node; Z_EINVAL for an endpoint bound to a session,
 * whose session tells it; ZEXT_ERR_NOT_FOUND when no transfer was with it.
 * Since revision @abi-revision(transfer-endpoint-keys). */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_node_gone(
    const zext_loaned_transfer_endpoint_t *this_, const z_id_t *node,
    uint64_t now_ms);

/* Let what waited for now_ms happen. Z_OK; ZEXT_ERR_NULL for a NULL or
 * dropped endpoint; Z_EINVAL for an endpoint bound to a session, which
 * zext_transfer_endpoint_drive drives. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_poll(
    const zext_loaned_transfer_endpoint_t *this_, uint64_t now_ms);

/* When zext_transfer_endpoint_poll next has something to do, in the
 * program's milliseconds, written to out. Z_OK; ZEXT_ERR_NULL for a NULL or
 * dropped endpoint or a NULL out; ZEXT_ERR_NOT_FOUND when nothing waits, out
 * untouched. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_get_next_due(
    const zext_loaned_transfer_endpoint_t *this_, uint64_t *out);

/* Write the sample to put next into out. It is the same one until
 * zext_transfer_endpoint_settle says what came of it, or what was received
 * meanwhile makes it needless. Z_OK; ZEXT_ERR_NOT_FOUND when there is none,
 * out holding no sample; ZEXT_ERR_NULL for a NULL or dropped endpoint or a
 * NULL out; Z_EINVAL for a struct_size short of the base, nothing written
 * then, and for an endpoint bound to a session, whose session takes its
 * samples, out holding no sample. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_next_put(
    const zext_loaned_transfer_endpoint_t *this_, zext_transfer_put_t *out);

/* Say, at now_ms, what came of the sample zext_transfer_endpoint_next_put
 * last wrote (ZEXT_TRANSFER_PUT_*); nothing when none is owed. Z_OK; ZEXT_ERR_NULL for a NULL or
 * dropped endpoint; Z_EINVAL for an endpoint bound to a session, and for an
 * outcome this library does not know, nothing moved. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_settle(
    const zext_loaned_transfer_endpoint_t *this_,
    zext_transfer_put_outcome_t outcome, uint64_t now_ms);

/* Write what the endpoint counted since it was made into out. Z_OK;
 * ZEXT_ERR_NULL for a NULL or dropped endpoint or a NULL out; Z_EINVAL for a
 * struct_size short of the base; nothing is written on an error. Since
 * revision @abi-revision(transfer-endpoint-learns). */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_get_counts(
    const zext_loaned_transfer_endpoint_t *this_,
    zext_transfer_endpoint_counts_t *out);

/* Write what came of a message since the last event into out. Z_OK;
 * ZEXT_ERR_NOT_FOUND when there is none, out holding ZEXT_TRANSFER_EVENT_
 * NONE; ZEXT_ERR_NULL for a NULL or dropped endpoint or a NULL out; Z_EINVAL
 * for a struct_size short of the base, nothing written then. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_next_event(
    const zext_loaned_transfer_endpoint_t *this_,
    zext_transfer_endpoint_event_t *out);

/* The program's word, at now_ms, on the transfer offered that holds place,
 * which a ZEXT_TRANSFER_EVENT_OFFERED that asks told:
 * ZEXT_TRANSFER_ANSWER_ACCEPTED takes it; any other answer refuses it with
 * that answer, room the bytes there is room for with
 * ZEXT_TRANSFER_ANSWER_NO_ROOM and unread otherwise, and the place is free
 * again. An endpoint bound to a session acts at its binding's time, now_ms
 * unread. Z_OK; ZEXT_ERR_NULL for a NULL or dropped endpoint; Z_EINVAL for
 * ZEXT_TRANSFER_ANSWER_NONE, ZEXT_TRANSFER_ANSWER_NOT_HELD (an answer to an
 * end) or a value no ZEXT_TRANSFER_ANSWER_* is;
 * ZEXT_ERR_NOT_FOUND for a place no transfer awaits the program's word in
 * (none is offered there, the program has said, or its time is over). Since
 * revision @abi-revision(transfer-endpoint-decides). */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_admit(
    const zext_loaned_transfer_endpoint_t *this_, uint32_t place,
    zext_transfer_answer_t answer, uint64_t room, uint64_t now_ms);

/* The program's word, at now_ms, on the message received whole in place,
 * which a ZEXT_TRANSFER_EVENT_RECEIVED that asks told:
 * ZEXT_TRANSFER_ABORT_REASON_NONE keeps it, and its sender is told it is
 * there; any other reason rejects it, it fails
 * (ZEXT_TRANSFER_FAILURE_REJECTED) and its sender is told that reason, or
 * the value stated for ZEXT_TRANSFER_ABORT_REASON_STATED: one of the
 * protocol's own, whether its description names it or not. stated is unread
 * with any other reason. An endpoint bound to a session acts at its
 * binding's time, now_ms unread.
 * Z_OK; ZEXT_ERR_NULL for a NULL or dropped endpoint; Z_EINVAL for a value no
 * ZEXT_TRANSFER_ABORT_REASON_* is, a reason the protocol names no value for,
 * or a value stated that its place in the protocol's abort does not hold, the
 * message still to be judged; ZEXT_ERR_NOT_FOUND for a place no message
 * awaits the program's word in (none is received there, it is not judged, the
 * program has said, or its time is over). Since revision
 * @abi-revision(transfer-endpoint-judges). */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_judge(
    const zext_loaned_transfer_endpoint_t *this_, uint32_t place,
    zext_transfer_abort_reason_t reason, uint64_t stated, uint64_t now_ms);

/* Give back, at now_ms, the message received whole in place: its bytes are
 * the endpoint's again. An endpoint bound to a session acts at its
 * binding's time, now_ms unread. Z_OK; ZEXT_ERR_NULL for a NULL or dropped endpoint;
 * ZEXT_ERR_NOT_FOUND for a place that holds no message received whole, or
 * one the program has still to judge. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_give_back(
    const zext_loaned_transfer_endpoint_t *this_, uint32_t place,
    uint64_t now_ms);

ZEXT_API const zext_loaned_transfer_endpoint_t *ZEXT_CALL
zext_transfer_endpoint_loan(const zext_owned_transfer_endpoint_t *this_);
ZEXT_API zext_moved_transfer_endpoint_t *ZEXT_CALL
zext_transfer_endpoint_move(zext_owned_transfer_endpoint_t *this_);
/* The storage and every message sent are the program's again once it
 * returns; an endpoint bound to a session is unbound first. */
ZEXT_API void ZEXT_CALL
zext_transfer_endpoint_drop(zext_moved_transfer_endpoint_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_transfer_endpoint_null(zext_owned_transfer_endpoint_t *this_);
ZEXT_API bool ZEXT_CALL zext_internal_transfer_endpoint_check(
    const zext_owned_transfer_endpoint_t *this_);
#endif /* ZEXT_FEATURE_TRANSFER_ENDPOINT */

/* An endpoint bound to a session, which carries its samples and keeps its
 * time: since revision @abi-revision(transfer-endpoint-binding).
 * Requires: transfer-endpoint, publication-fallback, face-send-places,
 * link-peer, Z_FEATURE_CONNECTIVITY. */
#if defined(ZEXT_FEATURE_TRANSFER_ENDPOINT) && ZEXT_FEATURE_TRANSFER_ENDPOINT == 1 && \
    defined(ZEXT_FEATURE_PUBLICATION_FALLBACK) && \
    ZEXT_FEATURE_PUBLICATION_FALLBACK == 1 && \
    defined(ZEXT_FEATURE_FACE_SEND_PLACES) && \
    ZEXT_FEATURE_FACE_SEND_PLACES == 1 && \
    defined(ZEXT_FEATURE_LINK_PEER) && ZEXT_FEATURE_LINK_PEER == 1 && \
    defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1
/* The host's monotonic clock and no wake. */
ZEXT_API void ZEXT_CALL zext_transfer_binding_options_default(
    zext_transfer_binding_options_t *this_);

/* Bind the endpoint to session: it receives every sample of its channels'
 * keys, keys[n] the key of the channel at n of the protocol's list (count of
 * them, one for each channel), from the node at the far end of the link it
 * came over, a sample the session made itself left alone; a transport of
 * the session closed ends every transfer with its node; and
 * zext_transfer_endpoint_drive puts what it owes, to one node through
 * zext_put's destination where the protocol says so. A sample that came over
 * a multicast group, whose link names no node, is not received; a build with
 * log-sink says so once, at a warning. A piece put to its key goes to the
 * session's groups too, whose nodes bound as this one is receive none of it:
 * each needs a unicast link to this node. Its times are kept by the clock
 * options names (NULL: the defaults); the functions that hand it
 * samples, puts or a time to act on are refused on it from now on. The
 * binding lasts until the endpoint is dropped. session outlives the
 * endpoint. refusal may be NULL.
 *
 * THE WAKE. A program that states wake is told by it that what the session
 * handed the endpoint, a sample or a closed transport, left it something:
 * a sample to put, an event to read, or a time to drive at before the one
 * the last drive told. It is called once and not again until the next
 * zext_transfer_endpoint_drive begins, on a thread of the session's and with
 * no lock of the endpoint held, and may be called while bind runs. It only
 * tells the program's own thread, which clears what it was told, drives and
 * then reads the events: it calls no function of the endpoint and does not
 * block. Nothing is asked of a program between its wakes but the next_ms of
 * its last drive; what the program itself calls that puts something (a
 * send, a cancel, an admit, a judge) is followed by a drive and wakes
 * nothing. wake_drop (NULL: none) runs once with wake_context, after the
 * last wake has returned: once the binding is undone, or, where bind keeps
 * no wake (wake NULL, or a refused bind), by the time it returns or as soon
 * as no call of it runs. An options the bind cannot read (a struct_size
 * short of the base, or a byte set past what the library has) names no
 * closure to it.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL or dropped endpoint, a NULL session or keys
 * with a count, a NULL key, or a dropped time base; Z_EINVAL for an endpoint
 * bound already, a count that is not the protocol's number of channels, a
 * key that is not UTF-8 or that no put names (empty, or with a wildcard), or
 * a struct_size short of the base, refusal saying why;
 * ZEXT_ERR_UNSUPPORTED for a reserved byte of the options set, a session
 * whose library names no link's node, and a time base in a build without the
 * time base; ZEXT_ERR_POLICY_OFF for a protocol that puts to one node on a
 * session whose targeted-publication is off; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY
 * when the heap has no room for the binding; the code of a declaration the
 * session refused. Nothing is declared on an error. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_bind(
    const zext_loaned_transfer_endpoint_t *this_,
    const z_loaned_session_t *session, const char *const *keys, size_t count,
    const zext_transfer_binding_options_t *options, z_owned_string_t *refusal);

/* Drive a bound endpoint at its clock's now: what waited for it happens, and
 * every sample it owes is put; one that finds no room on a link that is up is
 * put again at the next drive, until the receiver has taken none for stall_ms
 * (ZEXT_TRANSFER_END_STALLED), and a receiver no link reaches ends at once
 * (ZEXT_TRANSFER_END_GONE). A receiver that is given up is told so by the
 * first drive that finds room for it, whose message is over by then, before
 * it is offered the next one. A piece the protocol puts to the key that one
 * link had no room for is put again to the node there alone, and the pieces
 * after it wait for that; a node that takes none for stall_ms is put no more
 * of the message, the others are, and the receiver whose node it is ends
 * ZEXT_TRANSFER_END_STALLED, as does each receiver no node was named for in a
 * protocol that says nothing back. next_ms (may be NULL) receives how many
 * milliseconds may pass before it is driven again, UINT64_MAX while nothing
 * waits. Drive it after the session's step or its wake, after a send, a
 * cancel, an admit or a judge, and when next_ms has passed. Z_OK; ZEXT_ERR_NULL for a NULL or dropped
 * endpoint; Z_EINVAL for an endpoint bound to no session. */
ZEXT_API z_result_t ZEXT_CALL zext_transfer_endpoint_drive(
    const zext_loaned_transfer_endpoint_t *this_, uint64_t *next_ms);
#endif /* transfer-endpoint binding */

/* ================================================ pointer types of the functions */

typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_storage_size_t)(
    const zext_transfer_endpoint_shape_t *shape, size_t *out);
typedef void (ZEXT_CALL *zext_pfn_transfer_endpoint_options_default_t)(
    zext_transfer_endpoint_options_t *this_);
typedef void (ZEXT_CALL *zext_pfn_transfer_send_options_default_t)(
    zext_transfer_send_options_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_new_in_t)(
    zext_owned_transfer_endpoint_t *this_, uint8_t *storage, size_t len,
    const zext_transfer_endpoint_shape_t *shape, const char *protocol_json,
    const zext_transfer_endpoint_options_t *options, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_find_channel_t)(
    const zext_loaned_transfer_endpoint_t *this_, const char *name,
    size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_receive_t)(
    const zext_loaned_transfer_endpoint_t *this_, size_t channel,
    const uint8_t *payload, size_t len, const z_id_t *from, uint64_t now_ms);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_send_t)(
    const zext_loaned_transfer_endpoint_t *this_, const uint8_t *message,
    size_t len, uint64_t target, const zext_transfer_recipient_t *recipients,
    size_t count, const zext_transfer_send_options_t *options,
    uint32_t *out_message, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_cancel_t)(
    const zext_loaned_transfer_endpoint_t *this_, uint32_t message,
    uint64_t reason);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_cancel_received_t)(
    const zext_loaned_transfer_endpoint_t *this_, uint64_t id,
    const uint64_t *sender, uint64_t reason, uint64_t now_ms);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_node_gone_t)(
    const zext_loaned_transfer_endpoint_t *this_, const z_id_t *node,
    uint64_t now_ms);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_poll_t)(
    const zext_loaned_transfer_endpoint_t *this_, uint64_t now_ms);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_get_next_due_t)(
    const zext_loaned_transfer_endpoint_t *this_, uint64_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_next_put_t)(
    const zext_loaned_transfer_endpoint_t *this_, zext_transfer_put_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_settle_t)(
    const zext_loaned_transfer_endpoint_t *this_,
    zext_transfer_put_outcome_t outcome, uint64_t now_ms);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_get_counts_t)(
    const zext_loaned_transfer_endpoint_t *this_,
    zext_transfer_endpoint_counts_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_next_event_t)(
    const zext_loaned_transfer_endpoint_t *this_,
    zext_transfer_endpoint_event_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_admit_t)(
    const zext_loaned_transfer_endpoint_t *this_, uint32_t place,
    zext_transfer_answer_t answer, uint64_t room, uint64_t now_ms);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_judge_t)(
    const zext_loaned_transfer_endpoint_t *this_, uint32_t place,
    zext_transfer_abort_reason_t reason, uint64_t stated, uint64_t now_ms);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_give_back_t)(
    const zext_loaned_transfer_endpoint_t *this_, uint32_t place,
    uint64_t now_ms);
typedef void (ZEXT_CALL *zext_pfn_transfer_binding_options_default_t)(
    zext_transfer_binding_options_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_bind_t)(
    const zext_loaned_transfer_endpoint_t *this_,
    const z_loaned_session_t *session, const char *const *keys, size_t count,
    const zext_transfer_binding_options_t *options, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_transfer_endpoint_drive_t)(
    const zext_loaned_transfer_endpoint_t *this_, uint64_t *next_ms);
typedef const zext_loaned_transfer_endpoint_t *(
    ZEXT_CALL *zext_pfn_transfer_endpoint_loan_t)(
    const zext_owned_transfer_endpoint_t *this_);
typedef zext_moved_transfer_endpoint_t *(
    ZEXT_CALL *zext_pfn_transfer_endpoint_move_t)(
    zext_owned_transfer_endpoint_t *this_);
typedef void (ZEXT_CALL *zext_pfn_transfer_endpoint_drop_t)(
    zext_moved_transfer_endpoint_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_transfer_endpoint_null_t)(
    zext_owned_transfer_endpoint_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_transfer_endpoint_check_t)(
    const zext_owned_transfer_endpoint_t *this_);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_TRANSFER_ENDPOINT_H */

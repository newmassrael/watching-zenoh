/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/routing.h -- declarations and queries among the session's peers: the
 * declaration listener, a get and the declaring functions with what this
 * library adds to upstream's options (a set of links, one node, the end told),
 * a closed key set, a token's state, declarations told again, a standing
 * entity's settings and the key ids a deployment shares.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h. Its types and
 * constants are declared in every build; a function is declared in a build
 * with its capability.
 */

#ifndef INCLUDE_ZEXT_ROUTING_H
#define INCLUDE_ZEXT_ROUTING_H

#include "api.h"
#include "errors.h"
#include "handles.h"
#include "links.h"
#include "publication.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* The kind of an entity a session declares: what a closed key set's rows
 * name, in the order of a key's selection cells, and what a declaration
 * listener listens for. */
typedef uint8_t zext_entity_kind_t;
#define ZEXT_ENTITY_PUBLISHER ((zext_entity_kind_t)0)
#define ZEXT_ENTITY_SUBSCRIBER ((zext_entity_kind_t)1)
#define ZEXT_ENTITY_QUERYABLE ((zext_entity_kind_t)2)
#define ZEXT_ENTITY_QUERIER ((zext_entity_kind_t)3)
#define ZEXT_ENTITY_LIVELINESS_TOKEN ((zext_entity_kind_t)4)

/* What a declaration event says. */
typedef uint8_t zext_declaration_event_kind_t;
#define ZEXT_DECLARATION_DECLARED ((zext_declaration_event_kind_t)0)
#define ZEXT_DECLARATION_UNDECLARED ((zext_declaration_event_kind_t)1)
#define ZEXT_DECLARATION_SYNCED ((zext_declaration_event_kind_t)2)
#define ZEXT_DECLARATION_LOST ((zext_declaration_event_kind_t)3)

/* When an event's declaration was made, against the listener. */
typedef uint8_t zext_declaration_phase_t;
/* a _LOST of events or of declarations made since, which may span both */
#define ZEXT_DECLARATION_PHASE_UNSTATED ((zext_declaration_phase_t)0)
/* the peer held it when the listener was declared: told in the listener's
 * catch-up, ahead of every live event. Of a _LOST: the library holds fewer
 * declarations than the peers made */
#define ZEXT_DECLARATION_PHASE_INITIAL ((zext_declaration_phase_t)1)
/* made after, and every _UNDECLARED and _SYNCED */
#define ZEXT_DECLARATION_PHASE_LIVE ((zext_declaration_phase_t)2)

/* How a get ended (the ended member of zext_get_options_t and
 * zext_liveliness_get_options_t). */
typedef uint8_t zext_get_end_t;
#define ZEXT_GET_ANSWERED ((zext_get_end_t)0)
#define ZEXT_GET_TIMED_OUT ((zext_get_end_t)1)
#define ZEXT_GET_CANCELLED ((zext_get_end_t)2)
#define ZEXT_GET_CLOSED ((zext_get_end_t)3)
#define ZEXT_GET_REFUSED ((zext_get_end_t)4)

/* How a get's destination no link reaches is asked (the fallback member of
 * zext_get_options_t): by nobody (0), or of each multicast group whose
 * members include the destination, its replies and final alone taken. Since
 * revision @abi-revision(close-keep-open-refuse-pending); their type, which is
 * not a write's fallback, since revision @abi-revision(constant-types). */
typedef uint8_t zext_get_fallback_t;
#define ZEXT_GET_FALLBACK_NONE ((zext_get_fallback_t)0)
#define ZEXT_GET_FALLBACK_GROUP ((zext_get_fallback_t)1)
/* As ZEXT_GET_FALLBACK_GROUP, the replies and finals of every member of
 * those groups taken, the destination's among them. Since revision
 * @abi-revision(get-fallback-every-member). */
#define ZEXT_GET_FALLBACK_GROUP_EVERY_MEMBER ((zext_get_fallback_t)2)

/* Where a liveliness token stands (zext_liveliness_token_state_t::phase). */
typedef uint8_t zext_token_phase_t;
#define ZEXT_TOKEN_PENDING ((zext_token_phase_t)0)
#define ZEXT_TOKEN_OPENING ((zext_token_phase_t)1)
#define ZEXT_TOKEN_ACTIVE ((zext_token_phase_t)2)
#define ZEXT_TOKEN_CLOSED ((zext_token_phase_t)3)

/* ================================================ the declaration listener
 *
 * What the peers of a session declare and retract, told to the program. The
 * functions are in a build with the remote-declaration-watch or the
 * declarations-synced-event capability.
 *
 * A listener is of one kind of entity (ZEXT_ENTITY_SUBSCRIBER, _QUERYABLE or
 * _LIVELINESS_TOKEN), and is told each one a peer declares
 * (ZEXT_DECLARATION_DECLARED, with the id the peer declared it under and its
 * key) and each one it retracts (ZEXT_DECLARATION_UNDECLARED, with the id
 * and, for a subscriber or a queryable, the key it was declared on, which the
 * peer's table names: the wire names none, so a token's retraction has no
 * key). Its options may narrow it to a key expression: it is told the
 * declarations on a key that intersects it and the retraction of each, judged
 * by the key it was declared on. With remote-declaration-watch every event
 * names the peer, as the zenoh id its link's handshake gave; without it
 * zid_len is 0. With declarations-synced-event a listener is told once for
 * each establishment of a link that the peer has sent everything it held when
 * the link came up (ZEXT_DECLARATION_SYNCED); without it that event is never
 * told.
 *
 * A listener of subscribers or queryables is told first what each peer holds
 * when it is declared, as ZEXT_DECLARATION_DECLARED events ahead of every
 * live event of that link but one of a declaration it was told already, whose
 * retraction may come among them, then what the peers declare and retract from
 * then on, on every link the session holds and every link that comes up later.
 * Each declaration is told once, or, when the library had no room to hold the
 * events a listener is owed, or none in the session's tables for a declaration
 * the listener would have been told (MAX_REMOTE_DECLS,
 * SESSION_MAX_REMOTE_DECLS, KEY_ARENA_BYTES), the listener is told how many it
 * lost (ZEXT_DECLARATION_LOST, the count in id) ahead of its next event. One
 * declared where the tables already miss a declaration of a peer's is told so
 * once, after all they do hold: a ZEXT_DECLARATION_LOST of phase
 * ZEXT_DECLARATION_PHASE_INITIAL, whose count is at least one for each such
 * peer, whatever the listener's key. A listener declared again is told the
 * declarations the tables hold, those lost to a listener among them, and never
 * those they miss. A listener of tokens hears only what comes after it is
 * declared, each token whether or not the tables hold it. A listener
 * declared after a link's peer finished its initial declarations is not told
 * ZEXT_DECLARATION_SYNCED for that link. A link that is lost tells no
 * undeclaration for what its peer held, and the members of a multicast group
 * are not listened to. */

/* One event, as the closure's call reads it: 64 bytes on a 64-bit target, 56
 * on a 32-bit one. It and the key it points to are valid only for the call.
 *
 * THE STRUCTS A CALLBACK IS HANDED (this one, zext_stream_loss_t and
 * zext_replay_sample_t) are the library's, valid for the call. Each starts
 * with size_t struct_size, the bytes the library filled, and a member is
 * only ever added at its end: a program reads a member only when the member
 * ends at or under struct_size, so a program built against a later header
 * reads none this library does not fill. */
typedef struct zext_declaration_event_t {
  size_t struct_size; /* the bytes the library filled (above) */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_declaration_event_kind_t kind;
  zext_entity_kind_t entity; /* the kind the listener is of */
  uint8_t zid_len;   /* how many bytes of zid name the peer; 0 when the peer
                        is not known */
  uint8_t reserved[5]; /* zero */
  uint64_t id;       /* the id the peer declared the entity under, which its
                        undeclaration names again; 0 for _SYNCED; the
                        count of events lost for _LOST, and with the phase
                        _INITIAL at least how many declarations are missed */
  const char *keyexpr; /* the key of a _DECLARED, and of the declaration an
                          _UNDECLARED retracts where the library knows it
                          (a subscriber's or a queryable's); not
                          NUL-terminated; NULL for the others */
  size_t keyexpr_len;
  uint8_t zid[16];   /* the peer's zenoh id in the layout of z_id_t, zero past
                        zid_len */
  zext_declaration_phase_t phase;
  uint8_t reserved_tail[7]; /* zero */
} zext_declaration_event_t;

/* A declaration listener, in a handle's owned, loaned and moved forms. An
 * owned listener holds none when _handle is NULL. Its three words hold an
 * entity's handle, as a matching listener's do: the session's place, which
 * _handle is, and the listener's row there; _pad is the library's. */
typedef struct zext_owned_declaration_listener_t {
  void *_handle;
  void *_pad[2];
} zext_owned_declaration_listener_t;
typedef struct zext_loaned_declaration_listener_t {
  void *_handle;
  void *_pad[2];
} zext_loaned_declaration_listener_t;
typedef struct zext_moved_declaration_listener_t {
  zext_owned_declaration_listener_t _this;
} zext_moved_declaration_listener_t;

/* How a listener is declared. struct_size is the program's sizeof of the
 * struct, which zext_declaration_listener_options_default keeps; a member is
 * only ever added at the end. */
typedef struct zext_declaration_listener_options_t {
  size_t struct_size;
  const z_loaned_keyexpr_t *keyexpr; /* the key a declaration must intersect
                                        to be told, borrowed for the call;
                                        NULL for every key */
} zext_declaration_listener_options_t;

#if (defined(ZEXT_FEATURE_REMOTE_DECLARATION_WATCH) && \
    ZEXT_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
    ZEXT_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
/* Fill in the default options: every key. */
ZEXT_API void ZEXT_CALL zext_declaration_listener_options_default(
    zext_declaration_listener_options_t *options);

/* Listen to the peers of session for the entity kind named
 * (ZEXT_ENTITY_SUBSCRIBER, _QUERYABLE or _LIVELINESS_TOKEN), as options say
 * (NULL: the defaults), telling each event to callback, and write the
 * listener to listener. The closure's call runs where the session hands out
 * its callbacks, with no lock of the library held, so it may call into the
 * session.
 *
 * callback is consumed on every path: on a refusal its drop runs before this
 * returns and listener is left holding none. Otherwise its drop runs once the
 * listener is undeclared, or when the session is closed if that comes first.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL listener, callback or session, or a
 * callback with no call; Z_EINVAL for another entity kind, a key that is not
 * UTF-8, or options whose struct_size is under the struct's first version;
 * ZEXT_ERR_SESSION_CLOSED for a closed session; ZEXT_ERR_UNSUPPORTED when
 * the library hears no declaration, the build hears no declaration of
 * that kind, options longer than this build's carry a byte set past it, or a
 * listener of tokens is narrowed to a key (their retractions name no key the
 * library could judge them by); ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the
 * session holds as many listeners as its MAX_DECL_WATCHES admits, as many
 * observers of what a peer declares as their bound allows, or for a key
 * longer than any the session holds. */
ZEXT_API z_result_t ZEXT_CALL zext_declare_declaration_listener(
    const z_loaned_session_t *session,
    zext_owned_declaration_listener_t *listener, zext_entity_kind_t entity,
    zext_moved_closure_declaration_event_t *callback,
    const zext_declaration_listener_options_t *options);

/* Stop the listener and leave it holding none: no event is told after this
 * returns, and the closure's drop has run by then, unless this is called from
 * inside the listener's own call, when it runs as the call returns. A NULL
 * listener, or one that holds none, is left as it is.
 * zext_declaration_listener_drop is the same function. */
ZEXT_API void ZEXT_CALL zext_undeclare_declaration_listener(
    zext_moved_declaration_listener_t *listener);
ZEXT_API void ZEXT_CALL zext_declaration_listener_drop(
    zext_moved_declaration_listener_t *listener);

ZEXT_API const zext_loaned_declaration_listener_t *ZEXT_CALL
zext_declaration_listener_loan(
    const zext_owned_declaration_listener_t *listener);
ZEXT_API zext_moved_declaration_listener_t *ZEXT_CALL
zext_declaration_listener_move(zext_owned_declaration_listener_t *listener);
ZEXT_API void ZEXT_CALL zext_internal_declaration_listener_null(
    zext_owned_declaration_listener_t *listener);
ZEXT_API bool ZEXT_CALL zext_internal_declaration_listener_check(
    const zext_owned_declaration_listener_t *listener);
#endif

/* ================================================ a get, and a declaration on a set of links
 *
 * Each function is its upstream call with one sized options struct more, ext,
 * its last parameter (see SIZED STRUCTS): NULL, or every member zero, as
 * zext_X_options_default writes them, makes the call its upstream twin's. A
 * function is in a build with the capability of any member of its options; a
 * member whose capability the build lacks, set, is refused with
 * ZEXT_ERR_UNSUPPORTED. What the call moves in (a closure, the options' moved
 * values) is consumed on every path, as the upstream call consumes it, a
 * refused declaration leaves its owned object NULL, and each refusal declares
 * and asks nothing.
 *
 * links, in every struct here, limits the call to a set of the session's
 * links (switch-doors; see zext/links.h): an entity is declared to the nodes
 * behind those links only and hears and answers nothing that arrives over the
 * others; a querier's gets and a get are asked on those links only. A set of
 * no slot states none. The session's entity-link-restriction policy, as its
 * open resolved it, decides whether a set is allowed: ZEXT_ERR_NULL for a
 * NULL session; ZEXT_ERR_POLICY_OFF while it is off; ZEXT_ERR_UNSUPPORTED
 * when the library cannot limit a call to some of the session's links.
 * reserved_size is zero; another value is ZEXT_ERR_UNSUPPORTED. */

/* ended is told the end (a ZEXT_GET_* value) with the reply closure's
 * context. */
typedef void ZEXT_CALL zext_get_end_fn(zext_get_end_t end, void *context);

/* A get's options beside upstream's.
 *
 * links: the links it is asked on (switch-doors).
 *
 * ended (get-options): told the get's end once, with the closure's context,
 * before the closure's drop, on every path the closure is consumed on, a
 * refusal included. zenoh-pico ends a get with the drop of its reply closure
 * and says no more. The end is the get's, whatever its replies were: a get
 * some peers answered and whose deadline passed first is _TIMED_OUT. A get
 * that reached nobody is _ANSWERED; one the call answers an error for is
 * _REFUSED, or _CANCELLED for a token cancelled before the call. A NULL
 * callback is told nothing. A library that keeps no end of a get answers
 * ZEXT_ERR_UNSUPPORTED, nothing asked.
 *
 * A CUT ANSWER. A get, z_get's and a liveliness get's too, that ends before
 * every node it was to ask ended its answer calls the reply closure once
 * more, after the last reply and before ended and the drop, with an error
 * reply (z_reply_is_ok is false) whose payload is one of six fixed texts
 * under the encoding zenoh/string:
 *   "Timeout"    its deadline passed, as zenoh tells it;
 *   "Link lost"  a link it was asked on, or whose room it waited for, ended,
 *                by a failure or by the peer's close, or a member of a group
 *                it was asked of left it, unanswered. Of a group of more members
 *                than a get tells apart, 480 at the default limits in a session
 *                of one group and fewer in each of several, one past those that
 *                leaves may be waited for to the deadline;
 *   "Link full"  a node it was to ask was not, while others were: its link
 *                had no room for the request to the end of the send's wait, or
 *                refused it;
 *   "Reply lost" a reply was longer than the longest message the session
 *                rejoins; or it named its key by an id the session holds no
 *                key of, so none can say what it answers; or it came while the
 *                closure ran for another, the session had no room to keep it
 *                till that call returned, and no link brought it whose read
 *                could stop before it: it is of a queryable or a token of the
 *                session itself, of a member of a group, or passed on by the
 *                session as a router. A
 *                reply a link brings is not lost for want of that room (A
 *                SLOW CLOSURE). A channel of zenoh-pico's says it of its own:
 *                see A CHANNEL OF REPLIES;
 *   "the answer was cut short" the answer may be short of a reply: a datagram
 *                link or a group lost a message of a node that still owed the
 *                get the end of its answer, as the node's next message shows, or
 *                a group's message in fragments found no buffer free. What it
 *                carried is not known, so the replies may be all there are. Told
 *                of the reliable messages, which are numbered: a reply sent best
 *                effort is lost with no word. A message lost before the get was
 *                asked is told of where nothing came after it to show it sooner.
 *                A node that could not send its answer whole says it in the same
 *                words, by a reply of its own;
 *   "Not linked yet" of a session whose open returned before its links: one
 *                whose steps open them (zext/session.h, link-activation
 *                at-first-run and dials-at-first-run), or one the application
 *                drives (zext_config_set_drive). The get had no link and no
 *                group to ask, and the session still dials an endpoint that
 *                never answered. Where its steps open them, until its first
 *                dials were each answered or refused, also: a node one of them
 *                reaches was not asked, whether or not others were. Told only
 *                where the get had no reply, a sample or an error, of a node, or
 *                of a queryable or a token of the session itself. A get made
 *                after that node is linked asks it.
 * One is told: "Timeout" where the deadline ended the get, else the first of
 * "Link lost", "Link full", "Reply lost" and "the answer was cut short" that
 * came, else "Not linked yet".
 * A z_close made after the get ended changes nothing
 * of it. Not told, the closure dropped alone: a get asked of a linked node
 * once those first dials are over, though another endpoint never answers; a
 * get with no node to ask on a session whose open waited for its links, or
 * whose every endpoint was linked once or is given up, or that has none to dial
 * and no group to join; a get the call answers an error for, which that
 * code tells; and a get the program ended itself, by z_close, its querier's
 * undeclaration or z_cancellation_token_cancel. A call still asking its nodes
 * as another thread calls z_close answers ZEXT_ERR_SESSION_CLOSED, whether or
 * not it had asked some of them. A session whose policy
 * get-tells-cut-short is off ends each by the drop alone, as zenoh-pico does.
 *
 * A SLOW CLOSURE. The reply closure of one get is called for one reply at a
 * time. While it runs, what other links bring for the get waits in the
 * session's room for replies; a link whose next reply finds none is read no
 * further till a reply that waited was handed and the link's turn came, and its
 * node is held back meanwhile by the link's own transport. So a closure slower
 * than the nodes that answer it makes their replies late, and loses none, each
 * node's in the order it sent them. What follows from that:
 *   - everything else such a link carries waits behind the reply, the values of
 *     its node, its answers to other gets and its close among them. The other
 *     links are read on while the closure runs, where a second thread of the
 *     session reads (concurrent-reads) and a receive buffer is free: in a build
 *     for no operating system, whose links share two buffers by default, they
 *     may wait too. Where one thread reads every link and runs the closure, a
 *     link waits for one call of the closure for each node that answers;
 *   - a closure that itself waits for something such a link is yet to bring
 *     waits till the get's deadline ends the get, which has the link read on;
 *   - a node whose answers are taken too slowly may be refused its next one by
 *     its own session once its link had no room for as long as a send waits:
 *     z_query_reply there answers the error, and the get ends short of it;
 *   - a datagram link (udp) holds nobody back: what its socket has no room for
 *     while it is not read is lost, as any datagram is.
 *
 * A CHANNEL OF REPLIES. zenoh-pico's channels (z_fifo_channel_reply_new,
 * z_ring_channel_reply_new) keep the replies the program has not received yet,
 * in the memory the library has for what a program holds at once. A reply that
 * memory has no room for is not kept.
 * @arm(multi-threaded)
 * A fifo first waits for the program to let some go.
 * @arm-end
 * @arm(single-threaded)
 * Nothing waits for room, as nobody could make any meanwhile.
 * @arm-end
 * A program that receives is told: after the last reply the channel kept, the
 * receive hands one error reply, "Reply lost" as above, and
 * Z_CHANNEL_DISCONNECTED only after it. It is the channel's own word, handed
 * once however many were lost, and beside the one the session tells of the
 * get. A channel dropped before is not told. Not told either: a reply a full
 * ring drops for a newer one, as zenoh-pico does.
 * @arm(single-threaded)
 * A reply that finds a fifo full is dropped, as zenoh-pico does, and told as
 * one that memory had no room for: make a fifo for as many replies as come
 * between two receives.
 * @arm-end
 * Drop each reply before you receive the next, or, in a build
 * with the object-pool capability, reserve the replies and the payload bytes
 * you keep (zext_object_pool_reserve, zext/memory.h), and none is lost so.
 *
 * destination (get-to-peer): the one node the get is asked of, by its zenoh
 * id: it is asked on the link that reaches that node and on no other, not of
 * the session's own queryables and not of a multicast group. A node the
 * session has no link to is not asked, and the get completes with no reply;
 * it is never widened to the others. The session's targeted-query policy
 * decides whether it is allowed: ZEXT_ERR_POLICY_OFF while it is off;
 * Z_EINVAL for an all-zero id; ZEXT_ERR_UNSUPPORTED when the library
 * cannot address a get to one node.
 *
 * fallback (get-to-peer, with a destination): ZEXT_GET_FALLBACK_GROUP asks a
 * destination no link reaches of each joined multicast group whose members
 * include it and that asks queries, and takes the replies and the final of
 * that member alone: the other members' answers never reach the callback.
 * ZEXT_GET_FALLBACK_GROUP_EVERY_MEMBER asks the same groups and takes the
 * replies and the final of every member of them, as a get to every node
 * asked of those groups would. Under either, a
 * link that reaches the destination is asked instead, and no group. A session
 * that joins no group answers ZEXT_ERR_UNSUPPORTED. Since revision
 * @abi-revision(close-keep-open-refuse-pending). ZEXT_GET_FALLBACK_NONE (0)
 * asks nobody.
 *
 * report (link-report): where what became of each send of the get is
 * written, link by link (zext_link_report_t, zext/publication.h); NULL for
 * none. A report the call cannot fill refuses the get with the code its
 * reading answers, nothing asked; a library that cannot say what became of
 * each send apart answers ZEXT_ERR_UNSUPPORTED, nothing asked. A get that asked
 * no node, no link and no group being there for it, is Z_OK and ends at once,
 * and its report counts no send: count and past_capacity are 0. The library's
 * log is told of a get that asked nobody, the session's own queryables
 * included, at ZEXT_LOG_LEVEL_INFO (zext/node.h). Since revision
 * @abi-revision(get-link-report): the base of the struct ends where
 * report begins, so a program built before it states none.
 *
 * Another fallback, a fallback without a destination or a reserved byte not
 * zero (reserved_report's included) is ZEXT_ERR_UNSUPPORTED. */
typedef struct zext_get_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_link_set_t links;
  zext_get_end_fn *ended;
  const z_id_t *destination;
  zext_get_fallback_t fallback;
  uint8_t reserved[7];
  zext_link_report_t *report;
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_report; /* zero; report takes 8 bytes on every target */
#endif
} zext_get_options_t;

/* A liveliness get's options beside upstream's.
 *
 * ended as a get's (get-options), and a cut answer is told as a get's;
 * reserved and reserved_size as a get's.
 *
 * destination (get-to-peer): the one node the tokens are asked of, by its
 * zenoh id: they are asked on the link to that node alone, and are the
 * session's own where it names the session. A node the session has no link to
 * is not asked, and the get ends with no reply. NULL asks every node, as
 * zenoh-pico does; the policy and the refusals are a get's destination's. A
 * session in the router role answers the tokens of every node from its own
 * tables, so there it is ZEXT_ERR_UNSUPPORTED. Since revision
 * @abi-revision(liveliness-get-to-a-node).
 *
 * fallback: any but 0 is ZEXT_ERR_UNSUPPORTED. It is for a get asked of a
 * multicast group, and no liveliness get is.
 *
 * links (switch-doors): the links the snapshot's Interest is sent on, as a
 * get's set; a set of no slot states none, and the snapshot is asked of every
 * link, as zenoh-pico asks it. The session's entity-link-restriction policy
 * decides whether a set is allowed, as for a get. Since revision
 * @abi-revision(liveliness-get-on-a-link-set). */
typedef struct zext_liveliness_get_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_get_end_fn *ended;
  const z_id_t *destination;
  zext_get_fallback_t fallback;
  uint8_t reserved[7];
  zext_link_set_t links;
} zext_liveliness_get_options_t;

/* The options of each declaring function beside upstream's: the set of links
 * the entity, or the key's declaration, is declared on. A subscriber's, a
 * queryable's, a querier's and a token's say how the set is read too
 * (link_rule, zext/links.h); a struct_size that ends before link_rule, a program's built
 * before the member, states no rule. */
typedef struct zext_subscriber_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_link_set_t links;
  /* Past the base, since revision @abi-revision(entity-link-rules): */
  zext_link_rule_t link_rule; /* ZEXT_LINK_RULE_* bits; zero: as before */
  uint8_t reserved_rule[7]; /* zero */
} zext_subscriber_options_t;

/* A queryable's: the set of links it is declared on. */
typedef struct zext_queryable_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_link_set_t links;
  /* Past the base, since revision @abi-revision(entity-link-rules): */
  zext_link_rule_t link_rule; /* ZEXT_LINK_RULE_* bits; zero: as before */
  uint8_t reserved_rule[7]; /* zero */
} zext_queryable_options_t;

/* A querier's: the set of links its gets are asked on. */
typedef struct zext_querier_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_link_set_t links;
  /* Past the base, since revision @abi-revision(entity-link-rules): */
  zext_link_rule_t link_rule; /* ZEXT_LINK_RULE_* bits; zero: as before */
  uint8_t reserved_rule[7]; /* zero */
} zext_querier_options_t;

/* A liveliness token's: the set of links it is declared on. */
typedef struct zext_liveliness_token_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_link_set_t links;
  /* Past the base, since revision @abi-revision(every-link): */
  zext_link_rule_t link_rule; /* ZEXT_LINK_RULE_* bits; zero: as before */
  uint8_t reserved_rule[7]; /* zero */
} zext_liveliness_token_options_t;

/* A liveliness subscriber's: the set of links it is declared on. */
typedef struct zext_liveliness_subscriber_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_link_set_t links;
} zext_liveliness_subscriber_options_t;

/* A key's declaration, told to the nodes behind the links of the set only: a
 * declaration apart from one of the same key on other links or on none,
 * shared by a later declaration of the key on the same set alone. An entity
 * declared on the key names it by the declaration only where the entity's own
 * set lies within this one; a put or a get, which may go to any link, names
 * the key whole. Whether the set is allowed is the session's
 * entity-link-restriction policy, as for every set here, whatever its
 * key-wire-form policy: that one says when a link of the set is told, which
 * under on-use is before the first message that names the key by the
 * declaration. */
typedef struct zext_keyexpr_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_link_set_t links;
} zext_keyexpr_options_t;

/* z_get with ext.
 * Requires: Z_FEATURE_QUERY and any of get-options, get-to-peer,
 * switch-doors. */
#if defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1 && \
    ((defined(ZEXT_FEATURE_GET_OPTIONS) && ZEXT_FEATURE_GET_OPTIONS == 1) || \
     (defined(ZEXT_FEATURE_GET_TO_PEER) && ZEXT_FEATURE_GET_TO_PEER == 1) || \
     (defined(ZEXT_FEATURE_SWITCH_DOORS) && ZEXT_FEATURE_SWITCH_DOORS == 1))
ZEXT_API void ZEXT_CALL zext_get_options_default(zext_get_options_t *options);
ZEXT_API z_result_t ZEXT_CALL
zext_get(const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
         const char *parameters, z_moved_closure_reply_t *callback,
         z_get_options_t *options, const zext_get_options_t *ext);
#endif

/* z_liveliness_get with ext.
 *
 * A node that is no router tells the tokens it holds only where its own
 * session's interest-answer policy is on. Off, which is that policy's default
 * and zenoh-pico's one behaviour, it answers neither call, its tokens alive or
 * not: the get hands no reply of that node and ends at its timeout
 * (ZEXT_GET_TIMED_OUT), where zenoh-pico's never ends.
 * Requires: get-options, Z_FEATURE_QUERY, Z_FEATURE_LIVELINESS. */
#if defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1 && \
    defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1 && \
    defined(ZEXT_FEATURE_GET_OPTIONS) && ZEXT_FEATURE_GET_OPTIONS == 1
ZEXT_API void ZEXT_CALL
zext_liveliness_get_options_default(zext_liveliness_get_options_t *options);
ZEXT_API z_result_t ZEXT_CALL zext_liveliness_get(
    const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
    z_moved_closure_reply_t *callback, z_liveliness_get_options_t *options,
    const zext_liveliness_get_options_t *ext);
#endif

/* The declaring functions with ext.
 * Requires: switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE,
 * Z_FEATURE_LIVELINESS. */
#if defined(ZEXT_FEATURE_SWITCH_DOORS) && ZEXT_FEATURE_SWITCH_DOORS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1 && \
    defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1 && \
    defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1
ZEXT_API void ZEXT_CALL
zext_subscriber_options_default(zext_subscriber_options_t *options);
ZEXT_API z_result_t ZEXT_CALL zext_declare_subscriber(
    const z_loaned_session_t *session, z_owned_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback,
    const z_subscriber_options_t *options,
    const zext_subscriber_options_t *ext);
ZEXT_API void ZEXT_CALL
zext_queryable_options_default(zext_queryable_options_t *options);
ZEXT_API z_result_t ZEXT_CALL zext_declare_queryable(
    const z_loaned_session_t *session, z_owned_queryable_t *queryable,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_query_t *callback,
    const z_queryable_options_t *options, const zext_queryable_options_t *ext);
ZEXT_API void ZEXT_CALL
zext_querier_options_default(zext_querier_options_t *options);
ZEXT_API z_result_t ZEXT_CALL zext_declare_querier(
    const z_loaned_session_t *session, z_owned_querier_t *querier,
    const z_loaned_keyexpr_t *keyexpr, z_querier_options_t *options,
    const zext_querier_options_t *ext);
ZEXT_API void ZEXT_CALL
zext_liveliness_token_options_default(zext_liveliness_token_options_t *options);
ZEXT_API z_result_t ZEXT_CALL zext_liveliness_declare_token(
    const z_loaned_session_t *session, z_owned_liveliness_token_t *token,
    const z_loaned_keyexpr_t *keyexpr,
    const z_liveliness_token_options_t *options,
    const zext_liveliness_token_options_t *ext);
ZEXT_API void ZEXT_CALL zext_liveliness_subscriber_options_default(
    zext_liveliness_subscriber_options_t *options);
ZEXT_API z_result_t ZEXT_CALL zext_liveliness_declare_subscriber(
    const z_loaned_session_t *session, z_owned_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback,
    z_liveliness_subscriber_options_t *options,
    const zext_liveliness_subscriber_options_t *ext);
#endif

/* z_declare_keyexpr with ext; declared is written on Z_OK alone.
 * Requires: keyexpr-on-links. */
#if defined(ZEXT_FEATURE_KEYEXPR_ON_LINKS) && ZEXT_FEATURE_KEYEXPR_ON_LINKS == 1
ZEXT_API void ZEXT_CALL
zext_keyexpr_options_default(zext_keyexpr_options_t *options);
ZEXT_API z_result_t ZEXT_CALL zext_declare_keyexpr(
    const z_loaned_session_t *session, z_owned_keyexpr_t *declared,
    const z_loaned_keyexpr_t *keyexpr, const zext_keyexpr_options_t *ext);
#endif

/* ---- A closed key set (key-set-closed) ---------------------------------- */

/* The keys a program's sessions handle, the entities it declares on them and
 * which of them a message on each key reaches, as the program lays them out:
 * every key's bytes joined in sorted byte order (UTF-8, not NUL-terminated)
 * and where each ends; key_count * 5 + 1 selection offsets, a key's five
 * cells in the kind order of the ZEXT_ENTITY_* values, into the members, each
 * an entity's row; and the entity rows, ascending by kind and then key, each
 * declared once. A session whose key-set policy resolves closed takes a
 * peer's message, a peer's declaration, a reply and a local declaration only
 * as the set admits them: a local declaration on a key outside the set answers
 * ZEXT_ERR_KEY_OUTSIDE_SET, one in a role the set does not declare on its key
 * ZEXT_ERR_KEY_ROLE_UNDECLARED. A closed session handed no set takes no key.
 * A peer's subscriber, queryable or token is taken where its key expression
 * meets a key of the set, or a key made of one as below. One that meets none
 * could reach nothing of the session: it takes no room, reaches no publisher
 * or querier, and is told to no listener.
 * An advanced publisher or subscriber is admitted by the row of its own key
 * alone: what the library declares beside it, a cache's queryable, a token or
 * what a heartbeat is sent and heard on, stands on a key made of that one,
 * <key>/@adv/..., which holds ids no set can state ahead, and is not asked of
 * the set. A peer's message on such a key, an advanced publisher's heartbeat,
 * is taken where <key> is a key of the set, and reaches the subscribers whose
 * keys match it. A set that states such a key as well means the same.
 * Sized: the whole struct is its base. An entity's row is 4 bytes and stays so.
 * Requires: key-set-closed. Stable. */
typedef struct zext_key_set_entity_t {
  zext_entity_kind_t kind;
  uint8_t link_set; /* the number of the entity's set of links
                       (zext_config_set_link_sets), 0 for none */
  uint16_t key;     /* the key's place in the sorted key table */
} zext_key_set_entity_t;

/* The closed key set, as stated above, handed to zext_config_set_key_set. */
typedef struct zext_key_set_t {
  size_t struct_size;
  const char *text;
  size_t text_len;
  const uint16_t *ends;
  size_t key_count;
  const uint16_t *offsets;
  size_t offset_count;
  const uint16_t *members;
  size_t member_count;
  const zext_key_set_entity_t *entities;
  size_t entity_count;
} zext_key_set_t;

#if defined(ZEXT_FEATURE_KEY_SET_CLOSED) && ZEXT_FEATURE_KEY_SET_CLOSED == 1
/* Hand config the closed key set set lays out, judged whole at the call. The
 * arrays are borrowed, not copied: they stay readable and unchanged while the
 * config or a session opened from it stands (static const arrays). A NULL set
 * takes the set back; a second call replaces the first. Z_OK; ZEXT_ERR_NULL for
 * a NULL config or a NULL array with a count; Z_EINVAL for a struct_size
 * short of the struct; Z_EINVAL for text that is not UTF-8, a kind no
 * ZEXT_ENTITY_* names, or arrays that are no table; ZEXT_ERR_UNSUPPORTED
 * for a row that names a set of links (link_set) in a build without the
 * entity-link-table capability. A refused call leaves the
 * config as it was. z_open refuses with ZEXT_ERR_CONFIG_INVALID_VALUE a config
 * with a set whose session resolves key-set open, and with
 * ZEXT_ERR_UNSUPPORTED a config with a set in a library that holds no session
 * to a key set. */
ZEXT_API z_result_t ZEXT_CALL zext_config_set_key_set(
    z_loaned_config_t *config, const zext_key_set_t *set);
#endif /* ZEXT_FEATURE_KEY_SET_CLOSED */

/* ---- A token's state (token-state) ------------------------------------- */

/* Where a liveliness token stands with the peers of the links it may use (its
 * set, every link for a token declared with none). PENDING: no such link is
 * up. OPENING: one that is up still owes its peer the token. ACTIVE: every
 * one that is up told its peer, one at least. CLOSED: its session is closed.
 * A later release may add a phase; read one you do not know as not ACTIVE.
 * There is no closing phase: an undeclaration takes the handle this reads
 * through. told names the links whose peer holds it, told_unnamed a link no
 * slot names; last_error is ZEXT_ERR_TRANSPORT_TX_FAILED while a link that owes
 * it waits to send again a turn it refused, Z_OK otherwise. The reserved
 * members are written zero. Sized: the whole struct is its base. Stable; the
 * function is in a build with the token-state
 * capability, apart from switch-doors: a program reads a token's state without
 * stating any set. */
typedef struct zext_liveliness_token_state_t {
  size_t struct_size;
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_token_phase_t phase;
  uint8_t reserved[7];
  zext_link_set_t told;
  bool told_unnamed;
  z_result_t last_error;
  uint8_t reserved_tail[6];
} zext_liveliness_token_state_t;

#if defined(ZEXT_FEATURE_TOKEN_STATE) && ZEXT_FEATURE_TOKEN_STATE == 1
/* Z_OK and the state (CLOSED included); ZEXT_ERR_NULL for a NULL token or out;
 * Z_EINVAL for a struct_size short of the struct; ZEXT_ERR_UNSUPPORTED for a
 * library that keeps no such record. A refusal writes nothing. */
ZEXT_API z_result_t ZEXT_CALL
zext_liveliness_token_get_state(const z_loaned_liveliness_token_t *token,
                                zext_liveliness_token_state_t *out);
#endif /* ZEXT_FEATURE_TOKEN_STATE */

/* ---- Declarations told again ------------------------------------------- */

/* Tell the peer of every link of the session that is up everything the
 * session holds again (its subscriptions, queryables, tokens and interests),
 * as a link that has just come up is told, at the pace the session states.
 * Nothing the session holds changes: each entity keeps its id and its route.
 * For a program that holds that a peer lost declarations the session made.
 * Requires: redeclare. Stable.
 *
 * The number of links told (0 when none is up), ZEXT_ERR_SESSION_CLOSED for a
 * closed session, ZEXT_ERR_UNSUPPORTED when the library keeps no record of
 * what the session declared, ZEXT_ERR_NULL for a null session. */
#if defined(ZEXT_FEATURE_REDECLARE) && ZEXT_FEATURE_REDECLARE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_session_redeclare(const z_loaned_session_t *session);
#endif

/* The same telling narrowed to one entity: the peer of every link that is up
 * and that the entity's links admit (its link set, when it was declared on
 * one) is told the entity's declaration again, under its id. A link whose own
 * telling of the session's declarations has not reached the entity is told it
 * by that telling, and is not counted. Nothing the session holds changes.
 *
 * The number of links told (0 when none is up), ZEXT_ERR_ENTITY_UNKNOWN for
 * an entity whose declaration no longer stands, ZEXT_ERR_SESSION_CLOSED for an
 * entity of a closed session, ZEXT_ERR_UNSUPPORTED when the library keeps
 * no record of what the session declared, ZEXT_ERR_NULL for a NULL entity. */
#if defined(ZEXT_FEATURE_REDECLARE) && ZEXT_FEATURE_REDECLARE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_subscriber_redeclare(const z_loaned_subscriber_t *subscriber);
#if defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_queryable_redeclare(const z_loaned_queryable_t *queryable);
#endif
#if defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1
ZEXT_API z_result_t ZEXT_CALL
zext_liveliness_token_redeclare(const z_loaned_liveliness_token_t *token);
#endif
#endif

/* ================================================ a standing entity's settings
 *
 * A subscriber's allowed origin and a queryable's completeness and allowed
 * origin, which zenoh-pico reads once, as it declares the entity, read back
 * and changed in place, in a build with the entity-settings capability. The
 * entity keeps its id, its callback and its key. Stable; off by default. */

/* The bits of zext_entity_settings_t::stated; their type since revision
 * @abi-revision(constant-types). */
typedef uint32_t zext_entity_settings_stated_t;
#define ZEXT_ENTITY_SETTINGS_COMPLETE ((zext_entity_settings_stated_t)1u << 0)
#define ZEXT_ENTITY_SETTINGS_ORIGIN ((zext_entity_settings_stated_t)1u << 1)

/* A subscriber's or a queryable's settings. A struct the library writes and
 * reads, under the SIZED STRUCTS rule, since revision
 * @abi-revision(entity-settings). The members hold their values in one byte
 * each; the reserved members are zero. */
typedef struct zext_entity_settings_t {
  size_t struct_size;     /* set by the program */
  zext_entity_settings_stated_t stated; /* ZEXT_ENTITY_SETTINGS_* of the
                                           members it holds */
  uint8_t complete;       /* a queryable's: whether it answers for the
                             whole of its key */
  uint8_t allowed_origin; /* a z_locality_t value */
  uint8_t reserved[2];
} zext_entity_settings_t;

#if defined(ZEXT_FEATURE_ENTITY_SETTINGS) && ZEXT_FEATURE_ENTITY_SETTINGS == 1
/* Writes the subscriber's allowed origin, stated alone, as a change last left
 * it. Z_OK; ZEXT_ERR_NULL for a NULL argument; Z_EINVAL for a short struct
 * and for a liveliness subscriber, which has no such settings;
 * ZEXT_ERR_ENTITY_UNKNOWN for a subscriber whose declaration no longer
 * stands; ZEXT_ERR_SESSION_CLOSED for one of a closed session;
 * ZEXT_ERR_UNSUPPORTED from a library that reads no standing entity's
 * settings. Nothing is written when refused. */
ZEXT_API z_result_t ZEXT_CALL
zext_subscriber_get_settings(const z_loaned_subscriber_t *subscriber,
                             zext_entity_settings_t *out);
/* Changes the members stated names. An origin that stops admitting remote
 * samples retracts the subscriber from every peer it was declared to, under
 * its id, and it hears its session alone; one that admits them again declares
 * it to them under the same id. The settings read back are taken whole.
 * Refused, nothing changes: ZEXT_ERR_NULL for a NULL argument; Z_EINVAL for a
 * short struct, a stated completeness, an origin z_locality_t does not name,
 * and a liveliness subscriber; ZEXT_ERR_UNSUPPORTED for a stated bit, a
 * reserved byte or a byte past the struct this library does not have, for an
 * origin of Z_LOCALITY_SESSION_LOCAL in a build that delivers none of the
 * session's own samples (Z_LOCALITY_ANY is taken there and hears the peers
 * alone, read back as Z_LOCALITY_REMOTE), and from a library that changes no
 * standing entity; ZEXT_ERR_ENTITY_UNKNOWN
 * and ZEXT_ERR_SESSION_CLOSED as above; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY where
 * the session has no room for what the change declares on its behalf. */
ZEXT_API z_result_t ZEXT_CALL
zext_subscriber_set_settings(const z_loaned_subscriber_t *subscriber,
                             const zext_entity_settings_t *settings);
#if defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
/* zext_subscriber_get_settings for a queryable: its completeness and its
 * allowed origin, both stated. */
ZEXT_API z_result_t ZEXT_CALL
zext_queryable_get_settings(const z_loaned_queryable_t *queryable,
                            zext_entity_settings_t *out);
/* zext_subscriber_set_settings for a queryable, which takes a completeness
 * too: a changed completeness is declared again to every peer the queryable
 * was declared to, under its id. In a build that answers none of the
 * session's own queries Z_LOCALITY_SESSION_LOCAL is ZEXT_ERR_UNSUPPORTED and
 * Z_LOCALITY_ANY is the peers' alone, read back as Z_LOCALITY_REMOTE. */
ZEXT_API z_result_t ZEXT_CALL
zext_queryable_set_settings(const z_loaned_queryable_t *queryable,
                            const zext_entity_settings_t *settings);
#endif
#endif

/* ---- Key ids every node of a deployment shares (shared-key-ids) ---- */

/* Hand config the key ids every node of the deployment shares: count
 * entries, entry i the id ids[i] and the key expression keys[i], a
 * NUL-terminated UTF-8 string. The session z_open makes of the config holds
 * the dictionary: it reads an id the dictionary names though its peer never
 * declared it, declares no key expression under one of its ids, and names a
 * key by one as its key-wire-form policy says (shared: the key's id, or the
 * id of the longest entry that ends at one of its slashes followed by the
 * rest, whichever is cheaper than the whole key). Two nodes tell each other in
 * the handshake which dictionary they hold, and read and name keys by it where
 * it is the same; a link to a peer that told of another is of the declared
 * form, but over a link that may lose a message, where every key goes whole.
 *
 * The key-wire form says how the session names what it sends, and nothing of
 * how it reads. Of a peer that tells of none, another library's or an earlier
 * build's, an id it did not declare is read in the dictionary under every form,
 * over a link and in a group, until the peer declares another key under one of
 * the ids. Where a message of the peer's was lost before it named a key by an
 * id, as a number missing from those of its reliable messages shows over any
 * link and in a group, the declaration of the
 * id may be what was lost: the id is read there only where the deployment says
 * that the peer holds the dictionary, by shared for its endpoint or among
 * zext/key-ids/holders, below.
 *
 * In a group, in a build with group-key-form, the first JOIN the session hears
 * of such a member decides, by the number it says the member's next reliable
 * message has:
 *   0          nothing of the member went unheard, and its ids are read from its
 *              first message on, but where one was lost before it named a key so;
 *   any other  the member may have declared the id before, whether it stood
 *              before the session or came after it: its ids are not read yet.
 * An id not read is read once the member ended an answer to the session's ask
 * for the keys it numbers. A best-effort message is read so only behind a
 * reliable one that was, and one of a member that numbers each priority apart
 * never is. Until then each message that names its key by such an id, be it a
 * value, a query or a declaration, is let go of: it is counted in
 * unread_key_dropped (zext_session_counts_t, links.h), and the log says so once
 * for the member, with its address and its zid. A node made to a fixed list of
 * ids often begins at any number and declares no key: one that ends an answer
 * is read from there on, what it sent before being counted, and one that ends
 * none is never read. State such a node among zext/key-ids/holders, by which
 * its ids are read from its first message on, whatever number it begins at. So
 * are those of every such member of a group whose policy group-key-form is
 * shared, or whose endpoint's key-wire form is.
 *
 * Under shared such a peer is sent the declaration of an
 * entry once, before the first message that names a key by it, and of no other
 * key: z_declare_keyexpr succeeds, and a key the dictionary does not name goes
 * whole, as one whose entry the link has no room to declare does. Over a link
 * that may lose a message, as a datagram's may, shared declares no key to any
 * peer, a router included, and sends every key whole, but to a peer that told
 * of the same dictionary, whose keys go by it. A peer that told of none and
 * names a key by an id of the dictionary it did not declare is taken to hold it
 * from there on: its keys go by the ids alone over either kind of link, as they
 * do to one the document states to hold it (zext/key-ids/holders, below).
 * declared is upstream's form there too: a declaration lost leaves the peer
 * without the key of its id until the link ends.
 *
 * State declared, the default, for the endpoint of a peer that numbers its own
 * keys: under shared a declaration of its lost on the way is taken for one it
 * did not need to send, and its id names the dictionary's key. A count of 0 takes back
 * a dictionary handed before. The config's document may state the same as
 * zext/key-ids (zext_config_apply_document): a dictionary handed here replaces
 * the document's, a form stated for an endpoint here replaces the document's
 * for that endpoint, and what is not stated here is the document's.
 *
 * In a build with group-key-form the document alone states, as
 * zext/key-ids/holders, a list of zids: the nodes that hold the dictionary and
 * tell of none, as one that only listens. Each is a text of 1 to 32 lowercase
 * hexadecimal digits in the order z_id_to_string writes them, the zid's last
 * byte first, with its leading zeros or without; the bytes the other way round
 * are another node. A group whose policy group-key-form is shared counts such a
 * member as holding the list from its first JOIN on, and a link of shared names
 * keys to it by the ids alone from its first message on, over either kind of
 * link; a router is named keys as any other router. What the node shows against
 * it stands for as long as it lives, and the log says so once with its zid:
 * telling of another dictionary, or declaring a key of its own under one of the
 * ids (to a group, any key). State only a node that does hold the dictionary.
 * One that does not drops each message whose number it does not know, and
 * answers a query with no reply: no call fails, and while it says nothing
 * against the statement the log cannot tell either.
 * Requires: shared-key-ids. Stable.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL config, a NULL array with entries, or a NULL
 * key; Z_EINVAL for a key that is not UTF-8 or not a canonical key
 * expression, an id of 0, and an id or a key named twice. A refused call
 * leaves the config as it was.
 *
 * z_open then refuses with Z_EINVAL a session whose key-wire form, or
 * the form stated for one of its endpoints, is shared and whose config
 * states no dictionary, and with ZEXT_ERR_OVERFLOW a dictionary of more entries
 * than the session's MAX_SHARED_KEY_IDS: the build's, or the value the
 * config's document states under zext/limits. Of zext/key-ids/holders it
 * refuses more nodes than MAX_GROUP_MEMBERS with ZEXT_ERR_OVERFLOW, and a zid
 * of 0 or one stated twice with Z_EINVAL, the log saying which; a text that is
 * no zid refuses the document as it is applied. */
#if defined(ZEXT_FEATURE_SHARED_KEY_IDS) && ZEXT_FEATURE_SHARED_KEY_IDS == 1
ZEXT_API z_result_t ZEXT_CALL zext_config_set_key_ids(
    z_loaned_config_t *config, const uint16_t *ids, const char *const *keys,
    size_t count);
#endif /* ZEXT_FEATURE_SHARED_KEY_IDS */

#if defined(ZEXT_FEATURE_KEY_WIRE_FORMS) && ZEXT_FEATURE_KEY_WIRE_FORMS == 1
/* State the key-wire form of the link to locator apart from the session's:
 * form is "declared", "shared", "literal" or "on-use", as the key-wire-form policy
 * names its values, and locator an endpoint the config dials or listens on,
 * written as the config writes it. A link whose endpoint no statement names
 * takes the session's form; a second statement for one endpoint replaces the
 * first. A link is named by its endpoint because the peer's zid is not known
 * before the handshake. Requires: key-wire-forms, which shared-key-ids
 * brings. Stable. A
 * shared form needs the dictionary: z_open refuses it with Z_EINVAL in a
 * config that states none.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL config, locator or form; Z_EINVAL for text
 * that is not UTF-8, an empty locator, or a form the policy has no value of;
 * ZEXT_ERR_POLICY_OFF for a form the build's domain of key-wire-form leaves
 * out, and for "on-use" in a build without the keyexpr-declare-on-use
 * capability, whose z_open refuses a session stated on-use with
 * ZEXT_ERR_UNSUPPORTED. A refused call leaves the config as it was. */
ZEXT_API z_result_t ZEXT_CALL
zext_config_set_key_wire_form(z_loaned_config_t *config, const char *locator,
                              const char *form);
#endif /* ZEXT_FEATURE_KEY_WIRE_FORMS */

/* ================================================ pointer types of the functions */

typedef void (ZEXT_CALL *zext_pfn_declaration_listener_options_default_t)(
    zext_declaration_listener_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_declare_declaration_listener_t)(
    const z_loaned_session_t *session,
    zext_owned_declaration_listener_t *listener, zext_entity_kind_t entity,
    zext_moved_closure_declaration_event_t *callback,
    const zext_declaration_listener_options_t *options);
typedef void (ZEXT_CALL *zext_pfn_undeclare_declaration_listener_t)(
    zext_moved_declaration_listener_t *listener);
typedef void (ZEXT_CALL *zext_pfn_declaration_listener_drop_t)(
    zext_moved_declaration_listener_t *listener);
typedef const zext_loaned_declaration_listener_t *(
    ZEXT_CALL *zext_pfn_declaration_listener_loan_t)(
    const zext_owned_declaration_listener_t *listener);
typedef zext_moved_declaration_listener_t *(
    ZEXT_CALL *zext_pfn_declaration_listener_move_t)(
    zext_owned_declaration_listener_t *listener);
typedef void (ZEXT_CALL *zext_pfn_internal_declaration_listener_null_t)(
    zext_owned_declaration_listener_t *listener);
typedef bool (ZEXT_CALL *zext_pfn_internal_declaration_listener_check_t)(
    const zext_owned_declaration_listener_t *listener);
typedef void (ZEXT_CALL *zext_pfn_get_options_default_t)(
    zext_get_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_get_t)(
    const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
    const char *parameters, z_moved_closure_reply_t *callback,
    z_get_options_t *options, const zext_get_options_t *ext);
typedef void (ZEXT_CALL *zext_pfn_liveliness_get_options_default_t)(
    zext_liveliness_get_options_t *options);
typedef void (ZEXT_CALL *zext_pfn_subscriber_options_default_t)(
    zext_subscriber_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_declare_subscriber_t)(
    const z_loaned_session_t *session, z_owned_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback,
    const z_subscriber_options_t *options,
    const zext_subscriber_options_t *ext);
typedef void (ZEXT_CALL *zext_pfn_queryable_options_default_t)(
    zext_queryable_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_declare_queryable_t)(
    const z_loaned_session_t *session, z_owned_queryable_t *queryable,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_query_t *callback,
    const z_queryable_options_t *options, const zext_queryable_options_t *ext);
typedef void (ZEXT_CALL *zext_pfn_querier_options_default_t)(
    zext_querier_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_declare_querier_t)(
    const z_loaned_session_t *session, z_owned_querier_t *querier,
    const z_loaned_keyexpr_t *keyexpr, z_querier_options_t *options,
    const zext_querier_options_t *ext);
typedef void (ZEXT_CALL *zext_pfn_liveliness_token_options_default_t)(
    zext_liveliness_token_options_t *options);
typedef void (ZEXT_CALL *zext_pfn_liveliness_subscriber_options_default_t)(
    zext_liveliness_subscriber_options_t *options);
typedef void (ZEXT_CALL *zext_pfn_keyexpr_options_default_t)(
    zext_keyexpr_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_declare_keyexpr_t)(
    const z_loaned_session_t *session, z_owned_keyexpr_t *declared,
    const z_loaned_keyexpr_t *keyexpr, const zext_keyexpr_options_t *ext);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_key_set_t)(
    z_loaned_config_t *config, const zext_key_set_t *set);
typedef z_result_t (ZEXT_CALL *zext_pfn_liveliness_token_get_state_t)(
    const z_loaned_liveliness_token_t *token,
    zext_liveliness_token_state_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_redeclare_t)(
    const z_loaned_session_t *session);
typedef z_result_t (ZEXT_CALL *zext_pfn_subscriber_redeclare_t)(
    const z_loaned_subscriber_t *subscriber);
typedef z_result_t (ZEXT_CALL *zext_pfn_queryable_redeclare_t)(
    const z_loaned_queryable_t *queryable);
typedef z_result_t (ZEXT_CALL *zext_pfn_liveliness_token_redeclare_t)(
    const z_loaned_liveliness_token_t *token);
typedef z_result_t (ZEXT_CALL *zext_pfn_subscriber_get_settings_t)(
    const z_loaned_subscriber_t *subscriber, zext_entity_settings_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_subscriber_set_settings_t)(
    const z_loaned_subscriber_t *subscriber,
    const zext_entity_settings_t *settings);
typedef z_result_t (ZEXT_CALL *zext_pfn_queryable_get_settings_t)(
    const z_loaned_queryable_t *queryable, zext_entity_settings_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_queryable_set_settings_t)(
    const z_loaned_queryable_t *queryable,
    const zext_entity_settings_t *settings);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_key_ids_t)(
    z_loaned_config_t *config, const uint16_t *ids, const char *const *keys,
    size_t count);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_key_wire_form_t)(
    z_loaned_config_t *config, const char *locator, const char *form);

/* The functions that name zenoh-pico's liveliness types. */
#if defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1
typedef z_result_t (ZEXT_CALL *zext_pfn_liveliness_get_t)(
    const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
    z_moved_closure_reply_t *callback, z_liveliness_get_options_t *options,
    const zext_liveliness_get_options_t *ext);
typedef z_result_t (ZEXT_CALL *zext_pfn_liveliness_declare_token_t)(
    const z_loaned_session_t *session, z_owned_liveliness_token_t *token,
    const z_loaned_keyexpr_t *keyexpr,
    const z_liveliness_token_options_t *options,
    const zext_liveliness_token_options_t *ext);
typedef z_result_t (ZEXT_CALL *zext_pfn_liveliness_declare_subscriber_t)(
    const z_loaned_session_t *session, z_owned_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback,
    z_liveliness_subscriber_options_t *options,
    const zext_liveliness_subscriber_options_t *ext);
#endif

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_ROUTING_H */

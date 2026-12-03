/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/routing.h -- declarations and queries among the session's peers: the
 * declaration watch, gets addressed to one node or told how they ended, a
 * closed key set, a token's state, declarations told again and the key ids a
 * deployment shares.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_ROUTING_H
#define INCLUDE_ZEXT_ROUTING_H

#include "api.h"
#include "errors.h"
#include "links.h"

#ifdef __cplusplus
extern "C" {
#endif

/* The declaration watch: what the peers of a session declare and retract,
 * told to the program. Present only in a build with the
 * remote-declaration-watch or the declarations-synced-event capability.
 *
 * A watch is of one kind of entity, and is told each one a peer declares
 * (ZEXT_DECL_DECLARED, with the id the peer declared it under and its key)
 * and each one it retracts (ZEXT_DECL_UNDECLARED, with the id and, for a
 * subscriber or a queryable, the key it was declared on, which the peer's
 * table names: the wire names none, so a token's retraction has no key).
 * Declared with options (zext_decl_watch_declare_with_options), a watch may
 * be narrowed to a key expression: it is told the declarations on a key that
 * intersects it and the retraction of each, judged by the key it was declared
 * on. With remote-declaration-watch every event names the peer, as
 * the zenoh id its link's handshake gave; without it zid_len is 0. With
 * declarations-synced-event a watch is told once for each establishment of a
 * link that the peer has sent everything it held when the link came up
 * (ZEXT_DECL_SYNCED); without it that event is never told.
 *
 * A watch of subscribers or queryables is told first what each peer holds
 * when it is declared, as ZEXT_DECL_DECLARED events ahead of every live
 * event of that link, then what the peers declare and retract from then on,
 * on every link the session holds and every link that comes up later. Each
 * declaration is told once, or, when the library had no room to hold the
 * events a watch is owed, the watch is told how many it lost (ZEXT_DECL_LOST,
 * the count in id) ahead of its next event. A watch of tokens hears only what comes after it
 * is declared. A watch declared after a link's peer finished its initial
 * declarations is not told ZEXT_DECL_SYNCED for that link. A link that is
 * lost tells no undeclaration for what its peer held, and the members of a
 * multicast group are not watched. */

/* What an event says. */
#define ZEXT_DECL_DECLARED 0
#define ZEXT_DECL_UNDECLARED 1
#define ZEXT_DECL_SYNCED 2
#define ZEXT_DECL_LOST 3 /* added in minor version 3 */

/* The kind of entity a watch is of. */
#define ZEXT_DECL_SUBSCRIBER 0
#define ZEXT_DECL_QUERYABLE 1
#define ZEXT_DECL_TOKEN 2

/* When an event's declaration was made, against the watch. */
#define ZEXT_DECL_PHASE_UNSTATED 0 /* a _LOST, which may span both */
#define ZEXT_DECL_PHASE_INITIAL 1  /* the peer held it when the watch was
                                      declared: told in the watch's catch-up,
                                      ahead of every live event */
#define ZEXT_DECL_PHASE_LIVE 2     /* made after, and every _UNDECLARED and
                                      _SYNCED */

/* One event, as the callback reads it: 64 bytes on a 64-bit target, 48 on a
 * 32-bit one. It and the key it points to are valid only for the call. */
typedef struct zext_decl_event_t {
  size_t struct_size; /* the bytes the library filled (below) */
  uint8_t kind;      /* ZEXT_DECL_DECLARED, _UNDECLARED, _SYNCED or _LOST */
  uint8_t entity;    /* the kind the watch is of: ZEXT_DECL_SUBSCRIBER,
                        _QUERYABLE or _TOKEN */
  uint8_t zid_len;   /* how many bytes of zid name the peer; 0 when the peer
                        is not known */
  uint8_t reserved;  /* zero */
  uint64_t id;       /* the id the peer declared the entity under, which its
                        undeclaration names again; 0 for _SYNCED; the
                        count of events lost for _LOST */
  const char *keyexpr; /* the key of a _DECLARED, and of the declaration an
                          _UNDECLARED retracts where the library knows it
                          (a subscriber's or a queryable's); not
                          NUL-terminated; NULL for the others */
  size_t keyexpr_len;
  uint8_t zid[16];   /* the peer's zenoh id in the layout of z_id_t, zero past
                        zid_len */
  uint8_t phase;     /* a ZEXT_DECL_PHASE_* value; read it only when it ends at
                        or under struct_size */
  uint8_t reserved_tail[7]; /* zero */
} zext_decl_event_t;

/* THE STRUCTS A CALLBACK IS HANDED (this one, zext_stream_loss_t and
 * zext_replay_sample_t) are the library's, valid for the call. Each starts
 * with size_t struct_size, the bytes the library filled, and a member is
 * only ever added at its end: a program reads a member only when the member
 * ends at or under struct_size, so a program built against a later header
 * reads none this library does not fill.
 *
 * The program's callback. It runs where the session hands out its callbacks,
 * with no lock of the library held, so it may call into the session. */
typedef void ZEXT_CALL zext_decl_watch_fn(void *context,
                                          const zext_decl_event_t *event);

/* Runs once, after the last call, when the watch lets go of context. */
typedef void ZEXT_CALL zext_decl_watch_drop_fn(void *context);

/* An owned watch; NULL in _val when it holds none. */
typedef struct zext_owned_decl_watch_t {
  void *_val;
} zext_owned_decl_watch_t;

/* Watch the peers of session for the entity kind named (ZEXT_DECL_SUBSCRIBER,
 * _QUERYABLE or _TOKEN), telling each event to call with context, and write
 * the watch to watch. drop may be NULL.
 *
 * The library takes context on every path: on a refusal drop(context) runs
 * before this returns and watch is left NULL. Otherwise drop(context) runs once
 * the watch is dropped, or when the session is closed if that comes first.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL watch, call or session; Z_EINVAL for
 * another entity kind; ZEXT_ERR_SESSION_CLOSED for a closed session;
 * ZEXT_ERR_UNSUPPORTED when the session's engine does not watch, or the
 * build hears no declaration of that kind; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when
 * the session holds as many watches as its MAX_DECL_WATCHES admits, or as
 * many observers of what a peer declares as their bound allows. */
#if (defined(WZ_FEATURE_REMOTE_DECLARATION_WATCH) && \
    WZ_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(WZ_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
    WZ_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
ZEXT_API z_result_t ZEXT_CALL
zext_decl_watch_declare(const z_loaned_session_t *session,
                        zext_owned_decl_watch_t *watch, uint8_t entity,
                        zext_decl_watch_fn *call, zext_decl_watch_drop_fn *drop,
                        void *context);

/* Stop the watch and leave it NULL: no event is told after this returns, and
 * drop(context) has run by then, unless this is called from inside the
 * watch's own callback, when it runs as the callback returns. A NULL watch, or
 * one that holds none, is left as it is. */
ZEXT_API void ZEXT_CALL zext_decl_watch_drop(zext_owned_decl_watch_t *watch);
#endif

/* How a watch is declared. struct_size is the program's sizeof of the struct,
 * which zext_decl_watch_options_default keeps; a member is only ever added at
 * the end. */
typedef struct zext_decl_watch_options_t {
  size_t struct_size;
  const z_loaned_keyexpr_t *keyexpr; /* the key a declaration must intersect
                                        to be told, borrowed for the call;
                                        NULL for every key */
} zext_decl_watch_options_t;

/* Fill in the default options: every key. */
#if (defined(WZ_FEATURE_REMOTE_DECLARATION_WATCH) && \
    WZ_FEATURE_REMOTE_DECLARATION_WATCH == 1) || \
    (defined(WZ_FEATURE_DECLARATIONS_SYNCED_EVENT) && \
    WZ_FEATURE_DECLARATIONS_SYNCED_EVENT == 1)
ZEXT_API void ZEXT_CALL
zext_decl_watch_options_default(zext_decl_watch_options_t *options);

/* zext_decl_watch_declare, declared as options say (NULL: the defaults).
 * Refused as zext_decl_watch_declare is, and besides: Z_EINVAL for a key
 * that is not UTF-8; Z_EINVAL for options whose struct_size is under the
 * struct's first version, ZEXT_ERR_UNSUPPORTED for options longer than this
 * build's with a byte set past it; ZEXT_ERR_UNSUPPORTED for a keyed watch of
 * tokens, whose retractions name no key the library could judge them by;
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for a key longer than any the session holds. */
ZEXT_API z_result_t ZEXT_CALL zext_decl_watch_declare_with_options(
    const z_loaned_session_t *session, zext_owned_decl_watch_t *watch,
    uint8_t entity, const zext_decl_watch_options_t *options,
    zext_decl_watch_fn *call, zext_decl_watch_drop_fn *drop, void *context);
#endif

/* z_get, addressed to the one node peer names: it is asked on the link that
 * reaches that node and on no other, not of the session's own queryables and
 * not of a multicast group. A node the session has no link to is not asked,
 * and the get completes with no reply; it is never widened to the others.
 * Present in every build with the query plane; the build's targeted-query
 * policy decides whether it is allowed.
 *
 * callback and the moved parts of options are consumed on every path, as
 * z_get consumes them; on a refusal the callback's drop runs before this
 * returns. ZEXT_ERR_POLICY_OFF when the targeted-query policy is off;
 * Z_EINVAL for an all-zero peer; ZEXT_ERR_NULL for a NULL peer;
 * ZEXT_ERR_UNSUPPORTED when the session's engine cannot address a get to
 * one node; each sends nothing. Otherwise what z_get answers.
 *
 * Declared where the drop-in header declares z_get: its types are the query
 * plane's, which a header without Z_FEATURE_QUERY does not have. */
#if defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1 && \
    defined(WZ_FEATURE_GET_TO_PEER) && WZ_FEATURE_GET_TO_PEER == 1
ZEXT_API z_result_t ZEXT_CALL
zext_get_to_peer(const z_loaned_session_t *session,
                 const z_loaned_keyexpr_t *keyexpr, const char *parameters,
                 z_moved_closure_reply_t *callback, z_get_options_t *options,
                 const z_id_t *peer);
#endif

/* A get told how it ended. zenoh-pico ends a get with the drop of its reply
 * closure and says no more; these doors call ended once, with the closure's
 * context, before the closure's drop, on every path the closure is consumed
 * on, a refusal included. The end is the get's, whatever its replies were: a
 * get some peers answered and whose deadline passed first is _TIMED_OUT. A
 * get that reached nobody is _ANSWERED; one the call answers an error for is
 * _REFUSED, or _CANCELLED for a token cancelled before the call. A NULL
 * callback is told nothing.
 *
 * Options are sized (see SIZED STRUCTS); zext_get_options_default writes
 * none of the members set. destination, when not NULL, asks the get of that
 * node alone, admitted as zext_get_to_peer admits its peer; fallback is
 * reserved and only 0 is taken; reserved is zero. With NULL ext each door is
 * its upstream twin. ZEXT_ERR_UNSUPPORTED for a fallback or a reserved byte
 * set, for a destination of a liveliness get, and from an engine that keeps
 * no end of a get (the tokio engine), each with nothing asked. Present only
 * in a build with the get-options capability. */
#if defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1 && \
    defined(WZ_FEATURE_GET_OPTIONS) && WZ_FEATURE_GET_OPTIONS == 1
#define ZEXT_GET_ANSWERED 0
#define ZEXT_GET_TIMED_OUT 1
#define ZEXT_GET_CANCELLED 2
#define ZEXT_GET_CLOSED 3
#define ZEXT_GET_REFUSED 4

typedef void ZEXT_CALL zext_get_end_fn(void *context, uint8_t end);

typedef struct zext_get_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  zext_get_end_fn *ended;
  const z_id_t *destination;
  uint8_t fallback;
  uint8_t reserved[7];
} zext_get_options_t;

ZEXT_API void ZEXT_CALL zext_get_options_default(zext_get_options_t *options);
ZEXT_API z_result_t ZEXT_CALL
zext_get(const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
         const char *parameters, z_moved_closure_reply_t *callback,
         z_get_options_t *options, const zext_get_options_t *ext);
#if defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1
ZEXT_API z_result_t ZEXT_CALL zext_liveliness_get(
    const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
    z_moved_closure_reply_t *callback, z_liveliness_get_options_t *options,
    const zext_get_options_t *ext);
#endif
#endif

/* ---- A closed key set (key-set-closed) ---------------------------------- */

#if defined(WZ_FEATURE_KEY_SET_CLOSED) && WZ_FEATURE_KEY_SET_CLOSED == 1
/* The keys a program's sessions handle, the entities it declares on them and
 * which of them a message on each key reaches, as the program lays them out:
 * every key's bytes joined in sorted byte order (UTF-8, not NUL-terminated)
 * and where each ends; key_count * 5 + 1 selection offsets, a key's five
 * cells in the kind order of the ZEXT_KEY_SET_* values, into the members, each
 * an entity's row; and the entity rows, ascending by kind and then key, each
 * declared once. A session whose key-set policy resolves closed takes a
 * peer's message, a key a peer declares, a reply and a local declaration only
 * as the set admits them: a declaration on a key outside the set answers
 * ZEXT_ERR_KEY_OUTSIDE_SET, one in a role the set does not declare on its key
 * ZEXT_ERR_KEY_ROLE_UNDECLARED. A closed session handed no set takes no key.
 * Sized: the whole struct is its base. Part of the unstable surface, and
 * present only in a build with the key-set-closed capability. */
#define ZEXT_KEY_SET_PUBLISHER 0
#define ZEXT_KEY_SET_SUBSCRIBER 1
#define ZEXT_KEY_SET_QUERYABLE 2
#define ZEXT_KEY_SET_QUERIER 3
#define ZEXT_KEY_SET_LIVELINESS_TOKEN 4

typedef struct zext_key_set_entity_t {
  uint8_t kind;
  uint16_t key;
} zext_key_set_entity_t;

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

/* Hand config the closed key set set lays out, judged whole at the call. The
 * arrays are borrowed, not copied: they stay readable and unchanged while the
 * config or a session opened from it stands (static const arrays). A NULL set
 * takes the set back; a second call replaces the first. Z_OK; ZEXT_ERR_NULL for
 * a NULL config or a NULL array with a count; Z_EINVAL for a struct_size
 * short of the struct; Z_EINVAL for text that is not UTF-8, a kind no
 * ZEXT_KEY_SET_* names, or arrays that are no table. A refused call leaves the
 * config as it was. z_open refuses with ZEXT_ERR_CONFIG_INVALID_VALUE a config
 * with a set whose session resolves key-set open, and with
 * ZEXT_ERR_UNSUPPORTED a session the tokio engine opens with a set. */
ZEXT_API z_result_t ZEXT_CALL zext_config_key_set(z_loaned_config_t *config,
                                                  const zext_key_set_t *set);
#endif /* WZ_FEATURE_KEY_SET_CLOSED */

/* ---- A token's state (token-state) ------------------------------------- */

#if defined(WZ_FEATURE_TOKEN_STATE) && WZ_FEATURE_TOKEN_STATE == 1
/* Where a liveliness token stands with the peers of the links it may use (its
 * set, every link for a token declared with none). PENDING: no such link is
 * up. OPENING: one that is up still owes its peer the token. ACTIVE: every
 * one that is up told its peer, one at least. CLOSED: its session is closed.
 * A later release may add a phase; read one you do not know as not ACTIVE.
 * There is no closing phase: an undeclaration takes the handle this reads
 * through. told names the links whose peer holds it, told_unnamed a link no
 * slot names; last_error is ZEXT_ERR_TRANSPORT_TX_FAILED while a link that owes
 * it waits to send again a turn it refused, Z_OK otherwise. Sized: the whole
 * struct is its base. Part of the unstable surface, and present only in a
 * build with the token-state capability, apart from switch-doors: a program
 * reads a token's state without stating any set. */
typedef uint8_t zext_token_phase_t;
#define ZEXT_TOKEN_PENDING 0
#define ZEXT_TOKEN_OPENING 1
#define ZEXT_TOKEN_ACTIVE 2
#define ZEXT_TOKEN_CLOSED 3

typedef struct zext_liveliness_token_state_t {
  size_t struct_size;
  zext_token_phase_t phase;
  zext_link_set_t told;
  bool told_unnamed;
  z_result_t last_error;
} zext_liveliness_token_state_t;

/* Z_OK and the state (CLOSED included); ZEXT_ERR_NULL for a NULL token or out;
 * Z_EINVAL for a struct_size short of the struct; ZEXT_ERR_UNSUPPORTED for an
 * engine that keeps no such record. A refusal writes nothing. */
ZEXT_API z_result_t ZEXT_CALL
zext_liveliness_token_state(const z_loaned_liveliness_token_t *token,
                            zext_liveliness_token_state_t *out);
#endif /* WZ_FEATURE_TOKEN_STATE */

/* ---- Declarations told again ------------------------------------------- */

/* Tell the peer of every link of the session that is up everything the
 * session holds again (its subscriptions, queryables, tokens and interests),
 * as a link that has just come up is told, at the pace the session states.
 * Nothing the session holds changes: each entity keeps its id and its route.
 * For a program that holds that a peer lost declarations the session made.
 * Part of the unstable surface.
 *
 * The number of links told (0 when none is up), ZEXT_ERR_SESSION_CLOSED for a
 * closed session, ZEXT_ERR_UNSUPPORTED when the session's engine keeps no
 * record of what it declared, ZEXT_ERR_NULL for a null session. */
#if defined(WZ_FEATURE_REDECLARE) && WZ_FEATURE_REDECLARE == 1
ZEXT_API z_result_t ZEXT_CALL zext_redeclare(const z_loaned_session_t *session);
#endif

/* The same telling narrowed to one entity: the peer of every link that is up
 * and that the entity's links admit (its link set, when it was declared on
 * one) is told the entity's declaration again, under its id. A link whose own
 * telling of the session's declarations has not reached the entity is told it
 * by that telling, and is not counted. Nothing the session holds changes.
 *
 * The number of links told (0 when none is up), ZEXT_ERR_ENTITY_UNKNOWN for
 * an entity whose declaration no longer stands, ZEXT_ERR_SESSION_CLOSED for an
 * entity of a closed session, ZEXT_ERR_UNSUPPORTED when the session's engine
 * keeps no record of what it declared, ZEXT_ERR_NULL for a NULL entity. */
#if defined(WZ_FEATURE_REDECLARE) && WZ_FEATURE_REDECLARE == 1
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

/* ---- Key ids every node of a deployment shares (shared-key-ids) ---- */

/* Hand config the key ids every node of the deployment shares: count
 * entries, entry i the id ids[i] and the key expression keys[i], a
 * NUL-terminated UTF-8 string. The session z_open makes of the config holds
 * the dictionary: it reads an id the dictionary names though its peer never
 * declared it, declares no key expression under one of its ids, and names a
 * key by one as its key-wire-form policy says (shared: the key's id, or the
 * id of the longest entry that ends at one of its slashes followed by the
 * rest, whichever is cheaper than the whole key). A count of 0 takes back a
 * dictionary handed before. Every node of the deployment must hand the same
 * dictionary; a peer without it cannot read a key named by one of its ids.
 * The config's document may state the same as zext/key-ids
 * (zext_config_document): a dictionary handed here replaces the
 * document's, a form stated for an endpoint here replaces the document's
 * for that endpoint, and what is not stated here is the document's.
 * Part of the unstable surface, and present only in a build with the
 * shared-key-ids capability.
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
 * config's document states under zext/limits. */
#if defined(WZ_FEATURE_SHARED_KEY_IDS) && WZ_FEATURE_SHARED_KEY_IDS == 1
ZEXT_API z_result_t ZEXT_CALL zext_config_key_ids(z_loaned_config_t *config,
                                                  const uint16_t *ids,
                                                  const char *const *keys,
                                                  size_t count);

/* State the key-wire form of the link to locator apart from the session's:
 * form is "declared", "shared" or "literal", as the key-wire-form policy
 * names its values, and locator an endpoint the config dials or listens on,
 * written as the config writes it. A link whose endpoint no statement names
 * takes the session's form; a second statement for one endpoint replaces the
 * first. A link is named by its endpoint because the peer's zid is not known
 * before the handshake. Part of the unstable surface, and present only in a
 * build with the shared-key-ids capability.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL config, locator or form; Z_EINVAL for text
 * that is not UTF-8, an empty locator, or a form the policy has no value of;
 * ZEXT_ERR_POLICY_OFF for a form the build's domain of key-wire-form leaves
 * out. A refused call leaves the config as it was. */
ZEXT_API z_result_t ZEXT_CALL
zext_config_key_wire_form_for(z_loaned_config_t *config, const char *locator,
                              const char *form);
#endif /* WZ_FEATURE_SHARED_KEY_IDS */

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_ROUTING_H */
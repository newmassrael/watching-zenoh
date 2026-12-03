/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/links.h -- the links an entity may use, the write filter answered link
 * by link, what one link is opened with, the node at the far end of a link,
 * why a link went and what a session says of each link.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_LINKS_H
#define INCLUDE_ZEXT_LINKS_H

#include "api.h"
#include "errors.h"
#include "transport.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ---- The links an entity may use (switch-doors) ------------------------- */

/* A set of the session's links, one bit per slot: bit n names slot n. The
 * engine numbers the links: the link the session dialled is slot 0, the port
 * in row n of the list the session listens on is slot n + 1 (the links that
 * port takes share it), and the multicast group in row k of the list of
 * groups the session joins is slot 32 + k. A link no slot names (a port past
 * row 30, a group past row 31) is used by an entity that states no set only.
 * Part of the unstable surface, and present only in a build with the
 * switch-doors, the token-state or the matching-links capability. The 64
 * slots are fixed: a set of more links is a new type with doors of its own,
 * as a stream's slot rows are, and this one keeps its size and meaning. */
typedef struct {
  uint64_t slots;
} zext_link_set_t;

/* Write into out the set of the count slots slots names; a slot named twice
 * is named once. Z_OK; ZEXT_ERR_NULL for a NULL out, or a NULL slots with a
 * count; Z_EINVAL for no slot or a slot past 63. A refused call leaves
 * out as it was. */
#if defined(WZ_FEATURE_SWITCH_DOORS) && WZ_FEATURE_SWITCH_DOORS == 1
ZEXT_API z_result_t ZEXT_CALL zext_link_set_from_slots(const uint8_t *slots,
                                                       size_t count,
                                                       zext_link_set_t *out);
#endif

/* The upstream calls, each limited to the links of the set links names: an
 * entity is declared to the nodes behind those links only and hears and
 * answers nothing that arrives over the others; a querier's gets, a get and a
 * put go out on those links only. A NULL links states no set, and the call is
 * its upstream twin's. The session's entity-link-restriction policy, as its
 * open resolved it, decides whether a set is allowed.
 *
 * What the call moves in (a closure, a payload, the options' moved values) is
 * consumed on every path, as the upstream call consumes it, and a refused
 * declaration leaves its owned object NULL; each refusal declares and sends
 * nothing. Z_EINVAL for a set that names no slot; ZEXT_ERR_NULL for a NULL
 * session; ZEXT_ERR_POLICY_OFF while entity-link-restriction is off;
 * ZEXT_ERR_UNSUPPORTED when the session's engine cannot limit a call to some
 * of its links. Otherwise what the upstream call answers. A publisher's set is
 * kept by the session with the publisher, and every put and delete of it that
 * states no set of its own goes by it. */
#if defined(WZ_FEATURE_SWITCH_DOORS) && WZ_FEATURE_SWITCH_DOORS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1 && \
    defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1 && \
    defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1
ZEXT_API z_result_t ZEXT_CALL zext_declare_publisher_on_links(
    const z_loaned_session_t *session, z_owned_publisher_t *publisher,
    const z_loaned_keyexpr_t *keyexpr, const z_publisher_options_t *options,
    const zext_link_set_t *links);
ZEXT_API z_result_t ZEXT_CALL zext_declare_subscriber_on_links(
    const z_loaned_session_t *session, z_owned_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback,
    const z_subscriber_options_t *options, const zext_link_set_t *links);
ZEXT_API z_result_t ZEXT_CALL zext_declare_queryable_on_links(
    const z_loaned_session_t *session, z_owned_queryable_t *queryable,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_query_t *callback,
    const z_queryable_options_t *options, const zext_link_set_t *links);
ZEXT_API z_result_t ZEXT_CALL zext_liveliness_declare_token_on_links(
    const z_loaned_session_t *session, z_owned_liveliness_token_t *token,
    const z_loaned_keyexpr_t *keyexpr,
    const z_liveliness_token_options_t *options, const zext_link_set_t *links);
ZEXT_API z_result_t ZEXT_CALL zext_liveliness_declare_subscriber_on_links(
    const z_loaned_session_t *session, z_owned_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback,
    z_liveliness_subscriber_options_t *options, const zext_link_set_t *links);
ZEXT_API z_result_t ZEXT_CALL zext_declare_querier_on_links(
    const z_loaned_session_t *session, z_owned_querier_t *querier,
    const z_loaned_keyexpr_t *keyexpr, z_querier_options_t *options,
    const zext_link_set_t *links);
ZEXT_API z_result_t ZEXT_CALL
zext_get_on_links(const z_loaned_session_t *session,
                  const z_loaned_keyexpr_t *keyexpr, const char *parameters,
                  z_moved_closure_reply_t *callback, z_get_options_t *options,
                  const zext_link_set_t *links);
ZEXT_API z_result_t ZEXT_CALL
zext_put_on_links(const z_loaned_session_t *session,
                  const z_loaned_keyexpr_t *keyexpr, z_moved_bytes_t *payload,
                  const z_put_options_t *options, const zext_link_set_t *links);
#endif

/* ---- A key declared on a set of links (keyexpr-on-links) ---------------- */

#if defined(WZ_FEATURE_KEYEXPR_ON_LINKS) && WZ_FEATURE_KEYEXPR_ON_LINKS == 1
/* z_declare_keyexpr, the declaration told to the nodes behind the links of the
 * set only: a declaration apart from one of the same key on other links or on
 * none, shared by a later declaration of the key on the same set alone. An
 * entity declared on the key names it by the declaration only where the
 * entity's own set lies within this one; a put or a get, which may go to any
 * link, names the key whole. declared is written on Z_OK alone. The refusals
 * are the ones above. */
ZEXT_API z_result_t ZEXT_CALL zext_declare_keyexpr_on_links(
    const z_loaned_session_t *session, z_owned_keyexpr_t *declared,
    const z_loaned_keyexpr_t *keyexpr, const zext_link_set_t *links);
#endif

/* ---- A write filter answered link by link (matching-links) -------------- */

/* A publisher's or a querier's write filter answered link by link, as
 * zext_publisher_get_matching_links and zext_querier_get_matching_links
 * write it. matching: the links that are up whose peer declared what the
 * filter counts (a subscriber on the entity's key; for a querier a
 * queryable, a complete one where it asks for one); for a group, a member
 * of it. routed: the links a write of the entity (a get, for a querier)
 * goes to now: under write-filter-scope session every link of its set that
 * is up once the filter's one answer opens and none before, under link the
 * links of matching within its set and each group of the set the filters
 * do not ask, under off every link of its set that is up. The *_unnamed
 * flags say the same of the links no slot names. The session's own
 * entities are on no link: z_*_get_matching_status counts them. Sized: the
 * whole struct is its base. */
typedef struct zext_matching_links_t {
  size_t struct_size;
  zext_link_set_t matching;
  zext_link_set_t routed;
  bool matching_unnamed;
  bool routed_unnamed;
} zext_matching_links_t;

/* z_publisher_get_matching_status and z_querier_get_matching_status link by
 * link. Z_OK; ZEXT_ERR_NULL for a NULL entity or out; Z_EINVAL for a
 * struct_size short of the struct; ZEXT_ERR_SESSION_CLOSED once the entity's
 * session is closed; ZEXT_ERR_UNSUPPORTED for an engine that answers no
 * link apart. A refusal writes nothing. Present only in a build with the
 * matching-links capability. */
#if defined(WZ_FEATURE_MATCHING_LINKS) && WZ_FEATURE_MATCHING_LINKS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_get_matching_links(const z_loaned_publisher_t *publisher,
                                  zext_matching_links_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_querier_get_matching_links(const z_loaned_querier_t *querier,
                                zext_matching_links_t *out);
#endif

/* ---- The set an entity was declared on (link-set-reads) ----------------- */

/* The set of links an entity was declared on: restricted is false for one its
 * door was handed no set (or its upstream twin declared), which reaches every
 * link, and links then names no slot. A publisher's set is the one every put
 * and delete of it that states none of its own is sent on, a querier's the one
 * every get of it is asked on. Sized: the whole struct is its base. */
typedef struct zext_entity_links_t {
  size_t struct_size;
  bool restricted;
  zext_link_set_t links;
} zext_entity_links_t;

/* One door per kind; a liveliness subscriber is read by the subscriber's.
 * Z_OK; ZEXT_ERR_NULL for a NULL entity or out; Z_EINVAL for a struct_size short
 * of the struct; ZEXT_ERR_SESSION_CLOSED once the entity's session is closed;
 * ZEXT_ERR_UNSUPPORTED for an engine that keeps no set. A refusal writes
 * nothing. Present only in a build with the link-set-reads capability. */
#if defined(WZ_FEATURE_LINK_SET_READS) && WZ_FEATURE_LINK_SET_READS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1 && \
    defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1 && \
    defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_link_set(const z_loaned_publisher_t *publisher,
                        zext_entity_links_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_subscriber_link_set(const z_loaned_subscriber_t *subscriber,
                         zext_entity_links_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_queryable_link_set(const z_loaned_queryable_t *queryable,
                        zext_entity_links_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_querier_link_set(const z_loaned_querier_t *querier,
                      zext_entity_links_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_liveliness_token_link_set(const z_loaned_liveliness_token_t *token,
                               zext_entity_links_t *out);
#endif

/* The set of links a key's declaration was told to
 * (zext_declare_keyexpr_on_links), read off the key itself, so a copy reads
 * the same and so does a key of a closed session: restricted is false for one
 * declared with no set. Z_OK; ZEXT_ERR_NULL for a NULL key or out; Z_EINVAL for a
 * struct_size short of the struct; Z_EINVAL for a key that holds no
 * declaration (a view, a key made with no session, an entity's key). A
 * refusal writes nothing. Present only in a build with the keyexpr-on-links
 * capability. */
#if defined(WZ_FEATURE_KEYEXPR_ON_LINKS) && WZ_FEATURE_KEYEXPR_ON_LINKS == 1
ZEXT_API z_result_t ZEXT_CALL
zext_keyexpr_link_set(const z_loaned_keyexpr_t *keyexpr,
                      zext_entity_links_t *out);
#endif

/* ---- A config's table of sets (entity-link-table) ----------------------- */

/* A table of a config that gives an entity its set when the call that
 * declares it states none (its upstream call, or a *_on_links door handed a
 * NULL set): the set of the FIRST row whose key expression includes the
 * entity's key; no such row leaves it with none. A publisher, a subscriber, a
 * queryable, a querier, a liveliness token and a liveliness subscriber; a put,
 * a get and a key expression declaration state their own sets.
 *
 * The rows are borrowed, not copied: they stay readable and unchanged in the
 * program's memory while the config or a session opened from it stands (a
 * static const array). A count of 0 takes the table back; a second call
 * replaces the first. Z_OK; ZEXT_ERR_NULL for a NULL config, a NULL rows with a
 * count, or a NULL key; Z_EINVAL for a key that is not a canonical key
 * expression and a set that names no slot. A refused call leaves the config
 * as it was. z_open refuses with ZEXT_ERR_CONFIG_INVALID_VALUE a config with rows
 * whose session resolves entity-link-restriction off.
 *
 * The config's document may state the same rows (zext_config_document, in a
 * build with the config-document capability) as zext/entity-links, a list of
 * { key, links } whose links are the slots of the set as whole numbers:
 * { key: "lab/rig", links: [0, 2] }. A row this call would refuse, a slot past
 * 63 or named twice refuse the document. The config owns the rows it reads;
 * rows this call lends replace them, as a door's statement replaces the
 * document's, and z_open refuses the document's rows under the policy off as
 * it refuses lent ones. Present only in a build with the entity-link-table
 * capability. */
typedef struct zext_entity_links_row_t {
  const char *keyexpr;
  zext_link_set_t links;
} zext_entity_links_row_t;

#if defined(WZ_FEATURE_ENTITY_LINK_TABLE) && WZ_FEATURE_ENTITY_LINK_TABLE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_config_entity_links(z_loaned_config_t *config,
                         const zext_entity_links_row_t *rows, size_t count);
#endif

/* ---- What one link is opened with (link-settings) ---- */

/* What one link is opened with apart from the session's, stated for its
 * endpoint: the locator the config dials (Z_CONFIG_CONNECT_KEY), listens on or
 * joins (Z_CONFIG_LISTEN_KEY), written as the config writes it. A link accepted
 * on a listener takes its listener's statement, a group's conduits their
 * endpoint's. The struct is sized by the program, struct_size first, and zero
 * is every member's default: the session's width (its sn-resolution policy),
 * the config's carrier (the program's transport when zext_config_transport
 * handed one, else the system's sockets), the origin the session derives.
 *
 * sn_resolution is the width of the sequence numbers the link offers: in the
 * InitSyn it dials with, the InitAck it answers with (the smaller of its own
 * and the peer's, as zenoh's acceptor answers) and the Join of a group. The
 * handshake's rules are zenoh's: a dialler refuses an InitAck wider than its
 * InitSyn, and a group member refuses a Join of another width.
 * initial_sn, when initial_sn_stated is 1, is the link's first sequence
 * number: the origin its OpenSyn or OpenAck announces, projected onto the
 * negotiated ring as zenoh projects the one it derives (initial_sn & ring),
 * and where every conduit of a group starts. The rings are 0x7F, 0x3FFF,
 * 0x0FFFFFFF and 2^63 - 1. carrier names the stack the link rides. Present in
 * a build with the link-settings capability (WZ_FEATURE_LINK_SETTINGS of the
 * config.h of the library's build); part of the unstable surface. */
#if defined(WZ_FEATURE_LINK_SETTINGS) && WZ_FEATURE_LINK_SETTINGS == 1
typedef uint8_t zext_sn_resolution_t;
#define ZEXT_SN_RESOLUTION_SESSION 0 /* the session's: its sn-resolution */
#define ZEXT_SN_RESOLUTION_BITS_8 1
#define ZEXT_SN_RESOLUTION_BITS_16 2
#define ZEXT_SN_RESOLUTION_BITS_32 3
#define ZEXT_SN_RESOLUTION_BITS_64 4

typedef uint8_t zext_link_carrier_t;
#define ZEXT_LINK_CARRIER_CONFIG 0  /* the program's transport if handed one */
#define ZEXT_LINK_CARRIER_SYSTEM 1  /* the system's sockets */
#define ZEXT_LINK_CARRIER_PROGRAM 2 /* the program's transport */

typedef struct zext_link_settings_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  zext_sn_resolution_t sn_resolution;
  zext_link_carrier_t carrier;
  uint8_t initial_sn_stated; /* 1: initial_sn is the link's first number */
  uint8_t reserved[5];       /* zero */
  uint64_t initial_sn;
} zext_link_settings_t;

/* Fill in the default statement, no further than its struct_size: the
 * session's width, the config's carrier, the derived origin. */
ZEXT_API void ZEXT_CALL
zext_link_settings_default(zext_link_settings_t *settings);

/* State what the link to locator is opened with: settings replaces whatever
 * was stated for the endpoint before, whole, every member judged first; no
 * member of an earlier statement survives.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL config, locator or settings; Z_EINVAL for a
 * struct_size under the struct; ZEXT_ERR_UNSUPPORTED for a longer one with a
 * byte set past this library's, and for ZEXT_LINK_CARRIER_PROGRAM in a build
 * without the app-transport capability; Z_EINVAL for a locator that is
 * empty or not UTF-8, a width or carrier code no constant names, an
 * initial_sn_stated other than 0 or 1, a reserved byte set, and an origin past
 * the ring of the width the same statement states; ZEXT_ERR_POLICY_OFF for a
 * width the build's sn-resolution domain leaves out;
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap has no room for a new endpoint.
 * A refused call leaves the config as it was, the earlier statement included.
 *
 * z_open then refuses, before anything is bound or dialled, with
 * ZEXT_ERR_CONFIG_INVALID_VALUE a statement whose endpoint the config neither
 * dials nor listens on, an origin past the ring of the session's width when
 * the statement leaves the width to the session, and the program's transport
 * stated for a link of a config handed none; a link a statement moves to the
 * system's sockets or to the program's transport is judged as the same
 * locator over that stack is. ZEXT_ERR_UNSUPPORTED from z_open on the tokio
 * engine for any statement. The cooperative engine opens a session whose
 * links ride both stacks over both, each link on the stack it states. */
ZEXT_API z_result_t ZEXT_CALL
zext_config_link_settings(z_loaned_config_t *config, const char *locator,
                          const zext_link_settings_t *settings);
#endif

#if defined(WZ_FEATURE_LINK_PEER) && WZ_FEATURE_LINK_PEER == 1
/* The node at the far end of the link a message came over, as the link's
 * handshake named it, written to out. Not the message's source: a message
 * routed to this node names the node that sent it (z_sample_source_info, a
 * reply's replier), and its link's peer is the node that forwarded it. A
 * clone of the message keeps it. Z_OK; ZEXT_ERR_NOT_FOUND for a message of the
 * session's own, one the program made, one recovered from a cache, and one
 * whose link named no node (a multicast group's), out left as it was;
 * ZEXT_ERR_UNSUPPORTED where the engine names no link's peer (the tokio
 * engine); ZEXT_ERR_NULL for a NULL message or out. */
ZEXT_API z_result_t ZEXT_CALL
zext_sample_link_peer(const z_loaned_sample_t *sample, z_id_t *out);
#if defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_query_link_peer(const z_loaned_query_t *query, z_id_t *out);
#endif
#if defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
ZEXT_API z_result_t ZEXT_CALL
zext_reply_link_peer(const z_loaned_reply_t *reply, z_id_t *out);
#endif
#endif

/* ================================================ why a link went
 *
 * zenoh-pico's link event has no room for a cause, and pico's link events
 * listener is handed pico's event as it is. This library's listener
 * (zext_declare_link_events_listener) is handed a link event of its own:
 * pico's event, which the value owns, and why its link left beside it, the
 * cause the session was told (zext_link_cause_t), as the program's transport
 * stated it (zext_transport_failed) or as the engine read it from its
 * socket's failure. A PUT, and a link whose session was told no cause, carry
 * ZEXT_LINK_CAUSE_UNSTATED.
 *
 * The event a callback is handed is lent for the call: read pico's event
 * through z_link_event_loan(&event->event), and keep it past the call with
 * zext_link_event_with_cause_clone, whose copy the program drops with
 * zext_link_event_with_cause_drop. Every struct here is sized by the program,
 * struct_size first. The listener's options, places
 * (MAX_LINK_EVENTS_LISTENERS), order of events and undeclaration
 * (z_undeclare_link_events_listener) are pico's link listener's. Present in a
 * build with the link-event-cause capability (WZ_FEATURE_LINK_EVENT_CAUSE of
 * the config.h of the library's build). */
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(WZ_FEATURE_LINK_EVENT_CAUSE) && WZ_FEATURE_LINK_EVENT_CAUSE == 1
typedef struct zext_link_event_with_cause_t {
  size_t struct_size;
  z_owned_link_event_t event; /* pico's event, owned by this value */
  zext_link_cause_t cause;    /* why the link left */
} zext_link_event_with_cause_t;

typedef struct zext_link_event_with_cause_callback_t {
  size_t struct_size;
  void (ZEXT_CALL *call)(const zext_link_event_with_cause_t *event,
                         void *context);
  void (ZEXT_CALL *drop)(void *context); /* once, after the last call;
                                            may be NULL */
  void *context;
} zext_link_event_with_cause_callback_t;

/* Declare the listener above on session, its handle in listener, undeclared
 * with z_undeclare_link_events_listener; callback read no further than its
 * struct_size; options as z_declare_link_events_listener's, NULL for none.
 * Z_OK; ZEXT_ERR_NULL for a NULL listener or callback; Z_EINVAL for a
 * struct_size short of the struct or an options transport that holds
 * nothing; ZEXT_ERR_UNSUPPORTED for a longer struct with a byte set past this
 * library's; ZEXT_ERR_SESSION_CLOSED for a NULL or closed session: on each of
 * these the context stays the program's and drop does not run.
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when every place is held, drop run then. */
ZEXT_API z_result_t ZEXT_CALL zext_declare_link_events_listener(
    const z_loaned_session_t *session, z_owned_link_events_listener_t *listener,
    const zext_link_event_with_cause_callback_t *callback,
    z_link_events_listener_options_t *options);

/* Why the link of event left, written to out no further than its
 * struct_size. Z_OK; ZEXT_ERR_NULL for a NULL event or out; Z_EINVAL for a
 * struct_size of either short of its struct, nothing written. */
ZEXT_API z_result_t ZEXT_CALL
zext_link_event_cause(const zext_link_event_with_cause_t *event,
                      zext_link_cause_t *out);

/* src copied into dst: pico's event cloned with z_link_event_clone and the
 * cause with it; dst's struct_size kept, what it held not released. Z_OK;
 * ZEXT_ERR_NULL for a NULL dst or src; Z_EINVAL for a struct_size of either
 * short of the struct, nothing written. */
ZEXT_API z_result_t ZEXT_CALL
zext_link_event_with_cause_clone(zext_link_event_with_cause_t *dst,
                                 const zext_link_event_with_cause_t *src);

/* Release what a clone holds: pico's event dropped, the cause left unstated.
 * NULL, and a struct_size short of the struct, are left alone. Not for the
 * event a callback is lent, which the library releases. */
ZEXT_API void ZEXT_CALL
zext_link_event_with_cause_drop(zext_link_event_with_cause_t *event);
#endif

/* ================================================ what a session says of each link
 *
 * Which end opened each link of a session, and whether the two ends have
 * told each other the declarations they held when it came up: both its own
 * replay has sent its last turn, and, where the two meet as two peers that end
 * their declarations with the DeclareFinal of the initial interest, the peer's
 * Final has arrived (any other pair, the session's side alone). A declaration
 * made after does not withdraw it. Each is read as it stands when it is asked;
 * nothing is sent and nothing waits. Every struct here is sized by the
 * program, struct_size first. Present in a build with the link-facts
 * capability (WZ_FEATURE_LINK_FACTS of the config.h of the library's build). */
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(WZ_FEATURE_LINK_FACTS) && WZ_FEATURE_LINK_FACTS == 1
#define ZEXT_LINK_ROLE_UNSTATED 0 /* the engine cannot say */
#define ZEXT_LINK_ROLE_DIALLED 1  /* this session dialled it */
#define ZEXT_LINK_ROLE_ACCEPTED 2 /* the peer dialled it, on a port the
                                     session listens on */
#define ZEXT_LINK_ROLE_GROUP 3    /* a member of a multicast group the session
                                     joined */
/* lost_frames of a link whose count the session could not read: a group's
 * member, whose frames the group's link sends. */
#define ZEXT_LINK_LOST_FRAMES_UNREAD UINT64_MAX

/* Sized by the program: a program compiled before lost_frames sized it to
 * end at reserved, and the door writes no further than its struct_size. */
typedef struct zext_link_facts_t {
  size_t struct_size;
  uint8_t role;                /* ZEXT_LINK_ROLE_* */
  uint8_t declarations_synced; /* 1 once both ends told each other */
  uint8_t reserved[6];         /* zero */
  uint64_t lost_frames; /* frames handed to the link that it did not write */
} zext_link_facts_t;

/* What session says of link, a link z_info_links or a link event handed the
 * program (or a clone of one), found among the session's links by its peer
 * and its two ends, written to out no further than its struct_size. Z_OK;
 * ZEXT_ERR_NULL for a NULL session, link or out; Z_EINVAL for a struct_size short
 * of the struct; ZEXT_ERR_SESSION_CLOSED for a closed session;
 * ZEXT_ERR_LINK_UNKNOWN when no link of the session is link (it went since,
 * or its ends were taken out of the value). out is written only with Z_OK. */
ZEXT_API z_result_t ZEXT_CALL zext_link_facts(const z_loaned_session_t *session,
                                              const z_loaned_link_t *link,
                                              zext_link_facts_t *out);

/* Sized as zext_link_facts_t is: the base ends at accepted_synced. */
typedef struct zext_session_links_t {
  size_t struct_size;
  size_t dialled;         /* unicast links up that the session dialled */
  size_t accepted;        /* unicast links up that it accepted */
  size_t dialled_synced;  /* of dialled, those whose declarations are synced */
  size_t accepted_synced; /* of accepted, those whose declarations are synced */
  uint64_t lost_frames;   /* summed over the counted links, saturating */
} zext_session_links_t;

/* The session's unicast links that are up, counted by the end that opened
 * each and by whether its declarations are synced, in one walk of the links
 * and no callback; a group's members are counted in none. Written to out no
 * further than its struct_size. Z_OK; ZEXT_ERR_NULL for a NULL session or out;
 * Z_EINVAL for a struct_size short of the struct; ZEXT_ERR_SESSION_CLOSED for a
 * closed session. out is written only with Z_OK. */
ZEXT_API z_result_t ZEXT_CALL
zext_session_links(const z_loaned_session_t *session,
                   zext_session_links_t *out);
#endif

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_LINKS_H */
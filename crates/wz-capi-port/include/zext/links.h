/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/links.h -- the links an entity may use, the write filter answered link
 * by link, what one link is opened with, the node at the far end of a link,
 * why a link went, what a session says of each link, why a call failed and
 * what came of an endpoint.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 *
 * Every type and constant here is declared in every build; a function is
 * declared where the library has its capability, named on its Requires line. A
 * type that names one of zenoh-pico's connectivity types, which zenoh-pico
 * declares only under its own Z_FEATURE_CONNECTIVITY, stands under that switch
 * alone.
 */

#ifndef INCLUDE_ZEXT_LINKS_H
#define INCLUDE_ZEXT_LINKS_H

#include "api.h"
#include "errors.h"
#include "handles.h"
#include "transport.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================ endpoints of a pre-shared key */

/* A tls/ or a dtls/ endpoint whose two ends prove one pre-shared key in place
 * of certificates states it in its own locator, after the '#', as key=value
 * pairs parted by ';', and nowhere else:
 *   psk              the key, 16 to 32 bytes as hexadecimal digits
 *   psk_identity     the name both ends know the key by, 1 to 128 bytes. It
 *                    crosses the network unencrypted and is no secret
 *   transport        of a tls/ endpoint: tls, a stream over TCP (the default),
 *                    or dtls, datagrams over UDP
 *   min_tls_version  of a tls/ stream: 1.3 (the default), or 1.2 to take a peer
 *                    that speaks no TLS 1.3 as well
 *
 * dtls/HOST:PORT#... and tls/HOST:PORT#...;transport=dtls name the same link,
 * which reads back as dtls/HOST:PORT. Prefer dtls/: what it runs over shows
 * in the locator. A dtls/ link is DTLS 1.2.
 *
 * min_tls_version=1.2 never lowers a link both of whose ends speak TLS 1.3:
 * they run 1.3 whatever either states. A link met on TLS 1.2, a dtls/ one
 * among them, has no forward secrecy: who learns the key later can read what
 * was recorded before. Such an endpoint still offers TLS 1.3, so its key is
 * used with both versions, which RFC 8446 (Appendix E.7) neither forbids nor
 * finds analysed enough and answers by not reusing a key between them: give an
 * endpoint of min_tls_version=1.2 a key no other endpoint has. A key is for one
 * pair of nodes, one that dials and one that listens (RFC 9257, section 6), and
 * is made of at least 128 bits of randomness, never of a password.
 *
 * z_open answers ZEXT_ERR_CONFIG_INVALID_VALUE and opens nothing for psk or
 * psk_identity without the other; for either beside a certificate, a private
 * key or enable_mtls of the same locator; for a dtls/ endpoint with no key; for
 * a value outside the ones above; and for min_tls_version without a key, of a
 * dtls/ link, or of 1.2 in a library without link-tls-psk-legacy-suite. A
 * transport of dtls in a library without link-dtls is
 * ZEXT_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN.
 *
 * A peer of another key, or of another identity, is refused at once by a tls/
 * link. A dtls/ port tells such a peer nothing, so its dial waits as for a
 * peer that is not there, until the open's own timeout. No answer of either
 * link tells whether it was the key or the identity.
 *
 * zp_config_get hands back an endpoint as the program wrote it, its psk
 * included. No locator told to a peer holds the key. A log line shows the key's
 * length in its place where it is written under psk, under a name that is none
 * of an endpoint's, or under no name; a key written as the value of another of
 * an endpoint's names (iface=KEY) is shown there as that name's value is.
 * Requires: link-tls-psk; a dtls link: link-dtls; min_tls_version=1.2:
 * link-tls-psk-legacy-suite. */

/* ================================================ constants */

/* The width of the sequence numbers a link offers (zext_link_settings_t). The
 * rings are 0x7F, 0x3FFF, 0x0FFFFFFF and 2^63 - 1. */
typedef uint8_t zext_sn_resolution_t;
#define ZEXT_SN_RESOLUTION_SESSION ((zext_sn_resolution_t)0) /* the session's:
                                                                 its sn-resolution */
#define ZEXT_SN_RESOLUTION_BITS_8 ((zext_sn_resolution_t)1)
#define ZEXT_SN_RESOLUTION_BITS_16 ((zext_sn_resolution_t)2)
#define ZEXT_SN_RESOLUTION_BITS_32 ((zext_sn_resolution_t)3)
#define ZEXT_SN_RESOLUTION_BITS_64 ((zext_sn_resolution_t)4)

/* The stack a link rides (zext_link_settings_t). */
typedef uint8_t zext_link_carrier_t;
#define ZEXT_LINK_CARRIER_CONFIG ((zext_link_carrier_t)0)  /* the program's
                                       transport if the config was handed one */
#define ZEXT_LINK_CARRIER_SYSTEM ((zext_link_carrier_t)1)  /* the system's
                                                              sockets */
#define ZEXT_LINK_CARRIER_PROGRAM ((zext_link_carrier_t)2) /* the program's
                                                              transport */

/* How a second link to a link's node, gone the other way, is judged against
 * it (zext_link_settings_t). */
typedef uint8_t zext_link_crossing_t;
#define ZEXT_LINK_CROSSING_SESSION ((zext_link_crossing_t)0)    /* the
                                       session's: its crossing-links */
#define ZEXT_LINK_CROSSING_TIE_BY_ZID ((zext_link_crossing_t)1) /* the link
                                       the lower zid dialled is kept */
#define ZEXT_LINK_CROSSING_KEEP_EACH ((zext_link_crossing_t)2)  /* each link
                                       is a peer of its own */

/* How a write filter answers on one link (the write_filter member of
 * zext_link_settings_t). */
typedef uint8_t zext_link_write_filter_t;
#define ZEXT_LINK_WRITE_FILTER_SESSION ((zext_link_write_filter_t)0) /* the
                                       session's: its write-filter-scope */
#define ZEXT_LINK_WRITE_FILTER_ON ((zext_link_write_filter_t)1)  /* held back
                                       by what the link's own peer declared */
#define ZEXT_LINK_WRITE_FILTER_OFF ((zext_link_write_filter_t)2) /* never held
                                       back */

/* The loopback of a group's sockets (zext_group_options_t). */
typedef uint8_t zext_group_loopback_t;
#define ZEXT_GROUP_LOOPBACK_SESSION ((zext_group_loopback_t)0)    /* the
                                       session's: its multicast-loopback */
#define ZEXT_GROUP_LOOPBACK_OS_DEFAULT ((zext_group_loopback_t)1) /* the
                                                         system's default */
#define ZEXT_GROUP_LOOPBACK_ON ((zext_group_loopback_t)2)  /* what the session
                          sends to the group reaches the members on its host */
#define ZEXT_GROUP_LOOPBACK_OFF ((zext_group_loopback_t)3) /* the system's
                      option off, whose side is the system's: on Linux the
                      sender's, so no member on this host hears what this
                      session sends; on Windows the receiver's, so this session
                      hears nothing from its own host, and two members on one
                      host that both state it do not hear each other (z_open
                      tells so in the log) */

/* Which end opened a link (zext_link_facts_t). */
typedef uint8_t zext_link_role_t;
#define ZEXT_LINK_ROLE_UNSTATED ((zext_link_role_t)0) /* unknown here */
#define ZEXT_LINK_ROLE_DIALLED ((zext_link_role_t)1)  /* this session dialled
                                                         it */
#define ZEXT_LINK_ROLE_ACCEPTED ((zext_link_role_t)2) /* the peer dialled it, on
                                                         a port the session
                                                         listens on */
#define ZEXT_LINK_ROLE_GROUP ((zext_link_role_t)3)    /* a member of a
                                                         multicast group the
                                                         session joined */

/* A count the library does not keep, or that this link or session has none of
 * (zext_link_facts_t, zext_session_links_t, zext_session_counts_t): never 0,
 * which says that nothing was counted. */
#define ZEXT_COUNT_UNREAD UINT64_MAX

/* ================================================ the links an entity may use
 *
 * A set of the session's links, one bit per slot: bit n names slot n. The
 * library numbers the links by the row they came from, the kind of a link
 * read off its slot: the link to the endpoint in row r of the list the
 * session connects to is ZEXT_LINK_SLOT_DIAL(r), whichever row of the list a
 * walk of it reached (a configuration document's connect/endpoints keep their
 * order, the first in row 0; of the addresses inserted one by one with
 * zp_config_insert and Z_CONFIG_CONNECT_KEY the one inserted last is in
 * row 0); the port in row n of the list the session listens on is
 * ZEXT_LINK_SLOT_LISTENER(n) (the links that port takes share it); and the
 * multicast group in row k of the list of groups the session joins is
 * ZEXT_LINK_SLOT_GROUP(k). ZEXT_LINK_SLOT_NODE(n) is no link's: a config's
 * table of peers (zext_config_set_peer_slots) gives it to a node. The numbers
 * are fixed, the same in every library whatever its limits: 0 to 15 for the
 * endpoints dialled, 16 to 23 for the ports, 24 to 31 for the groups and 32 to
 * 63 for the nodes. A link no slot names (a row past its kind's slots, a link
 * to an endpoint of no row) is used by an entity that states no set only. The
 * 64 slots are fixed too: a set of more links is a new type with functions of
 * its own, as a stream's slot rows are, and this one keeps its size and
 * meaning. */
typedef struct zext_link_set_t {
  uint64_t slots;
} zext_link_set_t;

/* The slot of connect row r (below 16), of listen row n (below 8) and of group
 * k (below 8), and the n-th slot of a node (below 32), as above. */
#define ZEXT_LINK_SLOT_DIAL(r) ((uint8_t)(r))
#define ZEXT_LINK_SLOT_LISTENER(n) ((uint8_t)(16 + (n)))
#define ZEXT_LINK_SLOT_GROUP(k) ((uint8_t)(24 + (k)))
#define ZEXT_LINK_SLOT_NODE(n) ((uint8_t)(32 + (n)))

/* Write into out the set of the count slots slots names; a slot named twice
 * is named once. Z_OK; ZEXT_ERR_NULL for a NULL out, or a NULL slots with a
 * count; Z_EINVAL for no slot or a slot past 63. A refused call leaves
 * out as it was.
 * Requires: switch-doors. Stable. */
#if defined(ZEXT_FEATURE_SWITCH_DOORS) && ZEXT_FEATURE_SWITCH_DOORS == 1
ZEXT_API z_result_t ZEXT_CALL zext_link_set_from_slots(zext_link_set_t *out,
                                                       const uint8_t *slots,
                                                       size_t count);
#endif

/* A set is stated as the links member of the options of the function that
 * takes one: zext_get, zext_put, zext_declare_publisher and the declaring
 * functions of zext/routing.h, each the upstream call limited to the links
 * of the set. A set of no slot, the member's zero, states none, and the
 * call is its upstream twin's. The session's entity-link-restriction policy,
 * as its open resolved it, decides whether a set is allowed: ZEXT_ERR_NULL
 * for a NULL session; ZEXT_ERR_POLICY_OFF while entity-link-restriction is
 * off; ZEXT_ERR_UNSUPPORTED when the library cannot limit a call to some of
 * the session's links. What the call moves in is consumed on every path, as the
 * upstream call consumes it, and a refused declaration leaves its owned
 * object NULL; each refusal declares and sends nothing. A publisher's set is
 * kept by the session with the publisher, and every put and delete of it
 * goes by it. */

/* ================================================ how an entity's set is read
 *
 * The link_rule member of the options of zext_declare_subscriber,
 * zext_declare_queryable, zext_declare_querier, zext_declare_publisher and
 * zext_liveliness_declare_token says how the entity's set is read. With zero, the
 * member's default, a node is on the set where the link it is reached by, or the slot
 * a table of peers (zext_config_set_peer_slots) gives it, is named.
 * PATH_AND_PEERS makes them two conditions that must both hold: the link of
 * the set, and a peer the table names on the set's links or one it does not
 * name at all. A set that names no link's slot limits no link, and one that
 * names no peer of the table, or every one, limits no peer. REGISTERED_ONLY,
 * with PATH_AND_PEERS alone, admits only the peers the table names. HEAR_ALL,
 * a subscriber's alone, declares it to the links of its set but hears a sample
 * from every link. The rule is fixed at the declaration, against the table as
 * it stands then.
 *
 * A bit no rule names, and any rule in a build without entity-link-rules, is
 * ZEXT_ERR_UNSUPPORTED; REGISTERED_ONLY without PATH_AND_PEERS, HEAR_ALL of
 * an entity other than a subscriber, and EVERY_LINK with a slot or another
 * rule are Z_EINVAL; both before the session is read. A rule is then admitted
 * as a set is (ZEXT_ERR_NULL, ZEXT_ERR_POLICY_OFF), whatever set it reads.
 * Requires: entity-link-rules. Stable. */
typedef uint16_t zext_link_rule_t;
#define ZEXT_LINK_RULE_PATH_AND_PEERS ((zext_link_rule_t)1u)
#define ZEXT_LINK_RULE_REGISTERED_ONLY ((zext_link_rule_t)2u)
#define ZEXT_LINK_RULE_HEAR_ALL ((zext_link_rule_t)4u)
/* EVERY_LINK: the entity is on every link, those that come up later and
 * those no slot names among them, whatever set the config's key set names
 * for it. With a slot in links, or with another rule, it is Z_EINVAL. */
#define ZEXT_LINK_RULE_EVERY_LINK ((zext_link_rule_t)8u)

/* ================================================ a write filter answered link by link
 *
 * A publisher's or a querier's write filter answered link by link, as
 * zext_publisher_get_matching_links and zext_querier_get_matching_links
 * write it. matching: the links that are up whose peer declared what the
 * filter counts (a subscriber on the entity's key; for a querier a
 * queryable, a complete one where it asks for one); for a group, a member
 * of it. routed: the links a write of the entity (a get, for a querier)
 * goes to now: under write-filter-scope session every link of its set that
 * is up while the filter's one answer is open, the peer of one of those
 * links is still to say it told all it holds, or the session holds a group
 * and the entity names no one node to go to, and none otherwise: a group's
 * member may have declared a match that was lost with nobody told. Under link
 * the links of matching within its set, those of its set whose peer is still
 * to say so and each group of the set; under off every
 * link of its set that is up. The peer of a link that may lose a declaration
 * without either end told (udp) is always still to say so. The *_unnamed
 * flags say the same of the links no slot names. The session's own
 * entities are on no link: z_*_get_matching_status counts them. Sized: the
 * whole struct is its base. */
typedef struct zext_matching_links_t {
  size_t struct_size;
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_link_set_t matching;
  zext_link_set_t routed;
  bool matching_unnamed;
  bool routed_unnamed;
  uint8_t reserved[6]; /* zero */
} zext_matching_links_t;

/* z_publisher_get_matching_status and z_querier_get_matching_status link by
 * link. Z_OK; ZEXT_ERR_NULL for a NULL entity or out; Z_EINVAL for a
 * struct_size short of the base; ZEXT_ERR_SESSION_CLOSED once the entity's
 * session is closed; ZEXT_ERR_UNSUPPORTED for a library that answers no
 * link apart. A refusal writes nothing.
 * Requires: matching-links, Z_FEATURE_QUERY. Stable. */
#if defined(ZEXT_FEATURE_MATCHING_LINKS) && ZEXT_FEATURE_MATCHING_LINKS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_get_matching_links(const z_loaned_publisher_t *publisher,
                                  zext_matching_links_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_querier_get_matching_links(const z_loaned_querier_t *querier,
                                zext_matching_links_t *out);
#endif

/* ================================================ the set an entity was declared on
 *
 * The set of links an entity was declared on: restricted is false for one its
 * function was handed no set (or its upstream twin declared), which reaches
 * every link, and links then names no slot. A publisher's set is the one every
 * put and delete of it that states none of its own is sent on, a querier's the
 * one every get of it is asked on. Sized: the whole struct is its base. */
typedef struct zext_entity_links_t {
  size_t struct_size;
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  zext_link_set_t links;
  bool restricted;
  uint8_t reserved[7]; /* zero */
} zext_entity_links_t;

/* One function per kind; a liveliness subscriber is read by the subscriber's.
 * Z_OK; ZEXT_ERR_NULL for a NULL entity or out; Z_EINVAL for a struct_size short
 * of the base; ZEXT_ERR_SESSION_CLOSED once the entity's session is closed;
 * ZEXT_ERR_UNSUPPORTED for a library that keeps no set. A refusal writes
 * nothing.
 * Requires: link-set-reads, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE,
 * Z_FEATURE_LIVELINESS. Stable. */
#if defined(ZEXT_FEATURE_LINK_SET_READS) && ZEXT_FEATURE_LINK_SET_READS == 1 && \
    defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1 && \
    defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1 && \
    defined(Z_FEATURE_LIVELINESS) && Z_FEATURE_LIVELINESS == 1
ZEXT_API z_result_t ZEXT_CALL
zext_publisher_get_link_set(const z_loaned_publisher_t *publisher,
                            zext_entity_links_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_subscriber_get_link_set(const z_loaned_subscriber_t *subscriber,
                             zext_entity_links_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_queryable_get_link_set(const z_loaned_queryable_t *queryable,
                            zext_entity_links_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_querier_get_link_set(const z_loaned_querier_t *querier,
                          zext_entity_links_t *out);
ZEXT_API z_result_t ZEXT_CALL
zext_liveliness_token_get_link_set(const z_loaned_liveliness_token_t *token,
                                   zext_entity_links_t *out);
#endif

/* The set of links a key's declaration was told to (zext_declare_keyexpr),
 * read off the key itself, so a copy reads
 * the same and so does a key of a closed session: restricted is false for one
 * declared with no set. Z_OK; ZEXT_ERR_NULL for a NULL key or out; Z_EINVAL for a
 * struct_size short of the base; Z_EINVAL for a key that holds no
 * declaration (a view, a key made with no session, an entity's key). A
 * refusal writes nothing.
 * Requires: keyexpr-on-links. Stable. */
#if defined(ZEXT_FEATURE_KEYEXPR_ON_LINKS) && ZEXT_FEATURE_KEYEXPR_ON_LINKS == 1
ZEXT_API z_result_t ZEXT_CALL
zext_keyexpr_get_link_set(const z_loaned_keyexpr_t *keyexpr,
                          zext_entity_links_t *out);
#endif

/* ================================================ a config's table of sets
 *
 * A table of a config that numbers sets of links, which the entities of its
 * closed key set (zext_config_set_key_set) name: set n, from 1, is sets[n - 1],
 * and an entity's row names its set by that number in
 * zext_key_set_entity_t::link_set, 0 naming none. The set is a property of the
 * entity, not of its key: a publisher on a pattern and a publisher on a key the
 * pattern includes are two rows of the key set and keep sets of their own. An
 * entity declared by a call that states no set (its upstream call, or a
 * function whose options state no set) takes the set its own row names, the
 * row of its kind on exactly its key; an entity whose row names none, and one
 * the key set does not declare, is declared on every link, as zenoh-pico
 * declares it. A publisher, a subscriber, a queryable, a querier and a
 * liveliness token; a liveliness subscriber, which no row of a key set
 * declares, a put, a get and a key expression declaration state their own
 * sets. An advanced publisher and an advanced subscriber take their own row's
 * set, and each part of them takes it too.
 *
 * The sets are borrowed, not copied: they stay readable and unchanged in the
 * program's memory while the config or a session opened from it stands (a
 * static const array). A count of 0 takes the table back; a second call
 * replaces the first. Z_OK; ZEXT_ERR_NULL for a NULL config or a NULL sets
 * with a count; Z_EINVAL for a set that names no slot and for more than 65,535
 * sets (255 before revision @abi-revision(link-sets-by-their-number)). A
 * refused call leaves the config as it was. z_open refuses with
 * ZEXT_ERR_CONFIG_INVALID_VALUE a config whose session resolves
 * entity-link-restriction off and that states sets or an entity naming one, a
 * config with an entity naming a set past its table, and a config with sets
 * and no closed key set, which a library with this call always takes
 * (key-set-closed).
 *
 * The config's document may state the same sets (zext_config_apply_document,
 * in a build with the config-document capability) as zext/link-sets, a list of
 * { links } whose links are the slots of the set as whole numbers, numbered in
 * the list's order: [ { links: [0, 2] }, { links: [1] } ]. A set this call
 * would refuse, a slot past 63 or named twice refuse the document. The config
 * owns the sets it reads; sets this call lends replace them, as a function's
 * statement replaces the document's, and z_open judges the document's sets as
 * it judges lent ones.
 *
 * In a build with the named-link-sets capability (since revision
 * @abi-revision(named-link-sets)) a set of zext/link-sets may name group rows
 * by their ids, { groups: ["cell", "site"] }, beside its links or in their
 * place, and bear a name no other set bears, { name: "near" }; both follow the
 * rule of a link's name, and a set that names neither a slot nor a row, an id
 * named twice or a name borne twice refuse the document. z_open reads each id
 * as the slot of the group its row joins, in the order the session joins its
 * groups (the group the listen key names, the rows of zext/groups, then the
 * rows zext_config_group adds), and refuses with
 * ZEXT_ERR_CONFIG_INVALID_VALUE a set that names an id no row has. A build
 * without it refuses name and groups as members a set does not have.
 * Since revision @abi-revision(entity-link-sets).
 * Requires: entity-link-table. Stable. */
#if defined(ZEXT_FEATURE_ENTITY_LINK_TABLE) && ZEXT_FEATURE_ENTITY_LINK_TABLE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_config_set_link_sets(z_loaned_config_t *config,
                          const zext_link_set_t *sets, size_t count);
#endif

/* ================================================ a config's table of peers
 *
 * A table of a config that gives a node, named by its zid, a slot of its own
 * besides the slot of the link it came through (a connect row's, a port's, a
 * group's): a set that names the slot reaches that node alone, on
 * whichever port its link came in and whichever end dialled, so a publisher, a
 * subscriber, a queryable, a querier, a liveliness token, a put and a get are
 * limited to chosen nodes by the set they already state. A node has its slot
 * once its link comes up, before anything is told or sent over it, and until
 * its link goes. An answer that names links by slot names the slot of
 * the link, not the node's.
 *
 * A row: node is the node's zid, not all zero, compared with the one its link's
 * handshake reads; slot is one of the nodes' (ZEXT_LINK_SLOT_NODE, 32 to 63), several
 * nodes sharing one where a set is to name them together; reserved is zero, and
 * a byte of it set is
 * ZEXT_ERR_UNSUPPORTED. The rows are borrowed, not copied, as
 * zext_config_set_link_sets borrows its sets. A count of 0 takes the table
 * back; a second call replaces the first. Z_OK; ZEXT_ERR_NULL for a NULL config
 * or a NULL rows with a count; Z_EINVAL for a row as above that is not one, and
 * for two rows naming one node. A refused call leaves the config as it was.
 * z_open refuses with ZEXT_ERR_CONFIG_INVALID_VALUE a config with rows whose
 * session resolves entity-link-restriction off. Since revision
 * @abi-revision(link-slots-fixed) a slot below 32 is refused here; before it
 * z_open refused one the session numbered a link of its own by.
 * A row is 24 bytes and stays so: a later member takes reserved bytes.
 * Since revision @abi-revision(peer-slots).
 * Requires: peer-slots. Stable. */
typedef struct zext_peer_slot_row_t {
  z_id_t node;
  uint8_t slot;
  uint8_t reserved[7]; /* zero */
} zext_peer_slot_row_t;

/* Lend config the table of count rows at rows, as stated above. */
#if defined(ZEXT_FEATURE_PEER_SLOTS) && ZEXT_FEATURE_PEER_SLOTS == 1
ZEXT_API z_result_t ZEXT_CALL
zext_config_set_peer_slots(z_loaned_config_t *config,
                           const zext_peer_slot_row_t *rows, size_t count);
#endif

/* ================================================ what one link is opened with
 *
 * What one link is opened with apart from the session's, stated for its
 * endpoint: the locator the config dials (Z_CONFIG_CONNECT_KEY), listens on or
 * joins (Z_CONFIG_LISTEN_KEY), written as the config writes it. A link accepted
 * on a listener takes its listener's statement, a group's conduits their
 * endpoint's. The struct is sized by the program, struct_size first, and zero
 * is every member's default: the session's width (its sn-resolution policy),
 * the config's carrier (the program's transport when zext_config_set_transport
 * handed one, else the system's sockets), the origin the session derives.
 *
 * sn_resolution is the width of the sequence numbers the link offers: in the
 * InitSyn it dials with, the InitAck it answers with (the smaller of its own
 * and the peer's, as zenoh's acceptor answers) and the Join of a group. The
 * handshake's rules are zenoh's: a dialler refuses an InitAck of a wider
 * resolution than its InitSyn's and takes the smaller of the two batches, and a
 * group member refuses a Join of another width or batch.
 * initial_sn, when initial_sn_stated is true, is the link's first sequence
 * number: the origin its OpenSyn or OpenAck announces, projected onto the
 * negotiated ring as zenoh projects the one it derives (initial_sn & ring),
 * and where every conduit of a group starts. carrier names the stack the link
 * rides.
 *
 * The pace of the link, each 0 for the session's: batch_size is the batch the link's InitSyn or InitAck, or the
 * group's Join, offers, at most the session's (a group's: its own);
 * lease_ms the lease its OpenSyn or OpenAck, or the Join, advertises;
 * keep_alive the keepalives a link sends in one lease. join_interval_ms is
 * how often the session beacons on a group, and max_members how many members
 * it holds there, at most the group's own cap (members of
 * zext_group_options_t, MAX_GROUP_MEMBERS where it states none): a group's
 * alone.
 *
 * A link's alone: handshake_ms bounds the dial of a link to the endpoint and its handshake
 * together, as zenoh's transport/unicast/open_timeout bounds an open, and the
 * handshake of a link taken on it, as accept_timeout does; 0 for the
 * session's. crossing names how a second link to the link's node, gone the
 * other way, is judged against it: ZEXT_LINK_CROSSING_SESSION for the
 * session's crossing-links policy. Two such links are judged against each
 * other only where each is judged by its node, its own statement or the
 * session's, so both ends of a pair state alike.
 *
 * send_ms is how long a message
 * that may not be dropped (a blocking put, a declaration, a query, a reply)
 * waits for room on the link or the group, in place of the session's wait for
 * room, and on a link at most the lease it advertises; 0 for the session's, but
 * for a reply made outside its query's callback, which waits 5 seconds (below).
 * A message that may be dropped waits no longer than that, and never longer than
 * it would without it. A reply waits as a blocking message does, whatever
 * congestion control its get stated, as zenoh-pico's does.
 * The library keeps some replies for a link with no room. Since revision
 * @abi-revision(callback-reply-waits), one past them made in its queryable's
 * callback waits there where the callback-reply-waits policy is on, until the
 * link has room or its peer's host took no byte for that wait, once for a peer
 * that stopped: the next such replies to it are refused at once until it takes
 * more. The session's other links are read meanwhile, and what they brought is
 * handed to the callbacks after. That holds however many links the session has.
 * @arm(single-threaded)
 * The library has no thread of its own to read them: the reply that waits reads
 * them itself, in the zp_read or zp_spin_once its callback runs in.
 * @arm-end
 * With the policy off it is refused at once, and so it is, whatever the policy,
 * in a step the program makes with zext_session_step, which waits for no room.
 * A program with more to answer keeps the query with z_query_clone and answers
 * from a thread of its own. A reply such a thread makes to a query a link
 * brought waits for as long as the peer's host tells of more it took within
 * each wait. It is refused between one and two of its waits after the last byte
 * the peer acknowledged: its wait is send_ms as above, or, where the link states
 * none, 5 seconds whatever the lease, so 5 to 10 seconds after that byte; under
 * the tx-no-progress-deadline policy it is the policy's window where that is
 * shorter. A host whose receive buffer filled tells of room again only once
 * about all of it was read, so a peer that reads slowly without a stop is silent
 * for as long as that takes: of 128 KiB, 5 seconds at 26,000 bytes a second. For
 * a peer that reads more slowly, and for a put, a get or a declaration, whose
 * wait is the session's (wait_before_close, zext/config.h), state a wait longer
 * than the peer's receive buffer divided by the rate it reads at. Until such a peer acknowledges more, each later reply to it waits as
 * a blocking put does. Since revision
 * @abi-revision(refused-reply-told), whoever asked a query one of whose replies
 * was refused for want of room, in the callback or once its wait was spent, is
 * told an error before the final. Since revision
 * @abi-revision(oversized-reply-told), so is whoever asked a query one of whose
 * replies, its payload or its attachment, was longer than the session's bound
 * on a reply. Since revision @abi-revision(remade-reply-whole), a program that
 * was refused replies for want of room and makes each again, the same in all it
 * states, until it goes has answered the whole, and no error is told; one that
 * lets the query go without one of them, though it asked for the room, has not.
 * The library knows four such replies of one query at once, two in a build for
 * a target with no operating system: with one more refused before any of them
 * went, the error is told though each goes after all. A message sent on several
 * links waits on each for that link's: one whose wait is spent is settled as the session settles an
 * expired wait, and the message goes on waiting on the rest. A put to a set of
 * nodes, all of them or none,
 * ends at the first. retry_ms is how long the session waits after a first try
 * of the endpoint that failed, a dial, a listen or a join, in place of its own
 * pace; each next wait is twice the last up to retry_max_ms, and every wait is
 * retry_ms where retry_max_ms is 0 or no longer than it. Both 0 for the
 * session's pace; a retry_max_ms with no retry_ms is refused. They are counted
 * from the first again once the link was up. Whether the session tries again,
 * and until when, stays the session's; where it dials several endpoints in
 * turn, the turn comes again at the shortest wait one of them states, an
 * endpoint that states none waiting the session's.
 *
 * init_phase_ms and open_phase_ms bound the two exchanges of a link's handshake
 * within handshake_ms, each counted from its start: the Init's from the link's
 * InitSyn to the InitAck, or on a link taken on the endpoint to the InitSyn, and
 * the Open's from its OpenSyn to the OpenAck, or on a link taken from its
 * InitAck to the OpenSyn. 0 leaves the exchange to the whole handshake's bound,
 * which ends it in any case.
 * first_open_ms, when first_open_stated is true, is how long z_open waits for
 * the session's first link where the config dials the endpoint, dialling it
 * again meanwhile, in place of Z_CONFIG_CONNECT_TIMEOUT_KEY's: the longest of
 * the endpoints the config dials, one that states none waiting the config's.
 * Where each states 0 z_open waits for none: it returns once its first dial is
 * begun, and the session dials on behind it, without end, as its reads run.
 * group_keep_alive is the keepalives a group sends in one lease, a group's
 * alone, a group of zenoh's rules, which sends none of its own, among them; 0
 * for the group's.
 * A build without link-times takes none of send_ms, retry_ms, retry_max_ms,
 * init_phase_ms, open_phase_ms, first_open_ms, first_open_stated and
 * group_keep_alive: a statement that names one is refused there
 * (ZEXT_ERR_UNSUPPORTED), and each is the session's.
 *
 * write_filter says whether a
 * put, a delete or a get of an entity with a write filter is held back from
 * this link while its peer declared no match. SESSION: as the session's
 * write-filter-scope says. ON: held back from this link by what this link's
 * peer declared, once that peer said it told all it holds. OFF: never held back
 * from this link, whatever its peer declared. To replace a subscriber and miss
 * no value, declare the new one first and undeclare the old one after it. The
 * entity's matching status is the same under each. A node's statement may state
 * it, over its endpoint's, and a group's; a group is sent every write under
 * each, as no member of it speaks for the others. z_open refuses one stated in
 * a session that routes for other nodes (ZEXT_ERR_CONFIG_INVALID_VALUE), whose
 * routing tables decide where its writes go.
 *
 * max_links says how many links taken on this endpoint
 * the session holds at once, 1 to 65535; a peer past them is refused in place
 * of the answer to its first message, or at the end of its handshake where
 * another took the last place meanwhile, and never was a peer of the session.
 * 0 for the session's limit alone, which holds beside
 * every max_links. A link counts from the end of its handshake until it is
 * gone, so a peer that ends none keeps no other out. An endpoint of several
 * addresses counts each address by itself. */
typedef struct zext_link_settings_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t initial_sn;
  uint32_t lease_ms;        /* 0: the session's */
  uint32_t join_interval_ms; /* 0: the group's; a group's alone */
  uint32_t handshake_ms;    /* 0: the session's; a link's alone */
  uint32_t init_phase_ms;   /* 0: handshake_ms's alone; a link's alone */
  uint32_t open_phase_ms;   /* 0: handshake_ms's alone; a link's alone */
  uint32_t first_open_ms;   /* with first_open_stated; 0: no wait */
  uint32_t send_ms;         /* 0: the session's */
  uint32_t retry_ms;        /* 0: the session's pace */
  uint32_t retry_max_ms;    /* 0: every wait is retry_ms */
  uint32_t keep_alive;      /* 0: the session's; a link's alone */
  uint32_t group_keep_alive; /* 0: the group's; a group's alone */
  uint16_t max_members;     /* 0: the group's; a group's alone */
  uint16_t max_links;       /* 0: the session's; a listener's alone */
  uint16_t batch_size;      /* 0: the session's */
  zext_sn_resolution_t sn_resolution;
  zext_link_carrier_t carrier;
  zext_link_crossing_t crossing; /* ZEXT_LINK_CROSSING_SESSION: the session's;
                                    a link's alone */
  zext_link_write_filter_t write_filter; /* ZEXT_LINK_WRITE_FILTER_* */
  bool initial_sn_stated;   /* true: initial_sn is the link's first number */
  bool first_open_stated;   /* true: first_open_ms is the endpoint's */
} zext_link_settings_t;

/* Fill in the default statement, no further than its struct_size: the
 * session's width, the config's carrier, the derived origin.
 * Requires: link-settings. Stable. */
#if defined(ZEXT_FEATURE_LINK_SETTINGS) && ZEXT_FEATURE_LINK_SETTINGS == 1
ZEXT_API void ZEXT_CALL
zext_link_settings_default(zext_link_settings_t *settings);

/* State what the link to locator is opened with: settings replaces whatever
 * was stated for the endpoint before, whole, every member judged first; no
 * member of an earlier statement survives.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL config, locator or settings; Z_EINVAL for a
 * struct_size under the struct; ZEXT_ERR_UNSUPPORTED for a reserved byte set,
 * for a longer one with a byte set past this library's, for
 * ZEXT_LINK_CARRIER_PROGRAM in a build
 * without the app-transport capability, for a member named above in one
 * without link-times, for a write_filter in one without link-write-filter and
 * for a max_links in one without link-capacity; Z_EINVAL for a locator that is
 * empty or not UTF-8, a width, carrier, crossing or write_filter code no
 * constant names, an
 * initial_sn_stated or first_open_stated byte other than false or true, a
 * first_open_ms without it, a retry_max_ms with no
 * retry_ms, and an origin past the ring of the width the
 * same statement states; ZEXT_ERR_POLICY_OFF for a width the build's
 * sn-resolution domain leaves out, and a crossing its crossing-links domain
 * leaves out;
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap has no room for a new endpoint.
 * A refused call leaves the config as it was, the earlier statement included.
 *
 * z_open then refuses, before anything is bound or dialled, with
 * ZEXT_ERR_CONFIG_INVALID_VALUE a statement whose endpoint the config neither
 * dials nor listens on, an origin past the ring of the session's width (a
 * group's: its own) when the statement leaves the width to it, a batch past
 * the session's (a group's: its own), a member cap past the group's, a
 * keep_alive, handshake_ms, init_phase_ms, open_phase_ms, first_open_ms or
 * crossing stated for a group or a join_interval_ms, max_members or
 * group_keep_alive for a link, a keep_alive or a group_keep_alive of 1 or 2 where
 * the session's keep-alive-pace is tick, which leaves a line that lives silent
 * for its whole lease, a max_links past what the session holds or stated for
 * an endpoint the config does not listen on (a path's holds for each endpoint
 * the path bundles), and the program's transport stated for a link of
 * a config handed none; a link a statement moves to the system's sockets or to
 * the program's transport is judged as the same locator over that stack is.
 * A session whose links ride both stacks is opened over both, each link on
 * the stack it states.
 * Requires: link-settings. Stable. */
ZEXT_API z_result_t ZEXT_CALL
zext_config_set_link_settings(z_loaned_config_t *config, const char *locator,
                              const zext_link_settings_t *settings);

/* Since revision @abi-revision(node-link-settings): state what every link to
 * the node zid reads once it names that node, in place of whatever was stated
 * for the node before, whole. A link dialled for the node (the node a lookup
 * found at the endpoint) reads it before its handshake, inside its endpoint's
 * statement, its width and batch no wider than the endpoint's. A link taken
 * on a listener answers the node its InitSyn names by it, over its listener's
 * statement: the node's width and batch bound what its InitAck answers, and
 * its lease_ms, keep_alive, initial_sn, crossing and send_ms are read in
 * place of the listener's; the taken link's handshake keeps its listener's
 * handshake_ms, init_phase_ms and open_phase_ms, the node being named after it
 * began. A node's statement names no carrier and no first_open_ms, both read
 * before the node is known, no max_links, which is a listener's, and no
 * join_interval_ms, max_members or group_keep_alive.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL config, zid or settings; Z_EINVAL for a zid
 * of zeros, a carrier, first_open_ms, max_links, join_interval_ms,
 * max_members or group_keep_alive stated, and every refusal
 * zext_config_set_link_settings
 * answers for the statement itself; ZEXT_ERR_POLICY_OFF as it answers;
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap has no room for a new node. A refused call leaves the config as it
 * was, the earlier statement of the node included. z_open then refuses with
 * ZEXT_ERR_CONFIG_INVALID_VALUE a batch past the session's and an origin past
 * the ring of the session's width when the statement leaves the width to it.
 * Requires: link-settings. Stable. */
ZEXT_API z_result_t ZEXT_CALL
zext_config_set_node_settings(z_loaned_config_t *config, const z_id_t *zid,
                              const zext_link_settings_t *settings);
#endif

/* What a path's dispatch lane does with a sample it has no room for: the
 * dispatch_overload member of zext_path_tasks_t, below. */
typedef uint8_t zext_dispatch_overload_t;
#define ZEXT_DISPATCH_OVERLOAD_BLOCK ((zext_dispatch_overload_t)0)
#define ZEXT_DISPATCH_OVERLOAD_REJECT ((zext_dispatch_overload_t)1)
#define ZEXT_DISPATCH_OVERLOAD_KEEP_LATEST ((zext_dispatch_overload_t)2)

/* Since revision @abi-revision(link-paths): the tasks a path asks to run apart
 * from the session's read. Sized as zext_link_settings_t is, and zero is every
 * member's default: no task of the path's own. receive: the path's links are
 * read by a task named as the path is and by no other reader of the session;
 * lease_apart: their keep-alives are sent by a task <path>/lease apart from
 * whatever reads them, their peers' leases judged by the read; dispatch_bytes: what they deliver
 * is copied into a lane of this many bytes for a task <path>/dispatch that
 * runs the callbacks in order, the path's links not read once the bytes
 * waiting reach it and nothing lost, a sample larger than the lane handed
 * alone; it asks receive too; 0 runs them where the links are read.
 *
 * The lane is bounded by events and callbacks too, and a full lane answers as
 * the path states.
 * dispatch_events: the most samples waiting at once, at most the build's
 * DELIVERY_LANE_EVENTS; dispatch_callbacks: the most callbacks they owe at
 * once, one a sample; 0 is the session's delivery-lane limit for either.
 * A sample is charged one callback however many subscribers it reaches,
 * since they are found when the dispatch task hands it on, so
 * dispatch_callbacks binds only below dispatch_events.
 * dispatch_overload: ZEXT_DISPATCH_OVERLOAD_BLOCK holds a sample the lane
 * has no room for, the path's links not read until it went in, as above;
 * ZEXT_DISPATCH_OVERLOAD_REJECT refuses it and
 * ZEXT_DISPATCH_OVERLOAD_KEEP_LATEST takes the newest samples queued behind
 * the lane's head out for it, each lost sample counted (dispatch_dropped of
 * zext_link_facts_t and zext_session_counts_t), and the path's links are
 * read on whatever the lane holds. */
typedef struct zext_path_tasks_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t dispatch_bytes;
  uint32_t dispatch_events;    /* 0: the session's */
  uint32_t dispatch_callbacks; /* 0: the session's */
  zext_dispatch_overload_t dispatch_overload; /* ZEXT_DISPATCH_OVERLOAD_* */
  bool receive;
  bool lease_apart;
  uint8_t reserved[5]; /* zero */
} zext_path_tasks_t;

#if defined(ZEXT_FEATURE_LINK_SETTINGS) && ZEXT_FEATURE_LINK_SETTINGS == 1
/* Since revision @abi-revision(link-paths): bundle the count endpoints
 * endpoints names under the path name, in place of the path stated under name
 * before, whole. The path's links read settings as the layer between the
 * session's statement and their endpoint's own (an endpoint's member wins over
 * the path's, the path's over the session's), and tasks names the tasks the
 * path runs. A NULL settings states nothing of the path's own; a NULL tasks
 * asks none. An endpoint belongs to one path at most.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL config or name, a NULL endpoints with a
 * count, or a NULL endpoint among them; Z_EINVAL for a name that is empty,
 * longer than 32 bytes, not UTF-8, holds a '/' or is "read" (the session's
 * own read task), a count of 0, an endpoint that is empty, not UTF-8, named
 * twice or bundled by another path, a struct_size under either struct, a
 * dispatch_bytes without receive, a dispatch_events,
 * dispatch_callbacks or dispatch_overload other than its default without
 * dispatch_bytes, a dispatch_overload no constant names, a dispatch_events
 * past the build's DELIVERY_LANE_EVENTS, and every refusal
 * zext_config_set_link_settings answers for settings; ZEXT_ERR_POLICY_OFF as
 * it answers; ZEXT_ERR_UNSUPPORTED for a reserved byte set, for a dispatch task
 * in a build without
 * link-dispatch, and a receive or a lease task in a build without link-tasks;
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap has no room for the path. A
 * refused call leaves the config as it was, the earlier path of the name
 * included. z_open then refuses with ZEXT_ERR_CONFIG_INVALID_VALUE a path
 * that bundles an endpoint the config neither dials nor listens on, and
 * judges each endpoint's statement, read inside its path's, as it judges one
 * stated alone; it refuses a receive task with ZEXT_ERR_UNSUPPORTED on a
 * host whose threads own no links and with ZEXT_ERR_CONFIG_INVALID_VALUE on
 * a session whose concurrent-reads policy is off or that the application
 * drives (zext_config_set_drive), and past 8 paths that ask a task with
 * ZEXT_ERR_CONFIG_INVALID_VALUE, as it refuses a dispatch task with its
 * receive task; it refuses a lease task on a session the application drives
 * with ZEXT_ERR_CONFIG_INVALID_VALUE, as no read task would start it; and it
 * refuses with ZEXT_ERR_SYSTEM_OUT_OF_MEMORY a dispatch task whose lane the
 * heap has no room for. Requires: link-settings.
 * Stable. */
ZEXT_API z_result_t ZEXT_CALL
zext_config_set_path(z_loaned_config_t *config, const char *name,
                     const char *const *endpoints, size_t count,
                     const zext_link_settings_t *settings,
                     const zext_path_tasks_t *tasks);
#endif

/* ================================================ several groups
 *
 * One session in several multicast groups. Each group is a row of the config
 * beside the group the listen key names: a call of zext_config_group, a row
 * of the zext/groups member of the config document (zext_config_apply_document;
 * each row an object of endpoint, the locator, and of id, loopback ("session",
 * "os-default", "on", "off"), members and batch_bytes, as zext_config_group's
 * arguments), or a group entry of the document's listen/endpoints list. A
 * session joins, in this order, the group the listen key names, the rows of
 * zext/groups (a zext_config_group row with one's id in its place), the other
 * group entries of listen/endpoints, then the other zext_config_group rows;
 * the k-th of them takes the link slot ZEXT_LINK_SLOT_GROUP(k). The rows change nothing of
 * what the keys open: a session
 * that dials or listens joins its rows beside those links, and does not
 * forward between its groups.
 *
 * A session that sends to a group from a port its endpoint names (#bind=, which
 * a build with multicast-locator-keys reads), or over a link of the program,
 * begins there with one Close and its first Join in one datagram, which ends
 * what the members hold of a session before it at the same address, so a node
 * that starts again there is heard at once. A zenoh node the Close does not
 * reach drops what the session sends until its frames outnumber those of the
 * session before. A member that reads the Close late may
 * hold it for the end of this session: it hears the session again within about as
 * long as the Close was late, up to 800 ms, by Joins said close together in the
 * first 1,550 ms, and its tokens are told gone and there again. A node whose
 * endpoint names no port needs neither and sends neither: it sends from a new
 * port each time it starts, at which no member holds a session before. Where the
 * host gives it the port of one by chance, a zenoh node drops its first frames
 * as if no Close had reached it. A build without multicast-locator-keys reads
 * none of #ttl=, #bind= and #dscp=: one that reads endpoints as zenoh-pico does
 * passes each over, its z_open names it in the log, and its sessions send from a
 * port of the host's.
 *
 * With the policy group-link-once on (config.h), a value a node says both on a
 * link and to a group is handed on once. A value that came while a callback of
 * the node's other way still ran may be heard once more, and the value heard
 * last is the one put last.
 *
 * With the policy group-key-form shared (config.h), the session names the keys
 * of its list (zext_config_set_key_ids) to a group by their numbers while every
 * member of it has shown that it holds the same list, and in full otherwise, so a
 * node without the list hears each key. A key outside the list always goes in
 * full. A member shows the list in its JOIN, or by naming a key by a number of the
 * list it did not declare, where the session heard all it said reliably before
 * that: from its first message on, or since it ended an answer to the session's
 * ask for the keys it numbers. A member whose first JOIN heard says that it sent
 * something before, whenever it came, or one something of was lost, is
 * named keys in full until then, as it may have declared the number unheard: no
 * value is lost by that, and each takes the bytes of its key. A group just joined
 * is named keys in full for two JOIN intervals and 5.5 seconds at the least. A
 * node whose JOIN says no list is held to have the same one from such a number on:
 * that its list is another, or a shorter one, cannot be told. A node that only
 * listens is stated by its zid in the config's document (zext/key-ids/holders,
 * zext_config_set_key_ids).
 *
 * The policy token-end-on-link-loss (config.h) says when the liveliness
 * subscribers of a session that lost its own link to a group are told that the
 * group's nodes went. at-lease-end, the default: of each node as that node's
 * lease is over, and of none that is heard again by then, once the session has
 * joined the group again. at-once, zenoh-pico's: of every node as the link
 * ends, and that it is there again as it is heard. That the link itself ended is
 * told as it ends under both, by the transport and link events of each node
 * that stood there, which a program that acts on the loss listens to. The
 * tokens of a unicast link go as it ends whatever the policy says.
 *
 * A liveliness token of a group's node whose end was lost on the way is told gone
 * once the node ends an answer without it, or with the node. A liveliness
 * subscriber declared with history before the node's next message or JOIN,
 * which shows the loss, is told that token as one that stands. A node that never
 * named a token in an answer, as one made to a fixed list of ids may not, is not
 * known to leave one out: such a token of it is told gone with the node alone.
 *
 * A session keeps the tokens the members of its group declare. A member whose
 * first JOIN heard says that it sent nothing yet is read as one that has said
 * nothing and holds no token: the session makes no ask of its own for those that
 * stand there, and hears each as the member declares it. A node that begins again
 * is such a member.
 *
 * What a member may have said unheard the session asks the group for, each session
 * for itself: the end of an answer to another's ask ends nothing of what this one
 * waits for.
 *
 * An ask for the tokens that stand declares its key under a number of the
 * session's that no list of keys holds, 65535 where that is free, names it by
 * that number and takes the number back, in one frame. So a member may see a key
 * declared and taken back that no program of the session declared.
 *
 * What a row states of its group. The struct is sized by the program,
 * struct_size first, and zero is every member's default: the session's
 * loopback, every member MAX_GROUP_MEMBERS admits, and the session's multicast
 * batch (PICO_MULTICAST_BATCH_BYTES). members is 1 to MAX_GROUP_MEMBERS: a
 * Join past it is turned away. It caps the group for good, and max_members of
 * the group's link settings holds fewer under it, never more. batch_bytes is
 * 64 to the session's multicast batch: the batch the group's Join advertises and its sends fill. */
typedef struct zext_group_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  uint16_t members;
  uint16_t batch_bytes;
  zext_group_loopback_t loopback;
  uint8_t reserved[3]; /* zero */
} zext_group_options_t;

/* Fill in the default options, no further than their struct_size: the
 * session's loopback, member cap and batch.
 * Requires: session-groups. Stable. */
#if defined(ZEXT_FEATURE_SESSION_GROUPS) && ZEXT_FEATURE_SESSION_GROUPS == 1
ZEXT_API void ZEXT_CALL zext_group_options_default(zext_group_options_t *options);

/* Join the group locator names, beside what the config's keys open: one row
 * of the config, named id (NULL for an unnamed row; 1 to 31 bytes of ASCII
 * letters, digits, '_' and '-', the first a letter), with what options states
 * of its group (NULL for nothing stated). A row whose id another row the
 * function added has replaces that row in place, its slot kept.
 *
 * In a library with link-settings a group's locator, here, in a document and
 * in the listen key, may state the buffers of its sockets in bytes:
 * "#so_rcvbuf=" holds what the group's members send while its reader comes
 * late, and "#so_sndbuf=" what this node sends. z_open refuses a receive size
 * under 400000 with ZEXT_ERR_CONFIG_INVALID_VALUE. A group that states none is
 * given the larger of 1310720 and four of the longest message the build
 * rejoins, and a stated size under that is told in the log. The system holds a
 * size to its own maximum, which the log tells: on Linux raise it with
 * sysctl -w net.core.rmem_max=1310720 (or the size the log names).
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL config or locator; Z_EINVAL for a
 * struct_size under the struct, text that is not UTF-8, a locator that names
 * no group or no interface to join it on ("udp/224.0.0.225:7447" without
 * "#iface=eth0"; "#iface=auto" may leave it to the library, config.h), one past MAX_GROUP_ENDPOINT_LEN, an id outside the
 * name rule, a loopback code no constant names, a member cap past
 * MAX_GROUP_MEMBERS and a batch of 1 to 63 bytes;
 * ZEXT_ERR_UNSUPPORTED for a reserved byte set and for a longer struct_size
 * with a byte set past this library's;
 * ZEXT_ERR_CONFIG_FAILED_INSERT when the config holds as many
 * rows as the build's MAX_SESSION_GROUPS and id replaces none, or the heap has
 * no room for the row. A refused call leaves
 * the config as it was.
 *
 * z_open then refuses, before anything is bound or dialled, with
 * ZEXT_ERR_CONFIG_INVALID_VALUE more groups, the listen key's among them, than
 * the session's MAX_SESSION_GROUPS admits (zext/limits states it, up to the
 * build's), a group joined twice, a batch past the session's multicast batch
 * and a receive buffer stated under 400000 for a group on the system's
 * sockets, the listen key's among them; with
 * ZEXT_ERR_GROUP_DESTINATION_UNKNOWN two groups on one port whose
 * datagrams the links cannot tell apart (errors.h states which are told
 * apart); with ZEXT_ERR_UNSUPPORTED a loopback stated
 * for a group that rides the program's transport, whose sockets are the
 * program's; and with ZEXT_ERR_TRANSPORT_OPEN_FAILED a "#iface=" no host may
 * have (config.h), the group's slot in zext_call_get_cause.
 * Requires: session-groups. Stable. */
ZEXT_API z_result_t ZEXT_CALL
zext_config_group(z_loaned_config_t *config, const char *id,
                  const char *locator, const zext_group_options_t *options);
#endif

/* ================================================ the node at the far end of a link
 *
 * The node at the far end of the link a message came over, as the link's
 * handshake named it, written to out. Not the message's source: a message
 * routed to this node names the node that sent it (z_sample_source_info, a
 * reply's replier), and its link's peer is the node that forwarded it. A
 * clone of the message keeps it. Z_OK; ZEXT_ERR_NOT_FOUND for a message of the
 * session's own, one the program made, one recovered from a cache, and one
 * whose link named no node (a multicast group's), out left as it was;
 * ZEXT_ERR_UNSUPPORTED from a library that names no link's peer;
 * ZEXT_ERR_NULL for a NULL message or out.
 * Requires: link-peer (a query's: Z_FEATURE_QUERYABLE too, a reply's:
 * Z_FEATURE_QUERY too). Stable. */
#if defined(ZEXT_FEATURE_LINK_PEER) && ZEXT_FEATURE_LINK_PEER == 1
ZEXT_API z_result_t ZEXT_CALL
zext_sample_get_link_peer(const z_loaned_sample_t *sample, z_id_t *out);
#if defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_query_get_link_peer(const z_loaned_query_t *query, z_id_t *out);
#endif
#if defined(Z_FEATURE_QUERY) && Z_FEATURE_QUERY == 1
ZEXT_API z_result_t ZEXT_CALL
zext_reply_get_link_peer(const z_loaned_reply_t *reply, z_id_t *out);
#endif
#endif

/* ================================================ the request a query came in
 *
 * The id of the REQUEST query came in, as its sender wrote it on the link the
 * query came over, written to out: the id every reply and the final go back
 * under, which zenoh-pico keeps to itself. Unique among the requests that
 * sender has open on that link and no further, so a program that keys on it
 * keys on the link too (zext_query_get_link_peer). A query kept past its
 * callback keeps it. Z_OK; ZEXT_ERR_NOT_FOUND for a query the session asked of
 * itself, which came in no REQUEST, out left as it was; ZEXT_ERR_NULL for a
 * NULL query or out. Since revision @abi-revision(query-request-id).
 * Requires: query-request-id, Z_FEATURE_QUERYABLE. Stable. */
#if defined(ZEXT_FEATURE_QUERY_REQUEST_ID) && ZEXT_FEATURE_QUERY_REQUEST_ID == 1
#if defined(Z_FEATURE_QUERYABLE) && Z_FEATURE_QUERYABLE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_query_get_request_id(const z_loaned_query_t *query, uint32_t *out);
#endif
#endif

/* ================================================ why a link went
 *
 * zenoh-pico's link event has no room for a cause, and pico's link events
 * listener is handed pico's event as it is. This library's listener
 * (zext_declare_link_events_listener) is handed a link event of its own,
 * zext_loaned_link_event_with_cause_t: pico's event, and why its link left
 * beside it, the cause the session was told (zext_link_cause_t), as the
 * program's transport stated it (zext_transport_closed) or as the library read
 * it from its socket's failure. A PUT, and a link whose session was told no
 * cause, carry ZEXT_LINK_CAUSE_UNSTATED.
 *
 * The event is a handle with zenoh-pico's owned, loaned and moved forms. A
 * listener's closure is lent the event for the call; zext_link_event_get_event
 * reads pico's event of it and zext_link_event_get_cause its cause. A program
 * that keeps an event past the call clones it into an owned event, which it
 * ends with zext_link_event_with_cause_drop. The loaned form is the library's
 * own and is reached only through a pointer. The listener's options, places
 * (MAX_LINK_EVENTS_LISTENERS), order of events and undeclaration
 * (z_undeclare_link_events_listener) are pico's link listener's.
 *
 * In a session that routes, a link's end is told once all that came before it
 * was handed to the session's callbacks, so a callback of that session must
 * not wait for the end of another link: that end waits for the callback. */
typedef struct zext_loaned_link_event_with_cause_t
    zext_loaned_link_event_with_cause_t;
typedef struct zext_owned_link_event_with_cause_t {
  void *_handle;
} zext_owned_link_event_with_cause_t;
typedef struct zext_moved_link_event_with_cause_t {
  zext_owned_link_event_with_cause_t _this;
} zext_moved_link_event_with_cause_t;

/* Declare the listener above on session, its handle in listener, undeclared
 * with z_undeclare_link_events_listener; options as
 * z_declare_link_events_listener's, NULL for none. The closure and the
 * options' transport are the library's on every path. Z_OK; ZEXT_ERR_NULL for
 * a NULL listener or callback; Z_EINVAL for an options transport that holds
 * nothing; ZEXT_ERR_SESSION_CLOSED for a NULL or closed
 * session; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when every place is held; each
 * leaves listener null and drops the closure, its drop run once.
 * Requires: link-event-cause, Z_FEATURE_CONNECTIVITY. Stable. */
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(ZEXT_FEATURE_LINK_EVENT_CAUSE) && ZEXT_FEATURE_LINK_EVENT_CAUSE == 1
ZEXT_API z_result_t ZEXT_CALL zext_declare_link_events_listener(
    const z_loaned_session_t *session, z_owned_link_events_listener_t *listener,
    zext_moved_closure_link_event_with_cause_t *callback,
    z_link_events_listener_options_t *options);

/* Why the link of event left, written to out no further than its
 * struct_size. Z_OK; ZEXT_ERR_NULL for a NULL event or out; Z_EINVAL for a
 * struct_size of out short of its base, nothing written. */
ZEXT_API z_result_t ZEXT_CALL
zext_link_event_get_cause(const zext_loaned_link_event_with_cause_t *event,
                          zext_link_cause_t *out);

/* pico's event of event, read with pico's functions (z_link_event_kind,
 * z_link_event_link), valid as long as event is; NULL for a NULL event. */
ZEXT_API const z_loaned_link_event_t *ZEXT_CALL
zext_link_event_get_event(const zext_loaned_link_event_with_cause_t *event);

/* src copied into dst, an event the program owns: pico's event cloned as
 * z_link_event_clone clones it and the cause with it. Z_OK;
 * ZEXT_ERR_NULL for a NULL dst or src, dst then null if it is not NULL;
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap has no room for the copy, dst
 * null. What dst held before is not released. */
ZEXT_API z_result_t ZEXT_CALL zext_link_event_with_cause_clone(
    zext_owned_link_event_with_cause_t *dst,
    const zext_loaned_link_event_with_cause_t *src);

/* The forms of the handle. The drop releases what an owned event holds and
 * leaves it null; NULL, and a null event, are left alone. Not for the event a
 * closure is lent, which the library releases. */
ZEXT_API const zext_loaned_link_event_with_cause_t *ZEXT_CALL
zext_link_event_with_cause_loan(const zext_owned_link_event_with_cause_t *this_);
ZEXT_API zext_moved_link_event_with_cause_t *ZEXT_CALL
zext_link_event_with_cause_move(zext_owned_link_event_with_cause_t *this_);
ZEXT_API void ZEXT_CALL
zext_link_event_with_cause_drop(zext_moved_link_event_with_cause_t *this_);
ZEXT_API void ZEXT_CALL zext_internal_link_event_with_cause_null(
    zext_owned_link_event_with_cause_t *this_);
ZEXT_API bool ZEXT_CALL zext_internal_link_event_with_cause_check(
    const zext_owned_link_event_with_cause_t *this_);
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
 * program, struct_size first.
 *
 * zenoh-pico's z_info_routers_zid and z_info_peers_zid read the nodes one at a
 * time, with nothing of the session held while the callback runs. A node that a
 * link reaches and a group holds, or that several groups hold, is named once; one
 * whose link ends while the call runs may be named again, by a group that holds
 * it or by a link it opened since. */

/* Sized by the program, struct_size first; the base is the whole struct.
 * messages_lost_this_life counts the network messages sent for the link that
 * the session did not put on the wire in the link's current life, for any
 * cause on its own side and whatever the calls that sent them answered: every
 * message of a frame the link did not write or of a batch given up, one
 * dropped for want of room or for another send that waits for that room first,
 * one sent in fragments once, and each piece of a message put in pieces, a
 * network message of its own. A put that may be dropped and that another link
 * took answers as sent, and so does one of a peer that no link took, where a link
 * was there for it and its peer-drop-told policy is off (ZEXT_SEND_DROPPED,
 * zext/report.h): this count, and the write's own report, tell of a link
 * that did not take it. A put,
 * a delete or a get that may not be dropped, refused its caller for want of
 * room, is counted on each link that had none where another link or a group took
 * it, and on none where neither did: it is its caller's still. A reply refused
 * for want of room is counted as its answer ends, or its
 * link does first, and not at all where the program made it again, the same in
 * all it states, and it went; one past those of a query the library knows at once
 * (zext_link_settings_t) is counted as it is refused. Two replies of a query
 * that state the same, byte for byte, are one here: where one was refused and
 * the other went, none is counted, and the answer is told whole, as it holds
 * all that was said. A datagram the host has no room to take now (ENOBUFS, or a
 * full send buffer) is not lost for that on a host, on Zephyr or in a library
 * with groups: the call that sends it offers it again, for as long as its
 * message may wait for room, and what it carries is sent and counted nowhere, or
 * given up when that wait ends and counted once, as above. A group's link under
 * the policy multicast-send-hold, and a datagram link over the program's
 * transport (zext/transport.h), keep it past the call and offer it before what
 * is sent after it. Without any of these it is counted as it is refused. A link
 * that comes back is a new link and starts at 0, and
 * messages_lost_every_life goes on across the links one dial brought up; a
 * group's member reports its group's link. */
typedef struct zext_link_facts_t {
  size_t struct_size;
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t frames_lost_this_life; /* frames of messages, or of parts of one,
                                     handed to the link that it did not
                                     write; ZEXT_COUNT_UNREAD for a group's
                                     member, whose frames the group's link
                                     sends */
  uint64_t messages_lost_this_life; /* see above; ZEXT_COUNT_UNREAD for a count
                                       the session does not keep */
  uint64_t dispatch_dropped; /* the samples the link's path received and its
                                dispatch lane let go of since the open: refused,
                                taken out for a newer one or left waiting at the
                                close, every link of the path reporting its
                                path's lane; 0 for a link whose path runs no
                                dispatch task, which lets go of none */
  uint64_t messages_lost_every_life; /* messages_lost_this_life of this link and
                                        of each link before it that the same dial
                                        of the session brought up, summed,
                                        saturating: a link dialled again goes on
                                        from the count the one before it ended
                                        at, an accepted link counts its own life
                                        alone; ZEXT_COUNT_UNREAD for a count the
                                        session does not keep, a group's
                                        member's among them */
  zext_link_role_t role;    /* ZEXT_LINK_ROLE_* */
  bool declarations_synced; /* true once both ends told each other */
  uint8_t reserved[6];      /* zero */
} zext_link_facts_t;

/* The links that stand now, and what they lost in their current lives. Sized by
 * the program, struct_size first; the base is the whole struct. What went, and
 * what was lost or let go of since the session opened, is
 * zext_session_get_counts's. */
typedef struct zext_session_links_t {
  size_t struct_size;
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  size_t dialled;         /* unicast links up that the session dialled */
  size_t accepted;        /* unicast links up that it accepted */
  size_t dialled_synced;  /* of dialled, those whose declarations are synced */
  size_t accepted_synced; /* of accepted, those whose declarations are synced */
  uint64_t frames_lost_this_life; /* summed over the counted links,
                                     saturating */
  uint64_t messages_lost_this_life; /* summed over the counted links and the
                                       links of the groups joined, each group
                                       once, saturating */
  uint64_t framed_data_lost_this_life; /* the data messages (a put, a delete, a
                                          query, a reply, the end of a query's
                                          replies) those links and groups lost
                                          in their current lives after a frame
                                          had taken them, summed likewise: of a
                                          batch that did not reach the wire
                                          each, of a chain of fragments one
                                          once a fragment was lost or the chain
                                          was cut with some of it gone; a
                                          message dropped for want of room
                                          before a frame took any of it, and a
                                          declaration, are none;
                                          ZEXT_COUNT_UNREAD in a library built
                                          without link-loss-detail */
} zext_session_links_t;

#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1 && \
    defined(ZEXT_FEATURE_LINK_FACTS) && ZEXT_FEATURE_LINK_FACTS == 1
/* What session says of link, a link z_info_links or a link event handed the
 * program (or a clone of one), found among the session's links by its peer
 * and its two ends, written to out no further than its struct_size. Z_OK;
 * ZEXT_ERR_NULL for a NULL session, link or out; Z_EINVAL for a struct_size short
 * of the base; ZEXT_ERR_SESSION_CLOSED for a closed session;
 * ZEXT_ERR_LINK_UNKNOWN when no link of the session is link (it went since,
 * or its ends were taken out of the value); ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when
 * the heap has no room to write a link's ends to compare them, as z_info_links
 * answers a link it has no room for. out is written only with Z_OK.
 * Requires: link-facts, Z_FEATURE_CONNECTIVITY. Stable. */
ZEXT_API z_result_t ZEXT_CALL
zext_link_get_facts(const z_loaned_session_t *session,
                    const z_loaned_link_t *link, zext_link_facts_t *out);

/* The session's unicast links that are up, counted by the end that opened
 * each and by whether its declarations are synced, with no callback; a
 * group's members are counted in none. The links counted are those up at one
 * moment; a session that routes counts them one peer at a time, so a link
 * that comes up or goes down meanwhile may be left out or counted. Written to
 * out no further than its struct_size. Z_OK; ZEXT_ERR_NULL for a NULL session or out;
 * Z_EINVAL for a struct_size short of the base; ZEXT_ERR_SESSION_CLOSED for a
 * closed session. out is written only with Z_OK.
 * Requires: link-facts, Z_FEATURE_CONNECTIVITY. Stable. */
ZEXT_API z_result_t ZEXT_CALL
zext_session_get_links(const z_loaned_session_t *session,
                       zext_session_links_t *out);
#endif

/* ================================================ what a session counted since it opened
 *
 * What a session counted since it opened, over every link it held and every
 * join of a group, those up and those gone: no link's life resets a count, it
 * never falls, and it saturates. The one place that says what the session
 * lost, each cause apart. Read with no callback; nothing is sent and nothing
 * waits.
 *
 * THE NAMES. lost: not sent. dropped: received and let go of, or, of a history,
 * kept and let go of. missed: never arrived. refused: turned away. A put, a delete, a query, a reply, a
 * liveliness token and another declaration are one message each.
 *
 * NOT KEPT. A count the library does not keep reads ZEXT_COUNT_UNREAD, never 0:
 * 0 says that there was none.
 *
 * WHAT ADDS UP. messages_dropped, dispatch_dropped and unread_key_dropped hold
 * nothing in common: their sum is all the session received and let go of.
 *
 * WITH THE LINKS THAT STAND. zext_session_get_links and this are two reads, so
 * a link may go between them. Read the counts, the links, and the counts again:
 * where links_lost is the same in both counts, the links read are those of it.
 *
 * Sized by the program, struct_size first: 136 bytes on every target. The base
 * is its first 128, the whole struct before revision
 * @abi-revision(session-counts-tell-unacknowledged). */
typedef struct zext_session_counts_t {
  size_t struct_size;
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  /* What the links carried, under upstream's names. Each costs every message a
     step, so a library keeps the four only where it is built with the
     transport's counters, and the delivered one is not: all four read
     ZEXT_COUNT_UNREAD there. */
  uint64_t tx_bytes;  /* bytes written on the links, as on the wire */
  uint64_t rx_bytes;  /* bytes read off the links, as on the wire */
  uint64_t tx_n_msgs; /* network messages sent */
  uint64_t rx_n_msgs; /* network messages received */

  /* The links that went. */
  uint64_t links_lost; /* the unicast links that came up and went, each
                          departure counted, listener or none: a link that comes
                          back and goes again counts again */
  uint64_t declared_links_lost; /* of links_lost, the links whose peer the
                                   session had begun to tell its declarations
                                   before they went: its first send of them was
                                   made ready, or it had none to send and its
                                   telling ended; a link that went as its
                                   handshake ended is none; ZEXT_COUNT_UNREAD in
                                   a library built without link-loss-detail */

  /* Not sent. */
  uint64_t messages_lost; /* the messages handed to a link or a group's link
                             that were not put on the wire, for any cause on the
                             session's side: messages_lost_this_life of every
                             link and every group's join since the session
                             opened, those that ended among them, each message
                             once. A link that came back is counted in both its
                             lives, and a link's losses are in it when the
                             program is told the link ended. A member that
                             leaves a group moves nothing: what the group's link
                             lost is the group's join's, whoever was there. A
                             message that may be dropped and was, another thread
                             having held the session for the whole of its wait,
                             is in this sum and in no link's: once where no link
                             was chosen for it yet, and once where the program's
                             own subscribers were not asked for it, whether or
                             not one wanted it */
  uint64_t frames_lost;   /* the frames a link did not write, every link; they
                             carried messages of messages_lost, or parts of
                             them */

  /* Not received. */
  uint64_t messages_dropped; /* the messages the session received, whole or in
                                part, and let go of, each once, whatever let go
                                of it, but for the two counts after this one:
                                - sent in fragments, with no buffer left to
                                  rejoin it in, or past the longest the session
                                  rejoins;
                                - on a key, or with parameters or an attachment,
                                  longer than the session reads, or a query with
                                  a value in shared memory the library does not
                                  map (a put with one ends its link, unless the
                                  library reads shared memory; then it is
                                  counted too);
                                - a declaration, or the key of a number, past
                                  the rows the session keeps of its peers, or a
                                  token of a group member away past its lease,
                                  its row taken by another: it is not told alive
                                  again if the member comes back;
                                - a query past those kept unanswered, whose
                                  asker is answered with an error;
                                - a reply its get no longer waits for, as one
                                  that comes after the get's timeout or its end,
                                  or one with no room to wait for the get's
                                  callback;
                                - a reply on a key its get does not ask for, or
                                  on a text that is no key expression, to a get
                                  that takes the replies on its own key alone;
                                - a kind the protocol assigns and the library
                                  does not read, with what
                                  followed it in its frame, one for all of it;
                                - a put or a delete on a text that is no key
                                  expression, as "a//b": no subscriber meets it;
                                - one that does not decode, or whose id the
                                  protocol assigns to no message (0x08 to 0x18),
                                  of a group's member
                                  or sent in fragments, with what followed it,
                                  one for all of it (in a link's frame what came
                                  before it is handed on, and it ends
                                  the link and is not counted).
                                NOT counted: what the program's own settings
                                leave out (a reply a get's consolidation leaves
                                out, what an access rule or a filter refuses); a
                                value no subscriber is declared for;
                                a message that came twice; an Interest past the
                                rows, which is answered; the end of replies no
                                get waits for; a message in fragments its link
                                or its sender cut short; what a session that
                                routes hands its router */
  uint64_t dispatch_dropped; /* the samples received that the dispatch lanes of
                                the session's paths let go of: refused, taken
                                out for a newer one, or left waiting at the
                                close; 0 where the session runs no dispatch
                                task, which lets go of none */
  uint64_t unread_key_dropped; /* the messages received and let go of because
                                  the session could not read the number that
                                  names their key: one of a group's member that
                                  says another list of keys (group-key-form), or
                                  a number its sender is not known to have
                                  declared and the session's list does not hold,
                                  as after a declaration the link lost. NOT
                                  counted: an Interest, a reply its get no longer
                                  waits for (messages_dropped), and what a
                                  session that routes hands its router */
  uint64_t frames_missed; /* the frames of the session's peers and of its
                             groups' members that did not arrive before a later
                             one did, read off the gap in their numbers: by the
                             next frame, by a group member's JOIN, one met again
                             past its lease in the same life too, or, on a
                             datagram link, by the keep-alive of a peer that
                             says its last number again in it. One that comes
                             behind that is not read, and is counted here alone.
                             Those a member sent after its lease ran out here are
                             counted as its next JOIN comes, but for the ones
                             that did arrive (frames_refused). A frame carries
                             one message or more; a message sent in fragments
                             takes a frame for each, so it counts as many as its
                             fragments that did not arrive. What the receive
                             buffer of this node's socket had no room for is
                             counted here (so_rcvbuf), and nowhere at the node
                             that sent it, whose put went out whole. NOT counted:
                             the last frames of a peer that says nothing after
                             them; a
                             number its sender says it left out; and, of a member
                             whose lease ran out, those of one whose place in the
                             table another node took since, or whose numbers are
                             more than 65,536 further on, which nothing tells
                             from those of one that began again */
  uint64_t frames_refused; /* the frames, and the fragments, received of a
                              group's nodes while they are no members of it, whose
                              samples, queries and replies are not read: before
                              the first JOIN of the node is heard, as where this
                              session joined later or that JOIN was lost; while
                              the session's table of members has no room for the
                              node; and from when the session let go of it, its
                              lease run out or its Close heard, until its next
                              JOIN. What such a frame declares may be kept, and
                              is read then as the JOIN comes */

  /* Of a history: what the caches of the session's advanced publishers, those
     undeclared since too, no longer have or never had for a subscriber that asks
     later. The samples themselves were sent as any other; none is a message
     received. Neither moves where the caches' memory has room, and both are 0 in
     a library without advanced publishers. */
  uint64_t history_dropped;  /* the samples a cache kept and let go of for want
                                of room, below its max_samples. NOT counted:
                                those let go of at max_samples, and with their
                                publisher */
  uint64_t history_not_kept; /* the samples sent that no cache had room to keep
                                at all. NOT counted: a put refused, as one of a
                                cache that refuses new samples */

  /* Sent, and not known to have arrived. */
  uint64_t bytes_unacknowledged; /* the bytes the stream of a unicast link took
                                    and the host of its peer had not
                                    acknowledged when the link ended, over the
                                    links that went: possibly lost. Whether they
                                    arrived is not known, so the messages in
                                    them are not in messages_lost. The framing
                                    and the KeepAlives are among them, so a link
                                    whose peer's host went away leaves a few
                                    bytes where no message was under way. It may
                                    move after links_lost did, as the link is
                                    let go of. NOT counted: what the host did
                                    acknowledge and the peer's program did not
                                    read, which only an answer of that program
                                    tells; and a link over datagrams.
                                    ZEXT_COUNT_UNREAD once a link ended over a
                                    system that counts none of it. Since
                                    revision
                                    @abi-revision(session-counts-tell-unacknowledged) */
} zext_session_counts_t;

#if defined(ZEXT_FEATURE_SESSION_COUNTS) && ZEXT_FEATURE_SESSION_COUNTS == 1
/* What session counted since it opened, written to out no further than its
 * struct_size. Z_OK; ZEXT_ERR_NULL for a NULL session or out; Z_EINVAL for a
 * struct_size short of the base; ZEXT_ERR_SESSION_CLOSED for a closed
 * session. out is written only with Z_OK.
 * Since revision @abi-revision(session-counts-in-one-place).
 * Requires: session-counts. Stable. */
ZEXT_API z_result_t ZEXT_CALL
zext_session_get_counts(const z_loaned_session_t *session,
                        zext_session_counts_t *out);
#endif

/* ================================================ why a call failed
 *
 * A code says what a call came to; several causes share one, as zenoh-pico's
 * do. The library keeps, for each thread, why the last call that failed on it
 * failed.
 *
 * WHOSE. The thread's that made the call, whichever session it named or none.
 * Another thread's calls neither change it nor read it.
 *
 * WHEN IT CHANGES. Each function of this library that answers a negative
 * z_result_t writes it, zext_call_get_cause excepted; nothing else does. A
 * call that succeeds leaves it as it was, so read it after a negative code
 * and before the next call. serial counts the thread's failures: one that did
 * not move says that no call failed in between.
 *
 * INSIDE A CALLBACK. A callback starts with none, and its own calls' failures
 * are read inside it. Once it returns, the thread has again what it had
 * before the call that ran the callback. So it is the same whether a thread
 * of the library or a step of the program's runs the callback.
 *
 * WHAT IS NOT HERE. A link that ends with no call of the program's: its cause
 * is the link's own (zext_link_event_get_cause), from the same table. A write
 * that answered Z_OK though a link did not take it: link_report of its
 * options names each link (zext/publication.h). */
typedef struct zext_call_cause_t {
  size_t struct_size; /* set by the program */
  uint32_t serial;     /* how many calls failed on this thread, wrapping */
  int32_t native;      /* the system's own number for it; 0 for none. An
                          unsigned one (a Windows error) is kept bit for bit */
  uint32_t links_failed; /* the links and groups this call failed on: they
                            did not take the write; 0 for a call that counts
                            none. zext_session_counts_t's links_lost is
                            another count, of links that ended */
  z_result_t result;   /* the code the call answered; 0: no call failed */
  zext_cause_kind_t kind; /* ZEXT_LINK_CAUSE_* or ZEXT_CAUSE_*;
                             ZEXT_LINK_CAUSE_UNSTATED where the code says all
                             there is */
  uint8_t slot;        /* the first link that failed, as zext_link_set_t
                          numbers it; ZEXT_LINK_SLOT_NONE for none */
  uint8_t reserved;    /* zero */
} zext_call_cause_t;

/* Why the last call that failed on this thread failed, written to out no
 * further than its struct_size. Z_OK, also where none has failed, which reads
 * result 0; ZEXT_ERR_NULL for a NULL out; Z_EINVAL for a struct_size short of
 * the base, nothing written. Since revision @abi-revision(call-cause).
 * Requires: call-cause. Stable. */
#if defined(ZEXT_FEATURE_CALL_CAUSE) && ZEXT_FEATURE_CALL_CAUSE == 1
ZEXT_API z_result_t ZEXT_CALL zext_call_get_cause(zext_call_cause_t *out);
#endif

/* ================================================ what came of an endpoint
 *
 * What came of one endpoint of the session: a row it dials, listens on or
 * joins, named by the slot its links are numbered by (zext_link_set_t):
 * ZEXT_LINK_SLOT_DIAL(r), ZEXT_LINK_SLOT_LISTENER(n) or
 * ZEXT_LINK_SLOT_GROUP(k), by the row's place in the config; of the addresses
 * inserted one by one with zp_config_insert and Z_CONFIG_CONNECT_KEY the one
 * inserted last is in row 0. A host name of several addresses is one endpoint:
 * its try came to no link where none of them did, for the cause of the address
 * tried last. Sized by the program. */
typedef struct zext_endpoint_facts_t {
  size_t struct_size; /* set by the program */
  uint32_t tries;  /* how often the session tried it since it opened,
                      saturating */
  uint32_t failed; /* how many tries in a row came to no link, the last one
                      among them; 0 while it is up */
  int32_t native;  /* the number kind goes with, as zext_link_cause_t's */
  zext_cause_kind_t kind; /* why the last try that came to no link did not;
                             ZEXT_LINK_CAUSE_UNSTATED where none has */
  bool up;             /* a link to it is up, or the port or group stands */
  uint8_t reserved[2]; /* zero */
} zext_endpoint_facts_t;

/* What came of the endpoint slot names, written to out no further than its
 * struct_size: read as it stands, nothing is sent and nothing waits. It
 * answers from the open on, before any link is up, and from inside a callback.
 * kind stays once the endpoint comes up, so a program reads up first. A link
 * that was up and went is told by its own event and counts as no failed try.
 * Z_OK; ZEXT_ERR_NULL for a NULL session or out; Z_EINVAL for a struct_size
 * short of the base; ZEXT_ERR_NOT_FOUND for a slot the session has no
 * endpoint in, or one past the endpoints of its kind the library keeps this of
 * (MAX_STATIC_CONNECT, MAX_ADMIN_LOCATORS, MAX_SESSION_GROUPS); ZEXT_ERR_SESSION_CLOSED for a session the program closed. A
 * session that closed by itself, as a client does whose endpoints came to no
 * link, answers until the program closes it. out is written only with Z_OK.
 * Since revision @abi-revision(call-cause).
 * Requires: call-cause. Stable. */
#if defined(ZEXT_FEATURE_CALL_CAUSE) && ZEXT_FEATURE_CALL_CAUSE == 1
ZEXT_API z_result_t ZEXT_CALL
zext_session_get_endpoint(const z_loaned_session_t *session, uint8_t slot,
                          zext_endpoint_facts_t *out);
#endif

/* ================================================ pointer types of the functions */

typedef z_result_t (ZEXT_CALL *zext_pfn_link_set_from_slots_t)(
    zext_link_set_t *out, const uint8_t *slots, size_t count);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_get_matching_links_t)(
    const z_loaned_publisher_t *publisher, zext_matching_links_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_querier_get_matching_links_t)(
    const z_loaned_querier_t *querier, zext_matching_links_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_publisher_get_link_set_t)(
    const z_loaned_publisher_t *publisher, zext_entity_links_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_subscriber_get_link_set_t)(
    const z_loaned_subscriber_t *subscriber, zext_entity_links_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_queryable_get_link_set_t)(
    const z_loaned_queryable_t *queryable, zext_entity_links_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_querier_get_link_set_t)(
    const z_loaned_querier_t *querier, zext_entity_links_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_liveliness_token_get_link_set_t)(
    const z_loaned_liveliness_token_t *token, zext_entity_links_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_keyexpr_get_link_set_t)(
    const z_loaned_keyexpr_t *keyexpr, zext_entity_links_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_link_sets_t)(
    z_loaned_config_t *config, const zext_link_set_t *sets, size_t count);
typedef void (ZEXT_CALL *zext_pfn_link_settings_default_t)(
    zext_link_settings_t *settings);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_link_settings_t)(
    z_loaned_config_t *config, const char *locator,
    const zext_link_settings_t *settings);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_node_settings_t)(
    z_loaned_config_t *config, const z_id_t *zid,
    const zext_link_settings_t *settings);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_path_t)(
    z_loaned_config_t *config, const char *name, const char *const *endpoints,
    size_t count, const zext_link_settings_t *settings,
    const zext_path_tasks_t *tasks);
typedef void (ZEXT_CALL *zext_pfn_group_options_default_t)(
    zext_group_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_group_t)(
    z_loaned_config_t *config, const char *id, const char *locator,
    const zext_group_options_t *options);
typedef z_result_t (ZEXT_CALL *zext_pfn_sample_get_link_peer_t)(
    const z_loaned_sample_t *sample, z_id_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_query_get_link_peer_t)(
    const z_loaned_query_t *query, z_id_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_reply_get_link_peer_t)(
    const z_loaned_reply_t *reply, z_id_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_link_event_get_cause_t)(
    const zext_loaned_link_event_with_cause_t *event, zext_link_cause_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_link_event_with_cause_clone_t)(
    zext_owned_link_event_with_cause_t *dst,
    const zext_loaned_link_event_with_cause_t *src);
typedef const zext_loaned_link_event_with_cause_t *(
    ZEXT_CALL *zext_pfn_link_event_with_cause_loan_t)(
    const zext_owned_link_event_with_cause_t *this_);
typedef zext_moved_link_event_with_cause_t *(
    ZEXT_CALL *zext_pfn_link_event_with_cause_move_t)(
    zext_owned_link_event_with_cause_t *this_);
typedef void (ZEXT_CALL *zext_pfn_link_event_with_cause_drop_t)(
    zext_moved_link_event_with_cause_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_link_event_with_cause_null_t)(
    zext_owned_link_event_with_cause_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_link_event_with_cause_check_t)(
    const zext_owned_link_event_with_cause_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_get_links_t)(
    const z_loaned_session_t *session, zext_session_links_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_get_counts_t)(
    const z_loaned_session_t *session, zext_session_counts_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_call_get_cause_t)(
    zext_call_cause_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_session_get_endpoint_t)(
    const z_loaned_session_t *session, uint8_t slot,
    zext_endpoint_facts_t *out);

/* The functions that name zenoh-pico's connectivity types. */
#if defined(Z_FEATURE_CONNECTIVITY) && Z_FEATURE_CONNECTIVITY == 1
typedef z_result_t (ZEXT_CALL *zext_pfn_declare_link_events_listener_t)(
    const z_loaned_session_t *session, z_owned_link_events_listener_t *listener,
    zext_moved_closure_link_event_with_cause_t *callback,
    z_link_events_listener_options_t *options);
typedef const z_loaned_link_event_t *(ZEXT_CALL *zext_pfn_link_event_get_event_t)(
    const zext_loaned_link_event_with_cause_t *event);
typedef z_result_t (ZEXT_CALL *zext_pfn_link_get_facts_t)(
    const z_loaned_session_t *session, const z_loaned_link_t *link,
    zext_link_facts_t *out);
#endif


#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_LINKS_H */

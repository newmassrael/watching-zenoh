/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/config.h -- what a config states beyond zenoh-pico's keys: what an open
 * would ask of the operating system, policies, profiles, documents and limits.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_CONFIG_H
#define INCLUDE_ZEXT_CONFIG_H

#include <stdint.h>

#include "api.h"
#include "errors.h"
#include "open_table.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* The config key (zp_config_insert) whose value states the limits of the
 * session the pico ABI's z_open opens from the config, in a build with the
 * config-limits capability. The zenoh-pico preset leaves it out: such a
 * library opens each table of every session at the bound below, what a
 * statement could have raised it to, and refuses the open of a config that
 * states the key with ZEXT_ERR_UNSUPPORTED, naming the key in its log, where
 * the insert records the value; a program that runs with either asks
 * ZEXT_FEATURE_CONFIG_LIMITS or that code. With the capability, a session
 * opens its tables at a few, the
 * counts zenoh-pico's parity examples declare, and takes no memory after its
 * open; a program that holds more names them here before it opens, e.g.
 * "MAX_SUBSCRIPTIONS=4,MAX_PUBLISHERS=2": NAME=count items separated by
 * commas, each NAME a session limit's id, a later item over an earlier one.
 * PICO_MULTICAST_BATCH_BYTES is no table: it is the batch size a session
 * states in a multicast group's Join, which every member of the group states
 * alike. A session states 2048, zenoh-pico's CMake default (the build's value
 * where that is less), so it joins a group of such programs; a zenohd's group
 * and one of zenoh-pico built by its make state 8192, and a session joins one
 * only where its config states "PICO_MULTICAST_BATCH_BYTES=8192" here, up to
 * the build's value.
 * The build's value of each limit is its bound. An item that is not
 * NAME=count, a name that is no session limit, a count the build's domain
 * leaves out and a count past the bound answer ZEXT_ERR_CONFIG_INVALID_VALUE,
 * at the insert and at the open, and the config keeps its earlier value. A
 * declaration past what the session opened with is refused as one that
 * finds no memory is. Where the library has process pools, NAME may also be
 * a held value of the process (HELD_SAMPLES, HELD_REPLIES, HELD_QUERIES,
 * HELD_ENCODINGS, HELD_HELLOS, HELD_PAYLOAD_BYTES): the process's first open
 * reserves those pools at the build's values, or finds the ones the program
 * reserved, and fixes them; an open that states more of one than they hold is
 * refused with ZEXT_ERR_SYSTEM_OUT_OF_MEMORY, and one that states none asks for
 * no more than the build's pools hold where their memory is taken whole
 * (RESERVING, in zext/memory.h). Since revision
 * @abi-revision(payload-arena-bytes) the payload memory is stated in bytes,
 * HELD_PAYLOAD_BYTES; the three counts of payload blocks it replaced are
 * refused as names no session limit is. */
#define ZEXT_CONFIG_LIMITS_KEY ((uint8_t)0xC0)

/* The most bytes a file zext_config_apply_file reads holds, 1 MiB; zenoh's own
 * reference document is about 51 KB. The same in this major. Since revision
 * @abi-revision(cfgfile-1207-apply-file). */
#define ZEXT_CONFIG_FILE_MOST_BYTES 1048576

/* ================================================ functions */

/* What an open of this config would ask of the operating system, as ONE
 * JSON object with the keys of the target-build manifest:
 *
 *     {"requires": [...], "may_require": [...] or null, "unknown": [...]}
 *
 * requires is what every run of the config cannot go on without;
 * may_require is the rest a run may ask for, null when part of it has no
 * facility name, and unknown says why. The words are the manifest's
 * facility vocabulary. The config is read as z_open reads it, and is not
 * consumed. Requires: the device-requires capability (on in a build that
 * names nothing, off in the zenoh-pico preset), which implies the unstable
 * API. Since revision @abi-revision(zext-final-form).
 *
 * Z_OK with the object, or the code z_open would refuse the config with,
 * the string then naming the reason. */
#if defined(ZEXT_FEATURE_DEVICE_REQUIRES) && ZEXT_FEATURE_DEVICE_REQUIRES == 1
ZEXT_API z_result_t ZEXT_CALL
zext_config_get_device_requires(const z_loaned_config_t *config,
                                z_owned_string_t *out_requirement);
#endif

/* The policies of the session z_open opens from this config, stated from
 * code. The open composes them, lowest first: the build defaults, the
 * profile (zext_config_set_profile's, else the document's), the document's
 * zext/policies, then zext_config_set_policy's statements. The first two
 * functions require the config-policy capability (on in a build that names
 * nothing, off in the zenoh-pico preset, whose sessions run under the
 * build's policies and limits), zext_config_apply_document the
 * config-document capability (it links a JSON5 reader); a build whose
 * domain of a policy holds one value refuses every other value of it. Since
 * revision @abi-revision(zext-final-form).
 *
 * Each call is checked at once against the build, as the open will compose
 * it: a policy, value or profile the build does not have, a value the
 * build's domain leaves out, a policy only the build decides, a document
 * whose zext member has a refused shape, and a document that states the
 * zext member under the name it had before, answer
 * ZEXT_ERR_CONFIG_INVALID_VALUE and leave the config as it was. A null
 * argument answers ZEXT_ERR_NULL.
 *
 * zext_config_set_policy states that `policy` takes `value` (both by the
 * declaration's ids); a second statement of the policy replaces the first.
 * zext_config_set_profile names the profile the session starts from, in
 * place of the one the document names. zext_config_apply_document hands the
 * config a zenoh JSON5 document, so the document a zenoh-c program opens with
 * configures these sessions alike; a second call replaces what the first's
 * zext member stated, all of it, whether or not the second document has the
 * member, and leaves every other value the first stated and the second does
 * not. Since revision
 * @abi-revision(cfgfile-1207-document-members) its other members are read
 * too, where before every one was stepped over: its mode; the endpoints,
 * timeout_ms and exit_on_failure of connect and of listen; the timeout,
 * multicast/enabled and multicast/address of scouting; and the enabled of
 * timestamping are written to the zenoh-pico keys that spell them, as
 * zp_config_insert writes them, so a key holds the last value either function
 * wrote to it. A peer of a build with the gossip capability reads
 * scouting/gossip as well. Each
 * locator of connect/endpoints is a value of Z_CONFIG_CONNECT_KEY in place of
 * those the key held, dialled in the order the list names them;
 * listen/endpoints names one (several with listen-set, below). A udp/ endpoint
 * whose #iface= names an interface no host may have (an empty name, "." or
 * "..", one of 16 bytes or more, or one with a '/' or a white space in it; a
 * group's may be an address) is refused by z_open with
 * ZEXT_ERR_TRANSPORT_OPEN_FAILED whatever else the config names and whatever
 * exit_on_failure states, by a key, a document or zext_config_group alike,
 * since no later try finds it; one that no host has now is waited for. So on
 * POSIX hosts, but for a link the program's transport carries. In a library
 * with the group-interface-auto capability a udp/ group
 * whose endpoint states #iface=auto, in lower case, listened on or dialled,
 * leaves the interface to the library: it is joined on the first interface, in
 * the order the host lists them (getifaddrs, GetAdaptersAddresses on Windows),
 * that is up with a carrier (OperStatus up on Windows), carries multicast, is
 * not a loopback and holds an address of the group's family, and sends from the
 * first of those addresses; one the join would refuse by its name, unplugged or
 * down, is passed over. The session then keeps to that interface as if the
 * endpoint had named it: gone, it is waited for, and no other takes its place.
 * Until a join stood the interface is chosen again at each try. Where no
 * interface is fit, the word reads as a name no interface has now: the open
 * refuses it or waits for it the same, and joins neither the loopback nor the
 * host's default. An interface that is called auto
 * is the one meant. The log names the interface chosen, and the locator the
 * links of the group's members start at (z_link_src) names it in place of the
 * word: on Windows by the adapter's own name, "{" to "}". Since revision
 * @abi-revision(group-interface-auto); before, the word was a name as any
 * other. Since revision @abi-revision(scout-interface-auto) the locator of a
 * scout, z_scout's and the one a z_open looks its node up by, reads the word
 * the same, and each scout chooses anew: where no interface is fit, z_scout
 * answers as for an interface no host has, and the open finds nobody. In a
 * library without the capability, a capability since revision
 * @abi-revision(group-interface-auto-switch), the word is a name as any other,
 * and is refused or waited for as one no interface has.
 * A member zenoh has and a zenoh-pico session has no counterpart of
 * (transport/unicast, connect/retry, scouting/delay,
 * timestamping/drop_future_timestamp, adminspace, routing, ...) is stepped
 * over, and one that states something,
 * other than null, false or empty, is named in the log as the session opens, as
 * a warning, since it changes nothing here. Five of them ask for a protection
 * no session of this library gives, and z_open refuses a config whose document
 * states one with ZEXT_ERR_UNSUPPORTED, the path of each name that asks in the
 * log and no value of any, before anything is dialled or bound: access_control
 * with enabled true, a low_pass_filter that holds a filter, transport/auth
 * with any value in it that is not null, transport/link/tls with any value but
 * null and false, so_sndbuf, so_rcvbuf and verify_name_on_connect aside (a
 * tls/ link takes its material from the
 * Z_CONFIG_TLS_* keys and its endpoint), and a transport/link/protocols that
 * does not list the link of an endpoint the config names, as an empty list,
 * or one of names no link has, lists none. A later document
 * that states the member off, or null, takes the ask back. Z_CONFIG_USER_KEY
 * and Z_CONFIG_PASSWORD_KEY, which no link reads, are refused the same way
 * unless their value is empty, and no value is ever written in the log. The waits
 * of transport/link/tx/queue/congestion_control, whole microseconds as zenoh
 * reads them (a negative one is no end), are the session's: a message that may
 * not be dropped is given up once the peer's host took no byte for
 * block/wait_before_close, in place of a window the build states under
 * tx-no-progress-deadline and beside one the session states, the shorter
 * ending it; a link that states send_ms (zext/links.h) waits that instead. The
 * host of a program that stopped reading may take a few bytes more, and the
 * wait counts again from the last of them. The
 * wait is the peer's, not each message's: it begins with the first message that
 * finds no room there, however long the host took nothing before that, and runs
 * on whether or not a message still waits, as after a get whose own timeout
 * ended first; once one was given up so, those after
 * it are given up there at once while the peer has no room, until it took one
 * message more, and from then on one waits its whole wait again. That
 * header says how long a reply made outside its query's callback waits, and how
 * long a wait a peer that reads slowly needs.
 * drop/wait_before_drop and drop/max_wait_before_drop_fragments are how long
 * one that may be dropped waits, and how much longer its fragments may have it
 * wait. One put waits that long once over all of its links and groups, however
 * many of them have no room for it or are held by another thread's put: what it
 * waited at one is gone from its wait at the next. Only one that a link took a
 * part of already, or that goes to all of its links or to none, waits on for
 * another thread to let go of a link that keeps no place for it. A peer waited
 * for in vain loses that message alone, and the messages after it are dropped
 * there at once while it has no room, until it took one message more: from then on one is waited for
 * again, so a peer slower than its sender holds it for one wait at most for
 * each message it takes. One wait in vain is that of every such message until
 * the peer takes more, so the first that is refused may come back with no wait:
 * the one before it waited the whole of it, found room at its end and answered
 * as sent. A wait in vain of a message that may not be dropped counts for them
 * too, as the peer is known by then to take nothing: the first that may be
 * dropped after it is dropped there with no wait. The other way round it does
 * not: one that may not be dropped waits its own whole wait after such a drop.
 * While another thread's put waits for a peer's room,
 * one that may be dropped may be dropped there at once, and is then counted,
 * whatever wait is stated: only a build with tx-held-wait, under that policy,
 * has it wait out of its own wait_before_drop. A put so dropped on every link of
 * a session is told to its caller in a client, and in a peer whose peer-drop-told
 * policy is on, and one dropped on a group where no link was there for it in any
 * peer (ZEXT_SEND_DROPPED, zext/report.h). A thread the system stops amid its
 * own put keeps its peer, or its group, until it runs again. What other threads
 * put there meanwhile that may be dropped waits its wait_before_drop at most and
 * is then kept, answered as sent, up to 64 messages of 64 KiB in all there, which
 * leave first once that thread runs; the next is dropped, told and counted as above. A
 * library built with no place for them drops each as its wait ends. At a
 * wait_before_drop of 0 such a message waits for nothing, not for another
 * thread's put that is writing to the same peer either, and may be dropped behind
 * it though the peer has room,
 * as zenoh-pico's is in a client and on a group; a zenoh-pico peer's waits
 * there with no bound. A program whose threads put beside one another and that
 * does not want this states a short wait, as 10000 (10 ms). At a
 * wait_before_close of 0 a message that may not be dropped waits for nothing: it
 * is given up at once where the link has no room for it. A wait no document
 * states is the session's limit, WAIT_BEFORE_DROP_US and WAIT_BEFORE_CLOSE_US:
 * zext/limits', else the profile's, else the build's (100 ms unless the build
 * states another, and 5 seconds).
 * What a batch window (zp_batch_start) holds was answered as sent, so on a link
 * that has no room for it, it waits as those puts would have: for
 * wait_before_close where one of them may not be dropped, else for
 * wait_before_drop. Past that it is given up, and each message in it counted
 * lost. The call that sends it, a put it has no room for, zp_batch_flush,
 * zp_batch_stop or z_close, waits once for it and for its own message, z_close
 * no longer than its own time. A put that may be dropped gives up no window that
 * holds one that may not: it is dropped itself, and the window stays as it was.
 * zp_batch_flush and zp_batch_stop answer as a put of what the window holds
 * would, so not 0 where the host refused it or its wait ran out, except where
 * such a put is answered as sent all the same. Not 0 says that some of it was
 * given up, which never leaves and is counted lost once: another peer, or a batch
 * of the window that left before, may have been heard. What a stream's link still
 * holds of it as that wait ends leaves later, once the peer reads: they answer 0,
 * and it is counted lost if the link or the session ends first. In a callback,
 * which waits for no room, a window that holds a message that may not be dropped
 * stays where it finds none: they answer 0, and it leaves ahead of the next
 * message or by z_close.
 * Over udp/ a peer's Close says nothing of which session it ends, as zenoh's and
 * zenoh-pico's do not, so one the network brings late ends a later session of
 * the same two addresses. A dial takes another port each time, so only an
 * endpoint that pins its port (#bind=) is open to it. The datagram-close-tag
 * policy, off unless stated and only in a build with that capability, has both
 * ends tell their own by a number the dialling one draws; a peer that does not
 * know it, whose policy is off, or that listens with handshake-cookie at fixed
 * or unchecked, passes the number over and is heard as before. A late data message or KeepAlive is not told apart by it.
 * The close-confirm policy says how the session's close learns that a peer
 * which dialled in over a stream (tcp/ and the like) has read all it was sent.
 * "wait", the default, waits for the peer to end the stream: beside a peer that
 * does not end it by itself, as a zenoh-pico in mode peer does not, the close
 * waits for its whole limit (LINK_CLOSE_LINGER_US, 10 seconds by default) even
 * where that peer has read everything. "query" asks the peer: one query on a
 * key no program is handed goes ahead of the Close, and the close returns as
 * soon as the peer ended it, which it does in the order it reads, or ended the
 * stream. Asked is a node in mode peer whose link this session took over a
 * stream, in a library that takes links and makes gets and has the
 * close-tells-peers policy on, over a link that is neither compressed nor a
 * low-latency one and whose request ids are of 32 bits or more. Any other
 * peer, and one that does not answer, is waited for as under "wait".
 * Under either value a peer whose link carried none of the program's messages
 * (no value, declaration or answer, and nothing that takes one back) is asked
 * nothing and not waited for: it has nothing of the program's left to read.
 * Such a peer may see its link break off in place of the session's Close where
 * the session had not read all the peer sent, as with zenoh-pico.
 * A name zenoh's config does not have, a value of a form it
 * does not take (null for an object such as connect or scouting among them),
 * a member stated twice, mode "router", more than one locator of
 * listen/endpoints, an id or a namespace other than null and a scouting
 * interface other than "auto" answer ZEXT_ERR_CONFIG_INVALID_VALUE,
 * values the config's keys have no room for ZEXT_ERR_CONFIG_FAILED_INSERT, and
 * the config is left as it was. In a build with the shared-key-ids capability
 * the member's zext/key-ids states the key ids every node shares (dictionary,
 * a list of { id, key }, links, a list of { locator, form }, and in a build
 * with group-key-form holders, a list of zids), under what
 * zext_config_set_key_ids and zext_config_set_key_wire_form state; a build
 * without it refuses zext/key-ids, and a refused part of it refuses the
 * document, as a refused policy does. The member's zext/limits states the
 * limits of the session by their ids, each a whole number or "unbounded";
 * a limit the build does not have, a limit only the build decides, a limit
 * of a runtime and a value the build's domain leaves out refuse the
 * document, and the session opens under the limits it states. A limit or a
 * policy the build declares and no session of this library reads, as one of a
 * node that routes, is taken, changes nothing and is named in the log as the
 * session opens. The
 * member's zext/version states the version of the document's format, 1,
 * and any other refuses the document. Its zext/transport states what the
 * links of the session open on: "system", the system's sockets, as when it
 * is not stated, or "application", the transport zext_config_set_transport
 * hands the config; z_open refuses with ZEXT_ERR_CONFIG_INVALID_VALUE a
 * config whose document states "application" and that was handed none, and
 * a library without the app-transport capability refuses the document. Its
 * zext/owned-address states the node's own IPv4 address ("192.0.2.7"),
 * which heads the zid the session derives under zid-derivation =
 * address-ports in place of the address of a listener, so a session that
 * only dials derives one; text that is no IPv4 address of a node refuses
 * the document. z_open refuses with ZEXT_ERR_NO_OWNED_ADDRESS a config
 * whose zid is derived so and that states no zext/owned-address, no
 * listener and no zid, before anything is dialled or bound; a listener
 * whose address names no node is refused the same way at z_open. In a
 * build with the entity-link-table capability its
 * zext/link-sets states the sets zext_config_set_link_sets is lent (see
 * there); a build without it refuses the member. In a build with the
 * config-e2e capability (since revision
 * @abi-revision(cfge2e-1207-config-e2e)) its zext/e2e states
 * { node, catalog }: the node the session is and the deployment's message
 * catalog, as zext_message_catalog_new reads one, from which the open makes
 * the session's protection (zext/e2e.h); a build without it refuses the
 * member, and so does a runtime document.
 * ZEXT_ERR_CONFIG_INVALID_VALUE: a member of zext/e2e of a refused form, a
 * catalog the catalog function refuses, a node it does not name.
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY, here and from z_open: the heap has no room
 * for the member or for the protection it states.
 * ZEXT_ERR_UNSUPPORTED: a catalog of a shape this form does not take yet (an
 * instance key, a segment profile, senders named for a message the node
 * receives in a build without e2e-sender-demux, a protection with no frame
 * bound); the member's
 * path is logged with each. In a build with the session-groups capability
 * its zext/groups states group rows (zext_config_group, zext/links.h), and
 * listen/endpoints may name several groups beside at most one unicast
 * locator: Z_CONFIG_LISTEN_KEY takes the unicast one, else the first group,
 * and each other group is an unnamed row; a build without it refuses
 * zext/groups and, as above, a listen/endpoints of more than one. In a
 * build with the listen-set capability (since revision
 * @abi-revision(listen-set)) listen/endpoints names up to MAX_ADMIN_LOCATORS
 * unicast locators, each a value of Z_CONFIG_LISTEN_KEY in the list's
 * order that the session listens on, and zext/listen-entries, a list of
 * { endpoint, binds, accept-pending }, gathers addresses into an entry:
 * endpoint names a locator of the list, binds are further addresses of its
 * scheme, bound after it, and accept-pending (1 to the build's
 * MAX_ACCEPT_PENDING) is how many links taken on the entry's addresses may be
 * in their handshake at once, counted apart from every other entry's. The
 * entries that state none share one count, the session's limit
 * MAX_ACCEPT_PENDING: the config's, else the profile's, else the build's.
 * zenoh's transport/unicast/accept_pending is stepped over and moves neither.
 * More addresses than MAX_ADMIN_LOCATORS, an
 * address twice, a bind of another scheme or that is a group, and an
 * endpoint the list does not hold or two entries name answer
 * ZEXT_ERR_CONFIG_INVALID_VALUE; a build without it refuses
 * zext/listen-entries. z_open applies the listen timeout and exit-on-failure
 * to each address on its own, and refuses more addresses than the build's
 * MAX_ADMIN_LOCATORS as zenoh-pico refuses a second one. */
#if defined(ZEXT_FEATURE_CONFIG_POLICY) && ZEXT_FEATURE_CONFIG_POLICY == 1
ZEXT_API z_result_t ZEXT_CALL
zext_config_set_policy(z_loaned_config_t *config, const char *policy,
                       const char *value);
ZEXT_API z_result_t ZEXT_CALL
zext_config_set_profile(z_loaned_config_t *config, const char *profile);
#endif
#if defined(ZEXT_FEATURE_CONFIG_DOCUMENT) && ZEXT_FEATURE_CONFIG_DOCUMENT == 1
ZEXT_API z_result_t ZEXT_CALL
zext_config_apply_document(z_loaned_config_t *config, const char *json5);
#endif

/* Hands the config the zenoh JSON5 document in the file at `path`, as
 * zext_config_apply_document hands it a text: the same reader, the same
 * members and the same refusals, the config left as it was on each. The path
 * is UTF-8, resolved against the process's current directory (on Windows
 * opened through the wide API, so a name outside ASCII opens the file it
 * names), and names a file whose name ends in .json5 or .json, the names
 * zenoh reads as JSON5 (a YAML file zenoh reads is refused); the file may
 * start with one UTF-8 byte order mark and holds at most
 * ZEXT_CONFIG_FILE_MOST_BYTES. It is read whole into memory the call frees
 * before it returns, so a program that applies it before z_open takes no
 * memory after the open. Requires: the config-document capability, in a
 * library built for a host (Windows, Linux, macOS); an image without a file
 * system hands its document as text. Since revision
 * @abi-revision(cfgfile-1207-apply-file).
 *
 * A NULL argument answers ZEXT_ERR_NULL; a path that is not UTF-8 or names no
 * .json5 or .json file Z_EINVAL; a file that cannot be opened or read to its
 * end ZEXT_ERR_SYSTEM_GENERIC; a file past the bound, text that is not UTF-8
 * and every document zext_config_apply_document refuses
 * ZEXT_ERR_CONFIG_INVALID_VALUE; values the config's keys have no room for
 * ZEXT_ERR_CONFIG_FAILED_INSERT; a heap with no room for the file
 * ZEXT_ERR_SYSTEM_OUT_OF_MEMORY. */
#if defined(ZEXT_FEATURE_CONFIG_DOCUMENT) && ZEXT_FEATURE_CONFIG_DOCUMENT == 1
ZEXT_API z_result_t ZEXT_CALL
zext_config_apply_file(z_loaned_config_t *config, const char *path);
#endif

/* The limits of the process's runtime, from a zenoh JSON5 document of which
 * only the zext member's zext/limits is read: the limits of the machines the
 * process makes apart from any session, its supervisor
 * (SUPERVISION_CHECKPOINTS), its message catalogs (MESSAGE_CATALOG_ENTRIES)
 * and the replay depth of their messages (CATALOG_REPLAY_DEPTH_MAX), its
 * reception supervisors (E2E_SUPERVISED_STREAMS), its receiving judges'
 * sender slots (E2E_SENDER_SLOTS), its instance keyers' fields and
 * instances (INSTANCE_KEY_FIELDS, INSTANCES_PER_MESSAGE), the slots of its
 * event log (EVENT_RING_SLOTS, with the event-ring capability) and the places
 * of its clock registry (CLOCK_SOURCES, with the clock-source capability).
 * Each is at most the build's value, which sizes what the build reserves. It
 * also states the bound of the node clock the process's sessions stamp with
 * (CLOCK_MAX_FORWARD_STEP_MS, in milliseconds, any value of the build's
 * domain): the environment variable UHLC_MAX_DELTA_MS does not move it. A
 * limit the document does not state keeps the build's value, and a second
 * call replaces the first. One the library reads nowhere, as that of a machine
 * the build leaves out, is taken, changes nothing and is named in the log.
 * Requires: the config-document capability. Since
 * revision @abi-revision(zext-final-form).
 *
 * ORDER. The process's first such machine takes the limits: the first call
 * of a zext_supervision_* function, zext_stream_supervisor_new_in,
 * zext_message_catalog_new, zext_e2e_receiver_new or a function that makes an
 * instance keyer, and, with the event-ring or the clock-source capability,
 * the process's first object (z_config_default or any other), which lays the
 * event log and the clock registry in the block it reserves (and
 * zext_object_pool_storage_size, which sizes that block, reads them without
 * taking them). A program states them before that
 * call; a call
 * of this function after it answers Z_EINVAL and the process keeps the
 * limits it took.
 *
 * Text that is no JSON5 object, a document nested deeper than
 * CONFIG_DOCUMENT_DEPTH (the outermost object being 1), as
 * zext_config_apply_document refuses one, a zext member of a refused shape,
 * a profile, a policy, key ids, a limit
 * of a session, a limit
 * the build does not have or decides alone, and a value the build's domain
 * leaves out or that is over the build's value answer
 * ZEXT_ERR_CONFIG_INVALID_VALUE, whenever the call comes, and change nothing;
 * a NULL json5 answers ZEXT_ERR_NULL. */
#if defined(ZEXT_FEATURE_CONFIG_DOCUMENT) && ZEXT_FEATURE_CONFIG_DOCUMENT == 1
ZEXT_API z_result_t ZEXT_CALL
zext_runtime_limits_apply_document(const char *json5);
#endif

/* ================================================ a table made of a config
 *
 * For a program of the build, not a device's: the constant bytes
 * zext_open_from opens a session from (session.h).
 *
 * Write what config states as a table into the slice, which owns the bytes;
 * config is lent and stays as it was. flags is 0 or ZEXT_OPEN_TABLE_BOUND: what
 * the table asks is the config's to say.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL argument; Z_EINVAL for a flag only a table's own
 * head holds; ZEXT_ERR_UNSUPPORTED for a bit no ZEXT_OPEN_TABLE_* names;
 * ZEXT_ERR_CONFIG_INVALID_VALUE for a config that states a secret, the log naming
 * its key and never its value; the code z_open refuses the config with. What only
 * the device brings is judged at the open alone: the whole of a config that names
 * a value of a device's, a transport the config waits for and was not handed, an
 * own address it does not have, and its TLS files. The slice is null on every
 * refusal. Since revision @abi-revision(open-table).
 * Requires: open-table-tool. Stable. */
#if defined(ZEXT_FEATURE_OPEN_TABLE_TOOL) && ZEXT_FEATURE_OPEN_TABLE_TOOL == 1
ZEXT_API z_result_t ZEXT_CALL zext_open_table_from_config(
    z_owned_slice_t *table, const z_loaned_config_t *config,
    zext_open_table_flags_t flags);
#endif

/* Write the table of len bytes at table as text for a person to read, a line for
 * each thing it says: its table_format, the digest of the library that made it, its
 * flags, then each statement, by the fields it has. A statement this library does
 * not know is told by its number and its length, and one it does not take is said
 * to be refused by it, so the text of a table another library made is had too.
 * After them comes a line for the profile and for each policy and limit the table
 * leaves unsaid, with the value a session opened from the table by this library
 * has of it: another library may give another.
 *
 * A value the device brings is told by its name. A password, a private key and a
 * value a locator hides, which no table this library makes holds, are told by
 * their length. The lines are for reading: a later library may write them
 * otherwise. table may lie at any address.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL argument; ZEXT_ERR_UNSUPPORTED for a table of
 * another table_format than this library reads or whose head says what it does not
 * know; Z_EINVAL for bytes that are no table. The string is null on every refusal.
 * Since revision @abi-revision(open-table-text).
 * Requires: open-table-tool. Stable. */
#if defined(ZEXT_FEATURE_OPEN_TABLE_TOOL) && ZEXT_FEATURE_OPEN_TABLE_TOOL == 1
ZEXT_API z_result_t ZEXT_CALL zext_open_table_to_text(
    z_owned_string_t *text, const void *table, size_t len);
#endif

/* ================================================ function types
 *
 * The type of each function above, for a program that looks the function up in
 * a library it loads itself (GetProcAddress, dlsym): declared in every build,
 * as a type is. Since revision @abi-revision(zext-final-form). */
typedef z_result_t (ZEXT_CALL *zext_pfn_config_get_device_requires_t)(
    const z_loaned_config_t *config, z_owned_string_t *out_requirement);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_policy_t)(
    z_loaned_config_t *config, const char *policy, const char *value);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_profile_t)(
    z_loaned_config_t *config, const char *profile);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_apply_document_t)(
    z_loaned_config_t *config, const char *json5);
/* Since revision @abi-revision(cfgfile-1207-apply-file). */
typedef z_result_t (ZEXT_CALL *zext_pfn_config_apply_file_t)(
    z_loaned_config_t *config, const char *path);
typedef z_result_t (ZEXT_CALL *zext_pfn_runtime_limits_apply_document_t)(
    const char *json5);
/* Since revision @abi-revision(open-table). */
typedef z_result_t (ZEXT_CALL *zext_pfn_open_table_from_config_t)(
    z_owned_slice_t *table, const z_loaned_config_t *config,
    zext_open_table_flags_t flags);
/* Since revision @abi-revision(open-table-text). */
typedef z_result_t (ZEXT_CALL *zext_pfn_open_table_to_text_t)(
    z_owned_string_t *text, const void *table, size_t len);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_CONFIG_H */
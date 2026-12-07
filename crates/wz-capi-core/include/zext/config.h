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

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* The config key (zp_config_insert) whose value states the limits of the
 * session the pico ABI's z_open opens from the config, in a build with the
 * config-limits capability. The zenoh-pico preset leaves it out: such a
 * library holds the key as zenoh-pico holds a key it does not know, the
 * insert recording it and the open reading none of it, and opens each table
 * of every session at the bound below, what a statement could have raised it
 * to. With the capability, a session opens its tables at a few, the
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
 * HELD_ENCODINGS, HELD_HELLOS, HELD_SMALL_PAYLOAD_BLOCKS,
 * HELD_MEDIUM_PAYLOAD_BLOCKS, HELD_LARGE_PAYLOAD_BLOCKS): the process's first
 * open reserves those pools at the counts its config states, each up to the
 * build's value, and fixes them; a later open that states more of one is
 * refused with ZEXT_ERR_SYSTEM_OUT_OF_MEMORY. */
#define ZEXT_CONFIG_LIMITS_KEY ((uint8_t)0xC0)

/* ================================================ doors */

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
 * API. Since revision 11.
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
 * doors require the config-policy capability (on in a build that names
 * nothing, off in the zenoh-pico preset, whose sessions run under the
 * build's policies and limits), zext_config_apply_document the
 * config-document capability (it links a JSON5 reader); a build whose
 * domain of a policy holds one value refuses every other value of it. Since
 * revision 11.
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
 * config a
 * zenoh JSON5 document of which only the zext member is read, so the document
 * a zenoh-c program opens with configures these policies alike; a second
 * call replaces the first. In a build with the shared-key-ids capability the
 * member's zext/key-ids states the key ids every node shares (dictionary, a
 * list of { id, key }, and links, a list of { locator, form }), under what
 * zext_config_set_key_ids and zext_config_set_key_wire_form state; a build
 * without it refuses zext/key-ids, and a refused part of it refuses the
 * document, as a refused policy does. The member's zext/limits states the
 * limits of the session by their ids, each a whole number or "unbounded";
 * a limit the build does not have, a limit only the build decides, a limit
 * of a runtime and a value the build's domain leaves out refuse the
 * document, and the session opens under the limits it states. The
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
 * whose zid is derived so (the fixed-keys profile states it) and that states
 * no zext/owned-address, no listener and no zid, before anything is dialled
 * or bound; a listener whose address names no node is refused the same way
 * by the cooperative engine. In a build with the switch-doors capability its
 * zext/entity-links states the rows zext_config_set_entity_links is lent (see
 * there); a build without it refuses the member. */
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

/* The limits of the process's runtime, from a zenoh JSON5 document of which
 * only the zext member's zext/limits is read: the limits of the machines the
 * process makes apart from any session, its supervisor
 * (SUPERVISION_CHECKPOINTS), its message catalogs (MESSAGE_CATALOG_ENTRIES)
 * and its reception supervisors (E2E_SUPERVISED_STREAMS). Each is at most the
 * build's value, which sizes what the build reserves; a limit the document
 * does not state keeps the build's value, and a second call replaces the
 * first. Requires: the config-document capability. Since revision 11.
 *
 * ORDER. The process's first such machine takes the limits: the first call
 * of a zext_supervision_* function, zext_stream_supervisor_new or
 * zext_message_catalog_new. A program states them before that call; a call
 * of this function after it answers Z_EINVAL and the process keeps the
 * limits it took.
 *
 * Text that is no JSON5 object, a document nested deeper than
 * CONFIG_DOCUMENT_DEPTH (the outermost object being 1), as
 * zext_config_apply_document refuses one, a zext member of a refused shape,
 * the zext member under its former name, a profile, a policy, key ids, a limit
 * of a session, a limit
 * the build does not have or decides alone, and a value the build's domain
 * leaves out or that is over the build's value answer
 * ZEXT_ERR_CONFIG_INVALID_VALUE, whenever the call comes, and change nothing;
 * a NULL json5 answers ZEXT_ERR_NULL. */
#if defined(ZEXT_FEATURE_CONFIG_DOCUMENT) && ZEXT_FEATURE_CONFIG_DOCUMENT == 1
ZEXT_API z_result_t ZEXT_CALL
zext_runtime_limits_apply_document(const char *json5);
#endif

/* ================================================ door types
 *
 * The type of each door above, for a program that looks the door up in a
 * library it loads itself (GetProcAddress, dlsym): declared in every build,
 * as a type is. Since revision 11. */
typedef z_result_t (ZEXT_CALL *zext_pfn_config_get_device_requires_t)(
    const z_loaned_config_t *config, z_owned_string_t *out_requirement);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_policy_t)(
    z_loaned_config_t *config, const char *policy, const char *value);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_profile_t)(
    z_loaned_config_t *config, const char *profile);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_apply_document_t)(
    z_loaned_config_t *config, const char *json5);
typedef z_result_t (ZEXT_CALL *zext_pfn_runtime_limits_apply_document_t)(
    const char *json5);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_CONFIG_H */
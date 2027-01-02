/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/behaviours.h -- a session opened with the behaviours the program names,
 * a config that asks for another refused by that behaviour's name.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_BEHAVIOURS_H
#define INCLUDE_ZEXT_BEHAVIOURS_H

#include <stddef.h>

#include "api.h"
#include "errors.h"
#include "open_table.h"
#include "session.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ a behaviour
 *
 * A behaviour is one part of the library a program names before a session may
 * use it. Each has a function of its own that answers it. The answer is one
 * pointer for the life of the process, the same on every call, and is all a
 * program does with it: it reads nothing through it and makes none of its own.
 * A function of a tcp, udp, tls, dtls, ws or serial link, of groups or of the
 * program's transport is declared only where the build carries its behaviour,
 * so naming one the build lacks does not link. Every other is declared in every
 * build with this header's open, and naming one the build does not carry does
 * nothing.
 *
 * zext_open_named opens a session with the behaviours it is handed and no
 * other. z_open, zext_open and zext_open_from are as they were and name every
 * behaviour.
 *
 * THE NAMES AND WHAT THEY COVER. The behaviours are the ones this file names.
 * What none of them covers belongs to every session. A later release may add
 * names, after these, and a program built before it is refused nothing by that:
 *
 * - a name a release adds covers only what the same release adds: a function, a
 *   config key, a document member, a value or a link scheme that no release
 *   before it had. A name already here takes on nothing but what is new either,
 *   and what belongs to every session stays so;
 * - for a program that states what it stated before, no release makes a session
 *   do what a name covers where the release before did not: neither by a
 *   default nor by what a profile an earlier release had states.
 *
 * So a program built against an earlier release, handing a config and making
 * calls that state nothing new, is refused nothing as unnamed that it was not
 * refused before, by a build with the same switches.
 *
 * WHAT THIS DOES NOT DO. It refuses; it leaves nothing out of a program. The
 * code of a behaviour a program does not name is linked all the same.
 *
 * A behaviour is asked for in one of two ways. By what an open would run, which
 * the open judges: what the config states, and the policies in force for the
 * session, a default of the build among them. Or by a call on the session,
 * which that call refuses with ZEXT_ERR_BEHAVIOUR_UNNAMED, taking what the
 * call moves in as it does on any refusal. Each function says which.
 *
 * NOT COVERED: a function that takes no session (the end-to-end sender and
 * receiver, a transfer sender's construction and its zext_transfer_sender_split,
 * zext_segment_sender_split, a transfer receiver, a transfer endpoint until it
 * is bound, the event ring)
 * serves no session, and no name bears on it. Naming "gossip" or "scouting"
 * lets the session dial the nodes it learns of by them, on whatever link they
 * tell, named or not.
 */
typedef struct zext_behaviour_t zext_behaviour_t;

/* ---- the function of each behaviour ------------------------------------- */

#if defined(ZEXT_FEATURE_OPEN_NAMED) && ZEXT_FEATURE_OPEN_NAMED == 1

/* Dialling a locator of each scheme: "dial-tcp", "dial-udp", "dial-tls",
 * "dial-dtls", "dial-ws" and "dial-serial".
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
#if defined(Z_FEATURE_LINK_TCP) && Z_FEATURE_LINK_TCP == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_dial_tcp(void);
#endif
#if defined(Z_FEATURE_LINK_UDP_UNICAST) && Z_FEATURE_LINK_UDP_UNICAST == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_dial_udp(void);
#endif
#if defined(ZEXT_FEATURE_LINK_TLS) && ZEXT_FEATURE_LINK_TLS == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_dial_tls(void);
#endif
#if defined(ZEXT_FEATURE_LINK_DTLS) && ZEXT_FEATURE_LINK_DTLS == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_dial_dtls(void);
#endif
#if defined(Z_FEATURE_LINK_WS) && Z_FEATURE_LINK_WS == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_dial_ws(void);
#endif
#if defined(Z_FEATURE_LINK_SERIAL) && Z_FEATURE_LINK_SERIAL == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_dial_serial(void);
#endif

/* Listening on a locator of each scheme: "listen-tcp", "listen-udp",
 * "listen-tls", "listen-dtls", "listen-ws" and "listen-serial".
 * Since revision @abi-revision(open-named).
 * Requires: open-named, peer. Stable. */
#if defined(Z_FEATURE_UNICAST_PEER) && Z_FEATURE_UNICAST_PEER == 1
#if defined(Z_FEATURE_LINK_TCP) && Z_FEATURE_LINK_TCP == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_listen_tcp(void);
#endif
#if defined(ZEXT_FEATURE_UDP_LISTEN) && ZEXT_FEATURE_UDP_LISTEN == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_listen_udp(void);
#endif
#if defined(ZEXT_FEATURE_LINK_TLS) && ZEXT_FEATURE_LINK_TLS == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_listen_tls(void);
#endif
#if defined(ZEXT_FEATURE_LINK_DTLS) && ZEXT_FEATURE_LINK_DTLS == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_listen_dtls(void);
#endif
#if defined(Z_FEATURE_LINK_WS) && Z_FEATURE_LINK_WS == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_listen_ws(void);
#endif
#if defined(Z_FEATURE_LINK_SERIAL) && Z_FEATURE_LINK_SERIAL == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_listen_serial(void);
#endif
#endif

/* "groups": a session's multicast groups.
 * Since revision @abi-revision(open-named).
 * Requires: open-named, multicast-transport. Stable. */
#if defined(Z_FEATURE_MULTICAST_TRANSPORT) && Z_FEATURE_MULTICAST_TRANSPORT == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_groups(void);
#endif

/* "program-transport": the links of the session on the program's transport.
 * Since revision @abi-revision(open-named).
 * Requires: open-named, app-transport. Stable. */
#if defined(ZEXT_FEATURE_APP_TRANSPORT) && ZEXT_FEATURE_APP_TRANSPORT == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_program_transport(void);
#endif
/* "concurrent-reads": links read at once, and a lease kept beside the read
 * (the policies concurrent-reads and lease-beside-read, and a path of
 * zext_config_set_path that has tasks). Judged by the open.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_concurrent_reads(void);

/* "histories": advanced publishers and subscribers and the replay cache's
 * publisher and subscriber. Refused by each call that declares one.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_histories(void);

/* "protected-samples": the end-to-end protection a document states
 * (zext/e2e). Judged by the open.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_protected_samples(void);

/* "transfers": messages cut into pieces and put on a publisher of the session.
 * Refused by zext_transfer_sender_put, zext_segment_sender_put and
 * zext_transfer_endpoint_bind.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_transfers(void);

/* "records": what the session records of itself for the program. Refused by
 * zext_session_get_counts, zext_session_send_wait and
 * zext_declare_link_events_listener.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_records(void);

/* "addressed": a get or a put sent to one node (the policies targeted-query
 * and targeted-publication). Judged by the open; with a policy off its call is
 * refused as it is on any session.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_addressed(void);

/* "link-rules": rules stated of links (zext_config_set_link_settings), judged by
 * the open, and the report of what each link made of a write or a get
 * (link_report), refused by the write or the get.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_link_rules(void);

/* "gossip": the session tells and learns of nodes by gossip. Judged by the
 * open: it is on by default in a peer of a build that has it.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_gossip(void);

/* "admission": which links a session takes (the policies link-admission,
 * interest-answer and a link-takeover other than the default). Judged by the
 * open.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_admission(void);

/* "key-forms": keys written on the wire in another form than declared (the
 * policies key-wire-form, group-key-form and a closed key-set, a closed key set
 * and shared key ids). Judged by the open.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_key_forms(void);

/* "link-sets": entities held to a set of the session's links, and tables of
 * peer slots. Judged by the open.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_link_sets(void);

/* "scouting": the open of a config that names no link scouts for a node.
 * Judged by the open.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_scouting(void);

/* "admin-space": the session's admin space, started by
 * z_open_options_t.auto_start_admin_space, which the open judges, or by
 * zp_start_admin_space, which refuses.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_admin_space(void);

/* "pre-shared-keys": a tls/ or dtls/ locator that states pre-shared keys.
 * Judged by the open.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_pre_shared_keys(void);

/* "dial-unixpipe", "listen-unixpipe", "dial-quic" and "listen-quic": as the
 * other link behaviours, for schemes no macro of zenoh-pico's tells a build
 * has. Judged by the open.
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Stable. */
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_dial_unixpipe(void);
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_listen_unixpipe(void);
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_dial_quic(void);
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_listen_quic(void);
#endif /* ZEXT_FEATURE_OPEN_NAMED */

/* ================================================ the open */

/* Which behaviour an open was refused for, sized by the program. Both texts are
 * the library's, NUL-terminated and valid for the life of the process. */
typedef struct zext_open_refused_t {
  size_t struct_size;
  const char *behaviour; /* its name, as quoted above; NULL: the open was not
                            refused for an unnamed behaviour */
  const char *asked_by;  /* the config key, function or document member that
                            asked for it; NULL with behaviour */
} zext_open_refused_t;

#if defined(ZEXT_FEATURE_OPEN_NAMED) && ZEXT_FEATURE_OPEN_NAMED == 1

/* zext_open, on a config that asks for no behaviour but the behaviour_count
 * ones of behaviours. session, config, options and ext are zext_open's, and
 * what zext_open says of them holds here. The array is read during the call
 * alone, in any order; one named twice counts once; one named and not asked for
 * does nothing. behaviours NULL with behaviour_count 0 names none.
 *
 * refused may be NULL. Where it is not, both of its texts are written on every
 * return past the judgment of its struct_size, NULL but for the refusal below.
 *
 * ZEXT_ERR_BEHAVIOUR_UNNAMED where the config or options ask for a behaviour that
 * behaviours does not hold: it is judged before anything is bound, dialled,
 * joined or declared, and the first such behaviour in the order of this file is
 * told. The config is consumed and the declarations of ext let go of, as
 * zext_open does of an open it refuses. ZEXT_ERR_NULL for a NULL behaviours
 * with a count above 0. Z_EINVAL for a NULL entry, and for a refused whose
 * struct_size is short of the base. Every other answer is zext_open's.
 * Since revision @abi-revision(open-named).
 * Requires: open-named, open-declared. Stable. */
ZEXT_API z_result_t ZEXT_CALL zext_open_named(
    z_owned_session_t *session, z_moved_config_t *config,
    const zext_behaviour_t *const *behaviours, size_t behaviour_count,
    const z_open_options_t *options, const zext_open_options_t *ext,
    zext_open_refused_t *refused);

#if defined(ZEXT_FEATURE_OPEN_TABLE) && ZEXT_FEATURE_OPEN_TABLE == 1
/* zext_open_from, with zext_open_named's behaviours and refused. The table and
 * the device are zext_open_from's, and one table serves either function: what
 * it states asks for behaviours as a config does.
 * Since revision @abi-revision(open-named).
 * Requires: open-named, open-table. Stable. */
ZEXT_API z_result_t ZEXT_CALL zext_open_from_named(
    z_owned_session_t *session, const zext_open_table_t *table, size_t len,
    const zext_open_device_t *device,
    const zext_behaviour_t *const *behaviours, size_t behaviour_count,
    const z_open_options_t *options, const zext_open_options_t *ext,
    zext_open_refused_t *refused);
#endif
#endif /* ZEXT_FEATURE_OPEN_NAMED */

/* ================================================ pointer types of the functions */

/* The function of any behaviour. */
typedef const zext_behaviour_t *(ZEXT_CALL *zext_pfn_behaviour_t)(void);
/* zext_open_named. */
typedef z_result_t (ZEXT_CALL *zext_pfn_open_named_t)(
    z_owned_session_t *session, z_moved_config_t *config,
    const zext_behaviour_t *const *behaviours, size_t behaviour_count,
    const z_open_options_t *options, const zext_open_options_t *ext,
    zext_open_refused_t *refused);
/* zext_open_from_named. */
typedef z_result_t (ZEXT_CALL *zext_pfn_open_from_named_t)(
    z_owned_session_t *session, const zext_open_table_t *table, size_t len,
    const zext_open_device_t *device,
    const zext_behaviour_t *const *behaviours, size_t behaviour_count,
    const z_open_options_t *options, const zext_open_options_t *ext,
    zext_open_refused_t *refused);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_BEHAVIOURS_H */

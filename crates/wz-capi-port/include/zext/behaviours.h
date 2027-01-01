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
 * use it: how one kind of link is dialled or listened on, a group, the
 * program's transport. Each has a function of its own that answers it. The
 * answer is one pointer for the life of the process, the same on every call,
 * and is all a program does with it: it reads nothing through it and makes none
 * of its own. A function is declared only where the build carries its
 * behaviour, so naming one the build lacks does not link.
 *
 * zext_open_named opens a session whose config may ask for the behaviours it is
 * handed and for no other. z_open, zext_open and zext_open_from are as they
 * were and name every behaviour of the build.
 *
 * WHAT THIS DOES NOT YET DO. It refuses; it leaves nothing out of a program.
 * The code of a behaviour a program does not name is linked all the same.
 *
 * ASKED FOR, by what the config states: a locator of Z_CONFIG_CONNECT_KEY or
 * Z_CONFIG_LISTEN_KEY asks for the dialling or the listening of its scheme, a
 * locator that names a group for "groups", as the rows of zext_config_group and
 * of the document's zext/groups do; zext_config_set_transport, and a document
 * whose zext/transport is "application", ask for "program-transport".
 *
 * NOT ASKED FOR, and present in every session: everything the list below does
 * not name, unixpipe/ and quic/ links among it, scouting, and the policies and
 * limits of a config. A node the session learns of by scouting or by gossip is
 * dialled as z_open would dial it, whatever is named.
 *
 * Since a later revision may name a part that is not named today, which a
 * config that opens now would then be refused for, everything here is
 * Experimental. */
typedef struct zext_behaviour_t zext_behaviour_t;

/* ---- the function of each behaviour ------------------------------------- */

#if defined(ZEXT_FEATURE_OPEN_NAMED) && ZEXT_FEATURE_OPEN_NAMED == 1

/* Dialling a locator of each scheme: "dial-tcp", "dial-udp", "dial-tls",
 * "dial-dtls", "dial-ws" and "dial-serial".
 * Since revision @abi-revision(open-named).
 * Requires: open-named. Experimental. */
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
 * Requires: open-named, peer. Experimental. */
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
 * Requires: open-named, multicast-transport. Experimental. */
#if defined(Z_FEATURE_MULTICAST_TRANSPORT) && Z_FEATURE_MULTICAST_TRANSPORT == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_groups(void);
#endif

/* "program-transport": the links of the session on the program's transport.
 * Since revision @abi-revision(open-named).
 * Requires: open-named, app-transport. Experimental. */
#if defined(ZEXT_FEATURE_APP_TRANSPORT) && ZEXT_FEATURE_APP_TRANSPORT == 1
ZEXT_API const zext_behaviour_t *ZEXT_CALL zext_behaviour_program_transport(void);
#endif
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
 * ZEXT_ERR_BEHAVIOUR_UNNAMED where the config asks for a behaviour that
 * behaviours does not hold: it is judged before anything is bound, dialled,
 * joined or declared, and the first such behaviour in the order of this file is
 * told. The config is consumed and the declarations of ext let go of, as
 * zext_open does of an open it refuses. ZEXT_ERR_NULL for a NULL behaviours
 * with a count above 0. Z_EINVAL for a NULL entry, and for a refused whose
 * struct_size is short of the base. Every other answer is zext_open's.
 * Since revision @abi-revision(open-named).
 * Requires: open-named, open-declared. Experimental. */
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
 * Requires: open-named, open-table. Experimental. */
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

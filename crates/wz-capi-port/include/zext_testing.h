/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext_testing.h -- the functions that exist so a test can force a state of a
 * session (rule H4 of docs/design/zext-conventions.md): wz's test hooks, not
 * its public API. A library exports them only when built with testing-doors,
 * which no host profile turns on, and no package carries this header. A test
 * includes it after zenoh-pico.h and zext.h; zext.h does not include it.
 */

#ifndef ZEXT_TESTING_H
#define ZEXT_TESTING_H

#include "zext/api.h"
#include "zext/errors.h"

#ifdef __cplusplus
extern "C" {
#endif

#if defined(ZEXT_FEATURE_TESTING_DOORS) && ZEXT_FEATURE_TESTING_DOORS == 1

/* For a test: with hold true, take the transmit admission of every link of
 * the session up now (the place each send on the link holds), on the calling
 * thread, waiting at most timeout_ms in all for one another send holds (0: one
 * try of each); a put of another thread then finds its links held, as one
 * behind a slow writer does, and answers as its congestion control says. With
 * hold false, let go of it, from the thread that took it. A link that comes up
 * after the take is not held. The holding thread makes no send of its own on
 * the session meanwhile (a blocking put, a declaration would wait for its own
 * hold), and a read or a step it makes of the session reads nothing; its close
 * of the session lets go of the hold first. Z_OK;
 * ZEXT_ERR_GENERIC when a link was not taken in time, none then held;
 * Z_EINVAL for a take while a hold is held, a let go with none held or
 * from another thread; ZEXT_ERR_SESSION_CLOSED; ZEXT_ERR_UNSUPPORTED where the
 * engine keeps no such hold (the tokio engine, a build without
 * Z_FEATURE_MULTI_THREAD); ZEXT_ERR_NULL for a NULL session. The hold is kept
 * by a build with transmit-hold and Z_FEATURE_MULTI_THREAD.
 * Requires: testing-doors. Experimental. */
ZEXT_API z_result_t ZEXT_CALL
zext_session_hold_transmit(const z_loaned_session_t *session, bool hold,
                           uint32_t timeout_ms);

#endif /* ZEXT_FEATURE_TESTING_DOORS */

typedef z_result_t (ZEXT_CALL *zext_pfn_session_hold_transmit_t)(
    const z_loaned_session_t *session, bool hold, uint32_t timeout_ms);

#ifdef __cplusplus
}
#endif

#endif /* ZEXT_TESTING_H */

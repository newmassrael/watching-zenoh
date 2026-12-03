/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/errors.h -- the result codes the doors answer, by name.
 *
 * A door answers a z_result_t: Z_OK (0), a positive code where its text says
 * so (zenoh-pico's Z_CHANNEL_DISCONNECTED, Z_CHANNEL_NODATA), or a negative
 * one. Every code a door's text names is defined by name in zenoh-pico's
 * header or here. This library's own codes lie outside zenoh-pico's range
 * (-128 to -65), so a later zenoh-pico code cannot take them.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_ERRORS_H
#define INCLUDE_ZEXT_ERRORS_H

/* ---- zenoh-pico's codes, by a public name -------------------------------- */

/* The codes of zenoh-pico's (utils/result.h) that a door here answers and
 * that zenoh-pico's header names only as reserved enumerators (_Z_ERR_*),
 * each with zenoh-pico's value. Z_OK, Z_CHANNEL_DISCONNECTED, Z_CHANNEL_NODATA
 * and Z_EINVAL are zenoh-pico's public names and are used as they are. */
#define ZEXT_ERR_GENERIC (-128) /* _Z_ERR_GENERIC */
#define ZEXT_ERR_NULL (-127) /* _Z_ERR_NULL */
#define ZEXT_ERR_TRANSPORT_NOT_AVAILABLE (-103) /* _Z_ERR_TRANSPORT_NOT_AVAILABLE */
#define ZEXT_ERR_TRANSPORT_TX_FAILED (-100) /* _Z_ERR_TRANSPORT_TX_FAILED */
#define ZEXT_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN (-92) /* _Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN */
#define ZEXT_ERR_CONFIG_INVALID_VALUE (-89) /* _Z_ERR_CONFIG_INVALID_VALUE */
#define ZEXT_ERR_SYSTEM_OUT_OF_MEMORY (-78) /* _Z_ERR_SYSTEM_OUT_OF_MEMORY */
#define ZEXT_ERR_OVERFLOW (-74) /* _Z_ERR_OVERFLOW */
#define ZEXT_ERR_SESSION_CLOSED (-73) /* _Z_ERR_SESSION_CLOSED */
#define ZEXT_ERR_TIMESTAMP_GENERATION_FAILED (-68) /* _Z_ERR_TIMESTAMP_GENERATION_FAILED */

/* ---- This library's own codes ------------------------------------------ */

/* An argument that is not NULL and that the door cannot use: a value out of
 * its range, text it cannot read, a handle in a state the call cannot take.
 * zenoh-pico's own doors answer Z_EINVAL (-75) for that; the doors that
 * answer this code say so. */
#define ZEXT_ERR_INVALID (-1)

/* What the build, its policy or the session's engine does not do, and what
 * a closed key set, a scout or an open refuses. */
#define ZEXT_ERR_POLICY_OFF (-2)  /* the build's policy does not allow what
                                       the call states; nothing was sent */
#define ZEXT_ERR_UNSUPPORTED (-3) /* the session's engine, or this build, does
                                       not do what the call asks; nothing was
                                       declared or sent */
/* A declaration refused by a closed key set (key-set = closed): the key is
 * not one of the image's set (zext_config_key_set), or the image declares no
 * entity of this kind on it. Nothing was declared or told. */
#define ZEXT_ERR_KEY_OUTSIDE_SET (-31)
#define ZEXT_ERR_KEY_ROLE_UNDECLARED (-32)
#define ZEXT_ERR_SCOUT_REENTERED (-25) /* z_scout, or a z_open that scouts,
                                            asked from inside a scout's callback
                                            on the cooperative engine: refused
                                            at once, nothing was sent */
#define ZEXT_ERR_NO_OWNED_ADDRESS (-30) /* z_open: the zid is to be derived
                                             from the node's own address and
                                             the config states no
                                             zext/owned-address, no listener
                                             and no zid; nothing was dialled */

/* The step of a session the program runs on its own cycle (session.h, the
 * periodic run API). */
#define ZEXT_ERR_READ_TASK_RUNS (-26) /* the session's read task runs and
                                           steps it: nothing was read */

/* THE DRIVE OF A SESSION (session.h). */
#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1
#define ZEXT_ERR_APP_DRIVEN (-27)       /* no read task drives this session */
#define ZEXT_ERR_NOT_DRIVE_THREAD (-28) /* not the session's drive thread */
#define ZEXT_ERR_STEP_REENTERED (-29)   /* a step inside a step or a transport
                                           call */
#endif

/* What the program's calls into its transport (transport.h) return beyond
 * Z_OK, ZEXT_ERR_NULL and Z_EINVAL (-75). */
#define ZEXT_ERR_LINK_UNKNOWN (-4)  /* the transport holds no such link: it
                                         never gave the handle, or the session
                                         let the link go and the program's
                                         close of it returned */
#define ZEXT_ERR_LINK_NOT_OPEN (-5) /* not up yet: bytes or an accept before
                                         CONNECTED */
#define ZEXT_ERR_LINK_CLOSED (-6)   /* closing or closed, and still held:
                                         nothing taken */
#define ZEXT_ERR_LINK_KIND (-7)     /* not for this kind of link: bytes on a
                                         listener, an accept on a stream */
#define ZEXT_ERR_LINK_FULL (-8)     /* the link queues its bound: nothing
                                         taken, hand it in again after
                                         drained */

/* The doors of a catalog message's payload (payload.h). */
#define ZEXT_ERR_PAYLOAD_PATH (-20)   /* the path names no field the payload
                                           addresses */
#define ZEXT_ERR_PAYLOAD_TYPE (-21)   /* a value of another type than the
                                           field's, or read as another */
#define ZEXT_ERR_PAYLOAD_RANGE (-22)  /* a value the field (or the reader)
                                           cannot hold, or an index past the
                                           end of its list */
#define ZEXT_ERR_PAYLOAD_ABSENT (-23) /* not set: a field with presence, a
                                           field of an absent message, a
                                           required field of an encoding */
#define ZEXT_ERR_PAYLOAD_WIRE (-24)   /* the bytes are not a message of the
                                           schema; the payload is as it was */

#endif /* INCLUDE_ZEXT_ERRORS_H */

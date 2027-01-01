/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/errors.h -- the result codes the functions answer, by name.
 *
 * A function answers a z_result_t: Z_OK (0), a positive code where its text
 * says so (zenoh-pico's Z_CHANNEL_DISCONNECTED, Z_CHANNEL_NODATA), or a
 * negative one. Every code a function can answer has a public name:
 * zenoh-pico's own (Z_OK, Z_EINVAL,
 * Z_ETIMEDOUT, Z_ERR_CANCELLED, ...) or one of this table. The text of a
 * function names codes only by those names.
 *
 * An argument a function cannot use is Z_EINVAL (-75), zenoh-pico's code for
 * it, whatever the function: a value out of its range, text it cannot read,
 * an identifier that names nothing the library gave or declares, an object in
 * a state the call cannot take, storage too short for what is laid in it, or a
 * number no constant of its type names. ZEXT_ERR_UNSUPPORTED (-10) is for what a
 * program may well mean and this library lacks: a value it names that this build
 * does not carry, a bit it does not name, a reserved byte that is not zero.
 *
 * The table is one and holds under every build: a code a function of one
 * build answers is named in every build, since a function that forwards to
 * another answers what that one does.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_ERRORS_H
#define INCLUDE_ZEXT_ERRORS_H

/* ---- zenoh-pico's codes, by a public name -------------------------------- */

/* The codes of zenoh-pico (zenoh-pico/utils/result.h) that this library
 * answers and that zenoh-pico names only as reserved enumerators (_Z_ERR_*),
 * each with zenoh-pico's value. A function that forwards to an upstream call
 * answers what that call answers, so every such code the library answers has
 * its name here. Z_OK, Z_CHANNEL_DISCONNECTED, Z_CHANNEL_NODATA, Z_EINVAL,
 * Z_ETIMEDOUT and Z_ERR_CANCELLED are zenoh-pico's public names and are used
 * as they are. Since revision
 * @abi-revision(pico-open-codes), z_open answers a dialled handshake that
 * did not complete as zenoh-pico's open does: ZEXT_ERR_MESSAGE_UNEXPECTED
 * when the far end answered out of step (a Close where its answer should
 * come, as a node answers that refuses the link),
 * ZEXT_ERR_TRANSPORT_RX_FAILED when the link was lost first and
 * ZEXT_ERR_TRANSPORT_RX_DURATION_EXPIRED when no answer came within the
 * open's bound. Since revision @abi-revision(tb1-reader-codes), the
 * payload reader's seek and the deserializers answer as zenoh-pico's do:
 * ZEXT_ERR_DID_NOT_READ for a read or a seek past the bytes, Z_EDESERIALIZE
 * for a payload that is not one value of its type, and
 * ZEXT_ERR_MESSAGE_DESERIALIZATION_FAILED for a length that does not decode.
 * z_open answers ZEXT_ERR_TRANSPORT_OPEN_SN_RESOLUTION, named here since
 * revision @abi-revision(open-sizes-code), when the far end's answer states a
 * resolution or a batch size larger than the ones it was asked for.
 * On a closed session a subscriber's, a queryable's or a token's declaration
 * answers ZEXT_ERR_SESSION_CLOSED, and a matching listener's, a publisher's or
 * a querier's, with a handle or in the background, ZEXT_ERR_GENERIC, as
 * zenoh-pico's do.
 * @arm(multi-threaded)
 * What the system refuses of a mutex, a condvar or a task has one code on
 * every host, where zenoh-pico's differ between Windows and a POSIX host:
 * ZEXT_ERR_SYSTEM_GENERIC for z_mutex_try_lock of a mutex already held, for
 * a z_condvar_wait or z_condvar_wait_until the system failed (Z_ETIMEDOUT is
 * the deadline), and for a refused z_task_join or z_task_detach;
 * ZEXT_ERR_SYSTEM_TASK_FAILED for a thread the system did not give, whichever
 * function asked for it: z_task_init, zp_start_read_task, a z_open that starts
 * the read task, and each function of this header that starts a task.
 * On Windows the attr of z_task_init is not read: zenoh-pico's z_task_attr_t
 * is a void * there, with no place for a stack size, and a task takes the
 * stack the program's own executable states.
 * @arm-end
 */
#define ZEXT_ERR_GENERIC (-128)                   /* _Z_ERR_GENERIC */
#define ZEXT_ERR_NULL (-127)                      /* _Z_ERR_NULL */
#define ZEXT_ERR_FAILED_TO_SPAWN_TASK (-121)      /* _Z_ERR_FAILED_TO_SPAWN_TASK */
#define ZEXT_ERR_TRANSPORT_RX_DURATION_EXPIRED (-120)
                                      /* _Z_ERR_TRANSPORT_RX_DURATION_EXPIRED */
#define ZEXT_ERR_MESSAGE_DESERIALIZATION_FAILED (-119)
                                     /* _Z_ERR_MESSAGE_DESERIALIZATION_FAILED */
#define ZEXT_ERR_MESSAGE_UNEXPECTED (-117)        /* _Z_ERR_MESSAGE_UNEXPECTED */
#define ZEXT_ERR_ENTITY_UNKNOWN (-110)            /* _Z_ERR_ENTITY_UNKNOWN */
#define ZEXT_ERR_KEYEXPR_NOT_MATCH (-108)         /* _Z_ERR_KEYEXPR_NOT_MATCH */
#define ZEXT_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY (-104)
                                /* _Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY */
#define ZEXT_ERR_TRANSPORT_NOT_AVAILABLE (-103)   /* _Z_ERR_TRANSPORT_NOT_AVAILABLE */
#define ZEXT_ERR_TRANSPORT_OPEN_FAILED (-102)     /* _Z_ERR_TRANSPORT_OPEN_FAILED */
#define ZEXT_ERR_TRANSPORT_OPEN_SN_RESOLUTION (-101)
                                      /* _Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION */
#define ZEXT_ERR_TRANSPORT_TX_FAILED (-100)       /* _Z_ERR_TRANSPORT_TX_FAILED */
#define ZEXT_ERR_TRANSPORT_RX_FAILED (-99)        /* _Z_ERR_TRANSPORT_RX_FAILED */
#define ZEXT_ERR_TRANSPORT_NOT_ENOUGH_BYTES (-97)
                                        /* _Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES */
#define ZEXT_ERR_CONFIG_FAILED_INSERT (-95)       /* _Z_ERR_CONFIG_FAILED_INSERT */
#define ZEXT_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN (-92)
                                      /* _Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN */
#define ZEXT_ERR_CONFIG_LOCATOR_INVALID (-91)     /* _Z_ERR_CONFIG_LOCATOR_INVALID */
#define ZEXT_ERR_CONFIG_INVALID_MODE (-90)        /* _Z_ERR_CONFIG_INVALID_MODE */
#define ZEXT_ERR_CONFIG_INVALID_VALUE (-89)       /* _Z_ERR_CONFIG_INVALID_VALUE */
#define ZEXT_ERR_SCOUT_NO_RESULTS (-87)           /* _Z_ERR_SCOUT_NO_RESULTS */
#define ZEXT_ERR_SYSTEM_GENERIC (-80)             /* _Z_ERR_SYSTEM_GENERIC */
#define ZEXT_ERR_SYSTEM_TASK_FAILED (-79)         /* _Z_ERR_SYSTEM_TASK_FAILED */
#define ZEXT_ERR_SYSTEM_OUT_OF_MEMORY (-78)       /* _Z_ERR_SYSTEM_OUT_OF_MEMORY */
#define ZEXT_ERR_DID_NOT_READ (-76)               /* _Z_ERR_DID_NOT_READ */
#define ZEXT_ERR_OVERFLOW (-74)                   /* _Z_ERR_OVERFLOW */
#define ZEXT_ERR_SESSION_CLOSED (-73)             /* _Z_ERR_SESSION_CLOSED */
#define ZEXT_ERR_KEYEXPR_DECLARED_ON_ANOTHER_SESSION (-70)
                                /* _Z_ERR_KEYEXPR_DECLARED_ON_ANOTHER_SESSION */
#define ZEXT_ERR_TIMESTAMP_GENERATION_FAILED (-68)
                                        /* _Z_ERR_TIMESTAMP_GENERATION_FAILED */

/* ---- This library's own codes ------------------------------------------ */

/* They lie in -64 to -9, apart from zenoh-pico's: its result codes run from
 * -128 to -65 (the _z_res_t of zenoh-pico/utils/result.h), and -8 to -1 are
 * its key expression canon statuses (zp_keyexpr_canon_status_t of
 * zenoh-pico/api/constants.h), which z_keyexpr_is_canon and the canonizing
 * functions answer as a z_result_t. A code above 0 of this library's own lies
 * from 64 up; zenoh-pico's are Z_CHANNEL_DISCONNECTED and Z_CHANNEL_NODATA.
 *
 * Each domain holds a band, and a new code takes the next free value of one of
 * its domain's bands. The bands help the reader and are no promise: a domain
 * whose bands are full goes on from any free value, so a program tells the
 * codes apart by their names and never by their bands:
 *
 *     -1 to  -8   zenoh-pico's key expression canon statuses; never a code here
 *     -9 to -16   what any function answers
 *    -17 to -24   a session's open, scout, drive and step (session.h, config.h)
 *    -25 to -32   the program's transport (transport.h)
 *    -33 to -40   a closed key set (routing.h)
 *    -41 to -48   a catalog message's payload (payload.h)
 *    -49 to -52   the library's log (node.h)
 *    -53 to -56   a session's open, scout, drive and step, continued
 *    -57 to -60   the process's instruments (node.h)
 *    -61 to -64   what any function answers, continued
 */

/* ---- -9 to -16: what any function answers ------------------------------ */

#define ZEXT_ERR_POLICY_OFF (-9)   /* the build's policy does not allow what
                                      the call states; nothing was sent */
#define ZEXT_ERR_UNSUPPORTED (-10) /* the library, or this build of it, does
                                      not do what the call asks; nothing was
                                      declared or sent */
#define ZEXT_ERR_NOT_FOUND (-11)   /* a look-up found nothing: no message of
                                      the catalog under the key, id or name;
                                      no node of the link a message came over;
                                      no encoding a publisher was declared
                                      with. Nothing was written */
#define ZEXT_ERR_BUSY (-12)        /* what the call changes is in use: another
                                      thread changes it, or a write is still
                                      sent with it. Nothing was changed; the
                                      same call is taken once that is over.
                                      And a write that states a retry: no link
                                      had room for it on any pass. And a
                                      declaration: the session has room for it
                                      once a peer is told that an entity
                                      undeclared before it went, which it
                                      waits for only where more entities were
                                      undeclared, beside a link that takes
                                      nothing, than its tables had places
                                      idle; nothing is lost, and the same
                                      call is taken later */
#define ZEXT_ERR_SESSION_CLOSING (-13) /* zext_close with
                                      ZEXT_CLOSE_STAY_CLOSING and a
                                      timeout_ms: the session's threads and
                                      callbacks had not ended by the close's
                                      deadline. The session stays closing;
                                      the same call goes on */
#define ZEXT_ERR_SEND_NOT_TOLD (-14)  /* zext_session_send_wait: a receiver does
                                      not tell what the wait asks. Nothing was
                                      waited for */
#define ZEXT_ERR_SEND_LOST (-15)   /* zext_session_send_wait: something that was
                                      sent was lost since the program last
                                      looked */
#define ZEXT_ERR_SEND_NOT_YET (-16) /* zext_session_send_wait: some of what was
                                      sent did not get as far as asked in the
                                      time given. It stays where it is and may
                                      get there yet */

/* ---- -17 to -24: a session's open, scout, drive and step ---------------- */

#define ZEXT_ERR_SCOUT_REENTERED (-17)  /* answered by no function: each scout's
                                           window lies in storage lent for its
                                           call; kept so a program naming it
                                           builds */
#define ZEXT_ERR_READ_TASK_RUNS (-18)   /* zext_session_step: the session's
                                           read task runs and steps it:
                                           nothing was read. A library that
                                           starts no read task answers it
                                           never */
#define ZEXT_ERR_APP_DRIVEN (-19)       /* no read task drives this session */
#define ZEXT_ERR_NOT_DRIVE_THREAD (-20) /* not the session's drive thread */
#define ZEXT_ERR_STEP_REENTERED (-21)   /* a step inside a step or a transport
                                           call */
#define ZEXT_ERR_NO_OWNED_ADDRESS (-22) /* z_open: the zid is to be derived
                                           from the node's own address and the
                                           config states no
                                           zext/owned-address, no listener and
                                           no zid; nothing was dialled */
#define ZEXT_ERR_CLOSE_PENDING (-23)    /* zext_close with
                                           ZEXT_CLOSE_PENDING_REFUSE: a get
                                           still waits for its end or a query
                                           for its Final; the session was not
                                           closed */
#define ZEXT_ERR_SESSION_NOT_STARTED (-24) /* a read task, a put, a delete,
                                              a publisher's put or delete or
                                              a get asked of a session
                                              opened prepared
                                              (ZEXT_OPEN_START_LATER) before
                                              zext_session_start: nothing was
                                              started, read or sent */

/* ---- -25 to -32: the program's transport -------------------------------- */

/* What the program's calls into its transport (transport.h) return beyond
 * Z_OK, ZEXT_ERR_NULL and Z_EINVAL. */
#define ZEXT_ERR_LINK_UNKNOWN (-25)  /* the transport holds no such link: it
                                        never gave the handle, or the session
                                        let the link go and the program's
                                        close of it returned */
#define ZEXT_ERR_LINK_NOT_OPEN (-26) /* not up yet: bytes or an accept before
                                        CONNECTED */
#define ZEXT_ERR_LINK_CLOSED (-27)   /* closing or closed, and still held:
                                        nothing taken */
#define ZEXT_ERR_LINK_KIND (-28)     /* not for this kind of link: bytes on a
                                        listener, an accept on a stream */
#define ZEXT_ERR_LINK_FULL (-29)     /* the link queues its bound: nothing
                                        taken, hand it in again after
                                        drained */

/* What z_open returns for two groups of the session on one port whose datagrams
 * its links cannot tell apart. Nothing is bound, dialled or joined, whatever
 * the session is told to go on without: each group would hear the other.
 *
 * Told apart are two groups of different addresses, and one address joined on
 * two interfaces: on Linux, Android and Windows, and in a library with the
 * group-shared-port capability on macOS. Over the program's transport it is
 * what the transport's table states (transport.h): ZEXT_DATAGRAM_FACT_DESTINATION for different
 * addresses, and ZEXT_DATAGRAM_FACT_INTERFACE with it for one address on two
 * interfaces.
 * Never told apart: one address, a group's own or in its #join= list, where a
 * locator names no #iface=, both name one, one names it by a name and the
 * other by an address, or either leaves it to the library (#iface=auto, in a
 * library with the group-interface-auto capability). */
#define ZEXT_ERR_GROUP_DESTINATION_UNKNOWN (-31)

/* ---- -33 to -40: a closed key set --------------------------------------- */

/* A declaration refused by a closed key set (key-set = closed): the key is
 * not one of the image's set (zext_config_set_key_set), or the image declares no
 * entity of this kind on it. Nothing was declared or told. */
#define ZEXT_ERR_KEY_OUTSIDE_SET (-33)
#define ZEXT_ERR_KEY_ROLE_UNDECLARED (-34)

/* ---- -41 to -48: a catalog message's payload ---------------------------- */

/* The functions of a catalog message's payload (payload.h). */
#define ZEXT_ERR_PAYLOAD_PATH (-41)   /* the path names no field the payload
                                         addresses */
#define ZEXT_ERR_PAYLOAD_TYPE (-42)   /* a value of another type than the
                                         field's, or read as another */
#define ZEXT_ERR_PAYLOAD_RANGE (-43)  /* a value the field (or the reader)
                                         cannot hold, or an index past the
                                         end of its list */
#define ZEXT_ERR_PAYLOAD_ABSENT (-44) /* not set: a field with presence, a
                                         field of an absent message, a
                                         required field of an encoding */
#define ZEXT_ERR_PAYLOAD_WIRE (-45)   /* the bytes are not a message of the
                                         schema; the payload is as it was */

/* ---- -49 to -52: the library's log -------------------------------------- */

/* The functions of the library's log (node.h). */
#define ZEXT_ERR_LOG_REENTERED (-49) /* called from inside the program's sink,
                                        its write or its drop: nothing
                                        changed */

/* ---- -53 to -56: a session's open, scout, drive and step, continued ----- */

/* zext_open_named and zext_open_from_named (behaviours.h): the config asks for
 * a behaviour the program did not name. zext_open_refused_t says which. Nothing
 * was bound, dialled or joined. */
#define ZEXT_ERR_BEHAVIOUR_UNNAMED (-53)

/* ---- -57 to -60: the process's instruments ------------------------------ */

/* The functions of the event log and of the clock registry (node.h), which the
 * process's first object opens over the block it reserves, and
 * zext_object_pool_release lets go with it. */
#define ZEXT_ERR_PROCESS_NOT_OPEN (-57) /* no first object has opened them:
                                           nothing was written or read */
#define ZEXT_ERR_PROCESS_RELEASED (-58) /* the block was given back and no first
                                           object has opened them since:
                                           nothing was written or read */

#endif /* INCLUDE_ZEXT_ERRORS_H */

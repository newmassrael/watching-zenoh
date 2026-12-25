/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * wz_conformance_ut.h: the upper tester of the zenoh conformance test suite, for a C program of
 * the implementation's API family.
 *
 * The library (wz-conformance-ut-c) holds the test management protocol's rules: the hello, the
 * sequence numbers, the handles, the reset and the compound procedures. The program supplies an
 * adapter, one C function per abstract service primitive, which calls the implementation and
 * answers with a result of the protocol:
 *
 *   0 ok, 1 unsupported, 2 invalid-argument, 3 unknown-handle, 4 timed-out, 5 failed,
 *   6 resources-exhausted.
 *
 * A primitive the program leaves NULL is answered unsupported and changes nothing. A function may
 * write why it failed into its detail, NUL-terminated. A function that makes an entity stores the
 * program's own pointer for it, which the library hands back to every later call on the entity and
 * to release. A function that ends an entity is given the place of that pointer: when it answers
 * anything but ok the entity stays under its handle, unless the function wrote NULL there because
 * the entity is over all the same, as after an undeclaration that failed and took it. Texts the
 * library passes are NUL-terminated and live for the call; byte strings are a pointer and a
 * length, the pointer NULL when the field is absent. An optional number the library passes is -1
 * when absent.
 *
 * The program's callbacks report what the implementation did through the wzut_observe_* functions,
 * from any thread: each only stamps it and queues it, and the library's thread sends it.
 */

#ifndef WZ_CONFORMANCE_UT_H
#define WZ_CONFORMANCE_UT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* The kinds of entity, as release is told them. */
#define WZUT_SESSION ((uint8_t)0)
#define WZUT_KEYEXPR ((uint8_t)1)
#define WZUT_PUBLISHER ((uint8_t)2)
#define WZUT_SUBSCRIBER ((uint8_t)3)
#define WZUT_QUERYABLE ((uint8_t)4)
#define WZUT_QUERY ((uint8_t)5)
#define WZUT_GET ((uint8_t)6)
#define WZUT_TOKEN ((uint8_t)7)

/* Where the program's callbacks report to; the library's, for the life of wzut_serve. */
typedef struct wzut_observer wzut_observer;

typedef struct {
    const uint8_t *data;
    size_t len;
} wzut_bytes;

typedef struct {
    char text[256];
} wzut_detail;

/* mode: 0 client, 1 peer, 2 router; max_message_size: the longest message the session rejoins from
 * fragments, in bytes. */
typedef struct {
    uint8_t mode;
    const char *connect_to;
    const char *listen_on;
    int64_t max_message_size;
} wzut_session_open;

/* congestion: 0 drop, 1 block; reliability: 0 reliable, 1 best effort; express: 0 or 1;
 * advanced: 1 for the advanced publisher of zenoh's extensions, with none of its options. */
typedef struct {
    const char *keyexpr;
    int32_t priority;
    int8_t congestion;
    int8_t express;
    int8_t reliability;
    int8_t advanced;
} wzut_publisher_declare;

/* A timestamp is there where timestamp_id has data: its NTP64 time, and the id of the node that
 * stamped it, 1 to 16 bytes in the order of the wire, the last not 0. */
typedef struct {
    wzut_bytes payload;
    const char *encoding;
    wzut_bytes attachment;
    uint64_t timestamp_time;
    wzut_bytes timestamp_id;
} wzut_publisher_put;

/* The timestamp as a put's. */
typedef struct {
    wzut_bytes attachment;
    uint64_t timestamp_time;
    wzut_bytes timestamp_id;
} wzut_publisher_delete;

typedef struct {
    const char *keyexpr;
    wzut_bytes payload;
    const char *encoding;
    wzut_bytes attachment;
    int32_t priority;
    int8_t congestion;
    int8_t express;
} wzut_session_put;

/* locality: 0 any, 1 session-local, 2 remote. */
typedef struct {
    const char *keyexpr;
    int8_t locality;
} wzut_subscriber_declare;

typedef struct {
    const char *keyexpr;
    int8_t complete;
} wzut_queryable_declare;

/* sample_kind: 0 put, 1 delete, whose payload is empty; an error has neither it nor an
 * attachment. */
typedef struct {
    const char *keyexpr;
    wzut_bytes payload;
    int8_t is_error;
    int8_t sample_kind;
    wzut_bytes attachment;
} wzut_query_reply;

/* target: 0 best matching, 1 all, 2 all complete; consolidation: 0 auto, 1 none, 2 monotonic,
 * 3 latest. */
typedef struct {
    const char *selector;
    int8_t target;
    int8_t consolidation;
    int64_t query_timeout_ms;
    wzut_bytes payload;
} wzut_get;

typedef struct {
    void *context;
    int (*session_open)(void *context, wzut_observer *observer, uint64_t handle,
                        const wzut_session_open *request, void **session, wzut_detail *detail);
    int (*session_close)(void *context, void **session, wzut_detail *detail);
    /* Writes at most 16 bytes of the zenoh id and their count. */
    int (*session_zid)(void *context, void *session, uint8_t zid[16], size_t *zid_len,
                       wzut_detail *detail);
    /* Writes a timestamp the implementation made of the session's clock: its NTP64 time, and at
     * most 16 bytes of its node's id and their count. */
    int (*timestamp_new)(void *context, void *session, uint64_t *time, uint8_t id[16],
                         size_t *id_len, wzut_detail *detail);
    int (*keyexpr_declare)(void *context, void *session, const char *keyexpr, void **keyexpr_out,
                           wzut_detail *detail);
    int (*keyexpr_undeclare)(void *context, void **keyexpr, wzut_detail *detail);
    int (*publisher_declare)(void *context, void *session, const wzut_publisher_declare *request,
                             void **publisher, wzut_detail *detail);
    int (*publisher_undeclare)(void *context, void **publisher, wzut_detail *detail);
    int (*publisher_put)(void *context, void *publisher, const wzut_publisher_put *request,
                         wzut_detail *detail);
    int (*publisher_delete)(void *context, void *publisher, const wzut_publisher_delete *request,
                            wzut_detail *detail);
    int (*session_put)(void *context, void *session, const wzut_session_put *request,
                       wzut_detail *detail);
    int (*session_delete)(void *context, void *session, const char *keyexpr, wzut_detail *detail);
    /* A subscriber reports each sample with wzut_observe_sample under handle. */
    int (*subscriber_declare)(void *context, void *session, wzut_observer *observer,
                              uint64_t handle, const wzut_subscriber_declare *request,
                              void **subscriber, wzut_detail *detail);
    int (*subscriber_undeclare)(void *context, void **subscriber, wzut_detail *detail);
    /* A queryable reports each query with wzut_observe_query under handle. */
    int (*queryable_declare)(void *context, void *session, wzut_observer *observer,
                             uint64_t handle, const wzut_queryable_declare *request,
                             void **queryable, wzut_detail *detail);
    int (*queryable_undeclare)(void *context, void **queryable, wzut_detail *detail);
    int (*query_reply)(void *context, void *query, const wzut_query_reply *request,
                       wzut_detail *detail);
    /* Ends the query with its final reply. */
    int (*query_end)(void *context, void **query, wzut_detail *detail);
    /* A get reports each reply with wzut_observe_reply and its end with wzut_observe_reply_end,
     * under handle. */
    int (*get)(void *context, void *session, wzut_observer *observer, uint64_t handle,
               const wzut_get *request, void **get, wzut_detail *detail);
    int (*token_declare)(void *context, void *session, const char *keyexpr, void **token,
                         wzut_detail *detail);
    int (*token_undeclare)(void *context, void **token, wzut_detail *detail);
    /* Returns an entity a reset or a new hello takes back; never NULL. A session is returned before
     * what was made on it. */
    void (*release)(void *context, uint8_t kind, void *entity);
} wzut_adapter;

/* What the upper tester says of itself in a hello-reply: the implementation, as its builder names
 * it; the ABI it is called through, and the digest of its conformance statement, NULL when none;
 * and whether the library linked is the build that statement describes. */
typedef struct {
    const char *implementation;
    const char *abi;
    const char *statement_digest;
    bool statement_holds;
} wzut_identity;

/* sample_kind: 0 put, 1 delete; priority -1 when the implementation gives none. An absent
 * encoding or attachment has a NULL data, and so has the timestamp_id of a sample with no timestamp;
 * the zeros an API fills an id's width with may stand at the end of one. */
typedef struct {
    uint8_t sample_kind;
    wzut_bytes keyexpr;
    wzut_bytes payload;
    wzut_bytes encoding;
    wzut_bytes attachment;
    uint64_t timestamp_time;
    wzut_bytes timestamp_id;
    int32_t priority;
} wzut_sample;

void wzut_observe_sample(wzut_observer *observer, uint64_t subscriber, const wzut_sample *sample);
/* query is the program's own entity for the query (a clone it keeps), handed to query_reply,
 * query_end and release. False: the library did not keep it, and the program releases it. */
bool wzut_observe_query(wzut_observer *observer, uint64_t queryable, void *query,
                        wzut_bytes selector, wzut_bytes payload);
/* keyexpr's data is NULL when the reply names none. */
void wzut_observe_reply(wzut_observer *observer, uint64_t get, wzut_bytes keyexpr,
                        wzut_bytes payload, bool is_error);
void wzut_observe_reply_end(wzut_observer *observer, uint64_t get);

/* Listens on listen_address (host:port, an interface other than the one under test; or "-", the
 * listening socket the program was started with as its standard input), takes one connection of
 * the lower tester and answers it with adapter until the lower tester closes it, the callbacks'
 * queue holding queue_capacity observations. Returns 0 when the lower tester closed the
 * connection; -1, with why on stderr, when an argument is refused or the connection failed.
 * Every entity is released before it returns. */
int wzut_serve(const wzut_adapter *adapter, const wzut_identity *identity,
               const char *listen_address, size_t queue_capacity);

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif /* WZ_CONFORMANCE_UT_H */

/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * The upper tester of the zenoh conformance test suite above an implementation of zenoh-pico's C
 * API: a zenoh-pico program, compiled against zenoh-pico's own headers for the build under test and
 * linked against that build's library (a wz pico-ABI library or zenoh-pico itself), with the
 * protocol's rules from wz-conformance-ut-c (wz_conformance_ut.h).
 *
 *   ut_pico <tmp-listen-address> <implementation> [<statement-digest>]
 *
 * It listens for the lower tester's TMP connection on <tmp-listen-address> (host:port, an
 * interface other than the test link's, or "-" for the listening socket that is its standard
 * input) and serves it until the lower tester closes it. Each function maps one abstract service
 * primitive to the pico calls a pico program makes for it, and answers a field the pico API has no
 * place for with unsupported, naming the field.
 *
 * pico's undeclarations take their entity whatever they answer, so an undeclaration that fails
 * leaves no entity: it answers failed, and its handle is gone.
 */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <zenoh-pico.h>

#include "wz_conformance_ut.h"

#define UT_OK 0
#define UT_UNSUPPORTED 1
#define UT_INVALID_ARGUMENT 2
#define UT_FAILED 5
#define UT_RESOURCES_EXHAUSTED 6

/* The observations queued at once before the lower tester is told how many were lost. */
#define UT_QUEUE_CAPACITY 4096

static int say(wzut_detail *detail, int result, const char *what, z_result_t code) {
    snprintf(detail->text, sizeof detail->text, "%s: %d", what, (int)code);
    return result;
}

static int refuse(wzut_detail *detail, int result, const char *why) {
    snprintf(detail->text, sizeof detail->text, "%s", why);
    return result;
}

/* ------------------------------------------------------------------ entities */

/* A session, and how many hold this memory: the session itself while it is open, and every key
 * expression declared on it, which its undeclaration names the session for. */
typedef struct {
    z_owned_session_t session;
    bool open;
    size_t holders;
} ut_session;

typedef struct {
    z_owned_keyexpr_t keyexpr;
    ut_session *session;
} ut_keyexpr;

/* What a callback of a subscriber, a queryable or a get reports under: owned by its closure. */
typedef struct {
    wzut_observer *observer;
    uint64_t handle;
} ut_reporter;

#if Z_FEATURE_SUBSCRIPTION == 1 || Z_FEATURE_QUERYABLE == 1 || Z_FEATURE_QUERY == 1
static wzut_bytes no_bytes(void) {
    wzut_bytes none = {NULL, 0};
    return none;
}

static wzut_bytes view_of(const z_loaned_string_t *s) {
    wzut_bytes bytes = {(const uint8_t *)z_string_data(s), z_string_len(s)};
    return bytes;
}
#endif

#if Z_FEATURE_PUBLICATION == 1 || Z_FEATURE_QUERYABLE == 1 || Z_FEATURE_QUERY == 1
static z_result_t copy_payload(z_owned_bytes_t *out, wzut_bytes bytes) {
    return z_bytes_copy_from_buf(out, bytes.data, bytes.len);
}
#endif

/* ------------------------------------------------------------------ session */

static int session_open(void *context, wzut_observer *observer, uint64_t handle,
                        const wzut_session_open *request, void **out, wzut_detail *detail) {
    (void)context;
    (void)observer;
    (void)handle;
#if Z_FEATURE_MULTI_THREAD != 1
    (void)request;
    (void)out;
    return refuse(detail, UT_UNSUPPORTED,
                  "a single-threaded build reads only when its program calls zp_read");
#else
    const char *mode;
    switch (request->mode) {
        case 0: mode = Z_CONFIG_MODE_CLIENT; break;
        case 1: mode = Z_CONFIG_MODE_PEER; break;
        default: return refuse(detail, UT_UNSUPPORTED, "the pico API opens no router");
    }
    z_owned_config_t config;
    z_result_t code = z_config_default(&config);
    if (code < 0) return say(detail, UT_FAILED, "z_config_default", code);
    code = zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, mode);
    if (code >= 0 && request->connect_to != NULL) {
        code = zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, request->connect_to);
    }
    if (code >= 0 && request->listen_on != NULL) {
        code = zp_config_insert(z_loan_mut(config), Z_CONFIG_LISTEN_KEY, request->listen_on);
    }
    if (code < 0) {
        z_drop(z_move(config));
        return say(detail, UT_INVALID_ARGUMENT, "zp_config_insert", code);
    }
    ut_session *made = malloc(sizeof *made);
    if (made == NULL) {
        z_drop(z_move(config));
        return refuse(detail, UT_RESOURCES_EXHAUSTED, "malloc");
    }
    code = z_open(&made->session, z_move(config), NULL);
    if (code < 0) {
        free(made);
        return say(detail, UT_FAILED, "z_open", code);
    }
    made->open = true;
    made->holders = 1;
    *out = made;
    return UT_OK;
#endif
}

static void session_let_go(ut_session *session) {
    if (--session->holders == 0) free(session);
}

/* The library's session goes with the close, not with the last holder: pico ends the link at the
 * drop. */
static void session_drop(ut_session *session) {
    z_drop(z_move(session->session));
    session->open = false;
    session_let_go(session);
}

static int session_close(void *context, void **entity, wzut_detail *detail) {
    (void)context;
    ut_session *session = *entity;
    z_result_t code = z_close(z_loan_mut(session->session), NULL);
    if (code < 0) return say(detail, UT_FAILED, "z_close", code);
    session_drop(session);
    *entity = NULL;
    return UT_OK;
}

static int session_zid(void *context, void *entity, uint8_t zid[16], size_t *zid_len,
                       wzut_detail *detail) {
    (void)context;
    (void)detail;
    ut_session *session = entity;
    z_id_t id = z_info_zid(z_loan(session->session));
    memcpy(zid, id.id, sizeof id.id);
    *zid_len = sizeof id.id;
    return UT_OK;
}

static int view(z_view_keyexpr_t *out, const char *keyexpr, wzut_detail *detail) {
    z_result_t code = z_view_keyexpr_from_str(out, keyexpr);
    return code < 0 ? say(detail, UT_INVALID_ARGUMENT, "z_view_keyexpr_from_str", code) : UT_OK;
}

static int keyexpr_declare(void *context, void *entity, const char *keyexpr, void **out,
                           wzut_detail *detail) {
    (void)context;
    ut_session *session = entity;
    z_view_keyexpr_t key;
    int result = view(&key, keyexpr, detail);
    if (result != UT_OK) return result;
    ut_keyexpr *made = malloc(sizeof *made);
    if (made == NULL) return refuse(detail, UT_RESOURCES_EXHAUSTED, "malloc");
    z_result_t code = z_declare_keyexpr(z_loan(session->session), &made->keyexpr, z_loan(key));
    if (code < 0) {
        free(made);
        return say(detail, UT_FAILED, "z_declare_keyexpr", code);
    }
    made->session = session;
    session->holders++;
    *out = made;
    return UT_OK;
}

static int keyexpr_undeclare(void *context, void **entity, wzut_detail *detail) {
    (void)context;
    ut_keyexpr *keyexpr = *entity;
    int result = UT_OK;
    if (keyexpr->session->open) {
        z_result_t code =
            z_undeclare_keyexpr(z_loan(keyexpr->session->session), z_move(keyexpr->keyexpr));
        if (code < 0) result = say(detail, UT_FAILED, "z_undeclare_keyexpr", code);
    } else {
        z_drop(z_move(keyexpr->keyexpr));
        result = refuse(detail, UT_FAILED, "the session is closed");
    }
    session_let_go(keyexpr->session);
    free(keyexpr);
    *entity = NULL;
    return result;
}

/* ---------------------------------------------------------------- publisher */

#if Z_FEATURE_PUBLICATION == 1
/* pico writes the priority it is given into the message's QoS byte unread, so one it does not name
 * would change the bits beside it. */
static int priority_check(int32_t priority, wzut_detail *detail) {
    if (priority < 0) return UT_OK;
    if (priority >= Z_PRIORITY_REAL_TIME && priority <= Z_PRIORITY_BACKGROUND) return UT_OK;
    return refuse(detail, UT_INVALID_ARGUMENT, "priority: the pico API has 1 to 7");
}

static int publisher_declare(void *context, void *entity, const wzut_publisher_declare *request,
                             void **out, wzut_detail *detail) {
    (void)context;
    ut_session *session = entity;
    z_view_keyexpr_t key;
    int result = view(&key, request->keyexpr, detail);
    if (result == UT_OK) result = priority_check(request->priority, detail);
    if (result != UT_OK) return result;
    z_publisher_options_t options;
    z_publisher_options_default(&options);
    if (request->priority >= 0) options.priority = (z_priority_t)request->priority;
    if (request->congestion >= 0) {
        options.congestion_control =
            request->congestion == 1 ? Z_CONGESTION_CONTROL_BLOCK : Z_CONGESTION_CONTROL_DROP;
    }
    if (request->express >= 0) options.is_express = request->express == 1;
    if (request->reliability >= 0) {
#ifdef Z_FEATURE_UNSTABLE_API
        options.reliability =
            request->reliability == 1 ? Z_RELIABILITY_BEST_EFFORT : Z_RELIABILITY_RELIABLE;
#else
        return refuse(detail, UT_UNSUPPORTED, "reliability: this build has no unstable API");
#endif
    }
    z_owned_publisher_t *made = malloc(sizeof *made);
    if (made == NULL) return refuse(detail, UT_RESOURCES_EXHAUSTED, "malloc");
    z_result_t code = z_declare_publisher(z_loan(session->session), made, z_loan(key), &options);
    if (code < 0) {
        free(made);
        return say(detail, UT_FAILED, "z_declare_publisher", code);
    }
    *out = made;
    return UT_OK;
}

static int publisher_undeclare(void *context, void **entity, wzut_detail *detail) {
    (void)context;
    z_owned_publisher_t *publisher = *entity;
    z_result_t code = z_undeclare_publisher(z_move(*publisher));
    free(publisher);
    *entity = NULL;
    return code < 0 ? say(detail, UT_FAILED, "z_undeclare_publisher", code) : UT_OK;
}

/* The encoding and the attachment of a put, owned until the put moves them. */
typedef struct {
    z_owned_encoding_t encoding;
    bool has_encoding;
    z_owned_bytes_t attachment;
    bool has_attachment;
} ut_extras;

static int extras_make(ut_extras *extras, const char *encoding, wzut_bytes attachment,
                       wzut_detail *detail) {
    extras->has_encoding = false;
    extras->has_attachment = false;
    if (encoding != NULL) {
        z_result_t code = z_encoding_from_str(&extras->encoding, encoding);
        if (code < 0) return say(detail, UT_INVALID_ARGUMENT, "z_encoding_from_str", code);
        extras->has_encoding = true;
    }
    if (attachment.data != NULL) {
        z_result_t code = copy_payload(&extras->attachment, attachment);
        if (code < 0) {
            if (extras->has_encoding) z_drop(z_move(extras->encoding));
            return say(detail, UT_RESOURCES_EXHAUSTED, "z_bytes_copy_from_buf", code);
        }
        extras->has_attachment = true;
    }
    return UT_OK;
}

static int publisher_put(void *context, void *entity, const wzut_publisher_put *request,
                         wzut_detail *detail) {
    (void)context;
    z_owned_publisher_t *publisher = entity;
    if (request->timestamp_id.data != NULL) {
        return refuse(detail, UT_UNSUPPORTED,
                      "timestamp-time: the pico API makes a timestamp of its session alone");
    }
    ut_extras extras;
    int result = extras_make(&extras, request->encoding, request->attachment, detail);
    if (result != UT_OK) return result;
    z_owned_bytes_t payload;
    z_result_t code = copy_payload(&payload, request->payload);
    if (code < 0) {
        if (extras.has_encoding) z_drop(z_move(extras.encoding));
        if (extras.has_attachment) z_drop(z_move(extras.attachment));
        return say(detail, UT_RESOURCES_EXHAUSTED, "z_bytes_copy_from_buf", code);
    }
    z_publisher_put_options_t options;
    z_publisher_put_options_default(&options);
    if (extras.has_encoding) options.encoding = z_move(extras.encoding);
    if (extras.has_attachment) options.attachment = z_move(extras.attachment);
    code = z_publisher_put(z_loan(*publisher), z_move(payload), &options);
    return code < 0 ? say(detail, UT_FAILED, "z_publisher_put", code) : UT_OK;
}

static int publisher_delete(void *context, void *entity, wzut_bytes attachment,
                            wzut_detail *detail) {
    (void)context;
    z_owned_publisher_t *publisher = entity;
    if (attachment.data != NULL) {
        return refuse(detail, UT_UNSUPPORTED, "attachment: the pico API deletes with none");
    }
    z_publisher_delete_options_t options;
    z_publisher_delete_options_default(&options);
    z_result_t code = z_publisher_delete(z_loan(*publisher), &options);
    return code < 0 ? say(detail, UT_FAILED, "z_publisher_delete", code) : UT_OK;
}

static int session_put(void *context, void *entity, const wzut_session_put *request,
                       wzut_detail *detail) {
    (void)context;
    ut_session *session = entity;
    z_view_keyexpr_t key;
    int result = view(&key, request->keyexpr, detail);
    if (result == UT_OK) result = priority_check(request->priority, detail);
    if (result != UT_OK) return result;
    ut_extras extras;
    result = extras_make(&extras, request->encoding, request->attachment, detail);
    if (result != UT_OK) return result;
    z_owned_bytes_t payload;
    z_result_t code = copy_payload(&payload, request->payload);
    if (code < 0) {
        if (extras.has_encoding) z_drop(z_move(extras.encoding));
        if (extras.has_attachment) z_drop(z_move(extras.attachment));
        return say(detail, UT_RESOURCES_EXHAUSTED, "z_bytes_copy_from_buf", code);
    }
    z_put_options_t options;
    z_put_options_default(&options);
    if (extras.has_encoding) options.encoding = z_move(extras.encoding);
    if (extras.has_attachment) options.attachment = z_move(extras.attachment);
    if (request->priority >= 0) options.priority = (z_priority_t)request->priority;
    if (request->congestion >= 0) {
        options.congestion_control =
            request->congestion == 1 ? Z_CONGESTION_CONTROL_BLOCK : Z_CONGESTION_CONTROL_DROP;
    }
    if (request->express >= 0) options.is_express = request->express == 1;
    code = z_put(z_loan(session->session), z_loan(key), z_move(payload), &options);
    return code < 0 ? say(detail, UT_FAILED, "z_put", code) : UT_OK;
}

static int session_delete(void *context, void *entity, const char *keyexpr, wzut_detail *detail) {
    (void)context;
    ut_session *session = entity;
    z_view_keyexpr_t key;
    int result = view(&key, keyexpr, detail);
    if (result != UT_OK) return result;
    z_delete_options_t options;
    z_delete_options_default(&options);
    z_result_t code = z_delete(z_loan(session->session), z_loan(key), &options);
    return code < 0 ? say(detail, UT_FAILED, "z_delete", code) : UT_OK;
}
#endif

/* --------------------------------------------------------------- subscriber */

#if Z_FEATURE_SUBSCRIPTION == 1
/* The default encoding is the absence of one, as the protocol states it. pico hands the callback
 * the default for a sample that carries none, so one stated as the default reads as absent too. */
static bool is_default(const z_loaned_encoding_t *encoding) {
#if Z_FEATURE_ENCODING_VALUES == 1
    return z_encoding_equals(encoding, z_encoding_loan_default());
#else
    (void)encoding;
    return false;
#endif
}

static void on_sample(z_loaned_sample_t *sample, void *context) {
    ut_reporter *reporter = context;
    z_view_string_t key;
    z_keyexpr_as_view_string(z_sample_keyexpr(sample), &key);
    z_owned_slice_t payload;
    bool has_payload = z_bytes_to_slice(z_sample_payload(sample), &payload) >= 0;
    z_owned_string_t encoding;
    bool has_encoding = !is_default(z_sample_encoding(sample)) &&
                        z_encoding_to_string(z_sample_encoding(sample), &encoding) >= 0;
    const z_loaned_bytes_t *attachment_bytes = z_sample_attachment(sample);
    z_owned_slice_t attachment;
    bool has_attachment =
        attachment_bytes != NULL && z_bytes_to_slice(attachment_bytes, &attachment) >= 0;

    wzut_sample seen;
    seen.sample_kind = z_sample_kind(sample) == Z_SAMPLE_KIND_DELETE ? 1 : 0;
    seen.keyexpr = view_of(z_loan(key));
    seen.payload = no_bytes();
    if (has_payload) {
        seen.payload.data = z_slice_data(z_loan(payload));
        seen.payload.len = z_slice_len(z_loan(payload));
    }
    seen.encoding = no_bytes();
    if (has_encoding && z_string_len(z_loan(encoding)) > 0) {
        seen.encoding = view_of(z_loan(encoding));
    }
    seen.attachment = no_bytes();
    if (has_attachment) {
        seen.attachment.data = z_slice_data(z_loan(attachment));
        seen.attachment.len = z_slice_len(z_loan(attachment));
    }
    const z_timestamp_t *timestamp = z_sample_timestamp(sample);
    z_id_t stamped_by;
    seen.timestamp_time = 0;
    seen.timestamp_id = no_bytes();
    if (timestamp != NULL) {
        stamped_by = z_timestamp_id(timestamp);
        seen.timestamp_time = z_timestamp_ntp64_time(timestamp);
        seen.timestamp_id.data = stamped_by.id;
        seen.timestamp_id.len = sizeof stamped_by.id;
    }
    seen.priority = (int32_t)z_sample_priority(sample);
    wzut_observe_sample(reporter->observer, reporter->handle, &seen);

    if (has_payload) z_drop(z_move(payload));
    if (has_encoding) z_drop(z_move(encoding));
    if (has_attachment) z_drop(z_move(attachment));
}

static int subscriber_declare(void *context, void *entity, wzut_observer *observer,
                              uint64_t handle, const wzut_subscriber_declare *request, void **out,
                              wzut_detail *detail) {
    (void)context;
    ut_session *session = entity;
    z_view_keyexpr_t key;
    int result = view(&key, request->keyexpr, detail);
    if (result != UT_OK) return result;
    z_subscriber_options_t options;
    z_subscriber_options_default(&options);
    if (request->locality >= 0) {
#if Z_FEATURE_LOCAL_SUBSCRIBER == 1
        options.allowed_origin = (z_locality_t)request->locality;
#else
        return refuse(detail, UT_UNSUPPORTED, "locality: this build has no local subscriber");
#endif
    }
    ut_reporter *reporter = malloc(sizeof *reporter);
    z_owned_subscriber_t *made = malloc(sizeof *made);
    if (reporter == NULL || made == NULL) {
        free(reporter);
        free(made);
        return refuse(detail, UT_RESOURCES_EXHAUSTED, "malloc");
    }
    reporter->observer = observer;
    reporter->handle = handle;
    z_owned_closure_sample_t callback;
    z_closure(&callback, on_sample, free, reporter);
    z_result_t code =
        z_declare_subscriber(z_loan(session->session), made, z_loan(key), z_move(callback), &options);
    if (code < 0) {
        free(made);
        return say(detail, UT_FAILED, "z_declare_subscriber", code);
    }
    *out = made;
    return UT_OK;
}

static int subscriber_undeclare(void *context, void **entity, wzut_detail *detail) {
    (void)context;
    z_owned_subscriber_t *subscriber = *entity;
    z_result_t code = z_undeclare_subscriber(z_move(*subscriber));
    free(subscriber);
    *entity = NULL;
    return code < 0 ? say(detail, UT_FAILED, "z_undeclare_subscriber", code) : UT_OK;
}
#endif

/* ---------------------------------------------------------------- queryable */

#if Z_FEATURE_QUERYABLE == 1
static void on_query(z_loaned_query_t *query, void *context) {
    ut_reporter *reporter = context;
    z_view_string_t key;
    z_keyexpr_as_view_string(z_query_keyexpr(query), &key);
    z_view_string_t parameters;
    z_query_parameters(query, &parameters);
    size_t key_len = z_string_len(z_loan(key));
    size_t parameters_len = z_string_len(z_loan(parameters));
    char *selector = malloc(key_len + 1 + parameters_len);
    z_owned_query_t *kept = malloc(sizeof *kept);
    if (selector == NULL || kept == NULL || z_query_clone(kept, query) < 0) {
        free(selector);
        free(kept);
        /* Counted as lost: a selector the protocol cannot carry is reported as one. */
        wzut_observe_query(reporter->observer, reporter->handle, NULL, no_bytes(), no_bytes());
        return;
    }
    memcpy(selector, z_string_data(z_loan(key)), key_len);
    size_t selector_len = key_len;
    if (parameters_len > 0) {
        selector[selector_len++] = '?';
        memcpy(selector + selector_len, z_string_data(z_loan(parameters)), parameters_len);
        selector_len += parameters_len;
    }
    wzut_bytes selector_bytes = {(const uint8_t *)selector, selector_len};
    const z_loaned_bytes_t *payload_bytes = z_query_payload(query);
    z_owned_slice_t payload;
    bool has_payload = payload_bytes != NULL && z_bytes_to_slice(payload_bytes, &payload) >= 0;
    wzut_bytes payload_view = no_bytes();
    if (has_payload) {
        payload_view.data = z_slice_data(z_loan(payload));
        payload_view.len = z_slice_len(z_loan(payload));
    }
    if (!wzut_observe_query(reporter->observer, reporter->handle, kept, selector_bytes,
                            payload_view)) {
        z_drop(z_move(*kept));
        free(kept);
    }
    if (has_payload) z_drop(z_move(payload));
    free(selector);
}

static int queryable_declare(void *context, void *entity, wzut_observer *observer,
                             uint64_t handle, const wzut_queryable_declare *request, void **out,
                             wzut_detail *detail) {
    (void)context;
    ut_session *session = entity;
    z_view_keyexpr_t key;
    int result = view(&key, request->keyexpr, detail);
    if (result != UT_OK) return result;
    z_queryable_options_t options;
    z_queryable_options_default(&options);
    if (request->complete >= 0) options.complete = request->complete == 1;
    ut_reporter *reporter = malloc(sizeof *reporter);
    z_owned_queryable_t *made = malloc(sizeof *made);
    if (reporter == NULL || made == NULL) {
        free(reporter);
        free(made);
        return refuse(detail, UT_RESOURCES_EXHAUSTED, "malloc");
    }
    reporter->observer = observer;
    reporter->handle = handle;
    z_owned_closure_query_t callback;
    z_closure(&callback, on_query, free, reporter);
    z_result_t code =
        z_declare_queryable(z_loan(session->session), made, z_loan(key), z_move(callback), &options);
    if (code < 0) {
        free(made);
        return say(detail, UT_FAILED, "z_declare_queryable", code);
    }
    *out = made;
    return UT_OK;
}

static int queryable_undeclare(void *context, void **entity, wzut_detail *detail) {
    (void)context;
    z_owned_queryable_t *queryable = *entity;
    z_result_t code = z_undeclare_queryable(z_move(*queryable));
    free(queryable);
    *entity = NULL;
    return code < 0 ? say(detail, UT_FAILED, "z_undeclare_queryable", code) : UT_OK;
}

static int query_reply(void *context, void *entity, const wzut_query_reply *request,
                       wzut_detail *detail) {
    (void)context;
    z_owned_query_t *query = entity;
    z_owned_bytes_t payload;
    z_result_t code = copy_payload(&payload, request->payload);
    if (code < 0) return say(detail, UT_RESOURCES_EXHAUSTED, "z_bytes_copy_from_buf", code);
    if (request->is_error == 1) {
        if (request->keyexpr != NULL) {
            z_drop(z_move(payload));
            return refuse(detail, UT_UNSUPPORTED, "keyexpr: an error reply of pico names none");
        }
        code = z_query_reply_err(z_loan(*query), z_move(payload), NULL);
        return code < 0 ? say(detail, UT_FAILED, "z_query_reply_err", code) : UT_OK;
    }
    z_view_keyexpr_t key;
    const z_loaned_keyexpr_t *reply_key = z_query_keyexpr(z_loan(*query));
    if (request->keyexpr != NULL) {
        int result = view(&key, request->keyexpr, detail);
        if (result != UT_OK) {
            z_drop(z_move(payload));
            return result;
        }
        reply_key = z_loan(key);
    }
    code = z_query_reply(z_loan(*query), reply_key, z_move(payload), NULL);
    return code < 0 ? say(detail, UT_FAILED, "z_query_reply", code) : UT_OK;
}

/* The last reference to a query, dropped, sends its final reply. */
static int query_end(void *context, void **entity, wzut_detail *detail) {
    (void)context;
    (void)detail;
    z_owned_query_t *query = *entity;
    z_drop(z_move(*query));
    free(query);
    *entity = NULL;
    return UT_OK;
}
#endif

/* ---------------------------------------------------------------------- get */

#if Z_FEATURE_QUERY == 1
/* zenoh-pico's z_get takes the closure whatever it answers and drops it exactly once: at the get's
 * end, or before it returns when the get reached nobody or failed (src/net/primitives.c, _z_query:
 * every return after the closure is taken runs its dropper, itself or through the pending query's
 * clear; the one that does not needs NULL parameters of a length, which z_get never passes).
 * wz's pico ABI holds the same (wz-capi-pico, src/get.rs, its tests of a get's closure). So the
 * drop is the one place a get's state is freed, and the upper tester's entity of a get is this
 * token, which it hands back to release and nothing reads. */
static char get_token;

static void on_reply(z_loaned_reply_t *reply, void *context) {
    ut_reporter *get = context;
    if (z_reply_is_ok(reply)) {
        const z_loaned_sample_t *sample = z_reply_ok(reply);
        z_view_string_t key;
        z_keyexpr_as_view_string(z_sample_keyexpr(sample), &key);
        z_owned_slice_t payload;
        bool has_payload = z_bytes_to_slice(z_sample_payload(sample), &payload) >= 0;
        wzut_bytes payload_view = no_bytes();
        if (has_payload) {
            payload_view.data = z_slice_data(z_loan(payload));
            payload_view.len = z_slice_len(z_loan(payload));
        }
        wzut_observe_reply(get->observer, get->handle, view_of(z_loan(key)), payload_view, false);
        if (has_payload) z_drop(z_move(payload));
    } else {
        z_owned_slice_t payload;
        bool has_payload = z_bytes_to_slice(z_reply_err_payload(z_reply_err(reply)), &payload) >= 0;
        wzut_bytes payload_view = no_bytes();
        if (has_payload) {
            payload_view.data = z_slice_data(z_loan(payload));
            payload_view.len = z_slice_len(z_loan(payload));
        }
        wzut_observe_reply(get->observer, get->handle, no_bytes(), payload_view, true);
        if (has_payload) z_drop(z_move(payload));
    }
}

/* The closure's drop: the get's end, and the end of its state. */
static void on_reply_end(void *context) {
    ut_reporter *get = context;
    wzut_observe_reply_end(get->observer, get->handle);
    free(get);
}

static int get(void *context, void *entity, wzut_observer *observer, uint64_t handle,
               const wzut_get *request, void **out, wzut_detail *detail) {
    (void)context;
    ut_session *session = entity;
    const char *mark = strchr(request->selector, '?');
    size_t key_len = mark == NULL ? strlen(request->selector) : (size_t)(mark - request->selector);
    char *key_text = malloc(key_len + 1);
    if (key_text == NULL) return refuse(detail, UT_RESOURCES_EXHAUSTED, "malloc");
    memcpy(key_text, request->selector, key_len);
    key_text[key_len] = 0;
    z_view_keyexpr_t key;
    int result = view(&key, key_text, detail);
    if (result != UT_OK) {
        free(key_text);
        return result;
    }
    z_get_options_t options;
    z_get_options_default(&options);
    if (request->target >= 0) options.target = (z_query_target_t)request->target;
    if (request->consolidation >= 0) {
        static const z_consolidation_mode_t modes[] = {
            Z_CONSOLIDATION_MODE_AUTO, Z_CONSOLIDATION_MODE_NONE, Z_CONSOLIDATION_MODE_MONOTONIC,
            Z_CONSOLIDATION_MODE_LATEST};
        options.consolidation.mode = modes[request->consolidation & 3];
    }
    if (request->query_timeout_ms >= 0) options.timeout_ms = (uint64_t)request->query_timeout_ms;
    z_owned_bytes_t payload;
    if (request->payload.data != NULL) {
        z_result_t code = copy_payload(&payload, request->payload);
        if (code < 0) {
            free(key_text);
            return say(detail, UT_RESOURCES_EXHAUSTED, "z_bytes_copy_from_buf", code);
        }
        options.payload = z_move(payload);
    }
    ut_reporter *made = malloc(sizeof *made);
    if (made == NULL) {
        if (request->payload.data != NULL) z_drop(z_move(payload));
        free(key_text);
        return refuse(detail, UT_RESOURCES_EXHAUSTED, "malloc");
    }
    made->observer = observer;
    made->handle = handle;
    z_owned_closure_reply_t callback;
    z_closure(&callback, on_reply, on_reply_end, made);
    z_result_t code = z_get(z_loan(session->session), z_loan(key), mark == NULL ? "" : mark + 1,
                            z_move(callback), &options);
    free(key_text);
    /* The closure is the library's now, and freed by its drop: a failed get has run it already,
     * so made is not read after the call. */
    if (code < 0) return say(detail, UT_FAILED, "z_get", code);
    *out = &get_token;
    return UT_OK;
}
#endif

/* -------------------------------------------------------------------- token */

#if Z_FEATURE_LIVELINESS == 1
static int token_declare(void *context, void *entity, const char *keyexpr, void **out,
                         wzut_detail *detail) {
    (void)context;
    ut_session *session = entity;
    z_view_keyexpr_t key;
    int result = view(&key, keyexpr, detail);
    if (result != UT_OK) return result;
    z_owned_liveliness_token_t *made = malloc(sizeof *made);
    if (made == NULL) return refuse(detail, UT_RESOURCES_EXHAUSTED, "malloc");
    z_result_t code = z_liveliness_declare_token(z_loan(session->session), made, z_loan(key), NULL);
    if (code < 0) {
        free(made);
        return say(detail, UT_FAILED, "z_liveliness_declare_token", code);
    }
    *out = made;
    return UT_OK;
}

static int token_undeclare(void *context, void **entity, wzut_detail *detail) {
    (void)context;
    z_owned_liveliness_token_t *token = *entity;
    z_result_t code = z_liveliness_undeclare_token(z_move(*token));
    free(token);
    *entity = NULL;
    return code < 0 ? say(detail, UT_FAILED, "z_liveliness_undeclare_token", code) : UT_OK;
}
#endif

/* ------------------------------------------------------------------ release */

static void release(void *context, uint8_t kind, void *entity) {
    wzut_detail ignored;
    switch (kind) {
        case WZUT_SESSION:
            if (session_close(context, &entity, &ignored) != UT_OK) session_drop(entity);
            break;
        case WZUT_KEYEXPR:
            keyexpr_undeclare(context, &entity, &ignored);
            break;
#if Z_FEATURE_PUBLICATION == 1
        case WZUT_PUBLISHER:
            publisher_undeclare(context, &entity, &ignored);
            break;
#endif
#if Z_FEATURE_SUBSCRIPTION == 1
        case WZUT_SUBSCRIBER:
            subscriber_undeclare(context, &entity, &ignored);
            break;
#endif
#if Z_FEATURE_QUERYABLE == 1
        case WZUT_QUERYABLE:
            queryable_undeclare(context, &entity, &ignored);
            break;
        case WZUT_QUERY:
            query_end(context, &entity, &ignored);
            break;
#endif
        case WZUT_GET:
            /* The token of a get: its state is its closure's, which the library drops. */
            break;
#if Z_FEATURE_LIVELINESS == 1
        case WZUT_TOKEN:
            token_undeclare(context, &entity, &ignored);
            break;
#endif
        default:
            break;
    }
}

int main(int argc, char **argv) {
    if (argc < 3 || argc > 4) {
        fprintf(stderr, "usage: %s <tmp-listen-address> <implementation> [<statement-digest>]\n",
                argv[0]);
        return 2;
    }
    wzut_adapter adapter;
    memset(&adapter, 0, sizeof adapter);
    adapter.session_open = session_open;
    adapter.session_close = session_close;
    adapter.session_zid = session_zid;
    adapter.keyexpr_declare = keyexpr_declare;
    adapter.keyexpr_undeclare = keyexpr_undeclare;
#if Z_FEATURE_PUBLICATION == 1
    adapter.publisher_declare = publisher_declare;
    adapter.publisher_undeclare = publisher_undeclare;
    adapter.publisher_put = publisher_put;
    adapter.publisher_delete = publisher_delete;
    adapter.session_put = session_put;
    adapter.session_delete = session_delete;
#endif
#if Z_FEATURE_SUBSCRIPTION == 1
    adapter.subscriber_declare = subscriber_declare;
    adapter.subscriber_undeclare = subscriber_undeclare;
#endif
#if Z_FEATURE_QUERYABLE == 1
    adapter.queryable_declare = queryable_declare;
    adapter.queryable_undeclare = queryable_undeclare;
    adapter.query_reply = query_reply;
    adapter.query_end = query_end;
#endif
#if Z_FEATURE_QUERY == 1
    adapter.get = get;
#endif
#if Z_FEATURE_LIVELINESS == 1
    adapter.token_declare = token_declare;
    adapter.token_undeclare = token_undeclare;
#endif
    adapter.release = release;

    wzut_identity identity;
    identity.implementation = argv[2];
    identity.abi = "zenoh-pico";
    identity.statement_digest = argc == 4 ? argv[3] : NULL;
    identity.statement_holds = true;
    return wzut_serve(&adapter, &identity, argv[1], UT_QUEUE_CAPACITY);
}

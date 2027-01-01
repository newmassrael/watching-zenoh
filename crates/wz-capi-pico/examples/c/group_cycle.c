/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * A member of a group that sends a value at set times and steps its session between them, on
 * the program's one thread. It gives each step the milliseconds until its next value
 * (zext_session_step), so the step ends when the value is due, or before, with what the others
 * sent: no value is late, and the member is never away for long from its socket, whose receive
 * buffer holds only so many datagrams of a group that speaks often.
 *
 *   while the value is not due    zext_session_step(session, ms_until_next(...), NULL)
 *   once it is                    z_put, and the next is due a period later
 *
 * @arm(single-threaded)
 * A step told no time, zp_spin_once, waits for the config's read wait, 100 ms unless stated, while
 * this program's values fall due every PERIOD_MS.
 *
 * @arm-end
 * The other member is in this process, in the place another node would be, and sends as many
 * values at the same times; the program steps it with 0, which waits for nothing.
 * @arm(multi-threaded)
 * Each session is opened without its read task, whose place the steps take.
 * @arm-end
 *
 * The group needs an interface the host carries multicast on, which the program takes from
 * ZEXT_EXAMPLE_GROUP_IFACE, in the form #iface= reads on that host; without it the group is not
 * joined and the program says so.
 *
 * requires: session-step
 */

#define EXAMPLE_NAME "example-group-cycle"

#include <zenoh-pico.h>

#include "zext.h"

#include "example_common.h"

#define KEY "example/group-cycle/value"
#define PERIOD_MS 5u
#define VALUES 100u
/* How long the members go on stepping for what is still under way. */
#define AFTER_MS 5000u

typedef struct {
    const char *name; /* what each of its values says */
    z_owned_session_t session;
    z_owned_subscriber_t subscriber;
    unsigned heard; /* the values of the other member */
} member_t;

/* Runs inside a step of the member's session, on the program's thread, and in a library with
 * Z_FEATURE_LOCAL_SUBSCRIBER inside the member's own put too, whose value it does not count. */
static void on_value(z_loaned_sample_t *sample, void *arg) {
    member_t *member = (member_t *)arg;
    char name[16];
    ex_payload_text(z_sample_payload(sample), name, sizeof name);
    if (strcmp(name, member->name) != 0) member->heard++;
}

/* Join the group as `name` and hear its values: 1 where both were done. */
static int join(member_t *member, const char *name, const char *locator) {
    member->name = name;
    member->heard = 0;
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_MODE_KEY, "peer");
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_LISTEN_KEY, locator);
    z_open_options_t options;
    z_open_options_default(&options);
#if Z_FEATURE_MULTI_THREAD == 1
    options.auto_start_read_task = false;
#endif
    z_result_t rc = z_open(&member->session, z_config_move(&config), &options);
    CHECK(rc == Z_OK, "%s: a member did not join (rc %d)", locator, (int)rc);
    if (rc != Z_OK) return 0;

    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, KEY);
    z_owned_closure_sample_t callback;
    z_closure_sample(&callback, on_value, NULL, member);
    const z_loaned_session_t *session = z_session_loan(&member->session);
    rc = z_declare_subscriber(session, &member->subscriber, z_view_keyexpr_loan(&ke), z_closure_sample_move(&callback),
                              NULL);
    CHECK(rc == Z_OK, "the subscriber was not declared (rc %d)", (int)rc);
    if (rc != Z_OK) ex_close(&member->session);
    return rc == Z_OK;
}

static void leave(member_t *member) {
    z_subscriber_drop(z_subscriber_move(&member->subscriber));
    ex_close(&member->session);
}

/* Step the session of `member` for `timeout_ms` at most: 1 where the session was stepped. */
static int step(member_t *member, uint32_t timeout_ms) {
    return zext_session_step(z_session_loan(&member->session), timeout_ms, NULL) == Z_OK;
}

/* The milliseconds until `due_ms` after `start`, 0 where it is due. */
static uint32_t ms_until(z_clock_t *start, uint32_t due_ms) {
    uint32_t now_ms = (uint32_t)z_clock_elapsed_ms(start);
    return due_ms > now_ms ? due_ms - now_ms : 0;
}

/* Each member knows the other once it heard the other's JOIN, and hears its values from then on:
 * both send until each heard one, which is not counted. */
static int hear_each_other(member_t *own, member_t *other) {
    z_clock_t start = z_clock_now();
    while (own->heard == 0 || other->heard == 0) {
        if (z_clock_elapsed_ms(&start) > 10000) return 0;
        ex_put(z_session_loan(&own->session), KEY, own->name, NULL);
        ex_put(z_session_loan(&other->session), KEY, other->name, NULL);
        if (!step(other, 10) || !step(own, 10)) return 0;
    }
    /* What is left of them is read before the count begins. */
    start = z_clock_now();
    while (z_clock_elapsed_ms(&start) < 200) {
        if (!step(other, 0) || !step(own, 10)) return 0;
    }
    own->heard = 0;
    other->heard = 0;
    return 1;
}

static void run_group(const char *iface) {
    char locator[320];
    snprintf(locator, sizeof locator, "udp/224.0.0.224:%u#iface=%s", ex_port(), iface);
    printf("%s: %s\n", EXAMPLE_NAME, locator);
    member_t own;
    member_t other;
    if (!join(&own, "own", locator)) return;
    if (!join(&other, "other", locator)) {
        leave(&own);
        return;
    }
    int stepped = hear_each_other(&own, &other);
    CHECK(stepped, "the members did not hear each other");

    unsigned sent = 0;
    z_clock_t start = z_clock_now();
    while (stepped && sent < VALUES) {
        uint32_t left_ms = ms_until(&start, (sent + 1u) * PERIOD_MS);
        if (left_ms > 0) {
            stepped = step(&other, 0) && step(&own, left_ms);
            continue;
        }
        sent++;
        CHECK(ex_put(z_session_loan(&own.session), KEY, own.name, NULL) == Z_OK, "a value was not sent");
        CHECK(ex_put(z_session_loan(&other.session), KEY, other.name, NULL) == Z_OK, "a value was not sent");
    }
    start = z_clock_now();
    while (stepped && (own.heard < VALUES || other.heard < VALUES) && z_clock_elapsed_ms(&start) < AFTER_MS) {
        stepped = step(&other, 0) && step(&own, 10);
    }
    CHECK(stepped, "a session was not stepped");
    CHECK(own.heard == VALUES && other.heard == VALUES, "%u values sent, %u and %u heard", sent, own.heard,
          other.heard);
    printf("%s: %u values sent by each, %u and %u heard\n", EXAMPLE_NAME, sent, own.heard, other.heard);
    leave(&other);
    leave(&own);
}

int main(void) {
    char iface[256];
    if (ex_env("ZEXT_EXAMPLE_GROUP_IFACE", iface, sizeof iface) && iface[0] != '\0') {
        run_group(iface);
    } else {
        printf("%s: the group was not joined: ZEXT_EXAMPLE_GROUP_IFACE names no interface\n", EXAMPLE_NAME);
    }
    return ex_finish();
}

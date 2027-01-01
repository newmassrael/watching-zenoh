/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * Reception supervision of one periodic stream (zext_stream_supervisor_*): a publisher
 * sends a sample every period, the subscriber tells the supervisor of each, and when the
 * samples stop the supervisor tells the program once that the stream is lost.
 *
 * The supervisor is judged by a time base the program makes over its own clock, here a
 * model clock the program moves by one period per cycle, so the run is the same on every host however slow its
 * sessions are: each cycle publishes, waits until the sample has been handed to the
 * subscriber, advances the clock and polls. The stream's period is 10 ms and it may miss 3
 * periods, so its deadline is 30 ms: three silent cycles are not a loss, the fourth is.
 *
 *   start      a 20 ms start delay: the first poll that has a clock starts it, the poll
 *              20 ms later finds the supervisor ACTIVE;
 *   receiving  ten cycles, each sample received, nothing told;
 *   silence    the publisher stops; the loss is told once, after the deadline, with the
 *              stream's number and its sender, and the error counts are 1;
 *   back       a sample again ends the loss; the counts stay where they were.
 *
 * Built against the library with the e2e-supervision and time-base capabilities, under the build's
 * e2e-supervision-notify policy at its default, status-only, so no value is kept per
 * stream and the loss carries none.
 *
 * requires: e2e-supervision
 * requires: time-base
 */

#define EXAMPLE_NAME "example-supervision"

#include <zenoh-pico.h>

#include "zext.h"

#include "example_common.h"

#if !defined(ZEXT_FEATURE_TIME_BASE) || ZEXT_FEATURE_TIME_BASE != 1
#error "the model clock is a time base: build against a library with time-base"
#endif

#define PERIOD_MS 10
#define FACTOR 3
#define SENDER 7

static struct {
    z_owned_mutex_t lock;
    uint32_t now_ms;
} model;

static zext_owned_stream_supervisor_t supervisor;
static uint32_t stream;
static ex_counter_t received;

static struct {
    int told;
    uint32_t stream;
    uint32_t sender;
    uint8_t errors;
    uint8_t node_errors;
    int had_value;
} loss;

static uint64_t read_model_clock(void *context) {
    (void)context;
    z_mutex_lock(z_mutex_loan_mut(&model.lock));
    uint64_t now_ns = (uint64_t)model.now_ms * 1000000u;
    z_mutex_unlock(z_mutex_loan_mut(&model.lock));
    return now_ns;
}

static void advance(uint32_t ms) {
    z_mutex_lock(z_mutex_loan_mut(&model.lock));
    model.now_ms += ms;
    z_mutex_unlock(z_mutex_loan_mut(&model.lock));
}

/* Runs inside the poll, on the thread that polls. */
static void on_loss(const zext_stream_loss_t *lost, void *context) {
    (void)context;
    loss.told++;
    loss.stream = lost->stream;
    loss.sender = lost->sender;
    loss.errors = lost->errors;
    loss.node_errors = lost->node_errors;
    loss.had_value = lost->value != NULL;
}

static void on_sample(z_loaned_sample_t *sample, void *arg) {
    (void)arg;
    z_owned_slice_t slice;
    if (z_bytes_to_slice(z_sample_payload(sample), &slice) != Z_OK) return;
    zext_stream_supervisor_received(zext_stream_supervisor_loan(&supervisor), stream,
                                      z_slice_data(z_slice_loan(&slice)), z_slice_len(z_slice_loan(&slice)));
    z_slice_drop(z_slice_move(&slice));
    ex_counter_add(&received, 1);
}

static size_t poll_once(void) {
    size_t told = 0;
    CHECK(zext_stream_supervisor_poll(zext_stream_supervisor_loan(&supervisor), &told) == Z_OK, "poll");
    return told;
}

/* Publish one sample and wait until the subscriber has told the supervisor of it. */
static int one_cycle(const z_loaned_session_t *session, int n) {
    char text[32];
    snprintf(text, sizeof text, "sample-%d", n);
    int before = ex_counter_get(&received);
    ex_put(session, "example/supervision/stream", text, NULL);
    return ex_wait_for(&received, before + 1, 5000);
}

/* The supervisor, the time base's last holder, let go of it: the memory it lies in, which is the
 * context of its calls too, is the program's again. */
static void free_time_base(void *context) { free(context); }

int main(void) {
    z_mutex_init(&model.lock);
    model.now_ms = 1000;
    ex_counter_init(&received);

    /* The supervisor holds the time base for as long as it lives, so the program's own
     * reference goes as soon as the supervisor is made. */
    zext_owned_time_base_t time_base;
    /* The time base lies in memory of the program's, as much as the library says it takes. */
    size_t len = 0;
    zext_time_base_storage_size(&len);
    void *storage = malloc(len);
    zext_time_base_t calls = {.struct_size = sizeof(zext_time_base_t),
                              .context = storage,
                              .now_ns = read_model_clock,
                              .drop = free_time_base};
    z_result_t rc = zext_time_base_new_in(&time_base, storage, len, &calls);
    CHECK(rc == Z_OK, "zext_time_base_new_in (rc %d)", (int)rc);
    if (rc != Z_OK) return ex_finish();

    /* The table lies in memory of the program's too, for two streams; status-only keeps no value, so
     * its cells are of 0 bytes. */
    zext_stream_supervisor_storage_size(2, 0, &len);
    void *table = malloc(len);
    rc = zext_stream_supervisor_new_in(&supervisor, table, len, 2, 0, 20, zext_time_base_loan(&time_base));
    zext_time_base_drop(zext_time_base_move(&time_base));
    CHECK(rc == Z_OK, "zext_stream_supervisor_new_in (rc %d)", (int)rc);
    if (rc != Z_OK) return ex_finish();
    const zext_loaned_stream_supervisor_t *sv = zext_stream_supervisor_loan(&supervisor);
    zext_loaned_stream_supervisor_t *setup = zext_stream_supervisor_loan_mut(&supervisor);
    zext_stream_notify_t notify = ZEXT_STREAM_NOTIFY_LAST_VALUE;
    CHECK(zext_stream_supervisor_get_notify(sv, &notify) == Z_OK && notify == ZEXT_STREAM_NOTIFY_STATUS_ONLY,
          "the build's e2e-supervision-notify is not its default, status-only");
    zext_owned_closure_stream_loss_t told_of_loss;
    CHECK(zext_closure_stream_loss(&told_of_loss, on_loss, NULL, NULL) == Z_OK, "zext_closure_stream_loss");
    CHECK(zext_stream_supervisor_set_callback(setup, zext_closure_stream_loss_move(&told_of_loss)) == Z_OK,
          "set_callback");

    /* The refused cases: a period of 0, and a reception of a stream there is none of. Both
     * answer Z_EINVAL (zext/errors.h); the program reads only that they were
     * refused. */
    rc = zext_stream_supervisor_add(setup, 0, FACTOR, SENDER, true, NULL);
    CHECK(rc != Z_OK, "a period of 0 was not refused");
    rc = zext_stream_supervisor_received(sv, 99, NULL, 0);
    CHECK(rc != Z_OK, "a reception of stream 99, which was never added, was not refused");
    CHECK(zext_stream_supervisor_add(setup, PERIOD_MS, FACTOR, SENDER, true, &stream) == Z_OK, "add");

    zext_stream_phase_t phase = ZEXT_STREAM_UNCLOCKED;
    CHECK(poll_once() == 0 && zext_stream_supervisor_get_phase(sv, &phase) == Z_OK && phase == ZEXT_STREAM_DELAYING,
          "the first clocked poll did not start the delay (phase %u)", (unsigned)phase);
    advance(20);
    CHECK(poll_once() == 0 && zext_stream_supervisor_get_phase(sv, &phase) == Z_OK && phase == ZEXT_STREAM_ACTIVE,
          "the supervisor is not active after its start delay (phase %u)", (unsigned)phase);

    char locator[64];
    snprintf(locator, sizeof locator, "tcp/127.0.0.1:%u", ex_port());
    z_owned_session_t listener;
    rc = ex_open_listener(&listener, locator);
    CHECK(rc == Z_OK, "the listener did not open on %s (rc %d)", locator, (int)rc);
    if (rc == Z_OK) {
        z_owned_closure_sample_t closure;
        z_closure_sample(&closure, on_sample, NULL, NULL);
        z_view_keyexpr_t ke;
        z_view_keyexpr_from_str(&ke, "example/supervision/stream");
        z_owned_subscriber_t subscriber;
        CHECK(z_declare_subscriber(z_session_loan(&listener), &subscriber, z_view_keyexpr_loan(&ke),
                                   z_closure_sample_move(&closure), NULL) == Z_OK,
              "z_declare_subscriber");
        z_owned_session_t dialer;
        rc = ex_open_dialer(&dialer, locator);
        CHECK(rc == Z_OK, "the dialer did not open to %s (rc %d)", locator, (int)rc);
        if (rc == Z_OK) {
            const z_loaned_session_t *s = z_session_loan(&dialer);
            /* The route is up once one sample is heard; the model clock has not moved, so
             * the samples of the wait are receptions at the activation's instant. */
            for (int i = 0; i < 400 && ex_counter_get(&received) == 0; i++) {
                ex_put(s, "example/supervision/stream", "first", NULL);
                z_sleep_ms(25);
            }
            CHECK(ex_counter_get(&received) > 0, "the subscriber was never handed a sample");
            z_sleep_ms(100); /* the extra samples of the wait, still in flight, arrive now */

            size_t told = 0;
            for (int n = 0; n < 10; n++) {
                CHECK(one_cycle(s, n), "cycle %d: the sample was not received", n);
                advance(PERIOD_MS);
                told += poll_once();
            }
            CHECK(told == 0 && loss.told == 0, "a stream received every period was told lost");

            /* Silence: the deadline is FACTOR periods after the last reception. */
            int silent_cycles_to_loss = 0;
            for (int n = 1; n <= 8; n++) {
                advance(PERIOD_MS);
                if (poll_once() > 0 && silent_cycles_to_loss == 0) silent_cycles_to_loss = n;
            }
            /* The last reception was one period before the silence began. */
            CHECK(silent_cycles_to_loss == FACTOR, "the loss was told %d silent cycles in, expected %d",
                  silent_cycles_to_loss, FACTOR);
            CHECK(loss.told == 1, "the loss was told %d times; it is an edge, told once", loss.told);
            CHECK(loss.stream == stream && loss.sender == SENDER, "the loss named stream %u sender %u",
                  (unsigned)loss.stream, (unsigned)loss.sender);
            CHECK(loss.errors == 1 && loss.node_errors == 1, "the loss counted %u, the node %u",
                  (unsigned)loss.errors, (unsigned)loss.node_errors);
            CHECK(!loss.had_value, "a status-only loss carried a value");

            /* Back: a reception ends the loss, which is not told again, and the count stays. */
            CHECK(one_cycle(s, 100), "the sample after the silence was not received");
            advance(PERIOD_MS);
            CHECK(poll_once() == 0, "a stream received again was told lost");
            uint8_t errors = 0;
            CHECK(zext_stream_supervisor_get_stream_errors(sv, stream, &errors) == Z_OK && errors == 1,
                  "the stream's error count is %u after it came back", (unsigned)errors);
            CHECK(zext_stream_supervisor_get_node_errors(sv, &errors) == Z_OK && errors == 1,
                  "the node's error count moved");
            ex_close(&dialer);
        }
        z_subscriber_drop(z_subscriber_move(&subscriber));
        ex_close(&listener);
    }

    zext_stream_supervisor_drop(zext_stream_supervisor_move(&supervisor));
    free(table);
    ex_counter_drop(&received);
    z_mutex_drop(z_mutex_move(&model.lock));
    return ex_finish();
}

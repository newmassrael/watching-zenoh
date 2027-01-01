/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * The four instruments of the observation plane (the clock a program
 * registers, the event log, the supervisor and the resource snapshot),
 * driven from a REAL C translation unit: the wz_capi_c_* doors compiled
 * against wz_capi_c.h and linked against a library built with the four
 * features on, as a consumer's program is.
 *
 * What the Rust tests of the same doors cannot show, and this can: that
 * the header compiles as C, that the symbols export under the names the
 * header declares, that the two structs a program reads and writes
 * (wz_capi_c_event_t, wz_capi_c_resource_reading_t) have the size and the
 * field offsets the header gives them, that a callback written in C is
 * called with the arguments the header says, and that the revision the
 * library reports is the one the header was written for.
 *
 * The layout numbers below are written out here and not taken from the
 * library: a struct whose field moved on one side would fail here rather than
 * agree with itself.
 */

/* nanosleep is POSIX, and the lane compiles with -std=c11. */
#define _POSIX_C_SOURCE 200809L

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <time.h>

#include "wz_capi_c.h"

static int failures = 0;

#define CHECK(cond, ...)                                                      \
    do {                                                                      \
        if (!(cond)) {                                                        \
            fprintf(stderr, "FAIL %s:%d: ", __FILE__, __LINE__);             \
            fprintf(stderr, __VA_ARGS__);                                     \
            fprintf(stderr, "\n");                                            \
            failures++;                                                       \
        }                                                                     \
    } while (0)

/* ---- The layout both sides must agree on ---------------------------- */

static void check_layout(void) {
    CHECK(sizeof(wz_capi_c_event_t) == 32, "event is %zu bytes", sizeof(wz_capi_c_event_t));
    CHECK(offsetof(wz_capi_c_event_t, struct_size) == 0, "event struct_size");
    CHECK(offsetof(wz_capi_c_event_t, sequence) == 8, "sequence");
    CHECK(offsetof(wz_capi_c_event_t, timestamp) == 16, "timestamp");
    CHECK(offsetof(wz_capi_c_event_t, source) == 24, "source");
    CHECK(offsetof(wz_capi_c_event_t, kind) == 26, "kind");
    CHECK(offsetof(wz_capi_c_event_t, level) == 27, "level");
    CHECK(offsetof(wz_capi_c_event_t, arg_count) == 28, "arg_count");
    CHECK(offsetof(wz_capi_c_event_t, reserved) == 29, "reserved");

    /* The lane is a 64-bit host, where struct_size takes 8 bytes. */
    CHECK(sizeof(wz_capi_c_resource_reading_t) == 32, "reading is %zu bytes",
          sizeof(wz_capi_c_resource_reading_t));
    CHECK(offsetof(wz_capi_c_resource_reading_t, struct_size) == 0, "struct_size");
    CHECK(offsetof(wz_capi_c_resource_reading_t, available) == 24, "available");
    CHECK(offsetof(wz_capi_c_resource_reading_t, cpu_permille) == 26, "cpu_permille");
    CHECK(offsetof(wz_capi_c_resource_reading_t, tasks) == 28, "tasks");
    CHECK(offsetof(wz_capi_c_resource_reading_t, reserved) == 30, "reserved");
    CHECK(offsetof(wz_capi_c_resource_reading_t, heap_in_use) == 8, "heap_in_use");
    CHECK(offsetof(wz_capi_c_resource_reading_t, heap_high_water) == 16, "heap_high_water");

    CHECK(WZ_CAPI_C_E_FULL == -101, "the code for a full thing is %d", WZ_CAPI_C_E_FULL);
    CHECK(wz_capi_c_abi_version() == WZ_CAPI_C_ABI_REVISION,
          "the library is revision %d and this header is %d", (int)wz_capi_c_abi_version(),
          WZ_CAPI_C_ABI_REVISION);
}

/* ---- The clock a program registers ---------------------------------- */

static int drops = 0;

static void count_a_drop(void *context) {
    CHECK(context == &drops, "the drop is handed the context");
    drops++;
}

static z_result_t read_a_fixed_time(uint64_t *secs, uint32_t *nanos, void *context) {
    (void)context;
    *secs = 1700000000u;
    *nanos = 7u;
    return Z_OK;
}

static void check_clock_before_open(void) {
    uint32_t handle = UINT32_MAX;
    CHECK(wz_capi_c_clock_source_register(&handle, read_a_fixed_time, count_a_drop, &drops) ==
              WZ_CAPI_C_E_NOT_OPEN,
          "no config made yet, so no registry open");
    CHECK(drops == 1, "a refused clock is dropped %d times", drops);
    CHECK(handle == UINT32_MAX, "a refused register writes no handle");
    CHECK(wz_capi_c_clock_source_unregister(0) == WZ_CAPI_C_E_NOT_OPEN,
          "no registry to remove a clock from");
    CHECK(wz_capi_c_clock_report(WZ_CAPI_C_CLOCK_SYNC_ACQUIRED) == WZ_CAPI_C_E_NOT_OPEN,
          "no registry to report to");
}

static void check_clock(void) {
    uint32_t handle = UINT32_MAX;
    drops = 0;
    CHECK(wz_capi_c_clock_source_register(&handle, NULL, count_a_drop, &drops) == Z_ENULL,
          "a NULL callback is Z_ENULL");
    CHECK(drops == 1, "and its context is given back %d times", drops);
    CHECK(wz_capi_c_clock_source_register(&handle, read_a_fixed_time, count_a_drop, &drops) == Z_OK,
          "a callback registers");
    CHECK(drops == 1, "a registered clock is not dropped");
    CHECK(handle != UINT32_MAX, "the handle was written");
    CHECK(wz_capi_c_clock_report(WZ_CAPI_C_CLOCK_SYNC_ACQUIRED) == Z_OK, "acquired is reported");
    CHECK(wz_capi_c_clock_report(WZ_CAPI_C_CLOCK_SYNC_LOST) == Z_OK, "lost is reported");
    CHECK(wz_capi_c_clock_report(99) == Z_EINVAL, "an unknown event is Z_EINVAL");
    CHECK(wz_capi_c_clock_source_unregister(handle) == Z_OK, "the clock is removed");
    CHECK(drops == 2, "and dropped once");
    CHECK(wz_capi_c_clock_source_unregister(handle) == Z_EINVAL,
          "a handle is spent once it is removed");
}

/* ---- The event log -------------------------------------------------- */

static void check_events(void) {
    const uint64_t args[3] = {11u, 22u, 33u};
    CHECK(wz_capi_c_event_emit(3, 7, args, 3) == WZ_CAPI_C_E_NOT_OPEN,
          "no config made yet, so no log open");
    CHECK(WZ_CAPI_C_E_NOT_OPEN == -103 && WZ_CAPI_C_E_RELEASED == -104,
          "the codes of no log are their own");
    z_owned_config_t config;
    CHECK(z_config_default(&config) == Z_OK, "the first config opens the log");
    z_config_drop(z_config_move(&config));
    CHECK(wz_capi_c_event_emit(3, 7, args, 3) == Z_OK, "an event is written");
    CHECK(wz_capi_c_event_emit(3, 7, NULL, 1) == Z_ENULL,
          "NULL arguments with a count are Z_ENULL");

    uint64_t cursor = 0;
    uint64_t got[8];
    int found = 0;
    for (int i = 0; i < 4096 && !found; i++) {
        wz_capi_c_event_t event;
        memset(&event, 0xAA, sizeof event);
        event.struct_size = sizeof event - 1;
        uint64_t before = cursor;
        CHECK(wz_capi_c_event_read(&cursor, &event, got, 8) == Z_EINVAL && cursor == before,
              "an event short of the base is refused and the cursor stays");
        event.struct_size = sizeof event;
        z_result_t rc = wz_capi_c_event_read(&cursor, &event, got, 8);
        CHECK(rc == Z_OK, "a read answers Z_OK, not %d", (int)rc);
        if (event.kind == WZ_CAPI_C_EVENT_EMPTY) {
            break;
        }
        if (event.kind == WZ_CAPI_C_EVENT_RECORD && event.source == 7 && event.level == 3) {
            CHECK(event.arg_count == 3, "the event carries %u integers", (unsigned)event.arg_count);
            CHECK(got[0] == 11u && got[1] == 22u && got[2] == 33u, "its integers came back");
            found = 1;
        }
    }
    CHECK(found, "the event written is in the log");
    CHECK(wz_capi_c_event_advance(cursor) == Z_OK, "the reader says it is done");
}

/* ---- The supervisor ------------------------------------------------- */

typedef struct expiries_t {
    int calls;
    int drops;
    uint8_t checkpoint;
} expiries_t;

static void count_an_expiry(const wz_capi_c_supervision_expiry_t *expiry, void *context) {
    expiries_t *seen = context;
    CHECK(expiry->struct_size == sizeof *expiry, "the whole expiry is lent");
    seen->calls++;
    seen->checkpoint = expiry->checkpoint;
}

static void count_its_drop(void *context) { ((expiries_t *)context)->drops++; }

static void sleep_ms(long ms) {
    struct timespec t;
    t.tv_sec = ms / 1000;
    t.tv_nsec = (ms % 1000) * 1000000L;
    nanosleep(&t, NULL);
}

static void check_supervision(void) {
    CHECK(wz_capi_c_supervision_start(255, 100) == Z_EINVAL, "a checkpoint there is none of");
    wz_capi_c_supervision_state_t state = 9;
    bool healthy = true;
    CHECK(wz_capi_c_supervision_get_state(255, &state) == Z_EINVAL, "it has no state");
    CHECK(wz_capi_c_supervision_get_healthy(&healthy) == WZ_CAPI_C_E_NOT_FOUND && !healthy,
          "nothing supervised is not healthy");

    expiries_t seen = {0, 0, 255};
    CHECK(wz_capi_c_supervision_set_callback(count_an_expiry, count_its_drop, &seen) == Z_OK,
          "the callback is set");
    CHECK(wz_capi_c_supervision_start(0, 20) == Z_OK, "checkpoint 0 starts");
    CHECK(wz_capi_c_supervision_get_state(0, &state) == Z_OK &&
              state == WZ_CAPI_C_SUPERVISION_ARMED,
          "it is armed");
    CHECK(wz_capi_c_supervision_get_healthy(&healthy) == Z_OK && healthy,
          "and the node is healthy");
    CHECK(wz_capi_c_supervision_feed(0) == Z_OK, "a feed in time is taken");

    sleep_ms(60);
    CHECK(wz_capi_c_supervision_check() == Z_OK, "a check runs");
    CHECK(wz_capi_c_supervision_check() == Z_OK, "and runs again");
    CHECK(seen.calls == 1, "the callback ran %d times for one expiry", seen.calls);
    CHECK(seen.checkpoint == 0, "and was told checkpoint %u", (unsigned)seen.checkpoint);
    CHECK(wz_capi_c_supervision_get_healthy(&healthy) == Z_OK && !healthy,
          "an expired checkpoint is not healthy");
    uint64_t cursor = 0;
    uint64_t checkpoint = 255;
    wz_capi_c_event_t event = {.struct_size = sizeof event};
    for (int i = 0; i < 4096 && event.source != WZ_CAPI_C_EVENT_SOURCE_SUPERVISION_EXPIRED; i++) {
        CHECK(wz_capi_c_event_read(&cursor, &event, &checkpoint, 1) == Z_OK, "the log is read");
    }
    CHECK(event.source == WZ_CAPI_C_EVENT_SOURCE_SUPERVISION_EXPIRED &&
              event.level == WZ_CAPI_C_EVENT_LEVEL_LIBRARY && checkpoint == 0,
          "the expiry is in the log under the header's number");
    CHECK(wz_capi_c_supervision_stop(0) == Z_OK, "the program stops it");
    CHECK(seen.drops == 0, "a callback that is set is not dropped");
    CHECK(wz_capi_c_supervision_set_callback(NULL, NULL, NULL) == Z_OK, "the callback is cleared");
    CHECK(seen.drops == 1, "it was dropped %d times", seen.drops);
}

/* ---- The resource snapshot ------------------------------------------ */

static z_result_t answer_the_tasks(wz_capi_c_resource_reading_t *out, void *context) {
    (void)context;
    out->available = WZ_CAPI_C_SNAPSHOT_HAS_TASKS;
    out->tasks = 3;
    return Z_OK;
}

static void check_snapshot(void) {
    /* What a session is needed for is the message count; nothing here opens one. */
    CHECK(wz_capi_c_snapshot_poll(NULL, NULL) == Z_ENULL, "poll of no session is Z_ENULL");
    size_t size = wz_capi_c_snapshot_get_size();
    CHECK(size > 24, "the record is %zu bytes", size);

    uint8_t buffer[4];
    size_t length = 99;
    z_result_t rc = wz_capi_c_snapshot_read(buffer, sizeof buffer, &length);
    CHECK(rc == Z_EGENERIC || rc == WZ_CAPI_C_E_FULL,
          "a read of nothing, or of too little, is refused (%d)", (int)rc);
    CHECK(length == 99, "a refused read writes no length");
    CHECK(wz_capi_c_snapshot_read(NULL, 0, &length) == Z_ENULL, "a NULL buffer is Z_ENULL");
    drops = 0;
    CHECK(wz_capi_c_snapshot_set_source(answer_the_tasks, count_a_drop, &drops) == Z_OK,
          "a source is set");
    CHECK(drops == 0, "and held");
    CHECK(wz_capi_c_snapshot_set_source(NULL, NULL, NULL) == Z_OK, "clearing the source is accepted");
    CHECK(drops == 1, "and drops the one held");
}

int main(void) {
    check_layout();
    check_clock_before_open();
    check_events();
    check_clock();
    check_supervision();
    check_snapshot();
    if (failures != 0) {
        fprintf(stderr, "%d check(s) failed\n", failures);
        return 1;
    }
    printf("c_observation_plane_consumer: ok\n");
    return 0;
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

// The memory the keeper of the clock (src/memory.rs) shares with every process on it.

#ifndef WZ_TEST_CLOCK_MEMORY_H
#define WZ_TEST_CLOCK_MEMORY_H

#include <stdatomic.h>
#include <stdint.h>

#define WAITERS 1024
#define REFUSAL_BYTES 56

enum waiter_state { IDLE, ARMED, DUE };

// One thread, and the wait for a time it is in. The keeper frees the place of a thread that is gone.
struct waiter {
    _Atomic int32_t tid;
    _Atomic uint32_t state;
    _Atomic int64_t deadline;
};

struct memory {
    // CLOCK_MONOTONIC, in nanoseconds.
    _Atomic int64_t now;
    // What CLOCK_REALTIME is ahead of it.
    int64_t wall;
    // Whether a call the clock cannot answer was made, and its name.
    _Atomic uint32_t refused;
    char refusal[REFUSAL_BYTES];
    struct waiter waiters[WAITERS];
};

// Ends the run: the program asked for a time this clock does not keep.
__attribute__((noreturn, visibility("hidden"))) void refuse(const char *call);

#endif

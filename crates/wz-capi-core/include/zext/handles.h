/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/handles.h -- how the library calls a program's callbacks.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_HANDLES_H
#define INCLUDE_ZEXT_HANDLES_H

#include "errors.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ callbacks
 *
 * This section states how the cooperative engine calls a program's
 * subscriber and queryable callbacks. A callback is called as zenoh-pico calls it: with no lock of
 * the library held, on the thread that delivers (the read task, or the thread
 * whose zp_read or put reached it), so it may run on two threads at once and
 * may be called again from inside itself:
 *
 *   a put        made inside a subscriber's callback that reaches that same
 *                subscriber calls the callback again from inside itself,
 *                before the put returns, at any depth, as zenoh-pico's
 *                recursion does; every other subscriber it reaches is
 *                handed it inside the put as well.
 *   a get        of the session's own made inside a queryable's callback that
 *                reaches that same queryable calls the callback again from
 *                inside itself, before the get returns, as zenoh-pico's
 *                _z_trigger_queryables does; there is no depth limit, so a
 *                callback that asks itself every time recurses until its
 *                stack runs out, in zenoh-pico as here.
 *   a liveliness subscriber declared with history is handed the tokens the
 *                session already knows inside the declaration, on the
 *                declaring thread, one at a time with no lock held, before
 *                its peers are asked for the rest, as zenoh-pico's is.
 *
 * The library lets go of a callback once, after its last call has returned:
 * then its drop runs, and z_undeclare_subscriber returns after it, as
 * zenoh-pico's undeclare does.
 *
 * A library built without std has no thread-local storage to mark a thread
 * inside a callback with, so it marks each in a table of CALLBACK_THREADS
 * entries in the multi-threaded arm and of one in the single-threaded arm,
 * where the program calls from one thread at a time. A callback a thread past
 * the table would run is not run, and is counted here. */

/* How many callbacks the library did not run because the threads already
 * inside callbacks filled its table; 0 in a library with std, which runs
 * every one. */
#if defined(WZ_FEATURE_CALLBACKS_REFUSED) && WZ_FEATURE_CALLBACKS_REFUSED == 1
size_t zext_callbacks_refused(void);
#endif

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_HANDLES_H */

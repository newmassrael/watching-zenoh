/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zenoh-pico's `tests/utils/tcp_proxy.c`, compiled in its place on a Unix beside the programs that
 * start it, its text unchanged, with a start whose thread is not ended by a peer that is gone.
 *
 * The proxy writes with a plain `send`. A session that closes says its end and then closes its socket;
 * what the other session still sends is answered with a reset, and the proxy's next write to that socket
 * raises SIGPIPE, which ends the program, without a word, for what `pair_close` right after the write
 * is there to do. With the signal blocked the write returns its error and the pair is closed.
 *
 * A write raises SIGPIPE at the thread that made it, so blocking it for the proxy's thread alone leaves
 * the program's end as it was for a library that raises it from any other thread.
 */

#define tcp_proxy_start wz_upstream_tcp_proxy_start
#include "utils/tcp_proxy.c"
#undef tcp_proxy_start

#include <signal.h>

int tcp_proxy_start(tcp_proxy_t *p, int ms_timeout);

int tcp_proxy_start(tcp_proxy_t *p, int ms_timeout) {
    sigset_t gone;
    sigset_t before;
    int port;
    (void)sigemptyset(&gone);
    (void)sigaddset(&gone, SIGPIPE);
    /* A thread begins with the mask of the one that makes it. */
    (void)pthread_sigmask(SIG_BLOCK, &gone, &before);
    port = wz_upstream_tcp_proxy_start(p, ms_timeout);
    (void)pthread_sigmask(SIG_SETMASK, &before, NULL);
    return port;
}

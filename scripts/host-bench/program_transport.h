// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// The transport a bench program supplies to wz's library (zext_transport_*, zext/transport.h): every link of its
// session is an AF_UNIX stream in Linux's abstract namespace, read by one thread per link. perf_probe.c, op_probe.c
// and count_sub.c take it with -T NAME in the builds made for it, over the zext.h of the library they link.
//
// A tcp/ listen locator is a listening socket of NAME, whose accepted streams the program names with
// zext_transport_accepted; a tcp/ connect locator is a stream connected to it. Each link has one thread that reads it
// and hands the bytes in, and reports a link whose send would block writable again; a send never blocks. A library of
// one thread takes those calls from the link's thread too (zext/transport.h, THREADS).
//
// One transport a process: pt_attach before the open, and pt_let_go once the session is dropped.
#ifndef PROGRAM_TRANSPORT_H
#define PROGRAM_TRANSPORT_H

#ifdef _WIN32
#error "the program's transport is an AF_UNIX stream in Linux's abstract namespace; it is not built on Windows"
#endif

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

#include "zext.h"

// The links a session holds at once: PT_ROLE_LINKS for a role of a cell's two sides, PT_MAX_LINKS for listen,
// which a cell asks to hold as many as its library admits. The table past a session's own slots is never read.
#define PT_ROLE_LINKS 8
#define PT_MAX_LINKS 1024
#define PT_READ_BYTES 65536

struct pt_link {
    int used;
    zext_link_t link;
    int fd;
    int wake[2];
    pthread_t reader;
    int reader_started;
    _Atomic int want_write;
    _Atomic int closing;
    pthread_mutex_t lock;
    pthread_cond_t drained_cond;
    int drained;
    size_t chunk;  // the longest call handed in: the reading buffer's length until one is too long
};

// Apart from `pt`, which is initialised, so the slots no session uses take no page of the program's file.
static struct pt_link pt_links[PT_MAX_LINKS];

static struct {
    pthread_mutex_t lock;
    zext_owned_transport_t transport;
    // Where the transport lies: more than it takes, and part of the program so that its place adds nothing to
    // the heap that is measured.
    unsigned char storage[512];
    const char *name;
    int listen_fd;
    zext_link_t listener;
    pthread_t acceptor;
    int acceptor_started;
    unsigned accepted;
    // The slots of `links` this session uses, set before its open.
    unsigned slots;
    struct pt_link *links;
} pt = {.lock = PTHREAD_MUTEX_INITIALIZER, .listen_fd = -1, .slots = PT_ROLE_LINKS, .links = pt_links};

static const zext_loaned_transport_t *pt_loan(void) { return zext_transport_loan(&pt.transport); }

static socklen_t pt_address(struct sockaddr_un *addr) {
    memset(addr, 0, sizeof *addr);
    addr->sun_family = AF_UNIX;
    size_t n = strlen(pt.name);
    if (n > sizeof addr->sun_path - 1) n = sizeof addr->sun_path - 1;
    // sun_path[0] stays NUL: the abstract namespace, so the name is no file and needs no cleanup.
    memcpy(addr->sun_path + 1, pt.name, n);
    return (socklen_t)(offsetof(struct sockaddr_un, sun_path) + 1 + n);
}

static struct pt_link *pt_find(zext_link_t link) {
    struct pt_link *found = NULL;
    pthread_mutex_lock(&pt.lock);
    for (unsigned i = 0; i < pt.slots; i++) {
        if (pt.links[i].used && pt.links[i].link == link) {
            found = &pt.links[i];
            break;
        }
    }
    pthread_mutex_unlock(&pt.lock);
    return found;
}

static void pt_wake(struct pt_link *l) {
    const char byte = 1;
    ssize_t ignored = write(l->wake[1], &byte, 1);
    (void)ignored;
}

// Hand `len` bytes of `l` in; past the receive bound, wait for the transport's drained (or a 10 ms tick,
// as a program that gives no drained would retry) and hand the same bytes in again. A call longer than the
// link can ever hold is refused with Z_EINVAL and takes nothing (zext/transport.h, THE RECEIVE BOUND): the bound is
// the build's APP_LINK_QUEUE_BYTES, 2050 bytes in zenoh-pico's preset, which no call tells the program, so
// the bytes go again in calls of half the length, and the link keeps the length that was taken. 0 while the
// link lives; -1 when it is closing, or when the transport refused the bytes otherwise, which is said.
static int pt_hand_in(struct pt_link *l, const uint8_t *data, size_t len) {
    while (len > 0) {
        const size_t part = len < l->chunk ? len : l->chunk;
        z_result_t rc = zext_transport_received(pt_loan(), l->link, data, part, NULL);
        if (rc == Z_OK) {
            data += part;
            len -= part;
            continue;
        }
        if (rc == Z_EINVAL && part > 1) {
            l->chunk = part / 2;
            continue;
        }
        if (rc != ZEXT_ERR_LINK_FULL) {
            if (!atomic_load(&l->closing)) {
                fprintf(stderr, "program transport: the transport refused %zu byte(s) of a link with %d\n", part, (int)rc);
            }
            return -1;
        }
        pthread_mutex_lock(&l->lock);
        if (!l->drained && !atomic_load(&l->closing)) {
            struct timespec until;
            clock_gettime(CLOCK_REALTIME, &until);
            until.tv_nsec += 10000000L;
            if (until.tv_nsec >= 1000000000L) {
                until.tv_sec += 1;
                until.tv_nsec -= 1000000000L;
            }
            pthread_cond_timedwait(&l->drained_cond, &l->lock, &until);
        }
        l->drained = 0;
        pthread_mutex_unlock(&l->lock);
        if (atomic_load(&l->closing)) return -1;
    }
    return 0;
}


static void *pt_read(void *arg) {
    struct pt_link *l = arg;
    static _Thread_local uint8_t buf[PT_READ_BYTES];
    for (;;) {
        struct pollfd fds[2] = {
            {l->fd, (short)(POLLIN | (atomic_load(&l->want_write) ? POLLOUT : 0)), 0},
            {l->wake[0], POLLIN, 0},
        };
        if (poll(fds, 2, -1) < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if (fds[1].revents & POLLIN) {
            char sink[64];
            while (read(l->wake[0], sink, sizeof sink) > 0) {
            }
        }
        if (atomic_load(&l->closing)) break;
        if ((fds[0].revents & POLLOUT) && atomic_exchange(&l->want_write, 0)) {
            zext_transport_event(pt_loan(), l->link, ZEXT_LINK_EVENT_WRITABLE);
        }
        if (fds[0].revents & (POLLIN | POLLHUP | POLLERR)) {
            ssize_t n = recv(l->fd, buf, sizeof buf, MSG_DONTWAIT);
            if (n > 0) {
                if (pt_hand_in(l, buf, (size_t)n) != 0) {
                    // Bytes the session did not take leave the stream cut: it hears the link go.
                    if (!atomic_load(&l->closing)) zext_transport_closed(pt_loan(), l->link, NULL);
                    break;
                }
            } else if (n == 0 || (errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR)) {
                // The other end went: the session hears it as a socket the peer closed.
                if (!atomic_load(&l->closing)) zext_transport_closed(pt_loan(), l->link, NULL);
                break;
            }
        }
    }
    return NULL;
}

// A slot for `link` over `fd`, its reading thread started. 0, or -1 when the table is full.
static int pt_add(zext_link_t link, int fd) {
    struct pt_link *l = NULL;
    pthread_mutex_lock(&pt.lock);
    for (unsigned i = 0; i < pt.slots; i++) {
        if (!pt.links[i].used) {
            l = &pt.links[i];
            break;
        }
    }
    if (l == NULL || pipe2(l->wake, O_NONBLOCK | O_CLOEXEC) != 0) {
        pthread_mutex_unlock(&pt.lock);
        return -1;
    }
    l->used = 1;
    l->link = link;
    l->fd = fd;
    l->drained = 0;
    l->chunk = PT_READ_BYTES;
    l->reader_started = 0;
    atomic_store(&l->want_write, 0);
    atomic_store(&l->closing, 0);
    pthread_mutex_init(&l->lock, NULL);
    pthread_cond_init(&l->drained_cond, NULL);
    // Created under the table's lock, so pt_threads never sees a reader running that the slot does not name.
    const int created = pthread_create(&l->reader, NULL, pt_read, l) == 0;
    l->reader_started = created;
    pthread_mutex_unlock(&pt.lock);
    if (created) return 0;
    // No thread to read it: the slot goes back and the caller closes the stream.
    pthread_mutex_destroy(&l->lock);
    pthread_cond_destroy(&l->drained_cond);
    close(l->wake[0]);
    close(l->wake[1]);
    pthread_mutex_lock(&pt.lock);
    l->used = 0;
    pthread_mutex_unlock(&pt.lock);
    return -1;
}

static void *pt_accept(void *arg) {
    (void)arg;
    for (;;) {
        int fd = accept4(pt.listen_fd, NULL, NULL, SOCK_CLOEXEC);
        if (fd < 0) {
            if (errno == EINTR) continue;
            return NULL;  // the listener was shut down
        }
        char remote[64];
        pthread_mutex_lock(&pt.lock);
        unsigned n = ++pt.accepted;
        zext_link_t listener = pt.listener;
        pthread_mutex_unlock(&pt.lock);
        // A synthetic address per stream (TEST-NET-1): the session tells accepted streams apart by it.
        snprintf(remote, sizeof remote, "tcp/192.0.2.2:%u", 40000U + n);
        zext_link_t link = 0;
        if (zext_transport_accepted(pt_loan(), listener, remote, &link) != Z_OK || pt_add(link, fd) != 0) {
            close(fd);
        }
    }
}

static zext_link_result_t pt_open(void *context, zext_link_t link, zext_link_kind_t kind,
                                    const char *locator) {
    (void)context;
    (void)locator;
    struct sockaddr_un addr;
    socklen_t len = pt_address(&addr);
    if (kind == ZEXT_LINK_STREAM_LISTEN) {
        int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
        if (fd < 0) return ZEXT_LINK_FAILED;
        if (bind(fd, (struct sockaddr *)&addr, len) != 0 || listen(fd, (int)pt.slots) != 0) {
            close(fd);
            return ZEXT_LINK_FAILED;
        }
        pthread_mutex_lock(&pt.lock);
        pt.listen_fd = fd;
        pt.listener = link;
        // Created under the table's lock, as a link's reader is (pt_add).
        pt.acceptor_started = pthread_create(&pt.acceptor, NULL, pt_accept, NULL) == 0;
        const int accepting = pt.acceptor_started;
        pthread_mutex_unlock(&pt.lock);
        return accepting ? ZEXT_LINK_OK : ZEXT_LINK_FAILED;
    }
    if (kind == ZEXT_LINK_STREAM_DIAL) {
        int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
        if (fd < 0) return ZEXT_LINK_FAILED;
        if (connect(fd, (struct sockaddr *)&addr, len) != 0 || pt_add(link, fd) != 0) {
            close(fd);
            return ZEXT_LINK_FAILED;  // the session dials again on its schedule
        }
        return ZEXT_LINK_OK;
    }
    return ZEXT_LINK_FAILED;  // this program carries streams only
}

static zext_link_result_t pt_send(void *context, zext_link_t link, const uint8_t *data, size_t len,
                                    size_t *written) {
    (void)context;
    struct pt_link *l = pt_find(link);
    if (l == NULL) return ZEXT_LINK_CLOSED;
    for (;;) {
        ssize_t n = send(l->fd, data, len, MSG_DONTWAIT | MSG_NOSIGNAL);
        if (n > 0) {
            *written = (size_t)n;
            return ZEXT_LINK_OK;
        }
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
            // The reading thread polls for room and reports the link writable.
            atomic_store(&l->want_write, 1);
            pt_wake(l);
            return ZEXT_LINK_WOULD_BLOCK;
        }
        return ZEXT_LINK_CLOSED;
    }
}

static void pt_close(void *context, zext_link_t link) {
    (void)context;
    if (link == pt.listener && pt.listen_fd >= 0) {
        shutdown(pt.listen_fd, SHUT_RDWR);
        // Taken off the table before it is joined, so pt_threads never reads a thread that has ended.
        pthread_mutex_lock(&pt.lock);
        const int accepting = pt.acceptor_started;
        pt.acceptor_started = 0;
        pthread_mutex_unlock(&pt.lock);
        if (accepting) pthread_join(pt.acceptor, NULL);
        close(pt.listen_fd);
        pt.listen_fd = -1;
        return;
    }
    struct pt_link *l = pt_find(link);
    if (l == NULL) return;
    atomic_store(&l->closing, 1);
    shutdown(l->fd, SHUT_RDWR);
    pt_wake(l);
    pthread_mutex_lock(&l->lock);
    pthread_cond_signal(&l->drained_cond);
    pthread_mutex_unlock(&l->lock);
    pthread_mutex_lock(&pt.lock);
    const int reading = l->reader_started;
    l->reader_started = 0;
    pthread_mutex_unlock(&pt.lock);
    if (reading && !pthread_equal(pthread_self(), l->reader)) pthread_join(l->reader, NULL);
    close(l->fd);
    close(l->wake[0]);
    close(l->wake[1]);
    pthread_mutex_destroy(&l->lock);
    pthread_cond_destroy(&l->drained_cond);
    pthread_mutex_lock(&pt.lock);
    l->used = 0;
    pthread_mutex_unlock(&pt.lock);
}

static void pt_drained(void *context, zext_link_t link) {
    (void)context;
    struct pt_link *l = pt_find(link);
    if (l == NULL) return;
    pthread_mutex_lock(&l->lock);
    l->drained = 1;
    pthread_cond_signal(&l->drained_cond);
    pthread_mutex_unlock(&l->lock);
}

// What one of the transport's own threads holds of the address space, added to `*vsz_kib` and `*commit_kib`: its
// stack's block, the stack and its guard, of which the host charges the stack alone (the guard has no access).
static inline void pt_stack(pthread_t thread, unsigned long long *vsz_kib, unsigned long long *commit_kib) {
    pthread_attr_t attr;
    if (pthread_getattr_np(thread, &attr) != 0) return;
    void *stack = NULL;
    size_t size = 0, guard = 0;
    if (pthread_attr_getstack(&attr, &stack, &size) == 0 && pthread_attr_getguardsize(&attr, &guard) == 0) {
        *vsz_kib += (unsigned long long)(size + guard) / 1024U;
        *commit_kib += (unsigned long long)size / 1024U;
    }
    pthread_attr_destroy(&attr);
}

// The threads the transport runs now (its acceptor and each link's reader) and their stacks: the harness's
// share of what the listen line reads of the process.
static inline unsigned pt_threads(unsigned long long *vsz_kib, unsigned long long *commit_kib) {
    unsigned threads = 0;
    pthread_mutex_lock(&pt.lock);
    if (pt.acceptor_started) {
        pt_stack(pt.acceptor, vsz_kib, commit_kib);
        threads++;
    }
    for (unsigned i = 0; i < pt.slots; i++) {
        if (pt.links[i].used && pt.links[i].reader_started) {
            pt_stack(pt.links[i].reader, vsz_kib, commit_kib);
            threads++;
        }
    }
    pthread_mutex_unlock(&pt.lock);
    return threads;
}

static int pt_attach(z_owned_config_t *config, const char *name, unsigned slots) {
    pt.name = name;
    pt.slots = slots;
    zext_transport_t calls;
    memset(&calls, 0, sizeof calls);
    calls.struct_size = sizeof calls;
    calls.open = pt_open;
    calls.send = pt_send;
    calls.close = pt_close;
    calls.drained = pt_drained;
    if (zext_transport_new_in(&pt.transport, pt.storage, sizeof pt.storage, &calls) != Z_OK) return -1;
    return zext_config_set_transport(z_config_loan_mut(config), pt_loan()) == Z_OK ? 0 : -1;
}

static void pt_let_go(void) { zext_transport_drop(zext_transport_move(&pt.transport)); }

#endif

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

// The clock of a program run by wz-test-clock (src/main.rs), loaded into each of its processes
// before every other library. It answers each read of the time from the keeper's memory, and makes
// each wait for a time one for no time: the wait is written in the memory with its deadline, the
// kernel is asked to wait for ever, and the keeper ends it by a signal once the clock is there.
//
// What a thread waits for beside the time (an octet, a wake, a signal of the program's own) stays
// the kernel's to say, by the very call the program made.

#define _GNU_SOURCE
#include "memory.h"

#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/futex.h>
#include <poll.h>
#include <pthread.h>
#include <sched.h>
#include <semaphore.h>
#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/mman.h>
#include <sys/select.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <sys/uio.h>
#include <time.h>
#include <unistd.h>

#define SECOND 1000000000LL
// A wait past this is one for no time.
#define NEVER (INT64_MAX / 2)
// A thread that read one time this often waits for the next, which is that much later.
#define SAME_READS 1000
#define NEXT_TIME 100000LL
// Condition variables that count by CLOCK_MONOTONIC, at one time in one process.
#define MONOTONIC_CONDITIONS 4096

// The C library's own function of the name.
#define REAL(call)                                                                                 \
    ({                                                                                             \
        static __typeof__(&call) found;                                                            \
        __typeof__(&call) real = __atomic_load_n(&found, __ATOMIC_RELAXED);                        \
        if (!real) {                                                                               \
            real = (__typeof__(&call))dlsym(RTLD_NEXT, #call);                                     \
            __atomic_store_n(&found, real, __ATOMIC_RELAXED);                                      \
        }                                                                                          \
        real;                                                                                      \
    })

static struct memory *shared;
static __thread struct waiter *own;
// The condition variable this thread waits at, for the signal that ends the wait.
static __thread pthread_cond_t *waiting_at;
// The time this thread's last read gave, and how many reads in a row gave it.
static __thread int64_t last_read;
static __thread unsigned int same_reads;

static int ending_signal(void) { return SIGRTMAX - 3; }

// Runs on the thread whose time came. A system call it waits in ends by the signal itself. The C
// library waits on at a condition variable whatever signal comes, so that wait is ended as another
// thread would end it. No thread holds the variable's own lock: the keeper sends one signal at a
// time, and only while every thread waits.
static void time_came(int signal) {
    (void)signal;
    int kept = errno;
    if (waiting_at) {
        pthread_cond_broadcast(waiting_at);
    }
    errno = kept;
}

static void attach(void) {
    const char *path = getenv("WZ_TEST_CLOCK");
    int fd = path ? open(path, O_RDWR | O_CLOEXEC) : -1;
    void *at = fd < 0 ? MAP_FAILED
                      : mmap(NULL, sizeof(struct memory), PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (at == MAP_FAILED) {
        static const char said[] = "wz-test-clock: a process does not reach the clock's memory\n";
        ssize_t ignored = write(STDERR_FILENO, said, sizeof said - 1);
        (void)ignored;
        _exit(125);
    }
    close(fd);
    struct sigaction action = {.sa_handler = time_came};
    sigemptyset(&action.sa_mask);
    sigaction(ending_signal(), &action, NULL);
    __atomic_store_n(&shared, at, __ATOMIC_RELEASE);
}

// The constructors of other libraries may run before this one's and ask the time.
static struct memory *clock_memory(void) {
    struct memory *at = __atomic_load_n(&shared, __ATOMIC_ACQUIRE);
    if (!at) {
        attach();
        at = shared;
    }
    return at;
}

__attribute__((constructor)) static void loaded(void) { clock_memory(); }

void refuse(const char *call) {
    struct memory *at = clock_memory();
    uint32_t none = 0;
    if (atomic_compare_exchange_strong(&at->refused, &none, 1)) {
        strncpy(at->refusal, call, REFUSAL_BYTES - 1);
        atomic_store(&at->refused, 2);
    }
    for (;;) {
        pause();
    }
}

// ---- The time

static int64_t now(void) { return atomic_load(&clock_memory()->now); }

static int sleep_until(int64_t deadline);

// The time, for a read of the program's. A program may wait for a time by reading it until it is
// there, and it would never be: the clock stands while a thread runs. So such a thread waits, and
// the clock still moves only once every other does too.
static int64_t read_now(void) {
    int64_t at = now();
    if (at != last_read) {
        same_reads = 0;
    } else if (++same_reads >= SAME_READS) {
        int kept = errno;
        sleep_until(at + NEXT_TIME);
        errno = kept;
        same_reads = 0;
        at = now();
    }
    last_read = at;
    return at;
}

static int64_t ns_of(int64_t seconds, int64_t ns) {
    if (seconds >= NEVER / SECOND) {
        return NEVER;
    }
    return seconds * SECOND + ns;
}

static int64_t after(int64_t ns) { return ns >= NEVER - now() ? NEVER : now() + ns; }

static struct timespec timespec_of(int64_t ns) {
    return (struct timespec){.tv_sec = ns / SECOND, .tv_nsec = ns % SECOND};
}

// Whether `clock` is one the keeper moves, and what it is ahead of CLOCK_MONOTONIC.
static int is_kept(clockid_t clock, int64_t *ahead) {
    switch (clock) {
    case CLOCK_MONOTONIC:
    case CLOCK_MONOTONIC_RAW:
    case CLOCK_MONOTONIC_COARSE:
    case CLOCK_BOOTTIME:
        *ahead = 0;
        return 1;
    case CLOCK_REALTIME:
    case CLOCK_REALTIME_COARSE:
        *ahead = clock_memory()->wall;
        return 1;
    default:
        return 0;
    }
}

// The deadline `at`, stated on `clock`.
static int64_t deadline_on(clockid_t clock, const struct timespec *at) {
    int64_t ahead;
    if (!is_kept(clock, &ahead)) {
        refuse("a deadline on a clock of a processor's time");
    }
    int64_t ns = ns_of(at->tv_sec, at->tv_nsec);
    return ns >= NEVER ? NEVER : ns - ahead;
}

int clock_gettime(clockid_t clock, struct timespec *out) {
    int64_t ahead;
    if (!is_kept(clock, &ahead)) {
        if (clock == CLOCK_TAI) {
            refuse("clock_gettime(CLOCK_TAI)");
        }
        // The processor's time, which no wait is for.
        return REAL(clock_gettime)(clock, out);
    }
    *out = timespec_of(read_now() + ahead);
    return 0;
}

int gettimeofday(struct timeval *restrict out, void *restrict zone) {
    if (zone) {
        memset(zone, 0, sizeof(struct timezone));
    }
    int64_t wall = read_now() + clock_memory()->wall;
    out->tv_sec = wall / SECOND;
    out->tv_usec = wall % SECOND / 1000;
    return 0;
}

time_t time(time_t *out) {
    time_t seconds = (read_now() + clock_memory()->wall) / SECOND;
    if (out) {
        *out = seconds;
    }
    return seconds;
}

int timespec_get(struct timespec *out, int base) {
    return base == TIME_UTC && clock_gettime(CLOCK_REALTIME, out) == 0 ? base : 0;
}

// ---- A wait for a time

static struct waiter *own_waiter(void) {
    int32_t tid = (int32_t)REAL(syscall)(SYS_gettid);
    if (own && atomic_load(&own->tid) == tid) {
        return own;
    }
    struct memory *at = clock_memory();
    for (int i = 0; i < WAITERS; i++) {
        int32_t none = 0;
        if (atomic_compare_exchange_strong(&at->waiters[i].tid, &none, tid)) {
            own = &at->waiters[i];
            return own;
        }
    }
    refuse("more threads than the clock has places for");
}

static struct waiter *arm(int64_t deadline) {
    struct waiter *waiter = own_waiter();
    sigset_t ending;
    sigemptyset(&ending);
    sigaddset(&ending, ending_signal());
    pthread_sigmask(SIG_UNBLOCK, &ending, NULL);
    atomic_store(&waiter->deadline, deadline);
    atomic_store(&waiter->state, deadline >= NEVER ? IDLE : ARMED);
    return waiter;
}

// Whether the wait's time came.
static int disarm(struct waiter *waiter) { return atomic_exchange(&waiter->state, IDLE) == DUE; }

// Makes `call`, a wait for no time that a signal ends with EINTR, one until `deadline`: its answer,
// and whether the time came first.
#define UNTIL(deadline, timed_out, call)                                                           \
    ({                                                                                             \
        struct waiter *waiter = arm(deadline);                                                     \
        __typeof__(call) answer = (call);                                                          \
        int failure = errno;                                                                       \
        int came = disarm(waiter);                                                                 \
        errno = failure;                                                                           \
        timed_out = came && answer < 0 && failure == EINTR;                                        \
        answer;                                                                                    \
    })

// The mask of a wait that sets one, which lets the ending signal in.
static const sigset_t *letting_in(const sigset_t *mask, sigset_t *copy) {
    if (!mask) {
        return NULL;
    }
    *copy = *mask;
    sigdelset(copy, ending_signal());
    return copy;
}

// ---- Sleeps

// 0, or EINTR where a signal of the program's own ended it.
static int sleep_until(int64_t deadline) {
    int timed_out;
    if (deadline <= now()) {
        sched_yield();
        return 0;
    }
    UNTIL(deadline, timed_out, REAL(poll)(NULL, 0, -1));
    return timed_out ? 0 : EINTR;
}

static int64_t left_until(int64_t deadline) {
    int64_t left = deadline - now();
    return left > 0 ? left : 0;
}

int clock_nanosleep(clockid_t clock, int flags, const struct timespec *ask, struct timespec *left) {
    if (ask->tv_nsec < 0 || ask->tv_nsec >= SECOND || ask->tv_sec < 0) {
        return EINVAL;
    }
    if (flags & TIMER_ABSTIME) {
        return sleep_until(deadline_on(clock, ask));
    }
    int64_t ahead;
    if (!is_kept(clock, &ahead)) {
        refuse("clock_nanosleep on a clock of a processor's time");
    }
    int64_t deadline = after(ns_of(ask->tv_sec, ask->tv_nsec));
    int ended = sleep_until(deadline);
    if (ended && left) {
        *left = timespec_of(left_until(deadline));
    }
    return ended;
}

int nanosleep(const struct timespec *ask, struct timespec *left) {
    int ended = clock_nanosleep(CLOCK_MONOTONIC, 0, ask, left);
    errno = ended ? ended : errno;
    return ended ? -1 : 0;
}

int thrd_sleep(const struct timespec *ask, struct timespec *left) {
    int ended = clock_nanosleep(CLOCK_MONOTONIC, 0, ask, left);
    return ended == EINTR ? -1 : ended ? -2 : 0;
}

int usleep(useconds_t us) {
    int ended = sleep_until(after(us * 1000LL));
    errno = ended ? ended : errno;
    return ended ? -1 : 0;
}

unsigned int sleep(unsigned int seconds) {
    int64_t deadline = after(seconds * SECOND);
    return sleep_until(deadline) ? (unsigned int)((left_until(deadline) + SECOND - 1) / SECOND) : 0;
}

// ---- Waits for a file descriptor

int poll(struct pollfd *fds, nfds_t count, int ms) {
    int timed_out;
    if (ms <= 0) {
        return REAL(poll)(fds, count, ms);
    }
    int ready = UNTIL(after(ms * 1000000LL), timed_out, REAL(poll)(fds, count, -1));
    for (nfds_t i = 0; timed_out && i < count; i++) {
        fds[i].revents = 0;
    }
    return timed_out ? 0 : ready;
}

int ppoll(struct pollfd *fds, nfds_t count, const struct timespec *time, const sigset_t *mask) {
    int timed_out;
    if (!time || (time->tv_sec == 0 && time->tv_nsec == 0)) {
        return REAL(ppoll)(fds, count, time, mask);
    }
    sigset_t copy;
    int ready = UNTIL(after(ns_of(time->tv_sec, time->tv_nsec)), timed_out,
                      REAL(ppoll)(fds, count, NULL, letting_in(mask, &copy)));
    for (nfds_t i = 0; timed_out && i < count; i++) {
        fds[i].revents = 0;
    }
    return timed_out ? 0 : ready;
}

int pselect(int count, fd_set *restrict in, fd_set *restrict out, fd_set *restrict ex,
            const struct timespec *restrict time, const sigset_t *restrict mask) {
    int timed_out;
    if (!time || (time->tv_sec == 0 && time->tv_nsec == 0)) {
        return REAL(pselect)(count, in, out, ex, time, mask);
    }
    sigset_t copy;
    int ready = UNTIL(after(ns_of(time->tv_sec, time->tv_nsec)), timed_out,
                      REAL(pselect)(count, in, out, ex, NULL, letting_in(mask, &copy)));
    if (!timed_out) {
        return ready;
    }
    fd_set *sets[] = {in, out, ex};
    for (int set = 0; set < 3; set++) {
        for (int fd = 0; sets[set] && fd < count; fd++) {
            FD_CLR(fd, sets[set]);
        }
    }
    return 0;
}

int select(int count, fd_set *restrict in, fd_set *restrict out, fd_set *restrict ex,
           struct timeval *restrict time) {
    if (!time) {
        return pselect(count, in, out, ex, NULL, NULL);
    }
    struct timespec ask = {.tv_sec = time->tv_sec, .tv_nsec = time->tv_usec * 1000};
    int64_t deadline = after(ns_of(ask.tv_sec, ask.tv_nsec));
    int ready = pselect(count, in, out, ex, &ask, NULL);
    // Linux hands back the time that was left.
    int64_t left = left_until(deadline);
    time->tv_sec = left / SECOND;
    time->tv_usec = left % SECOND / 1000;
    return ready;
}

int epoll_pwait(int epoll, struct epoll_event *events, int most, int ms, const sigset_t *mask) {
    int timed_out;
    if (ms <= 0) {
        return REAL(epoll_pwait)(epoll, events, most, ms, mask);
    }
    sigset_t copy;
    int ready = UNTIL(after(ms * 1000000LL), timed_out,
                      REAL(epoll_pwait)(epoll, events, most, -1, letting_in(mask, &copy)));
    return timed_out ? 0 : ready;
}

int epoll_wait(int epoll, struct epoll_event *events, int most, int ms) {
    return epoll_pwait(epoll, events, most, ms, NULL);
}

int epoll_pwait2(int epoll, struct epoll_event *events, int most, const struct timespec *time,
                 const sigset_t *mask) {
    int timed_out;
    if (!time || (time->tv_sec == 0 && time->tv_nsec == 0)) {
        return REAL(epoll_pwait)(epoll, events, most, time ? 0 : -1, mask);
    }
    sigset_t copy;
    int ready = UNTIL(after(ns_of(time->tv_sec, time->tv_nsec)), timed_out,
                      REAL(epoll_pwait)(epoll, events, most, -1, letting_in(mask, &copy)));
    return timed_out ? 0 : ready;
}

// What a fortified program calls in their place.
int __poll_chk(struct pollfd *fds, nfds_t count, int ms, size_t held);
int __poll_chk(struct pollfd *fds, nfds_t count, int ms, size_t held) {
    if (held / sizeof *fds < count) {
        abort();
    }
    return poll(fds, count, ms);
}

int __ppoll_chk(struct pollfd *fds, nfds_t count, const struct timespec *time, const sigset_t *mask,
                size_t held);
int __ppoll_chk(struct pollfd *fds, nfds_t count, const struct timespec *time, const sigset_t *mask,
                size_t held) {
    if (held / sizeof *fds < count) {
        abort();
    }
    return ppoll(fds, count, time, mask);
}

// ---- A socket whose reads have a time

int setsockopt(int fd, int level, int name, const void *value, socklen_t size) {
    static const struct timeval none;
    if (level == SOL_SOCKET && name == SO_SNDTIMEO && size == sizeof none &&
        memcmp(value, &none, sizeof none) != 0) {
        refuse("setsockopt(SO_SNDTIMEO)");
    }
    return REAL(setsockopt)(fd, level, name, value, size);
}

// The deadline of a read of `fd` that starts now, by the time the kernel keeps for the socket
// (SO_RCVTIMEO), or 0 for a read that waits for ever or not at all. The kernel is never left to
// count that time.
static int64_t read_deadline(int fd, int flags) {
    int kept = errno;
    struct timeval time = {0};
    socklen_t size = sizeof time;
    int64_t deadline = 0;
    if (!(flags & MSG_DONTWAIT) &&
        getsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &time, &size) == 0 &&
        (time.tv_sec || time.tv_usec) && !(fcntl(fd, F_GETFL) & O_NONBLOCK)) {
        deadline = after(ns_of(time.tv_sec, time.tv_usec * 1000));
    }
    errno = kept;
    return deadline;
}

// Whether `fd` can be read before `deadline`; errno says why not.
static int is_readable(int fd, int64_t deadline) {
    int timed_out;
    struct pollfd wanted = {.fd = fd, .events = POLLIN};
    int ready = UNTIL(deadline, timed_out, REAL(poll)(&wanted, 1, -1));
    if (timed_out) {
        errno = EAGAIN;
    }
    return ready > 0;
}

#define READ_BY(fd, flags, without, waiting_for_none)                                              \
    ({                                                                                             \
        int64_t deadline = read_deadline(fd, flags);                                               \
        if (!deadline) {                                                                           \
            return without;                                                                        \
        }                                                                                          \
        if ((flags) & MSG_WAITALL) {                                                               \
            refuse("a read of MSG_WAITALL on a socket with SO_RCVTIMEO");                          \
        }                                                                                          \
        __typeof__(without) got;                                                                   \
        do {                                                                                       \
            got = (waiting_for_none);                                                              \
        } while (got < 0 && errno == EAGAIN && is_readable(fd, deadline));                         \
        return got;                                                                                \
    })

ssize_t recvfrom(int fd, void *restrict to, size_t size, int flags, struct sockaddr *restrict from,
                 socklen_t *restrict from_size) {
    READ_BY(fd, flags, REAL(recvfrom)(fd, to, size, flags, from, from_size),
            REAL(recvfrom)(fd, to, size, flags | MSG_DONTWAIT, from, from_size));
}

ssize_t recv(int fd, void *to, size_t size, int flags) {
    READ_BY(fd, flags, REAL(recv)(fd, to, size, flags),
            REAL(recv)(fd, to, size, flags | MSG_DONTWAIT));
}

ssize_t recvmsg(int fd, struct msghdr *message, int flags) {
    READ_BY(fd, flags, REAL(recvmsg)(fd, message, flags),
            REAL(recvmsg)(fd, message, flags | MSG_DONTWAIT));
}

ssize_t read(int fd, void *to, size_t size) {
    READ_BY(fd, 0, REAL(read)(fd, to, size), REAL(recv)(fd, to, size, MSG_DONTWAIT));
}

ssize_t readv(int fd, const struct iovec *to, int count) {
    struct msghdr message = {.msg_iov = (struct iovec *)to, .msg_iovlen = (size_t)count};
    READ_BY(fd, 0, REAL(readv)(fd, to, count), REAL(recvmsg)(fd, &message, MSG_DONTWAIT));
}

int recvmmsg(int fd, struct mmsghdr *messages, unsigned int count, int flags,
             struct timespec *time) {
    if (time) {
        refuse("recvmmsg with a time");
    }
    READ_BY(fd, flags, REAL(recvmmsg)(fd, messages, count, flags, NULL),
            REAL(recvmmsg)(fd, messages, count, flags | MSG_DONTWAIT, NULL));
}

// A listener's time is its accept's.
int accept4(int fd, struct sockaddr *restrict from, socklen_t *restrict from_size, int flags) {
    int64_t deadline = read_deadline(fd, 0);
    if (deadline && !is_readable(fd, deadline)) {
        return -1;
    }
    return REAL(accept4)(fd, from, from_size, flags);
}

int accept(int fd, struct sockaddr *restrict from, socklen_t *restrict from_size) {
    return accept4(fd, from, from_size, 0);
}

ssize_t __recv_chk(int fd, void *to, size_t size, size_t held, int flags);
ssize_t __recv_chk(int fd, void *to, size_t size, size_t held, int flags) {
    if (held < size) {
        abort();
    }
    return recv(fd, to, size, flags);
}

ssize_t __recvfrom_chk(int fd, void *to, size_t size, size_t held, int flags, struct sockaddr *from,
                       socklen_t *from_size);
ssize_t __recvfrom_chk(int fd, void *to, size_t size, size_t held, int flags, struct sockaddr *from,
                       socklen_t *from_size) {
    if (held < size) {
        abort();
    }
    return recvfrom(fd, to, size, flags, from, from_size);
}

ssize_t __read_chk(int fd, void *to, size_t size, size_t held);
ssize_t __read_chk(int fd, void *to, size_t size, size_t held) {
    if (held < size) {
        abort();
    }
    return read(fd, to, size);
}

// ---- Condition variables and semaphores

// The condition variables that count by CLOCK_MONOTONIC. The C library asks for the clock when one
// is made and has no call that says it after.
static pthread_cond_t *_Atomic monotonic[MONOTONIC_CONDITIONS];

static int is_monotonic(pthread_cond_t *condition) {
    for (int i = 0; i < MONOTONIC_CONDITIONS; i++) {
        if (atomic_load(&monotonic[i]) == condition) {
            return 1;
        }
    }
    return 0;
}

static void forget(pthread_cond_t *condition) {
    for (int i = 0; i < MONOTONIC_CONDITIONS; i++) {
        pthread_cond_t *held = condition;
        atomic_compare_exchange_strong(&monotonic[i], &held, NULL);
    }
}

int pthread_cond_init(pthread_cond_t *restrict condition,
                      const pthread_condattr_t *restrict attributes) {
    clockid_t clock = CLOCK_REALTIME;
    if (attributes) {
        pthread_condattr_getclock(attributes, &clock);
    }
    forget(condition);
    for (int i = 0; clock == CLOCK_MONOTONIC; i++) {
        pthread_cond_t *none = NULL;
        if (i == MONOTONIC_CONDITIONS) {
            refuse("more condition variables than the clock has places for");
        }
        if (atomic_compare_exchange_strong(&monotonic[i], &none, condition)) {
            break;
        }
    }
    return REAL(pthread_cond_init)(condition, attributes);
}

int pthread_cond_destroy(pthread_cond_t *condition) {
    forget(condition);
    return REAL(pthread_cond_destroy)(condition);
}

int pthread_cond_clockwait(pthread_cond_t *restrict condition, pthread_mutex_t *restrict mutex,
                           clockid_t clock, const struct timespec *restrict at) {
    if (at->tv_nsec < 0 || at->tv_nsec >= SECOND) {
        return EINVAL;
    }
    int64_t deadline = deadline_on(clock, at);
    if (deadline <= now()) {
        // Another thread may be the one to change what this one waits for.
        pthread_mutex_unlock(mutex);
        sched_yield();
        pthread_mutex_lock(mutex);
        return ETIMEDOUT;
    }
    struct waiter *waiter = arm(deadline);
    waiting_at = condition;
    int ended = pthread_cond_wait(condition, mutex);
    waiting_at = NULL;
    return disarm(waiter) && ended == 0 ? ETIMEDOUT : ended;
}

int pthread_cond_timedwait(pthread_cond_t *restrict condition, pthread_mutex_t *restrict mutex,
                           const struct timespec *restrict at) {
    clockid_t clock = is_monotonic(condition) ? CLOCK_MONOTONIC : CLOCK_REALTIME;
    return pthread_cond_clockwait(condition, mutex, clock, at);
}

int sem_clockwait(sem_t *restrict semaphore, clockid_t clock, const struct timespec *restrict at) {
    int timed_out;
    if (sem_trywait(semaphore) == 0) {
        return 0;
    }
    int64_t deadline = deadline_on(clock, at);
    if (deadline <= now()) {
        errno = ETIMEDOUT;
        return -1;
    }
    int taken = UNTIL(deadline, timed_out, sem_wait(semaphore));
    if (timed_out) {
        errno = ETIMEDOUT;
    }
    return taken;
}

int sem_timedwait(sem_t *restrict semaphore, const struct timespec *restrict at) {
    return sem_clockwait(semaphore, CLOCK_REALTIME, at);
}

// ---- The system call by its number, which is how Rust's standard library waits at a futex

static long futex(uint32_t *word, int operation, uint32_t value, const struct timespec *time,
                  uint32_t *second, uint32_t bits) {
    int command = operation & FUTEX_CMD_MASK;
    int has_time = command == FUTEX_WAIT || command == FUTEX_WAIT_BITSET ||
                   command == FUTEX_LOCK_PI || command == FUTEX_WAIT_REQUEUE_PI ||
                   command == FUTEX_LOCK_PI2;
    if (!has_time || !time) {
        return REAL(syscall)(SYS_futex, word, operation, value, time, second, bits);
    }
    if (command != FUTEX_WAIT && command != FUTEX_WAIT_BITSET) {
        refuse("a futex that hands on its priority, with a time");
    }
    clockid_t clock = operation & FUTEX_CLOCK_REALTIME ? CLOCK_REALTIME : CLOCK_MONOTONIC;
    int64_t deadline = command == FUTEX_WAIT ? after(ns_of(time->tv_sec, time->tv_nsec))
                                             : deadline_on(clock, time);
    if (deadline <= now()) {
        // The word is still read: a value that changed is told before the time is.
        static const struct timespec past;
        return REAL(syscall)(SYS_futex, word, operation, value, &past, second, bits);
    }
    int timed_out;
    long ended = UNTIL(deadline, timed_out,
                       REAL(syscall)(SYS_futex, word, operation, value, NULL, second, bits));
    if (timed_out) {
        errno = ETIMEDOUT;
    }
    return ended;
}

long syscall(long number, ...) {
    va_list list;
    va_start(list, number);
    long a[6];
    for (int i = 0; i < 6; i++) {
        a[i] = va_arg(list, long);
    }
    va_end(list);
    switch (number) {
    case SYS_futex:
        return futex((uint32_t *)a[0], (int)a[1], (uint32_t)a[2], (const struct timespec *)a[3],
                     (uint32_t *)a[4], (uint32_t)a[5]);
    case SYS_clock_gettime:
        return clock_gettime((clockid_t)a[0], (struct timespec *)a[1]);
#define REFUSED(call)                                                                              \
    case SYS_##call:                                                                               \
        refuse("syscall(SYS_" #call ")");
#ifdef SYS_poll
        REFUSED(poll)
        REFUSED(select)
        REFUSED(epoll_wait)
        REFUSED(time)
        REFUSED(alarm)
#endif
        REFUSED(ppoll)
        REFUSED(pselect6)
        REFUSED(epoll_pwait)
#ifdef SYS_epoll_pwait2
        REFUSED(epoll_pwait2)
#endif
#ifdef SYS_futex_waitv
        REFUSED(futex_waitv)
#endif
        REFUSED(io_uring_enter)
        REFUSED(nanosleep)
        REFUSED(clock_nanosleep)
        REFUSED(gettimeofday)
        REFUSED(timerfd_create)
        REFUSED(timer_create)
        REFUSED(setitimer)
        REFUSED(recvmmsg)
        REFUSED(rt_sigtimedwait)
        REFUSED(semtimedop)
        REFUSED(mq_timedreceive)
        REFUSED(mq_timedsend)
        REFUSED(sched_setaffinity)
    default:
        return REAL(syscall)(number, a[0], a[1], a[2], a[3], a[4], a[5]);
    }
}

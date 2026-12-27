// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

// The program the tests of tests/system run on the clock: `probe SUBJECT` waits by one kind of call
// and prints what it saw. Its figures are the clock's, so each has one right value.

#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <linux/futex.h>
#include <netinet/in.h>
#include <poll.h>
#include <pthread.h>
#include <semaphore.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/prctl.h>
#include <sys/select.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <sys/timerfd.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define MS 1000000LL

static const char *self;

static int64_t clock_now(clockid_t clock) {
    struct timespec at;
    clock_gettime(clock, &at);
    return at.tv_sec * 1000 * MS + at.tv_nsec;
}

static int64_t now(void) { return clock_now(CLOCK_MONOTONIC); }

static struct timespec of_ns(int64_t ns) {
    return (struct timespec){.tv_sec = ns / (1000 * MS), .tv_nsec = ns % (1000 * MS)};
}

static void must(int is_right, const char *what) {
    if (!is_right) {
        perror(what);
        exit(1);
    }
}

// How long the wait `call` lasted, and what it answered.
#define TOLD(name, call)                                                                           \
    do {                                                                                           \
        int64_t began = now();                                                                     \
        errno = 0;                                                                                 \
        long answer = (long)(call);                                                                \
        int failure = answer < 0 ? errno : 0;                                                      \
        printf("%s %ld %s %lld\n", name, answer, failure ? strerrorname_np(failure) : "-",         \
               (long long)(now() - began));                                                        \
    } while (0)

// Work the host's load stretches, and which takes far longer than the waits beside it.
static void work(void) {
    static volatile uint64_t done;
    for (uint64_t i = 0; i < 200000000; i++) {
        done += i;
    }
}

static void sleeps(void) {
    struct timespec hour = {.tv_sec = 3600};
    struct timespec at = of_ns(clock_now(CLOCK_REALTIME) + 5 * MS);
    TOLD("nanosleep", nanosleep(&hour, NULL));
    TOLD("clock_nanosleep", clock_nanosleep(CLOCK_REALTIME, TIMER_ABSTIME, &at, NULL));
    TOLD("usleep", usleep(1500));
    TOLD("sleep", sleep(2));
}

static void calendar(void) {
    int64_t ahead = clock_now(CLOCK_REALTIME) - now();
    time_t began = time(NULL);
    sleep(86400);
    struct timeval day;
    gettimeofday(&day, NULL);
    printf("ahead %lld\n", (long long)(clock_now(CLOCK_REALTIME) - now() - ahead));
    printf("time %lld\n", (long long)(time(NULL) - began));
    printf("gettimeofday %lld\n", (long long)(day.tv_sec - began));
}

static void descriptors(void) {
    int pipes[2];
    must(pipe(pipes) == 0, "pipe");
    struct pollfd wanted = {.fd = pipes[0], .events = POLLIN, .revents = POLLIN};
    TOLD("poll", poll(&wanted, 1, 7));
    printf("revents %d\n", wanted.revents);
    struct timespec ask = of_ns(3 * MS);
    TOLD("ppoll", ppoll(&wanted, 1, &ask, NULL));
    fd_set in;
    FD_ZERO(&in);
    FD_SET(pipes[0], &in);
    struct timeval time = {.tv_usec = 9000};
    TOLD("select", select(pipes[0] + 1, &in, NULL, NULL, &time));
    printf("set %d left %ld\n", FD_ISSET(pipes[0], &in) != 0, (long)time.tv_usec);
    int epoll = epoll_create1(0);
    struct epoll_event event = {.events = EPOLLIN};
    must(epoll_ctl(epoll, EPOLL_CTL_ADD, pipes[0], &event) == 0, "epoll_ctl");
    TOLD("epoll_wait", epoll_wait(epoll, &event, 1, 11));
    must(write(pipes[1], "x", 1) == 1, "write");
    TOLD("ready", epoll_wait(epoll, &event, 1, 11));
}

static pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t changed;
static int is_changed;

static void *changes(void *unused) {
    (void)unused;
    usleep(5000);
    pthread_mutex_lock(&mutex);
    is_changed = 1;
    pthread_cond_signal(&changed);
    pthread_mutex_unlock(&mutex);
    return NULL;
}

static int wait_for_change(int64_t deadline) {
    struct timespec at = of_ns(deadline);
    int ended = 0;
    pthread_mutex_lock(&mutex);
    while (!is_changed && ended == 0) {
        ended = pthread_cond_timedwait(&changed, &mutex, &at);
    }
    pthread_mutex_unlock(&mutex);
    return ended == ETIMEDOUT ? 1 : ended;
}

static void conditions(void) {
    clockid_t clocks[] = {CLOCK_REALTIME, CLOCK_MONOTONIC};
    for (int i = 0; i < 2; i++) {
        pthread_condattr_t attributes;
        pthread_condattr_init(&attributes);
        pthread_condattr_setclock(&attributes, clocks[i]);
        pthread_cond_init(&changed, &attributes);
        is_changed = 0;
        TOLD("timed out", wait_for_change(clock_now(clocks[i]) + 10 * MS));
        pthread_t thread;
        pthread_create(&thread, NULL, changes, NULL);
        TOLD("changed", wait_for_change(clock_now(clocks[i]) + 10 * MS));
        pthread_join(thread, NULL);
        pthread_cond_destroy(&changed);
    }
    sem_t semaphore;
    sem_init(&semaphore, 0, 0);
    struct timespec at = of_ns(clock_now(CLOCK_REALTIME) + 4 * MS);
    TOLD("sem_timedwait", sem_timedwait(&semaphore, &at));
}

static void futexes(void) {
    static uint32_t word = 1;
    struct timespec ask = of_ns(6 * MS);
    TOLD("relative", syscall(SYS_futex, &word, FUTEX_WAIT_PRIVATE, 1, &ask, NULL, 0));
    struct timespec at = of_ns(now() + 8 * MS);
    TOLD("absolute", syscall(SYS_futex, &word, FUTEX_WAIT_BITSET_PRIVATE, 1, &at, NULL,
                             FUTEX_BITSET_MATCH_ANY));
    TOLD("past", syscall(SYS_futex, &word, FUTEX_WAIT_BITSET_PRIVATE, 1, &at, NULL,
                         FUTEX_BITSET_MATCH_ANY));
    TOLD("moved on", syscall(SYS_futex, &word, FUTEX_WAIT_PRIVATE, 2, &ask, NULL, 0));
}

static void *sleeps_and_says(void *ms) {
    usleep((useconds_t)(intptr_t)ms * 1000);
    printf("%ld\n", (long)(intptr_t)ms);
    return NULL;
}

static void order(void) {
    pthread_t threads[8];
    for (intptr_t i = 0; i < 8; i++) {
        pthread_create(&threads[i], NULL, sleeps_and_says, (void *)(8 - i));
    }
    for (int i = 0; i < 8; i++) {
        pthread_join(threads[i], NULL);
    }
}

static int worked[2];

static void *works_and_says(void *unused) {
    (void)unused;
    work();
    must(write(worked[1], "x", 1) == 1, "write");
    return NULL;
}

static void busy(void) {
    must(pipe(worked) == 0, "pipe");
    pthread_t thread;
    pthread_create(&thread, NULL, works_and_says, NULL);
    struct pollfd wanted = {.fd = worked[0], .events = POLLIN};
    TOLD("poll", poll(&wanted, 1, 1));
    pthread_join(thread, NULL);
}

static void *works_and_tells_the_time(void *at) {
    work();
    *(int64_t *)at = now();
    return NULL;
}

// Waits by reading the time until it is there, beside a thread that works.
static void spins(void) {
    int64_t began = now();
    int64_t worked_at;
    pthread_t thread;
    pthread_create(&thread, NULL, works_and_tells_the_time, &worked_at);
    while (now() < began + 2 * MS) {
    }
    printf("spun %lld\n", (long long)(now() - began));
    pthread_join(thread, NULL);
    printf("worked %lld\n", (long long)(worked_at - began));
}

static void set_read_time(int fd, int64_t ms) {
    struct timeval time = {.tv_sec = ms / 1000, .tv_usec = ms % 1000 * 1000};
    must(setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &time, sizeof time) == 0, "SO_RCVTIMEO");
}

static void bind_to_loopback(int fd, struct sockaddr_in *at) {
    *at = (struct sockaddr_in){.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    socklen_t size = sizeof *at;
    must(bind(fd, (struct sockaddr *)at, size) == 0, "bind");
    must(getsockname(fd, (struct sockaddr *)at, &size) == 0, "getsockname");
}

static void read_times(void) {
    char octet;
    struct sockaddr_in at;
    int datagrams = socket(AF_INET, SOCK_DGRAM, 0);
    bind_to_loopback(datagrams, &at);
    set_read_time(datagrams, 250);
    TOLD("recv", recv(datagrams, &octet, 1, 0));
    TOLD("a duplicate's read", read(dup(datagrams), &octet, 1));
    TOLD("at once", recv(datagrams, &octet, 1, MSG_DONTWAIT));
    must(sendto(datagrams, "x", 1, 0, (struct sockaddr *)&at, sizeof at) == 1, "sendto");
    TOLD("recvfrom", recvfrom(datagrams, &octet, 1, 0, NULL, NULL));
    int listener = socket(AF_INET, SOCK_STREAM, 0);
    bind_to_loopback(listener, &at);
    must(listen(listener, 1) == 0, "listen");
    set_read_time(listener, 30);
    TOLD("accept", accept(listener, NULL, NULL));
}

// The peer writes twice, so its host holds the second back until the first is acknowledged, and
// works before it answers: each read has 1 ms.
static void peers(void) {
    struct sockaddr_in at;
    int listener = socket(AF_INET, SOCK_STREAM, 0);
    bind_to_loopback(listener, &at);
    must(listen(listener, 1) == 0, "listen");
    if (fork() == 0) {
        char octets[4];
        int peer = socket(AF_INET, SOCK_STREAM, 0);
        must(connect(peer, (struct sockaddr *)&at, sizeof at) == 0, "connect");
        for (int i = 0; i < 20; i++) {
            must(write(peer, "ab", 2) == 2, "write");
            must(write(peer, "cd", 2) == 2, "write");
            must(read(peer, octets, 1) == 1, "read");
        }
        work();
        must(write(peer, "ef", 2) == 2, "write");
        _exit(0);
    }
    int accepted = accept(listener, NULL, NULL);
    set_read_time(accepted, 1);
    char octets[4];
    int64_t began = now();
    for (int i = 0; i < 20; i++) {
        for (size_t got = 0; got < 4;) {
            ssize_t read_now = recv(accepted, octets + got, 4 - got, 0);
            must(read_now > 0, "recv");
            got += (size_t)read_now;
        }
        must(write(accepted, "x", 1) == 1, "write");
    }
    printf("exchanges %lld\n", (long long)(now() - began));
    TOLD("after its work", recv(accepted, octets, 4, 0));
    wait(NULL);
}

// The same beside a process that has ended and that nobody has waited for.
static void peers_beside_an_ended(void) {
    pid_t ended = fork();
    if (ended == 0) {
        _exit(0);
    }
    siginfo_t how;
    must(waitid(P_PID, (id_t)ended, &how, WEXITED | WNOWAIT) == 0, "waitid");
    peers();
}

static void child(void) {
    if (fork() == 0) {
        execl(self, self, "sleeps", (char *)NULL);
        _exit(1);
    }
    fflush(stdout);
    int64_t began = now();
    int status;
    wait(&status);
    printf("child %d %lld\n", status, (long long)(now() - began));
}

static void runs_off_the_clock(const char *subject) {
    char *environment[] = {NULL};
    if (fork() == 0) {
        execle(self, self, subject, (char *)NULL, environment);
        _exit(1);
    }
    sleep(1);
    printf("not reached\n");
}

static void off_the_clock(void) { runs_off_the_clock("for-ever"); }

static void off_the_clock_by_another_thread(void) { runs_off_the_clock("first-thread-ends"); }

// Gives back what it is sent, so that whoever sent it knows that this runs.
static void answers(void) {
    char octet;
    while (read(STDIN_FILENO, &octet, 1) == 1) {
        must(write(STDOUT_FILENO, &octet, 1) == 1, "write");
    }
}

static void *answers_and_stays(void *unused) {
    answers();
    pause();
    return unused;
}

static void first_thread_ends(void) {
    pthread_t thread;
    must(pthread_create(&thread, NULL, answers_and_stays, NULL) == 0, "pthread_create");
    pthread_exit(NULL);
}

static void hides(void) {
    must(prctl(PR_SET_DUMPABLE, 0) == 0, "PR_SET_DUMPABLE");
    answers();
    sleep(1);
    printf("not reached\n");
}

int main(int count, char **arguments) {
    static const struct {
        const char *name;
        void (*run)(void);
    } subjects[] = {
        {"sleeps", sleeps},         {"calendar", calendar},
        {"descriptors", descriptors}, {"conditions", conditions},
        {"futexes", futexes},       {"order", order},
        {"busy", busy},             {"read-times", read_times},
        {"peers", peers},           {"child", child},
        {"peers-beside-an-ended", peers_beside_an_ended},
        {"off-the-clock", off_the_clock}, {"spins", spins},
        {"off-the-clock-by-another-thread", off_the_clock_by_another_thread},
        {"first-thread-ends", first_thread_ends}, {"hides", hides},
        {"answers", answers},
    };
    self = arguments[0];
    const char *asked = count > 1 ? arguments[1] : "";
    for (size_t i = 0; i < sizeof subjects / sizeof *subjects; i++) {
        if (strcmp(asked, subjects[i].name) == 0) {
            subjects[i].run();
            return 0;
        }
    }
    if (strcmp(asked, "timer-descriptor") == 0) {
        printf("made %d\n", timerfd_create(CLOCK_MONOTONIC, 0) >= 0);
        return 0;
    }
    if (strcmp(asked, "send-time") == 0) {
        struct timeval time = {.tv_sec = 1};
        int fd = socket(AF_INET, SOCK_STREAM, 0);
        printf("set %d\n", setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &time, sizeof time));
        return 0;
    }
    if (strcmp(asked, "for-ever") == 0) {
        for (;;) {
            pause();
        }
    }
    if (strcmp(asked, "status") == 0) {
        return 7;
    }
    if (strcmp(asked, "signal") == 0) {
        abort();
    }
    fprintf(stderr, "no subject of the name: %s\n", asked);
    return 2;
}

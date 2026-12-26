// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// THE LINK OF OPPROFILE'S GET: a relay on loopback between the querier (op_probe -o get, which connects to it)
// and the queryable (op_probe -o queryable, which it connects to), so that the querier receives each get's
// answer, its Responses and its ResponseFinal, in ONE write (scripts/pico-compare.sh opprofile).
//
// Why. Both libraries' queryables send a get's Response and its ResponseFinal as two batches, each with a send of
// its own. Whether the querier's read task finds the second already in the socket when it reads the first is how
// the two processes were scheduled: read once, the get costs the read task one turn; read twice, two turns, each
// with its wait, its look at the link and its clock. The instructions per get then follow the host, not the code
// (two runs of one tree read 1.08 and 1.20). The relay makes the arrival a function of the protocol: what the
// queryable sends while a get is outstanding is held, and released in one write when that get's ResponseFinal
// is among it, so every get reaches the querier as one readable event, on both arms alike. No timer is involved:
// the release is the arrival of the final, an event of the stream itself.
//
// The stream. A unicast stream link carries each transport batch behind its length, two bytes little endian; the
// relay reads and writes whole batches and changes none. Of a batch it reads only what it needs:
//   * a Frame (transport id 0x05; its sequence number, then its extensions when the Z flag 0x80 is set) whose
//     first network message is a Request (id 0x1C) sent by the querier: the request id that follows the header
//     is outstanding from then;
//   * a batch the queryable sends whose first network message is a ResponseFinal (id 0x1A) of an outstanding
//     id, or that ENDS with one (the header 0x1A with no extension, then the id): that id is answered. So a
//     ResponseFinal sent in a batch of its own, with or without its QoS extension, and one sent behind its
//     Responses in the same batch both end it; a final behind its Responses that carries an extension is not
//     found, its get is held until the querier's timeout, and the run says so (releases short of requests).
// While an id is outstanding every batch of the queryable is held, in order; when none is left the held
// batches are written to the querier in one send. Any other batch passes at once, in the order it came, with
// what one read brought written in one send. The querier's batches pass at once.
//
// The declarations a session is told (op_probe -o declare-recv, its peer count_sub -N 0 -D) come the same way, each a
// batch of its own, and the session read them in as many turns as the host made of them. With -u SUFFIX the relay
// holds from the peer's first declaration of a subscriber or of one's end to the declaration of the subscriber on the
// key that ends in SUFFIX, that one included, and the program says when it takes them: it makes a second connection
// to the port, on which the relay writes a byte once it holds them all; the byte the program answers with releases
// them, in one write. What the program does before that byte lies before the first of them reached it.
//
//   get_relay -l LISTEN_PORT -c CONNECT_PORT [-u SUFFIX]
//
// listens on 127.0.0.1:LISTEN_PORT, or with 0 on a port the system chooses, says "get_relay listening
// port=<n>" with the port it holds once it listens (the one who started it reads the port there, so no
// port chosen in advance can be another run's), takes one connection,
// connects to 127.0.0.1:CONNECT_PORT, and relays until either side closes or SIGTERM; the last line is
//
//   get_relay requests=<n> finals=<n> releases=<n> held=<batches held> passed=<n> overflows=<n> untracked=<n>
//             ended=<why>
//
// With -u, requests and releases are the held declarations' own: 1 each once they all came and were written.
// Otherwise requests are the Requests seen, finals the outstanding ids answered, releases the held runs written (one per
// get when each get was answered before the next was asked, as op_probe's are), overflows the held runs written
// early because they outgrew the relay's room, untracked the Requests seen while OUTSTANDING_MAX were open;
// ended is querier-closed (the run's end), queryable-closed, stopped (SIGTERM), accept-failed, poll-failed,
// or the side whose read or write failed (querier-read-failed, queryable-write-failed, program-failed, ...).
// Exit 0 after relaying, 1 when it could not listen, accept or connect, 2 on a wrong argument.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

#define LEN_BYTES 2u
#define BATCH_MAX 65535u
#define UNIT_MAX (LEN_BYTES + BATCH_MAX)
#define STREAM_ROOM (4u * UNIT_MAX)
#define HELD_ROOM (16u * UNIT_MAX)
#define OUTSTANDING_MAX 64u
#define ZINT_MAX 9u

#define TRANSPORT_FRAME 0x05u
#define FLAG_Z 0x80u
#define NETWORK_REQUEST 0x1Cu
#define NETWORK_RESPONSE_FINAL 0x1Au
#define NETWORK_DECLARE 0x1Eu
#define DECLARES_KEY 0x00u
#define DECLARES_SUBSCRIBER 0x02u
#define ENDS_SUBSCRIBER 0x03u
// Of a Declare, an interest id follows; of a declaration, its key has a suffix.
#define FLAG_N 0x20u
#define ID_MASK 0x1Fu

static volatile sig_atomic_t stopping;

static unsigned long requests, finals, releases, held_batches, passed, overflows, untracked;

// The declarations of -u: none came, some are held, all are, and all were written.
static enum { TOLD_NONE, TOLD_SOME, TOLD_ALL, TOLD_WRITTEN } told;
static const char *last_suffix;
static uint64_t last_key;
static int last_key_known;

static uint64_t outstanding[OUTSTANDING_MAX];
static size_t open_ids;

// What one direction has read and not yet relayed: whole batches are taken from its front.
struct stream {
    uint8_t bytes[STREAM_ROOM];
    size_t len;
};

static struct stream from_asker, from_answerer;
static uint8_t held[HELD_ROOM];
static size_t held_len;
static uint8_t passing[STREAM_ROOM];
static size_t passing_len;

static void on_term(int signo) {
    (void)signo;
    stopping = 1;
}

// A zenoh zint: seven bits a byte, low first, the high bit saying another follows; the ninth byte is whole.
static int read_zint(const uint8_t *b, size_t len, size_t *pos, uint64_t *value) {
    uint64_t v = 0;
    for (unsigned i = 0; i < ZINT_MAX; i++) {
        if (*pos >= len) return -1;
        const uint8_t byte = b[(*pos)++];
        if (i == ZINT_MAX - 1) {
            v |= (uint64_t)byte << (7u * i);
            *value = v;
            return 0;
        }
        v |= (uint64_t)(byte & 0x7Fu) << (7u * i);
        if ((byte & 0x80u) == 0) {
            *value = v;
            return 0;
        }
    }
    return -1;
}

static size_t write_zint(uint64_t v, uint8_t *out) {
    size_t n = 0;
    while (v > 0x7Fu && n < ZINT_MAX - 1) {
        out[n++] = (uint8_t)((v & 0x7Fu) | 0x80u);
        v >>= 7;
    }
    out[n++] = (uint8_t)v;
    return n;
}

// Past a chain of extensions: each a header (Z 0x80 another follows; encoding in bits 6..5: unit, zint, bytes).
static int skip_extensions(const uint8_t *b, size_t len, size_t *pos) {
    for (;;) {
        if (*pos >= len) return -1;
        const uint8_t header = b[(*pos)++];
        uint64_t value;
        switch ((header >> 5) & 0x3u) {
            case 0:
                break;
            case 1:
                if (read_zint(b, len, pos, &value) < 0) return -1;
                break;
            case 2:
                if (read_zint(b, len, pos, &value) < 0 || value > len - *pos) return -1;
                *pos += (size_t)value;
                break;
            default:
                return -1;
        }
        if ((header & FLAG_Z) == 0) return 0;
    }
}

// The offset of the first network message of a Frame batch; -1 for a batch that is no Frame or holds none.
static long first_message(const uint8_t *b, size_t len) {
    size_t pos = 1;
    uint64_t sn;
    if (len < 2 || (b[0] & ID_MASK) != TRANSPORT_FRAME) return -1;
    if (read_zint(b, len, &pos, &sn) < 0) return -1;
    if ((b[0] & FLAG_Z) != 0 && skip_extensions(b, len, &pos) < 0) return -1;
    if (pos >= len) return -1;
    return (long)pos;
}

// Whether a batch carries the ResponseFinal of request id rid: as its first network message, or as its last bytes.
static int answers(const uint8_t *b, size_t len, uint64_t rid) {
    const long at = first_message(b, len);
    if (at < 0) return 0;
    if ((b[at] & ID_MASK) == NETWORK_RESPONSE_FINAL) {
        size_t pos = (size_t)at + 1;
        uint64_t first;
        if (read_zint(b, len, &pos, &first) == 0 && first == rid) return 1;
    }
    uint8_t tail[1 + ZINT_MAX];
    tail[0] = NETWORK_RESPONSE_FINAL;
    const size_t n = 1 + write_zint(rid, tail + 1);
    return len >= n && memcmp(b + len - n, tail, n) == 0;
}

// What a batch adds to the declarations of -u, read message by message for as long as they are Declares of a key or of
// a subscriber: the last subscriber names its key whole, or by the id an earlier Declare gave the key.
static void note_told(const uint8_t *b, size_t len) {
    const long at = first_message(b, len);
    size_t pos = at < 0 ? len : (size_t)at;
    while (pos < len && (b[pos] & ID_MASK) == NETWORK_DECLARE) {
        const uint8_t header = b[pos++];
        uint64_t id, scope = 0, named = 0;
        if ((header & FLAG_N) != 0 && read_zint(b, len, &pos, &id) < 0) return;
        if ((header & FLAG_Z) != 0 && skip_extensions(b, len, &pos) < 0) return;
        if (pos >= len) return;
        const uint8_t declares = b[pos++];
        const uint8_t kind = declares & ID_MASK;
        if (kind > ENDS_SUBSCRIBER || read_zint(b, len, &pos, &id) < 0) return;
        int last = 0;
        if (kind == DECLARES_KEY || kind == DECLARES_SUBSCRIBER) {
            if (read_zint(b, len, &pos, &scope) < 0) return;
            if ((declares & FLAG_N) != 0) {
                if (read_zint(b, len, &pos, &named) < 0 || named > len - pos) return;
                pos += (size_t)named;
            }
            const size_t suffix = strlen(last_suffix);
            last = named >= suffix ? memcmp(b + pos - suffix, last_suffix, suffix) == 0
                                   : named == 0 && last_key_known && scope == last_key;
        }
        if ((declares & FLAG_Z) != 0 && skip_extensions(b, len, &pos) < 0) return;
        if (kind == DECLARES_KEY && last) {
            last_key = id;
            last_key_known = 1;
        }
        if (kind == DECLARES_SUBSCRIBER || kind == ENDS_SUBSCRIBER) told = TOLD_SOME;
        if (kind == DECLARES_SUBSCRIBER && last) {
            told = TOLD_ALL;
            requests++;
            return;
        }
    }
}

static int send_all(int fd, const uint8_t *p, size_t n) {
    while (n > 0) {
        const ssize_t sent = send(fd, p, n, MSG_NOSIGNAL);
        if (sent < 0) {
            if (errno == EINTR) continue;
            return -1;
        }
        p += sent;
        n -= (size_t)sent;
    }
    return 0;
}

static int flush_passing(int asker) {
    if (passing_len == 0) return 0;
    const int rc = send_all(asker, passing, passing_len);
    passing_len = 0;
    return rc;
}

static int release_held(int asker) {
    if (held_len == 0) return 0;
    if (flush_passing(asker) < 0) return -1;
    const int rc = send_all(asker, held, held_len);
    held_len = 0;
    return rc;
}

// The length of the whole batch at offset off of a stream with its two bytes, or 0 while it is not all read.
static size_t unit_at(const struct stream *s, size_t off) {
    if (s->len - off < LEN_BYTES) return 0;
    const size_t unit = LEN_BYTES + ((size_t)s->bytes[off] | ((size_t)s->bytes[off + 1] << 8));
    return s->len - off >= unit ? unit : 0;
}

static void drop_front(struct stream *s, size_t n) {
    memmove(s->bytes, s->bytes + n, s->len - n);
    s->len -= n;
}

// A Request's id, outstanding from the batch that carries it as its first network message.
static void note_request(const uint8_t *batch, size_t len) {
    const long at = first_message(batch, len);
    if (at < 0 || (batch[at] & ID_MASK) != NETWORK_REQUEST) return;
    size_t pos = (size_t)at + 1;
    uint64_t rid;
    if (read_zint(batch, len, &pos, &rid) < 0) return;
    requests++;
    if (open_ids < OUTSTANDING_MAX) {
        outstanding[open_ids++] = rid;
    } else {
        untracked++;
    }
}

// The querier's batches: every Request's id is outstanding before the batches one read brought pass on, in one
// send.
static int relay_asker(int answerer) {
    size_t through = 0, unit;
    while ((unit = unit_at(&from_asker, through)) != 0) {
        note_request(from_asker.bytes + through + LEN_BYTES, unit - LEN_BYTES);
        through += unit;
    }
    if (through == 0) return 0;
    const int rc = send_all(answerer, from_asker.bytes, through);
    drop_front(&from_asker, through);
    return rc;
}

// The queryable's batches: held while an id is outstanding and released in one send once none is; the others
// pass, what one read brought in one send.
static int relay_answerer(int asker) {
    size_t through = 0, unit;
    while ((unit = unit_at(&from_answerer, through)) != 0) {
        const uint8_t *whole = from_answerer.bytes + through;
        const uint8_t *batch = whole + LEN_BYTES;
        const size_t len = unit - LEN_BYTES;
        through += unit;
        if (last_suffix != NULL && told < TOLD_ALL) note_told(batch, len);
        if (last_suffix != NULL ? told == TOLD_NONE || told == TOLD_WRITTEN : open_ids == 0) {
            if (passing_len + unit > sizeof passing && flush_passing(asker) < 0) return -1;
            memcpy(passing + passing_len, whole, unit);
            passing_len += unit;
            passed++;
            continue;
        }
        if (held_len + unit > sizeof held) {
            overflows++;
            if (release_held(asker) < 0) return -1;
        }
        memcpy(held + held_len, whole, unit);
        held_len += unit;
        held_batches++;
        if (last_suffix != NULL) continue;
        for (size_t i = 0; i < open_ids; i++) {
            if (answers(batch, len, outstanding[i])) {
                outstanding[i] = outstanding[--open_ids];
                finals++;
                break;
            }
        }
        if (open_ids == 0) {
            releases++;
            if (release_held(asker) < 0) return -1;
        }
    }
    drop_front(&from_answerer, through);
    return flush_passing(asker);
}

// Read what a socket holds onto the back of a stream: 1 read, 0 the peer closed, -1 an error.
static int read_into(int fd, struct stream *s) {
    if (s->len == sizeof s->bytes) return -1;
    for (;;) {
        const ssize_t got = recv(fd, s->bytes + s->len, sizeof s->bytes - s->len, 0);
        if (got > 0) {
            s->len += (size_t)got;
            return 1;
        }
        if (got == 0) return 0;
        if (errno != EINTR) return -1;
        if (stopping) return 0;
    }
}

static void no_delay(int fd) {
    const int on = 1;
    (void)setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &on, sizeof on);
}

// A port number; 0 only where the system may choose (allow_any).
static int parse_port(const char *text, int allow_any, uint16_t *port) {
    char *end = NULL;
    errno = 0;
    const unsigned long value = strtoul(text, &end, 10);
    if (errno != 0 || end == text || *end != '\0' || (value == 0 && !allow_any) || value > 65535) return -1;
    *port = (uint16_t)value;
    return 0;
}

static struct sockaddr_in loopback(uint16_t port) {
    struct sockaddr_in addr;
    memset(&addr, 0, sizeof addr);
    addr.sin_family = AF_INET;
    addr.sin_port = htons(port);
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    return addr;
}

// The program's second connection (-u): taken when it comes, told once every declaration is held, and answered by the
// byte that releases them.
static int hear_program(struct pollfd *program, int *taken, int asker) {
    if (!*taken) {
        const int link = accept(program->fd, NULL, NULL);
        if (link < 0) return errno == EINTR ? 0 : -1;
        close(program->fd);
        program->fd = link;
        *taken = 1;
        return 0;
    }
    uint8_t byte;
    if (recv(program->fd, &byte, 1, 0) != 1) {
        close(program->fd);
        program->fd = -1;
        return 0;
    }
    if (told != TOLD_ALL) return 0;
    told = TOLD_WRITTEN;
    releases++;
    return release_held(asker);
}

// The last line, with why the relay ended.
static void summary(const char *ended) {
    printf("get_relay requests=%lu finals=%lu releases=%lu held=%lu passed=%lu overflows=%lu untracked=%lu "
           "ended=%s\n",
           requests, finals, releases, held_batches, passed, overflows, untracked, ended);
    fflush(stdout);
}

// Why one side's read or write ended the relay: SIGTERM first, as a read it interrupts reads as a close.
static const char *end_of(int got, const char *closed, const char *failed) {
    if (stopping) return "stopped";
    return got == 0 ? closed : failed;
}

int main(int argc, char **argv) {
    uint16_t listen_port = 0, connect_port = 0;
    int listen_given = 0, opt;
    while ((opt = getopt(argc, argv, "l:c:u:")) != -1) {
        switch (opt) {
            case 'l':
                if (parse_port(optarg, 1, &listen_port) < 0) return 2;
                listen_given = 1;
                break;
            case 'c':
                if (parse_port(optarg, 0, &connect_port) < 0) return 2;
                break;
            case 'u':
                last_suffix = optarg;
                break;
            default:
                fprintf(stderr, "usage: get_relay -l LISTEN_PORT -c CONNECT_PORT [-u SUFFIX]\n");
                return 2;
        }
    }
    if (!listen_given || connect_port == 0 || (last_suffix != NULL && *last_suffix == '\0')) {
        fprintf(stderr, "usage: get_relay -l LISTEN_PORT -c CONNECT_PORT [-u SUFFIX]\n");
        return 2;
    }
    struct sigaction term;
    memset(&term, 0, sizeof term);
    term.sa_handler = on_term;
    sigemptyset(&term.sa_mask);
    (void)sigaction(SIGTERM, &term, NULL);

    const int listener = socket(AF_INET, SOCK_STREAM, 0);
    const int reuse = 1;
    const struct sockaddr_in here = loopback(listen_port);
    struct sockaddr_in held;
    socklen_t held_len = sizeof held;
    if (listener < 0 || setsockopt(listener, SOL_SOCKET, SO_REUSEADDR, &reuse, sizeof reuse) < 0 ||
        bind(listener, (const struct sockaddr *)&here, sizeof here) < 0 || listen(listener, 1) < 0 ||
        getsockname(listener, (struct sockaddr *)&held, &held_len) < 0) {
        printf("get_relay: unable to listen on port %u: %s\n", (unsigned)listen_port, strerror(errno));
        return 1;
    }
    printf("get_relay listening port=%u\n", (unsigned)ntohs(held.sin_port));
    fflush(stdout);
    int asker;
    do {
        asker = accept(listener, NULL, NULL);
    } while (asker < 0 && errno == EINTR && !stopping);
    if (last_suffix == NULL || asker < 0) close(listener);
    if (asker < 0) {
        printf("get_relay: no querier connected\n");
        summary(stopping ? "stopped" : "accept-failed");
        return 1;
    }
    const int answerer = socket(AF_INET, SOCK_STREAM, 0);
    const struct sockaddr_in there = loopback(connect_port);
    if (answerer < 0 || connect(answerer, (const struct sockaddr *)&there, sizeof there) < 0) {
        printf("get_relay: unable to connect to port %u: %s\n", (unsigned)connect_port, strerror(errno));
        close(asker);
        return 1;
    }
    no_delay(asker);
    no_delay(answerer);

    struct pollfd fds[3] = {{asker, POLLIN, 0}, {answerer, POLLIN, 0}, {last_suffix != NULL ? listener : -1, POLLIN, 0}};
    int taken = 0, said = 0;
    const char *ended = "stopped";
    while (!stopping) {
        if (taken && !said && told == TOLD_ALL) {
            said = 1;
            if (send_all(fds[2].fd, (const uint8_t *)"h", 1) < 0) {
                ended = "program-write-failed";
                break;
            }
        }
        if (poll(fds, 3, -1) < 0) {
            if (errno == EINTR) continue;
            ended = "poll-failed";
            break;
        }
        if (fds[0].revents != 0) {
            const int got = read_into(asker, &from_asker);
            if (got <= 0) {
                ended = end_of(got, "querier-closed", "querier-read-failed");
                break;
            }
            if (relay_asker(answerer) < 0) {
                ended = "queryable-write-failed";
                break;
            }
        }
        if (fds[1].revents != 0) {
            const int got = read_into(answerer, &from_answerer);
            if (got <= 0) {
                ended = end_of(got, "queryable-closed", "queryable-read-failed");
                break;
            }
            if (relay_answerer(asker) < 0) {
                ended = "querier-write-failed";
                break;
            }
        }
        if (fds[2].revents != 0 && hear_program(&fds[2], &taken, asker) < 0) {
            ended = "program-failed";
            break;
        }
    }
    (void)release_held(asker);
    shutdown(asker, SHUT_RDWR);
    shutdown(answerer, SHUT_RDWR);
    close(asker);
    close(answerer);
    if (fds[2].fd >= 0) close(fds[2].fd);
    summary(ended);
    return 0;
}
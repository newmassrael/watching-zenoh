// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// A router node and nothing else, opened through the zenoh-c ABI, for the engine form of the router
// pair (scripts/host-bench/ap_matrix.py run --router-engines): the same source linked once against
// the library on the tokio engine and once against the library on the cooperative engine.
//
//   router_node serve --config PATH --listen ENDPOINT [--connect ENDPOINT]
//   router_node probe --connect ENDPOINT --zid HEX
//
// serve opens the session the configuration file states, and holds that the library read the
// document as the run wrote it, each failure a non-zero exit with a line naming what it read:
//
//   * the configuration read back (zc_config_get_from_str) gives the mode "router", the one listen
//     endpoint and the one connect endpoint the run named, and multicast scouting off (exit 2);
//   * the session opens (exit 3);
//   * with --connect, the session lists a router (z_info_routers_zid) within ROUTER_LINK_S: the
//     endpoint it dials answered as a router (exit 4).
//
// It then prints "router_node: ready zid=<32 hex digits, the zid's bytes in order>" and serves
// until SIGTERM or SIGINT.
//
// probe opens a client session that dials ENDPOINT and must list exactly one router, of the zid HEX
// (exit 5; exit 3 when no session opens): what the node there says it is to a client, its role and
// its listener, read with z_info as zenoh-c's z_info example reads them. It is a process of its own,
// so that what a client session costs is in none of the serving node's figures (its heap, its CPU,
// its resident set).
//
// Built with -DROUTER_NODE_SELFTEST it links no zenoh library and runs the reading of its arguments
// and of a configuration value against fixtures; ap_matrix.py --selftest builds and runs it so.
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// What a run asked of the program.
struct args {
    const char *role;
    const char *config;
    const char *listen;
    const char *connect;
    const char *zid;
};

// The arguments read into *a: NULL, or why they are refused.
static const char *read_args(int argc, char **argv, struct args *a) {
    memset(a, 0, sizeof *a);
    if (argc < 2) return "no role: serve or probe";
    a->role = argv[1];
    const int serve = strcmp(a->role, "serve") == 0;
    if (!serve && strcmp(a->role, "probe") != 0) return "the role is serve or probe";
    for (int i = 2; i < argc; i += 2) {
        const char **into = NULL;
        if (strcmp(argv[i], "--config") == 0) {
            into = &a->config;
        } else if (strcmp(argv[i], "--listen") == 0) {
            into = &a->listen;
        } else if (strcmp(argv[i], "--connect") == 0) {
            into = &a->connect;
        } else if (strcmp(argv[i], "--zid") == 0) {
            into = &a->zid;
        } else {
            return "an option that is not --config, --listen, --connect or --zid";
        }
        if (i + 1 >= argc || argv[i + 1][0] == '\0') return "an option with no value";
        if (*into != NULL) return "an option given twice";
        *into = argv[i + 1];
    }
    if (serve) {
        if (a->config == NULL || a->listen == NULL) return "serve takes --config and --listen";
        if (a->zid != NULL) return "serve takes no --zid";
    } else {
        if (a->connect == NULL || a->zid == NULL) return "probe takes --connect and --zid";
        if (a->config != NULL || a->listen != NULL) return "probe takes no --config and no --listen";
        if (strlen(a->zid) != 32 || strspn(a->zid, "0123456789abcdef") != 32) {
            return "the zid is 32 lowercase hex digits";
        }
    }
    return NULL;
}

// Whether the JSON value got (got_len bytes) is want, white space outside a string aside: the
// library writes a value back in a spelling of its own.
static int same_value(const char *got, size_t got_len, const char *want) {
    size_t i = 0, j = 0;
    const size_t want_len = strlen(want);
    int in_string = 0;
    for (;;) {
        if (!in_string) {
            while (i < got_len && strchr(" \t\r\n", got[i]) != NULL) i++;
            while (j < want_len && strchr(" \t\r\n", want[j]) != NULL) j++;
        }
        if (i == got_len || j == want_len) return i == got_len && j == want_len;
        if (got[i] != want[j]) return 0;
        if (got[i] == '"') {
            in_string = !in_string;
        } else if (in_string && got[i] == '\\') {
            i++;
            j++;
            if (i == got_len || j == want_len || got[i] != want[j]) return 0;
        }
        i++;
        j++;
    }
}

// The zid's bytes, in order, as 32 lowercase hex digits.
static void zid_hex(const uint8_t id[16], char out[33]) {
    for (int k = 0; k < 16; k++) snprintf(out + 2 * k, 3, "%02x", id[k]);
}

// A JSON string of text, and a JSON list of that one string.
static void json_string(char *out, size_t n, const char *text) { snprintf(out, n, "\"%s\"", text); }
static void json_list(char *out, size_t n, const char *text) { snprintf(out, n, "[\"%s\"]", text); }

#ifdef ROUTER_NODE_SELFTEST

static int passed, failed;

static void expect(const char *what, int ok) {
    if (ok) {
        passed++;
    } else {
        failed++;
        printf("router_node selftest FAIL: %s\n", what);
    }
}

static const char *read_of(int argc, const char **argv) {
    struct args a;
    return read_args(argc, (char **)argv, &a);
}

int main(void) {
    const char *serve[] = {"router_node", "serve", "--config", "r.json5", "--listen", "tcp/127.0.0.1:7447"};
    const char *serve_dial[] = {"router_node", "serve",  "--config", "r.json5", "--listen", "tcp/127.0.0.1:7447",
                                "--connect",   "tcp/127.0.0.1:7448"};
    const char *probe[] = {"router_node", "probe", "--connect", "tcp/127.0.0.1:7447", "--zid",
                           "0123456789abcdef0123456789abcdef"};
    struct args a;
    expect("serve with a document and a listener is read",
           read_args(6, (char **)serve, &a) == NULL && strcmp(a.listen, "tcp/127.0.0.1:7447") == 0 &&
               a.connect == NULL);
    expect("serve that dials a router is read with its endpoint",
           read_args(8, (char **)serve_dial, &a) == NULL && strcmp(a.connect, "tcp/127.0.0.1:7448") == 0);
    expect("probe with an endpoint and a zid is read", read_args(6, (char **)probe, &a) == NULL);
    const char *no_role[] = {"router_node"};
    const char *bad_role[] = {"router_node", "route", "--config", "r.json5"};
    const char *unknown[] = {"router_node", "serve", "--config", "r.json5", "--listen", "tcp/a:1", "-c", "x"};
    const char *no_value[] = {"router_node", "serve", "--config", "r.json5", "--listen"};
    const char *twice[] = {"router_node", "serve",   "--config", "r.json5",
                           "--listen",    "tcp/a:1", "--listen", "tcp/b:2"};
    const char *no_listen[] = {"router_node", "serve", "--config", "r.json5"};
    const char *probe_doc[] = {"router_node", "probe", "--connect", "tcp/a:1", "--zid",
                               "0123456789abcdef0123456789abcdef", "--config", "r.json5"};
    const char *short_zid[] = {"router_node", "probe", "--connect", "tcp/a:1", "--zid", "0123"};
    const char *upper_zid[] = {"router_node", "probe", "--connect", "tcp/a:1", "--zid",
                               "0123456789ABCDEF0123456789abcdef"};
    expect("no role is refused", read_of(1, no_role) != NULL);
    expect("a role that is neither is refused", read_of(4, bad_role) != NULL);
    expect("an option of another program is refused", read_of(8, unknown) != NULL);
    expect("an option with no value is refused", read_of(5, no_value) != NULL);
    expect("an option given twice is refused", read_of(8, twice) != NULL);
    expect("serve with no listener is refused", read_of(4, no_listen) != NULL);
    expect("probe with a document is refused", read_of(8, probe_doc) != NULL);
    expect("a zid of other than 32 digits is refused", read_of(6, short_zid) != NULL);
    expect("a zid with uppercase digits is refused", read_of(6, upper_zid) != NULL);

    char want[128];
    json_list(want, sizeof want, "tcp/127.0.0.1:7447");
    const char *spaced = "[ \"tcp/127.0.0.1:7447\" ]";
    expect("a list read back with spaces is the list written", same_value(spaced, strlen(spaced), want));
    const char *other = "[\"tcp/127.0.0.1:7448\"]";
    expect("another endpoint is not the one written", !same_value(other, strlen(other), want));
    const char *two = "[\"tcp/127.0.0.1:7447\",\"tcp/127.0.0.1:7448\"]";
    expect("two endpoints are not the one written", !same_value(two, strlen(two), want));
    json_string(want, sizeof want, "router");
    expect("the mode read back is the mode written", same_value("\"router\"", 8, want));
    expect("another mode is not", !same_value("\"peer\"", 6, want));
    expect("a space inside a string is kept", !same_value("\"rou ter\"", 9, want));
    expect("a prefix of the value is not the value", !same_value("\"router\"", 7, want));
    expect("a bare word is compared as written",
           same_value(" false ", 7, "false") && !same_value("true", 4, "false"));

    uint8_t id[16];
    for (int k = 0; k < 16; k++) id[k] = (uint8_t)(k * 17);
    char hex[33];
    zid_hex(id, hex);
    expect("a zid is its bytes in order, two lowercase digits each",
           strcmp(hex, "00112233445566778899aabbccddeeff") == 0);

    printf("router_node selftest: %d/%d pass\n", passed, passed + failed);
    return failed == 0 ? 0 : 1;
}

#else

#include <pthread.h>
#include <signal.h>
#include <time.h>

#include "zenoh.h"

// The seconds a node that dials a router is given to list it.
#define ROUTER_LINK_S 10

// The routers a session lists: how many, and the last.
struct seen {
    size_t routers;
    z_id_t last;
};

static void on_router(const z_id_t *id, void *context) {
    struct seen *seen = context;
    seen->routers++;
    seen->last = *id;
}

static struct seen routers_of(const z_loaned_session_t *session) {
    struct seen seen = {0};
    z_owned_closure_zid_t callback;
    z_closure(&callback, on_router, NULL, &seen);
    z_info_routers_zid(session, z_move(callback));
    return seen;
}

// Whether the configuration read gives want at key, saying what it gives where it does not.
static int read_back(const z_loaned_config_t *config, const char *key, const char *want) {
    z_owned_string_t got;
    if (zc_config_get_from_str(config, key, &got) != Z_OK) {
        printf("router_node: the configuration read gives no %s, the run wrote %s\n", key, want);
        return 0;
    }
    const char *data = z_string_data(z_loan(got));
    const size_t len = z_string_len(z_loan(got));
    const int same = same_value(data, len, want);
    if (!same) {
        printf("router_node: the configuration read gives %s = %.*s, the run wrote %s\n", key, (int)len, data, want);
    }
    z_drop(z_move(got));
    return same;
}

static int serve(const struct args *a) {
    // Blocked before the session starts threads of its own, which take the mask, so the stop is
    // taken here and not by a thread of the library.
    sigset_t stop;
    sigemptyset(&stop);
    sigaddset(&stop, SIGTERM);
    sigaddset(&stop, SIGINT);
    pthread_sigmask(SIG_BLOCK, &stop, NULL);

    z_owned_config_t config;
    if (zc_config_from_file(&config, a->config) != Z_OK) {
        printf("router_node: the library read no configuration from %s\n", a->config);
        return 2;
    }
    char want[512];
    int read = 1;
    json_string(want, sizeof want, "router");
    read &= read_back(z_loan(config), "mode", want);
    json_list(want, sizeof want, a->listen);
    read &= read_back(z_loan(config), "listen/endpoints", want);
    if (a->connect != NULL) {
        json_list(want, sizeof want, a->connect);
        read &= read_back(z_loan(config), "connect/endpoints", want);
    }
    read &= read_back(z_loan(config), "scouting/multicast/enabled", "false");
    if (!read) {
        z_drop(z_move(config));
        return 2;
    }
    z_owned_session_t session;
    if (z_open(&session, z_move(config), NULL) != Z_OK) {
        printf("router_node: the session did not open\n");
        return 3;
    }
    if (a->connect != NULL) {
        const struct timespec step = {0, 20 * 1000 * 1000};
        int waited_ms = 0;
        while (routers_of(z_loan(session)).routers == 0) {
            if (waited_ms >= ROUTER_LINK_S * 1000) {
                printf("router_node: %s answered as no router in %d s\n", a->connect, ROUTER_LINK_S);
                z_drop(z_move(session));
                return 4;
            }
            nanosleep(&step, NULL);
            waited_ms += 20;
        }
    }
    const z_id_t own = z_info_zid(z_loan(session));
    char hex[33];
    zid_hex(own.id, hex);
    printf("router_node: ready zid=%s\n", hex);
    fflush(stdout);
    int taken = 0;
    sigwait(&stop, &taken);
    z_drop(z_move(session));
    return 0;
}

static int probe(const struct args *a) {
    z_owned_config_t config;
    z_config_default(&config);
    char connect[512];
    json_list(connect, sizeof connect, a->connect);
    if (zc_config_insert_json5(z_loan_mut(config), Z_CONFIG_MODE_KEY, "\"client\"") != Z_OK ||
        zc_config_insert_json5(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, connect) != Z_OK ||
        zc_config_insert_json5(z_loan_mut(config), Z_CONFIG_MULTICAST_SCOUTING_KEY, "false") != Z_OK) {
        printf("router_node probe: the library refused the configuration of a client of %s\n", a->connect);
        z_drop(z_move(config));
        return 3;
    }
    z_owned_session_t session;
    if (z_open(&session, z_move(config), NULL) != Z_OK) {
        printf("router_node probe: no session to %s\n", a->connect);
        return 3;
    }
    const struct seen seen = routers_of(z_loan(session));
    z_drop(z_move(session));
    char last[33] = "none";
    if (seen.routers > 0) zid_hex(seen.last.id, last);
    if (seen.routers != 1 || strcmp(last, a->zid) != 0) {
        printf("router_node probe: %s answers as %zu router(s), the last %s, and not as the router %s alone\n",
               a->connect, seen.routers, last, a->zid);
        return 5;
    }
    printf("router_node probe: %s answers as the router %s\n", a->connect, a->zid);
    return 0;
}

int main(int argc, char **argv) {
    struct args a;
    const char *refused = read_args(argc, argv, &a);
    if (refused != NULL) {
        fprintf(stderr,
                "router_node: %s\n"
                "usage: router_node serve --config PATH --listen ENDPOINT [--connect ENDPOINT]\n"
                "       router_node probe --connect ENDPOINT --zid HEX\n",
                refused);
        return 64;
    }
    return strcmp(a.role, "serve") == 0 ? serve(&a) : probe(&a);
}

#endif

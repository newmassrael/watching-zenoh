// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! §5.27 `api-compat-c` -- a session that SCOUTS: `z_open` of a config that states no endpoint
//! and leaves multicast scouting on, on wz and on the real `libzenohc.so`.
//!
//! A default config is what every shipped example uses without `-e`, and zenoh's answer to it
//! is to look for peers and routers on the multicast group and connect to what it finds. This
//! tree refused the open outright, so a program that called `z_open` on a default config could
//! not run at all.
//!
//! The same file holds the other direction, a node that is FOUND (R3071): what it says when a
//! Scout asks for its role, read by the real library's `z_scout`, and whether a real node that is
//! told nothing finds it and connects.
//!
//! A third (R3074) is GOSSIP: how two peers that each connected to a third come to dial each
//! other, with multicast scouting off so that nothing else can introduce them. Its rows are at the
//! end of the file.
//!
//! ## What was measured before anything was built
//!
//! One C program linked to each library, on a multicast group of its own so it meets only the
//! nodes this file starts:
//!
//! - a peer and a client with no endpoint find a ROUTER and open in about ten milliseconds,
//!   and every node then hears every sender (the router routes between them);
//! - a client that finds nobody fails its open with `-4` after `scouting/timeout` (3 s by
//!   default), and a peer that finds nobody opens after `scouting/delay` (500 ms);
//! - two peers with default configs find each other, in either start order, each hearing the
//!   other.
//!
//! ## What is compared
//!
//! The ROW a node prints (its open result, who it heard from, duplicates), asserted first on the
//! real library against the row measured.
//!
//! No verdict is a time a loaded machine could change. A node says each thing that happens to it,
//! the test acts on what it said, and a row is read once the node stands at it and has heard some
//! samples more. Which of its waits an open ended by is read off the setting: the others are told a
//! day, and the one it is to wait out is a least time.
//!
//! Every test runs in a network stack of its own ([`wz_codegen_build::enter_network`]), whose
//! devices and addresses are declared: what a node on the wildcard names, and what a gossiped
//! listener is reached at, is the stack's and not the machine's. The group is what isolates the
//! nodes of one row from another's, so each row has one of its own.

use std::collections::BTreeSet;
use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use wz_host_test_support::kept_port::KeptPort;
use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    assert_zenoh_c_arm_pairing, compile_zenoh_c_example, wz_capi_c_cdylib, zenoh_c_oracle,
    zenoh_c_shared_library, NetnsPair, ZENOH_C_FIXTURE,
};

/// A node: it opens a session of the given mode on the endpoints stated (a port of 0 states none)
/// with multicast scouting LEFT ON, on the group named; subscribes to the key; publishes a
/// numbered sample under its own tag every 200 ms until its standard input ends, and then closes.
/// Arguments: mode, listen port, connect port, key, tag (one letter), group, delay ms, timeout ms.
///
/// It says what happens to it, one event a line:
///
/// - `opening`, before `z_open`, and `open=<rc> ms=<how long z_open took>` after it;
/// - `refused` and `listening`, for each `bind` of its library that finds the address taken and
///   each `listen` that succeeds;
/// - `now <row>`, whenever its row changed, where the row is `declare=<rc> senders=<tags heard,
///   sorted> dups=<samples that arrived twice>`;
/// - `row <row>`, asked for by `row <n> <tags>` on its standard input: its row once it has heard
///   `n` more samples of each of the tags.
const NODE: &str = r#"#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>
#include "zenoh.h"

#define MAX_SEEN 4096
#define MAX_SENDERS 16

/* The library's own calls of these two come here, before the C library's. */
int bind(int fd, __CONST_SOCKADDR_ARG addr, socklen_t len) {
    int rc = (int)syscall(SYS_bind, fd, addr.__sockaddr__, len);
    if (rc != 0 && errno == EADDRINUSE) {
        printf("refused\n");
        errno = EADDRINUSE;
    }
    return rc;
}

int listen(int fd, int backlog) {
    int rc = (int)syscall(SYS_listen, fd, backlog);
    if (rc == 0) printf("listening\n");
    return rc;
}

struct sender {
    char tag[16];
    int heard;
    /* How many of its samples were heard when the row was asked for. */
    int from;
};

static pthread_mutex_t g_mu = PTHREAD_MUTEX_INITIALIZER;
static char g_seen[MAX_SEEN][40];
static int g_seen_n = 0;
static struct sender g_senders[MAX_SENDERS];
static int g_senders_n = 0;
static int g_dups = 0;
static int g_opened = 0;
static int g_ended = 0;
/* The row asked for: how many more samples, and of which tags. 0 while none is asked for. */
static int g_more = 0;
static char g_tags[MAX_SENDERS + 1];

static int by_name(const void* a, const void* b) { return strcmp((const char*)a, (const char*)b); }

static void on_sample(z_loaned_sample_t* sample, void* arg) {
    (void)arg;
    z_owned_string_t s;
    z_bytes_to_string(z_sample_payload(sample), &s);
    char text[40];
    size_t n = z_string_len(z_loan(s));
    if (n >= sizeof text) n = sizeof text - 1;
    memcpy(text, z_string_data(z_loan(s)), n);
    text[n] = 0;
    z_drop(z_move(s));
    char* colon = strchr(text, ':');
    if (!colon) return;
    char tag[16];
    size_t tl = (size_t)(colon - text);
    if (tl >= sizeof tag) tl = sizeof tag - 1;
    memcpy(tag, text, tl);
    tag[tl] = 0;
    pthread_mutex_lock(&g_mu);
    for (int i = 0; i < g_seen_n; i++) {
        if (strcmp(g_seen[i], text) == 0) { g_dups++; pthread_mutex_unlock(&g_mu); return; }
    }
    if (g_seen_n < MAX_SEEN) strcpy(g_seen[g_seen_n++], text);
    int at = 0;
    while (at < g_senders_n && strcmp(g_senders[at].tag, tag) != 0) at++;
    if (at < MAX_SENDERS) {
        if (at == g_senders_n) strcpy(g_senders[g_senders_n++].tag, tag);
        g_senders[at].heard++;
        qsort(g_senders, (size_t)g_senders_n, sizeof g_senders[0], by_name);
    }
    pthread_mutex_unlock(&g_mu);
}

/* Whether the row asked for is due: every tag it names was heard as many times more. */
static int row_is_due(void) {
    if (!g_more) return 0;
    for (const char* tag = g_tags; *tag; tag++) {
        int at = 0;
        while (at < g_senders_n && g_senders[at].tag[0] != *tag) at++;
        if (at == g_senders_n || g_senders[at].heard < g_senders[at].from + g_more) return 0;
    }
    return 1;
}

/* What the test tells the node. The end of the input is the end of the node, whether its open has
   returned or not, so a test that ends early leaves none behind. */
static void* on_told(void* arg) {
    (void)arg;
    char line[64];
    while (fgets(line, sizeof line, stdin)) {
        pthread_mutex_lock(&g_mu);
        if (sscanf(line, "row %d %16s", &g_more, g_tags) == 2) {
            for (int i = 0; i < g_senders_n; i++) g_senders[i].from = g_senders[i].heard;
        }
        pthread_mutex_unlock(&g_mu);
    }
    pthread_mutex_lock(&g_mu);
    g_ended = 1;
    if (!g_opened) _exit(0);
    pthread_mutex_unlock(&g_mu);
    return NULL;
}

static void insert(z_owned_config_t* c, const char* k, const char* v) {
    zc_config_insert_json5(z_loan_mut(*c), k, v);
}

/* How many peers, and how many routers, the session holds a link to. */
static int g_zids = 0;
static void count_zid(const z_id_t* id, void* arg) { (void)id; (void)arg; g_zids++; }
static void noop_drop(void* arg) { (void)arg; }
static int peers_of(const z_loaned_session_t* session) {
    z_owned_closure_zid_t cb;
    z_closure(&cb, count_zid, noop_drop, NULL);
    g_zids = 0;
    z_info_peers_zid(session, z_move(cb));
    return g_zids;
}
static int routers_of(const z_loaned_session_t* session) {
    z_owned_closure_zid_t cb;
    z_closure(&cb, count_zid, noop_drop, NULL);
    g_zids = 0;
    z_info_routers_zid(session, z_move(cb));
    return g_zids;
}

int main(int argc, char** argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 9) return 2;
    const char* mode = argv[1];
    int lport = atoi(argv[2]);
    int cport = atoi(argv[3]);
    const char* key = argv[4];
    const char* tag = argv[5];
    const char* group = argv[6];
    const char* delay = argv[7];
    const char* timeout = argv[8];
    char buf[128];
    pthread_t told;
    if (pthread_create(&told, NULL, on_told, NULL) != 0) return 2;

    z_owned_config_t config;
    z_config_default(&config);
    snprintf(buf, sizeof buf, "\"%s\"", mode);
    insert(&config, Z_CONFIG_MODE_KEY, buf);
    snprintf(buf, sizeof buf, "\"%s\"", group);
    /* The key as the config document spells it, as the other probes of this tree do: the
       header's macro for it is a name wz does not carry, and a probe that spelled it would
       read as a claim that it does. */
    insert(&config, "scouting/multicast/address", buf);
    insert(&config, Z_CONFIG_SCOUTING_DELAY_KEY, delay);
    insert(&config, Z_CONFIG_SCOUTING_TIMEOUT_KEY, timeout);
    /* Two knobs the answering rows turn, as text in the environment: whether the node ANSWERS a
       Scout (`scouting/multicast/listen`), and the host its listener binds. */
    if (getenv("SCOUT_LISTEN")) insert(&config, "scouting/multicast/listen", getenv("SCOUT_LISTEN"));
    /* A listen list the config STATES, empty: it suppresses the listener a peer binds by default. */
    if (getenv("LISTEN_EMPTY")) insert(&config, "listen/endpoints", "[]");
    /* Multicast scouting off, for the rows that ask what gossip alone introduces. */
    if (getenv("SCOUTING_OFF")) insert(&config, "scouting/multicast/enabled", "false");
    /* The interface the Scout leaves by, as the address literal the key takes: the text of the
       environment variable is quoted here and not by the row. */
    if (getenv("SCOUT_IFACE")) {
        snprintf(buf, sizeof buf, "\"%s\"", getenv("SCOUT_IFACE"));
        insert(&config, "scouting/multicast/interface", buf);
    }
    /* The gossip keys a row sets on ONE node of a trio, each as the json5 value the key takes,
       and the node's own id (the tie-break `greater-zid` compares). */
    if (getenv("GOSSIP_ENABLED")) insert(&config, "scouting/gossip/enabled", getenv("GOSSIP_ENABLED"));
    if (getenv("SCOUT_AUTOCONNECT")) insert(&config, "scouting/multicast/autoconnect", getenv("SCOUT_AUTOCONNECT"));
    if (getenv("GOSSIP_AUTOCONNECT")) insert(&config, "scouting/gossip/autoconnect", getenv("GOSSIP_AUTOCONNECT"));
    if (getenv("GOSSIP_TARGET")) insert(&config, "scouting/gossip/target", getenv("GOSSIP_TARGET"));
    if (getenv("GOSSIP_STRATEGY")) insert(&config, "scouting/gossip/autoconnect_strategy", getenv("GOSSIP_STRATEGY"));
    if (getenv("NODE_ID")) insert(&config, "id", getenv("NODE_ID"));
    /* The whole `listen/endpoints` list as the json5 array the row writes, and `listen/exit_on_failure`:
       what a row sets when it needs more than the one listener the arguments can state. */
    if (getenv("LISTEN_ENDPOINTS")) insert(&config, Z_CONFIG_LISTEN_KEY, getenv("LISTEN_ENDPOINTS"));
    if (getenv("LISTEN_EXIT")) insert(&config, "listen/exit_on_failure", getenv("LISTEN_EXIT"));
    /* The bind phase's budget in milliseconds and its retry block as the json5 object it takes. */
    if (getenv("LISTEN_TIMEOUT")) insert(&config, "listen/timeout_ms", getenv("LISTEN_TIMEOUT"));
    if (getenv("LISTEN_RETRY")) insert(&config, "listen/retry", getenv("LISTEN_RETRY"));
    /* The connect phase's budget in milliseconds: 0 states one attempt that the open waits for. */
    if (getenv("CONNECT_TIMEOUT")) insert(&config, "connect/timeout_ms", getenv("CONNECT_TIMEOUT"));
    /* How long a dialled endpoint that says nothing is waited for, in milliseconds. */
    if (getenv("OPEN_TIMEOUT")) insert(&config, "transport/unicast/open_timeout", getenv("OPEN_TIMEOUT"));
    if (lport) {
        const char* host = getenv("LISTEN_HOST") ? getenv("LISTEN_HOST") : "127.0.0.1";
        snprintf(buf, sizeof buf, "[\"tcp/%s:%d\"]", host, lport);
        insert(&config, Z_CONFIG_LISTEN_KEY, buf);
    }
    if (cport) {
        snprintf(buf, sizeof buf, "[\"tcp/127.0.0.1:%d\"]", cport);
        insert(&config, Z_CONFIG_CONNECT_KEY, buf);
    }

    z_owned_session_t s;
    struct timespec t0, t1;
    printf("opening\n");
    clock_gettime(CLOCK_MONOTONIC, &t0);
    int rc = z_open(&s, z_move(config), NULL);
    clock_gettime(CLOCK_MONOTONIC, &t1);
    printf("open=%d ms=%ld\n", rc,
           (long)((t1.tv_sec - t0.tv_sec) * 1000 + (t1.tv_nsec - t0.tv_nsec) / 1000000));
    if (rc < 0) return 0;
    pthread_mutex_lock(&g_mu);
    g_opened = 1;
    pthread_mutex_unlock(&g_mu);

    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, key);
    z_owned_closure_sample_t cb;
    z_closure(&cb, on_sample, NULL, NULL);
    z_owned_subscriber_t sub;
    int drc = z_declare_subscriber(z_loan(s), &sub, z_loan(ke), z_move(cb), NULL);

    char now[512], last[512] = "";
    for (int seq = 0, ended = 0; !ended; seq++) {
        char body[40];
        snprintf(body, sizeof body, "%s:%d", tag, seq);
        z_owned_bytes_t payload;
        z_bytes_copy_from_str(&payload, body);
        z_put(z_loan(s), z_loan(ke), z_move(payload), NULL);
        int peers = peers_of(z_loan(s));
        int routers = routers_of(z_loan(s));
        pthread_mutex_lock(&g_mu);
        size_t n = (size_t)snprintf(now, sizeof now, "declare=%d senders=", drc);
        for (int i = 0; i < g_senders_n; i++)
            n += (size_t)snprintf(now + n, sizeof now - n, "%s%s", i ? "," : "", g_senders[i].tag);
        n += (size_t)snprintf(now + n, sizeof now - n, " dups=%d", g_dups);
        if (getenv("PEERS")) n += (size_t)snprintf(now + n, sizeof now - n, " peers=%d", peers);
        if (getenv("ROUTERS")) n += (size_t)snprintf(now + n, sizeof now - n, " routers=%d", routers);
        int due = row_is_due();
        if (due) g_more = 0;
        ended = g_ended;
        pthread_mutex_unlock(&g_mu);
        if (strcmp(now, last) != 0) printf("now %s\n", now);
        strcpy(last, now);
        if (due) printf("row %s\n", now);
        usleep(200 * 1000);
    }
    z_drop(z_move(sub));
    z_drop(z_move(s));
    return 0;
}
"#;

/// The ASKER of the rows that ask whether a node is FOUND: `z_scout` on a group, printing every
/// Hello that answers as `hello whatami=<role> locators=[a, b]`. It is always linked to the real
/// library, so a node under test is read by the library whose reading is the standard and no
/// answer is graded by wz's own parser. The zid is not printed: two libraries never agree on it.
///
/// It asks until its standard input ends, as the library's schedule has it: at once, 1 s later, 2 s
/// after that, and so on.
const PROBE: &str = r#"#define _GNU_SOURCE
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
#include "zenoh.h"

static void on_hello(z_loaned_hello_t* hello, void* arg) {
    (void)arg;
    z_view_string_t w;
    z_whatami_to_view_string(z_hello_whatami(hello), &w);
    printf("hello whatami=%.*s locators=[", (int)z_string_len(z_loan(w)), z_string_data(z_loan(w)));
    z_owned_string_array_t locs;
    z_hello_locators(hello, &locs);
    const z_loaned_string_array_t* l = z_loan(locs);
    for (unsigned i = 0; i < z_string_array_len(l); i++) {
        const z_loaned_string_t* s = z_string_array_get(l, i);
        printf("%s%.*s", i ? ", " : "", (int)z_string_len(s), z_string_data(s));
    }
    printf("]\n");
    z_string_array_drop(z_move(locs));
}

static void on_drop(void* arg) { (void)arg; }

static void* on_told(void* arg) {
    while (getchar() != EOF) {}
    _exit(0);
    return arg;
}

/* argv: group "a.b.c.d:port", what-mask (1 router, 2 peer, 4 client). */
int main(int argc, char** argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 3) return 2;
    pthread_t told;
    if (pthread_create(&told, NULL, on_told, NULL) != 0) return 2;
    z_owned_config_t config;
    z_config_default(&config);
    char buf[128];
    snprintf(buf, sizeof buf, "\"%s\"", argv[1]);
    zc_config_insert_json5(z_loan_mut(config), "scouting/multicast/address", buf);
    z_scout_options_t opts;
    z_scout_options_default(&opts);
    opts.what = (enum z_what_t)atoi(argv[2]);
    opts.timeout_ms = 24ull * 3600 * 1000;
    z_owned_closure_hello_t closure;
    z_closure(&closure, on_hello, on_drop, NULL);
    return z_scout(z_move(config), z_move(closure), &opts) == 0 ? 0 : 1;
}
"#;

/// A group of this file's own, one per row: the default group is shared with every zenoh node on
/// the host, and these rows are to meet only the nodes they start.
fn next_group() -> String {
    static NEXT: AtomicU16 = AtomicU16::new(7500);
    format!("224.0.0.231:{}", NEXT.fetch_add(1, Ordering::SeqCst))
}

struct Built {
    exe: PathBuf,
    libdir: PathBuf,
}

struct Programs {
    _work: tempfile::TempDir,
    reference: Built,
    wz: Built,
    /// The asker of the rows that read a node's Hello: `PROBE`, linked to the real library.
    probe: Built,
}

fn compile(
    name: &str,
    source_dir: &Path,
    out: &Path,
    include: &Path,
    libdir: &Path,
    link: &str,
) -> Built {
    std::fs::create_dir_all(out).expect("build dir");
    let exe = compile_zenoh_c_example(name, out, include, source_dir, libdir, link)
        .unwrap_or_else(|d| panic!("the `{name}` program does not link against `{link}`\n{d}"));
    Built {
        exe,
        libdir: libdir.to_path_buf(),
    }
}

fn programs() -> Programs {
    let (include, _, _) = zenoh_c_oracle();
    assert_zenoh_c_arm_pairing(&include);
    let work = tempfile::tempdir().expect("tempdir for the compiled programs");
    let src = work.path().join("src");
    std::fs::create_dir_all(&src).expect("source dir");
    std::fs::write(src.join("scout_node.c"), NODE).expect("write the source");
    std::fs::write(src.join("hello_probe.c"), PROBE).expect("write the probe source");

    let reference_lib = zenoh_c_shared_library();
    let reference_dir = reference_lib.parent().expect("libzenohc.so has a parent");
    let wz_lib = wz_capi_c_cdylib();
    let wz_dir = wz_lib.parent().expect("cdylib has a parent");
    let reference = compile(
        "scout_node",
        &src,
        &work.path().join("zenohc"),
        &include,
        reference_dir,
        "zenohc",
    );
    let wz = compile(
        "scout_node",
        &src,
        &work.path().join("wz_capi_c"),
        &include,
        wz_dir,
        "wz_capi_c",
    );
    let probe = compile(
        "hello_probe",
        &src,
        &work.path().join("probe"),
        &include,
        reference_dir,
        "zenohc",
    );
    Programs {
        _work: work,
        reference,
        wz,
        probe,
    }
}

/// What a node is told.
#[derive(Clone, Copy)]
struct Spec<'a> {
    mode: &'a str,
    listen: u16,
    connect: u16,
    key: &'a str,
    tag: &'a str,
    group: &'a str,
    delay_ms: u32,
    timeout_ms: u32,
}

/// A time no run lasts, in milliseconds. A setting given it says which of an open's waits ended the
/// open: it was not this one.
const NEVER_MS: u32 = 24 * 3600 * 1000;

/// A started program that says one event a line and ends when its standard input does, so none
/// outlives the test that started it.
struct Program {
    child: Child,
    told: ChildStdin,
    said: Arc<Mutex<Vec<String>>>,
    reader: JoinHandle<()>,
}

/// A wait for a program, as the log of a run that never ends names it.
struct Awaited<'a> {
    what: &'a str,
    said: &'a Mutex<Vec<String>>,
}

impl fmt::Display for Awaited<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}; it said {:?}", self.what, self.said.lock().unwrap())
    }
}

impl Program {
    fn start(command: &mut Command) -> Self {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn the program");
        let told = child.stdin.take().expect("piped stdin");
        let out = BufReader::new(child.stdout.take().expect("piped stdout"));
        let said = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&said);
        let reader = std::thread::spawn(move || {
            for line in out.lines() {
                let line = line.expect("read what the program says");
                heard.lock().unwrap().push(line);
            }
        });
        Self {
            child,
            told,
            said,
            reader,
        }
    }

    /// What `look` finds of the program's doing, once it finds it: a program that ended without it
    /// fails the wait by name.
    #[track_caller]
    fn until_done<T>(&self, what: &str, mut look: impl FnMut() -> Option<T>) -> T {
        let awaited = Awaited {
            what,
            said: &self.said,
        };
        until(&awaited, || {
            // Read before the look, so the last thing a program that ended did is looked at.
            let ended = self.reader.is_finished();
            let found = look();
            assert!(
                found.is_some() || !ended,
                "the program ended before {awaited}"
            );
            found
        })
    }

    /// What `look` finds in the lines the program said so far, once it finds it.
    #[track_caller]
    fn until_said<T>(&self, what: &str, look: impl Fn(&[String]) -> Option<T>) -> T {
        self.until_done(what, || look(&self.said.lock().unwrap()))
    }

    fn end(mut self) {
        drop(self.told);
        until("the program's end", || {
            self.child
                .try_wait()
                .expect("ask whether the program ended")
                .is_some()
        });
    }
}

/// One running node.
struct Node(Program);

impl Node {
    /// Start a node of `spec`, with the environment variables `env` its program reads
    /// (`SCOUT_LISTEN`, `LISTEN_HOST`).
    fn start_with(built: &Built, spec: &Spec<'_>, env: &[(&str, &str)]) -> Self {
        Self(Program::start(
            Command::new(&built.exe)
                .envs(env.iter().copied())
                .args([
                    spec.mode,
                    &spec.listen.to_string(),
                    &spec.connect.to_string(),
                    spec.key,
                    spec.tag,
                    spec.group,
                    &spec.delay_ms.to_string(),
                    &spec.timeout_ms.to_string(),
                ])
                .env("LD_LIBRARY_PATH", &built.libdir),
        ))
    }

    /// [`Self::start_with`], once its open returned.
    fn opened_with(built: &Built, spec: &Spec<'_>, env: &[(&str, &str)]) -> Self {
        let node = Self::start_with(built, spec, env);
        node.open();
        node
    }

    /// What the node's open returned, `open=<rc>`, and how long it took in milliseconds.
    fn open(&self) -> (String, u64) {
        self.0.until_said("the return of z_open", |said| {
            let (open, ms) = said
                .iter()
                .find(|line| line.starts_with("open="))?
                .split_once(" ms=")
                .expect("the open line carries its time");
            Some((
                open.to_owned(),
                ms.parse().expect("the open time is a number"),
            ))
        })
    }

    /// Wait until the node said `event` `times` times.
    fn said(&self, event: &str, times: usize) {
        self.0.until_said(event, |said| {
            (said.iter().filter(|line| *line == event).count() >= times).then_some(())
        });
    }

    /// Wait until the last row the node said is `row`, one of an open session.
    fn stands_at(&self, row: &str) {
        let row = row
            .strip_prefix("open=0 | ")
            .expect("a row of an open session");
        self.0.until_said(row, |said| {
            let last = said.iter().rev().find_map(|line| line.strip_prefix("now "));
            (last == Some(row)).then_some(())
        });
    }

    /// Ask for the node's row once it has heard `more` samples more of each of `tags`.
    fn ask_row(&mut self, more: u32, tags: &str) {
        writeln!(self.0.told, "row {more} {tags}").expect("tell the node");
    }

    /// The whole row [`Self::ask_row`] asked for.
    fn row(&self) -> String {
        let row = self.0.until_said("the row asked for", |said| {
            said.iter()
                .find_map(|line| line.strip_prefix("row ").map(str::to_owned))
        });
        format!("{} | {row}", self.open().0)
    }

    fn end(self) {
        self.0.end();
    }
}

/// The rows of `nodes`, each beside the row it is to come to, and their ends.
///
/// A node that is open is waited for until it stands at its row, and its own row is read after it
/// heard ten samples more of every sender the row names: a node that hears or holds more than it is
/// to had that long to show it. None is ended before every one was read, because a node that closes
/// takes its links from the others. A node whose open failed has its code for a row.
fn rows_of<'a>(nodes: impl IntoIterator<Item = (Node, &'a str)>) -> Vec<String> {
    let mut nodes: Vec<_> = nodes.into_iter().collect();
    let senders_of = |node: &Node, row: &str| {
        let (_, rest) = row.split_once("senders=")?;
        (node.open().0 == "open=0").then(|| rest.split(' ').next().unwrap_or(rest).replace(',', ""))
    };
    for (node, row) in &nodes {
        if senders_of(node, row).is_some() {
            node.stands_at(row);
        }
    }
    for (node, row) in &mut nodes {
        if let Some(senders) = senders_of(node, row) {
            node.ask_row(10, &senders);
        }
    }
    let rows = nodes
        .iter()
        .map(|(node, row)| match senders_of(node, row) {
            Some(_) => node.row(),
            None => node.open().0,
        })
        .collect();
    for (node, _) in nodes {
        node.end();
    }
    rows
}

/// The row a node that found nobody and heard only itself prints.
const ALONE: &str = "open=0 | declare=0 senders=Y dups=0";

/// A node under test finds a ROUTER by scouting: the router listens on a port and answers
/// Scouts, the node states no endpoint. Returns the node's row and the router's.
fn find_a_router(y: &Built, reference: &Built, y_mode: &str, key: &str, want: &str) -> Vec<String> {
    let group = next_group();
    let spec = |mode, listen, tag, delay_ms| Spec {
        mode,
        listen,
        connect: 0,
        key,
        tag,
        group: &group,
        delay_ms,
        timeout_ms: NEVER_MS,
    };
    let router = Node::opened_with(reference, &spec("router", a_kept_port(), "R", 500), &[]);
    let node = Node::opened_with(y, &spec(y_mode, 0, "Y", NEVER_MS), &[]);
    rows_of([(node, want), (router, want)])
}

/// THE GATE, finding a router: a peer and a client that are told nothing connect to the router
/// that answers their Scout, and hear the router and are heard by it. Each is told to wait for a
/// day where it finds nobody, so its open returns for what it found.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_node_with_no_endpoint_finds_a_router_by_scouting_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_node_with_no_endpoint_finds_a_router_by_scouting_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    for (n, mode) in ["peer", "client"].into_iter().enumerate() {
        let key = format!("wz/scouting/router/{n}");
        let expect = "open=0 | declare=0 senders=R,Y dups=0";
        let oracle = find_a_router(&programs.reference, &programs.reference, mode, &key, expect);
        assert_eq!(
            oracle,
            [expect, expect],
            "the REAL library's rows for a {mode} that finds a router are not what this file \
             expects"
        );
        let wz = find_a_router(&programs.wz, &programs.reference, mode, &key, expect);
        assert_eq!(
            wz,
            [expect, expect],
            "§5.27 api-compat-c: a wz {mode} with no endpoint does not find the router the way \
             the real library's does"
        );
    }
}

/// THE GATE, an endpoint of its own: a peer whose configured endpoint is live opens at once,
/// scouting or not. The open's scouting window belongs to the endpoints it was told; it is a
/// peer with NONE that waits out `scouting/delay` for the first node it finds. The peer is told a
/// delay of a day, so an open that waits it out does not return.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_peer_with_a_live_endpoint_opens_at_once_though_it_scouts_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_peer_with_a_live_endpoint_opens_at_once_though_it_scouts_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    let expect = "open=0 | declare=0 senders=L,Y dups=0";
    let run = |built: &Built, key: &str| {
        let group = next_group();
        let port = a_kept_port();
        let spec = |listen, connect, tag, delay_ms| Spec {
            mode: "peer",
            listen,
            connect,
            key,
            tag,
            group: &group,
            delay_ms,
            timeout_ms: NEVER_MS,
        };
        let listener = Node::opened_with(&programs.reference, &spec(port, 0, "L", 500), &[]);
        let node = Node::opened_with(built, &spec(0, port, "Y", NEVER_MS), &[]);
        rows_of([(node, expect), (listener, expect)])
    };
    assert_eq!(
        run(&programs.reference, "wz/scouting/endpoint/0"),
        [expect, expect],
        "the REAL library's rows for a peer with a live endpoint, and for the endpoint's"
    );
    assert_eq!(
        run(&programs.wz, "wz/scouting/endpoint/1"),
        [expect, expect],
        "§5.27 api-compat-c: a wz peer with a live endpoint hears differently"
    );
}

/// One node that is told nothing, on a group nobody else is on: its row, and how long its open took
/// in milliseconds. `want` is the row it is to come to.
fn alone(
    built: &Built,
    mode: &str,
    key: &str,
    (delay_ms, timeout_ms): (u32, u32),
    env: &[(&str, &str)],
    want: &str,
) -> (Vec<String>, u64) {
    let group = next_group();
    let node = Node::opened_with(
        built,
        &Spec {
            mode,
            listen: 0,
            connect: 0,
            key,
            tag: "Y",
            group: &group,
            delay_ms,
            timeout_ms,
        },
        env,
    );
    let (_, open_ms) = node.open();
    (rows_of([(node, want)]), open_ms)
}

/// THE GATE, finding nobody: a peer opens once its scouting delay has passed and a client fails
/// its open once its scouting timeout has, with the same codes on both libraries. The other of the
/// two settings is a day, so the open that returns waited for the one the row names, and not for
/// less than it says.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_node_that_scouts_and_finds_nobody_opens_or_fails_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_node_that_scouts_and_finds_nobody_opens_or_fails_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    for (n, (mode, row, waits, at_least)) in [
        ("peer", ALONE, (300, NEVER_MS), 300),
        ("client", "open=-4", (NEVER_MS, 1000), 1000),
    ]
    .into_iter()
    .enumerate()
    {
        let key = format!("wz/scouting/alone/{n}");
        let (oracle, oracle_ms) = alone(&programs.reference, mode, &key, waits, &[], row);
        assert_eq!(oracle, [row], "the REAL library's row for a lone {mode}");
        assert!(
            oracle_ms >= at_least,
            "the real {mode}'s open took {oracle_ms} ms, less than {at_least}"
        );
        let (wz, wz_ms) = alone(&programs.wz, mode, &key, waits, &[], row);
        assert_eq!(
            wz, oracle,
            "§5.27 api-compat-c: a lone wz {mode} that scouts does not answer as the real one does"
        );
        assert!(
            wz_ms >= at_least,
            "a lone wz {mode}'s open took {wz_ms} ms, less than {at_least}"
        );
    }
}

/// Two peers with default configs on one group, `x` real and `y` the node under test, started in
/// the order given. Returns `y`'s row and `x`'s.
fn two_peers(y: &Built, reference: &Built, y_first: bool, key: &str, want: &str) -> Vec<String> {
    let group = next_group();
    let y = || Node::opened_with(y, &peer_spec(key, "Y", &group), &[]);
    let x = || Node::opened_with(reference, &peer_spec(key, "X", &group), &[]);
    let (y, x) = if y_first {
        let first = y();
        (first, x())
    } else {
        let first = x();
        (y(), first)
    };
    rows_of([(y, want), (x, want)])
}

/// A peer that is told nothing, on `group`.
fn peer_spec<'a>(key: &'a str, tag: &'a str, group: &'a str) -> Spec<'a> {
    Spec {
        mode: "peer",
        listen: 0,
        connect: 0,
        key,
        tag,
        group,
        delay_ms: 500,
        timeout_ms: 3000,
    }
}

/// THE GATE, finding a peer: two peers with default configs find each other in either start
/// order, and each hears the other.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn two_peers_that_scout_find_each_other_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            two_peers_that_scout_find_each_other_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    let expect = "open=0 | declare=0 senders=X,Y dups=0";
    for (n, y_first) in [false, true].into_iter().enumerate() {
        let key = format!("wz/scouting/peers/{n}");
        let oracle = two_peers(
            &programs.reference,
            &programs.reference,
            y_first,
            &key,
            expect,
        );
        assert_eq!(
            oracle,
            [expect, expect],
            "the REAL library's rows for two scouting peers (the tested one first: {y_first}) are \
             not what this file expects"
        );
        let wz = two_peers(&programs.wz, &programs.reference, y_first, &key, expect);
        assert_eq!(
            wz,
            [expect, expect],
            "§5.27 api-compat-c: a wz peer (started first: {y_first}) and a real peer that scout \
             do not find each other the way two real peers do"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// The other direction: a node that is FOUND. R3071.
// ---------------------------------------------------------------------------------------------

/// The host of the witness's locator ([`witness`]), which no other node names.
const WITNESS_HOST: &str = "127.0.0.9";

/// Real nodes, one of which answers every Scout of `group` that asks for one of the roles `what`,
/// and dials nothing a client under test could find: whether a node that says nothing had the
/// Scouts to answer is read off the witness's answers.
fn witness(reference: &Built, group: &str, what: u8) -> Vec<Node> {
    let host = ("LISTEN_HOST", WITNESS_HOST);
    let spec = Spec {
        listen: a_kept_port(),
        ..peer_spec("wz/scouting/witness", "W", group)
    };
    if what & 2 != 0 {
        return vec![Node::opened_with(reference, &spec, &[host])];
    }
    // A client answers once it is connected, to a peer that answers nobody itself.
    let silent = Node::opened_with(reference, &spec, &[("SCOUT_LISTEN", "false")]);
    let client = Spec {
        mode: "client",
        listen: a_kept_port(),
        connect: spec.listen,
        ..spec
    };
    vec![silent, Node::opened_with(reference, &client, &[host])]
}

/// The real library's `z_scout`, asking `group` for the roles `what` until it is ended.
fn asker(probe: &Built, group: &str, what: u8) -> Program {
    Program::start(
        Command::new(&probe.exe)
            .args([group, &what.to_string()])
            .env("LD_LIBRARY_PATH", &probe.libdir),
    )
}

/// The Hello lines the real library's `z_scout` reads off `group` for roles `what` (1 router,
/// 2 peer, 4 client), with each locator's port replaced by `PORT` and a link-local address
/// by `LINK-LOCAL`, sorted and without repetition, and without the witness's. Every interface a
/// node is reachable by answers the asker's Scout once, so the same line comes back more than once; the SET is the answer.
///
/// It is read once every line of `want` came and the witness ([`witness`]) answered three times:
/// the asker's Scouts leave by at most two interfaces of these networks, so at least twice were
/// all the nodes of the group asked.
///
/// `sort_each` sorts the locators WITHIN a line as well. A node's several listeners of one
/// protocol are kept in a hash map upstream (`ListenersUnicastIP`), so the order its Hello names
/// them in is a hash order, and the real library names the same two listeners in either order from
/// one run to the next. A row that reads such a node compares them as a set. The order within a
/// line stays a thing the other rows compare, as it is for the addresses of one wildcard listener.
fn hellos(probe: &Built, group: &str, what: u8, sort_each: bool, want: &[&str]) -> Vec<String> {
    let line_of = |line: &String| {
        let (head, list) = line.strip_suffix(']')?.split_once("locators=[")?;
        let mut ported: Vec<String> = list
            .split(", ")
            .filter(|locator| !locator.is_empty())
            .map(|locator| match locator.rsplit_once(':') {
                // The kernel makes it of the device's hardware address, which it draws.
                Some((host, _port)) if host.starts_with("tcp/[fe80:") => {
                    "tcp/[LINK-LOCAL]:PORT".to_owned()
                }
                Some((host, _port)) => format!("{host}:PORT"),
                None => locator.to_owned(),
            })
            .collect();
        if sort_each {
            ported.sort();
        }
        Some(format!("{head}locators=[{}]", ported.join(", ")))
    };
    let asker = asker(probe, group, what);
    let answers = asker.until_said(
        &format!("three Hellos of the witness and {want:?}"),
        |said| {
            let (witnessed, others): (Vec<String>, Vec<String>) = said
                .iter()
                .filter_map(line_of)
                .partition(|line| line.contains(WITNESS_HOST));
            let others: BTreeSet<String> = others.into_iter().collect();
            (witnessed.len() >= 3 && want.iter().all(|line| others.contains(*line)))
                .then_some(others)
        },
    );
    asker.end();
    answers.into_iter().collect()
}

/// What a node looks like to be found. Each carries what the real library measured.
#[derive(Clone, Copy, Debug)]
enum Shape {
    /// A peer listening on loopback: its Hello names that address.
    PeerOnLoopback,
    /// A peer bound to `0.0.0.0`: its Hello names the host's own addresses and no loopback one, to
    /// an asker that is not on loopback.
    PeerOnTheWildcard,
    /// A peer told not to answer (`scouting/multicast/listen: false`): nobody finds it.
    PeerToldNotToAnswer,
    /// A peer whose config says nothing about `listen/endpoints`: it binds `tcp/[::]:0` of its own,
    /// and its Hello names the host's addresses at the port the kernel gave, as a peer bound to the
    /// wildcard does (R3071).
    PeerWithNoListener,
    /// A peer whose config STATES an empty `listen/endpoints`: it binds nothing, and its Hello
    /// names nothing.
    PeerListenStatedEmpty,
    /// A peer whose config states TWO listeners on loopback addresses of their own: its Hello names
    /// both. The ORDER is not part of the answer: upstream keeps a protocol's listeners in a hash
    /// map, and the real library names the same two in either order from one run to the next
    /// (observed both), so this row compares the locators as a set (R3076, corrected R3077).
    PeerOnTwoListeners,
    /// A peer whose only listener binds in the BACKGROUND, a port that is taken when it opens and
    /// let go once it was asked (`listen/timeout_ms: -1` with `listen/exit_on_failure: false`):
    /// asked before the bind its Hello names nothing, and asked after it names the listener (R3089).
    PeerBoundLate,
    /// A peer whose connect walk is held open by an endpoint that accepts and says nothing until
    /// the peer was asked (`connect/timeout_ms: 0`, so the walk is one attempt that the open waits
    /// for): upstream starts its responder only after the walk, so it answers nobody until the
    /// attempt ends and answers once it has (R3125).
    PeerWalkingItsConnects,
    /// A client connected to a peer, with a listener of its own: its Hello names the listener.
    ClientConnectedWithAListener,
    /// A client connected to a peer, with no listener: it answers with no locator.
    ClientConnectedWithNone,
    /// A client that is still SEARCHING for a node to connect to: it answers nobody, because
    /// upstream starts its responder only after `connect_first`.
    ClientStillSearching,
}

impl Shape {
    /// The role mask the asker names.
    fn what(self) -> u8 {
        match self {
            Shape::PeerOnLoopback
            | Shape::PeerToldNotToAnswer
            | Shape::PeerOnTwoListeners
            | Shape::PeerWalkingItsConnects => 7,
            Shape::PeerOnTheWildcard
            | Shape::PeerWithNoListener
            | Shape::PeerListenStatedEmpty
            | Shape::PeerBoundLate => 2,
            Shape::ClientConnectedWithAListener
            | Shape::ClientConnectedWithNone
            | Shape::ClientStillSearching => 4,
        }
    }
}

/// The one node of [`Shape::PeerBoundLate`], and what `ask_at` reads before its bind and after.
fn asked_around_its_bind(
    built: &Built,
    spec: &Spec<'_>,
    ask_at: impl Fn(&str) -> Vec<String>,
) -> (Vec<Node>, Vec<String>) {
    let port = a_kept_port();
    let taken = TcpListener::bind(("127.0.0.1", port)).expect("the port is free to take");
    let listen = loopback_endpoints(&[port]);
    let node = Node::opened_with(
        built,
        spec,
        &[
            ("LISTEN_ENDPOINTS", listen.as_str()),
            ("LISTEN_TIMEOUT", "-1"),
            ("LISTEN_EXIT", "false"),
        ],
    );
    node.said("refused", 1);
    let mut found = ask_at("before the bind: ");
    drop(taken);
    node.said("listening", 1);
    // The listener is named some time after it listens: the first asker waits for that, and the
    // second is asked once it was.
    ask_at("after the bind: ");
    found.extend(ask_at("after the bind: "));
    (vec![node], found)
}

/// The one node of [`Shape::PeerWalkingItsConnects`], made by `spec` of the port of its silent
/// endpoint, and what `ask_at` reads during its walk and after.
///
/// The endpoint is a socket that accepts the peer's connection and holds it silent until the peer
/// was asked, then hangs up, so the peer's one attempt is under way from the accept until then.
fn asked_around_its_walk<'a>(
    built: &Built,
    spec: impl FnOnce(u16) -> Spec<'a>,
    ask_at: impl Fn(&str) -> Vec<String>,
) -> (Vec<Node>, Vec<String>) {
    let silent = TcpListener::bind(("127.0.0.1", 0)).expect("a port for the silent endpoint");
    let silent_port = silent.local_addr().expect("its address").port();
    let node = Node::start_with(
        built,
        &spec(silent_port),
        &[("CONNECT_TIMEOUT", "0"), ("OPEN_TIMEOUT", "86400000")],
    );
    let held = node
        .0
        .until_done("the peer's dial of the silent endpoint", || {
            dialled(&silent)
        });
    let mut found = ask_at("during the walk: ");
    drop(held);
    node.open();
    found.extend(ask_at("after the walk: "));
    (vec![node], found)
}

/// The dial that has reached `listener`, or none yet.
fn dialled(listener: &TcpListener) -> Option<TcpStream> {
    listener
        .set_nonblocking(true)
        .expect("a listener that is asked");
    let (link, _) = listener.accept().ok()?;
    Some(link)
}

/// A program that ends before it dials ends the wait for its dial and fails the run by name. Turned
/// red, as a run that says it waits and never ends, by a wait for the dial alone.
// wz-proves: none -- the harness's own wait, on a program that is no zenoh program
#[test]
#[should_panic(expected = "the program ended before its dial")]
fn a_program_that_ends_before_it_dials_ends_the_wait_for_its_dial() {
    let nobody_dials = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    Program::start(&mut Command::new("false")).until_done("its dial", || dialled(&nobody_dials));
}

/// Start a node of `shape` built as `built`, ask its group, and return what the real library's
/// `z_scout` reads off it, which is to come to `want`.
fn hellos_of(
    built: &Built,
    reference: &Built,
    probe: &Built,
    shape: Shape,
    want: &[&str],
) -> Vec<String> {
    let group = next_group();
    let witness = witness(reference, &group, shape.what());
    let spec = |mode, listen, connect| Spec {
        mode,
        listen,
        connect,
        ..peer_spec("wz/scouting/found", "A", &group)
    };
    let sort_each = matches!(shape, Shape::PeerOnTwoListeners);
    let ask = |want: &[&str]| hellos(probe, &group, shape.what(), sort_each, want);
    // What a node says before an event and what it says after are two answers: each line is kept
    // under the moment it was read in.
    let ask_at = |moment: &str| -> Vec<String> {
        let want: Vec<&str> = want
            .iter()
            .filter_map(|line| line.strip_prefix(moment))
            .collect();
        ask(&want)
            .into_iter()
            .map(|line| format!("{moment}{line}"))
            .collect()
    };
    let (nodes, found) = match shape {
        Shape::PeerOnLoopback
        | Shape::PeerOnTheWildcard
        | Shape::PeerToldNotToAnswer
        | Shape::PeerWithNoListener
        | Shape::PeerListenStatedEmpty
        | Shape::PeerOnTwoListeners => {
            // The two listeners' addresses differ in HOST, so that the order the Hello names them
            // in is a thing the row can tell (the probe's output has its ports made the same).
            let two = format!(
                "[\"tcp/127.0.0.1:{}\",\"tcp/127.0.0.2:{}\"]",
                a_kept_port(),
                a_kept_port()
            );
            let env: Vec<(&str, &str)> = match shape {
                Shape::PeerOnTheWildcard => vec![("LISTEN_HOST", "0.0.0.0")],
                Shape::PeerToldNotToAnswer => vec![("SCOUT_LISTEN", "false")],
                Shape::PeerListenStatedEmpty => vec![("LISTEN_EMPTY", "1")],
                Shape::PeerOnTwoListeners => vec![("LISTEN_ENDPOINTS", two.as_str())],
                _ => vec![],
            };
            // Three shapes state no port of their own: two bind what a peer binds or nothing, and
            // the third states its listeners whole.
            let listen = match shape {
                Shape::PeerWithNoListener
                | Shape::PeerListenStatedEmpty
                | Shape::PeerOnTwoListeners => 0,
                _ => a_kept_port(),
            };
            let node = Node::opened_with(built, &spec("peer", listen, 0), &env);
            (vec![node], ask(want))
        }
        Shape::PeerBoundLate => asked_around_its_bind(built, &spec("peer", 0, 0), ask_at),
        Shape::PeerWalkingItsConnects => {
            asked_around_its_walk(built, |silent| spec("peer", a_kept_port(), silent), ask_at)
        }
        Shape::ClientConnectedWithAListener | Shape::ClientConnectedWithNone => {
            // The peer the client connects to is the real library's, so the only thing that
            // differs between the two rows of a pair is the client.
            let peer_port = a_kept_port();
            let peer = Node::opened_with(reference, &spec("peer", peer_port, 0), &[]);
            let listen = match shape {
                Shape::ClientConnectedWithAListener => a_kept_port(),
                _ => 0,
            };
            let node = Node::opened_with(built, &spec("client", listen, peer_port), &[]);
            (vec![node, peer], ask(want))
        }
        Shape::ClientStillSearching => {
            // Nothing for it to find: it looks for a router, and the group's other nodes are the
            // witness, a client, and a peer, so it searches until the test ends it.
            let spec = Spec {
                timeout_ms: NEVER_MS,
                ..spec("client", a_kept_port(), 0)
            };
            let node = Node::start_with(
                built,
                &spec,
                &[("SCOUT_AUTOCONNECT", "{client:[\"router\"]}")],
            );
            node.said("opening", 1);
            let found = ask(want);
            let said = node.0.said.lock().unwrap().join(" | ");
            assert!(
                !said.contains("open="),
                "a client with nobody to find was asked while it searched: {said}"
            );
            (vec![node], found)
        }
    };
    for node in nodes.into_iter().chain(witness) {
        node.end();
    }
    found
}

/// THE GATE, being found: what a node says when a Scout asks for its role, read by the real
/// library's `z_scout`, is what the real library's own node says. The Hello carries the node's
/// role and the locators it is reached at, and a node that is not to answer, or does not yet,
/// is silent.
///
/// Measured first, one row each, then built: a peer on loopback names that address; a peer on the
/// wildcard names its host's addresses (global IPv6, public IPv4, link-local IPv6, private IPv4,
/// in that order) and no loopback to a neighbour; a client names its listener or no locator at
/// all; a peer asked for routers only does not answer; and a client that is still searching
/// answers nobody (upstream spawns its responder after `connect_first`). A peer whose config says
/// nothing about `listen/endpoints` binds `tcp/[::]:0` and names the host's addresses at the port
/// it got, and one that STATES an empty list binds nothing and names nothing (R3071).
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_node_answers_a_scout_with_the_hello_the_real_library_sends_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_node_answers_a_scout_with_the_hello_the_real_library_sends_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    // The address of the stack's one device beside the loopback: that of the declared network, or
    // that of the namespace the legs are re-run in.
    let loopback_scouts = TcpListener::bind((DEVICE_V4, 0)).is_ok();
    let device = if loopback_scouts {
        DEVICE_V4
    } else {
        NO_ROUTE_V4
    };
    // To an asker on the loopback the loopback is an address like another. The device `lo` of the
    // declared network has multicast on, so the asker scouts by it as well.
    let answers = |to_device: String, to_loopback: String| -> Vec<String> {
        std::iter::once(to_device)
            .chain(loopback_scouts.then_some(to_loopback))
            .map(|locators| format!("hello whatami=peer locators=[{locators}]"))
            .collect()
    };
    let on_v4 = answers(
        format!("tcp/{device}:PORT"),
        format!("tcp/127.0.0.1:PORT, tcp/{device}:PORT"),
    );
    // Its own listener is bound to `[::]`, so the addresses of both families are its own.
    let on_both = answers(
        format!("tcp/[LINK-LOCAL]:PORT, tcp/{device}:PORT"),
        format!("tcp/[::1]:PORT, tcp/127.0.0.1:PORT, tcp/[LINK-LOCAL]:PORT, tcp/{device}:PORT"),
    );
    let wildcard_peer: Vec<&str> = on_v4.iter().map(String::as_str).collect();
    let mut own_listener_peer: Vec<&str> = on_both.iter().map(String::as_str).collect();
    own_listener_peer.sort_unstable();
    let loopback_peer = ["hello whatami=peer locators=[tcp/127.0.0.1:PORT]"];
    let loopback_client = ["hello whatami=client locators=[tcp/127.0.0.1:PORT]"];
    let no_locator_client = ["hello whatami=client locators=[]"];
    let no_locator_peer = ["hello whatami=peer locators=[]"];
    let two_listeners_peer =
        ["hello whatami=peer locators=[tcp/127.0.0.1:PORT, tcp/127.0.0.2:PORT]"];
    // R3089 -- before the background bind it names nothing, after it the listener.
    let bound_late_peer = [
        "before the bind: hello whatami=peer locators=[]",
        "after the bind: hello whatami=peer locators=[tcp/127.0.0.1:PORT]",
    ];
    for (shape, want) in [
        (Shape::PeerOnLoopback, &loopback_peer[..]),
        (Shape::PeerOnTheWildcard, &wildcard_peer[..]),
        (Shape::PeerWithNoListener, &own_listener_peer[..]),
        (Shape::PeerListenStatedEmpty, &no_locator_peer[..]),
        // R3076 -- both listeners, as a set: the order the Hello names them in is a hash order.
        (Shape::PeerOnTwoListeners, &two_listeners_peer[..]),
        (Shape::PeerBoundLate, &bound_late_peer[..]),
        (Shape::PeerToldNotToAnswer, &[][..]),
        (Shape::ClientConnectedWithAListener, &loopback_client[..]),
        (Shape::ClientConnectedWithNone, &no_locator_client[..]),
        (Shape::ClientStillSearching, &[][..]),
    ] {
        let of = |built| hellos_of(built, &programs.reference, &programs.probe, shape, want);
        assert_eq!(
            of(&programs.reference),
            want,
            "the REAL library's Hello for {shape:?} is not what this file expects"
        );
        assert_eq!(
            of(&programs.wz),
            want,
            "§5.27 api-compat-c: a wz node of shape {shape:?} does not answer a Scout with the \
             Hello the real library's does"
        );
    }
}

/// The address of the one device beside the loopback in the namespace with no default route.
const NO_ROUTE_V4: &str = "10.251.13.2";

/// The two directions of scouting, scouting and being found, in a network namespace with NO
/// DEFAULT ROUTE.
///
/// A host without one is an isolated lab, a container with no gateway or a board with only a
/// link-local address. Upstream joins the scouting group on each interface address in turn and
/// goes on past a join that fails (`zenoh/src/net/runtime/orchestrator.rs` @
/// `Unable to join multicast group {} on interface {}: {}`), and its client scout needs no group
/// socket at all. wz joined on the interface the kernel's default route names, and without a
/// route that join was refused: a node that scouted ended its open, and a node that listened did
/// not answer (`left: []` against `["hello whatami=peer locators=[tcp/127.0.0.1:PORT]"]` in the
/// answering leg, measured before the change). The pico drop-in has its own copy of this witness
/// (`pico_zscout_legs_hold_in_a_namespace_with_no_default_route_against_a_zenohd`).
///
/// The legs are the ones above, re-run as they are inside the namespace through this test binary
/// ([`NetnsPair::rerun_tests_inside`], which passes this process's environment on, so the legs
/// find the oracle where this one did), and what is compared there is what is compared on the
/// host. The namespace is `NetnsPair`'s: `lo` and one veth end, and no route out.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle and builds a network namespace in a stack of its own; run by \
            run-ci Layer C1cc"]
fn the_scouting_legs_hold_in_a_namespace_with_no_default_route() {
    // The oracle is made present here, before the network, where the fixture store is reached;
    // in the network the same call finds it.
    zenoh_c_oracle();
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            the_scouting_legs_hold_in_a_namespace_with_no_default_route
        ),
        &[],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let netns = NetnsPair::up("zcnoroute", "10.251.13.1/30", &format!("{NO_ROUTE_V4}/30"));
    let routes = netns.default_routes();
    assert!(
        routes.is_empty(),
        "the namespace must have no default route for this leg to say what it says: {routes}"
    );
    netns.rerun_tests_inside(&[
        wz_integration_tests::libtest_name!(
            a_node_with_no_endpoint_finds_a_router_by_scouting_identically_on_wz_and_libzenohc
        ),
        wz_integration_tests::libtest_name!(
            a_node_answers_a_scout_with_the_hello_the_real_library_sends_on_wz_and_libzenohc
        ),
    ]);
}

/// A real node with no endpoint at all finds a node of `built`, which listens on loopback, and the
/// two hear each other. `finder_mode` is the real node's role; its row is first.
fn real_finds(
    built: &Built,
    reference: &Built,
    finder_mode: &str,
    key: &str,
    stated_listener: bool,
    want: &str,
) -> Vec<String> {
    let group = next_group();
    let spec = |mode, listen, tag, delay_ms| Spec {
        mode,
        listen,
        connect: 0,
        key,
        tag,
        group: &group,
        delay_ms,
        timeout_ms: NEVER_MS,
    };
    // A found node that states no listener binds one of its own, as a peer does by default, and
    // names it in its Hello; the finder dials what the Hello names.
    let listen = if stated_listener { a_kept_port() } else { 0 };
    let found = Node::opened_with(built, &spec("peer", listen, "F", 500), &[]);
    let finder = Node::opened_with(reference, &spec(finder_mode, 0, "Y", NEVER_MS), &[]);
    rows_of([(finder, want), (found, want)])
}

/// THE GATE, being dialled: a real node that is told nothing finds a node that listens, by
/// scouting, connects to the locator in its Hello, and the two hear each other.
///
/// The real node is told a delay and a timeout of a day, so its open returns for what it found. A
/// peer's needs more than a node to be found: the found node ends what it sends with the initial
/// interest's Final (R3073), and the row that isolates that is
/// `a_real_peer_that_dials_a_node_opens_at_once_identically_on_wz_and_libzenohc`.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_real_node_that_scouts_finds_a_listening_node_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_real_node_that_scouts_finds_a_listening_node_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    let expect = "open=0 | declare=0 senders=F,Y dups=0";
    // The found node states a loopback listener, or states none and binds its own (R3071).
    for (n, (mode, stated)) in [
        ("client", true),
        ("peer", true),
        ("client", false),
        ("peer", false),
    ]
    .into_iter()
    .enumerate()
    {
        let key = format!("wz/scouting/dialled/{n}");
        let oracle = real_finds(
            &programs.reference,
            &programs.reference,
            mode,
            &key,
            stated,
            expect,
        );
        assert_eq!(
            oracle,
            [expect, expect],
            "the REAL library's rows for a {mode} that finds a peer (listener stated: {stated}) \
             are not what this file expects"
        );
        let wz = real_finds(
            &programs.wz,
            &programs.reference,
            mode,
            &key,
            stated,
            expect,
        );
        assert_eq!(
            wz,
            [expect, expect],
            "§5.27 api-compat-c: a real {mode} that scouts does not find and hear a wz node \
             (listener stated: {stated}) the way it does a real one"
        );
    }
}

/// A real peer that DIALS a node at an endpoint it is told, `connect` stated and scouting on, opens
/// at once and the two hear each other, whichever library the node is.
///
/// The row that isolates the Final: nothing was scouted, so the only thing between the real
/// peer's open and its return is what the other end sends it on connecting. The peer is told a
/// `scouting/delay` of a day, and a node that does not end its declarations with
/// `declare_final{interest_id=0}` leaves it to wait that out.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_real_peer_that_dials_a_node_opens_at_once_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_real_peer_that_dials_a_node_opens_at_once_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    let expect = "open=0 | declare=0 senders=F,Y dups=0";
    let run = |built: &Built, key: &str| {
        let group = next_group();
        let port = a_kept_port();
        let spec = |listen, connect, tag, delay_ms| Spec {
            mode: "peer",
            listen,
            connect,
            key,
            tag,
            group: &group,
            delay_ms,
            timeout_ms: NEVER_MS,
        };
        let found = Node::opened_with(built, &spec(port, 0, "F", 500), &[]);
        let dialler = Node::opened_with(&programs.reference, &spec(0, port, "Y", NEVER_MS), &[]);
        rows_of([(dialler, expect), (found, expect)])
    };
    assert_eq!(
        run(&programs.reference, "wz/scouting/dial/0"),
        [expect, expect],
        "the REAL library's rows for a peer that dials a real peer are not what this file expects"
    );
    assert_eq!(
        run(&programs.wz, "wz/scouting/dial/1"),
        [expect, expect],
        "§5.27 api-compat-c: a real peer that dials a wz peer does not hear it the way it hears a \
         real one"
    );
}

// ---------------------------------------------------------------------------------------------
// Gossip: two peers that each reached a third come to dial each other. R3074.
// ---------------------------------------------------------------------------------------------

/// A hub and two leaves, multicast scouting OFF on all three: the hub listens, each leaf connects
/// to the hub and to nothing else, and each leaf's listener is its own (`listener` says whether it
/// has one). What can introduce the leaves to each other is gossip, and only that: with
/// scouting off nothing else tells them the other exists.
///
/// Each node publishes and subscribes on `key`; `senders` is who a node heard, and a leaf hears the
/// other leaf only through a link of their own, because a peer does not route what it hears from
/// one peer to another. `peers` is how many peers each node holds a link to.
///
/// The rows come back as `[hub, b, c]`, and `want` is what they are to come to.
fn trio(
    hub: &Built,
    b: &Built,
    c: &Built,
    key: &str,
    listens: (bool, bool),
    want: [&str; 3],
) -> Vec<String> {
    trio_with([hub, b, c], [&[], &[], &[]], key, listens, want)
}

/// [`trio`] with environment of its own for each of the three nodes (`[hub, b, c]`), which is how
/// a gossip key is set on ONE of them: the node program turns `GOSSIP_ENABLED`,
/// `GOSSIP_AUTOCONNECT`, `GOSSIP_TARGET`, `GOSSIP_STRATEGY` and `NODE_ID` into the config key
/// each names.
fn trio_with(
    libs: [&Built; 3],
    extra: [&[(&'static str, &'static str)]; 3],
    key: &str,
    (b_listens, c_listens): (bool, bool),
    want: [&str; 3],
) -> Vec<String> {
    let [hub, b, c] = libs;
    let group = next_group();
    let port = a_kept_port();
    let spec = |tag, listen, connect| Spec {
        listen,
        connect,
        ..peer_spec(key, tag, &group)
    };
    let env_of = |listens: bool,
                  own: &[(&'static str, &'static str)]|
     -> Vec<(&'static str, &'static str)> {
        let mut env = vec![("SCOUTING_OFF", "1"), ("PEERS", "1")];
        if !listens {
            env.push(("LISTEN_EMPTY", "1"));
        }
        env.extend_from_slice(own);
        env
    };
    let hub = Node::opened_with(hub, &spec("A", port, 0), &env_of(true, extra[0]));
    let b = Node::opened_with(b, &spec("B", 0, port), &env_of(b_listens, extra[1]));
    let c = Node::opened_with(c, &spec("C", 0, port), &env_of(c_listens, extra[2]));
    rows_of([hub, b, c].into_iter().zip(want))
}

/// The libraries of a trio's three nodes, as the row's placements name them: the real library
/// first, then wz in one place and in all of them.
fn placements(programs: &Programs) -> [(&'static str, [&Built; 3]); 5] {
    let (r, w) = (&programs.reference, &programs.wz);
    [
        ("the real library everywhere", [r, r, r]),
        ("a wz hub", [w, r, r]),
        ("a wz leaf B", [r, w, r]),
        ("a wz leaf C", [r, r, w]),
        ("wz everywhere", [w, w, w]),
    ]
}

/// THE GATE, gossip: two leaves of a hub are introduced to each other, and one dials the other.
///
/// A leaf that has a listener tells the hub where it is when it connects, and the hub tells the
/// other leaf, which dials it. Here only one leaf (B) can be dialled, so only one dial is made
/// and the two never dial each other at once, which the real library does not resolve either: two
/// leaves that BOTH listen are introduced to each other twice, and MEASURED over twelve runs on the
/// real library and on wz alike, nine ended connected, one ended with a link one leaf could not
/// use and two ended with none. That race is upstream's own and is not what this row compares.
///
/// Every node holds two peers and hears all three senders, whichever library any one of them is:
/// the hub's introduction is read by a leaf of the other library, and a leaf of one library
/// dials a leaf of the other.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn two_leaves_of_a_hub_are_introduced_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            two_leaves_of_a_hub_are_introduced_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    let expect = "open=0 | declare=0 senders=A,B,C dups=0 peers=2";
    for (n, (name, [hub, b, c])) in placements(&programs).into_iter().enumerate() {
        let key = format!("wz/gossip/introduced/{n}");
        let got = trio(hub, b, c, &key, (true, false), [expect; 3]);
        let message = if n == 0 {
            "the REAL library's rows for two leaves of a hub, one of them dialable, are not what \
             this file expects"
                .to_owned()
        } else {
            format!(
                "§5.27 api-compat-c: two leaves of a hub are not introduced the way they are by \
                 the real library ({name}); the rows are the hub's, then the dialable leaf's and \
                 the leaf with no listener's"
            )
        };
        assert_eq!(got, [expect; 3], "{message}");
    }
}

/// THE CONTROL of the row above: leaves with no listener are not introduced.
///
/// Neither can be dialled, so neither is told of the other as a node to dial, and with scouting
/// off nothing else introduces them: each hears the hub and itself and no one else, and holds one
/// peer. It is what makes the row above a measurement of the introduction and not of some other
/// path between the leaves, on the real library and on wz both.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn leaves_that_cannot_be_dialled_are_not_introduced_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            leaves_that_cannot_be_dialled_are_not_introduced_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    for (n, (name, [hub, b, c])) in placements(&programs).into_iter().enumerate() {
        let key = format!("wz/gossip/not-introduced/{n}");
        let got = trio(hub, b, c, &key, (false, false), APART);
        assert_eq!(
            got,
            APART,
            "{}",
            if n == 0 {
                "the REAL library's rows for two leaves with no listener are not what this file \
                 expects"
                    .to_owned()
            } else {
                format!(
                    "§5.27 api-compat-c: leaves with no listener meet ({name}), which the real \
                     library does not let them do with nobody to tell them where each other is"
                )
            }
        );
    }
}

// ---------------------------------------------------------------------------------------------
// The gossip keys: what a C session does with them. R3075.
// ---------------------------------------------------------------------------------------------

/// One node's environment, as the node program reads it: a gossip key's json5 value, or an id.
type NodeEnv = &'static [(&'static str, &'static str)];

/// What a trio prints when the two leaves met, all three holding two peers and hearing all three
/// senders, and when they did not: each leaf heard the hub and itself and holds one peer.
const MET: [&str; 3] = [
    "open=0 | declare=0 senders=A,B,C dups=0 peers=2",
    "open=0 | declare=0 senders=A,B,C dups=0 peers=2",
    "open=0 | declare=0 senders=A,B,C dups=0 peers=2",
];
const APART: [&str; 3] = [
    "open=0 | declare=0 senders=A,B,C dups=0 peers=2",
    "open=0 | declare=0 senders=A,B dups=0 peers=1",
    "open=0 | declare=0 senders=A,C dups=0 peers=1",
];

/// One setting of a gossip key on one node of a trio (`env` is `[hub, b, c]`), and whether the
/// leaves still meet under it. Leaf B has a listener and leaf C has none, so the only dial there
/// can be is C's to B, which is what a key on C changes and a key on B or the hub changes by
/// what it lets them tell C.
struct Setting {
    what: &'static str,
    env: [NodeEnv; 3],
    met: bool,
}

/// Every setting is run twice, the real library on all three nodes first and asserted against what
/// MEASURED on it, then with the node that carries the key on wz and the other two real. A setting
/// that is red on the first run is a wrong measurement and says so; one that is red on the second
/// is a wz node that does not read the key the way the real library does.
fn run_settings(programs: &Programs, family: &str, settings: &[Setting]) {
    for (n, setting) in settings.iter().enumerate() {
        let key = format!("wz/gossip/keys/{family}/{n}");
        let expect = if setting.met { MET } else { APART };
        let (r, w) = (&programs.reference, &programs.wz);
        let real = trio_with([r, r, r], setting.env, &key, (true, false), expect);
        assert_eq!(
            real, expect,
            "the REAL library's rows for `{}` are not what this file expects",
            setting.what
        );
        // The node under test is the one that carries the setting; a setting on two nodes (the
        // strategy rows give B and C an id each) puts both of them on wz.
        let libs = [0usize, 1, 2].map(|i| if setting.env[i].is_empty() { r } else { w });
        let got = trio_with(
            libs,
            setting.env,
            &format!("{key}/wz"),
            (true, false),
            expect,
        );
        assert_eq!(
            got, expect,
            "§5.27 api-compat-c: with `{}` on a wz node the leaves do not do what they do on the \
             real library; the rows are the hub's, then the dialable leaf's and the other's",
            setting.what
        );
    }
}

const OFF: NodeEnv = &[("GOSSIP_ENABLED", "false")];
const NO_AUTOCONNECT: NodeEnv = &[("GOSSIP_AUTOCONNECT", "{router:[],peer:[],client:[]}")];
const NO_TARGET: NodeEnv = &[("GOSSIP_TARGET", "{router:[],peer:[]}")];

/// THE GATE, `scouting/gossip/enabled`: a node told not to gossip sends no topology and takes in
/// none, so with it off on the hub, on the leaf that listens or on the leaf that dials, the leaves
/// are not introduced.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_node_told_not_to_gossip_introduces_no_one_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_node_told_not_to_gossip_introduces_no_one_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    run_settings(
        &programs,
        "enabled",
        &[
            Setting {
                what: "gossip off on the hub",
                env: [OFF, &[], &[]],
                met: false,
            },
            Setting {
                what: "gossip off on the leaf that listens",
                env: [&[], OFF, &[]],
                met: false,
            },
            Setting {
                what: "gossip off on the leaf that dials",
                env: [&[], &[], OFF],
                met: false,
            },
        ],
    );
}

/// THE GATE, `scouting/gossip/autoconnect` and `target`: the first is whom a node DIALS when it is
/// told of one and the second whom it TELLS. A leaf that dials nobody does not meet the other; a
/// hub or a listening leaf that dials nobody changes nothing, since neither had a dial to make; a
/// hub or a listening leaf that tells nobody introduces no one, and a dialling leaf that tells
/// nobody still hears of the other and dials it.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_nodes_autoconnect_and_target_decide_whom_it_dials_and_tells_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(a_nodes_autoconnect_and_target_decide_whom_it_dials_and_tells_identically_on_wz_and_libzenohc),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    run_settings(
        &programs,
        "reach",
        &[
            Setting {
                what: "autoconnect empty on the leaf that dials",
                env: [&[], &[], NO_AUTOCONNECT],
                met: false,
            },
            Setting {
                what: "autoconnect empty on the hub",
                env: [NO_AUTOCONNECT, &[], &[]],
                met: true,
            },
            Setting {
                what: "autoconnect empty on the leaf that listens",
                env: [&[], NO_AUTOCONNECT, &[]],
                met: true,
            },
            Setting {
                what: "target empty on the hub",
                env: [NO_TARGET, &[], &[]],
                met: false,
            },
            Setting {
                what: "target empty on the leaf that listens",
                env: [&[], NO_TARGET, &[]],
                met: false,
            },
            Setting {
                what: "target empty on the leaf that dials",
                env: [&[], &[], NO_TARGET],
                met: true,
            },
        ],
    );
}

/// THE GATE, `scouting/gossip/autoconnect_strategy`: under `greater-zid` only the node whose id
/// is the greater dials, so the leaf that dials reaches the other when its id is the greater and
/// does not when it is the lesser; `always` dials either way.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn the_autoconnect_strategy_decides_which_end_dials_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            the_autoconnect_strategy_decides_which_end_dials_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    const GREATER: &str = "{router:\"greater-zid\",peer:\"greater-zid\",client:\"greater-zid\"}";
    const ALWAYS: &str = "{router:\"always\",peer:\"always\",client:\"always\"}";
    run_settings(
        &programs,
        "strategy",
        &[
            Setting {
                what: "greater-zid, the dialling leaf's id the greater",
                env: [
                    &[],
                    &[("NODE_ID", "\"2\"")],
                    &[("NODE_ID", "\"3\""), ("GOSSIP_STRATEGY", GREATER)],
                ],
                met: true,
            },
            Setting {
                what: "greater-zid, the dialling leaf's id the lesser",
                env: [
                    &[],
                    &[("NODE_ID", "\"3\"")],
                    &[("NODE_ID", "\"2\""), ("GOSSIP_STRATEGY", GREATER)],
                ],
                met: false,
            },
            Setting {
                what: "always, the dialling leaf's id the lesser",
                env: [
                    &[],
                    &[("NODE_ID", "\"3\"")],
                    &[("NODE_ID", "\"2\""), ("GOSSIP_STRATEGY", ALWAYS)],
                ],
                met: true,
            },
        ],
    );
}

/// THE GATE, a target that names `client`: the open of a peer whose gossip target includes the
/// role is REFUSED, `-4`, by the real library (`"client" is not allowed as gossip target`), and by
/// wz; a target that names only routers and peers opens, as does one that is empty.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_gossip_target_that_names_clients_fails_the_open_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_gossip_target_that_names_clients_fails_the_open_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    let open_of = |built: &Built, key: &str, target: &'static str| -> String {
        let group = next_group();
        let node = Node::start_with(
            built,
            &peer_spec(key, "Y", &group),
            &[("SCOUTING_OFF", "1"), ("GOSSIP_TARGET", target)],
        );
        let (open, _) = node.open();
        node.end();
        open
    };
    for (n, (target, want)) in [
        (r#"{peer:["client"]}"#, "open=-4"),
        (r#"{router:["router"],peer:["router","client"]}"#, "open=-4"),
        (r#"{peer:["router","peer"]}"#, "open=0"),
        ("{peer:[]}", "open=0"),
    ]
    .into_iter()
    .enumerate()
    {
        let key = format!("wz/gossip/target-client/{n}");
        let real = open_of(&programs.reference, &key, target);
        assert_eq!(
            real, want,
            "the REAL library's open under the target `{target}` is not what this file expects"
        );
        let wz = open_of(&programs.wz, &key, target);
        assert_eq!(
            wz, want,
            "§5.27 api-compat-c: a wz peer's open under the gossip target `{target}` is not the \
             real library's"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// The listen set: every endpoint a node states is bound, and a bind that fails is the open's
// failure unless the config says to go on. R3076.
// ---------------------------------------------------------------------------------------------

/// A port for an endpoint a row states and then binds itself, which the kernel keeps for this test
/// to its end: every test here that asks for one runs in a network and a process of its own, so what
/// is held goes with it. A node dials from ports the kernel picks, and one let go before its
/// listener binds it could be picked for a dial.
fn a_kept_port() -> u16 {
    static KEPT: Mutex<Vec<KeptPort>> = Mutex::new(Vec::new());
    let kept = KeptPort::take();
    let port = kept.port();
    KEPT.lock().expect("no holder panics").push(kept);
    port
}

/// The endpoints of a `listen/endpoints` list on loopback, as the json5 array the node program
/// takes.
fn loopback_endpoints(ports: &[u16]) -> String {
    let each: Vec<String> = ports
        .iter()
        .map(|port| format!("\"tcp/127.0.0.1:{port}\""))
        .collect();
    format!("[{}]", each.join(","))
}

/// A hub built as `hub` that states `listen` and whatever else `hub_extra` sets, and one leaf of
/// `leaf` for each port in `leaf_ports`, each connecting to its port and listening on nothing.
/// Scouting is off, so a leaf reaches the hub only by the endpoint it was given. The rows come back
/// hub first, then the leaves in the order of their ports, tagged `B`, `C`; `want` is what they
/// are to come to.
fn hub_and_leaves(
    hub: &Built,
    leaf: &Built,
    key: &str,
    listen: &str,
    hub_extra: &[(&str, &str)],
    leaf_ports: &[u16],
    want: &[&str],
) -> Vec<String> {
    let group = next_group();
    let spec = |tag, connect| Spec {
        connect,
        ..peer_spec(key, tag, &group)
    };
    let mut hub_env = vec![
        ("SCOUTING_OFF", "1"),
        ("PEERS", "1"),
        ("LISTEN_ENDPOINTS", listen),
    ];
    hub_env.extend_from_slice(hub_extra);
    let hub = Node::opened_with(hub, &spec("A", 0), &hub_env);
    let leaves = leaf_ports
        .iter()
        .zip(["B", "C"])
        .map(|(port, tag)| Node::opened_with(leaf, &spec(tag, *port), LEAF));
    let nodes: Vec<Node> = std::iter::once(hub).chain(leaves).collect();
    assert_eq!(nodes.len(), want.len(), "a row for each node");
    rows_of(nodes.into_iter().zip(want.iter().copied()))
}

/// The environment of a node that reaches others by the endpoint it dials and by nothing else.
const LEAF: NodeEnv = &[("SCOUTING_OFF", "1"), ("PEERS", "1"), ("LISTEN_EMPTY", "1")];

/// What `z_open` returned on a peer that states `listen` and `extra`, as the row's `open=<rc>`.
fn open_code_of(built: &Built, key: &str, listen: &str, extra: &[(&str, &str)]) -> String {
    let group = next_group();
    let mut env = vec![("SCOUTING_OFF", "1"), ("LISTEN_ENDPOINTS", listen)];
    env.extend_from_slice(extra);
    let node = Node::start_with(built, &peer_spec(key, "Y", &group), &env);
    let (open, _) = node.open();
    node.end();
    open
}

/// THE GATE, the listen set: a peer that states two endpoints is reached at BOTH.
///
/// One leaf connects to each endpoint, with scouting off and no listener of its own, so a leaf
/// that is not told where the hub is has no way to it. The hub holds both links, and each leaf
/// holds one and hears the hub and itself and not the other leaf, which neither can dial: on the
/// real library, and on wz only if every endpoint of the list is bound and not only the first.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_peer_that_states_two_listeners_is_reached_at_both_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_peer_that_states_two_listeners_is_reached_at_both_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    for (n, (name, hub)) in [
        ("the real library", &programs.reference),
        ("wz", &programs.wz),
    ]
    .into_iter()
    .enumerate()
    {
        let ports = [a_kept_port(), a_kept_port()];
        let key = format!("wz/listen-set/reach/{n}");
        let rows = hub_and_leaves(
            hub,
            &programs.reference,
            &key,
            &loopback_endpoints(&ports),
            &[],
            &ports,
            &APART,
        );
        assert_eq!(
            rows,
            APART,
            "{}",
            if n == 0 {
                "the REAL library's rows for a peer with two listeners are not what this file \
                 expects"
                    .to_owned()
            } else {
                format!(
                    "§5.27 api-compat-c: a {name} peer that states two listeners is not reached \
                     at both, as the real library is"
                )
            }
        );
    }
}

/// One row of the table of opens: what `z_open` returns for a peer that states `listen` and the
/// settings `extra` (the node program's environment), as the row `open=<rc>`.
struct OpenRow<'a> {
    what: &'a str,
    listen: String,
    extra: &'a [(&'a str, &'a str)],
    want: &'a str,
}

/// One row of the table of skips: the ports a hub states as its `listen`, the ports a leaf is
/// started for (one leaf for each), and the rows the hub and then each leaf print.
struct SkipRow<'a> {
    what: &'a str,
    ports: Vec<u16>,
    leaves: &'a [u16],
    want: &'a [&'a str],
}

/// THE GATE, `listen/exit_on_failure`: an endpoint that cannot be bound fails the open, `-4`, by
/// default and when the key says `true`, whichever of the endpoints it is and whatever is bound
/// before it, on the real library and on wz.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_listener_that_cannot_bind_fails_the_open_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_listener_that_cannot_bind_fails_the_open_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    let taken = TcpListener::bind("127.0.0.1:0").expect("a port to hold");
    let taken_port = taken.local_addr().expect("the held port").port();
    let also_taken = TcpListener::bind("127.0.0.1:0").expect("a second port to hold");
    let also_taken_port = also_taken.local_addr().expect("the held port").port();
    let free = a_kept_port();
    let rows = [
        OpenRow {
            what: "the taken endpoint second, by default",
            listen: loopback_endpoints(&[free, taken_port]),
            extra: &[],
            want: "open=-4",
        },
        OpenRow {
            what: "the taken endpoint first, by default",
            listen: loopback_endpoints(&[taken_port, free]),
            extra: &[],
            want: "open=-4",
        },
        OpenRow {
            what: "every endpoint taken, by default",
            listen: loopback_endpoints(&[taken_port, also_taken_port]),
            extra: &[],
            want: "open=-4",
        },
        OpenRow {
            what: "the taken endpoint second, the key `true`",
            listen: loopback_endpoints(&[free, taken_port]),
            extra: &[("LISTEN_EXIT", "true")],
            want: "open=-4",
        },
        OpenRow {
            what: "a free endpoint alone, by default",
            listen: loopback_endpoints(&[free]),
            extra: &[],
            want: "open=0",
        },
    ];
    for (n, row) in rows.iter().enumerate() {
        let (what, want) = (row.what, row.want);
        let key = format!("wz/listen-set/exit/{n}");
        let real = open_code_of(&programs.reference, &key, &row.listen, row.extra);
        assert_eq!(
            real, want,
            "the REAL library's open with {what} is not what this file expects"
        );
        let wz = open_code_of(&programs.wz, &key, &row.listen, row.extra);
        assert_eq!(
            wz, want,
            "§5.27 api-compat-c: a wz peer's open with {what} is not the real library's"
        );
    }
}

/// THE GATE, `listen/exit_on_failure: false`: the endpoints that cannot be bound are skipped, the
/// open succeeds, and the ones that could be bound accept, on the real library and on wz.
///
/// A leaf of the free endpoint reaches the hub whichever side of the list the taken endpoint is
/// on, and a hub whose every endpoint is taken opens and listens on nothing.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_listener_that_cannot_bind_is_skipped_when_told_to_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_listener_that_cannot_bind_is_skipped_when_told_to_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    let taken = TcpListener::bind("127.0.0.1:0").expect("a port to hold");
    let taken_port = taken.local_addr().expect("the held port").port();
    let also_taken = TcpListener::bind("127.0.0.1:0").expect("a second port to hold");
    let also_taken_port = also_taken.local_addr().expect("the held port").port();
    let off = [("LISTEN_EXIT", "false")];
    let one_leaf = [
        "open=0 | declare=0 senders=A,B dups=0 peers=1",
        "open=0 | declare=0 senders=A,B dups=0 peers=1",
    ];
    let alone = ["open=0 | declare=0 senders=A dups=0 peers=0"];
    for (n, (hub_name, hub)) in [
        ("the real library", &programs.reference),
        ("wz", &programs.wz),
    ]
    .into_iter()
    .enumerate()
    {
        let free = a_kept_port();
        let rows = [
            SkipRow {
                what: "the taken endpoint second",
                ports: vec![free, taken_port],
                leaves: &[free],
                want: &one_leaf,
            },
            SkipRow {
                what: "the taken endpoint first",
                ports: vec![taken_port, free],
                leaves: &[free],
                want: &one_leaf,
            },
            SkipRow {
                what: "every endpoint taken",
                ports: vec![taken_port, also_taken_port],
                leaves: &[],
                want: &alone,
            },
        ];
        for (m, row) in rows.iter().enumerate() {
            let (what, want) = (row.what, row.want);
            let key = format!("wz/listen-set/skip/{n}/{m}");
            let got = hub_and_leaves(
                hub,
                &programs.reference,
                &key,
                &loopback_endpoints(&row.ports),
                &off,
                row.leaves,
                want,
            );
            assert_eq!(
                got,
                want,
                "{}",
                if n == 0 {
                    format!(
                        "the REAL library's rows with {what}, `listen/exit_on_failure: false`, \
                         are not what this file expects"
                    )
                } else {
                    format!(
                        "§5.27 api-compat-c: a {hub_name} peer with {what} and \
                         `listen/exit_on_failure: false` is not what the real library is"
                    )
                }
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The bind phase: how long and how often an endpoint that cannot be bound is tried. R3089.
// ---------------------------------------------------------------------------------------------

/// When the test lets go of the one port a peer states as its listener.
enum LetGo {
    /// At the node's n-th refusal: the next attempt finds the port free, whenever it is made.
    AtRefusal(usize),
    /// Once the open returned and a bind was refused: only an attempt made behind the open finds
    /// the port free.
    AfterTheOpen,
    Never,
}

/// One row of the table of bind budgets: what is done to the one port a peer states as its
/// listener, the settings the peer is given, and what the open and the listener do.
struct BudgetRow<'a> {
    what: &'a str,
    let_go: LetGo,
    extra: &'a [(&'a str, &'a str)],
    /// The least `z_open` may take in milliseconds, whichever library it is: the waits of the
    /// schedule before the attempt that finds the port free, or the budget it runs out.
    open_at_least_ms: u64,
    /// The row the node comes to, then that of a leaf started once the node listens, or `None` for
    /// a row that starts no leaf.
    hub: &'a str,
    leaf: Option<&'a str>,
}

/// The node and its leaf, as [`BudgetRow`] sets them up: their rows, and how long the node's open
/// took in milliseconds.
fn budget_run(hub: &Built, leaf: &Built, key: &str, row: &BudgetRow<'_>) -> (Vec<String>, u64) {
    let group = next_group();
    let port = a_kept_port();
    let taken = TcpListener::bind(("127.0.0.1", port)).expect("the port is free to take");
    let listen = loopback_endpoints(&[port]);
    let mut env = vec![
        ("SCOUTING_OFF", "1"),
        ("PEERS", "1"),
        ("LISTEN_ENDPOINTS", listen.as_str()),
    ];
    env.extend_from_slice(row.extra);
    let node = Node::start_with(hub, &peer_spec(key, "A", &group), &env);
    let kept = match row.let_go {
        LetGo::AtRefusal(times) => {
            node.said("refused", times);
            drop(taken);
            None
        }
        LetGo::AfterTheOpen => {
            node.open();
            node.said("refused", 1);
            drop(taken);
            None
        }
        LetGo::Never => Some(taken),
    };
    let (_, open_ms) = node.open();
    let mut nodes = vec![(node, row.hub)];
    if let Some(want) = row.leaf {
        nodes[0].0.said("listening", 1);
        let spec = Spec {
            connect: port,
            ..peer_spec(key, "B", &group)
        };
        nodes.push((Node::opened_with(leaf, &spec, LEAF), want));
    }
    let rows = rows_of(nodes);
    drop(kept);
    (rows, open_ms)
}

/// THE GATE, the bind phase: an endpoint that cannot be bound is tried again, on the `listen/retry`
/// schedule, when `listen/timeout_ms` is not zero.
///
/// With `exit_on_failure` true (the default) the open is HELD UP until the endpoint binds, and
/// fails with -4 when the budget is spent first; with it false the open returns at once and the
/// endpoint is bound in the background, to be reached once it is, however long past the budget. A budget of zero, the shipped
/// default, tries once.
///
/// The port is let go at a refusal the node says, so which attempt finds it free is the row's and
/// not the machine's, and a budget that is not to run out is a day.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_bind_that_fails_is_tried_again_inside_its_budget_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_bind_that_fails_is_tried_again_inside_its_budget_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    const ALONE: &str = "open=0 | declare=0 senders=A dups=0 peers=0";
    const REACHED: &str = "open=0 | declare=0 senders=A,B dups=0 peers=1";
    const NEVER: (&str, &str) = ("LISTEN_TIMEOUT", "86400000");
    const SHORT: (&str, &str) = ("LISTEN_TIMEOUT", "600");
    const UNBOUNDED: (&str, &str) = ("LISTEN_TIMEOUT", "-1");
    const GO_ON: (&str, &str) = ("LISTEN_EXIT", "false");
    const QUICK: (&str, &str) = (
        "LISTEN_RETRY",
        "{period_init_ms:200,period_max_ms:2000,period_increase_factor:2}",
    );
    const NEXT_DAY: (&str, &str) = (
        "LISTEN_RETRY",
        "{period_init_ms:86400000,period_max_ms:86400000,period_increase_factor:2}",
    );
    let rows = [
        BudgetRow {
            what: "a port let go at the first refusal, a budget of a day, the default schedule",
            let_go: LetGo::AtRefusal(1),
            extra: &[NEVER],
            open_at_least_ms: 1000,
            hub: ALONE,
            leaf: None,
        },
        BudgetRow {
            what: "a port let go at the third refusal, a budget of a day, 200 ms doubling",
            let_go: LetGo::AtRefusal(3),
            extra: &[NEVER, QUICK],
            open_at_least_ms: 200 + 400 + 800,
            hub: ALONE,
            leaf: None,
        },
        BudgetRow {
            what: "a port that stays taken, a budget of 0.6 s",
            let_go: LetGo::Never,
            extra: &[SHORT],
            open_at_least_ms: 600,
            hub: "open=-4",
            leaf: None,
        },
        BudgetRow {
            what: "a port let go at the first refusal, a budget of 0.6 s, a retry the next day",
            let_go: LetGo::AtRefusal(1),
            extra: &[SHORT, NEXT_DAY],
            open_at_least_ms: 600,
            hub: "open=-4",
            leaf: None,
        },
        BudgetRow {
            what: "a port that stays taken, a budget of 0.6 s, exit_on_failure false",
            let_go: LetGo::Never,
            extra: &[SHORT, GO_ON],
            open_at_least_ms: 0,
            hub: ALONE,
            leaf: None,
        },
        BudgetRow {
            what: "a port let go once the open returned, no bound on the budget, exit_on_failure \
                   false",
            let_go: LetGo::AfterTheOpen,
            extra: &[UNBOUNDED, GO_ON],
            open_at_least_ms: 0,
            hub: REACHED,
            leaf: Some(REACHED),
        },
        BudgetRow {
            what: "a port let go at the refusal past a budget of 0.3 s, 200 ms doubling, \
                   exit_on_failure false",
            let_go: LetGo::AtRefusal(3),
            extra: &[("LISTEN_TIMEOUT", "300"), GO_ON, QUICK],
            open_at_least_ms: 0,
            hub: REACHED,
            leaf: Some(REACHED),
        },
        BudgetRow {
            what: "a port let go at the first refusal, no bound on the budget, exit_on_failure \
                   true",
            let_go: LetGo::AtRefusal(1),
            extra: &[UNBOUNDED],
            open_at_least_ms: 1000,
            hub: REACHED,
            leaf: Some(REACHED),
        },
        BudgetRow {
            what: "a port let go at the first refusal and the shipped budget of zero",
            let_go: LetGo::AtRefusal(1),
            extra: &[],
            open_at_least_ms: 0,
            hub: "open=-4",
            leaf: None,
        },
    ];
    for (n, row) in rows.iter().enumerate() {
        for (library, hub, is_real) in [
            ("the real library", &programs.reference, true),
            ("wz", &programs.wz, false),
        ] {
            let key = format!("wz/listen-set/budget/{n}/{}", u8::from(is_real));
            let (got, open_ms) = budget_run(hub, &programs.reference, &key, row);
            let who = if is_real {
                String::from("the REAL library's")
            } else {
                format!("§5.27 api-compat-c: a {library} peer's")
            };
            let want: Vec<&str> = std::iter::once(row.hub).chain(row.leaf).collect();
            assert_eq!(
                got, want,
                "{who} node, then the leaf started once it listens, with {} are not what this \
                 file expects",
                row.what
            );
            assert!(
                open_ms >= row.open_at_least_ms,
                "{who} open took {open_ms} ms with {}, less than {}",
                row.what,
                row.open_at_least_ms
            );
        }
    }
}

/// A hub whose only listener binds in the BACKGROUND, a node B that dials the hub once it has and
/// also listens, and a node C that dials B alone, all three with scouting off. Their rows are
/// returned as `[hub, b, c]`.
///
/// The hub's port is taken by this test and let go once the hub's open returned and its bind was
/// refused. B starts when the hub says it listens, and C when B holds the hub. C knows no address
/// but B's, so it can reach the hub only if B tells it where the hub is: B was told by the hub, at
/// its own bootstrap, and the address the hub tells is one of the listeners it holds then.
fn late_hub_line(probe: &Built, hub: &Built, b: &Built, c: &Built, key: &str) -> Vec<String> {
    let group = next_group();
    let (port_hub, port_b) = (a_kept_port(), a_kept_port());
    let taken = TcpListener::bind(("127.0.0.1", port_hub)).expect("the port is free to take");
    let hub_listens = loopback_endpoints(&[port_hub]);
    let spec = |tag, listen, connect| Spec {
        listen,
        connect,
        ..peer_spec(key, tag, &group)
    };
    let hub_node = Node::opened_with(
        hub,
        &spec("A", 0, 0),
        &[
            ("PEERS", "1"),
            ("LISTEN_ENDPOINTS", hub_listens.as_str()),
            ("LISTEN_TIMEOUT", "-1"),
            ("LISTEN_EXIT", "false"),
        ],
    );
    hub_node.said("refused", 1);
    drop(taken);
    // The hub gossips the locators its Hello names, which are its listener's some time after the
    // socket listens. It alone scouts here, so nobody is met by it.
    let asker = asker(probe, &group, 2);
    let named = format!("locators=[tcp/127.0.0.1:{port_hub}]");
    asker.until_said(&format!("the hub's {named}"), |said| {
        said.iter().any(|line| line.contains(&named)).then_some(())
    });
    asker.end();
    let b_node = Node::opened_with(
        b,
        &spec("B", port_b, port_hub),
        &[("SCOUTING_OFF", "1"), ("PEERS", "1")],
    );
    b_node.stands_at("open=0 | declare=0 senders=A,B dups=0 peers=1");
    let c_node = Node::opened_with(c, &spec("C", 0, port_b), LEAF);
    rows_of([hub_node, b_node, c_node].into_iter().zip(MET))
}

/// THE GATE, gossip of a listener bound late: a node that dials a hub only after the hub's
/// background bind is told where the hub is, and tells it on to a node that dials it, so a third
/// node reaches the hub by an address it was never given.
///
/// Every node ends up holding two peers and hearing all three senders: C dialled B alone and
/// found the hub from B's gossip. The row asserts the real library's rows first, and then the
/// same line with a wz hub, the node whose listener binds late.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_listener_bound_late_is_gossiped_to_a_node_that_dials_its_neighbour_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(a_listener_bound_late_is_gossiped_to_a_node_that_dials_its_neighbour_on_wz_and_libzenohc),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    let (r, w) = (&programs.reference, &programs.wz);
    for (n, (name, [hub, b, c])) in [
        ("the real library everywhere", [r, r, r]),
        ("a wz hub", [w, r, r]),
    ]
    .into_iter()
    .enumerate()
    {
        let key = format!("wz/gossip/late-hub/{n}");
        let got = late_hub_line(&programs.probe, hub, b, c, &key);
        assert_eq!(
            got,
            MET,
            "{}",
            if n == 0 {
                String::from(
                    "the REAL library's rows for a hub whose listener binds late are not what \
                     this file expects",
                )
            } else {
                format!(
                    "§5.27 api-compat-c: a node that dials the neighbour of a hub whose listener \
                     bound late does not find the hub, as it does on the real library ({name}); \
                     the rows are the hub's, then B's and C's"
                )
            }
        );
    }
}

// ---------------------------------------------------------------------------------------------
// The order a session starts its halves in. R3125.
// ---------------------------------------------------------------------------------------------

/// THE GATE, the order a peer starts in: a peer is findable once its connect walk has ended and
/// not before.
///
/// Upstream's `start_peer` binds the listeners, walks the configured endpoints and only then
/// starts scouting, which is where the responder is spawned. A walk that is one attempt the open
/// waits for (`connect/timeout_ms: 0`) against an endpoint that accepts and says nothing keeps the
/// peer unfindable for as long as the attempt lasts. wz started its responder as soon as the
/// listener was bound, so the same peer answered a Scout in the middle of its own walk.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_peer_answers_a_scout_only_after_its_connect_walk_ends_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_peer_answers_a_scout_only_after_its_connect_walk_ends_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    let shape = Shape::PeerWalkingItsConnects;
    let expected = ["after the walk: hello whatami=peer locators=[tcp/127.0.0.1:PORT]"];
    let of = |built| {
        hellos_of(
            built,
            &programs.reference,
            &programs.probe,
            shape,
            &expected,
        )
    };
    assert_eq!(
        of(&programs.reference),
        expected,
        "the REAL library's answers for a peer in the middle of its connect walk are not what \
         this file expects"
    );
    assert_eq!(
        of(&programs.wz),
        expected,
        "§5.27 api-compat-c: a wz peer answers a Scout while its connect walk is still under \
         way, where the real library answers none until the walk has ended"
    );
}

/// THE GATE, the order a router starts in: its open returns only after `scouting/delay`, whether
/// or not it scouts and whether or not it was told an endpoint to wait for. Its `scouting/timeout`
/// is a day, so what the open waited for is the delay.
///
/// Upstream's `start_router` ends with an unconditional sleep of the delay. A peer waits that long
/// for its start conditions and returns at once when they are met; a router waits it out. wz
/// opened a router at once.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_router_holds_its_open_for_scouting_delay_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            a_router_holds_its_open_for_scouting_delay_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    for (n, env) in [&[][..], &[("SCOUTING_OFF", "1")][..]]
        .into_iter()
        .enumerate()
    {
        let key = format!("wz/start/router/{n}");
        let scouts = env.is_empty();
        let waits = (900, NEVER_MS);
        let (oracle, oracle_ms) = alone(&programs.reference, "router", &key, waits, env, ALONE);
        assert_eq!(
            oracle,
            [ALONE],
            "the REAL library's row for a lone router (scouting on: {scouts})"
        );
        assert!(
            oracle_ms >= 900,
            "the real router's open took {oracle_ms} ms with a delay of 900 (scouting on: {scouts})"
        );
        let (wz, wz_ms) = alone(&programs.wz, "router", &key, waits, env, ALONE);
        assert_eq!(
            wz, oracle,
            "§5.27 api-compat-c: a lone wz router does not answer as the real one does \
             (scouting on: {scouts})"
        );
        assert!(
            wz_ms >= 900,
            "a wz router's open took {wz_ms} ms with a delay of 900 (scouting on: {scouts}): it \
             did not hold its open for `scouting/delay`"
        );
    }
}

/// The client under test finds a real router by scouting and hears it; the router leaves; a second
/// real router comes up on the same group. Returns the client's row once a real client started
/// after it found that router, and the client under test published for five seconds more.
fn client_whose_node_is_lost(client_under_test: &Built, reference: &Built, key: &str) -> String {
    let group = next_group();
    let router = |tag| {
        let spec = Spec {
            mode: "router",
            listen: a_kept_port(),
            ..peer_spec(key, tag, &group)
        };
        Node::opened_with(reference, &spec, &[])
    };
    let client = |built, tag| {
        let spec = Spec {
            mode: "client",
            timeout_ms: NEVER_MS,
            ..peer_spec(key, tag, &group)
        };
        Node::opened_with(built, &spec, &[("ROUTERS", "1")])
    };
    let first = router("A");
    let mut node = client(client_under_test, "C");
    node.stands_at("open=0 | declare=0 senders=A,C dups=0 routers=1");
    first.end();
    node.stands_at("open=0 | declare=0 senders=A,C dups=0 routers=0");
    let second = router("B");
    let finder = client(reference, "D");
    finder.stands_at("open=0 | declare=0 senders=B,D dups=0 routers=1");
    node.ask_row(25, "C");
    let row = node.row();
    for node in [node, finder, second] {
        node.end();
    }
    row
}

/// THE GATE, a client that scouted its node and lost it: it does not search again.
///
/// Upstream re-dials a lost session's CONFIGURED endpoints and no others (`closed_session` reads
/// `connect/endpoints`), so a client that was handed its node by a Scout has nothing to re-dial and
/// stays where it is: a router that comes up afterwards, on the same group and answering, is never
/// connected to. The R3070 note that a client's search being re-run was "measured and not built"
/// listed it as a gap; this row measures it on the real library and finds the real client does
/// not do it either.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_client_that_scouted_its_node_does_not_search_again_when_it_is_lost_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(a_client_that_scouted_its_node_does_not_search_again_when_it_is_lost_on_wz_and_libzenohc),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    // The client hears its own samples and the first router's, and never the second router's.
    let expected = "open=0 | declare=0 senders=A,C dups=0 routers=0";
    let oracle = client_whose_node_is_lost(
        &programs.reference,
        &programs.reference,
        "wz/start/client-lost/0",
    );
    assert_eq!(
        oracle, expected,
        "the REAL library's row for a client that lost the node it scouted"
    );
    let wz = client_whose_node_is_lost(&programs.wz, &programs.reference, "wz/start/client-lost/1");
    assert_eq!(
        wz, oracle,
        "§5.27 api-compat-c: a wz client that lost the node it scouted does not behave as the \
         real one does"
    );
}

// ---------------------------------------------------------------------------------------------
// An IPv6 scouting group. R3126.
// ---------------------------------------------------------------------------------------------

/// Two peers of `y` and `reference` on `group`, the tested one first, each told `env`: their rows,
/// which are to come to `want`.
fn two_peers_on(
    y: &Built,
    reference: &Built,
    (key, group): (&str, &str),
    env: &[(&str, &str)],
    want: [&str; 2],
) -> Vec<String> {
    let y = Node::opened_with(y, &peer_spec(key, "Y", group), env);
    let x = Node::opened_with(reference, &peer_spec(key, "X", group), env);
    rows_of([y, x].into_iter().zip(want))
}

/// An IPv6 scouting group of a scope wider than a link's own. Measured on the real library, whose
/// default interface list holds IPv4 addresses ALONE (`commons/zenoh-util/src/net/mod.rs` @
/// `if ipaddr.is_ipv4() {`), so the Scout leaves from sockets that cannot send to an IPv6 group: the
/// open succeeds, and the two peers never find each other, each opening after `scouting/delay` and
/// hearing only itself. The network's device holds an IPv6 address, so the host carries the group.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_node_scouting_on_an_ipv6_group_behaves_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "scouting-interfaces",
        &wz_codegen_build::libtest_name!(
            a_node_scouting_on_an_ipv6_group_behaves_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    let alone = ["Y", "X"].map(|tag| format!("open=0 | declare=0 senders={tag} dups=0"));
    let want = alone.each_ref().map(String::as_str);
    let run = |y, group| {
        let key = format!("wz/scouting/v6/{group}");
        two_peers_on(y, &programs.reference, (&key, group), &[], want)
    };
    // Every group is graded before a row decides: which scopes differ is the finding.
    let groups = ["[ff05::231]:7603", "[ff0e::231]:7604"];
    let graded = groups.map(|group| {
        (
            group,
            run(&programs.reference, group),
            run(&programs.wz, group),
        )
    });
    for (group, oracle, wz) in &graded {
        assert_eq!(
            oracle, &want,
            "the REAL library's rows for two peers on {group} are not what this file expects: \
             {graded:?}"
        );
        assert_eq!(
            wz, oracle,
            "§5.27 api-compat-c: a wz peer (first) and a real peer on the IPv6 group {group} do \
             not end as two real peers do: {graded:?}"
        );
    }
}

/// An IPv6 scouting group of a link's own scope (`ff02::`, `ff12::`) is where wz goes on and the
/// real library does not. Upstream binds its scouting socket to the group with no scope id
/// (`zenoh/src/net/runtime/orchestrator.rs` @
/// `match socket.bind(&SocketAddr::new(addr, sockaddr.port()).into()) {`), which Linux refuses for a
/// group of that scope on every host, so its open fails; wz binds the group in the zone of an
/// interface, and two wz peers find each other there. Turned red by a wz that fails the open as the
/// real library does, by one that opens on a group it does not reach, and by a real library that
/// opens, which ends the difference.
// wz-proves: none -- states where wz opens and the original cannot; no original is reached
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_node_scouting_on_an_ipv6_group_of_a_links_scope_opens_where_libzenohc_cannot() {
    if wz_codegen_build::enter_network(
        "scouting-interfaces",
        &wz_codegen_build::libtest_name!(
            a_node_scouting_on_an_ipv6_group_of_a_links_scope_opens_where_libzenohc_cannot
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let Programs { reference, wz, .. } = &programs();
    let refused = "open=-4";
    let met = "open=0 | declare=0 senders=X,Y dups=0";
    // Every group is graded before a row decides: which scopes differ is the finding.
    let graded = ["[ff02::231]:7601", "[ff12::231]:7602"].map(|group| {
        let key = format!("wz/scouting/v6/{group}");
        let rows = |y, x, want| two_peers_on(y, x, (&key, group), &[], want);
        (
            group,
            rows(reference, reference, [refused; 2]),
            rows(wz, reference, [ALONE, refused]),
            rows(wz, wz, [met; 2]),
        )
    });
    for (group, both_real, beside_real, both_wz) in &graded {
        assert_eq!(
            both_real, &[refused; 2],
            "the REAL library's rows for two peers on {group} are not what this file expects: \
             {graded:?}"
        );
        assert_eq!(
            beside_real,
            &[ALONE, refused],
            "a wz peer (first) beside a real one that cannot open on {group}: {graded:?}"
        );
        assert_eq!(
            both_wz, &[met; 2],
            "two wz peers on {group} do not find each other: {graded:?}"
        );
    }
}

/// The devices of the `scouting-interfaces` network (`scripts/lib/netns-topology.sh` @
/// `netns_net_scouting_interfaces() {`), both up and multicast-capable: one that holds an IPv4 and
/// an IPv6 address, and one that holds no IPv4 address.
const DEVICE: &str = "wzhost0";
const DEVICE_V4: &str = "10.250.255.1";
const DEVICE_V6: &str = "fd00:250:255::1";
const DEVICE_WITH_NO_V4: &str = "wzbare0";

/// An IPv6 interface named for an IPv6 group. Measured on the real library: the interface key
/// takes the address literal as it is, and the Scout then leaves for the group by that interface.
/// Upstream joins an IPv6 group once, on interface 0, and a Scout sent by another interface is
/// heard only when the two are the same one. In the `scouting-interfaces` network they are: every
/// IPv6 group is routed to the device that holds the address, so two peers find each other.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_node_scouting_on_an_ipv6_group_by_an_ipv6_interface_behaves_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "scouting-interfaces",
        &wz_codegen_build::libtest_name!(a_node_scouting_on_an_ipv6_group_by_an_ipv6_interface_behaves_identically_on_wz_and_libzenohc),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    let key = "wz/scouting/v6iface";
    let group = "[ff05::232]:7620";
    let met = "open=0 | declare=0 senders=X,Y dups=0";
    let by = [("SCOUT_IFACE", DEVICE_V6)];
    assert_eq!(
        two_peers_on(
            &programs.reference,
            &programs.reference,
            (key, group),
            &by,
            [met, met],
        ),
        [met, met],
        "the REAL library's rows for two peers on {group} by {DEVICE_V6} are not what this file \
         expects"
    );
    assert_eq!(
        two_peers_on(
            &programs.wz,
            &programs.reference,
            (key, group),
            &by,
            [met, met],
        ),
        [met, met],
        "§5.27 api-compat-c: a wz peer (first) and a real peer on the IPv6 group {group} by the \
         interface {DEVICE_V6} do not end as two real peers do"
    );
}

/// The interface key as a list and as a name. Upstream's `get_interfaces` splits the text on commas,
/// trims each part, takes an address literal as it is and otherwise asks `get_interface` for the
/// FIRST IPv4 address of the interface of that name; a part that finds nothing is logged and
/// dropped (`zenoh/src/net/runtime/orchestrator.rs` @ `pub fn get_interfaces`). So a name that
/// matches nothing, and an interface that holds no IPv4 address, leave the node with no interface
/// to scout by: the open succeeds, nothing is sent, and the node ends alone. Every other text
/// reaches the device that holds the address, which carries every group of the stack, and two peers
/// that scout by it meet.
// wz-proves: api-compat-c zenoh-c->wz partial
#[test]
#[ignore = "reads a zenoh-c oracle; run by run-ci Layer C1cc (which builds the matching \
            ABI arm this needs)"]
fn a_node_scouting_by_an_interface_list_or_name_behaves_identically_on_wz_and_libzenohc() {
    if wz_codegen_build::enter_network(
        "scouting-interfaces",
        &wz_codegen_build::libtest_name!(
            a_node_scouting_by_an_interface_list_or_name_behaves_identically_on_wz_and_libzenohc
        ),
        &[ZENOH_C_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let programs = programs();
    // Each text with whether two peers that scout by it meet.
    let cases = [
        (DEVICE.to_owned(), true),
        (format!("  {DEVICE}  "), true),
        (format!("{DEVICE},{DEVICE_V4}"), true),
        (format!("{DEVICE_V4},{DEVICE}"), true),
        (format!("no-such-nic0,{DEVICE_V4}"), true),
        (format!("{DEVICE_V4},no-such-nic0"), true),
        (DEVICE_WITH_NO_V4.to_owned(), false),
        ("no-such-nic0".to_owned(), false),
    ];
    let mut mismatches: Vec<String> = Vec::new();
    for (n, (text, meet)) in cases.iter().enumerate() {
        let key = format!("wz/scouting/ifacelist/{n}");
        let group = next_group();
        let expect = |tag: &str| {
            let senders = if *meet { "X,Y" } else { tag };
            format!("open=0 | declare=0 senders={senders} dups=0")
        };
        let rows = ["Y", "X"].map(expect);
        let want = rows.each_ref().map(String::as_str);
        let by = [("SCOUT_IFACE", text.as_str())];
        let run = |y| two_peers_on(y, &programs.reference, (&key, &group), &by, want);
        assert_eq!(
            run(&programs.reference),
            want,
            "the REAL library's rows for two peers on {group} by {text:?} are not what this file \
             expects"
        );
        // Every text is graded before the row decides: which texts differ, and how, is the
        // finding, and the first one alone hides the rest.
        let wz = run(&programs.wz);
        if wz != want {
            mismatches.push(format!("{text:?}: wz and real {wz:?}, two real {want:?}"));
        }
    }
    assert!(
        mismatches.is_empty(),
        "§5.27 api-compat-c: a wz peer (first) and a real peer do not end as two real peers do \
         by {} of {} interface text(s):\n{}",
        mismatches.len(),
        cases.len(),
        mismatches.join("\n")
    );
}

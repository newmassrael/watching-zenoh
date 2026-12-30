# Link paths: one settings model for listeners, links, nodes and groups of links

Status: reference, 2026-12-14.

`zext_config_set_link_settings` states what one endpoint's link is opened with apart from the
session's (`docs/design/zext-link-settings.md`, `docs/design/link-settings-pace.md`). This note
extends that one statement into the model every per-link setting of the configuration is read
from: how long a link's handshake may take, what is made of a link that crossed it, what a node
is answered with, and a named bundle of endpoints (a path) with tasks of its own.

## 1. What upstream does

- **Handshake time is one value per node.** zenoh holds every open of an endpoint to
  `transport/unicast/open_timeout` and every accept to `accept_timeout`
  (`commons/zenoh-config/src/defaults.rs` @ `open_timeout: 10_000,` and
  `accept_timeout: 10_000,`); zenoh-pico's TCP endpoint carries a `tout` key of its own
  (`vendor/zenoh-pico/include/zenoh-pico/link/config/tcp.h` @
  `#define TCP_CONFIG_TOUT_STR "tout"`), the socket's, not the handshake's.
- **Two links that crossed** are settled by the node's transport manager, one rule per node: a
  link to a node it holds a transport to is handed to that transport
  (`io/zenoh-transport/src/unicast/manager.rs` @ `self.init_existing_transport_unicast(`).
- **No statement per node** exists in either upstream.
- **Each link has a receive task and a transmit task of its own** in zenoh, spawned on the
  process's runtimes (`io/zenoh-transport/src/unicast/universal/link.rs` @
  `.spawn_with_rt(zenoh_runtime::ZRuntime::RX, task);`), and its keep-alives are written by the
  transmit task, apart from the receive (`io/zenoh-transport/src/unicast/universal/link.rs` @
  `.spawn_with_rt(zenoh_runtime::ZRuntime::TX, task);`). zenoh-pico runs one read task and one
  lease task per session (`zp_task_read_options_t`, `zp_task_lease_options_t`).
- **A handler with a bounded queue** between the receive and the program's callback is zenoh's
  FIFO channel, which blocks the receive while it is full
  (`zenoh/src/api/handlers/fifo.rs` @ `let (sender, receiver) = flume::bounded(self.capacity);`).

## 2. Four layers, one rule

A link reads each member from the innermost layer that states it:

    session    the configuration's value
    path       a named bundle of endpoints (section 4)
    endpoint   the endpoint dialled, listened on or joined
    node       the node the link reached, once its handshake names it

`LinkSettings::within` is the one rule: a member an inner layer states wins, and one it leaves
unstated is the outer layer's. `LinkStatements::of` reads an endpoint inside its path;
`LinkStatements::of_node` reads a node inside that. A link taken on a listener reads its
listener's statement (inside the listener's path) until its handshake names its node; from the
InitSyn on it answers with the node's statement read inside that.

What bounds a member is unchanged: a value that sizes memory or the wire is at most the layer
outside it, a value of time is any but zero. The open judges every endpoint a statement or a path
names, and every node, before anything is bound or dialled.

## 3. The members this note adds

| member | of | what it governs |
|---|---|---|
| `handshake_ms` | a link | how long a dialled link's dial and handshake, or a taken link's handshake, may take; the session's `open_timeout` and `accept_timeout` where unstated |
| `crossing` | a link | `keep-each` or `tie-by-zid` for a link and one that went the other way to the same node: the session's `crossing-links` where unstated; the order two zids are tied by stays the session's `link-tie-order`, which both ends must read alike |
| `send_ms` | a link, a group | how long a message that may not be dropped waits for room on it, at most the lease the link advertises; the session's wait where unstated. A reply a program's thread makes outside the callback waits 5 s where unstated, for as long as the link's peer acknowledges more of what it is sent within each wait, and is refused one to two of those waits after the last byte acknowledged. A peer whose receive buffer filled acknowledges more only once about all of it was read, so one that reads slowly needs a wait longer than that buffer divided by the rate it reads at. A message sent on several links waits on each for that link's own |
| `retry` | a link, a group | the first and the longest of the waits between two tries of the endpoint, each twice the last: a lost link's dial, a port that could not be taken, a group that could not be joined; the build's pace where unstated |
| `init_phase_ms`, `open_phase_ms` | a link | how long each of the two exchanges of the handshake may take, counted from its own start; the whole handshake's bound alone where unstated |
| `first_open_ms` | a dialled link | how long the session's open waits for its first link: the longest of the endpoints it dials, the session's wait standing for one that states none, and no wait at all where each states 0 |
| `group_keep_alive` | a group | how many keep-alives it sends in one lease, whatever its preset; a member of its own since `keep_alive`, published before it, is refused for a group |
| `write_filter` | a link, a group | whether a write of an entity with a write filter is held back from it by what its own peer declared (`on`) or never (`off`); as the session's `write-filter-scope` says where unstated. A group is sent every write under each. A node's statement is read over its endpoint's |
| `max_links` | an endpoint listened on | how many links taken on it the session holds at once, at most what it holds in all; the session's own bound alone where unstated. Each address counts by itself, and a link counts from the end of its handshake, where one past the count is refused, until it is gone |

The five rows from `send_ms` on are the `link-times` capability's, the next the
`link-write-filter` capability's and the last the `link-capacity` capability's (section 5): a build
without one holds none of its members, and its door refuses a statement that names one.

A node's statement is a link's: no carrier (the stack is chosen before the node is known), no
beacon interval, no member cap, no group's keep-alives, no count of links and no wait of the open
for its first link (read before any link names its node). A crossing pair is one dialled link and one taken link; the
two are judged against each other only where each reads `tie-by-zid`, its own statement or the
session's: a link that reads `keep-each` judges no other link and is the rival of none. Both
ends of a pair then decide alike where they state alike, as the session-wide rule already asks
of them; a rule that judged the pair by one side's statement alone would let the two ends read
the pair by different links' statements.

Every member of time refuses 0, which states nothing, but `first_open_ms`, whose 0 is a wait for
none: the open returns with its first dial begun and the session dials on behind it without end.
`handshake_ms` bounds the whole of a dialled link, its dial and its handshake together, so no
member bounds the dial alone. An exchange's bound past the whole is never reached and is no
refusal, as no other relation between two members of time is one but the send wait's to the
lease, which a waiting write would otherwise outlive.

The bound of a dial is read when the dial is asked for (`FaceIo::life_times`): each dial of
a walk over several endpoints carries its own endpoint's bound. The whole bound of a dialled
handshake is the life's alone: two holders count it from instants of their own, and a read that
woke past both had the machine close the link where the life would have said no one answered. The
machine of a link taken on the endpoint is held to it too (`accepting_inactivity_ms`).

The buffers of a link's socket are no member: upstream states them on the endpoint itself
(`#so_sndbuf=`, `#so_rcvbuf=`, `io/zenoh-link-commons/src/lib.rs` @
`pub const TCP_SO_SND_BUF: &str = "so_sndbuf";`), which is already one listener's or one link's,
and the engine sizes a `tcp/` and a `tls/` socket by them (`stream-socket-buffers`), and a `udp/`
one, which upstream leaves the system's: a datagram past a full buffer is lost. The pico
ABI keeps the two keys on such an endpoint under `link-settings`, where pico's own reading of a
config would leave them out.

## 3a. A node's statement

A node's statement is stated by its zid (`zext_config_set_node_settings`) and read at two places:

- **A link dialled for a node** (the node a lookup found at the endpoint, whose zid the InitAck
  must carry) reads it before its handshake, inside its endpoint's statement
  (`LinkStatements::of_node`): its width and batch the narrower of the two, since a node's are
  judged against the session's alone, a node being reached through any endpoint. Its dial and
  handshake are bound by the node's `handshake_ms` where it states one.
- **A link taken on a listener** holds the statements made for nodes (`NodeAnswers`) and, once
  its InitSyn names a node one is made for, answers it by that statement over its listener's: the
  node's width and batch bound the peer's caps before the InitAck is written, so the InitAck and
  every reader of the negotiated ring and batch read the bounded values, and its lease,
  keep-alive, origin and crossing are read in place of the listener's. A stateless acceptor
  reads it again when the cookie its OpenSyn echoes names the node. The taken link's handshake
  keeps its listener's bound: the node is named after the bound began.

A link dialled to an endpoint for no node reads the endpoint's statement alone: its InitSyn
offered its width and batch before its node was known.

## 4. Paths

A path is a name and the endpoints it bundles (`zext_config_set_path`): an endpoint belongs to
one path at most, a path holds one at least, and its name, at most 32 bytes with no `/`, is
neither empty nor `read`, the session's own read task. A path gives its links:

- **a layer of statements** between the session's and each endpoint's;
- **a name its tasks are named by** (`<path>`, `<path>/lease`, `<path>/dispatch`). No set of
  links is named by a path: a set (`zext_link_set_t`) names a link by its slot, and every link
  the session dials shares slot 0, so a path of dialled endpoints would name links it does not
  bundle; a set of a path's links is a set type of its own, with slots per dialled endpoint;
- **tasks of its own** (`PathTasks`, the `link-tasks` capability), each a row of the session's
  task doors (`zext_session_get_task_count`, `zext_session_get_task_name`, arm, run, cancel):
  - `receive`: a task named as the path reads the path's links and no other reader of the
    session reads them, so a link that floods, or a callback that blocks on one of them, delays
    no link outside the path; the path's groups' beacons and leases are kept by it too. It is an
    owner of the path's faces as a thread of the process's pool is (`engine/path_tasks.rs`):
    the seat brings each link up and hands its face to the path's task, never to the pool, and
    the task takes no face of another owner. It starts and stops with the session's read task,
    or runs on a thread the program makes (the task doors' arm and run). It reads beside the
    session's other reads, so the open refuses it for a session whose `concurrent-reads` policy
    is off, on a host whose threads own no faces, and past 8 paths;
  - `lease_apart`: a task `<path>/lease` sends the keep-alives of the path's links apart from
    whatever reads them, as upstream's transmit task does (`engine/path_tasks.rs`), so a callback
    that blocks a read of the path leaves its peers holding the session. The peers' leases stay
    the read's to judge, as upstream judges them in the receive task: what a peer sent while a
    callback blocked waits in the link until the read reads it, and a lease judged apart from the
    read would end a link whose peer spoke. It reads no link, so it runs on a session of one
    reader and on a host whose threads own no faces; a group's beacons stay its read's;
  - `dispatch_bytes` (`link-dispatch`): what the path's links deliver is copied into a bounded
    lane and the callbacks run on a task `<path>/dispatch`, in order (`engine/path_tasks/dispatch.rs`);
    it asks `receive` too, whose read it holds back and whose conditions the open judges it by,
    and a sample larger than the lane is handed alone once the lane is empty; once the bytes waiting
    reach the bound the path's links are not read until the task caught up, so a slow callback
    holds back its path's peers by flow control and loses nothing sent reliably. The path may
    bound the lane by `dispatch_events` (at most the build's lane slots) and `dispatch_callbacks`
    besides bytes, each in place of the session's delivery-lane limit, and state the answer to a
    full lane, `dispatch_overload`: `block` (the default) waits as above; `reject` refuses the
    sample and `keep-latest` takes the newest queued sample out for it, each loss counted and read
    through the link facts door and the session's counts (`dispatch_dropped`), and the path's read
    never waits for the task.

A listener's own task is a path that bundles the listener alone; a link's own task, a path that
bundles its endpoint alone; a designated group of dialled links, a path that bundles their
endpoints; several groups under one name, a path that bundles the groups' endpoints. Each of the
five asks is one statement of the same model.

## 5. Switches

| switch | default | what it adds | a build without it |
|---|---|---|---|
| `link-settings` | off | every statement and path above but what the rows below add, their judgement at the open | refuses each door by its key (`ZEXT_ERR_UNSUPPORTED`) |
| `link-times` | off | a link's and a group's times in the same statement: `send_ms`, `retry`, the two exchanges' bounds, `first_open_ms`, `group_keep_alive`; implies `link-settings` | refuses a statement that names one (`ZEXT_ERR_UNSUPPORTED`) |
| `link-write-filter` | off | the statement's `write_filter`; implies `link-settings` | refuses a statement that names one (`ZEXT_ERR_UNSUPPORTED`) |
| `link-capacity` | off | the statement's `max_links`; implies `link-settings` and `link-admission`, whose table of links counts them | refuses a statement that names one (`ZEXT_ERR_UNSUPPORTED`) |
| `link-tasks` | off | a path's `receive` task and its `lease_apart` task; implies `link-settings` and `concurrent-reads` (`read-team` in the engine) | refuses a path that asks a task (`ZEXT_ERR_UNSUPPORTED`) |
| `link-dispatch` | off | a path's `dispatch_bytes` and its lane's events, callbacks and overload; implies `link-tasks` | refuses a path that asks it |

Each is off in every preset, so an image built as upstream is costs nothing for them.

## 6. Order

1. The model and its judgement in the session core, with its tests.
2. `handshake_ms` and `crossing`: the link's life and handshake deadlines, the faces' judge of
   a crossing pair, the door's appended members.
3. A node's statement: the dialled link that names its node reads it before its handshake, the
   taken link answers its InitSyn with it.
4. Paths: the door, the layer, the set of links a path names.
5. The path's receive task, then its lease task, then its dispatch task, each with a test that a
   link outside the path is read while the path's task is held in a callback.

No gain is claimed until it is counted: the delay of one link's samples while another floods, one
task against one per path, both ends read.

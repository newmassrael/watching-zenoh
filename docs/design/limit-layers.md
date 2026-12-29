# Two layers for every limit a peer sees

Status: reference, 2026-12-20.

Owner ruling of 2026-12-15: a limit whose value a peer can see is held in two layers.

1. **The build's bound.** The value a build states (`CONFIG_WZ_LIMIT_<ID>`, `WZ_LIMIT_<ID>`) is the
   most the build holds memory for: the static buffers, the arena a session's open lends from.
2. **The session's value.** A session's value is chosen when it opens, under the bound. Where
   nothing states one it is zenoh-pico's value; a configuration, a document (`zext/limits`) or a
   profile (`[profile.limits]` of a profile the build declares) states another up to the bound; a
   value past the bound is refused by name, at the door that states it, before any open. Where the
   protocol carries the value it is carried on the wire and negotiated as the protocol does.

Before this, one constant was both: a build that raised a batch so that a comparison profile could
use it moved the batch every session advertises, so either "the default is zenoh-pico's" or "the
comparison profile has its value" had to give.

## 1. The rule in the declaration

`deploy/wz-config.toml` is the register; `scripts/lib/wz_config.py --check` holds it
(`validate_limit_openings`, `validate_limit_layers`).

- `wire` (declared on every limit) says what a peer sees: `none`, `timing`, `visible`,
  `negotiated`. `none` is a bound of memory alone (what it leaves out past its range is `none`
  too, as the declaration's header defines it). Every other value is a limit a peer sees.
- `[limit.opening]` gives a parameter its second layer: `value`, the number a session opens at,
  under the build's value where that is more. It is allowed on a parameter read from the snapshot
  that sizes no storage (`quota`) or whose bytes the fixed profile lends from a session's arena at
  the open and the heap profile reads at the open (`both`, both bindings `open`). The capacity of
  such a parameter stays what its storage says (`lent_capacity` for a lent one), so its domain stops
  at the build's value where the build lends. A parameter whose upstream key gives a zenoh preset's
  build its default (`upstream.zenoh_build`) opens at that default in such a build: the zenoh-c
  ABI's sessions keep upstream's `transport/link/tx/batch_size`, 65535.
- A limit that sizes no storage (`quota`) and is read from the snapshot is a session's value
  already: its build value is only the default a session starts at, and its bound is the declared
  range. It needs no opening.
- Every other limit a peer sees states `[limit.layers_owed]` with its `reason`. The check refuses
  a limit a peer sees with neither an opening nor this entry, and refuses the entry on a limit that
  does not owe it, so a limit that gains its second layer leaves the register in the same change.

The drop-in `config.h` of the zenoh-pico ABI states, for a value switch whose limit has an
opening, the number a session opens at (`pico_config_values`), and the zenoh-pico a build is
compared with is asked for that number (`pico_reference_values`): the macro means on the wire what
the session advertises.

## 2. The batch size

`PICO_UNICAST_BATCH_BYTES` has an opening of 2048, zenoh-pico's CMake default
(`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(BATCH_UNICAST_SIZE 2048`). A build that states
65535, as the host profiles do after zenoh-pico's `make` (`vendor/zenoh-pico/GNUmakefile` @
`BATCH_UNICAST_SIZE?=65535`), holds each link's buffers for 65535 and still opens its sessions at
2048; a session whose configuration states up to 65535 advertises that, and the two sides take the
smaller. `PICO_MULTICAST_BATCH_BYTES` already had the same opening at 2048, for its own reason: every
member of a group states one batch alike.

The tests that hold it: `the_unicast_batch_opens_at_picos_default_under_the_builds_bound`
(`crates/wz-session-core/src/limits.rs`), the unicast tests of `crates/wz-capi-pico/src/session.rs`
and `crates/wz-capi-pico/src/config_limits.rs`, and on the wire
`crates/wz-capi-pico/tests/it/files/advertised_pico_numbers.rs` and
`crates/wz-capi-pico/tests/it/files/batch_size_per_session.rs`.

## 3. Comparison profiles

A build's comparison with zenoh-pico and the session values a comparison target uses are kept
apart (owner's delegated rulings of 2026-12-15):

- **The like-for-like image is built at the numbers zenoh-pico is built at.** `host-peer-admin` and
  `host-peer-admin-st`, the twins the full-capability library's size is held to zenoh-pico by
  (`pico_windows_package.py` `LIKE_PROFILE`), state no batch past zenoh-pico's CMake default, which
  is the number their sessions open at and the number the zenoh-pico they are compared with is
  built at (`wz_config.pico_reference_values`). The two sides hold the same memory for the same
  work. The selftest of `pico_windows_package.py` refuses a twin whose batch bound is past its
  opening, and a full-capability profile and twin that would ask zenoh-pico for different numbers. The performance
  and memory matrix already measures the zenoh-pico preset's build, whose bounds are the defaults.
- **The full-capability profiles' larger bounds are a capacity they declare.** `host-peer-ext-admin` and its
  single-threaded arm hold 65535 and 8192, the numbers zenoh-pico's `make` gives a host program.
  That is reported as the library's declared capacity, and it is not a figure of any like-for-like
  cell.
- **The session values a comparison target uses are a named profile.** Those profiles name
  `configs/session-profiles/zenoh-pico-make.toml` through `CONFIG_WZ_SESSION_PROFILES_FILE`. Its row
  `zenoh-pico-make` states `PICO_UNICAST_BATCH_BYTES = 65535` and
  `PICO_MULTICAST_BATCH_BYTES = 8192`. A session opened under that name
  (`zext_config_set_profile`, a document's `zext/profile`) advertises 65535 and states 8192 in a
  Join. A session that names no profile opens at 2048. A build whose bound is less refuses the row
  by name when it is built.

`CONFIG_WZ_SESSION_PROFILES_FILE` is a Kconfig string, a path from the repository's root or an
absolute one, of a file or of a directory whose `.toml` files the build reads in the byte order
of their names; a profile two files declare fails the build, naming both. `wz_config.resolved_build`, the one place a configuration becomes a build, hands it to
the session core's build as `WZ_SESSION_PROFILES_FILE`, a path from the crate's directory. A
profile kept outside this tree names its own file the same way. The file states no limit or policy
of the build itself, so the build's conformance statement does not carry it. Two builds that
differ only by the profiles they declare state one statement; recording the declared profiles in
the statement is the residue of this change.

## 4. The census (2026-12-15, 151 limits)

| Layering | Count | What it means |
|---|---|---|
| memory | 124 | `wire = "none"`: a bound of memory a peer sees nothing of |
| two layers | 2 | an opening under the build's bound |
| session value | 20 | sizes nothing, read from the snapshot: the build's value is only the default |
| owed | 7 | a peer sees it and the build's value is still every session's |

### Two layers

| Limit | wire | Opening |
|---|---|---|
| `PICO_UNICAST_BATCH_BYTES` | negotiated | 2048 (zenoh preset: 65535) |
| `PICO_MULTICAST_BATCH_BYTES` | visible | 2048 |

### A session's value already

| Limit | wire | scope | default |
|---|---|---|---|
| `GROUP_READS_PER_MOVE` | timing | session | 16 |
| `WAIT_BEFORE_DROP_US` | timing | session | 1000 (zenoh-pico preset: 100000); a document's `congestion_control/drop/wait_before_drop` stands over it |
| `WAIT_BEFORE_CLOSE_US` | timing | session | 5000000; a document's `congestion_control/block/wait_before_close` stands over it |
| `TX_NO_PROGRESS_WINDOW_US` | timing | session | 5000000 |
| `TX_EXPIRY_CLOSE_AFTER` | timing | session | 0 |
| `LINK_TX_NO_PROGRESS_MS` | timing | session | 0 (never: a program states it) |
| `DATAGRAM_FRAGMENT_BURST` | timing | link | 0 (none: a program states it) |
| `DATAGRAM_FRAGMENT_GAP_US` | timing | link | 0 (none: a program states it) |
| `PICO_TX_QUEUE_SIZE` | timing | session | 8 |
| `SNAPSHOT_PERIOD_MS` | timing | runtime | 1000 |
| `DECLARATION_SYNC_BURST_MESSAGES` | timing | session | 8 |
| `DECLARATION_SYNC_INTERVAL_MS` | timing | session | 10 |
| `DECLARATION_SYNC_RETRY_INTERVAL_MS` | timing | session | 0 |
| `PICO_LEASE_MS` | negotiated | session | 10000 |
| `PICO_SOCKET_TIMEOUT_MS` | timing | session | 100 |
| `PICO_CONNECT_TIMEOUT_MS` | timing | session | 10000 |
| `RECONNECT_INTERVAL_MS` | timing | session | 1000 |
| `RECONNECT_ATTEMPT_TIMEOUT_MS` | timing | session | 0 |
| `MULTICAST_REOPEN_INTERVAL_MS` | timing | session | 1000 |
| `PICO_ACCEPT_TIMEOUT_MS` | timing | link | 1000 |
| `PICO_KEEPALIVES_PER_LEASE` | timing | session | 3 |

### Owed the second layer (`[limit.layers_owed]`)

| Limit | wire | Why its build value is still every session's | Its second layer |
|---|---|---|---|
| `APP_LINK_QUEUE_BYTES` | timing | a bound, and an opening is a parameter's: what a link of a program-supplied transport is lent is also what it queues before it refuses | an opening of a bound, at the preset's floor |
| `SNAPSHOT_HISTOGRAM_BUCKETS` | visible | the counters' buckets are also the count every snapshot record states | an opening at the declared 24 |
| `LINK_CLOSE_LINGER_US` | timing | a constant of the build no session reads apart | a session's value at zenoh-pico's ten seconds |
| `QUIC_SENT_ROWS` | timing | a capacity of the fixed-memory quic/ link only the build decides | a value a connection is told at its open |
| `QUIC_RANGE_ROWS` | timing | as above | as above |
| `QUIC_SEND_RING_BYTES` | timing | as above | as above |
| `QUIC_RECEIVE_RING_BYTES` | visible | as above; it is the flow-control window the connection states | as above |

Each row's reason is the `reason` of its `[limit.layers_owed]` in `deploy/wz-config.toml`, which is
what the check reads; this table is the census as it was taken.

### Memory alone

The 119 limits whose `wire` is `none`, among them `PICO_FRAG_MAX_BYTES` (the largest message a
session rejoins: a peer's larger message is dropped, which the declaration counts as `none`):
`MAX_KEYEXPR_BYTES`, `KEY_ARENA_BYTES`, `OPEN_COMMITTED_ROWS`, `MAX_SUBSCRIPTIONS`, `MATCH_MEMO_SLOTS`, `MATCH_MEMO_FIXED_SLOTS`, `MATCH_MEMO_KEY_BYTES`, `DELIVERY_LANE_EVENTS`, `DELIVERY_LANE_BYTES`, `DELIVERY_LANE_CALLBACKS`, `MAX_QUERYABLES`, `MAX_HISTORY_QUERYABLES`, `MAX_PENDING_QUERIES`, `LINK_NOTED_REQUESTS`, `MAX_DECL_OBSERVERS`, `MAX_LIVELINESS_SUBSCRIPTIONS`, `MAX_LOCAL_TOKENS`, `MAX_PUBLISHERS`, `MAX_QUERIERS`, `MAX_MATCHING_LISTENERS`, `MAX_DECL_WATCHES`, `PLAN_SLOTS`, `MAX_TRANSPORT_EVENTS_LISTENERS`, `MAX_LINK_EVENTS_LISTENERS`, `MAX_DECLARED_KEYEXPRS`, `HELD_SESSIONS`, `ENGINE_ROWS`, `HELD_COMMITTED_SLOTS`, `HELD_SAMPLES`, `HELD_REPLIES`, `HELD_QUERIES`, `HELD_CONFIGS`, `HELD_HELLOS`, `HELD_PAYLOAD_BYTES`, `HELD_ENCODINGS`, `HELD_WRITERS`, `MAX_ENCODING_SCHEMA_BYTES`, `CONFIG_ENTRIES`, `SCOUT_HELLO_LOCATORS`, `SCOUT_RECORD_BYTES`, `CONFIG_DOCUMENT_DEPTH`, `CONFIG_TEXT_BYTES`, `MAX_PENDING_LIVELINESS_GETS`, `MAX_INBOUND_SUB_INTERESTS`, `MAX_PEER_KEYEXPR_ALIASES`, `MAX_SHARED_KEY_IDS`, `STATS_KEY_SERIES`, `MAX_REMOTE_DECLS`, `MAX_PENDING_REPLIES`, `MAX_PENDING_FINALS`, `MAX_REPLY_PAYLOAD_BYTES`, `MAX_ADMIN_REPLY_BYTES`, `MAX_ADMIN_LOCATORS`, `MAX_ADMIN_SESSION_LINKS`, `MAX_MULTICAST_REPLIES`, `MAX_TASKS`, `MAX_TIMERS`, `MAX_TICKERS`, `MAX_GATED_PUBLISHERS`, `MAX_GATED_LINKS`, `GROUP_RECEIVE_BURST`, `ADVANCED_CACHE_BYTES`, `MAX_ADVANCED_PUBLISHERS`, `MAX_ADVANCED_SUBSCRIBERS`, `MAX_SAMPLE_MISS_LISTENERS`, `MAX_ADVANCED_SOURCES`, `ADVANCED_SUBSCRIBER_PENDING_BYTES`, `MAX_LOCATOR_LEN`, `MAX_GROUP_ENDPOINT_LEN`, `MAX_RAWETH_ENDPOINT_LEN`, `MAX_GROUP_MEMBERS`, `MAX_SESSION_GROUPS`, `MAX_MEMBER_KEYEXPRS`, `MAX_GOSSIP_NODES`, `MAX_GOSSIP_LOCATORS`, `MAX_SCOUT_INTERFACES`, `MAX_STATIC_CONNECT`, `LINK_INTERFACES`, `LINK_INTERFACE_NAME_BYTES`, `LINK_COMMON_NAME_BYTES`, `MAX_FACE_LINKS`, `MAX_PEER_NODES`, `MAX_FACES`, `MAX_ACCEPT_PENDING`, `ROUTER_MAX_SUBSCRIBERS`, `ROUTER_MAX_QUERYABLES`, `ROUTER_MAX_TOKENS`, `ROUTER_MAX_INTERESTS`, `RX_POOL_BUFFERS`, `REASSEMBLY_CHAINS`, `SESSION_MAX_PEER_KEYEXPR_ALIASES`, `SESSION_MAX_REMOTE_DECLS`, `SESSION_MAX_INBOUND_SUB_INTERESTS`, `QUERIER_MAX_PENDING_QUERIES`, `QUERY_PARAMETERS_MAX_BYTES`, `QUERY_ATTACHMENT_MAX_BYTES`, `HANDSHAKE_COOKIE_BYTES`, `SUPERVISION_CHECKPOINTS`, `E2E_SUPERVISED_STREAMS`, `SERIALIZE_QUOTA_BYTES`, `EVENT_RING_SLOTS`, `EVENT_RECORD_ARGS`, `LOG_RECORDS_HELD`, `LOG_MESSAGE_BYTES`, `CLOCK_SOURCES`, `E2E_SENDER_SLOTS`, `REPLAY_DEPTH_MAX`, `MESSAGE_CATALOG_ENTRIES`, `CATALOG_REPLAY_DEPTH_MAX`, `INSTANCE_KEY_FIELDS`, `INSTANCES_PER_MESSAGE`, `CLOCK_MAX_FORWARD_STEP_MS`, `DECLARATION_SYNC_FINAL_TIMEOUT_MS`, `DECLARATION_SYNC_RX_NO_PROGRESS_MS`, `DECLARATION_SYNC_TX_NO_PROGRESS_MS`, `HANDED_LEG_BYTES`, `UDP_PORT_SLOTS`, `PICO_FRAG_MAX_BYTES`.

The census reads `wire` as each limit declares it; this change did not re-derive those declarations
from the code.

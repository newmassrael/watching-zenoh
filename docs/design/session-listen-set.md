# One session, several unicast listeners (pico C ABI)

Status: design, 2026-12-19, before any code. Base: origin/main b1847f3be0; every wz line number
below is of that commit. Kind: a release feature (parity with the zenoh and zenoh-c presets, an
extension past the zenoh-pico preset): judged on correctness with its bytes minimized, and every
image that leaves it off stays at 0.

## 1. What is asked, and where the limit is

zenoh 1.10.2 binds every endpoint of `listen/endpoints`: a peer reads the list for its mode
(`zenoh/src/net/runtime/orchestrator.rs` @
`guard.listen().endpoints().peer().unwrap_or(&vec![]).clone(),`, line 251 of the pinned tree) and
`bind_listeners_impl` walks it, one listener an endpoint, each with its own retry and its own
`exit_on_failure` (`zenoh/src/net/runtime/orchestrator.rs` @
`async fn bind_listeners_impl(&self, listeners: &[EndPoint]) -> ZResult<()> {`, lines 553 to 575).
A listener it could not add fails the open only when that endpoint's retry says so
(`zenoh/src/net/runtime/orchestrator.rs` @ `// try to add listener and exit immediately without retry`,
lines 559 to 564), and one not required is added behind the open
(`zenoh/src/net/runtime/orchestrator.rs` @ `self.spawn_add_listener(endpoint, retry_config).await`,
line 570). Each endpoint becomes a unicast or a multicast listener by its locator
(`io/zenoh-transport/src/manager.rs` @ `self.add_listener_multicast(endpoint).await`, line 736).

zenoh-pico refuses a second listen locator at the open (`vendor/zenoh-pico/src/net/session.c` @
`_Z_ERROR("Multiple listen locators are not supported in zenoh-pico");`, lines 404 to 407 of the
submodule), and its public API cannot state one: `zp_config_insert` pushes `Z_CONFIG_CONNECT_KEY`
alone and replaces every other key (`vendor/zenoh-pico/src/protocol/config.c` @
`if (key == Z_CONFIG_CONNECT_KEY) {`, line 36).

The limit is NOT in the core. Where wz holds listeners today:

| Layer | Where | How many |
|---|---|---|
| cooperative engine, config | `crates/wz-capi-coop/src/engine.rs:865-872` (`CoopConfig::listen`) | a list, at most `MAX_ADMIN_LOCATORS` |
| cooperative engine, plan | `crates/wz-capi-coop/src/arena.rs:2700-2704` (held against `MAX_ADMIN_LOCATORS`), `:3584-3592` (`lay_port_rows`, one row a port), `:4511-4518` (`PlanShape::listens`, `udp_listens`) | the count the config states |
| cooperative runtime, ports | `crates/wz-runtime-coop/src/faces.rs:3049-3059` (`PortRow`: free, held, retried apart), `:3080-3089` (`ListenRows`, bounded by `ENDPOINT_TEXT_ROWS`, `:2478-2480`), `:4177-4190` (`listen` by row), `:4440-4462` (`listens`, `listening`) | one row a port, lent at the open |
| endpoint texts | `crates/wz-capi-coop/src/open_source.rs:150-176` (admitted against `(dials, listens)` rows), `:226-236` (`read_listens`) | the list |
| Hello and admin locators | `crates/wz-capi-coop/src/scout_answer.rs:252-262`, `crates/wz-capi-coop/src/advertised.rs:27-48` | every port that listens |
| zid by address-ports | `crates/wz-capi-coop/src/engine.rs:3037-3041` (`derived_zid`: the first listener that binds an address of the node's) | the list |
| zenoh-c ABI | `crates/wz-capi-c/src/session.rs:226-241` (`stated_endpoints`: `listen: all(LISTEN_KEY)`); `crates/wz-capi-c/tests/it/files/listen_set.rs` | the list, today |
| **pico C ABI** | every site of section 1.1 | **one** |

So the zenoh-c library already opens several listeners on the same engine; the pico C ABI narrows
the list to one on the way in. The change is the pico ABI's reading of its config, not the engine.

### 1.1 Every site of the pico ABI that holds one listener

| Site | What it assumes |
|---|---|
| `crates/wz-capi-core/include/zext/config.h:117-119`, `:122-124`, `:167-171` | the document's `listen/endpoints` names one; more than one is refused, except groups beside one unicast locator under `session-groups` |
| `crates/wz-capi-pico/src/config.rs:978-993` (`ConfigState::insert`), `:995-1016` (`insert_each`) | only `Z_CONFIG_CONNECT_KEY` holds several values; a key written twice by a document is refused |
| `crates/wz-capi-pico/src/config_members.rs:470-494` (`listen_kept`), `:496-536` (`written`) | the listen key keeps one locator: the unicast one, else the first group; two unicast locators refuse the document (`:489`, `:531-533`) |
| `crates/wz-capi-pico/src/session.rs:1898-1910` (`OpenConfig::listen: Option<&str>`, `listens: usize`), `:2346-2369` (`open_config`: `values(LISTEN).first()`) | one listen locator, the others only counted |
| `crates/wz-capi-pico/src/session.rs:1832-1837`, `:1599-1600`, `:1644` | `listens > 1` refuses the open, `OpenRefused::Listens`, `Z_ERR_CONFIG_LOCATOR_INVALID` |
| `crates/wz-capi-pico/src/session.rs:2270-2318` (`judged_endpoints`) | one listen locator judged; `listening` is that one's verdict |
| `crates/wz-capi-pico/src/session.rs:218-246` (`opened_group`), `:1818`, `:1827`, `:2239-2245` (`listened_endpoint`) | the one listen locator is the group or the port |
| `crates/wz-capi-pico/src/session.rs:5468`, `:5485-5490`, `:5518` (`Counted::of(listen...)`), `:3665-3685` (`unicast_endpoints`: `listen.as_slice()`) | the engine is handed a list of at most one |
| `crates/wz-capi-pico/src/admin_space.rs:107-126` (`TransportEnd::of(group, listen)`) | pico's one transport is opened on the listen locator |
| `crates/wz-capi-pico/src/tls_config.rs:567-576` (`dial_rows`), `crates/wz-capi-pico/src/link_settings.rs:722-725`, `:760`, `crates/wz-capi-pico/src/device_requires.rs:122`, `:202`, `crates/wz-capi-pico/src/app_transport.rs:624` | each reader of the open reads `open.listen` as one |
| `crates/wz-capi-pico/src/config_plan/record.rs:100-112` | the recorded plan's `listens` (already a count) |
| `crates/wz-capi-pico/src/result.rs:194-200` | the code's text names pico's refusal |


Nothing in the cooperative engine's accept path assumes one port: a link taken off a port names its
row (`EndpointAt::Listen(row)`, `crates/wz-capi-coop/src/engine.rs:1298`), and a port refused is
retried apart by its row (`:1388-1400`, `faces.rs:3054-3058`). What is one today is the budget of
handshakes admitted at once (`accept_pending`): the session's, read whole
(`crates/wz-capi-coop/src/engine/faces_added.rs:505-521`, `handshakes_full`), and the hold of the
ports it drives, one flag for every port (`crates/wz-runtime-coop/src/faces.rs:4476-4485`,
`hold_ports`; `crates/wz-runtime-coop/src/faces/ports.rs`, `Ports::held`). zenoh's is the
manager's too: one counter every listener's accept reads
(`io/zenoh-transport/src/unicast/manager.rs` @
`if incoming_counter.load(SeqCst) >= self.config.unicast.accept_pending {`, line 940 of the pinned
tree).

## 2. The target structure

### 2.1 Switches

- A capability `listen-set` (Kconfig `WZ_CAP_LISTEN_SET`, bool, default off,
  `implies = ["peer", "config-document"]`, `abis = ["core", "pico"]`, `upstream_off = ["zenoh-pico"]`;
  no `upstream_on`, as zenoh's and zenoh-c's sessions bind every endpoint with no switch). It is input-gated in the sense of
  `docs/design/behaviour-capabilities-as-policies.md` section 2.3: it acts only on a document that
  states a second listen address, which zenoh-pico refuses, so a program written for zenoh-pico
  sees nothing new and no policy is needed. It implies `config-document` because the document is
  its one door (section 2.2). The engine crates carry a feature of the same name for the budget of
  section 2.4 (`wz-runtime-coop`, `wz-capi-coop`, and `wz-session-core`, which holds the entries'
  shares, `listen_shares::ListenShares`, a fact of the endpoints' rows the transport owns); the
  zenoh-c ABI does not turn it on, and keeps the one budget zenoh's manager has.
- No declared limit: `caps::MAX_LISTENS`, the most local addresses a session listens on, counted
  over every entry of section 2.2 (an entry of three addresses takes three), is derived: with
  `listen-set` it is `MAX_ADMIN_LOCATORS`, as every address is a port row of the engine's table
  (`ENDPOINT_TEXT_ROWS`) and a locator the admin space reports; without it, 1, the refusal of
  section 1. A declared limit, a session's or a capacity, is a row and a name in tables every
  build links (`SESSION_LIMITS`, `CAPACITY_LIMITS`), which a build without `listen-set` would
  carry for nothing (measured on the release image with the capability off: +32 B); no key of
  zenoh's bounds the list either, so no config states fewer for a session.

The engine's table is the existing one: the arena lends one port row and one endpoint-text row for
each address the config states (`lay_port_rows`), so a session pays for the addresses it states and
not for the bound. Nothing takes the heap at run time.

### 2.2 The unit: a listener entry, an address set and its accept budget

A listener entry is a set of 1 to N local addresses of one scheme and the budget of handshakes its
addresses admit at once. Every address of an entry is a socket and a port row of its own: links
taken on it are faces of their own, named by its row; what the entry's addresses share is the
budget (section 2.4) and, for `udp/`, the session's book of datagram peers (section 2.3).

zenoh's form is an entry of one address for each locator of `listen/endpoints`: a document
that states nothing more opens what zenoh opens, and its entries share the session's budget as
zenoh's listeners share the manager's. Gathering several addresses under one entry, and giving an
entry a budget of its own, is wz's, stated in the document's `zext` member:

```json5
{
  listen: { endpoints: ["udp/10.0.0.1:7447", "tcp/10.0.0.1:7447"] },
  zext: {
    "listen-entries": [
      { endpoint: "udp/10.0.0.1:7447",
        binds: ["udp/10.0.1.1:7447", "udp/10.0.2.1:7447"],
        "accept-pending": 4 },
    ],
  },
}
```

- `listen-entries`: a list of objects, at most one for each unicast locator of
  `listen/endpoints`; a locator no object names is an entry of itself alone.
- `endpoint` (required): a unicast locator of the session's `listen/endpoints`, as written there.
  It is the entry's first address.
- `binds` (optional): the entry's further addresses, each a unicast locator of the same scheme as
  `endpoint`, bound after it in the list's order.
- `accept-pending` (optional): how many links taken on the entry's addresses may be in their
  handshake at once, 1 to `MAX_ACCEPT_PENDING`. An entry that states none takes from the session's
  `transport/unicast/accept_pending`, shared with every other entry that states none.
- Each address keeps what wz states per endpoint text: its link name
  (`zext_config_link_name(config, "listen", endpoint, id)`), its retry pace
  (`#retry_period_init_ms`, `#retry_period_max_ms` under `link-settings`, read by
  `port_pace(row)`, `crates/wz-runtime-coop/src/transport/state.rs:880-886`) and its socket buffers
  (`#so_sndbuf`, `#so_rcvbuf`, `crates/wz-session-core/src/locator_grammar.rs:585-600`). No new
  member is needed for them.

The listen rows are written in order: each unicast locator of `listen/endpoints`, then the binds
of its entry. They are values of `Z_CONFIG_LISTEN_KEY`, so `zp_config_insert(cfg,
Z_CONFIG_LISTEN_KEY, x)` keeps zenoh-pico's meaning in every build: it replaces every listen value,
and the entries and budgets with them (a program written for the preset that inserts twice keeps
one listener). `zp_config_get` answers one listen value, as it answers one connect locator. The
config keeps each row's entry and budget beside the values, in the rows' order.

Refused at the document door with `Z_ERR_CONFIG_INVALID_VALUE`, the value the door answers every
listen list it refuses today (`config_members.rs:489`, `:531-533`), the config left as it was:

| Input | Build |
|---|---|
| more listen addresses, `listen/endpoints`' unicast locators and every `binds` entry together, than `MAX_LISTENS` | with `listen-set` |
| a bind of another scheme than its entry's `endpoint` | with `listen-set` |
| one address twice (compared by its text up to `#`), among the endpoints and the binds | with `listen-set` |
| an `endpoint` that is no unicast locator of `listen/endpoints`, or two objects naming the same one | with `listen-set` |
| an `accept-pending` of 0 or past `MAX_ACCEPT_PENDING`, a member the object does not know, a bind that is a group | with `listen-set` |
| `zext/listen-entries` at all | without `listen-set`, as any name the reader does not hold |
| two unicast locators in `listen/endpoints` | without `listen-set`, as today |

At the open, a config whose listen values outnumber the build's `MAX_LISTENS` is refused with `OpenRefused::Listens`, `Z_ERR_CONFIG_LOCATOR_INVALID`, as
today.

Q3, a C door for an image without `config-document`: none until a program asks for one; the
document is the one form that states an entry whole, and a key-by-key door would be a second
reading of it.

### 2.3 Groups, and UDP beside TCP

A listen list mixes three kinds; the reading sorts them once (`listen_kept` becomes that sort):

- unicast stream ports (`tcp/`, `tls/`, `ws/`, `quic/`, `unixsock-stream/`, serial): port rows;
- unicast datagram ports (`udp/` without an interface key, `dtls/`), under `udp-listen`: port rows,
  a socket each, that also take a cell of the links' table. Their datagram peers are rows of the
  session's one book (`crates/wz-runtime-coop/src/udp_link.rs`, `PortRows`, `UDP_PORT_SLOTS`), keyed
  by the port and the peer: an entry's sockets share it, as every port of the session does today,
  and a link is the socket's it was taken on;
- groups (`udp/...#iface=`, `reth/`): group joins, never port rows, and never an entry or a bind.

The groups keep their rules: with no unicast locator the key's group is the first and the
session's transport is that group; beside unicast locators each group is a row of its own under
`session-groups`, refused without it as today. `MAX_LISTENS` counts port rows; groups are
`MAX_SESSION_GROUPS`'.

### 2.4 The accept budget

- An entry that states no `accept-pending` takes from the session's pool, `accept_pending`, which
  every such entry shares: with no entry stated, the pool counts every taken link in its handshake
  and holds every port once it is full, exactly today's rule and zenoh's
  (`io/zenoh-transport/src/unicast/manager.rs` @
  `if incoming_counter.load(SeqCst) >= self.config.unicast.accept_pending {`).
- An entry that states one has a pool of its own, which the links taken on its addresses count
  against and no other: a handshake on another entry neither holds its ports nor frees room in
  them. Its links do not count against the session's pool.
- A taken face keeps the row of the port it was taken on (`Face::taken_on`, in a build with
  `listen-set`), so a pool's count is a walk of the faces in their handshake, made only when some
  entry states a pool; with none the session's count is the census it is today
  (`lives.handshakes()`).
- The hold is per port: a port is held while its pool is full (and every port of a client, as
  today); under `accept-pending-close` no port is held and a link taken on a port whose pool is full
  is closed unread, as today for the session's one pool.

### 2.5 The open: each address judged, accepted, closed and reported on its own

- `OpenConfig` reads the listen values in the rows' order; every reader of section 1.1 walks them.
  The engine binds them in that order, as `bind_listeners_impl` does.
- Q4: `judged_endpoints` applies the session's one `exit_on_failure` and timeout
  (`Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY`, `Z_CONFIG_LISTEN_TIMEOUT_KEY`) to each address on its own,
  as zenoh applies its retry config to each endpoint
  (`zenoh/src/net/runtime/orchestrator.rs` @
  `zenoh_config::get_retry_config(guard, Some(endpoint), true)`): one refused under
  `exit_on_failure` refuses the open with its code; otherwise it is passed over and the others go
  on. The session listens when at least one address is admitted. The engine is handed the
  addresses kept, in the list's order, and each one's share renamed to its row among them
  (`ListenShares::kept`): an entry whose first address was passed over is named by its next.
- The listen list is the listen key's own values (`KeyValues::own`): a value of another key of its
  bucket, which zenoh-pico's open reads as a second listen locator, is no address of it.
- A link that closes frees its face and no other; a port the network refuses after the open is
  retried apart at its row's pace under `listen-in-background`, without touching the other rows.

### 2.6 Admin space, Hello, zid (Q5)

zenoh lists every locator it listens on in its admin space
(`zenoh/src/net/runtime/adminspace.rs` @ `.get_locators_noloopback()`, line 642 of the pinned
tree), and wz's admin locators and Hello already list every port that listens
(`crates/wz-capi-coop/src/advertised.rs:27-48`, `crates/wz-capi-coop/src/scout_answer.rs:252-262`):
every address of every entry is listed with no change. The pico admin space's transport end
(`TransportEnd::Listen`, `crates/wz-capi-pico/src/admin_space.rs:107-126`) is zenoh-pico's one
transport, `transports/0`, which has no list: it names the first listen row. A zid derived by
`address-ports` is headed by the first listener that binds an address of the node's
(`derived_zid`), as today.

### 2.7 zext header

`config.h:117-124` and `:167-171` change in the reading's commit: `listen/endpoints` names up to
MAX_LISTENS unicast locators and `zext/listen-entries` gathers them, in a build with the
listen-set capability, with the ABI revision that brings it.

## 3. Bytes

Off images (nostd = pico-client-coop-nostd, pdef = pico-default, api = pico-api-coop-nostd): 0 by
construction. All three are client builds (`configs/zenoh-pico_defconfig`:
`CONFIG_WZ_ROLE_CLIENT=y`) and `listen-set` implies `peer` and `config-document`; every new body
of the pico ABI and the engine is behind `#[cfg(feature = "listen-set")]`, and the build without it
keeps today's bodies (`values(LISTEN).first()`, the `listens > 1` refusal, the one hold flag).

On images (the release library, `MAX_ADMIN_LOCATORS = 4`), expected, measured by the coordinator:

| Part | Flash | RAM |
|---|---|---|
| document reader: `listen-entries`, the sort of section 2.3 | about 1 to 1.5 KB | 0 |
| open reading over a list | about 600 to 1,200 B | 0 |
| engine: pools, per-port hold | about 400 to 700 B | a row's entry and budget, 4 B a row |

RAM per address a session states, in its region (64-bit host): an endpoint text row (about 272 B),
a port row (about 64 to 96 B), a read-wait row (16 to 32 B), and for `udp/` its cell and peer rows
(100 to 200 B more): about 350 to 400 B a TCP address and 450 to 600 B a UDP one, nothing for an
address not stated.

## 4. Tests

Unit, wz-capi-pico (document and open reading):

1. A document listing two `tcp/` endpoints writes both as listen values in order with
   `listen-set`; without it the same document is refused with `Z_ERR_CONFIG_INVALID_VALUE`.
2. Addresses past `MAX_LISTENS`, endpoints and binds together, are refused at the door and the
   config kept; exactly `MAX_LISTENS` are taken.
3. `zp_config_insert` of the listen key after a document keeps the one value and drops the
   entries.
4. `listen-entries`: binds are written after their endpoint; each row's entry and budget are kept.
5. Refused, each with `Z_ERR_CONFIG_INVALID_VALUE` and the config as it was: a bind of another
   scheme, one address twice, an endpoint not in the list, an `accept-pending` of 0.
6. `read_open`: two listen values open with `listen-set`; a session limit of 1 refuses them with
   `Listens`; `judged_endpoints` passes over a refused address under `exit_on_failure = false` and
   refuses the open under `true`.

Unit, wz-capi-coop (budget and hold):

7. Two entries that state no budget share the session's: with `accept_pending = 1` a handshake on
   the first holds the second's port.
8. Two entries with a budget of 1 each: a handshake on the first holds the first's ports and
   leaves the second's asked.
9. One entry of two addresses with a budget of 1: a handshake taken on its first address holds
   its second.
10. Under `accept-pending-close`, a link taken on a port whose pool is full is closed unread and
    the other pool's port takes its link.

Sessions (the in-process world and a loopback twin):

11. A session listening on two `tcp/` addresses; a peer dials each; puts cross both ways and the
    session lists two peers. One peer closes; the other keeps exchanging.
12. A `tcp/` and a `udp/` address (`udp-listen`), a peer on each, as 11; and an entry of two
    `udp/` addresses with a peer on each.
13. The admin locators and the Hello name every address (`wz-capi-coop`, their one reading,
    `crate::advertised`).

Where they are: 1 to 5 in `crates/wz-capi-pico/src/config_policy/tests/listen_entries.rs` and
`config_members.rs`; 6 in `session.rs` (`listen_set_open_tests`), with the readers'
(`tls_config.rs`, `link_settings.rs`, `device_requires.rs`, `app_transport.rs`); 7 to 10 and
13 in `crates/wz-capi-coop/src/tests/listen_entries.rs`; 11 and 12 in
`crates/wz-capi-pico/tests/it/files/listen_set_peers.rs`, 11 in the simulated world and 12 over
the host's sockets.

The zenoh-c ABI keeps `crates/wz-capi-c/tests/it/files/listen_set.rs` as its own proof.

## 5. Profiles

- The core's default, the zenoh-pico preset and the three off images: off, one listen address.
- The release library (`configs/profiles/host-peer-ext-admin.conf` and its twins): on, with
  four addresses (`MAX_ADMIN_LOCATORS`), a release-required feature; its bytes are a row of
  `deploy/ship_capabilities.toml` in the commit that turns it on.

## 6. Steps

1. The `listen-set` row, the generated files, the features and `caps::MAX_LISTENS`;
   nothing reads them.
2. The engine's pools and per-port hold (section 2.4), tests 7 to 10.
3. The config store and the document reader (sections 2.2, 2.3), tests 1 to 5.
4. The open's reading over a list (section 2.5), the header text, tests 6 and 11 to 13.
5. The release profiles and the `ship_capabilities.toml` row.

## 7. Decisions taken

- Q1: a limit of its own, `MAX_LISTENS`, asserted at most `MAX_ADMIN_LOCATORS`; the build-size
  verdict (a release image with the capability off must not grow) made it `MAX_ADMIN_LOCATORS`
  itself under `listen-set`, derived and not declared (section 2.1).
- Q2: the release library turns it on, four addresses, a release-required feature.
- Q3: no C door without `config-document` (section 2.2).
- Q4: one `exit_on_failure` and timeout, applied to each address on its own (section 2.5).
- Q5: every address listed where zenoh lists its locators; pico's one transport end names the
  first (section 2.6).
- Q6: the unit is the entry, an address set and its budget (section 2.2); several UDP addresses
  under one entry share its budget and the session's peer book.

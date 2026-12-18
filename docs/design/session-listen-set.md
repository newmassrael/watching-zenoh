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
row (`EndpointAt::Listen(row)`, `crates/wz-capi-coop/src/engine.rs:1298`), a port refused is retried
apart by its row (`:1388-1400`, `faces.rs:3054-3058`), and the handshakes admitted at once
(`accept_pending`) are the session's, shared by its ports (`arena.rs:890-892`), as zenoh's
`transport/unicast/accept_pending` is the manager's and not a listener's.

## 2. The target structure

### 2.1 Switches

- A capability `listen-set` (Kconfig `WZ_CAP_LISTEN_SET`, bool, default off, `implies = ["peer"]`,
  `abis = ["pico"]`, `upstream_off = ["zenoh-pico"]`, `upstream_on = ["zenoh", "zenoh-c"]`). It is
  input-gated in the sense of `docs/design/behaviour-capabilities-as-policies.md` section 2.3: it
  acts only on a config that states a second listen locator, which zenoh-pico refuses, so a program
  written for zenoh-pico sees nothing new and no policy is needed. The zenoh-c ABI and the core
  are not gated by it: they hold the list today.
- A limit `MAX_LISTENS` (Kconfig `WZ_LIMIT_MAX_LISTENS`, `kind = "bound"`, `scope = "session"`,
  `binding_fixed = "build"`, default 1), the listen twin of `MAX_STATIC_CONNECT`, as
  `MAX_SESSION_GROUPS` is the bound of `session-groups`. Its `[limit.pico]` is `bound = 1`
  (the refusal of section 1); its `[limit.upstream]` is `zenoh = "none"`. A build asserts
  `MAX_LISTENS <= MAX_ADMIN_LOCATORS` (every listener is a row of the engine's table and a locator
  of the admin space), and without `listen-set` the value is 1 whatever is stated (the build
  refuses another value by name, as a limit of a capability that is off). A session states less
  through `zext/limits` or a named profile.

The engine's table is the existing one: the arena lends one port row and one endpoint-text row for
each endpoint the config states (`lay_port_rows`), so a session pays for the listeners it states
and not for the bound; `ENDPOINT_TEXT_ROWS` and `MAX_ADMIN_LOCATORS` do not change. Nothing takes
the heap: under `table-memory-at-open` the rows are in the session's region, under `on-use` they
are counted rows taken at the first port, as today.

### 2.2 The config: `Z_CONFIG_LISTEN_KEY` with several values

- `zp_config_insert(cfg, Z_CONFIG_LISTEN_KEY, x)` keeps zenoh-pico's meaning in every build: it
  replaces every listen value the config held with `x`. A program written for the preset that
  inserts twice keeps one listener (the rule `docs/design/pico-session-groups.md` section 1.1
  states for groups).
- The document door is the door of several: `zext_config_apply_document(cfg, "{ listen: {
  endpoints: [a, b] } }")`, the text a zenoh-c program hands
  `zc_config_insert_json5(cfg, "listen/endpoints", "[a, b]")` (zenoh-c's insert of the key also
  replaces the whole list). In a build with `listen-set`, `ConfigState::insert_each` keeps each
  unicast locator of the list as a value of `Z_CONFIG_LISTEN_KEY` in the list's order (the
  `ConfigEntries::push` path `Z_CONFIG_CONNECT_KEY` takes), after dropping the values the key held.
- `zext_config_link_name(cfg, "listen", endpoint, id)` (pico-session-groups section 1.1) already
  names "one entry of the listen list": with several entries it names the one whose text is
  `endpoint`, unchanged.
- `zp_config_get(cfg, Z_CONFIG_LISTEN_KEY)` answers the first value, as it answers the first
  connect locator.

Refused, each with the config left as it was:

| Input | Build | Answer |
|---|---|---|
| a document listen list of more than `MAX_LISTENS` unicast locators | with `listen-set` | `Z_ERR_CONFIG_INVALID_VALUE` at the door (`config_members.rs` `written`) |
| a document listen list of two unicast locators | without `listen-set` | `Z_ERR_CONFIG_INVALID_VALUE`, as today (`config_members.rs:489`, `:531-533`) |
| a config whose listen values outnumber the session's `MAX_LISTENS` at the open (a limit stated below the build's, a bucket mate as in `session.rs:2910-2928`) | both | `OpenRefused::Listens`, `Z_ERR_CONFIG_LOCATOR_INVALID`, as today |
| a listen locator the build's reader refuses (scheme, port, length) | both | as today, judged per locator (section 2.4) |

### 2.3 Groups, and UDP beside TCP

A listen list mixes three kinds; the reading sorts them once (`listen_kept` becomes that sort):

- unicast stream ports (`tcp/`, `tls/`, `ws/`, `quic/`, `unixsock-stream/`, serial): port rows;
- unicast datagram ports (`udp/` without an interface key, `dtls/`), under `udp-listen`: port rows
  that also take a cell of the links' table and the port's peer rows (`arena.rs` `udp_ports`), the
  datagram slots (`UDP_PORT_SLOTS`) shared by every port as today; a `udp/` port and a `tcp/` port
  of the same number are two rows and two sockets;
- groups (`udp/...#iface=`, `reth/`): group joins, never port rows.

The groups keep the rules they have: with no unicast locator, the key's group is the first group
(slot 0) and the session's transport is that group, as zenoh-pico's; with unicast locators, every
group is a row beside them, which needs `session-groups` (its `multicast-beside-unicast`), and a
build without it refuses a group beside a unicast listener as it does today. `MAX_LISTENS` counts
the port rows only; the groups are counted by `MAX_SESSION_GROUPS`.

### 2.4 The open: each listener accepted, closed and reported on its own

- `OpenConfig::listen` becomes the key's values (`KeyValues`, as `connect` is), `listens` their
  count; every reader of section 1.1 walks them. The order is the list's: the engine binds them
  in that order, as `bind_listeners_impl` does.
- `judged_endpoints` judges each listen locator with the session's listen persistence
  (`Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY`, `Z_CONFIG_LISTEN_TIMEOUT_KEY`): one refused under
  `exit_on_failure` refuses the open with its code; otherwise it is passed over and the others
  go on, as zenoh skips an endpoint whose `exit_on_failure` is false. The session listens when at
  least one is admitted; the dial role is a peer's then (`dialled_endpoints`).
- Each port is its row of the engine's table: a link taken off it is a face of its own and names
  its row; a link that closes frees its face and no other; a port the network refuses after the
  open is retried apart at its row's pace under `listen-in-background`, or let go as zenoh-pico's
  accept task ends, without touching the other rows. The connectivity and link-event doors already
  report a link with its endpoint, so a listener's links are told apart by the endpoint the link
  was taken on.
- The admin space's transport end (`TransportEnd::Listen`) names the first listen row; the
  locators it lists are every port that listens (`listening`). The Hello names every port, as
  today. A zid derived by `address-ports` is headed by the first listener that binds an address
  of the node's, as `derived_zid` does already.

### 2.5 zext header

`config.h:117-124` and `:167-171` change in the same commit as the reading: listen/endpoints
names at most MAX_LISTENS unicast locators in a build with the listen-set capability, one without
it, with the revision of the ABI that brings it (`@abi-revision`). No new door.

## 3. Bytes

Off images (nostd = pico-client-coop-nostd, pdef = pico-default, api = pico-api-coop-nostd): 0 by
construction. All three are client builds (`configs/zenoh-pico_defconfig`: `CONFIG_WZ_ROLE_CLIENT=y`)
and `listen-set` implies `peer`; the pico ABI's new reading is behind
`#[cfg(feature = "listen-set")]` at every use, and the build without it keeps today's bodies
(`values(LISTEN).first()`, the `listens > 1` refusal), so even a peer build that leaves it off is
unchanged.

On images (a peer build with the capability, `MAX_LISTENS = 4`), expected, to be measured at the
code step:

| Part | Flash | RAM |
|---|---|---|
| config store: the listen key pushed by the document door | about 100 B | 0 |
| document reader: the sort of section 2.3 in place of `listen_kept` | about 200 B | 0 |
| open reading over a list (`judged_endpoints`, TLS, link settings, device requirement, app transport, admin end) | about 600 to 1,200 B | 0 |
| engine | 0 (the list is compiled in wherever `listen` is) | per listener, lent at the open |

RAM, per listener a session states, in its region (64-bit host; a 32-bit MCU about two thirds):

| Row | Bytes |
|---|---|
| endpoint text row (`MAX_LOCATOR_LEN` 270 and its length) | about 272 |
| port row (`PortRow<Listener>`: listener, endpoint row, wait, state, retry pace) | about 64 to 96 |
| read-wait row (`MAX_FACES + MAX_ADMIN_LOCATORS + groups`) | about 16 to 32 |
| a `udp/` port: its cell of the links' table and its peer rows | about 100 to 200 more |

So about 350 to 400 B a TCP listener and 450 to 600 B a UDP one, nothing for a listener not
stated, and nothing static: the bound sizes no reservation. The faces the listeners take are the
session's `MAX_FACES`, unchanged. The exact numbers are the plan's own rows (port rows, endpoint
texts, read waits) read by the arena's explain at the code step.

## 4. Tests

Unit (wz-capi-pico, each with the line whose change turns it red named in its doc comment):

1. A document listing two `tcp/` endpoints writes both as listen values in order, in a build with
   `listen-set`; the same document is refused with `Z_ERR_CONFIG_INVALID_VALUE` without it.
2. A list of `MAX_LISTENS + 1` unicast locators is refused at the door, the config kept; one of
   `MAX_LISTENS` is taken.
3. `zp_config_insert` of the listen key twice keeps the second alone, in both builds.
4. A list of two unicast locators and two groups: both locators are listen values, both groups
   rows (with `session-groups`); without it the groups beside a unicast locator are refused.
5. `read_open` admits `MAX_LISTENS` and answers `Listens` past it; a session whose stated limit is
   1 refuses two; the bucket-mate case of `session.rs:2910-2928` keeps its answer without the
   capability.
6. `judged_endpoints`: one listen locator refused and the other admitted opens under
   `exit_on_failure = false` and refuses under `true`, with the refused one's code.

Sessions (the in-process world of `crates/wz-capi-pico/src/sim_world.rs` and a loopback twin):

7. A session listening on two `tcp/` ports; a peer dials each. Each peer's put reaches the
   session's subscriber, the session's put reaches both, and the session lists two peers. The
   CONTROL is the same session with one port and one peer.
8. One of the two peers closes its session; the other's puts and the session's still cross both
   ways, and the session lists one peer. Then the first redials the same port and is taken again.
9. A `tcp/` port and a `udp/` port (`udp-listen`), a peer on each: as test 7.
10. Two ports of which the first is already bound by another socket, `exit_on_failure = false`:
    the session opens on the second, a peer dials it and exchanges; under `listen-in-background`
    the first is listened on again once freed and takes a dial.
11. The Hello and the admin space name both ports; a zid by `address-ports` is headed by the first.
12. Refused: `MAX_LISTENS + 1` endpoints at the open (a limit stated below the build's); a build
    without `listen-set` refuses two at the door, as zenoh-pico refuses them at its open.

The zenoh-c ABI keeps `crates/wz-capi-c/tests/it/files/listen_set.rs` as its own proof.

## 5. Profiles

- The core's default, the zenoh-pico preset and the three off images: off, `MAX_LISTENS = 1`.
- The release library (`configs/profiles/host-peer-ext-admin.conf`): on, with
  `MAX_LISTENS = MAX_ADMIN_LOCATORS` (4), as the release carries every input-gated capability; its
  value is a row of `deploy/ship_capabilities.toml` in the commit that turns it on. A session with
  no profile behaves as zenoh-pico's for every config zenoh-pico opens.
- A package's comparison profile states nothing more: a session that states several listeners in
  its document opens them; a named profile that wants fewer states a lower `MAX_LISTENS` row.

## 6. Steps

1. `listen-set` and `MAX_LISTENS` rows in `deploy/wz-config.toml`, the generated Kconfig, caps and
   defconfigs, the feature in `crates/wz-capi-pico` and the build assertion; nothing reads them.
2. The config store and the document reader (sections 2.2, 2.3), tests 1 to 4.
3. The open's reading over a list and the hand-over to the engine (section 2.4), tests 5 to 12,
   the header text of section 2.5.
4. The release profile, its `ship_capabilities.toml` row, the size verdict of the off images (0)
   and of the release DLL.

## 7. Open questions

- Q1. A limit of its own (`MAX_LISTENS`) or the engine's `MAX_ADMIN_LOCATORS` read as the listen
  bound. This note takes a limit of its own, with `MAX_SESSION_GROUPS` beside `session-groups` as
  the precedent and the default of 1 as the preset's; the engine keeps `MAX_ADMIN_LOCATORS`.
- Q2. Whether the release library turns `listen-set` on in step 4 or only a package build does.
  This note says the release, as an input-gated capability.
- Q3. A C door to state several listeners in a build without `config-document` (an MCU image that
  configures by keys alone). None in this note: `zp_config_insert` keeps replacing, and a door
  would be a second way to say what the document says.
- Q4. Per-endpoint `exit_on_failure` and timeout (zenoh reads them per endpoint,
  `zenoh/src/net/runtime/orchestrator.rs` @
  `zenoh_config::get_retry_config(guard, Some(endpoint), true)`); this note applies the session's one pair to each listener, as
  zenoh-pico's keys are the session's.
- Q5. Whether the admin space's transport end should list every port rather than the first.

# Behaviour capabilities as policies: carried by the build, turned on by the session

Status: design, 2026-12-03. Branch `behaviour-policy-1203`, based on int-dll-1202 25b04a93f7.
Line numbers below are of that commit.

## 1. What is asked

The owner ruled on 2026-12-03 for the Windows C library: the release DLL is built with every
capability, its behaviour is upstream's by default, and a behaviour that is wz's own acts only
when the session's document or policy turns it on. A target whose size matters (an MCU image)
keeps choosing by the build, as today.

Today a capability that changes behaviour changes it as soon as it is compiled: the release
library (`configs/profiles/host-peer-ext.conf`) turns on 24 wz-own behaviours that the
zenoh-pico preset leaves off, and a build that adds `local-subscriber` or
`multicast-declarations` delivers and declares differently whether or not the program asked.
This lane gives each such capability a policy: the capability carries the code, the policy turns
it on, and the policy's default is upstream's.

## 2. Doors and behaviours

A capability is one of five classes. The test is what a program written against the upstream API
observes when the capability is compiled in and the program does nothing new.

| Class | What compiling it in changes for such a program | Needs a policy |
|---|---|---|
| door | nothing: it adds calls (`zext_*`, `wz_capi_c_*`) a program must make | no |
| input-gated | nothing: it acts only on an input upstream refuses (an endpoint scheme, an endpoint key, a config key upstream does not read) | no; the input is the opt-in |
| behaviour | what a peer receives, when, or what a call upstream answers returns | yes |
| build-time | the layout of a type the program allocates, the header arm, or the engine | cannot; chosen by the build |
| config-driven | nothing beyond upstream's own configuration key, which already defaults to upstream's value | no |

### 2.1 Doors (56)

raweth-transport (an endpoint scheme), advanced, clock-source, event-ring, supervision,
resource-snapshot, pool-monitor, session-memory, declarations-synced-event,
remote-declaration-watch, connectivity, link-event-cause, link-facts, admin-space
(`zp_start_admin_space`, and `auto_start_admin_space` defaults off), session-step, config-drive,
redeclare, testing-doors and transmit-hold (wz's test hooks, `zext_testing.h`: in no release,
owner 2026-12-03), open-declared, get-to-peer,
get-options, callbacks-refused, locality-check, encoding-parts, publication-options,
publisher-settings, tls-mbedtls (an endpoint scheme), e2e-sender, e2e-receiver, e2e-sender-demux,
instance-key, segment-sender, e2e-supervision, replay-cache, message-catalog, message-payload,
proto-text, app-transport and time-base (each acts only for a config that names it),
object-pool, object-pool-region, placed-channels, shared-key-ids (only with a dictionary given),
link-settings, switch-doors, token-state, key-set-closed, config-policy, conformance-digest,
config-document, device-requires, and the zenoh-c ABI's config-verdict, identity-make, lifecycle-doors, rx-callback-offload.

The planes zenoh-pico's default build has (link-udp, scout, peer, multicast-transport, query,
queryable, liveliness, liveliness-get) are upstream's own behaviour, not an extension.

### 2.2 Config-driven: the zenoh-c ABI (13)

timestamping, group, router-node, transport_tls, transport_quic, transport_quic_datagram,
transport_ws, transport_unixsock-stream, transport_multilink, auth_pubkey, transport_compression,
auth_usrpwd, interceptors. zenoh-c's default build has each (`upstream_on` names `zenoh-c`), and
each acts through the zenoh configuration key upstream reads with upstream's default (for example
`timestamping/enabled`, `transport/unicast/compression/enabled`, `scouting/gossip/enabled`,
`crates/wz-capi-core/src/open_plan.rs` 436 to 438). Nothing to do for this ruling.

### 2.3 Input-gated (3)

| Capability | Declared | Upstream | What opts in |
|---|---|---|---|
| udp-listen | deploy/wz-config.toml:2323 | zenoh-pico's POSIX link has no unicast `udp/` listener (comment above the row) | a `udp/` endpoint to listen on, which zenoh-pico refuses |
| multicast-locator-keys | deploy/wz-config.toml:2280 | zenoh-pico's group link reads `iface` and `join` alone | `#ttl=`, `#bind=`, `#dscp=` on a group endpoint |
| config-limits | deploy/wz-config.toml:2204 | zenoh-pico holds an unknown numbered key unread | `ZEXT_CONFIG_LIMITS_KEY` |

A program written for zenoh-pico states none of these, so the release library may carry them
with no policy. The refusal that the capability's absence gives is the build-time form of the
same rule.

### 2.4 Build-time (5, and the option fields of two)

| Capability | Declared | Why a session cannot choose it | Release profile |
|---|---|---|---|
| multi-thread | deploy/wz-config.toml:1406 | the header arm: task doors and struct sizes differ between the arms | zenoh-pico's default, on |
| unstable-api | deploy/wz-config.toml:1311 | option fields (`reliability`, `source_info`, `cancellation_token`) in structs the program allocates | on, as today (Q2) |
| link-peer | deploy/wz-config.toml:1485 | the views of a message keep room for the peer, so object sizes differ | upstream's sizes, off (Q2) |
| local-subscriber, local-queryable (their option fields) | deploy/wz-config.toml:1379, deploy/wz-config.toml:1389 | `allowed_origin` / `allowed_destination` in the option structs, each behind its build switch (`vendor/zenoh-pico/include/zenoh-pico/api/types.h` @ `#if Z_FEATURE_LOCAL_SUBSCRIBER == 1`) | Q2; the delivery itself is a behaviour (section 3) |
| face-send-places | deploy/wz-config.toml:2370 | the single-threaded library's send locks: one per face or the session's alone (`crates/wz-capi-coop/build.rs` cfg `wz_face_places`); the multi-threaded library keeps a place per face either way | none in the multi-threaded release arm; the single-threaded arm follows upstream (off) |
| gossip (pico ABI) | deploy/wz-config.toml:1275 | the cooperative engine has no gossip plane; the pico ABI runs it on the tokio engine alone (`default_off_abis = ["pico"]`) | absent, as upstream |

## 3. The behaviour capabilities

Every one below is wz-own or a zenoh-pico switch that defaults off, carried by the pico ABI and
the core (`abis = ["core", "pico"]`), so upstream for each is zenoh-pico. The tokio engine reads
the policies 4.8 names, runs the five 4.7 names one way, and keeps its own behaviour for the rest.

"Policy" names what exists today. "Switchable" says whether the code can decide it per session
(`scope`, `binding`) and what a peer sees of it (`wire`).

| Capability | Declared | zenoh-pico default (cite) | Policy today | Switchable: scope, binding, wire |
|---|---|---|---|---|
| multicast-declarations | deploy/wz-config.toml:975 | off: `Z_FEATURE_MULTICAST_DECLARATIONS 0` (`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(Z_FEATURE_MULTICAST_DECLARATIONS 0`) | none (write-filter-scope deploy/wz-config.toml:7010 shapes the filter, not whether a group asks) | yes: session, open, visible |
| local-subscriber (delivery) | deploy/wz-config.toml:1379 | off: `Z_FEATURE_LOCAL_SUBSCRIBER 0` (feature_config.cmake 40) | none | yes: session, open, none |
| local-queryable (delivery) | deploy/wz-config.toml:1389 | off: `Z_FEATURE_LOCAL_QUERYABLE 0` (feature_config.cmake 50) | none | yes: session, open, none |
| advanced-source-retention | deploy/wz-config.toml:1048 | off: the subscriber keeps each source until it goes (comment above the row) | none | yes: session, open, none |
| advanced-node-clock | deploy/wz-config.toml:1062 | off: `z_timestamp_new`, the system clock (comment above the row) | clock-quality-stamping deploy/wz-config.toml:6709 reads the clock this carries | yes: session, open, visible |
| advanced-time-grammar | deploy/wz-config.toml:1079 | off: `vendor/zenoh-pico/src/utils/time_range.c` @ `bool _z_time_range_from_str(` | none | yes: session, open, visible |
| advanced-miss-self-retract | deploy/wz-config.toml:1095 | off: `vendor/zenoh-pico/src/api/advanced_subscriber.c` @ `_ze_closure_miss_intmap_remove(` | none | yes: session, open, none (Q3) |
| scout-group-socket | deploy/wz-config.toml:1112 | off: `vendor/zenoh-pico/src/session/scout.c` @ `return _z_scout_links_size(&scout->_links) > 0` | none | yes: session (the config a window is opened from), open, visible |
| scout-rx-verdicts | deploy/wz-config.toml:1126 | off: `vendor/zenoh-pico/src/session/scout.c` @ `ret = _Z_ERR_MESSAGE_UNEXPECTED;` | none | yes: session, open, none |
| scouting-ext-read-past | deploy/wz-config.toml:2440 | off: `vendor/zenoh-pico/src/protocol/codec/message.c` @ `_z_msg_ext_skip_non_mandatories(zbf, 0x06);` | none | yes: session, open, visible |
| tx-probe | deploy/wz-config.toml:2110 | off: the peer writes each socket in turn under one transmit lock | none | yes: session, open, timing |
| tx-expiry-run | deploy/wz-config.toml:2124 | off: a send that cannot write fails and the lease decides | tx-expiry-keeps-session deploy/wz-config.toml:6185, default off | already gated: the run closes only a session that policy keeps |
| tx-fragment-credit | deploy/wz-config.toml:2137 | off: a chain draws on no budget (the stop fragment of a cut chain is the capability's, sent whatever the policy) | none | yes: session, open, visible (the stop fragment) |
| tx-held-wait | deploy/wz-config.toml:2149 | off: a dropping send that finds the lock held drops | held-publish-drop deploy/wz-config.toml:6986 decides where a held publish is dropped, not whether it waits | yes: session, open, timing |
| tx-stream-owed | deploy/wz-config.toml:2162 | off: a link write waits until the batch is taken whole | none | yes: link, open, timing |
| dial-in-flight | deploy/wz-config.toml:2176 | off: connect and wait in one call | none | yes: link, open, timing |
| dial-address-reader | deploy/wz-config.toml:2190 | off: every host to `getaddrinfo` | none | yes: link, open, visible (another host may be dialled for the same text) |
| interest-future | deploy/wz-config.toml:2218 | off: `vendor/zenoh-pico/src/session/interest.c` @ `z_result_t _z_interest_process_interest(` | none | yes: session, open, visible |
| interest-answer | deploy/wz-config.toml:2234 | off: `vendor/zenoh-pico/src/session/interest.c` @ `// Nothing to do on unicast` | none | yes: session, open, visible; on requires interest-future on |
| query-replies-with-final | deploy/wz-config.toml:2294 | off: each reply sent as made, the Final after | none | yes: session, open, timing |
| multicast-send-hold | deploy/wz-config.toml:2314 | off: `vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(` | none | yes: session, open, timing |
| link-admission | deploy/wz-config.toml:2337 | off: `vendor/zenoh-pico/src/transport/peer.c` @ `z_result_t _z_transport_peer_unicast_add(` | none | yes: session, open, visible |
| accept-cookie | deploy/wz-config.toml:2353 | off: an empty cookie, `vendor/zenoh-pico/src/transport/unicast/transport.c` @ `_z_t_msg_make_init_ack(mode, *local_zid, cookie)` | handshake-cookie deploy/wz-config.toml:6920: `fixed` is zenoh-pico's, but its default `stateless` is zenoh's (Q1) | yes: link, open, visible |
| handshake-regions | deploy/wz-config.toml:2387 | off: `vendor/zenoh-pico/src/protocol/codec/transport.c` @ `z_result_t _z_init_decode_ext(` | none | yes: session, open, visible |
| ext-body-rules | deploy/wz-config.toml:2405 | off: `vendor/zenoh-pico/src/protocol/codec/ext.c` @ `z_result_t _z_msg_ext_unknown_body_decode(` | none | yes: session, open, visible |
| outbound-key-canon | deploy/wz-config.toml:2422 | off: `vendor/zenoh-pico/src/net/primitives.c` @ `_z_wireexpr_t wireexpr = _z_declared_keyexpr_alias_to_wire(keyexpr, zn);` | none | yes: session, open, visible |

So 24 capabilities take a new policy, tx-expiry-run is gated already, and accept-cookie needs the
default of an existing policy settled (Q1).

No zenoh-pico switch that defaults on is a behaviour capability today: the ones that change
behaviour and default on (`Z_FEATURE_INTEREST`, `Z_FEATURE_AUTO_RECONNECT`,
`Z_FEATURE_TCP_NODELAY`, `Z_FEATURE_SESSION_CHECK`, `Z_FEATURE_BATCHING`,
`Z_FEATURE_MATCHING`) are `class = "always"` rows (deploy/wz-config.toml 2544 to 2715): wz has them
in every build. The rule for one that becomes a capability is in 4.2.

## 4. Design

### 4.1 The capability carries, the policy turns on

A behaviour capability keeps its Cargo feature and its Kconfig symbol, and they keep meaning one
thing: the code is in the build. Each gets a `[[policy]]` whose new key `capability` names it:

```toml
[[policy]]
id = "local-subscriber"
kind = "bool"
kconfig = "WZ_POLICY_LOCAL_SUBSCRIBER"
default = "off"
capability = "local-subscriber"
upstream = "..."   # zenoh-pico's behaviour, cited
scope = "session"
binding = "open"
mutability = "fixed"
wire = "none"
since = 2
```

The policy has the capability's id where the two are one switch, so a deployer meets one word.
Choices whose other values are one original's rules share a capability (`zenoh-session-rules`):
the two originals that follow one of those rules follow every one, so a build takes them together.
`capability` extends the existing rules, as a limit's `read_by` does:

1. **Default.** `default` is upstream's behaviour, as for every policy (a bool is `off`,
   `validate_policies`). A build that states nothing behaves as upstream whether or not the
   capability is compiled in.
2. **Domain.** In a build without the capability the policy's domain is its default alone: the
   generated `WZ_POLICY_<NAME>_ALLOWS_<VALUE>` of every other value depends on the capability's
   Kconfig symbol, and the generated Rust domain reads wz-session-core's `carries-<capability>`
   (`Domain::from_stated_carried`), an empty feature the ABI's capability forwards. It is a
   feature of its own because the capability's code is the ABI's: a session-core feature of the
   same name, where one exists, gates other code. `wz_config.py --check` holds both crates to it
   (rule 11 of its header). A document or `zext_config_set_policy` that states another value there is
   refused by name (`OutsideDomain`), as a statement of a limit read by an absent capability is.
3. **A build that decides alone.** The Kconfig choice of such a policy defaults to its
   capability's behaviour when the capability is selected and no stage after the build can select
   a policy: `default WZ_POLICY_<NAME>_ON if WZ_CAP_<NAME> && !WZ_POLICY_RUN_TIME_SELECTION`,
   where `WZ_POLICY_RUN_TIME_SELECTION` is a generated `def_bool` of the capabilities through
   which a later stage selects (`WZ_CAP_CONFIG_POLICY`, which `config-document` implies; rule 12
   holds the list to the capabilities that forward `wz-session-core/policy-selection`). On such a
   build, an MCU image, selecting the capability is the decision, as today. A carried policy is
   not offered to an image's own `Kconfig.policies` (`[[policy_image]]`), whose tree has no
   capability symbol.
3a. **A switch the header states.** A policy may name the capabilities whose zenoh-pico switch
   turns its behaviour on in every session (`brought_by`): `locality-options-sub` states
   `Z_FEATURE_LOCAL_SUBSCRIBER 1` in the header for its option fields, and zenoh-pico built so
   delivers to a session's own subscribers. Before rule 3, the Kconfig defaults the policy on
   wherever such a capability is selected (`default y if WZ_CAP_LOCALITY_OPTIONS_SUB`), whatever
   selects a policy later, so a program compiled against that header meets the behaviour the
   header names. `wz_config.py` holds each name to a capability that implies the policy's own and
   anchors a `maps` switch of zenoh-pico.
4. **Constant folding.** On a target with no operating system an allowance the build does not
   state keeps the default alone (`unstated_keeps_default`, crates/wz-session-core/src/policy.rs),
   so the policy's domain is one value, its field holds no byte (`Bound`), its accessor is a
   constant and each `if policy.<name>()` folds to the branch the build chose. The image is the
   same code as before the policy existed.
5. **Cargo-only builds.** A build with no Kconfig behind it (`cargo build -p wz-capi-pico`, every
   test) states no `WZ_POLICY_*`, so it runs upstream's behaviour; a test selects the value it is
   about (`select_<name>`), both values in one build.

### 4.2 Upstream switches that default on

A behaviour capability whose zenoh-pico switch defaults on gets a policy whose default is on.
A bool cannot default on (C2), so such a policy is a `choice` whose default names upstream's
value (for example `choices = ["on", "off"]`, `default = "on"`); rule 3 then reads
`default WZ_POLICY_<NAME>_OFF if !WZ_CAP_<NAME> ...` the other way. None exists today (section 3).

### 4.3 Where the zenoh and zenoh-pico originals differ

A policy has one `default`. Every new policy here is read only by the cooperative engine of the
pico ABI, so its default is zenoh-pico's. handshake-cookie is the exception: the session core reads
it for both ABIs, its default `stateless` is zenoh's, and zenoh-pico's acceptor is `fixed` with an
empty cookie. It states `pico_default = "fixed"` (Q1): `configs/zenoh-pico_defconfig` chooses
it, so every preset over zenoh-pico, the release library's among them, accepts as zenoh-pico does,
and zenoh-pico's own statement names `fixed` as its upstream. A cargo-only build of the pico ABI
still defaults to `stateless`, and the `standard` profile states `stateless`: a document that
names `standard` on a pico build moves the acceptor to zenoh's.

### 4.4 The release library

The release library (`configs/profiles/host-peer-ext-admin.conf` and its single-threaded arm
`host-peer-ext-admin-st.conf`) carries every behaviour capability whose policy chooses it at the
open (owner, 2026-12-03: the release DLL carries every capability, and the session's document or
policies turn each behaviour on); it states no behaviour policy, so each stays at its default, the
behaviour of zenoh-pico's session, and a session opens as zenoh-pico's. `accept-cookie` is carried
under `handshake-cookie = fixed`, zenoh-pico's acceptor, and `concurrent-reads` in the
multi-threaded arm alone, which it implies. Because the release library has `config-policy` and
`config-document`, rule 3 does not turn them on. It leaves out `face-send-places`, a choice of the
build; and `local-subscriber`, `local-queryable` and `multicast-declarations`, which
map switches of zenoh-pico's the package's `config.h` states (`docs/release-proof-pico-windows.md`
section 9.1 gives each reason).

A new profile `extended` states every policy of section 3 on and every other policy as
`standard` does, so a document turns on wz's behaviours with one line (`zext/profile`). The
`standard` profile states each new policy `off`.

`scripts/lib/pico_windows_package.py` holds each behaviour the release library carries apart over
its twin by a ratchet row of each width (`RELEASE_BEHAVIOURS`, `deploy/pico_host_ceiling.json`),
unfilled until its first reading on Windows: a behaviour has no size budget, its rows only refuse
growth. A capability that acts only where a config or an endpoint the program writes asks for it is
a door of the release instead (`RELEASE_DOORS`), held to a budget.

### 4.5 MCU images

No MCU image selects a behaviour capability today (`deploy/zephyr-capi-pico/rust/Cargo.toml`
names link-udp, queryable, liveliness and scout-mcu; no other image's manifest or prj.conf names
one). Such an image compiles none of the code the new policies gate, and their fields hold no byte
(4.1 rule 4), so it grows 0 B. Each implementing commit is measured on the thumbv7em staticlib of
`deploy/zephyr-capi-pico/rust` against the base: `.text`, `.rodata` and `.data` of the archive.

### 4.6 Tests

Each policy enters with a pair of tests that name each of its values, in one build that carries
the capability: off gives zenoh-pico's behaviour, on gives the extension. A third asserts that a
build without the capability refuses a statement of `on` by name, where the crate has such a
build in its test matrix.

### 4.7 What the tokio engine ran one way

The pico ABI had a tokio engine (`engine-tokio`) that ran five of section 3's behaviours
(tx-probe, tx-stream-owed, dial-in-flight, dial-address-reader on; query-replies-with-final off)
one way whatever a session stated, and a pico build on it allowed that value alone. That engine
left the pico ABI with T2e of `docs/design/tokio-engine-exit.md`, and with it the policies'
`[policy.engine_fixed]` tables and the session core's `fixed-by-engine-tokio`: every pico build
runs on the cooperative engine, which follows each policy. The zenoh-c ABI carries none of these
capabilities, and its sessions read none of these policies.

### 4.8 What the tokio engine reads by policy

The tokio engine's scouting window (`crates/wz-capi-core/src/scouting.rs`) takes the ask both C
ABIs make with `ScoutAsk::under` (`crates/wz-capi-port/src/scout_ask.rs`), the same value the
cooperative engine's window takes. Off is zenoh-pico's window. The zenoh-c ABI carries none of
these capabilities, so its scout holds each off.

- scout-group-socket: the window joins the group beside its ask sockets only when on.
- scout-rx-verdicts: the window classifies a datagram it does not take only when on.
- scouting-ext-read-past: the window takes a Hello past an unknown mandatory extension only when
  on. The engine's responder reads by the session core's defaults.
- ext-body-rules: the window judges a Hello's chain by C33's rules only when on, as the engine's
  sessions judge their transport chains.

## 5. Order of the work

1. This design.
2. The declaration: the 24 `[[policy]]` rows with `capability`, the `extended` profile, the two
   existing profiles stated, the generator's handling of `capability` (4.1 rules 2 and 3) and its
   selftest, and the generated files (`policy_generated.rs`, `Kconfig.policies`,
   `wz-config.schema.json`, `items_generated.rs`, `statement_vectors.json`). The generator is not
   this lane's to run (brief, 2026-12-03): the declaration commit is written here and the generated
   files are the coordinator's step.
3. One commit per capability, in this order: local-subscriber, local-queryable,
   multicast-declarations, scout-group-socket, scout-rx-verdicts, then section 3's table top down.
4. The release profile and its ratchet (4.4), after the last.

## 6. Questions for the coordinator

- **Q1.** handshake-cookie's default for the pico ABI. Recommended: a policy row may state
  `pico_default` where zenoh-pico's behaviour differs from zenoh's; the generator writes it into
  `configs/zenoh-pico_defconfig` and the pico crate's build defaults, and the `standard` profile
  states each ABI's own. The alternative, a separate `accept-cookie` policy, would state the same
  behaviour twice.
- **Q2.** The layouts of 2.4 in the release library. Recommended: the release header keeps
  zenoh-pico's default layout (no `allowed_origin` / `allowed_destination`, no link peer), so a
  program built against zenoh-pico's default headers links it unchanged, and the local delivery
  policies act with the default locality. That splits each local capability into its delivery
  (a behaviour, policy) and its option fields (a header arm, build-time).
- **Q3.** advanced-miss-self-retract differs from zenoh-pico only where zenoh-pico's undeclare
  inside a miss callback waits on a lock it holds. Recommended: a policy like the others (off
  keeps zenoh-pico's lock discipline), since the owner's rule names no exception.

## 7. Differences left as they are

The first and the last were built on a lane of the pico preset and folded: the code of each grew an
image, and what it changed is a peer's malformed input or flags no receiver reads. The second is an
order neither side holds to.

- A batch of no bytes during a handshake: both originals fail the open on it, wz passes it over. The
  judgement needs the session's state in each stream reader or in the datagram's dispatch.
- The order within one kind of an Interest's answer and of the push to a new peer: zenoh-pico
  sends its subscribers and its queryables newest first, as its lists take each new one at their
  head (`vendor/zenoh-pico/src/collections/list.c` @ `node_data->next = node;`), and its tokens
  in the order of its hash map, which moves with their ids; wz sends each kind in the order of the
  slots of its one table of entities. Neither is a contract, the order of the kinds is: both send
  every subscriber, then every queryable, then every token, by one walk in wz
  (`SessionTables::next_declared`). A capture compared against zenoh-pico's reads the
  declarations within one kind as a set.
- A peer's write filter on a group a router stands on: zenoh-pico's peer adds the keyexprs and the
  declarations to come to the Interest it asks (`vendor/zenoh-pico/src/net/filtering.c` @
  `flags |= _Z_INTEREST_FLAG_KEYEXPRS | _Z_INTEREST_FLAG_FUTURE;`), and wz asks for the current
  entities alone. zenoh's router answers a group's member nothing, so no original reads the two
  flags; the ask needs the members' roles told to the group's sender after every step.

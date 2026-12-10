# Feature lane conn-scout: what `connectivity` and `scout` cost, and which part of it is form

Status: design of the lane, with its first steps committed beside it (section 7). Nothing here was
built, run or measured by this lane. Every byte figure is either **read** from the documents named
in section 1 or an **estimate**, labelled so, with its basis. No explain document of the cases was
on this machine when the note was written, so the pairing below is read from the code of both
libraries against the owner and body figures those documents left, and each step names what its
measurement is to read.

## 1. The reading

- The per-feature report of `pico-api-coop-nostd` (2026-11-27, read through
  `docs/size/steps/peer-rows.md` section 8.3 and `docs/size/win-budget/lang-rt.md` section 3.1):
  `scout` adds 54,024 against zenoh-pico's 4,850, of which language 16,953 against 1,422;
  `connectivity` adds 60,260 against 17,378, of which language 9,540 against 3,330.
- The peer case's scout step (`docs/size/steps/peer-proportion.md` section 2, group G0):
  33,472 against 4,850. Owners: `scouting_host` 5,978, `capi_pico::scout` 4,802,
  `runtime_posix::interfaces` 4,094, `runtime_posix::multicast` 3,864, `text_out` 2,388,
  `runtime_posix::scouting` 1,984, `core::net::parser` 1,620, `scouting_message` 1,597. Bodies:
  `scout::window_hellos` 14,427, `z_scout` 3,148, `z_hello_clone` 1,752, `ipv6_text` 1,608.
  zenoh-pico: `_z_scout_inner` +2,970 (its static helpers inlined), `z_scout` 533,
  `_z_scout_process_hello` 380.
- `lang-rt.md` L1 (the drain's sort) is landed: 3,157 of the step's language left with it.

`window_hellos` is one body because fat LTO inlines into it everything a window reaches that has
no other caller in the peer case: the interface table, the multicast socket layer, the text the
ask sockets were pinned by and its reader, the window machine's host and both of its record forms.
Its 14,427 is therefore read by the owners above, not by its own lines.

## 2. The scout, paired

| work | zenoh-pico | wz | kind |
|------|------------|----|------|
| which interfaces a window asks on | `_z_scout_init_links` walks `getifaddrs` with `_z_udp_unicast_interface_iterator_next` (`src/link/transport/udp/udp_posix.c`), every UP interface of the locator's family once by name (`_z_udp_posix_iface_was_visited`) | `interfaces::InterfaceTable::read` copied every entry into an owned row (`String` by `from_utf8_lossy`, `if_nametoindex` per name, a `Vec` grown per row), then `multicast_interface_addresses` kept a `Vec<&str>` of names | **form**: the same walk; the owned table is a second copy of the list (SC3, done) |
| the ask sockets | `_z_scout_open_link`: a UDP unicast link per interface, opened with the interface's name as the endpoint's `iface` | `ScoutMembers::open` wrote each address as `#iface=` text (`text_out`, `ipv6_text` 1,608), and `bind_sender` read it back (`core::net`'s IPv4 and IPv6 readers), resolved it as a locator key (the name arm's table reads, the IPv6 arm's index lookups, `fill_unspecified`'s fallbacks) | **form**: the address is known; the text and the key resolution are a round trip (SC1, done) |
| the group socket | none: a scout reads on its per-interface links alone (`src/session/scout.c` @ `_z_scout_read`) | `bind_joined(.., RxBind::Group)`: a socket joined to the group, a receive member beside the ask sockets, and the asker of last resort when no interface could be asked on | **contract** (row K1 of section 5) |
| sending the Scout | `_z_scout_send`: encode into a 32-byte `_z_wbuf_t`, send on every link, sent when one link sent | `ScoutMembers::send` over the frame the window machine staged (`ScoutFrame`) | same work |
| reading Hellos | `_z_scout_read`: one wait over the links (`_z_socket_wait_readable` with a ready mask), `_z_scout_recv` decodes into `_z_hello_t` on the heap | `ScoutMembers::drain` and `wait` (a `Vec<&S>` collected per wait), the machine's `window_datagram`, a `HelloRow` decoded in place | same work; the per-wait `Vec` and the member list's growth are form (SC5) |
| the window machine | a `while` over `z_clock_elapsed_ms` | the generated scouting statechart, pumped by `ScoutWindow` | **form in a larger structure**: one machine for both engines (the SCE rule, not stepped here) |
| recording a Hello | `_z_hello_slist_push_empty`, locators copied onto the heap | `ScoutingActions` holds BOTH record forms and picks one at run time by `lent: Option<LentTable>`: the lent table (the C ABI's) and the heap collection (`Vec<ScoutedHello>`, `Option<String>`, `Vec<ScoutRxIgnored>`, the tokio engine's); the window holds its state `Shared` behind an `Arc` or `Held` in its place, also picked at run time | **form**: two record forms and two holdings linked where one is used (SC2) |
| the datagrams a window did not take | `_Z_ERROR` on a failed decode, `_Z_ERR_MESSAGE_UNEXPECTED` on another MID | `classify_ignored_scout_rx` (self echo, another node's Scout, a locator-less Hello, an unknown MID, undecodable), counted (`IgnoredCounts`) and logged by verdict | **contract** (row K2) |
| the C door | `z_scout` 533: reads the config's `what`, `zid`, `timeout` and multicast locator, calls `_z_scout` | `z_scout` 3,148: the same reads, the scout config's values trimmed (`str::trim`, Unicode), the locator by `parse_multicast_locator` (`SocketAddr::from_str`), the claim of the process's table | the Unicode trim and the second address reader are **form** (SC4, SC6); the claim is the no-heap contract (the table is static, so two threads share it) |
| an owned hello | `z_hello_clone` copies `_z_hello_t` | `z_hello_clone` 1,752: a `Box<HelloState>` with a boxed `StringArrayState` of `String`s | **form** of the same copy (SC7) |

What docs/size/steps/peer-rows.md section 8.3 called the interface enumeration's **behaviour** is not one: zenoh-pico
enumerates the host's interfaces too on POSIX and lwIP (`include/zenoh-pico/link/transport/udp_unicast.h`
defines `ZP_PLATFORM_HAS_UDP_INTERFACE_ITERATOR` for both). What differs is the rule: zenoh-pico
takes every UP interface of the family and pins its link by name, wz takes the first IPv4 address of
every interface that is up, running and `IFF_MULTICAST`. Both are one walk; the rule's difference
costs no code.

## 3. Connectivity, paired

zenoh-pico's plane is `src/api/connectivity.c` (799 lines) and the info doors of `src/api/api.c`;
wz's is `crates/wz-capi-pico/src/connectivity.rs` over the engine's face rows
(`wz_session_core::face::FaceLinkRow`, `wz_capi_port::told`).

| work | zenoh-pico | wz | kind |
|------|------------|----|------|
| a transport and a link as values | `_z_info_transport_from_peer` (api.c), `_z_info_link_t` with two `_z_string_t` copied from the peer's endpoints | `transport_of_row`, `link_of_row`: the row's `src` and `dst` (`RowText`, written by the engine with `push_socket_addr` when the link is placed) copied again into a leaked `Box<[u8]>` each (`ConnText::new`) | **form**: a link's ends are written as text in the engine and copied at the door (CN1) |
| a group member's link | `_z_endpoint_to_string` of the group's endpoint, once per member (`src/transport/multicast/rx.c`) | `pico_group_endpoint_text`: the group's endpoint read again with `PicoEndpoint::read` and written into a `String` at every row handed out | **form**: the text is the group's, fixed when it is joined (CN2) |
| the info walks | `z_info_transports`, `z_info_links` walk the peers under the session's lock | `rows`: `face_link_at` row by row, no lock held between two rows | same work |
| listeners: declare, undeclare, the table | `z_declare_transport_events_listener` and its link twin: a callback in the session's list, removed under its lock | `Table<S, N>`, `Entry<S>`, `next_in`, `take_in`, `admit`, `end_replay`, `retire_entry`, `Delivery<E>`, each written once and instantiated for the transport listener and again for the link listener | **form**: two copies of one table (CN3) |
| dispatching an arrival and a departure | `_z_connectivity_peer_connected` and `_disconnected` dispatch to every listener from the task that saw the peer: `_z_connectivity_dispatch_transport_event` clones the listener map under the session's lock, lets it go and calls each closure outside it | one hub per session handed rows by the engine's face watch through a queue of `MAX_FACE_WATCH_ROWS`, delivered outside every lock | same work, outside every lock in both (section 5 corrects the first reading); the queue is form (CN4) |
| history | `_z_connectivity_replay_transport_history` replays under the transport's peer lock, before the listener is inserted, so no arrival interleaves | the history runs on the registering thread outside the engine's lock while the hand-out pauses, and each later change reaches the listener through the hand-out past its registration point (design (a), section 8; until its hub step lands, what arrives meanwhile waits in `Pending<E>`) | **one form, an explicit exception** (row K3, section 8 DEC2): no switch |
| a row the queue lost | none: nothing is queued, nothing is lost | `Told`, `converge_transports`, `converge_links`: the rows told kept (`MAX_CONNECTIVITY_TOLD_ROWS`) and the listener brought to the faces as they stand after a loss | **form**: the loss exists because the hand-out is queued; delivering as the face changes (CN4) removes the queue, the loss and the reconciliation |
| what a link of a kind zenoh-pico lacks reports | none | the registry's answers (QUIC, unixpipe, vsock, unix sockets) | wz's link kinds; no code of the plane's own |

## 4. Steps

Each step leaves the bytes and the receive instructions of the minimal case
`pico-client-coop-nostd` unchanged: it links neither `scout` nor `connectivity`, and no step
below touches a path a received message takes. Estimates are the peer case's for the scout and the
twin's (`pico-api-coop-nostd`) for connectivity; each names its basis.

| step | what changes | estimate | the test that turns red |
|------|--------------|---------:|-------------------------|
| SC1 | A window's sockets made from plans it states: the group socket from the plan of no key (`bind_scout_group`), each ask socket from a plan pinned to its address (`bind_scout_asker`), the address typed `Ipv4Addr` as the interface table reads it. No `#iface=` text is written or read, no locator key resolved | -4,500 to -7,500 (most of `text_out` 2,388 and the IPv4 and IPv6 readers of `core::net::parser` 1,620, the key resolution of `multicast` 3,864 and the table questions of `interfaces` 4,094 that only `#iface=` asks; `parse_multicast_locator`'s `SocketAddr` reader stays) | `multicast::tests::a_scouting_asker_is_bound_to_its_address_and_leaves_by_it` (red if the asker binds the wildcard, leaves by another interface, sets an option the pinned sender does not, or is made for an IPv6 group), `a_scouting_group_plan_is_a_plan_of_no_key`, `scouting::tests::an_ask_socket_is_bound_to_the_address_it_is_handed` |
| SC3 | The window's question walks `getifaddrs`' list where the system holds it (`HostList`, `HostEntries`) and copies no row; an entry is taken when no earlier entry of its interface was, asked of the entries (zenoh-pico's `_z_udp_posix_iface_was_visited`); the owned table reads through the same walk | -1,200 to -1,800 (`from_utf8_lossy` 394, the rows' `String`s, growth and drop glue, `if_nametoindex` per name, the `Vec<&str>` of names) | `interfaces::tests::posix::a_window_asks_by_the_first_ipv4_of_each_multicast_interface` (the rule over made rows), `the_walk_and_the_table_read_the_same_entries` (red if the walk skips an entry or reads a field otherwise), `the_hosts_table_is_read_and_answers_by_the_same_rules` |
| SC2 | The record form and the holding as types: `ScoutingActions` over a record type (the lent table, or the heap collection the tokio engine keeps), and a window held in its place or shared as a type of its own, so a C library's window links neither the collection (`decode_scouted_hello`'s `String`s, the `Vec<ScoutedHello>` and `Vec<ScoutRxIgnored>` growth, their drop glue, `discovered`) nor the `Arc` arm (`new_scouting_engine`, `drop_slow`) | -2,500 to -4,000 (the heap arm of `window_datagram` and `record_hello_and_emit`, the three collections' drop glue and growth, of `scouting_host` 5,978) | `scouting_host`'s tests over both forms, unchanged in what they assert; a new test that a window over a table records into it and keeps no list (red if a lent window grows a collection) |
| SC4 | The scout config's values trimmed as ASCII (`str::trim_ascii`), as `config_limits` trims | -600 (the Unicode `trim` 619 and its table, `lang-rt.md` L7) | `wz_capi_pico::scout`'s config tests, with a value padded by a non-ASCII space, which zenoh-pico does not trim either |
| SC5 | The window's members and its wait in fixed storage: the members in a table of the scout's interface bound, as zenoh-pico's `_z_scout_links` is a static vector of `Z_MAX_NUM_SCOUT_INTERFACES`, and the members' poll set made once with them, not collected twice (`Vec<&S>` in `ScoutMembers::wait`, `Vec<pollfd>` in `wait_readable_any`) at every idle wait of 2 ms | -400 to -800 (`RawVec<ScoutMember>` growth, the two collects, `lang-rt.md` L4's scouting share); fewer instructions a window's idle turn | `scouting::tests` (every member read, a lost member dropped in order); a new bound test (red if a member past the bound is kept) |
| SC6 | The multicast locator read by the engine's own reader of address text (`lang-rt.md` L2: `locator_text`'s readers moved into `wz-session-core` beside `locator_grammar`), so a scout links no `core::net` reader | -1,000 to -1,600 (what SC1 leaves of `core::net::parser`) | `parse_multicast_locator`'s tests, and L2's differential tests |
| SC7 | An owned hello's locators in one block of the hello's own (lengths and bytes), not a boxed array of `String`s | -800 to -1,200 (of `z_hello_clone` 1,752) | `z_hello_clone`'s and `z_hello_locators`' door tests |
| CN1 | A face row carries a link's ends as addresses with their kind, not as text; the door writes each end once, into the C string it hands out | -2,500 to -4,000 (`push_socket_addr` for `RowText`, `FaceLinkRow`'s clone 661 and `of_group_member` 1,119, of `lang-rt.md` section 4.2's text out) | the connectivity doors' tests of a link's `src` and `dst`, `pico_abi_option_layout` |
| CN2 | A group's link text written once, when the group is joined, and read by the door | -800 to -1,500 (`PicoEndpoint::read` and its `String` per row) | `pico_group_endpoint_text`'s tests, `connectivity_events` |
| CN3 | One listener table and one delivery over an event that names its plane (transport or link), not two instances | -2,000 to -4,000 (the second copy of `Table`, `Delivery`, `Pending` and their drop glue) | `told_tests`, `place_tests`, `connectivity_events` |
| CN4 | The hub told as the face changes, from the engine's face watch, outside the engine's lock, with no queue between: no row is lost, so no row told is kept and no listener is brought to the faces after a loss | -4,000 to -7,000 (`Told`, `converge_transports`, `converge_links`, `MAX_CONNECTIVITY_TOLD_ROWS`' rows; the face watch's queue in the twin) | `told_tests` retire with what they test; `connectivity_events`'s order (transport `PUT` then link `PUT`, link `DELETE` then transport `DELETE`) holds |

Order: SC1, SC3 and SC4 (done), then SC2, SC5 and SC7 (the scout's plane alone), SC6 after
`lang-rt.md` L2; CN3, then CN1 with CN2 (the engine's face row, the open plan and the door), CN4
last (the engine's face watch). Section 8 says why SC7 and CN2 changed.

## 5. Contract: rows for `contract-switches.md`

Each behaviour of these planes that zenoh-pico lacks, for the owner's ruling (a capability on in a
build that names nothing, off in the zenoh-pico preset). `contract-switches.md` was not on the base
of this lane; these rows are to be appended there with its next free ids. Each row's evidence was
read in the pinned zenoh-pico tree (`vendor/zenoh-pico`), and K3's was corrected by that reading
(below the table).

| row | behaviour | evidence in zenoh-pico | off, it loses | estimate (bytes) | proposed switch | defaults |
|-----|-----------|------------------------|---------------|-----------------:|-----------------|----------|
| K1 `scout-group-socket` | a window also reads on a socket joined to the scouting group, and asks on it when no interface can be asked on | `src/session/scout.c` @ `return _z_scout_links_size(&scout->_links) > 0 ? _Z_RES_OK : _Z_ERR_TRANSPORT_OPEN_FAILED;`: a scout opens per-interface unicast links alone and fails with none; no link of it is joined to the group | a Hello sent to the group rather than to the asker is not heard, and a host that lists no interface finds nobody (its window has no member and ends at once, as zenoh-pico's fails) | 800 to 1,500 (`bind_scout_group`, `joined_on`'s join and the group's bind, the group member's arm of `ScoutMembers::from_parts`) | `CONFIG_WZ_CAP_SCOUT_GROUP_SOCKET`, cargo feature `scout-group-socket` of `wz-runtime-posix` and `wz-capi-coop` | on (Kconfig `default y`); `n` in `configs/zenoh-pico_defconfig`; implies nothing |
| K2 `scout-rx-verdicts` | a datagram a window does not take is classified (self echo, another node's Scout, a locator-less Hello, an unknown MID, undecodable), counted by verdict (`IgnoredCounts`) and logged at the verdict's severity | `src/session/scout.c` @ `ret = _Z_ERR_MESSAGE_UNEXPECTED;` in `_z_scout_recv`, and `_z_scout_read`'s `_Z_ERROR("Failed to receive scouting message from link %zu: %d", i, ret);`: one error code, one line, no count | the counts and the per-verdict lines; a datagram not taken is still dropped and still does not advance the window (`hello_advances_window` is the window's rule, not the verdict's) | 600 to 1,200 (`classify_ignored_scout_rx`, `ScoutingActions::record_ignored`'s arms, `IgnoredCounts`) | `CONFIG_WZ_CAP_SCOUT_RX_VERDICTS`, cargo feature `scout-rx-verdicts` of `wz-session-core`, `wz-capi-coop`, `wz-capi-pico` and `wz-capi-core` | on; `n` in the zenoh-pico defconfig; implies nothing |
| K3 (no switch) | a listener's history is read outside the engine's lock, so a callback in it may read the connection list (`z_info_transports`, `z_info_links`) | `src/api/connectivity.c` @ `_z_connectivity_replay_transport_history`: the replay calls the closure under `_z_transport_peer_mutex_lock(transport_common);`, and the listener is inserted only after it | nothing: the owner's ruling (section 8, DEC2) keeps one form, an explicit exception to the rule that behaviour zenoh-pico lacks is a switch off in its preset, because the off form deadlocks or inverts a lock order (section 8) | none | none | one form in every build |

K3 corrected: the lane's first reading said zenoh-pico dispatches an arrival and a departure under
its session lock. It does not: `_z_connectivity_dispatch_transport_event` and its link twin clone
the listener map under `_z_session_mutex_lock(session);`, let it go, and call each closure outside
it. Delivery outside every lock is therefore shared behaviour and no row; what zenoh-pico lacks is
the replay without a lock, which is K3 as it now stands.

Not rows: the claim of the process's scout table (the no-heap contract: a static table is shared
by every thread), a Hello's locator quota (`MAX_LOCATOR_LEN`, the same contract), the link kinds
zenoh-pico lacks (no code of the plane's own).

What each switch needs to land, none of which this lane can run: a `[[capability]]` of
`deploy/wz-config.toml` with the id, `kconfig`, `upstream_off = ["zenoh-pico"]`, `abis`
`["core", "pico"]` (every capability is in `core`, `wz_config.py`'s `validate_caps`, its core
feature carrying the name alone where the core has no code of it) and `implies = []`, and
`scripts/lib/wz_config.py` run to emit `deploy/Kconfig.capabilities`, the defconfigs and the
generated limits it writes (its `--check` fails on a hand-edited one); then the cargo feature at
every use, with the build without it compiling: K1 gates `bind_scout_group` and the group member
of `ScoutMembers::open` (a window then has ask members alone, and `from_parts`'s fallback to the
group goes with it); K2 gates `classify_ignored_scout_rx` and the per-verdict arms, leaving one
count of datagrams not taken (the conservation the window's tests read: taken or counted). K3 is
no switch (section 8, DEC2).
The census (`upstream_feature_census.py`), the prose-name and the no-allocator gates read a new
capability name, so the main session runs them with the generator.

None of the three implies its plane, as landed: a switch on by default whose Kconfig entry
selected `scout` or `connectivity` would turn the plane back on in a build that turned it off and
left the behaviour at its default. Each is a behaviour of a plane, as `advanced-source-retention`
is of `advanced`, so it implies nothing and its cargo feature forwards weakly: without the plane
there is no window, or no hub, for it to change. The first reading of this section had each imply
its plane.

## 6. Measurement cells

- After each scout step: `size_ledger_gate.py --explain pico-peer-coop` (`window_hellos`, the
  owners of section 1) and `--measure` of `pico-peer-coop` and `pico-api-coop-nostd`.
- After each connectivity step: `--explain pico-api-coop-nostd` (the doors area, `link_of_row`,
  `FaceLinkRow`'s bodies).
- Every step: the bytes and the receive instructions of `pico-client-coop-nostd`, to read
  unchanged.

## 7. Where the steps stand

| step | commit | what was done | what its tests hold |
|------|--------|---------------|---------------------|
| SC1 | `refactor(runtime-posix): Make a scout's sockets from plans, not keys` | as planned; `bind_joined` and `bind_sender` keep the key resolution for the group plane and share `joined_on` with the scout's group socket. `multicast_interface_addresses` answers `Ipv4Addr`, the type of what it gives | an asker is bound to its address, leaves by it, keeps the options the pinned sender keeps, does not block, and is refused for an IPv6 group; the scout's group plan is the plan of no key |
| SC4 | `refactor(capi-pico): Trim a scout's config values of ASCII space alone` | as planned; zenoh-pico reads the numbers with `strtol`, which skips the C locale's (ASCII) space, and the locator untrimmed | ASCII padding is taken off `what` and the budget; a value led by a no-break space states nothing and leaves the default |
| SC3 | `refactor(runtime-posix): Ask a scout's interfaces of the host's list` | as planned; `InterfaceTable::read` reads through the same walk, an interface's index asked by its name's bytes | the rule over made rows (one address an interface, IPv6, joined groups, loopback, down and carrier-less interfaces left out); the walk and the owned table list the same entries; each index is the one its name finds |
| SC2 | `refactor(session-core): Name a scout window's record and holding` | as planned, as two pairs of types. The record: `ScoutingActions<R, K>` over `K: HelloRecord<R>`, the heap collection `HelloList` (the tokio engine's, the default `K`) or the lent table `LentTable` (the C library's), each with the reads of its own form (`scouted_hellos` and `ignored_datagrams` of the list, `hellos_refused` of the table); the count of datagrams not taken stays every window's. The holding: `ScoutWindow<S: WindowHolding>`, `SharedWindowState` (an `Arc`) or `LentWindowState` (held in the window's place), the machine reaching it through `ActionsReach` (the `Arc`, or `PlacedActions`, a pointer). The actions' bodies are the state's own methods, so the binding is four calls. `ScoutingActions::over_table`'s `Arc` form had no caller and is gone | the window's tests over both forms, unchanged in what they assert (the collection has no bound, a lent table counts past its rows, a window built in its place is the window built by value); `a_window_over_a_lent_table_holds_its_state_in_its_place` now reads the lent record as a pointer that owns nothing it would drop (red if it grows a list, a string or an `Arc`), records its answer in the table, and holds a shared window's `Arc` at two (the window and its machine) |
| SC5 (the set) | `refactor(runtime-posix): Make a scout window's wait set with its members` | the half of SC5 that needs no new limit: `ReadableAmong`, a socket's poll entry (`pollfd`, `WSAPOLLFD`) made once as a member joins the window, kept in the members' order and dropped with each lost member; `ScoutMembers::wait` hands the set as it stands, so neither collect is made at a wait (`wait_readable_any` is gone from `MulticastSocket`) | `a_member_whose_read_fails_is_dropped_and_the_rest_keep_their_order` reads the set against the members after every drain (red if the set leaves their order or keeps a lost member's entry); the real wait test is unchanged |
| K1 | `feat(runtime-posix): Switch a scout window's group socket by capability` | the capability `scout-group-socket` (section 5's row, implying nothing), the cargo feature of `wz-runtime-posix`, `wz-capi-coop`, `wz-capi-pico` and `wz-capi-core` (its name alone there), on in each default list and off in the zenoh-pico preset. A window is made of its ask members (`ScoutMembers::asking`); with the switch the group socket joins after them (`listening_on_group`) and asks only when none does, so the fallback is decided where the group member is taken. Off, `bind_scout_group` and its plan (`Plan::unpinned`) are not compiled, and a window given no address has no member | with the switch: the group socket asks alone and listens beside an ask member; without it: a window opened on no address is empty and one on the loopback holds that ask socket alone (red if the group is joined without the switch); in either build a window of no member asks nobody; the ask plan is the IPv4 plan pinned to its address |
| SC5 (the rows) | `refactor(runtime-posix): Hold a scout window's members in fixed rows` | the members and the wait set in `BoundedVec` rows of the static policy, `MAX_SCOUT_INTERFACES` (default 10, zenoh-pico's `Z_MAX_NUM_SCOUT_INTERFACES`, a capacity of the runtime bound at the build) plus one for the group's socket with K1; an address past the bound opens no socket and is counted (`left_out`, a warning, as zenoh-pico warns); a lost member is dropped by moving the kept ones forward and popping the rest. The window asks the interfaces by a walk of the host's list where the system holds it (`walk_multicast_interface_addresses`, `FirstIpv4OfEach`), so it collects no addresses; the owned forms read through the same walk | a window of one more member than the bound keeps the first `MAX_SCOUT_INTERFACES` in order with their entries and counts one (red if a member past the bound is kept or not counted); a window opened on two addresses past the bound binds the bound's sockets and counts two (red if a socket it cannot keep is opened); the walk of the host's list answers what the owned table does |
| K2 | `feat(session-core): Switch a scout window's verdicts by capability` | the capability `scout-rx-verdicts` (implying nothing), the cargo feature of `wz-session-core`, `wz-capi-coop`, `wz-capi-pico` and `wz-capi-core`; `wz-runtime-tokio`'s `scouting-active` selects it, as the tokio engine lists and reads the verdicts. With it, unchanged. Without it `ScoutRxIgnored`, `classify_ignored_scout_rx`, the heap record's list and the per-verdict logs are not compiled, and `IgnoredCounts` is one count of the datagrams not taken, read by `total` as before | the window's conservation, each datagram not taken counted once, holds in both builds (`a_datagram_that_is_not_an_answer_is_named_and_the_window_goes_on` reads the total, the verdicts under the switch); the counts by verdict and their sum with it, one count without it; the window's rule `hello_advances_window` tested apart from the verdicts |
| CN3 (the delivery) | `refactor(capi-pico): Deliver both planes' listener events as one type` | an event names its plane (`ConnEvent`: a transport's or a link's, each as that plane's callback reads it), so one `Delivery` and one `Pending` serve both planes where each was instantiated for the transport event and again for the link event. The delivery holds the closure with its event's type left out (`EventCall`, erased at the door by `erase_transport_call` and `erase_link_call`, as `pubsub`'s `erase_sample_call` is) and its plane, and hands the closure an event of that plane alone | the replay tests over the one delivery, unchanged in what they assert; `a_delivery_hands_its_closure_the_events_of_its_plane_alone` (red if `Delivery::call` hands the closure an event of the other plane: the transport callback reads a link event and logs a line) |
| CN3 (the place) | `refactor(capi-pico): Lay both planes' listeners out in one place type` | one handle state (`ListenerState`) and one kept part (`Listener`: the delivery and the link filter, `None` for a transport listener) make one place type, `ListenerPlace`, which the pools of both kinds lay out (`object_slot`'s layouts, `process_pool`'s plan); one `place_listener` writes it, the pool kind read off the plane. `Listened`, `LetGo` and the second instantiation of the place's code (`hold_entity`, `kept_at`, `retire_entity`, `Slot::take_entity` and `fill_in_place` over the second pair) are gone | the place tests of the cooperative engine (`place_tests`: a listener of each plane holds a place of its session's own kind and gives it back), unchanged |
| CN3 (the table) | `refactor(capi-pico): Keep a hub's listeners of both planes in one table` | one `Table` under one lock: a row (`ListenerRow`: the entry and the replay's mark) for each listener each plane's limit admits, read as the plane's slice, so a row's place is its listener's place in the plane's told notes; ids come from the hub, so one `undeclare` takes a listener of either plane. One `declare`, `release_listener`, `fan` and `converge` over the plane, with `key_of_row` and `event_of_row` the one place a plane's key and event are made, and `Listener::hears` what a replay and a convergence tell | `a_row_a_replay_keeps_is_given_to_no_other_listener_until_it_ended` now over the plane's slice and the hub's `end_replay` (red if a free row ignores the replay's mark, or a replay's end frees the other plane's row); `undeclaring_a_listener_takes_no_listener_of_the_other_plane` (red if each plane numbers its listeners apart: the link listener's undeclare takes the transport listener); the rows tests of each plane, unchanged |
| CN1 (the row) | `refactor(session-core): Hold a face row's link ends as facts, not text` | `FaceLinkRow`'s `src` and `dst` texts became `ends: RowEnds`: the ends a driver lent (`Lent`: the kind, and each end an IP address or a name, `LentEnd`), a group member's (`Member`: the group's locator and the address the member's datagrams come from), or two locators a snapshot holds written (`Written`, the tokio engine's rows, read off `FaceSnapshot`). `FaceLinkRow::write_src` and `write_dst` write a locator with `link::write_locator` (now public, still the one writer) where the row is read; `member_end` is the one writer of a member's end, for its row and its snapshot (`GroupMemberLink`). The engine writes no locator into a row: `end_row`, `ends_row`, `udp_row`, `member_row` and `udp_text` are gone. The pico door writes each end once into the string it hands out (`ConnText::written`: on the stack, one allocation of the text's length) | `a_row_holds_the_ends_its_driver_lent_and_reads_as_their_locators` (red if a row writes another scheme, suffix or address than the driver's ends, or keeps an end's text rather than its address), `a_group_members_row_is_the_row_of_its_snapshot_held_in_place` now reads the member's address in the row, `a_member_end_is_written_whole` (the widest IPv6 end, and a UDP group's member written as no group's), `a_links_ends_are_written_where_they_are_handed_out` in the pico door (red if the door writes another scheme, none, or cuts a name past the row's bound); the snapshot, told-row and queue tests unchanged in what they assert |
| CN2 | `refactor(capi-pico): Write a session's group text once, at its open` | as planned: `GroupText`, pico's text of the endpoint the session joins its group by (`pico_group_endpoint_text`), is written by each open where it plans the join (the tokio engine's and the cooperative engine's, before the config it is read from goes), handed to `PicoSessionExt::new` and kept by the hub (`Connectivity::group`), which every door that hands out a member's link reads (`z_info_links`, a listener's events, its replay and its convergence). No row is read as pico's endpoint text again. The engine's row still carries the endpoint the group was joined by, which other ABIs' snapshots read (`GroupLink`) | `a_members_link_starts_at_the_text_the_open_wrote` (red if the door reads the group's text for a unicast link, or ignores it for a member, which then starts at the group's locator); `a_group_members_link_starts_at_the_joined_endpoint` and its raweth twin unchanged in what they assert, reading through `GroupText` as the open writes it |
| CN1 (the queue) | `refactor(capi-pico): Hold a replay's arrivals as keys, told from rows` | takes back CN3's queue growth by holding no event at all: a queue row is a change (`Held`: the row's key and whether it came), the same for either plane, and its event is written when it is told, from the row the engine keeps as it notes the listener told. `SessionEngine::tell_came` and `tell_went` answer that row (`Option<FaceLinkRow>`) where they answered whether to tell: the row as it stands, or as it was told it came, read from its tomb (the cooperative engine's face tomb, a group's member tomb, the port's `ToldLedger`). A held change owns nothing, so `Pending::release` and the events' release on a fold are gone | the replay tests of the delivery over held changes, unchanged in what they assert (a PUT and DEL that cancel, a reconnect told in order, a queue past its rows that converges once, holding allocates nothing); the engine's told tests now read the row a departure is told by (`a_told_face_that_goes_keeps_its_tomb_until_its_departure_is_told`, the second departure kept apart, `a_member_told_stays_as_its_tomb_until_its_departure_is_told`, `a_tombstone_stays_until_every_listener_told_it_came_was_told_it_left`: red if a departure is told of another row than the one it was told came as); a compile-time bound holds a queue row below two transport events |
| CN1 (the admission) | `refactor(runtime-coop): Bound a link's IP ends by its pair's bound alone` | what CN1 left owed (section 8). `ends_fit` refused an IP link whose locator would not fit `MAX_LOCATOR_LEN`, so that no face row spilled; a row now holds an IP end as its address, and the one reader left that holds an IP end's text in a bound is the pair of locators a link reports (`LinkEndpoints`), held in the link under `session-slot` (the slot profile's admin rows and stats labels read it) and a pair of `String`s otherwise. The pair states that bound (`LinkEndpoints::BOUND`: `Some(MAX_LOCATOR_LEN)` under `session-slot`, `None` otherwise) and `ends_fit` asks it (`ends_fit_within`), so a build without `session-slot` admits every IP link and a slot build refuses what its pair would. A FIFO's end, which a face's row holds as text (`LentEnd::Named`), keeps its rule (`StreamEnds::fit`). The pico door's `ConnText::written` reaches the heap past the bound for an IPv6 end with its scope under a bound below 62 bytes, as it does for a unix socket path; a handed-out link is an allocation of its own either way. No preset sets the bound below 62 (the default is 64), so no preset case's bytes move | `link::tests::a_pair_states_its_bound_exactly_when_it_holds_one` (red if a bound is stated for a pair of `String`s, which would have a link refused that no reader refuses, or none for a pair held in the link); `udp_link::tests::a_link_is_admitted_exactly_when_its_pairs_bound_holds_both_ends` over `ends_fit_within` with no bound, a bound one byte short of the widest IPv6 end and one that holds it, and `ends_fit` against the build's own `BOUND` (red where a short `MAX_LOCATOR_LEN` without `session-slot` refuses the widest IPv6 link, or a length is answered otherwise) |
| CN4 (the carrier) | `refactor(session-core): Hold a face's untold changes in its place` | the owner's ruling (2026-11-28): the third carrier, two slots a place ordered by a sequence. `face_plane::Untold<T>` holds at most a place's arrival and its departure untold, each stamped by the plane's session-wide order (`FacePlane::came`, `went`, under the engine's lock); a third change before a hand-out coalesces the arrival and departure of one face that were both untold (`[came A, went A] + came B` keeps `came B`; `[went A, came B] + went B` keeps `went A`), and the plane counts each coalesced pair (`FacePlane::coalesced`). The ring, its room, its overflow mark and `face_event_rows` are gone; the plane is watchers and the order. The cooperative engine holds one `Untold<FaceLinkRow>` in each face (`Face::untold`) and one `Untold<MulticastMember>` in each group member row; the hand-out (`CoopEngine::next_face_change` over `Core::take_face_change`) takes the lowest stamp across both under the core lock (not `live`, so the departures a session-ending step noted are still told) and tells it outside. A departed taken face's place is kept until its departure is told (`keep_departed`, `place_is_spent`) and is not given up for a face that comes (`give_up_a_departure` takes only a told one); a member row given up for a member that comes hands its untold changes to that member's row (`MemberRows::row_for`). An arrival is told by the face's row as its facts keep it, or by its departure's row when that is untold too | `face_plane::tests`: `a_place_tells_its_arrival_and_departure_in_order_and_of_the_face_they_were` (red if an arrival after a departure is read as the departed face), `a_third_change_coalesces_the_untold_pair_and_tells_the_last_state` (both shapes, red if the other pair is dropped or nothing is counted), `the_changes_of_several_places_are_told_in_the_order_they_were_held` (red if each place stamps apart), `nothing_owed_is_answered_with_no_lock_taken`; the watcher tests unchanged in what they assert; `session_state`'s two tests over `note_came` / `note_went`; `redial_heap::a_change_of_a_session_watched_after_its_open_is_held_and_told_with_nothing_allocated` (red if the watch or a change held and told allocates) |
| CN4 (the hub) | `refactor(capi-pico): Tell the hub each change as it is handed out` | the hub's reconciliation goes: `Told`, `catch_up`, `stands_as_told`, `same_ends`, `told_at` and the hub's told lock; `Connectivity::on_face_row(kind, row)` fans each row in pico's order and reads no standing row; `FaceLinkRow::lost_after` goes from the session core, the port's snapshot gathering and every row written; the connectivity watch keeps no reach of the engine (`HubWatch`), so the cooperative `EngineHandle` alias is the queryable's alone | `told_tests::the_told_rows_are_kept_once_per_key_within_their_places` and `rows_the_queue_lost_are_told_against_the_faces_that_stand` retire with what they test; `arrival_is_the_transport_then_the_link_and_departure_the_link_then_the_transport` and the replay tests unchanged in what they assert |
| CN4 (a fix) | `fix(capi-coop): Name a face's untold changes where every field is named` | the check in `Face::make_in` that names every field of a face named no `untold`, so a build with `connectivity` did not compile (E0027) | the builds with `connectivity` compile; nothing else changes |
| CN4 (the hand-out authority) | `refactor(session-core): Hand out a session's face changes one at a time` | I1 of the owner's second ruling (section 8): `FacePlane::hand_out` claims the plane's one hand-out (`Order::telling`, let go of as `Telling` drops, so a callback that unwinds lets it go) and takes the changes out through the owner's walk until none is owed, looking again once it lets go; `CoopEngine::hand_out` hands out through it | `face_plane::tests::one_hand_out_tells_at_a_time_and_tells_what_was_held_meanwhile`: a hand-out asked from inside a watcher's call tells nothing and the one under way tells the change held meanwhile, in order (red if `hand_out` does not claim the plane, or lets go without looking again) |
| CN4 (the limits) | `chore(config): Drop the face watch queue and told rows limits` | `MAX_FACE_WATCH_ROWS` and `MAX_CONNECTIVITY_TOLD_ROWS` and the assertion on the first are gone from `deploy/wz-config.toml` and `caps.rs`; the generated outputs wait for `wz_config.py --write` | none of their own: no code read them |
| CN4 (I2, the dial role) | `feat(session-core): Dial a lost link again once its departure is told` | the owner's ruling on the first exception: the `unicast_link` machine (`sources/session/unicast_link.scxml`) takes a lost link from `Up` to a new state `Departing` on `link.lost` (with `lose_link`), and from there to `Dialing` only on a new event `departure.told`; `link.close` closes it with nothing to let go of. The host (`link_life`) raises `departure.told` for a new input `LinkInput::DepartureTold`, marks the loss `Effects::departs`, and wakes the life `dial_look_ms` after each look while it departs. `carry` asks the owner after the loss (`LinkIo::departure`, no I/O, at the loss's time) and feeds the answer back, so an owner that holds no departure dials at once as before. A look at a face that holds no link reads it (`UnicastLink::read_departure` over `FaceRecord::owes_departure`, the cooperative face's `Face::untold`): `LinkSupervisor::read_face` in the round form, `DirectSlot::next_input` in the direct read. The generated machine (`out/wz-session-core/unicast_link_sm.rs`) is `scripts/regen-codegen.sh`'s | `link_life::tests`: `a_lost_link_dials_again_only_once_its_departure_is_told` (red if `link.lost` goes to `Dialing`, or a look reads a departure told while its place holds it), `the_carrier_asks_after_a_lost_links_departure_and_waits_while_it_is_held` (red if the carrier asks before the loss or dials while it is held), the loss tests updated to tell the departure; `faces::tests::a_face_whose_link_was_lost_reads_its_departure_told`; `tests::faces::a_watcher_is_told_of_the_face_lost_and_the_one_dialled_again` now reads the dial role's phase from inside the departure's callback (`Departing`; red where the loss dials at once) |
| CN4 (I2, the group rows) | `feat(capi-coop): Count a group's rows held for untold departures` | the second exception: a gone member's row that holds a change untold (`MemberRow::holds_untold`) is given to no member (`MemberRows::row_for` gives up only a tomb whose changes are all told, and carries nothing), and the group's admission counts those rows: the dispatcher takes a gauge of them (`multicast_dispatch::RowsHeld`, `MulticastDispatcher::set_rows_held`, in the round form through `MulticastSessionSeed::with_rows_held`, in the direct read through `GroupSessionSeed`) and admits a member only while the members that stand and the rows held are below its cap (`admits_another`, both in `ingest_join_qos` and in zenoh's order, `turn_away_at_capacity`). The member table publishes the gauge after each change that moves it (a loss, a hand-out, a rejoin's tombs, `MemberEvents::publish`) | `multicast_dispatch::tests::the_rows_a_host_keeps_for_departures_count_against_the_cap` (red if admission counts the members that stand alone); `told_tests::a_row_whose_departure_is_untold_is_given_to_no_member` (red if `row_for` gives up a row holding a change untold, or `rows_held` counts one that holds none); `a_member_admitted_to_full_rows_takes_the_oldest_tomb` unchanged |
| CN4 (no third change) | `refactor(session-core): Hold no third untold change in a face's place` | with I2 everywhere: `Untold::came` holds an arrival only in an empty place and `Untold::went` one departure, each a debug assertion of the owner's invariant; `first` and `take_first` read the arrival first, as it always is; the coalescing match arms, `Order::coalesced` and `FacePlane::coalesced` are gone | `face_plane::tests::an_arrival_beside_a_departure_untold_is_a_fault` and `a_second_departure_untold_is_a_fault` (`should_panic` under `debug_assertions`; red if a place takes the change); `a_place_tells_its_arrival_and_departure_in_order_and_of_the_face_they_were` now holds the next arrival only once the place is empty |
| D4 | `fix(capi-pico): Let a listener's callback undeclare its own listener` | design (d): `Delivery` keeps the word of the thread calling its closure (`calling`, written under `gate`) and a `retired` mark; `retire` from that thread marks the listener retired and returns, and the call lets the closure go as it returns, outside the gate; from any other thread it waits on the gate as before, so an undeclare returns after the last call and its `drop(context)` | `a_callback_that_undeclares_its_own_listener_returns` (engine-tokio): the telling thread returns within 10 s, the context is released once, nothing is heard after (red where `retire` takes the gate its own call holds: the thread never returns) |
| (c) | `feat(session-core): Count refusals the places held for departures made` | DEC2's (c): the face table counts a refusal in the plane when, without the places kept for departures untold, it had room (`Core::full_for_untold`, `FacePlane::refused_for_untold`, `FaceReports::refused_for_untold`, `SessionState::note_refused_for_untold`); a group's dispatcher judges a new member `Admits`, `Held` or `Full` (`admission`) and counts a `Held` refusal apart (`join_refusals_held`) in both orders of judgement | `face_plane::tests::a_face_refused_for_untold_departures_is_counted` (red if the plane counts none); `told::tests::a_table_is_full_for_its_untold_departures_only_when_they_fill_it` (red if every refusal of a table holding one is counted, or none); `multicast_dispatch::tests::the_rows_a_host_keeps_for_departures_count_against_the_cap` now reads the counts (red if a cap the standing members fill is counted as held) |
| (a) the pause | `feat(session-core): Pause a face hand-out while a history is read` | design (a)'s first step: the plane's order counts the changes taken (`taken`, a prefix of the stamps) and the histories being read (`histories`); `FacePlane::take_next` takes, under the owner's lock, nothing while a history is read (the plane stays owing) and settles the plane when the owner finds none; `begin_history` (under the owner's lock, answering the point the history starts after) and `end_history`; `hand_out` stops while paused. `Untold::announced` reads a place as the changes taken announced it (`Absent`, `As` the departure's face, `AsItStands`). The cooperative engine's take answers each change with its stamp (`Core::take_face_change`) through `take_next`; `settled` is gone | `face_plane::tests::a_place_reads_as_the_changes_taken_out_of_it_announced_it` (red if an untold arrival reads as standing or an untold departure as gone), `a_history_holds_the_hand_out_and_starts_after_what_was_taken` (red if a take does not wait for the history, or `taken` does not move); `nothing_owed_is_answered_with_no_lock_taken` settles through `take_next` |
| P9 (no watcher, no departure) | `refactor(session-core): Hold no departure in a build with no watcher` | the coordinator's P9 finding on 4c3723c6d8: the D12 pico client, which has no connectivity, grew by 733 B (sessions 60,586 -> 61,001, driver 23,477 -> 23,630) for I2's machinery, which it never uses. The session core's capability `face-departures` (on by default, named by `wz-capi-coop`'s and `wz-runtime-coop`'s `connectivity` and forwarded by `wz-session-mcu`'s feature of the same name) now carries all of it: the `Departing` wait (`UnicastLink::lost` raises `link.lost`), `Effects::departs` and the carrier's ask, `LinkIo::departure` (provided, told at once; the cooperative engine's two owners answer from the place under `connectivity`), `UnicastLink::read_departure`, `FaceRecord::owes_departure` and `read_departure` (provided, under the runtime's `connectivity`), and the group admission's `RowsHeld`, `Admission::Held`, `set_rows_held`, `join_refusals_held` and `MulticastSessionSeed::with_rows_held`. Without it a lost link is dialled again at once by the new transition `link.redial` (Up to Dialing with `lose_link`, `sources/session/unicast_link.scxml`), so `Departing` is never entered and its arms answer nothing; a face that holds no link reads only the time; the group admits by the members that stand. The machine is to be regenerated (`scripts/regen-codegen.sh`, the main session's). Expected: the no-connectivity cases back to main's figure before cs3 or below it (the carrier's departure branch, the look's read and the admission's held branch are not compiled; the machine keeps one transition more and its unreachable state) | `link_life`: `a_lost_link_is_dialled_again_at_once_where_no_departure_is_held` (without the capability; red if a loss waits in `Departing`), the departure tests under it unchanged, and the shared tests through `redial_of` (the departure told where held, the loss itself where not), so each runs in both builds; `multicast_dispatch::the_rows_a_host_keeps_for_departures_count_against_the_cap` under it; the runtime's `backing_off` walks past a departure only where the life waits for one, and `a_face_whose_link_was_lost_reads_its_departure_told` runs under `connectivity` |
| (a) the numbers | `refactor(session-core): Tell each face row by the number of its change` | design (a)'s step 2: a row told to a watcher carries the number of its change (`NumberedRow { at, row }`, `FaceRowSink = FaceWatcher<NumberedRow>`); the plane's hand-out numbers each row by the stamp its take answers, and the port's gathering of rows reads the row alone | `face_plane::tests::one_hand_out_tells_at_a_time_and_tells_what_was_held_meanwhile` now reads the numbers (red if a row is told by another number than its change's) |
| (a) the contract | `refactor(capi-port): Read a history of the faces where a change is taken` | step 3: `SessionEngine::begin_face_history` (the number a watcher starts at, answered in the engine's span in which no change is taken out, with the watcher registered in it), `announced_face_link_at` and `end_face_history`. The cooperative engine answers from its places (`Untold::announced`, a group's `MemberRows::announced`), keeping nothing beside them; the tokio engines, which tell snapshots outside their lock, through one record of the faces as last told (`wz_capi_port::face_record::FaceRecord`), the one teller of their changes, which numbers them and tells a change only when it changes the faces as told | `face_record::tests` (3): a change told once by its number and only when it changes the faces; a history reads the faces as told while the record holds the telling, and the rest is told after it; a history begun first reads the faces that stand |
| (a) the hub, its tests first | `test(capi-pico): Hold a listener's history to the changes held untold` | D1, D2 and D3 reproduced against the hub as it stood, and K3's test, before the hub changed: real sessions of the cooperative engine over the loopback, the hand-out held by a history the test begins (`history_tests`) | red at that commit for D1 to D3 (D1: the arrival told twice; D2: a departure told of a face never told came; D3: the face gone between two rows missing from the history), green after the next; K3 green at both (it pins the property) |
| (a) the hub | `feat(capi-pico): Read a listener's history as the changes announced it` | step 4: a listener row keeps `since`, the number the engine starts it at; `declare` registers every listener inside `begin_face_history` (a full plane hands its entry back to be let go of after `end_face_history`, as a place given back takes the session's lock), walks `announced_face_link_at` calling the closure with no lock held, then ends the history; `fan` tells a listener a change only when its number is at `since` or past. The replay queue (`Held`, `Replay`, `REPLAY_ROWS`), `deliver`, `finish_replay`, `converge`, `told`, `key_of_row`, `end_replay` and `ListenerRow::replaying` are gone | `tests::a_listener_is_told_the_changes_numbered_from_its_start` (red if `fan` ignores `since`); `history_tests` green; the six replay tests retired with what they tested |
| (a) what goes | `refactor(capi-port): Keep no note of what a listener's history told` | step 5: the told notes are gone: `FaceTold`, its tombs, `face_went` and the departed place kept for a second tomb (`Registry::keep_place`), `give_up_a_departure`; a group's `ToldBits` and tombs (a gone member's row is kept only while a change of it is untold, `keep_untold_of` on a rejoin, and a full table refuses a member); `SessionEngine::told_ledger`, `tell_came`, `tell_went`, `first_told_gone`, `forget_told`; the port's `told` module (`ToldKey`, `ToldBits`, `ToldLedger`; the plane enum is the hub's own, `ListenerPlane`); `MAX_CONNECTIVITY_REPLAY_EVENTS` (`deploy/wz-config.toml`, `caps.rs`; the generated outputs are `wz_config.py --write`'s). A taken face whose link went keeps its place, departed (`Face::departed`), exactly while its departure is untold | `group::told_tests`: `a_member_past_full_rows_is_refused`, `a_rejoin_keeps_the_rows_whose_changes_are_untold` (red if `keep_untold_of` copies nothing or every row), `a_row_whose_departure_is_untold_is_given_to_no_member` unchanged; `registry::a_kept_place_is_taken_by_no_face_until_it_is_freed` over two departed faces; the engine's told tests retired with what they tested; `redial_heap` tells each change by its stamp |
| (a) the tests' layer | `test(capi-pico): Read a history's verdicts off the events proving them` | the owner's rule (`docs/deterministic-tests.md`, section 4) for these system-layer tests: each verdict is read once a listener of the other plane, declared first, was told the change, which it is told after the listener under test (an arrival is the transport then the link, a departure the link then the transport); a wait is for a state the step before brought about, guarded by `STALL` alone; D3 fails on what was told, not on a deadline. They stay on the host's loopback: a pico-side twin of the simulated world (`wz-capi-coop/src/tests/sim.rs`) is owed | as the hub's tests first, by assertion |
| step 5's field list | `fix(capi-coop): Name a face's departed mark in its field list` | `Face::make_in`'s list of every field (the guard that no field is left unwritten) still named `told`, which step 5 took out of the face, and left out `departed`, which it put in its place: E0026 and E0027 in every build with `connectivity` | the list itself, which fails to compile when it misses a field |
| P9 (the machine) | `refactor(session-core): Carry no departure state in a no-watcher build` | the main session's ruling on the P9 residue: the no-watcher build carries none of I2. SCE's ADR 0057 (`sce:requires`, at the pinned `vendor/sce`, already used by `session_fsm_unicast.scxml` and `clock_quality.scxml`) gates a state or a transition on a feature of the crate that compiles the machine, so `unicast_link.scxml` imports the session core's feature model and puts `Departing` (with its `departure.told` and `link.close`) under `face-departures`; the choice in `Up` is two transitions on `link.lost`, the gated one to `Departing` first and the ungated one to `Dialing` after it (document order, as `clock_quality` writes its `sync.lost`), so `link.redial` is gone and the host raises `link.lost` in both builds (`UnicastLink::lost` readies row 0 first where no departure is held, the entry of `Dialing` dialling it). The generated enums follow (ADR 0057 section 4: `DepartureTold` exists only with the feature, `LinkLost` in both), and so do the host's: `LinkPhase::Departing` and `LinkInput::DepartureTold` are under `face-departures`, the two arms that answered nothing for a state never entered are gone, and `DirectSlot::departure_of` is under `connectivity` (its caller reads only the time without it). A crate other than the session core cannot read `face-departures` in a `cfg` (cargo unifies it from any dependent), so the one exhaustive match over `LinkPhase` outside it (`Core::links_settle`) takes a wildcard for the dial, the handshake, the stand-by and the departure; every other use there is under a feature that implies `face-departures` (`connectivity` of `wz-capi-coop` and of `wz-runtime-coop`). `sources/features/wz-session-core.scxml` gains `face-departures`, the line `scripts/lib/sce_feature_model.py` writes from the manifest (it was stale since P9). The machine is regenerated by the main session (`scripts/regen-codegen.sh`); until then the session core does not compile. Expected on D12 (no `connectivity`): smaller by the machine's state, its two transitions and the redial transition's place in the tables, with their candidate cells, entry steps and name strings, an estimate of the order of 100 B, not measured; receive Ir untouched | `link_life::tests::a_lost_link_is_dialled_again_at_once_where_no_departure_is_held` (without the feature) now loses a link that came up over the second endpoint: red if the ungated `link.lost` leads anywhere but `Dialing`, or if `UnicastLink::lost` does not ready row 0 (the dial would name row 1); the feature's departure tests unchanged; the runtime's `backing_off` tells the departure under `connectivity` alone |
| step 5's dead face builder | `fix(capi-coop): Build a face in its place only where a face is added` | `Face::make_in`'s one caller adds a face taken beside the dial role's (`faces_added`, under `listen`); its impl block was under `any(listen, connectivity)` from a caller step 5 took out, so a `connectivity` build without `listen` had it unused (`dead_code` under `-D warnings`). Gated by its caller's `cfg` | clippy of `wz-capi-coop` with `connectivity` alone |

## 8. What waits, and why

- **SC5, the members' fixed storage**, landed (section 7): `MAX_SCOUT_INTERFACES` is a limit of
  `deploy/wz-config.toml`, its generated outputs written by `scripts/lib/wz_config.py --write`,
  which this lane does not run.
- **SC7: its premise is false on the measured cases.** `z_hello_clone` boxes a `HelloState` with a
  `StringArrayState` of `String`s only in a library without the process pools, which is the tokio
  engine's without `object-pool` (`crates/wz-capi-pico/build.rs`). Every cooperative library has
  the pools, and there an owned hello is already one block of its own, `KeptHello` (the hello, its
  array, the views and the locator text) in a slot of the pool of kept hellos. The 1,752 bytes read
  in section 1 are that block's copy (`KeptHello::write_at`) and the pool's slot code, not a
  boxed array. What remains of the step is a smaller copy: a kept hello holding a `HelloRow` (its
  `ends` and `text`, which a row already holds) and making its views from it, so the text and
  its bounds have one layout; to be measured before it is planned.
- **SC6 waits on `lang-rt.md` L2**, owned by another lane. What it needs from L2: a reader in
  `wz-session-core`, beside `locator_grammar`, of a socket address's text (`IPV4:PORT` and
  `[IPV6]:PORT`, the bracketed form `parse_multicast_locator` documents and tests) answering
  `(IpAddr, u16)` or `SocketAddr`, refusing what `SocketAddr::from_str` refuses (an unbracketed
  IPv6 address with a port, a missing port). With it, `parse_multicast_locator` reads `rest` with
  that reader in place of `rest.parse::<SocketAddr>()`, its tests unchanged
  (`the_multicast_locator_grammar_is_exact`), and a scout links no `core::net` reader.
- **CN3** landed (section 7) in three steps, the delivery, the place and the table, each built
  on the last. Its one residue, a queue row sized by the link event (about 64 bytes a row more for
  a transport listener's place), is taken back by CN1's queue step, and more: a queue row is now a
  key and a direction, 40 bytes on a 64-bit target where a row held 136 (an estimate from the
  types' sizes: `ToldKey` 32, the link event 96 and its tag, the key), so each listener's place,
  of either plane, holds about 768 bytes less at the default `MAX_CONNECTIVITY_REPLAY_EVENTS` of
  8, in a build with `connectivity`. The receive path is not touched: no step of CN3 or CN1 is
  on the way a message takes.
- **CN1 and CN2** landed (section 7). What each is expected to read, for the cells of section 6
  to confirm: text falls by the engine's locator writing into a row (`end_row`'s two writes and
  its `FixedText`, `push_socket_addr` for a member's `udp_row`, the raweth member's text at
  every member row) and by `PicoEndpoint::read` and its `String` at every member's link handed
  out; the door's `ConnText::written` and `write_locator` are the write that stays, once. Two
  residues, stated rather than hidden: a row's ends are a little larger than its two texts were
  (`RowEnds`'s `Lent` holds a kind beside two ends of a name's size, about 8 bytes a row on a
  64-bit target, an estimate), which the face watch's queue, each face's kept row and the hub's
  told rows each hold; and the hub keeps the group's text (one `GroupRowText` a session with
  `connectivity`). The admission rule CN1 left owed, `ends_fit`'s bound, is narrowed to the one
  reader that holds an IP end's text in a bound (section 7, CN1 (the admission)).
- **CN4: the owner's ruling (2026-11-28, second form, superseding the first and main's
  correction that a new face take a departed place at once)**: two slots a place, a session-wide
  monotonic sequence, and **no reuse of a departed place until its departure is handed out**. The
  reason, as the owner gave it: the connectivity listener's contract is events, not state
  (zenoh-pico tells every transition), so the carrier must lose and merge none. Two invariants
  carry it. **I1**: every change gets a number of one session-wide monotonic sequence, the
  hand-out tells in that order, and one hand-out authority tells at a time. **I2**: a departed
  place is not reused until its departure is told (the epoch-reclamation principle). Under I2 a
  place holds at most one arrival and one departure untold, so two slots suffice by structure,
  nothing coalesces, nothing is lost, and each place's events are told once, in order.
  - **I1 landed** (section 7, the hand-out authority): `FacePlane::hand_out` claims the plane's one
    hand-out (`Order::telling`, under the plane's order lock); a caller that finds it held tells
    nothing, and the holder looks again after it lets go, so a change held while it told is not
    left owed. The hand-out under way before this step was one per delivering thread
    (`Deliveries::within` lets a thread deliver beside the owner with `threads`), so two threads
    could tell changes out of stamp order.
  - **I2 holds for a taken face** since the carrier's first step, which this ruling restores after
    main's correction was not landed: a departed taken face keeps its place (registry `KEPT`) until
    its departure is taken out (`keep_departed`, `place_is_spent`), and `give_up_a_departure`
    gives up only a place whose departure was told.
  - **I2 now holds everywhere** (the owner's ruling on the two places where its premise was
    false, section 7 rows CN4 (I2, the dial role) c0fa694eb3, (I2, the group rows) 8d1720b2cf
    and (no third change)):
    1. *The dial role's place* (place 0, the only place of a session that only dials, which is the
       zenoh-pico client case) was reused by its own redial. The link life now waits for the
       place's departure to be handed out before it dials again, as it waits for `NodeFree` when
       it stands by: `unicast_link` gains the state `Departing` (`Up` --`link.lost`-->
       `Departing` --`departure.told`--> `Dialing`), and both engine forms read the departure
       told at a look of a face that holds no link. A session with nothing watching its faces
       holds no departure, so the carrier dials at once, as before. What it costs: with a watcher,
       the redial waits for the hand-out after the step that lost the link and for the next look,
       which comes `dial_look_ms` (1 ms) after the loss and after each look while the departure
       is held (a slow callback of the hand-out on another thread delays the redial by its own
       length, at that look rate).
    2. *A group's member rows*: a row that holds a change untold is no longer given up for a
       member that comes, and the group's admission counts those rows beside the members that
       stand (`RowsHeld`, read by the dispatcher at each new member's admission), so a member is
       turned away at the cap as a full group turns one away.
    With both, a place holds at most one arrival and one departure untold by structure:
    `Untold::came` and `went` find their slot empty, the coalescing path and its count are gone,
    and a third change is a debug assertion of the owner's fault.
  - **Stated cost of I2**: a slow callback keeps departed places unavailable, so a face that comes
    waits or is refused at the limit. How the limit counts: `max_faces` counts every place a face
    holds beside the dial role's, a departed place kept for its tomb or for its departure untold
    among them (`faces_full` over `LinkSupervisor::held`); a tomb place is given up for a face that
    comes (its replaying listeners then not told), a place whose departure is untold is not, so a
    face that comes to a table full of untold departures is refused, as zenoh-pico's listener
    refuses one past `Z_LISTEN_MAX_CONNECTION_NB`. A group's rows count the same way: the members
    that stand and the rows held for untold changes are below the group's cap
    (`transport/multicast/max_sessions`, at most `MAX_GROUP_MEMBERS`), or the member is turned
    away; tombs held only for replaying listeners are given up for it, as a face's are.
  - **The two limits are removed** (section 7): `MAX_FACE_WATCH_ROWS` and
    `MAX_CONNECTIVITY_TOLD_ROWS` are gone from `deploy/wz-config.toml` and `caps.rs`; the generated
    outputs (`caps_generated.rs`, `caps_binding_generated.rs`, `limits_generated.rs`,
    `items_generated.rs`, `statement_vectors.json`, `deploy/Kconfig.limits`) are rewritten by
    `scripts/lib/wz_config.py --write`, which this lane does not run, and the store's prose that
    names `MAX_CONNECTIVITY_TOLD_ROWS` is the main session's.
  - **Bytes expected** (`pico-api-coop-nostd`, to read in section 6's cells): text falls by the
    hub's `catch_up`, `stands_as_told`, `Told::came` / `went` / `holds_face_of` and the ring's
    `happened` / `next_event` / overflow arm, and grows by the hand-out's walk
    (`take_face_change`, `MemberRows::take_untold`) and the claim of the hand-out (two takes of the
    order lock a hand-out that tells, none for one that finds nothing owed); RAM falls by the hub's
    told rows and the ring (two rows a face, at most 16), and grows by two stamps and a departed
    row in each face and two stamps and a member in each group member row. Receive instructions
    unchanged: no step is on a message's path.
- **K1 and K2** landed (section 7). K3 is no switch (DEC2 below).
- **DEC2 (owner-delegated to main, 2026-11-28)**, on the formal model's findings
  (`docs/c-abi-migration/conn-events-model.md`, defects D1 to D4, designs (a) to (d)):
  - *(c), every place held*: an accepted link or a group member that finds every place held by a
    departure untold is refused; only the dial role waits, for its own place (`Departing`). No
    place is reserved beside `max_faces` or the group's cap: that would be memory the bound does
    not show. The refusals the held places make are counted apart: the face table's in the plane
    (`FacePlane::refused_for_untold`, read by `refusals_held`; `Core::faces_full` asks
    `full_for_untold`), a group's in its dispatcher (`join_refusals_held`, the part of
    `join_refusals` the rows held made). Landed (section 7, (c)).
  - *K3, one structure: the on form, no switch.* After design (a) the two forms differ only in
    where the history callback runs. The owner accepts one form as an explicit exception to the
    2026-11-27 principle (behaviour zenoh-pico lacks is a switch off in the zenoh-pico preset),
    for two reasons. (i) The off form wz would build deadlocks a history callback that reads the
    connection list on itself, since wz's read of the face table is not re-entrant. (ii)
    zenoh-pico's own off form does not deadlock on one thread (its peer and transport locks are
    recursive: `include/zenoh-pico/transport/transport.h:180`,
    `include/zenoh-pico/session/utils.h:61`), but it inverts a lock order: the replay holds the
    peer lock alone (`src/api/connectivity.c:313`, `:522`) while `z_info_transports` takes the
    transport lock and then the peer lock (`src/api/api.c:1076`, `:1079`), so a replay callback
    that reads the list and another thread that reads it can wait on each other. wz does not copy
    either hazard. The sequence a listener is told equals zenoh-pico's, so the contract holds;
    there is no `connectivity-unlocked-replay` capability and the off form is gone.
  - *The observable difference from zenoh-pico, in one line*: a history callback runs on the
    registering thread, before `z_declare_*_listener` returns, outside every lock of the engine,
    so it may read the connection list and completes; zenoh-pico's runs under its peer lock. The
    test that pins it (a history callback that reads the connection list completes) lands with
    design (a)'s hub step.
  - *I2's two exceptions* are resolved: the dial role's place by c0fa694eb3 and the group rows by
    8d1720b2cf (above).
  - *The defects*: D4 is fixed (section 7, D4); D1, D2 and D3 by design (a), landed in five steps
    (section 7, (a) the pause, the numbers, the contract, the hub, what goes): a listener is
    registered in the engine's span in which no change is taken out, starting at the number of the
    next change, its history is the faces as the changes before it announced them, read while the
    hand-out waits, and it is told each change numbered from its start, once. What K3's off form
    would have been is gone with the replay: a history callback runs with no lock of the engine
    held (`history_tests::a_history_callback_that_reads_the_transports_completes`).
  - *P9 closed* (the build with no watcher): the machine's `Departing` state and its
    `departure.told` are under `face-departures` in `unicast_link.scxml` (SCE's ADR 0057), the one
    event `link.lost` takes `Up` to `Departing` where the feature holds and to `Dialing` where it
    does not, and `LinkPhase::Departing`, `LinkInput::DepartureTold` and
    `DirectSlot::departure_of` follow the feature (section 7, "P9 (the machine)"). What a crate
    outside the session core cannot gate is one wildcard arm (`Core::links_settle`), which compiles
    to the arm it replaced. The pico-side twin of the simulated world the four history tests are
    owed is recorded in `docs/deterministic-tests.md` (section 6, the det-world lane's table).

## 9. A model of the face hand-out, for the formal-verification track

What a TLA+ model of CN4's carrier needs from the engine, stated as the code holds it; the
cooperative engine in both forms (`wz_round`, where each link runs as a task of the session's
set, and the direct read, where a read steps each face where it lies).

- **State.** `places`: each face place (`Face::untold`, `engine.rs`) and each group member row
  (`MemberRow::untold`, `engine/group.rs`), each an `Untold` of two slots, `came` (a number) and
  `went` (a number and the row it went as). `next`: the sequence (`Order::next`, `face_plane.rs`).
  `owed`: whether a change may be held (`Order::owed`). `telling`: the hand-out authority
  (`Order::telling`). `held`: whether a place is held, by a face, a tomb or an untold departure
  (the registry's marks, `engine/registry/held.rs`; a group's rows).
- **Where a change is recorded and numbered.** Under the engine's core lock (`CoreLock`), with
  the plane's order lock taken inside it: an arrival at `Core::bring_up_with` (`note_came`), a
  departure at `Core::lose_face_link` (`note_went`, before the face's facts go), a member's at
  the group's dispatch (`MemberEvents::came`, `went`). Each takes `next` and sets `owed`.
- **The hand-out point.** `CoopEngine::deliver` -> `hand_out_entered` -> `hand_out` ->
  `FacePlane::hand_out`, called after a step in both forms with no lock held. Each change is taken
  out under the core lock (`next_face_change` -> `Core::take_face_change`, the lowest number over
  every place) and told to the watchers after it. The authority: `Telling::claim` sets `telling`
  under the order lock; a nested delivery (a callback that steps the session) does not hand out
  (`Deliveries::within` answers `false`), and with `threads` a second thread's delivery finds
  `telling` set and returns; the holder loops while `owed` after letting go.
- **Where a place is released for reuse.** A taken face's: `Core::let_go_if_spent` ->
  `let_go_departed` (face table `drop_face`, registry `free_kept`), reached when its departure is
  taken out (`take_first_untold`) or its last replaying listener is told (`tell_went`,
  `forget_told`). A member row: `MemberRows::take_untold` drops a spent row; `row_for` gives up a
  gone row only when it holds nothing untold, and the group admits a member only while the rows
  standing and held untold are below its cap (`RowsHeld`). The dial role's place: never released;
  its life dials again only after its departure is taken out (`Departing`, `departure.told`), so
  `bring_up_with` holds the next arrival in an empty place.
- **I1** (order): for every two changes `a`, `b` told to a watcher, `a` is told before `b` iff
  `num(a) < num(b)`; and `telling` is held by at most one caller at a time. Liveness: `owed` and
  no holder of `telling` lead to a hand-out.
- **I2** (no reuse): for every place `p`, `p.went /= None => no arrival is recorded at p`, and `p`
  is not released while `p.went /= None`. With I2, `Untold::came` and `Untold::went` always find
  their slot empty, so the model can check that a place never holds a third change as an
  invariant (the code asserts it, `Untold::came` and `went`).
- **Several changes a step.** "One change per engine step" does not hold: a group that ends or
  leaves records every member's departure in one step (`GroupFace::take_outcome`), a round of
  tasks reports what each ready task changed, and a face brought up whose first turn ends its link
  records its arrival and its departure in one step. The sequence already covers it: each change
  is numbered on its own, consecutively within the step and under the same core lock, and the
  hand-out tells them one at a time in number order, so nothing depends on one change a step
  (the formal track's request R2: `Step` takes a nonempty set of changes).
- **A history** (design (a)). `taken`: how many changes were taken out, a prefix of the numbers.
  `histories`: the histories being read; while it is above zero no change is taken
  (`FacePlane::take_next`), the plane stays owing, and the history's end hands out. A listener
  registered in one span of the core lock (`begin_history`) starts after `taken`, and its history
  is each place's announced state (`Untold::announced`), which stays fixed while no change is
  taken out.

# One session of the pico C ABI in several multicast groups

Status: reference, 2026-12-17.

Without this extension a session of the pico C ABI joins one multicast group: the group its listen
locator names, as zenoh-pico 1.10.2 holds one transport a session (`zn->_tp`). Both engines already hold several
groups a session, each a face beside the unicast links (`crates/wz-capi-coop/src/engine/group.rs`
module header; `CoopConfig::groups` in `crates/wz-capi-coop/src/engine.rs`; the group faces of
`crates/wz-capi-core/src/faces/multicast.rs`). This note fixes how a pico program states several
groups, how it names each link so that other doors can refer to it, the options a group takes, how
the two engines map it, and the tests (`crates/wz-capi-pico/src/session_groups.rs`). An extension past the preset: a build of
the zenoh-pico preset carries none of it.

## 1. The shape

### 1.1 C

```c
typedef struct zext_group_options_t {
  size_t   struct_size;  /* sizeof(zext_group_options_t) as the program's header
                            declares it: {.struct_size = sizeof o} */
  uint8_t  loopback;     /* ZEXT_GROUP_LOOPBACK_SESSION (0): the session's policy;
                            _OS_DEFAULT, _ON, _OFF: the multicast-loopback values */
  uint16_t members;      /* 0: the session's MAX_GROUP_MEMBERS */
  uint16_t batch_bytes;  /* 0: the session's multicast batch */
} zext_group_options_t;

/* Join the group locator names, beside what the config's keys open. */
z_result_t zext_config_group(z_loaned_config_t *config, const char *id,
                             const char *locator,
                             const zext_group_options_t *options);

/* Name a link the config's keys or document open: role "connect" (the dial
 * role; endpoint NULL) or "listen" (endpoint: one entry of the listen list,
 * written as the config writes it). */
z_result_t zext_config_link_name(z_loaned_config_t *config, const char *role,
                                 const char *endpoint, const char *id);
```

`zext_config_group` adds one group row to the config. `locator` is a group locator as the listen key
takes one (`udp/<group>:<port>#iface=...`, with the keys `crates/wz-session-core/src/group_locator.rs`
reads, or a `reth/` group in a build with the raweth transport). `id` is the row's name (section 2)
or NULL for an unnamed row; `options` NULL states no option. A row whose id another
row of the config has replaces that row in place (its position, and so its slot, is kept), as a
second `zp_config_insert` of a key replaces the first. Repeated `zp_config_insert` of
`Z_CONFIG_LISTEN_KEY` is NOT the door: in zenoh-pico a second insert replaces the first, and a
program written for the preset that does so must keep that meaning.

The options struct is born with the extensible-struct rule of `docs/design/zext-abi-extensibility.md`
(branch `zext-abi-1201`, section 1, as it landed there): its first member is `struct_size`, which the
program sets to `sizeof` of the struct as its header declares it (`{.struct_size = sizeof o}`, the
rest zeroed), and the library reads it through `crate::sized_in::read_in`
(`crates/wz-capi-pico/src/sized_in.rs`). Every member's zero is its default, so a member a newer
library adds reads as "not stated" from a program built before it; `struct_size` is the base.
`zext_group_options_default` follows main's rule for every sized struct's default
(`crates/wz-capi-pico/src/sized_options.rs`): it writes each member's default no further than the
`struct_size` the program set, so a program built against an older header gets no byte past its
struct. Every default is the member's zero, so a zeroed struct with its size states the same.

Codes: `Z_ERR_NULL` for a NULL config or locator; `Z_EINVAL` for text that is not UTF-8, a locator
that is no group locator, a locator past `MAX_GROUP_ENDPOINT_LEN`, an id outside the name rule, an option outside its range (section 3, a member cap of 0 among them), a
reserved byte set, or an options `struct_size` below its base (the check of an id against the
config's link names lands with `zext_config_link_name`, section 2); `ZEXT_ERR_UNSUPPORTED` for an options
`struct_size` past the library's whose bytes past it are not all
zero (a member this library does not have was set); `Z_ERR_CONFIG_FAILED_INSERT` when the config holds as many
rows as the build's `MAX_SESSION_GROUPS` or has no room left for the row's text, and `id` replaces none. How
many groups a session joins is judged at the open, against the session's `MAX_SESSION_GROUPS`
(section 2). A refused call leaves the config as it was.

### 1.2 The config document

```json5
{
  mode: "peer",
  listen: { endpoints: ["udp/224.0.0.224:7447#iface=eth0",
                        "udp/239.10.0.1:7450#iface=eth1"] },
  zext: {
    groups: [
      { id: "cell", endpoint: "udp/239.10.0.2:7451#iface=eth1",
        loopback: "off", members: 8, batch_bytes: 1024 },
    ],
    link_names: { connect: "uplink",
                  listen: { "udp/224.0.0.224:7447#iface=eth0": "site" } },
    limits: { MAX_SESSION_GROUPS: 2 },
  },
}
```

- `listen/endpoints` (for the session's mode, in the list or the by-mode form the document
  reader of `crates/wz-capi-pico/src/config_members.rs` reads) may name several groups beside at
  most one unicast locator, where a build without the capability takes one locator. The listen key
  takes the unicast locator, else the first group (a group being what pico's listen joins: `udp/`
  with `#iface=`, or `reth/`), and each other group becomes an unnamed group row of the document,
  in list order, judged as a `zext/groups` row is; two unicast locators are refused. A row equal to
  the group the key names when the session opens is joined once, as the key's. This is the meaning zenoh gives the
  same document: its transport manager opens a multicast transport for each multicast listen
  endpoint (`zenoh-transport` 1.10.2, `src/manager.rs` @ `pub async fn add_listener(`), so a
  zenoh-c document that lists two groups opens two here too. `connect/endpoints` stays at most one:
  zenoh refuses a multicast connect endpoint ("Forbidden multicast endpoint in connect list!",
  `src/net/runtime/orchestrator.rs` @ `spawn_peer_connector`). A runtime's document states no row
  of a session: it refuses `zext/groups` and steps over `listen`.
- `zext/groups` is an array of rows, each the C door's arguments as members: `endpoint` (required),
  `id`, `loopback` (`"session"`, `"os-default"`, `"on"`, `"off"`), `members`, `batch_bytes`.
  Any other member name in a row is refused, as rule 2 of that note refuses one.
- `zext/link_names` names links as the C door does: `connect`, an id; `listen`, an object of listen
  entries (written as the list writes them) to ids.

Layering is the zext layer's (order-free): the door's rows over the document's, a door row with a
document row's id replacing it in place, a second document replacing the document's rows. Rule 4
(all or nothing) holds: a document whose rows break a rule of this note writes nothing.

### 1.3 What a session opens

The groups of a session are, in this order: the group the listen key names (when it names one),
the document's `zext/groups` rows in order (a door row of one's id in its place), then the group
entries of its `listen/endpoints` but the key's, then the door's other rows in call order. A group
named twice among them is refused at the open with `Z_ERR_CONFIG_INVALID_VALUE`. The rows never change what the keys open: a connect locator beside a listened
group is dialled beside it, as zenoh's peer dials it (`crates/wz-capi-pico/src/session.rs`,
`judged_endpoints`), where zenoh-pico answers success and dials nothing; a session that dials or listens unicast joins its rows beside those links. A
pico session does not forward between its groups, as it forwards between none of its links.

## 2. Names and link slots (to agree with the per-entity link selection lane)

**The name rule.** 1 to 31 bytes of ASCII letters, digits, `_` and `-`, the first a letter;
compared byte for byte. One name space a session: the names of its group rows and of the links
`zext_config_link_name` names are unique among themselves, checked at the door against what the
config holds and at the open over the composed set (a name stated twice by two layers is the
replacement of section 1.2, not a clash). A name is local: it is not sent on any wire, so two nodes may use the same names.
Unnamed links have slots and no name; the doors that take a set of links take names, so an
unnamed link is reached only by the doors that take no set.

**Slots.** A name stands for a `wz_session_core::link_restriction::LinkSlot`, so one set of an
entity names unicast links and groups alike, as `LinkRestriction` holds them. `LINK_SLOTS` stays 64
(the set is one machine word and `FaceLink` one byte); the space is split by kind so that a slot's
number says what it is, and the numbering of one kind never moves with the count of the other:

| slots | link | engine's derivation |
|---|---|---|
| `DIAL_SLOTS`, 0 to 15 | connect row `r`, slot `r` | the row the link reached |
| `LISTENER_SLOTS`, 16 to 23 | listener row `r`, slot `16 + r` | the listener's row |
| `GROUP_SLOTS`, 24 to 31 | group `k` of the session's groups (section 1.3), slot `24 + k` | the group's row |

The ranges are fixed (`link_restriction.rs`), part of the C ABI; 32 to 63 are the slots a table of
peers gives nodes (`docs/design/entity-link-sets.md` section 3.1).

A listener's row `r` is its place among the unicast entries of the listen list in the order the
config writes them, not the order the binds finish in: the tokio engine numbers its listeners so
already (`ListenLeg::index`, `crates/wz-capi-core/src/drive.rs`, "The place it was STATED at"), and
its open takes the group entries out of the list before it numbers the rest
(`crates/wz-capi-core/src/open_plan.rs`, `group_endpoints`). Group entries of the listen list take
group slots, so a list that mixes the two kinds numbers each kind on its own. A pico session has one
listener, row 0, slot 16. A listener past row 7 has no slot.

**Naming a listen entry: by its text, not its row number.** `zext_config_link_name(config,
"listen", endpoint, id)` takes the entry as the config writes it, and the open turns it into the
entry's row and so its slot (`16 + r` for a listener, the group's slot for a group entry). Reasons:
the text names the link it means, so a list reordered in a file keeps each name on its link, where a
row number is a second numbering the program must keep in step with a list it may write elsewhere;
the text needs no rule for which entries a row counts in a list that mixes listeners and groups; and
the ABI already names a link by its endpoint text where the peer is not known before the open
(`zext_config_key_wire_form_for`). The door cannot judge the text, as the keys may be written after
it: the open refuses a name whose text no listen entry of the session has, with
`Z_ERR_CONFIG_INVALID_VALUE`. This is also the one way to name the group the listen key opens and
the unnamed groups of the document's listen list.

**How many groups.** `MAX_SESSION_GROUPS` is a bound of the limits table
(`deploy/wz-config.toml`, `WZ_LIMIT_MAX_SESSION_GROUPS`), default 4, the key's group among them. A
config lowers it in `zext/limits` as it lowers any bound, never past the build's value; a build
raises it, up to 8 (the group slots), and on the cooperative engine the groups its task cells hold
(`GROUP_FACES` = `MAX_TASKS`, default 16, `crates/wz-capi-coop/src/arena.rs`) bound it too. A
bound, not a quota a config opens: every limit of the table a config may raise is a quota
parameter, and the count of a session's groups is none.
Nothing in the config is sized by it: the rows' text lies in the config's text store, as the keys'
text does (`CONFIG_TEXT_BYTES`), and their index is a table of a small record a group of the build, so the open, not the
door, judges the count, with `Z_ERR_CONFIG_INVALID_VALUE` past the session's limit. The engines lay
out their group tables from the count the open hands them, as they do for one group.

**Who owns the mapping.** `crates/wz-session-core/src/link_restriction.rs` owns the slot ranges
(`DIAL_SLOTS`, `LISTENER_SLOTS`, `GROUP_SLOTS`, `LinkSlot::listener(r)`, `LinkSlot::group(k)`), the
name rule (`LinkName`, a fixed-size value) and `LinkNames`, the fixed table of a session's names to
slots (at most `LINK_SLOTS` rows, no allocation), engine-neutral and `no_std`. The pico
ABI composes it at the open from the config (`crates/wz-capi-pico/src/session_groups.rs`, new) and
the session keeps it; the per-entity door resolves each name it is handed through it and answers a
name the session has no link of with `Z_EINVAL`. `link_slot_of_face` takes its numbers from
`LinkSlot::listener`, so the two engines and the table cannot disagree.

## 3. Per-group options

| option | where stated | range, default | where it acts |
|---|---|---|---|
| interface | the locator's `#iface=` | as today; `auto` is the host's first interface that carries multicast, is no loopback and whose join by name is not refused (up, with a carrier, an address of the family) | the group's sockets (`HostGroups`, the tokio group socket) |
| loopback | `loopback` | the four values, default the session's `multicast-loopback` | the joined and the sending socket of that group alone |
| members | `members` | 1 to `MAX_GROUP_MEMBERS`, default it | `GroupProfile::max_sessions`: a Join past it is refused and counted |
| batch | `batch_bytes` | 64 to the session's multicast batch, default it | `GroupProfile::batch_size`, the batch the Join advertises and the session sends |

Every other key a group locator carries (`ttl`, `join`, `bind`, `dscp`) is per group already.
Over a program's transport the program owns its sockets: `#iface=` reaches it in the locator text
and is interpreted by the program (section 5), and a row that states `loopback` other than
`"session"` is refused at the open with `ZEXT_ERR_UNSUPPORTED`, a statement the session cannot carry
out there.

## 4. Two groups on one port: told apart by destination

A group link receives only the datagrams sent to its own group, judged by each datagram's
destination address (owner decision, 2026-12-01). Two groups of a session may share a port, as may
one group joined on two interfaces; neither is refused where the receive can tell them apart, and
each link is handed its own group's traffic alone.

**The defect this fixes.** A group link's receiver binds its family's wildcard on the group's port
(`crates/wz-runtime-posix/src/multicast.rs` @ `bind_link`, `RxBind::Wildcard`; the tokio engine's
`wz_host_net::multicast::bind_joined` the same), because binding the group address is not possible
on every host (Windows binds no multicast address). A host then hands that socket datagrams of
groups it never joined: Linux every group any socket of the host joined on that port
(`IP_MULTICAST_ALL`, on by default). Measured with test 8 on Linux (2026-12-01, `#iface=127.0.0.1`):
two links on one port, each joined to its own group, each read the other group's datagram. Upstream
zenoh and zenoh-pico have the same receive and the same defect, for groups of one process and of
several.

On Linux and Android a link of the cooperative engine that joins one group binds that group, so the
kernel hands it no other and leaves what is sent to an address of the host to whoever listens there; a
link of several groups binds the wildcard. Beside either, a socket filter keeps an IPv4 link to its own
interface (`crates/wz-runtime-posix/src/net/multicast.rs` @ `GroupFilter`). What follows is of the
receive by destination, which the other hosts and the IPv6 links read by.

Test 8 on each host (`two_group_links_on_one_port_read_their_own_groups_alone`, and its CONTROL
`two_group_links_on_one_port_read_unjudged_report_the_hosts_crossing`; `wz-runtime-posix`,
`--features host-multicast`, run with `--ignored`):

| host | interface | CONTROL: crossing | judged: crossing | dropped by the check |
|---|---|---|---|---|
| Linux (2026-12-01) | `127.0.0.1` | both ways | none | 0 (`IP_MULTICAST_ALL` = 0 kept the kernel from copying) |
| Windows 11 (2026-12-01) | `192.168.130.43` | none | none | 0 |

Windows hands a wildcard-bound socket only the datagrams of the groups that socket joined: the
CONTROL did not cross there. Microsoft states delivery by membership ("If two sockets are bound to the
same interface and port and are members of the same multicast group, data will be delivered to both
sockets", *Using SO_REUSEADDR and SO_EXCLUSIVEADDRUSE*, learn.microsoft.com, Windows Sockets) and does
not say a socket that did not join is handed nothing; the measurement is what says so for this setup.
Measured again on Windows 11 (2026-12-29) with bare sockets, `SO_REUSEADDR`, each bound to its family's
wildcard on one port, both sockets in one process and the sender on the same machine, in both orders of
binding: one group joined on two interfaces, and two groups joined on one interface, each for IPv4 and
for IPv6. Every socket read all 20 datagrams of its own group on its own interface and none of the
other's. So a session there joins both of such a pair whether or not its build reads destinations
(`MulticastSocket::HANDS_OWN_GROUPS` in `crates/wz-runtime-posix/src/group.rs`).
So on neither host did the two-link test reach the check: Linux's guard and Windows' own delivery kept
the other group out first. The check stays the guard all the same, since both are properties of a
host and an option, not of the link: a host without the option, a socket whose membership another
part of the program or a shared socket widened, and a stack that delivers by port alone all hand a
link another group's datagrams.

The check is met on every host by a second test (`a_link_drops_the_datagrams_of_a_group_its_socket_also_joined`,
its CONTROL `a_link_unjudged_reads_a_group_its_socket_also_joined`; same crate, feature and flag): a
link whose joined socket also holds the other group's membership, which every host honours, so the
host hands it the other group's datagram. Its CONTROL reads both groups; judged, the link reads its
own alone and counts the other as dropped. Measured on Linux (2026-12-01, `127.0.0.1`) and Windows 11
(2026-12-01, `192.168.130.43`) alike: CONTROL heard both groups, dropped 0; judged heard its own
alone, dropped 1. The tokio engine's group driver holds the same pair under the same names
(`crates/wz-runtime-tokio/src/lib.rs`, `--features transport-multicast,transport-link-udp`, run with
`--ignored`; measured on Linux, 2026-12-01, `127.0.0.1`: CONTROL heard both, dropped 0; judged heard
its own alone, dropped 1), and its open joins two groups on one port over the host's sockets where the host
tells destinations, refusing them over a program's transport (`crates/wz-capi-core/src/drive.rs`).
Beside them, with no multicast route,
`a_link_keeps_its_own_destination_and_counts_what_it_drops` (unicast on the loopback address, judged
as a group's datagram is) and `a_datagram_is_read_with_its_destination_and_a_cut_message_gives_none`.

**The rule, on the host's sockets.**
- Each group link's receiver asks the host for the destination of every datagram: `IP_PKTINFO`
  (Linux, Android, macOS through `IP_RECVPKTINFO`) or `IP_RECVDSTADDR` (QNX) for IPv4,
  `IPV6_RECVPKTINFO` (RFC 3542) for IPv6; on Windows the same `IP_PKTINFO` / `IPV6_PKTINFO` control
  message, read through `WSARecvMsg`.
- It keeps a datagram whose destination is its group or one of its `#join=` groups, and, for a link
  that names an interface (`#iface=`), that arrived on that interface (the control message's
  interface index); it drops any other, counted as the link's foreign datagrams.
- On Linux and Android a link has a socket for each group it joins, bound to that group, so a unicast
  socket on the port takes nothing of the link's and the link nothing of it; the receive reads them in
  turn. Where the host's interfaces give one of the groups no zone to be bound in (an IPv6 group of a
  link's own scope, on no interface named), all of them are joined on one socket bound to every address.
  On Windows, macOS and QNX they always are, so a unicast socket on the port may lose datagrams to the
  link there.
- A node that answers Scouts in an IPv6 group of a link's own scope hears those of the first of its
  interfaces alone: its one socket is bound in one zone.
- On Linux the receiver also sets `IP_MULTICAST_ALL` to 0 (`IPV6_MULTICAST_ALL` for IPv6), so the
  kernel does not copy other groups' datagrams to it at all. A second guard, never the basis: the
  destination check is what makes the link correct on every host.
- A datagram whose destination the host did not give is dropped and counted, and so is one whose
  control messages the host cut short (`MSG_CTRUNC`): a destination that may be missing is read as
  none. A host whose sockets cannot give it is a host the open refuses same-port groups on (below).
- The destination is asked for before the membership is installed (`IP_PKTINFO` and its kin set
  before the join), so no datagram of the group is read without it. On Windows `WSARecvMsg` is the
  extension function `WSAIoctl(SIO_GET_EXTENSION_FUNCTION_POINTER)` hands at the bind, so the
  library imports no function from `ws2_32` it did not import before.
- Unicast and stream links are outside the rule: only a group link's receive judges a destination.

**Why a link's own sockets, each filtering, and not one socket per port.** Both need the
destination read. One socket per port, demultiplexed across that port's groups, adds a table of
shared port sockets with counted memberships that every join, leave, loss and join again of a
group must keep in step, across links that today have no state in common; and it still needs each
datagram's destination checked against the port's groups, since other sessions and processes of the
host join groups on the same port. Sockets of the link's own keep every link as it is, add one check
to its receive and a socket option to its bind, and are the same on every host but for their number.
Their cost is a copy of a datagram to each link on the port, which `IP_MULTICAST_ALL` = 0 removes on
Linux and which is bounded by the session's groups, and a descriptor for each group `#join=` adds.
So: the sockets are the link's.

**The rule, over a program's transport.** The program may hand each group datagram's destination
(and the interface it arrived on) with a new door, and says so in its transport's table (section 5).
A datagram handed with a destination goes to every group link of the transport whose group, port
and (where both name one) interface it was sent to, whichever link handle it was handed on, so a
program that reads one socket per port need not know which group a datagram is for. It is that
link's datagram in every respect: a member's JOIN in it refreshes the member's lease on that link,
and nothing of it is counted to the link it was handed on. A datagram for no group link of the
transport, or for a link that is not open yet or is closing, is dropped and counted, the call
answering `Z_OK`. The count is the transport's table's
(`AppLinkTable::take_datagrams_for_no_link`, `AppTransport::take_datagrams_for_no_link`); no door
of either ABI reads it, as neither has a door of a transport's counts to hold it. A program that does not hand destinations is handed links as today, and must hand
each link its own group's datagrams alone.

**The destination's form.** `udp/<address>:<port>`, the address in its canonical text (IPv4 dotted
decimal; IPv6 in the RFC 5952 form: lower case, the longest run of zero groups compressed, in
brackets), the port in decimal without leading zeros. Each group link writes, when it opens, the
canonical text of its group and of each `#join=` group on its port, and a handed destination is
compared with them byte for byte: nothing is parsed per datagram, which the cooperative engine's
receive, holding no heap, cannot afford. A destination in another form matches no link and is
dropped and counted as one for no group, so a program's mistake is visible in the count.

**What the open refuses.** Only a session whose receive cannot tell its groups apart: two groups on
one non-zero port, or one group and port on two interfaces, over a program's transport that does
not hand destinations (or, for the second, interfaces), or over host sockets of a host that neither
hands each its own groups alone (Linux, Android and Windows do) nor has them read. One group and port
that no two named interfaces tell apart is refused over any links. Refused before any group is joined,
by the later group's row: as main does today, with
`Z_ERR_CONFIG_INVALID_VALUE` at the join in the pico ABI and `Z_EINVAL` in the zenoh-c ABI. The
code of its own (`ZEXT_ERR_GROUP_DESTINATION_UNKNOWN`, section 5) comes with the datagram facts. Port 0 rows are given distinct ports and are never refused. One rule in
the port (`wz_capi_port::group`) reads both the groups and what the session's receive can read, and
both engines refuse by it.

**Both presets.** The zenoh-c and zenoh-pico presets accept same-port groups and receive them
correctly. Recorded in the preset documentation (`docs/upstream-parity.md`, the deviations of each
preset) as a deviation that fixes upstream's cross-reception defect: upstream's link hands a
session another group's datagrams, the preset does not.

## 5. The header (`zext.h`)

- A section "several groups" beside the config doors: section 1 and the rules of 1.3, 2, 3 and 4.
- THE APP TRANSPORT: each group of the session is a link of its own, opened with `ZEXT_LINK_GROUP`
  and its own locator. "A transport that does not hand destinations must hand each group link only
  its own group's datagrams (recommended: a distinct port per group); one that does may share a port
  among groups." And: "A `#iface=` value in a locator on a program's transport is the program's to
  interpret: the session passes it on unread, and the program maps it to an interface of its own
  stack." And: "A deployment's socket layer whose receive gives no destination can still hand one:
  a socket of each group link bound to the group's own address receives that group's datagrams
  alone, so the program hands that link's group as each datagram's destination, truthfully, and may
  then share a port among groups. Whether its stack binds a group address is the deployment's fact."
- The door the destination is handed with, agreed with the owner of the extensible-struct rule
  (`docs/design/zext-abi-extensibility.md` on `zext-abi-1201`), read with `crate::sized_in::read_in`
  (its base ends after `source`; `destination` and `iface` read as NULL past `struct_size`; the
  member is not `interface`, which a Windows SDK header defines as a macro):

  ```c
  typedef struct zext_datagram_meta_t {
    size_t struct_size;       /* {.struct_size = sizeof m} */
    const char *source;       /* "udp/<address>:<port>"; required on a group link */
    const char *destination;  /* "udp/<group>:<port>" it was sent to, or NULL */
    const char *iface;        /* the interface it arrived on, named as the program
                                 reads #iface=, or NULL */
  } zext_datagram_meta_t;

  z_result_t zext_transport_received_meta(const zext_loaned_transport_t *transport,
                                          zext_link_t link, const uint8_t *data,
                                          size_t len, const zext_datagram_meta_t *meta);
  ```

  `zext_transport_t` gains an optional member after `drop` (its base ends after `close`, so an older
  program's table reads it as 0), `uint32_t datagram_facts`, the facts
  every group datagram the program hands carries: `ZEXT_DATAGRAM_FACT_DESTINATION` (1),
  `ZEXT_DATAGRAM_FACT_INTERFACE` (2). Zero, what a program built before it passes, is today's
  transport. With a fact stated, a group datagram handed without it is refused with `Z_EINVAL`
  (group links only: a unicast or stream link's datagram has no destination to state);
  `zext_transport_received` stays as it is, the door with no meta. The refusal code
  `ZEXT_ERR_GROUP_DESTINATION_UNKNOWN` (-31: main holds -2 to -8 and -20 to -29, an open lane then
  in flight -30; checked again against the lanes in flight before it lands) is added beside the other `ZEXT_ERR_` codes. Order: these land after the size rule's item 1
  is on main, which rewrites `zext_transport_t` and every program that builds one.

## 6. The two engines

- **The open** (`crates/wz-capi-pico/src/session.rs`, both arms): the list of section 1.3 is composed
  once, judged (count, names, ports, options, the build), and turned into
  `Vec<wz_capi_port::group::GroupJoin>`, which both engines already take. `GroupJoin` gains the row's
  `slot: LinkSlot` and `loopback: Option<MulticastLoopback>`; `members` and `batch_bytes` land in the
  row's `GroupProfile`, built per row from `pico_group`. The zenoh-c ABI's open plan fills `slot` from
  the index of each group in its listen list (`crates/wz-capi-core/src/open_plan.rs` @
  `.map(|endpoint| GroupJoin {`), and the tests that build a `GroupJoin` take `LinkSlot::group(0)`.
- **Tokio engine** (`crates/wz-capi-core`): each `GroupJoin` is a group face as now; `McastLeg` carries
  the slot, and the five places that say "a multicast group is a link no slot names"
  (`faces.rs`) read `links.allows(Some(slot))` instead, so a restricted entity reaches the groups its
  set names. The group socket's loopback comes from the row when it states one. Its group driver
  (`UdpDriver`'s multicast receive) reads each datagram's destination through the same per-OS read
  the cooperative host uses, on the socket tokio holds, and keeps its group's alone.
- **Shared.** Whether a destination is a link's is one function of the group locator
  (`wz_session_core::group_locator::UdpGroup`: its group, its `#join=` groups, its interface), and
  the routing of a program's datagram by destination is the transport's table
  (`wz_session_core::app_link_table`), so both engines judge a datagram alike. The read of the
  control message is written once per OS (`crates/wz-dgram-dest`) and called by both engines'
  sockets; the rule it reads by (`Destinations`) only says keep or drop, and each link counts what
  it dropped beside its other counters.
- **Cooperative engine** (`crates/wz-capi-coop`): `CoopConfig::groups` holds the
  rows; the arena is laid out for their count, as it is for one; `HostGroups::join` takes the row's
  loopback over the session's; over a program's transport each row is a `ZEXT_LINK_GROUP` link.
  The host's group receive (`HostGroupReceive`, `wz-runtime-posix`) reads each datagram's
  destination through the socket (`MulticastSocket`, both hosts' implementations) and keeps its
  group's alone. The
  engine refuses any entity link set today (`crates/wz-capi-coop/src/tests/link_sets.rs`); the slot
  each group face holds is what the per-entity lane reads once it lifts that.

**Build.** A pico capability `session-groups` (implies `unstable-api`, `multicast-transport` and
`multicast-beside-unicast`), off in every profile, so a package that does not name it does not
grow by it, and off at the zenoh-pico preset; a session
whose config states no row joins what it joined before. Without it `zext_config_group` and
`zext_group_options_default` are not exported, a document that states `zext/groups` is refused
with `Z_ERR_CONFIG_INVALID_VALUE`, as a member the build does not read is, and so is a
`listen/endpoints` of more than one locator, as the key holds one. `zext_config_link_name` and
`zext/link_names` come with the per-entity door's capability, whose lane implements them over
`LinkNames`.

## 7. Tests

Each for both engines unless stated, with the loopback on. Tests 1 to 3 and 8 run unchanged on a
Windows host too, so they assume nothing of Linux: the interface is named by
address (`#iface=127.0.0.1`, or the value of `WZ_TEST_GROUP_IFACE` where a host's loopback carries no
multicast), never by a Linux interface name; the groups are administratively scoped (`239.x`); each
run takes its ports from the harness's free-port probe and gives each group its own; and nothing
reads `IP_MULTICAST_ALL`, `SO_REUSEPORT` or a `/proc` file. The main session runs them on that
host.

1. **Two groups.** Session A joins G1 (port P1) and G2 (port P2); B joins G1 only; C joins G2 only.
   A's put on each key reaches B and C; B's and C's puts reach A.
2. **The control.** In the same run, C's put on G2 never reaches B, and B's on G1 never reaches C,
   over a window in which A received both (A does not forward between groups).
3. **Same port.** A joins G1 and G2 on one port P, B joins G1, C joins G2 (P too): tests 1 and 2 hold
   unchanged, so cross-reception is 0, on the host's sockets (Linux and the Windows host) and over a
   program's transport that hands destinations and reads one socket per port (the in-memory network
   hands every datagram of P to every link on P, with its destination). Over a transport that hands
   no destination the same open is refused with `ZEXT_ERR_GROUP_DESTINATION_UNKNOWN` before the
   program is asked to join anything; distinct ports there still open. Port 0 for both never refuses.
4. **Program's transport.** Two rows open two `ZEXT_LINK_GROUP` links, each `open` handed its own
   locator; a datagram handed in on the first link is dispatched to the first group's session alone.
5. **Names and slots** (unit, `wz-session-core`): the rule's accepted and refused ids (empty, 32
   bytes, a leading digit, a space, a non-ASCII byte), `LinkNames` maps `connect`, `listen` and three
   rows to 0, 1, 32, 33, 34, a duplicate refused, a 33rd group has no slot.
6. **Config** (unit, `wz-capi-pico`): a row replaced by its id keeps its place; a full table answers
   `Z_ERR_CONFIG_FAILED_INSERT`; a unicast locator, a bad option, an unknown row member refused; the
   document's `listen/endpoints` hands the key its unicast locator, else its first group, and
   reads each other group into an unnamed row; a build without `session-groups` refuses
   `zext/groups` and a listen list of more than one. The options struct as the extensible-struct
   rule's tests take it: the current size; the size of a struct ending after `struct_size` alone, in a
   buffer exactly that long (every option its default); size 0 and one byte short (`Z_EINVAL`); a
   larger size with a zero tail (taken) and a non-zero tail (`ZEXT_ERR_UNSUPPORTED`), through
   `crate::sized_in::the_size_rule_holds`.
7. **Options:** a row with `members: 1` refuses a second member's Join and counts it; a row with
   `loopback: "off"` beside one with `"on"`: only the second hears the session's own send at
   the socket.
8. **Cross-reception, measured** (host sockets, no session): two group links on one port, each
   joined to its own group, each sent one datagram. With the destination check on (the build), each
   link reads its own and never the other's: asserted, on Linux and the Windows host. The CONTROL is
   the same links made with the check off (a constructor of the receive that tests alone reach, and
   `IP_MULTICAST_ALL` left on): it reproduces the crossing where the host delivers it, reported as one
   line (Linux: both ways), so a control that does not cross on a host says the host does not have
   the defect, not that the check works. Run by name; the answers go into section 4. Beside it: a
   receive whose control messages are cut short (`MSG_CTRUNC`, made by a control buffer too small
   for the destination) drops the datagram and counts it, never handing it to the link; and the
   Windows package's import check (`ws2_32` imports of the no-std library) is unchanged by the
   extension-function read.
9. **Adapters.** A transport stating `ZEXT_DATAGRAM_FACT_DESTINATION`: a datagram handed on G1's link
   with G2's destination reaches G2's link alone; one with no destination is refused (`Z_EINVAL`);
   one for no group of the transport is dropped, `Z_OK`, counted; one for G2 while G2's link is not
   open, or is closing, is dropped and counted, and refreshes no lease of G1's; a destination in a
   non-canonical form (`udp/239.007.7.2:7452`, an upper-case IPv6 address) matches no link. A
   transport stating none: handed as today. The struct as the extensible-struct rule's tests take it
   (`crate::sized_in::the_size_rule_holds`).

## 8. Left out

- The group receives of the MCU stacks (lwIP, Zephyr): each states what it can read of a datagram's
  destination and interface as the host's sockets do, and the open refuses what it cannot tell apart
  by the rule of section 4, until each reads them (lwIP's receive callback has the destination,
  Zephyr's sockets the same control message).
- A group's lease and Join period per row.
- Naming the links of the zenoh-c ABI's config, which has a listen list of its own.

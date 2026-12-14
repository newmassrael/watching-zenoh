# zext: what one link is opened with

`debt-capi-ext-link-settings-per-link` is release-blocking: the C ABI is frozen only once it is
paid. Four things a product states for ONE link have no door today, and each door added for them is
frozen with the header. This note fixes the doors, their checks, their behaviour on both engines and
their tests before the code.

What the debt names, read in the tree:

1. **The sequence-number resolution is one value per session.** `zext_config_set_policy(config,
   "sn-resolution", ..)` composes into the session's policy snapshot, and every link and the group
   take it (`crates/wz-capi-pico/src/session.rs`, `pico_link_policy` and `pico_group`; the
   cooperative engine's `CoopConfig::sn_resolution`, read by `Core::link_params`).
2. **The first sequence number cannot be chosen.** A unicast link announces the origin its session
   derives from the two zids (`crates/wz-session-core/src/initial_sn.rs`, called by
   `SessionLinkActions::derive_open_initial_sn`); a group's conduits start at 0
   (`MulticastTxConduits::new`, `GroupTxCore`).
3. **The program's transport is all or nothing.** `zext_config_set_transport` makes every link of the
   session ride the program's stack and none the system's sockets (`ConfigState::transport`, the
   open choosing `PicoLinks::Right` or `::Left` for the whole session).
4. **A group link's `open` is handed no local binding.** The program's `open(context, link,
   ZEXT_LINK_GROUP, locator)` receives the locator text; the local address the sending side binds
   and the interface the receiving side joins on are in it as zenoh's endpoint keys (`bind=`,
   `iface=`), which the session reads for the system's sockets (`parse_group_locator`) and leaves
   the program to parse again.

## 1. What upstream does

**Resolution.** zenoh offers `transport/link/tx/sequence_number_resolution` in its InitSyn; the
acceptor answers the smaller of the two
(`io/zenoh-transport/src/unicast/establishment/accept.rs` @
`res.set(Field::FrameSN, i_fsn_res.min(m_fsn_res));`) and the opener refuses an InitAck wider than
its InitSyn (`io/zenoh-transport/src/unicast/establishment/open.rs` @
`"Invalid FrameSN resolution on {}: {:?} > {:?}",`). The value is one per node: the key is in
`transport/link/tx`, not in an endpoint. zenoh-pico builds it in
(`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_SN_RESOLUTION 0x02`), adopts an InitAck's narrower width and refuses a
wider one (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
`if (iam._body._init._seq_num_res <= param->_seq_num_res) {`), as zenoh does. A group's Join states
the width, one per node as well.

**First sequence number.** zenoh derives it from the two zids and masks it to the NEGOTIATED ring
(`io/zenoh-transport/src/unicast/establishment/mod.rs` @
`TransportSn::from_le_bytes(array) & seq_num::get_mask(resolution.get(Field::FrameSN))`), and draws
a group's conduits at random (`io/zenoh-transport/src/multicast/establishment.rs` @
`reliable: prng.gen_range(0..=max),`). zenoh-pico draws it and masks it with a logical not, on a group
(`vendor/zenoh-pico/src/transport/multicast/transport.c` @
`initial_sn_tx = initial_sn_tx & !_z_sn_modulo_mask(Z_SN_RESOLUTION);`) as on a unicast link, which
is 0 for every ring, so a zenoh-pico node announces 0 on every link and every group. Neither lets
the application choose it. The far end reads the announced origin and never recomputes it, so any
value inside the negotiated ring is one the far end takes.

**Carrier.** Neither has a transport the program supplies.

**Group binding.** zenoh's UDP multicast link binds its sending socket at `bind=`, else at the
address of `iface=`, and installs the membership on `iface=`
(`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `let bind_socket = config.get(BIND_SOCKET);`
and @ `if let Some(iface) = config.get(UDP_MULTICAST_IFACE) {`); zenoh-pico reads `iface` and
`join` (`vendor/zenoh-pico/src/link/multicast/udp.c` @
`const char *join = _z_str_intmap_get(&self->_endpoint._config, UDP_CONFIG_JOIN_KEY);`). So the
binding of a group link is already stated per link, by its locator; what is missing is a reading of
it the program's stack can take.

## 2. The door for items 1 to 3

```c
typedef uint8_t zext_sn_resolution_t;
#define ZEXT_SN_RESOLUTION_SESSION 0 /* the session's: the sn-resolution policy */
#define ZEXT_SN_RESOLUTION_BITS_8 1
#define ZEXT_SN_RESOLUTION_BITS_16 2
#define ZEXT_SN_RESOLUTION_BITS_32 3
#define ZEXT_SN_RESOLUTION_BITS_64 4

typedef uint8_t zext_link_carrier_t;
#define ZEXT_LINK_CARRIER_CONFIG 0  /* the program's transport when the config has one */
#define ZEXT_LINK_CARRIER_SYSTEM 1  /* the system's sockets */
#define ZEXT_LINK_CARRIER_PROGRAM 2 /* the program's transport */

typedef struct zext_link_settings_t {
  size_t struct_size;               /* sizeof, set by the program */
  zext_sn_resolution_t sn_resolution;
  zext_link_carrier_t carrier;
  uint8_t initial_sn_stated;        /* 1: initial_sn is the link's first sequence number */
  uint8_t reserved[5];              /* zero */
  uint64_t initial_sn;
} zext_link_settings_t;

void zext_link_settings_default(zext_link_settings_t *settings);
z_result_t zext_config_set_link_settings(z_loaned_config_t *config, const char *locator,
                                       const zext_link_settings_t *settings);
```

Feature `link-settings` (capability `link-settings`, `WZ_CAP_LINK_SETTINGS`): wz's own, off in the
zenoh-pico preset, part of the unstable surface (it implies `unstable-api`).

**A link is named by its endpoint**, the locator text as the config writes it under
`Z_CONFIG_CONNECT_KEY` or `Z_CONFIG_LISTEN_KEY`, as `zext_config_set_key_wire_form` names one: the
peer's zid is not known before the handshake, and the endpoint is what the program wrote. A link
accepted on a listener is opened with its listener's statement; a group's with its endpoint's.

**One statement per endpoint, whole.** The door reads the struct under the sized rule
(`crates/wz-capi-pico/src/sized_in.rs`), checks every member, and only then keeps it, in place of
any statement made for the same endpoint before; a refused call leaves the config as it was, the
earlier statement included. No member is merged into an earlier statement, so what a link is opened
with is always one statement the door judged whole. Zero is every member's default (the session's
width, the config's carrier, the derived origin), so a struct a program built against this header
and one built against a later one read alike, and `zext_link_settings_default` writes exactly that.

**Why one struct and not a door per member.** The members are checked against each other (an
origin against the width of the same statement), and a door per member would let a config hold a
width from one call and an origin from another that no single call judged; the debt asks for no
partial update. A member added later is a field at the end, read as zero by an older program, which
is the extension rule of every zext struct (`docs/design/zext-abi-extensibility.md`, section 1).
The width is a code of its own (`0` for the session's) and not the policy's text, so the door
needs no string and the struct no pointer.

**The door's answers.** `Z_ERR_NULL` for a NULL config, locator or settings; `Z_EINVAL` for a
`struct_size` under the struct; `ZEXT_ERR_UNSUPPORTED` for a longer one with a byte set past this
library's; `Z_EINVAL` for a locator that is empty or not UTF-8, a width or carrier code no
constant names, an `initial_sn_stated` other than 0 or 1, a reserved byte set, and a stated origin
past the ring of the width the same statement states (`0x7F`, `0x3FFF`, `0x0FFFFFFF`,
`2^63 - 1`, zenoh's rings); `ZEXT_ERR_POLICY_OFF` for a width the build's `sn-resolution` domain
leaves out, as `zext_config_set_key_wire_form` answers a form the domain leaves out;
`ZEXT_ERR_UNSUPPORTED` for `ZEXT_LINK_CARRIER_PROGRAM` in a build without `app-transport`, which
has no program's transport to carry it; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room to
keep a statement for a new endpoint (taken fallibly: a door of a C library answers a full heap).

**What `z_open` checks, all before anything is bound or dialled.** `_Z_ERR_CONFIG_INVALID_VALUE`
for a statement whose endpoint the config neither dials, listens on nor joins (a statement that
reaches no link is a mistake the program would otherwise never see); for a stated origin past the
ring of the session's width when the statement leaves the width to the session; and for
`ZEXT_LINK_CARRIER_PROGRAM` in a config handed no transport, as a document that states
`zext/transport = "application"` without one is refused. A link the statement moves to the system's
sockets is then judged as the same locator over the system's sockets is
(`_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN` for a scheme the build has no link of), and one it moves to
the program's transport as a locator over that transport is (`refused_open`).
`ZEXT_ERR_UNSUPPORTED` on the tokio engine for any statement at all (below); the cooperative
engine opens every statement the config admits, a session whose links ride both stacks included
(section 2.3). `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for the session's copy of the
statements. A refused open has opened nothing.

### 2.1 The width of one link

Each link offers its statement's width, or the session's when it states none: in the InitSyn it
sends when it dials, in the InitAck it answers when it was accepted on a listener (the smaller of
its own and the peer's, as zenoh's acceptor answers), and in the Join of a group. The rules of the
handshake are unchanged and are zenoh's: the opener refuses an InitAck wider than its InitSyn, and a
group member refuses a Join that states another width. A statement changes what this node offers on
that link, nothing the far end does.

**Both engines.** The cooperative engine resolves a link's parameters where it makes the link's
session (`wz-runtime-coop`'s `TransportState::build_wire`), from the statement of the endpoint the
link was dialled to or taken on, as it resolves the link's key-wire form there (`key_form_of`); a
link accepted on a listener names its listener's endpoint by the listener's row, as the key-wire
form does; a group's profile takes the statement of its endpoint before it is joined.

The tokio engine opens every link with the session's width, origin and carrier, and leaves the C
library in phase P5 (`docs/c-abi-engine-and-memory.md`), so its `z_open` refuses a config that
states any link apart with `ZEXT_ERR_UNSUPPORTED` rather than read a statement it would not honour.
The doors themselves answer alike on both engines: the refusal is the open's.

**Why a width per link is a C door and not only a policy.** The policy is the session's default;
the statement is a fact of one link (a link to a peer built with a narrow ring beside links to nodes
that use the default). zenoh has no per-endpoint width because one node there speaks one dialect;
wz serves deployments where one node bridges peers built differently, which is what the debt asks.

### 2.2 The first sequence number of one link

A stated origin is what the link announces in its OpenSyn (dialled) or OpenAck (accepted), projected
onto the negotiated ring as zenoh projects its own derived value (`stated & mask`), and the first
Frame the link sends carries it; a link that states none announces the derived origin as today. The
projection is the only rule that keeps zenoh's wire: a peer may narrow the ring the statement was
judged against, and the far end reads the announced origin inside the negotiated ring and nothing
else. A redial and a second link of the same statement announce the same origin, which is the
property zenoh's derivation exists for (a re-attempt lands on the same origin with nothing stored).

On a group the stated origin is where every conduit of the link starts (each priority, reliable and
best effort), so the first Join states it as each conduit's next number, and every member seeds its
reading of this node from that Join as it does today.

**Both engines.** The session core keeps the statement with the handshake's facts, beside the zid
a dial expects (`HandshakeFacts::expected_peer_zid`): an input of the link set before its
handshake by the engine that makes it (`SessionLinkActions::state_initial_sn`), never reset by a
re-handshake, and read at the one place the Open's origin is decided
(`derive_open_initial_sn`). The group's transmit state takes it as its conduits' start
(`GroupTxCore::start_at`) before its first beacon. The cooperative engine sets both where it sets
the width; the tokio engine refuses the statement at the open (section 2.1).

### 2.3 The carrier of one link

`ZEXT_LINK_CARRIER_CONFIG` is today's rule: the program's transport when the config was handed
one, else the system's sockets. `SYSTEM` and `PROGRAM` name the stack for this link alone, so a
session dials one peer over the program's stack and listens for others on the system's sockets.

**Why a statement at the config and not an answer of `open`.** A link's stack is chosen before its
storage is taken and before `open` is called: a link the program's `open` sent back to the system's
sockets would be judged by the system's links only once the session runs (a scheme the build has no
socket link of failing a dial at run time), and nothing would check it with the rest of the config.
A statement is judged at `z_open` with everything else, so a config that cannot be opened is
refused whole.

**The cooperative engine** opens a session over the stacks its links ride. `z_open` reads the
links of the session (the group alone when one endpoint names a group, which is the session's one
transport; otherwise the endpoint it dials and the one it listens on) into one of three answers
(`SessionStacks` in `crates/wz-capi-pico/src/link_settings.rs`): every link on the system's
sockets opens over the sockets though the config was handed a transport; every link on the
program's transport opens over it; links on both open over both.

**Two stacks side by side.** One session composes both stacks, as zenoh's transport manager holds a
manager of each kind of link at once: `EitherLinks::Both` (`wz-runtime-coop`'s
`either_links.rs`) holds the system's links beside the program's transport, as the serial,
WebSocket and FIFO links lie beside the sockets, and each link opens over the stack its endpoint
states. The route is taken where the engine knows the endpoint (`TransportState`'s dial, listener
and group, through `SessionLinks::begin_dial_on`, `open_listener_on` and `open_group_on`); a
link stated for neither stack rides the config's, the program's transport, which the session was
handed; the next address of a host a dial walks is dialled on the stack that dialled the one
refused (`begin_initiator_as`); the udp ports that take whoever sends first are the system's.

- **Cells and buffers.** Each link is still one stack's, carried in the same enum, placed in the
  session's cells and given the session's buffers: both stacks are lent the one session's tables,
  and a cell is laid out for the larger of the two stacks' links.
- **The arena plan.** An open over both reads a region of its own (`PRESET_BOTH`, laid out for
  `PicoLinks`, whose cells hold a link of either), beside the regions over each stack alone; a
  build that lays out no region for a shape over both is refused when it is compiled, as it is for
  each stack. Nothing is allocated past what the plan states, and the `no_std` paths stay
  `no_std`.
- **One wait for either stack** (`JoinedWaits`, the one body of every session's waits). The
  wait parks on the system's waits, with the system's wake beside its entries; the program's
  transport wakes that wake at every wake of its own links (`LinkWaits::wake_beside`), so the
  program's input and room end the wait as the sockets' do. Before it parks, the program's links
  are asked without waiting (`LinkWaits::any_ready`), each that has nothing keeping the
  transport's waker, so nothing that came before the park is missed; a test plays every order of a
  link's input and the wait. The park is one wait of the system's: a set that does not name the
  wake lends it the place of a program link's entry and takes the place back among what the wait
  found. A stack that cannot wake the system's wake makes the wait a look bounded at a
  millisecond, as a wait on a handle a stack cannot name is. A session over the system's sockets
  alone waits on them as they are, after one look at the program's side it does not hold; one over
  the program's transport alone parks the same way on system waits that hold no socket. Where the
  session holds the program's transport, its wake is written once until a wait over it ends: the
  wait lowers the wake's mark after it drained the wake and before the link is looked at again,
  so a wake left out in between marked what that look finds.

**The tokio engine** refuses every statement (section 2.1).

## 3. The door for item 4

```c
typedef struct zext_link_address_t {
  uint8_t family;      /* 0 none, 4 IPv4, 6 IPv6 */
  uint8_t reserved;    /* zero */
  uint16_t port;       /* host order */
  uint32_t scope_id;   /* IPv6 scope, 0 otherwise */
  uint8_t address[16]; /* network order; an IPv4 address in the first four */
} zext_link_address_t;

typedef struct zext_group_binding_t {
  size_t struct_size;             /* sizeof, set by the program */
  zext_link_address_t group;      /* the group's address and port */
  zext_link_address_t send;       /* bind=: the address the sending side binds; family 0 if none */
  zext_link_address_t receive;    /* iface= when it is an address: the receiving side's interface */
  const char *iface;              /* iface= as written, in the locator handed; NULL if none */
  size_t iface_len;
} zext_group_binding_t;

z_result_t zext_group_binding_from_locator(const char *locator, zext_group_binding_t *out);
```

In the `app-transport` capability, beside the transport's other doors. The program calls it from
its `open` with the locator a `ZEXT_LINK_GROUP` open is handed (or later, with a copy it kept), and
reads the binding the session's own reading of the locator gives (`parse_group_locator`, the one
reader every engine opens a group with), so the program's stack and the system's sockets bind the
same link alike. `interface` points into the locator the program passed and is valid as long as it
is; `receive` is filled when `iface=` names an address and is family 0 when it names an interface
(the program's stack names its own interfaces) or is absent; `send` is `bind=` when the locator
states it and family 0 otherwise, where the system's sockets bind the interface's address on a port
the system picks.

Answers: `Z_ERR_NULL` for a NULL locator or out; `Z_EINVAL` for a `struct_size` under the struct,
nothing written; `Z_EINVAL` for a locator that is not UTF-8 or not a group's (the reading's
refusal), and `ZEXT_ERR_UNSUPPORTED` for a key the build does not read (`bind=` without
`multicast-locator-keys`), as `z_open` refuses the same locator, and for a group of another kind
than UDP (`reth/`), which has no address to bind. Nothing is written on a refusal. Its struct is
written under the sized rule of a door's result (`crates/wz-capi-pico/src/sized.rs`).

**Why a reading of the locator and not a new `open`.** The binding is stated per link already, in
the locator zenoh's grammar puts it in, and the session hands `open` that locator; a second
statement of it (a member of the settings, a call beside `open`) would be a second source that can
disagree with the first. A door over the session's own reader gives the program the same reading
with nothing stored per link and no change to the table of calls, and it grows as every zext result
struct grows: `join=`, `ttl=` and `dscp=`, which are not local bindings, can be members at the end
when a program needs them read.

## 4. Memory

The doors run before `z_open` and keep their statements in the config, on the heap configs live on
(`ConfigState`); `z_open` copies them into the session's table of statements once, so a link made
after the open (a redial, an accepted peer) reads them where they lie and takes no memory. The
binding door writes into the program's struct and allocates nothing. Both build in the `no_std`,
no-heap release form (`os-host`, cooperative engine): nothing is allocated after the open.

## 5. Tests

Through the C ABI, each failing without its door:

- the door's refusals, member by member, each leaving an earlier statement in force; a replaced
  statement leaving none of its members behind; the sized reading (base, short, long with a zero
  and a non-zero tail);
- a dial whose statement states 16 bits offers 16 bits in its InitSyn while the session's other
  links offer 32; a listener's statement is the width its accepted links answer with;
- a stated origin is the OpenSyn's `initial_sn` and the first Frame's sequence number, projected
  onto a ring a peer narrowed; a group's first Join states it for every conduit;
- `z_open`'s refusals: a statement for no endpoint, an origin past the session's ring, a program
  carrier without a transport, each opening nothing;
- a session whose links all ride the system's sockets though the config was handed a transport;
- one session that dials its peer over the program's transport and listens on the system's sockets,
  where a third session dials it, with samples both ways over each link and the program asked to
  dial the one link and to listen on nothing; the arena plan of an open over both reading a region
  of its own that reserves no less than an open over either stack alone; the one wait over both
  ending for the program's input and for the system's wake;
- `zext_group_binding_from_locator` over each key, and from inside the program's `open` of a group.

Unit tests in the session core for the origin (stated, projected, kept across a re-handshake) and
the group's start, and in each engine for the resolution of a link's statement.

## 6. Order

The design; the session core's origin and the group's start; the door and its checks; the
cooperative engine (width and origin, then the carriers side by side); the tokio engine; the
binding door. Each commit names the debt.

## 7. What this lane leaves open

- **Two stacks side by side on the cooperative engine** (section 2.3) is built, not open: the
  composition is the engine's, and the C surface is the one section 2 fixes.
- **Statements on the tokio engine** (section 2.1): refused at `z_open`. The engine leaves the C
  library in phase P5; until then a statement is honoured by the cooperative engine alone.
- **The configuration document** (`zext/...` members): the statements have a door and no member
  of the document; a member would read into the same `LinkStatements`.

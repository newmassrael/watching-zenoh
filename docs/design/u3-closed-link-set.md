# U3: one closed set of concrete link types

The L0 ruling of 2026-11-29: the links a build keeps are one closed set of concrete types. No
`dyn BoxedLinkDriver` and no `Box<dyn GroupTransport>` on a release build's path; the links form an
enum chosen by the build's features, a stream link and a datagram link differ only in their read
and their write, and the links' storage is one cell type. This note reads where the cooperative
engine stands against that ruling at the twin's scale, names every implementor and caller the
change reaches, and lays the steps in the order they land. It is lane T-LINK's design
(`docs/size/readings/twin-areas.md` section 9 is its reading of the faces' links; its steps
TL1 to TL4 are folded in below). Section 8 carries the lane past the closed set: the residue
the size justification ledger of 2026-12-03 leaves in the links job, and lane S10's one endpoint
grammar for the text job, as one design.

## 1. Reading

The explain report of `pico-api-coop-nostd` at the lane base `1a462b7ffa`
(`.claude/worktrees/chk-f-1129/crates/target/size-ledger/explain-pico-api-coop-nostd.json`, twin
612,644 B, driver 83,743 against zenoh-pico's 26,087). Bytes are whole bodies summed over every
area.

### 1.1 What the twin's links are

The twin's links type, as the symbols spell it:

```
IpLinks<PosixUdpSocket, PosixTcpDial, NoDial, HostGroups<PosixUdpSocket>,
        OnLent<OneFace>, WaitedByOwner,
        ClosedSet<GroupDriver<Box<dyn GroupTransport>, DriverPace>>>
```

So the unicast set is closed already: every link is a variant of `IpLink`
(`crates/wz-runtime-coop/src/ip_link.rs`: `Udp`, `Tcp`, `Tls` of no size where the build has
no secure channel, and `Added`, the group's driver), placed in a cell the session lent, read and
sent through as `IpLink` with a tag test and no table. What is still open on the twin's path:

| what | where | form |
|---|---|---|
| a group's transport | `GroupJoiner::join`, `SessionLinks::open_group` return `Box<dyn GroupTransport>`; the engine's `group::FaceDriver` is `GroupDriver<Box<dyn GroupTransport>, DriverPace>` | one heap box and one table a group; every call of the group loop on its transport goes through the table |
| a group's receive half | `GroupTransport::split_receive` returns `Box<dyn GroupReceive>`; `GroupHalves::receive` | the same, for the read |
| a listener | `SessionLinks::open_listener` returns `Box<dyn LinkListener<Pump, N>>` (`IpListener`, `IpUdpListener`, `IpTlsListener`) | one box and one table a port |
| the read's lend | `SessionDatagramLink::recv_with(&self, f: &mut dyn FnMut(&[u8]))`, `link_storage::copied_receive(&dyn SessionDatagramLink, ..)` | the session's dispatch reached through a closure's table at each datagram; the copying receive takes the link behind its table |
| the scouting window's runtime | `CoopRuntime<Clock, dyn BoxedLinkDriver>` as the runtime parameter of `ScoutWindow` and its engine | a type name only: 25 symbols, 2,261 B, name it; the window never reaches a sink |
| two count kinds of cell | `hold`/`let_go` instantiated for `OnLent<OneFace>` and for `Atomic` (`CountKind::Shared` of the ports and the groups' handles) | two copies of the cell's count paths |

The 1,376 symbols (204,094 B) whose names carry `dyn GroupTransport` carry it only because the
links type above is every engine body's parameter; the dispatch through that table is the group
loop's alone.

### 1.2 The bodies of the link form

| owner of the body | bodies | B | the largest |
|---|---:|---:|---|
| `IpLinks as SessionLinks`, the open of a link | 1 | 2,253 | `begin_initiator` |
| `StreamDriver` (`tcp/`) | 9 | 2,637 | `recv_with` 1,076, `tx_slot_send` 828, `wait_for_room` 235, `tx_slot_abort` 131 |
| `IpLink`, the tag tests | 26 | 2,467 | `tx_slot_send` 462, `waits_for_buffer` 385, `tx_slot_spare` 376, `wait_for_room` 232, `send_blocking` 156, `tx_slot_acquire` 145, its drop 144 |
| `UdpDriver` (`udp/`) | 8 | 1,530 | `recv_with` 552, `tx_slot_send` 364, `admit` 267, `tx_slot_storage` 123 |
| the dial (`dial::begin`, `dial_step`) | 2 | 1,175 | `begin` 861 |
| `IpListener`, `LinkPlace::tcp` | 4 | 1,202 | `IpListener::accept` 687, `LinkPlace::tcp` 495 |
| `TxLender::acquire`, `copied_receive` and its closure | 4 | 623 | `TxLender::acquire` 338 |
| `link_cells` count paths, two kinds | 6 | 401 | `lent_head` 129 |
| the host's sockets (`PosixUdpSocket`, `PosixTcpListener`, `PosixWaits`) | 11 | 2,798 | `drop_sent_by` 647, `open` 575 |
| the group's transport (`HostGroupTransport`, the vtable's bodies) | 13 | 826 | `split_receive` 243 |
| the group's receive (`HostGroupReceive`) | 9 | 2,317 | `await_input` 1,189, `receive` 873 |

zenoh-pico's link job on the same build: `tcp_posix.c` 1,562, `udp_posix.c` 1,497, `link.c` 1,468,
`endpoint.c` 3,154 (and `udp_multicast_posix.c` 3,188 for the group).

Two forms stand out beside the open boxes:

- **The two drivers keep the same send state twice.** `StreamDriver` and `UdpDriver` each hold a
  `TxLender` over the same store (`TxOf<N>`), a receive buffer over `RxOf<N>`, a `keeping` flag,
  the copying receive's drops and the owner's wait; each states `tx_slot_acquire`,
  `tx_slot_storage`, `tx_slot_abort`, `tx_slot_spare`, `tx_slot_claimable`, `link_mtu` and
  `link_rx_capacity` over its own copy, and `IpLink` tests the tag to reach one of them. What
  differs is the read (a stream reassembles length-prefixed batches across reads, a datagram socket
  hands one datagram and binds its peer) and the write (a stream seals the length and may owe the
  rest, a datagram socket sends whole to the bound peer).
- **The group's driver is a variant of the unicast link** (`IpLink::Added`), so each of the 26 tag
  tests carries a third arm for it; the variant exists so that a group's session sends through the
  same `SessionLinkActions` instance as a face's (`HoldsLink`), which stays.

## 2. Every implementor and caller

### 2.1 The traits

| trait | crate | implementors (non-test) | callers |
|---|---|---|---|
| `BoxedLinkDriver` | wz-session-core `link.rs` | coop: `UdpDriver`, `StreamDriver` (`tcp/`, `tls/`, `ws/`), `IpLink`, `IpDriver` (slot profile), `NoLink`, `NoStream`, `GroupDriver` (wz-session-mcu), the serial, unixpipe and ws stacks' drivers, `EitherPump`'s sink, `AppLinks`' link; posix `stream.rs`; zephyr `ZephyrUdpDriver`; tokio's writers (`TokioLinkDriverAdapter`, `UdpWriteDriver`, `TcpWriteDriver`) | the session's actions and `TxRoute` (`R::LinkSink`), `TxLease`, `reconnect` |
| `SessionDatagramLink` | wz-runtime-coop `session_drive.rs` | the same drivers, `ClosedLink`, the round's and the admission's gates (wz-capi-coop) | `LinkSession::take_input`, the faces' read (`faces.rs`), the direct read (`engine/direct.rs`) |
| `SessionLinks<N>` | wz-runtime-coop `session_drive.rs` | `IpLinks`, `EitherLinks`, `SerialLinks`, `WsLinks`, `UnixpipeLinks`, `AppLinks`, `ZephyrLinks`, `LwipLinks`, `MemoryLinks` (wz-session-mcu); tests: `SimLinks`, `DialLinks`, `Refusals`, `BookRefused` (wz-capi-coop), the fuzz target's `Links`, the faces', either's, ws', serial's, unixpipe's and mcu dial's stand-ins | `faces.rs` (open, dial, listen), `transport/state.rs` (`open_group`), `dial.rs`, the engine (`CoopLinks`) |
| `LinkSet<N>` | wz-runtime-coop `ip_link.rs` | `ClosedSet<X>`, `OpenSet` | `IpLinks` (`open_as`) |
| `GroupTransport` | wz-runtime-coop `group_transport.rs` | `HostGroupTransport` and `GroupSockets` (wz-runtime-posix, POSIX and Windows), `ZephyrGroupTransport`, lwIP's group transport (`multicast_drive.rs`), `RawEthGroup`, `AppGroupTransport`, `GroupLink<T>` (wz-session-mcu, a wrapper), `GroupSide` (wz-capi-coop, the round form), `Box<T>` (forwarding) | `GroupDriver` and `GroupTxStage` (wz-session-mcu), the engine's group face (`engine/group.rs`), the slot profile's group (`slot_group.rs`) |
| `GroupJoiner` | wz-runtime-coop `group_transport.rs` | `NoGroups`, `HostGroups<S>` (wz-capi-coop), `RawethJoiner<J, O>`; tests in `ip_stack.rs` | `IpLinks::open_group` |
| `GroupReceive` | wz-runtime-coop `group_transport.rs` | `HostGroupReceive`, `RawEthReceive`, `AppGroupReceive`, `RoundReceive` (wz-capi-coop) | the engine's group pump and seat (`engine/group.rs`) |
| `LinkListener<P, N>` | wz-runtime-coop `session_drive.rs` | `IpListener`, `IpUdpListener`, `IpTlsListener`, `EitherListener`, the serial, unixpipe, ws and app stacks' listeners | `faces.rs` (the listening face's accept) |

### 2.2 Where the open forms stay, and why

P5 (`docs/c-abi-architecture.md`): trait objects appear only at the edges a program supplies at
run time. So these keep a table, and nothing on a release build of a preset reaches them:

- `AppLinks` (`app_link.rs`): links a program registers at run time (`zext` link doors); its group
  and its listener stay boxed.
- `EitherLinks`: a choice between two stacks made at run time; its group is boxed (one table for
  the two), its listener is its own enum already.
- The tokio (AP) engine: its sinks are `Arc<dyn BoxedLinkDriver + Send + Sync>` by its own design
  (`link.rs` on `BoxedLinkDriver`); out of this ruling's scope, which is the cooperative engine.
- `OpenSet` and the round form's gates (`wz_round`): a stack another stack wraps reads its links
  behind their tables until the wrapping stacks are variants of the set (step C3).

## 3. The structure

### 3.1 The closed set, by feature

One enum of the links the build keeps, each variant present under the feature that keeps it:

| variant | type | present where |
|---|---|---|
| `Udp` | `UdpDriver<..>` (a dial's, an acceptor's, a port peer's over `LinkSocket`) | `link-udp` |
| `Tcp` | `StreamDriver<S, .., LengthPrefix>` | a stream dial (`D::CARRIED`) |
| `Tls` | `StreamDriver<T, .., LengthPrefix>` over the secure channel | `tls-mbedtls` |
| `Ws`, `Serial`, `Unixpipe` | the stream driver over their framing | `transport-link-ws`, `transport-link-serial`, `transport-link-unixpipe` (step C3) |
| `Added` | the group's driver over the build's group transport (3.2) | `group` |

A variant whose feature is off is a type of no value (`NoStream`, `NoDatagramOf<U>`, `NoLink`), so
its arm drops out of every match and costs the build nothing, as `Tls` does on the twin today.

### 3.2 The group set

`GroupJoiner` names the transport it joins (`type Transport: GroupTransport`), `SessionLinks` names
the group its `open_group` hands (`type Group: GroupTransport`), and the engine's group driver is
`GroupDriver<GroupOf<L>, DriverPace>` (`GroupOf<L> = <L as SessionLinks<LinkCount>>::Group`). A
stack that joins no group names `NoGroup`, a transport of no value. A joiner of two kinds (the host's
UDP groups and its `reth/` groups, `RawethJoiner`) names `EitherGroup<A, B>`, an enum of the two
transports that answers each call by its variant. `AppLinks` and `EitherLinks` name
`Box<dyn GroupTransport>` (2.2). Step G2 does the same for the receive half
(`GroupTransport::Receive`).

### 3.3 The listener set

`SessionLinks` names its listener (`type Listener: LinkListener<Self::Pump, N>`); `IpLinks`' is
`IpListenerOf`, an enum of `Udp` (`udp-listen`), `Tcp` and `Tls` listeners; a stack that listens on
nothing names `NoListener`. The listening face holds it by value.

### 3.4 Stream and datagram: one core, two carriages

One `LinkCore<Rx, Tx, W>`: the transmit lender and its hold, the receive buffer's store, the
`keeping` flag, the copying receive's drops, the lost cause, the first error and the owner's wait.
A carriage is the part that differs: the stream's (its framing, its owed queue, its reassembly of a
batch across reads) and the datagram's (its socket's peer binding, its stash). The link is the core
and one carriage of the set's; `tx_slot_acquire`, `tx_slot_storage`, `tx_slot_abort`,
`tx_slot_spare`, `tx_slot_claimable`, `link_mtu` and `link_rx_capacity` are answered by the core
with no tag test; `recv_with`, `tx_slot_send`, `wait_for_room` and `close_blocking` test the
carriage. The stream's hold of its send half (`TxHalf::hold`) becomes the core's for both
carriages: a datagram's sends are serialized by it as a stream's are, which a datagram socket's
whole send does not need and does not mind.

### 3.5 One cell type

Every link of the set lies in a cell of the session's link table, counted by the session's one kind
(`LinkCount`); the group's driver, held today on the heap by `HoldsLink` (`IpLink::Added`
in a `HeapCells` cell), takes a cell of the same table, and a port's peers' share and a group's
handles are counted by the same kind, so `Atomic`'s count paths leave a build whose session kind is
`OnLent<OneFace>`. After TL1b (twin-areas 9.5) a face's link lies in the face's own place, and the
link table's cell is the open set's alone.

## 4. Steps

Each step is a commit (or a few) that builds and keeps every test; each is measured on the twin and
on `pico-client-coop-nostd` after it lands. Estimates are the twin's driver area unless noted.

| step | change | crates | estimate, B | holds |
|---|---|---|---:|---|
| **G1** | the group's transport closed: `GroupJoiner::Transport`, `SessionLinks::Group`, `NoGroup`, `EitherGroup`; `GroupHalves<G>`; the engine's group types over `GroupOf<L>` | wz-runtime-coop, wz-capi-coop, wz-capi-pico (none: its types are projections), wz-session-mcu, wz-session-lwip, wz-runtime-zephyr, wz-fuzz (one `type Group` each) | -300 to -800 (the box and its drop, the table's 13 bodies inlined where called once) | the group tests of `engine/group.rs` and `tests/host_group.rs` unchanged; new: `EitherGroup` answers each call by its variant, `NoGroup` is refused unsupported |
| G2 | the group's receive half closed: `GroupTransport::Receive`; `HostGroupReceive` held by value in the group's pump | wz-runtime-coop, wz-runtime-posix, wz-capi-coop | -200 to -500 | as G1 |
| L1 | the listener closed: `SessionLinks::Listener`, `IpListenerOf`, `NoListener` | wz-runtime-coop (and one `type Listener` in each stack of 2.1) | -150 to -400 | the accept tests of `ip_stack.rs` and `faces.rs`; new: `IpListenerOf` dispatch |
| TL1a, TL1b | a face's link in the face's place, its handle a pointer that counts nothing (twin-areas 9.5) | wz-runtime-coop (`session_drive.rs`, `transport/state.rs`, `faces.rs`), wz-capi-coop (`engine/direct.rs`) | -2,500 to -4,500 | twin-areas 9.4 |
| C1 | one link core (3.4): `LinkCore` shared by `UdpDriver` and `StreamDriver`, `IpLink` answering the core's entries without a tag test | wz-runtime-coop | -800 to -1,500 | the drivers' tests unchanged; new: a lent slot's storage and its abort are the core's whatever the carriage |
| TL3 | a link opened from its plan, once (`IpLink::open_in(row, plan)`), `begin_initiator` reading the plan | wz-runtime-coop (`dial.rs`, `ip_stack.rs`) | -1,500 to -3,000 | twin-areas 9.4 |
| C2 | one cell kind (3.5): the group's driver in the link table, the port share and the group handles counted by the session's kind | wz-runtime-coop, wz-capi-coop | -200 to -400 | `link_cells` tests of each kind |
| TL4 | a face's session as fields of its place (twin-areas 9.3) | wz-runtime-coop, wz-capi-coop | -800 to -1,500 here, more in sessions | twin-areas 9.4 |
| C3 | the ws, serial and unixpipe stacks as variants of the set, not wrapping stacks over `OpenSet` | wz-runtime-coop, wz-capi-pico (`session.rs`' `ReadSocketLinks`) | 0 on the twin (it has none); the builds with them read their links with no table | the stacks' own tests |

Together -6,450 to -12,600, which is plan 5.2's -12,000 at its upper end only with TL1, TL3 and TL4,
the steps that change what a face holds. The closing steps alone (G1, G2, L1, C1, C2) read
-1,650 to -3,600: the open boxes are few on the twin, and what makes the link job 2.2 times
zenoh-pico's is the faces' holding of their links and the open's text, not dispatch.

Order: G1 first (the ruling names it, it is a type change with no behaviour, and C2 needs the
group's driver to be the build's own type); L1 and G2 beside it; TL1a before C1 (C1 moves the fields
TL1b's place holds); TL3 and TL4 after TL1b; C3 last.

### 4.1 State of the steps

Read on main at `9d23f37f95` (2026-12-07), each name a step deletes searched in `crates/`.
Section 6 is each step's record; this table is where each ended.

| step | state | commit | what is on main | left |
|---|---|---|---|---|
| G1 | done | `869d853dca` | `crates/wz-runtime-coop/src/group_transport.rs` @ `pub enum EitherGroup<A, B> {`, `NoGroup`, a `type Group` in each stack | nothing |
| G2 | done | `941bf666fb` | `crates/wz-runtime-coop/src/session_drive.rs` @ `type Group: crate::group_transport::SplitGroup + 'static;`; the half held by value (`crates/wz-runtime-posix/src/multicast.rs` @ `receive: Option<HostGroupReceive<S>>,`) | nothing |
| L1 | done | `106c92481c` | `NoListener` stands; `IpListenerOf` went with 8.5's L4 (`83c5abbc52`), whose `StreamPort`, `DatagramPort` and `LinkPort` are the ports now | nothing |
| TL1 (TL1a, TL1bc, TL1d) | done | `9a5e2f5a92`; `eeefcad617`; `a32d79d8a1`, `72b2d36060`, `61edeaedc2` | `RowLink`, `LinkRef`, `RowGate` and `RowPlace` in `crates/wz-session-core/src/row_link.rs`, `RowCell` in `crates/wz-runtime-coop/src/session_runtime.rs`; `CoopPlace` went with the closed-set step | nothing |
| C1 | done at C1a | `b59d531139` | no `LinkCore` was made (section 6, "The rest of C1"); C1a's view `LinkStores` went with `f2f16140a0`, and the stores it read with 8.5's L1 | nothing |
| TL3 (TL3a to TL3c) | done | `16bce9179e` to `adef7b721d` | `CellOwner` and `CellRef` (`crates/wz-runtime-coop/src/link_cells.rs`); the seam's kinds (`HandleKind`, `OwnedHandles`, `CountedHandles`) went with the closed-set step | nothing: the open into a place is not taken and TL3d is withdrawn (section 6) |
| C2 | withdrawn | | section 6, "C2, read against the build" | |
| TL4 | withdrawn here | | handed to U1 (section 6, "TL4, read on `adef7b721d`"): its state is S1's in `docs/design/u1-one-session-core.md` | |
| C3 | done | `1c6c222aab`, `91c0058a88` | the form it wrote (`PlacesLink`, `AddedLink`, `Kinds`, `ClosedSet`) went with 8.5's L5: a stack names the one kind its composer holds | nothing |
| the closed-set step | done | `2d2f832788` to `d0c66ac977` | none of the names section 6 lists as deleted is in `crates/` (searched: `CountedHandles`, `OpenSetLinks`, `OpenSet`, `ClosedLink`, `HeapLink`, `CoopPlace`, `HandleKind`, `OwnedHandles`, `OpenKind`) | nothing |

Totals: 8 done, 0 partly, 0 open, 2 withdrawn. Nothing of this section is left to start; what
followed it is section 8, whose steps' states are in 8.5.1.

## 5. What each build keeps

- **POSIX and Windows hosts** (`PosixLinks`, `WindowsLinks`: `IpLinks` over the host's sockets):
  the same closed set; their group is `HostGroups<S>`' `HostGroupTransport<S>`, with
  `EitherGroup<_, RawEthGroup<_>>` where the build has `raweth-transport` (POSIX alone).
- **Zephyr** (`ZephyrIpLinks`, `ZephyrStreamLinks`: `IpLinks` with `NoGroups`): the closed set,
  `NoGroup`; `ZephyrLinks` (its own `SessionLinks`, the slot node's) names `NoGroup` and
  `NoListener`. Its group session runs over `ZephyrGroupTransport` through wz-session-mcu's
  `GroupDriver<T>`, generic already.
- **lwIP** (`LwipLinks`): `NoGroup`, `NoListener`; its group drive is generic over its own
  transport already.
- **The slot profile** (`session-slot`, the MCU nodes): `IpDriver` is its closed enum already and
  `SessionLinks` is absent there; nothing changes.
- **The AP (tokio) engine**: keeps its `Arc<dyn BoxedLinkDriver + Send + Sync>` sinks (2.2).

## 6. As landed

**G1** (`869d853dca`). `GroupJoiner::Transport` and `SessionLinks::Group` name the group's
transport; `HostGroups<S>` joins `HostGroupTransport<S>`, `RawethJoiner` an
`EitherGroup<J::Transport, RawEthGroup<_>>`, `AppLinks` its own `AppGroupTransport`, `EitherLinks` an
`EitherGroup` of its two sides, every other stack `NoGroup`. The engine's group types take the
transport as a parameter (`FaceDriver<G> = GroupDriver<G, DriverPace<G>>`, `GroupFace<K, C, G>` and
the seat, pump, stage and replies with it, `G = GroupOf<L>`), and `ComposedLinks::Closed` closes the
set over `FaceDriver<G::Transport>`. No `Box<dyn GroupTransport>` is left outside tests. Measured on the twin: 581,250 to 580,977 B (-273). Tests:
`a_group_of_either_kind_answers_as_the_transport_it_holds` (`group_transport`; red if an arm of
`on_group` answers for the other side or a call falls to the provided answer),
`links_that_join_no_group_refuse_each_as_unsupported` (`group_transport`; red if `NoGroups` answers
anything but unsupported), `the_hosts_group_is_held_as_its_own_type` (wz-capi-coop
`tests/host_group.rs`; red, by not compiling, if the links or the closed set box the group).

**L1** (`106c92481c`). `SessionLinks::Listener` names the port; `IpLinks`' is `IpListenerOf`
(`Udp` under `udp-listen`, `Tcp`, `Tls`), `EitherLinks`' an unboxed `EitherListener`, and a stack that
listens on nothing names `NoListener<P, N>`. `NoListener` names the stack's pump: an uninhabited
listener generic over every pump would leave a listener that holds it beside another (`EitherListener`)
with no one pump at a concrete call. `AppLinks` and the ws, serial and unixpipe stacks keep
`Box<dyn LinkListener>` (2.2; C3 closes the wrappers). Measured on the twin with the test fix after it: 580,939 B (-38). The `Tls` arm stays in `IpListenerOf`'s match
where the build has no secure channel; its accept ends at the `NoStream` it cannot bind. Test:
`a_port_is_the_variant_its_locator_names` (`ip_stack`; red if an arm of `on_port` answers for
another variant, or a stream port is asked at every step).

**G2** (`941bf666fb`). A transport whose receive half can be taken out names its type in a trait
of the heap profile beside `GroupTransport` (`SplitGroup: GroupTransport`, `type Receive`,
`split_receive`), where the boxed `GroupTransport::split_receive` was: the transports that split
(`HostGroupTransport`, `RawEthGroup`, `AppGroupTransport`, `EitherGroup` of two that do) state it,
the ones that never reach a session's link (the slot profile's, Zephyr's, lwIP's, the MCU group
drive's) do not, so no other crate's transport names a type under a gate it cannot read.
`SessionLinks::Group` and `GroupJoiner::Transport` are `SplitGroup` where the build has an allocator.
`NoGroup` splits into `NoReceive`; the half of an `EitherGroup` is an `EitherGroup` of the halves,
which receives as its kind. The engine holds the half by value: `GroupSide<G, R>`, its `R` the
transport's half, inside `RoundReceive<R>` (now generic, no box) in the round form. Test:
`a_split_receive_half_is_handed_on_as_its_own_kind` (`group_transport`; red if an either hands a half of
the other kind, none, or one twice). Measured on the twin: 580,939 to 579,473 B (-1,466).

**C1a** (`b59d531139`). The receive buffer and the book of slots that a datagram link and a stream
link keep alike are one view (`link_storage::LinkStores`), which `IpLink` takes from its variant
(`UdpDriver::stores`, `StreamLink::stores`) and answers `tx_slot_storage`, `tx_slot_spare`,
`tx_slot_claimable` and `waits_for_buffer` through once; the link the set adds answers for its own.
Test: `a_closed_link_answers_its_stores_as_its_variant` (`ip_stack`). Measured: twin 578,799 B
(-674), client 177,433 to 177,414 B (-19). U3 so far: -2,451 B on the twin. The view is gone
since: a stream link's slot answers read a slot of a pool that the link's service gives back on
another thread under the send half's hold, so each variant answers them under that hold
(`TxHalf`) and `IpLink` forwards all four to its variant.

**The rest of C1, read against the twin's bodies.** After C1a the closed link's tag tests that
remain are the read (`recv_with` 1,076 B for a stream, 552 B for a datagram, `service`, `lost`) and
the write (`tx_slot_send` 828 and 364 B, `wait_for_room`, `close_blocking`, the stream's owed
writes), each a body of one carriage that the other has no form of: the stream reassembles a batch
across reads and owes the rest of a frame, the datagram binds its peer and sends whole. Three
answers still differ by carriage for a reason of their own and are not merged: `tx_slot_abort` (a
stream takes its send half first, since a send on another thread may hold it; a datagram's send never
keeps a slot past its call), `link_mtu` and `link_rx_capacity` (a stream's framing takes the length's
room out of the slot and the buffer). Folding the two drivers into one type with a carriage field
would move no byte the twin pays for that C1a has not: C1 is closed at C1a.

**C3, read before it is written.** Neither the twin nor the client builds a `ws/`, `serial/` or
`unixpipe/` link, so C3 moves no byte either measures; it closes the set of the builds that do
(`transport-link-ws`, `-serial`, `-unixpipe` of wz-capi-pico, where `ReadSocketLinks` is the open
set). The wrappers (`WsLinks`, `SerialLinks`, `UnixpipeLinks`) each make their driver in a cell of
the session's table and hand it behind the tables (`OpenedLink::behind_tables`, pump `HeapLink<N>`).
To close them the IP stack's added kind becomes a sum of every kind the build adds (the group's
driver and each wrapper's), `IpLink::Added` holds it, and each wrapper writes its driver in place as
its member of the sum in a cell of the session's table (the `Added` variant is today written on the
heap alone, `HoldsLink`); each wrapper's `Pump` becomes `S::Pump` and its listener and dial hand the
closed handle. The sum's members are told apart at the type level (one injection per member, keyed by
a marker, so two members of one type do not overlap). Three crates (wz-runtime-coop, wz-capi-coop's
`ComposedLinks`, wz-capi-pico's composition in `session.rs`), the three wrappers' tests rewritten
over the closed handle.

**C3, as written.** C3a (wz-runtime-coop): a wrapping stack places its link through the stack it
wraps (`PlacesLink<K, N>`). An open set places it behind its tables as before; a closed set
(`ClosedSet<X, K>`) writes it in a cell of the session's table as `AddedLink`'s variant of its kind
(`Ws`, `Serial`, `Pipe`; the group's driver stays `Held`), each kind under a discriminant of its
own, so two kinds of one type do not overlap. Each wrapper's pump is `S::Pump` and its listener is
named by type (`ListenerBeside`). C3b: `ComposedLinks::ClosedOver<K>` (wz-capi-coop) names the
closed set over the kinds, wz-runtime-posix names each kind (`PosixWsLink`, `PosixSerialLink`,
`PosixUnixpipeLink`, `WindowsWsLink`), and wz-capi-pico's `ReadSocketLinks` is closed in every
build, over `Kinds<WsLink, SerialLink, PipeLink>`, each `NoLink` where the build has no such link.
A build with none of the three kinds (`ws`, `serial`, `unixpipe` of wz-runtime-coop) keeps the
held kind itself as the added variant's field, so it writes and tests no tag of `AddedLink`'s. The
twin, which builds none, moved +279 B at C3a (579,078 against C1a's 578,799); this is the change
measured against it.

**TL1, read against the holders of a link's cells.** The step as twin-areas 9.5 lays it (a face's
link by value in the face, every other handle a pointer that counts nothing) is sound only if every
holder of such a pointer is let go of before the face drops its link. Read on this tree, three
holders are not ordered so:

- with `threads`, `DirectSlot::empty_site` may find the face's send place held by a sender on
  another thread and leave its parts (the wire, which holds the link and the actions, whose sink is
  the link) to a later `pay_site`, after `drop_link` has returned and after the next link may have
  been placed (`crates/wz-capi-coop/src/engine/direct.rs` @ `fn empty_site`, `fn pay_site`);
- with `resource-snapshot`, the face's record in the session's transport keeps a handle on the
  actions (`KernelCount` in `FaceAt::counted_by`), whose drop is the transport's and not the slot's;
- the actions are cloned into the read's records, the wire's session and each lend of the actions
  (`lend_actions`, `send_through`), and their cell outlives whichever of these goes last.

**TL1, the design (owner's ruling of 2026-11-29).** The face's row owns its link by value: the
link, its actions and their two halves are fields of the row, written by the variant's maker in
place and dropped by the row alone (`drop_link`), in the order the row's fields are declared. Every
other holder keeps no pointer into the row but a generational handle on it, the discipline of
`wz_session_core::slot_map::Handle`: the row's index and the generation the row was at when the link
was placed. The row's link generation moves at each `drop_link` (and at each placing), so a handle
kept past the link it was taken for names a generation the row no longer has. A holder resolves its
handle under the face's read slot, the one hold under which the row's link is reached; a stale
handle resolves to nothing. No drop order is then to be proved and nothing is counted:

| holder | today | under TL1 | on a stale resolve |
|---|---|---|---|
| the send place's parts a `threads` build leaves to `pay_site` | `FaceHeld<DirectParts>`: the wire, holding counted handles on the link and the actions | the parts hold the link's handle (row, generation) and no link; `pay_site` drops them as it does, which drops no link | a send that takes the place and resolves a stale handle finds no link and is answered as one to a face whose link went (`LinkSendOutcome::Dropped(WriterGone)`, the answer a closed link gives today); the parts are dropped by `pay_site` unchanged |
| the snapshot's count of the kernel (`resource-snapshot`) | `KernelCount`, a clone of the actions handle in `FaceAt` | `FaceAt` keeps the handle; the snapshot resolves it when it reads the count | the face's kernel is read as having no link: the snapshot counts nothing for it, as it counts a face whose link is down |
| the actions' clones (the read's records, the wire's session, each lend in `lend_actions` and `send_through`) | counted handles on the actions' cell | the records and the wire's session keep the handle; a lend resolves it for the length of the lend and hands the actions out by reference, so no lend outlives the hold it was made under | the record is dropped unread (the link it would dispatch to is gone); a lend answers what a lend over no link answers today (`FanoutError` or nothing sent, as each caller handles a face that is down) |

The `threads` build: the read slot is the face's lock already (`FacePlace`), and a send on another
thread takes the place before it resolves, so a resolve and `drop_link` never run at once; the
generation is a word of the row read and written under that hold, not an atomic. The single-thread
build has no deferred parts (`empty_site` drops at once) and resolves under the same slot. The
`resource-snapshot` build reads the count under the session's lock, which holds the faces' rows
still; the open set (`OpenSet`, the round form) keeps its counted cells, since its links are
reached by tasks outside the faces' slots. What goes: the closed set's `heap_link` claim of a link
cell and its refusals, `ClosedLink`, the actions' cell of the session's table (the row holds them),
`OneFace`'s counted handles for the closed set, and every clone and drop of them. TL3 writes the
link from its plan into the row's field; TL4 makes the kernel and the link state the row's fields,
which TL1's actions already lie beside. All three wait for the face records to hold each face's
tables (lane K1b), whose record they edit.

**TL1, read on K1b (`6538d56277`) for its steps.** The twin is the direct form with each face's
send place apart (`threads` and `listen` without `wz_round`, so `wz_face_places`: the twin's
features require `THREADED` and `COOP_LISTEN`, `scripts/lib/capability_cost_gate.py` @
`Case("pico-api-coop-nostd"`). In that form a link is reached under three different holds, and
the table above names only one of them:

| who | reaches the link by | holds |
|---|---|---|
| the read (`DirectSlot`): the pump steps it | the pump's `ClosedLink` | the face's slot |
| a publish's leg (`direct::on_face_legs`) | the wire's actions' sink, in the parts | the face's send place alone: "with nothing of the session held" |
| every other operation (`live_on_link`, `hold_faces`) | the same | the send place, then the session's lock |
| `drop_link` | drops the pump, then empties the place | the slot and the session's lock; the place only by a try (`empty_site`), owed to `pay_site` when held |

So "resolve under the face's read slot" does not exclude a publish leg, which holds the send place
and not the slot. The rule TL1 is written to instead: a holder resolves its handle under the hold it
reaches the link by (the slot for the read, the send place for a send); the generation moves in
`drop_link`, under the slot and the session's lock, so a send that holds the place and resolves
after it finds no link (`LinkSendOutcome::Dropped(WriterGone)`) though the link's bytes still lie in
the row; and the link is dropped only by a holder of both the slot and the place: in `empty_site`
when its try takes the place, else in `pay_site`, which waits for the place with the slot held and
the session's lock let go. The parts (`DirectParts`) are moved (`FaceHeld` is a value, gathered in
a frame and moved into the place or into `site_owed`), so the link cannot lie in them by value: it
lies in the face's row (`DirectFace`, which stays where it lies for the engine's life), and the parts
keep a handle.

**The place owed a drop.** `place_link_session` drops the last link and places the next in one look
(`slot.drop_link`, then `place_wire`). Where `empty_site` found the place held, the row's link is
still occupied when the next is to be placed. Two answers, and the one taken:

- two link places in the row, chosen by the generation's low bit, the owed one paid before a third
  placement: every face pays a second link's bytes for a case that arises only while a send is in
  flight on another thread at the instant its link is lost;
- one place, and a placement that finds it owed waits for `pay_site`, which the same read step runs
  as soon as the session's lock is let go: the opened link waits in the slot's `opened`, as a dial's
  link already waits there until its handshake is begun. Taken: the frequent path pays nothing, and
  the wait is one lock's length. Until TL3 the made link waits as a value and is moved into the row
  at the pay; with TL3 what waits is the plan (the socket), and the link is written from it into the
  row once the place is free.

**TL1's steps.** Each compiles on its own, keeps the existing tests, and adds its own:

| step | crate | what | its tests |
|---|---|---|---|
| TL1a | wz-runtime-coop | `row_link`: the row's link place (`RowLink<E>`: the link's bytes, the generation as a word of the face's lock kind, empty, live or owed) and its handle (`LinkRef<E>`: the row and the generation); `place`, `retire` (the generation moves, the bytes stay), `drop_retired`, `resolve` | a stale handle resolves to nothing; a retired link is dropped once, by `drop_retired`; a place owed a drop refuses the next |
| TL1bc | wz-session-core, wz-runtime-coop, wz-capi-coop | one step (TL1b alone has no owner a handle that counts nothing could point into): `DirectFace` holds a `RowGate`; the actions of its link send through a `RowPlace` on it (`CoopPlace::Row`); the link's bytes stay in their counted cell, kept by the face's send part (`RowCell`) until the parts go; the gate is retired as the pump goes | a stale handle resolves to nothing; a handle retires its own generation alone; a sender that holds the place across the retire finds the link gone and the bytes go only after it let go; a `RowCell`'s drop retires its own link alone |
| TL1d | wz-capi-coop | the actions are a field of the row beside the link (their cell of the session's table goes); the records' and the wire's session's handles and `KernelCount` keep a handle on the row, and a lend resolves it for the lend's length | a record of a dropped link is dropped unread; the snapshot counts nothing for a face whose link went |

TL3 then writes the link from its plan into the row's place (no move at the pay, no made link
waiting), and TL4 makes the kernel and the link's state fields of the row beside TL1d's actions.
What TL1 removes from the twin: the closed set's `heap_link` claim and its refusals, `ClosedLink`,
the actions' cell, and every count of `OneFace` on the closed link's and the actions' cells. Not
estimated in bytes: read off the twin's explain before TL1b and written here with it.

**TL1a** (wz-runtime-coop `row_link`). `RowLink<E, W>`, the row's link place: the link's bytes and
one word of the face's lock kind (`W: WordCell`, an atomic where the faces are reached from several
threads) holding the generation and the place's state, empty, live or owed. `place` writes a link at
a new generation and answers its handle (`LinkRef<E, W>`: the row and the word it was placed at,
`Copy`, counting nothing), refused with the link handed back while the place is live or owed;
`retire` moves the generation and leaves the bytes; `drop_retired`, unsafe, is the drop a holder of
every hold the link is resolved under makes; `resolve` answers the link while the word is the
handle's. No caller yet: no body of the twin moves (removed: none, 0 B). Tests:
`a_stale_handle_resolves_to_nothing` (red if `resolve_word` reads the bytes without comparing the
whole word, or `retire` leaves the generation), `a_retired_link_is_dropped_once_by_drop_retired`
(red if `drop_retired` drops a live place or leaves the state owed, or the row's drop drops an
empty one), `a_place_owed_a_drop_refuses_the_next` (red if `place` tests only for a live link),
`a_row_of_an_atomic_word_keeps_the_same_generations`.

**TL1b, read before it is written: not taken.** The step as the table lays it (wz-runtime-coop
alone, the pump and the sink as `LinkRef`s, a stale send answered `WriterGone`) does not fit the seam
the sink crosses:

- The sink is the runtime's `SessionRuntime::LinkSink` (`crates/wz-runtime-coop/src/session_runtime.rs`
  @ `type LinkSink = crate::link_cells::CellRc<D, K::LinkCount>;`), and the session core reaches the
  driver through it by `fn link_driver(sink: &Self::LinkSink) -> &Self::Driver;`
  (`crates/wz-session-core/src/link.rs`), which cannot answer "no link". It is called at 137 places,
  most of them in wz-session-core (`reconnect.rs` 78, `session_actions.rs` 34, `transport_tx.rs`
  17). A sink that resolves to nothing needs that call fallible, or the actions handed the link as a
  parameter of each send (twin-areas 9.3's TL1 text): either is a change of wz-session-core's
  actions, the crate lane U1 is folding the engine into, not of wz-runtime-coop.
- Resolving without the generation (the bytes cannot be dropped while the place is held) keeps
  `link_driver` infallible but is not the TL1 rule: a stale send would reach the retired link as a
  counted handle does today, not `WriterGone`.
- The closed set's sink type is one for every link it holds: the group's driver
  (`IpLink::Added` through `HoldsLink::hold`, `crates/wz-runtime-coop/src/ip_link.rs`, a cell of
  the heap) and the wrapping stacks' links (C3's `PlacesLink`, cells of the session's table) share it
  with the faces' links. A `LinkRef` sink needs a `RowLink` for each of them too, which the steps
  above do not place.

What TL1b waits on: the form of the session core's send over a link that may be gone (a fallible
`link_driver` or the link as a parameter), decided with U1, and a row for the group's driver and the
wrapping stacks' links. TL1c and TL1d stand on TL1b.

**TL1b, the seam as decided (main session, 2026-11-30).** K4c gave the send its fallible form
(`SessionRuntime::LinkPlace`, `hold_link`, a stale place answered `WriterGone`), but the place still
comes into `LinkTx` through `place_link(sink: LinkSink)`, and `link_driver(&LinkSink) -> &Driver`
cannot miss: a row's link is not reached soundly past it. The cooperative callers left are
`LinkSeed::open` (`session_actions.rs`, the ends a stats slot is labelled with) and wz-session-mcu's
`GroupTransmit::driver` (`group_drive/lent_tx.rs`). Taken: U1's K4e lands first. It removes
`link_driver`, `LinkSeed::open` reads the ends from `PlacedFacts`, and `lent_tx` resolves through
the hold. TL1b lands on K4e, and TL1c and TL1d after it. `LinkSink` was to go with it and stays
(K4e as built, `b8940155a2`): it is the type a link is handed to a session in
(`crates/wz-session-core/src/link.rs` @ `type LinkSink: Clone;`), which the cooperative runtime
names as a sink never handed (`crates/wz-runtime-coop/src/session_runtime.rs` @
`type LinkSink = NoLinkSink;`; under `session-slot`, `type LinkSink = SlotSink<D>;`) and the tokio
runtime as its counted driver.

The place TL1b binds: `CoopRuntime<C, D, K>` names one `LinkPlace` for every `D`, and `D` is
`?Sized`. The open set's is `dyn BoxedLinkDriver`, `LentRuntime`'s a sized driver in a cell of the
heap, the closed set's `IpLink`. So the place is an enum, `CoopPlace<D, N>`: `Cell` (a counted
handle on a cell, as today) and `Row` (`RowPlace<D, W>`: the row's gate word, the generation and a
pointer to the link's bytes as `D`, the row's link type erased to `D` where the link is placed). The faces' links, the group's driver (in
the group face's row) and a wrapping stack's link (`PlacesLink`, in the row of the face it serves)
are placed `Row`; a stale handle answers `WriterGone`; a retired link is dropped only by a holder of
the face's slot and its send place.

**The enum is a transition, not the end state.** U3's end is the closed set: one cell type and no
`dyn` on a cooperative build's path. The `Cell` arm and the open-set `D` (`dyn BoxedLinkDriver`)
leave in the closed-set step, which closes every sink a cooperative build holds into the set; a
build that still names `CoopPlace::Cell` after that step is a defect of this lane, not a form it
keeps.

**TL1bc, as written** (one step, main session's ruling of 2026-11-30: soundness over the table's
crate scope). A handle that counts nothing must point into something that outlives every copy of
it, and before the face holds its link the closed set's link lies in a counted cell whose last
handle may go while a send on another thread holds the face's place (`DirectSlot::empty_site`
owing the parts to `pay_site`). So TL1b and TL1c are one step, in three crates:

- wz-session-core `row_link`: `RowGate<W>`, a row's gate on a link whose bytes lie apart (the
  generation and whether it is live, one word of the face's lock kind), and `RowPlace<D, W>`, its
  handle (the gate's word, the generation, a pointer to the bytes as `D`), which resolves to the
  link while the gate holds its generation and reads the gate's word alone after; `RowPlace::retire`
  moves the gate only while it still holds the handle's generation. `session_actions`:
  `SessionLinkActions::build_placed`, the bundle over a place its holder made (`build_held` is it
  over `place_link`).
- wz-runtime-coop: the cooperative `LinkPlace` is `CoopPlace<D, N, W>` (`Cell`, a counted cell, as
  before; `Row`, a `RowPlace`), `LinkHold` stays `&D`. `RowCell<D, N, W>` is the cell of a link
  placed in a row as its face keeps it: its drop retires the gate (its own generation alone) before
  the cell goes. `TransportState::place_wire` takes the owner's gate (`PumpPlace::gate`), places
  the link there and hands the cell back (`PlacedWire::held`); `make_wire` (a task's link) places
  none.
- wz-capi-coop `direct`: `DirectFace::gate` (`FaceGate`), in the face, which stays where it lies
  for the engine's life. `place_link_session` places each link there, keeps the gate's handle in
  the slot (`DirectSlot::placed`) and the cell in the send part (`DirectParts::_held`, declared
  after the wire, so the actions go before the link). `DirectSlot::drop_pump`, the first thing
  `drop_link`, `let_go` and the slot's drop do, retires the gate. Past `drop_link` the link's
  bytes are kept by the parts the place still holds, and by nothing else of the read's (the pump,
  the records and the gates went with the pump); with `threads` a place found held owes them to
  `pay_site`, which takes the place once the sender let go and drops them. A send that holds the
  place across the retire resolves no link and answers `WriterGone`; the snapshot's
  `KernelCount`, which keeps the actions past the parts, resolves nothing.

What it removes: the direct engine's actions keep no counted handle on their link (`LinkTx`'s
place is the face's gate), so a send there clones no handle and the link's cell is let go of by the
face alone. Bodies and bytes: not measured here; read off the twin's explain at the merge.

What stays, and where it goes: the link's bytes stay in their counted cell (the stack's
`heap_link` claim), read by the pump and the gates through counted handles as before. TL3 writes
them into the face's row; then `RowCell`, the parts' hold of the cell and `site_owed`'s carrying of
the bytes to `pay_site` go, and the gate becomes the row's own word (`RowLink`). The `Cell` arm
goes in the closed-set step (above). Tests: `a_stale_gate_handle_resolves_to_nothing` (red if
`resolve` does not compare the whole word, or a retire or placement leaves the generation),
`a_handle_retires_its_own_generation_alone` (red if `RowPlace::retire` moves the gate whatever it
holds), `a_gate_handle_reads_the_link_as_a_trait_object`,
`a_sender_that_holds_the_place_across_the_retire_finds_the_link_gone` (the `threads` order:
place held, retire, stale send `None`, bytes let go of after the sender; red if `resolve` reads
the bytes before the word, which a run under Miri reports as a read of the freed box),
`a_row_place_resolves_until_its_row_retires_the_link` and
`a_row_cell_retires_its_own_link_as_it_goes` (wz-runtime-coop `session_runtime`; red if
`hold_link` resolves a row's place without its gate, or a `RowCell` leaves the gate live on bytes
let go of, or retires a later link).

**TL1d, read before it is written: not taken.** The step as the table lays it (the actions and
their two halves a field of the face's row, their cell of the session's table gone, the records',
the wire's session's and `KernelCount`'s handles on the row) is the first step that writes bytes
into the row, which TL1bc stepped around by leaving the link's bytes in a counted cell the parts
keep. Read on `a5ce1741c2`, three seams have no form yet:

1. *A placement while the last link's parts are owed.* `place_link_session` drops the last link
   and places the next in one look, under the session's lock
   (`crates/wz-capi-coop/src/engine/direct.rs` @ `fn place_link_session(`: `slot.drop_link`,
   then `place_wire`). With `threads`, `empty_site` that finds the face's send place held leaves
   the parts in it (`site_owed`), and their wire keeps the last link's actions
   (`LinkSession::actions`, a counted handle) until `pay_site`. With the actions in the row, the
   next link's actions cannot be written there while the place is owed. "The place owed a drop"
   above took the answer (the made link waits in `slot.opened` until the pay), but neither caller
   has a way to say "later": `begin_handshake` answers the life `HandshakeBegun` or
   `HandshakeRefused`, and after `DialMade` the life's dial stage is `Made`, which runs no
   deadline and asks for the handshake only once (`crates/wz-session-core/src/link_life.rs` @
   `fn dialing(`); `take_link` (`listen`) places or takes the face out. And `let_go` forgets an
   owed emptying (`site_owed = None`), leaving the parts in the place until it is next filled, so a
   row whose actions those parts hold would stay occupied with no pay to come.
2. *The handle the pump keeps.* The pump holds the actions as `SessionHandle<C, D, K>`
   (`crates/wz-runtime-coop/src/session_drive.rs` @ `pub struct LinkSession<`), the runtime's
   `ActionsHandle<T>`, which the session core asks to be
   `Clone + Deref<Target = SessionLinkActions>` (`crates/wz-session-core/src/link.rs` @
   `type ActionsHandle<T: TimeSource>`), and the statechart's binding keeps a clone of it
   (`SessionActionsBinding::inner`, `session_actions.rs`). The cooperative runtime binds it to
   `CellRc<SessionLinkActions, LinkCount>` (`session_runtime.rs`), one type for a task's link
   (`make_wire`, the round form) and a face's (`place_wire`). The pump, its binding and the read's
   records go in `drop_pump`, before the parts could let the row's actions go, so a pointer that
   counts nothing is sound for them; naming one needs a second form of the runtime's handle.
3. *The snapshot's last reading of a link.* `KernelCount` keeps the actions so that a link let go
   of is retired by what it counted (`crates/wz-runtime-coop/src/faces.rs` @ `fn relink(`,
   `fn drop_face(`, `fn end_faces(`: `receive_ledger.retire`), which keeps the session's reading
   from falling when a link goes. A `KernelCount` that resolves through the face's gate reads
   nothing once `drop_pump` retired it, so every retire of a record's reading must come before
   the read's `drop_link`. `end_handshake` and `lose` order it so (the record set `Idle` first);
   `take_out` does not (`slot.clear`, then `core.remove_face`), which loses the count wherever the
   record still holds a wire there.

The forms proposed, each to be ruled before a line is kept:

- For 1: a word of the row says whether its actions are present, set at the placement and cleared
  by the parts' drop of them (the parts keep a guard that drops the actions in place, declared
  before `_held`, so the actions go before the link). A placement that finds the actions present
  leaves the made link in `slot.opened`, marks the handshake owed and answers the life nothing
  (`Tick`: the dial stays `Made`); the read's next look, after its pay, begins the handshake and
  answers the life then. `take_link` pays the face's place before it takes the session's lock
  (the slot is held, the lock is not). `let_go` empties the place where it is not held and owes
  it otherwise, as `empty_site` does, instead of forgetting it. All of it is the direct engine's;
  `link_life` is not changed.
- For 2: the runtime's handle becomes `CoopActions { Cell(CellRc<..>), Row(PlacedRef<..>) }`, as
  `CoopPlace` is for the link, a transition that leaves with the `Cell` arm; the pump, its
  binding and the records hold `Row`. The wire's session and `KernelCount` hold a gate handle on
  the actions of the same generation as the link's (a `RowPlace` made beside the link's,
  `RowPlace::beside`), which resolves to nothing once the gate moved; every reader of
  a wire's actions (34 reads of `.actions` in `engine.rs` and `engine/`) answers a face whose link went as it answers
  a face that is down. The other form, the handle a place the pump resolves per step as K4c made
  the link's, changes the session core's seam for every runtime.
- For 3: `take_out` sets the record `Idle` before `slot.clear`, and `drop_link` asserts in a
  debug build that the face's record holds no wire.

Every later step stands on 1: TL3 writes the link's bytes into the row and meets the same owed
placement, and the closed-set step (the `Cell` arms) waits for TL3. What TL1d removes once ruled:
the actions' table in the direct form (`TransportState::actions_cells`, the arena's third cell
table, `ActionsCell`'s cell bytes in `engine.rs`); the round form keeps it, its links being
tasks. The face's row grows by an `ActionsCell`, which the arena's tests read off `size_of`.

**TL1d, as ruled (main session, 2026-12-01) and as landed.** The three forms above were ruled on
the long-term basis; the step itself had landed on 2026-11-30:

- *1, approved as proposed* (`a32d79d8a1`): the row's word `actions_placed` says whether the last
  link's actions are present, set at the placement and cleared by the parts' drop of them; a dial
  placed over present actions waits `Made` with its handshake owed (`handshake_owed`) and the look
  after the pay begins it; `take_link` pays the place before the session's lock; `let_go` owes its
  emptying. `link_life` is unchanged.
- *2, the handle* (`72b2d36060`, `61edeaedc2`): a place the pump resolves per step is rejected,
  as it moves the session core's seam for every runtime. `CoopActions` keeps its `Cell` arm only
  while a real user holds it, and two do: the task form's links (`TransportState::make_wire`,
  `wz_round`) and every session whose actions lie on the heap or in a cell of their own
  (`owned_session::held_actions` for the drive loop's sessions, wz-session-lwip and a group's
  driver; `SessionRuntime::wrap_actions`). Those two are the debt that retires `Cell`, paid in the
  closed-set step (below); a direct face's actions are `Row` alone.
- *3, approved*: `take_out` puts the record `Idle` before `slot.clear` (`61edeaedc2`), and in a
  debug build `drop_link` asserts that the face's record holds no wire, written on lane U1's row
  layout (`orw-s3-1130`: `DirectFace`, `LinkRx`, the pump's `PumpRows`) in the commit after this
  note.

**Retiring `CoopActions::Cell`, as ruled (main session, 2026-12-01).** Each holder that still makes
`Cell` moves onto an owner's place, one commit for each, and the arm goes with the last:

- *The task form's links* (`TransportState::make_wire`, `wz_round`, ruling b1): the link's end
  (`RoundEnd`'s owners, which the face's `OwedSlot` keeps until the task's pass is over) owns the
  actions' cell uncounted, and every handle on the actions is `Row`. The wire drops its session
  before its end, and the task's handles go with the task before the owners. The snapshot's
  `KernelCount`, which keeps a reading past the wire, holds a gate handle that resolves to nothing
  once the owner retires the gate, as the direct form's does.
- *The sessions the drive loop spawns* (`owned_session::held_actions`, wz-session-mcu's nodes,
  wz-session-lwip, a group's driver, `SessionRuntime::wrap_actions`; ruling a2): the session's own
  holders (its pump, its binding, its records) hold `Row` into the owner's cell, and the program is
  handed a generational handle on the gate beside the actions, whose reads can fail. The open set's
  promise that a send through a handle kept past the session finds no link and answers that its
  writer went is then a type the program handles, not a count that keeps the actions alive. The
  callers in wz-session-mcu and wz-session-lwip and the app layer's event sinks take the fallible
  read. Keeping `Cell` for this profile, or a counted program handle (`SlotRef`'s form), were the
  choices not taken.

**Where the program's handle reads its gate (ruling g2, main session, 2026-12-01).** A gate beside
the actions in the owner's cell is freed with them, so a handle kept past the session could not
read it. The gates of the sessions a drive loop spawns lie in a table its runtime owns (lent cells,
as the engine's session tables are), one slot for each session, each with a generation; the
program's handle is the slot and the generation, counts nothing, and reads the actions only while
the slot holds that generation. That the table outlives every handle is a rule of the types: the
handle borrows the table's owner, or the table is `'static` where its runtime is (an MCU's
executor, so a fixed table falls out of the same model). The number of slots is the runtime's
configured bound on its sessions, and an open past it is refused naming that bound. A program
closure that outlives a call (an event sink) takes its handle from the runtime it lives under.
A gate in its own counted cell, and a process-wide table of its own bound, were the choices not
taken.
Each runtime form keeps its own sizing rule (ruling r1): a reserved runtime
(`CoopRuntime::try_reserved`) lays out `rows.tasks` slots and refuses an open past them naming
that bound; a growing one (`CoopRuntime::try_new`) grows its table in chunks that never move, as
its task table grows with no bound; the slot profile's static runtime holds a fixed table.

**The bundle a runtime wraps by value (ruling w1, main session, 2026-12-01).** `wrap_actions`, the
seam `SessionLinkActions::new_generic` and `joined` make a session's handle through, has no runtime
and no holder: a cooperative handle names a row somebody keeps and counts nothing, so there is no
owner to make one of a bundle by value. It leaves `SessionRuntime` for a capability of its own,
`WrapsActions` (wz-session-core `link`), which the tokio runtime and the core's test runtime
implement and the cooperative runtime does not: the constructors that need it do not compile over
a runtime that cannot answer them. Answering `HeapRefused` from the cooperative runtime, which
names a refusal that is not one, was the choice not taken.

With that the `Cell` arm had no maker left and went: `CoopActions` is one reference that counts
nothing (`PlacedRef`), `Clone` and not `Copy` so that code written once for the slot profile's
counted handle and for this one clones and lets go of a handle alike.

**TL3, read on int-1130b (`567bb8cb0e`).** TL3 writes the made link into the face's row; it is
not a plan step alone, because what reaches the link today is three counted handles on one cell
that the stack claims, and none of them is the engine's to choose:

- the stack claims the cell: `IpLinks::begin_initiator` and a port's accept open every variant
  through `LinkPlace::tcp`, `tls` and `udp` into `LinkPlace::cells` (`N::Cells`, the session's lent
  table, copied into the stack's `LinkShape` at `lend_cells`), and `SessionLinks::begin_initiator`
  (`to: Locator`) names no place, so no caller can hand it the row's;
- the pump reads the link through `PumpFields::link` and the gates' `gated_link`, a
  `CellRc<K::Link, N>` (`crates/wz-runtime-coop/src/transport/state.rs` @ `struct WireBuilt`);
- the send reaches it through the gate since TL1bc, and `RowCell` keeps the cell for that.

So TL3 is twin-areas 9.5's TL1a and TL1b (the handles of `OpenedLink`, `SharedPump`, `PumpFields`,
the gates and `Wire` generic over a handle that counts nothing, and `ClosedSet`'s handle a pointer
into the face's place) followed by the open into a place: `SessionLinks::begin_initiator` and the
listener's accept take the place the variant is written in, which every stack of 2.1 implements
(a dozen implementors and their test stand-ins). The plan half of TL3 (an endpoint read once into a
`Copy` value at the open) is apart from both and moves only the dial's re-reading of its text.

The stages, each a commit that builds and keeps its tests (the main session's ruling of
2026-11-30: written without a compiler, each compiled on a check tree before the next; TL3b and
TL3c in their narrower form, below):

| stage | change | crates |
|---|---|---|
| TL3a | the handle a pump shares its link by named by the stack (`SharedPump::Handles`, a `HandleKind`), `CountedHandles` (`CellRc`) for every stack: the seam, no byte moves | wz-runtime-coop (`session_drive`, `faces`, `transport`, `transport/state`, `ip_link`, `either_links`), wz-capi-coop (`CoopLinks`), wz-session-lwip, wz-fuzz |
| TL3b | a second kind, `OwnedHandles`: the sink is the link's one owner (`CellOwner`), the pump's, the gates' and the face's handles are references that count nothing (`CellRef`); `ClosedSet<X, K, H>` takes the kind, `IpLinks::closed_as` composes it by type; `RowCell` holds the stack's sink, so where it is the owner its drop lets the link go | wz-runtime-coop |
| TL3c | the direct form composes its closed set over `OwnedHandles` and `CoopLinks` pins that kind; every count on a face link's cell and the clones in `place_link_session` and `build_wire` go | wz-capi-coop |

The open into a place (`SessionLinks::begin_initiator` and `LinkListener::accept` given where the
link is written) is not taken: a direct face's link already lies in a cell of the session's lent
table, one a face, so the place moves nothing the twin pays for; what TL3 removes is the counting.
TL3d (the plan read at the open) is withdrawn: the dial reads its text before any socket now, and a
row of parsed targets beside the texts costs memory and moves no byte.

**What makes a reference sound** (`crate::link_cells::CellOwner`, the argument at the type). A
`CellRef` is read only while its owner lives. No lifetime can say so: the owner and the
references are kept by holders the type system does not relate (the face's pump in its read slot,
its wire's facts and the owner in its send part, `DirectParts`). So it is checked: the owner writes
a generation in its cell's count word that no other owner in the process had (a debug build; one in
every build else) and clears it before it lets the value go, and every read through a reference
asserts in a debug build that the word holds the generation it was made under. A reference read
after its owner went finds the word cleared, or holding the next owner's generation, and the read
is refused before the value. The order that keeps every read inside the owner's life is the one
TL1bc already holds: `DirectSlot::drop_pump` retires the gate and drops the pump with its
references before the parts go, and `DirectParts` drops its wire (the facts' reference) and the
row's actions before `_held`, the owner. Tests: `an_owner_gives_its_cell_back_once_whatever_references_it_made`,
`a_reference_that_outlived_its_owner_is_refused_on_its_read` (`link_cells`; the owner dropped
first, the next owner of the same cell placed, the stale read refused),
`a_row_cell_that_owns_its_link_lets_it_go_once_in_the_faces_order` (`session_runtime`),
`owned_links_are_given_back_by_their_sink_alone` (`ip_stack`).

**TL3 as built** (`16bce9179e` to `adef7b721d`). TL3a, TL3b and TL3c as the table above lays
them; the direct form composes its closed set over `OwnedHandles` (`LinkHandles`, `FormLinks` in
wz-capi-coop), the task form stays counted, and every other stack of the direct form (the test
stacks, `AppLinks`, `EitherLinks`) keeps counted handles through `WireOf` and `LinkTxOf`. Test of
the whole: `a_session_over_owned_closed_links_meets_the_stand_in_again_after_a_loss` (wz-capi-coop
`tests::sim`; the same walk over counted links first, as its CONTROL). Bytes: read off the twin
at the merge.

**TL4, read on `adef7b721d`: no step left here.** What TL4 moves into the face's row is there
already: U1's actions-in-the-row (`ActionsRoom`, `PlacedActions`) holds the actions with the link's
state and the session's kernel beside them in the row, reached by references that count nothing
(`PlacedHalves`). What twin-areas 9.3 still names under TL4 is the locks of those halves' values
(`R::Local`, the words), and those are not a cost a row's hold can take over: with `threads` a face
is reached under two holds, the read's slot (the pump's step: acknowledgements, keepalives, the
lease) and the send place (every send: sequence numbers, lent slots), and both write the link's
transmit half and the kernel. Taking the locks out needs either one hold for both, or the halves
split by the hold that writes each field; either is the session core's form, U1's lane (S1's rows
by lock). Without `threads` the locks are already the confined form's cells. TL4 is handed to U1.

**The closed-set step, read on `adef7b721d`.** `CoopPlace::Cell` and `CoopActions::Cell` are
reached by every cooperative session that is not a direct face's: the task form's links
(`TransportState::make_wire`), and every session the drive loop spawns over an open set
(`session_drive::spawn_session`, `LinkSession`): wz-session-mcu's nodes (`admin_node`,
`client_node`, `dial`, `app_layer`, `slot_host`, `group_drive`), wz-session-lwip,
wz-mcu-session-acceptor and wz-capi-coop's admission tests. (wz-capi-core's faces are not among
them: that crate runs on the tokio runtime and names no cooperative session.) Their stacks are open sets
(`OpenSetLinks`, `D = dyn BoxedLinkDriver`), so the step is not one of this engine's types: each of
those runtimes holds its link by a counted handle because its session's actions and its task share
it with no row between them. Closing them is, for each: its stack a closed set of its own type (the
`D` of its runtime), its link held by one owner (the task's pump, the node's slot) with the gate the
actions resolve through kept beside the actions, in their cell, which outlives every handle on
them. That is a change of every node of wz-session-mcu and wz-session-lwip and of the drive loop's
spawn, measured on the MCU builds rather than the twin (the twin holds no such session), and the
order between it and the MCU lanes is the main session's to set.

**The closed-set step as built so far** (`f1368e8c3f` to `1cdde10caf`). The spawn seam is
`owned_session` (wz-runtime-coop): `owned_actions` builds a session's actions in one heap cell
with the gate they send through (`GatedActions`), over a link its sink owns; `OwnedPump` holds
the session's pump and the link's hold, pump first, and is only stepped, never lent out, so no
pump can read a link another hold owns; `spawn_owned_session` is the task that steps one. A
stack's own link type is owned by `ip_link::owned_link` (checked: a cell two handles share is
handed back). wz-session-lwip opens its links as a closed set one owner holds
(`OwnedLwipLinks`, each link the driver and the lwIP link in one cell,
`LwipOwnedLink`), and wz-mcu-session-acceptor's topology hands the e2e an owned link
(`AcceptorTopology::acceptor_link`), read once more as the session ends (`session_ended`);
the Zephyr image moved with it. Tests: `an_owned_pump_steps_its_session_and_lets_its_link_go_once_as_it_is_dropped`,
`a_link_is_owned_only_as_the_one_handle_on_its_cell` (`owned_session`),
`an_owned_link_is_let_go_by_its_sink_and_frees_its_port` (`owned_links`),
`an_acceptor_with_no_room_for_its_link_is_never_established_and_its_peer_is_silent`
(wz-mcu-session-acceptor). Left at that point, and closed below ("The closed-set step closed"):
wz-session-mcu's nodes, the task form's links
(`TransportState::place_link`, its `CoopPlace::Cell` arm) and wz-capi-coop's admission tests;
`CoopPlace::Cell` goes once the last of them is closed.

**C2, read against the build.** The twin's lock kind is `LinksLent<ManyThreads>`: the port a
`udp/` listener shares among its peers' links, and a group's handles, are reached from faces on
several threads, which is why `OneFace::Shared` is `Atomic`. Counting them as the face's kind would
make those counts unsound; C2 is withdrawn.

**The closed-set step closed** (`2d2f832788` to `d0c66ac977`). Every cooperative link of every
stack is held by one owner, the session's sink, and read through references that count nothing, in
both forms of the engine and in wz-session-lwip, wz-session-mcu, wz-mcu-session-acceptor, the
Zephyr image and the coop fuzz target. With no second kind of handle or of open set left, the seams
that named the kind went with the counted forms.

What was deleted:

| what | where it was |
|---|---|
| the counted handles: `CountedHandles`, the `CellRc` and `Rc<T>` pumps, `OpenSetLinks`, `OpenedLink::behind_tables`, the counted `DynLink::into_dyn`/`into_facts` and `DynSink::into_dyn_sink`, `faces::Wire::new` | wz-runtime-coop `session_drive`, `faces` |
| the counted sets: `OpenSet`, `ClosedLink`, `closed_opened`, `ClosedSet`'s handle parameter, `IpLinks::closed_as`, `HeapLink`, `IpLink::variant` | wz-runtime-coop `ip_link`, `ip_stack` |
| the counted spawns and sends: the held spawn, `spawn_held_session_with_router`, `router_held_task_bytes`, actions over a counted sink, `CoopPlace` (both arms), the counted `LinkSink` | wz-runtime-coop `session_drive`, `session_runtime` |
| the handle-kind seam: `HandleKind`, `OwnedHandles`, `Kept`, `SharedPump::Handles`, `HandleOf`; the `H` of `RowCell`, `GatedHold`, `faces::Wire`, `LinkCalls`; wz-capi-coop's `LinkHandles`, `HandlesOf` and the `H` of its `Wire`, `RoundOwners`, `RoundEnd`, `LinkTx`, `Again`, `direct::{Held, HeldFaces, FaceTx}` | wz-runtime-coop, wz-capi-coop |
| the open-set seam: `OpenKind`, the `F` of `AppLinks` and `AppDial`, `AppLinks::owned`, `IpLinks::owned_open`, `ComposedLinks::OwnedOpen` | wz-runtime-coop `app_link`, `ip_link`, `ip_stack`; wz-capi-coop |
| `TransportRefusal::HeapRefused`: sharing a pump no longer makes a cell | wz-runtime-coop `transport` |

The one handle left. A link's sink is the one owner of its cell (`OpenedLink::sink`, a
`CellOwner`), and its pump, its gates and its face's facts are `CellRef`s on that cell, read only
while the owner lives, which a debug build checks at each read (the argument above, "What makes a
reference sound"). `SharedPump::share` hands the pump's one reference and cannot fail.

The set kinds left. `IpLinks` chooses between two sets that differ in what the session reads:
`OwnedOpenSet`, its default, where the pump reads each link behind its variant's own table (the
variant reference `LinkSet::opened` is handed) and the sink sends behind the whole link's, the form
a wrapping stack's links take; and `ClosedSet<X, K>`, where the pump is an `OwnedLink` of the stack's
own type and every read and send is the tag test and the variant's body. `AppLinks` has one form,
its pump `AppPump`. Every cooperative session's actions send through a `RowPlace` on a gate: the
direct face's row (TL1bc), the actions' own cell where one owner holds a session's link
(`owned_session::held_actions`, `GatedActions`), and a row of its own for a group's driver
(`owned_session::place_held`, `TypedHold`, `GroupTx::placed`).

The round form's ownership. Where each link runs as a task (`wz_round`), the link's end
(`RoundEnd`, a `faces::HeldTaskEnd<RoundOwners>`) owns what the task reads: the owner of the
round's gates in their cell of the session's table (`GateKeeper`), then the link's hold
(`GatedHold`: the link's owner with its gate's place, and a handle on the actions' cell), dropped in
that order after the task is ended. A task cannot be let go of inside its own pass, so an end dropped
there owes its owners to its face's `OwedSlot`, one optional slot a face since a face holds at most
one wire, and the engine pays every face's slot after each pass of the set
(`CoopEngine::run_tasks_at`), never under it: nothing is leaked in any build and nothing is dropped
under the pass that reads it. Test: `an_end_dropped_inside_its_tasks_pass_owes_its_owners_until_the_pass_is_over`
(wz-runtime-coop `faces`). What a link's hold keeps includes the actions' cell, whose clock holds
the runtime: a hold kept outside its task keeps the runtime with it until it goes
(`a_sealed_runtime_whose_session_task_holds_it_is_let_go_with_its_local_set`, `session_drive`).

The sizes, measured off the types placed. The cells an open reserves are read off the types the
paths that fill them place, so a size cannot name a handle no longer used:
`the_cell_reserved_for_a_links_task_holds_the_task_its_gates_spawn` (wz-capi-coop
`link_task_bytes_tests`, the round form) sizes the task from the very link the gates hand it
(`LinkCalls::gated_link`, a `CellRef`) and holds it equal to `link_task_bytes`;
`the_table_of_gates_holds_what_the_gate_path_places` (`link_cells_tests`, both forms) holds the
gate table's cell to what the gate path's owner keeps (`LinkCalls::GateOwner`): the round's gate
cell, sized with the flags of the count the gate is placed with, and no table at all where the read
steps each face's link itself, whose link is its own gate. That form's `cells_of` and `link_cells`
take no clock and no sink, which size nothing there.

## 7. What this note does not claim

The bytes of G1, G2, L1, C1a and C3a are measured on the twin as section 6 states; the estimates of
C1 and C2 are read off the bodies of section 1.2 and the arms each removes, and TL1, TL3 and TL4 are
twin-areas 9.3's. The closed-set step's bytes, and the non-round arena's smaller cell tables, are
read off the twin at the merge, not here. A step whose measurement on the twin or the client is
above its base is paid inside the step before the next lands. Section 8's readings are the twin's
and the client's at `7e1cd6bf3e` as 8.1 states; its targets and its steps' bytes are estimates read
against zenoh-pico's bodies, and are judged on the finished replacement (8.8).

## 8. The residue past the closed set: links and text (lanes U3 and S10)

The closed set (section 6) took the open forms off the cooperative engine's path; it did not
bring the link job to zenoh-pico's size. The size justification ledger of 2026-12-03 (the main
session's reading of main `7e1cd6bf3e`, section 9) reads, after every lane now running, two jobs
above parity that no running lane closes: links +13.9 KB ("the open set of links and the IP stack
are split over `posix::net`, `coop::link_storage` and `stream_link`"), named to this lane with a
target of -10 to -14 KB, and text +6.0 KB ("address text, locator grammar and interface
enumeration apart"), named to S10, one locator grammar, with this lane, -4 to -6 KB. This section is
the design of both, one lane: the link's open reads the endpoint's text, and both replace the same
seam (a link made from an endpoint). Nothing of it is written before the main session's GO.

### 8.1 Reading

`pico-api-coop-nostd` (the twin) at main `7e1cd6bf3e`: the size ledger's explain JSON
(`crates/target/size-ledger/explain-pico-api-coop-nostd.json`, schema 6, zenoh-pico
`6a881c21dad1` built the same way), each byte given to a job by the `jobs` rules of
`deploy/size_ledger.json` at that commit. Owner bytes are line-table bytes: a line inlined into
another body counts for the module that wrote it. The JSON names at most 20 bodies an owner; what
it does not name is given as a remainder.

**links: wz 18,498, zenoh-pico 6,712.**

| part | owners and their bytes | wz | zenoh-pico's same work | pico |
|---|---|---:|---|---:|
| the link proper | `wz_runtime_coop::` `link_storage` 3,209, `stream_link` 2,570, `ip_stack` 1,455, `udp_link` 1,080, `ip_link` 1,010, `dial` 717; `wz_runtime_posix::` `stream` 1,215, `resolve` 178 | 11,434 | `tcp_posix.c` 1,562, `udp_posix.c` 1,497, `link.c` 1,468, `unicast/udp.c` 789, `unicast/tcp.c` 771 | 6,087 |
| a unicast link's socket and waits in `posix::net` | `PosixUdpSocket::open` 575, `IdleWait::wait`'s poll 414, `dial::begin`'s lines 280, `receive` 273, `name_of` 195, `poll_writable` 179, `RawAddr::of` 130, `wake` 120, `send_to` 120, `socket_addr_at` 111, `set_nonblocking` 97, and lines inlined in `begin_initiator` and `open_links` | 2,671 | `network.c` 444 (`_z_socket_wait_readable` 316), `socket.h` 80 | 524 |
| `posix::net`'s bodies the JSON does not name | 27 bodies | 863 | | |
| a group's and the scouting window's socket in `posix::net` | `MulticastSocket::drop_sent_by` 638, `window_hellos` 254, `open_group` 194, `group_turn` 131, `set_multicast_interface` 129, `join_group` 79, `GroupPlace::step` 77 | 1,502 | `udp_multicast_posix.c`, placed in pico's multicast job | 0 |
| other modules the row `wz_runtime_coop\|wz_runtime_posix` places here | `pump_rows` 628, `sync` 377, `runtime_impl` 362, `executor` 294, `gates` 183, `transport` 73, `session_runtime` 60, `owned_session` 27, `local` 17, `reassembly_rx` 5, `now_us` 2 | 2,028 | | 0 |
| raweth stubs | | 0 | `transport/raweth/*.c`, `link.h` | 101 |

zenoh-pico does part of what wz's link does in other jobs: the reassembly of a streamed batch
across reads is its transport's read (`src/transport/unicast/read.c` @
`static bool _z_unicast_client_read(`, 225 B, and the peer's flow states inside
`_zp_unicast_read_task_fn`, 1,300 B whole, tasks job), the length of a stream batch is read and
written by the transport (`src/transport/common/rx.c` @ `size_t _z_read_stream_size(`, 8 B,
`_z_link_recv_t_msg_cap_flow_stream` 176 B; `src/transport/common/tx.c` @
`void __unsafe_z_prepare_wbuf(`, 86 B, `__unsafe_z_finalize_wbuf` 72 B, unicast job). With those,
pico's link work is about 7.3 KB named and 7.9 KB with an estimated 600 B of the read task's flow
states. wz's is 14,105 B named and at most 14,968 B with `posix::net`'s remainder.

**text: wz 17,603, zenoh-pico 10,041.**

| part | owners and their bytes | wz | zenoh-pico's same work | pico |
|---|---|---:|---|---:|
| endpoint and address grammar | `address_text` 2,471 (`host::write_ip` 982, `read_socket_addr_v6` 347, `read_socket_addr` 274, `host::read` 259), `locator_grammar` 1,743 (738 of it inlined in `TransportState::open_group`, `read_endpoint` 334, `config_value` 171), `wz_capi_pico::endpoint` 1,421 (bodies named `read`, the ABI's endpoint and config readers, 547; `write_text` 512 in two instances; `kept_text` 290, `checked_endpoint` 133), `locator_text` 918 (`read_dial_host` 453, inlined in `open_links` 337, `is_host_name` 168) | 6,553 | `endpoint.c` 3,154, `endpoint.h` 118, `config/udp.c` 499, `config/tcp.c` 363, `common/address.c` 316, `tcp/address.c` 193, `udp/address.c` 184 | 4,827 |
| interface enumeration | `wz_runtime_posix::interfaces` 2,693: four questions, each a closure over one walk (`unicast_of_interface_in` 354 and 206, `indices_of_address_in` 353 and 270, `unicast_of_multicast_in` 306 and 87, `multicast_interfaces_in` 255 and 77), `each_interface` 310, 384 inlined in `open_group` | 2,693 | `common/endpoints.c` 495 (and `udp_posix.c`'s interface iterator, 388, counted in links) | 495 |
| a ZID's text | `credential_identity` 1,140 (`zid_from_key_text` 404), `session_zid` 822, `wz_capi_pico::zid` 589, `zid_hex` 329 | 2,880 | `utils/uuid.c` 494 | 494 |
| text sinks | `text_out` 2,915 (642 of it the decimal and hex writers pico takes from `snprintf`, ledger (A)) | 2,915 | `utils/string.c` 1,511, `string.h` 763 (621 of it an advanced subscriber's) | 2,274 |
| configuration | `wz_capi_pico::config` 1,387 | 1,387 | `protocol/config.c` 1,641, `net/config.c` 310 | 1,951 |
| string arrays | `wz_capi_pico::string_array` 1,175 | 1,175 | (pico's string vector is placed in collections) | 0 |

`pico-client-coop-nostd` at the same commit: links wz 9,450 against 6,559 (the link proper and
its `posix::net` lines 8,325), text 5,049 against 9,380 (the grammar 2,419), already under pico.

### 8.2 What zenoh-pico does, read

- **One link value, one table.** `_z_link_t` is the endpoint, a type tag, a union of the
  platform's sockets, nine function pointers, the MTU and the flow capability
  (`include/zenoh-pico/link/link.h` @ `typedef struct _z_link_t {`). A link's maker fills it per
  protocol (`src/link/unicast/tcp.c` @ `z_result_t _z_new_link_tcp(`, 295 B; `unicast/udp.c`
  `_z_new_link_udp_unicast` 305 B); each table entry is a forward of a few bytes to the platform
  file (`_z_f_link_read_tcp` 15 B, `_z_f_link_write_tcp` 27 B).
- **The open tests the scheme once.** `_z_open_link` reads the endpoint text into an
  `_z_endpoint_t`, tests each scheme in an `if` chain under its feature and calls the link's
  open (`src/link/link.c` @ `z_result_t _z_open_link(`, 356 B; `_z_listen_link` 502 B).
- **The platform is a file.** `src/link/transport/tcp/tcp_posix.c` resolves the host with
  `getaddrinfo` (@ `if (getaddrinfo(s_address, s_port, &hints, &ep->_iptcp) != 0) {`), opens,
  sets `SO_RCVTIMEO` and `TCP_NODELAY`, and connects (`_z_tcp_open` 390 B, `_z_tcp_listen` 484 B,
  `_z_tcp_accept` 329 B); a read is one `recv` (`_z_tcp_read` 34 B, `_z_tcp_read_exact` 117 B).
- **The write loops.** `_z_link_send_wbuf` writes each slice of the transport's buffer until it
  is taken whole, a short stream write being an error (`src/link/link.c` @
  `z_result_t _z_link_send_wbuf(`, 254 B). Nothing is owed across calls.
- **The read keeps its state in the peer.** A stream's partial length and partial batch are the
  peer's `flow_state` and `flow_buff` (`src/transport/unicast/read.c` @
  `case _Z_FLOW_STATE_PENDING_SIZE:`); a datagram is one `recv` into the transport's buffer.
- **One endpoint reader, one writer.** `_z_endpoint_from_string` is `_z_locator_from_string`
  (protocol, address, metadata) and the config read with the keys the scheme's mapping declares
  (`src/link/endpoint.c` @ `z_result_t _z_endpoint_from_string(`); a link reads its own fields
  from that value (`_z_endpoint_parse_host` 178 B, `_z_endpoint_parse_port` 279 B), and the host
  goes to `getaddrinfo` whether it is a name or an address. `_z_endpoint_to_string` (289 B) and
  `_z_locator_to_string` (221 B) write it back.

### 8.3 The structure

Outside, typed thin shells: each platform keeps its socket traits (`DatagramSocket`,
`StreamSocket`, `StreamDial`, `StreamListen`), the build's features choose the kinds, and the
session reaches a link through one concrete type. Inside, one body that names no type parameter.

**L. One link body** (`wz_runtime_coop::link_body`, new; replaces `udp_link`'s `UdpDriver`,
`stream_link`'s `StreamDriver`, `link_storage`'s stores and lender, and `IpLink`'s unicast
variants):

- `LinkBody`: a closed sum of the two flows, `enum LinkBody { Datagram(DatagramFlow),
  Stream(StreamFlow) }` (`repr(u8)`, each variant written where its cell or slot lies), each
  variant with its own bodies. A flow holds its socket as an `ErasedSocket`, its receive and
  transmit regions, and its own state: a datagram flow its bound peer, the datagram a wait read
  ahead and the one its session kept; a stream flow its framing (`LengthPrefix`, or a WebSocket's
  frame), its read state (pico's `flow_state`), the owed rest of a write (under `tx-stream-owed`
  only) and its first error. Read at L3 (`0cd23d17df`): what the two flows share is the lending of
  transmit slots (`TxLender`'s acquire, storage, abort, spare, claimable) and whether the link's
  owner waits for its input; the receive (a datagram's binding, read-ahead and kept datagram; a
  stream's length, partial batch, moves and owed writes) and the send differ. One struct holding
  both flows' fields would keep the same two bodies under the same tag test inside it, so the sum
  type, a variant per flow with its own bodies, is the form; the shared slot lending is one body of
  `TxLender`, called by both. The bytes L3 was estimated to remove (section 8.4) come from
  simpler bodies, not from merging them: step L3s (section 8.5).
- `ErasedSocket` (`wz_runtime_coop::erased_socket`, new): a platform socket held by value in
  `W` words beside a `&'static SocketOps` (open, read, write, read from, write to, wait, shut
  down, the ends, drop), the table made once per socket type by `SocketOps::of::<S>()` from its
  trait. It is pico's function table with the type kept at the edge: one indirect call per system
  call, no box. Its `unsafe` (the value placed in the words, read as `S` by the table of `S`
  alone, dropped once) is this module's alone; size and alignment are checked at compile time
  (`const` assertion per `S`), the rest under Miri.
- `LinkRegion` (`wz_runtime_coop::link_region`, new): the bytes a link reads into and lends
  slots of, one form, `(base, len)` and who gives them back (the session's table that lent them,
  or the allocation the heap profile made at the open); the slot book over it is one non-generic
  body (`acquire`, `grant`, `abort`, `spare`, `claimable`) over `(base, stride, count)`.
  `RxStore`, `TxStore`, `HeapLinkTx`, `PooledRx`, `PooledTx`, `SlottedTx`, `TxLender` and
  `LinkStores` go (the region lends its slots itself, `257fc9b2c4`); its `unsafe` is the
  module's alone. Where a link's buffers come from (`BufferSource`, `HeapBuffers`,
  `LentBuffers`) stays its kind's static choice, as its cells, ports and groups are: one closed
  value would carry the heap's bodies into a build whose links only borrow.
- The operations, each one `#[inline(never)]` body: `open_link(&EndpointView, &SocketOps)`,
  `listen_link`, `accept_link`, `read_batch` (a datagram: one read into the region; a stream:
  the length, then the batch, keeping what arrived of either across calls, as pico's flow states
  do), `write_batch` (a stream: the length into the headroom and the slot whole, the rest owed
  under `tx-stream-owed`; a datagram: whole to the bound peer), `wait_room`, `close`, each the
  flow's own. The session core's traits (`SessionDatagramLink`, `BoxedLinkDriver`) are
  implemented for `LinkBody`, each the tag test and the flow's body, so the session's actions and
  pump name one link type.
- The open set and the wrappers go: `ws/`, `serial/` and `unixpipe/` are kinds and framings of the
  body, not stacks over the set, so `AddedLink`, `Kinds`, `PlacesLink`, `OwnedOpenSet`, `LinkSet`
  and `ClosedSet`'s `K` go. A group's driver is not a unicast link and stays apart:
  `enum SetLink { Unicast(LinkBody), Group(G) }` until the group is one transport of its own (lane
  D2, section 8.6).
- One body for every profile: the slot profile's `IpStack`, `IpDriver`, `UdpStack`,
  `FixedUdpDriver` and `FixedStreamDriver`, and the Zephyr and lwIP sockets, are the same
  `LinkBody` over their `SocketOps` and a region the image declares; no second link form is left.
- `posix::net` keeps a unicast socket's calls; a group socket's (`MulticastSocket` for
  `PosixUdpSocket`) move to `multicast.rs` and the scouting window's to `scouting.rs`, where the
  ledger's rules place them with their jobs.

**T. One endpoint text** (S10; `wz_session_core::endpoint`, new from `locator_grammar`'s endpoint
half, `locator_text`'s scheme and host readers and `wz_capi_pico::endpoint`'s keys):

- `EndpointView<'a>`: the scheme (`Scheme`, a tag), the host, the port, the metadata and the
  config, views into the text, read by one `#[inline(never)]` body, `read_endpoint`, with no type
  parameter. `Scheme` carries what pico's link of the scheme declares: its config keys (pico's
  mappings: `include/zenoh-pico/link/config/tcp.h` @ `#define TCP_CONFIG_MAPPING_BUILD`, `udp.h`
  @ `#define UDP_CONFIG_MAPPING_BUILD`) and whether the build carries it.
- Every reader takes the view: the dial (`read_dial_target`, `read_dial_host`), the listen, a
  group's open (its `#iface=`, `#join=` and `#bind=` by `config_value` on the view, not the
  grammar inlined in `open_group`), the scouting window's group, the pico ABI's checks
  (`checked_endpoint`, `kept_text`) and `zp_config_insert`'s endpoint rows.
- One writer: `write_endpoint(&EndpointView, &mut dyn TextOut)` and `write_locator(&Locator,
  &mut dyn TextOut)`, called by the pico ABI's kept text, the connectivity rows and the faces'
  texts; the `write_text::<_>` and `write_locator::<_>` instances go. An address is read and
  written by the host library where the build names `host-address-text`, as pico's is, through
  `address_text`'s one reader and writer, called and never inlined.
- One interface walk with one visit: `each_interface(question, out)` over a `Question` tag (an
  interface's unicast addresses, the indices holding an address, the multicast interfaces, the
  unicast addresses of those), one body; the four closures go.
- A ZID's text: one reader and one writer (`zid_hex::read`, `zid_hex::write`), called by the key
  text's identity, `z_id_to_string` and the session's id; the copies inlined at each go.

### 8.4 What it removes, and the targets

Measured bytes are the twin's at `7e1cd6bf3e`; targets are estimates, read against pico's bodies of
8.2.

| case, job | today | what goes | target | change |
|---|---:|---|---:|---:|
| api links, link work (8.1's first two rows and the remainder) | 14,105 to 14,968 | `UdpDriver`, `StreamDriver` and their pumps (`pump_turn`'s link lines 2,776, `tx_slot_send` 1,082, `begin_initiator`'s 1,889, `pump` 829), the stores and lender (`link_storage` 3,209), `IpLink`'s tag tests (`ip_link` 1,010), `IpLinks`' open and listen forms (`ip_stack` 1,455) | 8,000 to 9,000 | -5,000 to -7,000 |
| api links, group and scouting sockets | 1,502 | moved to `multicast.rs` and `scouting.rs` | 0 in links | -1,502 here, +1,502 in multicast and scouting |
| api links, other `wz_runtime_coop` modules | 2,028 | none: a row of the ledger's rules (8.5, J) | 2,028 | 0 |
| api text, grammar | 6,553 | the readers and writers inlined at each caller, `PicoEndpoint`, `locator_text`'s scheme reader, two `write_text` instances | 3,000 to 3,500 | -3,100 to -3,600 |
| api text, interfaces | 2,693 | four closures over the walk | 1,100 to 1,400 | -1,300 to -1,600 |
| api text, ZID text | 2,880 | the reader inlined at four callers | 2,000 to 2,300 | -600 to -900 |
| api text, sinks | 2,915 | the writers' instances per sink | 2,500 to 2,700 | -200 to -400 |
| api total | 586,465 | | | -10,200 to -13,500 (links -5,000 to -7,000, text -5,200 to -6,500), image bytes |
| client links | 9,450 | as api | 7,000 to 7,500 | -1,950 to -2,450 |
| client text | 5,049 | as api, the grammar | 3,900 to 4,300 | -700 to -1,100 |

Read against the ledger's targets: the image bytes U3 removes from links are -5 to -7 KB. The
ledger's -10 to -14 KB for the job is reached only with the moves of 8.5 (J): the group's and the
scouting window's 1.5 KB in their files, the 2.0 KB of other modules in their jobs, and the +2.6
KB U1 and PO add to the job (ledger 7.2; U1's new module of `wz_runtime_coop` is `held_gates`), which
by its owners is the same catch-all row's, to be read at U1's merge.
Those move bytes between jobs; they are not removed. Text, -5.2 to -6.5 KB, meets the ledger's -4 to
-6 KB by itself.

### 8.5 Steps

Each step is a commit (or a few) that builds and keeps every test of the area; each is measured on
the twin and the client by the main session. U3's code lands on U1 (`orw-s3-1130`), which edits
`stream_link`, `udp_link`, `owned_session`, `session_drive` and the posted read of a socket.

| step | change | crates | estimate (api), B | tests |
|---|---|---|---:|---|
| L1 | `link_region`: one region form and one slot book; the stores family goes | wz-runtime-coop, wz-capi-coop (`arena`'s link tables) | -1,500 to -2,000 | a slot granted is not granted again until it is given back; an aborted slot is spare at once; a region the heap made is freed once, one a table lent is not freed (Miri) |
| L2 | `erased_socket`: `SocketOps::of::<S>()`, every platform socket placed in it | wz-runtime-coop | +100 to +300 (the table) | a socket is dropped once, by the table of its type; a socket larger than its words does not compile; each op reaches the socket it was made for (Miri) |
| L3 | `LinkBody`, the closed sum of the two flows (`DatagramFlow`, `StreamFlow`, the drivers renamed), each with its own read, write, room wait and close; `UdpDriver`, `StreamDriver`, `IpLink`'s unicast variants and the slot profile's `IpDriver` enum go (`0cd23d17df`) | wz-runtime-coop, wz-runtime-posix, wz-capi-coop | about 0: the bodies stay (L3s) | each flow's tests kept; the body's: a link written where it lies answers as its flow, a flow made by value is the link of its kind, a link its owner waits for names its socket's wait |
| L3s | the flows' bodies made simpler: the stream's read state toward pico's flow states (the length read so far and the partial batch), the datagram's read-ahead and kept datagram folded into one; registered after L4, and started only when a measurement of the twin says which body holds the bytes | wz-runtime-coop | decided by that measurement | the flows' receive tests, unchanged |
| L4 | the open, the dial in flight and the accept over the socket held as the link holds it (`ErasedSocket`), so one body serves every stream type: `LinkPlace::stream` opens a stream link of any type, a dial in flight is `LinkDial` (its stream held as its own type until it is made, then erased into the link), a port is `StreamPort` (`tcp/` and `tls/` a closed pair of their listeners, each connection erased as it is taken) or `DatagramPort`, `LinkPort` the two where `udp/` is listened on; `IpDial`, `IpListenerOf`, `IpListener`, `IpTlsListener` go (`83c5abbc52`). `SessionLinks` keeps its `Locator`, which the endpoint view (T1) already reads | wz-runtime-coop | -1,000 to -1,600 | `ip_stack`'s dial and accept tests; a `tcp/` and a `tls/` port accept the link of their protocol, each asked as its kind is; an accepted link carries its port's row |
| L4s | what L4 cost in size, read off the explain JSONs of both images against `a10a47c394` (client +1,158, twin +2,096 at `d70f4a7ace`): the session's turn inlined a stream link's receive through its arm, larger than the body and a call (`e8165009dc`, `#[inline(never)]` on it); the closed set tested two tags, `IpLink`'s then `LinkBody`'s, so the added kind is `LinkBody::Added` and `IpLink` the body itself, one tag (`5cf241fbd3`); a dial in flight and a port held their stream erased, so its wait and its accept went through a table and the 128 B of the socket's words were moved at each hand-over, and a port read its listener behind a second table over the first, so the stream stays its own type until its link is made (`f276ecc0bc`). Measured again at `d7ae7859b0` (client +995, twin +937, the driver job +806 and +931), read off both images' symbols: the receive, out of line, had its whole loop copied for the first turn by the compiler, since a flag the first turn cleared chose that turn's unit (client +720), and the turn copied in a link body's `holds_input` and `waits_for_buffer` through both flows' arms (twin +497), so a first turn now starts past a unit of no bytes and those two entries are out of line (`f68abc40d0`). Measured at `f68abc40d0` (client +38, twin -368): `LinkPlace::stream` was +126 over the `tcp` body it replaced, as its maker, built before the cell was had, held the erased socket across the claim and copied its words twice, so the cell is had before the maker is built (`open_link` takes it) and the words are copied once (`4a1ee97512`; the stream body 747 to 641 B on the client) | wz-runtime-coop | client -124, twin -630 in the symbols against `a10a47c394`, to be measured at `4a1ee97512` | unchanged; the closed links' layout tests read the one tag |
| L5 | `ws/`, `serial/`, `unixpipe/` as kinds and framings; `AddedLink`, `Kinds`, `PlacesLink`, `OwnedOpenSet`, `LinkSet` go. As landed: a serial link is a stream flow under its framing (`StreamFraming::Serial`, `727a13d851`); with no stack left that adds a kind of its own, `AddedLink`, the kinds and `PlacesLink` go (`760c6be289`); `IpLinks` names the one kind its composer holds as a type parameter (`closed::<Y>()`) and every link it opens is that one type, so `LinkSet`, `OwnedOpenSet` and `ClosedSet` go, and a stand-in that reads a link of that type behind tables does so by `opened_behind_tables` (`643c82c1ab`) | wz-runtime-coop, wz-capi-coop, wz-capi-pico, wz-runtime-posix | 0 on the twin | the three stacks' tests over the body |
| L6 | the slot profile, Zephyr and lwIP on the body; `IpDriver`, `UdpStack`, `Fixed*Driver` go. L6a as landed (`42b8509b39`): the datagram stack folds into `IpStack`, whose `udp/` dial writes the one `LinkBody` into the slot; the driver names of Zephyr and POSIX go; Zephyr's heap `ZephyrLinks` is `IpLinks` with no stream dial. L6b, lwIP's UDP, changes four contracts in order: (a) a datagram socket is bound through a value the stack holds, as a stream is dialled through one, since lwIP's bind needs its stack; (b) a receive that lends a datagram where the socket queued it (lwIP's pbuf queue, a MAC frame `rx-hold` keeps), the link then holding no receive region; (c) a listener's socket read by the sessions it admitted, each taking its own peer's datagrams, on the slot profile; (d) the outbound slot from the image's tables, each layout change held to the main session's measurement of every axis. (c) as written (`478b2d2f5e`): the engine's `udp_lanes`, a port of one socket and a lane for each peer a listener admitted, a link's socket being its own or its peer's lane (`LaneSocket`), and the listener written once over any socket that lends (`wz-session-mcu`'s `slot_listener`); lwIP's listener is that over its socket | wz-runtime-coop, wz-runtime-zephyr, wz-runtime-posix, wz-session-lwip, wz-session-mcu, wz-mcu-session-acceptor | 0 on the twin; MCU builds measured, none worse | the slot profile's tests and `slot_frames_without_alloc` |
| L7 | `posix::net` split: a unicast socket's calls as a group's member (the join, the interface and hops it sends with, loopback, traffic class, own-source filter, the interface a group with no route joins on) to `net::multicast`, its calls in a scouting window's wait to `net::scouting` (`56c08f1cfa`). Modules of `net` and not `multicast.rs`/`scouting.rs`: a group's sockets are made without `host-multicast` too (`group.rs`), and the calls read the socket's own descriptor; the ledger reads an impl's bytes by the module that wrote it, so both are read with their jobs | wz-runtime-posix | 0 (moves 1,502 between jobs) | unchanged |
| T1 | `endpoint`: `EndpointView`, `Scheme` with pico's keys; every reader takes it | wz-session-core, wz-runtime-coop, wz-capi-pico, wz-capi-coop | -1,800 to -2,100 | every endpoint of `locator_grammar`'s and `endpoint.rs`' tests read to the same parts; a key pico's link does not declare ends the read where pico's does; a scheme the build does not carry is refused by name |
| T2 | one endpoint and locator writer over `&mut dyn TextOut`, the sinks' instances with it | wz-session-core, wz-capi-pico, wz-capi-coop | -800 to -1,100 | a read endpoint is written back as it was written; a text past its room is refused whole |
| T3 | a group's and the scouting window's locator through the view | wz-runtime-coop, wz-session-core, wz-capi-coop | -700 to -800 | the group's `#iface=`/`#join=` tests |
| T4 | one interface walk and visit | wz-runtime-posix | -1,300 to -1,600 | `interfaces`' table tests, each question answered as now |
| T5 | one ZID reader and writer | wz-session-core, wz-capi-pico | -600 to -900 | a ZID written and read back; a key text's identity read as now |
| J | the ledger's rules (the main session's): `wz_runtime_coop::(pump_rows\|sync\|runtime_impl\|executor\|gates\|held_gates\|...)` to their jobs | `deploy/size_ledger.json` | 0 (moves 2,028 and U1's) | the ledger's own check |

Order: L1, L2, L3, L4 (the link), L3s once measured, then L5 and L6 (no second form left), L7 at any point; T1, T2, T3
beside L4 (the open reads the view), T4 and T5 at any point. The Miri units for
`scripts/lib/verify_plan.py`:

    Unit("link-body", "wz-runtime-coop", "args", (), lanes=MIRI,
         filters=("link_region::", "erased_socket::", "link_body::")),
    Unit("link-body-threads", "wz-runtime-coop", "args", ("--features", "threads"), lanes=MIRI,
         filters=("link_region::", "link_body::")),

### 8.5.1 State of the steps

Read on main at `9d23f37f95` (2026-12-07), each name a step deletes searched in `crates/`. Where
a name of 8.3 did not land as written, the name main has is given.

| step | state | commit | what is on main | left |
|---|---|---|---|---|
| L1 | done | `257fc9b2c4` | `crates/wz-session-core/src/link/records.rs` @ `pub struct TxRegion<F: CellFlag = Cell<bool>> {`, `RxRegion`, `SlotBook` (no type is named `LinkRegion`); none of `RxStore`, `TxStore`, `HeapLinkTx`, `PooledRx`, `PooledTx`, `SlottedTx`, `TxLender`, `LinkStores` | nothing |
| L2 | done | `d52e985435`, `f4e556bef9`, `a683ddf732` | `crates/wz-runtime-coop/src/erased_socket.rs` @ `pub struct SocketOps {`; both flows hold an `ErasedSocket` | nothing |
| L3 | done | `0cd23d17df` | `crates/wz-runtime-coop/src/link_body.rs` @ `pub enum LinkBody<P, C: CellFlag = Cell<bool>, X = NoLink> {`, `DatagramFlow` (`udp_link.rs`), `StreamFlow` (`stream_link.rs`); no `SetLink`: the kind a composer adds is `LinkBody::Added` (L4s) | nothing |
| L3s | done | `8801d707d8`, `7cff4e6cf2` | the datagram flow holds one datagram ahead, a wait's or a kept one (`udp_link.rs` @ `ahead: Cell<Option<usize>>,`); a stream's partial front names the bytes it needs and a read short of them asks the front nothing (`stream_link.rs` @ `Front::Partial { need: whole }`) | nothing of the two changes the row names; no measurement of either is recorded here, and whether the link work is at its target is 8.8's to judge |
| L4 | done | `83c5abbc52` | `LinkDial`, `StreamPort`, `DatagramPort`, `LinkPort` (`crates/wz-runtime-coop/src/ip_stack.rs`); none of `IpDial`, `IpListenerOf`, `IpListener`, `IpTlsListener` | nothing |
| L4s | done | `e8165009dc`, `5cf241fbd3`, `f276ecc0bc`, `f68abc40d0`, `4a1ee97512` | as the row states | the measurement at `4a1ee97512` the row names is not recorded here |
| L5 | done | `727a13d851`, `760c6be289`, `643c82c1ab` | none of `AddedLink`, `PlacesLink`, `OwnedOpenSet`, `ClosedSet`; `crates/wz-runtime-coop/src/ip_link.rs` @ `pub fn opened_behind_tables<E, N>(` | nothing |
| L6 | done | L6a `42b8509b39`; L6b `7ef4963e72` (b), `478b2d2f5e` (c), closed by `6a7b625fe9` | none of `IpDriver`, `UdpStack`, `FixedUdpDriver`, `FixedStreamDriver`, nor of 8.9's removals (`LwipUdpDriver`, `share_socket`, `SharedSessionSocket`, `DriverHandle`, `OwnedLwipLinks`, `LwipOwnedLink`, `LwipSessionLink`, `bind_driver`, `bind_driver_in`, `bind_dialled`, `pump_over`); `LwipBody`, `LwipPump`, `LwipDatagram`, `lwip_ip_links` stand | nothing in `crates/`; a comment of `deploy/mcu_client_and_group.yaml` still names `LENT_MAX` |
| L7 | done | `56c08f1cfa` | `crates/wz-runtime-posix/src/net/multicast.rs`, `net/scouting.rs` | nothing |
| T1 | done | `fda02bde7f` | `crates/wz-session-core/src/endpoint.rs` @ `pub struct EndpointView<'a> {`, `pub enum Scheme {`, `pub fn read_endpoint(endpoint: &str) -> EndpointView<'_> {`; `PicoEndpoint` (went with `d0ff255a8d`) and `scheme_of` are gone | nothing |
| T2 | done | `2dd1269784`, `052e9884a9` | the one writer is `EndpointText`'s (`endpoint.rs` @ `pub fn write(&self, out: &mut dyn PieceOut) {`); `crates/wz-session-core/src/link.rs` @ `pub fn write_locator<W: TextOut + ?Sized>(` is a shell that hands its sink to it. No function is named `write_endpoint` in the session core | nothing |
| T3 | done | `d1732ab21f` | a group's endpoint is read through the view, its config keys by one out-of-line reader | nothing |
| T4 | done | `2e72b6409e` | `crates/wz-runtime-posix/src/interfaces.rs` @ `fn each_interface(visit: &mut dyn FnMut(Entry<'_>)) -> bool {` | nothing |
| T5 | done | `13722732e0`, `39b3fe7622` | the key text's reader is `crates/wz-session-core/src/credential_identity.rs` @ `pub fn zid_from_key_text`; every writer goes through `text_out::hexadecimal` (`zid_hex.rs` @ `pub fn write_zenoh_hex`, `pub fn wide_hex`; `crates/wz-capi-pico/src/zid.rs` @ `pub(crate) fn zid_hex`). No function is named `zid_hex::read` or `zid_hex::write` | not of this row: `zid_hex.rs` @ `pub fn zid_from_wide_text` (`7b25868280`, zenoh-pico's 32-digit text in an advanced publisher's key) reads its digits by `u128::from_str_radix`, the body the key text's reader was taken off |
| J | done | `ab2cafabce` | `deploy/size_ledger.json`: before the links rule, `executor`, `runtime_impl`, `local` and `session_runtime` are tasks, `sync` is system, `once_rows`, `pump_rows` and `transport` are unicast. Moved at `9cb130d8cc`: api links -3,276 (tasks +588, unicast +1,774, system +914), client links -694 (tasks +597, unicast +15, system +82); the ceilings moved by the same bytes | `gates` and `held_gates` place no byte in either case and have no rule |

Totals: 15 done, 0 partly, 0 open, 0 withdrawn. With 4.1 the note holds 23 done, 0 partly, 0
open and 2 withdrawn. What can start now: outside the rows, the wide zid text's reader onto the
byte loop of `zid_from_key_text`.

### 8.6 Where it meets the other lanes

- **U1** (`orw-s3-1130`, landing): the coop round's form, the reader seat, `wz_lent` out of the
  arena, held sessions' gates and a socket's posted read. U3's code starts on U1 merged; the posted
  read (`read_posted`, `posted_read`) is an op of `SocketOps` and `read_batch` keeps its contract.
- **D1** (one reader): D1 owns who reads which face and when, and the dispatch of a batch; U3 owns
  the bytes from the socket to one whole batch. The seam is `SessionDatagramLink::recv_with` /
  `take_input`, kept as it is; `faces.rs`' idle wait is D1's.
- **D2** (the group as one transport, stopped): the group's driver, `HostGroups`, `MulticastSocket`
  and `SetLink::Group` are D2's; L7 moves the group socket's code without changing it.
- **D4, D9**: no shared body. **D7** (one-body helpers): the slot book of L1 is a body of the form D7
  writes its helpers in; no shared file.
- **D8** (panic and heap, `NodeClock`/`FdWake` without `Arc`): `FdWake` and `PosixWaits` stay in
  `net.rs` and are D8's; L7 does not move them.
- **S10's bodies D7 and D8 also edit**: T1 changes the top of `wz_capi_pico::endpoint` (the reading
  of the endpoint and its scheme's keys) and `connectivity.rs`' `write_group_text` (it reads the
  view and its scheme's pico keys), beside D7's `PieceSink`; T5 makes `text_out::hexadecimal`
  public, one line apart from D7's and D8's hunks of `text_out.rs`. T2 is written on D7's
  `PieceSink`, with D7's branch merged into this one, so the endpoint's one writer is D7's sink.
- **PO** (build-time open) and **mem-provider-1203** (the arena's source of memory, after U1): the
  regions of L1 are laid out by whoever lays out the session's memory; U3 takes a region from the
  arena's provider and adds no allocation path of its own; the heap profile's region is allocated at
  the open through the same provider.
- **iocp-1201** (Windows completion ports): the Windows sockets are `SocketOps` of their own; a
  posted read is the same op.

### 8.7 Entity link sets (`docs/design/entity-link-sets.md`)

That design numbers a face by how it came to be (the dial role slot 0, the port in row `k` of the
listen list slot `k + 1`, the group in row `k` slot `32 + k`) and keeps the slot in the face's
record (`crates/wz-capi-coop/src/engine/link_sets.rs` @ `pub(super) fn taken(row: usize) -> FaceLink {`,
called from `engine/faces_added.rs` with the port's row). U3 changes what a face's link is, not
how a face is numbered:

- `accept_link` hands the accepted link with its port's row, as the listener's accept does now, so
  `taken(port)` reads the same row; a port that breaks renumbers none.
- A group's face and its slot are D2's (`SetLink::Group`), untouched here.
- The write filter per link (`write-filter-scope`, part B) decides above the link, in the engine's
  fan-out (`engine/filter_scope.rs`), and a send reaches the face's link through the same handle as
  before; U3 changes neither.
- S10's endpoint view does not take part in resolving a configured id to a slot: an id names a row
  of the listen list or of the groups, never a text, so one reader of the text changes no slot.

The tests of `crates/wz-capi-coop/src/engine/link_sets.rs` and `src/tests/link_sets.rs` are kept
unchanged and pass at each step.

### 8.8 Acceptance

Judged on the finished replacement (L1 to L7, T1 to T5), not step by step:

1. **api** (`pico-api-coop-nostd`): the link work (8.1's first two rows, and their successors
   `link_body`, `link_region`, `erased_socket`, `posix::net`'s unicast part) at most 9,000 B;
   the text job at most 12,600 B; the image at least 9,000 B under its base (the base the main
   session reads U3's merge against).
2. **client** (`pico-client-coop-nostd`): links at least 1,500 B lower, text not higher, the image
   not larger.
3. **Receive Ir**: the window harness of `docs/size/win-budget/ir-receive.md` (shipped nostd form) per
   received message not above its base; the send count of a put not above its base.
4. **No old path beside the new**: none of `UdpDriver`, `StreamDriver`, `FixedUdpDriver`,
   `FixedStreamDriver`, `IpDriver`, `UdpStack`, `AddedLink`, `Kinds`, `PlacesLink`,
   `OwnedOpenSet`, `LinkSet`, `RxStore`, `TxStore`, `TxLender`, `LinkStores`,
   `copied_receive`, `PicoEndpoint`, `locator_text::scheme_of` is left on the cooperative path, and
   the twin's symbols name none. Read on main at `9d23f37f95`: none is a type or a function of a
   cooperative crate. Three of the names occur in `crates/` and none is the old path: `UdpDriver`
   is the tokio runtime's own driver (`crates/wz-runtime-tokio/src/lib.rs` @
   `pub struct UdpDriver {`) and what cites it; `LinkSet` is the session core's set of a session's
   links (`crates/wz-session-core/src/session_actions.rs` @ `pub type LinkSet<R> =`), another type
   of the name; `Kinds` is a word of three comments (wz-capture's payload readers,
   `crates/wz-session-core/src/ext_chain.rs`). `TxStore` stood in one comment of
   `crates/wz-capi-coop/src/arena.rs` until `04c75c95f2`, which names `TxRegion::reserved`.
   One `impl SessionDatagramLink` and one `impl BoxedLinkDriver` of a unicast
   link on the cooperative path (`LinkBody`), besides the group's driver (D2) and the P5 edges of
   section 2.2. `IpStack`, the slot profile's stack, keeps its name: its links are the one
   `LinkBody`, but the stack is not `IpLinks` opened another way. It holds the two byte tables
   the image declares and writes each link into the slot the session host hands it (`Bind`,
   `Accept`); `IpLinks` holds what a session lends it (cells counted by a `CountKind`, buffers
   lent or allocated, udp ports, groups) and hands each link back as a counted handle
   (`SessionLinks`). The counted cells exist only where the crate links `alloc`, which the slot
   profile does not, so one type over both would bring that machinery into the slot profile or
   leave half its parameters without a meaning there. `BufferSource` is not on the list: it is
   the kind's static choice of where its links' buffers come from, beside `Cells`, `Ports` and
   `Groups`, and no old path.
5. **Contract**: the twin's and pico preset's wire bytes unchanged (the drivers' and the stacks'
   tests, the pico interop lanes); `tx-stream-owed` stays the one switch of owed writes, off in the
   pico preset as now.

### 8.9 L6b's removals, and what guards each deleted test

L6b ends with lwIP's sessions on the engine's links alone: the slot profile's over `IpStack`
(`LwipBody`, `LwipPump`), the heap profile's over `IpLinks` (`lwip_ip_links`), both over
`LwipDatagram`. What goes: `driver.rs` (`LwipUdpDriver`, `share_socket`,
`SharedSessionSocket`, `DriverHandle`, `LENT_MAX`), `owned_links.rs` (`OwnedLwipLinks`,
`LwipOwnedLink`), `LwipSessionLink` and the lwIP forms of `SessionPump`, `PumpSlots` and
`run_session` (`session_drive.rs`), and `LwipLinks::bind_driver`, `bind_driver_in`,
`bind_dialled` and `pump_over`. The tests that drove a session over the driver are rewritten
onto the new links and keep their names: the five slot integration tests (`slot_frames_without_alloc`,
`slot_control_records`, `session_slot_allocations`, `session_pump_allocations`, `it`'s
`session_peer_tables`) over `LwipBody`/`LwipPump`, and `session_drive`'s six over heap links.
Each deleted test, with the test that holds its line now (wz-session-lwip unless a crate is named):

| deleted test | what it held | held now by |
|---|---|---|
| `driver::a_frame_written_into_the_reserved_slot_is_the_datagram_the_copying_send_makes` | the lend changes where the bytes are written, not the datagram | `session_drive::a_push_encoded_into_the_lent_slot_is_the_datagram_a_copying_driver_sends` (over a heap link of lwIP's, the lent datagram equals the copied one where the build copies) |
| `driver::the_datagram_is_the_bytes_written_not_the_size_asked_for` | the datagram is what was written, not the size asked | wz-runtime-coop `udp_link::the_session_encodes_into_a_lent_slot_and_the_slot_returns_at_the_send` (ten asked, three written, three on the wire) |
| `driver::an_abandoned_lend_sends_nothing_and_frees_the_slot` | an aborted lend sends nothing and is lent again | `datagram::a_heap_link_over_lwip_is_the_datagram_body_and_lends_one_slot` (two aborted lends, then one datagram reaches the peer) |
| `driver::no_more_than_the_reserved_slot_is_lent_at_once` | one slot, no headroom, a second refused, the same slot lent again | `datagram::a_heap_link_over_lwip_is_the_datagram_body_and_lends_one_slot`; wz-runtime-coop `ip_stack::heap_links_told_an_exact_slot_count_lend_that_many_and_no_more` |
| `driver::the_reserved_slot_is_lent_whole_and_is_the_links_own_memory` | the whole width whatever was asked, the same memory at every lend | `datagram::a_heap_link_over_lwip_is_the_datagram_body_and_lends_one_slot`. The slot no longer lies inside a driver: it is the link's region, which the stack lends (wz-runtime-coop `ip_stack::heap_links_told_an_exact_slot_count_lend_that_many_and_no_more`; on the slot profile the image's table, `ip_stack::a_socket_the_caller_holds_is_made_a_link_bound_to_the_peer_it_names`) |
| `driver::a_driver_made_in_place_lends_the_slot_inside_its_place` | a link made where it is kept carries no slot through a frame | wz-runtime-coop `ip_stack::a_socket_the_caller_holds_is_made_a_link_bound_to_the_peer_it_names` (written in its place, its frame buffer the table's); `session_slot_allocations::a_session_costs_the_heap_nothing_from_its_slot_to_its_close` (an lwIP link written into its session's slot) |
| `driver::a_send_with_no_peer_is_dropped_and_gives_the_slot_back` | a send before an acceptor has a peer is reported and its slot comes back | `datagram::a_heap_acceptor_over_lwip_drops_a_send_before_its_peer_and_gets_its_slot_back` (rewritten onto the heap link) |
| `driver::a_send_past_the_slot_is_refused_as_oversize_and_gives_the_slot_back` | a send past the slot is `Oversize`, nothing sent, the slot back | wz-runtime-coop `udp_link::a_send_past_the_slot_is_dropped_oversize_and_gives_the_slot_back` |
| `driver::the_in_place_receive_reads_a_lent_frame_in_the_macs_buffer` (`rx-hold`) | a datagram a MAC lent is read in the MAC's buffer and given back once taken | `datagram::under_rx_hold_a_datagram_is_lent_in_the_buffer_its_mac_wrote` (rewritten onto `LwipDatagram`); the link's read where the socket lends it, wz-runtime-coop `udp_link::a_link_over_a_lending_socket_reads_each_datagram_where_it_was_queued` |
| `driver::a_link_names_its_ends_in_the_cooperative_engines_locator_text` | a link names its peer and the address lwIP routes it from | `datagram::a_heap_link_over_lwip_is_the_datagram_body_and_lends_one_slot` (the ends); the text, wz-runtime-coop `udp_link::an_acceptor_is_bound_by_the_first_init_syn_and_answers_its_source` |
| `links::an_ipv6_locator_is_unsupported_and_binds_no_socket`, its `bind_driver` assertion (the test stays) | an IPv6 peer is refused before a socket is bound | `datagram::an_ipv6_address_is_refused_as_one_lwip_never_carries`; `links::an_owned_dial_of_ipv6_or_a_stream_is_unsupported_and_binds_nothing` |

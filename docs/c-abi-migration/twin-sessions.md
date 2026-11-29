# The API twin's multicast transport, whole: a group as a face of the one session (twin-sessions)

Status: the reading of the feature `multicast-transport` of `pico-api-coop-nostd` on integration m
(`cd4e64b41a`), its cause read in the code, the structure that leaves the feature the group's link
and its JOIN, and the steps, of which MC1, MC2, MC2b, MC5a and MC5d have landed (section 7). Lane
`twin-sessions-1128`, re-scoped by main on 2026-11-28 from the twin's sessions area to this feature
in every area. Nothing here was built, run or measured by this lane: every current figure is
**read** from a report or a library named in section 1, every expected figure is an **estimate**
that says its basis. It extends `feat-mcast.md`, `mcast-tx1.md` and `peer-rows.md` R5 (whose
steps F1 to F9, T1 to T3d and R5a to R5c are in this base) and changes none of them.

## 1. Readings

| reading | source | what it gives |
|---|---|---|
| the per-feature report of integration m | `size_ledger_gate.py --per-feature pico-api-coop-nostd` on `cd4e64b41a` (2026-11-28, zenoh-pico `6a881c21dad1`, GNU ld 2.42) | section 2: what the step `multicast-transport` adds, by area |
| the two libraries of that step | `shipped/pico-client-coop-nostd+4-142a56def538` (os-host, link-udp, scout, peer) and `+5-3c44f02c5c95` (and multicast-transport) under the gate's target directory: `nm --defined-only -S -C`, one address one body at its largest size, the names with every generic argument list below the first taken off, the two diffed by name | section 3: the step's bodies, 108,926 bytes to the byte (the report's total) |
| the twin's library with its line tables | `capability-cost/pico-api-coop-nostd/x86_64-unknown-linux-gnu/capi-nostd/libwz_capi_pico.so` of the same build, `objdump -d -l -C --inlines --no-show-raw-insn` | section 3.1: the feature's bodies in the whole twin, by inlined frame |
| zenoh-pico's side | `feat-mcast.md` section 2's rows A to G, read on the same pin; `vendor/zenoh-pico` | the 11,244 bytes zenoh-pico's two switches add |

## 2. What the feature adds, by area

| area | wz adds | zenoh-pico adds | excess |
|---|---:|---:|---:|
| sessions | 44,685 | 264 | 44,421 |
| driver | 23,816 | 4,637 | 19,179 |
| codec | 14,450 | 24 | 14,426 |
| transport | 13,656 | 5,930 | 7,726 |
| language | 11,285 | 396 | 10,889 |
| doors | 950 | 0 | 950 |
| keyexpr | 84 | -7 | 91 |
| **total** | **108,926** | **11,244** | **97,682** |

On 2026-11-27 the same step read 164,568 against 11,244 (`feat-mcast.md` section 1): the steps
landed since took 55,642 out of it.

## 3. What the feature adds, by part

Each body of the step's diff is put in the part whose work it is; the parts sum to 108,926 (a part
can hold a negative line: a body the step outlined or took out of the base). zenoh-pico's column is
`feat-mcast.md`'s rows on the same pin.

| part | wz | zenoh-pico | the largest bodies (wz) | kind |
|---|---:|---:|---|---|
| P1 the open of a group | 24,822 | 1,731 (D, with its read task) | `Core::join_group` 17,056 (by line, `api-size.md` 5.3: the host stack's join 8,888, the locator's read 3,067, `GroupFace::join` 4,113, the rest about 1,800), `GroupPlace::build` 3,971 (the dispatcher and its 32 member rows written in place, `PeerSlot::init_in` 2,024 of it), the open's doors and arena about 2,000 | the stack's join and the locator are the link's (P8); the rest is a second session made beside the links' |
| P2 the receive walk | 18,646 | 3,466 (B2) | `GroupRun::step`'s walk 12,541 (`reassembling_tail` 4,629, `dispatch_multicast_message` 4,169, a message's extent 764, a frame in place 729), `inbound::read_control` 2,956 (outlined: it was `drive::read_control_in_place`'s, -3,753 there), the sweep 1,742, `find_by_src` 1,652, the control views 1,393, `walk_lent_payload` 807 | a second walk: a member's Frame, Fragment, KeepAlive and Close read by the group's own walk over the group's own member rows, where a link's are read by the links' walk over the link's receive state |
| P3 the records to the engine | 9,726 | (in B2) | `MemberRecords::record` 4,987 (the member scope, D3), `hand_lent_push` 2,289 (outlined: two callers), `GroupEvents::event` 2,201, the group's `FaceRecords::dispatch` 1,027 | D3 (kept by the owner's ruling); the rest a second sink beside the links' `DirectSink` |
| P4 the shell: the wait, the step, the leave | 12,287 | (in D) | `link_wait` 3,501 (where `wait_on_faces` 2,157 went), `open_links` 2,220 more, `GroupPlace::step` 1,917, `step_group_row` 1,487, `poll_groups` 1,203, `GroupPlace::leave` 1,131, `read_awaited` 701 | contract in a second form: a group row is waited on, stepped and let go of by bodies of its own beside the faces' |
| P5 declarations and asks on the group | 10,830 | 72 (in D) | `TellGroups` 1,794, `InterestSide::stage_concrete_chain` 906, `drain_declare_replies` over the group's sink 747 (and the links' instance, outlined, 818), `GroupFace::publish` 802, the group legs of the engine's operations (`declare_write_filter` 931, `acquire_keyexpr` 757, `next_group_member` 682, `put_on_links` 565, `Core::announce_subscriber_to_groups` 488, `retract_keyexpr` 466, `undeclare_write_filter` 441) | a second telling: each operation's group leg beside its faces' walk |
| P6 transmit | 7,860 | 0 (E) | a second instance of the transmit walk (`TxRoute::write_n_msg` 1,127 more, `emit_fragment_chain` 715 more, `write_fragment` 617, `send_fragment` and the flushes about 500), `GroupTx::send_within` 734, the group's driver 720, the stage about 1,500, the lent writers only the group reaches (`InterestWire` 715, `ExtEntryWire::write_parts_in` 484, `DeclKexprWire` 288) | T3b's one walk compiled a second time; the stage keeps D2 (off in the preset) |
| P7 the beacon and the lease | 3,047 | 1,808 (C) | `encode_join_into_slice` 1,021, `zp_send_join` 705, `session_duties` 528, the stage's `join_at_once` and `write_join` 623 | contract: zenoh-pico's own work, in about its size |
| P8 the link | 9,191 | 4,239 (A) | `HostGroupReceive` 2,062, `Plan::fill_unspecified` 983, the interface table 2,241, the address parsers 1,822 (`SocketAddr::from_str`, `IpAddr::from_str`, `read_ipv6_addr`, `CharSearcher`, `memchr`), `drop_sent_by` 647, the socket's open and options 860, less the scouting locator's inlined parser (-820) | contract in a larger form (the link lane's, T-LINK); with P1's stack join and locator read, 21,146 against 4,239 |
| P9 language | 3,506 | 396 | `RawVec` growth 1,541, `Rc::drop_slow` 627, `Vec::clone` 451, the drop glue of `GroupPump`, `GroupFace` and an `Option` 893 | heap containers on the group's path where the session's rows are bounded |
| P10 the owned writers of a build without liveliness | 9,773 | 0 | the trait default of `enqueue_declaration_reply` 3,493, `DeclareWire::write_source` over `DeclareIn<Heap>` 2,694, `MsgPutWire` 1,260, `PushWire` 517, `ItemBody::write_wire` 525, their drop glue 1,284 | not in the twin: a gating fact in two crates (3.2) |
| rest | -762 | 0 | the links' lent interest writer's closure outlined (-757) | |

### 3.1 The twin read whole

In the twin's own library (every feature on), 54,831 bytes have their innermost source line in a
file only the feature compiles, and 79,904 lie in a body whose inline chain holds one:
`engine/group.rs` 13,806, `multicast_dispatch.rs` 9,813, `wz_runtime_posix::multicast` 8,535, the
group's stage 4,011, the interface table 3,231, `multicast_tx.rs` 2,359, `multicast_rx.rs` 2,098, the
locator 1,875, `host_group.rs` 1,686, the group's reply sink 1,513, the member scope 1,446. The
engine's group face keeps a member table of its own (`crates/wz-capi-coop/src/engine/group.rs` @
`struct MemberRows {`: `take_untold` 495, `holds_untold` 445, `keep_untold_of` 290, `first_untold`
286, `rows_held` 204, the member row's readers about 700) beside the session core's
(`crates/wz-session-core/src/multicast_dispatch.rs` @ `pub struct MulticastDispatcher<`).

### 3.2 P10: why the step holds owned writers the twin does not

The group's reply trait states each reply method under the session core's features and gives it an
owned default (`crates/wz-session-core/src/multicast_reply_sink.rs` @
`fn enqueue_declaration_reply(&self, reply: DeclarationReply<'_>) {`: the owned `Declare`, enqueued
as an owned item). The group's stage overrides it under `wz-session-mcu`'s own features
(`crates/wz-session-mcu/src/group_drive/stage.rs` @
`#[cfg(any(feature = "liveliness-token", feature = "client-subscriber"))]`). The engine's `group`
names `wz-session-mcu/transport-multicast` and `codec-push` (`crates/wz-capi-coop/Cargo.toml` @
`"wz-session-mcu/transport-multicast",`) and the core's `declare-subscriber` through features of its
own, never `wz-session-mcu/client-subscriber`, while `liveliness` names `wz-session-mcu/liveliness-token`.
So a group build without `liveliness` takes the default: the owned `Declare`, the owned item's one
writer (`ItemBody`) and every owned encoder it reaches, 9,773 bytes in the step, and the step
`liveliness` then reads codec -4,026 where the override takes them out again. This is
`mcast-tx1.md` 20.18's open item, read on the report: a trait surface gated by one crate's features
and overridden under another's. No zenoh-pico preset case links a group without liveliness, so the
twin is unchanged by it; the feature's row is not.

## 4. The cause: a second session beside the first

zenoh-pico has one session over transports of two kinds. A multicast transport's member is a peer
whose common part is a unicast peer's (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h`
@ `} _z_transport_peer_common_t;`); its receive finds the peer by address
(`vendor/zenoh-pico/src/transport/multicast/rx.c` @ `_z_find_peer_entry(ztm->_peers, addr)`) and
hands each network message to the handler a unicast receive hands it to, with the peer
(`vendor/zenoh-pico/src/transport/multicast/rx.c` @
`_z_handle_network_message(&ztm->_common, &curr_nmsg, &entry->common)`); its send is the one
transmit function of every transport (`vendor/zenoh-pico/src/transport/common/tx.c` @
`_z_transport_tx_send_n_msg_inner`). Its session (`src/net`, `src/session`) does not know a group
exists: sessions +264.

wz holds a group's facts in layers of their own, beside the links':

| fact | a link's | a group's | part |
|---|---|---|---|
| a peer's receive state (the conduits' numbers, a chain being reassembled, the patch) | the link's session and its Router | a member row of the dispatcher (`PeerSlot`: an SCE machine, `MulticastRxConduits`, the lease), its chains in the group's Router keyed by the row | P2 |
| the walk of a datagram | `drive::walk_records_in_place` | `multicast_rx`'s walk (`dispatch_multicast_message`, `reassembling_tail`) | P2 |
| the records to the engine | `DirectSink` | `MemberRecords`, `GroupEvents`, the group's `FaceRecords` | P3 |
| who the peers are, for watchers | the face table's rows | the engine's `MemberRows` beside the dispatcher's rows | 3.1 |
| a peer's departure | the face's going | three bodies: a Close, a JOIN whose terms changed, a lease that ran out | P2, MC1 |
| the wait and the step | the faces' wait (`wait_on_faces`) and read | `link_wait` over faces and groups, `step_group_row`, `poll_groups`, `read_awaited` | P4 |
| telling a declaration | the faces' walk under the held faces | `TellGroups` and each operation's group leg | P5 |
| replies to an ask | the link's drain (`SessionLinkActions`) | the group's drain over `MulticastReplySink` | P5 |
| the transmit walk | `TxRoute` over the link's route | `TxRoute` again, under `GroupTx` | P6 |

Each row is a second body of the same work, so the feature pays the session's work again: the
excess of sections 2 and 3 beside zenoh-pico's 11,244.

## 5. The structure: the group is a face, its members are its peers

The target is zenoh-pico's form in wz's layers (`docs/c-abi-architecture.md` section 3, one fact in
one layer): a group is a row of the face table whose link is a datagram link with membership, and
whose peers are its members.

1. **One peer row.** A member is a peer of the group's face with the receive state a link's peer
   has: one type for the conduits' numbers, the chain slot and the patch, held by a link's row for
   its one peer and by a group's row for each member. What only a member has (its address, its
   lease, its zid as its JOIN states it, its D3 scope) is the member's columns. The engine's
   `MemberRows` and the dispatcher's `PeerSlot` are one row: the mark a watcher reads (told, untold)
   is a column of it.
2. **One walk.** A member's Frame and Fragment are read by the links' walk, entered at the member's
   peer row the group's walk found by address. The group's own walk keeps what a link has no
   message for (the JOIN, the member's admission, its Close, its lease) and hands the rest on; the
   records reach the engine through the links' sink, with the member's tag D3's scope reads.
3. **One departure.** A member leaves by one body whatever its reason, the body a face's going runs
   for its peer: its chains aborted, what it declared retracted, its row freed and told.
4. **One send.** The group's `TransportTx` is the link's walk compiled once: the group's driver
   answers the walk as a link's does (`mcast-tx1.md` section 9.2), and no second instance is linked.
5. **One telling and one drain.** A declaration's legs walk the face table and reach a group row
   through its send place (`peer-rows.md` 7.12, R5's rest); an ask's replies are drained by the
   face's drain into the face's sink. `TellGroups` and the group legs of each operation go.
6. **One wait and one read.** A group row is waited on as a link's row is (its receive socket a
   link's wait) and stepped where the read's walk reaches it (R5c landed that walk); `link_wait`'s
   group arm, `poll_groups` and `read_awaited` fold into the faces'.
7. **The open in place.** The join builds the group's row where it lies, as a link's session is
   placed (`place_link_session`); the host stack's join and the locator's read are the link's form
   (the link lane, T-LINK).

What the feature keeps of its own then: the link (two sockets, membership, `iface` and `join`),
the JOIN (its encode, decode and judge, the beacon), a member's admission and lease, D3's scope
(the owner's, kept), D2's hold (off in the preset). Expected end state, by part: P8 and the link's
part of P1 at the link lane's form, 6,000 to 9,000; P7 3,000; the members' rows, admission and
lease 2,000 to 3,000; D3's scope 3,000 to 5,000; the demultiplex by address 500 to 1,000: **about
15,000 to 21,000 against 11,244**, from 108,926.

## 6. Steps

Each step keeps every byte the group puts on the wire and every record it hands up; none touches
the client cases (`pico-client-coop-nostd` compiles no group: its bytes and the pico-compare
subprofile's receive Ir do not move). "Twin" is `pico-api-coop-nostd`, "step" the per-feature row.
Main measures each against `cd4e64b41a`.

| step | change | twin, expected | step row | receive Ir | basis | after |
|---|---|---:|---:|---|---|---|
| **MC1 (landed, section 7)** | a member's departure in one body (`MulticastDispatcher::depart`): the Close, the JOIN whose terms changed and the lease's sweep call it, and the member slot's eviction answers the departure it owes instead of calling an observer | -400 to -800 | the same | none: a departure is never a sample | read: `retire_member` 726 in two bodies, `PeerSlot::evict` 407 in three, `sweep_with`'s inlined take 396; one body of about 450 and three calls | none |
| **MC2 (landed, section 7)** | P10: the engine's `group` names the stage's plane of subscribers (`wz-session-mcu/client-subscriber`) beside the core's, which every engine build declares, so the stage's lent override is the one taken | 0 | -8,000 to -9,000, and the step `liveliness` codec about +4,000 back (the owned writers no longer leave there) | none | read: P10 9,773 less the lent override's body inlined in the drain, 700 to 1,000 | none |
| **MC2b (landed, section 7)** | the trait's form of the same fact: one lent method with no default, `enqueue_reply(MulticastReply)`, whose kinds are the core's features read in the core; a backing states once whether it queues the owned item (`MulticastReply::to_item`) or writes the reply where it lies (`MulticastReply::encoded`), so no crate that backs the trait mirrors a feature of the core's, and MC2's line in the engine's `group` goes | 0 | 0 against MC2 | none | the stage's five lent bodies are one dispatch inlined at each of the sink's methods, each keeping its one kind, as a method a kind did | MC2 |
| MC3 (re-planned, 6.1) | one member row (5.1's second half): the columns of the engine's `MemberRows` in the dispatcher's row. The engine's rows outlive the session and are read where the dispatcher is not; done by MC5's peer row, which places the member rows in the group's cells across joins | in MC5 | in MC5 | none | read: `MemberRows` and its readers about 3,000 (3.1) | MC5 |
| MC4 (landed as MC4a to MC4c, 6.4) | one transmit instance (5.4): `TxRoute` is compiled over the links' typed sink and again over the group's driver object; one instance is the group's socket a link of the typed set | -2,900 to -4,000 | the same | none on the read; a group's put the link's one walk | read: the group's instance 2,921 and `GroupTx::send_within` 1,069 (6.1) | T-LINK |
| MC5 (MC5a, MC5d and MC5b' landed; MC5c re-planned, 6.5) | one peer row and one walk (5.1, 5.2): the member's receive state the link's peer's, the group's walk handing a Frame and a Fragment to the links' walk | -8,000 to -14,000 | the same | a group's datagram: the links' walk; a link's: none | read: P2 18,646 and P3's sinks about 4,700, against zenoh-pico's 3,466 | none (MC3 folded in) |
| MC6 | one telling and one drain (5.5) | -3,000 to -6,000 | the same | none | read: P5 10,830 | R5's rest (the group row's send place) |
| MC7 | one wait and one read (5.6) | -4,000 to -7,000 | the same | none on a link's read | read: P4 12,287 | MC5 |
| MC8 | the open in place (5.7), and the link at the link lane's form | -8,000 to -14,000 | the same | none | read: P1 24,822 and P8 9,191 against 5,970 | MC5, T-LINK |

MC1 and MC2 each change one seam of one layer and are read to the line without a build; MC3 to MC8
change the row a group's member is, and each is written with the line reading of its bodies in hand
and the compile loop of a lane that builds, one step a commit.

### 6.1 What the code showed of MC3, MC4 and MC5

**MC3 is MC5's.** The engine's member table (`crates/wz-capi-coop/src/engine/group.rs` @
`struct MemberRows {`) lies in the join's `FaceCells`, which the face reads with no session at
hand (the connectivity rows, `member_zid_from`, the count of members a get waits on), and it
outlives the session: `GroupFace::take_outcome` keeps the rows of members gone whose change is
untold, and `GroupFace::keep_untold_of` hands them to the next join, whose admission counts them
through `RowsHeld`. The dispatcher's rows are built with each session in the group's place
(`GroupPlace::build`) and dropped by its `leave`, and the place is held by the read slot's
`GroupPump` (the direct form) or inside the session's task (`wz_round`), neither of which the face
reaches. So the engine's columns cannot move into the dispatcher's row while that row is the
session's. The one row is the other way round: the dispatcher's member rows placed in the group's
cells, one table for every join of the group, read there by the face and by the walk, with the
untold mark a column of it; that is MC5's peer row, and `RowsHeld`, by which the two tables agree
now, goes with the second table.

**MC4 waits on the link.** The twin's library holds `TxRoute` twice (`nm -C`): over
`CoopRuntime<PosixClock, IpLink<..>, ..>`, the links' typed sink set, and over
`CoopRuntime<PosixClock, dyn BoxedLinkDriver, ..>`, the group's (`GroupStage`: a group is no link
of the stack's typed set). The group's instance is `write_n_msg` 1,386, `emit_fragment_chain` 782,
`flush_conduit` 200, `send_lent_on` 186, `emit_fragments_encoded` 152, `send_fragment` 147 and
`drain_conduits` 68, 2,921 bytes, beside `GroupTx::send_within` 1,069 of its own. The walk is
generic over the runtime, whose sink is the link's type, so one instance needs the group's
datagram socket in the links' typed set, a kind of `IpLink`: the link lane's form (T-LINK). A walk
that took its sink as an object would be one instance at once, but every link's send would then
call through a table, and the client cases' Ir is not to pay for the group's bytes.

**MC5, read.** The two receive paths already share the record: each lent record becomes its event in
one place (`crate::driver_loop::report_lent_record`), and the links' record walk
(`crates/wz-session-core/src/drive.rs` @ `fn walk_records_in_place<`) reads of its session only
its counters and its namespace (`count_rx_network_messages`, `count_rx_record`,
`apply_namespace_ingress`). What is held twice is the walk of a datagram's transport messages (a
Frame's and a Fragment's header, the channel's gate, the chain) and the state it judges on: a
link's gates are the runtime's words (`crates/wz-session-core/src/session_actions.rs` @
`rx_sn: crate::sn::RxConduitWords<R::Word>,`, judged by `admit_judged` under no lock), a member's
plain fields under the dispatcher's `&mut` (`crates/wz-session-core/src/multicast_dispatch.rs` @
`rx_sn: crate::sn::MulticastRxConduits,`, seeded per conduit from its JOIN), and a link's chains
are in the session's Router while a group's are in a Router of its own in the group's place
(`GroupPlace`'s `reasm`). MC5 is four commits, each with a compile loop:

- MC5a, one gate: a member's conduits the link's words over the runtime's word, the JOIN's two
  seeds (`seed_plain`, `seed_per_priority`) seeds of it; the dispatcher then names the runtime's
  word, which it does not today.
- MC5b, one Router: a group's chains in the session's Router, keyed by the face's row and the
  member's, and the group's place without a Router of its own.
- MC5c, one walk: the walk of a datagram's transport messages one body over the gate, the chains
  and the record sink, entered by a link at its one peer and by a group at the member its
  address finds; the group's walk keeps the JOIN, the admission, the Close and the lease.
- MC5d, one sink: the group's `MemberRecords`, `GroupEvents` and `FaceRecords` folded into the
  links' `DirectSink`, the member's tag what D3's scope reads.

### 6.2 What the code showed of MC5b, MC5c, MC5d and MC4's link

**MC5a landed** (section 7): a member's gates are the link's type, `RxConduitWords`, in a word
the dispatcher is built over (`MulticastDispatcher<MAX_PEERS, Grow, W>`, `W` a cell by
default), and the engine's group names its links' word
(`crates/wz-capi-coop/src/engine/group.rs` @ `type GroupDispatcher = MulticastDispatcher<`), so
in the form whose links keep atomic words (`WZ_COOP_VALUE_LOCKS`) a member's are atomic too.

**MC5b's premise does not hold in the twin's form.** The twin's read is the direct one (no
`wz_round`), where there is no Router of the session to put a group's chains in: each face holds
its own, keyed by no peer (`crates/wz-capi-coop/src/engine/direct.rs` @
`/// The face's Router, which the pump's receive is lent for each read.`, and
`crates/wz-capi-coop/src/engine.rs` @ `const _: () = assert!(!<RouterPeers as ChainPeers>::KEYED);`).
The group's place holding a Router of its own is then the faces' form, and what differs is the
Router's type: the group's is `CoopReassembly`, the MCU pool's dims over chains it stages in
storage of its own (`crates/wz-runtime-coop/src/reassembly_rx.rs` @
`pub type CoopReassembly = ReassemblyDispatcher<MCU_REASSEMBLY_SLOTS, MCU_REASSEMBLY_SLOT_SIZE>;`),
where a face's is `SessionReassembly` over the session's chain source (`face_router`). The step
is re-planned as **MC5b', one Router type**: the group's Router a `SessionReassembly` keyed by
member (`ManyPeers`, the chain key the member's row) over the session's chain source, so the
group stages no chain in storage the session's tables do not account for. Open before it is
written: the session's chain table is sized for its links' chains (`LENT_CHAINS` and the one
rejoined message); a group's members need a bound of their own in it (the per-peer quota times
the members a group admits at once, or one quota shared by the group), which is a budget the
arena states, not a line of code. It removes the second staging, not the second instance of the
ingest: the faces' Routers are `OnePeer` and the group's would be `ManyPeers`.

**MC5d comes before MC5c.** The group's record walk is one body already
(`crate::driver_loop::walk_lent_payload`, over `&mut dyn EventSink`), and the links' is
generic over the sink (`crates/wz-session-core/src/drive.rs` @ `fn walk_records_in_place<`), an
instance for each sink type the build passes. One walk of a datagram's transport messages is one
instance only over one sink type, so the sink is folded first (MC5d), and the walk (MC5c) then
takes the peer's facts the link's walk reads of its session (its counters, its namespace, the
gap policy and the framing error its machine hears) through one seam that a link's session and a
member's row both answer. A walk over `dyn` facts would be one instance at once, but the
client cases, which compile no group, would then pay an indirect call per record on their
receive, and their receive Ir is not to grow.

**MC4's link is unowned.** No live branch carries the group's socket into the links' typed set:
`driver-diet-1128`, `arch-l0-driver-1128` and `group-link-writer-1128` are merged into main
with nothing ahead of it, and `docs/win-budget/size.md` section 9.2 names the typed set
(`IpLinks`' one enum over `Udp`, the port's peer, `Tcp`, `Tls`) as lane T-LINK's, with no step
for a group. MC4 is then this lane's: a variant of the stack's link enum for the group's joined
socket and its sender, so `GroupStage` runs over the stack's link type and not
`dyn BoxedLinkDriver`, and the group's `TxRoute` is the links' instance.

### 6.3 What MC5d did, and what the code showed of MC4

**MC5d landed** (section 7): a step of a face's read hands the face's records to one sink type
(`crates/wz-capi-coop/src/engine/direct.rs` @ `struct DirectSink<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static> {`),
whatever the face's kind. What differs between a link's records and a group's is read where an
answer is written: the answer is one type, the session core's `FaceSink`
(`crates/wz-session-core/src/response_sink.rs` @ `pub enum FaceSink<L, G> {`), a link's actions or
a group's replies, which forwards each reply, declaration reply and prune to the sink of the kind
it holds; a build that joins no group answers through the link's actions alone, as before. The
group's notes (the asks of its members, its members) and the session's lock its step is made
under are the sink's own, held only for a group's records, so `GroupHand`, `GroupEvents` and
`GroupHandOff` go, and the group's pump lends its step, its notes and its records apart
(`GroupPump::lend`). The dispatch of a record (`RecordsLent::dispatch`), the queries' face, the
copied records' walk and the registry's settle, flush and dispatch are then one instance over the
one answer type, where each was compiled for a link and again for a group. One behaviour moves to
the link's: the sink is told each frame's end, so a group's run of Pushes is drained at the end of
its frame, as a link's is, and not once after the step's datagrams.

`MemberRecords` (the member scope, D3) stays a wrapper of the session core's group walk: the scope
is a column of the member's row, which the walk holds and the engine's sink does not reach, so it
is a fact of the peer the walk is entered at, and it goes into the walk's seam with MC5c, not into
the sink.

**MC4 is a seam of two crates.** The group's stage is made over a runtime whose link sink is the
driver object (`crates/wz-session-mcu/src/group_drive/stage.rs` @
`R: SessionRuntime<LinkSink = CellRc<dyn BoxedLinkDriver, N>>,`), and the stack's link enum
(`crates/wz-runtime-coop/src/ip_stack.rs` @ `pub enum IpDriver<`) lies in `wz-runtime-coop`,
under the crate that holds the group's driver (`wz-session-mcu` depends on `wz-runtime-coop`, so
the enum cannot name `GroupDriver`). The variant is then a parameter of the stack's set: the set
the composer closes (`LinkSet`, `ClosedSet`) takes a group's link as one of its kinds, filled by
the engine with its group driver, so `SinkOf<L>` holds a group's sender beside the stack's links;
and `GroupTxStage::joined` is written over a runtime whose sink is that set's, not the object. The
pace the driver waits with (`DriverPace`, the engine's) moves with it to where the set is
filled. MC4 is these two seams, each with its compile loop; it changes no client case, whose set
holds no group.

### 6.4 What MC4a did, and the measure of MC1 to MC5d

**MC4's seam is a dependency inversion** (main's ruling): the stack's closed set of links takes the
one kind of link its composer adds as a type parameter, an uninhabited type by default, and the
composition that joins groups fills it with the group's driver, so `wz-runtime-coop` names no type
of `wz-session-mcu`'s. MC4 is three commits, each compiling alone (all landed, section 7):

- MC4a (landed, section 7): the set and the stack. `IpLink` holds a variant `Added(X)`, `X` the
  kind the set adds (`LinkSet::Added`, a generic associated `Pump<E>` beside it, so a set is a kind
  and not a relation to one link type); `ClosedSet<X = NoLink>` closes the stack over it and
  `OpenSet` adds none. `NoLink` is an empty enum: its variant is no link a build holds, and every
  match of a link's variant drops its arm, so a client case pays nothing. A composer places its link
  through the sink type the session's actions send through (`session_drive::HoldsLink`): a closed
  set's `IpLink` writes it as the added variant in a heap cell of its own (as a stack's link is
  written where it lies) and hands back the whole link and a handle on the field, one cell; the
  driver's trait (`dyn BoxedLinkDriver`) holds any driver behind its table, as the open sets and the
  two-stack composition (`EitherLinks`) send. `IpLinks::closed::<X>()` names the kind, and
  `wz-capi-pico` names the type of its closed links, so the kind is the composition's.
- MC4b: `GroupDriver` a link of a set (`SessionDatagramLink`: it holds no input, the group's pump
  reads its transport), and `GroupTxStage::joined` handed the placing of its driver
  (`hold`: the sink of the runtime the stage is made in and the typed handle), so the stage is made
  over any runtime and not only over the driver object.
- MC4c: the engine's group over the set's sink: `CoopLinks` holds a group's driver as one of its
  links (`hold_group`, over `HoldsLink`), `ComposedLinks::Closed` fills the closed set's kind with
  the group's driver where the build joins groups, and the group's stage is `GroupTxStage` over
  `LinkRuntime<C, SinkOf<L>>`, the links' runtime, so its walk (`TxRoute`) is the links' instance.
  The group's types are then over the links' sink type (`GroupFace<K, C>`, `K` the links'
  `SinkOf<L>`), not over the links: the sink names the walk's runtime, and an implementation over
  the group's replies (`RecordActions for &GroupReplies<K, C>`) names every parameter outside a
  projection only so. The driver names none of the stack's types: its pace holds the stack's
  waits behind the session's pace object (`Pace::wait_room`), as the session's tasks and clock
  are, so the closed set's kind is one type, `FaceDriver`.

**MC1 to MC5d measured** (main, against main `7dad16d25`, twin 658,075): at MC5a 659,596 (+1,521),
at MC5d 658,942 (+867), the client unchanged and then -105. The steps' readings (section 6) gave
MC1 -400 to -800 and MC2, MC2b and MC5a about 0, so one of them grew. Read: the twin is the form
with a lock for each value (`wz_value_locks`: `std` or `host-sys` on a host with 64-bit atomics),
whose links keep their gates in `AtomicU64`; MC5a gave a member's gates the links' word
(`GroupDispatcher` over `LockKind::Word`), so each member's frame and fragment, at every site
the dispatcher's walks inline it, judged by a compare-and-swap loop where a plain store was
before. The dispatcher is reached under the one hold of its place (`GroupStep::run`, `&mut`), so
no two judges meet at a member's gate: the members keep the link's gate type in the dispatcher's
own word, a cell, where the compare-and-swap folds into the store (`f5266ebca1`). Not measured by
this lane; if the branch stays above 658,075, the next reading is MC2b's (the sink's methods each
inline the stage's `enqueue_reply`, which is the one place a kind is written from where it lies),
attributed by measuring `e815cca593` and `06c66dda8f` apart.

### 6.5 What the code showed of MC5c, and MC5b' landed before it

**MC5c's premise does not hold as written.** The brief's seam was one walk of a datagram's Frame
and Fragment over one sink type, `DirectSink`, and a facts type with a link's and a member's arm.
The code has neither walk over `DirectSink`: a link's walk is handed the runtime's wrapper of the
read's sink (`crates/wz-runtime-coop/src/session_drive.rs` @
`struct LinkSink<'a, L: ?Sized, F: ?Sized> {`, private to that crate, whose `takes_another` and
`holds_datagram` ask the link), and the group's walk takes the read's sink as an object
(`crates/wz-session-core/src/multicast_rx.rs` @ `on_event: &mut dyn crate::driver_loop::EventSink,`)
wrapped by `MemberRecords`, so the record walks are `walk_records_in_place` over `LinkSink<L, F>`
and `walk_lent_payload` over `dyn EventSink`, two bodies over two sink types. And the Fragment
half is generic over the Router (`crates/wz-session-core/src/drive.rs` @ `fn fragment_in_place<`,
over `SLOTS, CAP, S, P`), whose group instance was another type (`CoopReassembly`, four slots of
4,096 bytes staged on the heap, `ManyPeers`) than the faces' (`SessionReassembly`, `OnePeer`). One
instance of that half needs one Router type first, which is MC5b'; so MC5b' landed first
(section 7). In the twin's features (`rx-lent-control`, no `routing-namespace`) the links'
record walk reads nothing of its session, so after MC5b' what still makes two instances is the
sink type alone. MC5c is re-planned as three seams, each with a compile loop:

- the group's walk generic over the sink it is handed (`dispatch_multicast_inbound_kept`,
  `walk_kept`, `ingest_multicast_fragment_in_place` over `F: EventSink`, not the object), the
  member's D3 scope a column the record walk is handed (the member's `MemberDeclarations`, absent
  for a link) where `MemberRecords` wraps the sink today;
- the link sink a seam both reads name: the group's driver is a link of the closed set since MC4c
  (`IpLink::Added(FaceDriver)`), so the group's walk is handed the links' wrapper over the group's
  link, whose `takes_input` and `keeps_input` answer the group transport's keep, as
  `GroupWalk::may_stop` does now;
- `walk_lent_payload` folded into `walk_records_in_place`, and the group's frame and fragment
  arms into `frame_in_place` and `fragment_in_place` behind a gate seam per arm (a link's
  `admit_head_in_place` on the runtime's words, a member's `ingest_frame_by_src_qos` on the
  dispatcher's cell words), the walk one instance.

**MC5b' as landed.** The read gives every face a read slot with a Router of its own
(`crates/wz-capi-coop/src/engine/direct.rs` @ `router: SessionReassembly,`), the group's row
among them (made by `made_at(group.at(), || core.face_router())`), and the group's place held a
second Router beside it, so a group's row held one Router idle and one of its own type. The step
is then not a Router of the session made for the group, as planned in 6.2, but the group's face's
own: its members are the face's peers. The faces' Routers key their chains by peer in a build that
joins groups (`RouterPeers = ManyPeers` under `group` and no `wz_round`), a member keyed by its
row in the dispatcher (`multicast_chain_key`), staged in the session's chain buffers under the
session's one bound, as a link's are; a member that finds none refused as a link's chain is, and
reported by the same drop event. The place keeps no Router. A member's row is the next session's
again, so a session's first step ends every chain a former session left
(`ReassemblyDispatcher::abort_every`), and its end ends its own at once, giving their buffers back.
A build that joins no group keeps `OnePeer` (the client cases, whose bytes and receive Ir do not
move). The group's concurrent chains are now the session's: the slots of one Router
(`SESSION_REASSEMBLY_SLOTS`, two) and the session's chain buffers, shared with the links, where
the place held four slots and buffers of its own. That is the brief's "no reservation for the
group"; a deployment whose members fragment at once on more channels than that is answered by the
session's chain bound, which the arena states.

### 6.6 MC5c read to the line, and its first seam

**The read figures.** The twin's explain run (`explain-pico-api-coop-nostd.json`, 2026-11-28) is of a
build before MC4b, MC5d and MC5b' (its names are `FaceRecords`, `GroupRun`, `CoopReassembly`), so
each body below is priced as it was read and its successor named. Bytes are whole-body sums over
the areas the line tables split a body into (sessions, transport, driver, codec, language).

| body (twin) | read | areas | what MC5c does to it |
|---|---:|---|---|
| `GroupRun::step` closure 2, the group's receive with `dispatch_multicast_inbound_kept`, `walk_kept`, the frame arm and the fragment ingest inlined | 12,255 | 4,895 + 5,215 + 256 + 1,647 + 242 | seam 1 makes its sink the read's type; seam 3 takes the Frame and Fragment arms out to the links' walk, leaving the JOIN, the admission, the Close and the lease |
| `MemberRecords<dyn EventSink>::record`, the member scope with the lent Declare's codec inlined | 4,987 | 1,260 + 107 + 1,882 + 1,738 | seam 1: the wrapper goes, its body the column's (`scope_lent_record`), inlined in the record walk |
| `MemberRecords`' other five methods (`event`, `end_records`, `holds_datagram`, `takes_another`, `end_rejoined`, `lend_rejoined`) | 141 | | seam 1: gone, each was a forward through a table |
| `walk_lent_payload` and its record closure | 882 | 586 + 296 | seam 1: over the read's sink; seam 3: folded into `walk_records_in_place` |
| `sweep_reassembling` over `CoopReassembly` | 1,742 | 1,084 + 525 + 98 + 35 | gone with MC5b' (its instance over `SessionReassembly` is the faces' Router type) |
| links: `walk_records_in_place` over `LinkSink<CellRc<IpLink>, DirectSink>` | 779 | | seam 3: the one record walk, a group's records through it |
| links: `fragment_in_place` (`OnePeer`, now `ManyPeers` in the twin since MC5b') | 3,069 | 34 + 2,748 + 287 | seam 3: a member's fragment staged through it, gated by the member's arm |
| links: `admit_head_in_place` | 244 | | seam 3: the link's arm of the gate seam |
| client: `walk_records_in_place` | 504 | | none: the client compiles no group, and seam 1 leaves its walk's source one body (`lent_in_place` inlined) |

The group's walk is then 12,255 + 5,128 + 882 = 18,265 bytes read in the twin, of which the part
MC5c can fold into the links' walk is the Frame and Fragment arms and the record walk; the JOIN's
decode (1,647 of codec), the admission and the lease stay the group's.

**What the code shows of the three seams**, read with the owner's ruling of 2026-11-29 (the plan
`twin-budget.md` 3.0: one receive walk and one sink; shared state holds data only, and what
changes per call is the call's context):

- Seam 1 (landed, section 7): the member scope is per-call state, so it is a column the record
  walk is handed (`walk_lent_payload`'s `member`, the member's `MemberDeclarations` or `None`),
  not a sink that wraps the read's sink; the walk and the group's dispatch are generic over the
  sink (`F: EventSink`), so the engine's group hands its `DirectSink` through
  `GroupStep::run`, `GroupPlace::step` and `GroupRun::step` with no table. The record a walk
  lends is made in one place (`lent_in_place`), which the links' `report_lent_record` and the
  member's `scope_lent_record` both call.
- Seam 2 is not the wrapper alone. `LinkSink::takes_another` answers the link's `takes_input`
  and `holds_datagram` its `keeps_input`; a group's walk asks the read's sink
  (`DirectSink::takes_another`, the session not closed) and takes `may_stop` from the group
  transport's receive half (`GroupTransport::keeps_input`), while the group's driver as a link
  holds no input (MC4b, `as_a_link_the_driver_hands_no_input`). One sink type needs the group's
  answers in the driver's link, and the receive half is not the driver's; by the ruling those two
  answers are the read's context, not a field of the driver's cell. Re-planned: the wrapper asks
  what the read holds, not a link type: a gate of the read (the link's read asks its link, the
  group's its receive half and its session's end), asked at each record as now, since a link's
  room changes as records are handed. Open before it is written: whether that gate is one type for
  both (an enum of the two, matched at each ask, which the client's walk would pay a compare for
  unless the client's set names no group) or a parameter that keeps two instances of the wrapper
  but one of the walk below it, which is what seam 3 needs.
  Ruled (b), the answers data of the read's context filled by a thin wrapper per read. What the
  code shows against a value filled once per datagram: a link's `takes_input` is not a constant of
  the read but changes as records are handed. The round's admission
  (`crates/wz-capi-coop/src/round.rs` @ `self.has_room() && self.pump.takes_input()`) answers
  `false` once the records it took fill the round, which is how a round stops part-way through a
  datagram and keeps the rest; the admission gate (`crates/wz-capi-coop/src/admission_gate.rs` @
  `!self.shut() && self.pump.takes_input()`) turns `false` when a record shuts it. A value read
  once before the walk would hand every record of the datagram past that point. So the value
  carries the per-record answer as data the walk reads at each record: the read's room and its
  shut mark as words the wrapper lends (a count of the room left and a flag), with the link's own
  `takes_input` read where the wrapper is built. Not written: it moves the round's and the gate's
  room into words the walk reads, a seam of `wz-capi-coop`'s round and admission that this lane
  has not read to the line; the ruling's owner decides between that and a value per datagram that
  gives up the part-way stop.
- Seam 3: `walk_records_in_place<R, T, F>` takes `&SessionLinkActions<R, T>`, read only for an
  owned record (a build that strips a namespace or does not lend every record) and for
  `transport-stats`' count; a group's walk has no actions. Since MC4c the group's runtime is the
  links' (`LinkRuntime<C, SinkOf<L>>`, `CoopTime<C>`), so `R` and `T` agree; what differs is a
  column: the record facts are the link's actions or the member's (its scope and its count), and
  the Frame's and the Fragment's gate are an arm each (the link's `admit_head_in_place` on the
  runtime's words, the member's `ingest_frame_by_src_qos` and `ingest_fragment_by_src_qos` on the
  dispatcher's cells). It is one instance only once seam 2 makes the sink one type.

**Expected, seam 1.** Twin -300 to +600: the five forwarding methods and their table go (141 B and
a vtable), and the indirect call at each record; `DirectSink::record` may be inlined at the walk's
two arms (the member's and the plain one) where one indirect call was. Receive Ir: a group's
record one indirect call less; a link's none (`report_lent_record` keeps its body,
`lent_in_place` inlined into it). The client unchanged in code. Seams 2 and 3 together: the
group's Frame and Fragment arms and the record walk out of the 18,265, about -5,000 to -8,000,
the estimate of 6.1's MC5 row narrowed to what the reading shows can move.

### 6.7 Seam 2 measured, reverted, and where its answers go

**What main measured** at `8db714746c` against main's base (client 182,670, twin 658,075): the
client 182,874, +204 B. The client is the direct form (`os-host` names the host's lock, so the
build keeps no round and puts no gate before a link: `wz_round` is off, `build.rs`
`value_locks`). Of the two steps, `be26c23970` adds nothing there (the round is not instantiated
where no gate reads it); `a8dc3aa127` is the growth: every link of the client lends its words
through the link's table (`read_words`, one entry and one body per link type behind
`CellRc<dyn SessionDatagramLink>`), and the record walk, out of line and generic over the read's
sink, reads the words' room and admission at each place it asks for another record, words no
gate of the direct form ever fills. By the rule of the budget (a step that does not shrink is
reverted or restructured) both are reverted: `a2dde42880` (the links' half) and `a1d0130ac4`
(the round's words, which no reader is left for, and whose judge at every write the work form
would pay for nothing).

**What the measure shows of the structure.** Only two gates answer a link's `takes_input`
otherwise than `true`: the round's (`RoundGate`) and the admission's (`AdmissionGate`), both
built only in the work form (`wz_round`). No link type has an answer of its own (each forwards, or
is uninhabited). So the per-record answer is not the link's: it is the session's, and its form
decides it. In the direct form it is the session's end alone (`DirectSink::takes_another`, the
closed word); in the work form, the round's room for one record and, for a link not yet admitted,
its admission. The words a read is handed belong in the session's sink, which the engine's form
defines with its cfg in view, not in the link's table, which every form compiles.

**The design this gives seam 2 (not written):**

- One sink type in `wz-session-core` (`driver_loop`): the read's sink holds whether the datagram
  stays where it lies (the receive half's `keeps_input`, read once for the datagram) and the
  session's sink; it answers `takes_another` from the session's sink alone. The links' walk and
  the group's both hand it the same session sink, so the record walk is one instance (seam 3).
- The direct form: the session's sink is `DirectSink`, whose answer is the closed word, one load,
  inlined since the sink is a type parameter. The link's `takes_input` is no longer asked at each
  record, which takes the client's indirect call at each record out of its walk.
- The work form: each link task's sink is a sink of the engine's (it builds it with `wz_round`
  in view), answering the round's room for one record (asked under the session's lock, as the
  gates ask it now) and the link's admission; the group's task the same, with the round's lends
  and the stage's conduits (`GroupTxStage::sending`) beside them, in place of the closure
  (`GroupInputGate`). The gates keep answering `takes_input` between datagrams.
- Order: the work form's link-task sink first (it holds what the gates answer per record now), then
  the one sink type replacing `LinkSink` and the group's direct `DirectSink`, in one step, so no
  step holds both the link's per-record ask and the session's.

**A closed session, one rule for every face row.** A session closed by a callback stops its read at
the next record boundary on a link as on the group: before the next message of a datagram the
receive half keeps, and inside a `Frame` before its next record. Today only the group's walk
asks it (`DirectSink` is the group's sink directly); a link's walk asks the link and reads on,
its records then refused one by one by `CoopEngine::live`. The design above gives the links the
rule with no word of its own: the session's sink answers it. The deterministic test that holds it
comes with that step: a datagram of two messages (`[T_MID_KEEP_ALIVE, T_MID_KEEP_ALIVE]`, the
receive's own test of a kept datagram), a sink that closes on the first, one event handed and the
datagram noted to be resumed; red if the read's sink answers from anything but the session's
sink.

**Expected.** The client: lower than base by the indirect `takes_input` at each record site of
its walk, less one load each (not measured). The twin: the same on its links, and the group's walk
one instance with the links' once seam 3 folds the record walk. Receive Ir: a link's record one
indirect call less, one load more.

**What main measured at `8985169f4d`** (step 1 and the MC5c size fix on top of the reverts):
every test and clippy arm green; the client 182,526 (-144 against its base 182,670), the API
twin 656,365. MC4 (`6c81e85db8`, the twin 656,201) is in main's integration; what this lane
landed after it (MC5b', MC5c seam 1, step 1 and the size fix) is +164 B on the twin over MC4, so
it waits until no case grows. Main accepts the admission's one cell where step 1 put it, in the
link's gate cell: the engine's face row may be freed while an aborted task's cell is still held,
and the task's pump handle is what keeps that cell alive.

**Step 1, the work form's sinks** (`c4f6362b2c` links, `df1cad4880` the group). A link's
`FaceDispatch` holds the room of one record (`ReadRoom`, the value its gate is given) and,
with `listen`, a handle that does not count on the gate's `Admission`; it answers
`takes_another` from the round (`round::takes_a_record`) and the admission, what the gates
answered per record through `takes_input`. The group's pump (`MulticastPump::step`,
`step_reading`) takes its sink as an `EventSink` and asks it `takes_another` before each
datagram; `GatedEvents` and `GroupInputGate` go, and the engine's `GroupSink` answers the
stage's conduits (`!GroupTxStage::sending`) and the round's read of a group
(`round::takes_a_group_read`). Neither form the C1cs cases build is the work form (`wz_round`
is `threads` without value locks), so step 1 moves neither case.

**The MC5c size fix** (`8985169f4d`). Seam 1 made the group's receive chain
(`dispatch_multicast_inbound_kept`, `walk_kept`, `GroupRun::step`, `GroupPlace::step`,
`GroupStep::run`) generic over the sink, so the whole chain was made again for `DirectSink`
with each record's event inlined at every site, and `lent_in_place` (always inlined) twice in
each walk. The five take `&mut dyn EventSink` again (one instance), and `walk_lent_payload`
makes the record once and hands it to the member's scope or to the sink.

**Step 2, one read sink** (`5606e59a2e`). `wz_session_core::driver_loop::ReadSink` (with
`rx-in-place`) holds whether the receive keeps the datagram, read once for it, and the
session's sink; `takes_another` is the sink's, `holds_datagram` the receive's. The links' read
(`LinkSession::take_input`) hands its walk `ReadSink::new(link.keeps_input(), on_event)`, and
runtime-coop's `LinkSink` goes: a link is no longer asked at each record. The group's direct
walk already asks only its session's sink (`GroupWalk::may_stop` is the receive half's
`keeps_input`, and each further record asks `events.takes_another()`), so it is not wrapped:
the wrapper would add nothing its walk reads; seam 3 folds the two walks, and the group's
`may_stop` with the links' `holds_datagram`, into one.

- Behaviour: in the direct form a session a callback closed stops a datagram its link keeps at
  the next record, on a link as on the group, and the link keeps the rest; a datagram the link
  does not keep is read to its end, its records refused by `CoopEngine::live` as before. In
  the work form a link's answer is `FaceDispatch`'s, the same round room and admission the
  gates answered, so nothing changes there; the gates still answer `takes_input` between
  datagrams, and before the remainder of a datagram parked as a copy.
- The test: `unicast_transport::a_read_stops_where_the_sessions_sink_takes_no_further_record`
  (session-core): two KeepAlives in one datagram, a session that closes on the first; read
  through `ReadSink::new(true, ..)` it takes one and the datagram is to be kept; through
  `ReadSink::new(false, ..)` both, though the session's sink says it would keep; CONTROL an
  open session takes both.
- Expected: the client lower by the indirect `takes_input` at each place the link walk asks for
  another record (between messages of a datagram, and between records of a `Frame`), less one
  load of the closed word each, and by the link's pointer in the read's sink: -16 to -64 B (not
  measured). Where a build steps sessions over more than one link type, the record walk was an
  instance per link type (`LinkSink<L, F>`) and is one per session sink now; the twin lower by
  at least the client's range. Receive Ir: a kept datagram's record one indirect call less and
  one load more; a datagram not kept is asked nothing, as before.

**Seam 3 against the size fix (not written).** One record walk needs one sink type at the walk.
After step 2 the links' walk is `walk_records_in_place::<_, _, ReadSink<DirectSink<L, C>>>`, the
session's sink a type parameter whose `takes_another` and `record` are direct calls; the group's
walk, since `8985169f4d`, is over `&mut dyn EventSink` from `GroupStep::run` down
(`crates/wz-capi-coop/src/engine/group.rs` @ `events: &mut dyn EventSink,`), the concrete
`DirectSink` made only at `CoopEngine::step_group` (`DirectSink::group`). Folding the group's
Frame and Fragment arms into the links' walk then asks one of: (a) the group's chain generic over
the session's sink again, which is the shape that grew the twin 9,796 B at seam 1, unless the
part of that growth that was the chain's own (rather than `lent_in_place` inlined twice a walk,
which the fix also took out) is small, or only the Frame and Fragment arm is generic and the
JOIN, admission, Close and lease stay behind the table; (b) the links' walk over
`dyn EventSink`, an indirect call at each record of the client, which the rule that receive Ir
does not rise refuses. Which part of the 9,796 the chain was is a measure (an explain of
`8985169f4d` against `9f45da1161`, the bodies of the group's chain), not a reading, so seam 3
waits for it and for the ruling between (a) whole and (a) split.

**What main measured at `3e27c76ab4`** (step 2): the client 182,679 (+153 over step 1's 182,526), the
API twin 656,476 (+111 over `8985169f4d`). The cause, read in the link types: in the direct form no
link answers `takes_input` other than `true` (each leaf takes the default; `IpLink`, `EitherPump`
and the stacks dispatch by enum, not through a table), so in `LinkSink<L, D>`, one instance per link
type, the walk's `!may_stop || takes_another()` folded to `true` and its stop path was dead code.
The expected indirect call was not there. `DirectSink::takes_another` (the closed word) made the
stop path live in the client's walk. By the budget's rule step 2 is reverted (`5aabaedaac`).
The red under `group,app-transport,threads` (`a_member_joined_again_asks_for_keyexprs_behind_its_first_join`)
does not pass through step 2: its members open no link, only the group. What the test shows is a
race. Knowing each other's JOIN says nothing about the keyexpr ask after it, so the first
member's answer to the first join's ask could arrive after the cut and be read as the new
join's (one join counted). `051ca2fb94` waits for that answer before the cut.

**Main's decision on seam 3 (2026-11-29): (c).** Not (a), the group's chain generic over the sink
(seam 1's +9,796), and not (b), the links' walk over `dyn EventSink` (the receive Ir rule). A
build has one engine, so one session sink type: the record walk is one out-of-line body over that
type, called by a link's read and by the group's Frame and Fragment arms. JOIN, admission, Close
and lease stay behind the table. Main's evidence, the twin's explain of MC5c (`89cbad11ce`)
against its fix (`8985169f4d`): the fix took out `scope_lent` -4,583, `step` closure 2 -3,432,
`step_group` -2,328, `leave` -1,966, `ingest_join` -1,833 and `step_group_row` -710, and added
`take_record` +4,491 and `step` +2,171. The growth was the chain's generic bodies inlined into
each caller, so (c) keeps one instance (`#[inline(never)]` at the walk's entry) and the group's
arms do not inline it.

**Seam 3, the walk** (`ac5f3aead4`). `EventSink::walk_lent` is a provided method,
`#[inline(never)]`, whose body is `walk_lent_payload` over the sink's own type, handed a
`LentWalk` (the payload, the record buffer, the frame's reliability, SN and priority, whether it
may stop, and by build the extension flag, the member's column and the counter). A link's walk,
where the build lends every record, is `on_event.walk_lent(..)` with no column. `ReadSink` (step 2's
type, taken again) forwards `walk_lent` to the session's sink, so a link's read reaches the walk
of `DirectSink`. The group's Frame and Fragment arms call `walk_lent` on the `dyn EventSink` the
chain holds, and the table's entry is the same `DirectSink` instance. One indirect call per
payload, none per record. A record is made and handed on in one place (`report_lent_record`,
now handed the member's column), so the walk has one record site, not three.
`DirectSink::takes_another` (the closed word) is built only with `group`: there the one walk
stops either face at the next record after a close; a build of links alone (the client) asks
nothing, its walk has no stop path as before step 2, and its records after a close are refused by
`CoopEngine::live`. In the work form a link's sink (`FaceDispatch`) and the group's (`GroupSink`)
are still two types, so two instances there; neither C1cs case builds that form.

- Expected: the client back to step 1's 182,526 or below (the read's sink no longer holds the
  link, and the walk is the same body under another name). The twin lower than `8985169f4d`'s
  656,365 by the links' `walk_records_in_place` (330 in the explain) and their record closure, less
  the table entry. Not measured; the twin's link records now pay one compare on the member column
  (`None`) and one load of the closed word per record. Receive Ir: a group record one indirect
  call less (the sink's `record` and `takes_another` are direct in the walk); a link record one
  compare and one load more.

**What main measured at `657f71f7e1`** (seam 3): the client 182,574 (-96 against the base's
182,670); the API twin 656,576, +375 over MC4's 656,201 and +211 over `8985169f4d`'s 656,365, so
the one walk did not yet pay for itself in the twin. And `a_member_joined_again_asks_for_keyexprs_behind_its_first_join`
red again under `group,app-transport,threads` ("CONTROL: joined again", one join).

**The red, read to its cause.** The first member's own declaration, told to the group while it is
alone, carries the key the test looks for, so `051ca2fb94`'s wait for "the first answered" was met
before any answer and stated no order. The red's shape says which datagram the test then read: the
second's stack counts a join in its `open`, before any datagram of that join, so a key the first
sent after the cut while the stack counted one join answered no ask of a new join. It was the first
join's answer, or the first join's ask itself still leaving after the cut (its join is not ended
until its next step reads the link closed). A lost ask of the new join would have timed the wait
out instead. Nothing of this lane is on that path in the direct form the test builds (the work
form's sinks are `wz_round`'s; the group's walk hands the same records to the same notes), so the
test is fixed, not the engine: the datagrams are cleared once the first declared its key, as the
sibling test (`a_members_ask_for_keyexprs_is_answered_behind_a_join_of_the_member_asked`) clears
them, and the wait then reads an answer (`53a0a62a0c`).

**The twin, read to its cause.** In the twin's features (`alloc`, `rx-lent-control`, no
`routing-namespace`, not `test`) the old `walk_records_in_place` body is not compiled: its gate is
the complement of the one-walk form's. What seam 3 added is a second walk: `walk_lent` is a method
of `EventSink`'s table, so every type made a `dyn EventSink` has an entry for it, and the group's
chain takes its sink as an object at two places, the read's `DirectSink` and the closure
`GroupPump::leave` hands its stopped step (`|_event| {}`). The closure's entry is a whole
`walk_lent_payload` over the closure, which nothing calls: a stopped step returns before it reads.
`driver_loop::Unread` is a sink that lets every event go and passes a payload over unread
(`walk_lent` answers it read whole), and the leave hands it (`d97af4315d`). Expected: the client
unchanged (no group); the twin lower than `657f71f7e1`'s by that walk and its record closure, about
300 to 450 bytes, which may or may not take it below MC4's 656,201; main's explain should show one
`walk_lent_payload` instance, `DirectSink`'s. Not measured.

### 6.8 The fragment stage and the work form's sink: what one instance asks

Read at `c43e2423de` (main's `cbdfcef433` merged into this lane). Nothing of this section is written in
code: each of the two steps meets a cost the budget's rule refuses unless it is ruled or done in
the order below.

**(a) A group's fragments through the links' stage.** The two stages differ in data, not in kind:

| | a link's (`drive.rs` `fragment_in_place`) | a member's (`multicast_dispatch.rs` `ingest_multicast_fragment_in_place`) |
|---|---|---|
| gate | `admit_head_in_place` on the session's words | `ingest_fragment_by_src_qos` on the member's row |
| armed by | the session's facts (markers, caps, zid), `set_max_message_bytes` | the member's markers, its row's ring |
| chain key | the peer's zid (`P::KEYED`) | `multicast_chain_key(peer_idx)` |
| hand | `ingest_keeping`, `lend_rejoined` / `end_rejoined` | `ingest` (borrowed) |
| walk | `walk_records_in_place` (no column; a rejoined record counts nothing) | `walk_lent` with the member's column and its count |
| before the records | nothing | `MulticastSource(member)` |
| a chain that does not decode | reported (`ParseError`) | dropped |

Each row is a column the arm fills before one stage body (the hand can be `ingest_keeping` for both:
the sinks a group reaches take the default `lend_rejoined` / `end_rejoined`, so a kept chain is let go
as the walk ends; the decode error the body returns, and only the link's arm reports it). What decides
whether one body is one instance is the delivery closure: the Router's `ingest_delivering`, `judge`,
`drive_open_chain` and `finish` are generic over it, and it holds the sink. A link's sink is a type
parameter from the read (`ReadSink<DirectSink>` in the twin); a member's is `&mut dyn EventSink`
since `8985169f4d`. A stage generic over the sink keeps two instances and only moves today's two
bodies: no shrink. Two ways to one instance:

- (i) The link's cold fragment arm hands its sink as an object where the build has a member's stage:
  `ReadSink::new(false, on_event)` is `Sized` over a `?Sized` sink and forwards every method,
  `walk_lent` included, so `&mut read as &mut dyn EventSink` needs no bound changed up the public
  `dispatch_datagram_reassembling` and `RxReassembly::dispatch_in_place`. The stage is then one
  instance over `dyn EventSink` for both faces, with `cfg_attr` out of line there and inlined in a
  build of links alone, whose code stays as it is (the client: 0). Receive Ir: a link's fragment pays
  the indirect calls of the stage (its events, the rejoined lend and end, `walk_lent`): about two a
  fragment and four a completed chain; a member's none more; a `Frame` none.
- (ii) The stage as a provided `EventSink` method, as `walk_lent` is, with the Router behind a table:
  one instance in every build, but the client pays the Router's table and an indirect delivery with
  nothing taken out. Refused by the rule.

(i) has one precondition. The one-walk form (`walk_records_in_place` over `walk_lent`) is off
without `rx-lent-control` and where `alloc` meets `test` or `routing-namespace`, while a member's
stage is on in a test build with `alloc` and in a build with no allocator whatever it lends; there a
link's rejoined chain is walked by the old walk, which needs the link's actions a member has none
of. So the first step makes the one walk the walk of every build a member's stage is on in (the
namespace build with an allocator keeps its owned walk, and its member stage is off already), and
the second folds the stage. Expected for the fold: the client 0; the twin lower by the member's stage body and its
own `judge` / `drive_open_chain` / `finish` instance, less one table of the read's sink (about
-1,000 to -2,500, to be priced by an explain: `ReassemblyDispatcher::judge::<{closure}>` instances).

**(b) One sink type for the work form.** `FaceDispatch<C, D>` (a link's task; its cell is reserved at
`FaceDispatch<C, dyn BoxedLinkDriver>`'s size by `link_task_bytes`) and `GroupSink<F, K, C>` (the
closure of `group::dispatch`, `answer_asks` and `note_members`; the stage, the round and the room)
become one type as `DirectSink` did: a face column, `Link { actions, admission }` or
`Group { shared, replies }` (the stage inside the replies), the registry, face, plane, generation,
lane and room shared. What it costs and changes:

- With `group` the column is an enum of two two-word variants, with no niche for its tag: every link's
  task cell grows by a word in the work form (a build without `group` keeps one variant, no tag).
  The alternative, the group's column found through its face row, needs the engine's group table
  reachable from the registry's lend, which it is not today.
- A group's records take the link's Push and reply paths (`dispatch_push`, `dispatch_reply`, the
  drains once a frame at `end_records`), which the direct form's group already takes
  (`DirectSink::hand`): a behaviour change in the work form's group.
- `takes_another`: the link's round and admission; the group's stage (`sending`) and the round's
  lends. `group::dispatch` (both forms) and `GroupSink` go; `GroupFace::join` takes the registry's
  lend and the plane in place of a closure.
- Size: one `walk_lent_payload` instance and one table less in a work-form build that joins groups.
  Neither C1cs case builds the work form (`wz_round`): both 0. Needs main's word on the cell's word.

**(c) The second session's rest.** Section 3.1 of `twin-budget.md` prices bodies of a build before
MC4b; the fold goes largest first by an explain of this lane's tree. Asked of main: the explain of
`c43e2423de` for `pico-api-coop-nostd`, the group's bodies by whole-body bytes (`Core::join_group`,
`GroupRun::step` and its closures, `poll_groups`, `step_group_row`, `GroupPlace::build`, the
`multicast_dispatch` owner, `multicast_rx`, `multicast_tx`, `multicast_reply_sink`, the group's
`drain_declare_replies`), with the `judge` instances (a).

## 7. Landed in this lane, not built or measured by it

| step | commit | what it did | tests that hold it | twin | receive Ir |
|---|---|---|---|---:|---|
| MC1 | `e815cca593` | `MulticastDispatcher::depart`, out of line: what the member declared held for its retraction (`retire_member`), its address out of the index, the slot's eviction, the count of members; `drop_by_src_evicting` (a Close, a JOIN whose terms changed) and `sweep_with` (a lease that ran out) call it and tell the departure it answers; `PeerSlot::evict` answers the departure its machine owes where it called an observer, so one body serves every caller | `multicast_dispatch::tests::every_way_a_member_leaves_frees_its_row_and_counts_it_out` (new: a Close, a dropped address and a lapsed lease, each told once under its reason and in that order; red if a departure leaves the row taken, so the next member is not given it, leaves the count up, which `active_peers`' check of the count against the rows refuses, or tells no departure); `sweep_with_reports_evicted_slot_indices`, `drop_by_src_evicting_reports_the_dropped_slot_index`, `close_by_src_with_reports_only_an_attributable_departure` unchanged (the departure read before the zid is cleared; an address that holds no member tells none) | -400 to -800 | none: a departure is never a sample, and the client cases compile no group |
| MC2 | `e0bad40674` | `wz-capi-coop`'s `group` names `wz-session-mcu/client-subscriber`, which turns on nothing in that crate but the stage's lent `enqueue_declaration_reply` and the core's `declare-subscriber` the engine already declares; a group build without `liveliness` takes the stage's writer, not the trait's owned default | no branch is new: the stage's `a_declaration_reply_leaves_as_its_owned_declare_would` (the lent reply is the owned one's bytes) and the engine's `tests::group` declaration replies; the per-feature step's library (`nm -C`) holds no `ItemBody`, no `write_source` over `DeclareIn<Heap>`, `MsgPutIn<Heap>` or `PushIn<Heap>`, and no `GroupTxStage as MulticastReplyEnqueue>::enqueue_declaration_reply` of the trait's default | 0 (step row -8,000 to -9,000) | none |
| MC2b | `06c66dda8f` | `MulticastReplyEnqueue` states `enqueue` (an owned item) and `enqueue_reply(MulticastReply)` (a reply lent for the call), both with no default; `MulticastReply`, in the core with its kinds under the core's features, answers its owned item (`to_item`) and its message lent where it lies (`encoded`), each inlined where the sink names the kind; the group's stage writes every kind by `encoded` in one body, the MCU queue (both forms) and the tokio backing queue `to_item`; `MulticastTxReply::encoded` and `multicast_tx_reply_parts` take over the stage's own bodies (`MulticastTxReply::meta`, `with_body` and `MulticastTxMeta::of_reply` go); MC2's line in the engine's `group` goes with the need for it | `multicast_reply_sink::tests::a_reply_written_where_it_lies_is_its_owned_items_message` (new: each kind's lent message, a final, a subscriber, a token and a query's final, is its owned item's, framed alike and the same bytes; red if an arm of `encoded` hands another writer or framing than `to_item`'s item reads); `an_answer_reaches_an_owned_backing_as_its_builders_reply` (now through `to_item`: red if it builds another reply than the builder of its kind, queues a refused one, or makes another item of a final), `the_group_sink_hands_each_answer_to_its_backing_as_its_parts` (a lent backing sees `Declaration` and `ResponseFinal`, never an owned item), `a_token_reply_reaches_an_owned_backing_as_the_owned_reply`; the stage's `a_declaration_reply_leaves_as_its_owned_declare_would` through `enqueue_reply` | 0 (step row 0 against MC2) | none |
| MC5a | `23be53e31f` | a member's gates are `RxConduitWords<W>` (the link's gates, its ring a word of them), `W` the dispatcher's third parameter, a cell by default; a JOIN seeds them by `seed_join` (the DEFAULT conduit from the JOIN's pair, every other conduit at the ring's origin, the ring the JOIN's) or `seed_join_per_priority` (each conduit its own pair); a frame and a fragment are judged by `admit_judged`, a stale one out of order as before; the slot's `sn_mask` goes (the ring is the gates'), and a departure clears the gates; `MulticastRxConduits` goes; every walk over the dispatcher and `perform_link_duties` take the word; the engine's group names its links' word (`GroupDispatcher`) | `sn::tests::member_gates_judge_each_priority_on_its_own_origin` (qos; red if a per-priority seed seeds every conduit from one origin), `a_plain_join_seeds_the_default_conduits_two_channels` (red if both channels hold one number or the ring stays the built one), `a_member_judges_on_the_ring_its_join_states` (red if the seed keeps the ring: the 7-bit seam), `a_plain_join_puts_every_other_conduit_back_at_the_origin` (qos; red if a plain JOIN leaves another conduit as an earlier JOIN seeded it); `multicast_dispatch::tests::a_dispatcher_over_an_atomic_word_judges_its_members_as_over_a_cell` (a dispatcher over `AtomicU64`: red if a member's gate is judged on another ring than its JOIN's or a re-JOIN leaves the baseline); the dispatcher's frame and fragment gate tests unchanged | -100 to +150 (one judge body for a link and a member where the compiler keeps it out of line; inlined, the judge's gap count is about 40 B a site) | none: the client cases compile no group, and their gates' bodies are unchanged |
| MC5d | `721441d549` | one sink type for every face's records: `DirectSink<'a, L, C>` holds the face's records lent (`RecordsLent`) and answers them through `FaceAnswer`, the link's actions in a build without `group` and `FaceSink` of a link's actions or a group's replies with it; `RecordActions` is implemented for the lent answers (`&LinkActions`, `&GroupReplies`, `FaceSink`), its drop of a link's Interest a method; a group's sink carries its notes (`GroupNotes`) and, with `threads`, the lock its step is made under, let go of around each event and each frame's end; `GroupHand`, `GroupEvents`, `GroupHandOff` and `GroupPump::step`/`records` go for `GroupPump::lend` and `GroupStep::run` | `response_sink::tests::a_faces_sink_is_the_sink_of_its_kind` (new: red if an arm of `FaceSink` calls the other kind's sink); `tests::group::in_place::a_members_frame_drains_its_pushes_at_its_end` (new, `query`: red if a group's sink is told no frame's end, so a step's Pushes are drained once after it); `tests::a_build_without_the_answer_answers_no_interest_on_a_link` (the link arm's `drops_interests` in a group build); the `tests::group` suite through the one sink (notes, lock, replies) | -1,500 to -3,500 (the group's instances of the dispatch, the queries' face, the copied walk and the registry's settle and flush go; a match at each answer call comes) | none per record: the client cases' answer is the link's actions as before; a step lends its records once. 13 lines of `wz-capi-pico/link/run-text.ld` name the old `DirectSink`/`FaceRecords` symbols and match nothing now (layout, not Ir; `scripts/pico-compare.sh run-text` writes them again) |
| MC4a | `a2e6ead492` | the closed set over one added kind: `IpLink<U, S, T, N, W, X = NoLink>` with `Added(X)` (tag 3; its send checks nothing of the variant's own), `LinkSet<N>` with `Added` and a generic `Pump<E>`, `ClosedSet<X = NoLink>`, `OpenSet` adding `NoLink`, `NoLink` an empty enum; `session_drive::HoldsLink<X, N>` (`IpLink` writes `X` as its added variant in a heap cell and hands the whole link and the field's handle; `dyn BoxedLinkDriver` holds any driver in its own cell); `IpLinks::closed::<X>()`; `wz-capi-pico` names its closed links' type (`ReadSocketLinks`) | `ip_stack::tests::a_closed_set_holds_the_link_it_adds_as_the_stacks_one_type` (new: red if the held link is written under another tag, its typed handle is not the variant's field in the same cell, a send through the stack's type does not reach the added link's slots, or the link drops while a handle remains; CONTROL the driver's table, the link's own cell); `closed_links_are_read_as_the_stacks_one_type` and `a_closed_link_in_a_lent_cell_gives_it_back_whole` over `ClosedSet<NoLink>` unchanged | 0 (no build fills the kind yet; `NoLink`'s arm is dropped from every match) | none |
| MC5a fix | `f5266ebca1` | the engine's `GroupDispatcher` over the dispatcher's default word, a cell: a member's gates stay `RxConduitWords`, judged under the dispatcher's `&mut` with no compare-and-swap (6.4) | the dispatcher's gate tests over a cell (`multicast_dispatch::tests`, `sn::tests`) and `tests::group`; `a_dispatcher_over_an_atomic_word_judges_its_members_as_over_a_cell` still holds the atomic word for a host that names it | lower than MC5a's +1,521 by the compare-and-swap at each inlined judge of a member (not measured) | none: a member's datagram only |
| clippy fix | `a2e945e486` | `GroupPump::lend` hands `GroupLent { step, notes, records }`, the type `type_complexity` asked named | no branch is new: `tests::group` through `CoopEngine::step_group` | 0 | none |
| MC4b | `14baa65ede` | `GroupDriver` a link of a set (`SessionDatagramLink`: it holds no input and its service does nothing, the group's pump reading its transport); `GroupTxStage::joined` over any runtime (`R: SessionRuntime`), handed `hold`, which places the driver and hands back the runtime's sink and the typed handle on one cell; the engine's join hands it the driver's table's (`<dyn BoxedLinkDriver as HoldsLink>::hold`) until MC4c | `group_drive::driver::tests::as_a_link_the_driver_hands_no_input` (new: red if the driver hands or holds input, or its service writes to the socket); the stage's tests and the engine's `idle_stage` through `joined(.., HoldsLink::hold)` over the driver's table, holding what they held | 0 | none |
| MC4c | `e008450b8c` | `CoopLinks::hold_group` (`group`): a stack holds a group's driver through its sink type, the blanket implementation asking `SinkOf<L>: HoldsLink<FaceDriver, LinkCount>`; `ComposedLinks::Closed` closes the set over `FaceDriver` where the engine joins groups; the group's types over the links' sink `K` (`GroupStage<K, C> = GroupTxStage<LinkRuntime<C, K>, ..>`), the join handed `L::hold_group`; `DriverPace` holds the session's pace alone, whose `wait_room` is the stack's waits (`ClockPace<C, W>`, `SessionPace<C, W>`) | `place_tests::a_drivers_wait_for_room_is_the_stacks_through_the_sessions_pace` (new: red if the pace waits on another handle, for another time, answers other than its stack, or the driver waits past the pace; CONTROL a socket that names no room, waited for with no wait asked); `tests::group` through the open sets' table; the twin's composition compiles only where its closed links hold the driver (`CoopLinks`) | -2,900 to -4,000 (the group's `TxRoute` instance over the driver object goes, 2,921 in 6.1, and the driver's table), less +300 to +600 for the added variant's arm in each of the closed link's entries | the client cases none (`NoLink`'s arm is dropped); the twin's link read matches four tags where three were |
| MC2b fix | `a65231062f` | `MulticastReply::encoded` names each writer by its full path: the transmit module's alias had no reader where no reply kind is built (`transport-multicast,codec-push` builds of `wz-session-mcu`) | no branch is new: `multicast_reply_sink::tests` | 0 | none |
| MC5b' | `de565b9f9e` | the group's members' chains in the Router of the group's face (6.5): `GroupPlace` keeps no Router, `GroupPlace::step`, `GroupStep::run`, `GroupPump::leave` and `CoopEngine::step_group` are lent the face slot's `router`; `RouterPeers = ManyPeers` where the build joins groups (no `wz_round`), `OnePeer` otherwise, held by a const assert each way; a session's first step and its end call `ReassemblyDispatcher::abort_every` (new), and each step bounds a message by the group's `max_message_size`; `GroupSessionSeed` loses `policy`, and `GroupJoining`'s and `GroupParts`' `policy` are `wz_round`'s alone | `reassembly_dispatch::one_peer_tests::a_router_ends_every_peers_chain_at_once` (new: red if `abort_every` passes over a chain of some peer or keeps its staging; CONTROL `abort_peer` of one peer); `place_tests::a_sessions_first_step_and_its_end_end_every_chain_in_the_faces_router` (new: red if a first step keeps a former session's chain or an end keeps the session's own; CONTROL a step of a session that runs on); `place_tests::each_session_steps_the_faces_router_under_the_groups_bound` (was the place's own Router's: red if a step leaves another session's bound); `face_routers::each_faces_router_keys_its_chains_by_peer_where_a_face_may_be_a_groups` (new, `group`: red if a face's Router keys by channel alone where a face may be a group's) beside `each_faces_router_keys_its_chains_by_channel_and_ends_them_alone` (now without `group`) | -2,000 to -4,000: the `CoopReassembly` instance (ingest, sweep, aborts over four heap-staged slots) and its staging go, the group reaching the faces' Router type; less a few hundred for the faces' Routers keyed by peer (the zid copied at each fragment, the key compared) | the client cases none (`OnePeer` kept where no group is joined); the twin's link fragments copy the peer's zid into the chain key |
| MC5c seam 1 | `9f45da1161` | the member scope a column of the record walk: `walk_lent_payload` generic over the sink and handed `member` (the member's `MemberDeclarations` where the dispatcher keeps its members apart, else `None`); `scope_lent_record` scopes a Declare and tags every record, `report_lent_record` hands it as it is, both over `lent_in_place`, the one place a lent record is made; `MemberRecords` goes; `dispatch_multicast_inbound_kept` and `walk_kept` generic over the sink; the engine's `GroupStep::run`, `GroupPlace::step` and `GroupRun::step` hand the read's sink through with no table | `multicast_member_scope::tests::a_walk_handed_a_members_column_scopes_its_declare_under_the_members_tag` (new: red if the walk hands a member's record past its column or scopes with none); `tests::group::two_members_declarations_of_one_id_read_in_place_stay_apart` and `a_kept_group_datagram_is_read_on_from_where_the_host_stopped` through the generic walk | -300 to +600 | a group's record one indirect call less; a link's none |
| MC5c dead-code | `a9ce850af7` | the record walk (`walk_lent_payload`), its member column (`scope_lent_record`, `member_scope`, `hand_member_retractions`, `sent_by`, `past_sender_bound`) and what only it reads of `MemberDeclarations` and `Retraction` (`scope_lent`, `tag`, `PastBound`, `declare`/`undeclare`, `lent`, `sender`) built only where the group's receive (`multicast_rx`: `codec-frame`, `codec-join`, `codec-close`, `storage-profile`) is, which holds every caller; `ingest_multicast_fragment_in_place` gated as its one caller | the member-scope tests and `a_members_keyexpr_binds_under_its_tag_and_one_past_its_bound_is_counted` under the same features | 0 | none |
| MC5c seam 2a | `be26c23970` | the round's room a word its owner writes: the state word tells a filling table with the room of one more gated record (`FILLING`) from one without (`FULL`), judged by the room the gates were told (`Round::gate_reads`) as each record is written or refused; `seal` takes either; `RoomWords` (state and owed) and `ReadWords` (room, admission) are what a read asks before each record | `round::tests::the_gates_words_answer_what_the_round_answers` (red if a write leaves the state filling whatever the room, or a full round is left unsealed), `the_gates_words_read_the_room_the_gates_were_told` (red if the words ignore the told room or it is not judged again) | 0 to +200 (a judge of the room at each write) | none per record yet (nothing reads the words) |
| MC5c seam 2b | `a8dc3aa127` | `SessionDatagramLink::read_words` (forwarded by every wrapper that forwards `takes_input`); `LinkSink` holds the words and whether the link keeps the datagram, taken once for the datagram, and no link: `takes_another` reads the round's state and owed words, and the admitted word, asking the session's establishment (`Established`, the gate) only while the link is not admitted; `RoundGate` lends its round's words and tells the round its room at `new`, `AdmissionGate` its admitted word | `tests::round::a_gate_lends_the_read_its_rounds_words` (red if the gate lends its link's words alone); `admission_gate::tests::a_link_gives_the_session_nothing_between_its_handshake_and_its_admission` (now reads the words before the handshake, between it and the admission, and after; red if the gate's words leave out its admission) | -100 to -400 (the chain of forwarded `takes_input` calls through the link's table at each record goes) | a link's record: the indirect `takes_input` chain (three forwards) replaced by two atomic loads and a cell read |
| MC5c clippy fix | `89cbad11ce` | a fragment's ingest hands its member's column into the callback that runs once (`ReassemblyDispatcher::ingest` takes an `FnOnce`), not a reborrow of it; the bound's trait needs no import | no branch is new: the member-scope tests | 0 | none |
| MC5c seam 2b reverted | `a2dde42880` | reverts `a8dc3aa127`: the client grew 204 B (6.7); a link's gates are asked again (`takes_input`, `keeps_input`) | the tests of `a8dc3aa127` go with it; the gates' tests before it hold | -204 (the client back to its base) | as before `a8dc3aa127` |
| MC5c seam 2a reverted | `a1d0130ac4` | reverts `be26c23970`: its words have no reader, and the work form would judge the room at each write for none | the tests of `be26c23970` go with it | 0 | none |
| 6.7 step 1, links | `c4f6362b2c` | `FaceDispatch` (`wz_round`) holds the room of one record and, with `listen`, a handle on the gate's `Admission` (the one cell, granted through the gate, read by gate and sink); `takes_another` = `round::takes_a_record` and admitted; nothing asks it until step 2 | `admission_gate::tests::a_reader_of_a_gates_admission_reads_the_grant_made_through_the_gate` (red if the reader reads another cell than the gate's, or a grant leaves it unwritten); `tests::round::a_links_sink_takes_another_record_while_the_round_has_a_records_room` (red if the sink's answer is not the round's room); the owed assert in `the_gate_reads_no_link_while_retractions_are_owed` | 0 (work form only) | none |
| 6.7 step 1, group | `df1cad4880` | `MulticastPump::step`/`step_reading` take `F: EventSink`, asked `takes_another` before each datagram; `GatedEvents`, `GroupInputGate`, `attach`/`with_input_gate` and the holding's `input_gate` go; the engine's `GroupSink` answers `!stage.sending()` and `round::takes_a_group_read` (now a `bool`: no datagram lent and the room of a record) | `group_drive::a_burst_ends_where_the_sessions_sink_has_no_room` (rewritten: red if the pump reads a datagram past the sink's no); `tests::round::a_groups_sink_takes_no_further_read_while_a_record_lies_in_its_datagram` | 0 (work form only) | none |
| MC5c size fix | `8985169f4d` | the group's receive chain (`dispatch_multicast_inbound_kept`, `walk_kept`, `GroupRun::step`, `GroupPlace::step`, `GroupStep::run`) over `&mut dyn EventSink` again, one instance; `walk_lent_payload` makes the record once and hands it to `scope_lent_record` or the sink | no branch is new: the member-scope tests and `tests::group` | 656,365 at this commit (main's measure; MC5c had grown it 9,796) | none |
| 6.7 step 2 | `5606e59a2e` | `driver_loop::ReadSink` (`rx-in-place`): whether the receive keeps the datagram, read once, and the session's sink, which alone answers `takes_another`; the links' read hands it to its walk and runtime-coop's `LinkSink` goes; the group's direct walk asks its sink already and is not wrapped | `unicast_transport::a_read_stops_where_the_sessions_sink_takes_no_further_record` (new: red if `ReadSink::takes_another` answers other than the session's sink, the closed session's datagram then read to its end, or if `ReadSink::holds_datagram` answers the sink's, the datagram the receive does not keep then stopped part-way; CONTROL an open session takes both) | -16 to -64 or more (one record walk per session sink where there was one per link type) | a kept datagram's record: one indirect call less, one load more |
| 6.7 step 2 reverted | `5aabaedaac` | reverts `5606e59a2e`: in the direct form a link's `takes_input` is `true`, folded in each `LinkSink<L, D>`, so the session's closed word made a dead stop path live (client +153, twin +111) | the tests of `5606e59a2e` go with it | back to `8985169f4d`'s | as before step 2 |
| group test race | `051ca2fb94` | `a_member_joined_again_asks_for_keyexprs_behind_its_first_join` cuts the second member only once the first answered its first join's ask | the test itself: red if the cut comes before that answer, or if the new join's ask goes unanswered | 0 | none |
| seam 3 walk | `ac5f3aead4` | `EventSink::walk_lent` (out of line, over the sink's type) is the one walk of a lent payload; a link's walk (every record lent) and the group's Frame and Fragment arms call it, the group through its table; `ReadSink` again, forwarding the walk to the session's sink; `report_lent_record` takes the member's column; `DirectSink::takes_another` only with `group` | `multicast_member_scope::tests::a_reads_sink_walks_a_payload_through_the_sessions_sink_and_stops_where_it_says` (new: red if the walk stops other than on the session's sink's answer, `walk_lent_payload` @ `Ok(!may_stop \|\| on_event.takes_another())`, or `ReadSink::takes_another`); `a_walk_handed_a_members_column_scopes_its_declare_under_the_members_tag` through `walk_lent`; step 2's `a_read_stops_where_the_sessions_sink_takes_no_further_record` again | below 656,365 (expected) | a group record one indirect call less; a link record one compare and one load more |
| test wait fixed | `53a0a62a0c` | `a_member_joined_again_asks_for_keyexprs_behind_its_first_join` clears the datagrams once the first declared its key, so its wait before the cut reads the first join's answer and not the first's own declaration | the test itself: red if the cut comes before the first join's answer (the wait's `carries` met only by an answer), or if the new join's ask goes unanswered | 0 | none |
| stopped step sink | `d97af4315d` | `driver_loop::Unread`: events let go of, `walk_lent` answers the payload read whole with nothing lent; `GroupPump::leave` hands it to the stopped step in place of a closure, whose table entry was a second `walk_lent_payload` | `multicast_member_scope::tests::a_step_that_reads_nothing_lends_no_record_of_a_payload` (new: red if `Unread::walk_lent` walks the payload, `Ok((walk.payload.len(), false))` replaced by the provided walk, which counts two records; CONTROL a closure sink counts both) | -300 to -450 in the twin (one walk instance); client 0 | none: a stopped step reads nothing |
| precondition | `e9c65c2ebc` | both record walks of `drive.rs` take columns, not `SessionLinkActions`: the old walk an extensions column, the owned-outcome hook (`OWNED`) and the count (`stats` and `alloc`), the one-walk the count; a Frame's sites pass the count, a rejoined chain's the namespace strip; `RecordSource` goes. No member column in the old walk: a build with a member stage lends every record (`rx-lent-control`), so a member never reaches it | the walks' existing tests unchanged (`drive::tests`, `session_actions::bundle_tests`): red if a column is dropped on the way (an owned outcome unhooked, a record uncounted) | 0 (neither case compiles the old walk or `transport-stats`) | none |
| one fragment stage | `1a2d074644` | `driver_loop::rejoin_fragment` with `ChainFace` (source, decode-error report, member, count, owned): one `ingest_keeping`, one walk, one drop report for a link's chain and a member's; out of line where a link and a member both stage, inlined elsewhere; a link's arm hands `ReadSink` as an object there. A member's chain is handed `Kept` when the arena can | `multicast_member_scope::tests::one_stage_rejoins_a_members_chain_and_a_links_by_the_face_it_is_handed` (new: red if the stage names no source ahead of a member's records, `if let Some(sender) = source` in `rejoin_fragment`, or reports a decode error whatever the face, `filter(\|_\| reports_decode_error)`) | client 0; twin lower by the member stage copy in `GroupRun::step` `{closure#2}` less a `ReadSink` vtable (not priced) | none on a link's Frame; a member's chain one call where it was inlined |

## 8. Verification (main's)

- `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib --features session-multicast multicast_dispatch::tests`
  (the new test with the three it stands beside), and the same with
  `--features session-multicast,alloc,codec-declare`, where `depart` holds the member's declarations
  (`retire_member`), and with `--features session-multicast,alloc,codec-declare,reassembly,codec-frame,codec-close,storage-profile,codec-join`
  for the walk's three callers (`multicast_rx`).
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --features session-multicast --all-targets -- -D warnings`,
  and with `session-multicast,alloc,codec-declare`.
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,app-transport,threads tests::group`:
  a member's Close, its lease and a changed JOIN through the engine.
- MC2: `cargo build --manifest-path crates/Cargo.toml -p wz-capi-coop --features group` and the same
  with `group,query,queryable,liveliness` (the feature graph resolves; nothing else of
  `wz-session-mcu` is gated by the plane), `cargo test --manifest-path crates/Cargo.toml -p wz-session-mcu --lib --features transport-multicast,codec-push,client-subscriber group_drive::stage`,
  and `size_ledger_gate.py --per-feature pico-api-coop-nostd`: the step `multicast-transport`
  lower by MC2's range, the step `liveliness` higher in codec by about what that step took out.
- MC2b: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib --features session-multicast,alloc,codec-push,codec-declare,declare-subscriber,liveliness-token,codec-response,codec-response-final multicast_reply_sink::tests`
  (the new test and the three it stands beside), and the same with `--no-default-features --features session-multicast,alloc,codec-frame,declare-subscriber`
  (the declarations' kind alone, `encoded` not compiled); `cargo test --manifest-path crates/Cargo.toml -p wz-session-mcu --lib --features transport-multicast,alloc,codec-push,liveliness-token group_drive::stage`;
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --no-default-features --features session-multicast,alloc,codec-frame --all-targets -- -D warnings`
  (the enum with no kind that borrows, `Unbuilt`, where the nondefault-features gate reaches it), and with
  `--features session-multicast,alloc,codec-push,declare-subscriber`;
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-mcu --features transport-multicast,alloc,codec-push --all-targets -- -D warnings`;
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-runtime-tokio --all-targets -- -D warnings`;
  `cargo build --manifest-path crates/Cargo.toml -p wz-capi-coop --features group`. The per-feature step
  `multicast-transport` as MC2 left it, and the twin within a few hundred bytes of MC1's.
- Layer C1cs: `pico-api-coop-nostd` lower by MC1's range, one `depart` body
  (`nm -C -S`) and no `PeerSlot::evict` instance of its own beside it; `pico-client-coop-nostd`
  unchanged to the byte.
- MC5a: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib --features session-multicast sn::tests`
  and the same with `--features session-multicast,transport-qos` (the two qos tests);
  `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib --features session-multicast multicast_dispatch::tests`
  and with `--features session-multicast,transport-qos`;
  `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib --features session-multicast,alloc,codec-declare,reassembly,codec-frame,codec-close,storage-profile,codec-join multicast_rx::tests`;
  `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --test it --no-default-features --features session-multicast,storage-profile,codec-join,codec-frame,codec-close,reassembly,transport-fragmentation multicast_in_place_reassembly`
  (the file's gate asks for no `alloc`);
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --features session-multicast --all-targets -- -D warnings`,
  with `session-multicast,transport-qos`, and `--no-default-features --features session-multicast,alloc,codec-frame`;
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-mcu --features transport-multicast,alloc,codec-push --all-targets -- -D warnings`;
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --features group --all-targets -- -D warnings`,
  and the same build with `WZ_COOP_VALUE_LOCKS` set, where the group's word is `AtomicU64`;
  `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,app-transport,threads tests::group`;
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-runtime-tokio --all-targets -- -D warnings` and
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-lwip --all-targets -- -D warnings`
  (their dispatchers keep the default word). Layer C1cs: `pico-client-coop-nostd` unchanged to
  the byte; the twin within MC5a's range.
- MC5d: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib response_sink::tests`;
  `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,app-transport,threads,query tests::group`
  (the new `in_place` test) and the same without `query`;
  `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,app-transport,threads a_build_without_the_answer_answers_no_interest_on_a_link`;
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --all-targets -- -D warnings`;
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --all-targets -- -D warnings` (no group: the answer the link's
  actions), with `--features group`, with `--features group,query,queryable,liveliness`, and
  `--no-default-features --features std,group` (a group without `threads`: no lock in the sink).
  Layer C1cs: `pico-client-coop-nostd` unchanged in its code (its layout may move by the stale run-text lines);
  the twin within MC5d's range.
- MC4a: `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-coop --lib --features alloc,session-unicast ip_stack::tests`
  (the new test and the two closed-set tests beside it), and the same with
  `--features alloc,session-unicast,udp-listen` (a datagram link over a link socket);
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-runtime-coop --features alloc,session-unicast --all-targets -- -D warnings`,
  and with `alloc,session-unicast,udp-listen` and `alloc,session-unicast,session-unicast-accept` (the added
  variant's arms of the accepting entries); `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --all-targets -- -D warnings`
  and with `--features group`; `cargo build --manifest-path crates/Cargo.toml -p wz-capi-pico` and with
  `--features multicast-transport` (the closed links' type named). Layer C1cs: both cases unchanged in
  code; the mangled names of the closed set's functions carry `ClosedSet<NoLink>` now, so
  `wz-capi-pico/link/run-text.ld` wants `scripts/pico-compare.sh run-text` (layout, not Ir).
- MC5a fix: `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,app-transport,threads tests::group`;
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --features group --all-targets -- -D warnings`.
  Layer C1cs: the twin below MC5d's 658,942 by the members' compare-and-swap; the client unchanged.
- clippy fix: `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,query,queryable,liveliness --all-targets -- -D warnings`
  and `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --no-default-features --features std,group --all-targets -- -D warnings`.
- MC4b: `cargo test --manifest-path crates/Cargo.toml -p wz-session-mcu --lib --features transport-multicast,codec-push group_drive::driver`
  and `group_drive::stage`, each again with `transport-multicast,codec-push,multicast-send-hold`;
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-mcu --features transport-multicast,alloc,codec-push --all-targets -- -D warnings`;
  `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,app-transport,threads tests::group`.
- MC4c: `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,app-transport,threads place_tests`
  (the new test) and `tests::group`; `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --features group --all-targets -- -D warnings`,
  with `group,query,queryable,liveliness`, with `--no-default-features --features std,group`, and
  `WZ_COOP_VALUE_LOCKS=off cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,threads --all-targets -- -D warnings`
  (the round's `SessionPace`); `cargo build --manifest-path crates/Cargo.toml -p wz-capi-pico --features multicast-transport`
  (the closed set over the group's driver). Layer C1cs: the twin lower by MC4c's range, one
  `TxRoute` instance (`nm -C`: none over `dyn BoxedLinkDriver`), `size_of::<IpLink<..>>` of the
  twin unchanged (the group's driver is no larger than the datagram link's variant); the client
  unchanged in code.
- MC2b fix: `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-mcu --features transport-multicast,codec-push --all-targets -- -D warnings`
  and with `transport-multicast,codec-push,multicast-send-hold`.
- MC5b': `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib --features reassembly one_peer_tests`
  (the new test); `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,app-transport,threads place_tests`
  (the two place tests) and `tests::group`; `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features listen face_routers`
  (the channel-keyed test) and `--features listen,group face_routers` (the peer-keyed one);
  `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --all-targets -- -D warnings`, with `--features group`,
  `--features listen`, `--features listen,group`, `--features group,query,queryable,liveliness` and
  `--no-default-features --features std,group`; `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --features reassembly --all-targets -- -D warnings`;
  `WZ_COOP_VALUE_LOCKS=off cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,threads --all-targets -- -D warnings`
  (the round's join keeps its `policy`); `cargo build --manifest-path crates/Cargo.toml -p wz-capi-pico --features multicast-transport`.
  Layer C1cs: the twin lower by MC5b''s range, no Router instance over four slots of 4,096 bytes
  in its library (`nm -C`); the client unchanged in code.
- MC5c seam 1: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib --features session-multicast,alloc,codec-declare,codec-frame,rx-lent-control,rx-control,session-unicast,storage-profile multicast_member_scope::tests`
  (the new test runs only where its gate holds: count `ran=`), `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,app-transport,threads tests::group`,
  `cargo test --manifest-path crates/Cargo.toml -p wz-session-mcu --lib --features transport-multicast,reassembly group_drive`;
  clippy of `wz-session-core` with `--features reassembly` and with `session-multicast,alloc,codec-declare`, of `wz-capi-coop` with `--features group`.
  Layer C1cs: the twin within seam 1's range, no `MemberRecords` symbol in its library (`nm -C`).
- MC5c dead-code and seam 2: `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --no-default-features --features session-multicast,alloc,codec-declare,session-unicast,rx-lent-control,codec-frame -- -D warnings`
  (the arm without the group's receive) and with `codec-join,codec-close,storage-profile` added;
  `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib --features alloc round::tests::the_gates_words` (two tests);
  `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features std tests::round` and
  `... --features std,listen admission_gate::tests`; `cargo clippy --manifest-path crates/Cargo.toml -p wz-runtime-coop --all-targets -- -D warnings`
  with and without `rx-in-place`.
- MC5c clippy fix and the reverts: `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-coop --features group --all-targets -- -D warnings`,
  `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,app-transport` and the API twin's size build
  (the two warnings of `multicast_dispatch.rs` gone); `round::tests::the_gates_words` and `tests::round::a_gate_lends_the_read_its_rounds_words`
  no longer exist; `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features std tests::round` and
  `... --features std,listen admission_gate::tests` as before `a8dc3aa127`; clippy of `wz-runtime-coop` with and without
  `rx-in-place`, of `wz-session-core` with `--features alloc`. Layer C1cs: the client at its base 182,670.
- 6.7 step 1: `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features std,listen admission_gate::tests`;
  `WZ_COOP_VALUE_LOCKS=off cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features std,threads tests::round`
  (the sinks' tests are the work form's: count `ran=`) and the same with `std,threads,group`;
  `cargo test --manifest-path crates/Cargo.toml -p wz-session-mcu --lib --features transport-multicast,codec-push group_drive`;
  clippy of `wz-session-mcu` with `--features transport-multicast,alloc,codec-push`, of `wz-capi-coop` with
  `--features group` and `WZ_COOP_VALUE_LOCKS=off` with `--features group,threads,listen`.
- 6.7 step 2: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib --features rx-in-place,codec-keep-alive,codec-open-body a_read_stops_where_the_sessions_sink_takes_no_further_record`
  (count `ran=`: 1) beside `a_kept_datagram_is_read_on_from_where_its_receive_noted_it_stopped`;
  `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-coop --lib --features alloc,session-unicast,rx-in-place`;
  clippy of `wz-runtime-coop` with and without `rx-in-place`, of `wz-session-core` with `--features rx-in-place`;
  `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,app-transport,threads`
  (`direct_receive::a_close_from_a_callback_ends_the_read_and_lets_the_link_go_once` now stops the
  link's kept datagram at the close). Layer C1cs: both cases lower than `8985169f4d`'s by step 2's range.
- `5aabaedaac`, `051ca2fb94`: `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,app-transport,threads mapped::a_member_joined_again_asks_for_keyexprs_behind_its_first_join`
  (count `ran=`: 1). Layer C1cs: the client 182,526.
- `ac5f3aead4`: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib --features session-multicast,alloc,codec-declare,reassembly,codec-frame,codec-close,storage-profile,codec-join,session-unicast,rx-lent-control,rx-control,rx-in-place multicast_member_scope::tests`
  (count `ran=`: the new test and `a_walk_handed_a_members_column_...` among them); step 2's
  `a_read_stops_where_the_sessions_sink_takes_no_further_record` as in its row; `wz-capi-coop` tests with
  `std` and with `group,app-transport,threads`; clippy of `wz-session-core` with `--features rx-lent-control,session-unicast,storage-profile,codec-frame`
  (a link-only build that lends every record, where `walk_lent` has no group), with the feature set above,
  and with `--features alloc,session-unicast,storage-profile,codec-frame` (the old walk); clippy of `wz-capi-coop`
  with and without `group`. Layer C1cs: both cases; the twin's explain should show `walk_lent` once and no
  `walk_records_in_place`.
- `53a0a62a0c`: `cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop --features group,app-transport,threads mapped::a_member_joined_again_asks_for_keyexprs_behind_its_first_join`
  (count `ran=`: 1), repeated a few times.
- `d97af4315d`: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib --features session-multicast,alloc,codec-declare,reassembly,codec-frame,codec-close,storage-profile,codec-join,session-unicast,rx-lent-control,rx-control,transport-stats multicast_member_scope::tests::a_step_that_reads_nothing_lends_no_record_of_a_payload`
  (count `ran=`: 1); `wz-capi-coop` tests with `group,app-transport,threads` (`tests::group`, `place_tests`);
  clippy of `wz-session-core` with that feature set and with `--features rx-lent-control,session-unicast,storage-profile,codec-frame`;
  clippy of `wz-capi-coop` with `group`. Layer C1cs: the client unchanged; the twin below `657f71f7e1`'s 656,576.
- `e9c65c2ebc`: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib --features session-multicast,alloc,codec-declare,reassembly,codec-frame,codec-close,storage-profile,codec-join,session-unicast,rx-lent-control,rx-control`
  and the same without `rx-lent-control` (the old walk); clippy of `wz-session-core` with both sets and with
  `transport-stats` added. Layer C1cs: both cases unchanged.
- `1a2d074644`: `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib --features session-multicast,alloc,reassembly,codec-frame,codec-close,storage-profile,codec-join,session-unicast,rx-lent-control,rx-control multicast_member_scope::tests::one_stage_rejoins_a_members_chain_and_a_links_by_the_face_it_is_handed`
  (count `ran=`: 1; the test's cfg wants neither `routing-namespace`, `multicast-declarations` nor
  `multicast-ingress-gate`); `wz-capi-coop` tests with `group,app-transport,threads`; clippy of
  `wz-session-core` with that set and with `--features rx-lent-control,session-unicast,storage-profile,codec-frame,reassembly`.
  Layer C1cs: the client unchanged; the twin below `d97af4315d`'s reading.

# The API twin's multicast transport, whole: a group as a face of the one session (twin-sessions)

Status: the reading of the feature `multicast-transport` of `pico-api-coop-nostd` on integration m
(`cd4e64b41a`), its cause read in the code, the structure that leaves the feature the group's link
and its JOIN, and the steps, of which MC1 lands beside this note (section 7). Lane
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
| MC2b | the trait's form of the same fact: its lent methods stated with no owned default, each backing that queues owned items writing them itself, so no feature of another crate has to mirror the core's (`mcast-tx1.md` 20.18's open item; the tokio and the MCU backings move) | 0 | 0 after MC2 | none | the gate stays one fact for every crate that backs the trait | MC2 |
| MC3 | one member row (5.1's second half): the columns of the engine's `MemberRows` in the dispatcher's row | -1,500 to -3,000 | the same | none | read: `MemberRows` and its readers about 3,000 (3.1) | MC1 |
| MC4 | one transmit instance (5.4): which of `TxRoute`'s bodies the group compiles a second time, read by line, and the walk's one instance | -1,500 to -3,000 | the same | none on the read; a group's put the link's one walk | read: P6's second instance about 3,000 | none |
| MC5 | one peer row and one walk (5.1, 5.2): the member's receive state the link's peer's, the group's walk handing a Frame and a Fragment to the links' walk | -8,000 to -14,000 | the same | a group's datagram: the links' walk; a link's: none | read: P2 18,646 and P3's sinks about 4,700, against zenoh-pico's 3,466 | MC3 |
| MC6 | one telling and one drain (5.5) | -3,000 to -6,000 | the same | none | read: P5 10,830 | R5's rest (the group row's send place) |
| MC7 | one wait and one read (5.6) | -4,000 to -7,000 | the same | none on a link's read | read: P4 12,287 | MC5 |
| MC8 | the open in place (5.7), and the link at the link lane's form | -8,000 to -14,000 | the same | none | read: P1 24,822 and P8 9,191 against 5,970 | MC5, T-LINK |

MC1 and MC2 each change one seam of one layer and are read to the line without a build; MC3 to MC8
change the row a group's member is, and each is written with the line reading of its bodies in hand
and the compile loop of a lane that builds, one step a commit.

## 7. Landed in this lane, not built or measured by it

| step | commit | what it did | tests that hold it | twin | receive Ir |
|---|---|---|---|---:|---|
| MC1 | `e815cca593` | `MulticastDispatcher::depart`, out of line: what the member declared held for its retraction (`retire_member`), its address out of the index, the slot's eviction, the count of members; `drop_by_src_evicting` (a Close, a JOIN whose terms changed) and `sweep_with` (a lease that ran out) call it and tell the departure it answers; `PeerSlot::evict` answers the departure its machine owes where it called an observer, so one body serves every caller | `multicast_dispatch::tests::every_way_a_member_leaves_frees_its_row_and_counts_it_out` (new: a Close, a dropped address and a lapsed lease, each told once under its reason and in that order; red if a departure leaves the row taken, so the next member is not given it, leaves the count up, which `active_peers`' check of the count against the rows refuses, or tells no departure); `sweep_with_reports_evicted_slot_indices`, `drop_by_src_evicting_reports_the_dropped_slot_index`, `close_by_src_with_reports_only_an_attributable_departure` unchanged (the departure read before the zid is cleared; an address that holds no member tells none) | -400 to -800 | none: a departure is never a sample, and the client cases compile no group |
| MC2 | `e0bad40674` | `wz-capi-coop`'s `group` names `wz-session-mcu/client-subscriber`, which turns on nothing in that crate but the stage's lent `enqueue_declaration_reply` and the core's `declare-subscriber` the engine already declares; a group build without `liveliness` takes the stage's writer, not the trait's owned default | no branch is new: the stage's `a_declaration_reply_leaves_as_its_owned_declare_would` (the lent reply is the owned one's bytes) and the engine's `tests::group` declaration replies; the per-feature step's library (`nm -C`) holds no `ItemBody`, no `write_source` over `DeclareIn<Heap>`, `MsgPutIn<Heap>` or `PushIn<Heap>`, and no `GroupTxStage as MulticastReplyEnqueue>::enqueue_declaration_reply` of the trait's default | 0 (step row -8,000 to -9,000) | none |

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
- Layer C1cs: `pico-api-coop-nostd` lower by MC1's range, one `depart` body
  (`nm -C -S`) and no `PeerSlot::evict` instance of its own beside it; `pico-client-coop-nostd`
  unchanged to the byte.

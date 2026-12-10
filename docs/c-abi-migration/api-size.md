# The API twin's size by feature: where `pico-api-coop-nostd` exceeds zenoh-pico, and the steps (api-size)

Status: a reading, a design and the steps of section 6, 2026-11-28, lane api-size-1128 (from
`origin/main` with `int-1128m` merged). Nothing here was built, run or measured by this lane:
every current figure is read from a report named in section 1, every expected figure is an
estimate that says its basis. It extends `docs/size/steps/size-steps.md` section 7.1 (the row of
`pico-api-coop-nostd`) and the feature notes (`feat-mcast.md`, `feat-peer.md`,
`feat-query.md`, `feat-adv.md`, `feat-conn-scout.md`, `docs/size/readings/twin-areas.md`) and changes none of them.

## 1. Readings

| reading | source | what it gives |
|---|---|---|
| the API twin by area, owner and body | `explain-pico-api-coop-nostd.json`, built 2026-11-28 on `sessions-shape-1128` with integration m (zenoh-pico `6a881c21dad1`, cc 13.3.0) | the areas below, each owner's bodies, the generic copies |
| the client case by area | `explain-pico-client-coop-nostd.json`, the same build, and two earlier explains of the same day (10:17 and 13:23) | section 3 |
| what each feature adds | `per-feature-pico-api-coop-nostd.json` (2026-11-27, base `pico-client-coop-nostd`, 28 steps) | section 2 |
| the listing of the API twin | `objdump -d --inlines` of the shipped library | the shipped library carries no line table, so the listing names functions and no inlined frame or line (section 5.1) |

| area | wz | zenoh-pico | ratio | over |
|---|---:|---:|---:|---:|
| sessions | 268,078 | 55,128 | 4.86 | +212,950 |
| doors | 153,537 | 61,195 | 2.51 | +92,342 |
| driver | 110,422 | 26,087 | 4.23 | +84,335 |
| codec | 71,041 | 36,707 | 1.94 | +34,334 |
| transport | 61,702 | 27,246 | 2.26 | +34,456 |
| keyexpr | 11,965 | 14,439 | 0.83 | -2,474 |
| language | 59,961 | 59,485 | 1.01 | +476 |

### 1.1 The run plan (main's)

The per-feature report is older than the steps of 2026-11-28 (`feat-mcast.md` F3 to F9,
`docs/size/readings/twin-areas.md` TD1 to TD5, the D9 ledger rules, `ext-body-rules` and `multicast-send-hold`,
which its chain does not step yet). Main reads it again on the integration that carries this lane:

```
python3 scripts/lib/size_ledger_gate.py --per-feature pico-api-coop-nostd
python3 scripts/lib/size_ledger_gate.py --explain pico-api-coop-nostd pico-client-coop-nostd
```

The first is run by hand on one host (it builds a library and a reference a step). The table this
note needs from it is, for each step, `wz_added`, `pico_added` and `excess` by area (the JSON's
`steps[]`), and from the explain the `generics` of each area (a generic's copies by bytes) and the
owners' bodies, by which section 4's steps are read.

## 2. The excess by feature (per-feature report, 2026-11-27)

The client base already exceeds zenoh-pico by +32,923 in sessions, +20,287 in doors, +11,151 in
transport and +6,761 in driver (`docs/size/steps/size-steps.md` sections 3 to 6 are that case's). Each step below
is what the feature adds to wz less what its switch adds to zenoh-pico, by area:

| feature | sessions | doors | transport | driver | keyexpr | codec | language | sum |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `multicast-transport` | 49,676 | 3,578 | 13,041 | 39,161 | 189 | 19,114 | 11,273 | 136,032 |
| `query` | 26,060 | 13,008 | 2,719 | 6,396 | -15 | 16,205 | 5,557 | 69,930 |
| `advanced` | 14,173 | 39,461 | 755 | 4,651 | 19 | 188 | 7,574 | 66,821 |
| `peer` | 29,712 | 475 | -287 | 14,159 | -13 | 1,119 | 2,892 | 48,057 |
| `scout` | 6,769 | 8,137 | 1,857 | 12,580 | -18 | 3,600 | 8,200 | 41,125 |
| `connectivity` | 18,544 | 14,736 | -2,730 | 6,131 | 0 | -148 | 4,405 | 40,938 |
| `queryable` | 15,865 | 8,189 | 249 | 1,536 | 217 | 5,096 | 853 | 32,005 |
| `multi-thread` | 19,155 | 1,911 | -1,417 | 7,788 | 5 | -35 | 919 | 28,326 |
| `liveliness` | 12,582 | 1,788 | 926 | 563 | -517 | -4,741 | 1,740 | 12,341 |
| `accept-cookie` | 3,653 | 4 | 4,576 | 596 | 0 | 2,063 | 288 | 11,180 |
| `udp-listen` | 938 | 62 | 0 | 7,268 | 0 | 0 | 1,868 | 10,136 |
| `liveliness-get` | 4,683 | 997 | 192 | 754 | -3 | 23 | 1,885 | 8,531 |
| `advanced-node-clock` | 557 | 2,421 | 293 | 2,456 | 0 | 0 | 456 | 6,183 |
| `link-admission` | 1,090 | 28 | 3,172 | 359 | 0 | 62 | 117 | 4,828 |
| `advanced-source-retention` | 384 | 2,713 | 0 | 274 | 0 | 0 | 286 | 3,657 |
| `tx-probe` | 772 | 0 | 1,501 | 129 | 0 | 64 | 12 | 2,478 |
| `multicast-locator-keys` | 2,213 | 14 | -3 | 94 | 0 | 0 | -43 | 2,275 |
| `tx-stream-owed` | 15 | 0 | 0 | 1,827 | 0 | 0 | 0 | 1,842 |
| `tx-held-wait` | 921 | -7 | 149 | 724 | 0 | 10 | -135 | 1,662 |
| `handshake-regions` | -46 | 0 | 610 | 82 | 0 | 619 | 73 | 1,338 |
| `dial-in-flight` | 45 | 29 | -3 | 957 | 0 | 0 | 283 | 1,311 |
| `config-limits` | 194 | 1,011 | 0 | -12 | 0 | -1 | 0 | 1,192 |
| `tx-expiry-run` | 142 | 0 | 101 | 34 | 0 | 0 | 7 | 284 |
| `dial-address-reader` | -202 | 0 | 0 | 452 | 0 | 0 | 0 | 250 |
| `tx-fragment-credit` | 10 | 0 | 146 | 26 | 0 | 25 | 0 | 207 |
| `query-replies-with-final` | -44 | 0 | 97 | 9 | 0 | 0 | -1 | 61 |
| `interest-answer` | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `face-send-places` | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |

Two groups:

- **zenoh-pico's own switches** (`multicast-transport` to `liveliness`, with `liveliness-get`,
  which zenoh-pico carries inside `Z_FEATURE_LIVELINESS`): +484,106. Each has a feature note; their
  steps are section 4.
- **wz's own behaviours, which no zenoh-pico switch has** (`accept-cookie` to
  `query-replies-with-final`, 17 steps): +48,884, and `ext-body-rules` and
  `multicast-send-hold` beside them, which the chain does not step yet. Section 4.1 is their
  question.

## 3. The client case's transport area: 22,607 to 27,181 on 2026-11-28

Read by owner across the day's three explains of `pico-client-coop-nostd`. No body of the
transport grew by more than 200 bytes: the area took code from sessions by the ledger's rules.

| change | transport | sessions | source |
|---|---:|---:|---|
| `transport_tx` and its seven sub-owners named transport (10:17 to 13:23) | +2,512 | -2,512 | the ledger rule placing `wz_session_core::transport_tx` |
| D9 (owner-delegated, 2026-11-28): `link_life` and its sub-owners, `chain_staging`, `unicast_transport`, `datagram_peer`, `session_init_params`, `peer_init_caps`, `session_timeouts` named transport (13:23 to 16:52) | about +4,440 | about -4,440 | `docs/size/steps/size-steps.md` section 8, item 6 |
| SS-0: `unicast_link` and `session_fsm_unicast` by the module that includes them, out of `sce_rust_runtime::engine` | +546, -546 | 0 | `docs/size/steps/size-steps.md` section 8, item 1 |
| code that changed | about +100 | | `session_actions` +193, `drive` +70, `transport_tx` -135, `tx_lease::acquire` -59, `emit_on_link` -50 |

The whole library fell from 192,093 to 187,762 bytes in the same readings. The transport row's
ratchet moves with the ruling that moved the rules (D9), not with a change of code.

## 4. Steps by feature, largest first

### 4.1 D-API-1: which behaviours the like-for-like twin carries (ruled 2026-11-28)

`pico-api-coop-nostd` reads its features from `configs/profiles/host-peer.conf`
(`pico_windows_package.LIKE_PROFILE`). Until this ruling that profile turned on every behaviour of
the second group of section 2, which `configs/zenoh-pico_defconfig` turns off, because the release
library ships them; the ruling of 2026-11-28 (`docs/size/steps/size-steps.md`, head) makes the twin a win target on
zenoh-pico's preset bundle. The two did not agree: built from `host-peer` the twin carried +48,884
(2026-11-27, two behaviours more since) that no zenoh-pico build has.

The two forms put to the owner:

- (a) the twin is the preset with the four zenoh-pico switches the Windows package turns on (peer,
  advanced, unstable API, connectivity), each wz behaviour off as in the preset; each behaviour
  the release ships is held apart over it by a row of its own, as the release doors are
  (`RELEASE_DOORS`), and `--size-features` checks the release profile against the twin plus
  both lists. The twin then measures form alone.
- (b) the twin stays the release's behaviours, and its win target is read as twin less the
  behaviours' rows.

**Ruling: form (a)** (delegated to main by the owner, 2026-11-28). Basis: the owner's ruling of
the same day that the win target is the zenoh-pico preset bundle and that a release DLL row is a
ratchet only (`docs/upstream-parity.md` D9 rule 10). Under (b) the twin's WIN would be read from a
library that does work zenoh-pico does not and then corrected by subtraction, so the row the gate
grades would not be the comparison the target names; under (a) the row graded is the comparison
itself, and each behaviour's cost is a row of its own that says where it is. The owner's ruling of
2026-11-27 that the release profiles keep wz's behaviours on stands for the release
(`host-peer-ext`); `host-peer` is no release profile but the twin, and stops keeping them.

What the ruling changes (landed as D-API-1, section 6):

| place | before | after |
|---|---|---|
| `configs/profiles/host-peer.conf` | the release profile without its doors: the four switches and the twenty behaviours | the four switches alone over the zenoh-pico defconfig |
| `pico_windows_package.py` | `RELEASE_DOORS`; `FEATURE_CASES` the twin and each door over it | `RELEASE_BEHAVIOURS` (twenty-five), `HELD_APART` (doors, then behaviours); `FEATURE_CASES` adds `pico-api-windows-WIDTH-with-BEHAVIOUR`; `CASE_TARGETS` a ratchet for each behaviour; `door_findings` holds the release to the twin and exactly `HELD_APART`; a behaviour's reading states no `door_bytes` |
| `deploy/pico_host_ceiling.json` | 36 Windows rows of the twin and the doors | and 50 rows of the behaviours, one of each width, each unfilled (`{"target": "ratchet", "ratio_at_most": null}`) until the first `--size-features` reading prints it |
| `capability_cost_gate.py` `pico-api-coop-nostd` | the twin with the behaviours | the twin without them; it forbids `COOKIE_MAC` (no `accept-cookie`, so no cookie MAC is linked, as `pico-peer` holds) |

What it moves, expected and not read: the twin falls by about the behaviours' sum of section 2,
48,884 on Linux by the per-feature report of 2026-11-27 (sessions about -10,600, doors about -6,300,
transport about -10,600, driver about -15,300, codec about -2,800, language about -3,200), with
`ext-body-rules` and `multicast-send-hold` besides, which that chain did not step, and about as much
on Windows; so the twin's ceiling row and its
size-ledger rows print tighter rows to commit, and an area that crosses to WIN (language, from
59,961 against 59,485) fails until its row is locked. The release DLL's rows do not move. Each door's
row is read over the smaller twin: its ratio falls by the same bytes, and what the door adds is
read again. The behaviour rows fail the Windows package job's `--size-features` step until a
reading fills them: the job prints each row to paste. The `pico-api-coop-nostd` budget of
1,056,200 bytes is far above the new reading and is set again from it (`budget_for`).

### 4.2 `multicast-transport` (+136,032)

| body or family | bytes (2026-11-28) | step | whose |
|---|---:|---|---|
| `Core::join_group` | 18,996 (driver 9,628, sessions 8,523): `runtime_posix::multicast` 5,527, `group_locator` 2,355, `host_group` 1,721, `engine::group` 1,697, `engine` 1,592, `group_drive::stage` 1,245, `transport::state` 1,149, `locator_grammar` 920 | `feat-mcast.md` F5's rest (the join built in its place) and `docs/size/steps/peer-rows.md` R5 (the group a row of the face table) | feat-mcast; see 5.1 |
| `GroupRun::step` closure 2 (the group's walk) | 12,255 (transport 5,215, sessions 4,895: `multicast_dispatch` 3,656) | the receive of a group: F3's hand landed; what is left is the walk's own form, which a group's row (R5) reads as a link's | R5 |
| `TxRoute::write_n_msg`, `emit_fragment_chain`, `flush_conduit` | two copies each, 4,683 (one over the link's runtime, one over the group's `dyn BoxedLinkDriver`), excess 2,227 | one transmit pipeline for a link and a group: `feat-mcast.md` F7 | group-link-writer |
| `MemberRecords::record` | 4,987 | D3 keeps the member scope; the heapless vector inlined into it (1,738) is `lang-rt.md`'s | lang-rt |
| the reply drains a group's records owe | the second copy of each drain | **AS-3, landed** (section 6) | this lane |

Read by inlined frame in the unstripped listing (section 5.3): `Core::join_group` is one open that
does its work once and moves little (F5's rest has no premise in code size), the group's walk
carries the departure of a member twice (about 1,150 bytes, a candidate AS-8), and the codec a
group carries that zenoh-pico does not is the member scope's rewrite of a lent declaration, which
D3 keeps.

### 4.3 `query` and `queryable` (+101,935)

`feat-query.md` Q1 to Q5 landed. Left in the API twin: `hand_lent_reply` 4,780,
`get_on_wire` 5,489, `hand_lent_query` 2,342, `fan_get` (liveliness get) 3,358,
`declare_queryable_on` 3,173, and `lent_response` 6,442 with `lent_request` 2,842 in the codec.
New here: the face-kind copies of the read's record bodies (`FaceRecords::dispatch` 920 and 962,
`owe_staged_finals` 504 and 504, `owe_final` 413 and 447). AS-5 as first written (one body for
each, the kind's part a call through an object) is not taken: it is the form AS-3 and AS-4 took,
which main measured larger (section 6). Read from the listing instead (section 5.2): of
`owe_staged_finals`' 504 bytes about 414 are `Registry::take_pending_final_rids` inlined (the
face's lookup and the move of its stage, `reply_stage.rs` `take_owed`), and `dispatch` inlines
the same; that body is the same for every kind, so **AS-5** puts it out of line (section 6).

### 4.4 `advanced` (+66,821) with its two behaviours

`feat-adv.md` holds its steps. The largest bodies today: `declare_subscriber_state` 9,265,
`advanced_subscriber::host` 9,369, `advanced_cache::ring` 8,826, `ze_declare_advanced_publisher`
6,743, `time_range` 5,772 (`decimal_digits` 1,789, `parse_edge` 1,601). The `_time` grammar is
contract C72 (`feat-adv.md` A17). No step is added here.

Read by inlined frame in the same listing as section 5.3: the composite's bodies are each one body
of one declaration's or one sample's work, not copies. `declare_subscriber_state` (9,265) is the
subscriber's `declare_in` 5,745 (`declare_over` 3,607 with its detection token 465 and its
liveliness subscription 214, the lodging of its shared part 730), its options 701, its forms' lodging
471 and its slot's fill 326; `ze_declare_advanced_publisher` (6,743) is the publisher's `declare_in`
4,285 (its beacon 468, its cache's queryable 210), its options 421 and two clones 631. No function
of `wz-ext-pubsub` or `advanced.rs` is compiled twice over another type (the subscriber's
`Sources::vacant_slot` and `find`, 788 and 302 over two tables, are the two sources' kinds), and
the cache ring's accessors are inlined by design (`ring.rs`, `#[inline(always)]`, so each fixed
offset folds). The doors' share of `advanced` has no copy to take out; what is left is the form of
each declaration, `feat-adv.md`'s steps, and its locks (AS-7).

### 4.5 `peer` (+48,057), `scout` (+41,125), `connectivity` (+40,938)

`feat-peer.md` S1 and S2, `docs/size/readings/twin-areas.md` TD1 to TD5 and TL1 to TL4, and `feat-conn-scout.md`
SC1 to SC5, CN1 to CN4 and K1, K2 landed or are designed there. Left large: `drive_link` 8,902,
`open_links` 6,709, `accept_links` 3,355, `link_wait` 4,388 (`docs/size/steps/size-steps.md` SS-11 and
`arch-l0-driver.md` 6b), `FaceLinkRow`'s clone 3,701 and `link_of_row` 3,581 (CN1's), `z_scout`
3,276 and `window_hellos` 2,845.

### 4.6 `multi-thread` (+28,326)

`wz_host_sync` holds 15,486 bytes of the driver area in 113 bodies, against 1,570 in the client.
DR-4 took the port sets' locks through `with_called`; the doors' own locks still take the typed
guard's exchange in line: `Connectivity::declare` 567, `declare_subscriber_state` 453,
`fire_adv_miss` 383, `on_late_publisher` 380, `CancellationToken::cancel` 241,
`MissRooms::remove` 200. Read by inlined frame (section 5.2), the largest single source of those
takes in the doors is no lock helper but `OpenClosures::count_one` (`ffi.rs`), the count of a
hold or a keep of a closure's place: 23 inline copies in 16 functions, 2,685 bytes, of which
`declare_subscriber_state` holds 640. **AS-6** puts it out of line, as its release
(`CountIn::let_go`) already is (section 6). The lock helpers themselves read, as takes of the
inline exchange alone: `connectivity::lock` 268, `lock_or_panic` 414, `CancellationToken::lock`
130 bytes, before the releases. Read per helper with its releases (section 5.3), the doors' typed
locks taken off the receive's path carry, in line, their takes and releases: the advanced
composite's ring and subscriber state (`lock_or_panic`, `lock_past_poison`: takes 627 bytes at
12 sites, releases 641 at 17) and the connectivity hub's (`connectivity::lock`: 382 at 7, 401 at
8). **AS-7** gives them a guard whose take and release are calls of the host lock's one body
(section 6). The cancellation token's lock and the miss listeners' rooms keep the inline guard:
their guards are waited on with a condition variable, which takes the typed guard. `docs/size/steps/size-steps.md`
AD-4 (one lock a session at the facade) is the larger form after it.

### 4.7 `liveliness` (+12,341) and `liveliness-get` (+8,531)

`fan_get` over the liveliness get's closure (3,358) is the get's fan with a closure type of its
own: with `feat-query.md`'s gets, one fan for every get.

## 5. Premises read against the code

### 5.1 `Core::join_group` by line: not from this listing

`feat-mcast.md` 8.2 leaves the rest of F5 to the line reading of `Core::join_group`. The listing
of 2026-11-28 was taken from the shipped library, which the cost gate strips (`strip_debug`), so it
names each function and no inlined frame: the 18,996 bytes cannot be split by line from it. The
explain's owners split them by module (4.2). The line reading needs the listing of the build with
its line tables, before the strip (`objdump -d -l --inlines` of the unstripped
`libwz_capi_pico.so` the explain reads). Until then F5's rest is not started here.

The unstripped library is the cost gate's own build: `capability-cost/<case>/x86_64-unknown-linux-gnu/capi-nostd/libwz_capi_pico.so`
under the target directory carries its line tables (the build of `sessions-shape-1128`, read
2026-11-28). F5's line reading is made from it in section 5.3.

### 5.2 Reading a step from the listing before writing it

AS-3 and AS-4 were landed on estimates and measured larger: the API twin 735,328 to 736,894
(+1,566: sessions +837, driver +414, doors +38) on one host, the client unchanged. A body shared
through `&dyn FaceReplies` and a table read through `&dyn Fn` add a vtable, an indirect call at
each site and the inlining the caller loses, which outweighed the copies they removed. Both are
reverted. From here a step is written only after the bodies it removes are read in the unstripped
listing, with their bytes, and main measures it; one that does not shrink is reverted.

How the listing is read: `objdump -dl --inlines` of the library, each instruction given the chain
of frames it was inlined through; the bytes of a body inlined into others are the instructions
whose chain holds its lines, and its copies the containing functions and the atomic instructions
of its own (`lock cmpxchg` of a take). Two steps came out of it, each a body the compiler copied
into every caller and the same for every caller, put out of line once with no object and no
indirect call (section 6).

### 5.3 `multicast-transport` and the doors' locks, by inlined frame

Read from the unstripped `pico-api-coop-nostd` library of the cost gate's build of
`sessions-shape-1128` (16:54, 2026-11-28), which predates D-API-1, AS-5 and AS-6: it still carries
the behaviours (the cookie MAC among them). Bytes are each instruction's, given to the chain of
frames it was inlined through (section 5.2).

**`Core::join_group`, 18,991 bytes, one body, run once a join.** By the frame its own lines call:

| part | bytes | what it is |
|---|---:|---|
| `group_joining`, the transport's `open_group` | 13,116 | the stack's join 8,888 (`HostGroups::join` 6,607, of which the socket's bind and the group's join in `runtime_posix::multicast` 5,838: `resolve` 3,127 with the interface selectors of each family, `joined_on` 1,105, `sent_from` 907; the groups' table's search 637, its box 601 and push 409), the locator's read 3,067 (`parse_group_locator`: `read` 1,671, the parts' split 442, the kept metadata 427), the rest of the open 1,161 |
| `group_joining`'s own | 948 | the parameters, the pace, the gates |
| `GroupFace::join` | 4,113 | `made` 2,764: the stage (`GroupTxStage::new` into its `Rc`, 1,092, every field written into the heap in its place; `TxRoute::made` 323), the face's own fields 689 |
| `join_group`'s own | about 810 | the room's hold, the error arms |

The open moves its values through its frame ten times (`memcpy`, four of them the 560 bytes of the
group's parameters), about 250 bytes of code in all; the rest is work the open does once, the
stack's join and the locator's read above all. F5's rest (`feat-mcast.md` section 3, "each part
placed in its slot, not moved through the open's frame", -5,000 to -12,000) has no premise in code
size: placing each part where it stays takes out the moves, about 250 bytes, and leaves the work.
The frame (4,920 bytes of stack) is the stack bound's question, not this note's. No step is taken.

**The group's walk** (`GroupRun::step` closure 2, 12,250 bytes): `walk_kept` 12,095, of which the
reassembling tail 4,902 (a fragment's ingest 2,983, the reassembly's judge 2,092 inside it) and
`dispatch_multicast_message` 4,771 (a Join's ingest 1,228, `decode_join_named` 493,
`decode_join_patch` 289), a frame read in place 887 and a message's extent 826. A member's
departure is in it twice: the Close tail (`close_by_src_with` 617, `retract_departed` 544) and a
Join that changed the group's terms under zenoh-pico's rule (`drop_by_src_evicting` 874,
`retract_departed` 569). One body for both would take out about 1,150 bytes; the two arms reach
different sinks (the walk's `dyn EventSink`, and the closure `dispatch_multicast_message` is given),
so the common body takes the sink as an object, the form AS-3 measured larger on a path a sample
takes, here on a path no sample takes. Candidate **AS-8**, not written.

**The codec a group carries.** The codec bodies only the group reaches: `MemberRecords::record`
3,553 of its 4,987 (`sce_forge_runtime` 1,914, `wz_codecs::declare` 385, `ext_entry` 384,
`wireexpr` 168), the walk's 1,866 (a message's extent 633, the Join's decode 349, the reader 605),
the Join's writer (`GroupTxAnswers::write_join` 764, its extensions 496) and `JoinIn::read_into`
544. The Join's codec is zenoh-pico's too
(`_z_join_encode`, `_z_join_decode`). What zenoh-pico does not carry is the first: each lent
declaration of a member read, scoped by the member (`MemberDeclarations::scope_lent`) and lent
again as a declaration of the frame; zenoh-pico keeps a member's declared keys in its session
table by peer and writes nothing. That is D3's member scope (`feat-mcast.md` section 4.1: kept in
every build); its form, a rewrite of the bytes where a key of the member's would do, is the step
to design there, not here.

**The doors' locks, take and release per helper.** The typed lock's guard (`in_place::MutexGuard`)
takes and releases in line: the word's exchange, its branch and the out-of-line wait's or wake's
call with the registers it spills. Read where each guard of a helper is taken and dropped:

| helper | takes, sites | releases, sites | on a sample's receive |
|---|---:|---:|---|
| `wz_ext_pubsub::sync::lock_or_panic`, `lock_past_poison` (the cache ring, the advanced subscriber's state, its GETs, the publisher's key) | 627, 12 | 641, 17 | no: a publication's and an advanced subscriber's |
| `wz_capi_pico::connectivity::lock` (the hub's listeners and each delivery's gate) | 382, 7 | 401, 8 | no: a face's event, a declaration |
| `CancellationToken::lock` | 191, 4 | 281, 7 | no; its guard is waited on (`idle`) |
| `MissRooms` (`advanced.rs`) | 231, 7 | 342, 9 | no; its guard is waited on (`vacated`) |
| the engine's own (`engine.rs` `lock`, `CoopLocks::with`, `LockForm::lock`) | 3,526, 56 | 4,796, 77 | yes, some: `deliver`, `drive_link`, a group's event |

The first two take AS-7. The waited ones keep the typed guard, which a condition variable takes; the
engine's are on a sample's path in part and are AD-4's.

## 6. Steps landed in this lane

| step | commit | what changed | bytes expected | receive Ir | tests that hold it |
|---|---|---|---|---|---|
| **AS-3** one reply drain for every face kind (**reverted** in `5e8c5e31e8`: measured larger, section 5.2) | `5b77de5866` | `registry::FaceReplies` names the three sinks a face's staged replies leave through; `registry::reply_sink` hands a link's actions and a group's replies to the registry's drains as one object (`&dyn FaceReplies`) where the build has groups, and the link's own sink where links are the only kind. Every caller of `Registry::flush_pending_replies`, `settle`, `dispatch` and `dispatch_to` (the direct read, the round's dispatch, a group's dispatch, `settle_faces`) passes it, so the session core's `flush_pending_replies`, `drain_declare_replies` and `drain_query_replies` are compiled once | API twin -1,300 to -2,000 (sessions, transport, language: the second copies of `drain_declare_replies` 650, 218, 266 and of `drain_query_replies` 217, and of the registry's own drains); client 0 (no group: the same sink type as before, borrowed once more, which the forwarding impls inline) | 0: a run of Pushes stages no reply and sends none; a reply's send in a build with groups is one call through the object | no branch is new: the type of the sink is the build's. The reply paths of both kinds run in `tests::group::asked` (a member's query answered, its Final after the reply), `tests::direct_receive` (a query handed to two queryables, its Final after both) and `tests::group::a_members_subscriber_is_announced_on_the_group_and_retracted_from_it` |
| **AS-4** one wait for an undeclared row (**reverted** in `ada27f4470`: measured larger, section 5.2) | `9d1a8b6625` | `CoopEngine::wait_until_let_go` takes the table read as `&dyn Fn(&CoopTables) -> bool` and reads `releases().settled()` itself, which each of its four callers passed as the same closure; three copies (one a kind of row) become one | API twin -400 to -600 (the copies read 501 in sessions and 393 in driver over three bodies) | 0: an undeclaration's wait is never on the read | `tests::local::an_undeclare_on_another_thread_waits_for_the_running_call` (the wait's loop), `a_callback_that_undeclares_its_own_subscriber_does_not_wait_for_itself` (the delivering thread), `tests::closure_drops::a_queryable_undeclared_while_a_query_owes_it_a_call_is_let_go_of_after_it`, `a_liveliness_subscriber_undeclared_while_a_token_owes_it_a_call_is_let_go_of_after_it`, `tests::get::a_get_cancelled_before_its_deadline_bounds_the_wait_no_longer` |
| **D-API-1** the twin is the preset; each behaviour a row over it | `d6f32d1e0e` | section 4.1's table: `host-peer` is the four switches over the zenoh-pico defconfig; `RELEASE_BEHAVIOURS` and `HELD_APART` in `pico_windows_package.py`, 40 behaviour cases each held to a ratchet, `door_findings` over both lists, a behaviour's reading with no `door_bytes`; 40 unfilled rows in `deploy/pico_host_ceiling.json`; the Linux twin forbids `COOKIE_MAC` | twin (Linux and Windows) about -48,900 and the two behaviours not stepped; the client, the peer and the release DLL 0 | 0: no code changes, and `scripts/pico-compare.sh` builds the library from `host-peer-ext`, which keeps every behaviour | `pico_windows_package.py --selftest`: the targets arm (a behaviour a ratchet, the ratchet count `CEILING_CASES` and two widths of behaviours), the disjoint-lists arm, the unfilled behaviour row arm (well formed, its first reading prints a ratchet row with no `door_bytes`), the build order arm (doors then behaviours), the `door_findings` arms (a removed behaviour names `RELEASE_BEHAVIOURS`, a removed door `RELEASE_DOORS`), and, with kconfiglib, the arm that resolves both profiles: the twin has none of `HELD_APART` and the release is the twin and exactly them (red if a line of `host-peer.conf` turns a behaviour on, or `host-peer-ext.conf` gains a feature with no list); `capability_cost_gate.py --selftest` (every row of `CASE_TARGETS` in the table, well formed) and `--check pico-api-coop-nostd` (the `COOKIE_MAC` forbid) |
| per-feature step names | `2bb747ff01` | `size_ledger_gate.py --per-feature` named a step's directory by joining every feature, which passed `NAME_MAX` past about eighteen features (`[Errno 36]` on the twin's chain); a step's id is now `step_id`: the base case, the count of its features and the first twelve hexadecimal digits of the SHA-256 of their list, and the list is kept in the directory's `features.txt` | none: a reading's name only | none | `size_ledger_gate.py --selftest`, the arm "a step of forty features is named under NAME_MAX": red if `step_id` joins the features again (the length check) or drops their order or count |
| **AS-5** a face's owed Finals taken in one body | `6d65c940f3` | `Registry::take_pending_final_rids` `#[inline(never)]`: the face's lookup and the move of its stage of Finals, the same for a link's records and a group's, which `FaceRecords::dispatch` and `owe_staged_finals` of each kind inlined | from the listing: 4 inline copies of about 414 bytes (`owe_staged_finals` 504 of which about 90 are its loop and the call of `owe_final`), for one body of about 420 and four calls: API twin about -1,100; client and peer 0 (no `queryable`, so the function is not compiled) | 0: a Request's dispatch and a Final, never a Push | no branch is new: `registry::tests::the_finals_a_face_owes_are_taken_and_its_row_kept` (the body), `tests::direct_receive` and `tests::group::asked` (both kinds' Finals after their replies) |
| **AS-6** a hold or a keep of a place counted in one body | `7c0457753a` | `OpenClosures::count_one` `#[inline(never)]`, as `CountIn::let_go`, its release, already is | from the listing: 23 inline copies in 16 functions, 2,685 bytes (about 117 each, the lock's take and release and the count), for one body of about 140 and 23 calls of about 15: API twin about -2,200; client 3 copies, 295 bytes, about -100 | 0: a hold is taken at a declaration and a get's leg, never at a sample | no branch is new: `ffi::tests::a_count_made_in_its_place_starts_empty_and_counts`, `a_counted_closure_is_open_until_its_drop_ran`, `the_last_closure_gives_back_the_place_its_owner_let_go_of`, `a_wait_for_all_but_its_own_hold_returns_when_the_others_go` (`crates/wz-capi-pico/src/ffi.rs`), and every declare test, which takes a hold |
| **AS-7** the doors' off-path locks taken by a called guard | `93337e385f` | `wz_host_sync`'s `Mutex::lock_called` hands a `CalledGuard`, whose take and release are `RawLock::lock_called` and `unlock_called`, the out-of-line bodies `with_called` already used (now `lock_called`'s guard lent to a closure); `std`'s lock and the kernel's (`wz-capi-port`'s `os`) answer it with their own guard, a call already. `lock_or_panic`, `lock_past_poison` (`wz-ext-pubsub`) and `connectivity::lock` (`wz-capi-pico`) take it | from the listing (5.3): takes and releases in line 2,051 bytes at 44 sites, for about 10 a site: API twin about -1,500 (driver, the area of `wz-host-sync`'s inlined code); client 0 (neither the advanced composite nor the hub) | 0: no plain subscriber's sample takes these locks; an advanced subscriber's sample and a publication's put pay a call and a return at each take and release | `wz-host-sync` `in_place::tests::a_called_guard_holds_the_lock_until_it_drops_and_wakes_a_waiter` (red if the called release leaves the word held, the last `try_lock`, or wakes no waiter, the test does not end), the `with_called` tests (the closure's hold, its poisoning with `std`); `wz-ext-pubsub` `sync::tests` (a poisoned lock refused, one past poison handed out) and the advanced subscriber's and cache's tests, every one of which takes the state or the ring; `wz-capi-pico`'s connectivity tests |

Next: main measures AS-7; AS-8 (one body for a member's departure in the group's walk, 5.3) is
written only if the owner of `feat-mcast.md` takes it there. The large rest of
`multicast-transport` is designed in its own lanes (F7, the group's send through the links' writer;
R5, a group a row of the face table); the member scope's rewrite (5.3) is D3's to design. Then
`advanced`'s doors by the same reading.

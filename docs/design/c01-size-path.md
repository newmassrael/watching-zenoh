C01 asks WIN on the like-for-like library: wz's text under zenoh-pico's, ratio < 1.0 (a TIE or a LOSS fails). Now: x64 -337.5K, x86 -403.2K, Linux proxy -157.7K.

# C01 size path: what the like-for-like ratio needs, cell by cell

The design of the code-size path to C01 (`deploy/pico_host_ceiling.json`, decision D1). It changes
no code. It reads one listing of every body of the Linux twin of the like-for-like library, splits
each cell's bytes into copies made by form and the rest, lists the work in the rest that zenoh-pico
does not do, and proposes, area by area, the structural replacement the gap needs. Figures marked
[measured] are read from the listing; figures marked [estimate] are this note's.

## 1. The requirement

| case | wz text | pico text | ratio | wz must lose |
|---|---:|---:|---:|---:|
| pico-api-windows-x64 | 776,197 | 438,686 | 1.7694 | 337,511 |
| pico-api-windows-x86 | 737,024 | 333,844 | 2.2077 | 403,180 |
| pico-api-coop-nostd (Linux proxy) | 687,525 | 529,817 | 1.2977 | 157,708 |

A byte taken out of a function is a byte off `.text` (alignment aside), so the Linux need is
157,708 function bytes. The listing below reads function bytes only: 603,359 of wz's 687,525 and
302,040 of zenoh-pico's 529,817; the rest of each text is not in it and is taken as fixed.

## 2. The reading

Main `74b76f732`, `size_ledger_gate.py --explain --lines '.'`, cases `pico-api-coop-nostd` (the
C01 proxy: zenoh-pico's preset bundle, profile `host-peer-admin`), `pico-client-coop-nostd` and
`pico-client-coop-nostd-on-use`, run by the main session on 2026-12-09.

The count is `scripts/lib/size_form_share.py` (section 9). For each body of a side:

1. **Generic copies**: bodies one generic function made, every one but the largest.
2. **Inline copies**: among the bodies left, the bytes one source line puts in more than one body,
   every share but the largest.
3. **The rest**: what no copy explains.

(1) and (2) are an upper bound on what form can take: a body held out of line costs a call at each
place that reached it, which is not subtracted. (3) is not work shown needed, only work no copy
explains. The area sums are the script's placement, not the gate's: they differ by up to 5,516 in
an area (doors, 127,936 here and 122,420 by the gate), since the gate places a byte of no line by
its frame, which the listing does not print. The totals are the gate's.

## 3. By area, the C01 proxy [measured]

| area | wz | (1) generic | (2) inline | (3) rest | pico | pico (2) | wz over pico | share of the Linux gap |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| sessions | 265,188 | 2,143 | 49,167 | 213,878 | 56,351 | 11,903 | +208,837 | -96,459 |
| doors | 127,936 | 359 | 20,885 | 106,692 | 74,440 | 12,503 | +53,496 | -24,710 |
| driver | 70,871 | 1,502 | 18,210 | 51,159 | 26,084 | 2,416 | +44,787 | -20,687 |
| codec | 58,579 | 685 | 13,333 | 44,561 | 36,631 | 2,703 | +21,948 | -10,138 |
| transport | 37,483 | 846 | 8,451 | 28,186 | 27,662 | 2,881 | +9,821 | -4,537 |
| heap | 4,076 | 281 | 1,128 | 2,667 | 1,521 | 0 | +2,555 | -1,181 |
| keyexpr | 9,851 | 0 | 818 | 9,033 | 14,211 | 5,166 | -4,360 | under pico |
| language | 29,369 | 3,161 | 10,502 | 15,706 | 65,140 | 17,738 | -35,771 | under pico |
| total | 603,359 | 8,977 | 122,494 | 471,888 | 302,040 | 55,310 | +301,319 | -157,708 |

The last column is each area's share of the Linux need, in proportion to its excess over
zenoh-pico (the areas under zenoh-pico give none).

**Form does not close it.** (1)+(2) is 131,471 at most, under the 157,708 the Linux proxy needs,
even at no cost of a call. zenoh-pico's own (2) is 18.3% of its function bytes, wz's 20.3%: wz's
inline copies at zenoh-pico's rate would be 110,489, so what form can take is about 12,000 of (2)
and the 8,977 of (1), about 21,000 in all [estimate].

## 4. By cell [measured]

Each row goes to the first cell, in the order of the table, that takes it: a cell by a body's
name takes the whole body (both sides by the same expression), a cell by owner takes the rows of
its modules (wz) and files (zenoh-pico). The expressions are those of section 9. The cells of
`docs/size/win-budget/text.md` keep their names; S4 here is wider than its row there (the turn, the
pump and the pinned call, which the reading of the win budget counted apart), and S6 and the
`(w)` and `(x)` cells are this note's, so that every byte has a cell. `(other)` is rows of no
source line in bodies no named cell takes.

| cell | wz api | (1) | (2) | (3) | pico api | (3) - pico | wz client | (2) client | pico client |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| D1 doors that compose | 11,431 | 26 | 1,238 | 10,167 | 7,034 | +3,133 | 8,302 | 727 | 1,529 |
| (w) lock form beside the read task | 7,494 | 54 | 2,087 | 5,353 | 0 | +5,353 | 375 | 130 | 0 |
| put path | 22,505 | 0 | 5,195 | 17,310 | 2,356 | +14,954 | 8,627 | 707 | 1,036 |
| (x) query and get | 36,884 | 107 | 6,738 | 30,039 | 10,930 | +19,109 | 7 | 0 | 735 |
| S1 declaration | 46,856 | 0 | 7,924 | 38,932 | 19,541 | +19,391 | 18,459 | 2,880 | 11,295 |
| S6 declarations replayed to a new face | 13,964 | 485 | 2,664 | 10,815 | 646 | +10,169 | 2,767 | 491 | 421 |
| (x) multicast groups | 44,435 | 61 | 6,244 | 38,130 | 11,877 | +26,253 | 352 | 7 | 880 |
| S4 read | 68,337 | 1,153 | 14,537 | 52,647 | 6,820 | +45,827 | 22,402 | 2,983 | 5,143 |
| R2 dial, faces, supervisor | 16,142 | 110 | 3,525 | 12,507 | 5,582 | +6,925 | 8,336 | 1,172 | 3,145 |
| S3 open and close | 23,617 | 0 | 3,076 | 20,541 | 1,782 | +18,759 | 8,948 | 975 | 1,436 |
| S5 extension admission | 6,617 | 0 | 1,327 | 5,290 | 1,469 | +3,821 | 5,090 | 795 | 1,469 |
| R1 link layers | 9,668 | 127 | 1,663 | 7,878 | 7,714 | +164 | 6,861 | 847 | 7,547 |
| R3 shared cells | 739 | 89 | 365 | 285 | 0 | +285 | 353 | 68 | 0 |
| R4 executor and locks | 9,173 | 563 | 6,356 | 2,254 | 10,260 | -8,006 | 1,955 | 1,059 | 4,459 |
| R5 posix sockets | 5,565 | 12 | 1,490 | 4,063 | 2,847 | +1,216 | 2,330 | 380 | 2,847 |
| S2 row tables | 10,231 | 276 | 3,949 | 6,006 | 13,596 | -7,590 | 5,074 | 1,227 | 11,578 |
| D2 object families and boundary | 6,479 | 318 | 2,089 | 4,072 | 0 | +4,072 | 3,426 | 700 | 0 |
| D3 bytes and serialization | 10,514 | 140 | 3,092 | 7,282 | 17,252 | -9,970 | 8,875 | 2,170 | 15,489 |
| (x) advanced plane | 34,326 | 14 | 5,893 | 28,419 | 30,659 | -2,240 | 56 | 0 | 3,896 |
| (x) admin space, connectivity, scouting | 20,160 | 0 | 1,725 | 18,435 | 23,139 | -4,704 | 0 | 0 | 7 |
| (x) codec | 41,796 | 649 | 9,525 | 31,622 | 40,739 | -9,117 | 21,112 | 3,622 | 39,372 |
| (x) keyexpr | 11,167 | 0 | 1,220 | 9,947 | 13,012 | -3,065 | 9,935 | 637 | 12,683 |
| (x) text and configuration | 21,216 | 282 | 5,188 | 15,746 | 8,113 | +7,633 | 6,612 | 682 | 7,076 |
| (x) transport | 18,694 | 18 | 4,555 | 14,121 | 11,976 | +2,145 | 11,698 | 1,937 | 9,847 |
| (x) language and collections | 13,972 | 2,777 | 3,747 | 7,448 | 7,388 | +60 | 3,870 | 752 | 5,655 |
| (x) the rest of the doors | 12,289 | 20 | 1,784 | 10,485 | 22,504 | -12,019 | 7,177 | 685 | 11,160 |
| (x) the rest of the sessions | 60,527 | 1,134 | 14,163 | 45,230 | 24,804 | +20,426 | 20,263 | 3,244 | 13,316 |
| (other) | 18,561 | 562 | 1,135 | 16,864 | 0 | +16,864 | 8,734 | 465 | 0 |

"(3) - pico" is wz's rest less zenoh-pico's whole cell: what the cell holds over zenoh-pico that no
copy explains. A cell's two sides are taken by the same expression, but a job zenoh-pico does in a
body another cell takes is counted there, so a single cell's difference is a lead, not a verdict;
the totals are exact.

## 5. Work in (3) zenoh-pico does not do

The twin carries zenoh-pico's switches and none of wz's own (`configs/profiles/host-peer-admin.conf`),
so no key of the preset is left to turn off. What remains is work no preset key reaches:

| work | bytes | why it is there | can the preset contract turn it off |
|---|---:|---|---|
| R2: `begin_initiator_for` (UDP bind and local address 495, driver fields 462, the tables' rx and tx claim 451, TCP connect 282, the opened link returned by value 618, the rest 191) | 2,499 | opening a link the endpoint names | no: zenoh-pico opens UDP and TCP too. Design: no bind or local address on unicast until asked (-150), the driver from a constant template (-150 to -200), one claim body (`bb388a9471` on `r2claim-1209`, -120 to -200, not read yet), the link written in the caller's place (-200 to -300) [estimate] |
| R2: `place_link_session` | 2,253 | a session set on a link (zenoh-pico `_z_new_transport` 647) | no. Design: the halves and the link facts in one row write (S4 and the session lanes; not read) |
| R2: `dial::begin` (getaddrinfo and the copy of its addresses 458, the dial loop 385) | 861 | an endpoint named by host | no. Design: walk getaddrinfo's list in place (-100 to -150) [estimate] |
| R2: `LinkPlace::stream` | 664 | the stream link's cells | no. Design: the template of the first row (-100) [estimate] |
| R2: `dial_step`, `Dial::answer_on` | 356 | reading the endpoint and the host walk | no; already one non-generic body |
| the lock form beside the read task: plans written after the session's lock, finals kept for a link with no room, room waits with nothing held (cell `(w)`; cfgs `wz_plans`, `wz_finals_kept`, `wz_behind_waiters` in `crates/wz-capi-coop/build.rs`) | at least 7,494 (375 on the client) | a read task beside the program's calls steps each face under the face's own locks, so a call writes while the read runs; zenoh-pico's read task reads under one lock (`build.rs`, the head of the file) | not by a preset key: the form is the target's (`face_locks()`), withheld only by `WZ_COOP_VALUE_LOCKS=off` (the one-lock form, `wz_one_lock`). A choice of how reads and calls interleave, so the coordinator's; `docs/design/d6-one-lock.md` owns the locks. Its net is unread: the one-lock form has code of its own |
| the panic report (`wz_cdylib_runtime::PanicReport`, `reported_at`) | about 771 | a panic in Rust code writes where it stopped before the abort; C code has none | not by a preset key; a release form that aborts with no report is the owner's call on diagnostics |
| the tables' memory at the open (`CONFIG_WZ_TABLE_MEMORY_AT_OPEN=y`) against on use | none | the twin takes the release's form | already the smaller: the client on use reads 207,452 against 201,996 at the open (+5,456) |

The R2 rows are zcrash's list (6,633 B, main `cae3e0e06`, `pico-client-coop-nostd`): six bodies,
one each, no generic copy. Nothing in it can be turned off; the design candidates sum to about
-700 to -1,000 [estimate].

**Sums.** Off by a preset key: 0. Off by a build form, each a decision and unread net: at most
about 8,300 (the lock form 7,494 and the panic report 771). No other item of work zenoh-pico does
not do was found in this reading: the cells far over it (S4, the send path, multicast, open and
close) do work zenoh-pico does too, in more bytes, which is form of a kind no copy shows.

## 6. Verdict

(1) + (2) + every switchable item is at most 131,471 + 8,300 = 139,771 against 157,708 on Linux:
the Linux proxy does not close even at the bound, and at the estimate (about 21,000 + 8,300) it is
short by about 128,000. x64 needs 337,511 and x86 403,180, more than wz's whole excess over
zenoh-pico in this listing (+301,319): the Windows rows cannot close by the Linux listing's work
alone (section 7). C01 needs structural replacement in (3), one per area, sized by section 3's last
column:

| area | wz to | replacement | the bodies it replaces [measured] |
|---|---:|---|---|
| sessions | 168,729 (-96,459) | **One send path and one read path, the operation a value.** Every send (a put, a get, a reply, a declaration, the replay of the declarations to a new face) writes one network message through one non-generic body out of line that takes the message and its faces, as zenoh-pico's `_z_send_n_msg`; the replay to a new face is the declaration send run against that face (zenoh-pico's `_z_interest_push_declarations_to_peer` is 251 B). The read is one turn over the faces with one dispatch per message kind, the group read that turn over a group face (zenoh-pico's `_z_handle_network_message`). Open and close one non-generic plane (P5). | the send cells (put path 22,505, query and get 36,884, S6 13,964, `(w)` 7,494: 80,847 against zenoh-pico's 13,932); S4 68,337 against 6,820; S1 46,856 against 19,541; S3 23,617 against 1,782; multicast 44,435 against 11,877 |
| doors | 103,226 (-24,710) | **A door marshals one request and makes one call** (P4 of `docs/size/win-budget/text.md`); the advanced plane's ring, state and host one body per job, not per source | `wz_capi_pico::session` 7,902, `connectivity` 7,322, `bytes` 6,184, `pubsub` 6,136, `get` 4,825, `keyexpr` 4,810; `wz_ext_pubsub` ring 8,241, state 7,573, host 6,987 |
| driver | 50,184 (-20,687) | **One link record with the platform's calls as pointers** (P7): a datagram and a stream link a flag, one socket body for both kinds, the dial one non-generic plane | `wz_runtime_coop::faces` 13,712 (inline 4,289), `wz_runtime_posix::multicast` 6,455 and `interfaces` 4,826, `net` 4,144, `wz_host_sync` 7,185 (D6's) |
| codec | 48,441 (-10,138) | **One reader and one writer over the messages' descriptors**: the generated runtime and the hand-written lent writers are two forms of one job; extension admission a table (S5) | `sce_forge_runtime` reader, layout, bounded, codec 11,750 (inline 6,764); `lent_layout` 3,370, `lent_push` 1,770, `lent_control` 1,691; `ext_admit` 4,304 |
| transport | 32,946 (-4,537) | **One send body for the link's batch** (X1) | `session_actions` 10,870 (inline 3,003), `link_life` 4,139 |
| heap | 2,895 (-1,181) | **One untyped cell body over a stride** (P2) | `byte_cells` 1,450, `kept` 906, `object_slot` 888 |

The targets are shares, not readings: each area to lose 46.2% of its excess over zenoh-pico. A
lane that takes more in one area lets another take less.

## 7. The Windows layer

The same library reads 1.30 on Linux and 1.78 on x64 (2.17 on x86), read on one day against one
zenoh-pico pin: the Linux row of section 1, and the like-for-like DLLs of the nightly Platform run
of 2026-12-08 (`host-peer-admin`, wz 766,241 and 720,496 against zenoh-pico 429,598 and 331,555),
each read by function from its PDB [measured].

**The Linux ratio is the low one, and zenoh-pico's text is why.** zenoh-pico's code is the same
on both systems: 302,040 function bytes on Linux, a `.text` of 299,718 on x64. Its text beside the
code is not: 227,777 on Linux against 129,880 on x64 (`.rdata` 102,860, `.pdata` 26,556,
`.rsrc` 464). Of the move from 1.30 (by the logarithm of the ratio), zenoh-pico's smaller text
is 66% on x64 and 91% on x86, and wz's larger text 34% and 9%. By function bytes the Linux ratio
is 2.00 already. Which sections hold zenoh-pico's 98K more on Linux is unread (its section table).
The verdict of every row stays its own system's D1: this changes no row's criterion, only where
its distance comes from.

wz's x64 text, +78,716 over Linux [measured]:

| cause | bytes | correction |
|---|---:|---|
| unwind tables (`.pdata` 16,212, `.xdata` about 5,660), which the x64 ABI requires; both Linux sides discard theirs, both Windows sides keep them | 21,872 | none: the ABI's, and zenoh-pico pays more of it |
| code of the Windows host alone (the posted reads, the host layer, `wz-msvc-runtime`), against 8,518 of the POSIX host alone | 36,164 | the three rows below |
| the performance counter's scaling, inlined at 29 readers of the clock | 9,010 | each clock one body out of line on every host [estimate -8.0K to -8.8K] |
| core's float reader, where a POSIX host reads with the C library's `strtod` | 4,957 | the system C runtime's `strtod` on Windows [estimate -4.5K to -4.9K] |
| the AVX2 tier of the memory functions and its detection | 4,868 | none: kept, as the SSE2 path alone is slower (below) |
| the Win64 ABI's prologues (`xmm6`-`xmm15`, `rsi`, `rdi` saved) | at most 7,615 | none: the ABI's |
| `int3` between functions (16-byte alignment) | 14,242 | none; Linux aligns too, unread there |

Measured as none or near none: the panic and format machinery, `/GS` (Rust emits none), the stack
probe (2 calls), the C runtime (none linked), and the build settings (one `capi-nostd` profile on
both systems: fat LTO, one codegen unit, `opt-level` 3, `panic = "abort"`).

On x86 wz's code shrinks 1.4% from x64 where zenoh-pico's shrinks 14.4%: the spills of eight
registers (+35.4K of stack moves) and 64-bit values in pairs, with 201 calls of the 64-bit division
helper, most of them time conversions, which the clock correction takes some of.

The two corrections together are about 13K of the x64 text, 1.784 to about 1.753; the Windows
rows otherwise close by section 6's structural work, as the Linux one does.

The AVX2 tier stays because removing it was measured before it was applied: the two paths timed in
turn in one binary, the median of 21 rounds, aligned and misaligned, the SSE2 path alone ran at a
fraction of the AVX2 path's throughput from 256 B to 2 KiB (copies 0.61 to 0.91 but one misaligned
256 B copy at 1.10, compares 0.51 to 0.99, fills 0.52 to 0.94) and for compares to 8 KiB (0.61 to
0.91), and level with it at 4 MiB [measured, Linux host; the Windows reading is pending]. Where the
SSE2 path is ahead (fills of 4 to 8 KiB, 1.06 to 1.24) is a threshold of the AVX2 path, not its
existence.

## 8. The order the table picks

By the bytes over zenoh-pico that a replacement reaches: the read path (S4, +45,827) and the send
path (put, query and get, S6, `(w)`: +49,585) first, then multicast (+26,253), S1 (+19,391) and
S3 (+18,759); then the doors, the driver and the codec. The remnants already designed are small
against the need: S1 (a) and (b), -1,000 to -2,000, and S4's read of a place once per look,
-100 to -300 [estimate], under 1.3% of the Linux need together; S1's goes before S4's by bytes,
and each is best taken inside its structural lane.

## 9. The count again

The commands give section 3 (by area) and section 4 (by cell) from a log of the same gate:

```sh
python3 scripts/lib/size_form_share.py --log LOG --case pico-api-coop-nostd \
  --cell 'D1 doors that compose=^z_(open|close|declare_\w+|undeclare_\w+|publisher_declare_\w+)$|::(declare_subscriber_with|open_request|store_canonized|declare_on_filter|declare_up_to|session_publish)($|::)|DeclaredKeyexpr' \
  --cell '(w) lock form beside the read task=RoomTable|WaitingOnSet|legs_unheld|OwedAnswers' \
  --cell 'put path=^z_(put|publisher_put)$|::(put_on_faces|put_on_links|put_legs|decide_put|write_leg|hold_leg|write_plan|send_as|session_put)($|::)|^_z_(write|send_n_msg|transport_tx_send_n_msg|unicast_send_n_msg|multicast_send_n_msg)$' \
  --cell '(x) query and get=::(get_on|send_answers_owed|hand_ended_gets|retire_gets_by|make_get_call|send_owed_before)($|::)|Replying|GetSend|^_z_(query|trigger_queryables|trigger_query_reply\w*|send_reply|session_deliver_reply\w*)$|^z_(get|query_reply\w*|querier_get)$' \
  --cell 'S1 declaration=::(un)?declare_\w+($|::)|::(tell_faces|tell_declaration|name_key|unwatch\w*|keep_write_filter\w*|write_filter_active|remove_row|admit_key|admit_listener|put_listener|release_keyexpr|let_go_of_keyexpr|filter_interest|declared_value)($|::)|^_z_(un)?declare\w*|^_z_(un)?register_\w+|^_z_write_filter\w*|^_z_matching_listener\w*|^_z_interest_send_decl\w*' \
  --cell 'S6 declarations replayed to a new face=told_of|replay::|Replays|^_z_interest_(push_declarations_to_peer|replay_declare)$' \
  --cell '(x) multicast groups=::(group_look|next_group_member|step_group)($|::)|GroupNotes|GroupStep|answer_member' \
  --cell 'S4 read=::(session_turn|pump|call_pinned|pin_walk|walk|rec|hand_lent_push_held|event|drive_link|link_turn|row_turn|look|link_wait|deliver\w*|hand_row_by_row|hand_over|dispatch_\w+|process_event|walk_lent|read_matching)($|::)|^_z_handle_network_message|^_z_trigger_\w+|^_z_unicast_handle\w*|^_zp_unicast_read\w*|RecordsLent|DirectSink|LinkRx' \
  --cell '(w) lock form beside the read task@owner=^wz_capi_coop::engine::(plan|owed|room_wait|seat|hold|leader_seat)(::|$)' \
  --cell 'R2 dial, faces, supervisor=::(begin_initiator_for|place_link_session|dial_step|begin_dial|answer_on)($|::)|dial::begin|LinkPlace>::stream|LinkSupervisor|^_z_(open_link|udp_unicast_open|tcp_open|new_transport\w*)$' \
  --cell 'S3 open and close=::(lend_session|assemble|open_links|end_links|close|session_init_params|session_zid)($|::)|^_z_open$|^_z_close$|^_z_client_reopen\w*' \
  --cell 'S5 extension admission=ext_admit|judge_entries|Judge|^_z_msg_ext_\w*' \
  --cell 'R2 dial, faces, supervisor@owner=^wz_runtime_coop::(faces|ip_stack|dial|transport::state)(::|$)|^src/transport/(manager|peer)\.c$' \
  --cell 'R1 link layers@owner=^wz_runtime_coop::(stream_link|udp_link|link_storage|link_cells|session_drive|link_region|link_body|erased_socket|once_rows|pump_rows)(::|$)|^src/link/(link|endpoint|unicast/\w+|config/\w+)\.c$|^src/link/transport/common/|^include/zenoh-pico/link/' \
  --cell 'R3 shared cells@owner=^wz_runtime_coop::kept(::|$)' \
  --cell 'R4 executor and locks@owner=executor|^wz_host_sync|^wz_runtime_coop::(cs|sync|time|timer|threads|ticker)(::|$)|runtime_cell|^portable_atomic|^src/runtime/|^include/zenoh-pico/runtime/|^src/system/(unix/system|common/platform)\.c$|^include/zenoh-pico/utils/sleep\.h$' \
  --cell 'R5 posix sockets@owner=^wz_runtime_posix::(net|stream|resolve)(::|$)|^wz_runtime_posix$|^src/link/transport/(tcp|udp)/(tcp|udp)_posix\.c$|^src/system/unix/network\.c$|^src/link/transport/(tcp|udp)/address\.c$' \
  --cell 'S2 row tables@owner=::(slot_map|key_arena|id_map|row_pool)(::|$)|bounded::placed_rows|^src/collections/(list|intmap|hashmap|vec|sortedmap)\.c$|^include/zenoh-pico/collections/(intmap|list|vec|hashmap|internal/hashmap_template_internal|static_vector_template)\.h$' \
  --cell 'D2 object families and boundary@owner=^wz_capi_pico::(abi|object_slot|ffi|process_pool|handlers|callbacks)(::|$)|^include/zenoh-pico/api/olv_macros\.h$' \
  --cell 'D3 bytes and serialization@owner=^wz_capi_pico::(bytes|serde|encoding)(::|$)|byte_cells|^src/api/(serialization|encoding)\.c$|^src/collections/(bytes|arc_slice|slice)\.c$|^include/zenoh-pico/collections/(bytes|arc_slice|slice)\.h$' \
  --cell '(x) advanced plane@owner=^wz_ext_pubsub|advanced|time_range|last_timestamp|ntp64|^src/collections/(advanced_cache|lru_cache)\.c$' \
  --cell '(x) multicast groups@owner=multicast|group|::join\b|member|datagram_peer|^wz_session_mcu|join_decode' \
  --cell '(x) admin space, connectivity, scouting@owner=admin_space|connectivity|::told|scout|hello|json_encoder|link_events|transport_events|face_stats' \
  --cell '(x) codec@owner=^wz_codecs|^sce_forge_runtime|lent_(control|response|request|push|layout)|network_message|inbound|ext_(view|chain|header|entry)|frame_encode|handshake_encode|tx_buf::encode|init_body|^src/protocol/|^include/zenoh-pico/protocol/' \
  --cell '(x) query and get@owner=quer|get_legs|reply|^wz_capi_pico::get|selector_params|^src/net/(query|reply)\.c$|^include/zenoh-pico/net/(query|reply)\.h$' \
  --cell '(x) keyexpr@owner=keyexpr|named_key|^src/session/resource\.c$' \
  --cell '(x) text and configuration@owner=text_out|address_text|locator|interfaces|endpoint|zid|credential_identity|config|string_array|^core::net|ascii_split|^src/utils/(string|query_params|uuid)\.c$|^src/collections/string\.c$|^include/zenoh-pico/(collections|utils)/string\.h$|^src/net/config\.c$' \
  --cell '(x) transport@owner=session_actions|transport|link_life|unicast|reassembly|chain_staging|\bsn\b|session_init|session_timeouts|lease|tx_ring|tx_deadline|driver_loop|due_word|session_fsm|^sce_rust_runtime|^wz_session_core::(link|drive|face_rejoin|face_read)(::|$)|^src/transport/' \
  --cell '(x) language and collections@owner=^core|^alloc|heapless|bounded|^compiler_builtins|^sce_portable_bytes|^src/collections/|^include/zenoh-pico/collections/|^allocator/|^include/zenoh-pico/utils/|^src/utils/|wz_heap' \
  --cell '(x) the rest of the doors@owner=^wz_capi_pico|^src/api/|^include/zenoh-pico/api/' \
  --cell '(x) the rest of the sessions@owner=^wz_capi_coop|^wz_session_core|^wz_capi_port|^wz_session_control|^src/(session|net)/|^include/zenoh-pico/(session|net)/' \
  --json
```

Without `--case` it reads every case the log holds. `--selftest` checks the identity of a
generic function, the reading of the log, the copies and the cells.

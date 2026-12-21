# The API twin's excess sorted into cost, contract and debt, 2026-12-03

The image `pico-api-coop-nostd` on main `7e1cd6bf3e`: wz 586,465 B, zenoh-pico 281,808 B, 2.08
times, one host. The question: which of the 304,657 B excess is a just cost, which a contract
stronger than the preset's, which structural debt; how much the lanes then running close, and what
no lane holds. No code was changed and no gate, CI layer or workspace build was run; the figures are
the size ledger's explain report, `nm`, `objdump` and `readelf` of that tree's images and the
lane designs' rows. Each figure is marked [measured] or [estimated]. The lanes' state it records
is of 2026-12-03; their state now is the register's (`deploy/size_register.toml`).

## 0. Findings

1. **Over 90% of the excess is (C) structural debt.** (A) just cost is about 10 to 16 KB, (B)
   contracts to turn off 12.5 to 19.7 KB, (C) about 270 to 282 KB; counted against zenoh-pico's
   reachable functions alone, (C) grows by 17.4 KB. [measured and estimated, section 2]
2. **"zenoh-pico pays it in libc" explains about 1.6 KB.** Both libraries import pthread,
   getaddrinfo, getifaddrs, inet_pton and inet_ntop, strtod, strftime and getrandom; zenoh-pico
   alone imports snprintf, strtol and strtoul, ctype, strsep and select. [measured, 4.1]
3. **No running lane had landed on main.** By Change-Id: D1 0/25, D4 0/19, D8 0/11, D9 0/21, PO
   1/153, D2 0/5, U1 0/158; D7 had 113 of 137 not landed. [measured, 7.1]
4. **The lanes' tips together measured -59.8 KB, 86% of it D7's (-51.5 KB).** D9's tip was 4.5 KB
   above its base. [measured, 7.2]
5. **D1's summed step estimates (-23 to -40 KB) fall short of its own acceptance (twin -45 KB or
   more);** measured so far -1.7 KB. [measured and designs, 7.3]
6. **Every running lane at its design's estimate leaves 435 to 476 KB, 1.54 to 1.69 times
   zenoh-pico (1.65 to 1.80 times zenoh-pico's best);** D2 and D3 resumed, 365 to 438 KB, 1.30 to
   1.55 times. [estimated, section 8]
7. **The jobs above parity after every lane:** session +57 to 88 KB, codec +16.4, links +13.9,
   system +7.7 to 10.7, doors +1.8 to 13.7, text +6.0, scouting +5.8, tasks +1.9 to 6.6, advanced
   +3.0 to 4.7, heap +2.7 to 3.2 (B), unicast +2.4 to 3.1, machines +1.4; the lanes to close them
   are section 9's. [estimated]

## 1. The ruler and the rule of the three columns

- The ruler is the old one: function bytes by line table into areas, areas into the ledger's jobs
  (`deploy/size_ledger.json` `jobs`, whose order matters). zenoh-pico is `6a881c21dad1` built
  with every symbol exported, its picolibc malloc closure (1,521 B) added as heap. Every api feature
  build of zenoh-pico has the same function bytes, 280,287 B in 2,224 symbols. [measured, nm]
- A preset's contract is the contract of what it stands in for; a stronger guarantee is a switch,
  off in the zenoh-pico preset. The undeclare's join is zenoh-pico's own contract; the preset's
  guarantee census names G1 to G5 as the stated exceptions. The 2026-12-02 ruling (item 5) counts
  the no-heap cells as form excess against a like-for-like case.
- **(A) just:** work inside the preset's contract that zenoh-pico pays elsewhere (libc).
  **(B) stronger contract:** a guarantee above the contract, to be off in the preset.
  **(C) structural debt:** the same work in another structure; all that (A) and (B) leave.

## 2. Totals

| column | bytes | reading |
|---|---:|---|
| excess (old ruler) | 304,657 | 586,465 - 281,808 [measured] |
| (A) in the jobs | 6,228-9,328 | section 4 [measured] |
| (A) the image's Rust residue after D8 | about 4,000-6,500 | 4.3 [estimated] |
| **(A)** | **about 10,000-16,000** | |
| **(B)** | **12,518-19,658** | section 5 [measured] |
| **(C)** | **about 270,000-282,000** | the rest |
| to (C): zenoh-pico's unreachable functions | 17,445 | 2.1 [measured, upper bound] |
| outside the job table: `.rodata` and `.data.rel.ro` | about 19,000 | wz 12,148 + 12,800, zenoh-pico 5,648 + 96 [measured, readelf] |

**2.1 zenoh-pico at its best.** From the exports (`z_`, `zp_`, `ze_`, `zc_`) along direct
calls, `@plt` names and GLOB_DAT and JUMP_SLOT relocations: 262,842 B reachable, 17,445 B (6.2%)
not, by job collections 7,754, codec 2,802, text 1,548, session 1,516, tasks 1,390, unicast 1,216,
multicast 662, keyexpr 309, system 116, connectivity 105, links 27. Counted without LTO, so an
upper bound of what zenoh-pico's best build drops: with its heap about 264,363 B, ratio 2.218.
In loaded bytes wz reads 680,098 against zenoh-pico's 517,447 (1.31), but about 210 KB of
zenoh-pico's is its dynamic symbol table and PLT, so that ratio stands in for no function
comparison. [measured, readelf]

## 3. The three columns by job (B)

| job | wz | zenoh-pico | best (est.) | excess | (A) | (B) | (C) |
|---|---:|---:|---:|---:|---:|---:|---:|
| session | 188,069 | 54,576 | 53,060 | +133,493 | 0 | 6,691-13,831 | 119,662-126,802 |
| tasks | 25,345 | 10,534 | 9,144 | +14,811 | 0 | 0 | 14,811 |
| unicast | 22,894 | 17,268 | 16,052 | +5,626 | 0 | 0 | 5,626 |
| multicast | 52,140 | 10,598 | 9,936 | +41,542 | 0 | 0 | 41,542 |
| links | 18,498 | 6,712 | 6,685 | +11,786 | 0 | 0 | 11,786 |
| codec | 63,444 | 36,890 | 34,088 | +26,554 | 0 | 0 | 26,554 |
| doors | 50,490 | 26,222 | 26,222 | +24,268 | 4,650-7,750 | 0 | 16,518-19,618 |
| advanced | 42,357 | 29,361 | 29,361 | +12,996 | 0 | 0 | 12,996 |
| connectivity | 7,173 | 10,324 | 10,219 | -3,151 | 0 | 0 | -3,151 |
| scouting | 9,099 | 3,197 | 3,197 | +5,902 | 0 | 0 | 5,902 |
| keyexpr | 11,479 | 14,439 | 14,130 | -2,960 | 0 | 0 | -2,960 |
| text | 17,603 | 10,041 | 8,493 | +7,562 | 642 | 0 | 6,920 |
| system | 25,630 | 4,403 | 4,287 | +21,227 | 936 | 0 | 20,291 |
| collections | 44,815 | 45,722 | 37,968 | -907 | 0 | 1,648 | -2,555 |
| heap | 5,700 | 1,521 | 1,521 | +4,179 | 0 | 4,179 | 0 |
| machines | 1,588 | 0 | 0 | +1,588 | 0 | 0 | 1,588 |
| other | 141 | 0 | 0 | +141 | 0 | 0 | 141 |
| total | 586,465 | 281,808 | 264,363 | +304,657 | 6,228-9,328 | 12,518-19,658 | 275,671-285,911 |

Session alone is 44% of the excess; then multicast, codec, doors and system. Five jobs have an (A)
or a (B); every other job's excess is (C). Collections, keyexpr and connectivity are already under
zenoh-pico; collections turns +6.8 KB against zenoh-pico's best.

## 4. (A): the just costs

**4.1 What each imports** (`nm -D -u`). Both: pthread mutexes and conditions,
`pthread_create`, `inet_pton`, `inet_ntop`, `strtod`, `strftime`, `getaddrinfo`,
`getifaddrs`, `getrandom`. zenoh-pico alone: `__snprintf_chk`, `strtol`, `strtoul`,
`__ctype_b_loc`, `strsep`, `select`. So libc explains wz's own decimal and hexadecimal output
and its string splitting (text 642 B); synchronisation is pthread on both sides, and only the share
of wz's lock bodies that matches zenoh-pico's `system/unix/system.c` wrappers (936 B) is (A).

**4.2 In the jobs:** system 936 (`wz_host_sync`'s RawLock, RawCondvar and futex bodies, the work
of `_z_mutex_*` and `_z_condvar_*`); text 642 (`text_out::decimal` 156, `hexadecimal` 204,
the `write_str` implementations, which zenoh-pico does with snprintf); doors 4,650-7,750 (the
guarantee census's G1 and G2 4,000-7,000, G3 about 500, G4 about 150, G5 under 100).

**4.3 The image's Rust residue.** D8 (`docs/design/d8-rust-residue.md` section 3) aims to take
at least 7,500 B of the language runtime's classes; the floor left (panic paths, formatting, drop
glue) is about 4 to 6.5 KB, the just share of Rust against C. Inlined language runtime by area,
wz against zenoh-pico: sessions 83,631 against 62, doors 33,257, driver 24,106, codec 14,056,
transport 9,717, language 7,401, heap 2,489, keyexpr 1,343; about 176 KB against 2.8 KB. Above the
floor it is the form of values and generics, (C).

## 5. (B): the stronger contracts

| | contract | job | bytes | reading |
|---|---|---|---:|---|
| B1 | a group beside unicast (the engine's functions joining the two families) | session | 6,328-10,248 | low: the strict count of `docs/size/readings/whole-image-2026-12-02.md` 8.2; high: `group_turn` 6,002, its closure 992, `step_group` 990, `put_on_group_rows` 780, `try_group_leg` 381, `upkeep_group` 1,103 [measured] |
| B2 | reads from other threads (each face's read slot, `held_elsewhere`, `link_wait`) | session | 363-3,583 | the same reading; `link_wait`'s body is 5,937 B [measured] |
| B3 | the no-heap cells | heap | 4,179 | the heap job's whole excess, ruling item 5 [measured] |
| B4 | generation-checked handles | collections | 1,648 | the same reading; not in the census, so the owner's ruling is wanted [measured] |
| | **total** | | **12,518-19,658** | |

B1's wide count (14,456 B with the group engine) is mostly the group rebuilt in another structure,
so only the strict share is (B). B2 is (B) by ruling, but most of D1.5's -10 to -20 KB is the form
(the per-face read columns), (C). The undeclare's join (1,244 B) and per-member declaration scope
(883 B) are zenoh-pico's own contracts and not (B).

## 6. (C) by job

| job | (C) | wz's largest owners | zenoh-pico's same work |
|---|---:|---|---|
| session | 119.7-126.8 KB | `wz_capi_coop::engine` 46,930; `engine::direct` 27,476; `session_tables` 18,251; `face` 5,994; `engine::registry` 5,295; `face_table` 4,840; `arena` 3,744; bodies `declare_row` 9,658, `pump` 8,766, `deliver` 6,260, `get_on` 5,785, unattributed 31,016 | `primitives.c` 6,413; `interest.c` 5,537; `session.c` 4,611; largest body `_z_trigger_queryables` 2,052 |
| multicast | 41.5 KB | `engine::group` 16,065; `wz_runtime_posix::multicast` 7,637; `multicast_dispatch` 7,636; `multicast_rx` 3,410; `multicast_tx` 3,266; bodies `GroupStep::step` 9,453, `TransportState::open_group` 6,952 | `multicast/rx.c` 3,189; `udp_multicast_posix.c` 3,188; largest body `_z_multicast_handle_transport_message` 2,653 |
| codec | 26.6 KB | `ext_admit` 5,811; `sce_forge_runtime::reader` 3,773; `lent_layout` 3,465; `lent_control` 2,934; `sce_forge_runtime::bounded` 2,760; bodies `RequestWriter::write_layout` 4,148, `LentDeclaration::write_wire` 3,656 | `codec/message.c` 6,843; `codec/network.c` 5,343; largest body `_z_n_msg_copy` 1,296 |
| system | 20.3 KB | `wz_host_sync` 8,270; `os::no_std_host` 4,085; `wz_host_sync::in_place` 3,680; `runtime_cell` 2,028; `wz_runtime_coop::cs` 1,900; `portable_atomic` 1,196 | `system/unix/system.c` 2,655 |
| doors | 16.5-19.6 KB | `wz_capi_pico::pubsub` 6,531; `bytes` 6,035; `get` 5,346; `keyexpr` 4,662; `session` 4,586; `query` 4,496; body `get_door` 3,917 | `api.c` 21,857; `serialization.c` 4,886 |
| tasks | 14.8 KB | `wz_runtime_coop::faces` 11,437; `drive` 4,041; `transport::state` 2,692; `driver_loop` 2,688; body `link_wait` 2,103 | `background_executor.c` 3,160; `executor.h` 2,537; `unicast/read.c` 2,223 |
| advanced | 13.0 KB | `advanced_subscriber::state` 9,117; `advanced_cache::ring` 8,080; `advanced_subscriber::host` 5,836; `wz_capi_pico::advanced` 4,810; bodies `declare_subscriber_state` 5,089, `walk_machine` 4,922 | `advanced_subscriber.c` 15,357; `advanced_publisher.c` 4,785 |
| links | 11.8 KB | `wz_runtime_posix::net` 4,916; `link_storage` 3,185; `stream_link` 2,490; `ip_stack` 1,455; bodies `pump_turn` 2,776, `IpLinks::begin_initiator` 1,889 | `tcp_posix.c` 1,562; `udp_posix.c` 1,497; `link.c` 1,468 |
| text | 6.9 KB | `text_out` 2,815; `interfaces` 2,568; `address_text` 2,351; `locator_grammar` 1,703; `config` 1,374; `endpoint` 1,280 | `endpoint.c` 3,154; `config.c` 1,641; `string.c` 1,511 |
| scouting | 5.9 KB | `wz_capi_pico::scout` 3,601; `scouting_host` 3,192; bodies `z_scout` 2,122, `window_hellos` 1,989 | `scout.c` 2,361 |
| unicast | 5.6 KB | `session_actions` 6,628; `transport_tx` 4,588; `reassembly_dispatch` 3,975; `link_life` 2,935; body `rejoin_fragment` 2,260 | `common/tx.c` 3,498; `transport.h` 2,578 |
| machines | 1.6 KB | `session_fsm_unicast` 784; `sce_rust_runtime::compiled` 605 | none: zenoh-pico keeps its machines inside its bodies |

(C) is not one cause: two layers over one table (the engine and the session core), the group
rebuilt beside the session, two codec paths over one layout, wz's own locks and cells.

## 7. The lanes as they stood

**7.1 Landed on main** (by Change-Id, at `7e1cd6bf3e`) [measured]: D1 0/25 (`docs/design/receive-one-reader.md` section 8, D1.2 -1 to -3, D1.3 -6 to -9, D1.5 -15 to -25, D1.6 -1 to -3 KB, acceptance twin -45 KB or more); D2 0/5, stopped (`docs/design/d2-multicast-one-transport.md` section 8, -27 to -43.7 KB); D3 not begun (`docs/design/d3-one-call-path.md`, D3-5 and D3-8 blocked, D3-10 waits for D1.6); D4 0/19 (`docs/design/declarations-sent-once.md`, -4 to -10 KB); D7 24/137 (`docs/design/d7-one-body-helpers.md`, .text -20,096 and -3,296, the SCE interpreter request); D8 0/11 (at least 7,500); D9 0/21 (`docs/design/entity-relation.md`, -8.7 to -14.5 KB, floor -5.8 KB); PO (D5) 1/153 (`docs/design/session-laid-out-by-build.md`, floors -13 KB, D5.6 measured +254); U1 0/158 (`docs/design/u1-one-session-core.md`, -51 to -81 KB, K3 and K4 stopped).

**7.2 Measured at each lane's tip** (tip less base, twin, B) [measured]:

| lane | total | session | tasks | unicast | multicast | links | codec | doors | advanced | system | collections |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| D7 against main | -51,528 | -16,761 | -822 | -682 | -10,863 | -350 | -9,029 | 400 | -793 | -6,922 | -1,746 |
| D1 | -1,675 | -16 | 274 | -96 | -25 | -75 | 5 | -60 | 0 | -1,377 | -261 |
| D2 (stopped) | -2,907 | -1,334 | -589 | 21 | -784 | -12 | 131 | -29 | 0 | 66 | -404 |
| D4 | -2,577 | -1,439 | -252 | -70 | 78 | -60 | -77 | 0 | 0 | -9 | -744 |
| D8 | -5,168 | -149 | -66 | -93 | -1,055 | -28 | 32 | 11 | -1,586 | -246 | -1,823 |
| D9 | +4,545 | 2,164 | 33 | 34 | 380 | 1 | 85 | -6 | -48 | -158 | 3,367 |
| PO (D5) | -8,650 | 6,928 | -380 | -1,009 | -6,020 | 2,641 | -1,273 | 293 | -4,684 | -1,151 | -3,709 |
| U1 against main | -3,382 | 7,437 | -1,018 | -601 | -3,792 | 2,609 | -1,171 | -66 | -3,619 | 1,410 | -4,339 |

The client's same differences: D7 -3,632, D4 -650, D8 -452, D1 -276, U1 -164, D2 -8, PO +851,
D9 +5,389. PO and U1 are one lineage and move bytes into links and session while they shrink
multicast, advanced and collections.

**7.3 D1's gap.** Its steps sum to -23 to -40 KB against its acceptance of -45 KB; the 5 to 22 KB
between was given to no step.

## 8. After the lanes (estimated)

The measured sum (D7, D1, D4, D8, D9, U1 at their tips, -59,785 B, overlaps not removed) and each
design's remaining estimate spread over the jobs its owners lie in:

| job | wz | measured | still estimated | after | zenoh-pico | gap | D2 and D3 resumed | gap then |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| session | 188,069 | -8,764 | -50.9 to -28.2 KB | 128.5-151.1 KB | 54.6 | +73.9-96.5 | -16.9 to -9.0 | +57.0-87.5 |
| tasks | 25,345 | -1,851 | -7.0 to -4.0 | 16.5-19.5 | 10.5 | +6.0-9.0 | -4.1 to -2.4 | +1.9-6.6 |
| unicast | 22,894 | -1,508 | -1.8 to -1.0 | 19.6-20.4 | 17.3 | +2.4-3.1 | 0 | +2.4-3.1 |
| multicast | 52,140 | -15,277 | -6.1 to -3.1 | 30.8-33.8 | 10.6 | +20.2-23.2 | -28.7 to -16.8 | -8.5-6.4 |
| links | 18,498 | +2,097 | 0 | 20.6 | 6.7 | +13.9 | 0 | +13.9 |
| codec | 63,444 | -10,155 | 0 | 53.3 | 36.9 | +16.4 | 0 | +16.4 |
| doors | 50,490 | +279 | -2.4 to -1.1 | 48.4-49.7 | 26.2 | +22.1-23.5 | -20.3 to -9.8 | +1.8-13.7 |
| advanced | 42,357 | -6,046 | -4.0 to -2.3 | 32.3-34.1 | 29.4 | +3.0-4.7 | 0 | +3.0-4.7 |
| scouting | 9,099 | -56 | 0 | 9.0 | 3.2 | +5.8 | 0 | +5.8 |
| text | 17,603 | -1,566 | 0 | 16.0 | 10.0 | +6.0 | 0 | +6.0 |
| system | 25,630 | -7,302 | -6.2 to -3.2 | 12.1-15.1 | 4.4 | +7.7-10.7 | 0 | +7.7-10.7 |
| collections | 44,815 | -5,546 | -11.3 to -6.9 | 27.9-32.4 | 45.7 | -17.8 to -13.4 | 0 | -17.8 to -13.4 |
| heap | 5,700 | -552 | -0.9 to -0.4 | 4.2-4.7 | 1.5 | +2.7-3.2 | 0 | +2.7-3.2 |
| total | 586,465 | -59,785 | -91.5 to -50.8 | 435.2-475.9 | 281.8 | +153.4-194.1 | -70.0 to -38.0 | +83.4-156.1 |

Overlaps between lanes (PO and U1, D1 and D3-10, D4 and D9's declaration rows) were not removed:
both ranges lean optimistic.

## 9. What stays above parity, and the lanes to close it

| job | gap after every lane | why it stays | lane | target |
|---|---:|---|---|---:|
| session | +57-88 KB | 83.6 KB of inlined standard code in sessions (zenoh-pico 62 B); the engine and the session core handle one table in two layers; no running lane changed the values' form | the value records (`docs/size/steps/s11-value-records.md`); U1's K3 and K4 face rows resumed | -15 to -25 KB; -8 to -12 KB |
| get and query | inside session | the get and query paths 36.4 KB against about 8 KB | D3-4 and D3-5 unblocked, U2 | -15 to -25 KB |
| codec | +16.4 KB | the write and the read lay one layout out twice; `ext_admit` per extension | D7's SCE interpreter and one admission | -16 KB |
| links | +13.9 KB | the open link set and the IP stack split over three runtimes | U3, the closed link set | -10 to -14 KB |
| system | +7.7-10.7 KB | wz's own locks and cells beside pthread | D6, one lock | -7 to -10 KB |
| doors | +1.8-13.7 KB | (A) G1 to G5 stays; the rest is D3's blocked steps | D3 unblocked | (A) alone |
| text | +6.0 KB | address text, locator grammar and the interface walk apart | one locator grammar (with U3) | -4 to -6 KB |
| scouting | +5.8 KB | `z_scout`, `window_hellos` and `scouting_host` against one `scout.c`; no lane | a lane: the hello window one scouting machine | -5 to -6 KB |
| tasks | +1.9-6.6 KB | each face's timers and read in `wz_runtime_coop::faces` | D1.5c, one timer | -2 to -7 KB |
| advanced | +3.0-4.7 KB | `advanced_cache::ring` and the machine's walk against one handler | inside U1 | -3 to -5 KB |
| heap | +2.7-3.2 KB | (B) the no-heap cells, a contract question | D5.0's on-use twin ruling | -2.7 KB |
| unicast | +2.4-3.1 KB | `rejoin_fragment` and `session_actions` | inside D1 | -2 to -3 KB |
| machines | +1.4 KB | the generated machines' bodies | none: offset by other jobs | 0 |

The targets sum to about -85 to -125 KB, which would leave 240 to 353 KB, 0.85 to 1.25 times
zenoh-pico, overlaps not removed. [estimated]

## 10. Weaknesses

The 2026-12-02 ruler was not applied (in loaded bytes `.rodata` and `.data.rel.ro`, about 19 KB,
add to the excess); zenoh-pico's best is estimated by reach without LTO (what LTO removes is at most
17,445 B); 74,835 B of the image are given to no body, so (C)'s owners are that uncertain; the lane
sums are an upper bound of the fall; the spread of section 8 is a judgment; B4 is this reading's
class, not an owner's ruling; the client (186,416 against 172,021, 1.084) is not divided.

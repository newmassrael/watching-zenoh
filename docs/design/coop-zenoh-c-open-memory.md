# Open memory of the cooperative engine's zenoh-c peer on the host

Status: in progress, 2026-12-07.

S1 and S1b are adopted and landed (steps C1 to C4, section 6); measured after them in one
process on 2026-12-07 (section 8), the parity run's cell (C5) pending. Drafted 2026-12-06 on branch
`coopmem-1206`. Goal set by the owner on 2026-12-06:
the cooperative engine wins every cell against the tokio engine, and a structure that ends at a tie
is not adopted. For the resident set of the round-trip cell the target is below the tokio arm's
12,268 KiB.

## 1. Readings

The run: `scripts/pico-compare.sh parity c-engines` on the Linux bench host, run
`host-c-engines-20261206T130358-26`, step `rtt`. `rss_kib_rtt` is the peak resident set of
`z_pong` (a peer that listens) plus that of `z_ping` (a peer that dials it), each its own
process (`scripts/host-bench/parity.py:446-465`), both built from `wz-capi-c` with
`--no-default-features --features <engine>,peer,interest-answer` and zenoh-c's configure words:

| arm | `rss_kib_rtt` |
|---|---:|
| W, cooperative engine (`os-host`) | 160,788 |
| P, tokio engine (`engine-tokio`) | 12,268 |

Two measurements were added on this branch to read the difference, both ignored tests read with
`--ignored --nocapture` (commands in section 7):

- `wz-capi-coop`, `tests::peer_open_memory`: the arena of a peer of zenoh's document
  (`{ mode: "peer", scouting: { multicast: { enabled: false } } }`), made into the engine's config
  by the same factory the zenoh-c ABI uses (`OpenPlan::resolve::<CoopBuild>`,
  `PlannedOpen::of`), row by row as the engine plans it (`tests::arena::plan_over`); then the
  resident set an open of it adds over the allocator and over the system's fresh pages, and, over
  fresh pages, which pages of the block the open wrote (`mincore`).
- `wz-capi-c`, `tests/system/peer_open_resident.rs`: a listening and a dialling peer opened through
  `z_open` in one process, the resident set after each step and what each kind of mapping holds.

Readings on this host (debug test builds, 2026-12-06):

| step (`peer_open_resident`) | VmRSS KiB | threads |
|---|---:|---:|
| before any open | 4,388 | 2 |
| the listener open | 85,896 | 5 |
| the dialer open, linked, a second on | 165,936 | 8 |
| both closed | 7,820 | 2 |

With both open: two anonymous mappings of 85,052 and 85,044 KiB hold 78,700 and 78,652 KiB
resident (the two sessions' image blocks, each the head and the arena); every other anonymous
mapping together holds 1,452 KiB (four 8 MiB thread stacks at 264 KiB each among them), the heap 56
KiB, mapped files 7,132 KiB.

| open (`peer_open_memory`, the listening peer) | arena B | VmRSS added KiB | block written KiB |
|---|---:|---:|---:|
| over the allocator (`AllocatorMemory`, what the zenoh-c ABI uses) | 86,232,688 | 78,108 | (whole tables) |
| over fresh pages (`wz_host_sync::pages`, what the pico ABI uses) | 86,232,688 | 3,120 | 116 |

The same plan, the same open: 75 MiB of difference is the memory the arena is reserved from.

## 2. The ledger of one peer's arena

The plan of the listening peer at the zenoh-c preset's limits (`os-host` takes
`wz-session-core/limits-zenoh`, `crates/wz-capi-c/Cargo.toml:160-168`). Offsets are the plan's
running sum of spans; the dialling peer's plan is the same within 8,592 B (one face fewer, one dial
text more).

Inputs, each read by the plan from the session's limits:

- `links` = `MAX_FACES` + `MAX_ACCEPT_PENDING` = 1,000 + 100 = **1,100**
  (`LINK_BASIS`, `crates/wz-capi-coop/src/arena.rs:1406`; `admitted_faces` `:3375`,
  `admitted_handshakes` `:3401`; build values `crates/wz-session-core/src/caps_generated.rs:143-144`;
  `deploy/wz-config.toml:5224`, `:5257`).
- `batch` = zenoh's `transport/link/tx/batch_size` default, **65,535**
  (`crates/wz-open-plan/src/node_defaults.rs:65`, read at `open_plan.rs:1411-1413`), held under
  `PICO_UNICAST_BATCH_BYTES` = 65,535 in a zenoh build (`caps_generated.rs:237-240`) by
  `link_capacity` (`arena.rs`), which holds each link's buffers at the larger of it and the
  handshake's room (`LINK_HANDSHAKE_BYTES`).
- `RX_POOL_BUFFERS` = 4, `TX_POOL_SLOTS` = 4 (`caps_generated.rs:145-146`), each held to the links
  by `pooled_buffers` (`arena.rs:2998`), since a listening build shares them
  (`LINKS_SHARE_POOLS`, `:2944`).

| offset | row | formula | count x entry | bytes | written at the open over the allocator |
|---:|---|---|---:|---:|---|
| 0 | endpoint texts | one text per endpoint | 1 x 80 | 80 | yes (zeroed span) |
| 80 | link receive flags + buffers + heads | min(RX_POOL_BUFFERS, links) x stride(batch) | 4 x 65,536 | 262,212 | yes (`cell_spans`) |
| 262,304 | link transmit flags + slots | min(TX_POOL_SLOTS, links) x batch | 4 x 65,535 | 262,144 | yes (`cell_spans`) |
| 524,464 | link places + **link reserve slots** | links x batch (`arena.rs:2222`) | 1,100 x 65,535 | **72,089,600** | **yes (`cell_spans`)** |

Since LK2-U (`docs/design/link-tx-ring.md`) the transmit flags and slots row is gone with its limit
`TX_POOL_SLOTS`, and the places row is each link's transmit ring of one batch (links x batch).
| 72,614,080 | peer tables | faces x set_peer_bytes | 1,000 x 272 | 272,000 | yes |
| 72,886,080 | peer alias pool | `pool_rows` (`arena.rs:3194`) | 1 x 512,048 | 512,048 | yes |
| 73,398,128 | peer declaration pools | `pool_rows`, `SESSION_MAX_REMOTE_DECLS` = 16,016 (`caps_generated.rs:152`) | 1 x 2,688,240 | 2,688,240 | yes |
| 76,086,368 | peer interest pool | `pool_rows` | 1 x 768,048 | 768,048 | yes |
| 76,854,416 | peer row directory | | 1 x 112 | 112 | yes |
| 76,854,528 | link cell flags + cells | links x LINK_CELL_BYTES (`lay_cells`, `:2787`) | 1,100 x 640 | 705,104 | yes (`cell_spans`) |
| 77,559,632 | link rooms, runtime state | | | 384 | yes |
| 77,560,016 | direct faces | (faces + 1) x row (`lay_direct_faces`, `:2843`) | 1,001 x 6,456 | 6,462,456 | partly |
| 84,022,480 | face rows | (faces + 1) x row (`lay_face_rows`, `:2869`) | 1,001 x 2,208 | 2,210,208 | partly |
| | **arena** | | | **86,232,688** | 78,700 KiB of the block resident |

Why the allocator's block is written: `AllocatorMemory` is not said to give zero
(`arena.rs:3846`, `reserves_zeroed` `false`), so the arena is laid over it with `Arena::over`
(`crates/wz-capi-coop/src/image.rs:317-330`) and every table of buffers is written zero as it is
lent, flags and bytes (`crates/wz-session-core/src/bounded.rs:4570-4574`), as is every zeroed span
(`:4446-4449`) and the image's head (`image.rs:96-98`). The zenoh-c ABI and the Rust API open
over it: `CoopEngine::open_with_key_ids` reserves from `&AllocatorMemory`
(`crates/wz-capi-coop/src/engine.rs:11046-11064`), called by `crates/wz-capi-c/src/session/coop_engine.rs:1406`
and `crates/wz-zenoh/src/api/session/coop_engine.rs:231`. The pico ABI opens over fresh pages
(`crates/wz-capi-pico/src/session.rs:3694`, `HostPages`, now `crates/wz-capi-coop/src/arena.rs`), whose block is
laid over as it lies (`Arena::over_zeroed`) and written only where a row is used.

Over fresh pages the open wrote 116 KiB of the 84,376 KiB block: 52 KiB of the image's head, the
first page of each of the four receive buffers (the head that counts a buffer's holders), single
pages in the peer pools (73.3 to 76.5 MB), 8 KiB of the link cells, 12 KiB of the direct faces.
Not one page of the reserve slots.

### 2.1 The 160,788 KiB, attributed

| part, per process | KiB | source |
|---|---:|---|
| the arena block's written pages | 78,700 | section 2; of them the link reserve slots 70,400, the peer pools 3,876, the direct faces and face rows up to 8,469, the rest under 1,300 |
| everything else: libraries, the read team's and lease task's stacks, heap | about 1,700 | 160,788 / 2 - 78,700 |
| **one process** | **about 80,400** | |
| **two processes (`z_ping` + `z_pong`)** | **160,788** | measured; 2 x 78,700 = 157,400 of it is the two arenas |

The in-process reading agrees: 165,936 - 4,388 = 161,548 KiB added for the two sessions, of which
157,352 is the two image blocks.

## 3. After the two lanes in flight

- `d4a5-1206` (`TX_POOL_SLOTS` spare slots beyond each link's place): changes no row of the plan.
  The place each link holds of its own is the `link places` + `link reserve slots` row already
  laid out (`arena.rs:2222`); the lane moves the rest of a frame the stream took in part into it
  (`TxRegion::settle`, `crates/wz-runtime-coop/src/link_region.rs` on that branch) and reads
  `TX_POOL_SLOTS` as the spare slots beside it. Arena: 86,232,688 B. Over the allocator: 78,700 KiB
  written, unchanged. Over fresh pages: a link's own slot is written once its stream takes a frame
  in part, one more batch for each such link.
- `facepool-1206` (one pool of receive buffers the links share): the pool and its provision are
  the program transport's links' (`app_link_table.rs`, `app_link.rs`;
  `SessionLinks::provision_links`, whose provided body takes nothing). The host's links
  (`PosixLinks`) take the provided body, so neither the plan nor the open of this peer changes.
  The host's receive buffers are already a pool of `RX_POOL_BUFFERS` (4 x 65,536).

Expected after both: **160,788 KiB, 13.1 times the tokio arm**. Neither lane moves the cell.

## 4. Structures, each with its predicted ratio to the tokio arm

Prediction basis: per process, what is not the arena (about 1,700 KiB, section 2.1) plus what the
open writes of the block over fresh pages (116 KiB) plus what the round trip writes after it, at
most both pools' first pages and one buffer each (rx 4 x 64, tx 4 x 64 KiB), one reserve slot
(64 KiB) and a few pages of the cells, faces and pools: at most 640 KiB. Two processes:
2 x (1,700 + 116) = 3,632 KiB at least, 2 x (1,700 + 116 + 640) = 4,912 KiB at most.

| | structure | rtt RSS predicted, two processes | / tokio 12,268 | verdict |
|---|---|---:|---:|---|
| S0 | as is, both lanes landed | 160,788 | 13.1 | loses |
| **S1** | **the arena from the system's fresh pages in every host ABI (`HostPages`)** | **3,632 to 4,912** | **0.30 to 0.40** | **adopt** |
| S1b | S1, the block told it takes no huge page (`MADV_NOHUGEPAGE`) | as S1 under any THP setting | 0.30 to 0.40 | adopt with S1 |
| S2 | each link's buffers and the face rows taken of the heap on first use | as S1 at best, plus allocator overhead | 0.30 to 0.45 | not adopted: no gain over S1, breaks no-heap-after-open |
| S3 | `alloc_zeroed` (`calloc`) in place of `AllocatorMemory` | as S1 for a block over glibc's mapping ceiling (32 MiB), up to S0 for one under it or a reused chunk | 0.30 to 13.1 | not adopted: the result depends on the block's size and the heap's history |
| S4 | fewer reserve slots (a place sized by the links open, not `MAX_FACES`) | as S1 | 0.30 to 0.40 | not an RSS structure: after S1 an unused slot is no resident page; kept for the virtual size and Windows' commit charge |

S1b is needed because S1's win rests on unwritten pages staying unmapped. With THP `always` the
kernel backs a written anonymous page with a 2 MiB page where it can: the written runs of section 2
fall in about five 2 MiB regions of the block, so S1 alone could hold about 10 MiB per process,
20 MiB for the pair, 1.7 times the tokio arm, a loss. This host's setting is `madvise`, under
which the readings above were made; the bench host's was not read. `madvise(MADV_NOHUGEPAGE)` on the block
makes the prediction hold under every setting.

Other cells. Each fan-in process opens the same peer and holds the same arena, so S1 removes the
same 78 MiB per process there. The open also stops writing 75 MiB of zeroes, which the
open-latency cells read.

## 5. The contract

No heap after the open holds: the session's memory is still one reservation at its open
(`take_with_arena`), laid out by the same plan, refused whole when the system has none to map.
What changes is that the host makes a page resident when the session first writes it, which is
not an allocation of the session's. The residue, stated: on a host that overcommits (Linux's
default), a first write may meet no free memory and the process is ended by the system, where the
reservation itself did not refuse. That is the pico ABI's accepted residue since its arena moved to
fresh pages (`crates/wz-host-sync/src/pages.rs`, `docs/design/rss-parity.md`), and the tokio
arm's on every allocation. On Windows the reservation commits (`MEM_COMMIT`,
`crates/wz-host-sync/src/windows.rs:209-220`), so the commit charge is taken at the open and the
guarantee is the open's there. A deployment that wants the guarantee on Linux too states it as a
policy that populates the block at the open (`MAP_POPULATE`), off in the host presets, which
trades the resident set back.

## 6. Steps

1. **C1** (`wz-capi-coop`): `arena::HostPages`, the `ArenaMemory` over `wz_host_sync::pages`
   (the body of `crates/wz-capi-pico/src/os/pages.rs` moved, `cfg(any(unix, windows))`); the pico
   ABI takes it from there. `CoopEngine::open_with_key_ids` keeps `AllocatorMemory` for targets
   without pages; the host ABIs name the memory.
2. **C2** (`wz-capi-c`, `wz-zenoh`): open by `CoopEngine::open_in(.., &HostPages)` at
   `coop_engine.rs:1406` and `coop_engine.rs:231`.
3. **C3** (`wz-host-sync`): `map_pages` on Linux advises the block `MADV_NOHUGEPAGE`.
4. **C4** tests: an open of the zenoh-c peer's config over `HostPages` writes at most 256 KiB of
   its block (`mincore`), the CONTROL over the allocator writes the reserve slots; a pages test
   that a block of several huge pages written once holds one base page.
5. **C5** the parity run `c-engines` again; the prediction is 3,632 to 4,912 KiB against 12,268.

## 7. Commands

```
bx -- cargo test --manifest-path crates/Cargo.toml -p wz-capi-coop \
  --features <the W build's wz-capi-coop features>,wz-session-core/limits-zenoh,wz-session-core/pubsub-source-info \
  print_what_a_peer_of_zenohs_document -- --ignored --nocapture
bx -- cargo test --manifest-path Cargo.toml -p wz-capi-c \
  --no-default-features --features os-host,peer,interest-answer \
  --test wz_capi_c_peer_open_resident print_what_a_listening -- --ignored --nocapture
```

The W build's `wz-capi-coop` features are the ones `cargo tree -e features` lists for
`wz-capi-c --no-default-features --features os-host,peer,interest-answer`.

## 8. After S1: the resident set by its cells

The probe `tests/system/peer_open_resident.rs` of `wz-capi-c`, built on either engine with the parity
run's words (`--release --no-default-features --features <engine>,peer,interest-answer`) and read
with `--ignored --nocapture` (section 7's command with `--release` and the engine named), on the
workstation, origin/main of 2026-12-07. A listening and a dialling peer in one process, both open
and linked, KiB resident by cell (`cells` in the probe: the executable's mappings by their
permissions, an allocator's arena by where it is laid, a thread's stack by its guard):

| cell | cooperative (`os-host`) | tokio (`engine-tokio`) |
|---|---:|---:|
| the executable's text | 1,448 | 2,744 |
| its read-only data | 300 | 392 |
| its data and `.bss` | 8 | 12 |
| the libraries | 1,856 | 2,188 |
| the heap (`[heap]` and the allocator's arenas) | 148 | 780 |
| the thread stacks | 356 | 508 |
| the anonymous blocks (the two sessions' arenas) | 304 | 36 |
| **the process** | **4,444** | **6,684** |
| over the process before any open | 1,664 | 3,528 |
| threads | 6 | 13 |

The cooperative arm holds 0.66 of the tokio arm's resident set, and 0.47 of what the two opens
add. Each arena block is 84 MiB of address space and 128 to 140 KiB resident, as section 4
predicted (116 KiB written by the open, the rest by the round trip's first frames). The one cell
the cooperative arm holds more of is the anonymous blocks, by 268 KiB: the state the tokio arm
keeps on its heap lies in the arena here, and the two cells together are 452 KiB against 780 + 36.
The parity run's cell reads two processes of the C examples, each with its own libraries and
text; its reading after S1 is step C5.
